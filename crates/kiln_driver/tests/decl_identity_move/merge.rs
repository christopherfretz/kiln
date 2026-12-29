//! WP-6917: a selected namespace whose destination exists merges into it
//! ([namespace.def.general], [namespace.udecl], [basic.scope.scope]).

use std::collections::BTreeMap;

use super::{
    Clash, DeclId, DeclIdentityMove, DeclIdentityMoveError as Error, RENAME, decl_identity_key,
    parse, plain, scratch,
};
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::names::DeclName;
use kiln_driver::DestinationCollisionKind::{DifferentTargets, Redundant};
use kiln_driver::front_end::FrontEnd;

pub(super) fn namespace(fe: &FrontEnd<'_, '_>, path: &str) -> DeclId {
    named(fe, path, |k| k == DeclKind::Namespace)
}

pub(super) fn named(fe: &FrontEnd<'_, '_>, name: &str, kind: impl Fn(DeclKind) -> bool) -> DeclId {
    let names = AstNames::for_keys(fe.ast, fe.sm);
    fe.ast
        .decls
        .ids()
        .find(|&d| kind(fe.ast.decls.get(d).kind()) && names.decl_key(d) == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

/// What the namespaces under `path` declare, one by one and without the
/// namespaces.
fn listed(fe: &FrontEnd<'_, '_>, path: &str) -> Vec<DeclId> {
    let ast = fe.ast;
    let names = AstNames::for_keys(ast, fe.sm);
    let below = |ns: DeclId| {
        ast.decls.get(ns).kind() == DeclKind::Namespace
            && names
                .decl_key(ns)
                .strip_prefix(path)
                .is_some_and(|r| r.is_empty() || r.starts_with("::"))
    };
    ast.decls
        .ids()
        .filter(|&d| {
            !matches!(
                ast.decls.get(d).kind(),
                DeclKind::Namespace | DeclKind::ParmVar | DeclKind::ImplicitParam
            ) && !kiln_ast::templates::is_template_parm_kind(ast.decls.get(d).kind())
                && ast.spec_info(d).is_none()
                && ast.semantic_parent(d).is_some_and(below)
        })
        .collect()
}

pub(super) fn answer(fe: &FrontEnd<'_, '_>, moved: &[DeclId], stays: &[DeclId]) -> String {
    let ast = fe.ast;
    let names = AstNames::for_keys(ast, fe.sm);
    let name = |d: DeclId| {
        let using = ast.decls.get(d).kind() == DeclKind::Using;
        let name = names.decl_key(d);
        // An unnamed enumeration prints its place.
        let name = name.split_once("(unnamed").map_or(&*name, |(scope, _)| scope);
        format!("{}{name}", if using { "using " } else { "" })
    };
    match DeclIdentityMove::with_stays(ast, fe.sm, RENAME, moved, stays, &[]) {
        Ok(_) => "accepted".to_owned(),
        Err(Error::DestinationCollision { incoming, existing, kind }) => {
            let kind = match kind {
                Clash => "clash",
                Redundant => "redundant",
                DifferentTargets => "different targets",
            };
            format!("{kind} {} / {}", name(incoming), name(existing))
        }
        Err(Error::DestinationInlineMismatch { incoming, existing }) => {
            format!("inline {} / {}", name(incoming), name(existing))
        }
        Err(Error::DestinationAmbiguous { incoming, scope, existing }) => {
            format!("ambiguous {} in {} with {}", name(incoming), name(scope), name(existing))
        }
        Err(Error::Unkeyable(d)) => format!("unkeyable {}", name(d)),
        Err(e) => panic!("{e:?}"),
    }
}

/// The answer to a move of `legacy` as a namespace, for each program. The
/// list of its members must get the same one where `list` says so.
pub(super) fn answers(name: &str, list: bool, cases: &[(&str, &str)]) {
    let dir = scratch(name);
    for compat in [22, 19] {
        for (text, wanted) in cases {
            parse(&dir.join("test.cpp"), text, compat, |fe| {
                assert_eq!(answer(fe, &[namespace(fe, "legacy")], &[]), *wanted, "{text}");
                if list {
                    assert_eq!(answer(fe, &listed(fe, "legacy"), &[]), *wanted, "list: {text}");
                }
            });
        }
    }
}

type Keys = BTreeMap<String, Option<Box<[u8]>>>;

/// The keys of the entities of a parse by name, under `plan` or as they
/// are.
fn keys(fe: &FrontEnd<'_, '_>, plan: Option<&DeclIdentityMove<'_>>) -> Keys {
    let ast = fe.ast;
    let names = AstNames::for_keys(ast, fe.sm);
    let mut keys = Keys::new();
    for d in ast.decls.ids().filter(|&d| ast.first(d) == d && ast.spec_info(d).is_none()) {
        let kind = ast.decls.get(d).kind();
        if ast.decls.get(d).name().is_empty()
            || ast.described_template(d).is_some()
            || !matches!(
                kind,
                DeclKind::Namespace
                    | DeclKind::Function
                    | DeclKind::FunctionTemplate
                    | DeclKind::Var
                    | DeclKind::CXXRecord
                    | DeclKind::ClassTemplate
                    | DeclKind::Enum
                    | DeclKind::Using
            )
        {
            continue;
        }
        let key = plan
            .map_or_else(|| decl_identity_key(ast, fe.sm, d, None), |p| p.declaration_key(d).ok());
        // A class and a function can share a name, and so can a
        // using-declaration and what it names.
        let mut name = format!("{kind:?} {}", names.decl_key(d));
        // Two using-declarations can share a name and refer to the same
        // function through different namespaces. Keep both routes.
        if let Some(q) = ast.using_qualifier(d)
            && let kiln_ast::types::Nns::Namespace { ns, .. } = ast.types.nns_view(q)
        {
            name.push_str(" via ");
            name.push_str(&names.decl_key(ns));
        }
        if let Some(other) = keys.insert(name.clone(), key.clone()) {
            assert_eq!(other, key, "{name}");
        }
    }
    keys
}

/// Moves the namespace `legacy` of `before` except for `stays`, and
/// requires every entity to have the key it has in `after`, and distinct
/// entities distinct keys. The names of the two differ in `legacy` alone.
pub(super) fn moves_to(name: &str, before: &str, stays: &[&str], after: &str) {
    let dir = scratch(name);
    let path = dir.join("test.cpp");
    for compat in [22, 19] {
        let moved = parse(&path, before, compat, |fe| {
            let is_function = |k: DeclKind| k == DeclKind::Function;
            let stay: Vec<_> = stays.iter().map(|n| named(fe, n, is_function)).collect();
            let ns = namespace(fe, "legacy");
            let plan =
                DeclIdentityMove::with_stays(fe.ast, fe.sm, RENAME, &[ns], &stay, &[]).unwrap();
            let mut moved = Keys::new();
            for (name, key) in keys(fe, Some(&plan)) {
                let stays = stays.iter().any(|s| name == format!("Function {s}"));
                let name = if stays { name } else { name.replace("legacy", "acme") };
                if let Some(other) = moved.insert(name.clone(), key.clone()) {
                    assert_eq!(other, key, "two keys for {name}");
                }
            }
            moved
        });
        let mut after = parse(&path, after, compat, |fe| keys(fe, None));
        if !stays.is_empty() {
            // The namespace itself moves, and what stays is still in one.
            after.remove("Namespace legacy");
        }
        assert_eq!(moved, after);
        let known: Vec<_> = moved.values().flatten().collect();
        let distinct: std::collections::BTreeSet<_> = known.iter().collect();
        assert_eq!(known.len(), distinct.len());
    }
}

const THERE: &str = "namespace acme { inline int there() { return 3; } }";
const G: &str = "namespace legacy { inline int g() { return 4; } }";
const MAIN: &str = "int main() { return acme::there() + legacy::g() - 7; }";

#[test]
fn a_namespace_merges_into_a_populated_one_with_equal_keys() {
    let moved = G.replace("legacy", "acme");
    let one = |a: &str, b: &str| {
        let body = |s: &str| s["namespace acme {".len()..s.len() - 1].to_owned();
        format!("namespace acme {{ {} {} }}", body(a), body(b))
    };
    let main = MAIN.replace("legacy", "acme");
    // The destination may come after the moving namespace.
    for before in [format!("{THERE}\n{G}\n{MAIN}"), format!("{G}\n{THERE}\n{MAIN}")] {
        for after in [
            one(THERE, &moved),
            one(&moved, THERE),
            format!("{THERE} {moved}"),
            format!("{moved} {THERE}"),
        ] {
            moves_to("move-merge-program", &before, &[], &format!("{after} {main}"));
        }
        let dir = scratch("move-merge-unchanged");
        parse(&dir.join("test.cpp"), &before, 22, |fe| {
            let ns = namespace(fe, "legacy");
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, RENAME, &[ns], &[]).unwrap();
            let there = named(fe, "acme::there()", |k| k == DeclKind::Function);
            assert_eq!(plan.declaration_key(there).unwrap(), plain(fe, there));
        });
    }
}

#[test]
fn only_a_competing_member_is_a_collision() {
    answers(
        "move-merge-members",
        true,
        &[
            (
                "namespace legacy { int g(); } namespace acme { int g(); }",
                "clash legacy::g() / acme::g()",
            ),
            (
                "namespace acme { int g(); } namespace legacy { int g(); }",
                "clash legacy::g() / acme::g()",
            ),
            (
                "namespace acme { int g(long); struct S; } namespace legacy { int g(int); }",
                "accepted",
            ),
            (
                "namespace legacy { struct S; } namespace acme { struct S; }",
                "clash legacy::S / acme::S",
            ),
            // The friend is a member that lookup does not find.
            (
                "namespace legacy { int f(); } namespace acme { struct H { friend int f(); }; }",
                "clash legacy::f() / acme::f()",
            ),
            // One entity, whatever its namespaces ([dcl.link]).
            (
                "namespace legacy { extern \"C\" int f(); } namespace acme { extern \"C\" int f(); }",
                "accepted",
            ),
            (
                "namespace legacy { struct S; } namespace acme { inline namespace v { struct S; } }",
                "ambiguous legacy::S in acme with acme::v::S",
            ),
            // The same thing said twice is one key too.
            (
                "namespace legacy { using T = int; } namespace acme { typedef int T; }",
                "redundant legacy::T / acme::T",
            ),
            (
                "namespace legacy { struct S; using T = S*; } namespace acme { using T = legacy::S*; }",
                "redundant legacy::T / acme::T",
            ),
            (
                "namespace legacy { using T = int; } namespace acme { using T = long; }",
                "clash legacy::T / acme::T",
            ),
            (
                "namespace o {} namespace legacy { namespace n = o; } namespace acme { namespace n = o; }",
                "redundant legacy::n / acme::n",
            ),
            (
                "namespace o {} namespace p {} namespace legacy { namespace n = o; } \
                 namespace acme { namespace n = p; }",
                "clash legacy::n / acme::n",
            ),
        ],
    );
}

/// [dcl.enum] Every enumerator of an unscoped enumeration also names a member of the namespace.
#[test]
fn an_unscoped_enumeration_introduces_its_enumerators() {
    answers(
        "move-merge-unnamed-enum",
        true,
        &[
            (
                "namespace legacy { enum { A }; } namespace acme { enum { A }; }",
                "clash legacy:: / acme::A",
            ),
            ("namespace legacy { enum { A }; } namespace acme { enum { B }; }", "accepted"),
            (
                "namespace legacy { enum E { A }; } namespace acme { int A; }",
                "clash legacy::E / acme::A",
            ),
        ],
    );
}

const UMBRELLA: &str = "
namespace acme {
struct Ref { int v; };
template <class T> int isa(const T &) { return 1; }
inline int h(int) { return 2; }
}
namespace legacy {
  using acme::Ref; using acme::isa; using acme::h;
  inline int h(long) { return 3; }
  inline int g(Ref r) { return r.v + isa(r) + h(0) + h(0L); }
}
int main() { return legacy::g(legacy::Ref{0}) - 6; }
";

/// [namespace.udecl] What a using-declaration names is already there.
#[test]
fn a_using_declaration_of_a_destination_member_moves_beside_it() {
    moves_to("move-merge-umbrella", UMBRELLA, &[], &UMBRELLA.replace("legacy", "acme"));
    answers(
        "move-merge-using",
        true,
        &[
            // The destination has it from an inline namespace, and from a
            // using-declaration that is not the same.
            (
                "namespace acme { inline namespace v { struct R; } } \
                 namespace legacy { using acme::R; }",
                "accepted",
            ),
            (
                "namespace o { struct R; } namespace acme { using o::R; } \
                 namespace legacy { using acme::R; }",
                "accepted",
            ),
            // A third namespace's class.
            (
                "namespace o { struct R; } namespace acme { struct R; } \
                 namespace legacy { using o::R; }",
                "clash using legacy::R / acme::R",
            ),
            // The using-declaration names an earlier overload only, so the
            // unit is valid.
            (
                "namespace acme { int h(char); } namespace legacy { using acme::h; int h(int); } \
                 namespace acme { int h(int); }",
                "clash legacy::h(int) / acme::h(int)",
            ),
            (
                "namespace o { struct R; } namespace acme { using o::R; } \
                 namespace legacy { using o::R; }",
                "accepted",
            ),
            (
                "namespace o { int f(); } namespace acme { using o::f; } \
                 namespace legacy { using o::f; }",
                "accepted",
            ),
        ],
    );
}

/// Overloads that a scope has by other means than its own declaration, and
/// a function beside a class ([basic.scope.hiding]).
#[test]
fn distinct_entities_of_one_name_keep_distinct_keys() {
    for (name, before) in [
        (
            "move-merge-used-overload",
            "namespace o { int f(char); } namespace acme { using o::f; } \
             namespace legacy { int f(int); }",
        ),
        (
            "move-merge-using-overload",
            "namespace o { int f(char); } namespace acme { int f(int); } \
             namespace legacy { using o::f; }",
        ),
        (
            "move-merge-inline-overload",
            "namespace acme { inline namespace v { int f(char); } } namespace legacy { int f(int); }",
        ),
        ("move-merge-class", "namespace acme { struct st; } namespace legacy { int st(); }"),
        ("move-merge-function", "namespace acme { int st(); } namespace legacy { struct st; }"),
    ] {
        moves_to(name, before, &[], &before.replace("legacy", "acme"));
    }
    answers(
        "move-merge-overloads",
        true,
        &[
            (
                "namespace o { int f(int); } namespace acme { using o::f; } \
                 namespace legacy { int f(int); }",
                "clash legacy::f(int) / using acme::f",
            ),
            (
                "namespace o { int f(int); } namespace acme { int f(int); } \
                 namespace legacy { using o::f; }",
                "clash using legacy::f / acme::f(int)",
            ),
            (
                "namespace acme { inline namespace v { int f(int); } } \
                 namespace legacy { int f(int); }",
                "ambiguous legacy::f(int) in acme with acme::v::f(int)",
            ),
            (
                "namespace acme { namespace { int f(char); } } namespace legacy { int f(int); }",
                "accepted",
            ),
            (
                "namespace o { int f(char); } namespace acme { using namespace o; } \
                 namespace legacy { int f(int); }",
                "accepted",
            ),
            // Either conflicting declaration explains the ambiguity.
            (
                "namespace o { int f; } namespace p { int f; } \
                 namespace acme { using namespace p; using namespace o; } \
                 namespace legacy { int f(int); }",
                "ambiguous legacy::f(int) in acme with p::f",
            ),
            (
                "namespace o { int f(int); } namespace acme { inline namespace v { using o::f; } } \
                 namespace legacy { int f(int); }",
                "ambiguous legacy::f(int) in acme with using acme::v::f",
            ),
            (
                "namespace acme { typedef struct {} st; } namespace legacy { int st(); }",
                "clash legacy::st() / acme::st",
            ),
        ],
    );
}

/// A declaration that a using shows at the destination is no obstacle to
/// its siblings when all of them move there.
#[test]
fn what_moves_along_is_not_in_the_way() {
    let two = "namespace legacy { int g(int); int g(char); struct Q; }";
    answers(
        "move-merge-siblings",
        true,
        &[
            (&format!("{two} namespace acme {{ using legacy::g; using legacy::Q; }}"), "accepted"),
            (&format!("{two} namespace acme {{ using namespace legacy; }}"), "accepted"),
            // It moves, but not to the same place.
            (
                "namespace legacy { struct Q; namespace d { struct Q; } } \
                 namespace acme { using legacy::d::Q; }",
                "clash legacy::Q / using acme::Q",
            ),
            (
                "namespace legacy { int g(int); namespace d { int g(int); } } \
                 namespace acme { using legacy::d::g; }",
                "clash legacy::g(int) / using acme::g",
            ),
        ],
    );
    answers(
        "move-merge-sibling-namespace",
        false,
        &[(
            "namespace legacy { namespace d { int g(); } } namespace acme { using namespace legacy; }",
            "accepted",
        )],
    );
    let dir = scratch("move-merge-sibling-stays");
    for (using, wanted) in
        [("using namespace legacy;", "accepted"), ("using legacy::g;", "accepted")]
    {
        parse(&dir.join("test.cpp"), &format!("{two} namespace acme {{ {using} }}"), 22, |fe| {
            let stay = named(fe, "legacy::g(int)", |k| k == DeclKind::Function);
            assert_eq!(answer(fe, &[namespace(fe, "legacy")], &[stay]), wanted);
        });
    }
}

#[test]
fn nested_namespaces_merge_or_land_as_a_whole() {
    let before = "
namespace legacy::detail { int a(); namespace deep { int b(); } }
namespace acme::detail { int c(); int a(int); }
namespace legacy::other { int d(); }
int main();
";
    moves_to("move-merge-nested", before, &[], &before.replace("legacy", "acme"));
    answers(
        "move-merge-nested-answers",
        true,
        &[
            (
                "namespace legacy::detail::deep { int a(); } namespace acme::detail::deep { int a(); }",
                "clash legacy::detail::deep::a() / acme::detail::deep::a()",
            ),
            (
                "namespace legacy { int detail(); } namespace acme::detail {}",
                "clash legacy::detail() / acme::detail",
            ),
        ],
    );
    answers(
        "move-merge-nested-occupied",
        false,
        &[(
            "namespace legacy::detail { int a(); } namespace acme { int detail(); }",
            "clash legacy::detail / acme::detail()",
        )],
    );
}

/// [namespace.def.general] A namespace is inline from its first
/// declaration or not at all.
#[test]
fn inline_namespaces_merge_only_with_inline_ones() {
    let inline = "
namespace acme { inline namespace v1 { int a(); } }
namespace legacy { inline namespace v1 { int b(); } }
";
    moves_to("move-merge-inline", inline, &[], &inline.replace("legacy", "acme"));
    answers(
        "move-merge-inline-answers",
        false,
        &[
            (
                "namespace acme { namespace v1 {} } namespace legacy { inline namespace v1 {} }",
                "inline legacy::v1 / acme::v1",
            ),
            (
                "namespace acme { inline namespace v1 {} } namespace legacy { namespace v1 {} }",
                "inline legacy::v1 / acme::v1",
            ),
            ("namespace acme {} inline namespace legacy {}", "inline legacy / acme"),
        ],
    );
}

/// Two unnamed namespaces would be one, and their members have no keys to
/// compare. One alone lands as before.
#[test]
fn an_unnamed_namespace_does_not_merge() {
    let unnamed = |ns: &str, f: &str| format!("namespace {ns} {{ namespace {{ int {f}(); }} }}");
    answers(
        "move-merge-unnamed",
        false,
        &[
            (
                &format!("{} {}", unnamed("legacy", "a"), unnamed("acme", "b")),
                "unkeyable legacy::(anonymous namespace)",
            ),
            (&format!("{} namespace acme {{ int b(); }}", unnamed("legacy", "a")), "accepted"),
            (&format!("namespace legacy {{ int a(); }} {}", unnamed("acme", "b")), "accepted"),
        ],
    );
}

/// Something else than a namespace has the path of the destination.
#[test]
fn an_alias_or_a_used_namespace_is_no_destination() {
    answers(
        "move-merge-alias",
        false,
        &[
            ("namespace legacy { int f(); } namespace acme = legacy;", "clash legacy / acme"),
            (
                "namespace legacy { int f(); } namespace o {} namespace acme = o;",
                "clash legacy / acme",
            ),
            (
                "namespace legacy { int f(); } namespace x { namespace acme {} } using namespace x;",
                "ambiguous legacy in  with x::acme",
            ),
            (
                "namespace legacy::d { int f(); } namespace acme { inline namespace v { namespace d {} } }",
                "ambiguous legacy::d in acme with acme::v::d",
            ),
        ],
    );
}

#[test]
fn a_stay_and_a_merge_give_each_set_its_key() {
    let before = "
namespace legacy { int f(char); int f(int); int f(unsigned char); }
namespace acme { int f(long); }
";
    let after = "
namespace legacy { int f(char); }
namespace acme { int f(long); int f(int); int f(unsigned char); }
";
    moves_to("move-merge-stay", before, &["legacy::f(char)"], after);
    let dir = scratch("move-merge-stay-clash");
    // What stays does not compete.
    let clash = before.replace("f(long)", "f(char)");
    parse(&dir.join("test.cpp"), &clash, 22, |fe| {
        let ns = [namespace(fe, "legacy")];
        let stay = named(fe, "legacy::f(char)", |k| k == DeclKind::Function);
        assert_eq!(answer(fe, &ns, &[stay]), "accepted");
        assert_eq!(answer(fe, &ns, &[]), "clash legacy::f(char) / acme::f(char)");
    });
}

/// [temp.over.link] A name that finds one function is keyed by it. A merge
/// that adds an overload leaves the name unresolved, keyed by its qualifier
/// alone: another key. A using-declaration's key is its route.
#[test]
fn a_signature_that_finds_the_merged_set_changes_its_key() {
    let before = "
namespace acme { int f(char); }
namespace legacy { int f(int); }
namespace p { using acme::f; }
template <class T> auto q(T t) -> decltype(acme::f(t));
";
    let after = before.replace("legacy", "acme");
    let dir = scratch("move-merge-reference");
    let path = dir.join("test.cpp");
    for compat in [22, 19] {
        let moved = parse(&path, before, compat, |fe| {
            let ns = namespace(fe, "legacy");
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, RENAME, &[ns], &[]).unwrap();
            keys(fe, Some(&plan))
        });
        let after = parse(&path, &after, compat, |fe| keys(fe, None));
        assert_eq!(moved["Using p::f via acme"], after["Using p::f via acme"]);
        let q = "FunctionTemplate q";
        assert!(moved[q].is_some() && after[q].is_some());
        assert_ne!(moved[q], after[q]);
    }
}

