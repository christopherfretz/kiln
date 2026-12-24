//! Scaling of the parse of long runs and deep nests, as tooling clients
//! that parse large real code with kiln as a library meet them (WP-2478):
//! a run of labels ([stmt.label]) and of case labels ([stmt.switch]), a
//! deep member-call chain ([expr.ref]), an `else if` chain
//! ([stmt.if]), nested classes ([class.mem]), a chain of functions each
//! returning a closure of the previous one ([expr.prim.lambda]), and a
//! nested designated initializer list in a template ([dcl.init.aggr],
//! [temp.inst]). Each costs O(N), as in clang.
//!
//! The tests count work, not time, so a loaded host cannot make them
//! flaky: [`kiln_ast::expr::walk_steps`] (expression walks) plus
//! [`kiln_ast::expr::search_steps`] (label and case-value searches, the
//! scopes the unqualified-lookup walk visits, the lookup-stamp
//! fingerprints, rebuilds of the scope stack's walk index, the odr-use
//! marks of a default member initializer), and for the designated lists
//! the number of expression nodes. Each shape is
//! compiled at N and 4N, once; work repeated per element of the run
//! grows the count about 16x, a linear front end about 4x. The bound,
//! [`MAX_RATIO`], is the one of the bench scaling sweeps (spec/bench.md
//! "Scaling sweeps"). The counters are debug-build only; the node count
//! is checked in every build.

use std::fmt::Write as _;
use std::sync::Arc;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// 4x the run may cost at most this many times the work.
const MAX_RATIO: f64 = 4.6;

/// What one compile cost.
struct Cost {
    /// Walk steps plus search steps (0 in a release build).
    steps: u64,
    /// Expression nodes in the AST.
    exprs: usize,
}

fn counted() -> u64 {
    kiln_ast::expr::walk_steps().unwrap_or(0) + kiln_ast::expr::search_steps().unwrap_or(0)
}

/// Compiles `src` with `opts` on a thread with the driver's stack (the
/// parser recurses per nesting level); its cost, after asserting it
/// compiled without a diagnostic.
fn cost(what: &str, src: String, opts: ParseOptions) -> Cost {
    let what = what.to_owned();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let before = counted();
            let sm = SourceManager::new();
            let file = sm.add_virtual("t.cpp", src).expect("location space");
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let dopts = DiagOptions { clang_compat: opts.clang_compat, ..DiagOptions::default() };
            let engine = DiagEngine::new(&sm, &dopts, sink.clone());
            let ast =
                parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
            let steps = counted() - before;
            let diags = sink.take();
            assert!(diags.is_empty(), "{what}: unexpected diagnostics: {:?}", diags[0].message);
            Cost { steps, exprs: ast.exprs.len() }
        })
        .expect("spawn")
        .join()
        .expect("parse thread")
}

/// The ratio of two counts.
#[allow(clippy::cast_precision_loss, reason = "a ratio of counts")]
fn ratio(small: u64, large: u64) -> f64 {
    large as f64 / small.max(1) as f64
}

/// Asserts that `generate(4 * n)` costs at most [`MAX_RATIO`] times
/// `generate(n)`, as clang 19 and as clang 22: in counted steps (debug
/// builds) and, when `nodes`, in expression nodes.
#[track_caller]
fn assert_linear(what: &str, n: usize, nodes: bool, generate: impl Fn(usize) -> String) {
    for compat in [19, 22] {
        let opts = ParseOptions { clang_compat: compat, ..ParseOptions::default() };
        let small = cost(what, generate(n), opts.clone());
        let large = cost(what, generate(4 * n), opts);
        if kiln_ast::expr::walk_steps().is_some() {
            let r = ratio(small.steps, large.steps);
            eprintln!("{what} (clang {compat}): {} -> {} steps, {r:.2}x", small.steps, large.steps);
            assert!(
                r <= MAX_RATIO,
                "{what} (clang {compat}): {} steps at N = {n}, {} at 4N: {r:.2}x (limit {MAX_RATIO}x)",
                small.steps,
                large.steps
            );
        }
        if nodes {
            let r = ratio(small.exprs as u64, large.exprs as u64);
            eprintln!("{what} (clang {compat}): {} -> {} nodes, {r:.2}x", small.exprs, large.exprs);
            assert!(
                r <= MAX_RATIO,
                "{what} (clang {compat}): {} expression nodes at N = {n}, {} at 4N: {r:.2}x \
                 (limit {MAX_RATIO}x)",
                small.exprs,
                large.exprs
            );
        }
    }
}

