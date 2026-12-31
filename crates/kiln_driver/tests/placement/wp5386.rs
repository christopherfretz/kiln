//! WP-5386: Rule 3 paired linkage/scope macro tables and split-cut paired
//! namespace macro tables deduplicate skipped-include rescans of the exact
//! same physical `#define` site from an already-entered header, while
//! failing closed on differing sites, differing shapes, `#undef`, command-line
//! or prefix definitions, intervening macro operations between opener and
//! closer, and unguarded re-entry.

use super::{PpRecordScope, before, scratch, with_front_end};
use kiln_driver::{
    OpeningWrapSegment, PlacementAssumptions, PlacementOptions, PlacementReason as R,
    RequalSession, SplitSide, placement_admissible_with_options, placement_hazards,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const GUARDED_EXTERN_C_H: &str = r#"#ifndef SAMPLE_EXTERN_C_H
#define SAMPLE_EXTERN_C_H

#ifdef __clang__
#define SAMPLE_STRICT_BEGIN \
  _Pragma("clang diagnostic push") \
  _Pragma("clang diagnostic error \"-Wstrict-prototypes\"")
#define SAMPLE_STRICT_END _Pragma("clang diagnostic pop")
#else
#define SAMPLE_STRICT_BEGIN
#define SAMPLE_STRICT_END
#endif

#ifdef __cplusplus
#define SAMPLE_EXTERN_C_BEGIN \
  extern "C" { \
  SAMPLE_STRICT_BEGIN
#define SAMPLE_EXTERN_C_END \
  SAMPLE_STRICT_END \
  }
#else
#define SAMPLE_EXTERN_C_BEGIN SAMPLE_STRICT_BEGIN
#define SAMPLE_EXTERN_C_END SAMPLE_STRICT_END
#endif

#endif
"#;

const UNGUARDED_EXTERN_C_H: &str = r#"#ifdef SAMPLE_USE_EXTERN_C
#define SAMPLE_EXTERN_C_BEGIN extern "C" {
#define SAMPLE_EXTERN_C_END }
#else
#define SAMPLE_EXTERN_C_BEGIN
#define SAMPLE_EXTERN_C_END
#endif
"#;

const C_API_H: &str = r#"#ifndef SAMPLE_C_API_H
#define SAMPLE_C_API_H
#include "extern_c.h"
SAMPLE_EXTERN_C_BEGIN
void sample_c_entry(void);
SAMPLE_EXTERN_C_END
#endif
"#;

const CPP_HEADER_H: &str = r#"#ifndef SAMPLE_CPP_HEADER_H
#define SAMPLE_CPP_HEADER_H
#include "c_api.h"
namespace legacy {
int stay();
int moved();
}
#endif
"#;

const GUARDED_NS_MACROS_H: &str = "#ifndef SAMPLE_NS_MACROS_H
#define SAMPLE_NS_MACROS_H
#ifdef SAMPLE_NS_ON
#define SAMPLE_NS_BEGIN namespace sub {
#define SAMPLE_NS_END }
#else
#define SAMPLE_NS_BEGIN
#define SAMPLE_NS_END
#endif
#endif
";

const UNGUARDED_NS_MACROS_H: &str = "#ifdef SAMPLE_NS_ON
#define SAMPLE_NS_BEGIN namespace sub {
#define SAMPLE_NS_END }
#else
#define SAMPLE_NS_BEGIN
#define SAMPLE_NS_END
#endif
";

fn find_file(sm: &kiln_source::SourceManager, suffix: &str) -> kiln_source::FileId {
    sm.file_ids()
        .find(|&fid| sm.file_name(fid).ends_with(suffix))
        .unwrap_or_else(|| panic!("missing file ending in {suffix}"))
}

fn find_ns_opening(ast: &kiln_ast::Ast, name: &str) -> kiln_ast::DeclId {
    ast.namespace_defs()
        .find(|def| {
            ast.decls
                .get(def.decl)
                .name()
                .as_ident()
                .is_some_and(|sym| ast.symbols().as_str(sym) == name)
        })
        .map_or_else(|| panic!("missing namespace {name}"), |def| def.decl)
}

/// Admitted twin: a live-entered guarded paired-macro header (with diagnostic
/// `_Pragma` helpers and `#ifdef __cplusplus` / `#else` arms) that is ALSO
/// transitively re-included by a skipped platform `.inc` keeps its live paired
/// macro tables intact, eliminating both `R1InactiveBranch` and the cascading
/// R4 H4 boundary gap on the C API header.
#[test]
fn wp5386_paired_macro_header_rescanned_by_skipped_include_admits() {
    let dir = scratch::scratch("wp5386-paired-admit");
    std::fs::write(dir.join("extern_c.h"), GUARDED_EXTERN_C_H).unwrap();
    std::fs::write(dir.join("c_api.h"), C_API_H).unwrap();
    std::fs::write(dir.join("cpp_header.h"), CPP_HEADER_H).unwrap();
    std::fs::write(dir.join("win_platform.inc"), "#include \"extern_c.h\"\n").unwrap();

    let src = r#"#include "cpp_header.h"
#ifdef _WIN32
#include "win_platform.inc"
#endif
"#;
    let popts = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    for compat in COMPATS {
        with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
            let hdr = find_file(u.sm, "cpp_header.h");
            let cut = u32::try_from(before(CPP_HEADER_H, "int moved")).unwrap();
            let ev = placement_admissible_with_options(u.ast, u.sm, u.pp, hdr, cut, &popts)
                .unwrap_or_else(|err| {
                    panic!("{compat}: skipped rescan of guarded paired header should admit, got {err:?}")
                });
            assert!(
                ev.assumptions.contains(PlacementAssumptions::R1_PAIRED_CHAINS),
                "{compat}: expected R1_PAIRED_CHAINS assumption, got {:?}",
                ev.assumptions
            );
            assert!(
                ev.assumptions.contains(PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO),
                "{compat}: expected R2_HEAD_NEUTRAL_MACRO assumption, got {:?}",
                ev.assumptions
            );
            let hr = placement_hazards(u.ast, u.sm, u.pp, hdr, cut, &popts);
            assert!(hr.verdict.is_ok(), "{compat}: hazards verdict must agree: {:?}", hr.verdict);
        });
    }
}

