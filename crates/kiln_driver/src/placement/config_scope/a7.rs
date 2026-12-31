//! Per-site closure of user token pastes ([cpp.concat], WP-5310).
//! Shape and body reachability depend only on the command. The receipt
//! depends on the interval examined, and admission on the caller's policy.
use std::cell::RefCell;
use std::ops::Range;
use std::sync::{Mutex, OnceLock};

use super::super::paste::{
    A7PasteProductPolicy, AssumedPasteProducts, MacroNamePresence, MacroNamePresenceKind,
    MacroNameStatus, MacroNameStatusEvidence, PasteClosure, PasteProduct, PasteProductClass,
    PasteSite, PasteSiteKind, PasteUnclosed,
};
use super::paste_defs::{Atom, Definition, Inputs, arguments};
use super::{
    A2NeutralityMode, A6Deps, AssumedObservedArms, Ast, BTreeSet, CondKind, CondOutcome,
    ConfigScopeIndex, FxHashMap, FxHashSet, HazardCause, HazardOrigin, HazardSink, InstanceScan,
    Interner, LexOptions, Lexer, Loc, MacroA6Provenance, NameTable, PlacementAssumptions,
    PlacementHazardRule, PlacementIndex, PlacementOptions, PlacementReason, PpRecord,
    PpRecordScope, Punct, RawInstance, ScanEvent, SkippedChildEdge, SkippedHeaderCache,
    SkippedIncSiteResolution, SourceManager, Span, Step7Evidence, Symbol, TokKind,
    UnknownNeutralityReason, check_skipped_inclusions_for_neutrality, collect_entered_files,
    has_live_never_entered_header, is_fixed_builtin_macro, is_pp_cond_builtin_op, is_scope_keyword,
    is_type_head_keyword, lex_paste, macro_neutrality_record_complete, simple_hazard, site_of_span,
    unit_unread_reason,
};

#[derive(Default)]
struct Caches {
    tables: super::cuts::Tables,
    strict: OnceLock<ConfigScopeIndex>,
    paste: OnceLock<ConfigScopeIndex>,
    observed: OnceLock<ConfigScopeIndex>,
    observed_paste: OnceLock<ConfigScopeIndex>,
    cond_arms: OnceLock<super::CondArmMap>,
    skipped_pragmas: OnceLock<super::CachedSkippedPragmas>,
    stdint_closure: OnceLock<Mutex<super::StdintClosureCache>>,
}

pub(super) fn tables(index: &PlacementIndex) -> &super::cuts::Tables {
    &index.config_scope(Caches::default).tables
}

pub(super) fn scope<'a>(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &'a PlacementIndex,
    enabled: bool,
    observed: bool,
) -> &'a ConfigScopeIndex {
    let cache = index.config_scope(Caches::default);
    let slot = match (observed, enabled) {
        (false, false) => &cache.strict,
        (false, true) => &cache.paste,
        (true, false) => &cache.observed,
        (true, true) => &cache.observed_paste,
    };
    slot.get_or_init(|| ConfigScopeIndex::build(ast, sm, pp, index, enabled, observed))
}

/// Returns any already-cached observed (`A6`) `ConfigScopeIndex` slot for
/// `index`, or builds and caches the `observed` slot. Shared between A6
/// placement queries and A6 neutrality A2' open-name / wrapper checks so the
/// unit's `ConfigScopeIndex` is built at most once.
pub(super) fn any_observed_or_build<'a>(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &'a PlacementIndex,
) -> &'a ConfigScopeIndex {
    let cache = index.config_scope(Caches::default);
    cache.observed.get().or_else(|| cache.observed_paste.get()).unwrap_or_else(|| {
        cache.observed.get_or_init(|| ConfigScopeIndex::build(ast, sm, pp, index, false, true))
    })
}

/// Returns the cached `CondArmMap` for `index`, building it once on demand.
pub(super) fn cond_arms<'a>(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &'a PlacementIndex,
) -> &'a super::CondArmMap {
    let cache = index.config_scope(Caches::default);
    cache
        .cond_arms
        .get_or_init(|| super::CondArmMap::build(sm, pp, &super::cond_rows_by_instance(sm, pp)))
}

/// Returns the cached `SkippedPragmaState` for `index` when its `(opts,
/// sm.file_count(), record_shape)` key matches, building it once on demand.
pub(super) fn skipped_pragmas<'a>(
    sm: &SourceManager,
    syms: &Interner,
    pp: &PpRecord,
    opts: LexOptions,
    all_macro_names: &FxHashSet<&str>,
    index: &'a PlacementIndex,
) -> Option<&'a super::SkippedPragmaState> {
    let cache = index.config_scope(Caches::default);
    let key = super::CachedSkippedPragmas::key(sm, pp, opts);
    let entry = cache
        .skipped_pragmas
        .get_or_init(|| super::CachedSkippedPragmas::build(sm, syms, pp, opts, all_macro_names));
    entry.matches(key)
}

/// Returns the lazy per-unit transitive-closure cache used by numeric-fallback
/// `StdintClosure` proofs, building its entered-noop table once on demand.
pub(super) fn stdint_closure<'a>(
    sm: &SourceManager,
    pp: &PpRecord,
    nindex: &super::NeutralityIndex<'_>,
    index: &'a PlacementIndex,
) -> &'a Mutex<super::StdintClosureCache> {
    let cache = index.config_scope(Caches::default);
    cache.stdint_closure.get_or_init(|| Mutex::new(super::StdintClosureCache::new(sm, pp, nindex)))
}

fn query<'a>(ast: &'a Ast, sm: &SourceManager, pp: &PpRecord) -> Option<&'a Index> {
    let index = ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || {
        super::super::source_instances(sm, pp)
    })?;
    let cs = scope(ast, sm, pp, index, true, false);
    (!cs.has_bmi_image).then_some(&cs.a7)
}

type Names = BTreeSet<String>;

#[derive(Default)]
pub(super) struct Index {
    names: FxHashMap<String, MacroNamePresence>,
    taint: bool,
    paste_sites: super::pieces::TestSites,
    closures: FxHashMap<String, PasteClosure>,
    // Running-text sites of names with no `##` of their own whose
    // replacement forwards an argument to a paste (WP-5434).
    forwarders: FxHashMap<String, PasteClosure>,
    receipts: FxHashMap<Loc, Vec<Receipt>>,
}

// A cut is compared with the include hash for an imported receipt, but the
// diagnostic belongs to the original identifier, even several headers down.
struct Receipt {
    at: Loc,
    names: Names,
    source: Source,
}

enum Source {
    Mention(Span),
    Skipped(Span),
    Child(Loc),
}

struct Body {
    of: Symbol,
    live: bool,
    file: String,
    params: Vec<Symbol>,
    tokens: Vec<Atom>,
    ranges: Vec<(u32, u32)>,
}

