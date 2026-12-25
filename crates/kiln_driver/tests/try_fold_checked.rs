//! Checked silent folding via `Oven::try_fold_checked` / `fold_rvalue_checked`
//! / `fold_manifest_checked` and `Sema::*_checked` (spec/oven.md "Checked
//! silent folds", WP-3772).
//!
//! Silent entry points (`try_fold`, `fold_rvalue`, `fold_manifest`) accept
//! certain behaviours that a non-silent manifest evaluation at
//! `-fclang-compat=22` rejects (for example, out-of-range unscoped enum
//! conversions, fold-only `reinterpret_cast`/C-library continuations, lax
//! reads of non-constexpr variables). Checked silent folds let tooling clients
//! choose between value+flags (`FoldPolicy::Report`) and decline-on-reliance
//! (`FoldPolicy::Strict`) while existing silent entry points keep their exact
//! behaviour.

mod scratch;

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::consts::{ConstStore, Scalar};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_ast::types::RecordLayout;
use kiln_diag::{Diag, DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_lex::literal::{EncodingParams, LiteralOptions};
use kiln_oven::{FoldFlags, FoldPolicy, FoldValue, Oven, SemaBridge, Subobject, SubobjectId};
use kiln_parse::{ConstexprLimits, ParseOptions, Parser, TokenSource, new_sema, parse_tu};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::Sema;
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

struct ClientBridge<'a> {
    ast: &'a mut Ast,
    cxx_year: u32,
}

impl SemaBridge for ClientBridge<'_> {
    fn ast(&self) -> &Ast {
        self.ast
    }

    fn cxx_year(&self) -> u32 {
        self.cxx_year
    }

    fn ensure_body(&mut self, f: DeclId, _oven: &mut Oven) -> Option<StmtId> {
        let d = self.ast.definition(f)?;
        self.ast.decls.function(d)?.body
    }

    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        self.ast.layouts.get(record)
    }

    fn opaque_size_align(&mut self, _ty: QualType) -> (u64, u32) {
        (0, 1)
    }

    fn decl_align(&mut self, _d: DeclId) -> u64 {
        0
    }

    fn alignof_decl(&mut self, _d: DeclId) -> u64 {
        0
    }

    fn final_overrider(
        &mut self,
        most_derived: DeclId,
        at: SubobjectId,
        method: DeclId,
    ) -> Option<(DeclId, SubobjectId)> {
        let first = self.ast.first(most_derived);
        self.ast.virtuals.get(first)?.final_overrider(at, method)
    }

    fn subobjects(&mut self, record: DeclId) -> &[Subobject] {
        let first = self.ast.first(record);
        self.ast.virtuals.get(first).map_or(&[], |v| &v.subobjects)
    }

    fn consts(&mut self) -> &mut ConstStore {
        &mut self.ast.consts
    }

    fn diag(&mut self, _d: Diag) {}

    fn set_temporary_value(&mut self, t: DeclId, v: ConstValueId) {
        let _ = self.ast.decls.set_lifetime_extended_value(t, v);
    }

    fn lvalue_ref_to(&mut self, t: QualType) -> Option<QualType> {
        Some(self.ast.types.lvalue_ref_to(t))
    }
}

fn parse_ast_compat(
    src: &str,
    std: Std,
    clang_compat: u32,
    allow_enum_warn: bool,
) -> (Ast, Arc<Interner>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let mut diag_opts = DiagOptions::default();
    if allow_enum_warn {
        assert!(diag_opts.parse_arg("-Wno-enum-constexpr-conversion"));
    }
    let engine = DiagEngine::new(&sm, &diag_opts, sink.clone());
    let opts = ParseOptions { std, gnu: true, clang_compat, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let errs: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    assert!(errs.is_empty(), "unexpected errors (compat={clang_compat}): {errs:?}\n{src}");
    drop(engine);
    (tu.ast, interner)
}

fn with_sema_compat<R>(
    src: &str,
    std: Std,
    clang_compat: u32,
    f: impl FnOnce(&mut Sema<'_, '_>, &Interner) -> R,
) -> R {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std, gnu: true, clang_compat, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let mut pp_opts = PpOptions::new(std);
    pp_opts.parser_pragmas = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.enter_main_file(file);
    let sema = new_sema(Arc::clone(&interner), &engine, target, &opts, ConstexprLimits::default());
    let mut parser = Parser::new(
        sema,
        TokenSource::new(pp, &engine),
        LiteralOptions::new(std, EncodingParams::default()),
    );
    parser.parse_translation_unit();
    let mut sema = parser.into_sema();
    let errs: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    assert!(errs.is_empty(), "unexpected errors (compat={clang_compat}): {errs:?}\n{src}");
    f(&mut sema, &interner)
}

fn return_expr_of(ast: &Ast, interner: &Interner, fn_name: &str) -> ExprId {
    let sym = interner.get(fn_name).unwrap_or_else(|| panic!("no symbol {fn_name}"));
    let f = (1..=ast.decls.len())
        .map(|i| DeclId::new(i as u32))
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Function
                && ast.decls.get(d).name().as_ident() == Some(sym)
                && ast.decls.function(d).and_then(|x| x.body).is_some()
        })
        .unwrap_or_else(|| panic!("no function definition {fn_name}"));
    let body = ast.decls.function(f).and_then(|x| x.body).unwrap();
    for s in ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)) {
        if ast.stmts.get(s).kind() == kiln_ast::stmt::StmtKind::ReturnStmt
            && let Some(e) = ast.stmts.return_value(s)
        {
            return e;
        }
    }
    panic!("no return expr in {fn_name}");
}

fn scalar_int(ast: &Ast, cv: ConstValueId) -> Option<i128> {
    match ast.consts.scalar(cv)? {
        Scalar::Int { bits, signed, .. } => {
            if signed {
                bits.to_i128()
            } else {
                bits.to_u128().and_then(|u| i128::try_from(u).ok())
            }
        }
        Scalar::Bool { value, .. } => Some(i128::from(value)),
        _ => None,
    }
}

fn assert_checked_enum_case(
    oven: &mut Oven,
    bridge: &mut ClientBridge<'_>,
    e: ExprId,
    expected: i128,
    ctx: &str,
) {
    assert_eq!(
        oven.try_fold(bridge, e).and_then(|cv| scalar_int(bridge.ast, cv)),
        Some(expected),
        "{ctx} unchecked try_fold"
    );
    assert_eq!(
        oven.fold_rvalue(bridge, e).and_then(|cv| scalar_int(bridge.ast, cv)),
        Some(expected),
        "{ctx} unchecked fold_rvalue"
    );
    assert_eq!(
        oven.fold_manifest(bridge, e).and_then(|cv| scalar_int(bridge.ast, cv)),
        Some(expected),
        "{ctx} unchecked fold_manifest"
    );

    for (label, rep, strict) in [
        (
            "try_fold_checked",
            oven.try_fold_checked(bridge, e, FoldPolicy::Report),
            oven.try_fold_checked(bridge, e, FoldPolicy::Strict),
        ),
        (
            "fold_rvalue_checked",
            oven.fold_rvalue_checked(bridge, e, FoldPolicy::Report),
            oven.fold_rvalue_checked(bridge, e, FoldPolicy::Strict),
        ),
        (
            "fold_manifest_checked",
            oven.fold_manifest_checked(bridge, e, FoldPolicy::Report),
            oven.fold_manifest_checked(bridge, e, FoldPolicy::Strict),
        ),
    ] {
        let fv = rep.unwrap_or_else(|| panic!("{ctx} {label} Report returned None"));
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(expected));
        assert!(fv.relied_on_rejected(), "{ctx} {label} must report reliance");
        assert!(fv.flags.contains(FoldFlags::ENUM_RANGE), "{ctx} {label} flags={:?}", fv.flags);
        assert_eq!(fv.strict_value(), None);
        assert_eq!(strict, None, "{ctx} {label} Strict must decline");
    }
}

#[test]
fn enum_range_root_and_call_depths_compat_19_and_22() {
    let src = r"
enum E { A, B };
enum Neg { N = -1, P = 1 };
constexpr int via(int v) { return E(v); }
constexpr int via2(int v) { return via(v); }

struct Ctor {
  int x;
  constexpr Ctor(int v) : x(E(v)) {}
};
struct Dtor {
  int v;
  constexpr ~Dtor() { (void)E(v); }
};
constexpr int via_dtor(int v) {
  Dtor d{v};
  return 42;
}
struct Dmi {
  E e = E(5);
  int x = 7;
};
constexpr Ctor ct_layout(0);
constexpr Dtor dt_layout{0};
constexpr Dmi dmi_layout{E::A, 0};
constexpr auto lam_stateless = [](int v) { return (int)E(v); };
constexpr int lam_stateless_layout = lam_stateless(0);
constexpr int via_lambda_ref(int v) {
  return [&] { return (int)E(v); }();
}
constexpr int lam_ref_layout = via_lambda_ref(0);

int f_root() { return E(5); }
int f_via() { return via(5); }
int f_via2() { return via2(5); }
int f_ctor() { return Ctor(5).x; }
int f_dtor() { return via_dtor(5); }
int f_dmi() { return Dmi{}.x; }
int f_lambda_stateless() { return lam_stateless(5); }
int f_lambda_ref() { return via_lambda_ref(5); }
int f_neg_hi() { return Neg(2); }
int f_neg_lo() { return Neg(-3); }
";
    let cases = [
        ("f_root", 5),
        ("f_via", 5),
        ("f_via2", 5),
        ("f_ctor", 5),
        ("f_dtor", 42),
        ("f_dmi", 7),
        ("f_lambda_stateless", 5),
        ("f_lambda_ref", 5),
        ("f_neg_hi", 2),
        ("f_neg_lo", -3),
    ];

    for compat in [19, 22] {
        for inlining in [true, false] {
            let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, compat, false);
            let mut oven = Oven::new(kiln_oven::Budget::default());
            oven.set_clang_compat(compat);
            oven.set_inlining(inlining);

            for (name, expected) in cases {
                let e = return_expr_of(&ast, &interner, name);
                let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
                let ctx = format!("{name} (compat={compat}, inlining={inlining})");
                assert_checked_enum_case(&mut oven, &mut bridge, e, expected, &ctx);
            }
        }
    }
}

#[test]
fn leaf_fast_path_and_memo_and_global_cache() {
    let src = r"
enum E { A, B };
constexpr int clean(int n) { return n + 1; }
constexpr int via(int v) { return E(v); }
constexpr int k = 10;
const E bad_const = E(5);
const int bad_via = via(5);
constexpr int read_bad_via() { return bad_via; }

int f_leaf_lit() { return 1 + 2 * 3; }
int f_leaf_var() { return k + 4; }
int f_clean_call() { return clean(6); }
int f_bad_call() { return via(5); }
int f_bad_const() { return bad_const; }
int f_bad_via() { return bad_via; }
int f_bad_via_then_call() { return bad_via + read_bad_via(); }
int f_read_bad_via() { return read_bad_via(); }
";
    // C++23: at compat 22 `read_bad_via` reads a variable whose verdict is "not
    // constant", an error before C++23 ("never produces a constant expression").
    for compat in [19, 22] {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx23, compat, false);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(compat);

        // 1. Leaf fast path for clean expressions.
        for (name, want) in [("f_leaf_lit", 7), ("f_leaf_var", 14)] {
            let e = return_expr_of(&ast, &interner, name);
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
            // First fold populates global for `k`; second hits leaf fast path.
            let _ = oven.try_fold(&mut bridge, e);
            assert!(
                oven.try_fold_leaf(&mut bridge, e).flatten().is_some(),
                "{name} should take the leaf fast path"
            );
            let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, fv.value), Some(want));
            assert_eq!(fv.flags, FoldFlags::NONE);
            assert!(!fv.relied_on_rejected());
            assert_eq!(fv.strict_value(), Some(fv.value));
            let strict = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict).unwrap();
            assert_eq!(strict, fv);
        }

        // 2. Memo hit for a clean callee: second fold hits memo and reports NONE.
        {
            let e = return_expr_of(&ast, &interner, "f_clean_call");
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
            let r1 = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
            let r2 = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, r1.value), Some(7));
            assert_eq!(scalar_int(bridge.ast, r2.value), Some(7));
            assert_eq!(r1.flags, FoldFlags::NONE);
            assert_eq!(r2.flags, FoldFlags::NONE);
        }

        // 3. Rejected callee folded unchecked first, then checked twice.
        {
            let e = return_expr_of(&ast, &interner, "f_bad_call");
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
            assert_eq!(
                oven.try_fold(&mut bridge, e).and_then(|cv| scalar_int(bridge.ast, cv)),
                Some(5)
            );
            for round in 1..=2 {
                let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
                assert_eq!(scalar_int(bridge.ast, fv.value), Some(5));
                assert!(
                    fv.flags.contains(FoldFlags::ENUM_RANGE),
                    "f_bad_call round {round} lost ENUM_RANGE (compat={compat})"
                );
                assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
            }
        }

        // 4 & 5. Global cache hits and verified-memo flags on rejected globals.
        assert_global_cache_and_memo_cases(&mut ast, &interner, &mut oven, compat);
    }
}

