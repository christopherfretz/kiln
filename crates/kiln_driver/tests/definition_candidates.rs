//! Compare definition-time candidates from separate parses ([temp.dep.candidate],
//! [temp.over.link], [namespace.qual], [dcl.link]). No call is instantiated.

#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_ast::written_refs::RefLookup;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    DefinitionCandidates, NamespaceRename, decl_identity_key, definition_candidate_row,
    definition_candidates,
};
use kiln_source::Span;
use scratch::scratch;

const RENAME: NamespaceRename<'_> = NamespaceRename { from: &["legacy"], to: &["mason_tools"] };

fn parse<T: Send>(path: &Path, compat: u8, check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send) -> T {
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?} in {}", report.first_error, path.display());
    report.value.unwrap()
}

fn at(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    suffix: &str,
    name: &str,
    rename: Option<NamespaceRename<'_>>,
) -> DefinitionCandidates {
    let offset = source.find(suffix).unwrap() + suffix.find(name).unwrap();
    let f = fe.main_file.unwrap();
    let range =
        Span { lo: fe.sm.loc(f, offset as u32), hi: fe.sm.loc(f, (offset + name.len()) as u32) };
    let id = definition_candidate_row(fe.ast, range).unwrap().unwrap();
    definition_candidates(fe.ast, fe.sm, id, rename).unwrap()
}

type CandidateKeys = (Box<[u8]>, Box<[u8]>);

fn closed(answer: DefinitionCandidates) -> Vec<CandidateKeys> {
    let DefinitionCandidates::Closed(candidates) = answer else { panic!("{answer:?}") };
    let mut keys: Vec<_> = candidates
        .into_iter()
        .map(|c| {
            assert_eq!(c.how, RefLookup::Qualified);
            (c.decl_key, c.found_key)
        })
        .collect();
    keys.sort_unstable();
    assert!(keys.windows(2).all(|w| w[0] != w[1]));
    keys
}

fn lookup(ast: &Ast, scope: DeclId, name: &str) -> DeclId {
    let name = DeclName::ident(ast.symbols().intern(name));
    ast.lookup_local(scope, name).single().unwrap()
}

#[test]
fn separate_images_compare_qualified_candidates_and_using_origins() {
    let dir = scratch("candidate-images");
    let pre = dir.join("pre.cpp");
    let post = dir.join("post.cpp");
    let before = "namespace legacy {
  inline namespace v1 {
    struct Tagged {};
    template<class T> int sort(T);
    template<class T> long sort(T);
    template<class T> int sort(T, Tagged);
    void one(int);
  }
}
namespace via { using legacy::sort; }
template<class T> void probe(T t) {
  legacy::sort(t);
  via::sort(t);
  legacy::one(t);
}
";
    std::fs::write(&pre, before).unwrap();
    for compat in [19, 22] {
        let read = |path: &Path, source: &str, rename| {
            parse(path, compat, |fe| {
                let direct = closed(at(fe, source, "::sort(t);\n  via", "sort", rename));
                let via = closed(at(fe, source, "via::sort(t);", "sort", rename));
                assert!(direct.iter().all(|(decl, found)| decl == found));
                assert!(via.iter().all(|(decl, found)| decl != found));
                let one = at(fe, source, "::one(t);", "one", rename);
                let DefinitionCandidates::Resolved(one) = one else { panic!("{one:?}") };
                assert_eq!(one.decl_key, one.found_key);
                (direct, via, one.decl_key)
            })
        };
        let expected = read(&pre, before, Some(RENAME));
        assert_eq!(expected.0.len(), 3);
        assert_eq!(expected.1.len(), 3);
        let after = before.replace("legacy", "mason_tools").replace("class T", "class U");
        let after = after.replace("sort(T", "sort(U").replace("probe(T", "probe(U");
        std::fs::write(&post, &after).unwrap();
        assert_eq!(read(&post, &after, None), expected);
        let after = after.replace("void one(int);", "void one(int);\n    int sort(int);");
        std::fs::write(&post, &after).unwrap();
        let added = read(&post, &after, None);
        assert_eq!((added.0.len(), added.1.len()), (4, 4));
        assert!(expected.0.iter().all(|key| added.0.contains(key)));
        assert!(expected.1.iter().all(|key| added.1.contains(key)));
        assert_eq!(added.2, expected.2);
    }
}

