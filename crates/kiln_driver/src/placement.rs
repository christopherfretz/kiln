//! Whether a file offset is between members of a namespace opening
//! (spec/ast.md §4.3.1, WP-4046).

mod config_scope;
pub use config_scope::{macro_name_status, paste_closure};
mod paste;
pub use paste::*;
mod unit_scope;
mod unknown_text;
pub use unit_scope::{
    ArmObservation, ChainObservation, CutOrder, FileContentId, InstanceKey, InstanceLiveness,
    ObservedHazard, ObservedObligation, ObservedPlacement, PositionLiveness, ScopeWitness,
    WitnessOpening, position_liveness,
};
use unknown_text::{Refusal, UnknownTextClass as Utc};
pub use unknown_text::{UnknownTextClass, UnknownTextToken, UnknownTextWitness};

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_placement::{
    PlacementIndex, PlacementScope, PlacementSources, after_leading_splices,
};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{LexMode, Lexer, Punct, TokFlags, TokKind};
use kiln_pp::{CondIx, CondOutcome, IncContext, IncKind, IncOutcome, PpRecord, RecordFlags};
use kiln_source::{FileId, Loc, SourceManager, Span};

/// The opening and adjacent members of an admissible paste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The lexical namespace opening, or the translation unit.
    pub opening: DeclId,
    /// The last lexical member before the paste, including through a header.
    pub prev: Option<DeclId>,
    /// The first lexical member after the paste, including through a header.
    pub next: Option<DeclId>,
}

/// Certification assumptions relied upon by step 7
/// (spec/ast.md §4.3.1, WP-5271, WP-5274).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PlacementAssumptions(u16);

impl PlacementAssumptions {
    /// No optional step-7 certification assumption was relied upon.
    pub const NONE: Self = Self(0);
    /// **`A1/A3'-unresolvable`**: a skipped literal `#include` resolved to
    /// nothing under this run's include search path (A3'), so an arm
    /// unconditionally executing it is impossible in every well-formed `C'` (A1).
    pub const A1_A3_UNRESOLVABLE: Self = Self(1 << 0);
    /// **`A2'-platform`**: a skipped literal angle `#include <...>` resolved to
    /// a system or toolchain resource-dir header, assumed balanced with no user
    /// macro effects and no non-system entries under A2'(i).
    pub const A2_PLATFORM: Self = Self(1 << 1);
    /// **`R1-transitive-lex`**: a skipped literal `#include` targeting a
    /// non-platform header was proved inert by bounded transitive lexing.
    pub const R1_TRANSITIVE_LEX: Self = Self(1 << 2);
    /// **`A4-guard-reentry`**: a guard-skipped or `#pragma once`-skipped
    /// re-entry in R4 gap `G` was proved empty/boundary-neutral via a
    /// dominating prior unconditional entry with a strict A4 guard or
    /// unconditional `#pragma once`.
    pub const A4_GUARD_REENTRY: Self = Self(1 << 3);
    /// **`R2-head-neutral-macro`**: a differing-definition or conditionally
    /// defined user macro whose read definitions are all head-neutral (balanced
    /// brackets/braces, no scope/linkage/module keywords, no `##`, and
    /// head-neutral arguments when function-like) was certified non-`Hot` at a
    /// mention (WP-5274).
    pub const R2_HEAD_NEUTRAL_MACRO: Self = Self(1 << 4);
    /// **`A3'-feature-test-operand`**: an identifier appearing inside the
    /// parenthesized operand of a preprocessor feature-test operator (such as
    /// `__has_cpp_attribute`) or a single-definition pure wrapper macro was not
    /// treated as a definedness test under A3' (WP-5274).
    pub const A3_FEATURE_TEST_OPERAND: Self = Self(1 << 5);
    /// **`R1-paired-chains`**: a pair of identical-condition chains in the same
    /// enclosing conditional context (with invariant dependencies and balanced
    /// intervening text), or a 1-to-1 arm-matched opener/closer macro pair,
    /// cancelled its brace/linkage opening strictly before `at` (WP-5274).
    pub const R1_PAIRED_CHAINS: Self = Self(1 << 6);
    /// **`A5-external-defs-neutral`**: caller opt-in assumption that external
    /// (`-D` / platform) definitions of definedness-tested macros are
    /// head-neutral whenever every read in-TU definition of the macro is itself
    /// head-neutral (WP-5274).
    pub const A5_EXTERNAL_DEFS_NEUTRAL: Self = Self(1 << 7);
    /// **`R1-equal-delta-chain`**: an explicit-`#else` conditional chain whose
    /// every arm opens the exact same positive brace count `d > 0` (with
    /// non-negative prefix depth, balanced `()`/`[]`, no head/scope/type
    /// keywords directly or transitively via macros, no `#include`, no `Hot`
    /// mentions, no lex errors, and no non-inert directives) closed all `d`
    /// braces strictly before `at` (WP-5275).
    pub const R1_EQUAL_DELTA_CHAIN: Self = Self(1 << 8);
    /// **`A6-observed-configurations`**: caller opt-in assumption that
    /// conditional arms not live in this compile command are never taken
    /// without being observed by another compile command in the caller's
    /// closed world (WP-5282).
    pub const A6_OBSERVED_CONFIGURATIONS: Self = Self(1 << 9);
    /// **`R4-conditional-last-member`**: every arm supplies a complete
    /// declaration at the preceding member's macro invocation (WP-5277).
    pub const R4_CONDITIONAL_LAST_MEMBER: Self = Self(1 << 10);

    /// Caller closed user token pastes and verified the plain names.
    pub const A7_PASTE_PRODUCTS: Self = Self(1 << 11);

    /// **`A8-observed-unit`**: the answer is the observed claim of
    /// [`ScopeClaim::ObservedUnit`], steps 1 to 6 on this command's own
    /// preprocessing with a scope witness, not a claim about every
    /// configuration (WP-5412).
    pub const A8_OBSERVED_UNIT: Self = Self(1 << 12);

    /// True when no optional step-7 certification assumptions were used.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// True when `self` includes every assumption bit in `other`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Combines two assumption bitsets.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Adds every assumption bit in `other` into `self`.
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Spec-defined assumption tags for all bits set in `self`.
    #[must_use]
    pub fn tags(self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.contains(Self::A1_A3_UNRESOLVABLE) {
            out.push("A1/A3'-unresolvable");
        }
        if self.contains(Self::A2_PLATFORM) {
            out.push("A2'-platform");
        }
        if self.contains(Self::R1_TRANSITIVE_LEX) {
            out.push("R1-transitive-lex");
        }
        if self.contains(Self::A4_GUARD_REENTRY) {
            out.push("A4-guard-reentry");
        }
        if self.contains(Self::R2_HEAD_NEUTRAL_MACRO) {
            out.push("R2-head-neutral-macro");
        }
        if self.contains(Self::A3_FEATURE_TEST_OPERAND) {
            out.push("A3'-feature-test-operand");
        }
        if self.contains(Self::R1_PAIRED_CHAINS) {
            out.push("R1-paired-chains");
        }
        if self.contains(Self::A5_EXTERNAL_DEFS_NEUTRAL) {
            out.push("A5-external-defs-neutral");
        }
        if self.contains(Self::R1_EQUAL_DELTA_CHAIN) {
            out.push("R1-equal-delta-chain");
        }
        if self.contains(Self::A6_OBSERVED_CONFIGURATIONS) {
            out.push("A6-observed-configurations");
        }
        if self.contains(Self::R4_CONDITIONAL_LAST_MEMBER) {
            out.push("R4-conditional-last-member");
        }
        if self.contains(Self::A7_PASTE_PRODUCTS) {
            out.push("A7-paste-products");
        }
        if self.contains(Self::A8_OBSERVED_UNIT) {
            out.push("A8-observed-unit");
        }
        out
    }
}

/// Complete set of canonical external-macro names that a step-7 certification
/// answer assumed head-neutral under A5 (`A5-external-defs-neutral`,
/// spec/ast.md §4.3.1, WP-5278).
///
/// Completeness is the soundness property: if A5 was relied upon and kiln
/// cannot close the exact set of external macro names (for example because of
/// a macro alias, token paste `##`, `#undef`/redefine chain, or incomplete
/// provenance), it returns [`Self::Unknown`] rather than a partial set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AssumedExternalMacros {
    /// No A5 external-macro waiver was relied upon (empty set).
    #[default]
    None,
    /// Complete, closed set of canonical external-macro names assumed
    /// head-neutral for this answer's exact cuts and directive sites.
    Known(BTreeSet<String>),
    /// A5 was relied upon, but the complete set of assumed external-macro names
    /// could not be closed. Never treat this as an empty or partial allowlist.
    Unknown,
}

impl AssumedExternalMacros {
    /// True when no A5 external-macro waiver was relied upon.
    #[must_use]
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// True when A5 was relied upon and the assumed name set could not be closed.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// Returns the complete assumed external-macro name set when closed (`Known`).
    #[must_use]
    pub const fn known(&self) -> Option<&BTreeSet<String>> {
        match self {
            Self::Known(names) => Some(names),
            Self::None | Self::Unknown => None,
        }
    }

    /// Merges `other` into `self` (`None` is identity; `Unknown` absorbs).
    pub fn merge(&mut self, other: &Self) {
        match (&mut *self, other) {
            (_, Self::None) | (Self::Unknown, _) => {}
            (Self::None, Self::Known(b)) if b.is_empty() => {}
            (Self::None, _) => *self = other.clone(),
            (_, Self::Unknown) => *self = Self::Unknown,
            (Self::Known(a), Self::Known(b)) => a.extend(b.iter().cloned()),
        }
    }

    /// Returns the union of `self` and `other`.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        let mut out = self.clone();
        out.merge(other);
        out
    }
}

/// Policy for A5 (`A5-external-defs-neutral`) external-macro waivers
/// (spec/ast.md §4.3.1, WP-5278).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum A5ExternalMacroPolicy {
    /// A5 is OFF (default): no open external macro is assumed head-neutral.
    #[default]
    Off,
    /// A5 waives ONLY external macro names present in the allowlist. Any open
    /// external macro outside this set stays `Hot`, and any hazard whose
    /// assumed external-macro set cannot be closed (`Unknown`) refuses
    /// fail-closed.
    Allowlist(BTreeSet<String>),
    /// Discovery mode: waives every eligible open macro whose read definitions
    /// are head-neutral and reports the complete set of relied-upon names (or
    /// [`AssumedExternalMacros::Unknown`] when unclosable) in
    /// [`PlacementEvidence::assumed_external_macros`].
    DiscoverAll,
}

/// Kind of an unexecuted macro directive credited under A6.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkippedDefinitionKind {
    /// A `#define` directive.
    Define,
    /// A `#undef` directive.
    Undef,
}

