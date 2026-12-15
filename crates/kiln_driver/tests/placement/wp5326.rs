use std::path::Path;

use super::{
    ExternalMacroNeutrality, NonNeutralMacroReason, PlacementAssumptions, PpRecordScope, R, Unit,
    UnknownNeutralityReason, after, before, external_macro_neutrality, non_neutral_external_macros,
    scratch, with_front_end,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const IDENTITY_AFTER_CUT: &str = "\
namespace legacy { int s();
#ifdef A
int ma();
#endif
#ifdef B
int mb();
#endif
}
#ifdef A
#define namespace namespace
#endif
";

const IDENTITY_BEFORE_CUT: &str = "\
#ifdef A
#define namespace namespace
#endif
namespace legacy { int s();
#ifdef A
int ma();
#endif
#ifdef B
int mb();
#endif
}
";

fn with_c17_front_end(
    dir: &Path,
    compat: &str,
    extra_args: &[&str],
    src: &str,
    scope: PpRecordScope,
    inspect: impl FnOnce(Unit<'_>) + Send,
) {
    let c_path = dir.join("unit.c");
    std::fs::write(&c_path, src).unwrap();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.pp_record = true;
    opts.pp_record_scope = scope;
    opts.decl_extents = true;
    let mut argv: Vec<String> = vec![
        "-x".into(),
        "c".into(),
        "-std=c17".into(),
        compat.into(),
        "-I".into(),
        dir.to_string_lossy().into_owned(),
        "-fsyntax-only".into(),
    ];
    argv.extend(extra_args.iter().map(|s| (*s).to_owned()));
    argv.push("unit.c".into());
    let res = kiln_driver::front_end::run_front_end("kiln", &argv, opts, |fe| {
        let main = fe.main_file.unwrap();
        let pp = fe.pp.record().unwrap();
        inspect(Unit { ast: fe.ast, sm: fe.sm, pp, main });
    })
    .unwrap();
    assert_eq!(res.errors, 0, "{compat} {extra_args:?} failed on:\n{src}");
    assert_eq!(res.driver_errors, 0, "{compat} {extra_args:?} driver errors on:\n{src}");
    assert!(res.value.is_some(), "{compat} {extra_args:?} did not run callback on:\n{src}");
}

fn assert_refused(
    dir: &Path,
    compat: &str,
    flags: &[&str],
    src: &str,
    at: usize,
    expect_cond: bool,
    label: &str,
) {
    with_front_end(dir, compat, flags, src, PpRecordScope::Structure, |u| {
        let got = u.at(at);
        let ok = if expect_cond {
            matches!(got, Err(R::ConditionalArmChangesScope { .. }))
        } else {
            matches!(got, Err(R::ConditionalArmChangesScope { .. } | R::UnknownText))
        };
        assert!(ok, "{label} {compat} {flags:?}: expected refusal, got {got:?}");
    });
}

#[test]
fn wp5326_identity_self_define_after_cut_certifies_both_arms() {
    let dir = scratch::scratch("wp5326-after-cut");
    assert_eq!(before(IDENTITY_AFTER_CUT, "int s();"), 19);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for (flag, live_member) in [("-DA", "int ma();"), ("-DB", "int mb();")] {
                with_front_end(&dir, compat, &[flag], IDENTITY_AFTER_CUT, scope, |u| {
                    let opening = u.ns("legacy");
                    let offsets = [
                        before(IDENTITY_AFTER_CUT, "int s();"),
                        after(IDENTITY_AFTER_CUT, "int s();"),
                        before(IDENTITY_AFTER_CUT, live_member),
                        after(IDENTITY_AFTER_CUT, live_member),
                        before(IDENTITY_AFTER_CUT, "}\n"),
                    ];
                    for at in offsets {
                        for ev in [u.at_ev(at), u.at_in_ev(at, opening)] {
                            let ev = ev.unwrap_or_else(|e| {
                                panic!("{compat} {scope:?} {flag} offset {at}: {e:?}")
                            });
                            assert_eq!(ev.placement.opening, opening);
                            assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                        }
                    }
                    if scope == PpRecordScope::Full {
                        assert_eq!(
                            external_macro_neutrality(u.ast, u.sm, u.pp, "namespace"),
                            ExternalMacroNeutrality::HeadNeutral,
                            "{compat} {flag}: identity self-define should be head-neutral",
                        );
                        assert!(
                            !non_neutral_external_macros(u.ast, u.sm, u.pp)
                                .contains_key("namespace"),
                            "{compat} {flag}: identity self-define should not be non-neutral",
                        );
                    }
                });
            }
        }
    }
}

