//! Arena reachability for expressions (spec/ast.md §5.1, WP-3771):
//! verifies that sema does not leave unreachable expression nodes in
//! `ast.exprs` from discarded conversions or redundant builds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_ast::dump::{DumpOptions, dump};
use kiln_ast::expr::ExprKind;
use kiln_ast::{Ast, RawId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse_ast(src: &str, opts: &ParseOptions) -> (Ast, SourceManager, Vec<String>, bool) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: opts.clang_compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, opts, ConstexprLimits::default());
    drop(engine);
    let mut diags = Vec::new();
    let mut has_error = false;
    for d in sink.take() {
        if matches!(d.level, Level::Error | Level::Fatal) {
            has_error = true;
        }
        diags.push(d.message);
    }
    (tu.ast, sm, diags, has_error)
}

#[track_caller]
fn assert_no_orphans(src: &str) {
    let opts = ParseOptions::default();
    let (ast, sm, diags, has_error) = parse_ast(src, &opts);
    assert!(!has_error, "unexpected errors for {src:?}: {diags:?}");
    let orphans = ast.unreachable_exprs();
    if !orphans.is_empty() {
        let mut dump_buf = Vec::new();
        let dopts = DumpOptions { ids: true, sources: Some(&sm), ..DumpOptions::default() };
        let _ = dump(&ast, &dopts, &mut dump_buf);
        let dump_str = String::from_utf8_lossy(&dump_buf);
        let details: Vec<String> = orphans
            .iter()
            .map(|&e| {
                let n = ast.exprs.get(e);
                let loc = sm
                    .line_col(n.loc())
                    .map_or_else(|| "-".to_owned(), |lc| format!("{}:{}", lc.line, lc.col));
                let extra = if n.kind() == ExprKind::ImplicitCastExpr {
                    format!(" <{:?}>", ast.exprs.cast_kind(e))
                } else {
                    String::new()
                };
                format!("e{} {:?}{extra} @{loc}", e.raw(), n.kind())
            })
            .collect();
        panic!(
            "found {} unreachable expr(s) out of {}:\n  {}\n\nsource:\n{src}\n\ndump:\n{dump_str}",
            orphans.len(),
            ast.exprs.len(),
            details.join("\n  ")
        );
    }
}

#[test]
fn repro_constexpr_unsigned_gt_zero() {
    assert_no_orphans("constexpr unsigned kb = 5; int g() { return kb > 0; }");
}

#[test]
fn repro_non_constexpr_binary_lvalues() {
    assert_no_orphans(
        "int kb = 5;
         int rhs = 7;
         int f1() { return kb < 0; }
         int f2() { return 0 < kb; }
         int f3() { return kb < rhs; }
         int f4() { return kb + rhs; }
         int f5() { return kb - rhs; }",
    );
}

#[test]
fn repro_ordinary_call_callee_no_orphan_casts() {
    // Ordinary C++ unqualified call `on(kb)` builds a transient
    // `UnresolvedLookupExpr` carrier for ADL before arguments are parsed
    // (spec/ast.md §5.1), then resolves it to `DeclRefExpr`; it must leave no
    // orphan `ImplicitCastExpr` on `kb` or the callee.
    let src = "int kb = 5;\nbool on(int);\nint g() { return on(kb); }\n";
    let (ast, _sm, diags, has_error) = parse_ast(src, &ParseOptions::default());
    assert!(!has_error, "unexpected errors: {diags:?}");
    let orphans = ast.unreachable_exprs();
    assert_eq!(
        orphans.len(),
        1,
        "expected only the transient ADL UnresolvedLookupExpr: {orphans:?}"
    );
    assert_eq!(ast.exprs.get(orphans[0]).kind(), ExprKind::UnresolvedLookupExpr);
}

#[test]
fn c_mode_ordinary_call_has_zero_orphans() {
    let src = "int kb = 5;\nint on(int);\nint g(void) { return on(kb); }\n";
    let opts = ParseOptions { c: Some(kiln_lex::CStd::C17), ..ParseOptions::default() };
    let (ast, _sm, diags, has_error) = parse_ast(src, &opts);
    assert!(!has_error, "unexpected errors: {diags:?}");
    assert!(
        ast.unreachable_exprs().is_empty(),
        "C call should leave no unreachable exprs: {:?}",
        ast.unreachable_exprs()
    );
}

#[test]
fn c_style_and_const_casts() {
    assert_no_orphans(
        "unsigned u = 5; int s = 3; const int* cp = &s; int a[4];
         int    c1() { return (int)u; }
         double c2() { return (double)s; }
         void*  c3() { return (void*)a; }
         int*   c4() { return (int*)cp; }
         int*   c5() { return const_cast<int*>(cp); }",
    );
}

#[test]
fn expansion_counting_leaves_no_orphan_literals() {
    // Non-contiguous class iterators (both integral `diff` and class `Diff`)
    // counted at compile time in `expansion_runtime_size` (non-constexpr
    // `template for`) and `expansion_count_elements` / `expansion_size`
    // (constexpr `template for`): compile-time counting must not allocate
    // unattached `IntegerLiteral`s and must evaluate exact element counts.
    let src = "struct It {
                 int v;
                 constexpr int operator*() const { return v; }
                 constexpr It operator+(int n) const { return {v + n}; }
                 constexpr int operator-(It o) const { return v - o.v; }
                 constexpr bool operator!=(It o) const { return v != o.v; }
                 constexpr It& operator++() { ++v; return *this; }
               };
               template <int N> struct FixedSeq {
                 int dummy = 0;
                 constexpr It begin() const { return {0}; }
                 constexpr It end() const { return {N}; }
               };
               struct Seq {
                 int lo, hi;
                 constexpr It begin() const { return {lo}; }
                 constexpr It end() const { return {hi}; }
               };
               constexpr int run_empty() {
                 FixedSeq<0> s{};
                 int sum = 0;
                 template for (auto x : s) { sum += x; }
                 return sum;
               }
               constexpr int run_small() {
                 FixedSeq<3> s{};
                 int sum = 0;
                 template for (auto x : s) { sum += x; }
                 return sum;
               }
               constexpr int run_large() {
                 FixedSeq<20> s{};
                 int sum = 0;
                 template for (auto x : s) { sum += x; }
                 return sum;
               }
               constexpr int run_constexpr() {
                 int sum = 0;
                 template for (constexpr auto x : Seq{0, 10}) { sum += x; }
                 return sum;
               }
               static_assert(run_empty() == 0);
               static_assert(run_small() == 3);
               static_assert(run_large() == 190);
               static_assert(run_constexpr() == 45);";
    let opts = ParseOptions { std: Std::Cxx26, ..ParseOptions::default() };
    let (ast, _sm, diags, has_error) = parse_ast(src, &opts);
    assert!(!has_error, "unexpected errors: {diags:?}");
    let orphan_lits: Vec<_> = ast
        .unreachable_exprs()
        .into_iter()
        .filter(|&e| ast.exprs.get(e).kind() == ExprKind::IntegerLiteral)
        .collect();
    assert!(
        orphan_lits.is_empty(),
        "expansion compile-time counting left {} orphan IntegerLiteral(s): {orphan_lits:?}",
        orphan_lits.len()
    );
}

