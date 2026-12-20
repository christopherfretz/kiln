//! Post-parse skipped-header probe log tests (WP-5477).
//!
//! Covers the cumulative per-unit log of non-entered files probed during
//! placement, neutrality, and macro-status queries (`FrontEnd::skipped_probes`,
//! `PpRecord::skipped_probes`, `SkippedIncludeLookup::skipped_probes`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{
    Io, PlacementOptions, PlacementReason, SharedWriter, SkippedOpaqueReason, SkippedProbeEntry,
    SkippedProbeOrigin, SkippedProbeOutcome, external_macro_neutrality,
    external_macro_neutrality_with_options, macro_name_status, non_neutral_external_macros,
    paste_closure, placement_admissible, placement_hazards, run_as,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed};
use kiln_pp::{
    HeaderSearch, IncludeRequest, IncludeResolver, NoIncludes, PpOptions, PpRecordScope,
    Preprocessor, RealFs, RecordCarry, ResolvedInclude, SearchList, SkippedIncludeLookup,
    SkippedLookupResult,
};
use kiln_sema::target::Target;
use kiln_source::symbol::Interner;
use kiln_source::{Overlay, SourceManager, WorkDir};

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kiln_wp5477_{}_{}_{}", std::process::id(), n, tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(&p, content).expect("write scratch file");
        p
    }

    fn mkdir(&self, rel: &str) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(&p).expect("create scratch subdir");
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
    opts.pp_record_scope = PpRecordScope::Full;
    opts.pp_record_resolve_skipped = resolve_skipped;
    opts.record_lookups = true;
    opts.decl_extents = true;
    opts.working_directory = Some(dir.to_path_buf());
    opts
}

fn argv_cpp(extra: &[&str]) -> Vec<String> {
    let mut args = vec!["-fsyntax-only".to_owned(), TARGET.to_owned(), "-std=c++20".to_owned()];
    args.extend(extra.iter().map(|s| (*s).to_owned()));
    args
}

fn assert_sorted_unique(entries: &[SkippedProbeEntry]) {
    for w in entries.windows(2) {
        assert!(
            w[0].path.as_bytes() < w[1].path.as_bytes(),
            "probe log must be strictly sorted by path bytes with one entry per path: {:?} >= {:?}",
            w[0],
            w[1]
        );
    }
}

fn find_entry<'a>(entries: &'a [SkippedProbeEntry], path: &str) -> &'a SkippedProbeEntry {
    entries
        .iter()
        .find(|e| e.path == path)
        .unwrap_or_else(|| panic!("expected probe entry for `{path}`, got {entries:#?}"))
}

fn run_driver_ok(dir: &Path, extra: &[&str]) {
    let mut argv = vec![
        TARGET.to_owned(),
        "-working-directory".to_owned(),
        dir.to_string_lossy().into_owned(),
    ];
    argv.extend(extra.iter().map(|s| (*s).to_owned()));
    let stderr = SharedWriter::new(Vec::<u8>::new());
    let io = Io { stdin: Box::new(std::io::empty()), stdout: Box::new(Vec::<u8>::new()), stderr };
    let code = run_as("kiln++", &argv, io);
    assert_eq!(code, 0, "driver command {argv:?} failed with exit code {code}");
}

