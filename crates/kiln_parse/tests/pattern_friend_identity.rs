//! The entity a friend declaration of a templated class's pattern declares
//! (spec/ast.md §4.4 "Friend declarations"; WP-5134). A tooling client keys
//! an entity by its first declaration (`Ast::first`): every written
//! declaration of one entity, the friend in a class template's pattern
//! included, has one key.

use std::collections::BTreeSet;
use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, FriendTarget};
use kiln_ast::dump::AstNames;
use kiln_ast::friend_form::{FriendBindingStatus, FriendEntity};
use kiln_ast::types::TypeNames;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

struct Unit {
    ast: Ast,
    sm: SourceManager,
}

/// `src` (which must compile without errors) at `-fclang-compat=compat`.
fn unit(src: &str, compat: u32) -> Unit {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let opts = ParseOptions { clang_compat: compat, ..ParseOptions::default() };
    let ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    let errors: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    assert!(errors.is_empty(), "compat {compat}: unexpected errors: {errors:?}");
    drop(engine);
    Unit { ast, sm }
}

fn name_of(ast: &Ast, d: DeclId) -> String {
    let mut s = String::new();
    AstNames::new(ast).write_decl_name(d, false, &mut s);
    s
}

fn pos(u: &Unit, d: DeclId) -> String {
    let lc = u.sm.line_col(u.ast.decls.get(d).loc()).expect("a written location");
    format!("{}:{}", lc.line, lc.col)
}

/// Whether `d` is a declaration the source wrote: not an instantiation, nor
/// a member of a class template specialization.
fn written(ast: &Ast, d: DeclId) -> bool {
    ast.instantiated_from(d).is_none()
        && ast.decls.lexical_ctx(d).is_none_or(|l| {
            ast.decls.get(l).kind() != DeclKind::ClassTemplateSpecialization
                && ast.instantiated_from(l).is_none()
        })
}

/// The written declarations named `name` that declare a class, a class
/// template, a function template or a function: `(position, key)`, the key
/// being the position of the entity's first declaration.
fn decls_named(u: &Unit, name: &str) -> Vec<(String, String)> {
    u.ast
        .decls
        .ids()
        .filter(|&d| {
            // A template's pattern shares its template's key.
            matches!(
                u.ast.decls.get(d).kind(),
                DeclKind::ClassTemplate
                    | DeclKind::FunctionTemplate
                    | DeclKind::Function
                    | DeclKind::CXXRecord
            ) && u.ast.described_template(d).is_none()
                && !u.ast.decls.get(d).has(DeclFlags::IMPLICIT)
                && !u.ast.decls.get(d).has(DeclFlags::INJECTED)
                && written(&u.ast, d)
                && name_of(&u.ast, d).rsplit("::").next() == Some(name)
        })
        .map(|d| (pos(u, d), pos(u, u.ast.first(d))))
        .collect()
}

/// The distinct keys of the written declarations named `name`.
fn keys(u: &Unit, name: &str) -> BTreeSet<String> {
    decls_named(u, name).into_iter().map(|(_, k)| k).collect()
}

/// The written declaration named `name` at `at` (a template for a template).
fn decl_at(u: &Unit, name: &str, at: &str) -> DeclId {
    let found: Vec<DeclId> = u
        .ast
        .decls
        .ids()
        .filter(|&d| {
            u.ast.described_template(d).is_none()
                && !u.ast.decls.get(d).has(DeclFlags::INJECTED)
                && u.ast.decls.get(d).kind() != DeclKind::Friend
                && written(&u.ast, d)
                && name_of(&u.ast, d).rsplit("::").next() == Some(name)
                && pos(u, d) == at
        })
        .collect();
    assert_eq!(found.len(), 1, "{name} at {at}: {found:?}");
    found[0]
}

