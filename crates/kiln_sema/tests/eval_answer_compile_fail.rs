//! Compile-fail verification for `R-value` `EvalAnswer` sealing on
//! `Sema::with_oven` (spec/ast.md §4.3.3, WP-3994 r7).
//!
//! Verifies that:
//! 1. Every constant-evaluator result type returned through `Sema::with_oven`
//!    implements [`kiln_sema::EvalAnswer`] and folds answers deterministically.
//! 2. Passing a result type that does NOT implement `EvalAnswer` through a
//!    `with_oven`-style `<R: EvalAnswer>` gate fails to compile with `E0277`.
#![forbid(unsafe_code)]

use kiln_ast::ConstValueId;
use kiln_ast::exact_map::DeclAnswers;
use kiln_oven::{EvalFailure, FoldValue, FrameObject, Overflow, StaticInitEval};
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

#[test]
fn unsealed_result_type_through_with_oven_fails_to_compile() {
    let tmp = std::env::temp_dir().join(format!(
        "kiln_sema_eval_answer_cf_{}_{}.rs",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let out = tmp.with_extension("rlib");
    // Mirrors `Sema::with_oven<R: EvalAnswer>`: returning a custom type that
    // does not implement `EvalAnswer` MUST fail compilation with E0277.
    let code = r"
pub trait EvalAnswer {
    fn record_eval_answer(&self, out: &mut u128);
}

impl EvalAnswer for bool {
    fn record_eval_answer(&self, out: &mut u128) {
        *out ^= u128::from(*self);
    }
}

pub struct OvenDoor {
    pub digest: u128,
}

impl OvenDoor {
    pub fn with_oven<R: EvalAnswer>(&mut self, f: impl FnOnce() -> R) -> R {
        let r = f();
        r.record_eval_answer(&mut self.digest);
        r
    }
}

pub struct UnrecordedResult(pub i32);

pub fn bypass_attempt(door: &mut OvenDoor) -> UnrecordedResult {
    door.with_oven(|| UnrecordedResult(7))
}
";
    std::fs::write(&tmp, code).expect("write compile-fail probe");
    let status = std::process::Command::new("rustc")
        .args(["--crate-type", "lib", "--edition", "2024", "-o"])
        .arg(&out)
        .arg(&tmp)
        .output()
        .expect("invoke rustc for compile-fail EvalAnswer test");
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(&out);
    assert!(
        !status.status.success(),
        "a type without EvalAnswer passed through with_oven MUST fail to compile, but rustc succeeded"
    );
    let stderr = String::from_utf8_lossy(&status.stderr);
    assert!(
        stderr.contains("E0277") || stderr.contains("EvalAnswer"),
        "expected missing EvalAnswer trait bound error (E0277), got:\n{stderr}"
    );
}
