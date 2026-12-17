//! Narrow object-like export and general attribute annotations. An open
//! annotation or open attribute operand still needs A5: excluding a skipped
//! platform arm cannot exclude a command-line override.

use std::collections::BTreeSet;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_lex::{Interner, LexSeverity, Lexer, Punct, Symbol, TokFlags, TokKind, Token};
use kiln_pp::{CondKind, CondOutcome, Conditional, DefSource, IncOutcome, PpRecord, PpRecordScope};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use super::annotation_uses::Uses;
use super::compiler_call::{definition_tests_operand, skipped_define_tokens};
use super::deprecated_annotation;
use super::general_attribute::{self, Annotation};
use super::numeric_fallback::{live_macro_state_changes, macro_state_changes, range_tokens};
use super::{
    A6Deps, ArmTargetLookup, CanonDef, ChainDirList, CondArmMap, NameTable, NeutralityIndex,
    condition_stack, macro_neutrality_record_complete,
};

pub(super) fn recognized(syms: &Interner, def: &CanonDef) -> bool {
    !def.func_like && general_attribute::annotation(syms, &def.tokens).is_some()
}

/// Only a class head or a declaration prefix. In particular, a leading
/// identifier alone does not establish a declaration: reject calls, macro
/// arguments, initializers, labels and preprocessor operands.
fn declaration(syms: &Interner, before: &[TokKind], after: &[TokKind]) -> bool {
    declaration_with_params(syms, before, after, &[], None)
}

fn is_blocked_ident(
    syms: &Interner,
    params: &[Symbol],
    macros: Option<&FxHashSet<&str>>,
    id: Symbol,
) -> bool {
    let s = syms.as_str(id);
    params.contains(&id)
        || matches!(s, "__VA_ARGS__" | "__VA_OPT__")
        || macros.is_some_and(|m| m.contains(s))
}

fn is_forbidden_decl_type_head(name: &str) -> bool {
    matches!(
        name,
        "return"
            | "namespace"
            | "extern"
            | "using"
            | "goto"
            | "throw"
            | "new"
            | "delete"
            | "class"
            | "struct"
            | "union"
            | "enum"
    )
}

