//! The entity a friend declaration of a templated class's pattern declares
//! (spec/ast.md §4.4 "Friend declarations"; WP-5134). A tooling client keys
//! an entity by `Ast::entity_key`: every written declaration of one entity,
//! the friend in a class template's pattern included, has one key. The
//! redeclaration chains outside the patterns stay as without the friends
//! (`assert_chains_untouched`, run on every unit of this file).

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
    let u = Unit { ast, sm };
    assert_chains_untouched(&u.ast, &format!("compat {compat}"));
    u
}

/// The invariant of spec/ast.md §4.4 ("Invariant"): a friend of a templated
/// class's pattern that keys an entity is alone in its redeclaration group,
/// and a friend linked off a chain is never visited from it. For every
/// other declaration `d`, none of `first`, `prev`, `latest`, `definition`
/// and `redecls_of` of `d` is such a friend, and following `prev` from `d`
/// ends at `first(d)`. A join of a later declaration into a friend's group
/// (what `Ast::link_after_pattern_friend` did before the side relation)
/// fails here.
fn assert_chains_untouched(ast: &Ast, ctx: &str) {
    let keying = |x: DeclId| ast.pattern_friend_declared(x).is_some();
    let special = |x: DeclId| ast.is_pattern_friend_link(x) || keying(x);
    for d in ast.decls.ids() {
        if keying(d) {
            let p = ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
            assert_eq!(ast.redecls_of(p).collect::<Vec<_>>(), [p], "{ctx}: keying friend {d:?}");
            assert_eq!(ast.first(d), d, "{ctx}: keying friend {d:?}");
            continue;
        }
        if special(d) {
            continue;
        }
        let first = ast.first(d);
        let reached = [Some(first), ast.prev(d), Some(ast.latest(d)), ast.definition(d)];
        for x in reached.into_iter().flatten().chain(ast.redecls_of(d)) {
            assert!(!special(x), "{ctx}: {d:?} reaches pattern friend {x:?}");
        }
        let mut at = d;
        let mut steps = 0;
        while let Some(p) = ast.prev(at) {
            at = p;
            steps += 1;
            assert!(steps <= 4096, "{ctx}: a cyclic `prev` chain from {d:?}");
        }
        assert_eq!(at, first, "{ctx}: `prev` from {d:?} ends at {at:?}, not at `first`");
    }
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
                && u.ast.spec_info(d).is_none()
                && name_of(&u.ast, d).rsplit("::").next() == Some(name)
        })
        .map(|d| (pos(u, d), pos(u, u.ast.entity_key(d))))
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
/// friends of templated classes (lines 1, 3, 6 and 11-13) keyed themselves,
/// and the namespace declarations of lines 8 and 9 too.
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
        // First declarations, which the later namespace-scope declarations
        // redeclare: `first_declaration_friends_are_new_friend_only_entities`.
        ("Fresh", &[("7:62", "7:62"), ("8:26", "7:62")]),
        ("fresh", &[("7:81", "7:81"), ("9:6", "7:81")]),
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
/// new entity ordinary lookup does not find. A later namespace-scope
/// declaration redeclares it, so the friend keys the entity
/// ([temp.friend]/1). In a templated class the friend only keys the later
/// declaration (`Ast::link_after_pattern_friend`, `Ast::entity_key`): that
/// declaration stays the first of its own chain, which lookup,
/// instantiation and codegen read as before, and the friend stays alone in
/// its group. In a non-template class the later declaration links to the
/// friend, its previous declaration.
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
            // One key; the friend stays off the later declaration's chain.
            assert_eq!((u.ast.entity_key(l), u.ast.first(l), u.ast.prev(l)), (d, l, None), "{ctx}");
            assert_eq!(u.ast.pattern_friend_first(l), Some(d), "{ctx}");
            assert_eq!(u.ast.pattern_friend_declared(d), Some(l), "{ctx}");
            assert_eq!(u.ast.pattern_friend_first(d), None, "{ctx}");
            // `C<int>`'s friend, instantiated after `l`, redeclares `l`.
            let chain: Vec<DeclId> = u.ast.redecls_of(l).collect();
            assert_eq!(u.ast.redecls_of(d).collect::<Vec<_>>(), [d], "{ctx}");
            assert_eq!((chain.len(), chain.last()), (2, Some(&l)), "{ctx}");
            assert_eq!(u.ast.prev(chain[0]), Some(l), "{ctx}");
            assert!(!u.ast.is_pattern_friend_link(d) && !u.ast.is_pattern_friend_link(l), "{ctx}");
            assert_eq!(u.ast.definition(pattern(&u, d)), None, "{ctx}");
        }
        // A class keeps the type of its namespace declaration.
        let (fr, ns) = (decl_at(&u, "Fresh", "7:62"), decl_at(&u, "Fresh", "8:26"));
        let ty = u.ast.decls.get(pattern(&u, ns)).ty();
        assert!(ty.is_some(), "compat {compat}");
        assert_ne!(u.ast.decls.get(pattern(&u, fr)).ty(), ty, "compat {compat}");
        assert_eq!(Some(u.ast.tag_type(pattern(&u, ns))), ty, "compat {compat}");
        let v = unit(PLAIN, compat);
        let (z, z2) = (decl_at(&v, "z", "1:23"), decl_at(&v, "z", "2:6"));
        assert_eq!(v.ast.friend_entity(friend_of(&v, z)), FriendEntity::NewFriendOnly(z));
        assert_eq!((v.ast.first(z2), v.ast.prev(z2)), (z, Some(z)));
        assert_eq!(v.ast.pattern_friend_first(z2), None);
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

/// The diagnostics of `src` at error level, at `-fclang-compat=compat`.
fn errors(src: &str, compat: u32) -> Vec<String> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let opts = ParseOptions { clang_compat: compat, ..ParseOptions::default() };
    let _ = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect()
}

/// The friend declarations written on line `line`, or those instantiated
/// from them (`instantiated`: whose class is a specialization), in order.
fn friends_on_line(u: &Unit, line: u32, instantiated: bool) -> Vec<DeclId> {
    u.ast
        .decls
        .ids()
        .filter(|&f| {
            u.ast.decls.get(f).kind() == DeclKind::Friend
                && written(&u.ast, f) != instantiated
                && u.sm.line_col(u.ast.decls.get(f).loc()).is_some_and(|lc| lc.line == line)
        })
        .collect()
}

/// F1 of WP-5134's review, reduced: a qualified friend whose qualifier
/// depends on the class template's parameters (`friend void W<T>::f();`)
/// declares no entity of its own; it names a member of each specialization
/// of `W`, matched in each specialization of `V` ([temp.friend]/1), whose
/// instantiated friend redeclares that member as a non-template class's
/// friend does. Before, `friend_entity` called it a new friend-only entity.
#[test]
fn dependent_qualified_friends_are_named_per_specialization() {
    const SRC: &str = "\
template <class U> void h(U);
template <class T> struct W { void f(); };
template <class T> struct V { friend void W<T>::f(); };
struct Z { friend void W<int>::f(); };
V<int> v;
";
    for compat in [19, 22] {
        let u = unit(SRC, compat);
        let ctx = format!("compat {compat}");
        let [pattern] = friends_on_line(&u, 3, false)[..] else { panic!("{ctx}") };
        assert_eq!(pos(&u, pattern), "3:49", "{ctx}");
        assert_eq!(
            u.ast.friend_entity(pattern),
            FriendEntity::NamedPerSpecialization(None),
            "{ctx}"
        );
        assert_eq!(
            u.ast.friend_binding(pattern).status(),
            FriendBindingStatus::DeferredToInstantiation
        );
        let [plain] = friends_on_line(&u, 4, false)[..] else { panic!("{ctx}") };
        let FriendEntity::Redeclares(member) = u.ast.friend_entity(plain) else { panic!("{ctx}") };
        let w_f = u.ast.instantiated_from(member).expect("a member of `W<int>`");
        assert_eq!(
            (name_of(&u.ast, w_f), pos(&u, w_f)),
            ("f".to_owned(), "2:36".to_owned()),
            "{ctx}"
        );
        let [inst] = friends_on_line(&u, 3, true)[..] else { panic!("{ctx}") };
        assert_eq!(u.ast.friend_entity(inst), FriendEntity::Redeclares(member), "{ctx}");
    }
}