#[test]
fn wp5326_identity_self_define_before_cut_and_non_keyword_certify() {
    let dir = scratch::scratch("wp5326-before-cut");
    let non_keyword = "\
#ifdef A
#define id id
#endif
struct Pair { int a, b; };
int id(Pair);
struct Holder { int id; };
namespace legacy {
  int x = id({1, 2});
  /*cut*/
}
";
    for compat in COMPATS {
        for (flag, live_member) in [("-DA", "int ma();"), ("-DB", "int mb();")] {
            with_front_end(
                &dir,
                compat,
                &[flag],
                IDENTITY_BEFORE_CUT,
                PpRecordScope::Structure,
                |u| {
                    let opening = u.ns("legacy");
                    for at in [
                        before(IDENTITY_BEFORE_CUT, "int s();"),
                        after(IDENTITY_BEFORE_CUT, live_member),
                        before(IDENTITY_BEFORE_CUT, "}\n"),
                    ] {
                        let ev = u.at_ev(at).unwrap_or_else(|e| {
                            panic!("before-cut {compat} {flag} offset {at}: {e:?}")
                        });
                        assert_eq!(ev.placement.opening, opening);
                        assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                    }
                },
            );
            with_front_end(&dir, compat, &[flag], non_keyword, PpRecordScope::Structure, |u| {
                let opening = u.ns("legacy");
                let ev = u.at_ev(before(non_keyword, "/*cut*/")).unwrap();
                assert_eq!(ev.placement.opening, opening);
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
            });
        }
    }
}

#[test]
fn wp5326_c17_route_identity_keywords_certify_and_bad_twins_refuse() {
    let dir = scratch::scratch("wp5326-c17");
    let c_after = "\
typedef int my_int;
struct S { my_int x; };
extern int s(void);
#ifdef A
int ma(void);
#endif
#ifdef B
int mb(void);
#endif
#ifdef A
#define struct struct
#define typedef typedef
#define extern extern
#endif
";
    let c_before = "\
#ifdef A
#define struct struct
#define typedef typedef
#define extern extern
#endif
typedef int my_int;
struct S { my_int x; };
extern int s(void);
#ifdef A
int ma(void);
#endif
#ifdef B
int mb(void);
#endif
";
    let c_non_identity = "\
extern int s(void);
#ifdef B
int mb(void);
#endif
#ifdef A
#define extern static extern
#endif
";
    let c_tested = "\
extern int s(void);
#ifdef B
int mb(void);
#endif
#ifdef A
#define extern extern
#endif
#ifdef extern
int tested_arm(void);
#endif
";
    for compat in COMPATS {
        for (label, src) in [("c17-after", c_after), ("c17-before", c_before)] {
            for (flag, member) in [("-DA", "int ma(void);"), ("-DB", "int mb(void);")] {
                with_c17_front_end(&dir, compat, &[flag], src, PpRecordScope::Structure, |u| {
                    for at in [after(src, "extern int s(void);"), after(src, member)] {
                        let ev = u.at_ev(at).unwrap_or_else(|e| {
                            panic!("{label} {compat} {flag} offset {at}: {e:?}")
                        });
                        assert_eq!(ev.placement.opening, u.ast.tu);
                        assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                    }
                });
            }
        }
        for (label, src) in [("c17-non-identity", c_non_identity), ("c17-tested", c_tested)] {
            with_c17_front_end(&dir, compat, &["-DB"], src, PpRecordScope::Structure, |u| {
                let got = u.at(after(src, "int mb(void);"));
                assert!(
                    matches!(got, Err(R::ConditionalArmChangesScope { .. })),
                    "{label} {compat}: expected refusal, got {got:?}",
                );
            });
        }
    }
}

