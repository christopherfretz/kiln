//! Stable block-scope variable indices (`Ast::local_index`, spec/ast.md §4.2,
//! WP-4833): locus-order numbering per enclosing function/lambda/local-class
//! method, pattern == instantiation stability across `if constexpr` discarded
//! branches, generic lambdas, structured bindings, init/condition/range-for
//! statements, catch handlers, anonymous union objects, coroutines, and
//! `-fkiln-dump-written-refs` substitution key formatting.

use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};

fn parse_cpp_std(
    src: &str,
    std: kiln_lex::Std,
    written_refs: bool,
) -> (Ast, SourceManager, FileId, Vec<String>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std,
        clang_compat: 22,
        written_refs,
        written_ref_keys: written_refs,
        verify_written_refs: written_refs,
        ..ParseOptions::default()
    };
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
    let diags: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    assert_local_index_invariants(&tu.ast);
    assert_t5_completeness(&tu.ast);
    (tu.ast, sm, file, diags)
}

fn parse_cpp(src: &str, written_refs: bool) -> (Ast, SourceManager, FileId, Vec<String>) {
    parse_cpp_std(src, kiln_lex::Std::Cxx20, written_refs)
}

fn decl_name(ast: &Ast, d: DeclId) -> String {
    ast.decls
        .get(d)
        .name()
        .as_ident()
        .map_or_else(String::new, |s| ast.symbols().as_str(s).to_owned())
}

/// Returns `(name, local_index)` for all `DeclKind::Var` declarations whose
/// semantic context is `func` in AST creation order.
fn fn_vars(ast: &Ast, func: DeclId) -> Vec<(String, DeclId, Option<u32>)> {
    ast.decls
        .ids()
        .filter(|&d| {
            let n = ast.decls.get(d);
            n.kind() == DeclKind::Var && n.ctx() == Some(func)
        })
        .map(|d| (decl_name(ast, d), d, ast.local_index(d)))
        .collect()
}

/// Finds functions (including member functions / specializations) named `name`.
fn find_fns(ast: &Ast, name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            let n = ast.decls.get(d);
            n.kind().is_function() && decl_name(ast, d) == name
        })
        .collect()
}

/// `[basic.scope.block]`, `[basic.scope.pdecl]`, `[dcl.stc]`: non-local
/// declarations (namespace/global vars, fields, static data members, parameters,
/// block-scope `extern`) return `None`, while block-scope variables (including
/// shadowed names and `static`/`thread_local`/`constexpr` locals) number in
/// locus order.
#[test]
fn non_locals_return_none_and_nested_blocks_number_in_locus_order() {
    let src = r"
int global_v = 1;
namespace ns {
  int ns_v = 2;
  template <class T> T vt = T{};
}
struct S {
  int field = 3;
  static inline int sm = 4;
};
int use_vt = ns::vt<int>;

int f(int param) {
  int a = param;
  {
    int b = a;
    int a = b + 1;
    (void)a;
  }
  extern int ext_decl;
  static int s_local = 10;
  thread_local int tl_local = 20;
  constexpr int c_local = 30;
  return a + s_local + tl_local + c_local;
}
";
    let (ast, _, _, diags) = parse_cpp(src, false);
    assert!(diags.is_empty(), "diags: {diags:?}");

    // Every non-local decl (globals, namespace vars, var templates & specs,
    // fields, static data members, parameters, block-scope externs) must return None.
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        let name = decl_name(&ast, d);
        if matches!(
            name.as_str(),
            "global_v" | "ns_v" | "vt" | "field" | "sm" | "use_vt" | "param" | "ext_decl"
        ) {
            assert_eq!(ast.local_index(d), None, "expected None for {name} ({:?})", n.kind());
        }
    }

    let f = find_fns(&ast, "f")[0];
    let vars = fn_vars(&ast, f);
    let indexed: Vec<(&str, Option<u32>)> =
        vars.iter().map(|(name, _, idx)| (name.as_str(), *idx)).collect();
    assert_eq!(
        indexed,
        vec![
            ("a", Some(0)),
            ("b", Some(1)),
            ("a", Some(2)),
            ("ext_decl", None),
            ("s_local", Some(3)),
            ("tl_local", Some(4)),
            ("c_local", Some(5)),
        ]
    );
}

/// `[stmt.select]`, `[stmt.iter]`, `[stmt.ranged]`, `[except.handle]`,
/// `[class.union.anon]`, `[temp.inst]`: init-statement vars, condition vars,
/// range-for loop vars, named/unnamed catch handlers, and block-scope anonymous
/// union objects keep identical `local_index` across pattern and instantiation,
/// while implicit range-for variables return `None`.
#[test]
fn init_statements_conditions_range_for_catch_and_anon_union() {
    let src = r"
struct Pair { int x; int y; };

template <class T>
int run(T n) {
  int arr[2] = {1, 2};
  if (int i_init = 1; int i_cond = i_init) {
    (void)i_cond;
  }
  switch (int sw_init = 2; int sw_cond = sw_init) {
    case 2: (void)sw_cond; break;
    default: break;
  }
  while (int w_cond = 0) {
    (void)w_cond;
  }
  for (int f_init = 0; int f_cond = f_init; ) {
    (void)f_cond;
    break;
  }
  for (int rf_init = 0; auto rf_elem : arr) {
    (void)rf_init;
    (void)rf_elem;
  }
  try {
    int in_try = 3;
    (void)in_try;
  } catch (int ex_named) {
    (void)ex_named;
  } catch (double) {
  }
  union { int au_a; float au_b; };
  au_a = 7;
  int tail = int(n) + au_a;
  return tail;
}

int instantiate() { return run(1); }
";
    let (ast, _, _, diags) = parse_cpp(src, false);
    assert!(diags.is_empty(), "diags: {diags:?}");

    let fns = find_fns(&ast, "run");
    assert_eq!(fns.len(), 2, "expected pattern and instantiation of run");
    let pat = fns.iter().copied().find(|&f| ast.spec_info(f).is_none()).unwrap();
    let inst = fns.iter().copied().find(|&f| ast.spec_info(f).is_some()).unwrap();

    let expected_user = vec![
        ("arr", Some(0)),
        ("i_init", Some(1)),
        ("i_cond", Some(2)),
        ("sw_init", Some(3)),
        ("sw_cond", Some(4)),
        ("w_cond", Some(5)),
        ("f_init", Some(6)),
        ("f_cond", Some(7)),
        ("rf_init", Some(8)),
        ("rf_elem", Some(9)),
        ("in_try", Some(10)),
        ("ex_named", Some(11)),
        ("", Some(12)), // unnamed catch (double)
        ("", Some(13)), // block-scope anonymous union object
        ("tail", Some(14)),
    ];

    for (label, f) in [("pattern", pat), ("instantiation", inst)] {
        let vars = fn_vars(&ast, f);
        // Verify implicit range-for vars (__range/__begin/__end) all have None.
        for (name, d, idx) in &vars {
            if name.starts_with("__range")
                || name.starts_with("__begin")
                || name.starts_with("__end")
            {
                assert_eq!(
                    *idx, None,
                    "{label}: implicit range-for var {name} ({d:?}) must have None"
                );
            }
        }
        let user: Vec<(&str, Option<u32>)> = vars
            .iter()
            .filter(|(name, _, _)| {
                !name.starts_with("__range")
                    && !name.starts_with("__begin")
                    && !name.starts_with("__end")
            })
            .map(|(name, _, idx)| (name.as_str(), *idx))
            .collect();
        assert_eq!(user, expected_user, "{label} mismatch");
    }
}

