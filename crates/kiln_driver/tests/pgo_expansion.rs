//! T7 PGO counter regression tests for expansion statements (`[stmt.expand]/5.1`,
//! `/5.2`, `/5.3`) and range-based `for` (`[stmt.ranged]`) (WP-4833).
//!
//! Clang 19 and 22 do not implement C++26 expansion statements, so the expected
//! counter counts and `llvm.instrprof.increment` indices for the expansion-
//! statement tests in `tests/codegen/instrprof_expansion_*.cpp` are pinned from
//! `main`'s output here.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn kilnpp() -> PathBuf {
    let kiln = PathBuf::from(env!("CARGO_BIN_EXE_kiln"));
    let kpp = kiln.with_file_name("kiln++");
    if kpp.exists() { kpp } else { kiln }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn emit_pgo_ir(rel_path: &str, extra_args: &[&str]) -> String {
    let path = repo_root().join(rel_path);
    let mut cmd = Command::new(kilnpp());
    cmd.args(["-x", "c++", "-S", "-emit-llvm", "-o", "-"]).args(extra_args).arg(&path);
    let out = cmd.output().expect("run kiln");
    assert!(
        out.status.success(),
        "kiln failed on {rel_path}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf-8 IR")
}

/// `[stmt.expand]/5.3`: destructuring `template for (auto e : c ? a : b)` must
/// give the `?:` its own PGO counter (2 total: entry 0 + `?:` true arm 1), and
/// lowering must emit `@__profc__Z1gb` with `[2 x i64]` and increment `[1]`.
#[test]
fn pgo_expansion_destructuring_conditional_counter() {
    let frontend = emit_pgo_ir(
        "tests/codegen/instrprof_expansion_destructuring.cpp",
        &["-std=c++26", "-fprofile-instr-generate", "-Xclang", "-disable-llvm-passes"],
    );
    assert!(
        frontend.contains(
            "call void @llvm.instrprof.increment(ptr @__profn__Z1gb, i64 856, i32 2, i32 0)"
        ),
        "expected entry counter 0 of 2 in frontend IR:\n{frontend}"
    );
    assert!(
        frontend.contains(
            "call void @llvm.instrprof.increment(ptr @__profn__Z1gb, i64 856, i32 2, i32 1)"
        ),
        "expected `?:` counter 1 of 2 in frontend IR:\n{frontend}"
    );

    let lowered = emit_pgo_ir(
        "tests/codegen/instrprof_expansion_destructuring.cpp",
        &["-std=c++26", "-fprofile-instr-generate"],
    );
    assert!(
        lowered.contains("@__profc__Z1gb = private global [2 x i64] zeroinitializer"),
        "expected [2 x i64] counter array @__profc__Z1gb:\n{lowered}"
    );
    assert!(
        lowered.contains("getelementptr inbounds ([2 x i64], ptr @__profc__Z1gb, i32 0, i32 1)"),
        "expected `?:` true arm to increment @__profc__Z1gb[1]:\n{lowered}"
    );
}

/// `[stmt.expand]/5.1`: enumerating `template for (auto e : {c ? 1 : 2, 3})`
/// allocates 2 counters (entry 0 + `?:` counter 1).
#[test]
fn pgo_expansion_enumerating_conditional_counter() {
    let ir = emit_pgo_ir(
        "tests/codegen/instrprof_expansion_enumerating.cpp",
        &["-std=c++26", "-fprofile-instr-generate", "-Xclang", "-disable-llvm-passes"],
    );
    assert!(
        ir.contains(
            "call void @llvm.instrprof.increment(ptr @__profn__Z1gb, i64 856, i32 2, i32 0)"
        ),
        "expected entry counter 0 of 2:\n{ir}"
    );
    assert!(
        ir.contains(
            "call void @llvm.instrprof.increment.step(ptr @__profn__Z1gb, i64 856, i32 2, i32 1,"
        ),
        "expected `?:` counter 1 of 2:\n{ir}"
    );
}

/// `[stmt.expand]/5.2`: iterating `template for` with `?:` in both the
/// init-statement and the expanded body allocates 4 counters (0..=3).
#[test]
fn pgo_expansion_iterating_conditional_counters() {
    let ir = emit_pgo_ir(
        "tests/codegen/instrprof_expansion_iterating.cpp",
        &["-std=c++26", "-fprofile-instr-generate", "-Xclang", "-disable-llvm-passes"],
    );
    assert!(
        ir.contains(
            "call void @llvm.instrprof.increment(ptr @__profn__Z1gb, i64 3461976, i32 4, i32 0)"
        ),
        "expected entry counter 0 of 4:\n{ir}"
    );
    assert!(
        ir.contains(
            "call void @llvm.instrprof.increment.step(ptr @__profn__Z1gb, i64 3461976, i32 4, i32 1,"
        ),
        "expected init-stmt `?:` counter 1 of 4:\n{ir}"
    );
    assert!(
        ir.contains(
            "call void @llvm.instrprof.increment(ptr @__profn__Z1gb, i64 3461976, i32 4, i32 2)"
        ),
        "expected first expanded body `?:` counter 2 of 4:\n{ir}"
    );
    assert!(
        ir.contains(
            "call void @llvm.instrprof.increment(ptr @__profn__Z1gb, i64 3461976, i32 4, i32 3)"
        ),
        "expected second expanded body `?:` counter 3 of 4:\n{ir}"
    );
}

/// `[stmt.ranged]`: range-based `for (int x : c ? v1 : v2)` allocates 3
/// counters (entry 0, loop body 1, `?:` 2), matching clang 22.
#[test]
fn pgo_range_for_conditional_counters() {
    let ir = emit_pgo_ir(
        "tests/codegen/instrprof_range_for.cpp",
        &["-fprofile-instr-generate", "-Xclang", "-disable-llvm-passes"],
    );
    for idx in 0..3 {
        let needle = format!(
            "call void @llvm.instrprof.increment(ptr @__profn__Z1gb, i64 1365080, i32 3, i32 {idx})"
        );
        assert!(ir.contains(&needle), "missing `{needle}` in IR:\n{ir}");
    }
}
