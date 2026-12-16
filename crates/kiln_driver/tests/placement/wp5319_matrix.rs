//! WP-5316 §6 X5, changing stub liveness and composing A6 with A7 alone.

use super::{
    AssumedExternalMacros, PlacementOptions, PpRecordScope, WaivedArmTarget, before, scratch,
    with_front_end,
};
use kiln_driver::{AssumedPasteProducts, SkippedDefinitionKind};

#[test]
fn wp5319_hot_stub_is_credited_only_when_skipped() {
    let dir = scratch::scratch("wp5319-hot-stub");
    // Both commands compile. In the second, moved is in legacy::changed.
    // Finish the extra scope after the cut so the live opener must refuse.
    // Like S13 the stub has a live open dependency, so an observed
    // definition alone cannot make its unbalanced replacement neutral.
    let hot = "#define DECL(n) namespace changed { API extern bool n;";
    std::fs::write(dir.join("absl.h"), format!("{hot}\n")).unwrap();
    let src = r#"#ifndef API
#define API
#endif
#ifdef HAS_ABSL
#include "absl.h"
#else
#define DECL(n) namespace t { extern bool n; }
#endif
namespace legacy {
DECL(one);
int anchor();
int moved();
#ifdef HAS_ABSL
}
#endif
}
"#;
    let cut = before(src, "int moved();");
    let policy = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
            with_front_end(&dir, compat, &[], src, scope, |u| {
                let ev = u.at_opts(cut, &policy).unwrap();
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 3, "{arms:?}");
                assert!(arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { chain_id: 1, arm_index: 0, .. }
                )));
                assert!(arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { chain_id: 1, arm_index: 0, .. }
                )));
                assert!(arms.iter().any(|a| matches!(a, WaivedArmTarget::SkippedDefinition {
                    chain_id: 1, arm_index: 0, arm_file, file, byte_range, macro_name, kind: SkippedDefinitionKind::Define
                } if arm_file.ends_with("unit.cpp") && file.ends_with("absl.h")
                    && macro_name == "DECL" && *byte_range == (0, u32::try_from(hot.len()).unwrap()))));
            });
            with_front_end(&dir, compat, &["-DHAS_ABSL"], src, scope, |u| {
                for opts in [&policy, &policy.clone().with_a7_discover_all()] {
                    assert!(matches!(
                        u.at_opts(cut, opts),
                        Err(super::R::ConditionalArmChangesScope { .. })
                    ));
                }
            });
        }
    }
}

#[test]
fn wp5319_a6_plus_a7_without_a5() {
    let dir = scratch::scratch("wp5319-a6-a7");
    let src = r"#if 1
#define FLAG(n) FLAGS_##n
#endif
#ifdef ALT
#define DECL() namespace changed {
#else
#define DECL() namespace t { extern bool FLAG(one); }
#endif
namespace legacy { DECL(); int anchor(); int moved();
#ifdef ALT
}
#endif
}
";
    let cut = before(src, "int moved();");
    let a6 = PlacementOptions::with_a6();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
            with_front_end(&dir, compat, &[], src, scope, |u| {
                assert!(u.at_opts(cut, &a6).is_err());
                assert!(u.at_opts(cut, &PlacementOptions::off().with_a7_discover_all()).is_err());
                let ev = u.at_opts(cut, &a6.clone().with_a7_discover_all()).unwrap();
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
                assert_eq!(
                    ev.assumed_paste_products,
                    AssumedPasteProducts::Known(["FLAGS_one".to_owned()].into())
                );
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 3, "{arms:?}");
                assert!(arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { chain_id: 0, arm_index: 1, condition_text, .. } if condition_text == "implicit #else"
                )));
                assert!(arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { chain_id: 1, arm_index: 0, .. }
                )));
                assert!(arms.iter().any(|a| matches!(a, WaivedArmTarget::SkippedDefinition {
                    chain_id: 1, arm_index: 0, macro_name, byte_range, kind: SkippedDefinitionKind::Define, ..
                } if macro_name=="DECL" && &src[byte_range.0 as usize..byte_range.1 as usize]=="#define DECL() namespace changed {")));
                assert_eq!(u.at_opts(cut, &a6.clone().with_a7_allowlist(["FLAGS_one"])), Ok(ev));
                assert!(u.at_opts(cut, &a6.clone().with_a7_allowlist(["unrelated"])).is_err());
            });
        }
    }
}