#[test]
fn expansion_counting_probes_are_constant_and_recorded() {
    // Total counting-probe orphans for integer-diff `count_iterating_range` must
    // be O(1) independent of N (not O(N) per element), and every prepared
    // counting evaluation must be recorded in `oven.stats()`.
    let opts = ParseOptions { std: Std::Cxx26, ..ParseOptions::default() };
    let count_orphans = |n: usize| -> (usize, usize) {
        let s = format!(
            "struct It {{
               int v;
               constexpr int operator*() const {{ return v; }}
               constexpr It operator+(int k) const {{ return {{v + k}}; }}
               constexpr int operator-(It o) const {{ return v - o.v; }}
               constexpr bool operator!=(It o) const {{ return v != o.v; }}
               constexpr It& operator++() {{ ++v; return *this; }}
             }};
             struct Seq {{
               int dummy = 0;
               constexpr It begin() const {{ return {{0}}; }}
               constexpr It end() const {{ return {{{n}}}; }}
             }};
             int run() {{
               Seq s{{}};
               int sum = 0;
               template for (auto x : s) {{ sum += x; }}
               return sum;
             }}"
        );
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", s).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        drop(engine);
        let diags = sink.take();
        assert!(diags.is_empty(), "N={n} errors: {diags:?}");
        let orphans = tu.ast.unreachable_exprs();
        assert!(
            !orphans.iter().any(|&e| tu.ast.exprs.get(e).kind() == ExprKind::IntegerLiteral),
            "N={n}: unexpected orphan IntegerLiteral"
        );
        (orphans.len(), tu.oven.stats().records().len())
    };
    let (orphans_3, stats_3) = count_orphans(3);
    let (orphans_20, stats_20) = count_orphans(20);
    assert_eq!(
        orphans_3, orphans_20,
        "counting-probe orphans must be O(1) in N (N=3 had {orphans_3}, N=20 had {orphans_20})"
    );
    assert!(
        stats_20 >= stats_3 + 17,
        "prepared expansion counting evaluations must be recorded in oven.stats() (N=3: {stats_3}, N=20: {stats_20})"
    );
}

#[test]
fn expansion_non_integer_diff_types() {
    // Non-integer difference types (`struct Diff { int n; }`, constructor
    // `Diff(int)`, and `enum class Diff : int {}`) must not fail narrowing when
    // counting iterating expansion statements (WP-3771).
    let src = "
struct AggDiff { int n; };
struct AggIt {
    int v;
    constexpr int operator*() const { return v; }
    constexpr AggIt operator+(AggDiff d) const { return {v + d.n}; }
    constexpr AggDiff operator-(AggIt o) const { return {v - o.v}; }
    constexpr bool operator!=(AggIt o) const { return v != o.v; }
    constexpr AggIt& operator++() { ++v; return *this; }
};
struct AggSeq {
    int d = 0;
    constexpr AggIt begin() const { return {0}; }
    constexpr AggIt end() const { return {3}; }
};
constexpr int f_agg() {
    AggSeq s{};
    int sum = 0;
    template for (auto x : s) { sum += x; }
    return sum;
}
static_assert(f_agg() == 3);

struct CtorDiff {
    int n;
    constexpr CtorDiff(int x) : n(x) {}
};
struct CtorIt {
    int v;
    constexpr int operator*() const { return v; }
    constexpr CtorIt operator+(CtorDiff d) const { return {v + d.n}; }
    constexpr CtorDiff operator-(CtorIt o) const { return CtorDiff(v - o.v); }
    constexpr bool operator!=(CtorIt o) const { return v != o.v; }
    constexpr CtorIt& operator++() { ++v; return *this; }
};
struct CtorSeq {
    int d = 0;
    constexpr CtorIt begin() const { return {0}; }
    constexpr CtorIt end() const { return {4}; }
};
constexpr int f_ctor() {
    CtorSeq s{};
    int sum = 0;
    template for (auto x : s) { sum += x; }
    return sum;
}
static_assert(f_ctor() == 6);

enum class EnumDiff : int {};
struct EnumIt {
    int v;
    constexpr int operator*() const { return v; }
    constexpr EnumIt operator+(EnumDiff d) const { return {v + static_cast<int>(d)}; }
    constexpr EnumDiff operator-(EnumIt o) const { return static_cast<EnumDiff>(v - o.v); }
    constexpr bool operator!=(EnumIt o) const { return v != o.v; }
    constexpr EnumIt& operator++() { ++v; return *this; }
};
struct EnumSeq {
    int d = 0;
    constexpr EnumIt begin() const { return {0}; }
    constexpr EnumIt end() const { return {4}; }
};
constexpr int f_enum() {
    EnumSeq s{};
    int sum = 0;
    template for (auto x : s) { sum += x; }
    return sum;
}
static_assert(f_enum() == 6);
";
    let opts = ParseOptions { std: Std::Cxx26, ..ParseOptions::default() };
    let (_ast, _sm, diags, has_error) = parse_ast(src, &opts);
    assert!(!has_error, "non-integer diff types must not trigger narrowing errors: {diags:?}");
}

#[test]
fn expansion_consteval_iterator_operators() {
    // `consteval` `operator+` or `operator!=` on an expansion-statement
    // iterator must not queue pending immediate invocations against the
    // synthetic counting index or escalate an enclosing `constexpr` function
    // (WP-3771).
    let src = "
struct AddIt {
    int v;
    constexpr int operator*() const { return v; }
    consteval AddIt operator+(int k) const { return {k}; }
    constexpr int operator-(AddIt o) const { return v - o.v; }
    constexpr bool operator!=(AddIt o) const { return v != o.v; }
    constexpr AddIt& operator++() { ++v; return *this; }
};
struct AddSeq {
    int d = 0;
    constexpr AddIt begin() const { return {0}; }
    constexpr AddIt end() const { return {3}; }
};
constexpr int run_add() {
    AddSeq s{};
    int sum = 0;
    template for (auto x : s) { sum += x; }
    return sum;
}
int call_add_runtime() { return run_add(); }
int direct_add_runtime() {
    AddSeq s{};
    int sum = 0;
    template for (auto x : s) { sum += x; }
    return sum;
}
static_assert(run_add() == 3);

struct NeIt {
    int v;
    constexpr int operator*() const { return v; }
    constexpr NeIt operator+(int k) const { return {v + k}; }
    constexpr int operator-(NeIt o) const { return v - o.v; }
    consteval bool operator!=(NeIt o) const { return v != o.v; }
    constexpr NeIt& operator++() { ++v; return *this; }
};
struct NeSeq {
    int d = 0;
    constexpr NeIt begin() const { return {0}; }
    constexpr NeIt end() const { return {3}; }
};
constexpr int run_ne() {
    NeSeq s{};
    int sum = 0;
    template for (auto x : s) { sum += x; }
    return sum;
}
int call_ne_runtime() { return run_ne(); }
int direct_ne_runtime() {
    NeSeq s{};
    int sum = 0;
    template for (auto x : s) { sum += x; }
    return sum;
}
static_assert(run_ne() == 3);
";
    let opts = ParseOptions { std: Std::Cxx26, ..ParseOptions::default() };
    let (_ast, _sm, diags, has_error) = parse_ast(src, &opts);
    assert!(!has_error, "consteval iterator operators in expansion statement failed: {diags:?}");
}

#[test]
fn expansion_wide_bitint_diff_type() {
    // `_BitInt(256)` is a memory-backed `WideInt`, not a `u128` scalar:
    // iterating expansion counting must fall back cleanly instead of binding a
    // scalar register to it (WP-3771).
    let src = "
using WideDiff = _BitInt(256);
struct WideIt {
    int v;
    constexpr int operator*() const { return v; }
    constexpr WideIt operator+(WideDiff d) const {
        WideDiff z = d + static_cast<WideDiff>(0);
        return {v + (z > static_cast<WideDiff>(0) ? static_cast<int>(z) : 0)};
    }
    constexpr WideDiff operator-(WideIt o) const { return static_cast<WideDiff>(v - o.v); }
    constexpr bool operator!=(WideIt o) const { return v != o.v; }
    constexpr WideIt& operator++() { ++v; return *this; }
};
struct WideSeq {
    int d = 0;
    constexpr WideIt begin() const { return {0}; }
    constexpr WideIt end() const { return {3}; }
};
constexpr int run_wide() {
    WideSeq s{};
    int sum = 0;
    template for (auto x : s) { sum += x; }
    return sum;
}
static_assert(run_wide() == 3);
";
    let opts = ParseOptions { std: Std::Cxx26, ..ParseOptions::default() };
    let (_ast, _sm, diags, has_error) = parse_ast(src, &opts);
    assert!(!has_error, "wide _BitInt(256) diff type failed: {diags:?}");
}

