//! Rules 3 and 4 of the source lint of the outcome digest: whose options the
//! walker asks under, and which queries feed the visibility of a symbol.
//!
//! 3. The walker asks the queries that depend on the command line under the
//!    options that code generation gets for it. Outside a `#[cfg(test)] mod`
//!    it makes no such options ([`OPTIONS`], [`SETTINGS`]), and it makes the
//!    queries ([`QUERIES`]) in `Queries::new` alone.
//! 4. `xtask/outcome-visibility-sites.txt` pins the places of code
//!    generation that set the visibility of a symbol, each with the query
//!    that answers for it. The rows hold the answers of those queries.

use std::collections::BTreeMap;

use super::{CONSUMERS, Kind, PAGE, Tok, WALKER_DIR, after_group, all_sources, find_outside};
use super::{sources, tokens};

/// Structures of options that no place of the walker makes.
const OPTIONS: [&str; 3] = ["EmissionOpts", "OutcomeConfig", "VisibilityOptions"];
/// Enumerations of which no place of the walker names a value.
const SETTINGS: [&str; 1] = ["StaticDestructors"];
/// What makes a query, with the type it is called on.
const QUERIES: [(&str, &str); 3] = [("VisibilityQuery", "new"), ("Emit", "new"), ("", "target_of")];
/// Where the queries are made: the file, and the type of the `impl` whose
/// `new` makes them.
const HOME: (&str, &str) = ("crates/kiln_sema/src/outcome/queries.rs", "Queries");

const SITES_FILE: &str = "xtask/outcome-visibility-sites.txt";
/// What can feed a site.
const FEEDS: [&str; 4] = ["class_visibility", "constant", "decl_visibility", "type_visibility"];

