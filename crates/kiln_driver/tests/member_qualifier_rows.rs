//! The per-specialization rows of a member access's qualifier on an object
//! of dependent type (spec/ast.md §18.9.1, WP-5661): each says what the same
//! words on an object of the specialization's class are recorded as.

#![forbid(unsafe_code)]

mod scratch;

use scratch::scratch;
use std::path::Path;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// A class `D` derived from `legacy::In::Base`; the classes whose names
/// begin with `H` give a class derived from them a member of that name.
const HEAD: &str = "\
namespace legacy { namespace In {
struct Base { int m() { return 1; } int v = 1; static int s() { return 1; } template <class U> int f() { return 1; } int o(int) { return 1; } int o(char) { return 1; } };
template <class U> struct TB { int t() { return 1; } };
} }
namespace legacy { using TD = In::Base; using In::Base; namespace NA = In; }
namespace AN = legacy;
struct D : legacy::In::Base, legacy::In::TB<int> {};
struct HL { struct legacy { struct In { struct Base { int m() { return 2; } template <class U> int f() { return 2; } int o(int) { return 2; } int o(char) { return 2; } }; }; }; };
struct E : legacy::In::Base, HL, HL::legacy::In::Base {};
";

/// Runs kiln++ in `dir` and returns its standard output.
fn kiln(dir: &Path, args: &[&str]) -> String {
    let bin = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = std::process::Command::new(bin).current_dir(dir).args(args).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(out.status.success(), "kiln++ {args:?}: {}", text(&out.stderr));
    let err = text(&out.stderr);
    if args.contains(&"-include-pch") {
        assert!(err.contains("snapshot matches; restoring it"), "no snapshot read: {err}");
    }
    if args.contains(&"-fkiln-bmi-image") && args.contains(&"imp.cpp") {
        assert!(err.contains("imported 'n' from its declaration image"), "{err}");
    }
    text(&out.stdout)
}

/// The qualifier lines of `dump` for source line `line`: the rows of a
/// specialization (`spec`), or the entries. Without position, qualifier
/// link, holder and specialization, which differ between the same words at
/// two places.
fn nns(dump: &str, line: usize, spec: bool) -> Vec<String> {
    dump.lines()
        .filter(|l| l.starts_with(&format!("{line}:")) && l.contains("  nns  "))
        .filter(|l| l.contains(" spec=") == spec)
        .map(|l| {
            let words = l
                .split_whitespace()
                .skip(2)
                .filter(|w| !["q=", "in=", "spec=", "def-only="].iter().any(|p| w.starts_with(p)));
            words.collect::<Vec<_>>().join(" ")
        })
        .collect()
}

/// Dumps `src` at both compatibility levels, with and without keys.
fn each_mode(label: &str, src: &str, check: impl Fn(&str, &str)) {
    let dir = scratch(label);
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for keys in ["-fkiln-written-refs", "-fkiln-written-ref-keys"] {
            let args = ["-std=c++20", TARGET, level, keys, "-fsyntax-only"];
            let dump = kiln(&dir, &[&args[..], &["-fkiln-dump-written-refs", "t.cpp"]].concat());
            check(&dump, &format!("{label}: {level} {keys}"));
        }
    }
}

/// The line of `src` that contains `marker`.
fn line_of(src: &str, marker: &str) -> usize {
    1 + src.lines().position(|l| l.contains(marker)).unwrap_or_else(|| panic!("no {marker}"))
}

/// `dep` holds the access in a template (at `/*P*/`), `control` the same
/// words on an object of the class: `want` names have rows, the rows are
/// the control's entries, and the pattern keeps no proven route.
fn same_as_control(label: &str, head: &str, dep: &str, control: &str, want: usize) {
    let src = format!("{HEAD}{head}\n/*P*/ {dep}\n/*C*/ {control}\n");
    let (p, c) = (line_of(&src, "/*P*/"), line_of(&src, "/*C*/"));
    each_mode(label, &src, |dump, mode| {
        let control = nns(dump, c, false);
        assert_eq!(control.len(), want, "{mode}: {control:?}");
        assert_eq!(nns(dump, p, true), control, "{mode}");
        for entry in nns(dump, p, false) {
            assert!(!entry.contains("routes="), "{mode}: pattern {entry}");
        }
    });
}