fn assert_global_cache_and_memo_cases(
    ast: &mut Ast,
    interner: &Interner,
    oven: &mut Oven,
    compat: u32,
) {
    // At compat 19, `const` integral/enum vars initialized by out-of-range
    // enums stay constant-initialized (matching clang 19), so `try_fold`
    // succeeds and `try_fold_checked` reports `ENUM_RANGE`.
    // At compat 22 (WP-3787), `fix_const_int_init` records `NotConstant`
    // (matching clang 22), so strict `try_fold` declines while lax
    // `fold_rvalue` folds and `fold_rvalue_checked` reports
    // `LAX_READ | ENUM_RANGE`.
    for name in ["f_bad_const", "f_bad_via"] {
        let e = return_expr_of(ast, interner, name);
        let mut bridge = ClientBridge { ast, cxx_year: 2020 };
        if compat < 22 {
            assert_eq!(
                oven.try_fold(&mut bridge, e).and_then(|cv| scalar_int(bridge.ast, cv)),
                Some(5)
            );
            for round in 1..=2 {
                let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
                assert_eq!(scalar_int(bridge.ast, fv.value), Some(5));
                assert!(
                    fv.flags.contains(FoldFlags::ENUM_RANGE),
                    "{name} round {round} lost ENUM_RANGE (compat={compat})"
                );
                assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
            }
        } else {
            assert_eq!(oven.try_fold(&mut bridge, e), None);
            assert_eq!(
                oven.fold_rvalue(&mut bridge, e).and_then(|cv| scalar_int(bridge.ast, cv)),
                Some(5)
            );
            for round in 1..=2 {
                let fv = oven.fold_rvalue_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
                assert_eq!(scalar_int(bridge.ast, fv.value), Some(5));
                assert!(
                    fv.flags.contains(FoldFlags::LAX_READ | FoldFlags::ENUM_RANGE),
                    "{name} round {round} expected LAX_READ|ENUM_RANGE, got {:?} (compat={compat})",
                    fv.flags
                );
                assert_eq!(oven.fold_rvalue_checked(&mut bridge, e, FoldPolicy::Strict), None);
            }
        }
    }

    let e_combo = return_expr_of(ast, interner, "f_bad_via_then_call");
    let e_only = return_expr_of(ast, interner, "f_read_bad_via");
    let mut bridge = ClientBridge { ast, cxx_year: 2020 };
    if compat < 22 {
        assert_eq!(
            oven.try_fold(&mut bridge, e_combo).and_then(|cv| scalar_int(bridge.ast, cv)),
            Some(10)
        );
        let fv = oven.try_fold_checked(&mut bridge, e_only, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(5));
        assert!(
            fv.flags.contains(FoldFlags::ENUM_RANGE),
            "read_bad_via must report ENUM_RANGE after f_bad_via_then_call (compat={compat})"
        );
    } else {
        assert_eq!(
            oven.fold_rvalue(&mut bridge, e_combo).and_then(|cv| scalar_int(bridge.ast, cv)),
            Some(10)
        );
        let fv = oven.fold_rvalue_checked(&mut bridge, e_only, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(5));
        assert!(
            fv.flags.contains(FoldFlags::LAX_READ | FoldFlags::ENUM_RANGE),
            "read_bad_via must report LAX_READ|ENUM_RANGE (compat={compat}), got {:?}",
            fv.flags
        );
    }
}

#[test]
fn pre_evaluated_constexpr_oob_enum_variable_compat_19() {
    let src = r"
enum E { A, B };
constexpr E bad = E(5);
int f_read_bad() { return bad; }
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, true);
    let e = return_expr_of(&ast, &interner, "f_read_bad");
    let mut oven = Oven::new(kiln_oven::Budget::default());
    oven.set_clang_compat(19);
    let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

    // Unchecked first (resolves `bad` into globals), then checked twice (second would hit leaf_read if unguarded).
    assert_eq!(oven.try_fold(&mut bridge, e).and_then(|cv| scalar_int(bridge.ast, cv)), Some(5));
    for round in 1..=2 {
        let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(5));
        assert!(
            fv.flags.contains(FoldFlags::ENUM_RANGE),
            "pre-evaluated constexpr E bad round {round} must report ENUM_RANGE"
        );
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }
}

#[test]
fn inventoried_non_constant_ops_lax_reads_and_extensions() {
    let src = r#"
enum E { A, B };
extern "C" unsigned long strlen(const char *);
void fn_target();
struct S { int v; };
int runtime_x;
const double d_clean = 2.5;
const double d_oob = (double)E(5);
const int cx_refold = __builtin_is_constant_evaluated() ? runtime_x : 9;

long f_reinterp() { return reinterpret_cast<long>((int *)0); }
long f_cstyle_ptr_int() { return (long)(void *)0; }
bool f_fnptr_void() { return (void *)&fn_target != nullptr; }
unsigned long f_strlen() { return strlen("abc"); }
int f_lax_double() { return (int)d_clean; }
int f_lax_oob() { return (int)d_oob; }
int f_lax_refold() { return cx_refold; }
bool f_addr_of_lax() { return &d_clean != nullptr; }
void f_lambda_capture() {
  constexpr S cs{7};
  auto lam = [=] { return (&cs)->v; };
  (void)lam;
}
double f_fp_div0() { return 1.0 / 0.0; }
constexpr int make_leak() { int *p = new int(3); return *p; }
int f_leak() { return make_leak(); }
"#;

    for compat in [19, 22] {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, compat, false);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(compat);

        // 1. Op::Cce: reinterpret_cast, C-style ptr->int, strlen (C++).
        for (name, want) in [("f_reinterp", 0), ("f_cstyle_ptr_int", 0), ("f_strlen", 3)] {
            let e = return_expr_of(&ast, &interner, name);
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
            let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, fv.value), Some(want), "{name} compat={compat}");
            assert!(
                fv.flags.contains(FoldFlags::NON_CONSTANT_OP),
                "{name} must report NON_CONSTANT_OP, got {:?} (compat={compat})",
                fv.flags
            );
            assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
            // Manifest fold already declines Op::Cce.
            assert_eq!(oven.fold_manifest_checked(&mut bridge, e, FoldPolicy::Report), None);
        }

        // C-style function-pointer to void* emits Op::Cce at compat >= 22.
        if compat >= 22 {
            let e = return_expr_of(&ast, &interner, "f_fnptr_void");
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
            let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, fv.value), Some(1));
            assert!(fv.flags.contains(FoldFlags::NON_CONSTANT_OP));
            assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
        }

        // 2. Lax reads (`fold_rvalue_checked` vs `try_fold_checked`).
        {
            let e_d = return_expr_of(&ast, &interner, "f_lax_double");
            let e_oob = return_expr_of(&ast, &interner, "f_lax_oob");
            let e_refold = return_expr_of(&ast, &interner, "f_lax_refold");
            let e_addr = return_expr_of(&ast, &interner, "f_addr_of_lax");
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

            // Strict try_fold already rejects lax reads.
            assert_eq!(oven.try_fold_checked(&mut bridge, e_d, FoldPolicy::Report), None);
            assert_eq!(oven.try_fold_checked(&mut bridge, e_refold, FoldPolicy::Report), None);

            // Lax fold_rvalue accepts and reports LAX_READ.
            let fv_d = oven.fold_rvalue_checked(&mut bridge, e_d, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, fv_d.value), Some(2));
            assert_eq!(fv_d.flags, FoldFlags::LAX_READ);
            assert_eq!(oven.fold_rvalue_checked(&mut bridge, e_d, FoldPolicy::Strict), None);

            // Lax read of variable whose initializer also relied on ENUM_RANGE reports BOTH.
            let fv_oob = oven.fold_rvalue_checked(&mut bridge, e_oob, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, fv_oob.value), Some(5));
            assert!(fv_oob.flags.contains(FoldFlags::LAX_READ));
            assert!(fv_oob.flags.contains(FoldFlags::ENUM_RANGE));
            assert_eq!(oven.fold_rvalue_checked(&mut bridge, e_oob, FoldPolicy::Strict), None);

            // Refolded non-constant variable reports LAX_READ.
            let fv_ref =
                oven.fold_rvalue_checked(&mut bridge, e_refold, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, fv_ref.value), Some(9));
            assert_eq!(fv_ref.flags, FoldFlags::LAX_READ);
            assert_eq!(oven.fold_rvalue_checked(&mut bridge, e_refold, FoldPolicy::Strict), None);

            // Taking the address of a lax variable without reading it is valid (NONE).
            let fv_addr =
                oven.fold_rvalue_checked(&mut bridge, e_addr, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, fv_addr.value), Some(1));
            assert_eq!(fv_addr.flags, FoldFlags::NONE);
        }

        // 3. Lambda by-copy capture redirect (`fold_outer`) and codegen extensions.
        assert_capture_and_extensions(&mut ast, &interner, &mut oven);
    }
}

fn assert_capture_and_extensions(ast: &mut Ast, interner: &Interner, oven: &mut Oven) {
    let v_sym = interner.get("v").unwrap();
    let cap_member = (1..=ast.exprs.len())
        .map(|i| ExprId::new(i as u32))
        .find(|&e| {
            ast.exprs.get(e).kind() == ExprKind::MemberExpr
                && ast.decls.get(ast.exprs.decl(e)).name().as_ident() == Some(v_sym)
        })
        .expect("member expr (&cs)->v inside lambda");
    let e_fp = return_expr_of(ast, interner, "f_fp_div0");
    let e_lk = return_expr_of(ast, interner, "f_leak");
    let mut bridge = ClientBridge { ast, cxx_year: 2020 };

    let fv = oven.try_fold_checked(&mut bridge, cap_member, FoldPolicy::Report).unwrap();
    assert_eq!(scalar_int(bridge.ast, fv.value), Some(7));
    assert!(fv.flags.contains(FoldFlags::LAX_READ), "capture redirect flags={:?}", fv.flags);
    assert_eq!(oven.try_fold_checked(&mut bridge, cap_member, FoldPolicy::Strict), None);

    assert_eq!(oven.try_fold_checked(&mut bridge, e_fp, FoldPolicy::Report), None);
    assert_eq!(oven.try_fold_checked(&mut bridge, e_lk, FoldPolicy::Report), None);

    oven.set_fold_float_ub(true);
    let fv_fp = oven.try_fold_checked(&mut bridge, e_fp, FoldPolicy::Report).unwrap();
    assert!(fv_fp.flags.contains(FoldFlags::FOLD_EXTENSION));
    assert_eq!(oven.try_fold_checked(&mut bridge, e_fp, FoldPolicy::Strict), None);
    oven.set_fold_float_ub(false);

    oven.set_fold_leaks(true);
    let fv_lk = oven.try_fold_checked(&mut bridge, e_lk, FoldPolicy::Report).unwrap();
    assert_eq!(scalar_int(bridge.ast, fv_lk.value), Some(3));
    assert!(fv_lk.flags.contains(FoldFlags::FOLD_EXTENSION));
    assert_eq!(oven.try_fold_checked(&mut bridge, e_lk, FoldPolicy::Strict), None);
    oven.set_fold_leaks(false);
}

#[test]
fn pre_cxx20_non_constant_ops_reported() {
    let src = r"
struct Uninit { int x; };
constexpr int use_uninit(bool b) {
  if (b) {
    Uninit u;
    u.x = 7;
    return u.x;
  }
  return 0;
}
constexpr int use_new(bool b) {
  if (b) {
    int *p = new int(9);
    int v = *p;
    delete p;
    return v;
  }
  return 0;
}
constexpr Uninit u_layout{0};
int f_uninit() { return use_uninit(true); }
int f_new() { return use_new(true); }
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx17, 22, false);
    let mut oven = Oven::new(kiln_oven::Budget::default());
    oven.set_clang_compat(22);

    for (name, want) in [("f_uninit", 7), ("f_new", 9)] {
        let e = return_expr_of(&ast, &interner, name);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2017 };
        let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(want));
        assert!(fv.flags.contains(FoldFlags::NON_CONSTANT_OP));
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
        assert_eq!(oven.fold_manifest_checked(&mut bridge, e, FoldPolicy::Report), None);
    }
}

#[test]
fn nested_trials_and_abandoned_speculation_and_negative_controls() {
    let src = r"
enum E { A, B };
enum Neg { N = -1, P = 1 };
enum F : int { FA };
enum class Sc { A };
int runtime_x;

int f_bcp_used_ub() { return __builtin_constant_p(E(5)) ? 10 : 20; }
int f_bcp_abandoned_ub() { return __builtin_constant_p((E(5), runtime_x)) ? 10 : 20; }
int f_bcp_fold_cce() { return __builtin_constant_p(1) ? (long)(void *)0 : 1; }
int f_bcp_fold_enum() { return __builtin_constant_p(1) ? (int)E(5) : 0; }
int f_uneval_cond() { return 0 ? (int)E(5) : (int)E(0); }
bool f_uneval_land() { return false && (E(5) == E::A); }
int f_in_range_0() { return E(0); }
int f_in_range_1() { return E(1); }
int f_neg_in_range() { return Neg(-2); }
int f_fixed() { return F(99); }
int f_scoped() { return (int)Sc(99); }
";
    for compat in [19, 22] {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, compat, false);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(compat);

        // Op::Fold arm with out-of-range enum -> propagates ENUM_RANGE.
        {
            let e = return_expr_of(&ast, &interner, "f_bcp_fold_enum");
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
            let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
            assert_eq!(
                scalar_int(bridge.ast, fv.value),
                Some(5),
                "f_bcp_fold_enum compat={compat}"
            );
            assert!(
                fv.flags.contains(FoldFlags::ENUM_RANGE),
                "f_bcp_fold_enum must report ENUM_RANGE, got {:?} (compat={compat})",
                fv.flags
            );
            assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
        }

        // Speculative __builtin_constant_p sub-trials (excluded by design — compat-22 evaluate
        // accepts them), unevaluated branches, Op::Fold CCE, and negative controls -> NONE.
        for (name, want) in [
            ("f_bcp_used_ub", 10),
            ("f_bcp_abandoned_ub", 20),
            ("f_bcp_fold_cce", 0),
            ("f_uneval_cond", 0),
            ("f_uneval_land", 0),
            ("f_in_range_0", 0),
            ("f_in_range_1", 1),
            ("f_neg_in_range", -2),
            ("f_fixed", 99),
            ("f_scoped", 99),
        ] {
            let e = return_expr_of(&ast, &interner, name);
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
            let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, fv.value), Some(want), "{name} compat={compat}");
            assert_eq!(
                fv.flags,
                FoldFlags::NONE,
                "{name} must NOT set any reliance flag (compat={compat})"
            );
            let strict = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict).unwrap();
            assert_eq!(strict, FoldValue { value: fv.value, flags: FoldFlags::NONE });
        }
    }
}