#[test]
fn cast_builtin_alias_fn_is_rejected() {
    // Casting a `__clang_arm_builtin_alias` function must still diagnose
    // `builtin functions must be directly called` across C-style, functional,
    // `static_cast`, and C casts (WP-3771).
    let check = |label: &str, src: &str, opts: ParseOptions| {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let mut ppo = kiln_pp::PpOptions::new(opts.std);
        ppo.c = opts.c;
        ppo.parser_pragmas = true;
        let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, ppo);
        pp.enter_main_file(file);
        let _ = kiln_parse::parse_preprocessed(
            pp,
            Arc::clone(&interner),
            &engine,
            Target::for_arch(Arch::AArch64),
            &opts,
            ConstexprLimits::default(),
        );
        drop(engine);
        let diags: Vec<String> = sink.take().into_iter().map(|d| d.message).collect();
        let count = diags
            .iter()
            .filter(|m| m.contains("builtin functions must be directly called"))
            .count();
        assert_eq!(
            count, 1,
            "{label}: expected exactly 1 builtin-fn-use diagnostic, got {count}: {diags:?}"
        );
    };
    let decl = "void f1() __attribute__((__clang_arm_builtin_alias(__builtin_sve_svcntw)));\n";
    let cxx20 = ParseOptions { std: Std::Cxx20, ..ParseOptions::default() };
    let c17 = ParseOptions { c: Some(kiln_lex::CStd::C17), ..ParseOptions::default() };
    check("C-style (bool)f1", &format!("{decl}bool g() {{ return (bool)f1; }}"), cxx20.clone());
    check("functional bool(f1)", &format!("{decl}bool g() {{ return bool(f1); }}"), cxx20.clone());
    check(
        "static_cast<bool>(f1)",
        &format!("{decl}bool g() {{ return static_cast<bool>(f1); }}"),
        cxx20.clone(),
    );
    check(
        "const_cast<int*>(f1)",
        &format!("{decl}int* g() {{ return const_cast<int*>(f1); }}"),
        cxx20.clone(),
    );
    check(
        "const_cast<bool>(f1)",
        &format!("{decl}bool g() {{ return const_cast<bool>(f1); }}"),
        cxx20,
    );
    check("C (_Bool)f1", &format!("{decl}_Bool g(void) {{ return (_Bool)f1; }}"), c17);
}

#[test]
fn binary_arithmetic_mixed_signedness() {
    assert_no_orphans(
        "unsigned u = 5; int s = 3;
         unsigned f_add() { return u + s; }
         unsigned f_sub() { return u - s; }
         unsigned f_mul() { return u * s; }
         unsigned f_div() { return u / s; }
         unsigned f_rem() { return u % s; }
         unsigned f_and() { return u & s; }
         unsigned f_or()  { return u | s; }
         unsigned f_xor() { return u ^ s; }",
    );
}

#[test]
fn comparisons_scalar_and_pointer() {
    assert_no_orphans(
        "unsigned u = 5; int s = 3; double d = 1.0; int a[4]; int* p = a;
         bool c1() { return u < s; }
         bool c2() { return u <= s; }
         bool c3() { return u > s; }
         bool c4() { return u >= s; }
         bool c5() { return u == s; }
         bool c6() { return u != s; }
         bool c7() { return u < d; }
         bool c8() { return p == a; }
         bool c9() { return p != nullptr; }",
    );
}

#[test]
fn compound_assignments() {
    assert_no_orphans(
        "void f(unsigned& u, int s, short& h, int* p) {
             u += s;
             u -= s;
             u *= s;
             h += 2u;
             h <<= 1;
             p += s;
         }",
    );
}

#[test]
fn conditional_operator_mixed_types() {
    assert_no_orphans(
        "unsigned u = 5; int s = 3; double d = 1.0;
         unsigned f1(bool b) { return b ? u : s; }
         double   f2(bool b) { return b ? u : d; }
         int      f3(bool b) { return b ? s : s; }",
    );
}

#[test]
fn constexpr_var_reads_and_default_args() {
    // Unqualified call `f()` builds a transient `UnresolvedLookupExpr` for
    // ADL; neither `kb + 1` in the default arg nor `f() + kb` may leave any
    // orphan `ImplicitCastExpr`.
    let src = "constexpr unsigned kb = 5;
               constexpr int f(int x = kb + 1) { return x; }
               int g() { return f() + kb; }";
    let (ast, _sm, diags, has_error) = parse_ast(src, &ParseOptions::default());
    assert!(!has_error, "unexpected errors: {diags:?}");
    let orphans = ast.unreachable_exprs();
    assert_eq!(orphans.len(), 1, "expected only the ADL UnresolvedLookupExpr for f(): {orphans:?}");
    assert_eq!(ast.exprs.get(orphans[0]).kind(), ExprKind::UnresolvedLookupExpr);
}

#[test]
fn pointer_arithmetic() {
    assert_no_orphans(
        "int a[4];
         int* f(int i) { return a + i; }
         int* g(int i) { return i + a; }
         long h(int* p, int* q) { return p - q; }",
    );
}

fn collect_cpp_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_cpp_files(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("cpp") {
            out.push(path);
        }
    }
}

/// Sweeps `tests/conformance/` (error-free standalone C++ TUs) and reports
/// total expressions, total unreachable expressions, breakdown by `ExprKind`,
/// and top files. Run with `--ignored --nocapture`.
#[test]
#[ignore = "full conformance corpus orphan sweep; run explicitly with --ignored --nocapture"]
fn conformance_corpus_orphan_sweep() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
    let mut files = Vec::new();
    collect_cpp_files(&root, &mut files);

    let mut tested = 0usize;
    let mut skipped_directive = 0usize;
    let mut skipped_error = 0usize;
    let mut tus_with_orphans = 0usize;
    let mut total_exprs = 0usize;
    let mut total_orphans = 0usize;
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut top_files: Vec<(usize, usize, String)> = Vec::new();

    for path in &files {
        let Ok(src) = std::fs::read_to_string(path) else { continue };
        // Skip multi-TU / module / PCH / compile-fail / header-dependent tests.
        let mut skip = false;
        let mut opts = ParseOptions::default();
        for line in src.lines().take(60) {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("//@") {
                let rest = rest.trim();
                if rest.starts_with("expect: compile-fail")
                    || rest.starts_with("module:")
                    || rest.starts_with("header-unit:")
                    || rest.starts_with("pch:")
                    || rest.starts_with("args:")
                {
                    skip = true;
                    break;
                }
                if let Some(std_val) = rest.strip_prefix("std:") {
                    let s = std_val.trim();
                    opts.std = match s {
                        "c++98" => Std::Cxx98,
                        "c++03" => Std::Cxx03,
                        "c++11" => Std::Cxx11,
                        "c++14" => Std::Cxx14,
                        "c++17" => Std::Cxx17,
                        "c++20" => Std::Cxx20,
                        "c++23" => Std::Cxx23,
                        "c++26" | "c++2c" => Std::Cxx26,
                        _ => opts.std,
                    };
                }
            }
        }
        if skip || src.contains("#include <") || src.contains("#include \"") {
            skipped_directive += 1;
            continue;
        }
        let (ast, _sm, _diags, has_error) = parse_ast(&src, &opts);
        if has_error {
            skipped_error += 1;
            continue;
        }
        tested += 1;
        let n_exprs = ast.exprs.len();
        total_exprs += n_exprs;
        let orphans = ast.unreachable_exprs();
        if !orphans.is_empty() {
            tus_with_orphans += 1;
            total_orphans += orphans.len();
            for &e in &orphans {
                let n = ast.exprs.get(e);
                let label = if n.kind() == ExprKind::ImplicitCastExpr {
                    format!("ImplicitCastExpr<{:?}>", ast.exprs.cast_kind(e))
                } else {
                    format!("{:?}", n.kind())
                };
                *by_kind.entry(label).or_default() += 1;
            }
            let rel = path.strip_prefix(&root).unwrap_or(path).display().to_string();
            top_files.push((orphans.len(), n_exprs, rel));
        }
    }

    eprintln!("=== Conformance corpus orphan sweep ===");
    eprintln!(
        "files={} tested={} skipped_directive={} skipped_error={}",
        files.len(),
        tested,
        skipped_directive,
        skipped_error
    );
    eprintln!(
        "tus_with_orphans={tus_with_orphans}/{tested} total_exprs={total_exprs} total_orphans={total_orphans}"
    );
    let mut kinds: Vec<_> = by_kind.into_iter().collect();
    kinds.sort_by_key(|b| std::cmp::Reverse(b.1));
    eprintln!("By ExprKind:");
    for (k, c) in &kinds {
        eprintln!("  {c:>7}  {k}");
    }
    top_files.sort_by_key(|b| std::cmp::Reverse(b.0));
    eprintln!("Top 30 files:");
    for (o, tot, f) in top_files.iter().take(30) {
        eprintln!("  {o:>5}/{tot:<6}  {f}");
    }
}

