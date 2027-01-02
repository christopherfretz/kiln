//! Client-style speculative folding via `Oven::try_fold` / `fold_rvalue` /
//! `fold_manifest` (spec/oven.md "Evaluation entry points", WP-3741).
//!
//! A tooling client calls `Oven::try_fold` on arbitrary subexpressions of a
//! finished `Ast` through a `SemaBridge` whose `ensure_layout` reads only
//! cached `ast.layouts` and never computes a layout on demand. Speculative
//! folds must never panic: they either answer with the exact value or
//! decline cleanly with `None`.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::consts::{ConstStore, Scalar};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_ast::types::{LayoutCache, RecordLayout};
use kiln_diag::{Diag, DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_lex::literal::{EncodingParams, LiteralOptions};
use kiln_oven::{Oven, SemaBridge, Subobject, SubobjectId};
use kiln_parse::{ConstexprLimits, ParseOptions, Parser, TokenSource, new_sema, parse_tu};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::Sema;
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// A tooling-client bridge that never computes layouts: `ensure_layout`
/// answers strictly from `ast.layouts` and `opaque_size_align` returns
/// `(0, 1)`.
struct ClientBridge<'a> {
    ast: &'a mut Ast,
    cxx_year: u32,
}

impl SemaBridge for ClientBridge<'_> {
    fn ast(&self) -> &Ast {
        self.ast
    }

    fn cxx_year(&self) -> u32 {
        self.cxx_year
    }

    fn ensure_body(&mut self, f: DeclId, _oven: &mut Oven) -> Option<StmtId> {
        let d = self.ast.definition(f)?;
        self.ast.decls.function(d)?.body
    }

    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        self.ast.layouts.get(record)
    }

    fn opaque_size_align(&mut self, _ty: QualType) -> (u64, u32) {
        (0, 1)
    }

    fn decl_align(&mut self, _d: DeclId) -> u64 {
        0
    }

    fn alignof_decl(&mut self, _d: DeclId) -> u64 {
        0
    }

    fn final_overrider(
        &mut self,
        most_derived: DeclId,
        at: SubobjectId,
        method: DeclId,
    ) -> Option<(DeclId, SubobjectId)> {
        let first = self.ast.first(most_derived);
        self.ast.virtuals.get(first)?.final_overrider(at, method)
    }

    fn subobjects(&mut self, record: DeclId) -> &[Subobject] {
        let first = self.ast.first(record);
        self.ast.virtuals.get(first).map_or(&[], |v| &v.subobjects)
    }

    fn consts(&mut self) -> &mut ConstStore {
        &mut self.ast.consts
    }

    fn diag(&mut self, _d: Diag) {}

    fn set_temporary_value(&mut self, t: DeclId, v: ConstValueId) {
        let _ = self.ast.decls.set_lifetime_extended_value(t, v);
    }

    fn lvalue_ref_to(&mut self, t: QualType) -> Option<QualType> {
        Some(self.ast.types.lvalue_ref_to(t))
    }
}

fn parse_ast(src: &str, std: Std) -> (Ast, Arc<Interner>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std, gnu: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let errs: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}\n{src}");
    drop(engine);
    (tu.ast, interner)
}

/// Parses `src` with a live `Sema` and runs `f(&mut sema)` so tests can
/// also verify `Sema::try_fold` (where kiln's own bridge computes layouts).
fn with_sema<R>(src: &str, std: Std, f: impl FnOnce(&mut Sema<'_, '_>) -> R) -> R {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std, gnu: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let mut pp_opts = PpOptions::new(std);
    pp_opts.parser_pragmas = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.enter_main_file(file);
    let sema = new_sema(Arc::clone(&interner), &engine, target, &opts, ConstexprLimits::default());
    let mut parser = Parser::new(
        sema,
        TokenSource::new(pp, &engine),
        LiteralOptions::new(std, EncodingParams::default()),
    );
    parser.parse_translation_unit();
    let mut sema = parser.into_sema();
    let errs: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}\n{src}");
    f(&mut sema)
}

