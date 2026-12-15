//! WP-5316. Forwarded paste arguments under A7 ([cpp.subst], spec/ast.md §4.3.1).

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use super::{
    AssumedExternalMacros, ExternalMacroNeutrality, PlacementAssumptions, PlacementOptions,
    PpRecordScope, Unit, before, external_macro_neutrality_with_options, scratch, with_front_end,
};
use kiln_driver::{
    AssumedPasteName, AssumedPasteProducts, PasteNameRole, PasteSiteKind, PasteUnclosed,
    paste_closure,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];
const COND_Q: &str = "#if 1\n#define Q(x) HAVE_##x\n#endif\n";
const OPEN_Q: &str = "#ifndef Q\n#define Q(x) HAVE_##x\n#endif\n";

fn prod(name: &str) -> AssumedPasteName {
    AssumedPasteName { name: name.to_owned(), role: PasteNameRole::Product }
}

fn fwd(name: &str, product: &str) -> AssumedPasteName {
    AssumedPasteName {
        name: name.to_owned(),
        role: PasteNameRole::Forwarded { product: product.to_owned() },
    }
}

fn str_set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn native(dir: &Path, source: &str, flags: &[&str]) {
    std::fs::write(dir.join("unit.cpp"), source).unwrap();
    for cc in ["clang++-19", "clang++-22"] {
        let result = Command::new(cc)
            .current_dir(dir)
            .args(["-std=c++20", "-fsyntax-only"])
            .args(flags)
            .arg("unit.cpp")
            .output();
        let Ok(out) = result else { continue };
        assert!(
            out.status.success(),
            "{cc} {flags:?}\n{source}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Replay helper checking discovery, exact `AssumedPasteName` receipt, `names()`,
/// exact `Allowlist` replay, and refusal whenever any single required name
/// (product OR forwarded token) is dropped.
fn replay(
    u: &Unit<'_>,
    cut: usize,
    external: &[&str],
    expected_entries: &[AssumedPasteName],
) {
    let base_policy = || {
        if external.is_empty() {
            PlacementOptions::off()
        } else {
            PlacementOptions::with_a5_allowlist(external.iter().copied())
        }
    };
    // A7 Off must always refuse forwarded paste sites.
    assert!(u.at_opts(cut, &base_policy()).is_err());
    if !external.is_empty() {
        assert!(u.at_opts(cut, &PlacementOptions::off().with_a7_discover_all()).is_err());
    }

    let discover = base_policy().with_a7_discover_all();
    let evidence = u.at_opts(cut, &discover).unwrap_or_else(|err| {
        panic!(
            "{err:?} with {discover:?} on {:?} at {cut} in {}",
            u.pp.scope(),
            u.sm.text(u.main)
        );
    });
    assert!(evidence.assumptions.contains(PlacementAssumptions::A7_PASTE_PRODUCTS));
    let expected = if expected_entries.is_empty() {
        AssumedPasteProducts::None
    } else {
        AssumedPasteProducts::Known(expected_entries.iter().cloned().collect())
    };
    assert_eq!(evidence.assumed_paste_products, expected);
    let expected_names: BTreeSet<&str> =
        expected_entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(evidence.assumed_paste_products.names(), expected_names);

    let a5 = if external.is_empty() {
        AssumedExternalMacros::None
    } else {
        AssumedExternalMacros::Known(str_set(external))
    };
    assert_eq!(evidence.assumed_external_macros, a5);

    let mut allowed: BTreeSet<String> =
        expected_names.iter().map(|s| (*s).to_owned()).collect();
    for dropped in &expected_names {
        let mut partial = allowed.clone();
        assert!(partial.remove(*dropped));
        assert!(
            u.at_opts(cut, &base_policy().with_a7_allowlist(partial)).is_err(),
            "dropping `{dropped}` from allowlist must refuse"
        );
    }
    for _ in 0..2 {
        let opts = base_policy().with_a7_allowlist(allowed.clone());
        assert_eq!(u.at_opts(cut, &opts), Ok(evidence.clone()));
        allowed.insert("unrelated".to_owned());
    }
    // Discovery must not poison subsequent queries under A7 Off.
    assert!(u.at_opts(cut, &PlacementOptions::off()).is_err());
}

/// Differential check on `Full` records: every recorded `MadeKind::Paste`
/// produced by `root` matches one closed `PasteSite` in `paste_closure(root)`
/// at the outermost spelling location (or enclosing body) with matching `via`.
fn check_forwarded_expansions(u: &Unit<'_>, root: &str, expected_via: &[&str]) {
    use kiln_pp::{MadeKind, Origin};
    let closure = paste_closure(u.ast, u.sm, u.pp, root);
    assert!(closure.regular, "{root}: {closure:?}");
    assert!(closure.products.is_some(), "{root}: {closure:?}");
    let mut matched = 0usize;
    for def in u.pp.defs().iter().filter(|d| u.ast.symbols().as_str(d.def.name()) == root) {
        let ix = u.pp.def_of(&def.def).unwrap();
        for exp in u.pp.expansions_of(ix) {
            let made = u
                .sm
                .expansion_entries(0)
                .filter_map(|entry| {
                    let Origin::Made { exp: Some(owner), kind: MadeKind::Paste, .. } =
                        u.pp.origin(u.sm, entry.info.base)
                    else {
                        return None;
                    };
                    (owner == exp).then(|| u.sm.span_text(entry.info.spelling_range()).unwrap())
                })
                .last()
                .expect("recorded paste");
            let found = closure.sites.iter().any(|site| {
                site.live
                    && site.via.iter().map(String::as_str).eq(expected_via.iter().copied())
                    && site
                        .outcome
                        .as_ref()
                        .is_ok_and(|prods| prods.iter().any(|p| p.spelling == made))
            });
            assert!(found, "paste `{made}` with via {expected_via:?} not in {closure:?}");
            matched += 1;
        }
    }
    assert!(matched > 0, "no recorded paste expansion for {root}");
}

fn refuse(label: &str, setup: &str, body: &str, flags: &[&str]) {
    let dir = scratch::scratch("wp5316-refuse");
    let source =
        format!("namespace n {{ int start();\n{setup}\n#if 0\n{body}\n#endif\nint end();\n}}");
    native(&dir, &source, flags);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, flags, &source, scope, |u| {
                let policy = PlacementOptions::with_a5_discover_all();
                let enabled = policy.clone().with_a7_discover_all();
                let early = u.at_opts(before(&source, "int start"), &enabled);
                assert!(early.is_ok(), "{label} {compat} {scope:?}: {early:?}");
                let cut = before(&source, "int end");
                let old = u.at_opts(cut, &policy);
                assert!(old.is_err(), "{label}: expected baseline refusal, got {old:?}");
                assert_eq!(u.at_opts(cut, &enabled), old, "{label} {compat} {scope:?}");
            });
        }
    }
}

