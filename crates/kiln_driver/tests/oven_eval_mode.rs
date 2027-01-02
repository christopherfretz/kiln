//! WP-3795: Evaluation-mode correctness in the Oven (expr-eval package A,
//! `docs/design/expr-eval.md` §3.4 & §8.3, `spec/oven.md` "Manifestly
//! constant-evaluated context").
//!
//! Drives the session-free §8.3 conformance shapes through `Oven::try_fold`
//! (non-manifest), `Oven::fold_manifest` (manifest), and
//! `Oven::fold_constant_init` (manifest variable initializer), verifying both
//! fresh and shared `Oven` instances (memo key separation) as well as live
//! `Sema::try_fold`.
#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::sync::Arc;

use kiln_ast::consts::{ConstStore, IntBits, Scalar};
use kiln_ast::decl::{DeclKind, VarEvalState};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::RecordLayout;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_diag::{Diag, DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::{Interner, Std};
use kiln_oven::{Budget, FoldFlags, FoldPolicy, Oven, SemaBridge, Subobject, SubobjectId};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed_retained};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::Sema;
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;

/// Minimal `std::is_constant_evaluated` shim matching libstdc++/libc++ so
/// unit tests stay hermetic without pulling in system headers.
const STD_ICE_PRELUDE: &str = r"
namespace std {
constexpr bool is_constant_evaluated() noexcept {
    return __builtin_is_constant_evaluated();
}
}
";

/// Tooling-client bridge over a finished `Ast` (with its own `ConstStore`
/// clone for freezing results, while forwarding cached layouts and virtual
/// tables from the unit).
struct ClientBridge<'a> {
    ast: &'a mut Ast,
}

impl SemaBridge for ClientBridge<'_> {
    fn ast(&self) -> &Ast {
        self.ast
    }

    fn cxx_year(&self) -> u32 {
        2026
    }

    fn ensure_body(&mut self, f: DeclId, _oven: &mut Oven) -> Option<StmtId> {
        let d = self.ast.definition(f)?;
        self.ast.decls.function(d)?.body
    }

    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        self.ast.layouts.get(self.ast.first(record))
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

fn with_sema<R>(src: &str, std: Std, f: impl FnOnce(&mut Sema<'_, '_>) -> R) -> R {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let pp_opts = PpOptions { std, parser_pragmas: true, ..PpOptions::default() };
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.enter_main_file(file);
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { std, gnu: true, ..ParseOptions::default() };
    let (mut sema, _) = parse_preprocessed_retained(
        pp,
        Arc::clone(&interner),
        &engine,
        target,
        &opts,
        ConstexprLimits::default(),
        None,
    );
    let errs: Vec<String> = sink
        .take()
        .into_iter()
        .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
        .map(|d| d.message)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}\n{src}");
    f(&mut sema)
}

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

fn global_var(ast: &Ast, var_name: &str) -> (DeclId, ExprId) {
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::Var {
            continue;
        }
        let sp = ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s));
        if sp != Some(var_name) {
            continue;
        }
        if let Some(init) = ast.decls.var(d).and_then(|v| v.init) {
            return (d, init);
        }
    }
    panic!("global var `{var_name}` with init not found");
}

fn local_var_decl(ast: &Ast, fn_name: &str, var_name: &str) -> DeclId {
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::Var {
            continue;
        }
        let sp = ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s));
        if sp != Some(var_name) {
            continue;
        }
        let mut ctx = ast.decls.get(d).ctx();
        while let Some(c) = ctx {
            let cn = ast.decls.get(c);
            if cn.kind() == DeclKind::Function
                && cn.name().as_ident().map(|s| ast.symbols().as_str(s)) == Some(fn_name)
            {
                return d;
            }
            ctx = cn.ctx();
        }
    }
    panic!("local var `{var_name}` in `{fn_name}` not found");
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

/// Checks `e` under both `try_fold` (non-manifest) and `fold_manifest`
/// (manifest), verifying:
/// 1. `Sema::try_fold`
/// 2. Fresh `Oven`: `try_fold` then `fold_manifest`
/// 3. Fresh `Oven`: `fold_manifest` then `try_fold` (memo key separation)
fn assert_modes_int(
    sema: &mut Sema<'_, '_>,
    e: ExprId,
    non_manifest: Option<i128>,
    manifest: Option<i128>,
    label: &str,
) {
    let sema_nm = sema.try_fold(e).and_then(|v| scalar_int(&sema.ast.consts, v));
    assert_eq!(sema_nm, non_manifest, "Sema::try_fold `{label}`");

    // Order 1: non-manifest then manifest on one Oven.
    {
        let mut oven = Oven::new(Budget::default());
        let mut b = ClientBridge { ast: &mut sema.ast };
        let nm = oven.try_fold(&mut b, e).and_then(|v| scalar_int(&b.ast.consts, v));
        assert_eq!(nm, non_manifest, "Oven::try_fold (order 1) `{label}`");
        let mf = oven.fold_manifest(&mut b, e).and_then(|v| scalar_int(&b.ast.consts, v));
        assert_eq!(mf, manifest, "Oven::fold_manifest (order 1) `{label}`");
    }

    // Order 2: manifest then non-manifest on one Oven.
    {
        let mut oven = Oven::new(Budget::default());
        let mut b = ClientBridge { ast: &mut sema.ast };
        let mf = oven.fold_manifest(&mut b, e).and_then(|v| scalar_int(&b.ast.consts, v));
        assert_eq!(mf, manifest, "Oven::fold_manifest (order 2) `{label}`");
        let nm = oven.try_fold(&mut b, e).and_then(|v| scalar_int(&b.ast.consts, v));
        assert_eq!(nm, non_manifest, "Oven::try_fold (order 2) `{label}`");
    }
}

#[test]
fn wp3795_repro_mutable_constexpr_local() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
struct M {{ mutable int k; bool v; }};
constexpr bool f() {{
    constexpr M m{{0, std::is_constant_evaluated()}};
    return m.v;
}}
bool b = f();
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let (b_var, b_init) = global_var(&sema.ast, "b");
        assert_modes_int(sema, b_init, Some(1), Some(1), "wp3795 repro b = f()");

        let mut oven = Oven::new(Budget::default());
        let mut br = ClientBridge { ast: &mut sema.ast };
        let ci = oven.fold_constant_init(&mut br, b_init, b_var);
        assert_eq!(ci.and_then(|v| scalar_int(&br.ast.consts, v)), Some(1));
    });
}

#[test]
fn rerun_constexpr_locals_all_kinds() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
// Scalar (materialized from sema's recorded value)
constexpr int mat_scalar() {{
    constexpr bool c = std::is_constant_evaluated();
    return (c ? 10 : 20) + (std::is_constant_evaluated() ? 1 : 2);
}}

// Re-run kind 1: reference
constexpr int rerun_ref() {{
    static constexpr int a = 10, b = 20;
    constexpr const int& r = std::is_constant_evaluated() ? a : b;
    return r + (std::is_constant_evaluated() ? 1 : 2);
}}

// Re-run kind 2: structured binding (C++26)
struct Pair {{ int a; int b; }};
constexpr int rerun_struct_bind() {{
    constexpr auto [x, y] = Pair{{std::is_constant_evaluated() ? 10 : 20, 3}};
    return x + y + (std::is_constant_evaluated() ? 1 : 2);
}}

