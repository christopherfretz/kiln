//! The rule for the qualifier of an unresolved name under a map (spec/ast.md
//! §18.12.9), one program for each of its decisions. Each is compared with
//! the edited unit: the key of the reader `f` and how many `k` it finds.

use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{UnkeyableReason, decl_identity_key_or_reason, definition_candidate_row};
use kiln_source::Span;

use super::qualified::{Key, LEVELS};
use super::qualified_closure::{planned, using, using_equal};
use super::{
    DeclIdentityMove, DeclIdentityMoveError, NamespaceRename, RENAME, parse, plain, scratch,
};

const K: &str = "template <class T> int k(T);";
const POINTER: &str = "template <class T> int k(T *);";
const VERSIONED: NamespaceRename<'_> =
    NamespaceRename { from: &["legacy", "v1"], to: &["acme", "v1"] };

fn reader(q: &str) -> String {
    format!("template <class T> auto f(T t) -> decltype({q}::k(t));")
}

fn the_reader(ast: &Ast, _: DeclId) -> DeclId {
    let is_f = |d: DeclId| {
        let n = ast.decls.get(d);
        n.kind() == DeclKind::FunctionTemplate
            && n.name().as_ident().is_some_and(|n| ast.symbols().as_str(n) == "f")
    };
    ast.decls.ids().find(|&d| is_f(d)).unwrap()
}

/// How many declarations the qualified name of `f` finds.
fn found(fe: &FrontEnd<'_, '_>, text: &str) -> usize {
    let at = text.find("k(t)").unwrap();
    let file = fe.main_file.unwrap();
    let loc = |at: usize| fe.sm.loc(file, u32::try_from(at).unwrap());
    let row = definition_candidate_row(fe.ast, Span { lo: loc(at), hi: loc(at + 1) });
    fe.ast.written_refs.found_at_definition(row.unwrap().unwrap()).unwrap().decls.len()
}

struct Row<'a> {
    before: &'a str,
    after: &'a str,
    rename: NamespaceRename<'a>,
    /// The bare rename must say the same.
    bare: bool,
}

impl Row<'_> {
    /// Under the map `f` has its key of the edited unit, or none; it finds
    /// `counts` declarations before and after.
    fn check(&self, answered: bool, counts: (usize, usize)) {
        let dir = scratch("wp6908-row");
        let path = dir.join("unit.cpp");
        for compat in LEVELS {
            let (key, old) =
                planned(&path, self.before, compat, self.rename, the_reader, |fe, key: Key| {
                    (key, found(fe, self.before))
                });
            let bare = parse(&path, self.before, compat, |fe| {
                let f = the_reader(fe.ast, fe.ast.tu);
                decl_identity_key_or_reason(fe.ast, fe.sm, f, Some(self.rename))
            });
            let (new, edited) = parse(&path, self.after, compat, |fe| {
                (found(fe, self.after), plain(fe, the_reader(fe.ast, fe.ast.tu)))
            });
            assert_eq!((old, new), counts, "{compat}\n{}", self.after);
            if answered {
                assert_eq!(key.as_ref(), Ok(&edited), "{compat}\n{}", self.before);
            } else {
                let undecided =
                    matches!(key, Err(DeclIdentityMoveError::UndecidedQualifier { .. }));
                assert!(undecided, "{compat} {key:?}\n{}", self.before);
            }
            if !self.bare {
            } else if answered {
                assert_eq!(bare.as_ref(), Ok(&edited), "{compat}\n{}", self.before);
            } else {
                let undecided = matches!(bare, Err(UnkeyableReason::UndecidedQualifier { .. }));
                assert!(undecided, "{compat} {bare:?}\n{}", self.before);
            }
        }
    }
}

fn whole<'a>(before: &'a str, after: &'a str) -> Row<'a> {
    Row { before, after, rename: RENAME, bare: true }
}

fn part<'a>(before: &'a str, after: &'a str) -> Row<'a> {
    Row { before, after, rename: RENAME, bare: false }
}

/// Without the map the key of `f` is the same in
/// both, though it finds another set there.
fn same_bytes(before: &str, after: &str) {
    let dir = scratch("wp6908-bytes");
    let path = dir.join("unit.cpp");
    let key = |text| parse(&path, text, 22, |fe| plain(fe, the_reader(fe.ast, fe.ast.tu)));
    assert_eq!(key(before), key(after));
}