fn held(dir: &Path, label: &str, source: &str, flags: &[&str]) {
    native(dir, source, flags);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir, compat, flags, source, scope, |u| {
                let cut = before(source, "int end");
                let policy = PlacementOptions::with_a5_discover_all();
                let enabled = policy.clone().with_a7_discover_all();
                let old = u.at_opts(cut, &policy);
                assert!(old.is_err(), "{label}: expected baseline refusal, got {old:?}");
                assert_eq!(u.at_opts(cut, &enabled), old, "{label} {compat} {scope:?}");
            });
        }
    }
}

#[test]
fn wp5316_positive_forwarding_ladder_and_depth_bound() {
    let dir = scratch::scratch("wp5316-ladder");
    let cases: [(&str, &str, &[&str], &[&str], Vec<AssumedPasteName>); 6] = [
        (
            "one-link-non-open",
            "#define Q(x) HAVE_##x\n#define R(x) Q(x)\nnamespace n { int R(Z); int end(); }",
            &[],
            &["R"],
            vec![prod("HAVE_Z"), fwd("Z", "HAVE_Z")],
        ),
        (
            "one-link-open-callee",
            "#ifndef Q\n#define Q(x) HAVE_##x\n#endif\n#define R(x) Q(x)\n\
             namespace n { int R(Z); int end(); }",
            &["Q"],
            &["R"],
            vec![prod("HAVE_Z"), fwd("Z", "HAVE_Z")],
        ),
        (
            "one-link-both-open",
            "#ifndef Q\n#define Q(x) HAVE_##x\n#endif\n\
             #ifndef R\n#define R(x) Q(x)\n#endif\n\
             namespace n { int R(Z); int end(); }",
            &["Q", "R"],
            &["R"],
            vec![prod("HAVE_Z"), fwd("Z", "HAVE_Z")],
        ),
        (
            "two-links",
            "#define Q(x) HAVE_##x\n#define R(x) Q(x)\n#define S(x) R(x)\n\
             namespace n { int S(Z); int end(); }",
            &[],
            &["S", "R"],
            vec![prod("HAVE_Z"), fwd("Z", "HAVE_Z")],
        ),
        (
            "three-links",
            "#define Q(x) HAVE_##x\n#define R(x) Q(x)\n#define S(x) R(x)\n#define T(x) S(x)\n\
             namespace n { int T(Z); int end(); }",
            &[],
            &["T", "S", "R"],
            vec![prod("HAVE_Z"), fwd("Z", "HAVE_Z")],
        ),
        (
            "depth-eight",
            "#define Q(x) HAVE_##x\n\
             #define L1(x) Q(x)\n#define L2(x) L1(x)\n#define L3(x) L2(x)\n#define L4(x) L3(x)\n\
             #define L5(x) L4(x)\n#define L6(x) L5(x)\n#define L7(x) L6(x)\n#define L8(x) L7(x)\n\
             namespace n { int L8(Z); int end(); }",
            &[],
            &["L8", "L7", "L6", "L5", "L4", "L3", "L2", "L1"],
            vec![prod("HAVE_Z"), fwd("Z", "HAVE_Z")],
        ),
    ];
    for (label, source, external, via, expected) in cases {
        native(&dir, source, &[]);
        for compat in COMPATS {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(&dir, compat, &[], source, scope, |u| {
                    replay(&u, before(source, "int end"), external, &expected);
                    if scope == PpRecordScope::Full {
                        check_forwarded_expansions(&u, "Q", via);
                        let cl = paste_closure(u.ast, u.sm, u.pp, "Q");
                        assert_eq!(
                            cl.products,
                            Some(expected.iter().cloned().collect()),
                            "{label}"
                        );
                    }
                });
            }
        }
    }

    // Depth 9 refuses with `PasteUnclosed::ForwardBound`.
    let depth9 = "#define Q(x) HAVE_##x\n\
                  #define L1(x) Q(x)\n#define L2(x) L1(x)\n#define L3(x) L2(x)\n#define L4(x) L3(x)\n\
                  #define L5(x) L4(x)\n#define L6(x) L5(x)\n#define L7(x) L6(x)\n#define L8(x) L7(x)\n\
                  #define L9(x) L8(x)\n\
                  namespace n { int L9(Z); int end(); }";
    held(&dir, "depth-nine", depth9, &[]);
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], depth9, PpRecordScope::Full, |u| {
            let cl = paste_closure(u.ast, u.sm, u.pp, "Q");
            assert_eq!(cl.products, None);
            assert!(
                cl.sites.iter().any(|s| s.outcome == Err(PasteUnclosed::ForwardBound)),
                "{cl:?}"
            );
        });
    }
}