// Re-run kind 3: class with mutable member
struct M {{ mutable int k; bool v; }};
constexpr int rerun_mutable() {{
    constexpr M m{{0, std::is_constant_evaluated()}};
    return (m.v ? 10 : 20) + (std::is_constant_evaluated() ? 1 : 2);
}}

// Re-run kind 4: class with vtable pointer
struct V {{
    bool v;
    constexpr explicit V(bool b) : v(b) {{}}
    constexpr virtual int kind() const {{ return v ? 10 : 20; }}
}};
constexpr int rerun_vptr() {{
    constexpr V o{{std::is_constant_evaluated()}};
    return o.kind() + (std::is_constant_evaluated() ? 1 : 2);
}}

// Re-run kind 5: member pointer
struct MP {{ int a; int b; }};
constexpr int rerun_mptr() {{
    constexpr int MP::*p = std::is_constant_evaluated() ? &MP::a : &MP::b;
    MP s{{10, 20}};
    return s.*p + (std::is_constant_evaluated() ? 1 : 2);
}}

// Also check with `if consteval` inside a helper called from each re-run local
constexpr bool helper_if_ce() {{
    if consteval {{ return true; }} else {{ return false; }}
}}
constexpr int rerun_mutable_if_ce() {{
    constexpr M m{{0, helper_if_ce()}};
    return (m.v ? 10 : 20) + (helper_if_ce() ? 1 : 2);
}}

int r_mat() {{ return mat_scalar(); }}
int r_ref() {{ return rerun_ref(); }}
int r_sb() {{ return rerun_struct_bind(); }}
int r_mut() {{ return rerun_mutable(); }}
int r_vptr() {{ return rerun_vptr(); }}
int r_mptr() {{ return rerun_mptr(); }}
int r_mut_ifce() {{ return rerun_mutable_if_ce(); }}
"
    );
    with_sema(&src, Std::Cxx26, |sema| {
        let cases = [
            ("r_mat", 12, 11),
            ("r_ref", 12, 11),
            ("r_sb", 15, 14),
            ("r_mut", 12, 11),
            ("r_vptr", 12, 11),
            ("r_mptr", 12, 11),
            ("r_mut_ifce", 12, 11),
        ];
        for (name, nm, mf) in cases {
            let e = fn_return_expr(&sema.ast, name);
            assert_modes_int(sema, e, Some(nm), Some(mf), name);
        }
    });
}

#[test]
fn const_locals_meta_const_eval() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
enum E {{ EA = 13, EB = 17 }};

constexpr int nm_pair() {{
    const int n = std::is_constant_evaluated() ? 13 : 17;
    int m = std::is_constant_evaluated() ? 1 : 2;
    return n * 100 + m;
}}
constexpr int const_param_pair(int x) {{
    const int n = std::is_constant_evaluated() ? x : 17;
    const int k = std::is_constant_evaluated() ? 13 : x;
    return n * 100 + k;
}}
constexpr int const_plain_param(int x) {{
    const int n = x;
    return n;
}}
constexpr int const_enum_local() {{
    const E e = std::is_constant_evaluated() ? EA : EB;
    return static_cast<int>(e) * 10 + (std::is_constant_evaluated() ? 1 : 2);
}}
constexpr int const_bool_local() {{
    const bool b = std::is_constant_evaluated();
    return (b ? 10 : 20) + (std::is_constant_evaluated() ? 1 : 2);
}}
constexpr int helper_ifce() {{
    if consteval {{ return 13; }} else {{ return 17; }}
}}
constexpr int const_via_helper() {{
    const int n = helper_ifce();
    int m = helper_ifce();
    return n * 100 + m;
}}
constexpr int const_chained() {{
    const int a = std::is_constant_evaluated() ? 10 : 20;
    const int b = a + (std::is_constant_evaluated() ? 3 : 7);
    return b * 10 + (std::is_constant_evaluated() ? 1 : 2);
}}

int r_nm() {{ return nm_pair(); }}
int r_param() {{ return const_param_pair(5); }}
int r_plain() {{ return const_plain_param(5); }}
int r_enum() {{ return const_enum_local(); }}
int r_bool() {{ return const_bool_local(); }}
int r_helper() {{ return const_via_helper(); }}
int r_chain() {{ return const_chained(); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let cases = [
            ("r_nm", 1302, 1301),
            ("r_param", 1713, 513),
            ("r_plain", 5, 5),
            ("r_enum", 132, 131),
            ("r_bool", 12, 11),
            ("r_helper", 1317, 1313),
            ("r_chain", 132, 131),
        ];
        for (name, nm, mf) in cases {
            let e = fn_return_expr(&sema.ast, name);
            assert_modes_int(sema, e, Some(nm), Some(mf), name);
        }

        // Explicitly verify §3.4 item 2: if a block-scope `const int` already
        // carries a recorded `VarEvalState::Value`, the compiler materializes
        // that recorded value directly.
        let n_decl = local_var_decl(&sema.ast, "nm_pair", "n");
        let recorded = sema
            .ast
            .consts
            .push_scalar(Scalar::Int {
                ty: QualType::INT,
                signed: true,
                bits: IntBits::from_u128(32, 13),
            })
            .expect("intern int");
        let _ = sema.ast.decls.begin_eval(n_decl);
        sema.ast.decls.finish_eval(n_decl, Some(recorded));
        assert!(matches!(
            sema.ast.decls.var(n_decl).map(|v| v.eval.state()),
            Some(VarEvalState::Value(_))
        ));
        let e = fn_return_expr(&sema.ast, "r_nm");
        assert_modes_int(sema, e, Some(1302), Some(1301), "r_nm with recorded const int");
    });
}

#[test]
fn const_locals_refs_and_control_flow() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
constexpr int const_ref_static() {{
    static constexpr int a = 13, b = 17;
    const int& r = std::is_constant_evaluated() ? a : b;
    return r * 10 + (std::is_constant_evaluated() ? 1 : 2);
}}
constexpr int const_ref_temp() {{
    const int& r = std::is_constant_evaluated() ? 13 : 17;
    return r;
}}
constexpr int const_ref_local() {{
    int a = 13, b = 17;
    const int& r = std::is_constant_evaluated() ? a : b;
    return r;
}}
constexpr int const_ref_param(const int& x) {{
    static constexpr int b = 17;
    const int& r = std::is_constant_evaluated() ? x : b;
    return r;
}}
constexpr int const_double_local() {{
    const double d = std::is_constant_evaluated() ? 1.0 : 2.0;
    return static_cast<int>(d);
}}
constexpr int const_addr_taken() {{
    const int n = std::is_constant_evaluated() ? 13 : 17;
    const int* p = &n;
    return *p * 10 + (std::is_constant_evaluated() ? 1 : 2);
}}
constexpr int const_in_loop(int limit) {{
    int sum = 0;
    for (int i = 0; i < limit; ++i) {{
        const int c = std::is_constant_evaluated() ? 10 : 20;
        const int p = std::is_constant_evaluated() ? i : (i + 100);
        sum += c + p;
    }}
    return sum;
}}
constexpr int const_in_if_cond() {{
    if (const int n = std::is_constant_evaluated() ? 13 : 0) {{
        return n * 10 + (std::is_constant_evaluated() ? 1 : 2);
    }}
    return -1;
}}