/// `[stmt.if]`, `[temp.inst]`: locals in `if constexpr` branches keep their
/// pattern `local_index` even when the other branch is discarded.
#[test]
fn if_constexpr_discarded_branches_preserve_pattern_indices() {
    let src = r"
template <bool B>
int branchy() {
  int before = 1;
  if constexpr (B) {
    int taken_a = 2;
    int taken_b = 3;
    before += taken_a + taken_b;
  } else {
    int else_only = 4;
    before += else_only;
  }
  int after = before + 5;
  return after;
}

int t1 = branchy<true>();
int t2 = branchy<false>();
";
    let (ast, _, _, diags) = parse_cpp(src, false);
    assert!(diags.is_empty(), "diags: {diags:?}");

    let fns = find_fns(&ast, "branchy");
    assert_eq!(fns.len(), 3);
    let pat = fns.iter().copied().find(|&f| ast.spec_info(f).is_none()).unwrap();
    let specs: Vec<DeclId> = fns.iter().copied().filter(|&f| ast.spec_info(f).is_some()).collect();

    let pat_map: Vec<(String, Option<u32>)> =
        fn_vars(&ast, pat).into_iter().map(|(n, _, i)| (n, i)).collect();
    assert_eq!(
        pat_map,
        vec![
            ("before".to_owned(), Some(0)),
            ("taken_a".to_owned(), Some(1)),
            ("taken_b".to_owned(), Some(2)),
            ("else_only".to_owned(), Some(3)),
            ("after".to_owned(), Some(4)),
        ]
    );

    let mut saw_true = false;
    let mut saw_false = false;
    for sp in specs {
        let got: Vec<(String, Option<u32>)> =
            fn_vars(&ast, sp).into_iter().map(|(n, _, i)| (n, i)).collect();
        if got.iter().any(|(n, _)| n == "taken_a") {
            saw_true = true;
            assert_eq!(
                got,
                vec![
                    ("before".to_owned(), Some(0)),
                    ("taken_a".to_owned(), Some(1)),
                    ("taken_b".to_owned(), Some(2)),
                    ("after".to_owned(), Some(4)),
                ]
            );
        } else {
            saw_false = true;
            assert_eq!(
                got,
                vec![
                    ("before".to_owned(), Some(0)),
                    ("else_only".to_owned(), Some(3)),
                    ("after".to_owned(), Some(4)),
                ]
            );
        }
    }
    assert!(saw_true && saw_false);
}

/// `[expr.prim.lambda]`, `[expr.prim.lambda.capture]`, `[class.local]`,
/// `[temp.inst]`: lambdas, generic lambdas, nested lambdas, and local-class
/// methods each number their own body from 0, and init-capture vars return
/// `None` without shifting body locals.
#[test]
fn lambdas_generic_lambdas_init_captures_and_local_classes() {
    let src = r"
template <class T>
int outer_fn(T t) {
  int o0 = 1;
  auto lam = [cap = t, o0](auto x) {
    int l0 = o0 + int(cap);
    if constexpr (sizeof(x) > 1) {
      int l1_big = 10;
      l0 += l1_big;
    }
    auto nested = [nc = l0]() {
      int n0 = nc;
      int n1 = n0 + 1;
      return n1;
    };
    int l2 = nested();
    return l0 + l2;
  };
  struct LocalCls {
    int method() {
      int m0 = 5;
      int m1 = 6;
      return m0 + m1;
    }
  };
  int o2 = lam(1) + lam('a') + LocalCls{}.method();
  return o0 + o2;
}

int go() { return outer_fn(2); }
";
    let (ast, _, _, diags) = parse_cpp(src, false);
    assert!(diags.is_empty(), "diags: {diags:?}");

    let outers = find_fns(&ast, "outer_fn");
    assert_eq!(outers.len(), 2);
    for f in outers {
        let got: Vec<(String, Option<u32>)> =
            fn_vars(&ast, f).into_iter().map(|(n, _, i)| (n, i)).collect();
        assert_eq!(
            got,
            vec![
                ("o0".to_owned(), Some(0)),
                ("lam".to_owned(), Some(1)),
                ("o2".to_owned(), Some(2))
            ]
        );
    }

    // Init-capture vars (`cap`, `nc`) must return None and must not shift body locals.
    for d in ast.decls.ids() {
        let name = decl_name(&ast, d);
        if matches!(name.as_str(), "cap" | "nc") {
            assert_eq!(ast.local_index(d), None, "init-capture {name} must return None");
        }
    }

    // Check local class method `method`: both pattern and instantiation have m0=0, m1=1.
    let methods = find_fns(&ast, "method");
    assert_eq!(methods.len(), 2);
    for m in methods {
        let got: Vec<(String, Option<u32>)> =
            fn_vars(&ast, m).into_iter().map(|(n, _, i)| (n, i)).collect();
        assert_eq!(got, vec![("m0".to_owned(), Some(0)), ("m1".to_owned(), Some(1))]);
    }

    // Check every `l0`, `l1_big`, `nested`, `l2`, `n0`, `n1` across pattern,
    // intermediate generic lambda pattern, and both `<int>` and `<char>` calls.
    let expected = [("l0", 0), ("l1_big", 1), ("nested", 2), ("l2", 3), ("n0", 0), ("n1", 1)];
    let mut counts = [0usize; 6];
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::Var {
            continue;
        }
        let name = decl_name(&ast, d);
        if let Some(pos) = expected.iter().position(|&(k, _)| k == name) {
            assert_eq!(ast.local_index(d), Some(expected[pos].1), "mismatch on {name}");
            counts[pos] += 1;
        }
    }
    // Pattern + Level-1 instantiated generic lambda + `<int>` + `<char>`:
    // `l1_big` is discarded in `<char>`, while the others appear in every level.
    assert!(counts[0] >= 3, "l0 count={}", counts[0]);
    assert!(counts[1] >= 2, "l1_big count={}", counts[1]);
    assert_eq!(counts[2], counts[0]);
    assert_eq!(counts[3], counts[0]);
    assert!(counts[4] >= 3 && counts[5] == counts[4], "nested counts={:?}", &counts[4..]);
}

/// `[dcl.struct.bind]`, `[temp.inst]`: structured-binding decomposition vars
/// hold a single `local_index` across pattern and instantiation while
/// `BindingDecl`s and tuple-like implicit holding vars return `None`.
#[test]
fn structured_bindings_and_tuple_like_holding_vars_do_not_shift_indices() {
    let src = r"
namespace std {
  template <class T> struct tuple_size;
  template <unsigned long I, class T> struct tuple_element;
}
struct MyPair {
  int a;
  double b;
};
template <> struct std::tuple_size<MyPair> { static constexpr unsigned long value = 2; };
template <> struct std::tuple_element<0, MyPair> { using type = int; };
template <> struct std::tuple_element<1, MyPair> { using type = double; };
template <unsigned long I> auto& get(MyPair& p) {
  if constexpr (I == 0) return p.a;
  else return p.b;
}

template <class T>
int unpack(T& p) {
  int first = 0;
  auto& [ka, kb] = p;
  int after = first + int(ka) + int(kb);
  return after;
}

int test_unpack() {
  MyPair mp{3, 4.0};
  return unpack(mp);
}
";
    let (ast, _, _, diags) = parse_cpp(src, false);
    assert!(diags.is_empty(), "diags: {diags:?}");

    let fns = find_fns(&ast, "unpack");
    assert_eq!(fns.len(), 2);
    let pat = fns.iter().copied().find(|&f| ast.spec_info(f).is_none()).unwrap();
    let inst = fns.iter().copied().find(|&f| ast.spec_info(f).is_some()).unwrap();

    for (label, f) in [("pattern", pat), ("instantiation", inst)] {
        let vars = fn_vars(&ast, f);
        let mut user = Vec::new();
        for (name, d, idx) in vars {
            if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
                // Tuple-like per-binding holding vars must return None and not shift `after`.
                assert_eq!(idx, None, "{label}: implicit holding var {name} must return None");
                continue;
            }
            user.push((name, d, idx));
        }
        assert_eq!(user.len(), 3, "{label}: expected first, decomp, after; got {user:?}");
        assert_eq!((user[0].0.as_str(), user[0].2), ("first", Some(0)));
        assert!(ast.decls.is_decomposition(user[1].1), "{label}: middle var is decomposition");
        assert_eq!(user[1].2, Some(1), "{label}: decomposition local_index");
        assert_eq!((user[2].0.as_str(), user[2].2), ("after", Some(2)));

        let bindings: Vec<DeclId> =
            ast.lists.iter::<DeclId>(ast.decls.decomp_bindings(user[1].1).unwrap()).collect();
        assert_eq!(bindings.len(), 2);
        assert_eq!(decl_name(&ast, bindings[0]), "ka");
        assert_eq!(decl_name(&ast, bindings[1]), "kb");
        for (pos, &b) in bindings.iter().enumerate() {
            assert_eq!(ast.local_index(b), None, "{label}: BindingDecl itself returns None");
            let decomp = ast.decls.binding_decomp(b).unwrap();
            assert_eq!(ast.local_index(decomp), Some(1));
            let found_pos = ast
                .lists
                .iter::<DeclId>(ast.decls.decomp_bindings(decomp).unwrap())
                .position(|x| x == b);
            assert_eq!(found_pos, Some(pos));
        }
    }
}