/// WP-5193: friend function templates whose head or trailing `requires`-clause
/// uses a `requires`-expression (`a + b`) must not allocate orphaned expression
/// copies during pattern matching or class template instantiation (0, 1, or 2
/// specializations, unqualified and qualified, with unrelated overloads present).
#[test]
fn friend_head_constraint_requires_fn_has_zero_orphans() {
    let cases = [
        // Unqualified head requires-expression, 0 / 1 / 2 instantiations.
        (
            "unqualified_0",
            "namespace n {
               template <class U> requires requires(U a, U b) { a + b; } int f(U);
               template <class T> struct S {
                 template <class U> requires requires(U a, U b) { a + b; } friend int f(U);
               };
             }",
        ),
        (
            "unqualified_1",
            "namespace n {
               template <class U> requires requires(U a, U b) { a + b; } int f(U);
               template <class T> struct S {
                 template <class U> requires requires(U a, U b) { a + b; } friend int f(U);
               };
               S<int> s1;
             }",
        ),
        (
            "unqualified_2_with_unrelated_overload",
            "namespace n {
               template <class U> requires (sizeof(U) > 4) int f(U);
               template <class U> requires requires(U a, U b) { a + b; } int f(U);
               template <class T> struct S {
                 template <class U> requires requires(U a, U b) { a + b; } friend int f(U);
               };
               S<int> s1;
               S<double> s2;
             }",
        ),
        // Qualified (`n::` and `::n::`) head and trailing requires-expressions.
        (
            "qualified_2_head_and_trailing",
            "namespace n {
               template <class U> requires requires(U a, U b) { a + b; } int f(U);
               template <class U> int g(U) requires requires(U a, U b) { a + b; };
               template <class T> struct S {
                 template <class U> requires requires(U a, U b) { a + b; } friend int n::f(U);
                 template <class U> requires requires(U a, U b) { a + b; } friend int ::n::f(U);
                 template <class U> friend int n::g(U) requires requires(U a, U b) { a + b; };
               };
               S<int> s1;
               S<double> s2;
             }",
        ),
    ];
    for (label, src) in cases {
        let opts = ParseOptions { std: Std::Cxx20, ..ParseOptions::default() };
        let (ast, _sm, diags, has_error) = parse_ast(src, &opts);
        assert!(!has_error, "{label}: unexpected errors: {diags:?}");
        let orphans = ast.unreachable_exprs();
        assert!(
            orphans.is_empty(),
            "{label}: found {} orphaned expr(s) out of {}: {:?}",
            orphans.len(),
            ast.exprs.len(),
            orphans.iter().map(|&e| (e.raw(), ast.exprs.get(e).kind())).collect::<Vec<_>>()
        );
    }
}

/// WP-5193: friend class templates with head `requires`-clauses must leave zero
/// orphaned expressions across 0, 1, and 2 instantiations.
#[test]
fn friend_class_template_head_requires_has_zero_orphans() {
    let src = "namespace n {
                 template <class U> requires requires(U a, U b) { a + b; } struct Box;
                 template <class T> struct S {
                   template <class U> requires requires(U a, U b) { a + b; } friend struct Box;
                   template <class U> requires requires(U a, U b) { a + b; } friend struct n::Box;
                 };
                 S<int> s1;
                 S<double> s2;
               }";
    let opts = ParseOptions { std: Std::Cxx20, ..ParseOptions::default() };
    let (ast, _sm, diags, has_error) = parse_ast(src, &opts);
    assert!(!has_error, "unexpected errors: {diags:?}");
    let orphans = ast.unreachable_exprs();
    assert!(
        orphans.is_empty(),
        "found {} orphaned expr(s) out of {}: {:?}",
        orphans.len(),
        ast.exprs.len(),
        orphans.iter().map(|&e| (e.raw(), ast.exprs.get(e).kind())).collect::<Vec<_>>()
    );
}

const CONSTRAINED_FRIEND_ORPHAN_CASES: &[(&str, &str)] = &[
    (
        "constrained_then_unconstrained_unqual",
        "template <class X> concept C = sizeof(X) > 1;
         namespace n {
           template <class U> int f(U);
           template <C U> int f(U);
           template <class T> struct S {
             template <C U> friend int f(U);
             template <class U> friend int f(U);
           };
           S<int> s1;
         }",
    ),
    (
        "constrained_then_unconstrained_qual",
        "template <class X> concept C = sizeof(X) > 1;
         namespace n {
           template <class U> int f(U);
           template <C U> int f(U);
           template <class T> struct S {
             template <C U> friend int n::f(U);
             template <class U> friend int ::n::f(U);
           };
           S<int> s1;
           S<char> s2;
         }",
    ),
    (
        "mixed_overload_set_two_insts",
        "template <class X> concept C = sizeof(X) > 1;
         namespace n {
           int f(int);
           template <class U> int f(U);
           template <C U> int f(U);
           template <class U> int f(U) requires (sizeof(U) > 2);
           template <class T> struct S {
             template <C U> friend int f(U);
             template <class U> friend int f(U);
             template <class U> friend int n::f(U) requires (sizeof(U) > 2);
           };
           S<int> s1;
           S<char> s2;
         }",
    ),
    (
        "enclosing_static_constexpr_decl",
        "namespace n {
           template <class U> requires requires(U a, U b) { a + b; } int f(U);
           template <class T> struct S {
             static constexpr bool ok = true;
             template <class U> requires (ok && requires(U a, U b) { a + b; }) friend int f(U);
           };
           S<int> s1;
         }",
    ),
    (
        "enclosing_static_constexpr_def",
        "namespace n {
           template <class U> requires requires(U a, U b) { a + b; } int f(U);
           template <class T> struct S {
             static constexpr bool ok = true;
             template <class U> requires (ok && requires(U a, U b) { a + b; })
             friend int f(U) { return 0; }
           };
           S<int> s1;
         }",
    ),
    (
        "nested_ttp_head_requires_and_concept",
        "template <class X> concept C = sizeof(X) > 1;
         namespace n {
           template <template <class W> requires C<W> class TT> int f();
           template <template <C W> class TT> int g();
           template <class T> struct S {
             template <template <class W> requires C<W> class TT> friend int f();
             template <template <class W> requires C<W> class TT> friend int n::f();
             template <template <C W> class TT> friend int ::n::g();
           };
           S<int> s1;
           S<double> s2;
         }",
    ),
    (
        "trailing_requires_naming_own_param_and_enclosing",
        "namespace n {
           template <class U> int f(U u) requires (sizeof(u) > 0);
           template <class U> int g(U u) requires requires { u + u; };
           template <class U> int h(int x, U y) requires (sizeof(y) > 0);
           template <class T> struct S {
             template <class U> friend int f(U u) requires (sizeof(u) > 0);
             template <class U> friend int n::g(U u) requires requires { u + u; };
             template <class U> friend int h(T x, U y) requires (sizeof(y) > 0);
             template <class U> friend int hd(T x, U y) requires (sizeof(x) > 0) { return 0; }
           };
           S<int> s1;
           S<char> s2;
         }",
    ),
];

/// WP-5193: mixed constrained and unconstrained friend function templates in an
/// overload set (across unqualified, `n::`, and `::n::` spellings) and friend
/// constraints naming an enclosing static constexpr member (declaration and
/// definition forms) must leave zero orphaned expressions.
#[test]
fn constrained_friend_overloads_and_enclosing_member_have_zero_orphans() {
    for compat in [19, 22] {
        for &(label, src) in CONSTRAINED_FRIEND_ORPHAN_CASES {
            let opts =
                ParseOptions { std: Std::Cxx20, clang_compat: compat, ..ParseOptions::default() };
            let (ast, _sm, diags, has_error) = parse_ast(src, &opts);
            assert!(!has_error, "compat {compat} {label}: unexpected errors: {diags:?}");
            let orphans = ast.unreachable_exprs();
            assert!(
                orphans.is_empty(),
                "compat {compat} {label}: found {} orphaned expr(s) out of {}: {:?}",
                orphans.len(),
                ast.exprs.len(),
                orphans.iter().map(|&e| (e.raw(), ast.exprs.get(e).kind())).collect::<Vec<_>>()
            );
        }
    }
}