/// F2 of WP-5134's review, reduced: a friend kept with its type only names
/// a type only when it is one. A function template specialization friend
/// redeclares the template's specialization: resolved now when it does not
/// depend on the class's parameters (`h<int>`, the same specialization a
/// non-template class's friend and each instantiated friend name), matched
/// per specialization when it does (`h<>(T)`, the template its lookup found
/// the candidate). So is a special member of
/// a dependent class (`friend Z<T>::Z();`, `friend M::M(T);`), whose
/// candidate is the member of the class template's pattern. Only a type
/// friend answers `Type`.
#[test]
fn function_friends_kept_with_their_type_are_not_types() {
    const SRC: &str = "\
template <class U> void h(U);
struct S2 { friend void h<>(int); };
template <class T> struct V { friend void h<int>(int); friend void h<>(T); };
template <class T> struct Z { Z(); ~Z(); };
template <class T> struct VM { friend Z<T>::Z(); friend Z<T>::~Z(); };
template <class T> struct N { struct M { M(T); }; friend M::M(T); };
class K;
template <class T> struct TY { friend T; friend class K; };
V<int> v; VM<int> vm; N<int> n; TY<int> ty;
";
    for compat in [19, 22] {
        let u = unit(SRC, compat);
        let ctx = format!("compat {compat}");
        let entities = |line, inst| -> Vec<FriendEntity> {
            friends_on_line(&u, line, inst).into_iter().map(|f| u.ast.friend_entity(f)).collect()
        };
        let h = decl_at(&u, "h", "1:25");
        // `h<int>`, the specialization every one of these friends names.
        let [FriendEntity::Redeclares(hi)] = entities(2, false)[..] else { panic!("{ctx}") };
        assert_eq!(u.ast.spec_info(hi).map(|(_, i)| i.template), Some(h), "{ctx}");
        assert_eq!(
            entities(3, false),
            [FriendEntity::Redeclares(hi), FriendEntity::NamedPerSpecialization(Some(h))],
            "{ctx}"
        );
        assert_eq!(entities(3, true), [FriendEntity::Redeclares(hi); 2], "{ctx}");
        // The pattern's members are the candidates; each specialization's
        // friend redeclares its own class's member.
        for line in [5, 6] {
            for (written, inst) in entities(line, false).into_iter().zip(entities(line, true)) {
                let FriendEntity::NamedPerSpecialization(Some(c)) = written else {
                    panic!("{ctx}: line {line}: {written:?}")
                };
                let FriendEntity::Redeclares(m) = inst else { panic!("{ctx}: {inst:?}") };
                assert_eq!(u.ast.instantiated_from(m), Some(c), "{ctx}: line {line}");
            }
            assert_eq!(entities(line, false).len(), if line == 5 { 2 } else { 1 }, "{ctx}");
        }
        assert_eq!(entities(8, false), [FriendEntity::Type; 2], "{ctx}");
        assert_eq!(entities(8, true), [FriendEntity::Type; 2], "{ctx}");
    }
}

const LATER: &str = "\
template <class T> class C2 { template <class U> friend void gfresh(U); template <class U> friend struct SF; };
template <class U> void gfresh(U);
template <class U> class SF;
template <class T> class D { friend void fdef(int) {} };
void fdef(int);
template <class T> class C3 { friend void late(int); template <class U> friend class Late; };
C3<int> c3;
template <class U> void late(U);
void late(int);
template <class U> class Late {};
template <class T> class C5 { friend void other(int); };
void other(long);
template <class T> class C6 { friend void two(int); };
template <class T> class C7 { friend void two(int); };
void two(int);
void two(int) {}
template <class T> class C8 { friend void lk(int); };
extern \"C++\" { void lk(int); }
template <class T> class C9 { friend void dd(int) {} };
template <class T> class C10 { friend void dd(int); };
void dd(int);
";

/// WP-5134 review F3, every form: a namespace-scope declaration after a
/// friend of a templated class that is the first declaration of its entity
/// declares that entity, keyed by the friend: a class template declared
/// with another class-key, the friends instantiated by a
/// specialization before the namespace declaration (`C3<int>`), two friends
/// of different class templates (the second is linked to the first), and a
/// declaration in a linkage specification (`extern "C++"`), also when a
/// friend definition of the function comes first (`dd`). Not
/// linked: a friend definition, which keeps a first declaration of its own
/// (as when it redeclares, `a_pattern_friend_definition_keeps_its_own_first_declaration`),
/// a declaration of another function (`other(long)`, and the function
/// template `late` of line 8), and a function template (`gfresh`): the
/// joining rule covers non-template functions and class templates only
/// (WP-5145).
#[test]
fn later_declarations_join_first_declaration_friends() {
    let expected: [(&str, &[(&str, &str)]); 9] = [
        ("gfresh", &[("1:62", "1:62"), ("2:25", "2:25")]),
        ("SF", &[("1:106", "1:106"), ("3:26", "1:106")]),
        ("fdef", &[("4:42", "4:42"), ("5:6", "5:6")]),
        ("late", &[("6:43", "6:43"), ("8:25", "8:25"), ("9:6", "6:43")]),
        ("Late", &[("6:86", "6:86"), ("10:26", "6:86")]),
        ("other", &[("11:43", "11:43"), ("12:6", "12:6")]),
        ("two", &[("13:43", "13:43"), ("14:43", "13:43"), ("15:6", "13:43"), ("16:6", "13:43")]),
        ("lk", &[("17:43", "17:43"), ("18:21", "17:43")]),
        ("dd", &[("19:43", "19:43"), ("20:44", "20:44"), ("21:6", "20:44")]),
    ];
    for compat in [19, 22] {
        let u = unit(LATER, compat);
        for (name, rows) in expected {
            assert_eq!(decls_named(&u, name), owned(rows), "compat {compat}: {name}");
        }
        // `C3<int>`'s friends are the first declarations in the namespace:
        // keyed by the pattern's friend too, and the namespace declarations
        // redeclare them.
        for (name, at, later) in [("late", "6:43", "9:6"), ("Late", "6:86", "10:26")] {
            let ctx = format!("compat {compat}: {name}");
            let (f, l) = (decl_at(&u, name, at), decl_at(&u, name, later));
            let chain: Vec<DeclId> = u.ast.redecls_of(l).collect();
            assert_eq!(chain.len(), 2, "{ctx}");
            assert!(
                !written(&u.ast, chain[1])
                    || u.ast.decls.get(chain[1]).kind() == DeclKind::ClassTemplate,
                "{ctx}"
            );
            assert_eq!(
                (u.ast.entity_key(chain[1]), u.ast.first(chain[1]), u.ast.prev(chain[1])),
                (f, chain[1], None),
                "{ctx}"
            );
            assert_eq!(u.ast.pattern_friend_first(chain[1]), Some(f), "{ctx}");
            assert_eq!(
                u.ast.friend_entity(friend_of(&u, f)),
                FriendEntity::NewFriendOnly(f),
                "{ctx}"
            );
        }
        // The second friend of `two` redeclares the entity the first keys.
        let (t1, t2) = (decl_at(&u, "two", "13:43"), decl_at(&u, "two", "14:43"));
        assert_eq!(u.ast.friend_entity(friend_of(&u, t1)), FriendEntity::NewFriendOnly(t1));
        assert_eq!(u.ast.friend_entity(friend_of(&u, t2)), FriendEntity::Redeclares(t1));
        assert_eq!(u.ast.prev(t2), Some(t1));
        assert!(!u.ast.is_pattern_friend_link(t1) && u.ast.is_pattern_friend_link(t2));
        let (n1, n2) = (decl_at(&u, "two", "15:6"), decl_at(&u, "two", "16:6"));
        assert_eq!(u.ast.redecls_of(t1).collect::<Vec<_>>(), [t1], "compat {compat}");
        assert_eq!(u.ast.pattern_friend_declared(t1), Some(n1), "compat {compat}");
        assert_eq!(u.ast.redecls_of(n1).collect::<Vec<_>>(), [n2, n1], "compat {compat}");
        assert_eq!((u.ast.first(n2), u.ast.entity_key(n2)), (n1, t1), "compat {compat}");
        assert_eq!(u.ast.definition(n1), Some(n2), "compat {compat}");
        assert_eq!(u.ast.definition(t1), None, "compat {compat}");
    }
}

