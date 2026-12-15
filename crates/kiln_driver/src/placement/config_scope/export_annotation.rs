//! Narrow object-like attribute and export annotations. An open annotation or
//! open attribute operand still needs A5: excluding a skipped platform arm
//! cannot exclude a command-line override.

use std::collections::BTreeSet;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_lex::{Interner, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{CondKind, CondOutcome, Conditional, DefSource, IncOutcome, PpRecord, PpRecordScope};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use super::annotation_uses::Uses;
use super::compiler_call::{definition_tests_operand, may_spell, skipped_define_tokens};
use super::numeric_fallback::{macro_state_changes, range_tokens};
use super::{
    A6Deps, ArmTargetLookup, CanonDef, CanonTok, CondArmMap, NameTable, NeutralityIndex,
    condition_stack, macro_neutrality_record_complete,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Annotation {
    Empty,
    Visibility,
    Dll,
    Attribute,
    Declspec,
}

fn strip_gnu_underscores(s: &str) -> &str {
    s.strip_prefix("__").and_then(|rest| rest.strip_suffix("__")).unwrap_or(s)
}

fn is_safe_gnu_attr_name(s: &str) -> bool {
    matches!(
        strip_gnu_underscores(s),
        "noinline"
            | "noreturn"
            | "malloc"
            | "pure"
            | "const"
            | "cold"
            | "hot"
            | "used"
            | "unused"
            | "minsize"
            | "nodebug"
            | "returns_nonnull"
            | "always_inline"
            | "flatten"
            | "deprecated"
            | "nothrow"
            | "warn_unused_result"
            | "optnone"
    )
}

fn is_safe_declspec_name(s: &str) -> bool {
    matches!(
        s,
        "noinline"
            | "noreturn"
            | "restrict"
            | "noalias"
            | "nothrow"
            | "novtable"
            | "empty_bases"
            | "selectany"
            | "deprecated"
    )
}

fn annotation(syms: &Interner, body: &[CanonTok]) -> Option<Annotation> {
    use CanonTok::{Ident, Other, Punct as P};
    use Punct::{ColonColon as CC, LParen as L, LSquare as LS, RParen as R, RSquare as RS};
    match body {
        [] => Some(Annotation::Empty),
        [Ident(head), P(L), Ident(arg), P(R)] if syms.as_str(*head) == "__declspec" => {
            let arg = syms.as_str(*arg);
            if matches!(arg, "dllimport" | "dllexport") {
                Some(Annotation::Dll)
            } else if is_safe_declspec_name(arg) {
                Some(Annotation::Declspec)
            } else {
                None
            }
        }
        [Ident(head), P(L), P(L), Ident(attr), P(R), P(R)]
            if syms.as_str(*head) == "__attribute__"
                && is_safe_gnu_attr_name(syms.as_str(*attr)) =>
        {
            Some(Annotation::Attribute)
        }
        [Ident(head), P(L), P(L), Ident(attr), P(L), Other(value), P(R), P(R), P(R)]
            if syms.as_str(*head) == "__attribute__" =>
        {
            let attr = syms.as_str(*attr);
            if attr == "visibility" && value == "\"default\"" {
                Some(Annotation::Visibility)
            } else if strip_gnu_underscores(attr) == "visibility"
                && matches!(value.as_str(), "\"default\"" | "\"hidden\"")
            {
                Some(Annotation::Attribute)
            } else {
                None
            }
        }
        [P(LS), P(LS), Ident(attr), P(RS), P(RS)]
            if matches!(
                syms.as_str(*attr),
                "noreturn" | "nodiscard" | "maybe_unused" | "deprecated"
            ) =>
        {
            Some(Annotation::Attribute)
        }
        [P(LS), P(LS), Ident(ns), P(CC), Ident(attr), P(RS), P(RS)]
            if syms.as_str(*ns) == "gnu" && is_safe_gnu_attr_name(syms.as_str(*attr)) =>
        {
            Some(Annotation::Attribute)
        }
        [P(LS), P(LS), Ident(ns), P(CC), Ident(attr), P(L), Other(value), P(R), P(RS), P(RS)]
            if syms.as_str(*ns) == "gnu"
                && strip_gnu_underscores(syms.as_str(*attr)) == "visibility"
                && matches!(value.as_str(), "\"default\"" | "\"hidden\"") =>
        {
            Some(Annotation::Attribute)
        }
        _ => None,
    }
}

pub(super) fn recognized(syms: &Interner, def: &CanonDef) -> bool {
    !def.func_like && annotation(syms, &def.tokens).is_some()
}

fn replacement_with_parts(
    sm: &SourceManager,
    syms: &Interner,
    tokens: impl Iterator<Item = Token>,
    parts: &mut BTreeSet<String>,
) -> Option<Annotation> {
    let body = tokens
        .map(|t| match t.kind {
            TokKind::Identifier(sym) => Some(CanonTok::Ident(sym)),
            TokKind::Punct(p) => Some(CanonTok::Punct(p)),
            TokKind::StringLit(_) => Some(CanonTok::Other(sm.span_text(t.span)?.to_owned())),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let kind = annotation(syms, &body)?;
    for tok in &body {
        if let CanonTok::Ident(sym) = tok {
            parts.insert(syms.as_str(*sym).to_owned());
        }
    }
    Some(kind)
}

fn cond_mentions(index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
    let syms = Interner::new();
    let target = TokKind::Identifier(syms.intern(name));
    pp.conds().iter().any(|row| {
        if matches!(row.kind(), CondKind::Else | CondKind::Endif) {
            return false;
        }
        let Some(text) = index.sm.span_text(row.condition()) else {
            return true;
        };
        if !may_spell(index, text, name) {
            return false;
        }
        let Some(tokens) = range_tokens(index.sm, &syms, index.opts, row.cond, row.end, true)
        else {
            return true;
        };
        tokens.iter().any(|t| t.kind == target)
    })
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
        return (boundary(prev) || matches!(prev.last(), Some(P(Greater))))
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

fn is_decl_spec_keyword(s: &str) -> bool {
    matches!(
        s,
        "static"
            | "extern"
            | "inline"
            | "virtual"
            | "friend"
            | "constexpr"
            | "consteval"
            | "constinit"
            | "mutable"
            | "thread_local"
            | "explicit"
            | "const"
            | "volatile"
            | "register"
    )
}

fn is_builtin_type_keyword(s: &str) -> bool {
    matches!(
        s,
        "void"
            | "bool"
            | "char"
            | "wchar_t"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "short"
            | "int"
            | "long"
            | "signed"
            | "unsigned"
            | "float"
            | "double"
            | "auto"
    )
}

fn is_non_decl_head_keyword(s: &str) -> bool {
    matches!(
        s,
        "return"
            | "namespace"
            | "using"
            | "goto"
            | "throw"
            | "new"
            | "delete"
            | "if"
            | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "default"
            | "break"
            | "continue"
            | "try"
            | "catch"
            | "sizeof"
            | "alignof"
            | "decltype"
            | "static_assert"
            | "co_return"
            | "co_yield"
            | "co_await"
    )
}

fn is_known_attr_macro(index: &NeutralityIndex<'_>, name: &str) -> bool {
    let Some(defs) = index.defs_by_name.get(name) else { return false };
    !defs.is_empty()
        && defs.iter().all(|d| {
            let mut parts = BTreeSet::new();
            d.source == DefSource::File
                && !d.def.is_function_like()
                && !d.def.is_builtin()
                && replacement_with_parts(index.sm, index.syms, d.def.body(), &mut parts).is_some()
        })
}

fn is_general_boundary(syms: &Interner, prev: &[TokKind]) -> bool {
    use Punct::{Colon, Greater, LBrace, Less, RBrace, Semi};
    use TokKind::{Identifier as Id, Punct as P};
    match prev {
        [] | [.., P(Semi | LBrace | RBrace)] => true,
        [rest @ .., Id(access), P(Colon)]
            if matches!(syms.as_str(*access), "public" | "private" | "protected") =>
        {
            matches!(rest.last(), None | Some(P(Semi | LBrace | RBrace)))
        }
        [.., P(Greater)] => {
            // Accept a `template <...>` header ending at `>`.
            let mut depth = 0usize;
            for i in (0..prev.len()).rev() {
                match prev[i] {
                    P(Greater) => depth += 1,
                    P(Less) => {
                        depth -= 1;
                        if depth == 0 {
                            return i > 0
                                && matches!(prev[i - 1], Id(t) if syms.as_str(t) == "template")
                                && is_general_boundary(syms, &prev[..i - 1]);
                        }
                    }
                    _ => {}
                }
            }
            false
        }
        _ => false,
    }
}

fn strip_trailing_cxx_attr(prev: &[TokKind]) -> Option<&[TokKind]> {
    use Punct::{LSquare, RSquare};
    use TokKind::Punct as P;
    let [.., P(RSquare), P(RSquare)] = prev else { return None };
    let mut depth = 0usize;
    for i in (0..prev.len()).rev() {
        match prev[i] {
            P(RSquare) => depth += 1,
            P(LSquare) => {
                depth -= 1;
                if depth == 0 {
                    return (prev.get(i + 1) == Some(&P(LSquare))).then(|| &prev[..i]);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_leading_cxx_attr(after: &[TokKind]) -> Option<&[TokKind]> {
    use Punct::{LSquare, RSquare};
    use TokKind::Punct as P;
    let [P(LSquare), P(LSquare), ..] = after else { return None };
    let mut depth = 0usize;
    for (i, &tok) in after.iter().enumerate() {
        match tok {
            P(LSquare) => depth += 1,
            P(RSquare) => {
                depth -= 1;
                if depth == 0 {
                    return (i > 0 && after[i - 1] == P(RSquare)).then(|| &after[i + 1..]);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_trailing_gnu_attr<'t>(syms: &Interner, prev: &'t [TokKind]) -> Option<&'t [TokKind]> {
    use Punct::{LParen, RParen};
    use TokKind::{Identifier as Id, Punct as P};
    let [.., P(RParen)] = prev else { return None };
    let mut depth = 0usize;
    for i in (0..prev.len()).rev() {
        match prev[i] {
            P(RParen) => depth += 1,
            P(LParen) => {
                depth -= 1;
                if depth == 0 {
                    return (i > 0
                        && matches!(
                            prev[i - 1],
                            Id(h) if matches!(syms.as_str(h), "__attribute__" | "__declspec")
                        ))
                    .then(|| &prev[..i - 1]);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_leading_gnu_attr<'t>(syms: &Interner, after: &'t [TokKind]) -> Option<&'t [TokKind]> {
    use Punct::{LParen, RParen};
    use TokKind::{Identifier as Id, Punct as P};
    let [Id(h), P(LParen), ..] = after else { return None };
    if !matches!(syms.as_str(*h), "__attribute__" | "__declspec") {
        return None;
    }
    let mut depth = 0usize;
    for (i, &tok) in after[1..].iter().enumerate() {
        match tok {
            P(LParen) => depth += 1,
            P(RParen) => {
                depth -= 1;
                if depth == 0 {
                    return Some(&after[i + 2..]);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_preceding_specs<'t>(
    syms: &Interner,
    index: &NeutralityIndex<'_>,
    mut prev: &'t [TokKind],
) -> &'t [TokKind] {
    loop {
        if let Some(rest) = strip_trailing_cxx_attr(prev) {
            prev = rest;
            continue;
        }
        if let Some(rest) = strip_trailing_gnu_attr(syms, prev) {
            prev = rest;
            continue;
        }
        if let [rest @ .., TokKind::Identifier(id)] = prev {
            let s = syms.as_str(*id);
            if is_decl_spec_keyword(s) || is_known_attr_macro(index, s) {
                prev = rest;
                continue;
            }
        }
        return prev;
    }
}

fn skip_angle_group(tokens: &[TokKind]) -> Option<&[TokKind]> {
    use Punct::{Greater, Less};
    use TokKind::Punct as P;
    let [P(Less), ..] = tokens else { return None };
    let mut depth = 0usize;
    for (i, &tok) in tokens.iter().enumerate() {
        match tok {
            P(Less) => depth += 1,
            P(Greater) => {
                depth -= 1;
                if depth == 0 {
                    return Some(&tokens[i + 1..]);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_macro_name(index: &NeutralityIndex<'_>, name: &str) -> bool {
    index.defs_by_name.contains_key(name)
        || index.skipped_define_names.contains(name)
        || index.push_pop_names.contains(name)
}

fn looks_like_fn_declarator_head(
    syms: &Interner,
    index: &NeutralityIndex<'_>,
    outer: &[TokKind],
) -> bool {
    use Punct::{Amp, AmpAmp, ColonColon, Greater, RSquare, Star, Tilde};
    use TokKind::{Identifier as Id, Punct as P};
    let (fn_name, before_name) = match outer {
        [rest @ .., Id(name)] => (*name, rest),
        _ => return false,
    };
    let fn_str = syms.as_str(fn_name);
    if is_macro_name(index, fn_str) || is_non_decl_head_keyword(fn_str) {
        return false;
    }
    let mut head = before_name;
    if let [rest @ .., P(Tilde)] = head {
        head = rest;
    }
    while let [rest @ .., Id(_), P(ColonColon)] = head {
        head = rest;
    }
    if let [rest @ .., P(ColonColon)] = head {
        head = rest;
    }
    match head.last() {
        Some(Id(ty)) => !is_non_decl_head_keyword(syms.as_str(*ty)),
        Some(P(Star | Amp | AmpAmp | Greater | RSquare)) => true,
        _ => false,
    }
}

/// Checks whether a general non-DLL attribute macro sits in a valid declaration
/// prefix, class-head, post-declarator, or parameter-list attribute position.
/// Rejects macro arguments, paste/stringify operands, expressions, initializers,
/// and declarator-name slots (such as `int M;`).
#[allow(clippy::too_many_lines)]
fn general_position(
    syms: &Interner,
    index: &NeutralityIndex<'_>,
    before: &[TokKind],
    after: &[TokKind],
    parens: Option<usize>,
) -> bool {
    use Punct::{
        Amp, AmpAmp, Colon, Comma, Equal, LBrace, LParen, LSquare, Less, RBrace, RParen, Semi,
    };
    use TokKind::{Identifier as Id, Punct as P};

    // 1. Inside parentheses: accept ONLY function parameter-list attributes
    //    (at depth 1) where the enclosing `(` belongs to a non-macro function
    //    declarator with a return type.
    if parens != Some(0) {
        if parens != Some(1) {
            return false;
        }
        let mut depth = 0usize;
        let mut lparen_idx = None;
        for i in (0..before.len()).rev() {
            match before[i] {
                P(RParen) => depth += 1,
                P(LParen) => {
                    if depth == 0 {
                        lparen_idx = Some(i);
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        let Some(lp) = lparen_idx else { return false };
        if !looks_like_fn_declarator_head(syms, index, &before[..lp]) {
            return false;
        }
        let param_before = &before[lp + 1..];
        let after_comma_or_start =
            |slice: &[TokKind]| matches!(slice.last(), None | Some(P(Comma)));
        let stripped_pb = strip_preceding_specs(syms, index, param_before);
        if after_comma_or_start(stripped_pb) {
            return general_decl_tail(syms, index, after, true);
        }
        if matches!(after, [P(Comma | RParen | Equal), ..]) {
            let item = match param_before.iter().rposition(|t| *t == P(Comma)) {
                Some(idx) => &param_before[idx + 1..],
                None => param_before,
            };
            return post_declarator_var(syms, index, item);
        }
        return false;
    }

    // 2. Class/struct/union head: `class M Foo { ... };` / `struct M Bar;`.
    if let [prev @ .., Id(key)] = before
        && matches!(syms.as_str(*key), "class" | "struct" | "union")
    {
        let prev = strip_preceding_specs(syms, index, prev);
        return is_general_boundary(syms, prev)
            && matches!(after, [Id(_), P(LBrace | Semi | Colon | Less), ..]);
    }

    // 3. Declaration prefix (including after `static`/`extern`/`inline`/
    //    `virtual`/`friend`/`[[...]]`/another attribute macro/`template<...>`/`public:`).
    let stripped_before = strip_preceding_specs(syms, index, before);
    if is_general_boundary(syms, stripped_before) && general_decl_tail(syms, index, after, false) {
        return true;
    }

    // 4. Post-declarator function attribute: `void f() M;` / `void f() const M {}`.
    if matches!(
        after,
        [P(Semi | LBrace | Comma | Equal) | Id(_), ..] | [P(LSquare), P(LSquare), ..]
    ) {
        let mut fn_before = before;
        loop {
            if let Some(rest) = strip_trailing_cxx_attr(fn_before) {
                fn_before = rest;
                continue;
            }
            if let Some(rest) = strip_trailing_gnu_attr(syms, fn_before) {
                fn_before = rest;
                continue;
            }
            match fn_before {
                [rest @ .., Id(q)]
                    if matches!(
                        syms.as_str(*q),
                        "const" | "volatile" | "noexcept" | "override" | "final"
                    ) || is_known_attr_macro(index, syms.as_str(*q)) =>
                {
                    fn_before = rest;
                }
                [rest @ .., P(Amp | AmpAmp)] => fn_before = rest,
                _ => break,
            }
        }
        if matches!(fn_before.last(), Some(P(RParen))) {
            let mut depth = 0usize;
            for i in (0..fn_before.len()).rev() {
                match fn_before[i] {
                    P(RParen) => depth += 1,
                    P(LParen) => {
                        depth -= 1;
                        if depth == 0 {
                            let valid_after = matches!(
                                after,
                                [P(Semi | LBrace | Comma | Equal), ..]
                                    | [P(LSquare), P(LSquare), ..]
                            ) || matches!(
                                after,
                                [Id(q), ..]
                                    if matches!(
                                        syms.as_str(*q),
                                        "const" | "volatile" | "noexcept" | "override" | "final"
                                    ) || is_known_attr_macro(index, syms.as_str(*q))
                            );
                            if valid_after
                                && looks_like_fn_declarator_head(syms, index, &fn_before[..i])
                            {
                                return true;
                            }
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // 5. Post-declarator variable/member attribute: `int x M;` / `int arr[4] M = {};`.
    if matches!(after, [P(Semi | Equal | Comma), ..]) {
        let frag_start = before
            .iter()
            .rposition(|t| matches!(t, P(Semi | LBrace | RBrace)))
            .map_or(0, |idx| idx + 1);
        let mut frag = &before[frag_start..];
        if let [Id(access), P(Colon), rest @ ..] = frag
            && matches!(syms.as_str(*access), "public" | "private" | "protected")
        {
            frag = rest;
        }
        if post_declarator_var(syms, index, frag) {
            return true;
        }
    }

    false
}

fn general_decl_tail(
    syms: &Interner,
    index: &NeutralityIndex<'_>,
    mut tail: &[TokKind],
    in_param: bool,
) -> bool {
    use Punct::{
        Amp, AmpAmp, ColonColon, Comma, Equal, LBrace, LParen, LSquare, RParen, Semi, Star,
    };
    use TokKind::{Identifier as Id, Punct as P};

    loop {
        if let Some(rest) = strip_leading_cxx_attr(tail) {
            tail = rest;
            continue;
        }
        if let Some(rest) = strip_leading_gnu_attr(syms, tail) {
            tail = rest;
            continue;
        }
        if let [Id(id), rest @ ..] = tail {
            let s = syms.as_str(*id);
            if is_decl_spec_keyword(s)
                || matches!(s, "struct" | "class" | "union" | "enum" | "typename")
                || is_known_attr_macro(index, s)
            {
                tail = rest;
                continue;
            }
        }
        break;
    }

    tail = tail.strip_prefix(&[P(ColonColon)]).unwrap_or(tail);
    let [Id(ty), remaining @ ..] = tail else { return false };
    let mut rest = remaining;
    let ty_str = syms.as_str(*ty);
    if is_non_decl_head_keyword(ty_str) {
        return false;
    }
    if is_builtin_type_keyword(ty_str) {
        while let [Id(next_ty), more @ ..] = rest
            && (is_builtin_type_keyword(syms.as_str(*next_ty))
                || matches!(syms.as_str(*next_ty), "const" | "volatile"))
        {
            rest = more;
        }
    } else {
        while let [P(ColonColon), Id(_), more @ ..] = rest {
            rest = more;
        }
        if let Some(more) = skip_angle_group(rest) {
            rest = more;
            while let [P(ColonColon), Id(_), more @ ..] = rest {
                rest = more;
            }
        }
    }

    let mut saw_star = false;
    loop {
        match rest {
            [Id(q), more @ ..] if matches!(syms.as_str(*q), "const" | "volatile" | "restrict") => {
                rest = more;
            }
            [P(Star), more @ ..] => {
                saw_star = true;
                rest = more;
            }
            [P(Amp | AmpAmp), more @ ..] => rest = more,
            _ => break,
        }
    }

    while let [Id(_), P(ColonColon), more @ ..] = rest {
        rest = more;
    }

    if in_param {
        return matches!(rest, [Id(_), P(Comma | RParen | Equal | LSquare), ..])
            || matches!(rest, [P(Comma | RParen), ..]);
    }
    if saw_star && !is_builtin_type_keyword(ty_str) {
        return matches!(rest, [Id(_), P(LParen), ..]);
    }
    matches!(rest, [Id(_), P(LParen | Semi | LSquare | Equal | LBrace), ..])
        || matches!(rest, [Id(op), ..] if syms.as_str(*op) == "operator")
}

fn post_declarator_var(syms: &Interner, index: &NeutralityIndex<'_>, mut frag: &[TokKind]) -> bool {
    use Punct::{Amp, AmpAmp, ColonColon, LSquare, RSquare, Star};
    use TokKind::{Identifier as Id, Punct as P};
    while matches!(frag.last(), Some(P(RSquare))) {
        let mut depth = 0usize;
        let mut found = None;
        for i in (0..frag.len()).rev() {
            match frag[i] {
                P(RSquare) => depth += 1,
                P(LSquare) => {
                    depth -= 1;
                    if depth == 0 {
                        found = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(ls) = found else { return false };
        frag = &frag[..ls];
    }
    let [head_slice @ .., Id(var)] = frag else { return false };
    let mut head = head_slice;
    if is_non_decl_head_keyword(syms.as_str(*var)) {
        return false;
    }
    loop {
        if let Some(rest) = strip_leading_cxx_attr(head) {
            head = rest;
            continue;
        }
        if let Some(rest) = strip_leading_gnu_attr(syms, head) {
            head = rest;
            continue;
        }
        if let [Id(id), rest @ ..] = head {
            let s = syms.as_str(*id);
            if is_decl_spec_keyword(s)
                || matches!(s, "struct" | "class" | "union" | "enum" | "typename")
                || is_known_attr_macro(index, s)
            {
                head = rest;
                continue;
            }
        }
        break;
    }
    head = head.strip_prefix(&[P(ColonColon)]).unwrap_or(head);
    let [Id(ty), remaining @ ..] = head else { return false };
    let mut rest = remaining;
    let ty_str = syms.as_str(*ty);
    if is_non_decl_head_keyword(ty_str) {
        return false;
    }
    let builtin = is_builtin_type_keyword(ty_str);
    if builtin {
        while let [Id(next_ty), more @ ..] = rest
            && (is_builtin_type_keyword(syms.as_str(*next_ty))
                || matches!(syms.as_str(*next_ty), "const" | "volatile"))
        {
            rest = more;
        }
    } else {
        while let [P(ColonColon), Id(_), more @ ..] = rest {
            rest = more;
        }
        if let Some(more) = skip_angle_group(rest) {
            rest = more;
            while let [P(ColonColon), Id(_), more @ ..] = rest {
                rest = more;
            }
        }
    }
    loop {
        match rest {
            [Id(q), more @ ..] if matches!(syms.as_str(*q), "const" | "volatile") => rest = more,
            [P(Star), more @ ..] if builtin => rest = more,
            [P(Amp | AmpAmp), more @ ..] => rest = more,
            _ => break,
        }
    }
    rest.is_empty()
}

/// A directive ends the current declaration fragment. Only the fact that
/// we are at a boundary and the enclosing parentheses survive it.
#[derive(Clone, Copy)]
struct Context {
    parens: Option<usize>,
    boundary: bool,
}

impl Context {
    fn token(&mut self, kind: TokKind) {
        use TokKind::Punct as P;
        match kind {
            P(Punct::LParen) => self.parens = self.parens.map(|n| n + 1),
            P(Punct::RParen) => self.parens = self.parens.and_then(|n| n.checked_sub(1)),
            _ => {}
        }
        self.boundary = matches!(kind, P(Punct::Semi | Punct::LBrace | Punct::RBrace));
    }
}

/// Inspect skipped operands too, but never splice their tokens or
/// parenthesis depth into the live stream. Each sibling starts with the
/// opener's context. Only a taken sibling can change the state at #endif,
/// and a boundary survives `#endif` only if every arm exits at depth 0 at a
/// boundary.
struct Branch {
    incoming: Context,
    taken: Option<Context>,
    active: bool,
    all_boundaries: bool,
    has_else: bool,
}

fn switch_arm(stack: &mut Vec<Branch>, context: &mut Context, row: &Conditional) -> bool {
    let active = row.outcome() == CondOutcome::Taken;
    if row.kind().is_opener() {
        stack.push(Branch {
            incoming: *context,
            taken: None,
            active,
            all_boundaries: true,
            has_else: false,
        });
    } else {
        let Some(branch) = stack.last_mut() else { return false };
        branch.all_boundaries &= context.boundary && context.parens == Some(0);
        if branch.active {
            branch.taken = Some(*context);
        }
        *context = branch.incoming;
        if row.kind() == CondKind::Endif {
            *context = branch.taken.unwrap_or(*context);
            context.boundary = branch.all_boundaries
                && (branch.has_else
                    || (branch.incoming.boundary && branch.incoming.parens == Some(0)));
            stack.pop();
        } else {
            branch.has_else = row.kind() == CondKind::Else;
            branch.active = active;
        }
    }
    true
}

fn directive_positions(syms: &Interner, directive: &[TokKind], operand: TokKind) -> bool {
    use TokKind::{Identifier as Id, Punct as P};
    let mut context = Context { parens: Some(0), boundary: true };
    for (i, &kind) in directive.iter().enumerate() {
        if kind == operand {
            match directive {
                [Id(d), _] if i == 1 && syms.as_str(*d) == "ifndef" => {}
                [Id(d), _, ..] if i == 1 && syms.as_str(*d) == "define" => {}
                [Id(d), ..]
                    if syms.as_str(*d) == "define"
                        && context.parens == Some(0)
                        && matches!(
                            &directive[..i],
                            [.., Id(ns), Id(_), P(Punct::LBrace)] if syms.as_str(*ns) == "namespace"
                        )
                        && declaration(syms, &directive[..i], &directive[i + 1..]) => {}
                _ => return false,
            }
        }
        context.token(kind);
    }
    true
}

fn is_object_like_wrapper(index: &NeutralityIndex<'_>, pp: &PpRecord, wrapper: &str) -> bool {
    if macro_state_changes(pp, index.syms, wrapper) {
        return false;
    }
    if let Some(defs) = index.defs_by_name.get(wrapper)
        && defs.iter().any(|d| d.source != DefSource::File || d.def.is_function_like())
    {
        return false;
    }
    if pp.skipped_macros().iter().any(|row| row.name() == Some(wrapper) && row.is_function_like()) {
        return false;
    }
    true
}

fn general_directive_positions(
    syms: &Interner,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    directive: &[TokKind],
    operand: TokKind,
    wrappers: &FxHashSet<TokKind>,
) -> bool {
    use TokKind::{Identifier as Id, Punct as P};
    let mut context = Context { parens: Some(0), boundary: true };
    for (i, &kind) in directive.iter().enumerate() {
        if kind == operand {
            match directive {
                [Id(d), _]
                    if i == 1
                        && matches!(
                            syms.as_str(*d),
                            "ifdef" | "ifndef" | "elifdef" | "elifndef"
                        ) => {}
                [Id(d), ..]
                    if matches!(syms.as_str(*d), "if" | "elif")
                        && (matches!(
                            &directive[..i],
                            [.., Id(op)] if syms.as_str(*op) == "defined"
                        ) || (matches!(
                            &directive[..i],
                            [.., Id(op), P(Punct::LParen)] if syms.as_str(*op) == "defined"
                        ) && directive.get(i + 1) == Some(&P(Punct::RParen)))) => {}
                [Id(d), _, ..] if i == 1 && syms.as_str(*d) == "define" => {}
                [Id(d), Id(wrapper), ..] if syms.as_str(*d) == "define" => {
                    if context.parens != Some(0)
                        || directive.iter().any(|t| matches!(t, P(Punct::Hash | Punct::HashHash)))
                    {
                        return false;
                    }
                    let wrap_name = syms.as_str(*wrapper);
                    if matches!(
                        &directive[..i],
                        [.., Id(ns), Id(_), P(Punct::LBrace)] if syms.as_str(*ns) == "namespace"
                    ) && general_position(
                        syms,
                        index,
                        &directive[..i],
                        &directive[i + 1..],
                        Some(0),
                    ) {
                        // Inline namespace-scoped declaration inside a helper macro.
                    } else if is_object_like_wrapper(index, pp, wrap_name) {
                        // Object-like attribute combiner (checked via `Uses::wrappers`).
                    } else {
                        return false;
                    }
                }
                _ => return false,
            }
        } else if wrappers.contains(&kind) {
            match directive {
                [Id(d), _]
                    if i == 1
                        && matches!(
                            syms.as_str(*d),
                            "ifdef" | "ifndef" | "elifdef" | "elifndef"
                        ) => {}
                [Id(d), _, ..] if i == 1 && syms.as_str(*d) == "define" => {}
                _ => return false,
            }
        }
        context.token(kind);
    }
    true
}

struct Sites<'a> {
    syms: &'a Interner,
    sm: &'a SourceManager,
    operand: TokKind,
    prefixes: FxHashSet<Loc>,
    empty_calls: FxHashSet<Loc>,
    empty_zero: FxHashSet<Loc>,
    closed_calls: FxHashSet<Loc>,
    empty_controls: FxHashMap<TokKind, Loc>,
    conditions: FxHashMap<Loc, &'a Conditional>,
    uses: Uses,
    used: bool,
}

impl Sites<'_> {
    /// A skipped arm has no expansion rows. Recognize a class prefix only
    /// after an earlier empty expansion of that same stable control macro.
    /// Its invocation must itself start at a declaration boundary.
    fn skipped_prefix<'t>(&self, before: &'t [TokKind], at: Loc) -> &'t [TokKind] {
        use TokKind::{Identifier as Id, Punct as P};
        if let [
            prev @ ..,
            control @ Id(_),
            P(Punct::LParen),
            TokKind::PpNumber,
            P(Punct::RParen),
            Id(key),
        ] = before
            && matches!(self.syms.as_str(*key), "class" | "struct")
            && matches!(prev.last(), None | Some(P(Punct::Semi | Punct::LBrace | Punct::RBrace)))
            && let Some(&earlier) = self.empty_controls.get(control)
            && kiln_ast::decl_order::tu_cmp(self.sm, earlier, at).is_lt()
        {
            return &before[before.len() - 1..];
        }
        before
    }

    /// Only empty warning controls preserve a boundary. A complete
    /// braced declaration may also provide one before a directive.
    fn endpoint(&self, end: Loc, code: &mut Vec<TokKind>, context: &mut Context) {
        use TokKind::{Identifier as Id, Punct as P};
        let count = match code.as_slice() {
            _ if self.closed_calls.contains(&end) => {
                context.boundary = true;
                return;
            }
            [.., Id(_), P(Punct::LParen), P(Punct::RParen)] if self.empty_zero.contains(&end) => 3,
            [.., id @ Id(_), P(Punct::LParen), TokKind::PpNumber, P(Punct::RParen)]
                if *id != self.operand && self.empty_calls.contains(&end) =>
            {
                4
            }
            _ => return,
        };
        code.truncate(code.len() - count);
        context.boundary =
            matches!(code.last(), None | Some(P(Punct::Semi | Punct::LBrace | Punct::RBrace)));
    }

    fn scan(&mut self, mut lexer: Lexer<'_>) -> bool {
        use TokKind::Punct as P;
        lexer.set_keep_comments(false);
        lexer.set_record_comments(false);
        let mut context = Context { parens: Some(0), boundary: true };
        let mut stack: Vec<Branch> = Vec::new();
        let mut code = Vec::new();
        let mut candidates = Vec::new();
        loop {
            let tok = lexer.next();
            if !tok.is_eof()
                && (tok.kind != P(Punct::Hash) || !tok.flags.contains(TokFlags::START_OF_LINE))
            {
                if self.uses.wrappers.contains(&tok.kind)
                    && (context.parens != Some(0)
                        || !context.boundary
                        || !self.uses.calls.remove(&tok.span.lo))
                {
                    return false;
                }
                if tok.kind == self.operand {
                    if context.parens != Some(0) {
                        return false;
                    }
                    let skipped = stack.iter().any(|arm| !arm.active).then_some(tok.span.lo);
                    if skipped.is_none() && !self.uses.direct.remove(&tok.span.lo) {
                        return false;
                    }
                    if code.as_slice() == [TokKind::Eod] {
                        return false;
                    }
                    candidates.push((code.len(), self.prefixes.contains(&tok.span.lo), skipped));
                    self.used = true;
                }
                context.token(tok.kind);
                code.push(tok.kind);
                if tok.kind == P(Punct::RParen) && context.parens == Some(0) {
                    self.endpoint(tok.span.lo, &mut code, &mut context);
                }
                continue;
            }
            for (i, parsed, skipped) in candidates.drain(..) {
                let after = &code[i + 1..];
                if parsed && after.iter().any(|t| matches!(t, P(Punct::Semi | Punct::LBrace))) {
                    continue;
                }
                let before = skipped.map_or(&code[..i], |at| self.skipped_prefix(&code[..i], at));
                if !declaration(self.syms, before, after) {
                    return false;
                }
            }
            if tok.is_eof() {
                return stack.is_empty()
                    && !lexer
                        .diagnostics()
                        .iter()
                        .any(|d| d.kind.severity() == LexSeverity::Error);
            }
            lexer.set_in_directive(true);
            let mut directive = Vec::new();
            loop {
                let token = lexer.next();
                if token.is_eof() || token.kind == TokKind::Eod {
                    break;
                }
                if token.kind == self.operand {
                    self.uses.bodies.remove(&token.span.lo);
                }
                directive.push(token.kind);
            }
            lexer.set_in_directive(false);
            if !directive_positions(self.syms, &directive, self.operand) {
                return false;
            }
            if let Some(row) = self.conditions.get(&tok.span.lo) {
                if !switch_arm(&mut stack, &mut context, row) {
                    return false;
                }
            } else if let [TokKind::Identifier(word), ..] = directive.as_slice()
                && matches!(
                    self.syms.as_str(*word),
                    "if" | "ifdef" | "ifndef" | "elif" | "elifdef" | "elifndef" | "else" | "endif"
                )
            {
                return false;
            }
            code.clear();
            if !context.boundary {
                code.push(TokKind::Eod);
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn scan_general(
        &mut self,
        index: &NeutralityIndex<'_>,
        pp: &PpRecord,
        mut lexer: Lexer<'_>,
    ) -> bool {
        use TokKind::Punct as P;
        lexer.set_keep_comments(false);
        lexer.set_record_comments(false);
        let mut context = Context { parens: Some(0), boundary: true };
        let mut stack: Vec<Branch> = Vec::new();
        let mut code = Vec::new();
        let mut candidates = Vec::new();
        loop {
            let tok = lexer.next();
            if !tok.is_eof()
                && (tok.kind != P(Punct::Hash) || !tok.flags.contains(TokFlags::START_OF_LINE))
            {
                let skipped = stack.iter().any(|arm| !arm.active).then_some(tok.span.lo);
                if self.uses.wrappers.contains(&tok.kind) {
                    if skipped.is_none() && !self.uses.calls.remove(&tok.span.lo) {
                        return false;
                    }
                    if code.as_slice() == [TokKind::Eod] {
                        return false;
                    }
                    candidates.push((code.len(), false, skipped, context.parens));
                }
                if tok.kind == self.operand {
                    if skipped.is_none() && !self.uses.direct.remove(&tok.span.lo) {
                        return false;
                    }
                    if code.as_slice() == [TokKind::Eod] {
                        return false;
                    }
                    candidates.push((
                        code.len(),
                        self.prefixes.contains(&tok.span.lo) && context.parens == Some(0),
                        skipped,
                        context.parens,
                    ));
                }
                context.token(tok.kind);
                code.push(tok.kind);
                if tok.kind == P(Punct::RParen) && context.parens == Some(0) {
                    self.endpoint(tok.span.lo, &mut code, &mut context);
                }
                continue;
            }
            for (i, parsed, skipped, parens) in candidates.drain(..) {
                let after = &code[i + 1..];
                if parsed && after.iter().any(|t| matches!(t, P(Punct::Semi | Punct::LBrace))) {
                    continue;
                }
                let before = skipped.map_or(&code[..i], |at| self.skipped_prefix(&code[..i], at));
                if !general_position(self.syms, index, before, after, parens) {
                    return false;
                }
            }
            if tok.is_eof() {
                return stack.is_empty()
                    && !lexer
                        .diagnostics()
                        .iter()
                        .any(|d| d.kind.severity() == LexSeverity::Error);
            }
            lexer.set_in_directive(true);
            let mut directive = Vec::new();
            loop {
                let token = lexer.next();
                if token.is_eof() || token.kind == TokKind::Eod {
                    break;
                }
                if token.kind == self.operand {
                    self.uses.bodies.remove(&token.span.lo);
                }
                directive.push(token.kind);
            }
            lexer.set_in_directive(false);
            if !general_directive_positions(
                self.syms,
                index,
                pp,
                &directive,
                self.operand,
                &self.uses.wrappers,
            ) {
                return false;
            }
            if let Some(row) = self.conditions.get(&tok.span.lo) {
                if !switch_arm(&mut stack, &mut context, row) {
                    return false;
                }
            } else if let [TokKind::Identifier(word), ..] = directive.as_slice()
                && matches!(
                    self.syms.as_str(*word),
                    "if" | "ifdef" | "ifndef" | "elif" | "elifdef" | "elifndef" | "else" | "endif"
                )
            {
                return false;
            }
            code.clear();
            if !context.boundary {
                code.push(TokKind::Eod);
            }
        }
    }
}

fn build_sites<'a>(
    ast: &Ast,
    index: &NeutralityIndex<'a>,
    pp: &'a PpRecord,
    syms: &'a Interner,
    name: &str,
    uses: Uses,
) -> Sites<'a> {
    let sm = index.sm;
    let mut sites = Sites {
        uses,
        syms,
        sm,
        operand: TokKind::Identifier(syms.intern(name)),
        prefixes: FxHashSet::default(),
        empty_calls: FxHashSet::default(),
        empty_zero: FxHashSet::default(),
        closed_calls: FxHashSet::default(),
        empty_controls: FxHashMap::default(),
        conditions: pp.conds().iter().map(|row| (row.hash, row)).collect(),
        used: false,
    };
    for e in pp.exps() {
        if !e.name.is_file() {
            continue;
        }
        let def = &pp.def(e.def).def;
        if super::annotation_uses::closes_declaration(index, pp.def(e.def)) {
            sites.closed_calls.insert(e.end);
        }
        if def.is_function_like() && def.body().next().is_none() && !e.entry.is_valid() {
            let control = index.syms.as_str(def.name());
            if pp.def(e.def).source == DefSource::File
                && !def.is_variadic()
                && def.params().is_empty()
                && super::annotation_uses::empty_control(index, pp, control, false)
            {
                sites.empty_zero.insert(e.end);
            }
            if pp.def(e.def).source == DefSource::File
                && !def.is_variadic()
                && def.params().len() == 1
                && super::annotation_uses::empty_control(index, pp, control, true)
            {
                sites.empty_calls.insert(e.end);
                sites
                    .empty_controls
                    .entry(TokKind::Identifier(syms.intern(control)))
                    .or_insert(e.name);
            }
        }
    }
    for (decl, ext) in ast.decl_extents.iter() {
        let kind = ast.decls.get(decl).kind();
        if kind.is_function() || kind == DeclKind::Var {
            let start = sm.expansion_loc(ext.full.lo);
            if sites.uses.direct.contains(&start) {
                sites.prefixes.insert(start);
            }
        }
    }
    sites
}

pub(super) fn positions(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
    arms: &CondArmMap,
    deps: &mut A6Deps,
) -> bool {
    let sm = index.sm;
    let syms = Interner::new();
    let Some(uses) = Uses::read(index, pp, name, &syms, arms, deps) else { return false };
    let mut sites = build_sites(ast, index, pp, &syms, name, uses);
    let roots = pp.main_file().into_iter().chain(pp.prefix_main_files().iter().copied());
    let includes = pp.incs().iter().filter_map(|inc| match inc.outcome {
        IncOutcome::Entered { base } => Some((inc.file?, base)),
        _ => None,
    });
    for (file, base) in roots.map(|f| (f, sm.loc(f, 0))).chain(includes) {
        if (sites.uses.bases.contains(&base) || may_spell(index, sm.text(file), name))
            && !sites.scan(Lexer::new(sm, &syms, file, base, index.opts))
        {
            return false;
        }
    }
    sites.used && sites.uses.complete() && !super::annotation_paste::may_form(index, pp, name)
}

fn general_positions(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
    arms: &CondArmMap,
    deps: &mut A6Deps,
) -> bool {
    let sm = index.sm;
    let syms = Interner::new();
    let Some(uses) = Uses::read(index, pp, name, &syms, arms, deps) else { return false };
    let wrapper_names: Vec<String> = uses
        .wrappers
        .iter()
        .filter_map(|&tok| match tok {
            TokKind::Identifier(id) => Some(syms.as_str(id).to_owned()),
            _ => None,
        })
        .collect();
    let mut sites = build_sites(ast, index, pp, &syms, name, uses);
    let roots = pp.main_file().into_iter().chain(pp.prefix_main_files().iter().copied());
    let includes = pp.incs().iter().filter_map(|inc| match inc.outcome {
        IncOutcome::Entered { base } => Some((inc.file?, base)),
        _ => None,
    });
    for (file, base) in roots.map(|f| (f, sm.loc(f, 0))).chain(includes) {
        let text = sm.text(file);
        if (sites.uses.bases.contains(&base)
            || may_spell(index, text, name)
            || wrapper_names.iter().any(|w| may_spell(index, text, w)))
            && !sites.scan_general(index, pp, Lexer::new(sm, &syms, file, base, index.opts))
        {
            return false;
        }
    }
    sites.uses.complete()
        && !super::annotation_paste::may_form(index, pp, name)
        && wrapper_names.iter().all(|w| !super::annotation_paste::may_form(index, pp, w))
}

pub(super) fn receipt(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    hash: Loc,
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

/// The excluded guard can stand in for a missing final arm only when
/// nothing can observe the name between the selector and its fallback.
/// Permit the enclosing name guard's closing directive as well.
fn adjacent_fallback(index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str, end: Loc) -> bool {
    use TokKind::{Identifier as Id, Punct as P};
    let syms = Interner::new();
    pp.skipped_macros().iter().any(|row| {
        if row.name() != Some(name) || !row.is_define() {
            return false;
        }
        let Some(arm) = row.cond().map(|ix| pp.cond(ix)) else { return false };
        if arm.kind() != CondKind::Ifndef || arm.outcome() != CondOutcome::NotTaken {
            return false;
        }
        let Some(tokens) = range_tokens(index.sm, &syms, index.opts, end, row.hash, false) else {
            return false;
        };
        let kinds: Vec<_> = tokens.iter().map(|t| t.kind).collect();
        let prefix =
            kinds.strip_prefix(&[P(Punct::Hash), Id(syms.intern("endif"))]).unwrap_or(&kinds);
        prefix == [P(Punct::Hash), Id(syms.intern("ifndef")), Id(syms.intern(name))]
    })
}

/// Definitions alone do not cover a selection in which no arm defines
/// the name. Charge the untaken alternatives of the live provider too,
/// including any skipped or implicit fallback of selector helper macros.
fn selector_receipts(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
    hash: Loc,
    deps: &mut A6Deps,
) -> Option<()> {
    let sm = index.sm;
    let (base, _) = sm.entry_bounds(hash)?;
    let syms = Interner::new();
    let mut helpers = FxHashSet::default();
    for active in condition_stack(sm, pp, base, hash) {
        let chain = pp.cond(active).opener()?;
        let opener = pp.cond(chain);
        let list = arms.chain_arms.get(&chain)?;
        let end = pp.cond(list.endif?);
        // The macro's own name remains in A5. A guarded override
        // of that name is not a separate platform choice.
        if opener.is_guard()
            || (opener.kind() == CondKind::Ifndef
                && list.explicit_arms.len() == 1
                && matches!(
                    range_tokens(sm, &syms, index.opts, opener.cond, opener.end, true)?.as_slice(),
                    [t] if t.kind == TokKind::Identifier(syms.intern(name))
                ))
        {
            continue;
        }
        if !list.has_else && adjacent_fallback(index, pp, name, end.end) {
            for &arm in &list.explicit_arms {
                if arm != active {
                    deps.insert_lookup(arms.arm_target(sm, pp, chain, arm));
                }
            }
        } else {
            deps.merge(&arms.non_live_arms_of_chain(sm, pp, chain));
        }
        for &ix in &list.explicit_arms {
            let row = pp.cond(ix);
            if !matches!(row.kind(), CondKind::If | CondKind::Elif) {
                continue;
            }
            let tokens = range_tokens(sm, &syms, index.opts, row.cond, row.end, true)?;
            for pair in tokens.windows(2) {
                if let TokKind::Identifier(id) = pair[0].kind
                    && pair[1].kind == TokKind::Punct(Punct::LParen)
                    && syms.as_str(id) != "defined"
                {
                    helpers.insert(syms.as_str(id));
                }
            }
        }
    }
    for helper in helpers {
        if macro_state_changes(pp, index.syms, helper) {
            return None;
        }
        for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(helper)) {
            receipt(index, pp, arms, row.hash, deps)?;
        }
        if let Some(helper_defs) = index.defs_by_name.get(helper) {
            for hd in helper_defs {
                if hd.source != DefSource::File {
                    continue;
                }
                let (hbase, _) = sm.entry_bounds(hd.hash)?;
                for hactive in condition_stack(sm, pp, hbase, hd.hash) {
                    let hchain = pp.cond(hactive).opener()?;
                    if !pp.cond(hchain).is_guard() {
                        deps.merge(&arms.non_live_arms_of_chain(sm, pp, hchain));
                    }
                }
            }
        }
    }
    matches!(deps, A6Deps::Known(_)).then_some(())
}

pub(super) fn prove(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
) -> Option<A6Deps> {
    let definitions = index.defs_by_name.get(name)?;
    if macro_state_changes(pp, index.syms, name) {
        return None;
    }
    let mut parts = BTreeSet::new();
    let mut all_live_visibility = true;
    let mut has_non_empty = false;
    let mut has_dll = false;
    for d in definitions {
        if d.source != DefSource::File || d.def.is_function_like() || d.def.is_builtin() {
            return None;
        }
        let kind = replacement_with_parts(index.sm, index.syms, d.def.body(), &mut parts)?;
        all_live_visibility &= kind == Annotation::Visibility;
        has_non_empty |= kind != Annotation::Empty;
        has_dll |= kind == Annotation::Dll;
    }
    let mut deps = A6Deps::None;
    let mut has_skipped = false;
    let syms = Interner::new();
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        if row.is_function_like() {
            return None;
        }
        let tokens = skipped_define_tokens(index, &syms, row, name)?;
        let kind = replacement_with_parts(index.sm, &syms, tokens.into_iter().skip(3), &mut parts)?;
        has_non_empty |= kind != Annotation::Empty;
        has_dll |= kind == Annotation::Dll;
        has_skipped = true;
        receipt(index, pp, arms, row.hash, &mut deps)?;
    }
    if !has_non_empty || !has_skipped {
        return None;
    }
    if has_dll {
        if !all_live_visibility || !positions(ast, index, pp, name, arms, &mut deps) {
            return None;
        }
        for part in ["__attribute__", "visibility", "__declspec", "dllimport", "dllexport"] {
            parts.insert(part.to_owned());
        }
    } else if !general_positions(ast, index, pp, name, arms, &mut deps) {
        return None;
    }
    for d in definitions {
        selector_receipts(index, pp, arms, name, d.hash, &mut deps)?;
    }
    for part in &parts {
        if index.defs_by_name.contains_key(part.as_str())
            || macro_state_changes(pp, index.syms, part)
            || definition_tests_operand(index, pp, part)
            || (matches!(part.as_str(), "__declspec" | "__attribute__")
                && cond_mentions(index, pp, part))
        {
            return None;
        }
        // System headers may carry a legacy empty __attribute__(x) shim.
        // Its exact skipped arm must stay excluded, too.
        for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(part.as_str())) {
            let tokens = skipped_define_tokens(index, &syms, row, part)?;
            if part != "__attribute__"
                || !row.is_function_like()
                || !matches!(
                    &tokens[3..],
                    [open, param, close]
                        if open.kind == TokKind::Punct(Punct::LParen)
                            && matches!(param.kind, TokKind::Identifier(_))
                            && close.kind == TokKind::Punct(Punct::RParen)
                )
            {
                return None;
            }
            receipt(index, pp, arms, row.hash, &mut deps)?;
        }
    }
    Some(deps)
}

pub(super) fn close_aliases(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    arms: &CondArmMap,
    syms: &Interner,
    table: &mut NameTable,
) {
    if pp.scope() != PpRecordScope::Full
        || !macro_neutrality_record_complete(pp)
        || table.all_unstable
    {
        return;
    }
    let mut index = None;
    for (&sym, entry) in &mut table.entries {
        if entry.has_alias_def
            && !entry.non_annotation_def
            && !entry.platform_def
            && !entry.has_undef
            && !entry.cmdline
            && !entry.defined_in_prefix
            && !table.pragma_pushed_or_popped.contains(&sym)
            && entry
                .live_first_canon
                .as_ref()
                .is_some_and(|def| annotation(syms, &def.tokens).is_some())
            && let Some(arms @ A6Deps::Known(_)) = prove(
                ast,
                index.get_or_insert_with(|| NeutralityIndex::new(ast, sm, pp)),
                pp,
                arms,
                syms.as_str(sym),
            )
        {
            entry.has_alias_def = false;
            entry.annotation_arms = Some(Box::new(arms));
        }
    }
}