/// One non-live conditional arm or skipped `#include` site waived under A6
/// (`A6-observed-configurations`, spec/ast.md §4.3.1, WP-5282).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WaivedArmTarget {
    /// A conditional arm that was NOT live in this compile command (including
    /// an untaken implicit `#else` arm, keyed at its closing `#endif`).
    ConditionalArm {
        /// Source file name containing the conditional chain.
        file: String,
        /// 0-based conditional chain index within `file` in physical source order.
        chain_id: u32,
        /// 0-based arm index within the chain (`0` for `#if`/`#ifdef`/`#ifndef`,
        /// `1..` for `#elif*`/`#else`, or the number of explicit arms for an
        /// untaken implicit `#else` arm).
        arm_index: u32,
        /// Decoded byte range `(start, end)` of the waived arm's controlling
        /// directive (or `#endif` for an implicit `#else`) in `file`.
        byte_range: (u32, u32),
        /// Exact trimmed source slice of the controlling directive line
        /// (`#ifdef FOO`, `#elif ...`, `#else`), or `"implicit #else"` for an
        /// untaken implicit `#else` arm.
        condition_text: String,
    },
    /// A skipped `#include` (or `#include_next` / `#import`) directive inside a
    /// non-live conditional arm. This also covers excluding an alternate
    /// entry or exit at a header read through a different site.
    SkippedInclude {
        /// Source file name containing the skipped `#include` directive.
        file: String,
        /// 0-based conditional chain index of the enclosing non-live arm in `file`.
        chain_id: u32,
        /// 0-based arm index of the enclosing non-live arm in `chain_id`.
        arm_index: u32,
        /// Decoded byte range `(start, end)` of the `#include ...` directive line
        /// in `file`.
        byte_range: (u32, u32),
        /// Exact trimmed source slice of the skipped `#include ...` directive.
        include_text: String,
    },
    /// A macro directive reduced to a bare name on the observed table.
    /// The same set contains the corresponding `ConditionalArm`.
    SkippedDefinition {
        /// File of the outermost non-live conditional arm.
        arm_file: String,
        /// File-local chain of the enclosing arm.
        chain_id: u32,
        /// Index of the enclosing arm in that chain.
        arm_index: u32,
        /// Physical file of the directive, possibly a skipped header.
        file: String,
        /// Half-open byte range from the hash through the directive line.
        byte_range: (u32, u32),
        /// Spelling of the name that the directive would change.
        macro_name: String,
        /// Whether the directive defines or undefines that name.
        kind: SkippedDefinitionKind,
    },
}

/// Complete set of non-live conditional arms and skipped `#include` sites
/// assumed not taken under A6 (`A6-observed-configurations`, spec/ast.md
/// §4.3.1, WP-5282).
///
/// Completeness is the soundness property: if A6 was relied upon and kiln
/// cannot stably identify every relied-upon waived arm or skipped include site
/// (for example due to missing source text, unmapped file identity, or
/// incomplete conditional linkage), it returns [`Self::Unknown`] rather than a
/// partial set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AssumedObservedArms {
    /// No A6 observed-configuration waiver was relied upon (empty set).
    #[default]
    None,
    /// Complete, closed, deterministic set of waived non-live conditional arms
    /// and skipped `#include` sites for this answer.
    Known(BTreeSet<WaivedArmTarget>),
    /// A6 was relied upon, but at least one waived arm or skipped include site
    /// could not be stably identified. Never treat this as an empty or partial
    /// set.
    Unknown,
}

impl AssumedObservedArms {
    /// True when no A6 observed-configuration waiver was relied upon.
    #[must_use]
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// True when A6 was relied upon and the waived arm set could not be closed.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// Returns the complete waived-arm set when closed (`Known`).
    #[must_use]
    pub const fn known(&self) -> Option<&BTreeSet<WaivedArmTarget>> {
        match self {
            Self::Known(arms) => Some(arms),
            Self::None | Self::Unknown => None,
        }
    }

    /// Merges `other` into `self` (`None` is identity; `Unknown` absorbs).
    pub fn merge(&mut self, other: &Self) {
        match (&mut *self, other) {
            (_, Self::None) | (Self::Unknown, _) => {}
            (Self::None, Self::Known(b)) if b.is_empty() => {}
            (Self::None, _) => *self = other.clone(),
            (_, Self::Unknown) => *self = Self::Unknown,
            (Self::Known(a), Self::Known(b)) => a.extend(b.iter().cloned()),
        }
    }

    /// Returns the union of `self` and `other`.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        let mut out = self.clone();
        out.merge(other);
        out
    }
}

/// Which claim an admitted placement answer makes (spec/ast.md §4.3.1,
/// WP-5412).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScopeClaim {
    /// The fleet claim: the enclosing scope is the same in every
    /// configuration of the command in which the position is live (step 7).
    #[default]
    Fleet,
    /// A8, the observed claim: steps 1 to 6 hold in this command's own
    /// preprocessing, and the answer carries an [`ObservedPlacement`]. Step 7
    /// does not run. The caller must apply the agreement rule over every
    /// command of its closed build.
    ObservedUnit,
}

/// Caller opt-in options for step-7 placement certification
/// (spec/ast.md §4.3.1, WP-5274, WP-5278, WP-5282).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PlacementOptions {
    /// Opaque caller identity for the command in diagnostic provenance.
    /// For example, a zero-based database entry and configuration index.
    pub command_tag: Option<String>,
    /// **A5 (`A5-external-defs-neutral`, [`A5ExternalMacroPolicy::Off`] by
    /// default):** controls which open external macros may be assumed
    /// head-neutral in unseen configurations `C'`. Every certified answer that
    /// relies on A5 carries [`PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL`]
    /// together with the complete relied-upon set in
    /// [`PlacementEvidence::assumed_external_macros`].
    pub a5: A5ExternalMacroPolicy,
    /// User token-paste closure. Defaults to off.
    pub a7: A7PasteProductPolicy,
    /// **A6 (`A6-observed-configurations`, `false` by default; WP-5282):**
    /// when `true`, waives step-7 scope-neutrality hazards arising solely from
    /// conditional arms that were NOT live in this compile command, leaving
    /// every live-arm and move-invariance check in force. Every certified
    /// answer that relies on A6 carries
    /// [`PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS`] together with the
    /// complete relied-upon waived arm set in
    /// [`PlacementEvidence::assumed_observed_arms`].
    pub a6_observed_configurations: bool,
    /// **A8 ([`ScopeClaim::Fleet`] by default; WP-5412):** with
    /// [`ScopeClaim::ObservedUnit`], an admitted answer is the observed claim
    /// of this command and `a5`, `a6` and `a7` do not change the verdict.
    pub scope: ScopeClaim,
}

impl PlacementOptions {
    /// Asks for the observed claim of this command (A8,
    /// `A8-observed-unit`, WP-5412) instead of the fleet claim.
    #[must_use]
    pub const fn with_observed_unit_scope(mut self) -> Self {
        self.scope = ScopeClaim::ObservedUnit;
        self
    }

    /// Discover plain identifiers that require a build-wide absence check.
    #[must_use]
    pub fn with_a7_discover_all(mut self) -> Self {
        self.a7 = A7PasteProductPolicy::DiscoverAll;
        self
    }

    /// Replay with the verified plain names.
    #[must_use]
    pub fn with_a7_allowlist<I, S>(mut self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.a7 = A7PasteProductPolicy::Allowlist(names.into_iter().map(Into::into).collect());
        self
    }

    /// Default options with A5, A6 and A7 disabled.
    #[must_use]
    pub const fn off() -> Self {
        Self {
            a7: A7PasteProductPolicy::Off,
            command_tag: None,
            a5: A5ExternalMacroPolicy::Off,
            a6_observed_configurations: false,
            scope: ScopeClaim::Fleet,
        }
    }

    /// Enables A5 ONLY for the named external macros (with A6 off).
    #[must_use]
    pub fn with_a5_allowlist<I, S>(names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            a7: A7PasteProductPolicy::Off,
            command_tag: None,
            a5: A5ExternalMacroPolicy::Allowlist(names.into_iter().map(Into::into).collect()),
            a6_observed_configurations: false,
            scope: ScopeClaim::Fleet,
        }
    }

    /// Enables A5 discovery mode (with A6 off): waives eligible open macros and
    /// reports the complete relied-upon name set (or
    /// [`AssumedExternalMacros::Unknown`]) so callers can verify each name
    /// externally and replay with [`Self::with_a5_allowlist`].
    #[must_use]
    pub const fn with_a5_discover_all() -> Self {
        Self {
            a7: A7PasteProductPolicy::Off,
            command_tag: None,
            a5: A5ExternalMacroPolicy::DiscoverAll,
            a6_observed_configurations: false,
            scope: ScopeClaim::Fleet,
        }
    }

    /// Enables A6 (`A6-observed-configurations`) with A5 off (WP-5282).
    #[must_use]
    pub const fn with_a6() -> Self {
        Self {
            command_tag: None,
            a7: A7PasteProductPolicy::Off,
            a5: A5ExternalMacroPolicy::Off,
            a6_observed_configurations: true,
            scope: ScopeClaim::Fleet,
        }
    }

    /// Sets A6 (`A6-observed-configurations`) on `self` (WP-5282).
    #[must_use]
    pub const fn with_a6_observed_configurations(mut self, enabled: bool) -> Self {
        self.a6_observed_configurations = enabled;
        self
    }
}

/// A certified paste position together with the step-7 certification
/// assumptions, complete assumed external-macro name set (A5), and complete
/// assumed non-live arm set (A6) relied upon
/// (spec/ast.md §4.3.1, WP-5271, WP-5278, WP-5282).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementEvidence {
    /// The certified opening and adjacent members.
    pub placement: Placement,
    /// Step-7 skipped-include, guard-reentry, macro, and observed-arm
    /// assumptions relied upon.
    pub assumptions: PlacementAssumptions,
    /// Complete set of canonical external-macro names assumed head-neutral
    /// under A5 for this answer (WP-5278).
    pub assumed_external_macros: AssumedExternalMacros,
    /// Complete set of non-live conditional arms and skipped `#include` sites
    /// assumed not taken under A6 for this answer (WP-5282).
    pub assumed_observed_arms: AssumedObservedArms,
    /// Complete plain paste-product receipt (A7).
    pub assumed_paste_products: AssumedPasteProducts,
    /// What an A8 answer observed: the live instance, the position's
    /// liveness in every instance and the scope witness. `Some` exactly when
    /// the options asked for [`ScopeClaim::ObservedUnit`] (WP-5412).
    pub observed: Option<ObservedPlacement>,
}

/// Why a macro definition is proven non-head-neutral across a compile command
/// (spec/ast.md §4.3.1, WP-5278).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NonNeutralMacroReason {
    /// Replacement list contains unbalanced `{`/`}` or violates Rule B bracket
    /// nesting (B1/B2).
    UnbalancedBracesOrRuleB,
    /// Replacement list contains unbalanced `(`/`)`.
    UnbalancedParens,
    /// Replacement list contains unbalanced `[`/`]`.
    UnbalancedBrackets,
    /// Replacement list contains a scope, linkage, or module keyword
    /// (`namespace`, `extern`, `inline`, `using`, `export`, `module`, `import`).
    ScopeKeyword,
    /// Replacement list contains a `_Pragma` that is not a known scope-free
    /// diagnostic pragma.
    NonInertPragma,
    /// Macro has both object-like and function-like definitions in this command.
    MixedObjectAndFunctionLike,
    /// Replacement list spells `defined` (violating A1).
    SpelledDefined,
}

/// Source provenance of a macro definition proven non-head-neutral
/// (spec/ast.md §4.3.1, WP-5278).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NonNeutralMacroProvenance {
    /// Source file name (or `"<command line>"` / `"<built-in>"`).
    pub file: String,
    /// 1-based physical line number (`0` when unavailable).
    pub line: u32,
    /// Source location of the `#define` directive's `#` (or name), if available.
    pub loc: Loc,
    /// Typed reason the definition is not head-neutral.
    pub reason: NonNeutralMacroReason,
}