/// The friend that is the first declaration stays invisible to ordinary
/// lookup until the namespace declaration ([namespace.memdef]/3), which a
/// call after it finds as before; the definition after it is the one called.
#[test]
fn a_first_declaration_friend_stays_hidden_from_lookup() {
    const BEFORE: &str = "\
template <class T> class C { friend void fresh(int); template <class U> friend class Fresh; };
void use() { fresh(0); Fresh<int> *p; }
void fresh(int);
template <class U> class Fresh;
";
    const AFTER: &str = "\
template <class T> class C { friend void fresh(int); };
void fresh(int);
void use() { fresh(0); }
void fresh(int) {}
C<int> c;
";
    for compat in [19, 22] {
        let errs = errors(BEFORE, compat);
        assert_eq!(errs.len(), 2, "compat {compat}: {errs:?}");
        assert!(errs[0].contains("undeclared identifier 'fresh'"), "compat {compat}: {errs:?}");
        assert!(errs[1].contains("no template named 'Fresh'"), "compat {compat}: {errs:?}");
        let u = unit(AFTER, compat);
        let (f, d, def) = (
            decl_at(&u, "fresh", "1:42"),
            decl_at(&u, "fresh", "2:6"),
            decl_at(&u, "fresh", "4:6"),
        );
        assert_eq!(keys(&u, "fresh"), BTreeSet::from(["1:42".to_owned()]), "compat {compat}");
        assert_eq!(u.ast.prev(def), Some(d), "compat {compat}");
        assert_eq!(u.ast.definition(f), None, "compat {compat}");
        assert_eq!(u.ast.pattern_friend_declared(f), Some(d), "compat {compat}");
        assert_eq!(u.ast.definition(d), Some(def), "compat {compat}");
        assert_eq!((u.ast.first(def), u.ast.entity_key(def)), (d, f), "compat {compat}");
        assert_eq!(friend_kind(&u, f), FriendKind::Undeclared, "compat {compat}");
        assert!(!u.ast.redecls_of(def).any(|x| x == f), "compat {compat}");
    }
}

/// One shape of spec/ast.md §4.4's joining rule: a name, the number of keys
/// of the class template `Fresh` and of the function `fresh(int)`, and the
/// source, where `FR` stands for the friends and `LT` for the later
/// declarations (`shape_src`).
type Shape = (&'static str, usize, usize, &'static str);

/// `FR` declares both forms in a class, `LT` both forms outside one.
fn shape_src(src: &str) -> String {
    src.replace("FR", "template <class U> friend class Fresh; friend void fresh(int);")
        .replace("LT", "template <class U> class Fresh {}; void fresh(int);")
}

/// Whether `d` (a template through its pattern) is an unqualified friend
/// declared in a templated class: a class template's pattern, a partial
/// specialization, or a class nested in one. (A qualified friend is an
/// ordinary redeclaration of the entity it names.)
fn in_pattern(u: &Unit, d: DeclId) -> bool {
    let pat = pattern(u, d);
    if u.ast.decls.get(pat).misc().friend() == FriendKind::None
        || u.ast.decl_qualifier(pat).is_some()
    {
        return false;
    }
    let mut ctx = u.ast.decls.lexical_ctx(pat);
    while let Some(c) = ctx {
        let kind = u.ast.decls.get(c).kind();
        if kind == DeclKind::ClassTemplatePartialSpecialization
            || (kind == DeclKind::CXXRecord && u.ast.described_template(c).is_some())
        {
            return true;
        }
        ctx = u.ast.decls.lexical_ctx(c);
    }
    false
}

/// Checks `src` at both compatibility levels: each name of `names` has its
/// number of keys; every written friend of such a name answers
/// `NewFriendOnly` of itself when it keys its entity and `Redeclares` of
/// the entity's key (`Ast::entity_key`) when it redeclares one; and the
/// chain of a declaration outside the patterns visits no friend of a
/// templated class.
fn check_keys(case: &str, src: &str, names: &[(&str, usize)]) {
    for compat in [19, 22] {
        let u = unit(src, compat);
        let ctx = format!("{case} compat {compat}");
        for &(name, n) in names {
            let decls = decls_named(&u, name);
            assert_eq!(keys(&u, name).len(), n, "{ctx}: {name}: {decls:?}");
        }
        for f in u.ast.decls.ids() {
            if u.ast.decls.get(f).kind() != DeclKind::Friend || !written(&u.ast, f) {
                continue;
            }
            let FriendTarget::Decl(t) = u.ast.decls.friend_target(f) else { continue };
            let name = name_of(&u.ast, t);
            if !names.iter().any(|&(n, _)| name.rsplit("::").next() == Some(n)) {
                continue;
            }
            let first = u.ast.entity_key(t);
            let first = u.ast.described_template(first).unwrap_or(first);
            let want = match u.ast.friend_entity(f) {
                FriendEntity::NamedPerSpecialization(_) => continue,
                _ if first == t => FriendEntity::NewFriendOnly(t),
                _ => FriendEntity::Redeclares(first),
            };
            assert_eq!(u.ast.friend_entity(f), want, "{ctx}: friend {}", pos(&u, f));
        }
        // A group with a declaration outside the patterns has it as its
        // latest declaration.
        for d in u.ast.decls.ids() {
            let name = name_of(&u.ast, d);
            if names.iter().any(|&(n, _)| name.rsplit("::").next() == Some(n))
                && !in_pattern(&u, u.ast.latest(d))
            {
                let chain: Vec<DeclId> = u.ast.redecls_of(d).collect();
                assert!(
                    !chain.iter().any(|&x| in_pattern(&u, x)),
                    "{ctx}: chain of {}",
                    pos(&u, d)
                );
            }
        }
    }
}

fn check_shapes(shapes: &[Shape]) {
    for (case, classes, fns, src) in shapes {
        check_keys(case, &shape_src(src), &[("Fresh", *classes), ("fresh", *fns)]);
    }
}

