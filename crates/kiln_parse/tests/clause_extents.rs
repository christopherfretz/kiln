//! Written extents of clauses (spec/ast.md §27, WP-3703): mem-initializer
//! lists, base-specifier lists, template argument lists, lambda capture lists,
//! and attribute specifiers (including dropped/unknown attributes), plus list
//! punctuation and removal checks verified with `clang++-19`.

use std::process::Command;
use std::sync::Arc;

use kiln_ast::clause_extents::{AttrSpecifierSyntax, AttrTarget};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{DeclId, ExprId, LambdaId, StmtId};
use kiln_ast::stmt::StmtKind;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::{LexOptions, Std};
use kiln_parse::clause_extent::{ByteRange, ClauseExtents};
use kiln_parse::{ConstexprLimits, ParseOptions, ParsedTu, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};

struct Parsed {
    sm: SourceManager,
    interner: Arc<Interner>,
    tu: ParsedTu,
    std: Std,
    main: FileId,
}

fn parse_clause(src: &str, std: Std, allow_errors: bool) -> Parsed {
    parse_with_extents(src, std, allow_errors, false)
}

fn parse_with_extents(src: &str, std: Std, allow_errors: bool, decl_extents: bool) -> Parsed {
    let sm = SourceManager::new();
    let main = sm.add_virtual("clause.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std,
        gnu: true,
        clause_extents: true,
        decl_extents,
        written_refs: true,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, main, &engine, target, &opts, ConstexprLimits::default());
    if !allow_errors {
        let errs: Vec<String> = sink
            .take()
            .iter()
            .filter(|d| d.level >= Level::Error)
            .map(|d| d.message.clone())
            .collect();
        assert!(errs.is_empty(), "unexpected errors: {errs:?}\n{src}");
    }
    drop(engine);
    Parsed { sm, interner, tu, std, main }
}

fn slice(p: &Parsed, r: ByteRange) -> &str {
    &p.sm.text(r.0)[r.1 as usize..r.2 as usize]
}

fn find_decls(p: &Parsed, kind: DeclKind, name: &str) -> Vec<DeclId> {
    let ast = &p.tu.ast;
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == kind
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .collect()
}

fn find_ctors(p: &Parsed, class_name: &str) -> Vec<DeclId> {
    let ast = &p.tu.ast;
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::CXXConstructor
                && ast.decls.function(d).is_some_and(|f| f.body.is_some())
                && ast.decls.get(d).ctx().is_some_and(|c| {
                    ast.decls
                        .get(c)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == class_name)
                })
        })
        .collect()
}

fn find_lambdas(p: &Parsed) -> Vec<LambdaId> {
    let ast = &p.tu.ast;
    let mut out = Vec::new();
    for i in 1..=ast.exprs.len() {
        let e = ExprId::new(i as u32);
        if ast.exprs.get(e).kind() == ExprKind::LambdaExpr {
            out.push(ast.exprs.lambda_id(e));
        }
    }
    out
}

fn view(p: &Parsed) -> ClauseExtents<'_> {
    ClauseExtents::new(&p.tu.ast, &p.sm, &p.interner, LexOptions::new(p.std))
}

fn delete_range(src: &str, lo: u32, hi: u32) -> String {
    let mut out = String::with_capacity(src.len());
    out.push_str(&src[..lo as usize]);
    out.push_str(&src[hi as usize..]);
    out
}

