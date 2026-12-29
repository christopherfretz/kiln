//! What a qualified name can find at the end of the unit places its
//! namespace qualifier under a map ([namespace.qual], [namespace.udir],
//! [temp.over.link]; spec/ast.md §18.12.9, WP-6908). Every accepted shape is
//! compared with the edited program, written out and parsed.

use std::path::Path;

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{UnkeyableReason, decl_identity_key_or_reason};

use super::qualified::{BACK, Key, LEVELS, facing, subject};
use super::qualifier_rows::an_empty_plan_is_no_map;
use super::{
    DeclIdentityMove, DeclIdentityMoveError, NamespaceRename, RENAME, lookup, parse, plain, scratch,
};

/// Ends the lines whose declarations the plan selects.
const MOVES: &str = "// moves";
/// Ends the lines whose declarations stay in a namespace that moves.
const STAYS: &str = "// stays";

/// `ns` and every declaration in it, but for the using-directives.
fn all_of(ast: &Ast, ns: DeclId, out: &mut Vec<DeclId>) {
    out.push(ast.first(ns));
    for d in ast.redecls_of(ns).flat_map(|opening| ast.members(opening)) {
        match ast.decls.get(d).kind() {
            DeclKind::Namespace if ast.first(d) == d => all_of(ast, d, out),
            DeclKind::Namespace | DeclKind::UsingDirective | DeclKind::Empty => {}
            _ => out.push(d),
        }
    }
}

/// The declarations of `ns` whose name is on a line ending in `mark`.
fn marked(fe: &FrontEnd<'_, '_>, text: &str, ns: DeclId, mark: &str) -> Vec<DeclId> {
    let mut all = Vec::new();
    all_of(fe.ast, ns, &mut all);
    all.retain(|&d| {
        let name = fe.ast.decl_extents.get(d).and_then(|e| fe.sm.offset_of(e.name.lo));
        let (_, at) = name.or_else(|| fe.sm.offset_of(fe.ast.decls.get(d).loc())).unwrap();
        text[at as usize..].lines().next().unwrap().ends_with(mark)
    });
    assert_eq!(all.is_empty(), !text.contains(mark));
    all
}

/// The key of `what` in `text` under the plan its marks give.
pub(super) fn planned<T: Send>(
    path: &Path,
    text: &str,
    compat: u8,
    rename: NamespaceRename<'_>,
    what: impl FnOnce(&Ast, DeclId) -> DeclId + Send,
    then: impl FnOnce(&FrontEnd<'_, '_>, Key) -> T + Send,
) -> T {
    parse(path, text, compat, |fe| {
        let ns = lookup(fe.ast, fe.ast.tu, rename.from[0]);
        an_empty_plan_is_no_map(fe, rename);
        let (moves, stays) = (marked(fe, text, ns, MOVES), marked(fe, text, ns, STAYS));
        let plan =
            DeclIdentityMove::with_stays(fe.ast, fe.sm, rename, &moves, &stays, &[]).unwrap();
        then(fe, plan.declaration_key(what(fe.ast, ns)))
    })
}

/// `before` under its plan has the keys of `after`, and the other way
/// round where `after` has marks too.
pub(super) fn equal(path: &Path, before: &str, after: &str) {
    for compat in LEVELS {
        for (one, other, rename) in [(before, after, RENAME), (after, before, BACK)] {
            if !one.contains(MOVES) {
                continue;
            }
            let there = planned(path, one, compat, rename, subject, |_, key| key);
            let new = parse(path, other, compat, |fe| {
                plain(fe, subject(fe.ast, lookup(fe.ast, fe.ast.tu, rename.to[0])))
            });
            assert_eq!(there, Ok(new), "{compat} {:?}\n{one}", rename.from);
        }
    }
}

/// The plan `text` marks refuses the key of `f`, for the lookup of `name` in
/// `ns` ("" is the global namespace); the same with the two names swapped.
pub(super) fn undecided(path: &Path, text: &str, ns: &str, name: &str) {
    for (from, rename) in [("legacy", RENAME), ("acme", BACK)] {
        let text = facing(text, from);
        for compat in LEVELS {
            planned(path, &text, compat, rename, subject, |fe, key| {
                let Err(DeclIdentityMoveError::UndecidedQualifier { ns: at, name: what }) = key
                else {
                    panic!("{key:?} {compat}\n{text}")
                };
                let ast = fe.ast;
                if ns.is_empty() {
                    assert_eq!(at, ast.tu);
                } else {
                    let at = ast.decls.get(at).name().as_ident().unwrap();
                    assert_eq!(ast.symbols().as_str(at), ns);
                }
                assert_eq!(what, DeclName::ident(ast.symbols().get(name).unwrap()));
            });
        }
    }
}

