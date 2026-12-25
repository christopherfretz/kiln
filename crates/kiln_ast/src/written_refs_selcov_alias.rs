//! Opaque template argument-list classification for selection coverage
//! (spec/ast.md §18.19, WP-5165).
//!
//! A parsed template argument list `(head, lo, hi)` is *clear* when at least
//! one written-reference entry starts at `head` and every entry starting at
//! `head` is resolved, not dependent, and names a class template (or its
//! injected-class-name), a variable template, a function template, or a
//! concept. Every other list is *opaque*:
//!
//! 1. Clause A (`Uncovered::DiscardedAliasArg`): every dependent entry in
//!    `[lo, hi)` of any opaque list answers
//!    `Incomplete(Uncovered(DiscardedAliasArg))`, with no row exemption.
//! 2. Twin pairing (Leg 1): two roots pair only if their opaque lists
//!    correspond in order and each pair holds the same number of entries with
//!    equal spelled names and flags.

use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use super::{RegionSpan, SelectionCoverageIndex, WrittenRefs};
use crate::Ast;
use crate::decl::DeclKind;
use crate::written_refs::{REF_DEPENDENT, REF_FOLDED_OPERAND, REF_UNRESOLVED, WrittenRef};

/// Whether a resolved, non-dependent entry at the head of a template argument
/// list names a clear template kind (class template or its injected-class-name,
/// variable template, function template, or concept).
fn is_clear_head_entry(ast: &Ast, entry: &WrittenRef) -> bool {
    if entry.flags & (REF_DEPENDENT | REF_UNRESOLVED) != 0 {
        return false;
    }
    let Some(d) = entry.entity else {
        return false;
    };
    matches!(
        ast.decls.get(ast.first(d)).kind(),
        DeclKind::ClassTemplate
            | DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::VarTemplate
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::Var
            | DeclKind::FunctionTemplate
            | DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXConversion
            | DeclKind::Concept
    )
}

/// Classifies recorded template argument lists into clear and opaque lists,
/// returning:
/// - `opaque_lists`: `(lo, hi)` of every opaque list by its end, which is
///   the order in which the lists were parsed,
/// - `in_opaque`: per-entry flag for every entry inside any opaque list,
/// - `discarded_alias_arg`: per-entry flag for every `REF_DEPENDENT` entry
///   inside any opaque list (Clause A).
pub(super) fn classify_arg_lists(
    refs: &WrittenRefs,
    ast: &Ast,
) -> (Vec<(u32, u32)>, Vec<bool>, Vec<bool>) {
    let entries = refs.slice(0..refs.len());
    let arg_lists = refs.arg_lists();
    if arg_lists.is_empty() {
        return (Vec::new(), Vec::new(), vec![false; entries.len()]);
    }

    let mut by_lo: FxHashMap<Loc, Vec<usize>> = FxHashMap::default();
    for (j, e) in entries.iter().enumerate() {
        by_lo.entry(e.range.lo).or_default().push(j);
    }

    let mut opaque_lists: Vec<(u32, u32)> = Vec::new();
    let mut in_opaque = vec![false; entries.len()];
    let mut discarded_alias_arg = vec![false; entries.len()];

    for &(head, lo, hi) in arg_lists {
        let hi_clamped = (hi as usize).min(entries.len());
        let lo_clamped = (lo as usize).min(hi_clamped);
        if lo_clamped >= hi_clamped {
            continue;
        }
        let clear = by_lo.get(&head).is_some_and(|heads| {
            !heads.is_empty() && heads.iter().all(|&h| is_clear_head_entry(ast, &entries[h]))
        });
        if clear {
            continue;
        }
        opaque_lists.push((lo_clamped as u32, hi_clamped as u32));
        for (i, e) in entries.iter().enumerate().take(hi_clamped).skip(lo_clamped) {
            in_opaque[i] = true;
            if e.flags & REF_DEPENDENT != 0 {
                discarded_alias_arg[i] = true;
            }
        }
    }

    opaque_lists.sort_by_key(|&(_, hi)| hi);
    (opaque_lists, in_opaque, discarded_alias_arg)
}

/// Twin pairing (Leg 1): two roots pair only if their opaque lists correspond
/// in order and each pair holds the same number of entries with equal spelled
/// names and flags.
pub(super) fn opaque_lists_match(
    refs: &WrittenRefs,
    ix: &SelectionCoverageIndex,
    a: RegionSpan,
    b: RegionSpan,
) -> bool {
    if ix.opaque_lists.is_empty() {
        return true;
    }
    let entries = refs.slice(0..refs.len());
    let within = |s: RegionSpan| {
        let from = ix.opaque_lists.partition_point(|&(_, hi)| hi <= s.lo);
        let ends = ix.opaque_lists[from..].iter().copied();
        ends.take_while(move |&(_, hi)| hi <= s.hi).filter(move |&(lo, _)| s.lo <= lo)
    };
    let (mut qa, mut qb) = (within(a), within(b));
    loop {
        match (qa.next(), qb.next()) {
            (None, None) => return true,
            (Some((la, ha)), Some((lb, hb))) => {
                if ha - la != hb - lb {
                    return false;
                }
                for k in 0..(ha - la) {
                    let (ia, ib) = ((la + k) as usize, (lb + k) as usize);
                    let (ea, eb) = (&entries[ia], &entries[ib]);
                    if ea.flags != eb.flags
                        || (ea.extra_flags ^ eb.extra_flags) & !REF_FOLDED_OPERAND != 0
                    {
                        return false;
                    }
                    let (na, nb) = (
                        ix.entry_names.get(ia).copied().unwrap_or(0),
                        ix.entry_names.get(ib).copied().unwrap_or(0),
                    );
                    if na == 0 || na != nb {
                        return false;
                    }
                }
            }
            _ => return false,
        }
    }
}
