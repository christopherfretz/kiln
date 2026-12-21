//! Post-parse skipped-header probe log tests (WP-5477).
//!
//! Covers the cumulative, self-contained per-unit log of non-entered files and
//! dropped search directories probed during placement, neutrality, and
//! macro-status queries (`FrontEnd::skipped_probes`,
//! `PpRecord::skipped_probes`, `SkippedIncludeLookup::skipped_probes`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{
    Io, PlacementOptions, PlacementReason, SharedWriter, SkippedDroppedDirReason,
    SkippedOpaqueReason, SkippedProbeEntry, SkippedProbeOrigin, SkippedProbeOutcome,
    external_macro_neutrality, external_macro_neutrality_with_options, macro_name_status,
    non_neutral_external_macros, paste_closure, placement_admissible, placement_hazards, run_as,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed};
use kiln_pp::{
    DirGroup, HeaderSearch, IncludeRequest, IncludeResolver, MemoryFs, NoIncludes, PpOptions,
    PpRecordScope, Preprocessor, RealFs, RecordCarry, ResolvedInclude, SearchDirSpec, SearchList,
    SkippedIncludeLookup, SkippedLookupResult,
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

fn no_lookups_options(dir: &Path) -> FrontEndOptions {
    let mut opts = base_options(dir, false);
    opts.record_lookups = false;
    opts
}

fn argv_cpp(extra: &[&str]) -> Vec<String> {
    let mut args = vec!["-fsyntax-only".to_owned(), TARGET.to_owned(), "-std=c++20".to_owned()];
    args.extend(extra.iter().map(|s| (*s).to_owned()));
    args
}

fn canon_str(p: &Path) -> String {
    std::fs::canonicalize(p).expect("canonicalize test path").to_string_lossy().into_owned()
}

fn assert_sorted_unique(entries: &[SkippedProbeEntry]) {
    for w in entries.windows(2) {
        assert!(
            w[0] < w[1],
            "probe log must be strictly sorted and deduplicated by (path, origin, outcome): {:?} >= {:?}",
            w[0],
            w[1]
        );
    }
}

fn entries_for_path<'a>(
    entries: &'a [SkippedProbeEntry],
    path: &str,
) -> Vec<&'a SkippedProbeEntry> {
    entries.iter().filter(|e| e.path == path).collect()
}

fn find_entry<'a>(entries: &'a [SkippedProbeEntry], path: &str) -> &'a SkippedProbeEntry {
    entries
        .iter()
        .find(|e| e.path == path)
        .unwrap_or_else(|| panic!("expected probe entry for `{path}`, got {entries:#?}"))
}

fn assert_found(
    entry: &SkippedProbeEntry,
    expected_origin: SkippedProbeOrigin,
    expected_text_read: bool,
    expected_identity: &str,
) {
    assert_eq!(entry.origin, expected_origin, "origin mismatch for {}", entry.path);
    assert_eq!(
        entry.outcome,
        SkippedProbeOutcome::Found {
            text_read: expected_text_read,
            identity: expected_identity.to_owned(),
        },
        "outcome mismatch for {}",
        entry.path
    );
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

/// Writes case-variant siblings of logged file paths when non-colliding.
fn write_case_variant_unlogged_files(
    dir: &ScratchDir,
    baseline_probes: &[SkippedProbeEntry],
    logged_paths: &HashSet<&str>,
    hostile: &[u8],
    created_files: &mut Vec<PathBuf>,
) {
    for entry in baseline_probes {
        if matches!(entry.outcome, SkippedProbeOutcome::DroppedSearchDir(_)) {
            continue;
        }
        let stripped = entry.path.strip_prefix("./").unwrap_or(&entry.path);
        if stripped.starts_with('/') {
            continue;
        }
        let p = Path::new(stripped);
        let Some(fname) = p.file_name().and_then(|s| s.to_str()) else { continue };
        let upper = fname.to_ascii_uppercase();
        if upper == fname {
            continue;
        }
        let variant_rel = match p.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                format!("{}/{upper}", parent.to_string_lossy())
            }
            _ => upper,
        };
        let variant_abs = dir.path().join(&variant_rel);
        let parent_ok = variant_abs.parent().is_some_and(Path::is_dir);
        if parent_ok
            && !variant_abs.exists()
            && variant_abs.symlink_metadata().is_err()
            && !logged_paths.contains(variant_rel.as_str())
            && !logged_paths.contains(format!("./{variant_rel}").as_str())
        {
            std::fs::write(&variant_abs, hostile).expect("write case-variant unlogged file");
            created_files.push(variant_abs);
        }
    }
}

/// Shared completeness invariant helper (WP-5477): mutates and creates hostile
/// files, directories, symlinks, and case variants strictly outside the logged
/// probe entries, re-runs `run_queries`, and asserts that EVERY queried answer
/// AND `skipped_probes()` itself are identical. Restores the scratch directory
/// afterward so callers may continue with flip assertions.
fn assert_unlogged_mutations_keep_answers<A: std::fmt::Debug + PartialEq>(
    dir: &ScratchDir,
    baseline_answers: &A,
    baseline_probes: &[SkippedProbeEntry],
    extra_unlogged_files: &[&str],
    run_queries: impl Fn() -> (A, Vec<SkippedProbeEntry>),
) {
    let logged_paths: HashSet<&str> = baseline_probes.iter().map(|e| e.path.as_str()).collect();
    let mut created_files: Vec<PathBuf> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let mut overwritten_files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let hostile = b"namespace unlogged_evil {\n#define ALT 1\n#define EVIL 1\n";

    let mut write_unlogged = |rel: &str| {
        assert!(
            !logged_paths.contains(rel) && !logged_paths.contains(format!("./{rel}").as_str()),
            "test bug: unlogged candidate `{rel}` is actually logged: {baseline_probes:#?}"
        );
        let p = dir.path().join(rel);
        if p.exists() {
            let prev = std::fs::read(&p).expect("read prior unlogged file");
            overwritten_files.push((p.clone(), prev));
        } else {
            if let Some(parent) = p.parent()
                && !parent.exists()
            {
                let mut top = parent.to_path_buf();
                while let Some(up) = top.parent() {
                    if up.exists() {
                        break;
                    }
                    top = up.to_path_buf();
                }
                std::fs::create_dir_all(parent).expect("create unlogged parent dir");
                created_dirs.push(top);
            }
            created_files.push(p.clone());
        }
        std::fs::write(&p, hostile).expect("write hostile unlogged file");
    };

    // 1. Sibling hostile header in cwd + new directories outside logged dropped dirs.
    for rel in [
        "unlogged_sibling.h",
        "unlogged_dir_a/dep.h",
        "unlogged_dir_a/a.h",
        "unlogged_dir_a/b.h",
        "unlogged_dir_b/dep.h",
    ] {
        write_unlogged(rel);
    }
    // 2. Caller-provided unlogged candidates (shadowed search dirs, siblings, etc.).
    for &rel in extra_unlogged_files {
        write_unlogged(rel);
    }
    // 3. Case-variant sibling of each logged file path when non-colliding.
    write_case_variant_unlogged_files(
        dir,
        baseline_probes,
        &logged_paths,
        hostile,
        &mut created_files,
    );

    // 4. Symlink swap of an unlogged path component.
    #[cfg(unix)]
    let unlogged_link = {
        let link = dir.path().join("unlogged_link");
        std::os::unix::fs::symlink(dir.path().join("unlogged_dir_a"), &link)
            .expect("create unlogged symlink");
        std::fs::remove_file(&link).expect("swap unlogged symlink");
        std::os::unix::fs::symlink(dir.path().join("unlogged_dir_b"), &link)
            .expect("repoint unlogged symlink");
        link
    };

    let (after_answers, after_probes) = run_queries();
    assert_eq!(
        baseline_answers, &after_answers,
        "unlogged filesystem mutations must NEVER change any queried answer"
    );
    assert_eq!(
        baseline_probes,
        after_probes.as_slice(),
        "unlogged filesystem mutations must NEVER change skipped_probes()"
    );

    // Restore scratch dir to pre-helper state.
    #[cfg(unix)]
    let _ = std::fs::remove_file(&unlogged_link);
    for (p, prev) in overwritten_files {
        std::fs::write(&p, prev).expect("restore overwritten unlogged file");
    }
    for p in created_files {
        let _ = std::fs::remove_file(&p);
    }
    for d in created_dirs.into_iter().rev() {
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// Reproduction (WP-5477, reduced from real code): toggling `b.h` reached
/// through `#ifdef ALT` -> `#include "a.h"` -> `#include "b.h"` flips
/// `placement_admissible` at `int stay();` from `Ok` to
/// `Err(ConditionalArmChangesScope)` while the unit's entered-file list,
/// `consulted`, and `lookups` remain identical; `skipped_probes()` captures
/// both `./a.h` and `./b.h` as `Found { text_read: true, identity }`,
/// explaining the flip.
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
    let a_path = dir.write("a.h", "#include \"b.h\"\n");
    let offset = u32::try_from(main_src.find("int stay();").expect("stay offset")).unwrap();
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    for resolve_skipped in [false, true] {
        let mut runs = Vec::new();
        for b_src in ["int external();\n", "namespace extra {\n"] {
            let b_path = dir.write("b.h", b_src);
            let run_once = || {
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
                .expect("front end run")
                .into_value()
                .expect("complete unit")
            };
            let run = run_once();
            assert_unlogged_mutations_keep_answers(&dir, &run.0, &run.4, &[], || {
                let r = run_once();
                (r.0, r.4)
            });
            let a = find_entry(&run.4, "./a.h");
            assert_found(a, SkippedProbeOrigin::Disk, true, &canon_str(&a_path));
            let b = find_entry(&run.4, "./b.h");
            assert_found(b, SkippedProbeOrigin::Disk, true, &canon_str(&b_path));
            runs.push(run);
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
        }
    }
}

/// Symlink-cycle repro and equal-bytes symlink retarget (WP-5477):
/// 1. When `a.h` includes `"sub/a.h"` and `sub -> .`, `./a.h` and `./sub/a.h`
///    resolve to the same canonical `identity` and placement admits. Replacing
///    `sub` with a real directory holding a byte-identical `sub/a.h` plus a
///    hostile `sub/sub/a.h` flips placement to `Err`, and `./sub/a.h`'s logged
///    `identity` changes (explaining the flip even though `sub/a.h`'s bytes
///    did not change).
/// 2. Retargeting a symlink to a different file with identical bytes changes
///    its logged `Found.identity`.
#[cfg(unix)]
#[test]
fn symlink_cycle_identity_explains_flip_and_retarget_equal_bytes() {
    // 1. Symlink-cycle repro
    {
        let dir = ScratchDir::new("symlink_cycle");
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
        let a_path = dir.write("a.h", "#include \"sub/a.h\"\n");
        std::os::unix::fs::symlink(".", dir.path().join("sub")).expect("symlink sub -> .");
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "main.cpp"]);

        let run_once = || {
            run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
                let mf = fe.main_file.unwrap();
                let v = fe.placement_admissible(mf, offset);
                (v, fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };

        let (v1, p1) = run_once();
        assert!(v1.is_ok(), "symlink cycle a.h -> sub/a.h -> a.h should admit: {v1:?}");
        assert_sorted_unique(&p1);
        let a_canon = canon_str(&a_path);
        assert_found(find_entry(&p1, "./a.h"), SkippedProbeOrigin::Disk, true, &a_canon);
        assert_found(find_entry(&p1, "./sub/a.h"), SkippedProbeOrigin::Disk, true, &a_canon);
        assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &[], run_once);

        // Replace `sub` symlink with a real directory holding byte-identical
        // `sub/a.h` and hostile `sub/sub/a.h`.
        std::fs::remove_file(dir.path().join("sub")).expect("remove sub symlink");
        let sub_a_path = dir.write("sub/a.h", "#include \"sub/a.h\"\n");
        dir.write("sub/sub/a.h", "namespace hijack {\n");

        let (v2, p2) = run_once();
        assert!(
            matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })),
            "real dir sub with hostile sub/sub/a.h must flip placement: {v2:?}"
        );
        assert_sorted_unique(&p2);
        let sub_a_canon = canon_str(&sub_a_path);
        assert_ne!(a_canon, sub_a_canon, "resolved identity must differ between a.h and sub/a.h");
        assert_found(find_entry(&p2, "./a.h"), SkippedProbeOrigin::Disk, true, &a_canon);
        assert_found(find_entry(&p2, "./sub/a.h"), SkippedProbeOrigin::Disk, true, &sub_a_canon);
        assert_ne!(
            find_entry(&p1, "./sub/a.h").outcome,
            find_entry(&p2, "./sub/a.h").outcome,
            "flip is explained by ./sub/a.h resolved identity change even with identical bytes"
        );
        assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &[], run_once);
    }

    // 2. Symlink retarget to a different file with equal bytes -> identity changes
    {
        let dir = ScratchDir::new("symlink_retarget");
        let main_src = "#ifdef ALT\n#include \"link.h\"\n#endif\nnamespace n {\nint stay();\n}\n";
        dir.write("main.cpp", main_src);
        let v1_path = dir.write("v1.h", "int ok();\n");
        let v2_path = dir.write("v2.h", "int ok();\n");
        let link = dir.path().join("link.h");
        std::os::unix::fs::symlink("v1.h", &link).expect("symlink link.h -> v1.h");
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "main.cpp"]);

        let run_once = || {
            run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };

        let (r1, p1) = run_once();
        assert!(r1.is_ok());
        assert_found(
            find_entry(&p1, "./link.h"),
            SkippedProbeOrigin::Disk,
            true,
            &canon_str(&v1_path),
        );
        assert_unlogged_mutations_keep_answers(&dir, &r1, &p1, &[], run_once);

        std::fs::remove_file(&link).expect("remove link.h");
        std::os::unix::fs::symlink("v2.h", &link).expect("symlink link.h -> v2.h");
        let (r2, p2) = run_once();
        assert!(r2.is_ok());
        assert_found(
            find_entry(&p2, "./link.h"),
            SkippedProbeOrigin::Disk,
            true,
            &canon_str(&v2_path),
        );
        assert_ne!(
            find_entry(&p1, "./link.h").outcome,
            find_entry(&p2, "./link.h").outcome,
            "retargeting symlink to equal-bytes file must change logged identity"
        );
        assert_unlogged_mutations_keep_answers(&dir, &r2, &p2, &[], run_once);
    }
}

