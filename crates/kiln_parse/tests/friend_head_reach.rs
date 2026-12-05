//! Friend class template head reachability and unqualified head checks
//! (spec/ast.md §23, §18; WP-3782).
//!
//! Every written expression and written reference in a friend class template's
//! own heads is reachable directly from the `Friend` declaration through
//! `Ast::decl_written_exprs(friend)` and `Ast::friend_head_refs(friend)`,
//! outermost head first with a per-head split, without consulting location
//! spans. Works across shared macro invocations (`FR`), heads interrupted by
//! `#include`, all head parts (non-type parameter types, type/non-type/template
//! template default arguments, type-constraints, requires-clauses, nested
//! heads), unqualified and qualified forms, patterns and instantiations.
#![forbid(unsafe_code)]

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::dump::AstNames;
use kiln_ast::friend_form::{FriendFormAnswer, FriendFormKind};
use kiln_ast::ids::{DeclId, ExprId};
use kiln_ast::types::TypeNames;
use kiln_ast::written_refs::RefRole;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed};
use kiln_pp::{MemoryResolver, PpOptions, Preprocessor};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

struct ParseResult<R> {
    errors: Vec<(u32, u32, String)>,
    value: R,
}

fn parse_with_headers<R>(
    src: &str,
    headers: &[(&str, &str)],
    check: impl FnOnce(&Ast, &SourceManager) -> R,
) -> ParseResult<R> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std: Std::Cxx23, written_refs: true, ..ParseOptions::default() };
    let mut ppo = PpOptions::new(opts.std);
    ppo.parser_pragmas = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, ppo);
    if !headers.is_empty() {
        let mut r = MemoryResolver::new();
        for &(name, text) in headers {
            r = r.with_header(name, text);
        }
        pp.set_include_resolver(Box::new(r));
    }
    pp.enter_main_file(file);
    let target = Target::for_arch(Arch::X86_64);
    let (tu, _) = parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        target,
        &opts,
        ConstexprLimits::default(),
    );
    let errors = sink
        .take()
        .into_iter()
        .filter(|d| d.level >= Level::Error)
        .map(|d| {
            let lc = sm.line_col(sm.spelling_loc(d.span.lo));
            (lc.map_or(0, |p| p.line), lc.map_or(0, |p| p.col), d.message)
        })
        .collect();
    let value = check(&tu.ast, &sm);
    ParseResult { errors, value }
}

fn parse<R>(src: &str, check: impl FnOnce(&Ast, &SourceManager) -> R) -> ParseResult<R> {
    parse_with_headers(src, &[], check)
}

fn spelling_text(sm: &SourceManager, range: kiln_source::Span) -> String {
    let lo = sm.spelling_loc(range.lo);
    let hi = sm.spelling_loc(range.hi);
    sm.span_text(kiln_source::Span::new(lo, hi)).unwrap_or("").to_owned()
}

fn spelling_pos(sm: &SourceManager, loc: kiln_source::Loc) -> (String, u32, u32) {
    let lc = sm.line_col(sm.spelling_loc(loc)).expect("valid spelling loc");
    (sm.file_name(lc.file).to_owned(), lc.line, lc.col)
}

fn expr_str(ast: &Ast, e: ExprId) -> String {
    let mut s = String::new();
    AstNames::new(ast).write_expr(e, &mut s);
    s
}

fn friends_in_record(ast: &Ast, rec: DeclId) -> Vec<DeclId> {
    ast.decls.members(rec).filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend).collect()
}

fn find_records_named(ast: &Ast, name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::CXXRecord
                && ast.definition(d) == Some(d)
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .collect()
}