#[derive(Default)]
pub(super) struct Proofs {
    pub(super) index: Index,
    pub(super) unread: bool,
    invalid: FxHashSet<(bool, Loc)>,
    // Actual pass-two uses, excluding static Rule P and locally undefined
    // names. The scratch source manager has its own location space.
    used: RefCell<FxHashSet<(bool, Loc)>>,
    skipped: Vec<(Loc, Loc, Span, Names)>,
    bodies: Vec<Body>,
    products: FxHashMap<Symbol, Names>,
    // Closed names whose products depend on the arguments of each call.
    forwarding: FxHashSet<Symbol>,
}

fn builtin(name: &str) -> bool {
    is_fixed_builtin_macro(name)
        || is_pp_cond_builtin_op(name)
        || matches!(name, "defined" | "__VA_ARGS__" | "__VA_OPT__")
}

fn forbidden(name: &str) -> bool {
    builtin(name) || is_scope_keyword(name) || is_type_head_keyword(name)
}

fn presence(
    sm: &SourceManager,
    kind: MacroNamePresenceKind,
    loc: Loc,
    live: bool,
) -> MacroNamePresence {
    let lc = loc.is_valid().then(|| sm.line_col(loc)).flatten();
    let file = lc.map_or_else(
        || {
            match kind {
                MacroNamePresenceKind::CommandLine => "<command line>",
                MacroNamePresenceKind::Builtin | MacroNamePresenceKind::Platform => "<built-in>",
                _ => "<unknown>",
            }
            .to_owned()
        },
        |l| sm.file_name(l.file).to_owned(),
    );
    MacroNamePresence { kind, file, line: lc.map_or(0, |l| l.line), loc, live }
}

const PASTE: Atom = Atom::Punct(Punct::HashHash);

fn operand(body: &[Atom], i: usize) -> bool {
    (i > 0 && body[i - 1] == PASTE) || body.get(i + 1) == Some(&PASTE)
}

fn regular(def: &Definition) -> bool {
    if !def.body.contains(&PASTE) {
        return true;
    }
    !def.irregular
        && def.body.iter().enumerate().all(|(i, &t)| {
            if t == PASTE {
                return i > 0 && i + 1 < def.body.len() && !operand(&def.body, i);
            }
            if !operand(&def.body, i) {
                return true;
            }
            matches!(t, Atom::Ident(_, true) | Atom::Number(_))
                && !(i > 0 && def.body[i - 1] == Atom::Punct(Punct::Hash))
        })
}

struct Context<'a> {
    table: &'a NameTable,
    inputs: &'a Inputs,
    syms: &'a Interner,
    opts: LexOptions,
}

