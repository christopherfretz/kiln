//! Narrow object-like export annotations. An open annotation still needs A5:
//! excluding a skipped platform arm cannot exclude a command-line override.

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_lex::{Interner, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{CondKind, CondOutcome, Conditional, DefSource, IncOutcome, PpRecord, PpRecordScope};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use super::annotation_uses::Uses;
use super::compiler_call::{definition_tests_operand, skipped_define_tokens};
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
    use Punct::{Colon, ColonColon, Equal, Greater, LBrace, LParen, LSquare, Less, Semi, Star};
    use TokKind::{Identifier as Id, Punct as P};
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

// A single parameter may supply the suffix of an extern variable name.
// Do not let the general declaration recognizer accept a paste in another
// component or in an additional declarator. The expansion record and AST
// independently check the complete product at each invocation.
fn pasted_declarator(syms: &Interner, directive: &[TokKind], i: usize) -> bool {
    use Punct::{HashHash, LBrace, LParen, RBrace, RParen, Semi};
    use TokKind::{Identifier as Id, Punct as P};
    let [Id(_), Id(_), P(LParen), Id(param), P(RParen), Id(ns), Id(_), P(LBrace)] = &directive[..i]
    else {
        return false;
    };
    let [Id(storage), tail @ ..] = &directive[i + 1..] else { return false };
    let Some(pos) = tail.iter().position(|&k| k == P(HashHash)) else { return false };
    let [Id(suffix), P(Semi), P(RBrace), ..] = &tail[pos + 1..] else { return false };
    if syms.as_str(*ns) != "namespace"
        || syms.as_str(*storage) != "extern"
        || param != suffix
        || directive.iter().filter(|&&t| t == P(HashHash)).count() != 1
    {
        return false;
    }
    let [ty @ .., Id(prefix)] = &tail[..pos] else { return false };
    let ty = ty.strip_prefix(&[P(Punct::ColonColon)]).unwrap_or(ty);
    *prefix != *param
        && !ty.is_empty()
        && ty.len() % 2 == 1
        && ty.iter().enumerate().all(|(j, &t)| {
            if j % 2 == 0 {
                matches!(t, Id(id) if id != *param && !super::is_scope_keyword(syms.as_str(id)))
            } else {
                t == P(Punct::ColonColon)
            }
        })
}

fn directive_positions(
    syms: &Interner,
    directive: &[TokKind],
    operand: TokKind,
    pasted: bool,
) -> bool {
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
                        && (if directive.contains(&P(Punct::HashHash)) {
                            pasted && pasted_declarator(syms, directive, i)
                        } else {
                            declaration(syms, &directive[..i], &directive[i + 1..])
                        }) => {}
                _ => return false,
            }
        }
        context.token(kind);
    }
    true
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

struct Sites<'a> {
    shape: &'a super::text_shape::TextShape,
    syms: &'a Interner,
    sm: &'a SourceManager,
    operand: TokKind,
    prefixes: FxHashSet<Loc>,
    conditions: FxHashMap<Loc, &'a Conditional>,
    uses: Uses,
    used: bool,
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