fn scalar_int(ast: &Ast, cv: ConstValueId) -> Option<i128> {
    match ast.consts.scalar(cv)? {
        Scalar::Int { bits, signed, .. } => {
            if signed {
                bits.to_i128()
            } else {
                bits.to_u128().and_then(|u| i128::try_from(u).ok())
            }
        }
        Scalar::Bool { value, .. } => Some(i128::from(value)),
        _ => None,
    }
}

/// Folds every expression node in `ast` through `try_fold`, `fold_rvalue`,
/// and `fold_manifest` using `ClientBridge`, asserting zero panics.
fn fold_all_with_client(ast: &mut Ast, cxx_year: u32) -> Vec<(ExprId, Option<ConstValueId>)> {
    let n = ast.exprs.len();
    let mut oven = Oven::new(kiln_oven::Budget::default());
    let mut out = Vec::with_capacity(n);
    for i in 1..=n {
        let e = ExprId::new(i as u32);
        let mut bridge = ClientBridge { ast, cxx_year };
        let r = oven.try_fold(&mut bridge, e);
        let _ = oven.fold_rvalue(&mut bridge, e);
        let _ = oven.fold_manifest(&mut bridge, e);
        out.push((e, r));
    }
    out
}

#[test]
fn k1_class_prvalue_never_panics() {
    let src = r"
struct T { int x; };
void f() { T t = T(); }
";
    let (mut ast, _) = parse_ast(src, Std::Cxx20);
    // Without layout, `T` is absent from `ast.layouts`.
    assert!(ast.layouts.is_empty(), "expected no precomputed layout for T");
    let results = fold_all_with_client(&mut ast, 2020);
    let mut saw_ctor = false;
    for (e, r) in results {
        if matches!(
            ast.exprs.get(e).kind(),
            ExprKind::CXXTemporaryObjectExpr | ExprKind::CXXConstructExpr
        ) {
            saw_ctor = true;
            assert!(r.is_none(), "without layout, class prvalue {e:?} must decline");
        }
    }
    assert!(saw_ctor);

    // Through `Sema::try_fold`, kiln computes `T`'s layout and folds `T()`
    // to a record constant (zero-initialized).
    with_sema(src, Std::Cxx20, |sema| {
        let n = sema.ast.exprs.len();
        let mut folded_temp = false;
        for i in 1..=n {
            let e = ExprId::new(i as u32);
            let r = sema.try_fold(e);
            if sema.ast.exprs.get(e).kind() == ExprKind::CXXTemporaryObjectExpr {
                assert!(r.is_some(), "Sema::try_fold should fold value-initialized T()");
                folded_temp = true;
            }
        }
        assert!(folded_temp);
    });
}

#[test]
fn k2_member_access_without_layout_never_panics() {
    let src = r"
struct T { int x; };
int g(T t) { return t.x; }
";
    let (mut ast, _) = parse_ast(src, Std::Cxx20);
    assert!(ast.layouts.is_empty(), "expected no precomputed layout for T");
    let results = fold_all_with_client(&mut ast, 2020);
    let mut saw_member = false;
    for (e, r) in results {
        if ast.exprs.get(e).kind() == ExprKind::MemberExpr {
            saw_member = true;
            assert!(r.is_none(), "member access without layout must decline");
        }
    }
    assert!(saw_member);

    with_sema(src, Std::Cxx20, |sema| {
        let n = sema.ast.exprs.len();
        for i in 1..=n {
            let e = ExprId::new(i as u32);
            let r = sema.try_fold(e);
            if sema.ast.exprs.get(e).kind() == ExprKind::MemberExpr {
                assert!(r.is_none(), "parameter member t.x is not a constant");
            }
        }
    });
}

