//! Narrow object-like export annotations. An open annotation still needs A5:
//! excluding a skipped platform arm cannot exclude a command-line override.

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_lex::{Interner, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{CondKind, CondOutcome, Conditional, DefSource, IncOutcome, PpRecord, PpRecordScope};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{FileId, Loc, SourceManager};

use super::annotation_paste::Macros;
use super::annotation_uses::Uses;
use super::compiler_call::{definition_tests_operand, may_spell, skipped_define_tokens};
use super::deprecated_annotation;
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
    let [Id(ty), remaining @ ..] = tail else {
        return false;
    };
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
        let [P(Greater), more @ ..] = rest else {
            return false;
        };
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
    brackets: Option<usize>,
    boundary: bool,
}

impl Context {
    fn at_top(self) -> bool {
        self.parens == Some(0) && self.brackets == Some(0)
    }

    fn token(&mut self, kind: TokKind) {
        use TokKind::Punct as P;
        match kind {
            P(Punct::LSquare) => self.brackets = self.brackets.map(|n| n + 1),
            P(Punct::RSquare) => self.brackets = self.brackets.and_then(|n| n.checked_sub(1)),
            P(Punct::LParen) => self.parens = self.parens.map(|n| n + 1),
            P(Punct::RParen) => self.parens = self.parens.and_then(|n| n.checked_sub(1)),
            _ => {}
        }
        self.boundary = matches!(kind, P(Punct::Semi | Punct::LBrace | Punct::RBrace));
    }
}

/// Inspect skipped operands too, but never splice their tokens or
/// parenthesis depth into the live stream. Each sibling starts with the
/// opener's context. Export uses the taken exit. Deprecation requires
/// every sibling, including an implicit else, to agree on both depths.
struct Branch {
    incoming: Context,
    taken: Option<Context>,
    common_depth: Option<(usize, usize)>,
    active: bool,
    all_boundaries: bool,
    has_else: bool,
}

fn switch_arm(
    stack: &mut Vec<Branch>,
    context: &mut Context,
    kind: CondKind,
    active: bool,
    strict: bool,
    nested_arm: &mut bool,
) -> bool {
    if kind.is_opener() {
        stack.push(Branch {
            incoming: *context,
            taken: None,
            common_depth: None,
            active,
            all_boundaries: true,
            has_else: false,
        });
    } else {
        let Some(branch) = stack.last_mut() else {
            return false;
        };
        if strict {
            // In an unrelated file both alternatives may finish the same
            // call (or start one). No branch can supply another's depth.
            let (Some(p), Some(b)) = (context.parens, context.brackets) else {
                return false;
            };
            if *branch.common_depth.get_or_insert((p, b)) != (p, b) {
                return false;
            }
            if kind == CondKind::Endif
                && !branch.has_else
                && (branch.incoming.parens != Some(p) || branch.incoming.brackets != Some(b))
            {
                return false;
            }
            *nested_arm |= !context.at_top() || !branch.incoming.at_top();
        }
        branch.all_boundaries &= context.boundary && context.parens == Some(0);
        if branch.active {
            branch.taken = Some(*context);
        }
        *context = branch.incoming;
        if kind == CondKind::Endif {
            *context = branch.taken.unwrap_or(*context);
            if let Some((p, b)) = branch.common_depth {
                context.parens = Some(p);
                context.brackets = Some(b);
            }
            context.boundary = branch.all_boundaries
                && (branch.has_else
                    || (branch.incoming.boundary && branch.incoming.parens == Some(0)));
            stack.pop();
        } else {
            if branch.has_else {
                return false;
            }
            branch.has_else = kind == CondKind::Else;
            branch.active = active;
        }
    }
    true
}

