//! WP-5305: Rule E A6-sound include guard shields and `SkippedGroup` refusal
//! pins (spec/ast.md §4.3.1 step 1 and step 7).

use std::collections::BTreeSet;

use kiln_pp::CondOutcome;

use super::{
    AssumedObservedArms, FileId, PlacementAssumptions, PlacementOptions, PpRecordScope, R, Unit,
    WaivedArmTarget, before, scratch, with_front_end,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

fn byte_range(start: usize, text: &str) -> (u32, u32) {
    (u32::try_from(start).unwrap(), u32::try_from(start + text.len()).unwrap())
}

fn cond_arm(
    u: &Unit<'_>,
    file: FileId,
    chain_id: u32,
    arm_index: u32,
    src: &str,
    text: &str,
) -> WaivedArmTarget {
    WaivedArmTarget::ConditionalArm {
        file: u.sm.file_name(file).to_owned(),
        chain_id,
        arm_index,
        byte_range: byte_range(before(src, text), text),
        condition_text: text.to_owned(),
    }
}

fn implicit_else_arm(
    u: &Unit<'_>,
    file: FileId,
    chain_id: u32,
    arm_index: u32,
    src: &str,
    endif_line: &str,
) -> WaivedArmTarget {
    WaivedArmTarget::ConditionalArm {
        file: u.sm.file_name(file).to_owned(),
        chain_id,
        arm_index,
        byte_range: byte_range(before(src, endif_line), endif_line),
        condition_text: "implicit #else".to_owned(),
    }
}

fn skipped_inc_arm(
    u: &Unit<'_>,
    file: FileId,
    chain_id: u32,
    arm_index: u32,
    src: &str,
    inc_line: &str,
) -> WaivedArmTarget {
    WaivedArmTarget::SkippedInclude {
        file: u.sm.file_name(file).to_owned(),
        chain_id,
        arm_index,
        byte_range: byte_range(before(src, inc_line), inc_line),
        include_text: inc_line.to_owned(),
    }
}

/// Platform-gated guarded header chain (`#ifdef LLVM_ON_UNIX` -> `Unix/Program.inc`
/// -> `DenseMap.h` -> `MemAlloc.h`, followed by a live guard-skipped re-include
/// of `MemAlloc.h` in `AllocatorBase.h` and a skipped `#ifdef _WIN32` branch).
///
/// With A6 OFF, Rule E must refuse `ConditionalEntry` on `MemAlloc.h`.
/// With A6 ON, `MemAlloc.h`'s A4-confirmed include guard acts as an A6-sound
/// shield (`E2`) and `DenseMap.h`'s A6-sound guard is recognized without
/// spuriously listing `DenseMap.h`'s include guard in `AssumedObservedArms`.
#[test]
fn wp5305_rule_e_a6_guard_shield_platform_chain() {
    let dir = scratch::scratch("wp5305-rule-e-platform-chain");
    std::fs::create_dir_all(dir.join("Unix")).unwrap();
    std::fs::create_dir_all(dir.join("Windows")).unwrap();

    let mem_alloc = "\
#ifndef WP5305_MEMALLOC_H
#define WP5305_MEMALLOC_H
namespace demo {
void *safe_alloc(int n);
void safe_free(void *p);
}
#endif
";
    let dense_map = "\
#ifndef WP5305_DENSEMAP_H
#define WP5305_DENSEMAP_H
#include \"MemAlloc.h\"
namespace demo { struct DenseMap {}; }
#endif
";
    let alloc_base = "\
#ifndef WP5305_ALLOCATOR_BASE_H
#define WP5305_ALLOCATOR_BASE_H
#include \"MemAlloc.h\"
namespace demo { struct AllocBase {}; }
#endif
";
    let unix_inc = "\
#include \"DenseMap.h\"
#include \"AllocatorBase.h\"
";
    let win_no_mem = "namespace demo { int win_only(); }\n";
    let win_with_mem = "#include \"MemAlloc.h\"\nnamespace demo { int win_only(); }\n";
    let src = "\
#ifdef LLVM_ON_UNIX
#include \"Unix/Program.inc\"
#endif // unix
#ifdef _WIN32
#include \"Windows/Program.inc\"
#endif // win
";

    std::fs::write(dir.join("MemAlloc.h"), mem_alloc).unwrap();
    std::fs::write(dir.join("DenseMap.h"), dense_map).unwrap();
    std::fs::write(dir.join("AllocatorBase.h"), alloc_base).unwrap();
    std::fs::write(dir.join("Unix/Program.inc"), unix_inc).unwrap();

    let cut = before(mem_alloc, "void safe_free(void *p);");
    let flags = ["-std=c++17", "-DLLVM_ON_UNIX", "-U_WIN32"];
    let a6_off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();

    // Case 1: skipped Windows branch does not include MemAlloc.h -> ONLY
    // `unit.cpp`'s `#ifdef LLVM_ON_UNIX` implicit `#else` is waived (zero
    // spurious intermediate include-guard arms from `DenseMap.h`).
    std::fs::write(dir.join("Windows/Program.inc"), win_no_mem).unwrap();
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
            let mem_file = u.file("MemAlloc.h");
            assert_eq!(
                u.check_opts(mem_file, cut, &a6_off),
                Err(R::ConditionalEntry { file: mem_file }),
                "{compat} A6 OFF must refuse ConditionalEntry on MemAlloc.h"
            );
            let ev = u.check_opts(mem_file, cut, &a6_on).unwrap();
            assert_eq!(ev.placement.opening, u.ns("demo"));
            assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
            let expected =
                BTreeSet::from([implicit_else_arm(&u, u.main, 0, 1, src, "#endif // unix")]);
            assert_eq!(
                ev.assumed_observed_arms,
                AssumedObservedArms::Known(expected),
                "{compat} must waive only the platform #ifdef implicit #else, not intermediate include guards"
            );
        });
    }

    // Case 2: skipped Windows branch also includes MemAlloc.h -> the skipped
    // `#ifdef _WIN32` arm and skipped `#include "Windows/Program.inc"` site are
    // recorded alongside `#ifdef LLVM_ON_UNIX`'s implicit `#else`.
    std::fs::write(dir.join("Windows/Program.inc"), win_with_mem).unwrap();
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
            let mem_file = u.file("MemAlloc.h");
            assert_eq!(
                u.check_opts(mem_file, cut, &a6_off),
                Err(R::ConditionalEntry { file: mem_file }),
                "{compat} A6 OFF must refuse ConditionalEntry when Windows branch also includes MemAlloc.h"
            );
            let ev = u.check_opts(mem_file, cut, &a6_on).unwrap();
            assert_eq!(ev.placement.opening, u.ns("demo"));
            assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
            let expected = BTreeSet::from([
                implicit_else_arm(&u, u.main, 0, 1, src, "#endif // unix"),
                cond_arm(&u, u.main, 1, 0, src, "#ifdef _WIN32"),
                skipped_inc_arm(&u, u.main, 1, 0, src, "#include \"Windows/Program.inc\""),
            ]);
            assert_eq!(
                ev.assumed_observed_arms,
                AssumedObservedArms::Known(expected),
                "{compat} must record both platform conditional and skipped Windows include"
            );
        });
    }
}

