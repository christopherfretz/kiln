//! Observed-unit placement scope: instance keys, position liveness and the
//! scope witness (A8, spec/ast.md §4.3.1, WP-5412).
//!
//! An A8 answer promises the observed claim for one compile command: the
//! position is live in exactly one entered instance of the file, steps 1 to 6
//! hold there, and the enclosing namespace openings are the witness. A
//! caller that asks every command of a closed build compares the answers
//! (the agreement rule of the design note).

use std::fmt;
use std::path::{Component, Path, PathBuf};

use kiln_ast::ns_placement::PlacementIndex;
use kiln_ast::{Ast, DeclId};
use kiln_pp::{CondIx, CondKind, CondOutcome, IncContext, IncOutcome, PpRecord};
use kiln_source::fx::FxHashMap;
use kiln_source::{FileId, Loc, SourceManager};

use super::{
    ArmLiveness, PlacementHazardArm, PlacementReason, PlacementSite, check_record_flags,
    condition_stack, is_live, source_instances,
};

/// The bytes of one source file: its decoded length and content hash
/// (`kiln_source::hash::content_hash`, FNV-1a 64).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileContentId {
    /// Length of the decoded text in bytes.
    pub len: u32,
    /// FNV-1a 64 hash of the decoded text.
    pub hash: u64,
}

impl FileContentId {
    fn of(sm: &SourceManager, file: FileId) -> Option<Self> {
        let len = sm.file_len(file)?;
        Some(Self { len, hash: kiln_source::hash::content_hash(sm.text(file).as_bytes()) })
    }
}

/// One entry of a file in one compile command, named by the inclusion
/// directives that entered it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstanceKey {
    /// Name of the entered file.
    pub file: String,
    /// The directives that entered this instance, innermost first, out to
    /// the main file (or the predefines buffer for a `-include`). Empty for
    /// the main file.
    pub path: Vec<PlacementSite>,
    /// `path[..anchor]` is the cross-unit identity: the shortest prefix that
    /// ends in a file with exactly one entered instance in this command.
    /// `0` when there is none; such a key compares only between commands
    /// with the same main file.
    pub anchor: u32,
    /// `false` for a header kiln lexed but this command never entered.
    pub entered: bool,
}

impl InstanceKey {
    /// The anchored path, the part of the key that compares across
    /// commands, or `None` when the key has no anchor.
    #[must_use]
    pub fn anchored(&self) -> Option<&[PlacementSite]> {
        let n = usize::try_from(self.anchor).ok()?;
        if n == 0 { None } else { self.path.get(..n) }
    }
}

/// Where an observed event lies relative to the cut, in translation-unit
/// order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CutOrder {
    /// The event ends before the cut.
    Before,
    /// The conditional group contains the cut, or the include is on the
    /// cut's includer path.
    Encloses,
    /// The event begins after the cut.
    After,
}

/// One conditional arm as observed in one instance.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArmObservation {
    /// The instance the arm was observed in.
    pub instance: InstanceKey,
    /// The arm, with its liveness in `instance`.
    pub arm: PlacementHazardArm,
    /// The arm's position relative to the cut.
    pub order: CutOrder,
}

/// All arms of one conditional chain, as observed in one instance
/// (WP-5416).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChainObservation {
    /// The instance the chain was observed in.
    pub instance: InstanceKey,
    /// The chain's opening directive.
    pub opener: PlacementSite,
    /// Every arm of the chain (an implicit `#else` included), each with its
    /// liveness in `instance`.
    pub arms: Vec<PlacementHazardArm>,
    /// The chain's position relative to the cut.
    pub order: CutOrder,
}

