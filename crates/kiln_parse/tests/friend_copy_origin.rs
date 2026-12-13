//! Copy-origin accounting for expressions rebuilt during friend instantiation
//! (spec/ast.md §5.1, §18.9.4, §23.4.2; WP-5216).
//!
//! Covers:
//! - Reduced `streambuf_iterator` friend function template shape (no system
//!   headers), with 0/1/2 instantiations, unqualified and qualified (`n::`,
//!   `::n::`) names;
//! - Friend function template head and trailing `requires`-clauses (`A | B`,
//!   `requires(U a, U b) { a + b; }`), verifying they are not materialized
//!   during friend instantiation or redeclaration matching;
//! - Friend class template head constraints (`requires (A | B)`,
//!   `requires requires(U a, U b) { a + b; }`), verifying materialized copies
//!   carry `copy_origin` pointing to the pattern friend's head;
//! - Parameter-type, NTTP-type, `noexcept(expr)`, and non-template friend
//!   dependent expressions;
//! - 2-level nested class template friends (no transitive `copy_origin`
//!   chains);
//! - Both `-fclang-compat=19` and `-fclang-compat=22`, with `written_refs`
//!   both off and on, asserting zero unreachable expressions and unchanged
//!   entity rows.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendTarget};
use kiln_ast::expr::ExprKind;
use kiln_ast::{Ast, DeclId, ExprId, RawId, ReachableExpr};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse_ast(src: &str, clang_compat: u32, written_refs: bool) -> (Ast, SourceManager) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let opts = ParseOptions {
        std: Std::Cxx20,
        clang_compat,
        written_refs,
        written_ref_keys: written_refs,
        ..ParseOptions::default()
    };
    let dopts = DiagOptions { clang_compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    drop(engine);
    let errors: Vec<String> = sink
        .take()
        .into_iter()
        .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
        .map(|d| d.message)
        .collect();
    assert!(
        errors.is_empty(),
        "unexpected errors at compat={clang_compat} written_refs={written_refs}:\n{errors:?}\nsource:\n{src}"
    );
    (tu.ast, sm)
}

fn decl_name(ast: &Ast, d: DeclId) -> String {
    ast.decls
        .get(d)
        .name()
        .as_ident()
        .map_or_else(String::new, |s| ast.symbols().as_str(s).to_owned())
}

fn is_pattern_friend(ast: &Ast, fd: DeclId) -> bool {
    ast.decls.get(fd).ctx().is_some_and(|c| ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX))
}

/// Checks every global reach, per-friend reach, and written-ref invariant on
/// `ast`:
/// - zero unreachable expressions;
/// - `ReachableExpr::{is_copy, copy_origin}` agrees with `Ast::copy_origin`;
/// - no transitive `copy_origin` chains and no self-edges;
/// - every expression reached from an instantiated friend is either shared
///   directly from a pattern friend (`!is_copy`) or marked `is_copy` with
///   `copy_origin == Some(orig)` inside a pattern friend (and never inside an
///   out-of-line namespace declaration);
/// - `WrittenRefs::pattern_node_entries` flags agree with `Ast::copy_origin`.
#[track_caller]
fn verify_pattern_node_entries(ast: &Ast, ctx_label: &str) {
    for p in ast.written_refs.pattern_node_entries(ast) {
        let orig = ast.written_refs.pattern_node_copy_origin(ast, p.node);
        assert_eq!(p.copy_origin, orig, "{ctx_label}: pattern_node_copy_origin mismatch");
        assert_eq!(p.is_copy, orig.is_some(), "{ctx_label}: pattern_node_is_copy mismatch");
        assert_eq!(
            p.is_copy,
            ast.written_refs.pattern_node_is_copy(ast, p.node),
            "{ctx_label}: pattern_node_is_copy method mismatch"
        );
        if let Some(e) = p.node.expr() {
            assert_eq!(
                p.copy_origin,
                ast.copy_origin(e),
                "{ctx_label}: pattern_node expr mismatch"
            );
        }
        if let Some(o) = p.copy_origin {
            assert!(
                ast.copy_origin(o).is_none(),
                "{ctx_label}: transitive pattern_node copy_origin"
            );
        }
    }
}

