//! A one-argument deprecation annotation ([dcl.attr.deprecated]). Prove
//! the replacement *and* the actual arguments. Even a balanced attribute
//! body can leak tokens when a macro argument expands during substitution.

use kiln_ast::Ast;
use kiln_lex::{Interner, Punct, TokFlags, TokKind, Token};
use kiln_pp::{DefSource, MacroDef, PpRecord};
use kiln_source::{SourceManager, symbol::Symbol};

use super::compiler_call::skipped_define_tokens;
use super::export_annotation::{helpers, receipt};
use super::numeric_fallback::macro_state_changes;
use super::{A6Deps, CanonDef, CanonTok, CondArmMap, NeutralityIndex, export_annotation};

/// The standard spelling does not look like a call alias. Insist on
/// checking it too, including a parameter escaping after the attribute.
fn mentions_attribute(syms: &Interner, tokens: impl Iterator<Item = TokKind>) -> bool {
    use Punct::{LParen, LSquare};
    use TokKind::{Identifier as I, Punct as P};
    let mut previous = [TokKind::Unknown; 3];
    for token in tokens {
        if matches!(token, I(id) if syms.as_str(id) == "deprecated")
            && (matches!(previous, [_, P(LSquare), P(LSquare)])
                || matches!(previous, [_, I(id), P(LParen)] if syms.as_str(id) == "__declspec")
                || matches!(previous, [I(id), P(LParen), P(LParen)] if syms.as_str(id) == "__attribute__"))
        {
            return true;
        }
        previous = [previous[1], previous[2], token];
    }
    false
}

pub(super) fn candidate(syms: &Interner, def: &CanonDef) -> bool {
    def.func_like
        && mentions_attribute(
            syms,
            def.tokens.iter().map(|t| match t {
                CanonTok::Ident(id) => TokKind::Identifier(*id),
                CanonTok::Punct(p) => TokKind::Punct(*p),
                _ => TokKind::Unknown,
            }),
        )
}

pub(super) fn live_candidate(syms: &Interner, def: &MacroDef) -> bool {
    def.is_function_like() && mentions_attribute(syms, def.body().map(|t| t.kind))
}

/// With no skipped alternatives a direct deprecation annotation may
/// close without observed-arm credit. The full proof still checks for
/// helper exclusions and all direct and indirect uses.
pub(super) fn direct_candidate(index: &NeutralityIndex<'_>, name: &str) -> bool {
    !index.skipped_define_names.contains(name)
        && index.defs_by_name.get(name).is_some_and(|defs| {
            defs.iter().any(|d| !d.def.is_builtin() && live_candidate(index.syms, &d.def))
        })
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

pub(super) fn directive_ok(syms: &Interner, name: TokKind, directive: &[TokKind]) -> bool {
    use Punct::{Exclaim, LParen, RParen};
    use TokKind::{Identifier as I, Punct as P};
    let [I(head), tail @ ..] = directive else {
        return !directive.contains(&name);
    };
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

pub(super) fn site(syms: &Interner, before: &[TokKind], after: &[TokKind]) -> bool {
    let [TokKind::Punct(Punct::LParen), args @ ..] = after else {
        return false;
    };
    let n = args.iter().take_while(|t| matches!(t, TokKind::StringLit(_))).count();
    n != 0
        && args.get(n) == Some(&TokKind::Punct(Punct::RParen))
        && declaration(syms, before, &args[n + 1..])
}

pub(super) fn prove(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
    scratch: Option<&SourceManager>,
    external: &mut super::A5Deps,
) -> Option<A6Deps> {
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
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        if !row.is_function_like() {
            return None;
        }
        let tokens = skipped_define_tokens(index, &syms, row, name)?;
        let [open, param, close, rest @ ..] = &tokens[3..] else {
            return None;
        };
        let TokKind::Identifier(p) = param.kind else {
            return None;
        };
        if open.kind != TokKind::Punct(Punct::LParen)
            || open.has(TokFlags::LEADING_SPACE)
            || close.kind != TokKind::Punct(Punct::RParen)
        {
            return None;
        }
        nonempty |= replacement(&syms, p, rest.iter().copied())?;
        receipt(index, pp, arms, row.hash, &mut deps)?;
    }
    // A command-line replacement list has no directive in an entered
    // file. It can still supply an alias for a later invocation.
    if !nonempty
        || pp.defs().iter().any(|d| {
            d.source != DefSource::File
                && !d.def.is_builtin()
                && d.def.body().any(
                    |t| matches!(t.kind, TokKind::Identifier(id) if index.syms.as_str(id) == name),
                )
        })
        || pp
            .exps()
            .iter()
            .any(|e| !e.name.is_file() && index.syms.as_str(pp.def(e.def).def.name()) == name)
    {
        return None;
    }
    export_annotation::positions(
        ast,
        index,
        pp,
        name,
        arms,
        &mut deps,
        &mut export_annotation::Request {
            scratch,
            external,
            mode: export_annotation::Mode::Deprecated,
        },
    )
    .then_some(())?;
    helpers(index, pp, arms, &mut deps, &["__attribute__", "__declspec", "deprecated"])?;
    Some(deps)
}
