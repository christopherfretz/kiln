//! Derived tests in user conditions, including inactive source (WP-5333).

use super::{
    AssumedExternalMacros, PlacementOptions, PpRecordScope, R, before, scratch, with_front_end,
};

const DEFS: &str = "#define MKA(x) HA##x\n#define MK(x) HAVE_##x\n";

fn check(label: &str, condition: &str, declaration: &str, admits: bool) {
    let dir = scratch::scratch("wp5333-derived-tests");
    check_in(&dir, label, condition, declaration, admits);
}

fn check_in(dir: &std::path::Path, label: &str, condition: &str, declaration: &str, admits: bool) {
    let source =
        format!("{DEFS}{condition}\nnamespace legacy {{ int {declaration}; int moved(); }}\n");
    check_source(dir, label, &source, admits);
}

fn check_source(dir: &std::path::Path, label: &str, source: &str, admits: bool) {
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir, compat, &[], source, scope, |u| {
                let cut = before(source, "int moved();");
                for options in [
                    PlacementOptions::off(),
                    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
                ] {
                    let verdict = u.at_opts(cut, &options);
                    assert_eq!(
                        verdict.is_ok(),
                        admits,
                        "{label} {compat} {scope:?} {options:?}: {verdict:?}\n{source}"
                    );
                }
            });
        }
    }
}

#[test]
fn wp5333_derived_conditional_identifier_is_open() {
    for (label, test) in [
        ("written", "#if HAVE_Z"),
        ("pasted", "#if MKA(VE_Z)"),
        ("comment", "#if MKA(/*gap*/ VE_Z)"),
        ("second site", "#if MKA(VE_W) || MKA(VE_Z)"),
        ("object", "#define TEST HA##VE_Z\n#if TEST"),
        ("nested", "#define CALL() MKA(VE_Z)\n#define TOP CALL()\n#if TOP"),
        ("chain", "#define JOIN(a,b,c) a##b##c\n#if JOIN(HA,VE_,Z)"),
        ("elif", "#if 0\n#elif MKA(VE_Z)"),
        ("skipped elif", "#if 1\n#elif MKA(VE_Z)"),
        ("skipped if", "#if 0\n#if MKA(VE_Z)\n#endif"),
        ("later definition", "#if FROM_LATER\n#endif\n#define FROM_LATER MKA(VE_Z)\n#if 0"),
    ] {
        check(label, &format!("{test}\n#endif"), "MK(Z)", false);
    }
    // A function-like -DHAVE_Z() can change the namespace at the cut while
    // remaining uninvoked in the live condition. The skipped #elif above
    // permits the corresponding object-like definition.
    check("function", "#if MKA(VE_Z)\n#endif", "MK(Z)()", false);
}

#[test]
fn wp5333_derived_tests_preserve_other_products_and_unexpanded_operands() {
    check("no test", "", "MK(Z)", true);
    check("different product", "#if MKA(VE_Z)\n#endif", "MK(W)", true);
    check("defined", "#if defined(MKA)\n#endif", "MK(Z)", true);
    check("defined bare", "#if defined MKA\n#endif", "MK(Z)", true);
    check("ifdef", "#ifdef MKA\n#endif", "MK(Z)", true);
    let known = "#define stable stable\n#define HAVE_Z stable\n#if MKA(VE_Z)\n#endif";
    // Both HAVE_Z and its alias must bind under WP-5332. Static
    // paste closure still rejects a product already in the macro table.
    check("known spelled", known, "HAVE_Z", true);
    check("known pasted", known, "MK(Z)", false);
}

