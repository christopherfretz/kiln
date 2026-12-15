//! Derived tests in user conditions, including inactive source (WP-5311).

use super::{PlacementOptions, PpRecordScope, before, scratch, with_front_end};

const DEFS: &str = "#define MKA(x) HA##x\n#define MK(x) HAVE_##x\n";

fn check(label: &str, condition: &str, declaration: &str, admits: bool) {
    let dir = scratch::scratch("wp5311-derived-tests");
    let source =
        format!("{DEFS}{condition}\nnamespace legacy {{ int {declaration}; int moved(); }}\n");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], &source, scope, |u| {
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
fn wp5311_derived_conditional_identifier_is_open() {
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
fn wp5311_derived_tests_preserve_other_products_and_unexpanded_operands() {
    check("no test", "", "MK(Z)", true);
    check("different product", "#if MKA(VE_Z)\n#endif", "MK(W)", true);
    check("defined", "#if defined(MKA)\n#endif", "MK(Z)", true);
    check("defined bare", "#if defined MKA\n#endif", "MK(Z)", true);
    check("ifdef", "#ifdef MKA\n#endif", "MK(Z)", true);
    let known = "#define HAVE_Z stable\n#if MKA(VE_Z)\n#endif";
    // A read definition does not become open through a value test. Static
    // paste closure still rejects a product already in the macro table.
    check("known spelled", known, "HAVE_Z", true);
    check("known pasted", known, "MK(Z)", false);
}

#[test]
fn wp5311_unreplayable_tests_block_identifier_but_not_number_pastes() {
    for (label, test) in [
        ("forwarded", "#define CALL(x) MKA(x)\n#if CALL(VE_Z)"),
        ("variadic", "#define CALL(...) HA##__VA_ARGS__\n#if CALL(VE_Z)"),
        ("va_opt", "#define CALL(...) __VA_OPT__(HA##VE_Z)\n#if CALL(x)"),
        ("bare alias", "#define CALL MKA\n#if CALL(VE_Z)"),
        ("skipped malformed", "#if 0\n#if MKA(+)\n#endif"),
    ] {
        let condition = format!("{test}\n#endif\n#define NUMBER(x) 1##x");
        check(label, &condition, "MK(W)", false);
        check(label, &condition, "v = NUMBER(2)", true);
    }
}
