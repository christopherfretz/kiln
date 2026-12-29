//! The generators of docs/design/wp-6891-outcome-digest.md, 5.5: the text
//! of the edited unit for each pair, and the name map of the edit.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind as K;
use kiln_ast::dump::AstNames;
use kiln_driver::front_end::FrontEnd;
use kiln_lex::{LexOptions, Lexer, TokKind};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

/// One of the five generators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generator {
    Shift,
    Rename,
    Swap,
    Literal,
    Wrap,
}

impl Generator {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "shift" => Self::Shift,
            "rename" => Self::Rename,
            "swap" => Self::Swap,
            "literal" => Self::Literal,
            "wrap" => Self::Wrap,
            _ => return None,
        })
    }

    /// The pairs made of one file at most.
    const fn most(self) -> usize {
        match self {
            Self::Shift => 1,
            Self::Rename => 2,
            Self::Swap | Self::Literal | Self::Wrap => 3,
        }
    }
}

/// The name map of a pair.
#[derive(Clone, Debug)]
pub enum Map {
    Identity,
    /// The namespace of the path `from`, whose last component changes.
    Rename {
        from: Vec<String>,
        to: Vec<String>,
    },
    /// The declaration whose name is at `name` moves from the namespace
    /// `from` into the namespace `to` in it. `symbol` is `from` as a symbol
    /// has it.
    Move {
        from: Vec<String>,
        to: Vec<String>,
        symbol: Vec<String>,
        name: u32,
        kind: K,
    },
}

/// One pair: the edited text and the map of the edit.
#[derive(Clone, Debug)]
pub struct Edit {
    /// What was edited, for a report. Without a line number: the lists of
    /// known results hold it.
    pub label: String,
    pub text: String,
    pub map: Map,
}

/// The name of the namespace that *wrap* writes.
const WRAPPER: &str = "kiln_wrapper";

/// A token of the unit's own text.
struct Tok {
    range: Range<usize>,
    kind: TokKind,
    /// It is part of a preprocessing directive.
    directive: bool,
}

fn lex(text: &str) -> Vec<Tok> {
    let sm = SourceManager::new();
    let Ok(file) = sm.add_virtual("unit", text.to_owned()) else { return Vec::new() };
    let interner = Interner::new();
    let base = sm.loc(file, 0);
    let mut lexer = Lexer::new(&sm, &interner, file, base, LexOptions::default());
    let mut out = Vec::new();
    let (mut directive, mut last_end) = (false, 0);
    loop {
        let t = lexer.next();
        if t.is_eof() {
            return out;
        }
        let offset = |l: Loc| (l.to_raw() - base.to_raw()) as usize;
        let range = offset(t.span.lo)..offset(t.span.hi);
        // A directive ends with its line, but for a spliced one.
        let between = &text[last_end..range.start];
        if between.replace("\\\n", "").contains('\n') || out.is_empty() {
            directive = text[range.clone()].starts_with('#');
        }
        last_end = range.end;
        out.push(Tok { range, kind: t.kind, directive });
    }
}

/// The pairs of the unit `text`. `parse` gives a view of the parse of it,
/// with declaration extents, to those generators that need one.
pub fn edits(
    generator: Generator,
    text: &str,
    parse: impl FnOnce(&mut (dyn FnMut(&FrontEnd<'_, '_>) + Send)),
) -> Vec<Edit> {
    let toks = lex(text);
    let all = match generator {
        Generator::Shift => shift(text, &toks),
        Generator::Literal => literal(text, &toks),
        Generator::Rename | Generator::Swap | Generator::Wrap => {
            let mut out = Vec::new();
            parse(&mut |fe| {
                out = match generator {
                    Generator::Rename => rename(fe, text, &toks),
                    Generator::Swap => swap(fe, text, &toks),
                    Generator::Wrap => wrap(fe, text, &toks),
                    Generator::Shift | Generator::Literal => Vec::new(),
                };
            });
            out
        }
    };
    spread(all, generator.most())
}

/// `n` of `all`, evenly spread over it.
fn spread<T>(all: Vec<T>, n: usize) -> Vec<T> {
    let len = all.len();
    let picked: BTreeSet<usize> = (0..n.min(len)).map(|i| i * len / n.min(len)).collect();
    all.into_iter().enumerate().filter(|(i, _)| picked.contains(i)).map(|(_, t)| t).collect()
}

