//! WP-5315. Paste closure has a separate opt-in and an exact per-cut receipt.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use super::{
    AssumedExternalMacros, ExternalMacroNeutrality, PlacementAssumptions, PlacementOptions,
    PpRecordScope, Unit, before, external_macro_neutrality_with_options, scratch, with_front_end,
};
use kiln_driver::{
    AssumedPasteProducts, MacroNamePresenceKind, MacroNameStatus, PasteSiteKind, macro_name_status,
    paste_closure,
};

const OPEN: &str = "#ifndef MK\n#define MK(x) item_##x\n#endif\n";
const CONDITIONAL: &str = "#if 1\n#define MK(x) item_##x\n#endif\n";
const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

fn names(items: &[&str]) -> BTreeSet<String> {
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

// Match recorded paste tokens before rescan, including leaf macros. A
// multi-operand paste can also have intermediate tokens in scratch space.
fn check_expansions(u: &Unit<'_>, name: &str) {
    use kiln_pp::{MadeKind, Origin};
    let closure = paste_closure(u.ast, u.sm, u.pp, name);
    assert!(closure.regular);
    let mut count = 0;
    for def in u.pp.defs().iter().filter(|d| u.ast.symbols().as_str(d.def.name()) == name) {
        let ix = u.pp.def_of(&def.def).unwrap();
        for exp in u.pp.expansions_of(ix) {
            count += 1;
            let loc = u.sm.spelling_loc(u.pp.exp(exp).name);
            let (file, offset) = u.sm.offset_of(loc).unwrap();
            let site = closure
                .sites
                .iter()
                .find(|site| {
                    site.live
                        && site.byte_range.0 == offset
                        && u.sm.file_name(file).ends_with(&site.file)
                })
                .unwrap_or_else(|| {
                    panic!("{name} @ {offset} in {}: {closure:?}", u.sm.file_name(file))
                });
            let made =
                u.sm.expansion_entries(0)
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
            assert!(
                site.outcome.as_ref().unwrap().iter().any(|p| p.spelling == made),
                "{made} at {site:?}"
            );
        }
    }
    assert!(count > 0, "no expansion for {name}");
}

fn replay(u: &Unit<'_>, cut: usize, external: &[&str], products: &[&str]) {
    let policy = || {
        if external.is_empty() {
            PlacementOptions::off()
        } else {
            PlacementOptions::with_a5_allowlist(external.iter().copied())
        }
    };
    let discover = policy().with_a7_discover_all();
    let evidence = u.at_opts(cut, &discover).unwrap_or_else(|err| {
        panic!("{err:?} with {discover:?} on {:?} at {cut} in {}", u.pp.scope(), u.sm.text(u.main));
    });
    assert!(evidence.assumptions.contains(PlacementAssumptions::A7_PASTE_PRODUCTS));
    let expected = if products.is_empty() {
        AssumedPasteProducts::None
    } else {
        AssumedPasteProducts::Known(names(products))
    };
    assert_eq!(evidence.assumed_paste_products, expected);
    let a5 = if external.is_empty() {
        AssumedExternalMacros::None
    } else {
        AssumedExternalMacros::Known(names(external))
    };
    assert_eq!(evidence.assumed_external_macros, a5);
    assert!(u.at_opts(cut, &policy()).is_err());
    if !external.is_empty() {
        assert!(u.at_opts(cut, &PlacementOptions::off().with_a7_discover_all()).is_err());
    }
    let mut allowed = names(products);
    for dropped in products {
        let mut partial = allowed.clone();
        assert!(partial.remove(*dropped));
        assert!(u.at_opts(cut, &policy().with_a7_allowlist(partial)).is_err(), "{dropped}");
    }
    for _ in 0..2 {
        let opts = policy().with_a7_allowlist(allowed.clone());
        assert_eq!(u.at_opts(cut, &opts), Ok(evidence.clone()));
        allowed.insert("unrelated".to_owned());
    }
    // Discovery must not change subsequent queries using the default policy.
    assert!(u.at_opts(cut, &PlacementOptions::off()).is_err());
}

#[test]
fn wp5315_exact_products_are_prefix_local_and_replayable() {
    let dir = scratch::scratch("wp5315-prefix");
    for (defs, external) in [(CONDITIONAL, &[][..]), (OPEN, &["MK"][..])] {
        let source = format!(
            "{defs}namespace n {{ int start(); int MK(One); int mid(); int MK(2); int end(); }}"
        );
        native(&dir, &source, &[]);
        for compat in COMPATS {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(&dir, compat, &[], &source, scope, |u| {
                    let first =
                        u.at_opts(before(&source, "int start"), &PlacementOptions::off()).unwrap();
                    assert!(!first.assumptions.contains(PlacementAssumptions::A7_PASTE_PRODUCTS));
                    assert!(first.assumed_paste_products.is_none());
                    replay(&u, before(&source, "int mid"), external, &["item_One"]);
                    replay(&u, before(&source, "int end"), external, &["item_One", "item_2"]);
                    if scope == PpRecordScope::Full {
                        check_expansions(&u, "MK");
                        let closure = paste_closure(u.ast, u.sm, u.pp, "MK");
                        assert!(closure.regular);
                        assert_eq!(closure.products, Some(names(&["item_One", "item_2"])));
                        let def =
                            u.pp.defs()
                                .iter()
                                .find(|d| u.ast.symbols().as_str(d.def.name()) == "MK")
                                .unwrap();
                        let ix = u.pp.def_of(&def.def).unwrap();
                        let live = closure
                            .sites
                            .iter()
                            .filter(|s| s.live && matches!(s.kind, PasteSiteKind::Text));
                        assert_eq!(u.pp.expansions_of(ix).count(), live.clone().count());
                        for site in live {
                            let products = site.outcome.as_ref().unwrap();
                            assert_eq!(products.len(), 1);
                            // A declaration with this name came from the actual pasted token.
                            let _ = u.decl(&products[0].spelling);
                        }
                    }
                });
            }
        }
    }
}

