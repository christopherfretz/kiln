//! Identity keys of written-reference rows across parses (spec/ast.md
//! §18.12.10, WP-5445; [basic.link], [temp.over.link], [namespace.udecl]).

#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;

use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    NamespaceRename, NoKeyReason, RowKeys, WrittenRefKeys, decl_identity_key,
    decl_identity_key_or_reason, written_ref_keys,
};
use kiln_source::fx::FxHashSet;
use scratch::scratch;

fn run<T: Send>(
    path: &Path,
    extra: &[&str],
    errors: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let mut args = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
    args.extend(extra.iter().map(|a| (*a).to_owned()));
    args.push(path.to_str().unwrap().to_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors != 0, errors, "{:?} in {}", report.first_error, path.display());
    report.value.unwrap()
}

fn parse<T: Send>(path: &Path, check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send) -> T {
    run(path, &[], false, check)
}

/// Checks that every answer is `decl_identity_key` of the row's
/// declaration, the pool holds each key once, and one encoder run was made
/// per distinct anchor.
fn keys(fe: &FrontEnd<'_, '_>, rename: Option<NamespaceRename<'_>>) -> WrittenRefKeys {
    let ast = fe.ast;
    let keys = written_ref_keys(ast, fe.sm, rename);
    assert_eq!(keys.rows.len(), ast.written_refs.len());
    let distinct: FxHashSet<&[u8]> = keys.pool.iter().map(|k| &**k).collect();
    assert_eq!(distinct.len(), keys.pool.len(), "a key is pooled twice");
    let mut anchors = FxHashSet::default();
    let mut used = FxHashSet::default();
    for (id, row) in ast.written_refs.iter() {
        let answer = keys.row(id);
        for (d, key) in [(row.entity, answer.entity), (row.found, answer.found)] {
            let Some(d) = d else {
                assert!(key.is_err());
                continue;
            };
            anchors.insert(if ast.shadow_using(d).is_some() { d } else { ast.entity_key(d) });
            let expected = decl_identity_key_or_reason(ast, fe.sm, d, rename);
            assert_eq!(keys.bytes(key), expected.as_deref().map_err(|&e| NoKeyReason::from(e)));
            assert_eq!(keys.bytes(key).ok(), decl_identity_key(ast, fe.sm, d, rename).as_deref());
            if let Ok(i) = key {
                used.insert(i);
            }
        }
    }
    assert_eq!(keys.encoder_runs as usize, anchors.len());
    assert_eq!(used.len(), keys.pool.len(), "an unused key is pooled");
    keys
}

/// The row of `role` at the first character of `name` in the first
/// occurrence of `marker` in the main file.
fn row_at(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    marker: &str,
    name: &str,
    role: RefRole,
) -> WrittenRefId {
    let at = source.find(marker).unwrap_or_else(|| panic!("{marker}"))
        + marker.find(name).unwrap_or_else(|| panic!("{name} in {marker}"));
    let lo = fe.sm.loc(fe.main_file.unwrap(), at as u32);
    let mut rows = fe.ast.written_refs.iter().filter(|(_, r)| r.range.lo == lo && r.role == role);
    let (id, _) = rows.next().unwrap_or_else(|| panic!("no {role:?} row at {marker}/{name}"));
    assert!(rows.next().is_none());
    id
}

fn key_at(
    fe: &FrontEnd<'_, '_>,
    keys: &WrittenRefKeys,
    source: &str,
    marker: &str,
    name: &str,
    role: RefRole,
) -> RowKeys {
    keys.row(row_at(fe, source, marker, name, role))
}

type Answer = Result<Box<[u8]>, NoKeyReason>;

