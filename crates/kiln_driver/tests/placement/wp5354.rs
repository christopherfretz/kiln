//! WP-5354. The command supplying an unknown remains identifiable even
//! after the front end exits and a different observer imports its answer.
use std::path::Path;

use kiln_driver::front_end::{FrontEnd, FrontEndReport};
use kiln_driver::{
    AssumedExternalMacros, ExternalMacroNeutrality, ExternalMacroNeutralityEvidence,
    ExternalMacroUnknown, MacroDirectiveKind, MacroUnknownCause, MacroUnknownProvenance,
    PlacementHazardReport, PlacementOptions, UnknownNeutralityReason,
    external_macro_neutrality_with_options, placement_hazards,
};
use kiln_pp::PpRecordScope;

const HEADER: &str = "#ifndef WP_CONFIG\n#define WP_CONFIG 17\n#endif\n";
const A: &str = "#undef WP_CONFIG\n#define WP_CONFIG 7\n#include \"shared.h\"\n";
const B: &str = "#include \"shared.h\"\n";

fn run_fixture<R: Send>(
    dir: &Path,
    compat: &str,
    file: &str,
    scope: PpRecordScope,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> R + Send,
) -> FrontEndReport<R> {
    let mut fe = kiln_driver::front_end::FrontEndOptions::default();
    fe.working_directory = Some(dir.to_path_buf());
    fe.pp_record = true;
    fe.pp_record_resolve_skipped = true;
    fe.pp_record_scope = scope;
    fe.decl_extents = true;
    // The queries answer on a unit cut short (a missing header) too
    // (WP-5444).
    fe.call_on_cut_short = true;
    let argv = vec![
        "-std=c++20".to_string(),
        compat.to_string(),
        "-fsyntax-only".to_string(),
        file.to_owned(),
    ];
    kiln_driver::front_end::run_front_end("kiln++", &argv, fe, |fe| {
        super::wp6968::front(fe);
        check(fe)
    })
    .unwrap()
}

fn inspect(
    dir: &Path,
    compat: &str,
    file: &str,
    tag: &str,
    source: &str,
    scope: PpRecordScope,
    first: &str,
) -> (PlacementHazardReport, ExternalMacroNeutralityEvidence) {
    inspect_query(dir, compat, file, tag, source, (scope, true), first)
}

fn inspect_query(
    dir: &Path,
    compat: &str,
    file: &str,
    tag: &str,
    source: &str,
    (scope, a6): (PpRecordScope, bool),
    first: &str,
) -> (PlacementHazardReport, ExternalMacroNeutralityEvidence) {
    let prefix = format!("{source}namespace n {{ {first} ");
    std::fs::write(dir.join(file), format!("{prefix}int stay(); }}\n")).unwrap();
    let opts = PlacementOptions {
        command_tag: Some(tag.to_owned()),
        ..PlacementOptions::with_a5_discover_all()
    };
    let result = run_fixture(dir, compat, file, scope, |u| {
        let pp = u.pp.record().unwrap();
        let report = placement_hazards(
            u.ast,
            u.sm,
            pp,
            u.main_file.unwrap(),
            u32::try_from(prefix.len()).unwrap(),
            &opts,
        );
        let query = external_macro_neutrality_with_options(
            u.ast,
            u.sm,
            pp,
            "WP_CONFIG",
            &opts.with_a6_observed_configurations(a6),
        );
        (report, query)
    });
    assert_eq!((result.driver_errors, result.errors), (0, 0));
    result.value.unwrap()
}

fn check_origin(item: &MacroUnknownProvenance, dir: &Path) {
    let origin = &item.origin_tu;
    assert_eq!(origin.command_tag.as_deref(), Some("7:1"));
    assert_eq!(origin.working_directory.as_deref(), Some(dir));
    assert!(Path::new(origin.main_file.as_deref().unwrap()).ends_with("a.cpp"));
    check_chain_sites(item, 1, 0);
}

fn check_chain_sites(item: &MacroUnknownProvenance, line: u32, offset: u32) {
    assert_eq!(item.names, ["WP_CONFIG".to_owned()].into());
    assert_eq!(item.directives.len(), 3, "{item:?}");
    for (file, kind, line, range, skipped) in [
        ("a.cpp", MacroDirectiveKind::Undef, line, (offset, offset + 16), false),
        ("a.cpp", MacroDirectiveKind::Define, line + 1, (offset + 17, offset + 36), false),
        ("shared.h", MacroDirectiveKind::Define, 2, (18, 38), true),
    ] {
        assert!(
            item.directives.iter().any(|d| d.name == "WP_CONFIG"
                && d.kind == kind
                && Path::new(&d.site.file).ends_with(file)
                && d.site.line == line
                && d.site.byte_range == range
                && d.skipped == skipped),
            "{item:?}"
        );
    }
}

