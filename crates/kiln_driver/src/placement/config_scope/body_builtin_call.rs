//! Function-like compiler-builtin call macros used strictly inside function
//! bodies (spec/ast.md §4.3.1, WP-5362).
//!
//! A function-like macro whose live definitions expand directly to an unbound,
//! untested `__builtin_*` call on its parameters (such as
//! `LLVM_ASSUME_ALIGNED(p, a) -> __builtin_assume_aligned(p, a)`), whose
//! skipped definitions and selector alternatives carry exact A6 arm receipts,
//! and whose every live use sits strictly inside a parsed function body
//! compound statement cannot declare or hide a namespace-scope name.

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DefinitionBits};
use kiln_ast::ids::StmtId;
use kiln_ast::stmt::StmtKind;
use kiln_lex::{Interner, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{CondKind, CondOutcome, Conditional, DefSource, ExpIx, PpRecord, Read};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager};

use super::compiler_call::{cached_unevaluated, untested};
use super::export_annotation::{receipt, selector_receipts};
use super::numeric_fallback::macro_state_changes;
use super::{A6Deps, CanonDef, CanonTok, CondArmMap, NeutralityIndex, is_non_alias_cpp_keyword};

/// Fast pre-filter on a canonicalized live definition for `close_aliases`:
/// non-variadic function-like macro with parameters whose body is a single
/// `__builtin_*(...)` call.
pub(super) fn canon_candidate(syms: &Interner, def: &CanonDef) -> bool {
    if !def.func_like || def.variadic || def.params.is_empty() {
        return false;
    }
    let [
        CanonTok::Ident(callee),
        CanonTok::Punct(Punct::LParen),
        ..,
        CanonTok::Punct(Punct::RParen),
    ] = def.tokens.as_slice()
    else {
        return false;
    };
    !def.params.contains(callee) && syms.as_str(*callee).starts_with("__builtin_")
}

/// Checks that a live replacement list is a single balanced call
/// `__builtin_*(args...)` where the callee is unbound and untested (except via
/// fixed `__has_builtin(callee)`), and `args` contain only declared parameters,
/// balanced parentheses, commas, numeric literals, and non-macro non-alias C++
/// keywords.
fn builtin_call_body(
    index: &NeutralityIndex<'_>,
    name: &str,
    params: &[Symbol],
    body: impl Iterator<Item = Token>,
) -> bool {
    let tokens: Vec<Token> = body.collect();
    let [first, open, inner @ .., close] = tokens.as_slice() else {
        return false;
    };
    let TokKind::Identifier(callee) = first.kind else {
        return false;
    };
    if open.kind != TokKind::Punct(Punct::LParen) || close.kind != TokKind::Punct(Punct::RParen) {
        return false;
    }
    let callee_str = index.syms.as_str(callee);
    if !callee_str.starts_with("__builtin_")
        || callee_str == name
        || params.contains(&callee)
        || index.all_macro_names.contains(callee_str)
        || macro_state_changes(index.pp, index.syms, callee_str)
        || !untested(index, index.pp, callee_str)
    {
        return false;
    }
    let mut depth = 0u32;
    for tok in inner {
        match tok.kind {
            TokKind::Punct(Punct::LParen) => depth += 1,
            TokKind::Punct(Punct::RParen) => {
                let Some(next) = depth.checked_sub(1) else { return false };
                depth = next;
            }
            TokKind::Punct(Punct::Comma) | TokKind::PpNumber => {}
            TokKind::Identifier(id) => {
                if !params.contains(&id) {
                    let word = index.syms.as_str(id);
                    if !is_non_alias_cpp_keyword(word) || index.all_macro_names.contains(word) {
                        return false;
                    }
                }
            }
            _ => return false,
        }
    }
    depth == 0
}

fn push_body_spans(ast: &Ast, sm: &SourceManager, stmt: StmtId, spans: &mut Vec<(Loc, Loc)>) {
    match ast.stmts.get(stmt).kind() {
        StmtKind::CompoundStmt => {
            let lbrace = ast.stmts.get(stmt).loc();
            let rbrace = ast.stmts.rbrace(stmt);
            if lbrace.is_file()
                && rbrace.is_file()
                && sm.entry_bounds(lbrace) == sm.entry_bounds(rbrace)
                && lbrace.to_raw() < rbrace.to_raw()
            {
                spans.push((lbrace, rbrace));
            }
        }
        StmtKind::CXXTryStmt => {
            push_body_spans(ast, sm, ast.stmts.try_block(stmt), spans);
            for handler in ast.lists.iter::<StmtId>(ast.stmts.try_handlers(stmt)) {
                push_body_spans(ast, sm, ast.stmts.catch_block(handler), spans);
            }
        }
        _ => {}
    }
}