/// The same with two overloads there: the name is unresolved before and
/// after, so the key would not tell the merged set. It has none.
#[test]
fn an_unresolved_name_that_finds_the_merged_set_has_no_key() {
    let before = "
namespace acme { int f(char); int f(long); }
namespace legacy { int f(int); }
template <class T> auto q(T t) -> decltype(acme::f(t));
";
    let dir = scratch("move-merge-unresolved");
    let path = dir.join("test.cpp");
    for compat in [22, 19] {
        let old = parse(&path, before, compat, |fe| {
            let acme = namespace(fe, "acme");
            let q = named(fe, "q", |k| k == DeclKind::FunctionTemplate);
            let ns = [namespace(fe, "legacy")];
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, RENAME, &ns, &[]).unwrap();
            let name = DeclName::ident(fe.ast.symbols().get("f").unwrap());
            assert_eq!(plan.declaration_key(q), Err(Error::UndecidedQualifier { ns: acme, name }));
            keys(fe, None)
        });
        let after = before.replace("legacy", "acme");
        let after = parse(&path, &after, compat, |fe| keys(fe, None));
        assert_eq!(old["FunctionTemplate q"], after["FunctionTemplate q"]);
    }
}

/// A using-declaration whose set the plan splits has no key. It repeats no
/// other of its scope, and the plan stands.
#[test]
fn a_split_using_declaration_repeats_no_other() {
    let text = "
namespace o { int k(char); }
namespace legacy { int k(int); int k(long); }
namespace p { using legacy::k; using o::k; }
";
    let dir = scratch("move-merge-split-using");
    let path = dir.join("test.cpp");
    for compat in [22, 19] {
        parse(&path, text, compat, |fe| {
            let legacy = namespace(fe, "legacy");
            let stay = named(fe, "legacy::k(long)", |k| k == DeclKind::Function);
            assert_eq!(answer(fe, &[legacy], &[stay]), "accepted");
            let plan = DeclIdentityMove::with_stays(fe.ast, fe.sm, RENAME, &[legacy], &[stay], &[])
                .unwrap();
            let mut usings =
                fe.ast.decls.ids().filter(|&d| fe.ast.decls.get(d).kind() == DeclKind::Using);
            let name = DeclName::ident(fe.ast.symbols().get("k").unwrap());
            assert_eq!(
                plan.declaration_key(usings.next().unwrap()),
                Err(Error::UndecidedQualifier { ns: legacy, name })
            );
            let other = usings.next().unwrap();
            assert_eq!(plan.declaration_key(other), Ok(plain(fe, other)));
        });
    }
}