#[test]
fn unknown_keeps_the_command_and_the_chain() {
    let dir = super::scratch::scratch("wp5354");
    std::fs::write(dir.join("shared.h"), HEADER).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            let (a, query) =
                inspect(&dir, compat, "a.cpp", "7:1", A, scope, "int first = WP_CONFIG;");
            let hazard = a
                .hazards
                .iter()
                .find(|h| h.a5_unknown_reason == Some(ExternalMacroUnknown::UndefRedefChain))
                .unwrap_or_else(|| panic!("{a:?}"));
            assert_eq!(hazard.a5_unknown_provenance.len(), 1);
            let item = &hazard.a5_unknown_provenance[0];
            assert_eq!(
                item.cause,
                MacroUnknownCause::Placement(ExternalMacroUnknown::UndefRedefChain)
            );
            check_origin(item, &dir);
            if scope == PpRecordScope::Structure {
                continue;
            }
            assert_eq!(
                query.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
            );
            assert_eq!(query.unknown_provenance.len(), 1);
            check_origin(&query.unknown_provenance[0], &dir);
            let (b, local) =
                inspect(&dir, compat, "b.cpp", "9:0", B, scope, "int first = WP_CONFIG;");
            assert!(b.hazards.iter().all(|h| h.a5_unknown_provenance.is_empty()));
            assert_eq!(
                b.verdict.unwrap().assumed_external_macros,
                AssumedExternalMacros::Known(["WP_CONFIG".to_owned()].into())
            );
            assert_eq!(local.verdict, ExternalMacroNeutrality::HeadNeutral);
            let combined = local.clone().with_imported_unknown(&query);
            assert_eq!(combined, query);
            let (_, other) =
                inspect(&dir, compat, "a.cpp", "7:0", A, scope, "int first = WP_CONFIG;");
            let twice = combined.with_imported_unknown(&other).with_imported_unknown(&query);
            assert_eq!(twice, local.with_imported_unknown(&other).with_imported_unknown(&query));
            let tags: Vec<_> = twice
                .unknown_provenance
                .iter()
                .map(|p| p.origin_tu.command_tag.as_deref().unwrap())
                .collect();
            assert_eq!(tags, ["7:0", "7:1"]);
        }
    }
}

#[test]
fn neutrality_without_a_hazard_and_multiple_origins() {
    let dir = super::scratch::scratch("wp5354-query-only");
    std::fs::write(dir.join("shared.h"), HEADER).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let no_use = |file, tag, src| {
            inspect(&dir, compat, file, tag, src, PpRecordScope::Full, "int first();")
        };
        let (report, a) = no_use("a.cpp", "7:1", A);
        assert!(report.hazards.is_empty());
        let (_, c) = no_use("c.cpp", "1:3", A);
        let (_, b) = no_use("b.cpp", "9:2", B);
        let combined = b.with_imported_unknown(&c).with_imported_unknown(&a);
        assert_eq!(combined.unknown_provenance.len(), 2);
        check_origin(&combined.unknown_provenance[0], &dir);
        assert_eq!(combined.unknown_provenance[1].origin_tu.command_tag.as_deref(), Some("1:3"));
        assert_eq!(
            combined.unknown_provenance[0].cause,
            MacroUnknownCause::Neutrality(UnknownNeutralityReason::SkippedDefine)
        );
        assert_eq!(combined.unknown_provenance[1].directives, c.unknown_provenance[0].directives);
    }
}

