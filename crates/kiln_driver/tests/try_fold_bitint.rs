//! Non-manifest `Oven::try_fold` on `_BitInt(N)` scalars of every width
//! (WP-3758, spec/oven.md "Trial folds" and "`_BitInt`").
//!
//! Compares `Oven::try_fold` (non-manifest, silent) against `Oven::fold_manifest`
//! (manifest, silent) and `Oven::evaluate` (manifest, diagnosing) across `_BitInt`
//! widths (7, 64, 128, 129, 200, 1024), signed and unsigned, `wb`/`uwb` literals,
//! casts, operators, unsigned wrap, signed overflow, UB shifts, and
//! `__builtin_is_constant_evaluated()`. Tests both a minimal client `SemaBridge`
//! (default `opaque_size_align`) and a layout-aware bridge (`kiln_abi`).
#![forbid(unsafe_code)]

use std::sync::Arc;

use kiln_abi::Target;
use kiln_ast::consts::{ConstStore, Scalar};
use kiln_ast::decl::DeclKind;
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::RecordLayout;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_diag::{Diag, DiagEngine, DiagOptions, Level, MemorySink};
use kiln_oven::{Budget, EvalContext, EvalKind, Oven, SemaBridge, Subobject, SubobjectId};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::target::Arch;
use kiln_source::symbol::Interner;
use kiln_source::{Loc, SourceManager};

/// Minimal client `SemaBridge`: implements only the required trait methods,
/// leaving `opaque_size_align` at its default `(0, 1)`.
struct MinimalBridge<'a> {
    ast: &'a mut Ast,
    abi: &'a Target,
    cxx_year: u32,
}

impl SemaBridge for MinimalBridge<'_> {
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
        kiln_abi::ensure_layout(&mut *self.ast, record, self.abi)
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
}

/// Layout-aware client `SemaBridge`: also overrides `opaque_size_align` via
/// `kiln_abi::type_size_align`.
struct LayoutBridge<'a> {
    ast: &'a mut Ast,
    abi: &'a Target,
    cxx_year: u32,
}

impl SemaBridge for LayoutBridge<'_> {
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
        kiln_abi::ensure_layout(&mut *self.ast, record, self.abi)
    }

    fn opaque_size_align(&mut self, ty: QualType) -> (u64, u32) {
        let l = kiln_abi::type_size_align(self.ast, ty, self.abi);
        (l.size, u32::try_from(l.align).unwrap_or(1))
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
}

fn x86_target() -> Target {
    Target::for_arch(Arch::X86_64)
}

fn parse_with(src: &str, c: Option<kiln_lex::CStd>) -> (Ast, Oven, Target) {
    let sm = SourceManager::new();
    let name = if c.is_some() { "t.c" } else { "t.cpp" };
    let file = sm.add_virtual(name, src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let std = if c.is_some() { kiln_lex::Std::Cxx17 } else { kiln_lex::Std::Cxx26 };
    let opts = ParseOptions {
        std,
        c,
        exceptions: c.is_none(),
        rtti: c.is_none(),
        reflection: false,
        clang_compat: 22,
        gnu_lib_builtins: true,
        ..ParseOptions::default()
    };
    let abi = x86_target();
    let mut ppo = PpOptions::new(std);
    ppo.c = c;
    ppo.parser_pragmas = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, ppo);
    pp.enter_main_file(file);
    let tu = parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        abi.clone(),
        &opts,
        ConstexprLimits::default(),
    )
    .0;
    let errors: Vec<_> = sink.take().into_iter().filter(|d| d.level >= Level::Error).collect();
    assert!(errors.is_empty(), "parse errors:\n{errors:#?}");
    (tu.ast, tu.oven, abi)
}

/// Finds the returned expression of function `name` (or condition of its `if` statement).
fn fn_expr(ast: &Ast, name: &str) -> ExprId {
    for d in ast.decls.ids() {
        let dn = ast.decls.get(d);
        if dn.kind() != DeclKind::Function {
            continue;
        }
        let Some(sym) = dn.name().as_ident() else { continue };
        if ast.symbols().as_str(sym) != name {
            continue;
        }
        let body = ast.decls.function(d).and_then(|f| f.body).expect("body");
        let stmts = ast.lists.get(ast.stmts.compound_body(body));
        for &raw in stmts {
            let s = StmtId::new(raw);
            match ast.stmts.get(s).kind() {
                StmtKind::ReturnStmt => {
                    return ast.stmts.return_value(s).expect("return expr");
                }
                StmtKind::IfStmt => {
                    return ast.stmts.if_data(s).cond.expect("if cond");
                }
                _ => {}
            }
        }
    }
    panic!("function `{name}` with return/if expr not found");
}

