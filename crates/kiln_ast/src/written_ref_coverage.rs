//! Expansion-mapped and holder-attributed written-reference coverage
//! (`rows_covering`, proved interior exclusions, and TU-order snapshot).
//!
//! Used by both `View::stable_uncached` (`ns_lookup.rs`) and the driver's
//! own-signature checks (`kiln_driver::requal::namespace_declarator`) so both
//! share one superset collection and one proved-exclusion rule (spec/ast.md).

use std::cmp::Ordering;

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager, Span};

use crate::Ast;
use crate::decl::DeclKind;
use crate::exact_map::is_before_in_tu;
use crate::ids::DeclId;
use crate::written_refs::WrittenRefId;

const CHAIN_BOUND: usize = 64;

/// The most include-chain steps [`TuLocOrder::build`] walks from one location.
const WALK_STEPS: u32 = 128;

/// A single file entry recorded in [`TuLocOrder`].
#[derive(Clone, Copy, Debug)]
struct FileEntry {
    base: Loc,
    end: Loc,
    include_loc: Loc,
    root_rank: u8,
}

/// Self-contained snapshot of [`SourceManager`]'s file inclusion order and
/// macro-expansion mappings, stored on transient `NsLayout` so `View` queries
/// without a `&SourceManager` can still evaluate expansion-mapped TU order
/// without raw location comparisons.
#[derive(Clone, Debug, Default)]
pub struct TuLocOrder {
    /// Known file entries sorted by `base`.
    files: Vec<FileEntry>,
    /// Macro expansion entries `(base, end, outermost_exp_loc)` sorted by `base`.
    expansions: Vec<(Loc, Loc, Loc)>,
}

impl TuLocOrder {
    /// Builds a TU-order snapshot covering all locations reachable from `ast`
    /// and all macro expansions recorded in `sm`.
    ///
    /// Cost (WP-5452): one pass over the expansion entries, then for each
    /// recorded location one lookup in the snapshot's own expansion vector
    /// and an include-chain walk that stops at a file range already walked
    /// with at least as many steps left (see [`FileWalk`]).
    pub fn build(ast: &Ast, sm: &SourceManager) -> Self {
        let expansions = expansion_snapshot(sm);
        let mut walk = FileWalk::new(sm);
        let mut record_file_loc = |raw: Loc| {
            if raw.is_valid() {
                walk.record(outermost_in(&expansions, raw));
            }
        };

        for (_, wref) in ast.written_refs.iter() {
            record_file_loc(wref.range.lo);
        }
        for (_, ext) in ast.decl_extents.iter() {
            record_file_loc(ext.full.lo);
            record_file_loc(ext.full.hi);
            record_file_loc(ext.own.lo);
            record_file_loc(ext.own.hi);
            record_file_loc(ext.body.lo);
            record_file_loc(ext.body.hi);
            record_file_loc(ext.name.lo);
            record_file_loc(ext.name.hi);
            record_file_loc(ext.specs_end);
        }
        for d in ast.decls.ids() {
            if ast.decls.get(d).kind() == DeclKind::ParmVar
                && let Some(arg) = ast.decls.param(d).and_then(|p| p.default_arg)
            {
                record_file_loc(ast.begin_loc(arg));
            }
        }
        for &(_, _, exp) in &expansions {
            record_file_loc(exp);
        }
        if let Some(layout) = ast.written_refs.ns_layout.as_deref() {
            for u in &layout.uses {
                record_file_loc(u.site);
                record_file_loc(u.token);
            }
        }
        // Also record friend-row qualifier/name locs used by `FriendView::as_if` skip_span.
        for f in &ast.decls.friend_forms {
            record_file_loc(f.qualifier_loc);
            record_file_loc(f.name_loc);
        }

        let mut files = walk.files;
        files.sort_unstable_by_key(|e| e.base);
        Self { files, expansions }
    }

    fn find_file(&self, loc: Loc) -> Option<FileEntry> {
        if !loc.is_file() {
            return None;
        }
        let i = self.files.partition_point(|e| e.base <= loc).checked_sub(1)?;
        let e = self.files[i];
        (loc <= e.end).then_some(e)
    }