/// Why neutrality of a macro name could not be proven across a compile command
/// (spec/ast.md §4.3.1, WP-5278).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnknownNeutralityReason {
    /// The preprocessing record is missing, `Structure`-only, truncated,
    /// location-space-exhausted, or loaded from a precompiled module/PCH image.
    IncompleteRecord,
    /// A definition of the macro is an alias for (or invokes) another macro
    /// whose expansion cannot be closed locally.
    MacroAlias,
    /// A definition of the macro or a referenced macro uses an unproved token paste.
    TokenPaste,
    /// A skipped `#define` could not be proved head-neutral from its written
    /// replacement list or discharged by a supported fallback proof.
    SkippedDefine,
    /// A `#pragma push_macro` / `pop_macro` (or `_Pragma` equivalent) touched
    /// this macro.
    PushPopMacro,
    /// At least one skipped or non-entered `#include` in the compile command
    /// was never entered, so it could define this macro.
    NeverEnteredHeader,
    /// A builtin or opaque definition lacked a readable replacement list.
    OpaqueDefinition,
    /// A conditional test may have manufactured the queried name.
    DerivedTest,
}

/// Per-command head-neutrality verdict for one queried external macro name
/// (spec/ast.md §4.3.1, WP-5278).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExternalMacroNeutrality {
    /// Proven head-neutral across this compile command (including proven
    /// absence when no never-entered header or skipped `#define` could supply
    /// an unobserved definition).
    HeadNeutral,
    /// Proven non-head-neutral by a concrete definition observed in this
    /// compile command, with exact `file:line` provenance and reason. Always
    /// takes precedence over [`Self::Unknown`].
    NonNeutral(NonNeutralMacroProvenance),
    /// Neutrality cannot be proven for this compile command.
    Unknown(UnknownNeutralityReason),
}

/// Identifies the command where the uncertainty arose, even after its
/// evidence has been imported into the answer for a different command.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MacroCommandOrigin {
    /// Recorded main input, or `None` if the record has no main file.
    pub main_file: Option<String>,
    /// Effective working directory, when available.
    pub working_directory: Option<std::path::PathBuf>,
    /// Opaque command identifier supplied by the caller.
    pub command_tag: Option<String>,
}

/// Operation on a macro at a diagnostic site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MacroDirectiveKind {
    /// A macro definition.
    Define,
    /// A macro undefinition.
    Undef,
    /// An inclusion whose target or operand needs a neutrality proof.
    Include,
    /// A `push_macro` or `pop_macro` pragma for this name.
    PushPopMacro,
}

/// One physical directive contributing to a macro's diagnostic history.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MacroDirectiveSite {
    /// Directive line, beginning at the hash token.
    pub site: PlacementSite,
    /// Macro operated on, or the queried macro for an inclusion.
    pub name: String,
    /// Operation contributing to the diagnostic.
    pub kind: MacroDirectiveKind,
    /// True for a directive in text skipped by this command.
    pub skipped: bool,
}

/// Local reason attached to an owned macro diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MacroUnknownCause {
    /// An unclosed A5 assumption during placement.
    Placement(ExternalMacroUnknown),
    /// An inconclusive per-command macro neutrality query.
    Neutrality(UnknownNeutralityReason),
}

/// Evidence for one origin of an unresolved macro. Contains no session-local IDs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MacroUnknownProvenance {
    /// Command in which the unresolved dependency was observed.
    pub origin_tu: MacroCommandOrigin,
    /// Relevant directives, sorted by physical site and deduplicated.
    pub directives: Vec<MacroDirectiveSite>,
    /// Unresolved names, or the opener's tested names when unresolved.
    pub names: BTreeSet<String>,
    /// The original command's reason.
    pub cause: MacroUnknownCause,
}

/// Result of [`external_macro_neutrality_with_options`]: the per-command
/// head-neutrality verdict paired with any certification assumptions and
/// waived non-live skipped `#include` sites relied upon under A6
/// (spec/ast.md §4.3.1, WP-5282).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalMacroNeutralityEvidence {
    /// All known origins of an inconclusive answer, in stable order.
    pub unknown_provenance: Vec<MacroUnknownProvenance>,
    /// Per-command head-neutrality verdict for the queried macro name.
    pub verdict: ExternalMacroNeutrality,
    /// Certification assumptions relied upon. Contains
    /// [`PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS`] for waived arms
    /// or includes and [`PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL`]
    /// when a boundary requires an explicitly allowed open name.
    pub assumptions: PlacementAssumptions,
    /// Complete set of waived non-live skipped `#include` sites (or
    /// [`AssumedObservedArms::Unknown`] if any waived site could not be stably
    /// identified) relied upon under A6.
    pub assumed_observed_arms: AssumedObservedArms,
    /// Complete plain paste-product receipt (A7).
    pub assumed_paste_products: AssumedPasteProducts,
}

/// Physical file location (file name, decoded byte range, and 1-based line)
/// of a diagnostic site such as a conditional chain opener, directive, or
/// macro mention (WP-5294).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlacementSite {
    /// Source file name (or synthetic name such as `"<stdin>"`).
    pub file: String,
    /// Decoded byte range `(start, end)` in `file`.
    pub byte_range: (u32, u32),
    /// 1-based physical line number of `byte_range.0` (`0` when unavailable).
    pub line: u32,
}

impl ExternalMacroNeutralityEvidence {
    /// Import the inconclusive result of another command for the same name.
    /// The caller selects the commands in the closure. A concrete non-neutral
    /// witness retains priority. An imported unknown cannot certify a waiver.
    #[must_use]
    pub fn with_imported_unknown(mut self, other: &Self) -> Self {
        let ExternalMacroNeutrality::Unknown(reason) = other.verdict else {
            return self;
        };
        if matches!(self.verdict, ExternalMacroNeutrality::NonNeutral(_)) {
            return self;
        }
        if matches!(self.verdict, ExternalMacroNeutrality::HeadNeutral) {
            self.verdict = ExternalMacroNeutrality::Unknown(reason);
        }
        self.assumptions = PlacementAssumptions::NONE;
        self.assumed_observed_arms = AssumedObservedArms::None;
        self.unknown_provenance.extend_from_slice(&other.unknown_provenance);
        self.unknown_provenance.sort_unstable();
        self.unknown_provenance.dedup();
        self
    }
}

impl fmt::Display for PlacementSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "{}:{} ({}..{})", self.file, self.line, self.byte_range.0, self.byte_range.1)
        } else {
            write!(f, "{} ({}..{})", self.file, self.byte_range.0, self.byte_range.1)
        }
    }
}

/// Liveness of one conditional arm in the raising inclusion instance (WP-5294).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArmLiveness {
    /// Evaluated true and preprocessed (`CondOutcome::Taken`, or taken implicit `#else`).
    Taken,
    /// Evaluated false or untaken sibling (`CondOutcome::NotTaken`, `NotEvaluated`,
    /// or untaken implicit `#else`).
    NotTaken,
    /// Nested inside an already-skipped conditional group (`CondOutcome::Dead`).
    Skipped,
    /// Liveness could not be determined (incomplete or synthetic chain).
    Unknown,
}

impl fmt::Display for ArmLiveness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Taken => "taken",
            Self::NotTaken => "not-taken",
            Self::Skipped => "skipped",
            Self::Unknown => "unknown",
        })
    }
}

/// One conditional arm (or implicit `#else` arm) attached to a diagnostic
/// [`PlacementHazard`] (WP-5294).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlacementHazardArm {
    /// Source file name containing the conditional chain.
    pub file: String,
    /// 0-based conditional chain index within `file` in physical source order.
    pub chain_id: u32,
    /// 0-based arm index within the chain (`0` for `#if`/`#ifdef`/`#ifndef`,
    /// `1..` for `#elif*`/`#else`, or the number of explicit arms for an
    /// implicit `#else` keyed at `#endif`).
    pub arm_index: u32,
    /// Decoded byte range `(start, end)` of the directive (or `#endif` for an
    /// implicit `#else`) in `file`.
    pub byte_range: (u32, u32),
    /// Exact trimmed source slice of the controlling directive line, or
    /// `"implicit #else"`.
    pub condition_text: String,
    /// Whether this arm was live in the inclusion instance that raised the hazard.
    pub liveness: ArmLiveness,
}

impl fmt::Display for PlacementHazardArm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}[chain={},arm={},{}..{},{}]: {}",
            self.file,
            self.chain_id,
            self.arm_index,
            self.byte_range.0,
            self.byte_range.1,
            self.liveness,
            self.condition_text,
        )
    }
}

/// Why an A5 external-macro assumption set could not be closed to a finite
/// `Known` name set (WP-5294).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExternalMacroUnknown {
    /// A macro alias or macro-body reference could not be closed locally.
    MacroAlias,
    /// An open macro underwent `#undef` / redefinition in user text.
    UndefRedefChain,
    /// The preprocessing record or source provenance was incomplete or opaque.
    IncompleteOrOpaque,
}

impl fmt::Display for ExternalMacroUnknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MacroAlias => "macro-alias",
            Self::UndefRedefChain => "undef-redef-chain",
            Self::IncompleteOrOpaque => "incomplete-or-opaque",
        })
    }
}

/// Typed step/rule that raised a diagnostic [`PlacementHazard`] (WP-5294).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlacementHazardRule {
    /// Steps 1–6 lexical / structural / gap / outer-enclosing check.
    GapOrBoundary,
    /// Step 7 pre-check (`DefinedInMacro`, BMI image, or `SystemIncludesUserText`).
    Step7Precheck,
    /// Step 7 R1: conditional chain with a non-inert / scope-changing arm.
    R1InactiveBranch,
    /// Step 7 R1: skipped `#include` / `#include_next` / `#import` directive.
    R1SkippedInclude,
    /// Step 7 R1: unterminated conditional chain crossing the cut.
    R1CrossesChain,
    /// Step 7 R2: unstable or hot macro expansion before the cut.
    R2UnstableMacro,
    /// Step 7 R3: live non-inert directive, `#pragma`, failed `#include`, or lex error.
    R3LiveDirectiveOrText,
    /// Step 7 R4 (H1): directive inside an enclosing namespace opening head.
    R4H1OpeningDirective,
    /// Step 7 R4 (H2): conditional directive in gap not at declaration boundary.
    R4H2Chain,
    /// Step 7 R4 (H3): unstable macro mention in gap.
    R4H3GapMacro,
    /// Step 7 R4 (H4): entered or guard-skipped `#include` in gap not ending at boundary.
    R4H4GapInclude,
    /// Step 7 Rule E: conditional or non-unique entry along the includer path.
    RuleEConditionalEntry,
    /// Step 7 A5: external-macro openness hazard (waivable under A5).
    A5ExternalMacro,
    /// Step 7 A6: candidate waived arm or `#include` site was live in another
    /// inclusion instance of the same compile command (fail-closed conflict).
    A6LiveConflict,
    /// Step 7 A6: non-live arm or skipped `#include` site lacked stable
    /// provenance (`AssumedObservedArms::Unknown`).
    A6UnidentifiableArm,
    /// Step 7 prefix / forced-include boundary hazard.
    PrefixBoundary,
}

impl fmt::Display for PlacementHazardRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::GapOrBoundary => "GapOrBoundary",
            Self::Step7Precheck => "Step7Precheck",
            Self::R1InactiveBranch => "R1InactiveBranch",
            Self::R1SkippedInclude => "R1SkippedInclude",
            Self::R1CrossesChain => "R1CrossesChain",
            Self::R2UnstableMacro => "R2UnstableMacro",
            Self::R3LiveDirectiveOrText => "R3LiveDirectiveOrText",
            Self::R4H1OpeningDirective => "R4H1OpeningDirective",
            Self::R4H2Chain => "R4H2Chain",
            Self::R4H3GapMacro => "R4H3GapMacro",
            Self::R4H4GapInclude => "R4H4GapInclude",
            Self::RuleEConditionalEntry => "RuleEConditionalEntry",
            Self::A5ExternalMacro => "A5ExternalMacro",
            Self::A6LiveConflict => "A6LiveConflict",
            Self::A6UnidentifiableArm => "A6UnidentifiableArm",
            Self::PrefixBoundary => "PrefixBoundary",
        })
    }
}