/// What a unit must observe for an A8 record to hold there without the
/// agreement rule (WP-5416). The agreement rule implies every obligation;
/// the narrower forms let a caller sort its assumptions into uniform and
/// varying ones by comparing answers.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObservedObligation {
    /// Holds in a unit whose answer reports an equal observation for this
    /// chain in the instance with the same anchored key.
    ChainState(ChainObservation),
    /// Holds in a unit that reports the same include site, in the instance
    /// with the same anchored key, entered or skipped alike.
    ///
    /// Reserved: kiln does not produce it yet (WP-5416), so a caller must
    /// not expect it; a finding about one include directive records
    /// [`ObservedObligation::Agreement`], which is always sound. The variant
    /// exists so that producing it later is no API break.
    IncludeState {
        /// The instance that holds the include directive.
        instance: InstanceKey,
        /// The include directive.
        site: PlacementSite,
        /// Whether the unit entered a file at `site` in `instance`.
        entered: bool,
        /// The directive's position relative to the cut.
        order: CutOrder,
    },
    /// Nothing narrower can be stated: covered by the agreement rule only.
    Agreement,
}

/// The A8 part of one hazard-report finding (WP-5416): where it was raised
/// and what a unit must observe for it to hold.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObservedHazard {
    /// The instance of the raising site; `None` for a finding with no site
    /// in source text.
    pub instance: Option<InstanceKey>,
    /// The raising site's position relative to the cut (`Encloses` for a
    /// finding about the whole unit or a whole instance on the cut's
    /// includer path).
    pub order: CutOrder,
    /// The narrowest obligation kiln can state for this finding.
    pub obligation: ObservedObligation,
    /// `true` when fleet scope would refuse on this finding.
    pub demoted: bool,
}

/// One enclosing namespace opening of a cut, as physical tokens.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WitnessOpening {
    /// Byte offset of the first head token (`inline` or `namespace`).
    pub head: u32,
    /// Byte offset of the opening `{`.
    pub brace: u32,
    /// The component's name as the command's AST names it; `None` when
    /// unnamed.
    pub name: Option<String>,
    /// Whether the command's AST makes the component an inline namespace
    /// (`[namespace.def.general]/3`): read from the namespace like `name`,
    /// so a reopening that does not spell `inline` of a namespace first
    /// declared inline counts, and the keyword alone does not decide it.
    pub inline: bool,
}

/// The namespace openings that enclose an admitted cut.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScopeWitness {
    /// Name of the cut's file.
    pub file: String,
    /// Content identity of the cut's file.
    pub content: FileContentId,
    /// The cut's decoded byte offset.
    pub offset: u32,
    /// The enclosing openings, outermost first; from `outer` for the `_in`
    /// forms. Empty at translation-unit scope.
    pub openings: Vec<WitnessOpening>,
}

/// Liveness of a position in one entered instance.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstanceLiveness {
    /// The instance.
    pub instance: InstanceKey,
    /// Whether the position is live text in `instance`.
    pub live: bool,
    /// The outermost arm not taken around the position, when dead.
    pub dead_arm: Option<ArmObservation>,
}

/// Liveness of one position in every entered instance of its file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PositionLiveness {
    /// Name of the file.
    pub file: String,
    /// Content identity of the file.
    pub content: FileContentId,
    /// Every entered source instance, in translation-unit order. Empty
    /// when the command entered the file from no source text.
    pub instances: Vec<InstanceLiveness>,
    /// The command reads the file through precompiled input (a module
    /// image, a restored snapshot prefix or a partial location table).
    pub precompiled: bool,
}

impl PositionLiveness {
    /// The instances in which the position is live.
    pub fn live_instances(&self) -> impl Iterator<Item = &InstanceLiveness> {
        self.instances.iter().filter(|i| i.live)
    }
}

/// What an A8 answer observed at an admitted cut.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObservedPlacement {
    /// The one live instance of step 1.
    pub instance: InstanceKey,
    /// Liveness of the position in every instance of the file.
    pub liveness: PositionLiveness,
    /// The enclosing openings.
    pub witness: ScopeWitness,
}

