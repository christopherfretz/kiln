//! WP-5424: the per-command external-macro neutrality query fails closed on
//! a unit whose text was not all read (spec/ast.md §4.3.1). When the parser
//! stops at a fatal error (the error limit, `-Wfatal-errors`) the rest of
//! the main file is never preprocessed, so a `#define`, `#undef` or
//! `#include` there is unseen; after a preprocessing error the record need
//! not show every definition either. Such a unit never answers
//! `HeadNeutral` from any entry point (nor `MacroNameStatus::Absent` or a
//! `Present` witness other than a builtin, nor a closed paste set): it
//! answers `Unknown(StoppedEarly)` or `Unknown(PreprocessingError)`. An
//! answer that is already `Unknown` keeps its reason, and a `NonNeutral`
//! witness from a definition the command read (before the stop) still
//! takes precedence.

use std::fmt::Write as _;

use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    AssumedObservedArms, ExternalMacroNeutrality as N, ExternalMacroNeutralityEvidence,
    MacroNameStatus, MacroUnknownCause, NonNeutralMacroReason, PlacementAssumptions,
    PlacementOptions, UnknownNeutralityReason as U, external_macro_neutrality,
    external_macro_neutrality_with_options, macro_name_status, paste_closure,
};

use super::wp5412_scope::{COMPATS, run};

fn names(items: &[&str]) -> std::collections::BTreeSet<String> {
    items.iter().map(|&s| s.to_owned()).collect()
}

const H: &str = "#ifndef H_H\n#define H_H\nint from_h;\n#endif\n";

/// Every option set an entry point takes: A6 off, A6 on, A7 discovery.
fn option_sets() -> [PlacementOptions; 4] {
    [
        PlacementOptions::off(),
        PlacementOptions::default(),
        PlacementOptions::with_a6(),
        PlacementOptions::with_a6().with_a7_discover_all(),
    ]
}

/// The verdict for `name` from every entry point: the free function, the
/// options-aware free function under every option set, and both
/// `FrontEnd` methods. All must agree; the options-aware answers carry no
/// assumption, no waived site and no paste receipt unless `HeadNeutral`.
fn verdict(fe: &FrontEnd<'_, '_>, name: &str, ctx: &str) -> N {
    let pp = fe.pp.record().unwrap();
    let got = external_macro_neutrality(fe.ast, fe.sm, pp, name);
    assert_eq!(fe.external_macro_neutrality(name), got, "{ctx} {name} FrontEnd");
    for opts in option_sets() {
        let ev = external_macro_neutrality_with_options(fe.ast, fe.sm, pp, name, &opts);
        assert_eq!(ev, fe.external_macro_neutrality_with_options(name, &opts), "{ctx} {name}");
        assert_eq!(ev.verdict, got, "{ctx} {name} {opts:?}");
        if ev.verdict != N::HeadNeutral {
            assert_eq!(ev.assumptions, PlacementAssumptions::NONE, "{ctx} {name} {opts:?}");
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{ctx} {name}");
            assert!(ev.assumed_paste_products.is_none(), "{ctx} {name} {opts:?}");
        }
        if let N::Unknown(reason) = ev.verdict {
            assert!(
                ev.unknown_provenance
                    .iter()
                    .any(|p| p.cause == MacroUnknownCause::Neutrality(reason)),
                "{ctx} {name} {opts:?}: {:?}",
                ev.unknown_provenance
            );
        }
    }
    got
}

fn non_neutral(v: &N, line: u32, reason: NonNeutralMacroReason) -> bool {
    matches!(v, N::NonNeutral(p) if p.line == line && p.reason == reason)
}

/// Neutral `V` and absent `ABSENT` before the stop; `V` redefined, and
/// `M` defined non-neutral, after it. `N` is non-neutral before the stop
/// and `#undef`'d after it.
const LATE: &str = "#define V 1\n#define N namespace\n";
const TAIL: &str = "#undef V\n#define V namespace\n#define M {\n#undef N\n#include \"h.h\"\n";

