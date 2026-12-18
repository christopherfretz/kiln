//! Replacement lists and single-group argument parsing for A7 paste sites.
//! Conditional test reach is handled independently by `cond_reach`.

use super::{FxHashMap, ParsedParams, Punct, Symbol};

pub(super) use super::macro_closure::Atom;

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

/// Raw arguments at a complete call in this token sequence.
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
                // A group after the call is ordinary text: no product is a
                // function-like macro (WP-5434).
                return (args.len() == arity).then_some(args);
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