/// Every overload stays although its namespace moves.
#[test]
fn a_set_that_stays_keeps_the_qualifier_in_a_moving_namespace() {
    let before = format!(
        "namespace legacy {{ // moves\nnamespace in {{\n{K} // stays\n{POINTER} // stays\n}}\n{}\n}}\n",
        reader("in")
    );
    let after = format!(
        "namespace legacy {{ namespace in {{ {K} {POINTER} }} }}\nnamespace acme {{ {} }}\n",
        reader("legacy::in")
    );
    part(&before, &after).check(true, (2, 2));
    // One of them moves.
    let split = before.replacen(" // stays", "", 1);
    let after = format!(
        "namespace legacy {{ namespace in {{ {POINTER} }} }}
namespace acme {{ namespace in {{ {K} }}\n{} }}\n",
        reader("legacy::in")
    );
    part(&split, &after).check(false, (2, 1));
}

/// The destination has a `k` of its own.
#[test]
fn a_name_that_the_destination_holds_too_has_no_key() {
    let old = format!("namespace acme {{ namespace in {{ {POINTER} }} }}\n");
    let new = format!("{old}namespace acme {{ namespace in {{ {K} }}\n{} }}\n", reader("in"));
    let f = reader("in");
    let before = format!("{old}namespace legacy {{ // moves\nnamespace in {{ {K} }}\n{f} }}\n");
    whole(&before, &new).check(false, (1, 2));
    let listed =
        format!("{old}namespace legacy {{ namespace in {{\n{K} // moves\n}}\n{f} // moves\n}}\n");
    part(&listed, &new).check(false, (1, 2));
    // Another namespace that moves brings it.
    let before = format!(
        "namespace legacy {{ // moves\nnamespace lib {{ {POINTER} }}
namespace in {{ {K} }} }}\nnamespace acme {{ namespace lib {{ }}
namespace in {{ using namespace lib; }} }}\n{}\n",
        reader("legacy::in")
    );
    let after = format!(
        "namespace acme {{ namespace lib {{ {POINTER} }}\nnamespace in {{ using namespace lib; }}
namespace in {{ {K} }} }}\n{}\n",
        reader("acme::in")
    );
    // The member hides the other one.
    whole(&before, &after).check(false, (1, 1));
}

/// The namespace asked stays, and a `k` lands in it.
#[test]
fn a_name_that_a_moving_declaration_joins_has_no_key() {
    let old = format!("namespace acme {{ namespace in {{ {POINTER} }} }}\n");
    let f = reader("acme::in");
    let before = format!("{old}namespace legacy {{ // moves\nnamespace in {{ {K} }} }}\n{f}\n");
    let after = format!("{old}namespace acme {{ namespace in {{ {K} }} }}\n{f}\n");
    whole(&before, &after).check(false, (1, 2));
    same_bytes(&before, &after);
}

/// A moving `k` in an unnamed namespace, also under the bare rename.
#[test]
fn a_name_in_an_unnamed_namespace_moves_with_it() {
    let unit = |ns: &str, mark: &str| {
        format!(
            "namespace {ns} {{{mark}\nnamespace in {{ namespace {{ {K} }} }} }}\n{}\n",
            reader(&format!("{ns}::in"))
        )
    };
    whole(&unit("legacy", " // moves"), &unit("acme", "")).check(true, (1, 1));
}

/// A direct member hides what a using-directive or an unnamed namespace
/// reaches, so the edited unit finds what the parse finds. The rule reads
/// both and refuses. The counts say that the sets are equal.
#[test]
fn a_hidden_name_of_the_destination_refuses_the_key() {
    let f = reader("legacy::in");
    let edited = reader("acme::in");
    for there in [
        format!("namespace in {{ namespace {{ {POINTER} }} }}"),
        format!("namespace lib {{ {POINTER} }} namespace in {{ using namespace lib; }}"),
    ] {
        let there = format!("namespace acme {{ {there} }}\n");
        let before =
            format!("{there}namespace legacy {{\nnamespace in {{\n{K} // moves\n}} }}\n{f}\n");
        let after = format!("{there}namespace acme {{ namespace in {{ {K} }} }}\n{edited}\n");
        part(&before, &after).check(false, (1, 1));
    }
}