/// The library and `f`, in a namespace that moves whole.
fn whole(body: &str) -> String {
    format!("namespace legacy {{ // moves\n{body}\n}}\n")
}

/// Bodies whose `f` names `k` by a route; all of it moves.
const WHOLE: &[&str] = &[
    // A using-directive.
    "namespace in { template <class T> int k(T); }
namespace u { using namespace in; }
template <class T> auto f(T t) -> decltype(u::k(t));",
    // A versioned namespace.
    "namespace v1 { template <class T> int k(T); }
using namespace v1;
template <class T> auto f(T t) -> decltype(legacy::k(t));",
    // A using-declaration.
    "namespace in { template <class T> int k(T); }
namespace u { using in::k; }
template <class T> auto f(T t) -> decltype(u::k(t));",
    // An inline namespace, and one behind a using-directive.
    "inline namespace v1 { template <class T> int k(T); }
template <class T> auto f(T t) -> decltype(legacy::k(t));",
    "namespace in { inline namespace v1 { template <class T> int k(T); } }
namespace u { using namespace in; }
template <class T> auto f(T t) -> decltype(u::k(t));",
    // A using-directive of an inline namespace.
    "namespace in { template <class T> int k(T); }
namespace u { inline namespace v1 { using namespace in; } }
template <class T> auto f(T t) -> decltype(u::k(t));",
    // Two using-directives in a row, and a cycle.
    "namespace in { template <class T> int k(T); }
namespace mid { using namespace in; }
namespace u { using namespace mid; }
template <class T> auto f(T t) -> decltype(u::k(t));",
    "namespace u { }
namespace in { using namespace u; template <class T> int k(T); }
namespace u { using namespace in; }
template <class T> auto f(T t) -> decltype(u::k(t));",
    // A using-declaration that names a using-declaration.
    "namespace in { template <class T> int k(T); }
namespace mid { using in::k; }
namespace u { using mid::k; }
template <class T> auto f(T t) -> decltype(u::k(t));",
    // A member hides what the using-directive reaches.
    "namespace in { template <class T> int k(T); }
namespace u { using namespace in; template <class T> int k(T *); }
template <class T> auto f(T *t) -> decltype(u::k(t));",
    // The using-directive that comes after `f` adds nothing `f` can find.
    "namespace in { template <class T> int k(T); }
namespace late { template <class T> int k(T *); }
namespace u { using namespace in; }
template <class T> auto f(T *t) -> decltype(u::k(t));
namespace u { using namespace late; }",
];

pub(super) fn programs() -> Vec<String> {
    WHOLE.iter().map(|body| whole(body)).collect()
}

#[test]
fn a_whole_move_takes_every_route_along() {
    let dir = scratch("wp6908-whole");
    let path = dir.join("unit.cpp");
    for body in WHOLE {
        let before = whole(body);
        let after = before.replace("legacy", "acme");
        equal(&path, &before, &after);
        for (compat, (one, other, rename)) in LEVELS
            .iter()
            .flat_map(|&c| [(c, (&before, &after, RENAME)), (c, (&after, &before, BACK))])
        {
            let find = |fe: &FrontEnd<'_, '_>, ns| subject(fe.ast, lookup(fe.ast, fe.ast.tu, ns));
            let there = parse(&path, one, compat, |fe| {
                let d = find(fe, rename.from[0]);
                decl_identity_key_or_reason(fe.ast, fe.sm, d, Some(rename))
            });
            let new = parse(&path, other, compat, |fe| plain(fe, find(fe, rename.to[0])));
            assert_eq!(there, Ok(new), "{compat}\n{one}");
        }
    }
}

/// The plan lists declarations; the rest of `in` stays.
#[test]
fn a_listed_direct_member_takes_its_qualifier_along() {
    let dir = scratch("wp6908-listed");
    let path = dir.join("unit.cpp");
    let before = "namespace legacy { namespace in {
template <class T> int k(T t) { return 7; } // moves
int other(int);
}
template <class T> auto f(T t) -> decltype(in::k(t)) { return in::k(t); } // moves
}
int main() { return legacy::f(0) - 7; }
";
    let after = "namespace legacy { namespace in { int other(int); } }