#[test]
fn wp5315_paste_classes_and_inactive_sites() {
    let dir = scratch::scratch("wp5315-classes");
    for (defs, body, products) in [
        ("#if 1\n#define MK(x) 1##x\n#endif", "int k = MK(2);", &[][..]),
        ("#define item_One 7\n#if 1\n#define MK(x) item_##x\n#endif", "int k = MK(One);", &[][..]),
        (
            "#if 1\n#define MK(x) item_##x\n#else\n#define MK(x) other_##x\n#endif",
            "int MK(One);",
            &["item_One", "other_One"][..],
        ),
        (
            CONDITIONAL,
            "#if 1\nint MK(One);\n#else\nint MK(Two);\n#endif\nint between();",
            &["item_One", "item_Two"][..],
        ),
        ("#if 1\n#define MK(x) item_%:%:x\n#endif", "int MK(/*gap*/ One);", &["item_One"][..]),
        ("#if 1\n#define MK(x) item_##x##_end\n#endif", "int MK(One);", &["item_One_end"][..]),
    ] {
        let source = format!("{defs}\nnamespace n {{\nint start();\n{body}\nint end();\n}}");
        native(&dir, &source, &[]);
        for compat in COMPATS {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(&dir, compat, &[], &source, scope, |u| {
                    if body.contains("int between") {
                        // The skipped mention is still in the head gap before
                        // this sibling. A7 does not waive H3 instability.
                        assert!(
                            u.at_opts(
                                before(&source, "int between"),
                                &PlacementOptions::off().with_a7_discover_all()
                            )
                            .is_err()
                        );
                    }
                    replay(&u, before(&source, "int end"), &[], products);
                    if scope == PpRecordScope::Full {
                        check_expansions(&u, "MK");
                    }
                });
            }
        }
    }
}

#[test]
fn wp5315_logging_body_needs_both_assumptions() {
    let dir = scratch::scratch("wp5315-logging");
    let source = r"
enum Level { GTEST_FATAL, GTEST_INFO };
int log_to(Level, const char*, int);
#ifdef __INTEL_COMPILER
#define BLOCK
#else
#define BLOCK switch (0) case 0: default:
#endif
#ifndef LOG
#define LOG(level) ::log_to(GTEST_##level, __FILE__, __LINE__)
#endif
#ifndef CHECK
#define CHECK(x) BLOCK if (x) ; else (void)(#x, LOG(FATAL))
#endif
namespace n {
void use(bool b) { CHECK(b); LOG(INFO); }
int end();
}
";
    native(&dir, source, &[]);
    native(&dir, source, &["-D__INTEL_COMPILER"]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], source, scope, |u| {
                replay(
                    &u,
                    before(source, "int end"),
                    &["CHECK", "LOG"],
                    &["GTEST_FATAL", "GTEST_INFO"],
                );
                if scope == PpRecordScope::Full {
                    check_expansions(&u, "LOG");
                    let off = external_macro_neutrality_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        "LOG",
                        &PlacementOptions::off(),
                    );
                    assert_ne!(off.verdict, ExternalMacroNeutrality::HeadNeutral);
                    let policy = PlacementOptions::off().with_a7_discover_all();
                    let ev =
                        external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "LOG", &policy);
                    assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
                    assert_eq!(
                        ev.assumed_paste_products,
                        AssumedPasteProducts::Known(names(&["GTEST_FATAL", "GTEST_INFO"]))
                    );
                }
            });
        }
    }
}

