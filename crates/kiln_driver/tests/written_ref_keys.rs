//! Identity keys of written-reference rows across parses (spec/ast.md
//! §18.12.10, WP-5445; [basic.link], [temp.over.link], [namespace.udecl]).

#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;

use kiln_ast::written_refs::{FormedType, RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    AliasTarget, FormedKey, IdentityTarget, NamespaceRename, NoIdentityTarget, NoKeyReason,
    RowKeys, WrittenRefKeys, decl_identity_key, decl_identity_key_or_reason, decl_identity_target,
    written_ref_keys,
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
/// declaration or of its alias target, the pool holds each key once, and
/// one encoder run was made per distinct anchor.
fn keys(fe: &FrontEnd<'_, '_>, rename: Option<NamespaceRename<'_>>) -> WrittenRefKeys {
    let ast = fe.ast;
    let keys = written_ref_keys(ast, fe.sm, rename);
    assert_eq!(keys.rows.len(), ast.written_refs.len());
    let distinct: FxHashSet<&[u8]> = keys.pool.iter().map(|k| &**k).collect();
    assert_eq!(distinct.len(), keys.pool.len(), "a key is pooled twice");
    let mut anchors = FxHashSet::default();
    let mut used = FxHashSet::default();
    let mut targets = 0;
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
        let target = row.entity.map(|d| decl_identity_target(ast, d));
        let t = match target {
            None | Some(Ok(IdentityTarget::Direct(_))) => {
                assert_eq!(keys.target(id), None, "{target:?}");
                continue;
            }
            Some(Ok(IdentityTarget::Aliased(t) | IdentityTarget::Template(t))) => Ok(t),
            Some(Err(why)) => Err(why),
        };
        let entry = keys.target(id).unwrap();
        targets += 1;
        assert_eq!(entry.row, id);
        let t = match t {
            Ok(t) => t,
            Err(why) => {
                assert_eq!(entry.key, Err(NoKeyReason::from(why)));
                assert!(!entry.template_only);
                continue;
            }
        };
        assert_eq!(entry.template_only, matches!(target, Some(Ok(IdentityTarget::Template(_)))));
        anchors.insert(if ast.shadow_using(t).is_some() { t } else { ast.entity_key(t) });
        let expected = decl_identity_key_or_reason(ast, fe.sm, t, rename);
        assert_eq!(keys.bytes(entry.key), expected.as_deref().map_err(|&e| NoKeyReason::from(e)));
        if let Ok(i) = entry.key {
            used.insert(i);
        }
    }
    assert_eq!(keys.targets.len(), targets);
    assert!(keys.targets.windows(2).all(|w| w[0].row < w[1].row));
    // The formed classes (WP-5450): one entry per recorded row, in row
    // order, each the class's own key or the record's reason.
    assert!(keys.formed.windows(2).all(|w| w[0].row < w[1].row));
    let mut formed = 0;
    for (id, _) in ast.written_refs.iter() {
        let key = keys.formed(id);
        let Some(f) = ast.written_refs.formed(id) else {
            assert_eq!(key, Err(NoKeyReason::NotTemplateId));
            continue;
        };
        formed += 1;
        assert!(ast.written_refs.get(id).role.supports_formed());
        match f {
            FormedType::Class(d) => {
                anchors.insert(if ast.shadow_using(d).is_some() { d } else { ast.entity_key(d) });
                let expected = decl_identity_key_or_reason(ast, fe.sm, d, rename);
                assert_eq!(keys.bytes(key), expected.as_deref().map_err(|&e| NoKeyReason::from(e)));
                if let Ok(i) = key {
                    used.insert(i);
                }
            }
            FormedType::Dependent => assert_eq!(key, Err(NoKeyReason::FormedDependent)),
            FormedType::NoClass => assert_eq!(key, Err(NoKeyReason::FormedNoClass)),
            FormedType::Failed => assert_eq!(key, Err(NoKeyReason::FormedFailed)),
        }
    }
    assert_eq!(keys.formed.len(), formed);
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
type Probed = (RefRole, String, Answer, Answer, Option<Answer>);

/// The rows of the main file after `marker`, in source order: role,
/// spelling, both keys' bytes and an alias target's.
fn probe(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    marker: &str,
    rename: Option<NamespaceRename<'_>>,
) -> Vec<Probed> {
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
            let text = source[at as usize..end as usize].to_owned();
            let target = keys.target(id).map(|t| owned(t.key));
            (role, text, owned(k.entity), owned(k.found), target)
        })
        .collect()
}

fn lookup(ast: &Ast, scope: DeclId, name: &str) -> Vec<DeclId> {
    let name = kiln_ast::names::DeclName::ident(ast.symbols().intern(name));
    let found = ast.lookup_local(scope, name);
    (0..found.len()).map(|i| found.get(i).unwrap().0).collect()
}

const REASONS: &str = r"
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
";

/// [basic.link], [temp.arg.nontype]. The object itself has a key, but
/// its address, identity as a reference argument and reflection belong
/// to this unit. This holds even in the type of a function parameter.
#[test]
fn internal_object_arguments_stay_out_of_cross_unit_keys() {
    let dir = scratch("wrk-object-argument");
    let src = dir.join("argument.cpp");
    let s = r"
namespace legacy {
static constexpr int sem = 8;
template<const int &> struct Box {};
void take(Box<sem>) {}
template<const int *> void ptr() {}
template<auto> void reflect() {}
void use() { take({}); ptr<&sem>(); reflect<^^sem>(); }
}
";
    std::fs::write(&src, s).unwrap();
    run(&src, &["-freflection"], false, |fe| {
        let rename = NamespaceRename { from: &["legacy"], to: &["acme"] };
        for map in [None, Some(rename)] {
            let k = keys(fe, map);
            let entity = |marker, name| key_at(fe, &k, s, marker, name, RefRole::Expr).entity;
            assert!(entity("ptr<&sem>", "sem").is_ok());
            assert_eq!(
                formed_at(fe, &k, s, "Box<sem>", "Box", RefRole::Template),
                Err(NoKeyReason::InternalLinkage)
            );
            for (site, name) in
                [("take({})", "take"), ("ptr<&sem>", "ptr"), ("reflect<^^sem>", "reflect")]
            {
                assert_eq!(entity(site, name), Err(NoKeyReason::InternalLinkage), "{site}");
            }
        }
    });
}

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
void g();
void block() { extern void g(); g(); }
void probe() {
  n::f(1); n::f(2); v::f(3);
  n::S::m = 1; n::S::m = 2;
  g();
}
";
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name, role| key_at(fe, &k, s, marker, name, role);
        let first = at("n::f(1)", "f", RefRole::Expr);
        assert!(first.entity.is_ok());
        assert_eq!(at("n::f(2)", "f", RefRole::Expr), first);
        // A block-scope extern declaration and the namespace function are
        // one entity: one anchor, one run, one pool entry.
        let (inner, outer) =
            (at("g(); }\nvoid", "g", RefRole::Expr), at("g();\n}", "g", RefRole::Expr));
        assert!(outer.entity.is_ok());
        assert_eq!(inner.entity, outer.entity);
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
        // n, f, the shadow, S, m and g: six keys; the namespace `v` is a
        // seventh.
        assert_eq!(k.pool.len(), 7, "{:?}", k.pool.len());
        assert_eq!(k.encoder_runs, 7);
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
    assert!(base.iter().all(|(_, _, entity, _, _)| keyed(entity)), "{base:#?}");
    assert!(base.iter().any(|(_, _, _, found, _)| found.is_ok()));
    let targets: Vec<_> = base.iter().filter_map(|row| row.4.clone()).collect();
    assert_eq!(targets.len(), 1, "lib::Alias");
    assert!(targets[0].is_ok());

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
        let [class, via_a, via_b, via_c] =
            ["n::S s", "n::A a", "n::B b", "n::C c"].map(|m| at(m, &m[3..4]).unwrap().to_owned());
        let aliases = [&via_a, &via_b, &via_c];
        assert!(aliases.iter().all(|&via| *via != class));
        assert!(via_a != via_b && via_a != via_c && via_b != via_c);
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
        rows.into_iter()
            .map(|(role, _, entity, found, target)| (role, entity, found, target))
            .collect::<Vec<_>>()
    };
    let rename = NamespaceRename { from: &["legacy"], to: &["fresh"] };
    let projected = read(PRE, Some(rename));
    let keyed = |e: &Answer| e.is_ok() || *e == Err(NoKeyReason::Local);
    assert!(projected.iter().all(|(_, entity, _, _)| keyed(entity)), "{projected:#?}");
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

/// The target of the row of `role` at `name` in `marker`.
fn target_at(
    fe: &FrontEnd<'_, '_>,
    keys: &WrittenRefKeys,
    source: &str,
    marker: &str,
    name: &str,
    role: RefRole,
) -> AliasTarget {
    keys.target(row_at(fe, source, marker, name, role)).expect("an alias row")
}

const RETARGET: &str = "namespace n { struct X {}; struct Y {}; using A = X; }
void probe() { n::A a; n::X x; n::Y y; }
";

/// The reason alias targets exist: the same alias in two parses, the class
/// behind it changed. The rows' entity keys are equal, the targets differ,
/// and each target is the key of the class spelled directly, in the same
/// pool entry (spec/ast.md §18.12.10).
#[test]
fn alias_targets_tell_a_retargeted_alias_apart() {
    let dir = scratch("wrk-retarget");
    let src = dir.join("retarget.cpp");
    let read = |source: &str| {
        std::fs::write(&src, source).unwrap();
        parse(&src, |fe| {
            let k = keys(fe, None);
            let alias = key_at(fe, &k, source, "n::A a", "A", RefRole::Type).entity;
            let target = target_at(fe, &k, source, "n::A a", "A", RefRole::Type);
            assert!(!target.template_only);
            let x = key_at(fe, &k, source, "n::X x", "X", RefRole::Type).entity;
            let y = key_at(fe, &k, source, "n::Y y", "Y", RefRole::Type).entity;
            assert_eq!(k.targets.len(), 1, "only the alias row has a target");
            let owned = |key| k.bytes(key).map(Box::<[u8]>::from).unwrap();
            (target.key, x, y, owned(alias), owned(target.key), owned(x), owned(y))
        })
    };
    let (target, x, y, alias, behind, x_key, y_key) = read(RETARGET);
    assert_eq!(target, x, "the direct spelling shares the pool entry");
    assert_ne!(target, y);
    assert_eq!(behind, x_key);
    let retargeted = RETARGET.replace("using A = X", "using A = Y");
    let (target2, _, y2, alias2, behind2, _, y_key2) = read(&retargeted);
    assert_eq!(target2, y2);
    assert_eq!(alias2, alias, "the alias keeps its key");
    assert_ne!(behind2, behind, "the target follows the class behind it");
    assert_eq!(behind2, y_key);
    assert_eq!(y_key2, y_key);
}

/// A chain of aliases, cv-qualifiers on the way, an alias template and a
/// namespace alias chain all give the final class, enumeration, class
/// template or namespace (spec/ast.md §18.12.10).
#[test]
fn alias_targets_follow_chains_to_the_final_entity() {
    let dir = scratch("wrk-chain");
    let src = dir.join("chain.cpp");
    let s = "namespace n {
struct X {}; enum E { e };
template <class T> struct vec {};
using A1 = X; typedef A1 A2; using A3 = const A2; typedef volatile A3 A4;
using EA = E;
template <class T> using I = A2;
template <class T> using V = vec<T>;
template <class T> using W = vec<T*>;
using VI = vec<int>; using VL = vec<long>;
namespace inner { struct X {}; }
}
namespace m1 = n::inner; namespace m2 = m1;
void probe() {
  n::X x; n::A1 a1; n::A2 a2; n::A3 a3; n::A4 a4;
  n::E en; n::EA ea;
  n::I<int> i; n::V<int> v; n::W<int> w; n::vec<int> d; n::VI vi; n::VL vl;
  m2::X *p; n::inner::X *q;
}
";
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let entity = |marker, name, role| key_at(fe, &k, s, marker, name, role).entity;
        let target = |marker, name, role| target_at(fe, &k, s, marker, name, role);
        let x = entity("n::X x", "X", RefRole::Type);
        let links = ["n::A1 a1", "n::A2 a2", "n::A3 a3", "n::A4 a4"];
        for marker in links {
            let t = target(marker, &marker[3..5], RefRole::Type);
            assert_eq!(t.key, x, "{marker}: the final class, without cv");
            assert!(!t.template_only);
            assert_ne!(entity(marker, &marker[3..5], RefRole::Type), x);
        }
        assert_eq!(target("n::I<int> i", "I", RefRole::Template).key, x);
        let en = entity("n::E en", "E", RefRole::Type);
        assert_eq!(target("n::EA ea", "EA", RefRole::Type).key, en);
        let template = entity("n::vec<int> d", "vec", RefRole::Template);
        for marker in ["n::V<int> v", "n::W<int> w"] {
            let t = target(marker, &marker[3..4], RefRole::Template);
            assert_eq!(t.key, template, "{marker}: the template, not its arguments");
            assert!(t.template_only);
        }
        // A non-dependent specialization names its class: the
        // specialization, keyed with its arguments.
        let vi = target("n::VI vi", "VI", RefRole::Type);
        let vl = target("n::VL vl", "VL", RefRole::Type);
        assert!(!vi.template_only && !vl.template_only);
        assert!(vi.key.is_ok() && vl.key.is_ok());
        assert!(vi.key != template && vl.key != template && vi.key != vl.key);
        let inner = entity("n::inner::X", "inner", RefRole::Nns);
        assert_eq!(target("m2::X", "m2", RefRole::Nns).key, inner);
        assert!(k.target(row_at(fe, s, "n::vec<int> d", "vec", RefRole::Template)).is_none());
        assert!(k.target(row_at(fe, s, "n::X x", "X", RefRole::Type)).is_none());
    });
}