namespace acme { namespace in {
template <class T> int k(T t) { return 7; } // moves
}
template <class T> auto f(T t) -> decltype(in::k(t)) { return in::k(t); } // moves
}
int main() { return acme::f(0) - 7; }
";
    // `main` makes `legacy::f<int>` the subject; without it, `legacy::f` is.
    equal(&path, before, after);
    let template = |text: &str| text[..text.find("int main").unwrap()].to_owned();
    equal(&path, &template(before), &template(after));
}

/// What a selected namespace holds goes along, so the inline namespace
/// between `u` and `k` moves without a mark of its own.
#[test]
fn a_selected_namespace_takes_its_inline_namespace_along() {
    let dir = scratch("wp6908-selected");
    let path = dir.join("unit.cpp");
    let unit = |ns: &str| {
        format!(
            "namespace legacy {{ int other(int); }}\nnamespace {ns} {{
namespace u {{ // moves
inline namespace v1 {{ template <class T> int k(T); }} }}
template <class T> auto f(T t) -> decltype(u::k(t)); // moves\n}}\n"
        )
    };
    equal(&path, &unit("legacy"), &unit("acme"));
}

/// A canonical type keeps the expression of its first equivalent use, so what
/// that use found is not what `f` finds: `f(&x)` calls the staying `k(T *)`.
#[test]
fn an_earlier_use_does_not_place_the_qualifier() {
    let dir = scratch("wp6908-earlier");
    let path = dir.join("unit.cpp");
    let k = "template <class T> int k(T) { return 7; } // moves\n";
    let stays = "template <class T> int k(T *) { return 1; }\n";
    let f = "template <class T> auto f(T t) -> decltype(in::k(t)) { return in::k(t); } // moves\n";
    let array = "template <class T> void f(T (&t)[sizeof(in::k(T()))]); // moves\n";
    let g = "template <class T> auto g(T t) -> decltype(in::k(t)); // moves\n";
    let spelled = "template <class T> auto g(T t) -> decltype(legacy::in::k(t)); // moves\n";
    let g_array = "template <class T> void g(T (&t)[sizeof(in::k(T()))]); // moves\n";
    let body = "template <class T> void g(T t) { decltype(legacy::in::k(t)) x = 0; }\n";
    let unit = |first: &str, earlier: &str, second: &str, f: &str| {
        format!(
            "namespace legacy {{ namespace in {{\n{first}}}\n{earlier}namespace in {{\n{second}}}\n{f}}}\n"
        )
    };
    for text in [
        unit(k, g, stays, f),
        unit(k, spelled, stays, f),
        unit(k, "", stays, f),
        unit(k, g_array, stays, array),
        unit(stays, body, k, f),
        unit(stays, "", k, f),
        // The staying overload comes after `f`.
        unit(k, f, stays, ""),
    ] {
        undecided(&path, &text, "in", "k");
    }
}

/// What the plan does not take along keeps the qualifier from moving.
#[test]
fn a_route_with_a_part_that_stays_refuses_the_key() {
    let dir = scratch("wp6908-stays-on-route");
    let path = dir.join("unit.cpp");
    let f = "template <class T> auto f(T t) -> decltype(u::k(t)); // moves\n";
    let k = "template <class T> int k(T); // moves\n";
    let stays = "template <class T> int k(T *);\n";
    let u = "namespace u { // moves\nusing namespace in;\n}\n";
    for body in [
        // One declaration of the reached namespace stays.
        format!("namespace in {{\n{k}{stays}}}\n{u}{f}"),
        // `u` and `in::k` move, `in` does not.
        format!("namespace in {{\n{k}}}\n{u}{f}"),
        // The same with a namespace in the middle that holds no `k`.
        format!(
            "namespace in {{ // moves\n{stays}}}\nnamespace mid {{ using namespace in; }}\n\
             namespace u {{ // moves\nusing namespace mid;\n}}\n{f}"
        ),
        // `k` moves, the namespace with the using-directive does not.
        format!("namespace in {{\n{k}}}\nnamespace u {{ using namespace in; }}\n{f}"),
        // The set that a using-declaration names is split, whether the
        // using-declaration moves with its namespace, stays, or is listed.
        format!("namespace in {{\n{k}{stays}}}\nnamespace u {{ // moves\nusing in::k;\n}}\n{f}"),
        format!("namespace in {{\n{k}{stays}}}\nnamespace u {{ using in::k; }}\n{f}"),
        format!("namespace in {{\n{k}{stays}}}\nnamespace u {{\nusing in::k; // moves\n}}\n{f}"),
    ] {
        undecided(&path, &format!("namespace legacy {{\n{body}}}\n"), "u", "k");
    }
}