fn fmt_val(ast: &Ast, cv: Option<ConstValueId>) -> String {
    let Some(cv) = cv else { return "None".into() };
    match ast.consts.scalar(cv) {
        Some(Scalar::Bool { value, .. }) => format!("Bool({value})"),
        Some(Scalar::Int { signed, bits, .. }) => {
            let words: Vec<String> = bits.words().iter().map(|w| format!("0x{w:x}")).collect();
            format!(
                "Int({}w{}, [{}])",
                if signed { "s" } else { "u" },
                bits.width(),
                words.join(",")
            )
        }
        Some(other) => format!("{other:?}"),
        None => "NonScalar".into(),
    }
}

#[derive(Clone, Copy)]
enum BridgeKind {
    Minimal,
    Layout,
}

fn fold_all(
    ast: &mut Ast,
    abi: &Target,
    oven: &mut Oven,
    e: ExprId,
    kind: BridgeKind,
    cxx_year: u32,
) -> (Option<ConstValueId>, Option<ConstValueId>, Option<ConstValueId>, bool) {
    match kind {
        BridgeKind::Minimal => {
            let mut b = MinimalBridge { ast, abi, cxx_year };
            let tf = oven.try_fold(&mut b, e);
            let fm = oven.fold_manifest(&mut b, e);
            let fr = oven.fold_rvalue(&mut b, e);
            let ev_ok =
                oven.evaluate(&mut b, e, EvalContext::new(EvalKind::Other, Loc::INVALID)).is_ok();
            (tf, fm, fr, ev_ok)
        }
        BridgeKind::Layout => {
            let mut b = LayoutBridge { ast, abi, cxx_year };
            let tf = oven.try_fold(&mut b, e);
            let fm = oven.fold_manifest(&mut b, e);
            let fr = oven.fold_rvalue(&mut b, e);
            let ev_ok =
                oven.evaluate(&mut b, e, EvalContext::new(EvalKind::Other, Loc::INVALID)).is_ok();
            (tf, fm, fr, ev_ok)
        }
    }
}

const CXX_SRC: &str = r"
enum E { E0 = 0, E1 = 5, ENeg = -3 };
enum class SE : int { A = 7, B = -2 };

constexpr _BitInt(200) g_cx_s200 = ((_BitInt(200))1 << 150) + (_BitInt(200))9;
const _BitInt(200) g_const_s200 = ((_BitInt(200))1 << 140) + (_BitInt(200))3;
constexpr _BitInt(7) g_cx_s7 = (_BitInt(7))42;

constexpr _BitInt(200) cx_add200(_BitInt(200) a, _BitInt(200) b) {
    _BitInt(200) tmp = a + b;
    return tmp;
}
constexpr _BitInt(7) cx_add7(_BitInt(7) a, _BitInt(7) b) {
    _BitInt(7) tmp = a + b;
    return tmp;
}
consteval _BitInt(200) ce_w200() {
    return ((_BitInt(200))1 << 160) + (_BitInt(200))11;
}

// Repro
int f_repro() {
    if ((unsigned _BitInt(200))-1 == (unsigned _BitInt(200))(unsigned __int128)-1) return 1;
    return 2;
}

// Direct wide & narrow scalar values at N = 7, 64, 128, 129, 200, 1024
_BitInt(7) f_s7_val() { return (_BitInt(7))63; }
unsigned _BitInt(7) f_u7_wrap() { return (unsigned _BitInt(7))127 + (unsigned _BitInt(7))1; }
_BitInt(64) f_s64_val() { return (_BitInt(64))-42; }
unsigned _BitInt(64) f_u64_wrap() { return (unsigned _BitInt(64))-1 + (unsigned _BitInt(64))1; }
_BitInt(128) f_s128_val() { return ((_BitInt(128))1 << 120) + (_BitInt(128))7; }
unsigned _BitInt(128) f_u128_wrap() { return (unsigned _BitInt(128))-1 + (unsigned _BitInt(128))1; }
_BitInt(129) f_s129_val() { return -((_BitInt(129))1 << 127); }
unsigned _BitInt(129) f_u129_wrap() { return (unsigned _BitInt(129))-1 + (unsigned _BitInt(129))1; }
_BitInt(200) f_s200_val() { return (_BitInt(200))-1; }
unsigned _BitInt(200) f_u200_max() { return (unsigned _BitInt(200))-1; }
unsigned _BitInt(200) f_u200_wrap() { return (unsigned _BitInt(200))-1 + (unsigned _BitInt(200))1; }
_BitInt(1024) f_s1024_val() { return ((_BitInt(1024))1 << 1000) + (_BitInt(1024))3; }
unsigned _BitInt(1024) f_u1024_wrap() { return (unsigned _BitInt(1024))-1 + (unsigned _BitInt(1024))1; }

// sizeof / alignof
unsigned long f_sizeof_7() { return sizeof(_BitInt(7)); }
unsigned long f_sizeof_64() { return sizeof(_BitInt(64)); }
unsigned long f_sizeof_128() { return sizeof(_BitInt(128)); }
unsigned long f_sizeof_129() { return sizeof(_BitInt(129)); }
unsigned long f_sizeof_200() { return sizeof(_BitInt(200)); }
unsigned long f_sizeof_1024() { return sizeof(_BitInt(1024)); }
unsigned long f_alignof_7() { return alignof(_BitInt(7)); }
unsigned long f_alignof_64() { return alignof(_BitInt(64)); }
unsigned long f_alignof_128() { return alignof(_BitInt(128)); }
unsigned long f_alignof_200() { return alignof(_BitInt(200)); }

