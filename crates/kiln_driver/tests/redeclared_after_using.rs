//! A using-declaration names the entity: what a redeclaration adds after it
//! (a default argument, an array bound) is seen through it
//! ([namespace.udecl]/9 note 4, [over.match.viable]/2.3;
//! spec/sema-overload.md §7, WP-5941). The value of each call is checked by
//! the program's own `static_assert`s; here, that the written-reference
//! rows still name what lookup found, and that a precompiled header and a
//! module image answer as the source does.

#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::DeclId;
use kiln_ast::written_refs::{RefRole, RouteKind, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use scratch::scratch;

/// `n` in namespace `v`, inline in `q`, is found directly and through the
/// using-declaration; `f` through using-declarations only.
const NAMES: &str = "
namespace p {
struct T {};
constexpr int f(int, int b) { return b; }
constexpr int f(long) { return 2; }
constexpr int g(T, int b) { return b; }
template<class... A> constexpr int g(T, A...) { return 2; }
extern const int x[];
}
namespace q {
using p::f;
using p::x;
inline namespace v {
constexpr int n(int, int b) { return b; }
constexpr int n(long) { return 2; }
}
using v::n;
}
namespace r { using q::f; }
using p::g;
namespace p {
constexpr int f(int, int = 5);
constexpr int g(T, int = 5);
extern const int x[3];
}
namespace q { inline namespace v { constexpr int n(int, int = 5); } }
";

const USES: &str = "
static_assert(q::f(0) == 5);
static_assert(r::f(0) == 5);
static_assert(q::n(0) == 5);
static_assert(g(p::T{}) == 5);
static_assert(p::f(0) == 5);
namespace q { static_assert(f(0) == 5); static_assert(n(0) == 5); }
static_assert(sizeof(q::x) == 3 * sizeof(int));
";

/// Member functions found through using-declarations. In a template a member
/// call keeps the declaration the using-declaration named, whether its lookup
/// is made at the definition or again at the instantiation, also where the
/// using-declaration is dependent and its class was instantiated before; in a
/// function that is no template it sees the redeclaration.
const MEMBERS: &str = "
struct B {
constexpr int m(int, int) const;
constexpr int m(long) const;
};
struct D : B { using B::m; };
template <class T> constexpr int object(T) { return D().m(0); }
template <class T> constexpr int argument(T t) { return D().m(t); }
template <class T> struct X : D {
constexpr int self() const { return this->m(0); }
constexpr int bare() const { return m(0); }
constexpr int given(T t) const { return m(t); }
};
template <class T> struct U : T {
using T::m;
constexpr int own() const { return this->m(0); }
};
constexpr U<B> before;
constexpr int B::m(int, int b = 5) const { return b; }
constexpr int B::m(long) const { return 2; }
";

/// `E` names `D`'s using-declaration after the redeclaration, from the file
/// that uses the header or the module.
const MEMBER_USES: &str = "
struct E : D { using D::m; };
template <class T> constexpr int second(T t) { return E().m(0) * 10 + E().m(t); }
static_assert(second(0) == 22);
static_assert(E().m(0) == 5);
static_assert(object(0) == 2);
static_assert(argument(0) == 2);
static_assert(X<int>().self() == 2);
static_assert(X<int>().bare() == 2);
static_assert(X<int>().given(0) == 2);
static_assert(before.own() == 2);
static_assert(before.m(0) == 5);
static_assert(D().m(0) == 5);
";

fn front_end<T: Send>(
    path: &Path,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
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
    report.value.expect("no translation unit")
}

/// The expression row of the first `name` in `phrase`.
fn row(fe: &FrontEnd<'_, '_>, src: &str, phrase: &str, name: &str) -> WrittenRefId {
    let at = src.find(phrase).unwrap() + phrase.find(name).unwrap();
    let want = Some((fe.main_file.unwrap(), u32::try_from(at).unwrap()));
    let mut rows = fe.ast.written_refs.iter().filter(|(_, r)| {
        r.role == RefRole::Expr && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)) == want
    });
    let id = rows.next().unwrap_or_else(|| panic!("no row at {phrase:?}")).0;
    assert!(rows.next().is_none(), "{phrase:?}");
    id
}