#[test]
fn wp5316_multi_operand_literals_classes_and_flag_shape() {
    let dir = scratch::scratch("wp5316-shapes");

    // 1. Two forwarded tokens in one chain (`Suite`, `Case` -> `Suite_Case_Test`).
    let two_toks = "#define CAT(a, b) a##_##b##_Test\n\
                    #define MID(a, b) CAT(a, b)\n\
                    #define OUTER(a, b) MID(a, b)\n\
                    namespace n { int OUTER(Suite, Case); int end(); }";
    native(&dir, two_toks, &[]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], two_toks, scope, |u| {
                replay(
                    &u,
                    before(two_toks, "int end"),
                    &[],
                    &[
                        prod("Suite_Case_Test"),
                        fwd("Suite", "Suite_Case_Test"),
                        fwd("Case", "Suite_Case_Test"),
                    ],
                );
                if scope == PpRecordScope::Full {
                    check_forwarded_expansions(&u, "CAT", &["OUTER", "MID"]);
                }
            });
        }
    }

    // 2. Same parameter forwarded and also used unpasted, plus non-feeding expression arg.
    let unpasted_and_extra = "#define Q(name, val) int FLAGS_##name = (val)\n\
                              #define R(name, val) int name = 0; Q(name, val)\n\
                              namespace n { R(alpha, 1 + 2); int end(); }";
    native(&dir, unpasted_and_extra, &[]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], unpasted_and_extra, scope, |u| {
                replay(
                    &u,
                    before(unpasted_and_extra, "int end"),
                    &[],
                    &[prod("FLAGS_alpha"), fwd("alpha", "FLAGS_alpha")],
                );
            });
        }
    }

    // 3. Forwarded literal at a body site (receipt includes both product and forwarded literal).
    let fwd_body_lit = "#define Q(x) P_##x\n#define R(x) Q(x)\n#define B() R(LIT)\n\
                        namespace n { int B(); int end(); }";
    native(&dir, fwd_body_lit, &[]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], fwd_body_lit, scope, |u| {
                replay(
                    &u,
                    before(fwd_body_lit, "int end"),
                    &[],
                    &[prod("P_LIT"), fwd("LIT", "P_LIT")],
                );
                if scope == PpRecordScope::Full {
                    let cl = paste_closure(u.ast, u.sm, u.pp, "Q");
                    assert!(
                        cl.sites.iter().any(|s| {
                            matches!(&s.kind, PasteSiteKind::Body { of } if of == "B")
                                && s.via == vec!["R".to_owned()]
                        }),
                        "{cl:?}"
                    );
                }
            });
        }
    }

    // 4. Forwarded pp-number adds no Forwarded entry (plain product only, or None for Number).
    let pp_num_plain = "#define Q(x) P_##x\n#define R(x) Q(x)\n\
                        namespace n { int R(42); int end(); }";
    let pp_num_number = "#define Q(x) 1##x\n#define R(x) Q(x)\n\
                         namespace n { int k = R(42); int end(); }";
    for (src, entries) in [
        (pp_num_plain, vec![prod("P_42")]),
        (pp_num_number, Vec::new()),
    ] {
        native(&dir, src, &[]);
        for compat in COMPATS {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(&dir, compat, &[], src, scope, |u| {
                    replay(&u, before(src, "int end"), &[], &entries);
                });
            }
        }
    }

    // 5. Leaf and Number products formed from a forwarded identifier still emit
    // the Forwarded entry (and NO Product entry).
    let leaf_prod = "#define P_Z 7\n#define Q(x) P_##x\n#define R(x) Q(x)\n\
                     namespace n { int k = R(Z); int end(); }";
    let num_prod = "#define Q(x) 0x##x\n#define R(x) Q(x)\n\
                    namespace n { int k = R(FF); int end(); }";
    for (src, entries) in [
        (leaf_prod, vec![fwd("Z", "P_Z")]),
        (num_prod, vec![fwd("FF", "0xFF")]),
    ] {
        native(&dir, src, &[]);
        for compat in COMPATS {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(&dir, compat, &[], src, scope, |u| {
                    replay(&u, before(src, "int end"), &[], &entries);
                });
            }
        }
    }

    // 6. Reduced flag-declaration pattern with open `GTEST_FLAG`.
    let flag_shape = "#ifndef GTEST_FLAG\n#define GTEST_FLAG(name) FLAGS_gtest_##name\n#endif\n\
                      #define GTEST_DECLARE_bool_(name) extern bool GTEST_FLAG(name)\n\
                      namespace n {\n\
                      GTEST_DECLARE_bool_(also_run_disabled_tests);\n\
                      GTEST_DECLARE_bool_(break_on_failure);\n\
                      int end();\n\
                      }";
    native(&dir, flag_shape, &[]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], flag_shape, scope, |u| {
                replay(
                    &u,
                    before(flag_shape, "int end"),
                    &["GTEST_FLAG"],
                    &[
                        prod("FLAGS_gtest_also_run_disabled_tests"),
                        fwd("also_run_disabled_tests", "FLAGS_gtest_also_run_disabled_tests"),
                        prod("FLAGS_gtest_break_on_failure"),
                        fwd("break_on_failure", "FLAGS_gtest_break_on_failure"),
                    ],
                );
                if scope == PpRecordScope::Full {
                    check_forwarded_expansions(&u, "GTEST_FLAG", &["GTEST_DECLARE_bool_"]);
                }
            });
        }
    }
}