// Variables, constexpr functions, immediate invocations
_BitInt(200) f_var_cx_s200() { return g_cx_s200; }
_BitInt(200) f_var_const_s200() { return g_const_s200; }
_BitInt(7) f_var_cx_s7() { return g_cx_s7; }
_BitInt(200) f_call_cx200() { return cx_add200((_BitInt(200))1 << 150, (_BitInt(200))5); }
_BitInt(7) f_call_cx7() { return cx_add7((_BitInt(7))20, (_BitInt(7))22); }
_BitInt(200) f_consteval_w200() { return ce_w200(); }
_BitInt(200) f_param_s200(_BitInt(200) p) { return p + (_BitInt(200))1; }

// Casts to and from int, __int128, bool, another _BitInt, enums
int f_cast_w200_to_int() { return (int)((_BitInt(200))-42); }
__int128 f_cast_w200_to_i128() { return (__int128)((_BitInt(200))-1); }
unsigned __int128 f_cast_u200_to_u128() { return (unsigned __int128)((unsigned _BitInt(200))-1); }
bool f_cast_u200_hi_to_bool() { return (bool)((unsigned _BitInt(200))1 << 199); }
bool f_cast_u200_zero_to_bool() { return (bool)((unsigned _BitInt(200))0); }
_BitInt(200) f_cast_bool_to_s200() { return (_BitInt(200))true; }
_BitInt(129) f_cast_s200_to_s129() { return (_BitInt(129))((_BitInt(200))-5); }
_BitInt(200) f_cast_s7_to_s200() { return (_BitInt(200))((_BitInt(7))-5); }
unsigned _BitInt(200) f_cast_s7_to_u200() { return (unsigned _BitInt(200))((_BitInt(7))-1); }
unsigned _BitInt(200) f_cast_u7_to_u200() { return (unsigned _BitInt(200))((unsigned _BitInt(7))-1); }
_BitInt(200) f_cast_enum_to_s200() { return (_BitInt(200))E1; }
_BitInt(200) f_cast_eneg_to_s200() { return (_BitInt(200))ENeg; }
E f_cast_s200_to_enum() { return (E)((_BitInt(200))5); }
_BitInt(200) f_cast_senum_to_s200() { return (_BitInt(200))SE::A; }
SE f_cast_s200_to_senum() { return (SE)((_BitInt(200))-2); }

// Operators: + - * / % << >> & | ^ ~, !, &&, ||, comparisons, conditional
_BitInt(200) f_add() { return ((_BitInt(200))1 << 150) + ((_BitInt(200))1 << 150); }
_BitInt(200) f_sub() { return ((_BitInt(200))1 << 151) - ((_BitInt(200))1 << 150); }
_BitInt(200) f_mul() { return ((_BitInt(200))1 << 100) * ((_BitInt(200))1 << 50); }
_BitInt(200) f_div() { return ((_BitInt(200))-1 << 150) / ((_BitInt(200))1 << 50); }
_BitInt(200) f_rem() { return ((_BitInt(200))1 << 150) % ((_BitInt(200))7); }
unsigned _BitInt(200) f_shr_u() { return ((unsigned _BitInt(200))1 << 199) >> 199; }
_BitInt(200) f_shr_s() { return ((_BitInt(200))-1 << 199) >> 199; }
unsigned _BitInt(200) f_bitnot() { return ~((unsigned _BitInt(200))0); }
unsigned _BitInt(200) f_bitand() { return ((unsigned _BitInt(200))-1) & ((unsigned _BitInt(200))0xFF); }
unsigned _BitInt(200) f_bitor() { return ((unsigned _BitInt(200))1 << 190) | ((unsigned _BitInt(200))1); }
unsigned _BitInt(200) f_bitxor() { return ((unsigned _BitInt(200))-1) ^ ((unsigned _BitInt(200))-1); }
bool f_lnot_hi() { return !((unsigned _BitInt(200))1 << 199); }
bool f_lnot_zero() { return !((unsigned _BitInt(200))0); }
bool f_land() { return ((unsigned _BitInt(200))1 << 199) && true; }
bool f_lor() { return ((unsigned _BitInt(200))0) || ((unsigned _BitInt(200))1 << 199); }
bool f_cmp_lt() { return ((_BitInt(200))-1) < ((_BitInt(200))0); }
bool f_cmp_gt_u() { return ((unsigned _BitInt(200))-1) > ((unsigned _BitInt(200))0); }
unsigned _BitInt(200) f_cond_t() { return ((unsigned _BitInt(200))1 << 199) ? ((unsigned _BitInt(200))1 << 190) : ((unsigned _BitInt(200))0); }
unsigned _BitInt(200) f_cond_f() { return ((unsigned _BitInt(200))0) ? ((unsigned _BitInt(200))1 << 190) : ((unsigned _BitInt(200))5); }