const CONTEXTS: &[Shape] = &[
    (
        "c02_reopened_F6",
        1,
        1,
        "namespace n { template <class T> class C { FR }; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p; void g() { n::fresh(1); }\n",
    ),
    (
        "c03_block2_to_block4",
        1,
        1,
        "namespace n { int a; }\n\
         namespace n { template <class T> class C { FR }; }\n\
         namespace n { int b; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c06_inline_reopened",
        1,
        1,
        "namespace n { inline namespace v1 { template <class T> class C { FR }; } }\n\
         namespace n { inline namespace v1 { LT } }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c07_inline_reopened_plain",
        1,
        1,
        "namespace n { inline namespace v1 { template <class T> class C { FR }; } }\n\
         namespace n { namespace v1 { LT } }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c10_unnamed_reopened",
        1,
        1,
        "namespace { template <class T> class C { FR }; }\n\
         namespace { LT }\n\
         Fresh<int>* p;\n",
    ),
    (
        "c12_nested_ab_then_a_b",
        1,
        1,
        "namespace a::b { template <class T> class C { FR }; }\n\
         namespace a { namespace b { LT } }\n\
         a::b::Fresh<int>* p;\n",
    ),
    (
        "c13_a_b_then_nested_ab",
        1,
        1,
        "namespace a { namespace b { template <class T> class C { FR }; } }\n\
         namespace a::b { LT }\n\
         a::b::Fresh<int>* p;\n",
    ),
    (
        "c14_externcpp_friend_outer",
        1,
        1,
        "extern \"C++\" { namespace n { template <class T> class C { FR }; } }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c15_externcpp_later_outer",
        1,
        1,
        "namespace n { template <class T> class C { FR }; }\n\
         extern \"C++\" { namespace n { LT } }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c16_externcpp_inner_both",
        1,
        1,
        "namespace n { extern \"C++\" { template <class T> class C { FR }; } }\n\
         namespace n { extern \"C++\" { LT } }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c17_partial_spec",
        1,
        1,
        "namespace n { template <class T> class C; template <class T> class C<T*> { FR }; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c18_member_template",
        1,
        1,
        "namespace n { struct M { template <class T> struct In { FR }; }; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c19_nested_class",
        1,
        1,
        "namespace n { template <class T> struct O { struct I { FR }; }; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c23_redeclare_only_then_define",
        1,
        1,
        "namespace n { template <class T> class C { FR }; }\n\
         namespace n { template <class U> class Fresh; void fresh(int); }\n\
         namespace n { template <class U> class Fresh {}; void fresh(int) {} }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c25_out_of_line_nested_class",
        1,
        1,
        "namespace n { int a; }\n\
         namespace n { template <class T> struct O { struct I; }; }\n\
         template <class T> struct n::O<T>::I { FR };\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c26_out_of_line_partial_spec",
        1,
        1,
        "namespace n { int a; }\n\
         namespace n { template <class T> class C; }\n\
         template <class T> class n::C<T*> { FR };\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c27_struct_vs_class",
        1,
        1,
        "namespace n { template <class T> class C { FR }; }\n\
         namespace n { template <class U> struct Fresh {}; void fresh(int); }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c29_qualified_after_redecl",
        1,
        1,
        "namespace n { template <class T> class C { FR }; }\n\
         namespace n { template <class U> class Fresh; void fresh(int); }\n\
         template <class U> class n::Fresh {};\n\
         void n::fresh(int) {}\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c31_nested_unnamed_reopened",
        1,
        1,
        "namespace n { namespace { template <class T> class C { FR }; } }\n\
         namespace n { namespace { LT } }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c42_member_of_class_template_out_of_line_ns",
        1,
        1,
        "namespace n { template <class T> struct O { template <class V> struct I; }; }\n\
         namespace n { int z; }\n\
         template <class T> template <class V> struct n::O<T>::I { FR };\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
];

const APART: &[Shape] = &[
    (
        "c08_friend_in_inline_later_outer",
        2,
        2,
        "namespace n { inline namespace v1 { template <class T> class C { FR }; } }\n\
         namespace n { LT }\n\
         \n",
    ),
    (
        "c09_friend_outer_later_inline",
        2,
        2,
        "namespace n { template <class T> class C { FR }; }\n\
         namespace n { inline namespace v1 { LT } }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c11_tu_friend_later_unnamed",
        2,
        2,
        "template <class T> class C { FR };\n\
         namespace { LT }\n\
         \n",
    ),
    (
        "c22_different_namespace",
        3,
        3,
        "namespace n { template <class T> class C { FR }; }\n\
         namespace m { LT }\n\
         LT\n\
         \n",
    ),
    (
        "c30_using_directive_tu_later",
        2,
        2,
        "namespace n { template <class T> class C { FR }; }\n\
         using namespace n;\n\
         LT\n\
         \n",
    ),
    (
        "c37_later_other_kind",
        2,
        1,
        "namespace n { template <class T> class C { FR }; }\n\
         namespace n { class Fresh {}; }\n\
         \n",
    ),
    (
        "c38_union_vs_class",
        2,
        1,
        "namespace n { template <class T> class C { FR }; }\n\
         namespace n { template <class U> union Fresh {}; void fresh(int); }\n\
         \n",
    ),
    (
        "c40_head_names_enclosing",
        2,
        1,
        "namespace n { template <class T> class C { template <T v> friend struct Fresh; friend void fresh(int); }; }\n\
         namespace n { template <int v> struct Fresh {}; void fresh(int); }\n\
         \n",
    ),
    (
        "c43_friend_in_nested_ns_class_later_parent",
        2,
        2,
        "namespace n { namespace in { template <class T> class C { FR }; } }\n\
         namespace n { LT }\n\
         \n",
    ),
];

const FRIEND_TO_FRIEND: &[Shape] = &[
    (
        "c20_two_templates_three_blocks",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { template <class T> class C2 { FR }; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c21_two_templates_no_later",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { template <class T> class C2 { FR }; }\n\
         \n",
    ),
    (
        "c21b_two_templates_no_later_same_block",
        1,
        1,
        "namespace n { template <class T> class C1 { FR };\n\
         template <class T> class C2 { FR }; }\n\
         \n",
    ),
    (
        "c32_same_class_twice",
        1,
        1,
        "namespace n { template <class T> class C { FR FR }; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c33_friend_after_later_decl",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { LT }\n\
         namespace n { template <class T> class C2 { FR }; }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c49_qualified_friend_after_two_friends",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { template <class T> class C2 { FR }; }\n\
         namespace n { LT }\n\
         template <class T> class Q { template <class U> friend class n::Fresh; friend void n::fresh(int); };\n\
         void n::fresh(int) {}\n\
         Q<int> q; n::C1<int> c1; n::C2<int> c2;\n",
    ),
    (
        "c51_overloads_two_friends",
        1,
        2,
        "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(long); }; }\n\
         \n",
    ),
    (
        "c52_three_friends_no_later",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { template <class T> class C2 { FR }; template <class T> class C3 { FR }; }\n\
         n::C3<int> c3; n::C1<int> c1;\n",
    ),
];

const NON_TEMPLATED: &[Shape] = &[
    (
        "c34_nontemplate_class_friend_between",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { struct D { FR }; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c34b_nontemplate_class_friend_between_same_block",
        1,
        1,
        "namespace n { template <class T> class C1 { FR };\n\
         struct D { FR };\n\
         LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c35_nontemplate_first_then_template",
        1,
        1,
        "namespace n { struct D { FR }; }\n\
         namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c36_control_nontemplate_class",
        1,
        1,
        "namespace n { struct D { FR }; }\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
];

const INSTANTIATION_ORDER: &[Shape] = &[
    (
        "c24_instantiated_between",
        1,
        1,
        "namespace n { template <class T> class C { FR }; }\n\
         n::C<int> c;\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c24b_instantiated_between_same_block",
        1,
        1,
        "namespace n { template <class T> class C { FR };\n\
         inline C<int> c;\n\
         LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c44_two_friends_inst_between",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         n::C1<int> c1;\n\
         namespace n { template <class T> class C2 { FR }; }\n\
         n::C2<int> c2;\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c45_two_friends_inst_no_later",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         n::C1<int> c1;\n\
         namespace n { template <class T> class C2 { FR }; }\n\
         n::C2<int> c2;\n\
         \n",
    ),
    (
        "c47_two_friends_second_instantiated",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { template <class T> class C2 { FR }; }\n\
         n::C2<int> c2;\n\
         namespace n { LT }\n\
         n::Fresh<int>* p;\n",
    ),
    (
        "c48_two_friends_second_then_first_instantiated",
        1,
        1,
        "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { template <class T> class C2 { FR }; }\n\
         n::C2<int> c2; n::C1<int> c1;\n\
         namespace n { LT }\n\
         n::Fresh<int>* p; n::C1<long> d1;\n",
    ),
];

const DEFINITIONS: &[Shape] = &[(
    "c50_friend_def_between",
    1,
    2,
    "namespace n { template <class T> class C1 { FR }; }\n\
         namespace n { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(int) {} }; }\n\
         namespace n { LT }\n\
         \n",
)];

/// WP-5134 review F6 and every context shape: the friend and the later
/// declarations in different blocks of one namespace (reopened, inline,
/// unnamed, nested `a::b`, through `extern "C++"`), in a partial
/// specialization, a member template, a nested class or an out-of-line
/// member class, after a declaration-only block, a qualified definition
/// after a redeclaration, or `struct` for `class`: one key each, as lookup
/// keys the namespace (`Ast::primary_context(Ast::redecl_context(ctx))`).
#[test]
fn every_block_of_a_namespace_has_one_key() {
    check_shapes(CONTEXTS);
}

/// Another namespace (an inline namespace and its enclosing one, the
/// unnamed namespace and the translation unit, a nested namespace, one a
/// using-directive nominates), another kind, union for class, or a friend
/// whose head names the class's parameters: another entity each.
#[test]
fn other_namespaces_kinds_and_heads_stay_apart() {
    check_shapes(APART);
}

/// A second first-declaration friend (of another templated class, or of
/// the same class again) redeclares the first when it is declared, whether
/// or not a declaration outside the patterns follows; a qualified friend
/// after the namespace declaration redeclares that.
#[test]
fn a_later_pattern_friend_joins_the_first_when_declared() {
    check_shapes(FRIEND_TO_FRIEND);
    let (_, _, _, src) = FRIEND_TO_FRIEND[1];
    assert_eq!(FRIEND_TO_FRIEND[1].0, "c21_two_templates_no_later");
    for compat in [19, 22] {
        let u = unit(&shape_src(src), compat);
        for (name, at, later) in [("Fresh", "1:77", "2:77"), ("fresh", "1:96", "2:96")] {
            let ctx = format!("compat {compat}: {name}");
            let (f, g) = (decl_at(&u, name, at), decl_at(&u, name, later));
            assert_eq!(u.ast.friend_entity(friend_of(&u, f)), FriendEntity::NewFriendOnly(f));
            assert_eq!(u.ast.friend_entity(friend_of(&u, g)), FriendEntity::Redeclares(f));
            assert_eq!((u.ast.first(g), u.ast.prev(g)), (f, Some(f)), "{ctx}");
            assert!(u.ast.is_pattern_friend_link(g), "{ctx}");
            assert_eq!(u.ast.redecls_of(f).collect::<Vec<_>>(), [f], "{ctx}");
            assert_eq!(friend_kind(&u, g), FriendKind::Undeclared, "{ctx}");
        }
    }
}

/// [namespace.memdef]/3: a first-declaration friend of a non-templated class
/// declares the entity in its namespace, as a namespace-scope declaration
/// does, so it is keyed by an earlier friend of a templated class; the
/// namespace-scope declaration after it redeclares it.
#[test]
fn a_friend_of_a_non_templated_class_joins_like_a_namespace_declaration() {
    check_shapes(NON_TEMPLATED);
    // The definition of a non-templated class's friend is keyed too, and the
    // second templated class's friend then redeclares it.
    check_keys(
        "struct friend definition",
        "namespace n { template <class T> struct C1 { friend void fresh(int); };\n\
         struct E { friend void fresh(int) {} };\n\
         template <class T> struct C2 { friend void fresh(int); }; }\n\
         n::C1<int> c1;\n",
        &[("fresh", 1)],
    );
}

/// A specialization instantiated between the friends and the namespace
/// declaration declares the entity first in the namespace: its friend is
/// keyed by the friend that keys the entity, also when it is instantiated
/// from a friend linked to another.
#[test]
fn instantiation_order_does_not_split_an_entity() {
    check_shapes(INSTANTIATION_ORDER);
}

/// A friend definition in a templated class (a body, `= delete` or
/// `= default`) keeps a first declaration of its own from its declaration
/// on, and nothing joins it: not a later friend, not a namespace
/// declaration.
#[test]
fn pattern_friend_definitions_never_key() {
    check_shapes(DEFINITIONS);
    let del = "namespace n { template <class T> struct Del { friend void del_f(int) = delete; T x{}; }; }\n";
    for (case, src, n) in [
        (
            "body then friend",
            "namespace n { template <class T> struct C { friend void fresh(int) {} friend void fresh(int); }; }\n",
            2,
        ),
        (
            "body, then a friend of another class",
            "namespace n { template <class T> struct C1 { friend void fresh(int) {} };\n\
          template <class T> struct C2 { friend void fresh(int); }; }\n",
            2,
        ),
        (
            "deleted then friend",
            "namespace n { template <class T> struct C { friend void fresh(int) = delete; friend void fresh(int); }; }\n",
            2,
        ),
    ] {
        check_keys(case, src, &[("fresh", n)]);
    }
    for (case, later, n) in [
        ("deleted later", "namespace n { void del_f(int) = delete; }\n", 2),
        ("declared later", "namespace n { void del_f(int); }\nvoid g() { n::del_f(1); }\n", 2),
        ("defined later", "namespace n { void del_f(int) {} }\n", 2),
        ("instantiated", "n::Del<int> d;\n", 1),
        (
            "non-templated class",
            "namespace n { struct E { friend void del_f(int) = delete; }; }\n",
            2,
        ),
        (
            "another templated class",
            "namespace n { template <class T> struct Del2 { friend void del_f(int) = delete; T x{}; }; }\nn::Del<int> d;\n",
            2,
        ),
    ] {
        check_keys(case, &format!("{del}{later}"), &[("del_f", n)]);
    }
}

/// WP-5134 review N5: a deleted friend function of a templated class is a
/// definition, so a later namespace declaration declares another function
/// (callable, and deletable again) until a specialization's friend
/// redeclares it, which is "deleted definition must be first declaration".
#[test]
fn a_deleted_pattern_friend_does_not_delete_the_namespace_function() {
    let del = "namespace n { template <class T> struct Del { friend void del_f(int) = delete; T x{}; }; }\n";
    for compat in [19, 22] {
        for later in [
            "namespace n { void del_f(int) = delete; }\n",
            "namespace n { void del_f(int); }\nvoid g() { n::del_f(1); }\n",
        ] {
            let errs = errors(&format!("{del}{later}"), compat);
            assert!(errs.is_empty(), "compat {compat}: {later}: {errs:?}");
        }
        let errs =
            errors(&format!("{del}namespace n {{ void del_f(int); }}\nn::Del<int> d;\n"), compat);
        assert!(
            errs.iter().any(|e| e.contains("deleted definition must be first declaration")),
            "compat {compat}: {errs:?}"
        );
    }
}

/// The invariant of spec/ast.md §4.4 over the module-level sources of this
/// file and every shape (`assert_chains_untouched`, which `unit` runs on
/// every unit the other tests compile too): no declaration outside the
/// patterns reaches a friend of a templated class's pattern through its
/// chain, so `first`, `prev`, `latest` and `definition` of those
/// declarations are what they are without the friends.
#[test]
fn no_chain_outside_the_patterns_reaches_a_pattern_friend() {
    let shapes =
        [CONTEXTS, APART, FRIEND_TO_FRIEND, NON_TEMPLATED, INSTANTIATION_ORDER, DEFINITIONS];
    let mut sources: Vec<(String, String)> =
        [("REPRO", REPRO), ("FORMS", FORMS), ("OFF_CHAIN", OFF_CHAIN), ("LATER", LATER)]
            .iter()
            .map(|&(n, s)| (n.to_owned(), s.to_owned()))
            .collect();
    for (case, _, _, src) in shapes.iter().flat_map(|s| s.iter()) {
        sources.push(((*case).to_owned(), shape_src(src)));
    }
    let mut keyed = 0;
    for (case, src) in &sources {
        for compat in [19, 22] {
            let u = unit(src, compat);
            assert_chains_untouched(&u.ast, &format!("{case} compat {compat}"));
            keyed +=
                u.ast.decls.ids().filter(|&d| u.ast.pattern_friend_declared(d).is_some()).count();
        }
    }
    // The sources do key entities: the invariant is not checked vacuously.
    assert!(keyed > 50, "{keyed} keying friends");
}

/// `[temp.friend]/1`, `[dcl.meaning]/1` (WP-5193): unqualified, `n::`-qualified,
/// and `::n::`-qualified pattern friend spellings naming an existing namespace
/// function template or non-template function must report one identical entity
/// (`first`, `entity_key`, and `FriendEntity::Redeclares`) whether the class
/// template is instantiated 0, 1, or 2 times.
#[test]
fn qualified_pattern_friend_matches_unqualified_entity_identity() {
    let spellings = [
        ("unqualified", "template <class U> friend int f(U);", "friend int g(int);"),
        ("n_qualified", "template <class U> friend int n::f(U);", "friend int n::g(int);"),
        ("global_qualified", "template <class U> friend int ::n::f(U);", "friend int ::n::g(int);"),
    ];
    let insts = [
        ("inst0", "", 0usize),
        ("inst1", "S<int> s1;", 1),
        ("inst2", "S<int> s1; S<double> s2;", 2),
    ];
    for compat in [19, 22] {
        for (inst_label, inst_tail, expected_inst) in insts {
            let mut baseline_template: Option<(bool, bool)> = None;
            for (spell_label, ft_friend, fn_friend) in spellings {
                let src = format!(
                    "namespace n {{\n\
                       template <class T> int f(T);\n\
                       int g(int);\n\
                       template <class T> struct S {{\n\
                         {ft_friend}\n\
                         {fn_friend}\n\
                       }};\n\
                       {inst_tail}\n\
                     }}\n"
                );
                let ctx = format!("compat {compat} {inst_label} {spell_label}");
                let sig = assert_qualified_spelling_parity(&src, compat, expected_inst, &ctx);
                match baseline_template {
                    None => baseline_template = Some(sig),
                    Some(b) => assert_eq!(sig, b, "{ctx}: parity with unqualified"),
                }
            }
        }
    }
}

fn assert_qualified_spelling_parity(
    src: &str,
    compat: u32,
    expected_inst: usize,
    ctx: &str,
) -> (bool, bool) {
    let u = unit(src, compat);
    assert_eq!(keys(&u, "f").len(), 1, "{ctx}: f keys: {:?}", decls_named(&u, "f"));
    assert_eq!(keys(&u, "g").len(), 1, "{ctx}: g keys: {:?}", decls_named(&u, "g"));
    let find_decl = |kind: DeclKind, sym: &str| {
        u.ast
            .decls
            .ids()
            .find(|&d| {
                u.ast.decls.get(d).kind() == kind
                    && written(&u.ast, d)
                    && !in_pattern(&u, d)
                    && name_of(&u.ast, d) == sym
            })
            .unwrap_or_else(|| panic!("{ctx}: missing {sym}"))
    };
    let first_f = find_decl(DeclKind::FunctionTemplate, "f");
    let first_g = find_decl(DeclKind::Function, "g");
    let (mut pat_f, mut pat_g, mut inst_f, mut inst_g) = (0, 0, 0, 0);
    let mut pat_sig = None;
    for fd in u.ast.decls.ids().filter(|&d| u.ast.decls.get(d).kind() == DeclKind::Friend) {
        let FriendTarget::Decl(t) = u.ast.decls.friend_target(fd) else {
            panic!("{ctx}: expected FriendTarget::Decl");
        };
        let is_pat = written(&u.ast, fd);
        match name_of(&u.ast, t).as_str() {
            "f" => {
                assert_eq!(u.ast.first(t), first_f, "{ctx}: f first");
                assert_eq!(u.ast.entity_key(t), first_f, "{ctx}: f entity_key");
                assert_eq!(u.ast.friend_entity(fd), FriendEntity::Redeclares(first_f), "{ctx}: f");
                if is_pat {
                    assert!(u.ast.is_pattern_friend_link(t), "{ctx}: pattern f must link");
                    pat_sig = Some((true, true));
                    pat_f += 1;
                } else {
                    inst_f += 1;
                }
            }
            "g" => {
                assert_eq!(u.ast.first(t), first_g, "{ctx}: g first");
                assert_eq!(u.ast.entity_key(t), first_g, "{ctx}: g entity_key");
                assert_eq!(u.ast.friend_entity(fd), FriendEntity::Redeclares(first_g), "{ctx}: g");
                if is_pat {
                    pat_g += 1;
                } else {
                    inst_g += 1;
                }
            }
            _ => {}
        }
    }
    assert_eq!((pat_f, pat_g, inst_f, inst_g), (1, 1, expected_inst, expected_inst), "{ctx}");
    pat_sig.expect("pattern f")
}

fn qname_of(ast: &Ast, d: DeclId) -> String {
    let mut s = String::new();
    AstNames::new(ast).write_decl_name(d, true, &mut s);
    s
}

fn friends_in_record(u: &Unit, rec_name: &str, ctx: &str) -> Vec<DeclId> {
    let rec = u
        .ast
        .decls
        .ids()
        .find(|&d| {
            u.ast.decls.get(d).kind() == DeclKind::CXXRecord
                && u.ast.definition(d) == Some(d)
                && qname_of(&u.ast, d) == rec_name
        })
        .unwrap_or_else(|| panic!("{ctx}: missing record {rec_name}"));
    u.ast.decls.members(rec).filter(|&d| u.ast.decls.get(d).kind() == DeclKind::Friend).collect()
}

const QUALIFIED_EDGE_CASES_SRC: &str = "\
namespace n {
  int ov(int);
  template <class U> int ov(U);
  template <class U, class V> int ov(U, V);
  inline namespace v1 {
    template <class U> int inf(U);
    int ing(int);
  }
  inline namespace v2 {
    template <class U> int enc_in(U);
  }
  template <class U> int enc_in(U);
  struct HiddenOwner { template <class U> friend int hft(U); };
  struct Host { template <class U> int mem(U); };
  template <class T> struct S {
    template <class U> friend int n::ov(U);
    friend int n::ov(int);
    template <class U> friend int n::inf(U);
    template <class U> friend int ::n::inf(U);
    friend int n::ing(int);
    friend int ::n::ing(int);
    template <class U> friend int n::enc_in(U);
    template <class U> friend int n::hft(U);
    template <class U> friend int Host::mem(U);
    friend int n::ov<>(int);
    friend int ::n::ov<int>(int);
    friend int n::ov<>(T);
    friend int n::ov<T>(T);
    template <class U> friend int fresh_t(U);
    friend int fresh_f(int);
    friend void T::dep_m();
    template <class U> friend int n::ov(T, U);
    friend int n::ov(T);
  };
  struct Outer { template <class T> struct Inner {
    template <class U> friend int n::ov(U);
    template <class U> friend int ::n::ov(U);
  }; };
  template <class T> struct OuterT { struct Inner {
    template <class U> friend int n::ov(U);
    template <class U> friend int ::n::ov(U);
  }; };
  template <class T> struct Box { template <class U> int bx(U); };
  template <class T> struct DepBox { template <class U> friend int Box<T>::bx(U); };
}
";

/// `[temp.friend]/1`, `[dcl.meaning]/1` (WP-5193): overload sets, inline
/// namespaces, enclosing+inline, nested classes, non-dependent class member
/// templates, hidden friend targets, template-id specializations, hidden
/// friends, and dependent qualified friends.
#[test]
fn qualified_pattern_friend_edge_cases() {
    for compat in [19, 22] {
        let u = unit(QUALIFIED_EDGE_CASES_SRC, compat);
        let ctx = format!("compat {compat}");
        let find_ns = |kind: DeclKind, suffix: &str, pred: &dyn Fn(&Ast, DeclId) -> bool| {
            u.ast
                .decls
                .ids()
                .find(|&d| {
                    u.ast.decls.get(d).kind() == kind
                        && written(&u.ast, d)
                        && !in_pattern(&u, d)
                        && qname_of(&u.ast, d).ends_with(suffix)
                        && pred(&u.ast, d)
                })
                .unwrap_or_else(|| panic!("{ctx}: missing {suffix}"))
        };
        let ov_fn = find_ns(DeclKind::Function, "::ov", &|_, _| true);
        let ov_1 = find_ns(DeclKind::FunctionTemplate, "::ov", &|ast, d| {
            ast.lists.len(ast.templates.param_list(ast.template_info(d).unwrap().params).params)
                == 1
        });
        let inf = find_ns(DeclKind::FunctionTemplate, "::inf", &|_, _| true);
        let ing = find_ns(DeclKind::Function, "::ing", &|_, _| true);
        let enc_in_first = find_ns(DeclKind::FunctionTemplate, "::enc_in", &|_, _| true);
        let hft = u
            .ast
            .decls
            .ids()
            .find(|&d| {
                u.ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && qname_of(&u.ast, d).ends_with("::hft")
                    && !u.ast.is_pattern_friend_link(d)
            })
            .expect("hidden hft");
        let host_mem = find_ns(DeclKind::FunctionTemplate, "Host::mem", &|_, _| true);
        let s_friends = friends_in_record(&u, "n::S", &ctx);
        assert_eq!(s_friends.len(), 18, "{ctx}");
        let expected = [ov_1, ov_fn, inf, inf, ing, ing, enc_in_first, hft, host_mem];
        for (idx, want) in expected.into_iter().enumerate() {
            assert_eq!(
                u.ast.friend_entity(s_friends[idx]),
                FriendEntity::Redeclares(want),
                "{ctx} #{idx}"
            );
        }
        for idx in [9, 10] {
            assert!(
                matches!(u.ast.friend_entity(s_friends[idx]), FriendEntity::Redeclares(_)),
                "{ctx} #{idx}"
            );
        }
        for idx in [11, 12, 15, 16, 17] {
            assert!(
                matches!(
                    u.ast.friend_entity(s_friends[idx]),
                    FriendEntity::NamedPerSpecialization(_)
                ),
                "{ctx} #{idx}"
            );
            if let FriendTarget::Decl(t) = u.ast.decls.friend_target(s_friends[idx]) {
                assert!(!u.ast.is_pattern_friend_link(t), "{ctx} #{idx}");
            }
        }
        for idx in [13, 14] {
            assert!(
                matches!(u.ast.friend_entity(s_friends[idx]), FriendEntity::NewFriendOnly(_)),
                "{ctx} #{idx}"
            );
        }
        for rec_name in ["n::Outer::Inner", "n::OuterT::Inner"] {
            let fs = friends_in_record(&u, rec_name, &ctx);
            assert_eq!(fs.len(), 2, "{ctx}: {rec_name}");
            for f in fs {
                assert_eq!(
                    u.ast.friend_entity(f),
                    FriendEntity::Redeclares(ov_1),
                    "{ctx}: {rec_name}"
                );
            }
        }
        let db = friends_in_record(&u, "n::DepBox", &ctx);
        assert_eq!(db.len(), 1, "{ctx}");
        assert!(
            matches!(u.ast.friend_entity(db[0]), FriendEntity::NamedPerSpecialization(_)),
            "{ctx}"
        );
    }
}

/// `[temp.friend]/1`, `[dcl.meaning]/1` (WP-5193): sibling inline namespace
/// ambiguity and undeclared qualified friend names must not link or invent targets.
#[test]
fn qualified_pattern_friend_ambiguity_and_undeclared_stay_unlinked() {
    let amb_src = "\
namespace n {
  inline namespace a { template <class U> int amb(U); }
  inline namespace b { template <class U> int amb(U); }
  template <class T> struct S {
    template <class U> friend int n::amb(U);
  };
}
";
    for compat in [19, 22] {
        let u = unit(amb_src, compat);
        let fd = u
            .ast
            .decls
            .ids()
            .find(|&d| u.ast.decls.get(d).kind() == DeclKind::Friend)
            .expect("friend");
        let FriendTarget::Decl(t) = u.ast.decls.friend_target(fd) else { panic!("decl") };
        assert!(
            !u.ast.is_pattern_friend_link(t),
            "compat {compat}: ambiguous sibling must not link"
        );
        assert!(matches!(u.ast.friend_entity(fd), FriendEntity::NamedPerSpecialization(_)));
    }
    let before_src = "\
namespace n {
  template <class T> struct S {
    template <class U> friend int n::late_f(U);
  };
  template <class U> int late_f(U);
}
";
    for compat in [19, 22] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", before_src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let dopts = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
        let engine = DiagEngine::new(&sm, &dopts, sink.clone());
        let opts = ParseOptions { clang_compat: compat, ..ParseOptions::default() };
        let ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
        let errs: Vec<String> = sink
            .take()
            .iter()
            .filter(|d| d.level >= Level::Error)
            .map(|d| d.message.clone())
            .collect();
        assert!(!errs.is_empty(), "compat {compat}: undeclared qualified friend must diagnose");
        let late_f = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && name_of(&ast, d) == "late_f"
                    && ast
                        .decls
                        .lexical_ctx(d)
                        .is_none_or(|c| ast.decls.get(c).kind() != DeclKind::CXXRecord)
            })
            .expect("later late_f");
        for fd in ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend) {
            if let FriendTarget::Decl(t) = ast.decls.friend_target(fd) {
                assert!(!ast.is_pattern_friend_link(t), "compat {compat}: must not invent link");
                assert_ne!(
                    ast.entity_key(t),
                    ast.entity_key(late_f),
                    "compat {compat}: must not join later decl"
                );
            }
        }
    }
}