int r_ref_static() {{ return const_ref_static(); }}
int r_ref_temp() {{ return const_ref_temp(); }}
int r_ref_local() {{ return const_ref_local(); }}
int r_ref_param() {{ return const_ref_param(5); }}
int r_double() {{ return const_double_local(); }}
int r_addr() {{ return const_addr_taken(); }}
int r_loop() {{ return const_in_loop(3); }}
int r_if_cond() {{ return const_in_if_cond(); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let cases = [
            ("r_ref_static", 132, 131),
            ("r_ref_temp", 17, 13),
            ("r_ref_local", 17, 13),
            ("r_ref_param", 17, 5),
            ("r_double", 2, 1),
            ("r_addr", 132, 131),
            ("r_loop", 333, 33),
            ("r_if_cond", 132, 131),
        ];
        for (name, nm, mf) in cases {
            let e = fn_return_expr(&sema.ast, name);
            assert_modes_int(sema, e, Some(nm), Some(mf), name);
        }
    });
}

#[test]
fn is_constant_evaluated_direct_and_callers() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
constexpr bool b1() {{ return __builtin_is_constant_evaluated(); }}
constexpr bool b2() {{ return b1(); }}
constexpr bool s1() {{ return std::is_constant_evaluated(); }}
constexpr bool s2() {{ return s1(); }}

bool r_direct_builtin() {{ return __builtin_is_constant_evaluated(); }}
bool r_direct_std() {{ return std::is_constant_evaluated(); }}
bool r_b1() {{ return b1(); }}
bool r_b2() {{ return b2(); }}
bool r_s1() {{ return s1(); }}
bool r_s2() {{ return s2(); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        for name in ["r_direct_builtin", "r_direct_std", "r_b1", "r_b2", "r_s1", "r_s2"] {
            let e = fn_return_expr(&sema.ast, name);
            assert_modes_int(sema, e, Some(0), Some(1), name);
        }
    });
}

#[test]
fn if_consteval_and_not_consteval() {
    let src = r"
constexpr int direct_ce() {
    if consteval { return 10; } else { return 20; }
}
constexpr int direct_not_ce() {
    if !consteval { return 200; } else { return 100; }
}
constexpr int callee_both() {
    return direct_ce() + direct_not_ce();
}

int r_ce() { return direct_ce(); }
int r_not_ce() { return direct_not_ce(); }
int r_caller() { return callee_both(); }
";
    with_sema(src, Std::Cxx23, |sema| {
        let cases = [("r_ce", 20, 10), ("r_not_ce", 200, 100), ("r_caller", 220, 110)];
        for (name, nm, mf) in cases {
            let e = fn_return_expr(&sema.ast, name);
            assert_modes_int(sema, e, Some(nm), Some(mf), name);
        }
    });
}

#[test]
fn consteval_root_callee_and_escalated() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
consteval int imm_fn() {{
    return std::is_constant_evaluated() ? 5 : 6;
}}
constexpr int calls_imm() {{
    return imm_fn() * 10 + (std::is_constant_evaluated() ? 1 : 2);
}}
template <class T>
constexpr T escalated(T x) {{
    return imm_fn() + x;
}}
constexpr int calls_escalated() {{
    return escalated(10) * 10 + (std::is_constant_evaluated() ? 1 : 2);
}}

int r_root_imm() {{ return imm_fn(); }}
int r_callee_imm() {{ return calls_imm(); }}
int r_root_esc() {{ return escalated(10); }}
int r_callee_esc() {{ return calls_escalated(); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let cases = [
            ("r_root_imm", 5, 5),
            ("r_callee_imm", 52, 51),
            ("r_root_esc", 15, 15),
            ("r_callee_esc", 152, 151),
        ];
        for (name, nm, mf) in cases {
            let e = fn_return_expr(&sema.ast, name);
            assert_modes_int(sema, e, Some(nm), Some(mf), name);
        }
    });
}

#[test]
fn nested_manifest_non_manifest_restore() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
struct M {{ mutable int k; int v; }};
constexpr bool flag() {{ return std::is_constant_evaluated(); }}
constexpr int inner_rerun() {{
    int a = flag() ? 1 : 2;
    constexpr M inner{{0, flag() ? 10 : 20}};
    int b = flag() ? 100 : 200;
    return a + inner.v + b;
}}
constexpr int outer_rerun() {{
    int before = flag() ? 1 : 2;
    // Re-run constexpr local calls `inner_rerun()` which itself enters a
    // nested re-run constexpr local and checks the flag before & after.
    constexpr M outer{{0, inner_rerun()}};
    int after = flag() ? 1000 : 2000;
    return before + outer.v * 10 + after;
}}
// Design §3.3 example: w() + (f() ? 1 : 2)
constexpr int w() {{
    constexpr bool c = flag();
    return c ? 10 : 20;
}}
int r_design33() {{ return w() + (flag() ? 1 : 2); }}
int r_nested() {{ return outer_rerun(); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        // §3.3 example: non-manifest 10 + 2 = 12; manifest 10 + 1 = 11.
        let e33 = fn_return_expr(&sema.ast, "r_design33");
        assert_modes_int(sema, e33, Some(12), Some(11), "r_design33");

        // Nested re-run:
        // inner_rerun() called inside outer's manifest init sees flag() == true
        // before, inside inner, and after -> 1 + 10 + 100 = 111.
        // outer_rerun() non-manifest: before = 2, outer.v = 111, after = 2000 -> 3112.
        // outer_rerun() manifest:     before = 1, outer.v = 111, after = 1000 -> 2111.
        let en = fn_return_expr(&sema.ast, "r_nested");
        assert_modes_int(sema, en, Some(3112), Some(2111), "r_nested");
    });
}

#[test]
fn template_arg_and_array_bound_in_called_function() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
template <int N> struct Tag {{ static constexpr int value = N; }};
constexpr int tpl_and_arr() {{
    int arr[std::is_constant_evaluated() ? 3 : 5] = {{}};
    int t = Tag<std::is_constant_evaluated() ? 7 : 9>::value;
    return static_cast<int>(sizeof(arr) / sizeof(int)) * 100
         + t * 10
         + (std::is_constant_evaluated() ? 1 : 2);
}}
int r_tpl_arr() {{ return tpl_and_arr(); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let e = fn_return_expr(&sema.ast, "r_tpl_arr");
        assert_modes_int(sema, e, Some(372), Some(371), "r_tpl_arr");
    });
}

#[test]
fn global_reads_constexpr_failed_const_and_nonconst() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
constexpr int ce_global = std::is_constant_evaluated() ? 11 : 22;
int nonconst_global = 7;
const int failed_const_global = std::is_constant_evaluated() ? nonconst_global : 9;

constexpr bool f() {{ return std::is_constant_evaluated(); }}
template <class T> constexpr bool g() {{ return true; }}
bool motivating = f() && g<int>();