/// Self-contained nonexistent `-I early` search directory with
/// `record_lookups: false`: logged as `DroppedSearchDir(Nonexistent)`;
/// creating `early/dep.h` flips placement and invalidates the logged entry.
#[test]
fn dropped_nonexistent_search_dir_self_contained_without_record_lookups() {
    let dir = ScratchDir::new("dropped_nonexistent");
    let late_dep = dir.write("late/dep.h", "int ok();\n");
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
    let argv = argv_cpp(&["-UALT", "-I", "early", "-I", "late", "-I", "after_missing", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            assert!(fe.lookups.is_none(), "record_lookups must be false");
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v1, p1) = run_once();
    assert!(v1.is_ok(), "late/dep.h is inert: {v1:?}");
    assert_sorted_unique(&p1);
    let early_e = find_entry(&p1, "early");
    assert_eq!(early_e.origin, SkippedProbeOrigin::Disk);
    assert_eq!(
        early_e.outcome,
        SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Nonexistent)
    );
    assert_found(
        find_entry(&p1, "late/dep.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&late_dep),
    );
    assert!(
        !p1.iter().any(|e| e.path == "after_missing"),
        "dropped dir after the first hit is not searched or logged"
    );
    assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &["after_missing/dep.h"], run_once);

    let early_dep = dir.write("early/dep.h", "namespace hijack {\n");
    let (v2, p2) = run_once();
    assert!(
        matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "materializing dropped -I early must flip placement: {v2:?}"
    );
    assert_found(
        find_entry(&p2, "early/dep.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&early_dep),
    );
    assert!(!p2.iter().any(|e| e.path == "early"), "early is no longer dropped once materialized");
    assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &["late/dep.h"], run_once);
}

/// Self-contained regular file at `-I early` with `record_lookups: false`:
/// logged as `DroppedSearchDir(NotADirectory)`; replacing it with a directory
/// holding `early/dep.h` flips placement and invalidates the logged entry.
#[test]
fn dropped_not_a_directory_search_dir_self_contained_without_record_lookups() {
    let dir = ScratchDir::new("dropped_not_a_dir");
    dir.write("early", "not a directory\n");
    let late_dep = dir.write("late/dep.h", "int ok();\n");
    let main_src = "#ifdef ALT\n#include <dep.h>\n#endif\nnamespace n {\nint stay();\n}\n";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "-I", "early", "-I", "late", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            assert!(fe.lookups.is_none());
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v1, p1) = run_once();
    assert!(v1.is_ok());
    assert_sorted_unique(&p1);
    let early_e = find_entry(&p1, "early");
    assert_eq!(early_e.origin, SkippedProbeOrigin::Disk);
    assert_eq!(
        early_e.outcome,
        SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::NotADirectory)
    );
    assert_found(
        find_entry(&p1, "late/dep.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&late_dep),
    );
    assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &[], run_once);

    std::fs::remove_file(dir.path().join("early")).expect("remove regular file early");
    dir.write("early/dep.h", "namespace hijack {\n");
    let (v2, p2) = run_once();
    assert!(matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })));
    assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &["late/dep.h"], run_once);
}

/// Self-contained duplicate user search directory `-I d1 -I d2 -I d3` with
/// `record_lookups: false`: `d2` is logged as
/// `DroppedSearchDir(Duplicate { kept: "d1", canonical })`; replacing `d2`
/// with a real dir OR repointing `d1` away from `real` flips placement and
/// invalidates the logged `d2` entry.
#[cfg(unix)]
#[test]
fn duplicate_user_search_dir_self_contained_without_record_lookups() {
    let dir = ScratchDir::new("dup_user_dir");
    let real = dir.mkdir("real");
    let empty = dir.mkdir("empty");
    std::os::unix::fs::symlink(&real, dir.path().join("d1")).expect("d1 -> real");
    std::os::unix::fs::symlink(&real, dir.path().join("d2")).expect("d2 -> real");
    let d3_dep = dir.write("d3/dep.h", "int ok();\n");
    let main_src = "#ifdef ALT\n#include <dep.h>\n#endif\nnamespace n {\nint stay();\n}\n";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "-I", "d1", "-I", "d2", "-I", "d3", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            assert!(fe.lookups.is_none());
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v1, p1) = run_once();
    assert!(v1.is_ok(), "d3/dep.h is inert: {v1:?}");
    assert_sorted_unique(&p1);
    let real_canon = canon_str(&real);
    assert_eq!(find_entry(&p1, "d1/dep.h").outcome, SkippedProbeOutcome::Missing);
    assert_eq!(
        find_entry(&p1, "d2").outcome,
        SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Duplicate {
            kept: "d1".to_owned(),
            canonical: real_canon,
        })
    );
    assert_found(find_entry(&p1, "d3/dep.h"), SkippedProbeOrigin::Disk, true, &canon_str(&d3_dep));
    assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &[], run_once);

    // Direction A: replace `d2` symlink with a real dir containing `d2/dep.h`.
    std::fs::remove_file(dir.path().join("d2")).expect("remove d2 symlink");
    dir.write("d2/dep.h", "namespace hijack_d2 {\n");
    let (v2, p2) = run_once();
    assert!(
        matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "replacing duplicate d2 with real dir must flip placement: {v2:?}"
    );
    assert!(!p2.iter().any(|e| e.path == "d2"), "d2 is no longer dropped");
    assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &["d3/dep.h"], run_once);

    // Direction B: restore `d2 -> real`, repoint `d1 -> empty`, and add `real/dep.h`.
    std::fs::remove_dir_all(dir.path().join("d2")).expect("remove d2 dir");
    std::os::unix::fs::symlink(&real, dir.path().join("d2")).expect("restore d2 -> real");
    std::fs::remove_file(dir.path().join("d1")).expect("remove d1 symlink");
    std::os::unix::fs::symlink(&empty, dir.path().join("d1")).expect("repoint d1 -> empty");
    dir.write("real/dep.h", "namespace hijack_repoint_d1 {\n");
    let (v3, p3) = run_once();
    assert!(
        matches!(v3, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "repointing kept d1 away from real must flip placement via d2: {v3:?}"
    );
    assert_eq!(find_entry(&p3, "d1/dep.h").outcome, SkippedProbeOutcome::Missing);
    assert!(!p3.iter().any(|e| e.path == "d2"), "d2 is no longer a duplicate of d1");
    assert_unlogged_mutations_keep_answers(&dir, &v3, &p3, &["d3/dep.h"], run_once);
}