#[track_caller]
#[allow(clippy::too_many_lines)]
fn verify_friend_accounting(
    ast: &Ast,
    sm: &SourceManager,
    ctx_label: &str,
    allow_eval_only_orphans: bool,
) -> (Vec<DeclId>, Vec<DeclId>) {
    let orphans = ast.unreachable_exprs();
    if allow_eval_only_orphans {
        for &e in &orphans {
            let loc = sm
                .line_col(ast.exprs.get(e).loc())
                .map_or_else(|| "-".to_owned(), |lc| format!("{}:{}", lc.line, lc.col));
            assert!(
                ast.copy_origin(e).is_none(),
                "{ctx_label}: orphaned friend copy e{} ({:?} @{loc}) -> {:?}",
                e.raw(),
                ast.exprs.get(e).kind(),
                ast.copy_origin(e)
            );
        }
    } else {
        assert!(
            orphans.is_empty(),
            "{ctx_label}: expected zero unreachable exprs, found {orphans:?}"
        );
    }

    // Global reach map.
    let global = ast.reachable_expr_entries();
    let global_map: BTreeMap<ExprId, ReachableExpr> =
        global.iter().copied().map(|e| (e.expr, e)).collect();
    for entry in &global {
        let orig = ast.copy_origin(entry.expr);
        assert_eq!(entry.copy_origin, orig, "{ctx_label}: global copy_origin mismatch");
        assert_eq!(entry.is_copy, orig.is_some(), "{ctx_label}: global is_copy mismatch");
        if let Some(o) = orig {
            assert_ne!(o, entry.expr, "{ctx_label}: self copy_origin on e{}", entry.expr.raw());
            assert!(
                ast.copy_origin(o).is_none(),
                "{ctx_label}: transitive copy_origin e{} -> e{} -> {:?}",
                entry.expr.raw(),
                o.raw(),
                ast.copy_origin(o)
            );
        }
    }

    let mut pat_friends = Vec::new();
    let mut inst_friends = Vec::new();
    let mut out_of_line_exprs = BTreeSet::new();

    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.kind() == DeclKind::Friend {
            if is_pattern_friend(ast, d) {
                pat_friends.push(d);
            } else {
                inst_friends.push(d);
            }
            continue;
        }
        // Out-of-line namespace/TU declarations (not friend-owned).
        let in_ns_or_tu = n.ctx().is_some_and(|c| {
            matches!(ast.decls.get(c).kind(), DeclKind::TranslationUnit | DeclKind::Namespace)
        });
        if in_ns_or_tu
            && n.misc().friend() == kiln_ast::decl::FriendKind::None
            && matches!(
                n.kind(),
                DeclKind::FunctionTemplate | DeclKind::ClassTemplate | DeclKind::Function
            )
        {
            for r in ast.decl_reachable_exprs(d) {
                out_of_line_exprs.insert(r.expr);
            }
        }
    }

    let mut all_pat_friend_exprs = BTreeSet::new();
    for &fd in &pat_friends {
        for r in ast.decl_reachable_exprs(fd) {
            if !r.is_copy {
                all_pat_friend_exprs.insert(r.expr);
            }
        }
    }

    for &fd in &inst_friends {
        for r in ast.decl_reachable_exprs(fd) {
            assert_eq!(
                r.copy_origin,
                ast.copy_origin(r.expr),
                "{ctx_label}: decl_reachable_exprs copy_origin mismatch on e{}",
                r.expr.raw()
            );
            assert_eq!(
                r.is_copy,
                r.copy_origin.is_some(),
                "{ctx_label}: decl_reachable_exprs is_copy mismatch on e{}",
                r.expr.raw()
            );
            assert_eq!(
                global_map.get(&r.expr).copied(),
                Some(r),
                "{ctx_label}: decl_reachable_exprs e{} must agree with global reach",
                r.expr.raw()
            );
            if let Some(orig) = r.copy_origin {
                assert!(
                    all_pat_friend_exprs.contains(&orig),
                    "{ctx_label}: copy e{} ({:?}) points to e{} ({:?}) which is not in any pattern friend",
                    r.expr.raw(),
                    ast.exprs.get(r.expr).kind(),
                    orig.raw(),
                    ast.exprs.get(orig).kind()
                );
                assert!(
                    !out_of_line_exprs.contains(&orig),
                    "{ctx_label}: copy e{} points to out-of-line decl expr e{}",
                    r.expr.raw(),
                    orig.raw()
                );
                assert!(
                    ast.copy_origin(orig).is_none(),
                    "{ctx_label}: copy e{} points transitively to e{}",
                    r.expr.raw(),
                    orig.raw()
                );
            } else {
                assert!(
                    all_pat_friend_exprs.contains(&r.expr),
                    "{ctx_label}: unaccounted non-copy expr e{} ({:?}) reached from instantiated friend d{}",
                    r.expr.raw(),
                    ast.exprs.get(r.expr).kind(),
                    fd.raw()
                );
            }
        }
    }

    verify_pattern_node_entries(ast, ctx_label);

    (pat_friends, inst_friends)
}

