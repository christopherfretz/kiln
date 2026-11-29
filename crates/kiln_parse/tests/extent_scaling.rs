//! Scaling of written expression extents on deep chains (spec/ast.md §21,
//! WP-3770): querying the written extent of every expression in a deep
//! left-recursive, right-recursive, or nested chain costs O(N) in total, not
//! O(N^2).
//!
//! Like `parse_scaling.rs` and `chain_scaling.rs`, the tests count work
//! (`kiln_ast::expr::walk_steps`), not wall time, so a loaded host cannot make
//! them flaky. Each shape is queried across every expression at N and 4N; an
//! O(N^2) spine walk grows the step count ~16x, while a memoised O(N) walk
//! grows ~4x (within [`MAX_RATIO`]).

use std::fmt::Write as _;
use std::sync::Arc;

use kiln_ast::dump::written_exprs;
use kiln_ast::expr_extent::WrittenExtents;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::LexOptions;
use kiln_parse::{ExprExtents, ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// 4x the chain may cost at most this many times the extent walk steps.
const MAX_RATIO: f64 = 4.6;

/// Compiles `src` and measures the walk steps taken to query the written
/// extent of every expression in `ast` (first in dump pre-order, then in
/// reverse order on a fresh view, plus `ExprExtents::dump`).
struct Measured {
    /// Walk steps for `WrittenExtents::new` + all-nodes pre-order `get`.
    preorder_steps: u64,
    /// Walk steps for a fresh `WrittenExtents::new` + all-nodes reverse-order `get`.
    reverse_steps: u64,
    /// Walk steps for `ExprExtents::new` + `dump`.
    dump_steps: u64,
    /// Number of expressions queried.
    exprs: usize,
}

fn measure(what: &str, src: String, opts: ParseOptions) -> Measured {
    let what = what.to_owned();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let sm = SourceManager::new();
            let file = sm.add_virtual("t.cpp", src).expect("location space");
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let dopts = DiagOptions { clang_compat: opts.clang_compat, ..DiagOptions::default() };
            let engine = DiagEngine::new(&sm, &dopts, sink.clone());
            let ast =
                parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
            let diags = sink.take();
            assert!(diags.is_empty(), "{what}: unexpected diagnostics: {:?}", diags[0].message);

            let exprs = written_exprs(&ast);
            assert!(!exprs.is_empty(), "{what}: expected written expressions");

            // Pre-order (root-first, matching `-fkiln-dump-expr-extents`).
            let before = kiln_ast::expr::walk_steps().unwrap_or(0);
            let view = WrittenExtents::new(&ast);
            let pre_results: Vec<_> = exprs.iter().map(|&e| view.get(e)).collect();
            let preorder_steps = kiln_ast::expr::walk_steps().unwrap_or(0) - before;

            // Reverse order (leaf-first) on a fresh view must agree identically.
            let before = kiln_ast::expr::walk_steps().unwrap_or(0);
            let rev_view = WrittenExtents::new(&ast);
            let mut rev_results: Vec<_> = exprs.iter().rev().map(|&e| rev_view.get(e)).collect();
            rev_results.reverse();
            let reverse_steps = kiln_ast::expr::walk_steps().unwrap_or(0) - before;
            assert_eq!(
                pre_results, rev_results,
                "{what}: pre-order and reverse-order memoized extents diverged"
            );

            // Spot-check single-node query on a fresh view against the all-nodes pass.
            let single = WrittenExtents::new(&ast);
            for &idx in &[0, exprs.len() / 2, exprs.len() - 1] {
                assert_eq!(
                    single.get(exprs[idx]),
                    pre_results[idx],
                    "{what}: single-node query diverged at index {idx}"
                );
            }

            // Full client dump (`-fkiln-dump-expr-extents`).
            let before = kiln_ast::expr::walk_steps().unwrap_or(0);
            let client = ExprExtents::new(&ast, &sm, &interner, LexOptions::new(opts.std));
            let dumped = client.dump();
            let dump_steps = kiln_ast::expr::walk_steps().unwrap_or(0) - before;
            assert!(!dumped.is_empty(), "{what}: empty dump");

            Measured { preorder_steps, reverse_steps, dump_steps, exprs: exprs.len() }
        })
        .expect("spawn")
        .join()
        .expect("measure thread")
}