#[test]
fn sema_checked_fold_entrypoints() {
    let src = r"
enum E { A, B };
constexpr int via(int v) { return E(v); }
const double d = 3.5;
int f_ub() { return via(5); }
int f_ok() { return via(1); }
int f_lax() { return (int)d; }
int f_inline_lambda() { return [&] { return (int)E(5); }(); }
";
    for compat in [19, 22] {
        with_sema_compat(src, Std::Cxx20, compat, |sema, interner| {
            let e_ub = return_expr_of(&sema.ast, interner, "f_ub");
            let e_ok = return_expr_of(&sema.ast, interner, "f_ok");
            let e_lax = return_expr_of(&sema.ast, interner, "f_lax");
            let e_closure = return_expr_of(&sema.ast, interner, "f_inline_lambda");

            let rep = sema.try_fold_checked(e_ub, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(&sema.ast, rep.value), Some(5));
            assert!(rep.flags.contains(FoldFlags::ENUM_RANGE));
            assert_eq!(sema.try_fold_checked(e_ub, FoldPolicy::Strict), None);

            let ok = sema.try_fold_checked(e_ok, FoldPolicy::Strict).unwrap();
            assert_eq!(scalar_int(&sema.ast, ok.value), Some(1));
            assert_eq!(ok.flags, FoldFlags::NONE);

            let lax = sema.fold_rvalue_checked(e_lax, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(&sema.ast, lax.value), Some(3));
            assert_eq!(lax.flags, FoldFlags::LAX_READ);
            assert_eq!(sema.fold_rvalue_checked(e_lax, FoldPolicy::Strict), None);

            let closure = sema.try_fold_checked(e_closure, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(&sema.ast, closure.value), Some(5));
            assert!(closure.flags.contains(FoldFlags::ENUM_RANGE));
            assert_eq!(sema.try_fold_checked(e_closure, FoldPolicy::Strict), None);
        });
    }
}

fn parse_errors_compat(
    src: &str,
    std: Std,
    clang_compat: u32,
    extra_diag_args: &[&str],
) -> Vec<String> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let mut diag_opts = DiagOptions::default();
    for arg in extra_diag_args {
        assert!(diag_opts.parse_arg(arg));
    }
    let engine = DiagEngine::new(&sm, &diag_opts, sink.clone());
    let opts = ParseOptions { std, gnu: true, clang_compat, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let _tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect()
}

// Review item 1: memo hit after an unchecked fold must NOT lose FoldFlags (fresh Oven).
#[test]
fn review1_memo_hit_after_unchecked_fold_preserves_flags() {
    let src = r"
enum E { A, B };
constexpr int via(int v) { return E(v); }
const int g = via(5);
constexpr int rd() { return g; }
int f() { return rd(); }
";
    // Compat 19: `g` is constant-initialized (`VarEvalState::Value`), `try_fold(rd())`
    // memoizes `rd()`, then `try_fold_checked(rd(), Strict)` must decline on a fresh Oven.
    {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, false);
        let e = return_expr_of(&ast, &interner, "f");
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

        assert_eq!(
            oven.try_fold(&mut bridge, e).and_then(|cv| scalar_int(bridge.ast, cv)),
            Some(5)
        );
        assert_eq!(
            oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict),
            None,
            "fresh Oven: try_fold_checked(rd(), Strict) after unchecked try_fold(rd()) must decline"
        );
        let rep = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, rep.value), Some(5));
        assert!(rep.flags.contains(FoldFlags::ENUM_RANGE), "flags={:?}", rep.flags);
        // Second checked fold hits verified memo and still declines under Strict.
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }

    // Also test a memoizable callee that relies on a compat-19 constexpr local / &*null:
    // unchecked fold memoizes it, checked fold must upgrade/detect it on a fresh Oven.
    let src_local = r"
enum E { A, B };
constexpr int via(int v) { return E(v); }
constexpr int rd_local() {
  const int g = via(5);
  return g;
}
int f_local() { return rd_local(); }
";
    for compat in [19, 22] {
        let (mut ast, interner) = parse_ast_compat(src_local, Std::Cxx20, compat, false);
        let e = return_expr_of(&ast, &interner, "f_local");
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(compat);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        if let Some(v) = oven.try_fold(&mut bridge, e) {
            assert_eq!(scalar_int(bridge.ast, v), Some(5));
            assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
            let rep = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
            assert!(rep.flags.contains(FoldFlags::ENUM_RANGE));
        }
    }
}

// Review item 2: `Value` global reached through a thawed pointer or pointer NTTP (fresh Oven).
#[test]
fn review2_thawed_pointer_and_pointer_nttp_to_tainted_global() {
    let src = r"
enum E { A, B };
constexpr int via(int v) { return E(v); }
const int g = via(5);
constexpr int rd2() {
  constexpr const int *p = &g;
  return *p;
}
template <const int *P>
constexpr int rd_nttp() {
  return *P;
}
int f_thaw() { return rd2(); }
int f_nttp() { return rd_nttp<&g>(); }
";
    // Compat 19: `g` is a `Value` global; first fold is checked directly on a fresh Oven.
    for name in ["f_thaw", "f_nttp"] {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, false);
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

        let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(5), "{name}");
        assert!(
            fv.flags.contains(FoldFlags::ENUM_RANGE),
            "{name} via thawed pointer/NTTP must report ENUM_RANGE, got {:?}",
            fv.flags
        );
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }

    // Also with `constexpr int cg = via(5);` under compat 19 `-Wno-enum-constexpr-conversion`.
    let src_cx = r"
enum E { A, B };
constexpr int via(int v) { return E(v); }
constexpr int cg = via(5);
constexpr int rd_cx() {
  constexpr const int *p = &cg;
  return *p;
}
template <const int *P>
constexpr int rd_cx_nttp() {
  return *P;
}
int f_cx_thaw() { return rd_cx(); }
int f_cx_nttp() { return rd_cx_nttp<&cg>(); }
";
    for name in ["f_cx_thaw", "f_cx_nttp"] {
        let (mut ast, interner) = parse_ast_compat(src_cx, Std::Cxx20, 19, true);
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

        let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(5), "{name}");
        assert!(
            fv.flags.contains(FoldFlags::ENUM_RANGE),
            "{name} must report ENUM_RANGE, got {:?}",
            fv.flags
        );
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }
}

// Review item 3: compat 19 values computed earlier by sema (`constexpr int n = via(5)`,
// `h<via(5)>()`, `ConstantExpr`, transitive constexpr) with `-Wno-enum-constexpr-conversion`.
#[test]
fn review3_compat19_sema_precomputed_non_enum_values() {
    let src = r"
enum E { A, B };
constexpr int via(int v) { return E(v); }
constexpr int n_global = via(5);
constexpr int n_chain = n_global;
constexpr int local_fn() {
  constexpr int n = via(5);
  return n;
}
template <int N>
constexpr int h() { return N; }
consteval int ce_via() { return via(5); }

int f_global_n() { return n_global; }
int f_chain_n() { return n_chain; }
int f_local_n() { return local_fn(); }
int f_nttp_call() { return h<via(5)>(); }
int f_consteval() { return ce_via(); }
int f_clean_nttp() { return h<5>(); }
";
    for name in ["f_global_n", "f_chain_n", "f_local_n", "f_nttp_call", "f_consteval"] {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, true);
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

        let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(5), "{name}");
        assert!(
            fv.flags.contains(FoldFlags::ENUM_RANGE),
            "{name} at compat 19 must report ENUM_RANGE, got {:?}",
            fv.flags
        );
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }

    // Negative control: `h<5>()` in the same TU must still report NONE.
    {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, true);
        let e = return_expr_of(&ast, &interner, "f_clean_nttp");
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(5));
        assert_eq!(fv.flags, FoldFlags::NONE);
    }
}

// Review item 4: speculative `__builtin_constant_p` trials must NOT merge flags (fresh Oven).
#[test]
fn review4_speculative_bcp_trials_produce_no_false_positives() {
    let src = r"
enum E { A, B };
const double d = 2.5;
int f_bcp_double() { return __builtin_constant_p(d); }
int f_bcp_reinterp() { return __builtin_constant_p((long)(void *)0); }
int f_bcp_enum() { return __builtin_constant_p(E(5)) ? 10 : 20; }
";
    for compat in [19, 22] {
        for (name, want) in [("f_bcp_double", 1), ("f_bcp_reinterp", 1), ("f_bcp_enum", 10)] {
            let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, compat, false);
            let e = return_expr_of(&ast, &interner, name);
            let mut oven = Oven::new(kiln_oven::Budget::default());
            oven.set_clang_compat(compat);
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

            let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
            assert_eq!(scalar_int(bridge.ast, fv.value), Some(want), "{name} compat={compat}");
            assert_eq!(
                fv.flags,
                FoldFlags::NONE,
                "{name} must NOT report false-positive flags (compat={compat})"
            );
            let strict = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict).unwrap();
            assert_eq!(strict, fv);
        }
    }
}

struct CountingBridge<'a> {
    inner: ClientBridge<'a>,
    diags: usize,
}

impl SemaBridge for CountingBridge<'_> {
    fn ast(&self) -> &Ast {
        self.inner.ast()
    }
    fn cxx_year(&self) -> u32 {
        self.inner.cxx_year()
    }
    fn ensure_body(&mut self, f: DeclId, o: &mut Oven) -> Option<StmtId> {
        self.inner.ensure_body(f, o)
    }
    fn ensure_layout(&mut self, r: DeclId) -> Option<&RecordLayout> {
        self.inner.ensure_layout(r)
    }
    fn opaque_size_align(&mut self, ty: QualType) -> (u64, u32) {
        self.inner.opaque_size_align(ty)
    }
    fn decl_align(&mut self, d: DeclId) -> u64 {
        self.inner.decl_align(d)
    }
    fn alignof_decl(&mut self, d: DeclId) -> u64 {
        self.inner.alignof_decl(d)
    }
    fn final_overrider(
        &mut self,
        m: DeclId,
        at: SubobjectId,
        meth: DeclId,
    ) -> Option<(DeclId, SubobjectId)> {
        self.inner.final_overrider(m, at, meth)
    }
    fn subobjects(&mut self, r: DeclId) -> &[Subobject] {
        self.inner.subobjects(r)
    }
    fn consts(&mut self) -> &mut ConstStore {
        self.inner.consts()
    }
    fn diag(&mut self, _d: Diag) {
        self.diags += 1;
    }
    fn set_temporary_value(&mut self, t: DeclId, v: ConstValueId) {
        self.inner.set_temporary_value(t, v);
    }
    fn lvalue_ref_to(&mut self, t: QualType) -> Option<QualType> {
        self.inner.lvalue_ref_to(t)
    }
}

// Review item 5 & 6: unchecked folds keep leaf fast path & memoization for compat-19 OOB enum
// globals, and compat-19 ConstantExpr does not re-emit enum diagnostics on unchecked uses.
#[test]
fn review5_and_6_unchecked_fast_path_memo_and_no_extra_diag() {
    let src = r"
enum Foo { A = 0, B = 1 };
constexpr Foo kInvalid = static_cast<Foo>(-1);
constexpr int get_inv() { return (int)kInvalid; }
int f_leaf() { return (int)kInvalid; }
int f_call() { return get_inv(); }
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, true);
    let e_leaf = return_expr_of(&ast, &interner, "f_leaf");
    let e_call = return_expr_of(&ast, &interner, "f_call");
    let mut oven = Oven::new(kiln_oven::Budget::default());
    oven.set_clang_compat(19);
    let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

    // First unchecked fold resolves `kInvalid`; second MUST hit leaf fast path.
    assert_eq!(
        oven.try_fold(&mut bridge, e_leaf).and_then(|cv| scalar_int(bridge.ast, cv)),
        Some(-1)
    );
    assert!(
        oven.try_fold_leaf(&mut bridge, e_leaf).flatten().is_some(),
        "unchecked read of compat-19 kInvalid must keep the leaf fast path"
    );

    // Calls to `get_inv()` MUST memoize and hit memo on the second evaluation
    // (disable inlining so the call actually consults the memo table).
    oven.set_inlining(false);
    let ctx = kiln_oven::EvalContext::new(kiln_oven::EvalKind::Other, kiln_source::Loc::INVALID);
    assert_eq!(
        oven.evaluate(&mut bridge, e_call, ctx).ok().and_then(|cv| scalar_int(bridge.ast, cv)),
        Some(-1)
    );
    assert_eq!(
        oven.evaluate(&mut bridge, e_call, ctx).ok().and_then(|cv| scalar_int(bridge.ast, cv)),
        Some(-1)
    );
    let hits = oven.stats().records().last().map_or(0, |r| r.memo_hits);
    assert!(hits >= 1, "get_inv() reading compat-19 kInvalid must hit memo (got hits={hits})");

    // Checked folds on both must STILL report ENUM_RANGE and decline under Strict.
    for (name, e) in [("f_leaf", e_leaf), ("f_call", e_call)] {
        let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(-1), "{name}");
        assert!(fv.flags.contains(FoldFlags::ENUM_RANGE), "{name} flags={:?}", fv.flags);
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }

    // Compat-19 out-of-range enum ConstantExpr: evaluating a use with enum_range_check
    // must NOT re-emit the enum diagnostic on the ConstantExpr use (item 6).
    let src_ce = r"