/// The rows of the main file after `marker`, in source order: role,
/// spelling and both keys' bytes.
fn probe(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    marker: &str,
    rename: Option<NamespaceRename<'_>>,
) -> Vec<(RefRole, String, Answer, Answer)> {
    let keys = keys(fe, rename);
    let main = fe.main_file.unwrap();
    let start = source.find(marker).unwrap() as u32;
    let mut rows: Vec<_> = fe
        .ast
        .written_refs
        .iter()
        .filter_map(|(id, r)| {
            let (file, at) = fe.sm.offset_of(r.range.lo)?;
            let (_, end) = fe.sm.offset_of(r.range.hi)?;
            (file == main && at >= start).then_some((at, end, id, r.role))
        })
        .collect();
    rows.sort_unstable_by_key(|&(at, _, id, _)| (at, id));
    let owned = |k| keys.bytes(k).map(Box::from);
    rows.into_iter()
        .map(|(at, end, id, role)| {
            let k = keys.row(id);
            (role, source[at as usize..end as usize].to_owned(), owned(k.entity), owned(k.found))
        })
        .collect()
}

fn lookup(ast: &Ast, scope: DeclId, name: &str) -> Vec<DeclId> {
    let name = kiln_ast::names::DeclName::ident(ast.symbols().intern(name));
    let found = ast.lookup_local(scope, name);
    (0..found.len()).map(|i| found.get(i).unwrap().0).collect()
}

const REASONS: &str = r#"
using info = decltype(^^int);
struct W { struct X {}; };
template <info R> void sp(typename [: R :]::X) {}
struct { int q; } unnamed;
struct Cv { operator int() const; };
using F0 = void (*)(int);
using F1 = void (*)(F0, F0);
using F2 = void (*)(F1, F1);
using F3 = void (*)(F2, F2);
using F4 = void (*)(F3, F3);
using F5 = void (*)(F4, F4);
using F6 = void (*)(F5, F5);
using F7 = void (*)(F6, F6);
using F8 = void (*)(F7, F7);
using F9 = void (*)(F8, F8);
using F10 = void (*)(F9, F9);
using F11 = void (*)(F10, F10);
using F12 = void (*)(F11, F11);
using F13 = void (*)(F12, F12);
using F14 = void (*)(F13, F13);
using F15 = void (*)(F14, F14);
using F16 = void (*)(F15, F15);
using F17 = void (*)(F16, F16);
using F18 = void (*)(F17, F17);
using F19 = void (*)(F18, F18);
using F20 = void (*)(F19, F19);
void big(F20);
template <class T> auto thrown(T t) -> decltype(t, throw 1);
namespace { struct Hidden {}; }
static int internal;
int external;
namespace fresh { int taken; }
namespace legacy { int moved; }
template <class T, int N> int pattern(T t) { t.later(); return N; }
void use() {
  sp<^^W>(W::X{});
  unnamed.q = 1;
  Cv c; int r = c + 1;
  big(nullptr);
  thrown(1);
  Hidden h; internal = 1; external = 2;
  int local = 0; local++;
  auto lambda = [] { return 1; }; lambda();
  fresh::taken = 1; legacy::moved = 2;
}
"#;

