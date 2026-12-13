//! WP-5201: qualifying an unqualified call whose overload resolution ran
//! argument-dependent lookup when sibling overloads live in a non-associated
//! namespace reached by ordinary unqualified lookup (`[basic.lookup.argdep]`,
//! `[basic.lookup.unqual]`, `[basic.lookup.qual]`, `[namespace.qual]`,
//! `[over.match.best]`, `[temp.arg.explicit]`, `[dcl.fct.default]/9`,
//! `[namespace.memdef]/3`).
//!
//! For an unqualified call `f(args)` or `f<TArgs>(args)` that performed ADL,
//! the pre-edit candidate set is `C = U ∪ A`, where `U` is what ordinary
//! unqualified lookup found at the call site and `A` is what ADL found in the
//! associated namespaces and classes. Qualifying the call suppresses ADL
//! (`[basic.lookup.argdep]/1`), so its post-edit candidate set is exactly the
//! qualified lookup set `Q`. Whenever `Q` keeps the selected function `F` and
//! every other entry of `Q` is a function or function template proved to be in
//! `U` (by canonical found key, preserving `UsingShadow` identity) or in `A`
//! (declared in an associated namespace before the call), overload resolution
//! over `Q` selects `F` again (`[over.match.best]/2`).

use std::process::Command;

use kiln_driver::{OpeningWrapSegment, SplitSide, respell_admissible_projected};

use super::*;

fn parse_std_compat<T: Send>(
    path: &Path,
    src: &str,
    std_flag: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>, &Path, &[String]) -> T + Send,
) -> T {
    let args = [
        std_flag.to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, options(), |fe| check(fe, path, &args)).unwrap();
    assert_eq!(report.errors, 0, "{:?}\n{src}", report.first_error);
    report.value.expect("no translation unit")
}

/// Compiles `path` with `clang++-{compat}` under `std_flag` and runs the
/// resulting binary when `accept` is true, or asserts compilation fails when
/// `accept` is false.
fn clang_std(path: &Path, std_flag: &str, compat: u8, accept: bool) {
    let exe = path.with_extension(format!("c{compat}.run"));
    let compiler = format!("clang++-{compat}");
    let result =
        match Command::new(&compiler).args([std_flag]).arg(path).arg("-o").arg(&exe).output() {
            Ok(result) => result,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => panic!("{compiler}: {e}"),
        };
    assert_eq!(
        result.status.success(),
        accept,
        "{compiler} ({std_flag}) {}: {}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    if accept {
        let status = Command::new(&exe).status().unwrap();
        assert!(
            status.success(),
            "{compiler} ({std_flag}) runtime failed for {}: {status}",
            path.display()
        );
    }
}

/// Compiles `path` with `clang++-{compat}` under `std_flag`, executes it, and
/// returns its exit code. Returns `None` only when `clang++-{compat}` is absent.
fn clang_exit_code_std(path: &Path, std_flag: &str, compat: u8) -> Option<i32> {
    let exe = path.with_extension(format!("c{compat}.code.run"));
    let compiler = format!("clang++-{compat}");
    let result =
        match Command::new(&compiler).args([std_flag]).arg(path).arg("-o").arg(&exe).output() {
            Ok(result) => result,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => panic!("{compiler}: {e}"),
        };
    assert!(
        result.status.success(),
        "{compiler} ({std_flag}) {}: {}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    Command::new(&exe).status().unwrap().code()
}

fn session<'s, 'a>(fe: &'s FrontEnd<'a, '_>) -> RequalSession<'s, 'a> {
    RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE)
}