/// Asserts the fail-closed answers on a unit that stopped early.
fn stopped(fe: &FrontEnd<'_, '_>, ctx: &str) {
    let pp = fe.pp.record().unwrap();
    assert!(pp.stopped_early() && !pp.has_preprocessing_error(), "{ctx}");
    for name in ["V", "M", "ABSENT", "H_H"] {
        assert_eq!(verdict(fe, name, ctx), N::Unknown(U::StoppedEarly), "{ctx} {name}");
    }
    // The witness read before the stop stands, at its own line.
    let n = verdict(fe, "N", ctx);
    assert!(non_neutral(&n, 2, NonNeutralMacroReason::ScopeKeyword), "{ctx}: {n:?}");
}

/// `-ferror-limit=1`, the default error limit and `-Wfatal-errors` cut
/// the unit before the `#define` / `#undef` of the queried macros: no
/// `HeadNeutral`, no `NonNeutral` from the unread tail.
#[test]
fn fatal_stop_is_unknown() {
    for compat in COMPATS {
        let limit = format!("{LATE}int a = nope1;\nint b = nope2;\n{TAIL}");
        run("wp5424-limit", compat, &["-ferror-limit=1"], &limit, &[("h.h", H)], true, |fe| {
            stopped(fe, &format!("{compat} -ferror-limit=1"));
        });
        let mut many = LATE.to_owned();
        for i in 0..25 {
            writeln!(many, "int a{i} = nope{i};").unwrap();
        }
        many.push_str(TAIL);
        run("wp5424-limit-default", compat, &[], &many, &[("h.h", H)], true, |fe| {
            stopped(fe, &format!("{compat} default limit"));
        });
        let fatal = format!("{LATE}int a = nope1;\n{TAIL}");
        run("wp5424-fatal", compat, &["-Wfatal-errors"], &fatal, &[("h.h", H)], true, |fe| {
            stopped(fe, &format!("{compat} -Wfatal-errors"));
        });
    }
}

/// Control: the same unit with one error and no fatal one reads the whole
/// file; the answers are the ones every complete unit gets.
#[test]
fn one_error_without_fatal_is_unchanged() {
    for compat in COMPATS {
        let unit = format!("{LATE}int a = nope1;\n{TAIL}");
        run("wp5424-one-error", compat, &[], &unit, &[("h.h", H)], true, |fe| {
            let ctx = format!("{compat} one error");
            let pp = fe.pp.record().unwrap();
            assert!(!pp.stopped_early() && !pp.has_preprocessing_error(), "{ctx}");
            assert_eq!(verdict(fe, "ABSENT", &ctx), N::HeadNeutral, "{ctx}");
            assert_eq!(verdict(fe, "H_H", &ctx), N::HeadNeutral, "{ctx}");
            let v = verdict(fe, "V", &ctx);
            assert!(non_neutral(&v, 5, NonNeutralMacroReason::ScopeKeyword), "{ctx}: {v:?}");
            let m = verdict(fe, "M", &ctx);
            assert!(non_neutral(&m, 6, NonNeutralMacroReason::UnbalancedBracesOrRuleB), "{m:?}");
            let n = verdict(fe, "N", &ctx);
            assert!(non_neutral(&n, 2, NonNeutralMacroReason::ScopeKeyword), "{ctx}: {n:?}");
        });
    }
}

