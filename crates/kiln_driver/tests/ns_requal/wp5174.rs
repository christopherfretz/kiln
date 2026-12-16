//! WP-5174: as-written verification for `RefRole::Operator`
//! (`[over.match.oper]/3-4`, `[basic.lookup.argdep]`) and `RefRole::UdSuffix`
//! (`[lex.ext]`, `[over.literal]`) across split and counterfactual sessions.

use std::process::Command;

use kiln_ast::names::OverloadedOperator;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, RequalReason, RequalSession, SplitSide,
    requal_admissible, respell_admissible, respell_admissible_projected,
};
use kiln_source::Loc;

use super::*;

use RequalReason as R;

/// Compiles `src` with `clang++-{compat} -std=c++20` and runs the binary when
/// `expect_exit` is `Some(code)`, or asserts compilation fails when `None`.
fn clang_check(compat: u8, src: &str, expect_exit: Option<i32>) {
    let scratch = Scratch::new();
    let path = scratch.write("edited.cpp", src);
    let exe = path.with_extension(format!("c{compat}.run"));
    let compiler = format!("clang++-{compat}");
    let output = match Command::new(&compiler)
        .args(["-std=c++20"])
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("{compiler}: {e}"),
    };
    match expect_exit {
        Some(expected) => {
            assert!(
                output.status.success(),
                "{compiler} rejected expected-valid edit:\n{}\n--- source ---\n{src}",
                String::from_utf8_lossy(&output.stderr)
            );
            let status = Command::new(&exe).status().unwrap();
            assert_eq!(
                status.code(),
                Some(expected),
                "{compiler} exit code mismatch:\n--- source ---\n{src}"
            );
        }
        None => {
            assert!(
                !output.status.success(),
                "{compiler} accepted expected-invalid edit:\n--- source ---\n{src}"
            );
        }
    }
}

fn loc_of(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    let off = src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
}

fn legacy_openings(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    let ast = fe.ast;
    let legacy = ast.symbols().intern("legacy");
    ast.namespace_defs()
        .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy) && n.parent == ast.tu)
        .map(|n| n.decl)
        .collect()
}

/// Unqualified non-member operator found through a `using`-directive
/// (`[over.match.oper]/3.2`):
/// - Paired directive outside `legacy`'s tree (`namespace app`) certifies
///   as-written (`Ok(vec![])`) on `respell_admissible`,
///   `respell_admissible_projected(..., 0, false)`, and `requal_admissible`.
/// - Missing paired directive or a directive placed only inside the moved tree
///   refuses with `QualifierUnstable`.
/// - Non-as-written requests (`rooted == true`, `replaced > 0`, or non-TU
///   target) refuse with `NoNameToken`.
#[test]
#[allow(clippy::too_many_lines, reason = "checks lookup, requal, and clang 19/22 parity")]
fn unqualified_operator_paired_directive_outside_vs_missing_and_inside_tree() {
    let src = concat!(
        "namespace types { struct S { int v; }; }\n",
        "namespace legacy { namespace ops {\n",
        "  inline int operator+(types::S a, types::S b) { return a.v + b.v; }\n",
        "} }\n",
        "namespace legacy { namespace ops { int anchor; } }\n",
        "namespace app {\n",
        "  using namespace legacy::ops;\n",
        "  int run(types::S a, types::S b) { return a + b; }\n",
        "}\n",
        "namespace legacy {\n",
        "  using namespace ops;\n",
        "  int inside(types::S a, types::S b) { return a + b; }\n",
        "}\n",
    );
    let main_app = "\nint main() { return app::run({19}, {23}) == 42 ? 0 : 1; }\n";
    let main_inside = "\nint main() { return legacy::inside({19}, {23}) == 42 ? 0 : 1; }\n";

    for compat in [19u8, 22u8] {
        let scratch = Scratch::new();
        let path = scratch.write("op_udir.cpp", src);
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let ops = ast.symbols().intern("ops");
            let openings = legacy_openings(fe);
            let moved_opening = openings[0];

            let app_plus = row(
                fe,
                src.find("int run(types::S a, types::S b) { return a + b; }").unwrap()
                    + "int run(types::S a, types::S b) { return a ".len(),
                RefRole::Operator,
            );
            let inside_plus = row(
                fe,
                src.find("int inside(types::S a, types::S b) { return a + b; }").unwrap()
                    + "int inside(types::S a, types::S b) { return a ".len(),
                RefRole::Operator,
            );

            // (a) Paired directive in `app` (outside `legacy`'s tree):
            let paired_path = [acme, ops];
            let paired = AddedUsingDirective {
                at: loc_of(fe, src, "  int run("),
                written: &paired_path,
                rooted: true,
                target: &paired_path,
                guard: false,
                at_boundary: None,
            };
            let with_paired = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[moved_opening],
                acme,
                &[paired],
            )
            .unwrap();
            assert_eq!(respell_admissible(&with_paired, app_plus, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible_projected(&with_paired, app_plus, 0, false), Ok(vec![]));
            assert_eq!(requal_admissible(&with_paired, app_plus, tu, false), Ok(vec![]));
            // Non-as-written requests must refuse with NoNameToken.
            let proj_owner = with_paired.projected_ref_owner(app_plus).unwrap();
            assert_eq!(
                respell_admissible_projected(&with_paired, app_plus, 0, true),
                Err(R::NoNameToken)
            );
            assert_eq!(
                respell_admissible_projected(&with_paired, app_plus, 1, false),
                Err(R::NoNameToken)
            );
            assert_eq!(
                respell_admissible(&with_paired, app_plus, 0, proj_owner, false),
                Err(R::NoNameToken)
            );
            assert_eq!(
                requal_admissible(&with_paired, app_plus, proj_owner, true),
                Err(R::NoNameToken)
            );
            // `legacy::inside` has no paired directive reaching it -> refuses.
            assert_eq!(
                respell_admissible(&with_paired, inside_plus, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible_projected(&with_paired, inside_plus, 0, false),
                Err(R::QualifierUnstable)
            );

            // (b) No paired directive at all: both sites refuse.
            let no_dir =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[moved_opening], acme, &[])
                    .unwrap();
            assert_eq!(
                respell_admissible_projected(&no_dir, app_plus, 0, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible_projected(&no_dir, inside_plus, 0, false),
                Err(R::QualifierUnstable)
            );

            // (c) Directive placed inside `legacy`'s tree (before `inside`) keeps
            // `legacy::inside` working, but does not reach `app::run` (which nominates
            // `legacy::ops`, not `legacy`).
            let in_legacy = AddedUsingDirective {
                at: loc_of(fe, src, "int inside("),
                written: &paired_path,
                rooted: true,
                target: &paired_path,
                guard: false,
                at_boundary: None,
            };
            let only_in_legacy = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[moved_opening],
                acme,
                &[in_legacy],
            )
            .unwrap();
            assert_eq!(
                respell_admissible_projected(&only_in_legacy, app_plus, 0, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible_projected(&only_in_legacy, inside_plus, 0, false),
                Ok(vec![])
            );

            // (d) Directive placed inside the moved opening does not reach either
            // `app::run` or `legacy::inside`.
            let inside_moved = AddedUsingDirective {
                at: loc_of(fe, src, "inline int operator+"),
                written: &paired_path,
                rooted: true,
                target: &paired_path,
                guard: false,
                at_boundary: None,
            };
            let only_inside_moved = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[moved_opening],
                acme,
                &[inside_moved],
            )
            .unwrap();
            assert_eq!(
                respell_admissible_projected(&only_inside_moved, app_plus, 0, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible_projected(&only_inside_moved, inside_plus, 0, false),
                Err(R::QualifierUnstable)
            );
        });

        let moved_src = src.replacen(
            "namespace legacy { namespace ops {",
            "namespace acme { namespace ops {",
            1,
        );
        let with_paired_app = moved_src
            .replace("  int run(", "  using namespace ::acme::ops;\n  int run(")
            .replace(
                "namespace legacy {\n  using namespace ops;\n  int inside(types::S a, types::S b) { return a + b; }\n}\n",
                "",
            );
        clang_check(compat, &format!("{with_paired_app}{main_app}"), Some(0));
        clang_check(compat, &format!("{moved_src}{main_app}"), None);
        clang_check(compat, &format!("{moved_src}{main_inside}"), None);
    }
}