/// Reports in which entered instances of `file` the position `offset` is
/// live, with the same liveness rule as step 1 of placement (spec/ast.md
/// §4.3.1, WP-5412). It needs no option and answers for refused cuts too.
///
/// # Errors
/// [`PlacementReason::NotInUnit`] for a file the source manager does not
/// know, [`PlacementReason::UnknownText`] for an offset past the end of the
/// file, a command with a preprocessing error or an instance without a key,
/// and [`PlacementReason::NoRecord`] for an unusable record. A command
/// without an answer is never one in which the position is dead.
pub fn position_liveness(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
) -> Result<PositionLiveness, PlacementReason> {
    let len = sm.file_len(file).ok_or(PlacementReason::NotInUnit)?;
    if offset > len {
        return Err(PlacementReason::UnknownText);
    }
    check_record_flags(pp.gaps())?;
    if pp.has_preprocessing_error() {
        return Err(PlacementReason::UnknownText);
    }
    let index = ast
        .placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
        .ok_or(PlacementReason::NoRecord)?;
    liveness_in(sm, pp, index, file, offset)
}

/// Whether a compile command entered one file, named by path and content
/// (spec/ast.md §4.3.1, WP-5422). Read from the command's record, never from
/// which buffers its source manager holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileEntryLiveness {
    /// The command entered a file with that path and content from source
    /// text, once per key, in translation-unit order (never empty). The keys
    /// are the instances [`position_liveness`] lists for the file, all with
    /// [`InstanceKey::entered`] set.
    Entered(Vec<InstanceKey>),
    /// The record proves the command entered no file with that path, under
    /// any content, and read no other file with that content: the file may
    /// still have been looked up (a `__has_include` probe, an include in a
    /// skipped group, an include skipped by its guard or `#pragma once`
    /// after an entry), but no text of it was read as part of the unit.
    /// Files in other directories that share its final path component do
    /// not stand in the way when their content differs.
    NotEntered,
    /// The record cannot show either. A caller must not read this as
    /// [`FileEntryLiveness::NotEntered`].
    Unknown(FileEntryUnknown),
}

/// Why [`file_entry_liveness`] cannot answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileEntryUnknown {
    /// The run kept no preprocessing record, or no placement index (no
    /// declaration extents).
    NoRecord,
    /// The record has a gap: for an entry, location space ran out or the
    /// record was truncated; for no entry, any coverage gap
    /// (`PpRecord::gaps` not empty).
    RecordGap,
    /// The command has a preprocessing error.
    PreprocessingError,
    /// The path is no stable name: empty, `-`, a synthetic `<...>` name or
    /// a path without a final file name (`/`, `..`), or more than one
    /// buffer of the command has it.
    UnstableName,
    /// Another file the command read could be the same file under another
    /// name: it has the same content (any second spelling of a file, such as
    /// a symbolic link, reads the same bytes), or the same normalised path.
    /// A file that only shares the final path component, with other
    /// content, is no alias.
    PathAlias,
    /// The command reads the file, or may read it, through precompiled
    /// input: a PCH or snapshot prefix, a module image, an imported header
    /// unit or a partial location table. When the path was not entered,
    /// any precompiled input of the command, since its files need not be
    /// in this command's record; also an inclusion that resolved to the
    /// file and skipped it without an entry the record shows.
    Precompiled,
    /// The command entered a file with that path but other content.
    ContentMismatch,
    /// The command reads the file's bytes without entering it (`#embed`).
    Embedded,
    /// A `#line` directive or line marker names the path or a file with
    /// the same final path component: the input may hold that file's text
    /// already preprocessed.
    LineDirective,
    /// An entered instance has no instance key.
    NoInstanceKey,
}