/// Each class of answer without a key has its own reason (spec/ast.md
/// §18.12.10); collapsing two classes fails here.
#[test]
fn each_no_key_reason_names_its_class() {
    use NoKeyReason as R;
    let dir = scratch("wrk-reasons");
    let src = dir.join("reasons.cpp");
    std::fs::write(&src, REASONS).unwrap();
    let s = REASONS;
    let rename = NamespaceRename { from: &["legacy"], to: &["fresh"] };
    run(&src, &["-freflection"], false, |fe| {
        let k = keys(fe, None);
        let at = |marker, name, role| key_at(fe, &k, s, marker, name, role);
        let entity = |marker, name, role| at(marker, name, role).entity;
        assert_eq!(entity("sp<^^W>", "sp", RefRole::Expr), Err(R::Splice));
        assert_eq!(at("sp<^^W>", "sp", RefRole::Expr).found, Err(R::Splice));
        assert_eq!(entity("unnamed.q", "q", RefRole::Member), Err(R::UnnamedClass));
        assert!(entity("unnamed.q", "unnamed", RefRole::Expr).is_ok());
        assert_eq!(at("c + 1", "+", RefRole::Operator).entity, Err(R::Builtin));
        assert_eq!(at("c + 1", "+", RefRole::Operator).found, Err(R::Builtin));
        assert_eq!(entity("big(nullptr)", "big", RefRole::Expr), Err(R::OverBudget));
        assert_eq!(entity("thrown(1)", "thrown", RefRole::Expr), Err(R::Unsupported));
        assert_eq!(entity("Hidden h", "Hidden", RefRole::Type), Err(R::UnnamedNamespace));
        assert_eq!(entity("internal = 1", "internal", RefRole::Expr), Err(R::InternalLinkage));
        assert!(entity("external = 2", "external", RefRole::Expr).is_ok());
        assert_eq!(at("external = 2", "external", RefRole::Expr).found, Err(R::NoFound));
        assert_eq!(entity("local++", "local", RefRole::Expr), Err(R::Local));
        assert_eq!(entity("lambda()", "(", RefRole::Operator), Err(R::UnnumberedLambda));
        assert_eq!(entity("t.later()", "later", RefRole::Member), Err(R::Dependent));
        assert_eq!(at("t.later()", "later", RefRole::Member).found, Err(R::Dependent));
        assert_eq!(entity("return N;", "N", RefRole::Expr), Err(R::TemplateParameter));
        assert!(entity("fresh::taken", "taken", RefRole::Expr).is_ok());
        let k = keys(fe, Some(rename));
        let at = |marker, name, role| key_at(fe, &k, s, marker, name, role).entity;
        assert_eq!(at("fresh::taken", "taken", RefRole::Expr), Err(R::RenameCollision));
        assert_eq!(at("fresh::taken", "fresh", RefRole::Nns), Err(R::RenameCollision));
        assert!(at("legacy::moved", "moved", RefRole::Expr).is_ok());
        let bad = NamespaceRename { from: &["legacy"], to: &["a::b"] };
        let k = keys(fe, Some(bad));
        let at = |marker, name, role| key_at(fe, &k, s, marker, name, role).entity;
        assert_eq!(at("external = 2", "external", RefRole::Expr), Err(R::InvalidRename));
        assert_eq!(at("t.later()", "later", RefRole::Member), Err(R::Dependent));
    });
    let failed = "void probe() { missing(1); }\n";
    let src = dir.join("unresolved.cpp");
    std::fs::write(&src, failed).unwrap();
    run(&src, &[], true, |fe| {
        let k = keys(fe, None);
        let row = key_at(fe, &k, failed, "missing(1)", "missing", RefRole::Expr);
        assert_eq!(row, RowKeys { entity: Err(R::Unresolved), found: Err(R::Unresolved) });
    });
}

/// One pool entry per distinct key and one encoder run per distinct
/// entity, however many rows and redeclarations name it.
#[test]
fn rows_of_one_entity_share_one_pooled_key() {
    let dir = scratch("wrk-pool");
    let src = dir.join("pool.cpp");
    let s = "namespace n { void f(int); struct S { static int m; }; }
void n::f(int) {}
namespace n { void f(int); }
namespace v { using n::f; }
void probe() {
  n::f(1); n::f(2); v::f(3);
  n::S::m = 1; n::S::m = 2;
}
";
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name, role| key_at(fe, &k, s, marker, name, role);
        let first = at("n::f(1)", "f", RefRole::Expr);
        assert!(first.entity.is_ok());
        assert_eq!(at("n::f(2)", "f", RefRole::Expr), first);
        let via = at("v::f(3)", "f", RefRole::Expr);
        assert_eq!(via.entity, first.entity);
        assert!(via.found.is_ok() && via.found != via.entity);
        // The definition and the redeclarations are one entity.
        let n = lookup(fe.ast, fe.ast.tu, "n")[0];
        let decls = lookup(fe.ast, n, "f");
        assert!(!decls.is_empty());
        let fk = k.bytes(first.entity).unwrap();
        let mut f = fe.ast.redecls_of(decls[0]).collect::<Vec<_>>();
        assert_eq!(f.len(), 3);
        f.sort_unstable();
        for d in f {
            assert_eq!(decl_identity_key(fe.ast, fe.sm, d, None).as_deref(), Some(fk));
        }
        // n, f, the shadow, S and m: five keys; the namespace `v` is a sixth.
        assert_eq!(k.pool.len(), 6, "{:?}", k.pool.len());
        assert_eq!(k.encoder_runs, 6);
    });
}