/// [class.friend], [temp.deduct.guide] What follows a class or a template
/// arrives with it, and meets what is there.
#[test]
fn friends_and_guides_arrive_with_their_owners() {
    let before = "
namespace acme { struct T { friend int del(T) = delete; }; }
namespace legacy {
struct S { int x; friend bool operator==(const S &, const S &) = default;
           friend int del(S) = delete; };
template <class T> struct W { W(T); };
W(int) -> W<long>;
}
";
    moves_to("move-merge-followers", before, &[], &before.replace("legacy", "acme"));
    answers(
        "move-merge-follower-clash",
        true,
        &[(
            "namespace acme { int del(int); } \
             namespace legacy { struct S { friend int del(int) = delete; }; }",
            "clash legacy::del(int) / acme::del(int)",
        )],
    );
}

/// [temp.param], [basic.scope.param] A parameter has its name in its own
/// scope, so an entity of that name at the destination is no collision.
#[test]
fn parameters_do_not_collide_with_members() {
    let before = "
namespace acme { struct T {}; inline constexpr int N = 1; template <class> struct C {}; int v; }
namespace legacy {
template <class T, int N, template <class> class C> struct A { C<T> c[N]; };
template <class T> int f(T v) { return sizeof v; }
template <class T> concept Small = sizeof(T) < 8;
template <class T> using Ptr = T *;
extern int (*hook)(int v);
typedef int Fn(int v);
int g(int v);
}
";
    moves_to("move-merge-parameters", before, &[], &before.replace("legacy", "acme"));
}