/// Collects sorted, disjoint `(lbrace, rbrace)` file spans of all explicit
/// non-lambda function bodies (including member functions, constructors,
/// destructors, conversion functions, and function template patterns).
fn collect_function_body_spans(ast: &Ast, sm: &SourceManager) -> Vec<(Loc, Loc)> {
    let mut spans = Vec::new();
    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        if !node.kind().is_function() || node.flags().contains(DeclFlags::IMPLICIT) {
            continue;
        }
        let Some(body) = ast.decls.function(d).and_then(|f| f.body) else { continue };
        // A local class can intervene between a method and a lambda in a
        // namespace initializer or template argument. Its method must not
        // supply an independent body span inside that lambda.
        if std::iter::successors(node.ctx(), |&ctx| ast.decls.get(ctx).ctx()).any(|ctx| {
            ast.closure_lambda(ctx).is_some()
                || ast
                    .decls
                    .record(ast.first(ctx))
                    .is_some_and(|rec| rec.defn.contains(DefinitionBits::LAMBDA))
        }) {
            continue;
        }
        push_body_spans(ast, sm, body, &mut spans);
    }
    spans.sort_unstable_by_key(|&(lo, hi)| (lo.to_raw(), hi.to_raw()));
    let mut merged: Vec<(Loc, Loc)> = Vec::with_capacity(spans.len());
    for (lo, hi) in spans {
        if let Some(last) = merged.last_mut()
            && lo.to_raw() <= last.1.to_raw()
            && sm.entry_bounds(last.0) == sm.entry_bounds(lo)
        {
            if hi.to_raw() > last.1.to_raw() {
                last.1 = hi;
            }
            continue;
        }
        merged.push((lo, hi));
    }
    merged
}

fn strictly_inside_function_body(
    sm: &SourceManager,
    spans: &[(Loc, Loc)],
    start: Loc,
    end: Loc,
) -> bool {
    let idx = spans.partition_point(|&(lo, _)| lo.to_raw() < start.to_raw());
    let Some(&(lo, hi)) = idx.checked_sub(1).and_then(|i| spans.get(i)) else {
        return false;
    };
    lo.to_raw() < start.to_raw()
        && end.to_raw() < hi.to_raw()
        && sm.entry_bounds(lo) == sm.entry_bounds(start)
}

/// Checks that a directive line mentioning `operand` is only a `#define` of
/// `operand` (without self-mention in its body), `#ifdef`/`#ifndef operand`, or
/// `#if`/`#elif` where every occurrence of `operand` is inside `defined(...)`.
fn directive_ok(syms: &Interner, operand: TokKind, directive: &[TokKind]) -> bool {
    use Punct::{LParen, RParen};
    use TokKind::{Identifier as Id, Punct as P};
    let [Id(head), tail @ ..] = directive else {
        return !directive.contains(&operand);
    };
    if !tail.contains(&operand) {
        return true;
    }
    match (syms.as_str(*head), tail) {
        ("define", [n, rest @ ..]) => *n == operand && !rest.contains(&operand),
        ("ifdef" | "ifndef", [n]) => *n == operand,
        ("if" | "elif", body) => {
            let defined = Id(syms.intern("defined"));
            body.iter().enumerate().all(|(i, &tok)| {
                if tok != operand {
                    return true;
                }
                let paren_form = i >= 2
                    && body[i - 2] == defined
                    && body[i - 1] == P(LParen)
                    && body.get(i + 1) == Some(&P(RParen));
                let bare_form = i >= 1 && body[i - 1] == defined;
                paren_form || bare_form
            })
        }
        _ => false,
    }
}

struct EnteredScan<'a> {
    index: &'a NeutralityIndex<'a>,
    pp: &'a PpRecord,
    arms: &'a CondArmMap,
    syms: &'a Interner,
    operand: TokKind,
    conditions: FxHashMap<Loc, &'a Conditional>,
    direct: FxHashMap<Loc, Loc>,
}