/// Each reason an alias has no target, and a target's own reason passed
/// through rather than collapsed (spec/ast.md §18.12.10).
#[test]
fn alias_targets_say_why_there_is_none() {
    let dir = scratch("wrk-notarget");
    let src = dir.join("notarget.cpp");
    let s = "struct Box { using type = int; };
namespace { struct Hidden {}; }
namespace n {
using P = int *; typedef int I; using F = void(int);
template <class T> using D = typename T::type;
template <class T> using Same = T;
using H = Hidden;
void f(); void f(int);
struct C {};
}
namespace m { using n::f; using n::C; }
void probe() {
  n::P p; n::I i; n::F *f; n::D<Box> d; n::Same<int> s; n::H h;
  struct L {}; using LA = L; LA l;
}
";
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let why = |marker, name, role| target_at(fe, &k, s, marker, name, role).key;
        let no_class = Err(NoKeyReason::TargetNoClass);
        assert_eq!(why("n::P p", "P", RefRole::Type), no_class);
        assert_eq!(why("n::I i", "I", RefRole::Type), no_class);
        assert_eq!(why("n::F *f", "F", RefRole::Type), no_class);
        assert_eq!(
            why("n::Same<int>", "Same", RefRole::Template),
            Err(NoKeyReason::TargetDependent)
        );
        assert_eq!(why("n::D<Box>", "D", RefRole::Template), Err(NoKeyReason::TargetDependent));
        assert_eq!(why("n::H h", "H", RefRole::Type), Err(NoKeyReason::UnnamedNamespace));
        assert!(key_at(fe, &k, s, "n::H h", "H", RefRole::Type).entity.is_ok());
        assert_eq!(why("LA l", "LA", RefRole::Type), Err(NoKeyReason::Local));
        // A using-declaration is never a row's entity: its rows record the
        // declarations it introduces. Through the function, one that names
        // two entities has no target, one that names a class has it.
        let ast = fe.ast;
        let m = lookup(ast, ast.tu, "m")[0];
        let using = |name| ast.strip_shadow(lookup(ast, m, name)[0]);
        let using_of = |name| {
            let shadow = lookup(ast, m, name)[0];
            ast.shadow_using(shadow).unwrap()
        };
        assert_eq!(decl_identity_target(ast, using_of("f")), Err(NoIdentityTarget::NotOne));
        assert_eq!(
            decl_identity_target(ast, using_of("C")),
            Ok(IdentityTarget::Aliased(using("C")))
        );
        assert!(ast.written_refs.iter().all(|(_, r)| {
            r.entity.is_none_or(|d| ast.decls.get(d).kind() != kiln_ast::decl::DeclKind::Using)
        }));
    });
}

/// Under `rename`, the target of an alias that stays put is the post-edit
/// key of the moved class behind it (spec/ast.md §18.12.10).
#[test]
fn alias_targets_follow_a_moved_class_under_rename() {
    let dir = scratch("wrk-move-target");
    let src = dir.join("move.cpp");
    let pre = "namespace legacy { struct S {}; }
using A = legacy::S;
void probe() { A a; }
";
    let read = |source: &str, rename| {
        std::fs::write(&src, source).unwrap();
        parse(&src, |fe| {
            let k = keys(fe, rename);
            let entity = k.bytes(key_at(fe, &k, source, "A a", "A", RefRole::Type).entity);
            let target = k.bytes(target_at(fe, &k, source, "A a", "A", RefRole::Type).key);
            (entity.map(Box::<[u8]>::from), target.map(Box::<[u8]>::from))
        })
    };
    let rename = NamespaceRename { from: &["legacy"], to: &["fresh"] };
    let projected = read(pre, Some(rename));
    let post = read(&pre.replace("legacy", "fresh"), None);
    let unmoved = read(pre, None);
    assert_eq!(projected, post);
    assert_eq!(projected.0, unmoved.0, "the alias does not move");
    assert_ne!(projected.1, unmoved.1, "the class behind it does");
}

/// The entity key of the first `role` row at `name` in `marker` of a parse
/// of `source`.
fn entity_key_in(tag: &str, source: &str, marker: &str, name: &str, role: RefRole) -> Answer {
    let dir = scratch(tag);
    let src = dir.join("ordinal.cpp");
    std::fs::write(&src, source).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        k.bytes(key_at(fe, &k, source, marker, name, role).entity).map(Box::from)
    })
}

/// Sibling ordinal (1): a closure is keyed by its number among the
/// lambdas with its signature in its context (Itanium §5.1.8), so an
/// earlier lambda with the same signature anywhere in the same context
/// changes its key and every key through it; a lambda with another
/// signature or in another context does not (spec/ast.md §18.12.10).
#[test]
fn closure_keys_count_earlier_same_signature_lambdas_in_their_context() {
    let base = "template <class T> int g(T) { return 0; }
inline auto get() { EARLIER auto a = []{ return 1; }; return a; }
inline auto other() { OTHER return 0; }
void probe() { g(get()); }
";
    let key = |earlier: &str, other: &str| {
        let source = base.replace("EARLIER", earlier).replace("OTHER", other);
        let key = entity_key_in("wrk-closure", &source, "g(get())", "g", RefRole::Expr);
        assert!(key.is_ok(), "{source}: {key:?}");
        key
    };
    let plain = key("", "");
    let same = "{ auto z = []{ return 2; }; (void)z; }";
    assert_ne!(key(same, ""), plain, "an earlier same-signature lambda renumbers");
    assert_ne!(key("auto z = []{ return 2; }; (void)z;", ""), plain);
    let other_sig = "{ auto z = [](int i){ return i; }; (void)z; }";
    assert_eq!(key(other_sig, ""), plain, "another signature has its own numbering");
    let other_context = "auto z = []{ return 2; }; (void)z;";
    assert_eq!(key("", other_context), plain, "another inline function numbers apart");
    for context in [
        "inline auto var = []{ return 2; };",
        "struct M { static inline auto member = []{ return 2; }; };",
    ] {
        let source = format!("{context}\n{}", base.replace("EARLIER ", "").replace("OTHER", ""));
        let key = entity_key_in("wrk-closure", &source, "g(get())", "g", RefRole::Expr);
        assert_eq!(key, plain, "{context}: another context numbers apart");
    }
    let later = base
        .replace("EARLIER ", "")
        .replace("return a; }", "auto y = []{ return 3; }; (void)y; return a; }");
    let later = later.replace("OTHER", "");
    assert_eq!(
        entity_key_in("wrk-closure", &later, "g(get())", "g", RefRole::Expr),
        plain,
        "a later one does not"
    );
    // In a default argument the numbering restarts per argument; the
    // parameter's position is part of the key.
    let arg = "template <class T> int g(T) { return 0; }
struct S { int use(int x = (EARLIER g([]{ return 1; })), int y = OTHER0) { return x + y; } };
void probe() { S().use(); }
";
    let key = |earlier: &str, other: &str| {
        let source = arg.replace("EARLIER", earlier).replace("OTHER", other);
        let key = entity_key_in("wrk-closure-arg", &source, " g([", "g", RefRole::Expr);
        assert!(key.is_ok(), "{source}: {key:?}");
        key
    };
    let plain = key("", "");
    assert_ne!(key("[]{ return 2; }(),", ""), plain, "same argument, earlier lambda");
    assert_eq!(key("", "g([]{ return 1; }) + "), plain, "another argument numbers apart");
    // A default member initializer numbers per member: an earlier lambda in
    // the same initializer counts, one in another member's does not.
    let nsdmi = "template <class T> int g(T) { return 0; }
struct S { int y = OTHER; int x = (EARLIER g([]{ return 1; })); };
void probe() { S s; (void)s; }
";
    let key = |earlier: &str, other: &str| {
        let source = nsdmi.replace("EARLIER", earlier).replace("OTHER", other);
        let key = entity_key_in("wrk-closure-nsdmi", &source, " g([", "g", RefRole::Expr);
        assert!(key.is_ok(), "{source}: {key:?}");
        key
    };
    let plain = key("", "0");
    assert_ne!(key("[]{ return 2; }(),", "0"), plain, "same initializer, earlier lambda");
    assert_eq!(key("", "([]{ return 2; }(), 0)"), plain, "another member numbers apart");
    // A lambda nested in an earlier lambda's body is numbered in that
    // body, not in the enclosing function.
    let nested = "template <class T> int g(T) { return 0; }
inline auto get() { EARLIER auto a = []{ return 1; }; return a; }
void probe() { g(get()); }
";
    let key = |earlier: &str| {
        let source = nested.replace("EARLIER", earlier);
        entity_key_in("wrk-closure-nested", &source, "g(get())", "g", RefRole::Expr)
    };
    let inner = "auto w = [](int){ auto in = []{ return 2; }; return in(); }; (void)w;";
    assert!(key("").is_ok());
    assert_eq!(key(inner), key(""), "a lambda in another lambda's body does not count");
}

/// A closure's numbering identity for the K1 oracle: its stream's key, the
/// stream's module attachment, its `<lambda-sig>` and its number.
type StreamAbi = (Answer, Option<String>, String, u32);

/// The keys and numbering identities of every closure type whose
/// lambda-expression starts at the first `[]{ return 1; }` of `source`,
/// sorted by key.
fn target_closures(source: &str) -> (Vec<Answer>, Vec<StreamAbi>) {
    let dir = scratch("wrk-closures");
    let src = dir.join("closures.cpp");
    std::fs::write(&src, source).unwrap();
    parse(&src, |fe| {
        let ast = fe.ast;
        let at = source.find("[]{ return 1; }").expect("a target lambda") as u32;
        let main = fe.main_file.unwrap();
        let mut pairs: Vec<(Answer, StreamAbi)> = ast
            .decls
            .ids()
            .filter(|&d| ast.first(d) == d && ast.closure_lambda(d).is_some())
            .filter(|&d| fe.sm.offset_of(ast.decls.get(d).loc()) == Some((main, at)))
            .map(|d| {
                let key =
                    decl_identity_key_or_reason(ast, fe.sm, d, None).map_err(NoKeyReason::from);
                let abi = closure_abi(ast, d).expect("a closure with a call operator");
                let stream = decl_identity_key_or_reason(ast, fe.sm, abi.stream, None)
                    .map_err(NoKeyReason::from);
                (key, (stream, abi.module, abi.sig, abi.number))
            })
            .collect();
        pairs.sort_unstable_by_key(|p| format!("{p:?}"));
        pairs.into_iter().unzip()
    })
}

/// The keys of every closure type whose lambda-expression starts at the
/// first `[]{ return 1; }` of `source`: the pattern's and each
/// instantiation's, sorted.
fn target_closure_keys(source: &str) -> Vec<Answer> {
    closure_keys_at(source, "[]{ return 1; }")
}

/// [`target_closure_keys`] for the lambda-expression `target`.
fn closure_keys_at(source: &str, target: &str) -> Vec<Answer> {
    let dir = scratch("wrk-closures");
    let src = dir.join("closures.cpp");
    std::fs::write(&src, source).unwrap();
    parse(&src, |fe| {
        let ast = fe.ast;
        let at = source.find(target).expect("a target lambda") as u32;
        let main = fe.main_file.unwrap();
        let mut keys: Vec<Answer> = ast
            .decls
            .ids()
            .filter(|&d| ast.first(d) == d && ast.closure_lambda(d).is_some())
            .filter(|&d| fe.sm.offset_of(ast.decls.get(d).loc()) == Some((main, at)))
            .map(|d| decl_identity_key_or_reason(ast, fe.sm, d, None).map_err(NoKeyReason::from))
            .collect();
        keys.sort_unstable_by_key(|k| format!("{k:?}"));
        keys
    })
}