/// WP-5207: `(label, source, expected_callsite_orphans)` for constrained friend
/// templates (identical, distinct, and called), namespace + friend trailing
/// requires-clauses, and constrained member templates (explicit specializations
/// and out-of-line definitions including enclosing static members, `requires
/// C<T>`, and constrained template template parameter heads). Every case must
/// compile cleanly at C++20 and C++26 under compat 19 and 22 with zero
/// constraint orphans.
const CONSTRAINED_REDECL_AND_SAT_ORPHAN_CASES: &[(&str, &str, usize)] = &[
    // (a1) Two friend templates with enclosing static constexpr member.
    (
        "a1_identical_enclosing_static_member",
        "namespace n {
           template <class T> struct S {
             static constexpr bool ok = true;
             template <class U> requires (ok && sizeof(U) > 0) friend int f(U);
             template <class U> requires (ok && sizeof(U) > 0) friend int f(U);
           };
           S<int> s1;
         }",
        0,
    ),
    (
        "a1_distinct_enclosing_static_member",
        "namespace n {
           template <class T> struct S {
             static constexpr bool ok = true;
             template <class U> requires (ok && sizeof(U) > 0) friend int f(U);
             template <class U> requires (ok && sizeof(U) > 1) friend int f(U);
           };
           S<int> s1;
         }",
        0,
    ),
    (
        "a1_distinct_enclosing_static_member_defs",
        "namespace n {
           template <class T> struct S {
             static constexpr bool ok = true;
             template <class U> requires (ok && sizeof(U) > 0) friend int f(U) { return 0; }
             template <class U> requires (ok && sizeof(U) > 1) friend int f(U) { return 1; }
           };
           S<int> s1;
         }",
        0,
    ),
    (
        "a1_enclosing_static_member_called",
        "namespace n {
           template <class T> struct S {
             static constexpr bool ok = true;
             template <class U> requires (ok && sizeof(U) > 0) friend int f(U, S) { return 0; }
           };
           int use() { S<int> s1; return f(1, s1); }
         }",
        1,
    ),
    (
        "a1_dep_static_member_called",
        "namespace n {
           template <class T> struct S {
             static constexpr bool ok = sizeof(T) > 0;
             template <class U> requires (ok && sizeof(U) > 0) friend int f(U, S) { return 0; }
           };
           int use() { S<int> s1; return f(1, s1); }
         }",
        1,
    ),
    // (a2) Two friend templates with trailing requires-clause naming parameter.
    (
        "a2_identical_trailing_requires_with_enclosing_param",
        "namespace n {
           template <class T> struct S {
             template <class U> friend int f(U u, S) requires requires { u + u; };
             template <class U> friend int f(U u, S) requires requires { u + u; };
           };
           S<int> s1;
         }",
        0,
    ),
    (
        "a2_distinct_trailing_requires_with_enclosing_param",
        "namespace n {
           template <class T> struct S {
             template <class U> friend int f(U u, S) requires requires { u + u; };
             template <class U> friend int f(U u, S) requires requires { u - u; };
           };
           S<int> s1;
         }",
        0,
    ),
    (
        "a2_trailing_requires_called",
        "namespace n {
           template <class T> struct S {
             template <class U> friend int f(U u, S) requires requires { u + u; } { return 0; }
           };
           int use() { S<int> s1; return f(1, s1); }
         }",
        1,
    ),
    // (a3) Concept constraint friends + later namespace redeclaration and call.
    (
        "a3_identical_concept_friends_and_later_redecl",
        "template <class X> concept C = sizeof(X) > 1;
         namespace n {
           template <class T> struct S {
             template <C U> friend int f(U);
             template <C U> friend int f(U);
           };
           S<int> s1; S<char> s2;
           template <C U> int f(U);
         }",
        0,
    ),
    (
        "a3_concept_friends_called",
        "template <class X> concept C = sizeof(X) > 1;
         namespace n {
           template <class T> struct S {
             template <C U> friend int f(U);
             template <C U> friend int f(U);
           };
           S<int> s1; S<char> s2;
           template <C U> int f(U) { return 0; }
           int use() { return f(1); }
         }",
        1,
    ),
    // (b) Namespace template with trailing requires naming param + matching friend.
    (
        "b_namespace_and_friend_trailing_requires_own_param",
        "namespace n {
           template <class U> int f(U u) requires requires { u + u; };
           template <class T> struct S {
             template <class U> friend int f(U u) requires requires { u + u; };
           };
           S<int> s1; S<char> s2;
         }",
        0,
    ),
    (
        "b_namespace_and_friend_trailing_requires_enclosing_param",
        "namespace n {
           template <class T> struct S;
           template <class U> int f(U u, S<int>) requires requires { u + u; };
           template <class T> struct S {
             template <class U> friend int f(U u, S) requires requires { u + u; };
           };
           S<int> s1; S<char> s2;
         }",
        0,
    ),
    (
        "b_namespace_and_friend_trailing_requires_enclosing_param_diff",
        "namespace n {
           template <class T> struct S;
           template <class U> int f(U u, S<int>) requires requires { u - u; };
           template <class T> struct S {
             template <class U> friend int f(U u, S) requires requires { u + u; };
           };
           S<int> s1; S<char> s2;
         }",
        0,
    ),
    (
        "b_namespace_and_friend_trailing_requires_T_param",
        "namespace n {
           template <class U> int f(int x, U u) requires requires { x + u; };
           template <class T> struct S {
             template <class U> friend int f(T x, U u) requires requires { x + u; } { return 0; }
           };
           S<int> s1; S<char> s2;
         }",
        0,
    ),
    // (c1) Explicit specialization of constrained member template + calls.
    (
        "c1_explicit_spec_constrained_member_called",
        "template <class X> concept C = sizeof(X) > 1;
         template <class T> struct A { template <C U> int f(U); template <class U> int f(U); };
         template <> template <C U> int A<int>::f(U) { return 1; }
         template <> template <class U> int A<int>::f(U) { return 2; }
         int use() { A<int> a; return a.f(1) + a.f('c'); }",
        2,
    ),
    // (c2) Out-of-line constrained member templates of class templates.
    (
        "c2_ool_member_ok_and_concept_called",
        "template <class X> concept C = sizeof(X) > 1;
         template <class T> struct A {
           static constexpr bool ok = true;
           template <class U> int f(U) requires (ok && C<U>);
         };
         template <class T> template <class U> int A<T>::f(U) requires (ok && C<U>) { return 1; }
         int use() { A<int> a; return a.f(1); }",
        1,
    ),
    (
        "c2_ool_member_dep_ok_and_concept_called",
        "template <class X> concept C = sizeof(X) > 1;
         template <class T> struct A {
           static constexpr bool ok = sizeof(T) > 0;
           template <class U> int f(U) requires (ok && C<U>);
         };
         template <class T> template <class U> int A<T>::f(U) requires (ok && C<U>) { return 1; }
         int use() { A<int> a; return a.f(1); }",
        1,
    ),
    (
        "c2_spec_member_ok_and_concept_called",
        "template <class X> concept C = sizeof(X) > 1;
         template <class T> struct A {
           static constexpr bool ok = true;
           template <class U> int f(U) requires (ok && C<U>);
         };
         template <> template <class U> int A<int>::f(U) requires (A<int>::ok && C<U>) { return 1; }
         int use() { A<int> a; return a.f(1); }",
        1,
    ),
    (
        "c2_ool_and_spec_member_requires_CT_called",
        "template <class X> concept C = sizeof(X) > 1;
         template <class T> struct A {
           template <class U> int f(U) requires C<T>;
         };
         template <class T> template <class U> int A<T>::f(U) requires C<T> { return 1; }
         template <> template <class U> int A<int>::f(U) requires C<int> { return 2; }
         int use() { A<int> a; return a.f(1); }",
        1,
    ),
    (
        "c2_ool_member_constrained_ttp_called",
        "template <class X> concept C = sizeof(X) > 1;
         template <class X> struct Box {};
         template <class T> struct A {
           template <template <class W> requires C<W> class TT> int f();
         };
         template <class T> template <template <class W> requires C<W> class TT> int A<T>::f() { return 1; }
         int use() { A<int> a; return a.f<Box>(); }",
        1,
    ),
    (
        "c2_spec_member_constrained_ttp_called",
        "template <class X> concept C = sizeof(X) > 1;
         template <class X> struct Box {};
         template <class T> struct A {
           template <template <class W> requires C<W> class TT> int f();
         };
         template <> template <template <class W> requires C<W> class TT> int A<int>::f() { return 2; }
         int use() { A<int> a; return a.f<Box>(); }",
        1,
    ),
];

