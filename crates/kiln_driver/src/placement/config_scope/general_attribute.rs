//! General non-name-forming object-like attribute annotations (WP-5324).
//!
//! Supplies the allowlisted attribute replacement grammar, use-position
//! validation, directive checks, and conditional-mention checks plugged into
//! [`super::export_annotation`]'s shared translation-unit proof engine.

use std::collections::BTreeSet;

use kiln_lex::{Interner, Punct, TokKind, Token};
use kiln_pp::{CondKind, DefSource, PpRecord};
use kiln_source::SourceManager;
use kiln_source::fx::FxHashSet;

use super::compiler_call::may_spell;
use super::numeric_fallback::{macro_state_changes, range_tokens};
use super::{CanonTok, NeutralityIndex};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Annotation {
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

pub(super) fn annotation(syms: &Interner, body: &[CanonTok]) -> Option<Annotation> {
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

pub(super) fn replacement_with_parts(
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

pub(super) fn cond_mentions(index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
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
pub(super) fn site(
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

pub(super) fn directive_ok(
    syms: &Interner,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    directive: &[TokKind],
    operand: TokKind,
    wrappers: &FxHashSet<TokKind>,
) -> bool {
    use TokKind::{Identifier as Id, Punct as P};
    let mut parens = Some(0usize);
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
                    if parens != Some(0)
                        || directive.iter().any(|t| matches!(t, P(Punct::Hash | Punct::HashHash)))
                    {
                        return false;
                    }
                    let wrap_name = syms.as_str(*wrapper);
                    if matches!(
                        &directive[..i],
                        [.., Id(ns), Id(_), P(Punct::LBrace)] if syms.as_str(*ns) == "namespace"
                    ) && site(syms, index, &directive[..i], &directive[i + 1..], Some(0))
                    {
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
        match kind {
            P(Punct::LParen) => parens = parens.map(|n| n + 1),
            P(Punct::RParen) => parens = parens.and_then(|n| n.checked_sub(1)),
            _ => {}
        }
    }
    true
}
