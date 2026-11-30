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

use std::sync::Arc;

use kiln_ast::consts::{ConstStore, IntBits, Scalar};
use kiln_ast::decl::{DeclKind, VarEvalState};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::RecordLayout;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_diag::{Diag, DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::{Interner, Std};
use kiln_oven::{Budget, Oven, SemaBridge, Subobject, SubobjectId};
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