#[test]
fn wp5333_forwarding_preserves_unrelated_products() {
    // Argument prescan can substitute -DVE_Z=VE_W before MKA
    // receives the operand. Bind both pieces, including HA which could rescan
    // if the other operand disappeared.
    let call = "#define CALL(x) MKA(x)\n#if CALL(VE_Z)\n#endif\n#define NUMBER(x) 1##x";
    check("open forwarded", call, "MK(W)", false);
    check("open numeric", call, "v = NUMBER(2)", true);
    for (label, test) in [
        (
            "bound forwarded",
            "#define HA HA\n#define VE_Z VE_Z\n#define CALL(x) MKA(x)\n#if CALL(VE_Z)",
        ),
        ("variadic", "#define CALL(...) HA##__VA_ARGS__\n#if CALL(VE_Z)"),
        ("va_opt", "#define CALL(...) __VA_OPT__(HA##VE_Z)\n#if CALL(x)"),
        ("bare alias", "#define CALL MKA\n#if CALL(VE_Z)"),
        ("skipped malformed", "#if 0\n#if MKA(+)\n#endif"),
    ] {
        let condition = format!("{test}\n#endif\n#define NUMBER(x) 1##x");
        check(label, &condition, "MK(W)", true);
        check(label, &condition, "v = NUMBER(2)", true);
    }
}

const CAT: &str = "#define CAT_(a,b) a##b\n#define CAT(a,b) CAT_(a,b)\n";

#[test]
fn wp5333_derived_names_reach_running_text_and_further_definitions() {
    let dir = scratch::scratch("wp5333-reach");
    let bound = format!("{CAT}#define HAVE HAVE\n#define _Z _Z\n#if CAT(HAVE,_Z)\n#endif");
    check_in(&dir, "bound R13", &bound, "MK(W)", true);
    check_in(&dir, "bound R13 related", &bound, "MK(Z)", false);
    for (label, setup, expr) in [
        ("R10", "#define HAVE_Y HAVE_Z\n", "MKA(VE_Y)"),
        ("R11", "#if 0\n#define HAVE_Z 1\n#endif\n", "MKA(VE_Z)"),
        ("R13", CAT, "CAT(HAVE,_Z)"),
        ("digraph", "#define D(x) HA %:%: x\n", "D(VE_Z)"),
        ("va_opt", "#define V(...) __VA_OPT__(HA##VE_Z)\n", "V(x)"),
        ("second paste", "#define MKB(x) HA##x\n#define HAVE_Y MKB(VE_Z)\n", "MKA(VE_Y)"),
        ("cycle", "#define MKB(x) HA##x\n#define HAVE_Y HAVE_Y + MKB(VE_Z)\n", "MKA(VE_Y)"),
    ] {
        let body = format!("{setup}#if 1\n#elif {expr}\n#endif\n");
        for (site, prefix) in [
            ("dead", body.clone()),
            ("skipped", "#ifdef ENTER_SITE\n#include \"site.h\"\n#endif\n".into()),
            ("guarded", format!("#ifndef SKIP_TEST\n{setup}#if {expr}\n#endif\n#endif\n")),
        ] {
            std::fs::write(dir.join("site.h"), &body).unwrap();
            // CAT prescans both open operands. With -D_Z=_W its
            // replacement can test HAVE_W even in an inactive arm.
            let closed = label != "R13";
            for (decl, admits) in [("HAVE_Z", false), ("other", true), ("MK(W)", closed)] {
                let source =
                    format!("{DEFS}{prefix}namespace legacy {{ int {decl}; int moved(); }}\n");
                for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                    for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                        with_front_end(&dir, compat, &[], &source, scope, |u| {
                            let result = u.at(before(&source, "int moved();"));
                            assert_eq!(
                                result.is_ok(),
                                admits,
                                "{label} {site} {compat} {scope:?}: {result:?}\n{source}"
                            );
                        });
                    }
                }
            }
        }
    }
}