#[test]
fn unscoped_enumerators_move_with_their_namespace() {
    answers(
        "move-enumerator-home",
        true,
        &[
            ("namespace legacy { enum { A }; } namespace acme { using legacy::A; }", "accepted"),
            (
                "namespace legacy { enum { A }; } namespace acme { using namespace legacy; }",
                "accepted",
            ),
            (
                "namespace legacy { enum E { A }; struct A {}; } namespace acme { using legacy::A; }",
                "accepted",
            ),
            (
                "namespace legacy { enum E { A }; struct A {}; } namespace acme { using namespace legacy; }",
                "accepted",
            ),
            ("namespace acme { struct A {}; } namespace legacy { enum { A }; }", "accepted"),
            ("namespace acme { enum E { A }; } namespace legacy { struct A {}; }", "accepted"),
        ],
    );
}

#[test]
fn direct_tags_and_values_can_share_a_name() {
    answers(
        "move-tag-hiding",
        true,
        &[
            (
                "namespace o { struct S {}; } namespace acme { using o::S; } namespace legacy { void S(int){} }",
                "accepted",
            ),
            (
                "namespace o { struct S {}; } namespace acme { void S(int){} } namespace legacy { using o::S; }",
                "accepted",
            ),
            (
                "namespace acme { struct S {}; } namespace legacy { template<class T> void S(T){} }",
                "accepted",
            ),
            ("namespace acme { struct S {}; } namespace legacy { inline int S = 1; }", "accepted"),
            ("namespace acme { enum E { x }; } namespace legacy { void E(int){} }", "accepted"),
            ("namespace acme { inline int S = 1; } namespace legacy { struct S {}; }", "accepted"),
            (
                "namespace o { int E; } namespace acme { using o::E; } namespace legacy { enum E { x }; }",
                "accepted",
            ),
            (
                "namespace o { int E; } namespace acme { enum E { x }; } namespace legacy { using o::E; }",
                "accepted",
            ),
            (
                "namespace o { int x; } namespace acme { using namespace o; } namespace legacy { int x; }",
                "ambiguous legacy::x in acme with o::x",
            ),
            (
                "namespace acme { using S = int; } namespace legacy { void S(int){} }",
                "clash legacy::S(int) / acme::S",
            ),
        ],
    );
}

