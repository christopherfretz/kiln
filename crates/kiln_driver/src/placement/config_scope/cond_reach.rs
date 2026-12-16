//! Step 7. Follow replacement lists from written value tests, then check
//! binding separately at each site. An inactive or later definition alone
//! cannot close an externally supplied name.
#[cfg(test)]
pub(super) mod counts;
mod memo;
mod platform;
mod project;
#[cfg(test)]
mod wp5364;
pub(super) use super::macro_closure::Atom;
use super::macro_closure::{Builder, DefOrigin, Flags, MacroClosure, PieceSet, Seen};
use super::numeric_fallback::{RESOURCE_STDINT_HOSTED_COND, RESOURCE_STDINT_TEXT};
use super::pieces::Pieces;
pub(super) use platform::Platform;

use super::{
    A6Deps, ArmTargetLookup, Ast, CondArmMap, CondIx, CondKind, CondOutcome, CondWitness, FileId,
    FxHashMap, FxHashSet, Interner, Loc, NameTable, ParsedParams, PlacementIndex, PpRecord, Punct,
    SourceManager, Symbol, TokKind, WaivedArmTarget, condition_stack, is_pp_cond_builtin_op,
    is_pp_cond_keyword, tu_cmp_paths_order, tu_path,
};

type Path = Vec<(Loc, Loc)>;

struct Site {
    at: Loc,
    witness: Option<CondWitness>,
    expression: Vec<Atom>,
    skipped: bool,
}

enum WrittenDefined {
    Absent,
    Present,
    ReturnedCallee,
}

impl Site {
    /// In ID(FWD)(defined(X)) even a paste-free first call can supply
    /// the callee for the next group. The regular direct-call scan does
    /// not see an identifier immediately before this opening paren.
    fn written_defined(&self, cx: &Context<'_>, inputs: &Inputs) -> WrittenDefined {
        let syms = cx.syms;
        if !self
            .expression
            .iter()
            .any(|atom| matches!(atom, Atom::Ident(id, _) if syms.as_str(*id)=="defined"))
        {
            return WrittenDefined::Absent;
        }
        let mut depth = 0usize;
        let mut run = 0usize;
        let mut indirection = false;
        let mut returned = None;
        let mut after_close = false;
        let mut found = WrittenDefined::Absent;
        for &token in &self.expression {
            match token {
                Atom::Punct(Punct::LParen) => {
                    depth += 1;
                    if (after_close || (run > 1 && indirection)) && returned.is_none() {
                        returned = Some(depth);
                    }
                }
                Atom::Punct(Punct::RParen) => {
                    if returned == Some(depth) {
                        returned = None;
                    }
                    depth = depth.saturating_sub(1);
                }
                Atom::Ident(id, _) if syms.as_str(id) == "defined" => {
                    if returned.is_some() {
                        return WrittenDefined::ReturnedCallee;
                    }
                    found = WrittenDefined::Present;
                }
                _ => {}
            }
            if let Atom::Ident(id, _) = token {
                run += 1;
                indirection |= inputs.indirect(id);
            } else {
                run = 0;
                indirection = false;
            }
            after_close = token == Atom::Punct(Punct::RParen);
        }
        found
    }
}

enum Origin {
    User(Loc),
    Platform(Platform),
    // Command-line, prefix and skipped definitions contribute tokens but never bind.
    Other,
}

struct Definition {
    func_like: bool,
    origin: Origin,
    params: Vec<Symbol>,
    body: Vec<Atom>,
}

#[derive(Default)]
pub(super) struct Inputs {
    sites: Vec<Site>,
    defs: FxHashMap<Symbol, Vec<Definition>>,
    invalid: FxHashSet<Symbol>,
    removals: FxHashMap<Symbol, Vec<Loc>>,
    errors: Vec<Loc>,
}

pub(super) struct Context<'a> {
    pub graph: Option<&'a MacroClosure>,
    pub sm: &'a SourceManager,
    pub index: &'a PlacementIndex,
    pub pp: &'a PpRecord,
    pub ast: &'a Ast,
    pub syms: &'a Interner,
    pub guards: &'a FxHashSet<CondIx>,
    pub prefix: &'a [Loc],
    pub wrappers: &'a FxHashMap<Symbol, usize>,
    pub systems: &'a FxHashSet<Loc>,
    /// Skipped headers read for the shared macro graph (WP-5312).
    pub scratch: Option<&'a SourceManager>,
    /// Conditional-arm map for A6 receipt construction when
    /// `allow_hosted_stdint_a6` is enabled (WP-5393).
    pub arms: &'a CondArmMap,
    /// Permit A6 exclusion of the untaken freestanding `#else` arm in the
    /// shipped resource `<stdint.h>` wrapper (WP-5393).
    pub allow_hosted_stdint_a6: bool,
}

struct Position {
    path: Path,
    arms: Vec<CondIx>,
}