fn clang_accepts(src: &str, std: &str) {
    let out = Command::new("clang++-19")
        .args(["-x", "c++", &format!("-std={std}"), "-fsyntax-only", "-Wno-everything", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write as _;
            child.stdin.as_mut().unwrap().write_all(src.as_bytes())?;
            child.wait_with_output()
        })
        .expect("run clang++-19");
    assert!(
        out.status.success(),
        "clang++-19 rejected rewritten source:\n--- SOURCE ---\n{src}\n--- STDERR ---\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn brief_example_shape() {
    let src = r"
struct B { B(int); }; struct C {};
struct D : public B, virtual C {
  int m;
  D() : B(1), m{2} {}
};
template <class T, int N> struct A {};
A<int, 3> a;
void f(int x) { auto l = [=, &x, y = 1] { return y; }; }
[[nodiscard, gnu::pure]] int g();
";
    let p = parse_clause(src, Std::Cxx20, false);
    let cx = view(&p);

    // Base-specifier list on D.
    let d_cls = *find_decls(&p, DeclKind::CXXRecord, "D").last().expect("D");
    assert_eq!(slice(&p, cx.base_colon_range(d_cls).unwrap()), ":");
    assert_eq!(cx.base_count(d_cls), 2);
    assert_eq!(slice(&p, cx.base_range(d_cls, 0).unwrap()), "public B");
    assert_eq!(slice(&p, cx.base_comma_range(d_cls, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.base_range(d_cls, 1).unwrap()), "virtual C");
    assert_eq!(cx.base_comma_range(d_cls, 1), None);

    // Mem-initializer list on D::D().
    let ctor = find_ctors(&p, "D")[0];
    assert_eq!(slice(&p, cx.mem_init_colon_range(ctor).unwrap()), ":");
    assert_eq!(cx.mem_init_count(ctor), 2);
    assert_eq!(slice(&p, cx.mem_init_range(ctor, 0).unwrap()), "B(1)");
    assert_eq!(slice(&p, cx.mem_init_comma_range(ctor, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.mem_init_range(ctor, 1).unwrap()), "m{2}");
    assert_eq!(cx.mem_init_comma_range(ctor, 1), None);

    // Template argument list of A<int, 3>.
    let a_pos = src.find("A<int, 3>").unwrap() as u32;
    let a_loc = p.sm.loc(p.main, a_pos);
    let tid = cx.template_args_at_name(a_loc).expect("A<int, 3> by name");
    assert_eq!(slice(&p, cx.template_arg_langle_range(tid).unwrap()), "<");
    assert_eq!(slice(&p, cx.template_arg_rangle_range(tid).unwrap()), ">");
    assert_eq!(cx.template_arg_count(tid), 2);
    assert_eq!(slice(&p, cx.template_arg_range(tid, 0).unwrap()), "int");
    assert_eq!(slice(&p, cx.template_arg_comma_range(tid, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.template_arg_range(tid, 1).unwrap()), "3");
    assert_eq!(cx.template_arg_comma_range(tid, 1), None);

    // Lambda capture list [=, &x, y = 1].
    let lam = find_lambdas(&p)[0];
    assert_eq!(slice(&p, cx.lambda_lbracket_range(lam).unwrap()), "[");
    assert_eq!(slice(&p, cx.lambda_rbracket_range(lam).unwrap()), "]");
    assert_eq!(slice(&p, cx.lambda_default_range(lam).unwrap()), "=");
    assert_eq!(slice(&p, cx.lambda_default_comma_range(lam).unwrap()), ",");
    assert_eq!(cx.lambda_capture_count(lam), 2);
    assert_eq!(slice(&p, cx.lambda_capture_range(lam, 0).unwrap()), "&x");
    assert_eq!(slice(&p, cx.lambda_capture_comma_range(lam, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.lambda_capture_range(lam, 1).unwrap()), "y = 1");
    assert_eq!(cx.lambda_capture_comma_range(lam, 1), None);

    // Attributes [[nodiscard, gnu::pure]] on g().
    let g_fn = find_decls(&p, DeclKind::Function, "g")[0];
    let specs = cx.attr_specifiers_of_decl(g_fn);
    assert_eq!(specs.len(), 1);
    let sp = specs[0];
    assert_eq!(cx.attr_specifier_syntax(sp), Some(AttrSpecifierSyntax::Cxx11));
    assert_eq!(slice(&p, cx.attr_specifier_range(sp).unwrap()), "[[nodiscard, gnu::pure]]");
    assert_eq!(cx.attr_item_count(sp), 2);
    assert_eq!(slice(&p, cx.attr_item_range(sp, 0).unwrap()), "nodiscard");
    assert_eq!(slice(&p, cx.attr_item_comma_range(sp, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.attr_item_range(sp, 1).unwrap()), "gnu::pure");
    assert_eq!(cx.attr_item_comma_range(sp, 1), None);
}

#[test]
fn mem_initializers_delegating_pack_qualified_and_instantiated() {
    let src = r"
namespace n { struct B { int v; B(int x) : v(x) {} }; }
struct E { int e = 7; };
struct Del : n::B, E {
  int k;
  Del(int a) : n::B(a), k{a + 1} {}
  Del() : Del(42) {}
};
struct P1 { P1(int) {} };
struct P2 { P2(int) {} };
template <class... Bs>
struct PackD : Bs... {
  int z;
  template <class... Args>
  PackD(Args... args) : Bs(args)..., z(9) {}
};
PackD<P1, P2> make_pack() { return PackD<P1, P2>(1, 2); }
template <class T>
struct TmplCtor {
  T a;
  int b;
  TmplCtor(T x) : a(x), b{1} {}
};
int use() {
  TmplCtor<int> x(1);
  TmplCtor<long> y(2L);
  return x.a + int(y.a);
}
";
    let p = parse_clause(src, Std::Cxx20, false);
    let cx = view(&p);

    // Del: qualified base + implicit E initializer + delegating constructor.
    let del_ctors = find_ctors(&p, "Del");
    assert_eq!(del_ctors.len(), 2);
    let (c_norm, c_del) = (del_ctors[0], del_ctors[1]);
    assert_eq!(slice(&p, cx.mem_init_colon_range(c_norm).unwrap()), ":");
    assert_eq!(slice(&p, cx.mem_init_range(c_norm, 0).unwrap()), "n::B(a)");
    assert_eq!(slice(&p, cx.mem_init_comma_range(c_norm, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.mem_init_range(c_norm, 1).unwrap()), "k{a + 1}");
    // Implicit CtorInit for E must return None.
    let inits: Vec<_> = p.tu.ast.ctor_inits(c_norm).collect();
    assert!(inits.iter().any(|ci| !ci.is_written() && cx.mem_init_for_range(c_norm, ci).is_none()));
    assert_eq!(inits.iter().filter_map(|ci| cx.mem_init_for_range(c_norm, ci)).count(), 2);
    // Delegating constructor Del() : Del(42) {}.
    assert_eq!(slice(&p, cx.mem_init_colon_range(c_del).unwrap()), ":");
    assert_eq!(cx.mem_init_count(c_del), 1);
    assert_eq!(slice(&p, cx.mem_init_range(c_del, 0).unwrap()), "Del(42)");
    assert_eq!(cx.mem_init_comma_range(c_del, 0), None);

    // Pack expansion Bs(args)... in pattern and instantiated PackD<P1, P2>.
    let pack_ctors = find_ctors(&p, "PackD");
    assert!(pack_ctors.len() >= 2, "pattern + instantiation");
    let pat_pack =
        pack_ctors.iter().copied().find(|&c| p.tu.ast.instantiated_from(c).is_none()).unwrap();
    assert_eq!(slice(&p, cx.mem_init_range(pat_pack, 0).unwrap()), "Bs(args)...");
    assert_eq!(slice(&p, cx.mem_init_comma_range(pat_pack, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.mem_init_range(pat_pack, 1).unwrap()), "z(9)");
    let inst_pack =
        pack_ctors.iter().copied().find(|&c| p.tu.ast.instantiated_from(c).is_some()).unwrap();
    // Both expanded bases map to `Bs(args)...`, and written_index 2 maps to `z(9)`.
    assert_eq!(slice(&p, cx.mem_init_range(inst_pack, 0).unwrap()), "Bs(args)...");
    assert_eq!(slice(&p, cx.mem_init_range(inst_pack, 1).unwrap()), "Bs(args)...");
    assert_eq!(slice(&p, cx.mem_init_range(inst_pack, 2).unwrap()), "z(9)");

    // TmplCtor instantiated twice (int and long): both specializations reach pattern extents.
    let tmpl_ctors = find_ctors(&p, "TmplCtor");
    let specs: Vec<_> =
        tmpl_ctors.into_iter().filter(|&c| p.tu.ast.instantiated_from(c).is_some()).collect();
    assert_eq!(specs.len(), 2);
    for c in specs {
        assert_eq!(slice(&p, cx.mem_init_colon_range(c).unwrap()), ":");
        assert_eq!(slice(&p, cx.mem_init_range(c, 0).unwrap()), "a(x)");
        assert_eq!(slice(&p, cx.mem_init_comma_range(c, 0).unwrap()), ",");
        assert_eq!(slice(&p, cx.mem_init_range(c, 1).unwrap()), "b{1}");
    }
}

#[test]
fn base_specifiers_orders_attrs_dependent_and_pack() {
    let src = r"
struct B1 {};
struct B2 {};
struct B3 {};
struct Orders : public virtual B1, virtual public B2, [[deprecated]] B3 {};
struct Wrap { using type = B1; };
template <class T, class... Bs>
struct Dep : T::type, Bs... {};
Dep<Wrap, B2, B3> inst;
";
    let p = parse_clause(src, Std::Cxx20, false);
    let cx = view(&p);

    let orders = *find_decls(&p, DeclKind::CXXRecord, "Orders").last().unwrap();
    assert_eq!(slice(&p, cx.base_colon_range(orders).unwrap()), ":");
    assert_eq!(cx.base_count(orders), 3);
    assert_eq!(slice(&p, cx.base_range(orders, 0).unwrap()), "public virtual B1");
    assert_eq!(slice(&p, cx.base_comma_range(orders, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.base_range(orders, 1).unwrap()), "virtual public B2");
    assert_eq!(slice(&p, cx.base_comma_range(orders, 1).unwrap()), ",");
    assert_eq!(slice(&p, cx.base_range(orders, 2).unwrap()), "[[deprecated]] B3");
    assert_eq!(cx.base_comma_range(orders, 2), None);
    // Attribute on base 2 appertains to Base(orders, 2).
    let b2_attrs = cx.attr_specifiers_of_base(orders, 2);
    assert_eq!(b2_attrs.len(), 1);
    assert_eq!(slice(&p, cx.attr_specifier_range(b2_attrs[0]).unwrap()), "[[deprecated]]");

    // Dep pattern + Dep<Wrap, B2, B3> instantiation.
    let deps = find_decls(&p, DeclKind::CXXRecord, "Dep");
    let pat = deps.iter().copied().find(|&d| p.tu.ast.spec_info(d).is_none()).unwrap();
    let inst = deps.iter().copied().find(|&d| p.tu.ast.spec_info(d).is_some()).unwrap();
    assert_eq!(slice(&p, cx.base_range(pat, 0).unwrap()), "T::type");
    assert_eq!(slice(&p, cx.base_comma_range(pat, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.base_range(pat, 1).unwrap()), "Bs...");
    assert_eq!(slice(&p, cx.base_colon_range(inst).unwrap()), ":");
    assert_eq!(slice(&p, cx.base_range(inst, 0).unwrap()), "T::type");
    assert_eq!(slice(&p, cx.base_range(inst, 1).unwrap()), "Bs...");
    assert_eq!(slice(&p, cx.base_range(inst, 2).unwrap()), "Bs...");
}

#[test]
fn template_arguments_split_greater_pack_ttp_and_default() {
    let src = r"
template <class T, class U = int> struct Box {};
template <template <class, class> class TT, class... Ts> struct Hold {
  using t = Box<Ts...>;
};
template <class T> int fn(T) { return 0; }
template <class T> int call_fn(T x) { return fn<T>(x); }
template <class T> struct Spec {};
template <class T> struct Spec<T*> {};
template <> struct Spec<int> {};

Box<Box<int>> nested;
Hold<Box, char, double> h;
Box<short> with_default;
int v = call_fn<int>(1);
";
    let p = parse_clause(src, Std::Cxx20, false);
    let cx = view(&p);

    // Nested `Box<Box<int>>`: each half of `>>` has its own 1-byte `>` range.
    let outer_off = src.find("Box<Box<int>>").unwrap() as u32;
    let inner_off = outer_off + 4;
    let outer_id = cx.template_args_at_name(p.sm.loc(p.main, outer_off)).expect("outer Box");
    let inner_id = cx.template_args_at_name(p.sm.loc(p.main, inner_off)).expect("inner Box");
    let inner_gt = cx.template_arg_rangle_range(inner_id).unwrap();
    let outer_gt = cx.template_arg_rangle_range(outer_id).unwrap();
    assert_eq!(slice(&p, inner_gt), ">");
    assert_eq!(slice(&p, outer_gt), ">");
    assert_eq!(inner_gt.2, outer_gt.1, "split `>>` halves must be adjacent 1-byte ranges");
    assert_eq!(slice(&p, cx.template_arg_range(outer_id, 0).unwrap()), "Box<int>");
    assert_eq!(slice(&p, cx.template_arg_range(inner_id, 0).unwrap()), "int");

    // Pack argument `Box<Ts...>`.
    let pack_off = src.find("Box<Ts...>").unwrap() as u32;
    let pack_id = cx.template_args_at_name(p.sm.loc(p.main, pack_off)).expect("Box<Ts...>");
    assert_eq!(cx.template_arg_count(pack_id), 1);
    assert_eq!(slice(&p, cx.template_arg_range(pack_id, 0).unwrap()), "Ts...");

    // Template template argument `Hold<Box, char, double>`.
    let hold_off = src.find("Hold<Box, char, double>").unwrap() as u32;
    let hold_id = cx.template_args_at_name(p.sm.loc(p.main, hold_off)).expect("Hold");
    assert_eq!(cx.template_arg_count(hold_id), 3);
    assert_eq!(slice(&p, cx.template_arg_range(hold_id, 0).unwrap()), "Box");
    assert_eq!(slice(&p, cx.template_arg_comma_range(hold_id, 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.template_arg_range(hold_id, 1).unwrap()), "char");
    assert_eq!(slice(&p, cx.template_arg_comma_range(hold_id, 1).unwrap()), ",");
    assert_eq!(slice(&p, cx.template_arg_range(hold_id, 2).unwrap()), "double");

    // Default argument `Box<short>`: only index 0 exists; index 1 (default `int`) is None.
    let def_off = src.find("Box<short>").unwrap() as u32;
    let def_id = cx.template_args_at_name(p.sm.loc(p.main, def_off)).expect("Box<short>");
    assert_eq!(cx.template_arg_count(def_id), 1);
    assert_eq!(slice(&p, cx.template_arg_range(def_id, 0).unwrap()), "short");
    assert_eq!(cx.template_arg_range(def_id, 1), None);

    // Reached from ExprId (including rebuilt expression in instantiation of `call_fn<int>`).
    let mut expr_targs = Vec::new();
    for i in 1..=p.tu.ast.exprs.len() {
        let e = ExprId::new(i as u32);
        if let Some(tid) = cx.template_args_of_expr(e) {
            let a0 = slice(&p, cx.template_arg_range(tid, 0).unwrap()).to_owned();
            expr_targs.push(a0);
        }
    }
    assert!(
        expr_targs.iter().filter(|a| a.as_str() == "T").count() >= 2,
        "pattern + instantiated fn<T>: {expr_targs:?}"
    );
    assert!(expr_targs.iter().any(|a| a == "int"), "call_fn<int>: {expr_targs:?}");

    // Reached from DeclId (partial `Spec<T*>` and explicit `Spec<int>`).
    let spec_decls = find_decls(&p, DeclKind::CXXRecord, "Spec");
    let mut decl_args = Vec::new();
    for d in spec_decls {
        if let Some(tid) = cx.template_args_of_decl(d) {
            decl_args.push(slice(&p, cx.template_arg_range(tid, 0).unwrap()).to_owned());
        }
    }
    assert!(decl_args.iter().any(|a| a == "T*"), "{decl_args:?}");
    assert!(decl_args.iter().any(|a| a == "int"), "{decl_args:?}");
}

#[test]
fn lambda_captures_all_forms_and_implicit_is_none() {
    let src = r"
namespace std { template <class T> T&& move(T& x) { return static_cast<T&&>(x); } }
struct S {
  int k = 1;
  void run(int a, int y) {
    auto l1 = [&] { return a + k; };
    auto l2 = [=, this] { return k + a; };
    auto l3 = [*this] { return k; };
    auto l4 = [x = std::move(y)] { return x; };
    (void)l1; (void)l2; (void)l3; (void)l4;
  }
};
template <class... Ts>
auto pack_lam(Ts... xs) {
  return [...ys = xs] { return sizeof...(ys); };
}
int use() { return int(pack_lam(1, 2)()); }
";
    let p = parse_clause(src, Std::Cxx20, false);
    let cx = view(&p);

    let lambdas = find_lambdas(&p);
    // l1: [&] — implicit captures of `a` and `this` have no written capture entry!
    let l1 = lambdas[0];
    assert_eq!(slice(&p, cx.lambda_default_range(l1).unwrap()), "&");
    assert_eq!(cx.lambda_default_comma_range(l1), None);
    assert_eq!(cx.lambda_capture_count(l1), 0);
    assert_eq!(cx.lambda_capture_range(l1, 0), None);
    assert!(p.tu.ast.exprs.lambdas.get(l1).captures.iter().any(|c| c.implicit));

    // l2: [=, this]
    let l2 = lambdas[1];
    assert_eq!(slice(&p, cx.lambda_default_range(l2).unwrap()), "=");
    assert_eq!(slice(&p, cx.lambda_default_comma_range(l2).unwrap()), ",");
    assert_eq!(cx.lambda_capture_count(l2), 1);
    assert_eq!(slice(&p, cx.lambda_capture_range(l2, 0).unwrap()), "this");

    // l3: [*this]
    let l3 = lambdas[2];
    assert_eq!(cx.lambda_default_range(l3), None);
    assert_eq!(cx.lambda_capture_count(l3), 1);
    assert_eq!(slice(&p, cx.lambda_capture_range(l3, 0).unwrap()), "*this");

    // l4: [x = std::move(y)]
    let l4 = lambdas[3];
    assert_eq!(cx.lambda_capture_count(l4), 1);
    assert_eq!(slice(&p, cx.lambda_capture_range(l4, 0).unwrap()), "x = std::move(y)");

    // pack_lam pattern + instantiated pack_lam<int, int>: `[...ys = xs]`
    assert!(lambdas.len() >= 6, "4 in S::run + pattern + instantiated pack_lam");
    for &lam in &lambdas[4..] {
        assert_eq!(slice(&p, cx.lambda_lbracket_range(lam).unwrap()), "[");
        assert_eq!(slice(&p, cx.lambda_rbracket_range(lam).unwrap()), "]");
        assert!(cx.lambda_capture_count(lam) >= 1);
        assert_eq!(slice(&p, cx.lambda_capture_range(lam, 0).unwrap()), "...ys = xs");
    }
}

#[test]
fn attributes_all_syntaxes_targets_and_unknown() {
    let src = r"
[[nodiscard, gnu::pure]] int f1();
__attribute__((unused, noinline)) void f2() {}
struct alignas(8) Aligned { int x; };
[[my_unknown_attr(1, 2)]] int f3();
int * [[my_ptr_attr]] p = 0;
int f4(bool c) {
  if (c) [[likely]] return 1;
  return 0;
}
";
    let p = parse_clause(src, Std::Cxx20, false);
    let cx = view(&p);

    // 1. [[nodiscard, gnu::pure]] on f1.
    let f1 = find_decls(&p, DeclKind::Function, "f1")[0];
    let s1 = cx.attr_specifiers_of_decl(f1);
    assert_eq!(s1.len(), 1);
    assert_eq!(slice(&p, cx.attr_specifier_range(s1[0]).unwrap()), "[[nodiscard, gnu::pure]]");
    assert!(cx.attr_item_id(s1[0], 0).is_some());
    assert!(cx.attr_item_id(s1[0], 1).is_some());
    assert_eq!(cx.attr_of_id(cx.attr_item_id(s1[0], 1).unwrap()), Some((s1[0], 1)));

    // 2. __attribute__((unused, noinline)) on f2.
    let f2 = find_decls(&p, DeclKind::Function, "f2")[0];
    let s2 = cx.attr_specifiers_of_decl(f2);
    assert_eq!(s2.len(), 1);
    assert_eq!(cx.attr_specifier_syntax(s2[0]), Some(AttrSpecifierSyntax::Gnu));
    assert_eq!(
        slice(&p, cx.attr_specifier_range(s2[0]).unwrap()),
        "__attribute__((unused, noinline))"
    );
    assert_eq!(slice(&p, cx.attr_item_range(s2[0], 0).unwrap()), "unused");
    assert_eq!(slice(&p, cx.attr_item_comma_range(s2[0], 0).unwrap()), ",");
    assert_eq!(slice(&p, cx.attr_item_range(s2[0], 1).unwrap()), "noinline");
    assert_eq!(cx.attr_item_comma_range(s2[0], 1), None);

    // 3. alignas(8) on Aligned.
    let aligned = *find_decls(&p, DeclKind::CXXRecord, "Aligned").last().unwrap();
    let s3 = cx.attr_specifiers_of_decl(aligned);
    assert_eq!(s3.len(), 1);
    assert_eq!(cx.attr_specifier_syntax(s3[0]), Some(AttrSpecifierSyntax::Alignas));
    assert_eq!(slice(&p, cx.attr_specifier_range(s3[0]).unwrap()), "alignas(8)");
    assert_eq!(slice(&p, cx.attr_item_range(s3[0], 0).unwrap()), "alignas(8)");

    // 4. Unknown attribute [[my_unknown_attr(1, 2)]] dropped by sema (attr_item_id == None)
    //    yet still recorded with exact extent and bound to f3!
    let f3 = find_decls(&p, DeclKind::Function, "f3")[0];
    let s4 = cx.attr_specifiers_of_decl(f3);
    assert_eq!(s4.len(), 1);
    assert_eq!(slice(&p, cx.attr_specifier_range(s4[0]).unwrap()), "[[my_unknown_attr(1, 2)]]");
    assert_eq!(slice(&p, cx.attr_item_range(s4[0], 0).unwrap()), "my_unknown_attr(1, 2)");
    assert_eq!(cx.attr_item_id(s4[0], 0), None);
    assert!(p.tu.ast.attrs.has_dropped(f3));

    // 5. Declarator-part attribute `int * [[my_ptr_attr]] p = 0;`.
    let p_var = find_decls(&p, DeclKind::Var, "p")[0];
    let s5 = cx.attr_specifiers_of_decl(p_var);
    assert_eq!(s5.len(), 1);
    assert_eq!(slice(&p, cx.attr_specifier_range(s5[0]).unwrap()), "[[my_ptr_attr]]");
    assert_eq!(cx.attr_item_id(s5[0], 0), None);
    assert!(matches!(
        cx.attr_specifier_target(s5[0]),
        Some(AttrTarget::DeclaratorPart { decl: Some(d), .. }) if d == p_var
    ));

    // 6. Statement attribute `[[likely]]`.
    let attr_stmt = (1..=p.tu.ast.stmts.len())
        .map(|i| StmtId::new(i as u32))
        .find(|&s| p.tu.ast.stmts.get(s).kind() == StmtKind::AttributedStmt)
        .expect("AttributedStmt");
    let s6 = cx.attr_specifiers_of_stmt(attr_stmt);
    assert_eq!(s6.len(), 1);
    assert_eq!(slice(&p, cx.attr_specifier_range(s6[0]).unwrap()), "[[likely]]");
    assert_eq!(slice(&p, cx.attr_item_range(s6[0], 0).unwrap()), "likely");
}

#[test]
fn dropped_gnu_attribute_keeps_its_extent_but_no_id() {
    let p = parse_clause(
        "__attribute__((unused, my_unknown_attr(1, 2), noinline)) void f() {}",
        Std::Cxx20,
        false,
    );
    let cx = view(&p);
    let f = find_decls(&p, DeclKind::Function, "f")[0];
    let spec = cx.attr_specifiers_of_decl(f)[0];
    assert_eq!(slice(&p, cx.attr_item_range(spec, 1).unwrap()), "my_unknown_attr(1, 2)");
    assert_eq!(cx.attr_item_id(spec, 1), None);
    assert!(p.tu.ast.attrs.has_dropped(f));
    for i in [0, 2] {
        assert_eq!(cx.attr_of_id(cx.attr_item_id(spec, i).unwrap()), Some((spec, i)));
    }
}

#[test]
fn macro_clauses_each_kind() {
    let src = r"
#define COMMA ,
#define WHOLE_BASES : public B1, public B2
#define BASE_ARG(b) : b, public B2
#define WHOLE_INITS : a(1), b(2)
#define INIT_ARG(x) : x, b(2)
#define WHOLE_TARGS <int, 3>
#define TARG_ARG(t) <t, 3>
#define WHOLE_CAPS [=, &x]
#define CAP_ARG(c) [=, c]
#define WHOLE_ATTR [[nodiscard, gnu::pure]]
#define ATTR_ARG(a) [[a, gnu::pure]]

struct B1 {}; struct B2 {};
struct M1 WHOLE_BASES {};
struct M2 BASE_ARG(public B1) {};
struct M3 : public B1 COMMA public B2 {};

struct MI1 { int a, b; MI1() WHOLE_INITS {} };
struct MI2 { int a, b; MI2() INIT_ARG(a(1)) {} };
struct MI3 { int a, b; MI3() : a(1) COMMA b(2) {} };

template <class T, int N> struct A {};
A WHOLE_TARGS ta1;
A TARG_ARG(int) ta2;
A<int COMMA 3> ta3;

void ml(int x) {
  auto l1 = WHOLE_CAPS { return x; };
  auto l2 = CAP_ARG(&x) { return x; };
  auto l3 = [= COMMA &x] { return x; };
  (void)l1; (void)l2; (void)l3;
}

WHOLE_ATTR int ma1();
ATTR_ARG(nodiscard) int ma2();
[[nodiscard COMMA gnu::pure]] int ma3();
";
    let p = parse_clause(src, Std::Cxx20, false);
    let cx = view(&p);

    // Bases: whole-macro elements are part of macro body -> None; arg -> "public B1"; COMMA -> "COMMA".
    let m1 = *find_decls(&p, DeclKind::CXXRecord, "M1").last().unwrap();
    assert_eq!(cx.base_range(m1, 0), None);
    let m2 = *find_decls(&p, DeclKind::CXXRecord, "M2").last().unwrap();
    assert_eq!(slice(&p, cx.base_range(m2, 0).unwrap()), "public B1");
    let m3 = *find_decls(&p, DeclKind::CXXRecord, "M3").last().unwrap();
    assert_eq!(slice(&p, cx.base_range(m3, 0).unwrap()), "public B1");
    assert_eq!(slice(&p, cx.base_comma_range(m3, 0).unwrap()), "COMMA");
    assert_eq!(slice(&p, cx.base_range(m3, 1).unwrap()), "public B2");

    // Mem-inits: whole-macro -> None; arg -> "a(1)"; COMMA -> "COMMA".
    let mi1 = find_ctors(&p, "MI1")[0];
    assert_eq!(cx.mem_init_range(mi1, 0), None);
    let mi2 = find_ctors(&p, "MI2")[0];
    assert_eq!(slice(&p, cx.mem_init_range(mi2, 0).unwrap()), "a(1)");
    let mi3 = find_ctors(&p, "MI3")[0];
    assert_eq!(slice(&p, cx.mem_init_range(mi3, 0).unwrap()), "a(1)");
    assert_eq!(slice(&p, cx.mem_init_comma_range(mi3, 0).unwrap()), "COMMA");
    assert_eq!(slice(&p, cx.mem_init_range(mi3, 1).unwrap()), "b(2)");

    // Template args: whole-macro -> None on inner args; arg -> "int"; COMMA -> "COMMA".
    let ta1_off = src.find("A WHOLE_TARGS").unwrap() as u32;
    let ta1 = cx.template_args_at_name(p.sm.loc(p.main, ta1_off)).unwrap();
    assert_eq!(cx.template_arg_range(ta1, 0), None);
    let ta2_off = src.find("A TARG_ARG").unwrap() as u32;
    let ta2 = cx.template_args_at_name(p.sm.loc(p.main, ta2_off)).unwrap();
    assert_eq!(slice(&p, cx.template_arg_range(ta2, 0).unwrap()), "int");
    let ta3_off = src.find("A<int COMMA 3>").unwrap() as u32;
    let ta3 = cx.template_args_at_name(p.sm.loc(p.main, ta3_off)).unwrap();
    assert_eq!(slice(&p, cx.template_arg_range(ta3, 0).unwrap()), "int");
    assert_eq!(slice(&p, cx.template_arg_comma_range(ta3, 0).unwrap()), "COMMA");
    assert_eq!(slice(&p, cx.template_arg_range(ta3, 1).unwrap()), "3");

    // Lambda captures: whole-macro `[=, &x]` has brackets mapped to WHOLE_CAPS, inner items None;
    // arg -> "&x"; COMMA -> "COMMA".
    let lams = find_lambdas(&p);
    assert_eq!(cx.lambda_capture_range(lams[0], 0), None);
    assert_eq!(slice(&p, cx.lambda_capture_range(lams[1], 0).unwrap()), "&x");
    assert_eq!(slice(&p, cx.lambda_default_range(lams[2]).unwrap()), "=");
    assert_eq!(slice(&p, cx.lambda_default_comma_range(lams[2]).unwrap()), "COMMA");
    assert_eq!(slice(&p, cx.lambda_capture_range(lams[2], 0).unwrap()), "&x");

    // Attributes: WHOLE_ATTR -> specifier maps to WHOLE_ATTR; ATTR_ARG -> item 0 maps to nodiscard;
    // COMMA -> comma maps to COMMA.
    let ma1 = find_decls(&p, DeclKind::Function, "ma1")[0];
    let sp1 = cx.attr_specifiers_of_decl(ma1)[0];
    assert_eq!(slice(&p, cx.attr_specifier_range(sp1).unwrap()), "WHOLE_ATTR");
    let ma2 = find_decls(&p, DeclKind::Function, "ma2")[0];
    let sp2 = cx.attr_specifiers_of_decl(ma2)[0];
    assert_eq!(slice(&p, cx.attr_item_range(sp2, 0).unwrap()), "nodiscard");
    let ma3 = find_decls(&p, DeclKind::Function, "ma3")[0];
    let sp3 = cx.attr_specifiers_of_decl(ma3)[0];
    assert_eq!(slice(&p, cx.attr_item_range(sp3, 0).unwrap()), "nodiscard");
    assert_eq!(slice(&p, cx.attr_item_comma_range(sp3, 0).unwrap()), "COMMA");
    assert_eq!(slice(&p, cx.attr_item_range(sp3, 1).unwrap()), "gnu::pure");
}

#[test]
fn removal_checks_accepted_by_clang() {
    // 1. Mem-initializer removal (first, last, and sole element with `:`).
    let src_mem = r"
struct B { B() {} B(int) {} };
struct D : B { int m = 0; D() : B(1), m{2} {} };
struct Solo { int m = 0; Solo() : m(1) {} };
";
    let p = parse_clause(src_mem, Std::Cxx20, false);
    let cx = view(&p);
    let d_ctor = find_ctors(&p, "D")[0];
    // Remove element 0 + its trailing `,`.
    let r0 = cx.mem_init_range(d_ctor, 0).unwrap();
    let c0 = cx.mem_init_comma_range(d_ctor, 0).unwrap();
    clang_accepts(&delete_range(src_mem, r0.1, c0.2), "c++20");
    // Remove element 1 + its preceding `,`.
    let r1 = cx.mem_init_range(d_ctor, 1).unwrap();
    clang_accepts(&delete_range(src_mem, c0.1, r1.2), "c++20");
    // Remove sole element + `:`.
    let solo_ctor = find_ctors(&p, "Solo")[0];
    let col = cx.mem_init_colon_range(solo_ctor).unwrap();
    let sr0 = cx.mem_init_range(solo_ctor, 0).unwrap();
    clang_accepts(&delete_range(src_mem, col.1, sr0.2), "c++20");

    // 2. Base-specifier removal (first, last, and sole base with `:`).
    let src_base = r"
struct B {}; struct C {};
struct D : public B, virtual C {};
struct Solo : public B {};
";
    let p = parse_clause(src_base, Std::Cxx20, false);
    let cx = view(&p);
    let d_cls = *find_decls(&p, DeclKind::CXXRecord, "D").last().unwrap();
    let b0 = cx.base_range(d_cls, 0).unwrap();
    let bc0 = cx.base_comma_range(d_cls, 0).unwrap();
    let b1 = cx.base_range(d_cls, 1).unwrap();
    clang_accepts(&delete_range(src_base, b0.1, bc0.2), "c++20");
    clang_accepts(&delete_range(src_base, bc0.1, b1.2), "c++20");
    let solo_cls = *find_decls(&p, DeclKind::CXXRecord, "Solo").last().unwrap();
    let scol = cx.base_colon_range(solo_cls).unwrap();
    let sb0 = cx.base_range(solo_cls, 0).unwrap();
    clang_accepts(&delete_range(src_base, scol.1, sb0.2), "c++20");

    // 3. Template argument removal (variadic template: remove arg 0 or arg 1).
    let src_targ = r"
template <class... Ts> struct List {};
List<int, double> xs;
";
    let p = parse_clause(src_targ, Std::Cxx20, false);
    let cx = view(&p);
    let list_off = src_targ.find("List<int, double>").unwrap() as u32;
    let tid = cx.template_args_at_name(p.sm.loc(p.main, list_off)).unwrap();
    let a0 = cx.template_arg_range(tid, 0).unwrap();
    let ac0 = cx.template_arg_comma_range(tid, 0).unwrap();
    let a1 = cx.template_arg_range(tid, 1).unwrap();
    clang_accepts(&delete_range(src_targ, a0.1, ac0.2), "c++20");
    clang_accepts(&delete_range(src_targ, ac0.1, a1.2), "c++20");

    // 4. Lambda capture removal (remove capture 0, capture 1, or capture-default).
    let src_lam = r"
void f(int x) {
  auto l = [=, &x, y = 1] { return 0; };
  (void)l;
}
";
    let p = parse_clause(src_lam, Std::Cxx20, false);
    let cx = view(&p);
    let lam = find_lambdas(&p)[0];
    let def_r = cx.lambda_default_range(lam).unwrap();
    let def_c = cx.lambda_default_comma_range(lam).unwrap();
    let cap0 = cx.lambda_capture_range(lam, 0).unwrap();
    let comma0 = cx.lambda_capture_comma_range(lam, 0).unwrap();
    let cap1 = cx.lambda_capture_range(lam, 1).unwrap();
    clang_accepts(&delete_range(src_lam, def_r.1, def_c.2), "c++20");
    clang_accepts(&delete_range(src_lam, cap0.1, comma0.2), "c++20");
    clang_accepts(&delete_range(src_lam, comma0.1, cap1.2), "c++20");

    // 5. Attribute removal (remove item 0, item 1, or whole specifier).
    let src_attr = r"
[[nodiscard, gnu::pure]] int g();
[[nodiscard]] int h();
";
    let p = parse_clause(src_attr, Std::Cxx20, false);
    let cx = view(&p);
    let g_fn = find_decls(&p, DeclKind::Function, "g")[0];
    let gsp = cx.attr_specifiers_of_decl(g_fn)[0];
    let i0 = cx.attr_item_range(gsp, 0).unwrap();
    let ic0 = cx.attr_item_comma_range(gsp, 0).unwrap();
    let i1 = cx.attr_item_range(gsp, 1).unwrap();
    clang_accepts(&delete_range(src_attr, i0.1, ic0.2), "c++20");
    clang_accepts(&delete_range(src_attr, ic0.1, i1.2), "c++20");
    let h_fn = find_decls(&p, DeclKind::Function, "h")[0];
    let hsp = cx.attr_specifiers_of_decl(h_fn)[0];
    let hr = cx.attr_specifier_range(hsp).unwrap();
    clang_accepts(&delete_range(src_attr, hr.1, hr.2), "c++20");
}

#[test]
fn template_args_specializations_and_instantiated_expr() {
    let src = r"
template<class T> struct S { T v; };
template<class T> struct S<T*> { T *p; };
template<> struct S<double> { double d; };

template<class T> int var = 0;
template<class T> int var<T*> = 1;
template<> int var<double> = 2;

template<class T> int id(T x) { return x; }
template<> int id<int>(int x) { return x + 1; }

template<class T> int caller(T x) { return id<T>(x); }
int call_res = caller(5);
";
    let p = parse_clause(src, Std::Cxx20, false);
    let cx = view(&p);
    let ast = &p.tu.ast;

    // Class partial and explicit specializations reachable by DeclId.
    let all_decl_targs: Vec<(DeclKind, String)> = ast
        .decls
        .ids()
        .filter_map(|d| {
            let tid = cx.template_args_of_decl(d)?;
            let a = cx.template_arg_range(tid, 0)?;
            Some((ast.decls.get(d).kind(), slice(&p, a).to_owned()))
        })
        .collect();
    let class_targs: Vec<String> = all_decl_targs
        .iter()
        .filter(|(k, _)| *k == DeclKind::CXXRecord)
        .map(|(_, s)| s.clone())
        .collect();
    assert!(class_targs.contains(&"T*".to_owned()), "got {class_targs:?}; all={all_decl_targs:?}");
    assert!(
        class_targs.contains(&"double".to_owned()),
        "got {class_targs:?}; all={all_decl_targs:?}"
    );

    // Variable partial and explicit specializations reachable by DeclId.
    let var_targs: Vec<String> = all_decl_targs
        .iter()
        .filter(|(k, _)| *k == DeclKind::Var)
        .map(|(_, s)| s.clone())
        .collect();
    assert!(var_targs.contains(&"T*".to_owned()), "got {var_targs:?}");
    assert!(var_targs.contains(&"double".to_owned()), "got {var_targs:?}");

    // Function explicit specialization reachable by DeclId.
    let fn_targs: Vec<String> = all_decl_targs
        .iter()
        .filter(|(k, _)| *k == DeclKind::Function)
        .map(|(_, s)| s.clone())
        .collect();
    assert!(fn_targs.contains(&"int".to_owned()), "got {fn_targs:?}");

    // Rebuilt expression `id<T>` inside instantiated `caller<int>` still reaches `<T>`.
    let caller_inst = find_decls(&p, DeclKind::Function, "caller")
        .into_iter()
        .find(|&f| ast.instantiated_from(f).is_some())
        .expect("caller<int> instantiation");
    let body = ast.decls.function(caller_inst).and_then(|f| f.body).expect("body");
    let ret = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).next().expect("return stmt");
    let call = ast.stmts.return_value(ret).expect("call expr");
    let callee = ast.exprs.callee(call);
    let callee = match ast.exprs.get(callee).kind() {
        ExprKind::ImplicitCastExpr => ast.exprs.operand(callee),
        _ => callee,
    };
    let inst_tid = cx.template_args_of_expr(callee).expect("instantiated id<T> template args");
    assert_eq!(slice(&p, cx.template_arg_range(inst_tid, 0).unwrap()), "T");
}

#[test]
fn unknown_attributes_leave_no_written_attribute_on_explicit_instantiations() {
    let p = parse_with_extents(
        "template<class T> void f(T) {};\n\
         template void f<int> [[my_unknown_attr]] (int);\n\
         template __attribute__((my_unknown_attr)) void f<long>(long);",
        Std::Cxx20,
        false,
        true,
    );
    let ast = &p.tu.ast;
    let rows: Vec<_> = find_decls(&p, DeclKind::Function, "f")
        .into_iter()
        .filter(|&d| ast.spec_info(d).is_some())
        .map(|d| {
            let last = ast.decl_extents.rows_of(d).count() - 1;
            ast.decl_extents.row_attrs(d, last).count()
        })
        .collect();
    assert_eq!(rows, [0, 0]);
}