#[test]
fn an_inline_typedef_does_not_repeat_a_direct_alias() {
    answers(
        "move-indirect-repeat",
        true,
        &[(
            "namespace acme { inline namespace v { typedef int T; } } namespace legacy { using T = int; }",
            "ambiguous legacy::T in acme with acme::v::T",
        )],
    );
}

#[test]
fn a_using_declaration_tests_its_class_and_its_overload_separately() {
    let both = "namespace o { struct X {}; void X(int){} } namespace legacy { using o::X; }";
    answers(
        "move-mixed-using",
        true,
        &[
            (&format!("{both} namespace acme {{ void X(char){{}} }}"), "accepted"),
            (
                &format!("{both} namespace acme {{ void X(int){{}} }}"),
                "clash using legacy::X / acme::X(int)",
            ),
            (
                &format!("{both} namespace acme {{ struct X {{}}; }}"),
                "clash using legacy::X / acme::X",
            ),
            (
                "namespace o { struct X {}; void X(int){} } namespace acme { using o::X; } namespace legacy { void X(char){} }",
                "accepted",
            ),
        ],
    );
}

#[test]
fn a_class_in_an_inline_namespace_is_not_a_direct_tag() {
    answers(
        "move-inline-tag",
        true,
        &[(
            "namespace acme { inline namespace v { struct S {}; } } namespace legacy { void S(int){} }",
            "ambiguous legacy::S(int) in acme with acme::v::S",
        )],
    );
}