impl<'a> Context<'a> {
    fn graph(&self) -> &'a MacroClosure {
        self.graph.expect("product expansion requires a paste")
    }

    fn instances(&self) -> FxHashMap<FileId, Vec<Loc>> {
        let mut instances = FxHashMap::<FileId, Vec<Loc>>::default();
        for &base in self.systems {
            if let Some((file, _)) = self.sm.offset_of(base) {
                instances.entry(file).or_default().push(base);
            }
        }
        instances
    }

    fn position(&self, at: Loc, own: Option<CondIx>) -> Position {
        let base = self.sm.entry_bounds(at).map_or(Loc::INVALID, |(b, _)| b);
        let path = tu_path(self.sm, self.index, base, at);
        let mut arms = Vec::new();
        for &(base, loc) in &path {
            let start = arms.len();
            for c in condition_stack(self.sm, self.pp, base, loc) {
                let opener = self.pp.cond(c).opener().unwrap_or(c);
                if Some(opener) != own && !self.guards.contains(&opener) {
                    arms.push(c);
                }
            }
            arms[start..].reverse();
        }
        Position { path, arms }
    }

    fn precedes(&self, earlier: &Path, later: &Path) -> bool {
        tu_cmp_paths_order(self.prefix, earlier, later).is_lt()
    }

    /// A direct definition or terminal error must cover every sibling,
    /// including a final else. A nested definition cannot cover its parent.
    fn complete_chain(&self, arm: CondIx, covered: &FxHashSet<CondIx>) -> Option<Loc> {
        let mut c = self.pp.cond(arm).opener()?;
        loop {
            if !covered.contains(&c) {
                return None;
            }
            let next = self.pp.cond(c).next()?;
            if self.pp.cond(next).kind() == CondKind::Endif {
                return (self.pp.cond(c).kind() == CondKind::Else)
                    .then_some(self.pp.cond(next).hash);
            }
            c = next;
        }
    }
}

enum Binding {
    User(Vec<Position>),
    Platform(Vec<Path>),
    Builtin,
    None,
}

impl Binding {
    fn user_depth(&self, cx: &Context<'_>, site: &Position) -> Option<usize> {
        let Self::User(positions) = self else { return None };
        positions
            .iter()
            .filter(|p| site.arms.starts_with(&p.arms) && cx.precedes(&p.path, &site.path))
            .map(|p| p.arms.len())
            .min()
    }

    fn at(&self, cx: &Context<'_>, site: &Position) -> bool {
        match self {
            Self::User(positions) => positions
                .iter()
                .any(|p| site.arms.starts_with(&p.arms) && cx.precedes(&p.path, &site.path)),
            Self::Platform(paths) => paths.iter().any(|p| cx.precedes(p, &site.path)),
            Self::Builtin => true,
            Self::None => false,
        }
    }
}

impl Definition {
    fn binding(
        &self,
        cx: &Context<'_>,
        instances: &FxHashMap<FileId, Vec<Loc>>,
        covered: &FxHashSet<CondIx>,
    ) -> Binding {
        match self.origin {
            Origin::User(hash) => {
                let pos = cx.position(hash, None);
                let mut positions = Vec::new();
                if let Some(&arm) = pos.arms.last()
                    && let Some(end) = cx.complete_chain(arm, covered)
                {
                    positions.push(cx.position(end, cx.pp.cond(arm).opener()));
                }
                positions.push(pos);
                Binding::User(positions)
            }
            Origin::Platform(Platform::Builtin) => Binding::Builtin,
            Origin::Platform(p) => {
                Binding::Platform(p.live_paths(cx.sm, cx.index, cx.pp, instances))
            }
            Origin::Other => Binding::None,
        }
    }
}

impl Inputs {
    // A binding that cannot stop the ordinary reach walk cannot justify
    // omitting the replacement of a written argument either.
    fn stable(&self, sym: Symbol, table: &NameTable) -> bool {
        !self.invalid.contains(&sym)
            && !table.pragma_pushed_or_popped.contains(&sym)
            && !table.entries.get(&sym).is_some_and(|e| e.has_undef || e.cmdline)
    }

    // A sequence of identifiers before a written defined operand can
    // supply a callee without a paste. Only inspect the reachable lists
    // for the two relevant flags, without constructing the product graph.
    fn indirect(&self, id: Symbol) -> bool {
        let mut pending = vec![id];
        let mut seen = FxHashSet::default();
        while let Some(sym) = pending.pop() {
            if !seen.insert(sym) {
                continue;
            }
            let Some(defs) = self.defs.get(&sym) else {
                return sym == id;
            };
            for d in defs {
                if matches!(d.body.last(), None | Some(Atom::Ident(..))) {
                    return true;
                }
                for tok in &d.body {
                    if let Atom::Ident(next, _) = tok
                        && !d.params.contains(next)
                        && self.defs.contains_key(next)
                    {
                        pending.push(*next);
                    }
                }
            }
        }
        false
    }

    pub(super) fn site(&mut self, at: Loc, witness: Option<CondWitness>, expression: Vec<Atom>) {
        self.sites.push(Site { at, witness, expression, skipped: false });
    }
    pub(super) fn skipped_site(
        &mut self,
        at: Loc,
        witness: Option<CondWitness>,
        expression: Vec<Atom>,
    ) {
        // Synthetic skipped arms cannot contain a binding definition.
        // Only arms through the real include can match a binding prefix.
        self.sites.push(Site { at, witness, expression, skipped: true });
    }
    pub(super) fn error(&mut self, hash: Loc) {
        self.errors.push(hash);
    }
    pub(super) fn platform_undef(&mut self, sym: Symbol, hash: Loc) {
        self.removals.entry(sym).or_default().push(hash);
    }