/// An edit to a closure context: placeholder substitutions, and whether
/// they change the target closure's key.
type Variant = (&'static [(&'static str, &'static str)], bool);

/// Every numbering context sema gives a closure (`lambda_numbering_context`
/// and `number_lambda` in the `kiln_sema` lambda module): a name, a source
/// with placeholders, and edits that change the target closure's key
/// (`true`) or keep it (`false`). The target is the lambda `[]{ return 1;
/// }`; `[]{ return 2; }` has its signature, `[](int){ return 2; }` another
/// (spec/ast.md §18.12.10).
static CLOSURE_CONTEXTS: &[(&str, &str, &[Variant])] = &[
    (
        "inline function body",
        "inline auto get() { A auto t = []{ return 1; }; return t; }
inline auto other() { B return 0; }
auto use = get();",
        &[
            (&[("A", SAME)], true),
            (&[("A", "{ { auto z = []{ return 2; }; (void)z; } }")], true),
            (&[("A", "auto z = [](int){ return 2; }; (void)z;")], false),
            (&[("B", SAME)], false),
            (&[("A", "auto w = [](int){ auto in = []{ return 2; }; return in(); }; (void)w;")], false),
            (&[("A", "auto w = [](int i = []{ return 2; }()) { return i; }; (void)w;")], true),
            (&[("A", "(void)requires { []{ return 2; }(); };")], false),
        ],
    ),
    (
        "a lambda's body and its noexcept-specifier",
        "inline auto get() { B auto w = [](int) A1 { A2 auto t = []{ return 1; }; return t; }; return w(0); }
auto use = get();",
        &[
            (&[("A2", SAME)], true),
            (&[("A1", "noexcept(noexcept([]{ return 2; }()))")], true),
            (&[("B", SAME)], false),
        ],
    ),
    (
        "function template body, instantiated",
        "template <class T> auto get() { A auto t = []{ return 1; }; return t; }
template <class T> auto other() { B return 0; }
auto use = get<int>();",
        &[
            (&[("A", SAME)], true),
            (&[("B", SAME)], false),
            (&[("A", "(void)requires { []{ return 2; }(); };")], true),
        ],
    ),
    (
        "inline variable initializer",
        "inline int y = B 0;
inline auto v = (A []{ return 1; });",
        &[(&[("A", "[]{ return 2; }(),")], true), (&[("B", "([]{ return 2; }(), 0) +")], false)],
    ),
    (
        "variable template initializer, instantiated",
        "template <class T> inline int y = B 0;
template <class T> inline auto v = (A []{ return 1; });
auto use = v<int>;",
        &[(&[("A", "[]{ return 2; }(),")], true), (&[("B", "([]{ return 2; }(), 0) +")], false)],
    ),
    (
        "static data member initializer",
        "struct M { static inline int y = B 0; static inline auto v = (A []{ return 1; }); };",
        &[(&[("A", "[]{ return 2; }(),")], true), (&[("B", "([]{ return 2; }(), 0) +")], false)],
    ),
    (
        "default member initializer",
        "struct S { int y = B 0; int x = (A []{ return 1; }()); };",
        &[(&[("A", "[]{ return 2; }(),")], true), (&[("B", "([]{ return 2; }(), 0) +")], false)],
    ),
    (
        "default member initializer of a class template, instantiated",
        "template <class T> struct S { int y = B 0; int x = (A []{ return 1; }()); };
S<int> s;",
        &[(&[("A", "[]{ return 2; }(),")], true), (&[("B", "([]{ return 2; }(), 0) +")], true)],
    ),
    (
        "default argument of a member function",
        "struct S { int use(int y = B 0, int x = (A []{ return 1; }())) { C return x + y; } };",
        &[
            (&[("A", "[]{ return 2; }(),")], true),
            (&[("B", "([]{ return 2; }(), 0) +")], false),
            (&[("C", SAME)], false),
        ],
    ),
    (
        "enumerator initializers of an enumeration in a class template",
        "template <class T> struct S { int y = C 0; enum P { a = B 0, b = (A []{ return 1; }()) }; enum Q { c = E 0 }; };
int x = S<int>::b;",
        &[
            (&[("A", "[]{ return 2; }(),")], true),
            (&[("B", "([]{ return 2; }(), 0) +")], true),
            (&[("C", "([]{ return 2; }(), 0) +")], false),
            (&[("E", "([]{ return 2; }(), 0) +")], false),
        ],
    ),
    (
        "class template member declaration (static_assert)",
        "template <class T> struct K { B static_assert((A []{ return 1; }())); };
template <class T> struct D { E };
K<int> k;",
        &[
            (&[("A", "[]{ return 2; }(),")], true),
            (&[("B", "static_assert([]{ return 2; }());")], true),
            (&[("E", "static_assert([]{ return 2; }());")], false),
        ],
    ),
];

/// An earlier lambda with the target's signature, as a statement.
const SAME: &str = "auto z = []{ return 2; }; (void)z;";

/// `template` of [`CLOSURE_CONTEXTS`] with `subs` substituted and the other
/// placeholders removed.
fn fill_context(template: &str, subs: &[(&str, &str)]) -> String {
    let mut source = template.to_owned();
    for &(k, v) in subs {
        source = source.replacen(&format!("{k} "), &format!("{v} "), 1);
    }
    for k in ["A1 ", "A2 ", "A ", "B ", "C ", "E "] {
        // Placeholders are whole words followed by a space; no other word
        // in a template is a placeholder's name.
        source = source.replacen(k, "", 1);
    }
    source
}

/// Each edit changes the target closures' keys as written, and exactly when
/// it changes their numbering stream's key, attachment, `<lambda-sig>` or
/// number (the K1 oracle, spec/ast.md §18.12.10).
#[test]
fn closure_numbering_contexts() {
    for &(name, template, variants) in CLOSURE_CONTEXTS {
        let (plain, plain_abi) = target_closures(&fill_context(template, &[]));
        assert!(!plain.is_empty() && plain.iter().any(Result::is_ok), "{name}: {plain:?}");
        for &(subs, changes) in variants {
            let source = fill_context(template, subs);
            let (keys, abi) = target_closures(&source);
            assert_eq!(keys.len(), plain.len(), "{name}: {source}");
            assert_eq!(keys != plain, changes, "{name}: {source}\n{keys:?}\n{plain:?}");
            assert_eq!(abi != plain_abi, changes, "{name}: {source}\n{abi:?}\n{plain_abi:?}");
        }
    }
}

/// Closures sema leaves unnumbered, and closures owned by a template
/// parameter or a local enumeration, have no key, so no ordinal (spec/ast.md
/// §18.12.10).
#[test]
fn closures_without_a_number_have_no_key() {
    for &(source, why) in NO_KEY_CLOSURES {
        assert_eq!(target_closure_keys(source), why, "{source}");
    }
}

/// K3: a closure numbered in a function template specialization's
/// signature answers its owner's reason when the owner has no key (a
/// template parameter, a function parameter, for a closure in its type),
/// and `Unsupported` otherwise, also when its owner's encoding comes back
/// to the closure (a return type)
/// (spec/ast.md §18.12.10).
#[test]
fn closure_reasons_take_the_owner_first() {
    const UNSUPPORTED: Answer = Err(NoKeyReason::Unsupported);
    // Each target closure answers `why` or one of `also`.
    for (source, why, also) in [
        (
            "template <class T, decltype([]{ return 1; }) V = {}> int nttp(T) { return V(); }
int use() { return nttp(1); }",
            Err(NoKeyReason::TemplateParameter),
            &[UNNUMBERED][..],
        ),
        // The closure numbered as the explicit argument is substituted is
        // owned by the parameter (`Local`); the one numbered when the call
        // deduces reaches itself through its owner (a cycle).
        (
            "template <class T> int par(T, decltype([]{ return 1; }) c = {}) { return c(); }
int use() { return par<int>(1); }",
            Err(NoKeyReason::Local),
            &[UNNUMBERED, UNSUPPORTED],
        ),
        (
            "template <class T> auto ret(T) -> decltype([]{ return 1; }) { return {}; }
int use() { ret(1); return 0; }",
            UNSUPPORTED,
            &[UNNUMBERED],
        ),
    ] {
        let keys = target_closure_keys(source);
        assert!(keys.contains(&why), "{source}\n{keys:?}");
        assert!(keys.iter().all(|k| *k == why || also.contains(k)), "{source}\n{keys:?}");
    }
}

const UNNUMBERED: Answer = Err(NoKeyReason::UnnumberedLambda);

/// Closures with no key, and the answers of the target closures.
const NO_KEY_CLOSURES: &[(&str, &[Answer])] = &[
    ("inline int use(int x = []{ return 1; }()) { return x; }", &[UNNUMBERED]),
    ("int f() { auto t = []{ return 1; }; return t(); }", &[UNNUMBERED]),
    ("int v = []{ return 1; }();", &[UNNUMBERED]),
    ("decltype([]{ return 1; }) v;", &[UNNUMBERED]),
    ("enum E { a = 0, b = []{ return 1; }() };", &[UNNUMBERED]),
    ("struct S { enum class E { a = 0, b = []{ return 1; }() }; };", &[UNNUMBERED]),
    (
        "template <class T> concept K = requires { []{ return 1; }(); }; bool c = K<int>;",
        &[UNNUMBERED, UNNUMBERED],
    ),
    (
        "namespace n { template <class T = decltype([]{ return 1; })> int t() { return 0; } }
int use = n::t();",
        &[Err(NoKeyReason::TemplateParameter), UNNUMBERED],
    ),
    (
        "inline int f() { enum E { a = 0, b = []{ return 1; }() }; return b; }",
        &[Err(NoKeyReason::Local)],
    ),
];

/// Sibling ordinal (2): an unnamed unscoped enumeration without a typedef
/// name for linkage is named by its first enumerator ([dcl.enum]), so an
/// enumerator inserted before the first changes the keys of the enum and
/// all its enumerators; one inserted after does not (spec/ast.md
/// §18.12.10).
#[test]
fn unnamed_enum_keys_follow_the_first_enumerator() {
    let base = "namespace e { enum { ENUMERATORS }; }
void probe() { int x = e::B; (void)x; }
";
    let key = |enumerators: &str| {
        let source = base.replace("ENUMERATORS", enumerators);
        let key = entity_key_in("wrk-enum", &source, "e::B", "B", RefRole::Expr);
        assert!(key.is_ok(), "{source}: {key:?}");
        key
    };
    let plain = key("A, B");
    assert_ne!(key("Z, A, B"), plain, "a new first enumerator renames the enum");
    assert_eq!(key("A, B, C"), plain, "a later enumerator does not");
    // With a typedef name for linkage the enumerators do not matter.
    let named = "namespace e { typedef enum { ENUMERATORS } E; }
void probe() { int x = e::B; (void)x; }
";
    let key = |enumerators: &str| {
        let source = named.replace("ENUMERATORS", enumerators);
        entity_key_in("wrk-enum-typedef", &source, "e::B", "B", RefRole::Expr)
    };
    assert!(key("A, B").is_ok());
    assert_eq!(key("Z, A, B"), key("A, B"));
}

/// Sibling ordinal (3): an unnamed class is named by the first typedef
/// name its declaration declares for it ([dcl.typedef]/9); a declarator
/// before it changes the key, a later alias does not (spec/ast.md
/// §18.12.10).
#[test]
fn unnamed_class_keys_follow_the_first_typedef_name() {
    let base = "namespace e { typedef struct { int m; } DECLARATORS; }
void probe() { e::B b; b.m = 1; }
";
    let key = |declarators: &str| {
        let source = base.replace("DECLARATORS", declarators);
        let key = entity_key_in("wrk-typedef", &source, "b.m", "m", RefRole::Member);
        assert!(key.is_ok(), "{source}: {key:?}");
        key
    };
    let plain = key("B");
    assert_ne!(key("A, B"), plain, "a new first typedef name renames the class");
    assert_eq!(key("B, C"), plain, "a later one does not");
}

/// No other ordinal: a member of an anonymous union or of an unnamed
/// class without a typedef name has no key (`UnnamedClass`), rather than
/// one numbered among its siblings, so inserting another such class before
/// it cannot change a key (spec/ast.md §18.12.10).
#[test]
fn anonymous_classes_have_no_key_rather_than_an_ordinal() {
    let union = "struct S { EARLIER union { int u; float f; }; };
void probe() { S s; s.u = 1; }
";
    let unnamed = "EARLIER struct { int m; } obj;
void probe() { obj.m = 1; }
";
    for (source, earlier, marker, name) in [
        (union, "union { int v; };", "s.u", "u"),
        (unnamed, "struct { int n; } other;", "obj.m", "m"),
    ] {
        for earlier in ["", earlier] {
            let source = source.replace("EARLIER", earlier);
            let key = entity_key_in("wrk-anon", &source, marker, name, RefRole::Member);
            assert_eq!(key, Err(NoKeyReason::UnnamedClass), "{source}");
        }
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
        measure_targets(fe, &k, elapsed);
        measure_formed(fe, &k);
    });
}

/// The formed-type part of [`measure_a_large_unit`] (WP-5450): the
/// record's rows and bytes, the answers, and the encoder runs and pool
/// keys the formed classes add.
fn measure_formed(fe: &FrontEnd<'_, '_>, k: &WrittenRefKeys) {
    let ast = fe.ast;
    let mem = ast.written_refs.formed_mem_row();
    let mut answers = std::collections::BTreeMap::<String, usize>::new();
    for f in &k.formed {
        let name = match f.key {
            Ok(_) => "key".to_owned(),
            Err(e) => format!("{e:?}"),
        };
        *answers.entry(name).or_default() += 1;
    }
    let mut anchors = FxHashSet::default();
    for (_, r) in ast.written_refs.iter() {
        for d in [r.entity, r.found].into_iter().flatten() {
            anchors.insert(if ast.shadow_using(d).is_some() { d } else { ast.entity_key(d) });
        }
        if let Some(Ok(IdentityTarget::Aliased(t) | IdentityTarget::Template(t))) =
            r.entity.map(|d| decl_identity_target(ast, d))
        {
            anchors.insert(if ast.shadow_using(t).is_some() { t } else { ast.entity_key(t) });
        }
    }
    let start = std::time::Instant::now();
    let mut added = FxHashSet::default();
    let mut added_bytes = 0usize;
    for (_, f) in ast.written_refs.formed_rows() {
        let FormedType::Class(d) = f else { continue };
        let anchor = if ast.shadow_using(d).is_some() { d } else { ast.entity_key(d) };
        if !anchors.contains(&anchor) && added.insert(anchor) {
            added_bytes += decl_identity_key(ast, fe.sm, d, None).map_or(0, |b| b.len());
        }
    }
    let formed_pass = start.elapsed();
    let classes =
        ast.written_refs.formed_rows().filter(|(_, f)| matches!(f, FormedType::Class(_))).count();
    eprintln!(
        "formed rows {} (classes {classes}) record {:?} live bytes, {:?} reserved; \
         added encoder runs {} added key bytes {added_bytes} formed encoding {formed_pass:?} \
         side vector bytes {} ({} per entry)",
        k.formed.len(),
        mem.as_ref().map(|m| m.live_bytes),
        mem.as_ref().map(|m| m.reserved_bytes),
        added.len(),
        k.formed.len() * size_of::<FormedKey>(),
        size_of::<FormedKey>(),
    );
    eprintln!("{answers:#?}");
    let mut roles = std::collections::BTreeMap::<String, [usize; 2]>::new();
    for f in &k.formed {
        let e = roles.entry(format!("{:?}", ast.written_refs.get(f.row).role)).or_default();
        e[usize::from(f.key.is_ok())] += 1;
    }
    eprintln!("by role [no key, key]: {roles:#?}");
}