#[test]
fn a_class_template_competes_with_a_function() {
    answers(
        "move-template-tag",
        true,
        &[(
            "namespace acme { template<class T> struct S {}; } namespace legacy { void S(int){} }",
            "clash legacy::S(int) / acme::S",
        )],
    );
}

#[test]
fn an_unnamed_namespace_allows_distinct_overloads_only() {
    answers(
        "move-unnamed-name",
        true,
        &[
            (
                "namespace acme { inline namespace { void f(char){} } } namespace legacy { void f(int){} }",
                "accepted",
            ),
            (
                "namespace acme { namespace { void f(int){} } } namespace legacy { void f(int){} }",
                "ambiguous legacy::f(int) in acme with acme::(anonymous namespace)::f(int)",
            ),
            (
                "namespace acme { namespace { int a = 2; } } namespace legacy { inline int a = 1; }",
                "ambiguous legacy::a in acme with acme::(anonymous namespace)::a",
            ),
            (
                "namespace acme { namespace { struct a {}; } } namespace legacy { struct a {}; }",
                "ambiguous legacy::a in acme with acme::(anonymous namespace)::a",
            ),
            (
                "namespace acme { namespace { enum E { a }; } } namespace legacy { int a; }",
                "ambiguous legacy::a in acme with acme::(anonymous namespace)::a",
            ),
        ],
    );
}

#[test]
fn overloads_can_come_from_two_nested_inline_namespaces() {
    answers(
        "move-inline-depth",
        true,
        &[(
            "namespace acme { inline namespace v { inline namespace w { void f(char){} } } } namespace legacy { void f(int){} }",
            "accepted",
        )],
    );
}

#[test]
fn a_namespace_reached_through_another_path_does_not_land_here() {
    answers(
        "move-path-tail",
        false,
        &[(
            "namespace legacy { namespace d { void f(){} } namespace sub { namespace d { void g(){} } } } namespace acme { using namespace legacy::sub; }",
            "ambiguous legacy::d in acme with legacy::sub::d",
        )],
    );
}

#[test]
fn a_function_specialization_is_not_a_separate_arrival() {
    answers(
        "move-explicit-specialization",
        true,
        &[(
            "namespace legacy { template<class T> void f(T){} template<> void f<int>(int){} } namespace acme { void f(int){} }",
            "accepted",
        )],
    );
}

#[test]
fn unnamed_declarations_do_not_compete_for_an_empty_name() {
    answers(
        "move-empty-name",
        false,
        &[(
            "namespace legacy { struct { int x; } v; static_assert(true); } \
             namespace acme { namespace { int z; } }",
            "accepted",
        )],
    );
}

#[test]
fn a_new_overload_can_change_a_parameter_or_a_partial_specialization() {
    let dir = scratch("move-merge-decltype");
    let path = dir.join("test.cpp");
    for compat in [22, 19] {
        for (before, after, partial) in [
            (
                "namespace acme { long f(long); void h(decltype(acme::f(1))*); } namespace legacy { int f(int); }",
                "namespace acme { int f(int); } namespace acme { long f(long); void h(decltype(acme::f(1))*); }",
                false,
            ),
            (
                "namespace legacy { int f(int); } namespace acme { long f(long); template<class A, class B> struct P {}; template<class T> struct P<T, decltype(acme::f(T()))> {}; }",
                "namespace acme { int f(int); } namespace acme { long f(long); template<class A, class B> struct P {}; template<class T> struct P<T, decltype(acme::f(T()))> {}; }",
                true,
            ),
        ] {
            let key = |text, project| {
                parse(&path, text, compat, |fe| {
                    let ast = fe.ast;
                    let d = if partial {
                        ast.decls.ids().find(|&d| ast.partial_spec_info(d).is_some()).unwrap()
                    } else {
                        super::lookup(ast, namespace(fe, "acme"), "h")
                    };
                    if project {
                        let ns = namespace(fe, "legacy");
                        DeclIdentityMove::new(ast, fe.sm, RENAME, &[ns], &[])
                            .unwrap()
                            .declaration_key(d)
                            .unwrap()
                    } else {
                        plain(fe, d)
                    }
                })
            };
            let projected = key(before, true);
            let edited = key(after, false);
            assert_ne!(projected, edited);
            if !partial {
                assert_eq!(projected, key("namespace acme { void h(long*); }", false));
                assert_eq!(edited, key("namespace acme { void h(int*); }", false));
            }
        }
    }
}