/// Self-contained `DuplicatesSystem` `-I u -isystem s` (`u -> s`) with
/// `record_lookups: false`: `u` is logged as
/// `DroppedSearchDir(Duplicate { kept: "s", canonical })` before `s` hits as
/// `PlatformSystem`; replacing `u` with a real user dir flips placement.
#[cfg(unix)]
#[test]
fn duplicate_system_search_dir_self_contained_without_record_lookups() {
    let dir = ScratchDir::new("dup_system_dir");
    let s_plat = dir.write("s/plat.h", "int plat();\n");
    std::os::unix::fs::symlink(dir.path().join("s"), dir.path().join("u")).expect("u -> s");
    let main_src = "#ifdef ALT\n#include <plat.h>\n#endif\nnamespace n {\nint stay();\n}\n";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "-I", "u", "-isystem", "s", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            assert!(fe.lookups.is_none());
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v1, p1) = run_once();
    assert!(v1.is_ok(), "u duplicates s so <plat.h> resolves as PlatformSystem: {v1:?}");
    assert_sorted_unique(&p1);
    let s_canon = canon_str(&dir.path().join("s"));
    assert_eq!(
        find_entry(&p1, "u").outcome,
        SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Duplicate {
            kept: "s".to_owned(),
            canonical: s_canon,
        })
    );
    assert_found(find_entry(&p1, "s/plat.h"), SkippedProbeOrigin::Disk, false, &canon_str(&s_plat));
    assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &[], run_once);

    std::fs::remove_file(dir.path().join("u")).expect("remove u symlink");
    dir.write("u/plat.h", "namespace hijack_user {\n");
    let (v2, p2) = run_once();
    assert!(
        matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "replacing DuplicatesSystem u with real user dir must flip placement: {v2:?}"
    );
    assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &["s/plat.h"], run_once);
}

/// A missing candidate earlier on the include search path is logged as
/// `Missing`; creating a file at that logged path flips the placement answer.
#[test]
fn missing_then_present_candidate_earlier_on_search_path() {
    let dir = ScratchDir::new("missing_then_present");
    dir.mkdir("early");
    let late_dep = dir.write("late/dep.h", "int ok();\n");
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

    let run_once = || {
        run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            let v = fe.placement_admissible(mf, offset);
            (v, fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v1, probes1) = run_once();
    assert!(v1.is_ok(), "late/dep.h is inert: {v1:?}");
    assert_sorted_unique(&probes1);
    let early = find_entry(&probes1, "early/dep.h");
    assert_eq!(early.origin, SkippedProbeOrigin::Disk);
    assert_eq!(early.outcome, SkippedProbeOutcome::Missing);
    assert_found(
        find_entry(&probes1, "late/dep.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&late_dep),
    );
    assert_unlogged_mutations_keep_answers(
        &dir,
        &v1,
        &probes1,
        &["early/other.h", "late/other.h"],
        run_once,
    );

    // Materialize a file at the logged Missing path -> flips placement to Err.
    let early_dep = dir.write("early/dep.h", "namespace hijack {\n");
    let (v2, probes2) = run_once();
    assert!(
        matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "file appearing at early/dep.h must flip answer: {v2:?}"
    );
    assert_found(
        find_entry(&probes2, "early/dep.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&early_dep),
    );
    assert!(
        !probes2.iter().any(|e| e.path == "late/dep.h"),
        "search stopped at early/dep.h without probing late/dep.h"
    );
    assert_unlogged_mutations_keep_answers(&dir, &v2, &probes2, &["late/dep.h"], run_once);
}

/// A directory at a candidate path earlier on the search path is logged as
/// `Missing` while search continues to the later regular file.
#[test]
fn directory_at_candidate_path_earlier_on_search_path() {
    let dir = ScratchDir::new("dir_candidate");
    dir.mkdir("early/dep.h");
    let late_dep = dir.write("late/dep.h", "int ok();\n");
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

    let run_once = || {
        run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            let v = fe.placement_admissible(mf, offset);
            (v, fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (verdict, probes) = run_once();
    assert!(verdict.is_ok(), "directory candidate skipped to inert regular file: {verdict:?}");
    assert_sorted_unique(&probes);
    assert_eq!(find_entry(&probes, "early/dep.h").outcome, SkippedProbeOutcome::Missing);
    assert_found(
        find_entry(&probes, "late/dep.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&late_dep),
    );
    assert_unlogged_mutations_keep_answers(
        &dir,
        &verdict,
        &probes,
        &["early/dep.h/inside.h"],
        run_once,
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
        let run_once = || {
            run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };
        let (v, probes) = run_once();
        assert!(v.is_err());
        let e = find_entry(&probes, "./big.h");
        assert_eq!(e.origin, SkippedProbeOrigin::Disk);
        assert_eq!(e.outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::TooLarge));
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
    }

    // 2. Invalid UTF-8 -> InvalidUtf8
    {
        let dir = ScratchDir::new("opaque_utf8");
        dir.write("bad.h", &[0xFFu8, 0xFE, b'\n'][..]);
        let main_src = "#ifdef ALT\n#include \"bad.h\"\n#endif\nnamespace n {\nint stay();\n}\n";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "main.cpp"]);
        let run_once = || {
            run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };
        let (v, probes) = run_once();
        assert!(v.is_err());
        let e = find_entry(&probes, "./bad.h");
        assert_eq!(e.origin, SkippedProbeOrigin::Disk);
        assert_eq!(e.outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::InvalidUtf8));
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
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
        let run_once = || {
            run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };
        let (v, probes) = run_once();
        assert!(v.is_err());
        let e = find_entry(&probes, "./loop.h");
        assert_eq!(e.origin, SkippedProbeOrigin::Disk);
        assert_eq!(e.outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::StatError));
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
    }
}

/// Nested chain of depth 3 with a cycle (`a -> b -> c -> a`) logs each file
/// once with its resolved identity in deterministic sorted path order.
#[test]
fn nested_chain_depth_3_with_cycle() {
    let dir = ScratchDir::new("cycle_depth3");
    let a = dir.write("a.h", "#include \"b.h\"\nint a();\n");
    let b = dir.write("b.h", "#include \"c.h\"\nint b();\n");
    let c = dir.write("c.h", "#include \"a.h\"\nint c();\n");
    let main_src = "#ifdef ALT\n#include \"a.h\"\n#endif\nnamespace n {\nint stay();\n}\n";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v, probes) = run_once();
    assert!(v.is_ok(), "inert cycle should admit: {v:?}");
    assert_sorted_unique(&probes);
    assert_eq!(probes.len(), 3);
    assert_found(&probes[0], SkippedProbeOrigin::Disk, true, &canon_str(&a));
    assert_eq!(probes[0].path, "./a.h");
    assert_found(&probes[1], SkippedProbeOrigin::Disk, true, &canon_str(&b));
    assert_eq!(probes[1].path, "./b.h");
    assert_found(&probes[2], SkippedProbeOrigin::Disk, true, &canon_str(&c));
    assert_eq!(probes[2].path, "./c.h");
    assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
}