#[test]
fn wp5333_unsafe_paste_refuses_even_an_unrelated_cut() {
    for (label, setup, expr) in [
        ("R12", "#define DEF(a) def##a HAVE_Z\n", "DEF(ined)"),
        ("R12 both", "#define DEF(a,b) def##a HA##b\n", "DEF(ined,VE_Z)"),
        ("F7 object", "#define DEF def##ined\n", "DEF(__builtin_unreachable)"),
        ("F7 call", CAT, "CAT(def,ined)(__builtin_unreachable)"),
        (
            "F7 forwarded",
            "#define FWD(x) x\n#define CAT(x,y) x##y\n",
            "FWD(defined(CAT(__builtin_,unreachable)))",
        ),
        ("dynamic", CAT, "CAT(__LI,NE__)"),
        ("dynamic argument", CAT, "CAT(HAVE_,__LINE__)"),
        ("operator result", CAT, "CAT(HAVE_,__has_builtin(__builtin_unreachable))"),
        ("operator", CAT, "CAT(__has_,builtin)(example)"),
        ("backslash", CAT, "CAT(HA,VE_\\\nZ)"),
        ("escaped number", CAT, "CAT(HA,1\\\n2)"),
    ] {
        let body = format!("{setup}#if 1\n#elif {expr}\n#endif");
        check(label, &body, "other", false);
        if label.starts_with("R12") || label.starts_with("F7") {
            let live = format!("#ifndef SKIP_TEST\n{setup}#if {expr}\n#endif\n#endif");
            check(label, &live, "other", false);
        }
        let dir = scratch::scratch("wp5333-opaque");
        std::fs::write(dir.join("site.h"), format!("{body}\n")).unwrap();
        check_in(&dir, label, "#ifdef ENTER_SITE\n#include \"site.h\"\n#endif", "other", false);
    }
}

#[test]
fn wp5333_only_the_live_int64_c_contributes_pieces() {
    let body = "#include <cstdint>\n#if INT64_C(1) > 0\n#endif\n#define NUMBER(x) 1##x";
    check("C8", body, "MK(W)", true);
    check("C8", body, "v = NUMBER(2)", true);
    // Do not pool vocabularies across sites or treat parameters as literals.
    check("separate", "#if MKA(VE_W)\n#endif\n#if VE_Z\n#endif", "MK(Z)", true);
    check("formal", "#define MAKE(VE_Z) HA##VE_Z\n#if MAKE(VE_W)\n#endif", "MK(Z)", true);
}

const HIDDEN_CALLS: [(&str, &str, &str); 7] = [
    ("B1", "#define X HAVE_Z\n", "CAT(F,WD)(defined(X))"),
    ("B2", "#define OPEN FWD(\n#define X HAVE_Z\n", "OPEN defined(X))"),
    ("B3", "#define MKZ(x) HA##x\n", "CAT(F,WD)(defined(MKZ(VE_Z)))"),
    ("B4", "#define OPEN FWD(\n#define MKZ(x) HA##x\n", "OPEN defined(MKZ(VE_Z)))"),
    ("B5", "#define ID(x) x\n#define X HAVE_Z\n", "ID(FWD)(defined(X))"),
    (
        "empty with rescan",
        "#define F(x) x\n#define EMPTY\n#define X HAVE_Z\n#define RESCAN(a) a\n",
        "RESCAN(F EMPTY (defined X))",
    ),
    (
        "parameter callee",
        "#define F(x) x\n#define APPLY(f,x) f(x)\n#define X HAVE_Z\n",
        "APPLY(F, defined X)",
    ),
];

fn check_hidden_calls(cases: &[(&str, &str, &str)]) {
    let dir = scratch::scratch("wp5333-hidden");
    for (label, defs, expr) in cases {
        // Either the callee or its opening parenthesis materializes on
        // expansion. Prescan can expand the operand even in the no-paste B2.
        let body = format!("{CAT}#define FWD(x) x\n{defs}#if {expr}\n#endif");
        // A1 refuses the whole unit. B3 and B4 also used to panic in the
        // debug-only comparison to the written-test rule on this cut.
        for decl in ["HAVE_Z()", "other"] {
            let source = format!("{body}\nnamespace legacy {{ int {decl}; int moved(); }}\n");
            check_source(&dir, label, &source, false);
        }
    }
}