/// Every way to write the access, with a namespace first.
#[test]
fn rows_equal_the_entries_of_a_concrete_object() {
    let q = "legacy::In::Base::m()";
    let on_x = |what: &str, access: &str, names: usize| {
        same_as_control(
            &format!("member_rows_{what}"),
            "",
            &format!("template <class T> int g(T x) {{ return {access}; }} int u = g(D{{}});"),
            &format!("int c(D x) {{ return {access}; }}"),
            names,
        );
    };
    on_x("call", &format!("x.{q}"), 3);
    on_x("arrow", &format!("(&x)->{q}"), 3);
    on_x("data", "x.legacy::In::Base::v", 3);
    on_x("static", "x.legacy::In::Base::s()", 3);
    on_x("template_member", "x.legacy::In::Base::template f<int>()", 3);
    on_x("template_id", "x.legacy::In::template TB<int>::t()", 3);
    on_x("typedef", "x.legacy::TD::m()", 2);
    on_x("using_declaration", "x.legacy::Base::m()", 2);
    on_x("aliases", "x.AN::NA::Base::m()", 3);
    let forms = [
        (
            "class_member",
            format!(
                "template <class T> struct C {{ int g(T x) {{ return x.{q}; }} }}; int u = C<D>{{}}.g(D{{}});"
            ),
        ),
        ("lambda", format!("auto g = [](auto x) {{ return x.{q}; }}; int u = g(D{{}});")),
        (
            "default_argument",
            format!(
                "template <class T> int g(T x, int i = T{{}}.{q}) {{ return i; }} int u = g(D{{}});"
            ),
        ),
        (
            "nested_lambda",
            format!(
                "template <class T> int g(T x) {{ return [&](auto) {{ return x.{q}; }}(0); }} int u = g(D{{}});"
            ),
        ),
        (
            "member_class",
            format!(
                "template <class T> struct A {{ struct N : T {{}}; int g() {{ N n; return n.{q}; }} }}; int u = A<D>{{}}.g();"
            ),
        ),
        (
            "member_class_without_base",
            format!(
                "template <class T> struct A {{ struct N : D {{}} n; int g() {{ return n.{q}; }} }}; int u = A<D>{{}}.g();"
            ),
        ),
        (
            "local_class",
            format!(
                "template <class T> int g() {{ struct L : T {{}} l; return l.{q}; }} int u = g<D>();"
            ),
        ),
        (
            "array",
            format!("template <class T> int g() {{ T x[1]; return x->{q}; }} int u = g<D>();"),
        ),
        (
            "operator_arrow",
            format!(
                "template <class T> struct P {{ T *t; T *operator->() {{ return t; }} }}; template <class T> int g(P<T> x) {{ return x->{q}; }} int c(P<D> p) {{ return g(p); }}"
            ),
        ),
        (
            "this",
            format!(
                "template <class T> struct C : T {{ int g() {{ return this->{q}; }} }}; int u = C<D>{{}}.g();"
            ),
        ),
    ];
    for (what, dep) in forms {
        same_as_control(
            &format!("member_rows_{what}"),
            "",
            &dep,
            &format!("int c(D x) {{ return x.{q}; }}"),
            3,
        );
    }
}