/// Refused controls for paired macros: a skipped `.inc` defining the opener or
/// closer at a DIFFERENT physical site (even with a different body), `#undef`ing
/// the opener/closer, or command-line (`-D`) / `-include` prefix definitions
/// must still clear the paired macro table fail-closed.
#[test]
fn wp5386_paired_macro_skipped_different_site_undef_cmdline_prefix_refuses() {
    let popts = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    // (a) Skipped `.inc` redefines `SAMPLE_EXTERN_C_BEGIN` at a different site/body.
    {
        let dir = scratch::scratch("wp5386-paired-diff-site");
        std::fs::write(dir.join("extern_c.h"), GUARDED_EXTERN_C_H).unwrap();
        std::fs::write(dir.join("c_api.h"), C_API_H).unwrap();
        std::fs::write(dir.join("cpp_header.h"), CPP_HEADER_H).unwrap();
        std::fs::write(
            dir.join("win_redef.inc"),
            "#define SAMPLE_EXTERN_C_BEGIN extern \"C\" { extern \"C\" {\n",
        )
        .unwrap();
        let src = r#"#include "cpp_header.h"
#ifdef _WIN32
#include "win_redef.inc"
#endif
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
                let hdr = find_file(u.sm, "cpp_header.h");
                let cut = u32::try_from(before(CPP_HEADER_H, "int moved")).unwrap();
                let res = placement_admissible_with_options(u.ast, u.sm, u.pp, hdr, cut, &popts);
                assert!(
                    res.is_err(),
                    "{compat}: skipped `.inc` defining opener at a different site must refuse, got {res:?}"
                );
            });
        }
    }

    // (b) Skipped `.inc` `#undef`s `SAMPLE_EXTERN_C_BEGIN`.
    {
        let dir = scratch::scratch("wp5386-paired-undef");
        std::fs::write(dir.join("extern_c.h"), GUARDED_EXTERN_C_H).unwrap();
        std::fs::write(dir.join("c_api.h"), C_API_H).unwrap();
        std::fs::write(dir.join("cpp_header.h"), CPP_HEADER_H).unwrap();
        std::fs::write(dir.join("win_undef.inc"), "#undef SAMPLE_EXTERN_C_BEGIN\n").unwrap();
        let src = r#"#include "cpp_header.h"
#ifdef _WIN32
#include "win_undef.inc"
#endif
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
                let hdr = find_file(u.sm, "cpp_header.h");
                let cut = u32::try_from(before(CPP_HEADER_H, "int moved")).unwrap();
                let res = placement_admissible_with_options(u.ast, u.sm, u.pp, hdr, cut, &popts);
                assert!(
                    res.is_err(),
                    "{compat}: skipped `.inc` #undefing opener must refuse, got {res:?}"
                );
            });
        }
    }

    // (c) `-D` command-line definition and `-include` prefix definition must refuse.
    {
        let dir = scratch::scratch("wp5386-paired-cmdline-prefix");
        std::fs::write(dir.join("extern_c.h"), GUARDED_EXTERN_C_H).unwrap();
        std::fs::write(dir.join("prefix.h"), "#define SAMPLE_EXTERN_C_BEGIN\n").unwrap();
        let src = r#"#include "extern_c.h"
SAMPLE_EXTERN_C_BEGIN
void sample_c_entry(void);
SAMPLE_EXTERN_C_END
namespace legacy {
int stay();
int moved();
}
"#;
        let prefix_path = dir.join("prefix.h").to_string_lossy().into_owned();
        for compat in COMPATS {
            with_front_end(
                &dir,
                compat,
                &["-DSAMPLE_EXTERN_C_BEGIN="],
                src,
                PpRecordScope::Full,
                |u| {
                    let cut = u32::try_from(before(src, "int moved")).unwrap();
                    let res =
                        placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &popts);
                    assert!(
                        res.is_err(),
                        "{compat}: -D cmdline definition of paired opener must refuse, got {res:?}"
                    );
                },
            );
            with_front_end(
                &dir,
                compat,
                &["-include", &prefix_path],
                src,
                PpRecordScope::Full,
                |u| {
                    let cut = u32::try_from(before(src, "int moved")).unwrap();
                    let res =
                        placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &popts);
                    assert!(
                        res.is_err(),
                        "{compat}: -include prefix definition of paired opener must refuse, got {res:?}"
                    );
                },
            );
        }
    }
}

