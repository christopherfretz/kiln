//! Structured-binding pack element identity (spec/ast.md §4.2,
//! spec/sema-templates.md §7.1; WP-5467).
//!
//! Pins the flat binding-list order and stable client identity
//! `(ast.local_index(ast.decls.binding_decomp(b)?), pos)` across:
//! - member-wise classes, arrays, and tuple-like types (with holding vars);
//! - pack alone (`[...xs]`), first (`[...xs, z]`), middle (`[a, ...xs, z]`),
//!   last (`[a, ...xs]`), and empty packs (0 elements);
//! - decompositions by value and by reference (`auto&`, `const auto&`);
//! - free function templates and member functions of class templates;
//! - default, odr-uses, and written-refs+odr-uses configurations.

use std::collections::HashSet;
use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{BinaryOp, ExprKind};
use kiln_ast::stmt::StmtKind;
use kiln_ast::{Ast, DeclId, ExprId, StmtId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn target() -> Target {
    Target::for_arch(Arch::X86_64)
}

fn configs() -> [(&'static str, ParseOptions); 3] {
    let std = Std::Cxx26;
    [
        ("default", ParseOptions { std, clang_compat: 22, ..ParseOptions::default() }),
        (
            "odr-uses",
            ParseOptions { std, clang_compat: 22, odr_uses: true, ..ParseOptions::default() },
        ),
        (
            "written-refs",
            ParseOptions {
                std,
                clang_compat: 22,
                written_refs: true,
                odr_uses: true,
                ..ParseOptions::default()
            },
        ),
    ]
}

fn parse_src(src: &str, opts: &ParseOptions) -> Ast {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let tu = parse_tu(&sm, &interner, file, &engine, target(), opts, ConstexprLimits::default());
    drop(engine);
    let errors: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
    tu.ast
}

fn decl_name(ast: &Ast, d: DeclId) -> String {
    ast.decls
        .get(d)
        .name()
        .as_ident()
        .map_or_else(String::new, |s| ast.symbols().as_str(s).to_owned())
}

/// Instantiated function / method specializations named `name` that have a body
/// (both function template specializations and member functions instantiated
/// from a class template).
fn find_fn_specs(ast: &Ast, name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            let n = ast.decls.get(d);
            n.kind().is_function()
                && decl_name(ast, d) == name
                && (ast.spec_info(d).is_some() || ast.instantiated_from(d).is_some())
                && ast.decls.function(d).and_then(|f| f.body).is_some()
        })
        .collect()
}

fn body_exprs(ast: &Ast, root: StmtId) -> Vec<ExprId> {
    enum Item {
        Stmt(StmtId),
        Expr(ExprId),
    }
    let mut out = Vec::new();
    let mut stack = vec![Item::Stmt(root)];
    let mut ekids = Vec::new();
    while let Some(item) = stack.pop() {
        match item {
            Item::Stmt(s) => match ast.stmts.get(s).kind() {
                StmtKind::CompoundStmt => {
                    let stmts: Vec<_> =
                        ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)).collect();
                    stack.extend(stmts.into_iter().rev().map(Item::Stmt));
                }
                StmtKind::DeclStmt => {
                    let decls: Vec<_> =
                        ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)).collect();
                    for d in decls.into_iter().rev() {
                        if let Some(init) = ast.decls.var(d).and_then(|v| v.init) {
                            stack.push(Item::Expr(init));
                        }
                    }
                }
                StmtKind::ExprStmt => stack.push(Item::Expr(ast.stmts.expr_stmt_expr(s))),
                StmtKind::ReturnStmt => {
                    if let Some(e) = ast.stmts.return_value(s) {
                        stack.push(Item::Expr(e));
                    }
                }
                _ => {}
            },
            Item::Expr(e) => {
                out.push(e);
                ekids.clear();
                ast.exprs.children_into(e, &ast.lists, &mut ekids);
                stack.extend(ekids.iter().rev().copied().map(Item::Expr));
            }
        }
    }
    out
}

fn strip_implicit(ast: &Ast, mut e: ExprId) -> ExprId {
    loop {
        match ast.exprs.get(e).kind() {
            ExprKind::ImplicitCastExpr
            | ExprKind::ParenExpr
            | ExprKind::ConstantExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr => {
                e = ast.exprs.operand(e);
            }
            _ => return e,
        }
    }
}

