//! Definition-only routes: what the definition context finds for a
//! member-access qualifier that a specialization can look up again
//! (spec/ast.md §18.16.9, WP-5764).

#![forbid(unsafe_code)]

mod scratch;

use kiln_ast::written_refs::{
    DefOnlySite, QualStep, RefRole, RouteState, WrittenRefId, WrittenRefs,
};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use scratch::scratch;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// Parses `src` at both compatibility levels, in C++17, 20 and 23, with and
/// without keys.
fn each_mode(label: &str, src: &str, errors: bool, check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync) {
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
                assert_eq!(report.errors != 0, errors, "{what}: {:?}", report.first_error);
            }
        }
    }
}

fn name(ast: &Ast, d: DeclId) -> String {
    if d == ast.tu {
        return "::".to_owned();
    }
    let mut out = String::new();
    kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut out);
    out
}

/// `<line> <component> <site>: <scope>[>step...]-><found>, ...` for every
/// definition-only entry, in entry order.
fn def_only(fe: &FrontEnd<'_, '_>) -> Vec<String> {
    let ast = fe.ast;
    ast.written_refs
        .def_only_entries()
        .map(|(id, set)| {
            let row = ast.written_refs.get(id);
            assert_not_proven(&ast.written_refs, id);
            let line = fe.sm.line_col(fe.sm.spelling_loc(row.range.lo)).unwrap().line;
            let text = fe.sm.span_text(row.range).unwrap();
            let mut routes: Vec<String> = Vec::new();
            for r in &set.routes {
                let mut s = name(ast, r.scope);
                for step in &r.steps {
                    s += &match *step {
                        QualStep::Udir(d) => {
                            format!(">udir {}", name(ast, ast.using_directive_scopes(d).unwrap().1))
                        }
                        QualStep::Inline(d) => format!(">inline {}", name(ast, d)),
                        QualStep::AnonRecord(_) => ">anon".to_owned(),
                    };
                }
                routes.push(s + "->" + &name(ast, r.found));
            }
            let what = match (set.complete, set.ambiguous) {
                (false, _) => "incomplete".to_owned(),
                (true, true) => format!("ambiguous {}", routes.join(", ")),
                (true, false) => routes.join(", "),
            };
            format!("{line} {text} {}: {what}", set.site.name())
        })
        .collect()
}

/// Every accessor a reader of proven routes uses answers as if the entry
/// had none.
fn assert_not_proven(refs: &WrittenRefs, id: WrittenRefId) {
    assert_eq!(refs.route_state(id), RouteState::NotInScope);
    assert!(refs.route_set_id(id).is_none());
    assert!(refs.routes(id).is_empty());
    assert!(!refs.routes_complete(id));
}

#[track_caller]
fn expect(label: &str, src: &str, errors: bool, want: &[&str]) {
    each_mode(label, src, errors, |fe, what| assert_eq!(def_only(fe), want, "{what}"));
}

/// `this->` in a class template with a dependent base, and an object of a
/// local class of a function template.
#[test]
fn plain_qualifiers() {
    expect(
        "def_only_this",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
template <class T> struct A {};
template <class T> struct C : A<T>, legacy::B { int g() { return this->legacy::B::m(); } };
int main() { return C<int>{}.g(); }
",
        false,
        &["3 legacy dependent-base: ::->legacy", "3 B dependent-base: legacy->legacy::B"],
    );
    expect(
        "def_only_local",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
template <class T> int g(T) { struct L : legacy::B {} l; return l.legacy::B::m(); }
int main() { return g(1); }
",
        false,
        &["2 legacy templated-class: ::->legacy", "2 B templated-class: legacy->legacy::B"],
    );
}