// Signed overflow (must be None non-manifest, diagnose manifest)
_BitInt(7) f_ovf_s7() { return (_BitInt(7))63 + (_BitInt(7))1; }
_BitInt(128) f_ovf_s128() { return ((_BitInt(128))1 << 126) + ((_BitInt(128))1 << 126); }
_BitInt(200) f_ovf_s200() { return (_BitInt(200))((unsigned _BitInt(200))-1 >> 1) + (_BitInt(200))1; }
_BitInt(200) f_ovf_s200_neg_min() { return -((_BitInt(200))1 << 199); }
_BitInt(200) f_ovf_s200_div_min() { return ((_BitInt(200))1 << 199) / (_BitInt(200))-1; }
_BitInt(1024) f_ovf_s1024() { return (_BitInt(1024))((unsigned _BitInt(1024))-1 >> 1) + (_BitInt(1024))1; }

// Shifts >= N and negative shifts (must be None non-manifest, diagnose manifest)
_BitInt(7) f_sh_s7_ge() { return (_BitInt(7))1 << 7; }
unsigned _BitInt(7) f_sh_u7_ge() { return (unsigned _BitInt(7))1 >> 7; }
_BitInt(7) f_sh_s7_neg() { return (_BitInt(7))1 << -1; }
_BitInt(200) f_sh_s200_ge() { return (_BitInt(200))1 << 200; }
unsigned _BitInt(200) f_sh_u200_ge() { return (unsigned _BitInt(200))1 >> 200; }
_BitInt(200) f_sh_s200_neg() { return (_BitInt(200))1 << -1; }
_BitInt(200) f_sh_s200_wide_neg() { return (_BitInt(200))1 << (_BitInt(200))-1; }
_BitInt(200) f_sh_s200_wide_ge() { return (_BitInt(200))1 << (_BitInt(200))200; }
_BitInt(1024) f_sh_s1024_ge() { return (_BitInt(1024))1 << 1024; }

// Div/rem by zero
_BitInt(200) f_div0_s200() { return (_BitInt(200))1 / (_BitInt(200))0; }
unsigned _BitInt(200) f_rem0_u200() { return (unsigned _BitInt(200))1 % (unsigned _BitInt(200))0; }

// Additional edge cases: narrow widths 1 & 2, wide shift counts, short-circuit, comma UB, switch, NTTP, float casts
unsigned _BitInt(1) f_u1_wrap() { return (unsigned _BitInt(1))1 + (unsigned _BitInt(1))1; }
_BitInt(2) f_s2_val() { return (_BitInt(2))-2 + (_BitInt(2))1; }
_BitInt(2) f_s2_ovf() { return (_BitInt(2))1 + (_BitInt(2))1; }
_BitInt(7) f_sh_narrow_by_wide() { return (_BitInt(7))1 << (_BitInt(200))3; }
_BitInt(7) f_sh_narrow_by_wide_huge() { return (_BitInt(7))1 << ((_BitInt(200))1 << 150); }
_BitInt(200) f_sh_wide_by_wide_huge() { return (_BitInt(200))1 << ((_BitInt(200))1 << 150); }
bool f_short_land_ub() { return false && (((_BitInt(200))1 / (_BitInt(200))0) == (_BitInt(200))0); }
bool f_short_lor_ub() { return true || (((_BitInt(200))1 / (_BitInt(200))0) == (_BitInt(200))0); }
_BitInt(200) f_short_cond_ub() { return true ? (_BitInt(200))7 : ((_BitInt(200))1 / (_BitInt(200))0); }
int f_comma_wide_ub() { return ((_BitInt(200))1 / (_BitInt(200))0, 1); }

constexpr int cx_switch200(unsigned _BitInt(200) x) {
    switch (x) {
        case (unsigned _BitInt(200))1 << 190: return 42;
        default: return 0;
    }
}
int f_switch_200() { return cx_switch200((unsigned _BitInt(200))1 << 190); }

template <unsigned _BitInt(200) V>
constexpr unsigned _BitInt(200) nttp_fn() { return V + (unsigned _BitInt(200))1; }
unsigned _BitInt(200) f_nttp_200() { return nttp_fn<((unsigned _BitInt(200))1 << 180)>(); }

double f_cast_w200_to_double() { return (double)((unsigned _BitInt(200))1 << 150); }
_BitInt(200) f_cast_double_to_w200() { return (_BitInt(200))-1234.75; }

// __builtin_is_constant_evaluated() differs between try_fold (false) and fold_manifest (true)
_BitInt(200) f_is_ce() { return __builtin_is_constant_evaluated() ? (_BitInt(200))1 : (_BitInt(200))2; }
";