/// `[dcl.fct.def.coroutine]`, `[temp.inst]`: implicit coroutine state variables
/// return `None` and do not shift user locals in pattern or instantiation.
#[test]
fn coroutine_implicit_vars_return_none_and_do_not_shift_locals() {
    let src = r"
namespace std {
  template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
  template <class P = void> struct coroutine_handle {
    static coroutine_handle from_address(void*) noexcept { return {}; }
    void* address() const noexcept { return nullptr; }
    operator coroutine_handle<void>() const noexcept { return {}; }
  };
  struct suspend_never {
    bool await_ready() const noexcept { return true; }
    void await_suspend(coroutine_handle<>) const noexcept {}
    void await_resume() const noexcept {}
  };
}
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    std::suspend_never initial_suspend() { return {}; }
    std::suspend_never final_suspend() noexcept { return {}; }
    void return_value(int) {}
    void unhandled_exception() {}
  };
};

template <class T>
Task coro(T p) {
  int a = int(p);
  co_return a;
}

Task run_coro() { return coro(1); }
";
    let (ast, _, _, diags) = parse_cpp(src, false);
    assert!(diags.is_empty(), "diags: {diags:?}");

    let fns = find_fns(&ast, "coro");
    assert_eq!(fns.len(), 2);
    for f in fns {
        let vars = fn_vars(&ast, f);
        let mut user = Vec::new();
        for (name, d, idx) in vars {
            if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
                assert_eq!(idx, None, "implicit coroutine var {name} must return None");
            } else {
                user.push((name, idx));
            }
        }
        assert_eq!(user, vec![("a".to_owned(), Some(0))]);
    }
}

/// `[basic.scope.block]`, `[dcl.struct.bind]`, `[temp.inst]`: substitution-key
/// headers print `[local=N]` for shadowed locals and `[local=N.P]` for
/// structured bindings without header collisions.
#[test]
fn written_refs_dump_prints_local_index_in_keys_for_locals_and_bindings() {
    let src = r"
struct Fixed { using type = int; };
template <class T, class F = Fixed, class D = typename F::type> struct Key {};
struct Pair { int a; double b; };

template <class T>
void use_locals(T p) {
  {
    auto x = p;
    Key<decltype(x)> k0;
    (void)k0;
  }
  {
    auto x = p;
    Key<decltype(x)> k1;
    (void)k1;
  }
  auto [ba, bb] = p;
  Key<decltype(ba)> ka;
  Key<decltype(bb)> kb;
  (void)ka;
  (void)kb;
}

void trigger() { use_locals(Pair{1, 2.0}); }
";
    let (ast, sm, file, diags) = parse_cpp(src, true);
    assert!(diags.is_empty(), "diags: {diags:?}");

    let dump = ast.written_refs.dump(&ast, &sm, Some(file));
    assert!(
        dump.contains("::x[local=0])"),
        "expected first shadowed local x[local=0] in dump:\n{dump}"
    );
    assert!(
        dump.contains("::x[local=2])"),
        "expected second shadowed local x[local=2] in dump:\n{dump}"
    );
    assert!(
        dump.contains("::ba[local=4.0])"),
        "expected first structured binding ba[local=4.0] in dump:\n{dump}"
    );
    assert!(
        dump.contains("::bb[local=4.1])"),
        "expected second structured binding bb[local=4.1] in dump:\n{dump}"
    );
    // And verify duplicate key headers verifier is completely clean.
    assert!(
        ast.written_refs.duplicate_subst_headers(&ast, &sm, Some(file)).is_empty(),
        "duplicate headers in:\n{dump}"
    );
}

const TEMPLATE_FOR_LOCAL_INDEX_SRC: &str = r"
struct Pair { int k; int v; };

void nt() {
  int a0 = 0;
  template for (auto e : {1, 2, 3}) {
    int inner = e;
    (void)inner;
  }
  int z = a0;
  (void)z;
}

void nt5() {
  int a0 = 0;
  template for (auto e : {1, 2, 3, 4, 5}) {
    int inner = e;
    (void)inner;
  }
  int z = a0;
  (void)z;
}

template <class T>
void tt() {
  int a0 = 0;
  template for (auto e : {T(1), T(2), T(3)}) {
    int inner = int(e);
    (void)inner;
  }
  int z = a0;
  (void)z;
}
template void tt<int>();

void nt_sb() {
  int a0 = 0;
  template for (auto [k, v] : {Pair{1, 2}, Pair{3, 4}, Pair{5, 6}}) {
    int inner = k + v;
    (void)inner;
  }
  int z = a0;
  (void)z;
}

void nt_lam() {
  int a0 = 0;
  template for (auto e : {1, 2, 3}) {
    auto lam = [e]() {
      int k = e;
      return k;
    };
    (void)lam();
  }
  int z = a0;
  (void)z;
}
";

/// `[stmt.expand]`, `[basic.scope.block]`, `[dcl.struct.bind]`,
/// `[expr.prim.lambda]`, `[temp.inst]`: parse-time `template for` expansion in
/// a non-template function must copy pattern `local_index` onto every expanded
/// local without advancing `next_local_index` for locals declared after the
/// expansion (independent of element count, and matching template patterns and
/// instantiations, structured-binding heads, and lambdas inside the expansion).
#[test]
fn template_for_expansion_preserves_local_indices_in_non_template_and_template() {
    let (ast, _, _, diags) =
        parse_cpp_std(TEMPLATE_FOR_LOCAL_INDEX_SRC, kiln_lex::Std::Cxx26, false);
    assert!(diags.is_empty(), "diags: {diags:?}");

    let check_fn = |fn_id: DeclId, label: &str, expected_expansions: usize| {
        let vars = fn_vars(&ast, fn_id);
        let mut a0 = Vec::new();
        let mut e = Vec::new();
        let mut inner = Vec::new();
        let mut z = Vec::new();
        for (name, d, idx) in vars {
            if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
                assert_eq!(idx, None, "{label}: implicit var {name} must return None");
                continue;
            }
            match name.as_str() {
                "a0" => a0.push(idx),
                "e" => e.push(idx),
                "inner" => inner.push(idx),
                "z" => z.push(idx),
                other => panic!("{label}: unexpected local {other} ({idx:?})"),
            }
        }
        assert_eq!(a0, vec![Some(0)], "{label}: a0");
        assert_eq!(e, vec![Some(1); expected_expansions], "{label}: e");
        assert_eq!(inner, vec![Some(2); expected_expansions], "{label}: inner");
        assert_eq!(z, vec![Some(3)], "{label}: z must be 3 (not shifted by expansion count)");
    };

    // Non-template 3-element (`nt`): pattern + 3 expansions = 4 copies of e & inner; z == 3.
    check_fn(find_fns(&ast, "nt")[0], "nt", 4);
    // Non-template 5-element (`nt5`): pattern + 5 expansions = 6 copies of e & inner; z == 3.
    check_fn(find_fns(&ast, "nt5")[0], "nt5", 6);

    // Template (`tt`): pattern has 1 copy of e & inner; instantiation has 3; both have z == 3.
    let tts = find_fns(&ast, "tt");
    assert_eq!(tts.len(), 2, "expected pattern + explicit instantiation of tt");
    let tt_pat = tts.iter().copied().find(|&f| ast.spec_info(f).is_none()).unwrap();
    let tt_inst = tts.iter().copied().find(|&f| ast.spec_info(f).is_some()).unwrap();
    check_fn(tt_pat, "tt pattern", 1);
    check_fn(tt_inst, "tt<int>", 3);

    // Structured-binding `template for (auto [k, v] : ...)` in non-template fn (`nt_sb`).
    let sb_vars = fn_vars(&ast, find_fns(&ast, "nt_sb")[0]);
    let mut sb_decomp = Vec::new();
    let mut sb_inner = Vec::new();
    let mut sb_z = Vec::new();
    for (name, d, idx) in sb_vars {
        if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
            assert_eq!(idx, None, "nt_sb: implicit var {name} must return None");
        } else if ast.decls.is_decomposition(d) {
            sb_decomp.push(idx);
        } else if name == "a0" {
            assert_eq!(idx, Some(0));
        } else if name == "inner" {
            sb_inner.push(idx);
        } else if name == "z" {
            sb_z.push(idx);
        }
    }
    assert_eq!(sb_decomp, vec![Some(1); 4], "nt_sb: decomp vars");
    assert_eq!(sb_inner, vec![Some(2); 4], "nt_sb: inner vars");
    assert_eq!(sb_z, vec![Some(3)], "nt_sb: z must be 3");

    // Lambda inside `template for` in non-template fn (`nt_lam`): outer `z == 3`,
    // lambda's own local `k == 0` in pattern and all 3 expanded closures.
    let lam_outer = fn_vars(&ast, find_fns(&ast, "nt_lam")[0]);
    let mut lam_z = Vec::new();
    let mut lam_vars = Vec::new();
    for (name, d, idx) in lam_outer {
        if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
            assert_eq!(idx, None);
        } else if name == "a0" {
            assert_eq!(idx, Some(0));
        } else if name == "e" {
            assert_eq!(idx, Some(1));
        } else if name == "lam" {
            lam_vars.push(idx);
        } else if name == "z" {
            lam_z.push(idx);
        }
    }
    assert_eq!(lam_vars, vec![Some(2); 4], "nt_lam: lam vars");
    assert_eq!(lam_z, vec![Some(3)], "nt_lam: z must be 3");
    let k_indices: Vec<Option<u32>> = ast
        .decls
        .ids()
        .filter(|&d| ast.decls.get(d).kind() == DeclKind::Var && decl_name(&ast, d) == "k")
        .map(|d| ast.local_index(d))
        .collect();
    assert_eq!(k_indices, vec![Some(0); 4], "nt_lam: lambda local k must be 0 in all copies");
}