/// Macro A (unqualified `X`, `Y`) and Macro B (qualified `N::X`, `N::Y`):
/// two friends expanded from the same macro invocation `FR` each attribute
/// only their own `K` via `decl_written_exprs` and `Ast::friend_head_refs`,
/// keeping their spelling locations.
#[test]
fn macro_a_and_b_attribute_each_k_to_its_friend() {
    let macro_a = "\
namespace N { constexpr int K = 1; template<int> struct X; template<int> struct Y;
#define FR template<int k = K> friend struct X; template<int k = K> friend struct Y;
struct S { FR }; }
";
    let macro_b = "\
namespace N { constexpr int K = 1; template<int> struct X; template<int> struct Y;
#define FR template<int k = K> friend struct N::X; template<int k = K> friend struct N::Y;
struct S { FR }; }
";

    for (label, src, want_cols) in
        [("Macro A", macro_a, [29u32, 66u32]), ("Macro B", macro_b, [29u32, 69u32])]
    {
        let r = parse(src, |ast, sm| {
            let s = find_records_named(ast, "S")[0];
            let friends = friends_in_record(ast, s);
            assert_eq!(friends.len(), 2, "{label}");
            let mut per_friend = Vec::new();
            for fd in friends {
                let mut exprs = Vec::new();
                ast.decl_written_exprs(fd, &mut exprs);
                let expr_locs: Vec<(String, u32, u32)> = exprs
                    .iter()
                    .map(|&e| {
                        let (_, line, col) = spelling_pos(sm, ast.exprs.get(e).loc());
                        (expr_str(ast, e), line, col)
                    })
                    .collect();
                let hr = ast.friend_head_refs(fd);
                assert_eq!(hr.head_count(), 1, "{label}");
                let h0 = hr.head(0).expect("head 0");
                let refs: Vec<(String, RefRole, u32, u32)> = h0
                    .iter()
                    .map(|(_, w)| {
                        let (_, line, col) = spelling_pos(sm, w.range.lo);
                        (spelling_text(sm, w.range), w.role, line, col)
                    })
                    .collect();
                per_friend.push((expr_locs, refs));
            }
            per_friend
        });
        // [temp.param]/12 rejects default template arguments on both friend templates.
        assert_eq!(r.errors.len(), 2, "{label}: {:?}", r.errors);
        assert_eq!(r.value[0].0, vec![("K".to_owned(), 2, want_cols[0])], "{label} friend 0 exprs");
        assert_eq!(r.value[1].0, vec![("K".to_owned(), 2, want_cols[1])], "{label} friend 1 exprs");
        assert_eq!(
            r.value[0].1,
            vec![("K".to_owned(), RefRole::Expr, 2, want_cols[0])],
            "{label} friend 0 refs"
        );
        assert_eq!(
            r.value[1].1,
            vec![("K".to_owned(), RefRole::Expr, 2, want_cols[1])],
            "{label} friend 1 refs"
        );
    }
}

/// A `#include` sitting in the middle of a friend class template's head:
/// both `decl_written_exprs` and `Ast::friend_head_refs` reach the names from
/// the included file and preserve their spelling locations in that file.
#[test]
fn include_inside_friend_head() {
    let mid = "MyType k = K\n";
    let main = "\
namespace N {
  using MyType = int;
  constexpr int K = 1;
  template<int> struct X;
  template<int> struct Y;
  struct S {
    template<
#include \"head_mid.inc\"
    > friend struct N::X;
    template<
#include \"head_mid.inc\"
    > friend struct Y;
  };
}
";
    let r = parse_with_headers(main, &[("head_mid.inc", mid)], |ast, sm| {
        let s = find_records_named(ast, "S")[0];
        let friends = friends_in_record(ast, s);
        assert_eq!(friends.len(), 2);
        let mut out = Vec::new();
        for fd in friends {
            let mut exprs = Vec::new();
            ast.decl_written_exprs(fd, &mut exprs);
            let expr_info: Vec<(String, String, u32, u32)> = exprs
                .iter()
                .map(|&e| {
                    let (f, l, c) = spelling_pos(sm, ast.exprs.get(e).loc());
                    (expr_str(ast, e), f, l, c)
                })
                .collect();
            let hr = ast.friend_head_refs(fd);
            assert_eq!(hr.head_count(), 1);
            let refs: Vec<(String, RefRole, String, u32, u32)> = hr
                .head(0)
                .unwrap()
                .iter()
                .map(|(_, w)| {
                    let (f, l, c) = spelling_pos(sm, w.range.lo);
                    (spelling_text(sm, w.range), w.role, f, l, c)
                })
                .collect();
            out.push((expr_info, refs));
        }
        out
    });
    assert_eq!(r.errors.len(), 2, "{:?}", r.errors);
    for (idx, (exprs, refs)) in r.value.iter().enumerate() {
        assert_eq!(
            exprs,
            &vec![("K".to_owned(), "head_mid.inc".to_owned(), 1, 12)],
            "friend {idx} exprs"
        );
        assert_eq!(
            refs,
            &vec![
                ("MyType".to_owned(), RefRole::Type, "head_mid.inc".to_owned(), 1, 1),
                ("K".to_owned(), RefRole::Expr, "head_mid.inc".to_owned(), 1, 12),
            ],
            "friend {idx} refs"
        );
    }
}

