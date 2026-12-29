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
use super::{
    DeclIdentityMove, DeclIdentityMoveError, NamespaceRename, RENAME, lookup, parse, plain, scratch,
};

/// Ends the lines whose declarations the plan selects.
const MOVES: &str = "// moves";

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

/// The declarations of `ns` whose name is on a line ending in [`MOVES`].
fn marked(fe: &FrontEnd<'_, '_>, text: &str, ns: DeclId) -> Vec<DeclId> {
    let mut all = Vec::new();
    all_of(fe.ast, ns, &mut all);
    all.retain(|&d| {
        let at = fe.ast.decl_extents.get(d).map_or(fe.ast.decls.get(d).loc(), |e| e.name.lo);
        let (_, at) = fe.sm.offset_of(at).unwrap();
        text[at as usize..].lines().next().unwrap().ends_with(MOVES)
    });
    assert!(!all.is_empty());
    all
}

/// The key of `what` in `text` under the plan its marks give.
fn planned<T: Send>(
    path: &Path,
    text: &str,
    compat: u8,
    rename: NamespaceRename<'_>,
    what: impl FnOnce(&Ast, DeclId) -> DeclId + Send,
    then: impl FnOnce(&FrontEnd<'_, '_>, Key) -> T + Send,
) -> T {
    parse(path, text, compat, |fe| {
        let ns = lookup(fe.ast, fe.ast.tu, rename.from[0]);
        let plan =
            DeclIdentityMove::new(fe.ast, fe.sm, rename, &marked(fe, text, ns), &[]).unwrap();
        then(fe, plan.declaration_key(what(fe.ast, ns)))
    })
}

/// `before` under its plan has the keys of `after`, and the other way
/// round where `after` has marks too.
fn equal(path: &Path, before: &str, after: &str) {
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
fn undecided(path: &Path, text: &str, ns: &str, name: &str) {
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
        // All of it stays.
        format!("namespace in {{\n{stays}}}\n{u}{f}"),
        // `u` and `in::k` move, `in` does not.
        format!("namespace in {{\n{k}}}\n{u}{f}"),
        // The same with a namespace in the middle that holds no `k`.
        format!(
            "namespace in {{ // moves\n{stays}}}\nnamespace mid {{ using namespace in; }}\n\
             namespace u {{ // moves\nusing namespace mid;\n}}\n{f}"
        ),
        // `k` moves, the namespace with the using-directive does not.
        format!("namespace in {{\n{k}}}\nnamespace u {{ using namespace in; }}\n{f}"),
        // A using-directive added after `f`.
        format!(
            "namespace in {{ // moves\n{stays}}}\nnamespace late {{\n{stays}}}\n{u}{f}\
             namespace u {{ using namespace late; }}\n"
        ),
        // The using-declaration moves, what it names does not; and reversed.
        format!("namespace in {{\n{stays}}}\nnamespace u {{ // moves\nusing in::k;\n}}\n{f}"),
        format!("namespace in {{\n{k}}}\nnamespace u {{ using in::k; }}\n{f}"),
        // A using-declaration names one that stays.
        format!(
            "namespace in {{ // moves\n{stays}}}\nnamespace mid {{ using in::k; }}\n\
             namespace u {{ // moves\nusing mid::k;\n}}\n{f}"
        ),
    ] {
        undecided(&path, &format!("namespace legacy {{\n{body}}}\n"), "u", "k");
    }
}

/// `lib` is outside the source path: alone it leaves a moving `u` with a
/// staying `k`, beside `in` it splits the set.
#[test]
fn a_using_directive_out_of_the_source_path_refuses_the_key() {
    let dir = scratch("wp6908-outside");
    let path = dir.join("unit.cpp");
    for directives in ["using namespace lib;", "using namespace in; using namespace lib;"] {
        let body = format!(
            "namespace in {{ template <class T> int k(T *); }}
namespace u {{ {directives} }}
template <class T> auto f(T t) -> decltype(u::k(t));"
        );
        let text = format!("namespace lib {{ template <class T> int k(T); }}\n{}", whole(&body));
        undecided(&path, &text, "u", "k");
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
        ("namespace u { using legacy::in::k; }", "u::", "u"),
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
fn using(shadow: bool) -> impl FnOnce(&Ast, DeclId) -> DeclId + Send {
    move |ast, _| {
        let using = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Using).unwrap();
        if shadow { ast.using_shadows(using).next().unwrap() } else { using }
    }
}

/// `before` under its plan has the keys of `after` for the using-declaration
/// and for its shadow.
fn using_equal(before: &str, after: &str, rename: NamespaceRename<'_>, name: &str) {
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
{}",
        using.replace("mid::in::k", "mid::in::k")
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