/// `[dcl.struct.bind]`, `[stmt.ranged]`, `[stmt.select]`, `[temp.inst]`:
/// range-for (`for (auto [ra, rb] : arr)`) and C++26 condition
/// (`if (auto [ca, cb] = cond)`) structured bindings inside a function template
/// preserve identical decomposition `local_index` and subsequent local indices
/// between pattern and instantiation.
#[test]
fn range_for_and_condition_structured_bindings_in_templates() {
    let src = r"
struct CondPair {
  int a;
  int b;
  explicit operator bool() const { return a != 0; }
};

template <class T>
int scan(T p) {
  int before = 0;
  T arr[2] = {p, p};
  int sum = 0;
  for (auto [ra, rb] : arr) {
    sum += ra + rb;
  }
  if (auto [ca, cb] = p) {
    sum += ca + cb;
  }
  int tail = before + sum;
  return tail;
}

int call_scan() { return scan(CondPair{1, 2}); }
";
    let (ast, _, _, diags) = parse_cpp_std(src, kiln_lex::Std::Cxx26, false);
    assert!(diags.is_empty(), "diags: {diags:?}");

    let fns = find_fns(&ast, "scan");
    assert_eq!(fns.len(), 2, "expected pattern + instantiation of scan");
    let pat = fns.iter().copied().find(|&f| ast.spec_info(f).is_none()).unwrap();
    let inst = fns.iter().copied().find(|&f| ast.spec_info(f).is_some()).unwrap();

    let expected = vec![
        ("before".to_owned(), Some(0)),
        ("arr".to_owned(), Some(1)),
        ("sum".to_owned(), Some(2)),
        ("<decomp:ra,rb>".to_owned(), Some(3)),
        ("<decomp:ca,cb>".to_owned(), Some(4)),
        ("tail".to_owned(), Some(5)),
    ];

    for (label, f) in [("pattern", pat), ("instantiation", inst)] {
        let mut user = Vec::new();
        for (name, d, idx) in fn_vars(&ast, f) {
            if ast.decls.get(d).has(DeclFlags::IMPLICIT)
                || name.starts_with("__range")
                || name.starts_with("__begin")
                || name.starts_with("__end")
            {
                assert_eq!(idx, None, "{label}: implicit var {name} must return None");
                continue;
            }
            if ast.decls.is_decomposition(d) {
                let bnames: Vec<String> = ast
                    .lists
                    .iter::<DeclId>(ast.decls.decomp_bindings(d).unwrap())
                    .map(|b| {
                        assert_eq!(ast.local_index(b), None);
                        decl_name(&ast, b)
                    })
                    .collect();
                user.push((format!("<decomp:{}>", bnames.join(",")), idx));
            } else {
                user.push((name, idx));
            }
        }
        assert_eq!(user, expected, "{label} mismatch");
    }
}

/// Returns `true` if `d` is the compiler-synthesized `auto&& [__u...]`
/// decomposition variable created by destructuring `template for`
/// (`[stmt.expand]/5.3`), identified by its binding name (`__u`, or empty
/// binding list when destructuring a 0-field struct).
fn is_synth_expansion_decomp(ast: &Ast, d: DeclId) -> bool {
    ast.decls.decomp_bindings(d).is_some_and(|l| {
        let mut it = ast.lists.iter::<DeclId>(l);
        match it.next() {
            None => true,
            Some(b) => decl_name(ast, b) == "__u",
        }
    })
}

/// Returns `true` if `d` is the unnamed `Var` object of a block-scope anonymous
/// union (`[class.union.anon]`).
fn is_anon_union_obj(ast: &Ast, d: DeclId) -> bool {
    let n = ast.decls.get(d);
    n.has(DeclFlags::IMPLICIT)
        && n.ty().and_then(|t| ast.types.as_record(t)).is_some_and(|r| {
            ast.decls.record(r).is_some_and(|rd| {
                rd.tag == kiln_ast::decl::TagKind::Union
                    && ast.decls.get(r).name() == kiln_ast::names::DeclName::EMPTY
            })
        })
}

/// Returns `true` if `f` is a non-instantiated user-written function or lambda
/// call operator (neither a template specialization nor an instantiated member
/// of a class template specialization nor an implicit special member).
fn is_non_instantiated_fn(ast: &Ast, f: DeclId) -> bool {
    if ast.spec_info(f).is_some() || ast.decls.get(f).has(DeclFlags::IMPLICIT) {
        return false;
    }
    let mut cur = ast.decls.get(f).ctx();
    while let Some(c) = cur {
        if ast.spec_info(c).is_some() {
            return false;
        }
        cur = ast.decls.get(c).ctx();
    }
    true
}

/// Collects all lambda init-capture `Var` `DeclId`s in `ast`.
fn all_init_capture_vars(ast: &Ast) -> std::collections::HashSet<DeclId> {
    let mut out = std::collections::HashSet::new();
    for i in 1..=ast.exprs.lambdas.len() {
        let id = kiln_ast::ids::LambdaId::new(i as u32);
        for cap in &ast.exprs.lambdas.get(id).captures {
            if cap.init
                && let Some(v) = cap.var
            {
                out.insert(v);
            }
        }
    }
    out
}

/// T1 (`[basic.scope.block]`, `[stmt.expand]`): for every function in `ast`,
/// maps `local_index -> declaration loc`; two variables sharing an index must
/// have the exact same declaration locus. Also asserts every non-anon-union
/// `IMPLICIT` var and every `[__u...]` expansion decomposition has `None`.
fn assert_local_index_invariants(ast: &Ast) {
    use std::collections::HashMap;

    for f in ast.decls.ids().filter(|&d| ast.decls.get(d).kind().is_function()) {
        let mut by_idx: HashMap<u32, kiln_source::Loc> = HashMap::new();
        for (name, d, idx) in fn_vars(ast, f) {
            let n = ast.decls.get(d);
            if n.has(DeclFlags::IMPLICIT) && !is_anon_union_obj(ast, d) {
                assert_eq!(
                    idx,
                    None,
                    "fn {}: implicit var '{name}' ({d:?}) must have local_index == None",
                    decl_name(ast, f)
                );
                continue;
            }
            if is_synth_expansion_decomp(ast, d) {
                assert!(
                    !n.has(DeclFlags::IMPLICIT),
                    "fn {}: [__u...] expansion decomp ({d:?}) must not carry DeclFlags::IMPLICIT",
                    decl_name(ast, f)
                );
                assert_eq!(
                    idx,
                    None,
                    "fn {}: [__u...] expansion decomp ({d:?}) must have local_index == None",
                    decl_name(ast, f)
                );
                continue;
            }
            let Some(i) = idx else { continue };
            let loc = n.loc();
            if let Some(&prev_loc) = by_idx.get(&i) {
                assert_eq!(
                    prev_loc,
                    loc,
                    "fn {}: duplicate local_index {i} at distinct loci {prev_loc:?} and {loc:?} (var '{name}')",
                    decl_name(ast, f)
                );
            } else {
                by_idx.insert(i, loc);
            }
        }
    }
}

