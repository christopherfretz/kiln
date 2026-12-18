//! A7 receipts and command-local evidence (spec/ast.md §4.3.1).
use std::collections::BTreeSet;

use super::{AssumedObservedArms, PlacementAssumptions, UnknownNeutralityReason};
use kiln_source::Loc;

/// Policy for closing user token pastes. In both opt-in modes the caller
/// must establish absence of each reported plain name in every command.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum A7PasteProductPolicy {
    /// Keep the ordinary static and platform paste rules.
    #[default]
    Off,
    /// Admit only products already proved absent across the build.
    Allowlist(BTreeSet<String>),
    /// Collect the names to verify across the build before replay.
    DiscoverAll,
}

/// Complete set of plain pasted identifiers assumed absent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AssumedPasteProducts {
    /// No plain names. The A7 bit can still be set for a number or leaf.
    #[default]
    None,
    /// Names the caller must check with `macro_name_status`.
    Known(BTreeSet<String>),
}

impl AssumedPasteProducts {
    /// Whether no plain names were required.
    #[must_use]
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// The complete set when a plain name was required.
    #[must_use]
    pub const fn known(&self) -> Option<&BTreeSet<String>> {
        match self {
            Self::None => None,
            Self::Known(s) => Some(s),
        }
    }

    /// Accumulate a second cut's requirements.
    pub fn merge(&mut self, other: &Self) {
        if let Self::Known(names) = other {
            match self {
                Self::None => *self = other.clone(),
                Self::Known(s) => s.extend(names.iter().cloned()),
            }
        }
    }

    /// Combine two cuts without changing either receipt.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        let mut out = self.clone();
        out.merge(other);
        out
    }
}

/// Which kind of evidence prevents proving absence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MacroNamePresenceKind {
    /// A read definition.
    Defined,
    /// An explicit undefinition.
    Undefined,
    /// A conditional test, including a derived spelling.
    Tested,
    /// A command-line definition or undefinition.
    CommandLine,
    /// A platform definition.
    Platform,
    /// A predefined macro or preprocessing operator.
    Builtin,
    /// A macro-state pragma.
    PushPop,
}

/// A witness to macro-name presence in read text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MacroNamePresence {
    /// Kind of evidence.
    pub kind: MacroNamePresenceKind,
    /// Physical file, or a synthetic source name.
    pub file: String,
    /// Physical line number, zero for an unavailable location.
    pub line: u32,
    /// Source location, invalid if the evidence has no recorded location.
    pub loc: Loc,
    /// Whether this spelling was live.
    pub live: bool,
}

/// Command-local status of a product spelling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MacroNameStatus {
    /// No macro evidence in a complete command. Never answered for a
    /// command with a preprocessing error or whose preprocessing stopped
    /// early at a fatal error (WP-5424).
    Absent,
    /// The name cannot be treated as absent.
    Present(MacroNamePresence),
    /// An incomplete record, a command whose text was not all read, or a
    /// test that cannot be replayed.
    Unknown(UnknownNeutralityReason),
}

/// One result in the caller's query order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroNameStatusEvidence {
    /// Status of the requested spelling.
    pub verdict: MacroNameStatus,
    /// Assumptions used in this absence proof.
    pub assumptions: PlacementAssumptions,
    /// Excluded include sites when using A6.
    pub assumed_observed_arms: AssumedObservedArms,
}

/// Classification after concatenation and before rescan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteProductClass {
    /// A preprocessing number.
    Number,
    /// An identifier whose absence needs database verification.
    Plain,
    /// A fixed object-like name with an inert replacement list.
    Leaf,
}

/// One complete token produced by a maximal paste chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasteProduct {
    /// Token spelling.
    pub spelling: String,
    /// Proof used for its rescan.
    pub class: PasteProductClass,
}

/// What prevented the proof of a paste site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteUnclosed {
    /// Unmodelled shape or inconsistent definitions.
    IrregularDefinition,
    /// No complete direct call at this site.
    IrregularSite,
    /// A paste argument is not one admissible token.
    ArgumentNotOneToken,
    /// A paste argument has macro evidence.
    ArgumentIsMacro,
    /// A caller supplied a parameter instead of a literal token.
    ArgumentForwarded,
    /// Some order of concatenation fails.
    ProductNotOneToken,
    /// Scope token or preprocessing operator.
    ProductScopeToken,
    /// Implementation-reserved spelling.
    ProductReserved,
    /// Macro evidence for a product other than a fixed inert leaf.
    ProductHasEntry(MacroNamePresence),
    /// A conditional paste can form this name or its reach proof is incomplete.
    DerivedTestTaint,
    /// A platform paste requires Rule P.
    PlatformPaste,
}

/// Where the invocation tokens came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteSiteKind {
    /// Ordinary source tokens.
    Text,
    /// Literal call in a replacement list.
    Body {
        /// Enclosing definition.
        of: String,
    },
    /// Other directive. No A7 proof applies.
    Directive,
}

/// Per-site evidence for a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasteSite {
    /// Physical source.
    pub file: String,
    /// Half-open byte interval in the source.
    pub byte_range: (u32, u32),
    /// Syntactic context.
    pub kind: PasteSiteKind,
    /// Whether this site belongs to a live arm.
    pub live: bool,
    /// All possible products or the first obstruction.
    pub outcome: Result<Vec<PasteProduct>, PasteUnclosed>,
}

/// All direct sites of one name in the command, independent of cut position.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasteClosure {
    /// Whether every pasting definition has regular shape.
    pub regular: bool,
    /// Sites including non-live alternatives.
    pub sites: Vec<PasteSite>,
    /// Complete plain set, absent when any site cannot be closed.
    pub products: Option<BTreeSet<String>>,
}