/// The alias-target part of [`measure_a_large_unit`].
fn measure_targets(fe: &FrontEnd<'_, '_>, k: &WrittenRefKeys, elapsed: std::time::Duration) {
    {
        // The alias-target pass on its own: the rule over every entity row,
        // plus the encoder runs for targets whose anchor no entity or found
        // has. The query without it is the difference.
        let ast = fe.ast;
        let start = std::time::Instant::now();
        let mut anchors = FxHashSet::default();
        for (_, r) in ast.written_refs.iter() {
            for d in [r.entity, r.found].into_iter().flatten() {
                anchors.insert(if ast.shadow_using(d).is_some() { d } else { ast.entity_key(d) });
            }
        }
        let mut target_rows = std::collections::BTreeMap::<String, usize>::new();
        let mut distinct = FxHashSet::default();
        let mut added_runs = 0usize;
        for (_, r) in ast.written_refs.iter() {
            let Some(d) = r.entity else { continue };
            let name = match decl_identity_target(ast, d) {
                Ok(IdentityTarget::Direct(_)) => continue,
                Ok(IdentityTarget::Aliased(t) | IdentityTarget::Template(t)) => {
                    let anchor = if ast.shadow_using(t).is_some() { t } else { ast.entity_key(t) };
                    if distinct.insert(anchor) && !anchors.contains(&anchor) {
                        added_runs += 1;
                        std::hint::black_box(decl_identity_key_or_reason(ast, fe.sm, t, None).ok());
                    }
                    "target".to_owned()
                }
                Err(why) => format!("{why:?}"),
            };
            *target_rows.entry(name).or_default() += 1;
        }
        let target_pass = start.elapsed();
        // The pool also deduplicates by bytes; count the keyed anchors to
        // see whether two anchors ever shared a key.
        let keyed_anchors = anchors
            .iter()
            .chain(distinct.iter().filter(|a| !anchors.contains(a)))
            .filter(|&&a| decl_identity_key(ast, fe.sm, a, None).is_some())
            .count();
        eprintln!("keyed anchors {keyed_anchors} pool {}", k.pool.len());
        let mut target_keys = std::collections::BTreeMap::<String, usize>::new();
        for t in &k.targets {
            let name = match t.key {
                Ok(_) if t.template_only => "key (template only)".to_owned(),
                Ok(_) => "key".to_owned(),
                Err(e) => format!("{e:?}"),
            };
            *target_keys.entry(name).or_default() += 1;
        }
        let entity_found: FxHashSet<u32> =
            k.rows.iter().flat_map(|r| [r.entity, r.found]).filter_map(Result::ok).collect();
        let target_only: FxHashSet<u32> = k
            .targets
            .iter()
            .filter_map(|t| t.key.ok())
            .filter(|i| !entity_found.contains(i))
            .collect();
        eprintln!(
            "alias rows {} distinct target anchors {} added encoder runs {added_runs} \
             added pool keys {} side vector bytes {} ({} per entry) target pass {target_pass:?} \
             query without the target pass ~{:?}",
            k.targets.len(),
            distinct.len(),
            target_only.len(),
            k.targets.len() * size_of::<AliasTarget>(),
            size_of::<AliasTarget>(),
            elapsed.saturating_sub(target_pass),
        );
        eprintln!("{target_rows:#?}\n{target_keys:#?}");
    }
}

/// Two declarations the encoder anchors apart can have one key: each
/// redeclaration of a using-declaration has its own shadow, keyed as itself
/// with the same bytes. The pool holds those bytes once, and both rows get
/// its index (spec/ast.md §18.12.10).
#[test]
fn distinct_anchors_with_one_key_share_one_pool_entry() {
    let dir = scratch("wrk-bytes");
    let src = dir.join("bytes.cpp");
    let s = "namespace n { void f(); struct C {}; }
namespace v { using n::f; using n::C; }
void a() { v::f(); v::C c; }
namespace v { using n::f; using n::C; }
void b() { v::f(); v::C c; }
";
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let ast = fe.ast;
        for (marker, name, role) in
            [("() { v::f", "f", RefRole::Expr), ("() { v::f(); v::C", "C", RefRole::Type)]
        {
            let [first, second] = ["a", "b"].map(|function| {
                let id = row_at(fe, s, &format!("{function}{marker}"), name, role);
                (ast.written_refs.get(id).found.unwrap(), k.row(id).found)
            });
            assert_ne!(first.0, second.0, "{name}: two shadows, two anchors");
            assert!(ast.shadow_using(first.0).is_some() && ast.shadow_using(second.0).is_some());
            assert!(first.1.is_ok());
            assert_eq!(first.1, second.1, "{name}: one pool entry");
        }
        // n, v, f, C, the two shadow keys: six entries for eight runs.
        assert_eq!(k.encoder_runs, 8);
        assert_eq!(k.pool.len(), 6);
    });
}

/// The ABI numbering identity of one closure type: the entity it is
/// numbered in (its mangling context, else its semantic context past
/// linkage specifications and export declarations), that stream's
/// module attachment when it is a namespace or the translation unit, its
/// `<lambda-sig>` and its number (spec/sema-lambda.md §3.5).
#[derive(Debug, PartialEq, Eq)]
struct AbiClosure {
    stream: DeclId,
    module: Option<String>,
    sig: String,
    number: u32,
}

/// One closure type of a parse: where its lambda starts, its key, its ABI
/// identity and, outside a template pattern, its call operator's
/// mangled name.
#[derive(Debug)]
struct ClosureProbe {
    text: String,
    key: Answer,
    abi: AbiClosure,
    mangled: Option<String>,
    /// The closure's owner or numbering-context entity answers
    /// `UnnumberedLambda`, or a call-operator parameter has the type of an
    /// unnumbered closure.
    reaches_unnumbered: bool,
}

/// The numbering identity of closure type `d` (`None` when `d` is not a
/// closure type or has no call operator).
fn closure_abi(ast: &Ast, d: DeclId) -> Option<AbiClosure> {
    use kiln_ast::decl::DeclKind;
    let data = ast.exprs.lambdas.get(ast.closure_lambda(d)?);
    let call = data.call_op?;
    let mut stream =
        data.mangling.context.unwrap_or_else(|| ast.decls.get(d).ctx().unwrap_or(ast.tu));
    while matches!(ast.decls.get(stream).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
        stream = ast.decls.get(stream).ctx().unwrap_or(ast.tu);
    }
    let module =
        matches!(ast.decls.get(stream).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            .then(|| ast.module_attachment(d).map(str::to_owned))
            .flatten();
    Some(AbiClosure {
        stream: ast.entity_key(stream),
        module,
        sig: kiln_abi::mangle::lambda_sig(ast, call),
        number: data.mangling.number,
    })
}

fn closure_probes(fe: &FrontEnd<'_, '_>, source: &str) -> Vec<ClosureProbe> {
    use kiln_abi::mangle::{AnonIds, mangle_decl};
    use kiln_ast::decl::DeclFlags;
    let ast = fe.ast;
    let main = fe.main_file.unwrap();
    let mut out = Vec::new();
    for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
        let Some(abi) = closure_abi(ast, d) else { continue };
        let call = ast.closure_lambda(d).and_then(|l| ast.exprs.lambdas.get(l).call_op).unwrap();
        // Outside a template pattern the call operator has a symbol.
        let templated = [d, call].iter().any(|&x| ast.decls.get(x).has(DeclFlags::DEPENDENT_CTX))
            || ast.described_template(call).is_some();
        let mangled = (!templated && abi.number != 0)
            .then(|| mangle_decl(ast, &mut AnonIds::new().with_clang_compat(22), call));
        let text = match fe.sm.offset_of(ast.decls.get(d).loc()) {
            Some((file, at)) if file == main => {
                let at = at as usize;
                format!("@{at} {}", &source[at..source.len().min(at + 16)])
            }
            _ => "(elsewhere)".to_owned(),
        };
        let key = decl_identity_key_or_reason(ast, fe.sm, d, None).map_err(NoKeyReason::from);
        let unnumbered = |x: DeclId| {
            matches!(
                decl_identity_key_or_reason(ast, fe.sm, x, None).map_err(NoKeyReason::from),
                Err(NoKeyReason::UnnumberedLambda)
            )
        };
        let params = ast.decls.function(call).map(|f| f.params);
        let reaches_unnumbered = ast.closure_owner(d).is_some_and(unnumbered)
            || unnumbered(abi.stream)
            || params.is_some_and(|ps| {
                ast.lists.iter::<DeclId>(ps).any(|p| {
                    ast.decls.get(p).ty().and_then(|t| ast.types.as_record(t)).is_some_and(|c| {
                        ast.closure_lambda(c)
                            .is_some_and(|l| ast.exprs.lambdas.get(l).mangling.number == 0)
                    })
                })
            });
        out.push(ClosureProbe { text, key, abi, mangled, reaches_unnumbered });
    }
    out
}

/// The K1 and K2 violations among `probes` (spec/ast.md §18.12.10): a
/// closure whose number and `UnnumberedLambda` disagree, and two closures
/// with equal keys but another numbering stream, attachment, signature or
/// number, or (outside templates) another call operator symbol.
fn closure_key_violations(probes: &[ClosureProbe]) -> Vec<String> {
    let mut bad = Vec::new();
    for p in probes {
        // K2: number 0 answers `UnnumberedLambda`; a numbered closure
        // answers it only through an unnumbered closure its key reaches.
        let unnumbered = matches!(p.key, Err(NoKeyReason::UnnumberedLambda));
        if (p.abi.number == 0 && !unnumbered)
            || (p.abi.number != 0 && unnumbered && !p.reaches_unnumbered)
        {
            bad.push(format!(
                "K2: {} number {} key {:?}",
                p.text,
                p.abi.number,
                p.key.as_ref().map(|k| hash(k))
            ));
        }
    }
    for (i, a) in probes.iter().enumerate() {
        for b in &probes[i + 1..] {
            let (Ok(ka), Ok(kb)) = (&a.key, &b.key) else { continue };
            if ka != kb {
                continue;
            }
            if a.abi != b.abi {
                bad.push(format!(
                    "K1: {} and {} share key {}: {:?} vs {:?}",
                    a.text,
                    b.text,
                    hash(ka),
                    a.abi,
                    b.abi
                ));
            } else if let (Some(ma), Some(mb)) = (&a.mangled, &b.mangled)
                && ma != mb
            {
                bad.push(format!(
                    "K1: {} and {} share key {}: {ma} vs {mb}",
                    a.text,
                    b.text,
                    hash(ka)
                ));
            }
        }
    }
    bad
}

fn hash(bytes: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    format!("{:016x}/{}B", h.finish(), bytes.len())
}

/// Probes C1-C6 of the WP-5445 design review: each holds two closures with
/// one owner and two numbering streams, so different ABI names. Equal keys
/// for them break K1 (spec/ast.md §18.12.10).
const CLOSURE_PROBES: &[(&str, &str)] = &[
    (
        "C1",
        "template <class T> int g(T) { return 0; }
template <class T> struct S { auto f() -> decltype([]{ return 1; }) { auto b = []{ return 2; }; g(b); return {}; } };
int use() { S<int> s; return g(s.f()); }",
    ),
    (
        "C2",
        "template <class T> int g(T) { return 0; }
namespace n { template <class T> inline int v = g(decltype([]{ return 2; }){}) + g([]{ return 1; }); }
int use() { return n::v<int>; }",
    ),
    (
        "C3",
        "template <class T> int g(T) { return 0; }
template <class T> struct S { int x = g(decltype([]{ return 2; }){}) + g([]{ return 1; }); };
S<int> s;",
    ),
    (
        "C5",
        "template <class T> int g(T) { return 0; }
namespace n { template <class T> using A = decltype([]{ return 1; }); }
inline int f1() { return g(n::A<int>{}); }
inline int f2() { return g(n::A<int>{}); }
int use() { return f1() + f2(); }",
    ),
    (
        "C6",
        "inline int get() { auto z = []{ return 2; }; auto w = [](int) noexcept(noexcept([]{ return 2; }())) { return 0; }; return z() + w(0); }
int use() { return get(); }",
    ),
];

/// The review's sites of closures numbered outside their owner's stream or
/// with no key: a default template argument (owned by the template
/// parameter) next to a later class-stream closure; a function template's
/// signature (numbered in the pattern, in substitution order: Unsupported);
/// a lambda's parameter clause in a non-inline function; a requirement in a
/// deferred noexcept-specifier.
const CLOSURE_SITES: &[(&str, &str)] = &[
    (
        "member template default argument",
        "template <class T> struct S {
  template <class U = decltype([]{ return 1; })> static int m() { return 0; }
  using L = decltype([]{ return 2; });
};
template struct S<int>;
int use() { return S<int>::m(); }",
    ),
    (
        "function template signature",
        "template <class T> auto f(T) -> decltype([]{ return 1; }) { return {}; }
int use() { f(1); f(2.0); return 0; }",
    ),
    (
        "lambda parameter clause",
        "int f() { auto w = [](int x = []{ return 1; }()) { return x; }; return w(); }",
    ),
    (
        "requirement in a deferred noexcept-specifier",
        "template <class T> struct S { void f() noexcept(requires { []{ return 1; }(); }) {} };
void use() { S<int>().f(); }",
    ),
];