/// WP-5354. The skipped file never enters this command's source manager.
#[test]
fn scratch_directives_and_import_precedence() {
    use kiln_driver::{AssumedObservedArms, PlacementAssumptions};
    let dir = super::scratch::scratch("wp5354-skipped");
    std::fs::write(dir.join("shared.h"), HEADER).unwrap();
    std::fs::write(dir.join("never.h"), "#undef WP_CONFIG\n#define WP_CONFIG 3\n").unwrap();
    std::fs::write(dir.join("other.h"), "#define WP_OTHER 3\n").unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let check = |file, src| {
            inspect(&dir, compat, file, "5:0", src, PpRecordScope::Full, "int first = WP_CONFIG;")
        };
        let (report, _) = check(
            "m.cpp",
            "#ifdef OTHER_OS\n#include \"never.h\"\n#endif\n#include \"shared.h\"\n",
        );
        let chain = report
            .hazards
            .iter()
            .find(|h| h.a5_unknown_reason == Some(ExternalMacroUnknown::UndefRedefChain))
            .unwrap_or_else(|| panic!("{report:?}"));
        let sites: Vec<_> = chain
            .a5_unknown_provenance
            .iter()
            .flat_map(|p| &p.directives)
            .filter(|d| {
                Path::new(&d.site.file).ends_with("never.h") && d.name == "WP_CONFIG" && d.skipped
            })
            .map(|d| (d.kind, d.site.line, d.site.byte_range))
            .collect();
        assert_eq!(
            sites,
            [(MacroDirectiveKind::Undef, 1, (0, 16)), (MacroDirectiveKind::Define, 2, (17, 36))]
        );
        let (_, source) = check("a.cpp", A);
        let (_, local) = check(
            "b.cpp",
            "#ifdef OTHER_OS\n#include \"other.h\"\n#endif\n#include \"shared.h\"\n",
        );
        assert_eq!(local.verdict, ExternalMacroNeutrality::HeadNeutral);
        assert_eq!(local.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        assert!(matches!(local.assumed_observed_arms, AssumedObservedArms::Known(_)));
        let imported = local.with_imported_unknown(&source);
        assert_eq!(imported, source);
        assert_eq!(imported.assumptions, PlacementAssumptions::NONE);
        assert_eq!(imported.assumed_observed_arms, AssumedObservedArms::None);
        let (_, blocked) = inspect(
            &dir,
            compat,
            "c.cpp",
            "5:1",
            "#define WP_CONFIG namespace nested {\n",
            PpRecordScope::Full,
            "int first();",
        );
        assert!(matches!(blocked.verdict, ExternalMacroNeutrality::NonNeutral(_)));
        assert_eq!(blocked.clone().with_imported_unknown(&source), blocked);
    }
}

/// WP-5354. A queried name need not have a local definition. Report the
/// physical inclusion or pragma that kept its neutrality proof open.
#[test]
fn blocking_directives_without_definitions() {
    let dir = super::scratch::scratch("wp5354-blockers");
    std::fs::write(dir.join("other.h"), "#define WP_OTHER 1\n").unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (source, kind, reason, line, skipped) in [
            (
                "#ifdef OTHER_OS\n#include \"other.h\"\n#endif\n",
                MacroDirectiveKind::Include,
                UnknownNeutralityReason::NeverEnteredHeader,
                2,
                true,
            ),
            (
                "#pragma push_macro(\"WP_CONFIG\")\n",
                MacroDirectiveKind::PushPopMacro,
                UnknownNeutralityReason::PushPopMacro,
                1,
                false,
            ),
        ] {
            let (_, answer) = inspect_query(
                &dir,
                compat,
                "n.cpp",
                "5:0",
                source,
                (PpRecordScope::Full, false),
                "int first();",
            );
            assert_eq!(answer.verdict, ExternalMacroNeutrality::Unknown(reason));
            let item = &answer.unknown_provenance[0];
            assert_eq!(item.directives.len(), 1, "{item:?}");
            let d = &item.directives[0];
            assert_eq!(d.kind, kind);
            assert_eq!(d.name, "WP_CONFIG");
            assert_eq!(d.skipped, skipped);
            assert!(Path::new(&d.site.file).ends_with("n.cpp"));
            assert_eq!(d.site.line, line);
            let (lo, hi) = d.site.byte_range;
            assert_eq!(
                &source[lo as usize..hi as usize],
                source.lines().nth((line - 1) as usize).unwrap()
            );
        }
    }
}

/// WP-5354. A6 waives the unrelated skipped inclusion, but the same
/// physical directive was reached in another instance of twice.h.
#[test]
fn only_the_live_conflict_blocks_a6() {
    let dir = super::scratch::scratch("wp5354-conflict");
    std::fs::write(dir.join("leaf.h"), "#define OK 1\n").unwrap();
    std::fs::write(dir.join("twice.h"), "#ifdef ACTIVE\n#include HEADER\n#endif\n").unwrap();
    let source = "#ifdef ABSENT\n#include \"missing.h\"\n#endif\n#define HEADER \"leaf.h\"\n#define ACTIVE\n#include \"twice.h\"\n#undef ACTIVE\n#include \"twice.h\"\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let (_, answer) =
            inspect(&dir, compat, "m.cpp", "8:0", source, PpRecordScope::Full, "int first();");
        assert_eq!(
            answer.verdict,
            ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader)
        );
        let sites = &answer.unknown_provenance[0].directives;
        assert_eq!(sites.len(), 1, "{sites:?}");
        assert_eq!(sites[0].kind, MacroDirectiveKind::Include);
        assert!(sites[0].skipped);
        assert!(Path::new(&sites[0].site.file).ends_with("twice.h"));
        assert_eq!(sites[0].site.line, 2);
        assert_eq!(sites[0].site.byte_range, (14, 29));
    }
}

