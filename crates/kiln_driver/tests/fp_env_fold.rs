//! WP-3742: non-manifest Oven folds (`Oven::try_fold`, `Oven::fold_rvalue`,
//! `Sema::try_fold`) decline floating-point operations whose result depends on
//! the dynamic FP environment (`#pragma STDC FENV_ACCESS ON`, `-frounding-math`,
//! `-ffp-exception-behavior=strict`/`maytrap`, `#pragma clang fp exceptions`),
//! while folding exact results, directed `#pragma STDC FENV_ROUND` modes,
//! scopes outside the pragma, and manifestly constant-evaluated contexts
//! (`constexpr`, `static_assert`, `fold_manifest`, static-storage initializers).
#![forbid(unsafe_code)]

use std::sync::Arc;

use kiln_ast::consts::{ConstStore, Scalar};
use kiln_ast::decl::DeclKind;
use kiln_ast::fp::{FpExcept, FpOptions};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::RecordLayout;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, StmtId};
use kiln_diag::{Diag, DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::{CStd, Interner, Std};
use kiln_oven::{Budget, Oven, SemaBridge, Subobject, SubobjectId};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed_retained};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::Sema;
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;

/// Minimal read-only tooling-client bridge over a finished `Ast` (with its own
/// `ConstStore` clone for freezing fold results).
struct ClientBridge<'a> {
    ast: &'a Ast,
    consts: ConstStore,
}

impl<'a> ClientBridge<'a> {
    fn new(ast: &'a Ast) -> Self {
        Self { ast, consts: ConstStore::default() }
    }
}

impl SemaBridge for ClientBridge<'_> {
    fn ast(&self) -> &Ast {
        self.ast
    }
    fn ensure_body(&mut self, f: DeclId, _oven: &mut Oven) -> Option<StmtId> {
        self.ast.decls.function(self.ast.first(f)).and_then(|fd| fd.body)
    }
    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        self.ast.layouts.get(self.ast.first(record))
    }
    fn final_overrider(
        &mut self,
        _most_derived: DeclId,
        _at: SubobjectId,
        _method: DeclId,
    ) -> Option<(DeclId, SubobjectId)> {
        None
    }
    fn subobjects(&mut self, _record: DeclId) -> &[Subobject] {
        &[]
    }
    fn consts(&mut self) -> &mut ConstStore {
        &mut self.consts
    }
    fn diag(&mut self, _d: Diag) {}
}

/// Parses `src` with `opts`, asserting no errors, and runs `f` on the retained
/// `Sema`.
fn with_sema<R>(src: &str, opts: &ParseOptions, f: impl FnOnce(&mut Sema<'_, '_>) -> R) -> R {
    let sm = SourceManager::new();
    let name = if opts.c.is_some() { "t.c" } else { "t.cpp" };
    let file = sm.add_virtual(name, src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let pp_opts =
        PpOptions { std: opts.std, c: opts.c, parser_pragmas: true, ..PpOptions::default() };
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.enter_main_file(file);
    let target = Target::for_arch(Arch::X86_64);
    let (mut sema, _) = parse_preprocessed_retained(
        pp,
        Arc::clone(&interner),
        &engine,
        target,
        opts,
        ConstexprLimits::default(),
        None,
    );
    let errs: Vec<String> = sink
        .take()
        .into_iter()
        .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
        .map(|d| d.message)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");
    f(&mut sema)
}

/// Finds the return expression of function `fn_name`.
fn fn_return_expr(ast: &Ast, fn_name: &str) -> ExprId {
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::Function {
            continue;
        }
        let sp = ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s));
        if sp != Some(fn_name) {
            continue;
        }
        let Some(body) = ast.decls.function(d).and_then(|fd| fd.body) else { continue };
        for &raw in ast.lists.get(ast.stmts.compound_body(body)) {
            let s = StmtId::new(raw);
            if ast.stmts.get(s).kind() == StmtKind::ReturnStmt {
                return ast.stmts.return_value(s).expect("return expr");
            }
        }
    }
    panic!("return expr not found in `{fn_name}`");
}