/// Every covered head part — non-type parameter types, nested template template
/// parameter heads, type-constraints, and the head's requires-clause (valid
/// C++, 0 errors), plus default template arguments (type, non-type, template
/// template — diagnosed under `[temp.param]/12` yet still reachable from the
/// friend) — for both qualified and unqualified friend class templates.
#[test]
fn covered_head_parts_qualified_and_unqualified() {
    let valid_src = "\
namespace N {
  using MyType = int;
  constexpr int K = 1;
  constexpr int M = 2;
  struct Foo {};
  template<int> struct Box {};
  template<class T, class A, class B> concept C = true;
  template<class T, class B> concept R = true;
  void f(long);

  template<
    MyType a,
    N::C<Foo, Box<K>> T,
    template<MyType> class TT,
    decltype(M + 0) b
  > requires N::R<T, Box<M>> && requires(T u) { f(u); }
  struct X;

  template<
    MyType a,
    N::C<Foo, Box<K>> T,
    template<MyType> class TT,
    decltype(M + 0) b
  > requires N::R<T, Box<M>> && requires(T u) { f(u); }
  struct Y;

  struct S {
    template<
      MyType a,
      N::C<Foo, Box<K>> T,
      template<MyType> class TT,
      decltype(M + 0) b
    > requires N::R<T, Box<M>> && requires(T u) { f(u); }
    friend struct N::X;

    template<
      MyType a,
      N::C<Foo, Box<K>> T,
      template<MyType> class TT,
      decltype(M + 0) b
    > requires N::R<T, Box<M>> && requires(T u) { f(u); }
    friend struct Y;
  };
}
";
    let r = parse(valid_src, |ast, sm| {
        let s = find_records_named(ast, "S")[0];
        let friends = friends_in_record(ast, s);
        assert_eq!(friends.len(), 2);
        let mut results = Vec::new();
        for fd in friends {
            let mut exprs = Vec::new();
            ast.decl_written_exprs(fd, &mut exprs);
            let expr_strs: Vec<String> = exprs.iter().map(|&e| expr_str(ast, e)).collect();
            let hr = ast.friend_head_refs(fd);
            assert_eq!(hr.head_count(), 1);
            let ref_names: Vec<(String, RefRole)> = hr
                .head(0)
                .unwrap()
                .iter()
                .map(|(_, w)| (spelling_text(sm, w.range), w.role))
                .collect();
            results.push((expr_strs, ref_names));
        }
        results
    });
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    for (label, (exprs, refs)) in ["qualified N::X", "unqualified Y"].into_iter().zip(&r.value) {
        // Type-constraint C<Foo, Box<K>>, non-type param type decltype(M + 0),
        // requires-clause R<T, Box<M>> && requires(T u) { f(u); }.
        assert!(exprs.iter().any(|e| e == "M + 0"), "{label}: missing M + 0 in {exprs:?}");
        assert!(exprs.iter().any(|e| e.contains("C<")), "{label}: missing C<...> in {exprs:?}");
        assert!(
            exprs.iter().any(|e| e.contains("R<") && e.contains("requires")),
            "{label}: missing requires-clause in {exprs:?}"
        );

        let has_ref = |name: &str, role: RefRole| refs.iter().any(|(n, r)| n == name && *r == role);
        assert!(has_ref("MyType", RefRole::Type), "{label}: {refs:?}");
        assert!(has_ref("K", RefRole::Expr), "{label}: {refs:?}");
        assert!(has_ref("N", RefRole::Nns), "{label}: {refs:?}");
        assert!(has_ref("C", RefRole::Concept), "{label}: {refs:?}");
        assert!(has_ref("Foo", RefRole::Type), "{label}: {refs:?}");
        assert!(has_ref("M", RefRole::Expr), "{label}: {refs:?}");
        assert!(has_ref("R", RefRole::Concept), "{label}: {refs:?}");
        assert!(has_ref("f", RefRole::Expr), "{label}: {refs:?}");
        // Neither friend's target name (`X`/`Y`) leaks into head refs.
        assert!(!refs.iter().any(|(n, _)| n == "X" || n == "Y"), "{label}: target leaked {refs:?}");
    }
}

