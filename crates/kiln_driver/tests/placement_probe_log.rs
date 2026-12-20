//! Post-parse skipped-header probe log tests (WP-5477).
//!
//! Covers the cumulative per-unit log of non-entered files probed during
//! placement, neutrality, and macro-status queries (`FrontEnd::skipped_probes`,
//! `PpRecord::skipped_probes`, `SkippedIncludeLookup::skipped_probes`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::PlacementReason;

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kiln_wp5477_{}_{}_{}",
            std::process::id(),
            n,
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(&p, content).expect("write scratch file");
        p
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn base_options(dir: &Path, resolve_skipped: bool) -> FrontEndOptions {
    let mut opts = FrontEndOptions::default();
    opts.pp_record = true;
    opts.pp_record_resolve_skipped = resolve_skipped;
    opts.record_lookups = true;
    opts.decl_extents = true;
    opts.working_directory = Some(dir.to_path_buf());
    opts
}

/// Baseline reproduction (WP-5477, reduced from real code): toggling `b.h`
/// reached through `#ifdef ALT` -> `#include "a.h"` -> `#include "b.h"` flips
/// `placement_admissible` at `int stay();` from `Ok` to
/// `Err(ConditionalArmChangesScope)` while the unit's entered-file list,
/// `consulted`, and `lookups` remain identical across both runs.
#[test]
fn repro_skipped_transitive_include_flips_placement_with_identical_inputs() {
    let dir = ScratchDir::new("repro_flip");
    let main_src = "\
#ifdef ALT
#include \"a.h\"
#endif
int before_legacy();
namespace legacy {
int move();
int stay();
}
";
    dir.write("main.cpp", main_src);
    dir.write("a.h", "#include \"b.h\"\n");
    let offset = u32::try_from(main_src.find("int stay();").expect("stay offset")).unwrap();

    let argv: Vec<String> = vec![
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        "-std=c++20".to_owned(),
        "-UALT".to_owned(),
        "main.cpp".to_owned(),
    ];

    for resolve_skipped in [false, true] {
        let mut runs = Vec::new();
        for b_src in ["int external();\n", "namespace extra {\n"] {
            dir.write("b.h", b_src);
            let rep = run_front_end("kiln++", &argv, base_options(dir.path(), resolve_skipped), |fe| {
                let mf = fe.main_file.expect("main file");
                let entered: Vec<String> = fe
                    .sm
                    .file_ids()
                    .filter(|&f| fe.pp.was_entered(f))
                    .map(|f| fe.sm.file_name(f).to_owned())
                    .collect();
                let consulted: Vec<_> =
                    fe.consulted.iter().map(|c| (c.kind, c.path.clone())).collect();
                let lookups: Vec<String> = fe
                    .lookups
                    .map(|l| l.lookups.iter().map(|e| format!("{e:?}")).collect())
                    .unwrap_or_default();
                let verdict = fe.placement_admissible(mf, offset);
                (verdict, entered, consulted, lookups)
            })
            .expect("front end run");
            runs.push(rep.into_value().expect("complete unit"));
        }

        assert!(
            runs[0].0.is_ok(),
            "inert b.h should be admissible (resolve_skipped={resolve_skipped}): {:?}",
            runs[0].0
        );
        assert!(
            matches!(runs[1].0, Err(PlacementReason::ConditionalArmChangesScope { .. })),
            "unclosed namespace in b.h should refuse placement (resolve_skipped={resolve_skipped}): {:?}",
            runs[1].0
        );
        assert_eq!(runs[0].1, runs[1].1, "entered files stay identical");
        assert_eq!(runs[0].2, runs[1].2, "consulted stays identical");
        assert_eq!(runs[0].3, runs[1].3, "lookup log stays identical");
        assert!(
            !runs[0].1.iter().any(|p| p.ends_with("a.h") || p.ends_with("b.h")),
            "neither a.h nor b.h was entered"
        );
        assert!(
            !runs[0].3.iter().any(|l| l.contains("b.h")),
            "transitive b.h never appears in LookupLog"
        );
    }
}