/// Whether the command entered the file named `path` with content
/// `content` (spec/ast.md §4.3.1, WP-5422), from its preprocessing record,
/// the source instances of [`position_liveness`].
///
/// `path` and every buffer name are compared after the same normalisation:
/// a relative path is joined onto the command's working directory
/// (`SourceManager::work_dir`), and `.` components and repeated separators
/// are dropped; `..` and symbolic links are kept (as clang's
/// `make_absolute`). A buffer is named as the command line or the include
/// search named it, as [`InstanceKey::file`].
///
/// Fails closed: [`FileEntryLiveness::NotEntered`] needs a complete record
/// without a preprocessing error, no precompiled input, no `#embed` of the
/// file, no other read file with the same normalised path or the same
/// content (a file sharing only the final path component is no alias), and
/// no line directive whose name has the same final path component (a line
/// marker carries no bytes to compare); anything else not proved is
/// [`FileEntryLiveness::Unknown`].
#[must_use]
pub fn file_entry_liveness(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    path: &str,
    content: FileContentId,
) -> FileEntryLiveness {
    match entry_liveness(ast, sm, pp, path, content) {
        Ok(entered) if entered.is_empty() => FileEntryLiveness::NotEntered,
        Ok(entered) => FileEntryLiveness::Entered(entered),
        Err(why) => FileEntryLiveness::Unknown(why),
    }
}

fn entry_liveness(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    path: &str,
    content: FileContentId,
) -> Result<Vec<InstanceKey>, FileEntryUnknown> {
    use FileEntryUnknown as U;
    if check_record_flags(pp.gaps()).is_err() {
        return Err(U::RecordGap);
    }
    if pp.has_preprocessing_error() {
        return Err(U::PreprocessingError);
    }
    let query = normalized_name(sm, path).ok_or(U::UnstableName)?;
    if query.file_name().is_none() {
        return Err(U::UnstableName);
    }
    let index = ast
        .placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
        .ok_or(U::NoRecord)?;
    let mut matched =
        sm.file_ids().filter(|&f| normalized_name(sm, sm.file_name(f)).is_some_and(|n| n == query));
    let file = matched.next();
    if matched.next().is_some() || file.is_some_and(|f| !has_stable_name(sm, f)) {
        return Err(U::UnstableName);
    }
    let embedded: Vec<FileId> = pp
        .incs()
        .iter()
        .filter(|r| matches!(r.outcome, IncOutcome::Embedded))
        .filter_map(|r| r.file)
        .collect();
    // Every other buffer the record shows read: entered, precompiled or
    // embedded.
    let others: Vec<FileId> = index
        .sources
        .files
        .iter()
        .filter(|(_, s)| !s.instances.is_empty() || s.precompiled)
        .map(|(&f, _)| f)
        .chain(embedded.iter().copied())
        .filter(|&f| Some(f) != file)
        .collect();
    if let Some(file) = file {
        if embedded.contains(&file) {
            return Err(U::Embedded);
        }
        let source = index.sources.files.get(&file);
        let mut bases: Vec<Loc> = source.map(|s| s.instances.clone()).unwrap_or_default();
        bases.sort_unstable_by_key(|b| b.to_raw());
        bases.dedup();
        if reads_precompiled(sm, pp, index, file)
            || bases.iter().any(|&b| sm.is_snapshot_prefix_loc(b) || sm.is_partial_entry(b))
        {
            return Err(U::Precompiled);
        }
        if !bases.is_empty() {
            if FileContentId::of(sm, file) != Some(content) {
                return Err(U::ContentMismatch);
            }
            if others.iter().any(|&f| has_content(sm, f, content)) {
                return Err(U::PathAlias);
            }
            let counts = InstanceCounts::new(sm, index);
            return bases
                .into_iter()
                .map(|b| instance_key(sm, pp, index, &counts, b))
                .collect::<Option<Vec<_>>>()
                .ok_or(U::NoInstanceKey);
        }
        if source.is_some_and(|s| s.includes > 0) {
            // An inclusion resolved to the file and skipped it, yet no
            // entry is recorded: its text came from elsewhere.
            return Err(U::Precompiled);
        }
    }
    prove_not_entered(sm, pp, index, &query, &others, content)?;
    Ok(Vec::new())
}