/// Default template arguments (type, non-type, template template) on friend
/// class templates are diagnosed under `[temp.param]/12`, yet remain reachable
/// via `decl_written_exprs` and `Ast::friend_head_refs` for both qualified and
/// unqualified friends.
#[test]
fn default_args_head_parts_qualified_and_unqualified() {
    let defaults_src = "\
namespace N {
  using MyType = int;
  constexpr int K = 1;
  constexpr int M = 2;
  template<int> struct Box {};
  template<class> struct Vec {};
  template<MyType a, class T, template<class> class TT> struct X;
  template<MyType a, class T, template<class> class TT> struct Y;
  struct S {
    template<MyType a = K, class T = Box<M>, template<class> class TT = N::Vec>
    friend struct N::X;
    template<MyType a = K, class T = Box<M>, template<class> class TT = N::Vec>
    friend struct Y;
  };
}
";
    let rd = parse(defaults_src, |ast, sm| {
        let s = find_records_named(ast, "S")[0];
        let friends = friends_in_record(ast, s);
        assert_eq!(friends.len(), 2);
        let mut results = Vec::new();
        for fd in friends {
            let mut exprs = Vec::new();
            ast.decl_written_exprs(fd, &mut exprs);
            let expr_strs: Vec<String> = exprs.iter().map(|&e| expr_str(ast, e)).collect();
            let hr = ast.friend_head_refs(fd);
            assert_eq!(hr.head_count(), 1);
            let ref_names: Vec<(String, RefRole)> = hr
                .head(0)
                .unwrap()
                .iter()
                .map(|(_, w)| (spelling_text(sm, w.range), w.role))
                .collect();
            results.push((expr_strs, ref_names));
        }
        results
    });
    // [temp.param]/12 rejects all 6 default template arguments on the two friends.
    assert_eq!(rd.errors.len(), 6, "{:?}", rd.errors);
    for (label, (exprs, refs)) in
        ["defaults qualified N::X", "defaults unqualified Y"].into_iter().zip(&rd.value)
    {
        assert!(exprs.iter().any(|e| e == "K"), "{label}: missing K in {exprs:?}");
        assert!(exprs.iter().any(|e| e == "M"), "{label}: missing M in {exprs:?}");
        let has_ref = |name: &str, role: RefRole| refs.iter().any(|(n, r)| n == name && *r == role);
        assert!(has_ref("MyType", RefRole::Type), "{label}: {refs:?}");
        assert!(has_ref("K", RefRole::Expr), "{label}: {refs:?}");
        assert!(has_ref("Box", RefRole::Template), "{label}: {refs:?}");
        assert!(has_ref("M", RefRole::Expr), "{label}: {refs:?}");
        assert!(has_ref("Vec", RefRole::Template), "{label}: {refs:?}");
        assert!(!refs.iter().any(|(n, _)| n == "X" || n == "Y"), "{label}: target leaked {refs:?}");
    }
}