/// User-defined literal suffixes (`[lex.ext]`, `[over.literal]`):
/// - Integer (`4_km`), string (`"abc"_len`), and literal operator template
///   (`101_cnt`) certify with a paired directive outside the moved tree, and
///   refuse without one.
/// - Moving a class together with `operator""_km` WITHOUT a directive still
///   refuses: UDL lookup never performs ADL (`[lex.ext]`).
#[test]
#[allow(clippy::too_many_lines, reason = "checks lookup, requal, and clang 19/22 parity")]
fn ud_suffix_paired_directive_outside_vs_missing_and_no_adl() {
    let src = concat!(
        "namespace legacy { namespace lit {\n",
        "  constexpr int operator\"\"_km(unsigned long long n) { return int(n * 1000); }\n",
        "  constexpr int operator\"\"_len(const char*, decltype(sizeof(0)) n) { return int(n); }\n",
        "  template<char... Cs> constexpr int operator\"\"_cnt() { return int(sizeof...(Cs)); }\n",
        "} }\n",
        "namespace legacy { namespace lit { int anchor; } }\n",
        "namespace app {\n",
        "  using namespace legacy::lit;\n",
        "  int run() { return 4_km + \"abc\"_len + 101_cnt; }\n",
        "}\n",
        "namespace legacy {\n",
        "  struct Tag {};\n",
        "  constexpr int operator\"\"_tag(unsigned long long n) { return int(n); }\n",
        "}\n",
        "using namespace legacy;\n",
        "int via_tag(legacy::Tag) { return 7_tag; }\n",
    );

    for compat in [19u8, 22u8] {
        let scratch = Scratch::new();
        let path = scratch.write("udl.cpp", src);
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let lit = ast.symbols().intern("lit");
            let openings = legacy_openings(fe);
            let lit_opening = openings[0];
            let tag_opening = openings[2];

            let km_row = row(fe, src.find("4_km").unwrap() + 1, RefRole::UdSuffix);
            let len_row =
                row(fe, src.find("\"abc\"_len").unwrap() + "\"abc\"".len(), RefRole::UdSuffix);
            let cnt_row = row(fe, src.find("101_cnt").unwrap() + 3, RefRole::UdSuffix);
            let tag_row = row(fe, src.find("7_tag").unwrap() + 1, RefRole::UdSuffix);

            // (a) Paired directive for `acme::lit` in `app`: all 3 UDL forms certify.
            let lit_path = [acme, lit];
            let paired = AddedUsingDirective {
                at: loc_of(fe, src, "  int run()"),
                written: &lit_path,
                rooted: true,
                target: &lit_path,
                guard: false,
                at_boundary: None,
            };
            let with_paired = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[lit_opening],
                acme,
                &[paired],
            )
            .unwrap();
            for udl in [km_row, len_row, cnt_row] {
                assert_eq!(respell_admissible(&with_paired, udl, 0, tu, false), Ok(vec![]));
                assert_eq!(respell_admissible_projected(&with_paired, udl, 0, false), Ok(vec![]));
                assert_eq!(requal_admissible(&with_paired, udl, tu, false), Ok(vec![]));
                assert_eq!(
                    respell_admissible_projected(&with_paired, udl, 0, true),
                    Err(R::NoNameToken)
                );
                assert_eq!(
                    respell_admissible_projected(&with_paired, udl, 1, false),
                    Err(R::NoNameToken)
                );
            }

            // (b) Without paired directive: all 3 refuse with QualifierUnstable.
            let no_dir =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[lit_opening], acme, &[])
                    .unwrap();
            for udl in [km_row, len_row, cnt_row] {
                assert_eq!(
                    respell_admissible_projected(&no_dir, udl, 0, false),
                    Err(R::QualifierUnstable)
                );
            }

            // (c) Moving `Tag` + `operator""_tag` together WITHOUT `using namespace ::acme;`
            // MUST refuse: UDL lookup never runs ADL ([lex.ext]).
            let tag_moved =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[tag_opening], acme, &[])
                    .unwrap();
            assert_eq!(
                respell_admissible_projected(&tag_moved, tag_row, 0, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&tag_moved, tag_row, 0, tu, false),
                Err(R::QualifierUnstable)
            );
        });

        let edited_ok = src
            .replacen("namespace legacy { namespace lit {", "namespace acme { namespace lit {", 1)
            .replace("  int run()", "  using namespace ::acme::lit;\n  int run()");
        clang_check(
            compat,
            &format!("{edited_ok}\nint main() {{ return app::run() == 4006 ? 0 : 1; }}\n"),
            Some(0),
        );

        let edited_missing = src.replacen(
            "namespace legacy { namespace lit {",
            "namespace acme { namespace lit {",
            1,
        );
        clang_check(
            compat,
            &format!("{edited_missing}\nint main() {{ return app::run(); }}\n"),
            None,
        );

        let edited_no_adl = src
            .replace(
                "namespace legacy {\n  struct Tag {};\n  constexpr int operator\"\"_tag",
                "namespace acme {\n  struct Tag {};\n  constexpr int operator\"\"_tag",
            )
            .replace("int via_tag(legacy::Tag)", "int via_tag(acme::Tag)");
        clang_check(
            compat,
            &format!("{edited_no_adl}\nint main() {{ return via_tag(acme::Tag{{}}); }}\n"),
            None,
        );
    }
}