/// The same with the hidden `k` at the source: only the visible one moves.
#[test]
fn a_hidden_name_of_the_source_refuses_the_key() {
    let lib = format!("namespace lib {{ {POINTER} }}");
    let directive = "namespace in { using namespace lib; }";
    let before = format!(
        "namespace legacy {{ {lib} {directive}\nnamespace in {{\n{K} // moves\n}} }}\n{}\n",
        reader("legacy::in")
    );
    let after = format!(
        "namespace legacy {{ {lib} {directive} }}\nnamespace acme {{ namespace in {{ {K} }} }}\n{}\n",
        reader("acme::in")
    );
    part(&before, &after).check(false, (1, 1));
}

/// A listed member of an inline namespace lands where only a using-directive
/// of the destination reaches it: another way, which other names can hide.
#[test]
fn a_name_reached_in_another_way_has_no_key() {
    let there = "namespace acme { namespace in { namespace v1 { } using namespace v1; } }\n";
    let before = format!(
        "{there}namespace legacy {{ namespace in {{ inline namespace v1 {{\n{K} // moves\n}} }} }}\n{}\n",
        reader("legacy::in")
    );
    let after = format!(
        "{there}namespace acme {{ namespace in {{ namespace v1 {{ {K} }} }} }}\n{}\n",
        reader("acme::in")
    );
    part(&before, &after).check(false, (1, 1));
    // An inline namespace there takes it as the source had it.
    let inline = |text: &str| {
        text.replace(
            "in { namespace v1 { } using namespace v1; }",
            "in { inline namespace v1 { } }",
        )
    };
    part(&inline(&before), &inline(&after)).check(true, (1, 1));
    // Without a namespace there the edit chooses how to write it.
    let none = before.replace(there, "");
    let after = format!(
        "namespace acme {{ namespace in {{ inline namespace v1 {{ {K} }} }} }}\n{}\n",
        reader("acme::in")
    );
    part(&none, &after).check(false, (1, 1));
}

/// The inline namespaces of a side are found by path, not by selection: a
/// listed member lands in the inline namespace of a staying one.
#[test]
fn a_listed_member_lands_in_the_inline_namespace_there() {
    let there = format!(
        "namespace acme {{ inline namespace v1 {{ {POINTER} template <class T> int k(T **); }} }}\n"
    );
    let f = reader("acme");
    let before =
        format!("{there}namespace legacy {{ inline namespace v1 {{\n{K} // moves\n}} }}\n{f}\n");
    let after = format!("{there}namespace acme {{ inline namespace v1 {{ {K} }} }}\n{f}\n");
    part(&before, &after).check(false, (2, 3));
    same_bytes(&before, &after);
}

/// The source itself is an inline namespace, so nothing lands in `acme`.
#[test]
fn a_renamed_inline_namespace_lands_in_the_one_there() {
    let there = format!("namespace acme {{ inline namespace v1 {{ {POINTER} }} }}\n");
    let f = reader("acme");
    let before =
        format!("{there}namespace legacy {{\ninline namespace v1 {{ // moves\n{K} }} }}\n{f}\n");
    let after = format!("{there}namespace acme {{ inline namespace v1 {{ {K} }} }}\n{f}\n");
    Row { rename: VERSIONED, ..whole(&before, &after) }.check(false, (1, 2));
    same_bytes(&before, &after);
}

/// The same where `acme` has no such namespace yet.
#[test]
fn a_renamed_inline_namespace_is_a_new_one_there() {
    let there = format!("namespace acme {{ {POINTER} }}\n");
    let f = reader("acme");
    let before =
        format!("{there}namespace legacy {{\ninline namespace v1 {{ // moves\n{K} }} }}\n{f}\n");
    let after = format!("{there}namespace acme {{ inline namespace v1 {{ {K} }} }}\n{f}\n");
    Row { rename: VERSIONED, ..whole(&before, &after) }.check(false, (1, 2));
    same_bytes(&before, &after);
}