const CONSTANT_CASES: &[&str] = &[
    "f_repro",
    "f_s7_val",
    "f_u7_wrap",
    "f_s64_val",
    "f_u64_wrap",
    "f_s128_val",
    "f_u128_wrap",
    "f_s129_val",
    "f_u129_wrap",
    "f_s200_val",
    "f_u200_max",
    "f_u200_wrap",
    "f_s1024_val",
    "f_u1024_wrap",
    "f_sizeof_7",
    "f_sizeof_64",
    "f_sizeof_128",
    "f_sizeof_129",
    "f_sizeof_200",
    "f_sizeof_1024",
    "f_alignof_7",
    "f_alignof_64",
    "f_alignof_128",
    "f_alignof_200",
    "f_var_cx_s200",
    "f_var_const_s200",
    "f_var_cx_s7",
    "f_call_cx200",
    "f_call_cx7",
    "f_consteval_w200",
    "f_cast_w200_to_int",
    "f_cast_w200_to_i128",
    "f_cast_u200_to_u128",
    "f_cast_u200_hi_to_bool",
    "f_cast_u200_zero_to_bool",
    "f_cast_bool_to_s200",
    "f_cast_s200_to_s129",
    "f_cast_s7_to_s200",
    "f_cast_s7_to_u200",
    "f_cast_u7_to_u200",
    "f_cast_enum_to_s200",
    "f_cast_eneg_to_s200",
    "f_cast_s200_to_enum",
    "f_cast_senum_to_s200",
    "f_cast_s200_to_senum",
    "f_add",
    "f_sub",
    "f_mul",
    "f_div",
    "f_rem",
    "f_shr_u",
    "f_shr_s",
    "f_bitnot",
    "f_bitand",
    "f_bitor",
    "f_bitxor",
    "f_lnot_hi",
    "f_lnot_zero",
    "f_land",
    "f_lor",
    "f_cmp_lt",
    "f_cmp_gt_u",
    "f_cond_t",
    "f_cond_f",
    "f_u1_wrap",
    "f_s2_val",
    "f_sh_narrow_by_wide",
    "f_short_land_ub",
    "f_short_lor_ub",
    "f_short_cond_ub",
    "f_switch_200",
    "f_nttp_200",
    "f_cast_w200_to_double",
    "f_cast_double_to_w200",
];

const NON_CONSTANT_CASES: &[&str] = &[
    "f_param_s200",
    "f_s2_ovf",
    "f_ovf_s7",
    "f_ovf_s128",
    "f_ovf_s200",
    "f_ovf_s200_neg_min",
    "f_ovf_s200_div_min",
    "f_ovf_s1024",
    "f_sh_s7_ge",
    "f_sh_u7_ge",
    "f_sh_s7_neg",
    "f_sh_s200_ge",
    "f_sh_u200_ge",
    "f_sh_s200_neg",
    "f_sh_s200_wide_neg",
    "f_sh_s200_wide_ge",
    "f_sh_narrow_by_wide_huge",
    "f_sh_wide_by_wide_huge",
    "f_sh_s1024_ge",
    "f_div0_s200",
    "f_rem0_u200",
    "f_comma_wide_ub",
];

