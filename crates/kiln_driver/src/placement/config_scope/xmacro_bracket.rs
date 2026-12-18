//! X-macro brackets (WP-5430, spec/ast.md §4.3.1).
//!
//! An X-macro table tests its leaf macro with `#ifndef N`, so `N` is open
//! (A3'), and each includer brackets the table:
//!
//! ```text
//! #define N(x) ...        // in instance I
//! #include "t.def"        // the next event of I; enters instance J
//!   // J: #ifndef N ... #endif, mentions of N, #undef N
//! ```
//!
//! In every configuration `C'` the `#define` and the `#include` run together,
//! since no event separates them. From the `#define` to the `#undef` nothing
//! can change `N`: there is no other `#include`, conditional or non-inert
//! directive, and every other `#define` or `#undef` of `N` in the unit is
//! itself the opener or closer of such a bracket. A `-D N` of `C'` is
//! replaced by the `#define` (`[cpp.replace]` makes the differing
//! redefinition ill-formed; clang and GCC warn and use the new definition).
//! So every mention and test of `N` inside a bracket sees this run's
//! definition in `C'`, and the `#ifndef N` arm stays dead. When every
//! mention, test and directive of `N` in the unit lies in such a bracket, no
//! definition from outside reaches a token, and `N` is closed like a local
//! bracket (WP-5314).

use kiln_pp::{CondIx, CondKind, IncOutcome, PpRecord};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;

use super::{
    IncDirKind, Interner, NameTable, RawInstance, ScanEvent, SkippedHeaderCache, bracket_eligible,
};

/// One conditional directive that names a macro (WP-5430).
#[derive(Clone, Copy, Debug)]
pub(super) struct CondSite {
    /// The directive's `#` in a live user instance; `None` in a skipped
    /// header, which no bracket can own.
    pub(super) hash: Option<Loc>,
    /// The directive is exactly `#ifndef N` for this name.
    pub(super) clean_ifndef: bool,
}

/// The open bracket of one name inside its table instance.
struct Region {
    sym: Symbol,
    /// The `#ifndef N` chain being crossed: its arm is dead in every `C'`
    /// that reaches it, so its text is skipped.
    inner: Option<CondIx>,
}

enum Step {
    /// The event belongs to the bracket.
    Taken,
    /// The `#undef` closed the bracket.
    Closed,
    /// The event is not about the bracket's name: apply the general rules.
    Pass,
    /// The bracket is not straight-line.
    Broken,
}

/// One event of an open bracket. An accepted `#ifndef N` goes into `owned`,
/// so `owned` holds only clean tests.
fn region_step(
    pp: &PpRecord,
    r: &mut Region,
    ev: &ScanEvent,
    sites: &[CondSite],
    owned: &mut FxHashSet<(Symbol, Loc)>,
) -> Step {
    if let &ScanEvent::Cond { hash, cond_ix, .. } = ev {
        return match r.inner {
            None if sites.iter().any(|s| s.hash == Some(hash) && s.clean_ifndef) => {
                r.inner = Some(cond_ix);
                owned.insert((r.sym, hash));
                Step::Taken
            }
            Some(op)
                if pp.cond(cond_ix).kind() == CondKind::Endif
                    && pp.cond(cond_ix).opener() == Some(op) =>
            {
                r.inner = None;
                Step::Taken
            }
            _ => Step::Broken,
        };
    }
    if r.inner.is_some() {
        return Step::Taken;
    }
    match ev {
        ScanEvent::Include { .. } | ScanEvent::NonInertDir { .. } | ScanEvent::LexError { .. } => {
            Step::Broken
        }
        &ScanEvent::MacroOp { sym, is_define: false, .. } if sym == r.sym => Step::Closed,
        &ScanEvent::Ident { sym, .. } if sym == r.sym => Step::Taken,
        _ => Step::Pass,
    }
}

/// The open names a bracket could close: eligible as for WP-5314, named in
/// no macro body (which expands them wherever the body is used) and in no
/// text or `#include` operand this run did not enter.
fn candidates(
    interner: &Interner,
    skipped_cache: &SkippedHeaderCache,
    table: &NameTable,
) -> FxHashSet<Symbol> {
    let mut cands: FxHashSet<Symbol> = table
        .entries
        .iter()
        .filter(|&(&sym, e)| e.is_open() && bracket_eligible(table, interner, sym, e))
        .map(|(&sym, _)| sym)
        .collect();
    for e in table.entries.values() {
        for r in &e.body_refs {
            cands.remove(r);
        }
    }
    for raw in skipped_cache.files.values() {
        for ev in &raw.events {
            match ev {
                ScanEvent::MacroOp { sym, .. } | ScanEvent::Ident { sym, .. } => {
                    cands.remove(sym);
                }
                ScanEvent::Include { operand_idents, .. } => {
                    for sym in operand_idents {
                        cands.remove(sym);
                    }
                }
                _ => {}
            }
        }
    }
    cands
}