/// Deep guarded chain under `#ifdef LLVM_ON_UNIX` preceded by an earlier
/// skipped `#ifndef NDEBUG` `#include "raw_ostream.h"` that reaches the target
/// header before the live entry (`Memory.cpp` shape for `SwapByteOrder.h -> bit.h`
/// and `Process.h -> Error.h -> Debug.h`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5305_rule_e_a6_guard_shield_earlier_skipped_and_deep_chain() {
    let dir = scratch::scratch("wp5305-rule-e-memory-shape");
    std::fs::create_dir_all(dir.join("Unix")).unwrap();
    std::fs::create_dir_all(dir.join("Windows")).unwrap();

    let bit_h = "\
#ifndef WP5305_BIT_H
#define WP5305_BIT_H
namespace demo {
int bit_a();
int bit_b();
}
#endif
";
    let swap_h = "\
#ifndef WP5305_SWAP_H
#define WP5305_SWAP_H
#include \"bit.h\"
namespace demo { int swap_x(); }
#endif
";
    let debug_h = "\
#ifndef WP5305_DEBUG_H
#define WP5305_DEBUG_H
namespace demo {
int dbg_a();
int dbg_b();
}
#endif
";
    let error_h = "\
#ifndef WP5305_ERROR_H
#define WP5305_ERROR_H
#include \"Debug.h\"
namespace demo { int err_x(); }
#endif
";
    let process_h = "\
#ifndef WP5305_PROCESS_H
#define WP5305_PROCESS_H
#include \"Error.h\"
namespace demo { int proc_x(); }
#endif
";
    let fs_h = "\
#ifndef WP5305_FS_H
#define WP5305_FS_H
#include \"Error.h\"
#include \"bit.h\"
#include \"SwapByteOrder.h\"
namespace demo { int fs_x(); }
#endif
";
    let raw_ostream_h = "\
#ifndef WP5305_RAW_OSTREAM_H
#define WP5305_RAW_OSTREAM_H
#include \"bit.h\"
namespace demo { int raw_x(); }
#endif
";
    let unix_h = "\
#ifndef WP5305_UNIX_H
#define WP5305_UNIX_H
#include \"SwapByteOrder.h\"
#endif
";
    let unix_mem = "\
#include \"Unix.h\"
#include \"Process.h\"
#include \"FileSystem.h\"
";
    let win_mem = "namespace demo { int win_mem(); }\n";
    let src = "\
#ifndef NDEBUG
#include \"raw_ostream.h\"
#endif // ndebug
#ifdef LLVM_ON_UNIX
#include \"Unix/Memory.inc\"
#endif // unix
#ifdef _WIN32
#include \"Windows/Memory.inc\"
#endif // win
";

    std::fs::write(dir.join("bit.h"), bit_h).unwrap();
    std::fs::write(dir.join("SwapByteOrder.h"), swap_h).unwrap();
    std::fs::write(dir.join("Debug.h"), debug_h).unwrap();
    std::fs::write(dir.join("Error.h"), error_h).unwrap();
    std::fs::write(dir.join("Process.h"), process_h).unwrap();
    std::fs::write(dir.join("FileSystem.h"), fs_h).unwrap();
    std::fs::write(dir.join("raw_ostream.h"), raw_ostream_h).unwrap();
    std::fs::write(dir.join("Unix.h"), unix_h).unwrap();
    std::fs::write(dir.join("Unix/Memory.inc"), unix_mem).unwrap();
    std::fs::write(dir.join("Windows/Memory.inc"), win_mem).unwrap();

    let bit_cut = before(bit_h, "int bit_b();");
    let dbg_cut = before(debug_h, "int dbg_b();");
    let flags = ["-std=c++17", "-DNDEBUG", "-DLLVM_ON_UNIX", "-U_WIN32"];
    let a6_off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();

    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
            let bit_file = u.file("bit.h");
            let dbg_file = u.file("Debug.h");
            let err_file = u.file("Error.h");

            // 1. Cut in `bit.h`: preceded by skipped `#ifndef NDEBUG` reaching `bit.h`,
            //    entered through `Unix/Memory.inc -> Unix.h -> SwapByteOrder.h -> bit.h`,
            //    and later guard-skipped in `FileSystem.h`.
            assert_eq!(
                u.check_opts(bit_file, bit_cut, &a6_off),
                Err(R::ConditionalEntry { file: bit_file }),
                "{compat} bit.h A6 OFF must refuse"
            );
            let bit_ev = u.check_opts(bit_file, bit_cut, &a6_on).unwrap();
            assert_eq!(bit_ev.placement.opening, u.ns("demo"));
            assert!(bit_ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
            let expected_bit = BTreeSet::from([
                cond_arm(&u, u.main, 0, 0, src, "#ifndef NDEBUG"),
                skipped_inc_arm(&u, u.main, 0, 0, src, "#include \"raw_ostream.h\""),
                implicit_else_arm(&u, u.main, 1, 1, src, "#endif // unix"),
            ]);
            assert_eq!(
                bit_ev.assumed_observed_arms,
                AssumedObservedArms::Known(expected_bit),
                "{compat} bit.h must waive earlier skipped raw_ostream.h and platform #ifdef only"
            );

            // 2. Cut in `Debug.h`: `Debug.h` itself has no second include, while its
            //    parent `Error.h` (`Process.h` -> `Error.h`) has a later live
            //    guard-skipped re-include in `FileSystem.h`.
            assert_eq!(
                u.check_opts(dbg_file, dbg_cut, &a6_off),
                Err(R::ConditionalEntry { file: err_file }),
                "{compat} Debug.h A6 OFF must refuse on intermediate Error.h"
            );
            let dbg_ev = u.check_opts(dbg_file, dbg_cut, &a6_on).unwrap();
            assert_eq!(u.name(Some(dbg_ev.placement.opening)), Some("demo"));
            assert!(dbg_ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
            let expected_dbg =
                BTreeSet::from([implicit_else_arm(&u, u.main, 1, 1, src, "#endif // unix")]);
            assert_eq!(
                dbg_ev.assumed_observed_arms,
                AssumedObservedArms::Known(expected_dbg),
                "{compat} Debug.h must waive only platform #ifdef via Error.h's A6 shield"
            );
        });
    }
}

