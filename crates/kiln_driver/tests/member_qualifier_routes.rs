//! Which member-access qualifiers have proven routes: those whose object's
//! class no specialization can change (spec/ast.md §18.16.1, WP-5661).

#![forbid(unsafe_code)]

mod scratch;

use kiln_ast::written_refs::{QualLink, RefRole, RouteState, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use scratch::scratch;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// `N::B` is what the definition context finds, and `HN` gives a class
/// that derives from it a member `N`.
const HEAD: &str = "\
struct B1 { int m() { return 1; } };
struct B2 { int m() { return 2; } };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
struct X : B1, B2, HN {};
";

/// Parses `src` at both compatibility levels, in C++17, 20 and 23, with and
/// without keys.
fn each_mode(label: &str, src: &str, check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync) {
    let dir = scratch(label);
    let main = dir.join("t.cpp");
    std::fs::write(&main, src).unwrap();
    for level in ["19", "22"] {
        for std in ["17", "20", "23"] {
            for keys in [false, true] {
                let what = format!("{label}, level {level}, C++{std}, keys={keys}");
                let args = [
                    format!("-std=c++{std}"),
                    TARGET.to_owned(),
                    format!("-fclang-compat={level}"),
                    "-fsyntax-only".to_owned(),
                    main.to_str().unwrap().to_owned(),
                ];
                let mut opts = FrontEndOptions::default();
                opts.written_refs = true;
                opts.written_ref_keys = keys;
                let report = run_front_end("kiln++", &args, opts, |fe| check(fe, &what)).unwrap();
                assert_eq!(report.errors, 0, "{what}: {:?}", report.first_error);
            }
        }
    }
}

/// The qualifier entries (an unrooted `N::B::` after `.` or `->`) that
/// start behind the marker `/*Q*/`, by line.
fn marked(fe: &FrontEnd<'_, '_>, src: &str) -> Vec<(u32, String, WrittenRefId)> {
    let refs = &fe.ast.written_refs;
    let mut firsts = Vec::new();
    let mut out = Vec::new();
    for (id, r) in refs.iter().filter(|(_, r)| r.role == RefRole::Nns) {
        let lc = fe.sm.line_col(fe.sm.spelling_loc(r.range.lo)).unwrap();
        let line = src.lines().nth(lc.line as usize - 1).unwrap();
        let first = line[..lc.col as usize - 1].ends_with("/*Q*/");
        let behind = matches!(r.qualifier.link(), QualLink::Entry(q) if firsts.contains(&q));
        if first || behind {
            firsts.push(id);
            out.push((lc.line, fe.sm.span_text(r.range).unwrap().to_string(), id));
        }
    }
    out
}

/// `<name> proven`, `<name> <definition-only site>` or `<name> none`.
fn state(fe: &FrontEnd<'_, '_>, name: &str, id: WrittenRefId) -> String {
    let refs = &fe.ast.written_refs;
    let site = refs.def_only_routes(id).map(|set| set.site.name());
    let proven = refs.route_state(id) == RouteState::Complete;
    assert!(!(proven && site.is_some()), "{name}: both kinds");
    assert_eq!(proven, refs.routes_complete(id) && refs.routes(id).len() == 1, "{name}");
    format!("{name} {}", if proven { "proven" } else { site.unwrap_or("none") })
}

/// Every program's marked qualifier has the states `want`.
fn check(label: &str, programs: &[(&str, &str)], want: &[&str]) {
    for (i, (what, body)) in programs.iter().enumerate() {
        let src = format!("{HEAD}{body}");
        each_mode(&format!("{label}_{i}"), &src, |fe, mode| {
            let got: Vec<_> =
                marked(fe, &src).iter().map(|(_, name, id)| state(fe, name, *id)).collect();
            assert_eq!(got, want, "{what}: {mode}");
        });
    }
}

/// A local class of a template, used outside its members: the class is the
/// same in every specialization, so nothing can hide `N`.
#[test]
fn proven_for_closed_local_classes() {
    check(
        "member_qual_local",
        &[
            (
                "local class",
                "template <class T> int g(T) { struct L : B1, B2 {} l; return l./*Q*/N::B::m(); }
int main() { return g(0); }",
            ),
            (
                "pointer",
                "template <class T> int g(T) { struct L : B1, B2 {} l, *p = &l; \
                 return p->/*Q*/N::B::m(); }
int main() { return g(0); }",
            ),
            (
                "base is a local class",
                "template <class T> int g(T) { struct K : B1, B2 {}; struct L : K {} l; \
                 return l./*Q*/N::B::m(); }
int main() { return g(0); }",
            ),
            (
                "base is the enclosing class",
                "template <class T> struct C : B1, B2 {
  int g() { struct L : C {} l; return l./*Q*/N::B::m(); }
};
int main() { return C<int>{}.g(); }",
            ),
            (
                "base is the enclosing class, written with its own arguments",
                "template <class T> struct C : B1, B2 {
  int g() { struct L : C<T> {} l; return l./*Q*/N::B::m(); }
};
int main() { return C<int>{}.g(); }",
            ),
            (
                "the function is a member of a class with a dependent base",
                "template <class T> struct C : T {
  int g() { struct L : B1, B2 {} l; return l./*Q*/N::B::m(); }
};
int main() { return C<X>{}.g(); }",
            ),
            (
                "class nested in a local class",
                "template <class T> int g(T) { struct L { struct M : B1, B2 {}; }; \
                 typename L::M m; return m./*Q*/N::B::m(); }
int main() { return g(0); }",
            ),
            (
                "base is a class nested in a local class",
                "template <class T> int g(T) { struct K { struct M : B1, B2 {}; }; \
                 struct L : K::M {} l; return l./*Q*/N::B::m(); }
int main() { return g(0); }",
            ),
            (
                "generic lambda",
                "int g() { return [](auto) { struct L : B1, B2 {} l; \
                 return l./*Q*/N::B::m(); }(0); }
int main() { return g(); }",
            ),
            (
                "local class of a lambda in a variable template",
                "template <class T> int v = [] { struct L : B1, B2 {} l; \
                 return l./*Q*/N::B::m(); }();
int main() { return v<int>; }",
            ),
            (
                "concrete specialization as base",
                "template <class T> struct Z : B1, B2 {};
template <class T> int g(T) { struct L : Z<int> {} l; return l./*Q*/N::B::m(); }
int main() { return g(0); }",
            ),
            (
                "members of other kinds named N",
                "struct F : B1, B2 { int N(); };
template <class T> int g(T) { struct L : F { void B(); } l; return l./*Q*/N::B::m(); }
int main() { return g(0); }",
            ),
        ],
        &["N proven", "B proven"],
    );
    check(
        "member_qual_type_first",
        &[(
            "type alias",
            "using AL = B1;
template <class T> int g(T) { struct L : B1, B2 {} l; return l./*Q*/AL::m(); }
int main() { return g(0); }",
        )],
        &["AL proven"],
    );
}