#[test]
fn wp5316_skipped_arms_headers_and_neutrality_agree() {
    let dir = scratch::scratch("wp5316-headers");
    std::fs::write(dir.join("live.h"), "int R(One);\n").unwrap();
    std::fs::write(dir.join("other.h"), "int R(Two);\n").unwrap();
    let source = format!(
        "{OPEN_Q}#define R(x) Q(x)\n\
         namespace n {{\n\
         #include \"live.h\"\n\
         #if 0\n\
         int R(Skipped);\n\
         #include \"other.h\"\n\
         #endif\n\
         int end();\n\
         }}"
    );
    native(&dir, &source, &[]);
    let expected = [
        prod("HAVE_One"),
        fwd("One", "HAVE_One"),
        prod("HAVE_Two"),
        fwd("Two", "HAVE_Two"),
        prod("HAVE_Skipped"),
        fwd("Skipped", "HAVE_Skipped"),
    ];
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], &source, scope, |u| {
                replay(&u, before(&source, "int end"), &["Q"], &expected);
                if scope == PpRecordScope::Full {
                    let off = external_macro_neutrality_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        "Q",
                        &PlacementOptions::off(),
                    );
                    assert_ne!(off.verdict, ExternalMacroNeutrality::HeadNeutral);

                    let discover = PlacementOptions::off().with_a7_discover_all();
                    let ev = external_macro_neutrality_with_options(
                        u.ast, u.sm, u.pp, "Q", &discover,
                    );
                    assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
                    assert!(ev.assumptions.contains(PlacementAssumptions::A7_PASTE_PRODUCTS));
                    assert_eq!(
                        ev.assumed_paste_products,
                        AssumedPasteProducts::Known(expected.iter().cloned().collect())
                    );

                    // Dropping any forwarded token from the allowlist refuses neutrality too.
                    let only_products = PlacementOptions::off()
                        .with_a7_allowlist(["HAVE_One", "HAVE_Two", "HAVE_Skipped"]);
                    let missing = external_macro_neutrality_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        "Q",
                        &only_products,
                    );
                    assert_ne!(missing.verdict, ExternalMacroNeutrality::HeadNeutral);

                    let exact = PlacementOptions::off()
                        .with_a7_allowlist(ev.assumed_paste_products.names());
                    let replayed =
                        external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "Q", &exact);
                    assert_eq!(replayed, ev);
                }
            });
        }
    }
}