/// A using-directive goes along with the namespace that holds it and keeps
/// naming one that stays, below the source path or outside of it, also when
/// it comes after `f`.
#[test]
fn a_using_directive_that_moves_keeps_naming_what_stays() {
    let dir = scratch("wp6908-outside");
    let path = dir.join("unit.cpp");
    let lib = "namespace lib { template <class T> int k(T); }\n";
    let inner = "namespace in { template <class T> int k(T *); }\n";
    let f = "template <class T> auto f(T t) -> decltype(u::k(t));";
    for (before, after) in [
        (
            format!("{lib}{}", whole(&format!("namespace u {{ using namespace lib; }}\n{f}"))),
            format!("{lib}namespace acme {{ namespace u {{ using namespace lib; }}\n{f} }}\n"),
        ),
        (
            format!(
                "{lib}{}",
                whole(&format!(
                    "{inner}namespace u {{ using namespace in; using namespace lib; }}\n{f}"
                ))
            ),
            format!(
                "{lib}namespace acme {{ {inner}
namespace u {{ using namespace in; using namespace lib; }}\n{f} }}\n"
            ),
        ),
        (
            format!(
                "namespace legacy {{ {inner}namespace u {{ // moves\nusing namespace in; }}
{f} // moves\n}}\n"
            ),
            format!(
                "namespace legacy {{ {inner} }}
namespace acme {{ namespace u {{ using namespace legacy::in; }}\n{f} }}\n"
            ),
        ),
        (
            format!(
                "namespace legacy {{ namespace in {{ // moves\ntemplate <class T> int k(T *); }}
{lib}namespace u {{ // moves\nusing namespace in; }}\n{f} // moves
namespace u {{ using namespace lib; }} }}\n"
            ),
            format!(
                "namespace acme {{ {inner} }}\nnamespace legacy {{ {lib} }}
namespace acme {{ namespace u {{ using namespace in; }}\n{f}
namespace u {{ using namespace legacy::lib; }} }}\n"
            ),
        ),
    ] {
        equal(&path, &before, &after);
    }
}