/// Reproduction (WP-5477, reduced from real code): toggling `b.h` reached
/// through `#ifdef ALT` -> `#include "a.h"` -> `#include "b.h"` flips
/// `placement_admissible` at `int stay();` from `Ok` to
/// `Err(ConditionalArmChangesScope)` while the unit's entered-file list,
/// `consulted`, and `lookups` remain identical; `skipped_probes()` captures
/// both `./a.h` and `./b.h` as `Found { text_read: true }`, explaining the flip.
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
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    for resolve_skipped in [false, true] {
        let mut runs = Vec::new();
        for b_src in ["int external();\n", "namespace extra {\n"] {
            dir.write("b.h", b_src);
            let rep =
                run_front_end("kiln++", &argv, base_options(dir.path(), resolve_skipped), |fe| {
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
                    assert_eq!(
                        fe.skipped_probes(),
                        Some(Vec::new()),
                        "no probes recorded before any post-parse query runs"
                    );
                    let verdict = fe.placement_admissible(mf, offset);
                    let probes = fe.skipped_probes().expect("tracked probe log");
                    let pp_probes = fe.pp.record().unwrap().skipped_probes().expect("pp probe log");
                    assert_eq!(probes, pp_probes, "FrontEnd and PpRecord snapshots match");
                    (verdict, entered, consulted, lookups, probes)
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

        for (_, _, _, _, probes) in &runs {
            assert_sorted_unique(probes);
            let a = find_entry(probes, "./a.h");
            assert_eq!(a.origin, SkippedProbeOrigin::Disk);
            assert_eq!(a.outcome, SkippedProbeOutcome::Found { text_read: true });
            let b = find_entry(probes, "./b.h");
            assert_eq!(b.origin, SkippedProbeOrigin::Disk);
            assert_eq!(b.outcome, SkippedProbeOutcome::Found { text_read: true });
        }
    }
}

/// A missing candidate earlier on the include search path is logged as
/// `Missing`; creating a file at that logged path flips the placement answer.
#[test]
fn missing_then_present_candidate_earlier_on_search_path() {
    let dir = ScratchDir::new("missing_then_present");
    dir.mkdir("early");
    dir.write("late/dep.h", "int ok();\n");
    let main_src = "\
#ifdef ALT
#include <dep.h>
#endif
namespace legacy {
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "-I", "early", "-I", "late", "main.cpp"]);

    let (v1, probes1) = run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
        let mf = fe.main_file.unwrap();
        let v = fe.placement_admissible(mf, offset);
        (v, fe.skipped_probes().unwrap())
    })
    .unwrap()
    .into_value()
    .unwrap();
    assert!(v1.is_ok(), "late/dep.h is inert: {v1:?}");
    assert_sorted_unique(&probes1);
    let early = find_entry(&probes1, "early/dep.h");
    assert_eq!(early.origin, SkippedProbeOrigin::Disk);
    assert_eq!(early.outcome, SkippedProbeOutcome::Missing);
    let late = find_entry(&probes1, "late/dep.h");
    assert_eq!(late.origin, SkippedProbeOrigin::Disk);
    assert_eq!(late.outcome, SkippedProbeOutcome::Found { text_read: true });

    // Materialize a file at the logged Missing path -> flips placement to Err.
    dir.write("early/dep.h", "namespace hijack {\n");
    let (v2, probes2) = run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
        let mf = fe.main_file.unwrap();
        let v = fe.placement_admissible(mf, offset);
        (v, fe.skipped_probes().unwrap())
    })
    .unwrap()
    .into_value()
    .unwrap();
    assert!(
        matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "file appearing at early/dep.h must flip answer: {v2:?}"
    );
    let early2 = find_entry(&probes2, "early/dep.h");
    assert_eq!(early2.outcome, SkippedProbeOutcome::Found { text_read: true });
    assert!(
        !probes2.iter().any(|e| e.path == "late/dep.h"),
        "search stopped at early/dep.h without probing late/dep.h"
    );
}

/// A directory at a candidate path earlier on the search path is logged as
/// `Missing` while search continues to the later regular file.
#[test]
fn directory_at_candidate_path_earlier_on_search_path() {
    let dir = ScratchDir::new("dir_candidate");
    dir.mkdir("early/dep.h");
    dir.write("late/dep.h", "int ok();\n");
    let main_src = "\
#ifdef ALT
#include <dep.h>
#endif
namespace legacy {
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "-I", "early", "-I", "late", "main.cpp"]);

    let (verdict, probes) = run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
        let mf = fe.main_file.unwrap();
        let v = fe.placement_admissible(mf, offset);
        (v, fe.skipped_probes().unwrap())
    })
    .unwrap()
    .into_value()
    .unwrap();
    assert!(verdict.is_ok(), "directory candidate skipped to inert regular file: {verdict:?}");
    assert_sorted_unique(&probes);
    assert_eq!(find_entry(&probes, "early/dep.h").outcome, SkippedProbeOutcome::Missing);
    assert_eq!(
        find_entry(&probes, "late/dep.h").outcome,
        SkippedProbeOutcome::Found { text_read: true }
    );
}

/// Opaque skipped-include targets record the exact `SkippedOpaqueReason`
/// (`TooLarge`, `InvalidUtf8`, and `StatError` on a symlink loop).
#[test]
fn opaque_targets_record_exact_reason() {
    // 1. Oversized (> 4 MiB) -> TooLarge
    {
        let dir = ScratchDir::new("opaque_large");
        let big = vec![b' '; 4 * 1024 * 1024 + 16];
        dir.write("big.h", big);
        let main_src = "#ifdef ALT\n#include \"big.h\"\n#endif\nnamespace n {\nint stay();\n}\n";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "main.cpp"]);
        let (v, probes) = run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap();
        assert!(v.is_err());
        let e = find_entry(&probes, "./big.h");
        assert_eq!(e.origin, SkippedProbeOrigin::Disk);
        assert_eq!(e.outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::TooLarge));
    }

    // 2. Invalid UTF-8 -> InvalidUtf8
    {
        let dir = ScratchDir::new("opaque_utf8");
        dir.write("bad.h", &[0xFFu8, 0xFE, b'\n'][..]);
        let main_src = "#ifdef ALT\n#include \"bad.h\"\n#endif\nnamespace n {\nint stay();\n}\n";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "main.cpp"]);
        let (v, probes) = run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap();
        assert!(v.is_err());
        let e = find_entry(&probes, "./bad.h");
        assert_eq!(e.origin, SkippedProbeOrigin::Disk);
        assert_eq!(e.outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::InvalidUtf8));
    }

    // 3. Symlink loop (ELOOP) -> StatError (works even as root on Linux)
    #[cfg(unix)]
    {
        let dir = ScratchDir::new("opaque_eloop");
        std::os::unix::fs::symlink("loop.h", dir.path().join("loop.h")).expect("create loop");
        let main_src = "#ifdef ALT\n#include \"loop.h\"\n#endif\nnamespace n {\nint stay();\n}\n";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "main.cpp"]);
        let (v, probes) = run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap();
        assert!(v.is_err());
        let e = find_entry(&probes, "./loop.h");
        assert_eq!(e.origin, SkippedProbeOrigin::Disk);
        assert_eq!(e.outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::StatError));
    }
}