int r_ce_global() {{ return ce_global; }}
int r_failed_const() {{ return failed_const_global; }}
int r_nonconst() {{ return nonconst_global; }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let e_ce = fn_return_expr(&sema.ast, "r_ce_global");
        assert_modes_int(sema, e_ce, Some(11), Some(11), "r_ce_global");

        let e_failed = fn_return_expr(&sema.ast, "r_failed_const");
        assert_modes_int(sema, e_failed, None, None, "r_failed_const");

        let e_nc = fn_return_expr(&sema.ast, "r_nonconst");
        assert_modes_int(sema, e_nc, None, None, "r_nonconst");

        // Design §3.6 motivating shape: non-manifest false, manifest/ConstantInit true.
        let (mv, mi) = global_var(&sema.ast, "motivating");
        assert_modes_int(sema, mi, Some(0), Some(1), "motivating");
        let mut oven = Oven::new(Budget::default());
        let mut br = ClientBridge { ast: &mut sema.ast };
        let ci = oven.fold_constant_init(&mut br, mi, mv);
        assert_eq!(ci.and_then(|v| scalar_int(&br.ast.consts, v)), Some(1));
    });
}

#[test]
fn fp_non_default_environment_modes() {
    let src = r"
#pragma STDC FENV_ACCESS ON
double inexact() { return 1.0 / 3.0; }
struct MF { mutable int k; double d; };
constexpr double rerun_fp() {
    constexpr MF m{0, 1.0 / 3.0};
    return m.d;
}
double r_rerun_fp() { return rerun_fp(); }
double static_fp = 1.0 / 3.0;
";
    with_sema(src, Std::Cxx23, |sema| {
        let want_bits = (1.0_f64 / 3.0_f64).to_bits();

        // Direct inexact FP under FENV_ACCESS ON: refused non-manifest, value manifest.
        let e = fn_return_expr(&sema.ast, "inexact");
        assert_eq!(sema.try_fold(e), None, "Sema::try_fold must refuse inexact FP");
        let mut oven = Oven::new(Budget::default());
        let mut br = ClientBridge { ast: &mut sema.ast };
        assert_eq!(oven.try_fold(&mut br, e), None, "Oven::try_fold must refuse inexact FP");
        let mf = oven.fold_manifest(&mut br, e).expect("Oven::fold_manifest must fold inexact FP");
        assert_eq!(scalar_f64_bits(&br.ast.consts, mf), Some(want_bits));

        // Static-storage initializer via fold_constant_init: manifest value.
        let (sv, si) = global_var(br.ast, "static_fp");
        let ci = oven
            .fold_constant_init(&mut br, si, sv)
            .expect("Oven::fold_constant_init must fold inexact FP");
        assert_eq!(scalar_f64_bits(&br.ast.consts, ci), Some(want_bits));

        // Re-run constexpr local under FENV_ACCESS ON: manifest inside the bracket
        // so `try_fold` of `rerun_fp()` succeeds!
        let er = fn_return_expr(br.ast, "r_rerun_fp");
        let nm_r = oven
            .try_fold(&mut br, er)
            .expect("re-run constexpr local under FENV_ACCESS ON must fold in try_fold");
        assert_eq!(scalar_f64_bits(&br.ast.consts, nm_r), Some(want_bits));
        let mf_r = oven
            .fold_manifest(&mut br, er)
            .expect("re-run constexpr local under FENV_ACCESS ON must fold in fold_manifest");
        assert_eq!(scalar_f64_bits(&br.ast.consts, mf_r), Some(want_bits));
    });
}

#[test]
fn const_local_loop_caching_static_bytes_and_steps() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
constexpr int work(int n) {{
    int s = 0;
    for (int i = 0; i < n; ++i) s += i;
    return s;
}}
static constexpr int g1 = 10, g2 = 20;
constexpr int loop_const_locals(int limit) {{
    int sum = 0;
    for (int i = 0; i < limit; ++i) {{
        // Succeeding const local (expensive standalone trial).
        const int c = std::is_constant_evaluated() ? work(200) : 0;
        // Failing const local (depends on loop variable i).
        const int f = std::is_constant_evaluated() ? i : (i + 1);
        // Succeeding const reference local.
        const int& rs = std::is_constant_evaluated() ? g1 : g2;
        // Failing const reference local (depends on loop variable i).
        const int& rf = std::is_constant_evaluated() ? i : g2;
        sum += c + f + rs + rf;
    }}
    return sum;
}}
int r_small() {{ return loop_const_locals(2); }}
int r_large() {{ return loop_const_locals(200); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let e_small = fn_return_expr(&sema.ast, "r_small");
        let e_large = fn_return_expr(&sema.ast, "r_large");

        let work200: i128 = (0..200).sum();
        let expected = |n: i128| n * (work200 + 10 + 20) + (0..n).map(|i| i + 1).sum::<i128>();

        let (steps_small, static_small) = {
            let mut oven = Oven::new(Budget::default());
            let mut b = ClientBridge { ast: &mut sema.ast };
            let v = oven.try_fold(&mut b, e_small).and_then(|v| scalar_int(&b.ast.consts, v));
            assert_eq!(v, Some(expected(2)), "r_small value");
            (oven.stats().jobs().steps, oven.stats().totals().static_bytes)
        };
        let (steps_large, static_large) = {
            let mut oven = Oven::new(Budget::default());
            let mut b = ClientBridge { ast: &mut sema.ast };
            let v = oven.try_fold(&mut b, e_large).and_then(|v| scalar_int(&b.ast.consts, v));
            assert_eq!(v, Some(expected(200)), "r_large value");
            (oven.stats().jobs().steps, oven.stats().totals().static_bytes)
        };

        // Trial runs once: static_bytes must not grow with loop bound N.
        assert_eq!(
            static_large, static_small,
            "static_bytes must be constant across loop bounds (small={static_small}, large={static_large})"
        );
        // Trial cost (work(200) >= 200 steps) must be charged once to r_small.
        assert!(
            steps_small >= 200,
            "trial steps must be charged to try_fold (got steps_small={steps_small})"
        );
        // Extra 198 iterations must not re-run work(200) (~39,600 steps).
        let extra = steps_large.saturating_sub(steps_small);
        assert!(
            extra < 10_000,
            "loop iterations must reuse cached CONST_LOCAL state (steps_small={steps_small}, steps_large={steps_large}, extra={extra})"
        );
    });
}

#[test]
fn const_local_trial_budget_accounting_and_limit() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
constexpr int work(int n) {{
    int s = 0;
    for (int i = 0; i < n; ++i) s += i;
    return s;
}}
constexpr int with_expensive_const() {{
    const int c = std::is_constant_evaluated() ? work(400) : 0;
    return c;
}}
constexpr int spend_then_const() {{
    int pre = work(300);
    return pre * 0 + with_expensive_const();
}}
int r_const() {{ return with_expensive_const(); }}
int r_spend_then_const() {{ return spend_then_const(); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let e_const = fn_return_expr(&sema.ast, "r_const");
        let e_spend = fn_return_expr(&sema.ast, "r_spend_then_const");
        let work400: i128 = (0..400).sum();

        // Tight budget: caller spends ~300 steps, trial needs ~400 -> combined
        // > 600 must fail try_fold (not succeed and not fall back to 0).
        // Then, on the SAME Oven, calling r_const() directly (~400 <= 600) must
        // still succeed (limit failure must not poison the cached state).
        {
            let budget = Budget { steps: 600, ..Budget::default() };
            let mut oven = Oven::new(budget);
            let mut b = ClientBridge { ast: &mut sema.ast };
            assert_eq!(
                oven.try_fold(&mut b, e_spend),
                None,
                "enclosing + trial steps exceeding budget must fail try_fold"
            );
            let v = oven.try_fold(&mut b, e_const).and_then(|v| scalar_int(&b.ast.consts, v));
            assert_eq!(
                v,
                Some(work400),
                "step-limit failure on trial must not poison subsequent try_fold"
            );
        }

        // Default budget: first try_fold charges trial once (>= 400 steps),
        // second try_fold on the same Oven hits the cache (< 50 steps).
        {
            let mut oven = Oven::new(Budget::default());
            let mut b = ClientBridge { ast: &mut sema.ast };
            let v1 = oven.try_fold(&mut b, e_const).and_then(|v| scalar_int(&b.ast.consts, v));
            assert_eq!(v1, Some(work400));
            let steps1 = oven.stats().jobs().steps;
            assert!(steps1 >= 400, "first try_fold must charge trial steps (got {steps1})");

            let v2 = oven.try_fold(&mut b, e_const).and_then(|v| scalar_int(&b.ast.consts, v));
            assert_eq!(v2, Some(work400));
            let steps2 = oven.stats().jobs().steps - steps1;
            assert!(steps2 < 50, "cached second try_fold must not re-run trial (got {steps2})");
        }
    });
}

