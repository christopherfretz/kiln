//! Transient macro-state evidence for namespace-view placement checks.

use crate::fx::FxHashMap;
use crate::symbol::Symbol;
use crate::{FileId, Loc, Span};

/// The state of a macro name at a translation point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MacroState {
    /// The name has no active macro definition.
    #[default]
    Undefined,
    /// The identity of an active definition. Identities are comparable
    /// within one translation unit.
    Defined(u32),
}

/// A continuously active piece of a source file instance.
#[derive(Clone, Debug)]
pub struct MacroRun {
    /// Inclusive endpoints of the source positions in this piece.
    pub span: Span,
    /// Start of the file instance that owns this piece.
    pub base: Loc,
    /// Physical source buffer shared by all instances of its text.
    pub file: FileId,
    /// Include directive that entered this file instance, if any.
    pub included_from: Loc,
    /// State epoch on entry to the piece.
    pub initial: u32,
    /// Indices of the macro state changes inside this piece.
    pub points: std::ops::Range<usize>,
    /// Whether this piece belongs to the main unit, including its headers.
    pub main_unit: bool,
}

impl MacroRun {
    /// The byte offset of a location known to be in this file instance.
    pub fn offset_of(&self, at: Loc) -> u32 {
        at.to_raw() - self.base.to_raw()
    }
}

/// A position-sensitive macro use and whether its literal can safely vary.
#[derive(Clone, Copy, Debug)]
pub struct PositionUse {
    /// The position-sensitive token or the range of its outermost invocation.
    pub span: Span,
    /// Deleting this expansion changes the expansion order of kept text.
    pub counter: bool,
}

/// A position-sensitive expansion in a physical buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacroHazard {
    /// The byte offset of the expansion's start.
    pub start: u32,
    /// The byte offset of the expansion's end.
    pub end: u32,
    /// Its actual inclusion range, for testing whether the view removes it.
    pub span: Span,
    /// Reaches a directive, token paste, or executed `_Pragma`, so it cannot
    /// vary even inside a moved function body.
    pub preprocessing: bool,
}

/// An executed `#line` or GNU linemarker directive in a file instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineReset {
    /// Location of the directive's `#` token in its file instance.
    pub directive: Loc,
    /// First location where the reset presumed line number applies
    /// (immediately after the directive's newline), in the same file instance.
    pub effective: Loc,
}

/// The translation's macro states and the source locations they apply to.
/// The record is transient and is built only for namespace-view source data.
#[derive(Clone, Debug, Default)]
pub struct MacroHistory {
    /// Actual state changes, per name in translation order.
    pub events: FxHashMap<Symbol, Vec<(u32, MacroState)>>,
    /// Source locations of the state changes in each active file piece.
    pub points: Vec<(Loc, u32)>,
    /// Active pieces in source-location order.
    pub runs: Vec<MacroRun>,
    /// Candidate identifier occurrences, grouped by file location.
    pub names: Vec<(Loc, Symbol)>,
    /// Macro invocations by source position and definition identity.
    pub expansions: Vec<(Loc, u32)>,
    /// Relevant replacement-list names, indexed by definition identity
    /// minus one.
    pub definition_names: Vec<Vec<Symbol>>,
    /// Position-sensitive expansions, sorted by file location.
    pub positions: Vec<PositionUse>,
    /// Shift-sensitive kept expansions (directives, pastes, `_Pragma`, and
    /// `__LINE__`) by physical file, sorted by the byte offsets of their ends.
    pub kept_hazards: FxHashMap<FileId, Vec<MacroHazard>>,
    /// Counter expansions by physical file, sorted by the byte offsets
    /// of their ends.
    pub counter_sites: FxHashMap<FileId, Vec<MacroHazard>>,
    /// Executed `#line` / GNU linemarker directives, sorted by directive location.
    pub line_resets: Vec<LineReset>,
    /// Identifier for the generated `namespace` token, if ever a macro.
    pub namespace_macro: Option<Symbol>,
    /// Identifier for the generated `inline` token, if ever a macro.
    pub inline_macro: Option<Symbol>,
}

