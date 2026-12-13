//! Whether a file offset is between members of a namespace opening
//! (spec/ast.md §4.3.1, WP-4046).

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_placement::{PlacementIndex, PlacementScope, PlacementSources};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{LexMode, Lexer, Punct, TokFlags, TokKind};
use kiln_pp::{
    CondIx, CondKind, CondOutcome, IncContext, IncKind, IncOutcome, PpRecord, RecordFlags,
};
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
    /// namespace opening whose head start and `{` lie as physical file
    /// locations in this file instance and whose body encloses the position
    /// (WP-5224).
    OuterNotEnclosing,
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

/// Like [`placement_admissible`], but bounds step 7's conditional-chain,
/// scope-macro-hazard, and included-file checks to the start of `outer`'s head
/// (`namespace`, or leading `inline`; the shared keyword for nested
/// `namespace a::inline b {`) and omits the includer/PCH-prefix walk when
/// `outer` is a namespace opening (spec/ast.md §4.3.1, WP-5224).
///
/// `outer` is either the translation unit (`ast.tu`, behaving identically to
/// [`placement_admissible`]) or a namespace opening (`DeclKind::Namespace`,
/// including `inline namespace` and nested `namespace a::b {`) whose head
/// start and `{` are physical file locations in the live instance of `file`
/// and whose body encloses `(file, offset)`. Any other `outer` returns
/// [`PlacementReason::OuterNotEnclosing`].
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
    placement_admissible_in_with_base(ast, sm, pp, file, offset, outer).map(|(p, _)| p)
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
    placement_admissible_in_with_base(ast, sm, pp, file, offset, ast.tu)
}

fn placement_admissible_in_with_base(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    outer: DeclId,
) -> Result<(Placement, Loc), PlacementReason> {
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
                return Err(R::MultipleInstances);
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
        return Err(if precompiled { R::NotEditable } else { R::NotInUnit });
    }
    let (base, at) = live.ok_or(R::SkippedGroup)?;
    let source = source.expect("a live instance belongs to a source file");
    if source.includes > 1
        && !source.once
        && !condition_stack(sm, pp, base, at).any(|c| pp.cond(c).is_guard())
    {
        return Err(R::OutsideIncludeGuard);
    }
    let (macro_split, inside_macro) = index.macro_position(at);
    if inside_macro {
        return Err(R::InsideMacroInvocation);
    }
    check_scope_of_inclusions(ast, sm, index, base)?;
    let (opening, body) = match index.scope_at(at) {
        Some(PlacementScope::Namespace(opening, body)) => (opening, body),
        Some(PlacementScope::LinkageOrExport) => return Err(R::InsideLinkageOrExport),
        Some(PlacementScope::SpansFiles) => return Err(R::OpeningSpansFiles),
        None => (ast.tu, Span::new(base, base.with_offset(len))),
    };
    let (prev, next) = index.neighbours(opening, base, at);
    if prev.is_some_and(|m| at < m.span.hi) {
        return Err(R::NotMemberBoundary);
    }
    let text = sm.text(file);
    if offset > len
        || !text.is_char_boundary(offset as usize)
        || (offset == 0 && text.starts_with('\u{feff}'))
        || !ast.decl_extents.is_on()
    {
        return Err(R::UnknownText);
    }
    let gap = Span::new(prev.map_or(body.lo, |m| m.span.hi), next.map_or(body.hi, |m| m.span.lo));
    check_gap(ast, sm, pp, gap, at, index.empty_macros_in(gap, macro_split))?;
    let (prev, next) =
        index.paste_neighbours(opening, base, at, prev, next).ok_or(R::InsideDirective)?;
    let outer_floor = outer_head_start(ast, sm, base, at, opening, outer)?;
    check_scope_neutrality_in_span(sm, pp, index, base, outer_floor, at, outer_floor.is_none())?;
    Ok((Placement { opening, prev, next }, base))
}