/// `[temp.friend]/1`, `[dcl.meaning]/1` (WP-5193): friend function templates
/// whose nested template template parameter head carries a `requires`-clause or
/// constrained template parameter must link pattern and every specialization
/// identically across unqualified, `n::`-qualified, and `::n::`-qualified
/// spellings (0, 1, and 2 instantiations) with zero orphaned expressions.
#[test]
fn nested_ttp_head_constraint_friend_parity() {
    let heads = [
        ("ttp_requires", "template <template <class W> requires C<W> class TT>"),
        ("ttp_concept", "template <template <C W> class TT>"),
    ];
    let spellings = [("unqual", "f()"), ("n_qual", "n::f()"), ("global_qual", "::n::f()")];
    let insts = [
        ("inst0", "", 0usize),
        ("inst1", "S<int> s1;", 1),
        ("inst2", "S<int> s1; S<double> s2;", 2),
    ];
    for compat in [19, 22] {
        for (head_label, head) in heads {
            for (inst_label, inst_tail, expected_inst) in insts {
                for (spell_label, call) in spellings {
                    let src = format!(
                        "template <class X> concept C = sizeof(X) > 1;\n\
                         namespace n {{\n\
                           {head} int f();\n\
                           template <class T> struct S {{\n\
                             {head} friend int {call};\n\
                           }};\n\
                           {inst_tail}\n\
                         }}\n"
                    );
                    let u = unit(&src, compat);
                    let ctx = format!("compat {compat} {head_label} {inst_label} {spell_label}");
                    assert!(
                        u.ast.unreachable_exprs().is_empty(),
                        "{ctx}: orphans: {:?}",
                        u.ast.unreachable_exprs()
                    );
                    assert_eq!(keys(&u, "f").len(), 1, "{ctx}: {:?}", decls_named(&u, "f"));
                    let ns_f = u
                        .ast
                        .decls
                        .ids()
                        .find(|&d| {
                            u.ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                                && written(&u.ast, d)
                                && !in_pattern(&u, d)
                                && name_of(&u.ast, d) == "f"
                        })
                        .unwrap_or_else(|| panic!("{ctx}: missing namespace f"));
                    let (mut pat_seen, mut inst_seen) = (0, 0);
                    for fd in
                        u.ast.decls.ids().filter(|&d| u.ast.decls.get(d).kind() == DeclKind::Friend)
                    {
                        let FriendTarget::Decl(t) = u.ast.decls.friend_target(fd) else {
                            panic!("{ctx}: expected FriendTarget::Decl");
                        };
                        assert_eq!(u.ast.first(t), ns_f, "{ctx}: first");
                        assert_eq!(u.ast.entity_key(t), ns_f, "{ctx}: entity_key");
                        assert_eq!(
                            u.ast.friend_entity(fd),
                            FriendEntity::Redeclares(ns_f),
                            "{ctx}: friend_entity"
                        );
                        if written(&u.ast, fd) {
                            assert!(u.ast.is_pattern_friend_link(t), "{ctx}: pattern link");
                            pat_seen += 1;
                        } else {
                            inst_seen += 1;
                        }
                    }
                    assert_eq!((pat_seen, inst_seen), (1, expected_inst), "{ctx}");
                }
            }
        }
    }
}

