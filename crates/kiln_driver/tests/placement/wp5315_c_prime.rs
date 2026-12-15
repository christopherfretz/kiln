//! WP-5315 × WP-5333. A3' tests include skipped value tests. Two pieces
//! from separate sites cannot make a new open name [cpp.concat], but a
//! single skipped site containing both pieces can.
use super::{
    COMPATS, MacroNameStatus, PlacementOptions, PpRecordScope, before, macro_name_status, native,
    replay, scratch, with_front_end,
};
use kiln_driver::UnknownNeutralityReason;
use std::path::Path;

fn assert_scope(dir: &Path, source: &str, flags: &[&str], scope: &str) {
    let pasted = source.replace("int moved();", "int marker; int moved();");
    let checked = format!("{pasted}\nusing Marker = decltype({scope}::marker);\n");
    native(dir, &checked, flags);
}

fn check_pair(
    dir: &Path,
    prefix: &str,
    declaration: &str,
    pieces: (&str, &str),
    conditional: bool,
) {
    let (left, right) = pieces;
    let name = format!("{left}{right}");
    for related in [false, true] {
        let rhs = if related { right } else { "unrelated" };
        let source = format!(
            "{prefix}\n#define CAT2(a,b) a##b\n#if 0\n#if CAT2({left},{rhs})\n#endif\n#if CAT2(other,{right})\n#endif\n#endif\nnamespace legacy {{ int {declaration}; int moved(); }}\n"
        );
        // Both commands are well-formed. Only the related twin permits
        // an external definition of the product under A3'. Its replacement
        // moves the *same paste* into a different namespace [cpp.rescan].
        assert_scope(dir, &source, &["-UALT"], "legacy");
        assert_scope(dir, &source, &["-DALT"], "legacy");
        if related {
            let define = format!("-D{name}=first; }} namespace shifted {{ int second");
            assert_scope(dir, &source, &["-DALT", &define], "shifted");
        }
        for compat in COMPATS {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir, compat, &["-UALT"], &source, scope, |u| {
                    let cut = before(&source, "int moved");
                    let off = PlacementOptions::off();
                    let discover = PlacementOptions::off().with_a7_discover_all();
                    if related {
                        for opts in [
                            &off,
                            &discover,
                            &PlacementOptions::off().with_a7_allowlist([name.as_str()]),
                        ] {
                            assert!(
                                u.at_opts(cut, opts).is_err(),
                                "{compat} {scope:?} {opts:?} {source}"
                            );
                        }
                    } else if conditional {
                        replay(&u, cut, &[], &[&name]);
                    } else {
                        let baseline =
                            u.at_opts(cut, &off).unwrap_or_else(|e| panic!("{e:?} {source}"));
                        assert!(baseline.assumed_paste_products.is_none());
                        assert_eq!(u.at_opts(cut, &discover), Ok(baseline));
                    }
                    if scope == PpRecordScope::Full {
                        let status = macro_name_status(u.ast, u.sm, u.pp, &[&name], &discover);
                        let expected = if related {
                            MacroNameStatus::Unknown(UnknownNeutralityReason::DerivedTest)
                        } else {
                            MacroNameStatus::Absent
                        };
                        assert_eq!(status[0].verdict, expected, "{source}");
                    }
                });
            }
        }
    }
}

#[test]
fn wp5315_c_prime_unrelated_mk_w_stays_in_legacy() {
    let dir = scratch::scratch("wp5315-mk-w");
    for test in [
        "#define CALL(x) MKA(x)\n#if CALL(VE_Z)",
        "#define CALL(...) HA##__VA_ARGS__\n#if CALL(VE_Z)",
        "#define CALL(...) __VA_OPT__(HA##VE_Z)\n#if CALL(x)",
        "#define CALL MKA\n#if CALL(VE_Z)",
        "#if 0\n#if MKA(+)\n#endif",
    ] {
        // ALT changes HAVE_Z. Each live test can form HAVE_Z, and the
        // malformed inactive test stays inactive. None can form HAVE_W.
        let prefix = format!(
            "#define MKA(x) HA##x\n#define MK(x) HAVE_##x\n#ifdef ALT\n#define HAVE_Z 1\n#endif\n{test}\n#endif\n#define NUMBER(x) 1##x"
        );
        check_pair(&dir, &prefix, "MK(W)", ("HA", "VE_W"), false);
    }
}

#[test]
fn wp5315_c_prime_suffix_pastes_do_not_supply_item_info() {
    let dir = scratch::scratch("wp5315-suffix-cc");
    let join = "#define JOIN(a,b) a##b";
    let alternate = format!("#ifndef ALT\n{join}\n#else\n#define JOIN(a,b) OTHER_##b\n#endif");
    for (helper, limit) in [
        (join, "UINT_C(4294967295)"),
        (join, "UINT_C(STEM)"),
        (join, "UINT_C(1) || SECOND"),
        (alternate.as_str(), "UINT_C(2)"),
    ] {
        // ALT changes the suffix and, in the last row, the helper.
        // Even a non-numeric rescan cannot supply item_ or Info here.
        let prefix = format!(
            "{helper}\n#define ADD_U(v,suffix) JOIN(v##U, suffix)\n#ifdef ALT\n#define SUFFIX L\n#define STEMUL 1\n#else\n#define SUFFIX LL\n#endif\n#define UINT_C(v) ADD_U(v, SUFFIX)\n#define SECOND UINT_C(STEM)\n#define LIMIT {limit}\n#if LIMIT > 0\n#endif"
        );
        for conditional in [false, true] {
            let mk = if conditional { super::CONDITIONAL } else { "#define MK(x) item_##x\n" };
            check_pair(
                &dir,
                &format!("{prefix}\n{mk}"),
                "MK(Info)",
                ("ite", "m_Info"),
                conditional,
            );
        }
    }
}