fn check_live_include(
    answer: &ExternalMacroNeutralityEvidence,
    file: &str,
    line: u32,
    range: (u32, u32),
) {
    let reason = UnknownNeutralityReason::NeverEnteredHeader;
    assert_eq!(answer.verdict, ExternalMacroNeutrality::Unknown(reason));
    let [item] = answer.unknown_provenance.as_slice() else { panic!("{answer:?}") };
    assert_eq!(item.cause, MacroUnknownCause::Neutrality(reason));
    let [d] = item.directives.as_slice() else { panic!("{item:?}") };
    assert_eq!(d.kind, MacroDirectiveKind::Include);
    assert_eq!(d.name, "WP_CONFIG");
    assert!(!d.skipped);
    assert!(Path::new(&d.site.file).ends_with(file));
    assert_eq!(d.site.line, line);
    assert_eq!(d.site.byte_range, range);
}

/// WP-5354, [cpp.include]. The chosen header was entered, but a different
/// definition of HDR could select the other target at the same directive.
#[test]
fn computed_operand_blames_the_live_include() {
    let dir = super::scratch::scratch("wp5354-computed");
    for header in ["leaf.h", "other.h"] {
        std::fs::write(dir.join(header), "\n").unwrap();
    }
    let source = "#ifdef X_OS\n#define HDR \"other.h\"\n#else\n#define HDR \"leaf.h\"\n#endif\n#include HDR\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let (_, answer) = inspect_query(
            &dir,
            compat,
            "c.cpp",
            "6:0",
            source,
            (PpRecordScope::Full, false),
            "int first = 1;",
        );
        check_live_include(&answer, "c.cpp", 6, (68, 80));
    }
}

/// WP-5354, [cpp.replace]. A skipped unrelated inclusion is not part of
/// the definition chain, even when A6 cannot waive that inclusion.
#[test]
fn undef_redef_hazard_excludes_unrelated_includes() {
    let dir = super::scratch::scratch("wp5354-redef");
    std::fs::write(dir.join("other.h"), "#define WP_OTHER 1\n").unwrap();
    std::fs::write(dir.join("shared.h"), HEADER).unwrap();
    let prefix = format!(
        "#ifdef OTHER_OS\n#include \"other.h\"\n#endif\n{A}namespace n {{ int first = WP_CONFIG; "
    );
    std::fs::write(dir.join("a.cpp"), format!("{prefix}int stay(); }}\n")).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let result = run_fixture(&dir, compat, "a.cpp", PpRecordScope::Full, |u| {
            for a6 in [false, true] {
                let opts =
                    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(a6);
                let report = placement_hazards(
                    u.ast,
                    u.sm,
                    u.pp.record().unwrap(),
                    u.main_file.unwrap(),
                    u32::try_from(prefix.len()).unwrap(),
                    &opts,
                );
                let reason = ExternalMacroUnknown::UndefRedefChain;
                let chain = report
                    .hazards
                    .iter()
                    .find(|h| h.a5_unknown_reason == Some(reason))
                    .unwrap_or_else(|| panic!("{report:?}"));
                let [item] = chain.a5_unknown_provenance.as_slice() else { panic!("{chain:?}") };
                assert_eq!(item.cause, MacroUnknownCause::Placement(reason));
                check_chain_sites(item, 4, 42);
            }
        });
        assert_eq!((result.driver_errors, result.errors), (0, 0));
        result.value.unwrap();
    }
}

/// WP-5354, [cpp.include]. A live missing header takes priority over the
/// earlier skipped target. Require the expected diagnostic and retained record.
#[test]
fn live_unentered_include_precedes_the_skipped_target() {
    let dir = super::scratch::scratch("wp5354-live-missing");
    std::fs::write(dir.join("other.h"), "#define WP_OTHER 1\n").unwrap();
    let source = "#ifdef OTHER_OS\n#include \"other.h\"\n#endif\n#include \"missing.h\"\n";
    std::fs::write(dir.join("m.cpp"), source).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let result = run_fixture(&dir, compat, "m.cpp", PpRecordScope::Full, |u| {
            for a6 in [false, true] {
                let opts =
                    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(a6);
                let answer = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp.record().unwrap(),
                    "WP_CONFIG",
                    &opts,
                );
                check_live_include(&answer, "m.cpp", 4, (42, 62));
            }
        });
        assert_eq!((result.driver_errors, result.errors), (0, 1));
        assert!(result.first_error.unwrap().message.contains("missing.h"));
        result.value.unwrap();
    }
}