/// Nested chain of depth 3 with a cycle (`a -> b -> c -> a`) logs each file
/// once in deterministic sorted path order.
#[test]
fn nested_chain_depth_3_with_cycle() {
    let dir = ScratchDir::new("cycle_depth3");
    dir.write("a.h", "#include \"b.h\"\nint a();\n");
    dir.write("b.h", "#include \"c.h\"\nint b();\n");
    dir.write("c.h", "#include \"a.h\"\nint c();\n");
    let main_src = "#ifdef ALT\n#include \"a.h\"\n#endif\nnamespace n {\nint stay();\n}\n";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    let (v, probes) = run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
        let mf = fe.main_file.unwrap();
        (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
    })
    .unwrap()
    .into_value()
    .unwrap();
    assert!(v.is_ok(), "inert cycle should admit: {v:?}");
    assert_sorted_unique(&probes);
    let summary: Vec<(&str, SkippedProbeOrigin, SkippedProbeOutcome)> =
        probes.iter().map(|e| (e.path.as_str(), e.origin, e.outcome)).collect();
    assert_eq!(
        summary,
        vec![
            ("./a.h", SkippedProbeOrigin::Disk, SkippedProbeOutcome::Found { text_read: true }),
            ("./b.h", SkippedProbeOrigin::Disk, SkippedProbeOutcome::Found { text_read: true }),
            ("./c.h", SkippedProbeOrigin::Disk, SkippedProbeOutcome::Found { text_read: true }),
        ]
    );
}

/// Already-entered `#pragma once` header reached through a skipped include is
/// handled cleanly without error and recorded in the probe log.
#[test]
fn already_entered_child_skipped_as_noop() {
    let dir = ScratchDir::new("entered_noop");
    dir.write("common.h", "#pragma once\nint common_fn();\n");
    dir.write("a.h", "#include \"common.h\"\nint a_fn();\n");
    let main_src = "\
#include \"common.h\"
#ifdef ALT
#include \"a.h\"
#endif
namespace n {
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    let (v, probes) = run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
        let mf = fe.main_file.unwrap();
        (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
    })
    .unwrap()
    .into_value()
    .unwrap();
    assert!(v.is_ok(), "already-entered child should admit: {v:?}");
    assert_sorted_unique(&probes);
    assert_eq!(
        find_entry(&probes, "./a.h").outcome,
        SkippedProbeOutcome::Found { text_read: true }
    );
    assert_eq!(
        find_entry(&probes, "./common.h").outcome,
        SkippedProbeOutcome::Found { text_read: true }
    );
}

/// Angled platform header under `-isystem` probes with `need_text = false`
/// (`Found { text_read: false }`), and a subsequent readable probe on the same
/// path upgrades it monotonically to `Found { text_read: true }` without ever
/// downgrading back to `false`.
#[test]
fn angled_platform_header_existence_only_and_monotone_upgrade() {
    let dir = ScratchDir::new("platform_upgrade");
    dir.write("sys/plat.h", "int plat_fn();\n");
    let main_src = "\
#ifdef ALT
#include <plat.h>
#endif
namespace n {
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "-isystem", "sys", "main.cpp"]);

    run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
        let mf = fe.main_file.unwrap();
        let v = fe.placement_admissible(mf, offset);
        assert!(v.is_ok(), "A2' platform system header admits: {v:?}");
        let probes1 = fe.skipped_probes().unwrap();
        assert_sorted_unique(&probes1);
        let p1 = find_entry(&probes1, "sys/plat.h");
        assert_eq!(p1.origin, SkippedProbeOrigin::Disk);
        assert_eq!(p1.outcome, SkippedProbeOutcome::Found { text_read: false });

        // Upgrade via resolve_skipped_readable -> text_read becomes true.
        let lookup = fe.pp.record().unwrap().skipped_include_lookup().unwrap();
        assert!(matches!(
            lookup.resolve_skipped_readable(fe.sm, "plat.h", true, None),
            SkippedLookupResult::Found(_)
        ));
        let probes2 = fe.skipped_probes().unwrap();
        assert_eq!(
            find_entry(&probes2, "sys/plat.h").outcome,
            SkippedProbeOutcome::Found { text_read: true }
        );

        // Another existence-only probe must NOT downgrade text_read back to false.
        assert!(matches!(
            lookup.resolve_skipped(fe.sm, "plat.h", true, None),
            SkippedLookupResult::PlatformSystem { .. }
        ));
        let probes3 = fe.skipped_probes().unwrap();
        assert_eq!(
            find_entry(&probes3, "sys/plat.h").outcome,
            SkippedProbeOutcome::Found { text_read: true }
        );
    })
    .unwrap()
    .into_value()
    .unwrap();
}