fn refuse(label: &str, setup: &str, body: &str, flags: &[&str]) {
    let dir = scratch::scratch("wp5315-refuse");
    // Keep malformed or context-dependent replacement tokens out of the
    // current parse. The other arm must still be safe to cross.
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
                assert!(old.is_err(), "{label}: no baseline hazard {old:?}");
                assert_eq!(u.at_opts(cut, &enabled), old, "{label} {compat} {scope:?}");
            });
        }
    }
}

#[test]
fn wp5315_arguments_must_be_one_unbound_written_token() {
    for (label, setup, call) in [
        ("object", "#define Info Other", "MK(Info)"),
        ("function", "#define Info() Other", "MK(Info)"),
        ("tested", "#ifdef Info\n#endif", "MK(Info)"),
        ("platform", "", "MK(__linux__)"),
        ("builtin", "", "MK(__LINE__)"),
        ("alias", "#define F MK", "F(Info)"),
        ("indirect", "#define F(m,x) m(x)", "F(MK,Info)"),
        ("bare", "", "MK"),
        ("two tokens", "", "MK(One Two)"),
        ("empty", "", "MK()"),
        ("string", "", "MK(\"text\")"),
        ("character", "", "MK('c')"),
        ("punctuation", "", "MK(+)"),
        ("spliced", "", "MK(In\\\nfo)"),
        ("universal", "", r"MK(\u03b1)"),
        ("nested", "", "MK(MK(One))"),
        ("wrong count", "", "MK(One,Two)"),
    ] {
        refuse(label, &format!("{setup}\n{CONDITIONAL}"), call, &[]);
    }
    for flag in ["-DInfo=Other", "-UInfo", "-Ditem_Info=Other", "-Uitem_Info"] {
        refuse(flag, CONDITIONAL, "MK(Info)", &[flag]);
    }
    // WP-5434: a forwarded written argument closes per call, and a group
    // after a complete call is ordinary text (no product is a function-like
    // macro), so each of these answers exactly as the direct call.
    let dir = scratch::scratch("wp5315-forward");
    let answer = |call: &str, compat: &str, scope: PpRecordScope| {
        let source = format!(
            "namespace n {{ int start();\n#define F(x) MK(x)\n{CONDITIONAL}\n#if 0\n{call}\n#endif\nint end();\n}}"
        );
        native(&dir, &source, &[]);
        let mut out = String::new();
        with_front_end(&dir, compat, &[], &source, scope, |u| {
            let enabled = PlacementOptions::with_a5_discover_all().with_a7_discover_all();
            out = format!("{:?}", u.at_opts(before(&source, "int end"), &enabled));
        });
        out
    };
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for (call, direct) in [("F(Info)", "MK(Info)"), ("MK(One)()", "MK(One)")] {
                assert_eq!(answer(call, compat, scope), answer(direct, compat, scope), "{call}");
            }
        }
    }
}

#[test]
fn wp5315_a_name_table_entry_prevents_a_plain_receipt() {
    for setup in [
        "#if 0\n#define item_Info 7\n#endif",
        "#undef item_Info",
        "#if 0\n#undef item_Info\n#endif",
        "#ifdef item_Info\n#endif",
        "#if item_Info\n#endif",
        "#pragma push_macro(\"item_Info\")\n#pragma pop_macro(\"item_Info\")",
        "_Pragma(\"push_macro(\\\"item_Info\\\")\")\n_Pragma(\"pop_macro(\\\"item_Info\\\")\")",
        "#define item_Info 7\n#define item_Info 7",
        "#if 1\n#define item_Info 7\n#endif",
        "#define item_Info(x) 7",
        "#define item_Info namespace",
        "#define item_Info {",
        "#define OTHER 3\n#define item_Info OTHER",
        "#define item_Info 1,2",
        "#define item_Info (",
        "#pragma push_macro(\"MK\")\n#pragma pop_macro(\"MK\")",
    ] {
        refuse(setup, &format!("{setup}\n{CONDITIONAL}"), "MK(Info)", &[]);
    }
    refuse("later definition", CONDITIONAL, "MK(Info)\n#define item_Info 7", &[]);
}