/// Refused controls for intervening macro operations and unguarded re-entry:
/// 1. A skipped `#include` between `BEGIN` and `END` that re-enters the paired
///    macro header taints `PendingPair::Macro` via `note_macro_op` and refuses.
/// 2. An unguarded header re-entered live under a flipped arm refuses.
/// 3. An unguarded header entered live before `BEGIN` and re-entered via a
///    skipped `#include` between `BEGIN` and `END` under a flipped arm refuses.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5386_paired_macro_between_taint_and_unguarded_reentry_refuses() {
    let off = PlacementOptions::off();
    let a5_a6 = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    // (a) Skipped `#include` between `BEGIN` and `END` touching the paired
    // opener/closer (guarded header, pins `PendingPair::Macro::note_macro_op`).
    {
        let dir = scratch::scratch("wp5386-between-taint");
        std::fs::write(dir.join("extern_c.h"), GUARDED_EXTERN_C_H).unwrap();
        let src = r#"#include "extern_c.h"
SAMPLE_EXTERN_C_BEGIN
void sample_c_entry(void);
#ifdef _WIN32
#include "extern_c.h"
#endif
SAMPLE_EXTERN_C_END
namespace legacy {
int stay();
int moved();
}
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
                let cut = u32::try_from(before(src, "int moved")).unwrap();
                for (label, popts) in [("off", &off), ("a5+a6", &a5_a6)] {
                    let res =
                        placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, popts);
                    assert!(
                        matches!(res, Err(R::ConditionalArmChangesScope { .. })),
                        "{compat} ({label}): skipped #include touching paired opener/closer between BEGIN and END must refuse, got {res:?}"
                    );
                }
            });
        }
    }

    // (b) Same header WITHOUT an include guard, re-entered live under a
    // flipped `#ifdef SAMPLE_USE_EXTERN_C` arm.
    {
        let dir = scratch::scratch("wp5386-unguarded-live");
        std::fs::write(dir.join("extern_c_unguarded.h"), UNGUARDED_EXTERN_C_H).unwrap();
        let src = r#"#define SAMPLE_USE_EXTERN_C 1
#include "extern_c_unguarded.h"
SAMPLE_EXTERN_C_BEGIN
void sample_c_entry(void);
SAMPLE_EXTERN_C_END
#undef SAMPLE_USE_EXTERN_C
#include "extern_c_unguarded.h"
namespace legacy {
int stay();
int moved();
}
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
                let cut = u32::try_from(before(src, "int moved")).unwrap();
                for (label, popts) in [("off", &off), ("a5+a6", &a5_a6)] {
                    let res =
                        placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, popts);
                    assert!(
                        res.is_err(),
                        "{compat} ({label}): unguarded header re-entered live under a flipped arm must refuse, got {res:?}"
                    );
                }
            });
        }
    }

    // (c) Same header WITHOUT an include guard, entered live before `BEGIN` and
    // re-entered via a skipped `#include` between `BEGIN` and `END` after
    // flipping `SAMPLE_USE_EXTERN_C`. Under Rule 3 (`PlacementOptions::off()`),
    // `PendingPair::Macro::note_macro_op` must refuse; under A6, certification
    // is possible only by receipting the `#ifdef SAMPLE_ALT` arm + skipped
    // `#include` (never via `R1_PAIRED_CHAINS`).
    {
        let dir = scratch::scratch("wp5386-unguarded-between");
        std::fs::write(dir.join("extern_c_unguarded.h"), UNGUARDED_EXTERN_C_H).unwrap();
        let src = r#"#define SAMPLE_USE_EXTERN_C 1
#include "extern_c_unguarded.h"
SAMPLE_EXTERN_C_BEGIN
void sample_c_entry(void);
#ifdef SAMPLE_ALT
#undef SAMPLE_USE_EXTERN_C
#include "extern_c_unguarded.h"
#endif
SAMPLE_EXTERN_C_END
namespace legacy {
int stay();
int moved();
}
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
                let cut = u32::try_from(before(src, "int moved")).unwrap();
                let res_off =
                    placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &off);
                assert!(
                    res_off.is_err(),
                    "{compat}: unguarded header re-entered via skipped #include between BEGIN and END must refuse under Rule 3, got {res_off:?}"
                );
                let res_a6 =
                    placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &a5_a6);
                if let Ok(ev) = res_a6 {
                    assert!(
                        !ev.assumptions.contains(PlacementAssumptions::R1_PAIRED_CHAINS),
                        "{compat}: must not certify via R1_PAIRED_CHAINS when tainted between BEGIN and END"
                    );
                    assert!(
                        ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                        "{compat}: A6-only path must carry observed-arm receipts"
                    );
                }
            });
        }
    }
}

