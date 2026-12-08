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

fn parse_cpp(src: &str, written_refs: bool) -> (Ast, SourceManager, FileId, Vec<String>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx20,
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