/// A preprocessing error (`#error`) does not stop the unit, but the query
/// still answers `Unknown(PreprocessingError)` for a neutral or absent
/// name; a non-neutral definition the command read, before or after the
/// error, is a witness.
#[test]
fn preprocessing_error_is_unknown() {
    const SRC: &str = "#define V 1\n#error boom\n#define M {\n";
    for compat in COMPATS {
        run("wp5424-pp-error", compat, &[], SRC, &[], true, |fe| {
            let ctx = format!("{compat} #error");
            let pp = fe.pp.record().unwrap();
            assert!(pp.has_preprocessing_error(), "{ctx}");
            for name in ["V", "ABSENT"] {
                assert_eq!(verdict(fe, name, &ctx), N::Unknown(U::PreprocessingError), "{name}");
            }
            let m = verdict(fe, "M", &ctx);
            assert!(non_neutral(&m, 3, NonNeutralMacroReason::UnbalancedBracesOrRuleB), "{m:?}");
        });
        // An answer that is already `Unknown` keeps its reason and its
        // provenance (the missing header's `#include` site).
        let missing = "#include \"missing.h\"\n#define V 1\n";
        run("wp5424-pp-missing", compat, &[], missing, &[], true, |fe| {
            let ctx = format!("{compat} missing header");
            assert!(fe.pp.record().unwrap().has_preprocessing_error(), "{ctx}");
            for name in ["V", "ABSENT"] {
                assert_eq!(verdict(fe, name, &ctx), N::Unknown(U::NeverEnteredHeader), "{name}");
            }
        });
        // Control: without the error both names are head-neutral.
        let ok = SRC.replace("#error boom\n", "");
        run("wp5424-pp-ok", compat, &[], &ok, &[], false, |fe| {
            for name in ["V", "ABSENT"] {
                assert_eq!(verdict(fe, name, compat), N::HeadNeutral, "{compat} {name}");
            }
        });
    }
}

/// The routes that credit evidence (A6 on a skipped `#define` and on a
/// skipped `#include`, the A7 paste receipt) answer `HeadNeutral` on a
/// complete unit and `Unknown(StoppedEarly)` on the same text cut at a
/// fatal error after it.
#[test]
fn credited_routes_fail_closed() {
    const SRC: &str = "#if 0\n#define V 2\n#else\n#define V 1\n#endif\n\
                       #if 0\n#include \"h.h\"\n#endif\n\
                       #define F(x) item_##x\nint F(Info);\n";
    let cases = [
        ("V", PlacementOptions::with_a6()),
        ("ABSENT", PlacementOptions::with_a6()),
        ("F", PlacementOptions::with_a6().with_a7_discover_all()),
    ];
    for compat in COMPATS {
        let ok = format!("{SRC}int a = 1;\nint F(Other);\n");
        run("wp5424-credit-ok", compat, &["-Wfatal-errors"], &ok, &[("h.h", H)], false, |fe| {
            let pp = fe.pp.record().unwrap();
            for (name, opts) in &cases {
                let ev = external_macro_neutrality_with_options(fe.ast, fe.sm, pp, name, opts);
                assert_eq!(ev.verdict, N::HeadNeutral, "{compat} {name} {opts:?}");
                assert_ne!(ev.assumptions, PlacementAssumptions::NONE, "{compat} {name}");
            }
            assert_eq!(
                paste_closure(fe.ast, fe.sm, pp, "F").products,
                Some(names(&["item_Info", "item_Other"])),
                "{compat}"
            );
        });
        let cut = format!("{SRC}int a = nope1;\nint F(Other);\n");
        run("wp5424-credit-cut", compat, &["-Wfatal-errors"], &cut, &[("h.h", H)], true, |fe| {
            let pp = fe.pp.record().unwrap();
            assert!(pp.stopped_early(), "{compat}");
            for (name, opts) in &cases {
                let ev = external_macro_neutrality_with_options(fe.ast, fe.sm, pp, name, opts);
                assert_eq!(ev.verdict, N::Unknown(U::StoppedEarly), "{compat} {name} {opts:?}");
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE, "{compat} {name}");
            }
            // The read text shows only `item_Info`: no closed set.
            assert_eq!(paste_closure(fe.ast, fe.sm, pp, "F").products, None, "{compat}");
            assert_eq!(fe.paste_closure("F").products, None, "{compat}");
        });
    }
}