#[test]
fn rename_preserves_inline_namespace_components_unless_explicitly_mapped() {
    let dir = scratch("candidate-inline-namespace");
    let pre = dir.join("pre.cpp");
    let retained = dir.join("retained.cpp");
    let flattened = dir.join("flattened.cpp");
    let before = "namespace legacy { inline namespace v1 { template<class T> int sort(T); } }
template<class T> void probe(T t) { legacy::sort(t); }
";
    let with_inline = before.replace("legacy", "mason");
    let without_inline = "namespace mason { template<class T> int sort(T); }
template<class T> void probe(T t) { mason::sort(t); }
";
    std::fs::write(&pre, before).unwrap();
    std::fs::write(&retained, &with_inline).unwrap();
    std::fs::write(&flattened, without_inline).unwrap();

    let rename = NamespaceRename { from: &["legacy"], to: &["mason"] };
    let rename_inline = NamespaceRename { from: &["legacy", "v1"], to: &["mason"] };
    for compat in [19, 22] {
        let read = |path: &Path, source: &str, rename| {
            parse(path, compat, |fe| closed(at(fe, source, "::sort(t);", "sort", rename)))
        };
        let original = read(&pre, before, Some(rename));
        let kept = read(&retained, &with_inline, None);
        let flat = read(&flattened, without_inline, None);
        assert_eq!((original.len(), kept.len(), flat.len()), (1, 1, 1));
        assert_eq!(original, kept);
        assert_ne!(original, flat);
        assert_eq!(read(&pre, before, Some(rename_inline)), flat);
    }
}

#[test]
fn unknown_and_adl_calls_keep_their_distinct_answers() {
    let dir = scratch("candidate-open");
    let path = dir.join("calls.cpp");
    let src = "void f(int);
template<class T> void use(T t) {
  f(t);
  T::member(t);
}
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let adl = at(fe, src, "f(t);", "f", None);
            let DefinitionCandidates::Open(open) = adl else { panic!("{adl:?}") };
            assert!(open.adl);
            assert!(!open.dependent_base && !open.unresolved_using);
            assert_eq!(at(fe, src, "::member(t);", "member", None), DefinitionCandidates::None);
        });
    }
}

#[test]
fn template_arguments_and_linkage_remain_part_of_identity() {
    let dir = scratch("candidate-arguments");
    let pre = dir.join("pre.cpp");
    let post = dir.join("post.cpp");
    let before = "namespace legacy {
  inline namespace version {
    struct Tagged {};
    int action(int);
    template<class, int(*)(int)> struct Box {};
    void consume(Box<Tagged, &action>);
    template<class T> int identity(T);
    template<> int identity<int>(int);
    extern \"C\" void c_entry(int);
    void cpp_entry(int);
  }
}
namespace legacy2 { void outside(int); }
namespace untouched { void c_entry(int); }
";
    let after = before
        .replace("namespace legacy {", "namespace mason_tools {")
        .replace("extern \"C\" void c_entry(int);", "")
        .replace("namespace untouched { void c_entry(int); }", "extern \"C\" void c_entry(int);");
    std::fs::write(&pre, before).unwrap();
    std::fs::write(&post, &after).unwrap();
    for compat in [19, 22] {
        let read = |path: &Path, ns, rename| {
            parse(path, compat, |fe| {
                let ast = fe.ast;
                let version = lookup(ast, lookup(ast, ast.tu, ns), "version");
                let key = |d| decl_identity_key(ast, fe.sm, d, rename).unwrap();
                let mut overloads: Vec<_> = ast
                    .decls
                    .ids()
                    .filter(|&d| {
                        let n = ast.decls.get(d);
                        n.ctx().map(|p| ast.first(p)) == Some(version)
                            && n.name()
                                .as_ident()
                                .is_some_and(|s| ast.symbols().as_str(s) == "identity")
                            && (n.kind() == DeclKind::FunctionTemplate
                                || ast.spec_info(d).is_some())
                    })
                    .map(key)
                    .collect();
                overloads.sort_unstable();
                assert_eq!(overloads.len(), 2);
                assert_ne!(overloads[0], overloads[1]);
                let outside = lookup(ast, lookup(ast, ast.tu, "legacy2"), "outside");
                assert_eq!(key(outside), decl_identity_key(ast, fe.sm, outside, None).unwrap());
                let centry = if rename.is_some() { version } else { ast.tu };
                let centry = key(lookup(ast, centry, "c_entry"));
                if rename.is_some() {
                    let cpp = lookup(ast, lookup(ast, ast.tu, "untouched"), "c_entry");
                    assert_ne!(key(cpp), centry);
                }
                (key(lookup(ast, version, "consume")), overloads, centry)
            })
        };
        assert_eq!(read(&pre, "legacy", Some(RENAME)), read(&post, "mason_tools", None));
    }
}