fn call_args_of(ast: &Ast, exprs: &[ExprId], callee_name: &str) -> Vec<ExprId> {
    for &e in exprs {
        if ast.exprs.get(e).kind() != ExprKind::CallExpr {
            continue;
        }
        let callee = strip_implicit(ast, ast.exprs.callee(e));
        if ast.exprs.get(callee).kind() == ExprKind::DeclRefExpr
            && decl_name(ast, ast.exprs.decl(callee)) == callee_name
        {
            return ast.lists.iter::<ExprId>(ast.exprs.call_args(e)).collect();
        }
    }
    panic!("no CallExpr to `{callee_name}` found");
}

fn decl_refs_in_expr(ast: &Ast, root: ExprId, name: &str) -> Vec<ExprId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    let mut kids = Vec::new();
    while let Some(e) = stack.pop() {
        if ast.exprs.get(e).kind() == ExprKind::DeclRefExpr
            && decl_name(ast, ast.exprs.decl(e)) == name
        {
            out.push(e);
        }
        kids.clear();
        ast.exprs.children_into(e, &ast.lists, &mut kids);
        stack.extend(kids.iter().rev().copied());
    }
    out
}

fn eval_const_index(ast: &Ast, e: ExprId) -> Option<u64> {
    let e = strip_implicit(ast, e);
    match ast.exprs.get(e).kind() {
        ExprKind::IntegerLiteral => ast.exprs.int_value(e),
        ExprKind::SubstNonTypeTemplateParmExpr => {
            eval_const_index(ast, ast.exprs.subst_replacement(e))
        }
        ExprKind::BinaryOperator => {
            let kids = ast.exprs.children(e, &ast.lists);
            let l = eval_const_index(ast, *kids.first()?)?;
            let r = eval_const_index(ast, *kids.get(1)?)?;
            match ast.exprs.binary_op(e) {
                BinaryOp::Add => Some(l + r),
                BinaryOp::Sub => l.checked_sub(r),
                _ => None,
            }
        }
        _ => None,
    }
}

fn assert_pack_index_tables(ast: &Ast, elem_expr: ExprId, expected_idx: u64, label: &str) {
    let orig = ast
        .templates
        .pack_index_origin
        .get(elem_expr)
        .copied()
        .unwrap_or_else(|| panic!("{label}: missing pack_index_origin for {elem_expr:?}"));
    assert_eq!(
        ast.exprs.get(orig).kind(),
        ExprKind::PackIndexingExpr,
        "{label}: pack_index_origin target is not PackIndexingExpr"
    );
    let written = ast
        .templates
        .pack_index_written
        .get(elem_expr)
        .copied()
        .unwrap_or_else(|| panic!("{label}: missing pack_index_written for {elem_expr:?}"));
    assert_eq!(
        eval_const_index(ast, written),
        Some(expected_idx),
        "{label}: pack_index_written {written:?} did not evaluate to {expected_idx}"
    );
}

fn find_decomp_var(ast: &Ast, func: DeclId) -> DeclId {
    let found: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| {
            let n = ast.decls.get(d);
            n.kind() == DeclKind::Var
                && n.ctx() == Some(func)
                && ast.decls.decomp_bindings(d).is_some()
        })
        .collect();
    assert_eq!(found.len(), 1, "expected exactly 1 decomposition var in {func:?}, got {found:?}");
    found[0]
}

/// Stable client identity `(local_index(binding_decomp(b)), pos)`.
fn sb_client_identity(ast: &Ast, b: DeclId) -> (u32, usize) {
    assert_eq!(ast.decls.get(b).kind(), DeclKind::Binding);
    assert_eq!(ast.local_index(b), None);
    let decomp = ast.decls.binding_decomp(b).expect("binding_decomp");
    let local_idx = ast.local_index(decomp).expect("decomp local_index");
    let list = ast.decls.decomp_bindings(decomp).expect("decomp_bindings");
    let pos = ast
        .lists
        .iter::<DeclId>(list)
        .position(|x| x == b)
        .expect("binding present in decomp_bindings");
    (local_idx, pos)
}

const SRC: &str = r"
namespace std {
template <class T> struct tuple_size;
template <unsigned long I, class T> struct tuple_element;
}

