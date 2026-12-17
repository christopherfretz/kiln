//! Owned diagnostic evidence. No record-local IDs escape into a caller's
//! cross-command report.
use super::{
    A5Deps, Ast, BTreeSet, CondIx, CondKind, ConfigScopeIndex, ExternalMacroNeutrality, FxHashMap,
    Interner, LexOptions, Lexer, Loc, PlacementOptions, PlacementSite, PpRecord, SourceManager,
    Symbol, scan_cond_directive, site_of_directive_line,
};
use crate::placement::{
    MacroCommandOrigin, MacroDirectiveKind, MacroDirectiveSite, MacroUnknownCause,
    MacroUnknownProvenance,
};

fn origin(
    sm: &SourceManager,
    pp: Option<&PpRecord>,
    options: &PlacementOptions,
) -> MacroCommandOrigin {
    MacroCommandOrigin {
        main_file: pp.and_then(PpRecord::main_file).map(|file| sm.file_name(file).to_owned()),
        working_directory: sm.work_dir().current().ok(),
        command_tag: options.command_tag.clone(),
    }
}

fn directive(name: &str, site: PlacementSite, define: bool, skipped: bool) -> MacroDirectiveSite {
    MacroDirectiveSite {
        site,
        name: name.to_owned(),
        kind: if define { MacroDirectiveKind::Define } else { MacroDirectiveKind::Undef },
        skipped,
    }
}

// The user-text scanner also sees Structure records and resolved but
// never-entered files. Preserve scratch sites before their source manager
// disappears. For entered files defer path and line decoding until reporting.
#[derive(Default)]
pub(super) struct Sites {
    entered: Vec<(Symbol, Loc, bool, bool)>,
    skipped: Vec<(Symbol, PlacementSite, bool)>,
}

impl Sites {
    pub(super) fn entered(&mut self, sym: Symbol, hash: Loc, define: bool, skipped: bool) {
        self.entered.push((sym, hash, define, skipped));
    }

    pub(super) fn skipped(&mut self, sym: Symbol, sm: &SourceManager, hash: Loc, define: bool) {
        if let Some(site) = site_of_directive_line(sm, hash) {
            self.skipped.push((sym, site, define));
        }
    }

    pub(super) fn finish(self, interner: &Interner) -> Index {
        let mut index = Index::default();
        for (sym, hash, define, skipped) in self.entered {
            index
                .entered
                .entry(interner.as_str(sym).to_owned())
                .or_default()
                .push((hash, define, skipped));
        }
        for (sym, site, define) in self.skipped {
            let name = interner.as_str(sym);
            index
                .skipped
                .entry(name.to_owned())
                .or_default()
                .push(directive(name, site, define, true));
        }
        index
    }
}

#[derive(Default)]
pub(super) struct Index {
    entered: FxHashMap<String, Vec<(Loc, bool, bool)>>,
    skipped: FxHashMap<String, Vec<MacroDirectiveSite>>,
}

/// The names tested by the conditional at `opener`. Without `chain` the
/// first record row at that file name and offset is read, whichever instance
/// it belongs to; with `chain` (A8, WP-5416) the finding's own row is read
/// first, so the names come from the instance that raised it.
fn opener_names(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    opener: &PlacementSite,
    chain: Option<CondIx>,
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    // The finding's own row first; the scan is the fallback when it is not
    // the opener the site names.
    for row in chain.map(|c| pp.cond(c)).into_iter().chain(pp.conds()) {
        let Some((file, lo)) = sm.offset_of(row.hash) else { continue };
        if lo != opener.byte_range.0 || sm.file_name(file) != opener.file {
            continue;
        }
        let Some((_, start)) = sm.offset_of(row.cond) else { continue };
        let Some((_, end)) = sm.offset_of(row.end) else { continue };
        if start > end || matches!(row.kind(), CondKind::Else | CondKind::Endif) {
            continue;
        }
        let opts =
            ast.placement_lex_options.unwrap_or_else(|| LexOptions::new(kiln_lex::Std::Cxx20));
        let syms = Interner::new();
        let mut lexer = Lexer::new_in_range(sm, &syms, file, start..end, sm.loc(file, 0), opts);
        lexer.set_in_directive(true);
        let scan = scan_cond_directive(sm, &mut lexer, &syms, opts, row.kind());
        for sym in scan.tested.into_iter().chain(scan.bare_if) {
            names.insert(syms.as_str(sym).to_owned());
        }
        break;
    }
    names
}

// Keep locations rather than paths in the record. Only names that reach a
// diagnostic pay for source lookup. Skipped macro names need not be interned.
#[derive(Default)]
pub(super) struct RecordSites {
    live: FxHashMap<Symbol, Vec<(Loc, MacroDirectiveKind)>>,
    skipped: FxHashMap<String, Vec<(Loc, bool)>>,
    includes: std::sync::OnceLock<Inclusions>,
}

impl RecordSites {
    fn build(pp: &PpRecord) -> Self {
        let mut sites = Self::default();
        for row in pp.undefs() {
            sites.live.entry(row.name).or_default().push((row.hash, MacroDirectiveKind::Undef));
        }
        for row in pp.defs() {
            sites
                .live
                .entry(row.def.name())
                .or_default()
                .push((row.hash, MacroDirectiveKind::Define));
        }
        for row in pp.stack_events() {
            sites
                .live
                .entry(row.name)
                .or_default()
                .push((row.at, MacroDirectiveKind::PushPopMacro));
        }
        for row in pp.skipped_macros() {
            if let Some(name) = row.name() {
                sites.skipped.entry(name.to_owned()).or_default().push((row.hash, row.is_define()));
            }
        }
        sites
    }
}