const HEADER: &str = "#pragma once
namespace lib {
struct Widget { void poke(); void poke(int); int size; };
using Alias = Widget;
template <class T> struct Box { T get(); static int count; };
template <class T> T make(T t) { return t; }
void call(int);
void call(long);
inline namespace v1 { int versioned; }
}
namespace other { using lib::call; }
";

const OTHER: &str = "#pragma once
namespace extra { struct Unrelated {}; int unrelated(int); }
";

const MAIN: &str = r#"#include "lib.h"
#include "other.h"
void probe() {
  lib::Widget w; w.poke(); w.poke(1); w.size = 2;
  lib::Alias a;
  lib::Box<int> b; b.get(); lib::Box<long>::count = 1;
  lib::make(1); lib::make<char>('c');
  lib::call(1); lib::call(1L); other::call(2);
  lib::versioned = 3;
}
"#;

/// Keys depend on the entity, never on where it or the reference is in
/// the unit: an edit before or after the reference, an edit of the header
/// before the declaration, reordered includes and a second command give
/// the same keys (spec/ast.md §18.12.10). A key holding a declaration id or
/// an offset fails here.
#[test]
fn keys_survive_unrelated_edits_and_a_second_command() {
    let dir = scratch("wrk-stable");
    let (header, other, main) = (dir.join("lib.h"), dir.join("other.h"), dir.join("main.cpp"));
    std::fs::write(&header, HEADER).unwrap();
    std::fs::write(&other, OTHER).unwrap();
    std::fs::write(&main, MAIN).unwrap();
    let read = |source: &str| {
        std::fs::write(&main, source).unwrap();
        parse(&main, |fe| probe(fe, source, "void probe()", None))
    };
    let base = read(MAIN);
    assert_eq!(base.len(), 29, "{base:#?}");
    let keyed = |e: &Answer| e.is_ok() || *e == Err(NoKeyReason::Local);
    assert!(base.iter().all(|(_, _, entity, _)| keyed(entity)), "{base:#?}");
    assert!(base.iter().any(|(_, _, _, found)| found.is_ok()));

    let before = MAIN.replace(
        "void probe()",
        "// A comment.\nnamespace lib { struct Before {}; }\nint before;\nvoid probe()",
    );
    assert_eq!(read(&before), base, "edit before the reference");
    let after = format!("{MAIN}namespace lib {{ void call(char); }}\nint after;\n");
    assert_eq!(read(&after), base, "edit after the reference");
    let swapped = MAIN.replace(
        "#include \"lib.h\"\n#include \"other.h\"",
        "#include \"other.h\"\n#include \"lib.h\"",
    );
    assert_eq!(read(&swapped), base, "reordered includes");
    std::fs::write(
        &header,
        HEADER.replace("namespace lib {\n", "namespace lib {\nstruct Pad {};\nint pad(int);\n"),
    )
    .unwrap();
    assert_eq!(read(MAIN), base, "edit of the header before the declarations");
    std::fs::write(&header, HEADER).unwrap();

    // A second command: another unit with other declarations and macros.
    let second = format!("#define EXTRA 1\nint unrelated_first;\n{MAIN}");
    let path = dir.join("second.cpp");
    std::fs::write(&path, &second).unwrap();
    let other_command =
        run(&path, &["-DSECOND=2"], false, |fe| probe(fe, &second, "void probe()", None));
    assert_eq!(other_command, base, "second command");
}