/// Pure ADL operator (`[over.match.oper]/3.2`, `[basic.lookup.argdep]`):
/// - Moving `Vec` and `operator+` together to `acme` certifies as-written
///   without any `using`-directive.
/// - Splitting `operator+` into `acme` while `Vec` stays in `legacy` refuses
///   without a directive, and certifies when a paired `using namespace ::acme;`
///   makes `acme::operator+` visible to unqualified lookup.
#[test]
fn pure_adl_operator_moves_with_class_vs_split_from_class() {
    let src = concat!(
        "namespace legacy {\n",
        "  struct Vec { int x; };\n",
        "  inline Vec operator+(Vec a, Vec b) { return {a.x + b.x}; }\n",
        "}\n",
        "int add_vecs(legacy::Vec a, legacy::Vec b) { return (a + b).x; }\n",
    );

    for compat in [19u8, 22u8] {
        let scratch = Scratch::new();
        let path = scratch.write("adl_op.cpp", src);
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let opening = legacy_openings(fe)[0];
            let plus = row(fe, src.find("(a + b)").unwrap() + 3, RefRole::Operator);

            // (a) Whole opening (`Vec` + `operator+`) moves together -> certifies via ADL!
            let together =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &[])
                    .unwrap();
            assert_eq!(respell_admissible(&together, plus, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible_projected(&together, plus, 0, false), Ok(vec![]));

            // (b) Split opening: `Vec` stays in `legacy`, `operator+` moves to `acme`.
            let cut = loc_of(fe, src, "  inline Vec operator+");
            let segments = [
                OpeningWrapSegment {
                    opening,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment { opening, start: Some(cut), end: None, side: SplitSide::Moved },
            ];
            let split_no_dir = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[opening],
                &segments,
                acme,
                &[],
            )
            .unwrap();
            assert_eq!(
                respell_admissible_projected(&split_no_dir, plus, 0, false),
                Err(R::QualifierUnstable)
            );

            // (c) Same split WITH `using namespace ::acme;` before `add_vecs` -> certifies!
            let dir = AddedUsingDirective {
                at: loc_of(fe, src, "int add_vecs"),
                written: &[acme],
                rooted: true,
                target: &[acme],
                guard: false,
                at_boundary: None,
            };
            let split_with_dir = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[opening],
                &segments,
                acme,
                &[dir],
            )
            .unwrap();
            assert_eq!(respell_admissible(&split_with_dir, plus, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible_projected(&split_with_dir, plus, 0, false), Ok(vec![]));
        });

        let together_cpp = src
            .replace("namespace legacy {", "namespace acme {")
            .replace("legacy::Vec", "acme::Vec");
        clang_check(
            compat,
            &format!(
                "{together_cpp}\nint main() {{ return add_vecs({{20}}, {{22}}) == 42 ? 0 : 1; }}\n"
            ),
            Some(0),
        );

        let split_no_dir_cpp = src.replace(
            "  inline Vec operator+(Vec a, Vec b) { return {a.x + b.x}; }",
            "}\nnamespace acme {\n  inline legacy::Vec operator+(legacy::Vec a, legacy::Vec b) { return {a.x + b.x}; }",
        );
        clang_check(
            compat,
            &format!("{split_no_dir_cpp}\nint main() {{ return add_vecs({{20}}, {{22}}); }}\n"),
            None,
        );

        let split_with_dir_cpp =
            split_no_dir_cpp.replace("int add_vecs", "using namespace ::acme;\nint add_vecs");
        clang_check(
            compat,
            &format!(
                "{split_with_dir_cpp}\nint main() {{ return add_vecs({{20}}, {{22}}) == 42 ? 0 : 1; }}\n"
            ),
            Some(0),
        );
    }
}

