//! Expansion-mapped and holder-attributed written-reference coverage
//! (`rows_covering`, proved interior exclusions, and TU-order snapshot).
//!
//! Used by both `View::stable_uncached` (`ns_lookup.rs`) and the driver's
//! own-signature checks (`kiln_driver::requal::namespace_declarator`) so both
//! share one superset collection and one proved-exclusion rule (spec/ast.md).

use std::cmp::Ordering;

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{ExpansionKind, Loc, SourceManager, Span};

use crate::Ast;
use crate::decl::DeclKind;
use crate::exact_map::is_before_in_tu;
use crate::ids::DeclId;
use crate::written_refs::WrittenRefId;

const CHAIN_BOUND: usize = 64;

/// A single file entry recorded in [`TuLocOrder`].
#[derive(Clone, Copy, Debug)]
struct FileEntry {
    base: Loc,
    end: Loc,
    include_loc: Loc,
    root_rank: u8,
}

/// Where a token's characters were spelled (spec/ast.md §4.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenOrigin {
    /// Spelled directly in ordinary file text (not inside a macro expansion).
    File(Loc),
    /// Spelled in a macro argument (file text), reaching its spelling file
    /// location solely through `ExpansionKind::MacroArg` links.
    MacroArg(Loc),
    /// Spelled inside a `#define` replacement list.
    MacroBody(Loc),
}

impl TokenOrigin {
    /// The file location where the token's characters were written.
    pub const fn file_loc(self) -> Loc {
        match self {
            Self::File(loc) | Self::MacroArg(loc) | Self::MacroBody(loc) => loc,
        }
    }
}

/// One macro expansion entry recorded in [`TuLocOrder`].
#[derive(Clone, Copy, Debug)]
struct ExpansionLocEntry {
    base: Loc,
    end: Loc,
    outermost_exp_loc: Loc,
    file_spelling: Loc,
    /// `Some(true)` if every spelling step from `base` to `file_spelling` is
    /// `ExpansionKind::MacroArg`; `Some(false)` if it passes through a
    /// `Macro` replacement list; `None` for `#embed` or incomplete chains.
    is_macro_arg: Option<bool>,
}

/// Self-contained snapshot of [`SourceManager`]'s file inclusion order and
/// macro-expansion mappings, stored on transient `NsLayout` so `View` queries
/// without a `&SourceManager` can still evaluate expansion-mapped TU order
/// without raw location comparisons.
#[derive(Clone, Debug, Default)]
pub struct TuLocOrder {
    /// Known file entries sorted by `base`.
    files: Vec<FileEntry>,
    /// Macro expansion entries sorted by `base`.
    expansions: Vec<ExpansionLocEntry>,
}

fn is_macro_arg_to_file(sm: &SourceManager, mut loc: Loc) -> Option<bool> {
    if !loc.is_macro() {
        return Some(false);
    }
    for _ in 0..1024 {
        let info = sm.expansion_info(loc)?;
        match info.kind {
            ExpansionKind::MacroArg => {
                loc = sm.immediate_spelling_loc(loc);
                if !loc.is_macro() {
                    return loc.is_file().then_some(true);
                }
            }
            ExpansionKind::Macro { .. } => {
                return sm.spelling_loc(loc).is_file().then_some(false);
            }
            ExpansionKind::Embed => return None,
        }
    }
    None
}