/// Units with no skipped includes, units where no query is asked, and units
/// parsed without `pp_record` all report `Some(vec![])`.
#[test]
fn no_skipped_include_unqueried_and_no_record_return_empty_log() {
    let dir = ScratchDir::new("empty_cases");
    let plain_src = "namespace n {\nint stay();\n}\n";
    dir.write("plain.cpp", plain_src);
    let offset = u32::try_from(plain_src.find("int stay();").unwrap()).unwrap();

    // 1. No skipped includes + placement query run -> Some(vec![])
    let argv_plain = argv_cpp(&["plain.cpp"]);
    let probes = run_front_end("kiln++", &argv_plain, base_options(dir.path(), false), |fe| {
        let mf = fe.main_file.unwrap();
        assert!(fe.placement_admissible(mf, offset).is_ok());
        fe.skipped_probes()
    })
    .unwrap()
    .into_value()
    .unwrap();
    assert_eq!(probes, Some(Vec::new()));

    // 2. Unit WITH skipped include, no query asked -> Some(vec![]) (lazy, zero probes)
    dir.write("a.h", "int a();\n");
    dir.write("with_skip.cpp", "#ifdef ALT\n#include \"a.h\"\n#endif\nint x;\n");
    let argv_skip = argv_cpp(&["-UALT", "with_skip.cpp"]);
    let probes = run_front_end("kiln++", &argv_skip, base_options(dir.path(), false), |fe| {
        fe.skipped_probes()
    })
    .unwrap()
    .into_value()
    .unwrap();
    assert_eq!(probes, Some(Vec::new()));

    // 3. Unit with pp_record = false -> placement refuses NoRecord, skipped_probes() == Some([])
    let mut no_rec_opts = FrontEndOptions::default();
    no_rec_opts.working_directory = Some(dir.path().to_path_buf());
    let probes = run_front_end("kiln++", &argv_skip, no_rec_opts, |fe| {
        let mf = fe.main_file.unwrap();
        assert_eq!(fe.placement_admissible(mf, 0), Err(PlacementReason::NoRecord));
        fe.skipped_probes()
    })
    .unwrap()
    .into_value()
    .unwrap();
    assert_eq!(probes, Some(Vec::new()));
}

#[derive(Debug)]
struct UnloggedSkippedLookup;

impl SkippedIncludeLookup for UnloggedSkippedLookup {
    fn resolve_skipped(
        &self,
        _sm: &SourceManager,
        _name: &str,
        _angled: bool,
        _includer_search_name: Option<&str>,
    ) -> SkippedLookupResult {
        SkippedLookupResult::NotFound
    }
}

#[derive(Debug)]
struct UnloggedResolver;

impl IncludeResolver for UnloggedResolver {
    fn resolve(&mut self, _sm: &SourceManager, _req: &IncludeRequest) -> Option<ResolvedInclude> {
        None
    }

    fn skipped_include_lookup(&self) -> Option<Arc<dyn SkippedIncludeLookup>> {
        Some(Arc::new(UnloggedSkippedLookup))
    }
}