template <int N> struct Tup {
    int data[N > 0 ? N : 1];
    template <unsigned long I> int get() const { return data[I]; }
};
template <int N> struct std::tuple_size<Tup<N>> {
    static constexpr unsigned long value = N;
};
template <int N> struct std::tuple_size<const Tup<N>> {
    static constexpr unsigned long value = N;
};
template <unsigned long I, int N> struct std::tuple_element<I, Tup<N>> {
    using type = int;
};
template <unsigned long I, int N> struct std::tuple_element<I, const Tup<N>> {
    using type = const int;
};

struct M0 {};
struct M1 { int m0; };
struct M2 { int m0, m1; };
struct M3 { int m0, m1, m2; };
struct M5 { int m0, m1, m2, m3, m4; };

template <class... Ts> int sink(Ts... xs) { return (0 + ... + xs); }
int fold_sink(int x) { return x; }
int idx_first(int x) { return x; }
int idx_last(int x) { return x; }
int idx_dep(int x) { return x; }

// --- Pack alone: auto [...xs] = q; ---
template <class Q>
int sb_alone_empty(Q& q) {
    auto [...xs] = q;
    return sink(xs...) + fold_sink((0 + ... + xs)) + static_cast<int>(sizeof...(xs));
}

template <int I, class Q>
int sb_alone(Q& q) {
    auto [...xs] = q;
    int a = idx_first(xs...[0]);
    int b = idx_last(xs...[sizeof...(xs) - 1]);
    int c = idx_dep(xs...[I]);
    int d = sink(xs...);
    int e = fold_sink((0 + ... + xs));
    return a + b + c + d + e;
}

// --- Pack first: auto [...xs, after] = q; ---
template <class Q>
int sb_first_empty(Q& q) {
    auto [...xs, after] = q;
    return after + sink(xs...) + fold_sink((0 + ... + xs)) + static_cast<int>(sizeof...(xs));
}

template <int I, class Q>
int sb_first(Q& q) {
    auto [...xs, after] = q;
    int a = idx_first(xs...[0]);
    int b = idx_last(xs...[sizeof...(xs) - 1]);
    int c = idx_dep(xs...[I]);
    int d = sink(xs...);
    int e = fold_sink((0 + ... + xs));
    return after + a + b + c + d + e;
}

// --- Pack middle: auto [before, ...xs, after] = q; ---
template <class Q>
int sb_middle_empty(Q& q) {
    auto [before, ...xs, after] = q;
    return before + after + sink(xs...) + fold_sink((0 + ... + xs))
        + static_cast<int>(sizeof...(xs));
}

template <int I, class Q>
int sb_middle(Q& q) {
    auto [before, ...xs, after] = q;
    int a = idx_first(xs...[0]);
    int b = idx_last(xs...[sizeof...(xs) - 1]);
    int c = idx_dep(xs...[I]);
    int d = sink(xs...);
    int e = fold_sink((0 + ... + xs));
    return before + after + a + b + c + d + e;
}

// --- Pack last: auto [before, ...xs] = q; ---
template <class Q>
int sb_last_empty(Q& q) {
    auto [before, ...xs] = q;
    return before + sink(xs...) + fold_sink((0 + ... + xs)) + static_cast<int>(sizeof...(xs));
}

template <int I, class Q>
int sb_last(Q& q) {
    auto [before, ...xs] = q;
    int a = idx_first(xs...[0]);
    int b = idx_last(xs...[sizeof...(xs) - 1]);
    int c = idx_dep(xs...[I]);
    int d = sink(xs...);
    int e = fold_sink((0 + ... + xs));
    return before + a + b + c + d + e;
}

// --- Decomposition by reference: auto& [...xs] and const auto& [before, ...xs, after] ---
template <int I, class Q>
int sb_ref_alone(Q& q) {
    auto& [...xs] = q;
    int a = idx_first(xs...[0]);
    int b = idx_last(xs...[sizeof...(xs) - 1]);
    int c = idx_dep(xs...[I]);
    int d = sink(xs...);
    int e = fold_sink((0 + ... + xs));
    return a + b + c + d + e;
}

template <class Q>
int sb_cref_middle_empty(const Q& q) {
    const auto& [before, ...xs, after] = q;
    return before + after + sink(xs...) + fold_sink((0 + ... + xs))
        + static_cast<int>(sizeof...(xs));
}