/// A using-directive that the definition's lookup went through is on the
/// row, for the first name and for a later one.
#[test]
fn rows_have_the_using_directives() {
    let first = "using namespace legacy;";
    let later = "namespace O { using namespace legacy::In; }";
    for (what, head, access) in
        [("first", first, "x.In::Base::m()"), ("later", later, "x.O::Base::m()")]
    {
        let label = format!("member_rows_udir_{what}");
        let dep = format!("template <class T> int g(T x) {{ return {access}; }} int u = g(D{{}});");
        let control = format!("int c(D x) {{ return {access}; }}");
        same_as_control(&label, head, &dep, &control, 2);
        let src = format!("{HEAD}{head}\n/*P*/ {dep}\n");
        each_mode(&label, &src, |dump, mode| {
            let rows = nns(dump, line_of(&src, "/*P*/"), true);
            let through = rows.iter().filter(|r| r.contains(" udir=") && r.contains("routes="));
            assert_eq!(through.count(), 1, "{mode}: {rows:?}");
        });
    }
}

/// A type named first: the rows have the routes that the same words have on
/// an object of the class, through an alias, a using-declaration, a
/// using-directive and an enclosing namespace. The pattern's entry has a
/// definition-only record.
#[test]
fn rows_of_a_type_named_first() {
    for (what, head, first) in [
        ("alias", "using AL = legacy::In::Base;", "AL"),
        ("typedef", "typedef legacy::TD AT;", "AT"),
        ("shadow", "namespace A { using AL = legacy::In::Base; } using A::AL;", "AL"),
        ("directive", "namespace A { using AL = legacy::In::Base; } using namespace A;", "AL"),
        (
            "directives",
            "namespace A { using AL = legacy::In::Base; } namespace B { using namespace A; } using namespace B;",
            "AL",
        ),
    ] {
        let label = format!("member_rows_type_{what}");
        let dep =
            format!("template <class T> int g(T x) {{ return x.{first}::m(); }} int u = g(D{{}});");
        same_as_control(&label, head, &dep, &format!("int c(D x) {{ return x.{first}::m(); }}"), 1);
        let src = format!("{HEAD}{head}\n/*P*/ {dep}\n");
        each_mode(&label, &src, |dump, mode| {
            let p = line_of(&src, "/*P*/");
            let rows = nns(dump, p, true);
            assert!(rows.len() == 1 && rows[0].contains("routes=ord("), "{mode}: {rows:?}");
            let entry = |l: &&str| {
                l.starts_with(&format!("{p}:")) && l.contains("  nns  ") && !l.contains(" spec=")
            };
            let entry = dump.lines().find(entry).unwrap();
            let route = rows[0].split_once("routes=").unwrap().1;
            let record = format!("def-only=dependent-object,base=unknown:{route}");
            assert!(entry.ends_with(&record), "{mode}: {entry}");
        });
    }
}

/// The class finds more than one type by the name, the definition's among
/// them: the access keeps the definition's, and the row does not call it the
/// class's.
#[test]
fn an_ambiguous_name_in_the_class() {
    let src = format!(
        "{HEAD}using legacy::In::Base;
struct X {{ using Base = legacy::In::Base; }}; struct Y {{ struct Base {{}}; }};
struct D1 : legacy::In::Base, X, Y {{}}; struct D2 : X, Y, legacy::In::Base {{}};
/*S*/ template <class T> struct C : T {{ int g() {{ return this->Base::m(); }} }};
int u = C<D1>{{}}.g() + C<D2>{{}}.g();
"
    );
    each_mode("member_rows_ambiguous", &src, |dump, mode| {
        let at = |spec| nns(dump, line_of(&src, "/*S*/"), spec);
        let entries = at(false);
        assert_eq!(entries.len(), 1, "{mode}: {entries:?}");
        assert_eq!(at(true), [entries[0].clone(), entries[0].clone()], "{mode}");
    });
}

/// `X` of `x.T::X::template f<int>()` has the row it has in `x.T::X::m()`.
#[test]
fn rows_before_member_template_arguments() {
    let src = "\
struct A { struct X { template <class U> int f() { return 1; } int m() { return 1; } }; };
struct D : A::X {};
template <class T> int f(T x) { return x.T::X::template f<int>(); }
template <class T> int m(T x) { return x.T::X::m(); }
int u = f(D{}) + m(D{});
";
    each_mode("member_rows_member_template", src, |dump, mode| {
        let rows = nns(dump, 3, true);
        assert!(rows.len() == 1 && rows[0].starts_with("'X' -> A::X@"), "{mode}: {rows:?}");
        assert_eq!(rows, nns(dump, 4, true), "{mode}");
    });
}