/// Proves:
/// 1. When `skipped_lookup == None` (`NoIncludes`), EVERY placement, neutrality,
///    and macro query answers identically regardless of disk contents at the
///    skipped include path (zero non-entered disk reads) and `pp.skipped_probes()`
///    returns `Some(vec![])`.
/// 2. When an external custom `SkippedIncludeLookup` does not implement
///    `skipped_probes()`, `pp.skipped_probes()` returns `None`.
#[test]
fn no_lookup_reads_zero_files_and_unlogged_custom_lookup_returns_none() {
    let dir = ScratchDir::new("lookup_edge");
    let main_src = "\
#ifdef ALT
#include \"a.h\"
#endif
namespace legacy {
int stay();
}
";
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();

    let run_with = |resolver: Box<dyn IncludeResolver>, main_path: &Path| {
        let sm = SourceManager::new();
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(resolver);
        let fid = sm.load_regular_file(main_path).expect("load main");
        pp.enter_main_file(fid);
        let popts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
        let target = Target::from_triple("aarch64-unknown-linux-gnu").expect("target");
        let (tu, pp) = parse_preprocessed(
            pp,
            Arc::clone(&interner),
            &engine,
            target,
            &popts,
            ConstexprLimits::default(),
        );
        let rec = pp.record().expect("record");
        let a6 = PlacementOptions::with_a6();
        let v_place = placement_admissible(&tu.ast, &sm, rec, fid, offset);
        let v_haz = placement_hazards(&tu.ast, &sm, rec, fid, offset, &a6).verdict;
        let v_neut_off = external_macro_neutrality(&tu.ast, &sm, rec, "ALT");
        let v_neut_on =
            external_macro_neutrality_with_options(&tu.ast, &sm, rec, "ALT", &a6).verdict;
        let v_status = macro_name_status(&tu.ast, &sm, rec, &["ALT", "NO_SUCH"], &a6);
        let v_paste = paste_closure(&tu.ast, &sm, rec, "ALT");
        let v_non_neut = non_neutral_external_macros(&tu.ast, &sm, rec);
        let probes = rec.skipped_probes();
        (v_place, v_haz, v_neut_off, v_neut_on, v_status, v_paste, v_non_neut, probes)
    };

    let main_path = dir.write("main.cpp", main_src);

    // Toggle a.h on disk while skipped_lookup == None (NoIncludes):
    // every query must fail closed identically without touching a.h.
    dir.write("a.h", "int external();\n");
    let r1 = run_with(Box::new(NoIncludes), &main_path);
    dir.write("a.h", "namespace extra {\n#define ALT 1\n");
    let r2 = run_with(Box::new(NoIncludes), &main_path);

    assert_eq!(r1.0, r2.0, "placement_admissible invariant without skipped_lookup");
    assert_eq!(r1.1, r2.1, "placement_hazards invariant without skipped_lookup");
    assert_eq!(r1.2, r2.2, "external_macro_neutrality invariant without skipped_lookup");
    assert_eq!(r1.3, r2.3, "external_macro_neutrality_with_options invariant");
    assert_eq!(r1.4, r2.4, "macro_name_status invariant");
    assert_eq!(r1.5, r2.5, "paste_closure invariant");
    assert_eq!(r1.6, r2.6, "non_neutral_external_macros invariant");
    assert_eq!(r1.7, Some(Vec::new()), "NoIncludes has skipped_lookup == None -> Some([])");
    assert_eq!(r2.7, Some(Vec::new()));

    // Custom unlogged SkippedIncludeLookup -> None (never claims empty).
    let r_unlogged = run_with(Box::new(UnloggedResolver), &main_path);
    assert_eq!(r_unlogged.7, None, "unlogged custom lookup must return None");
}