#[test]
#[allow(clippy::too_many_lines)]
fn const_local_nesting_limit_does_not_poison_shallow_context() {
    std::thread::Builder::new()
        .name("const_local_nesting".into())
        .stack_size(256 << 20)
        .spawn(|| {
            // Build a chain of 512 nested non-constexpr `const` initializers so
            // that the innermost initializer runs at `nesting == MAX_NESTING`
            // (512) in a non-manifest context (via `refold_var_init`), where
            // `leaf()` hits the nesting limit. Then evaluate `leaf()` at
            // nesting 0 — both in the same `try_fold` and in a subsequent
            // `try_fold` on the same `Oven`.
            let mut src = format!(
                r"{STD_ICE_PRELUDE}
int dyn_v = 1;
constexpr int leaf() {{
    const int n = std::is_constant_evaluated() ? 13 : 17;
    return n;
}}
// Indirect nesting-limit failure: `k` is a local `const int` (NotEvaluated in
// sema, plain initializer so no CONST_LOCAL on `k`). At depth 511, `n`'s
// eval_var_init runs at depth 512 and reading `k` via Op::GlobalAddr hits
// MAX_NESTING.
constexpr int leaf_indirect() {{
    const int k = 13;
    const int n = std::is_constant_evaluated() ? k : 17;
    return n;
}}
// Fails manifest init (reads dyn_v), then refold_var_init runs non-manifestly
// at nesting == 512 (for c511) and 511 (for c510_ind).
const int c511 = std::is_constant_evaluated() ? dyn_v : leaf();
const int c510_ind = std::is_constant_evaluated() ? dyn_v : leaf_indirect();
"
            );
            // c0 -> c1 -> ... -> c510 -> c511: at c511's refold, nesting == 512.
            for i in (0..511).rev() {
                let _ = writeln!(src, "const int c{i} = c{};", i + 1);
            }
            // d0 -> d1 -> ... -> d509 -> c510_ind: at c510_ind's refold,
            // nesting == 511, so leaf_indirect's `n` runs eval_var_init at
            // nesting == 512 and reading `k` hits MAX_NESTING.
            src.push_str("const int d509 = c510_ind;\n");
            for i in (0..509).rev() {
                let _ = writeln!(src, "const int d{i} = d{};", i + 1);
            }
            src.push_str(
                r"
int r_trigger_direct() { return c0; }
int r_trigger_indirect() { return d0; }
int r_leaf() { return leaf(); }
int r_leaf_indirect() { return leaf_indirect(); }
int r_same_eval_direct() { return (void)__builtin_constant_p(c0), leaf(); }
int r_same_eval_indirect() { return (void)__builtin_constant_p(d0), leaf_indirect(); }
",
            );

            with_sema(&src, Std::Cxx23, |sema| {
                // Case 1: direct MAX_NESTING hit in separate fold, then shallow try_fold.
                {
                    let e_trig = fn_return_expr(&sema.ast, "r_trigger_direct");
                    let e_leaf = fn_return_expr(&sema.ast, "r_leaf");
                    let mut oven = Oven::new(Budget::default());
                    let mut b = ClientBridge { ast: &mut sema.ast };
                    let deep =
                        oven.fold_rvalue(&mut b, e_trig).and_then(|v| scalar_int(&b.ast.consts, v));
                    assert_eq!(
                        deep, None,
                        "direct MAX_NESTING cutoff must fail fold (NotConstant), not return wrong ambient 17"
                    );
                    let static_after_first = oven.stats().totals().static_bytes;
                    let deep2 =
                        oven.fold_rvalue(&mut b, e_trig).and_then(|v| scalar_int(&b.ast.consts, v));
                    assert_eq!(deep2, None);
                    assert_eq!(
                        oven.stats().totals().static_bytes,
                        static_after_first,
                        "retrying after direct MAX_NESTING cutoff must not leak static slots"
                    );
                    let v =
                        oven.try_fold(&mut b, e_leaf).and_then(|v| scalar_int(&b.ast.consts, v));
                    assert_eq!(v, Some(13), "direct MAX_NESTING must not poison leaf()");
                }
                // Case 2: indirect MAX_NESTING hit (at depth 511 -> 512) in separate fold.
                {
                    let e_trig = fn_return_expr(&sema.ast, "r_trigger_indirect");
                    let e_leaf = fn_return_expr(&sema.ast, "r_leaf_indirect");
                    let mut oven = Oven::new(Budget::default());
                    let mut b = ClientBridge { ast: &mut sema.ast };
                    let deep =
                        oven.fold_rvalue(&mut b, e_trig).and_then(|v| scalar_int(&b.ast.consts, v));
                    assert_eq!(
                        deep, None,
                        "indirect MAX_NESTING cutoff must fail fold (NotConstant), not return wrong ambient 17"
                    );
                    let static_after_first = oven.stats().totals().static_bytes;
                    let deep2 =
                        oven.fold_rvalue(&mut b, e_trig).and_then(|v| scalar_int(&b.ast.consts, v));
                    assert_eq!(deep2, None);
                    assert_eq!(
                        oven.stats().totals().static_bytes,
                        static_after_first,
                        "retrying after indirect MAX_NESTING cutoff must not leak static slots"
                    );
                    let v =
                        oven.try_fold(&mut b, e_leaf).and_then(|v| scalar_int(&b.ast.consts, v));
                    assert_eq!(v, Some(13), "indirect MAX_NESTING must not poison leaf_indirect()");
                    assert_eq!(
                        oven.stats().totals().static_bytes,
                        static_after_first,
                        "shallow re-resolution after indirect MAX_NESTING must reuse static slots"
                    );
                }
                // Case 3: direct & indirect MAX_NESTING hit followed by shallow call in the SAME try_fold.
                {
                    let e_same = fn_return_expr(&sema.ast, "r_same_eval_direct");
                    let mut oven = Oven::new(Budget::default());
                    let mut b = ClientBridge { ast: &mut sema.ast };
                    let v =
                        oven.try_fold(&mut b, e_same).and_then(|v| scalar_int(&b.ast.consts, v));
                    assert_eq!(v, Some(13), "same-eval direct MAX_NESTING must not poison leaf()");
                }
                {
                    let e_same = fn_return_expr(&sema.ast, "r_same_eval_indirect");
                    let mut oven = Oven::new(Budget::default());
                    let mut b = ClientBridge { ast: &mut sema.ast };
                    let v =
                        oven.try_fold(&mut b, e_same).and_then(|v| scalar_int(&b.ast.consts, v));
                    assert_eq!(
                        v,
                        Some(13),
                        "same-eval indirect MAX_NESTING must not poison leaf_indirect()"
                    );
                }
            });
        })
        .expect("spawn nesting test thread")
        .join()
        .expect("nesting test panicked");
}

