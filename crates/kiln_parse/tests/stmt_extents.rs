//! Written extents of statements (spec/ast.md §26, WP-3702): every
//! `StmtKind` has the extent of its written text (including the terminating
//! `;` where the grammar ends in one), unwritten/desugared/error-recovery
//! statements have `None`, macro locations follow §21's one-file-range rule,
//! and instantiated statements keep the pattern's extent.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclKind, Defaulted};
use kiln_ast::dump::written_stmts;
use kiln_ast::ids::StmtId;
use kiln_ast::names::{DeclNameView, OverloadedOperator};
use kiln_ast::stmt::StmtKind;
use kiln_ast::stmt_extent::StmtExtents as TreeStmtExtents;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::{LexOptions, Std};
use kiln_parse::{ConstexprLimits, ParseOptions, StmtExtents, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

struct Parsed {
    sm: SourceManager,
    interner: Arc<Interner>,
    std: Std,
    tu: kiln_parse::ParsedTu,
}

fn parse_with(src: &str, std: Std, allow_errors: bool) -> Parsed {
    parse_with_compat(src, std, allow_errors, 22)
}

fn parse_with_compat(src: &str, std: Std, allow_errors: bool, clang_compat: u32) -> Parsed {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine =
        DiagEngine::new(&sm, &DiagOptions { clang_compat, ..DiagOptions::default() }, sink.clone());
    let opts = ParseOptions { std, clang_compat, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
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
    Parsed { sm, interner, std, tu }
}

fn stmt_texts(p: &Parsed) -> Vec<(StmtKind, String)> {
    let x = StmtExtents::new(&p.tu.ast, &p.sm, &p.interner, LexOptions::new(p.std));
    let mut out = Vec::new();
    for s in written_stmts(&p.tu.ast) {
        let kind = p.tu.ast.stmts.get(s).kind();
        if let Some((f, b, end)) = x.written_range(s) {
            assert!(x.written_extent(s).is_some(), "{kind:?}: a range is an extent");
            out.push((kind, p.sm.text(f)[b as usize..end as usize].to_owned()));
        } else {
            assert!(x.written_extent(s).is_none(), "{kind:?}: an extent is a range");
        }
    }
    out
}

fn has_stmt(texts: &[(StmtKind, String)], kind: StmtKind, want: &str) -> bool {
    texts.iter().any(|(k, t)| *k == kind && t == want)
}

#[test]
fn every_core_stmt_kind_and_semicolon() {
    let src = r#"
namespace ns { int z = 0; }
struct Pair { int a, b; };
void g();
Pair ret_brace() { return {1, 2}; }
void f(bool c, int x, int y) {
  __label__ L;
  if (c) f(c, x, y); else { g(); }
  if (int init = x; init > 0) g();
  if constexpr (true) g(); else x++;
  if consteval { g(); } else { x++; }
  do x++; while (y);
  for (;;) ;
  for (int i = 0; i < x; ++i) x++;
  while (x) break;
  int arr[2] = {1, 2};
  for (int v : arr) continue;
  switch (x) {
    case 1: [[fallthrough]];
    case 2 ... 4: break;
    default: ;
  }
  [[likely]] if (c) return;
  try { g(); } catch (int e) { g(); } catch (...) {}
L: return;
  goto L;
  void *p = &&L;
  goto *p;
  asm volatile("" : : "r"(x));
  int d1 = 1, d2 = 2;
  [[maybe_unused]] int d3 = 3;
  struct Local { int m; };
  using Alias = int;
  using namespace ns;
  static_assert(true);
L2:
}
"#;
    let p = parse_with(src, Std::Cxx23, false);
    let texts = stmt_texts(&p);

    for (kind, want) in [
        (StmtKind::IfStmt, "if (c) f(c, x, y); else { g(); }"),
        (StmtKind::ExprStmt, "f(c, x, y);"),
        (StmtKind::CompoundStmt, "{ g(); }"),
        (StmtKind::ExprStmt, "g();"),
        (StmtKind::IfStmt, "if (int init = x; init > 0) g();"),
        (StmtKind::DeclStmt, "int init = x;"),
        (StmtKind::IfStmt, "if constexpr (true) g(); else x++;"),
        (StmtKind::IfStmt, "if consteval { g(); } else { x++; }"),
        (StmtKind::DoStmt, "do x++; while (y);"),
        (StmtKind::ExprStmt, "x++;"),
        (StmtKind::ForStmt, "for (;;) ;"),
        (StmtKind::NullStmt, ";"),
        (StmtKind::ForStmt, "for (int i = 0; i < x; ++i) x++;"),
        (StmtKind::DeclStmt, "int i = 0;"),
        (StmtKind::WhileStmt, "while (x) break;"),
        (StmtKind::BreakStmt, "break;"),
        (StmtKind::CXXForRangeStmt, "for (int v : arr) continue;"),
        (StmtKind::ContinueStmt, "continue;"),
        (StmtKind::CaseStmt, "case 1: [[fallthrough]];"),
        (StmtKind::AttributedStmt, "[[fallthrough]];"),
        (StmtKind::CaseStmt, "case 2 ... 4: break;"),
        (StmtKind::DefaultStmt, "default: ;"),
        (StmtKind::AttributedStmt, "[[likely]] if (c) return;"),
        (StmtKind::IfStmt, "if (c) return;"),
        (StmtKind::ReturnStmt, "return;"),
        (StmtKind::ReturnStmt, "return {1, 2};"),
        (StmtKind::CXXTryStmt, "try { g(); } catch (int e) { g(); } catch (...) {}"),
        (StmtKind::CXXCatchStmt, "catch (int e) { g(); }"),
        (StmtKind::CXXCatchStmt, "catch (...) {}"),
        (StmtKind::DeclStmt, "__label__ L;"),
        (StmtKind::LabelStmt, "L: return;"),
        (StmtKind::GotoStmt, "goto L;"),
        (StmtKind::DeclStmt, "void *p = &&L;"),
        (StmtKind::IndirectGotoStmt, "goto *p;"),
        (StmtKind::GCCAsmStmt, r#"asm volatile("" : : "r"(x));"#),
        (StmtKind::DeclStmt, "int d1 = 1, d2 = 2;"),
        (StmtKind::DeclStmt, "[[maybe_unused]] int d3 = 3;"),
        (StmtKind::DeclStmt, "struct Local { int m; };"),
        (StmtKind::DeclStmt, "using Alias = int;"),
        (StmtKind::DeclStmt, "using namespace ns;"),
        (StmtKind::DeclStmt, "static_assert(true);"),
        (StmtKind::LabelStmt, "L2:"),
    ] {
        assert!(has_stmt(&texts, kind, want), "missing ({kind:?}, {want:?}) in:\n{texts:#?}");
    }

    // The synthetic NullStmt for C++23 trailing label `L2: }` must have None.
    let tree = TreeStmtExtents::new(&p.tu.ast);
    let label_l2 = (1..=p.tu.ast.stmts.len())
        .map(|i| StmtId::new(i as u32))
        .find(|&s| {
            p.tu.ast.stmts.get(s).kind() == StmtKind::LabelStmt && {
                let x = StmtExtents::new(&p.tu.ast, &p.sm, &p.interner, LexOptions::new(p.std));
                x.written_range(s)
                    .is_some_and(|(f, b, e)| &p.sm.text(f)[b as usize..e as usize] == "L2:")
            }
        })
        .expect("L2 label");
    let synth_null = p.tu.ast.stmts.sub_stmt(label_l2);
    assert_eq!(p.tu.ast.stmts.get(synth_null).kind(), StmtKind::NullStmt);
    assert_eq!(tree.get(synth_null), None, "synthetic trailing-label NullStmt must be None");
}

#[test]
fn cxx26_expansion_contract_and_consteval_block() {
    let src = r"
int f(int x) {
  contract_assert(x >= 0);
  consteval { int k = 1; (void)k; }
  int sum = 0;
  template for (int v : {1, 2, 3}) { sum += v; }
  return sum;
}
";
    let p = parse_with(src, Std::Cxx26, false);
    let texts = stmt_texts(&p);
    assert!(
        has_stmt(&texts, StmtKind::ContractAssertStmt, "contract_assert(x >= 0);"),
        "{texts:#?}"
    );
    assert!(
        has_stmt(&texts, StmtKind::DeclStmt, "consteval { int k = 1; (void)k; }"),
        "{texts:#?}"
    );
    assert!(
        has_stmt(
            &texts,
            StmtKind::CXXExpansionStmt,
            "template for (int v : {1, 2, 3}) { sum += v; }"
        ),
        "{texts:#?}"
    );

    // Desugared prelude and synthesized expansion compounds must be None.
    let tree = TreeStmtExtents::new(&p.tu.ast);
    let exp = (1..=p.tu.ast.stmts.len())
        .map(|i| StmtId::new(i as u32))
        .find(|&s| p.tu.ast.stmts.get(s).kind() == StmtKind::CXXExpansionStmt)
        .expect("CXXExpansionStmt");
    let data = p.tu.ast.stmts.expansion_data(exp);
    for ps in p.tu.ast.lists.iter::<StmtId>(data.prelude) {
        assert_eq!(tree.get(ps), None, "expansion prelude stmt must be None");
    }
    let exps: Vec<StmtId> = p.tu.ast.lists.iter::<StmtId>(data.expansions).collect();
    assert_eq!(exps.len(), 3);
    for es in exps {
        assert_eq!(tree.get(es), None, "synthesized expansion compound must be None");
        // Inside each expansion compound, the synthesized element DeclStmt is
        // None while the instantiated body keeps the pattern body's extent.
        let inner: Vec<StmtId> =
            p.tu.ast.lists.iter::<StmtId>(p.tu.ast.stmts.compound_body(es)).collect();
        assert_eq!(inner.len(), 2);
        assert_eq!(p.tu.ast.stmts.get(inner[0]).kind(), StmtKind::DeclStmt);
        assert_eq!(tree.get(inner[0]), None, "synthesized expansion DeclStmt must be None");
        let client = StmtExtents::new(&p.tu.ast, &p.sm, &p.interner, LexOptions::new(p.std));
        let (file, lo, hi) =
            client.written_range(inner[1]).expect("instantiated expansion body extent");
        assert_eq!(&p.sm.text(file)[lo as usize..hi as usize], "{ sum += v; }");
    }
}

#[test]
fn expansion_stmt_non_compound_decl_body() {
    let src = r"
constexpr int arr[] = {1, 2};
void f() { template for (constexpr auto e : arr) static_assert(e > 0); }

struct IR {
    int a[2] = {1, 2};
    constexpr const int *begin() const { return a; }
    constexpr const int *end() const { return a + 2; }
};
void f_iter() { template for (constexpr auto e : IR{}) static_assert(e > 0); }

struct Q { int a, b; };
void k(Q q) { int s = 0; template for (auto e : q) int y = (s += e); }
";
    let p = parse_with(src, Std::Cxx26, false);
    let tree = TreeStmtExtents::new(&p.tu.ast);
    let client = StmtExtents::new(&p.tu.ast, &p.sm, &p.interner, LexOptions::new(p.std));

    let exps: Vec<StmtId> = (1..=p.tu.ast.stmts.len())
        .map(|i| StmtId::new(i as u32))
        .filter(|&s| p.tu.ast.stmts.get(s).kind() == StmtKind::CXXExpansionStmt)
        .collect();
    assert_eq!(exps.len(), 3);

    // 1. Destructuring array expansion with `static_assert(e > 0);` body.
    let arr_data = p.tu.ast.stmts.expansion_data(exps[0]);
    for comp in p.tu.ast.lists.iter::<StmtId>(arr_data.expansions) {
        let inner: Vec<StmtId> =
            p.tu.ast.lists.iter::<StmtId>(p.tu.ast.stmts.compound_body(comp)).collect();
        assert_eq!(inner.len(), 2);
        assert_eq!(tree.get(inner[0]), None, "synthesized element DeclStmt must be None");
        let (file, lo, hi) =
            client.written_range(inner[1]).expect("body static_assert DeclStmt extent");
        assert_eq!(&p.sm.text(file)[lo as usize..hi as usize], "static_assert(e > 0);");
    }

    // 2. Iterating range expansion with `static_assert(e > 0);` body.
    let iter_data = p.tu.ast.stmts.expansion_data(exps[1]);
    for comp in p.tu.ast.lists.iter::<StmtId>(iter_data.expansions) {
        let inner: Vec<StmtId> =
            p.tu.ast.lists.iter::<StmtId>(p.tu.ast.stmts.compound_body(comp)).collect();
        assert_eq!(inner.len(), 3);
        assert_eq!(tree.get(inner[0]), None, "synthesized __iter DeclStmt must be None");
        assert_eq!(tree.get(inner[1]), None, "synthesized element DeclStmt must be None");
        let (file, lo, hi) =
            client.written_range(inner[2]).expect("body static_assert DeclStmt extent");
        assert_eq!(&p.sm.text(file)[lo as usize..hi as usize], "static_assert(e > 0);");
    }

    // 3. Destructuring struct expansion with `int y = (s += e);` body.
    let destr_data = p.tu.ast.stmts.expansion_data(exps[2]);
    for comp in p.tu.ast.lists.iter::<StmtId>(destr_data.expansions) {
        let inner: Vec<StmtId> =
            p.tu.ast.lists.iter::<StmtId>(p.tu.ast.stmts.compound_body(comp)).collect();
        assert_eq!(inner.len(), 2);
        assert_eq!(tree.get(inner[0]), None, "synthesized element DeclStmt must be None");
        let (file, lo, hi) = client.written_range(inner[1]).expect("body DeclStmt extent");
        assert_eq!(&p.sm.text(file)[lo as usize..hi as usize], "int y = (s += e);");
    }
}

#[test]
fn coroutine_body_and_coreturn() {
    let src = r"
namespace std {
template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> {
  static coroutine_handle from_address(void *) noexcept { return {}; }
};
template <class P> struct coroutine_handle : coroutine_handle<void> {
  static coroutine_handle from_promise(P &) noexcept { return {}; }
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
    void return_void() {}
    void unhandled_exception() {}
  };
};
Task coro(bool b) {
  if (b) co_return;
}
";
    let p = parse_with(src, Std::Cxx20, false);
    let tree = TreeStmtExtents::new(&p.tu.ast);
    let x = StmtExtents::new(&p.tu.ast, &p.sm, &p.interner, LexOptions::new(p.std));

    let coro = (1..=p.tu.ast.stmts.len())
        .map(|i| StmtId::new(i as u32))
        .find(|&s| p.tu.ast.stmts.get(s).kind() == StmtKind::CoroutineBodyStmt)
        .expect("CoroutineBodyStmt");
    assert_eq!(tree.get(coro), None, "CoroutineBodyStmt must be None");
    assert_eq!(x.written_extent(coro), None);
    let cdata = p.tu.ast.stmts.coroutine_body(coro);
    assert_eq!(tree.get(cdata.promise_stmt), None, "promise_stmt must be None");
    if let Some(ft) = cdata.on_fallthrough {
        assert!(p.tu.ast.stmts.coreturn_is_implicit(ft));
        assert_eq!(tree.get(ft), None, "implicit co_return must be None");
    }
    // Written body and written `co_return;` have exact extents.
    let texts = stmt_texts(&p);
    assert!(has_stmt(&texts, StmtKind::CoreturnStmt, "co_return;"), "{texts:#?}");
    assert!(has_stmt(&texts, StmtKind::IfStmt, "if (b) co_return;"), "{texts:#?}");
}

#[test]
fn macro_statements() {
    let src = r"
#define WHOLE return 1;
#define SEMI ;
#define WRAP(s) s;
#define IF_RUN(c, s) if (c) s
int f(bool c, int x) {
  if (c) WHOLE
  if (!c) return 2 SEMI
  WRAP(x++)
  IF_RUN(c, x++;)
  return 0;
}
";
    let p = parse_with(src, Std::Cxx20, false);
    let tree = TreeStmtExtents::new(&p.tu.ast);
    let x = StmtExtents::new(&p.tu.ast, &p.sm, &p.interner, LexOptions::new(p.std));

    // Collect every written statement's tree extent and client range.
    let mut client_texts = Vec::new();
    let mut tree_count = 0usize;
    for s in written_stmts(&p.tu.ast) {
        let kind = p.tu.ast.stmts.get(s).kind();
        if let Some((lo, hi)) = tree.get(s) {
            assert!(lo.is_valid() && hi.is_valid());
            tree_count += 1;
        }
        if let Some((f, b, e)) = x.written_range(s) {
            client_texts.push((kind, p.sm.text(f)[b as usize..e as usize].to_owned()));
        }
    }
    assert!(tree_count >= 8);
    // Whole statement from one macro: maps to the macro invocation.
    assert!(has_stmt(&client_texts, StmtKind::ReturnStmt, "WHOLE"), "{client_texts:#?}");
    // Statement whose `;` comes from a macro: spans from `return` through `SEMI`.
    assert!(has_stmt(&client_texts, StmtKind::ReturnStmt, "return 2 SEMI"), "{client_texts:#?}");
    // Statement split across a macro argument: `WRAP(x++)` spans the whole invocation,
    // and `x++;` inside `IF_RUN(c, x++;)` maps to the argument's own text `x++;`.
    assert!(has_stmt(&client_texts, StmtKind::ExprStmt, "WRAP(x++)"), "{client_texts:#?}");
    assert!(has_stmt(&client_texts, StmtKind::ExprStmt, "x++;"), "{client_texts:#?}");
    assert!(has_stmt(&client_texts, StmtKind::IfStmt, "IF_RUN(c, x++;)"), "{client_texts:#?}");
}

/// Walks statements of a function body in preorder.
fn collect_body(ast: &Ast, root: StmtId, out: &mut Vec<(StmtKind, StmtId)>) {
    let mut stack = vec![root];
    while let Some(s) = stack.pop() {
        let k = ast.stmts.get(s).kind();
        out.push((k, s));
        match k {
            StmtKind::CompoundStmt => {
                let v: Vec<StmtId> = ast.lists.iter(ast.stmts.compound_body(s)).collect();
                stack.extend(v.into_iter().rev());
            }
            StmtKind::IfStmt => {
                let d = ast.stmts.if_data(s);
                stack.extend([d.els, d.then, d.init].into_iter().flatten());
            }
            StmtKind::SwitchStmt => {
                let d = ast.stmts.switch_data(s);
                stack.push(d.body);
                stack.extend(d.init);
            }
            StmtKind::CaseStmt => stack.push(ast.stmts.case_data(s).sub),
            StmtKind::DefaultStmt => stack.push(ast.stmts.default_sub(s)),
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let d = ast.stmts.loop_data(s);
                stack.extend([d.body, d.init].into_iter().flatten());
            }
            StmtKind::LabelStmt | StmtKind::AttributedStmt => stack.push(ast.stmts.sub_stmt(s)),
            StmtKind::CXXTryStmt => {
                let hs: Vec<StmtId> = ast.lists.iter(ast.stmts.try_handlers(s)).collect();
                stack.extend(hs.into_iter().rev());
                stack.push(ast.stmts.try_block(s));
            }
            StmtKind::CXXCatchStmt => stack.push(ast.stmts.catch_block(s)),
            _ => {}
        }
    }
}

#[test]
fn instantiated_template_statements_keep_pattern_extents() {
    let src = r"
template <class T>
T tmpl_fn(T a, bool c) {
  T r = a;
  if constexpr (sizeof(T) > 4) r = r + a; else r = a;
  if (c) { r = r + 1; } else r = r + 2;
  do r = r + 1; while (false);
  for (int i = 0; i < 1; ++i) r = r + i;
  while (false) break;
  switch (int(r)) {
    case 0: break;
    default: ;
  }
L:
  if (false) goto L;
  try { r = r + 1; } catch (...) {}
  return r;
}
int use() { return tmpl_fn<int>(1, true) + int(tmpl_fn<long long>(2, false)); }
";
    let parsed = parse_with(src, Std::Cxx20, false);
    let ast = &parsed.tu.ast;
    let extents = StmtExtents::new(ast, &parsed.sm, &parsed.interner, LexOptions::new(parsed.std));

    let mut pattern_body = None;
    let mut spec_bodies = Vec::new();
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::Function {
            continue;
        }
        let Some(sym) = ast.decls.get(d).name().as_ident() else { continue };
        if ast.symbols().as_str(sym) != "tmpl_fn" {
            continue;
        }
        let Some(body) = ast.decls.function(d).and_then(|f| f.body) else { continue };
        if ast.spec_info(d).is_some() {
            spec_bodies.push(body);
        } else {
            pattern_body = Some(body);
        }
    }
    let pattern_body = pattern_body.expect("pattern body");
    assert_eq!(spec_bodies.len(), 2, "two specializations");

    let mut pat_stmts = Vec::new();
    collect_body(ast, pattern_body, &mut pat_stmts);
    let pat_texts: Vec<(StmtKind, String)> = pat_stmts
        .iter()
        .map(|&(k, s)| {
            let (file, lo, hi) =
                extents.written_range(s).unwrap_or_else(|| panic!("pattern {k:?} has no extent"));
            (k, parsed.sm.text(file)[lo as usize..hi as usize].to_owned())
        })
        .collect();

    for spec_body in spec_bodies {
        let mut sp_stmts = Vec::new();
        collect_body(ast, spec_body, &mut sp_stmts);
        let sp_texts: Vec<(StmtKind, String)> = sp_stmts
            .iter()
            .filter_map(|&(k, s)| {
                let (file, lo, hi) = extents.written_range(s)?;
                Some((k, parsed.sm.text(file)[lo as usize..hi as usize].to_owned()))
            })
            .collect();
        // Every non-discarded statement kind in the specialization has its pattern extent,
        // including the `if constexpr` itself (ending at `else r = a;` in both specializations!).
        for (k, want) in [
            (StmtKind::DeclStmt, "T r = a;"),
            (StmtKind::IfStmt, "if constexpr (sizeof(T) > 4) r = r + a; else r = a;"),
            (StmtKind::IfStmt, "if (c) { r = r + 1; } else r = r + 2;"),
            (StmtKind::DoStmt, "do r = r + 1; while (false);"),
            (StmtKind::ForStmt, "for (int i = 0; i < 1; ++i) r = r + i;"),
            (StmtKind::WhileStmt, "while (false) break;"),
            (StmtKind::GotoStmt, "goto L;"),
            (StmtKind::CXXTryStmt, "try { r = r + 1; } catch (...) {}"),
            (StmtKind::ReturnStmt, "return r;"),
        ] {
            assert!(has_stmt(&pat_texts, k, want), "pattern missing ({k:?}, {want:?})");
            assert!(
                has_stmt(&sp_texts, k, want),
                "spec missing ({k:?}, {want:?}) in {sp_texts:#?}"
            );
        }
    }
}

#[test]
fn error_recovery_null_stmt_is_none() {
    let src = "void f(bool c) { if (c) +; }\n";
    let p = parse_with(src, Std::Cxx20, true);
    let tree = TreeStmtExtents::new(&p.tu.ast);
    let if_s = (1..=p.tu.ast.stmts.len())
        .map(|i| StmtId::new(i as u32))
        .find(|&s| p.tu.ast.stmts.get(s).kind() == StmtKind::IfStmt)
        .expect("IfStmt");
    let then_s = p.tu.ast.stmts.if_data(if_s).then.expect("error recovery NullStmt");
    assert_eq!(p.tu.ast.stmts.get(then_s).kind(), StmtKind::NullStmt);
    assert_eq!(tree.get(then_s), None, "error-recovery NullStmt must be None");
    assert_eq!(tree.get(if_s), None, "IfStmt ending in error-recovery NullStmt must be None");
}

#[test]
fn for_init_decltype_starts_at_decltype() {
    let src = r"
struct S {
  using type = int;
  int v = 1;
  S() = default;
  S(const S&) = default;
  S& operator=(const S&) = default;
  ~S() = default;
};
int f(S s) {
  for (decltype(s)::type i = 0; i < 2; ++i) {}
  return 0;
}
";
    let p = parse_with(src, Std::Cxx20, false);
    let texts = stmt_texts(&p);
    // `for (decltype(s)::type i = 0; ...)` DeclStmt starts at `decltype`, not `::`.
    assert!(has_stmt(&texts, StmtKind::DeclStmt, "decltype(s)::type i = 0;"), "{texts:#?}");
}

const SPECIAL_BODIES: &str = r"
struct Member { ~Member() {} };
struct In {
  Member m;
  int i = 1;
  In() = default;
  In(const In&) = default;
  In(In&&) = default;
  In& operator=(const In&) = default;
  In& operator=(In&&) = default;
  ~In() = default;
};
struct Out {
  Member m;
  int i = 1;
  Out();
  Out(const Out&);
  Out(Out&&);
  Out& operator=(const Out&);
  Out& operator=(Out&&);
  ~Out() noexcept;
};
Out::Out() = default;
Out::Out(const Out&) = default;
Out::Out(Out&&) = default;
Out& Out::operator=(const Out&) = default;
Out& Out::operator=(Out&&) = default;
Out::~Out() noexcept = default;
struct Implicit { Member m; int i = 1; };
template<class T> void use() {
  T a, b(a), c(static_cast<T&&>(b));
  a = b;
  a = static_cast<T&&>(c);
}
template void use<In>();
template void use<Out>();
template void use<Implicit>();
";

#[test]
fn defaulted_special_body_anchors_match_clang() {
    let source = SPECIAL_BODIES;
    let in_class = source.split("struct Out").next().unwrap();
    let out_start = source.find("Out::Out").unwrap();
    let out_of_line = &source[out_start..];
    let explicit: Vec<_> = in_class.match_indices("default").map(|(at, _)| (at + 6, 1)).collect();
    let out: Vec<_> = out_of_line
        .match_indices(" = default")
        .map(|(at, _)| {
            let (anchor, len) = if out_of_line[..at].ends_with("noexcept") {
                (at - "noexcept".len(), "noexcept".len())
            } else {
                (at - 1, 1)
            };
            (out_start + anchor, len)
        })
        .collect();
    let implicit = [(source.find("Implicit").unwrap(), "Implicit".len()); 6];

    for compat in [19, 22] {
        let p = parse_with_compat(source, Std::Cxx20, false, compat);
        let ast = &p.tu.ast;
        let tree = TreeStmtExtents::new(ast);
        let extents = StmtExtents::new(ast, &p.sm, &p.interner, LexOptions::new(p.std));
        for (name, expected) in [
            ("In", explicit.as_slice()),
            ("Out", out.as_slice()),
            ("Implicit", implicit.as_slice()),
        ] {
            assert_eq!(expected.len(), 6);
            let class = ast.symbols().intern(name);
            let mut actual = Vec::new();
            for d in ast.decls.ids() {
                let Some(f) = ast.decls.function(d) else { continue };
                let Some(body) = f.body else { continue };
                let owner = ast.decls.get(d).ctx().and_then(|c| ast.decls.get(c).name().as_ident());
                if f.spec.defaulted() == Defaulted::No || owner != Some(class) {
                    continue;
                }
                assert_eq!(ast.stmts.get(body).kind(), StmtKind::CompoundStmt);
                let (_, start, end) = extents.written_range(body).expect("defaulted body extent");
                actual.push((start as usize, (end - start) as usize));
                for child in ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)) {
                    assert_eq!(tree.get(child), None, "synthesized child {child:?}");
                }
            }
            actual.sort_unstable();
            assert_eq!(actual, expected, "{name} at compat {compat}");
        }
    }
}