/// T5 (`[basic.scope.block]`, `[dcl.struct.bind]`, `[except.handle]`,
/// `[class.union.anon]`): in every non-instantiated function of `ast`, every
/// user-written non-`extern` `Var` (named local, user decomposition whose first
/// binding is not `__u`, catch-handler variable, or block-scope anonymous union
/// object) has `Some(local_index)`.
fn assert_t5_completeness(ast: &Ast) {
    let init_caps = all_init_capture_vars(ast);
    for f in ast
        .decls
        .ids()
        .filter(|&d| ast.decls.get(d).kind().is_function() && is_non_instantiated_fn(ast, d))
    {
        for (name, d, idx) in fn_vars(ast, f) {
            let n = ast.decls.get(d);
            let is_extern = ast
                .decls
                .var(d)
                .is_some_and(|v| v.spec.storage() == kiln_ast::decl::VarStorage::Extern);
            if is_extern || init_caps.contains(&d) || is_synth_expansion_decomp(ast, d) {
                continue;
            }
            if n.has(DeclFlags::IMPLICIT) && !is_anon_union_obj(ast, d) {
                continue;
            }
            let is_handler = ast.decls.var(d).is_some_and(|v| v.spec.is_exception_var());
            let is_user_decomp = ast.decls.is_decomposition(d);
            let is_named = !name.is_empty();
            if is_named || is_user_decomp || is_handler || is_anon_union_obj(ast, d) {
                assert!(
                    idx.is_some(),
                    "T5 completeness: fn {} user-written var '{name}' ({d:?}) missing local_index",
                    decl_name(ast, f)
                );
            }
        }
    }
}

const DESTRUCTURING_TEMPLATE_FOR_SRC: &str = r"
struct P { int x; int y; };
struct Pair { int a; int b; };
struct TwoPairs { Pair first; Pair second; };

void ds() {
  int a0 = 0;
  P p{1, 2};
  template for (auto e : p) {
    int inner = e;
    (void)inner;
  }
  int z = a0;
  (void)z;
}

void ds_constexpr() {
  int a0 = 0;
  constexpr P p{1, 2};
  template for (constexpr auto e : p) {
    int inner = e;
    (void)inner;
  }
  int z = a0;
  (void)z;
}

void ds_sb() {
  int a0 = 0;
  TwoPairs p{{1, 2}, {3, 4}};
  template for (auto [m, n] : p) {
    int inner = m + n;
    (void)inner;
  }
  int z = a0;
  (void)z;
}

template <class T>
void dt() {
  int a0 = 0;
  T p{1, 2};
  template for (auto e : p) {
    int inner = e;
    (void)inner;
  }
  int z = a0;
  (void)z;
}
template void dt<P>();

template <class T>
void dt_sb() {
  int a0 = 0;
  T p{{1, 2}, {3, 4}};
  template for (auto [m, n] : p) {
    int inner = m + n;
    (void)inner;
  }
  int z = a0;
  (void)z;
}
template void dt_sb<TwoPairs>();
";

/// `[stmt.expand]`, `[dcl.struct.bind]`, `[basic.scope.block]`, `[temp.inst]`:
/// destructuring `template for` (`[stmt.expand]/5.3`) synthesizes an implicit
/// `auto&& [__u...]` decomposition variable which must return `local_index == None`
/// and never advance `next_local_index` or collide with user locals across
/// non-template and template instantiations, plain and structured-binding heads,
/// and `constexpr` destructuring expansions.
#[test]
fn destructuring_template_for_implicit_decomp_returns_none_with_no_collisions() {
    let (ast, _, _, diags) =
        parse_cpp_std(DESTRUCTURING_TEMPLATE_FOR_SRC, kiln_lex::Std::Cxx26, false);
    assert!(diags.is_empty(), "diags: {diags:?}");
    assert_local_index_invariants(&ast);
    assert_t5_completeness(&ast);

    let check_plain = |fn_id: DeclId, label: &str, expected_e: usize, expect_synth: usize| {
        let mut a0 = Vec::new();
        let mut p = Vec::new();
        let mut e = Vec::new();
        let mut inner = Vec::new();
        let mut z = Vec::new();
        let mut synth_decomp = 0usize;
        for (name, d, idx) in fn_vars(&ast, fn_id) {
            if is_synth_expansion_decomp(&ast, d) {
                assert!(
                    !ast.decls.get(d).has(DeclFlags::IMPLICIT),
                    "{label}: destructuring template-for [__u...] decomp must not be IMPLICIT"
                );
                assert_eq!(idx, None, "{label}: synthesized [__u...] decomp must have None");
                synth_decomp += 1;
                continue;
            }
            match name.as_str() {
                "a0" => a0.push(idx),
                "p" => p.push(idx),
                "e" => e.push(idx),
                "inner" => inner.push(idx),
                "z" => z.push(idx),
                other => panic!("{label}: unexpected local {other} ({idx:?})"),
            }
        }
        assert_eq!(synth_decomp, expect_synth, "{label}: synth [decomp __u] count");
        assert_eq!(a0, vec![Some(0)], "{label}: a0");
        assert_eq!(p, vec![Some(1)], "{label}: p");
        assert_eq!(e, vec![Some(2); expected_e], "{label}: e");
        assert_eq!(inner, vec![Some(3); expected_e], "{label}: inner");
        assert_eq!(z, vec![Some(4)], "{label}: z");
    };

    let check_sb = |fn_id: DeclId, label: &str, expected_head: usize, expect_synth: usize| {
        let mut a0 = Vec::new();
        let mut p = Vec::new();
        let mut user_decomp = Vec::new();
        let mut inner = Vec::new();
        let mut z = Vec::new();
        let mut synth_decomp = 0usize;
        for (name, d, idx) in fn_vars(&ast, fn_id) {
            if ast.decls.is_decomposition(d) {
                if is_synth_expansion_decomp(&ast, d) {
                    assert!(
                        !ast.decls.get(d).has(DeclFlags::IMPLICIT),
                        "{label}: [__u...] decomp must not be IMPLICIT"
                    );
                    assert_eq!(idx, None, "{label}: synthesized [__u...] decomp must have None");
                    synth_decomp += 1;
                } else {
                    user_decomp.push(idx);
                }
                continue;
            }
            match name.as_str() {
                "a0" => a0.push(idx),
                "p" => p.push(idx),
                "inner" => inner.push(idx),
                "z" => z.push(idx),
                other => panic!("{label}: unexpected local {other} ({idx:?})"),
            }
        }
        assert_eq!(synth_decomp, expect_synth, "{label}: synth [decomp __u] count");
        assert_eq!(a0, vec![Some(0)], "{label}: a0");
        assert_eq!(p, vec![Some(1)], "{label}: p");
        assert_eq!(user_decomp, vec![Some(2); expected_head], "{label}: user [m, n] decomp");
        assert_eq!(inner, vec![Some(3); expected_head], "{label}: inner");
        assert_eq!(z, vec![Some(4)], "{label}: z");
    };

    // (a) Non-template plain head (`ds` and `ds_constexpr`): pattern + 2 expansions = 3 copies.
    // `ds_constexpr` uses an automatic `constexpr` local, so `expansion_fallback` tries
    // `static constexpr` then falls back to automatic `constexpr` (2 implicit decompositions,
    // both returning `None`).
    check_plain(find_fns(&ast, "ds")[0], "ds", 3, 1);
    check_plain(find_fns(&ast, "ds_constexpr")[0], "ds_constexpr", 3, 2);

    // (b) Non-template structured-binding head (`ds_sb`): pattern + 2 expansions = 3 copies.
    check_sb(find_fns(&ast, "ds_sb")[0], "ds_sb", 3, 1);

    // (c) Template plain head (`dt` pattern + `dt<P>` instantiation).
    let dts = find_fns(&ast, "dt");
    assert_eq!(dts.len(), 2, "expected pattern + instantiation of dt");
    let dt_pat = dts.iter().copied().find(|&f| ast.spec_info(f).is_none()).unwrap();
    let dt_inst = dts.iter().copied().find(|&f| ast.spec_info(f).is_some()).unwrap();
    check_plain(dt_pat, "dt pattern", 1, 0);
    check_plain(dt_inst, "dt<P>", 2, 1);

    // (d) Template structured-binding head (`dt_sb` pattern + `dt_sb<TwoPairs>` instantiation).
    let dt_sbs = find_fns(&ast, "dt_sb");
    assert_eq!(dt_sbs.len(), 2, "expected pattern + instantiation of dt_sb");
    let dt_sb_pat = dt_sbs.iter().copied().find(|&f| ast.spec_info(f).is_none()).unwrap();
    let dt_sb_inst = dt_sbs.iter().copied().find(|&f| ast.spec_info(f).is_some()).unwrap();
    check_sb(dt_sb_pat, "dt_sb pattern", 1, 0);
    check_sb(dt_sb_inst, "dt_sb<TwoPairs>", 2, 1);
}