/// Repeated queries, different query orders, and two independent runs all
/// produce an identical, deduplicated, byte-sorted probe log.
#[test]
fn repeated_queries_different_orders_and_independent_runs_are_deterministic() {
    let dir = ScratchDir::new("deterministic");
    dir.write("z.h", "#include \"a.h\"\nint z();\n");
    dir.write("a.h", "int a();\n");
    let main_src = "\
#ifdef ALT
#include \"z.h\"
#endif
namespace n {
int move();
int stay();
}
";
    dir.write("main.cpp", main_src);
    let stay_off = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let move_off = u32::try_from(main_src.find("int move();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    let run_order = |reverse: bool| {
        run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            let a6 = PlacementOptions::with_a6();
            if reverse {
                let _ = fe.paste_closure("ALT");
                let _ = fe.macro_name_status(&["ALT"], &a6);
                let _ = fe.external_macro_neutrality_with_options("ALT", &a6);
                let _ = fe.placement_hazards(mf, move_off, &a6);
                let _ = fe.placement_admissible(mf, stay_off);
            } else {
                let _ = fe.placement_admissible(mf, stay_off);
                let _ = fe.placement_admissible(mf, stay_off); // repeat
                let _ = fe.placement_hazards(mf, move_off, &a6);
                let _ = fe.external_macro_neutrality_with_options("ALT", &a6);
                let _ = fe.macro_name_status(&["ALT"], &a6);
                let _ = fe.paste_closure("ALT");
            }
            fe.skipped_probes().unwrap()
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let p1 = run_order(false);
    let p2 = run_order(true);
    let p3 = run_order(false);
    assert_sorted_unique(&p1);
    assert_eq!(p1, p2, "different query orders produce identical sorted log");
    assert_eq!(p1, p3, "independent runs produce identical sorted log");
    assert_eq!(p1.len(), 2);
    assert_eq!(p1[0].path, "./a.h");
    assert_eq!(p1[1].path, "./z.h");
}

/// Active `Overlay` marks created and replaced headers with
/// `SkippedProbeOrigin::Overlay` while plain disk headers remain `Disk`.
#[test]
fn overlay_created_and_replaced_entries_tagged_overlay() {
    let dir = ScratchDir::new("overlay_origin");
    let main_src = "\
#ifdef ALT
#include \"ov_created.h\"
#endif
namespace n {
int stay();
}
";
    dir.write("main.cpp", main_src);
    let replaced_path = dir.write("ov_replaced.h", "namespace disk_broken {\n");
    dir.write("plain_disk.h", "int disk_ok();\n");
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();

    let mut overlay = Overlay::new();
    overlay
        .create(
            &dir.path().join("ov_created.h"),
            Arc::from(b"#include \"ov_replaced.h\"\n".as_slice()),
        )
        .expect("create overlay file");
    overlay
        .replace(&replaced_path, Arc::from(b"#include \"plain_disk.h\"\nint ov_ok();\n".as_slice()))
        .expect("replace overlay file");

    let mut opts = base_options(dir.path(), false);
    opts.overlay = Some(Arc::new(overlay));
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    let (v, probes) = run_front_end("kiln++", &argv, opts, |fe| {
        let mf = fe.main_file.unwrap();
        (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
    })
    .unwrap()
    .into_value()
    .unwrap();
    assert!(v.is_ok(), "overlay replaced broken disk file with inert header: {v:?}");
    assert_sorted_unique(&probes);

    let c = find_entry(&probes, "./ov_created.h");
    assert_eq!(c.origin, SkippedProbeOrigin::Overlay);
    assert_eq!(c.outcome, SkippedProbeOutcome::Found { text_read: true });

    let r = find_entry(&probes, "./ov_replaced.h");
    assert_eq!(r.origin, SkippedProbeOrigin::Overlay);
    assert_eq!(r.outcome, SkippedProbeOutcome::Found { text_read: true });

    let d = find_entry(&probes, "./plain_disk.h");
    assert_eq!(d.origin, SkippedProbeOrigin::Disk);
    assert_eq!(d.outcome, SkippedProbeOutcome::Found { text_read: true });
}

/// Under an active `Overlay`, `OverlaySkippedFs::probe_file` (WP-5477):
/// 1. fails closed as `Opaque(StatError)` on non-NotFound stat errors (such as
///    an `ELOOP` symlink loop), matching `RealSkippedFs` without altering
///    `Overlay::resolve` during live parsing; and
/// 2. reports an overlay-removed disk file as `Missing` with
///    `SkippedProbeOrigin::Overlay` while search continues to a later dir.
#[test]
fn overlay_stat_error_is_opaque_and_removed_file_has_overlay_origin() {
    // 1. Overlay-removed file earlier on search path -> Missing with Overlay origin
    {
        let dir = ScratchDir::new("overlay_removed");
        let early = dir.write("early/dep.h", "namespace disk_broken {\n");
        dir.write("late/dep.h", "int late_ok();\n");
        let main_src = "\
#ifdef ALT
#include <dep.h>
#endif
namespace n {
int stay();
}
";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();

        let mut overlay = Overlay::new();
        overlay.remove(&early).expect("remove early/dep.h in overlay");
        let mut opts = base_options(dir.path(), false);
        opts.overlay = Some(Arc::new(overlay));
        let argv = argv_cpp(&["-UALT", "-I", "early", "-I", "late", "main.cpp"]);

        let (v, probes) = run_front_end("kiln++", &argv, opts, |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap();
        assert!(v.is_ok(), "overlay-removed broken file skipped to inert late/dep.h: {v:?}");
        assert_sorted_unique(&probes);

        let e_early = find_entry(&probes, "early/dep.h");
        assert_eq!(e_early.origin, SkippedProbeOrigin::Overlay);
        assert_eq!(e_early.outcome, SkippedProbeOutcome::Missing);

        let e_late = find_entry(&probes, "late/dep.h");
        assert_eq!(e_late.origin, SkippedProbeOrigin::Disk);
        assert_eq!(e_late.outcome, SkippedProbeOutcome::Found { text_read: true });
    }

    // 2. Non-NotFound stat error (ELOOP symlink loop) under active Overlay -> Opaque(StatError)
    #[cfg(unix)]
    {
        let dir = ScratchDir::new("overlay_eloop");
        std::os::unix::fs::symlink("loop.h", dir.path().join("loop.h")).expect("create loop");
        let main_src = "\
#ifdef ALT
#include \"loop.h\"
#endif
namespace n {
int stay();
}
";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();

        let mut overlay = Overlay::new();
        overlay
            .create(&dir.path().join("unrelated_overlay.h"), Arc::from(b"int u;\n".as_slice()))
            .expect("activate overlay");
        let mut opts = base_options(dir.path(), false);
        opts.overlay = Some(Arc::new(overlay));
        let argv = argv_cpp(&["-UALT", "main.cpp"]);

        let (v, probes) = run_front_end("kiln++", &argv, opts, |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap();
        assert!(v.is_err(), "ELOOP under active Overlay must fail closed: {v:?}");
        assert_sorted_unique(&probes);
        let e = find_entry(&probes, "./loop.h");
        assert_eq!(e.origin, SkippedProbeOrigin::Disk);
        assert_eq!(e.outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::StatError));
    }
}

/// PCH snapshot consumer gets a fresh consumer probe log that records skipped
/// includes probed on the consumer unit (including skipped includes in carried
/// prefix headers).
#[test]
fn pch_snapshot_consumer_logs_skipped_probes() {
    let dir = ScratchDir::new("pch_consumer");
    let wd = WorkDir::at(dir.path()).expect("work dir");
    dir.write("prefix.h", "#ifdef PRE_ALT\n#include \"p.h\"\n#endif\nint from_prefix();\n");
    dir.write("p.h", "int inert_p();\n");
    dir.write("a.h", "#include \"b.h\"\n");
    dir.write("b.h", "int inert_b();\n");
    let main_src = "\
#ifdef ALT
#include \"a.h\"
#endif
namespace n {
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();

    // Producer builds snapshot with PpRecord carried.
    let sm1 = SourceManager::new();
    sm1.set_work_dir(wd.clone());
    let interner1 = Arc::new(Interner::new());
    let engine1 = DiagEngine::new(&sm1, &DiagOptions::default(), MemorySink::new());
    let mut po1 = PpOptions::new(Std::Cxx20);
    po1.pp_record = true;
    po1.pp_record_scope = PpRecordScope::Full;
    let mut pp1 = Preprocessor::new(&sm1, &engine1, &interner1, po1);
    pp1.set_include_resolver(Box::new(HeaderSearch::new(
        RealFs::in_dir(wd.clone()),
        SearchList::default(),
    )));
    let pre_f = sm1.load_regular_file(Path::new("prefix.h")).expect("load prefix");
    pp1.enter_main_file(pre_f);
    while !pp1.next().is_eof() {}
    pp1.end_main_file().expect("end prefix");

    let mut w = kiln_snap::Writer::new();
    w.put(&sm1);
    w.put(&interner1);
    pp1.snap_put(&mut w).expect("snap_put");
    pp1.snap_put_record(&mut w);
    let bytes = w.into_bytes();

    // Consumer restores snapshot with its own fresh HeaderSearch.
    let mut r = kiln_snap::Reader::new(&bytes);
    let sm2: SourceManager = r.get().expect("sm2");
    sm2.set_work_dir(wd.clone());
    let interner2: Arc<Interner> = r.get().expect("interner2");
    let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
    let mut po2 = PpOptions::new(Std::Cxx20);
    po2.pp_record = true;
    po2.pp_record_scope = PpRecordScope::Full;
    let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, po2);
    pp2.set_include_resolver(Box::new(HeaderSearch::new(
        RealFs::in_dir(wd),
        SearchList::default(),
    )));
    pp2.snap_restore(&mut r).expect("snap_restore");
    assert_eq!(pp2.snap_restore_record(&mut r).expect("restore record"), RecordCarry::Restored);
    r.finish().expect("finish reader");

    assert_eq!(
        pp2.record().unwrap().skipped_probes(),
        Some(Vec::new()),
        "restored consumer starts with a fresh empty probe log"
    );

    let main_f = sm2.load_regular_file(Path::new("main.cpp")).expect("load main");
    pp2.enter_next_main_file(main_f).expect("enter main");
    let popts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
    let target = Target::from_triple("aarch64-unknown-linux-gnu").expect("target");
    let (tu, pp2) = parse_preprocessed(
        pp2,
        Arc::clone(&interner2),
        &engine2,
        target,
        &popts,
        ConstexprLimits::default(),
    );
    let rec = pp2.record().expect("consumer record");
    let v = placement_admissible(&tu.ast, &sm2, rec, main_f, offset);
    assert!(v.is_ok(), "PCH consumer with inert skipped chain should admit: {v:?}");
    let probes = rec.skipped_probes().expect("consumer probes");
    assert_sorted_unique(&probes);
    assert_eq!(
        find_entry(&probes, "./a.h").outcome,
        SkippedProbeOutcome::Found { text_read: true }
    );
    assert_eq!(
        find_entry(&probes, "./b.h").outcome,
        SkippedProbeOutcome::Found { text_read: true }
    );
    assert_eq!(
        find_entry(&probes, "./p.h").outcome,
        SkippedProbeOutcome::Found { text_read: true }
    );
}

/// C++20 module consumer records consumer-side skipped probes before
/// `has_bmi_image` refuses step 7.
#[test]
fn cxx20_module_consumer_logs_skipped_probes() {
    let dir = ScratchDir::new("bmi_consumer");
    dir.write("m.cppm", "export module M;\nexport int from_mod();\n");
    dir.write("a.h", "#include \"b.h\"\n");
    dir.write("b.h", "int inert_b();\n");
    let main_src = "\
import M;
#ifdef ALT
#include \"a.h\"
#endif
namespace n {
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();

    run_driver_ok(
        dir.path(),
        &["-std=c++20", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "M.pcm"],
    );

    let argv = argv_cpp(&["-UALT", "-fkiln-bmi-image", "-fmodule-file=M=M.pcm", "main.cpp"]);
    let (v, has_images, probes) =
        run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            let has_images = !fe.pp.record().unwrap().images().is_empty();
            (fe.placement_admissible(mf, offset), has_images, fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap();
    assert!(has_images, "BMI image must be imported");
    assert_eq!(v, Err(PlacementReason::UnknownText), "BMI import refuses step 7");
    assert_sorted_unique(&probes);
    assert_eq!(
        find_entry(&probes, "./a.h").outcome,
        SkippedProbeOutcome::Found { text_read: true }
    );
    assert_eq!(
        find_entry(&probes, "./b.h").outcome,
        SkippedProbeOutcome::Found { text_read: true }
    );
}

/// Completeness invariant: mutating or creating files at paths NOT in
/// `skipped_probes()` (files later on the search path after the first hit,
/// sibling files in searched directories, unrelated files in cwd) must NEVER
/// change any queried answer, while mutating logged paths explains every flip.
#[test]
fn invariant_unlogged_paths_never_flip_any_answer() {
    let dir = ScratchDir::new("invariant");
    dir.mkdir("d1");
    dir.write("d2/h.h", "int ok();\n");
    dir.write("d3/h.h", "int shadowed_initial();\n");
    let main_src = "\
#ifdef ALT
#include <h.h>
#endif
namespace legacy {
int move();
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "-I", "d1", "-I", "d2", "-I", "d3", "main.cpp"]);

    let run_all = || {
        run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            let a6 = PlacementOptions::with_a6();
            let v_place = fe.placement_admissible(mf, offset);
            let v_haz = fe.placement_hazards(mf, offset, &a6).verdict;
            let v_neut = fe.external_macro_neutrality_with_options("ALT", &a6).verdict;
            let v_status = fe.macro_name_status(&["ALT", "EVIL"], &a6);
            let v_paste = fe.paste_closure("ALT");
            let probes = fe.skipped_probes().unwrap();
            (v_place, v_haz, v_neut, v_status, v_paste, probes)
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let baseline = run_all();
    assert!(baseline.0.is_ok());
    let log = &baseline.5;
    assert_sorted_unique(log);
    assert_eq!(find_entry(log, "d1/h.h").outcome, SkippedProbeOutcome::Missing);
    assert_eq!(find_entry(log, "d2/h.h").outcome, SkippedProbeOutcome::Found { text_read: true });
    assert!(!log.iter().any(|e| e.path == "d3/h.h"), "d3/h.h after first hit is not logged");
    assert!(!log.iter().any(|e| e.path.contains("unused")), "unused siblings not logged");

    // Mutate and create hostile files at paths NOT in the log.
    dir.write("d3/h.h", "namespace evil {\n#define EVIL 1\n#define ALT 1\n");
    dir.write("d2/unused.h", "namespace evil {\n#define EVIL 1\n");
    dir.write("d1/unrelated.h", "namespace evil {\n");
    dir.write("other.h", "namespace evil {\n");

    let after_unlogged = run_all();
    assert_eq!(baseline.0, after_unlogged.0, "placement_admissible unchanged by unlogged files");
    assert_eq!(baseline.1, after_unlogged.1, "placement_hazards unchanged by unlogged files");
    assert_eq!(baseline.2, after_unlogged.2, "neutrality unchanged by unlogged files");
    assert_eq!(baseline.3, after_unlogged.3, "macro_name_status unchanged by unlogged files");
    assert_eq!(baseline.4, after_unlogged.4, "paste_closure unchanged by unlogged files");
    assert_eq!(baseline.5, after_unlogged.5, "probe log unchanged by unlogged files");

    // Mutating a logged Found path (d2/h.h) flips placement -> explained by log.
    dir.write("d2/h.h", "namespace flip_found {\n");
    let after_found = run_all();
    assert!(after_found.0.is_err(), "changing logged Found path flips placement");

    // Restore d2/h.h and materialize a logged Missing path (d1/h.h) -> flips placement.
    dir.write("d2/h.h", "int ok();\n");
    dir.write("d1/h.h", "namespace flip_missing {\n");
    let after_missing = run_all();
    assert!(after_missing.0.is_err(), "creating logged Missing path flips placement");
}

/// Cost measurement sanity check (run with `--nocapture` to inspect timings).
#[test]
fn probe_log_cost_overhead_report() {
    let dir = ScratchDir::new("cost");
    for i in 0..8 {
        let next = if i + 1 < 8 { format!("#include \"h{}.h\"\n", i + 1) } else { String::new() };
        dir.write(&format!("h{i}.h"), format!("{next}int f{i}();\n"));
    }
    let main_src = "#ifdef ALT\n#include \"h0.h\"\n#endif\nnamespace n {\nint stay();\n}\n";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
        let mf = fe.main_file.unwrap();
        let t0 = Instant::now();
        let unqueried = fe.skipped_probes().unwrap();
        let unqueried_ns = t0.elapsed().as_nanos();
        assert!(unqueried.is_empty());

        let t1 = Instant::now();
        assert!(fe.placement_admissible(mf, offset).is_ok());
        let query_us = t1.elapsed().as_micros();

        let t2 = Instant::now();
        let queried = fe.skipped_probes().unwrap();
        let snap_ns = t2.elapsed().as_nanos();
        assert_eq!(queried.len(), 8);
        println!(
            "WP-5477 cost: sizeof(SkippedProbeEntry)={}B, unqueried_snapshot={}ns, \
             8-header placement_admissible={}us, queried_snapshot={}ns (entries={})",
            size_of::<SkippedProbeEntry>(),
            unqueried_ns,
            query_us,
            snap_ns,
            queried.len()
        );
    })
    .unwrap()
    .into_value()
    .unwrap();
}