const FORMS: &str = "\
namespace legacy {
  struct B { int m() { return 4; } };
  inline namespace v1 { struct I { int m() { return 5; } }; }
  template <class T> struct Tm { int m() { return 6; } };
  namespace in { struct U { int m() { return 7; } }; }
  using namespace in;
}
namespace AL = legacy;
namespace outer { using namespace legacy; }
template <class T> struct A {};
template <class T> struct C : A<T>, legacy::B, legacy::I, legacy::Tm<int>, legacy::U {
  int alias() { return this->AL::B::m(); }
  int directive() { return this->outer::B::m(); }
  int inline_found() { return this->legacy::I::m(); }
  int inline_named() { return this->legacy::v1::I::m(); }
  int template_id() { return this->legacy::Tm<int>::m(); }
  int directive_later() { return this->legacy::U::m(); }
  int dot() { return (*this).legacy::B::m(); }
  int rooted() { return this->::legacy::B::m(); }
  int decltype_first() { return this->decltype(legacy::B())::m(); }
  struct N : A<T>, legacy::B { int n() { return this->legacy::B::m(); } };
  int nested() { N n; return n.legacy::B::m(); }
};
int main() {
  C<int> c;
  C<int>::N n;
  return c.alias() + c.directive() + c.inline_found() + c.inline_named() + c.template_id()
       + c.directive_later() + c.dot() + c.rooted() + c.decltype_first() + n.n() + c.nested();
}
";

/// Aliases, using-directives, inline namespaces, template-ids and nested
/// classes. A rooted qualifier and the names inside `decltype` keep proven
/// routes.
#[test]
fn wider_forms() {
    expect(
        "def_only_forms",
        FORMS,
        false,
        &[
            "12 AL dependent-base: ::->AL",
            "12 B dependent-base: legacy->legacy::B",
            "13 outer dependent-base: ::->outer",
            "13 B dependent-base: outer>udir legacy->legacy::B",
            "14 legacy dependent-base: ::->legacy",
            "14 I dependent-base: legacy>inline legacy::v1->legacy::I",
            "15 legacy dependent-base: ::->legacy",
            "15 v1 dependent-base: legacy->legacy::v1",
            "15 I dependent-base: legacy::v1->legacy::I",
            "16 legacy dependent-base: ::->legacy",
            "16 Tm dependent-base: legacy->legacy::Tm",
            "17 legacy dependent-base: ::->legacy",
            "17 U dependent-base: legacy>udir legacy::in->legacy::in::U",
            "18 legacy dependent-base: ::->legacy",
            "18 B dependent-base: legacy->legacy::B",
            "21 legacy dependent-base: ::->legacy",
            "21 B dependent-base: legacy->legacy::B",
            "22 legacy templated-class: ::->legacy",
            "22 B templated-class: legacy->legacy::B",
        ],
    );
}

/// A first component that names a type or a template: a record in a class
/// template with a dependent base, where WP-5523 removed a route, and none
/// where there never was one (an object of dependent type, a member or local
/// class of a template, an injected-class-name).
#[test]
fn type_names() {
    expect(
        "def_only_types",
        "\
namespace legacy {
struct Base { int m() { return 1; } };
using AL = Base;
template <class U> struct TB { int k() { return 2; } };
template <class U> using AT = TB<U>;
template <class T> struct H : T, Base, TB<int> {
  int alias() { return this->AL::m(); }
  int alias_template() { return this->AT<int>::k(); }
  int keyword() { return this->template AT<int>::k(); }
  int injected() { return this->Base::m() + this->TB<int>::k(); }
  int out();
  struct N : T, Base { int m2() { return this->AL::m(); } };
  int nested(N n) { return n.AL::m(); }
};
template <class T> int H<T>::out() { return this->AL::m(); }
template <class T> struct H<T *> : T, Base { int partial() { return this->AL::m(); } };
template <class T> struct TC : TB<T> { int k2() { return this->TB<T>::k() + this->AT<T>::k(); } };
template <class T> int object(T t) { return t.AL::m() + t.template AT<int>::k(); }
template <class T> int local(T) { struct L : T, Base {} l; return l.AL::m(); }
}
namespace user {
using legacy::AL;
using namespace legacy;
template <class T> struct S : T, Base { int s() { return this->AL::m() + this->AT<T>::k(); } };
}
int main() { return 0; }
",
        false,
        &[
            "7 AL dependent-base: legacy->legacy::AL",
            "8 AT dependent-base: legacy->legacy::AT",
            "9 AT dependent-base: legacy->legacy::AT",
            "15 AL dependent-base: legacy->legacy::AL",
            "16 AL dependent-base: legacy->legacy::AL",
            "17 TB dependent-base: legacy->legacy::TB",
            "17 AT dependent-base: legacy->legacy::AT",
            "24 AL dependent-base: user->user::AL",
            "24 AT dependent-base: ::>udir legacy->legacy::AT",
        ],
    );
}

