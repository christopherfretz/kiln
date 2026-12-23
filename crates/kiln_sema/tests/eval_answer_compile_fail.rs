//! Real compile-fail verification for `R-value` `EvalAnswer` sealing on
//! `Sema::with_oven` (spec/ast.md §4.3.3, WP-3994 r7 LOW-1).
//!
//! Invokes `rustc` directly against the REAL compiled `libkiln_sema.rlib` from
//! the current cargo target directory (never a standalone mirror trait!) to
//! verify:
//! 1. Every constant-evaluator result type returned through `Sema::with_oven`
//!    implements [`kiln_sema::EvalAnswer`] and folds answers deterministically.
//! 2. Positive control: calling the real `Sema::with_oven` gate with `bool`
//!    compiles cleanly against `libkiln_sema.rlib`.
//! 3. Returning an unsealed type through the real `Sema::with_oven` gate fails
//!    compilation with `E0277` (`EvalAnswer` not implemented).
//! 4. Implementing `kiln_sema::EvalAnswer` externally fails compilation with
//!    `E0277` (`sealed::Sealed` supertrait is private).
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use kiln_ast::ConstValueId;
use kiln_ast::exact_map::DeclAnswers;
use kiln_oven::{DeclaredInit, EvalFailure, FoldValue, FrameObject, Overflow, StaticInitEval};
use kiln_sema::EvalAnswer;

fn assert_implements_eval_answer<R: EvalAnswer>() {}

#[test]
fn eval_answer_implemented_for_all_with_oven_result_types() {
    assert_implements_eval_answer::<()>();
    assert_implements_eval_answer::<bool>();
    assert_implements_eval_answer::<u64>();
    assert_implements_eval_answer::<i128>();
    assert_implements_eval_answer::<ConstValueId>();
    assert_implements_eval_answer::<EvalFailure>();
    assert_implements_eval_answer::<FoldValue>();
    assert_implements_eval_answer::<StaticInitEval>();
    assert_implements_eval_answer::<DeclaredInit>();
    assert_implements_eval_answer::<Overflow>();
    assert_implements_eval_answer::<FrameObject>();
    assert_implements_eval_answer::<Vec<u8>>();
    assert_implements_eval_answer::<Vec<Overflow>>();
    assert_implements_eval_answer::<Option<ConstValueId>>();
    assert_implements_eval_answer::<Option<Option<ConstValueId>>>();
    assert_implements_eval_answer::<Option<FoldValue>>();
    assert_implements_eval_answer::<Result<ConstValueId, EvalFailure>>();
    assert_implements_eval_answer::<Result<(), EvalFailure>>();
    assert_implements_eval_answer::<Result<u64, EvalFailure>>();
    assert_implements_eval_answer::<Result<Option<FrameObject>, EvalFailure>>();
    assert_implements_eval_answer::<(Vec<u8>, Result<(), EvalFailure>)>();
    assert_implements_eval_answer::<(Option<ConstValueId>, Vec<Overflow>)>();

    let mut a = DeclAnswers::default();
    let mut b = DeclAnswers::default();
    true.record_eval_answer(&mut a);
    false.record_eval_answer(&mut b);
    assert_ne!(a.val_digest, 0);
    assert_ne!(b.val_digest, 0);
    assert_ne!(
        a.val_digest, b.val_digest,
        "distinct boolean answers must produce distinct digests"
    );

    let mut c = DeclAnswers::default();
    let mut d = DeclAnswers::default();
    42i128.record_eval_answer(&mut c);
    43i128.record_eval_answer(&mut d);
    assert_ne!(
        c.val_digest, d.val_digest,
        "distinct integer answers must produce distinct digests"
    );
}

fn locate_rlib(deps_dir: &Path, profile_dir: &Path, crate_name: &str) -> PathBuf {
    let direct = profile_dir.join(format!("lib{crate_name}.rlib"));
    if direct.is_file() {
        return direct;
    }
    let prefix = format!("lib{crate_name}-");
    let mut candidates: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(deps_dir)
        .expect("read deps dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("rlib"))
                && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix))
        })
        .filter_map(|p| p.metadata().ok().and_then(|m| m.modified().ok()).map(|t| (t, p)))
        .collect();
    candidates.sort_by_key(|(t, _)| *t);
    candidates.pop().map_or_else(
        || panic!("lib{crate_name}.rlib not found under {}", profile_dir.display()),
        |(_, p)| p,
    )
}