/// Newly gained competing operator or literal operator in the post-edit lookup
/// set refuses with `QualifierUnstable`, and `NsCounterfactual` moves with
/// `with_placements` certify when a directive keeps the moved operator visible
/// and refuse when it does not.
#[test]
#[allow(clippy::too_many_lines, reason = "checks lookup, requal, and clang 19/22 parity")]
fn gained_competing_operator_and_udl_refuse() {
    // Part 1: competing `operator+` gained via an extra `using`-directive.
    let op_src = concat!(
        "namespace types { struct S { int v; }; }\n",
        "namespace legacy {\n",
        "  namespace ops {\n",
        "    inline int operator+(types::S a, types::S b) { return a.v + b.v; }\n",
        "  }\n",
        "  template<class T> inline int operator+(T, T) { return 999; }\n",
        "}\n",
        "namespace app {\n",
        "  using namespace legacy::ops;\n",
        "  int run(types::S a, types::S b) { return a + b; }\n",
        "}\n",
    );

    // Part 2: competing cooked `operator""_km(unsigned long long)` gained via directive,
    // beating pre-edit raw `operator""_km(const char*)`.
    let udl_src = concat!(
        "namespace legacy {\n",
        "  namespace raw_lit {\n",
        "    constexpr int operator\"\"_km(const char*) { return 11; }\n",
        "  }\n",
        "  constexpr int operator\"\"_km(unsigned long long) { return 99; }\n",
        "}\n",
        "namespace app {\n",
        "  using namespace legacy::raw_lit;\n",
        "  int run() { return 4_km; }\n",
        "}\n",
    );

    // Part 3: counterfactual `NsCounterfactual` + `with_placements` move into clean `dest`.
    let cf_src = concat!(
        "namespace types { struct S { int v; }; }\n",
        "namespace legacy {\n",
        "  inline int operator+(types::S a, types::S b) { return a.v + b.v; }\n",
        "}\n",
        "namespace dest { int marker; }\n",
        "using namespace legacy;\n",
        "namespace holder { using namespace dest; }\n",
        "int run(types::S a, types::S b) { return a + b; }\n",
    );

    for compat in [19u8, 22u8] {
        // Check Part 1: moving `legacy` -> `acme` and adding BOTH `::acme::ops` and `::acme`
        // brings `acme::operator+(T, T)` (not in `before`) into `app::run` -> refuses.
        let scratch1 = Scratch::new();
        let path1 = scratch1.write("compete_op.cpp", op_src);
        parse_at_compat(&path1, op_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let ops = ast.symbols().intern("ops");
            let opening = legacy_openings(fe)[0];
            let acme_ops = [acme, ops];
            let acme_root = [acme];
            let at_run = loc_of(fe, op_src, "int run(");
            let added = [
                AddedUsingDirective {
                    at: at_run,
                    written: &acme_ops,
                    rooted: true,
                    target: &acme_ops,
                    guard: false,
                    at_boundary: None,
                },
                AddedUsingDirective {
                    at: at_run,
                    written: &acme_root,
                    rooted: true,
                    target: &acme_root,
                    guard: false,
                    at_boundary: None,
                },
            ];
            let session =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &added)
                    .unwrap();
            let plus = row(fe, op_src.find("a + b").unwrap() + 2, RefRole::Operator);
            assert_eq!(
                respell_admissible_projected(&session, plus, 0, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&session, plus, 0, NsRef::Real(ast.tu), false),
                Err(R::QualifierUnstable)
            );
        });

        // Check Part 2: adding `using namespace ::acme;` alongside `::acme::raw_lit` brings
        // cooked `operator""_km(unsigned long long)` into `app::run` -> refuses.
        let scratch2 = Scratch::new();
        let path2 = scratch2.write("compete_udl.cpp", udl_src);
        parse_at_compat(&path2, udl_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let raw_lit = ast.symbols().intern("raw_lit");
            let opening = legacy_openings(fe)[0];
            let acme_raw = [acme, raw_lit];
            let acme_root = [acme];
            let at_run = loc_of(fe, udl_src, "int run()");
            let added = [
                AddedUsingDirective {
                    at: at_run,
                    written: &acme_raw,
                    rooted: true,
                    target: &acme_raw,
                    guard: false,
                    at_boundary: None,
                },
                AddedUsingDirective {
                    at: at_run,
                    written: &acme_root,
                    rooted: true,
                    target: &acme_root,
                    guard: false,
                    at_boundary: None,
                },
            ];
            let session =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &added)
                    .unwrap();
            let km_row = row(fe, udl_src.find("4_km").unwrap() + 1, RefRole::UdSuffix);
            assert_eq!(
                respell_admissible_projected(&session, km_row, 0, false),
                Err(R::QualifierUnstable)
            );
        });

        // Check Part 3: counterfactual move with `with_placements`.
        let scratch3 = Scratch::new();
        let path3 = scratch3.write("cf_op.cpp", cf_src);
        parse_at_compat(&path3, cf_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let legacy = ns(ast, &["legacy"]);
            let dest = ns(ast, &["dest"]);
            let holder = ns(ast, &["holder"]);
            let op_decl = ast
                .lookup_local(legacy, DeclName::operator(OverloadedOperator::Plus))
                .single()
                .unwrap();
            let udir_dest = ast
                .members(holder)
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let plus = row(fe, cf_src.find("a + b").unwrap() + 2, RefRole::Operator);

            // With `using namespace dest;` added before `run`: certifies as-written!
            let cf_ok = NsCounterfactual {
                add: &[(NsRef::Real(dest), op_decl), (NsRef::Real(ast.tu), udir_dest)],
                remove: &[(NsRef::Real(legacy), op_decl)],
                ..NsCounterfactual::NONE
            };
            let placements_ok = [
                (op_decl, loc_of(fe, cf_src, "int marker;")),
                (udir_dest, loc_of(fe, cf_src, "int run(")),
            ];
            let s_ok =
                RequalSession::with_placements(ast, fe.sm, pp, &cf_ok, &placements_ok).unwrap();
            assert_eq!(respell_admissible_projected(&s_ok, plus, 0, false), Ok(vec![]));

            // Without `using namespace dest;`: refuses with QualifierUnstable!
            let cf_bad = NsCounterfactual {
                add: &[(NsRef::Real(dest), op_decl)],
                remove: &[(NsRef::Real(legacy), op_decl)],
                ..NsCounterfactual::NONE
            };
            let placements_bad = [(op_decl, loc_of(fe, cf_src, "int marker;"))];
            let s_bad =
                RequalSession::with_placements(ast, fe.sm, pp, &cf_bad, &placements_bad).unwrap();
            assert_eq!(
                respell_admissible_projected(&s_bad, plus, 0, false),
                Err(R::QualifierUnstable)
            );
        });

        // Verify clang behavior flips on the edited UDL source (11 -> 99).
        let udl_edited = udl_src.replace("namespace legacy {", "namespace acme {").replace(
            "  using namespace legacy::raw_lit;",
            "  using namespace ::acme::raw_lit;\n  using namespace ::acme;",
        );
        clang_check(
            compat,
            &format!("{udl_src}\nint main() {{ return app::run() == 11 ? 0 : 1; }}\n"),
            Some(0),
        );
        clang_check(
            compat,
            &format!("{udl_edited}\nint main() {{ return app::run() == 99 ? 0 : 1; }}\n"),
            Some(0),
        );

        // Verify clang accepts the counterfactual move with `using namespace dest;` and rejects without.
        let cf_moved = cf_src
            .replace("  inline int operator+(types::S a, types::S b) { return a.v + b.v; }\n", "")
            .replace(
                "namespace dest { int marker; }",
                "namespace dest { inline int operator+(types::S a, types::S b) { return a.v + b.v; } int marker; }",
            );
        clang_check(
            compat,
            &format!(
                "{}\nint main() {{ return run({{20}}, {{22}}) == 42 ? 0 : 1; }}\n",
                cf_moved.replace("int run(", "using namespace dest;\nint run(")
            ),
            Some(0),
        );
        clang_check(
            compat,
            &format!("{cf_moved}\nint main() {{ return run({{20}}, {{22}}); }}\n"),
            None,
        );
    }
}