/// The friend declaration whose target is `d` (or `d`'s pattern).
fn friend_of(u: &Unit, d: DeclId) -> DeclId {
    let pattern = u.ast.template_info(d).and_then(|t| t.pattern);
    u.ast
        .decls
        .ids()
        .find(|&f| {
            u.ast.decls.get(f).kind() == DeclKind::Friend
                && match u.ast.decls.friend_target(f) {
                    FriendTarget::Decl(t) => t == d || Some(t) == pattern,
                    FriendTarget::Type { owned_tag, .. } => {
                        owned_tag.is_some_and(|t| t == d || Some(t) == pattern)
                    }
                }
        })
        .expect("a friend declaration")
}

fn friend_kind(u: &Unit, d: DeclId) -> FriendKind {
    let p = u.ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
    u.ast.decls.get(p).misc().friend()
}

fn pattern(u: &Unit, d: DeclId) -> DeclId {
    u.ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d)
}

const REPRO: &str = "\
template <class T> class Expected { template <class U> friend class Expected; };
Expected<int> e;
";

fn owned(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter().map(|&(a, b)| (a.to_owned(), b.to_owned())).collect()
}

/// Reduced from real code: a class template befriending every
/// specialization of itself. Before WP-5134 its friend was a second entity
/// (keys `1:26` and `1:69`).
#[test]
fn self_befriending_template_has_one_key() {
    for compat in [19, 22] {
        let u = unit(REPRO, compat);
        let decls = decls_named(&u, "Expected");
        assert_eq!(decls, owned(&[("1:26", "1:26"), ("1:69", "1:26")]), "compat {compat}");
        assert_eq!(keys(&u, "Expected"), BTreeSet::from(["1:26".to_owned()]), "compat {compat}");
        let primary = decl_at(&u, "Expected", "1:26");
        let friend = friend_of(&u, decl_at(&u, "Expected", "1:69"));
        assert_eq!(u.ast.friend_entity(friend), FriendEntity::Redeclares(primary));
    }
}

/// Every form of friend redeclaration, the instantiations of its classes
/// included (the last two lines).
const FORMS: &str = "\
template <class T> class Expected { template <class U> friend class Expected; };
template <class> class Other;
template <class T> class A { template <class U> friend class Other; };
template <class U> void ft(U);
void fn(int);
template <class T> class B { template <class U> friend void ft(U); friend void fn(int); };
template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); };
template <class U> class Fresh {};
void fresh(int);
template <class T, class V> class P;
template <class T> class P<T, int> { template <class U> friend class Other; friend void fn(int); };
struct M { template <class T> struct In { template <class U> friend class Other; friend void fn(int); }; };
template <class X> struct MT { template <class T> struct In { friend void fn(int); }; };
namespace ns { void f(); class K; template <class> class CT; }
template <class T> class Q { friend void ns::f(); friend class ns::K; template <class U> friend class ns::CT; };
class Plain { template <class U> friend class Other; friend void fn(int); };
Expected<int> e; A<int> a; B<int> b; C<int> c; Q<int> q;
P<int, int> p; M::In<int> mi; MT<int>::In<int> mti;
";