#[test]
fn combined_source_client_and_sema() {
    let src = r"
struct S { int a; int b; };
struct T { int x; constexpr T() : x(1) {} };
int g() {
  S s{1, 2};
  T t;
  T u = T();
  return s.a + t.x + u.x + S(3, 4).a;
}
";
    // 1. Client bridge (never computes layouts): every subexpression folds
    // or declines without panicking.
    let (mut ast, _) = parse_ast(src, Std::Cxx20);
    let results = fold_all_with_client(&mut ast, 2020);
    let lit_vals: Vec<i128> = results
        .iter()
        .filter(|&&(e, _)| ast.exprs.get(e).kind() == ExprKind::IntegerLiteral)
        .filter_map(|&(_, r)| r.and_then(|cv| scalar_int(&ast, cv)))
        .collect();
    assert!(lit_vals.contains(&1) && lit_vals.contains(&3) && lit_vals.contains(&4));

    // 2. Through `Sema::try_fold` (computes layouts): `S(3, 4).a` -> 3,
    // `T()` -> record constant, `S(3, 4)` -> record constant.
    with_sema(src, Std::Cxx20, |sema| {
        let n = sema.ast.exprs.len();
        let mut saw_s34_a = false;
        let mut saw_t_temp = false;
        for i in 1..=n {
            let e = ExprId::new(i as u32);
            let kind = sema.ast.exprs.get(e).kind();
            let r = sema.try_fold(e);
            if kind == ExprKind::MemberExpr
                && let Some(cv) = r
                && scalar_int(&sema.ast, cv) == Some(3)
            {
                saw_s34_a = true;
            }
            if kind == ExprKind::CXXTemporaryObjectExpr && r.is_some() {
                saw_t_temp = true;
            }
        }
        assert!(saw_s34_a, "Sema::try_fold must fold S(3, 4).a to 3");
        assert!(saw_t_temp, "Sema::try_fold must fold T() to a record constant");
    });
}

#[test]
fn cached_layout_answers_and_missing_layout_declines() {
    let src = r"
struct S { int a; int b; };
struct T { int x; constexpr T() : x(1) {} };
constexpr T ct;
int h() { return ct.x; }
int j() { return S(3, 4).a; }
";
    let (mut ast, interner) = parse_ast(src, Std::Cxx20);
    // `ct` is `constexpr`, so `T` already has a cached layout in `ast.layouts`.
    // In `j()`, `S` has no cached layout when sema didn't fold `S(3, 4).a` (and
    // even if a fold did cache `S`, we verify both: first with whatever sema
    // cached, then with `S`'s layout cleared so `S(3, 4).a` declines).
    let x_sym = interner.get("x").unwrap();
    let a_sym = interner.get("a").unwrap();

    // With `T` cached (and `S` uncached if cleared): `ct.x` folds to 1.
    let results = fold_all_with_client(&mut ast, 2020);
    let ct_x = results
        .iter()
        .find(|&&(e, _)| {
            ast.exprs.get(e).kind() == ExprKind::MemberExpr
                && ast.decls.get(ast.exprs.decl(e)).name().as_ident() == Some(x_sym)
        })
        .map(|&(_, r)| r);
    assert_eq!(
        ct_x.flatten().and_then(|cv| scalar_int(&ast, cv)),
        Some(1),
        "cached layout + constexpr T ct -> ct.x folds to 1"
    );

    // Clear `ast.layouts` completely: now `S(3, 4).a` MUST decline cleanly.
    ast.layouts = LayoutCache::default();
    let results_no_layout = fold_all_with_client(&mut ast, 2020);
    let s_a = results_no_layout
        .iter()
        .find(|&&(e, _)| {
            ast.exprs.get(e).kind() == ExprKind::MemberExpr
                && ast.decls.get(ast.exprs.decl(e)).name().as_ident() == Some(a_sym)
        })
        .map(|&(_, r)| r);
    assert_eq!(s_a, Some(None), "without layout, S(3, 4).a must decline");
}