const ALL_SYNTHESIZED_LOCALS_SRC: &str = r"
namespace std {
  template <class T> struct tuple_size;
  template <unsigned long I, class T> struct tuple_element;
  template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
  template <class P = void> struct coroutine_handle {
    static coroutine_handle from_address(void*) noexcept { return {}; }
    void* address() const noexcept { return nullptr; }
    operator coroutine_handle<void>() const noexcept { return {}; }
  };
  struct suspend_never {
    bool await_ready() const noexcept { return true; }
    void await_suspend(coroutine_handle<>) const noexcept {}
    void await_resume() const noexcept {}
  };
}
struct Tup { int a; int b; };
template <> struct std::tuple_size<Tup> { static constexpr unsigned long value = 2; };
template <> struct std::tuple_element<0, Tup> { using type = int; };
template <> struct std::tuple_element<1, Tup> { using type = int; };
template <unsigned long I> int& get(Tup& t) {
  if constexpr (I == 0) return t.a; else return t.b;
}
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    std::suspend_never initial_suspend() { return {}; }
    std::suspend_never final_suspend() noexcept { return {}; }
    void return_value(int) {}
    void unhandled_exception() {}
  };
};
struct Plain { int x; int y; };
struct IterRange {
private:
  int data[2]{5, 6};
public:
  constexpr const int* begin() const { return data; }
  constexpr const int* end() const { return data + 2; }
};

int check_all(int arg) {
  int arr[2] = {1, 2};
  int sum = 0;
  for (int x : arr) { sum += x; }
  extern int block_ext;
  Tup t{3, 4};
  auto& [ta, tb] = t;
  sum += ta + tb;
  auto lam = [arg, ic = sum]() { return arg + ic; };
  sum += lam();
  constexpr IterRange ir{};
  template for (constexpr auto ce : ir) { sum += ce; }
  Plain pl{7, 8};
  template for (auto de : pl) { sum += de; }
  int after_all = sum;
  return after_all;
}

Task check_coro(int p) {
  int v0 = p + 1;
  int v1 = v0 + 1;
  co_return v1;
}
";

/// T4 (`[stmt.ranged]/1`, `[stmt.expand]/5`, `[dcl.struct.bind]/4`,
/// `[dcl.fct.def.coroutine]/13`, `[expr.prim.lambda.capture]/6`,
/// `[basic.link]`): every category of compiler-synthesized local variable
/// (`__range`/`__begin`/`__end`, iterating/destructuring `template for`
/// implicit variables including `[__u...]`, tuple-like per-binding holding
/// variables, coroutine `__promise`/param moves, lambda init-captures, and
/// block-scope `extern`) returns `local_index == None` and does not shift the
/// user locals around them.
#[test]
fn all_compiler_synthesized_locals_exist_and_return_none() {
    let (ast, _, _, diags) = parse_cpp_std(ALL_SYNTHESIZED_LOCALS_SRC, kiln_lex::Std::Cxx26, false);
    assert!(diags.is_empty(), "diags: {diags:?}");
    assert_local_index_invariants(&ast);
    assert_t5_completeness(&ast);

    let f = find_fns(&ast, "check_all")[0];
    let mut saw_rf_range = 0usize;
    let mut saw_rf_begin = 0usize;
    let mut saw_rf_end = 0usize;
    let mut saw_holding = 0usize;
    let mut saw_exp_iter = 0usize;
    let mut saw_exp_decomp = 0usize;
    let mut saw_block_ext = 0usize;
    let mut user_by_name: Vec<(String, Option<u32>)> = Vec::new();
    for (name, d, idx) in fn_vars(&ast, f) {
        if name.starts_with("__range") {
            assert_eq!(idx, None);
            saw_rf_range += 1;
        } else if name.starts_with("__begin") {
            assert_eq!(idx, None);
            saw_rf_begin += 1;
        } else if name.starts_with("__end") {
            assert_eq!(idx, None);
            saw_rf_end += 1;
        } else if name.starts_with("__iter") {
            assert_eq!(idx, None);
            saw_exp_iter += 1;
        } else if is_synth_expansion_decomp(&ast, d) {
            assert!(!ast.decls.get(d).has(DeclFlags::IMPLICIT));
            assert_eq!(idx, None);
            saw_exp_decomp += 1;
        } else if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
            assert_eq!(idx, None);
            saw_holding += 1;
        } else if name == "block_ext" {
            assert_eq!(idx, None);
            saw_block_ext += 1;
        } else if ast.decls.is_decomposition(d) {
            user_by_name.push(("<decomp:ta,tb>".to_owned(), idx));
        } else {
            user_by_name.push((name, idx));
        }
    }
    assert!(saw_rf_range >= 2, "expected implicit __range (range-for + iterating template-for)");
    assert!(saw_rf_begin >= 2, "expected implicit __begin (range-for + iterating template-for)");
    assert!(saw_rf_end >= 2, "expected implicit __end (range-for + iterating template-for)");
    assert!(saw_holding >= 2, "expected 2 tuple-like per-binding holding vars, got {saw_holding}");
    assert!(saw_exp_iter >= 2, "expected iterating expansion-statement __iter vars");
    assert_eq!(saw_exp_decomp, 1, "expected destructuring expansion-statement [__u...] decomp");
    assert_eq!(saw_block_ext, 1, "expected block-scope extern");

    // Verify user locals around all synthesized vars keep dense consecutive indices 0..=10
    // (expanded copies of `ce` and `de` share their pattern index 7 and 9).
    let expected_user: Vec<(String, Option<u32>)> = vec![
        ("arr".to_owned(), Some(0)),
        ("sum".to_owned(), Some(1)),
        ("x".to_owned(), Some(2)),
        ("t".to_owned(), Some(3)),
        ("<decomp:ta,tb>".to_owned(), Some(4)),
        ("lam".to_owned(), Some(5)),
        ("ir".to_owned(), Some(6)),
        ("ce".to_owned(), Some(7)),
        ("ce".to_owned(), Some(7)),
        ("ce".to_owned(), Some(7)),
        ("pl".to_owned(), Some(8)),
        ("de".to_owned(), Some(9)),
        ("de".to_owned(), Some(9)),
        ("de".to_owned(), Some(9)),
        ("after_all".to_owned(), Some(10)),
    ];
    assert_eq!(user_by_name, expected_user, "synthesized vars shifted user local indices");

    // Verify init-capture var (`ic`) exists and returns None.
    let mut saw_init_cap = 0usize;
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() == DeclKind::Var && decl_name(&ast, d) == "ic" {
            assert_eq!(ast.local_index(d), None, "init-capture var ic must return None");
            saw_init_cap += 1;
        }
    }
    assert_eq!(saw_init_cap, 1, "expected init-capture var ic");

    // Verify coroutine implicit vars (__promise / param move) exist and return None,
    // without shifting user locals v0=0, v1=1.
    let coro = find_fns(&ast, "check_coro")[0];
    let mut saw_coro_impl = 0usize;
    let mut coro_user = Vec::new();
    for (name, d, idx) in fn_vars(&ast, coro) {
        if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
            assert_eq!(idx, None, "coroutine implicit var must return None");
            saw_coro_impl += 1;
        } else {
            coro_user.push((name, idx));
        }
    }
    assert!(saw_coro_impl >= 1, "expected coroutine implicit vars");
    assert_eq!(coro_user, vec![("v0".to_owned(), Some(0)), ("v1".to_owned(), Some(1))]);
}