impl Sites<'_> {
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
    fn endpoint(&self, end: Loc, code: &mut Vec<TokKind>, context: &mut Context) {
        use TokKind::{Identifier as Id, Punct as P};
        if self.shape.controls.closed_calls.contains(&end) {
            context.boundary = true;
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
    }

    fn wrapper_use(&mut self, tok: &Token, context: &Context, active: bool) -> bool {
        if self.uses.pasted.contains(&tok.kind) && !active {
            return false;
        }
        !self.uses.wrappers.contains(&tok.kind)
            || (context.parens == Some(0)
                && context.boundary
                && (!active || self.uses.calls.remove(&tok.span.lo)))
    }

    fn scan(&mut self, mut lexer: Lexer<'_>, entry: bool) -> bool {
        use TokKind::Punct as P;
        lexer.set_keep_comments(false);
        lexer.set_record_comments(false);
        let mut context = Context { parens: Some(0), boundary: entry };
        let mut stack: Vec<Branch> = Vec::new();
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
                if !self.wrapper_use(&tok, &context, stack.iter().all(|arm| arm.active)) {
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
                let before = skipped.map_or(&code[..i], |at| self.skipped_prefix(&code[..i], at));
                // The parse only proves the declaration tail. A different
                // arm can still prepend a specifier to a parsed declaration.
                if parsed
                    && boundary(before)
                    && after.iter().any(|t| matches!(t, P(Punct::Semi | Punct::LBrace)))
                {
                    continue;
                }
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
            let mut checked_body = false;
            loop {
                let token = lexer.next();
                if token.is_eof() || token.kind == TokKind::Eod {
                    break;
                }
                if token.kind == self.operand {
                    checked_body = self.uses.bodies.remove(&token.span.lo);
                }
                directive.push(token.kind);
            }
            lexer.set_in_directive(false);
            if !directive_positions(self.syms, &directive, self.operand, checked_body) {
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
            context.boundary = self.shape.after(tok.span.lo, context.boundary);
            code.clear();
            if !context.boundary {
                code.push(TokKind::Eod);
            }
        }
    }
}

pub(super) fn positions(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
    arms: &CondArmMap,
    deps: &mut A6Deps,
    external: &mut super::A5Deps,
) -> bool {
    let sm = index.sm;
    let syms = Interner::new();
    let Some(placement) = ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || {
        super::super::source_instances(sm, pp)
    }) else {
        return false;
    };
    let closure = super::macro_record::get(placement, ast, sm, pp);
    let Some(uses) = Uses::read(index, pp, name, &syms, arms, deps, closure) else { return false };
    let shape =
        placement.text_shape(|| super::text_shape::TextShape::build(index, pp, closure, arms));
    let wrappers = closure.spellers(name);
    if !shape.allows(closure, name)
        || wrappers.iter().any(|&m| !shape.allows(closure, closure.name(m)))
    {
        return false;
    }
    let mut sites = Sites {
        shape,
        uses,
        syms: &syms,
        sm,
        operand: TokKind::Identifier(syms.intern(name)),
        prefixes: FxHashSet::default(),
        conditions: pp.conds().iter().map(|row| (row.hash, row)).collect(),
        used: false,
    };
    deps.merge(&shape.exclusions);
    for name in &shape.external {
        external.merge(&super::A5Deps::single(name));
    }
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
            if !sites.scan(Lexer::new(sm, &syms, file, base, index.opts), shape.entry(file)) {
                return false;
            }
        }
    }
    sites.used && sites.uses.products.is_empty() && sites.uses.complete()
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
    external: &mut super::A5Deps,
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
    if !dll || !positions(ast, index, pp, name, arms, &mut deps, external) {
        return None;
    }
    for d in definitions {
        selector_receipts(index, pp, arms, name, d.hash, &mut deps)?;
    }
    for part in ["__attribute__", "visibility", "__declspec", "dllimport", "dllexport"] {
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
        let mut external = super::A5Deps::None;
        if entry.is_open()
            && entry.has_alias_def
            && !entry.non_annotation_def
            && !entry.platform_def
            && !entry.has_undef
            && !entry.cmdline
            && !entry.defined_in_prefix
            && !table.pragma_pushed_or_popped.contains(&sym)
            && entry
                .live_first_canon
                .as_ref()
                .is_some_and(|def| annotation(syms, &def.tokens) == Some(Annotation::Visibility))
            && let Some(arms @ A6Deps::Known(_)) = prove(
                ast,
                index.get_or_insert_with(|| NeutralityIndex::new(ast, sm, pp)),
                pp,
                arms,
                syms.as_str(sym),
                &mut external,
            )
        {
            entry.has_alias_def = false;
            let mut deps =
                super::A5Deps::Known([syms.as_str(sym).to_owned()].into(), Some(Box::new(arms)));
            deps.merge(&external);
            entry.annotation_deps = Some(Box::new(deps));
        }
    }
}
