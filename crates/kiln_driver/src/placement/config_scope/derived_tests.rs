//! Conditional expressions can test names formed by `##` (WP-5311).
//! Keep raw operands through pass one, including those in the scratch source
//! manager for skipped headers. Resolve them once all definitions are known.

use super::{
    CondWitness, FxHashMap, FxHashSet, Interner, LexOptions, NameEntry, NameTable, ParsedParams,
    Punct, SourceManager, Symbol, TokKind, Token, lex_paste,
};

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
    pub(super) variadic: bool,
    pub(super) irregular: bool,
    pub(super) params: Vec<Symbol>,
    pub(super) body: Vec<Atom>,
}

#[derive(Default)]
pub(super) struct Inputs {
    expressions: Vec<(Vec<Atom>, Option<CondWitness>)>,
    pub(super) definitions: FxHashMap<Symbol, Vec<Definition>>,
}

impl Inputs {
    pub(super) fn test(&mut self, expression: Vec<Atom>, witness: Option<CondWitness>) {
        if !expression.is_empty() {
            self.expressions.push((expression, witness));
        }
    }

    pub(super) fn define(
        &mut self,
        name: Symbol,
        params: &ParsedParams,
        body: Vec<Atom>,
        prefix: bool,
    ) {
        let def = Definition {
            function: params.func_like,
            variadic: params.variadic,
            irregular: params.variadic || prefix,
            params: params.params.clone(),
            body,
        };
        let defs = self.definitions.entry(name).or_default();
        if !defs.contains(&def) {
            defs.push(def);
        }
    }

    pub(super) fn resolve(
        &self,
        table: &mut NameTable,
        syms: &mut Vec<Symbol>,
        interner: &Interner,
        opts: LexOptions,
    ) {
        // Only literal body sites can be replayed. A forwarded paste parameter
        // taints the unit, so each reached body needs to be walked only once.
        let mut visited = FxHashSet::default();
        let mut pending = Vec::new();
        for (expr, witness) in &self.expressions {
            pending.push((expr.as_slice(), &[][..], *witness));
            while let Some((tokens, params, site)) = pending.pop() {
                for (i, &token) in tokens.iter().enumerate() {
                    let Atom::Ident(sym, _) = token else { continue };
                    if params.contains(&sym)
                        || !table.entries.get(&sym).is_some_and(|e| e.paste_star)
                    {
                        continue;
                    }
                    let before = &tokens[..i];
                    let after = &tokens[i + 1..];
                    // The operand of a written defined operator is not expanded.
                    // Neither are the original operands of a paste.
                    let defined = |s: Symbol| interner.as_str(s) == "defined";
                    if matches!(before, [.., Atom::Ident(s, _)] | [.., Atom::Ident(s, _), Atom::Punct(Punct::LParen)] if defined(*s))
                        || matches!(before.last(), Some(Atom::Punct(Punct::HashHash)))
                        || matches!(after.first(), Some(Atom::Punct(Punct::HashHash)))
                    {
                        continue;
                    }
                    // Keep this check per occurrence. A second use with an
                    // identifier must still taint the unit.
                    if table.a7.is_some()
                        && super::derived_numeric::numeric_call(self, table, interner, sym, after)
                    {
                        if let Some(proofs) = table.a7.as_mut() {
                            proofs.numeric_test = true;
                        }
                        continue;
                    }
                    let Some(defs) = self.definitions.get(&sym) else {
                        table.derived_test_taint = true;
                        continue;
                    };
                    let e = &table.entries[&sym];
                    if (e.any_func_like && e.any_obj_like)
                        || table.pragma_pushed_or_popped.contains(&sym)
                    {
                        table.derived_test_taint = true;
                    }
                    let first = visited.insert(sym);
                    for def in defs {
                        if first {
                            pending.push((def.body.as_slice(), def.params.as_slice(), site));
                        }
                        let mut products = Vec::new();
                        if def.products(after, params, interner, opts, &mut products).is_none() {
                            table.derived_test_taint = true;
                        }
                        for name in products {
                            if !table.entries.get(&name).is_some_and(NameEntry::has_def) {
                                if !table.entries.contains_key(&name) {
                                    syms.push(name);
                                }
                                table.mark_tested_opt(name, site);
                            } else if table.entries[&name].paste_star {
                                // Rescanning a product can invoke another paste with
                                // tokens spliced in from outside this replacement list.
                                table.derived_test_taint = true;
                            }
                        }
                    }
                }
            }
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

impl Definition {
    fn products(
        &self,
        after: &[Atom],
        outer: &[Symbol],
        interner: &Interner,
        opts: LexOptions,
        products: &mut Vec<Symbol>,
    ) -> Option<()> {
        if self.irregular || self.body.iter().any(|t| matches!(t, Atom::Ident(s, _) if matches!(interner.as_str(*s), "__VA_OPT__" | "__VA_ARGS__"))) {
            return None;
        }
        let args = if self.function {
            arguments(after, self.params.len())?
        } else if after.first() == Some(&Atom::Punct(Punct::LParen)) {
            return None;
        } else {
            Vec::new()
        };
        let paste = Atom::Punct(Punct::HashHash);
        let mut i = 0;
        while i < self.body.len() {
            if self.body[i] == paste {
                return None;
            }
            if self.body.get(i + 1) != Some(&paste) {
                i += 1;
                continue;
            }
            if i > 0 && self.body[i - 1] == Atom::Punct(Punct::Hash) {
                return None;
            }
            let mut pieces = Vec::new();
            loop {
                let operand = match *self.body.get(i)? {
                    Atom::Ident(s, true) if self.params.contains(&s) => {
                        let [arg] = args[self.params.iter().position(|p| *p == s)?] else {
                            return None;
                        };
                        if matches!(arg, Atom::Ident(a, _) if outer.contains(a)) {
                            return None;
                        }
                        *arg
                    }
                    other => other,
                };
                let (Atom::Ident(s, true) | Atom::Number(s)) = operand else { return None };
                pieces.push(interner.as_str(s));
                i += 1;
                if self.body.get(i) != Some(&paste) {
                    break;
                }
                i += 1;
            }
            // The order of ## operations is unspecified. Check every possible
            // intermediate token, but only the final product gets rescanned.
            // Bound the quadratic work on very long replacement lists.
            if pieces.len() > 32 {
                return None;
            }
            for start in 0..pieces.len() - 1 {
                for end in start + 2..=pieces.len() {
                    match lex_paste(interner, opts, &pieces[start..end].concat())? {
                        TokKind::Identifier(s) => {
                            if start == 0 && end == pieces.len() {
                                products.push(s);
                            }
                        }
                        TokKind::PpNumber => {}
                        _ => return None,
                    }
                }
            }
        }
        Some(())
    }
}