/// Proves that the command entered no file named `query` from anywhere: a
/// complete record, no precompiled input, no read file (`others`) with the
/// same path or the same bytes, and no line directive naming a file with the
/// same final path component.
fn prove_not_entered(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    query: &Path,
    others: &[FileId],
    content: FileContentId,
) -> Result<(), FileEntryUnknown> {
    use FileEntryUnknown as U;
    if !pp.gaps().is_empty() {
        return Err(U::RecordGap);
    }
    if sm.has_snapshot_prefix()
        || !pp.prefix_main_files().is_empty()
        || !pp.images().is_empty()
        || pp.incs().iter().any(|r| matches!(r.outcome, IncOutcome::Imported))
        || index.sources.files.values().any(|s| {
            s.precompiled
                || s.instances
                    .iter()
                    .any(|&b| sm.is_snapshot_prefix_loc(b) || sm.is_partial_entry(b))
        })
    {
        return Err(U::Precompiled);
    }
    // A read file is another name for the queried file only when it has the
    // same path or the same bytes: a symbolic link or other second spelling
    // of the file reads the same bytes, so a same final path component alone
    // (`a/Utils.h` against `b/Utils.h`) is no alias.
    let same_path = |name: &str| normalized_name(sm, name).is_some_and(|n| n == query);
    if others.iter().any(|&f| same_path(sm.file_name(f)) || has_content(sm, f, content)) {
        return Err(U::PathAlias);
    }
    // A line marker carries a name but no bytes, and its name is relative
    // to the working directory of whatever produced the text, so it stays
    // fail-closed on the final path component.
    let leaf = query.file_name();
    let same_leaf =
        |name: &str| normalized_name(sm, name).is_some_and(|n| n == query || n.file_name() == leaf);
    let line_named = sm.file_ids().filter(|&f| sm.has_line_directives(f)).any(|f| {
        sm.line_directives(f).iter().any(|(_, _, name)| name.as_deref().is_some_and(same_leaf))
    });
    if line_named {
        return Err(U::LineDirective);
    }
    Ok(())
}

/// Whether `file` holds `content`; the length is compared first, so most
/// files are not hashed.
fn has_content(sm: &SourceManager, file: FileId, content: FileContentId) -> bool {
    sm.is_loaded(file)
        && sm.file_len(file) == Some(content.len)
        && FileContentId::of(sm, file) == Some(content)
}

/// Whether the record shows `file` read through precompiled input, as
/// [`position_liveness`] flags it. A buffer kiln only identified (a
/// `__has_include` probe) has no text and no location of its own.
fn reads_precompiled(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    file: FileId,
) -> bool {
    let from_origin = sm.is_loaded(file) && {
        let origin = sm.loc(file, 0);
        sm.is_snapshot_prefix_loc(origin)
            || matches!(
                pp.inclusion_of(sm, origin),
                IncContext::Imported { .. } | IncContext::Builtin
            )
    };
    from_origin || index.sources.files.get(&file).is_some_and(|s| s.precompiled)
}

/// `name` joined onto the command's working directory when relative, with
/// `.` components and repeated separators dropped (`..` kept). `None` for a
/// name that is no path: empty, `-` or a synthetic `<...>` name.
fn normalized_name(sm: &SourceManager, name: &str) -> Option<PathBuf> {
    if name.is_empty() || name == "-" || (name.starts_with('<') && name.ends_with('>')) {
        return None;
    }
    let joined = sm.work_dir().join_str(name);
    Some(joined.components().filter(|c| !matches!(c, Component::CurDir)).collect())
}