fn shift(text: &str, toks: &[Tok]) -> Vec<Edit> {
    let at = toks.first().map_or(text.len(), |t| t.range.start);
    // Before the line of the token.
    let at = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let text = format!("{}\n\n\n{}", &text[..at], &text[at..]);
    vec![Edit { label: "lines".to_owned(), text, map: Map::Identity }]
}

fn literal(text: &str, toks: &[Tok]) -> Vec<Edit> {
    let mut out: Vec<Edit> = Vec::new();
    let mut asserting = false;
    for t in toks.iter().filter(|t| !t.directive) {
        let word = &text[t.range.clone()];
        match t.kind {
            // Its change is an error, not a pair.
            TokKind::Identifier(_) if matches!(word, "static_assert" | "_Static_assert") => {
                asserting = true;
            }
            TokKind::Punct(_) if word == ";" => asserting = false,
            TokKind::PpNumber if !asserting => {
                let digits = word.bytes().take_while(u8::is_ascii_digit).count();
                let suffix = &word[digits..];
                let octal = digits > 1 && word.starts_with('0');
                let Ok(n) = word[..digits].parse::<u64>() else { continue };
                if octal || !suffix.bytes().all(|b| b"uUlLzZ".contains(&b)) || n == u64::MAX {
                    continue;
                }
                let new = format!("{}{suffix}", n + 1);
                let same = out.iter().filter(|e| e.label.starts_with(&format!("{word} "))).count();
                let edited = format!("{}{new}{}", &text[..t.range.start], &text[t.range.end..]);
                let label = format!("{word} #{}", same + 1);
                out.push(Edit { label, text: edited, map: Map::Identity });
            }
            _ => {}
        }
    }
    out
}

fn rename(fe: &FrontEnd<'_, '_>, text: &str, toks: &[Tok]) -> Vec<Edit> {
    let ast = fe.ast;
    let names = AstNames::for_keys(ast, fe.sm);
    // By identifier: the paths, and whether all of it is in this text.
    let mut found: BTreeMap<String, (BTreeSet<String>, bool)> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut taken = BTreeSet::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        let Some(id) = n.name().as_ident().map(|s| ast.symbols().as_str(s).to_owned()) else {
            continue;
        };
        if n.kind() == K::Namespace {
            let own = offset(fe, n.loc()).is_some();
            let e = found.entry(id.clone()).or_insert_with(|| {
                order.push(id);
                (BTreeSet::new(), true)
            });
            e.0.insert(names.decl_key(d));
            e.1 &= own;
        } else {
            taken.insert(id);
        }
    }
    let mut out = Vec::new();
    for id in order {
        let (paths, own) = &found[&id];
        let Some(path) = paths.first().filter(|_| paths.len() == 1 && *own) else { continue };
        if taken.contains(&id) || path.contains('(') || path == "std" || path.starts_with("std::") {
            continue;
        }
        // In the text only as that identifier.
        let is = |t: &&Tok| text[t.range.clone()] == *id;
        let inside = |t: &Tok| !is(&t) && text[t.range.clone()].contains(&id);
        if toks.iter().any(inside) || toks.iter().any(|t| t.directive && is(&t)) {
            continue;
        }
        let Some(fresh) = fresh(&id, text) else { continue };
        let mut edited = text.to_owned();
        for t in toks.iter().rev().filter(is) {
            edited.replace_range(t.range.clone(), &fresh);
        }
        let from: Vec<String> = path.split("::").map(str::to_owned).collect();
        let mut to = from.clone();
        *to.last_mut().expect("a path") = fresh;
        out.push(Edit { label: path.clone(), text: edited, map: Map::Rename { from, to } });
    }
    out
}

/// An identifier as long as `id` that is nowhere in `text`.
fn fresh(id: &str, text: &str) -> Option<String> {
    let letters = "qzjxkvwyQZJXKVWY";
    letters.chars().flat_map(|a| letters.chars().map(move |b| (a, b))).find_map(|(a, b)| {
        let mut s = String::from(a);
        s.extend(std::iter::repeat_n(b, id.len() - 1));
        (!text.contains(&s)).then_some(s)
    })
}

/// The offset of `loc` in the unit's main file.
fn offset(fe: &FrontEnd<'_, '_>, loc: Loc) -> Option<u32> {
    offset_in(fe.sm, fe.main_file?, loc)
}

