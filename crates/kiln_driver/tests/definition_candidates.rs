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