#[test]
#[allow(clippy::too_many_lines)]
fn const_local_structured_bindings_and_holding_vars() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
using size_t = decltype(sizeof(0));
namespace std {{
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
template <size_t I, class T> struct tuple_element<I, const T> {{
    using type = const typename tuple_element<I, T>::type;
}};
}}

struct P {{ int x, y; }};
static constexpr P p1{{1, 10}};
static constexpr P p2{{2, 20}};
static P mp1{{1, 10}};
static P mp2{{2, 20}};
static constexpr int arr1[2] = {{1, 10}};
static constexpr int arr2[2] = {{2, 20}};

struct D {{
    int v;
    constexpr ~D() {{}}
}};

// Tuple-like with ref-returning get
struct T {{ int x, y; }};
namespace std {{
template <> struct tuple_size<T> {{ static constexpr size_t value = 2; }};
template <> struct tuple_size<const T> {{ static constexpr size_t value = 2; }};
template <> struct tuple_element<0, T> {{ using type = int; }};
template <> struct tuple_element<1, T> {{ using type = int; }};
}}
template <size_t I>
constexpr const int& get(const T& t) {{
    if constexpr (I == 0) return t.x;
    else return t.y;
}}
static constexpr T t1{{1, 10}};
static constexpr T t2{{2, 20}};

// Tuple-like where get<> returns const int& and observes is_constant_evaluated()
struct TR {{ int x, y; }};
namespace std {{
template <> struct tuple_size<TR> {{ static constexpr size_t value = 2; }};
template <> struct tuple_size<const TR> {{ static constexpr size_t value = 2; }};
template <> struct tuple_element<0, TR> {{ using type = const int&; }};
template <> struct tuple_element<1, TR> {{ using type = const int&; }};
}}
static constexpr int k1 = 111;
static constexpr int k2 = 222;
template <size_t I>
constexpr const int& get(const TR&) {{
    return std::is_constant_evaluated() ? k1 : k2;
}}
static constexpr TR tr1{{1, 10}};

// Tuple-like where get<> returns prvalue int and observes is_constant_evaluated()
struct TV {{ int x, y; }};
namespace std {{
template <> struct tuple_size<TV> {{ static constexpr size_t value = 2; }};
template <> struct tuple_size<const TV> {{ static constexpr size_t value = 2; }};
template <> struct tuple_element<0, TV> {{ using type = int; }};
template <> struct tuple_element<1, TV> {{ using type = int; }};
}}
template <size_t I>
constexpr int get(const TV& t) {{
    if constexpr (I == 0) return std::is_constant_evaluated() ? t.x + 100 : t.x;
    else return std::is_constant_evaluated() ? t.y + 100 : t.y;
}}
static constexpr TV tv1{{1, 10}};

// Tuple-like where get<> returns prvalue int without reading its argument
struct TVC {{ int x, y; }};
namespace std {{
template <> struct tuple_size<TVC> {{ static constexpr size_t value = 2; }};
template <> struct tuple_size<const TVC> {{ static constexpr size_t value = 2; }};
template <> struct tuple_element<0, TVC> {{ using type = int; }};
template <> struct tuple_element<1, TVC> {{ using type = int; }};
}}
template <size_t I>
constexpr int get(const TVC&) {{
    return std::is_constant_evaluated() ? 101 : 1;
}}
static constexpr TVC tvc1{{1, 10}};
static TVC mtvc1{{1, 10}};

constexpr int f_agg_ref() {{
    const auto& [a, b] = std::is_constant_evaluated() ? p1 : p2;
    return a;
}}
constexpr int f_agg_val() {{
    const auto [a, b] = std::is_constant_evaluated() ? p1 : p2;
    return a;
}}
constexpr int f_agg_mut_ref() {{
    auto& [a, b] = std::is_constant_evaluated() ? mp1 : mp2;
    return &a == &mp1.x ? 1 : 2;
}}
constexpr int f_arr_ref() {{
    const auto& [a, b] = std::is_constant_evaluated() ? arr1 : arr2;
    return a;
}}
constexpr int f_tup_ref() {{
    const auto& [a, b] = std::is_constant_evaluated() ? t1 : t2;
    return a;
}}
constexpr int f_tup_val() {{
    const auto [a, b] = std::is_constant_evaluated() ? t1 : t2;
    return a;
}}
constexpr int f_tup_comma_ref() {{
    const auto& [a, b] = (D{{1}}, std::is_constant_evaluated() ? t1 : t2);
    return a;
}}
constexpr int f_tup_get_ref_ce_ref() {{
    const auto& [a, b] = tr1;
    return a;
}}
constexpr int f_tup_get_ref_ce_val() {{
    const auto [a, b] = tr1;
    return a;
}}
constexpr int f_tup_get_prval_ce_ref() {{
    const auto& [a, b] = tv1;
    return a;
}}
constexpr int f_tup_get_prval_ce_val() {{
    const auto [a, b] = tv1;
    return a;
}}
constexpr int f_tup_get_prval_const_val() {{
    const auto [a, b] = tvc1;
    return a;
}}
constexpr int f_tup_get_prval_nonconst_ref() {{
    auto& [a, b] = mtvc1;
    return a;
}}
constexpr int f_tup_get_prval_distinct_addr(int depth, const int* prev) {{
    const auto& [a, b] = tv1;
    if (depth == 0) return &a != prev ? a : -1;
    return f_tup_get_prval_distinct_addr(0, &a);
}}
constexpr int f_agg_ref_dyn(int which) {{
    const auto& [a, b] = which ? p1 : (std::is_constant_evaluated() ? p1 : p2);
    return a;
}}

int r_agg_ref() {{ return f_agg_ref(); }}
int r_agg_val() {{ return f_agg_val(); }}
int r_agg_mut_ref() {{ return f_agg_mut_ref(); }}
int r_arr_ref() {{ return f_arr_ref(); }}
int r_tup_ref() {{ return f_tup_ref(); }}
int r_tup_val() {{ return f_tup_val(); }}
int r_tup_comma_ref() {{ return f_tup_comma_ref(); }}
int r_tup_get_ref_ce_ref() {{ return f_tup_get_ref_ce_ref(); }}
int r_tup_get_ref_ce_val() {{ return f_tup_get_ref_ce_val(); }}
int r_tup_get_prval_ce_ref() {{ return f_tup_get_prval_ce_ref(); }}
int r_tup_get_prval_ce_val() {{ return f_tup_get_prval_ce_val(); }}
int r_tup_get_prval_const_val() {{ return f_tup_get_prval_const_val(); }}
int r_tup_get_prval_nonconst_ref() {{ return f_tup_get_prval_nonconst_ref(); }}
int r_tup_get_prval_distinct_addr() {{ return f_tup_get_prval_distinct_addr(1, nullptr); }}
int r_agg_ref_dyn() {{ return f_agg_ref_dyn(0); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let cases = [
            ("r_agg_ref", 1, 1),
            ("r_agg_val", 2, 1),
            ("r_agg_mut_ref", 1, 1),
            ("r_arr_ref", 1, 1),
            ("r_tup_ref", 1, 1),
            ("r_tup_val", 2, 1),
            ("r_tup_comma_ref", 1, 1),
            ("r_tup_get_ref_ce_ref", 111, 111),
            ("r_tup_get_ref_ce_val", 111, 111),
            ("r_tup_get_prval_ce_ref", 101, 101),
            ("r_tup_get_prval_ce_val", 1, 101),
            ("r_tup_get_prval_const_val", 101, 101),
            ("r_tup_get_prval_nonconst_ref", 1, 101),
            ("r_tup_get_prval_distinct_addr", 101, 101),
            ("r_agg_ref_dyn", 2, 1),
        ];
        for (name, nm, mf) in cases {
            let e = fn_return_expr(&sema.ast, name);
            assert_modes_int(sema, e, Some(nm), Some(mf), name);
        }
    });
}