/// [namespace.udir], [basic.lookup.unqual]: each directive names a
/// namespace declared in the translation unit. In the dense case, twice
/// as many namespaces write four times as many directives.
#[test]
fn namespace_directive_names() {
    assert_linear("unqualified namespace directives", 16, false, |n| {
        let mut src = String::new();
        for i in 0..n {
            let _ = writeln!(src, "namespace N{i} {{}}");
        }
        for i in 0..n {
            let _ = writeln!(src, "using namespace N{i};");
        }
        src
    });
    assert_linear("dense namespace directives", 64, false, |count| {
        let n = count.isqrt();
        let mut src = String::new();
        for i in 0..n {
            let _ = writeln!(src, "namespace N{i} {{}}");
        }
        for i in 0..n {
            let _ = writeln!(src, "namespace N{i} {{");
            for j in 0..n {
                if i != j {
                    let _ = writeln!(src, "using namespace N{j};");
                }
            }
            src.push_str("}\n");
        }
        src
    });
}

/// [stmt.label], [stmt.goto]: a run of N labels, each the target of a
/// `goto` (a label search per label and per `goto`).
#[test]
fn label_run() {
    assert_linear("labels", 500, false, |n| {
        let mut s = String::from("void f(int i) {\n");
        for k in 0..n {
            let _ = writeln!(s, "l{k}: if (i == {k}) goto l{};", (k + 1) % n);
        }
        s.push_str("}\n");
        s
    });
}

/// [stmt.switch]: a switch of N case labels (a duplicate check per
/// case), and of N case ranges (the GNU extension).
#[test]
fn case_run() {
    assert_linear("cases", 500, false, |n| {
        let mut s = String::from("int f(int x) {\n  switch (x) {\n");
        for k in 0..n {
            let _ = writeln!(s, "  case {k}: return {k};");
        }
        s.push_str("  }\n  return -1;\n}\n");
        s
    });
    assert_linear("case ranges", 500, false, |n| {
        let mut s = String::from("int f(int x) {\n  switch (x) {\n");
        for k in 0..n {
            let _ = writeln!(s, "  case {} ... {}: return {k};", 4 * k, 4 * k + 2);
        }
        s.push_str("  }\n  return -1;\n}\n");
        s
    });
}

/// [expr.ref], [expr.call]: `a.f().f()...` (the chain tests are
/// `chain_scaling.rs`; this one counts the searches too).
#[test]
fn member_call_chain() {
    assert_linear("a.f()", 400, false, |n| {
        format!("struct A {{ A& f(); }};\nvoid g(A a) {{ a{}; }}\n", ".f()".repeat(n))
    });
}

/// [stmt.if]: an `else if` chain of N branches, each a scope one deeper
/// (every name lookup in it used to walk, and every lookahead memo
/// fingerprint used to hash, all N enclosing scopes).
#[test]
fn else_if_chain() {
    assert_linear("else if", 200, false, |n| {
        let mut s = String::from("int f(int x) {\n  if (x == 0) return 0;\n");
        for k in 1..n {
            let _ = writeln!(s, "  else if (x == {k}) return {k};");
        }
        s.push_str("  return -1;\n}\n");
        s
    });
}

/// [class.mem], [class.nest]: N nested classes, the innermost with a
/// member (the class-head name of each was looked up through every
/// enclosing class, and each class scope rescanned the scopes below it).
#[test]
fn nested_classes() {
    assert_linear("nested classes", 100, false, |n| {
        let mut s = String::new();
        for k in 0..n {
            let _ = writeln!(s, "struct C{k} {{");
        }
        s.push_str("int x;\n");
        s.push_str(&"};".repeat(n));
        s.push('\n');
        s
    });
}

/// [expr.prim.lambda], [dcl.spec.auto]: N functions, each returning a
/// closure that calls the previous one.
#[test]
fn closure_chain() {
    assert_linear("closures", 100, false, |n| {
        let mut s = String::from("auto f0() { return [] { return 0; }; }\n");
        for k in 1..n {
            let _ = writeln!(s, "auto f{k}() {{ return [] {{ return f{}(); }}; }}", k - 1);
        }
        s
    });
}