    /// Maps `loc` to its outermost expansion file location.
    pub fn expansion_loc(&self, loc: Loc) -> Loc {
        outermost_in(&self.expansions, loc)
    }

    /// True if `loc` is a file location in a known file entry.
    pub fn is_known_file_loc(&self, loc: Loc) -> bool {
        self.find_file(loc).is_some()
    }

    fn include_chain(&self, mut loc: Loc) -> Vec<(Loc, u8)> {
        let mut chain = Vec::with_capacity(4);
        for _ in 0..128 {
            let Some(e) = self.find_file(loc) else { break };
            chain.push((loc, e.root_rank));
            let inc = e.include_loc;
            if !inc.is_file() || inc == loc {
                break;
            }
            loc = inc;
        }
        chain
    }

    /// Exact translation-unit order comparison of two file locations.
    pub fn cmp_in_tu(&self, a: Loc, b: Loc) -> Ordering {
        if a == b {
            return Ordering::Equal;
        }
        if let (Some(fa), Some(fb)) = (self.find_file(a), self.find_file(b))
            && fa.base == fb.base
        {
            return a.cmp(&b);
        }
        let mut ca = self.include_chain(a);
        let mut cb = self.include_chain(b);
        ca.reverse();
        cb.reverse();
        if let (Some(&(_, ra)), Some(&(_, rb))) = (ca.first(), cb.first())
            && ra != rb
        {
            return ra.cmp(&rb);
        }
        for (&(la, _), &(lb, _)) in ca.iter().zip(&cb) {
            if la != lb {
                return la.cmp(&lb);
            }
        }
        ca.len().cmp(&cb.len())
    }
}

/// Every expansion entry of `sm` as `(base, end, outermost)`, sorted by
/// `base`. `outermost` is `sm.expansion_loc(base)`, computed once per entry:
/// the location the entry's invocation was written at when that is not a
/// macro location, else the outermost location of the entry holding it
/// ([`kiln_source::ExpansionEntry::parent`], always an earlier entry).
/// Entries are disjoint, so the entry holding a location is unique.
fn expansion_snapshot(sm: &SourceManager) -> Vec<(Loc, Loc, Loc)> {
    let mut outer: Vec<Loc> = Vec::new();
    let mut expansions: Vec<(Loc, Loc, Loc)> = Vec::new();
    for entry in sm.expansion_entries(0) {
        let base = entry.info.base;
        let end = base.with_offset(entry.info.len);
        let at = entry.info.expansion.lo;
        let exp = match entry.parent {
            None if at.is_macro() => Loc::INVALID,
            None => at,
            Some(p) => match outer.get(p as usize) {
                Some(&l) => l,
                None => sm.expansion_loc(base),
            },
        };
        debug_assert_eq!(outer.len(), entry.index as usize);
        outer.push(exp);
        expansions.push((base, end, exp));
    }
    expansions.sort_unstable_by_key(|&(base, _, _)| base);
    expansions
}

/// `loc` mapped to its outermost expansion location through `expansions`
/// (as [`expansion_snapshot`] builds it): `loc` itself when it is not a
/// macro location, [`Loc::INVALID`] for a macro location no entry holds.
fn outermost_in(expansions: &[(Loc, Loc, Loc)], loc: Loc) -> Loc {
    if !loc.is_macro() {
        return loc;
    }
    let Some(i) = expansions.partition_point(|&(base, _, _)| base <= loc).checked_sub(1) else {
        return Loc::INVALID;
    };
    let (_, end, exp) = expansions[i];
    if loc <= end { exp } else { Loc::INVALID }
}

/// The include-chain walks of [`TuLocOrder::build`]: from a file location,
/// up to [`WALK_STEPS`] steps through the ranges that include it, recording
/// each range once.
///
/// What a walk records from a range depends only on the range and on the
/// steps left: the bounds, include location and root rank are properties
/// of the range, and the only step that looks at the location itself (the
/// stop when the include location is the location) can differ only when
/// the include location lies in the same range, where no other range is
/// reached either way. More steps only extend the walk. So a walk entering
/// a range that an earlier walk entered with at least as many steps left
/// records nothing new and stops there.
struct FileWalk<'a> {
    sm: &'a SourceManager,
    /// The most steps left with which a walk has entered each range (by base).
    walked: FxHashMap<Loc, u32>,
    /// The range the last walk started in (entered with every step left).
    last_start: Option<(Loc, Loc)>,
    files: Vec<FileEntry>,
}