#[test]
fn introducing_an_entire_visible_overload_set_does_not_compare_it_with_itself() {
    answers(
        "move-existing-using-set",
        true,
        &[
            (
                "namespace o { void f(int); void f(char); } \
                 namespace acme { using namespace o; } namespace legacy { using acme::f; }",
                "accepted",
            ),
            (
                "namespace o { struct X {}; void X(int); } \
                 namespace acme { using namespace o; } namespace legacy { using acme::X; }",
                "accepted",
            ),
        ],
    );
}

#[test]
fn a_shared_direct_target_does_not_clear_other_targets() {
    answers(
        "a_shared_direct_target_does_not_clear_other_targets",
        true,
        &[
            (
                "namespace acme{void f(int){}} namespace b{void f(int){}} namespace o{using acme::f;using b::f;} namespace legacy{using o::f;}",
                "clash using legacy::f / acme::f(int)",
            ),
            (
                "namespace acme{void f(int){}} namespace o{inline namespace v{using acme::f;}void f(int){}} namespace legacy{using o::f;}",
                "clash using legacy::f / acme::f(int)",
            ),
        ],
    );
}

#[test]
fn an_enum_introduces_its_name_and_each_unscoped_value() {
    answers(
        "an_enum_introduces_its_name_and_each_unscoped_value",
        true,
        &[
            (
                "namespace acme{struct E {};}namespace legacy{enum E{A};}",
                "clash legacy::E / acme::E",
            ),
            ("namespace acme{int B;} namespace legacy{enum {A,B};}", "clash legacy:: / acme::B"),
            (
                "namespace acme{void f();} namespace legacy{enum E{f};}",
                "clash legacy::E / acme::f()",
            ),
            (
                "namespace acme{int A;} namespace legacy{enum E:int;enum E:int{A};}",
                "clash legacy::E / acme::A",
            ),
            ("namespace acme{int A;} namespace legacy{enum class E{A};}", "accepted"),
        ],
    );
}

#[test]
fn using_enum_introduces_only_the_enumerators() {
    answers(
        "using_enum_introduces_only_the_enumerators",
        true,
        &[
            (
                "namespace o{enum class E1{A};enum class E2{A};}namespace acme{using enum o::E2;}namespace legacy{using enum o::E1;}",
                "clash legacy::E1 / acme::E2",
            ),
            (
                "namespace o{enum class E{A};} namespace acme{int E;} namespace legacy{using enum o::E;}",
                "accepted",
            ),
            (
                "namespace o{enum class E{A};} namespace acme{using enum o::E;} namespace legacy{using enum o::E;}",
                "accepted",
            ),
            (
                "namespace legacy{enum class E{A};inline int A=1;}namespace acme{using enum legacy::E;}",
                "clash legacy::A / acme::E",
            ),
            (
                "namespace o{enum class E{A};} namespace acme{int A;} namespace legacy{using enum o::E;}",
                "clash legacy::E / acme::A",
            ),
        ],
    );
}

#[test]
fn a_repeat_is_checked_before_a_moving_sibling() {
    answers(
        "a_repeat_is_checked_before_a_moving_sibling",
        true,
        &[
            (
                "namespace legacy{void h(int);}namespace p{using legacy::h;}namespace acme{using p::h;}namespace o{void h(long);}namespace p{using o::h;}namespace legacy{using p::h;}",
                "different targets using legacy::h / using acme::h",
            ),
            (
                "namespace legacy{void h(int);}namespace acme{using legacy::h;}namespace legacy{void h(long);using legacy::h;}",
                "different targets using legacy::h / using acme::h",
            ),
            (
                "namespace o{void h(int);}namespace legacy{using o::h;}namespace o{void h(long);}namespace acme{using o::h;}",
                "different targets using legacy::h / using acme::h",
            ),
        ],
    );
}

#[test]
fn a_repeat_can_match_any_declaration() {
    answers(
        "a_repeat_can_match_any_declaration",
        true,
        &[
            (
                "namespace o{void h(int);}namespace acme{using o::h;}namespace o{void h(long);}namespace acme{using o::h;}namespace legacy{using o::h;}",
                "accepted",
            ),
            (
                "namespace o{void h(int);}namespace acme{using o::h;}namespace legacy{using o::h;}namespace o{void h(long);}namespace acme{using o::h;}",
                "accepted",
            ),
            (
                "namespace o{void h(int);}namespace p{using o::h;}namespace acme{using p::h;}namespace legacy{using o::h;}",
                "accepted",
            ),
            (
                "namespace o{int h(long){return 1;}}namespace acme{using o::h;int h(int){return 2;}}namespace legacy{using o::h;int f(){return h(1);}}",
                "accepted",
            ),
        ],
    );
}

#[test]
fn a_changed_qualifier_can_create_a_repeat_in_another_scope() {
    answers(
        "a_changed_qualifier_can_create_a_repeat_in_another_scope",
        false,
        &[(
            "namespace acme{void f(char);}namespace legacy{void f(int);}namespace p{using acme::f;using legacy::f;}",
            "different targets using p::f / using p::f",
        )],
    );
}

#[test]
fn indirect_overloads_require_distinct_signatures() {
    answers(
        "indirect_overloads_require_distinct_signatures",
        true,
        &[
            (
                "namespace o{void f(int);}namespace acme{using namespace o;}namespace legacy{void f(int);}",
                "ambiguous legacy::f(int) in acme with o::f(int)",
            ),
            (
                "namespace o{template<class T>void f(T);}namespace acme{using namespace o;}namespace legacy{void f(int);}",
                "accepted",
            ),
            (
                "namespace acme{inline namespace v{void f(char);}}namespace legacy{void f(int);}",
                "accepted",
            ),
        ],
    );
}

