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
    !index.skipped_defines.contains_key(name)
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

/// Each arm starts from the same lexical context. A closing parenthesis
/// in one skipped sibling cannot balance an opening one in its neighbour.
/// A directive itself never establishes a declaration boundary.
#[derive(Clone, Copy)]
struct Prefix {
    boundary: bool,
    depth: Option<(u32, u32)>,
}

impl Prefix {
    fn merge(&mut self, other: Self) {
        self.boundary &= other.boundary;
        if self.depth != other.depth {
            self.depth = None;
        }
    }

    fn token(&mut self, kind: TokKind) {
        use Punct::{LBrace, LParen, LSquare, RBrace, RParen, RSquare, Semi};
        self.boundary = matches!(kind, TokKind::Punct(Semi | LBrace | RBrace));
        self.depth = self.depth.and_then(|(paren, square)| match kind {
            TokKind::Punct(LParen) => Some((paren.checked_add(1)?, square)),
            TokKind::Punct(RParen) => Some((paren.checked_sub(1)?, square)),
            TokKind::Punct(LSquare) => Some((paren, square.checked_add(1)?)),
            TokKind::Punct(RSquare) => Some((paren, square.checked_sub(1)?)),
            _ => Some((paren, square)),
        });
    }
}

struct Chain {
    entry: Prefix,
    exits: Option<Prefix>,
    has_else: bool,
}

fn transition(
    syms: &Interner,
    directive: &[TokKind],
    prefix: &mut Prefix,
    stack: &mut Vec<Chain>,
) -> Option<()> {
    let Some(TokKind::Identifier(head)) = directive.first() else { return Some(()) };
    match syms.as_str(*head) {
        "if" | "ifdef" | "ifndef" => {
            stack.push(Chain { entry: *prefix, exits: None, has_else: false });
        }
        arm @ ("else" | "elif" | "elifdef" | "elifndef") => {
            let chain = stack.last_mut()?;
            if chain.has_else {
                return None;
            }
            chain.has_else = arm == "else";
            chain.exits.get_or_insert(*prefix).merge(*prefix);
            *prefix = chain.entry;
        }
        "endif" => {
            let chain = stack.pop()?;
            if let Some(exits) = chain.exits {
                prefix.merge(exits);
            }
            if !chain.has_else {
                prefix.merge(chain.entry);
            }
        }
        _ => {}
    }
    Some(())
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
    let mut prefix = Prefix { boundary: true, depth: Some((0, 0)) };
    let mut stack = Vec::new();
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
            transition(&syms, &directive, &mut prefix, &mut stack)?;
            if !prefix.boundary {
                code.push(TokKind::Unknown);
            }
            continue;
        }
        if tok.kind == operand {
            if prefix.depth != Some((0, 0)) {
                return None;
            }
            positions.push(code.len());
        }
        prefix.token(tok.kind);
        if matches!(tok.kind, TokKind::StringLit(_))
            && !sm.span_text(tok.span).is_some_and(|v| v.starts_with('"') && v.ends_with('"'))
        {
            code.push(TokKind::Unknown);
        } else {
            code.push(tok.kind);
        }
    }
    (stack.is_empty()
        && !lexer.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error))
    .then_some(used)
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