/// Platform-gated guarded header followed by a live open macro-form `#include`
/// (`Signals.cpp` shape: `#ifdef LLVM_ON_UNIX` -> `Unix/Signals.inc` ->
/// `Demangle.h` and `Mutex.h -> Threading.h`, followed by `#include BACKTRACE_HEADER`).
///
/// When `#include BACKTRACE_HEADER` comes AFTER the guarded header's `#define`,
/// the A6-sound guard shields the leaf and advances Rule E's horizon before the
/// open site (certifying under A6 ON, refusing under A6 OFF).
/// Refused twin: when `#include BACKTRACE_HEADER` precedes the guarded header,
/// E3 fails and BOTH A6 OFF and A6 ON must refuse `ConditionalEntry`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5305_rule_e_a6_guard_shield_later_open_macro_include() {
    let dir = scratch::scratch("wp5305-rule-e-signals-shape");
    std::fs::create_dir_all(dir.join("Unix")).unwrap();

    let config_h = "\
#ifndef WP5305_CONFIG_H
#define WP5305_CONFIG_H
#define HAVE_BACKTRACE 1
#define BACKTRACE_HEADER \"bt_stub.h\"
#endif
";
    let bt_stub = "int bt_stub();\n";
    let demangle_h = "\
#ifndef WP5305_DEMANGLE_H
#define WP5305_DEMANGLE_H
namespace demo {
int demangle_a();
int demangle_b();
}
#endif
";
    let threading_h = "\
#ifndef WP5305_THREADING_H
#define WP5305_THREADING_H
namespace demo {
int thread_a();
int thread_b();
}
#endif
";
    let mutex_h = "\
#ifndef WP5305_MUTEX_H
#define WP5305_MUTEX_H
#include \"Threading.h\"
namespace demo { struct Mutex {}; }
#endif
";
    let signals_after = "\
#include \"config.h\"
#include \"Demangle.h\"
#include \"Mutex.h\"
#ifdef HAVE_BACKTRACE
#include BACKTRACE_HEADER
#endif // bt
";
    let signals_before = "\
#include \"config.h\"
#ifdef HAVE_BACKTRACE
#include BACKTRACE_HEADER
#endif // bt
#include \"Demangle.h\"
#include \"Mutex.h\"
";
    let src = "\
#ifdef LLVM_ON_UNIX
#include \"Unix/Signals.inc\"
#endif // unix
";

    std::fs::write(dir.join("config.h"), config_h).unwrap();
    std::fs::write(dir.join("bt_stub.h"), bt_stub).unwrap();
    std::fs::write(dir.join("Demangle.h"), demangle_h).unwrap();
    std::fs::write(dir.join("Threading.h"), threading_h).unwrap();
    std::fs::write(dir.join("Mutex.h"), mutex_h).unwrap();

    let dem_cut = before(demangle_h, "int demangle_b();");
    let thr_cut = before(threading_h, "int thread_b();");
    let flags = ["-std=c++17", "-DLLVM_ON_UNIX"];
    let a6_off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();

    // Positive: live open `#include BACKTRACE_HEADER` lies strictly AFTER both
    // `Demangle.h` and `Threading.h` shields -> A6 OFF refuses, A6 ON certifies.
    std::fs::write(dir.join("Unix/Signals.inc"), signals_after).unwrap();
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
            let dem_file = u.file("Demangle.h");
            let thr_file = u.file("Threading.h");
            let expected =
                BTreeSet::from([implicit_else_arm(&u, u.main, 0, 1, src, "#endif // unix")]);

            assert_eq!(
                u.check_opts(dem_file, dem_cut, &a6_off),
                Err(R::ConditionalEntry { file: dem_file }),
                "{compat} Demangle.h A6 OFF must refuse"
            );
            let dem_ev = u.check_opts(dem_file, dem_cut, &a6_on).unwrap();
            assert_eq!(dem_ev.placement.opening, u.ns("demo"));
            assert_eq!(
                dem_ev.assumed_observed_arms,
                AssumedObservedArms::Known(expected.clone()),
                "{compat} Demangle.h A6 ON must waive only #ifdef LLVM_ON_UNIX implicit #else"
            );

            assert_eq!(
                u.check_opts(thr_file, thr_cut, &a6_off),
                Err(R::ConditionalEntry { file: thr_file }),
                "{compat} Threading.h A6 OFF must refuse"
            );
            let thr_ev = u.check_opts(thr_file, thr_cut, &a6_on).unwrap();
            assert_eq!(u.name(Some(thr_ev.placement.opening)), Some("demo"));
            assert_eq!(
                thr_ev.assumed_observed_arms,
                AssumedObservedArms::Known(expected),
                "{compat} Threading.h A6 ON must waive only #ifdef LLVM_ON_UNIX implicit #else"
            );
        });
    }

    // Refused twin: live open `#include BACKTRACE_HEADER` precedes `Demangle.h`
    // and `Threading.h` -> E3 fails; BOTH A6 OFF and A6 ON MUST refuse.
    std::fs::write(dir.join("Unix/Signals.inc"), signals_before).unwrap();
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
            let dem_file = u.file("Demangle.h");
            let thr_file = u.file("Threading.h");
            assert_eq!(
                u.check_opts(dem_file, dem_cut, &a6_off),
                Err(R::ConditionalEntry { file: dem_file }),
                "{compat} earlier open macro include must refuse Demangle.h (A6 OFF)"
            );
            assert_eq!(
                u.check_opts(dem_file, dem_cut, &a6_on),
                Err(R::ConditionalEntry { file: dem_file }),
                "{compat} earlier open macro include must refuse Demangle.h (A6 ON)"
            );
            assert_eq!(
                u.check_opts(thr_file, thr_cut, &a6_off),
                Err(R::ConditionalEntry { file: thr_file }),
                "{compat} earlier open macro include must refuse Threading.h (A6 OFF)"
            );
            assert_eq!(
                u.check_opts(thr_file, thr_cut, &a6_on),
                Err(R::ConditionalEntry { file: thr_file }),
                "{compat} earlier open macro include must refuse Threading.h (A6 ON)"
            );
        });
    }
}