/// C++20 rewritten comparisons (`[over.match.oper]/3.4.3`) and P2468
/// `[over.match.oper]/4` `operator!=` rewrite-target suppression:
/// - `a != b` rewritten through `legacy::operator==` certifies with paired
///   directive and refuses without one.
/// - Splitting `operator==(B, A)` away from its suppressing sibling
///   `operator!=(B, A)` lifts suppression and flips `a == b`; our check refuses
///   with `QualifierUnstable`, confirmed by `clang++-19` and `clang++-22`.
#[test]
#[allow(clippy::too_many_lines, reason = "checks lookup, requal, and clang 19/22 parity")]
fn cxx20_rewritten_comparison_and_p2468_ne_suppression() {
    let rewrite_src = concat!(
        "namespace types { struct Tag { int v; }; }\n",
        "namespace legacy {\n",
        "  inline bool operator==(types::Tag a, types::Tag b) { return a.v == b.v; }\n",
        "}\n",
        "namespace legacy { int anchor; }\n",
        "namespace app {\n",
        "  using namespace legacy;\n",
        "  bool neq(types::Tag a, types::Tag b) { return a != b; }\n",
        "}\n",
    );

    let p2468_src = concat!(
        "namespace legacy {\n",
        "  struct A { int v; };\n",
        "  struct B { int v; operator A() const { return {v}; } };\n",
        "  inline bool operator==(A, A) { return true; }\n",
        "  inline bool operator!=(B a, A b) { return a.v != b.v; }\n",
        "  inline bool operator==(B, A) { return false; }\n",
        "}\n",
        "using namespace legacy;\n",
        "bool cmp(legacy::A a, legacy::B b) { return a == b; }\n",
    );

    for compat in [19u8, 22u8] {
        // Part 1: C++20 `a != b` rewritten to `!(a == b)`
        let scratch1 = Scratch::new();
        let path1 = scratch1.write("rewrite.cpp", rewrite_src);
        parse_at_compat(&path1, rewrite_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let opening = legacy_openings(fe)[0];
            let ne_row = row(fe, rewrite_src.find("a != b").unwrap() + 2, RefRole::Operator);

            let paired = AddedUsingDirective {
                at: loc_of(fe, rewrite_src, "  bool neq("),
                written: &[acme],
                rooted: true,
                target: &[acme],
                guard: false,
                at_boundary: None,
            };
            let with_dir =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &[paired])
                    .unwrap();
            assert_eq!(respell_admissible_projected(&with_dir, ne_row, 0, false), Ok(vec![]));

            let without_dir =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &[])
                    .unwrap();
            assert_eq!(
                respell_admissible_projected(&without_dir, ne_row, 0, false),
                Err(R::QualifierUnstable)
            );
        });

        let rewrite_ok = rewrite_src
            .replacen("namespace legacy {", "namespace acme {", 1)
            .replace("  bool neq(", "  using namespace ::acme;\n  bool neq(");
        clang_check(
            compat,
            &format!(
                "{rewrite_ok}\nint main() {{ return app::neq({{1}}, {{2}}) && !app::neq({{3}}, {{3}}) ? 0 : 1; }}\n"
            ),
            Some(0),
        );
        let rewrite_bad = rewrite_src.replacen("namespace legacy {", "namespace acme {", 1);
        clang_check(
            compat,
            &format!("{rewrite_bad}\nint main() {{ return app::neq({{1}}, {{2}}) ? 0 : 1; }}\n"),
            None,
        );

        // Part 2: P2468 suppression lifted when `operator==(B, A)` splits from `operator!=(B, A)`
        let scratch2 = Scratch::new();
        let path2 = scratch2.write("p2468.cpp", p2468_src);
        parse_at_compat(&path2, p2468_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let opening = legacy_openings(fe)[0];
            let eq_row = row(fe, p2468_src.find("a == b").unwrap() + 2, RefRole::Operator);
            let cut = loc_of(fe, p2468_src, "  inline bool operator==(B, A)");
            let segments = [
                OpeningWrapSegment {
                    opening,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment { opening, start: Some(cut), end: None, side: SplitSide::Moved },
            ];
            let dir = AddedUsingDirective {
                at: loc_of(fe, p2468_src, "bool cmp("),
                written: &[acme],
                rooted: true,
                target: &[acme],
                guard: false,
                at_boundary: None,
            };
            let split = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[opening],
                &segments,
                acme,
                &[dir],
            )
            .unwrap();
            assert_eq!(
                respell_admissible_projected(&split, eq_row, 0, false),
                Err(R::QualifierUnstable)
            );
        });

        let p2468_edited = p2468_src
            .replace(
                "  inline bool operator==(B, A) { return false; }\n",
                "}\nnamespace acme {\n  inline bool operator==(legacy::B, legacy::A) { return false; }\n",
            )
            .replace("bool cmp(", "using namespace ::acme;\nbool cmp(");
        // Before edit: `cmp` returns true (operator==(A, A)).
        clang_check(
            compat,
            &format!("{p2468_src}\nint main() {{ return cmp({{1}}, {{1}}) ? 0 : 1; }}\n"),
            Some(0),
        );
        // After edit: `cmp` flips to false (reversed acme::operator==(B, A)).
        clang_check(
            compat,
            &format!("{p2468_edited}\nint main() {{ return !cmp({{1}}, {{1}}) ? 0 : 1; }}\n"),
            Some(0),
        );
    }
}