fn declaration_with_params(
    syms: &Interner,
    before: &[TokKind],
    after: &[TokKind],
    params: &[Symbol],
    macros: Option<&FxHashSet<&str>>,
) -> bool {
    use Punct::{Colon, ColonColon, Equal, Greater, LBrace, LParen, LSquare, Less, Semi, Star};
    use TokKind::{Identifier as Id, Punct as P};
    if let [prev @ .., Id(key)] = before
        && !is_blocked_ident(syms, params, macros, *key)
        && matches!(syms.as_str(*key), "class" | "struct")
    {
        return (boundary(prev) || matches!(prev.last(), Some(P(Greater))))
            && matches!(
                after,
                [Id(name), P(LBrace | Semi | Colon | Less), ..]
                    if !is_blocked_ident(syms, params, macros, *name)
            );
    }
    // A friend function can have a class return type. Its declaration
    // starts at `friend`, so the annotation is inside the specifiers.
    if let [prev @ .., Id(key)] = before
        && !is_blocked_ident(syms, params, macros, *key)
        && syms.as_str(*key) == "friend"
    {
        return boundary(prev)
            && matches!(
                after,
                [Id(ret), Id(_), P(LParen), P(Punct::RParen), P(Semi), ..]
                    if !is_blocked_ident(syms, params, macros, *ret)
            );
    }
    if !boundary(before) {
        return false;
    }
    let mut tail = after;
    for keyword in ["extern", "const"] {
        if let [Id(id), rest @ ..] = tail
            && !is_blocked_ident(syms, params, macros, *id)
            && syms.as_str(*id) == keyword
        {
            tail = rest;
        }
    }
    tail = tail.strip_prefix(&[P(ColonColon)]).unwrap_or(tail);
    let [Id(ty), remaining @ ..] = tail else { return false };
    if is_blocked_ident(syms, params, macros, *ty) || is_forbidden_decl_type_head(syms.as_str(*ty))
    {
        return false;
    }
    let mut rest = remaining;
    while let [P(ColonColon), Id(seg), next @ ..] = rest {
        if is_blocked_ident(syms, params, macros, *seg) {
            return false;
        }
        rest = next;
    }
    if let [P(Less), Id(arg), more @ ..] = rest {
        if is_blocked_ident(syms, params, macros, *arg) {
            return false;
        }
        rest = more;
        while let [P(ColonColon), Id(seg), next @ ..] = rest {
            if is_blocked_ident(syms, params, macros, *seg) {
                return false;
            }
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

/// A directive ends the current declaration fragment. Only the fact that
/// we are at a boundary, its A6 exclusions, and the enclosing parentheses
/// survive it.
#[derive(Clone)]
struct Context {
    parens: Option<usize>,
    brackets: usize,
    boundary: bool,
    boundary_deps: A6Deps,
}

impl Context {
    fn token(&mut self, kind: TokKind) {
        use TokKind::Punct as P;
        match kind {
            P(Punct::LSquare) => self.brackets += 1,
            P(Punct::RSquare) => self.brackets = self.brackets.saturating_sub(1),
            P(Punct::LParen) => self.parens = self.parens.map(|n| n + 1),
            P(Punct::RParen) => self.parens = self.parens.and_then(|n| n.checked_sub(1)),
            _ => {}
        }
        self.boundary = matches!(kind, P(Punct::Semi | Punct::LBrace | Punct::RBrace));
        self.boundary_deps = A6Deps::None;
    }
}

/// Inspect skipped operands too, but never splice their tokens or
/// parenthesis depth into the live stream. Each sibling starts with the
/// opener's context. `TextShape` proves equal exit depths even under an inactive parent.
struct Branch {
    incoming: Context,
    incoming_paren_heads: Vec<general_attribute::ParenHead>,
    exit_paren_heads: Vec<general_attribute::ParenHead>,
    active: bool,
    all_boundaries: bool,
    all_boundary_deps: A6Deps,
    has_else: bool,
}

fn diff_paren_heads(
    exit: &mut [general_attribute::ParenHead],
    arm: &[general_attribute::ParenHead],
) {
    for (slot, &head) in exit.iter_mut().zip(arm) {
        if *slot != head {
            *slot = general_attribute::ParenHead::Unknown;
        }
    }
}

fn switch_arm(
    mode: Mode,
    stack: &mut Vec<Branch>,
    context: &mut Context,
    paren_heads: &mut Vec<general_attribute::ParenHead>,
    kind: CondKind,
    active: bool,
) -> bool {
    if kind.is_opener() {
        let incoming_paren_heads =
            if mode == Mode::GeneralAttribute { paren_heads.clone() } else { Vec::new() };
        let exit_paren_heads = incoming_paren_heads.clone();
        stack.push(Branch {
            incoming: context.clone(),
            incoming_paren_heads,
            exit_paren_heads,
            active,
            all_boundaries: true,
            all_boundary_deps: A6Deps::None,
            has_else: false,
        });
    } else {
        let Some(branch) = stack.last_mut() else { return false };
        branch.all_boundaries &= context.boundary && context.parens == Some(0);
        if branch.all_boundaries {
            branch.all_boundary_deps.merge(&context.boundary_deps);
        } else {
            branch.all_boundary_deps = A6Deps::None;
        }
        if kind == CondKind::Endif {
            let incoming_clean = branch.incoming.boundary && branch.incoming.parens == Some(0);
            context.boundary = branch.all_boundaries && (branch.has_else || incoming_clean);
            let Some(mut branch) = stack.pop() else { return false };
            if context.boundary {
                if !branch.has_else {
                    branch.all_boundary_deps.merge(&branch.incoming.boundary_deps);
                }
                context.boundary_deps = branch.all_boundary_deps;
            } else {
                context.boundary_deps = A6Deps::None;
            }
            if mode == Mode::GeneralAttribute {
                diff_paren_heads(&mut branch.exit_paren_heads, paren_heads);
                branch
                    .exit_paren_heads
                    .resize(paren_heads.len(), general_attribute::ParenHead::Unknown);
                *paren_heads = branch.exit_paren_heads;
            }
        } else {
            *context = branch.incoming.clone();
            if mode == Mode::GeneralAttribute {
                diff_paren_heads(&mut branch.exit_paren_heads, paren_heads);
                paren_heads.clone_from(&branch.incoming_paren_heads);
            }
            branch.has_else = kind == CondKind::Else;
            branch.active = active;
        }
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BraceScope {
    Namespace,
    FunctionBody,
    Other,
}

fn is_function_body_header(
    syms: &Interner,
    header: &[TokKind],
    params: &[Symbol],
    macros: &FxHashSet<&str>,
) -> bool {
    use TokKind::{Identifier as Id, Punct as P};
    let mut cur = header;
    if let [rest @ .., Id(qual)] = cur
        && !is_blocked_ident(syms, params, Some(macros), *qual)
        && syms.as_str(*qual) == "noexcept"
    {
        cur = rest;
    }
    if cur.last() != Some(&P(Punct::RParen)) {
        return false;
    }
    let mut paren_depth = 0usize;
    let mut open_idx = None;
    for (idx, &tok) in cur.iter().enumerate().rev() {
        match tok {
            P(Punct::RParen) => paren_depth += 1,
            P(Punct::LParen) => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    open_idx = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(open_idx) = open_idx else { return false };
    let [ret @ .., Id(fn_name)] = &cur[..open_idx] else { return false };
    if ret.is_empty() || ret.iter().any(|t| matches!(t, P(Punct::LParen | Punct::RParen))) {
        return false;
    }
    let mut depth = 0usize;
    for &tok in cur {
        match tok {
            P(Punct::LParen) => depth += 1,
            P(Punct::RParen) => depth -= 1,
            P(Punct::Equal | Punct::Colon | Punct::Comma | Punct::LSquare | Punct::RSquare)
                if depth == 0 =>
            {
                return false;
            }
            Id(id) => {
                if is_blocked_ident(syms, params, Some(macros), id) {
                    return false;
                }
                if matches!(
                    syms.as_str(id),
                    "class"
                        | "struct"
                        | "union"
                        | "enum"
                        | "namespace"
                        | "decltype"
                        | "typeof"
                        | "__typeof"
                        | "__typeof__"
                        | "alignas"
                        | "__attribute"
                        | "__attribute__"
                        | "__declspec"
                        | "if"
                        | "else"
                        | "for"
                        | "while"
                        | "do"
                        | "switch"
                        | "try"
                        | "catch"
                        | "return"
                        | "using"
                        | "typedef"
                        | "requires"
                        | "noexcept"
                ) {
                    return false;
                }
            }
            _ => {}
        }
    }
    !is_forbidden_decl_type_head(syms.as_str(*fn_name))
        && !super::is_scope_keyword(syms.as_str(*fn_name))
}

fn parse_define_header<'a>(
    syms: &Interner,
    tokens: &'a [Token],
) -> Option<(Symbol, Vec<Symbol>, &'a [Token])> {
    use TokKind::{Identifier as Id, Punct as P};
    let [kw, name, rest @ ..] = tokens else { return None };
    let (Id(kw_id), Id(name_id)) = (kw.kind, name.kind) else { return None };
    if syms.as_str(kw_id) != "define" {
        return None;
    }
    if let [open, after_open @ ..] = rest
        && open.kind == P(Punct::LParen)
        && !open.has(TokFlags::LEADING_SPACE)
    {
        let mut params = Vec::new();
        let mut cur = after_open;
        if let [close, body @ ..] = cur
            && close.kind == P(Punct::RParen)
        {
            return Some((name_id, params, body));
        }
        loop {
            match cur {
                [param, comma, tail @ ..]
                    if matches!(param.kind, Id(_)) && comma.kind == P(Punct::Comma) =>
                {
                    let Id(p) = param.kind else { unreachable!() };
                    params.push(p);
                    cur = tail;
                }
                [param, close, body @ ..]
                    if matches!(param.kind, Id(_)) && close.kind == P(Punct::RParen) =>
                {
                    let Id(p) = param.kind else { unreachable!() };
                    params.push(p);
                    return Some((name_id, params, body));
                }
                _ => return None,
            }
        }
    }
    Some((name_id, Vec::new(), rest))
}

fn is_namespace_header(
    syms: &Interner,
    header: &[TokKind],
    params: &[Symbol],
    macros: &FxHashSet<&str>,
) -> bool {
    use TokKind::{Identifier as Id, Punct as P};
    let mut cur = header;
    if let [Id(first), rest @ ..] = cur
        && !is_blocked_ident(syms, params, Some(macros), *first)
        && syms.as_str(*first) == "inline"
    {
        cur = rest;
    }
    let [Id(ns), rest @ ..] = cur else { return false };
    if is_blocked_ident(syms, params, Some(macros), *ns) || syms.as_str(*ns) != "namespace" {
        return false;
    }
    let mut rest = rest;
    if rest.is_empty() {
        return header.len() == 1;
    }
    loop {
        if let [Id(inl), after_inl @ ..] = rest
            && !is_blocked_ident(syms, params, Some(macros), *inl)
            && syms.as_str(*inl) == "inline"
            && !after_inl.is_empty()
        {
            rest = after_inl;
        }
        let [Id(seg), after_seg @ ..] = rest else { return false };
        if is_blocked_ident(syms, params, Some(macros), *seg)
            || super::is_scope_keyword(syms.as_str(*seg))
        {
            return false;
        }
        match after_seg {
            [] => return true,
            [P(Punct::ColonColon), next @ ..] if !next.is_empty() => rest = next,
            _ => return false,
        }
    }
}

/// Verifies that the declaration starting after an export annotation in a
/// wrapper body terminates with `;` at the same delimiter depth before any
/// enclosing `}` or end of the body.
fn declaration_terminated_in_scope(after: &[TokKind]) -> bool {
    use TokKind::Punct as P;
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut braces = 0usize;
    for &kind in after {
        match kind {
            P(Punct::LParen) => parens += 1,
            P(Punct::RParen) => parens = parens.saturating_sub(1),
            P(Punct::LSquare) => brackets += 1,
            P(Punct::RSquare) => brackets = brackets.saturating_sub(1),
            P(Punct::LBrace) => braces += 1,
            P(Punct::RBrace) => {
                if braces == 0 {
                    return false;
                }
                braces -= 1;
            }
            P(Punct::Semi) if parens == 0 && brackets == 0 && braces == 0 => {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// A parameter may supply the suffix of a single variable declarator-id in a
/// wrapper body (`[extern] [const] [::]T prefix##param [ = init ];`). Do not
/// let a paste occur in the type, qualifier, or a second declarator; the
/// expansion record and AST independently verify the product at each live call.
fn pasted_declarator(
    syms: &Interner,
    params: &[Symbol],
    macros: &FxHashSet<&str>,
    body: &[TokKind],
    i: usize,
    at_boundary: bool,
) -> bool {
    use Punct::{
        ColonColon, Comma, Equal, HashHash, LBrace, LParen, LSquare, RBrace, RParen, RSquare, Semi,
    };
    use TokKind::{Identifier as Id, Punct as P};
    if !at_boundary || body.iter().filter(|&&t| t == P(HashHash)).count() != 1 {
        return false;
    }
    let mut tail = &body[i + 1..];
    for keyword in ["extern", "const"] {
        if let [Id(id), rest @ ..] = tail
            && !is_blocked_ident(syms, params, Some(macros), *id)
            && syms.as_str(*id) == keyword
        {
            tail = rest;
        }
    }
    let Some(pos) = tail.iter().position(|&k| k == P(HashHash)) else { return false };
    let [ty @ .., Id(prefix)] = &tail[..pos] else { return false };
    let [Id(suffix), rest @ ..] = &tail[pos + 1..] else { return false };
    if is_blocked_ident(syms, params, None, *prefix) || !params.contains(suffix) {
        return false;
    }
    let ty = ty.strip_prefix(&[P(ColonColon)]).unwrap_or(ty);
    if ty.is_empty()
        || ty.len() % 2 != 1
        || !ty.iter().enumerate().all(|(j, &t)| {
            if j % 2 == 0 {
                matches!(t, Id(id) if !is_blocked_ident(syms, params, Some(macros), id)
                    && !super::is_scope_keyword(syms.as_str(id))
                    && !is_forbidden_decl_type_head(syms.as_str(id)))
            } else {
                t == P(ColonColon)
            }
        })
    {
        return false;
    }
    match rest {
        [P(Semi), ..] => true,
        [P(Equal), init @ ..] => {
            let mut parens = 0usize;
            let mut brackets = 0usize;
            let mut braces = 0usize;
            let mut non_empty = false;
            for &kind in init {
                match kind {
                    P(LParen) => {
                        parens += 1;
                        non_empty = true;
                    }
                    P(RParen) => parens = parens.saturating_sub(1),
                    P(LSquare) => {
                        brackets += 1;
                        non_empty = true;
                    }
                    P(RSquare) => brackets = brackets.saturating_sub(1),
                    P(LBrace) => {
                        braces += 1;
                        non_empty = true;
                    }
                    P(RBrace) => {
                        if braces == 0 {
                            return false;
                        }
                        braces -= 1;
                    }
                    P(Comma) if parens == 0 && brackets == 0 && braces == 0 => return false,
                    P(Semi) if parens == 0 && brackets == 0 && braces == 0 => return non_empty,
                    _ => non_empty = true,
                }
            }
            false
        }
        _ => false,
    }
}

/// Judge a wrapper macro by the positions where `operand` appears in its body,
/// not by unrelated namespace-opening tokens elsewhere in the wrapper. Every
/// occurrence must sit at a self-contained, parameter-independent declaration
/// head inside balanced delimiters and namespace-only braces, with no `#`/`##`
/// acting on the candidate.
fn wrapper_body_ok(
    syms: &Interner,
    params: &[Symbol],
    macros: &FxHashSet<&str>,
    body: &[TokKind],
    operand: TokKind,
    pasted: bool,
) -> bool {
    use TokKind::Punct as P;
    let mut delims: Vec<Punct> = Vec::new();
    for &kind in body {
        match kind {
            P(Punct::LParen) => delims.push(Punct::RParen),
            P(Punct::LSquare) => delims.push(Punct::RSquare),
            P(Punct::LBrace) => delims.push(Punct::RBrace),
            P(p @ (Punct::RParen | Punct::RSquare | Punct::RBrace)) => {
                if delims.pop() != Some(p) {
                    return false;
                }
            }
            P(Punct::Hash) => return false,
            _ => {}
        }
    }
    if !delims.is_empty() {
        return false;
    }

    let has_paste = body.contains(&P(Punct::HashHash));
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut braces: Vec<BraceScope> = Vec::new();
    let mut seg_start = 0usize;
    let mut seg_boundary_ok = true;
    let mut saw_operand = false;

    for (i, &kind) in body.iter().enumerate() {
        if kind == operand {
            saw_operand = true;
            if parens != 0 || brackets != 0 || !braces.iter().all(|&b| b == BraceScope::Namespace) {
                return false;
            }
            let before = &body[..i];
            let after = &body[i + 1..];
            if before.last() == Some(&P(Punct::HashHash))
                || after.first() == Some(&P(Punct::HashHash))
            {
                return false;
            }
            let seg_before = &body[seg_start..i];
            let ok = if !seg_boundary_ok {
                false
            } else if has_paste {
                pasted && pasted_declarator(syms, params, macros, body, i, seg_before.is_empty())
            } else {
                declaration_with_params(syms, seg_before, after, params, Some(macros))
                    && declaration_terminated_in_scope(after)
            };
            if !ok {
                return false;
            }
        }
        match kind {
            P(Punct::LParen) => parens += 1,
            P(Punct::RParen) => parens -= 1,
            P(Punct::LSquare) => brackets += 1,
            P(Punct::RSquare) => brackets -= 1,
            P(Punct::LBrace) => {
                let scope = if parens == 0 && brackets == 0 && seg_boundary_ok {
                    let header = &body[seg_start..i];
                    if is_namespace_header(syms, header, params, macros) {
                        BraceScope::Namespace
                    } else if braces.iter().all(|&b| b == BraceScope::Namespace)
                        && is_function_body_header(syms, header, params, macros)
                    {
                        BraceScope::FunctionBody
                    } else {
                        BraceScope::Other
                    }
                } else {
                    BraceScope::Other
                };
                braces.push(scope);
                if parens == 0 && brackets == 0 {
                    seg_start = i + 1;
                    seg_boundary_ok = scope == BraceScope::Namespace;
                }
            }
            P(Punct::RBrace) => {
                let closed = braces.pop();
                if parens == 0 && brackets == 0 {
                    seg_start = i + 1;
                    seg_boundary_ok =
                        matches!(closed, Some(BraceScope::Namespace | BraceScope::FunctionBody));
                }
            }
            P(Punct::Semi) if parens == 0 && brackets == 0 => {
                seg_start = i + 1;
                seg_boundary_ok = true;
            }
            _ => {}
        }
    }
    saw_operand
}

fn directive_positions(
    syms: &Interner,
    macros: &FxHashSet<&str>,
    directive: &[Token],
    operand: TokKind,
    pasted: bool,
) -> bool {
    use TokKind::Identifier as Id;
    if !directive.iter().any(|t| t.kind == operand) {
        return true;
    }
    match directive {
        [kw, target]
            if matches!(kw.kind, Id(d) if syms.as_str(d) == "ifndef") && target.kind == operand =>
        {
            return true;
        }
        [kw, target, rest @ ..]
            if matches!(kw.kind, Id(d) if syms.as_str(d) == "define") && target.kind == operand =>
        {
            return !rest.iter().any(|t| t.kind == operand);
        }
        _ => {}
    }
    let Some((_, params, body_toks)) = parse_define_header(syms, directive) else {
        return false;
    };
    if let Id(op_sym) = operand
        && params.contains(&op_sym)
    {
        return false;
    }
    let body: Vec<TokKind> = body_toks.iter().map(|t| t.kind).collect();
    wrapper_body_ok(syms, &params, macros, &body, operand, pasted)
}

/// One certification per definition. The stream and the use-site scan
/// must agree about the exact invocations that preserve a boundary.
#[derive(Default)]
pub(super) struct Controls {
    pub(super) calls: FxHashMap<Loc, (Loc, bool)>,
    earliest: FxHashMap<String, Loc>,
    empty_calls: FxHashSet<Loc>,
    empty_zero: FxHashSet<Loc>,
    closed_calls: FxHashSet<Loc>,
}

impl Controls {
    pub(super) fn collect(
        index: &NeutralityIndex<'_>,
        pp: &PpRecord,
        closure: &super::macro_closure::MacroClosure,
    ) -> Self {
        let mut controls = Self::default();
        // Replacement shape and alternative definitions belong to a
        // definition. Retain each individual call's location for the scan.
        let mut closed = FxHashMap::default();
        let mut empty = FxHashMap::default();
        for e in pp.exps().iter().filter(|e| e.name.is_file()) {
            let row = pp.def(e.def);
            let def = &row.def;
            if *closed
                .entry(e.def)
                .or_insert_with(|| super::annotation_uses::closes_declaration(index, row))
            {
                controls.closed_calls.insert(e.end);
            }
            if !def.is_function_like()
                || def.body().next().is_some()
                || e.entry.is_valid()
                || row.source != DefSource::File
                || def.is_variadic()
                || def.params().len() > 1
            {
                continue;
            }
            let control = index.syms.as_str(def.name());
            let numeric = !def.params().is_empty();
            if !*empty.entry(e.def).or_insert_with(|| {
                super::annotation_uses::empty_control(index, pp, control, numeric, closure)
            }) {
                continue;
            }
            controls.calls.insert(e.name, (e.end, numeric));
            if numeric {
                controls.empty_calls.insert(e.end);
                controls.earliest.entry(control.to_owned()).or_insert(e.name);
            } else {
                controls.empty_zero.insert(e.end);
            }
        }
        controls
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Export,
    Deprecated,
    GeneralAttribute,
}

pub(super) struct Request<'a> {
    pub(super) scratch: Option<&'a SourceManager>,
    pub(super) external: &'a mut super::A5Deps,
    pub(super) mode: Mode,
}

struct Sites<'a, 'b> {
    mode: Mode,
    scratch: bool,
    index: &'a NeutralityIndex<'b>,
    pp: &'a PpRecord,
    arms: &'a CondArmMap,
    deps: &'a mut A6Deps,
    shape: &'a super::text_shape::TextShape,
    syms: &'a Interner,
    sm: &'a SourceManager,
    operand: TokKind,
    earliest_def: FxHashMap<TokKind, Loc>,
    prefixes: FxHashSet<Loc>,
    conditions: FxHashMap<Loc, &'a Conditional>,
    uses: Uses,
    used: bool,
    used_deps: A6Deps,
}

/// The MSVC warning operand can contain several adjacent numbers. Only
/// a nonempty run of pp-numbers can be removed with a certified control.
fn numeric_control(code: &[TokKind]) -> Option<(&[TokKind], TokKind)> {
    use TokKind::{Identifier as Id, Punct as P};
    let [args @ .., TokKind::PpNumber, P(Punct::RParen)] = code else { return None };
    let open = args.iter().rposition(|t| *t != TokKind::PpNumber)?;
    let [prev @ .., id @ Id(_), P(Punct::LParen)] = &args[..=open] else { return None };
    Some((prev, *id))
}

fn boundary(code: &[TokKind]) -> bool {
    matches!(code.last(), None | Some(TokKind::Punct(Punct::Semi | Punct::LBrace | Punct::RBrace)))
}

impl Sites<'_, '_> {
    /// A skipped arm has no expansion rows. Recognize a class prefix only
    /// after an earlier empty expansion of that same stable control macro.
    /// Its invocation must itself start at a declaration boundary.
    fn skipped_prefix<'t>(&self, before: &'t [TokKind], at: Loc) -> &'t [TokKind] {
        if let [head @ .., TokKind::Identifier(key)] = before
            && matches!(self.syms.as_str(*key), "class" | "struct")
            && let Some((prev, control)) = numeric_control(head)
            && boundary(prev)
            && let TokKind::Identifier(id) = control
            && let Some(&earlier) = self.shape.controls.earliest.get(self.syms.as_str(id))
            && kiln_ast::decl_order::tu_cmp(self.sm, earlier, at).is_lt()
        {
            return &before[before.len() - 1..];
        }
        before
    }

    /// Only empty warning controls preserve a boundary. A complete
    /// braced declaration may also provide one before a directive.
    fn endpoint(
        &self,
        end: Loc,
        code: &mut Vec<TokKind>,
        context: &mut Context,
        segment_deps: &A6Deps,
    ) {
        use TokKind::{Identifier as Id, Punct as P};
        if self.shape.controls.closed_calls.contains(&end) {
            context.boundary = true;
            context.boundary_deps = A6Deps::None;
            return;
        }
        if self.shape.controls.empty_zero.contains(&end)
            && let [.., Id(_), P(Punct::LParen), P(Punct::RParen)] = code.as_slice()
        {
            code.truncate(code.len() - 3);
        } else if self.shape.controls.empty_calls.contains(&end)
            && let Some((prev, id)) = numeric_control(code)
            && id != self.operand
        {
            code.truncate(prev.len());
        } else {
            return;
        }
        context.boundary = boundary(code);
        context.boundary_deps =
            if context.boundary && code.is_empty() { segment_deps.clone() } else { A6Deps::None };
    }

    fn literal_kind(&self, tok: Token) -> TokKind {
        if self.mode == Mode::Deprecated
            && matches!(tok.kind, TokKind::StringLit(_))
            && !self.sm.span_text(tok.span).is_some_and(|v| v.starts_with('"') && v.ends_with('"'))
        {
            TokKind::Unknown
        } else {
            tok.kind
        }
    }
    fn directive(
        &self,
        hash: Loc,
        directive_toks: &[Token],
        checked_body: bool,
        stack: &mut Vec<Branch>,
        context: &mut Context,
        paren_heads: &mut Vec<general_attribute::ParenHead>,
    ) -> bool {
        match self.mode {
            Mode::Deprecated => {
                let directive: Vec<_> = directive_toks.iter().map(|t| t.kind).collect();
                if !deprecated_annotation::directive_ok(self.syms, self.operand, &directive) {
                    return false;
                }
            }
            Mode::Export => {
                if !directive_positions(
                    self.syms,
                    &self.index.all_macro_names,
                    directive_toks,
                    self.operand,
                    checked_body,
                ) {
                    return false;
                }
            }
            Mode::GeneralAttribute => {
                let directive: Vec<_> = directive_toks.iter().map(|t| t.kind).collect();
                let skipped = self.scratch || stack.iter().any(|arm| !arm.active);
                if !general_attribute::directive_ok(
                    self.syms,
                    self.index,
                    self.pp,
                    &directive,
                    self.operand,
                    &self.uses.wrappers,
                    skipped,
                ) {
                    return false;
                }
            }
        }
        if !self.scratch
            && let Some(row) = self.conditions.get(&hash)
        {
            return switch_arm(
                self.mode,
                stack,
                context,
                paren_heads,
                row.kind(),
                row.outcome() == CondOutcome::Taken,
            );
        }
        if let [first, ..] = directive_toks
            && let TokKind::Identifier(word) = first.kind
        {
            let name = self.syms.as_str(word);
            if let Some(kind) = super::text_shape::conditional(name) {
                return self.scratch
                    && switch_arm(self.mode, stack, context, paren_heads, kind, false);
            }
            if self.scratch && matches!(name, "include" | "include_next" | "import" | "embed") {
                // No recorded child exit exists in the separate source manager.
                context.boundary = false;
                context.boundary_deps = A6Deps::None;
            }
        }
        if !self.scratch {
            let next_boundary = self.shape.after(hash, context.boundary);
            if next_boundary {
                if self.shape.exit_is_clean(hash) {
                    context.boundary_deps =
                        self.shape.site_exclusions(hash).cloned().unwrap_or_default();
                } else if let Some(sd) = self.shape.site_exclusions(hash) {
                    context.boundary_deps.merge(sd);
                }
                context.boundary = true;
            } else {
                context.boundary = false;
                context.boundary_deps = A6Deps::None;
            }
        }
        true
    }

    fn check_candidate(
        &self,
        code: &[TokKind],
        i: usize,
        parsed: bool,
        skipped: Option<Loc>,
    ) -> bool {
        use TokKind::Punct as P;
        let after = &code[i + 1..];
        if self.mode == Mode::Deprecated {
            return deprecated_annotation::site(self.syms, &code[..i], after);
        }
        let before = skipped.map_or(&code[..i], |at| self.skipped_prefix(&code[..i], at));
        // The parse only proves the declaration tail. A different
        // arm can still prepend a specifier to a parsed declaration.
        if parsed
            && boundary(before)
            && after.iter().any(|t| matches!(t, P(Punct::Semi | Punct::LBrace)))
        {
            return true;
        }
        declaration(self.syms, before, after)
    }

    fn check_general_attr_use(
        &mut self,
        tok_kind: TokKind,
        loc: Loc,
        is_wrapper: bool,
        skipped: bool,
        code: &[TokKind],
        paren_heads: &[general_attribute::ParenHead],
    ) -> bool {
        if !skipped
            && !if is_wrapper {
                self.uses.calls.remove(&loc)
            } else {
                self.uses.direct.remove(&loc)
            }
        {
            return false;
        }
        if code == [TokKind::Eod] {
            return false;
        }
        if skipped {
            if !general_attribute::skipped_parens_ok(self.syms, self.index, self.pp, paren_heads) {
                return false;
            }
            // Binding Closure Rule 3: a skipped spelling needs a live
            // definition of that name strictly before it in translation order;
            // otherwise list its outermost non-live arm.
            let has_prior_def = self.earliest_def.get(&tok_kind).is_some_and(|&def_loc| {
                kiln_ast::decl_order::tu_cmp(self.sm, def_loc, loc).is_lt()
            });
            if !has_prior_def && receipt(self.index, self.pp, self.arms, loc, self.deps).is_none() {
                return false;
            }
        }
        self.used = true;
        true
    }

    fn note_paren_head(
        &self,
        kind: TokKind,
        code: &[TokKind],
        paren_heads: &mut Vec<general_attribute::ParenHead>,
        last_closed: &mut Option<general_attribute::ParenHead>,
    ) {
        if self.mode != Mode::GeneralAttribute {
            return;
        }
        match kind {
            TokKind::Punct(Punct::LParen) => {
                let head = match code.last() {
                    Some(TokKind::Identifier(id)) => general_attribute::ParenHead::Ident(*id),
                    Some(TokKind::Punct(Punct::RParen)) => {
                        last_closed.unwrap_or(general_attribute::ParenHead::Unknown)
                    }
                    Some(TokKind::Eod) => general_attribute::ParenHead::Unknown,
                    _ => general_attribute::ParenHead::None,
                };
                paren_heads.push(head);
                *last_closed = None;
            }
            TokKind::Punct(Punct::RParen) => {
                *last_closed = paren_heads.pop();
            }
            _ => {
                *last_closed = None;
            }
        }
    }

    fn check_token(
        &mut self,
        tok: Token,
        stack: &[Branch],
        code: &[TokKind],
        context: &Context,
        paren_heads: &[general_attribute::ParenHead],
        candidates: &mut Vec<(usize, bool, Option<Loc>)>,
    ) -> bool {
        if self.uses.pasted.contains(&tok.kind) && stack.iter().any(|arm| !arm.active) {
            return false;
        }
        if self.uses.wrappers.contains(&tok.kind) {
            if self.mode == Mode::GeneralAttribute {
                let skipped = self.scratch || stack.iter().any(|arm| !arm.active);
                if !self.check_general_attr_use(
                    tok.kind,
                    tok.span.lo,
                    true,
                    skipped,
                    code,
                    paren_heads,
                ) {
                    return false;
                }
            } else if context.parens != Some(0)
                || !context.boundary
                || (stack.iter().all(|arm| arm.active) && !self.uses.calls.remove(&tok.span.lo))
            {
                return false;
            } else {
                self.used_deps.merge(&context.boundary_deps);
                self.used = true;
            }
        }
        if tok.kind == self.operand {
            if self.mode == Mode::GeneralAttribute {
                let skipped = self.scratch || stack.iter().any(|arm| !arm.active);
                if !self.check_general_attr_use(
                    tok.kind,
                    tok.span.lo,
                    false,
                    skipped,
                    code,
                    paren_heads,
                ) {
                    return false;
                }
            } else {
                if context.parens != Some(0)
                    || (self.mode == Mode::Deprecated && context.brackets != 0)
                {
                    return false;
                }
                let skipped =
                    (self.scratch || stack.iter().any(|arm| !arm.active)).then_some(tok.span.lo);
                if skipped.is_none() && !self.uses.direct.remove(&tok.span.lo) {
                    return false;
                }
                if code == [TokKind::Eod] {
                    return false;
                }
                candidates.push((code.len(), self.prefixes.contains(&tok.span.lo), skipped));
                self.used = true;
            }
        }
        true
    }

    fn scan(&mut self, mut lexer: Lexer<'_>, entry: bool, entry_deps: Option<&A6Deps>) -> bool {
        use TokKind::Punct as P;
        lexer.set_keep_comments(false);
        lexer.set_record_comments(false);
        let init_deps = if entry { entry_deps.cloned().unwrap_or_default() } else { A6Deps::None };
        let mut context =
            Context { parens: Some(0), brackets: 0, boundary: entry, boundary_deps: init_deps };
        let mut segment_deps = context.boundary_deps.clone();
        let mut stack: Vec<Branch> = Vec::new();
        let mut paren_heads: Vec<general_attribute::ParenHead> = Vec::new();
        let mut last_closed: Option<general_attribute::ParenHead> = None;
        let mut code = Vec::new();
        if !entry {
            code.push(TokKind::Eod);
        }
        let mut candidates = Vec::new();
        loop {
            let tok = lexer.next();
            if !tok.is_eof()
                && (tok.kind != P(Punct::Hash) || !tok.flags.contains(TokFlags::START_OF_LINE))
            {
                if !self.check_token(tok, &stack, &code, &context, &paren_heads, &mut candidates) {
                    return false;
                }
                self.note_paren_head(tok.kind, &code, &mut paren_heads, &mut last_closed);
                context.token(tok.kind);
                code.push(self.literal_kind(tok));
                if !self.scratch && tok.kind == P(Punct::RParen) && context.parens == Some(0) {
                    self.endpoint(tok.span.lo, &mut code, &mut context, &segment_deps);
                }
                continue;
            }
            for (i, parsed, skipped) in candidates.drain(..) {
                if !self.check_candidate(&code, i, parsed, skipped) {
                    return false;
                }
                if !code[..i]
                    .iter()
                    .any(|t| matches!(t, P(Punct::Semi | Punct::LBrace | Punct::RBrace)))
                {
                    self.used_deps.merge(&segment_deps);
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
            let mut directive_toks = Vec::new();
            let mut checked_body = false;
            loop {
                let token = lexer.next();
                if token.is_eof() || token.kind == TokKind::Eod {
                    break;
                }
                if token.kind == self.operand {
                    checked_body |= self.uses.bodies.remove(&token.span.lo);
                }
                directive_toks.push(token);
            }
            lexer.set_in_directive(false);
            if !self.directive(
                tok.span.lo,
                &directive_toks,
                checked_body,
                &mut stack,
                &mut context,
                &mut paren_heads,
            ) {
                return false;
            }
            last_closed = None;
            code.clear();
            segment_deps = context.boundary_deps.clone();
            if !context.boundary {
                code.push(TokKind::Eod);
            }
        }
    }
}

fn earliest_live_def(index: &NeutralityIndex<'_>, name: &str) -> Option<Loc> {
    let sm = index.sm;
    let defs = index.defs_by_name.get(name)?;
    let mut best: Option<Loc> = None;
    for d in defs {
        if d.source != DefSource::File {
            continue;
        }
        best = Some(match best {
            None => d.hash,
            Some(prev) if kiln_ast::decl_order::tu_cmp(sm, d.hash, prev).is_lt() => d.hash,
            Some(prev) => prev,
        });
    }
    best
}

pub(super) fn positions(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
    arms: &CondArmMap,
    deps: &mut A6Deps,
    request: &mut Request<'_>,
) -> bool {
    positions_inner(ast, index, pp, name, arms, deps, request, None)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn positions_inner(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
    arms: &CondArmMap,
    deps: &mut A6Deps,
    request: &mut Request<'_>,
    wrappers_out: Option<&mut Vec<String>>,
) -> bool {
    let sm = index.sm;
    let syms = Interner::new();
    let Some(placement) = ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || {
        super::super::source_instances(sm, pp)
    }) else {
        return false;
    };
    // An independent query reuses the same skipped headers as placement.
    // During index construction the caller supplies them to avoid recursion.
    let scratch = request.scratch.or_else(|| {
        if pp.skipped_inclusions().is_empty() {
            return None;
        }
        super::a7::scope(ast, sm, pp, placement, false, false).skipped_sources.as_deref()
    });
    let closure = super::macro_record::get(placement, ast, sm, pp, scratch);
    let Some(uses) = Uses::read(
        index,
        pp,
        name,
        &syms,
        arms,
        deps,
        closure,
        request.mode == Mode::GeneralAttribute,
    ) else {
        return false;
    };
    let shape = placement
        .text_shape(|| super::text_shape::TextShape::build(index, pp, closure, arms, scratch));
    let wrappers = closure.spellers(name);
    if request.mode == Mode::Deprecated
        && (!wrappers.is_empty() || !shape.brackets_balanced(closure))
        || !shape.allows(closure, name)
        || wrappers.iter().any(|&m| !shape.allows(closure, closure.name(m)))
    {
        return false;
    }
    if let Some(out) = wrappers_out {
        out.extend(wrappers.iter().map(|&m| closure.name(m).to_owned()));
    }
    let operand = TokKind::Identifier(syms.intern(name));
    let mut earliest_def = FxHashMap::default();
    if request.mode == Mode::GeneralAttribute {
        if let Some(loc) = earliest_live_def(index, name) {
            earliest_def.insert(operand, loc);
        }
        for &m in wrappers {
            let wname = closure.name(m);
            if let Some(loc) = earliest_live_def(index, wname) {
                earliest_def.insert(TokKind::Identifier(syms.intern(wname)), loc);
            }
        }
    }
    if request.mode == Mode::GeneralAttribute {
        deps.merge(&shape.exclusions);
    }
    for ext_name in &shape.external {
        request.external.merge(&super::A5Deps::single(ext_name));
    }
    let mut sites = Sites {
        mode: request.mode,
        scratch: false,
        index,
        pp,
        arms,
        deps,
        shape,
        uses,
        syms: &syms,
        sm,
        operand,
        earliest_def,
        prefixes: FxHashSet::default(),
        conditions: pp.conds().iter().map(|row| (row.hash, row)).collect(),
        used: false,
        used_deps: A6Deps::None,
    };
    for (decl, ext) in ast.decl_extents.iter() {
        let kind = ast.decls.get(decl).kind();
        if kind == DeclKind::Var
            && !sites.uses.products.is_empty()
            && let Some(id) = ast.decls.get(decl).name().as_ident()
            && let call = sm.expansion_loc(ext.name.lo)
            && sites.uses.products.get(&call).is_some_and(|n| n == ast.symbols().as_str(id))
        {
            sites.uses.products.remove(&call);
            sites.used = true;
        }
        if kind.is_function() || kind == DeclKind::Var {
            let start = sm.expansion_loc(ext.full.lo);
            if sites.uses.direct.contains(&start) {
                sites.prefixes.insert(start);
            }
        }
    }
    let roots = pp.main_file().into_iter().chain(pp.prefix_main_files().iter().copied());
    let includes = pp.incs().iter().filter_map(|inc| match inc.outcome {
        IncOutcome::Entered { base } => Some((inc.file?, base)),
        _ => None,
    });
    for (file, base) in roots.map(|f| (f, sm.loc(f, 0))).chain(includes) {
        let text = sm.text(file);
        if sites.uses.bases.contains(&base)
            || shape.odd(file)
            || text.contains(name)
            || wrappers.iter().any(|&m| text.contains(closure.name(m)))
        {
            #[cfg(test)]
            super::text_shape::cost::BYTES.with(|n| n.set(n.get() + text.len()));
            if !sites.scan(
                Lexer::new(sm, &syms, file, base, index.opts),
                shape.entry(file),
                shape.entry_exclusions(file),
            ) {
                return false;
            }
        }
    }
    if (request.mode == Mode::Deprecated && !sites.used)
        || !sites.uses.products.is_empty()
        || !sites.uses.complete()
    {
        return false;
    }
    if request.mode == Mode::Deprecated
        && let Some(sm) = scratch
    {
        sites.scratch = true;
        sites.sm = sm;
        sites.prefixes.clear();
        if !sm.file_ids().all(|file| {
            (!shape.odd_scratch(file) && !sm.text(file).contains(name))
                || sites.scan(Lexer::new(sm, &syms, file, sm.loc(file, 0), index.opts), true, None)
        }) {
            return false;
        }
    }
    let used_deps = sites.used_deps;
    deps.merge(&used_deps);
    true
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

/// An include guard on a defining path is exempt ONLY IF its macro's sole
/// definition in the record is the guard's own `#define` inside the guarded
/// region, with no other live or skipped `#define`, `#undef`, or stack/pragma
/// event (Binding Closure Rule 2).
fn is_strict_include_guard(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    syms: &Interner,
    opener: &Conditional,
    list: &ChainDirList,
) -> bool {
    if !opener.is_guard() || list.explicit_arms.len() != 1 || list.has_else {
        return false;
    }
    let Some(tokens) = range_tokens(index.sm, syms, index.opts, opener.cond, opener.end, true)
    else {
        return false;
    };
    let guard_name = match (opener.kind(), tokens.as_slice()) {
        (CondKind::Ifndef, [t]) => match t.kind {
            TokKind::Identifier(id) => syms.as_str(id),
            _ => return false,
        },
        (CondKind::If, [bang, def_kw, name_tok])
            if bang.kind == TokKind::Punct(Punct::Exclaim)
                && matches!(def_kw.kind, TokKind::Identifier(d) if syms.as_str(d) == "defined") =>
        {
            match name_tok.kind {
                TokKind::Identifier(id) => syms.as_str(id),
                _ => return false,
            }
        }
        (CondKind::If, [bang, def_kw, open, name_tok, close])
            if bang.kind == TokKind::Punct(Punct::Exclaim)
                && matches!(def_kw.kind, TokKind::Identifier(d) if syms.as_str(d) == "defined")
                && open.kind == TokKind::Punct(Punct::LParen)
                && close.kind == TokKind::Punct(Punct::RParen) =>
        {
            match name_tok.kind {
                TokKind::Identifier(id) => syms.as_str(id),
                _ => return false,
            }
        }
        _ => return false,
    };
    let Some([sole_def]) = index.defs_by_name.get(guard_name).map(Vec::as_slice) else {
        return false;
    };
    let Some((guard_base, _)) = index.sm.entry_bounds(opener.hash) else {
        return false;
    };
    let Some((def_base, _)) = index.sm.entry_bounds(sole_def.hash) else {
        return false;
    };
    // `opener.is_guard()` already establishes that no tokens or directives
    // precede `opener` or follow its `#endif` in `guard_base`, so a definition
    // in `guard_base` is necessarily a file definition inside the guarded region.
    def_base == guard_base
        && !pp.undefs().iter().any(|r| index.syms.as_str(r.name) == guard_name)
        && !pp.skipped_macros().iter().any(|r| r.name() == Some(guard_name))
        && !index.has_live_push_pop(guard_name)
        && !index.skipped_pragmas().has_unconditional(guard_name)
        && !index.skipped_pragmas().has_named_skipped(guard_name)
}

/// Definitions alone do not cover a selection in which no arm defines
/// the name. Charge the untaken alternatives of the live provider too.
pub(super) fn selector_receipts(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
    at: Loc,
    deps: &mut A6Deps,
) -> Option<()> {
    selector_receipts_inner(index, pp, arms, name, at, deps, true, true)
}

/// Definitions alone do not cover a selection in which no arm defines the
/// name, or in which an enclosing conditional around an `#include` on the
/// path from the main file drops the defining file. Charge every non-live arm
/// of every non-exempt conditional along the full defining path (Rule 2).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn selector_receipts_inner(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
    mut at: Loc,
    deps: &mut A6Deps,
    allow_self_ifndef: bool,
    require_known: bool,
) -> Option<()> {
    let sm = index.sm;
    let syms = Interner::new();
    let mut helpers = FxHashSet::default();
    let mut visited_chains = FxHashSet::default();
    loop {
        let (base, _) = sm.entry_bounds(at)?;
        for active in condition_stack(sm, pp, base, at) {
            let active_row = pp.cond(active);
            if active_row.outcome() != CondOutcome::Taken {
                return None;
            }
            let chain = active_row.opener()?;
            if !visited_chains.insert(chain) {
                continue;
            }
            let opener = pp.cond(chain);
            let list = arms.chain_arms.get(&chain)?;
            let end = pp.cond(list.endif?);
            if is_strict_include_guard(index, pp, &syms, opener, list) {
                continue;
            }
            // The export/attribute name itself remains in A5. A guarded
            // override of that name is not a separate platform choice.
            if allow_self_ifndef
                && opener.kind() == CondKind::Ifndef
                && list.explicit_arms.len() == 1
                && matches!(
                    range_tokens(sm, &syms, index.opts, opener.cond, opener.end, true)?.as_slice(),
                    [t] if t.kind == TokKind::Identifier(syms.intern(name))
                )
            {
                continue;
            }
            if allow_self_ifndef && !list.has_else && adjacent_fallback(index, pp, name, end.end) {
                for &arm in &list.explicit_arms {
                    if arm != active {
                        deps.insert_lookup(arms.arm_target(sm, pp, chain, arm));
                    }
                }
            } else {
                let targets = arms.non_live_arms_of_chain(sm, pp, chain);
                if matches!(targets, A6Deps::Unknown | A6Deps::Conflict) {
                    return None;
                }
                deps.merge(&targets);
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
        at = sm.include_loc(base);
        if !at.is_valid() {
            break;
        }
    }
    for helper in helpers {
        if require_known {
            if macro_state_changes(index, pp, helper) {
                return None;
            }
        } else {
            if live_macro_state_changes(index, pp, helper) {
                return None;
            }
            index.skipped_pragmas().receipt_for(index, pp, arms, helper, deps)?;
        }
        for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(helper)) {
            receipt(index, pp, arms, row.hash, deps)?;
        }
        if let Some(helper_defs) = index.defs_by_name.get(helper) {
            for hd in helper_defs {
                if hd.source != DefSource::File {
                    continue;
                }
                let mut hat = hd.hash;
                loop {
                    let (hbase, _) = sm.entry_bounds(hat)?;
                    for hactive in condition_stack(sm, pp, hbase, hat) {
                        let hrow = pp.cond(hactive);
                        if hrow.outcome() != CondOutcome::Taken {
                            return None;
                        }
                        let hchain = hrow.opener()?;
                        let hopener = pp.cond(hchain);
                        let hlist = arms.chain_arms.get(&hchain)?;
                        if !is_strict_include_guard(index, pp, &syms, hopener, hlist) {
                            let targets = arms.non_live_arms_of_chain(sm, pp, hchain);
                            if matches!(targets, A6Deps::Unknown | A6Deps::Conflict) {
                                return None;
                            }
                            deps.merge(&targets);
                        }
                    }
                    hat = sm.include_loc(hbase);
                    if !hat.is_valid() {
                        break;
                    }
                }
            }
        }
    }
    if require_known {
        matches!(deps, A6Deps::Known(_)).then_some(())
    } else {
        matches!(deps, A6Deps::Known(_) | A6Deps::None).then_some(())
    }
}

fn close_general_binding_closure(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
    parts: &BTreeSet<String>,
    wrappers: &[String],
    deps: &mut A6Deps,
) -> Option<()> {
    let syms = Interner::new();
    let mut closure_names: BTreeSet<String> = BTreeSet::new();
    closure_names.insert(name.to_owned());
    closure_names.extend(parts.iter().cloned());
    let mut wrapper_body_idents: BTreeSet<String> = BTreeSet::new();
    for w in wrappers {
        closure_names.insert(w.clone());
        if let Some(wdefs) = index.defs_by_name.get(w.as_str()) {
            for wd in wdefs {
                if wd.source != DefSource::File {
                    return None;
                }
                for tok in wd.def.body() {
                    if let TokKind::Identifier(id) = tok.kind
                        && !wd.def.params().contains(&id)
                    {
                        wrapper_body_idents.insert(index.syms.as_str(id).to_owned());
                    }
                }
                selector_receipts_inner(index, pp, arms, w, wd.hash, deps, false, false)?;
            }
        }
        for row in pp.skipped_macros().iter().filter(|r| r.name() == Some(w.as_str())) {
            if row.is_define() {
                let tokens = skipped_define_tokens(index, &syms, row, w)?;
                for tok in tokens.into_iter().skip(3) {
                    if let TokKind::Identifier(id) = tok.kind {
                        wrapper_body_idents.insert(syms.as_str(id).to_owned());
                    }
                }
            }
        }
    }
    let extra_idents: Vec<String> =
        wrapper_body_idents.iter().filter(|id| !closure_names.contains(*id)).cloned().collect();
    closure_names.extend(wrapper_body_idents);

    // Rules 1 & 2 over the entire binding closure `N`: live `#undef` / stack
    // events refuse; skipped `#undef` and skipped `#pragma`/`_Pragma`/`__pragma`
    // events receipt their outermost non-live arm (or refuse if no fixed arm).
    for sym_name in &closure_names {
        if live_macro_state_changes(index, pp, sym_name) {
            return None;
        }
        for row in pp
            .skipped_macros()
            .iter()
            .filter(|r| r.is_undef() && r.name() == Some(sym_name.as_str()))
        {
            receipt(index, pp, arms, row.hash, deps)?;
        }
        index.skipped_pragmas().receipt_for(index, pp, arms, sym_name, deps)?;
    }

    // Extra identifiers in wrapper replacement lists (e.g. sibling attribute
    // macros in an attribute combiner): receipt their skipped `#define`s and
    // defining paths as well.
    for extra in &extra_idents {
        for row in
            pp.skipped_macros().iter().filter(|r| r.is_define() && r.name() == Some(extra.as_str()))
        {
            receipt(index, pp, arms, row.hash, deps)?;
        }
        if let Some(edefs) = index.defs_by_name.get(extra.as_str()) {
            for ed in edefs {
                if ed.source == DefSource::File {
                    selector_receipts_inner(index, pp, arms, extra, ed.hash, deps, false, false)?;
                }
            }
        }
    }
    Some(())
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
    let definitions = index.defs_by_name.get(name)?;
    if live_macro_state_changes(index, pp, name) {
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
        let kind = general_attribute::replacement_with_parts(
            index.sm,
            index.syms,
            d.def.body(),
            &mut parts,
        )?;
        all_live_visibility &= kind == Annotation::Visibility;
        has_non_empty |= kind != Annotation::Empty;
        has_dll |= kind == Annotation::Dll;
    }
    let mut deps = A6Deps::None;
    let mut has_skipped = false;
    let mut has_skipped_undef = false;
    let syms = Interner::new();
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        if row.is_undef() {
            has_skipped_undef = true;
            receipt(index, pp, arms, row.hash, &mut deps)?;
            continue;
        }
        if row.is_function_like() {
            return None;
        }
        let tokens = skipped_define_tokens(index, &syms, row, name)?;
        let kind = general_attribute::replacement_with_parts(
            index.sm,
            &syms,
            tokens.into_iter().skip(3),
            &mut parts,
        )?;
        has_non_empty |= kind != Annotation::Empty;
        has_dll |= kind == Annotation::Dll;
        has_skipped = true;
        receipt(index, pp, arms, row.hash, &mut deps)?;
    }
    if !has_non_empty || (has_dll && (!has_skipped || has_skipped_undef)) {
        return None;
    }
    let mode = if has_dll {
        if !all_live_visibility || macro_state_changes(index, pp, name) {
            return None;
        }
        for part in ["__attribute__", "visibility", "__declspec", "dllimport", "dllexport"] {
            parts.insert(part.to_owned());
        }
        Mode::Export
    } else {
        Mode::GeneralAttribute
    };
    let mut wrappers = Vec::new();
    if !positions_inner(
        ast,
        index,
        pp,
        name,
        arms,
        &mut deps,
        &mut Request { scratch, external, mode },
        Some(&mut wrappers),
    ) {
        return None;
    }
    for d in definitions {
        selector_receipts_inner(
            index,
            pp,
            arms,
            name,
            d.hash,
            &mut deps,
            true,
            mode == Mode::Export,
        )?;
    }
    if mode == Mode::GeneralAttribute {
        close_general_binding_closure(index, pp, arms, name, &parts, &wrappers, &mut deps)?;
    }
    let part_refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    helpers_inner(index, pp, arms, &mut deps, &part_refs, mode == Mode::GeneralAttribute)?;
    matches!(deps, A6Deps::Known(_)).then_some(deps)
}

pub(super) fn helpers(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    deps: &mut A6Deps,
    parts: &[&str],
) -> Option<()> {
    helpers_inner(index, pp, arms, deps, parts, false)
}

fn helpers_inner(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    deps: &mut A6Deps,
    parts: &[&str],
    allow_skipped_state_changes: bool,
) -> Option<()> {
    let syms = Interner::new();
    for &part in parts {
        let state_blocked = if allow_skipped_state_changes {
            live_macro_state_changes(index, pp, part)
        } else {
            macro_state_changes(index, pp, part)
        };
        if index.defs_by_name.contains_key(part)
            || state_blocked
            || definition_tests_operand(index, pp, part)
            || (matches!(part, "__declspec" | "__attribute__")
                && general_attribute::cond_mentions(index, pp, part))
        {
            return None;
        }
        // System headers may carry a legacy empty __attribute__(x) shim.
        // Its exact skipped arm must stay excluded, too.
        for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(part)) {
            if row.is_undef() {
                if allow_skipped_state_changes {
                    receipt(index, pp, arms, row.hash, deps)?;
                    continue;
                }
                return None;
            }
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
        if entry.platform_def || entry.cmdline || entry.defined_in_prefix {
            continue;
        }
        let Some(live) = &entry.live_first_canon else { continue };
        let clean_state = !entry.has_undef && !table.pragma_pushed_or_popped.contains(&sym);
        let deprecated_eligible =
            entry.has_alias_def && clean_state && entry.is_open() && !entry.non_annotation_def;
        let general_attr_eligible = !live.func_like
            && !entry.non_annotation_def
            && (entry.has_alias_def
                || entry.has_undef
                || table.pragma_pushed_or_popped.contains(&sym))
            && general_attribute::annotation(syms, &live.tokens).is_some();
        let body_builtin_eligible = entry.has_alias_def
            && clean_state
            && live.func_like
            && super::body_builtin_call::canon_candidate(syms, live);
        if !deprecated_eligible && !general_attr_eligible && !body_builtin_eligible {
            continue;
        }
        let name = syms.as_str(sym);
        let scope = index.get_or_insert_with(|| NeutralityIndex::new(ast, sm, pp));
        let mut external = super::A5Deps::None;
        let proof = if deprecated_eligible && live.func_like {
            deprecated_annotation::prove(ast, scope, pp, arms, name, Some(scratch), &mut external)
        } else if general_attr_eligible {
            prove(ast, scope, pp, arms, name, Some(scratch), &mut external)
        } else {
            None
        };
        // Only the deprecation proof can certify an annotation in a function head.
        let proved_deprecation = live.func_like && proof.is_some();
        let proof = proof.or_else(|| {
            body_builtin_eligible
                .then(|| super::body_builtin_call::prove(ast, scope, pp, arms, name, Some(scratch)))
                .flatten()
        });
        if let Some(deps @ (A6Deps::Known(_) | A6Deps::None)) = proof {
            entry.has_alias_def = false;
            let names: BTreeSet<String> =
                entry.is_open().then(|| name.to_owned()).into_iter().collect();
            let mut evidence = super::A5Deps::Known(names, deps.into_waiver().map(Box::new));
            evidence.merge(&external);
            entry.proved_deprecation = proved_deprecation;
            entry.annotation_deps = Some(Box::new(evidence));
        }
    }
}