/// Adversarial fail-closed twins for Rule E A6-sound include guard shields.
/// Every violation of the A6-guard soundness preconditions must refuse
/// `ConditionalEntry` even with A6 ON, while a non-live skipped `#undef` of a
/// guard macro is waived under A6 ON with that non-live arm explicitly recorded.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5305_rule_e_a6_guard_shield_refused_adversarial_twins() {
    let a6_off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();
    let flags = ["-std=c++17", "-DLLVM_ON_UNIX"];

    let clean_leaf = "\
#ifndef WP5305_LEAF_H
#define WP5305_LEAF_H
namespace demo {
int leaf_a();
int leaf_b();
}
#endif
";
    let leaf_cut = before(clean_leaf, "int leaf_b();");

    // 1. Live `#undef` of the guard macro -> `live_unstable_evidence` -> refuses A6 ON.
    {
        let dir = scratch::scratch("wp5305-twin-live-undef");
        std::fs::write(dir.join("leaf.h"), clean_leaf).unwrap();
        let src = "\
#ifdef LLVM_ON_UNIX
#include \"leaf.h\"
#include \"leaf.h\"
#undef WP5305_LEAF_H
#endif
";
        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
                let f = u.file("leaf.h");
                assert_eq!(
                    u.check_opts(f, leaf_cut, &a6_off),
                    Err(R::ConditionalEntry { file: f })
                );
                assert_eq!(
                    u.check_opts(f, leaf_cut, &a6_on),
                    Err(R::ConditionalEntry { file: f }),
                    "{compat} live #undef of guard macro must refuse even with A6 ON"
                );
            });
        }
    }

    // 2. Second `#define` of the guard macro at another physical site (even in a
    //    skipped arm) -> `multiple_def_sites` -> refuses A6 ON.
    {
        let dir = scratch::scratch("wp5305-twin-dup-def");
        std::fs::write(dir.join("leaf.h"), clean_leaf).unwrap();
        let src = "\
#ifdef NEVER_SET
#define WP5305_LEAF_H
#endif
#ifdef LLVM_ON_UNIX
#include \"leaf.h\"
#include \"leaf.h\"
#endif
";
        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
                let f = u.file("leaf.h");
                assert_eq!(
                    u.check_opts(f, leaf_cut, &a6_on),
                    Err(R::ConditionalEntry { file: f }),
                    "{compat} second #define site for guard macro must refuse even with A6 ON"
                );
            });
        }
    }

    // 3. Guard macro tested in a non-guard `#ifdef` (`is_open`) -> refuses A6 ON.
    {
        let dir = scratch::scratch("wp5305-twin-open-guard");
        std::fs::write(dir.join("leaf.h"), clean_leaf).unwrap();
        let src = "\
#ifdef LLVM_ON_UNIX
#include \"leaf.h\"
#include \"leaf.h\"
#ifdef WP5305_LEAF_H
int tested_guard();
#endif
#endif
";
        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
                let f = u.file("leaf.h");
                assert_eq!(
                    u.check_opts(f, leaf_cut, &a6_on),
                    Err(R::ConditionalEntry { file: f }),
                    "{compat} non-guard #ifdef test of guard macro must refuse even with A6 ON"
                );
            });
        }
    }

    // 4. Non-empty guard macro (`#define WP5305_LEAF_H 1`) -> unconfirmed guard -> refuses A6 ON.
    {
        let dir = scratch::scratch("wp5305-twin-nonempty-guard");
        let nonempty_leaf = "\
#ifndef WP5305_LEAF_H
#define WP5305_LEAF_H 1
namespace demo {
int leaf_a();
int leaf_b();
}
#endif
";
        std::fs::write(dir.join("leaf.h"), nonempty_leaf).unwrap();
        let src = "\
#ifdef LLVM_ON_UNIX
#include \"leaf.h\"
#include \"leaf.h\"
#endif
";
        let cut = before(nonempty_leaf, "int leaf_b();");
        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
                let f = u.file("leaf.h");
                assert_eq!(
                    u.check_opts(f, cut, &a6_on),
                    Err(R::ConditionalEntry { file: f }),
                    "{compat} non-empty guard macro must refuse even with A6 ON"
                );
            });
        }
    }

    // 5. Guard `#define` nested inside an inner `#ifdef` (not directly in the
    //    guard group) -> `direct_guard_define_hash == None` -> refuses A6 ON.
    {
        let dir = scratch::scratch("wp5305-twin-nested-guard-def");
        let nested_leaf = "\
#ifndef WP5305_LEAF_H
#ifdef LLVM_ON_UNIX
#define WP5305_LEAF_H
#endif
namespace demo {
int leaf_a();
int leaf_b();
}
#endif
";
        std::fs::write(dir.join("leaf.h"), nested_leaf).unwrap();
        std::fs::write(dir.join("stub.h"), "int stub();\n").unwrap();
        let src = "\
#ifdef LLVM_ON_UNIX
#define OPEN_HDR \"stub.h\"
#include \"leaf.h\"
#include OPEN_HDR
#endif
";
        let cut = before(nested_leaf, "int leaf_b();");
        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
                let f = u.file("leaf.h");
                assert_eq!(
                    u.check_opts(f, cut, &a6_on),
                    Err(R::ConditionalEntry { file: f }),
                    "{compat} nested guard #define must refuse even with A6 ON"
                );
            });
        }
    }

    // 6. Unguarded header entered under `#ifdef LLVM_ON_UNIX` with later live
    //    open macro `#include` -> no shield -> refuses A6 ON.
    {
        let dir = scratch::scratch("wp5305-twin-unguarded");
        let unguarded = "namespace demo {\nint u_a();\nint u_b();\n}\n";
        std::fs::write(dir.join("unguarded.h"), unguarded).unwrap();
        std::fs::write(dir.join("stub.h"), "int stub();\n").unwrap();
        let src = "\
#ifdef LLVM_ON_UNIX
#define OPEN_HDR \"stub.h\"
#include \"unguarded.h\"
#include OPEN_HDR
#endif
";
        let cut = before(unguarded, "int u_b();");
        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
                let f = u.file("unguarded.h");
                assert_eq!(
                    u.check_opts(f, cut, &a6_on),
                    Err(R::ConditionalEntry { file: f }),
                    "{compat} unguarded header with later open include must refuse even with A6 ON"
                );
            });
        }
    }

    // 7. Multiply-included parent header taking BOTH arms of `#ifdef LLVM_ON_UNIX`
    //    (`LiveConflict`) -> refuses A6 ON.
    {
        let dir = scratch::scratch("wp5305-twin-live-conflict");
        std::fs::write(dir.join("leaf.h"), clean_leaf).unwrap();
        let dispatch = "\
#ifdef LLVM_ON_UNIX
#include \"leaf.h\"
#endif
";
        std::fs::write(dir.join("dispatch.h"), dispatch).unwrap();
        let src = "\
#include \"dispatch.h\"
#include \"leaf.h\"
#undef LLVM_ON_UNIX
#include \"dispatch.h\"
";
        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &flags, src, PpRecordScope::Full, |u| {
                let f = u.file("leaf.h");
                assert_eq!(
                    u.check_opts(f, leaf_cut, &a6_on),
                    Err(R::ConditionalEntry { file: f }),
                    "{compat} enclosing conditional arm live elsewhere must refuse even with A6 ON"
                );
            });
        }
    }

    // 8. Non-live skipped `#undef` of the guard macro: refuses A6 OFF, certifies
    //    A6 ON while explicitly recording the non-live `#ifdef NEVER_SET` arm.
    {
        let dir = scratch::scratch("wp5305-twin-skipped-undef");
        std::fs::write(dir.join("leaf.h"), clean_leaf).unwrap();
        let src = "\
#include \"leaf.h\"
#include \"leaf.h\"
#ifdef NEVER_SET
#undef WP5305_LEAF_H
#endif
";
        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let f = u.file("leaf.h");
                assert_eq!(
                    u.check_opts(f, leaf_cut, &a6_off),
                    Err(R::ConditionalEntry { file: f }),
                    "{compat} skipped #undef of guard macro must refuse under A6 OFF"
                );
                let ev = u.check_opts(f, leaf_cut, &a6_on).unwrap();
                assert_eq!(ev.placement.opening, u.ns("demo"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                let expected =
                    BTreeSet::from([cond_arm(&u, u.main, 0, 0, src, "#ifdef NEVER_SET")]);
                assert_eq!(
                    ev.assumed_observed_arms,
                    AssumedObservedArms::Known(expected),
                    "{compat} skipped #undef of guard macro must record #ifdef NEVER_SET under A6 ON"
                );
            });
        }
    }
}