/// The namespace that exists at the path says whether it is inline.
#[test]
fn a_namespace_that_exists_says_whether_it_is_inline() {
    let there = format!("namespace acme {{ {POINTER} namespace v1 {{ }} }}\n");
    let f = reader("acme");
    let before =
        format!("{there}namespace legacy {{ inline namespace v1 {{\n{K} // moves\n}} }}\n{f}\n");
    let after = format!("{there}namespace acme {{ namespace v1 {{ {K} }} }}\n{f}\n");
    part(&before, &after).check(true, (1, 1));
}

/// A using-directive that stays nominates a namespace that moves. It counts
/// only when the name is behind it.
#[test]
fn a_staying_directive_counts_when_the_name_is_behind_it() {
    let unit = |ns: &str, mark: &str, k: &str| {
        format!(
            "namespace {ns} {{{mark}\nnamespace in {{ {k} }} }}
namespace u {{ using namespace {ns}::in; {POINTER} }}\n{}\n",
            reader("u")
        )
    };
    let other = "int other(int);";
    whole(&unit("legacy", " // moves", other), &unit("acme", "", other)).check(true, (1, 1));
    let unnamed = format!("namespace {{ {K} }}");
    for k in [K, &unnamed] {
        whole(&unit("legacy", " // moves", k), &unit("acme", "", k)).check(false, (1, 1));
        let alone = |ns, mark| unit(ns, mark, k).replace(POINTER, "");
        whole(&alone("legacy", " // moves"), &alone("acme", "")).check(false, (1, 1));
    }
}

/// The namespace nominated has no `k`, but the one it merges into does. The
/// edited directive can only name that one.
#[test]
fn a_staying_directive_reaches_what_the_destination_holds() {
    let there =
        format!("namespace acme {{ namespace in {{ {K} }} }}\nnamespace lib {{ {POINTER} }}\n");
    let unit = |ns: &str, mark: &str| {
        format!(
            "{there}namespace {ns} {{{mark}\nnamespace in {{ int other(int); }} }}
namespace u {{ using namespace lib; using namespace {ns}::in; }}\n{}\n",
            reader("u")
        )
    };
    let (before, after) = (unit("legacy", " // moves"), unit("acme", ""));
    whole(&before, &after).check(false, (1, 2));
    same_bytes(&before, &after);
}

/// A using-directive of a namespace that is not selected does not go along
/// with the members listed out of it, nor does that of a selected one stay.
#[test]
fn a_using_directive_goes_with_its_namespace_only() {
    let lib = format!("namespace lib {{ {POINTER} }}\n");
    let f = reader("legacy::in");
    // The one `k` found is a member; the directive's stays behind.
    let before = format!(
        "{lib}namespace legacy {{\nnamespace in {{ // moves\nusing namespace lib;\n{K} // stays\n}} }}\n{f}\n"
    );
    let after = format!(
        "{lib}namespace acme {{ namespace in {{ using namespace lib; }} }}
namespace legacy {{ namespace in {{ {K} }} }}\n{f}\n"
    );
    part(&before, &after).check(false, (1, 1));
}

/// The using-directive of an inline namespace goes with that one, not with
/// the namespace around it, which stays.
#[test]
fn a_using_directive_of_an_inline_namespace_goes_with_it() {
    let lib = format!("namespace lib {{ {K} }}\n");
    let body = "using namespace lib; }";
    let before = format!(
        "{lib}namespace legacy {{ namespace in {{\ninline namespace v1 {{ // moves\n{body} }} }}\n{}\n",
        reader("legacy::in")
    );
    let after = format!(
        "{lib}namespace acme {{ namespace in {{ inline namespace v1 {{ {body} }} }}\n{}\n",
        reader("acme::in")
    );
    part(&before, &after).check(true, (1, 1));
}

/// What a using-declaration names is joined by another `k` in the move, or
/// split by it.
#[test]
fn a_using_declaration_that_would_name_another_set_refuses_the_key() {
    let there = format!("namespace acme {{ namespace in {{ {POINTER} }} }}\n");
    let uses = |ns: &str| format!("namespace u {{ using {ns}::in::k; }}\n{}\n", reader("u"));
    let before = format!(
        "{there}namespace legacy {{ // moves\nnamespace in {{ {K} }} }}\n{}",
        uses("legacy")
    );
    let after = format!("{there}namespace acme {{ namespace in {{ {K} }} }}\n{}", uses("acme"));
    whole(&before, &after).check(false, (1, 2));
}