    /// A system reset disqualifies user dominance. For a platform-only
    /// name, retain just live definitions after every recorded removal.
    fn after_removals(
        &self,
        cx: &Context<'_>,
        sym: Symbol,
        defs: &[Definition],
        origins: &mut [Binding],
        instances: &FxHashMap<FileId, Vec<Loc>>,
    ) {
        if !defs.iter().all(|d| matches!(d.origin, Origin::Platform(_))) {
            for binding in origins.iter_mut() {
                if !matches!(binding, Binding::User(_)) || self.removals.contains_key(&sym) {
                    *binding = Binding::None;
                }
            }
            return;
        }
        let Some(removals) = self.removals.get(&sym) else {
            return;
        };
        for &hash in removals {
            let Some((file, off)) = cx.sm.offset_of(hash) else {
                origins.fill_with(|| Binding::None);
                return;
            };
            let Some(bases) = instances.get(&file) else {
                origins.fill_with(|| Binding::None);
                return;
            };
            for &base in bases {
                let Some(at) = cx.sm.loc_in_range_of(base, off) else {
                    origins.fill_with(|| Binding::None);
                    return;
                };
                let removal = tu_path(cx.sm, cx.index, base, at);
                for origin in origins.iter_mut() {
                    if let Binding::Platform(paths) = origin {
                        paths.retain(|p| cx.precedes(&removal, p));
                    } else {
                        *origin = Binding::None;
                    }
                }
            }
        }
    }

    pub(super) fn invalidate(&mut self, sym: Symbol) {
        self.invalid.insert(sym);
    }
    pub(super) fn platform(
        &mut self,
        name: Symbol,
        p: &ParsedParams,
        body: Vec<Atom>,
        origin: Platform,
    ) {
        self.define(name, p, body, Origin::Platform(origin));
    }
    pub(super) fn user(
        &mut self,
        name: Symbol,
        p: &ParsedParams,
        body: Vec<Atom>,
        hash: Option<Loc>,
    ) {
        self.define(name, p, body, hash.map_or(Origin::Other, Origin::User));
    }
    fn define(&mut self, name: Symbol, p: &ParsedParams, body: Vec<Atom>, origin: Origin) {
        let mut params = p.params.clone();
        params.extend(p.variadic_param);
        self.defs.entry(name).or_default().push(Definition {
            func_like: p.func_like,
            origin,
            params,
            body,
        });
    }

    /// Structure omits both definition tables. Its graph comes from the
    /// same uncapped lexer pass that supplied Step 7's binding evidence.
    /// The annotation routes require Full and never consume this fallback.
    pub(super) fn structure_graph(
        &self,
        syms: &Interner,
        sm: &SourceManager,
        pp: &PpRecord,
        table: &NameTable,
    ) -> MacroClosure {
        let mut builder = Builder::new(syms);
        for (&id, defs) in &self.defs {
            for d in defs {
                let origin = match d.origin {
                    Origin::Platform(Platform::Builtin) => DefOrigin::NonFile,
                    Origin::Other => DefOrigin::Scratch,
                    Origin::User(at) | Origin::Platform(Platform::Header(at)) => {
                        if sm
                            .entry_bounds(at)
                            .is_some_and(|(base, _)| crate::placement::is_live(sm, pp, base, at))
                        {
                            DefOrigin::Live
                        } else {
                            DefOrigin::Skipped
                        }
                    }
                };
                builder.define(syms.as_str(id), d.func_like, &d.params, &d.body, origin);
            }
        }
        for &id in self
            .invalid
            .iter()
            .chain(self.removals.keys())
            .chain(&table.pragma_pushed_or_popped)
            .chain(table.entries.iter().filter_map(|(id, e)| e.has_undef.then_some(id)))
        {
            builder.state_change(syms.as_str(id));
        }
        builder.finish()
    }