#[test]
fn wp5315_refuse_reserved_products_and_irregular_definitions() {
    for chain in [
        "name##space",
        "ex##tern",
        "in##line",
        "us##ing",
        "ex##port",
        "str##uct",
        "def##ined",
        "_Prag##ma",
        "__VA_##OPT__",
        "__LI##NE__",
        "__has_##include",
        "__AV##X__",
        "_WI##N32",
        "__builtin_##x",
        "<##:",
        "%##>",
        ":##:",
        "-##>",
        "#x ## Z",
        "u8 ## \"str\"",
        "L ## 'c'",
        "1. ## x ## .5",
    ] {
        // Only the skipped definition contains the suspect paste.
        let defs = format!("#if 1\n#define MK(x) item_##x\n#else\n#define MK(x) {chain}\n#endif");
        refuse(chain, &defs, "MK(Info)", &[]);
    }
    for other in [
        "#define MK item_##Info",
        "#define MK(x,y) item_##y",
        "#define MK(x,...) item_##x",
        "#define MK(x,...) item_##x __VA_OPT__(+1)",
        "#define MK(x,...) item_##x , ##__VA_ARGS__",
    ] {
        let defs = format!("#if 1\n#define MK(x) item_##x\n#else\n{other}\n#endif");
        refuse(other, &defs, "MK(Info)", &[]);
    }
}

#[test]
fn wp5315_derived_products_stay_open_in_every_policy() {
    let dir = scratch::scratch("wp5315-conditions");
    for test in [
        "#if TEST(VE_Z)\n#endif",
        "#if 1\n#elif TEST(VE_Z)\n#endif",
        "#ifndef SKIP_TEST\n#if TEST(VE_Z)\n#endif\n#endif",
        "#define FORWARD(x) TEST(x)\n#if FORWARD(VE_Z)\n#endif",
    ] {
        let source = format!(
            "#define TEST(x) HA##x\n#define MK(x) HAVE_##x\n{test}\nnamespace n {{ int MK(Z); int end(); }}"
        );
        native(&dir, &source, &[]);
        for compat in COMPATS {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(&dir, compat, &[], &source, scope, |u| {
                    let policy = PlacementOptions::with_a5_discover_all()
                        .with_a6_observed_configurations(true);
                    for opts in [
                        policy.clone(),
                        policy.clone().with_a7_discover_all(),
                        policy.with_a7_allowlist(["HAVE_Z"]),
                    ] {
                        assert!(u.at_opts(before(&source, "int end"), &opts).is_err(), "{test}");
                    }
                });
            }
        }
    }
}

#[test]
fn wp5315_name_status_is_command_local_and_requires_full_evidence() {
    let dir = scratch::scratch("wp5315-status");
    let source = "#define Live 1\n#if 0\n#define Skipped 2\n#endif\n#undef Gone\n#ifdef Seen\n#endif\nint end();";
    let queried =
        ["Missing", "Live", "Skipped", "Gone", "Seen", "ViaFlag", "__LINE__", "__linux__"];
    native(&dir, source, &["-DViaFlag"]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &["-DViaFlag"], source, scope, |u| {
                let result =
                    macro_name_status(u.ast, u.sm, u.pp, &queried, &PlacementOptions::off());
                assert_eq!(result.len(), queried.len());
                if scope == PpRecordScope::Structure {
                    assert!(
                        result.iter().all(|r| matches!(r.verdict, MacroNameStatus::Unknown(_)))
                    );
                    return;
                }
                assert_eq!(result[0].verdict, MacroNameStatus::Absent);
                for (i, kind) in [
                    MacroNamePresenceKind::Defined,
                    MacroNamePresenceKind::Defined,
                    MacroNamePresenceKind::Undefined,
                    MacroNamePresenceKind::Tested,
                    MacroNamePresenceKind::CommandLine,
                    MacroNamePresenceKind::Builtin,
                    MacroNamePresenceKind::Platform,
                ]
                .into_iter()
                .enumerate()
                {
                    let MacroNameStatus::Present(p) = &result[i + 1].verdict else {
                        panic!("{}: {:?}", queried[i + 1], result[i + 1]);
                    };
                    assert_eq!(p.kind, kind, "{}", queried[i + 1]);
                    if i < 2 {
                        assert_eq!(p.live, i == 0);
                    }
                }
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
                let off = PlacementOptions::with_a5_discover_all();
                let old = u.at_opts(cut, &off);
                assert!(old.is_err(), "{label} {compat} {scope:?}: {old:?}");
                for enabled in
                    [off.clone().with_a7_discover_all(), off.with_a7_allowlist(["item_Info"])]
                {
                    assert_eq!(u.at_opts(cut, &enabled), old, "{label} {compat} {scope:?}");
                }
            });
        }
    }
}

