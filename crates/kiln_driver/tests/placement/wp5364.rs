//! WP-5364. Reach includes command-line replacements expanded by a value
//! test before closing a static paste (spec/ast.md §4.3.1).

use super::{PlacementOptions, PpRecordScope, before, compile_with_clang, scratch, with_front_end};

const FORWARDED: &str = "#define CALL(x) MKA(x)\n#if CALL(X)\n#endif";

fn source(condition: &str) -> String {
    format!(
        "#define MKA(x) HA##x\n#define MK(x) HAVE_##x\n{condition}\n\
         namespace legacy {{ int MK(W); int moved(); }}\n"
    )
}

fn check(condition: &str, args: &[&str], admits: bool) {
    let dir = scratch::scratch("wp5364-reach");
    let src = source(condition);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, args, &src, scope, |u| {
                let verdict = u.at_opts(before(&src, "int moved();"), &PlacementOptions::off());
                assert_eq!(
                    verdict.is_ok(),
                    admits,
                    "{compat} {scope:?} {args:?}: {verdict:?}\n{src}"
                );
            });
        }
    }
}

#[test]
fn forwarded_operand_can_supply_a_missing_piece() {
    check(FORWARDED, &["-DX=VE_W"], false);
    check("#define CALL(x) MKA(x)\n#if CALL(ARG)\n#endif", &["-DARG=VE_W"], false);
    let guarded = format!("#ifdef ALT\n{FORWARDED}\n#endif");
    check(&guarded, &["-DALT", "-DX=VE_W"], false);
    check(&guarded, &["-DX=VE_W"], false);
    // Without -DX the test reaches HAX. No definition supplies VE_W.
    check(FORWARDED, &[], true);
    // -U leaves __GNUC__ open, but supplies no replacement. Under A3'
    // a hypothetical replacement cannot license HAVE_W transitively.
    check("#define CALL(x) MKA(x)\n#if CALL(__GNUC__)\n#endif", &["-U__GNUC__"], true);
}

#[test]
fn command_line_replacements_reached_directly_through_aliases_and_pastes() {
    for (condition, arg) in [
        ("#if ROOT\n#endif", "-DROOT=HAVE_W"),
        ("#if CALL(VE_W)\n#endif", "-DCALL(x)=HA##x"),
        ("#if CALL(VE_W)\n#endif", "-DCALL=MKA"),
        ("#define A ROOT\n#if A\n#endif", "-DROOT=HAVE_W"),
        ("#define A CALL\n#if A(VE_W)\n#endif", "-DCALL(x)=HA##x"),
        ("#define JOIN(x) RO##x\n#if JOIN(OT)\n#endif", "-DROOT=HAVE_W"),
        ("#define JOIN(x) CA##x\n#if JOIN(LL)(VE_W)\n#endif", "-DCALL(x)=HA##x"),
    ] {
        check(condition, &[arg], false);
    }
}

#[test]
fn dynamic_builtins_cannot_supply_static_paste_pieces() {
    check("#define CALL(x) MKA(x)\n#if CALL(__COUNTER__)\n#endif", &[], false);
    // Pasting a string literal would be ill-formed in an evaluated arm.
    check("#define CALL(x) MKA(x)\n#if 1\n#elif CALL(__FILE__)\n#endif", &[], false);
}

#[test]
fn unreached_and_unexpanded_replacements_do_not_open_the_product() {
    check("#if MKA(VE_Z)\n#endif", &["-DROOT=HAVE_W"], true);
    check("#if defined(ROOT)\n#endif", &["-DROOT=HAVE_W"], true);
    // No argument prescan for the parameter adjacent to ##. This tests
    // HAX, not HAVE_W, even when X has a command-line replacement.
    check("#if MKA(X)\n#endif", &["-DX=VE_W"], true);
}

#[test]
fn alternate_definition_moves_the_cut_to_another_namespace() {
    let dir = scratch::scratch("wp5364-clang");
    let src = source(FORWARDED);
    let mut checked = false;
    for clang in ["clang++-19", "clang++-22"] {
        if std::process::Command::new(clang).arg("--version").output().is_err() {
            continue;
        }
        checked = true;
        let legacy = format!("{src}auto witness = &legacy::moved;\n");
        compile_with_clang(clang, &dir, &legacy, &["-DX=VE_W"]);
        compile_with_clang(clang, &dir, &legacy, &[]);
        // Do not insert scope tokens in a live #if. Changing X to 0
        // makes the test read HA0 and lets the declaration expand HAVE_W.
        let shifted = format!("{src}auto witness = &shifted::moved;\n");
        compile_with_clang(
            clang,
            &dir,
            &shifted,
            &["-DX=0", "-DHAVE_W=first; } namespace shifted { int second"],
        );
    }
    assert!(checked, "expected clang++-19 or clang++-22 on PATH");
}

/// A3' licenses external names in this run only. A new CALL replacement
/// in another configuration cannot in turn license `HAVE_W`. A value read
/// of OPEN does not itself test definedness ([cpp.cond]).
#[test]
fn wp5364_external_licenses_are_not_transitive() {
    for (condition, arg) in [
        ("#ifdef CALL\n#if CALL(VE_W)\n#endif\n#endif", "-DCALL=MKA"),
        ("#if 1\n#elif CALL(VE_W)\n#endif", "-DCALL=MKA"),
        ("#if 1\n#elif OPEN\n#endif", "-DOPEN=MK(W)"),
        ("#if OPEN || MKA(VE_Z)\n#endif", "-DOPEN=MK(W)"),
    ] {
        check(condition, &[], true);
        check(condition, &[arg], false);
    }
}

/// [cpp.subst] A forwarded predefined value supplies no `VE_W` piece.
#[test]
fn wp5364_forwarded_predefines_do_not_open_unrelated_products() {
    for value in ["P", "__aarch64__"] {
        check(
            &format!("#define P __GNUC__\n#define CALL(x) MKA(x)\n#if CALL({value})\n#endif"),
            &[],
            true,
        );
    }
}

/// [cpp.concat] Only a stable, dominating one-argument paste can
/// exclude the command-line replacement of its raw operand.
#[test]
fn wp5364_raw_argument_needs_a_stable_callee() {
    for condition in [
        "#define CAT(x) HA##x\n#if CAT(X)\n#endif\n#undef CAT",
        "#define CAT(x) HA##x\n#if CAT(X)\n#endif\n#pragma push_macro(\"CAT\")\n#pragma pop_macro(\"CAT\")",
        "#if 1\n#define CAT(x) HA##x\n#else\n#define CAT(x) x\n#endif\n#if CAT(X)\n#endif",
        "#if 1\n#define CAT(x) HA##x\n#else\n#define CAT(x,y) HA##x\n#endif\n#if CAT(X)\n#endif",
        "#if 1\n#elif CAT(X)\n#endif\n#define CAT(x) HA##x",
    ] {
        check(condition, &["-DX=VE_W"], false);
    }
}