/// `[temp.friend]/1`, `[temp.friend]/4`, `[dcl.meaning]/1` (WP-5193):
/// dependent non-template friend functions (`friend int g(T);`, `n::g(T)`,
/// `::n::g(T)`) must all answer `FriendEntity::NamedPerSpecialization(None)` on
/// the pattern and `FriendEntity::Redeclares` on each specialization across 0,
/// 1, and 2 instantiations.
#[test]
fn dependent_non_template_friend_spelling_parity() {
    let spellings = [("unqual", "g(T)"), ("n_qual", "n::g(T)"), ("global_qual", "::n::g(T)")];
    let insts = [
        ("inst0", "", 0usize),
        ("inst1", "S<int> s1;", 1),
        ("inst2", "S<int> s1; S<double> s2;", 2),
    ];
    for compat in [19, 22] {
        for (inst_label, inst_tail, expected_inst) in insts {
            for (spell_label, call) in spellings {
                let src = format!(
                    "namespace n {{\n\
                       int g(int);\n\
                       int g(double);\n\
                       template <class T> struct S {{\n\
                         friend int {call};\n\
                       }};\n\
                       {inst_tail}\n\
                     }}\n"
                );
                let u = unit(&src, compat);
                let ctx = format!("compat {compat} {inst_label} {spell_label}");
                let ns_gs: Vec<DeclId> = u
                    .ast
                    .decls
                    .ids()
                    .filter(|&d| {
                        u.ast.decls.get(d).kind() == DeclKind::Function
                            && u.ast.decls.get(d).misc().friend() == FriendKind::None
                            && written(&u.ast, d)
                            && name_of(&u.ast, d) == "g"
                    })
                    .collect();
                assert_eq!(ns_gs.len(), 2, "{ctx}");
                let (mut pat_seen, mut inst_targets) = (0, Vec::new());
                for fd in
                    u.ast.decls.ids().filter(|&d| u.ast.decls.get(d).kind() == DeclKind::Friend)
                {
                    let FriendTarget::Decl(t) = u.ast.decls.friend_target(fd) else {
                        panic!("{ctx}: expected FriendTarget::Decl");
                    };
                    if written(&u.ast, fd) {
                        assert_eq!(u.ast.first(t), t, "{ctx}: pattern first");
                        assert_eq!(u.ast.entity_key(t), t, "{ctx}: pattern key");
                        assert_eq!(
                            u.ast.friend_entity(fd),
                            FriendEntity::NamedPerSpecialization(None),
                            "{ctx}: pattern friend_entity"
                        );
                        pat_seen += 1;
                    } else {
                        let FriendEntity::Redeclares(target) = u.ast.friend_entity(fd) else {
                            panic!(
                                "{ctx}: inst expected Redeclares, got {:?}",
                                u.ast.friend_entity(fd)
                            );
                        };
                        inst_targets.push(target);
                    }
                }
                assert_eq!(pat_seen, 1, "{ctx}");
                assert_eq!(inst_targets, ns_gs[..expected_inst], "{ctx}");
            }
        }
    }
}

