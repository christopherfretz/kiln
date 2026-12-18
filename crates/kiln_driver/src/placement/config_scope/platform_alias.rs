//! A macro alias whose target A2'(ii) closes (spec/ast.md §4.3.1, A5;
//! WP-5431).
//!
//! An alias (`#define A B`, `#define A (B)`, `#define A(...) B(...)`)
//! normally leaves A5 `Unknown(MacroAlias)`: what `A` expands to in another
//! configuration depends on `B`. When `B` is a platform name that is not
//! open, A3' forbids an external definition of `B`, and A2'(ii) makes every
//! unread platform definition of `B` transparent. Every read definition of
//! `B` (live and skipped platform text) and of each name it reaches must
//! still be head-neutral (no unproved paste) and free of macro-state
//! changes. The alias then needs only its own A5 name, exactly like a
//! non-alias definition. Placement (`NameTable::finalize`) and the
//! per-command neutrality query both use [`closed_aliases`].

use kiln_lex::{Interner, Punct};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;

use super::{CanonDef, CanonTok, NameEntry, NameTable, is_alias_def};

/// The target of an alias-shaped definition: its first identifier after
/// any balanced parentheses wrapping the whole replacement.
fn alias_target(interner: &Interner, name: Symbol, canon: &CanonDef) -> Option<Symbol> {
    if !is_alias_def(interner, name, canon) {
        return None;
    }
    canon.tokens.iter().find_map(|tok| match tok {
        CanonTok::Punct(Punct::LParen) => None,
        CanonTok::Ident(target) => Some(Some(*target)),
        _ => Some(None),
    })?
}

/// Every read definition of `e` is platform text, it is not open (no `-D`,
/// `-U` or definedness test), and no user `#undef` or macro-stack change
/// touches it. Its read definitions are head-neutral (no unproved paste).
fn platform_closed_local(table: &NameTable, sym: Symbol, e: &NameEntry) -> bool {
    e.platform_def
        && !e.user_def
        && !e.cmdline
        && !e.tested
        && !e.has_undef
        && !table.pragma_pushed_or_popped.contains(&sym)
        && !e.fails_head_neutral_local()
}

/// A reached name without any read definition: A2'(iii) holds when it is
/// not open.
fn absent_closed(e: &NameEntry) -> bool {
    !e.has_def() && !e.is_open()
}

/// The platform names A2'(ii) closes: [`platform_closed_local`] holds and
/// every identifier any read definition references is closed the same
/// way, has no entry, or is a closed absent name (greatest fixpoint).
fn closed_platform_names(table: &NameTable) -> FxHashSet<Symbol> {
    let mut closed: FxHashSet<Symbol> = table
        .entries
        .iter()
        .filter(|&(&sym, e)| platform_closed_local(table, sym, e))
        .map(|(&sym, _)| sym)
        .collect();
    loop {
        let open: Vec<Symbol> = closed
            .iter()
            .copied()
            .filter(|sym| {
                table.entries[sym].body_refs.iter().any(|r| {
                    !closed.contains(r) && table.entries.get(r).is_some_and(|re| !absent_closed(re))
                })
            })
            .collect();
        if open.is_empty() {
            return closed;
        }
        for sym in open {
            closed.remove(&sym);
        }
    }
}

/// Aliases (to their target) whose target A2'(ii) closes: the alias has a
/// single read replacement list, it is alias-shaped, and its target is in
/// [`closed_platform_names`]. A table that fell closed makes every name
/// unstable, and the neutrality query then ignores this map.
pub(super) fn closed_aliases(table: &NameTable, interner: &Interner) -> FxHashMap<Symbol, Symbol> {
    let closed = closed_platform_names(table);
    table
        .entries
        .iter()
        .filter(|(_, e)| e.has_alias_def && !e.has_differing_defs)
        .filter_map(|(&sym, e)| {
            let target = alias_target(interner, sym, e.first_canon.as_ref()?)?;
            closed.contains(&target).then_some((sym, target))
        })
        .collect()
}