/// First leaf contributor of an unclosable [`AssumedExternalMacros::Unknown`]
/// dependency in a diagnostic [`PlacementHazardReport`] (spec/ast.md §4.3.1,
/// WP-5294).
///
/// Recorded directly from the first unmerged per-chain or leaf hazard whose A5
/// dependency set is `Unknown`, separately from the cut's first blocking
/// refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct A5UnknownContributor {
    /// Why the A5 dependency set could not be closed to a finite `Known` set.
    pub reason: ExternalMacroUnknown,
    /// Originating macro name when known (e.g. an alias or `#undef`-redefined
    /// macro).
    pub macro_name: Option<String>,
    /// Source site of the controlling conditional chain opener, if any.
    pub chain_opener: Option<PlacementSite>,
    /// Exact source site (macro mention or directive) that raised the `Unknown`
    /// hazard, if available.
    pub raising_site: Option<PlacementSite>,
}

impl fmt::Display for A5UnknownContributor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Unknown({}", self.reason)?;
        if let Some(name) = &self.macro_name {
            write!(f, ": {name}")?;
        }
        f.write_str(")")?;
        if let Some(site) = &self.chain_opener {
            write!(f, " at {site}")?;
        }
        if let Some(site) = &self.raising_site
            && self.chain_opener.as_ref() != Some(site)
        {
            write!(f, " raised_at {site}")?;
        }
        Ok(())
    }
}

/// One diagnostic hazard raised while analyzing a placement cut (spec/ast.md
/// §4.3.1, WP-5294).
///
/// Diagnostic-only: never alters certification verdicts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementHazard {
    /// Exact [`PlacementReason`] this hazard raises when non-waived.
    pub reason: PlacementReason,
    /// Typed step/rule that raised this hazard.
    pub rule: PlacementHazardRule,
    /// Source site of the controlling conditional chain opener (or directive /
    /// include site when there is no enclosing conditional witness), if
    /// available.
    pub chain_opener: Option<PlacementSite>,
    /// Exact source site (macro mention, directive, or include) that raised
    /// this hazard, distinguishing multiple entries from the same conditional
    /// chain.
    pub raising_site: Option<PlacementSite>,
    /// All arms of the associated conditional chain (when applicable), each
    /// with its canonical coordinates and liveness in the raising instance.
    pub arms: Vec<PlacementHazardArm>,
    /// Macro at a computed include site, independent of A5 dependency closure.
    pub include_operand: Option<String>,
    /// External macro names needed to waive this hazard under A5 (or
    /// [`AssumedExternalMacros::Unknown`] when unclosable; `None` when not A5).
    pub a5_macros: AssumedExternalMacros,
    /// Typed cause when `a5_macros` is [`AssumedExternalMacros::Unknown`].
    pub a5_unknown_reason: Option<ExternalMacroUnknown>,
    /// Originating macro name when `a5_macros` is
    /// [`AssumedExternalMacros::Unknown`], if known.
    pub a5_unknown_macro: Option<String>,
    /// Command and directive evidence for unresolved A5 names.
    pub a5_unknown_provenance: Vec<MacroUnknownProvenance>,
    /// A6 waived-arm receipt(s) this hazard needs or already relies upon
    /// (`ConditionalArm` / `SkippedInclude` / `Unknown` / `None`).
    pub a6_receipt: AssumedObservedArms,
    /// Assumptions that waived this hazard under the caller's [`PlacementOptions`].
    /// Empty ([`PlacementAssumptions::NONE`]) iff this hazard is still blocking.
    pub waived_by: PlacementAssumptions,
    /// The A8 record of this finding: its instance, its order relative to
    /// the cut and its obligation (WP-5416). `Some` for every finding of an
    /// admitted [`ScopeClaim::ObservedUnit`] report; `None` under fleet scope
    /// and on the single hazard of a refused A8 report.
    pub observed: Option<ObservedHazard>,
    /// Why this hazard's text is unknown: `Some` exactly when `reason` is
    /// [`PlacementReason::UnknownText`] (WP-5420).
    pub unknown_text: Option<UnknownTextWitness>,
}

impl PlacementHazard {
    /// Constructs a blocking steps 1–6 (`GapOrBoundary`) hazard at `site`.
    #[must_use]
    pub(crate) fn gap_or_boundary(reason: PlacementReason, site: Option<PlacementSite>) -> Self {
        Self {
            reason,
            rule: PlacementHazardRule::GapOrBoundary,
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
            observed: None,
            unknown_text: None,
        }
    }

    /// This hazard with its `UnknownText` witness (WP-5420).
    #[must_use]
    pub(crate) fn with_unknown_text(mut self, witness: Option<UnknownTextWitness>) -> Self {
        if self.reason == PlacementReason::UnknownText {
            self.unknown_text = witness;
        }
        self
    }

    /// Formats this hazard with a caller-chosen status label (e.g. `"BLOCKING"`,
    /// `"WAIVED"`, or `"EXEMPTED"`).
    ///
    /// # Errors
    /// Propagates any formatting error from `f`.
    pub fn fmt_with_status(&self, f: &mut fmt::Formatter<'_>, status: &str) -> fmt::Result {
        write!(f, "[{status}] {} ({:?})", self.rule, self.reason)?;
        if let Some(site) = &self.chain_opener {
            write!(f, " at {site}")?;
        }
        if let Some(site) = &self.raising_site
            && self.chain_opener.as_ref() != Some(site)
        {
            write!(f, " raised_at {site}")?;
        }
        if !self.waived_by.is_empty() {
            write!(f, " waived_by={:?}", self.waived_by.tags())?;
        }
        if let Some(name) = &self.include_operand {
            write!(f, " include_operand={name}")?;
        }
        match &self.a5_macros {
            AssumedExternalMacros::None => {}
            AssumedExternalMacros::Known(names) => {
                write!(f, " a5={names:?}")?;
            }
            AssumedExternalMacros::Unknown => {
                match (self.a5_unknown_reason, &self.a5_unknown_macro) {
                    (Some(cause), Some(name)) => write!(f, " a5=Unknown({cause}: {name})")?,
                    (Some(cause), None) => write!(f, " a5=Unknown({cause})")?,
                    (None, Some(name)) => write!(f, " a5=Unknown({name})")?,
                    (None, None) => f.write_str(" a5=Unknown")?,
                }
            }
        }
        for evidence in &self.a5_unknown_provenance {
            write!(
                f,
                " origin={:?} names={:?} directives={:?}",
                evidence.origin_tu, evidence.names, evidence.directives
            )?;
        }
        match &self.a6_receipt {
            AssumedObservedArms::None => {}
            AssumedObservedArms::Known(arms) => {
                write!(f, " a6={arms:?}")?;
            }
            AssumedObservedArms::Unknown => {
                write!(f, " a6=Unknown")?;
            }
        }
        if let Some(observed) = &self.observed {
            write!(f, " observed={observed}")?;
        }
        if let Some(witness) = &self.unknown_text {
            write!(f, " unknown_text={witness}")?;
        }
        for arm in &self.arms {
            write!(f, "\n  arm: {arm}")?;
        }
        Ok(())
    }
}

impl fmt::Display for PlacementHazard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let status = if self.waived_by.is_empty() { "BLOCKING" } else { "WAIVED" };
        self.fmt_with_status(f, status)
    }
}

/// Full multi-hazard diagnostic report for one placement cut (spec/ast.md
/// §4.3.1, WP-5294).
///
/// Diagnostic-only: `verdict` is guaranteed to equal
/// [`placement_admissible_with_options`] / [`placement_admissible_in_with_options`],
/// and `verdict.is_ok()` holds if and only if `blocking_hazards()` is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementHazardReport {
    /// Exact certification verdict matching `placement_admissible[_in]_with_options`.
    pub verdict: Result<PlacementEvidence, PlacementReason>,
    /// Every hazard raised across the cut in deterministic evaluation order
    /// (both blocking and waived).
    pub hazards: Vec<PlacementHazard>,
    /// First unmerged leaf/per-chain contributor of
    /// [`AssumedExternalMacros::Unknown`], recorded separately from the cut's
    /// first blocking refusal.
    pub first_unknown_a5: Option<A5UnknownContributor>,
}

impl PlacementHazardReport {
    /// Iterates over every non-waived (blocking) hazard in evaluation order.
    pub fn blocking_hazards(&self) -> impl Iterator<Item = &PlacementHazard> {
        self.hazards.iter().filter(|h| h.waived_by.is_empty())
    }

    /// Iterates over every hazard waived under the caller's [`PlacementOptions`].
    pub fn waived_hazards(&self) -> impl Iterator<Item = &PlacementHazard> {
        self.hazards.iter().filter(|h| !h.waived_by.is_empty())
    }

    /// The witness of an [`PlacementReason::UnknownText`] verdict: that of
    /// the first blocking hazard refusing with `UnknownText`, in evaluation
    /// order (WP-5420). `None` for any other verdict.
    #[must_use]
    pub fn unknown_text_witness(&self) -> Option<&UnknownTextWitness> {
        if self.verdict != Err(PlacementReason::UnknownText) {
            return None;
        }
        self.blocking_hazards()
            .filter(|h| h.reason == PlacementReason::UnknownText)
            .find_map(|h| h.unknown_text.as_ref())
    }
}

impl fmt::Display for PlacementHazardReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.verdict {
            Ok(ev) => write!(
                f,
                "verdict: OK (assumptions={:?}, hazards={})",
                ev.assumptions.tags(),
                self.hazards.len()
            )?,
            Err(r) => write!(
                f,
                "verdict: REFUSED ({r:?}, blocking={}, total={})",
                self.blocking_hazards().count(),
                self.hazards.len()
            )?,
        }
        if let Some(unknown) = &self.first_unknown_a5 {
            write!(f, "\nfirst_unknown_a5: {unknown}")?;
        }
        for h in &self.hazards {
            write!(f, "\n- {h}")?;
        }
        Ok(())
    }
}

/// Why a file offset cannot be certified as a place for a paste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementReason {
    /// No inclusion or main-file entry for this file.
    NotInUnit,
    /// The file is known only through precompiled input.
    NotEditable,
    /// More than one source instance would read the pasted declaration.
    MultipleInstances,
    /// The file is included more than once and the offset is not guarded.
    OutsideIncludeGuard,
    /// Every source instance skips this offset.
    SkippedGroup,
    /// The position lies inside an outermost macro invocation.
    InsideMacroInvocation,
    /// The position lies on a preprocessing directive.
    InsideDirective,
    /// The position lies inside a comment or at a line comment's newline.
    InsideComment,
    /// The position lies strictly inside a declaration's extent.
    NotMemberBoundary,
    /// The position would put the paste inside a linkage or export block.
    InsideLinkageOrExport,
    /// The opening or its enclosing context continues in another file.
    OpeningSpansFiles,
    /// The source gap has tokens the extent index does not account for.
    UnknownText,
    /// A conditional chain enclosing or preceding the position has an arm that
    /// changes (or cannot be proved to preserve) the enclosing namespace or
    /// linkage-specification scope (WP-5217).
    ConditionalArmChangesScope {
        /// The `#if` / `#ifdef` / `#ifndef` opener of the offending chain.
        chain: CondIx,
        /// The offending arm directive within `chain`.
        arm: CondIx,
    },
    /// The requested `outer` declaration is neither the translation unit nor a
    /// namespace opening whose declaration head (keywords, name, and `{`) lies
    /// as physical file locations in this file instance and whose body encloses
    /// the position (WP-5224).
    OuterNotEnclosing,
    /// A file on the position's includer path has another potential `#include`
    /// site and entry uniqueness cannot be guaranteed across configurations
    /// (WP-5217, Rule E).
    ConditionalEntry {
        /// The file whose entry site is not proved unique.
        file: FileId,
    },
    /// A translation-unit-scope system header entered before or containing the
    /// position transitively includes a non-system file (WP-5217).
    SystemIncludesUserText,
    /// The run has no usable preprocessing record.
    NoRecord,
}