fn qualify_std(
    src: &str,
    needle: &str,
    target: &[&str],
    rooted: bool,
    std_flag: &str,
) -> Result<String, RequalReason> {
    let verdicts: Vec<_> = [19, 22]
        .into_iter()
        .map(|compat| {
            let scratch = Scratch::new();
            let path = scratch.write("test.cpp", src);
            parse_std_compat(&path, src, std_flag, compat, |fe, _, _| {
                let s = session(fe);
                let at = src.rfind(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
                let r = row(fe, at, RefRole::Expr);
                let target = NsRef::Real(ns(fe.ast, target));
                requal_admissible(&s, r, target, rooted).map(|p| spell(fe.ast, &p, rooted))
            })
        })
        .collect();
    assert_eq!(verdicts[0], verdicts[1], "compat 19 and 22 disagree ({std_flag}):\n{src}");
    verdicts.into_iter().next().unwrap()
}

fn replace_last(src: &str, needle: &str, replacement: &str) -> String {
    let at = src.rfind(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    format!("{}{replacement}{}", &src[..at], &src[at + needle.len()..])
}

fn verify_positive(src: &str, needle: &str, prefix: &str, std_flag: &str) {
    let edited = replace_last(src, needle, &format!("{prefix}{needle}"));
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("pos.cpp", &edited);
        parse_std_compat(&path, &edited, std_flag, compat, |_, _, _| {});
        clang_std(&path, std_flag, compat, true);
    }
}

fn verify_negative_flips_or_rejects(src: &str, needle: &str, prefix: &str, std_flag: &str) {
    let edited = replace_last(src, needle, &format!("{prefix}{needle}"));
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let orig_path = scratch.write("orig.cpp", src);
        let orig_code = clang_exit_code_std(&orig_path, std_flag, compat);
        let bad_path = scratch.write("bad.cpp", &edited);
        let compiler = format!("clang++-{compat}");
        let exe = bad_path.with_extension(format!("c{compat}.bad.run"));
        let Ok(out) =
            Command::new(&compiler).args([std_flag]).arg(&bad_path).arg("-o").arg(&exe).output()
        else {
            continue;
        };
        if out.status.success() {
            let bad_code = Command::new(&exe).status().unwrap().code();
            assert_ne!(
                orig_code, bad_code,
                "{compiler} ({std_flag}): expected forced edit to reject or change exit code:\n{edited}"
            );
        }
    }
}

const ENDIAN_SPLIT_SRC: &str = "\
namespace legacy {
enum class endianness { little, big };
}
namespace legacy::endian {
template <typename T>
inline T read(const void *p, legacy::endianness e) {
  return static_cast<T>(e == legacy::endianness::little ? (p ? 10 : 1) : 2);
}
template <typename T, int Align>
inline T read(const void *p, legacy::endianness e) {
  return static_cast<T>(Align + (p ? 100 : 0) + (e == legacy::endianness::big ? 1 : 0));
}
inline unsigned short read16le(const void *p) {
  return read<unsigned short>(p, legacy::endianness::little);
}
}
int main() {
  int x = 0;
  return legacy::endian::read16le(&x) == 10 ? 0 : 1;
}
";

fn endian_split_session<'a>(
    fe: &'a FrontEnd<'a, '_>,
    cuts: &[(Option<&str>, Option<&str>, SplitSide)],
) -> RequalSession<'a, 'static> {
    let ast = fe.ast;
    let legacy = ns(ast, &["legacy"]);
    let opening =
        ast.namespace_defs().filter(|n| ast.first(n.decl) == legacy).nth(1).expect("2nd opening");
    let loc_of = |needle: &str| {
        fe.sm.loc(
            fe.main_file.unwrap(),
            u32::try_from(ENDIAN_SPLIT_SRC.find(needle).unwrap()).unwrap(),
        )
    };
    let segments: Vec<_> = cuts
        .iter()
        .map(|&(start, end, side)| OpeningWrapSegment {
            opening: opening.decl,
            start: start.map(loc_of),
            end: end.map(loc_of),
            side,
        })
        .collect();
    RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[opening.decl],
        &segments,
        ast.symbols().intern("acme"),
        &[],
    )
    .unwrap()
}