#[test]
fn defaulted_body_keeps_macro_spelling_anchor() {
    let source = "#define DEF default\nstruct A { int i = 1; A() = DEF; };\nA a;\n";
    let p = parse_with(source, Std::Cxx20, false);
    let ast = &p.tu.ast;
    let body = ast
        .decls
        .ids()
        .find_map(|d| {
            let f = ast.decls.function(d)?;
            (f.spec.defaulted() == Defaulted::Explicit).then_some(f.body).flatten()
        })
        .expect("explicitly defaulted body");
    let (first, last) = TreeStmtExtents::new(ast).get(body).expect("macro anchor");
    assert_eq!(first, last);
    assert!(first.is_macro());
    assert_eq!(
        p.sm.offset_of(p.sm.spelling_loc(first)).unwrap().1,
        source.find("default").unwrap() as u32 + 6
    );
    assert_eq!(
        p.sm.offset_of(p.sm.expansion_loc(first)).unwrap().1,
        source.rfind("DEF").unwrap() as u32
    );
}

#[test]
fn instantiated_defaulted_bodies_use_the_pattern_definition_range() {
    let source = r"
template<class T> struct A {
  T i = 1;
  A() = default;
  A(A&&);
};
template<class T> A<T>::A(A&&) = default;
void use() { A<int> a, b(static_cast<A<int>&&>(a)); }
";
    for compat in [19, 22] {
        let p = parse_with_compat(source, Std::Cxx20, false, compat);
        let ast = &p.tu.ast;
        let extents = StmtExtents::new(ast, &p.sm, &p.interner, LexOptions::new(p.std));
        let mut actual: Vec<_> = ast
            .decls
            .ids()
            .filter_map(|d| {
                if ast.decls.get(d).kind() != DeclKind::CXXConstructor
                    || ast.instantiated_from(d).is_none()
                {
                    return None;
                }
                let body = ast.decls.function(d)?.body?;
                let (_, start, end) =
                    extents.written_range(body).expect("instantiated defaulted body");
                assert_eq!(end, start + 1);
                Some(start as usize)
            })
            .collect();
        actual.sort_unstable();
        assert_eq!(
            actual,
            [source.find("default").unwrap() + 6, source.find(") = default;\nvoid").unwrap()]
        );
    }
}