#[test]
fn const_local_interacts_cleanly_with_try_fold_checked() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
enum E {{ E0 = 0, E1 = 1 }};
constexpr int f_enum_const() {{
    const int n = std::is_constant_evaluated() ? static_cast<int>(static_cast<E>(99)) : 7;
    return n;
}}
int r_enum_const() {{ return f_enum_const(); }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let e = fn_return_expr(&sema.ast, "r_enum_const");
        // At compat 19, `const int n` constant-initializes to 99 with ENUM_RANGE
        // reliance; verify unchecked-then-checked Oven verifies cached
        // CONST_LOCAL and reports ENUM_RANGE (and Strict declines).
        {
            let mut oven = Oven::new(Budget::default());
            oven.set_clang_compat(19);
            let mut b = ClientBridge { ast: &mut sema.ast };
            let unchecked = oven.try_fold(&mut b, e).and_then(|v| scalar_int(&b.ast.consts, v));
            assert_eq!(unchecked, Some(99), "compat-19 unchecked try_fold");

            let rep = oven
                .try_fold_checked(&mut b, e, FoldPolicy::Report)
                .expect("compat-19 checked Report after unchecked");
            assert_eq!(scalar_int(&b.ast.consts, rep.value), Some(99));
            assert!(
                rep.flags.contains(FoldFlags::ENUM_RANGE),
                "unchecked-then-checked must verify cached CONST_LOCAL and report ENUM_RANGE (got {:?})",
                rep.flags
            );
            assert!(
                oven.try_fold_checked(&mut b, e, FoldPolicy::Strict).is_none(),
                "Strict must decline on ENUM_RANGE reliance"
            );
        }
        // At compat 22, out-of-range enum conversion rejects constant init of `n`
        // (WP-3787), so `CONST_LOCAL` falls back to ambient and returns 7 cleanly.
        {
            let mut oven = Oven::new(Budget::default());
            oven.set_clang_compat(22);
            let mut b = ClientBridge { ast: &mut sema.ast };
            let rep = oven
                .try_fold_checked(&mut b, e, FoldPolicy::Report)
                .expect("compat-22 checked Report falls back to ambient 7");
            assert_eq!(scalar_int(&b.ast.consts, rep.value), Some(7));
            assert_eq!(rep.flags, FoldFlags::NONE);
        }
    });
}

#[test]
fn const_local_lax_fold_does_not_poison_strict_cache() {
    let src = format!(
        r"{STD_ICE_PRELUDE}
constexpr int id(int x) {{ return x; }}
const double cd = 0.0;
constexpr int f() {{
    const double d = 3.0;
    const int n = id((int)d) + (std::is_constant_evaluated() ? 100 : 0);
    return n;
}}
const int g_n = id((int)cd) + (std::is_constant_evaluated() ? 100 : 0);
int r_lax_first() {{ return f() + (int)cd; }}
int r_strict_second() {{ return f(); }}
int r_g_n() {{ return g_n; }}
"
    );
    with_sema(&src, Std::Cxx23, |sema| {
        let e_lax = fn_return_expr(&sema.ast, "r_lax_first");
        let e_strict = fn_return_expr(&sema.ast, "r_strict_second");
        let e_gn = fn_return_expr(&sema.ast, "r_g_n");
        let mut oven = Oven::new(Budget::default());
        let mut b = ClientBridge { ast: &mut sema.ast };

        // Lax fold FIRST must run CONST_LOCAL strictly (not read `const double d`
        // laxly as constant-initialized): falls back to ambient -> 3 (not 103).
        let lax_v = oven.fold_rvalue(&mut b, e_lax).and_then(|v| scalar_int(&b.ast.consts, v));
        assert_eq!(lax_v, Some(3), "lax fold_rvalue must not treat `const double d` as constant");

        // Strict try_fold SECOND on the same Oven must also see 3 (no cache poisoning).
        let strict_v = oven.try_fold(&mut b, e_strict).and_then(|v| scalar_int(&b.ast.consts, v));
        assert_eq!(strict_v, Some(3), "strict try_fold after lax fold must not see poisoned 103");

        // File-scope `const int g_n` reading `const double cd` must also fail
        // manifest init strictly and refold non-manifestly (0, not 100), so a
        // subsequent strict try_fold declines it.
        let gn_lax = oven.fold_rvalue(&mut b, e_gn).and_then(|v| scalar_int(&b.ast.consts, v));
        assert_eq!(gn_lax, Some(0), "file-scope g_n must refold non-manifestly (0, not 100)");
        let gn_strict = oven.try_fold(&mut b, e_gn).and_then(|v| scalar_int(&b.ast.consts, v));
        assert_eq!(gn_strict, None, "strict try_fold must reject non-constant-initialized g_n");
    });
}