// Match the order of the neutrality gates. A skipped site live in another
// instance still blocks A6. Do not blame other, waivable skips for that failure.
#[derive(Default)]
struct Inclusions {
    live: Vec<Loc>,
    skipped: Vec<Loc>,
    conflicts: Vec<Loc>,
    computed: Vec<Loc>,
}

impl Inclusions {
    fn build(sm: &SourceManager, pp: &PpRecord) -> Self {
        let mut sites = Self::default();
        let entered = super::collect_entered_files(pp);
        let mut live = super::FxHashSet::default();
        for inc in pp.incs() {
            if super::live_unentered(inc, &entered) {
                sites.live.push(inc.hash);
            }
            if let Some((file, offset)) = super::live_include_site(sm, inc) {
                live.insert((sm.file_name(file), offset));
                if inc.name_exp().is_some() && inc.kind != super::IncKind::Embed {
                    sites.computed.push(inc.hash);
                }
            }
        }
        for inc in pp.skipped_inclusions() {
            if super::skipped_unentered(inc, &entered) {
                sites.skipped.push(inc.hash);
                if let Some((file, offset)) = sm.offset_of(inc.hash)
                    && live.contains(&(sm.file_name(file), offset))
                {
                    sites.conflicts.push(inc.hash);
                }
            }
        }
        sites
    }

    fn blocking(&self, a6: bool) -> (&[Loc], bool) {
        if !self.live.is_empty() {
            (&self.live, false)
        } else if !a6 && !self.skipped.is_empty() {
            (&self.skipped, true)
        } else if !self.conflicts.is_empty() {
            (&self.conflicts, true)
        } else {
            (&self.computed, false)
        }
    }
}

fn collect_record(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    evidence: &mut MacroUnknownProvenance,
    a6: bool,
) {
    let local;
    let sites = if let Some(facts) = super::record_facts(pp) {
        facts.directives.get_or_init(|| RecordSites::build(pp))
    } else {
        local = RecordSites::build(pp);
        &local
    };
    for name in &evidence.names {
        let mut add = |hash, kind, skipped| {
            if let Some(site) = site_of_directive_line(sm, hash) {
                evidence.directives.push(MacroDirectiveSite {
                    site,
                    name: name.clone(),
                    kind,
                    skipped,
                });
            }
        };
        if let Some(rows) = ast.symbols().get(name).and_then(|sym| sites.live.get(&sym)) {
            for &(hash, kind) in rows {
                add(hash, kind, false);
            }
        }
        if let Some(rows) = sites.skipped.get(name) {
            for &(hash, define) in rows {
                add(
                    hash,
                    if define { MacroDirectiveKind::Define } else { MacroDirectiveKind::Undef },
                    true,
                );
            }
        }
        if matches!(
            evidence.cause,
            MacroUnknownCause::Neutrality(super::UnknownNeutralityReason::NeverEnteredHeader)
        ) {
            let includes = sites.includes.get_or_init(|| Inclusions::build(sm, pp));
            let (blocking, skipped) = includes.blocking(a6);
            for &hash in blocking {
                add(hash, MacroDirectiveKind::Include, skipped);
            }
        }
    }
    evidence.directives.sort_unstable();
    evidence.directives.dedup();
}

pub(super) fn placement(
    deps: &A5Deps,
    sm: &SourceManager,
    pp: &PpRecord,
    cs: &ConfigScopeIndex,
    options: &PlacementOptions,
) -> Vec<MacroUnknownProvenance> {
    let A5Deps::Unknown(reason, unresolved) = deps else { return Vec::new() };
    let names = unresolved.iter().cloned().collect();
    let mut item = MacroUnknownProvenance {
        origin_tu: origin(sm, Some(pp), options),
        names,
        directives: Vec::new(),
        cause: MacroUnknownCause::Placement(*reason),
    };
    for name in &item.names {
        if let Some(events) = cs.macro_sites.entered.get(name) {
            for &(hash, define, skipped) in events {
                if let Some(site) = site_of_directive_line(sm, hash) {
                    item.directives.push(directive(name, site, define, skipped));
                }
            }
        }
        if let Some(sites) = cs.macro_sites.skipped.get(name) {
            item.directives.extend_from_slice(sites);
        }
    }
    vec![item]
}

/// Completes the A5 provenance of each hazard. `chains` (A8, WP-5416)
/// gives each hazard's own conditional chain, index for index, so that a
/// finding is completed from the instance it was raised in.
pub(super) fn complete_report(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    hazards: &mut [super::PlacementHazard],
    chains: Option<&[Option<CondIx>]>,
) {
    for (i, h) in hazards.iter_mut().enumerate() {
        let chain = chains.and_then(|c| c.get(i).copied().flatten());
        for item in &mut h.a5_unknown_provenance {
            if item.names.is_empty()
                && let Some(opener) = &h.chain_opener
            {
                item.names = opener_names(ast, sm, pp, opener, chain);
            }
            collect_record(ast, sm, pp, item, false);
        }
    }
}

pub(crate) fn neutrality(
    ast: &Ast,
    sm: &SourceManager,
    pp: Option<&PpRecord>,
    name: &str,
    options: &PlacementOptions,
    verdict: &ExternalMacroNeutrality,
) -> Vec<MacroUnknownProvenance> {
    let ExternalMacroNeutrality::Unknown(reason) = verdict else { return Vec::new() };
    let mut item = MacroUnknownProvenance {
        origin_tu: origin(sm, pp, options),
        names: [name.to_owned()].into(),
        directives: Vec::new(),
        cause: MacroUnknownCause::Neutrality(*reason),
    };
    if let Some(pp) = pp {
        collect_record(ast, sm, pp, &mut item, options.a6_observed_configurations);
    }
    vec![item]
}