enum E { A, B };
consteval E make_oob() { return E(5); }
int f_use() { return make_oob(); }
";
    let (mut ast2, interner2) = parse_ast_compat(src_ce, Std::Cxx20, 19, true);
    let e_use = return_expr_of(&ast2, &interner2, "f_use");
    let mut oven2 = Oven::new(kiln_oven::Budget::default());
    oven2.set_clang_compat(19);
    let mut cb =
        CountingBridge { inner: ClientBridge { ast: &mut ast2, cxx_year: 2020 }, diags: 0 };
    let ctx =
        kiln_oven::EvalContext::new(kiln_oven::EvalKind::StaticAssert, kiln_source::Loc::INVALID);
    let _ = oven2.evaluate(&mut cb, e_use, ctx);
    assert_eq!(cb.diags, 0, "compat-19 ConstantExpr must not re-emit enum diagnostic on use");
    let fv = oven2.try_fold_checked(&mut cb, e_use, FoldPolicy::Report).unwrap();
    assert!(
        fv.flags.contains(FoldFlags::ENUM_RANGE),
        "ConstantExpr checked fold must still report ENUM_RANGE"
    );
}

// Review item 7 + WP-3787: `fix_const_int_init` must not record a Value at compat 22 for an
// initializer that relied on rejected behaviour (`static_assert(g == 5)` fails at compat 22,
// matching clang 22; still accepted at compat 19).
#[test]
fn review7_wp3787_const_int_init_static_assert_compat22() {
    let src_global = r"
enum E { A, B };
constexpr int via(int v) { return E(v); }
const int g = via(5);
static_assert(g == 5);
";
    let errs22 = parse_errors_compat(src_global, Std::Cxx20, 22, &[]);
    assert!(
        !errs22.is_empty(),
        "WP-3787: static_assert(g == 5) with `const int g = via(5)` must fail at compat 22"
    );
    let errs19 = parse_errors_compat(src_global, Std::Cxx20, 19, &[]);
    assert!(
        errs19.is_empty(),
        "const int g = via(5); static_assert(g == 5) must stay accepted at compat 19: {errs19:?}"
    );

    let src_local = r"
enum E { A, B };
constexpr int via(int v) { return E(v); }
void f() {
  const int g = via(5);
  static_assert(g == 5);
}
";
    let local_errs22 = parse_errors_compat(src_local, Std::Cxx20, 22, &[]);
    assert!(
        !local_errs22.is_empty(),
        "WP-3787: local `const int g = via(5); static_assert(g == 5);` must fail at compat 22"
    );
}

// Review item 8: inventory gaps — FP-environment ops and Op::Speculate failure exemption under
// `set_fold_c_static(true)` must report `FoldFlags::FOLD_EXTENSION` (fresh Oven).
#[test]
fn review8_inventory_gaps_fp_env_and_speculate_fold_c_static() {
    let src = r#"
#pragma STDC FENV_ACCESS ON
double f_fdiv() { return 1.0 / 3.0; }
bool f_fcmp() { return __builtin_nan("") < 1.0; }
float f_fcast() { return (float)1.1; }
float f_itof() { return (float)16777217; }
#pragma STDC FENV_ACCESS OFF
int runtime_x;
int f_spec() { return __builtin_constant_p(runtime_x); }
"#;
    for name in ["f_fdiv", "f_fcmp", "f_fcast", "f_itof"] {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 22, false);
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(22);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

        assert_eq!(
            oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report),
            None,
            "{name} default"
        );
        oven.set_fold_c_static(true);
        let fv = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("{name} should fold under fold_c_static"));
        assert!(
            fv.flags.contains(FoldFlags::FOLD_EXTENSION),
            "{name} under fold_c_static must report FOLD_EXTENSION, got {:?}",
            fv.flags
        );
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
        oven.set_fold_c_static(false);
    }

    {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 22, false);
        let e = return_expr_of(&ast, &interner, "f_spec");
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(22);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

        assert_eq!(oven.fold_rvalue_checked(&mut bridge, e, FoldPolicy::Report), None);
        oven.set_fold_c_static(true);
        let fv = oven.fold_rvalue_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(0));
        assert!(
            fv.flags.contains(FoldFlags::FOLD_EXTENSION),
            "Op::Speculate under fold_c_static must report FOLD_EXTENSION, got {:?}",
            fv.flags
        );
        assert_eq!(oven.fold_rvalue_checked(&mut bridge, e, FoldPolicy::Strict), None);
        oven.set_fold_c_static(false);
    }
}

// Review item 9: compat-19 checked folds must report strictest-level (compat 22) reliance for
// `(void*)&fn`, `&*null`, `&(*null).m`, `&(null->*mp)`, and past-the-end references, without
// changing unchecked compat-19 behaviour (fresh Oven).
#[test]
fn review9_compat19_strictest_level_semantics() {
    let src = r"
void fn_target();
struct S { int x; int y; };
constexpr int arr[2] = {1, 2};
constexpr int past_ref() {
  const int &r = arr[2];
  return &r == arr + 2;
}
constexpr bool cx_deref = (&*(int *)0 == nullptr);

bool f_fnptr() { return (void *)&fn_target != nullptr; }
bool f_deref_null() { return &*(int *)0 == nullptr; }
bool f_null_mem() { return &(*(S *)0).y == nullptr; }
bool f_null_mp() { constexpr int S::*mp = &S::y; return &(((S *)0)->*mp) == nullptr; }
int f_past_ref() { return past_ref(); }
bool f_cx_deref() { return cx_deref; }
";
    for (name, want) in [
        ("f_fnptr", 1),
        ("f_deref_null", 1),
        ("f_null_mem", 1),
        ("f_null_mp", 1),
        ("f_past_ref", 1),
        ("f_cx_deref", 1),
    ] {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, false);
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

        // Unchecked compat-19 fold keeps its exact behaviour.
        assert_eq!(
            oven.try_fold(&mut bridge, e).and_then(|cv| scalar_int(bridge.ast, cv)),
            Some(want),
            "{name} unchecked compat 19"
        );
        // Checked compat-19 fold reports NON_CONSTANT_OP (compat-22 strictest semantics).
        let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(want), "{name}");
        assert!(
            fv.flags.contains(FoldFlags::NON_CONSTANT_OP),
            "{name} at compat 19 must report NON_CONSTANT_OP, got {:?}",
            fv.flags
        );
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }
}

// Round-2 item 1: compat-22 TUs must never stamp `Ast::eval_rejected` (including under
// `static_init_facts`), normal compat-22 compiles must stay consistent on `static const int v = (E)5`
// and WP-3787 `const int g = via(5);`, and compat-19 must still propagate `S::v` -> `y`.
#[test]
fn round2_item1_compat22_no_eval_rejected_and_consistency() {
    // 1a. `static_init_facts` at compat 22 must NOT stamp `Ast::eval_rejected` even when
    // `Oven::static_init` folds a float-UB initializer (`FOLD_EXTENSION`).
    let src_facts = r"
const double d_inf = 1.0 / 0.0;
const int clean_i = 7;
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("facts.cpp", src_facts.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
    let opts = ParseOptions {
        std: Std::Cxx20,
        gnu: true,
        clang_compat: 22,
        static_init_facts: true,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert!(
        !tu.ast.has_eval_rejected(),
        "compat-22 TU with static_init_facts must keep Ast::eval_rejected == None"
    );

    // 1b. In-class `static const int v = (E)5;` + `const int y = S::v;`:
    // At compat 19 both `static_assert`s succeed and fresh-Oven checked folds report `ENUM_RANGE`.
    let src_inclass = r"
enum E { A, B };
struct S { static const int v = (E)5; };
const int y = S::v;
static_assert(S::v == 5);
static_assert(y == 5);
int f_sv() { return S::v; }
int f_y() { return y; }
";
    let (mut ast19, interner19) = parse_ast_compat(src_inclass, Std::Cxx20, 19, false);
    assert!(ast19.has_eval_rejected(), "compat-19 must record S::v and y reliance");
    for name in ["f_sv", "f_y"] {
        let e = return_expr_of(&ast19, &interner19, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast19, cxx_year: 2020 };
        let fv = oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).unwrap();
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(5), "{name}");
        assert!(
            fv.flags.contains(FoldFlags::ENUM_RANGE),
            "{name} at compat 19 must report ENUM_RANGE, got {:?}",
            fv.flags
        );
    }
    // At compat 22, `S::v = (E)5` is rejected at the member (matching clang-22 and main).
    let errs22 = parse_errors_compat(src_inclass, Std::Cxx20, 22, &[]);
    assert!(!errs22.is_empty(), "compat-22 must reject `static const int v = (E)5`");
}

// Round-2 item 2: template-argument reliance must survive instantiation (`decltype(y)::ok`,
// `h(y)` via deduction/substitution) for both pointer and integer NTTPs, while clean
// negative controls remain `NONE` (fresh Oven, compat 19).
#[test]
fn round2_item2_nttp_reliance_through_instantiation() {
    let src = r"
void fn();
template<void* P> struct Y { static constexpr bool ok = P != nullptr; };
constexpr Y<(void*)&fn> y{};
constexpr Y<nullptr> y0{};
template<void* P> constexpr bool h(Y<P>) { return P != nullptr; }

bool f_y_ok() { return decltype(y)::ok; }
bool f_y_h() { return h(y); }
bool f_y0_ok() { return decltype(y0)::ok; }
bool f_y0_h() { return h(y0); }

enum E { A, B };
constexpr int via(int v) { return (E)v; }
template<int N> struct Z { static constexpr int v = N; };
constexpr Z<via(5)> z{};
constexpr Z<5> z0{};
template<int N> constexpr int h_int(Z<N>) { return N; }

int f_z_v() { return decltype(z)::v; }
int f_z_h() { return h_int(z); }
int f_z0_v() { return decltype(z0)::v; }
int f_z0_h() { return h_int(z0); }
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, true);

    for (name, want, want_flag) in [
        ("f_y_ok", 1, Some(FoldFlags::NON_CONSTANT_OP)),
        ("f_y_h", 1, Some(FoldFlags::NON_CONSTANT_OP)),
        ("f_y0_ok", 0, None),
        ("f_y0_h", 0, None),
        ("f_z_v", 5, Some(FoldFlags::ENUM_RANGE)),
        ("f_z_h", 5, Some(FoldFlags::ENUM_RANGE)),
        ("f_z0_v", 5, None),
        ("f_z0_h", 5, None),
    ] {
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        let fv = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("{name} failed to fold"));
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(want), "{name}");
        if let Some(flag) = want_flag {
            assert!(fv.flags.contains(flag), "{name} must report {flag:?}, got {:?}", fv.flags);
            assert_eq!(
                oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict),
                None,
                "{name} Strict must decline"
            );
        } else {
            assert_eq!(
                fv.flags,
                FoldFlags::NONE,
                "{name} negative control must report NONE, got {:?}",
                fv.flags
            );
            assert!(
                oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict).is_some(),
                "{name} Strict must accept"
            );
        }
    }
}

struct ReadOnlyClientBridge<'a> {
    ast: &'a Ast,
    consts: ConstStore,
    cxx_year: u32,
}

impl SemaBridge for ReadOnlyClientBridge<'_> {
    fn ast(&self) -> &Ast {
        self.ast
    }
    fn cxx_year(&self) -> u32 {
        self.cxx_year
    }
    fn ensure_body(&mut self, f: DeclId, _oven: &mut Oven) -> Option<StmtId> {
        let d = self.ast.definition(f)?;
        self.ast.decls.function(d)?.body
    }
    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        self.ast.layouts.get(record)
    }
    fn opaque_size_align(&mut self, _ty: QualType) -> (u64, u32) {
        (0, 1)
    }
    fn decl_align(&mut self, _d: DeclId) -> u64 {
        0
    }
    fn alignof_decl(&mut self, _d: DeclId) -> u64 {
        0
    }
    fn final_overrider(
        &mut self,
        _dynamic: DeclId,
        _base: SubobjectId,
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
    fn set_temporary_value(&mut self, _t: DeclId, _v: ConstValueId) {}
    fn lvalue_ref_to(&mut self, _t: QualType) -> Option<QualType> {
        None
    }
}

fn check_bmi_imported_folds(fe: &kiln_driver::front_end::FrontEnd<'_, '_>) -> bool {
    for (name, want, want_enum) in
        [("u_x", 5, true), ("u_cx", 5, true), ("u_ce", 7, true), ("u_clean", 42, false)]
    {
        let e = return_expr_of(fe.ast, fe.interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let consts: ConstStore =
            kiln_snap::from_bytes(&kiln_snap::to_bytes(&fe.ast.consts)).unwrap();
        let mut bridge = ReadOnlyClientBridge { ast: fe.ast, consts, cxx_year: 2020 };
        let fv = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("{name} failed to fold"));
        let v = match bridge.consts.scalar(fv.value) {
            Some(Scalar::Int { bits, signed, .. }) => {
                if signed {
                    bits.to_i128()
                } else {
                    bits.to_u128().and_then(|u| i128::try_from(u).ok())
                }
            }
            _ => None,
        };
        assert_eq!(v, Some(want), "{name}");
        if want_enum {
            assert!(
                fv.flags.contains(FoldFlags::ENUM_RANGE),
                "{name} imported from BMI must report ENUM_RANGE, got {:?}",
                fv.flags
            );
            assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
        } else {
            assert_eq!(fv.flags, FoldFlags::NONE, "{name} must be clean, got {:?}", fv.flags);
        }
    }
    true
}