impl<'a> FileWalk<'a> {
    fn new(sm: &'a SourceManager) -> Self {
        Self { sm, walked: FxHashMap::default(), last_start: None, files: Vec::new() }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "position: TU include chain for expansion-mapped written-ref coverage"
    )]
    fn record(&mut self, mut cur: Loc) {
        if let Some((base, end)) = self.last_start
            && cur.is_file()
            && base <= cur
            && cur <= end
        {
            return;
        }
        let sm = self.sm;
        for step in 0..WALK_STEPS {
            if !cur.is_file() {
                break;
            }
            let Some((base, end)) = sm.entry_bounds(cur) else {
                break;
            };
            let left = WALK_STEPS - step;
            if step == 0 {
                self.last_start = Some((base, end));
            }
            let first = match self.walked.get_mut(&base) {
                Some(best) if *best >= left => break,
                Some(best) => {
                    *best = left;
                    false
                }
                None => {
                    self.walked.insert(base, left);
                    true
                }
            };
            let inc = sm.include_loc(cur);
            if first {
                let root_rank = file_root_rank(sm, cur);
                self.files.push(FileEntry { base, end, include_loc: inc, root_rank });
            }
            if !inc.is_file() || inc == cur {
                break;
            }
            cur = inc;
        }
    }
}

#[expect(clippy::disallowed_methods, reason = "position: TU order root rank")]
fn file_root_rank(sm: &SourceManager, loc: Loc) -> u8 {
    if let Some((fid, _)) = sm.offset_of(loc)
        && sm.is_virtual(fid)
        && matches!(sm.file_name(fid), "<built-in>" | "<command line>")
    {
        return 0;
    }
    1
}

/// Source of expansion mapping and TU-order comparison: either a live
/// [`SourceManager`] or a [`TuLocOrder`] snapshot.
#[derive(Clone, Copy, Debug)]
pub enum LocSource<'a> {
    /// Live source manager (used by exact-site lookup and the driver).
    Sm(&'a SourceManager),
    /// Snapshot captured during `finish_ns_layout` (used by `View` without `sm`).
    Order(&'a TuLocOrder),
}

impl LocSource<'_> {
    /// Maps `loc` to its outermost expansion file location.
    pub fn expansion_loc(self, loc: Loc) -> Loc {
        match self {
            Self::Sm(sm) => sm.expansion_loc(loc),
            Self::Order(o) => o.expansion_loc(loc),
        }
    }

    /// True when `loc` is a valid file location belonging to a known file entry.
    pub fn is_known_file_loc(self, loc: Loc) -> bool {
        if !loc.is_file() {
            return false;
        }
        match self {
            Self::Sm(sm) => sm.entry_bounds(loc).is_some(),
            Self::Order(o) => o.is_known_file_loc(loc),
        }
    }

    /// Compares two file locations in exact translation-unit order.
    pub fn cmp_in_tu(self, a: Loc, b: Loc) -> Ordering {
        if a == b {
            return Ordering::Equal;
        }
        match self {
            Self::Sm(sm) => {
                if let (Some((ba, _)), Some((bb, _))) = (sm.entry_bounds(a), sm.entry_bounds(b))
                    && ba == bb
                {
                    return a.cmp(&b);
                }
                if is_before_in_tu(sm, a, b) { Ordering::Less } else { Ordering::Greater }
            }
            Self::Order(o) => o.cmp_in_tu(a, b),
        }
    }
}