#[test]
fn include_order_and_friend_anchor_do_not_change_identity() {
    let dir = scratch("candidate-friend-order");
    let pre = dir.join("left.cpp");
    let post = dir.join("right.cpp");
    std::fs::write(dir.join("a.h"), "namespace scope { void call(int); }\n").unwrap();
    std::fs::write(dir.join("b.h"), "namespace scope { void call(int value); }\n").unwrap();
    let before = "namespace scope { template<class T> struct Host { friend void call(int); }; }
#include \"a.h\"
#include \"b.h\"
";
    let after = "#include \"b.h\"
#include \"a.h\"
namespace scope { template<class T> struct Host { friend void call(int); }; }
";
    std::fs::write(&pre, before).unwrap();
    std::fs::write(&post, after).unwrap();
    for compat in [19, 22] {
        let read = |path: &Path| {
            parse(path, compat, |fe| {
                let ast = fe.ast;
                let scope = ast.first(lookup(ast, ast.tu, "scope"));
                let name = DeclName::ident(ast.symbols().intern("call"));
                let mut decls = ast.decls.ids().filter(|&d| {
                    let n = ast.decls.get(d);
                    n.kind() == DeclKind::Function
                        && n.name() == name
                        && ast.semantic_parent(d).map(|p| ast.first(p)) == Some(scope)
                });
                let first = decls.next().unwrap();
                let anchor = ast.entity_key(first);
                let key = |d| decl_identity_key(ast, fe.sm, d, None).unwrap();
                let expected = key(anchor);
                assert_eq!(key(first), expected);
                let decls: Vec<_> = decls.collect();
                assert!(decls.len() >= 2);
                for d in decls {
                    assert_eq!(ast.entity_key(d), anchor);
                    assert_eq!(key(d), expected);
                }
                expected
            })
        };
        assert_eq!(read(&pre), read(&post));
    }
}

#[test]
fn constrained_templates_and_different_lookup_origins_stay_distinct() {
    let dir = scratch("candidate-constraints");
    let path = dir.join("constraints.cpp");
    let src = "namespace legacy {
  template<class T> concept HasSize = (sizeof(T) > 1);
  template<class T> int sort(T) requires HasSize<T>;
  template<class T> int sort(T) requires (!HasSize<T>);
}
namespace forward1 { using legacy::sort; }
namespace forward2 { using legacy::sort; }
namespace mason_tools { void unreachable(); }
static void local_to_this_unit();
template<class T> void probe(T t) {
  forward1::sort(t);
  forward2::sort(t);
}
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let first = closed(at(fe, src, "forward1::sort(t)", "sort", None));
            let second = closed(at(fe, src, "forward2::sort(t)", "sort", None));
            assert_eq!((first.len(), second.len()), (2, 2));
            assert_ne!(first[0].0, first[1].0);
            assert!(first.iter().zip(&second).all(|(a, b)| a.0 == b.0 && a.1 != b.1));

            let ast = fe.ast;
            let blocked = lookup(ast, lookup(ast, ast.tu, "mason_tools"), "unreachable");
            assert!(decl_identity_key(ast, fe.sm, blocked, None).is_some());
            assert!(decl_identity_key(ast, fe.sm, blocked, Some(RENAME)).is_none());
            let local = lookup(ast, ast.tu, "local_to_this_unit");
            assert!(decl_identity_key(ast, fe.sm, local, None).is_none());
        });
    }
}