/// Core repro: overloaded function templates `read<T>` and `read<T, A>` live in
/// `legacy::endian` while the enum argument `endianness` lives in `legacy`, so
/// `legacy::endian` is NOT in the call's associated namespace set `{legacy}`
/// (`[basic.lookup.argdep]/3`, `[basic.lookup.unqual]`, `[namespace.qual]`,
/// `[over.match.best]`, `[temp.arg.explicit]`).
///
/// Tests plain qualification, in-place opening split moving both overloads,
/// and keeping the call unqualified (refused with `HiddenEntity`).
#[test]
fn non_associated_callee_namespace_template_id_overloads_certify_and_run() {
    let src = "\
namespace legacy {
enum class endianness { little, big };
namespace endian {
template <typename T>
inline T read(const void *p, endianness e) {
  return static_cast<T>(e == endianness::little ? (p ? 10 : 1) : 2);
}
template <typename T, int Align>
inline T read(const void *p, endianness e) {
  return static_cast<T>(Align + (p ? 100 : 0) + (e == endianness::big ? 1 : 0));
}
inline unsigned short read16le(const void *p) {
  return read<unsigned short>(p, endianness::little);
}
}
}
int main() {
  int x = 0;
  return legacy::endian::read16le(&x) == 10 ? 0 : 1;
}
";
    for (rooted, expected) in [(true, "::legacy::endian::"), (false, "legacy::endian::")] {
        assert_eq!(
            qualify_std(src, "read<unsigned short>", &["legacy", "endian"], rooted, "-std=c++20")
                .as_deref(),
            Ok(expected)
        );
        verify_positive(src, "read<unsigned short>", expected, "-std=c++20");
    }

    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("split.cpp", ENDIAN_SPLIT_SRC);
        let (unrooted, rooted) =
            parse_std_compat(&path, ENDIAN_SPLIT_SRC, "-std=c++20", compat, |fe, _, _| {
                let ast = fe.ast;
                let s = endian_split_session(
                    fe,
                    &[
                        (None, Some("inline unsigned short read16le"), SplitSide::Moved),
                        (Some("inline unsigned short read16le"), None, SplitSide::Retained),
                    ],
                );
                let call =
                    row(fe, ENDIAN_SPLIT_SRC.rfind("read<unsigned short>").unwrap(), RefRole::Expr);
                let target = s.projected_ref_owner(call).unwrap();
                let tu = NsRef::Real(ast.tu);
                assert_eq!(
                    respell_admissible(&s, call, 0, tu, false),
                    Err(RequalReason::QualifierUnstable)
                );
                let u1 = requal_admissible(&s, call, target, false).unwrap();
                assert_eq!(respell_admissible(&s, call, 0, target, false).unwrap(), u1);
                assert_eq!(respell_admissible_projected(&s, call, 0, false).unwrap(), u1);
                let r1 = requal_admissible(&s, call, target, true).unwrap();
                assert_eq!(respell_admissible(&s, call, 0, target, true).unwrap(), r1);
                assert_eq!(respell_admissible_projected(&s, call, 0, true).unwrap(), r1);
                (spell(ast, &u1, false), spell(ast, &r1, true))
            });
        assert_eq!(unrooted, "acme::endian::");
        assert_eq!(rooted, "::acme::endian::");
        let moved = ENDIAN_SPLIT_SRC
            .replace("namespace legacy::endian {", "namespace acme::endian {")
            .replace(
                "inline unsigned short read16le",
                "}\nnamespace legacy::endian {\ninline unsigned short read16le",
            );
        let negative = scratch.write("unchanged-call.cpp", &moved);
        clang_std(&negative, "-std=c++20", compat, false);
        for prefix in [&unrooted, &rooted] {
            let edited = moved.replace(
                "return read<unsigned short>(p, legacy::endianness::little);",
                &format!("return {prefix}read<unsigned short>(p, legacy::endianness::little);"),
            );
            let applied = Scratch::new();
            let edited_path = applied.write("edited.cpp", &edited);
            parse_std_compat(&edited_path, &edited, "-std=c++20", compat, |_, _, _| {});
            clang_std(&edited_path, "-std=c++20", compat, true);
        }
    }
}

/// Subset split moving only the selected `read<T>` certifies (`[over.match.best]`),
/// while moving only the losing `read<T, Align>` refuses with `QualifierUnstable`.
#[test]
fn non_associated_callee_namespace_subset_and_loser_only_splits() {
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("split.cpp", ENDIAN_SPLIT_SRC);
        parse_std_compat(&path, ENDIAN_SPLIT_SRC, "-std=c++20", compat, |fe, _, _| {
            let ast = fe.ast;
            let s = endian_split_session(
                fe,
                &[
                    (None, Some("template <typename T, int Align>"), SplitSide::Moved),
                    (Some("template <typename T, int Align>"), None, SplitSide::Retained),
                ],
            );
            let call =
                row(fe, ENDIAN_SPLIT_SRC.rfind("read<unsigned short>").unwrap(), RefRole::Expr);
            let target = s.projected_ref_owner(call).unwrap();
            let r = requal_admissible(&s, call, target, true).unwrap();
            assert_eq!(spell(ast, &r, true), "::acme::endian::");
        });

        parse_std_compat(&path, ENDIAN_SPLIT_SRC, "-std=c++20", compat, |fe, _, _| {
            let ast = fe.ast;
            let s = endian_split_session(
                fe,
                &[
                    (None, Some("template <typename T, int Align>"), SplitSide::Retained),
                    (
                        Some("template <typename T, int Align>"),
                        Some("inline unsigned short read16le"),
                        SplitSide::Moved,
                    ),
                    (Some("inline unsigned short read16le"), None, SplitSide::Retained),
                ],
            );
            let call =
                row(fe, ENDIAN_SPLIT_SRC.rfind("read<unsigned short>").unwrap(), RefRole::Expr);
            let legacy_endian = ns(ast, &["legacy", "endian"]);
            let moved_owner = ast
                .lookup_local(legacy_endian, name(ast, "read"))
                .iter_ordinary()
                .filter_map(|d| s.projected_owner(d).ok())
                .find(|&ns_ref| matches!(ns_ref, NsRef::New(_)))
                .expect("moved namespace");
            assert_eq!(
                requal_admissible(&s, call, moved_owner, true),
                Err(RequalReason::QualifierUnstable)
            );
        });
    }
}