#[test]
fn audit_client_roots_without_layout_never_panic() {
    let src = r"
namespace std {
  struct strong_ordering {
    signed char v;
    static const strong_ordering less;
    static const strong_ordering equal;
    static const strong_ordering greater;
  };
  constexpr strong_ordering strong_ordering::less{-1};
  constexpr strong_ordering strong_ordering::equal{0};
  constexpr strong_ordering strong_ordering::greater{1};
  template <class E>
  class initializer_list {
    const E *p;
    unsigned long n;
  };
}
struct Base { int b; };
struct Der : Base { int d; };
struct NoLay { int x; int y; };
struct HasArr { NoLay arr[2]; };
struct InhBase { constexpr InhBase(int a) : k(a) {} int k; };
struct InhDer : InhBase { using InhBase::InhBase; };
typedef int v4 __attribute__((vector_size(16)));

int test_all(Der &der, NoLay nl, HasArr ha) {
  auto mptr = &NoLay::x;
  (void)mptr;
  (void)NoLay();
  int c = (NoLay(), 7);
  Base *bp = static_cast<Base *>(&der);
  (void)bp;
  auto cmp = 1 <=> 2;
  (void)cmp;
  std::initializer_list<int> il = {1, 2};
  (void)il;
  HasArr ha2 = ha;
  (void)ha2;
  NoLay *np = new NoLay();
  delete np;
  InhDer id(5);
  (void)id;
  v4 v = {1, 2, 3, 4};
  (void)v;
  (void)nl;
  return c;
}

unsigned long size_probe() { return sizeof(NoLay); }
unsigned long align_probe() { return alignof(NoLay); }
unsigned long arr_size_probe() { return sizeof(NoLay[2]); }
";
    let (mut ast, interner) = parse_ast(src, Std::Cxx20);
    // Clear any layouts sema may have computed while parsing `sizeof`/`alignof`
    // so we exercise every missing-layout code path cleanly.
    ast.layouts = LayoutCache::default();
    let results = fold_all_with_client(&mut ast, 2020);

    // `sizeof(NoLay)`, `alignof(NoLay)`, and `sizeof(NoLay[2])` must decline
    // (`None`) when `NoLay` has no layout, rather than returning 0 or 1.
    for name in ["size_probe", "align_probe", "arr_size_probe"] {
        let sym = interner.get(name).unwrap();
        let f = (1..=ast.decls.len())
            .map(|i| DeclId::new(i as u32))
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && ast.decls.get(d).name().as_ident() == Some(sym)
            })
            .unwrap();
        let body = ast.decls.function(f).and_then(|x| x.body).unwrap();
        let ret_stmt = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).next().unwrap();
        let ret_expr = ast.stmts.return_value(ret_stmt).unwrap();
        let ans = results.iter().find(|&&(e, _)| e == ret_expr).map(|&(_, r)| r).unwrap();
        assert!(ans.is_none(), "{name} must decline when NoLay has no layout, got {ans:?}");
    }
}

// The record form does not require a client to intern the corresponding
// unqualified array type in order to fold an initializer.
#[test]
fn client_folds_a_const_array_without_an_unqualified_array_type() {
    use kiln_ast::consts::record_type;
    use kiln_ast::types::Quals;
    use kiln_source::Loc;

    let (mut ast, _) = parse_ast("", Std::Cxx20);
    let elem = ast.types.qualify(QualType::INT, Quals::CONST);
    let array = ast.types.constant_array(elem, 3, None);
    let zero = ast.builder().implicit_value_init(elem);
    let init = ast.builder().init_list(array, &[], Some(zero), None, Loc::INVALID, Loc::INVALID);
    let mut oven = Oven::new(kiln_oven::Budget::default());
    let mut bridge = ClientBridge { ast: &mut ast, cxx_year: 2020 };

    assert_eq!(bridge.ast.types.find_unqualified(array), None);
    let value = oven.try_fold(&mut bridge, init).expect("array initializer");
    let image = bridge.ast.consts.aggregate(value).unwrap();
    let record = record_type(&bridge.ast.types, image.ty);
    assert_eq!(record.bounds, [3]);
    assert_eq!(record.elem, QualType::INT);
    assert_eq!(bridge.ast.types.find_unqualified(array), None);
}