/// Hidden friend operators, class scopes defining member `operator+`
/// (`[over.match.oper]/3.2`), and typed refusals for non-applicable forms.
#[test]
#[allow(clippy::too_many_lines, reason = "checks lookup, requal, and clang 19/22 parity")]
fn hidden_friend_member_ignored_and_typed_refusals() {
    let src = concat!(
        "namespace types { struct S { int v; }; }\n",
        "namespace legacy {\n",
        "  struct Vec {\n",
        "    int x;\n",
        "    friend Vec operator+(Vec a, Vec b) { return {a.x + b.x}; }\n",
        "  };\n",
        "}\n",
        "namespace legacy {\n",
        "  inline int operator+(types::S a, types::S b) { return a.v + b.v; }\n",
        "}\n",
        "namespace legacy { int anchor; }\n",
        "namespace app {\n",
        "  using namespace legacy;\n",
        "  struct Host {\n",
        "    Host operator+(const Host&) const { return *this; }\n",
        "    int run(types::S a, types::S b) { return a + b; }\n",
        "  };\n",
        "}\n",
        "int add_friend(legacy::Vec a, legacy::Vec b) { return (a + b).x; }\n",
        "struct Mem { int v; int operator+(Mem o) const { return v + o.v; } };\n",
        "int add_mem(Mem a, Mem b) { return a + b; }\n",
        "enum Unscoped { E0 = 1, E1 = 2 };\n",
        "int add_enum(Unscoped a, Unscoped b) { return a + b; }\n",
        "template<class T> auto add_dep(T a, T b) { return a + b; }\n",
        "#define ADD(a, b) ((a) + (b))\n",
        "int add_macro(legacy::Vec a, legacy::Vec b) { return ADD(a, b).x; }\n",
        "int add_block_udir(types::S a, types::S b) { using namespace legacy; return a + b; }\n",
    );

    for compat in [19u8, 22u8] {
        let scratch = Scratch::new();
        let path = scratch.write("misc_op.cpp", src);
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let openings = legacy_openings(fe);
            let vec_opening = openings[0];
            let s_op_opening = openings[1];

            let friend_plus = row(fe, src.find("(a + b).x").unwrap() + 3, RefRole::Operator);
            let host_plus = row(
                fe,
                src.find("int run(types::S a, types::S b) { return a + b; }").unwrap()
                    + "int run(types::S a, types::S b) { return a ".len(),
                RefRole::Operator,
            );
            let mem_plus = row(
                fe,
                src.find("add_mem(Mem a, Mem b) { return a + b; }").unwrap()
                    + "add_mem(Mem a, Mem b) { return a ".len(),
                RefRole::Operator,
            );
            let enum_plus = row(
                fe,
                src.find("add_enum(Unscoped a, Unscoped b) { return a + b; }").unwrap()
                    + "add_enum(Unscoped a, Unscoped b) { return a ".len(),
                RefRole::Operator,
            );
            let dep_plus = row(
                fe,
                src.find("add_dep(T a, T b) { return a + b; }").unwrap()
                    + "add_dep(T a, T b) { return a ".len(),
                RefRole::Operator,
            );
            let macro_plus = row(fe, src.find("ADD(a, b).x").unwrap(), RefRole::Operator);
            let block_plus = row(
                fe,
                src.find("using namespace legacy; return a + b;").unwrap()
                    + "using namespace legacy; return a ".len(),
                RefRole::Operator,
            );

            // (a) Hidden friend moves with `Vec` -> certifies as-written!
            let move_vec =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[vec_opening], acme, &[])
                    .unwrap();
            assert_eq!(respell_admissible_projected(&move_vec, friend_plus, 0, false), Ok(vec![]));

            // (b) `Host` has member `operator+`, ignored by [over.match.oper]/3.2 -> certifies!
            let paired = AddedUsingDirective {
                at: loc_of(fe, src, "  struct Host"),
                written: &[acme],
                rooted: true,
                target: &[acme],
                guard: false,
                at_boundary: None,
            };
            let move_s_op = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[s_op_opening],
                acme,
                &[paired],
            )
            .unwrap();
            assert_eq!(respell_admissible_projected(&move_s_op, host_plus, 0, false), Ok(vec![]));

            // (c) Closed typed refusals on non-applicable forms:
            let id_session = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            assert_eq!(
                respell_admissible_projected(&id_session, mem_plus, 0, false),
                Err(R::NotNamespaceMember)
            );
            assert_eq!(
                respell_admissible_projected(&id_session, enum_plus, 0, false),
                Err(R::NotNamespaceMember)
            );
            assert_eq!(
                respell_admissible_projected(&id_session, dep_plus, 0, false),
                Err(R::DependentName)
            );
            assert_eq!(
                respell_admissible_projected(&id_session, macro_plus, 0, false),
                Err(R::InsideMacroInvocation)
            );
            assert_eq!(
                respell_admissible_projected(&id_session, block_plus, 0, false),
                Err(R::NoEvidence)
            );
        });

        let edited_friend = src
            .replacen("namespace legacy {\n  struct Vec", "namespace acme {\n  struct Vec", 1)
            .replace("legacy::Vec", "acme::Vec");
        clang_check(
            compat,
            &format!(
                "{edited_friend}\nint main() {{ return add_friend({{17}}, {{25}}) == 42 ? 0 : 1; }}\n"
            ),
            Some(0),
        );
        let edited_host = src
            .replace(
                "namespace legacy {\n  inline int operator+(types::S",
                "namespace acme {\n  inline int operator+(types::S",
            )
            .replace("  struct Host", "  using namespace ::acme;\n  struct Host")
            .replace(
                "int add_block_udir(types::S a, types::S b) { using namespace legacy; return a + b; }\n",
                "",
            );
        clang_check(
            compat,
            &format!(
                "{edited_host}\nint main() {{ app::Host h{{}}; return h.run({{17}}, {{25}}) == 42 ? 0 : 1; }}\n"
            ),
            Some(0),
        );
    }
}