fn run_cxx_suite(label: &str, kind: BridgeKind) {
    let (mut ast, _parse_oven, abi) = parse_with(CXX_SRC, None);
    let mut oven = Oven::new(Budget::default());
    let mut failures = Vec::new();
    for &name in CONSTANT_CASES {
        let e = fn_expr(&ast, name);
        let (tf, fm, fr, ev_ok) = fold_all(&mut ast, &abi, &mut oven, e, kind, 2026);
        let try_s = fmt_val(&ast, tf);
        let manifest_s = fmt_val(&ast, fm);
        let rvalue_s = fmt_val(&ast, fr);
        if tf.is_none() || fm.is_none() || try_s != manifest_s || rvalue_s != manifest_s || !ev_ok {
            failures.push(format!(
                "[{label}] {name}: try_fold={try_s}, fold_manifest={manifest_s}, fold_rvalue={rvalue_s}, eval_ok={ev_ok}"
            ));
        }
    }
    // Check specific expected values (repro, sizeof, alignof, calls)
    let expected: &[(&str, &str)] = &[
        ("f_repro", "Bool(false)"),
        ("f_sizeof_7", "Int(uw64, [0x1])"),
        ("f_sizeof_64", "Int(uw64, [0x8])"),
        ("f_sizeof_128", "Int(uw64, [0x10])"),
        ("f_sizeof_129", "Int(uw64, [0x18])"),
        ("f_sizeof_200", "Int(uw64, [0x20])"),
        ("f_sizeof_1024", "Int(uw64, [0x80])"),
        ("f_alignof_7", "Int(uw64, [0x1])"),
        ("f_alignof_64", "Int(uw64, [0x8])"),
        ("f_alignof_128", "Int(uw64, [0x8])"),
        ("f_alignof_200", "Int(uw64, [0x8])"),
        ("f_call_cx7", "Int(sw7, [0x2a])"),
        ("f_lnot_hi", "Bool(false)"),
        ("f_lnot_zero", "Bool(true)"),
        ("f_land", "Bool(true)"),
        ("f_lor", "Bool(true)"),
        ("f_u1_wrap", "Int(uw1, [0x0])"),
        ("f_s2_val", "Int(sw2, [0x3])"),
        ("f_sh_narrow_by_wide", "Int(sw7, [0x8])"),
        ("f_short_land_ub", "Bool(false)"),
        ("f_short_lor_ub", "Bool(true)"),
        ("f_short_cond_ub", "Int(sw200, [0x7,0x0,0x0,0x0])"),
        ("f_switch_200", "Int(sw32, [0x2a])"),
    ];
    for &(name, want) in expected {
        let e = fn_expr(&ast, name);
        let (tf, fm, _, _) = fold_all(&mut ast, &abi, &mut oven, e, kind, 2026);
        let s_tf = fmt_val(&ast, tf);
        let s_fm = fmt_val(&ast, fm);
        if s_tf != want || s_fm != want {
            failures.push(format!("[{label}] {name}: expected {want}, got tf={s_tf}, fm={s_fm}"));
        }
    }

    for &name in NON_CONSTANT_CASES {
        let e = fn_expr(&ast, name);
        let (tf, fm, fr, ev_ok) = fold_all(&mut ast, &abi, &mut oven, e, kind, 2026);
        let try_s = fmt_val(&ast, tf);
        let manifest_s = fmt_val(&ast, fm);
        let rvalue_s = fmt_val(&ast, fr);
        if tf.is_some() || fm.is_some() || fr.is_some() || ev_ok {
            failures.push(format!(
                "[{label}] {name} (non-const): try_fold={try_s}, fold_manifest={manifest_s}, fold_rvalue={rvalue_s}, eval_ok={ev_ok}"
            ));
        }
    }

    let ce_e = fn_expr(&ast, "f_is_ce");
    let (tf, fm, fr, ev_ok) = fold_all(&mut ast, &abi, &mut oven, ce_e, kind, 2026);
    let try_s = fmt_val(&ast, tf);
    let manifest_s = fmt_val(&ast, fm);
    let rvalue_s = fmt_val(&ast, fr);
    if try_s != "Int(sw200, [0x2,0x0,0x0,0x0])"
        || manifest_s != "Int(sw200, [0x1,0x0,0x0,0x0])"
        || rvalue_s != "Int(sw200, [0x2,0x0,0x0,0x0])"
        || !ev_ok
    {
        failures.push(format!(
            "[{label}] f_is_ce: try_fold={try_s}, fold_manifest={manifest_s}, fold_rvalue={rvalue_s}, eval_ok={ev_ok}"
        ));
    }

    assert!(failures.is_empty(), "failures for {label} bridge:\n{}", failures.join("\n"));
}

#[test]
fn bitint_cxx_layout_bridge() {
    run_cxx_suite("layout", BridgeKind::Layout);
}

#[test]
fn bitint_cxx_minimal_bridge() {
    run_cxx_suite("minimal", BridgeKind::Minimal);
}

const C23_SRC: &str = r"
_BitInt(7) f_wb(void) { return 42wb; }
unsigned _BitInt(6) f_uwb(void) { return 42uwb; }
_BitInt(2) f_neg_wb(void) { return -1wb; }
unsigned _BitInt(200) f_uwb_to_u200(void) { return (unsigned _BitInt(200))0xffffffffffffffffffffffffffffffffuwb; }
int f_uwb_cmp_u200(void) {
    if ((unsigned _BitInt(200))0xffffffffffffffffffffffffffffffffuwb == (unsigned _BitInt(200))-1) return 1;
    return 2;
}
unsigned _BitInt(200) f_neg_wb_to_u200(void) { return (unsigned _BitInt(200))-1wb; }
int f_c23_lnot_hi(void) { return !((unsigned _BitInt(200))1 << 199); }
int f_c23_lnot_zero(void) { return !((unsigned _BitInt(200))0); }
int f_c23_land(void) { return ((unsigned _BitInt(200))1 << 199) && 1; }
int f_c23_lor(void) { return ((unsigned _BitInt(200))0) || ((unsigned _BitInt(200))1 << 199); }
int f_c23_cond_t(void) { return ((unsigned _BitInt(200))1 << 199) ? 10 : 20; }
int f_c23_cond_f(void) { return ((unsigned _BitInt(200))0) ? 10 : 20; }
";