#[test]
fn constrained_friend_and_member_templates_have_zero_constraint_orphans() {
    #[cfg(debug_assertions)]
    let _audit = kiln_sema::ScopedExprRollbackAudit::enter();
    for std in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for &(label, src, expected_callsite) in CONSTRAINED_REDECL_AND_SAT_ORPHAN_CASES {
                let opts = ParseOptions { std, clang_compat: compat, ..ParseOptions::default() };
                let (ast, _sm, diags, has_error) = parse_ast(src, &opts);
                assert!(
                    !has_error,
                    "{std:?} compat {compat} {label}: unexpected errors: {diags:?}"
                );
                let orphans = ast.unreachable_exprs();
                let mut callsite = 0usize;
                let mut constraint_orphans = Vec::new();
                for &e in &orphans {
                    let k = ast.exprs.get(e).kind();
                    if matches!(k, ExprKind::UnresolvedLookupExpr | ExprKind::MemberExpr) {
                        callsite += 1;
                    } else {
                        constraint_orphans.push((e.raw(), k));
                    }
                }
                assert!(
                    constraint_orphans.is_empty(),
                    "{std:?} compat {compat} {label}: found {} constraint orphan(s) out of {}: {constraint_orphans:?}",
                    constraint_orphans.len(),
                    ast.exprs.len()
                );
                assert_eq!(
                    callsite, expected_callsite,
                    "{std:?} compat {compat} {label}: unexpected call-site orphan count (got {callsite}, expected {expected_callsite})"
                );
            }
        }
    }
}

/// WP-5207: rolling back scratch constraint-satisfaction expressions must evict
/// their cached Oven thunks so subsequent `constexpr` expressions that reuse
/// the same `ExprId`s evaluate to their own values (and overload resolution
/// selects the constrained vs unconstrained specialization accurately).
#[test]
fn constraint_expr_rollback_preserves_oven_eval_and_overload_selection() {
    #[cfg(debug_assertions)]
    let _audit = kiln_sema::ScopedExprRollbackAudit::enter();
    let src = "template <class X> concept C = sizeof(X) > 1;
               template <class T> struct A {
                 template <C U> constexpr int f(U) const;
                 template <class U> constexpr int f(U) const;
               };
               template <> template <C U> constexpr int A<int>::f(U) const { return 1; }
               template <> template <class U> constexpr int A<int>::f(U) const { return 2; }
               constexpr int g(int x) { return x + 2; }
               constexpr A<int> a{};
               static_assert(a.f(1) == 1);
               static_assert(a.f('c') == 2);
               static_assert(!(sizeof(char) > 1));
               static_assert(g(1) == 3);
               static_assert(a.f(1) + a.f('c') + g(4) == 9);";
    for std in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            let opts = ParseOptions { std, clang_compat: compat, ..ParseOptions::default() };
            let (ast, _sm, diags, has_error) = parse_ast(src, &opts);
            assert!(!has_error, "{std:?} compat {compat}: unexpected errors: {diags:?}");
            let constraint_orphans: Vec<_> = ast
                .unreachable_exprs()
                .into_iter()
                .filter(|&e| {
                    !matches!(
                        ast.exprs.get(e).kind(),
                        ExprKind::UnresolvedLookupExpr | ExprKind::MemberExpr
                    )
                })
                .map(|e| (e.raw(), ast.exprs.get(e).kind()))
                .collect();
            assert!(
                constraint_orphans.is_empty(),
                "{std:?} compat {compat}: found constraint orphans: {constraint_orphans:?}"
            );
        }
    }
}

/// WP-5207: after constraint satisfaction rolls back scratch
/// `ConceptSpecializationExpr` / `RequiresExpr` rows, no `ExprId`-keyed `Sema`
/// table (including `inst.concepts.expr_sat`) may retain a rolled-back id, and
/// a subsequent dependent `RequiresExpr` reusing that id must not inherit a
/// stale satisfaction record.
#[test]
fn constraint_expr_rollback_evicts_expr_sat_and_leaves_no_dangling_ids() {
    use kiln_parse::parse_preprocessed_retained;
    use kiln_pp::{ClangFeatures, ModuleOptions, PpOptions, Preprocessor};

    #[cfg(debug_assertions)]
    let _audit = kiln_sema::ScopedExprRollbackAudit::enter();

    let m5 = "export module m;
export template <class X> concept C = sizeof(X) > 1;
export template <class T> struct S { using type = char; };
template <class T> requires (sizeof(T) > 0 && C<T>) struct S<T> { using type = int; };
export using T1 = S<int>::type;
export template <class T> requires C<T> int g(T);
export template <class T> constexpr bool h = requires (T t) { t + t; };
";
    let non_mod = "template <class X> concept C = sizeof(X) > 1;
template <class T> struct S { using type = char; };
template <class T> requires (sizeof(T) > 0 && C<T>) struct S<T> { using type = int; };
using T1 = S<int>::type;
template <class T> requires C<T> int g(T);
template <class T> constexpr bool h = requires (T t) { t + t; };
static_assert(h<int> && !h<void*>);
";

    for (label, fname, src, modules) in
        [("m5_module", "m5.cppm", m5, true), ("requires_and_concept_sat", "t.cpp", non_mod, false)]
    {
        for std in [Std::Cxx20, Std::Cxx26] {
            for compat in [19, 22] {
                let sm = SourceManager::new();
                let file = sm.add_virtual(fname, src.to_owned()).expect("location space");
                let interner = Arc::new(Interner::new());
                let sink = MemorySink::new();
                let opts = ParseOptions { std, clang_compat: compat, ..ParseOptions::default() };
                let dopts = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
                let engine = DiagEngine::new(&sm, &dopts, sink.clone());
                let mut ppo = PpOptions::new(std);
                if modules {
                    ppo.modules = Some(ModuleOptions::default());
                }
                let mut pp = Preprocessor::new(&sm, &engine, &interner, ppo);
                let features = ClangFeatures::new("x86_64-unknown-linux-gnu", std, &[])
                    .expect("x86-64 features");
                pp.set_feature_queries(Box::new(features));
                pp.enter_main_file(file);
                let (sema, _pp) = parse_preprocessed_retained(
                    pp,
                    Arc::clone(&interner),
                    &engine,
                    Target::for_arch(Arch::X86_64),
                    &opts,
                    ConstexprLimits::default(),
                    None,
                );
                let errors: Vec<_> = sink
                    .take()
                    .into_iter()
                    .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
                    .map(|d| d.message)
                    .collect();
                assert!(errors.is_empty(), "{label} {std:?} compat {compat}: errors: {errors:?}");

                let limit = sema.ast.exprs.len() as u32;
                for e in sema.inst.concepts.expr_sat_keys() {
                    assert!(
                        e.index() <= limit,
                        "{label} {std:?} compat {compat}: dangling expr_sat key {e:?} > {limit}"
                    );
                    let n = sema.ast.exprs.get(e);
                    assert!(
                        matches!(
                            n.kind(),
                            ExprKind::ConceptSpecializationExpr | ExprKind::RequiresExpr
                        ) && n.deps().is_none(),
                        "{label} {std:?} compat {compat}: stale expr_sat key {e:?} points to {:?} (deps={:?})",
                        n.kind(),
                        n.deps()
                    );
                }
                #[cfg(debug_assertions)]
                sema.assert_no_dangling_expr_ids(limit);
            }
        }
    }
}