/// The current instantiation whose base is a class that encloses it: that
/// base is no dependent base ([temp.dep.type]/3).
#[test]
fn proven_with_an_enclosing_class_as_base() {
    check(
        "member_qual_enclosing",
        &[(
            "member class derived from its enclosing class",
            "template <class T> struct A : B1, B2 { struct I { struct C; }; };
template <class T> struct A<T>::I::C : A<T> { int g() { return this->/*Q*/N::B::m(); } };
int main() { return A<int>::I::C{}.g(); }",
        )],
        &["N proven", "B proven"],
    );
}

/// Outside its own members, a class that a specialization can change. In
/// each program clang 19 and 22 call `B2::m`, so a proven route would be
/// wrong.
#[test]
fn no_proof_where_a_specialization_supplies_the_name() {
    check(
        "member_qual_open",
        &[
            (
                "member class, explicitly specialized",
                "template <class T> struct A {
  struct M : B1, B2 {};
  int g() { M x; return x./*Q*/N::B::m(); }
};
template <> struct A<int>::M : X {};
int main() { return A<int>{}.g(); }",
            ),
            (
                "member class defined later",
                "template <class T> struct A { struct M; int g(M &x) { return x./*Q*/N::B::m(); } };
template <class T> struct A<T>::M : X {};
int main() { A<int>::M m; return A<int>{}.g(m); }",
            ),
            (
                "local class with a dependent base",
                "template <class T> int g(T) { struct L : B1, B2, T {} l; \
                 return l./*Q*/N::B::m(); }
int main() { return g(HN{}); }",
            ),
            (
                "local class with a pack of bases",
                "template <class... T> int g(T...) { struct L : B1, B2, T... {} l; \
                 return l./*Q*/N::B::m(); }
int main() { return g(HN{}); }",
            ),
            (
                "dependent base of the base",
                "template <class T> int g(T) { struct K : T {}; struct L : B1, B2, K {} l; \
                 return l./*Q*/N::B::m(); }
int main() { return g(HN{}); }",
            ),
            (
                "base is a member class, explicitly specialized",
                "template <class T> struct A {
  struct M : B1, B2 {};
  int g() { struct L : M {} l; return l./*Q*/N::B::m(); }
};
template <> struct A<int>::M : X {};
int main() { return A<int>{}.g(); }",
            ),
            (
                "base is the enclosing class, which has a dependent base",
                "template <class T> struct C : T, B1, B2 {
  int g() { struct L : C {} l; return l./*Q*/N::B::m(); }
};
int main() { return C<HN>{}.g(); }",
            ),
            (
                "base is another specialization of the enclosing class",
                "template <class T> struct C : B1, B2 {
  int g() { struct L : C<T *> {} l; return l./*Q*/N::B::m(); }
};
template <> struct C<int *> : X {};
int main() { return C<int>{}.g(); }",
            ),
        ],
        &["N templated-class", "B templated-class"],
    );
    check(
        "member_qual_object",
        &[(
            "object of dependent type",
            "template <class T> int g(T x) { return x./*Q*/N::B::m(); }
int main() { return g(X{}); }",
        )],
        &["N dependent-object", "B dependent-object"],
    );
}