/// Already-entered `#pragma once` header reached through a skipped include is
/// handled cleanly without error and recorded in the probe log with its
/// resolved identity.
#[test]
fn already_entered_child_skipped_as_noop() {
    let dir = ScratchDir::new("entered_noop");
    let common = dir.write("common.h", "#pragma once\nint common_fn();\n");
    let a = dir.write("a.h", "#include \"common.h\"\nint a_fn();\n");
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

    let run_once = || {
        run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v, probes) = run_once();
    assert!(v.is_ok(), "already-entered child should admit: {v:?}");
    assert_sorted_unique(&probes);
    assert_found(find_entry(&probes, "./a.h"), SkippedProbeOrigin::Disk, true, &canon_str(&a));
    assert_found(
        find_entry(&probes, "./common.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&common),
    );
    assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
}

/// Angled platform header under `-isystem` probes with `need_text = false`
/// (`Found { text_read: false, identity }`), and a subsequent readable probe on
/// the same path upgrades it monotonically to `Found { text_read: true,
/// identity }` without ever downgrading back to `false`.
#[test]
fn angled_platform_header_existence_only_and_monotone_upgrade() {
    let dir = ScratchDir::new("platform_upgrade");
    let plat = dir.write("sys/plat.h", "int plat_fn();\n");
    let plat_canon = canon_str(&plat);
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

    let run_once = || {
        run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            let v = fe.placement_admissible(mf, offset);
            (v, fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };
    let (v0, p0) = run_once();
    assert!(v0.is_ok(), "A2' platform system header admits: {v0:?}");
    assert_sorted_unique(&p0);
    assert_found(find_entry(&p0, "sys/plat.h"), SkippedProbeOrigin::Disk, false, &plat_canon);
    assert_unlogged_mutations_keep_answers(&dir, &v0, &p0, &["sys/other.h"], run_once);

    run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
        let mf = fe.main_file.unwrap();
        let v = fe.placement_admissible(mf, offset);
        assert!(v.is_ok(), "A2' platform system header admits: {v:?}");
        let probes1 = fe.skipped_probes().unwrap();
        assert_found(
            find_entry(&probes1, "sys/plat.h"),
            SkippedProbeOrigin::Disk,
            false,
            &plat_canon,
        );

        // Upgrade via resolve_skipped_readable -> text_read becomes true, identity preserved.
        let lookup = fe.pp.record().unwrap().skipped_include_lookup().unwrap();
        assert!(matches!(
            lookup.resolve_skipped_readable(fe.sm, "plat.h", true, None),
            SkippedLookupResult::Found(_)
        ));
        let probes2 = fe.skipped_probes().unwrap();
        assert_found(
            find_entry(&probes2, "sys/plat.h"),
            SkippedProbeOrigin::Disk,
            true,
            &plat_canon,
        );

        // Another existence-only probe must NOT downgrade text_read back to false.
        assert!(matches!(
            lookup.resolve_skipped(fe.sm, "plat.h", true, None),
            SkippedLookupResult::PlatformSystem { .. }
        ));
        let probes3 = fe.skipped_probes().unwrap();
        assert_found(
            find_entry(&probes3, "sys/plat.h"),
            SkippedProbeOrigin::Disk,
            true,
            &plat_canon,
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
    let run_plain = || {
        run_front_end("kiln++", &argv_plain, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };
    let (v, probes) = run_plain();
    assert!(v.is_ok());
    assert_eq!(probes, Vec::new());
    assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_plain);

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
    let z = dir.write("z.h", "#include \"a.h\"\nint z();\n");
    let a = dir.write("a.h", "int a();\n");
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
            let (v_place, v_haz, v_neut, v_status, v_paste) = if reverse {
                let v_paste = fe.paste_closure("ALT");
                let v_status = fe.macro_name_status(&["ALT"], &a6);
                let v_neut = fe.external_macro_neutrality_with_options("ALT", &a6).verdict;
                let v_haz = fe.placement_hazards(mf, move_off, &a6).verdict;
                let v_place = fe.placement_admissible(mf, stay_off);
                (v_place, v_haz, v_neut, v_status, v_paste)
            } else {
                let v_place = fe.placement_admissible(mf, stay_off);
                let _ = fe.placement_admissible(mf, stay_off); // repeat
                let v_haz = fe.placement_hazards(mf, move_off, &a6).verdict;
                let v_neut = fe.external_macro_neutrality_with_options("ALT", &a6).verdict;
                let v_status = fe.macro_name_status(&["ALT"], &a6);
                let v_paste = fe.paste_closure("ALT");
                (v_place, v_haz, v_neut, v_status, v_paste)
            };
            ((v_place, v_haz, v_neut, v_status, v_paste), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (a1, p1) = run_order(false);
    let (a2, p2) = run_order(true);
    let (a3, p3) = run_order(false);
    assert_sorted_unique(&p1);
    assert_eq!(a1, a2);
    assert_eq!(a1, a3);
    assert_eq!(p1, p2, "different query orders produce identical sorted log");
    assert_eq!(p1, p3, "independent runs produce identical sorted log");
    assert_eq!(p1.len(), 2);
    assert_eq!(p1[0].path, "./a.h");
    assert_found(&p1[0], SkippedProbeOrigin::Disk, true, &canon_str(&a));
    assert_eq!(p1[1].path, "./z.h");
    assert_found(&p1[1], SkippedProbeOrigin::Disk, true, &canon_str(&z));
    assert_unlogged_mutations_keep_answers(&dir, &a1, &p1, &[], || run_order(false));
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
    let plain_path = dir.write("plain_disk.h", "int disk_ok();\n");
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
    let overlay = Arc::new(overlay);

    let argv = argv_cpp(&["-UALT", "main.cpp"]);
    let run_once = || {
        let mut opts = base_options(dir.path(), false);
        opts.overlay = Some(Arc::clone(&overlay));
        run_front_end("kiln++", &argv, opts, |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v, probes) = run_once();
    assert!(v.is_ok(), "overlay replaced broken disk file with inert header: {v:?}");
    assert_sorted_unique(&probes);

    let c = find_entry(&probes, "./ov_created.h");
    assert_eq!(c.origin, SkippedProbeOrigin::Overlay);
    match &c.outcome {
        SkippedProbeOutcome::Found { text_read: true, identity } => {
            assert!(
                identity.starts_with("overlay:"),
                "overlay-created identity should carry overlay: prefix, got {identity}"
            );
        }
        other => panic!("expected Found(text_read=true) for ./ov_created.h, got {other:?}"),
    }

    assert_found(
        find_entry(&probes, "./ov_replaced.h"),
        SkippedProbeOrigin::Overlay,
        true,
        &canon_str(&replaced_path),
    );
    assert_found(
        find_entry(&probes, "./plain_disk.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&plain_path),
    );
    assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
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
        let late = dir.write("late/dep.h", "int late_ok();\n");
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
        let overlay = Arc::new(overlay);
        let argv = argv_cpp(&["-UALT", "-I", "early", "-I", "late", "main.cpp"]);

        let run_once = || {
            let mut opts = base_options(dir.path(), false);
            opts.overlay = Some(Arc::clone(&overlay));
            run_front_end("kiln++", &argv, opts, |fe| {
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };

        let (v, probes) = run_once();
        assert!(v.is_ok(), "overlay-removed broken file skipped to inert late/dep.h: {v:?}");
        assert_sorted_unique(&probes);

        let e_early = find_entry(&probes, "early/dep.h");
        assert_eq!(e_early.origin, SkippedProbeOrigin::Overlay);
        assert_eq!(e_early.outcome, SkippedProbeOutcome::Missing);
        assert_found(
            find_entry(&probes, "late/dep.h"),
            SkippedProbeOrigin::Disk,
            true,
            &canon_str(&late),
        );
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &["early/other.h"], run_once);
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
        let overlay = Arc::new(overlay);
        let argv = argv_cpp(&["-UALT", "main.cpp"]);

        let run_once = || {
            let mut opts = base_options(dir.path(), false);
            opts.overlay = Some(Arc::clone(&overlay));
            run_front_end("kiln++", &argv, opts, |fe| {
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };

        let (v, probes) = run_once();
        assert!(v.is_err(), "ELOOP under active Overlay must fail closed: {v:?}");
        assert_sorted_unique(&probes);
        let e = find_entry(&probes, "./loop.h");
        assert_eq!(e.origin, SkippedProbeOrigin::Disk);
        assert_eq!(e.outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::StatError));
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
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
    let p_path = dir.write("p.h", "int inert_p();\n");
    let a_path = dir.write("a.h", "#include \"b.h\"\n");
    let b_path = dir.write("b.h", "int inert_b();\n");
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

    let run_consumer = || {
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
            RealFs::in_dir(wd.clone()),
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
        (v, rec.skipped_probes().expect("consumer probes"))
    };

    let (v, probes) = run_consumer();
    assert!(v.is_ok(), "PCH consumer with inert skipped chain should admit: {v:?}");
    assert_sorted_unique(&probes);
    assert_found(find_entry(&probes, "./a.h"), SkippedProbeOrigin::Disk, true, &canon_str(&a_path));
    assert_found(find_entry(&probes, "./b.h"), SkippedProbeOrigin::Disk, true, &canon_str(&b_path));
    assert_found(find_entry(&probes, "./p.h"), SkippedProbeOrigin::Disk, true, &canon_str(&p_path));
    assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_consumer);
}

/// C++20 module consumer records consumer-side skipped probes before
/// `has_bmi_image` refuses step 7.
#[test]
fn cxx20_module_consumer_logs_skipped_probes() {
    let dir = ScratchDir::new("bmi_consumer");
    dir.write("m.cppm", "export module M;\nexport int from_mod();\n");
    let a_path = dir.write("a.h", "#include \"b.h\"\n");
    let b_path = dir.write("b.h", "int inert_b();\n");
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
    let run_once = || {
        run_front_end("kiln++", &argv, base_options(dir.path(), false), |fe| {
            let mf = fe.main_file.unwrap();
            let has_images = !fe.pp.record().unwrap().images().is_empty();
            ((fe.placement_admissible(mf, offset), has_images), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let ((v, has_images), probes) = run_once();
    assert!(has_images, "BMI image must be imported");
    assert_eq!(v, Err(PlacementReason::UnknownText), "BMI import refuses step 7");
    assert_sorted_unique(&probes);
    assert_found(find_entry(&probes, "./a.h"), SkippedProbeOrigin::Disk, true, &canon_str(&a_path));
    assert_found(find_entry(&probes, "./b.h"), SkippedProbeOrigin::Disk, true, &canon_str(&b_path));
    assert_unlogged_mutations_keep_answers(&dir, &(v, has_images), &probes, &[], run_once);
}

/// Full multi-query completeness invariant: mutating or creating files at paths
/// NOT in `skipped_probes()` (files later on the search path after the first
/// hit, sibling files in searched directories, unrelated directories, case
/// variants, symlinks) must NEVER change any queried answer, while mutating
/// logged paths explains every flip.
#[test]
fn invariant_unlogged_paths_never_flip_any_answer() {
    let dir = ScratchDir::new("invariant");
    dir.mkdir("d1");
    let d2_h = dir.write("d2/h.h", "int ok();\n");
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
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            let a6 = PlacementOptions::with_a6();
            let v_place = fe.placement_admissible(mf, offset);
            let v_haz = fe.placement_hazards(mf, offset, &a6).verdict;
            let v_neut = fe.external_macro_neutrality_with_options("ALT", &a6).verdict;
            let v_status = fe.macro_name_status(&["ALT", "EVIL"], &a6);
            let v_paste = fe.paste_closure("ALT");
            let v_non_neut = fe.non_neutral_external_macros();
            let probes = fe.skipped_probes().unwrap();
            ((v_place, v_haz, v_neut, v_status, v_paste, v_non_neut), probes)
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (baseline_ans, log) = run_all();
    assert!(baseline_ans.0.is_ok());
    assert_sorted_unique(&log);
    assert_eq!(find_entry(&log, "d1/h.h").outcome, SkippedProbeOutcome::Missing);
    assert_found(find_entry(&log, "d2/h.h"), SkippedProbeOrigin::Disk, true, &canon_str(&d2_h));
    assert!(!log.iter().any(|e| e.path == "d3/h.h"), "d3/h.h after first hit is not logged");

    assert_unlogged_mutations_keep_answers(
        &dir,
        &baseline_ans,
        &log,
        &["d3/h.h", "d2/unused.h", "d1/unrelated.h", "other.h"],
        run_all,
    );

    // Mutating a logged Found path (d2/h.h) flips placement -> explained by log.
    dir.write("d2/h.h", "namespace flip_found {\n");
    let (after_found, _) = run_all();
    assert!(after_found.0.is_err(), "changing logged Found path flips placement");

    // Restore d2/h.h and materialize a logged Missing path (d1/h.h) -> flips placement.
    dir.write("d2/h.h", "int ok();\n");
    dir.write("d1/h.h", "namespace flip_missing {\n");
    let (after_missing, _) = run_all();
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

    run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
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

/// Same path probed once for existence only (`Found { text_read: false, identity }`,
/// angled `#include <plat.h>` under `-isystem sys`) and once for text
/// (`Opaque(TooLarge)`, quoted `#include "plat.h"` hitting the exact same
/// `sys/plat.h`): BOTH entries are retained so retargeting `sys/plat.h` to a
/// different >4 MiB file still invalidates `Found.identity` even though
/// `Opaque(TooLarge)` still holds.
#[cfg(unix)]
#[test]
fn same_path_existence_only_and_opaque_preserves_identity() {
    let dir = ScratchDir::new("mixed_found_opaque");
    let big = vec![b' '; 4 * 1024 * 1024 + 16];
    let target1 = dir.write("target1.h", &big);
    let target2 = dir.write("target2.h", &big);
    dir.mkdir("sys");
    let link = dir.path().join("sys/plat.h");
    std::os::unix::fs::symlink(&target1, &link).expect("symlink sys/plat.h -> target1.h");

    let first_src = "#pragma once\nnamespace first {\nint stay1();\n}\n";
    dir.write("first.h", first_src);
    let main_src = "\
#ifdef ALT1
#include <plat.h>
#endif
#include \"first.h\"
#ifdef ALT2
#include \"plat.h\"
#endif
namespace second {
int stay2();
}
";
    dir.write("main.cpp", main_src);
    let off1 = u32::try_from(first_src.find("int stay1();").unwrap()).unwrap();
    let off2 = u32::try_from(main_src.find("int stay2();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT1", "-UALT2", "-isystem", "sys", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            let first_f = fe
                .sm
                .file_ids()
                .find(|&f| fe.sm.file_name(f).ends_with("first.h"))
                .expect("first.h entered");
            let v1 = fe.placement_admissible(first_f, off1);
            let v2 = fe.placement_admissible(mf, off2);
            ((v1, v2), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (ans1, p1) = run_once();
    assert!(ans1.0.is_ok(), "A2' existence-only probe admits stay1: {:?}", ans1.0);
    assert!(ans1.1.is_err(), "quoted read of >4 MiB header refuses stay2: {:?}", ans1.1);
    assert_sorted_unique(&p1);
    let plat1 = entries_for_path(&p1, "sys/plat.h");
    assert_eq!(plat1.len(), 2, "must retain BOTH Found(false, identity) and Opaque: {plat1:#?}");
    assert_found(plat1[0], SkippedProbeOrigin::Disk, false, &canon_str(&target1));
    assert_eq!(plat1[1].outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::TooLarge));
    assert_unlogged_mutations_keep_answers(&dir, &ans1, &p1, &[], run_once);

    // Retarget symlink to a different >4 MiB file: Opaque(TooLarge) still holds,
    // while the preserved Found.identity entry changes from target1 to target2.
    std::fs::remove_file(&link).expect("remove sys/plat.h");
    std::os::unix::fs::symlink(&target2, &link).expect("symlink sys/plat.h -> target2.h");
    let (ans2, p2) = run_once();
    assert_sorted_unique(&p2);
    let plat2 = entries_for_path(&p2, "sys/plat.h");
    assert_eq!(plat2.len(), 2);
    assert_found(plat2[0], SkippedProbeOrigin::Disk, false, &canon_str(&target2));
    assert_eq!(plat2[1].outcome, SkippedProbeOutcome::Opaque(SkippedOpaqueReason::TooLarge));
    assert_ne!(plat1[0].outcome, plat2[0].outcome, "identity change must be visible");
    assert_unlogged_mutations_keep_answers(&dir, &ans2, &p2, &[], run_once);
}

/// Same path as dropped `-I <early>` (`Nonexistent`) AND `#include "<early>"`
/// (`Missing`): BOTH entries are preserved; creating directory `<early>` with
/// `<early>/dep.h` flips placement while `<early>` remains `Missing` as a file
/// candidate, explained by the preserved `DroppedSearchDir(Nonexistent)` entry.
#[test]
fn same_path_dropped_nonexistent_dir_and_missing_file_preserves_both() {
    let dir = ScratchDir::new("mixed_nonexistent_missing");
    let early_str = dir.path().join("early").to_string_lossy().into_owned();
    let late_dep = dir.write("late/dep.h", "int ok();\n");
    let main_src = format!(
        "#ifdef ALT1\n#include <dep.h>\n#endif\n#ifdef ALT2\n#include \"{early_str}\"\n#endif\n\
         namespace n {{\nint stay();\n}}\n"
    );
    dir.write("main.cpp", &main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT1", "-UALT2", "-I", &early_str, "-I", "late", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v1, p1) = run_once();
    assert!(v1.is_ok(), "inert late/dep.h + missing absolute path admits under A1: {v1:?}");
    assert_sorted_unique(&p1);
    let both = entries_for_path(&p1, &early_str);
    assert_eq!(both.len(), 2, "must retain BOTH Missing and DroppedSearchDir: {both:#?}");
    assert_eq!(both[0].outcome, SkippedProbeOutcome::Missing);
    assert_eq!(
        both[1].outcome,
        SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Nonexistent)
    );
    assert_found(
        find_entry(&p1, "late/dep.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&late_dep),
    );
    assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &[], run_once);

    // Create directory `early` holding `early/dep.h`: `early` is STILL Missing
    // as a file candidate (it is a directory), yet placement flips via `dep.h`.
    dir.write("early/dep.h", "namespace hijack {\n");
    let (v2, p2) = run_once();
    assert!(matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })));
    assert!(
        !entries_for_path(&p2, &early_str)
            .iter()
            .any(|e| matches!(e.outcome, SkippedProbeOutcome::DroppedSearchDir(_))),
        "DroppedSearchDir(Nonexistent) entry no longer holds"
    );
    assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &["late/dep.h"], run_once);
}

/// Same path as dropped `-I <f>` (`NotADirectory`, regular file) AND
/// `#include "<f>"` (`Found { text_read: true, identity }`): BOTH entries are
/// preserved; replacing `<f>` with a directory holding `<f>/dep.h` flips
/// placement.
#[test]
fn same_path_dropped_not_a_dir_and_found_file_preserves_both() {
    let dir = ScratchDir::new("mixed_not_a_dir_found");
    let f_path = dir.write("f", "int ok_f();\n");
    let f_str = f_path.to_string_lossy().into_owned();
    dir.write("late/dep.h", "int ok();\n");
    let main_src = format!(
        "#ifdef ALT1\n#include <dep.h>\n#endif\n#ifdef ALT2\n#include \"{f_str}\"\n#endif\n\
         namespace n {{\nint stay();\n}}\n"
    );
    dir.write("main.cpp", &main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT1", "-UALT2", "-I", &f_str, "-I", "late", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v1, p1) = run_once();
    assert!(v1.is_ok(), "inert file f and late/dep.h admit: {v1:?}");
    assert_sorted_unique(&p1);
    let both = entries_for_path(&p1, &f_str);
    assert_eq!(both.len(), 2, "must retain BOTH Found and DroppedSearchDir: {both:#?}");
    assert_found(both[0], SkippedProbeOrigin::Disk, true, &canon_str(&f_path));
    assert_eq!(
        both[1].outcome,
        SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::NotADirectory)
    );
    assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &[], run_once);

    std::fs::remove_file(&f_path).expect("remove regular file f");
    dir.write("f/dep.h", "namespace hijack {\n");
    let (v2, p2) = run_once();
    assert!(matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })));
    assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &["late/dep.h"], run_once);
}

/// Same path as dropped `-I <d2>` (`Duplicate { kept, canonical }`, where
/// `d2 -> d1`) AND `#include "<d2>"` (`Missing`): BOTH entries are preserved;
/// replacing symlink `d2` with a real directory holding `d2/dep.h` keeps `<d2>`
/// as `Missing` for the file probe while flipping placement via `dep.h`,
/// explained by the preserved `DroppedSearchDir(Duplicate)` entry.
#[cfg(unix)]
#[test]
fn same_path_dropped_duplicate_dir_and_file_probe_preserves_both() {
    let dir = ScratchDir::new("mixed_dup_dir_file");
    let d1 = dir.mkdir("d1");
    let d2 = dir.path().join("d2");
    std::os::unix::fs::symlink(&d1, &d2).expect("d2 -> d1");
    dir.write("d3/dep.h", "int ok();\n");
    let d1_str = d1.to_string_lossy().into_owned();
    let d2_str = d2.to_string_lossy().into_owned();
    let main_src = format!(
        "#ifdef ALT1\n#include <dep.h>\n#endif\n#ifdef ALT2\n#include \"{d2_str}\"\n#endif\n\
         namespace n {{\nint stay();\n}}\n"
    );
    dir.write("main.cpp", &main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv =
        argv_cpp(&["-UALT1", "-UALT2", "-I", &d1_str, "-I", &d2_str, "-I", "d3", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v1, p1) = run_once();
    assert!(v1.is_ok(), "d3/dep.h inert and directory #include missing under A1: {v1:?}");
    assert_sorted_unique(&p1);
    let both = entries_for_path(&p1, &d2_str);
    assert_eq!(
        both.len(),
        2,
        "must retain BOTH Missing and DroppedSearchDir(Duplicate): {both:#?}"
    );
    assert_eq!(both[0].outcome, SkippedProbeOutcome::Missing);
    assert_eq!(
        both[1].outcome,
        SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Duplicate {
            kept: d1_str.clone(),
            canonical: canon_str(&d1),
        })
    );
    assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &[], run_once);

    // Replace symlink d2 with a real directory holding hostile d2/dep.h:
    // file probe on d2 stays Missing (still a dir), yet placement flips!
    std::fs::remove_file(&d2).expect("remove d2 symlink");
    dir.write("d2/dep.h", "namespace hijack {\n");
    let (v2, p2) = run_once();
    assert!(matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })));
    assert!(
        !entries_for_path(&p2, &d2_str)
            .iter()
            .any(|e| matches!(e.outcome, SkippedProbeOutcome::DroppedSearchDir(_))),
        "DroppedSearchDir(Duplicate) entry no longer holds"
    );
    assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &["d3/dep.h"], run_once);
}

/// A nonexistent search directory at the end of the search list is recorded as
/// `DroppedSearchDir(Nonexistent)` when a skipped include exhausts the search
/// list without a hit; creating the header inside that tail directory flips
/// placement.
#[test]
fn end_of_list_dropped_search_dir_recorded_and_flips_on_creation() {
    let dir = ScratchDir::new("end_of_list_dropped");
    dir.mkdir("late");
    let main_src = "\
#ifdef ALT
#include \"dep_missing_tail.h\"
#endif
namespace legacy {
int move();
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "-nostdinc", "-I", "late", "-I", "tail", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v1, p1) = run_once();
    assert!(v1.is_ok(), "missing skipped include admits under A1: {v1:?}");
    assert_sorted_unique(&p1);
    assert_eq!(find_entry(&p1, "./dep_missing_tail.h").origin, SkippedProbeOrigin::Disk);
    assert_eq!(find_entry(&p1, "./dep_missing_tail.h").outcome, SkippedProbeOutcome::Missing);
    assert_eq!(find_entry(&p1, "late/dep_missing_tail.h").origin, SkippedProbeOrigin::Disk);
    assert_eq!(find_entry(&p1, "late/dep_missing_tail.h").outcome, SkippedProbeOutcome::Missing);
    let tail_e = find_entry(&p1, "tail");
    assert_eq!(tail_e.origin, SkippedProbeOrigin::Disk);
    assert_eq!(
        tail_e.outcome,
        SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Nonexistent)
    );
    assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &[], run_once);

    let tail_dep = dir.write("tail/dep_missing_tail.h", "namespace hijack {\n");
    let (v2, p2) = run_once();
    assert!(
        matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "creating tail/dep_missing_tail.h must flip placement: {v2:?}"
    );
    assert_sorted_unique(&p2);
    assert_found(
        find_entry(&p2, "tail/dep_missing_tail.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&tail_dep),
    );
    assert!(!p2.iter().any(|e| e.path == "tail"), "tail is no longer dropped once created");
    assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &[], run_once);
}