/// Helper running `parse_preprocessed_retained` and returning `(errors, stats,
/// ast_dump, used_var_names)` for rollback-contract tests.
fn parse_retained_for_rollback_test(
    src: &str,
    std: Std,
    compat: u32,
) -> (Vec<String>, kiln_sema::RollbackStats, String, Vec<String>) {
    use kiln_parse::parse_preprocessed_retained;
    use kiln_pp::{ClangFeatures, PpOptions, Preprocessor};

    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let opts = ParseOptions { std, clang_compat: compat, ..ParseOptions::default() };
    let dopts = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let ppo = PpOptions::new(std);
    let mut pp = Preprocessor::new(&sm, &engine, &interner, ppo);
    let features =
        ClangFeatures::new("x86_64-unknown-linux-gnu", std, &[]).expect("x86-64 features");
    pp.set_feature_queries(Box::new(features));
    pp.enter_main_file(file);
    let (sema, _pp) = parse_preprocessed_retained(
        pp,
        Arc::clone(&interner),
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
        None,
    );
    let errors: Vec<String> = sink
        .take()
        .into_iter()
        .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
        .map(|d| d.message)
        .collect();
    let stats = sema.rollback_stats();
    #[cfg(debug_assertions)]
    sema.assert_no_dangling_expr_ids(sema.ast.exprs.len() as u32);
    let mut dump_buf = Vec::new();
    let _ = dump(&sema.ast, &DumpOptions::default(), &mut dump_buf);
    let dump_str = String::from_utf8_lossy(&dump_buf).into_owned();
    let mut used_vars = Vec::new();
    for raw in 1..=sema.ast.decls.len() as u32 {
        let d = kiln_ast::DeclId::new(raw);
        let n = sema.ast.decls.get(d);
        if n.kind() == kiln_ast::decl::DeclKind::Var
            && n.flags().contains(kiln_ast::decl::DeclFlags::USED)
        {
            used_vars.push(sema.decl_name(d));
        }
    }
    (errors, stats, dump_str, used_vars)
}

/// WP-5207: cost-as-a-test verifying `RollbackStats::scanned == 0` and zero
/// dangling `ExprId`s across all three rollback-contract workloads:
/// 1. Persistent `ovl.members` table × repeated atom satisfactions (Class X).
/// 2. Nested requirements (`requires { { e } -> concept; }`) populating
///    `atom_cache` / `used_params` journals (Class J).
/// 3. `source_location` default-argument uses populating `Oven::thunks_at`
///    journals (Class J).
#[test]
fn rollback_cost_ovl_members_nested_req_and_srcloc_probes_scan_zero() {
    use std::fmt::Write as _;

    #[cfg(debug_assertions)]
    let _audit = kiln_sema::ScopedExprRollbackAudit::enter();

    // 1. ovl.members Class X probe
    let mut ovl_src = String::from(
        "struct S { void f(int); void f(double); };\n\
         template <class T> void h(S s, T x) {\n",
    );
    for _ in 0..200 {
        ovl_src.push_str("  s.f(x);\n");
    }
    ovl_src.push_str(
        "}\n\
         template <int I> concept P = I >= 0;\n\
         template <int I> requires P<I> constexpr int g() { return I; }\n\
         constexpr int total = 0",
    );
    for i in 0..100 {
        let _ = write!(ovl_src, " + g<{i}>()");
    }
    ovl_src.push_str(";\nstatic_assert(total == 4950);\n");

    let (errs, stats, _, _) = parse_retained_for_rollback_test(&ovl_src, Std::Cxx26, 22);
    assert!(errs.is_empty(), "ovl.members probe errors: {errs:?}");
    assert!(stats.windows >= 100, "ovl.members probe windows: {stats:?}");
    assert!(stats.rolled_back >= 100, "ovl.members probe rolled_back: {stats:?}");
    assert_eq!(stats.scanned, 0, "ovl.members probe scanned must be 0: {stats:?}");

    // 2. Nested-requirement Class J probe (atom_cache + used_params)
    let mut nested_src = String::from(
        "template <class T> concept IsInt = __is_same(T, int);\n\
         template <class T, int N> concept Nested = requires (T x) {\n\
           { x + N } -> IsInt;\n\
           requires (sizeof(T) > 0 && N >= 0);\n\
         };\n\
         template <int N> requires Nested<int, N> constexpr int f() { return N; }\n\
         constexpr int total = 0",
    );
    for i in 0..80 {
        let _ = write!(nested_src, " + f<{i}>()");
    }
    nested_src.push_str(";\nstatic_assert(total == 3160);\n");

    let (errs, stats, _, _) = parse_retained_for_rollback_test(&nested_src, Std::Cxx26, 22);
    assert!(errs.is_empty(), "nested-req probe errors: {errs:?}");
    assert!(stats.windows >= 80, "nested-req probe windows: {stats:?}");
    assert!(stats.rolled_back >= 80, "nested-req probe rolled_back: {stats:?}");
    assert_eq!(stats.scanned, 0, "nested-req probe scanned must be 0: {stats:?}");

    // 3. source_location default-argument Class J probe (Oven::thunks_at)
    let mut srcloc_src = String::from(
        "namespace std {\n\
         struct source_location {\n\
           struct __impl { const char* _M_file_name; const char* _M_function_name; unsigned _M_line; unsigned _M_column; };\n\
           const __impl* _M_impl;\n\
           static consteval source_location current(const __impl* p = __builtin_source_location()) noexcept { return {p}; }\n\
           constexpr unsigned line() const noexcept { return _M_impl->_M_line; }\n\
         };\n\
         }\n\
         constexpr unsigned get_line(std::source_location loc = std::source_location::current()) { return loc.line(); }\n\
         constexpr unsigned base_lines = 0",
    );
    for _ in 0..64 {
        srcloc_src.push_str(" + get_line()");
    }
    srcloc_src.push_str(
        ";\n\
         template <int N> concept HasLine = (get_line() > 0) && (N >= 0);\n\
         template <int N> requires HasLine<N> constexpr int g() { return N; }\n\
         constexpr int total = 0",
    );
    for i in 0..64 {
        let _ = write!(srcloc_src, " + g<{i}>()");
    }
    srcloc_src.push_str(";\nstatic_assert(base_lines > 0 && total == 2016);\n");

    let (errs, stats, _, _) = parse_retained_for_rollback_test(&srcloc_src, Std::Cxx26, 22);
    assert!(errs.is_empty(), "source_location probe errors: {errs:?}");
    assert!(stats.windows >= 64, "source_location probe windows: {stats:?}");
    assert!(stats.rolled_back >= 64, "source_location probe rolled_back: {stats:?}");
    assert_eq!(stats.scanned, 0, "source_location probe scanned must be 0: {stats:?}");
}