impl Context<'_> {
    fn regular(&self, sym: Symbol) -> bool {
        let e = &self.table.entries[&sym];
        let Some(defs) = self.inputs.definitions.get(&sym) else { return false };
        e.user_def && e.has_paste && !e.platform_def && !e.defined_in_prefix
            && !self.table.pragma_pushed_or_popped.contains(&sym)
            && defs.iter().any(|d| d.body.contains(&PASTE))
            && defs.iter().all(|d| regular(d) && d.function == defs[0].function
                && d.params.len() == defs[0].params.len()
                && !d.body.iter().any(|t| matches!(t, Atom::Ident(s,_) if matches!(self.syms.as_str(*s), "__VA_ARGS__" | "__VA_OPT__"))))
    }

    fn leaf(&self, sym: Symbol) -> bool {
        let Some(e) = self.table.entries.get(&sym) else { return false };
        if !e.user_def
            || e.platform_def
            || e.is_open()
            || e.unstable_evidence
            || e.has_undef
            || e.defined_in_prefix
            || e.multiple_def_sites
            || e.any_func_like
            || e.breaks_b()
            || e.paren_unbalanced
            || e.bracket_unbalanced
            || self.table.all_unstable
            || self.table.pragma_pushed_or_popped.contains(&sym)
        {
            return false;
        }
        let Some([def]) = self.inputs.definitions.get(&sym).map(Vec::as_slice) else {
            return false;
        };
        let mut brackets = Vec::new();
        let mut parens = 0usize;
        for &t in &def.body {
            match t {
                Atom::Punct(Punct::Hash | Punct::HashHash | Punct::LBrace | Punct::RBrace) => {
                    return false;
                }
                Atom::Punct(Punct::Comma) if parens == 0 => return false,
                Atom::Punct(Punct::LParen) => {
                    parens += 1;
                    brackets.push(Punct::RParen);
                }
                Atom::Punct(Punct::LSquare) => brackets.push(Punct::RSquare),
                Atom::Punct(p @ (Punct::RParen | Punct::RSquare)) => {
                    if brackets.pop() != Some(p) {
                        return false;
                    }
                    if p == Punct::RParen {
                        parens -= 1;
                    }
                }
                Atom::Ident(s, _)
                    if forbidden(self.syms.as_str(s)) || self.table.entries.contains_key(&s) =>
                {
                    return false;
                }
                _ => {}
            }
        }
        brackets.is_empty()
    }

    fn classify(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        sym: Symbol,
    ) -> Result<PasteProductClass, PasteUnclosed> {
        let spelling = self.syms.as_str(sym);
        if forbidden(spelling) {
            return Err(PasteUnclosed::ProductScopeToken);
        }
        if let Some(p) = names.get(spelling) {
            return if self.leaf(sym) {
                Ok(PasteProductClass::Leaf)
            } else {
                Err(PasteUnclosed::ProductHasEntry(p.clone()))
            };
        }
        if spelling.starts_with("__")
            || spelling
                .strip_prefix('_')
                .and_then(|s| s.as_bytes().first())
                .is_some_and(u8::is_ascii_uppercase)
        {
            return Err(PasteUnclosed::ProductReserved);
        }
        // The per-site reach of WP-5333 replaces a unit-wide derived-test taint.
        if self.table.defined_in_macro != super::DefinedInMacro::Absent
            || self.table.possibly_derived(spelling)
        {
            return Err(PasteUnclosed::DerivedTestTaint);
        }
        Ok(PasteProductClass::Plain)
    }

    fn site(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        sym: Symbol,
        after: &[Atom],
        outer: &[Symbol],
    ) -> Result<Vec<PasteProduct>, PasteUnclosed> {
        if !self.regular(sym) {
            return Err(PasteUnclosed::IrregularDefinition);
        }
        let args = self.call_args(sym, after)?;
        self.chains(names, sym, &args, outer, &mut Names::new())
    }

    /// The written arguments of a complete call of `sym` in `after`.
    fn call_args(&self, sym: Symbol, after: &[Atom]) -> Result<Vec<Vec<Arg>>, PasteUnclosed> {
        let defs = self.inputs.definitions.get(&sym).ok_or(PasteUnclosed::IrregularDefinition)?;
        let args = if defs[0].function {
            arguments(after, defs[0].params.len()).ok_or(PasteUnclosed::IrregularSite)?
        } else if after.first() == Some(&Atom::Punct(Punct::LParen)) {
            return Err(PasteUnclosed::IrregularSite);
        } else {
            Vec::new()
        };
        Ok(args
            .iter()
            .map(|a| a.iter().map(|&atom| Arg { atom, replaced: false }).collect())
            .collect())
    }

    /// The products of every `##` chain of `sym`'s definitions for these
    /// arguments. A pasted operand that macro replacement produced from a
    /// forwarded argument goes into `forwarded` (WP-5434).
    fn chains(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        sym: Symbol,
        args: &[Vec<Arg>],
        outer: &[Symbol],
        forwarded: &mut Names,
    ) -> Result<Vec<PasteProduct>, PasteUnclosed> {
        let defs = &self.inputs.definitions[&sym];
        let mut products = Vec::new();
        for d in defs {
            let mut i = 0;
            while i < d.body.len() {
                if d.body.get(i + 1) != Some(&PASTE) {
                    i += 1;
                    continue;
                }
                let mut pieces = Vec::new();
                loop {
                    let atom = match d.body[i] {
                        Atom::Ident(s, _) if d.params.contains(&s) => {
                            let pos = d.params.iter().position(|&p| p == s).expect("parameter");
                            let [arg] = args[pos][..] else {
                                return Err(PasteUnclosed::ArgumentNotOneToken);
                            };
                            if let Atom::Ident(a, _) = arg.atom {
                                if outer.contains(&a) {
                                    return Err(PasteUnclosed::ArgumentForwarded);
                                }
                                let n = self.syms.as_str(a);
                                if builtin(n) || names.contains_key(n) {
                                    return Err(PasteUnclosed::ArgumentIsMacro);
                                }
                                if arg.replaced {
                                    self.forwarded_ident(names, a)?;
                                    forwarded.insert(n.to_owned());
                                }
                            }
                            arg.atom
                        }
                        other => other,
                    };
                    let (Atom::Ident(s, true) | Atom::Number(s)) = atom else {
                        return Err(PasteUnclosed::ArgumentNotOneToken);
                    };
                    pieces.push(self.syms.as_str(s));
                    i += 1;
                    if d.body.get(i) != Some(&PASTE) {
                        break;
                    }
                    i += 1;
                }
                if pieces.len() > 32 {
                    return Err(PasteUnclosed::IrregularDefinition);
                }
                let mut text = String::new();
                for start in 0..pieces.len() - 1 {
                    text.clear();
                    text.push_str(pieces[start]);
                    for end in start + 2..=pieces.len() {
                        text.push_str(pieces[end - 1]);
                        let final_token = start == 0 && end == pieces.len();
                        let class = match lex_paste(self.syms, self.opts, &text) {
                            Some(TokKind::Identifier(s)) if final_token => {
                                self.classify(names, s)?
                            }
                            Some(TokKind::Identifier(_)) => continue,
                            Some(TokKind::PpNumber) => PasteProductClass::Number,
                            _ => return Err(PasteUnclosed::ProductNotOneToken),
                        };
                        if final_token {
                            products.push(PasteProduct { spelling: text.clone(), class });
                        }
                    }
                }
            }
        }
        Ok(products)
    }

    /// An identifier that reaches a `##` operand after macro replacement of a
    /// forwarded argument must itself be plain: another configuration's
    /// definition of it would change the product.
    fn forwarded_ident(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        sym: Symbol,
    ) -> Result<(), PasteUnclosed> {
        match self.classify(names, sym)? {
            PasteProductClass::Plain => Ok(()),
            _ => Err(PasteUnclosed::ArgumentIsMacro),
        }
    }

    /// A user macro whose read definitions agree on form and arity, none
    /// variadic or in the prefix, and that has no macro-stack operation.
    fn forwarder(&self, sym: Symbol) -> bool {
        let Some(e) = self.table.entries.get(&sym) else { return false };
        let Some(defs) = self.inputs.definitions.get(&sym) else { return false };
        let entry = if e.has_paste {
            self.regular(sym)
        } else {
            e.user_def
                && !e.platform_def
                && !e.defined_in_prefix
                && !self.table.pragma_pushed_or_popped.contains(&sym)
        };
        entry
            && defs.iter().all(|d| {
                !d.irregular
                    && d.function == defs[0].function
                    && d.params.len() == defs[0].params.len()
                    && !d.body.iter().any(|t| matches!(t, Atom::Ident(s, _) if matches!(self.syms.as_str(*s), "__VA_ARGS__" | "__VA_OPT__")))
            })
    }

    /// Evaluate the call of `sym` at a site whose replacement reaches a
    /// paste through a forwarded parameter (WP-5434). Every paste chain of
    /// `sym` and of each `paste*` macro its replacement lists call, at any
    /// depth, is evaluated with the arguments substituted from this call.
    /// An argument substituted outside a `#` or `##` operand is macro
    /// replaced first ([cpp.subst]), so it must have no macro evidence, and
    /// an identifier of it that reaches a `##` operand joins `forwarded`.
    fn expand(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        sym: Symbol,
        args: &[Vec<Arg>],
        walk: &mut Walk,
        products: &mut Vec<PasteProduct>,
        forwarded: &mut Names,
    ) -> Result<(), PasteUnclosed> {
        walk.calls += 1;
        if walk.calls > MAX_FORWARD_CALLS || walk.depth >= MAX_FORWARD_DEPTH || !self.forwarder(sym)
        {
            return Err(PasteUnclosed::IrregularDefinition);
        }
        if self.table.entries[&sym].has_paste {
            products.extend(self.chains(names, sym, args, &[], forwarded)?);
        }
        walk.depth += 1;
        for d in &self.inputs.definitions[&sym] {
            for (i, &atom) in d.body.iter().enumerate() {
                let Atom::Ident(callee, _) = atom else { continue };
                if d.params.contains(&callee)
                    || operand(&d.body, i)
                    || !self.table.entries.get(&callee).is_some_and(|e| e.paste_star)
                {
                    continue;
                }
                if !self.forwarder(callee) {
                    return Err(PasteUnclosed::IrregularDefinition);
                }
                let raw = self.call_args(callee, &d.body[i + 1..])?;
                let mut call = Vec::with_capacity(raw.len());
                for written in raw {
                    let mut arg = Vec::with_capacity(written.len());
                    for t in written {
                        match t.atom {
                            Atom::Punct(Punct::Hash | Punct::HashHash) => {
                                return Err(PasteUnclosed::ArgumentForwarded);
                            }
                            Atom::Ident(p, _) if d.params.contains(&p) => {
                                let pos = d.params.iter().position(|&q| q == p).expect("parameter");
                                for x in &args[pos] {
                                    if let Atom::Ident(a, _) = x.atom {
                                        let n = self.syms.as_str(a);
                                        if builtin(n) || names.contains_key(n) {
                                            return Err(PasteUnclosed::ArgumentIsMacro);
                                        }
                                    }
                                    arg.push(Arg { atom: x.atom, replaced: true });
                                }
                            }
                            _ => arg.push(t),
                        }
                    }
                    call.push(arg);
                }
                self.expand(names, callee, &call, walk, products, forwarded)?;
            }
        }
        walk.depth -= 1;
        Ok(())
    }

    /// The products and forwarded identifiers of a forwarding call at a
    /// running-text site.
    fn forwarded_site(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        sym: Symbol,
        after: &[Atom],
    ) -> Result<(Vec<PasteProduct>, Names), PasteUnclosed> {
        if !self.forwarder(sym) {
            return Err(PasteUnclosed::IrregularDefinition);
        }
        let args = self.call_args(sym, after)?;
        let (mut products, mut forwarded) = (Vec::new(), Names::new());
        self.expand(names, sym, &args, &mut Walk::default(), &mut products, &mut forwarded)?;
        Ok((products, forwarded))
    }
}