/// Checks a decoded byte offset in the file belonging to this finished
/// unit. Requires the declaration-extent table and the preprocessing
/// record. A structure-only record is enough. Paste with a newline on
/// each side and compare `opening` with the intended destination.
///
/// # Errors
/// Returns the first violated condition in spec/ast.md §4.3.1.
pub fn placement_admissible(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
) -> Result<Placement, PlacementReason> {
    placement_admissible_in(ast, sm, pp, file, offset, ast.tu)
}

/// Like [`placement_admissible`], certifying a cut relative to `outer`
/// (spec/ast.md §4.3.1, WP-5224): when `outer` is a namespace opening, step 7
/// floors R1–R3 at the start of R4's gap before `outer`'s declaration (the end
/// of its previous lexical sibling, else its parent opening's `{`, else the
/// file start), checks R4 (`H1`–`H4`) from `outer` inwards to the position,
/// and omits the includer-chain, Rule E, and PCH/`-include`-prefix walks above
/// `outer`'s file.
///
/// `outer` is either the translation unit (`ast.tu`, behaving identically to
/// [`placement_admissible`]) or a namespace opening (`DeclKind::Namespace`,
/// including `inline namespace` and nested `namespace a::b {`) whose
/// declaration head (keywords, name, and `{`) lies as physical file locations
/// in the live instance of `file` and whose body encloses `(file, offset)`.
/// Any other `outer` returns [`PlacementReason::OuterNotEnclosing`].
///
/// # Errors
/// Returns the first violated condition in spec/ast.md §4.3.1.
pub fn placement_admissible_in(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    outer: DeclId,
) -> Result<Placement, PlacementReason> {
    let default_opts = PlacementOptions::off();
    placement_admissible_in_with_evidence_and_base(ast, sm, pp, file, offset, outer, &default_opts)
        .map(|(ev, _)| ev.placement)
}

/// Like [`placement_admissible`], also returning the step-7 certification
/// assumptions relied upon (spec/ast.md §4.3.1, WP-5271, WP-5274).
///
/// # Errors
/// Returns the first violated condition in spec/ast.md §4.3.1.
pub fn placement_admissible_with_evidence(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
) -> Result<PlacementEvidence, PlacementReason> {
    placement_admissible_in_with_evidence(ast, sm, pp, file, offset, ast.tu)
}

/// Like [`placement_admissible_in`], also returning the step-7 certification
/// assumptions relied upon (spec/ast.md §4.3.1, WP-5271, WP-5274).
///
/// # Errors
/// Returns the first violated condition in spec/ast.md §4.3.1.
pub fn placement_admissible_in_with_evidence(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    outer: DeclId,
) -> Result<PlacementEvidence, PlacementReason> {
    let default_opts = PlacementOptions::off();
    placement_admissible_in_with_options(ast, sm, pp, file, offset, outer, &default_opts)
}

/// Like [`placement_admissible_with_evidence`], accepting caller opt-in
/// [`PlacementOptions`] (spec/ast.md §4.3.1, WP-5274, WP-5278).
///
/// # Errors
/// Returns the first violated condition in spec/ast.md §4.3.1.
pub fn placement_admissible_with_options(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    options: &PlacementOptions,
) -> Result<PlacementEvidence, PlacementReason> {
    placement_admissible_in_with_options(ast, sm, pp, file, offset, ast.tu, options)
}

/// Like [`placement_admissible_in_with_evidence`], accepting caller opt-in
/// [`PlacementOptions`] (spec/ast.md §4.3.1, WP-5274, WP-5278).
///
/// # Errors
/// Returns the first violated condition in spec/ast.md §4.3.1.
pub fn placement_admissible_in_with_options(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    outer: DeclId,
    options: &PlacementOptions,
) -> Result<PlacementEvidence, PlacementReason> {
    placement_admissible_in_with_evidence_and_base(ast, sm, pp, file, offset, outer, options)
        .map(|(ev, _)| ev)
}

/// Diagnostic-only multi-hazard query for a TU-wide placement cut (spec/ast.md
/// §4.3.1, WP-5294).
///
/// Unlike [`placement_admissible_with_options`], which stops at the first
/// refusal, this collects **every** step-7 hazard across the cut in a single
/// pass (both blocking and waived under `options`) while guaranteeing exact
/// verdict equality with [`placement_admissible_with_options`].
#[must_use]
pub fn placement_hazards(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    options: &PlacementOptions,
) -> PlacementHazardReport {
    placement_hazards_in(ast, sm, pp, file, offset, ast.tu, options)
}

/// Diagnostic-only multi-hazard query for a scoped placement cut relative to
/// `outer` (spec/ast.md §4.3.1, WP-5294).
///
/// Collects **every** step-7 hazard across the cut in a single pass while
/// guaranteeing exact verdict equality with
/// [`placement_admissible_in_with_options`].
#[must_use]
pub fn placement_hazards_in(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    outer: DeclId,
    options: &PlacementOptions,
) -> PlacementHazardReport {
    let single_early = |refusal: Refusal| {
        let reason = refusal.reason;
        let site = sm.file_len(file).map(|len| {
            let off = offset.min(len);
            let loc = sm.loc(file, off);
            let line = sm.line_col(loc).map_or(0, |lc| lc.line);
            PlacementSite { file: sm.file_name(file).to_owned(), byte_range: (off, off), line }
        });
        let witness = refusal.witness.map(|w| *w).or_else(|| {
            (reason == PlacementReason::UnknownText).then_some(UnknownTextWitness {
                rule: PlacementHazardRule::GapOrBoundary,
                class: Utc::Unattributed,
                gap: None,
                token: None,
            })
        });
        PlacementHazardReport {
            verdict: Err(reason),
            hazards: vec![
                PlacementHazard::gap_or_boundary(reason, site).with_unknown_text(witness),
            ],
            first_unknown_a5: None,
        }
    };
    // A8 (WP-5416): the verdict comes first, before any check of its own,
    // so the report's verdict is the `_with_options` verdict. A refusal is
    // answered by its reason alone, and no record is computed for it.
    let verdict = if options.scope == ScopeClaim::ObservedUnit {
        match admissible_in_refusal(ast, sm, pp, file, offset, outer, options) {
            Ok((ev, _)) => Some(ev),
            Err(refusal) => return single_early(refusal),
        }
    } else {
        None
    };
    let (placement, base, at, gap_lo) = match lexical_refusal(ast, sm, pp, file, offset) {
        Ok(v) => v,
        Err(refusal) => return single_early(refusal),
    };
    let outer_first = match outer_first_decl(ast, sm, base, at, placement.opening, outer) {
        Ok(v) => v,
        Err(reason) => return single_early(reason.into()),
    };
    let Some(index) =
        ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
    else {
        return single_early(PlacementReason::NoRecord.into());
    };
    let mut report = config_scope::collect_config_scope_hazards(
        ast,
        sm,
        pp,
        index,
        placement,
        gap_lo,
        base,
        at,
        outer_first,
        &[],
        options,
    );
    if let Some(verdict) = verdict {
        // The records were demoted and observed by the collector; the
        // verdict is the A8 verdict.
        report.verdict = Ok(verdict);
    }
    report
}

/// The witness of a TU-wide cut that refuses with
/// [`PlacementReason::UnknownText`] under `options` (spec/ast.md §4.3.1,
/// WP-5420). `None` when [`placement_admissible_with_options`] admits the
/// cut or refuses it for another reason.
///
/// Diagnostic only: equal to
/// [`PlacementHazardReport::unknown_text_witness`] of [`placement_hazards`].
#[must_use]
pub fn placement_unknown_text_witness(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    options: &PlacementOptions,
) -> Option<UnknownTextWitness> {
    placement_unknown_text_witness_in(ast, sm, pp, file, offset, ast.tu, options)
}

/// Like [`placement_unknown_text_witness`], for a cut relative to `outer`
/// (WP-5420). `None` unless [`placement_admissible_in_with_options`]
/// refuses with [`PlacementReason::UnknownText`].
#[must_use]
pub fn placement_unknown_text_witness_in(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    outer: DeclId,
    options: &PlacementOptions,
) -> Option<UnknownTextWitness> {
    placement_hazards_in(ast, sm, pp, file, offset, outer, options).unknown_text_witness().cloned()
}

/// Evaluates whether external macro `name` is head-neutral across the compile
/// command recorded in `(ast, sm, pp)` (spec/ast.md §4.3.1, WP-5278).
///
/// Requires a [`kiln_pp::PpRecordScope::Full`] preprocessing record; returns
/// [`ExternalMacroNeutrality::Unknown`] with
/// [`UnknownNeutralityReason::IncompleteRecord`] otherwise.
///
/// Uses default options (A6 OFF): any never-entered skipped `#include`
/// (including inside a skipped conditional arm or false `#if __has_include`)
/// returns [`ExternalMacroNeutrality::Unknown`] with
/// [`UnknownNeutralityReason::NeverEnteredHeader`]. Use
/// [`external_macro_neutrality_with_options`] with
/// [`PlacementOptions::with_a6`] to opt into waiving non-live skipped `#include`
/// sites with exact per-answer waived-site evidence.
#[must_use]
pub fn external_macro_neutrality(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    name: &str,
) -> ExternalMacroNeutrality {
    config_scope::external_macro_neutrality(ast, sm, pp, name)
}

/// Like [`external_macro_neutrality`], accepting caller opt-in
/// [`PlacementOptions`] and returning [`ExternalMacroNeutralityEvidence`]
/// (spec/ast.md §4.3.1, WP-5282).
///
/// When `options.a6_observed_configurations` is `false`, returns the exact same
/// verdict as [`external_macro_neutrality`] with empty assumptions and
/// [`AssumedObservedArms::None`]. When `true`, never-entered `#include` sites
/// inside skipped conditional arms (including false `#if __has_include(...)`
/// groups) may be waived under A6, recording
/// [`PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS`] and every waived
/// [`WaivedArmTarget::SkippedInclude`] site in
/// [`ExternalMacroNeutralityEvidence::assumed_observed_arms`].
#[must_use]
pub fn external_macro_neutrality_with_options(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    name: &str,
    options: &PlacementOptions,
) -> ExternalMacroNeutralityEvidence {
    config_scope::external_macro_neutrality_with_options(ast, sm, pp, name, options)
}

/// Returns every macro name observed in this compile command that is proven
/// [`ExternalMacroNeutrality::NonNeutral`], mapped to its first
/// [`NonNeutralMacroProvenance`] (spec/ast.md §4.3.1, WP-5278).
///
/// Empty when the preprocessing record is not [`kiln_pp::PpRecordScope::Full`].
#[must_use]
pub fn non_neutral_external_macros(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
) -> BTreeMap<String, NonNeutralMacroProvenance> {
    config_scope::non_neutral_external_macros(ast, sm, pp)
}

/// Like [`placement_admissible`], also returning the base `Loc` of the unique
/// live entered source instance for `(file, offset)` (WP-4726).
pub(crate) fn placement_admissible_with_base(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
) -> Result<(Placement, Loc), PlacementReason> {
    let default_opts = PlacementOptions::off();
    placement_admissible_with_base_and_options(ast, sm, pp, file, offset, &default_opts)
        .map(|(ev, base)| (ev.placement, base))
}