/// Marks every open name whose whole use is X-macro brackets as a local
/// bracket candidate (WP-5430).
pub(super) fn detect(
    pp: &PpRecord,
    interner: &Interner,
    raw_instances: &[RawInstance],
    skipped_cache: &SkippedHeaderCache,
    cond_sites: &FxHashMap<Symbol, Vec<CondSite>>,
    table: &mut NameTable,
) {
    if table.all_unstable {
        return;
    }
    let cands = candidates(interner, skipped_cache, table);
    if cands.is_empty() {
        return;
    }

    let entered: FxHashMap<Loc, Loc> = pp
        .incs()
        .iter()
        .filter_map(|inc| match inc.outcome {
            IncOutcome::Entered { base } => Some((inc.hash, base)),
            _ => None,
        })
        .collect();
    let inst_of: FxHashMap<Loc, usize> =
        raw_instances.iter().enumerate().map(|(i, r)| (r.base, i)).collect();
    // The record-consistency guard WP-5314 applies to its instances (an
    // instance in the prefix holds no candidate: `defined_in_prefix`).
    let valid = |r: &RawInstance| !r.row_mismatch;
    let no_sites: Vec<CondSite> = Vec::new();

    let mut region_of: FxHashMap<usize, Symbol> = FxHashMap::default();
    let mut bad: FxHashSet<Symbol> = FxHashSet::default();
    let mut owned: FxHashSet<(Symbol, Loc)> = FxHashSet::default();

    for (idx, raw) in raw_instances.iter().enumerate() {
        let mut region = region_of.get(&idx).map(|&sym| Region { sym, inner: None });
        for (k, ev) in raw.events.iter().enumerate() {
            if let Some(r) = region.as_mut() {
                let sites = cond_sites.get(&r.sym).unwrap_or(&no_sites);
                match region_step(pp, r, ev, sites, &mut owned) {
                    Step::Taken => continue,
                    Step::Closed => {
                        region = None;
                        continue;
                    }
                    Step::Pass => {}
                    Step::Broken => {
                        bad.insert(r.sym);
                        region = None;
                    }
                }
            }
            match *ev {
                ScanEvent::MacroOp { sym, is_define: true, .. } if cands.contains(&sym) => {
                    // The very next event is an `#include` of a literal header
                    // name that entered a user instance.
                    let target = match raw.events.get(k + 1) {
                        Some(ScanEvent::Include {
                            hash,
                            kind: IncDirKind::Include,
                            is_header_name: true,
                            ..
                        }) if valid(raw) => {
                            entered.get(hash).and_then(|base| inst_of.get(base)).copied()
                        }
                        _ => None,
                    };
                    match target.filter(|&j| valid(&raw_instances[j])) {
                        Some(j) => {
                            region_of.insert(j, sym);
                        }
                        None => {
                            bad.insert(sym);
                        }
                    }
                }
                ScanEvent::MacroOp { sym, is_define: false, .. } | ScanEvent::Ident { sym, .. }
                    if cands.contains(&sym) =>
                {
                    bad.insert(sym);
                }
                // A computed `#include` naming `N` uses whatever `N` is in
                // each `C'` (WP-5314 item 2).
                ScanEvent::Include { ref operand_idents, .. } => {
                    bad.extend(operand_idents.iter().filter(|s| cands.contains(s)));
                }
                _ => {}
            }
        }
        if let Some(r) = region {
            bad.insert(r.sym);
        }
    }

    for sym in cands {
        // Every conditional naming `N` is the `#ifndef N` of one of its
        // brackets.
        let all_owned = cond_sites.get(&sym).is_none_or(|sites| {
            sites.iter().all(|s| s.hash.is_some_and(|h| owned.contains(&(sym, h))))
        });
        if !bad.contains(&sym)
            && all_owned
            && let Some(e) = table.entries.get_mut(&sym)
        {
            e.local_bracket_candidate = true;
            e.xmacro_bracket = true;
        }
    }
}