/// WP-5207: inside an `EvalSession`, a nested scratch atom that emits a hard
/// diagnostic is recorded in `session::Replay` (`Key::Atom(e, args)`) while
/// `atom_cache` skips it. `Replay::max_atom_expr` must refuse rollback for
/// that scratch window so no dangling `ExprId` survives in `Replay` under
/// `ScopedExprRollbackAudit`, and re-running the session replays cleanly.
#[test]
fn eval_session_erroring_nested_scratch_atom_leaves_no_dangling_replay_ids() {
    use kiln_parse::{
        CancelToken, EvalSession, HostCalls, HostError, HostOut, RunBudget,
        parse_preprocessed_retained,
    };
    use kiln_pp::{ClangFeatures, PpOptions, Preprocessor};

    struct NoHost;
    impl HostCalls for NoHost {
        fn call(
            &mut self,
            op: u32,
            _ints: &[u64],
            _bytes: &[u8],
            _out: &mut HostOut<'_>,
        ) -> Result<u64, HostError> {
            Err(HostError::new(format!("unknown op {op}")))
        }
    }

    #[cfg(debug_assertions)]
    let _audit = kiln_sema::ScopedExprRollbackAudit::enter();

    // `Outer<T>` contains an inline nested requirement `requires (non_const(T{}))`,
    // whose substituted atom expression is allocated as a scratch `ExprId`
    // during satisfaction and emits a hard non-constant atomic constraint
    // error (recorded in `session::Replay` while `atom_cache` skips it).
    // Following it with `ok_check<T>()` triggers a subsequent committed
    // rollback so `ScopedExprRollbackAudit` checks `Replay` for dangling
    // `ExprId`s.
    let src = "
bool non_const(int);
template <class T> concept Outer = requires { requires (non_const(T{})); };
template <class T> concept OkC = sizeof(T) > 0;
template <class T> requires Outer<T> constexpr int check() { return 1; }
template <class T> constexpr int check() { return 0; }
template <class T> requires OkC<T> constexpr int ok_check() { return 2; }
template <class T> struct A { static consteval int f() { return check<T>() + ok_check<T>(); } };
static_assert(sizeof(A<int>) > 0);
using XA = A<int>;
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let opts = ParseOptions { std: Std::Cxx26, clang_compat: 22, ..ParseOptions::default() };
    let dopts = DiagOptions { clang_compat: 22, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let ppo = PpOptions::new(Std::Cxx26);
    let mut pp = Preprocessor::new(&sm, &engine, &interner, ppo);
    let features =
        ClangFeatures::new("x86_64-unknown-linux-gnu", Std::Cxx26, &[]).expect("x86-64 features");
    pp.set_feature_queries(Box::new(features));
    pp.enter_main_file(file);
    let (sema, _pp) = parse_preprocessed_retained(
        pp,
        Arc::clone(&interner),
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
        None,
    );
    let tu_diags = sink.take();
    assert!(tu_diags.is_empty(), "TU parse had unexpected diags: {tu_diags:?}");

    let mut sess = EvalSession::open(sema).expect("session opens");
    let entry = sess.entry_named("XA::f").expect("entry lookup");
    let cancel = CancelToken::new();
    let r1 = sess.run(entry, &mut NoHost, RunBudget::PROGRAM, &cancel);
    assert!(
        !r1.diagnostics.is_empty(),
        "expected hard non-bool atomic constraint diagnostic on first run, got: {:?}",
        r1.result
    );
    // Run a second time to verify Replay safely replays the recorded Key::Atom
    // without any dangling ExprId.
    let r2 = sess.run(entry, &mut NoHost, RunBudget::PROGRAM, &cancel);
    assert!(
        !r2.diagnostics.is_empty(),
        "expected replayed diagnostic on second run, got: {:?}",
        r2.result
    );
}

/// WP-5207: pins odr-use marks, AST dump shape, and refused-rollback
/// restoration of `pending_odr` / `potential_caps` through
/// `Sema::with_scratch_exprs` across both committed and refused windows.
#[test]
fn rollback_preserves_odr_uses_and_ast_on_committed_and_refused_windows() {
    #[cfg(debug_assertions)]
    let _audit = kiln_sema::ScopedExprRollbackAudit::enter();

    let src = "
template <class T> concept C_commit = sizeof(T) > 1;
template <class T> concept C_refuse = requires { [] { return sizeof(T); }(); };
template <class T> requires C_commit<T> int fc(T) { return 1; }
template <class T> requires C_refuse<T> int fr(T) { return 2; }
int use_odr() {
  static int sx = 42;
  constexpr int k = 7;
  auto lam = [&]() {
    return fc(k) + fr(sx);
  };
  return lam();
}
";
    for compat in [19, 22] {
        let (errs, stats, dump_str, used_vars) =
            parse_retained_for_rollback_test(src, Std::Cxx26, compat);
        assert!(errs.is_empty(), "compat {compat}: unexpected errors: {errs:?}");
        assert!(stats.rolled_back >= 1, "compat {compat}: expected committed rollback: {stats:?}");
        assert!(stats.refused >= 1, "compat {compat}: expected refused rollback: {stats:?}");
        assert_eq!(stats.scanned, 0, "compat {compat}: scanned must be 0: {stats:?}");
        assert!(
            used_vars.iter().any(|v| v == "sx"),
            "compat {compat}: expected `sx` to remain odr-used, got: {used_vars:?}"
        );
        assert!(
            !used_vars.iter().any(|v| v == "k"),
            "compat {compat}: `constexpr int k` passed by value must not be spuriously odr-used: {used_vars:?}"
        );
        assert!(
            dump_str.contains("FunctionDecl") && dump_str.contains("use_odr"),
            "compat {compat}: AST dump missing use_odr"
        );
    }
}

/// WP-5207: pins an erroring static data member initializer instantiated via
/// `instantiate_deferred_atom_var` before `with_scratch_exprs` (hard error,
/// matching base and clang 19/22).
#[test]
fn deferred_atom_var_erroring_static_member_initializer_reports_hard_error() {
    #[cfg(debug_assertions)]
    let _audit = kiln_sema::ScopedExprRollbackAudit::enter();

    let src = "
template <class T> struct S {
  static constexpr bool ok = T::missing;
  template <class U> requires ok static int f(U) { return 1; }
  template <class U> static int f(U) { return 2; }
};
int x = S<int>::f(1);
";
    for compat in [19, 22] {
        let (errs, stats, _, _) = parse_retained_for_rollback_test(src, Std::Cxx26, compat);
        assert!(
            errs.iter()
                .any(|e| e.contains("cannot be used prior to '::'") || e.contains("no members")),
            "compat {compat}: expected hard instantiation error for S<int>::ok, got: {errs:?}"
        );
        assert_eq!(stats.scanned, 0, "compat {compat}: scanned must be 0: {stats:?}");
    }
}

/// WP-5207: sweeps `tests/conformance/templates`, `temp.constr.*`, and
/// `expr.prim.req.*` under `ScopedExprRollbackAudit` and prints aggregated
/// `RollbackStats` (`windows`, `rolled_back`, `refused`, `scanned`).
#[test]
#[ignore = "conformance rollback-stats sweep; run explicitly with --ignored --nocapture"]
fn conformance_templates_concepts_rollback_stats() {
    #[cfg(debug_assertions)]
    let _audit = kiln_sema::ScopedExprRollbackAudit::enter();

    let conf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
    let dirs = [
        "templates",
        "temp.constr.atomic",
        "temp.constr.constr",
        "temp.constr.decl",
        "temp.constr.fold",
        "temp.constr.normal",
        "temp.constr.order",
        "expr.prim.req.compound",
        "expr.prim.req.general",
        "expr.prim.req.nested",
        "expr.prim.req.type",
    ];
    let mut files = Vec::new();
    for d in dirs {
        collect_cpp_files(&conf.join(d), &mut files);
    }
    files.sort();
    let mut totals = kiln_sema::RollbackStats::default();
    let mut tested = 0usize;
    let mut skipped = 0usize;
    for path in &files {
        let Ok(src) = std::fs::read_to_string(path) else { continue };
        let mut skip = false;
        let mut std = Std::Cxx26;
        for line in src.lines().take(60) {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("//@") {
                let rest = rest.trim();
                if rest.starts_with("module:")
                    || rest.starts_with("header-unit:")
                    || rest.starts_with("pch:")
                    || rest.starts_with("args:")
                {
                    skip = true;
                    break;
                }
                if let Some(s) = rest.strip_prefix("std:") {
                    std = match s.trim() {
                        "c++98" => Std::Cxx98,
                        "c++03" => Std::Cxx03,
                        "c++11" => Std::Cxx11,
                        "c++14" => Std::Cxx14,
                        "c++17" => Std::Cxx17,
                        "c++20" => Std::Cxx20,
                        "c++23" => Std::Cxx23,
                        _ => Std::Cxx26,
                    };
                }
            }
            if t.starts_with("#include") {
                skip = true;
                break;
            }
        }
        if skip {
            skipped += 1;
            continue;
        }
        let (_, stats, _, _) = parse_retained_for_rollback_test(&src, std, 22);
        assert_eq!(stats.scanned, 0, "scanned != 0 on {}", path.display());
        totals.windows += stats.windows;
        totals.rolled_back += stats.rolled_back;
        totals.refused += stats.refused;
        totals.scanned += stats.scanned;
        tested += 1;
    }
    println!(
        "conformance_templates_concepts_rollback_stats: tested={tested} skipped={skipped} windows={} rolled_back={} refused={} empty={} scanned={}",
        totals.windows,
        totals.rolled_back,
        totals.refused,
        totals.windows - totals.rolled_back - totals.refused,
        totals.scanned,
    );
    assert!(totals.windows > 0);
    assert_eq!(totals.scanned, 0);
}