impl TuLocOrder {
    /// Builds a TU-order snapshot covering all locations reachable from `ast`
    /// and all macro expansions recorded in `sm`.
    #[expect(
        clippy::disallowed_methods,
        reason = "position: TU include chain for expansion-mapped written-ref coverage"
    )]
    pub fn build(ast: &Ast, sm: &SourceManager) -> Self {
        let mut expansions: Vec<ExpansionLocEntry> = sm
            .expansion_entries(0)
            .map(|entry| {
                let base = entry.info.base;
                let end = base.with_offset(entry.info.len);
                let outermost_exp_loc = sm.expansion_loc(base);
                let file_spelling = sm.spelling_loc(base);
                let is_macro_arg = is_macro_arg_to_file(sm, base);
                ExpansionLocEntry { base, end, outermost_exp_loc, file_spelling, is_macro_arg }
            })
            .collect();
        expansions.sort_unstable_by_key(|e| e.base);

        let mut seen_bases: FxHashSet<Loc> = FxHashSet::default();
        let mut files: Vec<FileEntry> = Vec::new();
        let mut record_file_loc = |raw: Loc| {
            if !raw.is_valid() {
                return;
            }
            let mut cur = sm.expansion_loc(raw);
            for _ in 0..128 {
                if !cur.is_file() {
                    break;
                }
                let Some((base, end)) = sm.entry_bounds(cur) else {
                    break;
                };
                let inc = sm.include_loc(cur);
                if seen_bases.insert(base) {
                    let root_rank = file_root_rank(sm, cur);
                    files.push(FileEntry { base, end, include_loc: inc, root_rank });
                }
                if !inc.is_file() || inc == cur {
                    break;
                }
                cur = inc;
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
        for e in &expansions {
            record_file_loc(e.outermost_exp_loc);
            record_file_loc(e.file_spelling);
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

    fn find_expansion(&self, loc: Loc) -> Option<ExpansionLocEntry> {
        if !loc.is_macro() {
            return None;
        }
        let i = self.expansions.partition_point(|e| e.base <= loc).checked_sub(1)?;
        let e = self.expansions[i];
        (loc <= e.end).then_some(e)
    }

    /// Maps `loc` to its outermost expansion file location.
    pub fn expansion_loc(&self, loc: Loc) -> Loc {
        if !loc.is_macro() {
            return loc;
        }
        self.find_expansion(loc).map_or(Loc::INVALID, |e| e.outermost_exp_loc)
    }

    /// Maps `loc` to the file location where its characters were spelled.
    pub fn spelling_loc(&self, loc: Loc) -> Loc {
        if !loc.is_macro() {
            return loc;
        }
        let Some(e) = self.find_expansion(loc) else {
            return Loc::INVALID;
        };
        if !e.file_spelling.is_file() {
            return Loc::INVALID;
        }
        e.file_spelling.with_offset(loc.to_raw() - e.base.to_raw())
    }

    /// Classifies `loc` as plain file text, macro-argument file text, or
    /// macro replacement-list text, together with its file spelling location.
    /// Returns `None` when expansion evidence is incomplete or unmapped.
    pub fn token_origin(&self, loc: Loc) -> Option<TokenOrigin> {
        if !loc.is_valid() {
            return None;
        }
        if !loc.is_macro() {
            return self.is_known_file_loc(loc).then_some(TokenOrigin::File(loc));
        }
        let e = self.find_expansion(loc)?;
        let is_arg = e.is_macro_arg?;
        if !e.file_spelling.is_file() {
            return None;
        }
        let spelled = e.file_spelling.with_offset(loc.to_raw() - e.base.to_raw());
        if !self.is_known_file_loc(spelled) {
            return None;
        }
        Some(if is_arg { TokenOrigin::MacroArg(spelled) } else { TokenOrigin::MacroBody(spelled) })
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

    /// Cached TU-order sort key equivalent to [`Self::cmp_in_tu`], for use
    /// with `slice::sort_by_cached_key`.
    pub fn tu_order_key(&self, loc: Loc) -> Option<(u8, Vec<Loc>)> {
        let mut chain = self.include_chain(loc);
        if chain.is_empty() {
            return None;
        }
        chain.reverse();
        let root_rank = chain[0].1;
        let locs = chain.into_iter().map(|(l, _)| l).collect();
        Some((root_rank, locs))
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
        return ast.primary_context(ast.redecl_context(d));
    }
    if let Some((_, info)) = ast.spec_info(d) {
        return ast.first(info.template);
    }
    if let Some((crate::decl::TemplLinkKind::PartialSpecialization, i)) = ast.templ_link(d).get()
        && let Some(partial) = ast.templates.partial(i)
    {
        return ast.first(partial.template);
    }
    ast.first(d)
}