/// `macro_name_status` (free function and `FrontEnd` method) proves no
/// absence on a cut unit or a unit with a preprocessing error, and gives no
/// `Present` witness either (its inventory scans whole buffers, past the
/// stop): every non-builtin name is `Unknown` with the unit's reason. A
/// builtin is still `Present`.
#[test]
fn macro_name_status_fails_closed() {
    let status = |fe: &FrontEnd<'_, '_>| {
        let pp = fe.pp.record().unwrap();
        let opts = PlacementOptions::off();
        let queried = ["ABSENT", "V", "M", "__LINE__"];
        let got = macro_name_status(fe.ast, fe.sm, pp, &queried, &opts);
        assert_eq!(got, fe.macro_name_status(&queried, &opts));
        assert!(matches!(got[3].verdict, MacroNameStatus::Present(_)), "{got:?}");
        got.into_iter().take(3).map(|e| e.verdict).collect::<Vec<_>>()
    };
    for compat in COMPATS {
        let unit = "#define V 1\nint a = nope1;\nint b = 2;\nint c = 3;\n#define M 2\n";
        run("wp5424-status-cut", compat, &["-Wfatal-errors"], unit, &[], true, |fe| {
            assert_eq!(status(fe), vec![MacroNameStatus::Unknown(U::StoppedEarly); 3], "{compat}");
        });
        run("wp5424-status-one", compat, &[], unit, &[], true, |fe| {
            let got = status(fe);
            assert_eq!(got[0], MacroNameStatus::Absent, "{compat}");
            assert!(matches!(got[1], MacroNameStatus::Present(_)), "{compat}");
            assert!(matches!(got[2], MacroNameStatus::Present(_)), "{compat}");
        });
        let error = "#define V 1\n#error boom\n";
        run("wp5424-status-error", compat, &[], error, &[], true, |fe| {
            let got = status(fe);
            assert_eq!(got, vec![MacroNameStatus::Unknown(U::PreprocessingError); 3], "{compat}");
        });
    }
}

/// A database caller merging per-command answers with
/// `with_imported_unknown`: a complete command's `HeadNeutral` merged with
/// a cut command's answer is `Unknown(StoppedEarly)` with the cut
/// command's provenance, and certifies nothing; a cut command's own
/// `NonNeutral` witness keeps priority over an imported unknown.
#[test]
fn merged_answers_fail_closed() {
    let opts = PlacementOptions::with_a6();
    let evidence = |fe: &FrontEnd<'_, '_>, name: &str| -> ExternalMacroNeutralityEvidence {
        fe.external_macro_neutrality_with_options(name, &opts)
    };
    for compat in COMPATS {
        // A6 waives the skipped `#include`: the clean answer certifies.
        let whole = "#if 0\n#include \"h.h\"\n#endif\n#define V 1\n";
        let files = [("h.h", H)];
        let clean =
            run("wp5424-merge-ok", compat, &[], whole, &files, false, |fe| evidence(fe, "V"));
        assert_eq!(clean.verdict, N::HeadNeutral, "{compat}");
        assert_ne!(clean.assumptions, PlacementAssumptions::NONE, "{compat}");
        let cut_src = format!("{whole}#define N namespace\nint a = nope1;\n#define V 3\n");
        let (cut_v, cut_n) =
            run("wp5424-merge-cut", compat, &["-Wfatal-errors"], &cut_src, &files, true, |fe| {
                (evidence(fe, "V"), evidence(fe, "N"))
            });
        assert_eq!(cut_v.verdict, N::Unknown(U::StoppedEarly), "{compat}");
        let merged = clean.clone().with_imported_unknown(&cut_v);
        assert_eq!(merged.verdict, N::Unknown(U::StoppedEarly), "{compat}");
        assert_eq!(merged.assumptions, PlacementAssumptions::NONE, "{compat}");
        assert_eq!(merged.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
        assert_eq!(merged.unknown_provenance, cut_v.unknown_provenance, "{compat}");
        assert!(non_neutral(&cut_n.verdict, 5, NonNeutralMacroReason::ScopeKeyword), "{compat}");
        let kept = cut_n.clone().with_imported_unknown(&cut_v);
        assert_eq!(kept.verdict, cut_n.verdict, "{compat}");
    }
}