#[test]
fn wp5315_configurations_can_change_the_namespace_at_the_cut() {
    let dir = scratch::scratch("wp5315-configurations");
    // In the second configuration the same declaration belongs to evil.
    // Make both parses prove that by requiring the qualified name afterward.
    let change = "injected; } namespace evil { int changed";
    let define = format!("#define item_Info {change}\n");
    std::fs::write(dir.join("config.h"), &define).unwrap();
    let flag = format!("-Ditem_Info={change}");
    for (setup, after, base, attack) in [
        (format!("#ifdef ALT\n{define}#endif"), "", &[][..], &["-DALT"][..]),
        ("#ifdef ALT\n#include \"config.h\"\n#endif".to_owned(), "", &[][..], &["-DALT"][..]),
        (String::new(), "#undef item_Info", &[][..], &[flag.as_str()][..]),
        (String::new(), "#if 0\n#undef item_Info\n#endif", &[][..], &[flag.as_str()][..]),
        ("#ifdef item_Info\n#endif".to_owned(), "", &[][..], &[flag.as_str()][..]),
        (String::new(), "", &["-Uitem_Info"][..], &[flag.as_str()][..]),
        (
            "#pragma push_macro(\"item_Info\")".to_owned(),
            "#pragma pop_macro(\"item_Info\")",
            &[][..],
            &[flag.as_str()][..],
        ),
    ] {
        let source =
            format!("{CONDITIONAL}{setup}\nnamespace n {{ int MK(Info); int end(); }}\n{after}\n");
        held(&dir, &setup, &source, base);
        native(&dir, &format!("{source}using n::end;"), base);
        native(&dir, &format!("{source}using evil::end;"), attack);
    }
}

#[test]
fn wp5315_derived_attack_across_direct_and_forwarded_conditions() {
    let dir = scratch::scratch("wp5315-derived-attack");
    for condition in ["TEST(VE_Z)", "FORWARD(VE_Z)"] {
        let source = format!(
            "#define TEST(x) HA##x\n#define FORWARD(x) TEST(x)\n#if {condition}\n#endif\n#define MK(x) HAVE_##x\nnamespace n {{ int MK(Z)(); int end(); }}\n"
        );
        held(&dir, condition, &source, &[]);
        native(&dir, &format!("{source}using n::end;"), &[]);
        native(
            &dir,
            &format!("{source}using evil::end;"),
            &["-DHAVE_Z()=injected; } namespace evil { int changed"],
        );
    }
}

#[test]
fn wp5315_definition_and_site_boundaries() {
    let dir = scratch::scratch("wp5315-boundaries");
    std::fs::write(dir.join("prefix.h"), CONDITIONAL).unwrap();
    std::fs::write(dir.join("left.h"), "using Info = int; int MK\n").unwrap();
    std::fs::write(dir.join("empty.h"), "").unwrap();
    held(
        &dir,
        "forced definition",
        "namespace n { int MK(Info); int end(); }",
        &["-include", "prefix.h"],
    );
    for (label, code) in [
        ("split site", "#include \"left.h\"\n(Info);"),
        ("skipped include", "#if 0\n#include UNKNOWN_FILE\n#endif\nint MK(Info);"),
        ("computed include", "#define item_Info \"empty.h\"\n#include MK(Info)"),
    ] {
        let source = format!("{CONDITIONAL}namespace n {{\n{code}\nint end(); }}");
        held(&dir, label, &source, &[]);
    }
    held(&dir, "namespace head", &format!("{CONDITIONAL}namespace MK(Info) {{ int end(); }}"), &[]);
    // WP-5434: a call that forwards its written argument through two levels
    // closes, and the receipt names the argument with the product.
    let source = format!(
        "{CONDITIONAL}namespace n {{\n#define INNER(x) MK(x)\n#define OUTER(x) INNER(x)\nint OUTER(Info);\nint end(); }}"
    );
    native(&dir, &source, &[]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], &source, scope, |u| {
                replay(&u, before(&source, "int end"), &[], &["Info", "item_Info"]);
            });
        }
    }
}

