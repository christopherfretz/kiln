//! What the walk behind the mark `static-init-late` costs (spec/ast.md
//! §25.1, WP-6481): it follows each constant that the instantiations it
//! reaches computed, and goes once over what several of them share.
//!
//! The tests count work, not time ([`kiln_ast::expr::walk_steps`], debug
//! builds only): what a compile with the static-initialization facts takes
//! more than one without.

mod common;
use common::{Parsed, opts19, parse_with};
use kiln_parse::ParseOptions;

/// The steps that the facts add to a compile of `src`, and its result.
fn added(src: &str, opts: &ParseOptions) -> (u64, Parsed) {
    let run = |facts: bool| {
        let opts = ParseOptions { static_init_facts: facts, ..opts.clone() };
        let src = src.to_owned();
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(move || {
                let before = kiln_ast::expr::walk_steps().unwrap_or(0);
                let p = parse_with(&src, &opts);
                (kiln_ast::expr::walk_steps().unwrap_or(0) - before, p)
            })
            .expect("spawn")
            .join()
            .expect("parse thread")
    };
    let (without, p) = run(false);
    p.assert_clean();
    let (with, p) = run(true);
    p.assert_clean();
    (with - without, p)
}

/// The enumerator of `S<N>` is computed from the one of `S<N - 1>`, which is
/// instantiated for it: `S<N>` has the constants of all.
const CHAIN: &str = "template <int N> struct S { enum { v = S<N - 1>::v + 1 }; static int m; };\n\
                     template <> struct S<0> { enum { v = 0 }; static int m; };\n";

/// One variable that needs a chain of 450: a few steps for each class.
#[test]
fn nested_enumerators() {
    if kiln_ast::expr::walk_steps().is_none() {
        return; // a release build counts nothing
    }
    for opts in [opts19(), ParseOptions::default()] {
        let src = format!(
            "{CHAIN}template <class T> struct X {{ static int m; }};\n\
             template <class T> int X<T>::m = S<450>::v;\nint r() {{ return X<int>::m; }}\n"
        );
        let (steps, p) = added(&src, &opts);
        p.assert_dump("static-init=constant");
        assert!(!p.dump.contains("static-init-late"), "the walk gave up");
        eprintln!("one variable (clang {}): {steps}", opts.clang_compat);
        assert!(steps <= 450 * 8, "{steps} steps");
    }
}

/// A variable for each class of the chain, 200 walks of 1 to 200 classes:
/// what a class computed is read once for each variable.
#[test]
fn nested_enumerators_of_each() {
    if kiln_ast::expr::walk_steps().is_none() {
        return;
    }
    for opts in [opts19(), ParseOptions::default()] {
        let src = format!(
            "{CHAIN}template <int N> int S<N>::m = S<N>::v;\n\
             template <int N> int sum() {{\n  if constexpr (N == 0) return 0;\n  \
             else return S<N>::m + sum<N - 1>();\n}}\nint r() {{ return sum<200>(); }}\n"
        );
        let (steps, p) = added(&src, &opts);
        assert!(!p.dump.contains("static-init-late"), "a walk gave up");
        eprintln!("200 variables (clang {}): {steps}", opts.clang_compat);
        assert!(steps <= 200 * 200 / 2 * 16, "{steps} steps");
    }
}

/// A type trait asks for the functions of a class: of its 400 bases, and of a
/// member of each, once.
#[test]
fn trait_of_a_hierarchy() {
    if kiln_ast::expr::walk_steps().is_none() {
        return;
    }
    for opts in [opts19(), ParseOptions::default()] {
        let src = "template <int N> struct M { M() noexcept(N > 0); M(int) noexcept(N > 1); };\n\
                   template <int N> struct S : S<N - 1> { M<N> a, b; };\n\
                   template <> struct S<0> {};\n\
                   template <class T> struct X { static int m; };\n\
                   template <class T> int X<T>::m = __is_nothrow_constructible(S<400>);\n\
                   int r() { return X<int>::m; }\n";
        let (steps, p) = added(src, &opts);
        p.assert_dump("static-init=constant");
        assert!(!p.dump.contains("static-init-late"), "the walk gave up");
        eprintln!("a hierarchy of 400 (clang {}): {steps}", opts.clang_compat);
        assert!(steps <= 400 * 20, "{steps} steps");
    }
}

/// A trait can convert an argument to the parameter of a constructor, whose
/// class has such a constructor: 400 of them, each once.
#[test]
fn trait_of_parameters() {
    if kiln_ast::expr::walk_steps().is_none() {
        return;
    }
    for opts in [opts19(), ParseOptions::default()] {
        let src = "template <int N> struct S { S(S<N - 1>, int) noexcept(N > 0); };\n\
                   template <> struct S<0> {};\n\
                   template <int N> constexpr bool v = __is_nothrow_constructible(S<N>, S<N - 1>, int) && v<N - 1>;\n\
                   template <> constexpr bool v<0> = true;\n\
                   template <class T> struct X { static int m; };\n\
                   template <class T> int X<T>::m = v<400>;\n\
                   int r() { return X<int>::m; }\n";
        let (steps, p) = added(src, &opts);
        assert!(!p.dump.contains("static-init-late"), "the walk gave up");
        eprintln!("400 parameters (clang {}): {steps}", opts.clang_compat);
        assert!(steps <= 400 * 40, "{steps} steps");
    }
}

/// 200 variables that use one kept answer of a concept, which depends on a
/// chain of 200 classes: the chain is read once for each variable.
#[test]
fn kept_satisfaction() {
    if kiln_ast::expr::walk_steps().is_none() {
        return;
    }
    for opts in [opts19(), ParseOptions::default()] {
        let src = format!(
            "{CHAIN}template <class T> concept C = S<200 + 0 * sizeof(T)>::v > 0;\n\
             template <int N> struct Y {{ static int m; }};\n\
             template <int N> int Y<N>::m = C<int> && N;\n\
             template <int N> int sum() {{\n  if constexpr (N == 0) return 0;\n  \
             else return Y<N>::m + sum<N - 1>();\n}}\nint r() {{ return sum<200>(); }}\n"
        );
        let (steps, p) = added(&src, &opts);
        assert!(!p.dump.contains("static-init-late"), "a walk gave up");
        eprintln!("a kept answer 200 times (clang {}): {steps}", opts.clang_compat);
        assert!(steps <= 200 * 200 * 8, "{steps} steps");
    }
}

/// The same for a kept specialization of a constructor template, whose
/// signature depends on the chain.
#[test]
fn kept_formation() {
    if kiln_ast::expr::walk_steps().is_none() {
        return;
    }
    for opts in [opts19(), ParseOptions::default()] {
        let src = format!(
            "{CHAIN}struct E {{ template <class U> E(U, char (*)[S<200 + 0 * sizeof(U)>::v] = 0) {{}} }};\n\
             template <int N> struct Y {{ static int m; }};\n\
             template <int N> int Y<N>::m = __is_constructible(E, int) && N;\n\
             template <int N> int sum() {{\n  if constexpr (N == 0) return 0;\n  \
             else return Y<N>::m + sum<N - 1>();\n}}\nint r() {{ return sum<200>(); }}\n"
        );
        let (steps, p) = added(&src, &opts);
        assert!(!p.dump.contains("static-init-late"), "a walk gave up");
        eprintln!("a kept specialization 200 times (clang {}): {steps}", opts.clang_compat);
        assert!(steps <= 200 * 200 * 8, "{steps} steps");
    }
}