const DEFAULTED_COMPARISONS: &str = r"
namespace std {
struct strong_ordering {
  int v;
  constexpr strong_ordering(int x) : v(x) {}
  constexpr operator int() const { return v; }
  static const strong_ordering less, equal, equivalent, greater;
};
inline constexpr strong_ordering strong_ordering::less = -1;
inline constexpr strong_ordering strong_ordering::equal = 0;
inline constexpr strong_ordering strong_ordering::equivalent = 0;
inline constexpr strong_ordering strong_ordering::greater = 1;
}

struct Equal {
  int n;
  bool operator==(const Equal&) const = default;
  bool operator!=(const Equal&) const = default;
};

struct ThreeWay {
  int n;
  auto operator<=>(const ThreeWay&) const = default;
};

struct FriendEqual {
  int n;
  friend bool operator==(const FriendEqual&, const FriendEqual&) = default;
};

struct FriendThreeWay {
  int n;
  friend auto operator<=>(const FriendThreeWay&, const FriendThreeWay&) = default;
};

struct Out {
  int n;
  std::strong_ordering operator<=>(const Out&) const;
  bool operator==(const Out&) const;
};
std::strong_ordering Out::operator<=>(const Out&) const = default;
bool Out::operator==(const Out&) const = default;

struct OutFriend {
  int n;
  friend std::strong_ordering operator<=>(const OutFriend&, const OutFriend&);
  friend bool operator==(const OutFriend&, const OutFriend&);
};
std::strong_ordering operator<=>(const OutFriend&, const OutFriend&) = default;
bool operator==(const OutFriend&, const OutFriend&) = default;