/// Expansion-mapped and holder-attributed written-reference index for superset
/// collection (`rows_covering`).
#[derive(Clone, Debug, Default)]
pub struct WrittenRefCoverage {
    /// Every row whose `expansion_loc(range.lo)` is a known file location,
    /// sorted in TU order by `(exp_loc, id)`.
    by_exp: Vec<(Loc, WrittenRefId)>,
    /// Rows whose `expansion_loc(range.lo)` was not a known file location.
    /// Any non-empty list causes `rows_covering(d)` to refuse unless every
    /// dropped row is proved outside `d` by its holder chain.
    dropped: Vec<WrittenRefId>,
    /// Holder-attributed rows indexed by every declaration on each row's
    /// holder chain (`holders`, `prototype_param_owner`, `lexical_ctx`).
    by_holder: FxHashMap<DeclId, Vec<WrittenRefId>>,
    /// Number of rows in `ast.written_refs` when built.
    len: usize,
}

impl WrittenRefCoverage {
    /// Builds the expansion-mapped and holder-attributed index over `ast.written_refs`.
    pub fn build(ast: &Ast, loc_src: LocSource<'_>) -> Self {
        let refs = &ast.written_refs;
        let mut by_exp = Vec::with_capacity(refs.len());
        let mut dropped = Vec::new();
        let mut by_holder: FxHashMap<DeclId, Vec<WrittenRefId>> = FxHashMap::default();

        for (id, wref) in refs.iter() {
            let exp = loc_src.expansion_loc(wref.range.lo);
            if loc_src.is_known_file_loc(exp) {
                by_exp.push((exp, id));
            } else {
                dropped.push(id);
            }

            for &h in refs.holders(id) {
                let mut cur = Some(h);
                for _ in 0..CHAIN_BOUND {
                    let Some(c) = cur else { break };
                    let kind = ast.decls.get(c).kind();
                    if matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
                        break;
                    }
                    by_holder.entry(c).or_default().push(id);
                    if let Some(owner) = refs.prototype_param_owner(c) {
                        cur = Some(owner);
                        continue;
                    }
                    if let Some(owner) = ast.closure_owner(c)
                        && owner != c
                    {
                        cur = Some(owner);
                        continue;
                    }
                    cur = ast.decls.lexical_ctx(c).or_else(|| ast.decls.get(c).ctx());
                }
            }
        }

        by_exp.sort_by(|&(a, ai), &(b, bi)| loc_src.cmp_in_tu(a, b).then_with(|| ai.cmp(&bi)));
        for rows in by_holder.values_mut() {
            rows.sort_unstable();
            rows.dedup();
        }