    /// Only names with a definition or a use can affect running text or
    /// extend the closure. Other products are checked lazily against the
    /// site's final `Pieces` by `pasted_result_is_closed`.
    fn candidates<'a>(&self, table: &NameTable, cx: &Context<'a>) -> Vec<(&'a str, Symbol)> {
        // Macro names are handled by the shared substring index. Running
        // names and scratch-only definitions have no record node.
        let mut names = self
            .defs
            .keys()
            .chain(table.entries.keys())
            .chain(&table.used_in_body_or_running)
            .map(|&id| (cx.syms.as_str(id), id))
            .filter(|&(s, _)| cx.graph().id(s).is_none())
            .collect::<Vec<_>>();
        names.sort_unstable_by_key(|&(s, _)| s);
        names.dedup();
        names
    }

    fn bindings(
        &self,
        cx: &Context<'_>,
        sym: Symbol,
        defs: &[Definition],
        instances: &FxHashMap<FileId, Vec<Loc>>,
        errors: &FxHashSet<CondIx>,
    ) -> Vec<Binding> {
        let mut covered = errors.clone();
        for def in defs {
            if let Origin::User(hash) = def.origin
                && let Some(&c) = cx.position(hash, None).arms.last()
            {
                covered.insert(c);
            }
        }
        let mut origins =
            defs.iter().map(|d| d.binding(cx, instances, &covered)).collect::<Vec<_>>();
        self.after_removals(cx, sym, defs, &mut origins, instances);
        origins
    }

    pub(super) fn resolve(&self, table: &mut NameTable, cx: &mut Context<'_>) -> bool {
        // The ordinary binding walk needs only the lists already collected
        // by Step 7. Its first reachable paste switches this pass to the
        // indexed graph. Replaying marks is idempotent (first witness wins).
        if let Some(done) = self.walk(table, cx) {
            return done;
        }
        cx.graph = Some(if cx.pp.scope() == super::PpRecordScope::Full {
            super::macro_record::get(cx.index, cx.ast, cx.sm, cx.pp, cx.scratch)
        } else {
            cx.index.macro_closure(|| self.structure_graph(cx.syms, cx.sm, cx.pp, table))
        });
        self.walk(table, cx).expect("graph initialized")
    }

    fn walk(&self, table: &mut NameTable, cx: &Context<'_>) -> Option<bool> {
        let mut lists = Lists::new(self, table, cx);
        // Later mark_tested calls add no new definitions or running identifiers.
        let mut candidates: Option<Vec<_>> = None;
        table.paste_sites.clear();
        table.hosted_stdint_a6_deps = A6Deps::None;
        let mut memo = memo::Cache::default();
        for site in &self.sites {
            let own = site.witness.filter(|_| !site.skipped).map(|w| w.0);
            if own.is_some_and(|op| cx.guards.contains(&op)) {
                continue;
            }
            let at = cx.position(site.at, own);
            if let Some(names) = &candidates
                && memo.covers(site, &at, cx, names, table)
            {
                continue;
            }
            let mut reusable = !site.skipped && site.witness.is_some();
            let mut required = 0;
            let mut reach = Reach::default();

            let mut written = Summary::read(cx, &site.expression, &[], None);
            lists.exclude_raw_argument(site, &at, cx, table, &mut written);
            reach.include(cx, &written);
            let defined = match site.written_defined(cx, self) {
                WrittenDefined::Absent => false,
                WrittenDefined::Present => true,
                WrittenDefined::ReturnedCallee => {
                    table.note_defined_in_body(site.witness);
                    return Some(false);
                }
            };
            loop {
                while let Some(sym) = reach.pending.pop() {
                    if let Some(depth) = lists.follow(sym, site, &at, table, &mut reach, cx) {
                        required = required.max(depth);
                    } else {
                        reusable = false;
                    }
                }
                // Prescan can start outside any written call group. A
                // replacement may supply the opening paren, or a paste
                // may synthesize the callee before a written group.
                if defined && reach.flags.intersects(Flags::OPENS_PAREN | Flags::DERIVED_CALLEE) {
                    table.note_defined_in_body(site.witness);
                    return Some(false);
                }
                if !reach.flags.contains(Flags::PASTE) {
                    break;
                }
                let project = lists.project.as_ref()?;
                if reach.opaque
                    || (!reach.products_closed && !project.products(cx, &mut reach, defined))
                {
                    table.note_defined_in_body(site.witness);
                    return Some(false);
                }
                if !reach.pending.is_empty() {
                    continue;
                }
                let names = candidates.get_or_insert_with(|| self.candidates(table, cx));
                let Some(pieces) = reach.running(cx, names, defined) else {
                    table.note_defined_in_body(site.witness);
                    return Some(false);
                };
                if reach.pending.is_empty() {
                    table.paste_sites.push(pieces);
                    break;
                }
            }
            reach.check_reads(cx, site);
            if reusable && reach.flags.contains(Flags::PASTE) {
                memo.store(
                    site,
                    at,
                    required,
                    reach,
                    cx,
                    candidates.as_deref().unwrap_or_default(),
                );
            }
        }
        Some(true)
    }
}

// The site decides which lists bind. Their local frontiers depend
// only on the first-argument proof and this pass's wrapper policy.
struct Lists<'a> {
    inputs: &'a Inputs,
    project: Option<project::Project<'a>>,
    instances: FxHashMap<FileId, Vec<Loc>>,
    errors: FxHashSet<CondIx>,
    hosted_stdint_else: FxHashMap<FileId, (std::ops::Range<u32>, WaivedArmTarget)>,
    bindings: FxHashMap<Symbol, Vec<Binding>>,
    summaries: FxHashMap<(Symbol, usize, Option<Symbol>), Summary>,
}