/// Dropped `-iquote` directories are skipped for angled `#include <...>`
/// searches and recorded for quoted `#include "..."` searches.
#[test]
fn iquote_dropped_dir_skipped_for_angled_but_logged_for_quoted() {
    let dir = ScratchDir::new("iquote_filter");
    let late_dep = dir.write("late/dep.h", "int ok();\n");
    let argv = argv_cpp(&["-UALT", "-iquote", "missing_q", "-I", "late", "main.cpp"]);

    // 1. Angled `#include <dep.h>`: `missing_q` is NOT searched or logged.
    let angled_src = "\
#ifdef ALT
#include <dep.h>
#endif
namespace legacy {
int stay();
}
";
    dir.write("main.cpp", angled_src);
    let angled_off = u32::try_from(angled_src.find("int stay();").unwrap()).unwrap();
    let run_angled = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, angled_off), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v_ang, p_ang) = run_angled();
    assert!(v_ang.is_ok(), "angled #include <dep.h> hits inert late/dep.h: {v_ang:?}");
    assert_sorted_unique(&p_ang);
    assert!(
        !p_ang.iter().any(|e| e.path == "missing_q"),
        "angled include must NOT log dropped -iquote dir: {p_ang:#?}"
    );
    assert_found(
        find_entry(&p_ang, "late/dep.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&late_dep),
    );
    assert_unlogged_mutations_keep_answers(&dir, &v_ang, &p_ang, &["missing_q/dep.h"], run_angled);

    // 2. Quoted `#include "dep.h"`: `missing_q` IS logged as DroppedSearchDir(Nonexistent).
    let quoted_src = "\
#ifdef ALT
#include \"dep.h\"
#endif
namespace legacy {
int stay();
}
";
    dir.write("main.cpp", quoted_src);
    let quoted_off = u32::try_from(quoted_src.find("int stay();").unwrap()).unwrap();
    let run_quoted = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, quoted_off), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v_quo, p_quo) = run_quoted();
    assert!(v_quo.is_ok(), "quoted #include \"dep.h\" hits inert late/dep.h: {v_quo:?}");
    assert_sorted_unique(&p_quo);
    assert_eq!(find_entry(&p_quo, "./dep.h").outcome, SkippedProbeOutcome::Missing);
    let mq = find_entry(&p_quo, "missing_q");
    assert_eq!(mq.origin, SkippedProbeOrigin::Disk);
    assert_eq!(
        mq.outcome,
        SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Nonexistent)
    );
    assert_found(
        find_entry(&p_quo, "late/dep.h"),
        SkippedProbeOrigin::Disk,
        true,
        &canon_str(&late_dep),
    );
    assert_unlogged_mutations_keep_answers(&dir, &v_quo, &p_quo, &[], run_quoted);

    dir.write("missing_q/dep.h", "namespace hijack {\n");
    let (v_quo_flip, p_quo_flip) = run_quoted();
    assert!(
        matches!(v_quo_flip, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "materializing dropped -iquote dir must flip quoted placement: {v_quo_flip:?}"
    );
    assert!(!p_quo_flip.iter().any(|e| e.path == "missing_q"));
}