/// One argument token at an evaluated call, and whether macro replacement
/// of a forwarded argument produced it.
#[derive(Clone, Copy)]
struct Arg {
    atom: Atom,
    replaced: bool,
}

const MAX_FORWARD_DEPTH: usize = 32;
const MAX_FORWARD_CALLS: usize = 4096;

#[derive(Default)]
struct Walk {
    depth: usize,
    calls: usize,
}

fn add_plain(names: &mut Names, products: &[PasteProduct]) {
    names.extend(
        products.iter().filter(|p| p.class == PasteProductClass::Plain).map(|p| p.spelling.clone()),
    );
}

fn group_len(tokens: &[Atom]) -> usize {
    let mut depth = 0;
    for (i, t) in tokens.iter().enumerate() {
        match t {
            Atom::Punct(Punct::LParen) => depth += 1,
            Atom::Punct(Punct::RParen) if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ if depth == 0 => break,
            _ => {}
        }
    }
    0
}

impl Proofs {
    pub(super) fn use_site(&self, scratch: bool, loc: Loc) -> bool {
        if self.invalid.contains(&(scratch, loc)) {
            return false;
        }
        self.used.borrow_mut().insert((scratch, loc));
        true
    }

    pub(super) fn finish(mut self, instances: &FxHashMap<Loc, InstanceScan>) -> Index {
        let used = self.used.into_inner();
        for events in self.index.receipts.values_mut() {
            events.retain(|event| used.contains(&(false, event.at)));
        }
        self.index.receipts.retain(|_, events| !events.is_empty());
        for (base, hash, span, names) in self.skipped {
            if used.contains(&(true, span.lo)) {
                self.index.receipts.entry(base).or_default().push(Receipt {
                    at: hash,
                    source: Source::Skipped(span),
                    names,
                });
            }
        }
        self.index.propagate(instances);
        self.index
    }

    pub(super) fn note_body(
        &mut self,
        sm: &SourceManager,
        of: Symbol,
        params: &[Symbol],
        tokens: &[Atom],
        spans: &[Span],
        prov: &MacroA6Provenance<'_>,
    ) {
        if !tokens.iter().any(|t| matches!(t,Atom::Ident(s,_) if !params.contains(s))) {
            return;
        }
        let Some((file, _)) = sm.offset_of(spans[0].lo) else { return };
        let ranges = spans
            .iter()
            .map(|s| {
                (sm.offset_of(s.lo).map_or(0, |(_, x)| x), sm.offset_of(s.hi).map_or(0, |(_, x)| x))
            })
            .collect();
        let live = matches!(
            prov,
            MacroA6Provenance::Live { .. } | MacroA6Provenance::Unmapped { is_live: true }
        );
        self.bodies.push(Body {
            of,
            file: sm.file_name(file).to_owned(),
            params: params.to_vec(),
            tokens: tokens.to_vec(),
            ranges,
            live,
        });
    }

    fn inventory(&mut self, table: &NameTable, syms: &Interner, sm: &SourceManager, pp: &PpRecord) {
        use MacroNamePresenceKind as K;
        self.index.taint = table.defined_in_macro != super::DefinedInMacro::Absent;
        self.index.paste_sites.clone_from(&table.paste_sites);
        for (&s, e) in &table.entries {
            let (kind, loc, live) = if table.pragma_pushed_or_popped.contains(&s) {
                (K::PushPop, Loc::INVALID, true)
            } else if e.cmdline {
                (K::CommandLine, Loc::INVALID, true)
            } else if e.user_def {
                let loc = e
                    .single_def_site
                    .and_then(|(f, off)| sm.unique_file_loc(f, off))
                    .unwrap_or(Loc::INVALID);
                (K::Defined, loc, e.live_user_def)
            } else if e.platform_def {
                (K::Platform, Loc::INVALID, true)
            } else if e.has_undef {
                (K::Undefined, Loc::INVALID, e.live_unstable_evidence)
            } else {
                let arm = e.tested_witness.map(|(_, c)| pp.cond(c));
                (
                    K::Tested,
                    arm.map_or(Loc::INVALID, |r| r.hash),
                    arm.is_some_and(|r| {
                        matches!(r.outcome(), CondOutcome::Taken | CondOutcome::NotTaken)
                    }),
                )
            };
            self.index.names.insert(syms.as_str(s).to_owned(), presence(sm, kind, loc, live));
        }
        for s in &table.pragma_pushed_or_popped {
            self.index
                .names
                .entry(syms.as_str(*s).to_owned())
                .or_insert_with(|| presence(sm, K::PushPop, Loc::INVALID, true));
        }
    }

    // Full records supply exact locations even when several live instances
    // share a physical definition. Keep read-text test/pragma precedence.
    pub(super) fn locations(&mut self, ast: &Ast, sm: &SourceManager, pp: &PpRecord) {
        use MacroNamePresenceKind as K;
        let mut locate = |name: &str, loc: Loc, kind: K, live: bool| {
            if let Some(p) = self.index.names.get_mut(name)
                && p.kind == kind
                && !p.loc.is_valid()
                && p.live == live
            {
                *p = presence(sm, kind, loc, live);
            }
        };
        for d in pp.defs() {
            let name = ast.symbols().as_str(d.def.name());
            for k in [K::Defined, K::Platform, K::CommandLine] {
                locate(name, d.hash, k, true);
            }
        }
        for u in pp.undefs() {
            locate(ast.symbols().as_str(u.name), u.hash, K::Undefined, true);
        }
        for e in pp.stack_events() {
            locate(ast.symbols().as_str(e.name), e.at, K::PushPop, true);
        }
        for d in pp.skipped_macros() {
            if let Some(name) = d.name() {
                locate(name, d.hash, if d.is_define() { K::Defined } else { K::Undefined }, false);
            }
        }
    }

