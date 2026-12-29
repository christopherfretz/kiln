//! WP-6920: a moving using-declaration can repeat one of its destination
//! ([namespace.udecl]: where multiple declarations are allowed).

use super::merge::{answer, answers, moves_to, named, namespace};
use super::{
    DeclIdentityMove, DefinitionCandidates, RENAME, WrittenRefId, definition_candidates,
    definition_candidates_after_move, parse, plain, scratch,
};
use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_driver::front_end::FrontEnd;

const FUNCTION: &str = "
namespace o { int h(int); }
namespace legacy { using o::h; int f() { return h(1); } }
namespace acme { using o::h; int g() { return h(2); } }
";

/// The seven operators of a bit mask, as a library macro brings them in.
const OPERATORS: &str = "
namespace o {
enum class E : int;
template <class T> T operator~(T a) { return a; }
template <class T> T operator|(T a, T) { return a; }
template <class T> T operator&(T a, T) { return a; }
template <class T> T operator^(T a, T) { return a; }
template <class T> T &operator|=(T &a, T) { return a; }
template <class T> T &operator&=(T &a, T) { return a; }
template <class T> T &operator^=(T &a, T) { return a; }
}
#define ENABLE using ::o::operator~; using ::o::operator|; using ::o::operator&; \\
  using ::o::operator^; using ::o::operator|=; using ::o::operator&=; using ::o::operator^=;
namespace legacy { ENABLE enum class A : int; A f(A a, A b) { return a ^= ~(a | b) & b; } }
namespace acme { ENABLE enum class B : int; B g(B a, B b) { return a |= ~(a ^ b) & b; } }
";

fn using(fe: &FrontEnd<'_, '_>, name: &str) -> DeclId {
    named(fe, name, |k| k == DeclKind::Using)
}

/// Every entity gets the key it has in the edited unit, where the
/// using-declaration stands twice, whichever namespace comes first.
#[test]
fn a_repeated_using_declaration_is_no_collision() {
    let swapped = "
namespace o { int h(int); }
namespace acme { using o::h; int g() { return h(2); } }
namespace legacy { using o::h; int f() { return h(1); } }
";
    for (name, before) in [
        ("move-repeated-function", FUNCTION),
        ("move-repeated-swapped", swapped),
        ("move-repeated-operators", OPERATORS),
        (
            "move-repeated-operator",
            "namespace o { struct S; int operator~(S &); } \
             namespace legacy { using o::operator~; } namespace acme { using o::operator~; }",
        ),
        (
            "move-repeated-template",
            "namespace o { template <class T> int h(T); } \
             namespace legacy { using o::h; } namespace acme { using o::h; }",
        ),
        (
            "move-repeated-class",
            "namespace o { struct R { int v; }; } \
             namespace legacy { using o::R; int f(R); } namespace acme { using o::R; int g(R); }",
        ),
        // A class and a function of one name are two targets.
        (
            "move-repeated-class-and-function",
            "namespace o { struct st; int st(int); } \
             namespace legacy { using o::st; } namespace acme { using o::st; }",
        ),
        (
            "move-repeated-overloads",
            "namespace o { int h(int); int h(long); } \
             namespace legacy { using o::h; } namespace acme { using o::h; int h(char); }",
        ),
        (
            "move-repeated-three",
            "namespace o { int h(int); } namespace legacy { using o::h; } \
             namespace acme { using o::h; using o::h; }",
        ),
        (
            "move-repeated-from-both",
            "namespace o { int h(int); } namespace legacy { using o::h; using o::h; } \
             namespace acme { using o::h; }",
        ),
        (
            "move-repeated-nested",
            "namespace o { int h(int); } namespace legacy::d { using o::h; } \
             namespace acme::d { using o::h; }",
        ),
    ] {
        moves_to(name, before, &[], &before.replace("legacy", "acme"));
        answers(&format!("{name}-list"), true, &[(before, "accepted")]);
    }
}

/// The names agree and what they stand for does not: one of the two was
/// written before an overload.
#[test]
fn different_targets_are_a_collision() {
    let refused = "different targets using legacy::h / using acme::h";
    answers(
        "move-repeated-different",
        true,
        &[
            (
                "namespace o { int h(int); } namespace legacy { using o::h; } \
                 namespace o { int h(long); } namespace acme { using o::h; }",
                refused,
            ),
            (
                "namespace o { int h(int); } namespace acme { using o::h; } \
                 namespace o { int h(long); } namespace legacy { using o::h; }",
                refused,
            ),
            // The destination names the same set as well, but its later
            // using-declaration is the one that a lookup finds.
            (
                "namespace o { int h(int); } namespace legacy { using o::h; } \
                 namespace acme { using o::h; } \
                 namespace o { int h(long); } namespace acme { using o::h; }",
                refused,
            ),
            // One set, by two routes: not a repetition, and no new entity.
            (
                "namespace o { int h(int); } namespace p { using o::h; } \
                 namespace legacy { using o::h; } namespace acme { using p::h; }",
                "accepted",
            ),
            // One name for two things.
            (
                "namespace o { int h(int); } namespace p { int h(int); } \
                 namespace legacy { using o::h; } namespace acme { using p::h; }",
                "clash using legacy::h / using acme::h",
            ),
            (
                "namespace o { struct h; } namespace p { struct h; } \
                 namespace legacy { using o::h; } namespace acme { using p::h; }",
                "clash using legacy::h / using acme::h",
            ),
            (
                "namespace o { int h(int); } namespace legacy { int h(int); } \
                 namespace acme { using o::h; }",
                "clash legacy::h(int) / using acme::h",
            ),
            (
                "namespace o { int h(int); } namespace legacy { using o::h; } \
                 namespace acme { int h(int); }",
                "clash using legacy::h / acme::h(int)",
            ),
        ],
    );
}