/// The observation of an A8 answer for a cut that passed steps 1 to 6 in
/// instance `base` with innermost opening `opening`. `outer` is the floor of
/// the `_in` forms (`ast.tu` otherwise).
#[allow(clippy::too_many_arguments)]
pub(super) fn observe(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    file: FileId,
    offset: u32,
    base: Loc,
    opening: DeclId,
    outer: DeclId,
) -> Result<ObservedPlacement, PlacementReason> {
    if pp.has_preprocessing_error() {
        return Err(PlacementReason::UnknownText);
    }
    let name = sm.file_name(file);
    if !has_stable_name(sm, file) {
        return Err(PlacementReason::UnknownText);
    }
    let liveness = liveness_in(sm, pp, index, file, offset)?;
    let counts = InstanceCounts::new(sm, index);
    let instance =
        instance_key(sm, pp, index, &counts, base).ok_or(PlacementReason::UnknownText)?;
    let unique = {
        let mut live = liveness.live_instances();
        live.next().is_some_and(|i| i.instance == instance) && live.next().is_none()
    };
    if !unique {
        return Err(PlacementReason::UnknownText);
    }
    let witness = ScopeWitness {
        file: name.to_owned(),
        content: liveness.content,
        offset,
        openings: witness_openings(ast, sm, base, opening, outer)?,
    };
    Ok(ObservedPlacement { instance, liveness, witness })
}

/// A name that identifies the file across commands: not empty, not a
/// synthetic buffer name, and not shared with another buffer of the
/// command.
fn has_stable_name(sm: &SourceManager, file: FileId) -> bool {
    let name = sm.file_name(file);
    if name.is_empty() || name == "-" || (name.starts_with('<') && name.ends_with('>')) {
        return false;
    }
    sm.file_ids().all(|other| other == file || sm.file_name(other) != name)
}

fn liveness_in(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    file: FileId,
    offset: u32,
) -> Result<PositionLiveness, PlacementReason> {
    let len = sm.file_len(file).ok_or(PlacementReason::NotInUnit)?;
    let content = FileContentId::of(sm, file).ok_or(PlacementReason::NotInUnit)?;
    let source = index.sources.files.get(&file);
    let mut precompiled = reads_precompiled(sm, pp, index, file);
    let mut bases: Vec<Loc> = source.map(|s| s.instances.clone()).unwrap_or_default();
    bases.sort_unstable_by_key(|b| b.to_raw());
    bases.dedup();
    let counts = InstanceCounts::new(sm, index);
    let mut instances = Vec::with_capacity(bases.len());
    for base in bases {
        if sm.is_snapshot_prefix_loc(base) || sm.is_partial_entry(base) {
            precompiled = true;
            continue;
        }
        let instance =
            instance_key(sm, pp, index, &counts, base).ok_or(PlacementReason::UnknownText)?;
        let at = base.with_offset(offset.min(len));
        let live = is_live(sm, pp, base, at);
        let dead_arm = if live {
            None
        } else {
            let arm = condition_stack(sm, pp, base, at)
                .filter(|&c| pp.cond(c).outcome() != CondOutcome::Taken)
                .last()
                .ok_or(PlacementReason::UnknownText)?;
            let arm = hazard_arm(sm, pp, base, arm).ok_or(PlacementReason::UnknownText)?;
            Some(ArmObservation { instance: instance.clone(), arm, order: CutOrder::Encloses })
        };
        instances.push(InstanceLiveness { instance, live, dead_arm });
    }
    Ok(PositionLiveness { file: sm.file_name(file).to_owned(), content, instances, precompiled })
}

/// Entered instances per file name, over every buffer with that name.
pub(super) struct InstanceCounts<'a> {
    by_name: FxHashMap<&'a str, usize>,
}

impl<'a> InstanceCounts<'a> {
    pub(super) fn new(sm: &'a SourceManager, index: &PlacementIndex) -> Self {
        let mut by_name = FxHashMap::default();
        for (&file, entry) in &index.sources.files {
            *by_name.entry(sm.file_name(file)).or_default() += entry.instances.len();
        }
        Self { by_name }
    }

    fn unique(&self, name: &str) -> bool {
        self.by_name.get(name) == Some(&1)
    }
}

/// The key of the entered instance starting at `base`: the directives that
/// entered it out to the main file, and the anchor (spec/ast.md §4.3.1).
/// `None` when the walk breaks before the main file or the predefines.
pub(super) fn instance_key(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    counts: &InstanceCounts<'_>,
    base: Loc,
) -> Option<InstanceKey> {
    let (file, _) = sm.offset_of(base)?;
    key_from(sm, pp, index, counts, sm.file_name(file).to_owned(), Vec::new(), 0, base, true)
}