/// Finds the initializer expression of local variable `var_name` inside `fn_name`.
fn local_init_expr(ast: &Ast, fn_name: &str, var_name: &str) -> ExprId {
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::Var {
            continue;
        }
        let sp = ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s));
        if sp != Some(var_name) {
            continue;
        }
        let mut ctx = ast.decls.get(d).ctx();
        let mut in_fn = false;
        while let Some(c) = ctx {
            let cn = ast.decls.get(c);
            if cn.kind() == DeclKind::Function
                && cn.name().as_ident().map(|s| ast.symbols().as_str(s)) == Some(fn_name)
            {
                in_fn = true;
                break;
            }
            ctx = cn.ctx();
        }
        if in_fn {
            return ast.decls.var(d).and_then(|v| v.init).expect("var init");
        }
    }
    panic!("local `{var_name}` not found in `{fn_name}`");
}

fn scalar_int(consts: &ConstStore, v: ConstValueId) -> Option<i128> {
    match consts.scalar(v)? {
        Scalar::Int { signed, bits, .. } => {
            if signed {
                bits.to_i128()
            } else {
                bits.to_u128().map(|u| u as i128)
            }
        }
        Scalar::Bool { value, .. } => Some(i128::from(value)),
        _ => None,
    }
}

fn scalar_f64_bits(consts: &ConstStore, v: ConstValueId) -> Option<u64> {
    match consts.scalar(v)? {
        Scalar::Float { bits, .. } => Some(bits as u64),
        _ => None,
    }
}

/// Asserts that `Sema::try_fold`, client `Oven::try_fold`, and client
/// `Oven::fold_rvalue` all decline (`None`) on `e`.
fn assert_non_manifest_declines(sema: &mut Sema<'_, '_>, e: ExprId, label: &str) {
    assert_eq!(sema.try_fold(e), None, "Sema::try_fold must decline for `{label}`");
    let mut oven = Oven::new(Budget::default());
    let mut b = ClientBridge::new(&sema.ast);
    assert_eq!(oven.try_fold(&mut b, e), None, "Oven::try_fold must decline for `{label}`");
    assert_eq!(oven.fold_rvalue(&mut b, e), None, "Oven::fold_rvalue must decline for `{label}`");
}

/// Asserts that `Sema::try_fold`, client `Oven::try_fold`, and client
/// `Oven::fold_rvalue` all fold `e` to integer `want`.
fn assert_non_manifest_folds_int(sema: &mut Sema<'_, '_>, e: ExprId, want: i128, label: &str) {
    let sv = sema.try_fold(e).unwrap_or_else(|| panic!("Sema::try_fold must fold `{label}`"));
    assert_eq!(scalar_int(&sema.ast.consts, sv), Some(want), "Sema::try_fold `{label}`");
    let mut oven = Oven::new(Budget::default());
    let mut b = ClientBridge::new(&sema.ast);
    let ov =
        oven.try_fold(&mut b, e).unwrap_or_else(|| panic!("Oven::try_fold must fold `{label}`"));
    assert_eq!(scalar_int(&b.consts, ov), Some(want), "Oven::try_fold `{label}`");
    let rv = oven
        .fold_rvalue(&mut b, e)
        .unwrap_or_else(|| panic!("Oven::fold_rvalue must fold `{label}`"));
    assert_eq!(scalar_int(&b.consts, rv), Some(want), "Oven::fold_rvalue `{label}`");
}