/// The definition context's lookup is ambiguous or finds nothing it can
/// give the routes of: no complete record. Two routes to one entity are not
/// ambiguous.
#[test]
fn no_complete_record_without_one_answer() {
    const HEAD: &str = "\
namespace l1 { struct B { int m() { return 1; } }; }
namespace l2 { using l1::B; }
namespace l3 { struct B { int m() { return 3; } }; }
namespace same { using namespace l1; using namespace l2; }
namespace both { using namespace l1; using namespace l3; }
template <class T> struct A {};
";
    expect(
        "def_only_two_routes",
        &format!(
            "{HEAD}\
template <class T> struct C : A<T>, l1::B {{ int g() {{ return this->same::B::m(); }} }};
template <class T> int o(T t) {{ return t.both::Only::m(); }}
int main() {{ return C<int>{{}}.g(); }}
"
        ),
        false,
        &[
            "7 same dependent-base: ::->same",
            "7 B dependent-base: same>udir l2->l2::B, same>udir l1->l1::B",
            "8 both dependent-object: ::->both",
            "8 Only dependent-object: incomplete",
        ],
    );
    // The ambiguous component has no entry at all.
    expect(
        "def_only_ambiguous",
        &format!(
            "{HEAD}\
template <class T> struct C : A<T>, l1::B {{ int g() {{ return this->both::B::m(); }} }};
template <class T> int o(T t) {{ return t.both::B::m(); }}
int main() {{ return 0; }}
"
        ),
        true,
        &["7 both dependent-base: ::->both", "8 both dependent-object: ::->both"],
    );
}

/// An object of dependent type.
#[test]
fn dependent_object() {
    expect(
        "def_only_object",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
namespace AL = legacy;
struct D : legacy::B {};
template <class T> int dot(T t) { return t.legacy::B::m(); }
template <class T> int arrow(T *t) { return t->AL::B::m(); }
int main() { D d; return dot(d) + arrow(&d); }
",
        false,
        &[
            "4 legacy dependent-object: ::->legacy",
            "4 B dependent-object: legacy->legacy::B",
            "5 AL dependent-object: ::->AL",
            "5 B dependent-object: legacy->legacy::B",
        ],
    );
}

/// The order of the forms: a local class with a dependent base is
/// `TemplatedClass` outside its members and `DependentBase` in them.
#[test]
fn first_reason_is_recorded() {
    expect(
        "def_only_order",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
template <class T> struct A {};
template <class T> int g(T) {
  struct L : A<T>, legacy::B {
    int in() { return this->legacy::B::m(); }
  } l;
  return l.in() + l.legacy::B::m();
}
int main() { return g(1); }
",
        false,
        &[
            "5 legacy dependent-base: ::->legacy",
            "5 B dependent-base: legacy->legacy::B",
            "7 legacy templated-class: ::->legacy",
            "7 B templated-class: legacy->legacy::B",
        ],
    );
    assert!(DefOnlySite::ALL.is_sorted());
}