// Round-2 item 3: C++20 module declaration images (`IMAGE_VERSION` 114) must carry
// `Ast::eval_rejected` (both decls and exprs) so fresh-Oven checked folds in an importer
// report reliance on exported compat-19 constants.
#[test]
fn round2_item3_module_image_carries_eval_rejected() {
    use std::process::Command;

    let tmp = scratch::scratch("wp3772-bmi");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let mod_path = tmp.join("m.cppm");
    let pcm_path = tmp.join("m.pcm");
    let use_path = tmp.join("use.cpp");

    std::fs::write(
        &mod_path,
        r"export module m;
export enum E { A, B };
export constexpr int via(int v) { return (E)v; }
export const int mod_x = (E)5;
export constexpr int mod_cx = via(5);
export inline constexpr int mod_ce() {
  if constexpr ((E)5 == 5) { return 7; }
  return 0;
}
export const int mod_clean = 42;
",
    )
    .unwrap();
    std::fs::write(
        &use_path,
        r"import m;
int u_x() { return mod_x; }
int u_cx() { return mod_cx; }
int u_ce() { return mod_ce(); }
int u_clean() { return mod_clean; }
",
    )
    .unwrap();

    let build = Command::new(&kilnpp)
        .args([
            "-v",
            "-std=c++20",
            "-fclang-compat=19",
            "-Wno-enum-constexpr-conversion",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            mod_path.to_str().unwrap(),
            "-o",
            pcm_path.to_str().unwrap(),
        ])
        .output()
        .expect("build pcm");
    let build_err = String::from_utf8_lossy(&build.stderr);
    assert!(build.status.success(), "pcm build failed: {build_err}");
    assert!(
        build_err.contains("with a declaration image of "),
        "no declaration image written: {build_err}"
    );

    let mod_flag = format!("-fmodule-file=m={}", pcm_path.display());
    let import_check = Command::new(&kilnpp)
        .args([
            "-v",
            "-std=c++20",
            "-fclang-compat=19",
            "-fkiln-bmi-image",
            &mod_flag,
            "-fsyntax-only",
            use_path.to_str().unwrap(),
        ])
        .output()
        .expect("import pcm");
    let import_err = String::from_utf8_lossy(&import_check.stderr);
    assert!(import_check.status.success(), "pcm import failed: {import_err}");
    assert!(
        import_err.contains("imported 'm' from its declaration image"),
        "did not import from declaration image: {import_err}"
    );

    let args: Vec<String> = [
        "-std=c++20",
        "-fclang-compat=19",
        "-fkiln-bmi-image",
        &mod_flag,
        "-fsyntax-only",
        use_path.to_str().unwrap(),
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.own_thread = false;
    let rep =
        kiln_driver::front_end::run_front_end("kiln++", &args, opts, check_bmi_imported_folds)
            .unwrap();
    assert_eq!((rep.errors, rep.value), (0, Some(true)));
}

// Round-2 item 6: `fp_in_const_ctx` (`fold_c_static`) and `GKind::Capture` fold-outer redirects
// mark runs impure in all modes so unchecked memo entries cannot leak into stricter evaluations.
#[test]
fn round2_item6_impure_prevents_unchecked_memo_leak() {
    // 6a: `fp_in_const_ctx` under `fold_c_static(true)` must not memoize into a subsequent
    // `fold_c_static(false)` unchecked `try_fold` (including `std::min` NaN fast path and FDiv).
    let src_fp = r#"
#pragma STDC FENV_ACCESS ON
namespace std {
template<class T> constexpr const T& min(const T& a, const T& b) { return b < a ? b : a; }
}
constexpr double fenv_div(double a, double b) { return a / b; }
constexpr double fenv_min_nan(double x) { return std::min(x, __builtin_nan("")); }
#pragma STDC FENV_ACCESS OFF
double call_div() { return fenv_div(1.0, 3.0); }
double call_min() { return fenv_min_nan(1.0); }
"#;
    for name in ["call_div", "call_min"] {
        let (mut ast, interner) = parse_ast_compat(src_fp, Std::Cxx20, 22, false);
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(22);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

        oven.set_fold_c_static(true);
        assert!(
            oven.try_fold(&mut bridge, e).is_some(),
            "{name} should fold under fold_c_static(true)"
        );
        oven.set_fold_c_static(false);
        assert_eq!(
            oven.try_fold(&mut bridge, e),
            None,
            "{name} must NOT hit a cached memo entry after fold_c_static(false)"
        );
    }

    // 6b: `GKind::Capture` fold-outer redirect must mark the run impure so a subsequent
    // manifest `Oven::evaluate` (`fold_outer == false`) on the same `Oven` rejects it.
    let src_cap = r"
struct S { int v; };
void f() {
  constexpr S ca{19};
  auto lam = [=]() { return (&ca)->v; };
  (void)lam;
}
";
    let (mut ast, interner) = parse_ast_compat(src_cap, Std::Cxx20, 22, false);
    let v_sym = interner.get("v").unwrap();
    let cap_member = (1..=ast.exprs.len())
        .map(|i| ExprId::new(i as u32))
        .find(|&e| {
            ast.exprs.get(e).kind() == ExprKind::MemberExpr
                && ast.decls.get(ast.exprs.decl(e)).name().as_ident() == Some(v_sym)
        })
        .expect("member expr (&ca)->v inside lambda");
    let mut oven = Oven::new(kiln_oven::Budget::default());
    oven.set_clang_compat(22);
    let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
    let before_impure = oven.impure_count();
    let folded = oven.try_fold(&mut bridge, cap_member);
    assert_eq!(folded.and_then(|v| scalar_int(bridge.ast, v)), Some(19));
    assert!(
        oven.impure_count() > before_impure,
        "GKind::Capture fold-outer redirect must mark the run impure"
    );
    let ctx = kiln_oven::EvalContext::new(kiln_oven::EvalKind::Other, kiln_source::Loc::INVALID);
    assert!(
        oven.evaluate(&mut bridge, cap_member, ctx).is_err(),
        "manifest evaluate must reject GKind::Capture after unchecked fold_outer try_fold"
    );
}

// Round-2 item 7: a global lazily initialized inside a speculative trial (`__builtin_constant_p`)
// within a checked fold must still carry its transitive reliance flags after the trial ends
// (fresh Oven, compat 19).
#[test]
fn round2_item7_trial_lazy_init_preserves_transitive_flags() {
    let src = r"
enum E { A, B };
const E h = (E)5;
struct T { int v; };
static_assert(sizeof(T) > 0);
const T s = { h };
int f_trial_lazy() { return __builtin_constant_p(s.v) ? s.v : 0; }
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, false);
    let e = return_expr_of(&ast, &interner, "f_trial_lazy");
    let mut oven = Oven::new(kiln_oven::Budget::default());
    oven.set_clang_compat(19);
    let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

    let fv = oven
        .fold_rvalue_checked(&mut bridge, e, FoldPolicy::Report)
        .expect("f_trial_lazy must fold under fold_rvalue_checked");
    assert_eq!(scalar_int(bridge.ast, fv.value), Some(5));
    assert!(
        fv.flags.contains(FoldFlags::LAX_READ) && fv.flags.contains(FoldFlags::ENUM_RANGE),
        "expected LAX_READ | ENUM_RANGE after trial lazy init, got {:?}",
        fv.flags
    );
    assert_eq!(oven.fold_rvalue_checked(&mut bridge, e, FoldPolicy::Strict), None);
}

// Round-4 item A: valid null derived-to-base conversions (`Op::Field` aux 1) must be accepted
// without taint and stay memoized at both compat 19 and compat 22, while `.` on `*null` at
// compat 19 (`Op::Field` aux 4) still reports `NON_CONSTANT_OP`.
#[test]
fn round4_item_a_null_derived_to_base_clean_and_memoized() {
    let src = r"
struct A { int a; };
struct B { int b; };
struct D : A, B {};
constexpr D *pd = nullptr;
const bool y = static_cast<B *>(pd) == nullptr;
static_assert(y);
constexpr bool f(D *p) { B *b = p; return b == nullptr; }
constexpr bool wrap_f_null() { return f(nullptr); }
const bool w = f(nullptr);
static_assert(w);
bool call_f_null() { return f(nullptr); }
bool call_wrap_f_null() { return wrap_f_null(); }
bool call_cast_null() { return static_cast<B *>(pd) == nullptr; }
";
    for compat in [19, 22] {
        let errs = parse_errors_compat(src, Std::Cxx20, compat, &[]);
        assert!(errs.is_empty(), "compat-{compat} must accept null derived-to-base: {errs:?}");
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, compat, false);
        let e_f = return_expr_of(&ast, &interner, "call_f_null");
        let e_wrap = return_expr_of(&ast, &interner, "call_wrap_f_null");
        let e_cast = return_expr_of(&ast, &interner, "call_cast_null");
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(compat);
        oven.set_inlining(false);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

        let impure0 = oven.impure_count();
        let fv_cast = oven
            .try_fold_checked(&mut bridge, e_cast, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("compat-{compat} cast must fold"));
        assert_eq!(scalar_int(bridge.ast, fv_cast.value), Some(1));
        assert_eq!(fv_cast.flags, FoldFlags::NONE, "compat-{compat} cast must be NONE");

        let fv_f = oven
            .try_fold_checked(&mut bridge, e_f, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("compat-{compat} f(nullptr) must fold"));
        assert_eq!(scalar_int(bridge.ast, fv_f.value), Some(1));
        assert_eq!(fv_f.flags, FoldFlags::NONE, "compat-{compat} f(nullptr) must be NONE");
        assert_eq!(
            oven.impure_count(),
            impure0,
            "compat-{compat} null derived-to-base must not mark run impure"
        );

        let fv1 = oven
            .try_fold_checked(&mut bridge, e_wrap, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("compat-{compat} wrap_f_null() must fold"));
        assert_eq!(scalar_int(bridge.ast, fv1.value), Some(1));
        assert_eq!(fv1.flags, FoldFlags::NONE, "compat-{compat} wrap_f_null() must be NONE");

        let hits_before = oven.memo_hits();
        let fv2 = oven
            .try_fold_checked(&mut bridge, e_wrap, FoldPolicy::Strict)
            .unwrap_or_else(|| panic!("compat-{compat} wrap_f_null() Strict must accept"));
        assert_eq!(scalar_int(bridge.ast, fv2.value), Some(1));
        assert_eq!(fv2.flags, FoldFlags::NONE);
        assert!(
            oven.memo_hits() > hits_before,
            "compat-{compat} wrap_f_null() calling f(nullptr) must hit memo on second call (before={hits_before}, after={})",
            oven.memo_hits()
        );
    }

    // Control: `.` on `*null` at compat 19 (`Op::Field` aux 4) still reports `NON_CONSTANT_OP`.
    let src_dot = r"
struct S { int a; int b; };
constexpr S *ps = nullptr;
bool dot_on_null() { return &(*ps).b == nullptr; }
";
    let (mut ast, interner) = parse_ast_compat(src_dot, Std::Cxx20, 19, false);
    let e_dot = return_expr_of(&ast, &interner, "dot_on_null");
    let mut oven = Oven::new(kiln_oven::Budget::default());
    oven.set_clang_compat(19);
    let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
    let fv = oven.try_fold_checked(&mut bridge, e_dot, FoldPolicy::Report).unwrap();
    assert!(
        fv.flags.contains(FoldFlags::NON_CONSTANT_OP),
        "&(*pd).b at compat 19 must still report NON_CONSTANT_OP, got {:?}",
        fv.flags
    );
    assert_eq!(oven.try_fold_checked(&mut bridge, e_dot, FoldPolicy::Strict), None);
}

struct NestingBridge<'a> {
    ast: &'a mut Ast,
    cxx_year: u32,
    trigger_fn: DeclId,
    nested_expr: ExprId,
    nested_ran: bool,
    nested_flags: FoldFlags,
}

impl SemaBridge for NestingBridge<'_> {
    fn ast(&self) -> &Ast {
        self.ast
    }
    fn cxx_year(&self) -> u32 {
        self.cxx_year
    }
    fn ensure_body(&mut self, f: DeclId, oven: &mut Oven) -> Option<StmtId> {
        if !self.nested_ran && self.ast.first(f) == self.ast.first(self.trigger_fn) {
            self.nested_ran = true;
            let mut inner = ClientBridge { ast: self.ast, cxx_year: self.cxx_year };
            let fv = oven.try_fold_checked(&mut inner, self.nested_expr, FoldPolicy::Report);
            self.nested_flags = fv.map_or(FoldFlags::NONE, |v| v.flags);
        }
        let d = self.ast.definition(f)?;
        self.ast.decls.function(d)?.body
    }
    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        self.ast.layouts.get(record)
    }
    fn opaque_size_align(&mut self, _ty: QualType) -> (u64, u32) {
        (0, 1)
    }
    fn decl_align(&mut self, _d: DeclId) -> u64 {
        0
    }
    fn alignof_decl(&mut self, _d: DeclId) -> u64 {
        0
    }
    fn final_overrider(
        &mut self,
        _dynamic: DeclId,
        _base: SubobjectId,
        _method: DeclId,
    ) -> Option<(DeclId, SubobjectId)> {
        None
    }
    fn subobjects(&mut self, _record: DeclId) -> &[Subobject] {
        &[]
    }
    fn consts(&mut self) -> &mut ConstStore {
        &mut self.ast.consts
    }
    fn diag(&mut self, _d: Diag) {}
    fn set_temporary_value(&mut self, _t: DeclId, _v: ConstValueId) {}
    fn lvalue_ref_to(&mut self, _t: QualType) -> Option<QualType> {
        None
    }
}