/// Explicit template arguments (`read<unsigned short>(p, e)`) in both C++17 and
/// C++20 (`[temp.arg.explicit]`, `[basic.lookup.argdep]`, P0846R0):
/// - Positive: non-associated overloaded templates certify in both C++17 and C++20.
/// - Negative: gaining a more specialized template in the target refuses in both
///   C++17 and C++20, and clang confirms the forced edit flips the exit code.
/// - C++20 P0846R0: pure ADL template-id and non-template ordinary + ADL
///   template certify into the associated namespace (and a combined facade),
///   and refuse namespaces that drop the template or add a better template.
#[test]
fn explicit_template_args_cxx17_and_cxx20_certify_and_refuse_gained_overload() {
    let src = "\
namespace other {
enum class endianness { little, big };
}
namespace legacy {
template <typename T>
constexpr T read(const void *, other::endianness) { return static_cast<T>(1); }
template <typename T, int Align>
constexpr T read(const void *, other::endianness) { return static_cast<T>(2); }
}
namespace gained {
using namespace legacy;
template <typename T>
constexpr T read(const char *, other::endianness) { return static_cast<T>(9); }
}
namespace legacy {
constexpr unsigned short read16(const char *p) {
  return read<unsigned short>(p, other::endianness::little);
}
}
int main() {
  const char buf[2] = {};
  return legacy::read16(buf) == 1 ? 0 : 1;
}
";
    for std_flag in ["-std=c++17", "-std=c++20"] {
        assert_eq!(
            qualify_std(src, "read<unsigned short>", &["legacy"], true, std_flag).as_deref(),
            Ok("::legacy::"),
            "{std_flag}"
        );
        verify_positive(src, "read<unsigned short>", "::legacy::", std_flag);

        assert_eq!(
            qualify_std(src, "read<unsigned short>", &["gained"], true, std_flag),
            Err(RequalReason::QualifierUnstable),
            "{std_flag}"
        );
        verify_negative_flips_or_rejects(src, "read<unsigned short>", "::gained::", std_flag);
    }

    // C++20 P0846R0: ordinary lookup finds only a non-template `read`, while ADL
    // finds `assoc::read<T>`. Both `::assoc::` and `::combined::` certify, while
    // `::legacy::` (lacks the template) and `::hijack::` (adds a better template)
    // refuse.
    let p0846 = "\
namespace assoc {
struct Tag {};
template <typename T>
constexpr int read(const void *, Tag) { return 1; }
}
namespace legacy {
constexpr int read(int) { return 5; }
}
namespace combined {
using namespace assoc;
using namespace legacy;
}
namespace hijack {
using namespace assoc;
template <typename T>
constexpr int read(const char *, assoc::Tag) { return 9; }
}
namespace legacy {
constexpr int call_it(const char *p, assoc::Tag t) {
  return read<int>(p, t);
}
}
int main() {
  const char buf[2] = {};
  return legacy::call_it(buf, {}) == 1 ? 0 : 1;
}
";
    assert_eq!(
        qualify_std(p0846, "read<int>", &["assoc"], true, "-std=c++20").as_deref(),
        Ok("::assoc::")
    );
    verify_positive(p0846, "read<int>", "::assoc::", "-std=c++20");

    assert_eq!(
        qualify_std(p0846, "read<int>", &["combined"], true, "-std=c++20").as_deref(),
        Ok("::combined::")
    );
    verify_positive(p0846, "read<int>", "::combined::", "-std=c++20");

    assert_eq!(
        qualify_std(p0846, "read<int>", &["legacy"], true, "-std=c++20"),
        Err(RequalReason::QualifierUnstable)
    );
    verify_negative_flips_or_rejects(p0846, "read<int>", "::legacy::", "-std=c++20");

    assert_eq!(
        qualify_std(p0846, "read<int>", &["hijack"], true, "-std=c++20"),
        Err(RequalReason::QualifierUnstable)
    );
    verify_negative_flips_or_rejects(p0846, "read<int>", "::hijack::", "-std=c++20");
}

