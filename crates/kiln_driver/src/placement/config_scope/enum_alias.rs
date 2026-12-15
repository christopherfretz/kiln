//! Closed enumerator-alias replacements for per-command macro neutrality.

use kiln_ast::decl::{DeclFlags, DeclKind, EnumData};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{Interner, LexOptions, Lexer, Punct, TokKind, Token};
use kiln_pp::{CondIx, CondKind, CondOutcome, DefSource, Definition};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager};

use super::compiler_call::check_expanded_defined;
use super::{
    NeutralityIndex, condition_stack, is_fixed_builtin_macro, is_non_alias_cpp_keyword,
    is_scope_keyword, macro_neutrality_record_complete,
};

/// Per-`NeutralityIndex` summary of file-scope unscoped enumerators that are
/// disqualified by macro-state changes or `[cpp.cond]` tests, built lazily
/// once the first candidate enumerator alias is encountered.
pub(super) struct UntestedCache {
    blocked_all: bool,
    disqualified: FxHashSet<Symbol>,
}

impl UntestedCache {
    fn blocked() -> Self {
        Self { blocked_all: true, disqualified: FxHashSet::default() }
    }

    fn is_untested(&self, target_sym: Symbol) -> bool {
        !self.blocked_all && !self.disqualified.contains(&target_sym)
    }

    fn build(index: &NeutralityIndex<'_>, enumerators: &FxHashMap<Symbol, Vec<Loc>>) -> Self {
        // Reject if any evaluated condition obtained `defined` from macro
        // expansion, or any unevaluated `#if` / `#elif` can reach `defined`
        // (directly or by pasting) through live or skipped definitions.
        if check_expanded_defined(index, index.pp).is_none() {
            return Self::blocked();
        }

        let enum_by_name: FxHashMap<&str, Symbol> =
            enumerators.keys().map(|&sym| (index.syms.as_str(sym), sym)).collect();
        let mut disqualified: FxHashSet<Symbol> = FxHashSet::default();

        Self::collect_live_disqualifications(index, enumerators, &enum_by_name, &mut disqualified);
        if !Self::collect_directive_disqualifications(index, &enum_by_name, &mut disqualified) {
            return Self::blocked();
        }

        Self { blocked_all: false, disqualified }
    }

    fn collect_live_disqualifications(
        index: &NeutralityIndex<'_>,
        enumerators: &FxHashMap<Symbol, Vec<Loc>>,
        enum_by_name: &FxHashMap<&str, Symbol>,
        disqualified: &mut FxHashSet<Symbol>,
    ) {
        // Macro-state changes (`#undef`, push/pop macro, skipped `#undef`).
        for row in index.pp.undefs() {
            if enumerators.contains_key(&row.name) {
                disqualified.insert(row.name);
            }
        }
        for ev in index.pp.stack_events() {
            if enumerators.contains_key(&ev.name) {
                disqualified.insert(ev.name);
            }
        }
        for row in index.pp.skipped_macros() {
            if row.is_undef()
                && let Some(name) = row.name()
                && let Some(&sym) = enum_by_name.get(name)
            {
                disqualified.insert(sym);
            }
        }

        // Evaluated condition reads (including reads produced by macro
        // expansion or token pasting).
        for i in 0..index.pp.conds().len() {
            for r in index.pp.reads(CondIx::from_index(i)) {
                if enumerators.contains_key(&r.name) {
                    disqualified.insert(r.name);
                }
            }
        }

        // Live macro definitions pairing `defined` with an enumerator.
        for d in index.pp.defs() {
            if d.def.body().any(
                |t| matches!(t.kind, TokKind::Identifier(id) if index.syms.as_str(id) == "defined"),
            ) {
                for t in d.def.body() {
                    if let TokKind::Identifier(id) = t.kind
                        && enumerators.contains_key(&id)
                    {
                        disqualified.insert(id);
                    }
                }
            }
        }
    }