/// [dcl.init.aggr]/3, [temp.inst]: a designated initializer list nested
/// N deep in a class template, instantiated: one written form per
/// written list, N + 1 in all, not (N + 1)(N + 2)/2 (each level's
/// written form rebuilt every inner one).
#[test]
fn nested_designated_lists() {
    assert_linear("nested designated lists", 40, true, |n| {
        let mut s = String::from("struct N0 { int x; };\n");
        for k in 1..=n {
            let _ = writeln!(s, "struct N{k} {{ N{} a; }};", k - 1);
        }
        let mut init = String::from("{.x = 1}");
        for _ in 0..n {
            init = format!("{{.a = {init}}}");
        }
        let _ = writeln!(s, "template <class T> struct A {{ static inline N{n} w = {init}; }};");
        let _ = writeln!(s, "int use = A<int>::w{}.x;", ".a".repeat(n));
        s
    });
}

/// Asserts linear scaling with `written_refs` recording enabled (WP-3706).
#[track_caller]
fn assert_linear_written_refs(what: &str, n: usize, generate: impl Fn(usize) -> String) {
    let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
    let small = cost(what, generate(n), opts.clone());
    let large = cost(what, generate(4 * n), opts);
    if kiln_ast::expr::walk_steps().is_some() {
        let r = ratio(small.steps, large.steps);
        eprintln!("{what} (written_refs): {} -> {} steps, {r:.2}x", small.steps, large.steps);
        assert!(
            r <= MAX_RATIO,
            "{what} (written_refs): {} steps at N = {n}, {} at 4N: {r:.2}x (limit {MAX_RATIO}x)",
            small.steps,
            large.steps
        );
    }
}

/// WP-3706: many `enable_if_t<...> = 0` template deductions and SFINAE
/// rollbacks with `written_refs` enabled must scale linearly (incremental
/// `token_less_pattern` refcounts, never rebuilding the full pattern set per
/// `rekey_token_less_since` or `drop_token_less_matching`).
#[test]
fn token_less_deduction_rekey_scaling() {
    assert_linear_written_refs("token_less deduction rekey", 80, |n| {
        let mut s = String::from(
            "template <bool B, class T = int> struct enable_if {};\n\
             template <class T> struct enable_if<true, T> { using type = T; };\n\
             template <bool B, class T = int> using enable_if_t = typename enable_if<B, T>::type;\n\
             template <class T, class = decltype(T{}.x + 1L), enable_if_t<(sizeof(T) == 0), int> = 0>\n\
             int pick(T) { return 0; }\n\
             template <class T, class = decltype(T{}.x + 1L), enable_if_t<(sizeof(T) > 0), int> = 0>\n\
             int pick(T t) { long y = t.x; return int(y); }\n",
        );
        for k in 0..n {
            let _ = writeln!(s, "struct S{k} {{ short x; int pad[{k} + 1]; }};");
        }
        s.push_str("int run() {\n  int acc = 0;\n");
        for k in 0..n {
            let _ = writeln!(s, "  acc += pick(S{k}{{1, {{}}}});");
        }
        s.push_str("  return acc;\n}\n");
        s
    });
}

/// WP-3706: repeated same-kind implicit cast folds (`c + 1L` in a template
/// instantiated many times) where the non-dependent cast row was dedup-skipped
/// must scale linearly (`replace_token_less_cause` indexed by cause, O(1)).
#[test]
fn token_less_replace_cause_fold_scaling() {
    assert_linear_written_refs("token_less replace_cause fold", 80, |n| {
        let mut s = String::from(
            "template <class T> long fold_it(T x, unsigned char c) {\n\
               long y = x.v;\n\
               return (c + 1L) + y;\n\
             }\n",
        );
        for k in 0..n {
            let _ = writeln!(s, "struct K{k} {{ short v; }};");
        }
        s.push_str("long run(unsigned char c) {\n  long acc = 0;\n");
        for k in 0..n {
            let _ = writeln!(s, "  acc += fold_it(K{k}{{1}}, c);");
        }
        s.push_str("  return acc;\n}\n");
        s
    });
}