/// Already-qualified call `legacy::read<unsigned short>(p, e)` where `legacy` is
/// not an associated namespace (`[basic.lookup.argdep]/1`, `[namespace.qual]`):
/// respelling across an opening rename (`with_retained_openings`) certifies and
/// runs cleanly.
#[test]
fn already_qualified_non_associated_call_respells_across_rename() {
    let src = "\
namespace other {
enum class endianness { little, big };
template <typename T>
constexpr T read(const char *, endianness) { return static_cast<T>(9); }
}
namespace legacy {
template <typename T>
constexpr T read(const void *, other::endianness) { return static_cast<T>(1); }
template <typename T, int Align>
constexpr T read(const void *, other::endianness) { return static_cast<T>(2); }
}
constexpr unsigned short read16(const char *p) {
  return legacy::read<unsigned short>(p, other::endianness::little);
}
int main() {
  const char buf[2] = {};
  return read16(buf) == 1 ? 0 : 1;
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("qual.cpp", src);
        let (unrooted, rooted) = parse_std_compat(&path, src, "-std=c++20", compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let opening =
                ast.namespace_defs().find(|n| ast.first(n.decl) == legacy).expect("legacy opening");
            let s = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening.decl],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let r = row(fe, src.rfind("read<unsigned short>").unwrap(), RefRole::Expr);
            let target = s.projected_ref_owner(r).unwrap();
            let u = respell_admissible(&s, r, 1, target, false).unwrap();
            let rt = respell_admissible(&s, r, 1, target, true).unwrap();
            assert_eq!(respell_admissible_projected(&s, r, 1, true).unwrap(), rt);
            (spell(ast, &u, false), spell(ast, &rt, true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");
        for prefix in [&unrooted, &rooted] {
            let renamed_src = src
                .replace("namespace legacy", "namespace acme")
                .replace("legacy::read<unsigned short>", &format!("{prefix}read<unsigned short>"));
            let renamed_path = scratch.write("renamed.cpp", &renamed_src);
            parse_std_compat(&renamed_path, &renamed_src, "-std=c++20", compat, |_, _, _| {});
            clang_std(&renamed_path, "-std=c++20", compat, true);
        }
    }
}

/// Already-qualified call inside a split opening (`with_split_segments`):
/// respelling to the moved namespace certifies, while removing `legacy::` to
/// make the call unqualified refuses with `HiddenEntity` because unqualifying
/// activates ADL and lets `other::read` hijack overload resolution.
#[test]
fn already_qualified_non_associated_call_split_and_refuses_unqualify_to_adl() {
    let inside_src = "\
namespace other {
enum class endianness { little, big };
template <typename T>
constexpr T read(const char *, endianness) { return static_cast<T>(9); }
}
namespace legacy {
template <typename T>
constexpr T read(const void *, other::endianness) { return static_cast<T>(1); }
template <typename T, int Align>
constexpr T read(const void *, other::endianness) { return static_cast<T>(2); }
constexpr unsigned short read16(const char *p) {
  return legacy::read<unsigned short>(p, other::endianness::little);
}
}
int main() {
  const char buf[2] = {};
  return legacy::read16(buf) == 1 ? 0 : 1;
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let inside_path = scratch.write("inside.cpp", inside_src);
        parse_std_compat(&inside_path, inside_src, "-std=c++20", compat, |fe, _, _| {
            let ast = fe.ast;
            let s = session(fe);
            let r = row(fe, inside_src.rfind("read<unsigned short>").unwrap(), RefRole::Expr);
            assert_eq!(
                respell_admissible(&s, r, 1, NsRef::Real(ast.tu), false),
                Err(RequalReason::HiddenEntity)
            );
            let legacy = ns(ast, &["legacy"]);
            let opening =
                ast.namespace_defs().find(|n| ast.first(n.decl) == legacy).expect("legacy opening");
            let cut = fe.sm.loc(
                fe.main_file.unwrap(),
                u32::try_from(inside_src.find("constexpr unsigned short read16").unwrap()).unwrap(),
            );
            let segments = [
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let split_s = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening.decl],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let p = respell_admissible_projected(&split_s, r, 1, true).unwrap();
            assert_eq!(spell(ast, &p, true), "::acme::");
        });
        let unqual_src = inside_src.replace("legacy::read<unsigned short>", "read<unsigned short>");
        let orig_code = clang_exit_code_std(&inside_path, "-std=c++20", compat);
        let unqual_path = scratch.write("unqual.cpp", &unqual_src);
        let unqual_code = clang_exit_code_std(&unqual_path, "-std=c++20", compat);
        if orig_code.is_some() {
            assert_eq!(orig_code, Some(0));
            assert_eq!(unqual_code, Some(1));
        }
    }
}