#[test]
fn fenv_access_on_and_off_client_folds() {
    let src = r#"
#pragma STDC FENV_ACCESS ON
int inexact_cmp() { return 1.0 / 3.0 == 0.3333333333333333; }
int exact_add() { return 1.0 + 1.0 == 2.0; }
int exact_sub_zero() { return 1.0 - 1.0 == 0.0; }
int exact_subnormal() { return 2.2250738585072014e-308 * 0.5 == 1.1125369292536007e-308; }
int overflow_mul() { return 1e308 * 10.0 > 0.0; }
int underflow_mul() { return 1e-308 * 1e-10 == 0.0; }
int div_zero() { return 1.0 / 0.0 > 0.0; }
int zero_div_zero() { return 0.0 / 0.0 == 0.0; }
int nan_lt() { return __builtin_nan("") < 1.0; }
int nan_eq() { return __builtin_nan("") == 1.0; }
int snan_eq() { return __builtin_nans("") == 1.0; }
int fcast_inexact() { return (float)1.1 == 1.1f; }
int fcast_overflow() { return (float)1e100 > 0.0f; }
int fcast_exact() { return (float)1.5 == 1.5f; }
int fcast_widen() { return (double)1.5f == 1.5; }
double fcast_snan() { return (double)__builtin_nansf(""); }
double fcast_qnan() { return (double)__builtin_nanf(""); }
int itof_inexact() { return (float)16777217 == 16777216.0f; }
int itof_exact() { return (float)16777216 == 16777216.0f; }
int ftoi_frac() { return (int)3.5; }
int ftobool_val() { return (bool)1.0; }
int fneg_val() { return -1.5 == -1.5; }
int builtin_fabs() { return __builtin_fabs(-1.5) == 1.5; }
int builtin_copysign() { return __builtin_copysign(1.0, -2.0) == -1.0; }
int builtin_fmin() { return __builtin_fmin(1.0, 2.0) == 1.0; }
int builtin_sqrt_inexact() { return __builtin_sqrt(2.0) > 1.0; }
int builtin_fma_inexact() { return __builtin_fma(1.0, 1e-30, 1.0) == 1.0; }
int cx_div_inexact() { return __real__((1.0 + 2.0i) / 3.0) == 0.0; }

// Manifest contexts stay unchanged under FENV_ACCESS ON.
constexpr double ce_div = 1.0 / 3.0;
static_assert(1.0 / 3.0 == 0.3333333333333333);
consteval double eval_third() { return 1.0 / 3.0; }
static_assert(eval_third() == 0.3333333333333333);
double static_global = 1.0 / 3.0;
int if_constexpr_fn() {
    if constexpr (1.0 / 3.0 == 0.3333333333333333) return 1;
    else return 2;
}

#pragma STDC FENV_ACCESS OFF
int after_off() { return 1.0 / 3.0 == 0.3333333333333333; }
"#;
    let opts = ParseOptions { std: Std::Cxx20, ..ParseOptions::default() };
    with_sema(src, &opts, |sema| {
        for name in [
            "inexact_cmp",
            "overflow_mul",
            "underflow_mul",
            "div_zero",
            "zero_div_zero",
            "nan_lt",
            "nan_eq",
            "snan_eq",
            "fcast_inexact",
            "fcast_overflow",
            "fcast_snan",
            "itof_inexact",
            "builtin_sqrt_inexact",
            "builtin_fma_inexact",
            "cx_div_inexact",
        ] {
            let e = fn_return_expr(&sema.ast, name);
            assert_non_manifest_declines(sema, e, name);
        }

        for (name, want) in [
            ("exact_add", 1),
            ("exact_sub_zero", 1),
            ("exact_subnormal", 1),
            ("fcast_exact", 1),
            ("fcast_widen", 1),
            ("itof_exact", 1),
            ("ftoi_frac", 3),
            ("ftobool_val", 1),
            ("fneg_val", 1),
            ("builtin_fabs", 1),
            ("builtin_copysign", 1),
            ("builtin_fmin", 1),
            ("after_off", 1),
        ] {
            let e = fn_return_expr(&sema.ast, name);
            assert_non_manifest_folds_int(sema, e, want, name);
        }

        // Quiet NaN cast folds (exact, no invalid exception).
        let qnan_e = fn_return_expr(&sema.ast, "fcast_qnan");
        assert!(sema.try_fold(qnan_e).is_some(), "qNaN float cast must still fold");

        // Manifest fold of `inexact_cmp` still succeeds in the default rounding mode.
        let cmp_e = fn_return_expr(&sema.ast, "inexact_cmp");
        let mut oven = Oven::new(Budget::default());
        let mut b = ClientBridge::new(&sema.ast);
        let mv = oven.fold_manifest(&mut b, cmp_e).expect("fold_manifest must still fold");
        assert_eq!(scalar_int(&b.consts, mv), Some(1));
    });
}