/// Nested heads (`template<...> template<...> friend struct O<T>::In;`):
/// outermost head first, exact per-head split, neither head leaks qualifier `O`
/// or target `In`, both pattern and instantiation.
#[test]
fn nested_heads_per_head_split() {
    let src = "\
constexpr int K1 = 1;
constexpr int K2 = 2;
using MyType = int;
template<int> struct A {};
template<int> struct B {};
template<class T, class V> concept R1 = true;
template<int N, class M> concept R2 = true;

template<class T> struct O {
  template<MyType U> requires R2<U, B<K2>> struct In {};
};

template<class W> struct Dep {
  template<class T> requires R1<T, A<K1>>
  template<W U> requires R2<U, B<K2>>
  friend struct O<T>::In;
};

Dep<int> inst;
";
    let r = parse(src, |ast, sm| {
        let deps = find_records_named(ast, "Dep");
        assert_eq!(deps.len(), 2, "pattern and Dep<int>");
        let mut out = Vec::new();
        for rec in deps {
            let is_spec = ast.spec_info(rec).is_some();
            let friends = friends_in_record(ast, rec);
            assert_eq!(friends.len(), 1);
            let fd = friends[0];
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!("expected Row") };
            assert_eq!(v.kind(), FriendFormKind::Class);
            let form_heads: Vec<_> = v.heads().collect();
            assert_eq!(form_heads.len(), 2);

            let mut exprs = Vec::new();
            ast.decl_written_exprs(fd, &mut exprs);
            let expr_strs: Vec<String> = exprs.iter().map(|&e| expr_str(ast, e)).collect();

            let hr = ast.friend_head_refs(fd);
            assert_eq!(hr.head_count(), 2);
            assert_eq!(hr.head(0).unwrap().head(), form_heads[0]);
            assert_eq!(hr.head(1).unwrap().head(), form_heads[1]);
            let h0: Vec<(String, RefRole)> = hr
                .head(0)
                .unwrap()
                .iter()
                .map(|(_, w)| (spelling_text(sm, w.range), w.role))
                .collect();
            let h1: Vec<(String, RefRole)> = hr
                .head(1)
                .unwrap()
                .iter()
                .map(|(_, w)| (spelling_text(sm, w.range), w.role))
                .collect();
            out.push((is_spec, expr_strs, h0, h1));
        }
        out
    });
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    for (is_spec, exprs, h0, h1) in &r.value {
        let tag = if *is_spec { "Dep<int>" } else { "Dep<W> pattern" };
        assert!(exprs.iter().any(|e| e.contains("R1<") && e.contains("K1")), "{tag}: {exprs:?}");
        assert!(exprs.iter().any(|e| e.contains("R2<") && e.contains("K2")), "{tag}: {exprs:?}");

        // Head 0: A, K1, R1, T — none of W, K2, R2, U, O, In.
        assert!(h0.iter().any(|(n, _)| n == "A"), "{tag} h0: {h0:?}");
        assert!(h0.iter().any(|(n, _)| n == "K1"), "{tag} h0: {h0:?}");
        assert!(h0.iter().any(|(n, _)| n == "R1"), "{tag} h0: {h0:?}");
        assert!(
            !h0.iter().any(|(n, _)| matches!(n.as_str(), "W" | "K2" | "R2" | "O" | "In")),
            "{tag} h0: {h0:?}"
        );

        // Head 1: W, K2, R2, U — none of A, K1, R1, O, In.
        assert!(h1.iter().any(|(n, _)| n == "W"), "{tag} h1: {h1:?}");
        assert!(h1.iter().any(|(n, _)| n == "K2"), "{tag} h1: {h1:?}");
        assert!(h1.iter().any(|(n, _)| n == "R2"), "{tag} h1: {h1:?}");
        assert!(
            !h1.iter().any(|(n, _)| matches!(n.as_str(), "A" | "K1" | "R1" | "O" | "In")),
            "{tag} h1: {h1:?}"
        );
    }
}

