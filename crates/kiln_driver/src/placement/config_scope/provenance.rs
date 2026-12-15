//! Owned diagnostic evidence. No record-local IDs escape into a caller's
//! cross-command report.
use super::{
    A5Deps, Ast, BTreeSet, CondKind, ConfigScopeIndex, ExternalMacroNeutrality, FxHashMap,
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

fn opener_names(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    opener: &PlacementSite,
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for row in pp.conds() {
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

fn collect_record(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    evidence: &mut MacroUnknownProvenance,
) {
    let syms = ast.symbols();
    let mut add = |name: &str, hash, define, skipped| {
        if evidence.names.contains(name)
            && let Some(site) = site_of_directive_line(sm, hash)
        {
            evidence.directives.push(directive(name, site, define, skipped));
        }
    };
    for row in pp.undefs() {
        add(syms.as_str(row.name), row.hash, false, false);
    }
    for row in pp.defs() {
        add(syms.as_str(row.def.name()), row.hash, true, false);
    }
    for row in pp.skipped_macros() {
        if let Some(name) = row.name() {
            add(name, row.hash, row.is_define(), true);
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

pub(super) fn complete_report(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    hazards: &mut [super::PlacementHazard],
) {
    for h in hazards {
        for item in &mut h.a5_unknown_provenance {
            if item.names.is_empty()
                && let Some(opener) = &h.chain_opener
            {
                item.names = opener_names(ast, sm, pp, opener);
            }
            collect_record(ast, sm, pp, item);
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
        collect_record(ast, sm, pp, &mut item);
    }
    vec![item]
}