/// Like [`placement_admissible_with_base`], accepting caller opt-in
/// [`PlacementOptions`] and returning full [`PlacementEvidence`] (WP-5275, WP-5278).
///
/// `RequalSession` certifies placements and added directives through this
/// function. Under [`ScopeClaim::ObservedUnit`] it returns the observed
/// claim, and the session collects [`PlacementEvidence::observed`]
/// (WP-5412, WP-5415).
pub(crate) fn placement_admissible_with_base_and_options(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    options: &PlacementOptions,
) -> Result<(PlacementEvidence, Loc), PlacementReason> {
    placement_admissible_in_with_evidence_and_base(ast, sm, pp, file, offset, ast.tu, options)
}

/// The A8 observation of a cut that passed steps 1 to 6 of
/// [`placement_admissible_lexical`] in instance `base` with innermost
/// opening `opening`, relative to the translation unit. Split-cut
/// certification uses it in place of step 7 under
/// [`ScopeClaim::ObservedUnit`] (WP-5415).
pub(crate) fn observe_lexical_cut(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    base: Loc,
    opening: DeclId,
) -> Result<ObservedPlacement, PlacementReason> {
    let index = ast
        .placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
        .ok_or(PlacementReason::NoRecord)?;
    unit_scope::observe(ast, sm, pp, index, file, offset, base, opening, ast.tu)
        .map_err(|r| r.reason())
}

fn placement_admissible_in_with_evidence_and_base(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    outer: DeclId,
    options: &PlacementOptions,
) -> Result<(PlacementEvidence, Loc), PlacementReason> {
    admissible_in_refusal(ast, sm, pp, file, offset, outer, options).map_err(|r| r.reason())
}

/// [`placement_admissible_in_with_evidence_and_base`] with the
/// `UnknownText` witness of steps 1 to 6 and of the A8 observation
/// (WP-5420). Step 7 refusals carry none here; the hazard report names
/// them.
fn admissible_in_refusal(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    outer: DeclId,
    options: &PlacementOptions,
) -> Result<(PlacementEvidence, Loc), Refusal> {
    let (placement, base, at, gap_lo) = lexical_refusal(ast, sm, pp, file, offset)?;
    let outer_first = outer_first_decl(ast, sm, base, at, placement.opening, outer)?;
    let index = ast
        .placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
        .ok_or(PlacementReason::NoRecord)?;
    if options.scope == ScopeClaim::ObservedUnit {
        // A8: the observed claim. Steps 1 to 6 passed above; step 7 does not
        // run, so `a5`, `a6` and `a7` cannot change the verdict.
        let observed =
            unit_scope::observe(ast, sm, pp, index, file, offset, base, placement.opening, outer)?;
        return Ok((
            PlacementEvidence {
                placement,
                assumptions: PlacementAssumptions::A8_OBSERVED_UNIT,
                assumed_external_macros: AssumedExternalMacros::None,
                assumed_observed_arms: AssumedObservedArms::None,
                assumed_paste_products: AssumedPasteProducts::None,
                observed: Some(observed),
            },
            base,
        ));
    }
    let step7 = config_scope::check_config_scope_with_exemptions(
        ast,
        sm,
        pp,
        index,
        placement.opening,
        gap_lo,
        base,
        at,
        outer_first,
        &[],
        options,
    )
    .map_err(|(reason, _)| Refusal::from(reason))?;
    Ok((
        PlacementEvidence {
            placement,
            assumptions: step7.assumptions,
            assumed_external_macros: step7.assumed_external_macros,
            assumed_observed_arms: step7.assumed_observed_arms,
            assumed_paste_products: step7.assumed_paste_products,
            observed: None,
        },
        base,
    ))
}

/// Steps 1–6 of [`placement_admissible`] (everything preceding step 7
/// configuration-scope verification), returning `(placement, base, at, gap_lo)`.
pub(crate) fn placement_admissible_lexical(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
) -> Result<(Placement, Loc, Loc, Loc), PlacementReason> {
    lexical_refusal(ast, sm, pp, file, offset).map_err(|r| r.reason())
}

/// [`placement_admissible_lexical`] with the `UnknownText` witness
/// (WP-5420).
fn lexical_refusal(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
) -> Result<(Placement, Loc, Loc, Loc), Refusal> {
    use PlacementReason as R;
    let len = sm.file_len(file).ok_or(R::NotInUnit)?;
    let origin = sm.loc(file, 0);
    check_record_flags(pp.gaps())?;
    let index = ast
        .placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
        .ok_or(R::NoRecord)?;
    let source = index.sources.files.get(&file);
    let mut live = None;
    let mut saw_source = false;
    if let Some(sources) = source {
        for &base in &sources.instances {
            if sm.is_snapshot_prefix_loc(base) || sm.is_partial_entry(base) {
                continue;
            }
            saw_source = true;
            let at = base.with_offset(offset.min(len));
            if is_live(sm, pp, base, at) && live.replace((base, at)).is_some() {
                return Err(R::MultipleInstances.into());
            }
        }
    }
    if !saw_source {
        let precompiled = source.is_some_and(|s| s.precompiled || !s.instances.is_empty())
            || sm.is_snapshot_prefix_loc(origin)
            || matches!(
                pp.inclusion_of(sm, origin),
                IncContext::Imported { .. } | IncContext::Builtin
            );
        return Err(if precompiled { R::NotEditable } else { R::NotInUnit }.into());
    }
    let (base, at) = live.ok_or(R::SkippedGroup)?;
    let source = source.expect("a live instance belongs to a source file");
    if source.includes > 1
        && !source.once
        && !condition_stack(sm, pp, base, at).any(|c| pp.cond(c).is_guard())
    {
        return Err(R::OutsideIncludeGuard.into());
    }
    let (macro_split, inside_macro) = index.macro_position(at);
    if inside_macro {
        return Err(R::InsideMacroInvocation.into());
    }
    check_scope_of_inclusions(ast, sm, index, base)?;
    let (opening, body) = match index.scope_at(at) {
        Some(PlacementScope::Namespace(opening, body)) => (opening, body),
        Some(PlacementScope::LinkageOrExport) => return Err(R::InsideLinkageOrExport.into()),
        Some(PlacementScope::SpansFiles) => return Err(R::OpeningSpansFiles.into()),
        None => (ast.tu, Span::new(base, base.with_offset(len))),
    };
    let (prev, next) = index.neighbours(opening, base, at);
    if prev.is_some_and(|m| at < m.span.hi) {
        return Err(R::NotMemberBoundary.into());
    }
    let text = sm.text(file);
    let structural = if offset > len {
        Some(Utc::OffsetPastEnd)
    } else if !text.is_char_boundary(offset as usize) {
        Some(Utc::NotCharBoundary)
    } else if offset == 0 && text.starts_with('\u{feff}') {
        Some(Utc::ByteOrderMark)
    } else if !ast.decl_extents.is_on() {
        Some(Utc::NoDeclExtents)
    } else {
        None
    };
    if let Some(class) = structural {
        return Err(Refusal::structural(class, None));
    }
    let gap = Span::new(prev.map_or(body.lo, |m| m.span.hi), next.map_or(body.hi, |m| m.span.lo));
    check_gap(ast, sm, pp, index, opening, gap, at, index.empty_macros_in(gap, macro_split))?;
    let (prev, next) = index
        .paste_neighbours(opening, base, at, prev, next)
        .ok_or(Refusal::from(R::InsideDirective))?;
    Ok((Placement { opening, prev, next }, base, at, gap.lo))
}

/// Step 7 of [`placement_admissible`], allowing callers (such as in-place split
/// cut validation) to pass `(opener_loc, opener_name, closer_name)` tuples for
/// paired macro openers proved by `validate_reopen_chain` together with
/// [`PlacementOptions`], returning the step-7 [`PlacementAssumptions`],
/// complete [`AssumedExternalMacros`], and complete [`AssumedObservedArms`]
/// relied upon (WP-5275, WP-5278, WP-5282).
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_placement_config_scope_exempt(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    opening: DeclId,
    gap_lo: Loc,
    base: Loc,
    at: Loc,
    exempt_pairs: &[(Loc, &str, &str)],
    options: &PlacementOptions,
) -> Result<
    (PlacementAssumptions, AssumedExternalMacros, AssumedObservedArms, AssumedPasteProducts),
    PlacementReason,
> {
    let index = ast
        .placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
        .ok_or(PlacementReason::NoRecord)?;
    config_scope::check_config_scope_with_exemptions(
        ast,
        sm,
        pp,
        index,
        opening,
        gap_lo,
        base,
        at,
        None,
        exempt_pairs,
        options,
    )
    .map(|ev| {
        (
            ev.assumptions,
            ev.assumed_external_macros,
            ev.assumed_observed_arms,
            ev.assumed_paste_products,
        )
    })
    .map_err(|(reason, _)| reason)
}

/// Validates `outer` and returns the `DeclId` of its outermost shared
/// namespace declaration (spec/ast.md §4.3.1, WP-5224):
/// - `None` when `outer == ast.tu` (identical to [`placement_admissible`]).
/// - `Some(first_decl)` when `outer` is a namespace opening enclosing `opening`
///   whose shared declaration head (keywords, component names, and `{`) lies as
///   physical file locations in the live instance `base` strictly before `at`.
fn outer_first_decl(
    ast: &Ast,
    sm: &SourceManager,
    base: Loc,
    at: Loc,
    opening: DeclId,
    outer: DeclId,
) -> Result<Option<DeclId>, PlacementReason> {
    if outer == ast.tu {
        return Ok(None);
    }
    let Some(def) = ast.namespace_def(outer) else {
        return Err(PlacementReason::OuterNotEnclosing);
    };
    if ast.decls.get(outer).kind() != DeclKind::Namespace
        || !is_enclosing_opening(ast, opening, outer)
    {
        return Err(PlacementReason::OuterNotEnclosing);
    }
    let Some(first_def) = ast.namespace_def(def.first_decl) else {
        return Err(PlacementReason::OuterNotEnclosing);
    };
    let head_start = first_def.inline_kw.unwrap_or(first_def.namespace_kw);
    let in_base = |loc: Loc| loc.is_file() && sm.entry_bounds(loc).is_some_and(|(b, _)| b == base);
    if !in_base(head_start)
        || !in_base(def.namespace_kw)
        || !in_base(def.lbrace)
        || head_start > def.namespace_kw
        || def.namespace_kw >= def.lbrace
        || def.lbrace >= at
    {
        return Err(PlacementReason::OuterNotEnclosing);
    }
    // Validate every component of the shared nested-namespace-definition head
    // (for single openings this visits only `outer`).
    let mut comp = outer;
    loop {
        let Some(cdef) = ast.namespace_def(comp) else {
            return Err(PlacementReason::OuterNotEnclosing);
        };
        if let Some(kw) = cdef.inline_kw
            && (!in_base(kw) || kw < head_start || kw >= def.lbrace)
        {
            return Err(PlacementReason::OuterNotEnclosing);
        }
        if let Some(name) = cdef.name
            && (!in_base(name.lo)
                || !name.hi.is_file()
                || name.lo <= cdef.namespace_kw
                || name.hi < name.lo
                || name.hi > def.lbrace)
        {
            return Err(PlacementReason::OuterNotEnclosing);
        }
        if comp == def.first_decl {
            break;
        }
        comp = cdef.parent;
    }
    Ok(Some(def.first_decl))
}

fn is_enclosing_opening(ast: &Ast, mut cur: DeclId, outer: DeclId) -> bool {
    while cur != ast.tu {
        if cur == outer {
            return true;
        }
        let Some(parent) = ast.decls.lexical_ctx(cur).filter(|&p| p != cur) else {
            return false;
        };
        cur = parent;
    }
    false
}

