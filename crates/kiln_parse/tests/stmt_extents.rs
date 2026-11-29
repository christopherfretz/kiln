//! Written extents of statements (spec/ast.md §26, WP-3702): every
//! `StmtKind` has the extent of its written text (including the terminating
//! `;` where the grammar ends in one), unwritten/desugared/error-recovery
//! statements have `None`, macro locations follow §21's one-file-range rule,
//! and instantiated statements keep the pattern's extent.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::written_stmts;
use kiln_ast::ids::StmtId;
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
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std, ..ParseOptions::default() };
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
fn defaulted_member_bodies_are_none_and_for_init_decltype_starts_at_decltype() {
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
    let tree = TreeStmtExtents::new(&p.tu.ast);
    let texts = stmt_texts(&p);
    // `for (decltype(s)::type i = 0; ...)` DeclStmt starts at `decltype`, not `::`.
    assert!(has_stmt(&texts, StmtKind::DeclStmt, "decltype(s)::type i = 0;"), "{texts:#?}");
    // Defaulted special members' synthesized CompoundStmt bodies have no written extent.
    for i in 1..=p.tu.ast.decls.len() {
        let d = kiln_ast::DeclId::new(i as u32);
        if let Some(f) = p.tu.ast.decls.function(d)
            && f.spec.defaulted() != kiln_ast::decl::Defaulted::No
            && let Some(body) = f.body
        {
            assert_eq!(tree.get(body), None, "defaulted body {body:?} must be None");
        }
    }
}