/// The tokens of `Queries::new`, by index.
fn home(toks: &[Tok<'_>]) -> std::ops::Range<usize> {
    let word = |i: usize, text: &str| toks.get(i).is_some_and(|t: &Tok<'_>| t.text == text);
    let body = |from: usize| {
        let open = find_outside(toks, from, |t| t.is("{"))?;
        Some(open..after_group(toks, open))
    };
    let implementation = (0..toks.len()).filter(|&i| word(i, "impl")).find_map(|i| {
        let b = body(i)?;
        toks[i..b.start].iter().any(|t| t.text == HOME.1).then_some(b)
    });
    let new = implementation.and_then(|b| {
        let at = b.clone().find(|&i| word(i, "fn") && word(i + 1, "new"))?;
        body(at)
    });
    new.unwrap_or(0..0)
}

/// What the walker's file `rel` asks under options of its own.
fn own_options(rel: &str, src: &str) -> Vec<(usize, String)> {
    let toks = tokens(src);
    let home = if rel == HOME.0 { home(&toks) } else { 0..0 };
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate().filter(|(_, t)| t.kind == Kind::Word) {
        let is = |n: usize, p: &str| toks.get(i + n).is_some_and(|t| t.text == p);
        let before = |n: usize| i.checked_sub(n).map_or("", |p| toks[p].text);
        let result = before(1) == "->";
        let made = OPTIONS.contains(&t.text)
            && (is(1, "::") || is(1, "as") || is(1, "{") && !result && before(1) != "struct")
            && before(1) != "let";
        let set = SETTINGS.contains(&t.text) && (is(1, "::") || is(1, "as"));
        let default = t.text == "Default" && is(1, "::") && is(2, "default");
        let query = !home.contains(&i)
            && QUERIES.iter().any(|&(ty, f)| {
                if ty.is_empty() {
                    t.text == f && is(1, "(")
                } else {
                    t.text == ty && (is(1, "::") && is(2, f) || is(1, "as"))
                }
            });
        if made || set || default || query {
            let next = toks.get(i + 1..i + 3).unwrap_or_default();
            let next: String = next.iter().map(|t| t.text).collect();
            out.push((t.line, format!("{}{next}", t.text)));
        }
    }
    out
}

/// The places of a file that set the visibility of a symbol, by function,
/// and how many each has.
fn visibility_sites(src: &str) -> BTreeMap<String, usize> {
    let toks = tokens(src);
    let mut around: Vec<(&str, usize)> = Vec::new();
    let mut out = BTreeMap::new();
    for (i, t) in toks.iter().enumerate() {
        around.retain(|&(_, end)| i < end);
        if t.text == "fn"
            && let Some(name) = toks.get(i + 1).filter(|n| n.kind == Kind::Word)
            && let Some(body) = find_outside(&toks, i + 2, |t| t.is("{") || t.is(";"))
            && toks[body].is("{")
        {
            around.push((name.text, after_group(&toks, body)));
        }
        let is = |n: usize, p: &str| toks.get(i + n).is_some_and(|t| t.is(p));
        if t.text == "visibility"
            && i.checked_sub(1).is_some_and(|p| toks[p].is("."))
            && is(1, "=")
            && !is(2, "=")
        {
            let function = around.last().map_or("-", |f| f.0);
            *out.entry(function.to_owned()).or_default() += 1;
        }
    }
    out
}

#[test]
fn the_walker_asks_under_the_options_of_the_command_line() {
    let found: Vec<String> = all_sources(WALKER_DIR)
        .iter()
        .flat_map(|(rel, src)| {
            own_options(rel, src)
                .into_iter()
                .map(move |(line, what)| format!("{rel}:{line}: {what}"))
        })
        .collect();
    assert!(
        found.is_empty(),
        "The walker asks under the options of the command line ({PAGE}, 5.3): take the query \
         from `Queries`.\n{}",
        found.join("\n")
    );
}

#[test]
fn the_visibility_sites_are_pinned() {
    let text = std::fs::read_to_string(crate::util::repo_root().join(SITES_FILE))
        .expect("a readable pinned list");
    let pinned = super::pinned(&text);
    for (place, why) in &pinned {
        let feed = why.split([':', ' ']).next().unwrap_or_default();
        assert!(FEEDS.contains(&feed), "{SITES_FILE}: `{place}` is fed by one of {FEEDS:?}");
    }
    let found: Vec<String> = sources(CONSUMERS[0])
        .iter()
        .flat_map(|(rel, src)| {
            visibility_sites(src).into_iter().map(move |(f, n)| format!("{rel} {f} {n}"))
        })
        .collect();
    let new: Vec<&str> =
        found.iter().filter(|f| !pinned.contains_key(*f)).map(String::as_str).collect();
    let gone: Vec<&str> =
        pinned.keys().filter(|p| !found.contains(p)).map(String::as_str).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "The rows of the outcome digest hold what the shared visibility queries answer ({PAGE}, \
         5.3). Say in {SITES_FILE} which of them feeds the place; one that none feeds is moved \
         behind a query.\nnew:\n{}\nno longer there:\n{}",
        new.join("\n"),
        gone.join("\n")
    );
}

#[test]
fn options_of_the_walkers_own_are_found() {
    let own = [
        "fn f(a: &Ast) { a.fn_emission(d, EmissionOpts::default()); }",
        "fn f() { let o = EmissionOpts { c: false, gnu89_inline: false, clang_compat: 22 }; }",
        "fn f() { q(VisibilityOptions::default()); }",
        "fn f() { q(VisibilityOptions { value, ty, inlines_hidden, clang_compat }); }",
        "fn f() { q(OutcomeConfig::default()); }",
        "fn f() { start_sequence(em, StaticDestructors::All); }",
        "fn f() { start_sequence(em, Default::default()); }",
        "fn f(a: &Ast) { VisibilityQuery::new(a, o); }",
        "fn f(a: &Ast) { Emit::new(a, o); }",
        "fn f(a: &Ast) { let t = target_of(a); }",
        "use kiln_abi::emission::EmissionOpts as E;",
        "impl Other { fn new(a: &Ast) { Emit::new(a, o); } }",
    ];
    for src in own {
        for rel in ["crates/kiln_sema/src/outcome/rows.rs", HOME.0] {
            assert_eq!(own_options(rel, src).len(), 1, "{rel}: {src}");
        }
    }
    let home = "impl<'a> Queries<'a> { fn new(a: &'a Ast) -> Self { \
                Self { emit: Emit::new(a, c.emission), target: target_of(a) } } }";
    assert_eq!(own_options(HOME.0, home), []);
    assert_eq!(own_options("crates/kiln_sema/src/outcome/rows.rs", home).len(), 2);
    let after = format!("{home} impl Queries<'_> {{ fn other() {{ target_of(a); }} }}");
    assert_eq!(own_options(HOME.0, &after).len(), 1);
    let none = [
        "use kiln_abi::emission::EmissionOpts;",
        "pub struct OutcomeConfig { pub emission: EmissionOpts, pub visibility: VisibilityOptions }",
        "fn f(emit: Emit<'_>, dtors: StaticDestructors) { emit.function(d); }",
        "fn f() -> EmissionOpts { q.options() }",
        "fn f(c: OutcomeConfig) { let OutcomeConfig { literal_table, visibility: _ } = c; }",
        "#[cfg(test)]\nmod tests { fn t() { Emit::new(a, EmissionOpts::default()); } }",
        "// EmissionOpts::default()",
    ];
    for src in none {
        assert_eq!(own_options("crates/kiln_sema/src/outcome/rows.rs", src), [], "{src}");
    }
}

#[test]
fn a_planted_visibility_site_is_found() {
    let src = "fn a(g: &mut G) { g.visibility = v; if g.visibility == v {} }\n\
               fn b(g: &G) -> V { fn c(g: &mut G) { g.x.visibility = v; g.visibility = w; } g.visibility }\n\
               // g.visibility = v;\n\
               #[cfg(test)]\nmod t { fn t(g: &mut G) { g.visibility = v; } }";
    let expected = [("a".to_owned(), 1), ("c".to_owned(), 2)];
    assert_eq!(visibility_sites(src), expected.into());
}