/// A using-declaration in a class or a block is no member of the namespace.
#[test]
fn a_using_declaration_in_a_class_or_block_is_not_compared() {
    let before = "
namespace o { int h(int); struct B { int m(int); }; }
namespace legacy { struct D : o::B { using o::B::m; }; int f() { using o::h; return h(1); } }
namespace acme { using o::h; struct C : o::B { using o::B::m; }; }
";
    moves_to("move-repeated-inner", before, &[], &before.replace("legacy", "acme"));
}

/// The using-declaration alone can move to the one it repeats, and it can
/// stay where the rest of its namespace moves.
#[test]
fn a_repeated_using_declaration_moves_or_stays_alone() {
    let dir = scratch("move-repeated-alone");
    let path = dir.join("test.cpp");
    for compat in [22, 19] {
        parse(&path, FUNCTION, compat, |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let (moving, there) = (using(fe, "legacy::h"), using(fe, "acme::h"));
            let f = named(fe, "legacy::f()", |k| k == DeclKind::Function);
            assert_eq!(answer(fe, &[moving], &[]), "accepted");
            let alone = DeclIdentityMove::new(ast, sm, RENAME, &[moving], &[]).unwrap();
            assert_eq!(alone.declaration_key(moving).unwrap(), plain(fe, there));
            assert_eq!(alone.declaration_key(there).unwrap(), plain(fe, there));
            assert_eq!(alone.declaration_key(f).unwrap(), plain(fe, f));

            let ns = [namespace(fe, "legacy")];
            let stays = DeclIdentityMove::with_stays(ast, sm, RENAME, &ns, &[moving], &[]).unwrap();
            assert_eq!(stays.declaration_key(moving).unwrap(), plain(fe, moving));
            assert_eq!(stays.declaration_key(there).unwrap(), plain(fe, there));
            let whole = DeclIdentityMove::new(ast, sm, RENAME, &ns, &[]).unwrap();
            assert_eq!(stays.declaration_key(f), whole.declaration_key(f));
            assert_ne!(stays.declaration_key(f).unwrap(), plain(fe, f));
            // Both name the one function.
            for d in [moving, there] {
                assert_eq!(stays.entity_key(d), alone.entity_key(d));
            }
        });
    }
}

/// The two keys of each candidate, for each reference with a closed set.
type Sets = Vec<Vec<(Box<[u8]>, Box<[u8]>)>>;

/// What a name found through the moved using-declaration, with both keys,
/// is what the edited name finds through the repeated one.
#[test]
fn candidates_agree_with_the_edited_unit() {
    let before = "
namespace o { template <class T> int h(T); }
namespace legacy { using o::h; template <class T> auto q(T t) -> decltype(legacy::h(t)); }
namespace acme { using o::h; template <class T> auto r(T t) -> decltype(acme::h(t)); }
";
    let dir = scratch("move-repeated-candidates");
    let path = dir.join("test.cpp");
    let sets = |fe: &FrontEnd<'_, '_>, of: &dyn Fn(WrittenRefId) -> DefinitionCandidates| -> Sets {
        let rows = fe.ast.written_refs.iter().filter_map(|(id, _)| match of(id) {
            DefinitionCandidates::Closed(set) => {
                Some(set.into_iter().map(|c| (c.decl_key, c.found_key)).collect())
            }
            DefinitionCandidates::Resolved(_)
            | DefinitionCandidates::Open(_)
            | DefinitionCandidates::None => None,
        });
        rows.collect()
    };
    for compat in [22, 19] {
        let moved = parse(&path, before, compat, |fe| {
            let ns = [namespace(fe, "legacy")];
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, RENAME, &ns, &[]).unwrap();
            sets(fe, &|id| definition_candidates_after_move(&plan, id).unwrap())
        });
        let after = parse(&path, &before.replace("legacy", "acme"), compat, |fe| {
            sets(fe, &|id| definition_candidates(fe.ast, fe.sm, id, None).unwrap())
        });
        assert_eq!(moved.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1]);
        assert_eq!(moved, after);
    }
}