/// `d` as `line N`, or `using at line N of line M` for a using-shadow whose
/// target is the declaration at line M.
fn describe(fe: &FrontEnd<'_, '_>, d: DeclId) -> String {
    let line = |d: DeclId| fe.sm.line_col(fe.ast.decls.get(d).loc()).unwrap().line;
    let target = fe.ast.strip_shadow(d);
    if target == d {
        format!("line {}", line(d))
    } else {
        format!("using at line {} of line {}", line(d), line(target))
    }
}

/// What each row must say, read off the program (`NAMES`' first line is
/// empty, so `namespace p` is line 2), not off kiln's output:
/// - the entity is the declaration whose default argument (or bound) the use
///   needs, so the later one: 22 for `f`, 23 for `g`, 24 for `x`, 26 for `n`;
/// - a using-shadow names the declaration there was at its using-declaration:
///   4 for `f`, 6 for `g`, 8 for `x`, 14 for `n`. `using q::f;` in `r` brings
///   in what `q::f` names, also 4 ([namespace.udecl]/1);
/// - `p::f(0)`: `p` declares `f` itself, so one direct route;
/// - `q::f`, `r::f`, `q::x`: the qualifying namespace holds the name only
///   through its using-declaration (11, 19, 12), so one route;
/// - `q::n`: `q` holds the using-declaration (17), and its inline namespace
///   `v` the function ([namespace.qual]/2 searches both), so two routes;
/// - `f(0)`, `n(0)` in `q`: the same scopes by ordinary lookup, and nothing by
///   argument-dependent lookup for an `int`;
/// - `g(p::T{})`: ordinary lookup finds the global using-declaration (20),
///   argument-dependent lookup the function in `p`, `T`'s namespace;
/// - with two routes `found` is one of the two, both true: the using-shadow
///   for `n`, whose entry in `q` is newer than that of `v::n` (a
///   redeclaration keeps its entry's place), and for `g`, whose ordinary
///   lookup comes first. clang names the redeclaration for `n`.
const EXPECTED_ROWS: &[(&str, &str, &str, &str, &[&str])] = &[
    (
        "q::f(0)",
        "f",
        "line 22",
        "using at line 11 of line 4",
        &["qualified using at line 11 of line 4"],
    ),
    (
        "r::f(0)",
        "f",
        "line 22",
        "using at line 19 of line 4",
        &["qualified using at line 19 of line 4"],
    ),
    (
        "q::n(0)",
        "n",
        "line 26",
        "using at line 17 of line 14",
        &["qualified line 26", "qualified using at line 17 of line 14"],
    ),
    (
        "g(p::T{})",
        "g",
        "line 23",
        "using at line 20 of line 6",
        &["adl line 23", "ordinary using at line 20 of line 6"],
    ),
    ("p::f(0)", "f", "line 22", "-", &["qualified line 22"]),
    (
        "{ static_assert(f(0)",
        "f(0)",
        "line 22",
        "using at line 11 of line 4",
        &["ordinary using at line 11 of line 4"],
    ),
    (
        "static_assert(n(0)",
        "n(0)",
        "line 26",
        "using at line 17 of line 14",
        &["ordinary line 26", "ordinary using at line 17 of line 14"],
    ),
    (
        "sizeof(q::x)",
        "x",
        "line 24",
        "using at line 12 of line 8",
        &["qualified using at line 12 of line 8"],
    ),
];

#[test]
fn rows_name_what_lookup_found() {
    let dir = scratch("redeclared-after-using-rows");
    let src = format!("{NAMES}{USES}");
    let path = dir.join("rows.cpp");
    std::fs::write(&path, &src).unwrap();
    for compat in [22, 19] {
        front_end(&path, compat, |fe| {
            let ast = fe.ast;
            for &(phrase, name, entity, found, want) in EXPECTED_ROWS {
                let id = row(fe, &src, phrase, name);
                let r = ast.written_refs.get(id);
                let e = r.entity.unwrap();
                let got_found = r.found.map_or_else(|| "-".to_owned(), |d| describe(fe, d));
                let mut routes: Vec<String> = ast
                    .written_refs
                    .routes(id)
                    .iter()
                    // The set holds the routes to the other overloads too.
                    .filter(|r| ast.first(ast.strip_shadow(r.found)) == ast.first(e))
                    .map(|route| {
                        let by = match route.kind {
                            RouteKind::Ordinary { .. } => "ordinary",
                            RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. } => "adl",
                            _ => "qualified",
                        };
                        format!("{by} {}", describe(fe, route.found))
                    })
                    .collect();
                routes.sort();
                assert_eq!(
                    (describe(fe, e).as_str(), got_found.as_str(), routes),
                    (entity, found, want.iter().map(|&s| s.to_owned()).collect()),
                    "{phrase} at level {compat}"
                );
            }
        });
    }
}