/// Unqualified enclosing-member friend class template `O<T>::S<W>` befriending
/// `In`: accepted without `-DB`, rejected with clang 19's diagnostic under
/// `-DB`; `FriendFormKind::Class` with its `heads`, `decl_written_exprs`, and
/// `Ast::friend_head_refs` are present on BOTH the pattern `O<T>::S<W>` and the
/// instantiation `O<int>::S<char>` in both modes.
#[test]
fn enclosing_member_pattern_and_instantiation_valid_and_mismatch() {
    let make = |with_b: bool| {
        let extra = if with_b { "  static void f(int);\n" } else { "" };
        format!(
            "void f(long);\n\
             template <class T> struct O {{\n\
               template <class U> requires requires(U u) {{ f(u); }} struct In;\n\
             {extra}\
               template <class W> struct S {{\n\
                 template <class U> requires requires(U u) {{ f(u); }} friend struct In;\n\
               }};\n\
             }};\n\
             O<int>::S<char> inst;\n"
        )
    };

    for with_b in [false, true] {
        let src = make(with_b);
        let r = parse(&src, |ast, sm| {
            let ss = find_records_named(ast, "S");
            assert!(ss.len() >= 2, "with_b={with_b}: expected pattern + instantiation S");
            let mut pat_row = None;
            let mut inst_row = None;
            for rec in ss {
                let friends = friends_in_record(ast, rec);
                if friends.is_empty() {
                    continue;
                }
                assert_eq!(friends.len(), 1);
                let fd = friends[0];
                let invalid = ast.decls.get(fd).has(DeclFlags::INVALID);
                let FriendFormAnswer::Row(v) = ast.friend_form(fd) else {
                    panic!("with_b={with_b}: expected FriendForm Row on S friend");
                };
                assert_eq!(v.kind(), FriendFormKind::Class);
                assert_eq!(v.qualifier(), None);
                assert_eq!(v.heads().len(), 1);
                let mut exprs = Vec::new();
                ast.decl_written_exprs(fd, &mut exprs);
                let expr_strs: Vec<String> = exprs.iter().map(|&e| expr_str(ast, e)).collect();
                let hr = ast.friend_head_refs(fd);
                assert_eq!(hr.head_count(), 1);
                assert_eq!(hr.head(0).unwrap().head(), v.head().unwrap());
                let ref_names: Vec<(String, RefRole)> = hr
                    .head(0)
                    .unwrap()
                    .iter()
                    .map(|(_, w)| (spelling_text(sm, w.range), w.role))
                    .collect();
                let info = (invalid, expr_strs, ref_names);
                if ast.spec_info(rec).is_some() {
                    inst_row = Some(info);
                } else {
                    pat_row = Some(info);
                }
            }
            (pat_row.expect("pattern S row"), inst_row.expect("O<int>::S<char> row"))
        });

        if with_b {
            assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
            assert_eq!(r.errors[0].0, 6, "{:?}", r.errors);
            assert_eq!(r.errors[0].1, 29, "{:?}", r.errors);
            assert_eq!(r.errors[0].2, "requires clause differs in template redeclaration");
            assert!(!r.value.0.0, "pattern friend should be valid");
            assert!(r.value.1.0, "O<int>::S<char> friend should be INVALID under -DB");
        } else {
            assert!(r.errors.is_empty(), "without -DB should compile cleanly: {:?}", r.errors);
            assert!(!r.value.0.0, "pattern friend should be valid");
            assert!(!r.value.1.0, "O<int>::S<char> friend should be valid");
        }

        for (tag, (_, exprs, refs)) in [("pattern", &r.value.0), ("O<int>::S<char>", &r.value.1)] {
            assert_eq!(exprs.len(), 1, "with_b={with_b} {tag}: {exprs:?}");
            assert!(exprs[0].contains("requires"), "with_b={with_b} {tag}: {exprs:?}");
            assert!(
                refs.iter().any(|(n, r)| n == "f" && *r == RefRole::Expr),
                "with_b={with_b} {tag}: {refs:?}"
            );
            assert!(
                refs.iter().any(|(n, r)| n == "U" && *r == RefRole::Type),
                "with_b={with_b} {tag}: {refs:?}"
            );
            assert!(
                !refs.iter().any(|(n, _)| n == "In"),
                "with_b={with_b} {tag}: target In leaked into head refs {refs:?}"
            );
        }
    }
}