const T2_PATTERN_INST_SRC: &str = r"
struct Pair { int a; int b; };

template <class T, bool B>
int ft_all(T v) {
  int plain = int(v);
  static int st = 1;
  if (int i_init = 2; int i_cond = i_init) { (void)i_cond; }
  T arr[2] = {v, v};
  for (auto rf : arr) { plain += int(rf); }
  Pair p{plain, st};
  auto [sa, sb] = p;
  try {
    plain += sa + sb;
  } catch (int ex) {
    plain += ex;
  } catch (double) {}
  union { int ua; float ub; };
  ua = 5;
  if constexpr (B) {
    int branch_t = ua;
    plain += branch_t;
  } else {
    int branch_f = 9;
    plain += branch_f;
  }
  auto glam = [](auto x) {
    int g0 = int(x);
    static int gs = 2;
    if constexpr (sizeof(x) == sizeof(int)) {
      int gt = g0;
      g0 += gt;
    } else {
      int gf = gs;
      g0 += gf;
    }
    int gtail = g0;
    return gtail;
  };
  int tail = glam(1) + glam(1.0);
  return tail + plain;
}

template <class T>
struct Box {
  int mem(T v) {
    int m0 = int(v);
    static int ms = 3;
    if (int mi = 1; int mc = mi) { (void)mc; }
    T arr[1] = {v};
    for (auto mr : arr) { m0 += int(mr); }
    Pair p{m0, ms};
    auto [ma, mb] = p;
    try { m0 += ma + mb; } catch (int mex) { m0 += mex; }
    union { int mua; float mub; };
    mua = 4;
    if constexpr (sizeof(T) == 4) { int mt = mua; m0 += mt; } else { int mf = 1; m0 += mf; }
    int mtail = m0;
    return mtail;
  }
};

int run_glam_standalone() {
  auto top_glam = [](auto x) {
    int l0 = int(x);
    if constexpr (sizeof(x) == 4) { int lt = l0; l0 += lt; } else { int lf = 2; l0 += lf; }
    int ltail = l0;
    return ltail;
  };
  return top_glam(1) + top_glam(1LL);
}

int instantiate_all() {
  Box<int> bi;
  Box<long long> bl;
  return ft_all<int, true>(1) + ft_all<int, false>(2) + bi.mem(1) + bl.mem(2) + run_glam_standalone();
}
";

/// T2 (`[temp.inst]`, `[dcl.stc]`, `[stmt.pre]`, `[stmt.ranged]`,
/// `[dcl.struct.bind]`, `[except.handle]`, `[class.union.anon]`, `[stmt.if]/2`):
/// for function templates, class-template members, generic lambdas, and generic
/// lambdas nested inside a function template, every variable in an instantiation
/// has the exact same `Option<u32>` as the pattern variable at the same
/// declaration `loc`.
#[test]
fn t2_pattern_equals_instantiation_by_loc() {
    use std::collections::HashMap;

    let (ast, _, _, diags) = parse_cpp(T2_PATTERN_INST_SRC, false);
    assert!(diags.is_empty(), "diags: {diags:?}");
    assert_local_index_invariants(&ast);
    assert_t5_completeness(&ast);

    // Build loc -> Option<u32> from all non-instantiated (pattern) functions.
    let mut pat_by_loc: HashMap<kiln_source::Loc, Option<u32>> = HashMap::new();
    let mut checked_inst_vars = 0usize;
    for f in ast
        .decls
        .ids()
        .filter(|&d| ast.decls.get(d).kind().is_function() && is_non_instantiated_fn(&ast, d))
    {
        for (_, d, idx) in fn_vars(&ast, f) {
            let loc = ast.decls.get(d).loc();
            if loc.is_valid()
                && (!ast.decls.get(d).has(DeclFlags::IMPLICIT) || is_anon_union_obj(&ast, d))
            {
                pat_by_loc.insert(loc, idx);
            }
        }
    }
    // Every variable in every instantiated function whose declaration loc exists in a pattern
    // must carry the exact same Option<u32>.
    for f in ast
        .decls
        .ids()
        .filter(|&d| ast.decls.get(d).kind().is_function() && !is_non_instantiated_fn(&ast, d))
    {
        for (name, d, idx) in fn_vars(&ast, f) {
            if ast.decls.get(d).has(DeclFlags::IMPLICIT) && !is_anon_union_obj(&ast, d) {
                assert_eq!(idx, None);
                continue;
            }
            let loc = ast.decls.get(d).loc();
            if let Some(&pat_idx) = pat_by_loc.get(&loc) {
                assert_eq!(
                    idx,
                    pat_idx,
                    "T2 loc mismatch in fn {} for var '{name}' at {loc:?}: inst={idx:?} vs pat={pat_idx:?}",
                    decl_name(&ast, f)
                );
                checked_inst_vars += 1;
            }
        }
    }
    assert!(
        checked_inst_vars >= 40,
        "expected >= 40 instantiated vars checked against patterns, got {checked_inst_vars}"
    );
}

const T3_EXPANSION_SRC: &str = r"
struct Empty {};
struct One { int x; };
struct Three { int x; long y; short z; };

template <int N>
struct ConstRange {
  int data[N == 0 ? 1 : N]{};
  constexpr const int* begin() const { return data; }
  constexpr const int* end() const { return data + N; }
};

// Enumerating [stmt.expand]/5.1: 0, 1, 3 elements (non-template).
void enum_0() { int a = 0; template for (auto e : {}) { int t = e; (void)t; } int z = a; (void)z; }
void enum_1() { int a = 0; template for (auto e : {1}) { int t = e; (void)t; } int z = a; (void)z; }
void enum_3() { int a = 0; template for (auto e : {1, 2, 3}) { int t = e; (void)t; } int z = a; (void)z; }

// Iterating [stmt.expand]/5.2: 0, 1, 3 elements (non-template).
void iter_0() { int a = 0; constexpr ConstRange<0> r{}; template for (auto e : r) { int t = e; (void)t; } int z = a; (void)z; }
void iter_1() { int a = 0; constexpr ConstRange<1> r{}; template for (auto e : r) { int t = e; (void)t; } int z = a; (void)z; }
void iter_3() { int a = 0; constexpr ConstRange<3> r{}; template for (auto e : r) { int t = e; (void)t; } int z = a; (void)z; }

// Destructuring [stmt.expand]/5.3: 0, 1, 3 elements (non-template).
void dest_0() { int a = 0; Empty s{}; template for (auto e : s) { int t = e; (void)t; } int z = a; (void)z; }
void dest_1() { int a = 0; One s{1}; template for (auto e : s) { int t = e; (void)t; } int z = a; (void)z; }
void dest_3() { int a = 0; Three s{1, 2, 3}; template for (auto e : s) { int t = int(e); (void)t; } int z = a; (void)z; }

// Function templates + instantiations for all three forms (0, 1, 3 elements).
template <int... Ns>
void t_enum() {
  int a = 0;
  template for (auto e : {Ns...}) { int t = e; (void)t; }
  int z = a;
  (void)z;
}
template void t_enum<>();
template void t_enum<1>();
template void t_enum<1, 2, 3>();

template <int N>
void t_iter() {
  int a = 0;
  constexpr ConstRange<N> r{};
  template for (auto e : r) { int t = e; (void)t; }
  int z = a;
  (void)z;
}
template void t_iter<0>();
template void t_iter<1>();
template void t_iter<3>();

template <class S>
void t_dest() {
  int a = 0;
  S s{};
  template for (auto e : s) { int t = int(e); (void)t; }
  int z = a;
  (void)z;
}
template void t_dest<Empty>();
template void t_dest<One>();
template void t_dest<Three>();

// Nested template for (non-template).
void nested_exp() {
  int a = 0;
  template for (auto o : {1, 2}) {
    int mid = o;
    template for (auto i : {10, 20, 30}) {
      int leaf = mid + i;
      (void)leaf;
    }
  }
  int z = a;
  (void)z;
}
";