/// (a) A type name written through an alias keys the alias, not the class
/// behind it.
#[test]
fn alias_rows_key_the_alias() {
    let dir = scratch("wrk-alias");
    let src = dir.join("alias.cpp");
    let s = "namespace n { struct S {}; using A = S; typedef S B; using C = A; }
void probe() { n::S s; n::A a; n::B b; n::C c; }
";
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name| k.bytes(key_at(fe, &k, s, marker, name, RefRole::Type).entity);
        let [class, a, b, c] =
            ["n::S s", "n::A a", "n::B b", "n::C c"].map(|m| at(m, &m[3..4]).unwrap().to_owned());
        assert!(class != a && class != b && class != c && a != b && a != c && b != c);
        // The class behind each alias is in the AST, linked to no row.
        let n = lookup(fe.ast, fe.ast.tu, "n")[0];
        let alias = lookup(fe.ast, n, "C")[0];
        let ty = fe.ast.types.canonical(fe.ast.decls.get(alias).ty().unwrap());
        let behind = fe.ast.types.as_record(ty).unwrap();
        assert_eq!(decl_identity_key(fe.ast, fe.sm, behind, None).as_deref(), Some(&*class));
    });
}

/// (b) A class template-id keys the template, not the specialization; (d)
/// a member of a specialization and a function template specialization key
/// their template arguments.
#[test]
fn template_ids_key_the_template_and_specializations_their_arguments() {
    let dir = scratch("wrk-spec");
    let src = dir.join("spec.cpp");
    let s = "namespace n {
template <class T> struct V { void h(); static int k; };
template <class T> void f(T) {}
}
void probe() {
  n::V<int> v; n::V<long> w;
  v.h(); w.h();
  n::V<int>::k = 1; n::V<long>::k = 2;
  n::f(1); n::f(1L); n::f<int>(2);
}
";
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name, role| key_at(fe, &k, s, marker, name, role);
        let vi = at("n::V<int> v", "V", RefRole::Template);
        assert_eq!(vi, at("n::V<long> w", "V", RefRole::Template));
        assert_eq!(vi.entity, at("n::V<int>::k", "V", RefRole::Nns).entity);
        let n = lookup(fe.ast, fe.ast.tu, "n")[0];
        let template = lookup(fe.ast, n, "V")[0];
        assert_eq!(
            k.bytes(vi.entity).ok(),
            decl_identity_key(fe.ast, fe.sm, template, None).as_deref()
        );

        let (hi, hl) = (at("v.h()", "h", RefRole::Member), at("w.h()", "h", RefRole::Member));
        assert!(hi.entity.is_ok() && hl.entity.is_ok() && hi.entity != hl.entity);
        let (ki, kl) =
            (at("n::V<int>::k", "k", RefRole::Expr), at("n::V<long>::k", "k", RefRole::Expr));
        assert!(ki.entity.is_ok() && kl.entity.is_ok() && ki.entity != kl.entity);

        let (fi, fl, fe_) = (
            at("n::f(1)", "f", RefRole::Expr),
            at("n::f(1L)", "f", RefRole::Expr),
            at("n::f<int>(2)", "f", RefRole::Expr),
        );
        assert!(fi.entity.is_ok() && fi.entity != fl.entity);
        assert_eq!(fi.entity, fe_.entity, "f(1) and f<int>(2) call one specialization");
        assert!(fi.found.is_ok() && fi.found == fl.found && fi.found != fi.entity);
        let ft = lookup(fe.ast, n, "f")[0];
        assert_eq!(k.bytes(fi.found).ok(), decl_identity_key(fe.ast, fe.sm, ft, None).as_deref());
    });
}

