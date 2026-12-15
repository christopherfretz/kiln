//! A skipped invocation has no expansion row. Follow every possible
//! replacement of names in that fragment, including skipped replacements
//! of helpers whose current expansion is innocuous.
use super::{NeutralityIndex, pieces::Pieces};
use kiln_lex::{Interner, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{CondKind, CondOutcome, IncOutcome, PpRecord};
use kiln_source::{
    Loc,
    fx::{FxHashMap, FxHashSet},
    symbol::Symbol,
};

#[derive(Default)]
struct Body {
    paste: bool,
    skipped: bool,
    pieces: FxHashSet<Symbol>,
}

#[derive(Default)]
struct Macros(FxHashMap<Symbol, Body>);

fn number(index: &NeutralityIndex<'_>, syms: &Interner, token: &Token) -> Option<Symbol> {
    let spelling = kiln_lex::spelling(index.sm, token, &index.opts);
    (!spelling.is_empty()).then(|| syms.intern(&spelling))
}

impl Macros {
    fn read(index: &NeutralityIndex<'_>, pp: &PpRecord, syms: &Interner) -> Option<Self> {
        let mut macros = Self::default();
        for d in pp.defs().iter().filter(|d| !d.def.is_builtin()) {
            let name = syms.intern(index.syms.as_str(d.def.name()));
            let body = macros.0.entry(name).or_default();
            for token in d.def.body() {
                match token.kind {
                    TokKind::Identifier(id) if !d.def.params().contains(&id) => {
                        body.pieces.insert(syms.intern(index.syms.as_str(id)));
                    }
                    TokKind::PpNumber => {
                        body.pieces.insert(number(index, syms, &token)?);
                    }
                    TokKind::Punct(Punct::Hash | Punct::HashHash) => body.paste = true,
                    _ => {}
                }
            }
        }
        let sm = index.sm;
        for row in pp.skipped_macros().iter().filter(|r| r.is_define()) {
            let name = syms.intern(row.name()?);
            let (file, lo) = sm.offset_of(row.name_span.hi)?;
            let (_, hi) = sm.offset_of(row.end)?;
            let (base, _) = sm.entry_bounds(row.hash)?;
            if sm.same_entry_distance(row.name_span.hi, row.end)? != hi.checked_sub(lo)? {
                return None;
            }
            let mut lex = Lexer::new_in_range(sm, syms, file, lo..hi, base, index.opts);
            lex.set_keep_comments(false);
            lex.set_in_directive(true);
            let body = macros.0.entry(name).or_default();
            body.skipped = true;
            let mut params = FxHashSet::default();
            let mut formals = row.is_function_like();
            loop {
                let token = lex.next();
                if token.is_eof() || token.kind == TokKind::Eod {
                    break;
                }
                match token.kind {
                    TokKind::Punct(Punct::RParen) if formals => formals = false,
                    TokKind::Identifier(id) if formals => {
                        params.insert(id);
                    }
                    TokKind::Identifier(id) if !params.contains(&id) => {
                        body.pieces.insert(id);
                    }
                    TokKind::PpNumber => {
                        body.pieces.insert(number(index, syms, &token)?);
                    }
                    TokKind::Punct(Punct::Hash | Punct::HashHash) => body.paste = true,
                    _ => {}
                }
            }
            if formals || lex.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error)
            {
                return None;
            }
        }
        Some(macros)
    }

    /// A live spelling can still invoke a *skipped* replacement. The
    /// ordinary expansion check covers the wholly live case.
    fn reachable(
        &self,
        syms: &Interner,
        symbols: &[Symbol],
        target: &str,
        mut skipped: bool,
    ) -> bool {
        let mut pending = symbols.to_vec();
        let mut seen = FxHashSet::default();
        let mut pieces = Pieces::default();
        let mut paste = false;
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let spelling = syms.as_str(id);
            if target.contains(spelling) {
                pieces.insert(spelling);
            }
            if let Some(body) = self.0.get(&id) {
                paste |= body.paste;
                skipped |= body.skipped;
                pending.extend(body.pieces.iter().copied());
            }
        }
        skipped && paste && pieces.can_form(target)
    }
}

