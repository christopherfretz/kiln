//! WP-1934: the written-reference table (spec/ast.md §18) carried in PCH
//! snapshots and module images (stage 5, §18.10), end to end through
//! `kiln++`. No C++ standard section applies beyond [cpp.include] and
//! [module.import]: the table reports what the source names, and a
//! precompiled prefix or an imported unit must not change that report.
//!
//! - Every file of `tests/conformance/written_refs/` that compiles is
//!   split at a top-level boundary near its middle; the first part is
//!   precompiled with the table on and the rest compiled with
//!   `-include-pch`. Its dump must equal the dump of the same rest
//!   compiled with the first part as an `-include` (§18.10.1: the
//!   restored table continues the prefix's, with the same entries), and
//!   the snapshot must have been restored, not the header replayed.
//! - A precompiled header made with the table on, used by a compile that
//!   does not record, compiles as without it (§18.10.4).
//! - A module unit compiled without the table, imported from its image
//!   by a compile that records, is listed as unrecorded (§18.10.3).
#![forbid(unsafe_code)]

mod scratch;
mod toolchain;

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::written_refs::{QualLink, QualStep, RefRole, RefUdirPath, RouteKind, RouteState};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance/written_refs")
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn kiln(dir: &Path, args: &[&str]) -> Out {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
        stderr,
    }
}

/// A dump without its discarded-only marks and their census counts
/// (spec/ast.md §18.14.14). A PCH or module image does not carry the use
/// graph yet, so keys imported from one stay unmarked (fail closed) while
/// a textual include marks them; every other line must still match, and
/// the conformance goldens pin the marks.
fn without_discard_marks(dump: &str) -> String {
    let mut out = String::with_capacity(dump.len());
    for l in dump.lines() {
        if !l.contains(" discarded-only=") && !l.starts_with("census-discarded-only-") {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

const WP5084_HEADER: &str = r"
template<bool V> struct Bit { static constexpr bool value = V; };
template<class T> struct Test { Test() noexcept(sizeof(T) == sizeof(VT)); };
template<bool> struct Choice;
template<> struct Choice<true> { using type = int; };
template<> struct Choice<false> { using type = long; };
template<class T> struct Reads { using type = typename Choice<noexcept(Test<T>())>::type; };
inline auto lam = []() -> bool { using A = Reads<long>::type; return __is_same(A, int); };
constexpr bool dirtyfn() { using A = Reads<long>::type; return __is_same(A, int); }
constexpr bool clean() { return true; }
template<class U> requires (EXPR) constexpr bool h() { return true; }
template<class U> constexpr bool h() { return false; }
struct M {
    template<class U> static constexpr bool h() requires (EXPR) { return true; }
    template<class U> static constexpr bool h() { return false; }
};
template<class U> concept C = EXPR;
template<class U> concept D = EXPR;
PRECHECK
constexpr bool f() { return h<int>(); }
constexpr bool m() { return M::h<int>(); }
constexpr bool g() { return C<int>; }
constexpr bool i() { if constexpr (D<int>) return true; else return false; }
template<class U> constexpr bool a() { static_assert(EXPR); return true; }
WARM
";

const WP5084_CONSUMER: &str = r"
template<class T> using KF = Bit<f() && sizeof(T)>;
template<class T> using KM = Bit<m() && sizeof(T)>;
template<class T> using KG = Bit<g() && sizeof(T)>;
template<class T> using KI = Bit<i() && sizeof(T)>;
template<class T> using KA = Bit<a<T>() && sizeof(T)>;
static_assert(KF<int>::value == EXPECTED);
static_assert(KM<int>::value == EXPECTED);
static_assert(KG<int>::value == EXPECTED);
static_assert(KI<int>::value == EXPECTED);
ASSERT
";

/// WP-5084 (§18.14.11, [temp.constr.atomic]/3 and [dcl.pre]): an evaluated
/// caller must account for the criteria that chose its callee or made its
/// body well-formed, even after substitution erased those expressions.
#[test]
fn wp5084_required_body_checks_carry_through_pch() {
    let dir = scratch("wp5084-required-body");
    for expr in ["decltype(lam){}()", "(+decltype(lam){})()", "dirtyfn()", "clean()"] {
        for ty in ["int", "long"] {
            let expected = ty == "long" || expr == "clean()";
            let verdict =
                if expr == "clean()" { "unaccounted=0 cert=1" } else { "unaccounted=1 cert=0" };
            let uses = WP5084_CONSUMER
                .replace("EXPECTED", &expected.to_string())
                .replace("ASSERT", if expected { "static_assert(KA<int>::value);" } else { "" });
            std::fs::write(dir.join("use.cpp"), uses).unwrap();
            for warm in [false, true] {
                let pre = "constexpr bool pre[] = {h<int>(), M::h<int>(), C<int>, D<int>};";
                let init = "constexpr bool warm[] = {f(), m(), g(), i()};";
                let mut h = WP5084_HEADER
                    .replace("VT", ty)
                    .replace("EXPR", expr)
                    .replace("PRECHECK", if warm { pre } else { "" })
                    .replace("WARM", if warm { init } else { "" });
                if warm && expected {
                    h.push_str("constexpr bool warmed = a<int>();\n");
                }
                std::fs::write(dir.join("h.h"), h).unwrap();
                for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                    let flags = ["-std=c++20", compat, "-fkiln-written-ref-keys"];
                    let run = |args: &[&str]| kiln(&dir, &[&flags[..], args].concat());
                    let build = run(&[
                        "-fkiln-pch-snapshot=write",
                        "-x",
                        "c++-header",
                        "h.h",
                        "-o",
                        "h.pch",
                    ]);
                    assert_eq!(build.code, 0, "{}", build.stderr);
                    for pch in [false, true] {
                        let prefix = if pch {
                            &["-fkiln-pch-snapshot=load", "-include-pch", "h.pch"][..]
                        } else {
                            &["-include", "h.h"][..]
                        };
                        let res = run(&[
                            prefix,
                            &["-fsyntax-only", "-fkiln-dump-written-refs", "use.cpp"],
                        ]
                        .concat());
                        assert_eq!(res.code, 0, "{}", res.stderr);
                        assert!(
                            !pch || res.stderr.contains("snapshot-timing: restore"),
                            "{}",
                            res.stderr
                        );
                        for key in ["KF", "KM", "KG", "KI", "KA"] {
                            if !expected && key == "KA" {
                                continue;
                            }
                            let start = format!("keys  key=alias:{key}@");
                            assert!(
                                res.stdout
                                    .lines()
                                    .any(|l| l.starts_with(&start) && l.ends_with(verdict)),
                                "{expr} {ty} {compat} warm={warm} pch={pch} {key} {verdict}\n{}",
                                res.stdout
                            );
                        }
                    }
                }
            }
        }
    }
}

/// WP-5084 (spec/ast.md §18.14.11, spec/modules.md §11, Part 2a): an older image
/// can lack a constexpr body's miss after a local evaluation is folded.
/// Its capsule must replay the body and charge the consumer's key.
#[test]
fn wp5084_older_body_evidence_replays_the_capsule() {
    use kiln_pp::bmi;

    let d = scratch("wp5084-older-body-evidence");
    let module = "
export module m;
export template <class T> struct W { W() noexcept(sizeof(T) == sizeof(VALUE_TYPE)); };
export template <bool V> struct Bit { static constexpr bool value = V; };
export inline auto lam = []() -> bool { return noexcept(W<long>()); };
export constexpr bool nested_arg() { return Bit<decltype(lam){}()>::value; }
export constexpr bool nested_if() {
    if constexpr ((+decltype(lam){})()) return true;
    else return false;
}
export constexpr bool clean() { return true; }
";
    let consumer = "
import m;
template <class T> using Arg = Bit<nested_arg() && sizeof(T)>;
template <class T> using Cond = Bit<nested_if() && sizeof(T)>;
template <class T> using Clean = Bit<clean() && sizeof(T)>;
static_assert(Arg<int>::value == __is_same(VALUE_TYPE, long));
static_assert(Cond<int>::value == Arg<int>::value && Clean<int>::value);
";
    std::fs::write(d.join("m.cppm"), module).unwrap();
    std::fs::write(d.join("use.cpp"), consumer).unwrap();
    let version = kiln_sema::MODULE_IMAGE_VERSION;
    let old_version = version - 1;
    let replay =
        format!("replayed 'm': its declaration image version is {old_version}, expected {version}");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for world in ["-DVALUE_TYPE=int", "-DVALUE_TYPE=long"] {
            let flags =
                ["-std=c++20", compat, world, "-fkiln-written-ref-keys", "-fkiln-bmi-image", "-v"];
            let built =
                kiln(&d, &[flags.as_slice(), &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
            assert_eq!(built.code, 0, "{}", built.stderr);
            let mut capsule = bmi::read_file(&d.join("m.pcm")).unwrap();
            let image = capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
            image.bytes[..4].copy_from_slice(&old_version.to_le_bytes());
            std::fs::write(d.join("older.pcm"), bmi::write(&capsule)).unwrap();

            for (image_arg, note) in [
                ("-fmodule-file=m=m.pcm", "imported 'm' from its declaration image"),
                ("-fmodule-file=m=older.pcm", replay.as_str()),
            ] {
                let used = kiln(
                    &d,
                    &[
                        flags.as_slice(),
                        &["-fsyntax-only", "-fkiln-dump-written-refs", image_arg, "use.cpp"],
                    ]
                    .concat(),
                );
                assert_eq!(used.code, 0, "{}", used.stderr);
                assert!(used.stderr.contains(note), "{}", used.stderr);
                for (name, verdict) in [
                    ("Arg", "unaccounted=1 cert=0"),
                    ("Cond", "unaccounted=1 cert=0"),
                    ("Clean", "unaccounted=0 cert=1"),
                ] {
                    let prefix = format!("keys  key=alias:{name}@");
                    assert!(
                        used.stdout.lines().any(|l| l.starts_with(&prefix) && l.ends_with(verdict)),
                        "{compat} {world} {image_arg}: expected {name} {verdict}\n{}",
                        used.stdout
                    );
                }
            }
        }
    }
}

#[test]
fn substitution_keys_use_the_same_header_identity_across_working_directories() {
    let d = scratch("written-ref-key-header-path");
    let include = d.join("inc");
    let other = d.join("other");
    std::fs::create_dir(&include).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::fs::copy(corpus().join("Inputs/subst-key-r6/inc/key-r6.h"), include.join("key-r6.h"))
        .unwrap();
    let source = "#include <key-r6.h>\n";
    std::fs::write(d.join("first.cpp"), source).unwrap();
    std::fs::write(other.join("second.cpp"), source).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let headers = |cwd: &Path, search_dir: &str, input: &str| {
            let out = kiln(
                cwd,
                &[
                    "-std=c++20",
                    compat,
                    "-fsyntax-only",
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-written-refs",
                    "-I",
                    search_dir,
                    input,
                ],
            );
            assert_eq!(out.code, 0, "{}", out.stderr);
            let headers: Vec<_> = out
                .stdout
                .lines()
                .filter(|line| {
                    line.starts_with("keys  key=default:")
                        && no_cert(line).ends_with("rows=1 unaccounted=0")
                })
                .map(str::to_owned)
                .collect();
            assert_eq!(headers.len(), 2, "{}", out.stdout);
            assert!(
                headers.iter().any(|line| line.contains("enumerator") || line.contains("object"))
            );
            assert!(headers.iter().any(|line| line.contains("lambda_owner")));
            headers
        };
        let relative = headers(&d, "./inc", "first.cpp");
        let absolute = headers(&other, include.to_str().unwrap(), "second.cpp");
        assert_eq!(relative, absolute);
    }
}

#[test]
fn libcxx_enum_fact_keys_distinguish_representation_from_convertibility() {
    let d = scratch("libcxx-enum-fact-keys");
    let src = include_str!("fixtures/wp5111-enum-facts-libcxx.cpp");
    std::fs::write(d.join("t.cpp"), src).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for size in ["int", "long"] {
            let out = kiln(
                &d,
                &[
                    "-std=c++20",
                    "-stdlib=libc++",
                    &format!("-DSZ={size}"),
                    compat,
                    "-fsyntax-only",
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-written-refs",
                    "t.cpp",
                ],
            );
            if out.stderr.contains("'type_traits' file not found") {
                let test = "libcxx_enum_fact_keys_distinguish_representation_from_convertibility";
                toolchain::missing(toolchain::REQUIRE_LLVM, test, "no libc++ headers on this host");
                continue;
            }
            assert_eq!(out.code, 0, "{compat} {size}: {}", out.stderr);
            for (alias, args, own, cert) in [
                ("std::make_unsigned_t", "E9", 1, 0),
                ("std::make_unsigned_t", "CE9", 0, 1),
                ("StdUnsigned", "E9", 0, 0),
                ("StdUnsigned", "CE9", 0, 1),
                ("Q1", "E9", 0, 1),
                // A constraint about an enumeration whose underlying type
                // comes from a template counts (WP-5645).
                ("Q2", "E9", 0, 0),
                ("Q3", "E9", 0, 1),
                ("R5s", "E9", 1, 0),
                ("R5s", "CE9", 0, 1),
            ] {
                let prefix = format!("keys  key=alias:{alias}@");
                let argument = format!("<{args}> rows=");
                let verdict = format!(" unaccounted={own} cert={cert}");
                assert!(
                    out.stdout.lines().any(|l| {
                        l.starts_with(&prefix) && l.contains(&argument) && l.ends_with(&verdict)
                    }),
                    "{compat} {size}: {prefix} {verdict}\n{}",
                    out.stdout
                );
            }
        }
    }
}

fn assert_enum_fact_keys(out: &Out, cases: &[(&str, &str, &str)], compat: u8, size: &str) {
    assert_eq!(out.code, 0, "{compat} {size}: {}", out.stderr);
    for (key, args, evidence) in cases {
        let prefix = format!("keys  key={key}@");
        let args = format!("<{args}> rows=");
        assert!(
            out.stdout.lines().any(|line| {
                line.starts_with(&prefix) && line.contains(&args) && line.ends_with(evidence)
            }),
            "{compat} {size}: {key}{args} {evidence}\n{}",
            out.stdout
        );
    }
}

#[test]
fn enum_completeness_and_comparison_keys_distinguish_validity_and_value() {
    const COMPLETE: &str = " unaccounted=0 cert=1";
    const CHARGED: &str = " unaccounted=1 cert=0";
    let d = scratch("wp5292-enum-fact-keys");
    std::fs::write(d.join("t.cpp"), include_str!("fixtures/wp5292-enum-facts.cpp")).unwrap();
    for compat in [19, 22] {
        for size in ["int", "long"] {
            let args = [
                "-std=c++20",
                &format!("-fclang-compat={compat}"),
                &format!("-DSZ={size}"),
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "t.cpp",
            ];
            let out = kiln(&d, &args);
            let bit_cast = if size == "long" { " unaccounted=2 failed cert=0" } else { CHARGED };
            assert_enum_fact_keys(
                &out,
                &[
                    ("alias:K4", "E9", COMPLETE),
                    ("alias:AX", "E9", COMPLETE),
                    ("partial:HasSz", "E9, void", COMPLETE),
                    ("partial:HasAlign", "E9, void", COMPLETE),
                    ("alias:EQd", "E9", COMPLETE),
                    ("alias:LTd", "E9", COMPLETE),
                    ("alias:Size", "E9", CHARGED),
                    ("alias:Alignment", "E9", CHARGED),
                    ("alias:Add", "EP", CHARGED),
                    ("alias:BC", "E9", CHARGED),
                    ("partial:BitCastable", "E9, void", bit_cast),
                    ("alias:ValueCmp", "EP", CHARGED),
                    ("alias:NestedCmp", "EP", CHARGED),
                    ("alias:NamedCmp", "EP", CHARGED),
                    ("sat:NestedReq", "EP", CHARGED),
                    ("alias:ReqCmp", "EP", " unaccounted=0 cert=0"),
                    ("alias:K4", "CE9", COMPLETE),
                    ("alias:AX", "CE9", COMPLETE),
                    ("alias:EQd", "CE9", COMPLETE),
                    ("alias:LTd", "CE9", COMPLETE),
                    ("alias:Size", "CE9", COMPLETE),
                    ("alias:Alignment", "CE9", COMPLETE),
                    ("alias:Add", "CEP", COMPLETE),
                    ("alias:BC", "CE9", COMPLETE),
                    ("alias:ValueCmp", "CEP", COMPLETE),
                    ("alias:NestedCmp", "CEP", CHARGED),
                    ("alias:NamedCmp", "CEP", COMPLETE),
                    ("alias:ReqCmp", "CEP", COMPLETE),
                ],
                compat,
                size,
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn libstdcxx_enum_completeness_and_comparison_keys_stay_certified() {
    let d = scratch("wp5292-libstdcxx-enum-fact-keys");
    std::fs::write(d.join("t.cpp"), include_str!("fixtures/wp5292-enum-facts.cpp")).unwrap();
    for compat in [19, 22] {
        for size in ["int", "long"] {
            let out = kiln(
                &d,
                &[
                    "-std=c++20",
                    "-stdlib=libstdc++",
                    "-DWP5292_LIBSTDCXX",
                    &format!("-fclang-compat={compat}"),
                    &format!("-DSZ={size}"),
                    "-fsyntax-only",
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-written-refs",
                    "t.cpp",
                ],
            );
            if out.stderr.contains("'concepts' file not found")
                && !toolchain::required(toolchain::REQUIRE_GCC)
            {
                let test = "libstdcxx_enum_completeness_and_comparison_keys_stay_certified";
                toolchain::skipped(test, "no libstdc++ headers on this host");
                continue;
            }
            let mut cases = Vec::new();
            for which in ["E9", "CE9"] {
                for key in [
                    "alias:S9",
                    "alias:S4",
                    "alias:L8",
                    "alias:L9",
                    "alias:Hash",
                    "base-clause:std::optional",
                ] {
                    // A constraint about `E9` counts: a template gives its
                    // underlying type (WP-5645). So does a trait that `S4`
                    // or the base clause of `optional` asks, although no
                    // answer about copying depends on that type (WP-6366).
                    let cert = match (key, which) {
                        ("alias:L8" | "alias:L9", "E9") => " unaccounted=0 cert=0",
                        ("alias:S4" | "base-clause:std::optional", "E9") => " unaccounted=1 cert=0",
                        _ => " unaccounted=0 cert=1",
                    };
                    cases.push((key, which, cert));
                }
            }
            cases.extend([
                ("sat:std::__detail::__weakly_eq_cmp_with", "CE9, CE9", " unaccounted=0 cert=1"),
                (
                    "sat:std::__detail::__partially_ordered_with",
                    "CE9, CE9",
                    " unaccounted=0 cert=1",
                ),
                ("sat:std::__detail::__weakly_eq_cmp_with", "E9, E9", " unaccounted=1 cert=0"),
                ("sat:std::__detail::__partially_ordered_with", "E9, E9", " unaccounted=1 cert=0"),
            ]);
            assert_enum_fact_keys(&out, &cases, compat, size);
        }
    }
}

/// The public key spellings stay distinct across libstdc++'s written
/// forward declaration and definition of `basic_string` ([temp.param]/12).
#[cfg(target_os = "linux")]
#[test]
fn libstdcxx_basic_string_has_unique_substitution_keys() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::SpecUnkeyedKind;

    let d = scratch("basic-string-default-keys");
    std::fs::write(
        d.join("t.cpp"),
        "#include <bits/stringfwd.h>\n\
         using Before = std::basic_string<char>;\n\
         #include <string>\n\
         using After = std::basic_string<char>;\n\
         static_assert(__is_same(Before, After));\n",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let o = kiln(
            &d,
            &[
                "-std=c++17",
                "-stdlib=libstdc++",
                compat,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "t.cpp",
            ],
        );
        assert_eq!(o.code, 0, "{}", o.stderr);
        let mut keys = HashSet::new();
        for (key, _) in o
            .stdout
            .lines()
            .filter_map(|line| line.strip_prefix("keys  key=")?.split_once(" rows="))
        {
            assert!(keys.insert(key), "duplicate substitution key {key}");
        }
        assert!(keys.iter().any(|key| key.starts_with("default:std::basic_string@")));

        let mut args = ["-std=c++17", "-stdlib=libstdc++", compat, "-fsyntax-only"]
            .map(str::to_owned)
            .to_vec();
        args.push(d.join("t.cpp").to_string_lossy().into_owned());
        let mut options = FrontEndOptions::default();
        options.written_refs = true;
        options.written_ref_keys = true;
        let report = run_front_end("kiln++", &args, options, |fe| {
            for (_, row) in fe.ast.written_refs.specs() {
                if !row.was_unkeyed(SpecUnkeyedKind::DefaultArg) {
                    continue;
                }
                let owner = fe.ast.decls.get(row.spec);
                let name = owner.name().as_ident().map(|n| n.as_str(fe.ast.symbols()));
                assert!(
                    !matches!(
                        owner.kind(),
                        DeclKind::ClassTemplate
                            | DeclKind::VarTemplate
                            | DeclKind::TypeAliasTemplate
                    ),
                    "unexpected unkeyed default for {name:?}"
                );
            }
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }
}

/// The `-std=` and `args:` flags of a corpus file's directives. A `-I`
/// directory is relative to the repository root, as for the harness.
fn flags(src: &str) -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut std = "c++26".to_owned();
    let mut out = Vec::new();
    for l in src.lines() {
        if let Some(s) = l.strip_prefix("//@ std:") {
            s.trim().clone_into(&mut std);
        } else if let Some(a) = l.strip_prefix("//@ args:") {
            // `%{test_dir}` is the test's directory, as the harness
            // substitutes it (spec/harness.md).
            let test_dir = corpus().display().to_string();
            let mut include = false;
            for w in a.split_whitespace() {
                let w = w.replace("%{test_dir}", &test_dir);
                let dir = if include { Some(w.as_str()) } else { w.strip_prefix("-I") };
                include = w == "-I";
                out.push(match dir {
                    Some(d) if !d.is_empty() && Path::new(d).is_relative() => {
                        let abs = root.join(d).to_string_lossy().into_owned();
                        if w == d { abs } else { format!("-I{abs}") }
                    }
                    _ => w.clone(),
                });
            }
        }
    }
    out.insert(0, format!("-std={std}"));
    out
}

/// A line's code: without a `//` comment and with string and character
/// literals blanked (enough for the corpus's braces).
fn code(line: &str) -> String {
    let mut out = String::new();
    let mut quote = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == '\\' => {
                let _ = (q, chars.next());
            }
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '/' && chars.peek() == Some(&'/') => break,
            None => out.push(c),
        }
    }
    out
}

/// The line index nearest the middle at which a top-level declaration
/// starts: brace and parenthesis depth 0, the code before ending in `;`
/// or `}`, the line itself starting a declaration. `None` for a file
/// with no such line after its first declaration.
fn split_point(src: &str) -> Option<usize> {
    let mid = src.lines().count() / 2;
    split_points(src).into_iter().min_by_key(|&i| i.abs_diff(mid))
}

/// Every line index at which a top-level declaration starts, as
/// [`split_point`] chooses among them.
fn split_points(src: &str) -> Vec<usize> {
    let lines: Vec<&str> = src.lines().collect();
    let mut depth = 0i32;
    let mut last_code = String::new();
    let mut in_block = false;
    let mut cands = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let starts_decl = !l.starts_with([' ', '\t', '}', ')', ':', ',', '#', '/', '{'])
            && !l.is_empty()
            && !l.starts_with("else")
            && !l.starts_with("catch");
        if depth == 0
            && !in_block
            && starts_decl
            && (last_code.ends_with(';') || last_code.ends_with('}'))
        {
            cands.push(i);
        }
        if l.contains("/*") || l.contains("*/") {
            in_block = l.contains("/*") && !l.contains("*/");
        }
        let c = code(l);
        for ch in c.chars() {
            match ch {
                '{' | '(' | '[' => depth += 1,
                '}' | ')' | ']' => depth -= 1,
                _ => {}
            }
        }
        if !c.trim().is_empty() {
            c.trim().clone_into(&mut last_code);
        }
    }
    cands
}

/// Whether the corpus file is one this test splits: it compiles, and
/// has no module, header unit, PCH or `#include` lines of its own. A
/// module unit (a module-declaration line) is skipped too: a PCH of its
/// prefix cannot carry a snapshot (`Parser.mods` is not at rest after the
/// module declaration), so its consumers process the header again.
fn splittable(src: &str) -> bool {
    !src.contains("//@ expect: compile-fail")
        && !src.contains("//@ module:")
        && !src.contains("//@ header-unit:")
        && !src.contains("//@ pch:")
        && !src.lines().any(|l| {
            let l = l.trim_start();
            l.starts_with("#include") || l.starts_with("export module ") || l.starts_with("module ")
        })
}

#[test]
fn corpus_through_a_pch_of_its_own_prefix() {
    let dir = scratch("corpus");
    let mut files: Vec<PathBuf> = std::fs::read_dir(corpus())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    files.sort();
    let mut failures = String::new();
    let mut checked = 0;
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        let name = f.file_stem().unwrap().to_string_lossy().into_owned();
        if !splittable(&src) {
            continue;
        }
        let Some(k) = split_point(&src) else {
            let _ = writeln!(failures, "{name}: no top-level split point");
            continue;
        };
        let lines: Vec<&str> = src.lines().collect();
        let mut prefix = lines[..k].join("\n");
        prefix.push('\n');
        // The rest keeps its line numbers (as a PCH user drops the
        // includes it holds).
        let mut rest = "\n".repeat(k);
        rest.push_str(&lines[k..].join("\n"));
        rest.push('\n');
        let h = format!("{name}.h");
        let main = format!("{name}.cpp");
        let pch = format!("{name}.pch");
        std::fs::write(dir.join(&h), prefix).unwrap();
        std::fs::write(dir.join(&main), rest).unwrap();
        let fl = flags(&src);
        let fl: Vec<&str> = fl.iter().map(String::as_str).collect();
        let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
        let plain = kiln(&dir, &[&fl[..], &dump, &["-include", &h, &main]].concat());
        let made = kiln(
            &dir,
            &[&fl[..], &["-fkiln-written-refs", "-x", "c++-header", &h, "-o", &pch]].concat(),
        );
        if made.code != 0 || plain.code != 0 {
            let _ = writeln!(
                failures,
                "{name}: split at line {}: producer {} / plain {}:\n{}{}",
                k + 1,
                made.code,
                plain.code,
                made.stderr,
                plain.stderr
            );
            continue;
        }
        let used = kiln(&dir, &[&fl[..], &dump, &["-include-pch", &pch, &main]].concat());
        if !used.stderr.contains("snapshot-timing: restore") {
            let _ = writeln!(failures, "{name}: the snapshot was not restored:\n{}", used.stderr);
            continue;
        }
        if used.stdout != plain.stdout {
            let _ = writeln!(
                failures,
                "{name}: split at line {}: the dump through the PCH differs\n--- plain\n{}--- pch\n{}",
                k + 1,
                plain.stdout,
                used.stdout
            );
        }
        checked += 1;
    }
    assert!(failures.is_empty(), "{failures}");
    assert!(checked >= 40, "only {checked} corpus files were split");
}

const HEADER: &str = "namespace n { struct S { int v; }; inline int f(S s) { return s.v; } }\n";
const MAIN: &str = "int g() { return n::f(n::S{1}); }\n";

/// §18.10.4: a snapshot with the table, used by a compile that does not
/// record, is skipped: the compile is the one without the table.
#[test]
fn a_recorded_snapshot_serves_a_compile_that_does_not_record() {
    let dir = scratch("off-consumer");
    std::fs::write(dir.join("p.h"), HEADER).unwrap();
    std::fs::write(dir.join("m.cpp"), MAIN).unwrap();
    let made = kiln(&dir, &["-fkiln-written-refs", "-x", "c++-header", "p.h", "-o", "p.pch"]);
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(&dir, &["-fsyntax-only", "-include-pch", "p.pch", "m.cpp"]);
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(used.stderr.contains("snapshot-timing: restore"), "{}", used.stderr);
    assert_eq!(used.stdout, "");
    // And one that does record sees the prefix's names first.
    let dump = kiln(
        &dir,
        &["-fsyntax-only", "-fkiln-dump-written-refs", "-include-pch", "p.pch", "m.cpp"],
    );
    assert_eq!(dump.code, 0, "{}", dump.stderr);
    assert!(dump.stdout.starts_with("p.h:1:"), "{}", dump.stdout);
    assert!(dump.stdout.contains("\n1:21-1:22  expr  'f' -> n::f@p.h:1:47"), "{}", dump.stdout);
}

/// WP-4189: a CTAD use after a restored explicit alias check keeps the
/// guide's lookup rows, including the operator lookup's search record.
#[test]
fn alias_guide_cache_hits_replay_written_refs_after_pch_restore() {
    let dir = scratch("alias-guide-carry");
    std::fs::write(
        dir.join("p.h"),
        "\
namespace n {
struct S { using X = int; };
constexpr int operator+(S, S) { return 1; }
}
template<class...> using Void = void;
template<class U, class T> struct G { G(T) {} };
template<class T> using Rhs = G<Void<typename T::X>, T>;
template<class T> requires requires { typename T::X; } && (T{} + T{} == 1)
using Req = G<void, T>;
using WarmRhs = Rhs<n::S>;
using WarmReq = Req<n::S>;
",
    )
    .unwrap();
    std::fs::write(dir.join("m.cpp"), "Rhs rhs{n::S{}};\nReq req{n::S{}};\n").unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let producer =
            ["-std=c++20", compat, "-fkiln-written-refs", "-x", "c++-header", "p.h", "-o", "p.pch"];
        let made = kiln(&dir, &producer);
        assert_eq!(made.code, 0, "{}", made.stderr);

        let dump = ["-std=c++20", compat, "-fsyntax-only", "-fkiln-dump-written-refs"];
        let restored = kiln(&dir, &[&dump[..], &["-include-pch", "p.pch", "m.cpp"]].concat());
        assert_eq!(restored.code, 0, "{}", restored.stderr);
        assert!(restored.stderr.contains("snapshot-timing: restore"), "{}", restored.stderr);
        let included = kiln(&dir, &[&dump[..], &["-include", "p.h", "m.cpp"]].concat());
        assert_eq!(included.code, 0, "{}", included.stderr);
        assert_eq!(restored.stdout, included.stdout, "{compat}: PCH and textual dumps differ");
        assert!(!restored.stdout.contains("spec-miss"), "{}", restored.stdout);

        let rows = restored.stdout.lines();
        for guide in ["<deduction guide for Rhs><n::S>", "<deduction guide for Req><n::S>"] {
            assert!(
                rows.clone()
                    .any(|line| { line.contains("type  'X' -> n::S::X") && line.contains(guide) }),
                "missing {guide} lookup after restore:\n{}",
                restored.stdout
            );
        }
        assert!(
            rows.clone().any(|line| {
                line.contains("operator  '+' -> n::operator+")
                    && line.contains("spec=<deduction guide for Req><n::S>")
                    && line.contains("search=operator+:member+unqualified+adl(")
            }),
            "missing cached operator lookup after restore:\n{}",
            restored.stdout
        );
    }
}

const MODULE: &str = "export module rm;\nexport namespace rm { inline int one() { return 1; } }\n\
                      export inline int two() { return rm::one() + 1; }\n";
const IMPORTER: &str = "import rm;\nint g() { return rm::one(); }\n";

/// §18.10.3: a unit compiled without the table, imported from its image
/// by a compile that records, is a listed gap, and the importer's own
/// names are recorded; a unit compiled with it is merged.
#[test]
fn a_module_compiled_without_the_table_is_unrecorded() {
    let dir = scratch("module-off");
    std::fs::write(dir.join("rm.cppm"), MODULE).unwrap();
    std::fs::write(dir.join("use.cpp"), IMPORTER).unwrap();
    for (on, pcm) in [(false, "off.pcm"), (true, "on.pcm")] {
        let mut args = vec!["-std=c++20", "-fkiln-bmi-image", "--precompile"];
        if on {
            args.push("-fkiln-written-refs");
        }
        args.extend(["-x", "c++-module", "rm.cppm", "-o", pcm]);
        let made = kiln(&dir, &args);
        assert_eq!(made.code, 0, "{}", made.stderr);
        let file = format!("-fmodule-file=rm={pcm}");
        let used = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-v",
                "-fkiln-bmi-image",
                "-fkiln-dump-written-refs",
                &file,
                "use.cpp",
            ],
        );
        assert_eq!(used.code, 0, "{}", used.stderr);
        assert!(
            used.stderr.contains("imported 'rm' from its declaration image"),
            "{}",
            used.stderr
        );
        let first = used.stdout.lines().next().unwrap_or_default();
        if on {
            assert!(first.starts_with("rm.cppm:3:"), "{}", used.stdout);
        } else {
            assert!(first.starts_with("unrecorded  module rm (rm.cppm, "), "{}", used.stdout);
        }
        assert!(used.stdout.contains("2:18-2:20  nns  'rm' -> rm@rm.cppm:2:18"), "{}", used.stdout);
        // A compile that does not record skips the section either way.
        let quiet =
            kiln(&dir, &["-std=c++20", "-fsyntax-only", "-fkiln-bmi-image", &file, "use.cpp"]);
        assert_eq!((quiet.code, quiet.stdout.as_str()), (0, ""), "{}", quiet.stderr);
    }
}

/// §18.8 (WP-2170): the names of a thread-safety attribute's arguments
/// are entries but not pattern nodes (no instantiation rebuilds them), so
/// a dependent or undeclared one in a module unit compiled with the
/// table on does not cost the unit its image.
#[test]
fn thread_safety_arguments_keep_the_image() {
    let dir = scratch("module-tsa");
    let module = "export module tm;\n\
                  export struct M { int mu; };\n\
                  export template <class T> struct G {\n\
                  \x20 int x __attribute__((guarded_by(T::mu)));\n\
                  \x20 int y __attribute__((guarded_by(no_such_mutex)));\n\
                  };\n";
    std::fs::write(dir.join("tm.cppm"), module).unwrap();
    std::fs::write(dir.join("use.cpp"), "import tm;\nG<M> g;\n").unwrap();
    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            "tm.cppm",
            "-o",
            "tm.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=tm=tm.pcm",
            "use.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(used.stderr.contains("imported 'tm' from its declaration image"), "{}", used.stderr);
    assert!(used.stdout.contains("tm.cppm:4:35-4:36  nns  'T'"), "{}", used.stdout);
}

/// §18.8 (WP-6602): the names of `preferred_type`'s type-id are entries
/// but not pattern nodes, as clang substitutes nothing in the attribute,
/// so a dependent one does not cost a module unit its image; the entries
/// come through the image and through a replay of the unit alike.
#[test]
fn preferred_type_arguments_keep_the_image() {
    let dir = scratch("module-preferred-type");
    let module = "export module pt;\n\
                  export enum class E { a };\n\
                  export struct S { [[clang::preferred_type(E)]] unsigned a : 1; };\n\
                  export template <class T> struct G {\n\
                  \x20 __attribute__((preferred_type(typename T::type))) unsigned b : 1;\n\
                  };\n";
    std::fs::write(dir.join("pt.cppm"), module).unwrap();
    std::fs::write(dir.join("use.cpp"), "import pt;\nS s;\nG<S> g;\n").unwrap();
    let unit = ["-x", "c++-module", "pt.cppm", "-o", "pt.pcm"];
    let precompile = ["-std=c++20", "-fkiln-bmi-image", "-fkiln-written-refs", "--precompile"];
    let built = kiln(&dir, &[&precompile[..], &unit].concat());
    assert_eq!(built.code, 0, "{}", built.stderr);
    let import = ["-std=c++20", "-fsyntax-only", "-v", "-fkiln-dump-written-refs", "use.cpp"];
    let image =
        kiln(&dir, &[&import[..], &["-fkiln-bmi-image", "-fmodule-file=pt=pt.pcm"]].concat());
    assert_eq!(image.code, 0, "{}", image.stderr);
    assert!(image.stderr.contains("imported 'pt' from its declaration image"), "{}", image.stderr);
    for row in [
        "pt.cppm:3:43-3:44  type  'E' -> E@pt.cppm:2:19",
        "pt.cppm:5:45-5:49  type  'type' -> (dependent)",
    ] {
        assert!(image.stdout.contains(row), "{row}: {}", image.stdout);
    }
    let replay = kiln(&dir, &[&import[..], &["-fmodule-file=pt=pt.cppm"]].concat());
    assert_eq!(replay.code, 0, "{}", replay.stderr);
    assert!(!replay.stderr.contains("declaration image"), "{}", replay.stderr);
    assert_eq!(image.stdout, replay.stdout);
}

/// §18.8 (WP-6602): the module unit whose `preferred_type` arguments make
/// nothing (an enumeration, names dependent in a template that is never
/// instantiated) has a declaration image, and the importer reads it; the
/// one whose arguments make specializations and a closure has none. The
/// corpus tests compare rows, which a replay gives too.
#[test]
fn preferred_type_corpus_units_have_an_image() {
    let dir = scratch("module-preferred-type-corpus");
    for (test, unit, image) in [
        ("attr-preferred-type-module-image.cpp", "attr_preferred_type_mod", true),
        ("attr-preferred-type-spec-module-image.cpp", "attr_preferred_type_spec_mod", false),
    ] {
        let source = corpus().join("Inputs").join(format!("{unit}.cppm"));
        let source = source.to_str().unwrap();
        let test = corpus().join(test);
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let flags = ["-std=c++20", level, "-fkiln-written-refs", "-fkiln-bmi-image", "-v"];
            let pcm = format!("{unit}.pcm");
            let unit_args = ["--precompile", "-x", "c++-module", source, "-o", &pcm];
            let built = kiln(&dir, &[&flags[..], &unit_args].concat());
            assert_eq!(built.code, 0, "{}", built.stderr);
            let made = if image { "with a declaration image of " } else { PREFERRED_TYPE_MADE };
            assert!(built.stderr.contains(made), "{}", built.stderr);
            let module = format!("-fmodule-file={unit}={pcm}");
            let import = ["-fsyntax-only", &module, test.to_str().unwrap()];
            let import = kiln(&dir, &[&flags[..], &import].concat());
            assert_eq!(import.code, 0, "{}", import.stderr);
            let note = format!("imported '{unit}' from its declaration image");
            assert_eq!(import.stderr.contains(&note), image, "{}", import.stderr);
        }
    }
}

/// The producer's `-v` note for a unit with a `preferred_type` argument
/// that made something.
const PREFERRED_TYPE_MADE: &str = "(no declaration image: a preferred_type argument that creates \
                                   or completes a declaration)";

/// What the arguments below name. `Use` completes `Done<X>`, `Quiet<X>`
/// and `OfDone`'s target before the attribute.
const PREFERRED_TYPE_DECLS: &str = "\
template <class T> struct W {
  struct Inner { using type = T; friend int ihid(Inner) { return 2; } };
  using type = T; static constexpr int v = 1;
  template <class U> static constexpr int mv = 3;
  friend int hidden(W) { return 1; }
};
struct X {};
int g(int);
template <class T> struct B { unsigned b : 2; using type = T; };
template <class T> using Alias = typename B<T>::type;
template <class T> using OfW = typename W<T>::type;
template <class T, class U = typename W<T>::type> struct Default {};
template <class T> constexpr int V = sizeof(W<T>);
template <class T> struct S { static constexpr int s = sizeof(W<T>); };
struct H { template <class T> static constexpr int V = sizeof(W<T>); };
template <class T> struct N { enum E { e }; };
struct Value { int i; };
template <Value> struct OfValue { using type = int; };
template <class T> constexpr int size() { return sizeof(W<T>); }
enum class Kind { a, b };
template <class T> struct Done { using type = T; };
template <class T> using OfDone = typename Done<T>::type;
template <class T> struct Quiet { static int f() { return sizeof(W<T>); } };
struct Defaulted { constexpr Defaulted() = default; int m = 0; };
struct Settled { constexpr Settled() noexcept = default; int m = 0; };
struct Use { Done<X> done; Quiet<X> quiet; };
";

/// Builds `pt.cppm`, which exports [`PREFERRED_TYPE_DECLS`] and `holder`,
/// with an image wanted, imports it, and checks that the importer's code is
/// that of one that replays the source. Returns the producer's messages and
/// that code.
fn preferred_type_unit(dir: &Path, flags: &[&str], holder: &str) -> (String, String) {
    let unit = format!("export module pt;\nexport {{\n{PREFERRED_TYPE_DECLS}{holder}\n}}\n");
    std::fs::write(dir.join("pt.cppm"), unit).unwrap();
    let user = "import pt;\n\
                int user() { return hidden(W<X>{}) + ihid(W<X>::Inner{}) + Quiet<X>::f(); }\n";
    std::fs::write(dir.join("use.cpp"), user).unwrap();
    let run = |args: &[&str]| {
        let o = kiln(dir, &[&["-std=c++20"], flags, args].concat());
        assert_eq!(o.code, 0, "{holder} {flags:?}\n{}", o.stderr);
        o.stderr
    };
    let unit = ["--precompile", "-x", "c++-module", "pt.cppm", "-o", "pt.pcm"];
    let made = run(&[&["-v", "-fkiln-bmi-image"], &unit[..]].concat());
    let code = |args: &[&str], out: &str| {
        run(&[&["-S", "-emit-llvm", "use.cpp", "-o", out], args].concat());
        std::fs::read_to_string(dir.join(out)).unwrap()
    };
    let image = code(&["-fkiln-bmi-image", "-fmodule-file=pt=pt.pcm"], "image.ll");
    let replay = code(&["-fmodule-file=pt=pt.cppm"], "replay.ll");
    assert_eq!(image, replay, "{holder} {flags:?}\n{made}");
    (made, replay)
}

/// A bit-field with the attribute.
fn preferred_type_holder(arg: &str) -> String {
    format!("struct P {{ __attribute__((preferred_type({arg}))) unsigned a : 3; }};")
}

/// The flags of every run: both levels, with and without the table.
const PREFERRED_TYPE_RUNS: [&[&str]; 4] = [
    &["-fclang-compat=22", "-fkiln-written-refs"],
    &["-fclang-compat=22"],
    &["-fclang-compat=19", "-fkiln-written-refs"],
    &["-fclang-compat=19"],
];

/// The hidden friends of `W<X>::Inner` and of `W<X>` as members of the
/// module, which they are when its text completes the class. An importer
/// that completes it first names them as its own: so in a replay, when an
/// initializer completes it that is instantiated at the end of the unit.
const INNER_FRIEND: &str = "@_ZW2pt4ihid";
const FRIEND: &str = "@_ZW2pt6hidden";
const LATE_FRIEND: &str = "@_Z6hidden";

/// Asserts that a unit with each of `holders` has no image, for the
/// attribute's reason, that its importer's code is a replay's, and that the
/// code has the symbol beside the holder.
fn preferred_type_costs_the_image(name: &str, holders: &[(&str, String)]) {
    let base = scratch(name);
    std::thread::scope(|s| {
        for (i, flags) in PREFERRED_TYPE_RUNS.into_iter().enumerate() {
            let dir = base.join(i.to_string());
            s.spawn(move || {
                std::fs::create_dir_all(&dir).unwrap();
                for (symbol, holder) in holders {
                    let (made, code) = preferred_type_unit(&dir, flags, holder);
                    assert!(made.contains(PREFERRED_TYPE_MADE), "{holder} {flags:?}\n{made}");
                    assert!(code.contains(symbol), "{symbol} {holder} {flags:?}\n{code}");
                }
            });
        }
    });
}

/// A later argument that names only an enumeration cannot restore the
/// image lost when the first argument completed W<X> (§18.8, WP-6602).
#[test]
fn preferred_type_later_argument_cannot_restore_the_image() {
    let dir = scratch("module-preferred-type-later");
    let unit = "export module pt;\n\
                export {\n\
                struct X {}; enum class K { a };\n\
                template <class T> struct W { using type = T; friend int hidden(W) { return 1; } };\n\
                struct P {\n\
                  __attribute__((preferred_type(W<X>::type))) unsigned a : 3;\n\
                  __attribute__((preferred_type(K))) unsigned b : 3;\n\
                };\n}\n";
    std::fs::write(dir.join("pt.cppm"), unit).unwrap();
    let build = ["-std=c++20", "-fkiln-bmi-image", "-v", "--precompile"];
    let input = ["-x", "c++-module", "pt.cppm", "-o", "pt.pcm"];
    for flags in PREFERRED_TYPE_RUNS {
        let made = kiln(&dir, &[&build[..], flags, &input].concat());
        assert_eq!(made.code, 0, "{flags:?}\n{}", made.stderr);
        assert!(made.stderr.contains(PREFERRED_TYPE_MADE), "{flags:?}\n{}", made.stderr);
    }
}

/// §18.8 (WP-6602): an argument that creates or completes a declaration
/// costs the unit its image, with the table on and off: a member class or
/// enumeration of a specialization, a specialization that only an
/// initializer, an alias, a default argument or a function body completes,
/// a member template's, a builtin template's.
#[test]
fn preferred_type_argument_that_makes_something_costs_the_image() {
    let args = [
        (INNER_FRIEND, "int[sizeof(W<X>::Inner)]"),
        (INNER_FRIEND, "W<X>::Inner::type"),
        (LATE_FRIEND, "decltype(V<X>)"),
        (LATE_FRIEND, "decltype(S<X>::s)"),
        (LATE_FRIEND, "decltype(H::V<X>)"),
        ("", "N<X>::E"),
        (FRIEND, "int[W<X>::mv<int>]"),
        (FRIEND, "__type_pack_element<0, W<X>>::type"),
        ("", "OfValue<Value{3}>::type"),
        ("", "Alias<X>"),
        ("", "int[sizeof(B<X>)]"),
        (FRIEND, "OfW<X>"),
        (FRIEND, "Default<X>"),
        (FRIEND, "int[size<X>()]"),
    ];
    let holders = args.map(|(symbol, arg)| (symbol, preferred_type_holder(arg)));
    preferred_type_costs_the_image("module-preferred-type-made", &holders);
}

/// The same for the arguments of a class template that is instantiated or
/// not, and of a local class of an inline function; and for a member type,
/// a constant, a `decltype` argument and a closure in a class.
#[test]
fn preferred_type_argument_costs_the_image_wherever_it_is_written() {
    const LAMBDA: &str = "decltype([](auto x) { return g(x); }(0))";
    let mut holders = Vec::new();
    for (symbol, arg) in [
        (FRIEND, "W<X>::type"),
        (FRIEND, "int[W<X>::v]"),
        ("", "typename W<decltype(g(0))>::type"),
        ("", LAMBDA),
    ] {
        let class = preferred_type_holder(arg);
        holders.push((symbol, format!("template <class Z> {class}")));
        holders.push((symbol, format!("template <class Z> {class}\nstruct Q {{ P<int> p; }};")));
        holders.push((symbol, format!("inline int local() {{ {class} P p{{}}; return p.a; }}")));
        holders.push((symbol, class));
    }
    preferred_type_costs_the_image("module-preferred-type-places", &holders);
}

/// Each thing that is watched is the only one that sees one of these: a
/// specialization that is only named (declarations), the definition of a
/// constructor defaulted before (definitions), an alias of a class that is
/// complete and a computed exception specification (instantiations), and a
/// member function that is defined at the end of the unit (put off).
#[test]
fn preferred_type_argument_costs_the_image_for_each_thing_watched() {
    let args = [
        "W<X> *",
        "int[Settled().m + 1]",
        "OfDone<X>",
        "int[noexcept(Defaulted()) ? 1 : 2]",
        "int[&Quiet<X>::f ? 1 : 2]",
    ];
    let holders = args.map(|arg| ("", preferred_type_holder(arg)));
    preferred_type_costs_the_image("module-preferred-type-watched", &holders);
}

/// An argument that makes nothing leaves the unit the image it has without
/// the attribute, and so does an attribute in a unit that is only replayed
/// for an import. An ordinary member of a type that costs the image as an
/// argument keeps it too.
#[test]
fn preferred_type_argument_that_makes_nothing_keeps_the_image() {
    let dir = scratch("module-preferred-type-kept");
    let image = |made: &str| {
        let at = made.find("with a declaration image of ").unwrap_or_else(|| panic!("{made}"));
        made[at..].lines().next().unwrap().to_owned()
    };
    for flags in PREFERRED_TYPE_RUNS {
        let without = image(&preferred_type_unit(&dir, flags, "struct P { unsigned a : 3; };").0);
        for arg in ["Kind", "enum Kind", "bool", "unsigned long", "X", "X *", "decltype(g)"] {
            let (made, _) = preferred_type_unit(&dir, flags, &preferred_type_holder(arg));
            assert_eq!(image(&made), without, "{arg} {flags:?}");
        }
        for arg in ["Z", "typename Z::type", "typename W<Z>::type", "W<Z>"] {
            let holder = format!("template <class Z> {}", preferred_type_holder(arg));
            image(&preferred_type_unit(&dir, flags, &holder).0);
        }
        image(&preferred_type_unit(&dir, flags, "struct P { W<X>::type a; };").0);

        // `pt` is replayed in `mid`, whose own text has no such argument.
        let _ = preferred_type_unit(&dir, flags, &preferred_type_holder("W<X>::type"));
        std::fs::write(dir.join("mid.cppm"), "export module mid;\nimport pt;\nexport int m();\n")
            .unwrap();
        let unit = ["-std=c++20", "-v", "-fkiln-bmi-image", "-fmodule-file=pt=pt.pcm"];
        let out = ["--precompile", "-x", "c++-module", "mid.cppm", "-o", "mid.pcm"];
        let mid = kiln(&dir, &[&unit[..], flags, &out].concat());
        assert_eq!(mid.code, 0, "{}", mid.stderr);
        image(&mid.stderr);
    }
}

/// §18.8 (WP-6602): the dump of a unit whose `preferred_type` arguments
/// make a specialization, an alias's substitution or a closure is the same
/// for an `#include`, a precompiled header, a module file of either kind
/// and a replayed module unit.
#[test]
fn preferred_type_arguments_have_the_same_rows_by_every_route() {
    preferred_type_routes("22");
}

#[test]
fn preferred_type_arguments_have_the_same_rows_by_every_route_at_19() {
    preferred_type_routes("19");
}

fn preferred_type_routes(level: &str) {
    const DECLS: &str = "template <class T> struct W {\n\
        \x20 using type = T; static constexpr int v = 1;\n\
        \x20 friend int hidden(W) { return 1; }\n\
        };\n\
        template <class T> using Alias = typename W<T>::type;\n\
        template <class T, class U = typename W<T>::type> struct Default {};\n\
        struct X {};\n\
        int g(int);\n";
    // (name, argument, written in a class template too)
    let forms = [
        ("type", "W<X>::type", true),
        ("bound", "int[W<X>::v]", true),
        ("decltype", "typename W<decltype(g(0))>::type", true),
        ("lambda", "decltype([](auto x) { return g(x); }(0))", true),
        ("alias", "Alias<X>", false),
        ("default", "Default<X>", false),
        ("sizeof", "int[sizeof(W<X>)]", false),
        ("new", "decltype(new W<X>)", false),
    ];
    let base = scratch(&format!("module-preferred-type-routes-{level}"));
    for (name, arg, template) in forms {
        for head in ["", "template <class Z> "].iter().take(1 + usize::from(template)) {
            let text = format!(
                "{DECLS}{head}struct P {{\n  \
                 __attribute__((preferred_type({arg}))) unsigned a : 3;\n}};\n"
            );
            let dir = base.join(format!("{name}-{}", head.len()));
            same_rows_by_every_route(&dir, &text, &format!("-fclang-compat={level}"));
        }
    }
}

/// Checks that the exported declarations `text` give the same dump by
/// every route into an importer, and a module unit without an image.
fn same_rows_by_every_route(dir: &Path, text: &str, level: &str) {
    // The five units keep `text` on the same lines of a file of one name.
    std::fs::create_dir_all(dir.join("header")).unwrap();
    std::fs::write(dir.join("pt.cppm"), format!("export module pt;\nexport {{\n{text}}}\n"))
        .unwrap();
    std::fs::write(dir.join("header/pt.cppm"), format!("\n\n{text}\n")).unwrap();
    // `hidden` is found in the specialization the argument completed.
    let user = "int user() { return hidden(W<X>{}); }\n";
    let write = |file: &str, first: &str| {
        std::fs::create_dir_all(dir.join(file)).unwrap();
        std::fs::write(dir.join(file).join("use.cpp"), format!("{first}\n{user}")).unwrap();
    };
    write("module", "import pt;");
    write("text", "#include \"../header/pt.cppm\"");
    write("pch", "");
    let flags = ["-std=c++20", level, "-fkiln-written-refs"];
    let run = |args: &[&str]| {
        let o = kiln(dir, &[&flags[..], args].concat());
        assert_eq!(o.code, 0, "{text}{}", o.stderr);
        o
    };
    let unit = ["--precompile", "-x", "c++-module", "pt.cppm", "-o"];
    let built = run(&[&["-v", "-fkiln-bmi-image"], &unit[..], &["image.pcm"]].concat());
    assert!(built.stderr.contains(PREFERRED_TYPE_MADE), "{text}{}", built.stderr);
    run(&[&["-fkiln-bmi-kind=1"], &unit[..], &["kind1.pcm"]].concat());
    run(&["-x", "c++-header", "header/pt.cppm", "-o", "pt.pch"]);

    let dump = ["-fsyntax-only", "-v", "-fkiln-dump-written-refs"];
    let rows = |args: &[&str]| run(&[&dump[..], args].concat());
    let kind2 = rows(&["-fkiln-bmi-image", "-fmodule-file=pt=image.pcm", "module/use.cpp"]);
    for (route, args) in [
        ("kind 1", &["-fmodule-file=pt=kind1.pcm", "module/use.cpp"][..]),
        ("replay", &["-fmodule-file=pt=pt.cppm", "module/use.cpp"]),
        ("text", &["text/use.cpp"]),
        ("pch", &["-include-pch", "pt.pch", "pch/use.cpp"]),
    ] {
        let other = rows(args).stdout.replace("../header/pt.cppm", "pt.cppm");
        assert_eq!(kind2.stdout, other.replace("header/pt.cppm", "pt.cppm"), "{route}: {text}");
    }
}

/// A dump without the substitution keys' own lines (spec/ast.md
/// §18.14.6): the keyed rows, the `keys` block and the key gaps.
fn without_key_lines(dump: &str) -> String {
    // An on-demand token-less row (spec/ast.md §18.15, WP-4790) is made only
    // for selection attempts, so only with keys on.
    let on_demand = |l: &str| {
        l.strip_prefix("token-less  ").and_then(|r| r.split_once("  ")).is_some_and(|(_, r)| {
            [
                "decl-init ",
                "lambda-capture ",
                "decltype-scope ",
                "return-init ",
                "type-query ",
                "throw-init ",
                "new-init ",
                "selected-ctor ",
            ]
            .iter()
            .any(|role| r.starts_with(role))
        })
    };
    let is_key_line = |l: &str| {
        l.contains(" key=")
            || l.starts_with("keys  ")
            || (l.starts_with("unrecorded  ") && l.contains(" keys "))
            || on_demand(l)
    };
    let mut out = String::with_capacity(dump.len());
    for l in dump.lines().filter(|l| !is_key_line(l)) {
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// Compare the ordinary dump byte for byte, allowing a miss to disappear
/// only when the keyed table accounts for it.
fn compare_keys_dump(off: &str, on: &str) -> Result<(), String> {
    let plain_on = without_key_lines(on);
    // A trait's `type-query` row for the non-member operator lookups it ran
    // is made with keys off too (spec/ast.md §18.16.7, WP-5437), as is the
    // `decl-init` row of a comparison found deleted (same section, the implicit
    // `==` of a class with only a `<=>`), and the same row stays with keys on.
    let mut trait_off = String::with_capacity(off.len());
    let mut problems = Vec::new();
    for line in off.lines() {
        let row = line.strip_prefix("token-less  ").and_then(|r| r.split_once("  "));
        let either = row.is_some_and(|(_, r)| {
            r.starts_with("type-query ")
                || (r.starts_with("decl-init ") && r.contains("::operator==@"))
        });
        if !either {
            trait_off.push_str(line);
            trait_off.push('\n');
        } else if !on.lines().any(|l| l == line) {
            problems.push(format!("a keys-off row is gone with keys on: {line}"));
        }
    }
    let off = trait_off.as_str();
    if plain_on == off && problems.is_empty() {
        return Ok(());
    }

    let still_missing: HashSet<_> =
        plain_on.lines().filter(|l| l.starts_with("spec-miss  ")).collect();
    let mut plain_off = String::with_capacity(off.len());
    let mut gone_of: HashMap<&str, u32> = HashMap::new();
    for line in off.lines() {
        if let Some((at, rest)) =
            line.strip_prefix("spec-miss  ").and_then(|m| m.split_once(" spec="))
            && !still_missing.contains(line)
        {
            let (owner, frame) = rest.split_once(" frame=").unwrap_or((rest, ""));
            // Turning keys on may promote a `SpecMiss`'s frame class in
            // exactly two directions (spec/ast.md §18.9.4, §18.14.8, WP-4794):
            // - `keyless-frame` -> `instantiation`
            // - `discarded-no-key` -> `committed-repeat`
            // Keys never demote a class or perform any other class change.
            let promoted_frame = match frame {
                "keyless-frame" => Some("instantiation"),
                "discarded-no-key" => Some("committed-repeat"),
                _ => None,
            };
            if let Some(new_frame) = promoted_frame {
                let promoted = format!("spec-miss  {at} spec={owner} frame={new_frame}");
                if still_missing.contains(promoted.as_str()) {
                    plain_off.push_str(&promoted);
                    plain_off.push('\n');
                    continue;
                }
            }
            if !on.lines().any(|l| {
                keyed_row_covers_miss(off, on, l, at, owner)
                    || keyed_partial_accounts_for_miss(l, at, owner)
                    || nested_key_covers_miss(on, l, at, owner)
            }) {
                // A failed name without an entry (WP-5613): the failed key
                // of the attempt counts it and gives no position. No line
                // may go against a count of 0. The lines that go for one
                // owner may not be more than the misses its failed keys
                // count. They can be fewer: a line is kept once per
                // position, a count once per attempt. The count is a lower
                // bound (spec/ast.md §18.14.8): several names that fail in
                // requirements of one attempt can be counted once. This
                // rule refuses such a program, although its table is right.
                let misses = failed_key_misses(on, owner);
                let gone = gone_of.entry(owner).or_insert(0);
                *gone += 1;
                if frame != "discarded-no-key" {
                    problems.push(format!(
                        "miss disappeared without a matching keyed row or miss account: {line}"
                    ));
                } else if misses == 0 {
                    problems.push(format!(
                        "miss disappeared and no failed key of its owner counts one: {line}"
                    ));
                } else if *gone > misses {
                    problems.push(format!(
                        "{gone} misses of one owner disappeared and its failed keys count \
                         {misses} (a key can count several names that fail in requirements \
                         once, spec/ast.md §18.14.8): {line}"
                    ));
                }
            }
        } else {
            plain_off.push_str(line);
            plain_off.push('\n');
        }
    }
    if plain_off != plain_on {
        problems.push("the ordinary dump changed".to_owned());
        let only = |a: &str, b: &str, how: &str| -> Vec<String> {
            let b: HashSet<_> = b.lines().collect();
            a.lines()
                .filter(|l| !b.contains(l))
                .map(|l| format!("  keys {how} only: {l}"))
                .collect()
        };
        problems.extend(only(&plain_off, &plain_on, "off"));
        problems.extend(only(&plain_on, &plain_off, "on"));
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join("\n")) }
}

/// A dump without the counts of its own parse, which neither a PCH nor a
/// module image carries: extent-charge events and extent drops.
fn without_extent_charge_counts(dump: &str) -> Vec<&str> {
    let counts = ["census-extent-charges ", "census-extent-drops "];
    dump.lines().filter(|l| !counts.iter().any(|c| l.starts_with(c))).collect()
}

/// A dump's key header without its certified verdict (` cert=N`, WP-5068)
/// and the counts of places that do not count (WP-5745).
fn no_cert(line: &str) -> &str {
    let line = line.rsplit_once(" cert=").map_or(line, |(head, _)| head);
    let line = line.rsplit_once(" behind-failure=").map_or(line, |(head, _)| head);
    line.rsplit_once(" parameter-only=").map_or(line, |(head, _)| head)
}

fn keyed_row_covers_miss(off: &str, dump: &str, line: &str, at: &str, owner: &str) -> bool {
    if !line.strip_prefix(at).is_some_and(|after| after.starts_with('-')) {
        return false;
    }
    let Some((row, key)) = line.split_once(" key=") else { return false };
    let Some((_, target)) = row.split_once(" -> ") else { return false };
    let Some((kind, rest)) = key.split_once(':') else { return false };
    let failed = rest.ends_with(" failed");
    let rejected = rest.ends_with(" rejected");
    let failed_partial = kind == "partial" && failed;
    let failed_child = matches!(kind, "alias" | "default" | "nttp-type") && failed;
    let attempt_deduce = kind == "deduce" && (failed || rejected);
    // A still-dependent carry is a reached anchor with keys off only while a
    // bound lookup under it went unrecorded (`finish_still_dependent_carry`).
    // With keys on, that lookup is a concrete row of the same failed or
    // rejected deduction key at the carry's qualifier (`q=`), which then
    // leaves a `(dependent)` row here.
    let deduce_carry = attempt_deduce
        && target == "(dependent)"
        && still_dependent_carry_qualifier(off, at).is_some_and(|q| {
            dump.lines().any(|l| {
                l.strip_prefix(q).is_some_and(|after| after.starts_with('-'))
                    && l.split_once(" key=").is_some_and(|(r, k)| {
                        k == key
                            && r.split_once(" -> ")
                                .is_some_and(|(_, t)| t != "(dependent)" && t != "(unresolved)")
                    })
            })
        });
    if (target == "(dependent)" && !deduce_carry)
        || (target == "(unresolved)" && !failed_partial && !failed_child && !attempt_deduce)
    {
        return false;
    }
    if attempt_deduce {
        let suffix = if failed { " failed" } else { " rejected" };
        let key_header = rest
            .strip_suffix(suffix)
            .unwrap_or(rest)
            .split(" naming=")
            .next()
            .unwrap_or_default()
            .split(" how=")
            .next()
            .unwrap_or_default()
            .split(" adl-")
            .next()
            .unwrap_or_default()
            .split(" udir=")
            .next()
            .unwrap_or_default()
            .split(" routes=")
            .next()
            .unwrap_or_default()
            .trim_end();
        let summary = format!("keys  key=deduce:{key_header} ");
        return dump.lines().any(|l| {
            l.starts_with(&summary) && l.contains(" rows=") && no_cert(l).ends_with(suffix)
        });
    }
    if failed_child {
        // A failed alias or default-argument key owns its own occurrence even
        // when keys-off attributed the miss to an enclosing partial or deduction.
        let header = rest.split_whitespace().next().unwrap_or_default();
        let summary = format!("keys  key={kind}:{header} ");
        return dump.lines().any(|l| {
            l.starts_with(&summary) && l.contains(" rows=") && no_cert(l).ends_with(" failed")
        });
    }
    // A completed default-argument key owns its occurrence as well when the
    // miss's owner reaches it through committed delegations (WP-5085,
    // spec/ast.md §18.14.11): keys off attribute the default's lookups to
    // the discarded attempt that filled it, keys on record them under the
    // default's key, which that attempt delegates to and takes the charge
    // of.
    if kind == "default" && !failed && !rejected && owner_delegates_to(dump, owner, key) {
        return true;
    }
    if kind == "default" && !failed && !rejected && unkeyed_attempt_made(dump, key, owner) {
        return true;
    }
    // The key's kind precedes the owner and its arguments follow it.
    if rest.strip_prefix(owner).is_some_and(|args| args.starts_with('<')) {
        return true;
    }
    // A child key that a key of the owner delegates to owns the row (keys
    // off attributes the miss to the enclosing substitution, WP-5068).
    let header = rest.split_whitespace().next().unwrap_or_default();
    let delegation = format!(" delegation={kind}:{header}");
    if dump.lines().any(|l| {
        l.strip_prefix("keys  key=")
            .and_then(|k| k.split_once(':'))
            .is_some_and(|(_, k)| k.starts_with(&format!("{owner}<")) && l.ends_with(&delegation))
    }) {
        return true;
    }
    failed_partial && member_partial_arguments(rest, owner).is_some()
}

/// Whether an attempt of `owner` that has no key of its own can have made
/// default-argument key `key` (spec/ast.md §18.14.8, WP-6333): the key's
/// place is then the written call, and the attempt keeps a miss.
fn unkeyed_attempt_made(dump: &str, key: &str, owner: &str) -> bool {
    let kept = format!(" spec={owner} frame=discarded-no-key");
    dump.lines().any(|l| l.starts_with("spec-miss  ") && l.ends_with(&kept))
        && dump
            .lines()
            .filter_map(|l| l.strip_prefix("keys  key=")?.split_once(" place=written:"))
            .any(|(h, _)| key.strip_prefix(h).is_some_and(|t| t.is_empty() || t.starts_with(' ')))
}

/// The arguments (from their `<`) of partial key `key` (after the kind) when
/// it is a key of `owner` (`Name@loc`). An instantiated member partial's key
/// also names its outer arguments (`M<S>::in@51:29<int>`), which the owner of
/// a keys-off miss does not (`M::in@51:29`).
fn member_partial_arguments<'a>(key: &'a str, owner: &str) -> Option<&'a str> {
    let (name, loc) = owner.rsplit_once('@')?;
    let at = format!("@{loc}<");
    let (specialized, _) = key.split_once(&at)?;
    let mut depth = 0;
    let pattern: String = specialized
        .chars()
        .filter(|&ch| match ch {
            '<' => {
                depth += 1;
                false
            }
            '>' => {
                depth -= 1;
                false
            }
            _ => depth == 0,
        })
        .collect();
    (pattern == name).then(|| &key[specialized.len() + at.len() - 1..])
}

/// A concrete keyed row at `at` whose key is a nested attempt (spec/ast.md
/// §18.14.12, WP-5087): its `place=subst:` chain reaches a failed or
/// rejected deduction of the miss's owner, which keys off discarded with
/// the miss.
fn nested_key_covers_miss(dump: &str, line: &str, at: &str, owner: &str) -> bool {
    if !line.strip_prefix(at).is_some_and(|after| after.starts_with('-')) {
        return false;
    }
    let Some((row, key)) = line.split_once(" key=") else { return false };
    if row.split_once(" -> ").is_none_or(|(_, t)| t == "(dependent)" || t == "(unresolved)") {
        return false;
    }
    let Some((name, _)) = owner.rsplit_once('@') else { return false };
    let parents = |child: &str| -> Vec<&str> {
        dump.lines()
            .filter_map(|l| l.strip_prefix("keys  key=")?.split_once(" place=subst:"))
            .filter(|&(h, _)| h == child)
            .map(|(_, p)| p)
            .collect()
    };
    let headers: Vec<&str> = dump
        .lines()
        .filter_map(|l| l.strip_prefix("keys  key=")?.split_once(" place=subst:"))
        .map(|(h, _)| h)
        .filter(|h| key == *h || key.strip_prefix(h).is_some_and(|t| t.starts_with(' ')))
        .collect();
    let mut todo = headers;
    let mut seen = HashSet::new();
    while let Some(h) = todo.pop() {
        if !seen.insert(h) {
            continue;
        }
        if deduction_of(h, name) {
            let summary = format!("keys  key={h} rows=");
            if dump.lines().any(|l| {
                l.starts_with(&summary)
                    && (no_cert(l).ends_with(" failed") || no_cert(l).ends_with(" rejected"))
            }) {
                return true;
            }
        }
        todo.extend(parents(h));
    }
    false
}

/// Whether `header` is a deduction key of function template `name`
/// (`ns::f`, `C::f`). A member template of a class template specialization
/// is keyed with its class's arguments (`deduce:C<int>::f(`), which a
/// keys-off miss's owner does not name (`C::f`).
fn deduction_of(header: &str, name: &str) -> bool {
    let Some(rest) = header.strip_prefix("deduce:") else { return false };
    if rest.strip_prefix(name).is_some_and(|args| args.starts_with('(')) {
        return true;
    }
    let mut depth = 0u32;
    let mut pattern = String::new();
    for ch in rest.chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            '(' if depth == 0 => return pattern == name,
            _ if depth == 0 => pattern.push(ch),
            _ => {}
        }
    }
    false
}

/// Whether a committed key of `owner` (`Name@loc` of a class or alias
/// template, or a function template's deduction) reaches key `target`
/// (`kind:Name@loc<args>...`) through `delegation=` lines of committed keys.
fn owner_delegates_to(dump: &str, owner: &str, target: &str) -> bool {
    let Some((name, _)) = owner.rsplit_once('@') else { return false };
    let deduce = format!("deduce:{name}(");
    let mut frontier: Vec<&str> = dump
        .lines()
        .filter_map(|l| l.strip_prefix("keys  key=")?.split_once(" rows=").map(|(k, _)| k))
        .filter(|k| {
            k.starts_with(&deduce)
                || k.split_once(':').is_some_and(|(_, body)| {
                    body.strip_prefix(owner).is_some_and(|args| args.starts_with('<'))
                })
        })
        .collect();
    let mut seen = HashSet::new();
    while let Some(k) = frontier.pop() {
        if !seen.insert(k) {
            continue;
        }
        let prefix = format!("keys  key={k} delegation=");
        for d in dump.lines().filter_map(|l| l.strip_prefix(prefix.as_str())) {
            if d == target {
                return true;
            }
            frontier.push(d);
        }
    }
    false
}

/// The qualifier position of the keys-off still-dependent carry row at `at`
/// (`-> (dependent) q=<pos>`), if the miss is such a carry.
fn still_dependent_carry_qualifier<'a>(off: &'a str, at: &str) -> Option<&'a str> {
    off.lines().find_map(|l| {
        if !l.strip_prefix(at).is_some_and(|after| after.starts_with('-')) || l.contains(" key=") {
            return None;
        }
        let (_, tail) = l.split_once(" -> (dependent) q=")?;
        tail.split_whitespace().next()
    })
}

/// The misses that the failed keys of attempts of `owner` (`Name@loc` of a
/// partial specialization or a function template) count together. The header
/// of a deduction key has no location, so the keys of all templates of that
/// name count.
fn failed_key_misses(on: &str, owner: &str) -> u32 {
    let name = owner.rsplit_once('@').map_or(owner, |(name, _)| name);
    let keys = || on.lines().filter_map(|l| l.strip_prefix("keys  key="));
    keys()
        .filter_map(|l| no_cert(l).strip_suffix(" failed")?.split_once(" rows="))
        .map(|(key, _)| key)
        .filter(|key| {
            deduction_of(key, name)
                || key
                    .strip_prefix("partial:")
                    .is_some_and(|key| member_partial_arguments(key, owner).is_some())
        })
        .flat_map(|key| {
            keys().filter_map(move |l| {
                l.strip_prefix(key)?.strip_prefix(" unaccounted-misses=")?.parse::<u32>().ok()
            })
        })
        .sum()
}

fn keyed_partial_accounts_for_miss(line: &str, at: &str, owner: &str) -> bool {
    // An unkeyed partial miss is anchored at the template-id and can
    // represent several substitutions. In the keyed dump each miss count
    // belongs to the specific arguments of a partial match.
    if owner.rsplit_once('@').map(|(_, loc)| loc) != Some(at) {
        return false;
    }
    let Some(arguments) =
        line.strip_prefix("keys  key=partial:").and_then(|l| member_partial_arguments(l, owner))
    else {
        return false;
    };
    arguments
        .rsplit_once(" unaccounted-misses=")
        .and_then(|(_, count)| count.parse::<u16>().ok())
        .is_some_and(|count| count > 0)
}

/// spec/ast.md §18.14.8: observing substitution keys preserves the main
/// entries and ordinary specialization rows on every compiling corpus file.
/// A miss can disappear only when the keyed table accounts for it.
#[test]
fn keys_leave_the_corpus_dump_unchanged() {
    let dir = scratch("keys-corpus");
    let mut files: Vec<PathBuf> = std::fs::read_dir(corpus())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    files.sort();
    let mut failures = String::new();
    let mut checked = 0;
    let mut saw_keyed_deduction = false;
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        if src.contains("//@ expect: compile-fail")
            || src.contains("//@ module:")
            || src.contains("//@ pch:")
        {
            continue;
        }
        let name = f.file_stem().unwrap().to_string_lossy().into_owned();
        let path = f.to_string_lossy().into_owned();
        let fl = flags(&src);
        let fl: Vec<&str> = fl.iter().map(String::as_str).collect();
        // Off: a file whose `args:` turn keys on (subst-partial-*.cpp, the
        // spelling dump of subst-spelling-*.cpp) is compiled with the table
        // alone.
        let keyed = ["-fkiln-written-ref-keys", "-fkiln-dump-written-ref-spellings"];
        let plain: Vec<&str> = fl
            .iter()
            .map(|&a| if keyed.contains(&a) { "-fkiln-written-refs" } else { a })
            .collect();
        let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
        let off = kiln(&dir, &[&plain[..], &dump, &[&path]].concat());
        let on = kiln(&dir, &[&fl[..], &dump, &["-fkiln-written-ref-keys", &path]].concat());
        if off.code != 0 || on.code != 0 {
            let _ = writeln!(failures, "{name}: exit {} / {}:\n{}", off.code, on.code, on.stderr);
            continue;
        }
        if [&off.stdout, &on.stdout].iter().any(|dump| dump.contains("spec=(translation unit)")) {
            let _ = writeln!(failures, "{name}: a substitution miss has no template owner");
        }
        // WP-4799 ([temp.deduct], spec/ast.md §18.9.4, §18.14.8): ensure
        // `spec-miss-keyed-deduction.cpp` continues to exercise the keys-OFF
        // `frame=keyless-frame` -> keys-ON `frame=instantiation` promotion.
        if name == "spec-miss-keyed-deduction" {
            if !off.stdout.contains("spec=k@9:23 frame=keyless-frame") {
                let _ = writeln!(
                    failures,
                    "{name}: expected keys-OFF dump to contain `spec=k@9:23 frame=keyless-frame`:\n{}",
                    off.stdout
                );
            }
            if !on.stdout.contains("spec=k@9:23 frame=instantiation")
                || on.stdout.contains("frame=keyless-frame")
            {
                let _ = writeln!(
                    failures,
                    "{name}: expected keys-ON dump to promote `spec=k@9:23` to `frame=instantiation`:\n{}",
                    on.stdout
                );
            }
            saw_keyed_deduction = true;
        }
        if let Err(problem) = compare_keys_dump(&off.stdout, &on.stdout) {
            let _ = writeln!(
                failures,
                "{name}: {problem}\n--- off\n{}--- on\n{}",
                off.stdout, on.stdout
            );
        }
        checked += 1;
    }
    assert!(failures.is_empty(), "{failures}");
    assert!(checked >= 40, "only {checked} corpus files were compared");
    assert!(
        saw_keyed_deduction,
        "spec-miss-keyed-deduction.cpp must be exercised by keys_leave_the_corpus_dump_unchanged"
    );
}

/// spec/ast.md §18.14.13: every key the corpus commits has its spelling
/// record. Each corpus file (but the module, PCH and compile-fail tests) is
/// compiled with its flags and the spelling dump at -fclang-compat=19 and
/// 22, and no item is `canonical-only:not-recorded` or `profile-only`.
#[test]
fn corpus_keys_have_spelling_records() {
    let dir = scratch("spelling-corpus");
    let mut files: Vec<PathBuf> = std::fs::read_dir(corpus())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    files.sort();
    let mut failures = String::new();
    let (mut checked, mut items) = (0, 0);
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        if src.contains("//@ expect: compile-fail")
            || src.contains("//@ module:")
            || src.contains("//@ pch:")
        {
            continue;
        }
        let name = f.file_stem().unwrap().to_string_lossy().into_owned();
        let path = f.to_string_lossy().into_owned();
        let fl = flags(&src);
        let fl: Vec<&str> = fl.iter().map(String::as_str).collect();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let spell = ["-fsyntax-only", "-fkiln-dump-written-ref-spellings", compat, &path];
            let out = kiln(&dir, &[&fl[..], &spell].concat());
            if out.code != 0 {
                let _ = writeln!(failures, "{name} {compat}: exit {}:\n{}", out.code, out.stderr);
                continue;
            }
            for l in
                out.stdout.lines().filter(|l| l.starts_with("keys  ") && l.contains(" spelling "))
            {
                items += 1;
                if l.contains("canonical-only:not-recorded")
                    || l.contains("canonical-only:profile-only")
                {
                    let _ = writeln!(failures, "{name} {compat}: {l}");
                }
            }
        }
        checked += 1;
    }
    assert!(failures.is_empty(), "{failures}");
    assert!(checked >= 400, "only {checked} corpus files were compiled");
    assert!(items >= 5000, "only {items} spelling items were checked");
}

/// WP-5613: the name that failed has no entry, so the failed key of the
/// attempt counts the miss and has no row for it.
#[test]
fn only_a_failed_key_that_counts_a_miss_covers_it() {
    let text = "8:3-8:4  type  'T' -> T@8:1 in=f@8:9\n";
    let gone = |at: &str| format!("spec-miss  {at} spec=f@8:9 frame=discarded-no-key\n");
    let key = "f(int *) -> int template<type-parameter-0-0><int>#deduce/e1";
    let counts = |rows: &str, misses: u32| {
        let counted = format!("keys  key=deduce:{key} unaccounted-misses={misses}\n");
        format!(
            "{text}keys  key=deduce:{key} rows=0 {rows}\n{}",
            if misses == 0 { "" } else { &counted }
        )
    };
    let failed = counts("unaccounted=1 failed cert=0", 1);
    let one = format!("{}{text}", gone("8:20"));
    let two = format!("{}{}{text}", gone("8:20"), gone("8:30"));
    assert_eq!(compare_keys_dump(&one, &failed), Ok(()));
    assert_eq!(compare_keys_dump(&two, &counts("unaccounted=2 failed cert=0", 2)), Ok(()));
    let refusal = |off: &str, on: &str| compare_keys_dump(off, on).unwrap_err();
    // Never against a count of 0: a failed key that claims to be complete,
    // one that is not failed, one of another template, or none.
    for on in [
        counts("unaccounted=0 failed cert=1", 0),
        counts("unaccounted=1 cert=0", 1),
        counts("unaccounted=1 rejected cert=0", 1),
        failed.replace("deduce:f(", "deduce:g("),
        failed.replace("deduce:f(", "alias:f("),
        text.to_owned(),
    ] {
        let why = refusal(&one, &on);
        assert!(why.starts_with("miss disappeared and no failed key of its owner"), "{why}\n{on}");
    }
    // Nor more of them than counted.
    let why = refusal(&two, &failed);
    assert!(why.starts_with("2 misses of one owner disappeared"), "{why}");
    // The miss of a completed substitution is not one of a failed key.
    let completed = one.replace("discarded-no-key", "keyless-frame");
    assert!(refusal(&completed, &failed).starts_with("miss disappeared without a matching"));
}

/// A default-argument key covers a miss of an attempt that has no key only
/// when the attempt keeps another miss and the key's place is a written one.
#[test]
fn an_unkeyed_attempt_that_keeps_a_miss_can_lose_one_to_a_default() {
    let gone = "spec-miss  5:17 spec=f@8:9 frame=discarded-no-key\n";
    let kept = "spec-miss  8:20 spec=f@8:9 frame=discarded-no-key\n";
    let row = "5:17-5:21  expr  'g' -> g@4:5 key=default:G@5:8<A>#1 routes=ord(::->g@4:5)\n\
               keys  key=default:G@5:8<A>#1 rows=1 unaccounted=0 cert=1\n";
    let place = "keys  key=default:G@5:8<A>#1 place=written:expr@9:9\n";
    let off = format!("{gone}{kept}");
    let compare = |on: &[&str]| compare_keys_dump(&off, &on.concat());
    assert_eq!(compare(&[kept, row, place]), Ok(()));
    let no_miss = compare_keys_dump(gone, &[row, place].concat());
    assert!(no_miss.is_err(), "no miss is left");
    let other = kept.replace("f@8:9", "h@8:9");
    let others = compare_keys_dump(&[gone, &other].concat(), &[&other, row, place].concat());
    assert!(others.is_err(), "another's miss");
    assert!(compare(&[kept, row]).is_err(), "no written place");
    assert!(compare(&[kept, row, &place.replace("<A>", "<B>")]).is_err(), "another key's place");
    assert!(compare(&[kept, &row.replace("5:17", "5:18"), place]).is_err(), "another occurrence");
}

/// Pin the comparison's exceptions using the dump format.
#[test]
fn keys_can_cover_only_a_matching_miss() {
    let ordinary = "5:17-5:21  type  'type' -> (dependent) in=P@5:8\n\
                    5:17-5:21  type  'type' -> A::type@7:18 spec=P<A>@5:8\n";
    let off = format!("spec-miss  5:17 spec=P@5:8 frame=discarded-no-key\n{ordinary}");
    let row = "5:17-5:21  type  'type' -> A::type@7:18 key=partial:P@5:8<A, void>\n";
    let on = format!("{ordinary}{row}");
    assert_eq!(compare_keys_dump(&off, &on), Ok(()));

    let negative = row.trim_end().replace("A::type@7:18", "(unresolved)") + " failed\n";
    assert_eq!(compare_keys_dump(&off, &format!("{ordinary}{negative}")), Ok(()));
    let failed_alias = format!(
        "{ordinary}{}keys  key=alias:En@5:8<false> rows=1 unaccounted=0 failed\n",
        negative.replace("key=partial:P@5:8<A, void>", "key=alias:En@5:8<false>")
    );
    assert_eq!(compare_keys_dump(&off, &failed_alias), Ok(()));
    let failed_default = format!(
        "{ordinary}{}keys  key=default:W@5:8<A>#1 rows=1 unaccounted=0 failed\n",
        negative.replace("key=partial:P@5:8<A, void>", "key=default:W@5:8<A>#1")
    );
    assert_eq!(compare_keys_dump(&off, &failed_default), Ok(()));
    let member_off = off.replace("P@5:8", "Owner::P@5:8");
    let member_on = format!("{ordinary}{negative}")
        .replace("in=P@5:8", "in=Owner::P@5:8")
        .replace("partial:P@5:8", "partial:Owner<A>::P@5:8");
    assert_eq!(compare_keys_dump(&member_off, &member_on), Ok(()));
    assert!(compare_keys_dump(&member_off, &member_on.replace("Owner<A>", "Other<A>")).is_err());

    for unrelated in [
        row.replace("5:17-5:21", "5:16-5:20"),
        row.replace("partial:P@5:8", "partial:P@5:9"),
        row.replace("A::type@7:18", "(dependent)"),
        row.replace("A::type@7:18", "(unresolved)"),
        negative.replace("key=partial:", "key=alias:"),
        negative.replace("P@5:8", "P@5:9"),
        "keys  key=partial:P@5:8<A, void> rows=0\n".to_owned(),
    ] {
        assert!(compare_keys_dump(&off, &format!("{ordinary}{unrelated}")).is_err());
    }
    let changed = on.replace("spec=P<A>@5:8", "spec=P<B>@5:8");
    assert!(compare_keys_dump(&off, &changed).is_err());
    assert!(compare_keys_dump(ordinary, &off).is_err());

    let at_head = format!("spec-miss  5:8 spec=P@5:8 frame=keyless-frame\n{ordinary}");
    let accounted = "keys  key=partial:P@5:8<A, void> unaccounted-misses=1\n";
    assert_eq!(compare_keys_dump(&at_head, &format!("{ordinary}{accounted}")), Ok(()));
    assert!(compare_keys_dump(&off, &format!("{ordinary}{accounted}")).is_err());
    for unrelated in [
        accounted.replace("P@5:8", "P@5:9"),
        accounted.replace("P@5:8", "Q@5:8"),
        accounted.replace("key=partial:", "key=alias:"),
        accounted.replace("misses=1", "misses=0"),
    ] {
        assert!(compare_keys_dump(&at_head, &format!("{ordinary}{unrelated}")).is_err());
    }
    // WP-5613: a member partial's miss is on a key that names the outer
    // arguments too. No other key accounts for it.
    let member_off = at_head.replace("P@5:8", "Owner::P@5:8");
    let member_on = format!("{ordinary}{accounted}")
        .replace("in=P@5:8", "in=Owner::P@5:8")
        .replace("partial:P@5:8", "partial:Owner<B<A>>::P@5:8");
    assert_eq!(compare_keys_dump(&member_off, &member_on), Ok(()));
    for unrelated in [
        member_on.replace("Owner<B<A>>::P", "Other<B<A>>::P"),
        member_on.replace("Owner<B<A>>::P", "Owner<B<A>>::Q"),
        member_on.replace("Owner<B<A>>::P@5:8", "Owner<B<A>>::P@5:9"),
        member_on.replace("Owner<B<A>>::P@5:8", "R@6:8<Owner<B<A>>::P@5:8<A, void>>"),
        member_on.replace("misses=1", "misses=0"),
    ] {
        assert!(compare_keys_dump(&member_off, &unrelated).is_err(), "{unrelated}");
    }

    // WP-4979: a failed deduction key accounts for a still-dependent carry
    // with a `(dependent)` row when the same key records the bound lookup at
    // the carry's qualifier (`q=`).
    let carry_off = "spec-miss  9:92 spec=du@9:33 frame=discarded-no-key\n\
                     9:92-9:96  type  'type' -> (dependent) q=9:66 in=(anonymous)@9:99\n";
    let key = "key=deduce:du(T &&) -> int template<U, T><int, int>#signature/e1";
    let carry = format!("9:92-9:96  type  'type' -> (dependent) {key} failed\n");
    let bound = format!("9:66-9:68  nns  'In' -> P<int>::In@5:29 {key} failed\n");
    let failure = format!("9:81-9:89  type  'iterator' -> (unresolved) {key} failed\n");
    let summary = format!("keys  {key} rows=3 unaccounted=0 failed\n");
    let carry_on = |rows: &str| {
        format!("9:92-9:96  type  'type' -> (dependent) q=9:66 in=(anonymous)@9:99\n{rows}")
    };
    assert_eq!(
        compare_keys_dump(carry_off, &carry_on(&format!("{carry}{bound}{failure}{summary}"))),
        Ok(())
    );
    let unbound = bound.replace("P<int>::In@5:29", "(dependent)");
    for unrelated in [
        format!("{carry}{failure}{summary}"),
        format!("{carry}{unbound}{failure}{summary}"),
        format!("{carry}{}{failure}{summary}", bound.replace("P<int>::In@5:29", "(unresolved)")),
        format!("{carry}{}{failure}{summary}", bound.replace("#signature/e1", "#signature/e2")),
        format!("{carry}{}{failure}{summary}", bound.replace("9:66-9:68", "9:51-9:52")),
        format!("{carry}{bound}{failure}"),
        format!("{}{bound}{failure}{summary}", carry.replace(" failed", "")),
    ] {
        assert!(compare_keys_dump(carry_off, &carry_on(&unrelated)).is_err(), "{unrelated}");
    }
    // A miss that is not a still-dependent carry is not covered this way.
    for off_row in [
        "9:92-9:96  type  'type' -> (dependent) in=(anonymous)@9:99\n",
        "9:92-9:96  type  'type' -> (unresolved) q=9:66 in=(anonymous)@9:99\n",
    ] {
        let off = format!("spec-miss  9:92 spec=du@9:33 frame=discarded-no-key\n{off_row}");
        let on = format!("{off_row}{carry}{bound}{failure}{summary}");
        assert!(compare_keys_dump(&off, &on).is_err(), "{off_row}");
    }
}

/// The rule of [`compare_keys_dump`] on the compiler's own dumps (spec/ast.md
/// §18.14.8): one reflected name that fails in a requirement, and two, each in
/// a requirement of its own. The key has a row for each (WP-5560) and one miss
/// for the value of the requires-expressions, so the rule accepts both.
#[test]
fn a_failed_key_has_a_row_for_each_reflected_name_that_fails() {
    let dir = scratch("keys-count-once");
    let program = |bound: &str| {
        format!(
            "struct S {{ int size; }};\n\
             template <class T, class = void> struct P {{ static constexpr int v = 0; }};\n\
             template <class T> struct P<T, decltype((void)sizeof(int[{bound}]))> {{}};\n\
             static_assert(P<int>::v == 0);\n"
        )
    };
    let one = program("requires { ^^T::size; } ? 1 : -1");
    let two = program("requires { ^^T::size; } ? 1 : requires { ^^T::nope; } ? 1 : -1");
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (src, misses) in [(&one, 1), (&two, 2)] {
            std::fs::write(dir.join("a.cpp"), src).unwrap();
            let dump = |keys: &str| {
                let std = ["-std=c++26", "-freflection", level, "-fsyntax-only"];
                let o =
                    kiln(&dir, &[&std[..], &["-fkiln-dump-written-refs", keys, "a.cpp"]].concat());
                assert_eq!(o.code, 0, "{level}:\n{}", o.stderr);
                o.stdout
            };
            let (off, on) = (dump("-fkiln-written-refs"), dump("-fkiln-written-ref-keys"));
            let lines = |dump: &str| dump.lines().filter(|l| l.starts_with("spec-miss  ")).count();
            assert_eq!((lines(&off), lines(&on)), (misses, 0), "{level}:\n{off}\n{on}");
            assert_eq!(failed_key_misses(&on, "P@3:27"), 1, "{level}:\n{on}");
            assert_eq!(on.matches(" -> (unresolved) key=partial:P@3:27<").count(), misses);
            assert_eq!(compare_keys_dump(&off, &on), Ok(()), "{level}");
        }
    }
}

/// WP-4794 (spec/ast.md §18.9.4, §18.14.8): turning keys on may promote a
/// `SpecMiss::frame` class in exactly two directions (`keyless-frame ->
/// instantiation` and `discarded-no-key -> committed-repeat`) and must reject
/// every demotion and every other cross-class change.
#[test]
fn keys_dump_allows_only_the_two_spec_miss_frame_promotions() {
    const CLASSES: [&str; 5] =
        ["instantiation", "unknown", "keyless-frame", "committed-repeat", "discarded-no-key"];
    let ordinary = "9:67-9:68  type  'X' -> (dependent) q=9:64 in=(lambda)::operator()@9:34\n";
    let covering_row = "9:67-9:68  type  'X' -> S::X@8:19 key=partial:k@9:23<S>\n";
    for off_frame in CLASSES {
        let off = format!("spec-miss  9:67 spec=k@9:23 frame={off_frame}\n{ordinary}");
        for on_frame in CLASSES {
            let on = format!("spec-miss  9:67 spec=k@9:23 frame={on_frame}\n{ordinary}");
            let allowed = off_frame == on_frame
                || matches!(
                    (off_frame, on_frame),
                    ("keyless-frame", "instantiation") | ("discarded-no-key", "committed-repeat")
                );
            assert_eq!(
                compare_keys_dump(&off, &on).is_ok(),
                allowed,
                "transition {off_frame} -> {on_frame}: expected allowed={allowed}"
            );
            // Even when a matching keyed row exists in `on`, a disallowed
            // class change on a surviving `spec-miss` line must still fail.
            if !allowed {
                let on_with_key = format!("{on}{covering_row}");
                assert!(
                    compare_keys_dump(&off, &on_with_key).is_err(),
                    "disallowed transition {off_frame} -> {on_frame} must fail even with keyed row"
                );
            }
        }
    }
    // Same `(at)` with a different `spec` owner must not satisfy promotion.
    let wrong_owner_off = format!("spec-miss  9:67 spec=k@9:23 frame=keyless-frame\n{ordinary}");
    let wrong_owner_on = format!("spec-miss  9:67 spec=other@9:23 frame=instantiation\n{ordinary}");
    assert!(compare_keys_dump(&wrong_owner_off, &wrong_owner_on).is_err());
}

const TEMPLATED: &str = "namespace n { struct S { using t = int; }; }\n\
                         template <class T> using A = typename T::t;\n\
                         template <class T> int f(T x) { return g(x); }\n";
const TEMPLATED_MAIN: &str = "A<n::S> v = 0;\n";

/// spec/ast.md §18.14.5: a snapshot made with the table but without
/// keys, restored by a compile that records keys, is a `PrefixKeys` gap
/// (printed first); one made with keys is none; and a compile that
/// records the table without keys sees no key gap.
#[test]
fn a_prefix_without_keys_is_a_key_gap() {
    let dir = scratch("keys-prefix");
    std::fs::write(dir.join("p.h"), TEMPLATED).unwrap();
    std::fs::write(dir.join("m.cpp"), format!("\n\n\n{TEMPLATED_MAIN}")).unwrap();
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "-include-pch"];
    for (producer, pch) in [
        (&["-fkiln-written-refs"][..], "plain.pch"),
        (&["-fkiln-written-ref-keys"][..], "keys.pch"),
    ] {
        let made = kiln(&dir, &[producer, &["-x", "c++-header", "p.h", "-o", pch]].concat());
        assert_eq!(made.code, 0, "{}", made.stderr);
        let keyed = kiln(&dir, &[&dump[..], &[pch, "-fkiln-written-ref-keys", "m.cpp"]].concat());
        assert_eq!(keyed.code, 0, "{}", keyed.stderr);
        assert!(keyed.stderr.contains("snapshot-timing: restore"), "{}", keyed.stderr);
        let first = keyed.stdout.lines().next().unwrap_or_default();
        if pch == "plain.pch" {
            assert!(first.starts_with("unrecorded  precompiled prefix keys ("), "{}", keyed.stdout);
        } else {
            assert!(!keyed.stdout.contains("unrecorded"), "{}", keyed.stdout);
        }
        let plain = kiln(&dir, &[&dump[..], &[pch, "m.cpp"]].concat());
        assert_eq!(plain.code, 0, "{}", plain.stderr);
        assert!(!plain.stdout.contains("unrecorded"), "{}", plain.stdout);
        assert_eq!(without_key_lines(&keyed.stdout), plain.stdout);
    }
}

/// spec/ast.md §18.14.5, §18.14.10: a snapshot of a prefix with a
/// partial specialization match, made without keys, restored by a
/// compile that records keys: a `PrefixKeys` gap, and the only key is
/// the main file's new match (with its root); the prefix's match, used
/// again, has none. Made with keys, both matches have keys.
#[test]
fn a_prefix_without_keys_has_no_partial_match_keys() {
    let dir = scratch("keys-partial-prefix");
    let header = std::fs::read_to_string(corpus().join("Inputs/subst_partial_pch.h")).unwrap();
    std::fs::write(dir.join("p.h"), header).unwrap();
    std::fs::write(
        dir.join("m.cpp"),
        "bool again = can_swap<sp::S>::value;\nbool anew = can_swap<sp::V>::value;\n",
    )
    .unwrap();
    let key = |dump: &str, of: &str| {
        dump.lines().any(|l| l.starts_with("keys  ") && l.contains(&format!("<sp::{of}, void>")))
    };
    for (producer, pch) in
        [("-fkiln-written-refs", "plain.pch"), ("-fkiln-written-ref-keys", "keys.pch")]
    {
        let made = kiln(&dir, &["-std=c++26", producer, "-x", "c++-header", "p.h", "-o", pch]);
        assert_eq!(made.code, 0, "{}", made.stderr);
        let keyed = kiln(
            &dir,
            &[
                "-std=c++26",
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-fkiln-written-ref-keys",
                "-include-pch",
                pch,
                "m.cpp",
            ],
        );
        assert_eq!(keyed.code, 0, "{}", keyed.stderr);
        let first = keyed.stdout.lines().next().unwrap_or_default();
        let plain = pch == "plain.pch";
        assert_eq!(
            first.starts_with("unrecorded  precompiled prefix keys ("),
            plain,
            "{}",
            keyed.stdout
        );
        assert_eq!(key(&keyed.stdout, "S"), !plain, "{}", keyed.stdout);
        assert!(key(&keyed.stdout, "V"), "{}", keyed.stdout);
        let v_line = keyed
            .stdout
            .lines()
            .find(|l| l.starts_with("keys  ") && l.contains("<sp::V, void> rows="))
            .expect("key line for V");
        if plain {
            assert!(
                v_line.contains("unaccounted=?"),
                "expected unaccounted=? on keys-off prefix: {v_line}"
            );
        } else {
            assert!(
                v_line.contains("unaccounted=0"),
                "expected unaccounted=0 on keys-on prefix: {v_line}"
            );
        }
        assert!(
            keyed.stdout.lines().any(|l| l.contains("<sp::V, void> root[1]=")),
            "{}",
            keyed.stdout
        );
    }
}

/// A committed default key whose pattern region is unavailable must leave
/// its caller's delegation unlinked, including in the completeness census.
#[test]
fn a_member_default_from_a_keys_off_prefix_is_unlinked() {
    let dir = scratch("accountless-default");
    let fixture =
        include_str!("../../../tests/conformance/written_refs/subst-member-delegated-default.cpp");
    let (prefix, source) = fixture.split_once("// A consuming partial match.\n").unwrap();
    std::fs::write(dir.join("defs.h"), prefix).unwrap();
    std::fs::write(dir.join("main.cpp"), source).unwrap();

    let made = kiln(
        &dir,
        &["-std=c++20", "-fkiln-written-refs", "-x", "c++-header", "defs.h", "-o", "defs.pch"],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-written-ref-census",
            "-fkiln-written-ref-keys",
            "-include-pch",
            "defs.pch",
            "main.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(used.stderr.contains("snapshot-timing: restore"), "{}", used.stderr);
    let dump = &used.stdout;
    assert!(dump.starts_with("unrecorded  precompiled prefix keys ("), "{dump}");
    assert!(
        dump.lines().any(|l| l.starts_with("keys  key=default:O<A>::I@")
            && no_cert(l).ends_with("<B>#1 rows=1 unaccounted=?")),
        "{dump}"
    );
    assert!(
        dump.lines().any(|l| l.starts_with("keys  key=partial:P@")
            && no_cert(l).ends_with("<A, void> rows=2 unaccounted=1")),
        "{dump}"
    );
    assert!(dump.contains("unaccounted-delegation=default:O<A>::I@"), "{dump}");
    assert!(
        dump.lines().any(|l| l.starts_with("census kind=default rows=1 complete=0 no_account=1 ")
            && l.contains(" unlinked_alias=1 ")),
        "{dump}"
    );
    assert!(
        dump.lines().any(|l| l
            .starts_with("census kind=partial rows=2 complete=0 no_account=0 unaccounted=1 ")
            && l.contains(" unlinked_default=1 ")),
        "{dump}"
    );
}

/// WP-4636: a prefix can form an accepted specialization before its
/// consumer starts recording substitution keys.
#[test]
fn warm_accepted_deductions_account_for_unrecorded_prefixes() {
    let dir = scratch("accepted-deductions-keys-off");
    let source = include_str!(
        "../../../tests/conformance/written_refs/Inputs/constraint-accepted-dependent-values.h"
    );
    let split = source.find("template<class U> concept Partial").unwrap();
    std::fs::write(dir.join("prefix.h"), &source[..split]).unwrap();
    std::fs::write(dir.join("use.cpp"), &source[split..]).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-std=c++20", compat, "-DPROOF", "-DWARM"];
        for recording in [&[][..], &["-fkiln-written-refs"][..]] {
            let made = kiln(
                &dir,
                &[&base[..], recording, &["-x", "c++-header", "prefix.h", "-o", "prefix.pch"]]
                    .concat(),
            );
            assert_eq!(made.code, 0, "{}", made.stderr);
            let used = kiln(
                &dir,
                &[
                    &base[..],
                    &[
                        "-fsyntax-only",
                        "-fkiln-dump-written-refs",
                        "-fkiln-written-ref-keys",
                        "-include-pch",
                        "prefix.pch",
                        "use.cpp",
                    ],
                ]
                .concat(),
            );
            assert_eq!(used.code, 0, "{}", used.stderr);
            assert!(used.stderr.contains("snapshot-timing: restore"), "{}", used.stderr);
            // `DeducedDefault` also relies on `HasBar<N::X>` through `f`'s
            // default: the deduced default's read delegates to it, the
            // recording `Deduction` scope takes that delegation (WP-5102)
            // and hands it to the holder that ran it when it succeeds
            // (rule K, WP-5068), so it is charged by two unaccounted parts.
            for (name, count) in [
                ("Partial", 1),
                ("DeducedDefault", 2),
                ("EvaluatedDefault", 1),
                ("Explicit", 0),
                ("Stable", 0),
            ] {
                let key = format!("keys  key=sat:{name}@");
                let suffix = format!(" rows=1 unaccounted={count}");
                assert!(
                    used.stdout
                        .lines()
                        .any(|l| l.starts_with(&key) && no_cert(l).ends_with(&suffix)),
                    "{}",
                    used.stdout
                );
            }
        }
    }
}

/// WP-4193: save an unmatched partial specialization and form its first
/// match after restoring the producer's written head occurrences.
#[test]
fn partial_type_occurrences_round_trip_through_pch_and_module_image() {
    let dir = scratch("partial-occurrences-carry");
    let pattern = "\
template<class...> using Void = void;\n\
template<class T, int = sizeof(int), class = void> struct P {};\n\
#define PASS(arg) arg\n\
template<class T> struct P<T, sizeof(typename T::X), Void<PASS(typename T::X)>> {\n\
\x20 using Result = typename T::X;\n\
};\n";
    let use_pattern = "\
struct S { using X = int; };\n\
static_assert(__is_same(P<S>::Result, int));\n";
    // Keep the producer's head and the consumer's use on matching lines
    // in the header and module variants.
    std::fs::write(dir.join("pattern.h"), format!("\n\n{pattern}")).unwrap();
    std::fs::write(dir.join("part.cppm"), format!("export module part;\nexport {{\n{pattern}}}\n"))
        .unwrap();
    std::fs::write(dir.join("direct.cpp"), format!("\n{use_pattern}")).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import part;\n{use_pattern}")).unwrap();

    let compile = |args: &[&str]| {
        let out = kiln(&dir, &[&["-std=c++20", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "{}", out.stderr);
        out
    };
    let keyed_lines = |out: &Out, source: &str| {
        assert!(!out.stdout.lines().any(|l| l.starts_with("spec-miss")), "{}", out.stdout);
        let key = format!("key=partial:P@{source}:6:26<S, 4, void>");
        let lines: Vec<_> = out.stdout.lines().filter(|l| l.contains(&key)).collect();
        for (range, line) in ["6:50-6:51", "6:76-6:77"].into_iter().zip(lines.iter().copied()) {
            let head = format!("{source}:{range}  type  'X' -> S::X@2:18 {key}");
            assert!(line.starts_with(&head), "expected {head}, got {line}");
        }
        assert_eq!(lines.len(), 8, "{}", out.stdout);
        assert_eq!(lines[2], format!("keys  {key} rows=2 unaccounted=0 cert=1"));
        assert!(lines[3].starts_with(&format!("keys  {key} place=")), "{}", lines[3]);
        assert_eq!(lines[4], format!("keys  {key} place=unplaced reason=unrecorded-selection"));
        for (i, root) in ["S", "sizeof(typename S::X)", "Void<typename S::X>"].iter().enumerate() {
            assert_eq!(lines[5 + i], format!("keys  {key} root[{i}]={root}"));
        }
        lines.into_iter().map(|l| l.replace(source, "pattern.h")).collect::<Vec<_>>()
    };

    let direct = compile(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include",
        "pattern.h",
        "direct.cpp",
    ]);
    let expected = keyed_lines(&direct, "pattern.h");

    compile(&["-x", "c++-header", "pattern.h", "-o", "pattern.pch"]);
    let restored = compile(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "pattern.pch",
        "direct.cpp",
    ]);
    assert!(
        restored.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        restored.stderr
    );
    assert_eq!(keyed_lines(&restored, "pattern.h"), expected);

    compile(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "part.cppm",
        "-o",
        "part.pcm",
    ]);
    let imported = compile(&[
        "-fsyntax-only",
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-dump-written-refs",
        "-fmodule-file=part=part.pcm",
        "import.cpp",
    ]);
    assert!(
        imported.stderr.contains("imported 'part' from its declaration image"),
        "{}",
        imported.stderr
    );
    assert_eq!(keyed_lines(&imported, "part.cppm"), expected);
}

/// The arguments after one that trapped an error but returned a result are
/// substituted, so the root of a failed match can have argument slots after a
/// `Failed` one (spec/ast.md §18.14.10, WP-5603). A PCH
/// snapshot and a module's declaration image carry such a key, and the
/// loaded lines are the textual ones.
#[test]
fn a_failed_slot_before_an_argument_slot_survives_a_pch_and_a_module_image() {
    use kiln_pp::bmi;

    let dir = scratch("failed-slot-carry");
    let body = "\
struct Pub { using type = void; };\n\
class Prv { using type = void; };\n\
template <class T> struct Ok { using type = T; };\n\
template <class T, class = void, class = int> struct N {};\n\
template <class T> struct N<T, typename T::type, typename Ok<int>::type> {};\n\
N<Pub> a;\n\
N<Prv> b;\n";
    std::fs::write(dir.join("p.h"), format!("\n\n{body}")).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{body}}}\n")).unwrap();
    std::fs::write(dir.join("plain.cpp"), "int x;\n").unwrap();
    std::fs::write(dir.join("import.cpp"), "import m;\nint x;\n").unwrap();
    let compile = |args: &[&str]| {
        let out = kiln(&dir, &[&["-std=c++20", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "{}", out.stderr);
        out
    };
    let keyed = |out: &Out, file: &str| {
        let mut l: Vec<String> = out
            .stdout
            .lines()
            .filter(|l| l.contains("key="))
            .map(|l| l.replace(&format!("{file}:"), ""))
            .collect();
        l.sort();
        l
    };
    let dump = ["-fsyntax-only", "-v", "-fkiln-dump-written-refs"];

    let plain = keyed(&compile(&[&dump[..], &["-include", "p.h", "plain.cpp"]].concat()), "p.h");
    let roots: Vec<&str> = plain
        .iter()
        .filter(|l| l.contains("<Prv, void, int> root["))
        .map(|l| l.split_once(" root").unwrap().1)
        .collect();
    assert_eq!(roots, ["[0]=Prv", "[1]=failed", "[2]=typename Ok<int>::type"], "{plain:#?}");

    compile(&["-x", "c++-header", "p.h", "-o", "p.pch"]);
    let used = compile(&[&dump[..], &["-include-pch", "p.pch", "plain.cpp"]].concat());
    assert!(used.stderr.contains("snapshot-timing: restore"), "{}", used.stderr);
    assert_eq!(keyed(&used, "p.h"), plain);

    let text = keyed(&compile(&[&dump[..], &["m.cppm"]].concat()), "m.cppm");
    compile(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    let imported = compile(
        &[&dump[..], &["-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "import.cpp"]].concat(),
    );
    assert!(
        imported.stderr.contains("imported 'm' from its declaration image"),
        "{}",
        imported.stderr
    );
    assert_eq!(keyed(&imported, "m.cppm"), text);
    assert!(text.iter().any(|l| l.ends_with("root[1]=failed")), "{text:#?}");

    // An image of version 225 holds the earlier roots: it is refused by its
    // number and the interface is replayed.
    let mut capsule = bmi::read_file(&dir.join("m.pcm")).unwrap();
    let image = capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
    image.bytes[..4].copy_from_slice(&225u32.to_le_bytes());
    std::fs::write(dir.join("v225.pcm"), bmi::write(&capsule)).unwrap();
    let replayed = compile(
        &[&dump[..], &["-fkiln-bmi-image", "-fmodule-file=m=v225.pcm", "import.cpp"]].concat(),
    );
    let note = format!(
        "replayed 'm': its declaration image version is 225, expected {}",
        kiln_sema::MODULE_IMAGE_VERSION
    );
    assert!(replayed.stderr.contains(&note), "{}", replayed.stderr);
    assert!(!replayed.stderr.contains("corrupt"), "{}", replayed.stderr);
    assert_eq!(keyed(&replayed, "m.cppm"), text);
}

/// WP-6375: the argument-list span check (spec/ast.md §18.19 "Verify")
/// compares the lists the unit writes with the names of their own inclusion,
/// not with those a PCH or a declaration image holds at the same bytes of
/// the same header. The restore and the image are asserted. The second header
/// is a class body with a list in a member's base-clause, as in libstdc++'s
/// `ext/pb_ds`.
#[test]
fn argument_list_spans_pass_when_a_header_is_also_in_a_pch_or_an_image() {
    for (name, header) in [
        ("arg-list-spans", "EXPORT template <class T> void NAME(TMPL<typename T::type>);\n"),
        (
            "arg-list-spans-class",
            "EXPORT template <class T> struct NAME {\n\
             struct entry : public TMPL<typename T::type> {};\nentry *p;\n};\n",
        ),
    ] {
        argument_list_spans_pass_for(name, header);
    }
}

fn argument_list_spans_pass_for(name: &str, header: &str) {
    let dir = scratch(name);
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("g.h", header);
    write(
        "p.h",
        "template <class> struct B;\n#define EXPORT\n#define NAME f\n#define TMPL B\n\
         #include \"g.h\"\n",
    );
    write("u.cpp", "#undef NAME\n#define NAME g\n#include \"g.h\"\n");
    write(
        "m.cppm",
        "export module m;\nexport template <class> struct B;\n#define EXPORT export\n\
         #define NAME f\n#define TMPL B\n#include \"g.h\"\n#undef NAME\n\
         #define NAME h\n#include \"g.h\"\n",
    );
    write(
        "import.cpp",
        "import m;\ntemplate <class> struct C;\n#define EXPORT\n#define NAME g\n\
         #define TMPL C\n#include \"g.h\"\n",
    );
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let compile = |args: &[&str]| {
            let flags = ["-std=c++20", compat, "-fkiln-written-ref-keys"];
            let out = kiln(&dir, &[&flags[..], args].concat());
            assert_eq!(out.code, 0, "{compat} {args:?}: {}", out.stderr);
            out
        };
        let dump = ["-fsyntax-only", "-v", "-fkiln-dump-written-refs"];
        let names =
            |out: &Out| out.stdout.lines().filter(|l| l.contains("'type' -> (dependent)")).count();

        compile(&["-fkiln-pch-snapshot", "-x", "c++-header", "p.h", "-o", "p.pch"]);
        let used = compile(
            &[&dump[..], &["-fkiln-pch-snapshot", "-include-pch", "p.pch", "u.cpp"]].concat(),
        );
        assert!(used.stderr.contains("snapshot-timing: restore"), "{}", used.stderr);
        assert_eq!(names(&used), 2, "{}", used.stdout);

        let image = "-fkiln-bmi-image";
        compile(&[image, "--precompile", "m.cppm", "-o", "m.pcm"]);
        let import = [image, "-fmodule-file=m=m.pcm", "import.cpp"];
        let imported = compile(&[&dump[..], &import].concat());
        assert!(
            imported.stderr.contains("imported 'm' from its declaration image"),
            "{}",
            imported.stderr
        );
        assert_eq!(names(&imported), 3, "{}", imported.stdout);
    }
}

/// spec/ast.md §18.14.5: a module unit compiled with the table but
/// without keys, imported from its image by a compile that records keys,
/// is a `ModuleKeys` gap; one compiled with keys is none, and its names
/// are merged as without keys.
#[test]
fn a_module_compiled_without_keys_is_a_key_gap() {
    let dir = scratch("keys-module");
    std::fs::write(dir.join("rm.cppm"), MODULE).unwrap();
    std::fs::write(dir.join("use.cpp"), IMPORTER).unwrap();
    for (flag, pcm) in
        [("-fkiln-written-refs", "plain.pcm"), ("-fkiln-written-ref-keys", "keys.pcm")]
    {
        let made = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-bmi-image",
                "--precompile",
                flag,
                "-x",
                "c++-module",
                "rm.cppm",
                "-o",
                pcm,
            ],
        );
        assert_eq!(made.code, 0, "{}", made.stderr);
        let file = format!("-fmodule-file=rm={pcm}");
        let used = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-v",
                "-fkiln-bmi-image",
                "-fkiln-dump-written-refs",
                "-fkiln-written-ref-keys",
                &file,
                "use.cpp",
            ],
        );
        assert_eq!(used.code, 0, "{}", used.stderr);
        assert!(
            used.stderr.contains("imported 'rm' from its declaration image"),
            "{}",
            used.stderr
        );
        let first = used.stdout.lines().next().unwrap_or_default();
        if pcm == "plain.pcm" {
            assert!(first.starts_with("unrecorded  module rm keys (rm.cppm, "), "{}", used.stdout);
        } else {
            assert!(first.starts_with("rm.cppm:3:"), "{}", used.stdout);
        }
        assert!(used.stdout.contains("2:18-2:20  nns  'rm' -> rm@rm.cppm:2:18"), "{}", used.stdout);
    }
}

/// WP-4530: the caller accounts for a cached partial selection, including
/// one restored from an artifact compiled without recording.
#[test]
fn cached_partial_selection_is_accounted_after_restore() {
    let dir = scratch("cached-partial-selection");
    let header = "\
struct X { using s = int; };
template<class T, class, class> struct Probe { static constexpr int n = 0; };
template<class T> struct Probe<T, typename T::s, typename T::type> { static constexpr int n = 1; };
inline constexpr int warm = Probe<X, int, int>::n;
";
    let consumer = "\
template<class T> concept First = Probe<T, int, int>::n != 0;
template<class T> concept Second = Probe<T, int, int>::n != 0;
static_assert(!First<X> && !Second<X>);
";
    std::fs::write(dir.join("warm.h"), header).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("warm.cppm"), format!("export module warm;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import warm;\n{consumer}")).unwrap();

    let check = |o: Out, receipt: &str, where_written: &str, recorded: bool| {
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(o.stderr.contains(receipt), "{}", o.stderr);
        assert!(!o.stdout.lines().any(|l| l.starts_with("spec-miss  ")), "{}", o.stdout);
        let attempt = format!("partial:Probe@{where_written}<X, int, int>");
        assert_eq!(
            o.stdout.contains(&format!("keys  key={attempt} rows=2 unaccounted=0 failed")),
            recorded,
            "{}",
            o.stdout
        );
        for concept in ["First", "Second"] {
            let key = format!("keys  key=sat:{concept}@");
            let account = if recorded {
                format!(" delegation={attempt}")
            } else {
                " unaccounted-misses=1".to_owned()
            };
            assert!(
                o.stdout.lines().any(|l| l.starts_with(&key) && no_cert(l).ends_with(&account)),
                "{}",
                o.stdout
            );
        }
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
    for recording in [&[][..], &[keys]] {
        let recorded = !recording.is_empty();
        let pch = [std, "-x", "c++-header", "warm.h", "-o", "warm.pch"];
        let made = kiln(&dir, &[recording, &pch].concat());
        assert_eq!(made.code, 0, "{}", made.stderr);
        check(
            kiln(&dir, &[&dump[..], &["-include-pch", "warm.pch", "use.cpp"]].concat()),
            "snapshot matches; restoring it",
            "warm.h:3:26",
            recorded,
        );

        let image = "-fkiln-bmi-image";
        let bmi = [std, image, "--precompile", "warm.cppm", "-o", "warm.pcm"];
        let made = kiln(&dir, &[recording, &bmi].concat());
        assert_eq!(made.code, 0, "{}", made.stderr);
        check(
            kiln(
                &dir,
                &[&dump[..], &[image, "-fmodule-file=warm=warm.pcm", "import.cpp"]].concat(),
            ),
            "imported 'warm' from its declaration image",
            "warm.cppm:5:26",
            recorded,
        );
    }
}

/// WP-4670 PR3: failed `Alias` and `DefaultArg` keys, along with a parent
/// partial's `fail=child` link, round-trip cleanly through PCH snapshots and
/// native BMI images.
#[test]
fn failed_alias_and_default_round_trip_through_pch_and_image() {
    let dir = scratch("failed-alias-default-carry");
    let header = "\
template<class...> using void_t = void;
template<class T> using AliasT = typename T::missing;
struct Empty {};
template<class T, class = void> struct ByAlias { static constexpr int v = 0; };
template<class T> struct ByAlias<T, void_t<AliasT<T>>> { static constexpr int v = 1; };
template<class T, class U = typename T::missing> struct W { using type = U; };
template<class T, class = void> struct ByDef { static constexpr int v = 0; };
template<class T> struct ByDef<T, void_t<W<T>>> { static constexpr int v = 1; };
inline constexpr int alias_v = ByAlias<Empty>::v;
inline constexpr int def_v = ByDef<Empty>::v;
";
    let consumer = "static_assert(alias_v == 0 && def_v == 0);\nint consumer() { return ByAlias<Empty>::v + ByDef<Empty>::v; }\n";
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();

    let check = |o: Out, receipt: &str| {
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(o.stderr.contains(receipt), "{}", o.stderr);
        assert!(!o.stdout.lines().any(|l| l.starts_with("spec-miss  ")), "{}", o.stdout);
        assert!(
            o.stdout.lines().any(|l| l.starts_with("keys  key=alias:AliasT@")
                && no_cert(l).ends_with("<Empty> rows=1 unaccounted=0 failed")),
            "{}",
            o.stdout
        );
        assert!(
            o.stdout.lines().any(|l| l.starts_with("keys  key=partial:ByAlias@")
                && l.contains(" fail=child child=alias:AliasT@")),
            "{}",
            o.stdout
        );
        assert!(
            o.stdout.lines().any(|l| l.starts_with("keys  key=default:W@")
                && no_cert(l).ends_with("<Empty>#1 rows=1 unaccounted=0 failed")),
            "{}",
            o.stdout
        );
        assert!(
            o.stdout.lines().any(|l| l.starts_with("keys  key=partial:ByDef@")
                && l.contains(" fail=child child=default:W@")),
            "{}",
            o.stdout
        );
    };

    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
    let pch = kiln(&dir, &[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    check(
        kiln(&dir, &[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()),
        "snapshot matches; restoring it",
    );

    let image = "-fkiln-bmi-image";
    let bmi = kiln(&dir, &[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    check(
        kiln(&dir, &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()),
        "imported 'm' from its declaration image",
    );
}

/// spec/ast.md §18.16.1, §18.16.5 (WP-4730): complete route sets on failed
/// unqualified/ADL call and operator lookup rows inside substitution keys
/// survive both PCH snapshot restore and BMI declaration-image import.
#[test]
fn failed_lookup_routes_round_trip_through_pch_and_image() {
    let dir = scratch("failed-lookup-routes-carry");
    let header = "\
namespace empty_ns { struct Empty {}; }\n\
namespace legacy {\n\
struct S {};\n\
int pick(double);\n\
int operator+(S, int);\n\
}\n\
int ord_only(int);\n\
int pick(int);\n\
template<class T> T* ptr();\n\
template<class T> T val();\n\
template<class...> using V = void;\n\
template<class T> using R0 = decltype(resolve(ptr<T>()));\n\
template<class T> using R1 = decltype(ord_only(ptr<T>()));\n\
template<class T> using R2 = decltype(pick(ptr<T>()));\n\
template<class T> using Add = decltype(val<T>() + val<T>());\n\
template<class T, class = void> struct H0 { static constexpr int v = 0; };\n\
template<class T> struct H0<T, V<R0<T>>> { static constexpr int v = 1; };\n\
template<class T, class = void> struct H1 { static constexpr int v = 0; };\n\
template<class T> struct H1<T, V<R1<T>>> { static constexpr int v = 1; };\n\
template<class T, class = void> struct H2 { static constexpr int v = 0; };\n\
template<class T> struct H2<T, V<R2<T>>> { static constexpr int v = 1; };\n\
template<class T, class = void> struct HAdd { static constexpr int v = 0; };\n\
template<class T> struct HAdd<T, V<Add<T>>> { static constexpr int v = 1; };\n\
inline constexpr int r0_v = H0<empty_ns::Empty>::v;\n\
inline constexpr int r1_v = H1<legacy::S>::v;\n\
inline constexpr int r2_v = H2<legacy::S>::v;\n\
inline constexpr int add0_v = HAdd<empty_ns::Empty>::v;\n\
inline constexpr int add1_v = HAdd<legacy::S>::v;\n\
";
    let consumer = "\
static_assert(r0_v == 0 && r1_v == 0 && r2_v == 0 && add0_v == 0 && add1_v == 0);\n\
int consumer() { return r0_v + r1_v + r2_v + add0_v + add1_v; }\n\
";
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();

    let check = |o: Out, receipt: Option<&str>| {
        assert_eq!(o.code, 0, "{}", o.stderr);
        if let Some(receipt) = receipt {
            assert!(o.stderr.contains(receipt), "{}", o.stderr);
        }
        for parts in [
            &["expr  'resolve' -> (unresolved) key=alias:R0@", "routes=none failed"][..],
            &[
                "expr  'ord_only' -> (unresolved) key=alias:R1@",
                "routes=ord(::->ord_only@",
                " failed",
            ],
            &[
                "expr  'pick' -> (unresolved) key=alias:R2@",
                "routes=ord(::->pick@",
                ",adl-ns(legacy@",
                " failed",
            ],
            &[
                "operator  '+' -> (unresolved) key=alias:Add@",
                "<empty_ns::Empty>",
                "routes=none failed",
            ],
            &[
                "operator  '+' -> (unresolved) key=alias:Add@",
                "<legacy::S>",
                "routes=adl-ns(legacy@",
                " failed",
            ],
        ] {
            assert!(
                o.stdout.lines().any(|l| parts.iter().all(|p| l.contains(p))),
                "missing {:?} in:\n{}",
                parts,
                o.stdout
            );
        }
        o.stdout
    };

    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
    let pch = kiln(&dir, &[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let _ = check(
        kiln(&dir, &[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()),
        Some("snapshot matches; restoring it"),
    );

    let image = "-fkiln-bmi-image";
    let bmi = kiln(&dir, &[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    let via_image = check(
        kiln(&dir, &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()),
        None,
    );
    let via_replay =
        check(kiln(&dir, &[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()), None);
    assert_eq!(via_image, via_replay);
}

/// The nested-attempt shape of `nested-attempt-made-by.cpp`: a failed
/// deduction substitutes a detector alias, whose partial-specialization
/// match substitutes another alias.
const NESTED_ATTEMPT_HEADER: &str = "\
namespace s {
template <class T, T v> struct constant { static constexpr T value = v; };
template <class...> using void_t = void;
template <bool, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> T &&declval();
}
namespace lib {
template <class, template <class...> class Op, class... Args> struct detector {
  using value_t = s::constant<bool, false>;
};
template <template <class...> class Op, class... Args>
struct detector<s::void_t<Op<Args...>>, Op, Args...> {
  using value_t = s::constant<bool, true>;
};
template <template <class...> class Op, class... Args>
using is_detected = typename detector<void, Op, Args...>::value_t;
template <class T> using has_f_t = decltype(s::declval<T>().f());
template <class T> s::enable_if_t<is_detected<has_f_t, T>::value, int> h(const T &) { return 1; }
template <class T> s::enable_if_t<!is_detected<has_f_t, T>::value, int> k(const T &) { return 3; }
inline int h(int) { return 2; }
inline int use() { return h(3) + k(4); }
}
";

/// The nested-attempt lines of a keys dump: every `place=subst:` link and
/// every `made=` row, sorted, with the `file:` prefix of positions in
/// `file` removed.
fn nested_attempt_lines(dump: &str, file: &str) -> Vec<String> {
    let mut lines: Vec<String> = dump
        .lines()
        .filter(|l| {
            l.starts_with("keys  ") && (l.contains(" place=subst:") || l.contains(" made="))
        })
        .map(|l| l.replace(&format!("{file}:"), ""))
        .collect();
    lines.sort();
    lines
}

/// spec/ast.md §18.14.12 (WP-5087): the chain of `Subst` places from each
/// nested key to the failed deduction at the call, and the made-by links of
/// the alias templates' rows, are the same through a PCH snapshot and a PCH
/// replay as through `-include`.
#[test]
fn nested_attempt_links_round_trip_through_pch() {
    let dir = scratch("nested-attempt-made-by-pch");
    std::fs::write(dir.join("h.h"), NESTED_ATTEMPT_HEADER).unwrap();
    std::fs::write(dir.join("use.cpp"), "int main() { return lib::use() == 5 ? 0 : 1; }\n")
        .unwrap();
    let flags = ["-std=c++20", "-fclang-compat=19", "-fkiln-written-ref-keys"];
    let dump: Vec<&str> =
        [&flags[..], &["-fsyntax-only", "-fkiln-dump-written-refs", "-v"]].concat();
    let run = |extra: &[&str]| {
        let o = kiln(&dir, &[&dump[..], extra].concat());
        assert_eq!(o.code, 0, "{}", o.stderr);
        o
    };

    let included = run(&["-include", "h.h", "use.cpp"]);
    let want = nested_attempt_lines(&included.stdout, "h.h");
    // The chain, ending at the call, and the rows the aliases made.
    let has = |key: &str, rest: &str| {
        want.iter().any(|l| l.starts_with(&format!("keys  key={key}")) && l.contains(rest))
    };
    assert!(has("alias:lib::has_f_t@", " place=subst:partial:lib::detector@"), "{want:#?}");
    assert!(has("partial:lib::detector@", " place=subst:alias:lib::is_detected@"), "{want:#?}");
    assert!(has("alias:lib::is_detected@", " place=subst:deduce:lib::h("), "{want:#?}");
    assert!(has("alias:s::enable_if_t@", "<false, int> place=subst:deduce:lib::h("), "{want:#?}");
    assert!(has("alias:lib::has_f_t@", " made=spec:"), "{want:#?}");
    assert!(has("alias:lib::is_detected@", " made=spec:"), "{want:#?}");

    let pch = kiln(&dir, &[&flags[..], &["-x", "c++-header", "h.h", "-o", "h.pch"]].concat());
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let snap = run(&["-include-pch", "h.pch", "use.cpp"]);
    assert!(snap.stderr.contains("snapshot matches; restoring it"), "{}", snap.stderr);
    assert_eq!(nested_attempt_lines(&snap.stdout, "h.h"), want, "PCH snapshot");
    let replay = run(&["-fno-kiln-pch-snapshot", "-include-pch", "h.pch", "use.cpp"]);
    assert_eq!(nested_attempt_lines(&replay.stdout, "h.h"), want, "PCH replay");
}

/// spec/ast.md §18.14.12, spec/modules.md (WP-5087): through a module
/// declaration image the made-by links are those of the textual compile,
/// and every `Subst` link the image keeps is one the textual compile has. A
/// failed alias key the image leaves out (`when_f<int>`, whose row is
/// unresolved) takes its `Subst` links with it: the nested key it enclosed
/// (`is_detected<...>`) is then `parent-omitted` (fails closed) instead of
/// silently losing that place.
#[test]
fn nested_attempt_links_round_trip_through_module_image() {
    let dir = scratch("nested-attempt-made-by-module");
    // The image refuses a dependent call in an alias and a dependent
    // `::value` in a signature, so this shape detects a member type and
    // selects through class templates.
    let header = NESTED_ATTEMPT_HEADER
        .replace("decltype(s::declval<T>().f())", "typename T::f_type")
        .replace(
            "template <class T> s::enable_if_t<is_detected<has_f_t, T>::value, int> h(",
            "template <class B> struct when {};\n\
             template <> struct when<s::constant<bool, true>> { using type = int; };\n\
             template <class B> struct unless {};\n\
             template <> struct unless<s::constant<bool, false>> { using type = int; };\n\
             template <class T> using when_f = typename when<is_detected<has_f_t, T>>::type;\n\
             template <class T> using unless_f = typename unless<is_detected<has_f_t, T>>::type;\n\
             template <class T> when_f<T> h(",
        )
        .replace(
            "template <class T> s::enable_if_t<!is_detected<has_f_t, T>::value, int> k(",
            "template <class T> unless_f<T> k(",
        );
    assert!(header.contains("unless_f<T> k("), "{header}");
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(
        dir.join("import.cpp"),
        "import m;\nint main() { return lib::use() == 5 ? 0 : 1; }\n",
    )
    .unwrap();
    let flags = ["-std=c++20", "-fclang-compat=19", "-fkiln-written-ref-keys"];
    let dump: Vec<&str> =
        [&flags[..], &["-fsyntax-only", "-fkiln-dump-written-refs", "-v"]].concat();
    let run = |extra: &[&str]| {
        let o = kiln(&dir, &[&dump[..], extra].concat());
        assert_eq!(o.code, 0, "{}", o.stderr);
        o
    };

    let textual = run(&["m.cppm"]);
    let want = nested_attempt_lines(&textual.stdout, "m.cppm");
    assert!(
        want.iter().any(|l| l.starts_with("keys  key=alias:lib::when_f@")
            && l.contains(" place=subst:deduce:lib::h(")),
        "{want:#?}"
    );
    let image = "-fkiln-bmi-image";
    let bmi = kiln(&dir, &[&flags[..], &[image, "--precompile", "m.cppm", "-o", "m.pcm"]].concat());
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    let imported = run(&[image, "-fmodule-file=m=m.pcm", "import.cpp"]);
    assert!(
        imported.stderr.contains("imported 'm' from its declaration image"),
        "{}",
        imported.stderr
    );
    let got = nested_attempt_lines(&imported.stdout, "m.cppm");
    let made = |lines: &[String]| -> Vec<String> {
        lines.iter().filter(|l| l.contains(" made=")).cloned().collect()
    };
    assert_eq!(made(&got), made(&want), "made-by through the image");
    assert!(got.iter().all(|l| want.contains(l)), "{got:#?}\n{want:#?}");
    // Each link the image dropped belongs to a key that did not import or
    // that now fails closed.
    let header_of = |l: &str| l.split_once(" place=").map(|(k, _)| k.to_owned()).unwrap();
    let key_lines: Vec<String> = imported
        .stdout
        .lines()
        .filter(|l| l.starts_with("keys  key="))
        .map(|l| l.replace("m.cppm:", ""))
        .collect();
    let mut omitted = 0;
    for l in want.iter().filter(|l| l.contains(" place=subst:") && !got.contains(l)) {
        let key = header_of(l);
        let present = key_lines.iter().any(|k| k.starts_with(&format!("{key} ")));
        if present {
            assert!(
                key_lines.contains(&format!("{key} place=unplaced reason=parent-omitted")),
                "{key} lost a place without failing closed:\n{}",
                imported.stdout
            );
            omitted += 1;
        }
    }
    // The image carries every key of this shape, failed ones included, so
    // no link is dropped; `parent-omitted` itself is pinned by the image's
    // writer and reader test (`a_key_whose_parent_is_left_out_imports_with_
    // parent_omitted`).
    assert_eq!(omitted, 0, "{}", imported.stdout);
    let places = |lines: &[String]| -> Vec<String> {
        lines.iter().filter(|l| l.contains(" place=")).cloned().collect()
    };
    assert_eq!(places(&got), places(&want), "nested places through the image");
}

/// `text` with the line of every `<line>:<col>` position moved by `by`.
fn shift_positions(text: &str, by: i64) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        let starts = b[i].is_ascii_digit()
            && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'));
        if starts {
            let mut j = i;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < b.len() && b[j] == b':' && b[j + 1].is_ascii_digit() {
                let line: i64 = text[i..j].parse().unwrap();
                write!(out, "{}", line + by).unwrap();
                i = j;
                continue;
            }
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

/// spec/ast.md §18.14.12 (WP-5087): the nested-attempt records compare
/// equal before and after an edit that renames the detector class
/// template (after the rename map) or moves the code down two lines (after
/// the line map): the links print headers and positions, never internal
/// ids or commit order.
#[test]
fn nested_attempt_links_survive_rename_and_relocate() {
    let dir = scratch("nested-attempt-made-by-edits");
    let main = "int main() { return lib::use() == 5 ? 0 : 1; }\n";
    // Same-length name, so no column moves.
    let renamed = NESTED_ATTEMPT_HEADER.replace("detector", "finder_t");
    std::fs::write(dir.join("pre.cpp"), format!("{NESTED_ATTEMPT_HEADER}{main}")).unwrap();
    std::fs::write(dir.join("rename.cpp"), format!("{renamed}{main}")).unwrap();
    std::fs::write(dir.join("relocate.cpp"), format!("\n\n{NESTED_ATTEMPT_HEADER}{main}")).unwrap();
    let lines = |file: &str| {
        let o = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fclang-compat=19",
                "-fkiln-written-ref-keys",
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                file,
            ],
        );
        assert_eq!(o.code, 0, "{}", o.stderr);
        nested_attempt_lines(&o.stdout, file)
    };
    let pre = lines("pre.cpp");
    assert!(pre.iter().any(|l| l.contains("detector")), "{pre:#?}");
    assert!(pre.iter().any(|l| l.contains(" made=")), "{pre:#?}");
    let mut rename: Vec<String> =
        lines("rename.cpp").iter().map(|l| l.replace("finder_t", "detector")).collect();
    rename.sort();
    assert_eq!(rename, pre, "rename");
    let mut relocate: Vec<String> =
        lines("relocate.cpp").iter().map(|l| shift_positions(l, -2)).collect();
    relocate.sort();
    assert_eq!(relocate, pre, "relocate");
}

/// The uses of each [`made_by_sets_do_not_depend_on_use_order`] case: a
/// shared head, then two uses compiled in both orders.
const USE_ORDER_CASES: [(&str, &str, [&str; 2]); 3] = [
    (
        "constrained alias through deduction and by name",
        "namespace n { struct Other { struct X { char m; }; }; }
template <class T> struct G3 { G3(T) {} };
template <class T> requires requires { typename T::X; }
using GA3 = G3<T>;
",
        ["GA3 deduced{n::Other{}};", "GA3<n::Other> named{n::Other{}};"],
    ),
    (
        "alias type-id through deduction and by name",
        "namespace n { struct Other { struct X { char m; }; }; }
template <class...> using void_t = void;
template <class U, class T> struct G4 { G4(T) {} };
template <class T> using GA4 = G4<void_t<typename T::X>, T>;
",
        ["GA4 deduced{n::Other{}};", "GA4<n::Other> named{n::Other{}};"],
    ),
    (
        "constraint reached directly and through another alias",
        "struct HasTag { using tag = int; };
template <class T> requires requires { typename T::tag; } using Tagged = typename T::tag;
template <class T> using WrapTagged = Tagged<T>;
template <class T> concept HasTagged = requires { typename Tagged<T>; };
template <class T> concept HasWrapTagged = requires { typename WrapTagged<T>; };
",
        ["static_assert(HasTagged<HasTag>);", "static_assert(HasWrapTagged<HasTag>);"],
    ),
];

/// spec/ast.md §18.14.12 (WP-5087): a made-by set does not depend on which
/// use substitutes first. A later use is served from a cache (an alias
/// type-id, a satisfaction or an atom memo); the rows it replays are
/// template-keyed and made by the hit's key, as a recording run would make
/// them. In both orders the `made=` lines and the operand-row census are the
/// same, with at least one made row and none unattributed, and the verifier
/// finds nothing.
#[test]
fn made_by_sets_do_not_depend_on_use_order() {
    let dir = scratch("made-by-use-order");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (name, head, uses) in USE_ORDER_CASES {
            let mut got = Vec::new();
            for (a, b) in [(0, 1), (1, 0)] {
                std::fs::write(dir.join("t.cpp"), format!("{head}{}\n{}\n", uses[a], uses[b]))
                    .unwrap();
                let o = Command::new(kilnpp())
                    .args(["-std=c++20", compat, "-fkiln-written-ref-keys", "-fsyntax-only"])
                    .args(["-fkiln-dump-written-refs", "-fkiln-dump-written-ref-census", "t.cpp"])
                    .current_dir(&dir)
                    .env("KILN_VERIFY_WRITTEN_REFS", "1")
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                let stderr = String::from_utf8_lossy(&o.stderr);
                assert!(o.status.success(), "{name} {compat} order {a}{b}:\n{stderr}");
                let stdout = String::from_utf8_lossy(&o.stdout);
                let mut lines: Vec<String> = stdout
                    .lines()
                    .filter(|l| {
                        (l.starts_with("keys  ") && l.contains(" made="))
                            || l.starts_with("census-operand-rows ")
                    })
                    .map(str::to_owned)
                    .collect();
                lines.sort();
                got.push(lines);
            }
            assert_eq!(got[0], got[1], "{name} {compat}");
            assert!(got[0].iter().any(|l| l.contains(" made=spec:")), "{name} {compat}: {got:#?}");
            assert!(
                got[0].iter().any(|l| l.starts_with("census-operand-rows ")
                    && l.ends_with(" unattributed=0")
                    && !l.contains(" made=0 ")),
                "{name} {compat}: {got:#?}"
            );
        }
    }
}

/// WP-4670 PR4: `Failed` and `Rejected` `Deduction` attempt keys, their
/// failure points, and caller delegations round-trip through both PCH
/// snapshots and BMI declaration images.
#[test]
fn deduction_attempt_keys_round_trip_through_pch_and_bmi() {
    let dir = scratch("deduction-attempts-carry");
    let header = "\
template<class T> struct rr { using type = T; };
template<class T> struct rr<T &> { using type = T; };
template<class T> typename T::missing fail_fn(T);
inline long fail_fn(...) { return 0; }
template<class T> T &&fwd_fn(typename rr<T>::type &t) { return static_cast<T &&>(t); }
template<class T> T &&fwd_fn(typename rr<T>::type &&t) { return static_cast<T &&>(t); }
struct Empty {};
inline long trigger_in_header() {
  double d = 0;
  fwd_fn<double &>(d);
  return fail_fn(Empty{});
}
";
    let consumer =
        "long consumer() { double d = 0; fwd_fn<double &>(d); return fail_fn(Empty{}); }\n";
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();

    let check = |o: Out, receipt: &str| {
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(o.stderr.contains(receipt), "{}", o.stderr);
        assert!(!o.stdout.lines().any(|l| l.starts_with("spec-miss  ")), "{}", o.stdout);
        assert!(
            o.stdout.lines().any(|l| l.starts_with("keys  key=deduce:fail_fn(")
                && no_cert(l).ends_with("<Empty>#signature/e0 rows=1 unaccounted=0 failed")),
            "{}",
            o.stdout
        );
        assert!(
            o.stdout.lines().any(|l| l.starts_with("keys  key=deduce:fail_fn(")
                && l.contains(" fail=sema_typename_nested_not_found at=")),
            "{}",
            o.stdout
        );
        assert!(
            o.stdout.lines().any(|l| l.starts_with("keys  key=deduce:fwd_fn(")
                && no_cert(l).ends_with("<double &>#deduce/e1 rows=1 unaccounted=0 rejected")),
            "{}",
            o.stdout
        );
    };

    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
    let pch = kiln(&dir, &[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    check(
        kiln(&dir, &[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()),
        "snapshot matches; restoring it",
    );

    let image = "-fkiln-bmi-image";
    let bmi = kiln(&dir, &[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    check(
        kiln(&dir, &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()),
        "imported 'm' from its declaration image",
    );
}

/// spec/ast.md §18.9.1, §18.14.2 (WP-3695): `SpecRef::naming_class` and
/// `SubstRef::naming_class` survive a PCH snapshot round-trip.
#[test]
fn naming_class_round_trips_through_pch() {
    let dir = scratch("naming-class-pch");
    let hdr = "\
namespace n {\n\
template <class T> struct S { static int s(); };\n\
}\n\
template <class B> struct Der : B {};\n\
template <class T> using A = decltype(T::s());\n\
template <class T> auto call() -> decltype(T::s());\n\
template <class T, class = void> struct P { static const int v = 0; };\n\
template <class T> struct P<T, decltype(void(T::s()))> { static const int v = 1; };\n\
inline A<Der<n::S<int>>> a0 = 0;\n\
inline int p0 = P<Der<n::S<int>>>::v;\n";
    let main = "int c1 = call<Der<n::S<int>>>();\n";
    std::fs::write(dir.join("h.h"), hdr).unwrap();
    std::fs::write(dir.join("u.cpp"), main).unwrap();

    let pre = kiln(
        &dir,
        &["-std=c++20", "-fkiln-written-ref-keys", "-x", "c++-header", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pre.code, 0, "{}", pre.stderr);
    let via_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "u.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    assert!(
        via_pch.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        via_pch.stderr
    );
    let direct = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "u.cpp",
        ],
    );
    assert_eq!(direct.code, 0, "{}", direct.stderr);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH dump parity");
    assert!(
        via_pch.stdout.contains("spec=A@h.h:5:26 naming=Der<n::S<int>>@h.h:4:27"),
        "{}",
        via_pch.stdout
    );
    assert!(
        via_pch.stdout.contains(
            "key=partial:P@h.h:8:27<Der<n::S<int>>, void> naming=Der<n::S<int>>@h.h:4:27"
        ),
        "{}",
        via_pch.stdout
    );
}

/// A PCH of `header` gives a unit the dump that including `header` gives, and
/// the dump has `want`.
fn assert_pch_dump_is_the_textual_one(
    dir: &str,
    kind: &str,
    level: &str,
    header: &str,
    want: &str,
) {
    let dir = scratch(dir);
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(dir.join("u.cpp"), "int u;\n").unwrap();
    let common = ["-std=c++20", level, "-fkiln-written-ref-keys"];
    let make = ["-x", "c++-header", "h.h", "-o", "h.pch"];
    let written = kiln(&dir, &[&common[..], &make].concat());
    assert_eq!(written.code, 0, "{kind} {level}: {}", written.stderr);
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "u.cpp"];
    let used = kiln(&dir, &[&common[..], &dump, &["-include-pch", "h.pch"]].concat());
    assert_eq!(used.code, 0, "{kind} {level}: {}", used.stderr);
    assert!(
        used.stderr.contains("snapshot-timing: note: matches; restoring it")
            && !used.stderr.contains("not used"),
        "{kind} {level}: {}",
        used.stderr
    );
    let direct = kiln(&dir, &[&common[..], &dump, &["-include", "h.h"]].concat());
    assert_eq!(direct.code, 0, "{kind} {level}: {}", direct.stderr);
    assert_eq!(used.stdout, direct.stdout, "{kind} {level}");
    assert!(used.stdout.contains(want), "{kind} {level}: {}", used.stdout);
}

/// WP-6088: a key of each kind, with a row on the first name of a member's
/// qualifier, which the definition resolved and the object's class has as
/// something else (spec/ast.md §18.14.5, §18.14.11), is restored from a PCH,
/// and the dump is the one of the textual include. So is a row whose entity is
/// the one the definition found, in another naming class.
#[test]
fn relooked_member_qualifiers_are_restored_from_a_pch() {
    const COMMON: &str = "\
template <class T> T dv() noexcept;\n\
struct A { int size; };\n\
struct Z { char size; };\n\
struct S : A { using A = Z; };\n\
struct SZ : Z { using A = Z; };\n\
namespace N { struct B { int size; }; }\n\
struct SN : N::B { struct N { using B = Z; }; };\n\
struct Q { struct B {}; };\n\
struct SQ : Q::B { struct Q : ::Q {}; };\n";
    // The kind, the header's own lines, and the start of a line of the dump that
    // the key must have.
    let cases = [
        (
            "deduction",
            "template <class T> auto fn(int) -> decltype(dv<T *>()->A::size);\n\
             template <class T> char fn(...);\n\
             inline unsigned long n = sizeof(fn<S>(0));\n",
            "'A' -> S::A@h.h:4:22 key=deduce:fn(int)",
        ),
        (
            "deduction, failed at the destructor name",
            "template <class T> auto fn(int) -> decltype(dv<T *>()->N::B::~B());\n\
             template <class T> char fn(...);\n\
             inline unsigned long n = sizeof(fn<SN>(0));\n",
            "'N' -> SN::N@h.h:7:27 key=deduce:fn(int)",
        ),
        (
            "deduction, the same entity in a naming class",
            "template <class T> auto fn(int) -> decltype(dv<T *>()->Q::B::~B(), T::nope);\n\
             template <class T> char fn(...);\n\
             inline unsigned long n = sizeof(fn<SQ>(0));\n",
            "'B' -> Q::B@h.h:8:19 key=deduce:fn(int)",
        ),
        (
            "concept",
            "template <class T> concept C = sizeof(dv<T *>()->A::size) == 1;\n\
             inline constexpr bool yes = C<SZ>, no = C<S>;\n",
            "'A' -> SZ::A@h.h:5:23 key=sat:C@",
        ),
        (
            "alias",
            "template <class T> using X = decltype(dv<T *>()->A::size);\n\
             inline X<SZ> x = 0;\n",
            "'A' -> SZ::A@h.h:5:23 key=alias:X@",
        ),
        (
            "default argument",
            "template <class T, class U = decltype(dv<T *>()->A::size)> struct D { U u; };\n\
             inline D<SZ> d{};\n",
            "'A' -> SZ::A@h.h:5:23 key=default:D@",
        ),
        (
            "partial specialization",
            "template <class T, class U> struct P { static const int v = 0; };\n\
             template <class T> struct P<T, decltype(dv<T *>()->A::size)> {\n\
             static const int v = 1; };\n\
             inline int p = P<SZ, char>::v + P<SZ, int>::v;\n",
            "'A' -> SZ::A@h.h:5:23 key=partial:P@",
        ),
        (
            "base clause",
            "template <int N> struct B {};\n\
             template <class T> struct D : B<sizeof(dv<T *>()->A::size)> {};\n\
             inline D<SZ> d{};\n",
            "'A' -> SZ::A@h.h:5:23 key=base-clause:D@",
        ),
        (
            "constraint of a lambda",
            "inline constexpr auto l = []<class T>(T *)\n\
             requires (sizeof(dv<T *>()->A::size) == 1) { return 0; };\n\
             inline int v = l(static_cast<SZ *>(nullptr));\n",
            "'A' -> SZ::A@h.h:5:23 key=sat:l::(lambda #1)::operator()@",
        ),
        (
            "constraint of a lambda in a template, a key without a recorded region",
            "template <class> int in_template() {\n\
             return []<class T>(T *) requires (sizeof(dv<T *>()->A::size) == 1) {\n\
             return 0; }(static_cast<SZ *>(nullptr)); }\n\
             inline int v = in_template<int>();\n",
            "'A' -> SZ::A@h.h:5:23 key=sat:in_template<int>()",
        ),
    ];
    for (i, (kind, own, want)) in cases.iter().enumerate() {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let dir = format!("relooked-pch-{i}{level}");
            let header = format!("{COMMON}{own}");
            assert_pch_dump_is_the_textual_one(&dir, kind, level, &header, want);
        }
    }
}

/// spec/ast.md §18.9.1, §18.14.2 (WP-3695): `SpecRef::naming_class` and
/// `SubstRef::naming_class` survive a module declaration image
/// (`-fkiln-bmi-image`) round-trip.
#[test]
fn naming_class_round_trips_through_module_image() {
    let dir = scratch("naming-class-bmi");
    let mod_src = "\
export module nm;\n\
export namespace n {\n\
template <class T> struct S { static int s(); int f() const; using type = void; };\n\
template <class B> struct Der : B {};\n\
template <class T> using Ty = typename T::type;\n\
template <class T> int call(const T &t) { return t.f() + T::s(); }\n\
template <class T, class = void> struct P { static const int v = 0; };\n\
template <class T> struct P<T, typename T::type> { static const int v = 1; };\n\
inline Ty<Der<S<int>>> *t0 = nullptr;\n\
inline int c0 = call(Der<S<int>>{});\n\
inline int p0 = P<Der<S<int>>>::v;\n\
}\n";
    let imp_src = "import nm;\nstruct ImpDer : n::S<int> {};\nint c1 = n::call(ImpDer{});\n";
    std::fs::write(dir.join("nm.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();
    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "nm.cppm",
            "-o",
            "nm.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fkiln-written-ref-keys",
            "-fmodule-file=nm=nm.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(used.stderr.contains("imported 'nm' from its declaration image"), "{}", used.stderr);
    assert!(
        used.stdout.contains("spec=n::Ty@nm.cppm:5:26 naming=n::Der<n::S<int>>@nm.cppm:4:27"),
        "{}",
        used.stdout
    );
    assert!(
        used.stdout.contains(
            "spec=n::call<n::Der<n::S<int>>>@nm.cppm:6:24 naming=n::Der<n::S<int>>@nm.cppm:4:27"
        ),
        "{}",
        used.stdout
    );
    assert!(
        used.stdout.contains(
            "key=partial:n::P@nm.cppm:8:27<n::Der<n::S<int>>, void> naming=n::Der<n::S<int>>@nm.cppm:4:27"
        ),
        "{}",
        used.stdout
    );
    assert!(
        used.stdout.contains("spec=n::call<ImpDer>@nm.cppm:6:24 naming=ImpDer@2:8"),
        "{}",
        used.stdout
    );
}

/// WP-3731: a class using-declaration targeting an anonymous-union
/// `IndirectField` (`using B::u;`) is carried in a module declaration image
/// and preserves `found=` on both in-module and consumer member accesses.
#[test]
fn member_using_indirect_field_round_trips_through_module_image() {
    let dir = scratch("member-using-indirect-bmi");
    let mod_src = "\
export module umod;\n\
export struct B { union { int u; }; };\n\
export struct DD : B {\n\
  using B::u;\n\
  int f() { return u + this->u + DD::u; }\n\
};\n";
    let imp_src = "import umod;\nint g(DD d, DD *p) { return d.u + p->u + d.f(); }\n";
    std::fs::write(dir.join("umod.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();
    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            "umod.cppm",
            "-o",
            "umod.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=umod=umod.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(used.stderr.contains("imported 'umod' from its declaration image"), "{}", used.stderr);
    // In-module DD::f: u, this->u, DD::u, plus consumer d.u, p->u: all 5 carry found=DD::u.
    let shadow_count = used.stdout.matches("found=DD::u@umod.cppm:4:10").count();
    assert_eq!(shadow_count, 5, "expected 5 IndirectField shadow refs, got:\n{}", used.stdout);
}

/// spec/ast.md §18.9.2, §18.10.1 (WP-3743): `SpecRef` rows for NTTP types,
/// NTTP placeholder type-constraints, and deduction-guide explicit-specifiers
/// survive a PCH round-trip, both carried from the prefix and recorded in the
/// consumer.
#[test]
fn template_head_and_guide_explicit_round_trip_through_pch() {
    let dir = scratch("templ-head-pch");
    let hdr = "\
struct Base { struct X { int m; }; };
namespace n {
struct S : Base { struct X { int m; }; };
struct U : Base { struct X { int m; }; };
}
template <class T, class U> concept C = sizeof(U) > 0;
template <class T, C<typename T::X> auto V = 1> int ntf() { return V; }
template <class T> struct DE { T t; };
template <class T> explicit(sizeof(typename T::X) > 0) DE(T) -> DE<T>;
enum E { e0 };
int *mk(E);
template <class T, decltype(mk(T{})) *P = nullptr> int np() { return 0; }
template <class T, typename T::X *P> struct KN { static constexpr auto p = P; };
inline int pre_ntf = ntf<n::S>();
inline DE pre_de{n::S{}};
inline int pre_np = np<E>();
inline auto pre_kn = KN<n::S, nullptr>::p;
";
    let body = "\
int post_ntf = ntf<n::U>();
DE post_de{n::U{}};
auto post_kn = KN<n::U, nullptr>::p;
";
    std::fs::write(dir.join("h.h"), hdr).unwrap();
    std::fs::write(dir.join("u.cpp"), body).unwrap();
    let pch = kiln(
        &dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "u.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let direct = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "u.cpp",
        ],
    );
    assert_eq!(direct.code, 0, "{}", direct.stderr);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH dump parity");
    for needle in [
        "type  'X' -> n::S::X@h.h:3:26 spec=ntf@h.h:7:53",
        "type  'X' -> n::U::X@h.h:4:26 spec=ntf@h.h:7:53",
        "type  'X' -> n::S::X@h.h:3:26 spec=<deduction guide for DE><n::S>@h.h:9:56",
        "type  'X' -> n::U::X@h.h:4:26 spec=<deduction guide for DE><n::U>@h.h:9:56",
        "expr  'mk' -> mk@h.h:11:6 spec=np<E, nullptr>@h.h:12:56",
        "type  'X' -> n::S::X@h.h:3:26 spec=KN@h.h:13:45",
        "type  'X' -> n::U::X@h.h:4:26 spec=KN@h.h:13:45",
    ] {
        assert!(via_pch.stdout.contains(needle), "missing {needle:?} in:\n{}", via_pch.stdout);
    }
}

/// spec/ast.md §18.9.2, §18.10.2 (WP-3743): `SpecRef` rows for NTTP types,
/// NTTP placeholder type-constraints, and deduction-guide explicit-specifiers
/// survive a module declaration image (`-fkiln-bmi-image`) round-trip.
#[test]
fn template_head_and_guide_explicit_round_trip_through_module_image() {
    let dir = scratch("templ-head-bmi");
    let mod_src = "\
export module thm;
export struct Base { struct X { int m; }; };
export namespace n {
struct S : Base { struct X { int m; }; };
struct U : Base { struct X { int m; }; };
}
export template <class T, class U> concept C = sizeof(U) > 0;
export template <class T, C<typename T::X> auto V = 1> int ntf() { return V; }
export template <class T> struct DE { T t; };
export template <class T> explicit(sizeof(typename T::X) > 0) DE(T) -> DE<T>;
export template <class T, decltype(sizeof(typename T::X)) V = 0> int np() { return static_cast<int>(V); }
export template <class T, decltype(sizeof(typename T::X)) N> struct KN { static constexpr auto v = N; };
export inline int pre_ntf = ntf<n::S>();
export inline DE pre_de{n::S{}};
export inline int pre_np = np<n::S>();
export inline auto pre_kn = KN<n::S, 1>::v;
";
    let imp_src = "\
import thm;
int post_ntf = ntf<n::U>();
DE post_de{n::U{}};
int post_np = np<n::U>();
auto post_kn = KN<n::U, 2>::v;
";
    std::fs::write(dir.join("thm.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();
    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "thm.cppm",
            "-o",
            "thm.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=thm=thm.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(used.stderr.contains("imported 'thm' from its declaration image"), "{}", used.stderr);
    for needle in [
        "type  'X' -> n::S::X@thm.cppm:4:26 spec=ntf@thm.cppm:8:60",
        "type  'X' -> n::U::X@thm.cppm:5:26 spec=ntf@thm.cppm:8:60",
        "type  'X' -> n::S::X@thm.cppm:4:26 spec=<deduction guide for DE><n::S>@thm.cppm:10:63",
        "type  'X' -> n::U::X@thm.cppm:5:26 spec=<deduction guide for DE><n::U>@thm.cppm:10:63",
        "type  'X' -> n::S::X@thm.cppm:4:26 spec=np<n::S, 0UL>@thm.cppm:11:70",
        "type  'X' -> n::U::X@thm.cppm:5:26 spec=np<n::U, 0UL>@thm.cppm:11:70",
        "type  'X' -> n::S::X@thm.cppm:4:26 spec=KN@thm.cppm:12:69",
        "type  'X' -> n::U::X@thm.cppm:5:26 spec=KN@thm.cppm:12:69",
    ] {
        assert!(used.stdout.contains(needle), "missing {needle:?} in:\n{}", used.stdout);
    }
}

const TOKEN_LESS_BODY: &str = r"
using size_t = decltype(sizeof 0);
namespace std {
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
}
namespace tl {
struct S { S(int); operator bool() const; };
struct V { int a[2]; int *begin(); int *end(); };
struct W { int a[2]; };
int *begin(W &);
int *end(W &);
struct P { int x, y; };
template <size_t I> int get(const P &);
struct T { static void *operator new(size_t); static void operator delete(void *); ~T(); };
struct M { bool operator==(const M &) const; };
struct R { M m; bool operator==(const R &) const = default; };
}
namespace std {
template <> struct tuple_size<tl::P> { static constexpr size_t value = 2; };
template <> struct tuple_element<0, tl::P> { using type = int; };
template <> struct tuple_element<1, tl::P> { using type = int; };
}
namespace tl {
inline void work(V &v, W &w, P &p) {
  for (auto x : v) (void)x;
  for (auto x : w) (void)x;
  auto [a, b] = p; (void)a; (void)b;
  S s = 1;
  if (s) {}
  T *tp = new T;
  delete tp;
}
template <class X> void dep_work(X &x) {
  for (auto e : x) (void)e;
}
}
";

/// WP-3706: token-less selections (range-for, structured bindings, implicit
/// conversions, new/delete, defaulted comparisons) survive both a PCH snapshot
/// and a C++20 BMI module image round-trip, matching text-include and replay
/// dumps identically.
#[test]
fn token_less_pch_and_module_round_trip() {
    let dir = scratch("token-less-carry");
    check_token_less_pch(&dir);
    check_token_less_module(&dir);
}

fn check_token_less_pch(dir: &Path) {
    // 1. PCH round-trip: header precompiled with -fkiln-written-refs vs -include.
    std::fs::write(dir.join("tl.h"), TOKEN_LESS_BODY).unwrap();
    std::fs::write(
        dir.join("use_pch.cpp"),
        "void call(tl::V &v, tl::W &w) { tl::dep_work(v); tl::dep_work(w); }\n",
    )
    .unwrap();
    let pch = kiln(
        dir,
        &["-std=c++20", "-fkiln-written-refs", "-x", "c++-header", "tl.h", "-o", "tl.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "tl.pch",
            "use_pch.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let via_inc = kiln(
        dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-include",
            "tl.h",
            "use_pch.cpp",
        ],
    );
    assert_eq!(via_inc.code, 0, "{}", via_inc.stderr);
    assert_eq!(via_pch.stdout, via_inc.stdout, "PCH dump differs from -include dump");
    assert!(via_pch.stdout.contains("token-less  "), "expected token-less rows in PCH dump");
    assert!(via_pch.stdout.contains("defaulted-cmp-member[0]"), "missing defaulted-cmp-member");
    assert!(via_pch.stdout.contains("range-begin -> tl::begin@"), "missing ADL range-begin");
    assert!(via_pch.stdout.contains("get[0] -> tl::get<0UL>@"), "missing ADL get[0]");
}

fn check_token_less_module(dir: &Path) {
    // 2. Module image round-trip: BMI image vs replay (uses global new/delete
    //    because the BMI declaration image does not yet encode class-specific
    //    allocation functions; PCH above covers class-specific operator new/delete).
    let mod_body = TOKEN_LESS_BODY.replace(
        "struct T { static void *operator new(size_t); static void operator delete(void *); ~T(); };",
        "struct T { ~T(); };",
    );
    let mod_src = format!("export module tlmod;\nexport {{\n{mod_body}\n}}\n");
    std::fs::write(dir.join("tlmod.cppm"), &mod_src).unwrap();
    std::fs::write(
        dir.join("use_mod.cpp"),
        "import tlmod;\nvoid call(tl::V &v, tl::W &w) { tl::dep_work(v); tl::dep_work(w); }\n",
    )
    .unwrap();
    let pcm = kiln(
        dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            "tlmod.cppm",
            "-o",
            "tlmod.pcm",
        ],
    );
    assert_eq!(pcm.code, 0, "{}", pcm.stderr);
    let via_img = kiln(
        dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=tlmod=tlmod.pcm",
            "use_mod.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'tlmod' from its declaration image"),
        "expected BMI image import, got:\n{}",
        via_img.stderr
    );
    let via_replay = kiln(
        dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-fmodule-file=tlmod=tlmod.pcm",
            "use_mod.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image dump differs from replay dump");
    assert!(
        via_img.stdout.contains("defaulted-cmp-member[0]"),
        "missing defaulted-cmp-member in BMI"
    );
    assert!(
        via_img.stdout.contains("converting-ctor -> tl::S::S@"),
        "missing converting-ctor in BMI"
    );
    assert!(via_img.stdout.contains("destructor -> tl::T::~T@"), "missing destructor in BMI");
}

/// WP-5557 (spec/ast.md §18.16.5, spec/modules.md §11.11): a declaration
/// image carries the operators a template's `= default` found, but not the
/// routes they were found by. An importer's specialization therefore says
/// `routes=incomplete` on the row of a comparison whose operator is found
/// by unqualified lookup: the row is there, with its target, and does not
/// look complete. The same import by replay has the route.
#[test]
fn importer_specialization_of_defaulted_comparison_has_incomplete_routes_from_module_image() {
    let dir = scratch("defaulted-cmp-image-routes");
    std::fs::write(
        dir.join("cmp.cppm"),
        "export module cmp;\n\
         struct E { int v; };\n\
         namespace n {\n\
         bool operator==(const E &, const E &);\n\
         export template <class T> struct L {\n\
         T m;\n\
         E e;\n\
         bool operator==(const L &) const = default;\n\
         };\n\
         }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "import cmp;\nbool use(const n::L<int> &a, const n::L<int> &b) { return a == b; }\n",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let common = ["-std=c++20", "--target=aarch64-unknown-linux-gnu", compat];
        let image = "-fkiln-bmi-image";
        let precompile =
            ["-v", "-fkiln-written-refs", image, "--precompile", "cmp.cppm", "-o", "cmp.pcm"];
        let built = kiln_verified(&dir, &[&common[..], &precompile].concat());
        assert_eq!(built.code, 0, "{compat}: {}", built.stderr);
        assert!(built.stderr.contains("with a declaration image of"), "{compat}: {}", built.stderr);
        for (mode, routes) in [
            (image, "incomplete"),
            ("-fno-kiln-bmi-image", "ord(n@cmp.cppm:3:11->n::operator==@cmp.cppm:4:6)"),
        ] {
            let import = [
                "-v",
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                mode,
                "-fmodule-file=cmp=cmp.pcm",
                "use.cpp",
            ];
            let out = kiln_verified(&dir, &[&common[..], &import].concat());
            assert_eq!(out.code, 0, "{compat} {mode}: {}", out.stderr);
            assert_eq!(
                out.stderr.contains("imported 'cmp' from its declaration image"),
                mode == image,
                "{compat} {mode}: {}",
                out.stderr
            );
            // Every row of the comparison: `m` is built in and has no lookup.
            let rows: Vec<&str> =
                out.stdout.lines().filter(|l| l.starts_with("token-less  ")).collect();
            let at = "in=n::L::operator==@cmp.cppm:8:6 spec=n::L<int>@cmp.cppm:5:34";
            let want = [
                format!(
                    "token-less  cmp.cppm:8:6  defaulted-cmp-member[0] -> (builtin) {at} \
                     how=builtin routes=none"
                ),
                format!(
                    "token-less  cmp.cppm:8:6  defaulted-cmp-member[1] -> \
                     n::operator==@cmp.cppm:4:6 {at} how=unqualified adl-ns=:: \
                     adl-cls=E@cmp.cppm:2:8 adl-bring=::<-E@cmp.cppm:2:8 routes={routes}"
                ),
            ];
            assert_eq!(rows, want, "{compat} {mode}:\n{}", out.stdout);
        }
    }
}

/// WP-3706: `OperLookups::by_stmt` for dependent `CXXForRangeStmt` is carried
/// in BMI declaration images: an importer instantiating an exported template's
/// range-for finds non-exported, non-ADL definition-context `operator!=`,
/// `operator++`, `operator*` (recording `how=unqualified`, matching replay)
/// and does NOT see non-ADL operators declared only in the importer.
#[test]
fn range_for_stmt_oper_lookup_survives_module_image() {
    let dir = scratch("range-for-oper-bmi");
    let mod_src = "\
export module rfmod;\n\
export namespace n {\n\
struct It { int *p; };\n\
struct R { int a[2]; It begin(); It end(); };\n\
struct It2 { int *p; };\n\
struct R2 { int a[2]; It2 begin(); It2 end(); };\n\
}\n\
bool operator!=(n::It a, n::It b) { return a.p != b.p; }\n\
n::It &operator++(n::It &a) { ++a.p; return a; }\n\
int operator*(n::It a) { return *a.p; }\n\
export template <class T> void dep_for(T &r) {\n\
  for (auto x : r) (void)x;\n\
}\n";
    let imp_ok = "\
import rfmod;\n\
void use(n::R &r) { dep_for(r); }\n";
    // Importer declares non-ADL operators for n::It2 AFTER import: must NOT be
    // visible to dep_for's definition-context lookup.
    let imp_bad = "\
import rfmod;\n\
bool operator!=(n::It2 a, n::It2 b) { return a.p != b.p; }\n\
n::It2 &operator++(n::It2 &a) { ++a.p; return a; }\n\
int operator*(n::It2 a) { return *a.p; }\n\
void use_bad(n::R2 &r) { dep_for(r); }\n";
    std::fs::write(dir.join("rfmod.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("use_ok.cpp"), imp_ok).unwrap();
    std::fs::write(dir.join("use_bad.cpp"), imp_bad).unwrap();

    let pcm = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            "rfmod.cppm",
            "-o",
            "rfmod.pcm",
        ],
    );
    assert_eq!(pcm.code, 0, "{}", pcm.stderr);

    let via_img = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=rfmod=rfmod.pcm",
            "use_ok.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "BMI image import failed:\n{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'rfmod' from its declaration image"),
        "expected BMI image import, got:\n{}",
        via_img.stderr
    );
    let via_replay = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-fmodule-file=rfmod=rfmod.pcm",
            "use_ok.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image dump differs from replay dump");
    assert!(
        via_img.stdout.contains("range-ne -> operator!=@rfmod.cppm:8:6")
            && via_img.stdout.contains("how=unqualified"),
        "expected definition-context range-ne row:\n{}",
        via_img.stdout
    );

    // Negative check: non-ADL operators declared in the importer are NOT found.
    let bad_img = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fmodule-file=rfmod=rfmod.pcm",
            "use_bad.cpp",
        ],
    );
    assert_ne!(
        bad_img.code, 0,
        "importer-declared non-ADL operators must not be found in imported dep_for"
    );
    assert!(
        bad_img.stderr.contains("imported 'rfmod' from its declaration image"),
        "expected BMI image import on negative case, got:\n{}",
        bad_img.stderr
    );
}

/// WP-3706: when an importer declares (or implicitly predeclares) a global
/// `operator new` / `operator delete` before importing a module whose BMI
/// declaration image also carries them and records token-less selections
/// referencing them, BMI import links the module's record onto the importer's
/// redeclaration chain (`ids[r] != ast.first(ids[r])`). `image_token_less`
/// must normalize `entity`, `found`, and `spec` through `ast.first(...)` so
/// imported rows match replay and uphold the canonical-first-decl invariant.
#[test]
fn token_less_bmi_import_normalizes_entity_and_found_to_first_decl() {
    fn tl_lines(out: &str) -> Vec<&str> {
        out.lines().filter(|l| l.starts_with("token-less")).collect()
    }
    let dir = scratch("token-less-bmi-first-decl");
    let mod_src = "\
export module normmod;\n\
export extern \"C++\" void *operator new(__SIZE_TYPE__, int);\n\
export inline void use_in_mod() {\n\
  int *p = new (1) int;\n\
  delete p;\n\
}\n";
    let imp_src = "\
void *operator new(__SIZE_TYPE__, int);\n\
import normmod;\n\
void use_in_imp() {\n\
  int *p = new (1) int;\n\
  delete p;\n\
}\n";
    std::fs::write(dir.join("normmod.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();

    let pcm = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            "normmod.cppm",
            "-o",
            "normmod.pcm",
        ],
    );
    assert_eq!(pcm.code, 0, "{}", pcm.stderr);

    let via_img = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=normmod=normmod.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "BMI image import failed:\n{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'normmod' from its declaration image"),
        "expected BMI image import, got:\n{}",
        via_img.stderr
    );
    let via_replay = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-fmodule-file=normmod=normmod.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(
        tl_lines(&via_img.stdout),
        tl_lines(&via_replay.stdout),
        "BMI image token-less rows differ from replay:\nIMG:\n{}\nREPLAY:\n{}",
        tl_lines(&via_img.stdout).join("\n"),
        tl_lines(&via_replay.stdout).join("\n"),
    );
    // Both normmod's and imp's placement operator new rows must point to the
    // importer's first declaration at 1:7 (NOT normmod.cppm:2:27).
    assert!(
        via_img.stdout.contains("normmod.cppm:4:10  operator-new -> operator new@1:7"),
        "imported operator-new must normalize entity to importer's first decl:\n{}",
        tl_lines(&via_img.stdout).join("\n")
    );
}

/// spec/ast.md §18.12.4.1 (WP-3775): constraint normalization spine operators
/// (concept definitions, parenthesized requires-clauses, nested requirements,
/// and substituted friend/CTAD constraints) record no operator written-ref
/// entries across a PCH snapshot round-trip, while non-spine atomic-constraint
/// operators keep their entries and `def=1+adl` found sets.
#[test]
fn constraint_spine_round_trip_through_pch() {
    let dir = scratch("constr-spine-pch");
    let hdr = "\
template <class T> struct Pred {
  static constexpr bool value = true;
  static constexpr bool other = true;
};
struct OpTag {};
bool operator&&(OpTag, OpTag);
bool operator||(OpTag, OpTag);
template <class T> concept B = true;
template <class T> concept D = Pred<T>::value && B<T>;
template <class T> concept E = (Pred<T>::value && B<T>) || Pred<T>::other;
template <class T> requires (Pred<T>::value && B<T>) || D<T> void f_dep() {}
template <class T> requires ((Pred<T>::value)) && (B<T> || Pred<T>::other) void g_dep() {}
template <class T> struct FriendOuter {
  template <class U> requires (Pred<T>::value && Pred<U>::value)
  friend struct FriendHelper;
};
template <class T> struct CtadBox {
  template <class U>
    requires (Pred<T>::value && Pred<U>::value)
  CtadBox(T, U)
    requires (Pred<T>::other || Pred<U>::other) {}
};
template <class T> struct NestedReqOuter {
  template <class U> static constexpr bool check() {
    return requires { requires (Pred<T>::value && Pred<U>::value); };
  }
};
template <class T> requires (!(Pred<T>::value && Pred<T>::other)) void ns_not() {}
template <class T> requires ((Pred<T>::value && Pred<T>::other) == true) void ns_eq() {}
";
    let body = "\
int run() {
  f_dep<int>();
  g_dep<int>();
  ns_eq<int>();
  FriendOuter<int> fo;
  (void)fo;
  CtadBox cb(1, 2L);
  (void)cb;
  return (E<int> && NestedReqOuter<int>::check<long>()) ? 0 : 1;
}
";
    std::fs::write(dir.join("h.h"), hdr).unwrap();
    std::fs::write(dir.join("u.cpp"), body).unwrap();
    let pch = kiln(
        &dir,
        &["-std=c++23", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &dir,
        &[
            "-std=c++23",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "u.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let direct = kiln(
        &dir,
        &[
            "-std=c++23",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "u.cpp",
        ],
    );
    assert_eq!(direct.code, 0, "{}", direct.stderr);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH dump parity");
    // Only the two non-spine lines (28 and 29 in h.h) may have operator '&&'/'||' entries.
    let op_lines: Vec<&str> = via_pch
        .stdout
        .lines()
        .filter(|l| l.contains("  operator  '&&'") || l.contains("  operator  '||'"))
        .collect();
    assert!(!op_lines.is_empty(), "expected non-spine operator entries in:\n{}", via_pch.stdout);
    for l in &op_lines {
        assert!(
            l.starts_with("h.h:28:") || l.starts_with("h.h:29:"),
            "unexpected spine operator entry through PCH: {l}"
        );
    }
    assert!(
        op_lines.iter().any(|l| l.starts_with("h.h:28:") && l.contains("def=1+adl")),
        "missing ns_not operator entry in {op_lines:?}"
    );
    assert!(
        op_lines.iter().any(|l| l.starts_with("h.h:29:") && l.contains("def=1+adl")),
        "missing ns_eq operator entry in {op_lines:?}"
    );
}

/// spec/ast.md §18.12.4.1 (WP-3775): constraint normalization spine operators
/// record no operator written-ref entries across a module declaration image
/// (`-fkiln-bmi-image`) round-trip and importer instantiations, while non-spine
/// atomic-constraint operators keep their entries and `def=1+adl` found sets.
#[test]
fn constraint_spine_round_trip_through_module_image() {
    let dir = scratch("constr-spine-bmi");
    let mod_src = "\
export module csm;
export template <class T> struct Pred {
  static constexpr bool value = true;
  static constexpr bool other = true;
};
export struct OpTag {};
export bool operator&&(OpTag, OpTag);
export bool operator||(OpTag, OpTag);
export template <class T> concept B = true;
export template <class T> concept D = Pred<T>::value && B<T>;
export template <class T> concept E = (Pred<T>::value && B<T>) || Pred<T>::other;
export template <class T> requires (Pred<T>::value && B<T>) || D<T> void f_dep() {}
export template <class T> requires ((Pred<T>::value)) && (B<T> || Pred<T>::other) void g_dep() {}
export template <class T> struct FriendOuter {
  template <class U> requires (Pred<T>::value && Pred<U>::value)
  friend struct FriendHelper;
};
export template <class T> struct CtadBox {
  template <class U>
    requires (Pred<T>::value && Pred<U>::value)
  CtadBox(T, U)
    requires (Pred<T>::other || Pred<U>::other) {}
};
export template <class T> struct NestedReqOuter {
  template <class U> static constexpr bool check() {
    return requires { requires (Pred<T>::value && Pred<U>::value); };
  }
};
export template <class T> requires (!(Pred<T>::value && Pred<T>::other)) void ns_not() {}
export template <class T> requires ((Pred<T>::value && Pred<T>::other) == true) void ns_eq() {}
";
    let imp_src = "\
import csm;
int run() {
  f_dep<int>();
  g_dep<int>();
  ns_eq<int>();
  FriendOuter<int> fo;
  (void)fo;
  CtadBox cb(1, 2L);
  (void)cb;
  return (E<int> && NestedReqOuter<int>::check<long>()) ? 0 : 1;
}
";
    std::fs::write(dir.join("csm.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();
    let made = kiln(
        &dir,
        &[
            "-std=c++23",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "csm.cppm",
            "-o",
            "csm.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(
        &dir,
        &[
            "-std=c++23",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=csm=csm.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(used.stderr.contains("imported 'csm' from its declaration image"), "{}", used.stderr);
    // Only the two non-spine lines (29 and 30 in csm.cppm) may have operator '&&'/'||' entries.
    let op_lines: Vec<&str> = used
        .stdout
        .lines()
        .filter(|l| l.contains("  operator  '&&'") || l.contains("  operator  '||'"))
        .collect();
    assert!(!op_lines.is_empty(), "expected non-spine operator entries in:\n{}", used.stdout);
    for l in &op_lines {
        assert!(
            l.starts_with("csm.cppm:29:") || l.starts_with("csm.cppm:30:"),
            "unexpected spine operator entry through BMI image: {l}"
        );
    }
    assert!(
        op_lines.iter().any(|l| l.starts_with("csm.cppm:29:") && l.contains("def=1+adl")),
        "missing ns_not operator entry in {op_lines:?}"
    );
    assert!(
        op_lines.iter().any(|l| l.starts_with("csm.cppm:30:") && l.contains("def=1+adl")),
        "missing ns_eq operator entry in {op_lines:?}"
    );
}

/// spec/ast.md §18.3, §18.9, §18.10.1, §18.12 (WP-3718): lambda requires-clause
/// entries (enclosed by the call operator, with found sets and `SpecRef` rows),
/// enclosing-dependent names in uncalled generic lambdas, generic lambda
/// conversion-function-template constraints, and repeated dependent types in
/// trailing return types survive a PCH round-trip with identical dump output.
#[test]
fn lambda_requires_and_enclosing_round_trip_through_pch() {
    let dir = scratch("lambda-req-pch");
    let hdr = "\
namespace n {
  template<class T> concept C = true;
  struct A { using ty = int; constexpr int m() const { return 1; } };
  struct B { using ty = long; constexpr int m() const { return 2; } };
  constexpr int ov(int) { return 1; }
  constexpr int ov(A) { return 2; }
  constexpr int ov(B) { return 3; }
  constexpr int adl_f(A) { return 4; }
  constexpr int adl_f(B) { return 5; }
}
constexpr int adl_f(int) { return 0; }
template<class T> void f(T t) {
  auto l1 = []<class U>(U u) requires (n::C<U> && n::ov(U{}) > 0) { return u; };
  auto l1h = []<class U> requires (n::C<U> && adl_f(U{}) > 0) (U u) { return u; };
  auto l2_uncalled = [&](auto x) { return n::ov(T{}) + adl_f(t) + t.m() + x; };
  auto l3 = [](auto x) requires (n::C<T> && n::ov(T{}) > 0) { return x; };
  auto l_conv = []<class U>(U u) requires (n::ov(U{}) > 0) { return u; };
  T (*fp)(T) = l_conv;
  auto l_ret = []<class U = typename T::ty>(U u) -> typename T::ty { return u; };
  (void)l2_uncalled; (void)fp;
  l1(t); l1h(t); l3(1); l_ret(1);
}
template void f<n::A>(n::A);
";
    let body = "\
template void f<n::B>(n::B);
";
    std::fs::write(dir.join("h.h"), hdr).unwrap();
    std::fs::write(dir.join("u.cpp"), body).unwrap();
    let pch = kiln(
        &dir,
        &["-std=c++26", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "u.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let direct = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "u.cpp",
        ],
    );
    assert_eq!(direct.code, 0, "{}", direct.stderr);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH dump parity");
    for needle in [
        "concept  'C' -> n::C@h.h:2:29 q=h.h:13:40 in=f(type-parameter-0-0)::(lambda)::operator()@h.h:13:13",
        "expr  'ov' -> n::ov@h.h:6:17 spec=f(A)::(lambda)::operator()@h.h:13:13",
        "expr  'ov' -> n::ov@h.h:7:17 spec=f(B)::(lambda)::operator()@h.h:13:13",
        "expr  'adl_f' -> n::adl_f@h.h:8:17 spec=f(A)::(lambda)::operator()@h.h:14:14",
        "expr  'adl_f' -> n::adl_f@h.h:9:17 spec=f(B)::(lambda)::operator()@h.h:14:14",
        "expr  'ov' -> n::ov@h.h:6:17 spec=f<n::A>@h.h:12:24",
        "expr  'ov' -> n::ov@h.h:7:17 spec=f<n::B>@h.h:12:24",
        "member  'm' -> n::A::m@h.h:3:44 spec=f<n::A>@h.h:12:24",
        "member  'm' -> n::B::m@h.h:4:45 spec=f<n::B>@h.h:12:24",
        "expr  'ov' -> n::ov@h.h:6:17 spec=f(A)::(lambda)::operator()@h.h:16:13",
        "expr  'ov' -> n::ov@h.h:7:17 spec=f(B)::(lambda)::operator()@h.h:16:13",
        "h.h:17:47-17:49  expr  'ov' -> n::ov@h.h:6:17",
        "h.h:17:47-17:49  expr  'ov' -> n::ov@h.h:7:17",
        "h.h:19:65-19:67  type  'ty' -> n::A::ty@h.h:3:20 spec=f<n::A>@h.h:12:24",
        "h.h:19:65-19:67  type  'ty' -> n::B::ty@h.h:4:20 spec=f<n::B>@h.h:12:24",
    ] {
        assert!(via_pch.stdout.contains(needle), "missing {needle:?} in:\n{}", via_pch.stdout);
    }
}

/// spec/ast.md §18.3, §18.9, §18.10.2, §18.12 (WP-3718): lambda requires-clause
/// entries, enclosing-dependent names in uncalled generic lambdas, generic
/// lambda conversion-function-template constraints, and repeated dependent
/// types in trailing return types survive a module declaration image
/// (`-fkiln-bmi-image`) round-trip.
#[test]
fn lambda_requires_and_enclosing_round_trip_through_module_image() {
    let dir = scratch("lambda-req-bmi");
    let mod_src = "\
export module lam_req;
export namespace n {
  template<class T> concept C = true;
  struct A { using ty = int; constexpr int m() const { return 1; } };
  struct B { using ty = long; constexpr int m() const { return 2; } };
  constexpr int ov(int) { return 1; }
  constexpr int ov(A) { return 2; }
  constexpr int ov(B) { return 3; }
  constexpr int adl_f(A) { return 4; }
  constexpr int adl_f(B) { return 5; }
}
export constexpr int adl_f(int) { return 0; }
export template<class T, class Fn> void f(T t) {
  auto l1 = []<class U>(U u) requires (n::C<U> && n::ov(U{}) > 0) { return u; };
  auto l1h = []<class U> requires (n::C<U> && adl_f(U{}) > 0) (U u) { return u; };
  auto l2_uncalled = [&](auto x) { return n::ov(T{}) + adl_f(t) + t.m() + x; };
  auto l3 = [](auto x) requires (n::C<T> && n::ov(T{}) > 0) { return x; };
  auto l_conv = []<class U>(U u) requires (n::ov(U{}) > 0) { return u; };
  Fn fp = l_conv;
  auto l_ret = []<class U = typename T::ty>(U u) -> typename T::ty { return u; };
  (void)l2_uncalled; (void)fp;
  l1(t); l1h(t); l3(1); l_ret(1);
}
";
    let imp_src = "\
import lam_req;
template void f<n::A, n::A (*)(n::A)>(n::A);
template void f<n::B, n::B (*)(n::B)>(n::B);
";
    std::fs::write(dir.join("lam_req.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();
    let made = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "lam_req.cppm",
            "-o",
            "lam_req.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=lam_req=lam_req.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(
        used.stderr.contains("imported 'lam_req' from its declaration image"),
        "{}",
        used.stderr
    );
    for needle in [
        "concept  'C' -> n::C@lam_req.cppm:3:29 q=lam_req.cppm:14:40 in=f(type-parameter-0-0)::(lambda)::operator()@lam_req.cppm:14:13",
        "expr  'ov' -> n::ov@lam_req.cppm:7:17 spec=f(A)::(lambda)::operator()@lam_req.cppm:14:13",
        "expr  'ov' -> n::ov@lam_req.cppm:8:17 spec=f(B)::(lambda)::operator()@lam_req.cppm:14:13",
        "expr  'adl_f' -> n::adl_f@lam_req.cppm:9:17 spec=f(A)::(lambda)::operator()@lam_req.cppm:15:14",
        "expr  'adl_f' -> n::adl_f@lam_req.cppm:10:17 spec=f(B)::(lambda)::operator()@lam_req.cppm:15:14",
        "expr  'ov' -> n::ov@lam_req.cppm:7:17 spec=f<n::A, n::A (*)(n::A)>@lam_req.cppm:13:41",
        "expr  'ov' -> n::ov@lam_req.cppm:8:17 spec=f<n::B, n::B (*)(n::B)>@lam_req.cppm:13:41",
        "member  'm' -> n::A::m@lam_req.cppm:4:44 spec=f<n::A, n::A (*)(n::A)>@lam_req.cppm:13:41",
        "member  'm' -> n::B::m@lam_req.cppm:5:45 spec=f<n::B, n::B (*)(n::B)>@lam_req.cppm:13:41",
        "expr  'ov' -> n::ov@lam_req.cppm:7:17 spec=f(A)::(lambda)::operator()@lam_req.cppm:17:13",
        "expr  'ov' -> n::ov@lam_req.cppm:8:17 spec=f(B)::(lambda)::operator()@lam_req.cppm:17:13",
        "lam_req.cppm:18:47-18:49  expr  'ov' -> n::ov@lam_req.cppm:7:17",
        "lam_req.cppm:18:47-18:49  expr  'ov' -> n::ov@lam_req.cppm:8:17",
        "lam_req.cppm:20:65-20:67  type  'ty' -> n::A::ty@lam_req.cppm:4:20 spec=f<n::A, n::A (*)(n::A)>@lam_req.cppm:13:41",
        "lam_req.cppm:20:65-20:67  type  'ty' -> n::B::ty@lam_req.cppm:5:20 spec=f<n::B, n::B (*)(n::B)>@lam_req.cppm:13:41",
    ] {
        assert!(used.stdout.contains(needle), "missing {needle:?} in:\n{}", used.stdout);
    }
}

const COAWAIT_CARRY_BODY: &str = "\
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } void *address() const noexcept { return nullptr; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
namespace d { struct Aw {}; }
namespace x {
struct X {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 1; }
};
}
struct task {
  struct promise_type {
    task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    x::X await_transform(d::Aw) { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
inline task direct() { co_await d::Aw{}; }
template <class T> task cot(T t) { co_await t; }
";

fn assert_coawait_adl_rows(label: &str, out: &str) {
    assert!(
        out.lines().any(|l| {
            l.contains("operator  'co_await' -> (builtin) in=direct@")
                && l.contains("how=builtin adl-ns=x@")
                && l.contains("adl-cls=x::X@")
        }),
        "missing REF_BUILTIN co_await row with ADL set through {label}:\n{out}"
    );
    assert!(
        out.lines().any(|l| {
            l.contains("operator  'co_await' -> (builtin) spec=cot<d::Aw>@")
                && l.contains("how=builtin adl-ns=x@")
                && l.contains("adl-cls=x::X@")
        }),
        "missing SPEC_BUILTIN co_await row with ADL set through {label}:\n{out}"
    );
}

/// WP-3790: plain `co_await` `REF_BUILTIN` entries (with their post-`await_transform`
/// ADL set) and dependent `co_await` `SPEC_BUILTIN` rows instantiated by a consumer
/// or module importer carry cleanly through both PCH snapshots and BMI module
/// imports without any schema change.
#[test]
fn coawait_adl_carries_through_pch_and_bmi_image() {
    let dir = scratch("wp3790-coawait-carry");
    std::fs::write(dir.join("co.h"), COAWAIT_CARRY_BODY).unwrap();
    std::fs::write(dir.join("use.cpp"), "task x2 = cot(d::Aw{});\n").unwrap();

    let made_pch = kiln(
        &dir,
        &["-std=c++20", "-fkiln-written-refs", "-x", "c++-header", "co.h", "-o", "co.h.pch"],
    );
    assert_eq!(made_pch.code, 0, "{}", made_pch.stderr);
    let via_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "co.h.pch",
            "use.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    assert!(
        via_pch.stderr.contains("matches; restoring it"),
        "expected PCH snapshot restore:\n{}",
        via_pch.stderr
    );
    let via_inc = kiln(
        &dir,
        &["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs", "-include", "co.h", "use.cpp"],
    );
    assert_eq!(via_inc.code, 0, "{}", via_inc.stderr);
    assert_eq!(via_pch.stdout, via_inc.stdout, "PCH dump diverged from -include dump");
    assert_coawait_adl_rows("PCH", &via_pch.stdout);

    // Same pattern through a C++20 module import (note: BMI declaration images
    // fall back to module replay for coroutine bodies per `bmi_image/body.rs`).
    let mod_src = format!("export module co_mod;\nexport {{\n{COAWAIT_CARRY_BODY}}}\n");
    std::fs::write(dir.join("co_mod.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), "import co_mod;\ntask x2 = cot(d::Aw{});\n").unwrap();
    let made_mod = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "co_mod.cppm",
            "-o",
            "co_mod.pcm",
        ],
    );
    assert_eq!(made_mod.code, 0, "{}", made_mod.stderr);
    let via_mod = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=co_mod=co_mod.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(via_mod.code, 0, "{}", via_mod.stderr);
    assert_coawait_adl_rows("module import", &via_mod.stdout);
}

/// spec/ast.md §18.10, §18.13.7 (WP-3791): member-operator associated ADL sets
/// (both main-table and per-specialization rows, including rewritten
/// comparisons and compound assignment) survive PCH snapshot restore and BMI
/// declaration image + replay, while member-only `=`, `[]`, `()` and `->` carry
/// no ADL set.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "tests both PCH snapshot and BMI module image round-trips"
)]
fn member_operator_adl_round_trips_through_pch_and_module_image() {
    // 1. PCH snapshot round-trip.
    {
        let dir = scratch("member-oper-adl-pch");
        let hdr = "\
struct B {
  int v;
  bool operator==(B) const { return true; }
  B &operator+=(B) { return *this; }
  B &operator=(B) { return *this; }
  int operator[](int) const { return 1; }
};
namespace n1 { struct D1 : B {}; }
template <class T, class U> auto dep_eq(T x, U y) { return x == y; }
template <class T, class U> auto dep_ne(T x, U y) { return x != y; }
template <class T, class U> auto dep_aa(T &x, U y) { return x += y; }
template <class T, class U> auto dep_as(T &x, U y) { return x = y; }
inline void hdr_use(B b, n1::D1 d) {
  (void)(b == d);
  (void)(b != d);
  (void)(b += d);
  (void)(b = d);
  (void)(d[0]);
}
";
        let main = "\
void tu_use(B b, n1::D1 d) {
  (void)dep_eq(b, d);
  (void)dep_ne(b, d);
  (void)dep_aa(b, d);
  (void)dep_as(b, d);
}
";
        std::fs::write(dir.join("h.h"), hdr).unwrap();
        std::fs::write(dir.join("m.cpp"), main).unwrap();
        let plain = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-include",
                "h.h",
                "m.cpp",
            ],
        );
        assert_eq!(plain.code, 0, "{}", plain.stderr);
        let made = kiln(
            &dir,
            &["-std=c++20", "-fkiln-written-refs", "-x", "c++-header", "h.h", "-o", "h.pch"],
        );
        assert_eq!(made.code, 0, "{}", made.stderr);
        let via_pch = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.pch",
                "m.cpp",
            ],
        );
        assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
        assert!(via_pch.stderr.contains("snapshot-timing: restore"), "{}", via_pch.stderr);
        assert_eq!(via_pch.stdout, plain.stdout, "PCH dump differs from -include");
        for needle in [
            "operator  '==' -> B::operator==@h.h:3:8 in=hdr_use@h.h:13:13 how=member adl-ns=::,n1@h.h:8:11 adl-cls=B@h.h:1:8,n1::D1@h.h:8:23",
            "operator  '!=' -> B::operator==@h.h:3:8 in=hdr_use@h.h:13:13 rewritten how=member adl-ns=::,n1@h.h:8:11 adl-cls=B@h.h:1:8,n1::D1@h.h:8:23",
            "operator  '+=' -> B::operator+=@h.h:4:6 in=hdr_use@h.h:13:13 how=member adl-ns=::,n1@h.h:8:11 adl-cls=B@h.h:1:8,n1::D1@h.h:8:23",
            "operator  '==' -> B::operator==@h.h:3:8 spec=dep_eq<B, n1::D1>@h.h:9:34 how=member adl-ns=::,n1@h.h:8:11 adl-cls=B@h.h:1:8,n1::D1@h.h:8:23",
            "operator  '!=' -> B::operator==@h.h:3:8 spec=dep_ne<B, n1::D1>@h.h:10:34 rewritten how=member adl-ns=::,n1@h.h:8:11 adl-cls=B@h.h:1:8,n1::D1@h.h:8:23",
            "operator  '+=' -> B::operator+=@h.h:4:6 spec=dep_aa<B, n1::D1>@h.h:11:34 how=member adl-ns=::,n1@h.h:8:11 adl-cls=B@h.h:1:8,n1::D1@h.h:8:23",
        ] {
            assert!(via_pch.stdout.contains(needle), "missing {needle:?} in:\n{}", via_pch.stdout);
        }
        // Member-only `=` and `[]` carry no ADL set.
        for line in via_pch.stdout.lines() {
            if line.contains("operator  '='") || line.contains("operator  '['") {
                assert!(!line.contains("adl-"), "unexpected ADL set on member-only op: {line}");
            }
        }
    }

    // 2. Module BMI image & replay round-trip.
    {
        let dir = scratch("member-oper-adl-bmi");
        let mod_src = "\
export module mop;
export struct B {
  int v;
  bool operator==(B) const { return true; }
  B &operator+=(B) { return *this; }
  B &operator=(B) { return *this; }
  int operator[](int) const { return 1; }
};
export namespace n1 { struct D1 : B {}; }
export template <class T, class U> auto dep_eq(T x, U y) { return x == y; }
export template <class T, class U> auto dep_ne(T x, U y) { return x != y; }
export template <class T, class U> auto dep_aa(T &x, U y) { return x += y; }
export template <class T, class U> auto dep_as(T &x, U y) { return x = y; }
export inline void mod_use(B b, n1::D1 d) {
  (void)(b == d);
  (void)(b != d);
  (void)(b += d);
  (void)(b = d);
  (void)(d[0]);
}
";
        let imp_src = "\
import mop;
void imp_use(B b, n1::D1 d) {
  (void)dep_eq(b, d);
  (void)dep_ne(b, d);
  (void)dep_aa(b, d);
  (void)dep_as(b, d);
}
";
        std::fs::write(dir.join("mop.cppm"), mod_src).unwrap();
        std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();
        let made = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-bmi-image",
                "--precompile",
                "-fkiln-written-refs",
                "-x",
                "c++-module",
                "mop.cppm",
                "-o",
                "mop.pcm",
            ],
        );
        assert_eq!(made.code, 0, "{}", made.stderr);
        let used = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-v",
                "-fkiln-bmi-image",
                "-fkiln-dump-written-refs",
                "-fmodule-file=mop=mop.pcm",
                "imp.cpp",
            ],
        );
        assert_eq!(used.code, 0, "{}", used.stderr);
        assert!(
            used.stderr.contains("imported 'mop' from its declaration image"),
            "{}",
            used.stderr
        );
        for needle in [
            "operator  '==' -> B::operator==@mop.cppm:4:8 in=mod_use@mop.cppm:14:20 how=member adl-ns=::,n1@mop.cppm:9:18 adl-cls=B@mop.cppm:2:15,n1::D1@mop.cppm:9:30",
            "operator  '!=' -> B::operator==@mop.cppm:4:8 in=mod_use@mop.cppm:14:20 rewritten how=member adl-ns=::,n1@mop.cppm:9:18 adl-cls=B@mop.cppm:2:15,n1::D1@mop.cppm:9:30",
            "operator  '+=' -> B::operator+=@mop.cppm:5:6 in=mod_use@mop.cppm:14:20 how=member adl-ns=::,n1@mop.cppm:9:18 adl-cls=B@mop.cppm:2:15,n1::D1@mop.cppm:9:30",
            "operator  '==' -> B::operator==@mop.cppm:4:8 spec=dep_eq<B, n1::D1>@mop.cppm:10:41 how=member adl-ns=::,n1@mop.cppm:9:18 adl-cls=B@mop.cppm:2:15,n1::D1@mop.cppm:9:30",
            "operator  '!=' -> B::operator==@mop.cppm:4:8 spec=dep_ne<B, n1::D1>@mop.cppm:11:41 rewritten how=member adl-ns=::,n1@mop.cppm:9:18 adl-cls=B@mop.cppm:2:15,n1::D1@mop.cppm:9:30",
            "operator  '+=' -> B::operator+=@mop.cppm:5:6 spec=dep_aa<B, n1::D1>@mop.cppm:12:41 how=member adl-ns=::,n1@mop.cppm:9:18 adl-cls=B@mop.cppm:2:15,n1::D1@mop.cppm:9:30",
        ] {
            assert!(used.stdout.contains(needle), "missing {needle:?} in:\n{}", used.stdout);
        }
        for line in used.stdout.lines() {
            if line.contains("operator  '='") || line.contains("operator  '['") {
                assert!(!line.contains("adl-"), "unexpected ADL set on member-only op: {line}");
            }
        }
    }
}

/// spec/ast.md §18.9.2, §18.13.7 (WP-3794): `explicit(bool)` per-specialization
/// rows and synthesized guide / explicit specialization semantics survive a PCH
/// round-trip with identical dump output.
#[test]
fn explicit_bool_guides_and_specs_round_trip_through_pch() {
    let dir = scratch("expl-bool-pch");
    let hdr = "\
namespace lib {
  struct A {};
  constexpr bool operator==(A, A) { return false; }
}
template <class T> struct K { template <class U> explicit(U{} == U{}) K(U); };
template <class U> struct G { constexpr G(U) {} template <class V> constexpr G(V) {} };
template <class U> explicit(U{} == U{}) G(U) -> G<U>;
template <class T> using GA = G<T>;
template <class T> struct H { constexpr explicit(T{} == T{}) H(T) {} };
template <class T> struct HT { template <class U> constexpr explicit(U{} == U{}) HT(T, U) {} };
struct S2 { template <class U> constexpr explicit(sizeof(U) > 0) S2(U) {} };
template <> constexpr S2::S2(lib::A) {}
";
    let body = "\
K<int> k(lib::A{});
G g(lib::A{});
GA ga = lib::A{};
H h = lib::A{};
HT ht = {1, lib::A{}};
static_assert(!__is_convertible(lib::A, S2));
";
    std::fs::write(dir.join("h.h"), hdr).unwrap();
    std::fs::write(dir.join("u.cpp"), body).unwrap();
    let pch = kiln(
        &dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "u.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let direct = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "u.cpp",
        ],
    );
    assert_eq!(direct.code, 0, "{}", direct.stderr);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH dump parity");
    for needle in [
        "operator  '==' -> lib::operator==@h.h:3:18 spec=K<int>::K<lib::A>@h.h:5:71 how=adl",
        "operator  '==' -> lib::operator==@h.h:3:18 spec=<deduction guide for G><lib::A>@h.h:7:41 how=adl",
        "operator  '==' -> lib::operator==@h.h:3:18 spec=<deduction guide for GA><lib::A>@h.h:8:20 how=adl",
        "operator  '==' -> lib::operator==@h.h:3:18 spec=<deduction guide for H><lib::A>@h.h:9:62 how=adl",
        "operator  '==' -> lib::operator==@h.h:3:18 spec=H<lib::A>@h.h:9:27 how=adl",
        "operator  '==' -> lib::operator==@h.h:3:18 spec=<deduction guide for HT><int, lib::A>@h.h:10:82 how=adl",
        "operator  '==' -> lib::operator==@h.h:3:18 spec=HT<int>::HT<lib::A>@h.h:10:82 how=adl",
    ] {
        assert!(via_pch.stdout.contains(needle), "missing {needle:?} in:\n{}", via_pch.stdout);
    }
}

/// spec/ast.md §18.9.2, §18.13.7 (WP-3794): `explicit(bool)` per-specialization
/// rows and synthesized guide / explicit specialization semantics survive a
/// C++20 module declaration image (`-fkiln-bmi-image`) round-trip.
#[test]
fn explicit_bool_guides_and_specs_round_trip_through_module_image() {
    let dir = scratch("expl-bool-bmi");
    let mod_src = "\
export module expl_bool;
export namespace lib {
  struct A {};
  constexpr bool operator==(A, A) { return false; }
}
export template <class T> struct K { template <class U> explicit(U{} == U{}) K(U); };
export template <class U> struct G { constexpr G(U) {} template <class V> constexpr G(V) {} };
export template <class U> explicit(U{} == U{}) G(U) -> G<U>;
export template <class T> using GA = G<T>;
export template <class T> struct H { constexpr explicit(T{} == T{}) H(T) {} };
export template <class T> struct HT { template <class U> constexpr explicit(U{} == U{}) HT(T, U) {} };
export struct S2 { template <class U> constexpr explicit(sizeof(U) > 0) S2(U) {} };
";
    let imp_src = "\
import expl_bool;
K<int> k(lib::A{});
G g(lib::A{});
GA ga = lib::A{};
H h = lib::A{};
HT ht = {1, lib::A{}};
static_assert(!__is_convertible(lib::A, S2));
";
    std::fs::write(dir.join("expl_bool.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();
    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "expl_bool.cppm",
            "-o",
            "expl_bool.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=expl_bool=expl_bool.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(
        used.stderr.contains("imported 'expl_bool' from its declaration image"),
        "{}",
        used.stderr
    );
    for needle in [
        "operator  '==' -> lib::operator==@expl_bool.cppm:4:18 spec=K<int>::K<lib::A>@expl_bool.cppm:6:78 how=adl",
        "operator  '==' -> lib::operator==@expl_bool.cppm:4:18 spec=<deduction guide for G><lib::A>@expl_bool.cppm:8:48 how=adl",
        "operator  '==' -> lib::operator==@expl_bool.cppm:4:18 spec=<deduction guide for GA><lib::A>@expl_bool.cppm:9:27 how=adl",
        "operator  '==' -> lib::operator==@expl_bool.cppm:4:18 spec=<deduction guide for H><lib::A>@expl_bool.cppm:10:69 how=adl",
        "operator  '==' -> lib::operator==@expl_bool.cppm:4:18 spec=H<lib::A>@expl_bool.cppm:10:34 how=adl",
        "operator  '==' -> lib::operator==@expl_bool.cppm:4:18 spec=<deduction guide for HT><int, lib::A>@expl_bool.cppm:11:89 how=adl",
        "operator  '==' -> lib::operator==@expl_bool.cppm:4:18 spec=HT<int>::HT<lib::A>@expl_bool.cppm:11:89 how=adl",
    ] {
        assert!(used.stdout.contains(needle), "missing {needle:?} in:\n{}", used.stdout);
    }
}

/// spec/ast.md §18.7.4, §18.16 (WP-3885): ADL namespace bringers, looked-up
/// names, and lookup routes (including `UsingShadow`s on template
/// specializations, rewritten comparisons, and `SpecRef` rows) round-trip
/// byte-identically through a PCH snapshot.
#[test]
fn adl_routes_and_bringers_round_trip_through_pch() {
    let dir = scratch("adl-routes-pch");
    let hdr = "\
#pragma once
namespace legacy {
  namespace detail {
    template <class E> constexpr E operator|(E a, E b) { return E(unsigned(a) | unsigned(b)); }
    template <class T> constexpr bool operator==(T a, T b) { return a.v == b.v; }
  }
  using detail::operator|;
  using detail::operator==;
  enum F : unsigned { fx = 1, fy = 2 };
  struct K { int v; };
  inline namespace v1 { struct A {}; int fv1(A) { return 1; } }
  int rf(A) { return 2; }
}
template <class T> T merge(T a, T b) { return a | b; }
";
    let main = "\
#include \"h.h\"
int main() {
  auto e = legacy::fx | legacy::fy;
  bool b = legacy::K{1} != legacy::K{2};
  auto m = merge(legacy::fx, legacy::fy);
  int r = rf(legacy::A{}) + fv1(legacy::A{});
  return int(e) + int(b) + int(m) + r;
}
";
    std::fs::write(dir.join("h.h"), hdr).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();

    let direct = kiln(&dir, &["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs", "m.cpp"]);
    assert_eq!(direct.code, 0, "{}", direct.stderr);

    let pch = kiln(
        &dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);

    let via_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-include-pch",
            "h.h.pch",
            "-fkiln-dump-written-refs",
            "m.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH dump must match direct dump byte-for-byte");

    for needle in [
        "adl-bring=legacy@h.h:2:11<-legacy::F@h.h:9:8;legacy::v1@h.h:11:20<-legacy::F@h.h:9:8 routes=adl-ns(legacy@h.h:2:11->legacy::operator|@h.h:7:17)",
        "names=operator!=,operator== routes=adl-ns(legacy@h.h:2:11->legacy::operator==@h.h:8:17)",
        "spec=merge<legacy::F>@h.h:14:22 how=adl adl-ns=legacy@h.h:2:11,legacy::v1@h.h:11:20 adl-enum=legacy::F@h.h:9:8 adl-bring=legacy@h.h:2:11<-legacy::F@h.h:9:8;legacy::v1@h.h:11:20<-legacy::F@h.h:9:8 routes=adl-ns(legacy@h.h:2:11->legacy::operator|@h.h:7:17)",
        "routes=adl-ns(legacy@h.h:2:11->legacy::rf@h.h:12:7)",
        "routes=adl-ns(legacy::v1@h.h:11:20->legacy::fv1@h.h:11:42)",
    ] {
        assert!(via_pch.stdout.contains(needle), "missing {needle:?} in:\n{}", via_pch.stdout);
    }
}

/// spec/ast.md §18.7.4, §18.16 (WP-3885): ADL bringers, looked-up names, and
/// lookup routes (for entries inside the module unit as well as consumer calls
/// and instantiations of exported templates) survive a C++20 module declaration
/// image (`-fkiln-bmi-image`) round-trip.
#[test]
fn adl_routes_and_bringers_round_trip_through_module_image() {
    let dir = scratch("adl-routes-bmi");
    let mod_src = "\
export module wp3885_mod;
export namespace legacy {
  namespace detail {
    template <class E> constexpr E operator|(E a, E b) { return E(unsigned(a) | unsigned(b)); }
    template <class T> constexpr bool operator==(T a, T b) { return a.v == b.v; }
  }
  using detail::operator|;
  using detail::operator==;
  enum F : unsigned { fx = 1, fy = 2 };
  struct K { int v; };
  inline namespace v1 { struct A {}; int fv1(A) { return 1; } }
  int rf(A) { return 2; }
  struct Q { friend int operator+(Q, Q) { return 0; } };
}
export template <class T> T merge(T a, T b) { return a | b; }
export inline int in_mod() {
  return int(legacy::fx | legacy::fy) + int(legacy::K{1} != legacy::K{2}) + (legacy::Q{} + legacy::Q{});
}
";
    let imp_src = "\
import wp3885_mod;
int use_mod() {
  auto e = legacy::fx | legacy::fy;
  bool b = legacy::K{1} != legacy::K{2};
  auto m = merge(legacy::fx, legacy::fy);
  int r = rf(legacy::A{}) + fv1(legacy::A{});
  return int(e) + int(b) + int(m) + r + in_mod();
}
";
    std::fs::write(dir.join("wp3885_mod.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();

    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp3885_mod.cppm",
            "-o",
            "wp3885_mod.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);

    let used = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp3885_mod=wp3885_mod.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(
        used.stderr.contains("imported 'wp3885_mod' from its declaration image"),
        "{}",
        used.stderr
    );

    for needle in [
        "in=in_mod@wp3885_mod.cppm:16:19 how=adl adl-ns=legacy@wp3885_mod.cppm:2:18,legacy::v1@wp3885_mod.cppm:11:20 adl-enum=legacy::F@wp3885_mod.cppm:9:8 adl-bring=legacy@wp3885_mod.cppm:2:18<-legacy::F@wp3885_mod.cppm:9:8;legacy::v1@wp3885_mod.cppm:11:20<-legacy::F@wp3885_mod.cppm:9:8 routes=adl-ns(legacy@wp3885_mod.cppm:2:18->legacy::operator|@wp3885_mod.cppm:7:17)",
        "in=in_mod@wp3885_mod.cppm:16:19 rewritten how=adl adl-ns=legacy@wp3885_mod.cppm:2:18,legacy::v1@wp3885_mod.cppm:11:20 adl-cls=legacy::K@wp3885_mod.cppm:10:10 adl-bring=legacy@wp3885_mod.cppm:2:18<-legacy::K@wp3885_mod.cppm:10:10;legacy::v1@wp3885_mod.cppm:11:20<-legacy::K@wp3885_mod.cppm:10:10 names=operator!=,operator== routes=adl-ns(legacy@wp3885_mod.cppm:2:18->legacy::operator==@wp3885_mod.cppm:8:17)",
        "in=in_mod@wp3885_mod.cppm:16:19 how=adl adl-ns=legacy@wp3885_mod.cppm:2:18,legacy::v1@wp3885_mod.cppm:11:20 adl-cls=legacy::Q@wp3885_mod.cppm:13:10 adl-bring=legacy@wp3885_mod.cppm:2:18<-legacy::Q@wp3885_mod.cppm:13:10;legacy::v1@wp3885_mod.cppm:11:20<-legacy::Q@wp3885_mod.cppm:13:10 routes=adl-friend(legacy::Q@wp3885_mod.cppm:13:10->legacy::operator+@wp3885_mod.cppm:13:25)",
        "spec=merge<legacy::F>@wp3885_mod.cppm:15:29 how=adl adl-ns=legacy@wp3885_mod.cppm:2:18,legacy::v1@wp3885_mod.cppm:11:20 adl-enum=legacy::F@wp3885_mod.cppm:9:8 adl-bring=legacy@wp3885_mod.cppm:2:18<-legacy::F@wp3885_mod.cppm:9:8;legacy::v1@wp3885_mod.cppm:11:20<-legacy::F@wp3885_mod.cppm:9:8 routes=adl-ns(legacy@wp3885_mod.cppm:2:18->legacy::operator|@wp3885_mod.cppm:7:17)",
        "routes=adl-ns(legacy@wp3885_mod.cppm:2:18->legacy::rf@wp3885_mod.cppm:12:7)",
        "routes=adl-ns(legacy::v1@wp3885_mod.cppm:11:20->legacy::fv1@wp3885_mod.cppm:11:42)",
    ] {
        assert!(used.stdout.contains(needle), "missing {needle:?} in:\n{}", used.stdout);
    }
}

/// spec/ast.md §18.9.1, §18.9.4 (WP-3933): `would-be-dep` entry markers and
/// expression-site `spec-miss` entries survive a PCH snapshot round-trip
/// identically.
#[test]
fn would_be_dependent_and_expr_spec_misses_round_trip_through_pch() {
    let dir = scratch("wp3933-pch");
    let hdr = "\
int g() { return 1; }
struct Concrete { int m = 2; static constexpr int s = 3; };
struct Plain { int m = 4; int f() { return this->m + Plain::m; } };
template <class T> struct Box {
  int m = 10;
  static constexpr int s = 11;
  int f(T t) {
    Concrete c{};
    return this->m + Box::m + Box<T>::m + Box::s + Box<T>::s + c.m + ::g() + t.val;
  }
  template <class U> int mt(U u) { return this->m + Box::m + Box<T>::m + u; }
  int gl(T t) {
    return [this, t](auto x) { return this->m + Box::m + t.val + ::g() + x; }(1);
  }
};
";
    let body = "\
struct Item { int val = 1; };
int run() { Plain pl{}; Box<Item> b{}; return pl.f() + b.f(Item{}) + b.mt(1) + b.gl(Item{}); }
";
    std::fs::write(dir.join("h.h"), hdr).unwrap();
    std::fs::write(dir.join("u.cpp"), body).unwrap();
    let pch = kiln(
        &dir,
        &["-std=c++26", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "u.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let direct = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "u.cpp",
        ],
    );
    assert_eq!(direct.code, 0, "{}", direct.stderr);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH dump parity for would-be-dep");
    assert!(via_pch.stdout.contains("would-be-dep"), "expected would-be-dep:\n{}", via_pch.stdout);
    assert!(!via_pch.stdout.contains("spec-miss"), "expected zero misses:\n{}", via_pch.stdout);

    // Unrecorded prefix PCH -> consumer with recording on notes expression
    // `spec-miss` lines for the unrecorded prefix's template instantiations.
    let unrec_pch = kiln(&dir, &["-std=c++26", "-x", "c++-header", "h.h", "-o", "h_off.pch"]);
    assert_eq!(unrec_pch.code, 0, "{}", unrec_pch.stderr);
    let via_unrec = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h_off.pch",
            "u.cpp",
        ],
    );
    assert_eq!(via_unrec.code, 0, "{}", via_unrec.stderr);
    assert!(
        via_unrec
            .stdout
            .contains("spec-miss  h.h:9:80 spec=Box<Item>::f@h.h:7:7 frame=instantiation"),
        "expected expression spec-miss for `t.val` from unrecorded PCH:\n{}",
        via_unrec.stdout
    );
    assert!(
        via_unrec
            .stdout
            .contains("spec-miss  h.h:9:76 spec=Box<Item>::f@h.h:7:7 frame=instantiation"),
        "expected operator spec-miss for `+` from unrecorded PCH:\n{}",
        via_unrec.stdout
    );
}

const WP3933_MOD_SRC: &str = "\
export module wp3933m;
export int g() { return 1; }
export struct Concrete { int m = 2; static constexpr int s = 3; };
export struct Plain { int m = 4; int f() { return this->m + Plain::m; } };
export template <class T> struct Box {
  int m = 10;
  static constexpr int s = 11;
  int f(T t) {
    Concrete c{};
    return this->m + Box::m + Box<T>::m + Box::s + Box<T>::s + c.m + ::g() + t.val;
  }
  template <class U> int mt(U u) { return this->m + Box::m + Box<T>::m + u; }
  int gl(T t) {
    return [this, t](auto x) { return this->m + Box::m + t.val + ::g() + x; }(1);
  }
};
";

/// spec/ast.md §18.9.1, §18.9.4 (WP-3933): `would-be-dep` entry markers and
/// expression-site `spec-miss` backstop carry identically through a C++20
/// module declaration image (`-fkiln-bmi-image`).
#[test]
fn would_be_dependent_and_expr_spec_misses_round_trip_through_module_image() {
    let dir = scratch("wp3933-bmi");
    let imp_src = "\
import wp3933m;
struct Item { int val = 1; };
int run() { Plain pl{}; Box<Item> b{}; return pl.f() + b.f(Item{}) + b.mt(1) + b.gl(Item{}); }
";
    std::fs::write(dir.join("wp3933m.cppm"), WP3933_MOD_SRC).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();

    let made = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp3933m.cppm",
            "-o",
            "wp3933m.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_img = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp3933m=wp3933m.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp3933m' from its declaration image"),
        "{}",
        via_img.stderr
    );
    let via_replay = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp3933m=wp3933m.cppm",
            "imp.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay dump parity");
    assert!(via_img.stdout.contains("would-be-dep"), "expected would-be-dep:\n{}", via_img.stdout);
    assert!(!via_img.stdout.contains("spec-miss"), "expected zero misses:\n{}", via_img.stdout);

    // Module precompiled without written refs -> consumer with recording on
    // notes expression `spec-miss`es when instantiating its templates.
    let made_off = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "wp3933m.cppm",
            "-o",
            "wp3933m_off.pcm",
        ],
    );
    assert_eq!(made_off.code, 0, "{}", made_off.stderr);
    let via_off = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp3933m=wp3933m_off.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(via_off.code, 0, "{}", via_off.stderr);
    assert!(
        via_off.stderr.contains("imported 'wp3933m' from its declaration image"),
        "{}",
        via_off.stderr
    );
    assert!(
        via_off.stdout.contains(
            "spec-miss  wp3933m.cppm:10:80 spec=Box<Item>::f@wp3933m.cppm:8:7 frame=instantiation"
        ),
        "expected expression spec-miss from unrecorded BMI image:\n{}",
        via_off.stdout
    );
}

/// WP-4004 and WP-4536, spec/ast.md §18.16: a type name's first directive
/// path and its ordinary route survive declaration-image import, as
/// does the definition-time path of a dependent call candidate.
#[test]
fn written_directive_paths_round_trip_through_module_image() {
    let dir = scratch("reference-directive-paths-bmi");
    let src = "\
export module wp4004_paths;
export namespace api {
  namespace impl { struct Word {}; constexpr int select(int x) { return x; } }
  namespace relay { using namespace impl; }
  using namespace relay;
  inline constexpr Word word{};
  template<class T> constexpr int call(T t) { return select(t); }
}
";
    std::fs::write(dir.join("wp4004_paths.cppm"), src).unwrap();
    let consumer = dir.join("consume.cpp");
    std::fs::write(&consumer, "import wp4004_paths;\nstatic_assert(api::call(3) == 3);\n").unwrap();
    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4004_paths.cppm",
            "-o",
            "wp4004_paths.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        "-v".to_owned(),
        "-fkiln-bmi-image".to_owned(),
        "-fkiln-written-refs".to_owned(),
        format!("-fmodule-file=wp4004_paths={}", dir.join("wp4004_paths.pcm").display()),
        consumer.to_str().unwrap().to_owned(),
    ];
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let used = kiln(&dir, &arg_refs);
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(
        used.stderr.contains("imported 'wp4004_paths' from its declaration image"),
        "{}",
        used.stderr
    );
    let result = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        let refs = &fe.ast.written_refs;
        let name = |role, text| {
            refs.iter()
                .find(|(_, r)| r.role == role && fe.sm.span_text(r.range) == Some(text))
                .unwrap()
                .0
        };
        let lines = |dirs: &[kiln_ast::DeclId]| {
            dirs.iter()
                .map(|&d| fe.sm.line_col(fe.ast.decls.get(d).loc()).unwrap().line)
                .collect::<Vec<_>>()
        };
        let word = name(RefRole::Type, "Word");
        assert_eq!(refs.route_state(word), RouteState::Complete);
        assert_eq!(lines(fe.ast.udir_path(word)), [5, 4]);
        let [route] = refs.routes(word) else { panic!("Word routes: {:?}", refs.routes(word)) };
        assert!(matches!(route.kind, RouteKind::Ordinary { .. }));
        assert_eq!(lines(refs.route_udirs(route)), [5, 4]);
        assert_eq!(Some(route.found), refs.get(word).entity);
        let call = name(RefRole::Expr, "select");
        let ((_, target), path) =
            refs.pattern_udir_paths().find(|((id, _), _)| *id == call).unwrap();
        let RefUdirPath::Complete(path) = path else { panic!("candidate path: {path:?}") };
        assert_eq!(lines(refs.udir_path(&path)), [5, 4]);
        let (_, specialized) = refs
            .specs_of(call)
            .find(|(_, row)| row.entity.is_some_and(|d| fe.ast.first(d) == target))
            .unwrap();
        assert_eq!(lines(fe.ast.spec_udir_path(specialized)), [5, 4]);
    })
    .unwrap();
    assert_eq!(result.errors, 0, "{:?}", result.first_error);
    assert!(result.value.is_some());
}

/// WP-4083: `FoundDecl.found` (visible redeclaration in a reopened namespace,
/// agreeing with `Route.found`) survives both PCH snapshot restore and C++20
/// module declaration-image import.
#[test]
#[allow(clippy::too_many_lines, reason = "tests both PCH and BMI round trips of FoundDecl.found")]
fn found_decl_redecl_round_trips_through_pch_and_module_image() {
    let check_ast = |ast: &kiln_ast::Ast, sm: &kiln_source::SourceManager, shift: u32| {
        let refs = &ast.written_refs;
        let line_of = |d: kiln_ast::DeclId| sm.line_col(ast.decls.get(d).loc()).unwrap().line;
        let check_entry = |name: &str, want: &[(u32, u32)]| {
            let matches: Vec<_> = refs
                .iter()
                .filter(|(id, r)| {
                    sm.span_text(r.range) == Some(name) && refs.found_at_definition(*id).is_some()
                })
                .map(|(id, _)| id)
                .collect();
            assert!(!matches.is_empty(), "missing dependent entry for '{name}'");
            let mut saw_spec = false;
            for id in matches {
                let set = refs.found_at_definition(id).expect("found_at_definition");
                let mut got: Vec<(u32, u32)> =
                    set.decls.iter().map(|fd| (line_of(fd.decl), line_of(fd.found))).collect();
                got.sort_unstable();
                let shifted: Vec<(u32, u32)> =
                    want.iter().map(|&(a, b)| (a + shift, b + shift)).collect();
                assert_eq!(got, shifted, "FoundDecl mismatch for '{name}'");
                for (_, sr) in refs.specs_of(id) {
                    saw_spec = true;
                    for rt in refs.spec_routes(sr) {
                        if matches!(rt.kind, RouteKind::Ordinary { .. }) {
                            let key = ast.first(ast.strip_shadow(rt.found));
                            let fd = set.decls.iter().find(|fd| fd.decl == key).expect("in set");
                            assert_eq!(
                                fd.found, rt.found,
                                "FoundDecl.found != Route.found for '{name}'"
                            );
                        }
                    }
                }
            }
            assert!(saw_spec, "expected at least one SpecRef for '{name}'");
        };
        check_entry("f", &[(2, 9), (3, 10)]);
        check_entry("ft", &[(4, 11)]);
        check_entry("+", &[(6, 12)]);
    };

    // 1. PCH round trip.
    let dir_pch = scratch("wp4083_pch");
    let hdr = "\
namespace N {
  int f(int);
  int f(double);
  template <class T> int ft(T);
  struct Box { int x; };
  int operator+(Box, Box);
}
namespace N {
  int f(int x) { return x; }
  int f(double x) { return (int)x; }
  template <class T> int ft(T x) { return (int)x; }
  int operator+(Box a, Box b) { return a.x + b.x; }
}
using namespace N;
template <class T> int run_tpl(T t) {
  return f(t) + ft<T>(t);
}
template <class T> int run_op(T a, T b) {
  return a + b;
}
";
    let hdr_path = dir_pch.join("wp4083.h");
    std::fs::write(&hdr_path, format!("#pragma once\n{hdr}")).unwrap();
    let pch_path = dir_pch.join("wp4083.pch");
    let made_pch = kiln(
        &dir_pch,
        &[
            "-std=c++20",
            "-fkiln-written-refs",
            "-x",
            "c++-header",
            hdr_path.to_str().unwrap(),
            "-o",
            pch_path.to_str().unwrap(),
        ],
    );
    assert_eq!(made_pch.code, 0, "{}", made_pch.stderr);
    let main_pch = dir_pch.join("use.cpp");
    std::fs::write(
        &main_pch,
        "#include \"wp4083.h\"\nint entry() { return run_tpl(1) + run_op(N::Box{2}, N::Box{3}); }\n",
    )
    .unwrap();
    let direct_dump =
        kiln(&dir_pch, &["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs", "use.cpp"]);
    assert_eq!(direct_dump.code, 0, "{}", direct_dump.stderr);
    let pch_dump = kiln(
        &dir_pch,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-include-pch",
            pch_path.to_str().unwrap(),
            "-fkiln-dump-written-refs",
            "use.cpp",
        ],
    );
    assert_eq!(pch_dump.code, 0, "{}", pch_dump.stderr);
    assert_eq!(pch_dump.stdout, direct_dump.stdout, "PCH dump must match direct include");
    assert!(
        pch_dump.stdout.contains("def=N::f@wp4083.h:3:7 found=N::f@wp4083.h:10:7"),
        "{}",
        pch_dump.stdout
    );
    assert!(
        pch_dump.stdout.contains("def=N::f@wp4083.h:4:7 found=N::f@wp4083.h:11:7"),
        "{}",
        pch_dump.stdout
    );
    assert!(
        pch_dump.stdout.contains("def=N::ft@wp4083.h:5:26 found=N::ft@wp4083.h:12:26"),
        "{}",
        pch_dump.stdout
    );
    assert!(
        pch_dump.stdout.contains("def=N::operator+@wp4083.h:7:7 found=N::operator+@wp4083.h:13:7"),
        "{}",
        pch_dump.stdout
    );
    let direct_args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        "-fkiln-written-refs".to_owned(),
        main_pch.to_str().unwrap().to_owned(),
    ];
    let r_direct = run_front_end("kiln++", &direct_args, FrontEndOptions::default(), |fe| {
        check_ast(fe.ast, fe.sm, 1);
    })
    .unwrap();
    assert_eq!(r_direct.errors, 0, "{:?}", r_direct.first_error);
    assert!(r_direct.value.is_some());

    // 2. C++20 module declaration-image round trip.
    let dir_bmi = scratch("wp4083_bmi");
    let mod_src = format!("export module wp4083_mod;\nexport {{\n{hdr}}}\n");
    std::fs::write(dir_bmi.join("wp4083_mod.cppm"), mod_src).unwrap();
    let made_bmi = kiln(
        &dir_bmi,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4083_mod.cppm",
            "-o",
            "wp4083_mod.pcm",
        ],
    );
    assert_eq!(made_bmi.code, 0, "{}", made_bmi.stderr);
    let consumer = dir_bmi.join("use.cpp");
    std::fs::write(
        &consumer,
        "import wp4083_mod;\nint entry() { return run_tpl(1) + run_op(N::Box{2}, N::Box{3}); }\n",
    )
    .unwrap();
    let bmi_args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        "-v".to_owned(),
        "-fkiln-bmi-image".to_owned(),
        "-fkiln-written-refs".to_owned(),
        format!("-fmodule-file=wp4083_mod={}", dir_bmi.join("wp4083_mod.pcm").display()),
        consumer.to_str().unwrap().to_owned(),
    ];
    let bmi_refs: Vec<&str> = bmi_args.iter().map(String::as_str).collect();
    let used_bmi = kiln(&dir_bmi, &bmi_refs);
    assert_eq!(used_bmi.code, 0, "{}", used_bmi.stderr);
    assert!(
        used_bmi.stderr.contains("imported 'wp4083_mod' from its declaration image"),
        "{}",
        used_bmi.stderr
    );
    let r_bmi = run_front_end("kiln++", &bmi_args, FrontEndOptions::default(), |fe| {
        // Lines shifted +2 by `export module wp4083_mod;\nexport {\n`.
        check_ast(fe.ast, fe.sm, 2);
    })
    .unwrap();
    assert_eq!(r_bmi.errors, 0, "{:?}", r_bmi.first_error);
    assert!(r_bmi.value.is_some());
}

/// A lookup in an imported member-pointer type reaches both the alias
/// key and the ordinary specialization rows.
#[test]
fn member_pointer_qualifier_round_trips_through_module_image() {
    let dir = scratch("member-pointer-qualifier-image");
    std::fs::write(
        dir.join("member_ptr.cppm"),
        "\
export module member_ptr;
export struct S { struct X { int m; }; };
export template<class T> using Ptr = int T::X::*;
export template<class T> int T::X::* select(int);
",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "import member_ptr;\nstatic_assert(__is_same(Ptr<S>, decltype(select<S>(0))));\n",
    )
    .unwrap();
    let flags = ["-std=c++20", "-fkiln-bmi-image", "-fkiln-written-ref-keys"];
    let bmi = ["--precompile", "member_ptr.cppm", "-o", "member_ptr.pcm"];
    let built = kiln(&dir, &[&flags[..], &bmi[..]].concat());
    assert_eq!(built.code, 0, "{}", built.stderr);

    let consumer = [
        "-v",
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=member_ptr=member_ptr.pcm",
        "use.cpp",
    ];
    let imported = kiln(&dir, &[&flags[..], &consumer[..]].concat());
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    assert!(
        imported.stderr.contains("imported 'member_ptr' from its declaration image"),
        "{}",
        imported.stderr
    );
    let dump = imported.stdout;
    assert!(dump.contains("nns  'X' -> S::X@member_ptr.cppm:2:26 key=alias:Ptr"), "{dump}");
    assert!(dump.contains("nns  'X' -> S::X@member_ptr.cppm:2:26 spec=select<S>"), "{dump}");
    assert!(dump.contains("rows=1 unaccounted=0"), "{dump}");
    assert!(!dump.contains("spec-miss"), "{dump}");
}

const QUAL_PATH_SOURCE: &str = "\
namespace RouteRoot {
  inline namespace v1 {
    namespace Impl {
      inline namespace v2 {
        struct Word {};
        constexpr int pick(int x) { return x; }
      }
    }
    using namespace Impl;
  }
}
namespace RouteAlias = RouteRoot;
inline RouteAlias::Word word{};
inline int call_pick() { return RouteAlias::pick(3); }
namespace RouteRoot { inline int call_ordinary() { return pick(4); } }
";

#[test]
fn namespace_lookup_paths_round_trip_through_pch() {
    let dir = scratch("namespace-paths-pch");
    std::fs::write(dir.join("h.h"), format!("#pragma once\n{QUAL_PATH_SOURCE}")).unwrap();
    std::fs::write(dir.join("main.cpp"), "#include \"h.h\"\n").unwrap();
    let parsed =
        kiln(&dir, &["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs", "main.cpp"]);
    assert_eq!(parsed.code, 0, "{}", parsed.stderr);
    let built = kiln(
        &dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.h.pch"],
    );
    assert_eq!(built.code, 0, "{}", built.stderr);
    let restored = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-include-pch",
            "h.h.pch",
            "-fkiln-dump-written-refs",
            "main.cpp",
        ],
    );
    assert_eq!(restored.code, 0, "{}", restored.stderr);
    assert!(restored.stderr.contains("snapshot matches; restoring it"), "{}", restored.stderr);
    assert_eq!(restored.stdout, parsed.stdout);
    for (token, route) in [
        ("'Word' ->", "routes=qual(RouteRoot@"),
        ("'pick' ->", "routes=qual(RouteRoot@"),
        ("'pick' ->", "routes=ord(RouteRoot@"),
    ] {
        let line = restored
            .stdout
            .lines()
            .find(|line| line.contains(token) && line.contains(route))
            .unwrap();
        let (_, steps) = line.split_once(",steps=").unwrap();
        let (steps, _) = steps.split_once("->").unwrap();
        let names =
            steps.split('>').map(|step| step.split_once('@').unwrap().0).collect::<Vec<_>>();
        assert_eq!(
            names,
            ["inline:RouteRoot::v1", "udir:RouteRoot::Impl", "inline:RouteRoot::Impl::v2",]
        );
    }
}

#[test]
fn namespace_lookup_paths_round_trip_through_module_image() {
    let dir = scratch("namespace-paths-bmi");
    let module = "wp4142_paths";
    let source = format!("export module {module};\nexport {{\n{QUAL_PATH_SOURCE}}}\n");
    std::fs::write(dir.join("wp4142_paths.cppm"), source).unwrap();
    let consumer = dir.join("main.cpp");
    std::fs::write(&consumer, format!("import {module};\n")).unwrap();
    let built = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4142_paths.cppm",
            "-o",
            "wp4142_paths.pcm",
        ],
    );
    assert_eq!(built.code, 0, "{}", built.stderr);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        "-v".to_owned(),
        "-fkiln-bmi-image".to_owned(),
        "-fkiln-written-refs".to_owned(),
        format!("-fmodule-file={module}={}", dir.join("wp4142_paths.pcm").display()),
        consumer.to_str().unwrap().to_owned(),
    ];
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let imported = kiln(&dir, &words);
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    assert!(
        imported.stderr.contains("imported 'wp4142_paths' from its declaration image"),
        "{}",
        imported.stderr
    );

    let result = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let refs = &ast.written_refs;
        let name = |d| ast.symbols().as_str(ast.decls.get(d).name().as_ident().unwrap());
        for (role, text, qualified) in [
            (RefRole::Type, "Word", true),
            (RefRole::Expr, "pick", true),
            (RefRole::Expr, "pick", false),
        ] {
            let (id, row) = refs
                .iter()
                .find(|(_, r)| {
                    r.role == role
                        && fe.sm.span_text(r.range) == Some(text)
                        && qualified == (r.qualifier.link() != QualLink::None)
                })
                .unwrap();
            assert_eq!(refs.route_state(id), RouteState::Complete);
            let [route] = refs.routes(id) else { panic!("routes: {:?}", refs.routes(id)) };
            let ns = match route.kind {
                RouteKind::Qualified { ns, .. } if qualified => ns,
                RouteKind::Ordinary { scope, .. } if !qualified => scope,
                _ => panic!("route: {route:?}"),
            };
            assert_eq!(name(ns), "RouteRoot");
            assert_eq!(Some(route.found), row.found.or(row.entity));
            let [QualStep::Inline(v1), QualStep::Udir(via), QualStep::Inline(v2)] =
                ast.qual_steps(route)
            else {
                panic!("steps: {:?}", ast.qual_steps(route));
            };
            let (holder, target) = ast.using_directive_scopes(*via).unwrap();
            assert_eq!((*v1, name(*v1), name(target), name(*v2)), (holder, "v1", "Impl", "v2"));
            if !qualified {
                assert_eq!(refs.route_udirs(route), &[*via]);
            }
        }
    })
    .unwrap();
    assert_eq!(result.errors, 0, "{:?}", result.first_error);
    assert!(result.value.is_some());
}

/// WP-4145, WP-4146, WP-4147: constrained deduced lambda return types,
/// qualified friend trailing return types referencing private members, and
/// dependent base constructor mem-initializers carry identically through PCH
/// snapshots with zero `spec-miss`.
#[test]
fn p1_lambda_friend_mem_init_round_trip_through_pch() {
    let dir = scratch("p1-written-refs-pch");
    let header = "\
struct Bx {};
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class T, class U> concept C = sizeof(U) > 0;
template <class T> int fl() { auto l = [](auto x) -> C<typename T::X> auto { return x; }; return l(1); }
namespace legacy {
  template <class T> auto peek(const T &t) -> decltype(t.secret) { return t.secret; }
}
namespace acme {
  class Mine {
    int secret = 1;
    template <class T> friend auto legacy::peek(const T &t) -> decltype(t.secret);
  };
}
struct T1 { struct Bx { Bx(int) {} }; };
template <class T> struct Der : T::Bx { Der() : T::Bx(1) {} };
";
    let body = "\
int use() {
  Der<T1> d;
  (void)d;
  return fl<n::S>() + legacy::peek(acme::Mine());
}
";
    std::fs::write(dir.join("p1.h"), header).unwrap();
    std::fs::write(dir.join("main_inc.cpp"), format!("#include \"p1.h\"\n{body}")).unwrap();
    std::fs::write(dir.join("main_pch.cpp"), format!("\n{body}")).unwrap();

    let direct = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "main_inc.cpp",
        ],
    );
    assert_eq!(direct.code, 0, "{}", direct.stderr);
    assert!(!direct.stdout.contains("spec-miss"), "unexpected spec-miss:\n{}", direct.stdout);

    let pch = kiln(
        &dir,
        &["-std=c++20", "-fkiln-written-refs", "-x", "c++-header", "p1.h", "-o", "p1.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "p1.pch",
            "main_pch.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH vs direct dump parity");
}

/// WP-4146, WP-4147: constrained deduced lambda return types and dependent
/// base constructor mem-initializers carry identically through BMI declaration
/// images with zero `spec-miss`.
#[test]
fn p1_lambda_and_mem_init_round_trip_through_module_image() {
    let dir = scratch("p1-written-refs-bmi");
    let img_header = "\
struct Bx {};
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class T, class U> concept C = sizeof(U) > 0;
template <class T> int fl() { auto l = [](auto x) -> C<typename T::X> auto { return x; }; return l(1); }
struct T1 { struct Bx { Bx(int) {} }; };
template <class T> struct Der : T::Bx { Der() : T::Bx(1) {} };
";
    let img_body = "\
int use() {
  Der<T1> d;
  (void)d;
  return fl<n::S>();
}
";
    let mod_src = format!("export module wp4145_p1;\nexport {{\n{img_header}}}\n");
    std::fs::write(dir.join("wp4145_p1.cppm"), &mod_src).unwrap();
    std::fs::write(dir.join("main_mod.cpp"), format!("import wp4145_p1;\n{img_body}")).unwrap();

    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4145_p1.cppm",
            "-o",
            "wp4145_p1.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_img = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4145_p1=wp4145_p1.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp4145_p1' from its declaration image"),
        "{}",
        via_img.stderr
    );
    let via_replay = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4145_p1=wp4145_p1.cppm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay dump parity");
    assert!(!via_img.stdout.contains("spec-miss"), "unexpected spec-miss:\n{}", via_img.stdout);
}

const WP4236_USING_DECL_BODY: &str = "\
namespace legacy { namespace a { inline int f(int){return 1;} } }
namespace legacy { namespace a { inline int f(long){return 2;} } }
namespace legacy { namespace b { inline int g(){return 3;} enum class Color { red, blue }; } }
namespace legacy { using a::f; using a::f, b::g; using enum b::Color; }
";

#[test]
fn wp4236_using_decl_routes_and_using_enum_round_trip_through_pch() {
    let dir = scratch("wp4236-using-decl-pch");
    let hdr = dir.join("hdr.h");
    let pch = dir.join("hdr.pch");
    let tu = dir.join("tu.cpp");
    std::fs::write(&hdr, format!("#pragma once\n{WP4236_USING_DECL_BODY}")).unwrap();
    std::fs::write(
        &tu,
        "namespace legacy { inline int h() { return f(1L) + g() + static_cast<int>(red); } }\n",
    )
    .unwrap();
    for keys in [false, true] {
        let mut build_args = vec!["-std=c++20", "-fkiln-written-refs"];
        if keys {
            build_args.push("-fkiln-written-ref-keys");
        }
        build_args.extend(["-x", "c++-header", hdr.to_str().unwrap(), "-o", pch.to_str().unwrap()]);
        let build = kiln(&dir, &build_args);
        assert_eq!(build.code, 0, "pch build (keys={keys}):\n{}", build.stderr);

        let mut direct_args = vec!["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs"];
        let mut snap_args = vec!["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs"];
        if keys {
            direct_args.push("-fkiln-written-ref-keys");
            snap_args.push("-fkiln-written-ref-keys");
        }
        direct_args.extend(["-include", hdr.to_str().unwrap(), tu.to_str().unwrap()]);
        snap_args.extend(["-include-pch", pch.to_str().unwrap(), tu.to_str().unwrap()]);
        let direct = kiln(&dir, &direct_args);
        assert_eq!(direct.code, 0, "direct (keys={keys}):\n{}", direct.stderr);
        let snap = kiln(&dir, &snap_args);
        assert_eq!(snap.code, 0, "pch snap (keys={keys}):\n{}", snap.stderr);
        assert!(snap.stderr.contains("snapshot-timing: restore"), "{}", snap.stderr);
        assert_eq!(direct.stdout, snap.stdout, "PCH dump mismatch (keys={keys})");
    }
}

#[test]
fn wp4236_using_decl_routes_and_using_enum_round_trip_through_bmi() {
    use kiln_ast::decl::DeclKind;
    let dir = scratch("wp4236-using-decl-bmi");
    let module = "wp4236_using";
    std::fs::write(
        dir.join("wp4236_using.cppm"),
        format!("export module {module};\nexport {{\n{WP4236_USING_DECL_BODY}}}\n"),
    )
    .unwrap();
    let imp = dir.join("imp.cpp");
    std::fs::write(
        &imp,
        format!(
            "import {module};\nnamespace legacy {{ inline int h() {{ return f(1L) + g() + static_cast<int>(red); }} }}\n"
        ),
    )
    .unwrap();
    let built = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4236_using.cppm",
            "-o",
            "wp4236_using.pcm",
        ],
    );
    assert_eq!(built.code, 0, "bmi build:\n{}", built.stderr);
    for keys in [false, true] {
        let mut args = vec![
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            "-fkiln-bmi-image".to_owned(),
            "-fkiln-written-refs".to_owned(),
            format!("-fmodule-file={module}={}", dir.join("wp4236_using.pcm").display()),
            imp.to_str().unwrap().to_owned(),
        ];
        if keys {
            args.push("-fkiln-written-ref-keys".to_owned());
        }
        let result = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let sm = fe.sm;
            let using_f_rows: Vec<_> = refs
                .iter()
                .filter(|(_, r)| r.role == RefRole::UsingDecl && sm.span_text(r.range) == Some("f"))
                .collect();
            assert_eq!(using_f_rows.len(), 2, "two using a::f declarators");
            for &(id, r) in &using_f_rows {
                let holder = r.enclosing.expect("using a::f holder");
                assert_eq!(ast.decls.get(holder).kind(), DeclKind::Using);
                assert_eq!(refs.route_state(id), RouteState::Complete);
                let routes = refs.routes(id);
                assert_eq!(routes.len(), 2, "both split-namespace overloads preserved across BMI");
                assert!(
                    routes.iter().all(|rt| refs.route_selected(id, rt)),
                    "both routes selected after BMI restore (keys={keys})"
                );
            }
            let (enum_id, enum_ref) = refs
                .iter()
                .find(|(_, r)| {
                    r.role == RefRole::UsingDecl && sm.span_text(r.range) == Some("Color")
                })
                .expect("using enum Color row preserved across BMI");
            let ue = enum_ref.enclosing.expect("using enum holder");
            assert_eq!(ast.decls.get(ue).kind(), DeclKind::UsingEnum);
            assert!(refs.routes(enum_id).iter().all(|rt| refs.route_selected(enum_id, rt)));
        })
        .unwrap();
        assert_eq!(result.errors, 0, "{:?}", result.first_error);
        assert!(result.value.is_some());
    }
}

const WP4235_BODY: &str = "\
namespace ns {
  struct Host {
    friend struct FC;
    friend struct ns::FC;
    friend struct L::InlineFC;
  };
}
int use_all() { return ns::tv<int> + L::itv<int>; }
";

/// WP-4235: qualified routes for redeclared variable template-ids (including
/// entities inside an inline namespace whose qualified definition uses the
/// outer namespace) and `friend struct` rows naming existing classes carry
/// identically across direct compile, PCH snapshot, and PCH replay.
#[test]
fn wp4235_redeclared_var_template_and_inline_ns_routes_carry_through_pch() {
    let dir = scratch("wp4235-carry-pch");
    let hdr = "\
namespace ns {
  template <class T> extern T tv;
  struct FC;
}
template <class T> T ns::tv = T(1);
namespace L {
  inline namespace v1 {
    template <class T> extern T itv;
    struct InlineFC;
  }
}
template <class T> T L::itv = T(2);
";
    std::fs::write(dir.join("wp4235.h"), hdr).unwrap();
    std::fs::write(dir.join("direct.cpp"), format!("#include \"wp4235.h\"\n{WP4235_BODY}"))
        .unwrap();
    std::fs::write(dir.join("main.cpp"), format!("\n{WP4235_BODY}")).unwrap();

    let direct = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "direct.cpp",
        ],
    );
    assert_eq!(direct.code, 0, "{}", direct.stderr);
    assert!(
        direct.stdout.contains("routes=qual(L@") && direct.stdout.contains("steps=inline:L::v1@"),
        "expected inline-namespace qualified route for L::itv / L::InlineFC:\n{}",
        direct.stdout
    );
    assert!(
        !direct.stdout.contains("routes=incomplete"),
        "unexpected incomplete route:\n{}",
        direct.stdout
    );

    let pch = kiln(
        &dir,
        &["-std=c++20", "-fkiln-written-refs", "-x", "c++-header", "wp4235.h", "-o", "wp4235.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let snap = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-include-pch",
            "wp4235.pch",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "main.cpp",
        ],
    );
    assert_eq!(snap.code, 0, "{}", snap.stderr);
    let replay = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fno-kiln-pch-snapshot",
            "-include-pch",
            "wp4235.pch",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "main.cpp",
        ],
    );
    assert_eq!(replay.code, 0, "{}", replay.stderr);
    assert_eq!(snap.stdout, replay.stdout, "PCH snapshot vs replay dump parity");
    assert!(!snap.stdout.contains("routes=incomplete"), "PCH incomplete route:\n{}", snap.stdout);
}

/// WP-4235: same redeclared variable-template and inline-namespace routes
/// carry identically through BMI declaration image vs replay.
#[test]
fn wp4235_redeclared_var_template_and_inline_ns_routes_carry_through_bmi() {
    let dir = scratch("wp4235-carry-bmi");
    let mod_src = "\
export module wp4235_mod;
export namespace ns {
  template <class T> extern T tv;
  struct FC;
}
export template <class T> T ns::tv = T(1);
export namespace L {
  inline namespace v1 {
    template <class T> extern T itv;
    struct InlineFC;
  }
}
export template <class T> T L::itv = T(2);
";
    std::fs::write(dir.join("wp4235_mod.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("main_mod.cpp"), format!("import wp4235_mod;\n{WP4235_BODY}")).unwrap();

    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4235_mod.cppm",
            "-o",
            "wp4235_mod.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_img = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4235_mod=wp4235_mod.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp4235_mod' from its declaration image"),
        "{}",
        via_img.stderr
    );
    let via_replay = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4235_mod=wp4235_mod.cppm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay dump parity");
    assert!(
        via_img.stdout.contains("routes=qual(L@") && via_img.stdout.contains("steps=inline:L::v1@"),
        "expected inline-namespace qualified route in BMI:\n{}",
        via_img.stdout
    );
    assert!(
        !via_img.stdout.contains("routes=incomplete"),
        "BMI incomplete route:\n{}",
        via_img.stdout
    );
}

fn assert_complete_partial_accounts(dump: &str, expected_misses: &[&str]) {
    let misses: Vec<_> = dump.lines().filter(|line| line.starts_with("spec-miss  ")).collect();
    assert_eq!(misses, expected_misses, "{dump}");
    for line in dump.lines().filter(|line| line.starts_with("keys  ") && line.contains("rows=")) {
        // A partial specialization that does not match leaves its first
        // argument out (WP-5745).
        if line.contains(" key=partial:PTtp@") && line.contains("LongHolder<") {
            assert!(no_cert(line).ends_with(" unaccounted=1 failed"), "{line}\n{dump}");
            continue;
        }
        assert!(line.contains("unaccounted=0"), "non-zero unaccounted:\n{line}\n{dump}");
    }
}

/// WP-4255 & WP-4256: partial-specialization TTP heads and dependent field
/// designators round-trip identically through PCH snapshot and replay with
/// `-fkiln-written-ref-keys`, preserving successful accounts, failed
/// records, and uncovered misses.
#[test]
fn wp4255_wp4256_round_trip_through_pch() {
    let pch_hdr = "\
template <class...> using void_t = void;
struct Inner { int b; };
struct Agg { int a; Inner inner; };
struct S1 {
  struct X { template <class U> struct Z { using type = U; }; };
  static constexpr int k = 1;
};
struct S2 {
  struct X { template <class U> struct Z { using type = U; }; };
  static constexpr int k = 2;
};
template <int *> struct IntHolder {};
template <long *> struct LongHolder {};

template <class T, class Q> struct PTtp { static constexpr int v = 0; };
template <class T, template <typename T::X::template Z<int>::type *> class TT>
struct PTtp<T, TT<nullptr>> { static constexpr int v = 1; };

template <class T, class Q> constexpr int var_ttp = 0;
template <class T, template <typename T::X::template Z<int>::type *> class TT>
constexpr int var_ttp<T, TT<nullptr>> = 1;

template <class T, class = void> struct PDesig { static constexpr int v = 0; };
template <class T>
struct PDesig<T, void_t<decltype(Agg{.a = T::k, .inner = {.b = T::k}})>> {
  static constexpr int v = 1;
};

template <class T, class = void> struct PDepAgg { static constexpr int v = 0; };
template <class T> struct PDepAgg<T, void_t<decltype(T{.a = 1})>> {
  static constexpr int v = 1;
};

template <class T> T make_agg(int x) { return T{.a = x}; }

static_assert(PTtp<S1, IntHolder<nullptr>>::v == 1);
static_assert(PTtp<S1, LongHolder<nullptr>>::v == 0);
static_assert(var_ttp<S1, IntHolder<nullptr>> == 1);
static_assert(PDesig<S1>::v == 1);
static_assert(PDepAgg<Agg>::v == 1);
static_assert(PDepAgg<int>::v == 0);
inline Agg pre_agg = make_agg<Agg>(1);
";
    let pch_user = "\
static_assert(PTtp<S2, IntHolder<nullptr>>::v == 1);
static_assert(PTtp<S2, LongHolder<nullptr>>::v == 0);
static_assert(var_ttp<S2, IntHolder<nullptr>> == 1);
static_assert(PDesig<S2>::v == 1);
Agg post_agg = make_agg<Agg>(2);
";

    let pch_dir = scratch("wp4255-wp4256-pch");
    std::fs::write(pch_dir.join("h.h"), pch_hdr).unwrap();
    std::fs::write(pch_dir.join("main.cpp"), pch_user).unwrap();
    let pch = kiln(
        &pch_dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-ref-keys", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "main.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let via_direct = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "main.cpp",
        ],
    );
    assert_eq!(via_direct.code, 0, "{}", via_direct.stderr);
    assert_eq!(via_pch.stdout, via_direct.stdout, "PCH snapshot vs replay parity");
    // WP-4979: the failed `PDepAgg<int>` designator commits a failed partial
    // key with an unresolved row instead of a `discarded-no-key` miss.
    assert_complete_partial_accounts(&via_pch.stdout, &[]);
    for needle in [
        "designator  'a' -> Agg::a@",
        "designator  'inner' -> Agg::inner@",
        "designator  'b' -> Inner::b@",
        "key=partial:PTtp@",
        "key=partial:PTtp@h.h:17:8<S1, LongHolder<(long *)nullptr>> fail=mismatch",
        "key=partial:PTtp@h.h:17:8<S2, LongHolder<(long *)nullptr>> fail=mismatch",
        "key=partial:var_ttp@",
        "key=partial:PDesig@",
        "key=partial:PDepAgg@",
        "h.h:30:57-30:58  designator  'a' -> (unresolved) key=partial:PDepAgg@h.h:30:27<int, void> failed",
        "spec=make_agg<Agg>@",
    ] {
        assert!(via_pch.stdout.contains(needle), "PCH missing {needle:?} in:\n{}", via_pch.stdout);
    }
}

const WP4255_WP4256_BMI_DECLS: &str = "\
template <class...> using void_t = void;
struct Inner { int b; };
struct Agg { int a; Inner inner; };
struct Agg2 { int a; };
struct S1 {
  struct X { template <class U> struct Z { using type = U; }; };
  static constexpr int k = 1;
};
struct S2 {
  struct X { template <class U> struct Z { using type = U; }; };
  static constexpr int k = 2;
};
template <int> struct IntHolder {};

template <class T, class Q> struct PTtp { static constexpr int v = 0; };
template <class T, template <typename T::X::template Z<int>::type> class TT>
struct PTtp<T, TT<0>> { static constexpr int v = 1; };

template <class T, class Q> constexpr int var_ttp = 0;
template <class T, template <typename T::X::template Z<int>::type> class TT>
constexpr int var_ttp<T, TT<0>> = 1;

template <class T, class = void> struct PDesig { static constexpr int v = 0; };
template <class T>
struct PDesig<T, void_t<decltype(Agg{.a = T{}, .inner = {.b = T{}}})>> {
  static constexpr int v = 1;
};

template <class T, class = void> struct PDepAgg { static constexpr int v = 0; };
template <class T> struct PDepAgg<T, void_t<decltype(T{.a = 1})>> {
  static constexpr int v = 1;
};

template <class T> Agg make_desig() { return Agg{.a = T::k, .inner = {.b = T::k}}; }
template <class T> T make_agg(int x) { return T{.a = x}; }

inline constexpr int pre_desig = PDesig<int>::v;
inline constexpr int pre_depagg1 = PDepAgg<Agg>::v;
inline constexpr int pre_depagg0 = PDepAgg<int>::v;
inline Agg pre_d = make_desig<S1>();
inline Agg pre_a = make_agg<Agg>(1);
";

const WP4255_WP4256_BMI_USER: &str = "\
static_assert(PTtp<S1, IntHolder<0>>::v == 1);
static_assert(PTtp<S2, IntHolder<0>>::v == 1);
static_assert(var_ttp<S1, IntHolder<0>> == 1);
static_assert(var_ttp<S2, IntHolder<0>> == 1);
static_assert(PDesig<short>::v == 1);
static_assert(PDepAgg<Agg2>::v == 1);
Agg post_d = make_desig<S2>();
Agg2 post_a = make_agg<Agg2>(2);
";

/// WP-4255 & WP-4256: partial-specialization TTP heads and dependent field
/// designators round-trip identically through BMI declaration-image and source
/// replay with `-fkiln-written-ref-keys`, preserving successful accounts
/// and failed match keys.
#[test]
fn wp4255_wp4256_round_trip_through_module_image() {
    let bmi_dir = scratch("wp4255-wp4256-bmi");
    let mod_src = format!("export module wp4255_m;\nexport {{\n{WP4255_WP4256_BMI_DECLS}}}\n");
    std::fs::write(bmi_dir.join("wp4255_m.cppm"), &mod_src).unwrap();
    std::fs::write(
        bmi_dir.join("main_mod.cpp"),
        format!("import wp4255_m;\n{WP4255_WP4256_BMI_USER}"),
    )
    .unwrap();
    let made = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "wp4255_m.cppm",
            "-o",
            "wp4255_m.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_img = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4255_m=wp4255_m.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp4255_m' from its declaration image"),
        "{}",
        via_img.stderr
    );
    let via_replay = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4255_m=wp4255_m.cppm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay parity");
    // WP-4979: the failed `PDepAgg<int>` designator commits a failed partial
    // key with an unresolved row instead of a `discarded-no-key` miss.
    assert_complete_partial_accounts(&via_img.stdout, &[]);
    for needle in [
        "designator  'a' -> Agg::a@",
        "designator  'inner' -> Agg::inner@",
        "designator  'b' -> Inner::b@",
        "key=partial:PTtp@",
        "key=partial:var_ttp@",
        "key=partial:PDesig@",
        "key=partial:PDepAgg@",
        "wp4255_m.cppm:32:57-32:58  designator  'a' -> (unresolved) key=partial:PDepAgg@wp4255_m.cppm:32:27<int, void> failed",
        "spec=make_agg<Agg>@",
        "spec=make_desig<S2>@",
        "spec=make_agg<Agg2>@",
        "designator  'a' -> Agg2::a@",
    ] {
        assert!(via_img.stdout.contains(needle), "BMI missing {needle:?} in:\n{}", via_img.stdout);
    }
}

const ANON_UNION_ROUTE_SOURCE: &str = "\
namespace legacy {
  static union {
    int au;
    struct { int nested; };
  };
  inline int ua() { return au + nested; }
}
namespace {
  union { int hidden_au; };
  int uh() { return hidden_au; }
}
int use_anon() { return legacy::au + legacy::nested + legacy::ua() + uh() + hidden_au + ::hidden_au; }
";

/// WP-4290: namespace-scope anonymous-union routes (`QualStep::AnonRecord`)
/// round-trip identically through PCH snapshots and restore.
#[test]
fn anon_union_routes_round_trip_through_pch() {
    let dir = scratch("anon-union-routes-pch");
    std::fs::write(dir.join("h.h"), format!("#pragma once\n{ANON_UNION_ROUTE_SOURCE}")).unwrap();
    std::fs::write(dir.join("main.cpp"), "#include \"h.h\"\n").unwrap();
    let parsed =
        kiln(&dir, &["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs", "main.cpp"]);
    assert_eq!(parsed.code, 0, "{}", parsed.stderr);
    let built = kiln(
        &dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.h.pch"],
    );
    assert_eq!(built.code, 0, "{}", built.stderr);
    let restored = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-include-pch",
            "h.h.pch",
            "-fkiln-dump-written-refs",
            "main.cpp",
        ],
    );
    assert_eq!(restored.code, 0, "{}", restored.stderr);
    assert!(restored.stderr.contains("snapshot matches; restoring it"), "{}", restored.stderr);
    assert_eq!(restored.stdout, parsed.stdout);
    assert!(restored.stdout.contains("routes=ord(legacy@"), "{}", restored.stdout);
    assert!(restored.stdout.contains("routes=qual(legacy@"), "{}", restored.stdout);
    assert!(restored.stdout.contains("anon:union@"), "{}", restored.stdout);
    assert!(restored.stdout.contains("anon:struct@"), "{}", restored.stdout);
}

fn assert_anon_union_module_routes(check_args: &[String]) {
    let result = run_front_end("kiln++", check_args, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let refs = &ast.written_refs;
        let find_ref = |text: &str, qualified: bool, nth: usize| {
            refs.iter()
                .filter(|(_, r)| {
                    r.role == RefRole::Expr
                        && fe.sm.span_text(r.range) == Some(text)
                        && qualified == (r.qualifier.link() != QualLink::None)
                })
                .nth(nth)
                .unwrap_or_else(|| panic!("missing ref {text} (qualified={qualified}, nth={nth})"))
        };
        for (text, qualified, nth, want_steps) in [
            ("au", false, 0, 1usize),
            ("au", true, 0, 1usize),
            ("au", true, 1, 2usize),
            ("nested", false, 0, 2usize),
            ("nested", true, 0, 2usize),
            ("nested", true, 1, 3usize),
            ("hidden_au", false, 0, 1usize),
        ] {
            let (id, row) = find_ref(text, qualified, nth);
            assert_eq!(refs.route_state(id), RouteState::Complete, "{text} qual={qualified}");
            let [route] = refs.routes(id) else {
                panic!("expected 1 route for {text}: {:?}", refs.routes(id));
            };
            assert_eq!(Some(route.found), row.entity);
            assert!(refs.route_selected(id, route));
            let steps = ast.qual_steps(route);
            assert_eq!(steps.len(), want_steps, "{text}: {steps:?}");
            assert!(
                matches!(steps.last(), Some(QualStep::AnonRecord(rec)) if ast.is_anonymous_record(*rec)),
                "{text}: {steps:?}"
            );
        }
    })
    .unwrap();
    assert_eq!(result.errors, 0, "{:?}", result.first_error);
    assert!(result.value.is_some());
}

/// WP-4509: a partly failed mapping's evidence stays reachable from the
/// calling key after PCH snapshot restore.
#[test]
fn partial_satisfaction_delegations_survive_pch() {
    use kiln_ast::names::DeclName;
    use kiln_ast::types::TemplateArg;
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};
    use kiln_driver::front_end::FrontEnd;

    let dir = scratch("wp4509-partial-satisfaction");
    let body = concat!(
        include_str!("../../../tests/conformance/written_refs/subst-partial-satisfaction.cpp"),
        "\ntemplate<class T> concept Short = false && requires { f(mk<T>()); };\n",
        "static_assert(!Short<n1::A>);\n",
        "namespace defaults {\n",
        include_str!(
            "../../../tests/conformance/written_refs/subst-partial-satisfaction-defaults.cpp"
        ),
        "}\n",
    );
    std::fs::write(dir.join("h.h"), body).unwrap();
    std::fs::write(dir.join("use.cpp"), "").unwrap();
    let working_dir = format!("-working-directory={}", dir.display());
    let flags = ["-std=c++20", "-fkiln-written-ref-keys", &working_dir];
    let pch = ["-fkiln-pch-snapshot=write", "-x", "c++-header", "h.h", "-o", "h.pch"];
    let out = kiln(&dir, &[flags.as_slice(), &pch].concat());
    assert_eq!(out.code, 0, "{}", out.stderr);

    let check = |fe: &FrontEnd<'_, '_>| {
        let ast = fe.ast;
        let refs = &ast.written_refs;
        let named =
            |decl, name| ast.decls.get(decl).name() == DeclName::ident(fe.interner.intern(name));
        let mut checked = 0;
        for (key, sat) in refs.subst_keys().filter(|(_, k)| named(k.template, "Mapped")) {
            assert_eq!(sat.kind, SubstKind::Satisfaction);
            let satisfied = sat.outcome == SubstOutcome::Substituted;
            let [root] = refs.subst_root(key) else { panic!("one concept-id slot") };
            assert_eq!(ast.exprs.bool_value(root.as_expr().unwrap()), satisfied);
            let mut held = key;
            for name in ["Bridge", "CP2"] {
                let [delegation] = refs.subst_delegations(held) else {
                    panic!("one delegation to {name}");
                };
                assert!(named(delegation.template, name));
                assert!(refs.is_delegation_linked(ast, *delegation));
                held = refs.subst_delegation_key(*delegation).unwrap();
                let target = refs.subst_key(held);
                // `CP2` leaves its right operand out behind a true left one.
                let out = u16::from(satisfied && name == "CP2");
                assert_eq!(target.unaccounted(), Some(out), "{name}");
                assert_eq!(ast.types.args(target.args).last(), Some(&TemplateArg::NULL));
            }
            let row = refs
                .subst_rows(held)
                .iter()
                .find(|row| fe.sm.span_text(refs.get(row.entry).range) == Some("f"));
            let binding = row.and_then(|row| row.entity).expect("mapped ADL call");
            let ctx = ast.decls.get(binding).ctx().unwrap();
            assert!(named(ctx, if satisfied { "n1" } else { "n2" }));
            checked += 1;
        }
        assert_eq!(checked, 2);
        let (short, _) = refs.subst_keys().find(|(_, k)| named(k.template, "Short")).unwrap();
        assert_eq!(refs.subst_root(short)[1].short_circuited_lookups(), 2);
        for name in ["TypeCaller", "ValueCaller", "Nested"] {
            let (_, owner) = refs.subst_keys().find(|(_, k)| named(k.template, name)).unwrap();
            assert_eq!(owner.unaccounted(), Some(1), "{name}");
        }
        let (caller, _) =
            refs.subst_keys().find(|(_, k)| named(k.template, "NestedCaller")).unwrap();
        let [delegation] = refs.subst_delegations(caller) else {
            panic!("one delegation to Nested");
        };
        assert!(named(delegation.template, "Nested"));
        let target = refs.subst_delegation_key(*delegation).unwrap();
        assert_eq!(refs.subst_key(target).unaccounted(), Some(1));
    };

    let common = [
        flags.as_slice(),
        &["-fsyntax-only", "-v", "-fkiln-dump-written-refs", "-fkiln-dump-written-ref-census"],
    ]
    .concat();
    let snap = ["-fkiln-pch-snapshot=load", "-include-pch", "h.pch", "use.cpp"];
    let out = kiln(&dir, &[common.as_slice(), &snap].concat());
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.contains("snapshot matches; restoring it"), "{}", out.stderr);

    let textual = [common.as_slice(), &["-include", "h.h", "use.cpp"]].concat();
    let replay = kiln(&dir, &textual);
    assert_eq!(replay.code, 0, "{}", replay.stderr);
    // The extent-charge events are the parse's own counts, not carried: the
    // prefix's charges happened while the PCH was built.
    assert_eq!(
        without_extent_charge_counts(&out.stdout),
        without_extent_charge_counts(&replay.stdout),
        "PCH dump differs from textual include"
    );

    // FrontEnd exposes the key graph in the textual run.
    let args = textual.into_iter().map(str::to_owned).collect::<Vec<_>>();
    let report = run_front_end("kiln++", &args, FrontEndOptions::default(), check).unwrap();
    assert_eq!((report.errors, report.value), (0, Some(())), "{:?}", report.first_error);
}

/// WP-4290: namespace-scope anonymous unions and their `QualStep::AnonRecord`
/// routes carry identically through BMI declaration images and BMI replay.
#[test]
fn anon_union_routes_round_trip_through_module_image_and_replay() {
    let dir = scratch("anon-union-routes-bmi");
    let module = "wp4290_anon";
    let mod_src = format!(
        "export module {module};\n\
namespace legacy {{\n\
  static union {{\n\
    int au;\n\
    struct {{ int nested; }};\n\
  }};\n\
  int ua() {{ return au + nested; }}\n\
}}\n\
namespace via {{ using namespace legacy; }}\n\
namespace {{\n\
  union {{ int hidden_au; }};\n\
  int uh() {{ return hidden_au; }}\n\
}}\n\
export int use_anon() {{ return legacy::au + legacy::nested + via::au + via::nested + legacy::ua(); }}\n"
    );
    std::fs::write(dir.join("wp4290_anon.cppm"), &mod_src).unwrap();
    let consumer = dir.join("main.cpp");
    std::fs::write(&consumer, format!("import {module};\nint main() {{ return use_anon(); }}\n"))
        .unwrap();

    let built = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4290_anon.cppm",
            "-o",
            "wp4290_anon.pcm",
        ],
    );
    assert_eq!(built.code, 0, "{}", built.stderr);

    let mod_flag = format!("-fmodule-file={module}={}", dir.join("wp4290_anon.pcm").display());
    let consumer_str = consumer.to_str().unwrap().to_owned();
    let via_img = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            &mod_flag,
            &consumer_str,
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp4290_anon' from its declaration image"),
        "{}",
        via_img.stderr
    );

    let via_replay = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4290_anon=wp4290_anon.cppm",
            "main.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay dump parity");

    let check_args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        "-fkiln-bmi-image".to_owned(),
        "-fkiln-written-refs".to_owned(),
        mod_flag,
        consumer_str,
    ];
    assert_anon_union_module_routes(&check_args);
}

const WP4254_HEADER_BODY: &str = "\
struct S { struct X { int m; }; static constexpr int k = 1; };
struct S2 { struct X { int m; }; static constexpr int k = 2; };
struct D4 { struct A { struct B {}; }; };
template <class T, bool B> struct PP { static constexpr int v = 0; };
template <class T> struct PP<T, requires { typename T::Nope; typename T::X; T::k; }> {
  static constexpr int v = 1;
};
template <class T, bool B> struct PQualLast { static constexpr int v = 0; };
template <class T> struct PQualLast<T, requires { T::A::nope; }> {
  static constexpr int v = 1;
};
template <class T, bool B> struct PQualCallLast { static constexpr int v = 0; };
template <class T> struct PQualCallLast<T, requires { T::A::B::nope(); }> {
  static constexpr int v = 1;
};
static_assert(PP<S, false>::v == 1);
static_assert(PQualLast<D4, false>::v == 1);
";

const WP4254_MAIN_BODY: &str = "\
static_assert(PP<S2, false>::v == 1);
static_assert(PP<int, false>::v == 1);
static_assert(PQualCallLast<D4, false>::v == 1);
";

/// WP-4254: a partial-specialization match completing through a `false`
/// requires-expression in its arguments commits its key with `(unresolved)`
/// keyed rows for failing requirements, keeps `specs()` identical with keys on
/// vs off, and produces identical dumps across direct `-include`, PCH snapshot,
/// and PCH replay (`-fno-kiln-pch-snapshot`).
#[test]
fn wp4254_false_requires_partial_match_round_trips_through_pch() {
    let dir = scratch("wp4254-false-requires-pch");
    let hdr = dir.join("hdr.h");
    let pch = dir.join("hdr.pch");
    let main_cpp = dir.join("main.cpp");
    std::fs::write(&hdr, format!("#pragma once\n{WP4254_HEADER_BODY}")).unwrap();
    std::fs::write(&main_cpp, WP4254_MAIN_BODY).unwrap();
    let hdr_s = hdr.to_str().unwrap();
    let pch_s = pch.to_str().unwrap();
    let main_s = main_cpp.to_str().unwrap();

    let direct_on = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            hdr_s,
            main_s,
        ],
    );
    assert_eq!(direct_on.code, 0, "direct keys on:\n{}", direct_on.stderr);
    let direct_off = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include",
            hdr_s,
            main_s,
        ],
    );
    assert_eq!(direct_off.code, 0, "direct keys off:\n{}", direct_off.stderr);
    assert_eq!(
        compare_keys_dump(&direct_off.stdout, &direct_on.stdout),
        Ok(()),
        "keys on vs off must keep non-key dump identical"
    );
    assert!(
        direct_on.stdout.contains("key=partial:PP@")
            && direct_on.stdout.contains("-> D4::A@")
            && direct_on.stdout.contains("-> D4::A::B@")
            && direct_on.stdout.contains("(unresolved)"),
        "expected committed PartialMatch keys with bound prefixes and (unresolved) rows:\n{}",
        direct_on.stdout
    );

    let build = kiln(
        &dir,
        &[
            "-std=c++20",
            "-x",
            "c++-header",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-o",
            pch_s,
            hdr_s,
        ],
    );
    assert_eq!(build.code, 0, "pch build:\n{}", build.stderr);
    let snap = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            pch_s,
            main_s,
        ],
    );
    assert_eq!(snap.code, 0, "pch snapshot:\n{}", snap.stderr);
    assert_eq!(direct_on.stdout, snap.stdout, "PCH snapshot dump must match direct dump");

    let replay = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fno-kiln-pch-snapshot",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            pch_s,
            main_s,
        ],
    );
    assert_eq!(replay.code, 0, "pch replay:\n{}", replay.stderr);
    assert_eq!(direct_on.stdout, replay.stdout, "PCH replay dump must match direct dump");
}

/// WP-4254: `false` requires-expression partial matches carry identically
/// through BMI declaration images (`-fkiln-bmi-image`) vs module replay.
#[test]
fn wp4254_false_requires_partial_match_round_trips_through_bmi() {
    let dir = scratch("wp4254-false-requires-bmi");
    std::fs::write(
        dir.join("wp4254_mod.cppm"),
        format!("export module wp4254_mod;\nexport {{\n{WP4254_HEADER_BODY}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("main_mod.cpp"), format!("import wp4254_mod;\n{WP4254_MAIN_BODY}"))
        .unwrap();

    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "wp4254_mod.cppm",
            "-o",
            "wp4254_mod.pcm",
        ],
    );
    assert_eq!(made.code, 0, "bmi build:\n{}", made.stderr);
    let via_bmi = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4254_mod=wp4254_mod.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_bmi.code, 0, "bmi consume:\n{}", via_bmi.stderr);
    let via_replay = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4254_mod=wp4254_mod.cppm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "bmi replay:\n{}", via_replay.stderr);
    assert_eq!(via_bmi.stdout, via_replay.stdout, "BMI vs replay dump parity");
    assert!(
        via_bmi.stdout.contains("key=partial:PP@")
            && via_bmi.stdout.contains("-> D4::A@")
            && via_bmi.stdout.contains("-> D4::A::B@")
            && via_bmi.stdout.contains("(unresolved)"),
        "expected committed PartialMatch keys with bound prefixes and (unresolved) rows in BMI:\n{}",
        via_bmi.stdout
    );
}

/// WP-4313: an inline non-template function containing an expansion statement
/// (`template for`) carries its per-expansion `SpecRef` rows (keyed to the
/// enclosing function, with zero `spec_misses`) cleanly through both PCH
/// snapshots and C++20 module declaration images, with keys off and on.
#[test]
#[allow(clippy::too_many_lines, reason = "tests both PCH and BMI round trips")]
fn wp4313_expansion_stmt_in_non_template_fn_round_trips_through_pch_and_bmi() {
    use kiln_ast::types::TypeNames;
    use kiln_ast::written_refs::SPEC_BUILTIN;

    let check_ast = |ast: &kiln_ast::Ast, sm: &kiln_source::SourceManager, fn_name: &str| {
        let refs = &ast.written_refs;
        assert!(refs.spec_misses().is_empty(), "unexpected spec_misses: {:?}", refs.spec_misses());
        let op_id = refs
            .iter()
            .find(|(_, r)| r.role == RefRole::Operator && sm.span_text(r.range) == Some("+="))
            .expect("+= operator entry")
            .0;
        let rows: Vec<_> = refs.specs_of(op_id).map(|(_, sr)| *sr).collect();
        assert_eq!(rows.len(), 2, "expected builtin + operator+= SpecRef rows");
        let has_builtin = rows.iter().any(|r| r.flags & SPEC_BUILTIN != 0 && r.entity.is_none());
        let has_user_op = rows.iter().any(|r| r.entity.is_some());
        assert!(has_builtin && has_user_op, "expected both builtin and user operator+= rows");
        for r in &rows {
            let mut spec_name = String::new();
            kiln_ast::diag_names::DiagNames::new(ast, Some(sm), 22).write_decl_name(
                r.spec,
                true,
                &mut spec_name,
            );
            assert_eq!(spec_name, fn_name, "SpecRef keyed to enclosing non-template fn");
        }
    };

    // 1. PCH round trip (keys off & keys on).
    let dir_pch = scratch("wp4313-expansion-pch");
    let hdr = "\
#pragma once
struct A { int v; };
inline int& operator+=(int& lhs, A a) { lhs += a.v; return lhs; }
inline int ex_hdr(int t) {
  int n = t;
  template for (auto x : {1, A{2}}) { n += x; }
  return n;
}
";
    let hdr_path = dir_pch.join("wp4313.h");
    std::fs::write(&hdr_path, hdr).unwrap();
    let pch_path = dir_pch.join("wp4313.pch");
    let use_pch = dir_pch.join("use.cpp");
    std::fs::write(&use_pch, "int k = ex_hdr(0);\n").unwrap();
    for keys in [false, true] {
        let mut build_args = vec!["-std=c++26", "-fkiln-written-refs"];
        if keys {
            build_args.push("-fkiln-written-ref-keys");
        }
        build_args.extend([
            "-x",
            "c++-header",
            hdr_path.to_str().unwrap(),
            "-o",
            pch_path.to_str().unwrap(),
        ]);
        let made = kiln(&dir_pch, &build_args);
        assert_eq!(made.code, 0, "pch build (keys={keys}):\n{}", made.stderr);

        let mut direct_args = vec!["-std=c++26", "-fsyntax-only", "-fkiln-dump-written-refs"];
        let mut snap_args = vec!["-std=c++26", "-fsyntax-only", "-fkiln-dump-written-refs"];
        if keys {
            direct_args.push("-fkiln-written-ref-keys");
            snap_args.push("-fkiln-written-ref-keys");
        }
        direct_args.extend(["-include", hdr_path.to_str().unwrap(), use_pch.to_str().unwrap()]);
        snap_args.extend(["-include-pch", pch_path.to_str().unwrap(), use_pch.to_str().unwrap()]);
        let direct = kiln(&dir_pch, &direct_args);
        assert_eq!(direct.code, 0, "direct (keys={keys}):\n{}", direct.stderr);
        let snap = kiln(&dir_pch, &snap_args);
        assert_eq!(snap.code, 0, "pch snap (keys={keys}):\n{}", snap.stderr);
        assert!(snap.stderr.contains("snapshot-timing: restore"), "{}", snap.stderr);
        assert_eq!(direct.stdout, snap.stdout, "PCH dump mismatch (keys={keys})");
        assert!(!snap.stdout.contains("spec-miss"), "unexpected spec-miss:\n{}", snap.stdout);
        assert!(
            snap.stdout.contains("'+=' -> (builtin) spec=ex_hdr@")
                && snap.stdout.contains("'+=' -> operator+=@")
                && snap.stdout.contains("spec=ex_hdr@"),
            "missing per-expansion SpecRef rows in PCH dump:\n{}",
            snap.stdout
        );
    }

    // 2. BMI declaration-image round trip (keys off & keys on).
    let dir_bmi = scratch("wp4313-expansion-bmi");
    let module = "wp4313_mod";
    std::fs::write(
        dir_bmi.join("wp4313_mod.cppm"),
        format!(
            "export module {module};\n\
             export struct A {{ int v; }};\n\
             export inline int& operator+=(int& lhs, A a) {{ lhs += a.v; return lhs; }}\n\
             export inline int ex_mod(int t) {{\n\
               int n = t;\n\
               template for (auto x : {{1, A{{2}}}}) {{ n += x; }}\n\
               return n;\n\
             }}\n"
        ),
    )
    .unwrap();
    let imp = dir_bmi.join("imp.cpp");
    std::fs::write(&imp, format!("import {module};\nint k = ex_mod(0);\n")).unwrap();
    let built = kiln(
        &dir_bmi,
        &[
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4313_mod.cppm",
            "-o",
            "wp4313_mod.pcm",
        ],
    );
    assert_eq!(built.code, 0, "bmi build:\n{}", built.stderr);
    for keys in [false, true] {
        let mut args = vec![
            "-std=c++26".to_owned(),
            "-fsyntax-only".to_owned(),
            "-fkiln-bmi-image".to_owned(),
            "-fkiln-written-refs".to_owned(),
            format!("-fmodule-file={module}={}", dir_bmi.join("wp4313_mod.pcm").display()),
            imp.to_str().unwrap().to_owned(),
        ];
        if keys {
            args.push("-fkiln-written-ref-keys".to_owned());
        }
        let res = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            check_ast(fe.ast, fe.sm, "ex_mod");
        })
        .unwrap();
        assert_eq!(res.errors, 0, "bmi keys={keys}: {:?}", res.first_error);
        assert!(res.value.is_some());
    }
}

/// WP-4432 + WP-4433: delegated `SubstKind::Alias` keys (from
/// `EI_t<true, void_t<typename T::X>> *P`) and repeated macro-written NTTP
/// `PartialMatch` keys (`void_t<MX(typename T::X)> *Q, void_t<MX(typename T::X)> *R`)
/// round-trip cleanly through both PCH snapshots and C++20 module declaration
/// images with `unaccounted=0` and dump parity against replay.
#[test]
#[allow(clippy::too_many_lines, reason = "tests both PCH and BMI round trips")]
fn alias_and_default_delegations_and_macro_nttp_round_trip() {
    let body = "\
struct S { struct X {}; };
template <class...> using void_t = void;
template <bool B, class T = void> struct EI { using type = T; };
template <bool B, class T = void> using EI_t = typename EI<B, T>::type;
#define MX(x) x
template <class T, void *P> struct WAlias { static constexpr int v = 1; };
template <class T, EI_t<true, void_t<typename T::X>> *P>
struct WAlias<T, P> { static constexpr int v = 2; };
template <class T, auto Q, auto R> struct WMac { static constexpr int v = 1; };
template <class T, void_t<MX(typename T::X)> *Q, void_t<MX(typename T::X)> *R>
struct WMac<T, Q, R> { static constexpr int v = 2; };
template <class T, class U = typename T::X> struct Default { using type = U; };
template <class T, class = void> struct WDefault {};
template <class T> struct WDefault<T, void_t<typename Default<T>::type>> { static constexpr int v = 2; };
static_assert(WDefault<S>::v == 2);
static_assert(WAlias<S, nullptr>::v == 2);
static_assert(WMac<S, (void *)0, (void *)0>::v == 2);
";

    // PCH snapshot round-trip.
    let dir_pch = scratch("wp4432-pch");
    std::fs::write(dir_pch.join("hdr.h"), body).unwrap();
    std::fs::write(
        dir_pch.join("main.cpp"),
        "int ok = WAlias<S, nullptr>::v + WMac<S, (void *)0, (void *)0>::v;\n",
    )
    .unwrap();
    let made = kiln(
        &dir_pch,
        &[
            "-std=c++20",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-header",
            "hdr.h",
            "-o",
            "hdr.pch",
        ],
    );
    assert_eq!(made.code, 0, "pch build:\n{}", made.stderr);
    let via_pch = kiln(
        &dir_pch,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "hdr.pch",
            "main.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "pch consume:\n{}", via_pch.stderr);
    let via_inc = kiln(
        &dir_pch,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "hdr.h",
            "main.cpp",
        ],
    );
    assert_eq!(via_inc.code, 0, "inc consume:\n{}", via_inc.stderr);
    assert_eq!(via_pch.stdout, via_inc.stdout, "PCH vs -include dump parity");
    assert!(
        via_pch.stdout.contains("key=alias:EI_t@")
            && via_pch.stdout.contains("key=default:Default@")
            && via_pch.stdout.contains("key=partial:WAlias@")
            && via_pch.stdout.contains("key=partial:WMac@"),
        "expected Alias, DefaultArg and PartialMatch keys in PCH dump:\n{}",
        via_pch.stdout
    );
    for line in
        via_pch.stdout.lines().filter(|l| l.starts_with("keys ") && l.contains("unaccounted="))
    {
        assert!(
            line.contains("unaccounted=0"),
            "non-zero unaccounted in PCH:\n{line}\n{}",
            via_pch.stdout
        );
    }

    // BMI image round-trip.
    let dir_bmi = scratch("wp4432-bmi");
    std::fs::write(
        dir_bmi.join("wp4432_mod.cppm"),
        format!("export module wp4432_mod;\nexport {{\n{body}\n}}\n"),
    )
    .unwrap();
    std::fs::write(
        dir_bmi.join("main.cpp"),
        "import wp4432_mod;\nint ok = WAlias<S, nullptr>::v + WMac<S, (void *)0, (void *)0>::v;\n",
    )
    .unwrap();
    let made = kiln(
        &dir_bmi,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "wp4432_mod.cppm",
            "-o",
            "wp4432_mod.pcm",
        ],
    );
    assert_eq!(made.code, 0, "bmi build:\n{}", made.stderr);
    let via_bmi = kiln(
        &dir_bmi,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4432_mod=wp4432_mod.pcm",
            "main.cpp",
        ],
    );
    assert_eq!(via_bmi.code, 0, "bmi consume:\n{}", via_bmi.stderr);
    let via_replay = kiln(
        &dir_bmi,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4432_mod=wp4432_mod.cppm",
            "main.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "bmi replay:\n{}", via_replay.stderr);
    assert_eq!(via_bmi.stdout, via_replay.stdout, "BMI vs replay dump parity");
    assert!(
        via_bmi.stdout.contains("key=alias:EI_t@")
            && via_bmi.stdout.contains("key=default:Default@")
            && via_bmi.stdout.contains("key=partial:WAlias@")
            && via_bmi.stdout.contains("key=partial:WMac@"),
        "expected Alias, DefaultArg and PartialMatch keys in BMI dump:\n{}",
        via_bmi.stdout
    );
    for line in
        via_bmi.stdout.lines().filter(|l| l.starts_with("keys ") && l.contains("unaccounted="))
    {
        assert!(
            line.contains("unaccounted=0"),
            "non-zero unaccounted in BMI:\n{line}\n{}",
            via_bmi.stdout
        );
    }
}

const MEMBER_SPECIFIER_ROUTES: &str = "
struct Base { static constexpr int value = 3; };
struct Scope : Base {};
template<class T> struct W : Base { struct Nested : Base {}; };
template<class T> struct W<T*> : Base {};
using Direct = Scope;
using Primary = W<int>;
using Partial = W<int*>;
using Nested = W<W<int>>;
using Member = W<int>::Nested;

inline constexpr int read = decltype(Direct{})::value;
inline constexpr int primary = decltype(Primary{})::value;
inline constexpr int partial = decltype(Partial{})::value;
inline constexpr int nested = decltype(Nested{})::value;
inline constexpr int member = decltype(Member{})::value;
";

fn check_member_specifier_routes(ast: &kiln_ast::Ast, sm: &kiln_source::SourceManager) {
    use kiln_ast::decl::DeclKind;

    let refs = &ast.written_refs;
    let decl = |name, kind| {
        let symbol = ast.symbols().get(name).unwrap();
        ast.decls
            .ids()
            .find(|&d| {
                let decl = ast.decls.get(d);
                decl.kind() == kind && decl.name().as_ident() == Some(symbol)
            })
            .unwrap_or_else(|| panic!("missing declaration {name}"))
    };
    for (holder, alias) in [
        ("read", "Direct"),
        ("primary", "Primary"),
        ("partial", "Partial"),
        ("nested", "Nested"),
        ("member", "Member"),
    ] {
        let holder = decl(holder, DeclKind::Var);
        let (id, row) = refs
            .iter()
            .find(|(_, r)| {
                r.enclosing == Some(holder)
                    && r.qualifier.link() == QualLink::Specifier
                    && sm.span_text(r.range) == Some("value")
            })
            .unwrap_or_else(|| panic!("missing member reference for {alias}"));
        assert_eq!(refs.route_state(id), RouteState::Complete, "{alias}");
        let [route] = refs.routes(id) else { panic!("{alias}: {:?}", refs.routes(id)) };
        let RouteKind::Member { class } = route.kind else { panic!("{alias}: {route:?}") };
        let ty = ast.decls.typedef(decl(alias, DeclKind::TypeAlias)).unwrap().underlying;
        let expected = ast.types.as_record(ty).unwrap();
        assert_eq!(class, ast.first(expected), "{alias}");
        if alias == "Partial" {
            let (_, spec) = ast.spec_info(class).unwrap();
            assert!(ast.partial_spec_info(spec.from).is_some());
        }
        assert_eq!(row.entity, Some(ast.first(route.found)), "{alias}");
        assert!(refs.route_selected(id, route), "{alias}");
    }
}

#[test]
fn member_specifier_routes_round_trip_through_pch_and_module_image() {
    let dir = scratch("member-specifier-routes");
    let source = MEMBER_SPECIFIER_ROUTES;
    std::fs::write(dir.join("h.h"), format!("#pragma once\n{source}")).unwrap();
    std::fs::write(dir.join("main.cpp"), "#include \"h.h\"\n").unwrap();
    let plain =
        kiln(&dir, &["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs", "main.cpp"]);
    assert_eq!(plain.code, 0, "{}", plain.stderr);
    let built = kiln(
        &dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.h.pch"],
    );
    assert_eq!(built.code, 0, "{}", built.stderr);
    let restored = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-include-pch",
            "h.h.pch",
            "-fkiln-dump-written-refs",
            "main.cpp",
        ],
    );
    assert_eq!(restored.code, 0, "{}", restored.stderr);
    assert!(restored.stderr.contains("snapshot matches; restoring it"), "{}", restored.stderr);
    assert_eq!(restored.stdout, plain.stdout);
    let route = restored
        .stdout
        .lines()
        .find(|line| line.contains("'value' ->") && line.contains("q=specifier"))
        .unwrap_or_else(|| panic!("{}", restored.stdout));
    assert!(route.contains("routes=member(Scope@") && route.contains("->Base::value@"), "{route}");

    std::fs::write(
        dir.join("member_routes.cppm"),
        format!("export module member_routes;\nexport {{\n{source}}}\n"),
    )
    .unwrap();
    std::fs::write(
        dir.join("consumer.cpp"),
        "import member_routes;\n\
         static_assert(read == 3 && primary == 3 && partial == 3 && nested == 3 && member == 3);\n",
    )
    .unwrap();
    let built = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-v",
            "-fkiln-written-refs",
            "member_routes.cppm",
            "-o",
            "member_routes.pcm",
        ],
    );
    assert_eq!(built.code, 0, "{}", built.stderr);
    assert!(built.stderr.contains("with a declaration image of"), "{}", built.stderr);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        "-v".to_owned(),
        "-fkiln-bmi-image".to_owned(),
        "-fkiln-written-refs".to_owned(),
        format!("-fmodule-file=member_routes={}", dir.join("member_routes.pcm").display()),
        dir.join("consumer.cpp").display().to_string(),
    ];
    let imported = kiln(&dir, &args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    assert!(
        imported.stderr.contains("imported 'member_routes' from its declaration image"),
        "{}",
        imported.stderr
    );
    let checked = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        check_member_specifier_routes(fe.ast, fe.sm);
    })
    .unwrap();
    assert_eq!(checked.errors, 0, "{:?}", checked.first_error);
    assert!(checked.value.is_some());
}

/// WP-4626: both import paths carry the deferred lookup of an unused pattern.
#[test]
fn dependent_type_member_pattern_in_module() {
    let dir = scratch("dependent-type-member");
    std::fs::write(
        dir.join("m.cppm"),
        "export module m;\nexport template<class T> constexpr int value = decltype(T{})::member;\n",
    )
    .unwrap();
    std::fs::write(dir.join("use.cpp"), "import m;\n").unwrap();
    let keys = "-fkiln-written-ref-keys";
    let made = kiln(
        &dir,
        &["-std=c++20", keys, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let imported = kiln(
            &dir,
            &[
                "-std=c++20",
                keys,
                flag,
                "-v",
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-fmodule-file=m=m.pcm",
                "use.cpp",
            ],
        );
        assert_eq!(imported.code, 0, "{}", imported.stderr);
        assert_eq!(
            imported.stderr.contains("imported 'm' from its declaration image"),
            flag == "-fkiln-bmi-image",
            "{}",
            imported.stderr,
        );
        assert!(
            imported.stdout.lines().any(|line| line.contains("'member' -> (dependent)")
                && line.contains("dep-lookup=type-member")),
            "{}",
            imported.stdout,
        );
    }
}

/// WP-4637: the origin edge in the semantic declaration of an instantiated
/// member-template default is independent of written-reference recording.
#[test]
fn member_template_default_origin_is_independent_of_recording() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::types::ArgView;
    use kiln_ast::{DeclId, QualType};

    let dir = scratch("member-template-default-origin");
    let path = dir.join("m.cpp");
    std::fs::write(
        &path,
        "template<class T> struct S { template<class U, class = U> void f(U) {} };\n\
         extern template struct S<int>;\n",
    )
    .unwrap();

    for compat in [19, 22] {
        let observe = |record| {
            let mut args = vec![
                "-fsyntax-only".to_owned(),
                "-std=c++20".to_owned(),
                "-fkiln-decl-extents".to_owned(),
                format!("-fclang-compat={compat}"),
                path.to_str().unwrap().to_owned(),
            ];
            if record {
                args.push("-fkiln-written-refs".to_owned());
            }
            let r = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
                let ast = fe.ast;
                assert_eq!(ast.written_refs.is_on(), record);
                assert!(!ast.written_refs.subst_keys_on());
                let templates: Vec<_> = ast
                    .decls
                    .ids()
                    .filter(|&d| {
                        let n = ast.decls.get(d);
                        n.kind() == DeclKind::FunctionTemplate
                            && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == "f")
                    })
                    .collect();
                assert_eq!(templates.len(), 2);
                let member = templates
                    .iter()
                    .copied()
                    .find(|&d| {
                        ast.decls.get(d).ctx().is_some_and(|c| {
                            ast.spec_info(c).is_some_and(|(_, s)| {
                                matches!(
                                    ast.types.args(s.args),
                                    [arg] if matches!(arg.view(), ArgView::Type(t) if t == QualType::INT)
                                )
                            })
                        })
                    })
                    .expect("the member template of S<int>");
                let pattern = templates.into_iter().find(|&d| d != member).unwrap();
                let default_param = |t| {
                    let info = ast.template_info(t).unwrap();
                    let list = ast.templates.param_list(info.params);
                    ast.lists.iter::<DeclId>(list.params).nth(1).unwrap()
                };
                let param = default_param(member);
                (
                    *ast.decls.get(member),
                    *ast.templates.defaults.get(param).unwrap(),
                    ast.instantiated_from(param),
                    default_param(pattern),
                )
            })
            .unwrap();
            assert_eq!(r.errors, 0, "{:?}", r.first_error);
            r.value.unwrap()
        };
        let plain = observe(false);
        assert_eq!(plain, observe(true), "S<int>::f under compat {compat}");
        assert_eq!(plain.2, Some(plain.3), "origin of S<int>::f's defaulted parameter");
    }
}

/// [temp.alias]/2, [associative.reqmts], [unord.req]. Instantiating each
/// standard container's `node_type` reaches libstdc++'s member alias.
#[test]
fn libstdcxx_node_handles_record_member_alias_pointer() {
    use kiln_ast::written_refs::SubstKind;

    let dir = scratch("node-handle-alias-keys");
    for (header, container) in [("map", "map"), ("unordered_map", "unordered_map")] {
        let path = dir.join("node.cpp");
        std::fs::write(
            &path,
            format!(
                "#if __has_include(<{header}>)\n#include <{header}>\n\
                 #if _GLIBCXX_RELEASE >= 14\n\
                 std::{container}<unsigned, unsigned>::node_type node_handle_alias_test_instance;\n\
                 #endif\n#endif\n"
            ),
        )
        .unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let args = [
                "-std=c++20",
                "-stdlib=libstdc++",
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                compat,
                path.to_str().unwrap(),
            ]
            .map(str::to_owned);
            let result = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
                let ast = fe.ast;
                let name = |d| ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
                if !ast.decls.ids().any(|d| name(d) == Some("node_handle_alias_test_instance")) {
                    return;
                }
                let refs = &ast.written_refs;
                let (id, key) = refs
                    .subst_keys()
                    .find(|&(_, k)| {
                        k.kind == SubstKind::Alias
                            && name(k.template) == Some("__pointer")
                            && ast.decls.get(k.template).ctx().and_then(name)
                                == Some("_Node_handle")
                    })
                    .expect("libstdc++ node handle uses a concrete __pointer alias");
                assert_eq!(key.unaccounted(), Some(0));
                assert!(refs.subst_rows(id).iter().any(|row| {
                    row.entity.and_then(name) == Some("pointer") && refs.subst_routes_complete(row)
                }));
            })
            .unwrap();
            assert_eq!((result.errors, result.value), (0, Some(())), "{:?}", result.first_error);
        }
    }
}

fn check_explicit_inst_repro_front_end(args: &[String], main_line: u32, label: &str) {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::RefRole;

    let r = run_front_end("kiln++", args, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let cls: Vec<_> = ast
            .decls
            .ids()
            .filter(|&d| {
                let n = ast.decls.get(d);
                n.kind() == DeclKind::Namespace
                    && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == "cl")
            })
            .collect();
        assert_eq!(cls.len(), 2, "{label}: two cl openings");
        let (cl_h, cl_main) = (cls[0], cls[1]);
        let box_refs: Vec<_> = ast
            .written_refs
            .iter()
            .filter(|(_, r)| r.role == RefRole::SpecTarget && sm.span_text(r.range) == Some("Box"))
            .map(|(id, r)| {
                let lc = sm.line_col(r.range.lo).unwrap();
                (
                    sm.file_name(lc.file).to_owned(),
                    lc.line,
                    ast.written_refs.declared(id).expect("declared"),
                )
            })
            .collect();
        let ext = box_refs
            .iter()
            .find(|(f, l, _)| f.ends_with("h.h") && *l == 5)
            .expect("header extern template")
            .2;
        let def = box_refs
            .iter()
            .find(|(f, l, _)| f.ends_with("main_direct.cpp") && *l == main_line)
            .expect("main explicit inst def")
            .2;
        assert_ne!(ext, def, "{label}");
        assert_eq!(ast.first(def), ext, "{label}");
        assert_eq!(ast.decls.lexical_ctx(ext), Some(cl_h), "{label} ext lex");
        assert_eq!(ast.decls.written_ns(ext), Some(cl_h), "{label} ext wns");
        assert_eq!(ast.decls.lexical_ctx(def), Some(cl_main), "{label} def lex");
        assert_eq!(ast.decls.written_ns(def), Some(cl_main), "{label} def wns");
    })
    .unwrap();
    assert_eq!((r.errors, r.value), (0, Some(())), "{label}: {:?}", r.first_error);
}

fn check_explicit_inst_repro_pch_compat(dir: &Path, compat: &str) {
    let pch_file = dir.join(format!("h_{compat}.pch"));
    let pch_arg = pch_file.to_str().unwrap().to_owned();
    let made = kiln(
        dir,
        &[
            "-std=c++20",
            compat,
            "-x",
            "c++-header",
            "-fkiln-written-refs",
            "-fkiln-decl-extents",
            "h.h",
            "-o",
            &pch_arg,
        ],
    );
    assert_eq!(made.code, 0, "compat={compat}: {}", made.stderr);

    check_explicit_inst_repro_front_end(
        &[
            "-std=c++20".into(),
            compat.into(),
            "-fsyntax-only".into(),
            "-fkiln-written-refs".into(),
            "-fkiln-decl-extents".into(),
            dir.join("main_direct.cpp").to_str().unwrap().into(),
        ],
        2,
        &format!("direct {compat}"),
    );

    // Compare `-include h.h` vs `-include-pch` on both written-refs and AST dumps.
    let direct_refs = kiln(
        dir,
        &[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-fkiln-decl-extents",
            "-include",
            "h.h",
            "main_pch.cpp",
        ],
    );
    assert_eq!(direct_refs.code, 0, "direct refs {compat}: {}", direct_refs.stderr);
    let pch_refs = kiln(
        dir,
        &[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-fkiln-decl-extents",
            "-include-pch",
            &pch_arg,
            "main_pch.cpp",
        ],
    );
    assert_eq!(pch_refs.code, 0, "pch refs {compat}: {}", pch_refs.stderr);
    assert_eq!(pch_refs.stdout, direct_refs.stdout, "pch written-refs parity {compat}");
    assert!(
        pch_refs.stdout.contains(
            "1:50-1:53  spec-target  'Box' -> legacy::cl::Box@h.h:4:30 in=legacy::cl::Box@1:50"
        ),
        "pch {compat} written-refs must point to main's opening:\n{}",
        pch_refs.stdout
    );

    let direct_ast = kiln(
        dir,
        &[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fdump-ast=all-files",
            "-include",
            "h.h",
            "main_pch.cpp",
        ],
    );
    assert_eq!(direct_ast.code, 0, "direct ast {compat}: {}", direct_ast.stderr);
    let pch_ast = kiln(
        dir,
        &[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fdump-ast=all-files",
            "-include-pch",
            &pch_arg,
            "main_pch.cpp",
        ],
    );
    assert_eq!(pch_ast.code, 0, "pch ast {compat}: {}", pch_ast.stderr);
    assert_eq!(pch_ast.stdout, direct_ast.stdout, "pch AST parity {compat}");
    assert!(
        pch_ast.stdout.contains(
            "ClassTemplateSpecializationDecl parent class Box explicit_instantiation_definition"
        ),
        "pch {compat} AST must list redeclaration under main's namespace cl:\n{}",
        pch_ast.stdout
    );
}

/// WP-4738 ([temp.explicit]/2, [namespace.def], spec/ast.md §4.1):
/// an explicit instantiation definition in `main.cpp` following an `extern template`
/// in a precompiled header (`h.h`) keeps its own enclosing namespace opening in
/// both `lexical_ctx` and `written_ns`, while the earlier `extern template` keeps
/// its own header opening.
#[test]
fn explicit_inst_reopened_namespace_survives_pch() {
    const H_H: &str = "\
namespace legacy {
  namespace cl {
    int before() { return 0; }
    template<class T> struct Box { T value; };
    extern template class Box<int>;
    int after() { return 0; }
    int sibling() { return 0; }
  }
  int unrelated() { return 0; }
}
";
    const MAIN_DIRECT: &str = "\
#include \"h.h\"
namespace legacy { namespace cl { template class Box<int>; } }
int main() { return legacy::cl::Box<int>{legacy::unrelated()}.value; }
";
    const MAIN_PCH: &str = "\
namespace legacy { namespace cl { template class Box<int>; } }
int main() { return legacy::cl::Box<int>{legacy::unrelated()}.value; }
";

    let dir = scratch("explicit-inst-reopened-ns-pch");
    std::fs::write(dir.join("h.h"), H_H).unwrap();
    std::fs::write(dir.join("main_direct.cpp"), MAIN_DIRECT).unwrap();
    std::fs::write(dir.join("main_pch.cpp"), MAIN_PCH).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        check_explicit_inst_repro_pch_compat(&dir, compat);
    }
}

/// WP-4738 ([temp.explicit]/2, [namespace.def], spec/ast.md §4.1):
/// C++20 module BMI native image (`-fkiln-bmi-image`) preserves separate
/// `lexical_ctx` / `written_ns` openings for an `extern template` and a later
/// explicit instantiation definition in a reopened namespace.
#[test]
fn explicit_inst_reopened_namespace_survives_bmi() {
    use kiln_ast::decl::DeclKind;

    let dir = scratch("explicit-inst-reopened-ns-bmi");
    std::fs::write(
        dir.join("m.cppm"),
        "\
export module m;
export namespace legacy {
  namespace cl {
    template<class T> struct Box { T value; };
    extern template class Box<int>;
  }
}
export namespace legacy {
  namespace cl {
    template class Box<int>;
  }
}
",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "import m;\nint main() { return legacy::cl::Box<int>{7}.value; }\n",
    )
    .unwrap();
    let made =
        kiln(&dir, &["-std=c++20", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(made.code, 0, "{}", made.stderr);
    let imported = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "-v",
            "-fsyntax-only",
            "-fmodule-file=m=m.pcm",
            "use.cpp",
        ],
    );
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    assert!(
        imported.stderr.contains("imported 'm' from its declaration image"),
        "{}",
        imported.stderr
    );
    let r = run_front_end(
        "kiln++",
        &[
            "-std=c++20".into(),
            "-fkiln-bmi-image".into(),
            "-fsyntax-only".into(),
            format!("-fmodule-file=m={}", dir.join("m.pcm").display()),
            dir.join("use.cpp").to_str().unwrap().into(),
        ],
        FrontEndOptions::default(),
        |fe| {
            let ast = fe.ast;
            let cls: Vec<_> = ast
                .decls
                .ids()
                .filter(|&d| {
                    let n = ast.decls.get(d);
                    n.kind() == DeclKind::Namespace
                        && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == "cl")
                })
                .collect();
            assert_eq!(cls.len(), 2, "bmi: two cl openings");
            let (cl1, cl2) = (cls[0], cls[1]);
            let ext = ast.decls.members(cl1).nth(1).expect("extern Box<int>");
            let def = ast.decls.members(cl2).next().expect("def Box<int>");
            assert_ne!(ext, def);
            assert_eq!(ast.first(def), ext);
            assert_eq!(ast.decls.lexical_ctx(ext), Some(cl1));
            assert_eq!(ast.decls.written_ns(ext), Some(cl1));
            assert_eq!(ast.decls.lexical_ctx(def), Some(cl2));
            assert_eq!(ast.decls.written_ns(def), Some(cl2));
        },
    )
    .unwrap();
    assert_eq!((r.errors, r.value), (0, Some(())), "{:?}", r.first_error);
}

/// WP-4738 r3 (F11; [temp.expl.spec], [module.import]): out-of-line explicit
/// specializations of class template members (`B<char>::k`, `B<char>::s`) fail
/// closed out of the native declaration image to source replay so importers
/// observe the specialized definitions rather than the generic template ones.
#[test]
fn member_explicit_spec_bmi_fallback_preserves_specialized_values() {
    let dir = scratch("member-explicit-spec-bmi-fallback");
    std::fs::write(
        dir.join("m.cppm"),
        "\
export module m;
export namespace n {
  template<class T> struct B {
    static constexpr int k() { return 1; }
    static constexpr int s = 10;
  };
  template<> constexpr int B<char>::k() { return 2; }
  template<> constexpr int B<char>::s = 20;
}
",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "\
import m;
static_assert(n::B<int>::k() == 1);
static_assert(n::B<int>::s == 10);
static_assert(n::B<char>::k() == 2);
static_assert(n::B<char>::s == 20);
",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let made = kiln(
            &dir,
            &["-std=c++20", compat, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"],
        );
        assert_eq!(made.code, 0, "{compat}: {}", made.stderr);
        let imported = kiln(
            &dir,
            &[
                "-std=c++20",
                compat,
                "-fkiln-bmi-image",
                "-fsyntax-only",
                "-fmodule-file=m=m.pcm",
                "use.cpp",
            ],
        );
        assert_eq!(imported.code, 0, "{compat}: {}", imported.stderr);
    }
}

/// WP-4705: failed attempt `found=` (unusable lookup) and `at=` (access,
/// call-arity, and single-candidate overload failures) survive PCH snapshot
/// and BMI native image carry without changing schema versions.
#[test]
fn failed_attempt_found_and_at_round_trip_through_pch_and_bmi() {
    let dir = scratch("failed-attempt-found-at-carry");
    let common = "\
template<class...> using void_t = void;\n\
namespace n {\n\
struct Good {};\n\
class X {\n\
  using secret = int;\n\
public:\n\
  int type;\n\
  static int arity(int);\n\
};\n\
int take(Good);\n\
}\n\
template<class T, class = void> struct Unusable { static constexpr bool v = false; };\n\
template<class T> struct Unusable<T, void_t<typename T::type>> { static constexpr bool v = true; };\n\
template<class T, class = void> struct Access { static constexpr bool v = false; };\n\
template<class T> struct Access<T, void_t<typename T::secret>> { static constexpr bool v = true; };\n";
    let calls = "\
template<class T, class = void> struct Arity { static constexpr bool v = false; };\n\
template<class T> struct Arity<T, void_t<decltype(T::arity(1, 2))>> { static constexpr bool v = true; };\n\
template<class T, class = void> struct Single { static constexpr bool v = false; };\n\
template<class T> struct Single<T, void_t<decltype(take(T{}))>> { static constexpr bool v = true; };\n\
inline constexpr bool w3 = Arity<n::X>::v;\n\
inline constexpr bool w4 = Single<n::X>::v;\n";
    let warm = "inline constexpr bool w1 = Unusable<n::X>::v;\ninline constexpr bool w2 = Access<n::X>::v;\n";
    std::fs::write(dir.join("defs.h"), format!("\n\n{common}{warm}{calls}")).unwrap();
    std::fs::write(
        dir.join("defs.cppm"),
        format!("export module defs;\nexport {{\n{common}{warm}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("direct.cpp"), "\nstatic_assert(!w1 && !w2 && !w3 && !w4);\n").unwrap();
    std::fs::write(dir.join("import.cpp"), "import defs;\nstatic_assert(!w1 && !w2);\n").unwrap();

    let check = |out: &Out, src: &str, with_calls: bool| {
        assert_eq!(out.code, 0, "{}", out.stderr);
        let mut needles = vec![
            format!(
                "found=n::X::type@{src}:9:5 key=partial:Unusable@{src}:15:26<n::X, void> naming=n::X@{src}:6:7 failed"
            ),
            format!(
                "keys  key=partial:Unusable@{src}:15:26<n::X, void> fail=sema_typename_nested_not_type at={src}:15:57"
            ),
            format!(
                "keys  key=partial:Access@{src}:17:26<n::X, void> fail=sema_access_member at={src}:17:55"
            ),
        ];
        if with_calls {
            needles.push(format!("keys  key=partial:Arity@{src}:21:26<n::X, void> fail=sema_call_too_many_args at={src}:21:54"));
            needles.push(format!("keys  key=partial:Single@{src}:23:26<n::X, void> fail=sema_ovl_no_viable_function_in_call at={src}:23:52"));
        }
        for needle in needles {
            assert!(out.stdout.contains(&needle), "missing `{needle}` in:\n{}", out.stdout);
        }
    };

    let dump =
        ["-std=c++20", "-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"];
    check(
        &kiln(&dir, &[&dump[..], &["-include", "defs.h", "direct.cpp"]].concat()),
        "defs.h",
        true,
    );

    let pch = kiln(
        &dir,
        &["-std=c++20", "-fkiln-written-ref-keys", "-x", "c++-header", "defs.h", "-o", "defs.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let restored = kiln(&dir, &[&dump[..], &["-include-pch", "defs.pch", "direct.cpp"]].concat());
    assert!(restored.stderr.contains("snapshot-timing: restore"), "{}", restored.stderr);
    check(&restored, "defs.h", true);

    let pre = ["-std=c++20", "-fkiln-written-ref-keys", "-fkiln-bmi-image", "--precompile"];
    let bmi =
        kiln(&dir, &[&pre[..], &["-x", "c++-module", "defs.cppm", "-o", "defs.pcm"]].concat());
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    let imp = ["-v", "-fkiln-bmi-image", "-fmodule-file=defs=defs.pcm", "import.cpp"];
    let imported = kiln(&dir, &[&dump[..], &imp[..]].concat());
    assert!(
        imported.stderr.contains("imported 'defs' from its declaration image"),
        "{}",
        imported.stderr
    );
    check(&imported, "defs.cppm", false);
}

/// Every `SpecUnkeyedKind` written by real template substitutions lies within
/// `SPEC_UNKEYED_MASK`, and the exact bitmask is preserved across both PCH
/// snapshot carry and C++20 native BMI image round-trip.
#[test]
fn spec_unkeyed_mask_round_trips_through_pch_and_image() {
    use kiln_ast::written_refs::{SPEC_UNKEYED_MASK, SpecUnkeyedKind};

    let dir = scratch("spec-unkeyed-mask-carry");
    let header = "\
struct Fixed { using type = int; };
template<class, class> struct Pair {};
template<class T, class R> using Waiting = Pair<typename R::type, typename T::still_waiting>;
template<class T> struct UnkeyedAlias { Waiting<T, Fixed> field; };
template<class T, template<class> class TT, class R = typename T::type> struct Ttp {};
template<template<class> class TT> using UnkeyedDefault = Ttp<Fixed, TT>;
template<class U, class V> concept SameAs = true;
template<class Outer> struct UnkeyedMember {
  template<class T, SameAs<typename T::type> auto V> struct MemberSat {};
  MemberSat<Fixed, 1> sat_field;
  template<class T, typename T::type V> struct MemberNttp {};
  MemberNttp<Fixed, 2> nttp_field;
};
";
    let consumer = "int use() { return 0; }\n";
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();

    let h = dir.join("h.h").to_string_lossy().into_owned();
    let use_cpp = dir.join("use.cpp").to_string_lossy().into_owned();
    let fe_args =
        ["-std=c++20", "-fsyntax-only", "-fkiln-written-ref-keys", "-include", &h, &use_cpp]
            .map(str::to_owned);
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    let report = run_front_end("kiln++", &fe_args, opts, |fe| {
        let mut union_mask = 0u8;
        let mut counts = [0usize; SpecUnkeyedKind::ALL.len()];
        for (_, row) in fe.ast.written_refs.specs() {
            assert_eq!(row.unkeyed & !SPEC_UNKEYED_MASK, 0, "unkeyed={:#x}", row.unkeyed);
            union_mask |= row.unkeyed;
            for kind in SpecUnkeyedKind::ALL {
                counts[kind.index()] += usize::from(row.was_unkeyed(kind));
            }
        }
        (union_mask, counts)
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    let (union_mask, counts) = report.value.unwrap();
    assert_eq!(union_mask, SPEC_UNKEYED_MASK, "counts={counts:?}");
    let expected: Vec<String> = SpecUnkeyedKind::ALL
        .iter()
        .map(|&kind| {
            let n = counts[kind.index()];
            assert!(n > 0, "expected unkeyed rows for {kind:?}");
            format!("census-unkeyed {} {n}", kind.spelling())
        })
        .collect();

    let check = |extra: &[&str], receipt: Option<&str>| {
        let base = [
            "-std=c++20",
            "-fkiln-written-ref-keys",
            "-fsyntax-only",
            "-fkiln-dump-written-ref-census",
            "-v",
        ];
        let o = kiln(&dir, &[&base[..], extra].concat());
        assert_eq!(o.code, 0, "{}", o.stderr);
        if let Some(r) = receipt {
            assert!(o.stderr.contains(r), "{}", o.stderr);
        }
        let got: Vec<_> = o
            .stdout
            .lines()
            .filter(|l| l.starts_with("census-unkeyed "))
            .map(str::to_owned)
            .collect();
        assert_eq!(got, expected);
    };

    check(&["-include", "h.h", "use.cpp"], None);
    let pch = kiln(
        &dir,
        &["-std=c++20", "-fkiln-written-ref-keys", "-x", "c++-header", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    check(&["-include-pch", "h.pch", "use.cpp"], Some("snapshot matches; restoring it"));

    let bmi = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "m.cppm",
            "-o",
            "m.pcm",
        ],
    );
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    check(
        &["-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "import.cpp"],
        Some("imported 'm' from its declaration image"),
    );
}

#[test]
fn libstdcxx_type_traits_default_arg_keys_have_zero_misses() {
    use kiln_ast::written_refs::SubstKind;

    let dir = scratch("type-traits-default-arg-zero-misses");
    let bare = dir.join("bare.cpp");
    std::fs::write(
        &bare,
        "#if __has_include(<type_traits>)\n#include <type_traits>\n\
         #if _GLIBCXX_RELEASE >= 14\n\
         int libstdcxx_14_present = 1;\n\
         #endif\n#endif\n",
    )
    .unwrap();
    let probe = dir.join("probe.cpp");
    std::fs::write(
        &probe,
        "#if __has_include(<type_traits>)\n#include <type_traits>\n\
         #if _GLIBCXX_RELEASE >= 14\n\
         int libstdcxx_14_present = 1;\n\
         enum E1 : unsigned char { e1 = 0 };\n\
         enum E2 : unsigned short { e2 = 0 };\n\
         enum E4 : unsigned int { e4 = 0 };\n\
         enum E8 : unsigned long long { e8 = 0 };\n\
         using ms_int = std::make_signed_t<int>;\n\
         using ms_cint = std::make_signed_t<const int>;\n\
         using ms_e1 = std::make_signed_t<E1>;\n\
         using ms_e4 = std::make_signed_t<E4>;\n\
         using ms_e8 = std::make_signed_t<E8>;\n\
         using mu_int = std::make_unsigned_t<int>;\n\
         using mu_cv = std::make_unsigned_t<const volatile int>;\n\
         using mu_e1 = std::make_unsigned_t<E1>;\n\
         using mu_e2 = std::make_unsigned_t<E2>;\n\
         using mu_e4 = std::make_unsigned_t<E4>;\n\
         using mu_e8 = std::make_unsigned_t<E8>;\n\
         int fn(int);\n\
         using ir = std::invoke_result_t<decltype(&fn), int>;\n\
         using cr = std::common_reference_t<void* const&, void* const&>;\n\
         #endif\n#endif\n",
    )
    .unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (is_bare, path) in [(true, &bare), (false, &probe)] {
            let args = [
                "-std=c++20",
                "-stdlib=libstdc++",
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                compat,
                path.to_str().unwrap(),
            ]
            .map(str::to_owned);
            let result = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
                let ast = fe.ast;
                let name = |d| ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
                if !ast.decls.ids().any(|d| name(d) == Some("libstdcxx_14_present")) {
                    return;
                }
                let refs = &ast.written_refs;
                let mut counts = std::collections::BTreeMap::<(&str, u32), usize>::new();
                for (id, key) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::DefaultArg)
                {
                    let Some(tname) = name(key.template) else { continue };
                    let param = key
                        .parameter()
                        .and_then(|p| ast.template_parm(p))
                        .map_or(0, |tp| u32::from(tp.index));
                    assert_eq!(
                        key.unaccounted(),
                        Some(0),
                        "bare={is_bare} {compat}: DefaultArg {tname}#{param} had unaccounted={:?} misses={}",
                        key.unaccounted(),
                        refs.subst_misses(id),
                    );
                    assert_eq!(
                        refs.subst_misses(id),
                        0,
                        "bare={is_bare} {compat}: DefaultArg {tname}#{param} had misses",
                    );
                    *counts.entry((tname, param)).or_default() += 1;
                }
                if is_bare {
                    assert_eq!(counts.get(&("__make_signed_selector", 1)), Some(&3), "{counts:?}");
                    assert_eq!(counts.get(&("__make_unsigned_selector", 1)), Some(&4), "{counts:?}");
                    assert_eq!(counts.get(&("__is_invocable_impl", 2)), Some(&1), "{counts:?}");
                    assert_eq!(counts.get(&("__select", 2)), Some(&7), "{counts:?}");
                    assert_eq!(counts.get(&("__match_cv_qualifiers", 2)), Some(&7), "{counts:?}");
                    assert_eq!(counts.get(&("__match_cv_qualifiers", 3)), Some(&7), "{counts:?}");
                } else {
                    assert!(
                        counts.get(&("__match_cv_qualifiers", 2)).copied().unwrap_or(0) >= 8,
                        "{counts:?}"
                    );
                    assert!(
                        counts.get(&("__match_cv_qualifiers", 3)).copied().unwrap_or(0) >= 8,
                        "{counts:?}"
                    );
                }
            })
            .unwrap();
            assert_eq!((result.errors, result.value), (0, Some(())), "{:?}", result.first_error);
        }
    }
}

/// WP-5119 ([temp.deduct.general]/8, spec/ast.md §18.14.10): real
/// libstdc++ `<variant>`'s `_Build_FUN` partial for a scoped enumeration
/// and `std::string` copy-initializes the `_Arr<std::string>` array member
/// from the enumeration in a braced list. No converting constructor of
/// `std::string` accepts it, so the match fails in the immediate context:
/// its root holds a `Failed` slot for the written `void_t<...>` and the
/// rest not reached, not a list built over a recovered element. The same
/// when the match is first instantiated while another braced list is
/// checked (the variant is an array element, `F`, or an aggregate member,
/// `G`): that list has its own error state. At clang 19 and 22, when
/// libstdc++'s `<variant>` is available.
#[test]
fn wp5119_libstdcxx_variant_build_fun_braced_element_fails_cleanly() {
    use kiln_ast::types::{ArgView, PrintOptions, print_type};
    use kiln_ast::written_refs::{
        RootTag::{Args, Failed, NotReached},
        SubstKind, SubstOutcome,
    };

    let dir = scratch("wp5119-libstdcxx-variant-build-fun");
    let src = dir.join("t.cpp");
    std::fs::write(
        &src,
        "#if __has_include(<variant>) && __has_include(<string>)\n\
         #include <string>\n#include <variant>\n\
         #ifdef __GLIBCXX__\n\
         int libstdcxx_variant_present = 1;\n\
         enum class E { a };\n\
         static_assert(!std::is_constructible_v<std::variant<std::string>, E>);\n\
         enum class F { a };\n\
         std::variant<std::string, F> vs[] = {F::a};\n\
         enum class G { a };\n\
         struct S { std::variant<std::string, G> m; };\n\
         S s{G::a};\n\
         #endif\n#endif\n",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let args = [
            "-std=c++20",
            "-stdlib=libstdc++",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            compat,
            src.to_str().unwrap(),
        ]
        .map(str::to_owned);
        let result = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            let ast = fe.ast;
            let name = |d| ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
            if !ast.decls.ids().any(|d| name(d) == Some("libstdcxx_variant_present")) {
                return;
            }
            let refs = &ast.written_refs;
            let mut found = std::collections::BTreeMap::new();
            for (id, key) in refs.subst_keys() {
                if key.kind != SubstKind::PartialMatch || name(key.template) != Some("_Build_FUN") {
                    continue;
                }
                let printed: Vec<String> = ast
                    .types
                    .args(key.args)
                    .iter()
                    .filter_map(|a| match a.view() {
                        ArgView::Type(q) => {
                            Some(print_type(&ast.types, ast, q, PrintOptions::SUGARED))
                        }
                        _ => None,
                    })
                    .collect();
                // An enumeration (`E &&`, or `F` / `F &&` for the
                // converting constructor) against the `std::string`
                // alternative.
                let Some(e) = printed.first().map(|t| t.trim_end_matches(" &&")) else {
                    continue;
                };
                if !["E", "F", "G"].contains(&e)
                    || !printed.get(1).is_some_and(|t| t.contains("string"))
                {
                    continue;
                }
                *found.entry(e.to_owned()).or_insert(0) += 1;
                assert_eq!(key.outcome, SubstOutcome::Failed, "{compat}: {printed:?}");
                let tags: Vec<_> = refs.subst_root(id).iter().map(|s| s.tag).collect();
                assert_eq!(tags[..4], [Args, Args, Args, Failed], "{compat}: {printed:?}");
                assert!(tags[4..].iter().all(|&t| t == NotReached), "{compat}: {tags:?}");
                let fail = refs.subst_fail(id).expect("a failure point");
                assert_eq!(
                    fail.reason.diag(),
                    Some(kiln_diag::DiagId::sema_no_viable_conversion),
                    "{compat}: {printed:?}"
                );
            }
            let want = ["E", "F", "G"];
            assert!(want.iter().all(|e| found.contains_key(*e)), "{compat}: {found:?}");
        })
        .unwrap();
        assert_eq!((result.errors, result.value), (0, Some(())), "{:?}", result.first_error);
    }
}

/// WP-4742: `WrittenRefs::subst_region(ast, id)` coordinates for `Deduction`
/// WP-4742 ([temp.deduct]/7-8, [temp.deduct.call], [except.spec]/13,
/// [cpp.include], [module.import]): pattern-relative coordinates for
/// `SubstKind::Deduction` keys (leading return type, trailing return type,
/// parameter type, default template argument, trailing `requires`, and
/// `noexcept` including member late-parsed `noexcept`) survive both PCH
/// snapshot carry and C++20 module BMI declaration-image carry unchanged, for
/// both producer-side and consumer-side deduction attempts.
#[test]
#[allow(clippy::too_many_lines, reason = "verifies direct, PCH, and BMI Deduction coordinates")]
fn deduction_pattern_coordinates_round_trip_through_pch_and_bmi() {
    use kiln_ast::written_refs::{RegionPart, SubstKind};
    type CoordSummary = std::collections::BTreeMap<
        String,
        (
            Vec<(RegionPart, u16, String)>,
            Vec<(RegionPart, u16, String)>,
            Option<(RegionPart, u16, String)>,
        ),
    >;

    let dir = scratch("deduction-region-coords-carry");
    let header = "\
struct X {};
struct Good { using ok = int; static constexpr bool req_ok = false; };
template<class T> typename T::lead_bad lead_fn(T) noexcept(sizeof(typename T::lead_noex) > 0);
inline long lead_fn(...) { return 0; }
template<class T> auto trail_fn(T, typename T::ok) -> typename T::trail_bad;
inline long trail_fn(...) { return 0; }
template<class T> int param_fn(T, typename T::param_bad * = 0);
inline long param_fn(...) { return 0; }
template<class T, class U = typename T::def_bad> int def_fn(T);
inline long def_fn(...) { return 0; }
template<class T, class = typename T::ok> int req_fn(T) requires (T::req_ok);
inline long req_fn(...) { return 0; }
struct Mem {
  template<class T> typename T::mem_bad mem_fn(T) noexcept(sizeof(typename T::mem_noex) > 0);
  static long mem_fn(...) { return 0; }
};
inline long trigger_producer() {
  return lead_fn(X{}) + param_fn(X{});
}
";
    let consumer = "\
long trigger_consumer() {
  Mem m;
  return lead_fn(X{}) + trail_fn(Good{}, 0) + param_fn(X{}) + def_fn(X{}) + req_fn(Good{}) + m.mem_fn(X{});
}
";
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(dir.join("direct.cpp"), format!("{header}\n{consumer}")).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();

    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let pch = kiln(&dir, &[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let bmi = kiln(&dir, &[std, keys, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);

    let collect = |extra_args: &[&str], file: &str| -> CoordSummary {
        let mut args: Vec<String> =
            vec!["-fsyntax-only".to_owned(), std.to_owned(), keys.to_owned()];
        args.extend(extra_args.iter().map(|s| (*s).to_owned()));
        args.push(dir.join(file).to_str().unwrap().to_owned());
        let r = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            let ast = fe.ast;
            let sm = fe.sm;
            let refs = &ast.written_refs;
            let mut out = CoordSummary::new();
            for (id, k) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Deduction) {
                assert_eq!(k.unaccounted(), Some(0));
                let tname = ast
                    .decls
                    .get(k.template)
                    .name()
                    .as_ident()
                    .map(|s| ast.symbols().as_str(s).to_owned())
                    .unwrap_or_default();
                let region: Vec<_> = refs
                    .subst_region(ast, id)
                    .map(|(e, p, i)| {
                        (e, p, i, sm.span_text(refs.get(e).range).unwrap_or("?").to_owned())
                    })
                    .collect();
                let find_coord = |target| {
                    region.iter().find(|&&(e, _, _, _)| e == target).map_or_else(
                        || panic!("{tname}: entry {} missing from subst_region", target.index()),
                        |(_, p, i, s)| (*p, *i, s.clone()),
                    )
                };
                let region_sig: Vec<_> =
                    region.iter().map(|(_, p, i, s)| (*p, *i, s.clone())).collect();
                let row_coords: Vec<_> =
                    refs.subst_rows(id).iter().map(|r| find_coord(r.entry)).collect();
                let fail_coord = refs.subst_fail(id).and_then(|f| f.entry).map(find_coord);
                out.insert(tname, (region_sig, row_coords, fail_coord));
            }
            out
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{:?}", r.first_error);
        r.value.unwrap()
    };

    let direct = collect(&[], "direct.cpp");
    assert_eq!(direct.len(), 6, "{direct:?}");
    assert_eq!(
        direct["lead_fn"].0,
        vec![
            (RegionPart::ReturnType, 0, "lead_bad".to_owned()),
            (RegionPart::Noexcept, 0, "lead_noex".to_owned()),
        ]
    );
    assert_eq!(direct["lead_fn"].2, Some((RegionPart::ReturnType, 0, "lead_bad".to_owned())));
    assert_eq!(
        direct["trail_fn"].0,
        vec![
            (RegionPart::ParamType, 1, "ok".to_owned()),
            (RegionPart::ReturnType, 0, "trail_bad".to_owned()),
        ]
    );
    assert_eq!(direct["trail_fn"].2, Some((RegionPart::ReturnType, 0, "trail_bad".to_owned())));
    assert_eq!(direct["param_fn"].0, vec![(RegionPart::ParamType, 1, "param_bad".to_owned())]);
    assert_eq!(direct["param_fn"].2, Some((RegionPart::ParamType, 1, "param_bad".to_owned())));
    assert_eq!(direct["def_fn"].0, vec![(RegionPart::DefaultArg, 1, "def_bad".to_owned())]);
    assert_eq!(direct["def_fn"].2, Some((RegionPart::DefaultArg, 1, "def_bad".to_owned())));
    assert_eq!(
        direct["req_fn"].0,
        vec![
            (RegionPart::DefaultArg, 1, "ok".to_owned()),
            (RegionPart::Constraint, 0, "req_ok".to_owned()),
        ]
    );
    assert_eq!(
        direct["mem_fn"].0,
        vec![
            (RegionPart::ReturnType, 0, "mem_bad".to_owned()),
            (RegionPart::Noexcept, 0, "mem_noex".to_owned()),
        ]
    );
    assert_eq!(direct["mem_fn"].2, Some((RegionPart::ReturnType, 0, "mem_bad".to_owned())));

    // Verify PCH snapshot carry under `KILN_VERIFY_WRITTEN_REFS=1` (checking
    // every Deduction key's rows and failure entries against `subst_region`
    // after real snapshot restore), by dump equality with `-include h.h`, and
    // under `-fkiln-pch-snapshot=check` (direct `subst_region` coordinate
    // assertions after real PCH restore are also covered in
    // `pch_snapshot::tests::deduction_region_coordinates_survive_real_pch_restore`).
    let verify_pch = Command::new(kilnpp())
        .args([std, keys, "-fsyntax-only", "-include-pch", "h.pch", "-v", "use.cpp"])
        .current_dir(&dir)
        .env("KILN_SNAP_TIMING", "1")
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let verify_stderr = String::from_utf8_lossy(&verify_pch.stderr);
    assert!(verify_pch.status.success(), "{verify_stderr}");
    assert!(verify_stderr.contains("snapshot matches; restoring it"), "{verify_stderr}");
    let dump_flags = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
    let direct_dump = kiln(&dir, &[&dump_flags[..], &["-include", "h.h", "use.cpp"]].concat());
    assert_eq!(direct_dump.code, 0, "{}", direct_dump.stderr);
    let via_pch = kiln(&dir, &[&dump_flags[..], &["-include-pch", "h.pch", "use.cpp"]].concat());
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    assert!(via_pch.stderr.contains("snapshot matches; restoring it"), "{}", via_pch.stderr);
    assert_eq!(
        via_pch.stdout, direct_dump.stdout,
        "PCH snapshot carry must match direct compile written-refs dump"
    );
    let pch_check = kiln(
        &dir,
        &[
            std,
            keys,
            "-fsyntax-only",
            "-fkiln-pch-snapshot=check",
            "-include-pch",
            "h.pch",
            "use.cpp",
        ],
    );
    assert_eq!(pch_check.code, 0, "{}", pch_check.stderr);

    // Verify C++20 module BMI image carry directly via `subst_region(ast, id)`.
    let pcm_arg = format!("-fmodule-file=m={}", dir.join("m.pcm").display());
    let via_bmi = collect(&["-fkiln-bmi-image", &pcm_arg], "import.cpp");
    assert_eq!(via_bmi, direct, "BMI image carry must preserve Deduction region coordinates");
    let bmi_dump =
        kiln(&dir, &[&dump_flags[..], &["-fkiln-bmi-image", &pcm_arg, "import.cpp"]].concat());
    assert_eq!(bmi_dump.code, 0, "{}", bmi_dump.stderr);
    assert!(
        bmi_dump.stderr.contains("imported 'm' from its declaration image"),
        "{}",
        bmi_dump.stderr
    );
}

const WP4720_CARRY_DECLS: &str = "\
struct Base0 {};
template <class T> T mk();
namespace n1 { struct A : Base0 {}; struct D : Base0 {}; char f(Base0); }
namespace n2 { struct C : Base0 {}; long long f(Base0); }
struct Bad {};

template <class T, decltype(f(mk<T>())) N>
struct NT { static constexpr unsigned n = sizeof(N); };

template <class T, class U, decltype(f(mk<T>())) N>
concept CT = sizeof(N) == sizeof(char) || sizeof(U) == 0;

template <class T> concept ProbeSat = requires { typename NT<T, 0>; };
template <class T> concept Hole = CT<T, typename T::missing, 0>;

template <class T, class = void> struct ProbePartial { static constexpr int v = 0; };
template <class T> struct ProbePartial<T, decltype((void)sizeof(NT<T, 0>))> {
    static constexpr int v = 1;
};

static_assert(NT<n1::A, 0>::n == sizeof(char));
static_assert(ProbeSat<n1::A> && !ProbeSat<Bad>);
static_assert(Hole<n1::A>);
static_assert(ProbePartial<n1::A>::v == 1 && ProbePartial<Bad>::v == 0);
";

const WP4720_CARRY_USER: &str = "\
static_assert(NT<n1::D, 0>::n == sizeof(char));
static_assert(NT<n2::C, 0>::n == sizeof(long long));
static_assert(ProbeSat<n2::C>);
";

/// WP-4720: `SubstKind::NttpType` keys (concrete, failed in SFINAE, delegated,
/// and holed partial concept-id) round-trip identically through PCH snapshots.
#[test]
fn wp4720_nttp_type_keys_round_trip_through_pch() {
    let pch_dir = scratch("wp4720-nttp-pch");
    std::fs::write(pch_dir.join("h.h"), WP4720_CARRY_DECLS).unwrap();
    std::fs::write(pch_dir.join("main.cpp"), WP4720_CARRY_USER).unwrap();
    let pch = kiln(
        &pch_dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-ref-keys", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "main.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let via_direct = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "main.cpp",
        ],
    );
    assert_eq!(via_direct.code, 0, "{}", via_direct.stderr);
    assert_eq!(via_pch.stdout, via_direct.stdout, "PCH snapshot vs direct parity");
    for needle in [
        "key=nttp-type:NT@h.h:8:8<n1::A>#1 rows=2 unaccounted=0",
        "key=nttp-type:NT@h.h:8:8<n1::D>#1 rows=2 unaccounted=0",
        "key=nttp-type:NT@h.h:8:8<n2::C>#1 rows=2 unaccounted=0",
        "key=nttp-type:NT@h.h:8:8<Bad>#1 rows=2 unaccounted=0 failed",
        "key=nttp-type:CT@h.h:11:9<n1::A, (no value)>#2 rows=2 unaccounted=0",
        "delegation=nttp-type:NT@h.h:8:8<Bad>#1",
    ] {
        assert!(via_pch.stdout.contains(needle), "missing {needle:?} in:\n{}", via_pch.stdout);
    }
}

/// WP-4720: `SubstKind::NttpType` keys (concrete, failed in SFINAE, delegated
/// from PartialMatch/Alias/DefaultArg, and holed partial concept-id) round-trip
/// identically through native C++20 module declaration images.
#[test]
fn wp4720_nttp_type_keys_round_trip_through_bmi() {
    let mod_decls = "\
namespace n1 { struct A { using type = char; }; struct D { using type = char; }; }
namespace n2 { struct C { using type = long long; }; }
struct Bad {};

template <class...> using void_t = void;

template <class T, typename T::type N>
struct NT { static constexpr decltype(sizeof(N)) n = sizeof(N); };

template <class T, class U, typename T::type N>
concept CT = sizeof(N) == sizeof(char) || sizeof(U) == 0;

template <class T> concept Hole = CT<T, typename T::missing, 0>;

template <class T> using AliasNT = NT<T, 0>;
template <class T, class = NT<T, 0>> struct DefaultNT {};

template <class T, class = void> struct ProbePartial { static constexpr int v = 0; };
template <class T> struct ProbePartial<T, void_t<NT<T, 0>>> { static constexpr int v = 1; };

template <class T, class = void> struct ProbeAlias { static constexpr int v = 0; };
template <class T> struct ProbeAlias<T, void_t<AliasNT<T>>> { static constexpr int v = 1; };

template <class T, class = void> struct ProbeDefault { static constexpr int v = 0; };
template <class T> struct ProbeDefault<T, void_t<DefaultNT<T>>> { static constexpr int v = 1; };

inline constexpr decltype(sizeof(char)) pre_nt = NT<n1::A, 0>::n;
inline constexpr int pre_partial_ok = ProbePartial<n1::A>::v;
inline constexpr int pre_partial_bad = ProbePartial<Bad>::v;
inline constexpr int pre_alias_ok = ProbeAlias<n1::A>::v;
inline constexpr int pre_alias_bad = ProbeAlias<Bad>::v;
inline constexpr int pre_default_ok = ProbeDefault<n1::A>::v;
inline constexpr int pre_default_bad = ProbeDefault<Bad>::v;
";
    let mod_user = "\
static_assert(pre_nt == sizeof(char));
static_assert(pre_partial_ok == 1 && pre_partial_bad == 0);
static_assert(pre_alias_ok == 1 && pre_alias_bad == 0);
static_assert(pre_default_ok == 1 && pre_default_bad == 0);
static_assert(NT<n1::D, 0>::n == sizeof(char));
static_assert(NT<n2::C, 0>::n == sizeof(long long));
static_assert(Hole<n1::A>);
";

    let bmi_dir = scratch("wp4720-nttp-bmi");
    std::fs::write(
        bmi_dir.join("wp4720_m.cppm"),
        format!("export module wp4720_m;\nexport {{\n{mod_decls}}}\n"),
    )
    .unwrap();
    std::fs::write(bmi_dir.join("main_mod.cpp"), format!("import wp4720_m;\n{mod_user}")).unwrap();
    let made = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "wp4720_m.cppm",
            "-o",
            "wp4720_m.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_img = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4720_m=wp4720_m.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp4720_m' from its declaration image"),
        "{}",
        via_img.stderr
    );
    let via_replay = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fno-kiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4720_m=wp4720_m.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay parity");
    for needle in [
        "key=nttp-type:NT@wp4720_m.cppm:10:8<n1::A>#1 rows=1 unaccounted=0",
        "key=nttp-type:NT@wp4720_m.cppm:10:8<n1::D>#1 rows=1 unaccounted=0",
        "key=nttp-type:NT@wp4720_m.cppm:10:8<n2::C>#1 rows=1 unaccounted=0",
        "key=nttp-type:NT@wp4720_m.cppm:10:8<Bad>#1 rows=1 unaccounted=0 failed",
        "key=nttp-type:CT@wp4720_m.cppm:13:9<n1::A, (no value)>#2 rows=1 unaccounted=0",
        "delegation=nttp-type:NT@wp4720_m.cppm:10:8<Bad>#1",
    ] {
        assert!(via_img.stdout.contains(needle), "missing {needle:?} in:\n{}", via_img.stdout);
    }
}

/// WP-4720: libstdc++ `<utility>` `std::pair` constructors and `std::enable_if`
/// NTTP gates produce zero `SpecUnkeyedKind::NttpType` marks across C++11/14/17/20
/// and compat 19/22. In libstdc++ 14, `std::pair`'s C++11/14/17 `enable_if<...,
/// bool>::type` constraints live on member constructor templates (covered by
/// specialization rekeying on success and `SubstKind::Deduction` keys on SFINAE
/// failure), while `PairGate` exercises a class-template `std::enable_if` NTTP
/// gate that commits `SubstKind::NttpType` keys on head.
#[test]
fn wp4720_libstdcxx_pair_nttp_type_has_zero_unkeyed() {
    use kiln_ast::written_refs::{SpecUnkeyedKind, SubstKind};

    let dir = scratch("wp4720-libstdcxx-pair");
    let path = dir.join("pair_probe.cpp");
    std::fs::write(
        &path,
        "#if __has_include(<utility>) && __has_include(<type_traits>)\n\
         #include <utility>\n\
         #include <type_traits>\n\
         #if _GLIBCXX_RELEASE >= 14\n\
         int libstdcxx_14_present = 1;\n\
         struct NoDef { int v; constexpr NoDef(int x) : v(x) {} };\n\
         struct ExpDef { explicit constexpr ExpDef() = default; };\n\
         template <class T,\n\
                   typename std::enable_if<\n\
                       std::is_constructible<std::pair<T, int>, int, int>::value,\n\
                       bool>::type = true>\n\
         struct PairGate { static constexpr int ok = 1; };\n\
         void use_pairs() {\n\
             std::pair<int, int> p0;\n\
             std::pair<int, int> p1(1, 2);\n\
             std::pair<int, double> p2(p1);\n\
             std::pair<int, NoDef> p3(1, NoDef(3));\n\
             std::pair<int, ExpDef> p4;\n\
             PairGate<int> g1;\n\
             PairGate<NoDef> g2;\n\
             (void)p0; (void)p2; (void)p3; (void)p4; (void)g1; (void)g2;\n\
         }\n\
         static_assert(std::is_default_constructible<std::pair<int, int>>::value, \"\");\n\
         static_assert(!std::is_default_constructible<std::pair<int, NoDef>>::value, \"\");\n\
         static_assert(std::is_constructible<std::pair<int, NoDef>, int, int>::value, \"\");\n\
         #endif\n#endif\n",
    )
    .unwrap();

    for std_flag in ["-std=c++11", "-std=c++14", "-std=c++17", "-std=c++20"] {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let args = [
                std_flag,
                "-stdlib=libstdc++",
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                compat,
                path.to_str().unwrap(),
            ]
            .map(str::to_owned);
            let result = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
                let ast = fe.ast;
                let name = |d| ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
                if !ast.decls.ids().any(|d| name(d) == Some("libstdcxx_14_present")) {
                    return;
                }
                let unkeyed_nttp = ast
                    .written_refs
                    .specs()
                    .filter(|(_, r)| r.was_unkeyed(SpecUnkeyedKind::NttpType))
                    .count();
                assert_eq!(
                    unkeyed_nttp, 0,
                    "{std_flag} {compat}: expected 0 unkeyed nttp-type rows on libstdc++ std::pair"
                );
                let gate_keys = ast
                    .written_refs
                    .subst_keys()
                    .filter(|(_, k)| {
                        k.kind == SubstKind::NttpType && name(k.template) == Some("PairGate")
                    })
                    .count();
                assert_eq!(
                    gate_keys, 2,
                    "{std_flag} {compat}: expected 2 NttpType keys for PairGate<int/NoDef>"
                );
                if std_flag != "-std=c++20" {
                    let pair_deduce = ast
                        .written_refs
                        .subst_keys()
                        .filter(|(_, k)| {
                            k.kind == SubstKind::Deduction
                                && ast.decls.get(k.template).name().kind()
                                    == kiln_ast::names::DeclNameKind::Constructor
                                && ast.semantic_parent(k.template).and_then(name) == Some("pair")
                        })
                        .count();
                    assert!(
                        pair_deduce > 0,
                        "{std_flag} {compat}: expected failed std::pair constructor Deduction keys"
                    );
                }
            })
            .unwrap();
            assert_eq!((result.errors, result.value), (0, Some(())), "{:?}", result.first_error);
        }
    }
}

const WP4687_MEMBER_USING_BODY: &str = "\
template <class T> struct TupleOf { using type = T*; };
template <class A, class B> struct Common {
    Common() = default;
    Common(int) {}
};
template <class B> struct Base {
    using inner = B;
    using inner_type = B;
    int g() { return 2; }
    template <class U> struct X { int h() { return 3; } };
};
template <class T>
struct S
    : Common<S, typename TupleOf<T>::type>,
      Base<typename TupleOf<T>::type>,
      Base<typename TupleOf<T>::type>::template X<typename Base<typename TupleOf<T>::type>::inner> {
    using Common<S, typename TupleOf<T>::type>::Common;
    using Base<typename TupleOf<T>::type>::g;
    using typename Base<typename TupleOf<T>::type>::inner_type;
    using Base<typename TupleOf<T>::type>::template X<typename Base<typename TupleOf<T>::type>::inner>::h;
};
";

#[test]
fn wp4687_member_using_nns_spec_rows_carry_through_pch() {
    let dir = scratch("wp4687-member-using-pch");
    let hdr = dir.join("hdr.h");
    let pch = dir.join("hdr.pch");
    let tu = dir.join("tu.cpp");
    std::fs::write(&hdr, format!("#pragma once\n{WP4687_MEMBER_USING_BODY}")).unwrap();
    std::fs::write(&tu, "S<int> s(1);\nint r = s.g() + s.h();\nS<int>::inner_type p = nullptr;\n")
        .unwrap();

    for keys in [false, true] {
        let mut build_args = vec!["-std=c++20", "-fkiln-written-refs"];
        if keys {
            build_args.push("-fkiln-written-ref-keys");
        }
        build_args.extend(["-x", "c++-header", hdr.to_str().unwrap(), "-o", pch.to_str().unwrap()]);
        let build = kiln(&dir, &build_args);
        assert_eq!(build.code, 0, "pch build (keys={keys}):\n{}", build.stderr);

        let mut direct_args = vec!["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs"];
        let mut snap_args = vec!["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs"];
        if keys {
            direct_args.push("-fkiln-written-ref-keys");
            snap_args.push("-fkiln-written-ref-keys");
        }
        direct_args.extend(["-include", hdr.to_str().unwrap(), tu.to_str().unwrap()]);
        snap_args.extend(["-include-pch", pch.to_str().unwrap(), tu.to_str().unwrap()]);
        let direct = kiln(&dir, &direct_args);
        assert_eq!(direct.code, 0, "direct (keys={keys}):\n{}", direct.stderr);
        let snap = kiln(&dir, &snap_args);
        assert_eq!(snap.code, 0, "pch snap (keys={keys}):\n{}", snap.stderr);
        assert!(!direct.stdout.contains("spec-miss"), "direct spec-miss:\n{}", direct.stdout);
        assert!(!snap.stdout.contains("spec-miss"), "pch spec-miss:\n{}", snap.stdout);
        assert_eq!(direct.stdout, snap.stdout, "PCH dump mismatch (keys={keys})");
        let rows = snap
            .stdout
            .lines()
            .filter(|l| {
                l.contains("type  'type' -> TupleOf<int>::type") && l.contains("spec=S<int>")
            })
            .count();
        assert_eq!(rows, 9, "expected 9 spec rows through PCH (keys={keys}):\n{}", snap.stdout);
        for needle in [
            "hdr.h:21:37-21:41  type  'type' -> TupleOf<int>::type@",
            "hdr.h:21:90-21:94  type  'type' -> TupleOf<int>::type@",
            "hdr.h:21:97-21:102  type  'inner' -> Base<int *>::inner@",
        ] {
            assert!(
                snap.stdout.lines().any(|l| l.starts_with(needle) && l.contains("spec=S<int>")),
                "missing `{needle}` through PCH (keys={keys}):\n{}",
                snap.stdout
            );
        }
    }
}

#[test]
fn wp4687_member_using_nns_spec_rows_carry_through_bmi() {
    let dir = scratch("wp4687-member-using-bmi");
    let module = "wp4687_using";
    std::fs::write(
        dir.join("wp4687_using.cppm"),
        format!("export module {module};\nexport {{\n{WP4687_MEMBER_USING_BODY}}}\n"),
    )
    .unwrap();
    let imp = dir.join("imp.cpp");
    std::fs::write(
        &imp,
        format!(
            "import {module};\nS<int> s(1);\nint r = s.g() + s.h();\nS<int>::inner_type p = nullptr;\n"
        ),
    )
    .unwrap();
    let built = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4687_using.cppm",
            "-o",
            "wp4687_using.pcm",
        ],
    );
    assert_eq!(built.code, 0, "bmi build:\n{}", built.stderr);
    for keys in [false, true] {
        let mut imp_args = vec![
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4687_using=wp4687_using.pcm",
        ];
        if keys {
            imp_args.push("-fkiln-written-ref-keys");
        }
        imp_args.push("imp.cpp");
        let via_bmi = kiln(&dir, &imp_args);
        assert_eq!(via_bmi.code, 0, "bmi import (keys={keys}):\n{}", via_bmi.stderr);
        assert!(
            !via_bmi.stdout.contains("spec-miss"),
            "bmi spec-miss (keys={keys}):\n{}",
            via_bmi.stdout
        );
        let rows = via_bmi
            .stdout
            .lines()
            .filter(|l| {
                l.contains("type  'type' -> TupleOf<int>::type") && l.contains("spec=S<int>")
            })
            .count();
        assert_eq!(rows, 9, "expected 9 spec rows through BMI (keys={keys}):\n{}", via_bmi.stdout);
        for needle in [
            "wp4687_using.cppm:22:37-22:41  type  'type' -> TupleOf<int>::type@",
            "wp4687_using.cppm:22:90-22:94  type  'type' -> TupleOf<int>::type@",
            "wp4687_using.cppm:22:97-22:102  type  'inner' -> Base<int *>::inner@",
        ] {
            assert!(
                via_bmi.stdout.lines().any(|l| l.starts_with(needle) && l.contains("spec=S<int>")),
                "missing `{needle}` through BMI (keys={keys}):\n{}",
                via_bmi.stdout
            );
        }
    }
}

/// WP-4788, spec/ast.md §18.9.4 & §18.9.5, spec/pch.md (`FORMAT_VERSION` 273):
/// `SpecMiss::frame` round-trips identically through PCH snapshots for every
/// natural frame class (`instantiation`, `keyless-frame`, `committed-repeat`,
/// `discarded-no-key`).
#[test]
fn wp4788_spec_miss_frame_round_trips_through_pch() {
    let header_src = "\
struct S { struct X { int m; }; };
template <class T> inline int body(T) {
  auto l = [] { return requires(typename T::X p) { p.m; }; };
  typename T::X o{};
  return l() + o.m;
}
inline int r_inst = body(S{});

namespace ns { struct Tag {}; }
template <class T>
auto probe(T t) -> decltype(first_fn(t), second_fn(t), 0) { return 1; }
inline int probe(...) { return 0; }
inline int r_rep_a = probe(ns::Tag{});
namespace ns { int first_fn(Tag); }
inline int r_rep_b = probe(ns::Tag{});

template <class T> struct Outer {
  template <class U> struct Inner {
    Inner(U, typename T::X = {});
  };
};
inline Outer<S>::Inner r_kl(1);

template <class T> auto len(T t) -> decltype(t.size()) { return t.size(); }
inline int len(...) { return 0; }
inline int r_dnk = len(1);
";

    for keys in [true, false] {
        let dir = scratch(if keys { "wp4788-pch-keys" } else { "wp4788-pch-plain" });
        std::fs::write(dir.join("h.h"), header_src).unwrap();
        std::fs::write(dir.join("u.cpp"), "int use_all = r_inst + r_rep_b + r_dnk;\n").unwrap();
        let mode_flag = if keys { "-fkiln-written-ref-keys" } else { "-fkiln-written-refs" };
        let built = kiln(
            &dir,
            &["-std=c++20", "-x", "c++-header", "-emit-pch", mode_flag, "h.h", "-o", "h.pch"],
        );
        assert_eq!(built.code, 0, "pch build (keys={keys}):\n{}", built.stderr);
        let via_pch = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                mode_flag,
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.pch",
                "u.cpp",
            ],
        );
        assert_eq!(via_pch.code, 0, "pch use (keys={keys}):\n{}", via_pch.stderr);
        let direct = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                mode_flag,
                "-fkiln-dump-written-refs",
                "-include",
                "h.h",
                "u.cpp",
            ],
        );
        assert_eq!(direct.code, 0, "direct (keys={keys}):\n{}", direct.stderr);
        assert_eq!(via_pch.stdout, direct.stdout, "PCH parity (keys={keys})");
        assert!(
            via_pch.stdout.contains("spec=body<S>@h.h:2:31 frame=instantiation"),
            "missing Instantiation miss through PCH (keys={keys}):\n{}",
            via_pch.stdout
        );
        assert!(
            via_pch.stdout.contains("spec=Outer::Inner@h.h:18:29 frame=keyless-frame"),
            "missing KeylessFrame miss through PCH (keys={keys}):\n{}",
            via_pch.stdout
        );
        if keys {
            assert!(
                via_pch.stdout.contains("spec=probe@h.h:11:6 frame=committed-repeat"),
                "missing CommittedRepeat miss through PCH (keys=true):\n{}",
                via_pch.stdout
            );
        } else {
            assert!(
                via_pch.stdout.contains("spec=len@h.h:24:25 frame=discarded-no-key"),
                "missing DiscardedNoKey miss through PCH (keys=false):\n{}",
                via_pch.stdout
            );
        }
    }
}

/// WP-4788, spec/ast.md §18.9.4 & §18.9.5, spec/modules.md (`IMAGE_VERSION` 181):
/// `SpecMiss::frame` round-trips identically through BMI declaration images
/// (all 5 variants including `Unknown`, `KeylessFrame`, and `CommittedRepeat`
/// are also unit-tested in `bmi_image::refs::tests`).
#[test]
fn wp4788_spec_miss_frame_round_trips_through_bmi() {
    let bmi_decls = "\
template <class...> using void_t = void;
struct S { struct X { int m; }; };
template <class T> inline int body(T) {
  bool b = requires(typename T::X) { true; };
  typename T::X o{};
  return b + o.m;
}
inline int r_inst = body(S{});

template <class T, class = void> struct PDepAgg { static constexpr int v = 0; };
template <class T> struct PDepAgg<T, void_t<decltype(T{.a = 1})>> {
  static constexpr int v = 1;
};
inline constexpr int r_dnk = PDepAgg<int>::v;
";
    for keys in [true, false] {
        let dir = scratch(if keys { "wp4788-bmi-keys" } else { "wp4788-bmi-plain" });
        let mod_src = format!("export module wp4788_m;\nexport {{\n{bmi_decls}}}\n");
        std::fs::write(dir.join("wp4788_m.cppm"), &mod_src).unwrap();
        std::fs::write(dir.join("imp.cpp"), "import wp4788_m;\nint use_all = r_inst + r_dnk;\n")
            .unwrap();
        let mode_flag = if keys { "-fkiln-written-ref-keys" } else { "-fkiln-written-refs" };
        let built = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-bmi-image",
                "--precompile",
                mode_flag,
                "-x",
                "c++-module",
                "wp4788_m.cppm",
                "-o",
                "wp4788_m.pcm",
            ],
        );
        assert_eq!(built.code, 0, "bmi build (keys={keys}):\n{}", built.stderr);
        let via_img = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-v",
                "-fkiln-bmi-image",
                mode_flag,
                "-fkiln-dump-written-refs",
                "-fmodule-file=wp4788_m=wp4788_m.pcm",
                "imp.cpp",
            ],
        );
        assert_eq!(via_img.code, 0, "bmi img (keys={keys}):\n{}", via_img.stderr);
        assert!(
            via_img.stderr.contains("imported 'wp4788_m' from its declaration image"),
            "expected declaration-image import (keys={keys}):\n{}",
            via_img.stderr
        );
        let via_replay = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                mode_flag,
                "-fkiln-dump-written-refs",
                "-fmodule-file=wp4788_m=wp4788_m.cppm",
                "imp.cpp",
            ],
        );
        assert_eq!(via_replay.code, 0, "bmi replay (keys={keys}):\n{}", via_replay.stderr);
        assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay parity (keys={keys})");
        assert!(
            via_img.stdout.contains("spec=body<S>@wp4788_m.cppm:5:31 frame=instantiation"),
            "missing Instantiation miss through BMI (keys={keys}):\n{}",
            via_img.stdout
        );
        // WP-4979: with keys on, the failed designator commits a failed
        // partial key instead of the `discarded-no-key` miss.
        if keys {
            assert!(
                via_img.stdout.contains(
                    "designator  'a' -> (unresolved) key=partial:PDepAgg@wp4788_m.cppm:13:27<int, void> failed"
                ),
                "missing the failed PDepAgg<int> key through BMI (keys=true):\n{}",
                via_img.stdout
            );
        } else {
            assert!(
                via_img.stdout.contains("spec=PDepAgg@wp4788_m.cppm:13:27 frame=discarded-no-key"),
                "missing DiscardedNoKey miss through BMI (keys=false):\n{}",
                via_img.stdout
            );
        }
    }
}

fn assert_wp4659_member_default_complete(label: &str, dump: &str) {
    assert!(
        dump.lines().any(|l| l.starts_with("keys  key=default:O<A>::I@")
            && no_cert(l).ends_with(" rows=1 unaccounted=0")),
        "{label}: expected complete default key:\n{dump}"
    );
    assert!(
        dump.lines().any(|l| l.contains("template  'Y'")
            && l.contains("key=default:O<A>::I@")
            && l.contains("routes=member(A@")
            && l.contains("->A::Y@")),
        "{label}: expected replayed member route for 'Y':\n{dump}"
    );
}

/// WP-4659: member-template default arguments reading an enclosing template
/// parameter carry their replayed enclosing-class route through PCH and C++20
/// module BMI image when the enclosing specialization is instantiated in the
/// prefix/module and the member template is instantiated in the consumer.
#[test]
fn wp4659_member_template_default_carries_through_pch_and_bmi() {
    let dir = scratch("wp4659-member-default-carry");
    let header = "\
struct A { template<class U> struct Y { using type = U; }; };
template<class T> struct O {
    template<class U, class V = typename T::template Y<U>> struct I {};
};
inline constexpr unsigned long sz = sizeof(O<A>);
";
    let consumer = "using Use = O<A>::I<int>;\n";

    // 1. Recorded PCH: O<A> completed in header, O<A>::I<int> in consumer.
    std::fs::write(dir.join("hdr.h"), header).unwrap();
    std::fs::write(dir.join("tu.cpp"), consumer).unwrap();
    let pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-header",
            "hdr.h",
            "-o",
            "hdr.pch",
        ],
    );
    assert_eq!(pch.code, 0, "pch: {}", pch.stderr);
    let from_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-dump-written-refs",
            "-fkiln-written-ref-keys",
            "-include-pch",
            "hdr.pch",
            "tu.cpp",
        ],
    );
    assert_eq!(from_pch.code, 0, "from_pch: {}", from_pch.stderr);
    assert!(from_pch.stderr.contains("snapshot-timing: restore"), "{}", from_pch.stderr);
    assert_wp4659_member_default_complete("pch", &from_pch.stdout);

    // 2. Recorded C++20 module BMI image: O<A> completed in module, O<A>::I<int> in consumer.
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("use_m.cpp"), format!("import m;\n{consumer}")).unwrap();
    let bmi = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "--precompile",
            "-x",
            "c++-module",
            "m.cppm",
            "-o",
            "m.pcm",
        ],
    );
    assert_eq!(bmi.code, 0, "bmi: {}", bmi.stderr);
    let from_bmi = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fkiln-written-ref-keys",
            "-fmodule-file=m=m.pcm",
            "use_m.cpp",
        ],
    );
    assert_eq!(from_bmi.code, 0, "from_bmi: {}", from_bmi.stderr);
    assert!(
        from_bmi.stderr.contains("imported 'm' from its declaration image"),
        "{}",
        from_bmi.stderr
    );
    assert_wp4659_member_default_complete("bmi", &from_bmi.stdout);
}

/// WP-4659: when the enclosing specialization came from an unrecorded PCH or
/// an unrecorded BMI, the consumer's member-template default key fails closed
/// instead of reporting unaccounted=0 without the enclosing route.
#[test]
fn wp4659_member_template_default_unrecorded_prefix_fails_closed() {
    let dir = scratch("wp4659-member-default-unrecorded");
    let header = "\
struct A { template<class U> struct Y { using type = U; }; };
template<class T> struct O {
    template<class U, class V = typename T::template Y<U>> struct I {};
};
inline constexpr unsigned long sz = sizeof(O<A>);
";
    let consumer = "using Use = O<A>::I<int>;\n";

    // 1. Unrecorded PCH (compiled without -fkiln-written-refs): fail closed.
    std::fs::write(dir.join("hdr.h"), header).unwrap();
    std::fs::write(dir.join("tu.cpp"), consumer).unwrap();
    let unrec_pch = kiln(&dir, &["-std=c++20", "-x", "c++-header", "hdr.h", "-o", "unrec.pch"]);
    assert_eq!(unrec_pch.code, 0, "unrec_pch: {}", unrec_pch.stderr);
    let from_unrec = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-dump-written-refs",
            "-fkiln-written-ref-keys",
            "-include-pch",
            "unrec.pch",
            "tu.cpp",
        ],
    );
    assert_eq!(from_unrec.code, 0, "from_unrec: {}", from_unrec.stderr);
    assert!(from_unrec.stderr.contains("snapshot-timing: restore"), "{}", from_unrec.stderr);
    assert!(
        from_unrec.stdout.starts_with("unrecorded  precompiled prefix")
            && from_unrec.stdout.lines().any(|l| l.starts_with("keys  key=default:O<A>::I@")
                && no_cert(l).ends_with(" rows=0 unaccounted=?")),
        "unrecorded pch must fail closed with unaccounted=?:\n{}",
        from_unrec.stdout
    );

    // 2. Unrecorded BMI (compiled without -fkiln-written-refs): fail closed.
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("use_m.cpp"), format!("import m;\n{consumer}")).unwrap();
    let unrec_bmi = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "m.cppm",
            "-o",
            "m.pcm",
        ],
    );
    assert_eq!(unrec_bmi.code, 0, "unrec_bmi: {}", unrec_bmi.stderr);
    let from_unrec_bmi = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fkiln-written-ref-keys",
            "-fmodule-file=m=m.pcm",
            "use_m.cpp",
        ],
    );
    assert_eq!(from_unrec_bmi.code, 0, "from_unrec_bmi: {}", from_unrec_bmi.stderr);
    assert!(
        from_unrec_bmi.stderr.contains("imported 'm' from its declaration image"),
        "{}",
        from_unrec_bmi.stderr
    );
    assert!(
        from_unrec_bmi.stdout.starts_with("unrecorded  module m (")
            && from_unrec_bmi.stdout.lines().any(|l| l.starts_with("keys  key=default:O<A>::I@")
                && no_cert(l).ends_with(" rows=0 unaccounted=?")),
        "unrecorded bmi must fail closed with unaccounted=?:\n{}",
        from_unrec_bmi.stdout
    );
}

/// WP-4767: member `Alias` and `DefaultArg` keys carrying `RouteKind::Member`
/// routes for unqualified dependent `using`-declarations round-trip identically
/// through both PCH snapshots and native BMI declaration images.
#[test]
#[allow(clippy::too_many_lines, reason = "PCH snapshot and BMI image parity test")]
fn wp4767_member_using_decl_routes_round_trip_pch_and_bmi() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{Route, RouteKind, SubstKind};

    let shared = "\
struct Base { enum { V = 6 }; static constexpr int x = 7; using T_mem = int; };
enum class SE { V = 2 };
struct UseEnum { using enum SE; };
template<class, int> struct P {};
template<class T> struct O : T {
  using T::V;
  template<class U> using I = P<U, (int)V>;
  template<class U, int N = (int)V + (int)sizeof(U)> struct D {};
};
template<class T> struct O2 : T {
  using T::x;
  using typename T::T_mem;
  template<class U> using Ix = P<U, x>;
  template<class U, int N = x + (int)sizeof(U)> struct Dx {};
  template<class U> using It = P<T_mem, (int)sizeof(U)>;
  template<class U, class W = P<T_mem, (int)sizeof(U)>> struct Dt {};
};
O<Base>::I<int> pre_a;
O<UseEnum>::D<int> pre_b;
O2<Base>::It<int> pre_c;
O2<Base>::Dt<int> pre_d;
";
    let consumer = "\
O<UseEnum>::I<int> post_a;
O<Base>::D<int> post_b;
O2<Base>::Ix<int> post_c;
O2<Base>::Dx<int> post_d;
";

    let check_ast = |ast: &kiln_ast::Ast, expected_aliases: usize, expected_defaults: usize| {
        let refs = &ast.written_refs;
        let mut aliases = 0;
        let mut defaults = 0;
        for (id, key) in refs.subst_keys() {
            match key.kind {
                SubstKind::Alias => aliases += 1,
                SubstKind::DefaultArg => defaults += 1,
                _ => continue,
            }
            assert_eq!(key.unaccounted(), Some(0));
            assert_eq!(refs.subst_misses(id), 0);
            let using_row = refs
                .subst_rows(id)
                .iter()
                .find(|r| r.found.is_some_and(|f| ast.decls.get(f).kind() == DeclKind::UsingShadow))
                .expect("expected using-shadow row");
            let shadow = using_row.found.unwrap();
            let owner = ast.first(ast.decls.get(shadow).ctx().unwrap());
            assert_eq!(using_row.naming_class, None);
            assert!(refs.subst_routes_complete(using_row));
            assert_eq!(
                refs.subst_routes(using_row),
                &[Route { kind: RouteKind::Member { class: owner }, found: shadow }]
            );
        }
        assert_eq!((aliases, defaults), (expected_aliases, expected_defaults));
    };

    // 1. PCH snapshot parity
    let pch_dir = scratch("wp4767-pch");
    std::fs::write(pch_dir.join("h.h"), shared).unwrap();
    std::fs::write(pch_dir.join("main.cpp"), consumer).unwrap();
    let made = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "-fkiln-written-ref-keys",
            "h.h",
            "-o",
            "h.pch",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_pch = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-pch-snapshot=load",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-written-ref-census",
            "-include-pch",
            "h.pch",
            "main.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    assert!(via_pch.stderr.contains("snapshot matches; restoring it"), "{}", via_pch.stderr);
    let via_direct = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-written-ref-census",
            "-include",
            "h.h",
            "main.cpp",
        ],
    );
    assert_eq!(via_direct.code, 0, "{}", via_direct.stderr);
    assert_eq!(via_pch.stdout, via_direct.stdout, "PCH snapshot vs direct parity");
    assert!(via_pch.stdout.contains("routes=member(O<Base>@"), "{}", via_pch.stdout);
    assert!(via_pch.stdout.contains("routes=member(O<UseEnum>@"), "{}", via_pch.stdout);
    assert!(via_pch.stdout.contains("routes=member(O2<Base>@"), "{}", via_pch.stdout);

    let direct_args = [
        "-std=c++20",
        "-fsyntax-only",
        "-fkiln-written-ref-keys",
        "-include",
        pch_dir.join("h.h").to_str().unwrap(),
        pch_dir.join("main.cpp").to_str().unwrap(),
    ]
    .map(str::to_owned);
    let res = run_front_end("kiln++", &direct_args, FrontEndOptions::default(), |fe| {
        check_ast(fe.ast, 4, 4);
    })
    .unwrap();
    assert_eq!((res.errors, res.value), (0, Some(())), "{:?}", res.first_error);

    // 2. Native BMI declaration image parity (template exported from module
    // declaration image; enclosing specialization and member Alias/DefaultArg
    // instantiated in consumer).
    let bmi_shared = "\
struct Base { using T_mem = int; };
template<class, int> struct P {};
template<class T> struct O2 : T {
  using typename T::T_mem;
  template<class U> using It = P<T_mem, (int)sizeof(U)>;
  template<class U, class W = P<T_mem, (int)sizeof(U)>> struct Dt {};
};
";
    let bmi_consumer = "\
O2<Base>::It<int> post_t;
O2<Base>::Dt<int> post_d;
";
    let bmi_dir = scratch("wp4767-bmi");
    std::fs::write(
        bmi_dir.join("wp4767_m.cppm"),
        format!("export module wp4767_m;\nexport {{\n{bmi_shared}}}\n"),
    )
    .unwrap();
    std::fs::write(bmi_dir.join("main_mod.cpp"), format!("import wp4767_m;\n{bmi_consumer}"))
        .unwrap();
    let made = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "wp4767_m.cppm",
            "-o",
            "wp4767_m.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_img = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-written-ref-census",
            "-fmodule-file=wp4767_m=wp4767_m.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp4767_m' from its declaration image"),
        "{}",
        via_img.stderr
    );
    let via_replay = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fno-kiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-written-ref-census",
            "-fmodule-file=wp4767_m=wp4767_m.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay parity");

    let bmi_args = [
        "-std=c++20",
        "-fsyntax-only",
        "-fkiln-bmi-image",
        "-fkiln-written-ref-keys",
        &format!("-fmodule-file=wp4767_m={}", bmi_dir.join("wp4767_m.pcm").display()),
        bmi_dir.join("main_mod.cpp").to_str().unwrap(),
    ]
    .map(str::to_owned);
    let res = run_front_end("kiln++", &bmi_args, FrontEndOptions::default(), |fe| {
        check_ast(fe.ast, 1, 1);
    })
    .unwrap();
    assert_eq!((res.errors, res.value), (0, Some(())), "{:?}", res.first_error);
}

#[test]
fn wp4477_shared_declarator_and_macro_round_trip_through_pch() {
    let hdr = "\
#define PASS(x) x
#define DECL_MP(id) void (Fn<typename T::X>::*id)(typename T::X);
template <class F> struct Fn {};
struct S1 { struct X {}; };
struct S2 { struct X {}; };
template <class T> struct Box {
    PASS(typename T::X) (*g)(PASS(typename T::X)), (*h)(PASS(typename T::X));
    void (Fn<typename T::X>::*mp)(int), (Fn<typename T::X>::*mq)(typename T::X);
    int (*arr[sizeof(typename T::X)])(typename T::X);
    DECL_MP(m1)
    DECL_MP(m2)
};
template <class T> void fp(void (*cb)(typename T::X), typename T::X) {}
";
    let user = "\
Box<S1> b1;
Box<S2> b2;
void use_fp() {
    fp<S1>(nullptr, {});
    fp<S2>(nullptr, {});
}
";
    let pch_dir = scratch("wp4477-extent-pch");
    std::fs::write(pch_dir.join("h.h"), hdr).unwrap();
    std::fs::write(pch_dir.join("main.cpp"), user).unwrap();
    let pch = kiln(
        &pch_dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-ref-keys", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "main.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let via_direct = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "main.cpp",
        ],
    );
    assert_eq!(via_direct.code, 0, "{}", via_direct.stderr);
    assert!(
        !via_pch.stdout.contains("spec-miss"),
        "unexpected spec-miss in PCH dump:\n{}",
        via_pch.stdout
    );
    assert_eq!(via_pch.stdout, via_direct.stdout, "PCH snapshot vs direct parity");
}

/// WP-4790: selection-place attempt links (including repeated committed
/// `Deduction` and `PartialMatch` keys tried in the producer and reused in the
/// consumer) round-trip identically through PCH snapshots (`FORMAT_VERSION` 293)
/// and native module declaration images (`IMAGE_VERSION` 188).
#[test]
fn wp4790_selection_place_attempts_round_trip_through_pch_and_module_image() {
    let dir = scratch("wp4790-place-attempts-carry");
    let body = "\
template <bool B, class T = void> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };
using CarryFail = EnableIf<false, int>;
template <class T> struct Box { static constexpr int v = 0; };
template <class T> struct Box<const T> { static constexpr int v = 1; };
struct Stream { Stream &operator<<(int); };
struct SubStream : Stream {};
template <class S, class T, typename EnableIf<sizeof(T) == 999, int>::type = 0>
S &operator<<(S &s, const T &);
inline void prod_use(SubStream &s) {
    s << 1;
    (void)Box<const int>::v;
}
";
    let consumer_body = "\
void cons_use(SubStream &s) {
    s << 2;
    (void)Box<const int>::v;
}
";
    std::fs::write(dir.join("prod.h"), format!("\n\n{body}")).unwrap();
    std::fs::write(dir.join("prod.cppm"), format!("export module prod;\nexport {{\n{body}}}\n"))
        .unwrap();
    std::fs::write(dir.join("direct.cpp"), format!("\n{consumer_body}")).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import prod;\n{consumer_body}")).unwrap();

    let run = |args: &[&str]| {
        let out = kiln(&dir, &[&["-std=c++20", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "{}", out.stderr);
        out
    };
    let place_lines = |out: &Out, src_name: &str| -> Vec<String> {
        let mut lines: Vec<String> = out
            .stdout
            .lines()
            .filter(|l| l.starts_with("keys  ") && l.contains(" place="))
            .map(|l| l.replace(src_name, "prod.h").replace("import.cpp", "direct.cpp"))
            .collect();
        lines.sort();
        lines
    };

    let direct =
        run(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "prod.h", "direct.cpp"]);
    let expected = place_lines(&direct, "prod.h");
    // Must have >=2 places for the repeated `operator<<` Deduction key (producer + consumer)
    // and >=2 places for the repeated `Box<const int>` PartialMatch key (producer + consumer).
    assert!(
        expected.iter().filter(|l| l.contains("key=deduce:")).count() >= 2,
        "expected >=2 Deduction place= lines across producer and consumer:\n{}",
        direct.stdout
    );
    assert!(
        expected.iter().filter(|l| l.contains("key=partial:")).count() >= 2,
        "expected >=2 PartialMatch place= lines across producer and consumer:\n{}",
        direct.stdout
    );

    // PCH snapshot round-trip.
    run(&["-x", "c++-header", "prod.h", "-o", "prod.pch"]);
    let restored = run(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "prod.pch",
        "direct.cpp",
    ]);
    assert!(
        restored.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        restored.stderr
    );
    assert_eq!(place_lines(&restored, "prod.h"), expected, "PCH place= lines mismatch");

    // Native BMI module image round-trip.
    run(&["-fkiln-bmi-image", "--precompile", "-x", "c++-module", "prod.cppm", "-o", "prod.pcm"]);
    let imported = run(&[
        "-fsyntax-only",
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-dump-written-refs",
        "-fmodule-file=prod=prod.pcm",
        "import.cpp",
    ]);
    assert!(
        imported.stderr.contains("imported 'prod' from its declaration image"),
        "{}",
        imported.stderr
    );
    assert_eq!(place_lines(&imported, "prod.cppm"), expected, "BMI place= lines mismatch");
}

const WP4789_SHARED: &str = "\
struct Empty {};
struct Base {
  int f(char) { return 1; }
  int f(short) { return 2; }
  int g(int) { return 3; }
};
template<class T> struct MT {
  int f(char) { return 1; }
  int f(short) { return 2; }
  void t(T*) { (void)f((char)0); (void)f((short)0); }
  template<class U> int req_ok(U x) requires requires { f(x); } { return 1; }
  void use() { (void)req_ok((char)0); }
};
template<class T> struct DOvl : Base, T {
  void m() { (void)f((char)0); (void)g(0); }
};
template<class T> struct DUsing : T {
  using T::f;
  void m() { (void)f((char)0); }
};
";

const WP4789_USER: &str = "\
template struct MT<int>;
template struct DOvl<Empty>;
template struct DUsing<Base>;
";

/// WP-4789: successful implicit-`this` member-call route sets (`Complete`
/// `routes=none` for final lookups and `Incomplete` for dependent bases)
/// survive PCH snapshots identically to direct `-include` compilation.
#[test]
fn wp4789_implicit_this_spec_routes_round_trip_through_pch() {
    let dir = scratch("wp4789-pch");
    std::fs::write(dir.join("h.h"), WP4789_SHARED).unwrap();
    std::fs::write(dir.join("main.cpp"), WP4789_USER).unwrap();
    let pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-x",
            "c++-header",
            "-emit-pch",
            "-fkiln-written-ref-keys",
            "h.h",
            "-o",
            "h.pch",
        ],
    );
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let via_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "main.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    let direct = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "main.cpp",
        ],
    );
    assert_eq!(direct.code, 0, "{}", direct.stderr);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH snapshot vs direct parity");
    for needle in [
        "spec=MT<int>::t@h.h:10:8 routes=none",
        "key=sat:MT<int>::req_ok@h.h:11:25<char> routes=none",
        "spec=DOvl<Empty>::m@h.h:15:8 routes=incomplete",
        "spec=DUsing<Base>::m@h.h:19:8 routes=incomplete",
    ] {
        assert!(via_pch.stdout.contains(needle), "PCH missing {needle:?} in:\n{}", via_pch.stdout);
    }
}

/// WP-4789: successful implicit-`this` member-call route sets (`Complete`
/// `routes=none` for final lookups and `Incomplete` for dependent bases)
/// survive BMI declaration-image import identically to source replay.
#[test]
fn wp4789_implicit_this_spec_routes_round_trip_through_bmi() {
    let dir = scratch("wp4789-bmi");
    let mod_src = format!("export module wp4789_m;\nexport {{\n{WP4789_SHARED}}}\n");
    std::fs::write(dir.join("wp4789_m.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("main.cpp"), format!("import wp4789_m;\n{WP4789_USER}")).unwrap();
    let built = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "wp4789_m.cppm",
            "-o",
            "wp4789_m.pcm",
        ],
    );
    assert_eq!(built.code, 0, "{}", built.stderr);
    let via_img = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4789_m=wp4789_m.pcm",
            "main.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp4789_m' from its declaration image"),
        "{}",
        via_img.stderr
    );
    let via_replay = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fno-kiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4789_m=wp4789_m.pcm",
            "main.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay parity");
    for needle in [
        "spec=MT<int>::t@wp4789_m.cppm:12:8 routes=none",
        "key=sat:MT<int>::req_ok@wp4789_m.cppm:13:25<char> routes=none",
        "spec=DOvl<Empty>::m@wp4789_m.cppm:17:8 routes=incomplete",
        "spec=DUsing<Base>::m@wp4789_m.cppm:21:8 routes=incomplete",
    ] {
        assert!(via_img.stdout.contains(needle), "BMI missing {needle:?} in:\n{}", via_img.stdout);
    }
}

const WP4669_ZIP_BODY: &str = "\
template<class... Xs> struct Tuple {};
template<class T> T& value();
template<class... T> struct Types {
  using type = Tuple<decltype(*value<T>())...>;
};
template<class Derived, class Tup, class... T>
struct Base {
  Base(int) {}
};
template<class... T>
struct Zip : Base<Zip<T...>, typename Types<T...>::type, T...> {
  using Base<Zip, typename Types<T...>::type, T...>::Base;
};
";

#[test]
fn wp4669_inheriting_ctor_using_base_carries_through_pch() {
    let dir = scratch("wp4669-zip-pch");
    let hdr = dir.join("zip.h");
    let pch = dir.join("zip.pch");
    let tu = dir.join("tu.cpp");
    std::fs::write(&hdr, format!("#pragma once\n{WP4669_ZIP_BODY}")).unwrap();
    std::fs::write(&tu, "Zip<int*, int*> z(1);\n").unwrap();

    for keys in [false, true] {
        let mut build_args = vec!["-std=c++20", "-fkiln-written-refs"];
        if keys {
            build_args.push("-fkiln-written-ref-keys");
        }
        build_args.extend(["-x", "c++-header", hdr.to_str().unwrap(), "-o", pch.to_str().unwrap()]);
        let build = kiln(&dir, &build_args);
        assert_eq!(build.code, 0, "pch build (keys={keys}):\n{}", build.stderr);

        let mut direct_args = vec!["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs"];
        let mut snap_args = vec!["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs"];
        if keys {
            direct_args.push("-fkiln-written-ref-keys");
            snap_args.push("-fkiln-written-ref-keys");
        }
        direct_args.extend(["-include", hdr.to_str().unwrap(), tu.to_str().unwrap()]);
        snap_args.extend(["-include-pch", pch.to_str().unwrap(), tu.to_str().unwrap()]);

        let direct = Command::new(kilnpp())
            .args(&direct_args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            direct.status.success(),
            "direct (keys={keys}):\n{}",
            String::from_utf8_lossy(&direct.stderr)
        );
        let snap = Command::new(kilnpp())
            .args(&snap_args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            snap.status.success(),
            "pch snap (keys={keys}):\n{}",
            String::from_utf8_lossy(&snap.stderr)
        );
        let direct_out = String::from_utf8_lossy(&direct.stdout);
        let snap_out = String::from_utf8_lossy(&snap.stdout);
        assert!(!direct_out.contains("spec-miss"), "direct spec-miss:\n{direct_out}");
        assert!(!snap_out.contains("spec-miss"), "pch spec-miss:\n{snap_out}");
        assert_eq!(direct_out, snap_out, "PCH dump mismatch (keys={keys})");
        for needle in [
            "zip.h:12:52-12:56  type  'type' -> Types<int *, int *>::type@",
            "zip.h:13:41-13:45  type  'type' -> Types<int *, int *>::type@",
            "zip.h:13:54-13:58  using-decl  'Base' -> Base<Zip<int *, int *>, Tuple<int &, int &>, int *, int *>::Base@",
        ] {
            assert!(
                snap_out
                    .lines()
                    .any(|l| l.starts_with(needle) && l.contains("spec=Zip<int *, int *>")),
                "missing `{needle}` through PCH (keys={keys}):\n{snap_out}"
            );
        }
    }
}

#[test]
fn wp4669_inheriting_ctor_using_base_carries_through_bmi() {
    let dir = scratch("wp4669-zip-bmi");
    let module = "wp4669_zip";
    std::fs::write(
        dir.join("wp4669_zip.cppm"),
        format!("export module {module};\nexport {{\n{WP4669_ZIP_BODY}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("imp.cpp"), format!("import {module};\nZip<int*, int*> z(1);\n"))
        .unwrap();
    let built = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "wp4669_zip.cppm",
            "-o",
            "wp4669_zip.pcm",
        ],
    );
    assert_eq!(built.code, 0, "bmi build:\n{}", built.stderr);

    for keys in [false, true] {
        let mut imp_args = vec![
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4669_zip=wp4669_zip.pcm",
        ];
        if keys {
            imp_args.push("-fkiln-written-ref-keys");
        }
        imp_args.push("imp.cpp");
        let via_bmi = Command::new(kilnpp())
            .args(&imp_args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            via_bmi.status.success(),
            "bmi import (keys={keys}):\n{}",
            String::from_utf8_lossy(&via_bmi.stderr)
        );
        let bmi_out = String::from_utf8_lossy(&via_bmi.stdout);
        assert!(!bmi_out.contains("spec-miss"), "bmi spec-miss (keys={keys}):\n{bmi_out}");
        for needle in [
            "wp4669_zip.cppm:13:52-13:56  type  'type' -> Types<int *, int *>::type@",
            "wp4669_zip.cppm:14:41-14:45  type  'type' -> Types<int *, int *>::type@",
            "wp4669_zip.cppm:14:54-14:58  using-decl  'Base' -> Base<Zip<int *, int *>, Tuple<int &, int &>, int *, int *>::Base@",
        ] {
            assert!(
                bmi_out
                    .lines()
                    .any(|l| l.starts_with(needle) && l.contains("spec=Zip<int *, int *>")),
                "missing `{needle}` through BMI (keys={keys}):\n{bmi_out}"
            );
        }
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "covers both PCH 275 and BMI 182 round-trips")]
fn wp4786_dependent_range_for_and_divergences_round_trip_through_pch_and_bmi() {
    const HDR_BODY: &str = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  void operator++(It &a) { ++a.n; }
  int operator*(It) { return 3; }
}
namespace op_ns {
  bool operator!=(it_ns::It a, it_ns::It b) { return a.n != b.n; }
}
namespace def_ns {
  using namespace op_ns;
  template <class C> int sum_uninst(const C &c) {
    int s = 0;
    for (auto x : c) s += x;
    return s;
  }
  template <class Outer> auto make_lam(Outer) {
    return [](const auto &c) {
      int s = 0;
      for (auto x : c) s += x;
      return s;
    };
  }
  inline int eager() { return sum_uninst(it_ns::R{}); }
}
";
    const CONSUMER_BODY: &str = r"
int use_it() {
  it_ns::R r{};
  int arr[2] = {1, 2};
  auto lam = def_ns::make_lam(0);
  return def_ns::sum_uninst(r) + def_ns::sum_uninst(arr) + lam(r);
}
";

    // 1. PCH round-trip (FORMAT_VERSION 275).
    {
        let dir = scratch("wp4786-pch");
        std::fs::write(dir.join("h.h"), format!("#pragma once\n{HDR_BODY}")).unwrap();
        std::fs::write(dir.join("u.cpp"), format!("#include \"h.h\"\n{CONSUMER_BODY}")).unwrap();
        let pch = kiln(
            &dir,
            &["-std=c++20", "-x", "c++-header", "-fkiln-written-refs", "h.h", "-o", "h.h.pch"],
        );
        assert_eq!(pch.code, 0, "pch build:\n{}", pch.stderr);
        let via_pch = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-include-pch",
                "h.h.pch",
                "-fkiln-dump-written-refs",
                "u.cpp",
            ],
        );
        assert_eq!(via_pch.code, 0, "pch use:\n{}", via_pch.stderr);
        let direct =
            kiln(&dir, &["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs", "u.cpp"]);
        assert_eq!(direct.code, 0, "direct:\n{}", direct.stderr);
        assert_eq!(via_pch.stdout, direct.stdout, "PCH dump must match direct parse");
        assert!(
            !via_pch.stdout.contains("routes=incomplete"),
            "PCH incomplete:\n{}",
            via_pch.stdout
        );
        assert!(
            via_pch.stdout.contains("range-ne -> op_ns::operator!=")
                && via_pch.stdout.contains("udir=op_ns@")
                && via_pch.stdout.contains("range-for-definition-lookup -> op_ns::operator!="),
            "PCH missing expected rows/divergence:\n{}",
            via_pch.stdout
        );
    }

    // 2. BMI round-trip (IMAGE_VERSION 182).
    {
        let dir = scratch("wp4786-bmi");
        std::fs::write(
            dir.join("wp4786_mod.cppm"),
            format!("export module wp4786_mod;\nexport {{\n{HDR_BODY}}}\n"),
        )
        .unwrap();
        std::fs::write(dir.join("imp.cpp"), format!("import wp4786_mod;\n{CONSUMER_BODY}"))
            .unwrap();
        let built = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-bmi-image",
                "--precompile",
                "-fkiln-written-refs",
                "-x",
                "c++-module",
                "wp4786_mod.cppm",
                "-o",
                "wp4786_mod.pcm",
            ],
        );
        assert_eq!(built.code, 0, "bmi build:\n{}", built.stderr);
        let via_bmi = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-bmi-image",
                "-fkiln-dump-written-refs",
                "-fmodule-file=wp4786_mod=wp4786_mod.pcm",
                "imp.cpp",
            ],
        );
        assert_eq!(via_bmi.code, 0, "bmi import:\n{}", via_bmi.stderr);
        assert!(
            !via_bmi.stdout.contains("routes=incomplete"),
            "BMI incomplete:\n{}",
            via_bmi.stdout
        );
        assert!(
            via_bmi.stdout.contains("range-ne -> (dependent)")
                && via_bmi.stdout.contains("range-ne -> op_ns::operator!=")
                && via_bmi.stdout.contains("udir=op_ns@")
                && via_bmi.stdout.contains("spec=def_ns::sum_uninst<int[2]>")
                && via_bmi.stdout.contains("range-for-definition-lookup -> op_ns::operator!="),
            "BMI missing expected rows/divergence:\n{}",
            via_bmi.stdout
        );
    }
}

/// WP-4787 (`spec/ast.md` §18.14.11): end-to-end compiled C++ inputs drive
/// every per-template census grouping line (`census-spec-miss` with real
/// `SpecMissFrame` classes alongside `census-spec-miss-frame`, `census-leaf`,
/// and `census-diverged`) to non-zero values via real sema hooks.
#[test]
fn wp4787_census_template_groupings() {
    let dir = scratch("wp4787-census-groupings");
    let groupings_src = "\
namespace ns { struct Tag {}; }
template <class T>
auto probe(T t) -> decltype(first_fn(t), second_fn(t), 0) { return 1; }
int probe(...) { return 0; }
int ra = probe(ns::Tag{});
namespace ns { int first_fn(Tag); }
int rb = probe(ns::Tag{});

template <class T> struct Outer {
  template <class U> struct Inner {
    Inner(U, typename T::X = {});
  };
};
struct S { struct X { int m; }; };
Outer<S>::Inner x(1);

template <class...> using void_t = void;
template <class T, class D = void_t<decltype([] { return requires(typename T::X p) { p.m; }; }())>>
struct LeafR { using d = D; typename T::X other; };
LeafR<S> lr;
";
    std::fs::write(dir.join("groupings.cpp"), groupings_src).unwrap();
    let g = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-ref-census",
            "groupings.cpp",
        ],
    );
    assert_eq!(g.code, 0, "groupings.cpp:\n{}", g.stderr);
    for needle in [
        "census-spec-misses 3\n",
        "census-spec-miss-frame instantiation 1\n",
        "census-spec-miss-frame keyless-frame 1\n",
        "census-spec-miss-frame committed-repeat 1\n",
        "census-spec-miss count=1 frame=keyless-frame template=Outer::Inner\n",
        "census-spec-miss count=1 frame=committed-repeat template=probe\n",
        "census-spec-miss count=1 frame=instantiation template=LeafR\n",
        "census-leaf kind=deduce unaccounted=1 no_account=0 template=probe\n",
        "census-leaf kind=default unaccounted=1 no_account=0 template=LeafR\n",
        "census-diverged kind=deduce count=1 template=probe\n",
    ] {
        assert!(g.stdout.contains(needle), "missing `{needle}`:\n{}", g.stdout);
    }
}

/// WP-4787 / WP-4666 (`spec/ast.md` §18.14.11): end-to-end compiled C++ inputs
/// drive all four report-only WP-4666 census counters (`withheld-run`,
/// `inert-key-commits`, `dependent-no-account-commits`, `failed-run-no-remark`)
/// to non-zero values via real sema hooks.
#[test]
fn wp4787_wp4666_report_only_counters() {
    let dir = scratch("wp4787-wp4666-counters");

    // 1. `withheld-run` (dependent alias with no qualifying bound row) and
    //    `failed-run-no-remark` (SFINAE alias that records a `SpecRef` twin
    //    before creating a closure that makes `stable == false` and failing).
    let failed_src = "\
template <class A, class B, class C> struct Triple {};
struct S { using Good = int; };
template <class T> using Bad = Triple<typename T::Good, decltype([]{}), typename T::Missing>;
template <class T> auto f(T) -> Bad<T> { return {}; }
int f(...) { return 0; }
int r = f(S{});
";
    std::fs::write(dir.join("failed_no_remark.cpp"), failed_src).unwrap();
    let f = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-ref-census",
            "failed_no_remark.cpp",
        ],
    );
    assert_eq!(f.code, 0, "failed_no_remark.cpp:\n{}", f.stderr);
    assert!(f.stdout.contains("census-withheld-run 1\n"), "{}", f.stdout);
    assert!(f.stdout.contains("census-failed-run-no-remark 1\n"), "{}", f.stdout);

    // 2. `inert-key-commits` and `dependent-no-account-commits`: a template
    //    compiled into a PCH with keys off (no recorded `subst_region`) whose
    //    dependent-arg `NttpType` substitution commits with `SUBST_NO_ACCOUNT`
    //    and no qualifying rows when consumed with keys on.
    std::fs::write(dir.join("h.h"), "template <class T, T V = 0> struct PchNttp {};\n").unwrap();
    std::fs::write(
        dir.join("use_pch.cpp"),
        "template <class T> struct UsePch { PchNttp<T> n; };\n",
    )
    .unwrap();
    let built = kiln(
        &dir,
        &[
            "-std=c++20",
            "-x",
            "c++-header",
            "-emit-pch",
            "-fkiln-written-refs",
            "h.h",
            "-o",
            "h.pch",
        ],
    );
    assert_eq!(built.code, 0, "pch build:\n{}", built.stderr);
    let u = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-ref-census",
            "-include-pch",
            "h.pch",
            "use_pch.cpp",
        ],
    );
    assert_eq!(u.code, 0, "use_pch.cpp:\n{}", u.stderr);
    assert!(
        u.stdout
            .contains("census-leaf kind=nttp-type unaccounted=0 no_account=1 template=PchNttp\n"),
        "{}",
        u.stdout
    );
    assert!(u.stdout.contains("census-inert-key-commits 1\n"), "{}", u.stdout);
    assert!(u.stdout.contains("census-dependent-no-account-commits 1\n"), "{}", u.stdout);
}

/// WP-4787 / WP-4666 (`spec/ast.md` §18.14.11): a non-SFINAE hard error inside
/// an alias template after recording a `SpecRef` twin closes the key scope via
/// `CloseKind::Aborted` (`finish_recorded_key(..., ok=false)`), exercising the
/// second `note_subst_failed_run_no_remark` site.
#[test]
fn wp4787_aborted_alias_counts_failed_run_no_remark() {
    let dir = scratch("wp4787-aborted-alias-no-remark");
    let src = "\
template <class A, class B> struct Pair {};
struct S { using Good = int; };
template <class T> using Bad = Pair<typename T::Good, typename T::Missing>;
Bad<S> x;
";
    std::fs::write(dir.join("aborted.cpp"), src).unwrap();
    let out = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-ref-census",
            "aborted.cpp",
        ],
    );
    assert_ne!(out.code, 0, "expected hard error on missing member:\n{}", out.stderr);
    assert!(
        out.stdout.contains("census-failed-run-no-remark 1\n"),
        "aborted alias with twin must count failed-run-no-remark:\n{}",
        out.stdout
    );
}

/// WP-4825 (`spec/ast.md` §18.9.4, §18.14): `using typename T::In;` + `In::k`
/// and `In::template Rebind<U>::m` reached through member-template defaults
/// round-trip with exact parity (zero `spec-miss`, `unaccounted=0`, and
/// `UsingShadow` member routes) through both PCH snapshots and native BMI
/// declaration images.
#[test]
#[allow(clippy::too_many_lines, reason = "PCH snapshot and BMI image parity test")]
fn wp4825_unresolved_using_typename_qualifier_round_trips_pch_and_bmi() {
    let shared = "\
struct Base {
  struct In {
    static constexpr int k = 7;
    template <class X> struct Rebind { static constexpr int m = 9; };
  };
};
template <class T>
struct Box : T {
  using typename T::In;
  template <class U, int N = sizeof(U) + In::k>
  struct MemDep { static constexpr int v = N; };
  template <class U, int N = In::template Rebind<U>::m>
  struct MemRebind { static constexpr int v = N; };
};
";
    let pch_header = format!("{shared}inline Box<Base> inst_in_pch;\n");
    let consumer = "\
int a = Box<Base>::MemDep<char>::v;
int b = Box<Base>::MemRebind<char>::v;
";

    // 1. PCH snapshot parity (including pre-instantiated Box<Base> in PCH).
    let pch_dir = scratch("wp4825-pch");
    std::fs::write(pch_dir.join("h.h"), &pch_header).unwrap();
    std::fs::write(pch_dir.join("main.cpp"), consumer).unwrap();
    let made = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "-fkiln-written-ref-keys",
            "h.h",
            "-o",
            "h.pch",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_pch = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-pch-snapshot=load",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-written-ref-census",
            "-include-pch",
            "h.pch",
            "main.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    assert!(via_pch.stderr.contains("snapshot matches; restoring it"), "{}", via_pch.stderr);
    let via_direct = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-written-ref-census",
            "-include",
            "h.h",
            "main.cpp",
        ],
    );
    assert_eq!(via_direct.code, 0, "{}", via_direct.stderr);
    assert_eq!(via_pch.stdout, via_direct.stdout, "PCH snapshot vs direct parity");
    assert!(!via_pch.stdout.contains("spec-miss  "), "{}", via_pch.stdout);
    assert!(via_pch.stdout.contains("census-spec-misses 0\n"), "{}", via_pch.stdout);
    assert!(via_pch.stdout.contains("routes=member(Box<Base>@"), "{}", via_pch.stdout);
    assert!(via_pch.stdout.contains("unaccounted=0"), "{}", via_pch.stdout);
    assert!(!via_pch.stdout.contains("unaccounted-misses"), "{}", via_pch.stdout);

    // 2. Native BMI declaration image carry (type-form `typename In::type`
    // in member `DefaultArg` and `Alias` templates exported via declaration image).
    let bmi_shared = "\
struct Base {
  struct In {
    using type = int;
  };
};
template <class, int> struct P {};
template <class T>
struct Box : T {
  using typename T::In;
  template <class U, class V = P<typename In::type, (int)sizeof(U)>>
  struct MemType {};
  template <class U>
  using AliasType = P<typename In::type, (int)sizeof(U)>;
};
";
    let bmi_consumer = "\
Box<Base>::MemType<char> d;
Box<Base>::AliasType<char> e;
";
    let bmi_dir = scratch("wp4825-bmi");
    std::fs::write(
        bmi_dir.join("wp4825_m.cppm"),
        format!("export module wp4825_m;\nexport {{\n{bmi_shared}}}\n"),
    )
    .unwrap();
    std::fs::write(bmi_dir.join("main_mod.cpp"), format!("import wp4825_m;\n{bmi_consumer}"))
        .unwrap();
    let made = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "wp4825_m.cppm",
            "-o",
            "wp4825_m.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_img = kiln(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-written-ref-census",
            "-fmodule-file=wp4825_m=wp4825_m.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp4825_m' from its declaration image"),
        "{}",
        via_img.stderr
    );
    assert!(!via_img.stdout.contains("spec-miss  "), "{}", via_img.stdout);
    assert!(via_img.stdout.contains("census-spec-misses 0\n"), "{}", via_img.stdout);
    assert!(via_img.stdout.contains("routes=member(Box<Base>@"), "{}", via_img.stdout);
    assert!(!via_img.stdout.contains("unaccounted-misses"), "{}", via_img.stdout);
    assert!(via_img.stdout.contains("unaccounted=0"), "{}", via_img.stdout);
}

/// WP-4815 / WP-4829 (`[temp.alias]`, `[temp.param]`, `spec/ast.md` §18.14.11):
/// verifier-only shadow re-substitutions of cached dependent alias expansions
/// (`KILN_VERIFY_WRITTEN_REFS=1`) must not bump `withheld-run`, any other census
/// counter, or any `-fkiln-memory-report` `written_refs.subst.*` row (including
/// `written_refs.subst.withheld_defaults`) relative to plain mode
/// (`KILN_VERIFY_WRITTEN_REFS=0`).
#[test]
fn wp4815_verify_shadow_alias_replay_matches_plain_census() {
    let dir = scratch("wp4815-verify-shadow-census");
    let src = "\
struct S { using Elem = int; };
template <class U, class D = typename U::type> struct WithDef {};
template <class A, class B> struct Pair {};
template <class T, class U> using Outer = Pair<typename T::Elem, WithDef<U>>;
template <class V> struct Use {
  Outer<S, V> a;
  Outer<S, V> b;
};
";
    std::fs::write(dir.join("shadow.cpp"), src).unwrap();

    let parse_subst_mem_counts = |stderr: &str| -> Vec<(String, u64)> {
        stderr
            .lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                if parts.next()? != "memory:" {
                    return None;
                }
                let name = parts.next()?;
                if !name.starts_with("written_refs.subst") {
                    return None;
                }
                let count = parts.next()?.strip_prefix("count=")?.parse::<u64>().ok()?;
                Some((name.to_owned(), count))
            })
            .collect()
    };

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let run = |verify: &str| {
            let o = Command::new(kilnpp())
                .args([
                    "-std=c++20",
                    compat,
                    "-fsyntax-only",
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-written-ref-census",
                    "-fkiln-memory-report",
                    "shadow.cpp",
                ])
                .current_dir(&dir)
                .env("KILN_VERIFY_WRITTEN_REFS", verify)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
            assert_eq!(o.status.code(), Some(0), "{compat} verify={verify}:\n{stderr}");
            let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
            (stdout, stderr)
        };
        let (plain, plain_err) = run("0");
        let (verify, verify_err) = run("1");
        assert!(plain.contains("census kind=alias rows=1 complete=1"), "{compat} plain:\n{plain}");
        assert!(plain.contains("census-withheld-run 2\n"), "{compat} plain:\n{plain}");
        assert_eq!(
            plain, verify,
            "{compat}: census output must be byte-for-byte identical with KILN_VERIFY_WRITTEN_REFS=0 vs 1"
        );
        let plain_mem = parse_subst_mem_counts(&plain_err);
        let verify_mem = parse_subst_mem_counts(&verify_err);
        assert!(
            plain_mem.contains(&("written_refs.subst.withheld_defaults".to_owned(), 2)),
            "{compat}: expected written_refs.subst.withheld_defaults=2, got {plain_mem:?}\n{plain_err}"
        );
        assert!(
            plain_mem.iter().any(|(n, _)| n == "written_refs.subst.not_completed")
                && plain_mem.iter().any(|(n, _)| n == "written_refs.subst.attempt_limit"),
            "{compat}: expected written_refs.subst.* counter rows in memory report, got {plain_mem:?}"
        );
        assert_eq!(
            plain_mem, verify_mem,
            "{compat}: written_refs.subst.* memory-report rows must match with KILN_VERIFY_WRITTEN_REFS=0 vs 1"
        );
    }
}

fn kiln_verified(dir: &Path, args: &[&str]) -> Out {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
        stderr,
    }
}

const WP4857_PCH_HEADER: &str = "\
using size_t = decltype(sizeof(0));
template <class T> struct A {
    template <class U> int f(U) { return 1; }
    template <class U> static int v;
    template <class U> int operator()(U) { return 1; }
    template <class U> int operator+(U) { return 1; }
    template <class U> static void* operator new(size_t, U) noexcept { return nullptr; }
};
namespace N {
    template <char... Cs> int operator\"\"_x() { return static_cast<int>(sizeof...(Cs)); }
}
template <class T> template <class U> int A<T>::v = 1;
template int A<long>::template f<long>(long);
template int A<long>::template v<int>;
template int A<long>::template operator()<long>(long);
template int A<long>::template operator+<int>(int);
template void* A<long>::template operator new<int>(size_t, int) noexcept;
template int N::template operator\"\"_x<'a'>();
template<> template<> int A<short>::template f<short>(short) { return 2; }
template<> template<> int A<short>::template operator()<short>(short) { return 2; }
template<> int N::template operator\"\"_x<'b'>() { return 2; }
";

const WP4857_PCH_CONSUMER: &str = "\
template int A<char>::template f<char>(char);
template int A<char>::template operator()<char>(char);
template int N::template operator\"\"_x<'c'>();
template<> template<> int A<int>::template f<int>(int) { return 3; }
template<> template<> int A<int>::template operator()<int>(int) { return 3; }
";

/// WP-4857 ([temp.names]/5, [temp.explicit], [temp.expl.spec], [over.oper],
/// [over.literal]): explicit instantiations and explicit specializations with
/// `Q::template` declarator-ids carry their declarative written-reference rows
/// and declaration-extent name spans cleanly across PCH snapshots with
/// `KILN_VERIFY_WRITTEN_REFS=1`.
#[test]
fn wp4857_template_kw_declarator_pch_round_trip() {
    let pch_dir = scratch("wp4857-pch");
    std::fs::write(pch_dir.join("h.h"), WP4857_PCH_HEADER).unwrap();
    std::fs::write(pch_dir.join("main.cpp"), WP4857_PCH_CONSUMER).unwrap();
    let made = kiln_verified(
        &pch_dir,
        &[
            "-std=c++20",
            "-fkiln-pch-snapshot=write",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-decl-extents",
            "-x",
            "c++-header",
            "h.h",
            "-o",
            "h.pch",
        ],
    );
    assert_eq!(made.code, 0, "PCH build failed:\n{}", made.stderr);
    let via_pch = kiln_verified(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-pch-snapshot=load",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-decl-extents",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-decl-extents",
            "-include-pch",
            "h.pch",
            "main.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "PCH load failed:\n{}", via_pch.stderr);
    assert!(via_pch.stderr.contains("snapshot matches; restoring it"), "{}", via_pch.stderr);
    let via_direct = kiln_verified(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-decl-extents",
            "-fkiln-dump-written-refs",
            "-fkiln-dump-decl-extents",
            "-include",
            "h.h",
            "main.cpp",
        ],
    );
    assert_eq!(via_direct.code, 0, "direct include failed:\n{}", via_direct.stderr);
    assert_eq!(via_pch.stdout, via_direct.stdout, "PCH snapshot vs direct parity");
    for needle in [
        "spec-target  'f' -> A<long>::f@",
        "spec-target  'operator()' -> A<long>::operator()@",
        "spec-target  'operator\"\"_x' -> N::operator\"\"_x@",
        "spec-target  'f' -> A<char>::f@",
        "spec-target  'operator()' -> A<char>::operator()@",
    ] {
        assert!(
            via_pch.stdout.contains(needle),
            "PCH dump missing `{needle}`:\n{}",
            via_pch.stdout
        );
    }
    assert!(
        !via_pch.stdout.contains("'template "),
        "PCH extent dump included `template` keyword in name:\n{}",
        via_pch.stdout
    );
}

/// WP-4857 ([temp.names]/5, [temp.explicit], [temp.expl.spec], [over.oper],
/// [over.literal]): `Q::template` explicit instantiations and explicit
/// specializations of templates imported from a C++20 module BMI declaration
/// image verify cleanly with `KILN_VERIFY_WRITTEN_REFS=1` and match source
/// replay.
#[test]
fn wp4857_template_kw_declarator_bmi_round_trip() {
    let bmi_exported = "\
template <class T> struct A {
    template <class U> int f(U) { return 1; }
    template <class U> int operator()(U) { return 1; }
    template <class U> int operator+(U) { return 1; }
};
namespace N {
    template <char... Cs> int operator\"\"_x() { return static_cast<int>(sizeof...(Cs)); }
}
";
    let bmi_consumer = "\
import wp4857_m;
template int A<long>::template f<long>(long);
template int A<long>::template operator()<long>(long);
template int A<long>::template operator+<int>(int);
template int N::template operator\"\"_x<'a'>();
template<> template<> int A<short>::template f<short>(short) { return 2; }
template<> template<> int A<short>::template operator()<short>(short) { return 2; }
template<> int N::template operator\"\"_x<'b'>() { return 2; }
";
    let bmi_dir = scratch("wp4857-bmi");
    std::fs::write(
        bmi_dir.join("wp4857_m.cppm"),
        format!("export module wp4857_m;\nexport {{\n{bmi_exported}}}\n"),
    )
    .unwrap();
    std::fs::write(bmi_dir.join("main_mod.cpp"), bmi_consumer).unwrap();
    let made = kiln_verified(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-decl-extents",
            "-x",
            "c++-module",
            "wp4857_m.cppm",
            "-o",
            "wp4857_m.pcm",
        ],
    );
    assert_eq!(made.code, 0, "BMI precompile failed:\n{}", made.stderr);
    let via_img = kiln_verified(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-decl-extents",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4857_m=wp4857_m.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_img.code, 0, "BMI image import failed:\n{}", via_img.stderr);
    assert!(
        via_img.stderr.contains("imported 'wp4857_m' from its declaration image"),
        "{}",
        via_img.stderr
    );
    let via_replay = kiln_verified(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fno-kiln-bmi-image",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-decl-extents",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4857_m=wp4857_m.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_replay.code, 0, "BMI replay import failed:\n{}", via_replay.stderr);
    assert_eq!(via_img.stdout, via_replay.stdout, "BMI image vs replay parity");
    for needle in [
        "spec-target  'f' -> A<long>::f@",
        "spec-target  'operator()' -> A<long>::operator()@",
        "spec-target  'operator+' -> A<long>::operator+@",
        "spec-target  'operator\"\"_x' -> N::operator\"\"_x@",
        "spec-target  'f' -> A<short>::f@",
        "spec-target  'operator()' -> A<short>::operator()@",
    ] {
        assert!(
            via_img.stdout.contains(needle),
            "BMI dump missing `{needle}`:\n{}",
            via_img.stdout
        );
    }
}

/// WP-4795 (`[basic.lookup.unqual]`, `[class.member.lookup]`; spec/ast.md
/// §18.16.1): invariant P checks restored unqualified static-member call rows
/// (and rows in error TUs) after PCH snapshot restore and BMI declaration-image
/// import without relying on an uncarried side table — passing with live routes
/// and mechanically faulting if the restored `s(0)` row's routes are stripped.
#[allow(
    clippy::too_many_lines,
    reason = "tests PCH + BMI + error-TU live and sabotaged invariant P"
)]
#[test]
fn wp4795_invariant_p_checks_static_member_after_pch_and_bmi_restore() {
    use std::sync::Arc;

    use kiln_diag::{DiagEngine, DiagId, DiagOptions, MemorySink};
    use kiln_lex::{Interner, Std};
    use kiln_parse::{ConstexprLimits, ParseOptions};
    use kiln_pp::{PpOptions, Preprocessor};
    use kiln_sema::target::Target;
    use kiln_source::{Loc, SourceManager};

    const STATIC_MEMBER_HDR: &str = "\
struct M {
  static int s(int);
  static int s(char*);
  void t() { s(0); }
};
";

    let host_target =
        Target::from_triple(kiln_driver::toolchain::Target::host().triple).expect("host target");

    let run_kiln_verified = |dir: &Path, args: &[&str]| -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(dir)
            .env("KILN_SNAP_TIMING", "1")
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr,
        }
    };

    // 1. PCH round-trip: clean consumer + error consumer, live vs sabotaged.
    {
        let dir = scratch("wp4795-pch");
        std::fs::write(dir.join("h.h"), STATIC_MEMBER_HDR).unwrap();
        std::fs::write(dir.join("main.cpp"), "void use(M& m) { m.t(); }\n").unwrap();

        let hdr_path = dir.join("h.h");
        let hdr_s = hdr_path.to_string_lossy().into_owned();
        let pre = run_kiln_verified(
            &dir,
            &[
                "-std=c++20",
                "-x",
                "c++-header",
                "-fkiln-written-refs",
                "-fkiln-pch-snapshot",
                &hdr_s,
                "-o",
                "h.pch",
            ],
        );
        assert_eq!(pre.code, 0, "pch build:\n{}", pre.stderr);

        let via_pch = run_kiln_verified(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-include-pch",
                "h.pch",
                "-fkiln-dump-written-refs",
                "main.cpp",
            ],
        );
        assert_eq!(via_pch.code, 0, "pch verify:\n{}", via_pch.stderr);
        assert!(
            via_pch.stdout.contains("expr  's' -> M::s@") && via_pch.stdout.contains("routes=none"),
            "PCH restored `s(0)` must carry routes=none:\n{}",
            via_pch.stdout
        );

        let pch_bytes = std::fs::read(dir.join("h.pch")).unwrap();
        let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
        let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
        let roots_start =
            kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;

        for (label, consumer_src, expect_parse_error) in [
            ("clean-pch", "void use(M& m) { m.t(); }\n", false),
            ("error-pch", "void use(M& m) { m.t(); int bad = undefined_ident; }\n", true),
        ] {
            for sabotage in [false, true] {
                let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
                let sm: SourceManager = reader.get().expect("SourceManager");
                let interner: Arc<Interner> = reader.get().expect("Interner");
                let sink = MemorySink::new();
                let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
                engine.snap_restore(&mut reader).expect("DiagEngine");
                let mut pp = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx20));
                pp.snap_restore(&mut reader).expect("Preprocessor");
                let popts = ParseOptions {
                    std: Std::Cxx20,
                    written_refs: true,
                    verify_written_refs: true,
                    ..ParseOptions::default()
                };
                let mut sema = kiln_parse::new_sema(
                    Arc::clone(&interner),
                    &engine,
                    host_target.clone(),
                    &popts,
                    ConstexprLimits::default(),
                );
                sema.snap_restore(&mut reader).expect("Sema");
                let _ = pp.snap_restore_record(&mut reader).expect("PpRecord");

                let s_id = sema
                    .ast
                    .written_refs
                    .iter()
                    .find(|(_, r)| {
                        r.role == RefRole::Expr
                            && r.entity.is_some_and(|e| {
                                sema.ast
                                    .decls
                                    .get(e)
                                    .name()
                                    .as_ident()
                                    .is_some_and(|sym| sema.ast.symbols().as_str(sym) == "s")
                            })
                    })
                    .map(|(id, _)| id)
                    .expect("restored `s` written ref");
                assert_eq!(sema.ast.written_refs.route_state(s_id), RouteState::Complete);
                if sabotage {
                    sema.ast.written_refs.clear_routes(s_id);
                    assert_eq!(sema.ast.written_refs.route_state(s_id), RouteState::NotInScope);
                }

                let main_id = sm
                    .add_virtual(&dir.join("main.cpp").to_string_lossy(), consumer_src.to_owned())
                    .expect("main file");
                pp.enter_next_main_file(main_id).expect("enter main file");
                let (_tu, _pp) = kiln_parse::continue_preprocessed(sema, pp, &host_target, &popts);
                let faults: Vec<String> = sink
                    .diagnostics()
                    .iter()
                    .filter(|d| d.id == Some(DiagId::drv_verify_written_refs))
                    .map(|d| d.message.clone())
                    .collect();
                if sabotage {
                    assert!(
                        faults.iter().any(|m| m.contains("\"s\"") && m.contains("invariant P")),
                        "{label}: sabotaging restored static-member `s(0)` routes must trigger invariant P, got {faults:?}"
                    );
                } else {
                    if expect_parse_error {
                        assert!(engine.error_count() > 0, "{label}: expected consumer parse error");
                    } else {
                        assert_eq!(engine.error_count(), 0, "{label}: unexpected consumer errors");
                    }
                    assert!(
                        faults.is_empty(),
                        "{label}: unexpected invariant-P faults with live routes: {faults:?}"
                    );
                }
            }
        }
    }

    // 2. BMI declaration-image round-trip: live CLI verify + in-process sabotage.
    {
        let dir = scratch("wp4795-bmi");
        let mod_src = format!("export module wp4795_m;\nexport {{\n{STATIC_MEMBER_HDR}}}\n");
        std::fs::write(dir.join("wp4795_m.cppm"), &mod_src).unwrap();
        std::fs::write(dir.join("main.cpp"), "import wp4795_m;\nvoid use(M& m) { m.t(); }\n")
            .unwrap();

        let built = run_kiln_verified(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-bmi-image",
                "--precompile",
                "-fkiln-written-refs",
                "-x",
                "c++-module",
                "wp4795_m.cppm",
                "-o",
                "wp4795_m.pcm",
            ],
        );
        assert_eq!(built.code, 0, "bmi build:\n{}", built.stderr);

        let via_bmi = run_kiln_verified(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-v",
                "-fkiln-bmi-image",
                "-fkiln-dump-written-refs",
                "-fmodule-file=wp4795_m=wp4795_m.pcm",
                "main.cpp",
            ],
        );
        assert_eq!(via_bmi.code, 0, "bmi verify:\n{}", via_bmi.stderr);
        assert!(
            via_bmi.stderr.contains("imported 'wp4795_m' from its declaration image"),
            "{}",
            via_bmi.stderr
        );
        assert!(
            via_bmi.stdout.contains("expr  's' -> M::s@") && via_bmi.stdout.contains("routes=none"),
            "BMI imported `s(0)` must carry routes=none:\n{}",
            via_bmi.stdout
        );

        // In-process declaration-image load + sabotage check.
        let pcm_path = dir.join("wp4795_m.pcm");
        let capsule = kiln_pp::bmi::read_file(&pcm_path).expect("read bmi capsule");
        let img_sec = capsule
            .sections
            .iter()
            .find(|s| s.tag == kiln_pp::bmi::SECTION_IMAGE)
            .expect("declaration image section");
        let sm = SourceManager::new();
        let mod_file = sm
            .add_virtual(&dir.join("wp4795_m.cppm").to_string_lossy(), mod_src)
            .expect("mod file");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let popts = ParseOptions {
            std: Std::Cxx20,
            written_refs: true,
            verify_written_refs: false,
            ..ParseOptions::default()
        };
        let mut sema = kiln_parse::new_sema(
            Arc::clone(&interner),
            &engine,
            host_target,
            &popts,
            ConstexprLimits::default(),
        );
        sema.load_module_image(
            &pcm_path.to_string_lossy(),
            &img_sec.bytes,
            &[mod_file],
            Loc::INVALID,
            false,
        );
        assert_eq!(
            engine.error_count(),
            0,
            "unexpected image load errors: {:?}",
            sink.diagnostics()
        );

        let s_id = sema
            .ast
            .written_refs
            .iter()
            .find(|(_, r)| {
                r.role == RefRole::Expr
                    && r.entity.is_some_and(|e| {
                        sema.ast
                            .decls
                            .get(e)
                            .name()
                            .as_ident()
                            .is_some_and(|sym| sema.ast.symbols().as_str(sym) == "s")
                    })
            })
            .map(|(id, _)| id)
            .expect("BMI-imported `s` written ref");
        assert_eq!(sema.ast.written_refs.route_state(s_id), RouteState::Complete);

        sema.report_written_ref_faults();
        assert_eq!(
            sink.diagnostics()
                .iter()
                .filter(|d| d.id == Some(DiagId::drv_verify_written_refs))
                .count(),
            0,
            "BMI: unexpected faults with live routes"
        );

        sema.ast.written_refs.clear_routes(s_id);
        assert_eq!(sema.ast.written_refs.route_state(s_id), RouteState::NotInScope);
        sema.report_written_ref_faults();
        let sabotaged: Vec<String> = sink
            .diagnostics()
            .iter()
            .filter(|d| d.id == Some(DiagId::drv_verify_written_refs))
            .map(|d| d.message.clone())
            .collect();
        assert!(
            sabotaged.iter().any(|m| m.contains("\"s\"") && m.contains("invariant P")),
            "BMI: sabotaging imported static-member `s(0)` routes must trigger invariant P, got {sabotaged:?}"
        );
    }
}

#[test]
fn wp4755_plain_shared_declarators_carry_through_pch() {
    let hdr = "\
struct S1 { struct X {}; struct Y {}; struct Z {}; using Int = int; static constexpr int N = 2; static constexpr int M = 3; };
struct S2 { struct X {}; struct Y {}; struct Z {}; using Int = unsigned; static constexpr int N = 4; static constexpr int M = 5; };
template<class T> struct Pass {
  typename T::X (*g)(typename T::X), (*h)(typename T::X);
  typename T::X a[T::N], b[T::M];
  typename T::X (T::*pm1)(typename T::Y), (T::*pm2)(typename T::Z);
  typename T::Int bf1 : T::N, bf2 : T::M;
  typename T::X f1(typename T::X), f2(typename T::X);
  typedef typename T::X A1, (*A2)(typename T::X), (*A3)(typename T::X);
};
";
    let user = "\
Pass<S1> p1;
Pass<S2> p2;
Pass<S1>::A2 a2 = nullptr;
Pass<S1>::A3 a3 = nullptr;
Pass<S2>::A2 b2 = nullptr;
Pass<S2>::A3 b3 = nullptr;
";
    let dir = scratch("wp4755-plain-pch");
    let hdr_path = dir.join("h.h");
    let pch_path = dir.join("h.pch");
    let tu_path = dir.join("main.cpp");
    std::fs::write(&hdr_path, hdr).unwrap();
    std::fs::write(&tu_path, user).unwrap();

    for keys in [false, true] {
        let mut build_args = vec!["-std=c++20", "-fkiln-written-refs"];
        if keys {
            build_args.push("-fkiln-written-ref-keys");
        }
        build_args.extend([
            "-x",
            "c++-header",
            hdr_path.to_str().unwrap(),
            "-o",
            pch_path.to_str().unwrap(),
        ]);
        let built = kiln(&dir, &build_args);
        assert_eq!(built.code, 0, "pch build (keys={keys}):\n{}", built.stderr);

        let mut direct_args =
            vec!["-std=c++20", "-fsyntax-only", "-fkiln-decl-extents", "-fkiln-dump-written-refs"];
        let mut snap_args =
            vec!["-std=c++20", "-fsyntax-only", "-fkiln-decl-extents", "-fkiln-dump-written-refs"];
        if keys {
            direct_args.push("-fkiln-written-ref-keys");
            snap_args.push("-fkiln-written-ref-keys");
        }
        direct_args.extend(["-include", hdr_path.to_str().unwrap(), tu_path.to_str().unwrap()]);
        snap_args.extend(["-include-pch", pch_path.to_str().unwrap(), tu_path.to_str().unwrap()]);

        let direct = Command::new(kilnpp())
            .args(&direct_args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            direct.status.success(),
            "direct (keys={keys}):\n{}",
            String::from_utf8_lossy(&direct.stderr)
        );
        let snap = Command::new(kilnpp())
            .args(&snap_args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            snap.status.success(),
            "pch (keys={keys}):\n{}",
            String::from_utf8_lossy(&snap.stderr)
        );
        let direct_out = String::from_utf8_lossy(&direct.stdout);
        let snap_out = String::from_utf8_lossy(&snap.stdout);
        assert!(!snap_out.contains("spec-miss"), "pch spec-miss (keys={keys}):\n{snap_out}");
        assert_eq!(direct_out, snap_out, "PCH dump mismatch (keys={keys})");
        for needle in [
            "h.h:4:55-4:56  type  'X' -> S1::X@",
            "h.h:4:55-4:56  type  'X' -> S2::X@",
            "h.h:5:31-5:32  expr  'M' -> S1::M@",
            "h.h:5:31-5:32  expr  'M' -> S2::M@",
        ] {
            assert!(
                snap_out.lines().any(|l| l.starts_with(needle)),
                "missing `{needle}` through PCH (keys={keys}):\n{snap_out}"
            );
        }
    }
}

/// WP-4869 (`[basic.scope.class]/2`, `[class.mem.general]/7`, `[temp.dep.expr]`):
/// `TemplateTables::dependent_member_found` (carried through PCH snapshots at
/// `FORMAT_VERSION` 276 and native module declaration images via
/// `COLD_DEP_MEMBER_FOUND` at `IMAGE_VERSION` 184) preserves both instantiation
/// values (`w == 8` vs `w == 7`, complete-class `in_body() == 8` and `dmi == 8`)
/// and written-ref found-set parity across PCH restore and BMI import.
#[test]
#[allow(clippy::too_many_lines, reason = "end-to-end PCH, BMI, and written-refs round-trip test")]
fn wp4869_dependent_member_def_found_set_pch_and_bmi_round_trip() {
    let shared = "\
struct BaseM { static constexpr int fn(double) { return 7; } };
struct BaseP { static constexpr int fn(int) { return 8; } };

template<class M, class P>
struct TwoUsingsBefore : M, P {
    using M::fn;
    using P::fn;
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    int dmi = fn(0);
};

template<class M, class P>
struct TwoUsingsAfter : M, P {
    using M::fn;
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    int dmi = fn(0);
    using P::fn;
};

template<class M>
struct UsingAndOwnBefore : M {
    using M::fn;
    static constexpr int fn(int) { return 8; }
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    int dmi = fn(0);
};

template<class M>
struct UsingAndOwnAfter : M {
    using M::fn;
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    int dmi = fn(0);
    static constexpr int fn(int) { return 8; }
};
";
    let consumer = "\
static_assert(TwoUsingsBefore<BaseM, BaseP>::w == 8);
static_assert(TwoUsingsBefore<BaseM, BaseP>::in_body() == 8);
static_assert(TwoUsingsBefore<BaseM, BaseP>{}.dmi == 8);

static_assert(TwoUsingsAfter<BaseM, BaseP>::w == 7);
static_assert(TwoUsingsAfter<BaseM, BaseP>::in_body() == 8);
static_assert(TwoUsingsAfter<BaseM, BaseP>{}.dmi == 8);

static_assert(UsingAndOwnBefore<BaseM>::w == 8);
static_assert(UsingAndOwnBefore<BaseM>::in_body() == 8);
static_assert(UsingAndOwnBefore<BaseM>{}.dmi == 8);

static_assert(UsingAndOwnAfter<BaseM>::w == 7);
static_assert(UsingAndOwnAfter<BaseM>::in_body() == 8);
static_assert(UsingAndOwnAfter<BaseM>{}.dmi == 8);
";

    // 1. PCH snapshot round-trip: values + written-ref dump parity against direct -include.
    let pch_dir = scratch("wp4869-pch");
    std::fs::write(pch_dir.join("h.h"), shared).unwrap();
    std::fs::write(pch_dir.join("main.cpp"), consumer).unwrap();
    let made = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "-fkiln-written-ref-keys",
            "h.h",
            "-o",
            "h.pch",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let via_pch = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-pch-snapshot=load",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "main.cpp",
        ],
    );
    assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
    assert!(via_pch.stderr.contains("snapshot matches; restoring it"), "{}", via_pch.stderr);
    let via_direct = kiln(
        &pch_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "main.cpp",
        ],
    );
    assert_eq!(via_direct.code, 0, "{}", via_direct.stderr);
    assert_eq!(via_pch.stdout, via_direct.stdout, "PCH snapshot vs direct written_refs parity");

    // Verify the direct AST's `found_at_definition` counts (which equal the
    // PCH-restored table by the exact dump equality above).
    let pch_args = [
        "-std=c++20",
        "-fsyntax-only",
        "-fkiln-written-ref-keys",
        "-include",
        pch_dir.join("h.h").to_str().unwrap(),
        pch_dir.join("main.cpp").to_str().unwrap(),
    ]
    .map(str::to_owned);
    let pch_res = run_front_end("kiln++", &pch_args, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let mut counts = std::collections::BTreeMap::<String, Vec<usize>>::new();
        for (id, r) in ast.written_refs.iter() {
            if sm.span_text(r.range) != Some("fn") {
                continue;
            }
            let Some(set) = ast.written_refs.found_at_definition(id) else { continue };
            let Some(enclosing) = r.enclosing else { continue };
            let Some(owner) = ast.decls.get(enclosing).ctx().or(Some(enclosing)) else {
                continue;
            };
            let owner_name = ast
                .decls
                .get(owner)
                .name()
                .as_ident()
                .map_or("", |s| ast.symbols().as_str(s))
                .to_owned();
            let member_name = ast
                .decls
                .get(enclosing)
                .name()
                .as_ident()
                .map_or("", |s| ast.symbols().as_str(s))
                .to_owned();
            counts.entry(format!("{owner_name}::{member_name}")).or_default().push(set.decls.len());
        }
        assert_eq!(
            counts.get("TwoUsingsBefore::w").map(Vec::as_slice),
            Some(&[2][..]),
            "{counts:?}"
        );
        assert_eq!(
            counts.get("TwoUsingsAfter::w").map(Vec::as_slice),
            Some(&[1][..]),
            "{counts:?}"
        );
        assert_eq!(
            counts.get("UsingAndOwnBefore::w").map(Vec::as_slice),
            Some(&[2][..]),
            "{counts:?}"
        );
        assert_eq!(
            counts.get("UsingAndOwnAfter::w").map(Vec::as_slice),
            Some(&[1][..]),
            "{counts:?}"
        );
        assert_eq!(
            counts.get("TwoUsingsAfter::in_body").map(Vec::as_slice),
            Some(&[2][..]),
            "{counts:?}"
        );
        assert_eq!(
            counts.get("TwoUsingsAfter::dmi").map(Vec::as_slice),
            Some(&[2][..]),
            "{counts:?}"
        );
    })
    .unwrap();
    assert_eq!((pch_res.errors, pch_res.value), (0, Some(())), "{:?}", pch_res.first_error);

    // 2. Native kind-2 BMI declaration image round-trip: values (`w == 8` vs
    //    `w == 7`, complete-class `in_body() == 8`, `dmi == 8`) AND AST
    //    `dependent_member_found` parity carried via `COLD_DEP_MEMBER_FOUND`.
    let bmi_dir = scratch("wp4869-bmi");
    std::fs::write(
        bmi_dir.join("wp4869_m.cppm"),
        format!("export module wp4869_m;\nexport {{\n{shared}}}\n"),
    )
    .unwrap();
    std::fs::write(bmi_dir.join("main_mod.cpp"), format!("import wp4869_m;\n{consumer}")).unwrap();
    let kiln_plain = |dir: &Path, args: &[&str]| -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(dir)
            .env("KILN_SNAP_TIMING", "1")
            .env_remove("KILN_VERIFY_WRITTEN_REFS")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr,
        }
    };
    let made_bmi = kiln_plain(
        &bmi_dir,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "wp4869_m.cppm",
            "-o",
            "wp4869_m.pcm",
        ],
    );
    assert_eq!(made_bmi.code, 0, "{}", made_bmi.stderr);
    assert!(
        made_bmi.stderr.contains("as kind 2"),
        "expected kind-2 BMI declaration image:\n{}",
        made_bmi.stderr
    );
    let via_bmi = kiln_plain(
        &bmi_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fmodule-file=wp4869_m=wp4869_m.pcm",
            "main_mod.cpp",
        ],
    );
    assert_eq!(via_bmi.code, 0, "{}", via_bmi.stderr);
    assert!(
        via_bmi.stderr.contains("imported 'wp4869_m' from its declaration image"),
        "expected native BMI declaration image load:\n{}",
        via_bmi.stderr
    );

    // Inspect AST after native BMI import to verify `dependent_member_found`
    // survived `COLD_DEP_MEMBER_FOUND` round-trip on the imported pattern AST.
    let bmi_args = [
        "-std=c++20",
        "-fsyntax-only",
        "-fkiln-bmi-image",
        &format!("-fmodule-file=wp4869_m={}", bmi_dir.join("wp4869_m.pcm").display()),
        bmi_dir.join("main_mod.cpp").to_str().unwrap(),
    ]
    .map(str::to_owned);
    let res = run_front_end("kiln++", &bmi_args, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let mut counts = std::collections::BTreeMap::<String, usize>::new();
        for i in 1..=ast.decls.len() {
            let d = kiln_ast::DeclId::new(i as u32);
            let n = ast.decls.get(d);
            if n.kind() != kiln_ast::decl::DeclKind::Var
                || !n.has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
            {
                continue;
            }
            let Some(init) = ast.decls.var(d).and_then(|v| v.init) else { continue };
            let callee = if ast.exprs.get(init).kind() == kiln_ast::expr::ExprKind::CallExpr {
                ast.exprs.callee(init)
            } else {
                continue;
            };
            let Some(owner) = n.ctx() else { continue };
            let owner_name =
                ast.decls.get(owner).name().as_ident().map_or("", |s| ast.symbols().as_str(s));
            let member_name = n.name().as_ident().map_or("", |s| ast.symbols().as_str(s));
            counts.insert(
                format!("{owner_name}::{member_name}"),
                ast.dependent_member_found(callee).len(),
            );
        }
        assert_eq!(counts.get("TwoUsingsBefore::w"), Some(&2), "{counts:?}");
        assert_eq!(counts.get("TwoUsingsAfter::w"), Some(&1), "{counts:?}");
        assert_eq!(counts.get("UsingAndOwnBefore::w"), Some(&2), "{counts:?}");
        assert_eq!(counts.get("UsingAndOwnAfter::w"), Some(&1), "{counts:?}");
    })
    .unwrap();
    assert_eq!((res.errors, res.value), (0, Some(())), "{:?}", res.first_error);

    // 3. Native kind-2 BMI + written-refs round-trip: verify `written_refs`
    //    `found_at_definition` survives kind-2 BMI import with keys enabled.
    let wr_shared = "\
struct BaseM { static constexpr int fn(double) { return 7; } };
struct BaseP { static constexpr int fn(int) { return 8; } };
template<class M, class P>
struct TwoUsingsAfter : M, P {
    using M::fn;
    static constexpr int in_body() { return fn(0); }
    int dmi = fn(0);
    using P::fn;
};
";
    let wr_consumer = "\
import wp4869_wr;
static_assert(TwoUsingsAfter<BaseM, BaseP>::in_body() == 8);
static_assert(TwoUsingsAfter<BaseM, BaseP>{}.dmi == 8);
";
    let bmi_wr_dir = scratch("wp4869-bmi-wr");
    std::fs::write(
        bmi_wr_dir.join("wp4869_wr.cppm"),
        format!("export module wp4869_wr;\nexport {{\n{wr_shared}}}\n"),
    )
    .unwrap();
    std::fs::write(bmi_wr_dir.join("use_wr.cpp"), wr_consumer).unwrap();
    let made_wr = kiln(
        &bmi_wr_dir,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "wp4869_wr.cppm",
            "-o",
            "wp4869_wr.pcm",
        ],
    );
    assert_eq!(made_wr.code, 0, "{}", made_wr.stderr);
    assert!(made_wr.stderr.contains("as kind 2"), "{}", made_wr.stderr);
    let via_wr = kiln(
        &bmi_wr_dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=wp4869_wr=wp4869_wr.pcm",
            "use_wr.cpp",
        ],
    );
    assert_eq!(via_wr.code, 0, "{}", via_wr.stderr);
    assert!(
        via_wr.stderr.contains("imported 'wp4869_wr' from its declaration image"),
        "{}",
        via_wr.stderr
    );
    let wr_args = [
        "-std=c++20",
        "-fsyntax-only",
        "-fkiln-bmi-image",
        "-fkiln-written-ref-keys",
        &format!("-fmodule-file=wp4869_wr={}", bmi_wr_dir.join("wp4869_wr.pcm").display()),
        bmi_wr_dir.join("use_wr.cpp").to_str().unwrap(),
    ]
    .map(str::to_owned);
    let wr_res = run_front_end("kiln++", &wr_args, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let mut counts = std::collections::BTreeMap::<String, Vec<usize>>::new();
        for (id, r) in ast.written_refs.iter() {
            if sm.span_text(r.range) != Some("fn") {
                continue;
            }
            let Some(set) = ast.written_refs.found_at_definition(id) else { continue };
            let Some(enclosing) = r.enclosing else { continue };
            let member_name = ast
                .decls
                .get(enclosing)
                .name()
                .as_ident()
                .map_or("", |s| ast.symbols().as_str(s))
                .to_owned();
            counts.entry(member_name).or_default().push(set.decls.len());
        }
        assert_eq!(counts.get("in_body").map(Vec::as_slice), Some(&[2][..]), "{counts:?}");
        assert_eq!(counts.get("dmi").map(Vec::as_slice), Some(&[2][..]), "{counts:?}");
    })
    .unwrap();
    assert_eq!((wr_res.errors, wr_res.value), (0, Some(())), "{:?}", wr_res.first_error);
}

const WP4843_CARRY_HEADER: &str = "\
struct Base {
  struct In {
    template <class X> struct Rebind { static constexpr int m = 9; };
    using type = int;
  };
  template <class X> struct TT { static constexpr int v = 7; };
};
template <class T> struct Box : T {
  using typename T::In;
  template <class U, int N = In::template Rebind<U>::m>
  struct MemRebind { static constexpr int v = N; };
};
template <class B> struct User {
  template <class U, int N = B::template MemRebind<U>::v>
  struct Y { static constexpr int v = N; };
  template <class U, template <class> class F = B::template TT>
  struct Z { static constexpr int v = F<U>::v; };
  static constexpr int b = Y<char>::v;
  static constexpr int z = Z<char>::v;
};
";

const WP4843_CARRY_MODULE: &str = "\
export module wp4843m;
export struct Base {
  struct In {
    template <class X> struct Rebind { static constexpr int m = 9; };
  };
};
export template <class T> struct Box : T {
  using typename T::In;
  template <class U, int N = In::template Rebind<U>::m>
  struct MemRebind { static constexpr int v = N; };
};
export template <class B> struct User {
  template <class U, int N = B::template MemRebind<U>::v>
  struct Y { static constexpr int v = N; };
  static constexpr int b = Y<char>::v;
};
";

/// WP-4843 (`[temp.param]`, `[temp.res.dep]`, `[temp.names]`, `[module.import]`,
/// `spec/ast.md` §18.10, §18.14.2): pattern-level member template `DefaultArg`
/// keys with still-dependent qualified NNS rows (`SUBST_DEPENDENT`) survive
/// PCH snapshot and C++20 module BMI round-trips with `unaccounted=0` and zero
/// silent entries under `KILN_VERIFY_WRITTEN_REFS=1`.
#[test]
fn wp4843_member_template_default_dependent_nns_pch_and_bmi_round_trip() {
    let dir = scratch("wp4843-dependent-nns-carry");
    std::fs::write(dir.join("hdr.h"), WP4843_CARRY_HEADER).unwrap();
    std::fs::write(dir.join("tu.cpp"), "int r = User<Box<Base>>::b;\n").unwrap();
    std::fs::write(dir.join("wp4843m.cppm"), WP4843_CARRY_MODULE).unwrap();
    std::fs::write(dir.join("use_mod.cpp"), "import wp4843m;\nint r = User<Box<Base>>::b;\n")
        .unwrap();

    let run_verified = |args: &[&str]| -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_SNAP_TIMING", "1")
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr,
        }
    };

    // 1. PCH round-trip matches direct `-include` and has zero silent entries.
    let direct = run_verified(&[
        "-std=c++20",
        "-fsyntax-only",
        "-fkiln-written-ref-keys",
        "-fkiln-dump-written-refs",
        "-fkiln-dump-written-ref-census",
        "-include",
        "hdr.h",
        "tu.cpp",
    ]);
    assert_eq!(direct.code, 0, "direct:\n{}", direct.stderr);
    assert!(
        direct.stdout.contains("nns  'MemRebind' -> (dependent) key=default:User::Y@")
            && direct.stdout.contains("template  'TT' -> (dependent) key=default:User::Z@"),
        "expected dependent NNS and template rows:\n{}",
        direct.stdout
    );
    assert!(!direct.stdout.contains("unaccounted-silent="), "direct:\n{}", direct.stdout);
    assert!(!direct.stdout.contains("silent=nns:"), "direct:\n{}", direct.stdout);

    let pch_build = run_verified(&[
        "-std=c++20",
        "-fkiln-written-ref-keys",
        "-x",
        "c++-header",
        "hdr.h",
        "-o",
        "hdr.h.pch",
    ]);
    assert_eq!(pch_build.code, 0, "pch build:\n{}", pch_build.stderr);

    let pch_use = run_verified(&[
        "-std=c++20",
        "-fsyntax-only",
        "-fkiln-written-ref-keys",
        "-fkiln-dump-written-refs",
        "-fkiln-dump-written-ref-census",
        "-include-pch",
        "hdr.h.pch",
        "tu.cpp",
    ]);
    assert_eq!(pch_use.code, 0, "pch use:\n{}", pch_use.stderr);
    assert_eq!(pch_use.stdout, direct.stdout, "PCH dump must match direct include");

    // 2. C++20 module BMI round-trip preserves the complete pattern-level key.
    let bmi_build = run_verified(&[
        "-std=c++20",
        "-fkiln-bmi-image",
        "-fkiln-written-ref-keys",
        "--precompile",
        "-x",
        "c++-module",
        "wp4843m.cppm",
        "-o",
        "wp4843m.pcm",
    ]);
    assert_eq!(bmi_build.code, 0, "bmi build:\n{}", bmi_build.stderr);

    let bmi_use = run_verified(&[
        "-std=c++20",
        "-fsyntax-only",
        "-fkiln-bmi-image",
        "-fkiln-written-ref-keys",
        "-fkiln-dump-written-refs",
        "-fkiln-dump-written-ref-census",
        "-fmodule-file=wp4843m=wp4843m.pcm",
        "use_mod.cpp",
    ]);
    assert_eq!(bmi_use.code, 0, "bmi use:\n{}", bmi_use.stderr);
    assert!(
        bmi_use.stdout.contains("nns  'MemRebind' -> (dependent) key=default:User::Y@")
            && bmi_use.stdout.contains("keys  key=default:User::Y@")
            && bmi_use.stdout.contains("<char>#1 rows=2 unaccounted=0"),
        "expected complete carried pattern-level key after BMI import:\n{}",
        bmi_use.stdout
    );
    assert!(!bmi_use.stdout.contains("unaccounted-silent="), "bmi:\n{}", bmi_use.stdout);
    assert!(!bmi_use.stdout.contains("silent=nns:"), "bmi:\n{}", bmi_use.stdout);
}

/// WP-4790 selection-place design matrix (`docs/design/wp-4790-selection-places.md`
/// §5, Case 8 PCH twin & Case 9 module BMI image twin):
/// - Prefix/module holds `Box<T>{T m; Box():m(7){}}`, `mk<T>(){T x(42);}`,
///   and `Agg{M m;}`; also pre-instantiates `Box<M>` and `mk<M>()` in a helper
///   while the consumer instantiates `Box<M>`, `mk<M>()`, `Box<N>`, `mk<N>()`,
///   and copies `Agg`.
/// - PCH snapshot (`-include-pch`) must match textual `-include` line for line
///   and must NEVER link a main-file entry for attempts of the prefix's bodies.
/// - Native BMI image (`-fkiln-bmi-image`) must match module replay line for line.
#[test]
#[allow(clippy::too_many_lines, reason = "covers both Case 8 PCH and Case 9 BMI twin dumps")]
fn wp4790_matrix_case_8_pch_and_case_9_bmi_twins() {
    let dir = scratch("wp4790-matrix-case-8-9-twins");
    let shared_decls = "\
struct M {
  M() = default;
  M(int);
  M(const M&) = default;
  template <class U, class = typename U::nope> M(U&&);
};
struct N {
  N() = default;
  N(int);
  N(const N&) = default;
  template <class U, class = typename U::nope> N(U&&);
};
template <class T> struct Box {
  T m;
  Box() : m(7) {}
};
template <class T> void mk() {
  T x(42);
  (void)T(43);
}
struct Agg {
  M m;
};
inline void prefix_preuse() {
  Box<M> b;
  mk<M>();
  (void)b;
}
";
    let main_body = "\
void consumer(const Agg& a) {
  Box<M> bm;
  mk<M>();
  Box<N> bn;
  mk<N>();
  Agg copy(a);
  (void)bm;
  (void)bn;
  (void)copy;
}
";
    std::fs::write(dir.join("h.h"), format!("\n\n{shared_decls}")).unwrap();
    std::fs::write(
        dir.join("m9.cppm"),
        format!("export module m9;\nexport {{\n{shared_decls}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("main.cpp"), format!("\n{main_body}")).unwrap();
    std::fs::write(dir.join("imp.cpp"), format!("import m9;\n{main_body}")).unwrap();

    let run = |args: &[&str]| {
        let out = kiln(&dir, &[&["-std=c++20", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };

    // Case 8: PCH twin vs textual include, line for line.
    let textual =
        run(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "h.h", "main.cpp"]);
    run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        run(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include-pch", "h.pch", "main.cpp"]);
    assert!(pch.stderr.contains("snapshot-timing: note: matches; restoring it"), "{}", pch.stderr);
    assert_eq!(
        pch.stdout, textual.stdout,
        "Case 8: PCH dump must equal textual-include twin line for line"
    );
    // Must not link any main.cpp entry for attempts of the prefix's bodies.
    for line in pch.stdout.lines().filter(|l| l.starts_with("keys  ") && l.contains(" place=")) {
        assert!(
            !line.contains("@main.cpp:"),
            "Case 8: main-file entry leaked as selection place for prefix body attempt:\n{line}"
        );
    }
    // Must use distinct SelectedCtor places for Box<M> vs Box<N> and mk<M> vs mk<N>,
    // and written:type of Agg::m for Agg copy (synthesized special member).
    assert!(pch.stdout.contains("place=tokenless:selected-ctor@h.h:"), "{}", pch.stdout);
    assert!(pch.stdout.contains("selected-ctor -> M::M@h.h:"), "{}", pch.stdout);
    assert!(pch.stdout.contains("selected-ctor -> N::N@h.h:"), "{}", pch.stdout);
    assert!(pch.stdout.contains("in=Box<M>::Box@h.h:"), "{}", pch.stdout);
    assert!(pch.stdout.contains("in=Box<N>::Box@h.h:"), "{}", pch.stdout);
    assert!(pch.stdout.contains("in=mk<M>@h.h:"), "{}", pch.stdout);
    assert!(pch.stdout.contains("in=mk<N>@h.h:"), "{}", pch.stdout);
    assert!(pch.stdout.contains("place=written:type@h.h:24:3"), "{}", pch.stdout);

    // Case 9: native BMI image twin vs module replay, line for line.
    run(&["--precompile", "-x", "c++-module", "m9.cppm", "-o", "m9_replay.pcm"]);
    let replay = run(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=m9=m9_replay.pcm",
        "imp.cpp",
    ]);
    run(&["-fkiln-bmi-image", "--precompile", "-x", "c++-module", "m9.cppm", "-o", "m9_img.pcm"]);
    let bmi = run(&[
        "-fsyntax-only",
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-dump-written-refs",
        "-fmodule-file=m9=m9_img.pcm",
        "imp.cpp",
    ]);
    assert!(bmi.stderr.contains("imported 'm9' from its declaration image"), "{}", bmi.stderr);
    assert_eq!(
        bmi.stdout, replay.stdout,
        "Case 9: native BMI image dump must equal module replay twin line for line"
    );
    for line in bmi.stdout.lines().filter(|l| l.starts_with("keys  ") && l.contains(" place=")) {
        assert!(
            !line.contains("@imp.cpp:"),
            "Case 9: importer entry leaked as selection place for module body attempt:\n{line}"
        );
    }
}

/// WP-4790 D8 (addendum test 25): defaulted `operator<=>` fallback to `==` and
/// `<` with `#include <compare>` links `E3::E3<W>` to both index-0 rows (`==`
/// and `<`) of `Q::operator<=>`, `E::E<W>` to index-0 rows of `Q::operator<=>`
/// and its implicit `operator==`, and `E3::E3<Q>` only to `written:operator` at `<`.
#[test]
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "verifies exact bidirectional TokenLess places for spaceship fallback and implicit =="
)]
fn wp4790_addendum_test_25_spaceship_fallback_places() {
    use kiln_ast::written_refs::{
        RefRole, SelectionPlace, SubstKind, TokenLessCause, TokenLessRole,
    };

    let dir = scratch("wp4790-test-25-spaceship");
    let src = "\
#include <compare>
struct S {}; struct R {};
struct E { template <class T, class = typename T::nope> E(T); E(int); };
bool operator==(const E&, const E&);
bool operator==(const S&, const S&); bool operator==(const R&, const R&);
struct W {};
bool operator==(const W&, const W&);
bool operator<(const W&, const W&);
struct E3 { template <class T, class = typename T::nope> E3(T); };
std::strong_ordering operator<=>(const E3&, const E3&);
struct Q { W w; std::strong_ordering operator<=>(const Q&) const = default; };
bool lt(const Q& a, const Q& b) { return a < b; }
";
    let path = dir.join("t25.cpp");
    std::fs::write(&path, src).unwrap();
    let args = vec![
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        "-fkiln-written-ref-keys".to_owned(),
        path.to_string_lossy().into_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let ast = fe.ast;
        let wr = &ast.written_refs;
        let dump = wr.dump(ast, fe.sm, None);

        // Bidirectional consistency check for all links.
        for (place, key) in ast.selection_attempt_links() {
            assert!(ast.subst_attempt_places(key).contains(&place));
            assert!(ast.subst_attempts_at(place).contains(&key));
        }

        let decl_spelling = |d: kiln_ast::DeclId| -> String {
            let n = ast.decls.get(d).name();
            if let Some(op) = n.as_operator() {
                format!("operator{}", op.spelling())
            } else {
                ast.names.simple_spelling(n, ast.symbols()).unwrap_or_default()
            }
        };

        let find_key = |class_name: &str, arg_type_name: &str| {
            wr.subst_keys()
                .find(|&(_, k)| {
                    if k.kind != SubstKind::Deduction {
                        return false;
                    }
                    let Some(owner) = ast.decls.get(k.template).ctx() else {
                        return false;
                    };
                    if decl_spelling(owner) != class_name {
                        return false;
                    }
                    let args = ast.types.args(k.args);
                    args.first()
                        .and_then(|a| match a.view() {
                            kiln_ast::types::ArgView::Type(qt) => ast.types.as_record(qt),
                            _ => None,
                        })
                        .is_some_and(|rd| decl_spelling(rd) == arg_type_name)
                })
                .map_or_else(
                    || panic!("missing key {class_name}<{arg_type_name}>:\n{dump}"),
                    |(id, _)| id,
                )
        };

        let k_e3_w = find_key("E3", "W");
        let k_e_w = find_key("E", "W");
        let k_e3_q = find_key("E3", "Q");

        let op_name = |d: kiln_ast::DeclId| -> String { decl_spelling(d) };

        // E3::E3<W>: exactly the two index-0 rows (operator== and operator<) of Q::operator<=>.
        let p_e3_w = ast.subst_attempt_places(k_e3_w);
        assert_eq!(
            p_e3_w.len(),
            2,
            "E3::E3<W> expected 2 TokenLess places, got {p_e3_w:?}:\n{dump}"
        );
        let mut e3_w_targets: Vec<String> = Vec::new();
        for &p in p_e3_w {
            let SelectionPlace::TokenLess(tl_id) = p else {
                panic!("E3::E3<W> expected TokenLess place, got {p:?}:\n{dump}");
            };
            let row = wr.token_less(tl_id);
            assert_eq!(row.role, TokenLessRole::DefaultedCmpMember);
            assert_eq!(row.index, 0);
            let TokenLessCause::Decl(cause_fn) = row.cause else {
                panic!("expected Decl cause: {row:?}");
            };
            assert_eq!(
                op_name(cause_fn),
                "operator<=>",
                "E3::E3<W> must link only to Q::operator<=>"
            );
            e3_w_targets.push(op_name(row.entity.expect("target")));
        }
        e3_w_targets.sort();
        assert_eq!(e3_w_targets, vec!["operator<", "operator=="], "E3::E3<W> targets:\n{dump}");

        // E::E<W>: index-0 rows only, of Q::operator<=> (== and <) and its implicit Q::operator==.
        let p_e_w = ast.subst_attempt_places(k_e_w);
        assert_eq!(p_e_w.len(), 3, "E::E<W> expected 3 TokenLess places, got {p_e_w:?}:\n{dump}");
        let mut e_w_causes: Vec<(String, String)> = Vec::new();
        for &p in p_e_w {
            let SelectionPlace::TokenLess(tl_id) = p else {
                panic!("E::E<W> expected TokenLess place, got {p:?}:\n{dump}");
            };
            let row = wr.token_less(tl_id);
            assert_eq!(row.role, TokenLessRole::DefaultedCmpMember);
            assert_eq!(row.index, 0);
            let TokenLessCause::Decl(cause_fn) = row.cause else {
                panic!("expected Decl cause: {row:?}");
            };
            e_w_causes.push((op_name(cause_fn), op_name(row.entity.expect("target"))));
        }
        e_w_causes.sort();
        assert_eq!(
            e_w_causes,
            vec![
                ("operator<=>".to_owned(), "operator<".to_owned()),
                ("operator<=>".to_owned(), "operator==".to_owned()),
                ("operator==".to_owned(), "operator==".to_owned()),
            ],
            "E::E<W> causes & targets:\n{dump}"
        );

        // E3::E3<Q>: only written:operator at `<` in `lt` (12:44).
        let p_e3_q = ast.subst_attempt_places(k_e3_q);
        assert!(!p_e3_q.is_empty(), "E3::E3<Q> expected written:operator at `<`:\n{dump}");
        for &p in p_e3_q {
            let SelectionPlace::Written(w) = p else {
                panic!("E3::E3<Q> expected Written place, got {p:?}:\n{dump}");
            };
            assert_eq!(wr.get(w).role, RefRole::Operator);
            let lc = fe.sm.line_col(fe.sm.spelling_loc(wr.get(w).range.lo)).unwrap();
            assert_eq!(
                (lc.line, lc.col),
                (12, 44),
                "E3::E3<Q> must link only to `<` at 12:44:\n{dump}"
            );
        }
    });
    let report = report.expect("run_front_end");
    assert_eq!(report.errors, 0, "test 25 errors: {}", report.errors);
    // Also verify end-to-end under KILN_VERIFY_WRITTEN_REFS=1 via kiln++.
    let verified =
        kiln_verified(&dir, &["-std=c++20", "-fsyntax-only", "-fkiln-written-ref-keys", "t25.cpp"]);
    assert_eq!(verified.code, 0, "test 25 verifier failed:\n{}", verified.stderr);
}

/// WP-4790 D8 (addendum test 28): real standard library `<string>` +
/// `<system_error>` defaulted `<=>` and `==` twins pass
/// `KILN_VERIFY_WRITTEN_REFS=1` in both C++20 and C++23 with zero dangling
/// hand-overs and zero unreasoned `place=unplaced` lines.
#[test]
fn wp4790_addendum_test_28_stdlib_defaulted_cmp() {
    let dir = scratch("wp4790-test-28-stdlib-cmp");
    let src_sp = "\
#include <string>
#include <system_error>
struct P {
  int a;
  std::string s;
  auto operator<=>(const P&) const = default;
};
bool lt(const P& x, const P& y) { return x < y; }
";
    let src_eq = "\
#include <string>
#include <system_error>
struct P {
  int a;
  std::string s;
  bool operator==(const P&) const = default;
};
bool eq(const P& x, const P& y) { return x == y; }
";
    std::fs::write(dir.join("sp.cpp"), src_sp).unwrap();
    std::fs::write(dir.join("eq.cpp"), src_eq).unwrap();

    for std_flag in ["-std=c++20", "-std=c++23"] {
        for file in ["sp.cpp", "eq.cpp"] {
            let out = kiln_verified(
                &dir,
                &[
                    std_flag,
                    "-fsyntax-only",
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-written-refs",
                    file,
                ],
            );
            assert_eq!(out.code, 0, "{std_flag} {file} failed:\n{}", out.stderr);
            for line in out.stdout.lines() {
                if line.contains("place=unplaced") {
                    assert!(
                        line.contains("reason="),
                        "{std_flag} {file}: unreasoned place=unplaced line:\n{line}"
                    );
                }
            }
        }
    }
}

/// WP-4790 D9 & D10 (addendum tests 29/30/31/32 PCH + BMI checks):
/// - D4 (`reason=deduction-guide`): the PCH test verifies end-to-end serialized
///   carriage of `reason=deduction-guide` (dump matches textual include,
///   including with an empty main TU); BMI wire carriage of `place_incomplete`
///   is verified by `bmi_image::refs` unit tests, while the BMI module test
///   here verifies declaration-image import of the exported templates plus
///   importer-side alias-CTAD with `reason=deduction-guide` preserved (since
///   purview alias-CTAD bodies currently fall back to replay rather than
///   emitting declaration images).
/// - D3 (`reason=const-eval` via `std::meta::is_constructible_type`): the PCH
///   test verifies end-to-end serialized carriage with a self-contained
///   `<meta>` stub and an empty-check main TU (dump matches textual include);
///   the BMI module test verifies declaration-image import of `S`/`E` plus
///   importer-side reflection query with `reason=const-eval` preserved (since
///   purview reflection-splice bodies currently fall back to replay rather than
///   emitting declaration images), and a separate GCC-16 `<meta>` case tests
///   real `#include <meta>` in `wp4790_real_meta_const_eval_row_is_unplaced`.
/// - D9 (`PatternNode::ExprRow` + `new T(x)` in templates) round-trips
///   identically through PCH and BMI declaration images.
#[test]
#[allow(clippy::too_many_lines, reason = "covers D4, D3, and D9 end-to-end PCH and BMI checks")]
fn wp4790_addendum_d10_exemptions_and_new_expr_pch_bmi_round_trip() {
    let dir = scratch("wp4790-d10-d9-carry");

    // 1. Test 31 (D4 deduction-guide): PCH serialized carriage (with both
    //    empty-use and re-use main TUs) and BMI declaration-image import +
    //    importer-side alias CTAD.
    let d4_decls = "\
template <class T> struct SP { using type = int; };
template <class T> struct SP<T*> { using type = long; };
template <class X, class Y> struct Pair { Pair(X); };
template <class X, class Y> Pair(X, Y, typename SP<Y*>::type) -> Pair<X, Y>;
template <class U> using A = Pair<U, int>;
";
    let d4_hdr = format!("{d4_decls}inline void d4_preuse() {{ A a0(1); (void)a0; }}\n");
    let d4_empty = "inline int d4_empty() { return 0; }\n";
    let d4_main = "inline void d4_use() { A a1(3); (void)a1; }\n";
    std::fs::write(dir.join("d4.h"), &d4_hdr).unwrap();
    std::fs::write(dir.join("d4_empty.cpp"), d4_empty).unwrap();
    std::fs::write(dir.join("d4_main.cpp"), d4_main).unwrap();
    std::fs::write(
        dir.join("d4_mod.cppm"),
        format!("export module d4_mod;\nexport {{\n{d4_decls}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("d4_imp.cpp"), format!("import d4_mod;\n{d4_main}")).unwrap();

    let run20 = |args: &[&str]| {
        let out =
            kiln_verified(&dir, &[&["-std=c++20", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };
    let d4_empty_text =
        run20(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "d4.h", "d4_empty.cpp"]);
    let d4_text =
        run20(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "d4.h", "d4_main.cpp"]);
    run20(&["-x", "c++-header", "d4.h", "-o", "d4.pch"]);
    let d4_empty_pch = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "d4.pch",
        "d4_empty.cpp",
    ]);
    assert!(
        d4_empty_pch.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        d4_empty_pch.stderr
    );
    assert_eq!(
        d4_empty_pch.stdout, d4_empty_text.stdout,
        "test 31 PCH (empty main) must match textual include"
    );
    assert!(
        d4_empty_pch.stdout.contains("place=unplaced reason=deduction-guide"),
        "test 31 PCH (empty main) must carry serialized reason=deduction-guide:\n{}",
        d4_empty_pch.stdout
    );
    let d4_pch = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "d4.pch",
        "d4_main.cpp",
    ]);
    assert!(
        d4_pch.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        d4_pch.stderr
    );
    assert_eq!(d4_pch.stdout, d4_text.stdout, "test 31 PCH must match textual include");
    assert!(
        d4_pch.stdout.contains("place=unplaced reason=deduction-guide"),
        "test 31 PCH must preserve reason=deduction-guide:\n{}",
        d4_pch.stdout
    );

    run20(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "d4_mod.cppm",
        "-o",
        "d4_mod.pcm",
    ]);
    let d4_bmi = run20(&[
        "-fsyntax-only",
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-dump-written-refs",
        "-fmodule-file=d4_mod=d4_mod.pcm",
        "d4_imp.cpp",
    ]);
    assert!(
        d4_bmi.stderr.contains("imported 'd4_mod' from its declaration image"),
        "{}",
        d4_bmi.stderr
    );
    assert!(
        d4_bmi.stdout.contains("place=unplaced reason=deduction-guide"),
        "test 31 BMI importer must preserve reason=deduction-guide:\n{}",
        d4_bmi.stdout
    );

    // 2. Test 32 (D3 const-eval): self-contained `<meta>` stub PCH serialized
    //    carriage + BMI declaration-image import with importer-side reflection
    //    query, plus separate real `#include <meta>` test when GCC 16 is present.
    let d3_meta_stub = "\
namespace std {
  template <class T> class initializer_list {
    const T* p;
    decltype(sizeof(0)) n;
  public:
    constexpr initializer_list() noexcept : p(0), n(0) {}
  };
  namespace meta {
    using info = decltype(^^int);
    consteval bool is_constructible_type(info, initializer_list<info>);
  }
}
";
    let d3_types = "\
struct S {};
struct E { template <class T, class = typename T::nope> E(T); E(int); };
";
    let d3_check = "static_assert(!std::meta::is_constructible_type(^^E, {^^S}));\n";
    let d3_hdr = format!("{d3_meta_stub}{d3_types}{d3_check}");
    let d3_main = "inline int d3_use() { return 0; }\n";
    std::fs::write(dir.join("d3.h"), &d3_hdr).unwrap();
    std::fs::write(dir.join("d3_main.cpp"), d3_main).unwrap();
    // Module exports S and E as a native declaration image; importer runs the
    // reflection trait query against the imported declarations.
    std::fs::write(
        dir.join("d3_mod.cppm"),
        format!("export module d3_mod;\nexport {{\n{d3_types}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("d3_imp.cpp"), format!("import d3_mod;\n{d3_meta_stub}{d3_check}"))
        .unwrap();

    let run26 = |args: &[&str]| {
        let out = kiln_verified(
            &dir,
            &[&["-std=c++26", "-freflection", "-fkiln-written-ref-keys"][..], args].concat(),
        );
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };
    let d3_text =
        run26(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "d3.h", "d3_main.cpp"]);
    run26(&["-x", "c++-header", "d3.h", "-o", "d3.pch"]);
    let d3_pch = run26(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "d3.pch",
        "d3_main.cpp",
    ]);
    assert!(
        d3_pch.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        d3_pch.stderr
    );
    assert_eq!(d3_pch.stdout, d3_text.stdout, "test 32 PCH must match textual include");
    assert!(
        d3_pch.stdout.contains("place=unplaced reason=const-eval"),
        "test 32 PCH must preserve reason=const-eval:\n{}",
        d3_pch.stdout
    );

    run26(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "d3_mod.cppm",
        "-o",
        "d3_mod.pcm",
    ]);
    let d3_bmi = run26(&[
        "-fsyntax-only",
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-dump-written-refs",
        "-fmodule-file=d3_mod=d3_mod.pcm",
        "d3_imp.cpp",
    ]);
    assert!(
        d3_bmi.stderr.contains("imported 'd3_mod' from its declaration image"),
        "{}",
        d3_bmi.stderr
    );
    assert!(
        d3_bmi.stdout.contains("place=unplaced reason=const-eval"),
        "test 32 BMI must preserve reason=const-eval:\n{}",
        d3_bmi.stdout
    );

    // 3. Test 29/30 (`PatternNode::ExprRow` + `new T(x)`): PCH and BMI round-trip.
    let d9_hdr = "\
struct M { template <class U, class = typename U::nope> M(U); M(int); };
struct Tag {};
template <class U, class = typename U::nope> void* operator new(decltype(sizeof 0), U);
void* operator new(decltype(sizeof 0), Tag);
struct R2 { template <class U, class = typename U::nope> R2(U); R2(M*); };
template <class T> T* mk1(int x) { return new T(x); }
template <class T> R2 mk3(int x) { return new (Tag{}) T(x); }
";
    let d9_main = "inline M* p1 = mk1<M>(1);\ninline R2 r3 = mk3<M>(4);\n";
    std::fs::write(dir.join("d9.h"), d9_hdr).unwrap();
    std::fs::write(dir.join("d9_main.cpp"), d9_main).unwrap();
    std::fs::write(
        dir.join("d9_mod.cppm"),
        format!("export module d9_mod;\nexport {{\n{d9_hdr}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("d9_imp.cpp"), format!("import d9_mod;\n{d9_main}")).unwrap();

    let d9_text =
        run20(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "d9.h", "d9_main.cpp"]);
    run20(&["-x", "c++-header", "d9.h", "-o", "d9.pch"]);
    let d9_pch = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "d9.pch",
        "d9_main.cpp",
    ]);
    assert!(
        d9_pch.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        d9_pch.stderr
    );
    assert_eq!(d9_pch.stdout, d9_text.stdout, "D9 PCH must match textual include");

    run20(&["--precompile", "-x", "c++-module", "d9_mod.cppm", "-o", "d9_replay.pcm"]);
    let d9_replay = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=d9_mod=d9_replay.pcm",
        "d9_imp.cpp",
    ]);
    run20(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "d9_mod.cppm",
        "-o",
        "d9_img.pcm",
    ]);
    let d9_bmi = run20(&[
        "-fsyntax-only",
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-dump-written-refs",
        "-fmodule-file=d9_mod=d9_img.pcm",
        "d9_imp.cpp",
    ]);
    assert!(
        d9_bmi.stderr.contains("imported 'd9_mod' from its declaration image"),
        "{}",
        d9_bmi.stderr
    );
    let d9_bmi_places: Vec<&str> = d9_bmi
        .stdout
        .lines()
        .filter(|l| l.starts_with("keys  ") && l.contains(" place="))
        .collect();
    let d9_replay_places: Vec<&str> = d9_replay
        .stdout
        .lines()
        .filter(|l| l.starts_with("keys  ") && l.contains(" place="))
        .collect();
    assert_eq!(
        d9_bmi_places, d9_replay_places,
        "D9 BMI key->place set must match module replay:\n---BMI---\n{}\n---REPLAY---\n{}",
        d9_bmi.stdout, d9_replay.stdout
    );
    assert!(
        d9_bmi.stdout.contains("place=tokenless:selected-ctor@d9_mod.cppm:8:47 in=mk1<M>")
            && d9_bmi.stdout.contains("place=tokenless:selected-ctor@d9_mod.cppm:9:55 in=mk3<M>")
            && d9_bmi.stdout.contains("place=spec:operator@d9_mod.cppm:9:43 in=mk3<M>")
            && d9_bmi.stdout.contains("place=tokenless:converting-ctor@d9_mod.cppm:9:43 in=mk3<M>"),
        "D9 BMI missing expected new-expression places:\n{}",
        d9_bmi.stdout
    );
}

/// WP-4790 Addendum D.10, test 32 with the real `#include <meta>`
/// (GCC 16.1): the constant evaluation's overload resolution of
/// `E::E<S>` prints `place=unplaced reason=const-eval`. A test of its own,
/// so that a log shows whether it ran (WP-6065).
#[test]
fn wp4790_real_meta_const_eval_row_is_unplaced() {
    let Some(gcc16) = toolchain::gcc16_meta("wp4790_real_meta_const_eval_row_is_unplaced") else {
        return;
    };
    let dir = scratch("wp4790-real-meta");
    let meta_src = "\
#include <meta>
struct S {};
struct E { template <class T, class = typename T::nope> E(T); E(int); };
static_assert(!std::meta::is_constructible_type(^^E, {^^S}));
";
    std::fs::write(dir.join("t32_meta.cpp"), meta_src).unwrap();
    let tc = format!("--gcc-toolchain={}", gcc16.display());
    let meta_out = kiln_verified(
        &dir,
        &[
            "-std=c++26",
            "-freflection",
            &tc,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "t32_meta.cpp",
        ],
    );
    assert_eq!(meta_out.code, 0, "test 32 <meta> failed:\n{}", meta_out.stderr);
    assert!(
        meta_out.stdout.lines().any(|l| {
            l.starts_with("keys  key=deduce:E::E(")
                && l.contains("<S>")
                && l.contains("place=unplaced reason=const-eval")
        }),
        "test 32 <meta> must print place=unplaced reason=const-eval for E::E<S>:\n{}",
        meta_out.stdout
    );
}

/// WP-4790 conditional-operator arm places (`TokenLessRole::ConditionalArm`):
/// verifies PCH snapshot and BMI declaration-image round-trip fidelity for
/// non-template and template conditional-operator arm copy conversions.
#[test]
fn wp4790_conditional_arm_pch_bmi_round_trip() {
    let dir = scratch("wp4790-cond-arm-carry");

    let hdr = "\
struct M { M(); template <class T, class = typename T::nope> M(T&&); M(const M&); };
M make();
inline int h_nondep(bool b, M* p) { (void)(b ? *p : make()); return 0; }
template <class T> T make_t();
template <class T> int h_templ(bool b, T* p) { (void)(b ? *p : make_t<T>()); return 0; }
";
    let main_cpp =
        "inline int run_cond(bool b, M* p) { return h_nondep(b, p) + h_templ<M>(b, p); }\n";
    std::fs::write(dir.join("cond.h"), hdr).unwrap();
    std::fs::write(dir.join("cond_main.cpp"), main_cpp).unwrap();
    std::fs::write(
        dir.join("cond_mod.cppm"),
        format!("export module cond_mod;\nexport {{\n{hdr}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("cond_imp.cpp"), format!("import cond_mod;\n{main_cpp}")).unwrap();

    let run20 = |args: &[&str]| {
        let out =
            kiln_verified(&dir, &[&["-std=c++20", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };
    let text = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include",
        "cond.h",
        "cond_main.cpp",
    ]);
    run20(&["-x", "c++-header", "cond.h", "-o", "cond.pch"]);
    let pch = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "cond.pch",
        "cond_main.cpp",
    ]);
    assert!(pch.stderr.contains("snapshot-timing: note: matches; restoring it"), "{}", pch.stderr);
    assert_eq!(pch.stdout, text.stdout, "conditional-arm PCH must match textual include");
    assert!(
        pch.stdout.contains("place=tokenless:conditional-arm#0@cond.h:3:46")
            && pch.stdout.contains("place=tokenless:conditional-arm#0@cond.h:5:57 in=h_templ<M>"),
        "conditional-arm PCH missing expected places:\n{}",
        pch.stdout
    );

    run20(&["--precompile", "-x", "c++-module", "cond_mod.cppm", "-o", "cond_replay.pcm"]);
    let replay = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=cond_mod=cond_replay.pcm",
        "cond_imp.cpp",
    ]);
    run20(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "cond_mod.cppm",
        "-o",
        "cond_img.pcm",
    ]);
    let bmi = run20(&[
        "-fsyntax-only",
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-dump-written-refs",
        "-fmodule-file=cond_mod=cond_img.pcm",
        "cond_imp.cpp",
    ]);
    assert!(
        bmi.stderr.contains("imported 'cond_mod' from its declaration image"),
        "{}",
        bmi.stderr
    );
    let bmi_places: Vec<&str> =
        bmi.stdout.lines().filter(|l| l.starts_with("keys  ") && l.contains(" place=")).collect();
    let replay_places: Vec<&str> = replay
        .stdout
        .lines()
        .filter(|l| l.starts_with("keys  ") && l.contains(" place="))
        .collect();
    assert_eq!(
        bmi_places, replay_places,
        "conditional-arm BMI places must match module replay:\n---BMI---\n{}\n---REPLAY---\n{}",
        bmi.stdout, replay.stdout
    );
    assert!(
        bmi.stdout.contains("place=tokenless:conditional-arm#0@cond_mod.cppm:5:46")
            && bmi
                .stdout
                .contains("place=tokenless:conditional-arm#0@cond_mod.cppm:7:57 in=h_templ<M>"),
        "conditional-arm BMI missing expected places:\n{}",
        bmi.stdout
    );
}

/// WP-4790 conditional-operator arm places on real libstdc++ `<functional>`,
/// `<optional>`, and `<any>` with `(b ? *p : make())` under
/// `KILN_VERIFY_WRITTEN_REFS=1` in C++17, C++20, and C++23: zero verifier
/// errors and zero unreasoned `place=unplaced` lines.
#[test]
fn wp4790_conditional_arm_libstdcxx_verified() {
    let dir = scratch("wp4790-cond-arm-libstdcxx");
    let std_src = "\
#include <functional>
#include <optional>
#include <any>
std::function<void()> make_fn();
std::optional<int> make_opt();
std::any make_any();
int use_cond(bool b, std::function<void()>* fp, std::optional<int>* op, std::any* ap) {
    (void)(b ? *fp : make_fn());
    (void)(b ? *op : make_opt());
    (void)(b ? *ap : make_any());
    return 0;
}
";
    std::fs::write(dir.join("std_cond.cpp"), std_src).unwrap();
    for std_flag in ["-std=c++17", "-std=c++20", "-std=c++23"] {
        let out = kiln_verified(
            &dir,
            &[
                std_flag,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "std_cond.cpp",
            ],
        );
        assert_eq!(out.code, 0, "{std_flag} std_cond.cpp failed:\n{}", out.stderr);
        for line in out.stdout.lines() {
            if line.contains("place=unplaced") {
                assert!(
                    line.contains("reason="),
                    "{std_flag} std_cond.cpp: unreasoned place=unplaced:\n{line}"
                );
            }
        }
    }
}

/// WP-4790 PCH and BMI declaration-image round-trips for
/// `TokenLessRole::{DeclInit, LambdaCapture, DecltypeScope}` plus keys-off
/// zero-row check.
#[test]
#[allow(clippy::too_many_lines)]
fn wp4790_decl_init_lambda_capture_decltype_scope_pch_bmi_round_trip() {
    let dir = scratch("wp4790-decl-init-cap-dt-carry");

    let hdr = "\
struct M { M(); template <class T, class = typename T::nope> M(T&&); M(const M&); };
M& pick(M& r, int);
int other = 0;
template <class T> struct Box { static constexpr int val = 1; };
template <class T> struct Box<T*> { static constexpr int val = 2; };
Box<int*> pick_box(int);
inline void h_nondep(M& r) {
  auto c = pick(r, other);
  auto lam = [c] {};
  auto lam2 = lam;
  (void)lam2;
  (void)decltype(pick_box(other))::val;
}
template <class T> void h_templ(T& r) {
  auto c = pick(r, other);
  auto lam = [c] {};
  auto lam2 = lam;
  (void)lam2;
}
";
    let main_cpp = "inline void run_all(M& m) { h_nondep(m); h_templ(m); }\n";
    std::fs::write(dir.join("places.h"), hdr).unwrap();
    std::fs::write(dir.join("places_main.cpp"), main_cpp).unwrap();
    std::fs::write(
        dir.join("places_mod.cppm"),
        format!("export module places_mod;\nexport {{\n{hdr}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("places_imp.cpp"), format!("import places_mod;\n{main_cpp}")).unwrap();

    let run20 = |args: &[&str]| {
        let out =
            kiln_verified(&dir, &[&["-std=c++20", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };
    let text = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include",
        "places.h",
        "places_main.cpp",
    ]);
    run20(&["-x", "c++-header", "places.h", "-o", "places.pch"]);
    let pch = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "places.pch",
        "places_main.cpp",
    ]);
    assert!(pch.stderr.contains("snapshot-timing: note: matches; restoring it"), "{}", pch.stderr);
    assert_eq!(pch.stdout, text.stdout, "PCH dump must match textual include");
    for needle in [
        "place=tokenless:decl-init@places.h:8:8",
        "place=tokenless:lambda-capture#0@places.h:9:15",
        "place=tokenless:decltype-scope@places.h:12:9",
        "place=tokenless:decl-init@places.h:15:8 in=h_templ<M>",
        "place=tokenless:lambda-capture#0@places.h:16:15 in=h_templ<M>",
    ] {
        assert!(pch.stdout.contains(needle), "PCH dump missing `{needle}`:\n{}", pch.stdout);
    }

    // Keys-off must emit zero decl-init / lambda-capture / decltype-scope rows.
    let off = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-include",
            "places.h",
            "places_main.cpp",
        ],
    );
    assert_eq!(off.code, 0, "{}", off.stderr);
    for forbidden in ["decl-init", "lambda-capture", "decltype-scope"] {
        assert!(
            !off.stdout.contains(forbidden),
            "keys-off unexpectedly emitted `{forbidden}`:\n{}",
            off.stdout
        );
    }

    // BMI declaration-image round-trip must match module replay.
    run20(&["--precompile", "-x", "c++-module", "places_mod.cppm", "-o", "places_replay.pcm"]);
    let replay = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=places_mod=places_replay.pcm",
        "places_imp.cpp",
    ]);
    run20(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "places_mod.cppm",
        "-o",
        "places_img.pcm",
    ]);
    let bmi = run20(&[
        "-fsyntax-only",
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-dump-written-refs",
        "-fmodule-file=places_mod=places_img.pcm",
        "places_imp.cpp",
    ]);
    assert!(
        bmi.stderr.contains("imported 'places_mod' from its declaration image"),
        "{}",
        bmi.stderr
    );
    let bmi_places: Vec<&str> =
        bmi.stdout.lines().filter(|l| l.starts_with("keys  ") && l.contains(" place=")).collect();
    let replay_places: Vec<&str> = replay
        .stdout
        .lines()
        .filter(|l| l.starts_with("keys  ") && l.contains(" place="))
        .collect();
    assert_eq!(
        bmi_places, replay_places,
        "BMI places must match module replay:\n---BMI---\n{}\n---REPLAY---\n{}",
        bmi.stdout, replay.stdout
    );
    for needle in [
        "place=tokenless:decl-init@places_mod.cppm:10:8",
        "place=tokenless:lambda-capture#0@places_mod.cppm:11:15",
        "place=tokenless:decltype-scope@places_mod.cppm:14:9",
        "place=tokenless:decl-init@places_mod.cppm:17:8 in=h_templ<M>",
        "place=tokenless:lambda-capture#0@places_mod.cppm:18:15 in=h_templ<M>",
    ] {
        assert!(bmi.stdout.contains(needle), "BMI dump missing `{needle}`:\n{}", bmi.stdout);
    }
}

/// WP-4790 PCH and BMI declaration-image round-trips for
/// `TokenLessRole::{ReturnInit, TypeQuery, ThrowInit, NewInit}` plus keys-off
/// zero-row check, plus libstdc++ `<any>`/`<functional>` and `<coroutine>`
/// verification under `KILN_VERIFY_WRITTEN_REFS=1`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp4790_return_type_query_throw_new_auto_pch_bmi_and_stdlib() {
    let dir = scratch("wp4790-ret-tq-throw-new-carry");

    let hdr = "\
namespace std { class type_info { public: virtual ~type_info(); }; }
struct M { M() = default; template <class T, class = typename T::nope> M(T&&); M(const M&) = default; };
M glob;
M& pick(M& r, int);
int other = 0;
template <class T> struct Box { T x; };
template <class T> struct Box<T*> { T x; };
int g();
Box<int*>& ref(int);
inline M h_ret(M& r) { return pick(r, other); }
inline void h_throw(M& r) { throw pick(r, other); }
inline void h_newauto(M& r) { delete new auto(pick(r, other)); }
inline unsigned long h_tq() { return sizeof(ref(g())) + sizeof(typeid(ref(g()))); }
inline void h_def(M x = pick(glob, other)) { (void)x; }
template <class T> T t_ret(T& r) { return pick(r, other); }
template <class T> void t_throw(T& r) { throw pick(r, other); }
template <class T> void t_newauto(T& r) { delete new auto(pick(r, other)); }
template <class T> unsigned long t_tq(T& r) { return sizeof(r) + sizeof(typeid(r)); }
";
    let main_cpp = "\
inline void run_all(M& m, Box<long*>& b) {
  (void)h_ret(m);
  h_throw(m);
  h_newauto(m);
  (void)h_tq();
  h_def();
  (void)t_ret(m);
  t_throw(m);
  t_newauto(m);
  (void)t_tq(b);
}
";
    std::fs::write(dir.join("sites.h"), hdr).unwrap();
    std::fs::write(dir.join("sites_main.cpp"), main_cpp).unwrap();
    std::fs::write(
        dir.join("sites_mod.cppm"),
        format!("export module sites_mod;\nexport {{\n{hdr}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("sites_imp.cpp"), format!("import sites_mod;\n{main_cpp}")).unwrap();

    let run23 = |args: &[&str]| {
        let out =
            kiln_verified(&dir, &[&["-std=c++23", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };
    let text = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include",
        "sites.h",
        "sites_main.cpp",
    ]);
    run23(&["-x", "c++-header", "sites.h", "-o", "sites.pch"]);
    let pch = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "sites.pch",
        "sites_main.cpp",
    ]);
    assert!(pch.stderr.contains("snapshot-timing: note: matches; restoring it"), "{}", pch.stderr);
    assert_eq!(pch.stdout, text.stdout, "PCH dump must match textual include");
    for needle in [
        "place=tokenless:return-init@sites.h:10:24",
        "place=tokenless:throw-init@sites.h:11:29",
        "place=tokenless:new-init@sites.h:12:42",
        "place=tokenless:type-query@sites.h:13:38",
        "place=tokenless:type-query@sites.h:13:64",
        "place=written:type@sites.h:14:19",
        "place=tokenless:return-init@sites.h:15:36 in=t_ret<M>",
        "place=tokenless:throw-init@sites.h:16:41 in=t_throw<M>",
        "place=tokenless:new-init@sites.h:17:54 in=t_newauto<M>",
        "place=tokenless:type-query@sites.h:18:54 in=t_tq<Box<long *>>",
        "place=tokenless:type-query@sites.h:18:73 in=t_tq<Box<long *>>",
    ] {
        assert!(pch.stdout.contains(needle), "PCH dump missing `{needle}`:\n{}", pch.stdout);
    }

    // Keys-off must emit zero return-init / type-query / throw-init / new-init rows.
    let off = kiln(
        &dir,
        &[
            "-std=c++23",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-include",
            "sites.h",
            "sites_main.cpp",
        ],
    );
    assert_eq!(off.code, 0, "{}", off.stderr);
    for forbidden in ["return-init", "type-query", "throw-init", "new-init"] {
        assert!(
            !off.stdout.contains(forbidden),
            "keys-off unexpectedly emitted `{forbidden}`:\n{}",
            off.stdout
        );
    }

    // BMI declaration-image round-trip must match module replay.
    run23(&["--precompile", "-x", "c++-module", "sites_mod.cppm", "-o", "sites_replay.pcm"]);
    let replay = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=sites_mod=sites_replay.pcm",
        "sites_imp.cpp",
    ]);
    run23(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "sites_mod.cppm",
        "-o",
        "sites_img.pcm",
    ]);
    let bmi = run23(&[
        "-fsyntax-only",
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-dump-written-refs",
        "-fmodule-file=sites_mod=sites_img.pcm",
        "sites_imp.cpp",
    ]);
    assert!(
        bmi.stderr.contains("imported 'sites_mod' from its declaration image"),
        "{}",
        bmi.stderr
    );
    let bmi_places: Vec<&str> =
        bmi.stdout.lines().filter(|l| l.starts_with("keys  ") && l.contains(" place=")).collect();
    let replay_places: Vec<&str> = replay
        .stdout
        .lines()
        .filter(|l| l.starts_with("keys  ") && l.contains(" place="))
        .collect();
    assert_eq!(
        bmi_places, replay_places,
        "BMI places must match module replay:\n---BMI---\n{}\n---REPLAY---\n{}",
        bmi.stdout, replay.stdout
    );

    // Real libstdc++ `<any>`, `<functional>`, `<optional>`, `<variant>`, and `<coroutine>`
    // under KILN_VERIFY_WRITTEN_REFS=1.
    let stdlib_src = "\
#include <any>
#include <coroutine>
#include <functional>
#include <optional>
#include <variant>
std::any& ga();
std::function<void()>& gf();
std::optional<int>& go();
std::variant<int, double>& gv();
void t1() { throw ga(); }
void t2(std::any x = ga());
void t3() { auto* p = new auto(gf()); delete p; }
std::any t4() { return ga(); }
void t5() { throw go(); }
void t6() { throw gv(); }
struct M { M() = default; template <class T, class = typename T::nope> M(T&&); M(const M&) = default; };
M& pick(M& r, int);
int other = 0;
struct Task {
  Task() = default;
  template <class T, class = typename T::nope> Task(T&&);
  Task(const Task&) = default;
  struct promise_type {
    Task& get_return_object();
    std::suspend_never initial_suspend() { return {}; }
    std::suspend_never final_suspend() noexcept { return {}; }
    void unhandled_exception() {}
    std::suspend_never yield_value(M) { return {}; }
    void return_value(M) {}
  };
};
Task coro1(M& r) {
  co_yield pick(r, other);
  co_return pick(r, other);
}
void use() { t2(); }
";
    std::fs::write(dir.join("stdlib_sites.cpp"), stdlib_src).unwrap();
    let stdlib = run23(&["-fsyntax-only", "-fkiln-dump-written-refs", "stdlib_sites.cpp"]);
    assert!(
        !stdlib.stdout.contains("place_incomplete"),
        "stdlib test produced place_incomplete:\n{}",
        stdlib.stdout
    );
    for needle in [
        "place=tokenless:throw-init@10:13",
        "place=written:type@11:14",
        "place=tokenless:new-init@12:27",
        "place=tokenless:return-init@13:17",
        "place=tokenless:throw-init@14:13",
        "place=tokenless:throw-init@15:13",
        "place=tokenless:promise-yield-value@33:3",
        "place=tokenless:promise-return-value@34:3",
        "place=written:type@32:1",
    ] {
        assert!(
            stdlib.stdout.contains(needle),
            "stdlib dump missing `{needle}`:\n{}",
            stdlib.stdout
        );
    }
}

/// Addendum 2 PCH and BMI carriage for:
/// - test (a): four decoy shapes across textual include, PCH, and BMI (head rows preserved, never decoy `Q`)
/// - test (d): key touched at both a keyed site and an unswept site (`reason=unswept:type-head` carried across PCH & BMI)
/// - `UnrecordedSelection`: `M x(a);` with only a type-row link (`reason=unrecorded-selection` carried across PCH & BMI),
///   while `function_ref` call + conversion stays unflagged across PCH & BMI.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers PCH and BMI carriage for decoy shapes, unswept, and unrecorded-selection"
)]
fn selection_place_addendum2_pch_and_bmi_carry() {
    let dir = scratch("wp4790-addendum2-carry");
    let run23 = |args: &[&str]| {
        let out =
            kiln_verified(&dir, &[&["-std=c++23", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };

    // 1. Test (a): decoy shapes in header/module template + consumer instantiation.
    let a_decls = "\
struct A {};
struct Q { int x; };
struct M {
  M() = default;
  template <class T, class = typename T::nope> M(T&&);
  M(A);
};
template <class T> struct SP { int v; };
template <class T> struct SP<T*> { int v; int w; };
template <class T>
void tmpl(A a) {
  M __attribute__((aligned(sizeof(Q)))) y = a;
  M __attribute__((aligned(sizeof(Q)))) z(a);
  (void)sizeof(SP<T*>[sizeof(SP<T**>)]);
  (void)alignof(SP<T*>[sizeof(Q)]);
  auto* p1 = new SP<T*>[sizeof(Q)];
  auto* p2 = new M[sizeof(Q)]{a};
  (void)y; (void)z; (void)p1; (void)p2;
}
";
    let a_main = "\
void use_a(A a) {
  M __attribute__((aligned(sizeof(Q)))) y = a;
  (void)sizeof(SP<int*>[sizeof(Q)]);
  auto* p1 = new SP<long*>[sizeof(Q)];
  auto* p2 = new M[sizeof(Q)]{a};
  tmpl<char>(a);
  (void)y; (void)p1; (void)p2;
}
";
    std::fs::write(dir.join("a.h"), format!("\n\n{a_decls}")).unwrap();
    std::fs::write(
        dir.join("a_mod.cppm"),
        format!("export module a_mod;\nexport {{\n{a_decls}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("a_text.cpp"), format!("\n{a_main}")).unwrap();
    std::fs::write(dir.join("a_imp.cpp"), format!("import a_mod;\n{a_main}")).unwrap();

    let a_text =
        run23(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "a.h", "a_text.cpp"]);
    run23(&["-x", "c++-header", "a.h", "-o", "a.pch"]);
    let a_pch = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "a.pch",
        "a_text.cpp",
    ]);
    assert!(
        a_pch.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        a_pch.stderr
    );
    assert_eq!(a_pch.stdout, a_text.stdout, "test (a) PCH must match textual include");

    run23(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "a_mod.cppm",
        "-o",
        "a_mod.pcm",
    ]);
    let a_bmi = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=a_mod=a_mod.pcm",
        "a_imp.cpp",
    ]);
    for (label, out) in [("text", &a_text.stdout), ("pch", &a_pch.stdout), ("bmi", &a_bmi.stdout)] {
        assert!(
            !out.lines().any(|l| no_cert(l).ends_with("place=unplaced")),
            "test (a) {label} has Unplaced:\n{out}"
        );
        assert!(
            !out.contains("reason=unswept:"),
            "test (a) {label} has unexpected unswept:\n{out}"
        );
        assert!(
            out.contains("key=partial:SP@") && out.contains("<char *> place=spec-entry:template@"),
            "test (a) {label} missing SP<char*> spec-entry head:\n{out}"
        );
        assert!(
            out.contains("<char **> place=spec-entry:template@"),
            "test (a) {label} missing SP<char**> spec-entry head:\n{out}"
        );
        assert!(
            out.contains("key=partial:SP@") && out.contains("<int *> place=written:template@"),
            "test (a) {label} missing SP<int*> written head:\n{out}"
        );
        assert!(
            out.contains("key=partial:SP@") && out.contains("<long *> place=written:template@"),
            "test (a) {label} missing SP<long*> written head:\n{out}"
        );
    }

    // 2. Test (d): key touched at keyed + unswept site carries `reason=unswept:type-head`
    //    identically across textual include, PCH, and BMI.
    let d_decls = "\
template <class T> struct Check { using type = int; int x; };
template <class T> struct Check<T*> { using type = long; int x; int y; };
struct FuncRef {
  template <class F, class = typename Check<F*>::type>
  FuncRef(const F&);
};
void take_ref(FuncRef);
struct Tag {};
inline void keyed_site(Tag t) { take_ref(t); }
struct UnsweptSite {
  alignas(Check<Tag*>) unsigned char buf[sizeof(Check<Tag*>)];
};
";
    let d_empty = "inline int d_use() { return 0; }\n";
    std::fs::write(dir.join("d.h"), d_decls).unwrap();
    std::fs::write(dir.join("d_empty.cpp"), d_empty).unwrap();
    std::fs::write(
        dir.join("d_mod.cppm"),
        format!("export module d_mod;\nexport {{\n{d_decls}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("d_imp.cpp"), format!("import d_mod;\n{d_empty}")).unwrap();

    let d_text =
        run23(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "d.h", "d_empty.cpp"]);
    run23(&["-x", "c++-header", "d.h", "-o", "d.pch"]);
    let d_pch = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "d.pch",
        "d_empty.cpp",
    ]);
    assert!(
        d_pch.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        d_pch.stderr
    );
    assert_eq!(d_pch.stdout, d_text.stdout, "test (d) PCH must match textual include");
    assert!(
        d_pch.stdout.contains("place=unplaced reason=unswept:type-head"),
        "test (d) PCH must carry `reason=unswept:type-head`:\n{}",
        d_pch.stdout
    );

    run23(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "d_mod.cppm",
        "-o",
        "d_mod.pcm",
    ]);
    let d_bmi = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=d_mod=d_mod.pcm",
        "d_imp.cpp",
    ]);
    assert!(
        d_bmi.stdout.contains("place=unplaced reason=unswept:type-head"),
        "test (d) BMI must carry `reason=unswept:type-head`:\n{}",
        d_bmi.stdout
    );

    // 3. `UnrecordedSelection` carriage across PCH & BMI:
    //    `__is_constructible(M, A&)` carries `reason=unrecorded-selection`, while
    //    `M x(b);` (`SelectedCtor`) and `function_ref` call + conversion stay unflagged.
    let ur_decls = "\
struct A {};
struct B {};
struct M {
  template <class T, class = typename T::nope> M(T&&);
  M(A);
  M(B);
};
static_assert(__is_constructible(M, A&));
inline void make_m(B b) { M x(b); (void)x; }
template <class T> struct FFail {};
struct FRef {
  template <class F, class = typename FFail<F>::type> FRef(F&&);
  template <class F> FRef(const F&);
};
struct Fn { void operator()() const; };
void take_fref(FRef);
inline void call_fref(Fn f) { take_fref(f); }
";
    let ur_empty = "inline int ur_use() { return 0; }\n";
    std::fs::write(dir.join("ur.h"), ur_decls).unwrap();
    std::fs::write(dir.join("ur_empty.cpp"), ur_empty).unwrap();
    std::fs::write(
        dir.join("ur_mod.cppm"),
        format!("export module ur_mod;\nexport {{\n{ur_decls}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("ur_imp.cpp"), format!("import ur_mod;\n{ur_empty}")).unwrap();

    let ur_text =
        run23(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "ur.h", "ur_empty.cpp"]);
    run23(&["-x", "c++-header", "ur.h", "-o", "ur.pch"]);
    let ur_pch = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "ur.pch",
        "ur_empty.cpp",
    ]);
    assert!(
        ur_pch.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        ur_pch.stderr
    );
    assert_eq!(ur_pch.stdout, ur_text.stdout, "UnrecordedSelection PCH must match textual include");

    run23(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "ur_mod.cppm",
        "-o",
        "ur_mod.pcm",
    ]);
    let ur_bmi = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=ur_mod=ur_mod.pcm",
        "ur_imp.cpp",
    ]);
    for (label, out) in
        [("text", &ur_text.stdout), ("pch", &ur_pch.stdout), ("bmi", &ur_bmi.stdout)]
    {
        assert!(
            out.lines().any(|l| {
                l.contains("key=deduce:M::M(")
                    && l.contains("<A &>")
                    && l.contains("place=unplaced reason=unrecorded-selection")
            }),
            "UnrecordedSelection {label}: __is_constructible(M, A&) must carry reason=unrecorded-selection:\n{out}"
        );
        assert!(
            !out.lines().any(|l| {
                l.contains("key=deduce:M::M(")
                    && l.contains("<B &>")
                    && l.contains("place=unplaced")
            }) && out.lines().any(|l| l.contains("selected-ctor -> M::M@")),
            "SelectedCtor {label}: M x(b) must record selected-ctor and stay unflagged:\n{out}"
        );
        assert!(
            !out.lines()
                .any(|l| { l.contains("key=deduce:FRef::FRef(") && l.contains("place=unplaced") }),
            "UnrecordedSelection {label}: FRef call+conversion must stay unflagged:\n{out}"
        );
    }
}

/// A `decltype(m)` NSDMI using `<any>` (`struct S { std::any m; decltype(m) n = m; };`)
/// must refuse with `unswept:type-head` instead of falling through to `Unplaced`,
/// passing `KILN_VERIFY_WRITTEN_REFS=1` with zero misheaded links.
#[test]
fn selection_place_decltype_std_any_nsdmi_verified() {
    let dir = scratch("wp4790-decltype-any-nsdmi");
    let src = "\
#include <any>
struct S {
  std::any m;
  decltype(m) n = m;
};
S make_s() { return S{}; }
";
    std::fs::write(dir.join("any_nsdmi.cpp"), src).unwrap();
    let out = kiln_verified(
        &dir,
        &[
            "-std=c++23",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "any_nsdmi.cpp",
        ],
    );
    assert_eq!(out.code, 0, "stderr:\n{}", out.stderr);
    assert!(
        !out.stdout.lines().any(|l| no_cert(l).ends_with("place=unplaced")),
        "decltype(m) n = m must have zero Unplaced keys:\n{}",
        out.stdout
    );
    assert!(
        !out.stderr.contains("misheaded link"),
        "decltype(m) n = m must have zero misheaded links:\n{}",
        out.stderr
    );
}

/// Instantiated explicit destructor calls carried through a PCH and a BMI:
/// the class completion repeat of a destructor chosen at instantiation (a
/// non-dependent `p->~SP<X>()`, a late `p->~SP()` / `r.~SP()` /
/// `p->T::~SP()`, a dependent first type-name, a member of a class template,
/// a late `p->~ZZ<X>()`) links at the destroyed type's row in the
/// specialization, and `~decltype(...)` refuses with `unswept:type-head`,
/// identically after textual include, PCH restore and BMI import.
#[test]
#[allow(clippy::too_many_lines, reason = "one expected place list per key, three carriers")]
fn selection_place_member_destructor_pch_and_bmi_carry() {
    let dir = scratch("wp4790-member-dtor-carry");
    let run23 = |args: &[&str]| {
        let out =
            kiln_verified(&dir, &[&["-std=c++23", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };
    let decls = "\
template <class T> struct SP { int a; };
template <class T> struct SP<T*> { int a; int b; };
template <class X> X make();
template <class T> struct W { using type = T; };
struct T1 {}; struct T2 {}; struct T3 {}; struct T4 {}; struct T5 {}; struct T6 {};
struct T7 {}; struct T8 {}; struct T9 {}; struct T10 {};
template <class U> void nd_tid(SP<T1*>* p) { p->~SP<T1*>(); }
template <class T> void late_ptr(SP<T*>* p) { p->~SP(); }
template <class T> void late_ref(SP<T*>& r) { r.~SP(); }
template <class T> void deduced_qual(T* p) { p->T::~SP(); }
template <class T> void first_nd(SP<T6*>* p) { p->T::~SP(); }
template <class T> void first_dep(SP<T*>* p) { p->W<SP<T*>>::type::~type(); }
template <class T> struct Mem { void f(SP<T*>* p) { p->~SP(); } };
template <class T> void dep_dtype(SP<T*>* p) { p->~decltype(make<SP<T*>>())(); }
template <class T> void late_tid(T* p) { p->~ZZ<T10*>(); }
template <class T> struct ZZ { int a; };
template <class T> struct ZZ<T*> { int a; int b; };
";
    let main = "\
void use_1(SP<T1*>* p) { nd_tid<int>(p); }
void use_2(SP<T2*>* p) { late_ptr<T2>(p); }
template void late_ref<T3>(SP<T3*>&);
void use_4(SP<T4*>* p) { deduced_qual(p); }
template void first_nd<SP<T6*>>(SP<T6*>*);
template void first_dep<T5>(SP<T5*>*);
void use_7(SP<T7*>* p) { Mem<T7>().f(p); }
template void dep_dtype<T8>(SP<T8*>*);
void use_10(ZZ<T10*>* p) { late_tid(p); }
";
    // `d.h` and `d_mod.cppm` both put `decls` at line 3, the consumers put
    // `main` at line 2.
    std::fs::write(dir.join("d.h"), format!("\n\n{decls}")).unwrap();
    std::fs::write(dir.join("d_mod.cppm"), format!("export module d_mod;\nexport {{\n{decls}}}\n"))
        .unwrap();
    std::fs::write(dir.join("d_text.cpp"), format!("\n{main}")).unwrap();
    std::fs::write(dir.join("d_imp.cpp"), format!("import d_mod;\n{main}")).unwrap();

    let text =
        run23(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "d.h", "d_text.cpp"]);
    run23(&["-x", "c++-header", "d.h", "-o", "d.pch"]);
    let pch = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "d.pch",
        "d_text.cpp",
    ]);
    assert!(pch.stderr.contains("snapshot-timing: note: matches; restoring it"), "{}", pch.stderr);
    assert_eq!(pch.stdout, text.stdout, "PCH must match textual include");
    run23(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "d_mod.cppm",
        "-o",
        "d_mod.pcm",
    ]);
    let bmi = run23(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=d_mod=d_mod.pcm",
        "d_imp.cpp",
    ]);

    // `line:col` in the declaring file of `needle` on `decls` line `line`.
    let at = |line: u32, needle: &str| -> String {
        let text = decls.lines().nth((line - 1) as usize).expect("decls line");
        let idx = text.find(needle).unwrap_or_else(|| panic!("missing `{needle}` on line {line}"));
        format!("{}:{}", line + 2, idx + 1)
    };
    // `line:col` of the name after `~` in `dtor` on `decls` line `line`.
    let dtor_at = |line: u32, dtor: &str| -> String {
        let text = decls.lines().nth((line - 1) as usize).expect("decls line");
        let idx = text.find(dtor).unwrap_or_else(|| panic!("missing `{dtor}` on line {line}"));
        format!("{}:{}", line + 2, idx + 2)
    };
    let call = |line: u32, callee: &str| -> String {
        let text = main.lines().nth((line - 1) as usize).expect("main line");
        let idx = text.find(callee).unwrap_or_else(|| panic!("missing `{callee}` on line {line}"));
        format!("written:expr@{}:{}", line + 1, idx + 1)
    };
    let unrecorded = "unplaced reason=unrecorded-selection".to_owned();
    for (label, out, f) in [
        ("text", &text.stdout, "d.h"),
        ("pch", &pch.stdout, "d.h"),
        ("bmi", &bmi.stdout, "d_mod.cppm"),
    ] {
        assert!(
            !out.lines().any(|l| no_cert(l).ends_with("place=unplaced")),
            "{label}: no destructor key may be Unplaced:\n{out}"
        );
        let spec = |role: &str, line: u32, dtor: &str, in_spec: &str, name: &str| -> String {
            format!("{role}@{f}:{} in={in_spec}@{f}:{}", dtor_at(line, dtor), at(line, name))
        };
        let places_for = |tmpl: &str, arg: &str| -> Vec<String> {
            out.lines()
                .filter_map(|l| {
                    let rest = l.strip_prefix("keys  key=partial:")?.strip_prefix(tmpl)?;
                    let (k, p) = rest.split_once(" place=")?;
                    k.ends_with(arg).then(|| p.to_owned())
                })
                .collect()
        };
        let cases = vec![
            (
                "SP@",
                "<T1 *>",
                vec![
                    spec("spec-entry:member", 7, "~SP", "nd_tid<int>", "nd_tid("),
                    format!("written:member@{f}:{}", dtor_at(7, "~SP")),
                ],
            ),
            (
                "SP@",
                "<T2 *>",
                vec![
                    spec("spec-entry:type", 8, "~SP", "late_ptr<T2>", "late_ptr("),
                    call(2, "late_ptr<"),
                ],
            ),
            (
                "SP@",
                "<T3 *>",
                vec![
                    spec("spec-entry:type", 9, "~SP", "late_ref<T3>", "late_ref("),
                    unrecorded.clone(),
                ],
            ),
            (
                "SP@",
                "<T4 *>",
                vec![
                    spec("spec-entry:type", 10, "~SP", "deduced_qual<SP<T4 *>>", "deduced_qual("),
                    call(4, "deduced_qual("),
                ],
            ),
            (
                "SP@",
                "<T5 *>",
                vec![
                    spec("spec:type", 12, "~type", "first_dep<T5>", "first_dep("),
                    unrecorded.clone(),
                ],
            ),
            (
                "SP@",
                "<T6 *>",
                vec![
                    spec("spec-entry:type", 11, "~SP", "first_nd<SP<T6 *>>", "first_nd("),
                    format!("written:type@{f}:{}", dtor_at(11, "~SP")),
                    unrecorded.clone(),
                ],
            ),
            (
                "SP@",
                "<T7 *>",
                vec![spec("spec-entry:type", 13, "~SP", "Mem<T7>::f", "f(SP"), unrecorded.clone()],
            ),
            ("SP@", "<T8 *>", vec!["unplaced reason=unswept:type-head".to_owned()]),
            (
                "ZZ@",
                "<T10 *>",
                vec![
                    spec("spec-entry:type", 15, "~ZZ", "late_tid<ZZ<T10 *>>", "late_tid("),
                    call(9, "late_tid("),
                ],
            ),
        ];
        for (tmpl, arg, want) in cases {
            let got = places_for(tmpl, arg);
            assert_eq!(got, want, "{label}: {tmpl}{arg} places mismatch:\n{out}");
        }
    }
}

/// WP-5006: BMI image carry and replay parity when an imported class template's
/// NTTP type is an alias template from the module (`alias:B<int>` whose row
/// references an implicitly instantiated member typedef `Q<int>::type` not
/// otherwise referenced by declarations in the module). Verifies every consumer
/// instantiation order under `KILN_VERIFY_WRITTEN_REFS=1`, plus the non-root
/// specialization-member case (`K<Q<T>::ok>::type`).
#[test]
fn wp5006_bmi_nttp_type_alias_key_parity_and_orders() {
    let dir = scratch("wp5006-bmi-nttp-alias");
    let mod_src = "\
export module me;
export {
  template<class T> struct Q { using type = int; static constexpr bool ok = true; };
  template<class T> using B = typename Q<T>::type;
  template<class T, B<T> V = 0> struct N {};
  template<class T, class = N<T>> struct H6 {};
  inline H6<int> a6;
}
";
    std::fs::write(dir.join("me.cppm"), mod_src).unwrap();
    let built = kiln_verified(
        &dir,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "me.cppm",
            "-o",
            "me.pcm",
        ],
    );
    assert_eq!(built.code, 0, "precompile failed:\n{}", built.stderr);
    assert!(
        built.stderr.contains("with a declaration image of"),
        "expected kind-2 declaration image:\n{}",
        built.stderr
    );

    let cases = [
        ("empty", "import me;\n", false),
        ("int_only", "import me;\nH6<int> c;\n", false),
        ("long_only", "import me;\nH6<long> b;\n", true),
        ("int_then_long", "import me;\nH6<int> c;\nH6<long> b;\n", true),
        ("long_then_int", "import me;\nH6<long> b;\nH6<int> c;\n", true),
    ];
    for (name, user_src, has_long) in cases {
        let user_file = format!("use_{name}.cpp");
        std::fs::write(dir.join(&user_file), user_src).unwrap();
        let via_image = kiln_verified(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-written-ref-keys",
                "-fkiln-bmi-image",
                "-fkiln-dump-written-refs",
                "-fsyntax-only",
                "-fmodule-file=me=me.pcm",
                &user_file,
            ],
        );
        assert_eq!(via_image.code, 0, "{name} (image):\n{}", via_image.stderr);
        let via_replay = kiln_verified(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-fsyntax-only",
                "-fmodule-file=me=me.pcm",
                &user_file,
            ],
        );
        assert_eq!(via_replay.code, 0, "{name} (replay):\n{}", via_replay.stderr);
        assert_eq!(via_image.stdout, via_replay.stdout, "{name}: BMI image vs replay parity");
        assert!(
            !via_image.stdout.contains("unrecorded"),
            "{name}: unexpected unrecorded gap:\n{}",
            via_image.stdout
        );
        for needle in [
            "key=alias:B@me.cppm:4:27<int> rows=1 unaccounted=0",
            "key=nttp-type:N@me.cppm:5:40<int>#1 rows=0 unaccounted=0",
            "key=default:H6@me.cppm:6:42<int>#1 rows=0 unaccounted=0",
        ] {
            assert!(
                via_image.stdout.contains(needle),
                "{name}: missing {needle:?} in:\n{}",
                via_image.stdout
            );
        }
        if has_long {
            for needle in [
                "key=alias:B@me.cppm:4:27<long> rows=1 unaccounted=0",
                "key=nttp-type:N@me.cppm:5:40<long>#1 rows=0 unaccounted=0",
                "key=default:H6@me.cppm:6:42<long>#1 rows=0 unaccounted=0",
            ] {
                assert!(
                    via_image.stdout.contains(needle),
                    "{name}: missing {needle:?} in:\n{}",
                    via_image.stdout
                );
            }
        }
    }
}

/// WP-5006: multi-hop specialization members (`Q<int>::inner` and
/// `K<int>::type`) referenced only by an alias substitution key carry cleanly
/// in a BMI declaration image with zero keys left out and exact replay parity.
#[test]
fn wp5006_bmi_nttp_type_alias_multi_hop_member_parity() {
    let dir = scratch("wp5006-bmi-nttp-alias-multihop");
    let non_root_mod = "\
export module me_nonroot;
export {
  template<class T> struct Q { using inner = int; };
  template<class T> struct K { using type = int; };
  template<class T> using B = typename K<typename Q<T>::inner>::type;
  template<class T, B<T> V = 0> struct N {};
  template<class T, class = N<T>> struct H6 {};
  inline H6<int> a6;
}
";
    std::fs::write(dir.join("me_nonroot.cppm"), non_root_mod).unwrap();
    std::fs::write(dir.join("use_nonroot.cpp"), "import me_nonroot;\nH6<int> c;\nH6<long> b;\n")
        .unwrap();
    let nr_built = kiln_verified(
        &dir,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "me_nonroot.cppm",
            "-o",
            "me_nonroot.pcm",
        ],
    );
    assert_eq!(nr_built.code, 0, "nonroot precompile:\n{}", nr_built.stderr);
    assert!(
        nr_built.stderr.contains("with a declaration image of"),
        "expected kind-2 declaration image for nonroot:\n{}",
        nr_built.stderr
    );
    let nr_img = kiln_verified(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fsyntax-only",
            "-fmodule-file=me_nonroot=me_nonroot.pcm",
            "use_nonroot.cpp",
        ],
    );
    let nr_rep = kiln_verified(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fsyntax-only",
            "-fmodule-file=me_nonroot=me_nonroot.pcm",
            "use_nonroot.cpp",
        ],
    );
    assert_eq!(nr_img.code, 0, "nonroot image:\n{}", nr_img.stderr);
    assert_eq!(nr_rep.code, 0, "nonroot replay:\n{}", nr_rep.stderr);
    assert_eq!(nr_img.stdout, nr_rep.stdout, "nonroot BMI image vs replay parity");
    assert!(!nr_img.stdout.contains("unrecorded"), "unexpected gap:\n{}", nr_img.stdout);
}

/// WP-5006: `alias_cache` entries populated while building a keys-off BMI
/// declaration image (`image_builds > 0`) are evicted after import so a keyed
/// consumer's use re-creates the `Alias` key cleanly under
/// `KILN_VERIFY_WRITTEN_REFS=1`.
#[test]
fn wp5006_bmi_keys_off_alias_recreates_key_after_image_build() {
    let dir = scratch("wp5006-bmi-nokeys-alias");
    let mod_nokeys = "\
export module me_nk;
export {
  template<class T> struct Q { using type = int; static constexpr bool ok = true; };
  template<class T> using B = typename Q<T>::type;
  template<class T, B<T> V = 0> struct N {};
  template<class T, class = N<T>> struct H6 {};
  inline H6<int> a6;
}
";
    std::fs::write(dir.join("me_nk.cppm"), mod_nokeys).unwrap();
    let built_nk = kiln(
        &dir,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "me_nk.cppm",
            "-o",
            "me_nk.pcm",
        ],
    );
    assert_eq!(built_nk.code, 0, "{}", built_nk.stderr);
    assert!(built_nk.stderr.contains("with a declaration image of"), "{}", built_nk.stderr);
    for (name, user_src) in [
        ("int_then_long", "import me_nk;\nH6<int> c;\nH6<long> b;\n"),
        ("long_then_int", "import me_nk;\nH6<long> b;\nH6<int> c;\n"),
    ] {
        let f = format!("use_nk_{name}.cpp");
        std::fs::write(dir.join(&f), user_src).unwrap();
        let out = kiln_verified(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-written-ref-keys",
                "-fkiln-bmi-image",
                "-fkiln-dump-written-refs",
                "-fsyntax-only",
                "-fmodule-file=me_nk=me_nk.pcm",
                &f,
            ],
        );
        assert_eq!(out.code, 0, "nokeys {name}:\n{}", out.stderr);
        assert!(
            out.stdout.contains("key=alias:B@me_nk.cppm:4:27<int> rows=0 unaccounted=?"),
            "nokeys {name}: missing re-created alias:B<int>:\n{}",
            out.stdout
        );
        assert!(
            out.stdout.contains("key=alias:B@me_nk.cppm:4:27<int> root[0]=typename Q<int>::type"),
            "nokeys {name}: missing re-created alias:B<int> root:\n{}",
            out.stdout
        );
        assert!(
            out.stdout.contains("key=alias:B@me_nk.cppm:4:27<long> rows=0 unaccounted=?"),
            "nokeys {name}: missing alias:B<long>:\n{}",
            out.stdout
        );
    }
}

/// WP-5006: when a specialization member (such as a bit-field class) prevents
/// carrying `alias:B<int>` in a BMI declaration image, evicting the
/// `image_builds` `alias_cache` entry lets the consumer re-create `alias:B<int>`
/// and `nttp-type:N<int>#1` with `unaccounted=0` under
/// `KILN_VERIFY_WRITTEN_REFS=1`.
#[test]
fn wp5006_bmi_omitted_bitfield_alias_recreates_key_after_image_build() {
    let dir = scratch("wp5006-bmi-bitfield-alias");
    let mod_bf = "\
export module me_bf;
export {
  template<class T> struct Q { int x : 1; using type = int; };
  template<class T> using B = typename Q<T>::type;
  template<class T, B<T> V = 0> struct N {};
  template<class T, class = N<T>> struct H6 {};
  inline H6<int> a6;
}
";
    std::fs::write(dir.join("me_bf.cppm"), mod_bf).unwrap();
    let built_bf = kiln_verified(
        &dir,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "me_bf.cppm",
            "-o",
            "me_bf.pcm",
        ],
    );
    assert_eq!(built_bf.code, 0, "{}", built_bf.stderr);
    assert!(built_bf.stderr.contains("with a declaration image of"), "{}", built_bf.stderr);
    std::fs::write(dir.join("use_bf.cpp"), "import me_bf;\nH6<int> c;\nH6<long> b;\n").unwrap();
    let out_bf = kiln_verified(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fsyntax-only",
            "-fmodule-file=me_bf=me_bf.pcm",
            "use_bf.cpp",
        ],
    );
    assert_eq!(out_bf.code, 0, "bitfield omitted alias:\n{}", out_bf.stderr);
    for needle in [
        "key=alias:B@me_bf.cppm:4:27<int> rows=1 unaccounted=0",
        "key=nttp-type:N@me_bf.cppm:5:40<int>#1 rows=0 unaccounted=0",
        "key=alias:B@me_bf.cppm:4:27<long> rows=1 unaccounted=0",
        "key=nttp-type:N@me_bf.cppm:5:40<long>#1 rows=0 unaccounted=0",
    ] {
        assert!(
            out_bf.stdout.contains(needle),
            "bitfield case missing {needle:?} in:\n{}",
            out_bf.stdout
        );
    }
}

/// WP-5006: PCH snapshot carry of the same alias-template NTTP-type shape
/// matches textual `-include` across consumer instantiation orders under
/// `KILN_VERIFY_WRITTEN_REFS=1`.
#[test]
fn wp5006_pch_nttp_type_alias_key_parity() {
    let dir = scratch("wp5006-pch-nttp-alias");
    let hdr = "\
template<class T> struct Q { using type = int; static constexpr bool ok = true; };
template<class T> using B = typename Q<T>::type;
template<class T, B<T> V = 0> struct N {};
template<class T, class = N<T>> struct H6 {};
inline H6<int> a6;
";
    std::fs::write(dir.join("me.hpp"), hdr).unwrap();
    let built = kiln_verified(
        &dir,
        &["-std=c++20", "-x", "c++-header", "-fkiln-written-ref-keys", "me.hpp", "-o", "me.pch"],
    );
    assert_eq!(built.code, 0, "{}", built.stderr);

    for (name, user_src) in [
        ("long_only", "H6<long> b;\n"),
        ("int_then_long", "H6<int> c;\nH6<long> b;\n"),
        ("long_then_int", "H6<long> b;\nH6<int> c;\n"),
    ] {
        let f = format!("use_{name}.cpp");
        std::fs::write(dir.join(&f), user_src).unwrap();
        let via_pch = kiln_verified(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "me.pch",
                &f,
            ],
        );
        assert_eq!(via_pch.code, 0, "pch {name}:\n{}", via_pch.stderr);
        let via_direct = kiln_verified(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-include",
                "me.hpp",
                &f,
            ],
        );
        assert_eq!(via_direct.code, 0, "direct {name}:\n{}", via_direct.stderr);
        assert_eq!(via_pch.stdout, via_direct.stdout, "pch vs direct parity ({name})");
    }
}

/// WP-4998: BMI declaration images reconcile carried substitution-key
/// delegations across all `SubstKind`s and outcomes (`DELEG_LINKED`,
/// `IMAGE_VERSION` 197):
/// 1. When a `Substituted` target key (e.g. `alias:A<int>`) is left out of a
///    module's declaration image and never re-committed in the importer, the
///    caller's `unaccounted` count reflects `+1` (`KILN_VERIFY_WRITTEN_REFS=1`
///    agrees with the recomputed count).
/// 2. When the importer subsequently re-commits that target key, the waiting
///    caller reverses its `+1` charge back to `0` (`KILN_VERIFY_WRITTEN_REFS=1`
///    agrees in both consumer orders).
/// 3. A module whose keys delegate to an accounted `Satisfaction` key writes
///    its declaration image cleanly (`as kind 2`, never failing `keys_ok` or
///    falling back to replay) and verifies on import.
/// 4. Delegations across `Satisfaction`, `Alias`, `DefaultArg`, `PartialMatch`,
///    `NttpType`, and `Deduction` survive kind-2 BMI import cleanly under
///    `KILN_VERIFY_WRITTEN_REFS=1`.
#[test]
#[allow(clippy::too_many_lines, reason = "end-to-end BMI delegation reconciliation suite")]
fn bmi_delegation_account_reconciles_and_reverses_on_commit() {
    let kiln_verified = |dir: &Path, args: &[&str]| -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(dir)
            .env("KILN_SNAP_TIMING", "1")
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr,
        }
    };

    // Repro 1 & Repro 2: `H<int>#1` delegates to `alias:A<int>`, which is left
    // out of `m4.pcm`. Verify both consumer orders (never re-committed vs
    // re-committed by `H<int> a;`).
    let d4 = scratch("wp4998-m4");
    std::fs::write(
        d4.join("m4.cppm"),
        "\
export module m4;
export {
  template<class T> concept C = sizeof(T) > 0;
  template<C T> struct Q { using type = int; };
  template<class T> using A = typename Q<T>::type;
  template<class T, class = A<T>> struct H {};
  inline H<int> h2;
}
",
    )
    .unwrap();
    std::fs::write(d4.join("m4_use.cpp"), "import m4;\nH<long> b;\n").unwrap();
    std::fs::write(d4.join("m4_use2.cpp"), "import m4;\nH<int> a; H<long> b;\n").unwrap();

    let made4 = kiln_verified(
        &d4,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "m4.cppm",
            "-o",
            "m4.pcm",
        ],
    );
    assert_eq!(made4.code, 0, "m4 precompile failed:\n{}", made4.stderr);
    assert!(made4.stderr.contains("as kind 2"), "expected kind-2 BMI for m4:\n{}", made4.stderr);

    // Repro 1: `alias:A<int>` never re-committed in importer.
    let use1 = kiln_verified(
        &d4,
        &[
            "-std=c++20",
            "-v",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-bmi-image",
            "-fmodule-file=m4=m4.pcm",
            "m4_use.cpp",
        ],
    );
    assert_eq!(use1.code, 0, "m4_use failed:\n{}", use1.stderr);
    assert!(
        use1.stderr.contains("imported 'm4' from its declaration image"),
        "expected declaration image import for m4_use:\n{}",
        use1.stderr
    );
    // With WP-5006 the image carries `alias:A<int>` itself, so the key left
    // out of `m4.pcm` is the alias's own `sat:Q<int>` delegation: the +1
    // charge lands one level down, on `alias:A<int>`, and `default:H<int>`
    // (whose delegation to the carried alias is linked) charges nothing.
    assert!(
        use1.stdout
            .lines()
            .any(|l| l.contains("alias:A") && l.contains("<int>") && l.contains("unaccounted=1")),
        "expected alias:A<int> to charge +1 for its left-out sat:Q<int> delegation:\n{}",
        use1.stdout
    );
    assert!(
        use1.stdout.lines().any(|l| l.contains("alias:A")
            && l.contains("<int>")
            && l.contains("unaccounted-delegation=sat:Q")),
        "expected alias:A<int>'s unlinked delegation to be sat:Q<int>:\n{}",
        use1.stdout
    );
    assert!(
        use1.stdout
            .lines()
            .any(|l| l.contains("default:H") && l.contains("<int>") && l.contains("unaccounted=0")),
        "expected H<int> default key to charge nothing once alias:A<int> is carried:\n{}",
        use1.stdout
    );

    // Repro 2: `H<int> a;` commits `sat:Q<int>` in the importer -> reverses
    // `alias:A<int>`'s +1 back to 0 (with WP-5006 the alias key is carried,
    // so the reversed charge is the alias's, not `default:H<int>`'s).
    let use2 = kiln_verified(
        &d4,
        &[
            "-std=c++20",
            "-v",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-bmi-image",
            "-fmodule-file=m4=m4.pcm",
            "m4_use2.cpp",
        ],
    );
    assert_eq!(use2.code, 0, "m4_use2 failed:\n{}", use2.stderr);
    assert!(
        use2.stderr.contains("imported 'm4' from its declaration image"),
        "expected declaration image import for m4_use2:\n{}",
        use2.stderr
    );
    assert!(
        use2.stdout
            .lines()
            .any(|l| l.contains("default:H") && l.contains("<int>") && l.contains("unaccounted=0")),
        "expected H<int> default key to reverse to unaccounted=0 once alias:A<int> commits:\n{}",
        use2.stdout
    );
    assert!(
        use2.stdout
            .lines()
            .any(|l| l.contains("alias:A") && l.contains("<int>") && l.contains("unaccounted=0")),
        "expected alias:A<int> to reverse to unaccounted=0 once sat:Q<int> commits:\n{}",
        use2.stdout
    );

    // Repro 3: module whose keys delegate to an accounted `Satisfaction` key
    // writes a kind-2 BMI declaration image cleanly (never fails `keys_ok` or
    // falls back to replay).
    let d2 = scratch("wp4998-m2");
    std::fs::write(
        d2.join("m2.cppm"),
        "\
export module m2;
export {
  template<class T> concept C = sizeof(T) > 0;
  template<C T> using A = T;
  template<class T, class = A<T>> struct H {};
  inline H<int> h2;
}
",
    )
    .unwrap();
    std::fs::write(d2.join("m2_use.cpp"), "import m2;\nH<long> b;\n").unwrap();

    let made2 = kiln_verified(
        &d2,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "m2.cppm",
            "-o",
            "m2.pcm",
        ],
    );
    assert_eq!(made2.code, 0, "m2 precompile failed:\n{}", made2.stderr);
    assert!(
        made2.stderr.contains("as kind 2"),
        "expected kind-2 BMI for m2 (Satisfaction delegation must pass keys_ok):\n{}",
        made2.stderr
    );

    let use_m2 = kiln_verified(
        &d2,
        &[
            "-std=c++20",
            "-v",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-bmi-image",
            "-fmodule-file=m2=m2.pcm",
            "m2_use.cpp",
        ],
    );
    assert_eq!(use_m2.code, 0, "m2_use failed:\n{}", use_m2.stderr);
    assert!(
        use_m2.stderr.contains("imported 'm2' from its declaration image"),
        "expected declaration image import for m2_use:\n{}",
        use_m2.stderr
    );

    // Multi-kind BMI round-trip exercising `Satisfaction`, `Alias`,
    // `DefaultArg`, `PartialMatch`, `NttpType`, and `Deduction` delegations.
    let dall = scratch("wp4998-all-kinds");
    std::fs::write(
        dall.join("all_kinds.cppm"),
        "\
export module all_kinds;
export {
  template<class T> concept NonZero = sizeof(T) > 0;
  template<class T> struct Wrap { using type = T; };
  template<NonZero T> using AliasT = typename Wrap<T>::type;
  template<class T, class U = AliasT<T>> struct Holder {};
  template<class T> struct Match { static constexpr int v = 1; };
  template<class T> struct Match<T*> { using elem = AliasT<T>; static constexpr int v = 2; };
  template<class T, typename Wrap<T>::type V = 0> struct WithNttp { static constexpr auto v = V; };
  template<class T> AliasT<T> deduce_fn(T, typename T::missing* = nullptr);
  template<class T> int deduce_fn(T, ...) { return 0; }
  inline Holder<int> h_int;
  inline Match<int*> m_ptr;
  inline WithNttp<int> wn_int;
  inline int d_int = deduce_fn(1);
}
",
    )
    .unwrap();
    std::fs::write(
        dall.join("use_all.cpp"),
        "\
import all_kinds;
Holder<int> h1;
Holder<long> h2;
Match<long*> m2;
WithNttp<long> wn2;
int d2 = deduce_fn(2L);
",
    )
    .unwrap();
    let made_all = kiln_verified(
        &dall,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "all_kinds.cppm",
            "-o",
            "all_kinds.pcm",
        ],
    );
    assert_eq!(made_all.code, 0, "all_kinds precompile failed:\n{}", made_all.stderr);
    assert!(
        made_all.stderr.contains("as kind 2"),
        "expected kind-2 BMI for all_kinds:\n{}",
        made_all.stderr
    );
    let use_all = kiln_verified(
        &dall,
        &[
            "-std=c++20",
            "-v",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-bmi-image",
            "-fmodule-file=all_kinds=all_kinds.pcm",
            "use_all.cpp",
        ],
    );
    assert_eq!(use_all.code, 0, "use_all failed:\n{}", use_all.stderr);
    assert!(
        use_all.stderr.contains("imported 'all_kinds' from its declaration image"),
        "expected declaration image import for use_all:\n{}",
        use_all.stderr
    );
}

/// WP-4987 (spec/ast.md §18.9.3, §18.10.1, §18.10.2): the attempt events an
/// instantiation gave its caller are carried, so a deduction that reuses an
/// instantiation made before the snapshot records the same delegations
/// through the PCH as with the prefix as `-include`: at every top-level
/// split of the corpus case, and for a class instantiated by a header
/// function and reused by the main file's repeat (`opt`) and by a new
/// deduction (`box`), also through a module image.
#[test]
#[allow(clippy::too_many_lines, reason = "every split, then the header and module shapes")]
fn failed_deduction_reuse_carries_caller_events() {
    let dir = scratch("wp4987-reuse-carry");
    let src = std::fs::read_to_string(corpus().join("failed-deduction-reused-instantiation.cpp"))
        .unwrap();
    let fl = flags(&src);
    let fl: Vec<&str> = fl.iter().map(String::as_str).collect();
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
    let lines: Vec<&str> = src.lines().collect();
    let splits = split_points(&src);
    assert!(splits.len() >= 10, "only {} splits", splits.len());
    let mut failures = String::new();
    for &k in &splits {
        let mut prefix = lines[..k].join("\n");
        prefix.push('\n');
        let mut rest = "\n".repeat(k);
        rest.push_str(&lines[k..].join("\n"));
        rest.push('\n');
        let (h, main, pch) = (format!("s{k}.h"), format!("s{k}.cpp"), format!("s{k}.pch"));
        std::fs::write(dir.join(&h), prefix).unwrap();
        std::fs::write(dir.join(&main), rest).unwrap();
        let plain = kiln(&dir, &[&fl[..], &dump, &["-include", &h, &main]].concat());
        let made = kiln(
            &dir,
            &[&fl[..], &["-fkiln-written-refs", "-x", "c++-header", &h, "-o", &pch]].concat(),
        );
        let used = kiln(&dir, &[&fl[..], &dump, &["-include-pch", &pch, &main]].concat());
        if plain.code != 0 || made.code != 0 || used.code != 0 {
            let _ = writeln!(failures, "split at line {}: {}{}", k + 1, made.stderr, used.stderr);
        } else if !used.stderr.contains("snapshot-timing: restore") {
            let _ = writeln!(failures, "split at line {}: not restored", k + 1);
        } else if used.stdout != plain.stdout {
            let _ = writeln!(
                failures,
                "split at line {}: the dump through the PCH differs\n--- plain\n{}--- pch\n{}",
                k + 1,
                plain.stdout,
                used.stdout
            );
        }
        // Only `neg::probe`, whose own substitution changes, is diverged.
        let diverged = plain.stdout.lines().filter(|l| l.contains(" diverged")).collect::<Vec<_>>();
        if diverged.len() != 1 || !diverged[0].contains("key=deduce:neg::probe(") {
            let _ = writeln!(failures, "split at line {}: diverged {diverged:#?}", k + 1);
        }
    }
    assert!(failures.is_empty(), "{failures}");

    // The header instantiates `and_<is_int<const char *&>>` in `a`; the
    // main file's repeat in `b` and the new deduction in `c` reuse it.
    let mut prelude = lines
        .iter()
        .skip_while(|l| !l.starts_with("template<bool B"))
        .take_while(|l| !l.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    prelude.push('\n');
    let header = format!(
        "{prelude}struct opt {{
  opt(const char *);
  template<class U> typename enable_if<and_<is_int<U>>::value, opt &>::type operator=(U &&);
}};
inline void a(opt &r, const char *v) {{ r = v; }}
"
    );
    let main = "void b(opt &r, const char *v) { r = v; }
struct box {
  box(const char *);
  template<class U> typename enable_if<and_<is_int<U>>::value, box &>::type operator=(U &&);
};
void c(box &r, const char *v) { r = v; }
";
    std::fs::write(dir.join("h.hpp"), &header).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();
    std::fs::write(dir.join("rm.cppm"), format!("export module rm;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("imp.cpp"), format!("import rm;\n{main}")).unwrap();
    let keys = ["-fclang-compat=19", "-fkiln-written-ref-keys"];
    let run = |std: &str, args: &[&str]| {
        let out = kiln_verified(&dir, &[&[std][..], &keys, args].concat());
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };
    let text = run("-std=c++17", &[&dump[..], &["-include", "h.hpp", "m.cpp"]].concat());
    run("-std=c++17", &["-fkiln-written-refs", "-x", "c++-header", "h.hpp", "-o", "p.pch"]);
    let pch = run("-std=c++17", &[&dump[..], &["-include-pch", "p.pch", "m.cpp"]].concat());
    assert!(pch.stderr.contains("snapshot-timing: restore"), "{}", pch.stderr);
    assert_eq!(pch.stdout, text.stdout, "the dump through the PCH differs");
    let std20 = "-std=c++20";
    let image = ["-fkiln-written-refs", "-fkiln-bmi-image", "--precompile", "-x", "c++-module"];
    run(std20, &[&image[..], &["rm.cppm", "-o", "rm.pcm"]].concat());
    let bmi = run(std20, &[&dump[..], &["-fmodule-file=rm=rm.pcm", "imp.cpp"]].concat());
    for (label, out) in [("text", &text.stdout), ("pch", &pch.stdout), ("bmi", &bmi.stdout)] {
        assert!(!out.contains(" diverged"), "{label}: a key is diverged:\n{out}");
        for class in ["opt", "box"] {
            assert!(
                out.lines().any(|l| l.starts_with(&format!("keys  key=deduce:{class}::operator="))
                    && l.contains(" delegation=deduce:and_fn(int)")),
                "{label}: the `{class}::operator=` deduction lacks its delegation:\n{out}"
            );
        }
    }
}

/// spec/ast.md §18.14.1, §18.14.11 (WP-4986): `SubstKind::BaseClause` keys
/// close the accounts of real libstdc++ `<type_traits>` instantiations whose
/// bases use value-dependent template arguments (`__is_empty`, `__is_final`,
/// `__is_constructible`, `__is_trivially_copyable`, signedness/destructibility
/// helpers) and `decltype` call-deduction bases (`std::conjunction`,
/// `std::disjunction`, `std::negation`) at both clang-compat 19 and 22.
/// Since WP-5033 a base that reads a class-property or operation builtin
/// trait of a non-template class closes too; only `std::is_invocable_r`
/// (which reads more than its trait) may still charge one miss.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks the charged trait keys and every other closed account at compat 19 and 22"
)]
fn wp4986_libstdcxx_type_traits_base_clause_keys_close_accounts() {
    let dir = scratch("wp4986-libstdcxx-traits");
    let src = "\
#include <type_traits>
struct C {};
bool destructible_c = std::is_destructible<C>::value;
struct Empty {};
struct Final final {};
struct NonEmpty { int x; };
template<class T, bool = std::is_destructible<T>::value> struct HoldDtor {};
template<class T, bool = std::is_empty<T>::value> struct HoldEmpty {};
template<class T, bool = std::is_final<T>::value> struct HoldFinal {};
template<class T, bool = std::is_constructible<T, int>::value> struct HoldCtor {};
template<class T, bool = std::is_trivially_copyable<T>::value> struct HoldTriv {};
template<class T, bool = std::is_signed<T>::value> struct HoldSigned {};
template<class T, bool = std::conjunction<std::is_empty<T>, std::is_final<T>>::value> struct HoldConj {};
template<class T, bool = std::disjunction<std::is_empty<T>, std::is_final<T>>::value> struct HoldDisj {};
template<class T, bool = std::negation<std::conjunction<std::is_empty<T>, std::is_final<T>>>::value> struct HoldNotConj {};
template<class T, bool = std::is_invocable_r<int, int(*)(T), T>::value> struct HoldInvoc {};
HoldDtor<C> hd_c;
HoldDtor<int> hd;
HoldEmpty<Empty> he;
HoldFinal<Final> hf;
HoldCtor<int> hc;
HoldTriv<NonEmpty> ht;
HoldSigned<int> hs;
HoldConj<Final> hconj;
HoldDisj<Final> hdisj;
HoldNotConj<Final> hnotconj;
HoldInvoc<int> hinvoc;
";
    std::fs::write(dir.join("t.cpp"), src).unwrap();

    for (std_flag, compat) in
        [("-std=c++17", "-fclang-compat=19"), ("-std=c++20", "-fclang-compat=22")]
    {
        let o = Command::new(kilnpp())
            .args([
                std_flag,
                compat,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "t.cpp",
            ])
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&o.stdout);
        let stderr = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(0), "{std_flag} {compat} failed:\n{stderr}");
        // WP-5033 (§18.14.11): a base-clause or alias whose argument is a
        // class-property or operation builtin trait (`__is_empty`,
        // `__is_final`, `__is_trivially_copyable`, `__is_constructible`,
        // `__is_destructible`) of a non-template class is proved by its
        // holder and closes; `std::is_invocable_r` may still charge its key
        // one miss, and callers delegate to it with no miss of their own.
        // So does `std::disjunction`: the partial specialization of
        // `__disjunction_impl` that does not match leaves its own arguments
        // out (WP-5745).
        let trait_key = |l: &str| {
            l.strip_prefix("keys  key=").is_some_and(|r| {
                r.starts_with("base-clause:std::is_invocable_r@") || skipping_junction(r)
            })
        };
        for want in ["is_empty", "is_final", "is_trivially_copyable"] {
            let head = format!("keys  key=base-clause:std::{want}@");
            assert!(
                stdout
                    .lines()
                    .any(|l| l.starts_with(&head) && no_cert(l).ends_with(" unaccounted=0")),
                "{std_flag} {compat}: expected a closed std::{want} base-clause key"
            );
        }
        let bad: Vec<&str> = stdout
            .lines()
            .filter(|l| {
                let charged = l.contains("unaccounted-misses=")
                    || l.contains("unaccounted-delegation=")
                    || (l.starts_with("keys  key=")
                        && l.contains("unaccounted=")
                        && !l.contains("unaccounted=0"));
                charged
                    && !(trait_key(l)
                        && (no_cert(l).ends_with(" unaccounted=1")
                            || no_cert(l).ends_with(" unaccounted=1 failed")
                            || no_cert(l).ends_with(" unaccounted-misses=1")))
            })
            .collect();
        assert!(
            bad.is_empty(),
            "{std_flag} {compat}: unexpected unaccounted keys:\n{}\n",
            bad.join("\n")
        );
        assert!(
            stdout.lines().any(|l| l.starts_with("keys  key=base-clause:")),
            "{std_flag} {compat}: expected base-clause keys in dump"
        );
        assert!(
            stdout.lines().any(|l| {
                l.starts_with("keys  key=default:std::__is_destructible_safe@")
                    && l.contains("<C>")
                    && l.contains("unaccounted=0")
            }),
            "{std_flag} {compat}: expected accounted std::__is_destructible_safe<C> default key"
        );
    }
}

/// spec/ast.md §18.14.1, §18.14.11 (WP-4986): `SubstKind::BaseClause` keys,
/// their `RegionPart::BaseClause` spans (including forward-declared class
/// templates defined later), and their delegations round-trip cleanly through
/// both PCH snapshots and BMI declaration images for warm and cold callers.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies warm and cold BaseClause keys across PCH restore, BMI image, and BMI replay"
)]
fn wp4986_base_clause_keys_round_trip_pch_and_bmi() {
    let dir = scratch("wp4986-base-clause-carry");
    let pch_header = "\
template<bool B> struct BoolB { static constexpr bool value = B; using type = int; };
struct TrueTag { static constexpr bool value = true; };
struct FalseTag { static constexpr bool value = false; };
template<class T> struct SizeBase;
template<class T> struct SizeBase : BoolB<sizeof(T) == 4> {};
template<class T> auto pick_sfinae(int) -> decltype(T::tag, TrueTag{});
template<class T> FalseTag pick_sfinae(...);
template<class T> struct DecltypeSfinae : decltype(pick_sfinae<T>(0)) {};
struct HasTag { static constexpr int tag = 1; };
struct NoTag {};
template<class T, bool = SizeBase<T>::value> struct HoldSize {};
template<class T, bool = DecltypeSfinae<T>::value> struct HoldSfinae {};
inline SizeBase<int> warm_size;
inline DecltypeSfinae<NoTag> warm_sfinae;
";
    let pch_consumer = "\
HoldSize<int> hs_warm;
HoldSize<double> hs_cold;
HoldSfinae<NoTag> hf_warm;
HoldSfinae<HasTag> hf_cold;
";
    let bmi_header = "\
template<bool B> struct BoolB { using type = int; };
template<class T> struct SizeBase;
template<class T> struct SizeBase : BoolB<sizeof(T) == sizeof(int)> {};
template<class T, class = typename SizeBase<T>::type> struct HoldSize {};
inline SizeBase<int> warm_size;
";
    let bmi_consumer = "\
import m;
HoldSize<int> hs_warm;
HoldSize<double> hs_cold;
";
    std::fs::write(dir.join("h.h"), pch_header).unwrap();
    std::fs::write(dir.join("use.cpp"), pch_consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{bmi_header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), bmi_consumer).unwrap();

    let run = |args: &[&str]| -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_SNAP_TIMING", "1")
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr,
        }
    };

    let check = |o: Out, receipt: Option<&str>, required: &[&str]| -> String {
        assert_eq!(o.code, 0, "{}", o.stderr);
        if let Some(r) = receipt {
            assert!(o.stderr.contains(r), "{}", o.stderr);
        }
        assert!(!o.stdout.lines().any(|l| l.starts_with("spec-miss  ")), "{}", o.stdout);
        for needle in required {
            assert!(o.stdout.contains(needle), "missing {needle:?} in:\n{}", o.stdout);
        }
        assert!(!o.stdout.contains("unaccounted-misses="), "{}", o.stdout);
        assert!(!o.stdout.contains("unaccounted-delegation="), "{}", o.stdout);
        o.stdout
    };

    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "-v"];

    let pch = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let _ = check(
        run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()),
        Some("snapshot matches; restoring it"),
        &[
            "keys  key=base-clause:SizeBase@",
            "<int> rows=0 unaccounted=0",
            "<double> rows=0 unaccounted=0",
            "keys  key=base-clause:DecltypeSfinae@",
            "<NoTag> rows=1 unaccounted=0",
            "<NoTag> delegation=deduce:pick_sfinae(",
            "<HasTag> rows=1 unaccounted=0",
            "keys  key=default:HoldSize@",
            "keys  key=default:HoldSfinae@",
        ],
    );

    let image = "-fkiln-bmi-image";
    let bmi = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    let bmi_required = &[
        "keys  key=base-clause:SizeBase@",
        "<int> rows=0 unaccounted=0",
        "<double> rows=0 unaccounted=0",
        "keys  key=default:HoldSize@",
    ];
    let via_image = check(
        run(&[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()),
        Some("imported 'm' from its declaration image"),
        bmi_required,
    );
    let via_replay = check(
        run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()),
        None,
        bmi_required,
    );
    assert_eq!(via_image, via_replay);
}

/// Whether a key (its text behind `keys  key=`) is `std::conjunction`,
/// `std::disjunction` or the partial specialization of their implementation
/// that ends the list. When that one does not match, its arguments behind the
/// `__enable_if_t` are left out and count (WP-5745).
fn skipping_junction(key: &str) -> bool {
    [
        "base-clause:std::conjunction@",
        "base-clause:std::disjunction@",
        "partial:std::__detail::__conjunction_impl@",
        "partial:std::__detail::__disjunction_impl@",
    ]
    .iter()
    .any(|p| key.starts_with(p))
}

/// spec/ast.md §18.14.11 (WP-4994): libstdc++ `std::disjunction` (whose
/// `__disjunction_impl<void, _Bn...>::type` base combines value-dependent
/// traits, a pack argument, and an `__enable_if_t` partial specialization),
/// `format_provider`-style `enable_if_t<is_one_of<...>::value>` partial
/// specializations, and nested/alias variants all close with zero unaccounted
/// keys at both clang-compat 19 and 22, and `void_t`/pack `BaseClause` keys
/// round-trip through PCH snapshots and BMI declaration images.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies libstdcxx std::disjunction/format_provider at compat 19/22 plus PCH and BMI round-trip for P/K BaseClause keys"
)]
fn wp4994_libstdcxx_disjunction_and_format_provider_close_accounts() {
    let dir = scratch("wp4994-disjunction-and-carry");
    let src = "\
#include <type_traits>
template<class T, class... Ts>
using is_one_of = std::disjunction<std::is_same<T, Ts>...>;
template<class T, class... Ts>
struct NestedDisj : is_one_of<T, Ts...> {};
template<class T, bool = is_one_of<T, int, long, double>::value>
struct HoldDisj {};
template<class T, bool = NestedDisj<T, short, int>::value>
struct HoldNestedDisj {};
template<class T, class Enable = void>
struct FormatProvider { static constexpr int id = 0; };
template<class T>
struct FormatProvider<T, std::enable_if_t<is_one_of<T, int, long, unsigned>::value>> {
  static constexpr int id = 1;
};
template<class T>
struct FormatProvider<T, std::enable_if_t<std::conjunction<std::is_integral<T>, std::negation<is_one_of<T, int, long, unsigned>>>::value>> {
  static constexpr int id = 2;
};
HoldDisj<long> hd1;
HoldDisj<char> hd2;
HoldNestedDisj<int> hnd1;
HoldNestedDisj<double> hnd2;
int fp1 = FormatProvider<int>::id;
int fp2 = FormatProvider<short>::id;
int fp3 = FormatProvider<double>::id;
";
    std::fs::write(dir.join("disj.cpp"), src).unwrap();

    for (std_flag, compat) in
        [("-std=c++17", "-fclang-compat=19"), ("-std=c++20", "-fclang-compat=22")]
    {
        let o = Command::new(kilnpp())
            .args([
                std_flag,
                compat,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "disj.cpp",
            ])
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&o.stdout);
        let stderr = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(0), "{std_flag} {compat} failed:\n{stderr}");
        let bad: Vec<&str> = stdout
            .lines()
            .filter(|l| {
                let charged = l.contains("unaccounted-misses=")
                    || l.contains("unaccounted-delegation=")
                    || (l.starts_with("keys  key=")
                        && l.contains("unaccounted=")
                        && !l.contains("unaccounted=0"));
                // The three `FormatProvider` keys read `is_one_of<...>` or a
                // `std::conjunction` through their `enable_if_t`.
                let skips = l.strip_prefix("keys  key=").is_some_and(|k| {
                    skipping_junction(k) || k.starts_with("partial:FormatProvider@")
                });
                charged && !skips
            })
            .collect();
        assert!(
            bad.is_empty(),
            "{std_flag} {compat}: unexpected unaccounted keys:\n{}\n",
            bad.join("\n")
        );
        assert!(
            stdout.lines().any(|l| {
                l.starts_with("keys  key=partial:FormatProvider@") && l.contains("unaccounted=0")
            }),
            "{std_flag} {compat}: expected accounted FormatProvider partial keys"
        );
    }

    // PCH snapshot + BMI declaration-image round-trip for P (void_t partial)
    // and K (pack-expansion base) BaseClause keys.
    let header = "\
template<class...> using void_t = void;
template<class T, class = void> struct AR { using type = T; };
template<class T> struct AR<T, void_t<T &&>> { using type = T &&; };
template<class T> using ar_t = typename AR<T>::type;
template<class... Ts> struct YPack { using type = int; };
template<class T> struct DPartial : YPack<T, ar_t<T>> {};
template<class... Ts> struct DPack : YPack<Ts...> {};
template<class T, class = typename DPartial<T>::type> struct HPartial {};
template<class T, class = typename DPack<T, int>::type> struct HPack {};
inline DPartial<int> warm_p;
inline DPack<int, int> warm_k;
";
    let bmi_pack_header = "\
template<class... Ts> struct YPack { using type = int; };
template<class... Ts> struct DPack : YPack<Ts...> {};
template<class T, class = typename DPack<T, int>::type> struct HPack {};
inline DPack<int, int> warm_k;
";
    let consumer = "\
HPartial<int> hp_warm;
HPartial<void> hp_cold;
HPack<int> hk_warm;
HPack<double> hk_cold;
";
    let bmi_pack_consumer = "\
import pk_k;
HPack<int> hk_warm;
HPack<double> hk_cold;
";
    std::fs::write(dir.join("pk.h"), header).unwrap();
    std::fs::write(dir.join("pk_use.cpp"), consumer).unwrap();
    std::fs::write(
        dir.join("pk_k.cppm"),
        format!("export module pk_k;\nexport {{\n{bmi_pack_header}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("pk_k_import.cpp"), bmi_pack_consumer).unwrap();

    let run = |args: &[&str]| -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_SNAP_TIMING", "1")
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr,
        }
    };
    let pch_required = &[
        "keys  key=base-clause:DPartial@",
        "<int> rows=0 unaccounted=0",
        "<void> rows=0 unaccounted=0",
        "keys  key=base-clause:DPack@",
        "<pack<int, int>...> rows=0 unaccounted=0",
        "<pack<double, int>...> rows=0 unaccounted=0",
        "keys  key=default:HPartial@",
        "keys  key=default:HPack@",
    ];
    let bmi_pack_required = &[
        "keys  key=base-clause:DPack@",
        "<pack<int, int>...> rows=0 unaccounted=0",
        "<pack<double, int>...> rows=0 unaccounted=0",
        "keys  key=default:HPack@",
    ];
    let check = |o: Out, receipt: Option<&str>, required: &[&str]| -> String {
        assert_eq!(o.code, 0, "{}", o.stderr);
        if let Some(r) = receipt {
            assert!(o.stderr.contains(r), "{}", o.stderr);
        }
        assert!(!o.stdout.lines().any(|l| l.starts_with("spec-miss  ")), "{}", o.stdout);
        for needle in required {
            assert!(o.stdout.contains(needle), "missing {needle:?} in:\n{}", o.stdout);
        }
        // `AR<T, void_t<T &&>>` does not match `void` and leaves its first
        // argument out, which `ar_t<void>` reads (WP-5745).
        for l in o.stdout.lines().filter(|l| l.contains(" unaccounted-misses=")) {
            assert!(l.contains("key=alias:ar_t@") && l.contains("<void>"), "{}", o.stdout);
        }
        assert!(!o.stdout.contains("unaccounted-delegation="), "{}", o.stdout);
        o.stdout
    };

    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
    let pch = run(&[std, keys, "-x", "c++-header", "pk.h", "-o", "pk.pch"]);
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let _ = check(
        run(&[&dump[..], &["-include-pch", "pk.pch", "pk_use.cpp"]].concat()),
        Some("snapshot matches; restoring it"),
        pch_required,
    );

    let image = "-fkiln-bmi-image";
    let bmi = run(&[std, keys, image, "--precompile", "pk_k.cppm", "-o", "pk_k.pcm"]);
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    let via_image = check(
        run(&[&dump[..], &[image, "-fmodule-file=pk_k=pk_k.pcm", "pk_k_import.cpp"]].concat()),
        Some("imported 'pk_k' from its declaration image"),
        bmi_pack_required,
    );
    let via_replay = check(
        run(&[&dump[..], &["-fmodule-file=pk_k=pk_k.pcm", "pk_k_import.cpp"]].concat()),
        None,
        bmi_pack_required,
    );
    assert_eq!(via_image, via_replay);
}

/// WP-5007: failed SFINAE attempts under a non-dependent `decltype(e)::`
/// qualifier head (direct deduction, chained `Nested::`, partial specialization
/// match, alias template, and class template default argument) commit the same
/// failed keys, rows, delegations, and selection places after PCH restore and
/// BMI import as after textual include, with zero `spec-miss` or unaccounted
/// entries under `KILN_VERIFY_WRITTEN_REFS=1`.
#[test]
fn non_dependent_decltype_qualifier_failed_attempts_pch_and_bmi_carry() {
    let dir = scratch("wp5007-non-dep-decltype-carry");
    let run20 = |args: &[&str]| {
        let out =
            kiln_verified(&dir, &[&["-std=c++20", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "args={args:?}\n{}", out.stderr);
        out
    };
    let decls = "\
namespace lib {
struct O {
  struct Nested { template <class T> struct In { using type = T; }; };
  template <class T> struct In { using type = T; };
};
O mk();
template <class C> int d(C &&, typename decltype(mk())::template In<typename C::iterator>::type * = nullptr) { return 1; }
int d(...) { return 2; }
template <class C> int ch(C &&, typename decltype(mk())::Nested::template In<typename C::iterator>::type * = nullptr) { return 1; }
int ch(...) { return 2; }
template <class T, class = void> struct SD { static constexpr int value = 0; };
template <class T> struct SD<T, typename decltype(mk())::template In<typename T::iterator>::type *> { static constexpr int value = 1; };
template <class C> using iter_d = typename decltype(mk())::template In<typename C::iterator>::type;
template <class C> int ad(C &&, iter_d<C> * = nullptr) { return 1; }
int ad(...) { return 2; }
template <class C, class = typename decltype(mk())::template In<typename C::iterator>::type> struct WD {};
template <class C> int wd(C &&, WD<C> * = nullptr) { return 1; }
int wd(...) { return 2; }
}
";
    let main = "\
int use_d() { return lib::d(1); }
int use_ch() { return lib::ch(1); }
static_assert(lib::SD<int, void *>::value == 0);
int use_ad() { return lib::ad(1); }
int use_wd() { return lib::wd(1); }
";
    std::fs::write(dir.join("q.h"), format!("\n\n{decls}")).unwrap();
    std::fs::write(dir.join("q_mod.cppm"), format!("export module q_mod;\nexport {{\n{decls}}}\n"))
        .unwrap();
    std::fs::write(dir.join("q_text.cpp"), format!("\n{main}")).unwrap();
    std::fs::write(dir.join("q_imp.cpp"), format!("import q_mod;\n{main}")).unwrap();

    let text =
        run20(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include", "q.h", "q_text.cpp"]);
    run20(&["-x", "c++-header", "q.h", "-o", "q.pch"]);
    let pch = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include-pch",
        "q.pch",
        "q_text.cpp",
    ]);
    assert!(pch.stderr.contains("snapshot-timing: note: matches; restoring it"), "{}", pch.stderr);
    assert_eq!(pch.stdout, text.stdout, "PCH must match textual include");

    run20(&[
        "-fkiln-bmi-image",
        "--precompile",
        "-x",
        "c++-module",
        "q_mod.cppm",
        "-o",
        "q_mod.pcm",
    ]);
    let bmi = run20(&[
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-fmodule-file=q_mod=q_mod.pcm",
        "q_imp.cpp",
    ]);

    let key_lines = |out: &str, file: &str| -> Vec<String> {
        out.lines().filter(|l| l.starts_with("keys  ")).map(|l| l.replace(file, "<decl>")).collect()
    };
    for (label, out) in [("text", &text.stdout), ("pch", &pch.stdout), ("bmi", &bmi.stdout)] {
        assert!(!out.contains("spec-miss "), "{label}: unexpected spec-miss\n{out}");
        assert!(!out.contains("unaccounted-"), "{label}: unexpected unaccounted note\n{out}");
    }
    let text_keys = key_lines(&text.stdout, "q.h");
    let bmi_keys = key_lines(&bmi.stdout, "q_mod.cppm");
    assert!(!text_keys.is_empty(), "expected committed failed keys\n{}", text.stdout);
    assert_eq!(bmi_keys, text_keys, "BMI keys must match textual include");
}

/// WP-5011 (`spec/ast.md` §18.3, §18.3.2): explicit-instantiation holder
/// attribution for functions and variables (definition `template ...;` and
/// declaration `extern template ...;`, covering qualifier, template-argument,
/// parameter-type, return-type, and trailing-return-type names) survives both
/// PCH snapshot restore and BMI import under `KILN_VERIFY_WRITTEN_REFS=1`.
#[allow(
    clippy::too_many_lines,
    reason = "tests PCH snapshot restore and BMI import parity across compat and key modes"
)]
#[test]
fn wp5011_explicit_inst_holders_carry_through_pch_and_bmi() {
    const BODY: &str = "\
namespace legacy {
struct Ret {};
struct Arg {};
struct Tag {};
struct Alt {};
struct Val {};
using GR = int;

template <class T> struct R {
  static int h;
  Ret mem(Arg a);
  template <class U> auto mfn(Arg a, U) -> Ret { return {}; }
};
template <class T> int R<T>::h = 0;
template <class T> Ret R<T>::mem(Arg) { return {}; }
template <class T> Ret fn(Arg, T) { return {}; }
template <class T> Val vt{};
} // namespace legacy

namespace legacy {
template int R<GR>::h;
extern template int R<Tag>::h;
template Val vt<GR>;
extern template Val vt<Tag>;
template Ret fn<GR>(Arg a, GR);
extern template Ret fn<Tag>(Arg a, Tag);
template Ret fn(Arg a, Alt);
template Ret R<GR>::mem(Arg a);
extern template Ret R<Tag>::mem(Arg a);
template auto R<GR>::mfn<Tag>(Arg a, Tag) -> Ret;
extern template auto R<Tag>::mfn<GR>(Arg a, GR) -> Ret;
} // namespace legacy

template int legacy::R<legacy::Alt>::h;
extern template legacy::Val legacy::vt<legacy::Alt>;
";

    let run_verified = |dir: &Path, args: &[&str]| -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr,
        }
    };

    let check_holders = |dump: &str, label: &str| {
        for (row_needle, enc_needle) in [
            ("type  'GR' -> legacy::GR@", "in=legacy::R<int>::h@"),
            ("spec-target  'h' -> legacy::R<int>::h@", "in=legacy::R<int>::h@"),
            ("type  'Tag' -> legacy::Tag@", "in=legacy::R<legacy::Tag>::h@"),
            ("type  'Val' -> legacy::Val@", "in=legacy::vt@"),
            ("type  'Ret' -> legacy::Ret@", "in=legacy::fn<GR>@"),
            ("type  'Ret' -> legacy::Ret@", "in=legacy::fn<Tag>@"),
            ("type  'Ret' -> legacy::Ret@", "in=legacy::fn<Alt>@"),
            ("type  'Ret' -> legacy::Ret@", "in=legacy::R<int>::mem@"),
            ("type  'Ret' -> legacy::Ret@", "in=legacy::R<legacy::Tag>::mem@"),
            ("type  'Ret' -> legacy::Ret@", "in=legacy::R<int>::mfn<Tag>@"),
            ("type  'Ret' -> legacy::Ret@", "in=legacy::R<legacy::Tag>::mfn<GR>@"),
            ("type  'Alt' -> legacy::Alt@", "in=legacy::R<legacy::Alt>::h@"),
        ] {
            assert!(
                dump.lines().any(|l| l.contains(row_needle) && l.contains(enc_needle)),
                "{label}: missing row `{row_needle}` with `{enc_needle}`:\n{dump}"
            );
        }
        assert!(
            !dump.lines().any(|l| l.contains("in=(tu)") || l.contains("in=legacy@")),
            "{label}: unexpected namespace/TU enclosing on explicit inst row:\n{dump}"
        );
    };

    for compat in ["19", "22"] {
        let compat_flag = format!("-fclang-compat={compat}");
        for keys in [false, true] {
            let suffix = format!("c{compat}-k{}", u8::from(keys));

            // 1. PCH snapshot restore parity.
            let pdir = scratch(&format!("wp5011-pch-{suffix}"));
            std::fs::write(pdir.join("h.h"), BODY).unwrap();
            std::fs::write(
                pdir.join("main_direct.cpp"),
                "#include \"h.h\"\nint use() { return legacy::R<int>::h; }\n",
            )
            .unwrap();
            std::fs::write(pdir.join("main_pch.cpp"), "int use() { return legacy::R<int>::h; }\n")
                .unwrap();

            let mut pre_args = vec![
                "-std=c++20",
                &compat_flag,
                "-x",
                "c++-header",
                "-fkiln-written-refs",
                "-fkiln-decl-extents",
                "-fkiln-pch-snapshot",
            ];
            if keys {
                pre_args.push("-fkiln-written-ref-keys");
            }
            pre_args.extend(["h.h", "-o", "h.pch"]);
            let pre = run_verified(&pdir, &pre_args);
            assert_eq!(pre.code, 0, "PCH build ({suffix}) failed:\n{}", pre.stderr);

            let mut direct_args = vec![
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-fkiln-decl-extents",
            ];
            if keys {
                direct_args.push("-fkiln-written-ref-keys");
            }
            direct_args.push("main_direct.cpp");
            let direct = run_verified(&pdir, &direct_args);
            assert_eq!(direct.code, 0, "direct compile ({suffix}) failed:\n{}", direct.stderr);

            let mut pch_args = vec![
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-v",
                "-fkiln-pch-snapshot=load",
                "-include-pch",
                "h.pch",
                "-fkiln-dump-written-refs",
                "-fkiln-decl-extents",
            ];
            if keys {
                pch_args.push("-fkiln-written-ref-keys");
            }
            pch_args.push("main_pch.cpp");
            let via_pch = run_verified(&pdir, &pch_args);
            assert_eq!(via_pch.code, 0, "PCH consumer ({suffix}) failed:\n{}", via_pch.stderr);
            assert!(
                via_pch.stderr.contains("snapshot matches; restoring it")
                    && !via_pch.stderr.contains("the header is replayed"),
                "PCH consumer ({suffix}) must restore snapshot:\n{}",
                via_pch.stderr
            );
            // Strip the single consumer `use()` line's file-name difference before comparing.
            let direct_hdr: String = direct
                .stdout
                .lines()
                .filter(|l| l.starts_with("h.h:"))
                .collect::<Vec<_>>()
                .join("\n");
            let pch_hdr: String = via_pch
                .stdout
                .lines()
                .filter(|l| l.starts_with("h.h:"))
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(pch_hdr, direct_hdr, "PCH vs direct header dump mismatch ({suffix})");
            check_holders(&pch_hdr, &format!("PCH {suffix}"));

            // 2. BMI carry parity (image mode vs explicit replay under verify).
            let bdir = scratch(&format!("wp5011-bmi-{suffix}"));
            std::fs::write(bdir.join("m.cppm"), format!("export module wp5011_m;\n{BODY}"))
                .unwrap();
            std::fs::write(bdir.join("main.cpp"), "import wp5011_m;\n").unwrap();

            let mut bmi_pre_args = vec![
                "-std=c++20",
                &compat_flag,
                "-fkiln-bmi-image",
                "-fkiln-written-refs",
                "-fkiln-decl-extents",
                "--precompile",
            ];
            if keys {
                bmi_pre_args.push("-fkiln-written-ref-keys");
            }
            bmi_pre_args.extend(["m.cppm", "-o", "m.pcm"]);
            let bmi_pre = run_verified(&bdir, &bmi_pre_args);
            assert_eq!(bmi_pre.code, 0, "BMI precompile ({suffix}) failed:\n{}", bmi_pre.stderr);

            let mut img_args = vec![
                "-std=c++20",
                &compat_flag,
                "-fkiln-bmi-image",
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-fkiln-decl-extents",
                "-fmodule-file=wp5011_m=m.pcm",
            ];
            if keys {
                img_args.push("-fkiln-written-ref-keys");
            }
            img_args.push("main.cpp");
            let via_img = run_verified(&bdir, &img_args);
            assert_eq!(via_img.code, 0, "BMI import ({suffix}) failed:\n{}", via_img.stderr);

            let mut replay_args = vec![
                "-std=c++20",
                &compat_flag,
                "-fno-kiln-bmi-image",
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-fkiln-decl-extents",
                "-fmodule-file=wp5011_m=m.pcm",
            ];
            if keys {
                replay_args.push("-fkiln-written-ref-keys");
            }
            replay_args.push("main.cpp");
            let via_replay = run_verified(&bdir, &replay_args);
            assert_eq!(via_replay.code, 0, "BMI replay ({suffix}) failed:\n{}", via_replay.stderr);
            assert_eq!(
                via_img.stdout, via_replay.stdout,
                "BMI image vs replay parity mismatch ({suffix})"
            );
            check_holders(&via_img.stdout, &format!("BMI {suffix}"));
        }
    }
}

/// spec/ast.md §18.14.1, §18.14.11 (WP-4996): libstdc++ `<type_traits>`
/// `std::is_nothrow_invocable` closes `base-clause:std::__call_is_nothrow` via
/// `constexpr-body:std::__call_is_nt` at both `-fclang-compat=19` and `22`
/// (while failing closed for a dependent `noexcept(expr)` callee), and
/// `VarInit` / `ConstexprBody` keys plus `RegionPart::{VarInit, ConstexprBody}`
/// spans round-trip cleanly through PCH snapshots and BMI declaration images.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers libstdc++ is_nothrow_invocable at compat 19/22 plus PCH and BMI parity"
)]
fn wp4996_libstdcxx_is_nothrow_invocable_and_carry_round_trip() {
    let dir = scratch("wp4996-var-init-constexpr-body-carry");
    let libstdcxx_src = "\
#include <functional>
#include <type_traits>
struct NoThrowFn { void operator()(int) const noexcept; };
struct ThrowFn { void operator()(int) const; };
struct ZeroArgNt { void operator()() const noexcept; };
struct TwoArgNt { void operator()(int, double) const noexcept; };
template <class T> struct DepNoexcept {
  void operator()(int) const noexcept(sizeof(T) == 4);
};
template <class T> struct TmplPlainFn {
  void operator()(int) const noexcept;
};
constexpr bool a = std::is_nothrow_invocable<NoThrowFn, int>::value;
constexpr bool b = std::is_nothrow_invocable<ThrowFn, int>::value;
constexpr bool c = std::is_nothrow_invocable<int, int>::value;
constexpr bool d = std::is_nothrow_invocable<ZeroArgNt>::value;
constexpr bool e = std::is_nothrow_invocable<TwoArgNt, int, double>::value;
constexpr bool f = std::is_nothrow_invocable<const std::hash<int> &, const int &>::value;
constexpr bool g = std::is_nothrow_invocable<DepNoexcept<int>, int>::value;
constexpr bool h = std::is_nothrow_invocable<TmplPlainFn<int>, int>::value;
static_assert(a && !b && !c && d && e && f && g && h);
";
    std::fs::write(dir.join("traits.cpp"), libstdcxx_src).unwrap();

    let run = |args: &[&str]| -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_SNAP_TIMING", "1")
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr,
        }
    };

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let o = run(&[
            "-std=c++17",
            compat,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "traits.cpp",
        ]);
        assert_eq!(o.code, 0, "{compat}:\n{}", o.stderr);
        for ok_case in ["NoThrowFn", "ThrowFn", "ZeroArgNt", "TwoArgNt", "std::hash<int>"] {
            assert!(
                o.stdout.lines().any(|l| {
                    l.starts_with("keys  key=base-clause:std::__call_is_nothrow@")
                        && l.contains(ok_case)
                        && no_cert(l).ends_with("unaccounted=0")
                }),
                "{compat}: expected unaccounted=0 __call_is_nothrow for {ok_case}:\n{}",
                o.stdout
            );
            assert!(
                o.stdout.lines().any(|l| {
                    l.starts_with("keys  key=constexpr-body:std::__call_is_nt@")
                        && l.contains(ok_case)
                        && no_cert(l).ends_with("unaccounted=0")
                }),
                "{compat}: expected unaccounted=0 constexpr-body:__call_is_nt for {ok_case}:\n{}",
                o.stdout
            );
        }
        for charge_case in ["DepNoexcept<int>", "TmplPlainFn<int>"] {
            assert!(
                o.stdout.lines().any(|l| {
                    l.starts_with("keys  key=base-clause:std::__call_is_nothrow@")
                        && l.contains(charge_case)
                        && no_cert(l).ends_with("unaccounted=1")
                }),
                "{compat}: {charge_case} must fail closed with unaccounted=1:\n{}",
                o.stdout
            );
        }
    }

    let common_header = "\
template <class T, T v> struct IC { static constexpr T value = v; };
template <class T, T> struct SameType;
struct Out {};
template <class T, class Enable = void> struct provider {};
template <> struct provider<int> { static void format(const int &, Out &); };
template <class P> struct provider<P *> { static void format(P *const &, Out &); };
struct NoProvider {};
template <class T> struct has_fp {
  typedef void (*Sig)(const T &, Out &);
  template <class U> static char test(SameType<Sig, &U::format> *);
  template <class U> static double test(...);
  static bool const value = (sizeof(test<provider<T>>(nullptr)) == 1);
};
template <class T> struct uses_fp : IC<bool, has_fp<T>::value> {};

template <class T> T &&declval() noexcept;
struct Tag {};
template <class Fn, class... Args>
constexpr bool call_nt(Tag) {
  return noexcept(declval<Fn>()(declval<Args>()...));
}
template <class Fn, class... Args>
struct is_nt : IC<bool, call_nt<Fn, Args...>(Tag{})> {};
struct NtFn { void operator()(int) const noexcept; };
struct ThrowFn { void operator()(int) const; };
template <class T> struct TmplFn { void operator()(int) const noexcept; };

inline uses_fp<int> pre_fp_ok;
inline uses_fp<NoProvider> pre_fp_miss;
inline is_nt<NtFn, int> pre_nt;
inline is_nt<TmplFn<int>, int> pre_charge;
";
    let consumer = "\
template <class T> struct uses_fp_read : IC<bool, has_fp<T>::value> {};
template <class Fn, class... Args>
struct is_nt_read : IC<bool, call_nt<Fn, Args...>(Tag{})> {};
static_assert(uses_fp_read<int>::value);
static_assert(uses_fp_read<const char *>::value);
static_assert(!uses_fp_read<NoProvider>::value);
static_assert(is_nt_read<NtFn, int>::value);
static_assert(!is_nt_read<ThrowFn, int>::value);
static_assert(is_nt_read<TmplFn<int>, int>::value);
";
    let bmi_image_header = "\
struct NtFn { void operator()(int) const noexcept; };
struct ThrowFn { void operator()(int) const; };
template <class T> struct TmplFn { void operator()(int) const noexcept; };
template <class T> T &&declval() noexcept;
struct Tag {};
template <class Fn, class... Args>
constexpr bool call_nt(Tag) {
  return noexcept(declval<Fn>()(declval<Args>()...));
}
";
    let bmi_image_consumer = "\
import m_img;
template <class T, T v> struct IC { static constexpr T value = v; };
template <class Fn, class... Args>
struct is_nt_read : IC<bool, call_nt<Fn, Args...>(Tag{})> {};
static_assert(is_nt_read<NtFn, int>::value);
static_assert(!is_nt_read<ThrowFn, int>::value);
static_assert(is_nt_read<TmplFn<int>, int>::value);
";
    let bmi_consumer = format!("import m;\n{consumer}");
    std::fs::write(dir.join("h.h"), common_header).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{common_header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), bmi_consumer).unwrap();
    std::fs::write(
        dir.join("m_img.cppm"),
        format!("export module m_img;\nexport {{\n{bmi_image_header}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("import_img.cpp"), bmi_image_consumer).unwrap();

    let check = |o: Out, receipt: Option<&str>, required: &[&str]| -> String {
        assert_eq!(o.code, 0, "{}", o.stderr);
        if let Some(r) = receipt {
            assert!(o.stderr.contains(r), "{}", o.stderr);
        }
        assert!(!o.stdout.lines().any(|l| l.starts_with("spec-miss  ")), "{}", o.stdout);
        for needle in required {
            assert!(o.stdout.contains(needle), "missing {needle:?} in:\n{}", o.stdout);
        }
        // Only the charging case (TmplFn<int>) may carry an unaccounted miss,
        // and no constexpr-body key may be committed for TmplFn<int>.
        assert!(
            o.stdout.lines().any(|l| {
                l.starts_with("keys  key=base-clause:is_nt_read@")
                    && l.contains("TmplFn<int>")
                    && no_cert(l).ends_with("unaccounted=1")
            }),
            "charging case TmplFn<int> must stay charged after carry:\n{}",
            o.stdout
        );
        assert!(
            !o.stdout.lines().any(|l| {
                l.starts_with("keys  key=constexpr-body:call_nt@") && l.contains("TmplFn<int>")
            }),
            "charging case TmplFn<int> must withhold ConstexprBody after carry:\n{}",
            o.stdout
        );
        for l in o.stdout.lines() {
            if l.contains("unaccounted-misses=") || l.contains("unaccounted-delegation=") {
                assert!(
                    l.contains("TmplFn<int>"),
                    "unexpected unaccounted line outside TmplFn<int>:\n{l}\n---\n{}",
                    o.stdout
                );
            }
        }
        o.stdout
    };

    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
    let required = &[
        "keys  key=var-init:has_fp::value@",
        "<int> rows=1 unaccounted=0",
        "<const char *> rows=1 unaccounted=0",
        "<NoProvider> rows=1 unaccounted=0",
        "keys  key=base-clause:uses_fp_read@",
        "keys  key=constexpr-body:call_nt@",
        "<NtFn, pack<int>...> rows=3 unaccounted=0",
        "<ThrowFn, pack<int>...> rows=3 unaccounted=0",
        "keys  key=base-clause:is_nt_read@",
    ];

    let pch = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let _ = check(
        run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()),
        Some("snapshot matches; restoring it"),
        required,
    );

    let image = "-fkiln-bmi-image";
    // Module interface carrying both positive reductions + charging case.
    let bmi = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    let via_bmi_img = check(
        run(&[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()),
        None,
        required,
    );
    let via_bmi_replay =
        check(run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()), None, required);
    assert_eq!(via_bmi_img, via_bmi_replay);

    // BMI declaration-image path: image import matches replay byte-for-byte.
    let bmi_img = run(&[std, keys, image, "--precompile", "m_img.cppm", "-o", "m_img.pcm"]);
    assert_eq!(bmi_img.code, 0, "{}", bmi_img.stderr);
    let img_required = &[
        "keys  key=constexpr-body:call_nt@",
        "<NtFn, pack<int>...> rows=3 unaccounted=0",
        "<ThrowFn, pack<int>...> rows=3 unaccounted=0",
        "keys  key=base-clause:is_nt_read@",
    ];
    let via_image = check(
        run(&[&dump[..], &[image, "-fmodule-file=m_img=m_img.pcm", "import_img.cpp"]].concat()),
        Some("imported 'm_img' from its declaration image"),
        img_required,
    );
    let via_replay = check(
        run(&[&dump[..], &["-fmodule-file=m_img=m_img.pcm", "import_img.cpp"]].concat()),
        None,
        img_required,
    );
    assert_eq!(via_image, via_replay);
}

/// WP-5026: `TemplState::extent_miss` survives PCH snapshot restore and BMI
/// declaration-image import for both class-declaration extents
/// (`extent-class-decl`) and function-signature / member-read extents
/// (`extent-signature-member`), producing identical charges across PCH,
/// BMI image, and BMI replay.
#[test]
#[allow(clippy::too_many_lines, reason = "tests PCH, BMI replay, and BMI declaration image carry")]
fn wp5026_extent_miss_carries_through_pch_and_bmi() {
    let dir = scratch("wp5026-extent-carry");
    let shared = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> struct S { char a[sizeof(T)]; };

// Class declaration extent (member typedef, array bound, member class, var decl).
template <class T> struct TypedefHolder {
  using type = IC<bool, noexcept(W<T>())>;
};
template <class T> struct ArrayBoundHolder {
  char buf[sizeof(S<T>)];
  using type = T;
};
template <class T> struct Outer {
  struct Inner { using type = IC<bool, noexcept(W<T>())>; };
};
template <class T> IC<bool, noexcept(W<T>())> var_decl{};

// Function signature reading a dependent static data member & member enumerator.
template <class T> struct Holder {
  static constexpr bool value = noexcept(W<T>());
  enum E { flag = noexcept(W<T>()) ? 1 : 0 };
};
template <class T> IC<bool, Holder<T>::value> sig_member(T);
template <class T> IC<int, Holder<T>::flag> sig_enum(T);

// Producer instantiates the `int` entities before snapshot / module emit so the
// consumer exercises pure cached reuse via carried `extent_miss`.
using WarmClass = typename TypedefHolder<int>::type;
using WarmArr = typename ArrayBoundHolder<int>::type;
using WarmInner = typename Outer<int>::Inner::type;
using WarmVar = decltype(var_decl<int>);
using WarmSig = decltype(sig_member(0));
using WarmEnum = decltype(sig_enum(0));
";
    let consumer = "\
template <class T> using UseTd = typename TypedefHolder<T>::type;
template <class T> using UseArr = typename ArrayBoundHolder<T>::type;
template <class T> using UseInner = typename Outer<T>::Inner::type;
template <class T> using UseVar = decltype(var_decl<T>);
template <class T, bool V = decltype(sig_member(T{}))::value> struct UseSig {
  static constexpr bool value = V;
};
template <class T, int V = decltype(sig_enum(T{}))::value> struct UseEnum {
  static constexpr int value = V;
};
static_assert(UseTd<int>::value && !UseTd<long>::value);
static_assert(sizeof(UseArr<int>) == sizeof(int) && sizeof(UseArr<long>) == sizeof(long));
static_assert(UseInner<int>::value && !UseInner<long>::value);
static_assert(UseVar<int>::value && !UseVar<long>::value);
static_assert(UseSig<int>::value && !UseSig<long>::value);
static_assert(UseEnum<int>::value == 1 && UseEnum<long>::value == 0);
";
    let img_shared = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> struct S { char a[sizeof(T)]; };

// Class declaration, variable-template, and deduced-return function extents
// warmed inside the module so the importer exercises cached reuse via carried
// `extent_miss` from the BMI declaration image.
template <class T> struct TypedefHolder {
  using type = IC<bool, noexcept(W<T>())>;
};
template <class T> struct ArrayBoundHolder {
  char buf[sizeof(S<T>)];
  using type = T;
};
template <class T> constexpr bool var_decl = noexcept(W<T>());
template <class T> auto fn_body(T) { return IC<bool, noexcept(W<T>())>{}; }

using WarmClass = typename TypedefHolder<int>::type;
using WarmArr = typename ArrayBoundHolder<int>::type;
constexpr bool warm_var = var_decl<int>;
using WarmFn = decltype(fn_body(0));
";
    let img_consumer = "\
template <class T> using UseTd = typename TypedefHolder<T>::type;
template <class T> using UseArr = typename ArrayBoundHolder<T>::type;
template <class T, bool V = var_decl<T>> struct UseVar { static constexpr bool value = V; };
template <class T> using UseFn = decltype(fn_body(T{}));
static_assert(UseTd<int>::value && !UseTd<long>::value);
static_assert(sizeof(UseArr<int>) == sizeof(int) && sizeof(UseArr<long>) == sizeof(long));
static_assert(UseVar<int>::value && !UseVar<long>::value);
static_assert(UseFn<int>::value && !UseFn<long>::value);
";
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    std::fs::write(
        dir.join("m_img.cppm"),
        format!("export module m_img;\nexport {{\n{img_shared}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("import_img.cpp"), format!("import m_img;\n{img_consumer}")).unwrap();

    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    };

    let required = [
        ("keys  key=alias:UseTd@", "<int>"),
        ("keys  key=alias:UseTd@", "<long>"),
        ("keys  key=alias:UseArr@", "<int>"),
        ("keys  key=alias:UseArr@", "<long>"),
        ("keys  key=alias:UseInner@", "<int>"),
        ("keys  key=alias:UseInner@", "<long>"),
        ("keys  key=alias:UseVar@", "<int>"),
        ("keys  key=alias:UseVar@", "<long>"),
        ("keys  key=default:UseSig@", "<int>#1"),
        ("keys  key=default:UseSig@", "<long>#1"),
        ("keys  key=default:UseEnum@", "<int>#1"),
        ("keys  key=default:UseEnum@", "<long>#1"),
    ];
    let img_required = [
        ("keys  key=alias:UseTd@", "<int>"),
        ("keys  key=alias:UseTd@", "<long>"),
        ("keys  key=alias:UseArr@", "<int>"),
        ("keys  key=alias:UseArr@", "<long>"),
        ("keys  key=default:UseVar@", "<int>#1"),
        ("keys  key=default:UseVar@", "<long>#1"),
        ("keys  key=alias:UseFn@", "<int>"),
        ("keys  key=alias:UseFn@", "<long>"),
    ];
    let check = |o: Out, require_stderr: Option<&str>, req: &[(&str, &str)]| -> String {
        assert_eq!(o.code, 0, "stderr:\n{}", o.stderr);
        if let Some(r) = require_stderr {
            assert!(o.stderr.contains(r), "missing {r:?} in stderr:\n{}", o.stderr);
        }
        assert!(!o.stdout.lines().any(|l| l.starts_with("spec-miss  ")), "{}", o.stdout);
        for &(prefix, arg) in req {
            assert!(
                o.stdout.lines().any(|l| {
                    l.starts_with(prefix)
                        && l.contains(arg)
                        && no_cert(l).ends_with("unaccounted=1")
                }),
                "missing charged key {prefix}...{arg} unaccounted=1 in:\n{}",
                o.stdout
            );
        }
        o.stdout
    };

    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "-v"];

    let pch = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    assert_eq!(pch.code, 0, "{}", pch.stderr);
    let _ = check(
        run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()),
        Some("snapshot matches; restoring it"),
        &required,
    );

    let image = "-fkiln-bmi-image";
    let bmi = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(bmi.code, 0, "{}", bmi.stderr);
    let via_bmi_img = check(
        run(&[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()),
        None,
        &required,
    );
    let via_bmi_replay = check(
        run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()),
        None,
        &required,
    );
    assert_eq!(via_bmi_img, via_bmi_replay);

    let bmi_img = run(&[std, keys, image, "--precompile", "m_img.cppm", "-o", "m_img.pcm"]);
    assert_eq!(bmi_img.code, 0, "{}", bmi_img.stderr);
    let via_image = check(
        run(&[&dump[..], &[image, "-fmodule-file=m_img=m_img.pcm", "import_img.cpp"]].concat()),
        Some("imported 'm_img' from its declaration image"),
        &img_required,
    );
    let via_replay = check(
        run(&[&dump[..], &["-fmodule-file=m_img=m_img.pcm", "import_img.cpp"]].concat()),
        None,
        &img_required,
    );
    assert_eq!(via_image, via_replay);
}

/// The trait keys of a `-fkiln-dump-written-refs` dump, as
/// `alias:Name<args>` with locations dropped, and their accounts.
fn trait_key_accounts(dump: &str) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for l in dump.lines() {
        let Some(rest) = l.strip_prefix("keys  key=alias:") else { continue };
        let Some((head, account)) = rest.split_once(" rows=") else { continue };
        // The arguments follow the location (a member's class may have its own).
        let Some(at) = head.find('@') else { continue };
        let Some(args) = head[at..].find('<').map(|i| at + i) else { continue };
        let _ =
            out.insert(format!("{}{}", &head[..at], &head[args..]), no_cert(account).to_owned());
    }
    out
}

/// WP-5055 (spec/ast.md §18.14.11): a trait's read set is a function of the
/// AST, `extent_miss` and the classes the evaluation reads, so a consumer
/// that gets the classes and `extent_miss` from a PCH prefix or a module
/// interface (its image and its replay) and evaluates the trait gives the
/// same accounts as one file: a conversion function's result class, a
/// converting constructor's parameter class and a derived-to-base pointee
/// built on the missed `H<long>` charge, their clean twins stay complete.
#[test]
fn wp5055_trait_read_sets_carry_through_pch_and_bmi() {
    let dir = scratch("wp5055-trait-read-carry");
    let shared = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B> struct Dt {};
template <> struct Dt<false> { ~Dt() = delete; };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct H : Pick<noexcept(W<T>()), Meta, Other>::type {
  Dt<noexcept(W<T>())> d;
};
template <class T> struct HC : Meta { T t; };
struct D : Meta { H<long> h; };
struct Src { operator D() const noexcept; };
struct Src2 {};
struct P { P(Src2); H<long> h; };
struct T2 { T2(P); };
struct D6 : H<long> {};
struct S6 { operator D6 *() const; };
struct DC : Meta { HC<long> h; };
struct SrcC { operator DC() const noexcept; };
struct PC { PC(Src2); HC<long> h; };
struct T2C { T2C(PC); };
";
    let consumer = "\
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
template <class T, class A> using Ctor = IC<bool, __is_constructible(T, A)>;
using a1 = Conv<Src, Meta>;
using a2 = Ctor<T2, Src2>;
using a3 = Conv<S6, Meta *>;
using c1 = Conv<SrcC, Meta>;
using c2 = Ctor<T2C, Src2>;
static_assert(!a1::value && !a2::value && !a3::value && c1::value && c2::value);
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
    let want = [
        ("Conv<Src, Meta>", "0 unaccounted=1"),
        ("Ctor<T2, Src2>", "0 unaccounted=1"),
        ("Conv<S6, Meta *>", "0 unaccounted=1"),
        // Their conversion function and parameter are classes with a member
        // of `HC<long>`, which no row names (WP-6366).
        ("Conv<SrcC, Meta>", "0 unaccounted=1"),
        ("Ctor<T2C, Src2>", "0 unaccounted=1"),
    ];
    for (k, a) in want {
        assert_eq!(one.get(k).map(String::as_str), Some(a), "{k}: {one:?}");
    }
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(pch, one, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let via_image =
        trait_key_accounts(&run(
            &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
        ));
    assert_eq!(via_image, one, "module consumer (image)");
    let via_replay =
        trait_key_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(via_replay, one, "module consumer (replay)");
}

/// WP-5055 addendum A1-A4 (spec/ast.md §18.14.11): a non-template class's
/// declaration extent puts it in `extent_miss`, which a PCH and a module
/// interface carry, so a consumer whose keys read the class (a trait over a
/// converting constructor's parameter, a conversion result or a field; a
/// member return type, a static member and a nested class's typedef read
/// by non-trait keys) gives the same accounts as one file: charged over the
/// missed member declarations, complete over the clean twins.
/// (`Tr<long>` misses through its field's unkeyed `noexcept`; a member
/// alias over a dependent nested type is avoided: an image consumer of a
/// module that instantiates one fails the verifier on its own, also before
/// WP-5055.)
#[test]
fn wp5055_class_declaration_extents_carry_through_pch_and_bmi() {
    let dir = scratch("wp5055-class-decl-carry");
    let shared = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
struct Meta {};
struct Other {};
struct Src2 {};
struct NT { NT(const NT &); };
template <bool B> struct Dt {};
template <class T> struct Tr { Dt<noexcept(W<T>())> d; using type = Src2; };
template <class T> struct TrB { Dt<noexcept(W<T>())> d; using type = Meta; };
template <class T> struct TrF { Dt<noexcept(W<T>())> d; using type = NT; };
template <class T> struct TrC { Dt<__is_same(T, long)> d; using type = Src2; };
struct T6 { T6(Tr<long>::type); };
struct S5 { operator TrB<long>::type() const; };
struct S8 { TrF<long>::type m; };
struct S5b { TrB<long>::type f() const; };
struct SM { static constexpr bool v = noexcept(W<long>()); };
struct Out { struct In { using type = TrB<long>::type; }; };
struct T6C { T6C(TrC<long>::type); };
struct T6N { T6N(Src2); };
struct S5bC { TrC<long>::type f() const; };
";
    let consumer = "\
template <class T, class A> using Ctor = IC<bool, __is_constructible(T, A)>;
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
template <class T> using TC = IC<bool, __is_trivially_copyable(T)>;
template <class T> using Ret = decltype(((T *)0)->f());
template <class T> using SV = IC<bool, T::v>;
template <class T> using InT = typename T::In::type;
using u6 = Ctor<T6, Src2>;
using u5 = Conv<S5, Meta>;
using x1 = TC<S8>;
using r5 = Ret<S5b>;
using s1 = SV<SM>;
using n2 = InT<Out>;
using c6 = Ctor<T6C, Src2>;
using n6 = Ctor<T6N, Src2>;
using cr5 = Ret<S5bC>;
static_assert(u6::value && u5::value && !x1::value && !s1::value && c6::value && n6::value);
static_assert(__is_same(r5, Meta) && __is_same(n2, Meta) && __is_same(cr5, Src2));
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
    let want = [
        ("Ctor<T6, Src2>", "0 unaccounted=1"),
        ("Conv<S5, Meta>", "0 unaccounted=1"),
        ("TC<S8>", "0 unaccounted=1"),
        ("Ret<S5b>", "1 unaccounted=1"),
        ("SV<SM>", "1 unaccounted=1"),
        ("InT<Out>", "2 unaccounted=1"),
        // `TrC<long>` can be specialized (WP-6366); `T6N` names an ordinary class.
        ("Ctor<T6C, Src2>", "0 unaccounted=1"),
        ("Ctor<T6N, Src2>", "0 unaccounted=0"),
        ("Ret<S5bC>", "1 unaccounted=0"),
    ];
    for (k, a) in want {
        assert_eq!(one.get(k).map(String::as_str), Some(a), "{k}: {one:?}");
    }
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(pch, one, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let via_image =
        trait_key_accounts(&run(
            &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
        ));
    assert_eq!(via_image, one, "module consumer (image)");
    let via_replay =
        trait_key_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(via_replay, one, "module consumer (replay)");
}

/// WP-5062 (spec/ast.md §18.14.11): a namespace-scope declaration's extent
/// puts what it declares in `extent_miss`, which a PCH and a module
/// interface carry, so a consumer whose keys read those entities (a
/// function found by ADL, an alias read as a member's return type, a
/// lambda's closure, an alias template's pattern, a function template's
/// return type, a variable's value, an enumerator, a concept, a structured
/// binding through its decomposition variable, the call operator of a
/// closure whose body under a written return type missed, called through a
/// copy or a prvalue of the closure type) gives the same
/// accounts as one file and as `-include`: charged over the missed
/// declarations, complete over the clean twins.
#[test]
#[allow(clippy::too_many_lines, reason = "one source, five consumers, one table")]
fn wp5062_namespace_declaration_extents_carry_through_pch_and_bmi() {
    let dir = scratch("wp5062-ns-decl-carry");
    let shared = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
struct Meta {};
template <bool B> struct Dt {};
template <class T> struct TrB { Dt<noexcept(W<T>())> d; using type = Meta; };
template <class T> struct TrBC { Dt<__is_same(T, long)> d; using type = Meta; };
struct Tg {};
TrB<long>::type adl_g(Tg);
struct TgC {};
TrBC<long>::type adl_gc(TgC);
using GT = TrB<long>::type;
using GTC = TrBC<long>::type;
inline auto lam = []() -> TrB<long>::type { return {}; };
inline auto lamc = []() -> TrBC<long>::type { return {}; };
template <class U> using NG = TrB<long>::type;
template <class U> using NGC = TrBC<long>::type;
template <class U> TrB<long>::type ft(U);
constexpr bool vb = noexcept(W<long>());
constexpr bool vbc = sizeof(TrBC<long>::type) == 1;
enum E { en = noexcept(W<long>()) };
template <class T> concept Cn = sizeof(typename TrB<long>::type) == 1 && sizeof(T) > 0;
template <class T> struct Box { T t; };
auto [sb] = Box<TrB<long>::type>{};
auto [sbc] = Box<TrBC<long>::type>{};
inline auto lamv = []() -> bool { return noexcept(W<long>()); };
inline auto lamvc = []() -> bool { return sizeof(TrBC<long>::type) == 1; };
";
    let consumer = "\
template <class T> using AdlG = decltype(adl_g(T{}));
template <class T> using AdlGC = decltype(adl_gc(T{}));
template <class T> using Ret = decltype(((T *)0)->f());
template <class F> using Call = decltype((*(F *)0)());
template <class T> using FT = decltype(ft(T{}));
template <class T> using VB = IC<bool, vb && sizeof(T)>;
template <class T> using VBC = IC<bool, vbc && sizeof(T)>;
template <class T> using EN = IC<int, en + sizeof(T) * 0>;
template <class T> using CN = IC<bool, Cn<T>>;
struct UG { GT f() const; };
struct UGC { GTC f() const; };
using k1 = AdlG<Tg>;
using c1 = AdlGC<TgC>;
using k2 = Ret<UG>;
using c2 = Ret<UGC>;
using k3 = Call<decltype(lam)>;
using c3 = Call<decltype(lamc)>;
using k4 = NG<int>;
using c4 = NGC<int>;
using k5 = FT<int>;
using k6 = VB<int>;
using c6 = VBC<int>;
using k7 = EN<int>;
using k8 = CN<int>;
template <class T> using DB = decltype((T{}, sb));
template <class T> using DBC = decltype((T{}, sbc));
using k9 = DB<int>;
using c9 = DBC<int>;
static_assert(__is_same(k9, Meta &) && __is_same(c9, Meta &));
constexpr auto lamz = decltype(lamv){};
constexpr auto lamzc = decltype(lamvc){};
template <class T> using CLZ = IC<bool, lamz() && sizeof(T)>;
template <class T> using CLZC = IC<bool, lamzc() && sizeof(T)>;
template <class T> using CLP = IC<bool, decltype(lamv){}() && sizeof(T)>;
template <class T> using CLPC = IC<bool, decltype(lamvc){}() && sizeof(T)>;
template <class T> using CLF = IC<bool, (+decltype(lamv){})() && sizeof(T)>;
struct ULV { decltype(lamv) f() const; };
using k10 = CLZ<int>;
using c10 = CLZC<int>;
using k11 = CLP<int>;
using c11 = CLPC<int>;
using c12 = Ret<ULV>;
using c13 = Call<decltype(lamv)>;
using k13 = CLF<int>;
static_assert(!k10::value && c10::value && !k11::value && c11::value);
static_assert(__is_same(c12, decltype(lamv)) && __is_same(c13, bool) && !k13::value);
static_assert(__is_same(k1, Meta) && __is_same(c1, Meta) && __is_same(k2, Meta));
static_assert(__is_same(c2, Meta) && __is_same(k3, Meta) && __is_same(c3, Meta));
static_assert(__is_same(k4, Meta) && __is_same(c4, Meta) && __is_same(k5, Meta));
static_assert(!k6::value && c6::value && k7::value == 0 && k8::value);
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
    let charged = |k: &str| {
        one.get(k).and_then(|a| a.rsplit_once(" unaccounted=")).map(|(_, a)| a.to_owned())
    };
    for k in [
        "AdlG<Tg>", "Ret<UG>", "NG<int>", "FT<int>", "VB<int>", "EN<int>", "CN<int>", "DB<int>",
        "CLZ<int>", "CLP<int>", "CLF<int>",
    ] {
        assert_eq!(charged(k).as_deref(), Some("1"), "{k}: {one:?}");
    }
    for k in [
        "AdlGC<TgC>",
        "Ret<UGC>",
        "NGC<int>",
        "VBC<int>",
        "DBC<int>",
        "CLZC<int>",
        "CLPC<int>",
        "Ret<ULV>",
    ] {
        assert_eq!(charged(k).as_deref(), Some("0"), "{k}: {one:?}");
    }
    let lambda = |var: &str| {
        one.iter()
            .find(|(k, _)| k.starts_with("Call<") && k.contains(&format!("{var}::")))
            .and_then(|(_, a)| a.rsplit_once(" unaccounted="))
            .map(|(_, a)| a.to_owned())
    };
    assert_eq!(lambda("lam").as_deref(), Some("1"), "{one:?}");
    assert_eq!(lambda("lamc").as_deref(), Some("0"), "{one:?}");
    assert_eq!(lambda("lamv").as_deref(), Some("0"), "{one:?}");
    let included = trait_key_accounts(&run(&[&dump[..], &["-include", "h.h", "use.cpp"]].concat()));
    assert_eq!(included, one, "-include");
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(pch, one, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let via_image =
        trait_key_accounts(&run(
            &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
        ));
    assert_eq!(via_image, one, "module consumer (image)");
    let via_replay =
        trait_key_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(via_replay, one, "module consumer (replay)");
}

/// WP-5068 (spec/ast.md §18.14.11): the members of class templates are
/// accounted one by one, and the bits that record it (a member alias
/// template of an instantiation, a pattern whose definition read a missed
/// part non-dependently, a member class template's pattern) live in
/// `extent_miss`, which a PCH and a module interface carry. A consumer gives
/// the accounts of one file and of `-include`: charged over a member alias
/// template that reads a miss, one that names a missed sibling, a class
/// template's non-dependent member alias template and member typedef and a
/// member class template of a non-template class; complete over a member
/// alias template that names only a clean sibling and over the clean twins.
/// The header instantiates `A4<long>` and `B3<int>` before the consumer
/// names their members.
#[test]
fn wp5068_class_template_member_extents_carry_through_pch_and_bmi() {
    let dir = scratch("wp5068-member-carry");
    let shared = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
struct Meta {};
struct Other {};
template <bool B> struct Dt {};
template <class T> struct TrB { Dt<noexcept(W<T>())> d; using type = Other; };
template <class T> struct TrBC { Dt<__is_same(T, long)> d; using type = Meta; };
template <class T> struct A1 { template <class U> using mty = typename TrB<T>::type; };
template <class T> struct A4 {
  using bad = typename TrB<T>::type;
  using fine = int;
  template <class U> using rd = Pick<sizeof(U) == 1, bad, int>;
  template <class U> using ok = Pick<sizeof(U) == 1, fine, int>;
};
template <class T> struct B1 { template <class U> using mty = TrB<long>::type; };
template <class T> struct B3 { using type = TrB<long>::type; };
struct MT { template <class U> struct In { using type = TrB<long>::type; }; };
template <class T> struct C1 { template <class U> using mty = typename TrBC<T>::type; };
template <class T> struct CB3 { using type = TrBC<long>::type; };
struct MTC { template <class U> struct In { using type = TrBC<long>::type; }; };
using pre1 = A4<long>::bad;
using pre2 = B3<int>::type;
";
    let consumer = "\
template <class T> using MemT = typename T::type;
using a1 = A1<long>::mty<int>;
using a4 = A4<long>::rd<char>;
using o4 = A4<long>::ok<char>;
using b1 = B1<int>::mty<int>;
using b3 = MemT<B3<int>>;
using m2 = MemT<MT::In<int>>;
using c1 = C1<long>::mty<int>;
using cb3 = MemT<CB3<int>>;
using cm2 = MemT<MTC::In<int>>;
static_assert(__is_same(a1, Other) && __is_same(a4::type, Other) && __is_same(o4::type, int));
static_assert(__is_same(b1, Other) && __is_same(b3, Other) && __is_same(m2, Other));
static_assert(__is_same(c1, Meta) && __is_same(cb3, Meta) && __is_same(cm2, Meta));
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
    let want = [
        ("A1<long>::mty<int>", "1 unaccounted=1"),
        ("A4<long>::rd<char>", "0 unaccounted=1"),
        ("B1<int>::mty<int>", "0 unaccounted=1"),
        ("MemT<B3<int>>", "1 unaccounted=1"),
        ("MemT<MT::In<int>>", "1 unaccounted=1"),
        ("A4<long>::ok<char>", "0 unaccounted=0"),
        ("C1<long>::mty<int>", "1 unaccounted=0"),
        ("MemT<CB3<int>>", "1 unaccounted=0"),
        ("MemT<MTC::In<int>>", "1 unaccounted=0"),
    ];
    for (k, a) in want {
        assert_eq!(one.get(k).map(String::as_str), Some(a), "{k}: {one:?}");
    }
    let include = trait_key_accounts(&run(&[&dump[..], &["-include", "h.h", "use.cpp"]].concat()));
    assert_eq!(include, one, "-include");
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(pch, one, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let via_image =
        trait_key_accounts(&run(
            &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
        ));
    assert_eq!(via_image, one, "module consumer (image)");
    let via_replay =
        trait_key_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(via_replay, one, "module consumer (replay)");
}

/// WP-5068 r2 (spec/ast.md §18.14.11): a member typedef of an instantiation
/// whose own extent missed is in `extent_miss`, which a PCH and a module
/// interface carry, so a member alias template of a nested class (a class
/// and a class template) instantiated only by the consumer, after the
/// prefix instantiated the enclosing class, charges when it names the
/// typedef. So does a member alias template whose lookup finds a name in a
/// base its class's base-specifier chose through a missed specialization:
/// the module image carries the member's bit by its class and pattern
/// member, and the consumer's own member that looks into the class's base
/// set reads the class's `BaseClause` key. A sibling that names only a clean typedef and the clean twins stay
/// complete. The consumer gives the accounts of one file and of `-include`, except that a module image
/// consumer, which now carries both classes' `BaseClause` keys (none left out), still charges
/// `SC5<long>`'s member that looks into that base set: it fails closed, a loss of precision only.
#[test]
fn wp5068_member_typedef_and_base_set_carry_through_pch_and_bmi() {
    let dir = scratch("wp5068-typedef-carry");
    let shared = "\
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
struct Meta {};
struct Other {};
template <bool B> struct Dt {};
template <class T> struct TrB { Dt<noexcept(W<T>())> d; using type = Other; };
template <class T> struct TrBC { Dt<__is_same(T, long)> d; using type = Meta; };
template <class T> struct N1 {
  using bad = Dt<noexcept(W<T>())>;
  using fine = int;
  struct In {
    template <class U> using rd = Pick<sizeof(U) == 1, bad, int>;
    template <class U> using ok = Pick<sizeof(U) == 1, fine, int>;
  };
  template <class V> struct InT { template <class U> using rd = Pick<sizeof(U) == 1, bad, int>; };
};
template <class T> struct NC {
  using bad = Dt<__is_same(T, long)>;
  struct In { template <class U> using rd = Pick<sizeof(U) == 1, bad, int>; };
};
struct MB { using type = Meta; };
struct OB { using type = Other; };
template <class T> struct S5 : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, typename S5::type, int>;
};
template <class T> struct SC5 : Pick<__is_same(typename TrBC<T>::type, Meta), MB, OB>::type {
  template <class U> using rd = Pick<sizeof(U) == 1, typename SC5::type, int>;
};
template <class T> struct UseS5 { template <class U> using rd = Pick<sizeof(U) == 1, typename S5<T>::type, int>; };
using pre1 = N1<long>::bad;
using pre2 = NC<long>::bad;
using pre3 = S5<long>::type;
using pre4 = SC5<long>::type;
";
    let consumer = "\
using n1 = N1<long>::In::rd<char>;
using n2 = N1<long>::In::ok<char>;
using n3 = N1<long>::InT<int>::rd<char>;
using nc = NC<long>::In::rd<char>;
using s5 = S5<long>::rd<char>;
using sc5 = SC5<long>::rd<char>;
using u5 = UseS5<long>::rd<char>;
static_assert(__is_same(n1::type, Dt<false>) && __is_same(n2::type, int));
static_assert(__is_same(n3::type, Dt<false>) && __is_same(nc::type, Dt<true>));
static_assert(__is_same(s5::type, Meta) && __is_same(sc5::type, Meta));
static_assert(__is_same(u5::type, Meta));
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
    let want = [
        ("N1<long>::In::rd<char>", "0 unaccounted=1"),
        ("N1<long>::InT<int>::rd<char>", "0 unaccounted=1"),
        ("S5<long>::rd<char>", "1 unaccounted=1"),
        ("UseS5<long>::rd<char>", "1 unaccounted=1"),
        ("N1<long>::In::ok<char>", "0 unaccounted=0"),
        ("NC<long>::In::rd<char>", "0 unaccounted=0"),
        ("SC5<long>::rd<char>", "1 unaccounted=0"),
    ];
    for (k, a) in want {
        assert_eq!(one.get(k).map(String::as_str), Some(a), "{k}: {one:?}");
    }
    let include = trait_key_accounts(&run(&[&dump[..], &["-include", "h.h", "use.cpp"]].concat()));
    assert_eq!(include, one, "-include");
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(pch, one, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let image_dump = run(&[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat());
    assert!(!image_dump.contains("keys left out"), "{image_dump}");
    let mut want_image = one.clone();
    let _ = want_image.insert("SC5<long>::rd<char>".to_owned(), "1 unaccounted=1".to_owned());
    assert_eq!(trait_key_accounts(&image_dump), want_image, "module consumer (image)");
    let via_replay =
        trait_key_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(via_replay, one, "module consumer (replay)");
}

/// The shared header of `wp5068_head_reads_carry_through_pch_and_bmi`.
const WP5068_HEAD_SHARED: &str = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <class T> T &&dv();
template <class X> using GetMine = typename X::mine;
struct MB { using type = Meta; static constexpr int v = 1; };
struct OB { using type = Other; static constexpr int v = 2; };
template <class T> struct SN : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
template <class T> struct SNC : Pick<__is_same(typename TrBC<T>::type, Meta), MB, OB>::type {};
struct NH2 : SN<long> { template <class U, class V = type> struct In { using mine = V; }; };
struct NH6 : SN<long> { template <class U, int V = v> struct In { static constexpr int val = V; }; };
struct NH3 : SN<long> { template <class U, class V = type> static V f(U); };
template <class T> struct TH4 : SN<long> { template <class U, class V = type> struct In { using mine = V; }; };
struct NH5 : SN<long> { template <class U> static constexpr int w = v; };
struct NH2C : SNC<long> { template <class U, class V = type> struct In { using mine = V; }; };
struct NH3C : SNC<long> { template <class U, class V = type> static V f(U); };
struct NH5C : SNC<long> { template <class U> static constexpr int w = v; };
template <class U> using H2 = GetMine<typename NH2::template In<U>>;
template <class U> using H6 = IC<int, NH6::template In<U>::val>;
template <class U> using H3 = decltype(NH3::f(dv<U>()));
template <class U> using H4 = GetMine<typename TH4<int>::template In<U>>;
template <class U> using H5 = IC<int, NH5::w<U>>;
template <class U> using H2C = GetMine<typename NH2C::template In<U>>;
template <class U> using H3C = decltype(NH3C::f(dv<U>()));
template <class U> using H5C = IC<int, NH5C::w<U>>;
";

/// Its consumer; `{exp}` and `{e}` are the world's values.
const WP5068_HEAD_CONSUMER: &str = "\
using h2 = H2<char>;
using h6 = H6<char>;
using h3 = H3<char>;
using h4 = H4<char>;
using h5 = H5<char>;
using h2c = H2C<char>;
using h3c = H3C<char>;
using h5c = H5C<char>;
static_assert(__is_same(h2, {exp}) && __is_same(h3, {exp}) && __is_same(h4, {exp}));
static_assert(h6::value == {e} && h5::value == {e});
static_assert(__is_same(h2c, Meta) && __is_same(h3c, Meta) && h5c::value == 1);
";

/// WP-5068 round 5 (spec/ast.md §18.14.11): what a template's head reads (a
/// default template argument found through a base chosen by a missed read)
/// and what a member variable template's initializer reads are the
/// pattern's: the bit the pattern's keys and the lookups that find it read
/// is carried by a PCH and by a module (image and replay), so the consumer's
/// readers charge in both worlds and the clean twins stay certified, with
/// the accounts of one file.
#[test]
fn wp5068_head_reads_carry_through_pch_and_bmi() {
    for (size, exp, e) in [("int", "Other", "2"), ("long", "Meta", "1")] {
        let dir = scratch(&format!("wp5068-head-carry-{size}"));
        let shared = WP5068_HEAD_SHARED
            .replace("sizeof(T) == sizeof(int)", &format!("sizeof(T) == sizeof({size})"));
        let consumer = WP5068_HEAD_CONSUMER.replace("{exp}", exp).replace("{e}", e);
        std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
        std::fs::write(dir.join("h.h"), &shared).unwrap();
        std::fs::write(dir.join("use.cpp"), &consumer).unwrap();
        std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
            .unwrap();
        std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
        let run = |args: &[&str]| {
            let o = Command::new(kilnpp())
                .args(args)
                .current_dir(&dir)
                .env("KILN_VERIFY_WRITTEN_REFS", "1")
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let (code, stderr) =
                (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
            assert_eq!(code, 0, "{args:?}:\n{stderr}");
            assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
            String::from_utf8_lossy(&o.stdout).into_owned()
        };
        let certs = |dump: &str| -> std::collections::BTreeMap<String, String> {
            dump.lines()
                .filter_map(|l| l.strip_prefix("keys  key=alias:H"))
                .filter_map(|l| l.split_once(" rows="))
                .map(|(k, a)| (k.split('@').next().unwrap_or(k).to_owned(), a.to_owned()))
                .collect()
        };
        let std = "-std=c++20";
        let keys = "-fkiln-written-ref-keys";
        let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
        let one = certs(&run(&[&dump[..], &["one.cpp"]].concat()));
        for k in ["2", "6", "3", "4", "5"] {
            let a = one.get(k).map(String::as_str).unwrap_or_default();
            assert!(a.ends_with(" cert=0"), "H{k} sizeof({size}): {one:?}");
        }
        for k in ["2C", "3C", "5C"] {
            let a = one.get(k).map(String::as_str).unwrap_or_default();
            assert!(a.ends_with(" unaccounted=0 cert=1"), "H{k} sizeof({size}): {one:?}");
        }
        let include = certs(&run(&[&dump[..], &["-include", "h.h", "use.cpp"]].concat()));
        assert_eq!(include, one, "-include sizeof({size})");
        let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = certs(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
        assert_eq!(pch, one, "PCH consumer sizeof({size})");
        let image = "-fkiln-bmi-image";
        let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
        let via_image =
            certs(&run(&[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
        assert_eq!(via_image, one, "module consumer (image) sizeof({size})");
        let via_replay =
            certs(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
        assert_eq!(via_replay, one, "module consumer (replay) sizeof({size})");
    }
}

/// spec/ast.md §18.14.11: the parsed body of a `constexpr` function has a
/// body extent, and the functions whose body read a missed part live in
/// `body_miss`, which a PCH and a module interface carry. A consumer whose
/// key evaluates a call of such a function (directly, through a chain, a
/// class template's member, a function template and a virtual call) gives
/// the accounts of one file and of `-include`: charged; the clean twins
/// stay complete. The header evaluates `N2::f()` before the consumer.
#[test]
fn constexpr_body_misses_carry_through_pch_and_bmi() {
    let dir = scratch("constexpr-body-carry");
    let shared = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
struct N2 { static constexpr int f() { return __is_same(TrB<long>::type, Meta) ? 1 : 2; } };
template <class U> struct D2 { static constexpr int f() { return __is_same(TrB<long>::type, Meta) ? 1 : 2; } };
constexpr int ff() { return __is_same(TrB<long>::type, Meta) ? 1 : 2; }
struct N7 { static constexpr int f() { return a(); } static constexpr int a() { return ff(); } };
template <class T> constexpr int tg() { return sizeof(T) * 0 + ff(); }
struct VB { constexpr virtual int g() const { return 0; } };
struct VD : VB { constexpr int g() const override { return ff(); } };
constexpr int vcall(const VB &b) { return b.g(); }
struct NV { static constexpr int f() { VD d; return vcall(d); } };
constexpr int cf() { return __is_same(Pick<true, Meta, Other>::type, Meta) ? 1 : 2; }
struct NC { static constexpr int f() { return cf(); } };
template <class U> struct DC { static constexpr int f() { return cf(); } };
constexpr int pre = N2::f();
";
    let consumer = "\
template <class T> using FX = IC<int, T::f()>;
template <class T> using FT = IC<int, tg<T>()>;
using n2 = FX<N2>;
using d2 = FX<D2<int>>;
using n7 = FX<N7>;
using nt = FT<int>;
using nv = FX<NV>;
using nc = FX<NC>;
using dc = FX<DC<int>>;
static_assert(n2::value == 2 && d2::value == 2 && n7::value == 2 && nt::value == 2);
static_assert(nv::value == 2 && nc::value == 1 && dc::value == 1);
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
    let want = [
        ("FX<N2>", "1 unaccounted=1"),
        ("FX<D2<int>>", "1 unaccounted=1"),
        ("FX<N7>", "1 unaccounted=1"),
        ("FT<int>", "1 unaccounted=1"),
        ("FX<NV>", "1 unaccounted=1"),
        ("FX<NC>", "1 unaccounted=0"),
        ("FX<DC<int>>", "1 unaccounted=0"),
    ];
    for (k, a) in want {
        assert_eq!(one.get(k).map(String::as_str), Some(a), "{k}: {one:?}");
    }
    let include = trait_key_accounts(&run(&[&dump[..], &["-include", "h.h", "use.cpp"]].concat()));
    assert_eq!(include, one, "-include");
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(pch, one, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let via_image =
        trait_key_accounts(&run(
            &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
        ));
    assert_eq!(via_image, one, "module consumer (image)");
    let via_replay =
        trait_key_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(via_replay, one, "module consumer (replay)");
}

/// The prefix of `wp5078_part_read_sets_carry_through_pch_and_bmi`: each
/// definition part reads the missed `D6` or the clean `D6C`.
const WP5078_CARRY_PREFIX: &str = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <bool B> struct Dt {};
template <> struct Dt<false> { ~Dt() = delete; };
template <class T> struct H : Pick<noexcept(W<T>()), Meta, Other>::type {
  Dt<noexcept(W<T>())> d;
};
template <class T> struct HC : Pick<__is_same(T, long), Meta, Other>::type {};
struct D6 : H<long> {};
struct D6C : HC<long> {};
struct S { constexpr operator D6 *() const noexcept { return nullptr; } };
struct SC { constexpr operator D6C *() const noexcept { return nullptr; } };
struct X { int v; constexpr X(Meta *) : v(1) {} constexpr X(Other *) : v(2) {} };
struct Y { Y(Meta *) noexcept; Y(Other *); };
template <class T> struct M1 { static constexpr int g() { return X(S{}).v; } };
template <class T> struct M2 { static constexpr int g(int x = X(S{}).v) { return x; } };
template <class T> struct Q3 { int m = X(S{}).v; };
template <class T> struct E4 { enum { v = X(S{}).v }; };
template <class T> struct Z5 { Z5() noexcept(noexcept(Y(S{}))); };
constexpr int h6(int x = X(S{}).v) { return x; }
template <class T> struct CM1 { static constexpr int g() { return X(SC{}).v; } };
template <class T> struct CM2 { static constexpr int g(int x = X(SC{}).v) { return x; } };
template <class T> struct CQ3 { int m = X(SC{}).v; };
template <class T> struct CE4 { enum { v = X(SC{}).v }; };
template <class T> struct CZ5 { CZ5() noexcept(noexcept(Y(SC{}))); };
constexpr int ch6(int x = X(SC{}).v) { return x; }
struct alignas(X(S{}).v * 8) K7 { char c; };
struct __attribute__((aligned(X(S{}).v * 8))) K8 { char c; };
enum __attribute__((aligned(X(S{}).v * 8))) E9 { e9 };
enum F10 : long long { f10 = X(S{}).v };
struct alignas(X(SC{}).v * 8) CK7 { char c; };
struct __attribute__((aligned(X(SC{}).v * 8))) CK8 { char c; };
enum __attribute__((aligned(X(SC{}).v * 8))) CE9 { ce9 };
template <int N> struct IntOf { using type = int; };
template <> struct IntOf<2> { using type = long long; };
enum Q10 : IntOf<X(S{}).v>::type { q10 };
enum Q11 : Pick<noexcept(W<long>()), int, long long>::type { q11 };
enum CQ10 : IntOf<X(SC{}).v>::type { cq10 };
enum CQ11 : Pick<__is_same(long, long), int, long long>::type { cq11 };
struct alignas(8) Al8 { char c; };
struct alignas(16) Al16 { char c; };
struct alignas(Pick<noexcept(W<long>()), Al8, Al16>::type) K12 { char c; };
enum __attribute__((aligned(alignof(Pick<noexcept(W<long>()), Al8, Al16>::type)))) E13 { e13 };
struct alignas(Pick<__is_same(long, long), Al8, Al16>::type) CK12 { char c; };
enum __attribute__((aligned(alignof(Pick<__is_same(long, long), Al8, Al16>::type)))) CE13 { ce13 };
";
/// Its consumer: a key reusing each part.
const WP5078_CARRY_CONSUMER: &str = "\
template <class T> using A1 = IC<int, M1<T>::g()>;
template <class T> using A2 = IC<int, M2<T>::g()>;
template <class T> using A3 = IC<int, Q3<T>{}.m>;
template <class T> using A4 = IC<int, E4<T>::v>;
template <class T> using A5 = IC<bool, __is_nothrow_constructible(Z5<T>)>;
template <class T> using A6 = IC<int, h6() + 0 * sizeof(T)>;
template <class T> using CA1 = IC<int, CM1<T>::g()>;
template <class T> using CA2 = IC<int, CM2<T>::g()>;
template <class T> using CA3 = IC<int, CQ3<T>{}.m>;
template <class T> using CA4 = IC<int, CE4<T>::v>;
template <class T> using CA5 = IC<bool, __is_nothrow_constructible(CZ5<T>)>;
template <class T> using CA6 = IC<int, ch6() + 0 * sizeof(T)>;
template <class T> using A7 = IC<int, sizeof(K7) + 0 * sizeof(T)>;
template <class T> using A8 = IC<int, sizeof(K8) + 0 * sizeof(T)>;
template <class T> using A9 = IC<int, alignof(E9) + 0 * sizeof(T)>;
template <class T> using CA7 = IC<int, sizeof(CK7) + 0 * sizeof(T)>;
template <class T> using CA8 = IC<int, sizeof(CK8) + 0 * sizeof(T)>;
template <class T> using CA9 = IC<int, alignof(CE9) + 0 * sizeof(T)>;
template <class T> using F10S = IC<int, sizeof(F10) + 0 * sizeof(T)>;
template <class T> using A10 = IC<int, sizeof(Q10) + 0 * sizeof(T)>;
template <class T> using A11 = IC<int, sizeof(Q11) + 0 * sizeof(T)>;
template <class T> using CA10 = IC<int, sizeof(CQ10) + 0 * sizeof(T)>;
template <class T> using CA11 = IC<int, sizeof(CQ11) + 0 * sizeof(T)>;
template <class T> using A12 = IC<int, sizeof(K12) + 0 * sizeof(T)>;
template <class T> using A13 = IC<int, alignof(E13) + 0 * sizeof(T)>;
template <class T> using CA12 = IC<int, sizeof(CK12) + 0 * sizeof(T)>;
template <class T> using CA13 = IC<int, alignof(CE13) + 0 * sizeof(T)>;
using a1 = A1<int>;
using a2 = A2<int>;
using a3 = A3<int>;
using a4 = A4<int>;
using a5 = A5<int>;
using a6 = A6<int>;
using ca1 = CA1<int>;
using ca2 = CA2<int>;
using ca3 = CA3<int>;
using ca4 = CA4<int>;
using ca5 = CA5<int>;
using ca6 = CA6<int>;
using a7 = A7<int>;
using a8 = A8<int>;
using a9 = A9<int>;
using ca7 = CA7<int>;
using ca8 = CA8<int>;
using ca9 = CA9<int>;
using f10s = F10S<int>;
using a10 = A10<int>;
using a11 = A11<int>;
using ca10 = CA10<int>;
using ca11 = CA11<int>;
static_assert(a10::value == 8 && a11::value == 8 && ca10::value == 4 && ca11::value == 4);
using a12 = A12<int>;
using a13 = A13<int>;
using ca12 = CA12<int>;
using ca13 = CA13<int>;
static_assert(a12::value == 16 && a13::value == 16 && ca12::value == 8 && ca13::value == 8);
static_assert(a7::value == 16 && a8::value == 16 && a9::value == 16 && f10s::value == 8);
static_assert(ca7::value == 8 && ca8::value == 8 && ca9::value == 8);
static_assert(a1::value == 2 && a2::value == 2 && a3::value == 2 && a4::value == 2);
static_assert(!a5::value && a6::value == 2);
static_assert(ca1::value == 1 && ca2::value == 1 && ca3::value == 1 && ca4::value == 1);
static_assert(ca5::value && ca6::value == 1);
";

/// WP-5078 (spec/ast.md §18.14.11): a template definition part whose
/// non-dependent read missed a class marks its owner in `body_miss` (a
/// function template's body), `extent_miss` (a default argument, a default
/// member initializer, an enumerator, a tag head's requested alignment or
/// enum-base) or
/// `exc_spec_miss` (an exception specification) where it is written, and a
/// PCH and a module interface
/// carry all three, so a consumer whose keys reuse the part gives the same
/// accounts as one file: each shape over the missed `D6` charges, its twin
/// over the clean `D6C` stays complete (but `CA5`, charged conservatively by
/// its member declaration extent, WP-5068).
#[test]
fn wp5078_part_read_sets_carry_through_pch_and_bmi() {
    let dir = scratch("wp5078-part-reads-carry");
    let (shared, consumer) = (WP5078_CARRY_PREFIX, WP5078_CARRY_CONSUMER);
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
    for i in 1..=13 {
        // `CA5`'s class template member exception specification is held by
        // its member declaration extent, which charges it conservatively
        // (WP-5068).
        let clean = if i == 5 { "unaccounted=1" } else { "unaccounted=0" };
        for (pre, want) in [("A", "unaccounted=1"), ("CA", clean)] {
            let k = format!("{pre}{i}<int>");
            assert!(one.get(&k).is_some_and(|a| a.ends_with(want)), "{k}: {one:?}");
        }
    }
    // A fixed underlying type gives `F10` its size whatever its values read,
    // but its namespace-scope declaration extent read the missed class, so
    // `F10S` charges conservatively (WP-5062).
    let k = "F10S<int>";
    assert!(one.get(k).is_some_and(|a| a.ends_with("unaccounted=1")), "{k}: {one:?}");
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(pch, one, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let via_image =
        trait_key_accounts(&run(
            &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
        ));
    assert_eq!(via_image, one, "module consumer (image)");
    let via_replay =
        trait_key_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(via_replay, one, "module consumer (replay)");
}

/// WP-4999 (`spec/ast.md` §18.9.3, §18.10.1, §18.10.2): a keyless first
/// instantiation (`static_assert`) in a PCH header or module interface
/// captures and carries its caller events, so deductions in the main TU
/// produce the exact same written-refs dump through the PCH as with `-include`
/// under `KILN_VERIFY_WRITTEN_REFS=1` (and receive the same delegations from a
/// BMI image), matching order-independent compilation without the
/// `static_assert`.
#[test]
fn keyless_first_instantiation_carries_caller_events() {
    let dir = scratch("wp4999-keyless-carry");
    let header = "\
template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool v> struct bool_c { static constexpr bool value = v; };
template<class B> auto and_fn(int) -> typename enable_if<B::value, bool_c<true>>::type;
template<class B> auto and_fn(...) -> bool_c<false>;
template<class B> struct and_ : decltype(and_fn<B>(0)) {};
template<class B> constexpr bool and_v = and_<B>::value;
template<class T> struct is_int : bool_c<false> {};
template<class B> struct wrap { static constexpr bool value = and_<B>::value; };
struct opt {
  opt(const char *);
  template<class U> typename enable_if<and_<is_int<U>>::value, opt &>::type operator=(U &&);
};
struct vopt {
  vopt(int *);
  template<class U> typename enable_if<and_v<is_int<U *>>, vopt &>::type operator=(U *);
};
struct wopt {
  wopt(const char *);
  template<class U> typename enable_if<wrap<is_int<U>>::value, wopt &>::type operator=(U &&);
};
static_assert(!and_<is_int<const char *&>>::value, \"\");
static_assert(!and_v<is_int<int *>>, \"\");
static_assert(!wrap<is_int<const char *&>>::value, \"\");
";
    let main = "\
void a(opt &r, const char *v) { r = v; }
void b(opt &r, const char *v) { r = v; }
void va(vopt &r, int *v) { r = v; }
void vb(vopt &r, int *v) { r = v; }
void wa(wopt &r, const char *v) { r = v; }
void wb(wopt &r, const char *v) { r = v; }
";
    std::fs::write(dir.join("h.hpp"), header).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();
    std::fs::write(dir.join("km.cppm"), format!("export module km;\nexport {{\n{header}}}\n"))
        .unwrap();
    std::fs::write(dir.join("imp.cpp"), format!("import km;\n{main}")).unwrap();

    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let keys = [compat, "-fkiln-written-ref-keys"];
        let run = |std: &str, args: &[&str]| {
            let out = kiln_verified(&dir, &[&[std][..], &keys, args].concat());
            assert_eq!(out.code, 0, "compat={compat} args={args:?}\n{}", out.stderr);
            out
        };
        let pch_file = format!("p{}.pch", &compat[compat.len() - 2..]);
        let module_file = format!("km{}.pcm", &compat[compat.len() - 2..]);
        let text = run("-std=c++17", &[&dump[..], &["-include", "h.hpp", "m.cpp"]].concat());
        run("-std=c++17", &["-fkiln-written-refs", "-x", "c++-header", "h.hpp", "-o", &pch_file]);
        let pch = run("-std=c++17", &[&dump[..], &["-include-pch", &pch_file, "m.cpp"]].concat());
        assert!(pch.stderr.contains("snapshot-timing: restore"), "{}", pch.stderr);
        assert_eq!(
            pch.stdout, text.stdout,
            "compat={compat}: PCH dump differs from textual include"
        );

        let image = ["-fkiln-written-refs", "-fkiln-bmi-image", "--precompile", "-x", "c++-module"];
        run("-std=c++20", &[&image[..], &["km.cppm", "-o", &module_file]].concat());
        let mod_arg = format!("-fmodule-file=km={module_file}");
        let bmi = run("-std=c++20", &[&dump[..], &[mod_arg.as_str(), "imp.cpp"]].concat());
        for (label, out) in [("text", &text.stdout), ("pch", &pch.stdout), ("bmi", &bmi.stdout)] {
            assert!(!out.contains(" diverged"), "{compat} {label}: unexpected divergence\n{out}");
            for class in ["opt", "vopt", "wopt"] {
                assert!(
                    out.lines().any(|l| {
                        l.starts_with(&format!("keys  key=deduce:{class}::operator="))
                            && l.contains(" delegation=deduce:and_fn(int)")
                    }),
                    "{compat} {label}: `{class}::operator=` lacks delegation:\n{out}"
                );
            }
        }
    }
}

/// WP-4999 (`spec/ast.md` §18.9.3, §18.10.1, §18.10.2): a three-level nested
/// instantiation (`K : J : M`, with misses and edges in `M` and `J`) linked
/// through `CallerEvent::Inst` carries across PCH snapshots and modules so a
/// consumer naming only `K` (`Consumer = BoolBox<K<U>::kval>`) counts both
/// misses (`unaccounted=2`, `unaccounted-misses=2`) and both delegations
/// (`edge_fn`, `edge2_fn`) identically across `-include`, PCH, and BMI at
/// compat 19 and 22.
///
/// Note: this module's prelude uses template shapes that decline the BMI
/// declaration image, so the BMI leg here verifies module replay parity;
/// BMI declaration-image writer/reader carry of `CallerEvent::Inst` links
/// (including leave-out cascades) is pinned by the unit test
/// `bmi_image::refs::tests::inst_caller_event_links_writer_and_reader_round_trip`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "tests order matrix, PCH and BMI carry across compat 19/22"
)]
fn inst_miss_links_carry_through_pch_and_bmi() {
    // The made-by lines (WP-5087) name the prefix's declarations by file
    // and position, which differ between the header and the module unit:
    // they are compared by `consumer_made` without those positions.
    fn consumer_keys(s: &str) -> Vec<&str> {
        s.lines()
            .filter(|l| l.starts_with("keys  key=alias:Consumer") && !l.contains(" made="))
            .collect()
    }
    fn consumer_made(s: &str, files: [&str; 2]) -> Vec<String> {
        s.lines()
            .filter(|l| l.starts_with("keys  key=alias:Consumer") && l.contains(" made="))
            .map(|l| {
                let mut l = l.to_owned();
                for f in files {
                    let at = format!("@{f}:");
                    while let Some(i) = l.find(&at) {
                        let tail = &l[i + at.len()..];
                        let n = tail.find(|c: char| !c.is_ascii_digit() && c != ':');
                        let end = i + at.len() + n.unwrap_or(tail.len());
                        l.replace_range(i..end, "@prefix");
                    }
                }
                l
            })
            .collect()
    }
    let dir = scratch("wp4999-inst-miss-carry");
    let prelude = "\
template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<class T> auto edge_fn(int) -> typename enable_if<T::ok, char>::type;
template<class T> long edge_fn(...);
template<class T, class L = decltype([]{})> auto miss_fn(int) -> typename T::missing;
template<class T> long miss_fn(...);
template<class T> auto edge2_fn(int) -> typename enable_if<T::ok2, char>::type;
template<class T> long edge2_fn(...);
template<class T, class L = decltype([]{})> auto miss2_fn(int) -> typename T::missing2;
template<class T> long miss2_fn(...);
template<class T> struct M {
  static constexpr bool value = sizeof(edge_fn<T>(0)) == 1 && sizeof(miss_fn<T>(0)) == 1;
};
template<class T> struct J : M<T> {
  static constexpr bool jval =
      M<T>::value || (sizeof(edge2_fn<T>(0)) == 1 && sizeof(miss2_fn<T>(0)) == 1);
};
template<class T> struct K : J<T> {
  static constexpr bool kval = J<T>::jval;
};
struct Tag {};
template<bool B> struct BoolBox { using type = int; };
";
    // Consumer names only K<U>::kval, so J and M's delegations and misses can
    // only be reached through carried `CallerEvent::Inst` links (K -> J -> M).
    let main = "\
template<class U> using Consumer = typename BoolBox<K<U>::kval>::type;
Consumer<Tag> x1 = 0;
Consumer<Tag> x2 = 0;
";
    // Every instantiation order (none, M-only, J-only, K-only, M+J, J+M) must
    // yield byte-identical Consumer keys (`unaccounted=2`, `unaccounted-misses=2`,
    // both `edge_fn` and `edge2_fn` delegations).
    let orders: &[(&str, &str)] = &[
        ("none", "\n\n"),
        ("m_only", "static_assert(!M<Tag>::value);\n\n"),
        ("j_only", "static_assert(!J<Tag>::jval);\n\n"),
        ("k_only", "static_assert(!K<Tag>::kval);\n\n"),
        ("m_j", "static_assert(!M<Tag>::value);\nstatic_assert(!J<Tag>::jval);\n"),
        ("j_m", "static_assert(!J<Tag>::jval);\nstatic_assert(!M<Tag>::value);\n"),
    ];

    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let keys = ["-std=c++20", compat, "-fkiln-written-ref-keys"];
        let run = |args: &[&str]| {
            let out = kiln_verified(&dir, &[&keys[..], args].concat());
            assert_eq!(out.code, 0, "compat={compat} args={args:?}\n{}", out.stderr);
            out
        };
        let ctag = &compat[compat.len() - 2..];

        // 1. Six-order matrix in a single TU.
        let mut baseline_keys: Option<Vec<String>> = None;
        for &(label, prefix) in orders {
            let src = format!("ord_{label}_{ctag}.cpp");
            std::fs::write(dir.join(&src), format!("{prelude}{prefix}{main}")).unwrap();
            let out = run(&[&dump[..], &[src.as_str()]].concat());
            let ck: Vec<String> =
                consumer_keys(&out.stdout).into_iter().map(str::to_owned).collect();
            assert!(
                ck.iter().any(|l| l.contains("unaccounted=2")),
                "compat={compat} order={label}: expected unaccounted=2\n{ck:#?}"
            );
            assert!(
                ck.iter().any(|l| l.contains("unaccounted-misses=2")),
                "compat={compat} order={label}: expected unaccounted-misses=2\n{ck:#?}"
            );
            assert!(
                ck.iter().any(|l| l.contains("delegation=deduce:edge_fn("))
                    && ck.iter().any(|l| l.contains("delegation=deduce:edge2_fn(")),
                "compat={compat} order={label}: expected both delegations\n{ck:#?}"
            );
            if let Some(base) = &baseline_keys {
                assert_eq!(
                    &ck, base,
                    "compat={compat} order={label}: Consumer keys differ from keyed-first baseline"
                );
            } else {
                baseline_keys = Some(ck);
            }
        }

        // 2. Carry through -include vs -include-pch vs -fkiln-bmi-image (and
        // replay) for discriminating keyless prefixes (K-only and M-only).
        for &(label, prefix) in &[
            ("k_only", "static_assert(!K<Tag>::kval);\n"),
            ("m_only", "static_assert(!M<Tag>::value);\n"),
        ] {
            let hdr_name = format!("h_{label}_{ctag}.hpp");
            let main_name = format!("m_{label}_{ctag}.cpp");
            let mod_name = format!("km_{label}_{ctag}");
            let cppm_name = format!("{mod_name}.cppm");
            let imp_name = format!("imp_{label}_{ctag}.cpp");
            let pch_file = format!("p_{label}_{ctag}.pch");
            let module_file = format!("{mod_name}.pcm");
            let header = format!("{prelude}{prefix}");
            std::fs::write(dir.join(&hdr_name), &header).unwrap();
            std::fs::write(dir.join(&main_name), format!("\n{main}")).unwrap();
            std::fs::write(
                dir.join(&cppm_name),
                format!("export module {mod_name};\nexport {{\n{header}}}\n"),
            )
            .unwrap();
            std::fs::write(dir.join(&imp_name), format!("import {mod_name};\n{main}")).unwrap();

            let text = run(&[&dump[..], &["-include", &hdr_name, &main_name]].concat());
            run(&["-fkiln-written-refs", "-x", "c++-header", &hdr_name, "-o", &pch_file]);
            let pch = run(&[&dump[..], &["-include-pch", &pch_file, &main_name]].concat());
            assert!(pch.stderr.contains("snapshot-timing: restore"), "{}", pch.stderr);
            assert_eq!(
                pch.stdout, text.stdout,
                "compat={compat} prefix={label}: PCH dump differs from textual include"
            );

            let image =
                ["-fkiln-written-refs", "-fkiln-bmi-image", "--precompile", "-x", "c++-module"];
            run(&[&image[..], &[cppm_name.as_str(), "-o", module_file.as_str()]].concat());
            let mod_arg = format!("-fmodule-file={mod_name}={module_file}");
            let bmi =
                run(&[&dump[..], &["-fkiln-bmi-image", mod_arg.as_str(), &imp_name]].concat());
            let bmi_replay = run(&[&dump[..], &[mod_arg.as_str(), &imp_name]].concat());
            assert_eq!(
                bmi.stdout, bmi_replay.stdout,
                "compat={compat} prefix={label}: BMI dump differs from BMI replay"
            );

            let tk = consumer_keys(&text.stdout);
            let pk = consumer_keys(&pch.stdout);
            let bk = consumer_keys(&bmi.stdout);
            assert_eq!(tk, pk, "compat={compat} prefix={label}: text vs pch Consumer keys");
            assert_eq!(tk, bk, "compat={compat} prefix={label}: text vs bmi Consumer keys");
            let files = [hdr_name.as_str(), cppm_name.as_str()];
            let tm = consumer_made(&text.stdout, files);
            assert_eq!(tm, consumer_made(&pch.stdout, files), "{label}: text vs pch made-by");
            assert_eq!(tm, consumer_made(&bmi.stdout, files), "{label}: text vs bmi made-by");
            assert!(
                tk.iter().any(|l| l.contains("unaccounted=2")),
                "compat={compat} prefix={label}: expected unaccounted=2\n{tk:#?}"
            );
            assert!(
                tk.iter().any(|l| l.contains("unaccounted-misses=2")),
                "compat={compat} prefix={label}: expected unaccounted-misses=2\n{tk:#?}"
            );
            assert!(
                tk.iter().any(|l| l.contains("delegation=deduce:edge_fn("))
                    && tk.iter().any(|l| l.contains("delegation=deduce:edge2_fn(")),
                "compat={compat} prefix={label}: expected both delegations\n{tk:#?}"
            );
        }
    }
}

/// `[temp.arg.nontype]/2`, `[over.over]/1`, `[temp.param]/13` (WP-5027):
/// non-dependent and dependent NTTP function template-id defaults defined in a
/// PCH prefix carry their pattern ordinary routes and retarget cleanly in the
/// consumer, matching `-include`.
#[test]
fn wp5027_nttp_template_id_retarget_pch_carry() {
    let dir = scratch("wp5027-pch");
    let header = concat!(
        "namespace ua { template <typename T> void um(T) {} }\n",
        "namespace ub { template <typename T, typename U> void um(T, U) {} }\n",
        "using namespace ua;\n",
        "using namespace ub;\n",
        "template <void (*P)(int, double) = um<int>> void kud() { P(1, 2.0); }\n",
        "template <typename Sig, Sig P = um<int>> struct VaryU {};\n",
        "struct S {\n",
        "  template <typename T> static void sm(T) {}\n",
        "  template <typename T, typename U> static void sm(T, U) {}\n",
        "  template <void (*P)(int, double) = sm<int>> static void k() { P(1, 2.0); }\n",
        "};\n",
        "template <void (*P)(int, double)> struct C {};\n",
        "template <typename T> struct O {\n",
        "  template <void (*P)(int, double) = um<int>> static constexpr auto v = P;\n",
        "  template <void (*P)(int, double) = um<int>> using A = C<P>;\n",
        "  template <void (*P)(int, double) = um<int>> struct In {};\n",
        "};\n",
        "template <typename T> struct OKeep {\n",
        "  template <void (*P)(int) = um<int>> struct In {};\n",
        "};\n",
    );
    let consumer = concat!(
        "void use() {\n",
        "  kud<>();\n",
        "  S::k<>();\n",
        "  VaryU<void (*)(int)> v1;\n",
        "  VaryU<void (*)(int, double)> v2;\n",
        "  auto ov = O<int>::v<>;\n",
        "  O<int>::A<> oa;\n",
        "  O<int>::template In<> oi;\n",
        "  OKeep<int>::template In<> ok;\n",
        "  (void)v1; (void)v2; (void)ov; (void)oa; (void)oi; (void)ok;\n",
        "}\n",
    );
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(dir.join("u.cpp"), consumer).unwrap();

    let bin = kilnpp();
    let run = |args: &[&str]| {
        let o = Command::new(&bin)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .args(args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(o.status.code(), Some(0), "kiln++ {args:?} failed:\n{stderr}");
        (String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
    };

    let (live_out, _) = run(&[
        "-std=c++20",
        "-fkiln-written-ref-keys",
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-include",
        "h.h",
        "u.cpp",
    ]);
    let _ =
        run(&["-std=c++20", "-fkiln-written-ref-keys", "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let (pch_out, pch_err) = run(&[
        "-std=c++20",
        "-fkiln-written-ref-keys",
        "-fsyntax-only",
        "-fkiln-dump-written-refs",
        "-v",
        "-include-pch",
        "h.pch",
        "u.cpp",
    ]);
    assert!(pch_err.contains("snapshot matches; restoring it"), "{pch_err}");
    assert_eq!(pch_out, live_out, "PCH consumer dump must match -include live dump");
    for needle in [
        "expr  'um' -> ub::um<int, double>@h.h:2:55 found=ub::um@h.h:2:55 in=kud@h.h:5:50 udir=ub@h.h:4:1 routes=ord(::,udir=ub@h.h:4:1->ub::um@h.h:2:55)",
        "expr  'sm' -> S::sm<int, double>@h.h:9:49 found=S::sm@h.h:9:49 in=S::k@h.h:10:59 routes=none",
        "expr  'um' -> ub::um<int, double>@h.h:2:55 found=ub::um@h.h:2:55 key=default:VaryU@h.h:6:49<void (*)(int, double)>#1 udir=ub@h.h:4:1 routes=ord(::,udir=ub@h.h:4:1->ub::um@h.h:2:55)",
        "expr  'um' -> ub::um<int, double>@h.h:2:55 found=ub::um@h.h:2:55 in=O::v@h.h:14:69 udir=ub@h.h:4:1 routes=ord(::,udir=ub@h.h:4:1->ub::um@h.h:2:55)",
        "expr  'um' -> ub::um<int, double>@h.h:2:55 found=ub::um@h.h:2:55 in=O::A@h.h:15:53 udir=ub@h.h:4:1 routes=ord(::,udir=ub@h.h:4:1->ub::um@h.h:2:55)",
        "expr  'um' -> ub::um<int, double>@h.h:2:55 found=ub::um@h.h:2:55 in=O::In@h.h:16:54 udir=ub@h.h:4:1 routes=ord(::,udir=ub@h.h:4:1->ub::um@h.h:2:55)",
        "expr  'um' -> ua::um<int>@h.h:1:43 found=ua::um@h.h:1:43 in=OKeep::In@h.h:19:46 udir=ua@h.h:3:1 routes=ord(::,udir=ua@h.h:3:1->ua::um@h.h:1:43)",
        "keys  key=default:VaryU@h.h:6:49<void (*)(int)>#1 rows=1 unaccounted=0",
        "keys  key=default:VaryU@h.h:6:49<void (*)(int, double)>#1 rows=1 unaccounted=0",
    ] {
        assert!(pch_out.contains(needle), "missing {needle:?} in:\n{pch_out}");
    }
}

/// `[temp.param]/13`, `[over.over]/1` (WP-5035): multi-template NTTP defaults
/// stay `UnresolvedLookupExpr` in `TemplateTables::defaults`, so:
/// 1. Unused defaults stay accounted in the census with zero verifier faults.
/// 2. `-fdump-ast` of the default parameter is byte-identical before vs. after
///    a use, across reversed use orders, and with written refs on vs. off.
/// 3. PCH and BMI export -> import -> use produce identical written-reference
///    entries (including `udir` and routes) and identical default AST.
/// 4. LLVM IR codegen calls the `[over.over]`-selected `m<int, double>` and
///    `ub::um<int, double>`.
#[test]
#[allow(clippy::too_many_lines, reason = "tests census, AST invariance, PCH, BMI and codegen")]
fn wp5035_nttp_default_ast_invariance_pch_bmi_and_codegen() {
    let dir = scratch("wp5035-nttp-default-roundtrip");
    let bin = kilnpp();
    let run = |args: &[&str]| {
        let o = Command::new(&bin)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .args(args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(o.status.code(), Some(0), "kiln++ {args:?} failed:\n{stderr}");
        (String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
    };
    let nttp_default_lines = |ast_dump: &str, tmpl: &str| -> String {
        let mut out = String::new();
        let mut in_tmpl = false;
        let mut indent = None;
        for line in ast_dump.lines() {
            if line.contains(&format!("TemplateDecl {tmpl}")) {
                in_tmpl = true;
                continue;
            }
            if in_tmpl {
                if let Some(pos) = line.find("|-NonTypeTemplateParmDecl") {
                    indent = Some(pos);
                    out.push_str(&line[pos..]);
                    out.push('\n');
                    continue;
                }
                if let Some(pos) = indent {
                    if line.contains("TemplateArgument") || line.contains("UnresolvedLookupExpr") {
                        out.push_str(line.get(pos..).unwrap_or(line));
                        out.push('\n');
                        continue;
                    }
                    break;
                }
            }
        }
        assert!(!out.is_empty(), "missing default AST for {tmpl} in:\n{ast_dump}");
        out
    };

    let decls = "\
template <typename T> void m(T) {}
template <typename T, typename U> void m(T, U) {}
namespace ua { template <typename T> void um(T) {} }
namespace ub { template <typename T, typename U> void um(T, U) {} }
using namespace ua;
using namespace ub;
template <void (*P)(int, double) = m<int>> struct CD {};
template <void (*P)(int, double) = m<int>> void kd() { P(1, 2.0); }
template <void (*P)(int, double) = um<int>> void kud() { P(1, 2.0); }
template <typename Sig, Sig P = m<int>> struct Vary {};
";
    let use_order_a = "\
void use() {
  CD<> cd;
  kd<>();
  kud<>();
  Vary<void (*)(int)> v1;
  Vary<void (*)(int, double)> v2;
  (void)cd; (void)v1; (void)v2;
}
";
    let use_order_b = "\
void use() {
  Vary<void (*)(int, double)> v2;
  Vary<void (*)(int)> v1;
  kud<>();
  kd<>();
  CD<> cd;
  (void)cd; (void)v1; (void)v2;
}
";

    std::fs::write(dir.join("unused.cpp"), decls).unwrap();
    std::fs::write(dir.join("order_a.cpp"), format!("{decls}{use_order_a}")).unwrap();
    std::fs::write(dir.join("order_b.cpp"), format!("{decls}{use_order_b}")).unwrap();
    std::fs::write(dir.join("h.hpp"), decls).unwrap();
    std::fs::write(dir.join("u_pch.cpp"), use_order_a).unwrap();
    std::fs::write(
        dir.join("m5035.cppm"),
        concat!(
            "export module m5035;\n",
            "export template <typename T> void m(T) {}\n",
            "export template <typename T, typename U> void m(T, U) {}\n",
            "export namespace ua { template <typename T> void um(T) {} }\n",
            "export namespace ub { template <typename T, typename U> void um(T, U) {} }\n",
            "using namespace ua;\n",
            "using namespace ub;\n",
            "export template <void (*P)(int, double) = m<int>> struct CD {};\n",
            "export template <void (*P)(int, double) = m<int>> void kd() { P(1, 2.0); }\n",
            "export template <void (*P)(int, double) = um<int>> void kud() { P(1, 2.0); }\n",
            "export template <typename Sig, Sig P = m<int>> struct Vary {};\n",
        ),
    )
    .unwrap();
    std::fs::write(dir.join("u_bmi.cpp"), format!("import m5035;\n{use_order_a}")).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // 1. Unused default census is clean and accounts the entries.
        let (unused_census, _) = run(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-ref-census",
            "unused.cpp",
        ]);
        for line in unused_census.lines() {
            assert!(
                no_cert(line).ends_with(" 0")
                    || line
                        .split_whitespace()
                        .skip(1)
                        .all(|w| w == "by-decl:" || w.ends_with("=0")),
                "unused default census non-zero ({compat}): {line}\n{unused_census}"
            );
        }

        // 2. AST dump invariance: before vs. after use, order A vs. B, written refs OFF vs. ON.
        let (ast_unused_off, _) =
            run(&["-std=c++20", compat, "-fsyntax-only", "-fdump-ast", "unused.cpp"]);
        let (ast_first_off, _) =
            run(&["-std=c++20", compat, "-fsyntax-only", "-fdump-ast", "order_a.cpp"]);
        let (ast_reversed_off, _) =
            run(&["-std=c++20", compat, "-fsyntax-only", "-fdump-ast", "order_b.cpp"]);
        let (ast_first_on, _) = run(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fdump-ast",
            "order_a.cpp",
        ]);
        assert_eq!(
            ast_first_off, ast_first_on,
            "AST must be identical with written refs OFF vs ON"
        );
        for tmpl in ["CD", "kd", "kud", "Vary"] {
            let before = nttp_default_lines(&ast_unused_off, tmpl);
            let after_first = nttp_default_lines(&ast_first_off, tmpl);
            let after_reversed = nttp_default_lines(&ast_reversed_off, tmpl);
            assert!(before.contains("UnresolvedLookupExpr"), "{tmpl}: {before}");
            assert_eq!(before, after_first, "{tmpl} default AST changed after use ({compat})");
            assert_eq!(
                after_first, after_reversed,
                "{tmpl} default AST changed across use order ({compat})"
            );
        }

        // 3. PCH export -> import -> use: identical written refs and default AST.
        let (inc_refs, _) = run(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "h.hpp",
            "u_pch.cpp",
        ]);
        let _ = run(&[
            "-std=c++20",
            compat,
            "-fkiln-written-ref-keys",
            "-x",
            "c++-header",
            "h.hpp",
            "-o",
            "h.pch",
        ]);
        let (pch_refs, pch_err) = run(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-v",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "u_pch.cpp",
        ]);
        assert!(pch_err.contains("snapshot matches; restoring it"), "{pch_err}");
        assert_eq!(pch_refs, inc_refs, "PCH refs must match -include ({compat})");
        let (pch_ast, _) = run(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fdump-ast=all-files",
            "-include-pch",
            "h.pch",
            "u_pch.cpp",
        ]);
        for tmpl in ["CD", "kd", "kud", "Vary"] {
            assert_eq!(
                nttp_default_lines(&ast_unused_off, tmpl),
                nttp_default_lines(&pch_ast, tmpl),
                "PCH default AST mismatch for {tmpl} ({compat})"
            );
        }

        // 4. BMI export -> import -> use: identical written refs and default AST.
        let _ = run(&[
            "-std=c++20",
            compat,
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-module",
            "m5035.cppm",
            "-o",
            "m5035.pcm",
        ]);
        let (bmi_refs, bmi_err) = run(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fmodule-file=m5035=m5035.pcm",
            "u_bmi.cpp",
        ]);
        assert!(bmi_err.contains("imported 'm5035' from its declaration image"), "{bmi_err}");
        for needle in [
            "expr  'm' -> m<int, double>@m5035.cppm:3:47 found=m@m5035.cppm:3:47 in=CD@m5035.cppm:8:58 routes=ord(::->m@m5035.cppm:3:47)",
            "expr  'm' -> m<int, double>@m5035.cppm:3:47 found=m@m5035.cppm:3:47 in=kd@m5035.cppm:9:56 routes=ord(::->m@m5035.cppm:3:47)",
            "expr  'um' -> ub::um<int, double>@m5035.cppm:5:62 found=ub::um@m5035.cppm:5:62 in=kud@m5035.cppm:10:57 udir=ub@m5035.cppm:7:1 routes=ord(::,udir=ub@m5035.cppm:7:1->ub::um@m5035.cppm:5:62)",
            "expr  'm' -> (dependent) in=Vary@m5035.cppm:11:55 def=2",
            "expr  'm' -> m<int, double>@m5035.cppm:3:47 found=m@m5035.cppm:3:47 key=default:Vary@m5035.cppm:11:55<void (*)(int, double)>#1 routes=ord(::->m@m5035.cppm:3:47)",
            "expr  'm' -> m<int>@m5035.cppm:2:35 found=m@m5035.cppm:2:35 key=default:Vary@m5035.cppm:11:55<void (*)(int)>#1 routes=ord(::->m@m5035.cppm:2:35)",
        ] {
            assert!(bmi_refs.contains(needle), "BMI ({compat}) missing {needle:?} in:\n{bmi_refs}");
        }
        let (bmi_ast, _) = run(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fdump-ast=all-files",
            "-fmodule-file=m5035=m5035.pcm",
            "u_bmi.cpp",
        ]);
        for tmpl in ["CD", "kd", "kud", "Vary"] {
            assert_eq!(
                nttp_default_lines(&ast_unused_off, tmpl),
                nttp_default_lines(&bmi_ast, tmpl),
                "BMI default AST mismatch for {tmpl} ({compat})"
            );
        }

        // 5. Codegen IR calls m<int, double> and ub::um<int, double>.
        let (ir, _) = run(&["-std=c++20", compat, "-S", "-emit-llvm", "-o", "-", "order_a.cpp"]);
        assert!(ir.contains("call void @_Z1mIidEvT_T0_("), "IR missing m<int, double> call:\n{ir}");
        assert!(
            ir.contains("call void @_ZN2ub2umIidEEvT_T0_("),
            "IR missing ub::um<int, double> call:\n{ir}"
        );
    }
}

/// `[temp.param]/13`, `[over.over]/1` (WP-5035): member templates of a class
/// template whose specialization is already instantiated inside a module
/// interface keep their `UnresolvedLookupExpr` NTTP defaults (`= m<int>`,
/// `= &m<int>`, and plain overload `= h`, on both member class templates and
/// static member function templates) across BMI declaration-image import,
/// with written refs both off and on, matching non-image replay.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "tests image vs replay with refs off and on at compat 19/22"
)]
fn wp5035_bmi_member_template_ule_defaults_in_instantiated_class() {
    let dir = scratch("wp5035-bmi-instantiated-member-default");
    let bin = kilnpp();
    let run = |args: &[&str]| {
        let o = Command::new(&bin)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .args(args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(o.status.code(), Some(0), "kiln++ {args:?} failed:\n{stderr}");
        (String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
    };

    std::fs::write(
        dir.join("mo.cppm"),
        concat!(
            "export module mo;\n",
            "export template <typename T> void m(T) {}\n",
            "export template <typename T, typename U> void m(T, U) {}\n",
            "export void h(int) {}\n",
            "export void h(double) {}\n",
            "export template <class X> struct O {\n",
            "  template <void (*P)(int, double) = m<int>> struct In { static constexpr auto p = P; };\n",
            "  template <void (*P)(int) = m<int>> struct InKeep { static constexpr auto p = P; };\n",
            "  template <void (*P)(int) = h> struct InPlain { static constexpr auto p = P; };\n",
            "  template <void (*P)(int, double) = &m<int>> static void f() { P(1, 2.0); }\n",
            "  static constexpr int touch = 0;\n",
            "};\n",
            "export inline int module_use() { return O<int>::touch; }\n",
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("ui.cpp"),
        concat!(
            "import mo;\n",
            "int main() {\n",
            "  O<int>::In<>::p(1, 2.0);\n",
            "  O<int>::InKeep<>::p(1);\n",
            "  O<int>::InPlain<>::p(1);\n",
            "  O<int>::f<>();\n",
            "  O<double>::In<>::p(1, 2.0);\n",
            "  O<double>::f<>();\n",
            "  return module_use();\n",
            "}\n",
        ),
    )
    .unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for refs_on in [false, true] {
            let pcm = format!(
                "mo_{}_{}.pcm",
                if compat.ends_with("19") { "19" } else { "22" },
                if refs_on { "refs" } else { "norefs" }
            );
            let mod_pcm = format!("-fmodule-file=mo={pcm}");
            let mut build = vec![
                "-std=c++20",
                compat,
                "-v",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "mo.cppm",
                "-o",
                &pcm,
            ];
            if refs_on {
                build.push("-fkiln-written-ref-keys");
            }
            let _ = run(&build);

            let mut img_args = vec![
                "-std=c++20",
                compat,
                "-v",
                "-fkiln-bmi-image",
                "-fsyntax-only",
                &mod_pcm,
                "ui.cpp",
            ];
            let mut replay_args =
                vec!["-std=c++20", compat, "-fsyntax-only", "-fmodule-file=mo=mo.cppm", "ui.cpp"];
            if refs_on {
                img_args.extend(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"]);
                replay_args.extend(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"]);
            }
            let (img_out, img_err) = run(&img_args);
            assert!(
                img_err.contains("imported 'mo' from its declaration image"),
                "compat={compat} refs_on={refs_on} fell back to replay:\n{img_err}"
            );
            let (replay_out, _) = run(&replay_args);
            if refs_on {
                assert_eq!(img_out, replay_out, "BMI image vs replay mismatch (compat={compat})");
            }
        }
    }
}

/// `[temp.param]/13`, `[over.over]/1` (WP-5037): dependent `sect = true`
/// template-id NTTP defaults (`= m<X>`) carry cleanly through BMI declaration
/// images across all three shapes (member template of an instantiated class
/// specialization, namespace-scope template, and member template of a
/// never-instantiated class), importing from the declaration image with dumps
/// identical to module replay, zero `spec-miss`, and `unaccounted=0` at
/// compat 19 and 22.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "tests three dependent NTTP default shapes at compat 19/22"
)]
fn wp5037_bmi_dependent_nttp_defaults_import_from_image() {
    let dir = scratch("wp5037-bmi-dep-nttp-image");
    let bin = kilnpp();
    let run = |args: &[&str]| {
        let o = Command::new(&bin)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .args(args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(o.status.code(), Some(0), "kiln++ {args:?} failed:\n{stderr}");
        (String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
    };

    let cases: &[(&str, &str, &str, &[&str])] = &[
        (
            "inst_member",
            concat!(
                "export module inst_member;\n",
                "export template <typename T> void m(T) {}\n",
                "export template <typename T, typename U> void m(T, U) {}\n",
                "export template <class X> struct O {\n",
                "  template <void (*P)(X, double) = m<X>> struct In { static constexpr auto p = P; };\n",
                "  static constexpr int touch = 0;\n",
                "};\n",
                "export inline int module_use() { return O<int>::touch; }\n",
            ),
            concat!(
                "import inst_member;\n",
                "int main() {\n",
                "  O<int>::In<>::p(1, 2.0);\n",
                "  O<double>::In<>::p(1.0, 2.0);\n",
                "  return module_use();\n",
                "}\n",
            ),
            &["spec=O<int>@", "key=default:O<int>::In@", "<>#0"],
        ),
        (
            "ns_scope",
            concat!(
                "export module ns_scope;\n",
                "export template <typename T> void m(T) {}\n",
                "export template <typename T, typename U> void m(T, U) {}\n",
                "export template <class X, void (*P)(X, double) = m<X>> struct N {\n",
                "  static constexpr auto p = P;\n",
                "};\n",
                "export template <class X> struct O {\n",
                "  template <void (*P)(int, double) = m<int>> struct In { static constexpr auto p = P; };\n",
                "  static constexpr int touch = 0;\n",
                "};\n",
                "export inline int module_use() { return O<int>::touch; }\n",
            ),
            concat!(
                "import ns_scope;\n",
                "int main() {\n",
                "  N<int>::p(1, 2.0);\n",
                "  O<int>::In<>::p(1, 2.0);\n",
                "  return module_use();\n",
                "}\n",
            ),
            &["key=default:N@", "<int>#1"],
        ),
        (
            "uninst_member",
            concat!(
                "export module uninst_member;\n",
                "export template <typename T> void m(T) {}\n",
                "export template <typename T, typename U> void m(T, U) {}\n",
                "export template <class X> struct O {\n",
                "  template <void (*P)(X, double) = m<X>> struct In { static constexpr auto p = P; };\n",
                "};\n",
            ),
            concat!(
                "import uninst_member;\n",
                "int main() {\n",
                "  O<int>::In<>::p(1, 2.0);\n",
                "  return 0;\n",
                "}\n",
            ),
            &["spec=O<int>@", "key=default:O<int>::In@", "<>#0"],
        ),
    ];

    for &(mod_name, cppm, ui, expected) in cases {
        let cppm_file = format!("{mod_name}.cppm");
        let ui_file = format!("ui_{mod_name}.cpp");
        std::fs::write(dir.join(&cppm_file), cppm).unwrap();
        std::fs::write(dir.join(&ui_file), ui).unwrap();

        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let tag = if compat.ends_with("19") { "19" } else { "22" };
            let pcm = format!("{mod_name}_{tag}.pcm");
            let mod_pcm = format!("-fmodule-file={mod_name}={pcm}");
            let mod_src = format!("-fmodule-file={mod_name}={cppm_file}");
            let (_, build_err) = run(&[
                "-std=c++20",
                compat,
                "-v",
                "-fkiln-bmi-image",
                "-fkiln-written-ref-keys",
                "--precompile",
                "-x",
                "c++-module",
                &cppm_file,
                "-o",
                &pcm,
            ]);
            assert!(
                build_err.contains("with a declaration image of"),
                "case={mod_name} compat={compat} did not write declaration image:\n{build_err}"
            );
            let (img_out, img_err) = run(&[
                "-std=c++20",
                compat,
                "-v",
                "-fkiln-bmi-image",
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                &mod_pcm,
                &ui_file,
            ]);
            assert!(
                img_err.contains(&format!("imported '{mod_name}' from its declaration image")),
                "case={mod_name} compat={compat} fell back to replay:\n{img_err}"
            );
            let (replay_out, _) = run(&[
                "-std=c++20",
                compat,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                &mod_src,
                &ui_file,
            ]);
            assert_eq!(
                img_out, replay_out,
                "case={mod_name} BMI image vs replay mismatch (compat={compat})"
            );
            assert!(
                !img_out.contains("spec-miss"),
                "case={mod_name} unexpected spec-miss ({compat}):\n{img_out}"
            );
            for needle in expected {
                assert!(
                    img_out.contains(needle),
                    "case={mod_name} missing expected '{needle}' ({compat}):\n{img_out}"
                );
            }
            for line in
                img_out.lines().filter(|l| l.starts_with("keys ") && l.contains("unaccounted="))
            {
                assert!(
                    line.contains("unaccounted=0"),
                    "case={mod_name} non-zero unaccounted ({compat}):\n{line}"
                );
            }
        }
    }
}

/// WP-5037 (`[temp.param]/13`, `[over.over]/1`, `[temp.mem]/1`): a member
/// template's substituted `UnresolvedLookupExpr` NTTP default carries its
/// pending `SpecRef` and `DefaultArg` key cleanly through both PCH snapshots
/// and BMI declaration images when the enclosing class template specialization
/// (or nested instantiated member class) is already instantiated inside the PCH
/// or module interface.
#[test]
#[allow(clippy::too_many_lines, reason = "tests PCH and BMI carry across compat modes")]
fn wp5037_member_template_nttp_default_pch_and_bmi_carry() {
    let dir = scratch("wp5037-member-nttp-carry");
    let bin = kilnpp();
    let run = |args: &[&str]| {
        let o = Command::new(&bin)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .args(args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(o.status.code(), Some(0), "kiln++ {args:?} failed:\n{stderr}");
        (String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
    };

    let shared_decls = concat!(
        "template <typename T> void m(T) {}\n",
        "template <typename T, typename U> void m(T, U) {}\n",
        "namespace ua {\n",
        "  template <typename T> void um(T) {}\n",
        "  template <typename T, typename U> void um(T, U) {}\n",
        "}\n",
        "using namespace ua;\n",
        "template <class X> struct O {\n",
        "  template <void (*P)(X, double) = m<X>> struct In { static constexpr auto p = P; };\n",
        "  template <void (*P)(X, double) = &m<X>> struct InAddr { static constexpr auto p = P; };\n",
        "  template <class Sig, Sig P = m<X>> struct InVary { static constexpr auto p = P; };\n",
        "  template <void (*P)(X, double) = um<X>> static void fn() { P(X{}, 2.0); }\n",
        "  template <void (*P)(X, double) = m<X>> static constexpr auto var_p = P;\n",
        "  template <void (*P)(X, double) = m<X>> using Alias = In<P>;\n",
        "  template <void (*P)(int, double) = m<int>> struct InNonDep { static constexpr auto p = P; };\n",
        "  static constexpr int touch = 0;\n",
        "};\n",
        "template <class X> struct ODep {\n",
        "  template <typename T> static void sm(T) {}\n",
        "  template <typename T, typename U> static void sm(T, U) {}\n",
        "  template <void (*P)(int, double) = sm<int>> struct InDep { static constexpr auto p = P; };\n",
        "  static constexpr int touch = 0;\n",
        "};\n",
        "inline int use_header() { return O<int>::touch + ODep<int>::touch; }\n",
    );
    let consumer_body = concat!(
        "int main() {\n",
        "  O<int>::In<>::p(1, 2.0);\n",
        "  O<int>::InAddr<>::p(1, 2.0);\n",
        "  O<int>::InVary<void(*)(int)>::p(1);\n",
        "  O<int>::InVary<void(*)(int, double)>::p(1, 2.0);\n",
        "  O<int>::fn<>();\n",
        "  O<int>::var_p<>(1, 2.0);\n",
        "  O<int>::Alias<>::p(1, 2.0);\n",
        "  O<int>::InNonDep<>::p(1, 2.0);\n",
        "  O<double>::In<>::p(1.0, 2.0);\n",
        "  ODep<int>::InDep<>::p(1, 2.0);\n",
        "  return use_header();\n",
        "}\n",
    );

    // 1. PCH: -include vs -include-pch (snapshot restore), keys off & on, compat 19 & 22.
    // Includes nested instantiated member classes (`ONested<int>::Mid`,
    // `ONested<int>::Mid::Deep`) and member variable templates (`Mid::v<>`)
    // so re-armed rows keep the innermost instantiated member class as `spec=`.
    let pch_extra_decls = concat!(
        "template <class X> struct ONested {\n",
        "  struct Mid {\n",
        "    template <void (*P)(X, double) = m<X>> struct In { static constexpr auto p = P; };\n",
        "    template <void (*P)(X, double) = m<X>> static constexpr auto v = P;\n",
        "    struct Deep {\n",
        "      template <void (*P)(X, double) = m<X>> struct In { static constexpr auto p = P; };\n",
        "      static constexpr int touch = 0;\n",
        "    };\n",
        "    static constexpr int touch = 0;\n",
        "  };\n",
        "};\n",
        "inline int use_nested_header() {\n",
        "  return ONested<int>::Mid::touch + ONested<int>::Mid::Deep::touch;\n",
        "}\n",
        "template <class X> struct OAnon {\n",
        "  struct {\n",
        "    template <void (*P)(X, double) = m<X>> struct In { void (*p)(X, double) = P; };\n",
        "    template <class Sig, Sig P = m<X>> struct InVary { Sig p = P; };\n",
        "    int touch = 0;\n",
        "  } s;\n",
        "  typedef struct {\n",
        "    template <void (*P)(X, double) = m<X>> struct In { void (*p)(X, double) = P; };\n",
        "    int touch = 0;\n",
        "  } S;\n",
        "  S ts;\n",
        "};\n",
        "inline int use_anon_header() {\n",
        "  OAnon<int> o;\n",
        "  return o.s.touch + o.ts.touch;\n",
        "}\n",
    );
    let pch_consumer_body = format!(
        "{consumer_body}\nvoid use_nested() {{\n  ONested<int>::Mid::In<>::p(1, 2.0);\n  ONested<int>::Mid::v<>(1, 2.0);\n  ONested<int>::Mid::Deep::In<>::p(1, 2.0);\n  (void)decltype(OAnon<int>::s)::In<>{{}}.p;\n  (void)decltype(OAnon<int>::s)::InVary<void(*)(int)>{{}}.p;\n  (void)decltype(OAnon<int>::s)::InVary<void(*)(int, double)>{{}}.p;\n  (void)OAnon<int>::S::In<>{{}}.p;\n  (void)use_nested_header();\n  (void)use_anon_header();\n}}\n",
    );
    std::fs::write(dir.join("h5037.hpp"), format!("#pragma once\n{shared_decls}{pch_extra_decls}"))
        .unwrap();
    std::fs::write(dir.join("u5037.cpp"), &pch_consumer_body).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for keys in [false, true] {
            let pch = format!(
                "h5037_{}_{}.pch",
                if compat.ends_with("19") { "19" } else { "22" },
                if keys { "keys" } else { "refs" }
            );
            let mut build = vec![
                "-std=c++20",
                compat,
                "-x",
                "c++-header",
                "-fkiln-written-refs",
                "h5037.hpp",
                "-o",
                &pch,
            ];
            let mut inc_args = vec![
                "-std=c++20",
                compat,
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-dump-written-refs",
                "-include",
                "h5037.hpp",
                "u5037.cpp",
            ];
            let mut pch_args = vec![
                "-std=c++20",
                compat,
                "-v",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-dump-written-refs",
                "-include-pch",
                &pch,
                "u5037.cpp",
            ];
            if keys {
                build.push("-fkiln-written-ref-keys");
                inc_args.push("-fkiln-written-ref-keys");
                pch_args.push("-fkiln-written-ref-keys");
            }
            let _ = run(&build);
            let (inc_out, _) = run(&inc_args);
            let (pch_out, pch_err) = run(&pch_args);
            assert!(
                pch_err.contains("snapshot matches; restoring it"),
                "compat={compat} keys={keys} did not restore PCH snapshot:\n{pch_err}"
            );
            assert_eq!(
                pch_out, inc_out,
                "PCH snapshot vs -include dump mismatch (compat={compat} keys={keys})"
            );
            assert!(!pch_out.contains("spec-miss"), "unexpected spec-miss in PCH:\n{pch_out}");
            assert!(
                pch_out.contains("spec=O<int>@")
                    && pch_out.contains("spec=ODep<int>@")
                    && pch_out.contains("spec=ONested<int>::Mid@")
                    && pch_out.contains("spec=ONested<int>::Mid::Deep@")
                    && pch_out.contains("spec=OAnon<int>@"),
                "expected spec=O<int>, spec=ODep<int>, spec=ONested<int>::Mid, \
                 spec=ONested<int>::Mid::Deep, and spec=OAnon<int> rows in PCH dump:\n{pch_out}"
            );
            assert!(
                !pch_out.contains("spec=OAnon<int>::(unnamed")
                    && !pch_out.contains("spec=OAnon<int>::S@"),
                "unnamed member class must keep enclosing OAnon<int> as spec=:\n{pch_out}"
            );
            if keys {
                assert!(
                    pch_out.contains("key=default:O<int>::In@")
                        && pch_out.contains("key=default:O<int>::InAddr@")
                        && pch_out.contains("key=default:O<int>::InVary@")
                        && pch_out.contains("<void (*)(int)>#1")
                        && pch_out.contains("<void (*)(int, double)>#1")
                        && pch_out.contains("key=default:O<int>::var_p@")
                        && pch_out.contains("key=default:O<int>::Alias@")
                        && pch_out.contains("key=default:ONested<int>::Mid::In@")
                        && pch_out.contains("key=default:ONested<int>::Mid::v@")
                        && pch_out.contains("key=default:ONested<int>::Mid::Deep::In@"),
                    "missing expected DefaultArg keys in PCH dump:\n{pch_out}"
                );
                for line in
                    pch_out.lines().filter(|l| l.starts_with("keys ") && l.contains("unaccounted="))
                {
                    assert!(
                        line.contains("unaccounted=0"),
                        "non-zero unaccounted in PCH ({compat}):\n{line}\n{pch_out}"
                    );
                }
            }
        }
    }

    // 2. BMI: declaration image vs module replay, keys off & on, compat 19 & 22.
    // (`InAddr`'s dependent unary `&` operator is a `PatternNode::Oper` outside
    // `texprs` and stays on replay; omit it here to exercise declaration-image
    // import for every template-id NTTP default kind.)
    let bmi_decls =
        shared_decls.lines().filter(|l| !l.contains("InAddr")).collect::<Vec<_>>().join("\n");
    let bmi_consumer =
        consumer_body.lines().filter(|l| !l.contains("InAddr")).collect::<Vec<_>>().join("\n");
    std::fs::write(
        dir.join("m5037.cppm"),
        format!("export module m5037;\nexport {{\n{bmi_decls}\n}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("ui5037.cpp"), format!("import m5037;\n{bmi_consumer}\n")).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for keys in [false, true] {
            let pcm = format!(
                "m5037_{}_{}.pcm",
                if compat.ends_with("19") { "19" } else { "22" },
                if keys { "keys" } else { "refs" }
            );
            let mod_pcm = format!("-fmodule-file=m5037={pcm}");
            let mut build = vec![
                "-std=c++20",
                compat,
                "-fkiln-bmi-image",
                "--precompile",
                "-fkiln-written-refs",
                "-x",
                "c++-module",
                "m5037.cppm",
                "-o",
                &pcm,
            ];
            let mut img_args = vec![
                "-std=c++20",
                compat,
                "-v",
                "-fkiln-bmi-image",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-dump-written-refs",
                &mod_pcm,
                "ui5037.cpp",
            ];
            let mut replay_args = vec![
                "-std=c++20",
                compat,
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-dump-written-refs",
                "-fmodule-file=m5037=m5037.cppm",
                "ui5037.cpp",
            ];
            if keys {
                build.push("-fkiln-written-ref-keys");
                img_args.push("-fkiln-written-ref-keys");
                replay_args.push("-fkiln-written-ref-keys");
            }
            let _ = run(&build);
            let (img_out, img_err) = run(&img_args);
            assert!(
                img_err.contains("imported 'm5037' from its declaration image"),
                "compat={compat} keys={keys} fell back to replay:\n{img_err}"
            );
            let (replay_out, _) = run(&replay_args);
            assert_eq!(
                img_out, replay_out,
                "BMI image vs replay dump mismatch (compat={compat} keys={keys})"
            );
            assert!(!img_out.contains("spec-miss"), "unexpected spec-miss in BMI:\n{img_out}");
            assert!(
                img_out.contains("spec=O<int>@") && img_out.contains("spec=ODep<int>@"),
                "expected spec=O<int> and spec=ODep<int> rows in BMI dump:\n{img_out}"
            );
            if keys {
                assert!(
                    img_out.contains("key=default:O<int>::In@")
                        && img_out.contains("key=default:O<int>::InVary@")
                        && img_out.contains("<void (*)(int)>#1")
                        && img_out.contains("<void (*)(int, double)>#1")
                        && img_out.contains("key=default:O<int>::var_p@")
                        && img_out.contains("key=default:O<int>::Alias@"),
                    "missing expected DefaultArg keys in BMI dump:\n{img_out}"
                );
                for line in
                    img_out.lines().filter(|l| l.starts_with("keys ") && l.contains("unaccounted="))
                {
                    assert!(
                        line.contains("unaccounted=0"),
                        "non-zero unaccounted in BMI ({compat}):\n{line}\n{img_out}"
                    );
                }
            }
        }
    }
}

/// spec/ast.md §18.2, §18.10 (WP-5069): `found` of a name class-scope lookup
/// found as a base specialization's injected-class-name (`friend TO;`,
/// `using TO::f;`, `TO *p;`) is carried by a PCH snapshot of the prefix that
/// recorded it (the dump through the PCH equals the one with `-include`), and
/// a class in the main file deriving from a specialization of the prefix's
/// template records it too.
#[test]
fn base_injected_class_name_found_round_trips_through_pch() {
    let dir = scratch("injected-found-pch");
    let hdr = "\
namespace legacy {\n\
template <class D, class T> class TO { protected: static int f() { return 0; } };\n\
}\n\
using namespace legacy;\n\
class C final : protected TO<C, short> {\n\
  friend TO;\n\
 public:\n\
  using TO::f;\n\
  TO *p;\n\
};\n";
    let main = "struct K : TO<K, int> { TO *k; };\nint main() { return C::f(); }\n";
    std::fs::write(dir.join("h.h"), hdr).unwrap();
    std::fs::write(dir.join("u.cpp"), main).unwrap();
    let pre = kiln(
        &dir,
        &["-std=c++17", "-fkiln-written-refs", "-x", "c++-header", "h.h", "-o", "h.pch"],
    );
    assert_eq!(pre.code, 0, "{}", pre.stderr);
    let dump = |extra: &[&str]| {
        let mut args = vec!["-std=c++17", "-fsyntax-only", "-fkiln-dump-written-refs"];
        args.extend_from_slice(extra);
        args.push("u.cpp");
        let out = kiln(&dir, &args);
        assert_eq!(out.code, 0, "{}", out.stderr);
        out
    };
    let via_pch = dump(&["-include-pch", "h.pch"]);
    assert!(
        via_pch.stderr.contains("snapshot-timing: note: matches; restoring it"),
        "{}",
        via_pch.stderr
    );
    let direct = dump(&["-include", "h.h"]);
    assert_eq!(via_pch.stdout, direct.stdout, "PCH dump parity");
    for row in [
        "h.h:6:8-6:10  elaborated  'TO' -> legacy::TO@h.h:2:35 found=legacy::TO@h.h:2:35",
        "h.h:8:7-8:9  nns  'TO' -> legacy::TO@h.h:2:35 found=legacy::TO@h.h:2:35",
        "h.h:9:1-9:3  type  'TO' -> legacy::TO@h.h:2:35 found=legacy::TO@h.h:2:35",
        "1:25-1:27  type  'TO' -> legacy::TO@h.h:2:35 found=legacy::TO@h.h:2:35",
    ] {
        assert!(via_pch.stdout.contains(row), "{row}\n{}", via_pch.stdout);
    }
}

/// spec/ast.md §18.2, §18.10 (WP-5069): the same `found` survives a module
/// declaration image (`-fkiln-bmi-image`): the module unit's rows keep it in
/// the importer's dump, and an importer's class deriving from a
/// specialization of the imported template records it. (No `friend TO;`
/// here: a friend naming a class template specialization leaves a module
/// without a declaration image, before and after this change.)
#[test]
fn base_injected_class_name_found_round_trips_through_module_image() {
    let dir = scratch("injected-found-bmi");
    let mod_src = "\
export module inj;\n\
export namespace legacy {\n\
template <class D, class T> class TO { public: static int f() { return 0; } };\n\
struct C : TO<C, short> { using TO::f; TO *p; };\n\
}\n";
    let imp_src =
        "import inj;\nstruct K : legacy::TO<K, int> { TO *k; };\nint g() { return K::TO::f(); }\n";
    std::fs::write(dir.join("inj.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();
    let made = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-fkiln-written-refs",
            "-x",
            "c++-module",
            "inj.cppm",
            "-o",
            "inj.pcm",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let used = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-dump-written-refs",
            "-fmodule-file=inj=inj.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(used.code, 0, "{}", used.stderr);
    assert!(used.stderr.contains("imported 'inj' from its declaration image"), "{}", used.stderr);
    for row in [
        "inj.cppm:4:33-4:35  nns  'TO' -> legacy::TO@inj.cppm:3:35 found=legacy::TO@inj.cppm:3:35",
        "inj.cppm:4:40-4:42  type  'TO' -> legacy::TO@inj.cppm:3:35 found=legacy::TO@inj.cppm:3:35",
        "2:33-2:35  type  'TO' -> legacy::TO@inj.cppm:3:35 found=legacy::TO@inj.cppm:3:35",
        "3:21-3:23  nns  'TO' -> legacy::TO@inj.cppm:3:35 found=legacy::TO@inj.cppm:3:35",
    ] {
        assert!(used.stdout.contains(row), "{row}\n{}", used.stdout);
    }
}

/// The controls of `wp5059_var_template_trait_initializer_reads`: a base that
/// throws or not, by the size of `t`.
fn wp5059_control(t: &str) -> String {
    format!(
        "\
#include <optional>
template <class T> struct W {{ W() noexcept(sizeof(T) == sizeof(int)); }};
template <bool B> struct Dt {{}};
template <> struct Dt<false> {{ Dt() = delete; }};
template <bool B, class A, class B2> struct Pick {{ using type = A; }};
template <class A, class B2> struct Pick<false, A, B2> {{ using type = B2; }};
struct Meta {{}};
struct Other {{}};
template <class T> struct H : Pick<noexcept(W<T>()), Meta, Other>::type {{
  Dt<noexcept(W<T>())> d;
}};
template <class T> struct DT {{ H<T> h; }};
namespace n {{
struct MA : std::optional<DT<{t}>> {{}};
bool operator==(MA, std::nullopt_t);
struct M {{ int v; friend bool operator==(const M &l, const M &r) {{ return l.v == r.v; }} }};
}}
bool eq(const std::optional<n::M> &a, const std::optional<n::M> &b) {{ return a == b; }}
struct OM : std::optional<n::M> {{}};
using w1 = std::__optional_eq_t<n::M, OM>;
using w2 = std::__optional_eq_t<OM, n::M>;
"
    )
}

/// WP-5059 (spec/ast.md §18.14.11): real libstdc++ `<optional>`. In `pre`,
/// ADL for `n::M == n::M` finds `operator==(MA, nullopt_t)`, so compat 19
/// forms the conversion `const M &` -> `MA` and declares `optional<int>`'s
/// copy and move constructors, whose selection reads `_Optional_base`'s
/// `in_place_t` constructors guarded by the variable template form
/// `is_constructible_v<_Tp, _Args...>` under an entity extent. Evaluated
/// again under its reader, it charges what the trait reads: nothing for
/// `int`. Under holder totality (WP-5068 rule L) the lookups that
/// conversion makes leave `MA` through `std::optional<int>`'s base set and
/// read its base choice; its `BaseClause` key, which reads
/// `__and_v<is_copy_constructible<int>, is_copy_assignable<int>>` (and the
/// move pair), certifies since WP-5139 (rule R4), so in `pre` (C++17, no
/// constrained `optional` constructors) `std::__optional_eq_t<n::M, n::M>`
/// and the keys that compare `M` with `OM`, a class derived from
/// `std::optional<n::M>`, are pinned as complete; `post` moves `M` out of
/// `n`, so the `n::M` keys are absent and the same `b::M` keys are pinned as
/// complete too (those with `OM` read `std::optional<b::M>`'s base choice).
/// The keys with `std::optional<..>` itself as an operand count that class
/// since WP-6366.
/// That is compat 22: at 19 the rejected `in_place_t` constructors leave
/// their default template arguments out, which counts (WP-5745).
/// The value-flip control `MA : optional<DT<T>>` (`DT<int>` default
/// constructible, `DT<long>` not, through `H<T>`'s unkeyed noexcept) still
/// charges at both compats (at compat 22 the special member selection
/// defers the `in_place_t` templates, so the `n::M` keys were complete
/// before WP-5059 too). The mechanism's own controls are pinned by the
/// conformance case `extent-var-trait-reads.cpp` at both compats, checked
/// here as well (with a variable whose trait operand is not its own
/// parameter, which still charges).
#[test]
fn wp5059_var_template_trait_initializer_reads() {
    let dir = scratch("wp5059-var-trait-reads");
    let pre = "\
#include <optional>
namespace n {
struct MA : std::optional<int> {};
bool operator==(MA, std::nullopt_t);
inline MA copy(const MA &x) { return x; }
struct M { int v; friend bool operator==(const M &l, const M &r) { return l.v == r.v; } };
}
bool eq(const std::optional<n::M> &a, const std::optional<n::M> &b) { return a == b; }
#ifdef _GLIBCXX_RELEASE
struct OM : std::optional<n::M> {};
using w1 = std::__optional_eq_t<n::M, OM>;
using w2 = std::__optional_eq_t<OM, n::M>;
#endif
";
    let post = pre.replace(
        "inline MA copy(const MA &x) { return x; }\n",
        "inline MA copy(const MA &x) { return x; }\n}\nnamespace b {\n",
    );
    let post = post.replace("n::M", "b::M");
    std::fs::write(dir.join("pre.cpp"), pre).unwrap();
    std::fs::write(dir.join("post.cpp"), post).unwrap();
    std::fs::write(dir.join("ctl_int.cpp"), wp5059_control("int")).unwrap();
    std::fs::write(dir.join("ctl_long.cpp"), wp5059_control("long")).unwrap();
    let keys = [
        "std::__optional_eq_t<n::M, n::M>",
        "std::__optional_eq_t<n::M, std::optional<n::M>>",
        "std::__optional_eq_t<std::optional<n::M>, n::M>",
        "std::__optional_eq_t<n::M, OM>",
        "std::__optional_eq_t<OM, n::M>",
    ];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let run = |file: &str, std: &str| {
            let flags = ["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"];
            let out = kiln_verified(&dir, &[&[std, compat][..], &flags[..], &[file]].concat());
            assert_eq!(out.code, 0, "{compat} {file} failed:\n{}", out.stderr);
            trait_key_accounts(&out.stdout)
        };
        let pre = run("pre.cpp", "-std=c++17");
        if !pre.keys().any(|k| k.starts_with("std::__optional_eq_t<")) {
            // Not libstdc++'s `<optional>`: nothing to pin.
            eprintln!("{compat}: no std::__optional_eq_t key, skipped");
            continue;
        }
        // At compat 19 the conversions to `std::optional` reject constructor
        // templates before their default arguments: those count (WP-5745).
        let optional = if compat.ends_with("19") { "3 unaccounted=1" } else { "3 unaccounted=0" };
        // `==` completes its operand `std::optional<..>`, which no row of the
        // alias names: it counts (WP-6366). `OM`, derived from it, does not.
        let counted = "3 unaccounted=1";
        for k in keys {
            let want = if k.contains("optional<") { counted } else { optional };
            assert_eq!(pre.get(k).map(String::as_str), Some(want), "{compat} pre {k}");
        }
        let post = run("post.cpp", "-std=c++17");
        assert!(post.keys().all(|k| !k.contains("n::M")), "{compat} post: {post:?}");
        // The mixed keys compare `b::M` with `std::optional<b::M>`, which
        // considers converting `b::M` to `std::optional<b::M>`: they read
        // `_Optional_base<b::M>`'s `in_place_t` constructor selection and so
        // `std::optional<b::M>`'s base choice, whose `BaseClause` key reads
        // the `__and_v` pairs over `b::M` and certifies by rule R4 (charged
        // before WP-5139).
        for k in keys.map(|k| k.replace("n::M", "b::M")) {
            let got = post.get(&k).map(String::as_str);
            // The unmixed key converts nothing after the move.
            let want = if k.contains("optional<") {
                counted
            } else if k.contains("OM") {
                optional
            } else {
                "3 unaccounted=0"
            };
            assert_eq!(got, Some(want), "{compat} post {k}: {post:?}");
        }
        for f in ["ctl_int.cpp", "ctl_long.cpp"] {
            let ctl = run(f, "-std=c++17");
            for k in keys {
                let want = Some("3 unaccounted=1");
                assert_eq!(ctl.get(k).map(String::as_str), want, "{compat} {f} {k}");
            }
        }
    }
}

/// The conformance case of the test above, `extent-var-trait-reads.cpp`, with
/// ordinary classes derived from the specializations that it asks about.
#[test]
fn wp5059_trait_reads_of_a_specialization_and_of_a_class_derived_from_it() {
    let dir = scratch("wp5059-var-trait-twins");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let run = |file: &str, std: &str| {
            let flags = ["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"];
            let out = kiln_verified(&dir, &[&[std, compat][..], &flags[..], &[file]].concat());
            assert_eq!(out.code, 0, "{compat} {file} failed:\n{}", out.stderr);
            trait_key_accounts(&out.stdout)
        };
        // The operand of the trait is a specialization there, which counts,
        // and so does one that an ordinary class is derived from (WP-6366).
        let twins = "\
struct SelI : Sel<int> {};
struct SelH : Sel<HC<long>> {};
struct SelD : Sel<DT<int>> {};
struct SelE : Sel<DT<long>> {};
struct MAI : MA<int> {};
struct MAH : MA<HC<long>> {};
struct MAD : MA<DT<int>> {};
struct MAE : MA<DT<long>> {};
using t1 = Conv<SelI, Meta>;
using t2 = Conv<SelH, Meta>;
using t3 = Conv<SelD, Meta>;
using t4 = Conv<SelE, Meta>;
using t5 = Copy<MAI>;
using t6 = Copy<MAH>;
using t7 = Copy<MAD>;
using t8 = Copy<MAE>;
static_assert(t1::value && t2::value && t3::value && !t4::value);
static_assert(t5::value && t6::value && t7::value && !t8::value);
";
        let file = std::fs::read_to_string(corpus().join("extent-var-trait-reads.cpp")).unwrap();
        std::fs::write(dir.join("twins.cpp"), format!("{file}{twins}")).unwrap();
        let corpus = run("twins.cpp", "-std=c++20");
        let want = [
            ("Conv<SelI, Meta>", "0 unaccounted=1"),
            ("Conv<SelH, Meta>", "0 unaccounted=1"),
            ("Conv<SelD, Meta>", "0 unaccounted=1"),
            ("Conv<SelE, Meta>", "0 unaccounted=1"),
            ("Copy<MAI>", "0 unaccounted=1"),
            ("Copy<MAH>", "0 unaccounted=1"),
            ("Copy<MAD>", "0 unaccounted=1"),
            ("Copy<MAE>", "0 unaccounted=1"),
            ("Conv<Sel<int>, Meta>", "0 unaccounted=1"),
            ("Conv<Sel<HC<long>>, Meta>", "0 unaccounted=1"),
            ("Conv<Sel<DT<int>>, Meta>", "0 unaccounted=1"),
            ("Conv<Sel<DT<long>>, Meta>", "0 unaccounted=1"),
            ("Copy<MA<int>>", "0 unaccounted=1"),
            ("Copy<MA<HC<long>>>", "0 unaccounted=1"),
            ("Copy<MA<DT<int>>>", "0 unaccounted=1"),
            ("Copy<MA<DT<long>>>", "0 unaccounted=1"),
            ("Conv<SelT<int>, Meta>", "0 unaccounted=1"),
            ("Conv<SelT<long>, Meta>", "0 unaccounted=1"),
        ];
        for (k, a) in want {
            assert_eq!(corpus.get(k).map(String::as_str), Some(a), "{compat} {k}: {corpus:?}");
        }
        // The reader's own operand through `HT<T>`: as the raw trait.
        for t in ["int", "long"] {
            let var = corpus.get(&format!("Conv<SelR<{t}>, Meta>"));
            assert_eq!(var, corpus.get(&format!("Conv<SelRaw<{t}>, Meta>")), "{compat} {t}");
        }
    }
}

/// WP-5059 r3 (spec/ast.md §18.14.11, §18.14.12): a member `static_assert`
/// of a non-template class reads trait-form variables under the class's
/// extent, whose evaluation runs again for a constant evaluation where no
/// site sweeps its selection attempts: they carry the `const-eval`
/// exemption (they were unplaced, failing verification), and the exemption
/// only places them: the charges the evaluation reads still reach the
/// extent. `Flip` reads `cv<Bot, A<3>>`, which `Bot`'s member flips (`true`
/// with `H<int>`, `false` with `H<long>`, both through `H`'s unkeyed
/// `noexcept`); `Deep` reads `cv<R, A<1>>`, whose evaluation reads it in
/// turn. Both readers of the extents charge with either `H` and are
/// complete with the clean `HC<long>`, at compat 19 and 22.
#[test]
fn wp5059_member_static_assert_reads() {
    let dir = scratch("wp5059-member-static-assert");
    let src = |member: &str| {
        format!(
            "\
template <bool B, class A, class B2> struct Pick {{ using type = A; }};
template <class A, class B2> struct Pick<false, A, B2> {{ using type = B2; }};
template <bool B, class T = void> struct EnableIf {{}};
template <class T> struct EnableIf<true, T> {{ using type = T; }};
template <class T, T V> struct IC {{ static constexpr T value = V; }};
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
struct Meta {{}};
struct Other {{}};
template <class T> struct W {{ W() noexcept(sizeof(T) == sizeof(int)); }};
template <bool B> struct Dt {{}};
template <> struct Dt<false> {{ ~Dt() = delete; }};
template <class T>
struct H : Pick<noexcept(W<T>()), Meta, Other>::type {{ Dt<noexcept(W<T>())> d; }};
template <class T> struct HC : Meta {{ T t; }};
template <int N> struct A {{}};
template <class T, class... Args> inline constexpr bool cv = __is_constructible(T, Args...);
struct Bot {{ Bot(A<3>); {member} h; }};
struct R;
template <int N> struct Tgt {{ using type = typename Pick<(N < 2), R, Bot>::type; }};
struct R {{
  template <int N, typename EnableIf<cv<typename Tgt<N>::type, A<N + 1>>, bool>::type = false>
  R(A<N>);
  R(A<2>);
}};
struct Flip : Meta {{ static_assert(cv<Bot, A<3>> || sizeof(int) != 0); }};
struct Deep : Meta {{ static_assert(cv<R, A<1>>); }};
using kf = Conv<Flip, Meta>;
using kd = Conv<Deep, Meta>;
template <class T> using Em = IC<bool, __is_empty(T)>;
using ef = Em<Flip>;
using ed = Em<Deep>;
static_assert(kf::value && kd::value && ef::value && ed::value);
"
        )
    };
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (member, want) in [
            ("H<int>", "0 unaccounted=1"),
            ("H<long>", "0 unaccounted=1"),
            ("HC<long>", "0 unaccounted=0"),
        ] {
            std::fs::write(dir.join("t.cpp"), src(member)).unwrap();
            let flags = ["-std=c++20", "-fsyntax-only", "-fkiln-written-ref-keys"];
            let out = kiln_verified(
                &dir,
                &[&[compat][..], &flags[..], &["-fkiln-dump-written-refs", "t.cpp"]].concat(),
            );
            assert_eq!(out.code, 0, "{compat} {member}:\n{}", out.stderr);
            assert!(
                !out.stderr.contains("internal check failed"),
                "{compat} {member}:\n{}",
                out.stderr
            );
            assert!(
                out.stdout.contains("place=unplaced reason=const-eval"),
                "{compat} {member}: no exempted attempt"
            );
            let accounts = trait_key_accounts(&out.stdout);
            // A conversion reads every member, and does not see that the
            // `static_assert` can only fail: it always counts (WP-6366).
            for (k, want) in [
                ("Conv<Flip, Meta>", "0 unaccounted=1"),
                ("Conv<Deep, Meta>", "0 unaccounted=1"),
                ("Em<Flip>", want),
                ("Em<Deep>", want),
            ] {
                assert_eq!(
                    accounts.get(k).map(String::as_str),
                    Some(want),
                    "{compat} {member} {k}"
                );
            }
        }
    }
}

/// The chain of [`wp5059_trait_initializer_chain_is_bounded`] at `depth`:
/// `bot` is `None` for the clean chain (`Tgt<D>` is `Meta`), else whether
/// the chain over the bottom `Bot` holding `H<long>` is a DAG (each level
/// with a `B` twin).
fn wp5059_chain_source(depth: u32, bot: Option<bool>) -> String {
    let mut out = String::from(
        "\
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <bool B, class T = void> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct Other {};
template <int N> struct A {};
template <int N> struct B {};
template <class T, class... Args> inline constexpr bool cv = __is_constructible(T, Args...);
",
    );
    let below = match bot {
        None => "Meta",
        Some(dag) => {
            out.push_str(
                "\
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B> struct Dt {};
template <> struct Dt<false> { ~Dt() = delete; };
template <class T>
struct H : Pick<noexcept(W<T>()), Meta, Other>::type { Dt<noexcept(W<T>())> d; };
",
            );
            let twin = if dag { format!(" Bot(B<{depth} + 1>);") } else { String::new() };
            let _ = writeln!(out, "struct Bot {{ Bot(A<{depth} + 1>);{twin} H<long> h; }};");
            "Bot"
        }
    };
    let guard = if bot == Some(true) {
        "cv<typename Tgt<N>::type, A<N + 1>> && cv<typename Tgt<N>::type, B<N + 1>>"
    } else {
        "cv<typename Tgt<N>::type, A<N + 1>>"
    };
    let _ = write!(
        out,
        "\
struct R;
template <int N> struct Tgt {{ using type = typename Pick<(N < {depth}), R, {below}>::type; }};
struct R {{
  template <int N, typename EnableIf<{guard}, bool>::type = false>
  R(A<N>);
  R(A<{depth}>);
"
    );
    if bot == Some(true) {
        let _ = write!(
            out,
            "\
  template <int N, typename EnableIf<{guard}, bool>::type = false>
  R(B<N>);
  R(B<{depth}>);
"
        );
    }
    out.push_str("};\n");
    out
}

/// WP-5059 r2, r3 (spec/ast.md §18.14.11): a chain of trait-form variables,
/// each read several times by the trait of the one before it (constructor
/// templates of `R` guarded by `cv<Tgt<N>::type, A<N + 1>>`, `Tgt<N>` naming
/// `R` below the depth `D`), is evaluated again for its reader a bounded
/// number of times, not a number exponential in its length: depth 2 is
/// complete, depth 24 charges (its read graph is 16 deep). So do a chain of
/// 60 and a DAG of 30 (two guards per constructor, `A` and `B`) whose bottom
/// `Bot` holds the missed `H<long>`: every holder that reads it is charged,
/// and the holder-free memo of charged reads and the work budget keep the
/// many holders of the reader's deduction from evaluating the graph again
/// each. The accounts are the same through a PCH, a module (image and
/// replay) and when the middle of the chain was evaluated first. The bound
/// on the work is pinned by counting trait-form evaluations, in
/// `wp5059_trait_initializer_work_is_bounded` (`kiln_parse`'s
/// `tests/written_refs.rs`); the time limit here only stops a hang.
/// `Call<Twin>` tells the depths apart: its row names the conversion function
/// that the call finds. The trait names nothing, so that `Sel<int>`, its
/// operand or the base of its operand, counts at any depth (WP-6366).
#[test]
fn wp5059_trait_initializer_chain_is_bounded() {
    let dir = scratch("wp5059-trait-init-chain");
    let shared = wp5059_chain_source;
    let consumer = "\
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
template <class T> struct Sel {
  operator typename Pick<cv<typename Pick<sizeof(T) != 0, R, Meta>::type, A<0>>, Meta,
                         Other>::type() const;
};
struct Twin : Sel<int> {};
using s = Conv<Sel<int>, Meta>;
using t = Conv<Twin, Meta>;
template <class T> T dv();
char take(Meta);
template <class T> using Call = IC<bool, sizeof(take(dv<T>())) == 1>;
using c = Call<Twin>;
static_assert(s::value && t::value && c::value);
";
    // Runs kiln++ under written-reference verification, failing when it
    // hangs.
    let run = |args: &[&str]| {
        let out_path = dir.join("out.txt");
        let mut child = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .stdout(std::fs::File::create(&out_path).unwrap())
            .stderr(std::fs::File::create(dir.join("err.txt")).unwrap())
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() > std::time::Duration::from_mins(2) {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{args:?} did not finish within 2 min");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let stderr = std::fs::read_to_string(dir.join("err.txt")).unwrap();
        assert_eq!(status.code(), Some(0), "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        std::fs::read_to_string(&out_path).unwrap()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let image = "-fkiln-bmi-image";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (depth, bot, want) in [
            (2, None, "2 unaccounted=0"),
            (24, None, "2 unaccounted=1"),
            (60, Some(false), "2 unaccounted=1"),
            (30, Some(true), "2 unaccounted=1"),
        ] {
            let shared = shared(depth, bot);
            std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
            std::fs::write(
                dir.join("first.cpp"),
                format!("{shared}static_assert(cv<R, A<1>>);\n{consumer}"),
            )
            .unwrap();
            std::fs::write(dir.join("h.h"), &shared).unwrap();
            std::fs::write(dir.join("use.cpp"), consumer).unwrap();
            std::fs::write(
                dir.join("m.cppm"),
                format!("export module m;\nexport {{\n{shared}}}\n"),
            )
            .unwrap();
            std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
            let dump = [std, compat, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
            let accounts = |file: &[&str]| trait_key_accounts(&run(&[&dump[..], file].concat()));
            let one = accounts(&["one.cpp"]);
            let at = format!("{compat} depth {depth} {bot:?}");
            for (key, want) in [
                ("Call<Twin>", want),
                ("Conv<Twin, Meta>", "0 unaccounted=1"),
                ("Conv<Sel<int>, Meta>", "0 unaccounted=1"),
            ] {
                assert_eq!(one.get(key).map(String::as_str), Some(want), "{at} {key}: {one:?}");
            }
            assert_eq!(accounts(&["first.cpp"]), one, "{at}: middle of the chain first");
            let _ = run(&[std, compat, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
            assert_eq!(accounts(&["-include-pch", "h.pch", "use.cpp"]), one, "{at}: PCH");
            let _ = run(&[std, compat, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
            let via_image = accounts(&[image, "-fmodule-file=m=m.pcm", "import.cpp"]);
            assert_eq!(via_image, one, "{at}: module consumer (image)");
            let via_replay = accounts(&["-fmodule-file=m=m.pcm", "import.cpp"]);
            assert_eq!(via_replay, one, "{at}: module consumer (replay)");
        }
    }
}

/// The prefix (PCH, `-include`, module interface) of
/// [`wp5074_base_choice_reads_carry_through_pch_and_bmi`].
const WP5074_CARRY_SHARED: &str = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
struct MB { static constexpr int v = 1; };
struct OB { static constexpr int v = 2; };
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <class T> using Cm = IC<bool, __is_convertible(T *, Meta *)>;
template <class T> using Cv = IC<bool, __is_convertible(T *, MB *)>;
template <class T> using Mv = IC<int, T::v>;
template <class T> using MemOwn = typename T::own;
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
template <class T> using NoexW = Pick<noexcept(W<T>()), unsigned char, unsigned long>;
Meta pick(Meta *);
Other pick(...);
template <class T> using Pk = decltype(pick((T *)0));
template <class T> struct S10 : TrB<T>::type {};
template <class T> struct S9 : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
template <class T> struct SV : Pick<noexcept(W<T>()), MB, OB>::type {};
template <class T> struct O { struct In : TrB<T>::type {}; };
template <class T> struct S8 : TrB<T>::type { using own = int; };
template <class T> struct S10C : TrBC<T>::type {};
template <class T> struct SVC : Pick<__is_same(T, long), MB, OB>::type {};
template <class C> struct C2 {
  typedef typename NoexW<C>::type size_type;
  operator typename Pick<(sizeof(size_type) > 1), Meta, Other>::type() const;
};
constexpr int z10 = sizeof(S10<long>);
constexpr int z9 = sizeof(S9<long>);
constexpr int zv = sizeof(SV<long>);
constexpr int zo = sizeof(O<long>::In);
constexpr int z8 = sizeof(S8<long>);
constexpr int zc10 = sizeof(S10C<long>);
constexpr int zcv = sizeof(SVC<long>);
constexpr int zc2 = sizeof(C2<long>);
namespace bm {
struct BMB {
  operator Meta() const;
  template <class U> friend Meta adlt(const U &) { return {}; }
};
} // namespace bm
namespace bo {
struct BOB {
  template <class U> friend Other adlt(const U &) { return {}; }
};
} // namespace bo
template <class T> T &&dv();
Meta bpick(const bm::BMB *);
Other bpick(const void *);
Meta icf(Meta);
Other icf(...);
template <class X> using RPtr = decltype(bpick(static_cast<X *>(nullptr)));
template <class X> using RBo = IC<bool, __is_base_of(bm::BMB, X)>;
template <class X> using RCv = IC<bool, __is_convertible(X, Meta)>;
template <class X> using RAdt = decltype(adlt(dv<X &>()));
template <class X> using RIc = decltype(icf(dv<X &>()));
template <class T> struct Bi : Pick<noexcept(W<T>()), bm::BMB, bo::BOB>::type {};
template <class T> struct BCi : Pick<__is_same(T, long), bm::BMB, bo::BOB>::type {};
template <class T> struct BDn : Bi<T> {};
constexpr int zbi = sizeof(Bi<long>);
constexpr int zbci = sizeof(BCi<long>);
constexpr int zbd = sizeof(BDn<long>);
template <class T> constexpr bool dc = __is_constructible(T);
template <class X> using RO = typename X::own;
template <class T> struct VK : TrB<T>::type { using own = T; VK() requires dc<own> = default; };
template <class T> struct VI : TrB<T>::type { using own = T; VI() requires dc<own> = default; };
constexpr int zvi = sizeof(VI<long>);
template <class T> struct VT : TrB<T>::type { using own = T; VT() requires dc<T> = default; };
template <class T> struct VC2 : TrB<T>::type {
  using own = T;
  VC2() requires dc<own> && __is_convertible(VC2 *, Meta *) = default;
};
template <class T> struct VC3 : TrB<T>::type {
  using own = T;
  VC3() requires dc<own> && __is_convertible(VC3 *, Meta *) = default;
};
template <class X> using DC = IC<bool, __is_constructible(X)>;
constexpr int zc3 = sizeof(VC3<long>);
";

/// Its consumer.
const WP5074_CARRY_CONSUMER: &str = "\
using a1 = Cm<S10<long>>;
using a2 = Cv<S9<long>>;
using a3 = Mv<SV<long>>;
using a4 = Cm<O<long>::In>;
struct D10 : S10<long> {};
using a5 = Cm<D10>;
using a6 = Pk<S10<long>>;
using a7 = Conv<C2<long>, Meta>;
using o1 = MemOwn<S8<long>>;
using c1 = Cm<S10C<long>>;
using c2 = Mv<SVC<long>>;
using c3 = Pk<S10C<long>>;
struct D10C : S10C<long> {};
using c4 = Cm<D10C>;
using c5 = Pk<D10C>;
using c6 = Pk<D10>;
static_assert(c4::value && __is_same(c5, Meta) && __is_same(c6, Other));
static_assert(!a1::value && !a2::value && a3::value == 2 && !a4::value && !a5::value);
static_assert(__is_same(a6, Other) && a7::value && __is_same(o1, int));
static_assert(c1::value && c2::value == 1 && __is_same(c3, Meta));
using b1 = RPtr<Bi<long>>;
using b2 = RBo<Bi<long>>;
using b3 = RCv<Bi<long>>;
using b4 = RAdt<Bi<long>>;
using b5 = RIc<Bi<long>>;
using b6 = RPtr<BDn<long>>;
using b7 = RAdt<BDn<long>>;
using d1 = RPtr<BCi<long>>;
using d2 = RAdt<BCi<long>>;
using d3 = RCv<BCi<long>>;
struct DBCi : BCi<long> {};
struct DBi : Bi<long> {};
using d4 = RPtr<DBCi>;
using d5 = RCv<DBCi>;
using d6 = RPtr<DBi>;
using d7 = RCv<DBi>;
static_assert(__is_same(d4, Meta) && d5::value && __is_same(d6, Other) && !d7::value);
static_assert(__is_same(b1, Other) && !b2::value && !b3::value && __is_same(b4, Other));
static_assert(__is_same(b5, Other) && __is_same(b6, Other) && __is_same(b7, Other));
static_assert(__is_same(d1, Meta) && __is_same(d2, Meta) && d3::value);
using e1 = RO<VK<long>>;
using e2 = RO<VI<long>>;
static_assert(__is_same(e1, long) && __is_same(e2, long));
using e5 = RO<VT<long>>;
static_assert(__is_same(e5, long));
using e3 = DC<VC2<long>>;
using e4 = DC<VC3<long>>;
static_assert(!e3::value && !e4::value);
";

/// WP-5074 (spec/ast.md §18.14.11): the base-specifier choices of the
/// implicit instantiations a PCH prefix or a module interface made (their
/// `BaseClause` keys) and the extent of a class whose member typedef read a
/// missed alias key are carried, so a consumer's trait over such a class or
/// over a class derived from it, its overload resolution converting through
/// the chosen base, its member found in the chosen base and the conversion
/// function reading the typedef charge as in one file and under `-include`;
/// so do the other readers of the class's completion (rule B: a
/// derived-to-base conversion, `__is_base_of`, an inherited conversion
/// function, argument-dependent lookup through a chosen base's hidden
/// friend), on the class and on a class derived from it. A member the class
/// declares itself (`S8`, `VT`) and the clean twins stay complete, with two
/// exceptions since WP-6366. An alias that completes the twin and does not
/// name it counts it, and so does a trait over an ordinary class derived from
/// it (`Cm<D10C>`, `RCv<DBCi>`); a conversion of that class counts nothing
/// (`Pk<D10C>`, `RPtr<DBCi>`). And a defaulted constructor's requires-clause
/// that names a typedef of its own class counts that class (`VK`, `VI`). A
/// requires-clause that converts the class through its chosen base charges
/// the constructibility trait (`VC2`, `VC3`).
#[test]
fn wp5074_base_choice_reads_carry_through_pch_and_bmi() {
    let dir = scratch("wp5074-base-choice-carry");
    let (shared, consumer) = (WP5074_CARRY_SHARED, WP5074_CARRY_CONSUMER);
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let std = "-std=c++20";
        let keys = "-fkiln-written-ref-keys";
        let dump = [std, compat, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
        let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
        let want = [
            ("Cm<S10<long>>", "0 unaccounted=1"),
            ("Cv<S9<long>>", "0 unaccounted=1"),
            ("Mv<SV<long>>", "1 unaccounted=1"),
            ("Cm<O<long>::In>", "0 unaccounted=1"),
            ("Cm<D10>", "0 unaccounted=1"),
            ("Pk<S10<long>>", "1 unaccounted=1"),
            ("Conv<C2<long>, Meta>", "0 unaccounted=1"),
            ("MemOwn<S8<long>>", "1 unaccounted=0"),
            ("Cm<S10C<long>>", "0 unaccounted=1"),
            ("Cm<D10C>", "0 unaccounted=1"),
            ("Mv<SVC<long>>", "1 unaccounted=0"),
            ("Pk<S10C<long>>", "1 unaccounted=1"),
            ("Pk<D10C>", "1 unaccounted=0"),
            ("Pk<D10>", "1 unaccounted=1"),
            ("RPtr<Bi<long>>", "1 unaccounted=1"),
            ("RBo<Bi<long>>", "0 unaccounted=1"),
            ("RCv<Bi<long>>", "0 unaccounted=1"),
            ("RAdt<Bi<long>>", "2 unaccounted=1"),
            ("RIc<Bi<long>>", "2 unaccounted=1"),
            ("RPtr<BDn<long>>", "1 unaccounted=1"),
            ("RAdt<BDn<long>>", "2 unaccounted=1"),
            ("RPtr<BCi<long>>", "1 unaccounted=1"),
            ("RPtr<DBCi>", "1 unaccounted=0"),
            ("RPtr<DBi>", "1 unaccounted=1"),
            ("RAdt<BCi<long>>", "2 unaccounted=0"),
            ("RCv<BCi<long>>", "0 unaccounted=1"),
            ("RCv<DBCi>", "0 unaccounted=1"),
            ("RCv<DBi>", "0 unaccounted=1"),
            ("RO<VK<long>>", "1 unaccounted=1"),
            ("RO<VI<long>>", "1 unaccounted=1"),
            ("RO<VT<long>>", "1 unaccounted=0"),
            ("DC<VC2<long>>", "0 unaccounted=1"),
            ("DC<VC3<long>>", "0 unaccounted=1"),
        ];
        for (k, a) in want {
            assert_eq!(one.get(k).map(String::as_str), Some(a), "{k} {compat}: {one:?}");
        }
        let include =
            trait_key_accounts(&run(&[&dump[..], &["-include", "h.h", "use.cpp"]].concat()));
        assert_eq!(include, one, "-include {compat}");
        let _ = run(&[std, compat, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch =
            trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
        assert_eq!(pch, one, "PCH consumer {compat}");
        let image = "-fkiln-bmi-image";
        let _ = run(&[std, compat, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
        let via_image =
            trait_key_accounts(&run(
                &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
            ));
        assert_eq!(via_image, one, "module consumer (image) {compat}");
        let _ = run(&[std, compat, keys, "--precompile", "m.cppm", "-o", "m.pcm"]);
        let via_replay =
            trait_key_accounts(&run(
                &[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()
            ));
        assert_eq!(via_replay, one, "module consumer (replay) {compat}");
    }
}

/// Rule B (spec/ast.md §18.14.11, WP-5079): a declaration image can
/// conservatively charge reads of a pure dependent base choice, including
/// a fresh consumer specialization; replay certifies the reads of the
/// ordinary classes `C6` and `D0` (WP-5272). `CleanMid<char, 0>` itself is a
/// specialization that the alias does not name, which counts (WP-6366).
#[test]
fn wp5079_pure_base_choice_declaration_image_precision_gap() {
    let dir = scratch("wp5079-pure-base-choice");
    std::fs::write(
        dir.join("bm4.cppm"),
        "\
export module bm4;
export template <bool B> struct Flag { static constexpr bool value = B; };
export template <bool B, class A, class C> struct Pick { using type = A; };
template <class A, class C> struct Pick<false, A, C> { using type = C; };
export struct Meta {};
export struct Other {};
export template <class D> using ToMeta = Flag<__is_convertible(D*, Meta*)>;
export template <class T, int N> struct CleanH : Pick<__is_same(T, long long), Meta, Other>::type {};
export template <class T, int N> struct CleanMid : CleanH<T, N> {};
export struct C6 : CleanH<char, 2> {};
",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "\
import bm4;
using A = ToMeta<C6>;
using B = ToMeta<CleanMid<char, 0>>;
struct D0 : CleanMid<char, 0> {};
using C = ToMeta<D0>;
static_assert(!A::value && !B::value && !C::value);
",
    )
    .unwrap();

    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let image = "-fkiln-bmi-image";
    let image_note = "imported 'bm4' from its declaration image";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let built = kiln_verified(
            &dir,
            &[std, compat, keys, image, "-v", "--precompile", "bm4.cppm", "-o", "bm4.pcm"],
        );
        assert_eq!(built.code, 0, "{compat}: precompile:\n{}", built.stderr);
        assert!(built.stderr.contains("with a declaration image of"), "{compat}: {}", built.stderr);

        for (mode, has_image, misses, cert) in
            [(image, true, 1, 0), ("-fno-kiln-bmi-image", false, 1, 0)]
        {
            let used = kiln_verified(
                &dir,
                &[
                    std,
                    compat,
                    keys,
                    mode,
                    "-v",
                    "-fsyntax-only",
                    "-fkiln-dump-written-refs",
                    "-fmodule-file=bm4=bm4.pcm",
                    "use.cpp",
                ],
            );
            assert_eq!(used.code, 0, "{compat} {mode}:\n{}", used.stderr);
            assert_eq!(
                used.stderr.contains(image_note),
                has_image,
                "{compat} {mode}:\n{}",
                used.stderr
            );
            for (args, misses, cert) in
                [("C6", misses, cert), ("D0", misses, cert), ("CleanMid<char, 0>", 1, 0)]
            {
                let account = format!("<{args}> rows=0 unaccounted={misses} cert={cert}");
                assert!(
                    used.stdout.lines().any(|line| {
                        line.starts_with("keys  key=alias:ToMeta@") && line.ends_with(&account)
                    }),
                    "{compat} {mode}: expected {account} in:\n{}",
                    used.stdout
                );
            }
        }
    }
}

/// WP-5085 (spec/ast.md §18.14.11): a key that fills a default template
/// argument takes the charge of the default's `DefaultArg` key, also when
/// that key comes from a PCH prefix or a module interface (its image and its
/// replay): `SN<long>`'s default key is committed by the prefix's own use and
/// reused by the consumer's alias, `ST<long>`'s is committed in the consumer.
/// Both aliases charge as in one file, and so does an alias that fails after
/// filling `SN<long>`'s default; an explicit argument and a clean default
/// stay complete, failing or not.
#[test]
fn wp5085_default_template_arg_charge_carries_through_pch_and_bmi() {
    let dir = scratch("wp5085-default-arg-carry");
    let shared = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct Id { using type = T; };
template <class T, int V = (__is_same(typename TrB<T>::type, Meta) ? 1 : 2)> struct SN {
  static constexpr int value = V;
};
template <class T, class U = typename TrB<T>::type> struct ST {
  static constexpr int value = __is_same(U, Meta) ? 1 : 2;
};
template <class T, class U = typename Id<T>::type> struct CT {
  static constexpr int value = __is_same(U, long) ? 1 : 2;
};
template <bool B, class T = void> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
using warm = SN<long>;
";
    let consumer = "\
template <class T> using AN = IC<int, SN<T>::value>;
template <class T> using ATy = IC<int, ST<T>::value>;
template <class T> using AE = IC<int, SN<T, 1>::value>;
template <class T> using ACT = IC<int, CT<T>::value>;
using a1 = AN<long>;
using a2 = ATy<long>;
using e1 = AE<long>;
using c1 = ACT<long>;
static_assert(a1::value == 2 && a2::value == 2 && e1::value == 1 && c1::value == 1);
template <class T> using FL = typename EI<SN<T>::value == 1>::type;
template <class T> using FLC = typename EI<CT<T>::value == 2>::type;
template <class T, class = void> struct HF { static constexpr int value = 0; };
template <class T> struct HF<T, FL<T>> { static constexpr int value = 1; };
template <class T, class = void> struct HFC { static constexpr int value = 0; };
template <class T> struct HFC<T, FLC<T>> { static constexpr int value = 1; };
static_assert(HF<long>::value == 0 && HFC<long>::value == 0);
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
    let want = [
        ("AN<long>", "1 unaccounted=1"),
        ("ATy<long>", "1 unaccounted=1"),
        ("AE<long>", "1 unaccounted=0"),
        ("ACT<long>", "1 unaccounted=0"),
        ("FL<long>", "3 unaccounted=1 failed"),
        ("FLC<long>", "3 unaccounted=0 failed"),
    ];
    for (k, a) in want {
        assert_eq!(one.get(k).map(String::as_str), Some(a), "{k}: {one:?}");
    }
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(pch, one, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let via_image =
        trait_key_accounts(&run(
            &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
        ));
    assert_eq!(via_image, one, "module consumer (image)");
    let via_replay =
        trait_key_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(via_replay, one, "module consumer (replay)");
}

/// WP-5599 (spec/ast.md §18.14.11, H7): a name that needs only the
/// declaration of a variable template specialization reads which partial
/// specialization declares it. Every satisfaction key that asks records the
/// edge to the accepted partial's key: the first, a later one, and one that
/// finds the specialization already chosen, by a name outside any concept, by
/// a precompiled header or by a module interface.
#[test]
fn wp5599_accepted_partial_edge_carries_through_pch_and_bmi() {
    let dir = scratch("wp5599-accepted-partial-edge");
    let shared = "\
template <class T> struct isp { static constexpr bool value = sizeof(T) == 2; };
template <class T> constexpr bool isp_v = isp<T>::value;
template <class T> constexpr int bv = 5;
template <class T> requires isp_v<T> constexpr char bv<T *> = 1;
template <class T> int nv = 5;
template <class T> requires isp_v<T> char nv<T *> = 1;
constexpr int first = sizeof(bv<short *>) + sizeof(nv<short *>);
template <class T> constexpr int pv = 5;
template <class T> requires isp_v<T> constexpr char pv<T *> = 1;
inline int second = sizeof(pv<short *>);
template <class T> concept H1 = sizeof(bv<T *>) > 2;
";
    let consumer = "\
template <class T> concept A1 = sizeof(bv<T *>) > 2;
template <class T> concept A2 = sizeof(bv<T *>) > 3;
template <class T> concept N1 = sizeof(nv<T *>) > 2;
template <class T> concept N2 = sizeof(nv<T *>) > 3;
template <class T> concept P1 = sizeof(pv<T *>) > 2;
static_assert(!A1<short> && !A2<short> && !N1<short> && !N2<short> && !H1<short> && !P1<short>);
static_assert(!A2<unsigned short> && !A1<unsigned short>);
static_assert(A1<int> && A2<int> && N1<int> && N2<int>);
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    // `sat:A1@h.h:8:28<short>` without its position.
    let label = |l: &str| {
        let (name, rest) = l.split_once('@').unwrap_or((l, ""));
        format!("{name}{}", rest.find('<').map_or("", |i| &rest[i..]))
    };
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-std=c++20", compat, "-fkiln-written-ref-keys"];
        let run = |args: &[&str]| {
            let o = kiln_verified(&dir, &[&base[..], args].concat());
            assert_eq!(o.code, 0, "{compat} {args:?}:\n{}", o.stderr);
            o
        };
        // An image leaves out the key of the constraint, which has no place,
        // so the partial's key and its readers are charged.
        let check = |route: &str, dump: &str, account: &str| {
            let has = |start: &str, end: &str| {
                dump.lines().filter_map(|l| l.strip_prefix("keys  key=")).any(|l| {
                    let (key, rest) = l.split_once("> ").unwrap_or((l, ""));
                    let rest = rest.strip_prefix("delegation=").map_or(rest.to_owned(), label);
                    label(&format!("{key}>")) == start && rest == end
                })
            };
            for (concept, var) in
                [("H1", "bv"), ("A1", "bv"), ("A2", "bv"), ("N1", "nv"), ("N2", "nv"), ("P1", "pv")]
            {
                let ctx = format!("{compat} {route} {concept}:\n{dump}");
                let key = format!("sat:{concept}<short>");
                // `H1` is of the unrecorded part itself (`unaccounted=?`).
                if route != "unrecorded" || concept != "H1" {
                    assert!(has(&key, &format!("rows=0 {account}")), "{ctx}");
                }
                let edge = has(&key, &format!("partial:{var}<short *>"));
                assert_eq!(edge, route != "unrecorded", "{ctx}");
            }
        };
        let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
        let (certified, charged) =
            ("unaccounted=0 unsatisfied cert=1", "unaccounted=1 unsatisfied cert=0");
        check("text", &run(&[&dump[..], &["one.cpp"]].concat()).stdout, certified);
        let _ = run(&["-fkiln-pch-snapshot=write", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let load = ["-fkiln-pch-snapshot=load", "-include-pch", "h.pch", "use.cpp"];
        let pch = run(&[&dump[..], &load].concat());
        assert!(pch.stderr.contains("snapshot-timing: restore"), "{compat}:\n{}", pch.stderr);
        check("pch", &pch.stdout, certified);
        // A choice made in a part compiled without keys has no key to lead
        // to: its readers are charged.
        let made = kiln_verified(
            &dir,
            &[
                "-std=c++20",
                compat,
                "-fkiln-pch-snapshot=write",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ],
        );
        assert_eq!(made.code, 0, "{compat}:\n{}", made.stderr);
        check("unrecorded", &run(&[&dump[..], &load].concat()).stdout, charged);
        let image = "-fkiln-bmi-image";
        let _ = run(&[image, "--precompile", "m.cppm", "-o", "m.pcm"]);
        for (mode, has_image) in [(image, true), ("-fno-kiln-bmi-image", false)] {
            let used =
                run(&[&dump[..], &["-v", mode, "-fmodule-file=m=m.pcm", "import.cpp"]].concat());
            assert_eq!(
                used.stderr.contains("imported 'm' from its declaration image"),
                has_image,
                "{compat} {mode}:\n{}",
                used.stderr
            );
            check(mode, &used.stdout, if has_image { charged } else { certified });
        }
    }
}

/// spec/ast.md §18.14.11 (WP-5599): a constraint that names `bv<short>`,
/// whose default template argument decides the answer, is certified only
/// with the way to that argument. When the variable, or the concept too,
/// comes from a part compiled without keys, it is charged.
#[test]
fn wp5599_named_default_argument_from_a_part_without_keys() {
    let dir = scratch("wp5599-named-default-argument");
    let variable = |bv: &str| {
        format!(
            "\
template <class T> struct isp {{ static constexpr bool value = sizeof(T) == 2; }};
template <class T> constexpr bool isp_v = isp<T>::value;
template <bool> struct pick {{ using type = int; }};
template <> struct pick<true> {{ using type = char; }};
{bv}
inline int first = sizeof(bv<short>);
"
        )
    };
    let partial = variable(
        "\
template <class T, bool B = isp_v<T>> constexpr int bv = 5;
template <class T> constexpr char bv<T, true> = 1;",
    );
    // No partial specialization is chosen: only the default says it. With
    // keys this module is written without a declaration image ("a dependent
    // written name outside the image's bodies"), so it is replayed.
    let primary =
        variable("template <class T, class U = typename pick<isp_v<T>>::type> constexpr U bv = 1;");
    let explicit = variable(
        "\
template <class T, bool B = isp_v<T>> constexpr int bv = 5;
template <> constexpr char bv<short, true> = 1;",
    );
    let concept = "template <class T> concept C = sizeof(bv<short>) > 2;\n";
    let ask = "static_assert(!C<short>);\n";
    let keys = "-fkiln-written-ref-keys";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (header, consumer) in [
            (partial.clone(), format!("{concept}{ask}")),
            (format!("{partial}{concept}"), ask.to_owned()),
            (primary.clone(), format!("{concept}{ask}")),
            (explicit.clone(), format!("{concept}{ask}")),
        ] {
            std::fs::write(dir.join("h.h"), &header).unwrap();
            std::fs::write(dir.join("use.cpp"), &consumer).unwrap();
            std::fs::write(
                dir.join("m.cppm"),
                format!("export module m;\nexport {{\n{header}}}\n"),
            )
            .unwrap();
            std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
            for with_keys in [true, false] {
                let base = ["-std=c++20", compat];
                let part: Vec<&str> =
                    base.iter().copied().chain(with_keys.then_some(keys)).collect();
                // The verifier turns the records on, which takes the image
                // of `primary` away without keys too.
                let run = |args: &[&str]| {
                    let verified = args.contains(&keys);
                    let o = if verified { kiln_verified(&dir, args) } else { kiln(&dir, args) };
                    assert_eq!(o.code, 0, "{args:?}:\n{}", o.stderr);
                    o
                };
                let image = "-fkiln-bmi-image";
                let _ = run(&[&part[..], &["-x", "c++-header", "h.h", "-o", "h.pch"]].concat());
                let _ =
                    run(&[&part[..], &[image, "--precompile", "m.cppm", "-o", "m.pcm"]].concat());
                for route in [
                    &["-include-pch", "h.pch", "use.cpp"][..],
                    &[image, "-v", "-fmodule-file=m=m.pcm", "import.cpp"],
                ] {
                    let dump = [keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
                    let o = run(&[&base[..], &dump, route].concat());
                    if route.contains(&image) {
                        assert_eq!(
                            o.stderr.contains("imported 'm' from its declaration image"),
                            !(with_keys && header == primary),
                            "{}",
                            o.stderr
                        );
                    }
                    let ctx = format!("{compat} {route:?} keys={with_keys}\n{header}{}", o.stdout);
                    let of = |what: &str| {
                        o.stdout
                            .lines()
                            .any(|l| l.starts_with("keys  key=sat:C@") && l.contains(what))
                    };
                    assert_eq!(of("cert=1"), with_keys, "{ctx}");
                    assert_eq!(of("cert=0"), !with_keys, "{ctx}");
                    assert!(!with_keys || of(" delegation=default:bv@"), "{ctx}");
                }
            }
        }
    }
}

/// spec/ast.md §18.9.4, spec/modules.md §11.11: a complete class
/// specialization a BMI declaration image carries is built by the importer
/// while it reads the records, so its per-specialization rows come from the
/// image. A row that names a member of another implicit specialization no
/// record names (here one only an alias or a default argument reaches) is
/// carried with that member emitted on demand; one whose declaration the
/// image cannot carry at all (a member of a class with a default member
/// initializer) becomes a miss. The rows of a function specialization are
/// made again by the importer when it instantiates the body, so they take no
/// miss. Either way the importer accounts for the name under
/// `KILN_VERIFY_WRITTEN_REFS=1`, at either compat, and the rows and misses
/// match the replay's.
#[test]
fn bmi_image_carried_specialization_keeps_rows_naming_uncarried_members() {
    let dir = scratch("bmi-image-spec-rows-uncarried-members");
    // (name, module body, user source, a line the image dump must have,
    // what must equal the replay: the whole dump, the rows, or the rows
    // with one row replaced by its miss)
    let cases = [
        (
            "default",
            "\
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T, int V = (__is_same(typename TrB<T>::type, Meta) ? 1 : 2)> struct SN {
  static constexpr int value = V;
};
using warm = SN<long>;
",
            "static_assert(SN<long>::value == 2 && SN<int>::value == 1);\n",
            "'type' -> Pick<false, Meta, Other>::type@m_default.cppm:5:64 spec=TrB<long>@m_default.cppm:8:27",
            "rows",
        ),
        (
            "nttp",
            "\
template <class T> struct P { using type = int; };
template <class T> struct Q { using type = typename P<T>::type; };
template <class T> using B = typename Q<T>::type;
template <class T, B<T> V = 0> struct N {};
inline N<long> a;
",
            "N<long> b;\nN<char> c;\n",
            "'type' -> P<long>::type@m_nttp.cppm:3:37 spec=Q<long>@m_nttp.cppm:4:27",
            "dump",
        ),
        (
            "miss",
            "\
template <class T> struct P { using type = int; int x = 0; };
template <class T> struct Q { using type = typename P<T>::type; };
template <class T> using B = typename Q<T>::type;
template <class T, B<T> V = 0> struct N {};
inline N<long> a;
",
            "N<long> b;\n",
            "spec-miss  m_miss.cppm:4:59 spec=Q<long>@m_miss.cppm:4:27 frame=instantiation",
            "miss",
        ),
        (
            "fn_body",
            "\
template <class T> struct R { using type = int; };
template <class T> struct Box { using type = typename R<T>::type; };
template <class T> struct Bad { int x = 0; };
template <class U> int k(U) { return 1; }
template <class A> int f(Bad<A>) { return k(Box<A>{}); }
template <class T> struct S1 { static int g() { return f(Bad<T>{}); } };
inline int h() { return S1<long>::g(); }
",
            "int z = h();\n",
            "'f' -> f<long>@m_fn_body.cppm:7:24 found=f@m_fn_body.cppm:7:24 spec=S1<long>::g@m_fn_body.cppm:8:43",
            "dump",
        ),
        (
            "fn_member",
            "\
template <class T> struct R { using type = int; };
template <class T> struct Box { using type = typename R<T>::type; };
template <class U> int k(U) { return 1; }
template <class T> struct Bad { int x = k(Box<T>{}); };
template <class T> struct S1 { static int g() { Bad<T> b; return b.x; } };
inline int h() { return S1<long>::g(); }
",
            "int z = h();\n",
            "'x' -> Bad<long>::x@m_fn_member.cppm:6:37 spec=S1<long>::g@m_fn_member.cppm:7:43",
            "dump",
        ),
    ];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for case in cases {
            check_image_spec_rows(&dir, compat, case);
        }
    }
}

/// One case of `bmi_image_carried_specialization_keeps_rows_naming_uncarried_members`
/// at `compat`: (name, module body, user source, a line the image dump must
/// have, what must equal the replay's: `dump`, `rows`, or `miss` for the
/// rows with one row replaced by its miss).
fn check_image_spec_rows(dir: &Path, compat: &str, case: (&str, &str, &str, &str, &str)) {
    let (name, module, user, want, same) = case;
    let spec_rows = |dump: &str| -> Vec<String> {
        let mut rows: Vec<String> =
            dump.lines().filter(|l| l.contains(" spec=")).map(str::to_owned).collect();
        rows.sort();
        rows
    };
    let (cppm, pcm, cpp) =
        (format!("m_{name}.cppm"), format!("m_{name}.pcm"), format!("use_{name}.cpp"));
    let at = format!("{name} {compat}");
    std::fs::write(dir.join(&cppm), format!("export module m;\nexport {{\n{module}}}\n")).unwrap();
    std::fs::write(dir.join(&cpp), format!("import m;\n{user}")).unwrap();
    let keys = "-fkiln-written-ref-keys";
    let built = kiln_verified(
        dir,
        &["-std=c++20", compat, keys, "-v", "-fkiln-bmi-image", "--precompile", &cppm, "-o", &pcm],
    );
    assert_eq!(built.code, 0, "{at}: precompile:\n{}", built.stderr);
    assert!(built.stderr.contains("with a declaration image of"), "{at}:\n{}", built.stderr);
    let module_file = format!("-fmodule-file=m={pcm}");
    let dump = ["-std=c++20", compat, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let via_image =
        kiln_verified(dir, &[&dump[..], &["-v", "-fkiln-bmi-image", &module_file, &cpp]].concat());
    assert_eq!(via_image.code, 0, "{at}: image:\n{}", via_image.stderr);
    assert!(
        via_image.stderr.contains("imported 'm' from its declaration image"),
        "{at}:\n{}",
        via_image.stderr
    );
    assert!(via_image.stdout.contains(want), "{at}: want {want:?} in:\n{}", via_image.stdout);
    let via_replay = kiln_verified(dir, &[&dump[..], &[&module_file, &cpp]].concat());
    assert_eq!(via_replay.code, 0, "{at}: replay:\n{}", via_replay.stderr);
    let (image_rows, replay_rows) = (spec_rows(&via_image.stdout), spec_rows(&via_replay.stdout));
    match same {
        // Rows, misses and key accounts alike.
        "dump" => assert_eq!(via_image.stdout, via_replay.stdout, "{at}: image vs replay"),
        "rows" => assert_eq!(image_rows, replay_rows, "{at}: rows, image vs replay"),
        _ => {
            // The miss stands for the one row the image cannot carry.
            let row = "'type' -> P<long>::type@m_miss.cppm:3:37 spec=Q<long>@m_miss.cppm:4:27";
            assert!(via_replay.stdout.contains(row), "{at}:\n{}", via_replay.stdout);
            assert!(!via_image.stdout.contains(row), "{at}:\n{}", via_image.stdout);
            let without: Vec<String> =
                replay_rows.into_iter().filter(|l| !l.contains(row)).collect();
            let image_rows: Vec<String> =
                image_rows.into_iter().filter(|l| !l.starts_with("spec-miss")).collect();
            assert_eq!(image_rows, without, "{at}: rows, image vs replay");
        }
    }
}

/// WP-5102 (spec/ast.md §18.14.11): a failed `Deduction` key charges the
/// values its substitution reads by constant evaluation, and so do the
/// callers delegating to it, identically whether the templates come from
/// the main file, a `-include` header, a PCH prefix, or a module
/// interface (BMI declaration image and replay), at compat 19 and 22. The
/// `warm` prefix forms the failing deductions in the header first, so the
/// consumer's keys replay the memoized specializations.
#[test]
#[allow(clippy::too_many_lines, reason = "PCH and BMI carry across prefixes and compat 19/22")]
fn wp5102_failed_deduction_value_reads_carry() {
    fn keys(s: &str) -> Vec<&str> {
        s.lines()
            .filter(|l| {
                [
                    "keys  key=deduce:",
                    "keys  key=alias:BR@",
                    "keys  key=alias:R@",
                    "keys  key=partial:P@",
                ]
                .iter()
                .any(|p| l.starts_with(p))
            })
            .map(|l| l.split_once(" place=").map_or(l, |(k, _)| k))
            .collect()
    }
    fn account<'a>(ks: &[&'a str], prefix: &str) -> Option<&'a str> {
        ks.iter()
            .find(|l| l.starts_with(prefix) && l.contains(" rows="))
            .and_then(|l| no_cert(l).split(" unaccounted=").nth(1))
    }
    let dir = scratch("wp5102-deduction-value-reads");
    let prelude = "\
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
template <class T> struct SV { static constexpr int value = __is_same(typename TrB<T>::type, Meta) ? 1 : 2; };
template <class T> auto f(T) -> typename EI<SV<T>::value == 1, int>::type;
long f(...);
template <class T, class = typename EI<SV<T>::value == 1, int>::type> int g(T);
long g(...);
template <class T, int N = SV<T>::value, class = typename EI<N == 1, int>::type> int d(T);
long d(...);
template <class T> using R = decltype(f(T()));
template <class T> using BR = decltype(g(T()));
template <class T, class = int> struct P { static constexpr int v = 2; };
template <class T> struct P<T, decltype(g(T()))> { static constexpr int v = 1; };
";
    let main = "\
using F1 = decltype(f(1L));
using G1 = decltype(g(1L));
using D1 = decltype(d(1L));
using R1 = R<long>;
using BR1 = BR<long>;
static_assert(P<long>::v == 2);
static_assert(__is_same(F1, long) && __is_same(G1, long) && __is_same(D1, long));
";
    let prefixes: &[(&str, &str)] = &[
        ("cold", ""),
        (
            "warm",
            "static_assert(sizeof(f(1L)) + sizeof(g(1L)) + sizeof(d(1L)) == 3 * sizeof(long));\n",
        ),
    ];
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let flags = ["-std=c++20", compat, "-fkiln-written-ref-keys"];
        let run = |args: &[&str]| {
            let out = kiln_verified(&dir, &[&flags[..], args].concat());
            assert_eq!(out.code, 0, "{compat} {args:?}\n{}", out.stderr);
            out
        };
        let ctag = &compat[compat.len() - 2..];
        let one = format!("one_{ctag}.cpp");
        std::fs::write(dir.join(&one), format!("{prelude}{main}")).unwrap();
        let single = run(&[&dump[..], &[one.as_str()]].concat());
        let sk = keys(&single.stdout);
        for k in ["keys  key=deduce:f(", "keys  key=deduce:g(", "keys  key=deduce:d("] {
            assert_eq!(account(&sk, k), Some("1 failed"), "{compat} {k}: {sk:#?}");
        }
        assert_eq!(account(&sk, "keys  key=alias:R@"), Some("1"), "{compat}: {sk:#?}");
        for caller in ["keys  key=alias:BR@", "keys  key=partial:P@"] {
            assert!(
                sk.iter().any(|l| l.starts_with(caller) && l.contains("delegation=deduce:g(")),
                "{compat} {caller}: {sk:#?}"
            );
        }
        for &(label, prefix) in prefixes {
            let hdr = format!("h_{label}_{ctag}.hpp");
            let src = format!("m_{label}_{ctag}.cpp");
            let mod_name = format!("dv_{label}_{ctag}");
            let cppm = format!("{mod_name}.cppm");
            let imp = format!("imp_{label}_{ctag}.cpp");
            let pch_file = format!("p_{label}_{ctag}.pch");
            let pcm = format!("{mod_name}.pcm");
            let header = format!("{prelude}{prefix}");
            std::fs::write(dir.join(&hdr), &header).unwrap();
            std::fs::write(dir.join(&src), main).unwrap();
            std::fs::write(
                dir.join(&cppm),
                format!("export module {mod_name};\nexport {{\n{header}}}\n"),
            )
            .unwrap();
            std::fs::write(dir.join(&imp), format!("import {mod_name};\n{main}")).unwrap();

            let text = run(&[&dump[..], &["-include", &hdr, &src]].concat());
            run(&["-fkiln-written-refs", "-x", "c++-header", &hdr, "-o", &pch_file]);
            let pch = run(&[&dump[..], &["-include-pch", &pch_file, &src]].concat());
            assert!(pch.stderr.contains("snapshot-timing: restore"), "{}", pch.stderr);
            assert_eq!(pch.stdout, text.stdout, "{compat} {label}: PCH dump differs from -include");
            let tk = keys(&text.stdout);
            for k in ["keys  key=deduce:f(", "keys  key=deduce:g(", "keys  key=deduce:d("] {
                assert_eq!(account(&tk, k), Some("1 failed"), "{compat} {label} {k}: {tk:#?}");
            }

            let image =
                ["-fkiln-written-refs", "-fkiln-bmi-image", "--precompile", "-x", "c++-module"];
            run(&[&image[..], &[cppm.as_str(), "-o", pcm.as_str()]].concat());
            let mod_arg = format!("-fmodule-file={mod_name}={pcm}");
            let bmi = run(&[&dump[..], &["-fkiln-bmi-image", mod_arg.as_str(), &imp]].concat());
            let replay = run(&[&dump[..], &[mod_arg.as_str(), &imp]].concat());
            assert_eq!(bmi.stdout, replay.stdout, "{compat} {label}: BMI image vs replay");
            let bk = keys(&bmi.stdout);
            assert_eq!(bk.len(), tk.len(), "{compat} {label}: {bk:#?} vs {tk:#?}");
            for k in [
                "keys  key=deduce:f(",
                "keys  key=deduce:g(",
                "keys  key=deduce:d(",
                "keys  key=alias:R@",
            ] {
                assert_eq!(account(&bk, k), account(&tk, k), "{compat} {label} {k}: {bk:#?}");
            }
        }
    }
}

/// WP-5058 (spec/ast.md §18.14.11): a variable whose initialization read a
/// missed class is in `extent_miss`, which a PCH and a module interface
/// carry, so a consumer whose keys read its value gives the same accounts as
/// one file: a variable template's pattern (its written initializer's
/// constructor choice is a base query of the missed `D6`), a specialization
/// instantiated in the prefix (a cast), a namespace-scope variable and a
/// static data member of a non-template class charge; the clean twins stay
/// complete.
#[test]
fn wp5058_var_init_read_sets_carry_through_pch_and_bmi() {
    let dir = scratch("wp5058-var-init-carry");
    let shared = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <bool B> struct Dt {};
template <> struct Dt<false> { ~Dt() = delete; };
template <class T> struct H : Pick<noexcept(W<T>()), Meta, Other>::type {
  Dt<noexcept(W<T>())> d;
};
template <class T> struct HC : Pick<__is_same(T, long), Meta, Other>::type {};
struct D6 : H<long> {};
struct D6C : HC<long> {};
struct S { constexpr operator D6 *() const { return nullptr; } };
struct SC { constexpr operator D6C *() const { return nullptr; } };
struct X { int v; constexpr X(Meta *) : v(1) {} constexpr X(Other *) : v(2) {} };
struct Hold { using Tgt = X; };
template <class T> constexpr T v1 = X(S{}).v;
template <class T> constexpr typename T::Tgt v2{(D6 *)nullptr};
constexpr int pre = v2<Hold>.v;
constexpr int n8 = X(S{}).v;
struct Q9 { static constexpr int k = X(S{}).v; };
template <class T> constexpr T cv1 = X(SC{}).v;
template <class T> constexpr typename T::Tgt cv2{(D6C *)nullptr};
constexpr int cpre = cv2<Hold>.v;
constexpr int cn8 = X(SC{}).v;
";
    let consumer = "\
template <class T> using A1 = IC<T, v1<T>>;
template <class T> using A2 = IC<int, v2<T>.v>;
template <class T> using A8 = IC<int, n8 + 0 * sizeof(T)>;
template <class T> using A9 = IC<int, Q9::k + 0 * sizeof(T)>;
template <class T> using CA1 = IC<T, cv1<T>>;
template <class T> using CA2 = IC<int, cv2<T>.v>;
template <class T> using CA8 = IC<int, cn8 + 0 * sizeof(T)>;
using a1 = A1<int>;
using a2 = A2<Hold>;
using a8 = A8<int>;
using a9 = A9<int>;
using ca1 = CA1<int>;
using ca2 = CA2<Hold>;
using ca8 = CA8<int>;
static_assert(a1::value == 2 && a2::value == 2 && a8::value == 2 && a9::value == 2);
static_assert(ca1::value == 1 && ca2::value == 1 && ca8::value == 1 && pre == 2 && cpre == 1);
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = trait_key_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
    let want = [
        ("A1<int>", "0 unaccounted=1"),
        ("A2<Hold>", "1 unaccounted=1"),
        ("A8<int>", "0 unaccounted=1"),
        ("A9<int>", "0 unaccounted=1"),
        ("CA1<int>", "0 unaccounted=0"),
        ("CA2<Hold>", "1 unaccounted=0"),
        ("CA8<int>", "0 unaccounted=0"),
    ];
    for (k, a) in want {
        assert_eq!(one.get(k).map(String::as_str), Some(a), "{k}: {one:?}");
    }
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch =
        trait_key_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(pch, one, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let via_image =
        trait_key_accounts(&run(
            &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
        ));
    assert_eq!(via_image, one, "module consumer (image)");
    let via_replay =
        trait_key_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(via_replay, one, "module consumer (replay)");
}

/// The `alias:`, `partial:` and `sat:Cw` key lines of a written-refs dump
/// (their accounts and their printed delegations), source positions removed.
fn subst_child_lines(dump: &str) -> Vec<String> {
    let mut out: Vec<String> = dump
        .lines()
        .filter(|l| {
            ["alias:", "partial:", "sat:Cw"]
                .iter()
                .any(|k| l.starts_with(&format!("keys  key={k}")))
        })
        .filter(|l| l.contains(" rows=") || l.contains(" delegation="))
        .map(|l| {
            let mut s = String::new();
            let mut rest = l;
            while let Some(at) = rest.find('@') {
                s.push_str(&rest[..at]);
                // `@<line>:<col>`, or `@<file>:<line>:<col>` for another file.
                rest = &rest[at + 1..];
                rest = &rest[rest.find('<').unwrap_or(rest.len())..];
            }
            s.push_str(rest);
            s
        })
        .collect();
    out.sort();
    out
}

/// The prefix or interface of [`subst_child_charges_carry_through_pch_and_bmi`].
const SUBST_CHILD_CARRY_SHARED: &str = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
template <class T> struct SV { static constexpr int value = __is_same(typename TrB<T>::type, Meta) ? 1 : 2; };
template <class T, class = void> struct HA { static constexpr int value = 2; };
template <class T> struct HA<T, typename EI<SV<T>::value == 2, void>::type> {
  static constexpr int value = 1;
};
template <class T, class = void> struct HW { static constexpr int value = 2; };
template <class T> struct HW<T, typename EI<SV<T>::value == 2, void>::type> {
  static constexpr int value = 1;
};
template <class T, class = void> struct HAC { static constexpr int value = 2; };
template <class T> struct HAC<T, typename EI<__is_same(typename TrC<T>::type, Meta), void>::type> {
  static constexpr int value = 1;
};
static_assert(HW<long>::value == 1);
struct D6 : Pick<noexcept(W<long>()), Meta, Other>::type {};
template <class U> struct Wrap { using type = D6; };
template <class U> struct WrapC { using type = Meta; };
template <class U> concept Cw = __is_base_of(Meta, typename U::type);
template <class U> concept CwK = __is_class(typename U::type);
template <class T, class = void> struct PX { static constexpr int value = 2; };
template <class T> struct PX<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PXW { static constexpr int value = 2; };
template <class T> struct PXW<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PXC { static constexpr int value = 2; };
template <class T> struct PXC<T, typename EI<Cw<WrapC<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PXK { static constexpr int value = 2; };
template <class T> struct PXK<T, typename EI<CwK<WrapC<T>>, void>::type> { static constexpr int value = 1; };
static_assert(PXW<int>::value == 2);
template <class T, class = void> struct PF { static constexpr int value = 2; };
template <class T> struct PF<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PFC { static constexpr int value = 2; };
template <class T> struct PFC<T, typename EI<Cw<WrapC<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PFK { static constexpr int value = 2; };
template <class T> struct PFK<T, typename EI<CwK<WrapC<T>>, void>::type> { static constexpr int value = 1; };
template <class T> IC<int, PF<T>::value> fd(T);
template <class T> IC<int, PFC<T>::value> fdc(T);
template <class T> IC<int, PFK<T>::value> fdk(T);
";

/// Asserts what a `-v` run that was told to read a precompiled header, or a
/// module `m`, did with it: it restored the snapshot of the header; it
/// imported the declaration image of the module (`image`) or replayed its
/// source.
fn read_as_told(args: &[&str], stderr: &str, image: bool) {
    if args.contains(&"-include-pch") {
        assert!(stderr.contains("snapshot matches; restoring it"), "{args:?}:\n{stderr}");
    }
    if args.iter().any(|a| a.starts_with("-fmodule-file=m=")) {
        let imported = stderr.contains("imported 'm' from its declaration image");
        assert_eq!(imported, image, "{args:?}:\n{stderr}");
    }
}

/// A charge of a concept (its trait completes the class that a member names)
/// reaches the aliases that link the concept through a declaration image, as
/// in one unit: through a partial specialization, a default argument, another
/// concept, an abbreviated function template, and directly. The image carries
/// the regions of the templates, not the satisfactions, which the importer
/// forms: a module without the regions gives `?`. All the uses are in the
/// importer, as the image does not carry a selection that the interface
/// already made, so
/// `subst_child_charges_carry_through_pch_and_bmi` and
/// `holder_charges_warm_forms_carry_through_pch_and_bmi` replay their
/// modules.
#[test]
fn concept_charges_carry_through_a_declaration_image() {
    const DECLS: &str = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
struct D6 : Pick<noexcept(W<long>()), Meta, Other>::type {};
using Hold = D6;
template <class U> struct Wrap { using type = Hold; };
template <class U> concept Cw = __is_base_of(Meta, typename U::type);
constexpr int want = __is_base_of(Meta, Hold) ? 1 : 2;
template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T, int V = PS<T>::value> struct Df { static constexpr int value = V; };
template <class T> concept Cn = PS<T>::value == 1;
char f(Cw auto);
long f(...);
";
    let consumer = "\
template <class T> using AP = IC<int, PS<T>::value>;
template <class T> using AD = IC<int, Df<T>::value>;
template <class T> using AC = IC<int, Cn<T> ? 1 : 2>;
template <class T> using AW = IC<int, Cw<Wrap<T>> ? 1 : 2>;
template <class T> using AF = IC<int, sizeof(f(Wrap<T>())) == 1 ? 1 : 2>;
static_assert(AF<int>::value == want);
static_assert(AP<int>::value == want && AD<int>::value == want);
static_assert(AC<int>::value == want && AW<int>::value == want);
";
    let worlds = [
        ("int", DECLS.to_owned(), "0"),
        ("long", DECLS.replace("== sizeof(int)", "== sizeof(long)"), "0"),
        ("clean", DECLS.replace("__is_base_of(Meta, ty", "__is_class(ty"), "1"),
    ];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (world, decls, cert) in &worlds {
            assert!(world == &"int" || decls != DECLS, "{world}");
            // `want` is about the base: in `clean` the class is asked instead.
            let decls = match *world {
                "clean" => decls.replace("= __is_base_of(Meta, Hold) ? 1 : 2", "= 1"),
                _ => decls.clone(),
            };
            let dir = scratch(&format!("concept-charge-image-{world}{}", &compat[15..]));
            std::fs::write(dir.join("one.cpp"), format!("{decls}{consumer}")).unwrap();
            std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{decls}}}\n"))
                .unwrap();
            std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
            let run = |args: &[&str], image: bool| {
                let o = Command::new(kilnpp())
                    .args(args)
                    .current_dir(&dir)
                    .env("KILN_VERIFY_WRITTEN_REFS", "1")
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                let stderr = String::from_utf8_lossy(&o.stderr);
                assert!(o.status.success(), "{world} {args:?}:\n{stderr}");
                assert!(!stderr.contains("internal check failed"), "{world} {args:?}:\n{stderr}");
                read_as_told(args, &stderr, image);
                let mut lines = subst_child_lines(&String::from_utf8_lossy(&o.stdout));
                lines.retain(|l| l.starts_with("keys  key=alias:A"));
                lines
            };
            let flags = ["-std=c++20", "-fkiln-written-ref-keys", compat, "-v"];
            let dump = [&flags[..], &["-fsyntax-only", "-fkiln-dump-written-refs"]].concat();
            let one = run(&[&dump[..], &["one.cpp"]].concat(), false);
            for alias in ["AP", "AD", "AC", "AW", "AF"] {
                let head = format!("keys  key=alias:{alias}<int> rows=");
                let line = one.iter().find(|l| l.starts_with(&head));
                // The clause of the abbreviated template is not judged.
                let cert = if alias == "AF" { "0" } else { *cert };
                let found = line.is_some_and(|l| l.ends_with(&format!(" cert={cert}")));
                assert!(found, "{world} {compat} {alias}: {one:#?}");
            }
            let image = "-fkiln-bmi-image";
            let make = ["--precompile", "m.cppm", "-o", "m.pcm"];
            let _ = run(&[&flags[..], &[image], &make].concat(), true);
            let import = ["-fmodule-file=m=m.pcm", "import.cpp"];
            let through = run(&[&dump[..], &[image], &import].concat(), true);
            assert_eq!(through, one, "{world} {compat}: through the image");
            let replayed = run(&[&dump[..], &import].concat(), false);
            assert_eq!(replayed, one, "{world} {compat}: replayed");
        }
    }
}

/// spec/ast.md §18.14.11: an alias template that selects a partial
/// specialization whose closure is charged (its own account, or through
/// the concept-id it delegates to) delegates to that `PartialMatch` key, whether the selection happens in the consumer or was
/// already made in a PCH prefix or a module interface (a warm selection the
/// alias links): a consumer reaches the charge through the same delegation
/// as one file, and the clean twin stays complete. A partial specialization
/// selected by a successful deduction in the consumer (placed at the alias's
/// call row) is delegated to the same way.
///
/// `AP2C` and `AFC` are over-charged: the trait of `Cw` completes `Meta`,
/// which no template makes, but the rule for a trait in a constraint does not
/// look at the type that a member names. `AP2K` and `AFK` are the clean twins
/// of the same two forms: `__is_class` completes nothing.
#[test]
fn subst_child_charges_carry_through_pch_and_bmi() {
    let dir = scratch("subst-child-charges-carry");
    let shared = SUBST_CHILD_CARRY_SHARED;
    let consumer = "\
template <class T> using AA = IC<int, HA<T>::value>;
template <class T> using AW = IC<int, HW<T>::value>;
template <class T> using AAC = IC<int, HAC<T>::value>;
template <class T> using AP2 = IC<int, PX<T>::value>;
template <class T> using AW2 = IC<int, PXW<T>::value>;
template <class T> using AP2C = IC<int, PXC<T>::value>;
template <class T> using AP2K = IC<int, PXK<T>::value>;
static_assert(AA<long>::value == 1 && AW<long>::value == 1 && AAC<long>::value == 1);
static_assert(AP2<int>::value == 2 && AW2<int>::value == 2 && AP2C<int>::value == 1);
template <class T> using AF = IC<int, decltype(fd(T()))::value + 0>;
template <class T> using AFC = IC<int, decltype(fdc(T()))::value + 0>;
template <class T> using AFK = IC<int, decltype(fdk(T()))::value + 0>;
static_assert(AF<int>::value == 2 && AFC<int>::value == 1);
static_assert(AP2K<int>::value == 1 && AFK<int>::value == 1);
";
    std::fs::write(dir.join("one.cpp"), format!("{shared}{consumer}")).unwrap();
    std::fs::write(dir.join("h.h"), shared).unwrap();
    std::fs::write(dir.join("use.cpp"), consumer).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{shared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (code, stderr) = (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
        assert_eq!(code, 0, "{args:?}:\n{stderr}");
        assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
        read_as_told(args, &stderr, false);
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let std = "-std=c++20";
    let keys = "-fkiln-written-ref-keys";
    let dump = [std, keys, "-v", "-fsyntax-only", "-fkiln-dump-written-refs"];
    let one = subst_child_lines(&run(&[&dump[..], &["one.cpp"]].concat()));
    for want in [
        "keys  key=alias:AA<long> delegation=partial:HA<long, void>",
        "keys  key=alias:AW<long> delegation=partial:HW<long, void>",
        "keys  key=alias:AAC<long> rows=1 unaccounted=0",
        "keys  key=partial:HA<long, void> rows=3 unaccounted=1",
        "keys  key=partial:HW<long, void> rows=3 unaccounted=1",
        "keys  key=alias:AP2<int> delegation=partial:PX<int, void>",
        "keys  key=alias:AW2<int> delegation=partial:PXW<int, void>",
        "keys  key=alias:AP2C<int> rows=1 unaccounted=1",
        "keys  key=alias:AP2C<int> delegation=partial:PXC<int, void>",
        "keys  key=partial:PXC<int, void> delegation=sat:Cw<WrapC<int>>",
        "keys  key=partial:PFC<int, void> delegation=sat:Cw<WrapC<int>>",
        "keys  key=sat:Cw<WrapC<int>> rows=1 unaccounted=1",
        "keys  key=alias:AP2K<int> rows=1 unaccounted=0",
        "keys  key=alias:AF<int> delegation=partial:PF<int, void>",
        "keys  key=alias:AFC<int> rows=3 unaccounted=1",
        "keys  key=alias:AFC<int> delegation=partial:PFC<int, void>",
        "keys  key=alias:AFK<int> rows=3 unaccounted=0",
    ] {
        assert!(one.iter().any(|l| no_cert(l) == want), "{want}: {one:#?}");
    }
    for clean in ["AAC<long>", "AP2K<int>", "AFK<int>"] {
        let edge = format!("keys  key=alias:{clean} delegation=");
        assert!(!one.iter().any(|l| l.starts_with(&edge)), "{one:#?}");
    }
    let consumer_lines = |v: Vec<String>| -> Vec<String> {
        v.into_iter().filter(|l| l.starts_with("keys  key=alias:A")).collect()
    };
    let want = consumer_lines(one);
    let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch = subst_child_lines(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
    assert_eq!(consumer_lines(pch), want, "PCH consumer");
    let image = "-fkiln-bmi-image";
    let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let via_image =
        subst_child_lines(&run(
            &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
        ));
    assert_eq!(consumer_lines(via_image), want, "module consumer (replay, image asked for)");
    let via_replay =
        subst_child_lines(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
    assert_eq!(consumer_lines(via_replay), want, "module consumer (replay)");
}

/// The prefix of `wp5142_selection_facts_carry_through_pch_and_bmi`: an
/// explicit specialization whose argument list misses (`E1`: the selection
/// bit of `E1`), a specialization instantiated while the head bit of a
/// partial specialization was set (`E7<char, Meta>`: its selection mark), and
/// clean twins (`K1`, `K7`).
const WP5142_CARRY_SHARED: &str = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
struct MB { using type = Meta; };
struct OB { using type = Other; };
template <class T> struct SN : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
template <class X> struct E1 { static constexpr bool f() { return false; } };
template <> struct E1<SN<long>::type> { static constexpr bool f() { return true; } };
template <class A, class B> struct E7 { static constexpr bool f() { return false; } };
template <class U> struct E7<U, SN<long>::type> { static constexpr bool f() { return true; } };
constexpr int z7 = sizeof(E7<char, Meta>);
template <class A, class B> struct R1 {};
template <class U> struct R1<U, Meta> { static const int s; };
template <class U> struct R1<U, Other> { static const int s; };
template <class X> struct K1 { static constexpr bool f() { return true; } };
template <> struct K1<Other> { static constexpr bool f() { return true; } };
template <class A, class B> struct K7 { static constexpr bool f() { return true; } };
template <class U> struct K7<U, Other> { static constexpr bool f() { return true; } };
constexpr int k7z = sizeof(K7<char, Meta>);
";
/// The rest of that prefix, outside a module's export block: an out-of-line
/// member definition whose owner a missed argument chose (the selection bit
/// of `R1`).
const WP5142_CARRY_TAIL: &str = "\
template <class U> constexpr int R1<U, SN<long>::type>::s = 1;
";
/// Its consumer: members used without a completion request (`HN1`, `HN7`),
/// a completion (`HI1`), and the clean twins.
const WP5142_CARRY_CONSUMER: &str = "\
template <auto F> using HN1 = IC<bool, F()>;
using hn1 = HN1<&E1<Meta>::f>;
template <auto F> using HN7 = IC<bool, F()>;
using hn7 = HN7<&E7<char, Meta>::f>;
template <class T> concept CE = requires { typename IC<int, T::s>; };
template <class U> using HI1 = IC<bool, CE<R1<U, Meta>>>;
using hi1 = HI1<char>;
template <auto F> using HK1 = IC<bool, F()>;
using hk1 = HK1<&K1<Meta>::f>;
template <auto F> using HK7 = IC<bool, F()>;
using hk7 = HK7<&K7<char, Meta>::f>;
static_assert(hn1::value == {m} && hn7::value == {m} && hi1::value == {m});
static_assert(hk1::value && hk7::value);
";

/// WP-5142 (spec/ast.md §18.14.11, rule S): the selection bits of class
/// templates and the selection marks of their specializations live in
/// `TemplState::selection_miss`, which a PCH and a module (image and
/// replay) carry. A consumer that uses a member of such a class without a
/// completion request, or completes a class whose template's bit is set,
/// gives the accounts of one file in both worlds: charged; the clean twins
/// stay certified. Without the carry, `HN1`, `HN7` and `HI1` stay certified
/// in the world where `SN<long>::type` is `Other` (and `HN7` in both).
#[test]
fn wp5142_selection_facts_carry_through_pch_and_bmi() {
    for (size, m) in [("int", "false"), ("long", "true")] {
        let dir = scratch(&format!("wp5142-selection-carry-{size}"));
        let shared = WP5142_CARRY_SHARED
            .replace("sizeof(T) == sizeof(int)", &format!("sizeof(T) == sizeof({size})"));
        let consumer = WP5142_CARRY_CONSUMER.replace("{m}", m);
        let header = format!("{shared}{WP5142_CARRY_TAIL}");
        std::fs::write(dir.join("one.cpp"), format!("{header}{consumer}")).unwrap();
        std::fs::write(dir.join("h.h"), &header).unwrap();
        std::fs::write(dir.join("use.cpp"), &consumer).unwrap();
        std::fs::write(
            dir.join("m.cppm"),
            format!("export module m;\nexport {{\n{shared}}}\n{WP5142_CARRY_TAIL}"),
        )
        .unwrap();
        std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
        let run = |args: &[&str]| {
            let o = Command::new(kilnpp())
                .args(args)
                .current_dir(&dir)
                .env("KILN_VERIFY_WRITTEN_REFS", "1")
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let (code, stderr) =
                (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
            assert_eq!(code, 0, "{args:?}:\n{stderr}");
            assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
            String::from_utf8_lossy(&o.stdout).into_owned()
        };
        let std = "-std=c++20";
        let keys = "-fkiln-written-ref-keys";
        let dump = [std, keys, "-fsyntax-only", "-fkiln-dump-written-refs"];
        let one = wp5142_accounts(&run(&[&dump[..], &["one.cpp"]].concat()));
        for k in ["HN1<(bool (*)())&E1<Meta>::f()>", "HN7<(bool (*)())&E7<char, Meta>::f()>"] {
            let a = one.get(k).map(String::as_str).unwrap_or_default();
            assert_eq!(a, "1 unaccounted=1 cert=0", "{k} sizeof({size}): {one:?}");
        }
        assert_eq!(
            one.get("HI1<char>").map(String::as_str),
            Some("0 unaccounted=0 cert=0"),
            "sizeof({size}): {one:?}"
        );
        for k in ["HK1<(bool (*)())&K1<Meta>::f()>", "HK7<(bool (*)())&K7<char, Meta>::f()>"] {
            let a = one.get(k).map(String::as_str).unwrap_or_default();
            assert_eq!(a, "1 unaccounted=0 cert=1", "{k} sizeof({size}): {one:?}");
        }
        let include = wp5142_accounts(&run(&[&dump[..], &["-include", "h.h", "use.cpp"]].concat()));
        assert_eq!(include, one, "-include sizeof({size})");
        let _ = run(&[std, keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch =
            wp5142_accounts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
        assert_eq!(pch, one, "PCH consumer sizeof({size})");
        let image = "-fkiln-bmi-image";
        let _ = run(&[std, keys, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
        let via_image =
            wp5142_accounts(&run(
                &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
            ));
        assert_eq!(via_image, one, "module consumer (image) sizeof({size})");
        let via_replay =
            wp5142_accounts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
        assert_eq!(via_replay, one, "module consumer (replay) sizeof({size})");
    }
}

/// The accounts of the consumer keys (`alias:H*`) of a dump, certified
/// verdict included, by label with the location dropped.
fn wp5142_accounts(dump: &str) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for l in dump.lines() {
        let Some(rest) = l.strip_prefix("keys  key=alias:H") else { continue };
        let Some((head, account)) = rest.split_once(" rows=") else { continue };
        let Some(at) = head.find('@') else { continue };
        let Some(args) = head[at..].find('<').map(|i| at + i) else { continue };
        let _ = out.insert(format!("H{}{}", &head[..at], &head[args..]), account.to_owned());
    }
    out
}

/// The declarations of [`holder_charges_warm_forms_carry_through_pch_and_bmi`]
/// (a header or a module interface): the prelude of
/// `tests/conformance/written_refs/holder-charges-*.cpp` and one producer
/// per warm form.
const HOLDER_WARM_DECLS: &str = "\
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct Other {};
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
struct D6 : Pick<noexcept(W<long>()), Meta, Other>::type {};
struct D6C : Pick<__is_same(long, long), Meta, Other>::type {};
using Hold = D6;
template <class U> struct Wrap { using type = Hold; };
template <class U> concept Cw = __is_base_of(Meta, typename U::type);
constexpr int want = __is_base_of(Meta, Hold) ? 1 : 2;
template <class T, class Tag, class = void> struct PS { static constexpr int value = 2; };
template <class T, class Tag> struct PS<T, Tag, typename EI<Cw<Wrap<T>>, void>::type> {
  static constexpr int value = 1;
};
struct hw_fn;
template <class T> IC<int, PS<T, hw_fn>::value> hw_fn_f(T);
struct hw_g;
template <class T> IC<int, PS<T, hw_g>::value> hw_g_f(T);
template <class T> auto hw_g_g(T t) -> decltype(hw_g_f(t));
struct hw_class;
template <class T> struct hw_class_B { using type = IC<int, PS<T, hw_class>::value>; };
struct hw_alias;
template <class T> using hw_alias_I = IC<int, PS<T, hw_alias>::value>;
struct hw_sat;
template <class T> concept hw_sat_C = PS<T, hw_sat>::value == 1;
struct hw_partial;
struct hw_default;
template <class T, int V = PS<T, hw_default>::value> struct hw_default_D {
  static constexpr int value = V;
};
struct hw_memfn;
template <class T> struct hw_memfn_B { static auto get() -> IC<int, PS<T, hw_memfn>::value>; };
struct hw_var;
template <class T> IC<int, PS<T, hw_var>::value> hw_var_v;
struct hw_chain_f;
template <class T> IC<int, PS<T, hw_chain_f>::value> hw_chain_f_f(T);
template <class T> auto hw_chain_f_g(T t) -> decltype(hw_chain_f_f(t));
template <class T> auto hw_chain_f_h(T t) -> decltype(hw_chain_f_g(t));
struct hw_chain_h;
template <class T> IC<int, PS<T, hw_chain_h>::value> hw_chain_h_f(T);
template <class T> auto hw_chain_h_g(T t) -> decltype(hw_chain_h_f(t));
template <class T> auto hw_chain_h_h(T t) -> decltype(hw_chain_h_g(t));
";

/// The producers' first uses, made in the header or the module interface.
const HOLDER_WARM_USES: &str = "\
static_assert(decltype(hw_fn_f(0))::value > 0);
static_assert(decltype(hw_g_g(0))::value > 0);
static_assert(hw_class_B<int>::type::value > 0);
static_assert(hw_alias_I<int>::value > 0);
static_assert(hw_sat_C<int> || !hw_sat_C<int>);
static_assert(PS<int, hw_partial>::value > 0);
static_assert(hw_default_D<int>::value > 0);
static_assert(decltype(hw_memfn_B<int>::get())::value > 0);
static_assert(decltype(hw_var_v<int>)::value > 0);
static_assert(decltype(hw_chain_f_f(0))::value > 0);
static_assert(decltype(hw_chain_h_h(0))::value > 0);
";

/// The consumers, one key per warm form.
const HOLDER_WARM_CONSUMER: &str = "\
template <class T> using hw_fn_A = IC<int, decltype(hw_fn_f(T()))::value + 0>;
template <class T> using hw_g_A = IC<int, decltype(hw_g_g(T()))::value + 0>;
template <class T> using hw_class_A = IC<int, hw_class_B<T>::type::value + 0>;
template <class T> using hw_alias_A = IC<int, hw_alias_I<T>::value + 0>;
template <class T> using hw_sat_A = IC<int, hw_sat_C<T> ? 1 : 2>;
template <class T> using hw_partial_A = IC<int, PS<T, hw_partial>::value + 0>;
template <class T> using hw_default_A = IC<int, hw_default_D<T>::value + 0>;
template <class T> using hw_memfn_A = IC<int, decltype(hw_memfn_B<T>::get())::value + 0>;
template <class T> using hw_var_A = IC<int, decltype(hw_var_v<T>)::value + 0>;
template <class T> using hw_chain_f_A = IC<int, decltype(hw_chain_f_h(T()))::value + 0>;
template <class T> using hw_chain_h_A = IC<int, decltype(hw_chain_h_h(T()))::value + 0>;
static_assert(hw_fn_A<int>::value == want && hw_g_A<int>::value == want);
static_assert(hw_class_A<int>::value == want && hw_alias_A<int>::value == want);
static_assert(hw_sat_A<int>::value == want && hw_partial_A<int>::value == want);
static_assert(hw_default_A<int>::value == want && hw_memfn_A<int>::value == want);
static_assert(hw_var_A<int>::value == want && hw_chain_f_A<int>::value == want);
static_assert(hw_chain_h_A<int>::value == want);
";

/// spec/ast.md §18.14.11 (WP-5107, a charge follows its holder): eleven
/// warm forms whose producer is formed in a PCH prefix or a module
/// interface (a function specialization, an outer callee, a class, an
/// alias, a satisfaction, a partial selection, a default argument, a member
/// function, a variable, and the two ends of a three-level call chain). The
/// consumer in the importing unit finds each in a memo and reads the
/// carried bit: every consumer key is charged in both size twins and
/// certified in the clean twin, at compat 19 and 22, the same verdict as
/// one whole unit, through a PCH and a module replay, with and without
/// `-fkiln-bmi-image`: no image carries this module, as it holds made
/// selections (`concept_charges_carry_through_a_declaration_image` has the
/// forms that an image carries).
///
/// `plain` is charged too: the trait of `Cw` completes `D6C`, whose base a
/// template chooses, and another specialization of `Pick` flips the answer
/// (`holder_charges_*` in `crates/kiln_parse/tests/written_refs.rs` run that
/// twin). In `clean` the trait completes nothing.
#[test]
fn holder_charges_warm_forms_carry_through_pch_and_bmi() {
    let twins = [
        ("int", HOLDER_WARM_DECLS.to_owned()),
        (
            "long",
            HOLDER_WARM_DECLS.replace("sizeof(T) == sizeof(int)", "sizeof(T) == sizeof(long)"),
        ),
        ("plain", HOLDER_WARM_DECLS.replace("using Hold = D6;", "using Hold = D6C;")),
        (
            "clean",
            HOLDER_WARM_DECLS
                .replace("using Hold = D6;", "using Hold = D6C;")
                .replace("Cw = __is_base_of(Meta, ", "Cw = __is_class("),
        ),
    ];
    let verdicts = |dump: &str| -> Vec<String> {
        let mut v: Vec<String> = dump
            .lines()
            .filter_map(|l| l.strip_prefix("keys  key="))
            .filter(|l| l.contains(" rows=") && l.contains(" cert="))
            .filter(|l| l.split_once(':').is_some_and(|(_, r)| r.starts_with("hw_")))
            .filter(|l| l.split_once('@').is_some_and(|(h, _)| h.ends_with("_A")))
            .map(|l| {
                let (head, rest) = l.split_once('@').unwrap();
                let args = &rest[rest.find('<').unwrap()..=rest.find('>').unwrap()];
                let cert = l.rsplit_once(" cert=").unwrap().1;
                format!("{head}{args} cert={cert}")
            })
            .collect();
        v.sort();
        v
    };
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (world, decls) in &twins {
            assert!(world == &"int" || decls != HOLDER_WARM_DECLS, "{world}");
            let dir = scratch(&format!("holder-warm-{world}{}", &compat[15..]));
            let header = format!("{decls}{HOLDER_WARM_USES}");
            std::fs::write(dir.join("one.cpp"), format!("{header}{HOLDER_WARM_CONSUMER}")).unwrap();
            std::fs::write(dir.join("h.h"), &header).unwrap();
            std::fs::write(dir.join("use.cpp"), HOLDER_WARM_CONSUMER).unwrap();
            std::fs::write(
                dir.join("m.cppm"),
                format!("export module m;\nexport {{\n{decls}}}\n{HOLDER_WARM_USES}"),
            )
            .unwrap();
            std::fs::write(dir.join("import.cpp"), format!("import m;\n{HOLDER_WARM_CONSUMER}"))
                .unwrap();
            let run = |args: &[&str]| {
                let o = Command::new(kilnpp())
                    .args(args)
                    .current_dir(&dir)
                    .env("KILN_VERIFY_WRITTEN_REFS", "1")
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                let (code, stderr) =
                    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
                assert_eq!(code, 0, "{world} {args:?}:\n{stderr}");
                assert!(!stderr.contains("internal check failed"), "{world} {args:?}:\n{stderr}");
                read_as_told(args, &stderr, false);
                String::from_utf8_lossy(&o.stdout).into_owned()
            };
            let std = "-std=c++20";
            let keys = "-fkiln-written-ref-keys";
            let dump = [std, keys, compat, "-v", "-fsyntax-only", "-fkiln-dump-written-refs"];
            let one = verdicts(&run(&[&dump[..], &["one.cpp"]].concat()));
            let cert = if *world == "clean" { "1" } else { "0" };
            assert_eq!(one.len(), 11, "{world} {compat}: {one:#?}");
            for line in &one {
                assert!(line.ends_with(&format!(" cert={cert}")), "{world} {compat}: {one:#?}");
            }
            let _ = run(&[std, keys, compat, "-x", "c++-header", "h.h", "-o", "h.pch"]);
            let pch = verdicts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
            assert_eq!(pch, one, "{world} {compat}: PCH consumer");
            let image = "-fkiln-bmi-image";
            let _ = run(&[std, keys, compat, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
            let via_image =
                verdicts(&run(
                    &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
                ));
            assert_eq!(
                via_image, one,
                "{world} {compat}: module consumer (replay, image asked for)"
            );
            let via_replay =
                verdicts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
            assert_eq!(via_replay, one, "{world} {compat}: module consumer (replay)");
        }
    }
}

/// Producer declarations for `late_charges_settle_through_pch_and_bmi`: a
/// function template specialization whose declared return type makes a
/// failed deduction (`lc_g<lc::Tag>`, reduced from real code) and a
/// variable whose initializer makes one (`lc_v`).
const LATE_DECLS: &str = "\
template <class T, T V> struct IC { static constexpr T value = V; };
namespace lc { struct Tag {}; }
template <class T> auto lc_probe(T t) -> decltype(lc_first(t), 0);
long lc_probe(...);
template <class T> auto lc_g(T t) -> decltype(lc_probe(t));
template <class T> constexpr auto lc_p(T t) -> decltype(lc_first(t), 0) { return 0; }
constexpr long lc_p(...) { return 1; }
constexpr long lc_v = lc_p(lc::Tag{});
";

/// Forms `lc_g<lc::Tag>` (a module's non-exported use).
const LATE_USES: &str = "static_assert(sizeof(lc_g(lc::Tag{})) == sizeof(long));\n";

/// The consumer: two readers before the late charges, the declaration
/// that makes them (both calls now pass the step their first attempts
/// failed at), and two readers after.
const LATE_CONSUMER: &str = "\
template <class T> using lc_A1 = IC<int, sizeof(decltype(lc_g(T{})))>;
template <class T> using lc_B1 = IC<long, lc_v + 0 * sizeof(T)>;
using lc_a1 = lc_A1<lc::Tag>;
using lc_b1 = lc_B1<char>;
namespace lc { int lc_first(Tag); }
int lc_after = lc_probe(lc::Tag{});
long lc_after_v = lc_p(lc::Tag{});
template <class T> using lc_A2 = IC<int, sizeof(decltype(lc_g(T{})))>;
template <class T> using lc_B2 = IC<long, lc_v + 0 * sizeof(T)>;
using lc_a2 = lc_A2<lc::Tag>;
using lc_b2 = lc_B2<char>;
";

/// spec/ast.md §18.14.11 (WP-5121, a late charge stays pending until the
/// end of the unit): the producer's bits are published clear but pending
/// on a certified `Deduction` key, in a PCH prefix or a module interface.
/// The importing unit marks both keys `diverged`; the consumers that read
/// the carried bits, before the late charges and after them, are charged at
/// its end of unit, and certified in the clean twin (no `lc_first`), at
/// compat 19 and 22, the same verdict as one whole unit, through a PCH, a
/// module image and a module replay.
#[test]
fn late_charges_settle_through_pch_and_bmi() {
    let twins = [
        ("charged", LATE_CONSUMER.to_owned()),
        ("clean", LATE_CONSUMER.replace("namespace lc { int lc_first(Tag); }\n", "")),
    ];
    let verdicts = |dump: &str| -> Vec<String> {
        let mut v: Vec<String> = dump
            .lines()
            .filter_map(|l| l.strip_prefix("keys  key=alias:lc_"))
            .filter(|l| l.contains(" rows=") && l.contains(" cert="))
            .map(|l| {
                let (head, rest) = l.split_once('@').unwrap();
                let args = &rest[rest.find('<').unwrap()..=rest.find('>').unwrap()];
                let cert = l.rsplit_once(" cert=").unwrap().1;
                format!("{head}{args} cert={cert}")
            })
            .collect();
        v.sort();
        v
    };
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (world, consumer) in &twins {
            assert!(world == &"charged" || consumer != LATE_CONSUMER, "{world}");
            let dir = scratch(&format!("late-charges-{world}{}", &compat[15..]));
            let header = format!("{LATE_DECLS}{LATE_USES}");
            std::fs::write(dir.join("one.cpp"), format!("{header}{consumer}")).unwrap();
            std::fs::write(dir.join("h.h"), &header).unwrap();
            std::fs::write(dir.join("use.cpp"), consumer).unwrap();
            std::fs::write(
                dir.join("m.cppm"),
                format!("export module m;\nexport {{\n{LATE_DECLS}}}\n{LATE_USES}"),
            )
            .unwrap();
            std::fs::write(dir.join("import.cpp"), format!("import m;\n{consumer}")).unwrap();
            let run = |args: &[&str]| {
                let o = Command::new(kilnpp())
                    .args(args)
                    .current_dir(&dir)
                    .env("KILN_VERIFY_WRITTEN_REFS", "1")
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                let (code, stderr) =
                    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
                assert_eq!(code, 0, "{world} {args:?}:\n{stderr}");
                assert!(!stderr.contains("internal check failed"), "{world} {args:?}:\n{stderr}");
                String::from_utf8_lossy(&o.stdout).into_owned()
            };
            let std = "-std=c++20";
            let keys = "-fkiln-written-ref-keys";
            let dump = [std, keys, compat, "-fsyntax-only", "-fkiln-dump-written-refs"];
            let one = verdicts(&run(&[&dump[..], &["one.cpp"]].concat()));
            let cert = if *world == "clean" { "1" } else { "0" };
            assert_eq!(one.len(), 4, "{world} {compat}: {one:#?}");
            for line in &one {
                assert!(line.ends_with(&format!(" cert={cert}")), "{world} {compat}: {one:#?}");
            }
            let _ = run(&[std, keys, compat, "-x", "c++-header", "h.h", "-o", "h.pch"]);
            let pch = verdicts(&run(&[&dump[..], &["-include-pch", "h.pch", "use.cpp"]].concat()));
            assert_eq!(pch, one, "{world} {compat}: PCH consumer");
            let image = "-fkiln-bmi-image";
            let _ = run(&[std, keys, compat, image, "--precompile", "m.cppm", "-o", "m.pcm"]);
            let via_image =
                verdicts(&run(
                    &[&dump[..], &[image, "-fmodule-file=m=m.pcm", "import.cpp"]].concat()
                ));
            assert_eq!(via_image, one, "{world} {compat}: module consumer (image)");
            let via_replay =
                verdicts(&run(&[&dump[..], &["-fmodule-file=m=m.pcm", "import.cpp"]].concat()));
            assert_eq!(via_replay, one, "{world} {compat}: module consumer (replay)");
        }
    }
}

/// WP-5197 (spec/ast.md §18.14.13, spec/pch.md, spec/modules.md): dependent
/// alias template specializations carry their full canonical converted
/// argument tuple and leading written count (`TypeContext::alias_converted_info`)
/// across both PCH snapshots and BMI declaration images, at compat 19 and 22,
/// matching the exact `DefaultArg` key identities in the restored/imported AST.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "end-to-end direct, PCH snapshot, and BMI image carry check"
)]
fn dependent_alias_converted_carries_through_pch_and_bmi() {
    use kiln_ast::Ast;
    use kiln_ast::RawId;
    use kiln_ast::consts::Scalar;
    use kiln_ast::decl::DeclKind;
    use kiln_ast::ids::{DeclId, QualType, TypeId};
    use kiln_ast::types::{ArgView, Nns, TypeView};
    use kiln_ast::written_refs::SubstKind;

    const PCH_DECLS: &str = "\
// reduced from downstream code
template<class T> T &&value();
template<unsigned long N, class T> struct Alt;
template<> struct Alt<0, int> { using type = double; };
template<unsigned long N, class T> using alt_t = typename Alt<N, T>::type;
template<class F, class... A> struct Result { using type = decltype(value<F>()(value<A>()...)); };
template<class F, class... A> using result_t = typename Result<F, A...>::type;
template<class T> T as(T);
template<unsigned long N, class V, class A = decltype(as(value<V>())), class T = alt_t<N, A>>
using get_t = T;
constexpr int first = 0;
template<class F, class... Vs> using visit_t = result_t<F, get_t<first, Vs>...>;
template<class F, class... Vs> visit_t<F, Vs...> visit(F, Vs...);
template<class V> using u3 = get_t<first, V, int>;
template<unsigned long M, class V> using w = get_t<M, V>;
";

    // Declaration images do not carry dependent `decltype(...)` in a template
    // parameter default (see `spelling_mod.cppm`), so the BMI mirror exercises
    // the same dependent alias chain with `Wrap<V>` as parameter 2's default,
    // plus a dependent-NTTP alias (`get_dep_t<M, V>`) whose converted args
    // carry an `ArgView::Profile` alongside materialized defaults.
    const BMI_DECLS: &str = "\
// reduced from downstream code
template<unsigned long N, class T> struct Alt;
template<unsigned long N, class T> using alt_t = typename Alt<N, T>::type;
template<class F, class... A> struct Result { using type = F; };
template<class F, class... A> using result_t = typename Result<F, A...>::type;
template<class T> struct Wrap {};
template<unsigned long N, class V, class A = Wrap<V>, class T = alt_t<N, A>>
using get_t = T;
template<unsigned long N, class V, class A = Wrap<V>, class T = A*>
using get_dep_t = T;
constexpr int first = 0;
template<class F, class... Vs> using visit_t = result_t<F, get_t<first, Vs>...>;
template<class F, class... Vs> visit_t<F, Vs...> visit(F, Vs...);
template<class V> using u3 = get_t<first, V, V*>;
template<unsigned long M, class V> using w = get_dep_t<M, V>;
";

    fn find_decl(ast: &Ast, name: &str, kind: DeclKind) -> DeclId {
        ast.decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == kind
                    && ast.decls.get(d).name().as_ident().map(|s| s.as_str(ast.symbols()))
                        == Some(name)
            })
            .unwrap_or_else(|| panic!("missing {kind:?} `{name}`"))
    }

    fn collect_specs(ast: &Ast, root: QualType, target: DeclId) -> Vec<TypeId> {
        let target = ast.first(target);
        let mut stack = vec![root];
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        while let Some(cur) = stack.pop() {
            let ty = cur.ty();
            if !seen.insert(ty) {
                continue;
            }
            match ast.types.view(ty) {
                TypeView::TemplateSpecialization { name, args, underlying, alias } => {
                    if alias && ast.types.template_decl(name).map(|d| ast.first(d)) == Some(target)
                    {
                        out.push(ty);
                    }
                    for &a in ast.types.args(args) {
                        if let ArgView::Type(t) = a.view() {
                            stack.push(t);
                        } else if let ArgView::Pack(l) = a.view() {
                            for &e in ast.types.args(l) {
                                if let ArgView::Type(t) = e.view() {
                                    stack.push(t);
                                }
                            }
                        }
                    }
                    if let Some(u) = underlying {
                        stack.push(u);
                    }
                }
                TypeView::DependentName { nns, .. } => {
                    if let Nns::Type { ty, .. } = ast.types.nns_view(nns) {
                        stack.push(ty);
                    }
                }
                TypeView::PackExpansion { pattern: inner, .. }
                | TypeView::Elaborated { named: inner, .. }
                | TypeView::Pointer(inner)
                | TypeView::LValueRef(inner)
                | TypeView::RValueRef(inner)
                | TypeView::Paren(inner)
                | TypeView::Typedef { underlying: inner, .. }
                | TypeView::Using { underlying: inner, .. } => stack.push(inner),
                _ => {}
            }
        }
        out
    }

    #[allow(
        clippy::too_many_lines,
        reason = "verifies pattern, KeySpelling.root, explicit-3rd, and dependent-NTTP sites"
    )]
    fn verify_ast(ast: &Ast, label: &str) {
        let get_t = ast.first(find_decl(ast, "get_t", DeclKind::TypeAliasTemplate));
        let params: Vec<DeclId> = ast
            .lists
            .iter::<DeclId>(
                ast.templates.param_list(ast.template_info(get_t).unwrap().params).params,
            )
            .collect();
        let param_t = params[3];

        // 1. 11-line reduction: BOTH pattern and KeySpelling.root get_t<first, Vs>.
        let visit_t = ast.first(find_decl(ast, "visit_t", DeclKind::TypeAliasTemplate));
        let visit_rhs = ast
            .decls
            .typedef(ast.template_info(visit_t).unwrap().pattern.unwrap())
            .unwrap()
            .underlying;
        let pat_specs = collect_specs(ast, visit_rhs, get_t);
        assert!(!pat_specs.is_empty(), "{label}: missing pattern get_t");
        let (visit_key_id, _) = ast
            .written_refs
            .subst_keys()
            .find(|(_, k)| k.kind == SubstKind::Alias && ast.first(k.template) == visit_t)
            .unwrap_or_else(|| panic!("{label}: missing visit_t Alias key"));
        let root_ty = ast
            .written_refs
            .subst_spelling(visit_key_id)
            .and_then(|sp| sp.root)
            .unwrap_or_else(|| panic!("{label}: missing visit_t KeySpelling.root"));
        let root_specs = collect_specs(ast, root_ty, get_t);
        assert!(!root_specs.is_empty(), "{label}: missing KeySpelling.root get_t");

        for (site, spec_ty) in [("pattern", pat_specs[0]), ("root", root_specs[0])] {
            let info = ast
                .types
                .alias_converted_info(spec_ty)
                .unwrap_or_else(|| panic!("{label} {site}: missing alias_converted_info"));
            let conv = ast.types.args(info.args);
            assert_eq!((info.written, conv.len()), (2, 4), "{label} {site}");
            assert!(
                matches!(
                    conv[0].view(),
                    ArgView::Value { value, .. }
                        if matches!(ast.consts.scalar(value), Some(Scalar::Int { bits, .. }) if bits.to_u128() == Some(0))
                ),
                "{label} {site}: slot 0 must be converted 0UL"
            );
            assert!(!info.is_defaulted(0, conv[0]));
            assert!(!info.is_defaulted(1, conv[1]));
            assert!(info.is_defaulted(2, conv[2]));
            assert!(info.is_defaulted(3, conv[3]));
            let prefix3 = ast
                .types
                .find_arg_list(&conv[..3])
                .unwrap_or_else(|| panic!("{label} {site}: prefix3 not interned"));
            assert!(
                ast.written_refs
                    .subst_key_of(SubstKind::DefaultArg, get_t, prefix3, param_t.raw())
                    .is_some(),
                "{label} {site}: DefaultArg key lookup failed"
            );
        }

        // 2. Explicit 3rd arg: written == 3, only slot 3 defaulted.
        let u3 = ast.first(find_decl(ast, "u3", DeclKind::TypeAliasTemplate));
        let u3_rhs =
            ast.decls.typedef(ast.template_info(u3).unwrap().pattern.unwrap()).unwrap().underlying;
        let u3_specs = collect_specs(ast, u3_rhs, get_t);
        let u3_info = ast.types.alias_converted_info(u3_specs[0]).expect("u3 info");
        let u3_conv = ast.types.args(u3_info.args);
        assert_eq!((u3_info.written, u3_conv.len()), (3, 4), "{label} u3");
        assert!(!u3_info.is_defaulted(2, u3_conv[2]));
        assert!(u3_info.is_defaulted(3, u3_conv[3]));
        let u3_prefix3 = ast.types.find_arg_list(&u3_conv[..3]).expect("u3 prefix3");
        assert!(
            ast.written_refs
                .subst_key_of(SubstKind::DefaultArg, get_t, u3_prefix3, param_t.raw())
                .is_some(),
            "{label} u3: DefaultArg key lookup failed"
        );

        // 3. Dependent NTTP written arg: profile preserved + defaults materialized.
        let dep_tmpl = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::TypeAliasTemplate
                    && ast.decls.get(d).name().as_ident().map(|s| s.as_str(ast.symbols()))
                        == Some("get_dep_t")
            })
            .map_or(get_t, |d| ast.first(d));
        let dep_params: Vec<DeclId> = ast
            .lists
            .iter::<DeclId>(
                ast.templates.param_list(ast.template_info(dep_tmpl).unwrap().params).params,
            )
            .collect();
        let w = ast.first(find_decl(ast, "w", DeclKind::TypeAliasTemplate));
        let w_rhs =
            ast.decls.typedef(ast.template_info(w).unwrap().pattern.unwrap()).unwrap().underlying;
        let w_specs = collect_specs(ast, w_rhs, dep_tmpl);
        let w_info = ast.types.alias_converted_info(w_specs[0]).expect("w info");
        let w_conv = ast.types.args(w_info.args);
        assert_eq!((w_info.written, w_conv.len()), (2, 4), "{label} w");
        assert!(matches!(w_conv[0].view(), ArgView::Profile(_)), "{label} w: slot 0 profile");
        assert!(w_info.is_defaulted(2, w_conv[2]));
        assert!(w_info.is_defaulted(3, w_conv[3]));
        if dep_tmpl == get_t {
            let w_prefix3 = ast.types.find_arg_list(&w_conv[..3]).expect("w prefix3");
            assert!(
                ast.written_refs
                    .subst_key_of(SubstKind::DefaultArg, dep_tmpl, w_prefix3, dep_params[3].raw())
                    .is_some(),
                "{label} w: DefaultArg key lookup failed"
            );
        }
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let dir = scratch(&format!("alias-converted-carry{}", &compat[15..]));
        std::fs::write(dir.join("h.h"), PCH_DECLS).unwrap();
        std::fs::write(dir.join("use.cpp"), "int anchor = 0;\n").unwrap();
        std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{BMI_DECLS}}}\n"))
            .unwrap();
        std::fs::write(dir.join("import.cpp"), "import m;\nint anchor = 0;\n").unwrap();

        let keys = "-fkiln-written-ref-keys";
        let image = "-fkiln-bmi-image";

        // Build PCH and BMI image.
        let mk_pch =
            kiln(&dir, &["-std=c++20", keys, compat, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        assert_eq!(mk_pch.code, 0, "{compat} mk_pch:\n{}", mk_pch.stderr);
        let mk_bmi = kiln(
            &dir,
            &["-std=c++20", keys, compat, image, "--precompile", "m.cppm", "-o", "m.pcm"],
        );
        assert_eq!(mk_bmi.code, 0, "{compat} mk_bmi:\n{}", mk_bmi.stderr);

        // Verify PCH snapshot restored (not replayed) and dump matches textual include.
        let pch_v = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-dump-written-ref-spellings",
                compat,
                "-fsyntax-only",
                "-v",
                "-include-pch",
                "h.pch",
                "use.cpp",
            ],
        );
        assert_eq!(pch_v.code, 0, "{compat} pch_v:\n{}", pch_v.stderr);
        assert!(
            pch_v.stderr.contains("snapshot matches; restoring it"),
            "{compat} pch_v must restore snapshot:\n{}",
            pch_v.stderr
        );
        let inc_v = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-dump-written-ref-spellings",
                compat,
                "-fsyntax-only",
                "-include",
                "h.h",
                "use.cpp",
            ],
        );
        assert_eq!(inc_v.code, 0, "{compat} inc_v:\n{}", inc_v.stderr);
        assert_eq!(pch_v.stdout, inc_v.stdout, "{compat} PCH dump must match -include");

        let bmi_v = kiln(
            &dir,
            &[
                "-std=c++20",
                keys,
                compat,
                image,
                "-fsyntax-only",
                "-v",
                "-fmodule-file=m=m.pcm",
                "import.cpp",
            ],
        );
        assert_eq!(bmi_v.code, 0, "{compat} bmi_v:\n{}", bmi_v.stderr);
        assert!(
            bmi_v.stderr.contains("imported 'm' from its declaration image"),
            "{compat} bmi_v must import from declaration image:\n{}",
            bmi_v.stderr
        );

        let check_front_end = |label: &str, args: Vec<String>, check_snap: bool| {
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = true;
            let report = run_front_end("kiln++", &args, opts, |fe| {
                verify_ast(fe.ast, label);
                if check_snap {
                    let bytes = kiln_snap::to_bytes(fe.ast);
                    let mut wr_w = kiln_snap::Writer::new();
                    fe.ast.put_written_refs(&mut wr_w);
                    let wr_bytes = wr_w.into_bytes();
                    let mut restored: Ast =
                        kiln_snap::from_bytes(&bytes).expect("AST snapshot round-trip");
                    let mut wr_r = kiln_snap::Reader::new(&wr_bytes);
                    restored
                        .get_written_refs(&mut wr_r, (true, true), 1)
                        .expect("written_refs snapshot round-trip");
                    verify_ast(&restored, &format!("{label} snap"));
                }
            })
            .unwrap_or_else(|e| panic!("{label}: {e:?}"));
            assert_eq!(report.errors, 0, "{label}: {report:?}");
        };

        // 1. Direct TU + full Ast snapshot round-trip (PCH storage format).
        check_front_end(
            &format!("{compat} direct"),
            vec![
                "-std=c++20".into(),
                compat.into(),
                "-fsyntax-only".into(),
                dir.join("h.h").to_string_lossy().into_owned(),
            ],
            true,
        );

        // 2. BMI declaration image consumer.
        check_front_end(
            &format!("{compat} bmi"),
            vec![
                "-std=c++20".into(),
                compat.into(),
                image.into(),
                "-fsyntax-only".into(),
                format!("-fmodule-file=m={}", dir.join("m.pcm").display()),
                dir.join("import.cpp").to_string_lossy().into_owned(),
            ],
            false,
        );
    }
}

/// WP-5013 (`spec/ast.md` §18.14.12, §18.15.2): `TokenLessRole::SelectedCtor`
/// rows and their attempt links (mem-init, pack-expanded base mem-init,
/// direct-init, direct-list-init, functional cast, `new T(x)`, default-init,
/// value-init, and fail-closed `__is_constructible`) round-trip identically
/// through both PCH snapshots and BMI declaration images under
/// `KILN_VERIFY_WRITTEN_REFS=1`, at both compat 19 and compat 22, and emit
/// zero `selected-ctor` rows when `-fkiln-written-ref-keys` is off.
#[test]
#[allow(clippy::too_many_lines, reason = "tests both PCH and BMI round-trips at compat 19 and 22")]
fn wp5013_selected_ctor_pch_and_bmi_carry() {
    let dir = scratch("wp5013-selected-ctor-carry");
    let header_body = "\
struct Tag {};
struct NoMatch {};

struct M {
  M() = default;
  M(int);
  M(const M&);
  M(M&&);
  template <class T, class = typename T::nope> M(T&&);
};

struct N {
  N() = default;
  N(int);
  N(const N&);
  N(N&&);
  template <class T, class = typename T::nope> N(T&&);
};

struct Def {
  template <class T = int, class = typename T::nope> Def();
  template <class T = int> Def(int = 0);
};

struct TmplCtor {
  TmplCtor(const TmplCtor&);
  TmplCtor(TmplCtor&&);
  template <class T, class = typename T::nope> TmplCtor(T&&);
  template <class T> TmplCtor(const T&);
};

struct Plain {
  Plain(int);
};

template <class T> struct Box {
  T v;
  Box() : v(7) {}
};

template <class T> struct Holder {
  T v;
  template <class U> explicit Holder(U&& u) : v(static_cast<U&&>(u)) {}
};

template <class... Bs> struct Multi : Bs... {
  Multi() : Bs(1)... {}
};

template <class T> void mk() {
  T a(42);
  T b{43};
  (void)T(44);
  delete new T(45);
  (void)a;
  (void)b;
}

template <class T> void mk_default() {
  T d;
  (void)T();
  delete new T;
  (void)d;
}

struct DirectMem {
  TmplCtor tc;
  DirectMem(Tag t) : tc(t) {}
};

inline M g_m;
inline Tag g_t;
inline Box<M> g_bm;
inline Holder<M> g_hm(g_m);
inline Multi<M, N> g_multi;
inline TmplCtor g_tc(g_t);
inline DirectMem g_dm(g_t);
inline Def g_def;
inline Plain g_plain(1);
inline constexpr bool no_match_ok = !__is_constructible(M, NoMatch);
";
    let consumer = "\
void use_after(Tag t, M& m_ref) {
  Box<N> bn;
  mk<M>();
  mk<N>();
  mk_default<Def>();
  TmplCtor tc2(t);
  (void)m_ref;
  (void)bn;
  (void)tc2;
  (void)no_match_ok;
}
";
    std::fs::write(dir.join("sc.h"), header_body).unwrap();
    std::fs::write(dir.join("sc_use.cpp"), consumer).unwrap();
    std::fs::write(
        dir.join("sc_mod.cppm"),
        format!("export module sc_mod;\nexport {{\n{header_body}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("sc_import.cpp"), format!("import sc_mod;\n{consumer}")).unwrap();

    let run_verified = |args: &[&str]| -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(&dir)
            .env("KILN_SNAP_TIMING", "1")
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
            stderr,
        }
    };

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let pch_file = if compat.ends_with("19") { "sc19.pch" } else { "sc22.pch" };
        let built = run_verified(&[
            "-std=c++20",
            compat,
            "-fkiln-written-ref-keys",
            "-x",
            "c++-header",
            "sc.h",
            "-o",
            pch_file,
        ]);
        assert_eq!(built.code, 0, "PCH build ({compat}):\n{}", built.stderr);

        let via_pch = run_verified(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-v",
            "-include-pch",
            pch_file,
            "sc_use.cpp",
        ]);
        assert_eq!(via_pch.code, 0, "PCH consume ({compat}):\n{}", via_pch.stderr);
        assert!(
            via_pch.stderr.contains("snapshot matches; restoring it"),
            "PCH did not restore ({compat}):\n{}",
            via_pch.stderr
        );

        let via_text = run_verified(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "sc.h",
            "sc_use.cpp",
        ]);
        assert_eq!(via_text.code, 0, "textual include ({compat}):\n{}", via_text.stderr);
        assert_eq!(via_pch.stdout, via_text.stdout, "PCH vs textual dump mismatch ({compat})");
        assert!(
            via_pch.stdout.contains("place=tokenless:selected-ctor@")
                && via_pch.stdout.contains("selected-ctor -> M::M@")
                && via_pch.stdout.contains("selected-ctor -> N::N@")
                && via_pch.stdout.contains("selected-ctor -> Def::Def<int>@")
                && via_pch.stdout.contains("selected-ctor -> TmplCtor::TmplCtor<Tag>@")
                && via_pch.stdout.contains("place=unplaced reason=unrecorded-selection"),
            "missing expected selected-ctor / fail-closed lines ({compat}):\n{}",
            via_pch.stdout
        );
        assert!(
            !via_pch.stdout.contains("selected-ctor -> Plain::"),
            "attempt-free Plain emitted selected-ctor ({compat}):\n{}",
            via_pch.stdout
        );

        // Keys-off parity: zero selected-ctor rows, and stripping keys/selected-ctor
        // from keys-on dump matches keys-off dump.
        let keys_off = run_verified(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-dump-written-refs",
            "-include",
            "sc.h",
            "sc_use.cpp",
        ]);
        assert_eq!(keys_off.code, 0, "keys-off ({compat}):\n{}", keys_off.stderr);
        assert!(
            !keys_off.stdout.contains("selected-ctor "),
            "keys-off must emit 0 selected-ctor rows ({compat}):\n{}",
            keys_off.stdout
        );
        compare_keys_dump(&keys_off.stdout, &via_text.stdout)
            .unwrap_or_else(|e| panic!("compare_keys_dump failed ({compat}): {e}"));
    }

    // BMI declaration-image vs textual module replay parity (both compat 19 & 22).
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let pcm_file = if compat.ends_with("19") { "sc_mod19.pcm" } else { "sc_mod22.pcm" };
        let built = run_verified(&[
            "-std=c++20",
            compat,
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "sc_mod.cppm",
            "-o",
            pcm_file,
        ]);
        assert_eq!(built.code, 0, "BMI build ({compat}):\n{}", built.stderr);

        let via_image = run_verified(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-fkiln-bmi-image",
            "-v",
            &format!("-fmodule-file=sc_mod={pcm_file}"),
            "sc_import.cpp",
        ]);
        assert_eq!(via_image.code, 0, "BMI image consume ({compat}):\n{}", via_image.stderr);
        assert!(
            via_image.stderr.contains("imported 'sc_mod' from its declaration image"),
            "BMI did not load image ({compat}):\n{}",
            via_image.stderr
        );

        let via_replay = run_verified(&[
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            &format!("-fmodule-file=sc_mod={pcm_file}"),
            "sc_import.cpp",
        ]);
        assert_eq!(via_replay.code, 0, "BMI replay ({compat}):\n{}", via_replay.stderr);
        assert_eq!(
            via_image.stdout, via_replay.stdout,
            "BMI image vs module replay dump mismatch ({compat})"
        );
        assert!(
            via_image.stdout.contains("place=tokenless:selected-ctor@")
                && via_image.stdout.contains("selected-ctor -> M::M@")
                && via_image.stdout.contains("selected-ctor -> N::N@")
                && via_image.stdout.contains("selected-ctor -> Def::Def<int>@")
                && via_image.stdout.contains("selected-ctor -> TmplCtor::TmplCtor<Tag>@")
                && via_image.stdout.contains("place=unplaced reason=unrecorded-selection"),
            "missing expected selected-ctor / fail-closed lines in BMI ({compat}):\n{}",
            via_image.stdout
        );
    }
}

const WP5123_ALIAS_DECLS: &str = r"template <class T, T V> struct IC { static constexpr T value = V; };
template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, decltype(void(T()))> { static constexpr int value = 1; };
template <class T> using A2 =
    IC<int, decltype([](auto u) -> decltype([](auto v) -> IC<int, PS<decltype(v)>::value> { return {}; }(u)) { return {}; }(T()))::value + 0>;
template <class T> using A3 =
    IC<int, decltype([](auto u) -> decltype([](auto v) -> decltype([](auto w) -> IC<int, PS<decltype(w)>::value> { return {}; }(v)) { return {}; }(u)) { return {}; }(T()))::value + 0>;
template <class T> struct Outer {
    static constexpr auto lam = [](auto u) -> decltype([](auto v) -> IC<int, PS<decltype(v)>::value> { return {}; }(u)) { return {}; };
};
inline constexpr auto prebuilt_outer = Outer<int>::lam;
";
const WP5123_ALIAS_CONSUMER: &str = r"static_assert(A2<int>::value == 1);
static_assert(A3<short>::value == 1);
static_assert(decltype(prebuilt_outer(1L))::value == 1);
";

const WP5123_IMG_DECLS: &str = r"template <class T> struct PS { using type = T; };
template <class T> struct PS<T*> { using type = T; };
struct S {};
template <class T> struct Ret : PS<T> { using type = S; };
template <class T> typename Ret<T>::type operator+(S, T) { return {}; }
template <class... Ts> S fold_u(Ts... xs) { return (xs + ...); }
template <class... Ts> S fold_b(Ts... xs) { return (S{} + ... + xs); }
template <class T> auto make_nested2() {
    return [](auto u) {
        return [](auto v) {
            return PS<decltype(v)>{};
        }(u);
    }(T());
}
template <class T> auto make_nested3() {
    return [](auto u) {
        return [](auto v) {
            return [](auto w) {
                return PS<decltype(w)>{};
            }(v);
        }(u);
    }(T());
}
";
const WP5123_IMG_CONSUMER: &str = r"S fu = fold_u(S{}, (int*)nullptr);
S fb = fold_b((long*)nullptr, (short*)nullptr);
auto n2 = make_nested2<char*>();
auto n3 = make_nested3<double*>();
";

/// WP-5123 (spec/ast.md §18.14.12, spec/modules.md `IMAGE_VERSION` 210):
/// `PatternNode::Oper` heads (`pattern_heads`, carried on `NodeRec::Oper` in
/// BMI declaration images and in PCH snapshots) survive across PCH, C++20
/// module declaration images, and module replay for:
/// - 2-level and 3-level nested generic lambdas in alias templates and function
///   templates (including a pre-instantiated outer template carrying a
///   still-dependent rebuilt inner generic lambda call),
/// - unary and binary fold expressions whose operator tokens differ from the
///   fold's `(` location.
///
/// Checked at compat 19 and 22 under `KILN_VERIFY_WRITTEN_REFS=1`.
#[test]
fn wp5123_oper_pattern_heads_carry_through_pch_and_bmi() {
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let dir = scratch(&format!("wp5123-carry{}", &compat[15..]));
        std::fs::write(
            dir.join("alias_one.cpp"),
            format!("{WP5123_ALIAS_DECLS}{WP5123_ALIAS_CONSUMER}"),
        )
        .unwrap();
        std::fs::write(dir.join("alias.h"), WP5123_ALIAS_DECLS).unwrap();
        std::fs::write(dir.join("alias_use.cpp"), WP5123_ALIAS_CONSUMER).unwrap();
        std::fs::write(
            dir.join("m_alias.cppm"),
            format!("export module m_alias;\nexport {{\n{WP5123_ALIAS_DECLS}}}\n"),
        )
        .unwrap();
        std::fs::write(
            dir.join("alias_import.cpp"),
            format!("import m_alias;\n{WP5123_ALIAS_CONSUMER}"),
        )
        .unwrap();

        std::fs::write(dir.join("img_one.cpp"), format!("{WP5123_IMG_DECLS}{WP5123_IMG_CONSUMER}"))
            .unwrap();
        std::fs::write(dir.join("img.h"), WP5123_IMG_DECLS).unwrap();
        std::fs::write(dir.join("img_use.cpp"), WP5123_IMG_CONSUMER).unwrap();
        std::fs::write(
            dir.join("m_img.cppm"),
            format!("export module m_img;\nexport {{\n{WP5123_IMG_DECLS}}}\n"),
        )
        .unwrap();
        std::fs::write(dir.join("img_import.cpp"), format!("import m_img;\n{WP5123_IMG_CONSUMER}"))
            .unwrap();

        let run = |args: &[&str]| {
            let o = Command::new(kilnpp())
                .args(args)
                .current_dir(&dir)
                .env("KILN_VERIFY_WRITTEN_REFS", "1")
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let (code, stderr) =
                (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
            assert_eq!(code, 0, "{compat} {args:?}:\n{stderr}");
            assert!(!stderr.contains("internal check failed"), "{compat} {args:?}:\n{stderr}");
            assert!(!stderr.contains("misheaded link"), "{compat} {args:?}:\n{stderr}");
            (String::from_utf8_lossy(&o.stdout).into_owned(), stderr.into_owned())
        };

        let std = "-std=c++20";
        let keys = "-fkiln-written-ref-keys";
        let dump = [std, keys, compat, "-fsyntax-only", "-fkiln-dump-written-refs"];
        let image = "-fkiln-bmi-image";

        // Part 1: alias-template nested lambdas through textual, PCH, and BMI replay.
        let (one, _) = run(&[&dump[..], &["alias_one.cpp"]].concat());
        assert!(one.contains("alias:A2@") && one.contains("cert=1"), "{compat} one:\n{one}");
        assert!(one.contains("alias:A3@") && one.contains("cert=1"), "{compat} one:\n{one}");

        let _ = run(&[std, keys, compat, "-x", "c++-header", "alias.h", "-o", "alias.pch"]);
        let (pch, _) = run(&[&dump[..], &["-include-pch", "alias.pch", "alias_use.cpp"]].concat());
        assert!(pch.contains("alias:A2@") && pch.contains("cert=1"), "{compat} pch:\n{pch}");
        assert!(pch.contains("alias:A3@") && pch.contains("cert=1"), "{compat} pch:\n{pch}");

        let _ = run(&[std, keys, compat, "--precompile", "m_alias.cppm", "-o", "m_alias.pcm"]);
        let (replay, _) =
            run(&[&dump[..], &["-fmodule-file=m_alias=m_alias.pcm", "alias_import.cpp"]].concat());
        assert!(replay.contains("alias:A2@") && replay.contains("cert=1"), "{compat}:\n{replay}");

        // Part 2: declaration-image module carrying `NodeRec::Oper::head`.
        let (img_one, _) = run(&[&dump[..], &["img_one.cpp"]].concat());
        assert!(!img_one.contains("place=unplaced\n"), "{compat} img_one:\n{img_one}");

        let _ = run(&[std, keys, compat, "-x", "c++-header", "img.h", "-o", "img.pch"]);
        let (img_pch, _) = run(&[&dump[..], &["-include-pch", "img.pch", "img_use.cpp"]].concat());
        assert!(!img_pch.contains("place=unplaced\n"), "{compat} img_pch:\n{img_pch}");

        let (_, pre_err) =
            run(&[std, keys, compat, image, "-v", "--precompile", "m_img.cppm", "-o", "m_img.pcm"]);
        assert!(
            pre_err.contains("with a declaration image of"),
            "{compat} expected declaration image for m_img:\n{pre_err}"
        );
        let (via_image, img_err) =
            run(&[&dump[..], &["-v", image, "-fmodule-file=m_img=m_img.pcm", "img_import.cpp"]]
                .concat());
        assert!(
            img_err.contains("imported 'm_img' from its declaration image"),
            "{compat} expected declaration image import:\n{img_err}"
        );
        assert!(!via_image.contains("place=unplaced\n"), "{compat} via_image:\n{via_image}");
        assert!(
            via_image.contains("partial:PS@") && via_image.contains("place=spec:operator@"),
            "{compat} expected fold/lambda PartialMatch placed at Spec operator row:\n{via_image}"
        );
    }
}

const WP5211_ALIAS_DECLS: &str = r"template <class T, T V> struct IC { static constexpr T value = V; };
template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, decltype(void(T()))> { static constexpr int value = 1; };
template <class T> using N2_d1 = IC<int, [](auto x) {
    return noexcept([](auto v) noexcept(PS<decltype(v)>::value == 1) {}(x)) ? 1 : 2;
}(T())>;
template <class T> using N2_ng = IC<int, [](T x) {
    return noexcept([](auto v) noexcept(PS<decltype(v)>::value == 1) {}(x)) ? 1 : 2;
}(T())>;
template <class T> using N2_d2 = IC<int, [](auto a) {
    return [](auto b) {
        return noexcept([](auto v) noexcept(PS<decltype(v)>::value == 1) {}(b)) ? 1 : 2;
    }(a);
}(T())>;
template <class T> using N2_d3 = IC<int, [](auto a) {
    return [](auto b) {
        return [](auto c) {
            return noexcept([](auto v) noexcept(PS<decltype(v)>::value == 1) {}(c)) ? 1 : 2;
        }(b);
    }(a);
}(T())>;
template <class T> using N2_var = IC<int, [](auto x) {
    auto f = [](auto v) noexcept(PS<decltype(v)>::value == 1) {};
    return noexcept(f(x)) ? 1 : 2;
}(T())>;
template <class T> using NF = IC<int, noexcept([](auto v) noexcept(PS<decltype(v)>::value == 1) {}(T())) ? 1 : 2>;
";
const WP5211_ALIAS_CONSUMER: &str = r"static_assert(N2_d1<int>::value == 1);
static_assert(N2_ng<short>::value == 1);
static_assert(N2_d2<long>::value == 1);
static_assert(N2_d3<unsigned>::value == 1);
static_assert(N2_var<char>::value == 1);
static_assert(NF<long long>::value == 1);
";

const WP5211_FN_DECLS: &str = r"template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, decltype(void(T()))> { static constexpr int value = 1; };
template <class T> constexpr int fn_d1(T t) {
    return [](auto x) {
        return noexcept([](auto v) noexcept(PS<decltype(v)>::value == 1) {}(x)) ? 1 : 2;
    }(t);
}
template <class T> constexpr int fn_ng(T t) {
    return [](T x) {
        return noexcept([](auto v) noexcept(PS<decltype(v)>::value == 1) {}(x)) ? 1 : 2;
    }(t);
}
template <class T> constexpr int fn_d2(T t) {
    return [](auto a) {
        return [](auto b) {
            return noexcept([](auto v) noexcept(PS<decltype(v)>::value == 1) {}(b)) ? 1 : 2;
        }(a);
    }(t);
}
template <class T> constexpr int fn_d3(T t) {
    return [](auto a) {
        return [](auto b) {
            return [](auto c) {
                return noexcept([](auto v) noexcept(PS<decltype(v)>::value == 1) {}(c)) ? 1 : 2;
            }(b);
        }(a);
    }(t);
}
template <class T> constexpr int fn_var(T t) {
    return [](auto x) {
        auto f = [](auto v) noexcept(PS<decltype(v)>::value == 1) {};
        return noexcept(f(x)) ? 1 : 2;
    }(t);
}
";
const WP5211_FN_CONSUMER: &str = r"static_assert(fn_d1(0) == 1);
static_assert(fn_ng(short(0)) == 1);
static_assert(fn_d2(0L) == 1);
static_assert(fn_d3(0U) == 1);
static_assert(fn_var('a') == 1);
";

const WP5211_IMG_DECLS: &str = r"template <class T> struct PS { constexpr explicit operator bool() const { return false; } };
template <class T> struct PS<T*> { constexpr explicit operator bool() const { return true; } };
template <class T> constexpr int img_d1(T t) {
    return [](auto x) {
        return noexcept([](auto v) noexcept(bool(PS<decltype(v)>{})) {}(x)) ? 1 : 2;
    }(t);
}
template <class T> constexpr int img_ng(T t) {
    return [](T x) {
        return noexcept([](auto v) noexcept(bool(PS<decltype(v)>{})) {}(x)) ? 1 : 2;
    }(t);
}
template <class T> constexpr int img_d2(T t) {
    return [](auto a) {
        return [](auto b) {
            return noexcept([](auto v) noexcept(bool(PS<decltype(v)>{})) {}(b)) ? 1 : 2;
        }(a);
    }(t);
}
template <class T> constexpr int img_d3(T t) {
    return [](auto a) {
        return [](auto b) {
            return [](auto c) {
                return noexcept([](auto v) noexcept(bool(PS<decltype(v)>{})) {}(c)) ? 1 : 2;
            }(b);
        }(a);
    }(t);
}
template <class T> constexpr int img_var(T t) {
    return [](auto x) {
        auto f = [](auto v) noexcept(bool(PS<decltype(v)>{})) {};
        return noexcept(f(x)) ? 1 : 2;
    }(t);
}
";
const WP5211_IMG_CONSUMER: &str = r"static_assert(img_d1((int*)nullptr) == 1);
static_assert(img_ng((short*)nullptr) == 1);
static_assert(img_d2((long*)nullptr) == 1);
static_assert(img_d3((unsigned*)nullptr) == 1);
static_assert(img_var((char*)nullptr) == 1);
";

fn check_wp5211_carry_out(compat: &str, label: &str, out: &str, keys: &[&str], expect_nf: bool) {
    assert!(!out.contains("place=unplaced\n"), "{compat} {label}:\n{out}");
    for key in keys {
        let suffix = format!("<{key}> ");
        let matches_key = |l: &str| l.starts_with("keys  key=partial:PS@") && l.contains(&suffix);
        assert!(
            out.lines().any(|l| matches_key(l) && l.contains("place=spec:operator@")),
            "{compat} {label} missing Spec operator place for {key}:\n{out}"
        );
        assert!(
            !out.lines().any(|l| matches_key(l) && l.contains("reason=unrecorded-selection")),
            "{compat} {label} unexpected unrecorded-selection for {key}:\n{out}"
        );
    }
    if expect_nf {
        let nf_key =
            |l: &str| l.starts_with("keys  key=partial:PS@") && l.contains("<long long, void> ");
        assert!(
            out.lines().any(|l| nf_key(l) && l.contains("place=spec-entry:nns@"))
                && out.lines().any(|l| {
                    nf_key(l) && l.contains("place=unplaced reason=unrecorded-selection")
                }),
            "{compat} {label} missing by-design SpecEntry/unrecorded-selection for NF:\n{out}"
        );
    }
}

/// WP-5211 (spec/ast.md §18.14.12): body-nested generic lambdas with their own
/// dependent `noexcept`-specifiers (depth 1–3, generic and non-generic outer
/// lambdas, direct and local-variable calls, plus flat `NF`) round-trip
/// through PCH snapshots, C++20 module replay, and C++20 module declaration
/// images with zero misheaded links under `KILN_VERIFY_WRITTEN_REFS=1` at
/// compat 19 and 22.
#[test]
fn wp5211_body_nested_lambda_noexcept_carry_through_pch_and_bmi() {
    const VOID_KEYS: [&str; 5] =
        ["int, void", "short, void", "long, void", "unsigned int, void", "char, void"];
    const PTR_KEYS: [&str; 5] = ["int *", "short *", "long *", "unsigned int *", "char *"];

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let dir = scratch(&format!("wp5211-carry{}", &compat[15..]));
        for (name, body) in [
            ("alias_one.cpp", format!("{WP5211_ALIAS_DECLS}{WP5211_ALIAS_CONSUMER}")),
            ("alias.h", WP5211_ALIAS_DECLS.to_owned()),
            ("alias_use.cpp", WP5211_ALIAS_CONSUMER.to_owned()),
            (
                "m_alias.cppm",
                format!("export module m_alias;\nexport {{\n{WP5211_ALIAS_DECLS}}}\n"),
            ),
            ("alias_import.cpp", format!("import m_alias;\n{WP5211_ALIAS_CONSUMER}")),
            ("fn_one.cpp", format!("{WP5211_FN_DECLS}{WP5211_FN_CONSUMER}")),
            ("fn.h", WP5211_FN_DECLS.to_owned()),
            ("fn_use.cpp", WP5211_FN_CONSUMER.to_owned()),
            ("m_fn.cppm", format!("export module m_fn;\nexport {{\n{WP5211_FN_DECLS}}}\n")),
            ("fn_import.cpp", format!("import m_fn;\n{WP5211_FN_CONSUMER}")),
            ("img_one.cpp", format!("{WP5211_IMG_DECLS}{WP5211_IMG_CONSUMER}")),
            ("img.h", WP5211_IMG_DECLS.to_owned()),
            ("img_use.cpp", WP5211_IMG_CONSUMER.to_owned()),
            ("m_img.cppm", format!("export module m_img;\nexport {{\n{WP5211_IMG_DECLS}}}\n")),
            ("img_import.cpp", format!("import m_img;\n{WP5211_IMG_CONSUMER}")),
        ] {
            std::fs::write(dir.join(name), body).unwrap();
        }

        let run = |args: &[&str]| {
            let o = Command::new(kilnpp())
                .args(args)
                .current_dir(&dir)
                .env("KILN_VERIFY_WRITTEN_REFS", "1")
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let (code, stderr) =
                (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr));
            assert_eq!(code, 0, "{compat} {args:?}:\n{stderr}");
            assert!(!stderr.contains("internal check failed"), "{compat} {args:?}:\n{stderr}");
            assert!(!stderr.contains("misheaded link"), "{compat} {args:?}:\n{stderr}");
            (String::from_utf8_lossy(&o.stdout).into_owned(), stderr.into_owned())
        };

        let std = "-std=c++20";
        let keys = "-fkiln-written-ref-keys";
        let dump = [std, keys, compat, "-fsyntax-only", "-fkiln-dump-written-refs"];
        let image = "-fkiln-bmi-image";

        // Part 1: alias templates (body-nested + flat NF) through textual, PCH, and BMI replay.
        let (one, _) = run(&[&dump[..], &["alias_one.cpp"]].concat());
        check_wp5211_carry_out(compat, "alias_one", &one, &VOID_KEYS, true);
        let _ = run(&[std, keys, compat, "-x", "c++-header", "alias.h", "-o", "alias.pch"]);
        let (pch, _) = run(&[&dump[..], &["-include-pch", "alias.pch", "alias_use.cpp"]].concat());
        check_wp5211_carry_out(compat, "alias_pch", &pch, &VOID_KEYS, true);
        let _ = run(&[std, keys, compat, "--precompile", "m_alias.cppm", "-o", "m_alias.pcm"]);
        let (replay, _) =
            run(&[&dump[..], &["-fmodule-file=m_alias=m_alias.pcm", "alias_import.cpp"]].concat());
        check_wp5211_carry_out(compat, "alias_replay", &replay, &VOID_KEYS, true);

        // Part 2: function templates (member-access noexcept) through textual, PCH, and BMI replay.
        let (fn_one, _) = run(&[&dump[..], &["fn_one.cpp"]].concat());
        check_wp5211_carry_out(compat, "fn_one", &fn_one, &VOID_KEYS, false);
        let _ = run(&[std, keys, compat, "-x", "c++-header", "fn.h", "-o", "fn.pch"]);
        let (fn_pch, _) = run(&[&dump[..], &["-include-pch", "fn.pch", "fn_use.cpp"]].concat());
        check_wp5211_carry_out(compat, "fn_pch", &fn_pch, &VOID_KEYS, false);
        let _ = run(&[std, keys, compat, "--precompile", "m_fn.cppm", "-o", "m_fn.pcm"]);
        let (fn_replay, _) =
            run(&[&dump[..], &["-fmodule-file=m_fn=m_fn.pcm", "fn_import.cpp"]].concat());
        check_wp5211_carry_out(compat, "fn_replay", &fn_replay, &VOID_KEYS, false);

        // Part 3: function templates (sizeof noexcept) through textual, PCH, and BMI declaration image.
        let (img_one, _) = run(&[&dump[..], &["img_one.cpp"]].concat());
        check_wp5211_carry_out(compat, "img_one", &img_one, &PTR_KEYS, false);
        let _ = run(&[std, keys, compat, "-x", "c++-header", "img.h", "-o", "img.pch"]);
        let (img_pch, _) = run(&[&dump[..], &["-include-pch", "img.pch", "img_use.cpp"]].concat());
        check_wp5211_carry_out(compat, "img_pch", &img_pch, &PTR_KEYS, false);
        let (_, pre_err) =
            run(&[std, keys, compat, image, "-v", "--precompile", "m_img.cppm", "-o", "m_img.pcm"]);
        assert!(
            pre_err.contains("with a declaration image of"),
            "{compat} expected declaration image for m_img:\n{pre_err}"
        );
        let (via_image, img_err) =
            run(&[&dump[..], &["-v", image, "-fmodule-file=m_img=m_img.pcm", "img_import.cpp"]]
                .concat());
        assert!(
            img_err.contains("imported 'm_img' from its declaration image"),
            "{compat} expected declaration image import:\n{img_err}"
        );
        check_wp5211_carry_out(compat, "img_image", &via_image, &PTR_KEYS, false);
    }
}

/// WP-5232 (spec/ast.md §18.14.12): deduction-input provenance round-trips
/// deterministically through PCH snapshots (`FORMAT_VERSION` 335) and C++20
/// module declaration images (`IMAGE_VERSION` 214) at compat 19 & 22 under
/// `KILN_VERIFY_WRITTEN_REFS=1`:
/// - PCH preserves every operand `ExprId`, `TokenLess` place, `complete` flag,
///   and negative case byte-identically across direct parse and two snapshot
///   restores.
/// - BMI preserves full operand `ExprId`s and `complete == true` for carried
///   inline bodies, and fails closed (`complete == false`, `Other`, no
///   dangling `ExprId`s) for uncarried non-inline bodies.
fn assert_wp5232_pch_provenance(ast: &kiln_ast::Ast) {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::written_refs::{DeductionParamKind, SelectionPlace, SubstKind, SubstOutcome};

    let ident_name = |d| ast.decls.get(d).name().as_ident().map_or("", |s| s.as_str(ast.symbols()));
    // Check repro failed Deduction key for `operator<<`.
    let (kid, _) = ast
        .written_refs
        .subst_keys()
        .find(|(_, k)| k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Failed)
        .expect("failed operator<< Deduction key");
    let places = ast.subst_attempt_places(kid);
    assert_eq!(places.len(), 1);
    let inp = ast.subst_deduction_input_at_key(places[0], kid).unwrap();
    assert!(inp.complete);
    let params = ast.subst_deduction_input_params(inp);
    assert_eq!(params.len(), 2);
    assert_eq!(params[0].kind, DeductionParamKind::Deduced);
    let t_op = ast.subst_deduction_param_operands(&params[0])[0];
    assert_eq!(ast.exprs.get(t_op).kind(), ExprKind::DeclRefExpr);
    assert_eq!(ident_name(ast.exprs.decl(t_op)), "s");
    assert_eq!(params[1].kind, DeductionParamKind::Deduced);
    let u_op = ast.subst_deduction_param_operands(&params[1])[0];
    assert_eq!(ast.exprs.get(u_op).kind(), ExprKind::StringLiteral);
    assert_eq!(ast.strings.bytes(ast.exprs.string_lit(u_op)), b"legacy::run() failed");

    // Check `pair_fn(a, b)` two-operand deduction.
    let (pw, _) = ast
        .written_refs
        .iter()
        .find(|(_, r)| r.entity.is_some_and(|e| ident_name(e) == "pair_fn"))
        .expect("pair_fn written ref");
    let pin = ast
        .subst_deduction_inputs_at(SelectionPlace::Written(pw))
        .iter()
        .map(|&id| ast.subst_deduction_input(id))
        .find(|d| ident_name(d.template) == "pair_fn")
        .unwrap();
    assert!(pin.complete);
    let p_ops = ast.subst_deduction_param_operands(&ast.subst_deduction_input_params(pin)[0]);
    assert_eq!(p_ops.len(), 2);
    assert_eq!(ident_name(ast.exprs.decl(p_ops[0])), "a");
    assert_eq!(ident_name(ast.exprs.decl(p_ops[1])), "b");

    // Check TokenLess converting-constructor deduction (`take_conv(a)`).
    let tl_in = ast
        .subst_deduction_inputs()
        .map(|(_, d)| d)
        .find(|d| matches!(d.place, SelectionPlace::TokenLess(_)))
        .expect("TokenLess converting-ctor deduction input");
    assert!(tl_in.complete);
    let tl_params = ast.subst_deduction_input_params(tl_in);
    assert_eq!(tl_params.len(), 1);
    assert_eq!(tl_params[0].kind, DeductionParamKind::Deduced);
    let conv_operand = ast.subst_deduction_param_operands(&tl_params[0])[0];
    assert_eq!(ast.exprs.get(conv_operand).kind(), ExprKind::DeclRefExpr);
    assert_eq!(ident_name(ast.exprs.decl(conv_operand)), "a");

    // Check negatives: `with_default` and `pack_fn`.
    let (dw, _) = ast
        .written_refs
        .iter()
        .find(|(_, r)| r.entity.is_some_and(|e| ident_name(e) == "with_default"))
        .expect("with_default written ref");
    let din =
        ast.subst_deduction_input(ast.subst_deduction_inputs_at(SelectionPlace::Written(dw))[0]);
    assert!(!din.complete);
    assert_eq!(ast.subst_deduction_input_params(din)[1].kind, DeductionParamKind::Default);

    let (kw, _) = ast
        .written_refs
        .iter()
        .find(|(_, r)| r.entity.is_some_and(|e| ident_name(e) == "pack_fn"))
        .expect("pack_fn written ref");
    let kin =
        ast.subst_deduction_input(ast.subst_deduction_inputs_at(SelectionPlace::Written(kw))[0]);
    assert!(!kin.complete);
    assert_eq!(ast.subst_deduction_input_params(kin)[0].kind, DeductionParamKind::Pack);
}

fn assert_wp5232_bmi_provenance(ast: &kiln_ast::Ast, compat: &str) {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::written_refs::{DeductionParamKind, SelectionPlace, SubstKind, SubstOutcome};

    let ident_name = |d| ast.decls.get(d).name().as_ident().map_or("", |s| s.as_str(ast.symbols()));
    let (kid, _) = ast
        .written_refs
        .subst_keys()
        .find(|(_, k)| k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Failed)
        .expect("imported failed operator<< key");
    let key_inputs: Vec<_> = ast
        .subst_deduction_inputs_for_key(kid)
        .iter()
        .map(|&id| ast.subst_deduction_input(id))
        .collect();
    assert_eq!(
        key_inputs.len(),
        2,
        "{compat}: expected both inline (carried) and non-inline (uncarried) places"
    );
    let carried = key_inputs
        .iter()
        .copied()
        .find(|d| d.complete)
        .expect("carried inline_check provenance must remain complete=true");
    let cparams = ast.subst_deduction_input_params(carried);
    assert_eq!(cparams[0].kind, DeductionParamKind::Deduced);
    assert_eq!(cparams[1].kind, DeductionParamKind::Deduced);
    let cstr = ast.subst_deduction_param_operands(&cparams[1])[0];
    assert_eq!(ast.exprs.get(cstr).kind(), ExprKind::StringLiteral);
    assert_eq!(ast.strings.bytes(ast.exprs.string_lit(cstr)), b"legacy::run() failed");

    let uncarried = key_inputs
        .iter()
        .copied()
        .find(|d| !d.complete)
        .expect("uncarried noninline_check provenance must fail closed complete=false");
    let uparams = ast.subst_deduction_input_params(uncarried);
    assert_eq!(uparams[0].kind, DeductionParamKind::Other);
    assert_eq!(uparams[1].kind, DeductionParamKind::Other);
    assert!(ast.subst_deduction_param_operands(&uparams[0]).is_empty());
    assert!(ast.subst_deduction_param_operands(&uparams[1]).is_empty());

    // Carried inline `pair_fn(a, b)` retains BOTH operands [a, b] with complete=true.
    let (pw, _) = ast
        .written_refs
        .iter()
        .find(|(_, r)| r.entity.is_some_and(|e| ident_name(e) == "pair_fn"))
        .expect("imported pair_fn written ref");
    let pin =
        ast.subst_deduction_input(ast.subst_deduction_inputs_at(SelectionPlace::Written(pw))[0]);
    assert!(pin.complete);
    let p_ops = ast.subst_deduction_param_operands(&ast.subst_deduction_input_params(pin)[0]);
    assert_eq!(p_ops.len(), 2);
    assert_eq!(ident_name(ast.exprs.decl(p_ops[0])), "a");
    assert_eq!(ident_name(ast.exprs.decl(p_ops[1])), "b");
}

fn run_wp5232_cli(dir: &Path, compat: &str, args: &[&str]) -> (String, String) {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code().unwrap_or(-1), 0, "{compat} {args:?}:\n{stderr}");
    assert!(!stderr.contains("internal check failed"), "{compat} {args:?}:\n{stderr}");
    (stdout, stderr)
}

fn assert_wp5232_pch_dump(compat: &str, dump: &str) {
    assert!(!dump.is_empty(), "{compat}: deduction-inputs dump must be non-empty");
    assert!(
        dump.lines().any(|l| {
            l.contains("place=written:operator@")
                && l.contains("template=operator<<@")
                && l.contains("complete=1")
                && l.contains("DeclRefExpr(s)@")
                && l.contains("StringLiteral(\"legacy::run() failed\")@")
        }),
        "{compat}: missing operator<< provenance line:\n{dump}"
    );
    assert!(
        dump.lines().any(|l| {
            l.contains("template=pair_fn@")
                && l.contains("complete=1")
                && l.contains("DeclRefExpr(a)@")
                && l.contains("DeclRefExpr(b)@")
        }),
        "{compat}: missing pair_fn two-operand line:\n{dump}"
    );
    assert!(
        dump.lines().any(|l| {
            l.contains("place=tokenless:converting-ctor@")
                && l.contains("complete=1")
                && l.contains("DeclRefExpr(a)@")
        }),
        "{compat}: missing TokenLess converting-ctor line:\n{dump}"
    );
    assert!(
        dump.lines().any(|l| {
            l.contains("template=with_default@")
                && l.contains("complete=0")
                && l.contains("default]")
        }),
        "{compat}: missing with_default negative line:\n{dump}"
    );
    assert!(
        dump.lines().any(|l| {
            l.contains("template=pack_fn@") && l.contains("complete=0") && l.contains("pack(")
        }),
        "{compat}: missing pack_fn negative line:\n{dump}"
    );
}

#[test]
fn wp5232_deduction_input_provenance_carry_through_pch() {
    let hdr = "\
namespace legacy { int run(); }
struct Base { Base &operator<<(const char *); };
struct Stream : Base {};
template<class T, class U> auto operator<<(T &&, const U &) -> typename T::must_exist;
template<class T> void pair_fn(T, T) {}
struct ConvTarget { template<class T> ConvTarget(T) {} };
void take_conv(ConvTarget);
template<class T, class U = int> void with_default(T) {}
template<class... Args> void pack_fn(Args...) {}
#define ASSERT_NO_ERROR(x) do { if (x) { Stream s; s << #x \" failed\"; } } while(false)
inline void check_hdr(int a, int b) {
    ASSERT_NO_ERROR(legacy::run());
    pair_fn(a, b);
    take_conv(a);
    with_default(a);
    pack_fn(a, b);
}
";
    let pch_use = "void consumer(int x, int y) { check_hdr(x, y); }\n";

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let dir = scratch(&format!("wp5232-pch{}", &compat[15..]));
        std::fs::write(dir.join("hdr.h"), hdr).unwrap();
        std::fs::write(dir.join("direct.cpp"), format!("#include \"hdr.h\"\n{pch_use}")).unwrap();
        std::fs::write(dir.join("pch_use.cpp"), format!("// prefix\n{pch_use}")).unwrap();

        let direct_args = [
            "-std=c++20".to_owned(),
            compat.to_owned(),
            "-fsyntax-only".to_owned(),
            "-fkiln-written-refs".to_owned(),
            "-fkiln-written-ref-keys".to_owned(),
            dir.join("direct.cpp").to_string_lossy().into_owned(),
        ];
        let direct_rep = run_front_end("kiln++", &direct_args, FrontEndOptions::default(), |fe| {
            assert_wp5232_pch_provenance(fe.ast);
            true
        })
        .unwrap();
        assert_eq!(direct_rep.errors, 0, "{compat}: direct run_front_end had errors");
        assert_eq!(direct_rep.value, Some(true), "{compat}: direct closure did not execute");

        let (direct_dump, _) = run_wp5232_cli(
            &dir,
            compat,
            &["-std=c++20", compat, "-fsyntax-only", "-fkiln-dump-deduction-inputs", "direct.cpp"],
        );
        assert_wp5232_pch_dump(compat, &direct_dump);

        let _ = run_wp5232_cli(
            &dir,
            compat,
            &[
                "-std=c++20",
                compat,
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "-x",
                "c++-header",
                "hdr.h",
                "-o",
                "hdr.pch",
            ],
        );
        let pch_cli = [
            "-std=c++20",
            compat,
            "-fsyntax-only",
            "-v",
            "-fkiln-dump-deduction-inputs",
            "-include-pch",
            "hdr.pch",
            "pch_use.cpp",
        ];
        let (pch_dump_1, pch_err_1) = run_wp5232_cli(&dir, compat, &pch_cli);
        assert!(
            pch_err_1.contains("snapshot matches; restoring it"),
            "{compat}: PCH run 1 did not restore snapshot:\n{pch_err_1}"
        );
        let (pch_dump_2, pch_err_2) = run_wp5232_cli(&dir, compat, &pch_cli);
        assert!(
            pch_err_2.contains("snapshot matches; restoring it"),
            "{compat}: PCH run 2 did not restore snapshot:\n{pch_err_2}"
        );
        assert_eq!(pch_dump_1, direct_dump, "{compat}: PCH run 1 differed from direct compile");
        assert_eq!(pch_dump_2, direct_dump, "{compat}: PCH run 2 differed from direct compile");
    }
}

#[test]
fn wp5232_deduction_input_provenance_carry_through_bmi() {
    let mod_src = "\
export module m_wp5232;
export {
namespace legacy { int run(); }
struct Base { Base &operator<<(const char *); };
struct Stream : Base {};
extern Stream global_stream;
template<class T, class U> auto operator<<(T &&, const U &) -> typename T::must_exist;
template<class T> void pair_fn(T, T) {}
}
#define ASSERT_NO_ERROR(x) do { if (x) { Stream s; s << #x \" failed\"; } } while(false)
export inline void inline_check(int a, int b) {
    ASSERT_NO_ERROR(legacy::run());
    pair_fn(a, b);
}
export void noninline_check() {
    if (legacy::run()) { global_stream << \"legacy::run() failed\"; }
}
";
    let mod_use =
        "import m_wp5232;\nvoid entry(int a, int b) { inline_check(a, b); noninline_check(); }\n";

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let dir = scratch(&format!("wp5232-bmi{}", &compat[15..]));
        std::fs::write(dir.join("m_wp5232.cppm"), mod_src).unwrap();
        std::fs::write(dir.join("mod_use.cpp"), mod_use).unwrap();

        let (_, pre_err) = run_wp5232_cli(
            &dir,
            compat,
            &[
                "-std=c++20",
                compat,
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "-fkiln-bmi-image",
                "-v",
                "--precompile",
                "m_wp5232.cppm",
                "-o",
                "m_wp5232.pcm",
            ],
        );
        assert!(
            pre_err.contains("with a declaration image of"),
            "{compat} expected declaration image:\n{pre_err}"
        );
        let (bmi_dump, imp_err) = run_wp5232_cli(
            &dir,
            compat,
            &[
                "-std=c++20",
                compat,
                "-fsyntax-only",
                "-fkiln-dump-deduction-inputs",
                "-fkiln-bmi-image",
                "-v",
                "-fmodule-file=m_wp5232=m_wp5232.pcm",
                "mod_use.cpp",
            ],
        );
        assert!(
            imp_err.contains("imported 'm_wp5232' from its declaration image"),
            "{compat} expected declaration image import:\n{imp_err}"
        );
        assert!(
            bmi_dump.contains("StringLiteral(\"legacy::run() failed\")@")
                && bmi_dump.contains("complete=0 params=[other, other]"),
            "{compat} expected carried and fail-closed lines in BMI dump:\n{bmi_dump}"
        );
        let bmi_args = [
            "-std=c++20".to_owned(),
            compat.to_owned(),
            "-fsyntax-only".to_owned(),
            "-fkiln-written-refs".to_owned(),
            "-fkiln-written-ref-keys".to_owned(),
            "-fkiln-bmi-image".to_owned(),
            format!("-fmodule-file=m_wp5232={}", dir.join("m_wp5232.pcm").display()),
            dir.join("mod_use.cpp").to_string_lossy().into_owned(),
        ];
        let bmi_rep = run_front_end("kiln++", &bmi_args, FrontEndOptions::default(), |fe| {
            assert_wp5232_bmi_provenance(fe.ast, compat);
            true
        })
        .unwrap();
        assert_eq!(bmi_rep.errors, 0, "{compat}: BMI run_front_end had errors");
        assert_eq!(bmi_rep.value, Some(true), "{compat}: BMI closure did not execute");
    }
}

/// The program of the two tests below: failed keys that hold a `->` on a
/// function named without a call whose access succeeds only on the call kiln
/// recovers it with (`T::sf->size`).
const UNCALLED_ARROW: &str = "\
struct S { int size; };\n\
struct F { static S *sf(); S *pm; };\n\
template <class T, bool N = requires { T::sf->size; } || T::nope> int d(int);\n\
template <class T> char d(...);\n\
template <class T, bool N = requires { T(); } && T::sf->size> int e(int);\n\
template <class T> char e(...);\n\
inline int f() { return sizeof(d<F>(0)) + sizeof(e<F>(0)); }\n";

/// The keys lines and the keyed rows of `file` in `out`, without its name,
/// and without the lines of the places that use a key.
fn uncalled_arrow_keys(out: &Out, file: &str) -> Vec<String> {
    let mut l: Vec<String> = out
        .stdout
        .lines()
        .filter(|l| l.contains("key=") && !l.contains(" place=") && !l.contains("discarded-only="))
        .map(|l| l.replace(&format!("{file}:"), ""))
        .collect();
    l.sort();
    l
}

/// Neither key of [`UNCALLED_ARROW`] has a row for its `->`, and neither is
/// certified (spec/ast.md §18.14.12, WP-5897).
fn assert_uncalled_arrow_is_charged(keys: &[String]) {
    assert!(!keys.iter().any(|l| l.contains("operator  '->' -> ")), "{keys:#?}");
    for step in ["d(int)", "e(int)"] {
        let key = format!("key=deduce:{step} ");
        let of: Vec<_> = keys.iter().filter(|l| l.contains(&key)).collect();
        let rows: Vec<_> = of.iter().filter(|l| l.contains(" rows=")).collect();
        assert_eq!(rows.len(), 1, "{keys:#?}");
        assert!(rows[0].contains(" failed ") && rows[0].ends_with(" cert=0"), "{keys:#?}");
        assert!(
            of.iter().any(|l| l.contains("unaccounted-") && l.ends_with(" operator '->'")),
            "{keys:#?}"
        );
    }
}

/// A failed key whose `->` has no row because its access succeeded only on a
/// recovered call (spec/ast.md §18.14.12) is the same when its header comes
/// from a PCH snapshot, also when the unit runs the attempt again. WP-5897
/// gives the `->` its row, `(unresolved)`, and the key its certificate.
#[test]
fn an_uncalled_function_arrow_stays_charged_in_a_pch_snapshot() {
    let dir = scratch("uncalled-arrow-pch");
    std::fs::write(dir.join("p.h"), format!("\n\n{UNCALLED_ARROW}")).unwrap();
    std::fs::write(dir.join("use.cpp"), "int x = sizeof(d<F>(0)) + sizeof(e<F>(0));\n").unwrap();
    let compile = |args: &[&str]| {
        let out = kiln(&dir, &[&["-std=c++20", "-fkiln-written-ref-keys"][..], args].concat());
        assert_eq!(out.code, 0, "{}", out.stderr);
        out
    };
    let dump = ["-fsyntax-only", "-v", "-fkiln-dump-written-refs"];
    let text = compile(&[&dump[..], &["-include", "p.h", "use.cpp"]].concat());
    let text = uncalled_arrow_keys(&text, "p.h");
    assert_uncalled_arrow_is_charged(&text);

    compile(&["-x", "c++-header", "p.h", "-o", "p.pch"]);
    let used = compile(&[&dump[..], &["-include-pch", "p.pch", "use.cpp"]].concat());
    assert!(used.stderr.contains("snapshot-timing: restore"), "{}", used.stderr);
    assert_eq!(uncalled_arrow_keys(&used, "p.h"), text);
}

/// As [`an_uncalled_function_arrow_stays_charged_in_a_pch_snapshot`], for a
/// module's declaration image (WP-5897).
#[test]
fn an_uncalled_function_arrow_stays_charged_in_a_module_image() {
    let dir = scratch("uncalled-arrow-image");
    std::fs::write(
        dir.join("m.cppm"),
        format!("export module m;\nexport {{\n{UNCALLED_ARROW}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("use.cpp"), "import m;\nint x = sizeof(d<F>(0)) + sizeof(e<F>(0));\n")
        .unwrap();
    let compile = |args: &[&str]| {
        let out = kiln(
            &dir,
            &[&["-std=c++20", "-fkiln-written-ref-keys", "-fkiln-bmi-image"][..], args].concat(),
        );
        assert_eq!(out.code, 0, "{}", out.stderr);
        out
    };
    let dump = ["-fsyntax-only", "-v", "-fkiln-dump-written-refs"];
    let text = uncalled_arrow_keys(&compile(&[&dump[..], &["m.cppm"]].concat()), "m.cppm");
    assert_uncalled_arrow_is_charged(&text);

    compile(&["--precompile", "m.cppm", "-o", "m.pcm"]);
    let used = compile(&[&dump[..], &["-fmodule-file=m=m.pcm", "use.cpp"]].concat());
    assert!(used.stderr.contains("imported 'm' from its declaration image"), "{}", used.stderr);
    assert_eq!(uncalled_arrow_keys(&used, "m.cppm"), text);
}

/// A key-only partial match (`F<void ()>`) that no site places with
/// [`OMIT_COMPLETION_PLACES`]; without it, the choice is at the `++`
/// (WP-5819).
const WP5838_UNPLACED: &str = "template <class T> struct F;\n\
     template <class R> struct F<R()> { int x; };\n\
     void g(F<void()> *p) { ++p; }\n";

/// The testing option that takes the place of `++p`'s completion away
/// (spec/driver.md "Omitted completion places").
const OMIT_COMPLETION_PLACES: &str = "-fkiln-omit-completion-places-for-testing";

/// Without the option, the key of [`WP5838_UNPLACED`] has its place and its
/// certificate.
fn wp5838_placed_without_the_option(dir: &Path, flags: &[&str], unit: &[&str]) {
    let dump = ["-fkiln-written-ref-keys", "-fkiln-dump-written-refs", "-fsyntax-only"];
    let o = kiln(dir, &[flags, &dump, unit].concat());
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("<void ()> place=tokenless:type-query@"), "{}", o.stdout);
    let lines = wp5838_lines(&o.stdout, "F");
    assert_eq!(lines[0], "<void ()> rows=0 unaccounted=0 cert=1", "{lines:#?}");
}

/// The lines of `dump` about the partial matches of class template `name`,
/// without file names.
fn wp5838_lines(dump: &str, name: &str) -> Vec<String> {
    let key = format!("keys  key=partial:{name}@");
    dump.lines()
        .filter_map(|l| l.strip_prefix(&key))
        .filter(|l| {
            l.contains(" unaccounted") || l.contains(" place=unplaced") || l.contains(" cert=")
        })
        .map(|l| l[l.find('<').unwrap()..].to_owned())
        .collect()
}

/// spec/ast.md §18.14.12 (WP-5838): a key with a bare missing place says so
/// in its account in every mode: in a plain compile (which runs no
/// verifier), directly under the dump, through a PCH and through a module's
/// declaration image and its replayed source. The self-check of the dump
/// fires in the same units.
#[test]
fn a_bare_missing_place_is_in_the_account_in_every_mode() {
    let want = [
        "<void ()> rows=0 unaccounted=1 cert=0",
        "<void ()> place=unplaced",
        "<void ()> unaccounted-place=1",
    ];
    let check = |o: &Out, what: &str| {
        assert_eq!(wp5838_lines(&o.stdout, "F"), want, "{what}:\n{}", o.stdout);
        assert_eq!(o.code, 1, "{what}:\n{}", o.stderr);
        assert!(o.stderr.contains("is marked PLACE_INCOMPLETE (unplaced)"), "{what}: {}", o.stderr);
    };
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let dir = scratch("wp5838-modes");
        std::fs::write(dir.join("p.h"), WP5838_UNPLACED).unwrap();
        std::fs::write(dir.join("empty.cpp"), "").unwrap();
        std::fs::write(dir.join("use.cpp"), "import m;\n").unwrap();
        std::fs::write(
            dir.join("m.cppm"),
            format!("export module m;\nexport {{\n{WP5838_UNPLACED}}}\n"),
        )
        .unwrap();
        let base = ["-std=c++20", compat, "-fkiln-written-ref-keys", OMIT_COMPLETION_PLACES];
        let run = |extra: &[&str]| kiln(&dir, &[&base[..], extra].concat());
        let ok = |extra: &[&str]| {
            let o = run(extra);
            assert_eq!(o.code, 0, "{compat} {extra:?}:\n{}", o.stderr);
            o
        };
        let dump = "-fkiln-dump-written-refs";
        wp5838_placed_without_the_option(&dir, &["-std=c++20", compat], &["-x", "c++", "p.h"]);

        let plain =
            ok(&["-fkiln-dump-written-ref-census", "-fsyntax-only", "-x", "c++", "p.h"]).stdout;
        assert!(plain.contains("census-place-incomplete unplaced 1\n"), "{plain}");
        assert!(
            plain.lines().any(|l| l.starts_with("census kind=partial ")
                && l.contains(" unaccounted=1 ")
                && l.contains(" certified=0")),
            "{plain}"
        );
        check(&run(&[dump, "-fsyntax-only", "-x", "c++", "p.h"]), "direct");

        ok(&["-x", "c++-header", "p.h", "-o", "p.pch"]);
        check(&run(&[dump, "-fsyntax-only", "-include-pch", "p.pch", "empty.cpp"]), "PCH");

        for image in [&["-fkiln-bmi-image"][..], &[]] {
            ok(&[image, &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
            let o =
                run(&[image, &["-v", dump, "-fsyntax-only", "-fmodule-file=m=m.pcm", "use.cpp"]]
                    .concat());
            check(&o, "module");
            assert_eq!(
                o.stderr.contains("imported 'm' from its declaration image"),
                !image.is_empty(),
                "{}",
                o.stderr
            );
        }
    }
}

/// WP-5838: a declaration image of version 238, the last without the charge,
/// can hold a key with a bare missing place and an account of zero. The module
/// is replayed from its source, with the charge, and never read as corrupt:
/// only the header is looked at, so the records behind it can be anything
/// (`damaged`, which is a corrupt file at the current version).
#[test]
fn an_image_without_the_charge_of_a_missing_place_is_replayed() {
    use kiln_pp::bmi;
    let version = kiln_sema::MODULE_IMAGE_VERSION;
    let replayed =
        format!("replayed 'm': its declaration image version is 238, expected {version}");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let dir = scratch("wp5838-older-image");
        std::fs::write(dir.join("use.cpp"), "import m;\n").unwrap();
        std::fs::write(
            dir.join("m.cppm"),
            format!("export module m;\nexport {{\n{WP5838_UNPLACED}}}\n"),
        )
        .unwrap();
        let base = [
            "-std=c++20",
            compat,
            "-fkiln-written-ref-keys",
            OMIT_COMPLETION_PLACES,
            "-fkiln-bmi-image",
            "-v",
        ];
        let run = |extra: &[&str]| kiln(&dir, &[&base[..], extra].concat());
        wp5838_placed_without_the_option(&dir, &["-std=c++20", compat], &["m.cppm"]);
        let o = run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(o.stderr.contains("with a declaration image"), "{}", o.stderr);
        let current = bmi::read_file(&dir.join("m.pcm")).unwrap();
        for (stored, damaged) in [(238, false), (238, true), (version, true)] {
            let mut capsule = current.clone();
            let image = capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
            image.bytes[..4].copy_from_slice(&stored.to_le_bytes());
            if damaged {
                let half = image.bytes.len() / 2;
                image.bytes[half..].fill(0xff);
            }
            std::fs::write(dir.join("older.pcm"), bmi::write(&capsule)).unwrap();
            let import = ["-fsyntax-only", "-fmodule-file=m=older.pcm", "use.cpp"];
            let plain = run(&import);
            if stored == version {
                assert_eq!(plain.code, 1, "{compat}: {}", plain.stderr);
                assert!(plain.stderr.contains("'older.pcm' is corrupt"), "{}", plain.stderr);
                continue;
            }
            assert_eq!(plain.code, 0, "{compat}: {}", plain.stderr);
            assert!(plain.stderr.contains(&replayed), "{compat}: {}", plain.stderr);
            let o = run(&[&["-fkiln-dump-written-refs"][..], &import].concat());
            assert!(o.stderr.contains(&replayed), "{compat}: {}", o.stderr);
            assert!(!o.stderr.contains("corrupt"), "{compat}: {}", o.stderr);
            assert_eq!(
                wp5838_lines(&o.stdout, "F"),
                [
                    "<void ()> rows=0 unaccounted=1 cert=0",
                    "<void ()> place=unplaced",
                    "<void ()> unaccounted-place=1",
                ],
                "{compat}:\n{}",
                o.stdout
            );
        }
    }
}

/// spec/ast.md §18.14.12 (WP-5838), "The charge of a bare missing place":
/// what the account says in the three modes. `ebo::` names the base of `B`
/// at two places of `swap`; the second place has no occurrence of its own,
/// so the verifier's head check drops its link (WP-5067, which makes the
/// three modes equal: this test then expects the first answer in all).
#[test]
fn a_misheaded_link_is_charged_only_where_the_head_check_runs() {
    let clean = [
        "<int, true> rows=0 unaccounted=0 cert=1",
        "<int, true> place=unplaced reason=unrecorded-selection",
    ];
    let charged = [
        "<int, true> rows=0 unaccounted=1 cert=0",
        "<int, true> place=unplaced",
        "<int, true> unaccounted-place=1",
    ];
    let pattern = "template <class T, bool E = true> struct H;\n\
         template <class T> struct H<T, true> { int get(); };\n\
         template <class F> struct B : H<F> {\n\
         using ebo = H<F>;\n\
         AUTO swap(B &x) { ebo::get(); x.ebo::get(); }\n\
         };\n\
         inline void f(B<int> &a) { a.swap(a); }\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let dir = scratch("wp5838-misheaded");
        std::fs::write(dir.join("empty.cpp"), "").unwrap();
        // A deduced return type instantiates the body where it is called, in
        // the unit that writes the PCH; `void` leaves it to the end of the
        // unit, which for a PCH is the reader's.
        std::fs::write(dir.join("writer.h"), pattern.replace("AUTO", "auto")).unwrap();
        std::fs::write(dir.join("reader.h"), pattern.replace("AUTO", "void")).unwrap();
        for (header, verified_writer, want) in [
            ("writer.h", false, &clean[..]),
            ("reader.h", false, &charged[..]),
            ("writer.h", true, &charged[..]),
        ] {
            let what = format!("{compat} {header} verified={verified_writer}");
            let args = [
                "-std=c++20",
                compat,
                "-fkiln-written-ref-keys",
                "-x",
                "c++-header",
                header,
                "-o",
                "p.pch",
            ];
            let made = if verified_writer { kiln_verified(&dir, &args) } else { kiln(&dir, &args) };
            assert_eq!(made.code, i32::from(verified_writer), "{what}: {}", made.stderr);
            if verified_writer {
                assert!(made.stderr.contains("misheaded link"), "{what}: {}", made.stderr);
                continue;
            }
            let o = kiln(
                &dir,
                &[
                    "-std=c++20",
                    compat,
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-written-refs",
                    "-fsyntax-only",
                    "-include-pch",
                    "p.pch",
                    "empty.cpp",
                ],
            );
            assert_eq!(wp5838_lines(&o.stdout, "H"), want, "{what}:\n{}", o.stdout);
            let fails = want == charged;
            assert_eq!(o.code, i32::from(fails), "{what}: {}", o.stderr);
            assert_eq!(o.stderr.contains("misheaded link"), fails, "{what}: {}", o.stderr);
        }
    }
}

/// spec/ast.md §18.14.12 (WP-5838): a key that relied on a key with a bare
/// missing place gets one miss, however many ways lead to it (`B` reads it
/// itself and through two variables), whether it was committed before (`1`)
/// or after (`2`) the mark or the mark came first of all (`3`). Only the key
/// without the place has the `unaccounted-place` line. Without a mark (`4`)
/// nothing is charged.
#[test]
fn a_reader_of_a_key_with_a_bare_missing_place_is_charged_once() {
    let vars = |i: u32| {
        format!(
            "constexpr long v{i} = F<Tag{i}()>::n;\n\
             constexpr long w{i} = v{i} + 1;\n\
             template <class T> using A{i} = IC<long, v{i} + 0 * sizeof(T)>;\n\
             template <class T> using B{i} = \
             IC<long, w{i} + v{i} + F<Tag{i}()>::n + 0 * sizeof(T)>;\n"
        )
    };
    let readers = |i: u32| format!("using a{i} = A{i}<char>;\nusing b{i} = B{i}<char>;\n");
    let mark = |i: u32| format!("inline void g{i}(F<Tag{i}()> *p) {{ ++p; }}\n");
    let src = [
        "template <class T, T V> struct IC { static constexpr T value = V; };\n\
         template <class T> struct F;\n\
         template <class R> struct F<R()> { static constexpr long n = 1; };\n\
         struct Tag1 {}; struct Tag2 {}; struct Tag3 {}; struct Tag4 {};\n"
            .to_owned(),
        vars(1) + &readers(1) + &mark(1),
        vars(2) + &mark(2) + &readers(2),
        mark(3) + &vars(3) + &readers(3),
        vars(4) + &readers(4),
    ]
    .concat();
    let dir = scratch("wp5838-readers");
    std::fs::write(dir.join("p.h"), src).unwrap();
    std::fs::write(dir.join("empty.cpp"), "").unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-std=c++20", compat, "-fkiln-written-ref-keys", OMIT_COMPLETION_PLACES];
        let placed = kiln(
            &dir,
            &[&base[..3], &["-fkiln-dump-written-refs", "-fsyntax-only", "-x", "c++", "p.h"]]
                .concat(),
        );
        assert_eq!(placed.code, 0, "{}", placed.stderr);
        assert_eq!(placed.stdout.matches(" place=tokenless:type-query@").count(), 3);
        assert!(!placed.stdout.contains(" cert=0"), "{}", placed.stdout);
        let made = kiln(&dir, &[&base[..], &["-x", "c++-header", "p.h", "-o", "p.pch"]].concat());
        assert_eq!(made.code, 0, "{}", made.stderr);
        for unit in [&["-x", "c++", "p.h"][..], &["-include-pch", "p.pch", "empty.cpp"]] {
            let o = kiln(
                &dir,
                &[&base[..], &["-fsyntax-only", "-fkiln-dump-written-refs"], unit].concat(),
            );
            let line = |kind: &str, args: &str, has: &str| {
                o.stdout
                    .lines()
                    .filter(|l| {
                        l.starts_with(&format!("keys  key={kind}@"))
                            && l.contains(args)
                            && l.contains(has)
                    })
                    .count()
            };
            for i in 1..=4 {
                let marked = usize::from(i != 4);
                let account = if i == 4 { "unaccounted=0 cert=1" } else { "unaccounted=1 cert=0" };
                for reader in ["alias:A", "alias:B"] {
                    let reader = format!("{reader}{i}");
                    assert_eq!(line(&reader, "<char>", account), 1, "{reader}: {}", o.stdout);
                    assert_eq!(line(&reader, "<char>", " unaccounted-misses=1"), marked);
                    assert_eq!(line(&reader, "<char>", " unaccounted-place="), 0);
                }
                let args = format!("<Tag{i} ()>");
                assert_eq!(line("partial:F", &args, account), 1, "{i}: {}", o.stdout);
                assert_eq!(line("partial:F", &args, " unaccounted-place=1"), marked);
                assert_eq!(line("partial:F", &args, " unaccounted-misses="), 0);
            }
        }
    }
}

/// A `template for` whose way out before C++26 marks neither of its two keys,
/// `std::tuple_size<Tup<int>>` and `std::tuple_element<0UL, Tup<int>>`.
const WP5838_UNMARKED: &str = "namespace std {\n\
     template <class T> struct tuple_size;\n\
     template <unsigned long I, class T> struct tuple_element;\n\
     }\n\
     template <class T> struct Tup { T a; };\n\
     template <class T> struct std::tuple_size<Tup<T>> {\n\
     static constexpr unsigned long value = 1;\n\
     };\n\
     template <unsigned long I, class T>\n\
     struct std::tuple_element<I, Tup<T>> { using type = T; };\n\
     template <unsigned long I, class T>\n\
     constexpr T &&get(Tup<T> &&t) { return static_cast<T &&>(t.a); }\n\
     void f() { template for (constexpr auto &&x : Tup<int>{1}) {} }\n";

/// spec/ast.md §18.14.12 (WP-5838), "At the end of the unit": two keys with
/// neither a place nor a reason. Before C++26 the hidden range variable of a
/// `template for` over a tuple-like temporary is no constant (P2686), and
/// that way out of the statement marks none of its keys. The end of the unit
/// marks and charges them, with the self-check of the dump and without it. In
/// C++26 the program is accepted and both keys have a reason.
#[test]
fn a_key_that_no_site_marks_is_charged_at_the_end_of_the_unit() {
    let dir = scratch("wp5838-end-of-unit");
    std::fs::write(dir.join("t.cpp"), WP5838_UNMARKED).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (std, charged) in [("-std=c++23", true), ("-std=c++26", false)] {
            let what = format!("{compat} {std}");
            let run = |dump: &str| {
                let target = "--target=x86_64-unknown-linux-gnu";
                let keys = "-fkiln-written-ref-keys";
                kiln(&dir, &[target, std, compat, keys, dump, "-fsyntax-only", "t.cpp"])
            };
            let o = run("-fkiln-dump-written-refs");
            assert_eq!(o.code, i32::from(charged), "{what}: {}", o.stderr);
            assert_eq!(
                o.stderr.contains("constexpr variable '[__u]' must be initialized by a constant"),
                charged,
                "{what}: {}",
                o.stderr
            );
            assert_eq!(
                o.stderr.matches("is marked PLACE_INCOMPLETE (unplaced)").count(),
                if charged { 2 } else { 0 },
                "{what}: {}",
                o.stderr
            );
            for (name, args) in
                [("std::tuple_size", "<Tup<int>>"), ("std::tuple_element", "<0UL, Tup<int>>")]
            {
                let want = if charged {
                    vec![
                        format!("{args} rows=0 unaccounted=1 cert=0"),
                        format!("{args} place=unplaced"),
                        format!("{args} unaccounted-place=1"),
                    ]
                } else {
                    vec![
                        format!("{args} rows=0 unaccounted=0 cert=1"),
                        format!("{args} place=unplaced reason=unrecorded-selection"),
                    ]
                };
                assert_eq!(wp5838_lines(&o.stdout, name), want, "{what}:\n{}", o.stdout);
            }
            let census = run("-fkiln-dump-written-ref-census").stdout;
            assert_eq!(
                census.contains("census-place-incomplete unplaced 2\n"),
                charged,
                "{what}:\n{census}"
            );
        }
    }
}

/// spec/ast.md §18.14.12 (WP-5838), "At the end of the unit": behind a PCH
/// that was built without keys, the table has a gap and the end of the unit
/// marks and charges nothing. Behind one with keys the same unit is charged.
#[test]
fn a_key_gap_leaves_the_end_of_the_unit_without_a_charge() {
    let dir = scratch("wp5838-key-gap");
    std::fs::write(dir.join("p.h"), "int other;\n").unwrap();
    std::fs::write(dir.join("t.cpp"), WP5838_UNMARKED).unwrap();
    let keys = "-fkiln-written-ref-keys";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (pch_keys, charged) in [(None, false), (Some(keys), true)] {
            let what = format!("{compat} pch keys {pch_keys:?}");
            let common = ["--target=x86_64-unknown-linux-gnu", "-std=c++23", compat];
            let mut args = common.to_vec();
            args.extend(pch_keys);
            args.extend(["-x", "c++-header", "p.h", "-o", "p.pch"]);
            let o = kiln(&dir, &args);
            assert_eq!(o.code, 0, "{what}: {}", o.stderr);
            let mut args = common.to_vec();
            args.extend([keys, "-fkiln-dump-written-refs", "-include-pch", "p.pch"]);
            args.extend(["-fsyntax-only", "t.cpp"]);
            let o = kiln(&dir, &args);
            assert_eq!(o.code, 1, "{what}: {}", o.stderr);
            assert_eq!(
                o.stderr.matches("is marked PLACE_INCOMPLETE (unplaced)").count(),
                if charged { 2 } else { 0 },
                "{what}: {}",
                o.stderr
            );
            for (name, args) in
                [("std::tuple_size", "<Tup<int>>"), ("std::tuple_element", "<0UL, Tup<int>>")]
            {
                let account = if charged {
                    "rows=0 unaccounted=1 cert=0"
                } else {
                    "rows=0 unaccounted=0 cert=1"
                };
                let lines = wp5838_lines(&o.stdout, name);
                assert_eq!(lines[0], format!("{args} {account}"), "{what}:\n{}", o.stdout);
                let charge = format!("{args} unaccounted-place=1");
                assert_eq!(lines.contains(&charge), charged, "{what}:\n{}", o.stdout);
            }
        }
    }
}

/// spec/ast.md §18.14.12 (WP-5838), "At the end of the unit": the end of a PCH
/// prefix marks nothing. In the run that writes the header's PCH the two keys
/// are still without a place, so the self-check says that, and not that they
/// are marked.
#[test]
fn the_end_of_a_pch_prefix_marks_no_key() {
    let dir = scratch("wp5838-prefix-end");
    std::fs::write(dir.join("t.h"), WP5838_UNMARKED).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let target = "--target=x86_64-unknown-linux-gnu";
        let (keys, dump) = ("-fkiln-written-ref-keys", "-fkiln-dump-written-refs");
        let args =
            [target, "-std=c++23", compat, keys, dump, "-x", "c++-header", "t.h", "-o", "t.pch"];
        let o = kiln(&dir, &args);
        assert_eq!(o.code, 1, "{compat}: {}", o.stderr);
        for (text, count) in
            [("has no linked selection place", 2), ("is marked PLACE_INCOMPLETE", 0)]
        {
            assert_eq!(o.stderr.matches(text).count(), count, "{compat}: {}", o.stderr);
        }
    }
}

/// A template with a use that leaves a `spec-miss`, for the tests below: its
/// name, its text and what a use of it with the argument `A` reads. The header
/// uses the last argument named here, the unit another one, whose failed key
/// covers the place of the miss.
struct CarriedMiss {
    name: &'static str,
    text: &'static str,
    header_use: &'static str,
    unit_uses: &'static [&'static str],
}

/// The three kinds of attempt whose key `T::sf->size` charges until WP-5897
/// makes its row, and one that has no key at all, since its arguments hold the
/// closure type of a default argument.
const CARRIED_MISSES: [CarriedMiss; 4] = [
    CarriedMiss {
        name: "partial",
        text: "template <class T, class = void> struct g { static constexpr int v = 1; };\n\
               template <class T> struct g<T, void_t<decltype(T::sf->size)>> { static constexpr int v = 2; };\n",
        header_use: "g<F>::v",
        unit_uses: &["g<Fn>::v", "g<Fp>::v"],
    },
    CarriedMiss {
        name: "signature",
        text: "template <class T> decltype(T::sf->size) g(int);\n\
               template <class T> char g(...);\n",
        header_use: "sizeof(g<F>(0))",
        unit_uses: &["sizeof(g<Fn>(0))", "sizeof(g<Fp>(0))"],
    },
    CarriedMiss {
        name: "default",
        text: "template <class T, bool N = requires { T::sf->size; } || T::nope> int g(int);\n\
               template <class T> char g(...);\n",
        header_use: "sizeof(g<F>(0))",
        unit_uses: &["sizeof(g<Fn>(0))", "sizeof(g<Fp>(0))"],
    },
    CarriedMiss {
        name: "closure",
        text: "template <class T, class L = decltype([] {}), class = typename T::type> int g(int);\n\
               template <class T, class = void> char g(...);\n",
        header_use: "sizeof(g<F>(0))",
        unit_uses: &["sizeof(g<F, int>(0))", "sizeof(g<Fp, int>(0))"],
    },
];

/// The classes of [`CARRIED_MISSES`]'s uses, but for `Fp`, which the unit has.
const CARRIED_MISS_ARGS: &str = "\
template <class...> using void_t = void;\n\
struct S { int size; };\n\
struct F { static S *sf(); };\n\
struct No {};\n\
struct Fn { static No sf; };\n";

/// The verifier takes a miss that came with a PCH snapshot as justified: the
/// attempt that left it is the header's, and the unit, whose own attempt with
/// another argument has a failed key for the same place, does not have it
/// (spec/ast.md §18.14.12, WP-6033). The dump is that of the textual include.
#[test]
fn a_miss_from_a_pch_snapshot_is_justified_beside_a_failed_key() {
    let dir = scratch("carried-miss-pch");
    for c in &CARRIED_MISSES {
        let CarriedMiss { name, text, header_use, unit_uses } = c;
        std::fs::write(
            dir.join("p.h"),
            format!("{CARRIED_MISS_ARGS}{text}inline int f() {{ return {header_use}; }}\n"),
        )
        .unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let compile = |args: &[&str]| {
                let common = ["-std=c++20", compat, "-fkiln-written-ref-keys"];
                let out = kiln(&dir, &[&common[..], args].concat());
                assert_eq!(out.code, 0, "{name} {compat} {args:?}: {}", out.stderr);
                out
            };
            compile(&["-x", "c++-header", "p.h", "-o", "p.pch"]);
            let dump = ["-fsyntax-only", "-v", "-fkiln-dump-written-refs"];
            for unit_use in *unit_uses {
                let unit = format!("struct Fp {{ static S *sf; }};\nint x = {unit_use};\n");
                std::fs::write(dir.join("use.cpp"), unit).unwrap();
                let text = compile(&[&dump[..], &["-include", "p.h", "use.cpp"]].concat());
                let miss = |l: &str| l.starts_with("spec-miss  p.h:") && l.contains(" spec=g@");
                assert!(text.stdout.lines().any(miss), "{name} {compat}: {}", text.stdout);
                let used = compile(&[&dump[..], &["-include-pch", "p.pch", "use.cpp"]].concat());
                assert!(used.stderr.contains("snapshot-timing: restore"), "{}", used.stderr);
                assert_eq!(used.stdout, text.stdout, "{name} {compat} {unit_use}");
            }
        }
    }
}

/// As [`a_miss_from_a_pch_snapshot_is_justified_beside_a_failed_key`], for a
/// module's declaration image. Only the default argument can be asked: a module
/// whose partial specialization or signature holds a dependent expression has
/// no image, and is replayed (WP-6033).
#[test]
fn a_miss_from_a_module_image_is_justified_beside_a_failed_key() {
    let dir = scratch("carried-miss-image");
    for c in &CARRIED_MISSES {
        let CarriedMiss { name, text, header_use, unit_uses } = c;
        std::fs::write(
            dir.join("m.cppm"),
            format!(
                "export module m;\nexport {{\n{CARRIED_MISS_ARGS}{text}\
                 inline int f() {{ return {header_use}; }}\n}}\n"
            ),
        )
        .unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let compile = |args: &[&str]| {
                let common = ["-std=c++20", compat, "-fkiln-written-ref-keys", "-fkiln-bmi-image"];
                let out = kiln(&dir, &[&common[..], args].concat());
                assert_eq!(out.code, 0, "{name} {compat} {args:?}: {}", out.stderr);
                out
            };
            compile(&["--precompile", "m.cppm", "-o", "m.pcm"]);
            compile(&["-fno-kiln-bmi-image", "--precompile", "m.cppm", "-o", "replay.pcm"]);
            let dump = ["-fsyntax-only", "-v", "-fkiln-dump-written-refs"];
            for unit_use in *unit_uses {
                let unit =
                    format!("import m;\nstruct Fp {{ static S *sf; }};\nint x = {unit_use};\n");
                std::fs::write(dir.join("use.cpp"), unit).unwrap();
                let used = compile(&[&dump[..], &["-fmodule-file=m=m.pcm", "use.cpp"]].concat());
                let miss = |l: &str| l.starts_with("spec-miss  m.cppm:") && l.contains(" spec=g@");
                assert!(used.stdout.lines().any(miss), "{name} {compat}: {}", used.stdout);
                let from_image = used.stderr.contains("imported 'm' from its declaration image");
                assert_eq!(from_image, *name == "default", "{name} {compat}: {}", used.stderr);
                let replayed =
                    compile(&[&dump[..], &["-fmodule-file=m=replay.pcm", "use.cpp"]].concat());
                assert!(
                    !replayed.stderr.contains("from its declaration image"),
                    "{}",
                    replayed.stderr
                );
                assert_eq!(used.stdout, replayed.stdout, "{name} {compat} {unit_use}");
            }
        }
    }
}