impl EnteredScan<'_> {
    fn scan(&mut self, deps: &mut A6Deps, mut lexer: Lexer<'_>) -> bool {
        lexer.set_keep_comments(false);
        lexer.set_record_comments(false);
        let mut active_stack: Vec<bool> = Vec::new();
        loop {
            let tok = lexer.next();
            if tok.is_eof() {
                return active_stack.is_empty()
                    && !lexer
                        .diagnostics()
                        .iter()
                        .any(|d| d.kind.severity() == LexSeverity::Error);
            }
            if tok.kind == TokKind::Punct(Punct::Hash)
                && tok.flags.contains(TokFlags::START_OF_LINE)
            {
                let hash = tok.span.lo;
                lexer.set_in_directive(true);
                let mut directive = Vec::new();
                loop {
                    let dt = lexer.next();
                    if dt.is_eof() || dt.kind == TokKind::Eod {
                        break;
                    }
                    directive.push(dt.kind);
                }
                lexer.set_in_directive(false);
                if !directive_ok(self.syms, self.operand, &directive) {
                    return false;
                }
                if let Some(row) = self.conditions.get(&hash) {
                    let active = row.outcome() == CondOutcome::Taken;
                    match row.kind() {
                        CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                            active_stack.push(active);
                        }
                        CondKind::Elif
                        | CondKind::Elifdef
                        | CondKind::Elifndef
                        | CondKind::Else => {
                            let Some(top) = active_stack.last_mut() else { return false };
                            *top = active;
                        }
                        CondKind::Endif => {
                            if active_stack.pop().is_none() {
                                return false;
                            }
                        }
                    }
                } else if let [TokKind::Identifier(word), ..] = directive.as_slice()
                    && super::text_shape::conditional(self.syms.as_str(*word)).is_some()
                {
                    return false;
                }
                continue;
            }
            if tok.kind == self.operand {
                if active_stack.iter().all(|&a| a) {
                    if self.direct.remove(&tok.span.lo).is_none() {
                        return false;
                    }
                } else if receipt(self.index, self.pp, self.arms, tok.span.lo, deps).is_none() {
                    return false;
                }
            }
        }
    }
}

/// Collects every live expansion of `name`, verifies none is passed inside
/// another macro's arguments, and confirms every expansion sits strictly inside
/// an explicit non-lambda function body.
fn collect_and_verify_live_uses(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
) -> Option<(FxHashMap<Loc, Loc>, FxHashSet<Loc>)> {
    let sm = index.sm;
    let mut direct: FxHashMap<Loc, Loc> = FxHashMap::default();
    let mut use_bases: FxHashSet<Loc> = FxHashSet::default();
    for e in pp.exps() {
        if index.syms.as_str(pp.def(e.def).def.name()) != name {
            continue;
        }
        if !e.name.is_file()
            || !e.end.is_file()
            || sm.entry_bounds(e.name) != sm.entry_bounds(e.end)
            || e.name.to_raw() > e.end.to_raw()
            || direct.insert(e.name, e.end).is_some()
        {
            return None;
        }
        use_bases.insert(sm.entry_bounds(e.name)?.0);
    }
    if !direct.is_empty() {
        for i in 0..pp.exps().len() {
            for arg in pp.args(ExpIx::from_index(i)) {
                if arg.toks.iter().any(|at| direct.contains_key(at)) {
                    return None;
                }
            }
        }
        let body_spans = collect_function_body_spans(ast, sm);
        for (&start, &end) in &direct {
            if !strictly_inside_function_body(sm, &body_spans, start, end) {
                return None;
            }
        }
    }
    Some((direct, use_bases))
}

/// Verifies all live definitions of `name` are direct `__builtin_*` calls on
/// parameters, rejects expanded `defined` in conditions and non-file macro
/// references, and collects A6 receipts for skipped definitions and selectors.
fn check_definitions_and_receipts(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
) -> Option<A6Deps> {
    if macro_state_changes(pp, index.syms, name) {
        return None;
    }
    let definitions = index.defs_by_name.get(name)?;
    if definitions.is_empty()
        || definitions.iter().any(|d| {
            d.source != DefSource::File
                || d.def.is_builtin()
                || !d.def.is_function_like()
                || d.def.is_variadic()
                || d.def.params().is_empty()
                || !builtin_call_body(index, name, d.def.params(), d.def.body())
        })
    {
        return None;
    }
    if (0..pp.conds().len())
        .any(|i| pp.reads(kiln_pp::CondIx::from_index(i)).iter().any(Read::is_expanded_defined))
    {
        return None;
    }
    cached_unevaluated(index, pp)?;

    let mut deps = A6Deps::None;
    for row in pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
        receipt(index, pp, arms, row.hash, &mut deps)?;
    }
    for d in definitions {
        selector_receipts(index, pp, arms, name, d.hash, &mut deps)?;
    }
    if !matches!(deps, A6Deps::Known(_)) {
        return None;
    }
    if pp.defs().iter().any(|d| {
        d.source != DefSource::File
            && !d.def.is_builtin()
            && d.def
                .body()
                .any(|t| matches!(t.kind, TokKind::Identifier(id) if index.syms.as_str(id) == name))
    }) {
        return None;
    }
    Some(deps)
}