    pub(super) fn close_bodies(
        &mut self,
        table: &mut NameTable,
        inputs: &Inputs,
        syms: &Interner,
        opts: LexOptions,
        sm: &SourceManager,
        pp: &PpRecord,
    ) {
        self.inventory(table, syms, sm, pp);
        let ctx = Context { table, inputs, syms, opts };
        let mut failed = FxHashSet::default();
        let mut parents: FxHashMap<Symbol, Vec<Symbol>> = FxHashMap::default();
        let mut user = Vec::new();
        for (&s, e) in &table.entries {
            if !e.paste_star {
                continue;
            }
            if e.has_paste && e.user_def {
                let regular = ctx.regular(s);
                self.index.closures.insert(
                    syms.as_str(s).to_owned(),
                    PasteClosure { regular, sites: Vec::new(), products: regular.then(Names::new) },
                );
                user.push(s);
                if !regular {
                    failed.insert(s);
                }
            }
            if e.platform_def {
                failed.insert(s);
            }
            for &r in &e.body_refs {
                if table.entries.get(&r).is_some_and(|re| re.paste_star) {
                    parents.entry(r).or_default().push(s);
                }
            }
        }
        let bodies = std::mem::take(&mut self.bodies);
        self.paste_body_sites(&ctx, &bodies, &mut failed);
        // Propagate failures and exact unions over reverse edges. Cycles
        // terminate because only a new name or failure schedules a revisit.
        let mut pending: Vec<_> =
            table.entries.iter().filter_map(|(&s, e)| e.paste_star.then_some(s)).collect();
        while let Some(s) = pending.pop() {
            let Some(next) = parents.get(&s) else { continue };
            for &parent in next {
                if failed.contains(&s) {
                    if failed.insert(parent) {
                        pending.push(parent);
                    }
                    continue;
                }
                if self.forwarding.contains(&s) && self.forwarding.insert(parent) {
                    pending.push(parent);
                }
                if let Some(from) = self.products.get(&s).cloned() {
                    let to = self.products.entry(parent).or_default();
                    let old = to.len();
                    to.extend(from);
                    if to.len() != old {
                        pending.push(parent);
                    }
                }
            }
        }
        if self.unread {
            return;
        }
        let forwarders: FxHashMap<Symbol, bool> =
            self.forwarding.iter().map(|&s| (s, ctx.forwarder(s))).collect();
        let mut seen = FxHashSet::default();
        while let Some(s) = user.pop() {
            if !seen.insert(s) {
                continue;
            }
            let e = table.entries.get_mut(&s).expect("body graph node");
            if failed.contains(&s) {
                // A closed callee must never make a forwarding or bare
                // reference appear cold in the caller.
                e.unclosable_paste = true;
                e.unstable_evidence = true;
            } else {
                e.a7_closed = true;
                if let Some(&regular) = forwarders.get(&s)
                    && !e.has_paste
                {
                    self.index.forwarders.insert(
                        syms.as_str(s).to_owned(),
                        PasteClosure {
                            regular,
                            sites: Vec::new(),
                            products: regular.then(Names::new),
                        },
                    );
                }
            }
            if let Some(next) = parents.get(&s) {
                user.extend(next);
            }
        }
        let ctx = Context { table, inputs, syms, opts };
        self.forwarder_body_sites(&ctx, &bodies);
    }

    /// Paste sites in replacement lists. A site whose argument forwards an
    /// enclosing parameter makes that name a forwarder (WP-5434).
    fn paste_body_sites(
        &mut self,
        ctx: &Context<'_>,
        bodies: &[Body],
        failed: &mut FxHashSet<Symbol>,
    ) {
        let syms = ctx.syms;
        for body in bodies {
            for (i, &atom) in body.tokens.iter().enumerate() {
                let Atom::Ident(s, _) = atom else { continue };
                if body.params.contains(&s)
                    || operand(&body.tokens, i)
                    || !self.index.closures.contains_key(syms.as_str(s))
                {
                    continue;
                }
                let after = &body.tokens[i + 1..];
                let outcome = ctx.site(&self.index.names, s, after, &body.params);
                match &outcome {
                    Ok(p) => add_plain(self.products.entry(body.of).or_default(), p),
                    // Evaluated at each call with its arguments (WP-5434).
                    Err(PasteUnclosed::ArgumentForwarded) => {
                        self.forwarding.insert(body.of);
                    }
                    Err(_) => {
                        failed.insert(body.of);
                    }
                }
                self.index.site(
                    syms.as_str(s),
                    PasteSite {
                        file: body.file.clone(),
                        byte_range: (body.ranges[i].0, body.ranges[i + group_len(after)].1),
                        kind: PasteSiteKind::Body { of: syms.as_str(body.of).to_owned() },
                        live: body.live,
                        outcome,
                    },
                    &Names::new(),
                );
            }
        }
    }