/// The key of header `file`, which kiln lexed but the command never
/// entered, reached through the skipped include directive `site` whose `#`
/// is `hash` in an entered instance (WP-5416). The anchor rule is the one of
/// an entered key: `site` lies in the instance that holds `hash`.
pub(super) fn unentered_key(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    counts: &InstanceCounts<'_>,
    file: String,
    hash: Loc,
    site: PlacementSite,
) -> Option<InstanceKey> {
    let (parent, _) = sm.entry_bounds(hash)?;
    let (parent_file, _) = sm.offset_of(parent)?;
    let anchor = u32::from(counts.unique(sm.file_name(parent_file)));
    key_from(sm, pp, index, counts, file, vec![site], anchor, parent, false)
}

#[allow(clippy::too_many_arguments)]
fn key_from(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    counts: &InstanceCounts<'_>,
    file: String,
    mut path: Vec<PlacementSite>,
    mut anchor: u32,
    start: Loc,
    entered: bool,
) -> Option<InstanceKey> {
    let mut cur = start;
    while let Some(directive) = index.sources.entries.get(&cur) {
        let hash = sm.expansion_loc(directive.lo);
        let (parent, _) = sm.entry_bounds(hash).filter(|&(p, _)| p < cur)?;
        path.push(directive_site(sm, hash, sm.expansion_loc(directive.hi))?);
        let (parent_file, _) = sm.offset_of(parent)?;
        if anchor == 0 && counts.unique(sm.file_name(parent_file)) {
            anchor = u32::try_from(path.len()).ok()?;
        }
        cur = parent;
    }
    let at_root = match pp.inclusion_of(sm, cur) {
        IncContext::Main => true,
        IncContext::Builtin => !path.is_empty(),
        IncContext::Inclusion(_) | IncContext::Imported { .. } | IncContext::Unknown => false,
    };
    if !at_root {
        return None;
    }
    Some(InstanceKey { file, path, anchor, entered })
}

fn directive_site(sm: &SourceManager, lo: Loc, hi: Loc) -> Option<PlacementSite> {
    if !lo.is_file() || !hi.is_file() {
        return None;
    }
    let (file, start) = sm.offset_of(lo)?;
    let (end_file, end) = sm.offset_of(hi)?;
    if end_file != file || end < start {
        return None;
    }
    let line = sm.line_col(lo).map_or(0, |lc| lc.line);
    Some(PlacementSite { file: sm.file_name(file).to_owned(), byte_range: (start, end), line })
}

/// Arm `arm` of the conditional in instance `base`, numbered as the step-7
/// diagnostics number it (`PlacementHazardArm`).
fn hazard_arm(
    sm: &SourceManager,
    pp: &PpRecord,
    base: Loc,
    arm: CondIx,
) -> Option<PlacementHazardArm> {
    let row = pp.cond(arm);
    let opener = row.opener()?;
    let in_base = |hash: Loc| sm.entry_bounds(hash).is_some_and(|(b, _)| b == base);
    let chain_id = pp.conds()[..opener.index()]
        .iter()
        .filter(|c| c.kind().is_opener() && in_base(c.hash))
        .count();
    let mut arm_index = 0u32;
    let mut cur = opener;
    while cur != arm {
        cur = pp.cond(cur).next()?;
        arm_index = arm_index.checked_add(1)?;
    }
    if !row.hash.is_file() || !row.end.is_file() {
        return None;
    }
    let (file, start) = sm.offset_of(row.hash)?;
    let (end_file, end) = sm.offset_of(row.end)?;
    if end_file != file || end < start {
        return None;
    }
    let slice = sm.text(file).get(start as usize..end as usize)?;
    let trimmed = slice.trim_end_matches(['\r', '\n']);
    let trimmed_end = start.checked_add(u32::try_from(trimmed.len()).ok()?)?;
    let liveness = match row.outcome() {
        CondOutcome::Taken => ArmLiveness::Taken,
        CondOutcome::NotTaken | CondOutcome::NotEvaluated => ArmLiveness::NotTaken,
        CondOutcome::Dead => ArmLiveness::Skipped,
        CondOutcome::Closes => ArmLiveness::Unknown,
    };
    Some(PlacementHazardArm {
        file: sm.file_name(file).to_owned(),
        chain_id: u32::try_from(chain_id).ok()?,
        arm_index,
        byte_range: (start, trimmed_end),
        condition_text: if row.kind() == CondKind::Endif {
            "implicit #else".to_owned()
        } else {
            trimmed.to_owned()
        },
        liveness,
    })
}