/// Split-cut paired namespace macro tables (`record_split_def_site`):
/// - Admits when a guarded `ns_macros.h` is entered live and also rescanned by
///   a skipped `.inc`.
/// - Refuses when the rescanned `ns_macros.h` lacks an include guard / `#pragma
///   once` shield (even when the skipped `.inc` lies after the split cut).
/// - Refuses when a skipped `.inc` defines `SAMPLE_NS_BEGIN` at a different
///   physical site or `#undef`s it.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5386_split_macro_header_rescanned_by_skipped_include_admits_and_controls() {
    let popts = PlacementOptions::off();

    let run_split = |dir: &std::path::Path, src: &str, expect_ok: bool, label: &str| {
        let cpp = dir.join("unit.cpp");
        std::fs::write(&cpp, src).unwrap();
        for compat in COMPATS {
            let mut opts = kiln_driver::front_end::FrontEndOptions::default();
            opts.working_directory = Some(dir.to_path_buf());
            opts.pp_record = true;
            opts.pp_record_scope = PpRecordScope::Full;
            opts.decl_extents = true;
            opts.written_refs = true;
            let argv = vec![
                "-std=c++20".to_owned(),
                compat.to_owned(),
                "-I".to_owned(),
                dir.to_string_lossy().into_owned(),
                "-DSAMPLE_NS_ON".to_owned(),
                "-fsyntax-only".to_owned(),
                "unit.cpp".to_owned(),
            ];
            let report = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
                super::wp6968::front(fe);
                let root = find_ns_opening(fe.ast, "legacy");
                let sub = find_ns_opening(fe.ast, "sub");
                let main = fe.main_file.unwrap();
                let root_kw =
                    fe.ast.namespace_defs().find(|d| d.decl == root).unwrap().namespace_kw;
                let (base, _) = fe.sm.entry_bounds(root_kw).unwrap();
                let cut_off = u32::try_from(before(src, "int moved")).unwrap();
                let cut_loc = base.with_offset(cut_off);
                let _ = main;
                let segments = [
                    OpeningWrapSegment {
                        opening: root,
                        start: None,
                        end: Some(cut_loc),
                        side: SplitSide::Retained,
                    },
                    OpeningWrapSegment {
                        opening: root,
                        start: Some(cut_loc),
                        end: None,
                        side: SplitSide::Moved,
                    },
                    OpeningWrapSegment {
                        opening: sub,
                        start: None,
                        end: Some(cut_loc),
                        side: SplitSide::Retained,
                    },
                    OpeningWrapSegment {
                        opening: sub,
                        start: Some(cut_loc),
                        end: None,
                        side: SplitSide::Moved,
                    },
                ];
                let new_root = fe.ast.symbols().intern("modern");
                let res = RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root, sub],
                    &segments,
                    new_root,
                    &[],
                    &popts,
                );
                if expect_ok {
                    let session = res.unwrap_or_else(|err| {
                        panic!("{compat} {label}: expected split session Ok, got {err:?}")
                    });
                    let chain = session.split_reopen_chain(cut_loc).unwrap();
                    assert_eq!(chain.groups[1].opener_macro.as_deref(), Some("SAMPLE_NS_BEGIN"));
                    assert_eq!(chain.groups[1].closer_macro.as_deref(), Some("SAMPLE_NS_END"));
                } else {
                    assert!(res.is_err(), "{compat} {label}: expected split session Err, got Ok");
                }
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{compat} {label}: {:?}", report.first_error);
        }
    };

    let split_src = |inc_name: &str| {
        format!(
            r#"#include "ns_macros.h"
namespace legacy {{
SAMPLE_NS_BEGIN
int stay();
int moved();
SAMPLE_NS_END
}}
#ifdef _WIN32
#include "{inc_name}"
#endif
"#
        )
    };

    // (a) Guarded header rescanned by skipped `.inc` -> admits.
    {
        let dir = scratch::scratch("wp5386-split-admit");
        std::fs::write(dir.join("ns_macros.h"), GUARDED_NS_MACROS_H).unwrap();
        std::fs::write(dir.join("win_ns.inc"), "#include \"ns_macros.h\"\n").unwrap();
        run_split(&dir, &split_src("win_ns.inc"), true, "guarded-rescan");
    }

    // (b) Unguarded header rescanned by skipped `.inc` -> refuses (`shield_at` required).
    {
        let dir = scratch::scratch("wp5386-split-unguarded");
        std::fs::write(dir.join("ns_macros.h"), UNGUARDED_NS_MACROS_H).unwrap();
        std::fs::write(dir.join("win_ns.inc"), "#include \"ns_macros.h\"\n").unwrap();
        run_split(&dir, &split_src("win_ns.inc"), false, "unguarded-rescan");
    }

    // (c) Skipped `.inc` redefining `SAMPLE_NS_BEGIN` at a different site -> refuses.
    {
        let dir = scratch::scratch("wp5386-split-diff-site");
        std::fs::write(dir.join("ns_macros.h"), GUARDED_NS_MACROS_H).unwrap();
        std::fs::write(dir.join("win_redef.inc"), "#define SAMPLE_NS_BEGIN namespace sub {\n")
            .unwrap();
        run_split(&dir, &split_src("win_redef.inc"), false, "different-site");
    }

    // (d) Skipped `.inc` `#undef`ing `SAMPLE_NS_BEGIN` -> refuses.
    {
        let dir = scratch::scratch("wp5386-split-undef");
        std::fs::write(dir.join("ns_macros.h"), GUARDED_NS_MACROS_H).unwrap();
        std::fs::write(dir.join("win_undef.inc"), "#undef SAMPLE_NS_BEGIN\n").unwrap();
        run_split(&dir, &split_src("win_undef.inc"), false, "undef");
    }
}