#[test]
fn block_scoped_and_constexpr_callee_fenv_access() {
    let src = r"
constexpr double third_plain() { return 1.0 / 3.0; }

#pragma STDC FENV_ACCESS ON
constexpr double third_fenv() { return 1.0 / 3.0; }
constexpr double exact_fenv() { return 1.0 + 1.0; }
#pragma STDC FENV_ACCESS OFF

// Evaluate third_fenv() in a manifest context FIRST to verify memo isolation!
constexpr double manifest_fenv = third_fenv();
static_assert(manifest_fenv == 0.3333333333333333);

int block_scopes() {
    int before = (1.0 / 3.0 == 0.3333333333333333);
    {
#pragma STDC FENV_ACCESS ON
        int inside_on = (1.0 / 3.0 == 0.3333333333333333);
        int inside_on_exact = (1.0 + 1.0 == 2.0);
        int inside_on_call_plain = (third_plain() == 0.3333333333333333);
        {
#pragma STDC FENV_ACCESS OFF
            int inside_off = (1.0 / 3.0 == 0.3333333333333333);
            (void)inside_off;
        }
        (void)inside_on;
        (void)inside_on_exact;
        (void)inside_on_call_plain;
    }
    int after = (1.0 / 3.0 == 0.3333333333333333);
    int call_fenv_outside = (third_fenv() == 0.3333333333333333);
    int call_exact_fenv_outside = (exact_fenv() == 2.0);
    return before + after + call_fenv_outside + call_exact_fenv_outside;
}
";
    let opts = ParseOptions { std: Std::Cxx20, ..ParseOptions::default() };
    with_sema(src, &opts, |sema| {
        let before = local_init_expr(&sema.ast, "block_scopes", "before");
        let inside_on = local_init_expr(&sema.ast, "block_scopes", "inside_on");
        let inside_on_exact = local_init_expr(&sema.ast, "block_scopes", "inside_on_exact");
        let inside_on_call_plain =
            local_init_expr(&sema.ast, "block_scopes", "inside_on_call_plain");
        let inside_off = local_init_expr(&sema.ast, "block_scopes", "inside_off");
        let after = local_init_expr(&sema.ast, "block_scopes", "after");
        let call_fenv_outside = local_init_expr(&sema.ast, "block_scopes", "call_fenv_outside");
        let call_exact_fenv_outside =
            local_init_expr(&sema.ast, "block_scopes", "call_exact_fenv_outside");

        assert_non_manifest_folds_int(sema, before, 1, "before");
        assert_non_manifest_declines(sema, inside_on, "inside_on");
        assert_non_manifest_folds_int(sema, inside_on_exact, 1, "inside_on_exact");
        assert_non_manifest_folds_int(sema, inside_on_call_plain, 1, "inside_on_call_plain");
        assert_non_manifest_folds_int(sema, inside_off, 1, "inside_off");
        assert_non_manifest_folds_int(sema, after, 1, "after");
        assert_non_manifest_declines(sema, call_fenv_outside, "call_fenv_outside");
        assert_non_manifest_folds_int(sema, call_exact_fenv_outside, 1, "call_exact_fenv_outside");
    });
}

#[test]
fn command_line_rounding_math_and_exceptions() {
    let src = r#"
int inexact_cmp() { return 1.0 / 3.0 == 0.3333333333333333; }
int exact_add() { return 1.0 + 1.0 == 2.0; }
int nan_lt() { return __builtin_nan("") < 1.0; }
int div_zero() { return 1.0 / 0.0 > 0.0; }
int overflow_mul() { return 1e308 * 10.0 > 0.0; }
int fcast_inexact() { return (float)1.1 == 1.1f; }
int itof_inexact() { return (float)16777217 == 16777216.0f; }

int with_nearest_override() {
#pragma STDC FENV_ROUND FE_TONEAREST
    return 1.0 / 3.0 == 0.3333333333333333;
}

constexpr double ce = 1.0 / 3.0;
static_assert(ce == 0.3333333333333333);
"#;

    // -frounding-math
    let rm_opts = ParseOptions {
        std: Std::Cxx20,
        fp: FpOptions { rounding_math: true, ..FpOptions::default() },
        ..ParseOptions::default()
    };
    with_sema(src, &rm_opts, |sema| {
        for name in
            ["inexact_cmp", "nan_lt", "div_zero", "overflow_mul", "fcast_inexact", "itof_inexact"]
        {
            let e = fn_return_expr(&sema.ast, name);
            assert_non_manifest_declines(sema, e, &format!("rounding-math:{name}"));
        }
        let exact = fn_return_expr(&sema.ast, "exact_add");
        assert_non_manifest_folds_int(sema, exact, 1, "rounding-math:exact_add");
        // FENV_ROUND FE_TONEAREST overrides dynamic rounding when exceptions are ignored.
        let nearest = fn_return_expr(&sema.ast, "with_nearest_override");
        assert_non_manifest_folds_int(sema, nearest, 1, "rounding-math:nearest_override");
    });

    // -ffp-exception-behavior=strict and -ffp-exception-behavior=maytrap
    for (label, except) in [("strict", FpExcept::Strict), ("maytrap", FpExcept::MayTrap)] {
        let ex_opts = ParseOptions {
            std: Std::Cxx20,
            fp: FpOptions { except: Some(except), ..FpOptions::default() },
            ..ParseOptions::default()
        };
        with_sema(src, &ex_opts, |sema| {
            for name in [
                "inexact_cmp",
                "nan_lt",
                "div_zero",
                "overflow_mul",
                "fcast_inexact",
                "itof_inexact",
                // Under strict/maytrap exceptions, FE_TONEAREST still observes exceptions.
                "with_nearest_override",
            ] {
                let e = fn_return_expr(&sema.ast, name);
                assert_non_manifest_declines(sema, e, &format!("{label}:{name}"));
            }
            let exact = fn_return_expr(&sema.ast, "exact_add");
            assert_non_manifest_folds_int(sema, exact, 1, &format!("{label}:exact_add"));
        });
    }
}

