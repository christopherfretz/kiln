//! Closed enumerator-alias replacements for per-command macro neutrality.

use kiln_ast::decl::{DeclFlags, DeclKind, EnumData};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{Interner, LexOptions, Lexer, Punct, TokKind, Token};
use kiln_pp::{CondIx, CondKind, CondOutcome, DefSource, Definition};
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager};

use super::compiler_call::check_expanded_defined;
use super::numeric_fallback::macro_state_changes;
use super::{
    NeutralityIndex, condition_stack, is_fixed_builtin_macro, is_non_alias_cpp_keyword,
    is_scope_keyword, macro_neutrality_record_complete,
};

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

/// Ensures `target` is never tested in any conditional directive (directly or
/// through macro expansion / token pasting) or paired with `defined` inside
/// any live or skipped macro definition ([cpp.cond]).
fn target_untested(index: &NeutralityIndex<'_>, target_sym: Symbol, target: &str) -> bool {
    // Reject any evaluated condition that read `target` (including through
    // macro expansion or token pasting), any evaluated condition that obtained
    // `defined` from macro expansion, and any unevaluated `#if` / `#elif` that
    // can reach `defined` (directly or by pasting) through live or skipped
    // definitions.
    if (0..index.pp.conds().len())
        .any(|i| index.pp.reads(CondIx::from_index(i)).iter().any(|r| r.name == target_sym))
        || check_expanded_defined(index, index.pp).is_none()
    {
        return false;
    }

    if index.pp.defs().iter().any(|d| {
        let mut seen_defined = false;
        let mut seen_target = false;
        d.def.body().any(|t| {
            if let TokKind::Identifier(id) = t.kind {
                if id == target_sym {
                    seen_target = true;
                } else if index.syms.as_str(id) == "defined" {
                    seen_defined = true;
                }
            }
            seen_defined && seen_target
        })
    }) {
        return false;
    }

    let syms = Interner::new();
    let scratch_defined = TokKind::Identifier(syms.intern("defined"));
    let scratch_target = TokKind::Identifier(syms.intern(target));

    for row in index.pp.skipped_macros().iter().filter(|row| row.is_define()) {
        let Some(text) = index.sm.span_text(row.directive()) else {
            return false;
        };
        if !may_spell(index.opts, text, target) || !may_spell(index.opts, text, "defined") {
            continue;
        }
        let Some(tokens) = lex_directive_range(index.sm, &syms, index.opts, row.hash, row.end)
        else {
            return false;
        };
        let mut seen_defined = false;
        let mut seen_target = false;
        if tokens.iter().skip(3).any(|t| {
            seen_defined |= t.kind == scratch_defined;
            seen_target |= t.kind == scratch_target;
            seen_defined && seen_target
        }) {
            return false;
        }
    }

    for row in index.pp.conds() {
        if matches!(row.kind(), CondKind::Else | CondKind::Endif) {
            continue;
        }
        let Some(text) = index.sm.span_text(row.condition()) else {
            return false;
        };
        if !may_spell(index.opts, text, target) {
            continue;
        }
        let Some(tokens) = lex_directive_range(index.sm, &syms, index.opts, row.cond, row.end)
        else {
            return false;
        };
        if tokens.iter().any(|t| t.kind == scratch_target) {
            return false;
        }
    }

    true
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
        || macro_state_changes(index.pp, index.syms, target)
        || !target_untested(index, target_sym, target)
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
    locs.iter().any(|&enum_loc| {
        if index.sm.same_entry_distance(enum_loc, d.hash).is_none_or(|dist| dist == 0) {
            return false;
        }
        let enum_stack: Vec<CondIx> = condition_stack(index.sm, index.pp, base, enum_loc).collect();
        enum_stack.iter().all(|&c| index.pp.cond(c).outcome() == CondOutcome::Taken)
            && def_stack.ends_with(&enum_stack)
    })
}
