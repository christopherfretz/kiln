//! Narrow object-like export annotations. An open annotation still needs A5:
//! excluding a skipped platform arm cannot exclude a command-line override.

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_lex::{Interner, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{CondOutcome, DefSource, PpRecord, PpRecordScope};
use kiln_source::SourceManager;
use kiln_source::fx::FxHashSet;

use super::compiler_call::{definition_tests_operand, may_spell, skipped_define_tokens};
use super::numeric_fallback::macro_state_changes;
use super::{
    A6Deps, ArmTargetLookup, CanonDef, CanonTok, CondArmMap, NameTable, NeutralityIndex,
    collect_entered_files, condition_stack, macro_neutrality_record_complete,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Annotation {
    Empty,
    Visibility,
    Dll,
}

fn annotation(syms: &Interner, body: &[CanonTok]) -> Option<Annotation> {
    use CanonTok::{Ident, Other, Punct as P};
    use Punct::{LParen as L, RParen as R};
    match body {
        [] => Some(Annotation::Empty),
        [Ident(head), P(L), Ident(arg), P(R)]
            if syms.as_str(*head) == "__declspec"
                && matches!(syms.as_str(*arg), "dllimport" | "dllexport") =>
        {
            Some(Annotation::Dll)
        }
        [Ident(head), P(L), P(L), Ident(attr), P(L), Other(value), P(R), P(R), P(R)]
            if syms.as_str(*head) == "__attribute__"
                && syms.as_str(*attr) == "visibility"
                && value == "\"default\"" =>
        {
            Some(Annotation::Visibility)
        }
        _ => None,
    }
}

pub(super) fn recognized(syms: &Interner, def: &CanonDef) -> bool {
    !def.func_like && annotation(syms, &def.tokens).is_some()
}

fn replacement(
    sm: &SourceManager,
    syms: &Interner,
    tokens: impl Iterator<Item = Token>,
) -> Option<Annotation> {
    let body = tokens
        .map(|t| match t.kind {
            TokKind::Identifier(sym) => Some(CanonTok::Ident(sym)),
            TokKind::Punct(p) => Some(CanonTok::Punct(p)),
            TokKind::StringLit(_) => Some(CanonTok::Other(sm.span_text(t.span)?.to_owned())),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    annotation(syms, &body)
}

/// Only a class head or a declaration prefix. In particular, a leading
/// identifier alone does not establish a declaration: reject calls, macro
/// arguments, initializers, labels and preprocessor operands.
fn declaration(syms: &Interner, before: &[TokKind], after: &[TokKind]) -> bool {
    use Punct::{
        Colon, ColonColon, Equal, Greater, LBrace, LParen, LSquare, Less, RBrace, Semi, Star,
    };
    use TokKind::{Identifier as Id, Punct as P};
    let boundary = |prev: &[TokKind]| matches!(prev.last(), None | Some(P(Semi | LBrace | RBrace)));
    if let [prev @ .., Id(key)] = before
        && matches!(syms.as_str(*key), "class" | "struct")
    {
        return (boundary(prev) || matches!(prev.last(), Some(P(Greater | Punct::RParen))))
            && matches!(after, [Id(_), P(LBrace | Semi | Colon | Less), ..]);
    }
    // A friend function can have a class return type. Its declaration
    // starts at `friend`, so the annotation is inside the specifiers.
    if let [prev @ .., Id(key)] = before
        && syms.as_str(*key) == "friend"
    {
        return boundary(prev)
            && matches!(after, [Id(_), Id(_), P(LParen), P(Punct::RParen), P(Semi), ..]);
    }
    if !boundary(before) {
        return false;
    }
    let mut tail = after;
    for keyword in ["extern", "const"] {
        if let [Id(id), rest @ ..] = tail
            && syms.as_str(*id) == keyword
        {
            tail = rest;
        }
    }
    tail = tail.strip_prefix(&[P(ColonColon)]).unwrap_or(tail);
    let [Id(ty), remaining @ ..] = tail else { return false };
    let mut rest = remaining;
    if matches!(
        syms.as_str(*ty),
        "return" | "namespace" | "extern" | "using" | "goto" | "throw" | "new" | "delete"
    ) {
        return false;
    }
    while let [P(ColonColon), Id(_), next @ ..] = rest {
        rest = next;
    }
    if let [P(Less), Id(_), more @ ..] = rest {
        rest = more;
        while let [P(ColonColon), Id(_), next @ ..] = rest {
            rest = next;
        }
        let [P(Greater), more @ ..] = rest else { return false };
        rest = more;
    }
    if let [P(Star), more @ ..] = rest {
        // `x * y;` is also an expression. Require a function declarator.
        return matches!(more, [Id(_), P(LParen), ..]);
    }
    matches!(rest, [Id(_), P(LParen | Semi | LSquare | Equal), ..])
}

/// An annotation expansion that begins a parsed declaration is already
/// in a decl-specifier position. Use the source spelling for other tokens:
/// skipped declarations and macro operands may have no expansion at all.
fn positions(ast: &Ast, index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
    use TokKind::{Identifier as Id, Punct as P};
    let sm = index.sm;
    let syms = Interner::new();
    let operand = Id(syms.intern(name));
    let mut expanded: FxHashSet<_> = pp
        .exps()
        .iter()
        .filter(|e| index.syms.as_str(pp.def(e.def).def.name()) == name && e.name.is_file())
        .map(|e| e.name)
        .collect();
    let mut prefixes = FxHashSet::default();
    for (decl, ext) in ast.decl_extents.iter() {
        let kind = ast.decls.get(decl).kind();
        if !kind.is_function() && kind != DeclKind::Var {
            continue;
        }
        let start = sm.expansion_loc(ext.full.lo);
        if expanded.remove(&start)
            && let Some(site) = sm.offset_of(start)
        {
            prefixes.insert(site);
        }
    }
    let mut used = false;
    for file in collect_entered_files(pp) {
        if !may_spell(index, sm.text(file), name) {
            continue;
        }
        let mut lexer = Lexer::new(sm, &syms, file, sm.loc(file, 0), index.opts);
        lexer.set_keep_comments(false);
        lexer.set_record_comments(false);
        let mut code = Vec::new();
        let mut candidates = Vec::new();
        loop {
            let tok = lexer.next();
            if tok.is_eof() {
                break;
            }
            if tok.kind != P(Punct::Hash) || !tok.flags.contains(TokFlags::START_OF_LINE) {
                if tok.kind == operand {
                    let Some(site) = sm.offset_of(tok.span.lo) else { return false };
                    if prefixes.contains(&site) {
                        used = true;
                    } else {
                        candidates.push(code.len());
                    }
                }
                code.push(tok.kind);
                continue;
            }
            lexer.set_in_directive(true);
            let mut directive = Vec::new();
            loop {
                let token = lexer.next();
                if token.is_eof() || token.kind == TokKind::Eod {
                    break;
                }
                directive.push(token.kind);
            }
            lexer.set_in_directive(false);
            for (i, &kind) in directive.iter().enumerate() {
                if kind != operand {
                    continue;
                }
                match directive.as_slice() {
                    [Id(d), _] if i == 1 && syms.as_str(*d) == "ifndef" => {}
                    [Id(d), _, ..] if i == 1 && syms.as_str(*d) == "define" => {}
                    [Id(d), ..]
                        if syms.as_str(*d) == "define"
                            && matches!(&directive[..i], [.., Id(ns), Id(_), P(Punct::LBrace)] if syms.as_str(*ns) == "namespace")
                            && declaration(&syms, &directive[..i], &directive[i + 1..]) => {}
                    _ => return false,
                }
            }
        }
        if lexer.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error) {
            return false;
        }
        for i in candidates {
            if !declaration(&syms, &code[..i], &code[i + 1..]) {
                return false;
            }
            used = true;
        }
    }
    used
}

pub(super) fn receipt(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    hash: kiln_source::Loc,
    deps: &mut A6Deps,
) -> Option<()> {
    let (base, _) = index.sm.entry_bounds(hash)?;
    let arm = condition_stack(index.sm, pp, base, hash)
        .filter(|&arm| pp.cond(arm).outcome() != CondOutcome::Taken)
        .last()?;
    let chain = pp.cond(arm).opener().unwrap_or(arm);
    let target @ ArmTargetLookup::Target(_) = arms.arm_target(index.sm, pp, chain, arm) else {
        return None;
    };
    deps.insert_lookup(target);
    Some(())
}

pub(super) fn prove(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
) -> Option<A6Deps> {
    let definitions = index.defs_by_name.get(name)?;
    if definitions.iter().any(|d| {
        d.source != DefSource::File
            || d.def.is_function_like()
            || d.def.is_builtin()
            || replacement(index.sm, index.syms, d.def.body()) != Some(Annotation::Visibility)
    }) || macro_state_changes(pp, index.syms, name)
    {
        return None;
    }
    let mut deps = A6Deps::None;
    let mut dll = false;
    let syms = Interner::new();
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        if row.is_function_like() {
            return None;
        }
        let tokens = skipped_define_tokens(index, &syms, row, name)?;
        dll |= replacement(index.sm, &syms, tokens.into_iter().skip(3))? == Annotation::Dll;
        receipt(index, pp, arms, row.hash, &mut deps)?;
    }
    if !dll || !positions(ast, index, pp, name) {
        return None;
    }
    helpers(
        index,
        pp,
        arms,
        &mut deps,
        &["__attribute__", "visibility", "__declspec", "dllimport", "dllexport"],
    )?;
    Some(deps)
}

pub(super) fn helpers(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    deps: &mut A6Deps,
    parts: &[&str],
) -> Option<()> {
    let syms = Interner::new();
    for &part in parts {
        if index.defs_by_name.contains_key(part)
            || macro_state_changes(pp, index.syms, part)
            || definition_tests_operand(index, pp, part)
        {
            return None;
        }
        // System headers may carry a legacy empty __attribute__(x) shim.
        // Its exact skipped arm must stay excluded, too.
        for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(part)) {
            let tokens = skipped_define_tokens(index, &syms, row, part)?;
            if part != "__attribute__"
                || !row.is_function_like()
                || !matches!(&tokens[3..], [open, param, close] if open.kind == TokKind::Punct(Punct::LParen)
                    && matches!(param.kind, TokKind::Identifier(_)) && close.kind == TokKind::Punct(Punct::RParen))
            {
                return None;
            }
            receipt(index, pp, arms, row.hash, deps)?;
        }
    }
    Some(())
}

pub(super) fn close_aliases(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    arms: &CondArmMap,
    syms: &Interner,
    table: &mut NameTable,
    scratch: &SourceManager,
) {
    if pp.scope() != PpRecordScope::Full
        || !macro_neutrality_record_complete(pp)
        || table.all_unstable
    {
        return;
    }
    let mut index = None;
    for (&sym, entry) in &mut table.entries {
        if entry.is_open()
            && entry.has_alias_def
            && !entry.non_annotation_def
            && !entry.platform_def
            && !entry.has_undef
            && !entry.cmdline
            && !entry.defined_in_prefix
            && !table.pragma_pushed_or_popped.contains(&sym)
            && let Some(live) = &entry.live_first_canon
        {
            let name = syms.as_str(sym);
            let scope = index.get_or_insert_with(|| NeutralityIndex::new(ast, sm, pp));
            let proof = if live.func_like {
                super::deprecated_annotation::prove(scope, arms, name, Some(scratch))
            } else if annotation(syms, &live.tokens) == Some(Annotation::Visibility) {
                prove(ast, scope, pp, arms, name)
            } else {
                None
            };
            if let Some(deps @ (A6Deps::Known(_) | A6Deps::None)) = proof {
                entry.has_alias_def = false;
                entry.annotation_arms = deps.into_waiver().map(Box::new);
            }
        }
    }
}