#[test]
fn repeated_using_declarations_keep_their_nominated_paths() {
    let dir = scratch("candidate-shadow-redeclaration");
    let path = dir.join("using.cpp");
    let src = "namespace source::inner { template<class T> int f(T); template<class T> int g(T); }
namespace a { using namespace source; }
namespace b { using namespace source; }
namespace via { using a::inner::f; }
template<class T> void p(T t) { via::f(t); }
namespace via { using b::inner::f; }
template<class T> void q(T t) { via::f(t); }
namespace first = source;
namespace second = source;
namespace via { using first::inner::g; }
template<class T> void r(T t) { via::g(t); }
namespace via { using second::inner::g; }
template<class T> void s(T t) { via::g(t); }
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (earlier, later, name) in [
                ("p(T t) { via::f", "q(T t) { via::f", "f"),
                ("r(T t) { via::g", "s(T t) { via::g", "g"),
            ] {
                let a = closed(at(fe, src, earlier, name, None));
                let b = closed(at(fe, src, later, name, None));
                assert_eq!((a.len(), b.len()), (1, 1));
                assert_eq!(a[0].0, b[0].0);
                assert_ne!(a[0].1, b[0].1);
            }
        });
    }
}

#[test]
fn namespace_friends_of_distinct_specializations_have_distinct_keys() {
    let dir = scratch("candidate-friend-specializations");
    let pre = dir.join("pre.cpp");
    let post = dir.join("post.cpp");
    let src = "namespace legacy {
  template<class T> concept Valid = sizeof(T) > 0;
  template<class T> struct C {
    friend void f(C) {}
    friend void constrained() requires Valid<T> {}
  };
  C<int> ci;
  C<long> cl;
}
void observe() { f(legacy::ci); f(legacy::cl); }
";
    std::fs::write(&pre, src).unwrap();
    std::fs::write(&post, src.replace("legacy", "mason_tools")).unwrap();
    for compat in [19, 22] {
        let read = |path: &Path, rename| {
            parse(path, compat, |fe| {
                let ast = fe.ast;
                ["f", "constrained"].map(|name| {
                    let name = DeclName::ident(ast.symbols().intern(name));
                    let mut keys: Vec<_> = ast
                        .decls
                        .ids()
                        .filter(|&d| {
                            ast.decls.get(d).kind() == DeclKind::Function
                                && ast.decls.get(d).name() == name
                                && ast.first(d) == d
                                && ast.member_spec_info(d).is_some()
                        })
                        .map(|d| decl_identity_key(ast, fe.sm, d, rename).unwrap())
                        .collect();
                    keys.sort_unstable();
                    assert_eq!(keys.len(), 2);
                    assert_ne!(keys[0], keys[1]);
                    keys
                })
            })
        };
        assert_eq!(read(&pre, Some(RENAME)), read(&post, None));
    }
}

#[test]
fn namespace_friends_keep_one_key_when_instantiation_changes_order() {
    let dir = scratch("candidate-instantiated-friend-order");
    let pre = dir.join("declaration-first.cpp");
    let post = dir.join("instantiation-first.cpp");
    std::fs::write(
        dir.join("declarations.h"),
        "namespace n {\n\
           template<class T> struct C;\n\
           void f(C<int>);\n\
           template<class U> void g(C<int>, U);\n\
         }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("instantiation.h"),
        "namespace n {\n\
           template<class T> struct C {\n\
             friend void f(C) {}\n\
             template<class U> friend void g(C, U) {}\n\
           };\n\
           C<int> instance;\n\
         }\n",
    )
    .unwrap();
    std::fs::write(&pre, "#include \"declarations.h\"\n#include \"instantiation.h\"\n").unwrap();
    std::fs::write(&post, "#include \"instantiation.h\"\n#include \"declarations.h\"\n").unwrap();
    for compat in [19, 22] {
        let read = |path: &Path| {
            parse(path, compat, |fe| {
                let ast = fe.ast;
                let scope = lookup(ast, ast.tu, "n");
                ["f", "g"].map(|name| {
                    let name = DeclName::ident(ast.symbols().intern(name));
                    let found: Vec<_> = ast.lookup_local(scope, name).iter_ordinary().collect();
                    let [d] = found.as_slice() else { panic!("{found:?}") };
                    decl_identity_key(ast, fe.sm, *d, None).unwrap()
                })
            })
        };
        assert_eq!(read(&pre), read(&post));
    }
}