#[test]
fn nesting_limit_binary_dag_is_linear() {
    // 600-level binary DAG `const int& r_i = pick(r_{i-1}, r_{i-1});` read from
    // capture-less lambdas must stay O(N) (not ~2^511) when hitting MAX_NESTING
    // and must not leak static slots across repeated evaluations.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            use std::fmt::Write;
            let mut src = String::from(
                r"
static constexpr int base = 42;
constexpr const int& pick(const int& a, const int& b) { return a; }
constexpr int dag_read() {
    const int& r0 = base;
",
            );
            for i in 1..=600 {
                let _ = writeln!(src, "    const int& r{i} = pick(r{}, r{});", i - 1, i - 1);
            }
            src.push_str(
                r"
    auto lam_read = []() { return r600; };
    return lam_read();
}
constexpr int dag_addr() {
    const int& r0 = base;
",
            );
            for i in 1..=600 {
                let _ = writeln!(src, "    const int& r{i} = pick(r{}, r{});", i - 1, i - 1);
            }
            src.push_str(
                r"
    auto lam_addr = []() { (void)&r600; return 1; };
    static_assert(lam_addr() == 1);
    return lam_addr();
}
constexpr int dag_shallow() {
    const int& s0 = base;
    const int& s1 = pick(s0, s0);
    const int& s2 = pick(s1, s1);
    auto lam = []() { return s2; };
    static_assert(lam() == 42);
    return lam();
}
int r_dag_read() { return dag_read(); }
int r_dag_addr() { return dag_addr(); }
int r_dag_shallow() { return dag_shallow(); }
",
            );

            with_sema(&src, Std::Cxx23, |sema| {
                let e_read = fn_return_expr(&sema.ast, "r_dag_read");
                let e_addr = fn_return_expr(&sema.ast, "r_dag_addr");
                let e_shallow = fn_return_expr(&sema.ast, "r_dag_shallow");
                let mut oven = Oven::new(Budget::default());
                let mut b = ClientBridge { ast: &mut sema.ast };

                let jobs_before_read = oven.stats().jobs().jobs;
                let steps_before_read = oven.stats().jobs().steps;
                let loc = b.ast.exprs.get(e_read).loc();
                let r_read = oven.evaluate(&mut b, e_read, kiln_oven::EvalContext::converted(loc));
                let jobs_read = oven.stats().jobs().jobs - jobs_before_read;
                let steps_read = oven.stats().jobs().steps - steps_before_read;
                assert!(
                    r_read.is_err(),
                    "600-level ref DAG exceeds MAX_NESTING and cannot read base"
                );
                assert!(
                    jobs_read < 2_000 && steps_read < 20_000,
                    "600-level ref DAG must resolve in linear work (jobs={jobs_read}, steps={steps_read})"
                );

                // Non-faulting address-of on the 600-level DAG exercises `Ok`
                // with nesting hits: must stay linear and reuse static slots on
                // retry (no slot leak).
                let jobs_before_addr = oven.stats().jobs().jobs;
                let steps_before_addr = oven.stats().jobs().steps;
                let r_addr1 =
                    oven.try_fold(&mut b, e_addr).and_then(|v| scalar_int(&b.ast.consts, v));
                let jobs_addr = oven.stats().jobs().jobs - jobs_before_addr;
                let steps_addr = oven.stats().jobs().steps - steps_before_addr;
                assert_eq!(r_addr1, Some(1));
                assert!(
                    jobs_addr < 2_000 && steps_addr < 20_000,
                    "600-level ref DAG addr must resolve in linear work (jobs={jobs_addr}, steps={steps_addr})"
                );
                let static_after_first = oven.stats().totals().static_bytes;
                let r_addr2 =
                    oven.try_fold(&mut b, e_addr).and_then(|v| scalar_int(&b.ast.consts, v));
                assert_eq!(r_addr2, Some(1));
                assert_eq!(
                    oven.stats().totals().static_bytes,
                    static_after_first,
                    "re-evaluating nesting-tainted Ok DAG must reuse static slots"
                );

                let shallow =
                    oven.try_fold(&mut b, e_shallow).and_then(|v| scalar_int(&b.ast.consts, v));
                assert_eq!(shallow, Some(42));
            });
        })
        .expect("spawn dag test thread")
        .join()
        .expect("dag test panicked");
}

#[test]
fn const_local_refold_order_independence() {
    // Removing `Err(p) if self.run.charge_var_init && local => p` ensures a
    // failing `CONST_LOCAL` trial still runs `refold_var_init` so the TU-wide
    // cache (`LAX_READ` vs plain `External`) does not depend on whether `f()`
    // ran via `try_fold`/`fold_rvalue` before `__builtin_constant_p(cx)`.
    let src = r"
int x = 5;
constexpr int f() {
    const int cx = __builtin_is_constant_evaluated() ? x : 9;
    return __builtin_constant_p(cx) * 10 + cx;
}
int r_call() { return f(); }
";
    with_sema(src, Std::Cxx23, |sema| {
        let e_call = fn_return_expr(&sema.ast, "r_call");
        let e_body = fn_return_expr(&sema.ast, "f");

        // Order A: fold `f()` first (triggers `bi::CONST_LOCAL` on `cx`), then
        // fold `f()`'s return expression `__builtin_constant_p(cx) * 10 + cx`.
        let (a_call, a_body) = {
            let mut oven = Oven::new(Budget::default());
            let mut b = ClientBridge { ast: &mut sema.ast };
            let c = oven.fold_rvalue(&mut b, e_call).and_then(|v| scalar_int(&b.ast.consts, v));
            let r = oven.fold_rvalue(&mut b, e_body).and_then(|v| scalar_int(&b.ast.consts, v));
            (c, r)
        };
        // Order B: fold `f()`'s return expression first, then `f()`.
        let (b_body, b_call) = {
            let mut oven = Oven::new(Budget::default());
            let mut b = ClientBridge { ast: &mut sema.ast };
            let r = oven.fold_rvalue(&mut b, e_body).and_then(|v| scalar_int(&b.ast.consts, v));
            let c = oven.fold_rvalue(&mut b, e_call).and_then(|v| scalar_int(&b.ast.consts, v));
            (r, c)
        };
        assert_eq!((a_call, a_body), (Some(19), Some(19)), "order A (call then body)");
        assert_eq!((b_call, b_body), (Some(19), Some(19)), "order B (body then call)");
    });
}

/// WP-4374 (r4 M1): speculative trials (`__builtin_constant_p`) that fail for
/// ordinary runtime reasons inside a `constexpr` variable initializer or after
/// touching a plain non-const global (`int g;`, `extern int g;`) must keep
/// memoisation enabled (otherwise fib-like recursion becomes exponential).
#[test]
fn wp4374_memo_hits_preserved_for_var_init_and_nonconst_global() {
    let var_init_src = r"
int rt();
constexpr int fib_trial(int n) {
    if (__builtin_constant_p(rt()))
        return -1;
    return n < 2 ? n : fib_trial(n - 1) + fib_trial(n - 2);
}
constexpr int x = fib_trial(22);
static_assert(x == 17711);
";
    with_sema(var_init_src, Std::Cxx23, |sema| {
        let hits = sema.oven().stats().totals().memo_hits;
        assert!(
            hits >= 20,
            "variable initializer with runtime trial must stay memoised (>=20 hits), got {hits}"
        );
    });

    let ptr_range_src = r"
constexpr bool ptr_in_range(const int *p, const int *lo, const int *hi) {
    if (__builtin_constant_p(lo <= p && p < hi))
        return lo <= p && p < hi;
    return false;
}
constexpr int fib_range(int n) {
    int a = 0, b = 1;
    if (ptr_in_range(&a, &b, &b + 1))
        return -1;
    return n < 2 ? n : fib_range(n - 1) + fib_range(n - 2);
}
constexpr int r = fib_range(22);
static_assert(r == 17711);
";
    with_sema(ptr_range_src, Std::Cxx23, |sema| {
        let hits = sema.oven().stats().totals().memo_hits;
        assert!(
            hits >= 20,
            "__is_pointer_in_range trial in var init must stay memoised (>=20 hits), got {hits}"
        );
    });

    let nonconst_global_src = r"
int g;
extern int eg;
int rt();
constexpr int fib_nonconst(int n) {
    const int *p = &g;
    const int *q = &eg;
    if (p == q || __builtin_constant_p(rt()))
        return -1;
    return n < 2 ? n : fib_nonconst(n - 1) + fib_nonconst(n - 2);
}
static_assert(fib_nonconst(22) == 17711);
";
    with_sema(nonconst_global_src, Std::Cxx23, |sema| {
        let hits = sema.oven().stats().totals().memo_hits;
        assert!(
            hits >= 20,
            "touching non-const globals must not disable memoisation (>=20 hits), got {hits}"
        );
    });
}

#[path = "oven_eval_mode/direct_links.rs"]
mod direct_links;
#[path = "oven_eval_mode/global_links.rs"]
mod global_links;
mod scratch;