/// The in-tree mangling and codegen tests of closures (`tests/mangle/*lambda*`,
/// `tests/codegen/lambda*`) and the conformance tests of lambda-expressions
/// (`tests/conformance/expr.prim.lambda*/`, WP-5450) with their `//@ std:`
/// and `//@ args:`; a test needing a PCH, a module or another unit is left
/// out.
fn lambda_test_files() -> Vec<(String, Vec<String>, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let mut out = Vec::new();
    for (dir, wanted) in [
        ("mangle", "lambda"),
        ("codegen", "lambda"),
        ("conformance/expr.prim.lambda", ""),
        ("conformance/expr.prim.lambda.capture", ""),
        ("conformance/expr.prim.lambda.closure", ""),
    ] {
        let mut files: Vec<_> = std::fs::read_dir(root.join(dir))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                let name = p.file_name().unwrap().to_str().unwrap();
                p.extension().is_some_and(|x| x == "cpp")
                    && if dir == "mangle" {
                        name.contains(wanted)
                    } else {
                        name.starts_with(wanted)
                    }
            })
            .collect();
        files.sort();
        for path in files {
            let source = std::fs::read_to_string(&path).unwrap();
            if ["//@ pch:", "//@ module", "//@ unit", "//@ clang-unit"]
                .iter()
                .any(|d| source.contains(d))
            {
                continue;
            }
            let args = source
                .lines()
                .filter_map(|l| {
                    l.strip_prefix("//@ args:")
                        .map(str::to_owned)
                        .or_else(|| Some(format!("-std={}", l.strip_prefix("//@ std:")?.trim())))
                })
                .flat_map(|a| a.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
                .collect();
            out.push((path.to_str().unwrap().to_owned(), args, source));
        }
    }
    out
}

/// K1: equal closure keys mean one numbering stream, attachment,
/// `<lambda-sig>` and number, so one ABI closure name (outside templates,
/// one call-operator symbol); K2: a closure has no number exactly when its
/// answer is `UnnumberedLambda` (spec/ast.md §18.12.10). The corpus: every
/// source and variant of [`CLOSURE_CONTEXTS`], [`NO_KEY_CLOSURES`],
/// [`CLOSURE_PROBES`], [`CLOSURE_SITES`], [`CLOSURE_SHAPES`] at C++17 and
/// at the default level, and the in-tree lambda mangling and codegen tests
/// that parse without errors.
#[test]
fn closure_keys_determine_the_abi_name() {
    let mut corpus: Vec<(String, Vec<String>, String)> = Vec::new();
    let inline = |name: &str, args: &[&str], source: String| {
        (name.to_owned(), args.iter().map(|&a| a.to_owned()).collect::<Vec<_>>(), source)
    };
    for &(name, template, variants) in CLOSURE_CONTEXTS {
        corpus.push(inline(name, &[], fill_context(template, &[])));
        for &(subs, _) in variants {
            corpus.push(inline(name, &[], fill_context(template, subs)));
        }
    }
    for &(source, _) in NO_KEY_CLOSURES {
        corpus.push(inline("no key", &[], source.to_owned()));
    }
    for &(name, source) in CLOSURE_PROBES.iter().chain(CLOSURE_SITES) {
        corpus.push(inline(name, &[], source.to_owned()));
    }
    for &(name, source) in CLOSURE_SHAPES {
        corpus.push(inline(name, &["-std=c++17"], source.to_owned()));
        corpus.push(inline(name, &[], source.to_owned()));
    }
    let in_tree = corpus.len();
    corpus.extend(lambda_test_files());
    let (mut files, mut numbered, mut unsupported) = (0usize, 0usize, 0usize);
    let mut bad = Vec::new();
    for (i, (name, extra, source)) in corpus.iter().enumerate() {
        let dir = scratch("wrk-closure-abi");
        let src = dir.join("probe.cpp");
        std::fs::write(&src, source).unwrap();
        let mut args = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
        args.extend(extra.iter().cloned());
        args.push(src.to_str().unwrap().to_owned());
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        // Every in-tree source parses; a test file the entry refuses or
        // with errors here (it needs other flags or inputs) is left out.
        let report = match run_front_end("kiln++", &args, opts, |fe| closure_probes(fe, source)) {
            Ok(report) => report,
            Err(e) => {
                assert!(i >= in_tree, "{name}: {e:?}");
                continue;
            }
        };
        assert!(i >= in_tree || report.errors == 0, "{name}: {:?}", report.first_error);
        let Some(probes) = report.value.filter(|_| report.errors == 0) else { continue };
        files += 1;
        numbered += probes.iter().filter(|p| p.abi.number != 0).count();
        let site_unsupported =
            probes.iter().filter(|p| matches!(p.key, Err(NoKeyReason::Unsupported))).count();
        unsupported += site_unsupported;
        if name == "function template signature" {
            assert!(site_unsupported > 0, "{name}: {probes:?}");
        }
        if CLOSURE_PROBES.iter().any(|&(n, _)| n == name) {
            for p in &probes {
                let key = p.key.as_ref().map_or_else(|e| format!("{e:?}"), |k| hash(k));
                eprintln!(
                    "{name} {} key {key} #{} {}",
                    p.text,
                    p.abi.number,
                    p.mangled.as_deref().unwrap_or("-")
                );
            }
        }
        bad.extend(closure_key_violations(&probes).into_iter().map(|v| format!("{name}: {v}")));
    }
    eprintln!(
        "K1 corpus: {files} sources, {numbered} numbered closures, {unsupported} Unsupported"
    );
    // The floor keeps the loop from passing on an empty corpus.
    assert!(files >= in_tree + 40, "{files} sources parsed");
    assert!(numbered >= 600, "{numbered} numbered closures");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Shapes (a)-(g) a tooling client asked about: closures of one function
/// or class in several numbering contexts (default arguments, the body,
/// default member initializers, constructor initializers, a
/// noexcept-specifier, `static_assert`). Each runs at C++17 and at the
/// default level.
const CLOSURE_SHAPES: &[(&str, &str)] = &[
    (
        "a-member",
        "struct S { void f(int a = []{ return 1; }(), int b = []{ return 2; }()) {} };
void use() { S().f(); }",
    ),
    (
        "a-inline",
        "inline void f(int a = []{ return 1; }(), int b = []{ return 2; }()) {}
void use() { f(); }",
    ),
    ("a-plain", "void f(int a = []{ return 1; }(), int b = []{ return 2; }()) {}\nvoid use() { f(); }"),
    (
        "b-member",
        "struct S { int f(int a = []{ return 1; }()) { auto b = []{ return 2; }; return a + b(); } };
int use() { return S().f(); }",
    ),
    (
        "b-inline",
        "inline int f(int a = []{ return 1; }()) { auto b = []{ return 2; }; return a + b(); }
int use() { return f(); }",
    ),
    (
        "b-plain",
        "int f(int a = []{ return 1; }()) { auto b = []{ return 2; }; return a + b(); }
int use() { return f(); }",
    ),
    (
        "c-a",
        "template <class T> struct S { void f(int a = []{ return 1; }(), int b = []{ return 2; }()) {} };
void use() { S<int>().f(); }",
    ),
    (
        "c-b",
        "template <class T> struct S { int f(int a = []{ return 1; }()) { auto b = []{ return 2; }; return a + b(); } };
int use() { return S<int>().f(); }",
    ),
    ("d-plain", "struct S { int x = []{ return 1; }(); int y = []{ return 2; }(); };\nS s;"),
    (
        "d-template",
        "template <class T> struct S { int x = []{ return 1; }(); int y = []{ return 2; }(); };
S<int> s;",
    ),
    (
        "e-plain",
        "struct B { B(int) {} };
struct S : B { int m; S() : B([]{ return 1; }()), m([]{ return 2; }()) { auto b = []{ return 3; }; (void)b; } };
S s;",
    ),
    (
        "e-template",
        "struct B { B(int) {} };
template <class T> struct S : B { int m; S() : B([]{ return 1; }()), m([]{ return 2; }()) { auto b = []{ return 3; }; (void)b; } };
S<int> s;",
    ),
    (
        "f-inline",
        "inline void f() noexcept([]{ return true; }()) { auto b = []{ return true; }; (void)b; }
void use() { f(); }",
    ),
    (
        "f-member",
        "struct S { void f() noexcept([]{ return true; }()) { auto b = []{ return true; }; (void)b; } };
void use() { S().f(); }",
    ),
    (
        "f-template-member",
        "template <class T> struct S { void f() noexcept([]{ return true; }()) { auto b = []{ return true; }; (void)b; } };
void use() { S<int>().f(); }",
    ),
    (
        "g-class",
        "struct S { static_assert([]{ return true; }()); static constexpr bool v = []{ return true; }(); static_assert([]{ return true; }()); };",
    ),
    // Sema numbers `v`'s closure #2 in `S<int>`, where the ABI gives #1
    // (WP-5459); its key still differs from every other closure's.
    (
        "g-class-template",
        "template <class T> struct S { static_assert([]{ return true; }()); static constexpr bool v = []{ return true; }(); static_assert([]{ return true; }()); };
template struct S<int>;",
    ),
    (
        "g-namespace",
        "namespace n { static_assert([]{ return true; }()); inline bool v = []{ return true; }(); static_assert([]{ return true; }()); }",
    ),
];

/// Writes one line per declaration of every file in `KEY_DIGEST_FILES`
/// (newline-separated paths; a parse with errors is skipped) and of the
/// large unit to `KEY_DIGEST_OUT`: file, declaration index, kind, whether
/// it is a closure type, and its key's hash or no-key reason. Two runs
/// around an encoder change show which keys moved.
#[test]
#[ignore = "probe"]
fn key_digest_dump() {
    use std::fmt::Write as _;
    let (Ok(files), Ok(out)) = (std::env::var("KEY_DIGEST_FILES"), std::env::var("KEY_DIGEST_OUT"))
    else {
        return;
    };
    let dir = scratch("wrk-digest");
    let large = dir.join("large.cpp");
    std::fs::write(&large, "#include <bits/stdc++.h>\nint main() { std::vector<int> v; std::sort(v.begin(), v.end()); }\n")
        .unwrap();
    let mut jobs: Vec<(String, Vec<String>)> = vec![(
        large.to_str().unwrap().to_owned(),
        vec!["-std=c++20".to_owned(), "-stdlib=libstdc++".to_owned()],
    )];
    jobs.extend(
        std::fs::read_to_string(files).unwrap().lines().map(|f| (f.to_owned(), Vec::new())),
    );
    // The in-tree closure tests, conformance lambda files included (WP-5450).
    jobs.extend(lambda_test_files().into_iter().map(|(f, args, _)| (f, args)));
    let mut text = String::new();
    let (mut parsed, mut skipped) = (0usize, 0usize);
    for (file, flags) in jobs {
        let mut args = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
        args.extend(flags);
        args.push(file.clone());
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        let Ok(report) = run_front_end("kiln++", &args, opts, |fe| {
            let ast = fe.ast;
            let mut lines = String::new();
            for d in ast.decls.ids() {
                let key =
                    decl_identity_key_or_reason(ast, fe.sm, d, None).map_err(NoKeyReason::from);
                let closure = ast.closure_lambda(d).is_some();
                let key = key.as_ref().map_or_else(|e| format!("{e:?}"), |k| hash(k));
                // Whether `d` is declared inside a closure type, and where.
                let mut inside = false;
                let mut c = ast.decls.get(d).ctx();
                while let Some(x) = c {
                    inside |= ast.closure_lambda(x).is_some();
                    c = ast.decls.get(x).ctx();
                }
                let at =
                    fe.sm.offset_of(ast.decls.get(d).loc()).map_or_else(String::new, |(f, o)| {
                        let text = fe.sm.text(f);
                        let o = o as usize;
                        text.get(o..text.len().min(o + 40))
                            .unwrap_or_default()
                            .replace(['\n', '\t'], " ")
                    });
                let _ = writeln!(
                    lines,
                    "{}\t{}\t{:?}\t{closure}\t{key}\t{inside}\t{at}",
                    file.rsplit('/').next().unwrap_or_default(),
                    d.index(),
                    ast.decls.get(d).kind()
                );
            }
            lines
        }) else {
            skipped += 1;
            continue;
        };
        match report.value {
            Some(lines) if report.errors == 0 => {
                parsed += 1;
                text.push_str(&lines);
            }
            _ => skipped += 1,
        }
    }
    std::fs::write(out, text).unwrap();
    eprintln!("digest: {parsed} parsed, {skipped} skipped");
}

// ---------------------------------------------------------------------------
// Formed types of class and alias template-ids (spec/ast.md §18.12.10 (b),
// WP-5450).

/// The formed answer of the row of `role` at `name` in `marker`.
fn formed_at(
    fe: &FrontEnd<'_, '_>,
    keys: &WrittenRefKeys,
    source: &str,
    marker: &str,
    name: &str,
    role: RefRole,
) -> Answer {
    keys.bytes(keys.formed(row_at(fe, source, marker, name, role))).map(Box::from)
}

/// The key of the class (through pointers) of each non-dependent
/// declaration named `var` whose name is on `marker`'s line: the pattern's
/// and every instantiation's, in arena order.
fn class_keys_of(fe: &FrontEnd<'_, '_>, source: &str, marker: &str, var: &str) -> Vec<Answer> {
    let ast = fe.ast;
    let types = &ast.types;
    let at = source.find(marker).unwrap_or_else(|| panic!("{marker}"));
    let lo = source[..at].rfind('\n').map_or(0, |i| i + 1) as u32;
    let hi = source[at..].find('\n').map_or(source.len(), |i| at + i) as u32;
    let main = fe.main_file.unwrap();
    let mut out = Vec::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        let named = n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == var);
        let Some(ty) = n.ty().filter(|_| named) else { continue };
        let Some((file, off)) = fe.sm.offset_of(n.loc()) else { continue };
        if file != main || off < lo || off >= hi {
            continue;
        }
        let mut t = ty;
        while let Some(p) = types.pointee(t) {
            t = p;
        }
        if types.is_dependent(t) {
            continue;
        }
        let class = types.as_record(t).or_else(|| types.as_enum(t)).expect("a class type");
        out.push(decl_identity_key_or_reason(ast, fe.sm, class, None).map_err(NoKeyReason::from));
    }
    out
}