const STREAMBUF_BASE: &str = r"
template <bool, class T> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };
template <class T> struct IsChar { static constexpr bool value = false; };
template <> struct IsChar<char> { static constexpr bool value = true; };

template <class C> struct Iter;
template <class C>
typename EnableIf<IsChar<C>::value, int>::type find_it(Iter<C>);

template <class C> struct Iter {
  template <class C2>
  friend typename EnableIf<IsChar<C2>::value, int>::type find_it(Iter<C2>);
};

namespace n {
template <class C> struct QIter;
template <class C>
typename EnableIf<IsChar<C>::value, int>::type qfind(QIter<C>);
template <class C>
auto qfind_g(QIter<C>) -> typename EnableIf<IsChar<C>::value, int>::type;

template <class C> struct QIter {
  template <class C2>
  friend typename EnableIf<IsChar<C2>::value, int>::type n::qfind(QIter<C2>);
  template <class C2>
  friend auto ::n::qfind_g(QIter<C2>) -> typename EnableIf<IsChar<C2>::value, int>::type;
};
}
";

#[test]
fn streambuf_iterator_return_type_dependent_expr_0_1_2_instantiations() {
    let cases = [
        ("0_inst", String::from(STREAMBUF_BASE), 0usize),
        ("1_inst", format!("{STREAMBUF_BASE}\nIter<char> ic;\nn::QIter<char> qic;\n"), 3usize),
        (
            "2_inst",
            format!(
                "{STREAMBUF_BASE}\nIter<char> ic;\nIter<int> ii;\nn::QIter<char> qic;\nn::QIter<int> qii;\n"
            ),
            6usize,
        ),
    ];

    for compat in [19, 22] {
        for written_refs in [false, true] {
            for (tag, src, expected_inst_friends) in &cases {
                let label = format!("streambuf/{tag}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast(src, compat, written_refs);
                // Only the evaluation-only `true` NTTP in `EnableIf<true, T>`
                // (spec/ast.md §5.1 category 3); friend instantiations add
                // zero unreachable expressions across 0/1/2 instantiations.
                assert_eq!(
                    ast.unreachable_exprs().len(),
                    1,
                    "{label}: friend instantiation must not add unreachable exprs"
                );
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 3, "{label}: 3 pattern friends");
                assert_eq!(inst_friends.len(), *expected_inst_friends, "{label}: inst friends");

                // Pattern friends themselves must have zero copies.
                for &fd in &pat_friends {
                    let reach = ast.decl_reachable_exprs(fd);
                    assert!(
                        reach.iter().any(|r| {
                            ast.exprs.get(r.expr).kind() == ExprKind::DependentScopeDeclRefExpr
                        }),
                        "{label}: pattern friend d{} must reach DependentScopeDeclRefExpr",
                        fd.raw()
                    );
                    assert!(
                        reach.iter().all(|r| !r.is_copy),
                        "{label}: pattern friend d{} must have no copies",
                        fd.raw()
                    );
                }

                // Every instantiated friend must copy IsChar<C2>::value and
                // point directly to its own pattern friend's original (never
                // the out-of-line namespace declaration's operand).
                let mut total_dep_copies = 0usize;
                for &fd in &inst_friends {
                    let reach = ast.decl_reachable_exprs(fd);
                    let dep_copies: Vec<ReachableExpr> = reach
                        .into_iter()
                        .filter(|r| {
                            ast.exprs.get(r.expr).kind() == ExprKind::DependentScopeDeclRefExpr
                        })
                        .collect();
                    assert_eq!(
                        dep_copies.len(),
                        1,
                        "{label}: inst friend d{} must reach exactly 1 DependentScopeDeclRefExpr",
                        fd.raw()
                    );
                    assert!(dep_copies[0].is_copy, "{label}: inst friend operand must be a copy");
                    let orig = dep_copies[0].copy_origin.expect("copy_origin");
                    assert_eq!(
                        ast.exprs.get(orig).kind(),
                        ExprKind::DependentScopeDeclRefExpr,
                        "{label}: copy_origin must be the pattern DependentScopeDeclRefExpr"
                    );
                    total_dep_copies += 1;

                    // Entity rows unchanged: the instantiated friend links to
                    // the out-of-line namespace declaration's first decl.
                    let FriendTarget::Decl(ft) = ast.decls.friend_target(fd) else {
                        panic!("{label}: expected FriendTarget::Decl");
                    };
                    let first = ast.first(ft);
                    assert_ne!(first, ft, "{label}: inst friend must link to out-of-line first");
                    assert_eq!(
                        ast.entity_key(ft),
                        ast.entity_key(first),
                        "{label}: entity_key must match out-of-line declaration"
                    );
                }
                assert_eq!(total_dep_copies, *expected_inst_friends, "{label}");

                if *expected_inst_friends == 0 {
                    assert!(
                        ast.reachable_expr_entries().iter().all(|r| !r.is_copy),
                        "{label}: 0 instantiations must produce zero copy_origin rows"
                    );
                }
            }
        }
    }
}