/// The lines of a written-reference dump for the name `name` in a
/// specialization `spec`: the entity each names.
fn dumped_entities(dump: &str, name: &str, spec: &str) -> Vec<String> {
    dump.lines()
        .filter(|l| l.contains(&format!("'{name}' -> ")) && l.contains(&format!(" spec={spec}@")))
        .map(|l| l.split(" -> ").nth(1).unwrap().split(' ').next().unwrap().to_owned())
        .collect()
}

/// The row a specialization adds names what its call selects: the
/// declaration in the class (line 4), of `m(long)`. Checked against the
/// program, `MEMBERS`' first line being empty.
#[test]
fn a_template_s_call_names_the_declaration_it_saw() {
    let dir = scratch("redeclared-after-using-members");
    std::fs::write(dir.join("m.cpp"), format!("{MEMBERS}{MEMBER_USES}")).unwrap();
    std::fs::write(dir.join("m.h"), MEMBERS).unwrap();
    std::fs::write(dir.join("u.cpp"), MEMBER_USES).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let common = ["-std=c++20", compat, "-fkiln-written-ref-keys"];
        let pch = [&common[..], &["-x", "c++-header", "m.h", "-o", "m.pch"]].concat();
        let (code, err) = kiln(&dir, &pch);
        assert_eq!(code, 0, "{err}");
        for input in [&["m.cpp"][..], &["-include-pch", "m.pch", "u.cpp"]] {
            let args = [&common[..], &["-fsyntax-only", "-fkiln-dump-written-refs"], input];
            let (code, dump, err) = kiln_out(&dir, &args.concat());
            assert_eq!(code, 0, "{err}");
            for (spec, line) in [
                ("object<int>", None),
                ("argument<int>", Some("4:15")),
                ("X<int>::self", Some("4:15")),
                ("X<int>::bare", Some("4:15")),
                ("X<int>::given", Some("4:15")),
                ("U<B>::own", Some("4:15")),
            ] {
                let got = dumped_entities(&dump, "m", spec);
                let ok = match line {
                    // The definition's own row says it.
                    None => got.is_empty(),
                    Some(at) => got.len() == 1 && got[0].ends_with(at),
                };
                assert!(ok, "{spec} at {compat}, {input:?}: {got:?}\n{dump}");
            }
            let own =
                dump.lines().find(|l| l.contains(" 'm' -> ") && l.contains(" in=object@")).unwrap();
            assert!(own.contains("4:15 "), "{own}");
        }
    }
}

/// `target` of a using-shadow gives way to no friend declaration (which can
/// add no default argument), and a static data member's explicit
/// specialization, unlike a member function's, is a declaration to read.
#[test]
fn a_row_names_the_declaration_a_use_needs() {
    let src = "
namespace p { constexpr int h(int, int b) { return b; } constexpr int h(long) { return 2; } }
namespace q { using p::h; }
namespace p { constexpr int h(int, int = 5);
class C { friend constexpr int h(int, int); }; }
static_assert(q::h(0) == 5);
template <class T> struct G { static int a[]; };
struct D : G<int> { using G<int>::a; };
template <>
int G<int>::a[3];
static_assert(sizeof(D::a) == 3 * sizeof(int));
";
    let dir = scratch("redeclared-after-using-friend");
    let path = dir.join("friend.cpp");
    std::fs::write(&path, src).unwrap();
    for compat in [22, 19] {
        front_end(&path, compat, |fe| {
            for (phrase, name, entity, found) in [
                ("q::h(0)", "h", "line 4", "using at line 3 of line 2"),
                ("D::a)", "a", "line 10", "using at line 8 of line 7"),
            ] {
                let r = fe.ast.written_refs.get(row(fe, src, phrase, name));
                let got = [r.entity.unwrap(), r.found.unwrap()].map(|d| describe(fe, d));
                assert_eq!(got, [entity, found], "{phrase} at level {compat}");
            }
        });
    }
}