fn directive_positions(syms: &Interner, directive: &[TokKind], operand: TokKind) -> bool {
    use TokKind::{Identifier as Id, Punct as P};
    let mut context = Context { parens: Some(0), brackets: Some(0), boundary: true };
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
    macros: Option<Macros>,
    scratch: bool,
    nested_arm: bool,
    prefixes: FxHashSet<Loc>,
    uses: Uses,
    empty_zero: FxHashSet<Loc>,
    closed_calls: FxHashSet<Loc>,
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

    fn directive(
        &mut self,
        directive: &[TokKind],
        hash: Loc,
        stack: &mut Vec<Branch>,
        context: &mut Context,
    ) -> bool {
        use TokKind::Identifier as Id;
        let strict = self.macros.is_some();
        if strict {
            if !deprecated_annotation::directive_ok(self.syms, self.operand, directive) {
                return false;
            }
        } else if !directive_positions(self.syms, directive, self.operand) {
            return false;
        }
        if let Some(row) = self.conditions.get(&hash) {
            return switch_arm(
                stack,
                context,
                row.kind(),
                row.outcome() == CondOutcome::Taken,
                strict,
                &mut self.nested_arm,
            );
        }
        let [Id(word), ..] = directive else {
            return true;
        };
        let kind = match self.syms.as_str(*word) {
            "if" | "ifdef" | "ifndef" => CondKind::If,
            "elif" | "elifdef" | "elifndef" => CondKind::Elif,
            "else" => CondKind::Else,
            "endif" => CondKind::Endif,
            // A header could place its first annotation in the caller's
            // outstanding argument list, even through another include.
            "include" | "include_next" | "import" if strict => return context.at_top(),
            _ => return true,
        };
        self.scratch && switch_arm(stack, context, kind, false, true, &mut self.nested_arm)
    }

    fn fragment(
        &self,
        code: &[TokKind],
        candidates: &[(usize, bool, Option<Loc>)],
        skipped: bool,
        numbers: &[kiln_source::symbol::Symbol],
    ) -> bool {
        use TokKind::Punct as P;
        if let Some(macros) = &self.macros {
            let TokKind::Identifier(id) = self.operand else {
                return false;
            };
            if skipped && macros.may_form(self.syms, code, numbers, self.syms.as_str(id)) {
                return false;
            }
            return candidates.iter().all(|&(i, _, _)| {
                deprecated_annotation::site(self.syms, &code[..i], &code[i + 1..])
            });
        }
        candidates.iter().all(|&(i, parsed, skipped)| {
            let after = &code[i + 1..];
            if parsed && after.iter().any(|t| matches!(t, P(Punct::Semi | Punct::LBrace))) {
                return true;
            }
            let before = skipped.map_or(&code[..i], |at| self.skipped_prefix(&code[..i], at));
            declaration(self.syms, before, after)
        })
    }

    fn read_directive(&mut self, lexer: &mut Lexer<'_>, name: &str) -> Option<Vec<TokKind>> {
        use TokKind::Identifier as Id;
        let mut numbers = Vec::new();
        lexer.set_in_directive(true);
        let mut directive = Vec::new();
        loop {
            let token = lexer.next();
            if token.is_eof() || token.kind == TokKind::Eod {
                break;
            }
            if self.macros.is_some() && token.kind == TokKind::PpNumber {
                let text = self.sm.span_text(token.span)?;
                numbers.push(self.syms.intern(text));
            }
            if token.kind == self.operand {
                self.uses.bodies.remove(&token.span.lo);
            }
            directive.push(token.kind);
        }
        lexer.set_in_directive(false);
        if let Some(macros) = &self.macros
            && let [Id(head), tail @ ..] = directive.as_slice()
            && matches!(
                self.syms.as_str(*head),
                "if" | "elif" | "include" | "include_next" | "import" | "line" | "pragma"
            )
            && macros.may_form(self.syms, tail, &numbers, name)
        {
            return None;
        }
        Some(directive)
    }

    fn scan(&mut self, index: &NeutralityIndex<'_>, file: FileId, base: Loc, name: &str) -> bool {
        use TokKind::{Identifier as Id, Punct as P};
        self.nested_arm = false;
        let mut lexer = Lexer::new(self.sm, self.syms, file, base, index.opts);
        lexer.set_keep_comments(false);
        lexer.set_record_comments(false);
        let mut context = Context { parens: Some(0), brackets: Some(0), boundary: true };
        let mut stack: Vec<Branch> = Vec::new();
        let mut code = Vec::new();
        let mut numbers = Vec::new();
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
                    if !context.at_top() {
                        return false;
                    }
                    let skipped = stack.iter().any(|arm| !arm.active).then_some(tok.span.lo);
                    if self.macros.is_none()
                        && skipped.is_none()
                        && !self.uses.direct.remove(&tok.span.lo)
                    {
                        return false;
                    }
                    if code.as_slice() == [TokKind::Eod] {
                        return false;
                    }
                    candidates.push((code.len(), self.prefixes.contains(&tok.span.lo), skipped));
                    self.used = true;
                }
                context.token(tok.kind);
                let kind = if self.macros.is_some()
                    && matches!(tok.kind, TokKind::StringLit(_))
                    && !self
                        .sm
                        .span_text(tok.span)
                        .is_some_and(|v| v.starts_with('"') && v.ends_with('"'))
                {
                    TokKind::Unknown
                } else {
                    tok.kind
                };
                if self.macros.is_some() && kind == TokKind::PpNumber {
                    let Some(text) = self.sm.span_text(tok.span) else {
                        return false;
                    };
                    numbers.push(self.syms.intern(text));
                }
                code.push(kind);
                if tok.kind == P(Punct::RParen) && context.parens == Some(0) {
                    if self.closed_calls.contains(&tok.span.lo) {
                        context.boundary = true;
                    } else if self.empty_zero.contains(&tok.span.lo)
                        && matches!(
                            code.as_slice(),
                            [.., Id(_), P(Punct::LParen), P(Punct::RParen)]
                        )
                    {
                        code.truncate(code.len() - 3);
                        context.boundary = matches!(
                            code.last(),
                            None | Some(P(Punct::Semi | Punct::LBrace | Punct::RBrace))
                        );
                    }
                }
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
            if !self.fragment(
                &code,
                &candidates,
                self.scratch || stack.iter().any(|branch| !branch.active),
                &numbers,
            ) {
                return false;
            }
            candidates.clear();
            numbers.clear();
            if tok.is_eof() {
                if self.nested_arm
                    && (may_spell(index, self.sm.text(file), name)
                        || self.macros.as_ref().is_some_and(|m| {
                            m.file_pieces(
                                Lexer::new(self.sm, self.syms, file, base, index.opts),
                                self.syms,
                                name,
                                self.sm,
                            )
                        }))
                {
                    return false;
                }
                return stack.is_empty()
                    && (self.macros.is_none() || context.at_top())
                    && !lexer
                        .diagnostics()
                        .iter()
                        .any(|d| d.kind.severity() == LexSeverity::Error);
            }
            let Some(directive) = self.read_directive(&mut lexer, name) else {
                return false;
            };
            if !self.directive(&directive, tok.span.lo, &mut stack, &mut context) {
                return false;
            }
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
    scratch: Option<&SourceManager>,
    export: Option<(&CondArmMap, &mut A6Deps)>,
) -> bool {
    let sm = index.sm;
    let syms = Interner::new();
    let deprecated = export.is_none();
    let uses = if let Some((arms, deps)) = export {
        let Some(uses) = Uses::read(index, pp, name, &syms, arms, deps) else {
            return false;
        };
        uses
    } else {
        Uses::default()
    };
    let macros = if deprecated {
        let Some(mut macros) = Macros::read_strict(index, pp, &syms) else {
            return false;
        };
        if scratch.is_some_and(|sm| macros.read_scratch(index, &syms, sm).is_none()) {
            return false;
        }
        Some(macros)
    } else {
        None
    };
    let mut sites = Sites {
        macros,
        uses,
        empty_zero: FxHashSet::default(),
        closed_calls: FxHashSet::default(),
        scratch: false,
        nested_arm: false,
        syms: &syms,
        sm,
        operand: TokKind::Identifier(syms.intern(name)),
        prefixes: FxHashSet::default(),
        empty_calls: FxHashSet::default(),
        empty_controls: FxHashMap::default(),
        conditions: pp.conds().iter().map(|row| (row.hash, row)).collect(),
        used: false,
    };
    if !deprecated {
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
    }
    let roots = pp.main_file().into_iter().chain(pp.prefix_main_files().iter().copied());
    let includes = pp.incs().iter().filter_map(|inc| match inc.outcome {
        IncOutcome::Entered { base } => Some((inc.file?, base)),
        _ => None,
    });
    for (file, base) in roots.map(|f| (f, sm.loc(f, 0))).chain(includes) {
        if (deprecated || sites.uses.bases.contains(&base) || may_spell(index, sm.text(file), name))
            && !sites.scan(index, file, base, name)
        {
            return false;
        }
    }
    if !sites.used {
        return false;
    }
    if !deprecated {
        return sites.uses.complete() && !super::annotation_paste::may_form(index, pp, name);
    }
    let Some(sm) = scratch else { return true };
    sites.scratch = true;
    sites.sm = sm;
    sites.conditions.clear();
    sites.empty_calls.clear();
    sites.prefixes.clear();
    sm.file_ids().all(|file| sites.scan(index, file, sm.loc(file, 0), name))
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
        let Some(arm) = row.cond().map(|ix| pp.cond(ix)) else {
            return false;
        };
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
    if !dll || !positions(ast, index, pp, name, None, Some((arms, &mut deps))) {
        return None;
    }
    for d in definitions {
        selector_receipts(index, pp, arms, name, d.hash, &mut deps)?;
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
                deprecated_annotation::prove(ast, scope, pp, arms, name, Some(scratch))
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
