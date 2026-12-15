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
/// opener's context. Only a taken sibling can change the state at #endif.
struct Branch {
    incoming: Context,
    taken: Option<Context>,
    active: bool,
}

fn switch_arm(stack: &mut Vec<Branch>, context: &mut Context, row: &Conditional) -> bool {
    let active = row.outcome() == CondOutcome::Taken;
    if row.kind().is_opener() {
        stack.push(Branch { incoming: *context, taken: None, active });
    } else {
        let Some(branch) = stack.last_mut() else { return false };
        if branch.active {
            branch.taken = Some(*context);
        }
        *context = branch.incoming;
        if row.kind() == CondKind::Endif {
            *context = branch.taken.unwrap_or(*context);
            stack.pop();
        } else {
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
                        && matches!(&directive[..i], [.., Id(ns), Id(_), P(Punct::LBrace)] if syms.as_str(*ns) == "namespace")
                        && declaration(syms, &directive[..i], &directive[i + 1..]) => {}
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
    empty_controls: FxHashMap<TokKind, Loc>,
    conditions: FxHashMap<Loc, &'a Conditional>,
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

    fn scan(&mut self, mut lexer: Lexer<'_>) -> bool {
        use TokKind::{Identifier as Id, Punct as P};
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
                if tok.kind == self.operand {
                    if context.parens != Some(0) {
                        return false;
                    }
                    let skipped = stack.iter().any(|arm| !arm.active).then_some(tok.span.lo);
                    candidates.push((code.len(), self.prefixes.contains(&tok.span.lo), skipped));
                    self.used = true;
                }
                context.token(tok.kind);
                code.push(tok.kind);
                // A recorded empty warning-control call may precede a class.
                // A bare ')' (for instance after sizeof) is never a boundary.
                if tok.kind == P(Punct::RParen)
                    && self.empty_calls.contains(&tok.span.lo)
                    && matches!(
                        code.as_slice(),
                        [.., id @ Id(_), P(Punct::LParen), TokKind::PpNumber, P(Punct::RParen)]
                            if *id != self.operand
                    )
                {
                    code.truncate(code.len() - 4);
                    context.boundary = matches!(
                        code.last(),
                        None | Some(P(Punct::Semi | Punct::LBrace | Punct::RBrace))
                    );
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
            } else if let [Id(word), ..] = directive.as_slice()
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

pub(super) fn positions(ast: &Ast, index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
    let sm = index.sm;
    let syms = Interner::new();
    let mut sites = Sites {
        syms: &syms,
        sm,
        operand: TokKind::Identifier(syms.intern(name)),
        prefixes: FxHashSet::default(),
        empty_calls: FxHashSet::default(),
        empty_controls: FxHashMap::default(),
        conditions: pp.conds().iter().map(|row| (row.hash, row)).collect(),
        used: false,
    };
    let mut expanded = FxHashSet::default();
    for e in pp.exps() {
        if !e.name.is_file() {
            continue;
        }
        let def = &pp.def(e.def).def;
        if index.syms.as_str(def.name()) == name {
            expanded.insert(e.name);
        }
        if def.is_function_like() && def.body().next().is_none() && !e.entry.is_valid() {
            sites.empty_calls.insert(e.end);
            let control = index.syms.as_str(def.name());
            if pp.def(e.def).source == DefSource::File
                && !def.is_variadic()
                && def.params().len() == 1
                && index.defs_by_name.get(control).is_some_and(|defs| defs.len() == 1)
                && !macro_state_changes(pp, index.syms, control)
            {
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
            if expanded.contains(&start) {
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
        if may_spell(index, sm.text(file), name)
            && !sites.scan(Lexer::new(sm, &syms, file, base, index.opts))
        {
            return false;
        }
    }
    sites.used
}

fn receipt(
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
/// the name. Charge the untaken alternatives of the live provider too.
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
        // The export name itself remains in A5. A guarded override
        // of that name is not a separate platform choice.
        if opener.is_guard()
            || (opener.kind() == CondKind::Ifndef
                && list.explicit_arms.len() == 1
                && matches!(range_tokens(sm, &syms, index.opts, opener.cond, opener.end, true)?.as_slice(),
                    [t] if t.kind == TokKind::Identifier(syms.intern(name))))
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
    for d in definitions {
        selector_receipts(index, pp, arms, name, d.hash, &mut deps)?;
    }
    if has_dll {
        if !all_live_visibility || !positions(ast, index, pp, name) {
            return None;
        }
        for part in ["__attribute__", "visibility", "__declspec", "dllimport", "dllexport"] {
            parts.insert(part.to_owned());
        }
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