#[allow(clippy::cast_precision_loss, reason = "a ratio of counts")]
fn ratio(small: u64, large: u64) -> f64 {
    large as f64 / small.max(1) as f64
}

#[track_caller]
fn assert_linear(what: &str, n: usize, generate: impl Fn(usize) -> String) {
    let opts = ParseOptions::default();
    let small = measure(what, generate(n), opts.clone());
    let large = measure(what, generate(4 * n), opts);
    if kiln_ast::expr::walk_steps().is_none() {
        return; // release builds do not count walk steps
    }
    for (phase, s, l) in [
        ("pre-order", small.preorder_steps, large.preorder_steps),
        ("reverse", small.reverse_steps, large.reverse_steps),
        ("dump", small.dump_steps, large.dump_steps),
    ] {
        let r = ratio(s, l);
        eprintln!(
            "{what} [{phase}]: N={n} ({} exprs) -> {s} steps; 4N={} ({} exprs) -> {l} steps ({r:.2}x)",
            small.exprs,
            4 * n,
            large.exprs
        );
        assert!(
            r <= MAX_RATIO,
            "{what} [{phase}]: {s} steps at N = {n}, {l} at 4N = {}: {r:.2}x (limit {MAX_RATIO}x)",
            4 * n
        );
    }
}

/// Left-deep `+` chain (`x + x + ...`): stresses `written_first`.
#[test]
fn left_deep_add_chain() {
    assert_linear("left-deep +", 400, |n| {
        let mut s = String::from("int f(int x) { return x");
        for _ in 1..n {
            s.push_str(" + x");
        }
        s.push_str("; }\n");
        s
    });
}

/// Right-deep `=` chain (`a = a = ...`): stresses `written_last`.
#[test]
fn right_deep_assign_chain() {
    assert_linear("right-deep =", 400, |n| {
        let mut s = String::from("void f(int a) { ");
        for _ in 0..n {
            s.push_str("a = ");
        }
        s.push_str("0; }\n");
        s
    });
}

/// Right-deep `?:` chain (`c ? x : c ? x : ...`) and nested middle `?:`
/// chain (`c ? (c ? x : y) : z`): stresses `ConditionalOperator` spines.
#[test]
fn nested_conditional_chains() {
    assert_linear("right-deep ?:", 300, |n| {
        let mut s = String::from("int f(bool c, int x) { return ");
        for _ in 0..n {
            s.push_str("c ? x : ");
        }
        s.push_str("x; }\n");
        s
    });
    assert_linear("nested middle ?:", 200, |n| {
        let mut s = String::from("int f(bool c, int x, int y, int z) { return ");
        for _ in 0..n {
            s.push_str("c ? (");
        }
        s.push('x');
        for _ in 0..n {
            s.push_str(") : z");
        }
        s.push_str("; }\n");
        s
    });
}

/// Nested calls (`f(f(f(...)))`, `g(1, g(1, ...))`) and left-deep call
/// chains (`h(0)(0)...`, `s.m().m()...`, and C++23 explicit-object
/// `MEMBER_SYNTAX` `e.m().m()...`).
#[test]
fn call_chains() {
    assert_linear("nested f(f(...))", 250, |n| {
        let mut s = String::from("int f(int x); int t(int x) { return ");
        for _ in 0..n {
            s.push_str("f(");
        }
        s.push('x');
        for _ in 0..n {
            s.push(')');
        }
        s.push_str("; }\n");
        s
    });
    assert_linear("last-arg g(1, g(1, ...))", 250, |n| {
        let mut s = String::from("int g(int a, int b); int t(int x) { return ");
        for _ in 0..n {
            s.push_str("g(1, ");
        }
        s.push('x');
        for _ in 0..n {
            s.push(')');
        }
        s.push_str("; }\n");
        s
    });
    assert_linear("chained member calls s.m().m()", 300, |n| {
        format!("struct S {{ S& m(); }}; void t(S s) {{ s{}; }}\n", ".m()".repeat(n))
    });
    assert_linear("explicit-object member calls", 300, |n| {
        format!("struct S {{ S& m(this S& self); }}; void t(S s) {{ s{}; }}\n", ".m()".repeat(n))
    });
}