#[test]
fn fenv_round_upward_alone_and_combined() {
    let src = r#"
#pragma STDC FENV_ROUND FE_UPWARD
double up_val() { return 1.0 / 3.0; }
int up_cmp_nearest() { return 1.0 / 3.0 == 0.3333333333333333; }
int up_cmp_upward() { return 1.0 / 3.0 == 0.33333333333333337; }
int up_nan_eq() { return __builtin_nan("") == 1.0; }

double up_and_fenv() {
#pragma STDC FENV_ACCESS ON
    return 1.0 / 3.0;
}
"#;
    let opts = ParseOptions { std: Std::Cxx20, ..ParseOptions::default() };
    with_sema(src, &opts, |sema| {
        // Directed rounding mode alone folds in that mode (upward: 0x3FD5555555555556).
        let up_v = fn_return_expr(&sema.ast, "up_val");
        let sv = sema.try_fold(up_v).expect("FENV_ROUND FE_UPWARD alone must fold");
        assert_eq!(scalar_f64_bits(&sema.ast.consts, sv), Some(0x3FD5_5555_5555_5556));

        {
            let mut oven = Oven::new(Budget::default());
            let mut b = ClientBridge::new(&sema.ast);
            let ov = oven.try_fold(&mut b, up_v).expect("Oven::try_fold FE_UPWARD");
            assert_eq!(scalar_f64_bits(&b.consts, ov), Some(0x3FD5_5555_5555_5556));
        }

        let cmp_n = fn_return_expr(&sema.ast, "up_cmp_nearest");
        assert_non_manifest_folds_int(sema, cmp_n, 0, "up_cmp_nearest");
        let cmp_u = fn_return_expr(&sema.ast, "up_cmp_upward");
        assert_non_manifest_folds_int(sema, cmp_u, 1, "up_cmp_upward");

        // NaN comparison under constrained FENV_ROUND declines (matches clang).
        let nan_e = fn_return_expr(&sema.ast, "up_nan_eq");
        assert_non_manifest_declines(sema, nan_e, "up_nan_eq");

        // FENV_ACCESS ON + FENV_ROUND FE_UPWARD: non-manifest declines, manifest folds upward.
        let both = fn_return_expr(&sema.ast, "up_and_fenv");
        assert_non_manifest_declines(sema, both, "up_and_fenv");
        let mut oven = Oven::new(Budget::default());
        let mut b = ClientBridge::new(&sema.ast);
        let mv = oven.fold_manifest(&mut b, both).expect("fold_manifest up_and_fenv");
        assert_eq!(scalar_f64_bits(&b.consts, mv), Some(0x3FD5_5555_5555_5556));
    });
}

#[test]
fn c23_static_init_and_non_manifest_fold() {
    let src = r"
#pragma STDC FENV_ACCESS ON
double g = 1.0 / 3.0;
int f(void) {
    static double sl = 1.0 / 3.0;
    return (int)sl;
}
int inexact_cmp(void) { return 1.0 / 3.0 == 0.3333333333333333; }
int exact_add(void) { return 1.0 + 1.0 == 2.0; }
";
    let opts = ParseOptions { c: Some(CStd::C23), ..ParseOptions::default() };
    with_sema(src, &opts, |sema| {
        let inexact = fn_return_expr(&sema.ast, "inexact_cmp");
        assert_non_manifest_declines(sema, inexact, "c23:inexact_cmp");
        let exact = fn_return_expr(&sema.ast, "exact_add");
        assert_non_manifest_folds_int(sema, exact, 1, "c23:exact_add");
    });
}