// Reduced from real code (WP-5411): qualified calls of a namespace's overload
// set with type-dependent arguments, as in library headers (`llvm::sort(r,
// lambda)`, `llvm::bit_width<T>(v - 1u)`, `llvm::make_range(begin(), end())` in
// a class template member). The qualified name suppresses argument-dependent
// lookup ([basic.lookup.argdep]/1), so the set qualified lookup finds at the
// definition ([basic.lookup.qual], [namespace.qual], [temp.res.general]/1) is
// the whole set every instantiation resolves over.
const OVERLOAD_SETS: &str = "namespace lib {
void nt(int);
void nt(long);
void one(int);
template <class T> int bit_width(T);
template <int A, class T> int aligned(T);
template <class It> void sort(It, It);
template <class C> void sort(C &&);
template <class It, class Cmp> void sort(It, It, Cmp);
template <class C, class Cmp> void sort(C &&, Cmp);
template <class T> struct range { range(T, T); };
template <class T> range<T> make_range(T, T);
template <class T> range<T> make_range(range<T>);
namespace support { namespace endian {
template <class T> void write(T);
template <class T, class U> void write(T, U);
} }
inline namespace v1 { template <class T> void inl(T); }
template <class... A> int pack(A...);
namespace detail { template <class... A> int join(A &&...); }
namespace m { void lu(int); }
namespace n { using m::lu; void lu(long); }
template <class T> struct cycle {
  T *block_begin() const;
  T *block_end() const;
  range<T *> blocks() const { return lib::make_range(block_begin(), block_end()); }
};
}
namespace en = lib::support::endian;
template <class T> T bit_ceil(T v) { return T(1) << lib::bit_width<T>(v - 1u); }
template <class T, class... A> void use(T t, T *r, A &&...a) {
  lib::nt(t);
  lib::one(t);
  lib::aligned<8>(t);
  lib::sort(r, [&](const T &x, const T &y) { return &x < &y; });
  en::write(t);
  lib::support::endian::write(t, t);
  lib::inl(t);
  lib::v1::inl(t);
  lib::pack(a...);
  lib::detail::join(static_cast<A &&>(a)...);
  lib::n::lu(t);
  ::lib::nt(t);
}
namespace lib { void nt(char); }
namespace lib::n { void lu(char); }
namespace lib::m { void lu(char); }
void inst() {
  bit_ceil(5u);
  char c[2];
  use(c[0], c, 1, 2L);
  lib::cycle<int>{}.blocks();
}
";

