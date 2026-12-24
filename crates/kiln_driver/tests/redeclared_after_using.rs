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
use kiln_ast::decl::DeclKind;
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

/// How lookup found `d`: directly, or through a using-shadow, whose target
/// stays the declaration the using-declaration named.
fn describe(fe: &FrontEnd<'_, '_>, d: DeclId) -> &'static str {
    let ast = fe.ast;
    if ast.decls.get(d).kind() != DeclKind::UsingShadow {
        return "direct";
    }
    let target = ast.strip_shadow(d);
    if target == ast.latest(target) { "shadow of the newest" } else { "shadow of an older" }
}

#[test]
fn rows_name_what_lookup_found() {
    let dir = scratch("redeclared-after-using-rows");
    let src = format!("{NAMES}{USES}");
    let path = dir.join("rows.cpp");
    std::fs::write(&path, &src).unwrap();
    for compat in [22, 19] {
        let got = front_end(&path, compat, |fe| {
            let ast = fe.ast;
            let mut out = Vec::new();
            for (phrase, name) in [
                ("q::f(0)", "f"),
                ("r::f(0)", "f"),
                ("q::n(0)", "n"),
                ("g(p::T{}) ==", "g"),
                ("p::f(0)", "f"),
                ("{ static_assert(f(0)", "f"),
                ("static_assert(n(0)", "n"),
                ("sizeof(q::x)", "x"),
            ] {
                let id = row(fe, &src, phrase, name);
                let r = ast.written_refs.get(id);
                let entity = r.entity.unwrap();
                let mut routes: Vec<String> = ast
                    .written_refs
                    .routes(id)
                    .iter()
                    // The set holds the routes to the other overloads too.
                    .filter(|r| ast.first(ast.strip_shadow(r.found)) == ast.first(entity))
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
                out.push(format!(
                    "{phrase} | entity {} | found {} | {}",
                    if entity == ast.first(entity) { "first" } else { "later" },
                    r.found.map_or("-", |d| describe(fe, d)),
                    routes.join(", ")
                ));
            }
            out
        });
        assert_eq!(got, EXPECTED_ROWS, "level {compat}: {got:#?}");
    }
}

/// The entity is the redeclaration the call uses, as in a direct call's row;
/// `found` and the routes stay what lookup found, both routes where both
/// contribute.
const EXPECTED_ROWS: &[&str] = &[
    "q::f(0) | entity later | found shadow of an older | qualified shadow of an older",
    "r::f(0) | entity later | found shadow of an older | qualified shadow of an older",
    "q::n(0) | entity later | found shadow of an older | qualified direct, qualified shadow of an older",
    "g(p::T{}) == | entity later | found shadow of an older | adl direct, ordinary shadow of an older",
    "p::f(0) | entity later | found - | qualified direct",
    "{ static_assert(f(0) | entity later | found shadow of an older | ordinary shadow of an older",
    "static_assert(n(0) | entity later | found shadow of an older | ordinary direct, ordinary shadow of an older",
    "sizeof(q::x) | entity later | found shadow of an older | qualified shadow of an older",
];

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