// Round-4 item B: nested checked entry points inside an active `Oven::evaluate` must verify
// unverified globals above the outer frame's live registers rather than at register base 0.
#[test]
fn round4_item_b_nested_verify_preserves_outer_regs() {
    let src = r"
enum E { A, B };
constexpr int heavy_init(int x) {
    int r1 = x + 1;
    int r2 = r1 + 2;
    int r3 = r2 + 3;
    int r4 = r3 + 4;
    int r5 = r4 + 5;
    int r6 = r5 + 6;
    int r7 = r6 + 7;
    int r8 = r7 + 8;
    return (int)(E)x + r1 + r2 + r3 + r4 + r5 + r6 + r7 + r8;
}
constexpr int inner_callee(int x) { return x + 100; }
constexpr int outer_caller(int a, int b, int c) {
    int t1 = a * 10;
    int t2 = b * 100;
    int t3 = inner_callee(c);
    return t1 + t2 + t3;
}
int use_unverified() {
    const int unverified_g = heavy_init(5);
    return unverified_g;
}
int use_outer() { return outer_caller(1, 2, 3); }
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, false);
    let e_unv = return_expr_of(&ast, &interner, "use_unverified");
    let e_outer = return_expr_of(&ast, &interner, "use_outer");
    let inner_sym = interner.get("inner_callee").unwrap();
    let trigger_fn = (1..=ast.decls.len())
        .map(|i| DeclId::new(i as u32))
        .find(|&d| {
            ast.decls.get(d).kind().is_function()
                && ast.decls.get(d).name().as_ident() == Some(inner_sym)
        })
        .expect("inner_callee decl");

    let mut oven = Oven::new(kiln_oven::Budget::default());
    oven.set_clang_compat(19);
    oven.set_inlining(false);

    // 1. Unchecked fold lazily initializes local `const int unverified_g`
    //    (`VarEvalState::NotEvaluated`) with `UNVERIFIED_INIT`, setting `has_unverified_vars = true`.
    {
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        let v = oven.try_fold(&mut bridge, e_unv).expect("unchecked fold of unverified_g");
        assert_eq!(scalar_int(bridge.ast, v), Some(5 + 6 + 8 + 11 + 15 + 20 + 26 + 33 + 41));
    }

    // 2. Outer `evaluate(use_outer)` invokes `ensure_body(inner_callee)` mid-frame, which runs a
    //    nested `fold_rvalue_checked(use_unverified)` triggering `verify_unchecked_vars`.
    let mut nbridge = NestingBridge {
        ast: &mut ast,
        cxx_year: 2020,
        trigger_fn,
        nested_expr: e_unv,
        nested_ran: false,
        nested_flags: FoldFlags::NONE,
    };
    let ctx = kiln_oven::EvalContext::new(kiln_oven::EvalKind::Other, kiln_source::Loc::INVALID);
    let res = oven
        .evaluate(&mut nbridge, e_outer, ctx)
        .expect("outer evaluate must succeed without clobbered registers");
    assert!(nbridge.nested_ran, "nested try_fold_checked must have run inside ensure_body");
    assert!(
        nbridge.nested_flags.contains(FoldFlags::ENUM_RANGE),
        "nested check must verify unverified_g and report ENUM_RANGE, got {:?}",
        nbridge.nested_flags
    );
    assert_eq!(
        scalar_int(nbridge.ast, res),
        Some(313),
        "outer live registers must not be clobbered by nested verify_unchecked_vars"
    );
}

fn check_carried_lookup_folds(fe: &kiln_driver::front_end::FrontEnd<'_, '_>) -> bool {
    for (name, want, want_flag) in [
        ("u_bad_warn", 5i128, Some(FoldFlags::ENUM_RANGE)),
        ("u_clean1", 123, None),
        ("u_bad_silent", 1, Some(FoldFlags::NON_CONSTANT_OP)),
        ("u_clean2", 245, None),
    ] {
        let e = return_expr_of(fe.ast, fe.interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let consts: ConstStore =
            kiln_snap::from_bytes(&kiln_snap::to_bytes(&fe.ast.consts)).unwrap();
        let mut bridge = ReadOnlyClientBridge { ast: fe.ast, consts, cxx_year: 2020 };
        let fv = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("{name} failed to fold"));
        let v = match bridge.consts.scalar(fv.value) {
            Some(Scalar::Int { bits, signed, .. }) => {
                if signed {
                    bits.to_i128()
                } else {
                    bits.to_u128().and_then(|u| i128::try_from(u).ok())
                }
            }
            Some(Scalar::Bool { value, .. }) => Some(i128::from(value)),
            _ => None,
        };
        assert_eq!(v, Some(want), "{name}");
        if let Some(flag) = want_flag {
            assert!(fv.flags.contains(flag), "{name} must report {flag:?}, got {:?}", fv.flags);
        } else {
            assert_eq!(
                fv.flags,
                FoldFlags::NONE,
                "{name} carried result must NOT inherit stale taint, got {:?}",
                fv.flags
            );
        }
    }
    true
}

// Round-4 item C: `eval_const` returning early via `carried_lookup` must clear stale
// `last_rejected` from a previous tainted compat-19 evaluation (and tainted compat-19
// evaluations must not be replayed cleanly through carried tables).
#[test]
fn round4_item_c_carried_lookup_clears_stale_last_rejected() {
    use std::process::Command;

    let tmp = scratch::scratch("wp3772-carried");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let mod_path = tmp.join("mc.cppm");
    let pcm_path = tmp.join("mc.pcm");
    let use_path = tmp.join("use_mc.cpp");

    std::fs::write(
        &mod_path,
        r"export module mc;
export enum E { A, B };
export void fn();
export constexpr int bad_warn = (E)5;
export constexpr int carried_clean = 100 + 23;
export constexpr bool bad_silent = (void *)&fn != nullptr;
export constexpr int carried_clean2 = 200 + 45;
",
    )
    .unwrap();
    std::fs::write(
        &use_path,
        r"import mc;
int u_bad_warn() { return bad_warn; }
int u_clean1() { return carried_clean; }
bool u_bad_silent() { return bad_silent; }
int u_clean2() { return carried_clean2; }
",
    )
    .unwrap();

    // Precompile a kind-2 BMI (without `-fkiln-bmi-image`) so `carried_clean` and
    // `carried_clean2` are served through `carried_lookup` on import replay.
    let build = Command::new(&kilnpp)
        .args([
            "-std=c++20",
            "-fclang-compat=19",
            "-Wno-error=enum-constexpr-conversion",
            "--precompile",
            "-x",
            "c++-module",
            mod_path.to_str().unwrap(),
            "-o",
            pcm_path.to_str().unwrap(),
        ])
        .output()
        .expect("build kind-2 pcm");
    assert!(build.status.success(), "pcm build failed: {}", String::from_utf8_lossy(&build.stderr));

    let mod_flag = format!("-fmodule-file=mc={}", pcm_path.display());
    let args: Vec<String> = [
        "-std=c++20",
        "-fclang-compat=19",
        "-Wno-error=enum-constexpr-conversion",
        &mod_flag,
        "-fsyntax-only",
        use_path.to_str().unwrap(),
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.own_thread = false;
    let rep =
        kiln_driver::front_end::run_front_end("kiln++", &args, opts, check_carried_lookup_folds)
            .unwrap();
    assert_eq!((rep.errors, rep.value), (0, Some(true)));
}

// Round-4 item D + Round-5 item 1: unrelated non-static data members (`y.k`, `z.k`) on a class
// template specialization with a compat-19 tainted NTTP must report `FoldFlags::NONE` and stay
// memoized, while static members, member functions, calls taking the specialization, and explicit
// NTTP uses (`decltype(y)::ok`, `y.get_k()`, `h(y)`, `decltype(z)::v`, `z.v`, `z.get()`, `g(z)`,
// `h_int(z)`) must report reliance.
#[test]
fn round4_item_d_unrelated_member_of_tainted_nttp_clean_and_memoized() {
    let src = r"
void fn();
template<void* P> struct Y {
    int k = 7;
    static constexpr bool ok = P != nullptr;
    constexpr int get_k() const { return k; }
};
constexpr Y<(void*)&fn> y{};
template<void* P> constexpr bool h(Y<P>) { return P != nullptr; }
constexpr int read_yk() { return y.k; }
constexpr int wrap_get_k() { return y.get_k(); }

enum E { A, B };
constexpr int via(int v) { return (E)v; }
template<int N> struct Z {
    int k = 9;
    static constexpr int v = N;
    constexpr int get() const { return N; }
};
constexpr Z<via(5)> z{};
template<int N> constexpr int h_int(Z<N>) { return N; }
constexpr int g(Z<5> a) { return a.v; }
constexpr int read_zk() { return z.k; }

int f_yk() { return y.k; }
int f_yk_call() { return read_yk(); }
int f_y_get_k() { return wrap_get_k(); }
bool f_y_ok() { return decltype(y)::ok; }
bool f_y_h() { return h(y); }

int f_zk() { return z.k; }
int f_zk_call() { return read_zk(); }
int f_z_v() { return decltype(z)::v; }
int f_z_h() { return h_int(z); }
int f1_z_get() { return z.get(); }
int f2_z_dot_v() { return z.v; }
int f3_g_z() { return g(z); }
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, true);

    // Clean unrelated non-static data members must report NONE, accept Strict, and memoize.
    for (name, want, check_memo) in
        [("f_yk", 7, false), ("f_yk_call", 7, true), ("f_zk", 9, false), ("f_zk_call", 9, true)]
    {
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        oven.set_inlining(false);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        let fv1 = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("{name} failed to fold"));
        assert_eq!(scalar_int(bridge.ast, fv1.value), Some(want), "{name}");
        assert_eq!(
            fv1.flags,
            FoldFlags::NONE,
            "{name} must not be over-tainted, got {:?}",
            fv1.flags
        );
        let hits_before = oven.memo_hits();
        let fv2 = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Strict)
            .unwrap_or_else(|| panic!("{name} Strict must accept"));
        assert_eq!(scalar_int(bridge.ast, fv2.value), Some(want), "{name}");
        assert_eq!(fv2.flags, FoldFlags::NONE, "{name}");
        if check_memo {
            assert!(
                oven.memo_hits() > hits_before,
                "{name} must memoize (before={hits_before}, after={})",
                oven.memo_hits()
            );
        }
    }

    // Actual NTTP uses, static members, member functions, and calls taking the specialization
    // must report reliance.
    for (name, want, flag) in [
        ("f_y_get_k", 7, FoldFlags::NON_CONSTANT_OP),
        ("f_y_ok", 1, FoldFlags::NON_CONSTANT_OP),
        ("f_y_h", 1, FoldFlags::NON_CONSTANT_OP),
        ("f_z_v", 5, FoldFlags::ENUM_RANGE),
        ("f_z_h", 5, FoldFlags::ENUM_RANGE),
        ("f1_z_get", 5, FoldFlags::ENUM_RANGE),
        ("f2_z_dot_v", 5, FoldFlags::ENUM_RANGE),
        ("f3_g_z", 5, FoldFlags::ENUM_RANGE),
    ] {
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        let fv = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("{name} failed to fold"));
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(want), "{name}");
        assert!(fv.flags.contains(flag), "{name} must report {flag:?}, got {:?}", fv.flags);
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }
}

// Round-5 item 3: `Oven::type_rej_cache` must invalidate both when new bits are ORed into an
// existing `Ast::eval_rejected.exprs` entry (same count) and when an `Oven` is reused on a
// different `Ast` with the same entry count.
#[test]
fn round5_item3_type_rej_cache_invalidation() {
    let src1 = r"
enum E { A, B };
constexpr int via(int v) { return (E)v; }
template<int N> struct Z { static constexpr int v = N; };
constexpr Z<via(5)> z{};
int f1() { return z.v; }
int f2() { return z.v; }
";
    let src2 = r"
void fn();
struct P1 {}; struct P2;
template<void* P> struct Y { static constexpr int v = P != nullptr; };
constexpr Y<(void*)&fn> y{};
constexpr int pad[] = {1, 2, 3, 4, 5, 6, 7, 8};
int f() { return y.v; }
";
    let (mut ast1, int1) = parse_ast_compat(src1, Std::Cxx20, 19, true);
    let (mut ast2, int2) = parse_ast_compat(src2, Std::Cxx20, 19, true);
    let e1_a = return_expr_of(&ast1, &int1, "f1");
    let e1_b = return_expr_of(&ast1, &int1, "f2");
    let e2 = return_expr_of(&ast2, &int2, "f");
    // An `Oven` serves one `Ast`, so its thunk cache is keyed by `ExprId` alone; only
    // `type_rej_cache` is per `Ast` instance, which is what step 3 checks. `pad` keeps `e2` off
    // the `ExprId` that step 2 compiles on `ast1`.
    assert_ne!(e2, e1_b, "fixture: ast2's folded expr must not reuse ast1's thunk ExprId");

    let mut oven = Oven::new(kiln_oven::Budget::default());
    oven.set_clang_compat(19);

    // 1. Prime `type_rej_cache` on `ast1` (`ENUM_RANGE`) via `f1`.
    {
        let mut b1 = ClientBridge { ast: &mut ast1, cxx_year: 2020 };
        let fv1 = oven.try_fold_checked(&mut b1, e1_a, FoldPolicy::Report).unwrap();
        assert_eq!(fv1.flags, FoldFlags::ENUM_RANGE, "ast1 f1 got {:?}", fv1.flags);
    }

    // 2. OR new flag bits (`NON_CONSTANT_OP`) into the existing `ast1` expr entry without
    //    changing `exprs.len()`, then compile & fold `f2` on the SAME `oven`: `type_rej_cache`
    //    must invalidate on the bumped generation and report `ENUM_RANGE | NON_CONSTANT_OP`.
    let existing_expr = ast1.eval_rejected_exprs().next().unwrap().0;
    let count_before = ast1.eval_rejected_exprs().count();
    ast1.note_expr_eval_rejected(existing_expr, FoldFlags::NON_CONSTANT_OP.bits());
    assert_eq!(ast1.eval_rejected_exprs().count(), count_before);
    {
        let mut b1 = ClientBridge { ast: &mut ast1, cxx_year: 2020 };
        let fv1_b = oven.try_fold_checked(&mut b1, e1_b, FoldPolicy::Report).unwrap();
        assert!(
            fv1_b.flags.contains(FoldFlags::ENUM_RANGE | FoldFlags::NON_CONSTANT_OP),
            "ast1 f2 after in-place OR must see both flags, got {:?}",
            fv1_b.flags
        );
    }

    // 3. Reuse `oven` on `ast2` (same `eval_rejected.exprs.len()` as `ast1`, different AST).
    assert_eq!(
        ast2.eval_rejected_exprs().count(),
        count_before,
        "test setup requires equal entry count across ast1 and ast2"
    );
    // Equal generations leave the `Ast` instance as the only part of the cache key that differs.
    let x2 = ast2.eval_rejected_exprs().next().unwrap().0;
    ast2.note_expr_eval_rejected(x2, FoldFlags::LAX_READ.bits());
    assert_eq!(
        ast1.eval_rejected_cache_key().1,
        ast2.eval_rejected_cache_key().1,
        "test setup requires equal eval_rejected generations across ast1 and ast2"
    );
    // `P1`/`P2` align `ast2`'s `TypeId`s so that `y.v`'s walk hits one that `ast1` cached with
    // `ENUM_RANGE`: a cache kept across the two instances would leak it.
    {
        let mut stale = kiln_source::fx::FxHashMap::default();
        ast1.member_eval_rejected_cached(ast1.exprs.operand(e1_b), &mut stale);
        assert_ne!(
            ast2.member_eval_rejected_cached(ast2.exprs.operand(e2), &mut stale)
                & FoldFlags::ENUM_RANGE.bits(),
            0,
            "fixture: a stale ast1 type cache must taint ast2's walk"
        );
    }
    {
        let mut b2 = ClientBridge { ast: &mut ast2, cxx_year: 2020 };
        let fv2 = oven.try_fold_checked(&mut b2, e2, FoldPolicy::Report).unwrap();
        assert!(
            fv2.flags.contains(FoldFlags::NON_CONSTANT_OP)
                && !fv2.flags.contains(FoldFlags::ENUM_RANGE),
            "ast2 must not inherit ast1 cached ENUM_RANGE, got {:?}",
            fv2.flags
        );
    }
}

