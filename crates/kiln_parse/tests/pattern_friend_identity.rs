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
/// ([temp.friend]/1). In a templated class the friend stays off the chain of
/// the later declaration, which keeps no previous declaration: lookup,
/// instantiation and codegen read that chain as before
/// (`Ast::link_after_pattern_friend`). In a non-template class the later
/// declaration links to the friend, its previous declaration.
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
            assert_eq!((u.ast.first(l), u.ast.prev(l)), (d, None), "{ctx}");
            assert_eq!(u.ast.pattern_friend_first(l), Some(d), "{ctx}");
            assert_eq!(u.ast.pattern_friend_first(d), None, "{ctx}");
            // `C<int>`'s friend, instantiated after `l`, redeclares `l`.
            let chain: Vec<DeclId> = u.ast.redecls_of(l).collect();
            assert_eq!(u.ast.redecls_of(d).collect::<Vec<_>>(), chain, "{ctx}");
            assert_eq!((chain.len(), chain.last()), (2, Some(&l)), "{ctx}");
            assert_eq!(u.ast.prev(chain[0]), Some(l), "{ctx}");
            assert!(u.ast.is_pattern_friend_link(d) && !u.ast.is_pattern_friend_link(l), "{ctx}");
            assert_eq!(u.ast.definition(pattern(&u, d)), u.ast.definition(pattern(&u, l)), "{ctx}");
        }
        // A class keeps the type of its namespace declaration.
        let (fr, ns) = (decl_at(&u, "Fresh", "7:62"), decl_at(&u, "Fresh", "8:26"));
        let ty = u.ast.decls.get(pattern(&u, ns)).ty();
        assert!(ty.is_some(), "compat {compat}");
        assert_eq!(u.ast.decls.get(pattern(&u, fr)).ty(), ty, "compat {compat}");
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
/// of different class templates (the second joins the first), and a
/// declaration in a linkage specification (`extern "C++"`), also when a
/// friend definition of the function comes first (`dd`). Not
/// linked: a friend definition, which keeps a first declaration of its own
/// (as when it redeclares, `a_pattern_friend_definition_keeps_its_own_first_declaration`),
/// a declaration of another function (`other(long)`, and the function
/// template `late` of line 8), and a function template (`gfresh`): its
/// specializations are made from its first declaration's pattern, which,
/// a friend's, would be a level deeper than the namespace template's.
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
            assert_eq!((u.ast.first(chain[1]), u.ast.prev(chain[1])), (f, None), "{ctx}");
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
        assert!(u.ast.is_pattern_friend_link(t1) && u.ast.is_pattern_friend_link(t2));
        let (n1, n2) = (decl_at(&u, "two", "15:6"), decl_at(&u, "two", "16:6"));
        assert_eq!(u.ast.redecls_of(t1).collect::<Vec<_>>(), [n2, n1], "compat {compat}");
        assert_eq!(u.ast.definition(t1), Some(n2), "compat {compat}");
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
        assert_eq!(u.ast.definition(f), Some(def), "compat {compat}");
        assert_eq!(friend_kind(&u, f), FriendKind::Undeclared, "compat {compat}");
        assert!(!u.ast.redecls_of(def).any(|x| x == f), "compat {compat}");
    }
}