fn assert_t3_enum_shape(ast: &Ast, f: DeclId, label: &str, copies: usize) {
    let (mut va, mut ve, mut vt, mut vz) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (name, d, idx) in fn_vars(ast, f) {
        if ast.decls.get(d).has(DeclFlags::IMPLICIT) || is_synth_expansion_decomp(ast, d) {
            assert_eq!(idx, None);
            continue;
        }
        match name.as_str() {
            "a" => va.push(idx),
            "e" => ve.push(idx),
            "t" => vt.push(idx),
            "z" => vz.push(idx),
            other => panic!("{label}: unexpected local {other} ({idx:?})"),
        }
    }
    assert_eq!(va, vec![Some(0)], "{label}: a");
    assert_eq!(ve, vec![Some(1); copies], "{label}: e");
    assert_eq!(vt, vec![Some(2); copies], "{label}: t");
    assert_eq!(vz, vec![Some(3)], "{label}: z");
}

fn assert_t3_range_shape(ast: &Ast, f: DeclId, label: &str, range_name: &str, copies: usize) {
    let (mut va, mut vr, mut ve, mut vt, mut vz) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (name, d, idx) in fn_vars(ast, f) {
        if ast.decls.get(d).has(DeclFlags::IMPLICIT) || is_synth_expansion_decomp(ast, d) {
            assert_eq!(idx, None);
            continue;
        }
        if name == range_name {
            vr.push(idx);
        } else {
            match name.as_str() {
                "a" => va.push(idx),
                "e" => ve.push(idx),
                "t" => vt.push(idx),
                "z" => vz.push(idx),
                other => panic!("{label}: unexpected local {other} ({idx:?})"),
            }
        }
    }
    assert_eq!(va, vec![Some(0)], "{label}: a");
    assert_eq!(vr, vec![Some(1)], "{label}: {range_name}");
    assert_eq!(ve, vec![Some(2); copies], "{label}: e");
    assert_eq!(vt, vec![Some(3); copies], "{label}: t");
    assert_eq!(vz, vec![Some(4)], "{label}: z");
}

/// T3 (`[stmt.expand]/5.1`, `/5.2`, `/5.3`, `[temp.inst]`): `int a; template for
/// (auto e : ...) { int t; } int z;` with 0, 1, and 3 elements across all three
/// forms (enumerating, iterating, destructuring), both in non-template functions
/// and function templates + instantiations, plus nested `template for`: indices
/// of `a`, `e`, `t`, `z` are dense (`0..=3`), identical across 0/1/3 variants,
/// and every expanded copy of `e`/`t` shares its pattern's index.
#[test]
fn t3_expansion_zero_one_three_elements_all_forms_dense_no_shift() {
    let (ast, _, _, diags) = parse_cpp_std(T3_EXPANSION_SRC, kiln_lex::Std::Cxx26, false);
    assert!(diags.is_empty(), "diags: {diags:?}");
    assert_local_index_invariants(&ast);
    assert_t5_completeness(&ast);

    // Non-template: pattern (1) + N expanded copies.
    assert_t3_enum_shape(&ast, find_fns(&ast, "enum_0")[0], "enum_0", 1);
    assert_t3_enum_shape(&ast, find_fns(&ast, "enum_1")[0], "enum_1", 2);
    assert_t3_enum_shape(&ast, find_fns(&ast, "enum_3")[0], "enum_3", 4);

    assert_t3_range_shape(&ast, find_fns(&ast, "iter_0")[0], "iter_0", "r", 1);
    assert_t3_range_shape(&ast, find_fns(&ast, "iter_1")[0], "iter_1", "r", 2);
    assert_t3_range_shape(&ast, find_fns(&ast, "iter_3")[0], "iter_3", "r", 4);

    assert_t3_range_shape(&ast, find_fns(&ast, "dest_0")[0], "dest_0", "s", 1);
    assert_t3_range_shape(&ast, find_fns(&ast, "dest_1")[0], "dest_1", "s", 2);
    assert_t3_range_shape(&ast, find_fns(&ast, "dest_3")[0], "dest_3", "s", 4);

    // Templates: pattern has 1 copy; instantiations have 0, 1, 3 copies (in order).
    let te = find_fns(&ast, "t_enum");
    assert_eq!(te.len(), 4);
    assert_t3_enum_shape(&ast, te[0], "t_enum pattern", 1);
    assert_t3_enum_shape(&ast, te[1], "t_enum<>", 0);
    assert_t3_enum_shape(&ast, te[2], "t_enum<1>", 1);
    assert_t3_enum_shape(&ast, te[3], "t_enum<1,2,3>", 3);

    let ti = find_fns(&ast, "t_iter");
    assert_eq!(ti.len(), 4);
    assert_t3_range_shape(&ast, ti[0], "t_iter pattern", "r", 1);
    assert_t3_range_shape(&ast, ti[1], "t_iter<0>", "r", 0);
    assert_t3_range_shape(&ast, ti[2], "t_iter<1>", "r", 1);
    assert_t3_range_shape(&ast, ti[3], "t_iter<3>", "r", 3);

    let td = find_fns(&ast, "t_dest");
    assert_eq!(td.len(), 4);
    assert_t3_range_shape(&ast, td[0], "t_dest pattern", "s", 1);
    assert_t3_range_shape(&ast, td[1], "t_dest<Empty>", "s", 0);
    assert_t3_range_shape(&ast, td[2], "t_dest<One>", "s", 1);
    assert_t3_range_shape(&ast, td[3], "t_dest<Three>", "s", 3);

    // Nested template for: a=0, o=1 (pattern+2=3), mid=2 (3), i=3 (pattern+2*3=7), leaf=4 (7), z=5 (1).
    let ne = find_fns(&ast, "nested_exp")[0];
    let (mut va, mut vo, mut vmid, mut vi, mut vleaf, mut vz) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (name, d, idx) in fn_vars(&ast, ne) {
        if ast.decls.get(d).has(DeclFlags::IMPLICIT) || is_synth_expansion_decomp(&ast, d) {
            assert_eq!(idx, None);
            continue;
        }
        match name.as_str() {
            "a" => va.push(idx),
            "o" => vo.push(idx),
            "mid" => vmid.push(idx),
            "i" => vi.push(idx),
            "leaf" => vleaf.push(idx),
            "z" => vz.push(idx),
            other => panic!("nested_exp: unexpected local {other} ({idx:?})"),
        }
    }
    assert_eq!(va, vec![Some(0)]);
    assert_eq!(vo, vec![Some(1); 3]);
    assert_eq!(vmid, vec![Some(2); 3]);
    assert_eq!(vi, vec![Some(3); 7]);
    assert_eq!(vleaf, vec![Some(4); 7]);
    assert_eq!(vz, vec![Some(5)]);
}

/// T1 + T5 (`[basic.scope.block]`, `[stmt.expand]`, `[stmt.ranged]`,
/// `[dcl.struct.bind]`, `[except.handle]`, `[class.union.anon]`): every parser
/// local-variable path (including the `for (x : r)` error-recovery form in
/// `kiln_parse/src/stmt.rs`) sets `DeclSpec::from_parser`, producing `Some` in
/// non-instantiated functions with zero duplicate locus collisions.
#[test]
fn t5_completeness_including_for_range_identifier_recovery() {
    let src = r"
void recover_for_range() {
  int arr[2] = {1, 2};
  for (x : arr) {
    int inside = x;
    (void)inside;
  }
  int after = arr[0];
  (void)after;
}
";
    let (ast, _, _, diags) = parse_cpp(src, false);
    assert!(!diags.is_empty(), "expected recovery diagnostic for `for (x : arr)`");
    assert_local_index_invariants(&ast);
    assert_t5_completeness(&ast);

    let f = find_fns(&ast, "recover_for_range")[0];
    let user: Vec<(String, Option<u32>)> = fn_vars(&ast, f)
        .into_iter()
        .filter(|(_, d, _)| !ast.decls.get(*d).has(DeclFlags::IMPLICIT))
        .map(|(n, _, i)| (n, i))
        .collect();
    assert_eq!(
        user,
        vec![
            ("arr".to_owned(), Some(0)),
            ("x".to_owned(), Some(1)),
            ("inside".to_owned(), Some(2)),
            ("after".to_owned(), Some(3)),
        ]
    );
}