fn resource_stdint_else_range(
    cx: &Context<'_>,
    fid: FileId,
) -> Option<(std::ops::Range<u32>, WaivedArmTarget)> {
    let mut range: Option<std::ops::Range<u32>> = None;
    let mut target: Option<WaivedArmTarget> = None;
    for (idx, row) in cx.pp.conds().iter().enumerate() {
        let Some((f, _)) = cx.sm.offset_of(row.hash) else { continue };
        if f != fid || row.kind() != CondKind::If {
            continue;
        }
        let Some(cond_text) = cx.sm.span_text(row.condition()) else { continue };
        if cond_text.trim() != RESOURCE_STDINT_HOSTED_COND {
            continue;
        }
        let row_ix = CondIx::from_index(idx);
        let alt_ix = row.next()?;
        let alt = cx.pp.cond(alt_ix);
        let endif = cx.pp.cond(alt.next()?);
        if alt.kind() != CondKind::Else || endif.kind() != CondKind::Endif {
            return None;
        }
        let (af, else_off) = cx.sm.offset_of(alt.hash)?;
        let (ef, endif_off) = cx.sm.offset_of(endif.hash)?;
        if af != fid || ef != fid || else_off >= endif_off {
            return None;
        }
        let r = else_off..endif_off;
        if range.as_ref().is_some_and(|prev| *prev != r) {
            return None;
        }
        range = Some(r);
        match (row.outcome(), alt.outcome(), endif.outcome()) {
            (CondOutcome::Taken, CondOutcome::NotTaken, CondOutcome::Closes) => {
                let ArmTargetLookup::Target(t) = cx.arms.arm_target(cx.sm, cx.pp, row_ix, alt_ix)
                else {
                    return None;
                };
                if target.as_ref().is_some_and(|prev| *prev != t) {
                    return None;
                }
                target = Some(t);
            }
            (CondOutcome::Dead, CondOutcome::Dead, CondOutcome::Dead) => {}
            _ => return None,
        }
    }
    range.zip(target)
}

/// Identifies the byte range and canonical A6 receipt target of the untaken
/// freestanding `#else..#endif` arm inside the shipped Clang resource
/// `<stdint.h>` wrapper under observed-configuration assumption A6 (WP-5393):
/// only active when `cx.allow_hosted_stdint_a6` is enabled, `__STDC_HOSTED__`
/// is a closed `<built-in>` macro, `__has_include_next` is closed and
/// unmutated, the file matches `RESOURCE_STDINT_TEXT` verbatim, and across all
/// `pp.conds()` rows in that file the hosted dispatch `#if` was taken at least
/// once while its `#else` arm was never taken and maps to a stably identified
/// non-live `WaivedArmTarget`.
fn hosted_resource_stdint_else_ranges(
    inputs: &Inputs,
    table: &NameTable,
    cx: &Context<'_>,
    instances: &FxHashMap<FileId, Vec<Loc>>,
) -> FxHashMap<FileId, (std::ops::Range<u32>, WaivedArmTarget)> {
    let mut ranges = FxHashMap::default();
    if !cx.allow_hosted_stdint_a6 {
        return ranges;
    }
    let hosted_sym = cx.syms.intern("__STDC_HOSTED__");
    let has_inc_next_sym = cx.syms.intern("__has_include_next");
    let closed_unmutated = |sym: Symbol, require_builtin: bool| -> bool {
        if !inputs.stable(sym, table) || inputs.removals.contains_key(&sym) {
            return false;
        }
        if table.entries.get(&sym).is_some_and(|e| e.tested || e.defined_in_prefix) {
            return false;
        }
        match inputs.defs.get(&sym) {
            Some(defs) if require_builtin => {
                !defs.is_empty()
                    && defs.iter().all(|d| matches!(d.origin, Origin::Platform(Platform::Builtin)))
            }
            Some(defs) => defs.is_empty(),
            None => !require_builtin,
        }
    };
    if !closed_unmutated(hosted_sym, true) || !closed_unmutated(has_inc_next_sym, false) {
        return ranges;
    }

    for &fid in instances.keys() {
        if cx.sm.text(fid) == RESOURCE_STDINT_TEXT
            && let Some(entry) = resource_stdint_else_range(cx, fid)
        {
            ranges.insert(fid, entry);
        }
    }
    ranges
}

fn hosted_stdint_else_target<'a>(
    hosted_stdint_else: &'a FxHashMap<FileId, (std::ops::Range<u32>, WaivedArmTarget)>,
    sm: &SourceManager,
    def: &Definition,
) -> Option<&'a WaivedArmTarget> {
    let Origin::Platform(Platform::Header(hash)) = def.origin else {
        return None;
    };
    let (file, off) = sm.offset_of(hash)?;
    let (range, target) = hosted_stdint_else.get(&file)?;
    range.contains(&off).then_some(target)
}

impl<'a> Lists<'a> {
    fn new(inputs: &'a Inputs, table: &NameTable, cx: &Context<'a>) -> Self {
        let errors = inputs
            .errors
            .iter()
            .filter_map(|&loc| cx.position(loc, None).arms.last().copied())
            .collect();
        let instances = cx.instances();
        let hosted_stdint_else = hosted_resource_stdint_else_ranges(inputs, table, cx, &instances);
        Self {
            inputs,
            project: cx.graph.map(|_| project::Project::new(inputs, table, cx)),
            instances,
            errors,
            hosted_stdint_else,
            bindings: FxHashMap::default(),
            summaries: FxHashMap::default(),
        }
    }