/// Scans a resolved skipped user header in `scratch` and returns `true` if any
/// lexing error occurs or any token (in code or in a directive) spells `operand`.
fn scratch_header_mentions(
    sm: &SourceManager,
    syms: &Interner,
    opts: kiln_lex::LexOptions,
    file: kiln_source::FileId,
    operand: TokKind,
) -> bool {
    let mut lexer = Lexer::new(sm, syms, file, sm.loc(file, 0), opts);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);
    loop {
        let tok = lexer.next();
        if tok.is_eof() {
            return lexer.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error);
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            lexer.set_in_directive(true);
            loop {
                let dt = lexer.next();
                if dt.is_eof() || dt.kind == TokKind::Eod {
                    break;
                }
                if dt.kind == operand {
                    return true;
                }
            }
            lexer.set_in_directive(false);
            continue;
        }
        if tok.kind == operand {
            return true;
        }
    }
}

/// Proves that `name` is a function-like `__builtin_*` call macro whose skipped
/// definitions and selector alternatives carry A6 arm receipts and whose every
/// live use sits strictly inside a parsed function body.
pub(super) fn prove(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    arms: &CondArmMap,
    name: &str,
    scratch: Option<&SourceManager>,
) -> Option<A6Deps> {
    let mut deps = check_definitions_and_receipts(index, pp, arms, name)?;
    let in_placement = scratch.is_some();

    let sm = index.sm;
    let placement = ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || {
        super::super::source_instances(sm, pp)
    })?;
    let scratch = scratch.or_else(|| {
        if pp.skipped_inclusions().is_empty() {
            return None;
        }
        super::a7::scope(ast, sm, pp, placement, false, false).skipped_sources.as_deref()
    });
    let closure = super::macro_record::get(placement, ast, sm, pp, scratch);
    if !closure.spellers(name).is_empty() {
        return None;
    }
    let shape = placement
        .text_shape(|| super::text_shape::TextShape::build(index, pp, closure, arms, scratch));
    // Only paren balance, raw paste-argument pieces, and escaped-spelling flags
    // matter here; file-exit declaration boundaries are never consulted.
    if !shape.allows(closure, name) {
        return None;
    }

    let (direct, use_bases) = collect_and_verify_live_uses(ast, index, pp, name)?;

    let syms = Interner::new();
    let operand = TokKind::Identifier(syms.intern(name));
    let mut scan = EnteredScan {
        index,
        pp,
        arms,
        syms: &syms,
        operand,
        conditions: pp.conds().iter().map(|row| (row.hash, row)).collect(),
        direct,
    };
    let roots = pp.main_file().into_iter().chain(pp.prefix_main_files().iter().copied());
    let includes = pp.incs().iter().filter_map(|inc| match inc.outcome {
        kiln_pp::IncOutcome::Entered { base } => Some((inc.file?, base)),
        _ => None,
    });
    let mut entered_files = FxHashSet::default();
    for (file, base) in roots.map(|f| (f, sm.loc(f, 0))).chain(includes) {
        entered_files.insert(file);
        let text = sm.text(file);
        if (use_bases.contains(&base) || shape.odd(file) || text.contains(name))
            && !scan.scan(&mut deps, Lexer::new(sm, &syms, file, base, index.opts))
        {
            return None;
        }
    }
    if !scan.direct.is_empty() {
        return None;
    }
    if in_placement && let Some(scratch_sm) = scratch {
        for file in scratch_sm.file_ids() {
            let scratch_text = scratch_sm.text(file);
            if !(shape.odd_scratch(file) || scratch_text.contains(name)) {
                continue;
            }
            let scratch_name = scratch_sm.file_name(file);
            let already_entered = entered_files.iter().any(|&ef| {
                (sm.file_name(ef) == scratch_name || sm.include_search_name(ef) == scratch_name)
                    && sm.text(ef) == scratch_text
            });
            if !already_entered
                && scratch_header_mentions(scratch_sm, &syms, index.opts, file, operand)
            {
                return None;
            }
        }
    }

    // Check live computed `#include` operands so a conditional operand cannot
    // enter an unseen header. Skipped `#include` sites are handled by placement's
    // skipped-header evaluation (A2' / A1-A3' / scratch scan / unread A6) and
    // by `external_macro_neutrality_with_options`'s own skipped-inclusion check.
    let op_deps = super::include_operand::check(index, pp, || arms, true).ok()?;
    deps.merge(&op_deps);

    matches!(deps, A6Deps::Known(_)).then_some(deps)
}
