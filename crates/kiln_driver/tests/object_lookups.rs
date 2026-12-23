//! What an instantiation finds in the object's class for the first name of
//! a member-access qualifier, and the requalification answers it takes back
//! (spec/ast.md §18.16.10, WP-5770).

#![forbid(unsafe_code)]

mod scratch;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{QualLink, RefRole, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    RequalReason, RequalSession, projected_respell_target, requal_admissible, respell_admissible,
    respell_admissible_projected, respell_admissible_written,
};
use scratch::scratch;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// Parses `src` at both compatibility levels, in C++17, 20 and 23.
fn each_mode(label: &str, src: &str, check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync) {
    let dir = scratch(label);
    let main = dir.join("t.cpp");
    std::fs::write(&main, src).unwrap();
    for level in ["19", "22"] {
        for std in ["17", "20", "23"] {
            let what = format!("{label}, level {level}, C++{std}");
            let args = [
                format!("-std=c++{std}"),
                TARGET.to_owned(),
                format!("-fclang-compat={level}"),
                "-fsyntax-only".to_owned(),
                main.to_str().unwrap().to_owned(),
            ];
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.pp_record = true;
            let report = run_front_end("kiln++", &args, opts, |fe| check(fe, &what)).unwrap();
            assert_eq!(report.errors, 0, "{what}: {:?}", report.first_error);
        }
    }
}

/// `<line> <name>: <args>=<outcome>[(<entity>)]; ...; gaps` of every site,
/// from the API, the rows sorted.
fn sites(fe: &FrontEnd<'_, '_>) -> Vec<String> {
    let ast = fe.ast;
    let names = kiln_ast::dump::AstNames::new(ast);
    ast.written_refs
        .object_sites()
        .map(|(id, site)| {
            let row = ast.written_refs.get(id);
            let line = fe.sm.line_col(fe.sm.spelling_loc(row.range.lo)).unwrap().line;
            let text = fe.sm.span_text(row.range).unwrap();
            let mut items: Vec<String> = site
                .rows()
                .iter()
                .zip(ast.object_lookup_keys(fe.sm, id))
                .map(|(r, key)| {
                    let args = key.map_or("no key".to_owned(), |k| k.args);
                    let entity = r.entity.map(|d| format!("({})", names.decl_key(d)));
                    format!("{args}={}{}", r.outcome.name(), entity.unwrap_or_default())
                })
                .collect();
            items.sort();
            if !site.gaps().is_empty() {
                items.push(format!("gaps {}", site.gaps().bits()));
            }
            format!("{line} {text}: {}", items.join("; "))
        })
        .collect()
}

#[track_caller]
fn expect(label: &str, src: &str, want: &[&str]) {
    each_mode(label, src, |fe, what| assert_eq!(sites(fe), want, "{what}"));
}

/// The entry of the `Nns` component `text` on `line`.
fn component(fe: &FrontEnd<'_, '_>, line: u32, text: &str) -> WrittenRefId {
    let mut found = fe.ast.written_refs.iter().filter(|(_, r)| {
        r.role == RefRole::Nns
            && fe.sm.span_text(r.range) == Some(text)
            && fe.sm.line_col(fe.sm.spelling_loc(r.range.lo)).unwrap().line == line
    });
    let id = found.next().unwrap_or_else(|| panic!("{line} {text}")).0;
    assert!(found.next().is_none(), "{line} {text}: written once");
    id
}

/// Every query that can answer `Ok` for component `id`, with its name.
fn answers(fe: &FrontEnd<'_, '_>, id: WrittenRefId) -> Vec<(String, Result<(), RequalReason>)> {
    let session =
        RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    let tu = NsRef::Real(fe.ast.tu);
    let name = fe.ast.symbols().intern(fe.sm.span_text(fe.ast.written_refs.get(id).range).unwrap());
    let mut out = vec![("owner".to_owned(), session.projected_ref_owner(id).map(|_| ()))];
    for rooted in [false, true] {
        out.push((
            format!("requal {rooted}"),
            requal_admissible(&session, id, tu, rooted).map(|_| ()),
        ));
        for replaced in [0, 1] {
            let what = format!("{replaced} {rooted}");
            out.push((
                format!("respell {what}"),
                respell_admissible(&session, id, replaced, tu, rooted).map(|_| ()),
            ));
            out.push((
                format!("projected {what}"),
                respell_admissible_projected(&session, id, replaced, rooted).map(|_| ()),
            ));
            out.push((
                format!("written {what}"),
                respell_admissible_written(&session, id, replaced, tu, &[name], rooted),
            ));
        }
    }
    for replaced in [0, 1] {
        out.push((
            format!("target {replaced}"),
            projected_respell_target(&session, id, replaced).map(|_| ()),
        ));
    }
    out
}