#[test]
fn wp5333_hidden_call_prescans_defined_operand() {
    check_hidden_calls(&HIDDEN_CALLS[..2]);
}

#[test]
fn wp5333_hidden_call_prescans_pasted_operand_without_panicking() {
    check_hidden_calls(&HIDDEN_CALLS[2..4]);
}

#[test]
fn wp5333_returned_callee_prescans_defined_operand() {
    // ID supplies the callee without a paste or an unmatched parenthesis.
    check_hidden_calls(&HIDDEN_CALLS[4..5]);
}

#[test]
fn wp5333_separated_and_parameter_callees_prescan_defined() {
    // On its first scan Clang passes F before EMPTY disappears. Keep the
    // conservative spelling inactive and exercise a live rescan separately.
    let body = "#define F(x) x\n#define EMPTY\n#define X HAVE_Z\n#if 1\n\
                #elif F EMPTY (defined X)\n#endif";
    check("empty in skipped test", body, "other", false);
    check_hidden_calls(&HIDDEN_CALLS[5..]);
}

fn check_open_name(body: &str, name: &str) {
    let dir = scratch::scratch("wp5333-open-name");
    let source = format!("{body}\nnamespace legacy {{ int {name}; int moved(); }}\n");
    let cut = before(&source, "int moved();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], &source, scope, |u| {
                let verdict = u.at_opts(cut, &PlacementOptions::off());
                assert!(
                    matches!(verdict, Err(R::ConditionalArmChangesScope { .. })),
                    "{compat} {scope:?}: {verdict:?}\n{source}"
                );
                let discover =
                    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
                let evidence = u.at_opts(cut, &discover).unwrap();
                assert_eq!(
                    evidence.assumed_external_macros,
                    AssumedExternalMacros::Known([name.to_owned()].into())
                );
            });
        }
    }
}

#[test]
fn wp5333_written_call_prescans_defined_without_paste() {
    let body = "#define FWD(x) x\n#define X HAVE_Z\n#if FWD(defined(X))\n#endif";
    // A direct call reaches X's replacement. With no paste the refusal
    // applies to HAVE_Z, leaving unrelated declarations closed.
    check_open_name(body, "HAVE_Z");
    check("nonpaste unrelated", body, "other", true);
}

#[test]
fn wp5333_three_pieces_reach_a_written_identifier() {
    // No two pieces suffice. Use the literal identifier in running text,
    // so failing to form it cannot be masked by a separate static-paste check.
    let body = "#define J3(a,b,c) a##b##c\n#if 1\n#elif J3(HA,1,Z)\n#endif";
    check_open_name(body, "HA1Z");
    check("unrelated", body, "HA2Z", true);
}

#[test]
fn wp5333_three_pieces_reach_a_static_paste() {
    // Neither running-text operand is a piece or product at the test.
    // The full product never appears as a written identifier, so this
    // exercises the lazy word-break check independently of the index.
    let body = "#define J3(a,b,c) a##b##c\n#if 1\n#elif J3(HA,1,Z)\n#endif\n#define MAKE(x) H ## x";
    check("static three pieces", body, "MAKE(A1Z)", false);
    check("static unrelated", body, "MAKE(A2Z)", true);
}

#[test]
fn wp5333_one_consumed_piece_does_not_taint_a_static_paste() {
    // UL is consumed as a suffix and cannot be split into pieces present
    // at the test. In running text, U ## L independently produces UL.
    let body = "#define F(x) x ## UL\n#if 1\n#elif F(42)\n#endif\n#define MAKE(x) U ## x";
    check("lone suffix", body, "MAKE(L)", true);
}

