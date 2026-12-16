//! Recorded replacement lists for A7 paste-product body proofs (WP-5311).
//! The former unit-wide derived-test taint is replaced by the per-site
//! possibly-derived reach of WP-5333.

use super::{FxHashMap, Interner, ParsedParams, Punct, SourceManager, Symbol, TokKind, Token};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Atom {
    Ident(Symbol, bool),
    Number(Symbol),
    Punct(Punct),
    Other,
}

impl Atom {
    pub(super) fn read(sm: &SourceManager, interner: &Interner, t: Token) -> Self {
        match t.kind {
            TokKind::Identifier(id) => {
                Self::Ident(id, sm.span_text(t.span).is_some_and(|s| !s.contains('\\')))
            }
            TokKind::PpNumber => sm
                .span_text(t.span)
                .filter(|s| !s.contains('\\'))
                .map_or(Self::Other, |s| Self::Number(interner.intern(s))),
            TokKind::Punct(p) => Self::Punct(p),
            _ => Self::Other,
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Definition {
    pub(super) function: bool,
    pub(super) irregular: bool,
    pub(super) params: Vec<Symbol>,
    pub(super) body: Vec<Atom>,
}

#[derive(Default)]
pub(super) struct Inputs {
    pub(super) definitions: FxHashMap<Symbol, Vec<Definition>>,
}

impl Inputs {
    pub(super) fn define(
        &mut self,
        name: Symbol,
        params: &ParsedParams,
        body: Vec<Atom>,
        prefix: bool,
    ) {
        let def = Definition {
            function: params.func_like,
            irregular: params.variadic || prefix,
            params: params.params.clone(),
            body,
        };
        let defs = self.definitions.entry(name).or_default();
        if !defs.contains(&def) {
            defs.push(def);
        }
    }
}

/// Raw arguments at a complete, single-group call in this token sequence.
pub(super) fn arguments(tokens: &[Atom], arity: usize) -> Option<Vec<&[Atom]>> {
    let [Atom::Punct(Punct::LParen), rest @ ..] = tokens else { return None };
    let mut depth = 0usize;
    let mut start = 0;
    let mut args = Vec::new();
    for (i, t) in rest.iter().enumerate() {
        match t {
            Atom::Punct(Punct::LParen) => depth += 1,
            Atom::Punct(Punct::RParen) if depth != 0 => depth -= 1,
            Atom::Punct(Punct::RParen) => {
                if arity != 0 || i != 0 {
                    args.push(&rest[start..i]);
                }
                return (args.len() == arity
                    && rest.get(i + 1) != Some(&Atom::Punct(Punct::LParen)))
                .then_some(args);
            }
            Atom::Punct(Punct::Comma) if depth == 0 => {
                args.push(&rest[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    None
}