/// Overloaded binary and assignment operator chains (`CXXOperatorCallExpr`)
/// and nested brace-elided aggregate initialization (`elided_list_first` /
/// `elided_list_last`).
#[test]
fn operator_and_elided_list_chains() {
    assert_linear("overloaded left-deep +", 300, |n| {
        let mut s = String::from("struct S { S operator+(const S&) const; }; S t(S x) { return x");
        for _ in 1..n {
            s.push_str(" + x");
        }
        s.push_str("; }\n");
        s
    });
    assert_linear("overloaded right-deep =", 300, |n| {
        let mut s = String::from("struct S { S& operator=(const S&); }; void t(S a, S b) { ");
        for _ in 0..n {
            s.push_str("a = ");
        }
        s.push_str("b; }\n");
        s
    });
    assert_linear("nested elided init lists", 100, |n| {
        let mut s = String::from("struct A0 { int x; };\n");
        for k in 1..=n {
            let _ = writeln!(s, "struct A{k} {{ A{} a; }};", k - 1);
        }
        let _ = writeln!(s, "A{n} v = {{1}};");
        s
    });
}

/// On chains longer than a lowered `MAX_STEPS` cutoff, pre-order and
/// reverse-order extent passes produce identical `Option<(Loc, Loc)>` results
/// for every node (a cutoff on an outer node never poisons closer nodes along
/// its path, and reverse-order memo hits enforce the same step budget;
/// WP-3770).
#[test]
fn cutoff_preorder_matches_reverse_order() {
    let check = |label: &str, src: String, limit: u32| {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let opts = ParseOptions::default();
        let dopts = DiagOptions { clang_compat: opts.clang_compat, ..DiagOptions::default() };
        let engine = DiagEngine::new(&sm, &dopts, sink.clone());
        let ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
        let diags = sink.take();
        assert!(diags.is_empty(), "{label}: unexpected diagnostics: {:?}", diags[0].message);

        let nodes = written_exprs(&ast);
        let pre_view = WrittenExtents::new(&ast).with_max_steps(limit);
        let pre: Vec<_> = nodes.iter().map(|&e| pre_view.get(e)).collect();

        let rev_view = WrittenExtents::new(&ast).with_max_steps(limit);
        let mut rev = vec![None; nodes.len()];
        for (i, &e) in nodes.iter().enumerate().rev() {
            rev[i] = rev_view.get(e);
        }

        // Also match fresh single-node (unmemoised) queries at the same limit.
        let single: Vec<_> =
            nodes.iter().map(|&e| WrittenExtents::new(&ast).with_max_steps(limit).get(e)).collect();

        assert_eq!(pre, rev, "{label}: pre-order and reverse-order disagreed at limit={limit}");
        assert_eq!(pre, single, "{label}: memoised pass disagreed with fresh single-node queries");
        assert!(pre.iter().any(Option::is_some), "{label}: expected Some within budget");
        assert!(pre.iter().any(Option::is_none), "{label}: expected None beyond budget");
    };

    // Left-deep `+` chain (depth 30 > limit 12 > MEMO_SHALLOW 8), with
    // implicit lvalue-to-rvalue casts interleaving the operand spine.
    let mut add = String::from("int f(int x) { return x");
    for _ in 0..30 {
        add.push_str(" + x");
    }
    add.push_str("; }\n");
    check("left-deep +", add, 12);

    // Right-deep `=` chain (depth 30 > limit 12 > MEMO_SHALLOW 8).
    let mut assign = String::from("void f(int a) { ");
    for _ in 0..30 {
        assign.push_str("a = ");
    }
    assign.push_str("0; }\n");
    check("right-deep =", assign, 12);
}