/// An overload set or a member template-id has no qualifier once it is
/// rebuilt, before its call selects a member: its qualifier has the rows that
/// it has before a member with one function, whatever the object's class says
/// about the first name.
#[test]
fn rows_before_an_overload_set() {
    // `QQ` is the access after the object, `CC` the specialization's class.
    let objects = [
        ("object", "template <class T> int g(T x) { return x.QQ; } int u = g(CC{});"),
        (
            "operator_arrow",
            "template <class T> struct P { T *t; T *operator->() { return t; } }; template <class T> int g(P<T> x) { return x->QQ; } int c(P<CC> p) { return g(p); }",
        ),
        (
            "local_class",
            "template <class T> int g() { struct L : T {} l; return l.QQ; } int u = g<CC>();",
        ),
        (
            "member_class",
            "template <class T> struct A { struct M : T {} x; int g() { return x.QQ; } }; int u = A<CC>{}.g();",
        ),
    ];
    let names = [
        ("absent", "", "legacy::In::Base", "D", 3),
        ("other", "", "legacy::In::Base", "E", 3),
        ("same", "using legacy::In::Base;", "Base", "D", 1),
    ];
    let members = [
        ("one", "m()"),
        ("overloads", "o(1)"),
        ("dependent_argument", "o(int(sizeof(T)))"),
        ("template_id", "f<int>()"),
        ("template_keyword", "template f<int>()"),
    ];
    for (object, program) in objects {
        for (case, head, qualifier, class, count) in names {
            // Each member is on the same line of its own file, so that a class
            // of the template has one position.
            let rows_of = |member: &str, access: &str| {
                let access = format!("{qualifier}::{access}");
                let program = program.replace("QQ", &access).replace("CC", class);
                let src = format!("{HEAD}{head}\n/*P*/ {program}\n");
                let modes = std::cell::RefCell::new(Vec::new());
                let label = format!("member_rows_set_{object}_{case}_{member}");
                each_mode(&label, &src, |dump, _| {
                    modes.borrow_mut().push(nns(dump, line_of(&src, "/*P*/"), true));
                });
                modes.into_inner()
            };
            let one = rows_of(members[0].0, members[0].1);
            assert_eq!(one.len(), 4, "{object} {case}");
            for rows in &one {
                assert_eq!(rows.len(), count, "{object} {case}: {rows:?}");
                assert!(
                    match case {
                        "absent" => rows.iter().all(|r| r.contains("routes=")),
                        "other" => rows[0].contains("-> HL::legacy@"),
                        _ => rows[0].contains(" naming=") && rows[0].ends_with(" how=member"),
                    },
                    "{object} {case}: {rows:?}"
                );
            }
            for (member, access) in &members[1..] {
                assert_eq!(rows_of(member, access), one, "{object} {case} {member}");
            }
        }
    }
}

/// Naming the variable template instantiates `g` for a class with a `legacy`
/// of its own, in the middle of the outer access: both keep their rows.
#[test]
fn an_instantiation_inside_the_access() {
    let src = "\
namespace legacy { struct Base { template <class U> static inline auto v = g(U{}); }; }
struct EB { template <class U> static inline int v = 1; };
struct E : EB { struct legacy { using Base = EB; }; };
template <class T> auto g(T x) { return x.legacy::Base::template v<E>; }
struct D : legacy::Base {};
int u = g(D{});
";
    each_mode("member_rows_nested", src, |dump, mode| {
        let rows = nns(dump, 4, true);
        let routed = rows.iter().filter(|r| r.contains("routes=")).count();
        let own = rows.iter().filter(|r| r.contains("-> E::legacy")).count();
        assert_eq!((rows.len(), routed, own), (4, 2, 2), "{mode}: {rows:#?}");
    });
}