fn run_c23_suite(label: &str, kind: BridgeKind) {
    let (mut ast, _parse_oven, abi) = parse_with(C23_SRC, Some(kiln_lex::CStd::C23));
    let cases = [
        "f_wb",
        "f_uwb",
        "f_neg_wb",
        "f_uwb_to_u200",
        "f_uwb_cmp_u200",
        "f_neg_wb_to_u200",
        "f_c23_lnot_hi",
        "f_c23_lnot_zero",
        "f_c23_land",
        "f_c23_lor",
        "f_c23_cond_t",
        "f_c23_cond_f",
    ];
    let mut oven = Oven::new(Budget::default());
    let mut failures = Vec::new();
    for name in cases {
        let e = fn_expr(&ast, name);
        let (tf, fm, fr, ev_ok) = fold_all(&mut ast, &abi, &mut oven, e, kind, 0);
        let try_s = fmt_val(&ast, tf);
        let manifest_s = fmt_val(&ast, fm);
        let rvalue_s = fmt_val(&ast, fr);
        if tf.is_none() || fm.is_none() || try_s != manifest_s || rvalue_s != manifest_s || !ev_ok {
            failures.push(format!(
                "[{label}/c23] {name}: try_fold={try_s}, fold_manifest={manifest_s}, fold_rvalue={rvalue_s}, eval_ok={ev_ok}"
            ));
        }
    }
    let expected: &[(&str, &str)] = &[
        ("f_uwb_cmp_u200", "Bool(false)"),
        ("f_c23_lnot_hi", "Int(sw32, [0x0])"),
        ("f_c23_lnot_zero", "Int(sw32, [0x1])"),
        ("f_c23_land", "Int(sw32, [0x1])"),
        ("f_c23_lor", "Int(sw32, [0x1])"),
        ("f_c23_cond_t", "Int(sw32, [0xa])"),
        ("f_c23_cond_f", "Int(sw32, [0x14])"),
    ];
    for &(name, want) in expected {
        let e = fn_expr(&ast, name);
        let (tf, fm, _, _) = fold_all(&mut ast, &abi, &mut oven, e, kind, 0);
        let s_tf = fmt_val(&ast, tf);
        let s_fm = fmt_val(&ast, fm);
        if s_tf != want || s_fm != want {
            failures
                .push(format!("[{label}/c23] {name}: expected {want}, got tf={s_tf}, fm={s_fm}"));
        }
    }
    assert!(failures.is_empty(), "C23 failures for {label} bridge:\n{}", failures.join("\n"));
}

#[test]
fn bitint_c23_layout_bridge() {
    run_c23_suite("layout", BridgeKind::Layout);
}

#[test]
fn bitint_c23_minimal_bridge() {
    run_c23_suite("minimal", BridgeKind::Minimal);
}

#[test]
fn bitint_leaf_vs_full_equivalence() {
    let (mut ast, _parse_oven, abi) = parse_with(CXX_SRC, None);
    for (label, kind) in [("layout", BridgeKind::Layout), ("minimal", BridgeKind::Minimal)] {
        let mut oven = Oven::new(Budget::default());
        let mut leaf_hits = 0usize;
        let mut leaf_declines = 0usize;
        for &name in CONSTANT_CASES.iter().chain(NON_CONSTANT_CASES.iter()) {
            let e = fn_expr(&ast, name);
            let (leaf, full) = match kind {
                BridgeKind::Layout => {
                    let mut b = LayoutBridge { ast: &mut ast, abi: &abi, cxx_year: 2026 };
                    (oven.try_fold_leaf(&mut b, e), oven.try_fold_full(&mut b, e))
                }
                BridgeKind::Minimal => {
                    let mut b = MinimalBridge { ast: &mut ast, abi: &abi, cxx_year: 2026 };
                    (oven.try_fold_leaf(&mut b, e), oven.try_fold_full(&mut b, e))
                }
            };
            if let Some(lv) = leaf {
                leaf_hits += 1;
                assert_eq!(
                    fmt_val(&ast, lv),
                    fmt_val(&ast, full),
                    "[{label}] leaf vs full mismatch on {name}"
                );
            } else {
                leaf_declines += 1;
            }
        }
        assert!(leaf_hits > 0, "[{label}] expected narrow _BitInt shapes to hit leaf path");
        assert!(leaf_declines > 0, "[{label}] expected wide _BitInt shapes to decline leaf path");
    }
}