/// `[temp.friend]/1`, `[dcl.meaning]/1`, `[temp.over.link]/5` (WP-5193): a
/// friend function template whose trailing `requires`-clause names its own
/// function parameter (`requires (sizeof(u) > 0)` or `requires requires { u + u; }`)
/// must redeclare the matching namespace template both on the pattern and in
/// every specialization across `f`, `n::f`, and `::n::f` (0/1/2 instantiations,
/// compat 19 & 22), with no ambiguous ADL call and zero orphaned expressions.
#[test]
fn trailing_requires_naming_own_param_friend_parity() {
    let clauses = [
        ("sizeof_u", "requires (sizeof(u) > 0)", false),
        ("requires_u_plus_u", "requires requires { u + u; }", true),
    ];
    let spellings = [("unqual", "f"), ("n_qual", "n::f"), ("global_qual", "::n::f")];
    let insts = [
        ("inst0", "", 0usize, true),
        ("inst1_decl", "S<int> s1;", 1, true),
        ("inst2_decl", "S<int> s1; S<char> s2;", 2, true),
        ("inst1_call", "S<int> s1; int use() { return f(s1); }", 1, false),
        ("inst2_call", "S<int> s1; S<char> s2; int use() { return f(s1) + f(s2); }", 2, false),
    ];
    for compat in [19, 22] {
        for (clause_label, clause, need_plus) in clauses {
            let plus = if need_plus { "int operator+(const S&) const;" } else { "" };
            for (inst_label, inst_tail, expected_inst, check_orphans) in insts {
                for (spell_label, callee) in spellings {
                    let src = format!(
                        "namespace n {{\n\
                           template <class U> int f(U u) {clause};\n\
                           template <class T> struct S {{\n\
                             {plus}\n\
                             template <class U> friend int {callee}(U u) {clause};\n\
                           }};\n\
                           {inst_tail}\n\
                         }}\n"
                    );
                    let u = unit(&src, compat);
                    let ctx = format!("compat {compat} {clause_label} {inst_label} {spell_label}");
                    if check_orphans {
                        assert!(
                            u.ast.unreachable_exprs().is_empty(),
                            "{ctx}: orphans: {:?}",
                            u.ast.unreachable_exprs()
                        );
                    }
                    assert_eq!(keys(&u, "f").len(), 1, "{ctx}: {:?}", decls_named(&u, "f"));
                    let ns_f = u
                        .ast
                        .decls
                        .ids()
                        .find(|&d| {
                            u.ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                                && u.ast.decls.get(d).misc().friend() == FriendKind::None
                                && written(&u.ast, d)
                                && name_of(&u.ast, d) == "f"
                        })
                        .unwrap_or_else(|| panic!("{ctx}: missing namespace f"));
                    let (mut pat_seen, mut inst_seen) = (0, 0);
                    for fd in
                        u.ast.decls.ids().filter(|&d| u.ast.decls.get(d).kind() == DeclKind::Friend)
                    {
                        let FriendTarget::Decl(t) = u.ast.decls.friend_target(fd) else {
                            panic!("{ctx}: expected FriendTarget::Decl");
                        };
                        assert_eq!(u.ast.first(t), ns_f, "{ctx}: first");
                        assert_eq!(u.ast.entity_key(t), ns_f, "{ctx}: entity_key");
                        assert_eq!(
                            u.ast.friend_entity(fd),
                            FriendEntity::Redeclares(ns_f),
                            "{ctx}: friend_entity"
                        );
                        if written(&u.ast, fd) {
                            assert!(u.ast.is_pattern_friend_link(t), "{ctx}: pattern link");
                            pat_seen += 1;
                        } else {
                            inst_seen += 1;
                        }
                    }
                    assert_eq!((pat_seen, inst_seen), (1, expected_inst), "{ctx}");
                }
            }
        }
    }
}