    // Preserve a direct raw operand even when -D gives it a replacement.
    // Require a complete single invocation, a dominating callee and a
    // non-disappearing neighbour at every parameter occurrence. A nested
    // invocation might itself be rescanned by an enclosing macro.
    fn exclude_raw_argument(
        &mut self,
        site: &Site,
        at: &Position,
        cx: &Context<'_>,
        table: &NameTable,
        written: &mut Summary,
    ) {
        let [
            Atom::Ident(id, _),
            Atom::Punct(Punct::LParen),
            Atom::Ident(arg, _),
            Atom::Punct(Punct::RParen),
        ] = site.expression.as_slice()
        else {
            return;
        };
        let Some(defs) = self.inputs.defs.get(id) else { return };
        // A command-line argument cannot equal the stable callee.
        if !table.entries.get(arg).is_some_and(|e| e.cmdline)
            || !self.inputs.stable(*id, table)
            || !defs.iter().all(|d| {
                let [param] = d.params.as_slice() else { return false };
                d.func_like
                    && d.body.iter().enumerate().all(|(i, atom)| {
                        !matches!(atom, Atom::Ident(x, _) if x == param)
                            || consumed(cx.syms, &d.body, i, &d.params, None)
                    })
            })
        {
            return;
        }
        let bindings = self
            .bindings
            .entry(*id)
            .or_insert_with(|| self.inputs.bindings(cx, *id, defs, &self.instances, &self.errors));
        if bindings.iter().any(|b| b.user_depth(cx, at).is_some()) {
            written.edges.retain(|&(name, _)| name != *arg);
        }
    }

    // Some(n) means reuse is sound under the first n enclosing arms.
    // Projected, mutable and platform-dependent lists must be revisited.
    fn follow(
        &mut self,
        sym: Symbol,
        site: &Site,
        at: &Position,
        table: &mut NameTable,
        reach: &mut Reach,
        cx: &Context<'_>,
    ) -> Option<usize> {
        let defs = self.inputs.defs.get(&sym).map_or(&[][..], Vec::as_slice);
        let origins = self
            .bindings
            .entry(sym)
            .or_insert_with(|| self.inputs.bindings(cx, sym, defs, &self.instances, &self.errors));
        let stable = self.inputs.stable(sym, table);
        let depth = origins.iter().filter_map(|b| b.user_depth(cx, at)).min();
        let user = stable && depth.is_some();
        let platform_only = stable && !user && origins.iter().any(|b| b.at(cx, at));
        if !user && !platform_only {
            table.mark_tested_opt(sym, site.witness);
        }
        if defs.is_empty() {
            return Some(0);
        }
        // A bare function-like -D is tested, but there is no following
        // token that could supply an invocation, even after rescan.
        if matches!(site.expression.as_slice(), [Atom::Ident(id, _)] if *id == sym)
            && table.entries.get(&sym).is_some_and(|e| e.cmdline)
            && defs.iter().all(|d| d.func_like)
        {
            return None;
        }
        if self.project.as_ref().is_some_and(|p| p.include(cx, reach, sym)) {
            return depth.filter(|_| stable);
        }
        for (index, (def, origin)) in defs.iter().zip(origins.iter()).enumerate() {
            if !platform_only || origin.at(cx, at) {
                if let Some(target) =
                    hosted_stdint_else_target(&self.hosted_stdint_else, cx.sm, def)
                {
                    table
                        .hosted_stdint_a6_deps
                        .insert_lookup(ArmTargetLookup::Target(target.clone()));
                    continue;
                }
                let numeric =
                    def.params.first().copied().filter(|_| reach.numeric_first.contains(&sym));
                let summary = self
                    .summaries
                    .entry((sym, index, numeric))
                    .or_insert_with(|| Summary::read(cx, &def.body, &def.params, numeric));
                reach.include(cx, summary);
            }
        }
        None
    }
}

/// Local closure frontier for one replacement list. Neither stringified
/// parameters nor paste parameters are literal pieces. A stringified
/// argument is a string literal and adds no identifier to the frontier.
#[derive(Default)]
struct Summary {
    parts: Vec<Symbol>,
    edges: Vec<(Symbol, bool)>,
    exempt: Vec<Symbol>,
    flags: Flags,
    opaque: bool,
}

#[derive(Default)]
struct Reach {
    seen: FxHashSet<Symbol>,
    pieces: PieceSet,
    extra: Pieces,
    walked: Seen,
    basis: Option<memo::Basis>,
    expanded: FxHashSet<Symbol>,
    products_closed: bool,
    flags: Flags,
    opaque: bool,
    // A second call without the proof invalidates it permanently at
    // this site. Revisit the body so its paste operands become reachable.
    numeric_first: FxHashSet<Symbol>,
    pending: Vec<Symbol>,
    exempt: FxHashSet<Symbol>,
}

fn group(tokens: &[Atom]) -> Option<(usize, usize)> {
    if tokens.first() != Some(&Atom::Punct(Punct::LParen)) {
        return None;
    }
    let mut depth = 0;
    let mut arity = 1;
    for (i, tok) in tokens.iter().enumerate() {
        match tok {
            Atom::Punct(Punct::LParen) => depth += 1,
            Atom::Punct(Punct::RParen) => {
                depth -= 1;
                if depth == 0 {
                    return Some((i + 1, arity));
                }
            }
            Atom::Punct(Punct::Comma) if depth == 1 => arity += 1,
            _ => {}
        }
    }
    None
}