#[test]
fn wp5315_products_from_headers_are_in_the_receipt() {
    let dir = scratch::scratch("wp5315-headers");
    std::fs::write(dir.join("live.h"), "int MK(One);\n").unwrap();
    std::fs::write(dir.join("other.h"), "int MK(Two);\n").unwrap();
    let source = format!(
        "{CONDITIONAL}namespace n {{\n#include \"live.h\"\n#if 0\n#include \"other.h\"\n#endif\nint end(); }}"
    );
    native(&dir, &source, &[]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], &source, scope, |u| {
                let cut = before(&source, "int end");
                replay(&u, cut, &[], &["item_One", "item_Two"]);
                // Receipt propagation follows include hashes. Diagnostics
                // point into the originating live or scratch header.
                for (allowed, file) in [("item_One", "other.h"), ("item_Two", "live.h")] {
                    let opts = PlacementOptions::off().with_a7_allowlist([allowed]);
                    let report = u.hazards(cut, &opts);
                    assert_eq!(report.hazards.len(), 1, "{report:?}");
                    let site = report.hazards[0].raising_site.as_ref().unwrap();
                    assert!(site.file.ends_with(file), "{report:?}");
                    assert_eq!(site.byte_range, (4, 6));
                }
            });
        }
    }
}

#[test]
fn wp5315_static_closure_still_needs_no_assumptions() {
    let dir = scratch::scratch("wp5315-existing-proof");
    for test in ["", "#define NUM(x) 1##x\n#if NUM(2) > 0\n#endif\n"] {
        let source =
            format!("{test}#define MK(x) item_##x\nnamespace n {{ int MK(Info); int end(); }}");
        native(&dir, &source, &[]);
        for compat in COMPATS {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(&dir, compat, &[], &source, scope, |u| {
                    let cut = before(&source, "int end");
                    let off = PlacementOptions::off();
                    let baseline = u.at_opts(cut, &off).unwrap();
                    assert!(baseline.assumed_paste_products.is_none());
                    for opts in [
                        off.clone().with_a7_discover_all(),
                        off.with_a7_allowlist(std::iter::empty::<&str>()),
                    ] {
                        assert_eq!(u.at_opts(cut, &opts), Ok(baseline.clone()), "{test}");
                    }
                    if scope == PpRecordScope::Full {
                        check_expansions(&u, "MK");
                    }
                });
            }
        }
    }
}

#[test]
fn wp5315_fixed_include_operands_are_still_directive_sites() {
    let dir = scratch::scratch("wp5315-computed-include");
    std::fs::write(dir.join("empty.h"), "").unwrap();
    let source = "#define MK(x) item_##x\n#define item_Info \"empty.h\"\nnamespace n {\n#include MK(Info)\nint end(); }";
    held(&dir, "fixed include operand", source, &[]);
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], source, PpRecordScope::Full, |u| {
            let closure = paste_closure(u.ast, u.sm, u.pp, "MK");
            assert!(closure.regular);
            assert_eq!(closure.products, None);
            assert!(
                closure
                    .sites
                    .iter()
                    .any(|s| matches!(s.kind, PasteSiteKind::Directive) && s.outcome.is_err())
            );
        });
    }
}

