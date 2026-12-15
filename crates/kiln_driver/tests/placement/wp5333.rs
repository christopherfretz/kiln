//! Derived tests in user conditions, including inactive source (WP-5333).

use super::{PlacementOptions, PpRecordScope, before, scratch, with_front_end};

const DEFS: &str = "#define MKA(x) HA##x\n#define MK(x) HAVE_##x\n";

fn check(label: &str, condition: &str, declaration: &str, admits: bool) {
    let dir = scratch::scratch("wp5333-derived-tests");
    check_in(&dir, label, condition, declaration, admits);
}

fn check_in(dir: &std::path::Path, label: &str, condition: &str, declaration: &str, admits: bool) {
    let source =
        format!("{DEFS}{condition}\nnamespace legacy {{ int {declaration}; int moved(); }}\n");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir, compat, &[], &source, scope, |u| {
                let cut = before(&source, "int moved();");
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
    for (label, test) in [
        ("forwarded", "#define CALL(x) MKA(x)\n#if CALL(VE_Z)"),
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
            for (decl, admits) in [("HAVE_Z", false), ("other", true), ("MK(W)", true)] {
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