/// Unqualified call where ADL contributed the better-matching candidate (or
/// `how == Both` with a non-associated sibling overload):
/// - Qualifying to the non-associated namespace drops the ADL winner -> MUST refuse.
/// - Qualifying to the associated namespace keeps the winner -> certifies.
/// - Qualifying to a combined facade containing both ordinary and ADL candidates
///   -> certifies (subset of `U ∪ A`).
/// - When `legacy` has `using other::pick;` (`how == Both`) plus a losing
///   `legacy::pick`, qualifying to `::legacy::` certifies because `legacy::pick`
///   was in `U`.
#[test]
fn adl_winner_dropped_refuses_and_both_or_combined_certifies() {
    let src = "\
namespace other {
struct Tag {};
constexpr int pick(const char *, Tag) { return 1; }
}
namespace legacy {
constexpr int pick(const void *, other::Tag) { return 2; }
}
namespace combined {
using namespace other;
using namespace legacy;
}
namespace legacy {
constexpr int run(const char *p, other::Tag t) { return pick(p, t); }
}
int main() {
  const char buf[2] = {};
  return legacy::run(buf, {}) == 1 ? 0 : 1;
}
";
    // Dropping ADL winner `other::pick` by qualifying with `::legacy::` MUST refuse.
    assert_eq!(
        qualify_std(src, "pick(p, t)", &["legacy"], true, "-std=c++20"),
        Err(RequalReason::QualifierUnstable)
    );
    verify_negative_flips_or_rejects(src, "pick(p, t)", "::legacy::", "-std=c++20");

    // Keeping ADL winner via `::other::` or `::combined::` certifies.
    assert_eq!(
        qualify_std(src, "pick(p, t)", &["other"], true, "-std=c++20").as_deref(),
        Ok("::other::")
    );
    verify_positive(src, "pick(p, t)", "::other::", "-std=c++20");

    assert_eq!(
        qualify_std(src, "pick(p, t)", &["combined"], true, "-std=c++20").as_deref(),
        Ok("::combined::")
    );
    verify_positive(src, "pick(p, t)", "::combined::", "-std=c++20");

    // `how == Both`: `legacy` imports `other::pick` via using-declaration AND
    // declares its own losing `legacy::pick`.
    let both_src = "\
namespace other {
struct Tag {};
constexpr int pick(const char *, Tag) { return 1; }
}
namespace legacy {
using other::pick;
constexpr int pick(const void *, other::Tag) { return 2; }
constexpr int run(const char *p, other::Tag t) { return pick(p, t); }
}
int main() {
  const char buf[2] = {};
  return legacy::run(buf, {}) == 1 ? 0 : 1;
}
";
    assert_eq!(
        qualify_std(both_src, "pick(p, t)", &["legacy"], true, "-std=c++20").as_deref(),
        Ok("::legacy::")
    );
    verify_positive(both_src, "pick(p, t)", "::legacy::", "-std=c++20");
    assert_eq!(
        qualify_std(both_src, "pick(p, t)", &["other"], true, "-std=c++20").as_deref(),
        Ok("::other::")
    );
    verify_positive(both_src, "pick(p, t)", "::other::", "-std=c++20");
}

/// Hidden friends (`[namespace.memdef]/3`, `[basic.lookup.argdep]/4.2`):
/// - When a hidden friend in an associated class won over non-associated
///   ordinary overloads, qualifying MUST refuse with `HiddenEntity` (and clang
///   confirms the forced edit silently flips to the namespace overload).
/// - When a hidden friend lost to a non-associated namespace overload that has
///   sibling overloads in the same non-associated namespace, qualifying certifies.
#[test]
fn hidden_friends_winner_refuses_and_loser_admits_with_non_associated_siblings() {
    let friend_wins = "\
namespace other {
struct Tag {
  friend constexpr int handle(const char *, Tag) { return 1; }
};
}
namespace legacy {
constexpr int handle(const void *, other::Tag) { return 2; }
constexpr int handle(const void *, other::Tag, int) { return 3; }
constexpr int run(const char *p, other::Tag t) { return handle(p, t); }
}
int main() {
  const char buf[2] = {};
  return legacy::run(buf, {}) == 1 ? 0 : 1;
}
";
    assert_eq!(
        qualify_std(friend_wins, "handle(p, t)", &["legacy"], true, "-std=c++20"),
        Err(RequalReason::HiddenEntity)
    );
    verify_negative_flips_or_rejects(friend_wins, "handle(p, t)", "::legacy::", "-std=c++20");

    let friend_loses = "\
namespace other {
struct Tag {
  friend constexpr int handle(const void *, Tag) { return 2; }
};
}
namespace legacy {
constexpr int handle(const char *, other::Tag) { return 1; }
constexpr int handle(const char *, other::Tag, int) { return 3; }
constexpr int run(const char *p, other::Tag t) { return handle(p, t); }
}
int main() {
  const char buf[2] = {};
  return legacy::run(buf, {}) == 1 ? 0 : 1;
}
";
    assert_eq!(
        qualify_std(friend_loses, "handle(p, t)", &["legacy"], true, "-std=c++20").as_deref(),
        Ok("::legacy::")
    );
    verify_positive(friend_loses, "handle(p, t)", "::legacy::", "-std=c++20");
}