fn offset_in(sm: &SourceManager, main: FileId, loc: Loc) -> Option<u32> {
    let (file, offset) = sm.file_and_offset(sm.expansion_loc(loc))?;
    (file == main).then_some(offset)
}

/// The entity whose declaration a *move* names.
pub fn named_at(fe: &FrontEnd<'_, '_>, name: u32, kind: K) -> Option<DeclId> {
    fe.ast.decls.ids().find(|&d| {
        let n = fe.ast.decls.get(d);
        n.kind() == kind && fe.ast.first(d) == d && offset(fe, n.loc()) == Some(name)
    })
}

/// A declaration written at namespace scope.
#[derive(Debug)]
struct Written {
    range: Range<usize>,
    decls: Vec<DeclId>,
    /// Of `Written`s: the one around it.
    parent: Option<usize>,
}

/// Every declaration at namespace scope of the main file, by place.
fn written(fe: &FrontEnd<'_, '_>) -> Vec<Written> {
    let ast = fe.ast;
    let mut by_range: BTreeMap<(usize, std::cmp::Reverse<usize>), Vec<DeclId>> = BTreeMap::new();
    for (d, _) in ast.decl_extents.iter() {
        let at_scope = ast.decls.get(d).ctx().is_some_and(|c| {
            matches!(
                ast.decls.get(c).kind(),
                K::TranslationUnit | K::Namespace | K::LinkageSpec | K::Export
            )
        });
        if !at_scope {
            continue;
        }
        let Ok(r) = ast.decl_file_range(d, fe.sm) else { continue };
        if Some(r.file) == fe.main_file && r.start < r.end {
            let key = (r.start as usize, std::cmp::Reverse(r.end as usize));
            by_range.entry(key).or_default().push(d);
        }
    }
    let mut out: Vec<Written> = Vec::new();
    for ((start, std::cmp::Reverse(end)), decls) in by_range {
        let around = |w: &Written| w.range.start <= start && end <= w.range.end;
        let parent = out.iter().rposition(around);
        let scope = |w: &Written| {
            w.decls.iter().all(|&d| {
                matches!(ast.decls.get(d).kind(), K::Namespace | K::LinkageSpec | K::Export)
            })
        };
        let crosses =
            out.iter().any(|w| w.range.start < start && start < w.range.end && w.range.end < end);
        if crosses || parent.is_some_and(|p| !scope(&out[p])) {
            // A friend, or a class in another declaration's specifiers.
            continue;
        }
        out.push(Written { range: start..end, decls, parent });
    }
    out
}

fn swap(fe: &FrontEnd<'_, '_>, text: &str, toks: &[Tok]) -> Vec<Edit> {
    let all = written(fe);
    let names = AstNames::for_keys(fe.ast, fe.sm);
    let says_something = |w: &Written| {
        w.decls.iter().any(|&d| fe.ast.decls.get(d).kind() != K::Empty)
            && !text[w.range.clone()].starts_with("static_assert")
            && !toks.iter().any(|t| t.directive && w.range.contains(&t.range.start))
    };
    let mut out = Vec::new();
    for (i, b) in all.iter().enumerate() {
        // The declaration before `b` in the same scope.
        let Some(a) = all[..i].iter().rev().find(|a| a.parent == b.parent) else { continue };
        let (x, y) = (a.range.clone(), b.range.clone());
        let apart =
            x.end <= y.start && !toks.iter().any(|t| (x.end..y.start).contains(&t.range.start));
        if !apart || !says_something(a) || !says_something(b) {
            continue;
        }
        let edited = format!(
            "{}{}{}{}{}",
            &text[..x.start],
            &text[y.clone()],
            &text[x.end..y.start],
            &text[x],
            &text[y.end..]
        );
        let label = format!("{} / {}", name(fe, &names, a), name(fe, &names, b));
        out.push(Edit { label, text: edited, map: Map::Identity });
    }
    out
}

fn name(fe: &FrontEnd<'_, '_>, names: &AstNames<'_>, w: &Written) -> String {
    let d = w.decls[0];
    let key = names.decl_key(d);
    if key.is_empty() { format!("{:?}", fe.ast.decls.get(d).kind()) } else { key }
}