/// Each written declaration and its key. Before WP-5134 the unqualified
/// friends of templated classes (lines 1, 3, 6 and 11-13) keyed themselves.
#[test]
fn pattern_friends_key_the_entity_they_redeclare() {
    let expected: [(&str, &[(&str, &str)]); 9] = [
        ("Expected", &[("1:26", "1:26"), ("1:69", "1:26")]),
        // A class template, its partial specialization, a member template
        // of a class, and a non-template class (linked before WP-5134).
        (
            "Other",
            &[
                ("2:24", "2:24"),
                ("3:62", "2:24"),
                ("11:70", "2:24"),
                ("12:75", "2:24"),
                ("16:47", "2:24"),
            ],
        ),
        ("ft", &[("4:25", "4:25"), ("6:61", "4:25")]),
        // ... and a member template of a class template (line 13).
        (
            "fn",
            &[
                ("5:6", "5:6"),
                ("6:80", "5:6"),
                ("11:89", "5:6"),
                ("12:94", "5:6"),
                ("13:75", "5:6"),
                ("16:66", "5:6"),
            ],
        ),
        // First declarations: `first_declaration_friends_are_new_friend_only_entities`.
        ("Fresh", &[("7:62", "7:62"), ("8:26", "8:26")]),
        ("fresh", &[("7:81", "7:81"), ("9:6", "9:6")]),
        // Qualified friends (keyed before WP-5134): a function declaration
        // of its own, and class (template) friends that declare nothing.
        ("f", &[("14:21", "14:21"), ("15:46", "14:21")]),
        ("K", &[("14:32", "14:32")]),
        ("CT", &[("14:58", "14:58")]),
    ];
    for compat in [19, 22] {
        let u = unit(FORMS, compat);
        for (name, rows) in expected {
            assert_eq!(decls_named(&u, name), owned(rows), "compat {compat}: {name}");
        }
        for (name, at, first) in [
            ("Expected", "1:69", "1:26"),
            ("Other", "3:62", "2:24"),
            ("Other", "11:70", "2:24"),
            ("Other", "12:75", "2:24"),
            ("ft", "6:61", "4:25"),
            ("fn", "6:80", "5:6"),
            ("fn", "11:89", "5:6"),
            ("fn", "12:94", "5:6"),
            ("fn", "13:75", "5:6"),
            ("f", "15:46", "14:21"),
        ] {
            let friend = friend_of(&u, decl_at(&u, name, at));
            let entity = decl_at(&u, name, first);
            let ctx = format!("compat {compat}: {name}@{at}");
            assert_eq!(u.ast.friend_entity(friend), FriendEntity::Redeclares(entity), "{ctx}");
            let bound = u.ast.friend_binding(friend).bound;
            assert_eq!(
                bound.map(|b| pattern(&u, u.ast.first(b))),
                Some(pattern(&u, entity)),
                "{ctx}"
            );
        }
        let qualified: Vec<FriendEntity> = u
            .ast
            .decls
            .ids()
            .filter(|&f| {
                u.ast.decls.get(f).kind() == DeclKind::Friend
                    && written(&u.ast, f)
                    && pos(&u, f).starts_with("15:")
            })
            .map(|f| u.ast.friend_entity(f))
            .collect();
        let (nf, ct) = (decl_at(&u, "f", "14:21"), decl_at(&u, "CT", "14:58"));
        assert_eq!(
            qualified,
            [FriendEntity::Redeclares(nf), FriendEntity::Type, FriendEntity::Redeclares(ct)],
            "compat {compat}"
        );
    }
}

const OFF_CHAIN: &str = "\
template <class> class Other;
void fn(int);
template <class U> void ft(U);
template <class T> class A { template <class U> friend class Other; friend void fn(int); template <class U> friend void ft(U); };
template <class> class Other {};
void fn(int) {}
template <class U> void ft(U) {}
";

/// A linked pattern friend is a declaration of its entity that the entity's
/// chain does not visit: lookup, instantiation and the definition read the
/// group's latest declaration and definition, which stay the namespace
/// declarations ([temp.friend]/1: the friend redeclares the entity once its
/// class is instantiated).
#[test]
fn a_linked_pattern_friend_stays_off_the_chain() {
    for compat in [19, 22] {
        let u = unit(OFF_CHAIN, compat);
        for (name, before, at, after) in [
            ("Other", "1:24", "4:62", "5:24"),
            ("fn", "2:6", "4:81", "6:6"),
            ("ft", "3:25", "4:121", "7:25"),
        ] {
            let (b, f, a) =
                (decl_at(&u, name, before), decl_at(&u, name, at), decl_at(&u, name, after));
            let ctx = format!("compat {compat}: {name}");
            assert_eq!(u.ast.first(f), b, "{ctx}");
            assert_eq!(u.ast.prev(f), Some(b), "{ctx}: the latest declaration when linked");
            assert_eq!(u.ast.latest(f), a, "{ctx}");
            assert_eq!(u.ast.latest(b), a, "{ctx}");
            assert_eq!(u.ast.redecls_of(f).collect::<Vec<_>>(), [a, b], "{ctx}");
            assert_eq!(u.ast.definition(pattern(&u, f)), Some(pattern(&u, a)), "{ctx}");
            assert!(u.ast.is_pattern_friend_link(f), "{ctx}");
            assert!(!u.ast.is_pattern_friend_link(b) && !u.ast.is_pattern_friend_link(a), "{ctx}");
            // Still hidden from ordinary lookup, as clang's dump says.
            assert_eq!(friend_kind(&u, f), FriendKind::Undeclared, "{ctx}");
        }
    }
}

