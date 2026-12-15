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
pub(super) struct Macros {
    bodies: FxHashMap<Symbol, Body>,
    by_spelling: Vec<Symbol>,
}

fn number(index: &NeutralityIndex<'_>, syms: &Interner, token: &Token) -> Option<Symbol> {
    let spelling = kiln_lex::spelling(index.sm, token, &index.opts);
    (!spelling.is_empty()).then(|| syms.intern(&spelling))
}

impl Macros {
    /// A replacement can open an argument list before the written site.
    /// Check its own delimiters independently of the raw source stream.
    pub(super) fn record(&mut self, name: Symbol, tokens: &[TokKind]) -> bool {
        use Punct::{LParen, LSquare, RParen, RSquare};
        use TokKind::Punct as P;
        let mut closers = Vec::new();
        let body = self.bodies.entry(name).or_default();
        for &token in tokens {
            match token {
                P(LParen) => closers.push(RParen),
                P(LSquare) => closers.push(RSquare),
                P(p @ (RParen | RSquare)) if closers.pop() != Some(p) => return false,
                P(Punct::HashHash) => body.paste = true,
                TokKind::Identifier(id) => {
                    body.pieces.insert(id);
                }
                _ => {}
            }
        }
        closers.is_empty()
    }

    pub(super) fn read_strict(
        index: &NeutralityIndex<'_>,
        pp: &PpRecord,
        syms: &Interner,
    ) -> Option<Self> {
        let mut macros = Self::default();
        for d in pp.defs().iter().filter(|d| !d.def.is_builtin()) {
            let name = syms.intern(index.syms.as_str(d.def.name()));
            let mut body = Vec::new();
            for token in d.def.body() {
                body.push(match token.kind {
                    TokKind::Identifier(id) if d.def.params().contains(&id) => TokKind::Unknown,
                    TokKind::Identifier(id) => {
                        TokKind::Identifier(syms.intern(index.syms.as_str(id)))
                    }
                    TokKind::PpNumber => {
                        TokKind::Identifier(syms.intern(index.sm.span_text(token.span)?))
                    }
                    other => other,
                });
            }
            macros.record(name, &body).then_some(())?;
        }
        let sm = index.sm;
        for row in pp.skipped_macros().iter().filter(|r| r.is_define()) {
            let name = row.name()?;
            let (file, lo) = sm.offset_of(row.name_span.hi)?;
            let (_, hi) = sm.offset_of(row.end)?;
            let (base, _) = sm.entry_bounds(row.hash)?;
            if hi < lo {
                return None;
            }
            let mut lex = Lexer::new_in_range(sm, syms, file, lo..hi, base, index.opts);
            lex.set_keep_comments(false);
            lex.set_in_directive(true);
            let mut body = Vec::new();
            loop {
                let token = lex.next();
                if token.is_eof() || token.kind == TokKind::Eod {
                    break;
                }
                body.push(if token.kind == TokKind::PpNumber {
                    TokKind::Identifier(syms.intern(sm.span_text(token.span)?))
                } else {
                    token.kind
                });
            }
            if lex.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error)
                || !macros.record(syms.intern(name), &body)
            {
                return None;
            }
        }
        macros.by_spelling.extend(macros.bodies.keys().copied());
        macros.by_spelling.sort_unstable_by_key(|&id| syms.as_str(id));
        Some(macros)
    }

    /// Gather before checking any use: include traversal order must
    /// not hide a paste helper in a different skipped header.
    pub(super) fn read_scratch(
        &mut self,
        index: &NeutralityIndex<'_>,
        syms: &Interner,
        sm: &kiln_source::SourceManager,
    ) -> Option<()> {
        for file in sm.file_ids() {
            let mut lex = Lexer::new(sm, syms, file, sm.loc(file, 0), index.opts);
            lex.set_keep_comments(false);
            loop {
                let tok = lex.next();
                if tok.is_eof() {
                    break;
                }
                if tok.kind != TokKind::Punct(Punct::Hash)
                    || !tok.flags.contains(kiln_lex::TokFlags::START_OF_LINE)
                {
                    continue;
                }
                lex.set_in_directive(true);
                let mut directive = Vec::new();
                loop {
                    let token = lex.next();
                    if token.is_eof() || token.kind == TokKind::Eod {
                        break;
                    }
                    directive.push(if token.kind == TokKind::PpNumber {
                        TokKind::Identifier(syms.intern(sm.span_text(token.span)?))
                    } else {
                        token.kind
                    });
                }
                lex.set_in_directive(false);
                if let [TokKind::Identifier(head), rest @ ..] = directive.as_slice()
                    && syms.as_str(*head) == "define"
                {
                    let [TokKind::Identifier(id), body @ ..] = rest else {
                        return None;
                    };
                    self.record(*id, body).then_some(())?;
                }
            }
        }
        self.by_spelling.clear();
        self.by_spelling.extend(self.bodies.keys().copied());
        self.by_spelling.sort_unstable_by_key(|&id| syms.as_str(id));
        Some(())
    }

    /// A file with an arm nested in an expression needs a stronger
    /// exclusion: even operands in different fragments count as pieces.
    pub(super) fn file_pieces(
        &self,
        mut lex: Lexer<'_>,
        syms: &Interner,
        target: &str,
        sm: &kiln_source::SourceManager,
    ) -> bool {
        let mut pending = Vec::new();
        loop {
            let token = lex.next();
            match token.kind {
                TokKind::Identifier(id) => pending.push(id),
                TokKind::PpNumber => {
                    let Some(text) = sm.span_text(token.span) else {
                        return true;
                    };
                    pending.push(syms.intern(text));
                }
                _ if token.is_eof() => break,
                _ => {}
            }
        }
        self.check(syms, pending, target, true, false)
    }

    /// Keep operands local to one fragment and follow possible forwarding
    /// definitions. A different paste with unrelated pieces is harmless.
    pub(super) fn may_form(
        &self,
        syms: &Interner,
        text: &[TokKind],
        numbers: &[Symbol],
        target: &str,
    ) -> bool {
        let mut pending = numbers.to_vec();
        for &token in text {
            if let TokKind::Identifier(id) = token {
                pending.push(id);
            }
        }
        self.reachable(syms, &pending, target, true)
    }

    fn read(index: &NeutralityIndex<'_>, pp: &PpRecord, syms: &Interner) -> Option<Self> {
        let mut macros = Self::default();
        for d in pp.defs().iter().filter(|d| !d.def.is_builtin()) {
            let name = syms.intern(index.syms.as_str(d.def.name()));
            let body = macros.bodies.entry(name).or_default();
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
            let body = macros.bodies.entry(name).or_default();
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
        macros.by_spelling.extend(macros.bodies.keys().copied());
        macros.by_spelling.sort_unstable_by_key(|&id| syms.as_str(id));
        Some(macros)
    }

    /// A paste need not produce the annotation directly. It can also
    /// synthesize a helper that supplies another operand on rescan. Only
    /// consider names with a prefix in this fragment's reachable set.
    fn products(&self, syms: &Interner, seen: &FxHashSet<Symbol>, pending: &mut Vec<Symbol>) {
        let mut words = Pieces::default();
        for &id in seen {
            words.insert(syms.as_str(id));
        }
        for &id in seen {
            let prefix = syms.as_str(id);
            let start = self.by_spelling.partition_point(|&n| syms.as_str(n) < prefix);
            for &candidate in &self.by_spelling[start..] {
                let name = syms.as_str(candidate);
                if !name.starts_with(prefix) {
                    break;
                }
                if !seen.contains(&candidate) && words.can_form(name) {
                    pending.push(candidate);
                }
            }
        }
    }

    /// A live spelling can still invoke a *skipped* replacement. The
    /// ordinary expansion check covers the wholly live case.
    fn reachable(&self, syms: &Interner, symbols: &[Symbol], target: &str, skipped: bool) -> bool {
        self.check(syms, symbols.to_vec(), target, skipped, true)
    }
    fn check(
        &self,
        syms: &Interner,
        mut pending: Vec<Symbol>,
        target: &str,
        mut skipped: bool,
        require_paste: bool,
    ) -> bool {
        let mut seen = FxHashSet::default();
        let mut pieces = Pieces::default();
        let mut paste = false;
        loop {
            while let Some(id) = pending.pop() {
                if !seen.insert(id) {
                    continue;
                }
                let spelling = syms.as_str(id);
                if target.contains(spelling) {
                    pieces.insert(spelling);
                }
                if let Some(body) = self.bodies.get(&id) {
                    paste |= body.paste;
                    skipped |= body.skipped;
                    pending.extend(body.pieces.iter().copied());
                }
            }
            if !paste && require_paste {
                return false;
            }
            if skipped && pieces.can_form(target) {
                return true;
            }
            if !paste {
                return false;
            }
            self.products(syms, &seen, &mut pending);
            if pending.is_empty() {
                return false;
            }
        }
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
        let mut after_directive = false;
        loop {
            let tok = lexer.next();
            if !tok.is_eof()
                && (tok.kind != P(Punct::Hash) || !tok.flags.contains(TokFlags::START_OF_LINE))
            {
                // The callee itself can be in another fragment, even
                // when this fragment contains both parentheses.
                across |= after_directive && tok.kind == P(Punct::LParen);
                after_directive = false;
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
            across |= depth != 0;
            if tok.is_eof() {
                break;
            }
            after_directive = true;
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