/// `this->` in a class with a dependent base: a specialization of the base
/// can supply the first name ([temp.dep.type]/5.4), for a namespace as for
/// the type of WP-5595.
#[test]
fn no_proof_for_this_with_a_dependent_base() {
    check(
        "member_qual_this",
        &[
            (
                "specialized base",
                "template <class T> struct B0 {};
template <> struct B0<int> : HN {};
template <class T> struct C : B0<T>, B1, B2 { int g() { return this->/*Q*/N::B::m(); } };
int main() { return C<int>{}.g(); }",
            ),
            (
                "base is a member class",
                "template <class T> struct A {
  struct M : B1, B2 {};
  struct D : M { int g() { return this->/*Q*/N::B::m(); } };
};
template <> struct A<int>::M : X {};
int main() { return A<int>::D{}.g(); }",
            ),
        ],
        &["N dependent-base", "B dependent-base"],
    );
    check(
        "member_qual_this_type",
        &[(
            "a type first",
            "using AL = B1;
template <class T> struct B0 {};
template <class T> struct C : B0<T>, B1, B2 { int g() { return this->/*Q*/AL::m(); } };
int main() { return C<int>{}.g(); }",
        )],
        &["AL dependent-base"],
    );
}

/// The object's class has the name itself: no route of either kind.
#[test]
fn none_where_the_class_has_the_name() {
    check(
        "member_qual_own",
        &[(
            "concrete base with a member class N",
            "template <class T> int g(T) { struct L : X {} l; return l./*Q*/N::B::m(); }
int main() { return g(0); }",
        )],
        &["N none", "B none"],
    );
}

/// The ways a namespace `legacy::In` can bring another namespace's `Base`.
const NAMESPACE_FORMS: [(&str, &str); 3] = [
    ("alias", "namespace legacy { namespace In = ::acme; }"),
    ("using-directive", "namespace legacy { namespace In { using namespace ::acme; } }"),
    (
        "inline",
        "namespace legacy { namespace In { inline namespace v { struct Base { int m(); }; } } }",
    ),
];

/// `l.legacy::In::Base::m()` on a local class has the routes that the same
/// words on an object of a class outside every template have; with a
/// dependent base beside, `this->` has none.
#[test]
fn routes_equal_those_of_a_concrete_object() {
    for (form, ns) in NAMESPACE_FORMS {
        let src = format!(
            "namespace acme {{ struct Base {{ int m(); }}; }}
{ns}
struct D : legacy::In::Base {{}};
template <class T> struct B0 {{}};
int concrete(D l) {{ return l./*Q*/legacy::In::Base::m(); }}
template <class T> int local(T) {{ struct L : legacy::In::Base {{}} l; return l./*Q*/legacy::In::Base::m(); }}
template <class T> struct C : B0<T>, legacy::In::Base {{ int g() {{ return this->/*Q*/legacy::In::Base::m(); }} }};
int main() {{ return local(0) + C<int>{{}}.g(); }}
"
        );
        each_mode("member_qual_forms", &src, |fe, mode| {
            let rows = marked(fe, &src);
            let on = |line| rows.iter().filter(move |r| r.0 == line).map(|r| (r.1.as_str(), r.2));
            let states = |line| on(line).map(|(name, id)| state(fe, name, id)).collect::<Vec<_>>();
            let proven = ["legacy proven", "In proven", "Base proven"];
            assert_eq!(states(5), proven, "{form}: {mode}");
            assert_eq!(states(6), proven, "{form}: {mode}");
            assert_eq!(
                states(7),
                ["legacy dependent-base", "In dependent-base", "Base dependent-base"],
                "{form}: {mode}"
            );
            let refs = &fe.ast.written_refs;
            for ((name, want), (_, got)) in on(5).zip(on(6)) {
                let what = format!("{form}, {name}: {mode}");
                assert_eq!(refs.routes(got), refs.routes(want), "{what}");
                assert_eq!(refs.get(got).entity, refs.get(want).entity, "{what}");
                assert_eq!(refs.get(got).found, refs.get(want).found, "{what}");
            }
        });
    }
}