    fn collect_directive_disqualifications(
        index: &NeutralityIndex<'_>,
        enum_by_name: &FxHashMap<&str, Symbol>,
        disqualified: &mut FxHashSet<Symbol>,
    ) -> bool {
        let syms = Interner::new();
        let scratch_defined = TokKind::Identifier(syms.intern("defined"));

        // Skipped `#define` directives pairing `defined` with an enumerator.
        for row in index.pp.skipped_macros().iter().filter(|row| row.is_define()) {
            let Some(text) = index.sm.span_text(row.directive()) else {
                return false;
            };
            if !may_spell(index.opts, text, "defined") {
                continue;
            }
            let Some(tokens) = lex_directive_range(index.sm, &syms, index.opts, row.hash, row.end)
            else {
                return false;
            };
            if tokens.iter().skip(3).any(|t| t.kind == scratch_defined) {
                for t in tokens.iter().skip(3) {
                    if let TokKind::Identifier(id) = t.kind
                        && let Some(&sym) = enum_by_name.get(syms.as_str(id))
                    {
                        disqualified.insert(sym);
                    }
                }
            }
        }

        // Direct conditional-directive mentions (`#if`, `#elif`, `#ifdef`,
        // `#ifndef`), including line-spliced or UCN spellings.
        for row in index.pp.conds() {
            if matches!(row.kind(), CondKind::Else | CondKind::Endif) {
                continue;
            }
            let Some(text) = index.sm.span_text(row.condition()) else {
                return false;
            };
            let needs_lex = text.contains('\\')
                || (index.opts.trigraphs && text.contains("??"))
                || !text.is_ascii()
                || ascii_ident_matches(text, enum_by_name);
            if !needs_lex {
                continue;
            }
            let Some(tokens) = lex_directive_range(index.sm, &syms, index.opts, row.cond, row.end)
            else {
                return false;
            };
            for t in tokens {
                if let TokKind::Identifier(id) = t.kind
                    && let Some(&sym) = enum_by_name.get(syms.as_str(id))
                {
                    disqualified.insert(sym);
                }
            }
        }

        true
    }
}

fn ascii_ident_matches(text: &str, names: &FxHashMap<&str, Symbol>) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if names.contains_key(&text[start..i]) {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

/// Returns the sole identifier token in `body` after stripping any balanced
/// outer parentheses that wrap the entire replacement list.
fn single_identifier_target(body: &[Token]) -> Option<Symbol> {
    let mut slice = body;
    while slice.len() >= 2
        && slice.first().is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen))
        && slice.last().is_some_and(|t| t.kind == TokKind::Punct(Punct::RParen))
    {
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (idx, tok) in slice.iter().enumerate() {
            match tok.kind {
                TokKind::Punct(Punct::LParen) => depth += 1,
                TokKind::Punct(Punct::RParen) => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < slice.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            slice = &slice[1..slice.len() - 1];
        } else {
            break;
        }
    }
    match slice {
        [Token { kind: TokKind::Identifier(sym), .. }] => Some(*sym),
        _ => None,
    }
}

fn is_file_scope_unscoped_enum(ast: &Ast, enum_id: DeclId) -> bool {
    let enum_node = ast.decls.get(enum_id);
    if enum_node.kind() != DeclKind::Enum
        || enum_node.has(DeclFlags::INVALID)
        || enum_node.has(DeclFlags::IMPLICIT)
        || enum_node.has(DeclFlags::DEPENDENT_CTX)
        || enum_node.has(DeclFlags::INJECTED)
    {
        return false;
    }
    let Some(ed) = ast.decls.enumeration(enum_id) else {
        return false;
    };
    if ed.is_scoped() || !ed.templ.is_none() || (ed.flags & EnumData::COMPLETE) == 0 {
        return false;
    }
    let mut cur = enum_node.ctx();
    while let Some(ctx_id) = cur {
        let ctx = ast.decls.get(ctx_id);
        if ctx.has(DeclFlags::INVALID) || ctx.has(DeclFlags::DEPENDENT_CTX) {
            return false;
        }
        match ctx.kind() {
            DeclKind::TranslationUnit => return true,
            DeclKind::LinkageSpec | DeclKind::Namespace => cur = ctx.ctx(),
            _ => return false,
        }
    }
    false
}