/// Qualified and unqualified friend class templates inside a class template:
/// both pattern and instantiation reach head expressions and written refs.
#[test]
fn qualified_and_unqualified_in_class_template_pattern_and_inst() {
    let src = "\
namespace N {
  constexpr int K = 1;
  template<class U, class B> concept C = true;
  template<int> struct Box {};
  template<int k, C<Box<K>> U> requires C<U, Box<K>> struct QX;
  template<int k> requires (k == K) struct UX;

  template<class T> struct S {
    template<T k, C<Box<K>> U> requires C<U, Box<K>> friend struct N::QX;
    template<int k> requires (k == K) friend struct UX;
  };
}
N::S<int> inst;
";
    let r = parse(src, |ast, sm| {
        let ss = find_records_named(ast, "S");
        assert_eq!(ss.len(), 2, "pattern and N::S<int>");
        let mut out = Vec::new();
        for rec in ss {
            let is_spec = ast.spec_info(rec).is_some();
            let friends = friends_in_record(ast, rec);
            assert_eq!(friends.len(), 2);
            let mut per = Vec::new();
            for fd in friends {
                let mut exprs = Vec::new();
                ast.decl_written_exprs(fd, &mut exprs);
                let expr_strs: Vec<String> = exprs.iter().map(|&e| expr_str(ast, e)).collect();
                let hr = ast.friend_head_refs(fd);
                assert_eq!(hr.head_count(), 1);
                let refs: Vec<(String, RefRole)> = hr
                    .head(0)
                    .unwrap()
                    .iter()
                    .map(|(_, w)| (spelling_text(sm, w.range), w.role))
                    .collect();
                per.push((expr_strs, refs));
            }
            out.push((is_spec, per));
        }
        out
    });
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    for (is_spec, per) in &r.value {
        let tag = if *is_spec { "S<int>" } else { "S<T> pattern" };
        // Friend 0: qualified N::QX
        let (q_exprs, q_refs) = &per[0];
        assert!(
            q_exprs.iter().any(|e| e.contains("C<") && e.contains("Box<")),
            "{tag} QX: {q_exprs:?}"
        );
        assert!(q_refs.iter().any(|(n, _)| n == "T"), "{tag} QX: {q_refs:?}");
        assert!(q_refs.iter().any(|(n, _)| n == "K"), "{tag} QX: {q_refs:?}");
        assert!(q_refs.iter().any(|(n, _)| n == "C"), "{tag} QX: {q_refs:?}");
        assert!(q_refs.iter().any(|(n, _)| n == "Box"), "{tag} QX: {q_refs:?}");
        assert!(!q_refs.iter().any(|(n, _)| n == "QX"), "{tag} QX leaked: {q_refs:?}");

        // Friend 1: unqualified UX
        let (u_exprs, u_refs) = &per[1];
        assert!(u_exprs.iter().any(|e| e.contains('K')), "{tag} UX: {u_exprs:?}");
        assert!(
            u_refs.iter().any(|(n, r)| n == "K" && *r == RefRole::Expr),
            "{tag} UX: {u_refs:?}"
        );
        assert!(!u_refs.iter().any(|(n, _)| n == "UX"), "{tag} UX leaked: {u_refs:?}");
    }
}

/// When substituting a friend class template's head fails,
/// `check_friend_class_head` diagnoses the substitution error (matching clang),
/// marks the instantiated friend `INVALID`, drops any failed scratch head
/// (keeping `note_scratch_head`'s invariant true), and leaves the instantiated
/// row's `heads` pointing at the pattern head.
#[test]
fn failed_head_subst_does_not_store_scratch_head_in_row() {
    let src = "\
namespace N {
  template<int k> struct X;
  template<class W> struct S {
    template<typename W::no_such k> friend struct N::X;
  };
}
N::S<int> inst;
";
    let r = parse(src, |ast, _sm| {
        let ss = find_records_named(ast, "S");
        assert_eq!(ss.len(), 2, "pattern and N::S<int>");
        let mut pat_head = None;
        let mut inst_head = None;
        let mut inst_invalid = false;
        for rec in ss {
            let friends = friends_in_record(ast, rec);
            assert_eq!(friends.len(), 1);
            let FriendFormAnswer::Row(v) = ast.friend_form(friends[0]) else {
                panic!("expected Row");
            };
            let h = v.head().expect("friend head");
            if ast.spec_info(rec).is_some() {
                inst_head = Some(h);
                inst_invalid = ast.decls.get(friends[0]).has(DeclFlags::INVALID);
            } else {
                pat_head = Some(h);
            }
        }
        (pat_head.unwrap(), inst_head.unwrap(), inst_invalid)
    });
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert_eq!(r.errors[0].0, 4, "{:?}", r.errors);
    assert_eq!(r.errors[0].1, 23, "{:?}", r.errors);
    assert!(
        r.errors[0].2.contains("cannot be used prior to '::'"),
        "expected clang-matching diagnostic: {:?}",
        r.errors
    );
    assert!(r.value.2, "instantiated friend with failed head subst should be INVALID");
    // Instantiated row keeps the pattern head rather than a failed scratch head.
    assert_eq!(r.value.0, r.value.1);
}