/// Two names of one namespace are placed apart, in one key and between the
/// keys of one plan.
#[test]
fn two_names_of_one_namespace_have_an_answer_each() {
    let two = |of: &str, k: &str, h: &str| {
        format!("template <class T> auto f(T t, decltype({h}::h(t)) *) -> decltype({of}::{k}(t));")
    };
    let other = "template <class T> int h(T);";
    let before = format!(
        "namespace legacy {{ namespace in {{\n{K} // moves\n{other}\n}}\n{} // moves\n}}\n",
        two("in", "k", "in")
    );
    let after = format!(
        "namespace legacy {{ namespace in {{ {other} }} }}
namespace acme {{ namespace in {{ {K} }}\n{} }}\n",
        two("in", "k", "legacy::in")
    );
    part(&before, &after).check(true, (1, 1));
    // The destination has one of the two.
    for held in [K, other] {
        let there =
            format!("namespace acme {{ namespace in {{ {} }} }}\n", held.replace("(T)", "(T *)"));
        let unit = |ns: &str| {
            format!(
                "{there}namespace {ns} {{ // moves\nnamespace in {{ {K} {other} }}\n{} }}\n",
                two("in", "k", "in")
            )
        };
        let counts = if held == K { 2 } else { 1 };
        whole(&unit("legacy"), &unit("acme")).check(false, (1, counts));
    }
}

/// A member access can name a function that no lookup finds before the
/// instantiation: the set is empty.
#[test]
fn a_name_that_finds_nothing_stays_unless_its_namespace_moves() {
    let dir = scratch("wp6908-empty");
    let path = dir.join("unit.cpp");
    let text = "namespace legacy { namespace in { int other(int); }
template <class T> auto f(T t) -> decltype(t.in::nothing());
template <class T> auto g(T t) -> decltype(t.::nothing()); }\n";
    let after = "namespace legacy { namespace in { int other(int); } }
namespace acme {
template <class T> auto f(T t) -> decltype(t.legacy::in::nothing());
template <class T> auto g(T t) -> decltype(t.::nothing()); }\n";
    let key_of = |fe: &FrontEnd<'_, '_>, plan: Option<&DeclIdentityMove<'_>>, name: &str| {
        let ast = fe.ast;
        let names = AstNames::for_keys(ast, fe.sm);
        let d = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && names.decl_key(d).ends_with(&format!("::{name}"))
            })
            .unwrap();
        (d, plan.map_or_else(|| Ok(plain(fe, d)), |p| p.declaration_key(d)))
    };
    for compat in LEVELS {
        let new =
            parse(&path, after, compat, |fe| ["f", "g"].map(|n| key_of(fe, None, n).1.unwrap()));
        parse(&path, text, compat, |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let ns = super::lookup(ast, ast.tu, "legacy");
            let readers = ["f", "g"].map(|n| key_of(fe, None, n).0);
            let listed = DeclIdentityMove::new(ast, sm, RENAME, &readers, &[]).unwrap();
            let moved = DeclIdentityMove::new(ast, sm, RENAME, &[ns], &[]).unwrap();
            let none = DeclIdentityMove::new(ast, sm, RENAME, &[], &[]).unwrap();
            for (name, new) in ["f", "g"].into_iter().zip(&new) {
                assert_eq!(key_of(fe, Some(&none), name).1, key_of(fe, None, name).1);
                assert_eq!(key_of(fe, Some(&listed), name).1.as_ref(), Ok(new));
            }
            let refused = key_of(fe, Some(&moved), "f").1;
            assert!(matches!(refused, Err(DeclIdentityMoveError::UndecidedQualifier { .. })));
            assert_eq!(key_of(fe, Some(&moved), "g").1.as_ref(), Ok(&new[1]));
        });
    }
}