#[test]
fn bitint_aarch64_minimal_vs_layout() {
    let src = r"
unsigned long f_sz_7() { return sizeof(_BitInt(7)); }
unsigned long f_sz_64() { return sizeof(_BitInt(64)); }
unsigned long f_sz_65() { return sizeof(_BitInt(65)); }
unsigned long f_sz_128() { return sizeof(_BitInt(128)); }
unsigned long f_al_7() { return alignof(_BitInt(7)); }
unsigned long f_al_64() { return alignof(_BitInt(64)); }
unsigned long f_al_65() { return alignof(_BitInt(65)); }
unsigned long f_al_128() { return alignof(_BitInt(128)); }
unsigned _BitInt(128) f_u128_wrap() { return (unsigned _BitInt(128))-1 + (unsigned _BitInt(128))1; }
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("a64.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx26,
        exceptions: true,
        rtti: true,
        clang_compat: 22,
        gnu_lib_builtins: true,
        ..ParseOptions::default()
    };
    let abi = Target::for_arch(Arch::AArch64);
    let mut ppo = PpOptions::new(kiln_lex::Std::Cxx26);
    ppo.parser_pragmas = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, ppo);
    pp.enter_main_file(file);
    let mut tu = parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        abi.clone(),
        &opts,
        ConstexprLimits::default(),
    )
    .0;
    let errors: Vec<_> = sink.take().into_iter().filter(|d| d.level >= Level::Error).collect();
    assert!(errors.is_empty(), "aarch64 parse errors:\n{errors:#?}");

    let expected: &[(&str, &str)] = &[
        ("f_sz_7", "Int(uw64, [0x1])"),
        ("f_sz_64", "Int(uw64, [0x8])"),
        ("f_sz_65", "Int(uw64, [0x10])"),
        ("f_sz_128", "Int(uw64, [0x10])"),
        ("f_al_7", "Int(uw64, [0x1])"),
        ("f_al_64", "Int(uw64, [0x8])"),
        ("f_al_65", "Int(uw64, [0x10])"),
        ("f_al_128", "Int(uw64, [0x10])"),
        ("f_u128_wrap", "Int(uw128, [0x0,0x0])"),
    ];
    for (label, kind) in [("layout", BridgeKind::Layout), ("minimal", BridgeKind::Minimal)] {
        let mut oven = Oven::new(Budget::default());
        for &(name, want) in expected {
            let e = fn_expr(&tu.ast, name);
            let (tf, fm, fr, ev_ok) = fold_all(&mut tu.ast, &abi, &mut oven, e, kind, 2026);
            assert_eq!(fmt_val(&tu.ast, tf), want, "[{label}/a64] try_fold {name}");
            assert_eq!(fmt_val(&tu.ast, fm), want, "[{label}/a64] fold_manifest {name}");
            assert_eq!(fmt_val(&tu.ast, fr), want, "[{label}/a64] fold_rvalue {name}");
            assert!(ev_ok, "[{label}/a64] evaluate {name}");
        }
    }
}

/// WP-3758 review: an `Opaque` operand from a client bridge must decline
/// cleanly with `None` instead of panicking in `Compiler::convert` (or
/// elsewhere). Tests both a `MinimalBridge` on GNU vector types (which stay
/// `TyKind::Opaque` when `opaque_size_align` returns `(0, 1)`) and a bridge
/// returning an undersized `(1, 1)` for `_BitInt(200)` (which leaves
/// `_BitInt(200)` as `TyKind::Opaque` and reaches `Compiler::convert`
/// directly via `CastKind::IntegralCast`).
#[test]
fn opaque_operand_in_convert_declines_without_panic() {
    struct UndersizedBridge<'a> {
        ast: &'a mut Ast,
        abi: &'a Target,
    }
    impl SemaBridge for UndersizedBridge<'_> {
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
            kiln_abi::ensure_layout(&mut *self.ast, record, self.abi)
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
        fn opaque_size_align(&mut self, _ty: QualType) -> (u64, u32) {
            (1, 1)
        }
    }

    let vec_src = "\
typedef int v2i __attribute__((vector_size(8)));
typedef int v4i __attribute__((vector_size(16)));
long f_vec_to_long() { return (long)(v2i{1, 2}); }
v2i f_long_to_vec() { return (v2i)1LL; }
__int128 f_vec4_to_i128() { return (__int128)(v4i{1, 2, 3, 4}); }
v4i f_i128_to_vec4() { return (v4i)((__int128)1); }
int f_vec_add_lane() { return (v2i{1, 2} + v2i{3, 4})[0]; }
";
    let (mut ast, _parse_oven, abi) = parse_with(vec_src, None);
    let mut oven = Oven::new(Budget::default());
    for name in
        ["f_vec_to_long", "f_long_to_vec", "f_vec4_to_i128", "f_i128_to_vec4", "f_vec_add_lane"]
    {
        let e = fn_expr(&ast, name);
        let (tf, fm, fr, _ev_ok) =
            fold_all(&mut ast, &abi, &mut oven, e, BridgeKind::Minimal, 2026);
        assert!(tf.is_none(), "[minimal] try_fold {name} should decline, got {tf:?}");
        assert!(fm.is_none(), "[minimal] fold_manifest {name} should decline, got {fm:?}");
        assert!(fr.is_none(), "[minimal] fold_rvalue {name} should decline, got {fr:?}");
    }

    let bitint_src = "\
bool f_cast_to_opaque_cmp() { return (unsigned _BitInt(200))-1 == (unsigned _BitInt(200))0; }
int f_cast_from_opaque() { return (int)(unsigned _BitInt(200))1; }
";
    let (mut ast2, _parse_oven2, abi2) = parse_with(bitint_src, None);
    let mut oven2 = Oven::new(Budget::default());
    for name in ["f_cast_to_opaque_cmp", "f_cast_from_opaque"] {
        let e = fn_expr(&ast2, name);
        let mut br = UndersizedBridge { ast: &mut ast2, abi: &abi2 };
        assert!(oven2.try_fold(&mut br, e).is_none(), "[undersized] try_fold {name}");
        assert!(oven2.fold_manifest(&mut br, e).is_none(), "[undersized] fold_manifest {name}");
        assert!(oven2.fold_rvalue(&mut br, e).is_none(), "[undersized] fold_rvalue {name}");
    }
}