#[test]
fn qualified_dependent_calls_answer_their_namespace_overload_sets() {
    let dir = scratch("candidate-overload-sets");
    let path = dir.join("sets.cpp");
    std::fs::write(&path, OVERLOAD_SETS).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let ast = fe.ast;
            let key = |d| decl_identity_key(ast, fe.sm, d, None).unwrap();
            let scope = |path: &[&str]| path.iter().fold(ast.tu, |s, n| lookup(ast, s, n));
            // Every declaration of `name` in `path` at the end of the unit.
            let all = |path: &[&str], name: &str| -> Vec<DeclId> {
                let name = DeclName::ident(ast.symbols().intern(name));
                ast.lookup_local(scope(path), name).to_vec()
            };
            // Those declared before the definition of `use`.
            let defined = OVERLOAD_SETS.find("template <class T, class... A>").unwrap();
            let visible = |path: &[&str], name: &str| -> Vec<DeclId> {
                let at = |d: DeclId| fe.sm.offset_of(ast.decls.get(d).loc()).unwrap().1;
                all(path, name).into_iter().filter(|&d| (at(d) as usize) < defined).collect()
            };
            let keys = |decls: &[DeclId]| {
                let mut keys: Vec<_> = decls.iter().map(|&d| key(ast.strip_shadow(d))).collect();
                keys.sort_unstable();
                keys
            };
            let decl_keys =
                |set: &[CandidateKeys]| set.iter().map(|c| c.0.clone()).collect::<Vec<_>>();
            let set = |suffix: &str, name: &str| closed(at(fe, OVERLOAD_SETS, suffix, name, None));

            // Qualified, non-template: several overloads give the set, one
            // function is bound at the definition. Overloads declared after
            // the definition are not found ([temp.res.general]/1).
            let nt = set("lib::nt(t);\n  lib::one", "nt");
            assert_eq!(nt.len(), 2);
            assert_eq!(all(&["lib"], "nt").len(), 3);
            assert_eq!(decl_keys(&nt), keys(&visible(&["lib"], "nt")));
            assert_eq!(set("::lib::nt(t);", "nt"), nt);
            let one = at(fe, OVERLOAD_SETS, "lib::one(t);", "one", None);
            let DefinitionCandidates::Resolved(one) = one else { panic!("{one:?}") };
            assert_eq!(one.decl_key, key(lookup(ast, scope(&["lib"]), "one")));

            // Template-ids with explicit arguments.
            let bw = set("lib::bit_width<T>(v - 1u)", "bit_width");
            assert_eq!(decl_keys(&bw), keys(&all(&["lib"], "bit_width")));
            assert_eq!(set("lib::aligned<8>(t)", "aligned").len(), 1);

            // Four templates, a lambda argument.
            let sort = set("lib::sort(r, [&]", "sort");
            assert_eq!(sort.len(), 4);
            assert_eq!(decl_keys(&sort), keys(&all(&["lib"], "sort")));

            // Arguments that call members of the current instantiation.
            let range = set("lib::make_range(block_begin()", "make_range");
            assert_eq!(decl_keys(&range), keys(&all(&["lib"], "make_range")));

            // Through a namespace alias, the same set as the full path.
            let write = set("en::write(t);", "write");
            assert_eq!(write.len(), 2);
            assert_eq!(set("endian::write(t, t);", "write"), write);

            // Through an inline namespace or naming it.
            let inl = set("lib::inl(t);", "inl");
            assert_eq!(inl.len(), 1);
            assert_eq!(set("lib::v1::inl(t);", "inl"), inl);

            // Pack expansions in the arguments.
            assert_eq!(set("lib::pack(a...)", "pack").len(), 1);
            assert_eq!(set("detail::join(static_cast", "join").len(), 1);

            // A using-declaration in the namespace brings another namespace's
            // function: its element keeps the using-declaration as its
            // origin. The using-declaration's target gaining an overload
            // after it, and the namespace gaining one after the definition,
            // add nothing ([namespace.udecl]/11).
            let lu = set("lib::n::lu(t);", "lu");
            assert_eq!(lu.len(), 2);
            assert_eq!(lu.iter().filter(|(decl, found)| decl != found).count(), 1);
            assert_eq!(visible(&["lib", "n"], "lu").len(), 2);
            assert_eq!(decl_keys(&lu), keys(&visible(&["lib", "n"], "lu")));
            assert_eq!(all(&["lib", "n"], "lu").len(), 3);
        });
    }
}

const CLASS_AND_DEPENDENT: &str = "namespace lib {
template <class T> int bit_width(T);
struct S { static void sf(int); static void sf(long); static void one(int); };
template <class T> struct C { static void cf(T); static void cf(int, T); };
}
template <class T> struct Base { static void bf(T); };
template <class T> struct Der : Base<T> {
  using Base<T>::bf;
  void g(T t) { Der::bf(t); bf(t); }
};
template <class T> void use(T t) {
  T::f(t);
  lib::C<T>::cf(t);
  decltype(t)::f(t);
  lib::S::sf(t);
  lib::S::one(t);
  lib::C<int>::cf(t);
  auto p = &lib::bit_width<T>;
}
";

#[test]
fn class_and_dependent_qualifiers_keep_their_answers() {
    let dir = scratch("candidate-class-dependent");
    let path = dir.join("qualifiers.cpp");
    std::fs::write(&path, CLASS_AND_DEPENDENT).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let answer = |suffix, name| at(fe, CLASS_AND_DEPENDENT, suffix, name, None);
            // No lookup runs at the definition for a dependent qualifier, and
            // a name outside a call is no call's set.
            for (suffix, name) in [
                ("T::f(t);", "f"),
                ("C<T>::cf(t);", "cf"),
                ("(t)::f(t);", "f"),
                ("bit_width<T>;", "bit_width"),
            ] {
                assert_eq!(answer(suffix, name), DefinitionCandidates::None, "{suffix}");
            }
            // A class qualifier answers from class member lookup: a closed set
            // of members, one member bound at the definition, or an open set
            // in the current instantiation with a dependent base.
            for (suffix, name) in [("S::sf(t);", "sf"), ("C<int>::cf(t);", "cf")] {
                assert_eq!(closed(answer(suffix, name)).len(), 2, "{suffix}");
            }
            let one = answer("S::one(t);", "one");
            assert!(matches!(one, DefinitionCandidates::Resolved(_)), "{one:?}");
            // A name a dependent using-declarator introduces is known per
            // specialization only, qualified by the class or not.
            for suffix in ["Der::bf(t);", " bf(t);"] {
                let open = answer(suffix, "bf");
                let DefinitionCandidates::Open(open) = open else { panic!("{open:?}") };
                assert!(open.unresolved_using && open.dependent_base && !open.adl);
            }
        });
    }
}