/// A satisfaction rebuilds a generic lambda's body, whose access stays
/// dependent on the lambda's own parameter: the names that the class of the
/// object was asked for are rows of the satisfaction.
#[test]
fn an_access_still_dependent_has_rows_by_key() {
    let src = format!(
        "{HEAD}
/*P*/ template <class T> concept C = requires(T t) {{ [](auto y, T z) {{ return z.legacy::In::Base::template f<decltype(y)>; }}; }};
static_assert(C<D>);
"
    );
    each_mode("member_rows_keyed", &src, |dump, mode| {
        let keyed: Vec<_> = nns(dump, line_of(&src, "/*P*/"), false)
            .into_iter()
            .filter(|r| r.contains(" key=sat:C@"))
            .collect();
        if mode.ends_with("-keys") {
            assert_eq!(keyed.len(), 3, "{mode}: {keyed:#?}");
            assert!(keyed.iter().all(|r| r.contains("routes=")), "{mode}: {keyed:#?}");
        } else {
            assert!(keyed.is_empty(), "{mode}: {keyed:#?}");
        }
    });
}

/// The class of the object has the name too, for the same type: the name is
/// the class's, so the row has no route, although the definition found the
/// type through a using-declaration ([basic.lookup.qual.general]/2-3).
#[test]
fn no_route_where_the_class_has_the_name() {
    let head = "using legacy::In::Base;
struct Typedef : legacy::In::Base { using Base = legacy::In::Base; };
struct Using : D { using D::Base; };";
    for class in ["D", "Typedef", "Using"] {
        let src = format!(
            "{HEAD}{head}
/*P*/ template <class T> int g(T x) {{ return x.Base::m(); }} int u = g({class}{{}});
/*C*/ int c({class} x) {{ return x.Base::m(); }}
"
        );
        each_mode(&format!("member_rows_trap_{class}"), &src, |dump, mode| {
            let rows = nns(dump, line_of(&src, "/*P*/"), true);
            let control = nns(dump, line_of(&src, "/*C*/"), false);
            assert_eq!(rows.len(), 1, "{mode}: {rows:?}");
            assert!(!rows[0].contains("routes="), "{mode}: {rows:?}");
            assert!(!rows[0].contains("udir="), "{mode}: {rows:?}");
            // A row also states the class the name was looked up in, unless
            // the entity is that class's own.
            let naming = if class == "Typedef" { None } else { Some(class) };
            let (row, stated) = match rows[0].split_once(" naming=") {
                Some((row, rest)) => (row, rest.split_once('@').map(|n| n.0)),
                None => (rows[0].as_str(), None),
            };
            assert_eq!(stated, naming, "{mode}: {rows:?}");
            assert!(rows[0].ends_with(" how=member"), "{mode}: {rows:?}");
            assert_eq!([row.trim_end_matches(" how=member")], control[..], "{mode}");
        });
    }
}

/// The class has another entity of the name. For an object of type `T` the
/// access takes it; for the current instantiation it keeps the
/// definition's, and the row does not prove its route.
#[test]
fn another_entity_in_the_class() {
    let src = format!(
        "{HEAD}
/*T*/ template <class T> int g(T x) {{ return x.legacy::In::Base::m(); }} int u = g(E{{}});
/*C*/ int c(E x) {{ return x.legacy::In::Base::m(); }}
/*S*/ template <class T> struct C : T {{ int g() {{ return this->legacy::In::Base::m(); }} }}; int v = C<E>{{}}.g();
"
    );
    each_mode("member_rows_hidden", &src, |dump, mode| {
        let at = |marker, spec| nns(dump, line_of(&src, marker), spec);
        let control = at("/*C*/", false);
        assert_eq!(control.len(), 3, "{mode}");
        assert!(control[0].contains("HL::legacy"), "{mode}: {control:?}");
        assert_eq!(at("/*T*/", true), control, "{mode}");
        let kept = at("/*S*/", true);
        let entries = at("/*S*/", false);
        assert_eq!(kept, entries, "{mode}");
        assert!(kept.len() == 3 && !kept.concat().contains("HL::"), "{mode}: {kept:?}");
        assert!(!kept.concat().contains("routes="), "{mode}: {kept:?}");
    });
}