struct Scan<'a> {
    index: &'a NeutralityIndex<'a>,
    syms: &'a Interner,
    macros: Macros,
    conditions: FxHashMap<Loc, (CondKind, CondOutcome)>,
    name: &'a str,
}

impl Scan<'_> {
    fn file(&self, mut lexer: Lexer<'_>) -> Option<bool> {
        use TokKind::{Identifier as Id, Punct as P};
        lexer.set_keep_comments(false);
        lexer.set_record_comments(false);
        let mut skipped = false;
        let mut code = Vec::new();
        let mut all = Vec::new();
        let mut depth = 0i64;
        let mut across = false;
        loop {
            let tok = lexer.next();
            if !tok.is_eof()
                && (tok.kind != P(Punct::Hash) || !tok.flags.contains(TokFlags::START_OF_LINE))
            {
                match tok.kind {
                    Id(id) => code.push(id),
                    TokKind::PpNumber => code.push(number(self.index, self.syms, &tok)?),
                    P(Punct::LParen) => depth += 1,
                    P(Punct::RParen) => depth -= 1,
                    _ => {}
                }
                continue;
            }
            if self.macros.reachable(self.syms, &code, self.name, skipped) {
                return Some(true);
            }
            all.append(&mut code);
            if tok.is_eof() {
                break;
            }
            across |= depth != 0;
            depth = 0;
            lexer.set_in_directive(true);
            let mut directive = Vec::new();
            loop {
                let token = lexer.next();
                if token.is_eof() || token.kind == TokKind::Eod {
                    break;
                }
                match token.kind {
                    Id(id) => directive.push(id),
                    TokKind::PpNumber => directive.push(number(self.index, self.syms, &token)?),
                    _ => {}
                }
            }
            lexer.set_in_directive(false);
            let mut inactive = skipped;
            if let Some(&(kind, outcome)) = self.conditions.get(&tok.span.lo) {
                inactive = matches!(outcome, CondOutcome::NotEvaluated | CondOutcome::Dead);
                skipped = if kind == CondKind::Endif {
                    outcome == CondOutcome::Dead
                } else {
                    outcome != CondOutcome::Taken
                };
            }
            if let [head, args @ ..] = directive.as_slice() {
                // Visit a definition through the graph to exclude its formals.
                let roots = match self.syms.as_str(*head) {
                    "define" => args.get(..1)?,
                    "if" | "elif" | "include" | "include_next" | "import" | "line" | "pragma" => {
                        args
                    }
                    _ => continue,
                };
                if self.macros.reachable(self.syms, roots, self.name, inactive) {
                    return Some(true);
                }
            }
        }
        if lexer.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error) {
            return None;
        }
        // An invocation can straddle a directive. Its arguments can be
        // partly live and partly skipped, even in an otherwise live file.
        Some(across && self.macros.reachable(self.syms, &all, self.name, true))
    }
}

pub(super) fn may_form(index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
    let syms = Interner::new();
    let Some(macros) = Macros::read(index, pp, &syms) else { return true };
    let scan = Scan {
        index,
        syms: &syms,
        macros,
        conditions: pp.conds().iter().map(|r| (r.hash, (r.kind(), r.outcome()))).collect(),
        name,
    };
    let sm = index.sm;
    let roots = pp.main_file().into_iter().chain(pp.prefix_main_files().iter().copied());
    let includes = pp.incs().iter().filter_map(|inc| match inc.outcome {
        IncOutcome::Entered { base } => Some((inc.file?, base)),
        _ => None,
    });
    roots
        .map(|f| (f, sm.loc(f, 0)))
        .chain(includes)
        .any(|(file, base)| scan.file(Lexer::new(sm, &syms, file, base, index.opts)) != Some(false))
}