/// (c) A using-declaration row keys the first declaration lookup found;
/// its routes and the using-declaration's shadows hold the others.
#[test]
fn using_declaration_rows_key_the_first_overload() {
    let dir = scratch("wrk-using");
    let src = dir.join("using.cpp");
    let s = "namespace n { void o(int); void o(long); }
namespace u { using n::o; }
void probe() { n::o(1); n::o(1L); }
";
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let id = row_at(fe, s, "using n::o", "o", RefRole::UsingDecl);
        let using = k.row(id);
        let first = key_at(fe, &k, s, "n::o(1);", "o", RefRole::Expr).entity;
        let second = key_at(fe, &k, s, "n::o(1L)", "o", RefRole::Expr).entity;
        assert!(first.is_ok() && second.is_ok() && first != second);
        assert_eq!(using.entity, first);
        let key = |d| decl_identity_key(fe.ast, fe.sm, d, None).unwrap();
        let mut routes: Vec<_> =
            fe.ast.written_refs.routes(id).iter().map(|r| key(r.found)).collect();
        routes.sort_unstable();
        let mut both =
            vec![Box::from(k.bytes(first).unwrap()), Box::from(k.bytes(second).unwrap())];
        both.sort_unstable();
        assert_eq!(routes, both);
        let declaration = fe.ast.written_refs.get(id).enclosing.unwrap();
        let mut shadows: Vec<_> =
            fe.ast.using_shadows(declaration).map(|s| key(fe.ast.strip_shadow(s))).collect();
        shadows.sort_unstable();
        assert_eq!(shadows, both);
    });
}

/// (e) An overloaded call keys the function overload resolution selected.
#[test]
fn overloaded_calls_key_the_selected_function() {
    let dir = scratch("wrk-overload");
    let src = dir.join("overload.cpp");
    let s = "namespace n { void o(int); void o(long); struct S { void g(); void g(int); }; }
void probe(n::S s) { n::o(1); n::o(1L); s.g(); s.g(1); }
";
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at =
            |marker, name, role| k.bytes(key_at(fe, &k, s, marker, name, role).entity).unwrap();
        let n = lookup(fe.ast, fe.ast.tu, "n")[0];
        let mut decls: Vec<_> = lookup(fe.ast, n, "o")
            .into_iter()
            .map(|d| decl_identity_key(fe.ast, fe.sm, d, None).unwrap())
            .collect();
        decls.sort_unstable();
        let mut calls = vec![
            Box::from(at("n::o(1);", "o", RefRole::Expr)),
            Box::from(at("n::o(1L)", "o", RefRole::Expr)),
        ];
        calls.sort_unstable();
        assert_eq!(calls, decls);
        assert_ne!(at("s.g();", "g", RefRole::Member), at("s.g(1)", "g", RefRole::Member));
    });
}

const PRE: &str = "namespace legacy {
struct S {};
void f(S);
template <class T> struct Box {};
}
void probe() { legacy::S s; legacy::f(s); legacy::Box<legacy::S> b; }
";

/// A declaration moved with its namespace: the pre-edit parse under the
/// rename gives the post-edit keys. Without the rule, a moved, renamed or
/// re-signatured declaration has another key.
#[test]
fn rename_gives_the_post_key_from_the_pre_parse() {
    let dir = scratch("wrk-move");
    let src = dir.join("move.cpp");
    let read = |source: &str, rename| {
        std::fs::write(&src, source).unwrap();
        let rows = parse(&src, |fe| probe(fe, source, "void probe()", rename));
        rows.into_iter().map(|(role, _, entity, found)| (role, entity, found)).collect::<Vec<_>>()
    };
    let rename = NamespaceRename { from: &["legacy"], to: &["fresh"] };
    let projected = read(PRE, Some(rename));
    let keyed = |e: &Answer| e.is_ok() || *e == Err(NoKeyReason::Local);
    assert!(projected.iter().all(|(_, entity, _)| keyed(entity)), "{projected:#?}");
    let post = PRE.replace("legacy", "fresh");
    assert_eq!(read(&post, None), projected);
    let pre = read(PRE, None);
    assert_ne!(pre, projected, "a moved declaration changes its key");
    let renamed = read(&PRE.replace("f(", "g("), None);
    let changed = read(&PRE.replace("void f(S)", "void f(S, int = 0)"), None);
    for other in [&renamed, &changed] {
        assert_eq!(other[0], pre[0]);
        assert_ne!(other[3], pre[3], "the call's key follows the declaration");
    }
}