/// Names that get no row: proven at the definition (`::legacy`), a template
/// parameter (`U`), a template named first, a destructor name's qualifier, and
/// a name of the template itself. The last two have none because the class has
/// no such name (else: `rows_of_the_templates_name`).
#[test]
fn no_rows_for_other_first_names() {
    for (what, program) in [
        (
            "rooted",
            "template <class T> int g(T x) { return x.::legacy::In::Base::m(); } int u = g(D{});",
        ),
        (
            "template_first",
            "using namespace legacy::In; template <class T> int g(T x) { return x.template TB<int>::t(); } int u = g(D{});",
        ),
        (
            "parameter",
            "template <class U, class T> int g(T x) { return x.U::m(); } int u = g<legacy::In::Base>(D{});",
        ),
        (
            "own_name",
            "template <class T> struct A { using X = legacy::In::Base; int g(T x) { return x.X::m(); } }; int u = A<D>{}.g(D{});",
        ),
        (
            "destructor",
            "template <class T> void g(T *x) { x->legacy::In::Base::~Base(); } void u(D *d) { g(d); }",
        ),
    ] {
        let src = format!("{HEAD}\n/*P*/ {program}\n");
        each_mode(&format!("member_rows_none_{what}"), &src, |dump, mode| {
            let rows = nns(dump, line_of(&src, "/*P*/"), true);
            assert!(rows.is_empty(), "{mode}: {rows:?}");
        });
    }
}

/// One row for a component and a specialization, however often it is used.
#[test]
fn one_row_for_each_specialization() {
    let src = format!(
        "{HEAD}struct D2 : D {{}};
/*P*/ template <class T> int g(T x) {{ return x.legacy::In::Base::m(); }}
int u = g(D{{}}) + g(D2{{}}) + g(D{{}});
int v = g(D{{}}) + g(E{{}});
"
    );
    let p = line_of(&src, "/*P*/");
    each_mode("member_rows_specs", &src, |dump, mode| {
        let raw: Vec<_> = dump
            .lines()
            .filter(|l| l.starts_with(&format!("{p}:")) && l.contains("  nns  "))
            .filter(|l| l.contains(" spec="))
            .collect();
        for spec in ["g<D>@", "g<D2>@", "g<E>@"] {
            let n = raw.iter().filter(|l| l.contains(&format!(" spec={spec}"))).count();
            assert_eq!(n, 3, "{mode}: {spec}: {raw:#?}");
        }
        assert_eq!(raw.len(), 9, "{mode}: {raw:#?}");
    });
}