fn wrap(fe: &FrontEnd<'_, '_>, text: &str, toks: &[Tok]) -> Vec<Edit> {
    let ast = fe.ast;
    let names = AstNames::for_keys(ast, fe.sm);
    let mut out = Vec::new();
    for w in written(fe) {
        // The map of an edit in the global namespace cannot be written: a
        // `NamespaceRename` from the empty path is refused.
        let Some(scope) = ast.decls.get(w.decls[0]).ctx() else { continue };
        if ast.decls.get(scope).kind() != K::Namespace {
            continue;
        }
        let path = names.decl_key(scope);
        if path.contains('(') || path == "std" || path.starts_with("std::") {
            continue;
        }
        // One entity: a template and its pattern are.
        let template = w.decls.iter().copied().find(|&d| {
            matches!(
                ast.decls.get(d).kind(),
                K::ClassTemplate | K::FunctionTemplate | K::VarTemplate | K::TypeAliasTemplate
            )
        });
        let d = match (template, &w.decls[..]) {
            (Some(t), _) => t,
            (None, &[d]) => d,
            (None, _) => continue,
        };
        let n = ast.decls.get(d);
        let entity = template.is_some()
            || matches!(
                n.kind(),
                K::Function | K::Var | K::CXXRecord | K::Enum | K::Typedef | K::TypeAlias
            );
        let extent = ast.decl_extent(d);
        let qualified = extent.is_none_or(|e| e.qual.is_valid() || !e.name.lo.is_valid());
        let once = ast.decls.ids().filter(|&r| ast.first(r) == ast.first(d)).count() == 1;
        if !entity || qualified || !once || ast.spec_info(d).is_some() {
            continue;
        }
        if toks.iter().any(|t| t.directive && w.range.contains(&t.range.start)) {
            continue;
        }
        let Some(at) = offset(fe, n.loc()) else { continue };
        let edited = format!(
            "{}namespace {WRAPPER} {{ {} }} using namespace {WRAPPER};{}",
            &text[..w.range.start],
            &text[w.range.clone()],
            &text[w.range.end..]
        );
        let from: Vec<String> = path.split("::").map(str::to_owned).collect();
        let mut to = from.clone();
        to.push(WRAPPER.to_owned());
        // A symbol has the namespaces as they are written around the
        // declaration: `namespace A { inline namespace I { namespace R {} }
        // namespace R { int y; } }` makes `A::R::y`.
        let written = |&d: &DeclId| ast.decls.lexical_ctx(d).or_else(|| ast.decls.get(d).ctx());
        let mut symbol: Vec<String> = std::iter::successors(written(&w.decls[0]), written)
            .filter(|&s| ast.decls.get(s).kind() == K::Namespace)
            .filter_map(|s| names.decl_key(s).rsplit("::").next().map(str::to_owned))
            .collect();
        symbol.reverse();
        let map = Map::Move { from, to, symbol, name: at, kind: n.kind() };
        out.push(Edit { label: names.decl_key(d), text: edited, map });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(edits: &[Edit]) -> Vec<&str> {
        edits.iter().map(|e| e.label.as_str()).collect()
    }

    #[test]
    fn only_integer_literals_of_the_program_change() {
        let text = "#define N 3\nint a = 1, b = 1u;\nstatic_assert(2 == 2);\ndouble d = 1.5;\nint c = 0x10 + 07 + 9;\n";
        let edits = literal(text, &lex(text));
        assert_eq!(labels(&edits), ["1 #1", "1u #1", "9 #1"]);
        assert!(edits[1].text.contains("a = 1, b = 2u;"));
    }

    #[test]
    fn a_shift_adds_lines_before_the_first_token() {
        let text = "//@ expect: run\n\n/* c */ int x;\n";
        let edits = shift(text, &lex(text));
        assert_eq!(edits[0].text, "//@ expect: run\n\n\n\n\n/* c */ int x;\n");
    }

    #[test]
    fn a_spliced_directive_goes_on() {
        let text = "#define A 1 \\\n 2\nint x = 3;\n";
        let edits = literal(text, &lex(text));
        assert_eq!(labels(&edits), ["3 #1"]);
    }

    #[test]
    fn the_picked_pairs_are_spread() {
        assert_eq!(spread((0..10).collect(), 3), [0, 3, 6]);
        assert_eq!(spread(vec![1, 2], 3), [1, 2]);
        assert!(spread(Vec::<u8>::new(), 3).is_empty());
    }
}