/// Guarded header chains entered through `#if !GTEST_NO_LLVM_SUPPORT` inside
/// googletest custom-printer headers (`custom/raw-ostream.h` -> `raw_os_ostream.h`
/// -> `raw_ostream.h` -> `SmallVector.h` / `StringRef.h` -> `DenseMapInfo.h`,
/// immediately followed by `#include "raw_ostream.h"`, plus
/// `custom/gtest-printers.h` -> `DenseMap.h` -> `MemAlloc.h`).
///
/// With A6 OFF, every cut refuses `ConditionalEntry`.
/// With A6 ON, every cut certifies via `shield_at_a6` and records ONLY the
/// enclosing `#if !GTEST_NO_LLVM_SUPPORT` implicit `#else` (zero spurious
/// intermediate include-guard arms).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5305_rule_e_a6_guard_shield_gtest_custom_printer_chain() {
    let dir = scratch::scratch("wp5305-rule-e-gtest-printers");
    std::fs::create_dir_all(dir.join("custom")).unwrap();

    let dense_map_info = "\
#ifndef WP5305_DENSEMAPINFO_H
#define WP5305_DENSEMAPINFO_H
namespace demo {
int dmi_a();
int dmi_b();
}
#endif
";
    let small_vector = "\
#ifndef WP5305_SMALLVECTOR_H
#define WP5305_SMALLVECTOR_H
namespace demo {
int sv_a();
int sv_b();
}
#endif
";
    let string_ref = "\
#ifndef WP5305_STRINGREF_H
#define WP5305_STRINGREF_H
#include \"DenseMapInfo.h\"
namespace demo {
int sr_a();
int sr_b();
}
#endif
";
    let raw_ostream = "\
#ifndef WP5305_RAW_OSTREAM_H
#define WP5305_RAW_OSTREAM_H
#include \"SmallVector.h\"
#include \"StringRef.h\"
namespace demo {
int os_a();
int os_b();
}
#endif
";
    let raw_os_ostream = "\
#ifndef WP5305_RAW_OS_OSTREAM_H
#define WP5305_RAW_OS_OSTREAM_H
#include \"raw_ostream.h\"
namespace demo { int ros_x(); }
#endif
";
    let mem_alloc = "\
#ifndef WP5305_MEMALLOC_H
#define WP5305_MEMALLOC_H
namespace demo {
int ma_a();
int ma_b();
}
#endif
";
    let dense_map = "\
#ifndef WP5305_DENSEMAP_H
#define WP5305_DENSEMAP_H
#include \"DenseMapInfo.h\"
#include \"MemAlloc.h\"
namespace demo { int dm_x(); }
#endif
";
    let small_string = "\
#ifndef WP5305_SMALLSTRING_H
#define WP5305_SMALLSTRING_H
#include \"SmallVector.h\"
namespace demo { int ss_x(); }
#endif
";
    let custom_raw_ostream = "\
#ifndef WP5305_CUSTOM_RAW_OSTREAM_H
#define WP5305_CUSTOM_RAW_OSTREAM_H
#if !GTEST_NO_LLVM_SUPPORT
#include \"raw_os_ostream.h\"
#include \"raw_ostream.h\"
namespace demo { int custom_os_x(); }
#endif // !GTEST_NO_LLVM_SUPPORT
#endif
";
    let custom_printers = "\
#ifndef WP5305_CUSTOM_GTEST_PRINTERS_H
#define WP5305_CUSTOM_GTEST_PRINTERS_H
#if !GTEST_NO_LLVM_SUPPORT
#include \"DenseMap.h\"
#include \"SmallString.h\"
#include \"StringRef.h\"
namespace demo { int custom_printers_x(); }
#endif // !GTEST_NO_LLVM_SUPPORT
#endif
";
    let src = "\
#include \"custom/raw-ostream.h\"
#include \"custom/gtest-printers.h\"
#include \"MemAlloc.h\"
";

    std::fs::write(dir.join("DenseMapInfo.h"), dense_map_info).unwrap();
    std::fs::write(dir.join("SmallVector.h"), small_vector).unwrap();
    std::fs::write(dir.join("StringRef.h"), string_ref).unwrap();
    std::fs::write(dir.join("raw_ostream.h"), raw_ostream).unwrap();
    std::fs::write(dir.join("raw_os_ostream.h"), raw_os_ostream).unwrap();
    std::fs::write(dir.join("MemAlloc.h"), mem_alloc).unwrap();
    std::fs::write(dir.join("DenseMap.h"), dense_map).unwrap();
    std::fs::write(dir.join("SmallString.h"), small_string).unwrap();
    std::fs::write(dir.join("custom/raw-ostream.h"), custom_raw_ostream).unwrap();
    std::fs::write(dir.join("custom/gtest-printers.h"), custom_printers).unwrap();

    let os_cut = before(raw_ostream, "int os_b();");
    let small_vec_cut = before(small_vector, "int sv_b();");
    let string_ref_cut = before(string_ref, "int sr_b();");
    let dmi_cut = before(dense_map_info, "int dmi_b();");
    let ma_cut = before(mem_alloc, "int ma_b();");
    let a6_off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();

    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
            let custom_raw_f = u.file("custom/raw-ostream.h");
            let custom_printers_f = u.file("custom/gtest-printers.h");
            let expected_raw = BTreeSet::from([implicit_else_arm(
                &u,
                custom_raw_f,
                1,
                1,
                custom_raw_ostream,
                "#endif // !GTEST_NO_LLVM_SUPPORT",
            )]);
            let expected_printers = BTreeSet::from([implicit_else_arm(
                &u,
                custom_printers_f,
                1,
                1,
                custom_printers,
                "#endif // !GTEST_NO_LLVM_SUPPORT",
            )]);

            for (name, cut) in [
                ("raw_ostream.h", os_cut),
                ("SmallVector.h", small_vec_cut),
                ("StringRef.h", string_ref_cut),
                ("DenseMapInfo.h", dmi_cut),
            ] {
                let f = u.file(name);
                assert_eq!(
                    u.check_opts(f, cut, &a6_off),
                    Err(R::ConditionalEntry { file: f }),
                    "{compat} {name} A6 OFF must refuse ConditionalEntry"
                );
                let ev = u.check_opts(f, cut, &a6_on).unwrap();
                assert_eq!(u.name(Some(ev.placement.opening)), Some("demo"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                assert_eq!(
                    ev.assumed_observed_arms,
                    AssumedObservedArms::Known(expected_raw.clone()),
                    "{compat} {name} A6 ON must waive only custom/raw-ostream.h's #if !GTEST_NO_LLVM_SUPPORT implicit #else"
                );
            }

            let ma_f = u.file("MemAlloc.h");
            assert_eq!(
                u.check_opts(ma_f, ma_cut, &a6_off),
                Err(R::ConditionalEntry { file: ma_f }),
                "{compat} MemAlloc.h A6 OFF must refuse ConditionalEntry"
            );
            let ma_ev = u.check_opts(ma_f, ma_cut, &a6_on).unwrap();
            assert_eq!(u.name(Some(ma_ev.placement.opening)), Some("demo"));
            assert!(ma_ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
            assert_eq!(
                ma_ev.assumed_observed_arms,
                AssumedObservedArms::Known(expected_printers),
                "{compat} MemAlloc.h A6 ON must waive only custom/gtest-printers.h's #if !GTEST_NO_LLVM_SUPPORT implicit #else"
            );
        });
    }
}