#[test]
fn wp5315_name_absence_is_verified_in_each_command() {
    let dir = scratch::scratch("wp5315-db");
    for (flags, test, expected) in [
        (&[][..], "", "absent"),
        (&["-Ditem_Info=renamed"][..], "", "present"),
        (&["-Uitem_Info"][..], "", "present"),
        (
            &[][..],
            "#define INNER(x) item_##x\n#define OUTER(x) INNER(x)\n#if OUTER(Info)\n#endif",
            "tainted",
        ),
    ] {
        let source = format!("{test}\nint unrelated;");
        native(&dir, &source, flags);
        for compat in COMPATS {
            with_front_end(&dir, compat, flags, &source, PpRecordScope::Full, |u| {
                let result = macro_name_status(
                    u.ast,
                    u.sm,
                    u.pp,
                    &["item_Info", "item_Info"],
                    &PlacementOptions::off(),
                );
                assert_eq!(result.len(), 2);
                assert_eq!(result[0], result[1]);
                let actual = match &result[0].verdict {
                    MacroNameStatus::Absent => "absent",
                    MacroNameStatus::Present(p) if p.kind == MacroNamePresenceKind::CommandLine => {
                        "present"
                    }
                    MacroNameStatus::Unknown(super::UnknownNeutralityReason::DerivedTest) => {
                        "tainted"
                    }
                    other => panic!("{flags:?} {test}: {other:?}"),
                };
                assert_eq!(actual, expected);
            });
        }
    }
}

#[test]
fn wp5315_forwarded_integer_suffix_in_a_condition() {
    let dir = scratch::scratch("wp5315-forwarded-suffix");
    // Changing the suffix bindings cannot supply item_Info. JOIN and U
    // still reach a common site, with or without the explicit bindings.
    let helpers = "#define JOIN(a,b) a##b\n#define ADD_U(v,suffix) JOIN(v##U, suffix)\n#define SUFFIX LL\n#define UINT_C(v) ADD_U(v, SUFFIX)\n";
    let use_site = "#if LIMIT > 0\n#endif\n";
    for (label, defs, limit) in [
        ("typed literal", helpers.to_owned(), "UINT_C(4294967295)"),
        ("non-numeric", helpers.to_owned(), "UINT_C(STEM)"),
        ("mixed sites", format!("{helpers}#define SECOND UINT_C(STEM)\n"), "UINT_C(1) || SECOND"),
        (
            "skipped helper",
            helpers.replace(
                "#define JOIN(a,b) a##b",
                "#if 1\n#define JOIN(a,b) a##b\n#else\n#define JOIN(a,b) OTHER_##b\n#endif",
            ),
            "UINT_C(2)",
        ),
    ] {
        for bound in [false, true] {
            let defs = if bound {
                format!(
                    "#define LL LL\n#define STEM STEM\n#define U U\n#define OTHER_ OTHER_\n{}",
                    defs.replace(
                        "#if 1\n#define JOIN(a,b) a##b\n#else",
                        "#define JOIN(a,b) a##b\n#if 0"
                    )
                )
            } else {
                defs.clone()
            };
            // JOIN and U occur together in the reached lists. JOINU must
            // be refused even though no written identifier spells that name.
            for (body, arg, product, open) in
                [("item_##x", "Info", "item_Info", false), ("J##x", "OINU", "JOINU", true)]
            {
                let fixed = format!("#define MK(x) {body}\n");
                let guarded = format!("#if 1\n{fixed}#endif\n");
                for (definition, conditional) in [(&guarded, true), (&fixed, false)] {
                    let source = format!(
                        "{defs}#define LIMIT {limit}\n{use_site}{definition}namespace n {{ int MK({arg}); int end(); }}"
                    );
                    let input = source.as_str();
                    native(&dir, input, &[]);
                    for compat in COMPATS {
                        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                            with_front_end(&dir, compat, &[], input, scope, |u| {
                                let cut = before(input, "int end");
                                let opts = PlacementOptions::off().with_a7_discover_all();
                                if open {
                                    assert!(u.at_opts(cut, &opts).is_err(), "{label} {scope:?}");
                                    assert!(u.at_opts(cut, &PlacementOptions::off()).is_err());
                                } else if conditional {
                                    replay(&u, cut, &[], &[product]);
                                } else {
                                    let baseline =
                                        u.at_opts(cut, &PlacementOptions::off()).unwrap();
                                    assert!(baseline.assumed_paste_products.is_none());
                                    assert_eq!(u.at_opts(cut, &opts), Ok(baseline));
                                }
                                if scope == PpRecordScope::Full {
                                    let result =
                                        macro_name_status(u.ast, u.sm, u.pp, &[product], &opts);
                                    let expected = if open {
                                        MacroNameStatus::Unknown(
                                            super::UnknownNeutralityReason::DerivedTest,
                                        )
                                    } else {
                                        MacroNameStatus::Absent
                                    };
                                    assert_eq!(result[0].verdict, expected, "{label}");
                                }
                            });
                        }
                    }
                }
            }
        }
    }
}