/// WP-4150: N explicit member class specializations with N computed-arg
/// (`O<i + 0>::Regular::val`), simple-arg (`O<i>::Regular::val`), and
/// `constexpr`-arg (`O<kN>::Regular::val`) uses — both batched and
/// interleaved — plus N implicit instantiations alongside 1 explicit member
/// class specialization must scale linearly in N (`PatternMemberIndex` and
/// `SpecLookaheadEntry`, never rescanning `specs_of` per use).
#[test]
fn member_class_spec_lookahead_scaling() {
    assert_linear("explicit member specs x computed uses", 100, false, |n| {
        let mut s = String::from("template<int N> struct O { struct Regular; };\n");
        for i in 0..n {
            let _ =
                writeln!(s, "template<> struct O<{i}>::Regular {{ static const int val = {i}; }};");
        }
        for i in 0..n {
            let _ = writeln!(s, "int v{i}(O<{i} + 0>::Regular::val);");
        }
        s
    });

    assert_linear("interleaved explicit member specs x computed uses", 100, false, |n| {
        let mut s = String::from("template<int N> struct O { struct Regular; };\n");
        for i in 0..n {
            let _ =
                writeln!(s, "template<> struct O<{i}>::Regular {{ static const int val = {i}; }};");
            let _ = writeln!(s, "int v{i}(O<{i} + 0>::Regular::val);");
        }
        s
    });

    assert_linear("implicit instantiations + 1 explicit member spec x uses", 100, false, |n| {
        let mut s = String::from(
            "template<int N> struct O { struct Regular; int pad; };\n\
             template<> struct O<0>::Regular { static const int val = 7; };\n",
        );
        for i in 1..=n {
            let _ = writeln!(s, "O<{i}> inst{i};");
        }
        for i in 0..n {
            let _ = writeln!(s, "int u{i}(O<0 + 0>::Regular::val);");
        }
        s
    });

    assert_linear("explicit member specs x simple and constexpr uses", 100, false, |n| {
        let mut s = String::from("template<int N> struct O { struct Regular; };\n");
        for i in 0..n {
            let _ = writeln!(
                s,
                "constexpr int k{i} = {i};\n\
                 template<> struct O<{i}>::Regular {{ static const int val = {i}; }};"
            );
        }
        for i in 0..n {
            let _ = writeln!(s, "int a{i}(O<{i}>::Regular::val); int b{i}(O<k{i}>::Regular::val);");
        }
        s
    });

    // Wall-time sanity bound at N = 1000 so release builds (where debug step
    // counters are compiled out) also guard against quadratic regressions.
    let mut big = String::from("template<int N> struct O { struct Regular; };\n");
    for i in 0..1000 {
        let _ =
            writeln!(big, "template<> struct O<{i}>::Regular {{ static const int val = {i}; }};");
    }
    for i in 0..1000 {
        let _ = writeln!(big, "int v{i}(O<{i} + 0>::Regular::val);");
    }
    let t0 = std::time::Instant::now();
    let _ = cost("1000 explicit member specs x 1000 computed uses", big, ParseOptions::default());
    let elapsed = t0.elapsed();
    assert!(
        elapsed.as_secs_f64() < 15.0,
        "1000 explicit member specs x 1000 uses took {:.2}s (quadratic scan?)",
        elapsed.as_secs_f64()
    );
}

/// WP-4133 / WP-4197: N explicit specializations of a class template or member
/// class template with N computed-arg uses — both batched and interleaved, and
/// both when specializations agree and when they conflict with the primary —
/// must scale linearly in N (`TemplateSpecMemberIndex`, never rescanning
/// `specs_of` / `partials_of` per use).
#[test]
fn template_spec_lookahead_scaling() {
    assert_linear("explicit class template specs x computed uses", 100, false, |n| {
        let mut s = String::from("template<int N> struct X { using name = int; };\n");
        for i in 0..n {
            let _ = writeln!(s, "template<> struct X<{i}> {{ static const int name = {i}; }};");
        }
        for i in 0..n {
            let _ = writeln!(s, "int v{i}(X<{i} + 0>::name);");
        }
        s
    });

    assert_linear("interleaved member template specs x computed uses", 100, false, |n| {
        let mut s = String::from(
            "template<int N> struct W { template<int M> struct X { using name = int; }; };\n",
        );
        for i in 0..n {
            let _ = writeln!(
                s,
                "template<> template<> struct W<{i}>::X<1> {{ static const int name = {i}; }};"
            );
            let _ = writeln!(s, "int v{i}(W<{i} + 0>::template X<1 + 0>::name);");
        }
        s
    });

    assert_linear("explicit class template specs with distinct bases", 100, false, |n| {
        let mut s = String::from("template<int N> struct X { using name = int; };\n");
        for i in 0..n {
            let _ = writeln!(s, "struct B{i} {{ static const int other{i} = {i}; }};");
        }
        for i in 0..n {
            let _ =
                writeln!(s, "template<> struct X<{i}> : B{i} {{ static const int name = {i}; }};");
        }
        for i in 0..n {
            let _ = writeln!(s, "int v{i}(X<{i} + 0>::name);");
        }
        s
    });
}