/// Exact `top.h` / `raw.h` / `target.h` comparison between `#ifndef NAME` and
/// `#if !NAME` enclosing a guarded header chain with a repeated `#include "target.h"`.
///
/// Pins that:
/// 1. Both `#ifndef DISABLE_LLVM_SUPPORT` and `#if !DISABLE_LLVM_SUPPORT`
///    (undefined `DISABLE_LLVM_SUPPORT`, bare or inside `#ifndef TOP_H`) refuse
///    `ConditionalEntry` under A6 OFF and certify under A6 ON with the exact
///    `top.h` implicit `#else` receipt (and zero spurious `raw.h` guard arms).
/// 2. With `DISABLE_LLVM_SUPPORT` defined to `0` (`-DDISABLE_LLVM_SUPPORT=0` or
///    `#define DISABLE_LLVM_SUPPORT 0`), `#if !DISABLE_LLVM_SUPPORT` still
///    refuses under A6 OFF, certifies under A6 ON with the explicit `top.h`
///    implicit `#else` receipt, and refuses fail-closed (`LiveConflict`) if a
///    second inclusion flips `DISABLE_LLVM_SUPPORT` to `1`.
/// 3. `#if !NAME` is NEVER accepted as a file's own A4 include guard: guarding
///    `target.h` itself with `#if !TARGET_H` (whether `TARGET_H` is defined to
///    `0`, `1`, or empty/undefined) refuses `ConditionalEntry` even with A6 ON.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5305_rule_e_a6_guard_shield_if_not_vs_ifndef_asymmetry() {
    let a6_off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();

    let raw_h = "\
#ifndef WP5305_RAW_H
#define WP5305_RAW_H
#include \"target.h\"
#endif
";
    let target_h = "\
#ifndef WP5305_TARGET_H
#define WP5305_TARGET_H
namespace demo {
int target_a();
int target_b();
}
#endif
";
    let target_cut = before(target_h, "int target_b();");

    // 1. Bare `#ifndef`, bare `#if !`, explicit `#else`, wrapped-in-guard `#if !`,
    //    and main-file repeats of `target.h` and parent `raw.h` all refuse under
    //    A6 OFF and certify under A6 ON with the exact `top.h` non-live arm receipt.
    let variants = [
        (
            "wp5305-asym-ifndef",
            0u32,
            None,
            "#ifndef DISABLE_LLVM_SUPPORT\n#include \"raw.h\"\n#include \"target.h\"\n#endif // gate\n",
            "#include \"top.h\"\n",
        ),
        (
            "wp5305-asym-ifnot",
            0u32,
            None,
            "#if !DISABLE_LLVM_SUPPORT\n#include \"raw.h\"\n#include \"target.h\"\n#endif // gate\n",
            "#include \"top.h\"\n",
        ),
        (
            "wp5305-asym-explicit-else",
            0u32,
            Some("#else"),
            "#if !DISABLE_LLVM_SUPPORT\n#include \"raw.h\"\n#include \"target.h\"\n#else\n#endif // gate\n",
            "#include \"top.h\"\n",
        ),
        (
            "wp5305-asym-guarded-ifnot",
            1u32,
            None,
            "#ifndef WP5305_TOP_H\n#define WP5305_TOP_H\n#if !DISABLE_LLVM_SUPPORT\n#include \"raw.h\"\n#include \"target.h\"\n#endif // gate\n#endif\n",
            "#include \"top.h\"\n",
        ),
        (
            "wp5305-asym-target-repeat",
            1u32,
            None,
            "#ifndef WP5305_TOP_H\n#define WP5305_TOP_H\n#if !DISABLE_LLVM_SUPPORT\n#include \"raw.h\"\n#include \"target.h\"\n#endif // gate\n#endif\n",
            "#include \"top.h\"\n#include \"target.h\"\n",
        ),
        (
            "wp5305-asym-parent-repeat",
            1u32,
            None,
            "#ifndef WP5305_TOP_H\n#define WP5305_TOP_H\n#if !DISABLE_LLVM_SUPPORT\n#include \"raw.h\"\n#endif // gate\n#endif\n",
            "#include \"top.h\"\n#include \"raw.h\"\n",
        ),
    ];

    for (label, gate_chain_id, explicit_else, top_h, src) in variants {
        let dir = scratch::scratch(label);
        std::fs::write(dir.join("raw.h"), raw_h).unwrap();
        std::fs::write(dir.join("target.h"), target_h).unwrap();
        std::fs::write(dir.join("top.h"), top_h).unwrap();

        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let top_f = u.file("top.h");
                let target_f = u.file("target.h");
                let expected_refusal_file =
                    if label == "wp5305-asym-parent-repeat" { u.file("raw.h") } else { target_f };
                assert_eq!(
                    u.check_opts(target_f, target_cut, &a6_off),
                    Err(R::ConditionalEntry { file: expected_refusal_file }),
                    "{compat} {label} A6 OFF must refuse ConditionalEntry"
                );
                let ev = u.check_opts(target_f, target_cut, &a6_on).unwrap();
                assert_eq!(ev.placement.opening, u.ns("demo"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                let expected_arm = match explicit_else {
                    Some(else_text) => cond_arm(&u, top_f, gate_chain_id, 1, top_h, else_text),
                    None => implicit_else_arm(&u, top_f, gate_chain_id, 1, top_h, "#endif // gate"),
                };
                let expected = BTreeSet::from([expected_arm]);
                assert_eq!(
                    ev.assumed_observed_arms,
                    AssumedObservedArms::Known(expected),
                    "{compat} {label} A6 ON must waive only top.h's non-live sibling arm"
                );
            });
        }
    }

    // Strict controls: no competitor or unconditional entry certifies even with A6 OFF
    // and records zero observed-arm assumptions.
    for (label, top_h) in [
        ("wp5305-asym-no-competitor", "#if !DISABLE_LLVM_SUPPORT\n#include \"raw.h\"\n#endif\n"),
        ("wp5305-asym-unconditional", "#include \"raw.h\"\n#include \"target.h\"\n"),
    ] {
        let dir = scratch::scratch(label);
        std::fs::write(dir.join("raw.h"), raw_h).unwrap();
        std::fs::write(dir.join("target.h"), target_h).unwrap();
        std::fs::write(dir.join("top.h"), top_h).unwrap();
        let src = "#include \"top.h\"\n";
        for compat in COMPATS {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let target_f = u.file("target.h");
                let ev = u.check_opts(target_f, target_cut, &a6_off).unwrap();
                assert_eq!(ev.placement.opening, u.ns("demo"));
                assert!(!ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            });
        }
    }

    // 2. `DISABLE_LLVM_SUPPORT` defined to `0` (`-DDISABLE_LLVM_SUPPORT=0` and
    //    in-TU `#define DISABLE_LLVM_SUPPORT 0`): `#if !DISABLE_LLVM_SUPPORT`
    //    is true (unlike `#ifndef`), still refuses A6 OFF, certifies A6 ON with
    //    the explicit `top.h` implicit `#else` waiver, and refuses fail-closed
    //    when a second inclusion sets `DISABLE_LLVM_SUPPORT` to `1`.
    {
        let dir = scratch::scratch("wp5305-asym-defined-zero");
        let top_h = "#if !DISABLE_LLVM_SUPPORT\n#include \"raw.h\"\n#include \"target.h\"\n#endif // gate\n";
        std::fs::write(dir.join("raw.h"), raw_h).unwrap();
        std::fs::write(dir.join("target.h"), target_h).unwrap();
        std::fs::write(dir.join("top.h"), top_h).unwrap();

        let src_cmdline = "#include \"top.h\"\n";
        let src_define_zero = "#define DISABLE_LLVM_SUPPORT 0\n#include \"top.h\"\n";
        let src_flip_conflict = "\
#define DISABLE_LLVM_SUPPORT 0
#include \"top.h\"
#undef DISABLE_LLVM_SUPPORT
#define DISABLE_LLVM_SUPPORT 1
#include \"top.h\"
";
        for compat in COMPATS {
            for (extra, src) in [
                (&["-std=c++17", "-DDISABLE_LLVM_SUPPORT=0"][..], src_cmdline),
                (&["-std=c++17"][..], src_define_zero),
            ] {
                with_front_end(dir.as_ref(), compat, extra, src, PpRecordScope::Full, |u| {
                    let top_f = u.file("top.h");
                    let target_f = u.file("target.h");
                    assert_eq!(
                        u.check_opts(target_f, target_cut, &a6_off),
                        Err(R::ConditionalEntry { file: target_f }),
                        "{compat} {extra:?} A6 OFF must refuse ConditionalEntry"
                    );
                    let ev = u.check_opts(target_f, target_cut, &a6_on).unwrap();
                    assert_eq!(ev.placement.opening, u.ns("demo"));
                    let expected = BTreeSet::from([implicit_else_arm(
                        &u,
                        top_f,
                        0,
                        1,
                        top_h,
                        "#endif // gate",
                    )]);
                    assert_eq!(
                        ev.assumed_observed_arms,
                        AssumedObservedArms::Known(expected),
                        "{compat} {extra:?} A6 ON must still carry top.h's implicit #else waiver"
                    );
                });
            }

            // Flipping `DISABLE_LLVM_SUPPORT` to `1` on a second inclusion makes
            // `top.h`'s implicit `#else` live elsewhere -> MUST refuse even with A6 ON.
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17"],
                src_flip_conflict,
                PpRecordScope::Full,
                |u| {
                    let target_f = u.file("target.h");
                    assert_eq!(
                        u.check_opts(target_f, target_cut, &a6_on),
                        Err(R::ConditionalEntry { file: target_f }),
                        "{compat} flipped DISABLE_LLVM_SUPPORT=0 -> 1 must fail closed under A6 ON"
                    );
                },
            );
        }
    }

    // 3. Refused twin: `#if !TARGET_H` is NOT a valid A4 include guard (when
    //    `TARGET_H` is defined to `0`, `#if !TARGET_H` stays true on re-entry!).
    //    Must refuse `ConditionalEntry` under BOTH A6 OFF and A6 ON.
    {
        let dir = scratch::scratch("wp5305-asym-ifnot-self-guard-refused");
        let bad_target = "\
#if !WP5305_BAD_TARGET_H
#define WP5305_BAD_TARGET_H 1
namespace demo {
int bad_a();
int bad_b();
}
#endif
";
        std::fs::write(dir.join("bad_target.h"), bad_target).unwrap();
        std::fs::write(dir.join("stub.h"), "int stub();\n").unwrap();
        let src_undef = "\
#if !DISABLE_LLVM_SUPPORT
#define OPEN_HDR \"stub.h\"
#include \"bad_target.h\"
#include OPEN_HDR
#endif
";
        let src_zero = "\
#define WP5305_BAD_TARGET_H 0
#ifdef ALT_HDR
#define OPEN_HDR \"other.h\"
#else
#define OPEN_HDR \"stub.h\"
#endif
#include \"bad_target.h\"
#include OPEN_HDR
";
        let bad_cut = before(bad_target, "int bad_b();");
        for compat in COMPATS {
            for (tag, src) in [("undef", src_undef), ("defined-zero", src_zero)] {
                with_front_end(
                    dir.as_ref(),
                    compat,
                    &["-std=c++17"],
                    src,
                    PpRecordScope::Full,
                    |u| {
                        let f = u.file("bad_target.h");
                        assert_eq!(
                            u.check_opts(f, bad_cut, &a6_off),
                            Err(R::ConditionalEntry { file: f }),
                            "{compat} {tag} #if !GUARD must refuse A6 OFF"
                        );
                        assert_eq!(
                            u.check_opts(f, bad_cut, &a6_on),
                            Err(R::ConditionalEntry { file: f }),
                            "{compat} {tag} #if !GUARD must refuse even with A6 ON"
                        );
                    },
                );
            }
        }
    }
}