template <int I, class Q>
int sb_cref_middle(const Q& q) {
    const auto& [before, ...xs, after] = q;
    int a = idx_first(xs...[0]);
    int b = idx_last(xs...[sizeof...(xs) - 1]);
    int c = idx_dep(xs...[I]);
    int d = sink(xs...);
    int e = fold_sink((0 + ... + xs));
    return before + after + a + b + c + d + e;
}

// --- Member functions of a class template ---
template <class Q>
struct MemberBox {
    int mem_alone(Q& q) {
        auto& [...xs] = q;
        int a = idx_first(xs...[0]);
        int b = idx_last(xs...[sizeof...(xs) - 1]);
        int d = sink(xs...);
        int e = fold_sink((0 + ... + xs));
        return a + b + d + e;
    }

    template <int I>
    int mem_middle(const Q& q) {
        const auto& [before, ...xs, after] = q;
        int a = idx_first(xs...[0]);
        int b = idx_last(xs...[sizeof...(xs) - 1]);
        int c = idx_dep(xs...[I]);
        int d = sink(xs...);
        int e = fold_sink((0 + ... + xs));
        return before + after + a + b + c + d + e;
    }
};

int run_all() {
    M0 m0{};
    M1 m1{1};
    M2 m2{1, 2};
    M3 m3{1, 2, 3};
    M5 m5{1, 2, 3, 4, 5};

    Tup<0> t0{{0}};
    Tup<1> t1{{1}};
    Tup<2> t2{{1, 2}};
    Tup<3> t3{{1, 2, 3}};
    Tup<5> t5{{1, 2, 3, 4, 5}};

    int a1[1] = {1};
    int a2[2] = {1, 2};
    int a3[3] = {1, 2, 3};
    int a5[5] = {1, 2, 3, 4, 5};

    int r = 0;

    // Pack alone (0, 1, 3 elements)
    r += sb_alone_empty(m0);
    r += sb_alone_empty(t0);
    r += sb_alone<0>(m1);
    r += sb_alone<1>(m3);
    r += sb_alone<0>(t1);
    r += sb_alone<1>(t3);
    r += sb_alone<0>(a1);
    r += sb_alone<1>(a3);

    // Pack first (0, 1, 2 elements)
    r += sb_first_empty(m1);
    r += sb_first_empty(t1);
    r += sb_first_empty(a1);
    r += sb_first<0>(m2);
    r += sb_first<1>(m3);
    r += sb_first<0>(t2);
    r += sb_first<1>(t3);
    r += sb_first<0>(a2);
    r += sb_first<1>(a3);

    // Pack middle (0, 1, 3 elements)
    r += sb_middle_empty(m2);
    r += sb_middle_empty(t2);
    r += sb_middle_empty(a2);
    r += sb_middle<0>(m3);
    r += sb_middle<1>(m5);
    r += sb_middle<0>(t3);
    r += sb_middle<1>(t5);
    r += sb_middle<0>(a3);
    r += sb_middle<1>(a5);

    // Pack last (0, 1, 2 elements)
    r += sb_last_empty(m1);
    r += sb_last_empty(t1);
    r += sb_last_empty(a1);
    r += sb_last<0>(m2);
    r += sb_last<1>(m3);
    r += sb_last<0>(t2);
    r += sb_last<1>(t3);
    r += sb_last<0>(a2);
    r += sb_last<1>(a3);

    // Reference decompositions
    r += sb_ref_alone<0>(m1);
    r += sb_ref_alone<1>(m3);
    r += sb_ref_alone<0>(t1);
    r += sb_ref_alone<1>(t3);
    r += sb_ref_alone<0>(a1);
    r += sb_ref_alone<1>(a3);
    r += sb_cref_middle_empty(m2);
    r += sb_cref_middle_empty(t2);
    r += sb_cref_middle_empty(a2);
    r += sb_cref_middle<0>(m3);
    r += sb_cref_middle<1>(m5);
    r += sb_cref_middle<0>(t3);
    r += sb_cref_middle<1>(t5);
    r += sb_cref_middle<0>(a3);
    r += sb_cref_middle<1>(a5);

    // Class-template member functions (member-wise, tuple-like, array)
    MemberBox<M3> bm3;
    MemberBox<Tup<3>> bt3;
    MemberBox<int[3]> ba3;
    r += bm3.mem_alone(m3);
    r += bt3.mem_alone(t3);
    r += ba3.mem_alone(a3);
    MemberBox<M5> bm5;
    MemberBox<Tup<5>> bt5;
    MemberBox<int[5]> ba5;
    r += bm5.mem_middle<1>(m5);
    r += bt5.mem_middle<1>(t5);
    r += ba5.mem_middle<1>(a5);

    return r;
}
";