const FN_CONSTRAINT_BASE: &str = r"
template <class T> struct Traits {
  static constexpr bool a = true;
  static constexpr bool b = false;
};

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
void fn_or(U);

template <class U>
  requires requires(U a, U b) { a + b; }
void fn_req(U);

template <class T> struct Host {
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend void fn_or(U);

  template <class U>
    requires requires(U a, U b) { a + b; }
  friend void fn_req(U);
};

namespace n {
template <class U>
  requires (Traits<U>::a | Traits<U>::b)
void qfn(U);

template <class T> struct QHost {
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend void n::qfn(U);
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend void ::n::qfn(U);
};
}

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
void fn_or(U) {}

template <class U>
  requires requires(U a, U b) { a + b; }
void fn_req(U) {}
";

#[test]
fn friend_function_template_head_constraints_are_not_materialized() {
    let cases = [
        ("0_inst", String::from(FN_CONSTRAINT_BASE), 0usize),
        ("1_inst", format!("{FN_CONSTRAINT_BASE}\nHost<int> h1;\nn::QHost<int> qh1;\n"), 4usize),
        (
            "2_inst",
            format!(
                "{FN_CONSTRAINT_BASE}\nHost<int> h1;\nHost<long> h2;\nn::QHost<int> qh1;\nn::QHost<long> qh2;\n"
            ),
            8usize,
        ),
    ];

    for compat in [19, 22] {
        for written_refs in [false, true] {
            for (tag, src, expected_inst_friends) in &cases {
                let label = format!("fn_constraints/{tag}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast(src, compat, written_refs);
                let (pat_friends, inst_friends) =
                    verify_friend_accounting(&ast, &sm, &label, false);
                assert_eq!(pat_friends.len(), 4, "{label}");
                assert_eq!(inst_friends.len(), *expected_inst_friends, "{label}");

                // For friend function templates, head requires-clauses are
                // shared by ExprId (not materialized) and redeclaration
                // matching compares them read-only via DepthShift +
                // ProfileRemap. Every BinaryOperator (`|`, `+`) reached from
                // each instantiated friend is therefore the pattern's own
                // original (`!is_copy`).
                for &fd in &inst_friends {
                    let reach = ast.decl_reachable_exprs(fd);
                    assert!(
                        reach
                            .iter()
                            .any(|r| ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator),
                        "{label}: inst friend d{} must reach BinaryOperator constraint",
                        fd.raw()
                    );
                    assert!(
                        reach.iter().all(|r| !r.is_copy),
                        "{label}: friend function template head constraints must not materialize copies: {reach:?}"
                    );
                }
            }
        }
    }
}

const CLASS_CONSTRAINT_BASE: &str = r"
template <class T> struct Traits {
  static constexpr bool a = true;
  static constexpr bool b = false;
};

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
struct Box {};

namespace n {
template <class U>
  requires requires(U a, U b) { a + b; }
struct QBox {};
}

template <class T> struct Host {
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend struct Box;

  template <class U>
    requires requires(U a, U b) { a + b; }
  friend struct n::QBox;

  template <class U>
    requires requires(U a, U b) { a + b; }
  friend struct ::n::QBox;

  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend struct FreshBox;
};
";

#[test]
fn friend_class_template_head_constraints_are_marked_as_copies() {
    let cases = [
        ("0_inst", String::from(CLASS_CONSTRAINT_BASE), 0usize),
        ("1_inst", format!("{CLASS_CONSTRAINT_BASE}\nHost<int> h1;\n"), 4usize),
        ("2_inst", format!("{CLASS_CONSTRAINT_BASE}\nHost<int> h1;\nHost<long> h2;\n"), 8usize),
    ];

    for compat in [19, 22] {
        for written_refs in [false, true] {
            for (tag, src, expected_inst_friends) in &cases {
                let label = format!("class_constraints/{tag}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast(src, compat, written_refs);
                let (pat_friends, inst_friends) =
                    verify_friend_accounting(&ast, &sm, &label, false);
                assert_eq!(pat_friends.len(), 4, "{label}");
                assert_eq!(inst_friends.len(), *expected_inst_friends, "{label}");

                for &fd in &inst_friends {
                    let reach = ast.decl_reachable_exprs(fd);
                    let binops: Vec<ReachableExpr> = reach
                        .iter()
                        .copied()
                        .filter(|r| ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator)
                        .collect();
                    assert_eq!(
                        binops.len(),
                        1,
                        "{label}: inst friend class d{} must reach its BinaryOperator",
                        fd.raw()
                    );
                    assert!(
                        binops[0].is_copy,
                        "{label}: friend class head BinaryOperator must be marked as a copy"
                    );
                    let orig = binops[0].copy_origin.expect("copy_origin");
                    assert_eq!(
                        ast.exprs.get(orig).kind(),
                        ExprKind::BinaryOperator,
                        "{label}: BinaryOperator copy_origin must be pattern BinaryOperator"
                    );
                }
            }
        }
    }
}

const PARAM_NTTP_NOEXCEPT_TRAILING: &str = r"
template <unsigned N> struct Sized { using type = int; };
template <class T> struct Flag {
  static constexpr bool nothrow = true;
  static constexpr bool a = true;
  static constexpr bool b = false;
};

template <class U>
void trailing_fn(U) requires (Flag<U>::a | Flag<U>::b);

template <class T> struct Pack {
  template <class U>
  friend void with_param(Pack<T>, Sized<sizeof(U) + sizeof(T)>);

  template <class U, Sized<sizeof(U) + sizeof(T)>* P>
  friend void with_nttp(Pack<T>, U);

  template <class U>
  friend void with_noexcept(Pack<T>, U) noexcept(Flag<T>::nothrow && Flag<U>::nothrow);

  template <class U>
  friend void with_noexcept_shared(U) noexcept(Flag<U>::nothrow);

  template <class U>
  friend void trailing_fn(U) requires (Flag<U>::a | Flag<U>::b);

  friend Sized<sizeof(T)> make_one(Pack<T>) noexcept(Flag<T>::nothrow);
};

Pack<int> p1;
Pack<double> p2;
bool nx1 = noexcept(make_one(p1));
bool nx2 = noexcept(make_one(p2));
";

#[test]
fn friend_param_nttp_noexcept_and_trailing_requires() {
    for compat in [19, 22] {
        for written_refs in [false, true] {
            let label = format!("param_nttp_noexcept/compat={compat}/refs={written_refs}");
            let (ast, sm) = parse_ast(PARAM_NTTP_NOEXCEPT_TRAILING, compat, written_refs);
            let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
            assert_eq!(pat_friends.len(), 6, "{label}");
            assert_eq!(inst_friends.len(), 12, "{label}");

            let mut saw_param_copy = false;
            let mut saw_nttp_copy = false;
            let mut saw_noexcept_copy = false;
            let mut saw_nontemplate_copy = false;
            let mut saw_trailing_unmaterialized = false;

            for &fd in &inst_friends {
                let target_name = match ast.decls.friend_target(fd) {
                    FriendTarget::Decl(d) => decl_name(&ast, d),
                    FriendTarget::Type { .. } => String::new(),
                };
                let reach = ast.decl_reachable_exprs(fd);
                match target_name.as_str() {
                    "with_param" => {
                        saw_param_copy |= reach.iter().any(|r| {
                            r.is_copy && ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator
                        });
                    }
                    "with_nttp" => {
                        saw_nttp_copy |= reach.iter().any(|r| {
                            r.is_copy && ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator
                        });
                    }
                    "with_noexcept" | "with_noexcept_shared" => {
                        saw_noexcept_copy |= reach.iter().any(|r| r.is_copy);
                    }
                    "trailing_fn" => {
                        assert!(
                            reach.iter().all(|r| !r.is_copy),
                            "{label}: trailing requires-clause on friend function template must not materialize copies"
                        );
                        saw_trailing_unmaterialized |= reach
                            .iter()
                            .any(|r| ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator);
                    }
                    "make_one" => {
                        saw_nontemplate_copy |= reach.iter().any(|r| r.is_copy);
                    }
                    other => panic!("{label}: unexpected friend target {other}"),
                }
            }
            assert!(saw_param_copy, "{label}: missing param-type copy");
            assert!(saw_nttp_copy, "{label}: missing NTTP-type copy");
            assert!(saw_noexcept_copy, "{label}: missing noexcept copy");
            assert!(saw_nontemplate_copy, "{label}: missing non-template friend copy");
            assert!(saw_trailing_unmaterialized, "{label}: missing trailing requires check");
        }
    }
}

const NESTED_CLASS_TEMPLATE_FRIEND: &str = r"
template <bool, class T> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };
template <class T> struct IsChar { static constexpr bool value = false; };
template <> struct IsChar<char> { static constexpr bool value = true; };

template <class A> struct Outer {
  template <class B> struct Inner {
    template <class C>
    friend typename EnableIf<IsChar<C>::value, A>::type nested_fn(Inner<B>, C);
  };
};

Outer<int>::Inner<char> o1;
Outer<long>::Inner<double> o2;
";

#[test]
fn nested_class_template_friend_collapses_copy_origin_to_outermost_pattern() {
    for compat in [19, 22] {
        for written_refs in [false, true] {
            let label = format!("nested/compat={compat}/refs={written_refs}");
            let (ast, sm) = parse_ast(NESTED_CLASS_TEMPLATE_FRIEND, compat, written_refs);
            let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
            // Outer's Inner pattern is instantiated directly into
            // Outer<int>::Inner<char> and Outer<long>::Inner<double>.
            assert_eq!(pat_friends.len(), 1, "{label}");
            assert_eq!(inst_friends.len(), 2, "{label}");

            // Find the outermost pattern friend's DependentScopeDeclRefExpr
            // (the one with no copy_origin).
            let root_exprs: Vec<ExprId> = pat_friends
                .iter()
                .flat_map(|&fd| ast.decl_reachable_exprs(fd))
                .filter(|r| {
                    !r.is_copy
                        && ast.exprs.get(r.expr).kind() == ExprKind::DependentScopeDeclRefExpr
                })
                .map(|r| r.expr)
                .collect();
            assert_eq!(root_exprs.len(), 1, "{label}: exactly one outermost pattern root expr");
            let root_e = root_exprs[0];

            let mut copy_count = 0usize;
            for &fd in &inst_friends {
                for r in ast.decl_reachable_exprs(fd) {
                    if ast.exprs.get(r.expr).kind() == ExprKind::DependentScopeDeclRefExpr {
                        assert!(r.is_copy, "{label}: e{} must be marked copy", r.expr.raw());
                        assert_eq!(
                            r.copy_origin,
                            Some(root_e),
                            "{label}: e{} must point directly to outermost root e{}",
                            r.expr.raw(),
                            root_e.raw()
                        );
                        assert!(
                            ast.copy_origin(root_e).is_none(),
                            "{label}: root e{} must not itself be a copy",
                            root_e.raw()
                        );
                        copy_count += 1;
                    }
                }
            }
            assert_eq!(copy_count, 2, "{label}: 2 instantiated nested friend copies");
        }
    }
}