/// The qualifier of a using-declaration goes where what it introduced is.
/// The enumeration without a name is listed, so its enumerator moves.
#[test]
fn a_using_declaration_keeps_naming_what_it_introduced() {
    for (name, before, after) in [
        (
            "wp6908-using-stays",
            "namespace legacy { // moves\nint k; // stays\nstruct B {}; }
namespace acme2 { using legacy::k; }\n",
            "namespace legacy { int k; } namespace acme { struct B {}; }
namespace acme2 { using legacy::k; }\n",
        ),
        (
            "wp6908-using-enumerator",
            "namespace legacy {\nenum { A }; // moves\n}
namespace acme { using legacy::A; }\n",
            "namespace acme { enum { A }; }\nnamespace acme { using acme::A; }\n",
        ),
        (
            "wp6908-using-target",
            "namespace legacy { // moves\nint k(int); }\nnamespace user { using legacy::k; }\n",
            "namespace acme { int k(int); }\nnamespace user { using acme::k; }\n",
        ),
        (
            "wp6908-using-both",
            "namespace legacy { // moves\nnamespace in { int k(int); } using in::k; }\n",
            "namespace acme { namespace in { int k(int); } using in::k; }\n",
        ),
        (
            "wp6908-using-inline",
            "namespace legacy { inline namespace v1 {\nint k(int); // moves\n} }
namespace user { using legacy::k; }\n",
            "namespace acme { inline namespace v1 { int k(int); } }
namespace user { using acme::k; }\n",
        ),
        (
            "wp6908-using-directive",
            "namespace legacy { // moves\nnamespace in { int k(int); }
namespace u { using namespace in; } }\nnamespace user { using legacy::u::k; }\n",
            "namespace acme { namespace in { int k(int); } namespace u { using namespace in; } }
namespace user { using acme::u::k; }\n",
        ),
    ] {
        using_equal(before, after, RENAME, name);
    }
}

/// The using-declaration has no key, but each shadow is placed by its own
/// target: the edited unit needs two using-declarations.
#[test]
fn a_using_declaration_of_a_split_set_has_no_key_but_its_shadows() {
    let dir = scratch("wp6908-using-split");
    let path = dir.join("unit.cpp");
    let text = "namespace legacy { // moves\nint k(int);\nint k(long); // stays\n}
namespace user { using legacy::k; }\n";
    let after = "namespace acme { int k(int); }\nnamespace legacy { int k(long); }
namespace user { using acme::k; using legacy::k; }\n";
    for compat in LEVELS {
        let key = planned(&path, text, compat, RENAME, using(false), |_, key| key);
        assert!(matches!(key, Err(DeclIdentityMoveError::UndecidedQualifier { .. })), "{key:?}");
        let shadows = |ast: &Ast| {
            let usings = ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Using);
            usings.flat_map(|u| ast.using_shadows(u).collect::<Vec<_>>()).collect::<Vec<_>>()
        };
        let mut new = parse(&path, after, compat, |fe| {
            shadows(fe.ast).into_iter().map(|d| plain(fe, d)).collect::<Vec<_>>()
        });
        new.sort();
        for n in [0, 1] {
            let pick = |ast: &Ast, _: DeclId| shadows(ast)[n];
            let key = planned(&path, text, compat, RENAME, pick, |_, key| key).unwrap();
            assert!(new.contains(&key), "{compat} {n}");
        }
    }
}

/// Every declaration has the bytes of no map under a plan that selects
/// nothing, and an error only where there is no key.
pub(super) fn an_empty_plan_is_no_map(fe: &FrontEnd<'_, '_>, rename: NamespaceRename<'_>) {
    let ast = fe.ast;
    let plan = DeclIdentityMove::new(ast, fe.sm, rename, &[], &[]).unwrap();
    for d in ast.decls.ids().filter(|&d| ast.decls.get(d).kind() != DeclKind::TranslationUnit) {
        let none = decl_identity_key_or_reason(ast, fe.sm, d, None);
        assert_eq!(plan.declaration_key(d).ok(), none.ok(), "{:?}", ast.decls.get(d).kind());
    }
}

#[test]
fn an_empty_plan_writes_the_keys_of_no_map() {
    let dir = scratch("wp6908-empty-plan");
    let path = dir.join("unit.cpp");
    let mut texts = super::qualified::programs();
    texts.extend(super::qualified_closure::programs());
    texts.extend(super::qualifier_grid::sources());
    texts.push(format!(
        "namespace legacy {{ namespace in {{ {K} }} {} }}\n",
        "template <class T> auto f(T t) -> decltype(t.in::nothing());
template <class T> auto g(T t) -> decltype(t.::nothing());"
    ));
    assert!(texts.len() > 200);
    for text in &texts {
        parse(&path, text, 22, |fe| an_empty_plan_is_no_map(fe, RENAME));
    }
}