fn locate_real_rlibs() -> (PathBuf, PathBuf, PathBuf) {
    let exe = std::env::current_exe().expect("current_exe");
    let deps_dir = exe.parent().expect("deps dir").to_path_buf();
    let profile_dir = deps_dir.parent().expect("profile dir");
    let sema_rlib = locate_rlib(&deps_dir, profile_dir, "kiln_sema");
    let ast_rlib = locate_rlib(&deps_dir, profile_dir, "kiln_ast");
    (deps_dir, sema_rlib, ast_rlib)
}

fn compile_against_real_kiln_sema(
    tag: &str,
    deps_dir: &Path,
    sema_rlib: &Path,
    ast_rlib: &Path,
    code: &str,
) -> (bool, String) {
    let tmp = std::env::temp_dir().join(format!(
        "kiln_sema_eval_answer_real_{tag}_{}_{}.rs",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let out = tmp.with_extension("rlib");
    std::fs::write(&tmp, code).expect("write compile-fail probe");
    let output = std::process::Command::new("rustc")
        .args(["--crate-type", "lib", "--edition", "2024"])
        .arg("-L")
        .arg(format!("dependency={}", deps_dir.display()))
        .arg("--extern")
        .arg(format!("kiln_sema={}", sema_rlib.display()))
        .arg("--extern")
        .arg(format!("kiln_ast={}", ast_rlib.display()))
        .arg("-o")
        .arg(&out)
        .arg(&tmp)
        .output()
        .expect("invoke rustc against real libkiln_sema.rlib");
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(&out);
    (output.status.success(), String::from_utf8_lossy(&output.stderr).into_owned())
}

#[test]
fn real_with_oven_gate_rejects_unsealed_type_and_external_impl() {
    let (deps_dir, sema_rlib, ast_rlib) = locate_real_rlibs();

    // 1. Positive control: proves `rustc --extern kiln_sema=...` links cleanly
    //    against the real `libkiln_sema.rlib` and `Sema::with_oven` gate.
    let (ok_pos, stderr_pos) = compile_against_real_kiln_sema(
        "pos",
        &deps_dir,
        &sema_rlib,
        &ast_rlib,
        r"
pub fn allowed_call(s: &mut kiln_sema::Sema<'_, '_>) -> bool {
    kiln_sema::__eval_answer_with_oven_gate(s, || true)
}
",
    );
    assert!(
        ok_pos,
        "positive control against real libkiln_sema.rlib MUST compile, got:\n{stderr_pos}"
    );

    // 2. Negative probe A: passing a custom type through the REAL
    //    `Sema::with_oven` gate MUST fail with E0277 (`EvalAnswer`).
    let (ok_unsealed, stderr_unsealed) = compile_against_real_kiln_sema(
        "unsealed",
        &deps_dir,
        &sema_rlib,
        &ast_rlib,
        r"
pub struct UnrecordedResult(pub i32);

pub fn bypass_attempt(s: &mut kiln_sema::Sema<'_, '_>) -> UnrecordedResult {
    kiln_sema::__eval_answer_with_oven_gate(s, || UnrecordedResult(7))
}
",
    );
    assert!(
        !ok_unsealed,
        "an unsealed type passed through the real Sema::with_oven gate MUST fail to compile"
    );
    assert!(
        stderr_unsealed.contains("E0277") && stderr_unsealed.contains("EvalAnswer"),
        "expected E0277 mentioning EvalAnswer, got:\n{stderr_unsealed}"
    );

    // 3. Negative probe B: implementing `kiln_sema::EvalAnswer` externally
    //    MUST fail because `sealed::Sealed` is a private supertrait!
    let (ok_ext_impl, stderr_ext_impl) = compile_against_real_kiln_sema(
        "sealed",
        &deps_dir,
        &sema_rlib,
        &ast_rlib,
        r"
pub struct ExternalForged(pub i32);

impl kiln_sema::EvalAnswer for ExternalForged {
    fn record_eval_answer(&self, _out: &mut kiln_ast::exact_map::DeclAnswers) {}
}
",
    );
    assert!(
        !ok_ext_impl,
        "an external impl of kiln_sema::EvalAnswer MUST fail to compile because EvalAnswer is sealed"
    );
    assert!(
        stderr_ext_impl.contains("E0277")
            && (stderr_ext_impl.contains("Sealed") || stderr_ext_impl.contains("sealed")),
        "expected E0277 mentioning private Sealed supertrait, got:\n{stderr_ext_impl}"
    );
}