        Self { by_exp, dropped, by_holder, len: refs.len() }
    }

    /// Number of written-reference rows this index was built from.
    pub fn len(&self) -> usize {
        self.len
    }

    /// True if the index was built from an empty table.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Number of rows dropped because their expansion point was not a known
    /// file location.
    pub fn dropped_count(&self) -> usize {
        self.dropped.len()
    }

    /// Returns the inclusive expansion-mapped interval `[x(full.lo), x(full.hi)]`
    /// united with all holder-attributed rows for `d` (including shared
    /// declarator-group decl-specifier rows via `holders`), minus rows proved
    /// by their holder chain to belong to a different declaration.
    ///
    /// Returns `None` (fail closed) when:
    /// - `full` is invalid, either expansion endpoint is not a known file
    ///   location, or `x(full.lo) > x(full.hi)` in TU order (`lo`-after-`hi`);
    /// - any row dropped at index-build time cannot be proved outside `d` by
    ///   its holder chain;
    /// - any holder-attributed row for `d` lacks a known expansion file location.
    pub fn rows_covering(
        &self,
        ast: &Ast,
        loc_src: LocSource<'_>,
        d: DeclId,
        full: Span,
    ) -> Option<Vec<(Loc, WrittenRefId)>> {
        if !self.dropped.is_empty() {
            for &dropped_id in &self.dropped {
                if !row_proved_other_decl(ast, d, dropped_id) {
                    return None;
                }
            }
        }

        let (exp_lo, exp_hi) = expansion_bounds(loc_src, full)?;
        let start = self.by_exp.partition_point(|&(at, _)| loc_src.cmp_in_tu(at, exp_lo).is_lt());
        let end = start
            + self.by_exp[start..]
                .partition_point(|&(at, _)| !loc_src.cmp_in_tu(at, exp_hi).is_gt());

        let mut out: Vec<(Loc, WrittenRefId)> = Vec::with_capacity(end - start);
        let mut seen: FxHashSet<WrittenRefId> = FxHashSet::default();

        for &(at, id) in &self.by_exp[start..end] {
            if row_proved_other_decl(ast, d, id) {
                continue;
            }
            if seen.insert(id) {
                out.push((at, id));
            }
        }

        let refs = &ast.written_refs;
        for target in decl_self_ids(ast, d) {
            if let Some(held) = self.by_holder.get(&target) {
                for &id in held {
                    if !seen.insert(id) {
                        continue;
                    }
                    let exp = loc_src.expansion_loc(refs.get(id).range.lo);
                    if !loc_src.is_known_file_loc(exp) {
                        return None;
                    }
                    out.push((exp, id));
                }
            }
        }

        out.sort_by(|&(a, ai), &(b, bi)| loc_src.cmp_in_tu(a, b).then_with(|| ai.cmp(&bi)));
        Some(out)
    }

    /// Returns the rows in the inclusive expansion-mapped interval
    /// `[x(full.lo), x(full.hi)]` (filtered by holder-disjointness for `d`),
    /// for conformance auditing against [`Self::holder_rows`].
    pub fn interval_rows_for(
        &self,
        ast: &Ast,
        loc_src: LocSource<'_>,
        d: DeclId,
        full: Span,
    ) -> Option<Vec<WrittenRefId>> {
        let (exp_lo, exp_hi) = expansion_bounds(loc_src, full)?;
        let start = self.by_exp.partition_point(|&(at, _)| loc_src.cmp_in_tu(at, exp_lo).is_lt());
        let end = start
            + self.by_exp[start..]
                .partition_point(|&(at, _)| !loc_src.cmp_in_tu(at, exp_hi).is_gt());
        let mut out: Vec<WrittenRefId> = self.by_exp[start..end]
            .iter()
            .map(|&(_, id)| id)
            .filter(|&id| !row_proved_other_decl(ast, d, id))
            .collect();
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// Returns the holder-attributed rows for `d` (including shared
    /// declarator-group decl-specifiers and template/pattern twins), for
    /// conformance auditing against [`Self::interval_rows_for`].
    pub fn holder_rows_for(&self, ast: &Ast, d: DeclId) -> Vec<WrittenRefId> {
        let mut out = Vec::new();
        for target in decl_self_ids(ast, d) {
            if let Some(held) = self.by_holder.get(&target) {
                out.extend_from_slice(held);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Maps `full` to its inclusive expansion-mapped TU bounds `(exp_lo, exp_hi)`,
/// returning `None` if `full` is invalid, either expansion endpoint is not a
/// known file location, or `exp_lo > exp_hi` in TU order.
pub fn expansion_bounds(loc_src: LocSource<'_>, full: Span) -> Option<(Loc, Loc)> {
    if !full.is_valid() {
        return None;
    }
    let exp_lo = loc_src.expansion_loc(full.lo);
    let exp_hi = loc_src.expansion_loc(full.hi);
    if !loc_src.is_known_file_loc(exp_lo) || !loc_src.is_known_file_loc(exp_hi) {
        return None;
    }
    if loc_src.cmp_in_tu(exp_lo, exp_hi).is_gt() {
        return None;
    }
    Some((exp_lo, exp_hi))
}

/// Returns `d` together with its template/pattern twin (if any), so a function
/// template pattern and its `FunctionTemplate` declaration share coverage.
fn decl_self_ids(ast: &Ast, d: DeclId) -> Vec<DeclId> {
    let mut ids = Vec::with_capacity(2);
    ids.push(d);
    if let Some(tmpl) = ast.described_template(d)
        && !ids.contains(&tmpl)
    {
        ids.push(tmpl);
    }
    if let Some(pat) = ast.template_info(d).and_then(|i| i.pattern)
        && !ids.contains(&pat)
    {
        ids.push(pat);
    }
    ids
}

/// Collects `d`'s self-ids and lexical ancestors (excluding namespaces/TU).
fn decl_ancestors(ast: &Ast, d: DeclId) -> Vec<DeclId> {
    let mut out = decl_self_ids(ast, d);
    let mut cur = ast.decls.lexical_ctx(d);
    for _ in 0..CHAIN_BOUND {
        let Some(c) = cur else { break };
        let kind = ast.decls.get(c).kind();
        if matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
            break;
        }
        if !out.contains(&c) {
            out.push(c);
        }
        cur = ast.decls.lexical_ctx(c);
    }
    out
}

/// True when row `id` is proved by its holder chain to belong strictly to a
/// different declaration than `d` (e.g. a sibling declarator in a group or a
/// second namespace-member declaration expanded from the same macro).
///
/// Never drops a row with no holders, a row held by a namespace/TU/transparent
/// container, a row held by an ancestor or descendant of `d`, or a row inside a
/// class/enum definition nested in `d`'s declaration (such as
/// `typedef struct S { T m; } T2;`).
pub fn row_proved_other_decl(ast: &Ast, d: DeclId, id: WrittenRefId) -> bool {
    let refs = &ast.written_refs;
    let holders = refs.holders(id);
    if holders.is_empty() {
        return false;
    }
    let self_ids = decl_self_ids(ast, d);
    let d_anc = decl_ancestors(ast, d);
    let d_is_type_decl = matches!(
        ast.decls.get(d).kind(),
        DeclKind::Typedef | DeclKind::TypeAlias | DeclKind::Function | DeclKind::Var
    );

    holders.iter().all(|&h| {
        let h_kind = ast.decls.get(h).kind();
        if matches!(
            h_kind,
            DeclKind::Namespace
                | DeclKind::TranslationUnit
                | DeclKind::LinkageSpec
                | DeclKind::Export
        ) {
            return false;
        }
        if d_anc.contains(&h) {
            return false;
        }
        // Walk `h`'s chain upward. If it reaches any self-id of `d`, `h` is
        // nested inside `d` (e.g. a parameter or prototype parameter of `d`).
        let mut cur = Some(h);
        let mut saw_tag = false;
        for _ in 0..CHAIN_BOUND {
            let Some(c) = cur else { break };
            if self_ids.contains(&c) {
                return false;
            }
            let kind = ast.decls.get(c).kind();
            if matches!(kind, DeclKind::CXXRecord | DeclKind::Enum)
                && ast.closure_owner(c).is_none()
            {
                saw_tag = true;
            }
            if matches!(
                kind,
                DeclKind::Namespace
                    | DeclKind::TranslationUnit
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            ) {
                break;
            }
            if let Some(owner) = refs.prototype_param_owner(c) {
                cur = Some(owner);
                continue;
            }
            if let Some(owner) = ast.closure_owner(c)
                && owner != c
            {
                cur = Some(owner);
                continue;
            }
            cur = ast.decls.lexical_ctx(c).or_else(|| ast.decls.get(c).ctx());
        }
        // Conservative guard: if `h` is inside a tag definition while `d` is a
        // typedef/function/var, a tag can be defined inline inside `d`'s
        // decl-specifier-seq (`typedef struct S { T m; } T2;`) while having the
        // enclosing namespace as its lexical context. Do not drop unless `h`'s
        // tag is clearly not nested inside `d` (which we check by keeping tag
        // rows fail-closed when `d` is a typedef/fn/var with a same-scope tag).
        if saw_tag && d_is_type_decl {
            // Only drop if `h`'s enclosing tag has an extent strictly disjoint
            // from `d`'s extent — conservatively return false here so inline
            // tag definitions are never silently dropped.
            return false;
        }
        true
    })
}

/// Proved interior exclusion for a function body: true ONLY when expansion
/// point `at` is strictly inside `(x(body.lo), x(body.hi))` in TU order.
/// A row on a boundary (such as a macro-expanded body where
/// `x(body.lo) == x(at) == x(body.hi)`) is NOT excluded.
pub fn in_strict_body(loc_src: LocSource<'_>, body: Span, at: Loc) -> bool {
    if !body.is_valid() || !loc_src.is_known_file_loc(at) {
        return false;
    }
    let blo = loc_src.expansion_loc(body.lo);
    let bhi = loc_src.expansion_loc(body.hi);
    loc_src.is_known_file_loc(blo)
        && loc_src.is_known_file_loc(bhi)
        && loc_src.cmp_in_tu(blo, at).is_lt()
        && loc_src.cmp_in_tu(at, bhi).is_lt()
}

/// Proved interior exclusion for any function body enclosing declaration `enc`.
pub fn in_strict_enclosing_body(ast: &Ast, loc_src: LocSource<'_>, enc: DeclId, at: Loc) -> bool {
    let mut cur = Some(enc);
    for _ in 0..CHAIN_BOUND {
        let Some(c) = cur else { return false };
        let k = ast.decls.get(c).kind();
        if matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit) {
            return false;
        }
        if matches!(
            k,
            DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
                | DeclKind::CXXDeductionGuide
        ) && let Some(e) = ast.decl_extent(c)
            && in_strict_body(loc_src, e.body, at)
        {
            return true;
        }
        cur = ast.decls.get(c).ctx();
    }
    false
}

/// Proved interior exclusion for a parameter default argument: true ONLY when
/// expansion point `at` is proved inside `enc`'s default-argument expression
/// (strictly before `x(ext.own.hi)`, and strictly after `x(begin)` — or at
/// `x(begin)` when `begin` is a literal file token of the default-argument
/// expression itself, strictly after `=`).
pub fn in_strict_default_arg(ast: &Ast, loc_src: LocSource<'_>, enc: DeclId, at: Loc) -> bool {
    if !loc_src.is_known_file_loc(at) {
        return false;
    }
    let mut cur = Some(enc);
    for _ in 0..CHAIN_BOUND {
        let Some(c) = cur else { return false };
        let kind = ast.decls.get(c).kind();
        if matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
            return false;
        }
        if kind == DeclKind::ParmVar
            && let Some(arg) = ast.decls.param(c).and_then(|p| p.default_arg)
            && let Some(ext) = ast.decl_extent(c)
            && ext.own.is_valid()
        {
            let raw_begin = ast.begin_loc(arg);
            let dlo = loc_src.expansion_loc(raw_begin);
            let dhi = loc_src.expansion_loc(ext.own.hi);
            if loc_src.is_known_file_loc(dlo)
                && loc_src.is_known_file_loc(dhi)
                && loc_src.cmp_in_tu(dlo, dhi).is_lt()
                && loc_src.cmp_in_tu(at, dhi).is_lt()
            {
                let after_lo = if raw_begin.is_file() {
                    !loc_src.cmp_in_tu(at, dlo).is_lt()
                } else {
                    loc_src.cmp_in_tu(dlo, at).is_lt()
                };
                if after_lo {
                    return true;
                }
            }
        }
        cur = ast.decls.lexical_ctx(c);
    }
    false
}

/// Proved interior exclusion for any default argument of function declaration `d`.
pub fn in_strict_decl_default_arg(ast: &Ast, loc_src: LocSource<'_>, d: DeclId, at: Loc) -> bool {
    ast.decls.function(d).is_some_and(|f| {
        ast.lists.iter::<DeclId>(f.params).any(|p| in_strict_default_arg(ast, loc_src, p, at))
    })
}

/// Canonical entity key for coverage-tripwire matching between semantic walk
/// leaves and checked written-reference rows.
pub fn tripwire_canon(ast: &Ast, d: DeclId) -> DeclId {
    let d = ast.strip_shadow(d);
    if ast.decls.get(d).kind() == DeclKind::Namespace {
        ast.primary_context(ast.redecl_context(d))
    } else {
        ast.first(d)
    }
}

#[cfg(test)]
mod tests {
    use kiln_source::ExpansionKind;

    use super::*;

    /// The walk [`TuLocOrder::build`] did before WP-5452: every location
    /// maps through the source manager and walks its whole include chain.
    #[expect(clippy::disallowed_methods, reason = "test: the reference walk")]
    fn walk_reference(sm: &SourceManager, locs: &[Loc]) -> String {
        let mut seen: FxHashSet<Loc> = FxHashSet::default();
        let mut files = Vec::new();
        for &raw in locs {
            if !raw.is_valid() {
                continue;
            }
            let mut cur = sm.expansion_loc(raw);
            for _ in 0..128 {
                if !cur.is_file() {
                    break;
                }
                let Some((base, end)) = sm.entry_bounds(cur) else { break };
                let inc = sm.include_loc(cur);
                if seen.insert(base) {
                    let root_rank = file_root_rank(sm, cur);
                    files.push(FileEntry { base, end, include_loc: inc, root_rank });
                }
                if !inc.is_file() || inc == cur {
                    break;
                }
                cur = inc;
            }
        }
        files.sort_unstable_by_key(|e| e.base);
        format!("{files:?}")
    }

    fn walk(sm: &SourceManager, locs: &[Loc]) -> String {
        let expansions = expansion_snapshot(sm);
        let mut w = FileWalk::new(sm);
        for &raw in locs {
            if raw.is_valid() {
                w.record(outermost_in(&expansions, raw));
            }
        }
        let mut files = w.files;
        files.sort_unstable_by_key(|e| e.base);
        format!("{files:?}")
    }

    /// WP-5452: the snapshot's expansion vector and file walk record
    /// exactly what the per-location walk did, across a 140-deep include
    /// chain (past the 128-step cap, entered first deep, then shallower),
    /// a second header, and nested macro and argument expansions.
    #[test]
    #[expect(clippy::disallowed_methods, reason = "test: the reference mapping")]
    fn the_snapshot_walk_records_what_the_per_location_walk_did() {
        let sm = SourceManager::new();
        let main =
            sm.add_virtual("m.cpp", "#include \"h\"\n#include \"g\"\nint x;\n".into()).unwrap();
        let h = sm.add_virtual("h", "#include \"h\"\nint y;\n".into()).unwrap();
        let g = sm.add_virtual("g", "int z;\n".into()).unwrap();
        let mut chain = vec![sm.add_inclusion(h, sm.loc(main, 9)).unwrap()];
        for _ in 1..140 {
            let prev = *chain.last().unwrap();
            chain.push(sm.add_inclusion(h, prev.with_offset(9)).unwrap());
        }
        let g_main = sm.add_inclusion(g, sm.loc(main, 22)).unwrap();
        let g_deep = sm.add_inclusion(g, chain[2].with_offset(14)).unwrap();
        let tok = Span::new(chain[50].with_offset(13), chain[50].with_offset(16));
        let m1 = sm
            .add_expansion(chain[50].with_offset(13), 3, tok, ExpansionKind::Macro { name: tok })
            .unwrap();
        let arg = Span::new(m1.with_offset(1), m1.with_offset(2));
        let m2 = sm.add_expansion(g_main.with_offset(4), 1, arg, ExpansionKind::MacroArg).unwrap();
        let tok3 = Span::new(chain[130].with_offset(14), chain[130].with_offset(15));
        let m3 = sm.add_expansion(m2, 1, tok3, ExpansionKind::Macro { name: tok3 }).unwrap();

        let expansions = expansion_snapshot(&sm);
        assert_eq!(expansions.len(), 3);
        for &(base, end, exp) in &expansions {
            assert_eq!(exp, sm.expansion_loc(base));
            for l in [base, base.with_offset(1), end] {
                assert_eq!(outermost_in(&expansions, l), sm.expansion_loc(l));
            }
        }
        assert_eq!(outermost_in(&expansions, m3.with_offset(2)), Loc::INVALID);

        let locs = [
            chain[139].with_offset(14),
            chain[139].with_offset(15),
            chain[20].with_offset(14),
            m2,
            chain[134].with_offset(14),
            m3.with_offset(1),
            g_deep.with_offset(2),
            Loc::INVALID,
            m1.with_offset(2),
            sm.loc(main, 30),
            g_main.with_offset(1),
            chain[0].with_offset(14),
        ];
        assert_eq!(walk(&sm, &locs), walk_reference(&sm, &locs));
        for i in 0..locs.len() {
            let mut rotated = locs.to_vec();
            rotated.rotate_left(i);
            assert_eq!(walk(&sm, &rotated), walk_reference(&sm, &rotated), "rotation {i}");
            rotated.reverse();
            assert_eq!(walk(&sm, &rotated), walk_reference(&sm, &rotated), "reversed {i}");
        }
    }
}
