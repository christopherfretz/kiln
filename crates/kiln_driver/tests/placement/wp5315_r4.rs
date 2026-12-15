//! A7 refusals and the diagnostic-only step-7 collector.
use super::{
    COMPATS, ExternalMacroNeutrality, MacroNameStatus, PlacementOptions, PpRecordScope, before,
    external_macro_neutrality_with_options, macro_name_status, names, native, paste_closure,
    scratch, with_front_end,
};
use kiln_driver::{PlacementHazardRule, PlacementReason, UnknownNeutralityReason};

#[test]
fn wp5315_defined_in_replacement_blocks_plain_product() {
    let dir = scratch::scratch("wp5315-defined");
    let source = "#define D(x) defined(x)\n#if D(FOO)\n#endif\n#define F(x) item_##x\nnamespace legacy { int F(Info); int moved(); }";
    native(&dir, source, &[]);
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], source, PpRecordScope::Full, |u| {
            // The command-wide 'defined' check is independent of whether
            // a site can form item_Info from its own pieces [cpp.cond].
            let closure = paste_closure(u.ast, u.sm, u.pp, "F");
            assert!(closure.regular);
            assert_eq!(closure.products, None);
            let opts = PlacementOptions::off().with_a7_discover_all();
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "F", &opts);
            assert_eq!(
                ev.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::TokenPaste)
            );
            assert!(ev.assumed_paste_products.is_none());
        });
    }
}

#[test]
fn wp5315_closed_product_does_not_clear_unresolved_alias() {
    let dir = scratch::scratch("wp5315-alias");
    // G is a type in this command. It is not a macro with a closed
    // replacement list. Rescanning G after the paste remains unproved.
    let source =
        "#define F(x) G(item_##x)\nnamespace legacy { using G = int; F(Info); int moved(); }";
    native(&dir, source, &[]);
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], source, PpRecordScope::Full, |u| {
            assert_eq!(paste_closure(u.ast, u.sm, u.pp, "F").products, Some(names(&["item_Info"])));
            for (opts, reason) in [
                (PlacementOptions::off(), UnknownNeutralityReason::TokenPaste),
                (
                    PlacementOptions::off().with_a7_discover_all(),
                    UnknownNeutralityReason::MacroAlias,
                ),
            ] {
                let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "F", &opts);
                assert_eq!(ev.verdict, ExternalMacroNeutrality::Unknown(reason));
            }
        });
    }
}

#[test]
fn wp5315_report_denied_pastes_and_all_opening_hazards() {
    let dir = scratch::scratch("wp5315-report");
    let source = "#if 1\n#define MK(x) HAVE_##x\n#endif\nnamespace outer\n#ifdef NOPE\n#endif\n{ namespace legacy { int MK(W); int MK(Y); int moved(); } }";
    native(&dir, source, &[]);
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], source, scope, |u| {
                let cut = before(source, "int moved");
                let opts = PlacementOptions::off().with_a7_discover_all();
                let discover = u.hazards(cut, &opts);
                assert_eq!(discover.hazards.len(), 4, "{discover:?}");
                for rule in
                    [PlacementHazardRule::R4H1OpeningDirective, PlacementHazardRule::R4H2Chain]
                {
                    assert_eq!(discover.hazards.iter().filter(|h| h.rule == rule).count(), 2);
                }
                for (allowed, denied) in
                    [(vec![], vec!["MK(W)", "MK(Y)"]), (vec!["HAVE_W"], vec!["MK(Y)"])]
                {
                    let opts = PlacementOptions::off().with_a7_allowlist(allowed);
                    let report = u.hazards(cut, &opts);
                    assert_eq!(u.at_opts(cut, &opts), Err(PlacementReason::UnknownText));
                    assert_eq!(report.hazards.len(), denied.len() + 4, "{report:?}");
                    assert_eq!(&report.hazards[denied.len()..], discover.hazards);
                    for (h, name) in report.hazards.iter().zip(denied) {
                        let pos = u32::try_from(before(source, name)).unwrap();
                        assert_eq!(h.rule, PlacementHazardRule::R2UnstableMacro);
                        assert_eq!(h.raising_site.as_ref().unwrap().byte_range, (pos, pos + 2));
                    }
                }
            });
        }
    }
}

#[test]
fn wp5315_command_line_pieces_reach_the_tested_product() {
    let dir = scratch::scratch("wp5315-command");
    let mut failures = Vec::new();
    for (test, flags, other) in [
        ("#define CALL(x) MKA(x)\n#if CALL(X)\n#endif", vec!["-DX=VE_W"], "-DX=0"),
        ("#if CALL(VE_W)\n#endif", vec!["-DCALL(x)=HA##x"], "-DCALL(x)=0"),
        ("#if CALL(VE_W)\n#endif", vec!["-DCALL=MKA"], "-DCALL(x)=0"),
        (
            "#define X ARG\n#define CALL(x) MKA(x)\n#if CALL(X)\n#endif",
            vec!["-DARG=VE_W"],
            "-DARG=0",
        ),
        (
            "#ifdef ALT\n#if CALL(VE_W)\n#endif\n#endif",
            vec!["-DALT", "-DCALL(x)=HA##x"],
            "-DCALL(x)=0",
        ),
    ] {
        let source = format!(
            "#define MKA(x) HA##x\n#if 1\n#define MK(x) HAVE_##x\n#endif\n{test}\nnamespace legacy {{ int MK(W); int marker; int moved(); }}\nusing Marker = decltype(legacy::marker);\n"
        );
        native(&dir, &source, &flags);
        // [cpp.rescan] The test reads HAVE_W. C' may then supply a
        // definition that places the same marker in a different namespace.
        native(
            &dir,
            &source.replace("legacy::marker", "shifted::marker"),
            &[other, "-DHAVE_W=first; } namespace shifted { int second"],
        );
        for compat in COMPATS {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(&dir, compat, &flags, &source, scope, |u| {
                    let cut = before(&source, "int moved");
                    let opts = PlacementOptions::off().with_a7_discover_all();
                    let answer = u.at_opts(cut, &opts);
                    let status = macro_name_status(u.ast, u.sm, u.pp, &["HAVE_W"], &opts);
                    let reason = if scope == PpRecordScope::Full {
                        UnknownNeutralityReason::DerivedTest
                    } else {
                        UnknownNeutralityReason::IncompleteRecord
                    };
                    if answer.is_ok() || status[0].verdict != MacroNameStatus::Unknown(reason) {
                        failures
                            .push(format!("{flags:?} {compat} {scope:?} {answer:?} {status:?}"));
                    }
                });
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