// Round-5 item 4: `Oven::static_init` must enable checking under `track_c19` (matching
// `fold_constant_init`) so memo hits propagate stored `FoldFlags` and `static_init_facts` stamps
// `Ast::eval_rejected` accurately.
#[test]
fn round5_item4_static_init_propagates_memo_flags() {
    let src = r"
enum E { A, B };
constexpr int seed = (E)5;
constexpr int read_seed(int n) {
    if (n <= 0) return seed;
    return read_seed(n - 1) + 1;
}
constexpr int first = read_seed(3);
static int second = read_seed(3);
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("static_init.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
    let opts = ParseOptions {
        std: Std::Cxx20,
        gnu: true,
        clang_compat: 19,
        static_init_facts: true,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let second_sym = interner.get("second").unwrap();
    let second_decl = (1..=tu.ast.decls.len())
        .map(|i| DeclId::new(i as u32))
        .find(|&d| {
            tu.ast.decls.get(d).kind() == DeclKind::Var
                && tu.ast.decls.get(d).name().as_ident() == Some(second_sym)
        })
        .expect("second decl");
    let bits = tu.ast.var_eval_rejected(second_decl);
    assert!(
        bits & FoldFlags::ENUM_RANGE.bits() != 0,
        "static_init memo hit must stamp ENUM_RANGE onto `second`, got bits={bits:#x}"
    );
}

// Round-6 item 1: `NOTE_REJECTED` must NOT disable memoization on frames above a tainted site
// (`w(n)` calling `z.get()` at base case would go exponential `2^24` without memoization).
// Checked runs must memoize with verified flags and replay them on every hit; unverified entries
// written by an unchecked run must never satisfy a checked run (both orders tested).
#[test]
fn round6_item1_note_rejected_memoizes_both_orders() {
    let src = r"
enum E { A, B };
constexpr int via(int v) { return (E)v; }
template<int N> struct Z { constexpr int get() const { return N; } };
constexpr Z<via(5)> z{};
constexpr int w(int n) { return n ? w(n - 1) + w(n - 1) : z.get(); }
int run_w() { return w(15); }
int run_w24() { return w(24); }
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, true);
    let e = return_expr_of(&ast, &interner, "run_w");
    let e24 = return_expr_of(&ast, &interner, "run_w24");
    let want = 5i128 << 15;
    let want24 = 5i128 << 24;

    // Order A: checked first -> unchecked -> checked again (default step budget).
    {
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        oven.set_inlining(false);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        let fv1 = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Report)
            .expect("checked w(15) must fold within default step budget");
        assert_eq!(scalar_int(bridge.ast, fv1.value), Some(want));
        assert!(fv1.flags.contains(FoldFlags::ENUM_RANGE), "got {:?}", fv1.flags);
        let hits_after_first = oven.memo_hits();
        assert!(
            hits_after_first >= 15,
            "expected >= 15 memo hits on checked w(15), got {hits_after_first}"
        );
        // Unchecked fold reuses the verified cache cleanly.
        let v_unc = oven.try_fold(&mut bridge, e).expect("unchecked w(15) after checked");
        assert_eq!(scalar_int(bridge.ast, v_unc), Some(want));
        assert!(oven.memo_hits() > hits_after_first);
        // Subsequent checked fold hits the verified cache and still reports ENUM_RANGE.
        let hits_before_second = oven.memo_hits();
        let fv2 =
            oven.try_fold_checked(&mut bridge, e, FoldPolicy::Report).expect("second checked");
        assert_eq!(scalar_int(bridge.ast, fv2.value), Some(want));
        assert!(fv2.flags.contains(FoldFlags::ENUM_RANGE), "got {:?}", fv2.flags);
        assert!(oven.memo_hits() > hits_before_second);
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }

    // Order B: unchecked first -> checked (must miss unverified entries, re-verify, and memoize).
    {
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        oven.set_inlining(false);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        let v_unc = oven
            .try_fold(&mut bridge, e)
            .expect("unchecked w(15) must fold within default step budget");
        assert_eq!(scalar_int(bridge.ast, v_unc), Some(want));
        let hits_after_unc = oven.memo_hits();
        assert!(hits_after_unc >= 15, "unchecked w(15) hits={hits_after_unc}");
        let fv = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Report)
            .expect("checked w(15) after unchecked must re-verify and finish");
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(want));
        assert!(
            fv.flags.contains(FoldFlags::ENUM_RANGE),
            "checked after unchecked must still report ENUM_RANGE, got {:?}",
            fv.flags
        );
        assert!(
            oven.memo_hits() >= hits_after_unc + 15,
            "checked w(15) must also memoize its verified frames (before={hits_after_unc}, after={})",
            oven.memo_hits()
        );
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }

    // Scale check: `w(24)` with raised virtual-step budget finishes in milliseconds via
    // memoization (without memoization, 2^24 calls would take tens of seconds).
    {
        let budget = kiln_oven::Budget { steps: 1 << 32, ..kiln_oven::Budget::default() };
        let mut oven = Oven::new(budget);
        oven.set_clang_compat(19);
        oven.set_inlining(false);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        let fv = oven
            .try_fold_checked(&mut bridge, e24, FoldPolicy::Report)
            .expect("checked w(24) must memoize cleanly");
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(want24));
        assert!(fv.flags.contains(FoldFlags::ENUM_RANGE), "got {:?}", fv.flags);
        assert!(oven.memo_hits() >= 24, "w(24) hits={}", oven.memo_hits());
    }
}

// Round-6 item 2: deeply nested written template types (7+ nesting levels) must not drop NTTP
// reliance flags due to a shallow depth cutoff in `type_eval_rejected_depth`.
#[test]
fn round6_item2_deep_nested_template_nttp_taint() {
    let src = r"
enum E { E0, E1 };
constexpr int via(int v) { return (E)v; }
template<int N> struct Z { static constexpr int v = N; };
template<class T> struct W8 { static constexpr int v = T::v; };
template<class T> struct W7 { static constexpr int v = T::v; };
template<class T> struct W6 { static constexpr int v = T::v; };
template<class T> struct W5 { static constexpr int v = T::v; };
template<class T> struct W4 { static constexpr int v = T::v; };
template<class T> struct W3 { static constexpr int v = T::v; };
template<class T> struct W2 { static constexpr int v = T::v; };
template<class T> struct W1 { static constexpr int v = T::v; };
using Deep0 = W1<W2<W3<W4<W5<W6<W7<W8<Z<via(5)>>>>>>>>>;
using Deep1 = Deep0;
using Deep2 = Deep1;
constexpr Deep2 deep{};
constexpr int take_deep(W1<W2<W3<W4<W5<W6<W7<W8<Z<5>>>>>>>>> x) { return x.v; }
int f_deep_v() { return deep.v; }
int f_deep_call() { return take_deep(deep); }
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, true);
    for name in ["f_deep_v", "f_deep_call"] {
        let e = return_expr_of(&ast, &interner, name);
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        let fv = oven
            .try_fold_checked(&mut bridge, e, FoldPolicy::Report)
            .unwrap_or_else(|| panic!("{name} failed to fold"));
        assert_eq!(scalar_int(bridge.ast, fv.value), Some(5), "{name}");
        assert!(
            fv.flags.contains(FoldFlags::ENUM_RANGE),
            "{name} must preserve ENUM_RANGE across 7 nesting levels, got {:?}",
            fv.flags
        );
        assert_eq!(oven.try_fold_checked(&mut bridge, e, FoldPolicy::Strict), None);
    }
}

// Round-4 item E: at-rest `verify_unchecked_vars` / `check_global_init` must not inherit a stale
// `run.fold_outer = true` from a prior unchecked fold and spuriously stamp `LAX_READ` when
// resolving `GKind::Capture` at `ctx_depth == 1`.
#[test]
fn round4_item_e_at_rest_verify_clears_stale_fold_outer() {
    let src = r"
constexpr int noop() { return 1; }
int trigger_provisional_drain() { return noop(); }
void f() {
    constexpr int n = 42;
    auto lam = [=]() {
        const int s = (&n == &n) ? 7 : 0;
        return s + 0;
    };
    (void)lam;
}
";
    let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 22, false);
    let e_drain = return_expr_of(&ast, &interner, "trigger_provisional_drain");
    let s_sym = interner.get("s").unwrap();
    let ret_s = (1..=ast.exprs.len())
        .map(|i| ExprId::new(i as u32))
        .find(|&e| {
            ast.exprs.get(e).kind() == ExprKind::BinaryOperator && {
                let [lhs, _] = ast.exprs.operands(e);
                let mut cur = lhs;
                while ast.exprs.get(cur).kind() == ExprKind::ImplicitCastExpr {
                    cur = ast.exprs.operand(cur);
                }
                ast.exprs.get(cur).kind() == ExprKind::DeclRefExpr
                    && ast.decls.get(ast.exprs.decl(cur)).name().as_ident() == Some(s_sym)
            }
        })
        .expect("`s + 0` inside lambda");

    let mut oven = Oven::new(kiln_oven::Budget::default());
    oven.set_clang_compat(22);
    let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

    // 1. Unchecked `try_fold` resolves `s` (`UNVERIFIED_INIT`, `has_unverified_vars = true`).
    let v = oven.try_fold(&mut bridge, ret_s).expect("unchecked try_fold of s");
    assert_eq!(scalar_int(bridge.ast, v), Some(7));

    // 2. Another unchecked `try_fold` drains `provisional` (resetting `GKind::Capture(n)` to
    //    `Unresolved`) while leaving `run.fold_outer = true` after `end_outermost`.
    assert_eq!(
        oven.try_fold(&mut bridge, e_drain).and_then(|cv| scalar_int(bridge.ast, cv)),
        Some(1)
    );

    // 3. Checked fold at rest (`ctx_depth == 0`) runs `verify_unchecked_vars` ->
    //    `check_global_init(s)`: must NOT spuriously redirect `GKind::Capture` with `LAX_READ`.
    let fv = oven
        .try_fold_checked(&mut bridge, ret_s, FoldPolicy::Report)
        .expect("try_fold_checked of s must fold");
    assert_eq!(scalar_int(bridge.ast, fv.value), Some(7));
    assert_eq!(
        fv.flags,
        FoldFlags::NONE,
        "at-rest verify_unchecked_vars must not add spurious LAX_READ from stale fold_outer, got {:?}",
        fv.flags
    );
    assert!(oven.try_fold_checked(&mut bridge, ret_s, FoldPolicy::Strict).is_some());
}

/// The declaration and the initializer of the variable `name`.
fn var_init_of(ast: &Ast, interner: &Interner, name: &str) -> (DeclId, ExprId) {
    let sym = interner.get(name).expect("variable name");
    (1..=ast.decls.len())
        .map(|i| DeclId::new(i as u32))
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::Var
                && ast.decls.get(d).name().as_ident() == Some(sym)
        })
        .find_map(|d| Some((d, ast.decls.var(d)?.init?)))
        .expect("variable with an initializer")
}

