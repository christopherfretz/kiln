//! WP-5316 §1, §6. Unedited `llvmorg-19.1.7` tree and corresponding `CMake` build.
//! ```sh
//! KILN_RESOURCE_DIR="$PWD/resource" LLVM_PROJECT=/path/to/llvm-project LLVM_BUILD=/path/to/build \
//!   cargo test -p kiln_driver --lib wp5319_headers -- --ignored --nocapture
//! ```

use super::{InstanceScan, PlacementOptions, PpRecordScope, Step7Evidence, a7};
use crate::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use crate::placement::{placement_admissible_with_options, source_instances};
use std::collections::BTreeSet;
use std::path::PathBuf;

// The public cut reports the first refusal. Visit the production Step 7
// hazards once each at the end of every instance included before the cut.
// Inherited hazards with the same physical opener count only once.
fn blockers(fe: &FrontEnd<'_, '_>) -> BTreeSet<String> {
    let sm = fe.sm;
    let pp = fe.pp.record().unwrap();
    let index = fe
        .ast
        .placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
        .unwrap();
    let policy = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let main = fe.main_file.unwrap();
    let cut = u32::try_from(sm.text(main).find("int moved();").unwrap()).unwrap();
    assert!(placement_admissible_with_options(fe.ast, sm, pp, main, cut, &policy).is_err());
    let cs = a7::scope(fe.ast, sm, pp, index, false, true);
    let mut openers = BTreeSet::new();
    for (&base, scan) in &cs.instances {
        let (_, end) = sm.entry_bounds(base).unwrap();
        for h in scan.hazards.iter().chain(&scan.unterminated) {
            if InstanceScan::try_waive_hazard(h, end, &[], &policy, &mut Step7Evidence::default()) {
                continue;
            }
            // A child summary without a witness is reattached at each
            // including hash. The original is counted in the child scan.
            if h.witness.is_none() && pp.incs().iter().any(|inc| inc.hash == h.at) {
                continue;
            }
            // The five direct CMP_HELPER invocations have no conditional
            // witness. They are individual sites, unlike a shared #if.
            let opener = h.witness.map_or(h.at, |(opener, _)| pp.cond(opener).hash);
            let site = sm.line_col(opener).unwrap();
            let path = sm.file_name(site.file);
            let file = path.rsplit('/').next().unwrap();
            openers.insert(format!("{file}:{}", site.line));
        }
    }
    openers
}

#[test]
#[ignore = "requires LLVM_PROJECT and LLVM_BUILD for LLVM 19.1.7"]
fn pristine_llvm_headers() {
    let project = PathBuf::from(std::env::var_os("LLVM_PROJECT").expect("LLVM_PROJECT"));
    let build = PathBuf::from(std::env::var_os("LLVM_BUILD").expect("LLVM_BUILD"));
    for (unit, expected) in [("gtest", 15), ("gmock", 18)] {
        for compat in [19, 22] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                let args = [
                    "-std=c++17".into(),
                    "-fsyntax-only".into(),
                    format!("-fclang-compat={compat}"),
                    format!("-I{}/third-party/unittest/googletest/include", project.display()),
                    format!("-I{}/third-party/unittest/googlemock/include", project.display()),
                    format!("-I{}/include", build.display()),
                    format!("-I{}/llvm/include", project.display()),
                    format!("{}/tests/placement/wp5319-{unit}.cpp", env!("CARGO_MANIFEST_DIR")),
                ];
                let opts = FrontEndOptions {
                    pp_record: true,
                    pp_record_scope: scope,
                    pp_record_resolve_skipped: true,
                    decl_extents: true,
                    ..FrontEndOptions::default()
                };
                let report = run_front_end("kiln++", &args, opts, blockers).unwrap();
                assert_eq!(
                    (report.errors, report.driver_errors),
                    (0, 0),
                    "{:?}",
                    report.first_error
                );
                let sites = report.value.unwrap();
                let context = format!("{unit} {compat} {scope:?} {sites:?}");
                eprintln!("{context}");
                assert_eq!(sites.len(), expected, "{context}");
                assert_eq!(
                    sites.iter().filter(|s| s.starts_with("gmock")).count(),
                    expected - 15,
                    "{context}"
                );
            }
        }
    }
}