#[derive(Copy, Clone)]
struct FnSpecExpectation {
    name: &'static str,
    prefix: usize,
    suffix: usize,
    expected_specs: usize,
    has_index: bool,
    has_dep_index: bool,
    /// Expected pack element counts across the instantiations of this function
    /// (sorted, for non-vacuous verification of every single shape).
    expected_pack_lens: &'static [usize],
}

const EXPECTATIONS: &[FnSpecExpectation] = &[
    FnSpecExpectation {
        name: "sb_alone_empty",
        prefix: 0,
        suffix: 0,
        expected_specs: 2,
        has_index: false,
        has_dep_index: false,
        expected_pack_lens: &[0, 0],
    },
    FnSpecExpectation {
        name: "sb_alone",
        prefix: 0,
        suffix: 0,
        expected_specs: 6,
        has_index: true,
        has_dep_index: true,
        expected_pack_lens: &[1, 1, 1, 3, 3, 3],
    },
    FnSpecExpectation {
        name: "sb_first_empty",
        prefix: 0,
        suffix: 1,
        expected_specs: 3,
        has_index: false,
        has_dep_index: false,
        expected_pack_lens: &[0, 0, 0],
    },
    FnSpecExpectation {
        name: "sb_first",
        prefix: 0,
        suffix: 1,
        expected_specs: 6,
        has_index: true,
        has_dep_index: true,
        expected_pack_lens: &[1, 1, 1, 2, 2, 2],
    },
    FnSpecExpectation {
        name: "sb_middle_empty",
        prefix: 1,
        suffix: 1,
        expected_specs: 3,
        has_index: false,
        has_dep_index: false,
        expected_pack_lens: &[0, 0, 0],
    },
    FnSpecExpectation {
        name: "sb_middle",
        prefix: 1,
        suffix: 1,
        expected_specs: 6,
        has_index: true,
        has_dep_index: true,
        expected_pack_lens: &[1, 1, 1, 3, 3, 3],
    },
    FnSpecExpectation {
        name: "sb_last_empty",
        prefix: 1,
        suffix: 0,
        expected_specs: 3,
        has_index: false,
        has_dep_index: false,
        expected_pack_lens: &[0, 0, 0],
    },
    FnSpecExpectation {
        name: "sb_last",
        prefix: 1,
        suffix: 0,
        expected_specs: 6,
        has_index: true,
        has_dep_index: true,
        expected_pack_lens: &[1, 1, 1, 2, 2, 2],
    },
    FnSpecExpectation {
        name: "sb_ref_alone",
        prefix: 0,
        suffix: 0,
        expected_specs: 6,
        has_index: true,
        has_dep_index: true,
        expected_pack_lens: &[1, 1, 1, 3, 3, 3],
    },
    FnSpecExpectation {
        name: "sb_cref_middle_empty",
        prefix: 1,
        suffix: 1,
        expected_specs: 3,
        has_index: false,
        has_dep_index: false,
        expected_pack_lens: &[0, 0, 0],
    },
    FnSpecExpectation {
        name: "sb_cref_middle",
        prefix: 1,
        suffix: 1,
        expected_specs: 6,
        has_index: true,
        has_dep_index: true,
        expected_pack_lens: &[1, 1, 1, 3, 3, 3],
    },
    FnSpecExpectation {
        name: "mem_alone",
        prefix: 0,
        suffix: 0,
        expected_specs: 3,
        has_index: true,
        has_dep_index: false,
        expected_pack_lens: &[3, 3, 3],
    },
    FnSpecExpectation {
        name: "mem_middle",
        prefix: 1,
        suffix: 1,
        expected_specs: 3,
        has_index: true,
        has_dep_index: true,
        expected_pack_lens: &[3, 3, 3],
    },
];

#[derive(Debug, PartialEq, Eq)]
struct BodySummary {
    fn_name: String,
    decomp_local_idx: u32,
    bindings: Vec<(String, bool, (u32, usize))>,
    indexed_first: Option<(u32, usize)>,
    indexed_last: Option<(u32, usize)>,
    indexed_dep: Option<(u32, usize)>,
    call_ids: Vec<(u32, usize)>,
    fold_ids: Vec<(u32, usize)>,
}