/// Dropped search directories belonging to the other language's system group
/// (`DirGroup::CSystem` in C++ mode, `DirGroup::CxxSystem` in C mode) are
/// never searched and never recorded as `DroppedSearchDir` probe entries.
#[test]
fn other_language_system_group_dropped_dir_never_logged() {
    for (cplusplus, inactive_group, inactive_dir, active_group, active_dir) in [
        (true, DirGroup::CSystem, "missing_c_sys", DirGroup::CxxSystem, "missing_cxx_sys"),
        (false, DirGroup::CxxSystem, "missing_cxx_sys", DirGroup::CSystem, "missing_c_sys"),
    ] {
        let sm = SourceManager::new();
        let mut fs = MemoryFs::new().with_dir("inc");
        let list = SearchList::build(
            &[
                SearchDirSpec::new("inc", DirGroup::Angled),
                SearchDirSpec::new(inactive_dir, inactive_group),
                SearchDirSpec::new(active_dir, active_group),
            ],
            cplusplus,
            &mut fs,
        );
        assert!(
            list.dropped().iter().any(|d| d.path == inactive_dir),
            "inactive system group dir is still tracked in SearchList::dropped()"
        );
        let search = HeaderSearch::new(fs, list);
        let lookup = search.skipped_include_lookup().expect("lookup");

        assert!(matches!(
            lookup.resolve_skipped(&sm, "absent.h", true, None),
            SkippedLookupResult::NotFound
        ));
        assert!(matches!(
            lookup.resolve_skipped(&sm, "absent.h", false, None),
            SkippedLookupResult::NotFound
        ));

        let probes = lookup.skipped_probes().expect("tracked probe log");
        assert_sorted_unique(&probes);
        assert!(
            !probes.iter().any(|e| e.path == inactive_dir),
            "other-language system group `{inactive_dir}` (cplusplus={cplusplus}) must NOT be logged: {probes:#?}"
        );
        let active_entry = find_entry(&probes, active_dir);
        assert_eq!(active_entry.origin, SkippedProbeOrigin::InMemory);
        assert_eq!(
            active_entry.outcome,
            SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Nonexistent)
        );
    }
}

