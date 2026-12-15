//! WP-5354. The command supplying an unknown remains identifiable even
//! after the front end exits and a different observer imports its answer.
use std::path::Path;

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

fn inspect(
    dir: &Path,
    compat: &str,
    file: &str,
    tag: &str,
    source: &str,
    scope: PpRecordScope,
    first: &str,
) -> (PlacementHazardReport, ExternalMacroNeutralityEvidence) {
    let prefix = format!("{source}namespace n {{ {first} ");
    std::fs::write(dir.join(file), format!("{prefix}int stay(); }}\n")).unwrap();
    let mut fe = kiln_driver::front_end::FrontEndOptions::default();
    fe.working_directory = Some(dir.to_path_buf());
    fe.pp_record = true;
    fe.pp_record_scope = scope;
    fe.decl_extents = true;
    let opts = PlacementOptions {
        command_tag: Some(tag.to_owned()),
        ..PlacementOptions::with_a5_discover_all()
    };
    let argv = vec![
        "-std=c++20".to_string(),
        compat.to_string(),
        "-fsyntax-only".to_string(),
        file.to_owned(),
    ];
    let result = kiln_driver::front_end::run_front_end("kiln++", &argv, fe, |u| {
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
            &opts.with_a6_observed_configurations(true),
        );
        (report, query)
    })
    .unwrap();
    assert_eq!((result.driver_errors, result.errors), (0, 0));
    result.value.unwrap()
}

fn check_origin(item: &MacroUnknownProvenance, dir: &Path) {
    let origin = &item.origin_tu;
    assert_eq!(origin.command_tag.as_deref(), Some("7:1"));
    assert_eq!(origin.working_directory.as_deref(), Some(dir));
    assert!(Path::new(origin.main_file.as_deref().unwrap()).ends_with("a.cpp"));
    assert_eq!(item.names, ["WP_CONFIG".to_owned()].into());
    assert_eq!(item.directives.len(), 3, "{item:?}");
    for (file, kind, line, range, skipped) in [
        ("a.cpp", MacroDirectiveKind::Undef, 1, (0, 16), false),
        ("a.cpp", MacroDirectiveKind::Define, 2, (17, 36), false),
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