/// Associated namespaces of template arguments (`Wrap<other::Tag>`,
/// `[basic.lookup.argdep]/3.2`):
/// - Negative: `other::f` wins via the template argument's associated namespace
///   -> qualifying to `::legacy::` MUST refuse.
/// - Positive: `legacy::f` wins over a losing `other::f` and has a non-associated
///   sibling overload in `legacy` -> qualifying to `::legacy::` certifies.
#[test]
fn associated_namespace_of_template_argument_soundness() {
    let tpl_arg_wins = "\
namespace wrap_ns {
template <typename T> struct Wrap {};
}
namespace other {
struct Tag {};
constexpr int process(const char *, wrap_ns::Wrap<Tag>) { return 1; }
}
namespace legacy {
constexpr int process(const void *, wrap_ns::Wrap<other::Tag>) { return 2; }
constexpr int process(const void *, wrap_ns::Wrap<other::Tag>, int) { return 3; }
constexpr int run(const char *p, wrap_ns::Wrap<other::Tag> w) { return process(p, w); }
}
int main() {
  const char buf[2] = {};
  return legacy::run(buf, {}) == 1 ? 0 : 1;
}
";
    assert_eq!(
        qualify_std(tpl_arg_wins, "process(p, w)", &["legacy"], true, "-std=c++20"),
        Err(RequalReason::QualifierUnstable)
    );
    verify_negative_flips_or_rejects(tpl_arg_wins, "process(p, w)", "::legacy::", "-std=c++20");

    let tpl_arg_loses = "\
namespace wrap_ns {
template <typename T> struct Wrap {};
}
namespace other {
struct Tag {};
constexpr int process(const void *, wrap_ns::Wrap<Tag>) { return 2; }
}
namespace legacy {
constexpr int process(const char *, wrap_ns::Wrap<other::Tag>) { return 1; }
constexpr int process(const char *, wrap_ns::Wrap<other::Tag>, int) { return 3; }
constexpr int run(const char *p, wrap_ns::Wrap<other::Tag> w) { return process(p, w); }
}
int main() {
  const char buf[2] = {};
  return legacy::run(buf, {}) == 1 ? 0 : 1;
}
";
    assert_eq!(
        qualify_std(tpl_arg_loses, "process(p, w)", &["legacy"], true, "-std=c++20").as_deref(),
        Ok("::legacy::")
    );
    verify_positive(tpl_arg_loses, "process(p, w)", "::legacy::", "-std=c++20");
}

/// Inline namespaces in a non-associated callee namespace (`[namespace.def]/7`,
/// `[basic.lookup.unqual]`, `[namespace.qual]`):
/// - Positive: overloads in `legacy::v1` (inline) called from `legacy` certify
///   under both `::legacy::` and `::legacy::v1::`.
/// - Negative: call inside `legacy::v1` stops unqualified lookup at `v1` and
///   never sees a better overload in sibling inline namespace `legacy::v2`;
///   qualifying to `::legacy::` exposes `v2` and MUST refuse with
///   `QualifierUnstable` (while `::legacy::v1::` certifies).
#[test]
fn inline_namespaces_in_non_associated_callee_namespace() {
    let pos = "\
namespace other {
enum class E { a };
}
namespace legacy {
inline namespace v1 {
template <typename T>
constexpr T read(const void *, other::E) { return static_cast<T>(1); }
template <typename T, int Align>
constexpr T read(const void *, other::E) { return static_cast<T>(2); }
}
constexpr int run(const void *p) { return read<int>(p, other::E::a); }
}
int main() { return legacy::run(nullptr) == 1 ? 0 : 1; }
";
    assert_eq!(
        qualify_std(pos, "read<int>", &["legacy"], true, "-std=c++20").as_deref(),
        Ok("::legacy::")
    );
    verify_positive(pos, "read<int>", "::legacy::", "-std=c++20");
    assert_eq!(
        qualify_std(pos, "read<int>", &["legacy", "v1"], true, "-std=c++20").as_deref(),
        Ok("::legacy::v1::")
    );
    verify_positive(pos, "read<int>", "::legacy::v1::", "-std=c++20");

    let sibling_inline = "\
namespace other {
enum class E { a };
}
namespace legacy {
inline namespace v1 {
template <typename T>
constexpr T read(const void *, other::E) { return static_cast<T>(1); }
}
inline namespace v2 {
template <typename T>
constexpr T read(const char *, other::E) { return static_cast<T>(2); }
}
inline namespace v1 {
constexpr int run(const char *p) { return read<int>(p, other::E::a); }
}
}
int main() {
  const char buf[2] = {};
  return legacy::run(buf) == 1 ? 0 : 1;
}
";
    assert_eq!(
        qualify_std(sibling_inline, "read<int>", &["legacy"], true, "-std=c++20"),
        Err(RequalReason::QualifierUnstable)
    );
    verify_negative_flips_or_rejects(sibling_inline, "read<int>", "::legacy::", "-std=c++20");

    assert_eq!(
        qualify_std(sibling_inline, "read<int>", &["legacy", "v1"], true, "-std=c++20").as_deref(),
        Ok("::legacy::v1::")
    );
    verify_positive(sibling_inline, "read<int>", "::legacy::v1::", "-std=c++20");
}