/// Validates `outer` and returns the step-7 floor `Loc` (spec/ast.md §4.3.1,
/// WP-5224):
/// - `None` when `outer == ast.tu` (check every chain, hazardous macro use,
///   included file, includer chain, and PCH/`-include` prefix before `at`).
/// - `Some(head_start)` when `outer` is a namespace opening enclosing `opening`
///   whose head start (`namespace_kw`, or leading `inline_kw`; the shared head
///   start for nested namespace definitions `namespace a::inline b {`) and
///   opening `{` are physical file locations in the live instance `base`
///   strictly before `at`.
fn outer_head_start(
    ast: &Ast,
    sm: &SourceManager,
    base: Loc,
    at: Loc,
    opening: DeclId,
    outer: DeclId,
) -> Result<Option<Loc>, PlacementReason> {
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
    // For a single opening (`inline namespace legacy {`) or an unnamed inline
    // namespace (`inline namespace {`), `first_def.inline_kw` is the leading
    // `inline` token before `namespace`. For a nested namespace definition
    // (`namespace a::inline b {`), `first_def` is the outermost component
    // whose `inline_kw` is `None` (a component-level `::inline` lives on the
    // inner component's `def.inline_kw`), so `head_start` is the shared
    // `namespace` keyword at the start of the whole header.
    let head_start = first_def.inline_kw.unwrap_or(first_def.namespace_kw);
    if !head_start.is_file() || !def.namespace_kw.is_file() || !def.lbrace.is_file() {
        return Err(PlacementReason::OuterNotEnclosing);
    }
    let (Some((head_base, _)), Some((ns_base, _)), Some((lbrace_base, _))) = (
        sm.entry_bounds(head_start),
        sm.entry_bounds(def.namespace_kw),
        sm.entry_bounds(def.lbrace),
    ) else {
        return Err(PlacementReason::OuterNotEnclosing);
    };
    if head_base != base
        || ns_base != base
        || lbrace_base != base
        || head_start > def.namespace_kw
        || def.namespace_kw >= def.lbrace
        || def.lbrace >= at
    {
        return Err(PlacementReason::OuterNotEnclosing);
    }
    Ok(Some(head_start))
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

/// Checks that every conditional chain and live scope-macro hazard reaching
/// `at` within `[floor.unwrap_or(base), at)` (including transitively entered
/// user `#include`s in that window, and—when `check_includers` is true—the
/// includer chain up to the translation-unit root plus any PCH or `-include`
/// prefixes) preserves the enclosing namespace and linkage-specification scope
/// (spec/ast.md §4.3.1 step 7, WP-5217, WP-5224).
pub(crate) fn check_scope_neutrality_in_span(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    base: Loc,
    floor: Option<Loc>,
    at: Loc,
    check_includers: bool,
) -> Result<(), PlacementReason> {
    let mut visited = kiln_source::fx::FxHashSet::default();
    check_file_span(sm, pp, index, base, floor, at, &mut visited)?;
    if !check_includers {
        return Ok(());
    }
    // Walk up the includer chain to the translation-unit root (or `-include`
    // forced header), checking each ancestor up to its `#include` site.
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
        check_file_span(sm, pp, index, parent_base, None, hash, &mut visited)?;
        cur_base = parent_base;
    }
    // Check prior main files replaced by `enter_next_main_file` (snapshot
    // prefix files) and `-include` / PCH command-line forced headers entered
    // before the current root file.
    for &prefix_file in pp.prefix_main_files() {
        let Some(len) = sm.file_len(prefix_file) else { continue };
        let pbase = sm.loc(prefix_file, 0);
        if pbase == cur_base || sm.is_in_system_header(pbase) {
            continue;
        }
        check_file_span(sm, pp, index, pbase, None, pbase.with_offset(len), &mut visited)?;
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
        if sm.is_in_system_header(cmd_base) {
            continue;
        }
        let Some(len) = sm.file_len(cmd_file) else { continue };
        check_file_span(sm, pp, index, cmd_base, None, cmd_base.with_offset(len), &mut visited)?;
    }
    Ok(())
}

fn check_file_span(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    base: Loc,
    floor: Option<Loc>,
    at: Loc,
    visited: &mut kiln_source::fx::FxHashSet<(Loc, Loc, Loc)>,
) -> Result<(), PlacementReason> {
    let lo = floor.unwrap_or(base).max(base);
    if at <= lo || !visited.insert((base, lo, at)) {
        return Ok(());
    }
    let enclosing_openers: Vec<CondIx> =
        condition_stack(sm, pp, base, at).filter_map(|c| pp.cond(c).opener()).collect();
    for chain in pp.cond_openers_in(Span::new(base, at)) {
        let is_enclosing = enclosing_openers.contains(&chain);
        if let Some(fl) = floor
            && !is_enclosing
            && chain_end_loc(pp, chain).is_some_and(|end| base <= end && end < fl)
        {
            continue;
        }
        if let Some((arm, _)) = pp.first_non_neutral_arm(chain) {
            return Err(PlacementReason::ConditionalArmChangesScope { chain, arm });
        }
        // For a conditional chain that already closed before `at`, also verify
        // that its live (`Taken`) arm did not change the enclosing lexical
        // namespace / linkage-spec / export scope across its boundaries.
        if !is_enclosing {
            let mut cur = Some(chain);
            while let Some(arm) = cur {
                let row = pp.cond(arm);
                if row.outcome() == CondOutcome::Taken
                    && let Some(g) = pp.group(sm, arm)
                    && index.lexical_opening_at(g.lo) != index.lexical_opening_at(g.hi)
                {
                    return Err(PlacementReason::ConditionalArmChangesScope { chain, arm });
                }
                cur = row.next();
            }
        }
    }
    // Check live expansions / mentions of macros altered in conditional arms.
    if let Some(h) = pp.first_scope_macro_hazard_in(Span::new(lo, at)) {
        return Err(PlacementReason::ConditionalArmChangesScope { chain: h.chain, arm: h.arm });
    }
    // Transitively check entered inclusions inside `[lo, at)`.
    for (inc_loc, child_file, child_base) in pp.entered_inclusions_in(sm, Span::new(lo, at)) {
        // Standard/system headers included at translation-unit scope are
        // skipped here (their conditional scope-macro definitions still fire
        // if expanded in user code, and live scope leaks are already refused
        // by `OpeningSpansFiles`).
        if floor.is_none()
            && sm.is_in_system_header(child_base)
            && index.lexical_opening_at(inc_loc).is_none()
        {
            continue;
        }
        let Some(len) = sm.file_len(child_file) else { continue };
        check_file_span(sm, pp, index, child_base, None, child_base.with_offset(len), visited)?;
    }
    Ok(())
}