template<class T> struct Inst {
  T n;
  auto operator<=>(const Inst&) const = default;
};
template<class T> struct OutInst {
  T n;
  bool operator==(const OutInst&) const;
};
template<class T> bool OutInst<T>::operator==(const OutInst&) const = default;

#define DEFAULT default
struct Macro {
  int n;
  auto operator<=>(const Macro&) const = DEFAULT;
};

bool use() {
  return Equal{} == Equal{} && Equal{} != Equal{} &&
         ThreeWay{} == ThreeWay{} && (ThreeWay{} <=> ThreeWay{}) == 0 &&
         FriendEqual{} == FriendEqual{} && FriendThreeWay{} == FriendThreeWay{} &&
         (FriendThreeWay{} <=> FriendThreeWay{}) == 0 &&
         Out{} == Out{} && (Out{} <=> Out{}) == 0 &&
         OutFriend{} == OutFriend{} && (OutFriend{} <=> OutFriend{}) == 0 &&
         Inst<int>{} == Inst<int>{} && (Inst<int>{} <=> Inst<int>{}) == 0 &&
         OutInst<int>{} == OutInst<int>{} && Macro{} == Macro{} &&
         (Macro{} <=> Macro{}) == 0;
}
";

#[test]
fn defaulted_comparison_body_anchors_match_clang() {
    let source = DEFAULTED_COMPARISONS;
    let mut expected = Vec::new();
    for (written, anchor_len, count) in [
        ("operator==(const Equal&) const = default", 1, 1),
        ("operator!=(const Equal&) const = default", 1, 1),
        ("operator<=>(const ThreeWay&) const = default", 1, 2),
        ("operator==(const FriendEqual&, const FriendEqual&) = default", 1, 1),
        ("operator<=>(const FriendThreeWay&, const FriendThreeWay&) = default", 1, 2),
        ("Out::operator<=>(const Out&) const", 5, 1),
        ("Out::operator==(const Out&) const", 5, 1),
        ("operator<=>(const Inst&) const = default", 1, 2),
        ("OutInst<T>::operator==(const OutInst&) const", 5, 1),
    ] {
        let end = source.find(written).unwrap() + written.len();
        expected.extend(std::iter::repeat_n((end - anchor_len, anchor_len), count));
    }
    for written in [
        "operator<=>(const OutFriend&, const OutFriend&) = default",
        "operator==(const OutFriend&, const OutFriend&) = default",
    ] {
        expected.push((source.find(written).unwrap() + written.find(')').unwrap(), 1));
    }
    expected.sort_unstable();
    let macro_spelling =
        source.find("#define DEFAULT default").unwrap() + "#define DEFAULT default".len() - 1;
    let macro_expansion = source.rfind("= DEFAULT").unwrap() + 2;

    for compat in [19, 22] {
        let p = parse_with_compat(source, Std::Cxx20, false, compat);
        let ast = &p.tu.ast;
        let tree = TreeStmtExtents::new(ast);
        let bytes = StmtExtents::new(ast, &p.sm, &p.interner, LexOptions::new(p.std));
        let mut actual = Vec::new();
        let mut macro_anchors = 0;
        for d in ast.decls.ids() {
            let name = ast.names.view(ast.decls.get(d).name());
            if !matches!(
                name,
                DeclNameView::Operator(
                    OverloadedOperator::EqualEqual
                        | OverloadedOperator::ExclaimEqual
                        | OverloadedOperator::Spaceship
                )
            ) {
                continue;
            }
            let Some(body) = ast.decls.function(d).and_then(|f| f.body) else { continue };
            assert_eq!(ast.stmts.get(body).kind(), StmtKind::CompoundStmt);
            let (first, last) = tree.get(body).expect("defaulted comparison body extent");
            assert_eq!(first, last);
            if first.is_macro() {
                let spelling = p.sm.offset_of(p.sm.spelling_loc(first)).unwrap().1;
                let expansion = p.sm.offset_of(p.sm.expansion_loc(first)).unwrap().1;
                assert_eq!(spelling as usize, macro_spelling);
                assert_eq!(expansion as usize, macro_expansion);
                macro_anchors += 1;
            } else {
                let (_, start, end) = bytes.written_range(body).expect("defaulted body bytes");
                actual.push((start as usize, (end - start) as usize));
            }
            for child in ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)) {
                assert_eq!(tree.get(child), None, "synthesized child {child:?}");
            }
        }
        actual.sort_unstable();
        assert_eq!(actual, expected, "compat {compat}");
        assert_eq!(macro_anchors, 2, "compat {compat}");
    }
}
