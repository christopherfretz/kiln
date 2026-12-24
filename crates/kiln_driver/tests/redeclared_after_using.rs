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

fn kiln(dir: &Path, args: &[&str]) -> (i32, String) {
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
    (o.status.code().unwrap_or(-1), stderr)
}

/// The redeclarations are in the precompiled header, or in the file that
/// uses it: the restored shadows and redeclaration chains answer both.
#[test]
fn a_precompiled_header_answers_as_its_source() {
    let split = NAMES.find("namespace p {\nconstexpr int f(int, int = 5)").unwrap();
    for (case, header, rest) in
        [("in-header", NAMES, ""), ("in-user", &NAMES[..split], &NAMES[split..])]
    {
        let dir = scratch(&format!("redeclared-after-using-pch-{case}"));
        std::fs::write(dir.join("p.h"), header).unwrap();
        std::fs::write(dir.join("m.cpp"), format!("{rest}{USES}")).unwrap();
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
    let unit = format!("export module names;\nexport {{\n{NAMES}}}\n{USES}");
    std::fs::write(dir.join("names.cppm"), unit).unwrap();
    std::fs::write(dir.join("use.cpp"), format!("import names;\n{USES}")).unwrap();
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