#[test]
fn wp5326_refuses_non_identity_ordering_and_cond_test_twins() {
    let dir = scratch::scratch("wp5326-refuse-non-id");

    // Non-identity `#define namespace inline namespace` AFTER the cut must
    // still refuse (no ordering-based bypass for directives after the cut).
    let non_id_after = IDENTITY_AFTER_CUT
        .replace("#define namespace namespace", "#define namespace inline namespace");
    let non_id_before = IDENTITY_BEFORE_CUT
        .replace("#define namespace namespace", "#define namespace inline namespace");

    // Conditional definedness / `#if` tests observe `#define namespace namespace`.
    let tested_ifdef = format!("{IDENTITY_AFTER_CUT}#ifdef namespace\nint extra();\n#endif\n");
    let tested_defined =
        format!("{IDENTITY_AFTER_CUT}#if defined(namespace)\nint extra();\n#endif\n");
    let tested_bare_if = format!("{IDENTITY_AFTER_CUT}#if namespace\nint extra();\n#endif\n");

    for compat in COMPATS {
        for (label, src, flags) in [
            ("non-identity after cut (-DB)", non_id_after.as_str(), "-DB"),
            ("non-identity after cut (-DA)", non_id_after.as_str(), "-DA"),
            ("non-identity before cut (-DB)", non_id_before.as_str(), "-DB"),
            ("non-identity before cut (-DA)", non_id_before.as_str(), "-DA"),
            ("ifdef namespace (-DB)", tested_ifdef.as_str(), "-DB"),
            ("ifdef namespace (-DA)", tested_ifdef.as_str(), "-DA"),
            ("defined(namespace) (-DB)", tested_defined.as_str(), "-DB"),
            ("bare #if namespace (-DB)", tested_bare_if.as_str(), "-DB"),
        ] {
            let at = before(src, "int s();");
            assert_refused(&dir, compat, &[flags], src, at, true, label);
        }
    }
}