/// Split redeclaration of a non-member operator (forward-declared in retained
/// `legacy`, defined in moved `acme`) refuses with `QualifierUnstable`.
#[test]
fn split_redeclaration_of_operator_refuses() {
    let src = concat!(
        "namespace types { struct S { int v; }; }\n",
        "namespace legacy {\n",
        "  int operator+(types::S a, types::S b);\n",
        "  inline int operator+(types::S a, types::S b) { return a.v + b.v; }\n",
        "}\n",
        "using namespace legacy;\n",
        "int run(types::S a, types::S b) { return a + b; }\n",
    );

    for compat in [19u8, 22u8] {
        let scratch = Scratch::new();
        let path = scratch.write("split_op.cpp", src);
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let opening = legacy_openings(fe)[0];
            let cut = loc_of(fe, src, "  inline int operator+");
            let segments = [
                OpeningWrapSegment {
                    opening,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment { opening, start: Some(cut), end: None, side: SplitSide::Moved },
            ];
            let dir = AddedUsingDirective {
                at: loc_of(fe, src, "int run("),
                written: &[acme],
                rooted: true,
                target: &[acme],
                guard: false,
                at_boundary: None,
            };
            let split = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &[opening],
                &segments,
                acme,
                &[dir],
            )
            .unwrap();
            let plus = row(fe, src.find("a + b").unwrap() + 2, RefRole::Operator);
            assert_eq!(
                respell_admissible_projected(&split, plus, 0, false),
                Err(R::QualifierUnstable)
            );
        });

        let edited = src
            .replace(
                "  inline int operator+(types::S a, types::S b)",
                "}\nnamespace acme {\n  inline int operator+(types::S a, types::S b)",
            )
            .replace("int run(", "using namespace ::acme;\nint run(");
        clang_check(
            compat,
            &format!("{edited}\nint main() {{ return run({{1}}, {{2}}); }}\n"),
            None,
        );
    }
}

