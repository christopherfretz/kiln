//! One numeric forwarding form in conditional expressions ([lex.ppnumber]).
//! This is intentionally not a rule for forwarding identifier arguments.

use super::derived_tests::{Atom, Definition, Inputs, arguments};
use super::{
    Interner, NameTable, Punct, Symbol, TokKind, is_integer_suffix, is_literal_suffix_paste,
};

struct Proof<'a> {
    syms: &'a Interner,
    table: &'a NameTable,
    inputs: &'a Inputs,
}

impl Proof<'_> {
    fn defs(&self, name: Symbol) -> Option<&[Definition]> {
        let entry = self.table.entries.get(&name)?;
        if entry.cmdline || entry.has_undef || self.table.pragma_pushed_or_popped.contains(&name) {
            return None;
        }
        let defs = self.inputs.definitions.get(&name)?;
        (!defs.is_empty() && defs.iter().all(|d| !d.irregular)).then_some(defs)
    }

    fn suffix(&self, s: Symbol, platform_alias: bool) -> bool {
        let name = self.syms.as_str(s);
        if is_integer_suffix(name) {
            return !self.table.entries.contains_key(&s);
        }
        // System stdint uses one indirection to an implementation suffix
        // macro. Its disabled widths have no definition on this target.
        // If left literally unexpanded, that one identifier pasted onto a
        // pp-number is itself part of the same pp-number.
        if platform_alias {
            if !matches!(
                name,
                "__INT8_C_SUFFIX__"
                    | "__INT16_C_SUFFIX__"
                    | "__INT24_C_SUFFIX__"
                    | "__INT32_C_SUFFIX__"
                    | "__INT40_C_SUFFIX__"
                    | "__INT48_C_SUFFIX__"
                    | "__INT56_C_SUFFIX__"
                    | "__INT64_C_SUFFIX__"
            ) {
                return false;
            }
            if !self.table.entries.contains_key(&s) {
                return true;
            }
            if !self.table.entries[&s].is_platform() {
                return false;
            }
        }
        let Some(defs) = self.defs(s) else { return false };
        let e = &self.table.entries[&s];
        if e.is_open() || e.any_func_like {
            return false;
        }
        defs.iter().all(|d| match d.body.as_slice() {
            [] => true,
            [Atom::Ident(terminal, true)] => {
                let token = self.syms.as_str(*terminal);
                if is_integer_suffix(token) {
                    !self.table.entries.contains_key(terminal)
                } else {
                    !platform_alias && e.is_platform() && self.suffix(*terminal, true)
                }
            }
            _ => false,
        })
    }

    fn join(&self, name: Symbol) -> bool {
        self.defs(name).is_some_and(|defs| {
            defs.iter().all(|d| {
                let [a, b] = d.params.as_slice() else {
                    return false;
                };
                d.function
                    && a != b
                    && d.body
                        == [
                            Atom::Ident(*a, true),
                            Atom::Punct(Punct::HashHash),
                            Atom::Ident(*b, true),
                        ]
            })
        })
    }

    fn add_suffix(&self, name: Symbol) -> bool {
        self.defs(name).is_some_and(|defs| {
            defs.iter().all(|d| {
                let [v, suffix] = d.params.as_slice() else {
                    return false;
                };
                let [
                    Atom::Ident(join, true),
                    Atom::Punct(Punct::LParen),
                    Atom::Ident(lhs, true),
                    Atom::Punct(Punct::HashHash),
                    Atom::Ident(rhs, true),
                    Atom::Punct(Punct::Comma),
                    Atom::Ident(last, true),
                    Atom::Punct(Punct::RParen),
                ] = d.body.as_slice()
                else {
                    return false;
                };
                d.function
                    && last == suffix
                    && !d.params.contains(join)
                    && rhs != suffix
                    && is_literal_suffix_paste(
                        *v,
                        [
                            TokKind::Identifier(*lhs),
                            TokKind::Punct(Punct::HashHash),
                            TokKind::Identifier(*rhs),
                        ],
                        self.syms,
                    )
                    && self.join(*join)
            })
        })
    }

    fn wrapper(&self, name: Symbol) -> bool {
        let Some(defs) = self.defs(name) else {
            return false;
        };
        let mut forwarded = false;
        for d in defs {
            let [v] = d.params.as_slice() else {
                return false;
            };
            if !d.function {
                return false;
            }
            match d.body.as_slice() {
                [
                    Atom::Ident(left, true),
                    Atom::Punct(Punct::HashHash),
                    Atom::Ident(right, true),
                ] if is_literal_suffix_paste(
                    *v,
                    [
                        TokKind::Identifier(*left),
                        TokKind::Punct(Punct::HashHash),
                        TokKind::Identifier(*right),
                    ],
                    self.syms,
                ) => {}
                [
                    Atom::Ident(helper, true),
                    Atom::Punct(Punct::LParen),
                    Atom::Ident(arg, true),
                    Atom::Punct(Punct::Comma),
                    Atom::Ident(suffix, true),
                    Atom::Punct(Punct::RParen),
                ] if arg == v
                    && helper != v
                    && suffix != v
                    && self.add_suffix(*helper)
                    && self.suffix(*suffix, false) =>
                {
                    forwarded = true;
                }
                _ => return false,
            }
        }
        forwarded
    }
}

pub(super) fn numeric_call(
    inputs: &Inputs,
    table: &NameTable,
    syms: &Interner,
    name: Symbol,
    after: &[Atom],
) -> bool {
    matches!(after, [Atom::Punct(Punct::LParen), Atom::Number(_), Atom::Punct(Punct::RParen), ..])
        && arguments(after, 1).is_some()
        && Proof { syms, table, inputs }.wrapper(name)
}