/// When an enclosing-member friend fails the `unsubst_range` head check
/// (`O<T>::In` requires `C<U, T>`, `O<T>::S<W>` requires `C<U, W>`), the
/// instantiated row must keep the pattern head rather than the comparison-only
/// head copy whose lexical-only parameters sit at fake depths near `0x7fff`.
#[test]
fn failed_head_check_does_not_store_fake_depth_head_in_row() {
    let src = "\
template<class U, class V> concept C = true;
template<class T> struct O {
  template<class U> requires C<U, T> struct In;
  template<class W> struct S {
    template<class U> requires C<U, W> friend struct In;
  };
};
O<int>::S<int> inst;
";
    let r = parse(src, |ast, _sm| {
        let ss = find_records_named(ast, "S");
        assert_eq!(ss.len(), 2, "pattern and O<int>::S<int>");
        let mut pat_head = None;
        let mut inst_head = None;
        let mut inst_invalid = false;
        let mut inst_exprs = Vec::new();
        for rec in ss {
            let friends = friends_in_record(ast, rec);
            assert_eq!(friends.len(), 1);
            let fd = friends[0];
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else {
                panic!("expected Row");
            };
            let h = v.head().expect("friend head");
            if ast.spec_info(rec).is_some() {
                inst_head = Some(h);
                inst_invalid = ast.decls.get(fd).has(DeclFlags::INVALID);
                let mut exprs = Vec::new();
                ast.decl_written_exprs(fd, &mut exprs);
                inst_exprs = exprs.iter().map(|&e| expr_str(ast, e)).collect();
            } else {
                pat_head = Some(h);
            }
        }
        (pat_head.unwrap(), inst_head.unwrap(), inst_invalid, inst_exprs)
    });
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert_eq!(r.errors[0].2, "requires clause differs in template redeclaration");
    assert!(r.value.2, "instantiated friend should be INVALID");
    // Must keep the pattern head, never the comparison-only 0x7fff-depth copy.
    assert_eq!(r.value.0, r.value.1, "failed head check leaked comparison-only scratch head");
    assert!(
        r.value.3.iter().any(|s| s.contains("C<")),
        "pattern head constraint still reachable: {:?}",
        r.value.3
    );
    assert!(
        !r.value.3.iter().any(|s| s.contains("3276")),
        "fake 0x7fff depth leaked into decl_written_exprs: {:?}",
        r.value.3
    );
}

/// Every `Friend` declaration across unqualified/qualified class templates,
/// nested `[temp.friend]/5` heads with dependent qualifiers, and dependent
/// friend function specializations with both parameter written expressions and
/// late-parsed `noexcept(expr)` emits each written `ExprId` at most once from
/// `Ast::decl_written_exprs` (no overlap between head walk, `written_decl_type`,
/// `FriendTarget::Type`, and `FriendForm::qualifier`).
/// The written defaults on `UX` are retained after their diagnostics.
#[test]
fn friend_decl_written_exprs_emits_no_duplicates() {
    use std::collections::HashSet;
    let src = "\
constexpr int f(int x) { return x; }
constexpr int K = 1;
constexpr int M = 2;
template<int> struct Box {};
template<class T, class U> concept C = true;
namespace N {
  template<int k, C<Box<K>> U> requires C<U, Box<M>> struct QX;
}
template<class T> struct O {
  template<int U> requires C<T, Box<M>> struct In {};
};
template<int N> struct A {
  template<int J> static void g(int (*)[K]) noexcept(noexcept(f(J)));
};
template<class W> struct S {
  template<int k = K, C<Box<K>> U = int> requires (k == M) friend struct UX;
  template<int k, C<Box<K>> U> requires C<U, Box<M>> friend struct N::QX;
  template<class T> requires C<T, Box<K>>
  template<int U> requires C<T, Box<M>>
  friend struct O<T>::In;
  friend void A<K>::template g<M>(int (*)[K]) noexcept(noexcept(f(M)));
};
S<int> inst;
";
    let r = parse(src, |ast, _sm| {
        let mut friend_count = 0usize;
        let mut total_exprs = 0usize;
        for d in ast.decls.ids() {
            if ast.decls.get(d).kind() != DeclKind::Friend {
                continue;
            }
            friend_count += 1;
            let mut exprs = Vec::new();
            ast.decl_written_exprs(d, &mut exprs);
            total_exprs += exprs.len();
            let mut seen = HashSet::new();
            for &e in &exprs {
                assert!(
                    seen.insert(e),
                    "duplicate ExprId {e:?} (`{}`) emitted by decl_written_exprs for Friend {d:?}",
                    expr_str(ast, e),
                );
            }
        }
        (friend_count, total_exprs)
    });
    let default_error = "default template argument not permitted on a friend template";
    assert_eq!(r.errors, [(16, 16, default_error.to_owned()), (16, 33, default_error.to_owned())]);
    assert!(r.value.0 >= 4, "expected pattern + instantiated friends: {:?}", r.value);
    assert!(r.value.1 >= 8, "expected non-empty friend written exprs: {:?}", r.value);
}
