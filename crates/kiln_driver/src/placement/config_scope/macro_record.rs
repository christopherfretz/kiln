//! Build the shared graph directly from the record. This initializer
//! must be callable from inside `ConfigScopeIndex::build` and from an
//! independent annotation query without recursing into either proof.
use super::{
    Ast, Interner, LexOptions, LexSeverity, Lexer, PlacementIndex, PpRecord, SkippedMacro,
    SourceManager, TokKind,
    macro_closure::{Atom, Builder, DefOrigin, MacroClosure},
    parse_define_params,
};

pub(super) fn get<'a>(
    index: &'a PlacementIndex,
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    scratch: Option<&SourceManager>,
) -> &'a MacroClosure {
    index.macro_closure(|| {
        #[cfg(test)]
        super::text_shape::cost::CLOSURES.with(|n| n.set(n.get() + 1));
        let syms = Interner::new();
        let mut builder = Builder::new(&syms);
        let Some(opts) = ast.placement_lex_options else {
            builder.unreadable();
            return builder.finish();
        };
        read(&mut builder, &syms, ast.symbols(), sm, opts, pp);
        if let Some(sm) = scratch
            && read_headers(&mut builder, &syms, sm, opts).is_none()
        {
            builder.unreadable();
        }
        builder.finish()
    })
}

fn read(
    builder: &mut Builder<'_>,
    syms: &Interner,
    original: &Interner,
    sm: &SourceManager,
    opts: LexOptions,
    pp: &PpRecord,
) {
    let remap = |id| syms.intern(original.as_str(id));
    for row in pp.defs().iter().filter(|row| !row.def.is_builtin()) {
        let def = &row.def;
        let params = def.params().iter().copied().map(remap).collect::<Vec<_>>();
        let body = def
            .body()
            .map(|token| match Atom::read(sm, syms, token) {
                Atom::Ident(id, clean) => Atom::Ident(remap(id), clean),
                other => other,
            })
            .collect::<Vec<_>>();
        let origin = if row.source.is_file() { DefOrigin::Live } else { DefOrigin::NonFile };
        builder.define(original.as_str(def.name()), def.is_function_like(), &params, &body, origin);
    }
    for row in pp.skipped_macros() {
        if row.is_define() {
            if skipped(builder, syms, sm, opts, row).is_none() {
                builder.unreadable();
            }
        } else if let Some(name) = row.name() {
            builder.state_change(name);
        }
    }
    for row in pp.undefs() {
        builder.state_change(original.as_str(row.name));
    }
    for row in pp.stack_events() {
        builder.state_change(original.as_str(row.name));
    }
}

/// Lex the entire logical directive. The short-range utility has a token
/// cap and would silently discard some system-header replacement lists.
fn skipped(
    builder: &mut Builder<'_>,
    syms: &Interner,
    sm: &SourceManager,
    opts: LexOptions,
    row: &SkippedMacro,
) -> Option<()> {
    let name = row.name()?;
    let (file, lo) = sm.offset_of(row.name_span.hi)?;
    let (end_file, hi) = sm.offset_of(row.end)?;
    let (base, _) = sm.entry_bounds(row.hash)?;
    if file != end_file || hi < lo {
        return None;
    }
    let mut lex = Lexer::new_in_range(sm, syms, file, lo..hi, base, opts);
    lex.set_keep_comments(false);
    lex.set_in_directive(true);
    let mut parsed = parse_define_params(&mut lex, syms)?;
    if parsed.func_like != row.is_function_like() {
        return None;
    }
    parsed.params.extend(parsed.variadic_param);
    let mut body = Vec::new();
    let mut tok = parsed.first_body_tok;
    while !matches!(tok.kind, TokKind::Eod | TokKind::Eof) {
        body.push(Atom::read(sm, syms, tok));
        tok = lex.next();
    }
    if lex.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error) {
        return None;
    }
    builder.define(name, parsed.func_like, &parsed.params, &body, DefOrigin::Skipped);
    Some(())
}

/// These headers have no preprocessor rows. Collect every definition
/// before checking uses, including uses in earlier skipped headers.
fn read_headers(
    builder: &mut Builder<'_>,
    syms: &Interner,
    sm: &SourceManager,
    opts: LexOptions,
) -> Option<()> {
    use kiln_lex::{Punct, TokFlags};
    for file in sm.file_ids() {
        let mut lex = Lexer::new(sm, syms, file, sm.loc(file, 0), opts);
        lex.set_keep_comments(false);
        lex.set_record_comments(false);
        loop {
            let hash = lex.next();
            if hash.is_eof() {
                break;
            }
            if hash.kind != TokKind::Punct(Punct::Hash) || !hash.has(TokFlags::START_OF_LINE) {
                continue;
            }
            lex.set_in_directive(true);
            let mut tok = lex.next();
            if let TokKind::Identifier(id) = tok.kind
                && matches!(syms.as_str(id), "define" | "undef")
            {
                let TokKind::Identifier(name) = lex.next().kind else { return None };
                let name = syms.as_str(name);
                if syms.as_str(id) == "undef" {
                    builder.state_change(name);
                } else {
                    let mut parsed = parse_define_params(&mut lex, syms)?;
                    parsed.params.extend(parsed.variadic_param);
                    let mut body = Vec::new();
                    tok = parsed.first_body_tok;
                    while !tok.is_eof() && tok.kind != TokKind::Eod {
                        body.push(Atom::read(sm, syms, tok));
                        tok = lex.next();
                    }
                    builder.define(
                        name,
                        parsed.func_like,
                        &parsed.params,
                        &body,
                        DefOrigin::Scratch,
                    );
                }
            }
            while !tok.is_eof() && tok.kind != TokKind::Eod {
                tok = lex.next();
            }
            lex.set_in_directive(false);
        }
        if lex.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error) {
            return None;
        }
    }
    Some(())
}