const FORMED: &str = r"
namespace n {
template <class T, class D = int> struct V { void h(); static int k; };
template <int N> struct A {};
template <class T> using W = V<T>;
template <class T> using WW = W<T>;
template <class T, class D = int> using WD = V<T, D>;
template <class T> using P = T*;
template <class... T> struct Pk {};
template <class... T> using PkA = Pk<T...>;
template <template <class, class> class TT> struct H { TT<int, int> x; };
enum class E {};
template <class T> using En = E;
}
using VI = n::V<int>;
n::V<int> d1;
n::V<long> d2;
n::V<int, int> d3;
n::W<int> d4;
n::WW<int> d5;
n::WD<int> d6;
n::WD<int, int> d7;
VI d8;
n::A<1 + 1> a1;
n::A<2> a2;
n::Pk<int, long> p1;
n::PkA<int, long> p2;
n::H<n::V> h1;
n::En<int> e1;
n::P<int> q1;
n::V<int>* inc;
int k1 = n::V<int>::k;
";

/// A template-id's formed key is the specialization's own key, the key of
/// its declaration's type, and the alias target of `using VI = V<int>;`
/// (spec/ast.md §18.12.10 (b)); `V<int>` and `V<long>` differ. Twin: the
/// entity key stays the template's.
#[test]
fn formed_keys_are_the_specialization_keys() {
    let dir = scratch("wrk-formed");
    let src = dir.join("formed.cpp");
    let s = FORMED;
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name, role| formed_at(fe, &k, s, marker, name, role);
        let own = |marker, var| {
            let keys = class_keys_of(fe, s, marker, var);
            assert_eq!(keys.len(), 1, "{marker}");
            keys[0].clone()
        };
        let vi = at("n::V<int> d1", "V", RefRole::Template);
        assert!(vi.is_ok());
        assert_eq!(vi, own("n::V<int> d1", "d1"));
        let vl = at("n::V<long> d2", "V", RefRole::Template);
        assert_eq!(vl, own("n::V<long> d2", "d2"));
        assert_ne!(vi, vl);
        let target = k.target(row_at(fe, s, "VI d8", "VI", RefRole::Type)).unwrap();
        assert_eq!(k.bytes(target.key).map(Box::from), vi);
        assert_eq!(at("n::V<int>::k", "V", RefRole::Nns), vi);
        assert_eq!(
            at("n::A<1 + 1>", "A", RefRole::Template),
            at("n::A<2>", "A", RefRole::Template)
        );
        assert_eq!(at("n::A<2>", "A", RefRole::Template), own("n::A<2>", "a2"));
        let p1 = at("n::Pk<int, long>", "Pk", RefRole::Template);
        assert!(p1.is_ok());
        assert_eq!(p1, at("n::PkA<int, long>", "PkA", RefRole::Template));
        assert_eq!(at("n::H<n::V>", "H", RefRole::Template), own("n::H<n::V>", "h1"));
        assert_eq!(at("n::En<int>", "En", RefRole::Template), own("n::En<int>", "e1"));
        // The twin: the row's entity is the template, one key for both.
        let entity = |marker| key_at(fe, &k, s, marker, "V", RefRole::Template).entity;
        assert_eq!(entity("n::V<int> d1"), entity("n::V<long> d2"));
        assert_ne!(k.bytes(entity("n::V<int> d1")).map(Box::from), vi);
    });
}

/// Client requirement (1): one specialization written directly, through
/// alias templates (an alias of an alias, an alias with a default) and
/// through default arguments has the same formed key bytes. Twin: another
/// argument written each way has another key.
#[test]
fn formed_is_one_key_direct_through_an_alias_and_through_default_arguments() {
    let dir = scratch("wrk-formed-one");
    let src = dir.join("one.cpp");
    let s = FORMED;
    std::fs::write(&src, s).unwrap();
    let twin = FORMED.replace("<int>", "<char>").replace("<int, int>", "<char, int>");
    let tw = dir.join("twin.cpp");
    std::fs::write(&tw, &twin).unwrap();
    let ways = |fe: &FrontEnd<'_, '_>, s: &str| {
        let k = keys(fe, None);
        let at = |var: &str, name: &str| {
            // The line declaring `var`, from its start.
            let end = s.find(&format!(" {var};")).unwrap();
            let start = s[..end].rfind('\n').unwrap() + 1;
            formed_at(fe, &k, s, &s[start..end], name, RefRole::Template)
        };
        let ways = [
            at("d1", "V"),
            at("d3", "V"),
            at("d4", "W"),
            at("d5", "WW"),
            at("d6", "WD"),
            at("d7", "WD"),
        ];
        assert!(ways[0].is_ok());
        assert!(ways.iter().all(|w| *w == ways[0]), "{ways:?}");
        ways[0].clone()
    };
    let int = parse(&src, |fe| ways(fe, s));
    let char_ = parse(&tw, |fe| ways(fe, &twin));
    assert_ne!(int, char_);
}

const FAILS: &str = r"
namespace n { template <class T> struct V {}; template <class T> struct R { struct X {}; }; }
using namespace n;
n::V<1> f1;
V<1> f2;
template <class T> struct G {
  n::V<T> g1;
  typename n::R<T>::X g2;
};
n::V<int> ok;
";

/// Client requirement (2): a failed formation and a dependent template-id
/// answer `FormedFailed` and `FormedDependent`, never a key and never
/// `NotTemplateId`, and a row that is no template-id answers
/// `NotTemplateId`. Twin: the valid template-id has a key.
#[test]
fn failed_and_dependent_never_collapse_into_a_key_or_not_template_id() {
    use NoKeyReason as R;
    let dir = scratch("wrk-formed-fail");
    let src = dir.join("fail.cpp");
    let s = FAILS;
    std::fs::write(&src, s).unwrap();
    run(&src, &[], true, |fe| {
        let k = keys(fe, None);
        let rows = |marker: &str, name: &str| {
            let at = s.find(marker).unwrap() + marker.find(name).unwrap();
            let lo = fe.sm.loc(fe.main_file.unwrap(), at as u32);
            fe.ast
                .written_refs
                .iter()
                .filter(|(_, r)| r.range.lo == lo)
                .map(|(id, _)| k.formed(id))
                .collect::<Vec<_>>()
        };
        assert_eq!(rows("n::V<1> f1", "V"), [Err(R::FormedFailed)]);
        assert_eq!(rows("V<1> f2", "V"), [Err(R::FormedFailed)]);
        assert_eq!(rows("n::V<T> g1", "V"), [Err(R::FormedDependent)]);
        assert_eq!(rows("n::R<T>::X", "R"), [Err(R::FormedDependent)]);
        assert_eq!(rows("n::R<T>::X", "X"), [Err(R::NotTemplateId)]);
        assert_eq!(rows("n::V<1> f1", "n"), [Err(R::NotTemplateId)]);
        assert!(rows("n::V<int> ok", "V")[0].is_ok());
    });
}

const REASONS_FORMED: &str = r"
namespace n { template <class T> struct V {}; template <class T> using P = T*; }
namespace { struct Hidden {}; }
n::P<int> nc;
n::V<Hidden> hid;
void f() {
  struct Local {};
  n::V<Local> loc;
  n::V<int> keyed;
}
template <class T> struct D { n::V<T> dep; };
";

/// Each formed reason, and the encoder's reasons passed through for a
/// formed class (spec/ast.md §18.12.10 (b)). Twin: `n::V<int>` keys.
#[test]
fn each_formed_reason_names_its_class() {
    use NoKeyReason as R;
    let dir = scratch("wrk-formed-reasons");
    let src = dir.join("reasons.cpp");
    let s = REASONS_FORMED;
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name| formed_at(fe, &k, s, marker, name, RefRole::Template);
        assert_eq!(at("n::P<int> nc", "P"), Err(R::FormedNoClass));
        assert_eq!(at("n::V<Hidden>", "V"), Err(R::UnnamedNamespace));
        assert_eq!(at("n::V<Local>", "V"), Err(R::Local));
        assert_eq!(at("n::V<T> dep", "V"), Err(R::FormedDependent));
        assert!(at("n::V<int> keyed", "V").is_ok());
        let not = k.formed(row_at(fe, s, "n::V<Hidden>", "Hidden", RefRole::Type));
        assert_eq!(not, Err(R::NotTemplateId));
    });
}

const ROLES: &str = r"
namespace n {
template <class T> struct V { V(); ~V(); static int k; };
template <class T> struct V<T*> {};
}
template <> struct n::V<char> { V(); ~V(); };
template struct n::V<short>;
struct B : n::V<int> {
  B() : n::V<int>() {}
  friend class n::V<long>;
};
struct n::V<unsigned>* er;
void kill(n::V<int>* p) { p->~V<int>(); p->~V(); }
int q = n::V<int>::k;
template <class T> void killt(n::V<T>* pt, n::V<int>* rt) { pt->~V<T>(); rt->~V<int>(); pt->~V(); }
";

/// Every role that carries a class template-id (STEP 0): base-specifier,
/// mem-initializer-id, friend (elaborated), explicit specialization and
/// explicit instantiation heads, an elaborated reference, a qualifier and
/// a destructor name, in a template too, where a dependent one is
/// dependent. A partial specialization's head is dependent. Twin: a
/// destructor name without arguments is no template-id.
#[test]
fn formed_keys_in_every_role() {
    use NoKeyReason as R;
    let dir = scratch("wrk-formed-roles");
    let src = dir.join("roles.cpp");
    let s = ROLES;
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name, role| formed_at(fe, &k, s, marker, name, role);
        let int = at("int q = n::V<int>::k", "V", RefRole::Nns);
        assert!(int.is_ok());
        assert_eq!(at("struct B : n::V<int>", "V", RefRole::Base), int);
        assert_eq!(at(": n::V<int>() {}", "V", RefRole::MemInit), int);
        assert_eq!(at("kill(n::V<int>* p)", "V", RefRole::Template), int);
        assert_eq!(at("p->~V<int>()", "V", RefRole::Type), int);
        let own = |marker, role| {
            let f = at(marker, "V", role);
            assert!(f.is_ok(), "{marker}: {f:?}");
            f
        };
        assert_eq!(int, class_keys_of(fe, s, "kill(n::V<int>* p)", "p")[0]);
        let long = own("friend class n::V<long>", RefRole::Elaborated);
        let char_ = own("struct n::V<char> {", RefRole::SpecTarget);
        let short = own("struct n::V<short>;", RefRole::SpecTarget);
        let unsigned = own("struct n::V<unsigned>* er", RefRole::Template);
        assert_eq!(unsigned, class_keys_of(fe, s, "n::V<unsigned>* er", "er")[0]);
        let all = [&int, &long, &char_, &short, &unsigned];
        for (i, a) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|b| a != b));
        }
        assert_eq!(at("struct V<T*>", "V", RefRole::SpecTarget), Err(R::FormedDependent));
        assert_eq!(at("p->~V()", "V", RefRole::Type), Err(R::NotTemplateId));
        // In a template: a dependent destructor template-id is dependent,
        // a non-dependent one keyed as outside.
        assert_eq!(at("pt->~V<T>()", "V", RefRole::Type), Err(R::FormedDependent));
        assert_eq!(at("rt->~V<int>()", "V", RefRole::Type), int);
        assert_eq!(at("pt->~V()", "V", RefRole::Type), Err(R::NotTemplateId));
    });
}

/// Forming `V<int>` for `V<int>* p;` declares the specialization; neither
/// the record nor the query defines it (spec/ast.md §18.12.10 (b)). Twin:
/// `V<int> v;` defines it, with the same key.
#[test]
fn an_incomplete_specialization_has_a_key_and_stays_incomplete() {
    let dir = scratch("wrk-formed-incomplete");
    let src = dir.join("inc.cpp");
    let s = "namespace n { template <class T> struct V { T t; }; }\nn::V<int>* p;\n";
    std::fs::write(&src, s).unwrap();
    let twin = format!("{s}n::V<int> v;\n");
    let tw = dir.join("twin.cpp");
    std::fs::write(&tw, &twin).unwrap();
    let check = |fe: &FrontEnd<'_, '_>, s: &str, defined: bool| {
        let k = keys(fe, None);
        let id = row_at(fe, s, "n::V<int>* p", "V", RefRole::Template);
        let Some(FormedType::Class(spec)) = fe.ast.written_refs.formed(id) else {
            panic!("no class formed")
        };
        assert_eq!(fe.ast.definition_unaudited(spec).is_some(), defined);
        let key: Answer = k.bytes(k.formed(id)).map(Box::from);
        assert!(key.is_ok());
        assert_eq!(fe.ast.definition_unaudited(spec).is_some(), defined, "the query defined it");
        key
    };
    let a = parse(&src, |fe| check(fe, s, false));
    let b = parse(&tw, |fe| check(fe, &twin, true));
    assert_eq!(a, b);
}