/// [namespace.memdef]/3: a friend that is the first declaration declares a
/// new entity ordinary lookup does not find. In a templated class it stays
/// a first declaration of its own, and a later namespace-scope declaration
/// does not link to it (as in clang: a friend of a dependent class is not
/// made visible); in a non-template class the later declaration links to
/// the friend, its first declaration.
#[test]
fn first_declaration_friends_are_new_friend_only_entities() {
    const PLAIN: &str =
        "class E { friend void z(int); friend class Y; };\nvoid z(int);\nclass Y;\n";
    for compat in [19, 22] {
        let u = unit(FORMS, compat);
        for (name, at, later) in [("Fresh", "7:62", "8:26"), ("fresh", "7:81", "9:6")] {
            let (d, l) = (decl_at(&u, name, at), decl_at(&u, name, later));
            let friend = friend_of(&u, d);
            let ctx = format!("compat {compat}: {name}");
            assert_eq!(u.ast.friend_entity(friend), FriendEntity::NewFriendOnly(d), "{ctx}");
            assert_eq!((u.ast.first(d), u.ast.prev(d)), (d, None), "{ctx}");
            assert_eq!(friend_kind(&u, d), FriendKind::Undeclared, "{ctx}");
            let b = u.ast.friend_binding(friend);
            assert_eq!(
                (b.status(), b.introduces),
                (FriendBindingStatus::DeferredToInstantiation, false),
                "{ctx}"
            );
            assert_eq!((u.ast.first(l), u.ast.prev(l)), (l, None), "{ctx}: pinned, not linked");
        }
        let v = unit(PLAIN, compat);
        let (z, z2) = (decl_at(&v, "z", "1:23"), decl_at(&v, "z", "2:6"));
        assert_eq!(v.ast.friend_entity(friend_of(&v, z)), FriendEntity::NewFriendOnly(z));
        assert_eq!((v.ast.first(z2), v.ast.prev(z2)), (z, Some(z)));
        let (y, y2) = (decl_at(&v, "Y", "1:44"), decl_at(&v, "Y", "3:7"));
        assert_eq!(v.ast.friend_entity(friend_of(&v, y)), FriendEntity::NewFriendOnly(y));
        assert_eq!(v.ast.first(y2), y);
    }
}

/// A friend function definition in a templated class defines the function
/// only in the specializations that instantiate it, so it keeps a first
/// declaration of its own (linking it would make it the entity's
/// definition); its binding and `friend_entity` name the entity.
#[test]
fn a_pattern_friend_definition_keeps_its_own_first_declaration() {
    const SRC: &str = "void fd(int);\n\
        template <class> void ftd(int);\n\
        template <class T> class D { friend void fd(int) {} template <class> friend void ftd(int) {} };\n\
        D<int> d;\n";
    for compat in [19, 22] {
        let u = unit(SRC, compat);
        assert_eq!(decls_named(&u, "fd"), owned(&[("1:6", "1:6"), ("3:42", "3:42")]));
        assert_eq!(decls_named(&u, "ftd"), owned(&[("2:23", "2:23"), ("3:82", "3:82")]));
        for (name, at, first) in [("fd", "3:42", "1:6"), ("ftd", "3:82", "2:23")] {
            let friend = friend_of(&u, decl_at(&u, name, at));
            let entity = decl_at(&u, name, first);
            assert_eq!(u.ast.friend_entity(friend), FriendEntity::Redeclares(entity), "{name}");
        }
    }
}