fn collect_enumerator_locs(ast: &Ast, sm: &SourceManager) -> FxHashMap<Symbol, Vec<Loc>> {
    let mut locs: FxHashMap<Symbol, Vec<Loc>> = FxHashMap::default();
    for decl_id in ast.decls.ids() {
        let node = ast.decls.get(decl_id);
        if node.kind() != DeclKind::EnumConstant
            || node.has(DeclFlags::INVALID)
            || node.has(DeclFlags::IMPLICIT)
            || node.has(DeclFlags::DEPENDENT_CTX)
            || node.has(DeclFlags::INJECTED)
        {
            continue;
        }
        let Some(sym) = node.name().as_ident() else {
            continue;
        };
        let loc = node.loc();
        if !loc.is_valid() || !loc.is_file() || sm.is_macro_loc(loc) {
            continue;
        }
        let Some(enum_id) = node.ctx() else {
            continue;
        };
        if !is_file_scope_unscoped_enum(ast, enum_id) {
            continue;
        }
        locs.entry(sym).or_default().push(loc);
    }
    locs
}

fn may_spell(opts: LexOptions, text: &str, name: &str) -> bool {
    text.contains(name)
        || ((text.contains('\\') || (opts.trigraphs && text.contains("??")))
            && (text.contains("\\u")
                || text.contains("\\U")
                || kiln_lex::clean(
                    text,
                    TokKind::Identifier(Symbol::from_index(0)),
                    opts.trigraphs,
                )
                .contains(name)))
}

fn lex_directive_range(
    sm: &SourceManager,
    syms: &Interner,
    opts: LexOptions,
    lo: Loc,
    hi: Loc,
) -> Option<Vec<Token>> {
    let (file, start) = sm.offset_of(lo)?;
    let (end_file, end) = sm.offset_of(hi)?;
    let (base, _) = sm.entry_bounds(lo)?;
    if end_file != file
        || Some(end.checked_sub(start)?) != sm.same_entry_distance(lo, hi)
        || sm.is_macro_loc(lo)
        || sm.is_macro_loc(hi)
        || sm.text(file).get(start as usize..end as usize).is_none()
    {
        return None;
    }
    let mut lexer = Lexer::new_in_range(sm, syms, file, start..end, base, opts);
    lexer.set_in_directive(true);
    lexer.set_keep_comments(false);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next();
        if token.is_eof() || token.kind == TokKind::Eod {
            return (lexer.offset() == end && lexer.diagnostics().is_empty()).then_some(tokens);
        }
        tokens.push(token);
    }
}

/// Proves that a live file-defined object-like macro `name` whose replacement
/// list is a single identifier `I` (or balanced `(I)`) terminates in a
/// non-macro enumerator of a complete file-scope unscoped `enum` declared
/// earlier in the same inclusion instance under an enclosing conditional stack.
pub(super) fn prove_def(index: &NeutralityIndex<'_>, name: &str, d: &Definition) -> bool {
    if !macro_neutrality_record_complete(index.pp)
        || d.source != DefSource::File
        || d.def.is_function_like()
        || d.def.is_builtin()
        || !d.hash.is_valid()
        || !d.hash.is_file()
        || index.sm.is_macro_loc(d.hash)
    {
        return false;
    }

    let body: Vec<Token> = d.def.body().collect();
    let Some(target_sym) = single_identifier_target(&body) else {
        return false;
    };
    let target = index.syms.as_str(target_sym);
    if target == name
        || is_scope_keyword(target)
        || is_non_alias_cpp_keyword(target)
        || is_fixed_builtin_macro(target)
        || matches!(target, "defined" | "_Pragma")
        || index.all_macro_names.contains(target)
    {
        return false;
    }

    let Some((base, _)) = index.sm.entry_bounds(d.hash) else {
        return false;
    };
    let enumerators =
        index.enumerator_locs.get_or_init(|| collect_enumerator_locs(index.ast, index.sm));
    let Some(locs) = enumerators.get(&target_sym) else {
        return false;
    };

    let def_stack: Vec<CondIx> = condition_stack(index.sm, index.pp, base, d.hash).collect();
    let has_preceding_enum = locs.iter().any(|&enum_loc| {
        if index.sm.same_entry_distance(enum_loc, d.hash).is_none_or(|dist| dist == 0) {
            return false;
        }
        let enum_stack: Vec<CondIx> = condition_stack(index.sm, index.pp, base, enum_loc).collect();
        enum_stack.iter().all(|&c| index.pp.cond(c).outcome() == CondOutcome::Taken)
            && def_stack.ends_with(&enum_stack)
    });
    if !has_preceding_enum {
        return false;
    }

    let cache = index.enum_alias_untested.get_or_init(|| UntestedCache::build(index, enumerators));
    cache.is_untested(target_sym)
}
