//! WP-5319. Check the actual cache slots as well as the public receipts.
use std::sync::Arc;

use kiln_pp::PpRecordScope;
use kiln_source::Overlay;

use super::Caches;
use crate::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use crate::{
    AssumedExternalMacros, AssumedPasteProducts, PlacementOptions, SkippedDefinitionKind,
    WaivedArmTarget,
};

fn check(src: &str, run: impl Fn(&FrontEnd<'_, '_>, &Caches) + Sync) {
    let file = std::env::temp_dir().join(format!("wp5319-lazy-{}.cpp", std::process::id()));
    for compat in [19, 22] {
        let mut overlay = Overlay::new();
        overlay.create(&file, Arc::from(src.as_bytes())).unwrap();
        let opts = FrontEndOptions {
            pp_record: true,
            pp_record_scope: PpRecordScope::Full,
            decl_extents: true,
            overlay: Some(Arc::new(overlay)),
            ..FrontEndOptions::default()
        };
        let args = [
            "-std=c++20".to_owned(),
            format!("-fclang-compat={compat}"),
            "-fsyntax-only".to_owned(),
            file.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let pp = fe.pp.record().unwrap();
            let index = fe
                .ast
                .placement_index(fe.sm, std::ptr::from_ref(pp).addr(), || {
                    crate::placement::source_instances(fe.sm, pp)
                })
                .unwrap();
            run(fe, index.config_scope(Caches::default));
        })
        .unwrap();
        assert_eq!((report.driver_errors, report.errors), (0, 0), "{:?}", report.first_error);
        report.value.unwrap();
    }
}

#[test]
fn ordinary_a6_credit_keeps_skipped_definitions_without_projection() {
    let src = "#ifdef ALT\n#define DECL(n) namespace changed {\n#else\n\
               #define DECL(n) namespace t { extern bool n; }\n#endif\n\
               namespace legacy { DECL(one); int anchor(); int moved(); }\n";
    check(src, |fe, cache| {
        let at = u32::try_from(src.find("int moved();").unwrap()).unwrap();
        let ev = fe
            .placement_admissible_with_options(
                fe.main_file.unwrap(),
                at,
                &PlacementOptions::with_a6(),
            )
            .unwrap();
        let targets = ev.assumed_observed_arms.known().unwrap();
        assert_eq!(targets.len(), 2);
        assert!(targets.iter().any(|t| matches!(t,WaivedArmTarget::ConditionalArm{condition_text,..} if condition_text=="#ifdef ALT")));
        assert!(targets.iter().any(|t| matches!(t,WaivedArmTarget::SkippedDefinition{
            macro_name,kind:SkippedDefinitionKind::Define,byte_range,..}
            if macro_name=="DECL" && &src[byte_range.0 as usize..byte_range.1 as usize]=="#define DECL(n) namespace changed {")));
        assert!(cache.strict.get().is_some());
        assert!(cache.observed.get().is_none());
        assert!(cache.observed_paste.get().is_none());
    });
}

#[test]
fn first_refusal_retries_with_paste_and_fresh_receipts() {
    let src = "#if !defined(FLAG)\n#define FLAG(n) FLAGS_##n\n#endif\n\
               #ifndef API\n#define API\n#endif\n\
               #ifdef ALT\n#define DECL() namespace changed {\n#else\n\
               #define DECL() namespace t { API extern bool FLAG(one); }\n#endif\n\
               namespace legacy { int anchor(); int early(); DECL(); int last(); int moved(); }\n";
    check(src, |fe, cache| {
        let query = |anchor: &str, options: &PlacementOptions| {
            let at = u32::try_from(src.find(anchor).unwrap()).unwrap();
            fe.placement_admissible_with_options(fe.main_file.unwrap(), at, options)
        };
        let without_a6 = PlacementOptions::with_a5_discover_all().with_a7_discover_all();
        let all = without_a6.clone().with_a6_observed_configurations(true);
        let early = query("int early();", &all).unwrap();
        assert!(early.assumed_paste_products.is_none());
        assert!(early.assumed_observed_arms.is_none());
        assert!(query("int moved();", &without_a6).is_err());
        assert!(cache.paste.get().is_some());
        assert!(cache.observed_paste.get().is_none());
        let ev = query("int moved();", &all).unwrap();
        assert!(cache.observed_paste.get().is_some());
        assert!(cache.observed.get().is_none());
        assert_eq!(
            ev.assumed_external_macros,
            AssumedExternalMacros::Known(["API".into(), "FLAG".into()].into())
        );
        assert_eq!(
            ev.assumed_paste_products,
            AssumedPasteProducts::Known(["FLAGS_one".into()].into())
        );
        assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 2);
        let replay = PlacementOptions::with_a5_allowlist(["API", "FLAG"])
            .with_a7_allowlist(["FLAGS_one"])
            .with_a6_observed_configurations(true);
        assert_eq!(query("int moved();", &replay), Ok(ev));
        assert_eq!(query("int early();", &all), Ok(early));
        assert!(query("int moved();", &without_a6).is_err());
    });
}