/// A using-declaration is found as itself, wherever what it names goes: it
/// keeps its place or moves, and the edited one names the same declaration.
#[test]
fn a_using_declaration_is_placed_apart_from_what_it_names() {
    let dir = scratch("wp6908-shadow");
    let path = dir.join("unit.cpp");
    let k = "template <class T> int k(T);";
    let f = |q: &str| format!("template <class T> auto f(T t) -> decltype({q}::k(t));");
    let (fu, old, new) = (f("u"), f("legacy::u"), f("acme::u"));
    for (before, after) in [
        // Listed, with what it names; its namespace is not selected.
        (
            format!(
                "namespace legacy {{ namespace in {{\n{k} // moves\n}}
namespace u {{\nusing in::k; // moves\n}}\n{fu} // moves\n}}\n"
            ),
            format!(
                "namespace acme {{ namespace in {{ {k} }}
namespace u {{ using in::k; }}\n{new} }}\n"
            ),
        ),
        // It stays, and what it names is listed.
        (
            format!(
                "namespace legacy {{ namespace in {{\n{k} // moves\n}}
namespace u {{ using in::k; }}\n{fu} // moves\n}}\n"
            ),
            format!(
                "namespace acme {{ namespace in {{ {k} }} }}
namespace legacy {{ namespace u {{ using acme::in::k; }} }}\nnamespace acme {{ {old} }}\n"
            ),
        ),
        // It moves with `u`, and what it names stays.
        (
            format!(
                "namespace legacy {{ namespace in {{ {k} }}
namespace u {{ // moves\nusing in::k;\n}}\n{fu} // moves\n}}\n"
            ),
            format!(
                "namespace legacy {{ namespace in {{ {k} }} }}
namespace acme {{ namespace u {{ using legacy::in::k; }}\n{new} }}\n"
            ),
        ),
        // It names one that stays, which names a declaration that moves.
        (
            format!(
                "namespace legacy {{ namespace in {{ // moves\n{k} }}
namespace mid {{ using in::k; }}
namespace u {{ // moves\nusing mid::k;\n}}\n{fu} // moves\n}}\n"
            ),
            format!(
                "namespace acme {{ namespace in {{ {k} }} }}
namespace legacy {{ namespace mid {{ using acme::in::k; }} }}
namespace acme {{ namespace u {{ using legacy::mid::k; }}\n{new} }}\n"
            ),
        ),
        // It stays outside the source, which moves whole.
        (
            format!(
                "namespace legacy {{ // moves\nnamespace in {{ {k} }} }}
namespace u {{ using legacy::in::k; }}\nnamespace legacy {{ {fu} }}\n"
            ),
            format!(
                "namespace acme {{ namespace in {{ {k} }} }}
namespace u {{ using acme::in::k; }}\nnamespace acme {{ {fu} }}\n"
            ),
        ),
    ] {
        equal(&path, &before, &after);
        for compat in LEVELS.into_iter().filter(|_| before.starts_with("namespace legacy { //")) {
            let there = parse(&path, &before, compat, |fe| {
                let f = subject(fe.ast, lookup(fe.ast, fe.ast.tu, "legacy"));
                decl_identity_key_or_reason(fe.ast, fe.sm, f, Some(RENAME))
            });
            let new = parse(&path, &after, compat, |fe| {
                plain(fe, subject(fe.ast, lookup(fe.ast, fe.ast.tu, "acme")))
            });
            assert_eq!(there, Ok(new), "{compat}");
        }
    }
    // The listed one arrives beside another `k`.
    let beside = format!(
        "namespace acme {{ namespace u {{ template <class T> int k(T *); }} }}
namespace legacy {{ namespace in {{\n{k} // moves\n}}
namespace u {{\nusing in::k; // moves\n}}\n{fu} // moves\n}}\n"
    );
    undecided(&path, &beside, "u", "k");
    // What it names is split, whether it is listed or stays.
    for mark in [" // moves", ""] {
        let split = format!(
            "namespace legacy {{ namespace in {{\n{k} // moves
template <class T> int k(T *);\n}}
namespace u {{\nusing in::k;{mark}\n}}\n{fu} // moves\n}}\n"
        );
        undecided(&path, &split, "u", "k");
    }
}

/// A namespace that stays reaches a moving `k`: the edited name can find a
/// new `legacy::in::k`, or follow the using-directive.
#[test]
fn a_staying_namespace_that_reaches_a_moving_name_refuses_the_key() {
    let dir = scratch("wp6908-staying");
    let path = dir.join("unit.cpp");
    let k = "namespace legacy { // moves
namespace in { template <class T> int k(T) { return 7; } } }\n";
    for (directive, q, ns) in [
        ("namespace u { using namespace legacy::in; }", "u::", "u"),
        ("using namespace legacy::in;", "::", ""),
    ] {
        let f = format!(
            "namespace legacy {{ template <class T> auto f(T t) -> decltype({q}k(t)); }}\n"
        );
        let text = format!("{k}{directive}\n{f}");
        undecided(&path, &text, ns, "k");
        for compat in LEVELS {
            let why = parse(&path, &text, compat, |fe| {
                let f = subject(fe.ast, lookup(fe.ast, fe.ast.tu, "legacy"));
                decl_identity_key_or_reason(fe.ast, fe.sm, f, Some(RENAME))
            });
            assert!(matches!(why, Err(UnkeyableReason::UndecidedQualifier { .. })), "{why:?}");
        }
    }
}

/// Nothing that is found moves: the qualifier keeps its spelling, below the
/// source path, outside of it, and at the global namespace.
#[test]
fn a_qualifier_that_finds_only_staying_names_keeps_its_spelling() {
    let dir = scratch("wp6908-kept");
    let path = dir.join("unit.cpp");
    for (library, q) in [
        (
            "namespace legacy { namespace in { template <class T> int k(T); }
namespace u { using namespace in; } }",
            "legacy::u::",
        ),
        (
            "namespace lib { template <class T> int k(T); } namespace u { using namespace lib; }",
            "u::",
        ),
        ("template <class T> int k(T);", "::"),
    ] {
        let unit = |ns: &str| {
            format!(
                "{library}\nnamespace {ns} {{
template <class T> auto f(T t) -> decltype({q}k(t)); // moves\n}}\n"
            )
        };
        equal(&path, &unit("legacy"), &unit("acme"));
    }
}

/// The using-declaration or, as `shadow`, what it introduces.
pub(super) fn using(shadow: bool) -> impl FnOnce(&Ast, DeclId) -> DeclId + Send {
    move |ast, _| {
        let using = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Using).unwrap();
        if shadow { ast.using_shadows(using).next().unwrap() } else { using }
    }
}

/// `before` under its plan has the keys of `after` for the using-declaration
/// and for its shadow.
pub(super) fn using_equal(before: &str, after: &str, rename: NamespaceRename<'_>, name: &str) {
    let dir = scratch(name);
    let path = dir.join("unit.cpp");
    for (compat, shadow) in LEVELS.iter().flat_map(|&c| [(c, false), (c, true)]) {
        let there = planned(&path, before, compat, rename, using(shadow), |_, key| key);
        let new = parse(&path, after, compat, |fe| plain(fe, using(shadow)(fe.ast, fe.ast.tu)));
        assert_eq!(there, Ok(new), "{compat} {shadow}");
    }
}

/// [dcl.enum]: an unscoped enumerator is a member of the namespace of its
/// enumeration.
#[test]
fn an_enumerator_places_the_qualifier_of_a_using_declaration() {
    let before = "namespace legacy { namespace in {
enum E { e1 }; // moves
}
namespace keep {
using legacy::in::e1; // moves
} }\n";
    using_equal(before, &before.replace("legacy", "acme"), RENAME, "wp6908-enumerator");
}

/// The using-declaration moves alone; `u` stays with what it reaches.
#[test]
fn a_using_declaration_of_staying_names_keeps_its_qualifier() {
    let library = "namespace legacy { namespace in { int k(int); }
namespace u { using namespace in; } }\n";
    let user = |ns: &str| format!("{library}namespace {ns} {{\nusing legacy::u::k; // moves\n}}\n");
    using_equal(&user("legacy"), &user("acme"), RENAME, "wp6908-using-kept");
}

/// `mid` lies above the source path and only repeats the parent of `in`, so
/// it does not go along, and `u`, which found it, stays.
#[test]
fn a_component_above_the_source_path_stays_for_the_next_one() {
    const INNER: NamespaceRename<'_> =
        NamespaceRename { from: &["top", "mid", "in"], to: &["acme", "mid", "in"] };
    let using = "using top::mid::in::u::mid::in::k;\n";
    let before = format!(
        "namespace top {{ namespace mid {{ namespace in {{
int k(int); // moves
namespace u {{ using namespace top; }} }} }} }}\n{using}"
    );
    let after = format!(
        "namespace acme {{ namespace mid {{ namespace in {{ int k(int); }} }} }}
namespace top {{ namespace mid {{ namespace in {{ namespace u {{ using namespace acme; }} }} }} }}
{using}"
    );
    using_equal(&before, &after, INNER, "wp6908-above");
}

/// The key of the declaration names only the qualifier, that of a shadow also
/// what it found.
#[test]
fn a_using_declaration_through_a_staying_directive_is_undecided() {
    let dir = scratch("wp6908-using-directive");
    let path = dir.join("unit.cpp");
    let text = |ns: &str| {
        format!(
            "namespace {ns} {{ // moves
namespace in {{ int k(int); }} }}
namespace u {{ using namespace {ns}::in; }}
using u::k;\n"
        )
    };
    for ((from, to, rename), compat) in [("legacy", "acme", RENAME), ("acme", "legacy", BACK)]
        .iter()
        .flat_map(|d| LEVELS.map(|c| (*d, c)))
    {
        let key = planned(&path, &text(from), compat, rename, using(false), |_, key| key);
        assert!(matches!(key, Err(DeclIdentityMoveError::UndecidedQualifier { .. })), "{key:?}");
        let shadow = planned(&path, &text(from), compat, rename, using(true), |_, key| key);
        let new = parse(&path, &text(to), compat, |fe| plain(fe, using(true)(fe.ast, fe.ast.tu)));
        assert_eq!(shadow, Ok(new));
    }
}
