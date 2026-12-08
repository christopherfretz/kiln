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

/// Checks that within every function in `ast`:
/// 1. Every compiler-synthesized (`DeclFlags::IMPLICIT`) `Var` that is not a
///    block-scope anonymous union object has `local_index == None`.
/// 2. No two user locals with different identities share the same `local_index`
///    (expansion copies of one pattern local share a name/binding list and are
///    grouped by identity; distinct locals such as `z` vs `[decomp __u]` or
///    `e` vs `inner` must never collide).
fn assert_local_index_invariants(ast: &Ast) {
    use std::collections::HashMap;

    for f in ast.decls.ids().filter(|&d| ast.decls.get(d).kind().is_function()) {
        let mut by_idx: HashMap<u32, (String, bool, Vec<String>)> = HashMap::new();
        for (name, d, idx) in fn_vars(ast, f) {
            let n = ast.decls.get(d);
            let is_anon_union_obj = n.has(DeclFlags::IMPLICIT)
                && n.ty().and_then(|t| ast.types.as_record(t)).is_some_and(|r| {
                    ast.decls.record(r).is_some_and(|rd| {
                        rd.tag == kiln_ast::decl::TagKind::Union
                            && ast.decls.get(r).name() == kiln_ast::names::DeclName::EMPTY
                    })
                });
            if n.has(DeclFlags::IMPLICIT) && !is_anon_union_obj {
                assert_eq!(
                    idx,
                    None,
                    "fn {}: implicit var '{name}' ({d:?}) must have local_index == None",
                    decl_name(ast, f)
                );
                continue;
            }
            let Some(i) = idx else { continue };
            let is_decomp = ast.decls.is_decomposition(d);
            let bnames: Vec<String> = if is_decomp {
                ast.decls
                    .decomp_bindings(d)
                    .map(|l| ast.lists.iter::<DeclId>(l).map(|b| decl_name(ast, b)).collect())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let key = (name, is_decomp, bnames);
            if let Some(prev) = by_idx.get(&i) {
                assert_eq!(
                    prev,
                    &key,
                    "fn {}: duplicate local_index {i} between {prev:?} and {key:?}",
                    decl_name(ast, f)
                );
            } else {
                by_idx.insert(i, key);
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

    let check_plain = |fn_id: DeclId, label: &str, expected_e: usize, expect_synth: usize| {
        let mut a0 = Vec::new();
        let mut p = Vec::new();
        let mut e = Vec::new();
        let mut inner = Vec::new();
        let mut z = Vec::new();
        let mut synth_decomp = 0usize;
        for (name, d, idx) in fn_vars(&ast, fn_id) {
            if ast.decls.is_decomposition(d) {
                assert!(
                    ast.decls.get(d).has(DeclFlags::IMPLICIT),
                    "{label}: destructuring template-for decomp must be IMPLICIT"
                );
                assert_eq!(idx, None, "{label}: implicit [decomp __u] must have None");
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
                if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
                    assert_eq!(idx, None, "{label}: implicit [decomp __u] must have None");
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
  Tup t{3, 4};
  auto& [ta, tb] = t;
  sum += ta + tb;
  auto lam = [arg, ic = sum]() { return arg + ic; };
  sum += lam();
  constexpr IterRange ir{};
  template for (constexpr auto ce : ir) { sum += ce; }
  Plain pl{7, 8};
  template for (auto de : pl) { sum += de; }
  return sum;
}

Task check_coro(int p) {
  int v = p + 1;
  co_return v;
}
";

/// `[stmt.ranged]`, `[dcl.struct.bind]`, `[dcl.fct.def.coroutine]`,
/// `[expr.prim.lambda.capture]`, `[stmt.expand]`: every category of
/// compiler-synthesized local variable (range-for `__range`/`__begin`/`__end`,
/// tuple-like per-binding holding vars, coroutine `__promise`/param copies,
/// lambda captures/init-captures, and iterating/destructuring `template for`
/// implicit variables) is created in the AST and returns `local_index == None`,
/// with zero duplicate user indices in any function.
#[test]
fn all_compiler_synthesized_locals_exist_and_return_none() {
    let (ast, _, _, diags) = parse_cpp_std(ALL_SYNTHESIZED_LOCALS_SRC, kiln_lex::Std::Cxx26, false);
    assert!(diags.is_empty(), "diags: {diags:?}");
    assert_local_index_invariants(&ast);

    let f = find_fns(&ast, "check_all")[0];
    let mut saw_rf_range = 0usize;
    let mut saw_rf_begin = 0usize;
    let mut saw_rf_end = 0usize;
    let mut saw_holding = 0usize;
    let mut saw_exp_iter = 0usize;
    let mut saw_exp_decomp = 0usize;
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
        } else if ast.decls.is_decomposition(d) && ast.decls.get(d).has(DeclFlags::IMPLICIT) {
            assert_eq!(idx, None);
            saw_exp_decomp += 1;
        } else if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
            assert_eq!(idx, None);
            saw_holding += 1;
        }
    }
    assert!(saw_rf_range >= 2, "expected implicit __range (range-for + iterating template-for)");
    assert!(saw_rf_begin >= 2, "expected implicit __begin (range-for + iterating template-for)");
    assert!(saw_rf_end >= 2, "expected implicit __end (range-for + iterating template-for)");
    assert!(saw_holding >= 2, "expected 2 tuple-like per-binding holding vars, got {saw_holding}");
    assert!(saw_exp_iter >= 2, "expected iterating expansion-statement __iter vars");
    assert_eq!(saw_exp_decomp, 1, "expected destructuring expansion-statement implicit decomp");

    // Verify init-capture var (`ic`) exists and returns None.
    let mut saw_init_cap = 0usize;
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() == DeclKind::Var && decl_name(&ast, d) == "ic" {
            assert_eq!(ast.local_index(d), None, "init-capture var ic must return None");
            saw_init_cap += 1;
        }
    }
    assert_eq!(saw_init_cap, 1, "expected init-capture var ic");

    // Verify coroutine implicit vars (__promise / param move) exist and return None.
    let coro = find_fns(&ast, "check_coro")[0];
    let mut saw_coro_impl = 0usize;
    for (_, d, idx) in fn_vars(&ast, coro) {
        if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
            assert_eq!(idx, None, "coroutine implicit var must return None");
            saw_coro_impl += 1;
        }
    }
    assert!(saw_coro_impl >= 1, "expected coroutine implicit vars");
}