/// `using`-directives (`[namespace.qual]/2`, `[namespace.udir]`) and
/// `using`-declaration shadow preservation (`[dcl.fct.default]/9`):
/// - Target namespace with `using namespace legacy;` only -> certifies.
/// - Target namespace with `using namespace legacy; using namespace aux;` where
///   `aux` adds a better overload -> refuses with `QualifierUnstable`.
/// - Late default argument added to `a::f` after `using a::f;` in `b`:
///   qualifying to `::b::` preserves the `UsingShadow` key and certifies;
///   bypassing the shadow to `::a::` exposes the late default argument and
///   refuses with `QualifierUnstable` (clang confirms forced `::a::` flips the
///   return value).
/// - Block-scope `using namespace legacy;` leaves pre-edit unqualified lookup
///   unanswerable and fails closed with `QualifierUnstable`.
#[test]
fn using_directives_and_using_decl_shadow_late_default_arg_soundness() {
    let directives = "\
namespace other {
enum class E { a };
}
namespace legacy {
template <typename T>
constexpr T read(const void *, other::E) { return static_cast<T>(1); }
template <typename T, int Align>
constexpr T read(const void *, other::E) { return static_cast<T>(2); }
}
namespace aux {
template <typename T>
constexpr T read(const char *, other::E) { return static_cast<T>(9); }
}
namespace clean_facade {
using namespace legacy;
}
namespace polluted_facade {
using namespace legacy;
using namespace aux;
}
namespace legacy {
constexpr int run(const char *p) { return read<int>(p, other::E::a); }
}
int main() {
  const char buf[2] = {};
  return legacy::run(buf) == 1 ? 0 : 1;
}
";
    assert_eq!(
        qualify_std(directives, "read<int>", &["clean_facade"], true, "-std=c++20").as_deref(),
        Ok("::clean_facade::")
    );
    verify_positive(directives, "read<int>", "::clean_facade::", "-std=c++20");

    assert_eq!(
        qualify_std(directives, "read<int>", &["polluted_facade"], true, "-std=c++20"),
        Err(RequalReason::QualifierUnstable)
    );
    verify_negative_flips_or_rejects(directives, "read<int>", "::polluted_facade::", "-std=c++20");

    // Late default argument added after `using a::f;` (`[dcl.fct.default]/9`):
    // `b::g` sees only the shadow without the default argument and calls `f(S, long)`;
    // `::a::f(s, 0)` would see the late default argument and call `f(S, int, int = 0)`.
    let late_default = "\
namespace other {
struct S {};
}
namespace a {
constexpr int f(other::S, long) { return 1; }
constexpr int f(other::S, int, int) { return 2; }
}
namespace b {
using a::f;
}
namespace a {
constexpr int f(other::S, int, int = 0);
}
namespace b {
constexpr int g(other::S s) { return f(s, 0); }
}
int main() { return b::g({}) == 1 ? 0 : 1; }
";
    assert_eq!(
        qualify_std(late_default, "f(s, 0)", &["b"], true, "-std=c++20").as_deref(),
        Ok("::b::")
    );
    verify_positive(late_default, "f(s, 0)", "::b::", "-std=c++20");

    assert_eq!(
        qualify_std(late_default, "f(s, 0)", &["a"], true, "-std=c++20"),
        Err(RequalReason::QualifierUnstable)
    );
    verify_negative_flips_or_rejects(late_default, "f(s, 0)", "::a::", "-std=c++20");

    // Block-scope `using namespace legacy;`: pre-edit unqualified lookup is
    // unanswerable (`[namespace.udir]`), so the non-associated sibling fails closed.
    let block_udir = "\
namespace other {
enum class E { a };
}
namespace legacy {
template <typename T>
constexpr T read(const void *, other::E) { return static_cast<T>(1); }
template <typename T, int Align>
constexpr T read(const void *, other::E) { return static_cast<T>(2); }
}
int run(const void *p) {
  using namespace legacy;
  return read<int>(p, other::E::a);
}
int main() { return run(nullptr) == 1 ? 0 : 1; }
";
    assert_eq!(
        qualify_std(block_udir, "read<int>", &["legacy"], true, "-std=c++20"),
        Err(RequalReason::QualifierUnstable)
    );
}