/// A template-id in a template body (the probe shapes of WP-5450): one
/// that is non-dependent at the definition has the key of the class every
/// instantiation's declaration at that site has; one an instantiation can
/// form differently answers `FormedDependent` (fail closed). Twin: the
/// dependent shapes' instantiations do differ.
#[test]
fn body_template_ids_match_every_instantiation_or_are_dependent() {
    use NoKeyReason as R;
    let dir = scratch("wrk-formed-inst");
    let src = dir.join("inst.cpp");
    let s = BODY_SHAPES;
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name, role| formed_at(fe, &k, s, marker, name, role);
        // (marker, template name, role, declared name, declarations: the
        // pattern's when non-dependent, and each instantiation's).
        let keyed: &[(&str, &str, RefRole, &str, usize)] = &[
            ("n::A<k> a2", "A", RefRole::Template, "a2", 3),
            ("n::V<int, X> a3", "V", RefRole::Template, "a3", 3),
            ("AA<> a4", "AA", RefRole::Template, "a4", 3),
            ("TrT<char> b1", "TrT", RefRole::Template, "b1", 3),
            ("n::V<double>* d1", "V", RefRole::Template, "d1", 2),
            ("n::V<int*>* d3", "V", RefRole::Template, "d3", 2),
            ("n::V<int> e1", "V", RefRole::Template, "e1", 3),
            ("n::V<float>* f1", "V", RefRole::Template, "f1", 2),
            ("Ign<T> g1", "Ign", RefRole::Template, "g1", 2),
            ("n::A<sizeof(int)> g3", "A", RefRole::Template, "g3", 2),
        ];
        for &(marker, name, role, var, n) in keyed {
            let formed = at(marker, name, role);
            assert!(formed.is_ok(), "{marker}: {formed:?}");
            let decls = class_keys_of(fe, s, marker, var);
            assert_eq!(decls.len(), n, "{marker}");
            assert!(decls.iter().all(|d| *d == formed), "{marker}: {decls:?}");
        }
        // The dependent shapes, and how many distinct classes their
        // instantiations formed (at least one shape per kind differs).
        let dependent: &[(&str, &str, RefRole, &str, usize)] = &[
            ("In<int> a1", "In", RefRole::Template, "a1", 2),
            ("n::A<j> a5", "A", RefRole::Template, "a5", 2),
            ("TrT<T> b2", "TrT", RefRole::Template, "b2", 2),
            ("M<int> c1", "M", RefRole::Template, "c1", 2),
            ("template M<int> c2", "M", RefRole::Template, "c2", 2),
            ("n::V<double, T>* d2", "V", RefRole::Template, "d2", 1),
            ("Base<T>::template M<int> e2", "Base", RefRole::Nns, "e2", 2),
            ("Base<T>::template M<int> e2", "M", RefRole::Template, "e2", 2),
            ("n::V<decltype(sizeof(T))> g2", "V", RefRole::Template, "g2", 1),
        ];
        for &(marker, name, role, var, distinct) in dependent {
            assert_eq!(at(marker, name, role), Err(R::FormedDependent), "{marker}");
            let decls = class_keys_of(fe, s, marker, var);
            let set: FxHashSet<&Answer> = decls.iter().collect();
            assert_eq!(set.len(), distinct, "{marker}: {decls:?}");
        }
    });
}

/// The source of [`body_template_ids_match_every_instantiation_or_are_dependent`].
const BODY_SHAPES: &str = r"
namespace n {
template <class T, class D = int> struct V { int v; };
template <int N> struct A {};
}
// (a) a default argument naming a member of the enclosing template
template <class T> struct Ea {
  static constexpr int k = 3;
  static constexpr int j = sizeof(T);
  template <class U, int N = k> struct In {};
  In<int> a1;
  n::A<k> a2;
  using X = int;
  n::V<int, X> a3;
  template <int N = k> using AA = n::A<N>;
  AA<> a4;
  n::A<j> a5;
};
Ea<char> ea1;
Ea<long> ea2;
// (b) an alias template whose target depends on a later specialization
template <class T> struct Tr { using type = n::V<int>; };
template <class T> using TrT = typename Tr<T>::type;
template <class T> struct Bb {
  TrT<char> b1;
  TrT<T> b2;
};
template <> struct Tr<short> { using type = n::V<long>; };
Bb<short> bb1;
Bb<int> bb2;
// (c) a member template of the current instantiation
template <class T> struct Cc {
  template <class U> struct M { U u; };
  M<int> c1;
  typename Cc::template M<int> c2;
};
Cc<char> cc1;
Cc<int> cc2;
// (d) an explicit or partial specialization declared after the body,
// before the instantiation
template <class T> struct Dd {
  n::V<double>* d1;
  n::V<int*>* d3;
  n::V<double, T>* d2;
};
template <> struct n::V<double> { long special; };
namespace n { template <class T> struct V<T*, int> { T* p; }; }
Dd<int> dd1;
int dd2 = sizeof(dd1.d1->special) + sizeof(dd1.d3->p);
// (e) a dependent base
template <class T> struct Base { template <class U> struct M {}; };
template <class T> struct Ee : Base<T> {
  n::V<int> e1;
  typename Base<T>::template M<int> e2;
};
template <> struct Base<int> { template <class U> struct M { int x; }; };
Ee<int> ee1;
Ee<long> ee2;
// (f) a function template body, specialized after the body
template <class T> void ff() { n::V<float>* f1 = nullptr; (void)f1; }
template <> struct n::V<float> {};
template void ff<int>();
// (g) an alias ignoring its parameter; an instantiation-dependent argument
template <class T> using Ign = n::V<int>;
template <class T> struct Gg {
  Ign<T> g1;
  n::V<decltype(sizeof(T))> g2;
  n::A<sizeof(int)> g3;
};
Gg<int> gg1;
";

const TEMPLATE_ARGS: &str = r"
namespace n {
template <class T, class D = int> struct V {};
template <template <class, class> class TT> struct H { TT<int, int> x; };
template <class T, T... I> struct Seq {};
}
n::H<n::V> h1;
n::V<long> d1;
__type_pack_element<1, int, n::V<long>> b1;
__make_integer_seq<n::Seq, int, 2> b2;
__type_pack_element<0, int> b3;
template <class... Ts> struct Pg { __type_pack_element<0, Ts...> b4; };
";

/// A template template argument is no template-id (`NotTemplateId`), the
/// template-id it is an argument of keys the specialization with it, and a
/// template template parameter's template-id is dependent. Builtin type
/// templates key the class they form, or say why there is none
/// (spec/ast.md §18.12.10 (b)). Twin: `__type_pack_element` picking
/// `n::V<long>` has the key of `n::V<long>` written directly, and not
/// `n::V<int>`'s.
#[test]
fn formed_keys_of_template_template_arguments_and_builtin_templates() {
    use NoKeyReason as R;
    let dir = scratch("wrk-formed-targs");
    let src = dir.join("targs.cpp");
    let s = TEMPLATE_ARGS;
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name| formed_at(fe, &k, s, marker, name, RefRole::Template);
        let own = |marker, var| class_keys_of(fe, s, marker, var)[0].clone();
        let h = at("n::H<n::V> h1", "H");
        assert!(h.is_ok());
        assert_eq!(h, own("n::H<n::V> h1", "h1"));
        assert_eq!(at("n::H<n::V> h1", "V"), Err(R::NotTemplateId));
        assert_eq!(at("TT<int, int> x", "TT"), Err(R::FormedDependent));
        let long = at("n::V<long> d1", "V");
        assert!(long.is_ok());
        let picked = at("__type_pack_element<1, int, n::V<long>> b1", "__type_pack_element");
        assert_eq!(picked, long);
        let seq = at("__make_integer_seq<n::Seq, int, 2> b2", "__make_integer_seq");
        assert!(seq.is_ok());
        assert_eq!(seq, own("__make_integer_seq<n::Seq, int, 2> b2", "b2"));
        assert_eq!(
            at("__type_pack_element<0, int> b3", "__type_pack_element"),
            Err(R::FormedNoClass)
        );
        assert_eq!(
            at("__type_pack_element<0, Ts...> b4", "__type_pack_element"),
            Err(R::FormedDependent)
        );
    });
    let twin = s.replace("n::V<long>> b1", "n::V<int>> b1");
    std::fs::write(&src, &twin).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let at = |marker, name| formed_at(fe, &k, &twin, marker, name, RefRole::Template);
        let picked = at("__type_pack_element<1, int, n::V<int>> b1", "__type_pack_element");
        assert!(picked.is_ok());
        assert_ne!(picked, at("n::V<long> d1", "V"));
    });
}

const TENTATIVE: &str = r"
namespace n { template <class T> struct V { V(); V(int); int h() const; }; }
int t00 = 0;
n::V<long> w1;
n::V<char> w2;
n::V<short> w3;
n::V<int> w4;
void f() {
  n::V<int>(t01);
  n::V<long>(t00).h();
  int r = sizeof(n::V<char>) + sizeof(n::V<short>(1));
  (void)r;
}
";

/// A template-id after a disambiguation (a declaration-or-expression, a
/// type-id-or-expression; the disambiguation is a token lookahead without
/// side effects, spec/ast.md §18.5) has one row with one record, the
/// class of the final parse (spec/ast.md §18.12.10 (b)).
/// Twin: the same template-ids written as plain declarations have the
/// same keys.
#[test]
fn a_disambiguated_template_id_has_one_record() {
    let dir = scratch("wrk-formed-tentative");
    let src = dir.join("tentative.cpp");
    let s = TENTATIVE;
    std::fs::write(&src, s).unwrap();
    parse(&src, |fe| {
        let k = keys(fe, None);
        let main = fe.main_file.unwrap();
        // Every recorded row is a row of a template-id's name, and no two
        // rows at one place carry a record.
        let mut at_place = FxHashSet::default();
        for (id, r) in fe.ast.written_refs.iter() {
            if fe.ast.written_refs.formed(id).is_none() {
                continue;
            }
            assert!(r.role.supports_formed(), "{:?}", r.role);
            assert!(at_place.insert((r.range.lo, r.role)), "two records at one place");
            let (file, off) = fe.sm.offset_of(r.range.lo).unwrap();
            if file == main {
                let text = &s[off as usize..];
                assert!(text.starts_with("V<"), "{text:.20}");
            }
        }
        let at = |marker, name| formed_at(fe, &k, s, marker, name, RefRole::Template);
        for (tentative, plain) in [
            ("n::V<int>(t01)", "n::V<int> w4"),
            ("n::V<long>(t00).h()", "n::V<long> w1"),
            ("sizeof(n::V<char>)", "n::V<char> w2"),
            ("sizeof(n::V<short>(1))", "n::V<short> w3"),
        ] {
            let formed = at(tentative, "V");
            assert!(formed.is_ok(), "{tentative}: {formed:?}");
            assert_eq!(formed, at(plain, "V"), "{tentative}");
        }
    });
}

/// The template-id rows of the main file from `marker` to the next line
/// that is a lone `}`, in source order: role, spelling and formed answer.
fn formed_probe(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    marker: &str,
    rename: Option<NamespaceRename<'_>>,
) -> Vec<(RefRole, String, Answer)> {
    let keys = keys(fe, rename);
    let main = fe.main_file.unwrap();
    let start = source.find(marker).unwrap();
    let stop = (start + source[start..].find("\n}\n").unwrap_or(source.len() - start)) as u32;
    let start = start as u32;
    let mut rows: Vec<_> = fe
        .ast
        .written_refs
        .iter()
        .filter(|&(id, _)| fe.ast.written_refs.formed(id).is_some())
        .filter_map(|(id, r)| {
            let (file, at) = fe.sm.offset_of(r.range.lo)?;
            let (_, end) = fe.sm.offset_of(r.range.hi)?;
            (file == main && at >= start && at < stop).then_some((at, end, id, r.role))
        })
        .collect();
    rows.sort_unstable_by_key(|&(at, _, id, _)| (at, id));
    rows.into_iter()
        .map(|(at, end, id, role)| {
            let text = source[at as usize..end as usize].to_owned();
            (role, text, keys.bytes(keys.formed(id)).map(Box::from))
        })
        .collect()
}

/// Formed keys, like the others, depend on the specialization only: edits
/// before and after, an edited header, reordered includes and a second
/// command keep them (spec/ast.md §18.12.10). Twin: another argument
/// changes the key.
#[test]
fn formed_keys_survive_unrelated_edits_and_a_second_command() {
    let dir = scratch("wrk-formed-stable");
    let (header, other, main) = (dir.join("lib.h"), dir.join("other.h"), dir.join("main.cpp"));
    std::fs::write(&header, HEADER).unwrap();
    std::fs::write(&other, OTHER).unwrap();
    let read = |source: &str| {
        std::fs::write(&main, source).unwrap();
        parse(&main, |fe| formed_probe(fe, source, "void probe()", None))
    };
    let base = read(MAIN);
    assert_eq!(base.len(), 2, "{base:#?}");
    assert!(base.iter().all(|(_, _, k)| k.is_ok()), "{base:#?}");
    assert_ne!(base[0].2, base[1].2);
    let before = MAIN.replace(
        "void probe()",
        "// A comment.\nnamespace lib { struct Before {}; }\nlib::Box<char> before;\nvoid probe()",
    );
    assert_eq!(read(&before), base, "edit before the reference");
    let after = format!("{MAIN}lib::Box<short> after;\n");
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
    let second = format!("#define EXTRA 1\nint unrelated_first;\n{MAIN}");
    let path = dir.join("second.cpp");
    std::fs::write(&path, &second).unwrap();
    let other_command =
        run(&path, &["-DSECOND=2"], false, |fe| formed_probe(fe, &second, "void probe()", None));
    assert_eq!(other_command, base, "second command");
    // The twin: `Box<char>` is another specialization.
    let changed = read(&MAIN.replace("lib::Box<int> b;", "lib::Box<char> b;"));
    assert_ne!(changed[0].2, base[0].2);
    assert_eq!(changed[1], base[1]);
}