/// A PCH, a replayed module unit and a declaration image give the rows of
/// the text, for a specialization made in the header, one made in the
/// importer only, and a closure whose template was instantiated in the
/// header and which is called in the importer.
#[test]
fn carried_like_the_text() {
    let dir = scratch("member_rows_carried");
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    let templates = "\
template <class T> int g(T x) { return x.legacy::In::Base::m(); }
template <class T> int t(T x) { return x.Base::m(); }
template <class T> auto l(T x) { return [=](auto) mutable { return x.legacy::In::Base::m(); }; }
";
    let head = format!("{HEAD}using legacy::In::Base;\nstruct D2 : D {{}};\n");
    let made = "inline int here() { return g(D{}) + t(D{}); }\ninline auto made = l(D{});\n";
    let main = "int use() { return here() + g(D2{}) + t(D2{}) + g(E{}) + made(0); }\n";
    // A closure in the interface leaves a module file without an image.
    let imaged_made = "inline int here() { return g(D{}) + t(D{}); }\n";
    let imaged_main = "int use() { return here() + g(D2{}) + t(D2{}) + g(E{}); }\n";
    write("h.h", &format!("{head}{templates}{made}"));
    write("text.cpp", &format!("#include \"h.h\"\n{main}"));
    write("use.cpp", main);
    write("m.cppm", &format!("export module m; export {{ {head}{templates}{made} }}"));
    write("rep.cpp", &format!("import m;\n{main}"));
    write("n.cppm", &format!("export module n; export {{ {head}{templates}{imaged_made} }}"));
    write("imp.cpp", &format!("import n;\n{imaged_main}"));
    let rows = |dump: &str| {
        let mut rows: Vec<String> = dump
            .lines()
            .filter(|l| l.contains("  nns  ") && l.contains(" spec=") && l.contains("legacy"))
            .map(|l| l.split_once("  nns  ").unwrap().1.replace("h.h:", ""))
            .collect();
        rows.sort();
        rows
    };
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for keys in ["-fkiln-written-refs", "-fkiln-written-ref-keys"] {
            let what = format!("{level} {keys}");
            let run =
                |args: &[&str]| kiln(&dir, &[&["-std=c++20", TARGET, level, keys], args].concat());
            let read = |args: &[&str]| {
                let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
                rows(&run(&[&dump, args].concat()))
            };
            let text = read(&["text.cpp"]);
            // `g`: three names for `D`, `D2` and `E`; `t`: one for `D` and
            // `D2`; the closure: three.
            assert_eq!(text.len(), 14, "{what}: {text:#?}");
            run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
            assert_eq!(read(&["-include-pch", "h.pch", "use.cpp"]), text, "{what} PCH");
            run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
            let replayed = read(&["-fmodule-file=m=m.pcm", "rep.cpp"]);
            assert_eq!(replayed.len(), 14, "{what}: {replayed:#?}");
            run(&["--precompile", "n.cppm", "-o", "n.pcm"]);
            let replayed = read(&["-fmodule-file=n=n.pcm", "imp.cpp"]);
            assert_eq!(replayed.len(), 11, "{what}: {replayed:#?}");
            run(&["-fkiln-bmi-image", "--precompile", "n.cppm", "-o", "n.pcm"]);
            let image = read(&["-fkiln-bmi-image", "-fmodule-file=n=n.pcm", "imp.cpp"]);
            assert_eq!(image, replayed, "{what} image");
        }
    }
}

/// An object of a class that an instantiation can change: the row of the
/// first name is the class's, once and with the class it was looked up in, and
/// the member's found set says that another class can be searched.
#[test]
fn rows_on_an_object_of_an_open_class() {
    let head = "using legacy::In::Base;
struct Plain {}; struct Has : HL, HL::legacy::In::Base {};";
    // The object is `x`, or `x->` for the array; `C` is its class.
    for (what, program) in [
        (
            "local",
            "template <class T> int g() { struct C : T, Base {} x; return x.QQ::m(); } int u = g<CC>();",
        ),
        (
            "array",
            "template <class T> int g() { struct C : T, Base {} x[1]; return x->QQ::m(); } int u = g<CC>();",
        ),
        (
            "member",
            "template <class T> struct A { struct C : T, Base {} x; int g() { return this->x.QQ::m(); } }; int u = A<CC>{}.g();",
        ),
        (
            "friend",
            "template <class T> struct A { struct C : T, Base {}; friend int g(A, C x) { return x.QQ::m(); } }; int u = g(A<CC>{}, A<CC>::C{});",
        ),
    ] {
        // Its base class `Base` by the name in scope and in the class.
        let same = program.replace("QQ", "Base").replace("CC", "Plain");
        // `HL::legacy` hides the namespace.
        let other = program.replace("QQ", "legacy::In::Base").replace("CC", "Has");
        let src = format!("{HEAD}{head}\n/*S*/ {same}\n");
        each_mode(&format!("member_rows_open_{what}_same"), &src, |dump, mode| {
            let line = line_of(&src, "/*S*/");
            let rows = nns(dump, line, true);
            assert_eq!(rows.len(), 1, "{mode}: {rows:?}");
            let naming = rows[0].split_once(" naming=").map(|(_, n)| n);
            let class = |n: &str| n.starts_with("C@") || n.contains("::C@");
            assert!(naming.is_some_and(class), "{mode}: {rows:?}");
            assert!(rows[0].ends_with(" how=member"), "{mode}: {rows:?}");
            assert!(!rows[0].contains("routes="), "{mode}: {rows:?}");
            assert!(open_member_set(dump, line), "{mode}: {dump}");
        });
        let src = format!("{HEAD}{head}\n/*O*/ {other}\n");
        each_mode(&format!("member_rows_open_{what}_other"), &src, |dump, mode| {
            let line = line_of(&src, "/*O*/");
            let rows = nns(dump, line, true);
            assert_eq!(rows.len(), 3, "{mode}: {rows:?}");
            assert!(rows[0].contains("-> HL::legacy@"), "{mode}: {rows:?}");
            assert!(!rows.concat().contains("routes="), "{mode}: {rows:?}");
            let bound =
                |l: &str| l.contains(" -> HL::legacy::In::Base::m@") && l.contains(" spec=");
            assert!(members(dump, line).any(bound), "{mode}: {dump}");
            assert!(open_member_set(dump, line), "{mode}: {dump}");
        });
    }
}