    /// A forwarder called in a replacement list: its products are known
    /// there only when no argument names an enclosing parameter (WP-5434).
    fn forwarder_body_sites(&mut self, ctx: &Context<'_>, bodies: &[Body]) {
        let syms = ctx.syms;
        for body in bodies {
            for (i, &atom) in body.tokens.iter().enumerate() {
                let Atom::Ident(s, _) = atom else { continue };
                if body.params.contains(&s)
                    || operand(&body.tokens, i)
                    || !self.index.forwarders.contains_key(syms.as_str(s))
                {
                    continue;
                }
                let after = &body.tokens[i + 1..];
                let len = group_len(after);
                let mut forwarded = Names::new();
                let outcome = if after[..len]
                    .iter()
                    .any(|t| matches!(t, Atom::Ident(p, _) if body.params.contains(p)))
                {
                    Err(PasteUnclosed::ArgumentForwarded)
                } else {
                    ctx.forwarded_site(&self.index.names, s, after).map(|(p, f)| {
                        forwarded = f;
                        p
                    })
                };
                self.index.site(
                    syms.as_str(s),
                    PasteSite {
                        file: body.file.clone(),
                        byte_range: (body.ranges[i].0, body.ranges[i + len].1),
                        kind: PasteSiteKind::Body { of: syms.as_str(body.of).to_owned() },
                        live: body.live,
                        outcome,
                    },
                    &forwarded,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn scan(
        &mut self,
        table: &NameTable,
        syms: &Interner,
        opts: LexOptions,
        sm: &SourceManager,
        pp: &PpRecord,
        raw: &[RawInstance],
        skipped: &SkippedHeaderCache,
    ) {
        let ctx = Context { table, inputs: &table.paste_defs, syms, opts };
        let mut summaries = FxHashMap::default();
        for (key, file) in &skipped.files {
            let sites = self.file(&ctx, &skipped.scratch_sm, None, &file.events);
            if !sites.is_empty() {
                summaries.insert(key, sites);
            }
        }
        for r in raw {
            let receipts = self.file(&ctx, sm, Some(pp), &r.events);
            for ev in &r.events {
                let ScanEvent::Include { hash, .. } = ev else { continue };
                let Some(SkippedIncSiteResolution::UserHeader { root }) = skipped.sites.get(hash)
                else {
                    continue;
                };
                let mut pending = vec![root];
                let mut seen = FxHashSet::default();
                while let Some(key) = pending.pop() {
                    if !seen.insert(key) {
                        continue;
                    }
                    if let Some(sites) = summaries.get(key) {
                        for (at, names) in sites {
                            self.skipped.push((r.base, *hash, *at, names.clone()));
                        }
                    }
                    if let Some(file) = skipped.files.get(key) {
                        for edge in &file.child_edges {
                            if let SkippedChildEdge::UserHeader(child) = edge {
                                pending.push(child);
                            }
                        }
                    }
                }
            }
            if !receipts.is_empty() {
                self.index.receipts.insert(
                    r.base,
                    receipts
                        .into_iter()
                        .map(|(span, names)| Receipt {
                            at: span.lo,
                            names,
                            source: Source::Mention(span),
                        })
                        .collect(),
                );
            }
        }
        for cl in self.index.closures.values_mut().chain(self.index.forwarders.values_mut()) {
            cl.sites.sort_by(|a, b| (&a.file, a.byte_range).cmp(&(&b.file, b.byte_range)));
            if self.unread {
                cl.products = None;
            }
        }
    }

    fn file(
        &mut self,
        ctx: &Context<'_>,
        sm: &SourceManager,
        pp: Option<&PpRecord>,
        events: &[ScanEvent],
    ) -> Vec<(Span, Names)> {
        let mut receipts = Vec::new();
        let mut stack = Vec::new();
        let mut live = pp.is_some();
        let atoms = OnceLock::new();
        for (i, ev) in events.iter().enumerate() {
            if let ScanEvent::Cond { cond_ix, .. } = ev
                && let Some(pp) = pp
            {
                let row = pp.cond(*cond_ix);
                match row.kind() {
                    CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                        stack.push(live);
                        live &= row.outcome() == CondOutcome::Taken;
                    }
                    CondKind::Endif => live = stack.pop().unwrap_or(false),
                    _ => {
                        live = stack.last().copied().unwrap_or(false)
                            && row.outcome() == CondOutcome::Taken;
                    }
                }
            }
            match ev {
                ScanEvent::Cond { hash, .. }
                | ScanEvent::Include { hash, is_header_name: false, .. }
                | ScanEvent::NonInertDir { hash } => self.directive(ctx, sm, *hash, live),
                _ => {}
            }
            let &ScanEvent::Ident { span, sym } = ev else { continue };
            let Some(e) = ctx.table.entries.get(&sym) else { continue };
            if !(e.a7_closed || e.user_def && e.has_paste) {
                continue;
            }
            let mut names = self.products.get(&sym).cloned().unwrap_or_default();
            let forwarding = e.a7_closed && self.forwarding.contains(&sym);
            if e.has_paste || forwarding {
                let tokens = atoms.get_or_init(|| event_atoms(sm, ctx.syms, events));
                let after = &tokens[i + 1..];
                let mut forwarded = Names::new();
                let outcome = if forwarding {
                    ctx.forwarded_site(&self.index.names, sym, after).map(|(p, f)| {
                        forwarded = f;
                        p
                    })
                } else {
                    ctx.site(&self.index.names, sym, after, &[])
                };
                if let Ok(p) = &outcome {
                    add_plain(&mut names, p);
                    names.extend(forwarded.iter().cloned());
                } else {
                    self.invalid.insert((pp.is_none(), span.lo));
                }
                let hi = match &events[i + group_len(after)] {
                    ScanEvent::Punct { hi, .. } => *hi,
                    _ => span.hi,
                };
                self.index.located_site(
                    sm,
                    ctx.syms.as_str(sym),
                    span.lo,
                    hi,
                    PasteSiteKind::Text,
                    live,
                    outcome,
                    &forwarded,
                );
                if self.invalid.contains(&(pp.is_none(), span.lo)) {
                    continue;
                }
            }
            if e.a7_closed {
                receipts.push((span, names));
            }
        }
        receipts
    }

    fn directive(&mut self, ctx: &Context<'_>, sm: &SourceManager, hash: Loc, live: bool) {
        let (Some((file, off)), Some((base, _))) = (sm.offset_of(hash), sm.entry_bounds(hash))
        else {
            return;
        };
        let Some(len) = sm.file_len(file) else { return };
        let mut lex = Lexer::new_in_range(sm, ctx.syms, file, off..len, base, ctx.opts);
        lex.set_in_directive(true);
        lex.next();
        let directive = lex.next();
        let TokKind::Identifier(kw) = directive.kind else { return };
        // Explicit tests of the macro name itself do not rescan that
        // operand. The same is true of the name in a definition.
        if matches!(
            ctx.syms.as_str(kw),
            "ifdef" | "ifndef" | "elifdef" | "elifndef" | "undef" | "define"
        ) {
            return;
        }
        let mut defined_operand = false;
        loop {
            let t = lex.next();
            if defined_operand {
                if t.kind == TokKind::Punct(Punct::LParen) {
                    continue;
                }
                defined_operand = false;
                if matches!(t.kind, TokKind::Identifier(_)) {
                    continue;
                }
            }
            match t.kind {
                TokKind::Eod | TokKind::Eof => break,
                TokKind::Identifier(s)
                    if ctx.syms.as_str(s) == "defined"
                        && matches!(ctx.syms.as_str(kw), "if" | "elif") =>
                {
                    defined_operand = true;
                }
                TokKind::Identifier(s)
                    if self.index.closures.contains_key(ctx.syms.as_str(s))
                        || self.index.forwarders.contains_key(ctx.syms.as_str(s)) =>
                {
                    self.index.located_site(
                        sm,
                        ctx.syms.as_str(s),
                        t.span.lo,
                        t.span.hi,
                        PasteSiteKind::Directive,
                        live,
                        Err(PasteUnclosed::IrregularSite),
                        &Names::new(),
                    );
                }
                _ => {}
            }
        }
    }
}

fn event_atoms(sm: &SourceManager, syms: &Interner, events: &[ScanEvent]) -> Vec<Atom> {
    events
        .iter()
        .map(|e| match *e {
            ScanEvent::Ident { span, sym } => {
                Atom::Ident(sym, sm.span_text(span).is_some_and(|s| !s.contains('\\')))
            }
            ScanEvent::PpNumber(span) => sm
                .span_text(span)
                .filter(|s| !s.contains('\\'))
                .map_or(Atom::Other, |s| Atom::Number(syms.intern(s))),
            ScanEvent::Punct { punct, .. } => Atom::Punct(punct),
            _ => Atom::Other,
        })
        .collect()
}

impl Index {
    fn site(&mut self, name: &str, site: PasteSite, forwarded: &Names) {
        let Some(summary) = self.closures.get_mut(name).or_else(|| self.forwarders.get_mut(name))
        else {
            return;
        };
        match &site.outcome {
            Ok(p) => {
                if let Some(names) = summary.products.as_mut() {
                    add_plain(names, p);
                    names.extend(forwarded.iter().cloned());
                }
            }
            Err(_) => summary.products = None,
        }
        summary.sites.push(site);
    }

    #[allow(clippy::too_many_arguments)]
    fn located_site(
        &mut self,
        sm: &SourceManager,
        name: &str,
        lo: Loc,
        hi: Loc,
        kind: PasteSiteKind,
        live: bool,
        outcome: Result<Vec<PasteProduct>, PasteUnclosed>,
        forwarded: &Names,
    ) {
        let Some((file, start)) = sm.offset_of(lo) else { return };
        let end = sm.offset_of(hi).map_or(start, |(_, x)| x);
        self.site(
            name,
            PasteSite {
                file: sm.file_name(file).to_owned(),
                byte_range: (start, end),
                kind,
                live,
                outcome,
            },
            forwarded,
        );
    }

    fn propagate(&mut self, instances: &FxHashMap<Loc, InstanceScan>) {
        if self.receipts.is_empty() {
            return;
        }
        let mut bases: Vec<_> = instances.keys().copied().collect();
        bases.sort_unstable_by(|a, b| b.cmp(a));
        for base in bases {
            for child in &instances[&base].entered_children {
                if let Some(events) = self.receipts.get(&child.child_base) {
                    let names =
                        events.iter().flat_map(|event| event.names.iter().cloned()).collect();
                    self.receipts.entry(base).or_default().push(Receipt {
                        at: child.hash,
                        source: Source::Child(child.child_base),
                        names,
                    });
                }
            }
            if let Some(events) = self.receipts.get_mut(&base) {
                events.sort_by_key(|event| event.at);
            }
        }
    }

    pub(super) fn add_observed(&mut self, other: Self) {
        for (base, events) in other.receipts {
            let sites = self.receipts.entry(base).or_default();
            sites.extend(events);
            sites.sort_by_key(|e| e.at);
        }
    }

    // Only expand a denied summary in CollectAll mode. Each child keeps
    // its own names, so a partial allowlist reports just the denied mentions.
    fn report_denied(
        &self,
        event: &Receipt,
        policy: &A7PasteProductPolicy,
        sink: &mut HazardSink<'_>,
        skipped: Option<&SourceManager>,
    ) {
        let (site, origin) = match event.source {
            Source::Mention(span) => {
                (site_of_span(sink.sm, span.lo, span.hi), HazardOrigin::at(event.at))
            }
            Source::Skipped(span) => (
                skipped.and_then(|sm| site_of_span(sm, span.lo, span.hi)),
                HazardOrigin::unentered(event.at),
            ),
            Source::Child(base) => {
                for child in &self.receipts[&base] {
                    if !admits(policy, &child.names) {
                        self.report_denied(child, policy, sink, skipped);
                    }
                }
                return;
            }
        };
        sink.push_blocking(
            simple_hazard(PlacementReason::UnknownText, PlacementHazardRule::R2UnstableMacro, site),
            origin,
        );
    }

    pub(super) fn record(
        &self,
        base: Loc,
        range: Range<Loc>,
        options: &PlacementOptions,
        evidence: &mut Step7Evidence,
        mut sink: Option<&mut HazardSink<'_>>,
        skipped: Option<&SourceManager>,
    ) -> Result<(), (PlacementReason, HazardCause)> {
        if let Some(events) = self.receipts.get(&base) {
            let first = events.partition_point(|event| event.at < range.start);
            for event in events[first..].iter().take_while(|event| event.at < range.end) {
                if !admits(&options.a7, &event.names) {
                    let Some(sink) = sink.as_deref_mut() else {
                        return Err((PlacementReason::UnknownText, HazardCause::UserPaste));
                    };
                    self.report_denied(event, &options.a7, sink, skipped);
                    continue;
                }
                evidence.assumptions.insert(PlacementAssumptions::A7_PASTE_PRODUCTS);
                if !event.names.is_empty() {
                    evidence
                        .assumed_paste_products
                        .merge(&AssumedPasteProducts::Known(event.names.clone()));
                }
            }
        }
        Ok(())
    }

    /// H4 relies on the boundary summaries of every entered instance
    /// of the guard-skipped file, just like the assumption-bit union.
    pub(super) fn record_file(
        &self,
        sm: &SourceManager,
        file: super::FileId,
        options: &PlacementOptions,
        evidence: &mut Step7Evidence,
        mut sink: Option<&mut HazardSink<'_>>,
        skipped: Option<&SourceManager>,
    ) -> Result<(), (PlacementReason, HazardCause)> {
        for (&base, events) in &self.receipts {
            if sm.offset_of(base).is_some_and(|(f, _)| f == file)
                && let Some(last) = events.last()
            {
                self.record(
                    base,
                    base..last.at.with_offset(1),
                    options,
                    evidence,
                    sink.as_deref_mut(),
                    skipped,
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn admit_command(
        &self,
        name: &str,
        policy: &A7PasteProductPolicy,
    ) -> Option<&Names> {
        self.closures.get(name)?.products.as_ref().filter(|names| admits(policy, names))
    }
}

fn admits(policy: &A7PasteProductPolicy, names: &Names) -> bool {
    match policy {
        A7PasteProductPolicy::DiscoverAll => true,
        A7PasteProductPolicy::Allowlist(allowed) => names.is_subset(allowed),
        A7PasteProductPolicy::Off => false,
    }
}

pub(super) fn enabled<'a>(
    ast: &'a Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    options: &PlacementOptions,
) -> Option<&'a Index> {
    if matches!(options.a7, A7PasteProductPolicy::Off) { None } else { query(ast, sm, pp) }
}

/// Return the direct paste sites and products for this command. Missing or
/// incomplete Full records, and units whose text was not all read (a
/// preprocessing error, a stop at a fatal error), never return a closed set.
#[must_use]
pub fn paste_closure(ast: &Ast, sm: &SourceManager, pp: &PpRecord, name: &str) -> PasteClosure {
    if pp.scope() != PpRecordScope::Full
        || !macro_neutrality_record_complete(pp)
        || unit_unread_reason(pp).is_some()
    {
        return PasteClosure::default();
    }
    query(ast, sm, pp)
        .and_then(|q| q.closures.get(name).or_else(|| q.forwarders.get(name)).cloned())
        .unwrap_or_default()
}

/// Check each spelling against the command's complete read-text inventory.
/// Results are returned in input order, including repeated names.
#[must_use]
pub fn macro_name_status(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    names: &[&str],
    options: &PlacementOptions,
) -> Vec<MacroNameStatusEvidence> {
    let plain = |verdict| MacroNameStatusEvidence {
        verdict,
        assumptions: PlacementAssumptions::NONE,
        assumed_observed_arms: AssumedObservedArms::None,
    };
    let index = (pp.scope() == PpRecordScope::Full && macro_neutrality_record_complete(pp))
        .then(|| query(ast, sm, pp))
        .flatten();
    let Some(index) = index else {
        return vec![
            plain(MacroNameStatus::Unknown(UnknownNeutralityReason::IncompleteRecord));
            names.len()
        ];
    };
    let entered = collect_entered_files(pp);
    // A unit whose text was not all read proves no absence. Nor does it
    // give a `Present` witness: the inventory scans whole entered buffers,
    // so a witness could come from text past the stop that was never
    // preprocessed. Only builtin presence and `Unknown` answers stand
    // (WP-5424).
    let unread = unit_unread_reason(pp).map(|reason| plain(MacroNameStatus::Unknown(reason)));
    let absent = if index.taint {
        plain(MacroNameStatus::Unknown(UnknownNeutralityReason::DerivedTest))
    } else if has_live_never_entered_header(pp, &entered) {
        plain(MacroNameStatus::Unknown(UnknownNeutralityReason::NeverEnteredHeader))
    } else {
        let neutrality = super::NeutralityIndex::new(ast, sm, pp);
        let arms = std::cell::LazyCell::new(|| super::MaybeCachedArms::for_unit(ast, sm, pp));
        match check_skipped_inclusions_for_neutrality(
            || arms.as_ref(),
            &neutrality,
            pp,
            &entered,
            options,
            A2NeutralityMode::None,
        ) {
            Err(()) => plain(MacroNameStatus::Unknown(UnknownNeutralityReason::NeverEnteredHeader)),
            Ok((A6Deps::None, _)) => plain(MacroNameStatus::Absent),
            Ok((deps, _)) => MacroNameStatusEvidence {
                verdict: MacroNameStatus::Absent,
                assumptions: PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                assumed_observed_arms: deps.to_public(),
            },
        }
    };
    names
        .iter()
        .map(|&name| {
            if builtin(name) {
                plain(MacroNameStatus::Present(presence(
                    sm,
                    MacroNamePresenceKind::Builtin,
                    Loc::INVALID,
                    true,
                )))
            } else if let Some(p) = index.names.get(name) {
                unread.clone().unwrap_or_else(|| plain(MacroNameStatus::Present(p.clone())))
            } else if index.paste_sites.can_form(name) {
                plain(MacroNameStatus::Unknown(UnknownNeutralityReason::DerivedTest))
            } else if let (Some(unread), MacroNameStatus::Absent) = (&unread, &absent.verdict) {
                unread.clone()
            } else {
                absent.clone()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::NameEntry;
    use super::*;

    #[test]
    fn ascii_product_classifier_matches_the_unit_lexer() {
        let syms = Interner::new();
        for std in [kiln_lex::Std::Cxx11, kiln_lex::Std::Cxx20] {
            let opts = LexOptions::new(std);
            for spelling in [
                "GTEST_FATAL",
                "inline",
                "_X",
                "and",
                "x001",
                "0u",
                "1.a.5",
                ".4f",
                "3e",
                "1e-3",
                "a.5",
                "3'000",
            ] {
                assert_eq!(
                    lex_paste(&syms, opts, spelling),
                    super::super::lex_paste_fallback(&syms, opts, spelling.to_owned()),
                    "{spelling}"
                );
            }
        }
    }

    #[test]
    fn closure_checks_intermediate_tokens_in_both_orders() {
        let syms = Interner::new();
        let mk = syms.intern("MK");
        let x = syms.intern("x");
        let mut table = NameTable::new();
        table.entries.insert(
            mk,
            NameEntry {
                user_def: true,
                has_paste: true,
                any_func_like: true,
                ..NameEntry::default()
            },
        );
        let mut inputs = Inputs::default();
        inputs.definitions.insert(
            mk,
            vec![Definition {
                function: true,
                irregular: false,
                params: vec![x],
                body: vec![
                    Atom::Number(syms.intern("1.")),
                    PASTE,
                    Atom::Ident(x, true),
                    PASTE,
                    Atom::Number(syms.intern(".5")),
                ],
            }],
        );
        let opts = LexOptions::new(kiln_lex::Std::Cxx20);
        let ctx = Context { table: &table, inputs: &inputs, syms: &syms, opts };
        let site = [
            Atom::Punct(Punct::LParen),
            Atom::Ident(syms.intern("a"), true),
            Atom::Punct(Punct::RParen),
        ];
        // 1.a.5 is a preprocessing number but a.5 is two tokens.
        assert!(matches!(lex_paste(&syms, opts, "1.a.5"), Some(TokKind::PpNumber)));
        assert_eq!(
            ctx.site(&FxHashMap::default(), mk, &site, &[]),
            Err(PasteUnclosed::ProductNotOneToken)
        );
    }

    #[test]
    fn nested_argument_does_not_bind_a_forwarded_parameter_as_a_literal() {
        let syms = Interner::new();
        let mk = syms.intern("LOG");
        let x = syms.intern("level");
        let arg = syms.intern("FATAL");
        let mut table = NameTable::new();
        table.entries.insert(
            mk,
            NameEntry {
                user_def: true,
                has_paste: true,
                any_func_like: true,
                ..NameEntry::default()
            },
        );
        let mut inputs = Inputs::default();
        inputs.definitions.insert(
            mk,
            vec![Definition {
                function: true,
                irregular: false,
                params: vec![x],
                body: vec![Atom::Ident(syms.intern("P_"), true), PASTE, Atom::Ident(x, true)],
            }],
        );
        let opts = LexOptions::new(kiln_lex::Std::Cxx20);
        let ctx = Context { table: &table, inputs: &inputs, syms: &syms, opts };
        let site = [Atom::Punct(Punct::LParen), Atom::Ident(arg, true), Atom::Punct(Punct::RParen)];
        let names = FxHashMap::default();
        assert_eq!(ctx.site(&names, mk, &site, &[arg]), Err(PasteUnclosed::ArgumentForwarded));
        assert_eq!(
            ctx.site(&names, mk, &site, &[]),
            Ok(vec![PasteProduct {
                spelling: "P_FATAL".to_owned(),
                class: PasteProductClass::Plain
            }])
        );
    }

    #[test]
    fn static_closure_and_skipped_header_use_distinct_location_spaces() {
        let mut a7 = Proofs::default();
        let sm = SourceManager::new();
        let file = sm.add_virtual("test.cpp", "abc".to_owned()).unwrap();
        let base = sm.loc(file, 0);
        let at = sm.loc(file, 1);
        let hi = sm.loc(file, 2);
        let span = Span::new(at, hi);
        a7.index.receipts.insert(
            base,
            vec![Receipt {
                at,
                source: Source::Mention(span),
                names: Names::from(["STATIC".to_owned()]),
            }],
        );
        a7.skipped.push((base, at, span, Names::from(["FROM_HEADER".to_owned()])));
        assert!(a7.use_site(true, at));
        let index = a7.finish(&FxHashMap::default());
        let mut ev = Step7Evidence::default();
        let opts = PlacementOptions::off().with_a7_allowlist(["FROM_HEADER"]);
        index.record(base, base..hi, &opts, &mut ev, None, None).unwrap();
        assert_eq!(
            ev.assumed_paste_products,
            AssumedPasteProducts::Known(Names::from(["FROM_HEADER".to_owned()]))
        );
    }
}

#[cfg(test)]
mod cache_tests;