fn check_record_flags(gaps: RecordFlags) -> Result<(), PlacementReason> {
    if gaps.contains(RecordFlags::LOC_SPACE_EXHAUSTED) || gaps.contains(RecordFlags::TRUNCATED) {
        return Err(PlacementReason::NoRecord);
    }
    Ok(())
}

impl crate::front_end::FrontEnd<'_, '_> {
    /// Checks a paste position using the unit's source and preprocessing
    /// record. See [`placement_admissible`].
    ///
    /// # Errors
    /// A refused position, or [`PlacementReason::NoRecord`] when the
    /// front-end run did not request the preprocessing record.
    pub fn placement_admissible(
        &self,
        file: FileId,
        offset: u32,
    ) -> Result<Placement, PlacementReason> {
        let pp = self.pp.record().ok_or(PlacementReason::NoRecord)?;
        placement_admissible(self.ast, self.sm, pp, file, offset)
    }

    /// Like [`Self::placement_admissible`], certifying a cut relative to
    /// `outer` by flooring step 7 at the start of R4's gap before `outer`'s
    /// declaration (WP-5224). See [`placement_admissible_in`].
    ///
    /// # Errors
    /// A refused position, [`PlacementReason::OuterNotEnclosing`], or
    /// [`PlacementReason::NoRecord`] when the front-end run did not request
    /// the preprocessing record.
    pub fn placement_admissible_in(
        &self,
        file: FileId,
        offset: u32,
        outer: DeclId,
    ) -> Result<Placement, PlacementReason> {
        let pp = self.pp.record().ok_or(PlacementReason::NoRecord)?;
        placement_admissible_in(self.ast, self.sm, pp, file, offset, outer)
    }

    /// Like [`Self::placement_admissible`], also returning the step-7
    /// skipped-include certification assumptions relied upon (WP-5271).
    ///
    /// # Errors
    /// A refused position, or [`PlacementReason::NoRecord`] when the
    /// front-end run did not request the preprocessing record.
    pub fn placement_admissible_with_evidence(
        &self,
        file: FileId,
        offset: u32,
    ) -> Result<PlacementEvidence, PlacementReason> {
        let pp = self.pp.record().ok_or(PlacementReason::NoRecord)?;
        placement_admissible_with_evidence(self.ast, self.sm, pp, file, offset)
    }

    /// Like [`Self::placement_admissible_in`], also returning the step-7
    /// certification assumptions relied upon (WP-5271, WP-5274).
    ///
    /// # Errors
    /// A refused position, [`PlacementReason::OuterNotEnclosing`], or
    /// [`PlacementReason::NoRecord`] when the front-end run did not request
    /// the preprocessing record.
    pub fn placement_admissible_in_with_evidence(
        &self,
        file: FileId,
        offset: u32,
        outer: DeclId,
    ) -> Result<PlacementEvidence, PlacementReason> {
        let pp = self.pp.record().ok_or(PlacementReason::NoRecord)?;
        placement_admissible_in_with_evidence(self.ast, self.sm, pp, file, offset, outer)
    }

    /// Like [`Self::placement_admissible_with_evidence`], accepting caller
    /// opt-in [`PlacementOptions`] (WP-5274, WP-5278).
    ///
    /// # Errors
    /// A refused position, or [`PlacementReason::NoRecord`] when the
    /// front-end run did not request the preprocessing record.
    pub fn placement_admissible_with_options(
        &self,
        file: FileId,
        offset: u32,
        options: &PlacementOptions,
    ) -> Result<PlacementEvidence, PlacementReason> {
        let pp = self.pp.record().ok_or(PlacementReason::NoRecord)?;
        placement_admissible_with_options(self.ast, self.sm, pp, file, offset, options)
    }

    /// Like [`Self::placement_admissible_in_with_evidence`], accepting caller
    /// opt-in [`PlacementOptions`] (WP-5274, WP-5278).
    ///
    /// # Errors
    /// A refused position, [`PlacementReason::OuterNotEnclosing`], or
    /// [`PlacementReason::NoRecord`] when the front-end run did not request
    /// the preprocessing record.
    pub fn placement_admissible_in_with_options(
        &self,
        file: FileId,
        offset: u32,
        outer: DeclId,
        options: &PlacementOptions,
    ) -> Result<PlacementEvidence, PlacementReason> {
        let pp = self.pp.record().ok_or(PlacementReason::NoRecord)?;
        placement_admissible_in_with_options(self.ast, self.sm, pp, file, offset, outer, options)
    }

    /// Liveness of a position in every entered instance of its file
    /// (WP-5412). See [`position_liveness`].
    ///
    /// # Errors
    /// As [`position_liveness`], and [`PlacementReason::NoRecord`] when the
    /// front-end run did not request the preprocessing record.
    pub fn position_liveness(
        &self,
        file: FileId,
        offset: u32,
    ) -> Result<PositionLiveness, PlacementReason> {
        let pp = self.pp.record().ok_or(PlacementReason::NoRecord)?;
        position_liveness(self.ast, self.sm, pp, file, offset)
    }

    /// Diagnostic-only multi-hazard query for a TU-wide placement cut
    /// (spec/ast.md §4.3.1, WP-5294). See [`placement_hazards`].
    #[must_use]
    pub fn placement_hazards(
        &self,
        file: FileId,
        offset: u32,
        options: &PlacementOptions,
    ) -> PlacementHazardReport {
        self.placement_hazards_in(file, offset, self.ast.tu, options)
    }

    /// Diagnostic-only multi-hazard query for a scoped placement cut relative
    /// to `outer` (spec/ast.md §4.3.1, WP-5294). See [`placement_hazards_in`].
    #[must_use]
    pub fn placement_hazards_in(
        &self,
        file: FileId,
        offset: u32,
        outer: DeclId,
        options: &PlacementOptions,
    ) -> PlacementHazardReport {
        let Some(pp) = self.pp.record() else {
            return PlacementHazardReport {
                verdict: Err(PlacementReason::NoRecord),
                hazards: vec![PlacementHazard::gap_or_boundary(PlacementReason::NoRecord, None)],
                first_unknown_a5: None,
            };
        };
        placement_hazards_in(self.ast, self.sm, pp, file, offset, outer, options)
    }

    /// The witness of a TU-wide cut refused with
    /// [`PlacementReason::UnknownText`] (WP-5420). See
    /// [`placement_unknown_text_witness`].
    #[must_use]
    pub fn placement_unknown_text_witness(
        &self,
        file: FileId,
        offset: u32,
        options: &PlacementOptions,
    ) -> Option<UnknownTextWitness> {
        self.placement_unknown_text_witness_in(file, offset, self.ast.tu, options)
    }

    /// The witness of a cut relative to `outer` refused with
    /// [`PlacementReason::UnknownText`] (WP-5420). See
    /// [`placement_unknown_text_witness_in`].
    #[must_use]
    pub fn placement_unknown_text_witness_in(
        &self,
        file: FileId,
        offset: u32,
        outer: DeclId,
        options: &PlacementOptions,
    ) -> Option<UnknownTextWitness> {
        self.placement_hazards_in(file, offset, outer, options).unknown_text_witness().cloned()
    }

    /// Evaluates whether external macro `name` is head-neutral across this
    /// compile command (spec/ast.md §4.3.1, WP-5278). Returns
    /// [`ExternalMacroNeutrality::Unknown`] with
    /// [`UnknownNeutralityReason::IncompleteRecord`] when the run did not
    /// request a full preprocessing record.
    #[must_use]
    pub fn external_macro_neutrality(&self, name: &str) -> ExternalMacroNeutrality {
        let Some(pp) = self.pp.record() else {
            return ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::IncompleteRecord);
        };
        external_macro_neutrality(self.ast, self.sm, pp, name)
    }

    /// Like [`Self::external_macro_neutrality`], accepting caller opt-in
    /// [`PlacementOptions`] and returning [`ExternalMacroNeutralityEvidence`]
    /// (spec/ast.md §4.3.1, WP-5282).
    #[must_use]
    pub fn external_macro_neutrality_with_options(
        &self,
        name: &str,
        options: &PlacementOptions,
    ) -> ExternalMacroNeutralityEvidence {
        let Some(pp) = self.pp.record() else {
            return ExternalMacroNeutralityEvidence {
                unknown_provenance: config_scope::provenance::neutrality(
                    self.ast,
                    self.sm,
                    None,
                    name,
                    options,
                    &ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::IncompleteRecord),
                ),
                verdict: ExternalMacroNeutrality::Unknown(
                    UnknownNeutralityReason::IncompleteRecord,
                ),
                assumptions: PlacementAssumptions::NONE,
                assumed_observed_arms: AssumedObservedArms::None,
                assumed_paste_products: AssumedPasteProducts::None,
            };
        };
        external_macro_neutrality_with_options(self.ast, self.sm, pp, name, options)
    }

    /// Query command-local macro evidence in the requested order.
    #[must_use]
    pub fn macro_name_status(
        &self,
        names: &[&str],
        options: &PlacementOptions,
    ) -> Vec<MacroNameStatusEvidence> {
        let Some(pp) = self.pp.record() else {
            return vec![
                MacroNameStatusEvidence {
                    verdict: MacroNameStatus::Unknown(UnknownNeutralityReason::IncompleteRecord),
                    assumptions: PlacementAssumptions::NONE,
                    assumed_observed_arms: AssumedObservedArms::None
                };
                names.len()
            ];
        };
        macro_name_status(self.ast, self.sm, pp, names, options)
    }

    /// Query all sites of a paste name in the current command.
    #[must_use]
    pub fn paste_closure(&self, name: &str) -> PasteClosure {
        self.pp
            .record()
            .map_or_else(PasteClosure::default, |pp| paste_closure(self.ast, self.sm, pp, name))
    }

    /// Returns every macro name observed in this compile command that is proven
    /// [`ExternalMacroNeutrality::NonNeutral`], mapped to its first
    /// [`NonNeutralMacroProvenance`] (spec/ast.md §4.3.1, WP-5278). Empty when
    /// the run did not request a full preprocessing record.
    #[must_use]
    pub fn non_neutral_external_macros(&self) -> BTreeMap<String, NonNeutralMacroProvenance> {
        let Some(pp) = self.pp.record() else {
            return BTreeMap::new();
        };
        non_neutral_external_macros(self.ast, self.sm, pp)
    }
}

pub(crate) fn source_instances(sm: &SourceManager, pp: &PpRecord) -> PlacementSources {
    let mut src = PlacementSources::default();
    if let Some(file) = pp.main_file() {
        src.files.entry(file).or_default().instances.push(sm.loc(file, 0));
    }
    for r in pp.incs() {
        let Some(file) = r.file else { continue };
        let entry = src.files.entry(file).or_default();
        if r.kind != IncKind::Embed {
            entry.includes += 1;
        }
        match r.outcome {
            IncOutcome::Entered { base } => {
                entry.instances.push(base);
                src.entries.insert(base, r.directive());
            }
            IncOutcome::Imported => entry.precompiled = true,
            _ => {}
        }
    }
    for image in pp.images() {
        for &file in &image.files {
            src.files.entry(file).or_default().precompiled = true;
        }
    }
    for &at in pp.onces() {
        if let Some((file, _)) = sm.offset_of(sm.expansion_loc(at)) {
            src.files.entry(file).or_default().once = true;
        }
    }
    src
}