// WP-5584: the compiler forgets what a `__builtin_constant_p` conditional relied on, a checked
// silent fold reports it. Neither may reuse the other's memoized call, whichever comes first
// (compat 19: its compiler evaluations are checked too once a value relied on something; both
// are manifestly constant-evaluated, so their calls have the same memo key).
#[test]
fn bcp_conditional_notes_reported_whoever_evaluates_first() {
    let src = r"
constexpr const char *p = nullptr;
constexpr const char *np = &*p;
constexpr int leaf(int n) { return __builtin_constant_p(n) ? (np == nullptr) + n : 0; }
constexpr int outer(int n) { return leaf(n) + 1; }
static int s = outer(3);
";
    for client_first in [false, true] {
        let (mut ast, interner) = parse_ast_compat(src, Std::Cxx20, 19, false);
        assert!(ast.has_eval_rejected(), "`np` relied on a rejected behaviour");
        let (s, init) = var_init_of(&ast, &interner, "s");
        let mut oven = Oven::new(kiln_oven::Budget::default());
        oven.set_clang_compat(19);
        oven.set_inlining(false);
        let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
        for client in [client_first, !client_first, client_first] {
            if client {
                let fv = oven.fold_manifest_checked(&mut bridge, init, FoldPolicy::Report).unwrap();
                assert_eq!(scalar_int(bridge.ast, fv.value), Some(5));
                assert_eq!(fv.flags, FoldFlags::NON_CONSTANT_OP, "client_first={client_first}");
                let strict = oven.fold_manifest_checked(&mut bridge, init, FoldPolicy::Strict);
                assert_eq!(strict, None, "client_first={client_first}");
            } else {
                let r = oven.static_init(&mut bridge, init, s, true, true);
                let kiln_oven::StaticInitEval::Constant(v) = r else {
                    panic!("client_first={client_first}: {r:?}")
                };
                assert_eq!(scalar_int(bridge.ast, v), Some(5));
                assert_eq!(oven.last_rejected(), FoldFlags::NONE, "client_first={client_first}");
            }
        }
        // Each reused its own calls, and a snapshot carries both.
        assert!(oven.memo_hits() > 0);
        let mut w = kiln_snap::Writer::canonical();
        oven.snap_put(&mut w).unwrap();
        let bytes = w.into_bytes();
        let mut restored = Oven::new(kiln_oven::Budget::default());
        restored.set_clang_compat(19);
        restored.set_inlining(false);
        restored.snap_restore(&mut kiln_snap::Reader::new(&bytes)).unwrap();
        let hits = restored.memo_hits();
        let fv = restored.fold_manifest_checked(&mut bridge, init, FoldPolicy::Report).unwrap();
        assert_eq!(fv.flags, FoldFlags::NON_CONSTANT_OP);
        assert!(restored.memo_hits() > hits);
        let _ = restored.static_init(&mut bridge, init, s, true, true);
        assert_eq!(restored.last_rejected(), FoldFlags::NONE);
    }
}

// WP-5584: a variable's value and what it relied on are kept once for every reader, so a checked
// silent fold that reads a variable reports what the compiler counts for its initializer: not
// what a `__builtin_constant_p` conditional in it relied on, whichever of the two asks first.
#[test]
fn bcp_conditional_in_a_read_initializer_same_in_both_orders() {
    let src = r"
enum E { A, B };
extern const int v;
int f() { return v; }
int g() { return __builtin_constant_p(1) ? (int)E(5) : 0; }
extern const int w;
int h() { return w; }
const int v = __builtin_constant_p(1) ? (int)E(5) : 0;
const E e = E(5);
struct T { int m; };
const T t = { e };
const int w = __builtin_constant_p(1) ? t.m : 0;
";
    // compat 22 has no value for `&*p`.
    let null = r"
constexpr const char *p = nullptr;
extern const int u;
int k() { return u; }
int l() { return __builtin_constant_p(1) ? (&*p == nullptr) + 4 : 0; }
const int u = __builtin_constant_p(1) ? (&*p == nullptr) + 4 : 0;
constexpr int local() { const int c = __builtin_constant_p(1) ? (&*p == nullptr) + 4 : 0; return c; }
int m() { return local(); }
";
    let lax = FoldFlags::LAX_READ;
    for (compat, name, want) in [
        (22, "f", FoldFlags::NONE),
        (22, "g", FoldFlags::ENUM_RANGE),
        (19, "f", FoldFlags::ENUM_RANGE),
        (19, "g", FoldFlags::ENUM_RANGE),
        (22, "h", lax),
        (19, "h", lax | FoldFlags::ENUM_RANGE),
        (19, "k", FoldFlags::NONE),
        (19, "l", FoldFlags::NON_CONSTANT_OP),
        (19, "m", FoldFlags::NONE),
    ] {
        let src = if compat < 22 { format!("{src}{null}") } else { src.to_owned() };
        for client_first in [false, true] {
            let (mut ast, interner) = parse_ast_compat(&src, Std::Cxx20, compat, true);
            let e = return_expr_of(&ast, &interner, name);
            let (v, init) = var_init_of(
                &ast,
                &interner,
                match name {
                    "h" => "w",
                    "k" | "l" | "m" => "u",
                    _ => "v",
                },
            );
            let mut oven = Oven::new(kiln_oven::Budget::default());
            oven.set_clang_compat(compat);
            let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };
            for client in [client_first, !client_first, client_first] {
                let r = if client {
                    let fv = oven.fold_rvalue_checked(&mut bridge, e, FoldPolicy::Report);
                    fv.map(|fv| (scalar_int(bridge.ast, fv.value), fv.flags))
                } else {
                    let _ = oven.static_init(&mut bridge, init, v, true, true);
                    let _ = oven.fold_rvalue(&mut bridge, e);
                    continue;
                };
                assert_eq!(r, Some((Some(5), want)), "{compat} {name} {client_first}");
            }
        }
    }
}

/// What reads of the variables of `FOLDED` rely on, and the temporaries of
/// `TEMPORARIES` with the value each keeps.
type Kept = (Vec<(String, Option<i128>, FoldFlags)>, Vec<(String, Option<i128>)>);

const FOLDED: &str = r"
enum E { A, B };
struct T { int m; };
extern const E e; const E e = E(5);
extern const int a; const int a = e + 0;
extern const int b; const int b = (1.0 / 0.0 > 1.0) ? 5 : 8;
extern const T c; const T c = { a };
extern const T d; const T d = { b };
extern const int h; const int h = c.m + 0;
extern const int i; const int i = d.m + 0;
extern const double d0; const double d0 = 5.5;
extern const int j; const int j = (int)d0;
";

const TEMPORARIES: &str = r"
extern const int &direct; const int &direct = (1.0 / 0.0 > 1.0) ? 7 : 8;
extern const int &through; const int &through = b + 1;
extern const int &enumerator; const int &enumerator = E(5) + 1;
extern const int &through_enumerator; const int &through_enumerator = a + 1;
extern const int &only_lax; const int &only_lax = (int)d0 + 1;
extern const int &note_first; const int &note_first = (__builtin_constant_p(1) ? b : 0) + (int)d0;
extern const int &lax_first; const int &lax_first = (int)d0 + (__builtin_constant_p(1) ? b : 0);
struct N { int x; constexpr N() : x(1) {} };
struct Q { int k; N a[2]; constexpr Q(int k) : k(k) {} };
extern const int &array; const int &array = Q(1).a[1].x + 1;
extern const int &array_after_lax; const int &array_after_lax = Q((int)d0).a[1].x + 1;
";

const READS: &str = r"
int f_e() { return e; }
int f_a() { return a; }
int f_b() { return b; }
int f_c() { return c.m; }
int f_d() { return d.m; }
int f_h() { return h; }
int f_i() { return i; }
int f_j() { return j; }
";

fn kept(fe: &kiln_driver::front_end::FrontEnd<'_, '_>) -> Kept {
    let compat = if fe.interner.get("level_19").is_some() { 19 } else { 22 };
    let folds = "eabcdhij"
        .chars()
        .filter(|name| fe.interner.get(&format!("f_{name}")).is_some())
        .map(|name| {
            let e = return_expr_of(fe.ast, fe.interner, &format!("f_{name}"));
            let mut oven = Oven::new(kiln_oven::Budget::default());
            oven.set_clang_compat(compat);
            let consts: ConstStore =
                kiln_snap::from_bytes(&kiln_snap::to_bytes(&fe.ast.consts)).unwrap();
            let mut bridge = ReadOnlyClientBridge { ast: fe.ast, consts, cxx_year: 2020 };
            let fv = oven.fold_rvalue_checked(&mut bridge, e, FoldPolicy::Report);
            let fv = fv.unwrap_or_else(|| panic!("{name} did not fold"));
            let value = match bridge.consts.scalar(fv.value) {
                Some(Scalar::Int { bits, .. }) => {
                    bits.to_u128().and_then(|v| i128::try_from(v).ok())
                }
                _ => None,
            };
            (name.to_string(), value, fv.flags)
        })
        .collect();
    let decls = &fe.ast.decls;
    let temporaries = (1..=decls.len())
        .filter_map(|i| decls.lifetime_extended(DeclId::new(i as u32)))
        .filter_map(|l| {
            let name = decls.get(l.extending).name().as_ident()?;
            let value = l.value.and_then(|v| scalar_int(fe.ast, v));
            Some((fe.interner.as_str(name).to_owned(), value))
        })
        .collect();
    (folds, temporaries)
}

/// A variable that is not constant keeps the value its declaration folded
/// (WP-5804) and what that fold relied on: a read relies on it too, and a
/// temporary gets no value from an evaluation that clang notes something
/// about, whether it says so itself or reads such a variable. A lax read is
/// noted in an evaluation that is not checked too (the overflow check): what a
/// `__builtin_constant_p` conditional relied on after one is not dropped, and
/// an array that constructors initialize after one does not fold. The same from
/// text, a module file and a declaration image; from a precompiled header:
/// `pch_snapshot::tests::fold_flags_survive_a_pch_restore`.
#[test]
fn a_read_relies_on_what_the_fold_of_the_variable_relied_on() {
    use std::process::Command;

    let dir = scratch::scratch("fold-flags-kept");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    let (enums, lax, ext) = (FoldFlags::ENUM_RANGE, FoldFlags::LAX_READ, FoldFlags::FOLD_EXTENSION);
    let folds = |compat: u32| {
        // An enumeration value out of range is a constant below 22.
        let lax_e = if compat < 22 { FoldFlags::NONE } else { lax };
        [
            ("e", 5, enums | lax_e),
            ("a", 5, enums | lax_e),
            ("b", 5, ext | lax),
            ("c", 5, enums | lax),
            ("d", 5, ext | lax),
            ("h", 5, enums | lax),
            ("i", 5, ext | lax),
            ("j", 5, lax),
        ]
        .map(|(name, value, flags)| (name.to_owned(), Some(value), flags))
        .to_vec()
    };
    let temporaries = |compat: u32| {
        let enumerator = (compat < 22).then_some(6);
        [
            ("direct", None),
            ("through", None),
            ("enumerator", enumerator),
            ("through_enumerator", enumerator),
            ("only_lax", Some(6)),
            ("note_first", Some(10)),
            ("lax_first", None),
            ("array", Some(2)),
            ("array_after_lax", None),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .to_vec()
    };
    for compat in [22, 19] {
        let level = format!("-fclang-compat={compat}");
        let mark = format!("int level_{compat};\n");
        let base = ["-std=c++20", "-w", "-v", &level];
        let build = |options: &[&str], from: &str, to: &str| {
            let out = Command::new(&kilnpp)
                .args(base)
                .args(options)
                .args([&path(from), "-o", &path(to)])
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{compat} {to}: {err}");
            err
        };
        let read = |options: &[&str], main: &str| {
            let main = path(main);
            let args = [&base[..], options, &["-fsyntax-only", &main]].concat();
            let args: Vec<String> = args.into_iter().map(String::from).collect();
            let mut opts = kiln_driver::front_end::FrontEndOptions::default();
            opts.own_thread = false;
            let rep = kiln_driver::front_end::run_front_end("kiln++", &args, opts, kept).unwrap();
            assert_eq!(rep.errors, 0, "{compat} {options:?}");
            rep.value.unwrap()
        };
        write("text.cpp", &format!("{FOLDED}{TEMPORARIES}{READS}{mark}"));
        // An image holds no value of class type.
        let no_class = |text: &str| {
            let class =
                |line: &str| ["T ", ".m", "f_h", "f_i"].iter().any(|part| line.contains(part));
            text.lines().filter(|l| !class(l)).collect::<Vec<_>>().join("\n")
        };
        write("m.cppm", &format!("export module m;\nexport {{{}}}", no_class(FOLDED)));
        write("t.cppm", &format!("export module m;\nexport {{{FOLDED}{TEMPORARIES}}}"));
        write("import_m.cpp", &format!("import m;\n{}\n{mark}", no_class(READS)));
        write("import_t.cpp", &format!("import m;\n{READS}{mark}"));

        assert_eq!(read(&[], "text.cpp"), (folds(compat), temporaries(compat)), "{compat} text");
        for (module, image) in [("m", false), ("m", true), ("t", false)] {
            let option = if image { &["-fkiln-bmi-image"][..] } else { &[] };
            let pcm = format!("{module}{image}.pcm");
            let options = [option, &["--precompile"]].concat();
            let err = build(&options, &format!("{module}.cppm"), &pcm);
            assert_eq!(err.contains("with a declaration image of "), image, "{compat}: {err}");
            let file = format!("-fmodule-file=m={}", path(&pcm));
            let main = format!("import_{module}.cpp");
            let got = read(&[option, &[&file]].concat(), &main);
            let mut want = (folds(compat), temporaries(compat));
            if module == "m" {
                want.0.retain(|(name, ..)| !["c", "d", "h", "i"].contains(&name.as_str()));
                want.1.clear();
            }
            assert_eq!(got, want, "{compat} {module} image {image}");
        }
    }
}
