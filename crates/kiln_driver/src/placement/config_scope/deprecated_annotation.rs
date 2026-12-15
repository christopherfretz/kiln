//! A one-argument deprecation annotation ([dcl.attr.deprecated]). Prove
//! the replacement *and* the actual arguments. Even a balanced attribute
//! body can leak tokens when a macro argument expands during substitution.

use kiln_lex::{Interner, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{DefSource, MacroDef};
use kiln_source::{FileId, SourceManager, symbol::Symbol};

use super::compiler_call::{may_spell, skipped_define_tokens};
use super::export_annotation::{helpers, receipt};
use super::numeric_fallback::macro_state_changes;
use super::{A6Deps, CanonDef, CanonTok, CondArmMap, NeutralityIndex, collect_entered_files};

/// The standard spelling does not look like a call alias. Insist on
/// checking it too, including a parameter escaping after the attribute.
pub(super) fn candidate(syms: &Interner, def: &CanonDef) -> bool {
    def.func_like
        && def
            .tokens
            .iter()
            .any(|t| matches!(t, CanonTok::Ident(id) if syms.as_str(*id) == "deprecated"))
}

pub(super) fn live_candidate(syms: &Interner, def: &MacroDef) -> bool {
    def.is_function_like()
        && def
            .body()
            .any(|t| matches!(t.kind, TokKind::Identifier(id) if syms.as_str(id) == "deprecated"))
}

fn attribute(syms: &Interner, param: Symbol, tokens: &[CanonTok]) -> Option<bool> {
    use CanonTok::{Ident as I, Punct as P};
    use Punct::{LParen as L, LSquare as B, RParen as R, RSquare as E};
    if matches!(
        syms.as_str(param),
        "deprecated" | "__attribute__" | "__declspec" | "__VA_ARGS__" | "__VA_OPT__" | "defined"
    ) {
        return None;
    }
    let content = match tokens {
        [] => return Some(false),
        [P(B), P(B), body @ .., P(E), P(E)] => body,
        [I(head), P(L), P(L), body @ .., P(R), P(R)] if syms.as_str(*head) == "__attribute__" => {
            body
        }
        [I(head), P(L), body @ .., P(R)] if syms.as_str(*head) == "__declspec" => body,
        _ => return None,
    };
    matches!(content, [I(attr), P(L), I(message), P(R)]
        if syms.as_str(*attr) == "deprecated" && *message == param)
    .then_some(true)
}

pub(super) fn recognized(syms: &Interner, def: &CanonDef) -> bool {
    def.func_like
        && !def.variadic
        && matches!(&def.params[..], [p] if attribute(syms, *p, &def.tokens).is_some())
}

fn replacement(
    syms: &Interner,
    param: Symbol,
    tokens: impl Iterator<Item = Token>,
) -> Option<bool> {
    let body = tokens
        .map(|t| match t.kind {
            TokKind::Identifier(id) => Some(CanonTok::Ident(id)),
            TokKind::Punct(p) => Some(CanonTok::Punct(p)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    attribute(syms, param, &body)
}

fn directive_ok(syms: &Interner, name: TokKind, directive: &[TokKind]) -> bool {
    use Punct::{Exclaim, LParen, RParen};
    use TokKind::{Identifier as I, Punct as P};
    let [I(head), tail @ ..] = directive else { return !directive.contains(&name) };
    if !tail.contains(&name) {
        return true;
    }
    match (syms.as_str(*head), tail) {
        ("define", [n, rest @ ..]) => *n == name && !rest.contains(&name),
        ("ifndef" | "ifdef", [n]) => *n == name,
        ("if" | "elif", body) => {
            let body = body.strip_prefix(&[P(Exclaim)]).unwrap_or(body);
            matches!(body, [I(d), P(LParen), n, P(RParen)] | [I(d), n] if syms.as_str(*d) == "defined" && *n == name)
        }
        _ => false,
    }
}

/// A conservative declaration grammar deliberately shared by live and
/// skipped code. In particular a call argument, label, initializer or
/// expression statement is not a declaration prefix.
fn declaration(syms: &Interner, before: &[TokKind], after: &[TokKind]) -> bool {
    use Punct::{Colon, Equal, LBrace, LParen, RBrace, Semi};
    use TokKind::{Identifier as I, Punct as P};
    let boundary = |prev: &[TokKind]| matches!(prev.last(), None | Some(P(Semi | LBrace | RBrace)));
    if let [prev @ .., I(key)] = before
        && matches!(syms.as_str(*key), "class" | "struct")
    {
        return boundary(prev) && matches!(after, [I(_), P(LBrace | Semi | Colon), ..]);
    }
    if !boundary(before) {
        return false;
    }
    let mut tail = after;
    while let [I(spec), rest @ ..] = tail
        && matches!(syms.as_str(*spec), "constexpr" | "inline" | "static" | "extern" | "const")
    {
        tail = rest;
    }
    matches!(tail, [I(ty), I(_), P(LParen | Equal | Semi), ..]
        if matches!(syms.as_str(*ty), "void" | "bool" | "int" | "char" | "long" | "short" | "float" | "double" | "auto"))
}

fn site(syms: &Interner, before: &[TokKind], after: &[TokKind]) -> bool {
    let [TokKind::Punct(Punct::LParen), args @ ..] = after else { return false };
    let n = args.iter().take_while(|t| matches!(t, TokKind::StringLit(_))).count();
    n != 0
        && args.get(n) == Some(&TokKind::Punct(Punct::RParen))
        && declaration(syms, before, &args[n + 1..])
}

/// Directives interrupt an invocation. Check every source occurrence,
/// including unexpanded names, with no AST shortcut over macro arguments.
fn file_sites(
    index: &NeutralityIndex<'_>,
    sm: &SourceManager,
    file: FileId,
    name: &str,
) -> Option<bool> {
    if !may_spell(index, sm.text(file), name) {
        return Some(false);
    }
    let syms = Interner::new();
    let operand = TokKind::Identifier(syms.intern(name));
    let mut lexer = Lexer::new(sm, &syms, file, sm.loc(file, 0), index.opts);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);
    let mut code = Vec::new();
    let mut used = false;
    let mut depth = 0u32;
    let mut positions = Vec::new();
    loop {
        let tok = lexer.next();
        if tok.is_eof()
            || tok.kind == TokKind::Punct(Punct::Hash) && tok.has(TokFlags::START_OF_LINE)
        {
            for i in positions.drain(..) {
                if !site(&syms, &code[..i], &code[i + 1..]) {
                    return None;
                }
                used = true;
            }
            code.clear();
            if tok.is_eof() {
                break;
            }
            lexer.set_in_directive(true);
            let mut directive = Vec::new();
            loop {
                let t = lexer.next();
                if t.is_eof() || t.kind == TokKind::Eod {
                    break;
                }
                directive.push(t.kind);
            }
            lexer.set_in_directive(false);
            if !directive_ok(&syms, operand, &directive) {
                return None;
            }
            continue;
        }
        if tok.kind == operand {
            if depth != 0 {
                return None;
            }
            positions.push(code.len());
        }
        match tok.kind {
            TokKind::Punct(Punct::LParen | Punct::LSquare) => depth += 1,
            TokKind::Punct(Punct::RParen | Punct::RSquare) => depth = depth.saturating_sub(1),
            TokKind::StringLit(_) => {
                if !sm.span_text(tok.span).is_some_and(|v| v.starts_with('"') && v.ends_with('"')) {
                    code.push(TokKind::Unknown);
                    continue;
                }
            }
            _ => {}
        }
        code.push(tok.kind);
    }
    (!lexer.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error)).then_some(used)
}

pub(super) fn prove(
    index: &NeutralityIndex<'_>,
    arms: &CondArmMap,
    name: &str,
    scratch: Option<&SourceManager>,
) -> Option<A6Deps> {
    let pp = index.pp;
    if macro_state_changes(pp, index.syms, name) {
        return None;
    }
    let mut nonempty = false;
    for d in index.defs_by_name.get(name)? {
        if d.source != DefSource::File
            || d.def.is_builtin()
            || !d.def.is_function_like()
            || d.def.is_variadic()
        {
            return None;
        }
        let [p] = d.def.params() else { return None };
        nonempty |= replacement(index.syms, *p, d.def.body())?;
    }
    let syms = Interner::new();
    let mut deps = A6Deps::None;
    for row in index.skipped_defines.get(name).into_iter().flatten() {
        if !row.is_function_like() {
            return None;
        }
        let tokens = skipped_define_tokens(index, &syms, row, name)?;
        let [open, param, close, rest @ ..] = &tokens[3..] else { return None };
        let TokKind::Identifier(p) = param.kind else { return None };
        if open.kind != TokKind::Punct(Punct::LParen)
            || open.has(TokFlags::LEADING_SPACE)
            || close.kind != TokKind::Punct(Punct::RParen)
        {
            return None;
        }
        nonempty |= replacement(&syms, p, rest.iter().copied())?;
        receipt(index, pp, arms, row.hash, &mut deps)?;
    }
    if !nonempty
        || pp
            .exps()
            .iter()
            .any(|e| !e.name.is_file() && index.syms.as_str(pp.def(e.def).def.name()) == name)
    {
        return None;
    }
    let mut used = false;
    for file in collect_entered_files(pp) {
        used |= file_sites(index, index.sm, file, name)?;
    }
    if let Some(sm) = scratch {
        for file in sm.file_ids() {
            file_sites(index, sm, file, name)?;
        }
    }
    if !used {
        return None;
    }
    helpers(index, pp, arms, &mut deps, &["__attribute__", "__declspec", "deprecated"])?;
    Some(deps)
}
