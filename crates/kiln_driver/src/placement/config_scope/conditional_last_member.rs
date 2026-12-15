//! R4 H3 proof for a complete declaration supplied by a conditional macro.

use kiln_ast::ns_placement::PlacementMember;
use kiln_parse::keywords::Keywords;

use super::{
    Ast, CanonDef, CanonTok, CondIx, CondKind, ConfigScopeIndex, DefineSiteInfo, ExpansionKind,
    FxHashMap, InstanceScan, Interner, LexOptions, Loc, NameTable, PpRecord, Punct, RawInstance,
    ScanEvent, SourceManager, Span, Symbol, condition_stack,
};

/// One source definition and the two identifiers in its replacement list.
pub(super) struct Definition {
    base: Loc,
    hash: Loc,
    guard: Option<CondIx>,
    chain: CondIx,
    arm: CondIx,
    ty: Symbol,
    name: Symbol,
}

impl Definition {
    pub(super) fn read(
        interner: &Interner,
        canon: &CanonDef,
        site: Option<&DefineSiteInfo>,
    ) -> Option<Self> {
        use CanonTok::{Ident, Punct as TokenPunct};

        let &(base, hash, ref path) = site?;
        let (guard, chain, arm) = match path.as_slice() {
            [(chain, arm)] => (None, *chain, *arm),
            [(guard, guard_arm), (chain, arm)] if guard == guard_arm => {
                (Some(*guard), *chain, *arm)
            }
            _ => return None,
        };
        if canon.func_like {
            return None;
        }
        let (&ty, &name, function) = match canon.tokens.as_slice() {
            [Ident(ty), Ident(name), TokenPunct(Punct::Semi)] => (ty, name, false),
            [
                Ident(ty),
                Ident(name),
                TokenPunct(Punct::LParen),
                TokenPunct(Punct::RParen),
                TokenPunct(Punct::Semi),
            ] => (ty, name, true),
            _ => return None,
        };
        match interner.as_str(ty) {
            "int" | "bool" | "char" | "short" | "long" | "float" | "double" => {}
            "void" if function => {}
            _ => return None,
        }
        let spelling = interner.as_str(name);
        if spelling == "defined"
            || !spelling.starts_with(|c: char| c.is_ascii_alphabetic())
            || spelling.contains("__")
            || !spelling.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return None;
        }
        Some(Self { base, hash, guard, chain, arm, ty, name })
    }
}

pub(super) struct ClosedChain {
    base: Loc,
    end: Loc,
    guard: Option<CondIx>,
}

/// Certify the arms over the fully re-lexed source events, including skipped
/// text. A consecutive directive/definition/directive triple excludes any
/// intervening tokens, other directive, or nested conditional in that arm.
pub(super) fn closed_chains(
    pp: &PpRecord,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    raw_instances: &[RawInstance],
    instances: &FxHashMap<Loc, InstanceScan>,
    unread_include: bool,
) -> FxHashMap<String, ClosedChain> {
    if opts.c.is_some()
        || table.all_unstable
        || unread_include
        || !table.entries.values().any(|e| e.conditional_member_defs.is_some())
    {
        return FxHashMap::default();
    }
    let mut arms = FxHashMap::default();
    for raw in raw_instances {
        if raw.row_mismatch {
            return FxHashMap::default();
        }
        for events in raw.events.windows(3) {
            if let [
                ScanEvent::Cond { cond_ix: arm, clean: true, .. },
                ScanEvent::MacroOp { hash, sym, is_define: true },
                ScanEvent::Cond { cond_ix: next, clean: true, .. },
            ] = events
                && pp.cond(*arm).next() == Some(*next)
            {
                arms.insert(*arm, (raw.base, *hash, *sym));
            }
        }
    }
    if arms.is_empty() {
        return FxHashMap::default();
    }
    // Use the broad C++ keyword set so an older mode never turns a keyword
    // in a skipped replacement into positive evidence.
    let keywords = Keywords::with_std(interner, true, true, true, 22);
    table
        .entries
        .iter()
        .filter_map(|(&sym, entry)| {
            let defs = entry.conditional_member_defs.as_ref()?;
            let first = defs.first()?;
            if entry.is_open()
                || entry.platform_def
                || entry.defined_in_prefix
                || entry.has_undef
                || entry.hot
                || entry.paste_star
                || table.pragma_pushed_or_popped.contains(&sym)
                || instances.get(&first.base)?.sound_guard_opener != first.guard
            {
                return None;
            }

            let endif = defs.iter().try_fold(first.chain, |arm, def| {
                if def.base != first.base
                    || def.guard != first.guard
                    || def.chain != first.chain
                    || def.arm != arm
                    || arms.get(&arm) != Some(&(def.base, def.hash, sym))
                    || !keywords.is_ident(def.name)
                    || [def.ty, def.name].into_iter().any(|id| {
                        table.pragma_pushed_or_popped.contains(&id)
                            || table.entries.get(&id).is_some_and(|e| {
                                e.has_def() || e.is_open() || e.has_undef || e.unstable
                            })
                    })
                {
                    return None;
                }
                pp.cond(arm).next()
            })?;
            let end = pp.cond(endif);
            if end.kind() != CondKind::Endif || pp.cond(defs.last()?.arm).kind() != CondKind::Else {
                return None;
            }
            Some((
                interner.as_str(sym).to_owned(),
                ClosedChain { base: first.base, end: end.directive().hi, guard: first.guard },
            ))
        })
        .collect()
}

/// The previous member's full extent must come from the direct expansion
/// of the single raw macro-name token. A prefix containing part of the
/// declaration or a macro argument cannot serve as this anchor.
pub(super) fn member_start(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    cs: &ConfigScopeIndex,
    base: Loc,
    member: PlacementMember,
) -> Option<Loc> {
    let raw = ast.decl_extents.get(member.decl)?.full;
    let expansion = sm.expansion_info(raw.lo)?;
    let ExpansionKind::Macro { name } = expansion.kind else { return None };
    if raw != Span::new(expansion.base, expansion.base.with_offset(expansion.len))
        || expansion.expansion != member.span
        || name != member.span
    {
        return None;
    }
    let chain = cs.conditional_members.get(sm.span_text(name)?)?;
    if chain.base != base || chain.end > member.span.lo {
        return None;
    }
    let mut path = condition_stack(sm, pp, base, member.span.lo);
    if path.next() != chain.guard || path.next().is_some() {
        return None;
    }
    Some(member.span.lo)
}