/// A literal first argument cannot disappear on rescan. Carry only
/// that proof through a direct forwarding call with the same argument.
fn numeric_actual(tail: &[Atom], numeric: Option<Symbol>) -> bool {
    match tail {
        [Atom::Punct(Punct::LParen), arg, Atom::Punct(Punct::Comma | Punct::RParen), ..] => {
            matches!(arg, Atom::Number(_)) || matches!(arg,Atom::Ident(id,_) if Some(*id)==numeric)
        }
        _ => false,
    }
}

/// A paste consumes the spelling itself. With an empty argument on
/// the other side, a placemarker can leave that very spelling to rescan.
fn consumed(
    syms: &Interner,
    tokens: &[Atom],
    i: usize,
    params: &[Symbol],
    numeric: Option<Symbol>,
) -> bool {
    let present = |other: &Atom| match other {
        Atom::Number(_) => true,
        Atom::Ident(id, _) => {
            (!params.contains(id) && syms.as_str(*id) != "__VA_OPT__") || Some(*id) == numeric
        }
        _ => false,
    };
    matches!(&tokens[..i],[..,other,Atom::Punct(Punct::HashHash)] if present(other))
        || matches!(&tokens[i+1..],[Atom::Punct(Punct::HashHash),other,..] if present(other))
}

