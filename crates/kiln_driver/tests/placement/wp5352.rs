//! WP-5352, spec/ast.md §4.3.1. A numeric fallback can be neutral in
//! this command while the guarded provider remains open under A3′.

use super::{
    AssumedExternalMacros, AssumedObservedArms, ExternalMacroNeutrality, PlacementAssumptions,
    PlacementOptions, PpRecordScope, Unit, UnknownNeutralityReason, before, compile_with_clang,
    external_macro_neutrality_with_options, scratch, with_front_end, wp5296_fallback_arm,
};

const LIVE: &str = "#ifndef LIMIT
#define LIMIT 18446744073709551615ULL
#endif
int live_marker;
";
const MAIN: &str = "#include \"live.h\"
#if !defined(LIMIT)
#define LIMIT 0xffffffffffffffffULL
#endif
namespace N { unsigned long long f() { return LIMIT; } int stay(); }
";
const OVERRIDE: &str = "-DLIMIT=0; } } namespace M { unsigned long long g() { return 0";

fn check(u: &Unit<'_>) {
    let at = before(MAIN, "int stay");
    let query = |opts| external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "LIMIT", &opts);
    assert_eq!(
        query(PlacementOptions::off()).verdict,
        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
    );
    let observed = query(PlacementOptions::with_a6());
    assert_eq!(observed.verdict, ExternalMacroNeutrality::HeadNeutral);
    assert_eq!(observed.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
    let fallback = wp5296_fallback_arm(u, MAIN, 0, "#if !defined(LIMIT)");
    assert_eq!(observed.assumed_observed_arms, AssumedObservedArms::Known([fallback].into()));
    for a6 in [false, true] {
        for policy in [PlacementOptions::off(), PlacementOptions::with_a5_allowlist(["OTHER"])] {
            let options = policy.with_a6_observed_configurations(a6);
            assert!(u.at_opts(at, &options).is_err(), "{options:?}");
        }
        let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(a6);
        let allow =
            PlacementOptions::with_a5_allowlist(["LIMIT"]).with_a6_observed_configurations(a6);
        let ev = u.at_opts(at, &discover).unwrap();
        assert_eq!(ev.placement.opening, u.ns("N"));
        assert_eq!(
            ev.assumed_external_macros,
            AssumedExternalMacros::Known(["LIMIT".to_owned()].into())
        );
        assert!(ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
        assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
        assert_eq!(u.at_opts(at, &allow), Ok(ev));
    }
}

/// [cpp.cond], [cpp.replace]. Both runs skip the main-file fallback.
/// The command-line definition also bypasses the live header definition.
#[test]
fn guarded_provider_keeps_external_limit() {
    let dir = scratch::scratch("wp5352-guarded-provider");
    std::fs::write(dir.join("live.h"), LIVE).unwrap();
    for (clang, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        for (namespace, args) in [("N", &[][..]), ("M", &[OVERRIDE][..])] {
            let src = format!("{MAIN}int (*witness)() = &{namespace}::stay;\n");
            compile_with_clang(clang, dir.as_ref(), &src, args);
        }
        with_front_end(dir.as_ref(), compat, &[], MAIN, PpRecordScope::Full, |u| {
            check(&u);
        });
    }
}