/// The witness walk: every namespace opening from `outer` (or the
/// translation unit) in to `opening`, each with its head and `{` as
/// physical text of instance `base`.
fn witness_openings(
    ast: &Ast,
    sm: &SourceManager,
    base: Loc,
    opening: DeclId,
    outer: DeclId,
) -> Result<Vec<WitnessOpening>, PlacementReason> {
    use PlacementReason as R;
    let in_base = |loc: Loc| loc.is_file() && sm.entry_bounds(loc).is_some_and(|(b, _)| b == base);
    let offset = |loc: Loc| sm.offset_of(loc).map(|(_, o)| o).ok_or(R::UnknownText);
    let mut chain = Vec::new();
    let mut cur = opening;
    while cur != ast.tu {
        chain.push(cur);
        if cur == outer {
            break;
        }
        cur = ast.decls.lexical_ctx(cur).filter(|&p| p != cur).ok_or(R::UnknownText)?;
    }
    if outer != ast.tu && chain.last() != Some(&outer) {
        return Err(R::UnknownText);
    }
    chain
        .into_iter()
        .rev()
        .map(|decl| {
            let def = ast.namespace_def(decl).ok_or(R::UnknownText)?;
            let first = ast.namespace_def(def.first_decl).ok_or(R::UnknownText)?;
            let head = first.inline_kw.unwrap_or(first.namespace_kw);
            if !in_base(head)
                || !in_base(def.namespace_kw)
                || !in_base(def.lbrace)
                || def.inline_kw.is_some_and(|kw| !in_base(kw))
                || head > def.namespace_kw
                || def.namespace_kw >= def.lbrace
            {
                return Err(R::UnknownText);
            }
            let name =
                ast.decls.get(decl).name().as_ident().map(|s| ast.symbols().as_str(s).to_owned());
            Ok(WitnessOpening {
                head: offset(head)?,
                brace: offset(def.lbrace)?,
                name,
                inline: ast.is_inline_namespace(decl),
            })
        })
        .collect()
}

impl fmt::Display for CutOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Before => "before",
            Self::Encloses => "encloses",
            Self::After => "after",
        })
    }
}

impl fmt::Display for InstanceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.file)?;
        for site in &self.path {
            write!(f, " <- {site}")?;
        }
        write!(f, " anchor={}", self.anchor)?;
        if !self.entered {
            f.write_str(" unentered")?;
        }
        Ok(())
    }
}

impl fmt::Display for ObservedHazard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}", self.order)?;
        if let Some(instance) = &self.instance {
            write!(f, " in [{instance}]")?;
        }
        match &self.obligation {
            ObservedObligation::ChainState(chain) => {
                write!(f, " chain-state {} {} [{}]", chain.opener, chain.order, chain.instance)?;
            }
            ObservedObligation::IncludeState { instance, site, entered, order } => {
                let state = if *entered { "entered" } else { "skipped" };
                write!(f, " include-state {site} {state} {order} [{instance}]")?;
            }
            ObservedObligation::Agreement => f.write_str(" agreement")?,
        }
        if self.demoted {
            f.write_str(" demoted")?;
        }
        f.write_str(")")
    }
}