/// When a probed skipped header is a hard link to an already-entered file,
/// `Found.identity` is the entered file's canonical path; replacing the hard
/// link with a byte-identical separate copy changes `Found.identity` to the
/// probed path's canonical path.
#[test]
fn hard_link_to_entered_header_records_entered_canonical_identity() {
    let dir = ScratchDir::new("hard_link_identity");
    let x_src = "#pragma once\n}\nnamespace inner {\n";
    let x_path = dir.write("x.h", x_src);
    let p_path = dir.path().join("p.h");
    std::fs::hard_link(&x_path, &p_path).expect("hard link p.h -> x.h");

    let main_src = "\
namespace outer {
#include \"x.h\"
}
#ifdef ALT
#include \"p.h\"
#endif
int before_legacy();
namespace legacy {
int move();
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    let run_once = || {
        run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    // Case A: p.h is a hard link to already-entered x.h (#pragma once).
    let (v1, p1) = run_once();
    assert!(
        matches!(v1, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "scope-changing body refuses conservatively: {v1:?}"
    );
    assert_sorted_unique(&p1);
    let x_canon = canon_str(&x_path);
    assert_found(find_entry(&p1, "./p.h"), SkippedProbeOrigin::Disk, true, &x_canon);
    assert_unlogged_mutations_keep_answers(&dir, &v1, &p1, &[], run_once);

    // Case B: p.h is a byte-identical separate copy of x.h.
    std::fs::remove_file(&p_path).expect("remove hard link p.h");
    dir.write("p.h", x_src);
    let (v2, p2) = run_once();
    assert!(
        matches!(v2, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "separate byte-identical copy p.h refuses placement: {v2:?}"
    );
    assert_sorted_unique(&p2);
    let p_canon = canon_str(&p_path);
    assert_ne!(x_canon, p_canon, "distinct files must have distinct canonical paths");
    assert_found(find_entry(&p2, "./p.h"), SkippedProbeOrigin::Disk, true, &p_canon);
    assert_ne!(
        find_entry(&p1, "./p.h").outcome,
        find_entry(&p2, "./p.h").outcome,
        "replacing hard link with byte-identical copy must change Found.identity"
    );
    assert_unlogged_mutations_keep_answers(&dir, &v2, &p2, &[], run_once);
}

/// Hard-link aliases to a file the unit only IDENTIFIED without entering via
/// active `__has_include` or `__has_include_next` receive that identified
/// file's canonical path as `Found.identity` (spec/ast.md §4.3.1, WP-5509).
#[test]
fn hard_link_to_has_include_and_has_include_next_identified_header() {
    // 1. Active `__has_include("q.h")` identifies q.h without entering it;
    //    skipped `#include "p.h"` (hard link to q.h) records q.h's canonical path.
    {
        let dir = ScratchDir::new("has_include_alias");
        let q_path = dir.write("q.h", "}\nnamespace inner {\n");
        let p_path = dir.path().join("p.h");
        std::fs::hard_link(&q_path, &p_path).expect("hard link p.h -> q.h");

        let main_src = "\
#if __has_include(\"q.h\")
#endif
#ifdef ALT
#include \"p.h\"
#endif
int before_legacy();
namespace legacy {
int move();
int stay();
}
";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "main.cpp"]);

        let run_once = || {
            run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
                let q_fid = fe
                    .sm
                    .lookup_regular_file_id(Path::new("q.h"))
                    .expect("q.h held by SourceManager after __has_include");
                assert!(!fe.pp.was_entered(q_fid), "q.h must never be entered by __has_include");
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };

        let (v, probes) = run_once();
        assert!(
            matches!(v, Err(PlacementReason::ConditionalArmChangesScope { .. })),
            "scope-changing body refuses placement: {v:?}"
        );
        assert_sorted_unique(&probes);
        let q_canon = canon_str(&q_path);
        let p_canon = canon_str(&p_path);
        assert_ne!(q_canon, p_canon);
        assert_found(find_entry(&probes, "./p.h"), SkippedProbeOrigin::Disk, true, &q_canon);
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
    }

    // 2. Active `__has_include_next("q.h")` from `-I dir1 -I dir2` identifies
    //    `dir2/q.h` without entering it; skipped `#include "p.h"` (hard link)
    //    records `dir2/q.h`'s canonical path.
    {
        let dir = ScratchDir::new("has_include_next_alias");
        dir.write("dir1/q.h", "#if __has_include_next(\"q.h\")\n#endif\nint from_dir1();\n");
        let q2_path = dir.write("dir2/q.h", "}\nnamespace inner {\n");
        let p_path = dir.path().join("p.h");
        std::fs::hard_link(&q2_path, &p_path).expect("hard link p.h -> dir2/q.h");

        let main_src = "\
#include <q.h>
#ifdef ALT
#include \"p.h\"
#endif
namespace legacy {
int stay();
}
";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "-I", "dir1", "-I", "dir2", "main.cpp"]);

        let run_once = || {
            run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };

        let (v, probes) = run_once();
        assert!(
            matches!(v, Err(PlacementReason::ConditionalArmChangesScope { .. })),
            "scope-changing body refuses placement: {v:?}"
        );
        assert_sorted_unique(&probes);
        let q2_canon = canon_str(&q2_path);
        assert_ne!(q2_canon, canon_str(&p_path));
        assert_found(find_entry(&probes, "./p.h"), SkippedProbeOrigin::Disk, true, &q2_canon);
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
    }
}

/// Hard-link aliases to files identified by `#embed`, by parse-time skipped-include
/// resolution (`pp_record_resolve_skipped = true`), and files named only in a
/// skipped arm (not identified when `pp_record_resolve_skipped = false`, nor
/// inside `#if 0` `__has_include` under either setting; WP-5509).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins embed, resolve_skipped on/off, and skipped-arm #if 0 controls together"
)]
fn hard_link_to_embed_parse_time_skipped_resolution_and_skipped_arm_controls() {
    // 1. Active `#embed "q.h"` with `pp_record = true` identifies `q.h` without
    //    entering it; skipped `#include "p.h"` (hard link) records `q.h`'s canonical path.
    {
        let dir = ScratchDir::new("embed_alias");
        let q_path = dir.write("q.h", "}\nnamespace inner {\n");
        let p_path = dir.path().join("p.h");
        std::fs::hard_link(&q_path, &p_path).expect("hard link p.h -> q.h");

        let main_src = "\
constexpr unsigned char emb[] = {
#embed \"q.h\"
};
#ifdef ALT
#include \"p.h\"
#endif
namespace legacy {
int stay();
}
";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "main.cpp"]);

        let run_once = || {
            run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
                let q_fid = fe
                    .sm
                    .lookup_regular_file_id(Path::new("q.h"))
                    .expect("q.h identified by #embed");
                assert!(!fe.sm.is_loaded(q_fid), "#embed must keep q.h identify-only (unloaded)");
                assert!(!fe.pp.was_entered(q_fid), "#embed must not enter q.h");
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };

        let (v, probes) = run_once();
        assert!(
            matches!(v, Err(PlacementReason::ConditionalArmChangesScope { .. })),
            "scope-changing body refuses placement: {v:?}"
        );
        assert_sorted_unique(&probes);
        let q_canon = canon_str(&q_path);
        assert_ne!(q_canon, canon_str(&p_path));
        assert_found(find_entry(&probes, "./p.h"), SkippedProbeOrigin::Disk, true, &q_canon);
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
    }

    // 2. Parse-time skipped-include resolution (`pp_record_resolve_skipped = true` vs `false`):
    //    `#ifdef ALT1` `#include "q.h"` precedes `#ifdef ALT2` `#include "p.h"` (hard link).
    //    With `resolve_skipped = true`, `q.h` is identified during preprocessing, so probing
    //    `p.h` records `canon(q.h)`. With `resolve_skipped = false`, `q.h` is never identified,
    //    so probing `p.h` records `canon(p.h)`.
    {
        let dir = ScratchDir::new("resolve_skipped_alias");
        let q_path = dir.write("q.h", "int inert();\n");
        let p_path = dir.path().join("p.h");
        std::fs::hard_link(&q_path, &p_path).expect("hard link p.h -> q.h");

        let main_src = "\
#ifdef ALT1
#include \"q.h\"
#endif
namespace first_ns {
int stay1();
}
#ifdef ALT2
#include \"p.h\"
#endif
namespace second_ns {
int stay2();
}
";
        dir.write("main.cpp", main_src);
        let offset2 = u32::try_from(main_src.find("int stay2();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT1", "-UALT2", "main.cpp"]);
        let q_canon = canon_str(&q_path);
        let p_canon = canon_str(&p_path);
        assert_ne!(q_canon, p_canon);

        for (resolve_skipped, expected_id) in [(true, q_canon.as_str()), (false, p_canon.as_str())]
        {
            let run_once = || {
                let mut opts = base_options(dir.path(), resolve_skipped);
                opts.record_lookups = false;
                run_front_end("kiln++", &argv, opts, |fe| {
                    let mf = fe.main_file.unwrap();
                    (fe.placement_admissible(mf, offset2), fe.skipped_probes().unwrap())
                })
                .unwrap()
                .into_value()
                .unwrap()
            };

            let (v, probes) = run_once();
            assert!(
                v.is_ok(),
                "inert header keeps placement admissible (resolve_skipped={resolve_skipped}): {v:?}"
            );
            assert_sorted_unique(&probes);
            assert_found(find_entry(&probes, "./p.h"), SkippedProbeOrigin::Disk, true, expected_id);
            assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
        }
    }