/// The cost on a large unit (spec/ast.md §18.12.10). Run in a release
/// build: `cargo test --release -p kiln_driver --test written_ref_keys --
/// --ignored --nocapture`.
#[test]
#[ignore = "measurement"]
fn measure_a_large_unit() {
    let dir = scratch("wrk-measure");
    let src = dir.join("large.cpp");
    std::fs::write(&src, "#include <bits/stdc++.h>\nint main() { std::vector<int> v; std::sort(v.begin(), v.end()); }\n")
        .unwrap();
    run(&src, &["-std=c++20", "-stdlib=libstdc++"], false, |fe| {
        let start = std::time::Instant::now();
        let k = written_ref_keys(fe.ast, fe.sm, None);
        let elapsed = start.elapsed();
        let start = std::time::Instant::now();
        let mut fresh = 0usize;
        for (_, r) in fe.ast.written_refs.iter() {
            for d in [r.entity, r.found].into_iter().flatten() {
                fresh += usize::from(decl_identity_key(fe.ast, fe.sm, d, None).is_some());
            }
        }
        let per_row = start.elapsed();
        let mut reasons = std::collections::BTreeMap::<String, usize>::new();
        for row in &k.rows {
            for (field, key) in [("entity", row.entity), ("found", row.found)] {
                let name = match key {
                    Ok(_) => "key".to_owned(),
                    Err(e) => format!("{e:?}"),
                };
                *reasons.entry(format!("{field} {name}")).or_default() += 1;
            }
        }
        let bytes: usize = k.pool.iter().map(|b| b.len()).sum();
        eprintln!(
            "rows {} encoder_runs {} pool {} pool_bytes {} max_key {} query {:?} uncached_per_row {:?} ({fresh} keys) row_bytes {}",
            k.rows.len(),
            k.encoder_runs,
            k.pool.len(),
            bytes,
            k.pool.iter().map(|b| b.len()).max().unwrap_or(0),
            elapsed,
            per_row,
            size_of::<RowKeys>(),
        );
        eprintln!("{reasons:#?}");
        // What a second key for alias and class template-id rows would add
        // (spec/ast.md §18.12.10, the look-equal cases).
        let ast = fe.ast;
        let pooled: std::collections::HashSet<&[u8]> = k.pool.iter().map(|b| &**b).collect();
        let (mut alias_rows, mut template_rows) = (0usize, 0usize);
        let mut targets = std::collections::HashSet::new();
        for (_, r) in ast.written_refs.iter() {
            let Some(d) = r.entity else { continue };
            let node = ast.decls.get(d);
            match node.kind() {
                kiln_ast::decl::DeclKind::Typedef | kiln_ast::decl::DeclKind::TypeAlias => {
                    let Some(ty) = node.ty() else { continue };
                    let behind = ast.types.as_record(ty).or_else(|| ast.types.as_enum(ty));
                    if let Some(t) = behind {
                        alias_rows += 1;
                        targets.insert(ast.entity_key(t));
                    }
                }
                kiln_ast::decl::DeclKind::ClassTemplate => template_rows += 1,
                _ => {}
            }
        }
        let new_keys = targets
            .iter()
            .filter_map(|&t| decl_identity_key(ast, fe.sm, t, None))
            .filter(|key| !pooled.contains(&**key))
            .count();
        eprintln!(
            "alias rows with a class or enum behind {alias_rows}, distinct targets {}, \
             keys not already pooled {new_keys}; class template rows {template_rows}",
            targets.len()
        );
    });
}