/// The entries and rows of members named on source line `line`.
fn members(dump: &str, line: usize) -> impl Iterator<Item = &str> {
    let at = format!("{line}:");
    dump.lines().filter(move |l| l.starts_with(&at) && l.contains("  member  'm'"))
}

/// Whether the member's entry on `line` says that an instantiation can search
/// another class.
fn open_member_set(dump: &str, line: usize) -> bool {
    members(dump, line).any(|l| l.contains("(dependent)") && l.ends_with("def=1+base"))
}

/// A name of the template itself and a destructor name's qualifier have a row
/// where the object's class has the name, as the definition's entity (one row,
/// with the class) or as another; on `*this` they have none.
#[test]
fn rows_of_the_templates_name() {
    let head = "struct DX : legacy::In::Base { using X = legacy::In::Base; };
struct Q { using Base = legacy::In::Base; }; struct DQ : legacy::In::Base, Q {};";
    for (what, program, row) in [
        (
            "object",
            "template <class T> struct A { using X = legacy::In::Base; int g(T x) { return x.X::m(); } }; int u = A<DX>{}.g(DX{});",
            Some("'X' -> DX::X"),
        ),
        (
            "member_class",
            "template <class T> struct A { using X = legacy::In::Base; struct M : T {} x; int g() { return x.X::m(); } }; int u = A<DX>{}.g();",
            Some("'X' -> DX::X"),
        ),
        (
            "this",
            "template <class T> struct A : T { using X = legacy::In::Base; int g() { return this->X::m(); } }; int u = A<DX>{}.g();",
            None,
        ),
        (
            "destructor",
            "template <class T> void g(T *x) { x->Q::Base::~Base(); } void u(DQ *d) { g(d); }",
            Some("'Q' -> Q@"),
        ),
        (
            "destructor_this",
            "template <class T> struct A : T { void g() { this->Q::Base::~Base(); } }; void u(A<DQ> *d) { d->g(); }",
            None,
        ),
    ] {
        let src = format!("{HEAD}{head}\n/*P*/ {program}\n");
        each_mode(&format!("member_rows_own_{what}"), &src, |dump, mode| {
            let rows = nns(dump, line_of(&src, "/*P*/"), true);
            assert_eq!(rows.len(), usize::from(row.is_some()), "{mode}: {rows:?}");
            if let Some(row) = row {
                assert!(rows[0].starts_with(row), "{mode}: {rows:?}");
                assert!(rows[0].ends_with(" how=member"), "{mode}: {rows:?}");
                // `DX::X` is that class's own, which the row does not repeat.
                assert_eq!(
                    rows[0].contains(" naming=DQ@"),
                    what == "destructor",
                    "{mode}: {rows:?}"
                );
                assert!(!rows[0].contains("routes="), "{mode}: {rows:?}");
            }
        });
    }
}