/// No query answers `Ok` for `id`, and `reason` is the word of each that
/// answered `Ok` before the record.
fn assert_refused(fe: &FrontEnd<'_, '_>, id: WrittenRefId, reason: RequalReason, what: &str) {
    let got = answers(fe, id);
    for (query, answer) in &got {
        assert!(answer.is_err(), "{what}, {query}: {got:?}");
    }
    assert!(got.iter().any(|(_, a)| *a == Err(reason)), "{what}: {got:?}");
}

/// The first of these programs is reduced from real code: a type name
/// (`typedef`) as the first name on a local class with a dependent base.
/// Clang 19 and 22 return 50, g++ 13 and 14 return 4; with `l.::legacy::AL`
/// all return 4.
const TYPEDEF_FIRST: &str = "\
namespace legacy { struct B { int m() { return 4; } }; struct OB { int m() { return 50; } }; typedef B AL; }
namespace legacy { struct H : OB { typedef OB AL; };
template <class T> int f(T) { struct L : T, legacy::B {} l; return l.AL::m(); } }
int main() { return legacy::f(legacy::H{}); }
";

#[test]
fn a_typedef_as_first_name() {
    expect("object_lookup_typedef", TYPEDEF_FIRST, &["3 AL: <legacy::H>=different(legacy::OB)"]);
    each_mode("object_lookup_typedef_query", TYPEDEF_FIRST, |fe, what| {
        assert_refused(fe, component(fe, 3, "AL"), RequalReason::ObjectClassLookup, what);
    });
}

/// Every outcome on an object of dependent type (`d`) and of a local class
/// (`l`): the class has no such name, the same entity, another one (a class,
/// a typedef, a type that is no class), and two bases that disagree.
const OUTCOMES: &str = "\
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
struct None {};
struct Other : OB { struct legacy { typedef OB B; }; };
struct Same { typedef legacy::B B; };
using Base = legacy::B;
struct SameBase { typedef legacy::B Base; };
struct NoScope { typedef int Base; };
struct Two1 { typedef OB Base; };
struct Two2 { typedef None Base; };
struct Two : Two1, Two2 {};
struct Derived : legacy::B {};
template <class T> int ns(T) { struct L : T, legacy::B {} l; return l.legacy::B::m(); }
template <class T> int ty(T) { struct L : T, legacy::B {} l; return l.Base::m(); }
template <class T> int d(T t) { return t.legacy::B::m(); }
int main() { return ns(None{}) + ns(Other{}) + ty(None{}) + ty(SameBase{}) + ty(NoScope{}) + ty(Two{}) + d(Derived{}); }
";

#[test]
fn outcomes() {
    expect(
        "object_lookup_outcomes",
        OUTCOMES,
        &[
            "13 legacy: <None>=not-found; <Other>=different(Other::legacy)",
            "14 Base: <None>=not-found; <NoScope>=different(NoScope::Base); \
             <SameBase>=same(legacy::B); <Two>=ambiguous",
            "15 legacy: <Derived>=not-found",
        ],
    );
}