impl Summary {
    /// Collect *all* pieces, even consumed operands and tokens in argument
    /// groups that do not themselves cause a replacement-list lookup.
    fn collect(&mut self, tokens: &[Atom], params: &[Symbol]) {
        let mut depth = 0usize;
        for (i, &atom) in tokens.iter().enumerate() {
            match atom {
                Atom::Ident(id, clean) if !params.contains(&id) => {
                    self.parts.push(id);
                    self.opaque |= !clean;
                }
                Atom::Number(id) => {
                    self.parts.push(id);
                }
                Atom::EscapedNumber => self.opaque = true,
                Atom::Punct(Punct::HashHash) => self.flags |= Flags::PASTE,
                Atom::Punct(Punct::LParen) => {
                    depth += 1;
                    if matches!(&tokens[..i], [.., Atom::Ident(id, _)] if params.contains(id))
                        || matches!(&tokens[..i], [.., Atom::Punct(Punct::HashHash), _])
                    {
                        self.flags |= Flags::DERIVED_CALLEE;
                    }
                }
                Atom::Punct(Punct::RParen) => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if depth != 0 {
            self.flags |= Flags::OPENS_PAREN;
        }
    }

    fn read(cx: &Context<'_>, tokens: &[Atom], params: &[Symbol], numeric: Option<Symbol>) -> Self {
        let mut summary = Self::default();
        let mut i = 0;
        summary.collect(tokens, params);
        let mut outer_call_end = 0;
        while i < tokens.len() {
            let t = tokens[i];
            i += 1;

            let Atom::Ident(id, _) = t else { continue };
            let word = cx.syms.as_str(id);
            if params.contains(&id) || consumed(cx.syms, tokens, i - 1, params, numeric) {
                continue;
            }
            let builtin = is_pp_cond_builtin_op(word);
            // Feature-test *arguments* stay exempt, but the result of
            // __has_builtin(...) can supply an unspelled digit to a paste.
            summary.opaque |= super::is_fixed_builtin_macro(word);
            if builtin || word == "defined" || is_pp_cond_keyword(word) {
                summary.exempt.push(id);
            } else {
                let proven = numeric_actual(&tokens[i..], numeric);
                summary.edges.push((id, proven));
            }
            // In a forwarded argument, prescan can expand even the operand
            // of a written defined, e.g. FWD(defined(CAT(a,b))).
            if word == "defined" && i <= outer_call_end {
                summary.opaque = true;
                continue;
            }
            if word == "defined"
                && let Some(Atom::Ident(arg, _)) = tokens.get(i)
            {
                summary.exempt.push(*arg);
                i += 1;
            } else if word == "defined"
                && let [
                    Atom::Punct(Punct::LParen),
                    Atom::Ident(arg, _),
                    Atom::Punct(Punct::RParen),
                    ..,
                ] = &tokens[i..]
            {
                // Only a single identifier has the operand exemption.
                // In a skipped or forwarded test, keep scanning a larger
                // group for ordinary identifiers and paste operands.
                summary.exempt.push(*arg);
                i += 3;
            } else if (builtin || cx.wrappers.contains_key(&id))
                && let Some((len, arity)) = group(&tokens[i..])
                && (builtin || (i > outer_call_end && cx.wrappers.get(&id) == Some(&arity)))
            {
                for tok in &tokens[i..i + len] {
                    if let Atom::Ident(arg, _) = tok {
                        summary.exempt.push(*arg);
                    }
                }
                i += len;
            } else if i > outer_call_end
                && let Some((len, _)) = group(&tokens[i..])
            {
                // A nested call in an ordinary argument list did not
                // qualify for the direct wrapper exemption.
                outer_call_end = i + len;
            }
        }
        summary
    }
}

impl Reach {
    fn add(&mut self, id: Symbol, proven: bool) {
        if self.seen.insert(id) {
            if proven {
                self.numeric_first.insert(id);
            }
            self.pending.push(id);
        } else if !proven && self.numeric_first.remove(&id) {
            self.pending.push(id);
        }
    }

    fn include(&mut self, cx: &Context<'_>, summary: &Summary) {
        self.products_closed = false;
        self.flags |= summary.flags;
        self.opaque |= summary.opaque;
        self.exempt.extend(&summary.exempt);
        if let Some(graph) = cx.graph {
            for &id in &summary.parts {
                let s = cx.syms.as_str(id);
                if let Some(p) = graph.piece_id(s) {
                    self.pieces.insert(p);
                } else {
                    self.extra.insert(s);
                }
            }
        }
        for &(id, proven) in &summary.edges {
            self.add(id, proven);
        }
    }

    /// Names with no record node can still be read in ordinary text or
    /// name a scratch definition. Only proper first pieces are relevant.
    fn running(
        &mut self,
        cx: &Context<'_>,
        names: &[(&str, Symbol)],
        defined: bool,
    ) -> Option<Pieces> {
        let mut pieces = Pieces::default();
        for s in self.extra.iter().chain(self.pieces.ids().map(|id| cx.graph().piece(id))) {
            pieces.insert(s);
        }
        for part in pieces.iter() {
            let start = names.partition_point(|&(word, _)| word <= part);
            for &(word, id) in &names[start..] {
                if !word.starts_with(part) {
                    break;
                }
                if pieces.can_form(word) {
                    if defined {
                        return None;
                    }
                    self.add(id, false);
                }
            }
        }
        Some(pieces)
    }

    fn check_reads(&self, cx: &Context<'_>, site: &Site) {
        if !cfg!(debug_assertions) || site.skipped {
            return;
        }
        let Some((_, cix)) = site.witness else {
            return;
        };
        let mut exempt = self.exempt.clone();
        let reads = cx.pp.reads(cix);
        let symbol = |sym| cx.syms.intern(cx.ast.symbols().as_str(sym));
        // The expansion trace is an independent oracle. Only a pasted
        // spelling or an exempt operand can introduce additional reads.
        // Carry these exemptions through
        // the recorded replacements, including argument rescans.
        for read in reads {
            if cx.sm.is_written_in_scratch_space(cx.sm.spelling_loc(read.at)) {
                exempt.insert(symbol(read.name));
            }
        }
        loop {
            let start = exempt.len();
            for read in reads {
                let Some(def) = read.def() else {
                    continue;
                };
                let def = cx.pp.def(def);
                if exempt.contains(&symbol(read.name)) {
                    for token in def.def.body() {
                        if let TokKind::Identifier(id) = token.kind {
                            exempt.insert(symbol(id));
                        }
                    }
                }
            }
            if exempt.len() == start {
                break;
            }
        }
        for read in reads {
            let id = symbol(read.name);
            debug_assert!(
                self.seen.contains(&id) || exempt.contains(&id),
                "missing conditional read {} at {:?}",
                cx.syms.as_str(id),
                site.at
            );
        }
    }
}

#[cfg(test)]
mod wp5393_tests {
    use super::{Definition, Origin, Platform, WaivedArmTarget, hosted_stdint_else_target};
    use crate::placement::config_scope::{FxHashMap, SourceManager};

    #[test]
    fn wp5393_hosted_stdint_else_range_bounds() {
        let sm = SourceManager::new();
        let resource_fid = sm.add_virtual("resource/stdint.h", "x".repeat(200)).unwrap();
        let other_fid = sm.add_virtual("system/stdint.h", "y".repeat(200)).unwrap();
        let target = WaivedArmTarget::ConditionalArm {
            file: "resource/stdint.h".to_owned(),
            chain_id: 3,
            arm_index: 1,
            byte_range: (50, 55),
            condition_text: "#else".to_owned(),
        };
        let mut ranges = FxHashMap::default();
        ranges.insert(resource_fid, (50u32..150u32, target));

        let check = |origin: Origin| {
            let def = Definition { func_like: false, origin, params: Vec::new(), body: Vec::new() };
            hosted_stdint_else_target(&ranges, &sm, &def).is_some()
        };

        assert!(!check(Origin::Platform(Platform::Builtin)));
        assert!(!check(Origin::Other));
        assert!(!check(Origin::User(sm.loc(resource_fid, 100))));
        assert!(!check(Origin::Platform(Platform::Header(sm.loc(other_fid, 100)))));
        assert!(!check(Origin::Platform(Platform::Header(sm.loc(resource_fid, 49)))));
        assert!(check(Origin::Platform(Platform::Header(sm.loc(resource_fid, 50)))));
        assert!(check(Origin::Platform(Platform::Header(sm.loc(resource_fid, 149)))));
        assert!(!check(Origin::Platform(Platform::Header(sm.loc(resource_fid, 150)))));
    }
}