/// C++20 relational rewrites through `operator<=>` (`[over.match.oper]/3.4`):
/// (a) `a < b` selecting a namespace `operator<=>` through a `using`-directive
///     certifies as-written with a paired directive and refuses without one;
/// (b) a reversed synthesized candidate (heterogeneous `a < b` where only
///     `operator<=>(B, A)` exists, rewritten to `0 < (b <=> a)`) certifies
///     with a paired directive and refuses without one;
/// (c) gaining a competing `operator<` in the post-edit lookup set refuses
///     with `QualifierUnstable`.
/// Each edited program is checked with `clang++-19` and `clang++-22`.
#[test]
#[allow(clippy::too_many_lines, reason = "checks lookup, requal, and clang 19/22 parity")]
fn cxx20_spaceship_relational_rewrites() {
    let direct_src = concat!(
        "#include <compare>\n",
        "namespace types { struct T { int v; }; }\n",
        "namespace legacy {\n",
        "  inline std::strong_ordering operator<=>(types::T a, types::T b) { return a.v <=> b.v; }\n",
        "}\n",
        "namespace legacy { int anchor; }\n",
        "namespace app {\n",
        "  using namespace legacy;\n",
        "  bool lt(types::T a, types::T b) { return a < b; }\n",
        "}\n",
    );

    let reversed_src = concat!(
        "#include <compare>\n",
        "namespace types { struct A { int v; }; struct B { int v; }; }\n",
        "namespace legacy {\n",
        "  inline std::strong_ordering operator<=>(types::B b, types::A a) { return b.v <=> a.v; }\n",
        "}\n",
        "namespace legacy { int anchor; }\n",
        "namespace app {\n",
        "  using namespace legacy;\n",
        "  bool lt(types::A a, types::B b) { return a < b; }\n",
        "}\n",
    );

    let competing_src = concat!(
        "#include <compare>\n",
        "namespace types { struct T { int v; }; }\n",
        "namespace legacy {\n",
        "  namespace ops {\n",
        "    inline std::strong_ordering operator<=>(types::T a, types::T b) { return a.v <=> b.v; }\n",
        "  }\n",
        "  inline bool operator<(types::T, types::T) { return false; }\n",
        "}\n",
        "namespace app {\n",
        "  using namespace legacy::ops;\n",
        "  bool lt(types::T a, types::T b) { return a < b; }\n",
        "}\n",
    );

    for compat in [19u8, 22u8] {
        // (a) Direct `a < b` rewritten to `(a <=> b) < 0`.
        let scratch1 = Scratch::new();
        let path1 = scratch1.write("spaceship_direct.cpp", direct_src);
        parse_at_compat(&path1, direct_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let opening = legacy_openings(fe)[0];
            let lt_row = row(fe, direct_src.find("a < b").unwrap() + 2, RefRole::Operator);

            let paired = AddedUsingDirective {
                at: loc_of(fe, direct_src, "  bool lt("),
                written: &[acme],
                rooted: true,
                target: &[acme],
                guard: false,
                at_boundary: None,
            };
            let with_dir =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &[paired])
                    .unwrap();
            assert_eq!(respell_admissible_projected(&with_dir, lt_row, 0, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&with_dir, lt_row, 0, NsRef::Real(ast.tu), false),
                Ok(vec![])
            );

            let without_dir =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &[])
                    .unwrap();
            assert_eq!(
                respell_admissible_projected(&without_dir, lt_row, 0, false),
                Err(R::QualifierUnstable)
            );
        });

        let direct_ok = direct_src
            .replacen("namespace legacy {", "namespace acme {", 1)
            .replace("  bool lt(", "  using namespace ::acme;\n  bool lt(");
        clang_check(
            compat,
            &format!(
                "{direct_ok}\nint main() {{ return app::lt({{1}}, {{2}}) && !app::lt({{2}}, {{1}}) ? 0 : 1; }}\n"
            ),
            Some(0),
        );
        let direct_bad = direct_src.replacen("namespace legacy {", "namespace acme {", 1);
        clang_check(
            compat,
            &format!("{direct_bad}\nint main() {{ return app::lt({{1}}, {{2}}) ? 0 : 1; }}\n"),
            None,
        );

        // (b) Reversed synthesized `a < b` rewritten to `0 < (b <=> a)`.
        let scratch2 = Scratch::new();
        let path2 = scratch2.write("spaceship_rev.cpp", reversed_src);
        parse_at_compat(&path2, reversed_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let opening = legacy_openings(fe)[0];
            let lt_row = row(fe, reversed_src.find("a < b").unwrap() + 2, RefRole::Operator);

            let paired = AddedUsingDirective {
                at: loc_of(fe, reversed_src, "  bool lt("),
                written: &[acme],
                rooted: true,
                target: &[acme],
                guard: false,
                at_boundary: None,
            };
            let with_dir =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &[paired])
                    .unwrap();
            assert_eq!(respell_admissible_projected(&with_dir, lt_row, 0, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&with_dir, lt_row, 0, NsRef::Real(ast.tu), false),
                Ok(vec![])
            );

            let without_dir =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &[])
                    .unwrap();
            assert_eq!(
                respell_admissible_projected(&without_dir, lt_row, 0, false),
                Err(R::QualifierUnstable)
            );
        });

        let rev_ok = reversed_src
            .replacen("namespace legacy {", "namespace acme {", 1)
            .replace("  bool lt(", "  using namespace ::acme;\n  bool lt(");
        clang_check(
            compat,
            &format!(
                "{rev_ok}\nint main() {{ return app::lt({{1}}, {{2}}) && !app::lt({{2}}, {{1}}) ? 0 : 1; }}\n"
            ),
            Some(0),
        );
        let rev_bad = reversed_src.replacen("namespace legacy {", "namespace acme {", 1);
        clang_check(
            compat,
            &format!("{rev_bad}\nint main() {{ return app::lt({{1}}, {{2}}) ? 0 : 1; }}\n"),
            None,
        );

        // (c) Newly visible competing `operator<` beats rewritten `operator<=>`.
        let scratch3 = Scratch::new();
        let path3 = scratch3.write("spaceship_compete.cpp", competing_src);
        parse_at_compat(&path3, competing_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let ops = ast.symbols().intern("ops");
            let opening = legacy_openings(fe)[0];
            let acme_ops = [acme, ops];
            let acme_root = [acme];
            let at_lt = loc_of(fe, competing_src, "  bool lt(");
            let added = [
                AddedUsingDirective {
                    at: at_lt,
                    written: &acme_ops,
                    rooted: true,
                    target: &acme_ops,
                    guard: false,
                    at_boundary: None,
                },
                AddedUsingDirective {
                    at: at_lt,
                    written: &acme_root,
                    rooted: true,
                    target: &acme_root,
                    guard: false,
                    at_boundary: None,
                },
            ];
            let session =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[opening], acme, &added)
                    .unwrap();
            let lt_row = row(fe, competing_src.find("a < b").unwrap() + 2, RefRole::Operator);
            assert_eq!(
                respell_admissible_projected(&session, lt_row, 0, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&session, lt_row, 0, NsRef::Real(ast.tu), false),
                Err(R::QualifierUnstable)
            );
        });

        let competing_edited =
            competing_src.replace("namespace legacy {", "namespace acme {").replace(
                "  using namespace legacy::ops;",
                "  using namespace ::acme::ops;\n  using namespace ::acme;",
            );
        clang_check(
            compat,
            &format!("{competing_src}\nint main() {{ return app::lt({{1}}, {{2}}) ? 0 : 1; }}\n"),
            Some(0),
        );
        clang_check(
            compat,
            &format!(
                "{competing_edited}\nint main() {{ return !app::lt({{1}}, {{2}}) ? 0 : 1; }}\n"
            ),
            Some(0),
        );
    }
}