/// `[temp.friend]/1`, `[temp.over.link]/5` (WP-5193): trailing `requires`
/// naming function parameters diagnoses redefinition when both namespace and
/// friend define the template, matches renamed / `const`-qualified /
/// multi-parameter / enclosing-dependent parameters, and rejects swapped
/// parameter indices.
#[test]
fn trailing_requires_naming_own_param_redef_and_variants() {
    for compat in [19, 22] {
        // Unqualified friend redefinition diagnosed on S<int>; qualified friend
        // definition also diagnosed as ill-formed.
        let redef_src = "\
namespace n {
  template <class U> int f(U u) requires requires { u + u; } { return 1; }
  template <class T> struct S {
    template <class U> friend int f(U u) requires requires { u + u; } { return 0; }
  };
  S<int> s1;
}
";
        let errs = errors(redef_src, compat);
        assert!(
            errs.iter().any(|e| e.contains("redefinition of 'f'")),
            "compat {compat}: expected redefinition diagnostic, got {errs:?}"
        );
        for callee in ["n::f", "::n::f"] {
            let qsrc = format!(
                "namespace n {{\n\
                   template <class U> int f(U u) requires requires {{ u + u; }} {{ return 1; }}\n\
                   template <class T> struct S {{\n\
                     template <class U> friend int {callee}(U u) requires requires {{ u + u; }} {{ return 0; }}\n\
                   }};\n\
                   S<int> s1;\n\
                 }}\n"
            );
            assert!(!errors(&qsrc, compat).is_empty(), "compat {compat} {callee}: expected error");
        }
        // Renamed parameter, const-qualified parameter, multi-parameter, and
        // enclosing-dependent parameter all match with zero orphans.
        let positive = "\
namespace n {
  template <class U> int ren(U a) requires (sizeof(a) > 0);
  template <class U> int cvp(const U u) requires (sizeof(u) > 0);
  template <class U> int mul(U a, int b) requires (sizeof(a) > sizeof(b));
  template <class U> int enc(int x, U y) requires (sizeof(y) > 0);
  template <class T> struct S {
    template <class U> friend int ren(U b) requires (sizeof(b) > 0);
    template <class U> friend int n::ren(U c) requires (sizeof(c) > 0);
    template <class U> friend int ::n::cvp(const U w) requires (sizeof(w) > 0);
    template <class U> friend int n::mul(U x, int y) requires (sizeof(x) > sizeof(y));
    template <class U> friend int enc(T x, U y) requires (sizeof(y) > 0);
  };
  S<int> s1;
  S<char> s2;
}
";
        let u = unit(positive, compat);
        assert!(u.ast.unreachable_exprs().is_empty(), "compat {compat}: positive orphans");
        for sym in ["ren", "cvp", "mul"] {
            assert_eq!(keys(&u, sym).len(), 1, "compat {compat} {sym}: {:?}", decls_named(&u, sym));
        }
        let ns_enc = u
            .ast
            .decls
            .ids()
            .find(|&d| {
                u.ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && u.ast.decls.get(d).misc().friend() == FriendKind::None
                    && written(&u.ast, d)
                    && name_of(&u.ast, d) == "enc"
            })
            .expect("ns enc");
        let inst_enc_redecl = u.ast.decls.ids().any(|d| {
            u.ast.decls.get(d).kind() == DeclKind::Friend
                && !written(&u.ast, d)
                && u.ast.friend_entity(d) == FriendEntity::Redeclares(ns_enc)
        });
        assert!(inst_enc_redecl, "compat {compat}: S<int>'s enc must redeclare n::enc");
        // Negative twin: swapped parameter indices must NOT match `n::mul`.
        let negative = "\
namespace n {
  template <class U> int mul(U a, int b) requires (sizeof(a) > sizeof(b));
  template <class T> struct S {
    template <class U> friend int mul(U x, int y) requires (sizeof(y) > sizeof(x));
  };
  S<int> s1;
}
";
        let un = unit(negative, compat);
        assert!(un.ast.unreachable_exprs().is_empty(), "compat {compat}: negative orphans");
        assert_eq!(
            keys(&un, "mul").len(),
            2,
            "compat {compat}: swapped indices must stay distinct"
        );
    }
}