/// A namespace that gets the second name between the definition and the
/// instantiation: the route is that of the declaration the definition found
/// and kiln calls. Clang takes the later one (docs/status/deviations.md).
#[test]
fn a_later_name_in_the_namespace_does_not_change_the_route() {
    let src = format!(
        "{HEAD}namespace N1 {{ using B = B1; }}
namespace O {{ using namespace N1; }}
template <class T> int g(T) {{ struct L : B1, B2 {{}} l; return l./*Q*/O::B::m(); }}
namespace O {{ using B = B2; }}
int main() {{ return g(0); }}
"
    );
    each_mode("member_qual_later", &src, |fe, mode| {
        let rows = marked(fe, &src);
        let got: Vec<_> = rows.iter().map(|(_, name, id)| state(fe, name, *id)).collect();
        assert_eq!(got, ["O proven", "B proven"], "{mode}");
        let refs = &fe.ast.written_refs;
        let found = refs.routes(rows[1].2)[0].found;
        let lc = fe.sm.line_col(fe.sm.spelling_loc(fe.ast.decls.get(found).loc())).unwrap();
        assert_eq!(lc.line, 6, "{mode}: the alias in N1");
    });
}

/// Runs kiln++ in `dir` and returns its standard output.
fn kiln(dir: &std::path::Path, args: &[&str]) -> String {
    let bin = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = std::process::Command::new(bin).current_dir(dir).args(args).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(out.status.success(), "kiln++ {args:?}: {}", text(&out.stderr));
    let err = text(&out.stderr);
    if args.contains(&"-include-pch") {
        assert!(err.contains("snapshot"), "no snapshot read: {err}");
    }
    if args.contains(&"-fkiln-bmi-image") && args.contains(&"imp.cpp") {
        assert!(err.contains("imported 'm' from its declaration image"), "{err}");
    }
    text(&out.stdout)
}

/// The routes of the qualifiers of `local`, in order.
fn local_routes(dump: &str) -> Vec<String> {
    dump.lines()
        .filter(|l| l.contains("  nns  ") && l.contains(" in=local@"))
        .map(|l| {
            assert!(!l.contains("def-only="), "{l}");
            l.split_once(" routes=").unwrap_or_else(|| panic!("no route: {l}")).1.to_owned()
        })
        .collect()
}

/// The text, a PCH, a replayed module unit and a module's declaration image
/// give the same routes.
#[test]
fn carried_like_the_text() {
    let dir = scratch("member_qual_carried");
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    for (form, ns) in NAMESPACE_FORMS {
        let head = format!("namespace acme {{ struct Base {{ int m(); }}; }}\n{ns}\n");
        let local = "template <class T> int local(T) { struct L : legacy::In::Base {} l; \
                     return l.legacy::In::Base::m(); }\n";
        let main = "int use() { return local(0); }\n";
        write("h.h", &format!("{head}{local}"));
        write("text.cpp", &format!("#include \"h.h\"\n{main}"));
        write("use.cpp", main);
        write("m.cppm", &format!("export module m; {head}export {local}"));
        write("imp.cpp", &format!("import m;\n{main}"));
        for level in ["-fclang-compat=19", "-fclang-compat=22"] {
            let run = |args: &[&str]| {
                kiln(&dir, &[&["-std=c++20", TARGET, level, "-fkiln-written-refs"], args].concat())
            };
            let read = |args: &[&str]| {
                let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
                local_routes(&run(&[&dump, args].concat()))
            };
            let text = read(&["text.cpp"]);
            assert_eq!(text.len(), 3, "{form}: {text:?}");
            run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
            assert_eq!(read(&["-include-pch", "h.pch", "use.cpp"]), text, "{form} {level} PCH");
            run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
            let replayed = read(&["-fmodule-file=m=m.pcm", "imp.cpp"]);
            assert_eq!(replayed.len(), 3, "{form} {level}: {replayed:?}");
            run(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
            let image = read(&["-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "imp.cpp"]);
            assert_eq!(image, replayed, "{form} {level} image");
        }
    }
}