/// WP-4133 / WP-4197: many class templates or member class templates deriving
/// from one N-member base or from levels of an N-deep base chain must scale
/// linearly in both steps and memory (`SharedSpecBaseIndex`, never copying a
/// base's members per template).
#[test]
fn template_spec_shared_base_scaling() {
    assert_linear("many templates sharing one N-member base", 100, false, |n| {
        let mut s = String::from("struct Big {\n  static const int name = 7;\n");
        for i in 0..n {
            let _ = writeln!(s, "  static const int m{i} = {i};");
        }
        s.push_str("};\n");
        for i in 0..n {
            let _ = writeln!(
                s,
                "template<int N> struct T{i} {{ using name = int; }};\n\
                 template<> struct T{i}<0> : Big {{}};\n\
                 int v{i}(T{i}<0 + 0>::name);"
            );
        }
        s
    });

    assert_linear("many templates deriving from levels of an N-deep base chain", 100, false, |n| {
        let mut s = String::from("struct B0 { static const int name = 1; };\n");
        for i in 1..n {
            let _ = writeln!(s, "struct B{i} : B{} {{ static const int m{i} = {i}; }};", i - 1);
        }
        for i in 0..n {
            let _ = writeln!(
                s,
                "template<int N> struct T{i} {{ using name = int; }};\n\
                 template<> struct T{i}<1> : B{i} {{}};\n\
                 T{i}<0 + 0>::name v{i} = {i};"
            );
        }
        s
    });

    assert_linear(
        "many member class templates deriving from levels of an N-deep base chain",
        100,
        false,
        |n| {
            let mut s = String::from("struct B0 { static const int name = 1; };\n");
            for i in 1..n {
                let _ = writeln!(s, "struct B{i} : B{} {{ static const int m{i} = {i}; }};", i - 1);
            }
            for i in 0..n {
                let _ = writeln!(
                    s,
                    "template<int N> struct W{i} {{ template<int M> struct X {{ using name = int; }}; }};\n\
                     template<> template<> struct W{i}<1>::X<1> : B{i} {{}};\n\
                     W{i}<0 + 0>::template X<0 + 0>::name v{i} = {i};"
                );
            }
            s
        },
    );

    assert_linear("shared base chain with many specs of one template", 100, false, |n| {
        let mut s = String::from("struct B0 { static const int name = 1; };\n");
        for i in 1..n {
            let _ = writeln!(s, "struct B{i} : B{} {{ static const int m{i} = {i}; }};", i - 1);
        }
        let _ = writeln!(s, "template<int N> struct X {{ using name = int; }};");
        for i in 1..=n {
            let _ = writeln!(s, "template<> struct X<{i}> : B{} {{}};", n - 1);
        }
        for i in 0..n {
            let _ = writeln!(s, "X<0 + 0>::name v{i} = {i};");
        }
        s
    });
}

/// WP-4133 / WP-4197 r4: N templates over an N-deep base chain where each
/// template queries its OWN level's distinct member name must stop at the
/// declaring class (no O(N^2) walk or per-level memo blowup).
#[test]
fn template_spec_shared_base_distinct_names_scaling() {
    assert_linear("9-member base chain with distinct own-level names", 100, false, |n| {
        let mut s = String::from(
            "struct B0 { static const int m0 = 0; static const int p0=0,p1=1,p2=2,p3=3,p4=4,p5=5,p6=6,p7=7; };\n",
        );
        for i in 1..n {
            let _ = writeln!(
                s,
                "struct B{i} : B{} {{ static const int m{i} = {i}; static const int p0=0,p1=1,p2=2,p3=3,p4=4,p5=5,p6=6,p7=7; }};",
                i - 1
            );
        }
        for i in 0..n {
            let _ = writeln!(
                s,
                "template<int N> struct T{i} {{ using m{i} = int; }};\n\
                 template<> struct T{i}<1> : B{i} {{}};\n\
                 T{i}<0 + 0>::m{i} v{i} = {i};"
            );
        }
        s
    });

    assert_linear("1-member base chain with distinct own-level names", 100, false, |n| {
        let mut s = String::from("struct B0 { static const int m0 = 0; };\n");
        for i in 1..n {
            let _ = writeln!(s, "struct B{i} : B{} {{ static const int m{i} = {i}; }};", i - 1);
        }
        for i in 0..n {
            let _ = writeln!(
                s,
                "template<int N> struct T{i} {{ using m{i} = int; }};\n\
                 template<> struct T{i}<1> : B{i} {{}};\n\
                 T{i}<0 + 0>::m{i} v{i} = {i};"
            );
        }
        s
    });

    assert_linear(
        "member templates over base chain with distinct own-level names",
        100,
        false,
        |n| {
            let mut s = String::from(
                "struct B0 { static const int m0 = 0; static const int p0=0,p1=1,p2=2,p3=3,p4=4,p5=5,p6=6,p7=7; };\n",
            );
            for i in 1..n {
                let _ = writeln!(
                    s,
                    "struct B{i} : B{} {{ static const int m{i} = {i}; static const int p0=0,p1=1,p2=2,p3=3,p4=4,p5=5,p6=6,p7=7; }};",
                    i - 1
                );
            }
            for i in 0..n {
                let _ = writeln!(
                    s,
                    "template<int N> struct W{i} {{ template<int M> struct X {{ using m{i} = int; }}; }};\n\
                 template<> template<> struct W{i}<1>::X<1> : B{i} {{}};\n\
                 W{i}<0 + 0>::template X<0 + 0>::m{i} v{i} = {i};"
                );
            }
            s
        },
    );

    assert_linear("interleaved out-of-class opaque enums with template queries", 100, false, |n| {
        let mut s = String::from("template<int N> struct X { using name = int; };\n");
        for i in 0..n {
            let _ = writeln!(s, "template<> struct X<{i}> {{ static const int name = {i}; }};");
        }
        for i in 0..n {
            let _ = writeln!(
                s,
                "struct U{i} {{ enum E : int; }};\n\
                 enum U{i}::E : int {{ e{i} = {i} }};\n\
                 int v{i}(X<{i} + 0>::name);"
            );
        }
        s
    });
}

