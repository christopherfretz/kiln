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
            let Some(name) = row.name() else { return None };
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

    /// Keep operands local to one fragment and follow possible forwarding
    /// definitions. A different paste with unrelated pieces is harmless.
    pub(super) fn may_form(&self, syms: &Interner, text: &[TokKind], target: &str) -> bool {
        let mut pending = Vec::new();
        for &token in text {
            if let TokKind::Identifier(id) = token {
                pending.push(id);
            }
        }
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
        paste && pieces.can_form(target)
    }
}