fn kiln(dir: &Path, args: &[&str]) -> (i32, String) {
    let (code, _, stderr) = kiln_out(dir, args);
    (code, stderr)
}

/// Exit code, standard output, standard error.
fn kiln_out(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let exe: PathBuf = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(exe)
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
}

/// The redeclarations are in the precompiled header, or in the file that
/// uses it: the restored shadows and redeclaration chains answer both.
#[test]
fn a_precompiled_header_answers_as_its_source() {
    let split = NAMES.find("namespace p {\nconstexpr int f(int, int = 5)").unwrap();
    let defs = MEMBERS.find("constexpr int B::m(").unwrap();
    for (case, header, rest, uses) in [
        ("in-header", NAMES, "", USES),
        ("in-user", &NAMES[..split], &NAMES[split..], USES),
        ("members-in-header", MEMBERS, "", MEMBER_USES),
        ("members-in-user", &MEMBERS[..defs], &MEMBERS[defs..], MEMBER_USES),
    ] {
        let dir = scratch(&format!("redeclared-after-using-pch-{case}"));
        std::fs::write(dir.join("p.h"), header).unwrap();
        std::fs::write(dir.join("m.cpp"), format!("{rest}{uses}")).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let common = ["-std=c++20", compat];
            let build = [&common[..], &["-x", "c++-header", "p.h", "-o", "p.pch"]].concat();
            let (code, err) = kiln(&dir, &build);
            assert_eq!(code, 0, "{case}: {err}");
            let with = ["-fsyntax-only", "-fkiln-pch-snapshot=check", "-include-pch", "p.pch"];
            let (code, err) = kiln(&dir, &[&common[..], &with, &["m.cpp"]].concat());
            assert_eq!(code, 0, "{case}: {err}");
            assert!(err.contains("snapshot-timing: restore"), "{case}: not restored:\n{err}");
        }
    }
}

/// An importer sees what an exported redeclaration in the interface adds,
/// from the declaration image and from the replayed source.
#[test]
fn an_importer_answers_as_the_interface() {
    let dir = scratch("redeclared-after-using-module");
    // The members' definitions are exported with their class, not written so.
    let (classes, defs) = MEMBERS.split_at(MEMBERS.find("constexpr int B::m(").unwrap());
    let unit =
        format!("export module names;\nexport {{\n{NAMES}{classes}}}\n{defs}{USES}{MEMBER_USES}");
    std::fs::write(dir.join("names.cppm"), unit).unwrap();
    std::fs::write(dir.join("use.cpp"), format!("import names;\n{USES}{MEMBER_USES}")).unwrap();
    for (image, pcm) in [(true, "image.pcm"), (false, "replay.pcm")] {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let mut common = vec!["-v", "-std=c++20", compat];
            if image {
                common.push("-fkiln-bmi-image");
            }
            let build = ["--precompile", "-x", "c++-module", "names.cppm", "-o", pcm];
            let (code, err) = kiln(&dir, &[&common[..], &build].concat());
            assert_eq!(code, 0, "{err}");
            assert_eq!(err.contains("with a declaration image of "), image, "{err}");
            let file = format!("-fmodule-file=names={pcm}");
            let (code, err) =
                kiln(&dir, &[&common[..], &["-fsyntax-only", &file, "use.cpp"]].concat());
            assert_eq!(code, 0, "{err}");
            assert_eq!(err.contains("imported 'names' from its declaration image"), image, "{err}");
        }
    }
}