#[path = "wp5315_c_prime.rs"]
mod c_prime;

#[path = "wp5315_r4.rs"]
mod r4;

// [cpp.include], [cpp.concat]. Both skipped includes follow the cut, so
// only Rule E visits them. MK needs A5 even after A7 closes its paste.
// Refusing the first product must not hide the second header's diagnostic.
#[test]
fn wp5315_rule_e_after_cut() {
    let dir = scratch::scratch("wp5315-rule-e");
    std::fs::write(dir.join("one.h"), "int MK(One);\n").unwrap();
    std::fs::write(dir.join("two.h"), "int MK(Two);\n").unwrap();
    let src = format!("{OPEN}int end();\n#if 0\n#include \"one.h\"\n#include \"two.h\"\n#endif\n");
    let cut = before(&src, "int end");
    native(&dir, &src, &[]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], &src, scope, |u| {
                replay(&u, cut, &["MK"], &["item_One", "item_Two"]);
                for (allowed, files) in [
                    ("other", &["one.h", "two.h"][..]),
                    ("item_One", &["two.h"][..]),
                    ("item_Two", &["one.h"][..]),
                ] {
                    let opts =
                        PlacementOptions::with_a5_allowlist(["MK"]).with_a7_allowlist([allowed]);
                    let report = u.hazards(cut, &opts);
                    assert_eq!(report.verdict, Err(super::R::UnknownText));
                    assert_eq!(report.verdict, u.at_opts(cut, &opts));
                    assert_eq!(report.hazards.len(), files.len(), "{report:?}");
                    for (row, &file) in report.hazards.iter().zip(files) {
                        assert_eq!(row.rule, super::PlacementHazardRule::R2UnstableMacro);
                        assert_eq!(row.reason, super::R::UnknownText);
                        assert!(row.waived_by.is_empty());
                        let site = row.raising_site.as_ref().unwrap();
                        assert!(Path::new(&site.file).ends_with(file), "{report:?}");
                        assert_eq!(site.byte_range, (4, 6));
                        assert_eq!(site.line, 1);
                    }
                }
            });
        }
    }
}

#[test]
fn wp5315_lazy_conditional_products_stay_open_in_both_tables() {
    let dir = scratch::scratch("wp5315-conditional-vocabulary");
    // Direct replay sees HA1 and WZ. At this one conditional site the
    // vocabulary can also form HA1Z. Only a later paste spells it, so
    // there is no written identifier to seed the ordinary test inventory.
    let prefix = "#define JOIN(a,b) a##b\n#if 1\n#elif JOIN(HA,1) || JOIN(W,Z)\n#endif\n\
                  #if 1\n#define MAKE(x) H##x\n#endif\n";
    for (label, code) in [
        ("direct", "namespace n { int MAKE(A1Z); int anchor(); int end(); }"),
        (
            "projected",
            "#ifdef ALT\n#define DECL() namespace changed {\n#else\n\
            #define DECL() namespace t { extern bool MAKE(A1Z); }\n#endif\n\
            namespace n { DECL(); int anchor(); int end(); }",
        ),
    ] {
        for (suffix, product, open) in [("A1Z", "HA1Z", true), ("A2Z", "HA2Z", false)] {
            let source = format!("{prefix}{}", code.replace("A1Z", suffix));
            native(&dir, &source, &[]);
            for compat in COMPATS {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(&dir, compat, &[], &source, scope, |u| {
                        let context = format!("{label} {product} {compat} {scope:?}");
                        let policy = PlacementOptions::with_a6().with_a7_discover_all();
                        let cut = before(&source, "int end");
                        let verdict = u.at_opts(cut, &policy);
                        assert_eq!(verdict.is_err(), open, "{context}: {verdict:?}");
                        if scope == PpRecordScope::Full {
                            let results = macro_name_status(u.ast, u.sm, u.pp, &[product], &policy);
                            let expected = if open {
                                MacroNameStatus::Unknown(
                                    super::UnknownNeutralityReason::DerivedTest,
                                )
                            } else {
                                MacroNameStatus::Absent
                            };
                            assert_eq!(results[0].verdict, expected, "{context}");
                            let closure = paste_closure(u.ast, u.sm, u.pp, "MAKE");
                            assert_eq!(closure.products.is_none(), open, "{context}: {closure:?}");
                        }
                    });
                }
            }
        }
    }
}
