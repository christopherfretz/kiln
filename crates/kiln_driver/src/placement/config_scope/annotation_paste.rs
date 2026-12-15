//! Conservative reachability for indirect annotation invocations in
//! inactive text. The preprocessor has no expansion record for these.
use super::{NeutralityIndex, pieces::Pieces};
use kiln_lex::{Interner, LexSeverity, Lexer, Punct, TokKind};
use kiln_pp::PpRecord;
use kiln_source::{
    fx::{FxHashMap, FxHashSet},
    symbol::Symbol,
};

#[derive(Default)]
struct Body {
    paste: bool,
    pieces: FxHashSet<Symbol>,
}

#[derive(Default)]
pub(super) struct Macros(FxHashMap<Symbol, Body>);

impl Macros {
    /// A replacement can open an argument list before the written site.
    /// Check its own delimiters independently of the raw source stream.
    pub(super) fn record(&mut self, name: Symbol, tokens: &[TokKind]) -> bool {
        use Punct::{LParen, LSquare, RParen, RSquare};
        use TokKind::Punct as P;
        let mut closers = Vec::new();
        let body = self.0.entry(name).or_default();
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

    pub(super) fn read(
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
        self.reachable(syms, pending, target, false)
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
        self.reachable(syms, pending, target, true)
    }

    fn reachable(
        &self,
        syms: &Interner,
        mut pending: Vec<Symbol>,
        target: &str,
        require_paste: bool,
    ) -> bool {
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
                pending.extend(body.pieces.iter().copied());
            }
        }
        (!require_paste || paste) && pieces.can_form(target)
    }
}