#[test]
fn wp5316_forwarded_token_entries_and_expansion_attack_refuse() {
    let dir = scratch::scratch("wp5316-entry-attack");
    // Real attack demonstrating why forwarded tokens must be silent and in the receipt:
    // `-DZ=W "-DHAVE_W=x; } namespace evil { int y"` shifts the namespace of `end`
    // for `R(Z)` even though `HAVE_Z` is not a macro.
    let attack_src = "#define Q(x) HAVE_##x\n#define R(x) Q(x)\n\
                      namespace n { int R(Z); int end(); }\n";
    native(&dir, &format!("{attack_src}using n::end;"), &[]);
    native(
        &dir,
        &format!("{attack_src}using evil::end;"),
        &["-DZ=W", "-DHAVE_W=x; } namespace evil { int y"],
    );

    // Every name-table entry kind, reserved spelling, or built-in on the forwarded
    // token refuses with `PasteUnclosed::ForwardedEntry`.
    for (label, setup, arg, flags) in [
        ("live-define", "#define Z W", "Z", &[][..]),
        ("skipped-define", "#if 0\n#define Z W\n#endif", "Z", &[][..]),
        ("undef", "#undef Z", "Z", &[][..]),
        ("tested", "#ifdef Z\n#endif", "Z", &[][..]),
        ("push-pop", "#pragma push_macro(\"Z\")\n#pragma pop_macro(\"Z\")", "Z", &[][..]),
        ("cmdline-D", "", "Z", &["-DZ=W"][..]),
        ("cmdline-U", "", "Z", &["-UZ"][..]),
        ("platform", "", "__linux__", &[][..]),
        ("reserved-dunder", "", "__hidden", &[][..]),
        ("reserved-upper", "", "_Hidden", &[][..]),
        ("defined-op", "", "defined", &[][..]),
        ("line-builtin", "", "__LINE__", &[][..]),
        ("counter-builtin", "", "__COUNTER__", &[][..]),
    ] {
        refuse(
            label,
            &format!("{setup}\n{COND_Q}#define R(x) Q(x)"),
            &format!("int R({arg});"),
            flags,
        );
    }

    // Verify `ForwardedEntry` diagnostic in `paste_closure`.
    let defined_fwd = "#define Z W\n#define Q(x) HAVE_##x\n#define R(x) Q(x)\n\
                       namespace n { int R(Z); int end(); }";
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], defined_fwd, PpRecordScope::Full, |u| {
            let cl = paste_closure(u.ast, u.sm, u.pp, "Q");
            assert_eq!(cl.products, None);
            assert!(
                cl.sites.iter().any(|s| s.outcome == Err(PasteUnclosed::ForwardedEntry)),
                "{cl:?}"
            );
        });
    }

    // Direct `__LINE__` and `__COUNTER__` stay refused as built-ins too.
    for builtin_arg in ["__LINE__", "__COUNTER__"] {
        refuse(
            builtin_arg,
            COND_Q,
            &format!("int Q({builtin_arg});"),
            &[],
        );
    }
}