#[test]
fn wp5326_refuses_function_like_undef_cmdline_paste_pragma_and_unread_twins() {
    let dir = scratch::scratch("wp5326-refuse-edges");

    let func_ns =
        IDENTITY_AFTER_CUT.replace("#define namespace namespace", "#define namespace() namespace");
    let func_id_bare = "\
#ifdef A
#define id(x) id(x)
#endif
namespace legacy {
  int id;
  /*cut*/
}
";
    let func_id_braced_arg = "\
#ifdef A
#define id(x) id(x)
#endif
struct Pair { int a, b; };
int id(Pair);
namespace legacy {
  int x = id({1, 2});
  /*cut*/
}
";
    let undef_redef = IDENTITY_AFTER_CUT.replace(
        "#define namespace namespace",
        "#define namespace namespace\n#undef namespace\n#define namespace inline namespace",
    );
    let undef_only = IDENTITY_AFTER_CUT
        .replace("#define namespace namespace", "#define namespace namespace\n#undef namespace");
    let second_non_id =
        format!("{IDENTITY_AFTER_CUT}#ifdef C\n#define namespace inline namespace\n#endif\n");
    let paste_ns =
        IDENTITY_AFTER_CUT.replace("#define namespace namespace", "#define namespace name##space");
    let push_macro_ns = format!("#pragma push_macro(\"namespace\")\n{IDENTITY_AFTER_CUT}");
    let unread_inc_ns = format!("{IDENTITY_AFTER_CUT}#ifdef C\n#include UNREAD_HDR\n#endif\n");

    for compat in COMPATS {
        for (label, src, at, expect_cond) in [
            ("function-like namespace()", func_ns.as_str(), before(&func_ns, "int s();"), true),
            ("function-like id(x) bare", func_id_bare, before(func_id_bare, "/*cut*/"), true),
            (
                "function-like id(x) braced arg",
                func_id_braced_arg,
                before(func_id_braced_arg, "/*cut*/"),
                true,
            ),
            (
                "undef + non-identity redef",
                undef_redef.as_str(),
                before(&undef_redef, "int s();"),
                true,
            ),
            ("undef alone", undef_only.as_str(), before(&undef_only, "int s();"), true),
            (
                "second skipped non-identity def",
                second_non_id.as_str(),
                before(&second_non_id, "int s();"),
                true,
            ),
            ("token paste name##space", paste_ns.as_str(), before(&paste_ns, "int s();"), true),
            (
                "pragma push_macro",
                push_macro_ns.as_str(),
                before(&push_macro_ns, "int s();"),
                false,
            ),
            (
                "unread skipped include",
                unread_inc_ns.as_str(),
                before(&unread_inc_ns, "int s();"),
                true,
            ),
        ] {
            assert_refused(&dir, compat, &["-DB"], src, at, expect_cond, label);
        }

        // Command-line `-Dnamespace=...` and `-Unamespace` make `namespace`
        // open under A3' and must refuse even alongside `#define namespace namespace`.
        for (label, flag) in [
            ("cmdline -Dnamespace=inline namespace", "-Dnamespace=inline namespace"),
            ("cmdline -Dnamespace=namespace", "-Dnamespace=namespace"),
            ("cmdline -Unamespace", "-Unamespace"),
        ] {
            let at = before(IDENTITY_AFTER_CUT, "int s();");
            assert_refused(&dir, compat, &["-DB", flag], IDENTITY_AFTER_CUT, at, false, label);
        }
    }
}

#[test]
fn wp5326_external_macro_neutrality_refuses_non_identity_twins() {
    let dir = scratch::scratch("wp5326-neutrality");
    let non_id = IDENTITY_AFTER_CUT
        .replace("#define namespace namespace", "#define namespace inline namespace");
    let func_ns =
        IDENTITY_AFTER_CUT.replace("#define namespace namespace", "#define namespace() namespace");
    let push_ns = format!("#pragma push_macro(\"namespace\")\n{IDENTITY_AFTER_CUT}");

    for compat in COMPATS {
        // Live non-identity or function-like -> NonNeutral(ScopeKeyword).
        for (label, src) in [("live non-identity", &non_id), ("live function-like", &func_ns)] {
            with_front_end(&dir, compat, &["-DA"], src, PpRecordScope::Full, |u| {
                assert!(
                    matches!(
                        external_macro_neutrality(u.ast, u.sm, u.pp, "namespace"),
                        ExternalMacroNeutrality::NonNeutral(p)
                            if p.reason == NonNeutralMacroReason::ScopeKeyword
                    ),
                    "{label} {compat}: expected NonNeutral(ScopeKeyword)",
                );
            });
        }
        // Skipped non-identity or function-like -> Unknown(SkippedDefine).
        for (label, src) in [("skipped non-identity", &non_id), ("skipped function-like", &func_ns)]
        {
            with_front_end(&dir, compat, &["-DB"], src, PpRecordScope::Full, |u| {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "namespace"),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{label} {compat}",
                );
            });
        }
        // `#pragma push_macro("namespace")` -> Unknown(PushPopMacro).
        for flag in ["-DA", "-DB"] {
            with_front_end(&dir, compat, &[flag], &push_ns, PpRecordScope::Full, |u| {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "namespace"),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::PushPopMacro),
                    "push_macro {compat} {flag}",
                );
            });
        }
    }
}