fn chain_end_loc(pp: &PpRecord, chain: CondIx) -> Option<Loc> {
    let mut cur = Some(chain);
    let mut last = chain;
    while let Some(c) = cur {
        last = c;
        cur = pp.cond(c).next();
    }
    let row = pp.cond(last);
    (row.kind() == CondKind::Endif).then_some(row.end)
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

    /// Like [`Self::placement_admissible`], bounding step 7's scope-neutrality
    /// checks to the start of `outer`'s head (WP-5224). See
    /// [`placement_admissible_in`].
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

fn check_gap(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    gap: Span,
    at: Loc,
    empty_macros: impl Iterator<Item = Span>,
) -> Result<(), PlacementReason> {
    use PlacementReason as R;
    if !(gap.lo <= at && at <= gap.hi) || sm.same_entry_distance(gap.lo, gap.hi).is_none() {
        return Err(R::UnknownText);
    }
    let (file, lo) = sm.offset_of(gap.lo).ok_or(R::UnknownText)?;
    let (_, hi) = sm.offset_of(gap.hi).ok_or(R::UnknownText)?;
    let text = sm.text(file);
    if !text.is_char_boundary(lo as usize) || !text.is_char_boundary(hi as usize) {
        return Err(R::UnknownText);
    }
    let base = Loc::from_raw(gap.lo.to_raw() - lo);
    let opts = ast.placement_lex_options.ok_or(R::NoRecord)?;
    let mut lexer = Lexer::new_in_range(sm, ast.symbols(), file, lo..hi, base, opts);
    lexer.set_start_of_line(lo == 0);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(true);
    let mut directive = None;
    let mut directive_name = false;
    let mut empty_until = Loc::INVALID;
    let mut empty_macros = empty_macros.peekable();
    let mut unknown = false;
    loop {
        let token = lexer.next();
        if lexer.take_comments().into_iter().any(|span| {
            span.lo < at
                && (at < span.hi
                    || (sm.span_text(span).is_some_and(|t| {
                        kiln_lex::clean(t, TokKind::Comment, opts.trigraphs).starts_with("//")
                    }) && (logical_newline(sm, span.hi)
                        .is_some_and(|end| span.hi <= at && at <= end)
                        || (at == span.hi
                            && sm.offset_of(at).is_some_and(|(_, o)| {
                                precedes_line_splice(text, o as usize, opts.trigraphs)
                            })))))
        }) {
            return Err(R::InsideComment);
        }
        if token.kind == TokKind::Eof {
            break;
        }
        if let Some(start) = directive {
            if token.kind == TokKind::Eod {
                let eod = token.span.lo;
                let end = logical_newline(sm, eod).unwrap_or(eod);
                let splice_at_eod = at == eod
                    && sm.offset_of(eod).is_some_and(|(_, o)| {
                        precedes_line_splice(text, o as usize, opts.trigraphs)
                    });
                if (start < at && at < eod) || (eod < at && at <= end) || splice_at_eod {
                    return Err(R::InsideDirective);
                }
                directive = None;
            } else if directive_name {
                if let TokKind::Identifier(id) = token.kind
                    && matches!(
                        ast.symbols().as_str(id),
                        "include" | "include_next" | "import" | "embed"
                    )
                {
                    lexer.set_mode(LexMode::HeaderName);
                }
                directive_name = false;
            }
            continue;
        }
        while empty_macros.peek().is_some_and(|span| span.lo <= token.span.lo) {
            if let Some(span) = empty_macros.next().filter(|s| s.lo == token.span.lo) {
                empty_until = span.hi;
            }
        }
        if token.span.lo < empty_until {
            continue;
        }
        if token.kind == TokKind::Punct(Punct::Hash)
            && token.flags.contains(TokFlags::START_OF_LINE)
        {
            lexer.set_in_directive(true);
            directive_name = true;
            directive = Some(token.span.lo);
        } else if !unknown
            && !(token.kind == TokKind::Punct(Punct::Semi)
                && (at <= token.span.lo || at >= token.span.hi))
            && is_live(sm, pp, base, token.span.lo)
        {
            unknown = true;
        }
    }
    let invalid_tokens = lexer.take_diagnostics().into_iter().any(|diag| {
        diag.kind.severity() == kiln_lex::LexSeverity::Error && is_live(sm, pp, base, diag.span.lo)
    });
    if unknown || invalid_tokens { Err(R::UnknownText) } else { Ok(()) }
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