#[test]
fn a_listed_parameter_is_not_a_namespace_member() {
    let dir = scratch("listed-param");
    parse(
        &dir.join("unit.cpp"),
        "namespace legacy{template<class T> void f(T);} namespace acme{}",
        22,
        |fe| {
            let t = named(fe, "legacy::T", |k| k == DeclKind::TemplateTypeParm);
            assert_eq!(answer(fe, &[t], &[]), "unkeyable legacy::T");
        },
    );
}

#[test]
fn moving_side_and_indirect_overload_keys() {
    for (tag, before) in [
        ("merge-inline_move", "namespace acme{int x;}namespace legacy{inline namespace v{int x;}}"),
        (
            "merge-dir_move",
            "namespace o{int x;}namespace acme{int x;}namespace legacy{using namespace o;}",
        ),
        (
            "merge-s5",
            "namespace o{void h(int);}namespace acme{using o::h;}namespace o{void h(long);}namespace acme{using o::h;}namespace legacy{using o::h;}",
        ),
        (
            "merge-s6",
            "namespace o{void h(int);}namespace acme{using o::h;}namespace legacy{using o::h;}namespace o{void h(long);}namespace acme{using o::h;}",
        ),
        (
            "merge-s7",
            "namespace o{void h(int);}namespace p{using o::h;}namespace acme{using p::h;}namespace legacy{using o::h;}",
        ),
        (
            "merge-s9",
            "namespace o{int h(long){return 1;}}namespace acme{using o::h;int h(int){return 2;}}namespace legacy{using o::h;int f(){return h(1);}}",
        ),
        (
            "merge-using_enum",
            "namespace o{enum class E{A};} namespace acme{int E;} namespace legacy{using enum o::E;}",
        ),
        (
            "merge-directive",
            "namespace o{void f(char);} namespace acme{using namespace o;} namespace legacy{void f(int){}}",
        ),
        (
            "merge-unnamed",
            "namespace acme{namespace{void f(char);}} namespace legacy{void f(int){}}",
        ),
        (
            "merge-inline",
            "namespace acme{inline namespace v{void f(char);}} namespace legacy{void f(int){}}",
        ),
    ] {
        moves_to(tag, before, &[], &before.replace("legacy", "acme"));
    }
}

/// Removing any one form from the table of introductions must be visible.
#[test]
fn each_named_arrival_occupies_its_name() {
    let dir = scratch("named-arrivals");
    for decl in [
        "void n();",
        "template<class T> void n(T);",
        "int n;",
        "template<class T> int n;",
        "struct n {};",
        "template<class T> struct n {};",
        "typedef char n;",
        "using n = char;",
        "template<class T> using n = T;",
        "template<class T> concept n = true;",
        "namespace n = o;",
        "enum n { value };",
        "using o::n;",
        "using enum o::E;",
        "struct S { int i; }; S s; auto [n] = s;",
        "static union {int n;};",
    ] {
        // A class clashes with another tag. A typedef clashes with a value.
        let there = if decl.starts_with("struct n") || decl.starts_with("enum n") {
            "struct n {};"
        } else {
            "typedef int n;"
        };
        let src = format!(
            "namespace o {{ int n; enum class E {{n}}; }} namespace acme {{ {there} }} namespace legacy {{ {decl} }}"
        );
        for compat in [22, 19] {
            parse(&dir.join("unit.cpp"), &src, compat, |fe| {
                for moved in [vec![namespace(fe, "legacy")], listed(fe, "legacy")] {
                    let result = answer(fe, &moved, &[]);
                    assert!(result.starts_with("clash "), "{src}: {result}");
                }
            });
        }
    }
}

#[test]
fn clash_outranks_an_earlier_ambiguity() {
    answers(
        "strongest-conflict",
        true,
        &[(
            "namespace acme {inline namespace v{int a;} int b;} namespace legacy {enum E{a,b};}",
            "clash legacy::E / acme::b",
        )],
    );
}

#[test]
fn an_unmatched_repeat_reports_the_last_declaration() {
    let dir = scratch("last-repeat");
    let src = "namespace o {void h(int);} namespace acme {using o::h;}
               namespace o {void h(char);} namespace acme {using o::h;}
               namespace o {void h(long);} namespace legacy {using o::h;}";
    for compat in [22, 19] {
        parse(&dir.join("unit.cpp"), src, compat, |fe| {
            let mut all =
                fe.ast.decls.ids().filter(|&d| fe.ast.decls.get(d).kind() == DeclKind::Using);
            let _first = all.next().unwrap();
            let existing = all.next().unwrap();
            let incoming = all.next().unwrap();
            for moved in [vec![namespace(fe, "legacy")], vec![incoming]] {
                assert_eq!(
                    DeclIdentityMove::new(fe.ast, fe.sm, RENAME, &moved, &[]).err(),
                    Some(Error::DestinationCollision {
                        incoming,
                        existing,
                        kind: DifferentTargets
                    })
                );
            }
        });
    }
}

/// Different qualifiers keep these introductions distinct even though
/// they share a target. The other overload has a different signature.
#[test]
fn a_repeat_requires_the_same_key() {
    let src = "namespace o {void h(int);} namespace p {using o::h; void h(char);}
               namespace acme {using p::h;} namespace legacy {using o::h;}";
    answers("distinct-qualifiers", true, &[(src, "accepted")]);
    moves_to("distinct-qualifier-keys", src, &[], &src.replace("legacy", "acme"));
}

/// Both names already belonged to one scope before the move. Treating
/// them as indirect competitors would report a spurious ambiguity.
#[test]
fn a_directive_showing_two_moving_siblings_is_harmless() {
    let src = "namespace legacy {struct X {}; int X;} namespace acme {using namespace legacy;}";
    answers("siblings-through-directive", true, &[(src, "accepted")]);
}