/// Functions of a module interface over a header's classes, whose members an
/// importer redeclares before it imports the module: the definition saw no
/// default argument, although the importer reads the redeclaration first.
#[test]
fn an_importer_s_redeclaration_is_not_the_definition_s() {
    let dir = scratch("redeclared-after-using-importer");
    let templates = MEMBERS.find("template <class T> constexpr int object").unwrap();
    let plain = "constexpr int plain() { return D().m(0); }\n";
    let defs = MEMBERS.find("template <class T> struct U").unwrap();
    let redecls = MEMBERS.find("constexpr int B::m(").unwrap();
    std::fs::write(dir.join("b.h"), &MEMBERS[..templates]).unwrap();
    let unit = format!(
        "module;\n#include \"b.h\"\nexport module late;\nexport extern \"C++\" {{\n{plain}{}}}\n",
        &MEMBERS[templates..defs]
    );
    std::fs::write(dir.join("late.cppm"), unit).unwrap();
    let user = format!(
        "#include \"b.h\"\n{}import late;\n
static_assert(plain() == 2);
static_assert(object(0) == 2);
static_assert(X<int>().self() == 2);
static_assert(X<int>().bare() == 2);
static_assert(D().m(0) == 5);\n",
        &MEMBERS[redecls..]
    );
    std::fs::write(dir.join("use.cpp"), user).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let common = ["-std=c++20", compat];
        let build = ["--precompile", "-x", "c++-module", "late.cppm", "-o", "late.pcm"];
        let (code, err) = kiln(&dir, &[&common[..], &build].concat());
        assert_eq!(code, 0, "{err}");
        let import = ["-fsyntax-only", "-fmodule-file=late=late.pcm", "use.cpp"];
        let (code, err) = kiln(&dir, &[&common[..], &import].concat());
        assert_eq!(code, 0, "{err}");
    }
}

/// What a module adds in its private module fragment stays unseen when a
/// precompiled header imports the module ([module.reach]/3). Importing a
/// module prevents a header snapshot, so the consumer replays the header.
#[test]
fn a_header_s_import_does_not_see_the_private_fragment() {
    let dir = scratch("redeclared-after-using-private-pch");
    let unit = "export module fragment;
export {
namespace n { char f(int, int); int f(long); }
namespace q { using n::f; }
struct B { char m(int, int); int m(long); };
struct D : B { using B::m; };
}
module :private;
namespace n { char f(int, int = 5); }
char B::m(int, int b = 5) { return char(b); }
static_assert(sizeof(q::f(0)) == 1 && sizeof(D().m(0)) == 1);
";
    std::fs::write(dir.join("fragment.cppm"), unit).unwrap();
    std::fs::write(dir.join("p.h"), "import fragment;\n").unwrap();
    let uses = "static_assert(sizeof(n::f(0)) == sizeof(int));
static_assert(sizeof(q::f(0)) == sizeof(int));
static_assert(sizeof(D().m(0)) == sizeof(int));
";
    std::fs::write(dir.join("m.cpp"), uses).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let common = ["-std=c++20", compat];
        let build = ["--precompile", "-x", "c++-module", "fragment.cppm", "-o", "f.pcm"];
        let (code, err) = kiln(&dir, &[&common[..], &build].concat());
        assert_eq!(code, 0, "{err}");
        let file = "-fmodule-file=fragment=f.pcm";
        let build = [file, "-x", "c++-header", "p.h", "-o", "p.pch"];
        let (code, err) = kiln(&dir, &[&common[..], &build].concat());
        assert_eq!(code, 0, "{err}");
        let with = [file, "-fsyntax-only", "-include-pch", "p.pch", "m.cpp"];
        let (code, err) = kiln(&dir, &[&common[..], &with].concat());
        assert_eq!(code, 0, "{err}");
    }
}

/// [basic.lookup.argdep]/4, [module.reach]/3. The namespace route must
/// name the exported declaration, even when the namespace table now
/// holds the definition in the private fragment.
#[test]
fn adl_route_names_the_exported_redeclaration() {
    let dir = scratch("private-fragment-adl-route");
    std::fs::write(dir.join("s.h"), "#pragma once\nnamespace n { struct S {}; }\n").unwrap();
    std::fs::write(
        dir.join("x.cppm"),
        "module;\n#include \"s.h\"\nexport module x;\nexport namespace n { int f(S); }\nmodule :private;\nnamespace n { int f(S) { return 7; } }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "#include \"s.h\"\nimport x;\nint use(n::S s) { return f(s); }\n",
    )
    .unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let (code, out, err) = kiln_out(
            &dir,
            &[
                "-std=c++20",
                compat,
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-fmodule-file=x=x.cppm",
                "use.cpp",
            ],
        );
        assert_eq!(code, 0, "{err}");
        let row = out.lines().find(|line| line.contains("expr  'f' ->")).unwrap();
        assert!(row.contains("routes=adl-ns(") && row.contains("->n::f@x.cppm:4:"), "{row}");
    }
}