/// No record where the routes are proven, or where the object's class has
/// the name: no dependent base, a concrete object, an injected-class-name.
#[test]
fn proven_and_class_names_have_none() {
    each_mode(
        "def_only_none",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
template <class T> struct A {};
template <class T> struct C : legacy::B { int g() { return this->legacy::B::m(); } };
struct D : legacy::B {};
using namespace legacy;
template <class T> struct E : A<T>, B { int g() { return this->B::m(); } };
int main() { D d; return d.legacy::B::m() + C<int>{}.g() + E<int>{}.g(); }
",
        false,
        |fe, what| {
            assert_eq!(def_only(fe), [""; 0], "{what}");
            let refs = &fe.ast.written_refs;
            let proven = refs
                .iter()
                .filter(|&(id, r)| {
                    r.role == RefRole::Nns && refs.route_state(id) == RouteState::Complete
                })
                .count();
            assert!(proven >= 4, "{what}: {proven}");
        },
    );
}

/// Runs kiln++ in `dir` and returns its standard output.
fn kiln(dir: &std::path::Path, args: &[&str]) -> (String, String) {
    let bin = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = std::process::Command::new(bin).current_dir(dir).args(args).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(out.status.success(), "kiln++ {args:?}: {}", text(&out.stderr));
    (text(&out.stdout), text(&out.stderr))
}

/// The `def-only=` fields of a dump, in order.
fn fields(dump: &str) -> Vec<String> {
    dump.lines()
        .filter_map(|l| {
            let f = l.split(' ').find(|w| w.starts_with("def-only="))?;
            assert!(!l.contains("routes="), "both kinds on one line: {l}");
            Some(f.to_owned())
        })
        .collect()
}

/// The text, a PCH, a replayed module unit and a module's declaration image
/// give the same records.
#[test]
fn carried_like_the_text() {
    let dir = scratch("def_only_carried");
    let body = FORMS.split("int main()").next().unwrap();
    std::fs::write(dir.join("h.h"), body).unwrap();
    let exported = body
        .replace("namespace legacy {", "export namespace legacy {")
        .replacen("template <class T> struct A", "export template <class T> struct A", 1)
        .replacen("template <class T> struct C", "export template <class T> struct C", 1);
    std::fs::write(dir.join("m.cppm"), format!("export module m; {exported}")).unwrap();
    std::fs::write(
        dir.join("text.cpp"),
        "#include \"h.h\"\nint use(C<int> c) { return c.dot(); }\n",
    )
    .unwrap();
    std::fs::write(dir.join("use.cpp"), "int use(C<int> c) { return c.dot(); }\n").unwrap();
    std::fs::write(dir.join("imp.cpp"), "import m;\nint use(C<int> c) { return c.dot(); }\n")
        .unwrap();
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for keys in [&[][..], &["-fkiln-written-ref-keys"][..]] {
            let base = [&["-std=c++20", TARGET, level, "-fkiln-written-refs"][..], keys].concat();
            let run = |args: &[&str]| kiln(&dir, &[&base[..], args].concat());
            let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
            let read = |args: &[&str], used: &str| {
                let (out, err) = run(&[&dump[..], args].concat());
                assert!(err.contains(used), "{level} {args:?}: {err}");
                fields(&out)
            };
            let text = read(&["text.cpp"], "");
            assert_eq!(text.len(), 19, "{text:?}");
            run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
            assert_eq!(
                read(&["-include-pch", "h.pch", "use.cpp"], "snapshot"),
                text,
                "{level} PCH"
            );
            run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
            let at_import = ["-fmodule-file=m=m.pcm", "imp.cpp"];
            let replayed = read(&at_import, "");
            run(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
            let image = read(
                &[&["-fkiln-bmi-image"][..], &at_import].concat(),
                "imported 'm' from its declaration image",
            );
            assert_eq!(image, replayed, "{level} image");
            assert_eq!(image.len(), text.len(), "{level}: {image:?}");
        }
    }
}