#[test]
fn candidate_rows_are_found_by_the_range_of_the_name_alone() {
    let dir = scratch("candidate-row-range");
    let path = dir.join("range.cpp");
    std::fs::write(&path, OVERLOAD_SETS).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let file = fe.main_file.unwrap();
            let span = |lo: usize, hi: usize| Span {
                lo: fe.sm.loc(file, lo as u32),
                hi: fe.sm.loc(file, hi as u32),
            };
            let qualified = OVERLOAD_SETS.find("lib::sort(r, [&]").unwrap();
            let name = qualified + "lib::".len();
            let end = name + "sort".len();
            let row = definition_candidate_row(fe.ast, span(name, end)).unwrap();
            let row = row.expect("the name's range finds its row");
            assert_eq!(closed(definition_candidates(fe.ast, fe.sm, row, None).unwrap()).len(), 4);
            // The range of the whole qualified-id is no row's range.
            assert_eq!(definition_candidate_row(fe.ast, span(qualified, end)).unwrap(), None);
        });
    }
}

// A using-declaration added to the qualifying namespace after the template
// definition is not in the set: non-dependent qualified lookup binds at the
// definition ([temp.res.general]/1). `clang++-19`, `clang++-22` and GCC 16.1
// call `N::f(int)` and `N::g(int)` from `a('c')`, and `M::g(char)` from the
// generic lambda written after the using-declarations.
const LATER_USING: &str = "namespace M { void f(char); void g(char); }
namespace N { void f(int); void g(int); void g(long); }
template <class T> void a(T t) { N::f(t); N::g(t); }
namespace N { using M::f; using M::g; }
auto lam = [](auto x) { N::f(x); };
int main() { a('c'); lam('c'); }
";

#[test]
fn using_declarations_after_the_definition_are_not_in_the_set() {
    let dir = scratch("candidate-later-using");
    let path = dir.join("later.cpp");
    std::fs::write(&path, LATER_USING).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            let ast = fe.ast;
            let key = |d| decl_identity_key(ast, fe.sm, d, None).unwrap();
            let n = lookup(ast, ast.tu, "N");
            // The declarations of `name` in `N` itself, not its using-shadows.
            let own = |name: &str| -> Vec<Box<[u8]>> {
                let name = DeclName::ident(ast.symbols().intern(name));
                let all = ast.lookup_local(n, name).to_vec();
                let mut keys: Vec<_> =
                    all.into_iter().filter(|&d| ast.strip_shadow(d) == d).map(key).collect();
                keys.sort_unstable();
                keys
            };
            let f = at(fe, LATER_USING, "N::f(t);", "f", None);
            let DefinitionCandidates::Resolved(f) = f else { panic!("{f:?}") };
            assert_eq!(vec![f.decl_key.clone()], own("f"));
            assert_eq!(f.decl_key, f.found_key);
            let g = closed(at(fe, LATER_USING, "N::g(t);", "g", None));
            assert_eq!(g.len(), 2);
            assert!(g.iter().all(|(decl, found)| decl == found));
            assert_eq!(g.into_iter().map(|c| c.0).collect::<Vec<_>>(), own("g"));
            // Written after the using-declaration, the generic lambda's set
            // has it.
            let later = closed(at(fe, LATER_USING, "N::f(x);", "f", None));
            assert_eq!(later.len(), 2);
            assert_eq!(later.iter().filter(|(decl, found)| decl != found).count(), 1);
            assert!(later.iter().any(|(decl, _)| own("f").contains(decl)));
        });
    }
}