    // 3. `__has_include("q.h")` inside a skipped `#if 0` arm is never evaluated
    //    and never identifies `q.h`, whether `pp_record_resolve_skipped` is false or true:
    //    probing hard-link alias `p.h` records `canon(p.h)`.
    {
        let dir = ScratchDir::new("skipped_has_include_not_identified");
        let q_path = dir.write("q.h", "}\nnamespace inner {\n");
        let p_path = dir.path().join("p.h");
        std::fs::hard_link(&q_path, &p_path).expect("hard link p.h -> q.h");

        let main_src = "\
#if 0
#if __has_include(\"q.h\")
#endif
#endif
#ifdef ALT
#include \"p.h\"
#endif
namespace legacy {
int stay();
}
";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "main.cpp"]);
        let p_canon = canon_str(&p_path);

        for resolve_skipped in [false, true] {
            let run_once = || {
                let mut opts = base_options(dir.path(), resolve_skipped);
                opts.record_lookups = false;
                run_front_end("kiln++", &argv, opts, |fe| {
                    let mf = fe.main_file.unwrap();
                    (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
                })
                .unwrap()
                .into_value()
                .unwrap()
            };

            let (v, probes) = run_once();
            assert!(
                matches!(v, Err(PlacementReason::ConditionalArmChangesScope { .. })),
                "scope-changing body refuses placement: {v:?}"
            );
            assert_sorted_unique(&probes);
            assert_found(find_entry(&probes, "./p.h"), SkippedProbeOrigin::Disk, true, &p_canon);
            assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
        }
    }
}

/// Under an active `Overlay`, `OverlaySkippedFs::probe_file` matches
/// `RealSkippedFs::probe_file`: a hard link to an on-disk header identified by
/// `__has_include` records the identified header's canonical path (WP-5509).
#[test]
fn hard_link_to_identified_header_under_overlay() {
    let dir = ScratchDir::new("overlay_identified_alias");
    let q_path = dir.write("q.h", "}\nnamespace inner {\n");
    let p_path = dir.path().join("p.h");
    std::fs::hard_link(&q_path, &p_path).expect("hard link p.h -> q.h");
    let unrelated = dir.write("unrelated.h", "int orig();\n");

    let main_src = "\
#if __has_include(\"q.h\")
#endif
#ifdef ALT
#include \"p.h\"
#endif
namespace legacy {
int stay();
}
";
    dir.write("main.cpp", main_src);
    let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();

    let mut overlay = Overlay::new();
    overlay
        .replace(&unrelated, Arc::from(b"int overlaid();\n".as_slice()))
        .expect("overlay replace");
    let overlay = Arc::new(overlay);
    let argv = argv_cpp(&["-UALT", "main.cpp"]);

    let run_once = || {
        let mut opts = no_lookups_options(dir.path());
        opts.overlay = Some(Arc::clone(&overlay));
        run_front_end("kiln++", &argv, opts, |fe| {
            let mf = fe.main_file.unwrap();
            (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let (v, probes) = run_once();
    assert!(
        matches!(v, Err(PlacementReason::ConditionalArmChangesScope { .. })),
        "scope-changing body refuses placement under overlay: {v:?}"
    );
    assert_sorted_unique(&probes);
    let q_canon = canon_str(&q_path);
    assert_ne!(q_canon, canon_str(&p_path));
    assert_found(find_entry(&probes, "./p.h"), SkippedProbeOrigin::Disk, true, &q_canon);
    assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
}

/// Hard-link aliases to a file entered via `-include` or carried as an
/// identify-only entry in a restored PCH `SourceManager` snapshot both record
/// the `SourceManager` entry's canonical path (WP-5509).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins -include and PCH snapshot identify-only alias cases"
)]
fn hard_link_to_forced_include_and_pch_identified_header() {
    // 1. `-include q.h` enters `q.h` before `main.cpp`; skipped `#include "p.h"`
    //    (hard link to `q.h`) records `canon(q.h)`.
    {
        let dir = ScratchDir::new("forced_include_alias");
        let q_path = dir.write("q.h", "int forced_decl();\n");
        let p_path = dir.path().join("p.h");
        std::fs::hard_link(&q_path, &p_path).expect("hard link p.h -> q.h");

        let main_src = "\
#ifdef ALT
#include \"p.h\"
#endif
namespace legacy {
int stay();
}
";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();
        let argv = argv_cpp(&["-UALT", "-include", "q.h", "main.cpp"]);

        let run_once = || {
            run_front_end("kiln++", &argv, no_lookups_options(dir.path()), |fe| {
                let mf = fe.main_file.unwrap();
                (fe.placement_admissible(mf, offset), fe.skipped_probes().unwrap())
            })
            .unwrap()
            .into_value()
            .unwrap()
        };

        let (v, probes) = run_once();
        assert!(v.is_ok(), "inert forced-include target stays admissible: {v:?}");
        assert_sorted_unique(&probes);
        let q_canon = canon_str(&q_path);
        assert_ne!(q_canon, canon_str(&p_path));
        assert_found(find_entry(&probes, "./p.h"), SkippedProbeOrigin::Disk, true, &q_canon);
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_once);
    }

    // 2. PCH snapshot whose prefix only identified `q.h` via `__has_include("q.h")`:
    //    restored consumer probing skipped `#include "p.h"` (hard link to `q.h`)
    //    sees `canon(q.h)` from the restored `SourceManager`.
    {
        let dir = ScratchDir::new("pch_identified_alias");
        let wd = WorkDir::at(dir.path()).expect("work dir");
        let q_path = dir.write("q.h", "}\nnamespace inner {\n");
        let p_path = dir.path().join("p.h");
        std::fs::hard_link(&q_path, &p_path).expect("hard link p.h -> q.h");
        dir.write("prefix.h", "#if __has_include(\"q.h\")\n#endif\nint from_prefix();\n");
        let main_src = "\
#ifdef ALT
#include \"p.h\"
#endif
namespace legacy {
int stay();
}
";
        dir.write("main.cpp", main_src);
        let offset = u32::try_from(main_src.find("int stay();").unwrap()).unwrap();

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

        let run_consumer = || {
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
                RealFs::in_dir(wd.clone()),
                SearchList::default(),
            )));
            pp2.snap_restore(&mut r).expect("snap_restore");
            assert_eq!(
                pp2.snap_restore_record(&mut r).expect("restore record"),
                RecordCarry::Restored
            );
            r.finish().expect("finish reader");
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
            assert_eq!(engine2.error_count(), 0);
            let rec = pp2.record().expect("record");
            let verdict = placement_admissible(&tu.ast, &sm2, rec, main_f, offset);
            (verdict, rec.skipped_probes().unwrap())
        };

        let (v, probes) = run_consumer();
        assert!(
            matches!(v, Err(PlacementReason::ConditionalArmChangesScope { .. })),
            "scope-changing body refuses placement after PCH restore: {v:?}"
        );
        assert_sorted_unique(&probes);
        let q_canon = canon_str(&q_path);
        assert_ne!(q_canon, canon_str(&p_path));
        assert_found(find_entry(&probes, "./p.h"), SkippedProbeOrigin::Disk, true, &q_canon);
        assert_unlogged_mutations_keep_answers(&dir, &v, &probes, &[], run_consumer);
    }
}

/// Stability: post-parse query order and separate earlier units never change
/// `Found.identity` because `probe_file` only performs read-only lookups on
/// `SourceManager` (spec/ast.md §4.3.1, WP-5509).
#[test]
fn probe_identity_stable_across_query_order_and_separate_units() {
    let dir = ScratchDir::new("probe_identity_stability");
    let q_path = dir.write("q.h", "int inert();\n");
    let p1_path = dir.path().join("p1.h");
    let p2_path = dir.path().join("p2.h");
    std::fs::hard_link(&q_path, &p1_path).expect("hard link p1.h -> q.h");
    std::fs::hard_link(&q_path, &p2_path).expect("hard link p2.h -> q.h");

    // Unit 1 identifies `q.h` via `__has_include`.
    dir.write("unit1.cpp", "#if __has_include(\"q.h\")\n#endif\nint u1();\n");
    let argv1 = argv_cpp(&["unit1.cpp"]);
    let r1 = run_front_end("kiln++", &argv1, no_lookups_options(dir.path()), |_| ()).unwrap();
    assert_eq!(r1.errors, 0);

    // Unit 2 has two skipped arms naming hard-link aliases `p1.h` and `p2.h`
    // without identifying `q.h`. Both query orders must yield identical identities
    // (`canon(p1.h)` for `./p1.h` and `canon(p2.h)` for `./p2.h`), unaffected by
    // query order or by Unit 1.
    let u2_src = "\
#ifdef ALT1
#include \"p1.h\"
#endif
namespace n1 {
int stay1();
}
#ifdef ALT2
#include \"p2.h\"
#endif
namespace n2 {
int stay2();
}
";
    dir.write("unit2.cpp", u2_src);
    let off1 = u32::try_from(u2_src.find("int stay1();").unwrap()).unwrap();
    let off2 = u32::try_from(u2_src.find("int stay2();").unwrap()).unwrap();
    let argv2 = argv_cpp(&["-UALT1", "-UALT2", "unit2.cpp"]);

    let run_order = |first_off: u32, second_off: u32| {
        run_front_end("kiln++", &argv2, no_lookups_options(dir.path()), |fe| {
            let mf = fe.main_file.unwrap();
            let v1 = fe.placement_admissible(mf, first_off);
            let v2 = fe.placement_admissible(mf, second_off);
            ((v1, v2), fe.skipped_probes().unwrap())
        })
        .unwrap()
        .into_value()
        .unwrap()
    };

    let ((va1, va2), probes_a) = run_order(off1, off2);
    let ((vb2, vb1), probes_b) = run_order(off2, off1);
    assert!(va1.is_ok() && va2.is_ok() && vb1.is_ok() && vb2.is_ok());
    assert_eq!(probes_a, probes_b, "query order must not change skipped_probes");
    assert_sorted_unique(&probes_a);
    let p1_canon = canon_str(&p1_path);
    let p2_canon = canon_str(&p2_path);
    assert_ne!(p1_canon, p2_canon);
    assert_found(find_entry(&probes_a, "./p1.h"), SkippedProbeOrigin::Disk, true, &p1_canon);
    assert_found(find_entry(&probes_a, "./p2.h"), SkippedProbeOrigin::Disk, true, &p2_canon);
    assert_unlogged_mutations_keep_answers(&dir, &(va1, va2), &probes_a, &[], || {
        run_order(off1, off2)
    });
}