/// A class without a dependent base: a member class that an explicit
/// specialization replaces, and one that nothing replaces. The query refuses
/// the first and keeps its answer for the second and for a site nothing
/// instantiates.
const MEMBER_CLASS: &str = "\
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
template <class T> struct A { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
template <> struct A<int>::K : legacy::B { struct legacy : OB { typedef OB B; }; };
template <class T> struct C { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
template <class T> struct D { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
int main() { return A<int>{}.f() + A<char>{}.f() + C<int>{}.f(); }
";

#[test]
fn a_member_class_without_a_dependent_base() {
    expect(
        "object_lookup_member_class",
        MEMBER_CLASS,
        &[
            "3 legacy: <char>=not-found; <int>=different(A<int>::K::legacy)",
            "5 legacy: <int>=not-found",
            "6 legacy: ",
        ],
    );
    each_mode("object_lookup_member_class_query", MEMBER_CLASS, |fe, what| {
        assert_refused(fe, component(fe, 3, "legacy"), RequalReason::ObjectClassLookup, what);
        for line in [5, 6] {
            let got = answers(fe, component(fe, line, "legacy"));
            assert!(got.iter().any(|(_, a)| a.is_ok()), "{what}, line {line}: {got:?}");
        }
    });
}

/// What the record does not cover: `operator->`, a template-id as first
/// component, a destructor name. Each instantiated site says so, and the
/// queries refuse. `decltype(...)::` is no name, so it is no site.
const NOT_COVERED: &str = "\
namespace legacy { struct B { int m() { return 4; } }; template <class T> struct X { int m() { return 4; } }; }
template <class T> struct P { T *p; T *operator->() { return p; } };
struct N {};
template <class T> int arrow(T) { struct L : T, legacy::B {} l; P<L> p{&l}; return p->legacy::B::m(); }
using legacy::X;
template <class T> int tid(T) { struct L : T, X<int> {} l; return l.X<int>::m(); }
template <class T> int dt(T) { struct L : T, legacy::B {} l; return l.decltype(legacy::B())::m(); }
int main() { return arrow(N{}) + tid(N{}) + dt(N{}); }
";

#[test]
fn forms_not_covered_refuse() {
    expect("object_lookup_not_covered", NOT_COVERED, &["4 legacy: gaps 1", "6 X: gaps 1"]);
    each_mode("object_lookup_not_covered_query", NOT_COVERED, |fe, what| {
        for (line, text) in [(4, "legacy"), (4, "B"), (6, "X")] {
            let got = answers(fe, component(fe, line, text));
            assert!(got.iter().all(|(_, a)| a.is_err()), "{what}, {line} {text}: {got:?}");
        }
        let refs = &fe.ast.written_refs;
        let mut seen = 0;
        for (id, r) in refs.iter() {
            if r.qualifier.link() == QualLink::Specifier {
                seen += 1;
                let got = answers(fe, id);
                assert!(got.iter().all(|(_, a)| a.is_err()), "{what}: {got:?}");
            }
        }
        assert_eq!(seen, 1, "{what}");
    });
}

/// The current instantiation: every compiler keeps the definition's name,
/// so `this->` rows keep the answers they had.
#[test]
fn the_current_instantiation_keeps_its_answer() {
    let src = "\
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
struct Other : OB { struct legacy { typedef OB B; }; };
template <class T> struct D : T, legacy::B { int f() { return this->legacy::B::m(); } };
int main() { return D<Other>{}.f(); }
";
    each_mode("object_lookup_this", src, |fe, what| {
        let id = component(fe, 4, "legacy");
        assert!(fe.ast.written_refs.object_site(id).is_some(), "{what}");
        assert!(!answers(fe, id).iter().any(|(_, a)| *a == Err(RequalReason::ObjectClassLookup)));
    });
}

/// The key of a row is the same in two units that read the header at
/// another place, after other includes, and instantiate in another order. A
/// closure, a class of an unnamed namespace and an unnamed class have no
/// name another unit could not have for something else, so their rows have
/// no key.
#[test]
fn keys_do_not_depend_on_the_unit() {
    let dir = scratch("object_lookup_keys");
    let header = "\
#pragma once
namespace legacy { struct B { int m() { return 4; } }; }
namespace v { inline namespace v1 { template <class T, int N> struct Tag {}; } }
struct S1 {}; struct S2 {};
template <class U> struct Out {
  template <class T> int f(T) { struct L : T, legacy::B {} l; return l.legacy::B::m(); }
};
template <class T> int g(T) { struct L : T, legacy::B {} l; return l.legacy::B::m(); }
";
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(
        dir.join("other.h"),
        "#pragma once\nnamespace w { struct Tag {}; int before; }\n",
    )
    .unwrap();
    let a = "\
#include \"other.h\"
#include \"h.h\"
int a() { return g(S1{}) + g(v::Tag<int, 3>{}) + Out<char>{}.f(S2{}) + Out<w::Tag>{}.f(S1{}); }
";
    let b = "\
#include \"h.h\"
namespace v { struct Later {}; }
#include \"other.h\"
int b() { return Out<w::Tag>{}.f(S1{}) + Out<char>{}.f(S2{}) + g(v::v1::Tag<int, 3>{}) + g(S1{}); }
";
    let c = "\
#include \"h.h\"
namespace { struct Mine {}; }
static struct {} unnamed;
inline int c() { struct Local {}; return g([] {}) + g(Mine{}) + g(unnamed) + g(Local{}); }
int d() { return c(); }
";
    let keys = |file: &str, text: &str, level: &str| {
        std::fs::write(dir.join(file), text).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            TARGET.to_owned(),
            level.to_owned(),
            "-fsyntax-only".to_owned(),
            dir.join(file).to_str().unwrap().to_owned(),
        ];
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        let out = std::sync::Mutex::new((Vec::new(), 0));
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let mut out = out.lock().unwrap();
            for (id, _) in fe.ast.written_refs.object_sites() {
                for key in fe.ast.object_lookup_keys(fe.sm, id) {
                    match key {
                        Some(k) => out.0.push((k.file, k.offset, k.args)),
                        None => out.1 += 1,
                    }
                }
            }
            out.0.sort();
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{file}: {:?}", report.first_error);
        out.into_inner().unwrap()
    };
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let (first, none) = keys("a.cpp", a, level);
        assert_eq!(none, 0, "{level}: {first:?}");
        assert_eq!(first, keys("b.cpp", b, level).0, "{level}");
        let member = header.find("legacy::B::m").unwrap() as u32;
        let free = header.rfind("legacy::B::m").unwrap() as u32;
        let got: Vec<(u32, &str)> = first.iter().map(|k| (k.1, k.2.as_str())).collect();
        assert_eq!(
            got,
            [
                (member, "<char><S2>"),
                (member, "<w::Tag><S1>"),
                (free, "<S1>"),
                (free, "<v::v1::Tag<int, 3>>"),
            ],
            "{level}"
        );
        assert!(first.iter().all(|k| k.0.ends_with("h.h")), "{first:?}");
        let (named, none) = keys("c.cpp", c, level);
        assert_eq!((named.len(), none), (1, 3), "{level}: {named:?}");
    }
}

/// Runs kiln++ in `dir` and returns its output.
fn kiln(dir: &std::path::Path, args: &[&str]) -> (String, String) {
    let bin = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = std::process::Command::new(bin).current_dir(dir).args(args).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(out.status.success(), "kiln++ {args:?}: {}", text(&out.stderr));
    (text(&out.stdout), text(&out.stderr))
}

/// The text, a PCH, a replayed module unit and a module's declaration image
/// give the same records, for the instantiations in the header and for those
/// the unit that reads it adds.
#[test]
fn carried_like_the_text() {
    let dir = scratch("object_lookup_carried");
    let body = "\
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
struct None {};
struct Other : OB { struct legacy { typedef OB B; }; };
template <class T> int g(T) { struct L : T, legacy::B {} l; return l.legacy::B::m(); }
template <class T> int d(T t) { return t.legacy::B::m(); }
inline int here() { return g(None{}); }
";
    let use_of = "int use() { return g(Other{}) + here(); }\n";
    std::fs::write(dir.join("h.h"), body).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m; export {{\n{body}}}\n")).unwrap();
    std::fs::write(dir.join("text.cpp"), format!("#include \"h.h\"\n{use_of}")).unwrap();
    std::fs::write(dir.join("use.cpp"), use_of).unwrap();
    std::fs::write(dir.join("imp.cpp"), format!("import m;\n{use_of}")).unwrap();
    let fields = |out: &str| -> Vec<String> {
        out.lines()
            .filter_map(|l| l.split_once(" obj-lookup=").map(|(_, f)| f.to_owned()))
            .collect()
    };
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-std=c++20", TARGET, level, "-fkiln-written-refs"];
        let run = |args: &[&str]| kiln(&dir, &[&base[..], args].concat());
        let read = |args: &[&str], used: &str| {
            let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
            let (out, err) = run(&[&dump[..], args].concat());
            assert!(err.contains(used), "{level} {args:?}: {err}");
            fields(&out)
        };
        let text = read(&["text.cpp"], "");
        assert_eq!(
            text,
            [
                "templated-class,base=yes,name:{<None>}=not-found;\
                 {<Other>}=different(Other::legacy)",
                "dependent-object,base=unknown,name,replaceable:none",
            ],
            "{level}"
        );
        run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
        assert_eq!(read(&["-include-pch", "h.pch", "use.cpp"], "snapshot"), text, "{level} PCH");
        run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
        let at_import = ["-fmodule-file=m=m.pcm", "imp.cpp"];
        assert_eq!(read(&at_import, ""), text, "{level} replayed");
        run(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        let image = read(
            &[&["-fkiln-bmi-image"][..], &at_import].concat(),
            "imported 'm' from its declaration image",
        );
        assert_eq!(image, text, "{level} image");
    }
}