#[test]
fn wp5316_invalid_shapes_and_comma_splitting_refuse() {
    let dir = scratch::scratch("wp5316-shapes-refuse");
    // Bad outer arguments at forwarded call site.
    for (label, setup, call) in [
        ("empty-arg", "#define R(x) Q(x)", "R()"),
        ("two-tokens", "#define R(x) Q(x)", "R(One Two)"),
        ("parenthesized", "#define R(x) Q(x)", "R((Z))"),
        ("string-lit", "#define R(x) Q(x)", "R(\"text\")"),
        ("char-lit", "#define R(x) Q(x)", "R('c')"),
        ("punct", "#define R(x) Q(x)", "R(+)"),
        ("spliced", "#define R(x) Q(x)", "R(In\\\nfo)"),
        ("macro-call-arg", "#define ID(a) a\n#define R(x) Q(x)", "R(ID(Z))"),
        ("non-bare-prefix", "#define R(x) Q(pre x)", "R(Z)"),
        ("non-bare-suffix", "#define R(x) Q(x post)", "R(Z)"),
        ("non-bare-parens", "#define R(x) Q((x))", "R(Z)"),
        ("non-bare-paste", "#define R(x) Q(x##_suf)", "R(Z)"),
        ("non-bare-stringize", "#define R(x) Q(#x)", "R(Z)"),
        ("non-bare-call", "#define ID(a) a\n#define R(x) Q(ID(x))", "R(Z)"),
    ] {
        refuse(label, &format!("{COND_Q}{setup}"), call, &[]);
    }

    // Comma-containing macro argument splitting refuses.
    let comma_split = "#define COMMA ,\n\
                       #define Q2(a, b) HAVE_##b\n\
                       #define R2(a, b) Q2(a, b)\n\
                       namespace n { int start();\n#if 0\nR2(COMMA, Z);\n#endif\nint end(); }";
    native(&dir, comma_split, &[]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], comma_split, scope, |u| {
                let cut = before(comma_split, "int end");
                assert!(
                    u.at_opts(cut, &PlacementOptions::with_a5_discover_all().with_a7_discover_all())
                        .is_err()
                );
                if scope == PpRecordScope::Full {
                    let cl = paste_closure(u.ast, u.sm, u.pp, "Q2");
                    assert_eq!(cl.products, None);
                    assert!(
                        cl.sites.iter().any(|s| s.outcome == Err(PasteUnclosed::ForwardedShape)),
                        "{cl:?}"
                    );
                }
            });
        }
    }
}