/// WP-5619: n `template for` statements in one default member initializer
/// of a local class, with the odr-uses recorded. Each retires variables,
/// whose marks go in one pass at the end of the initializer; a search at
/// each retirement visits the marks of every earlier statement.
#[test]
fn retired_variables_of_a_member_initializer() {
    let generate = |n: usize| {
        let mut s = String::from(
            "struct It { const int *p;\n\
               constexpr int operator*() const { return *p; }\n\
               constexpr It &operator++() { ++p; return *this; }\n\
               constexpr It operator+(long n) const { return {p + n}; }\n\
               constexpr long operator-(It o) const { return p - o.p; }\n\
               constexpr bool operator!=(It o) const { return p != o.p; } };\n\
             struct R { int d[2]; constexpr It begin() const { return {d}; }\n\
               constexpr It end() const { return {d + 2}; } };\n\
             constexpr R r{{3, 4}};\n\
             void g(int);\n\
             int f() { struct S { int x = ({\n",
        );
        for _ in 0..n {
            s.push_str("template for (constexpr int v : r) g(v);\n");
        }
        s.push_str("1; }); }; S s; return s.x; }\n");
        s
    };
    let what = "retired variables of a member initializer";
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            std: Std::Cxx26,
            odr_uses: true,
            clang_compat,
            ..ParseOptions::default()
        };
        let small = cost(what, generate(25), opts.clone()).steps;
        let large = cost(what, generate(100), opts).steps;
        if kiln_ast::expr::search_steps().is_some() {
            let r = ratio(small, large);
            eprintln!("{what} (clang {clang_compat}): {small} -> {large} steps, {r:.2}x");
            assert!(r <= MAX_RATIO, "{what}: {small} -> {large} steps: {r:.2}x");
        }
    }
}

/// WP-5619: n default member initializers in one class, with the odr-uses
/// recorded. The end of each looks for marks of retired variables among
/// its own marks only; a search from the first mark of the unit visits
/// those of every earlier initializer.
#[test]
fn marks_of_many_member_initializers() {
    let generate = |n: usize| {
        let mut s = String::from("int g(int); inline int k = 1;\nstruct S {\n");
        for i in 0..n {
            let _ = writeln!(s, "int x{i} = g(k);");
        }
        s.push_str("};\nint f() { S s; return s.x0; }\n");
        s
    };
    let what = "marks of many member initializers";
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            std: Std::Cxx26,
            odr_uses: true,
            clang_compat,
            ..ParseOptions::default()
        };
        let small = cost(what, generate(250), opts.clone()).steps;
        let large = cost(what, generate(1000), opts).steps;
        if kiln_ast::expr::search_steps().is_some() {
            let r = ratio(small, large);
            eprintln!("{what} (clang {clang_compat}): {small} -> {large} steps, {r:.2}x");
            assert!(r <= MAX_RATIO, "{what}: {small} -> {large} steps: {r:.2}x");
        }
    }
}