#[test]
fn wp5333_native_hidden_call_changes_namespace() {
    let dir = scratch::scratch("wp5333-native");
    let mut checked = false;
    for clang in ["clang++-19", "clang++-22"] {
        if std::process::Command::new(clang).arg("--version").output().is_err() {
            continue;
        }
        checked = true;
        for (_, defs, expr) in HIDDEN_CALLS {
            let source = format!(
                "{CAT}#define FWD(x) x\n{defs}#if {expr}\nconstexpr bool hit = true;\n\
                 #else\nconstexpr bool hit = false;\n#endif\n\
                 namespace legacy {{ int HAVE_Z(); int moved(); }}\n"
            );
            let before = format!("{source}static_assert(!hit); auto witness = &legacy::moved;\n");
            let after = format!("{source}static_assert(hit); auto witness = &shifted::moved;\n");
            super::compile_with_clang(clang, &dir, &before, &[]);
            super::compile_with_clang(
                clang,
                &dir,
                &after,
                &["-DHAVE_Z()=x; } namespace shifted { int y"],
            );
        }
    }
    assert!(checked, "expected clang++-19 or clang++-22 on PATH");
}

#[test]
fn wp5333_boost_style_table_reuses_paste_closure() {
    use std::fmt::Write as _;

    let dir = scratch::scratch("wp5333-boost");
    let mut table = format!("{CAT}#define INC(x) CAT(INC_, x)\n#define DEC(x) CAT(DEC_, x)\n");
    for k in 0..256 {
        writeln!(table, "#define INC_{k} {}\n#define DEC_{} {k}", k + 1, k + 1).unwrap();
    }
    // Retain both review workloads in the ordinary suite. Their cost is
    // measured separately so the test has no host-dependent timing limit.
    for sites in [100, 200] {
        let mut source = table.clone();
        for k in 0..sites {
            writeln!(source, "#if INC({k}) > DEC({})\n#endif", k + 1).unwrap();
        }
        source.push_str("namespace legacy { int a; int moved(); }\n");
        check_source(&dir, &format!("{sites} table sites"), &source, true);
    }
}

#[test]
fn wp5333_numeric_memo_rejects_a_new_spelling() {
    use std::fmt::Write as _;

    let mut table = format!("{CAT}#define INC(x) CAT(INC_, x)\n#define DEC(x) CAT(DEC_, x)\n");
    for k in 0..32 {
        writeln!(table, "#define INC_{k} {}\n#define DEC_{} {k}", k + 1, k + 1).unwrap();
    }
    table.push_str("#if INC(0) > DEC(1)\n#endif\n#if INC(2) > DEC(3)\n#endif\n");
    check("decimal only", &table, "INC_0xff", true);
    // Same identifiers and punctuation, but decimal pieces cannot form
    // this pp-number. A cache keyed only by the root names loses the test.
    table.push_str("#if INC(0xff) > DEC(1)\n#endif\n");
    check_open_name(&table, "INC_0xff");
}

#[test]
fn wp5333_new_numeric_pieces_stay_local_to_their_site() {
    // No definition or written identifier spells these products. A memo
    // still has to preserve the new site's pieces for late paste queries.
    let src = format!(
        "{CAT}#define STEP(x) CAT(INC_,x)\n\
               #define MAKE(x) INC_0##x\n\
               #define JOIN(x,y) INC_0##x##y\n\
               #if STEP(0xaa)\n#endif\n\
               #if STEP(0xbb)\n#endif\n"
    );
    check("old numeric piece", &src, "MAKE(xaa)", false);
    check("new numeric piece", &src, "MAKE(xbb)", false);
    // An external definition of INC_ can supply a prefix that is
    // missing at either site. Bind it to isolate the memo's precision.
    check("open prefix", &src, "JOIN(xaa0,xbb)", false);
    let bound = format!("#define INC_ INC_\n{src}");
    check("bound old piece", &bound, "MAKE(xaa)", false);
    check("bound new piece", &bound, "MAKE(xbb)", false);
    check("pieces from different sites", &bound, "JOIN(xaa0,xbb)", true);
}