#[allow(clippy::too_many_lines, reason = "full per-body assertions for structured-binding packs")]
fn verify_all_bodies(ast: &Ast, tag: &str) -> Vec<BodySummary> {
    let mut summaries = Vec::new();
    for &exp in EXPECTATIONS {
        let specs = find_fn_specs(ast, exp.name);
        assert_eq!(
            specs.len(),
            exp.expected_specs,
            "{tag}: expected {} instantiated bodies for `{}`, found {}",
            exp.expected_specs,
            exp.name,
            specs.len()
        );
        let mut observed_pack_lens = Vec::with_capacity(specs.len());
        for sp in specs {
            let body = ast.decls.function(sp).unwrap().body.unwrap();
            let v = find_decomp_var(ast, sp);
            let decomp_local_idx = ast.local_index(v).expect("decomp local_index");
            let list = ast.decls.decomp_bindings(v).expect("decomp_bindings");
            let flat: Vec<DeclId> = ast.lists.iter::<DeclId>(list).collect();

            assert!(
                flat.len() >= exp.prefix + exp.suffix,
                "{tag} {}: decomp_bindings len {} < prefix+suffix {}",
                exp.name,
                flat.len(),
                exp.prefix + exp.suffix
            );
            let pack_len = flat.len() - exp.prefix - exp.suffix;
            observed_pack_lens.push(pack_len);

            // (a) Flat order, exact IMPLICIT partition, and binding_decomp == v.
            let mut binding_rows = Vec::with_capacity(flat.len());
            let mut elem_identities = Vec::with_capacity(pack_len);
            let mut implicit_count = 0usize;
            for (pos, &b) in flat.iter().enumerate() {
                assert_eq!(ast.decls.get(b).kind(), DeclKind::Binding, "{tag} {}", exp.name);
                assert_eq!(
                    ast.decls.binding_decomp(b),
                    Some(v),
                    "{tag} {}: binding_decomp mismatch at pos {pos}",
                    exp.name
                );
                let implicit = ast.decls.get(b).flags().contains(DeclFlags::IMPLICIT);
                let is_elem = pos >= exp.prefix && pos < exp.prefix + pack_len;
                assert_eq!(
                    implicit, is_elem,
                    "{tag} {}: pos={pos} IMPLICIT={implicit}, expected {is_elem}",
                    exp.name
                );
                if implicit {
                    implicit_count += 1;
                }
                let name = decl_name(ast, b);
                if pos < exp.prefix {
                    assert_eq!(name, "before", "{tag} {}", exp.name);
                } else if pos >= exp.prefix + pack_len {
                    assert_eq!(name, "after", "{tag} {}", exp.name);
                } else {
                    assert_eq!(name, "xs", "{tag} {}", exp.name);
                }
                let cid = sb_client_identity(ast, b);
                assert_eq!(cid, (decomp_local_idx, pos));
                if is_elem {
                    elem_identities.push(cid);
                }
                binding_rows.push((name, implicit, cid));
            }
            assert_eq!(implicit_count, pack_len, "{tag} {}: IMPLICIT count", exp.name);

            // (d) Client identity distinct per element.
            let unique: HashSet<_> = elem_identities.iter().copied().collect();
            assert_eq!(
                unique.len(),
                pack_len,
                "{tag} {}: duplicate client identities among elements",
                exp.name
            );

            let pack_elems: Vec<DeclId> = flat[exp.prefix..exp.prefix + pack_len].to_vec();
            let exprs = body_exprs(ast, body);

            // (c) Call-argument expansion `sink(xs...)` and fold `(0 + ... + xs)`.
            let call_args = call_args_of(ast, &exprs, "sink");
            assert_eq!(call_args.len(), pack_len, "{tag} {}: sink(xs...) arg count", exp.name);
            let call_decls: Vec<DeclId> = call_args
                .iter()
                .map(|&a| {
                    let a = strip_implicit(ast, a);
                    assert_eq!(
                        ast.exprs.get(a).kind(),
                        ExprKind::DeclRefExpr,
                        "{tag} {}",
                        exp.name
                    );
                    ast.exprs.decl(a)
                })
                .collect();
            assert_eq!(call_decls, pack_elems, "{tag} {}: sink(xs...) decls", exp.name);

            let fold_arg = call_args_of(ast, &exprs, "fold_sink")[0];
            let fold_decls: Vec<DeclId> = decl_refs_in_expr(ast, fold_arg, "xs")
                .into_iter()
                .map(|e| ast.exprs.decl(e))
                .collect();
            assert_eq!(fold_decls.len(), pack_len, "{tag} {}: fold ref count", exp.name);
            assert_eq!(fold_decls, pack_elems, "{tag} {}: fold decls", exp.name);

            // (b) Pack-indexing expressions `xs...[0]`, `xs...[last]`, and `xs...[I]`.
            let (indexed_first, indexed_last, indexed_dep) = if exp.has_index {
                assert!(pack_len >= 1, "{tag} {}: expected non-empty pack", exp.name);
                let e_first = strip_implicit(ast, call_args_of(ast, &exprs, "idx_first")[0]);
                let e_last = strip_implicit(ast, call_args_of(ast, &exprs, "idx_last")[0]);
                assert_eq!(ast.exprs.get(e_first).kind(), ExprKind::DeclRefExpr);
                assert_eq!(ast.exprs.get(e_last).kind(), ExprKind::DeclRefExpr);
                assert_eq!(
                    ast.exprs.decl(e_first),
                    pack_elems[0],
                    "{tag} {}: xs...[0] must name pos {}",
                    exp.name,
                    exp.prefix
                );
                assert_eq!(
                    ast.exprs.decl(e_last),
                    pack_elems[pack_len - 1],
                    "{tag} {}: xs...[last] must name pos {}",
                    exp.name,
                    exp.prefix + pack_len - 1
                );
                assert_pack_index_tables(ast, e_first, 0, &format!("{tag} {} first", exp.name));
                assert_pack_index_tables(
                    ast,
                    e_last,
                    (pack_len - 1) as u64,
                    &format!("{tag} {} last", exp.name),
                );
                let dep_id = if exp.has_dep_index {
                    let dep_i = usize::from(pack_len >= 2);
                    let e_dep = strip_implicit(ast, call_args_of(ast, &exprs, "idx_dep")[0]);
                    assert_eq!(ast.exprs.get(e_dep).kind(), ExprKind::DeclRefExpr);
                    assert_eq!(
                        ast.exprs.decl(e_dep),
                        pack_elems[dep_i],
                        "{tag} {}: xs...[I] must name pos {}",
                        exp.name,
                        exp.prefix + dep_i
                    );
                    assert_pack_index_tables(
                        ast,
                        e_dep,
                        dep_i as u64,
                        &format!("{tag} {} dep", exp.name),
                    );
                    Some(sb_client_identity(ast, ast.exprs.decl(e_dep)))
                } else {
                    None
                };
                (
                    Some(sb_client_identity(ast, ast.exprs.decl(e_first))),
                    Some(sb_client_identity(ast, ast.exprs.decl(e_last))),
                    dep_id,
                )
            } else {
                assert_eq!(pack_len, 0, "{tag} {}: expected empty pack", exp.name);
                (None, None, None)
            };

            summaries.push(BodySummary {
                fn_name: exp.name.to_owned(),
                decomp_local_idx,
                bindings: binding_rows,
                indexed_first,
                indexed_last,
                indexed_dep,
                call_ids: call_decls.into_iter().map(|d| sb_client_identity(ast, d)).collect(),
                fold_ids: fold_decls.into_iter().map(|d| sb_client_identity(ast, d)).collect(),
            });
        }
        observed_pack_lens.sort_unstable();
        assert_eq!(
            observed_pack_lens, exp.expected_pack_lens,
            "{tag} {}: unexpected pack lengths across specializations",
            exp.name
        );
    }
    let total_expected: usize = EXPECTATIONS.iter().map(|e| e.expected_specs).sum();
    assert_eq!(summaries.len(), total_expected, "{tag}: total instantiated bodies");
    summaries
}

#[test]
fn structured_binding_pack_identity_across_configs() {
    let mut baseline: Option<Vec<BodySummary>> = None;
    for (name, opts) in configs() {
        let ast = parse_src(SRC, &opts);
        let got = verify_all_bodies(&ast, name);
        if let Some(ref base) = baseline {
            assert_eq!(
                &got, base,
                "{name}: structured-binding pack identities differ from default configuration"
            );
        } else {
            baseline = Some(got);
        }
    }
}