/// Pins the two `SkippedGroup` refusal shapes (`RWMutex.h` class body under
/// `#if defined(LLVM_USE_RW_MUTEX_IMPL)` and `Unix/Path.inc` function body under
/// `#ifdef __APPLE__`), verifying that both the newline before a nested `#if`
/// and the nested `#if`'s `#` itself lie strictly inside the enclosing `NotTaken`
/// skipped group and refuse `SkippedGroup` under A6 OFF, A6 ON, and A5+A6 ON,
/// while the live boundary immediately after the closing `#endif` certifies.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5305_skipped_group_refusals_pinned() {
    let a6_off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();
    let a5_a6 = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    // 1. `RWMutex.h` shape: `#if defined(LLVM_USE_RW_MUTEX_IMPL)` skipped on non-Apple.
    {
        let dir = scratch::scratch("wp5305-skipped-rwmutex");
        let rwmutex_h = "\
#ifndef WP5305_RWMUTEX_H
#define WP5305_RWMUTEX_H
#if defined(__APPLE__)
#define LLVM_USE_RW_MUTEX_IMPL
#endif
namespace llvm {
namespace sys {
#if defined(LLVM_USE_RW_MUTEX_IMPL)
class RWMutexImpl {
public:
  bool try_lock();
private:
#if defined(LLVM_ENABLE_THREADS) && LLVM_ENABLE_THREADS != 0
  void *data_ = nullptr;
#endif
};
#endif
template <bool mt_only> class SmartRWMutex {};
}
}
#endif
";
        std::fs::write(dir.join("RWMutex.h"), rwmutex_h).unwrap();
        let src = "#include \"RWMutex.h\"\n";
        let nested_if = before(rwmutex_h, "#if defined(LLVM_ENABLE_THREADS)");
        let nl_before_nested_if = nested_if - 1;
        assert_eq!(rwmutex_h.as_bytes()[nl_before_nested_if], b'\n');
        assert_eq!(rwmutex_h.as_bytes()[nested_if], b'#');
        let outer_if_off = before(rwmutex_h, "#if defined(LLVM_USE_RW_MUTEX_IMPL)");
        let live_after_endif = before(rwmutex_h, "template <bool mt_only> class SmartRWMutex");

        for compat in COMPATS {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-U__APPLE__"],
                src,
                PpRecordScope::Full,
                |u| {
                    let f = u.file("RWMutex.h");
                    for opts in [&a6_off, &a6_on, &a5_a6] {
                        assert_eq!(
                            u.check_opts(f, nl_before_nested_if, opts),
                            Err(R::SkippedGroup),
                            "{compat} newline after `private:` inside skipped class must refuse SkippedGroup ({opts:?})"
                        );
                        assert_eq!(
                            u.check_opts(f, nested_if, opts),
                            Err(R::SkippedGroup),
                            "{compat} nested `#if` inside skipped class must refuse SkippedGroup ({opts:?})"
                        );
                    }
                    // Verify `PpRecord::conds()` witnesses the enclosing `NotTaken` group.
                    let opener =
                        u.pp.conds()
                            .iter()
                            .find(|c| {
                                u.sm.offset_of(c.hash)
                                    == Some((f, u32::try_from(outer_if_off).unwrap()))
                            })
                            .expect("outer #if defined(LLVM_USE_RW_MUTEX_IMPL)");
                    assert_eq!(opener.outcome(), CondOutcome::NotTaken);
                    let endif = u.pp.cond(opener.next().expect("closing #endif"));
                    let (_, endif_off) = u.sm.offset_of(endif.hash).unwrap();
                    assert!(
                        u32::try_from(outer_if_off).unwrap()
                            < u32::try_from(nl_before_nested_if).unwrap()
                    );
                    assert!(u32::try_from(nested_if).unwrap() < endif_off);

                    // Positive twin: live cut after the closing `#endif` certifies in `namespace sys`
                    // under A6 (contrasting directly with both skipped-group offsets above).
                    let ok = u.check_opts(f, live_after_endif, &a6_on).unwrap();
                    assert_eq!(ok.placement.opening, u.ns("sys"));
                },
            );
        }
    }

    // 2. `Unix/Path.inc` shape: `#ifdef __APPLE__` skipped on Linux.
    {
        let dir = scratch::scratch("wp5305-skipped-pathinc");
        let path_inc = "\
namespace llvm {
namespace sys {
namespace fs {
#ifdef __APPLE__
int copy_file() {
  int ToS = 0;
#if __has_builtin(__builtin_available)
  if (ToS)
    return 0;
#endif
  return ToS;
}
#endif // __APPLE__
int after_apple();
}
}
}
";
        std::fs::write(dir.join("Path.inc"), path_inc).unwrap();
        let src = "#include \"Path.inc\"\n";
        let nested_if = before(path_inc, "#if __has_builtin(__builtin_available)");
        let nl_before_nested_if = nested_if - 1;
        assert_eq!(path_inc.as_bytes()[nl_before_nested_if], b'\n');
        assert_eq!(path_inc.as_bytes()[nested_if], b'#');
        let outer_if_off = before(path_inc, "#ifdef __APPLE__");
        let live_after_endif = before(path_inc, "int after_apple();");

        for compat in COMPATS {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-U__APPLE__"],
                src,
                PpRecordScope::Full,
                |u| {
                    let f = u.file("Path.inc");
                    for opts in [&a6_off, &a6_on, &a5_a6] {
                        assert_eq!(
                            u.check_opts(f, nl_before_nested_if, opts),
                            Err(R::SkippedGroup),
                            "{compat} newline inside skipped #ifdef __APPLE__ body must refuse SkippedGroup ({opts:?})"
                        );
                        assert_eq!(
                            u.check_opts(f, nested_if, opts),
                            Err(R::SkippedGroup),
                            "{compat} nested #if inside skipped #ifdef __APPLE__ body must refuse SkippedGroup ({opts:?})"
                        );
                    }
                    // Verify `PpRecord::conds()` witnesses the enclosing `NotTaken` group.
                    let opener =
                        u.pp.conds()
                            .iter()
                            .find(|c| {
                                u.sm.offset_of(c.hash)
                                    == Some((f, u32::try_from(outer_if_off).unwrap()))
                            })
                            .expect("outer #ifdef __APPLE__");
                    assert_eq!(opener.outcome(), CondOutcome::NotTaken);
                    let endif = u.pp.cond(opener.next().expect("closing #endif"));
                    let (_, endif_off) = u.sm.offset_of(endif.hash).unwrap();
                    assert!(
                        u32::try_from(outer_if_off).unwrap()
                            < u32::try_from(nl_before_nested_if).unwrap()
                    );
                    assert!(u32::try_from(nested_if).unwrap() < endif_off);

                    // Positive twin: live cut after `#endif // __APPLE__` certifies in `namespace fs`.
                    let ok = u.check_opts(f, live_after_endif, &a6_off).unwrap();
                    assert_eq!(ok.placement.opening, u.ns("fs"));
                },
            );
        }
    }
}