impl MacroHistory {
    /// Finds the epoch at an ordinary file-text location.
    pub fn epoch_at(&self, at: Loc) -> Option<u32> {
        Some(self.epoch_in(self.run_at(at)?, at))
    }

    /// The active file piece containing a source position.
    pub fn run_at(&self, at: Loc) -> Option<&MacroRun> {
        let i = self.runs.partition_point(|r| r.span.lo <= at).checked_sub(1)?;
        let run = &self.runs[i];
        (at <= run.span.hi).then_some(run)
    }

    /// Position-dependent expansions whose end lies strictly after a byte
    /// offset (so an edit at or before that byte can shift them), across all
    /// inclusions of the physical file.
    pub fn hazards_after(&self, file: FileId, offset: u32) -> &[MacroHazard] {
        let Some(sites) = self.kept_hazards.get(&file) else { return &[] };
        &sites[sites.partition_point(|site| site.end <= offset)..]
    }

    /// Whether an executed `#line` or GNU linemarker directive in `site`'s own
    /// file instance lies strictly after physical byte offset `edit_end` and
    /// takes effect at or before `site.span.lo`, shielding `site` from line
    /// shifts caused by edits at or before `edit_end`.
    pub fn has_line_reset_between(&self, site: MacroHazard, edit_end: u32) -> bool {
        self.has_line_reset_between_range(site.start, site.span.lo, edit_end)
    }

    /// Whether an executed `#line` or GNU linemarker directive in the file
    /// instance of `site_lo` (at physical byte offset `start`) lies strictly
    /// after physical byte offset `edit_end` and takes effect (after its
    /// terminating newline) at or before `site_lo`.
    pub fn has_line_reset_between_range(&self, start: u32, site_lo: Loc, edit_end: u32) -> bool {
        if self.line_resets.is_empty() || edit_end >= start {
            return false;
        }
        let Some(base_raw) = site_lo.to_raw().checked_sub(start) else {
            return false;
        };
        let edit_loc = Loc::from_raw(base_raw + edit_end);
        let i = self.line_resets.partition_point(|r| r.directive <= edit_loc);
        self.line_resets.get(i).is_some_and(|r| r.effective <= site_lo)
    }

    /// Whether a counter expansion in any inclusion overlaps the given
    /// half-open byte range.
    pub fn counter_in(&self, file: FileId, start: u32, end: u32) -> bool {
        let Some(sites) = self.counter_sites.get(&file) else { return false };
        let first = sites.partition_point(|site| site.end <= start);
        sites[first..].iter().any(|site| site.start < end)
    }

    /// Finds the epoch at a point in a known file piece.
    pub fn epoch_in(&self, run: &MacroRun, at: Loc) -> u32 {
        let changes = &self.points[run.points.clone()];
        let i = changes.partition_point(|&(loc, _)| loc <= at);
        changes.get(i.wrapping_sub(1)).map_or(run.initial, |&(_, epoch)| epoch)
    }

    /// The state of this name at a known epoch.
    pub fn state_at(&self, name: Symbol, epoch: u32) -> MacroState {
        self.events
            .get(&name)
            .and_then(|events| {
                let at = events.partition_point(|&(e, _)| e <= epoch).checked_sub(1)?;
                Some(events[at].1)
            })
            .unwrap_or_default()
    }

    /// Whether the state equals `expected` throughout an inclusive
    /// interval of translation epochs. Equal redefinitions produce no event.
    pub fn state_through(
        &self,
        name: Symbol,
        from: u32,
        through: u32,
        expected: MacroState,
    ) -> bool {
        let Some(events) = self.events.get(&name) else {
            return expected == MacroState::Undefined;
        };
        let at = events.partition_point(|&(epoch, _)| epoch <= from);
        let initial = events.get(at.wrapping_sub(1)).map_or(MacroState::Undefined, |e| e.1);
        initial == expected && events.get(at).is_none_or(|&(epoch, _)| epoch > through)
    }
}