/// The innermost conditional group that a paste at `at` (with a newline on
/// each side) falls into. A paste at the `#` of a continuing or closing
/// conditional directive (`#elif*`, `#else`, `#endif`) lands at the end of the
/// branch that directive closes rather than outside the conditional.
fn paste_cond_at(sm: &SourceManager, pp: &PpRecord, base: Loc, at: Loc) -> Option<CondIx> {
    if let Some(prev) = at.to_raw().checked_sub(1).map(Loc::from_raw).filter(|&p| p >= base)
        && let Some(c) = pp.cond_at(sm, prev)
        && pp.cond(c).next().is_some_and(|n| pp.cond(n).hash == at)
    {
        return Some(c);
    }
    pp.cond_at(sm, at)
}

fn condition_stack<'a>(
    sm: &SourceManager,
    pp: &'a PpRecord,
    base: Loc,
    at: Loc,
) -> impl Iterator<Item = CondIx> + 'a {
    std::iter::successors(paste_cond_at(sm, pp, base, at), move |&c| pp.enclosing(c))
}

pub(crate) fn is_live(sm: &SourceManager, pp: &PpRecord, base: Loc, at: Loc) -> bool {
    condition_stack(sm, pp, base, at).all(|c| pp.cond(c).outcome() == CondOutcome::Taken)
}

/// A top-level header has its own file text for the translation-unit
/// opening. In a nested include, cutting and pasting across the boundary
/// would use a scope whose opening is in a different file.
fn check_scope_of_inclusions(
    ast: &Ast,
    sm: &SourceManager,
    index: &PlacementIndex,
    mut base: Loc,
) -> Result<(), PlacementReason> {
    while let Some(inc) = index.sources.entries.get(&base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < base) else {
            return Err(PlacementReason::OpeningSpansFiles);
        };
        if index.scope_at(hash).is_some()
            || index.neighbours(ast.tu, parent, hash).0.is_some_and(|m| hash <= m.span.hi)
        {
            return Err(PlacementReason::OpeningSpansFiles);
        }
        base = parent;
    }
    Ok(())
}

/// The source gap check of steps 1 to 6: every live token in `gap` outside
/// directives and empty macro invocations is unknown text, except a `;`
/// that does not straddle `at`. An `UnknownText` refusal carries its
/// witness (WP-5420): the gap, and the first unaccounted live token with
/// its class, or the structural cause.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn check_gap(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    opening: DeclId,
    gap: Span,
    at: Loc,
    empty_macros: impl Iterator<Item = Span>,
) -> Result<(), Refusal> {
    use PlacementReason as R;
    let gap_site = || unknown_text::site_of(sm, gap.lo, gap.hi);
    if !(gap.lo <= at && at <= gap.hi) {
        return Err(Refusal::structural(Utc::AtOutsideGap, gap_site()));
    }
    if sm.same_entry_distance(gap.lo, gap.hi).is_none() {
        return Err(Refusal::structural(Utc::GapCrossesFiles, gap_site()));
    }
    let (Some((file, lo)), Some((_, hi))) = (sm.offset_of(gap.lo), sm.offset_of(gap.hi)) else {
        return Err(Refusal::structural(Utc::GapCrossesFiles, gap_site()));
    };
    let text = sm.text(file);
    if !text.is_char_boundary(lo as usize) || !text.is_char_boundary(hi as usize) {
        return Err(Refusal::structural(Utc::NotCharBoundary, gap_site()));
    }
    let base = Loc::from_raw(gap.lo.to_raw() - lo);
    let opts = ast.placement_lex_options.ok_or(R::NoRecord)?;
    let mut lexer = Lexer::new_in_range(sm, ast.symbols(), file, lo..hi, base, opts);
    lexer.set_start_of_line(lo == 0);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(true);
    // `(raw_lo, start)`: `raw_lo` precedes any leading Phase-2 line splice,
    // while `start` defaults to `#`'s physical byte (`tok_lo`). Continuing and
    // closing conditionals (`#else`, `#elif*`, `#endif`) switch `start` back to
    // `raw_lo` so they stay aligned with `PpRecord` and a spliced `#` stays
    // `InsideDirective` without bypassing preceding-branch liveness (WP-5283).
    let mut directive: Option<(Loc, Loc)> = None;
    let mut directive_name = false;
    let mut empty_until = Loc::INVALID;
    let mut empty_macros = empty_macros.peekable();
    // The first unaccounted live token: `(lo, hi, spelling, invalid)`.
    let mut unknown: Option<(Loc, Loc, String, bool)> = None;
    let at_splice_start = |loc| {
        sm.offset_of(loc)
            .is_some_and(|(_, o)| precedes_line_splice(text, o as usize, opts.trigraphs))
    };
    loop {
        let token = lexer.next();
        if lexer.take_comments().into_iter().any(|span| comment_covers_at(sm, text, opts, span, at))
        {
            return Err(R::InsideComment.into());
        }
        if token.kind == TokKind::Eof {
            break;
        }
        if let Some((raw_lo, start)) = directive {
            if token.kind == TokKind::Eod {
                let eod = token.span.lo;
                let end = logical_newline(sm, eod).unwrap_or(eod);
                if (start < at && at < eod)
                    || (eod < at && at <= end)
                    || (at == eod && at_splice_start(eod))
                {
                    return Err(R::InsideDirective.into());
                }
                directive = None;
                directive_name = false;
            } else if directive_name {
                if let TokKind::Identifier(id) = token.kind {
                    match ast.symbols().as_str(id) {
                        "include" | "include_next" | "import" | "embed" => {
                            lexer.set_mode(LexMode::HeaderName);
                        }
                        "else" | "elif" | "elifdef" | "elifndef" | "endif" => {
                            directive = Some((raw_lo, raw_lo));
                        }
                        _ => {}
                    }
                }
                directive_name = false;
            }
            continue;
        }
        let tok_lo = after_leading_splices(sm, token.span.lo, opts);
        while empty_macros.peek().is_some_and(|span| span.lo <= tok_lo) {
            if let Some(span) = empty_macros.next().filter(|s| s.lo == tok_lo) {
                empty_until = span.hi;
            }
        }
        if tok_lo < empty_until {
            continue;
        }
        if token.kind == TokKind::Punct(Punct::Hash)
            && token.flags.contains(TokFlags::START_OF_LINE)
        {
            lexer.set_in_directive(true);
            directive_name = true;
            directive = Some((token.span.lo, tok_lo));
        } else if unknown.is_none()
            && !(token.kind == TokKind::Punct(Punct::Semi) && (at <= tok_lo || at >= token.span.hi))
            && is_live(sm, pp, base, tok_lo)
        {
            let invalid = matches!(token.kind, TokKind::Other(_) | TokKind::Unknown);
            unknown = Some((tok_lo, token.span.hi, lexer.spelling(&token).into_owned(), invalid));
        }
    }
    let invalid_token = lexer.take_diagnostics().into_iter().find(|diag| {
        diag.kind.severity() == kiln_lex::LexSeverity::Error && is_live(sm, pp, base, diag.span.lo)
    });
    let at_off = sm.offset_of(at).map_or(lo, |(_, o)| o) as usize;
    let token = |lo: Loc, hi: Loc, spelling: String| {
        unknown_text::site_of(sm, lo, hi).map(|site| UnknownTextToken { site, spelling })
    };
    let witness = if let Some((tok_lo, tok_hi, spelling, invalid)) = unknown {
        let class = unknown_text::classify_gap_token(
            ast,
            sm,
            index,
            opening,
            gap.hi,
            (tok_lo, &spelling, invalid),
        );
        Some((class, token(tok_lo, tok_hi, spelling)))
    } else if let Some(diag) = invalid_token {
        let spelling = sm.span_text(diag.span).unwrap_or_default().to_owned();
        Some((Utc::InvalidToken, token(diag.span.lo, diag.span.hi, spelling)))
    } else if is_inside_line_splice(text, lo as usize, at_off, opts.trigraphs) {
        Some((Utc::LineSplice, None))
    } else {
        None
    };
    match witness {
        Some((class, token)) => Err(Refusal::unknown(UnknownTextWitness {
            rule: PlacementHazardRule::GapOrBoundary,
            class,
            gap: gap_site(),
            token,
        })),
        None => Ok(()),
    }
}

fn comment_covers_at(
    sm: &SourceManager,
    text: &str,
    opts: kiln_lex::LexOptions,
    span: Span,
    at: Loc,
) -> bool {
    span.lo < at
        && (at < span.hi
            || (sm.span_text(span).is_some_and(|t| {
                kiln_lex::clean(t, TokKind::Comment, opts.trigraphs).starts_with("//")
            }) && (logical_newline(sm, span.hi).is_some_and(|end| span.hi <= at && at <= end)
                || (at == span.hi
                    && sm.offset_of(at).is_some_and(|(_, o)| {
                        precedes_line_splice(text, o as usize, opts.trigraphs)
                    })))))
}

/// Whether `offset` lies strictly inside a Phase-2 line splice (`\`, or `??/`
/// with `trigraphs`, followed by optional horizontal whitespace and a line
/// terminator) starting at or after `lo`.
fn is_inside_line_splice(text: &str, lo: usize, offset: usize, trigraphs: bool) -> bool {
    if offset <= lo {
        return false;
    }
    let bytes = text.as_bytes();
    let check_from = |start: usize| {
        start >= lo
            && kiln_lex::line_splice_end(text, start, trigraphs)
                .is_some_and(|end| start < offset && offset < end)
    };
    if trigraphs
        && ((offset >= 1 && check_from(offset - 1)) || (offset >= 2 && check_from(offset - 2)))
    {
        return true;
    }
    let mut p = offset;
    if p > lo
        && let (Some(&prev), Some(&cur)) = (bytes.get(p - 1), bytes.get(p))
        && ((prev == b'\r' && cur == b'\n') || (prev == b'\n' && cur == b'\r'))
    {
        p -= 1;
    }
    while p > lo && bytes.get(p - 1).is_some_and(|&b| matches!(b, b' ' | b'\t' | 0x0B | 0x0C)) {
        p -= 1;
    }
    (p >= 1 && check_from(p - 1)) || (trigraphs && p >= 3 && check_from(p - 3))
}

/// Whether inserting a leading `\n` at `offset` would form a Phase-2 line
/// splice with a trailing `\` (or trigraph `??/`), optionally followed by
/// horizontal/vertical whitespace (` `, `\t`, `\v`, `\f`) and/or a lone `\r`.
pub(crate) fn precedes_line_splice(text: &str, offset: usize, trigraphs: bool) -> bool {
    let mut prefix = &text.as_bytes()[..offset];
    if let Some(rest) = prefix.strip_suffix(b"\r") {
        prefix = rest;
    }
    while let [rest @ .., b' ' | b'\t' | 0x0B | 0x0C] = prefix {
        prefix = rest;
    }
    prefix.ends_with(b"\\") || (trigraphs && prefix.ends_with(b"??/"))
}

/// The last byte of a logical newline, including a CRLF terminator.
fn logical_newline(sm: &SourceManager, start: Loc) -> Option<Loc> {
    let (file, offset) = sm.offset_of(start)?;
    match sm.text(file).as_bytes().get(offset as usize..)? {
        [b'\r', b'\n', ..] => Some(start.with_offset(1)),
        [b'\r' | b'\n', ..] => Some(start),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{PlacementReason, RecordFlags, check_record_flags};

    #[test]
    fn truncated_records_have_no_usable_placement_evidence() {
        assert_eq!(check_record_flags(RecordFlags::TRUNCATED), Err(PlacementReason::NoRecord));
    }

    #[test]
    fn exhausted_location_space_has_no_usable_placement_evidence() {
        assert_eq!(
            check_record_flags(RecordFlags::LOC_SPACE_EXHAUSTED),
            Err(PlacementReason::NoRecord)
        );
    }
}