#[test]
fn wp5316_variadic_links_refuse() {
    let dir = scratch::scratch("wp5316-variadic");

    // Attack: variadic callee absorbs comma injected by `-DM=p,q`, shifting `y`
    // from `Z` (`HAVE_Z`) to `q` (`HAVE_q`).
    let variadic_attack = "#define Q(x) HAVE_##x\n\
                           #define R1(x, y, ...) Q(y)\n\
                           #define R2(a, b) R1(a, b)\n\
                           namespace n { int R2(M, Z); int end(); }\n";
    native(&dir, &format!("{variadic_attack}int use_z = n::HAVE_Z;"), &[]);
    native(
        &dir,
        &format!("{variadic_attack}int use_q = n::HAVE_q;"),
        &["-DM=p,q"],
    );
    held(&dir, "variadic-callee", variadic_attack, &[]);
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], variadic_attack, PpRecordScope::Full, |u| {
            let cl = paste_closure(u.ast, u.sm, u.pp, "Q");
            assert_eq!(cl.products, None);
            assert!(
                cl.sites.iter().any(|s| s.outcome == Err(PasteUnclosed::VariadicLink)),
                "{cl:?}"
            );
        });
    }

    for (label, setup, call) in [
        ("va-args-forwarded", "#define R(...) Q(__VA_ARGS__)", "R(Z)"),
        ("named-variadic-param", "#define R(args...) Q(args)", "R(Z)"),
        ("va-args-paste", "#define V(...) HAVE_##__VA_ARGS__", "V(Z)"),
        ("gnu-comma-va-args", "#define V(a, ...) a, ## __VA_ARGS__", "V(1, 2)"),
        ("va-opt-on-path", "#define R(x, ...) Q(x) __VA_OPT__(;)", "R(Z, 1)"),
        ("variadic-at-text", "#define V(x, ...) HAVE_##x", "V(Z, 1)"),
        (
            "variadic-at-body",
            "#define V(x, ...) HAVE_##x\n#define B() V(Z, 1)",
            "B()",
        ),
    ] {
        refuse(label, &format!("{COND_Q}{setup}"), call, &[]);
    }
}