/// `rename` projects formed keys like the others: the pre parse under the
/// rule gives the post parse's formed keys, through an alias template too.
/// Twin: without the rule the pre parse's keys differ.
#[test]
fn formed_keys_follow_a_moved_namespace_under_rename() {
    let dir = scratch("wrk-formed-move");
    let src = dir.join("move.cpp");
    let pre = PRE.replace(
        "template <class T> struct Box {};",
        "template <class T> struct Box {};\ntemplate <class T> using B2 = Box<T>;",
    ) + "void probe2() { legacy::B2<int> c; legacy::Box<int>* d = &c; (void)d; }\n";
    let read = |source: &str, rename| {
        std::fs::write(&src, source).unwrap();
        parse(&src, |fe| formed_probe(fe, source, "void probe()", rename))
    };
    let rename = NamespaceRename { from: &["legacy"], to: &["fresh"] };
    let projected = read(&pre, Some(rename));
    assert_eq!(projected.len(), 3, "{projected:#?}");
    assert!(projected.iter().all(|(_, _, k)| k.is_ok()), "{projected:#?}");
    assert_eq!(projected[1].2, projected[2].2, "alias and direct spelling");
    let post = pre.replace("legacy", "fresh");
    let post_rows = read(&post, None);
    let keys_of = |rows: &[(RefRole, String, Answer)]| {
        rows.iter().map(|(role, _, k)| (*role, k.clone())).collect::<Vec<_>>()
    };
    assert_eq!(keys_of(&post_rows), keys_of(&projected));
    let unprojected = read(&pre, None);
    assert!(unprojected.iter().zip(&projected).all(|(a, b)| a.2 != b.2));
}

const CARRIED_HEADER: &str = r"
namespace n {
template <class T, class D = int> struct V { static int k; };
template <class T> using W = V<T>;
template <class T> using P = T*;
template <class T> struct G { V<T> g; };
}
n::V<int> h1;
n::W<long> h2;
int hk = n::V<char>::k;
n::P<int> hp;
struct HB : n::V<short> {};
";

/// Per row: file name, offset, role and formed answer.
type Formed = Vec<(String, u32, RefRole, Answer)>;

/// The record is carried with the table: the snapshot's written-reference
/// section, restored, gives the formed answers of the parse it was written
/// from, and a PCH made with the table restores (spec/ast.md §18.10.1).
/// Twin: the formed rows are there to compare (keyed, dependent and
/// no-class ones).
#[test]
fn formed_records_survive_a_pch() {
    let dir = scratch("wrk-formed-pch");
    std::fs::write(dir.join("p.h"), CARRIED_HEADER).unwrap();
    std::fs::write(dir.join("m.cpp"), "n::V<int> m1;\nn::W<short> m2;\n").unwrap();
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let made = std::process::Command::new(&kilnpp)
        .args(["-std=c++26", "-fkiln-written-refs", "-x", "c++-header", "p.h", "-o", "p.pch"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let formed_of = |fe: &FrontEnd<'_, '_>, ast: &Ast| -> Formed {
        let k = written_ref_keys(ast, fe.sm, None);
        k.formed
            .iter()
            .map(|f| {
                let r = ast.written_refs.get(f.row);
                let (file, off) = fe.sm.offset_of(r.range.lo).unwrap();
                let name = fe.sm.file_name(file).rsplit('/').next().unwrap().to_owned();
                (name, off, r.role, k.bytes(f.key).map(Box::from))
            })
            .collect()
    };
    // The section a PCH snapshot carries (`Ast::put_written_refs`), read
    // back into a restored `Ast` as the consumer does.
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.working_directory = Some(dir.clone());
    let args: Vec<String> =
        ["-std=c++26", "-fsyntax-only", "-include", "p.h", "m.cpp"].map(str::to_owned).to_vec();
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let mut w = kiln_snap::Writer::new();
        fe.ast.put_written_refs(&mut w);
        let section = w.into_bytes();
        let mut restored: Ast = kiln_snap::from_bytes(&kiln_snap::to_bytes(fe.ast)).unwrap();
        restored
            .get_written_refs(&mut kiln_snap::Reader::new(&section), (true, false), 0)
            .expect("the written-reference section");
        (formed_of(fe, fe.ast), formed_of(fe, &restored))
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    let (plain, carried) = report.value.unwrap();
    // A consumer recording the table restores the producer's snapshot (the
    // entry refuses `-include-pch`, so through `kiln++`), formed records
    // included, rather than replaying the header.
    let used = std::process::Command::new(&kilnpp)
        .args([
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-include-pch",
            "p.pch",
            "m.cpp",
        ])
        .current_dir(&dir)
        .env("KILN_SNAP_TIMING", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&used.stderr);
    assert!(err.contains("snapshot-timing: restore"), "{err}");
    assert_eq!(carried, plain);
    let in_header = |pred: &dyn Fn(&Answer) -> bool| {
        plain.iter().filter(|(f, _, _, a)| f == "p.h" && pred(a)).count()
    };
    assert_eq!(in_header(&|a| a.is_ok()), 4, "{plain:#?}");
    assert!(in_header(&|a| *a == Err(NoKeyReason::FormedDependent)) >= 2, "{plain:#?}");
    assert_eq!(in_header(&|a| *a == Err(NoKeyReason::FormedNoClass)), 1, "{plain:#?}");
}

const FORMED_MODULE: &str = "\
export module fm;
namespace n {
export template <class T> struct V {};
export template <class T> using W = V<T>;
export template <class T> using P = T*;
}
export n::V<int> a1;
export n::W<long> a2;
export n::P<int> a3;
export template <class T> struct Box { n::V<T> m; };
";

/// The record is carried in a module's declaration image (`refs`
/// section, spec/modules.md): an importer recording the table has the
/// imported rows' formed answers, and an imported row's key equals the
/// importer's own row for the same specialization. Twin: another argument
/// has another key; the dependent and no-class rows keep their reasons.
#[test]
fn formed_records_survive_a_module_image() {
    let dir = scratch("wrk-formed-image");
    std::fs::write(dir.join("fm.cppm"), FORMED_MODULE).unwrap();
    let use_src = "import fm;\nn::V<int> u1;\nn::V<long> u2;\nn::V<char> u3;\n";
    std::fs::write(dir.join("use.cpp"), use_src).unwrap();
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let made = std::process::Command::new(&kilnpp)
        .args(["-v", "-std=c++26", "-fkiln-written-refs", "-fkiln-bmi-image", "--precompile"])
        .args(["-x", "c++-module", "fm.cppm", "-o", "fm.pcm"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{err}");
    assert!(err.contains("with a declaration image of "), "no declaration image:\n{err}");
    let mod_file = format!("-fmodule-file=fm={}", dir.join("fm.pcm").display());
    let used = std::process::Command::new(&kilnpp)
        .args(["-v", "-std=c++26", "-fsyntax-only", "-fkiln-written-refs", "-fkiln-bmi-image"])
        .args([mod_file.as_str(), "use.cpp"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&used.stderr);
    assert!(used.status.success(), "{err}");
    assert!(err.contains("imported 'fm' from its declaration image"), "{err}");
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.working_directory = Some(dir.clone());
    let args: Vec<String> =
        ["-std=c++26", "-fsyntax-only", "-fkiln-bmi-image", &mod_file, "use.cpp"]
            .map(str::to_owned)
            .to_vec();
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let k = keys(fe, None);
        let imported: Vec<(u32, Answer)> = k
            .formed
            .iter()
            .filter_map(|f| {
                let r = fe.ast.written_refs.get(f.row);
                let (file, off) = fe.sm.offset_of(r.range.lo)?;
                fe.sm
                    .file_name(file)
                    .ends_with("fm.cppm")
                    .then(|| (off, k.bytes(f.key).map(Box::from)))
            })
            .collect();
        let at = |marker: &str| {
            let off = (FORMED_MODULE.find(marker).unwrap() + marker.find('V').unwrap_or(0)) as u32;
            let mut found = imported.iter().filter(|(o, _)| *o == off);
            let (_, a) =
                found.next().unwrap_or_else(|| panic!("no imported row at {marker}: {imported:?}"));
            assert!(found.next().is_none());
            a.clone()
        };
        let own = |marker| formed_at(fe, &k, use_src, marker, "V", RefRole::Template);
        let (a1, a2) = (at("V<int> a1"), at("W<long> a2"));
        assert!(a1.is_ok(), "{a1:?}");
        assert_eq!(a1, own("n::V<int> u1"));
        assert_eq!(a2, own("n::V<long> u2"));
        assert_ne!(a1, a2);
        assert_ne!(a1, own("n::V<char> u3"));
        assert_eq!(at("P<int> a3"), Err(NoKeyReason::FormedNoClass));
        assert_eq!(at("V<T> m"), Err(NoKeyReason::FormedDependent));
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
}

/// Known limits of closure keys (WP-5445, spec/ast.md §18.12.10 Examples,
/// K2): a closure written in the noexcept-specifier, trailing
/// requires-clause or trailing return type of a namespace-scope lambda that
/// is not numbered (tests/conformance/expr.prim.lambda.capture/
/// capture-default-lambda-declarator.cpp, lines 10-13) is unnumbered too.
/// Twin: with the lambda in an inline variable, numbered, the closure in
/// its noexcept-specifier has a key, and in a generic lambda's
/// requires-clause or trailing return type the instantiation's closure
/// answers `Unsupported` (K3) beside the pattern's unnumbered one.
#[test]
fn closures_in_an_unnumbered_lambdas_declarator_are_unnumbered() {
    for (i, (source, target)) in [
        (
            "auto v = []() noexcept(([=] { return true; })()) {};\nvoid use() { v(); }",
            "[=] { return true; }",
        ),
        (
            "auto v = []<class T>(T) requires (([=] { return true; })()) {};\nvoid use() { v(1); }",
            "[=] { return true; }",
        ),
        (
            "auto v = []<class T>(T) -> decltype([=] { return 1; }()) { return 1; };\nvoid use() { v(1); }",
            "[=] { return 1; }",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let keys = closure_keys_at(source, target);
        assert!(!keys.is_empty(), "{source}");
        assert!(keys.iter().all(|k| *k == UNNUMBERED), "{source}\n{keys:?}");
        let twin = format!("inline {source}");
        let keys = closure_keys_at(&twin, target);
        if i == 0 {
            assert!(!keys.is_empty() && keys.iter().all(Result::is_ok), "{twin}\n{keys:?}");
        } else {
            assert_eq!(
                keys,
                [UNNUMBERED, Err(NoKeyReason::Unsupported)],
                "{twin}\n{keys:?}"
            );
        }
    }
}

/// Known limits of closure keys (WP-5445, K3): a closure numbered in a
/// generic call operator's signature, from a default member initializer
/// (capture-default-lambda-declarator.cpp, line 25) or in a generic
/// lambda's trailing return type, answers `Unsupported`. Twin: in a
/// non-generic lambda's trailing return type the closure is unnumbered
/// (K2), not `Unsupported`.
#[test]
fn closures_numbered_in_a_generic_call_operators_signature_are_unsupported() {
    const UNSUPPORTED: Answer = Err(NoKeyReason::Unsupported);
    for (source, target) in [
        (
            "struct S {\n  int x = 1;\n  int dmi_this = [this]<class T>(T) requires requires { [=] {}; } { return 1; }(1);\n};\nS s;",
            "[=] {}",
        ),
        (
            "inline auto g = [](auto x) -> decltype([]{ return 1; }()) { return x; };\nint u = g(1);",
            "[]{ return 1; }",
        ),
    ] {
        let keys = closure_keys_at(source, target);
        assert!(keys.contains(&UNSUPPORTED), "{source}\n{keys:?}");
    }
    let twin =
        "inline auto g = [](int x) -> decltype([]{ return 1; }()) { return x; };\nint u = g(1);";
    assert_eq!(closure_keys_at(twin, "[]{ return 1; }"), [UNNUMBERED], "{twin}");
}

/// The source of
/// [`closures_numbered_in_an_alias_deduction_guide_are_unsupported`]
/// (tests/conformance/over.match.class.deduct/
/// p3-alias-lambda-template-argument.cpp).
const ALIAS_CTAD_LAMBDA: &str = "template <class T, auto V> struct A {
  A() {}
  A(T) {}
};
template <class T> using AT = A<T, [] {}>;
AT<int> a;
AT b = a;
AT c = 1;
template <class T> using AV = A<T, [] { return 1; }()>;
AV e = 2L;
";

/// Known limits of closure keys (WP-5445, K3): closures numbered in a
/// deduction guide's signature during alias CTAD answer `Unsupported`.
/// Twin: without the CTAD uses no closure there does.
#[test]
fn closures_numbered_in_an_alias_deduction_guide_are_unsupported() {
    const UNSUPPORTED: Answer = Err(NoKeyReason::Unsupported);
    for target in ["[] {}", "[] { return 1; }"] {
        let keys = closure_keys_at(ALIAS_CTAD_LAMBDA, target);
        assert!(keys.contains(&UNSUPPORTED), "{target}\n{keys:?}");
        let twin = ALIAS_CTAD_LAMBDA
            .replace("AT b = a;\nAT c = 1;\n", "")
            .replace("AV e = 2L;\n", "A<long, 1> e = 2L;\n");
        let keys = closure_keys_at(&twin, target);
        assert!(!keys.contains(&UNSUPPORTED), "{target} (no CTAD)\n{keys:?}");
    }
}