#[test]
fn wp5316_cycles_bounds_regularity_products_taint_and_directives_refuse() {
    let dir = scratch::scratch("wp5316-bounds-and-misc");

    // 1. Forwarding cycle refuses with `PasteUnclosed::ForwardCycle`.
    let cycle = "#define Q(x) HAVE_##x\n\
                 #define A(x) B(x) Q(x)\n\
                 #define B(x) A(x)\n\
                 namespace n { int start();\n#if 0\nA(Z);\n#endif\nint end(); }";
    held(&dir, "cycle", cycle, &[]);
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], cycle, PpRecordScope::Full, |u| {
            let cl = paste_closure(u.ast, u.sm, u.pp, "Q");
            assert_eq!(cl.products, None);
            assert!(
                cl.sites.iter().any(|s| s.outcome == Err(PasteUnclosed::ForwardCycle)),
                "{cl:?}"
            );
        });
    }

    // 2. More than 256 virtual chains (4^5 = 1024 chains at depth 5) refuses with `ForwardBound`.
    let fanout = "#define Q(x) HAVE_##x\n\
                  #define M1(x) Q(x) Q(x) Q(x) Q(x)\n\
                  #define M2(x) M1(x) M1(x) M1(x) M1(x)\n\
                  #define M3(x) M2(x) M2(x) M2(x) M2(x)\n\
                  #define M4(x) M3(x) M3(x) M3(x) M3(x)\n\
                  #define M5(x) M4(x) M4(x) M4(x) M4(x)\n\
                  namespace n { int start();\n#if 0\nM5(Z);\n#endif\nint end(); }";
    held(&dir, "fanout-over-256", fanout, &[]);
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], fanout, PpRecordScope::Full, |u| {
            let cl = paste_closure(u.ast, u.sm, u.pp, "Q");
            assert_eq!(cl.products, None);
            assert!(
                cl.sites.iter().any(|s| s.outcome == Err(PasteUnclosed::ForwardBound)),
                "{cl:?}"
            );
        });
    }

    // 3. Forwarder in `-include` prefix file refuses.
    std::fs::write(dir.join("fwd_prefix.h"), "#define Q(x) HAVE_##x\n#define R(x) Q(x)\n")
        .unwrap();
    held(
        &dir,
        "prefix-forwarder",
        "namespace n { int R(Z); int end(); }",
        &["-include", "fwd_prefix.h"],
    );

    // 4. Push/pop target, inconsistent kind or arity, and unclosed skipped arm of forwarder.
    for (label, setup, call) in [
        (
            "push-pop-forwarder",
            "#define R(x) Q(x)\n#pragma push_macro(\"R\")\n#pragma pop_macro(\"R\")",
            "R(Z)",
        ),
        (
            "mixed-kind",
            "#if 1\n#define R(x) Q(x)\n#else\n#define R 1\n#endif",
            "R(Z)",
        ),
        (
            "mixed-arity",
            "#if 1\n#define R(x) Q(x)\n#else\n#define R(x, y) Q(x)\n#endif",
            "R(Z)",
        ),
        (
            "skipped-arm-unclosed-shape",
            "#if 1\n#define R(x) Q(x)\n#else\n#define R(x) Q(x + 1)\n#endif",
            "R(Z)",
        ),
        (
            "skipped-arm-unclosed-macro-arg",
            "#define BAD 1\n#if 1\n#define R(x) Q(x)\n#else\n#define R(x) Q(BAD)\n#endif",
            "R(Z)",
        ),
    ] {
        refuse(label, &format!("{COND_Q}{setup}"), call, &[]);
    }

    // 5. Product classification refusals through a forwarding link.
    for (label, setup, call) in [
        ("product-entry-skipped", "#if 0\n#define HAVE_Z 7\n#endif\n#define R(x) Q(x)", "R(Z)"),
        ("product-entry-comma", "#define HAVE_Z 1, 2\n#define R(x) Q(x)", "R(Z)"),
        ("product-func-macro", "#define HAVE_Z(a) a\n#define R(x) Q(x)", "R(Z)"),
        (
            "product-scope-kw",
            "#define K(x) name##x\n#define R(x) K(x)",
            "R(space)",
        ),
        (
            "product-reserved",
            "#define K(x) _##x\n#define R(x) K(x)",
            "R(Hidden)",
        ),
    ] {
        refuse(label, &format!("{COND_Q}{setup}"), call, &[]);
    }

    // 6. Derived-test taint in the unit refuses forwarded sites.
    let tainted = "#define T(x) HA##x\n#define TF(x) T(x)\n\
                   #if TF(VE_Z)\n#endif\n\
                   #define Q(x) HAVE_##x\n#define R(x) Q(x)\n\
                   namespace n { int R(Z); int end(); }";
    held(&dir, "derived-test-taint", tainted, &[]);

    // 7. Forwarding macro used inside a preprocessor directive (`#if R(Z)` and `#include R(Z)`).
    std::fs::write(dir.join("empty.h"), "").unwrap();
    let dir_if = "#define Q(x) HAVE_##x\n#define R(x) Q(x)\n\
                  namespace n {\n#if R(Z)\n#endif\nint end(); }";
    let dir_inc = "#define Q(x) HAVE_##x\n#define R(x) Q(x)\n\
                   #define HAVE_Z \"empty.h\"\n\
                   namespace n {\n#include R(Z)\nint end(); }";
    for (label, src) in [("directive-if", dir_if), ("directive-include", dir_inc)] {
        held(&dir, label, src, &[]);
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
                let cl = paste_closure(u.ast, u.sm, u.pp, "Q");
                assert_eq!(cl.products, None, "{label}: {cl:?}");
                assert!(
                    cl.sites.iter().any(|s| {
                        matches!(s.kind, PasteSiteKind::Directive)
                            && s.via == vec!["R".to_owned()]
                            && s.outcome == Err(PasteUnclosed::IrregularSite)
                    }),
                    "{label}: {cl:?}"
                );
            });
        }
    }
}
