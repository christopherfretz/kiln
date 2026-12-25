//! Written-expression reachability and completeness (WP-3784, spec/ast.md).
//!
//! Verifies that every written expression in a translation unit (groups 0-7
//! plus a conformance completeness check) is reachable from its owning
//! declaration or type via `decl_written_exprs`, `TypeContext::written_exprs`,
//! `for_each_written_expr`, and expression/statement walks.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclKind, FriendTarget};
use kiln_ast::dump::{DumpOptions, for_each_written_expr, written_stmts};
use kiln_ast::expr::{ExprKind, UnaryOp};
use kiln_ast::expr_extent::WrittenExtents;
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::templates::SpecKind;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::LexOptions;
use kiln_parse::{ConstexprLimits, ExprExtents, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

struct Parsed {
    sm: SourceManager,
    interner: Arc<Interner>,
    ast: Ast,
}

fn parse(src: &str) -> Parsed {
    parse_opt(src, false).expect("parse/sema errors")
}

fn parse_opt_with(src: &str, allow_errors: bool, reflection: bool) -> Result<Parsed, Vec<String>> {
    let sm = SourceManager::new();
    let main: FileId = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std: kiln_lex::Std::Cxx26, reflection, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, main, &engine, target, &opts, ConstexprLimits::default());
    let errs: Vec<_> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    drop(engine);
    if !errs.is_empty() {
        if allow_errors {
            return Err(errs);
        }
        panic!("parse/sema errors: {errs:?}\n{src}");
    }
    Ok(Parsed { sm, interner, ast: tu.ast })
}

fn parse_opt(src: &str, allow_errors: bool) -> Option<Parsed> {
    parse_opt_with(src, allow_errors, false).ok()
}

impl Parsed {
    fn line(&self, loc: Loc) -> u32 {
        self.sm.line_col(loc).map_or(0, |lc| lc.line)
    }

    fn named(&self, name: &str, kind: DeclKind) -> Vec<DeclId> {
        self.ast
            .decls
            .ids()
            .filter(|&d| {
                let n = self.ast.decls.get(d);
                n.kind() == kind
                    && n.name().as_ident().is_some_and(|s| self.ast.symbols().as_str(s) == name)
            })
            .collect()
    }

    fn one(&self, name: &str, kind: DeclKind) -> DeclId {
        let all = self.named(name, kind);
        assert_eq!(all.len(), 1, "expected 1 {kind:?} {name:?}, found {all:?}");
        all[0]
    }

    /// Expands expression roots through `ExprArena::children` and expression
    /// type/template-arg/NNS operands.
    fn expand_exprs(&self, roots: Vec<ExprId>) -> HashSet<ExprId> {
        let ast = &self.ast;
        let mut reached = HashSet::new();
        let mut todo = roots;
        while let Some(e) = todo.pop() {
            if !reached.insert(e) {
                continue;
            }
            todo.extend(ast.exprs.children(e, &ast.lists));
            ast.expr_written_exprs(e, &mut todo);
        }
        reached
    }

    /// Returns all `CallExpr` lines naming `callee` reachable from `roots`.
    fn call_lines(&self, roots: Vec<ExprId>, callee: &str) -> Vec<u32> {
        let ast = &self.ast;
        let mut lines: Vec<u32> = self
            .expand_exprs(roots)
            .into_iter()
            .filter(|&e| ast.exprs.get(e).kind() == ExprKind::CallExpr)
            .filter(|&e| {
                self.expand_exprs(vec![ast.exprs.callee(e)]).into_iter().any(|r| {
                    matches!(
                        ast.exprs.get(r).kind(),
                        ExprKind::DeclRefExpr | ExprKind::UnresolvedLookupExpr
                    ) && match ast.exprs.get(r).kind() {
                        ExprKind::DeclRefExpr => ast
                            .decls
                            .get(ast.exprs.decl(r))
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == callee),
                        ExprKind::UnresolvedLookupExpr => ast
                            .unresolved_name(r)
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == callee),
                        _ => false,
                    }
                })
            })
            .map(|e| self.line(ast.exprs.get(e).loc()))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        lines
    }

    /// Returns all `DeclRefExpr` lines naming `ident` reachable from `roots`.
    fn ref_lines(&self, roots: Vec<ExprId>, ident: &str) -> Vec<u32> {
        let ast = &self.ast;
        let mut lines: Vec<u32> = self
            .expand_exprs(roots)
            .into_iter()
            .filter(|&e| ast.exprs.get(e).kind() == ExprKind::DeclRefExpr)
            .filter(|&e| {
                ast.decls
                    .get(ast.exprs.decl(e))
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == ident)
            })
            .map(|e| self.line(ast.exprs.get(e).loc()))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        lines
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "full AST reachability walk across decls, stmts, and exprs"
)]
fn walk_reachable(ast: &Ast) -> HashSet<ExprId> {
    let mut reached: HashSet<ExprId> = HashSet::new();
    let mut todo: Vec<ExprId> = Vec::new();
    let mut seen_stmts: HashSet<StmtId> = HashSet::new();

    let dopts = DumpOptions { all_files: true, ..DumpOptions::default() };
    for_each_written_expr(ast, &dopts, |e, _| todo.push(e));
    for s in written_stmts(ast) {
        seen_stmts.insert(s);
    }

    for d in ast.decls.ids() {
        ast.decl_written_exprs(d, &mut todo);
        if let Some(f) = ast.decls.function(d) {
            if let Some(&r) = ast.templates.trailing_requires.get(d) {
                todo.push(r);
            }
            if let Some(&m) = ast.decls.cold.delete_message.get(d) {
                todo.push(m);
            }
            for ci in ast.ctor_inits(d) {
                todo.push(ci.init);
            }
            if let Some(pmi) = ast.templates.pattern_mem_inits.get(d) {
                for init in &pmi.inits {
                    if let kiln_ast::templates::PatternMemInitId::Type { ty, .. } = init.id {
                        ast.types.written_exprs(ty, &mut todo);
                    }
                    match &init.init {
                        kiln_ast::templates::PatternMemInitArgs::Paren { args, .. } => {
                            todo.extend(args.iter().copied());
                        }
                        kiln_ast::templates::PatternMemInitArgs::List(e) => todo.push(*e),
                    }
                }
            }
            if let Some(b) = f.body {
                seen_stmts.insert(b);
            }
        }
        if let Some(&c) = ast.decls.cold.contracts.get(d) {
            for s in ast.lists.iter::<StmtId>(c) {
                seen_stmts.insert(s);
            }
        }
        if let Some(v) = ast.decls.var(d) {
            todo.extend(v.init);
        }
        if let Some(p) = ast.decls.param(d) {
            todo.extend(p.default_arg);
        }
        if let Some(f) = ast.decls.field(d) {
            todo.extend(f.bit_width);
            todo.extend(f.init);
        }
        if let Some(e) = ast.decls.enumerator(d) {
            todo.extend(e.init);
        }
        if let Some(s) = ast.decls.static_assert(d) {
            todo.push(s.cond);
            todo.extend(s.message);
        }
        if let Some(s) = ast.file_scope_asm_string(d) {
            todo.push(s);
        }
        if let Some(e) = ast.decls.binding_expr(d) {
            todo.push(e);
        }
        if let Some(tp) = ast.template_parm(d) {
            if let Some(a) = ast.templates.defaults.get(d).copied() {
                match a.view() {
                    kiln_ast::types::ArgView::Type(t) => ast.types.written_exprs(t, &mut todo),
                    kiln_ast::types::ArgView::Expr { expr, .. } => todo.push(expr),
                    kiln_ast::types::ArgView::Pack(l) => ast.types.written_arg_exprs(l, &mut todo),
                    _ => {}
                }
            }
            if let Some(c) = tp.constraint {
                todo.push(c);
            }
        }
        if let Some(ti) = ast.template_info(d) {
            if let Some(c) = ti.constraint {
                todo.push(c);
            }
            if let Some(r) = ast.templates.param_list(ti.params).requires {
                todo.push(r);
            }
        }
        if let Some((_, ps)) = ast.partial_spec_info(d)
            && let Some(r) = ast.templates.param_list(ps.params).requires
        {
            todo.push(r);
        }
    }

    let mut stmt_work: Vec<StmtId> = seen_stmts.iter().copied().collect();
    let drain_stmts = |stmt_work: &mut Vec<StmtId>,
                       seen_stmts: &mut HashSet<StmtId>,
                       todo: &mut Vec<ExprId>| {
        while let Some(s) = stmt_work.pop() {
            let stmts = &ast.stmts;
            let mut push_s = |o: Option<StmtId>| {
                if let Some(c) = o
                    && seen_stmts.insert(c)
                {
                    stmt_work.push(c);
                }
            };
            match stmts.get(s).kind() {
                kiln_ast::stmt::StmtKind::CompoundStmt => {
                    for c in ast.lists.iter::<StmtId>(stmts.compound_body(s)) {
                        push_s(Some(c));
                    }
                }
                kiln_ast::stmt::StmtKind::ExprStmt => todo.push(stmts.expr_stmt_expr(s)),
                kiln_ast::stmt::StmtKind::IfStmt => {
                    let i = *stmts.if_data(s);
                    push_s(i.init);
                    todo.extend(i.cond);
                    push_s(i.then);
                    push_s(i.els);
                }
                kiln_ast::stmt::StmtKind::SwitchStmt => {
                    let w = *stmts.switch_data(s);
                    push_s(w.init);
                    todo.push(w.cond);
                    push_s(Some(w.body));
                }
                kiln_ast::stmt::StmtKind::CaseStmt => {
                    let c = *stmts.case_data(s);
                    todo.push(c.lhs);
                    todo.extend(c.rhs);
                    push_s(Some(c.sub));
                }
                kiln_ast::stmt::StmtKind::DefaultStmt => push_s(Some(stmts.default_sub(s))),
                kiln_ast::stmt::StmtKind::LabelStmt => push_s(Some(stmts.sub_stmt(s))),
                kiln_ast::stmt::StmtKind::AttributedStmt => {
                    for a in ast.lists.iter::<kiln_ast::ids::AttrId>(stmts.stmt_attrs(s)) {
                        ast.attr_written_exprs(a, todo);
                    }
                    push_s(Some(stmts.sub_stmt(s)));
                }
                kiln_ast::stmt::StmtKind::WhileStmt | kiln_ast::stmt::StmtKind::ForStmt => {
                    let l = *stmts.loop_data(s);
                    push_s(l.init);
                    todo.extend(l.cond);
                    todo.extend(l.inc);
                    push_s(l.body);
                }
                kiln_ast::stmt::StmtKind::DoStmt => {
                    let l = *stmts.loop_data(s);
                    push_s(l.body);
                    todo.extend(l.cond);
                }
                kiln_ast::stmt::StmtKind::CXXForRangeStmt => {
                    let r = *stmts.range_for_data(s);
                    push_s(r.init);
                    todo.extend(r.cond);
                    todo.extend(r.inc);
                    push_s(Some(r.body));
                }
                kiln_ast::stmt::StmtKind::CXXExpansionStmt => {
                    let x = *stmts.expansion_data(s);
                    push_s(x.init);
                    todo.extend(ast.lists.iter::<ExprId>(x.exprs));
                    todo.extend(x.range_init);
                    push_s(Some(x.body));
                }
                kiln_ast::stmt::StmtKind::ReturnStmt => todo.extend(stmts.return_value(s)),
                kiln_ast::stmt::StmtKind::IndirectGotoStmt => {
                    todo.push(stmts.indirect_goto_target(s));
                }
                kiln_ast::stmt::StmtKind::ContractAssertStmt => todo.push(stmts.contract_cond(s)),
                kiln_ast::stmt::StmtKind::CoreturnStmt => {
                    todo.extend(stmts.coreturn_operand(s));
                    todo.extend(stmts.coreturn_promise_call(s));
                }
                kiln_ast::stmt::StmtKind::GCCAsmStmt => {
                    for op in stmts.asm_operands(s) {
                        todo.push(op.expr);
                    }
                }
                kiln_ast::stmt::StmtKind::CXXTryStmt => {
                    push_s(Some(stmts.try_block(s)));
                    for h in ast.lists.iter::<StmtId>(stmts.try_handlers(s)) {
                        push_s(Some(h));
                    }
                }
                kiln_ast::stmt::StmtKind::CXXCatchStmt => push_s(Some(stmts.catch_block(s))),
                _ => {}
            }
        }
    };

    drain_stmts(&mut stmt_work, &mut seen_stmts, &mut todo);

    while let Some(e) = todo.pop() {
        if !reached.insert(e) {
            continue;
        }
        todo.extend(ast.exprs.children(e, &ast.lists));
        ast.expr_written_exprs(e, &mut todo);
        match ast.exprs.get(e).kind() {
            ExprKind::StmtExpr => {
                let b = ast.exprs.stmt_expr_body(e);
                if seen_stmts.insert(b) {
                    stmt_work.push(b);
                }
            }
            ExprKind::LambdaExpr => {
                let l = ast.exprs.lambda(e);
                if let Some(b) = l.body
                    && seen_stmts.insert(b)
                {
                    stmt_work.push(b);
                }
            }
            _ => {}
        }
        drain_stmts(&mut stmt_work, &mut seen_stmts, &mut todo);
    }
    reached
}

/// Group 0: converted non-type template arguments (`S<n::k>`) keep `n::k`
/// reachable from the owning declaration (`decl_written_exprs`) across type
/// template-ids, explicit specializations, partial specializations, and
/// explicit instantiations.
#[test]
fn group0_converted_nontype_template_arg_reaches_written_expr() {
    let src = "\
namespace n { constexpr int k = 1; }
template<int N> struct S {};
template<> struct S<n::k> {};
S<n::k> v;
template<class T, int N> struct P {};
template<class T> struct P<T, n::k> {};
template<int N> struct E {};
template struct E<n::k>;
";
    let p = parse(src);
    let ast = &p.ast;

    // Variable of type `S<n::k>`: owner is `v`.
    let v = p.one("v", DeclKind::Var);
    let mut out = Vec::new();
    ast.decl_written_exprs(v, &mut out);
    assert_eq!(p.ref_lines(out, "k"), [4], "S<n::k> variable type");

    // Explicit specialization `template<> struct S<n::k> {}`: owner is the spec.
    let s_spec = p
        .named("S", DeclKind::CXXRecord)
        .into_iter()
        .find(|&d| {
            ast.spec_info(d).is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
        })
        .expect("S<1> explicit spec");
    let mut out = Vec::new();
    ast.decl_written_exprs(s_spec, &mut out);
    assert_eq!(p.ref_lines(out, "k"), [3], "S<n::k> explicit specialization");

    // Partial specialization `template<class T> struct P<T, n::k> {}`: owner is the partial spec.
    let p_part = p
        .named("P", DeclKind::CXXRecord)
        .into_iter()
        .find(|&d| ast.partial_spec_info(d).is_some())
        .expect("P<T, 1> partial spec");
    let mut out = Vec::new();
    ast.decl_written_exprs(p_part, &mut out);
    assert_eq!(p.ref_lines(out, "k"), [6], "P<T, n::k> partial specialization");

    // Explicit instantiation `template struct E<n::k>;`: owner is the explicit inst.
    let e_inst = p
        .named("E", DeclKind::CXXRecord)
        .into_iter()
        .find(|&d| {
            ast.spec_info(d)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitInstantiationDefinition)
        })
        .expect("E<1> explicit inst");
    let mut out = Vec::new();
    ast.decl_written_exprs(e_inst, &mut out);
    assert_eq!(p.ref_lines(out, "k"), [8], "E<n::k> explicit instantiation");
}

/// Group 1: noexcept-specifier expressions on a template pattern, on an
/// explicit instantiation (both instantiated and written), and on a friend
/// specialization are reached from their owning declaration.
#[test]
fn group1_noexcept_specifier_on_explicit_inst_and_friend_spec() {
    let src = "\
constexpr int f(int) { return 4; }
constexpr int f(long) { return 8; }
template<class T> void g(T) noexcept(noexcept(f(T()))) {}
template void g<int>(int);
template void g<long>(long) noexcept(noexcept(f(1L)));
struct Host {
  friend void g<short>(short) noexcept(noexcept(f(1L)));
};
";
    let p = parse(src);
    let ast = &p.ast;

    let gs = p.named("g", DeclKind::Function);
    // Pattern `g` owns line 3.
    let g_pat = gs.iter().copied().find(|&d| ast.described_template(d).is_some()).expect("pattern");
    let mut out = Vec::new();
    ast.decl_written_exprs(g_pat, &mut out);
    assert_eq!(p.call_lines(out, "f"), [3], "pattern g noexcept");

    // Explicit instantiation `template void g<long>(long) noexcept(noexcept(f(1L)));`
    // owns BOTH the instantiated noexcept (line 3) and the written noexcept (line 5).
    let g_long = gs
        .iter()
        .copied()
        .find(|&d| {
            ast.spec_info(d).is_some_and(|(_, i)| {
                i.kind == SpecKind::ExplicitInstantiationDefinition
                    && ast.types.args(i.args).first().is_some_and(|a| {
                        matches!(
                            a.view(),
                            kiln_ast::types::ArgView::Type(q)
                                if ast.types.canonical_view(q)
                                    == kiln_ast::types::TypeView::Builtin(
                                        kiln_ast::types::BuiltinType::Long
                                    )
                        )
                    })
            })
        })
        .expect("g<long> explicit inst");
    let mut out = Vec::new();
    ast.decl_written_exprs(g_long, &mut out);
    let lines = p.call_lines(out, "f");
    assert!(lines.contains(&5), "g<long> explicit inst written noexcept missing: {lines:?}");

    // Friend specialization `friend void g<short>(short) noexcept(noexcept(f(1L)));`
    // owns line 7 via its `Friend` declaration.
    let friend_decl = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Friend
                && matches!(ast.decls.friend_target(d), FriendTarget::Decl(_))
        })
        .expect("friend specialization decl");
    let mut out = Vec::new();
    ast.decl_written_exprs(friend_decl, &mut out);
    assert_eq!(p.call_lines(out, "f"), [7], "friend specialization written noexcept");
}

/// Group 1 (dependent friend specialization): late-parsed `noexcept(noexcept(f(t)))`
/// and `pre(t > 0)` replay with the friend declarator's parameters in scope and
/// stay reachable from the `Friend` declaration.
#[test]
fn group1_dependent_friend_spec_late_noexcept_and_contract() {
    let src = "\
constexpr int f(int) { return 0; }
constexpr int f(long) { return 0; }
template<class T> void g(T) noexcept(noexcept(f(T()))) {}
template<class T> struct A {
  friend void g<T>(T t) noexcept(noexcept(f(t)));
};
A<short> a;
template<class T> void h(T t) pre(t > 0) {}
template<class T> struct B {
  friend void h<T>(T t) pre(t > 0);
};
B<int> b;
";
    let p = parse(src);
    let ast = &p.ast;

    let mut friend_calls = Vec::new();
    let mut friend_t_refs = Vec::new();
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::Friend {
            continue;
        }
        let mut out = Vec::new();
        ast.decl_written_exprs(d, &mut out);
        friend_calls.extend(p.call_lines(out.clone(), "f"));
        friend_t_refs.extend(p.ref_lines(out, "t"));
    }
    friend_calls.sort_unstable();
    friend_calls.dedup();
    friend_t_refs.sort_unstable();
    friend_t_refs.dedup();
    assert_eq!(friend_calls, [5], "dependent friend spec noexcept f(t)");
    assert_eq!(friend_t_refs, [5, 10], "parameter t resolved in both noexcept and pre");
}

/// Group 2: a declarator qualifier's template arguments (`int X<f(1L)>::m = 0;`)
/// are reached from the redeclared member via `decl_written_exprs`.
#[test]
fn group2_declarator_qualifier_template_args() {
    let src = "\
constexpr int f(int) { return 4; }
constexpr int f(long) { return 8; }
template<int N> struct X { static int m; };
template<int N> int X<N>::m = 0;
template<> int X<f(1L)>::m = 0;
struct Plain { static int s; };
template<int N> using AL = Plain;
int AL<f(1L)>::s = 0;
";
    let p = parse(src);
    let ast = &p.ast;

    let m_spec = p
        .named("m", DeclKind::Var)
        .into_iter()
        .find(|&d| p.line(ast.decls.get(d).loc()) == 5)
        .expect("redeclared X<f(1L)>::m");
    let mut out = Vec::new();
    ast.decl_written_exprs(m_spec, &mut out);
    assert_eq!(p.call_lines(out, "f"), [5], "X<f(1L)>::m declarator qualifier");

    let s_redecl = p
        .named("s", DeclKind::Var)
        .into_iter()
        .find(|&d| p.line(ast.decls.get(d).loc()) == 8)
        .expect("redeclared AL<f(1L)>::s");
    let mut out = Vec::new();
    ast.decl_written_exprs(s_redecl, &mut out);
    assert_eq!(p.call_lines(out, "f"), [8], "AL<f(1L)>::s declarator qualifier");
}

/// Group 3: a `_BitInt(N)` width expression — both direct and from a macro —
/// is reached from the type via `TypeContext::written_exprs` and `decl_written_exprs`.
#[test]
fn group3_bit_int_width_direct_and_macro() {
    let src = "\
constexpr int f(int) { return 4; }
constexpr int f(long) { return 8; }
#define SZ f(1L)
_BitInt(f(1L)) bi_direct = 0;
_BitInt(SZ) bi_macro = 0;
unsigned _BitInt(f(1L)) bi_unsigned = 0;
";
    let p = parse(src);
    let ast = &p.ast;

    for (name, want_exp, want_spell) in
        [("bi_direct", 4u32, 4u32), ("bi_macro", 5u32, 3u32), ("bi_unsigned", 6u32, 6u32)]
    {
        let d = p.one(name, DeclKind::Var);
        let ty = ast.decls.get(d).ty().expect("var type");
        let mut t_out = Vec::new();
        ast.types.written_exprs(ty, &mut t_out);
        assert!(!t_out.is_empty(), "{name}: TypeContext::written_exprs missed _BitInt width");
        let mut d_out = Vec::new();
        ast.decl_written_exprs(d, &mut d_out);
        let spell = p.sm.line_col(p.sm.spelling_loc(ast.exprs.get(d_out[0]).loc())).unwrap().line;
        assert_eq!(spell, want_spell, "{name}: spelling line");
        assert_eq!(
            p.call_lines(d_out, "f"),
            [want_exp],
            "{name}: decl_written_exprs missed _BitInt width"
        );
    }
}

/// Group 4: a placeholder type-constraint's arguments (`C<f(1L)> auto x = ...;`,
/// deduced return, multi-redecl deduced return, and `new C<f(1L)> auto(0)`)
/// are reached from their owning variable / function / expression.
#[test]
fn group4_placeholder_type_constraint_arguments() {
    let src = "\
constexpr int f(int) { return 4; }
constexpr int f(long) { return 8; }
template<class T, int N> concept C = true;
C<f(1L)> auto x = 0;
C<f(1L)> auto g() { return 0; }
int *mk() { return new C<f(1L)> auto(0); }
";
    let p = parse(src);
    let ast = &p.ast;

    let x = p.one("x", DeclKind::Var);
    let mut out = Vec::new();
    ast.decl_written_exprs(x, &mut out);
    assert_eq!(p.call_lines(out, "f"), [4], "C<f(1L)> auto variable");

    let g = p.one("g", DeclKind::Function);
    let mut out = Vec::new();
    ast.decl_written_exprs(g, &mut out);
    assert_eq!(p.call_lines(out, "f"), [5], "C<f(1L)> auto deduced return");

    let reached = walk_reachable(ast);
    let mk_calls: Vec<u32> = reached
        .iter()
        .copied()
        .filter(|&e| ast.exprs.get(e).kind() == ExprKind::CallExpr)
        .map(|e| p.line(ast.exprs.get(e).loc()))
        .collect();
    assert!(mk_calls.contains(&6), "new C<f(1L)> auto(0) not reached: {mk_calls:?}");
}

/// Group 5: an explicit instantiation's template-id arguments
/// (`template void g<f(1L)>();`) are reached from the explicit instantiation.
#[test]
fn group5_explicit_instantiation_template_id_args() {
    let src = "\
constexpr int f(int) { return 4; }
constexpr int f(long) { return 8; }
template<int N> void g() {}
template void g<f(1L)>();
template<int N> int v = N;
template int v<f(1L)>;
";
    let p = parse(src);
    let ast = &p.ast;

    let g_inst = p
        .named("g", DeclKind::Function)
        .into_iter()
        .find(|&d| {
            ast.spec_info(d)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitInstantiationDefinition)
        })
        .expect("g<8> explicit inst");
    let mut out = Vec::new();
    ast.decl_written_exprs(g_inst, &mut out);
    assert_eq!(p.call_lines(out, "f"), [4], "template void g<f(1L)>();");

    let v_inst = p
        .named("v", DeclKind::Var)
        .into_iter()
        .find(|&d| {
            ast.spec_info(d)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitInstantiationDefinition)
        })
        .expect("v<8> explicit inst");
    let mut out = Vec::new();
    ast.decl_written_exprs(v_inst, &mut out);
    assert_eq!(p.call_lines(out, "f"), [6], "template int v<f(1L)>;");
}

/// Group 6: a destructor name's template arguments (`p->~X<f(1L)>()`) are
/// reached from the `MemberExpr` / call expression.
#[test]
fn group6_destructor_name_template_args() {
    let src = "\
constexpr int f(int) { return 4; }
constexpr int f(long) { return 8; }
template<int N> struct X { ~X() {} };
void use(X<8> *p) {
  p->~X<f(1L)>();
  p->X<f(1L)>::~X<f(1L)>();
}
";
    let p = parse(src);
    let ast = &p.ast;
    let reached = walk_reachable(ast);
    let call_lines: Vec<u32> = reached
        .iter()
        .copied()
        .filter(|&e| ast.exprs.get(e).kind() == ExprKind::CallExpr)
        .map(|e| p.line(ast.exprs.get(e).loc()))
        .collect();
    assert!(call_lines.contains(&5), "p->~X<f(1L)>() not reached: {call_lines:?}");
    assert!(call_lines.contains(&6), "p->X<f(1L)>::~X<f(1L)>() not reached: {call_lines:?}");
}

/// Group 7: a `vector_size` attribute argument (`__attribute__((vector_size(f(1L))))`)
/// is reached from the type via `TypeContext::written_exprs` and `decl_written_exprs`.
#[test]
fn group7_vector_size_attribute_argument() {
    let src = "\
constexpr int f(int) { return 4; }
constexpr int f(long) { return 8; }
typedef int v_gnu __attribute__((vector_size(f(1L))));
typedef int v_ext __attribute__((ext_vector_type(f(1L))));
int x __attribute__((vector_size(f(1L))));
";
    let p = parse(src);
    let ast = &p.ast;

    for (name, kind, want_line) in [
        ("v_gnu", DeclKind::Typedef, 3u32),
        ("v_ext", DeclKind::Typedef, 4u32),
        ("x", DeclKind::Var, 5u32),
    ] {
        let d = p.one(name, kind);
        let ty = if kind == DeclKind::Typedef {
            ast.decls.typedef(d).expect("typedef").underlying
        } else {
            ast.decls.get(d).ty().expect("var type")
        };
        let mut t_out = Vec::new();
        ast.types.written_exprs(ty, &mut t_out);
        assert!(!t_out.is_empty(), "{name}: TypeContext::written_exprs missed vector_size arg");
        let mut d_out = Vec::new();
        ast.decl_written_exprs(d, &mut d_out);
        assert_eq!(
            p.call_lines(d_out, "f"),
            [want_line],
            "{name}: decl_written_exprs missed vector_size arg"
        );
    }
}

/// Completeness check: in a combined translation unit exercising all 8 groups
/// (0-7), every expression with a written extent is covered by the declaration,
/// type, expression, and statement walks (zero uncovered extents).
#[test]
fn completeness_check_all_groups_zero_orphans() {
    let src = "\
constexpr int f(int) { return 4; }
constexpr int f(long) { return 8; }
constexpr int f(short) { return 16; }
namespace n { constexpr int k = 1; }
template<int N> struct S { static constexpr int v = N; };
template<> struct S<n::k> {};
template<class T, int N> struct P {};
template<class T> struct P<T, n::k> {};
S<n::k> s_var;
template<class T> void g(T) noexcept(noexcept(f(T()))) {}
template void g<int>(int);
template void g<long>(long) noexcept(noexcept(f(1L)));
struct Host {
  friend void g<short>(short) noexcept(noexcept(f(1L)));
};
template<int N> struct X {
  static int m;
  ~X() {}
};
template<int N> int X<N>::m = 0;
template<> int X<f(1L)>::m = 1;
#define SZ f(1L)
_BitInt(f(1L)) bi_direct = 0;
_BitInt(SZ) bi_macro = 0;
template<class T, int N> concept C = true;
C<f(1L)> auto c_var = 0;
C<f(1L)> auto c_fn() { return 0; }
int *c_new() { return new C<f(1L)> auto(0); }
template<int N> void h() {}
template void h<f(1L)>();
template<int N> int tv = N;
template int tv<f(1L)>;
void destroy(X<8> *p) { p->~X<f(1L)>(); }
typedef int vec_t __attribute__((vector_size(f(1L))));
vec_t v_gnu;
";
    let p = parse(src);
    let reached = walk_reachable(&p.ast);
    let extents = WrittenExtents::new(&p.ast);
    let mut covered: HashSet<(Loc, Loc)> = HashSet::new();
    for &e in &reached {
        if let Some(sp) = extents.get(e) {
            covered.insert(sp);
        }
    }
    let mut id_uncovered = Vec::new();
    for raw in 1..=p.ast.exprs.len() as u32 {
        let e = ExprId::new(raw);
        let Some(sp) = extents.get(e) else { continue };
        if reached.contains(&e) {
            continue;
        }
        // Strict ExprId identity check: every written expression in all 8 groups
        // must be directly reached by `ExprId`, excluding only the three exact
        // transient arena-node shapes that sema intentionally discards:
        // 1. Synthetic `template_param_arg` DeclRefExpr built at an NTTP's own
        //    declaration location for an injected-class-name `X<P...>`.
        if is_nttp_param_arg(&p.ast, e) {
            continue;
        }
        // 2. Transient ADL `UnresolvedLookupExpr` built for an unqualified call
        //    before overload resolution replaces it with a reached `DeclRefExpr`
        //    at the same extent (spec/ast.md §5.1).
        if p.ast.exprs.get(e).kind() == ExprKind::UnresolvedLookupExpr && covered.contains(&sp) {
            continue;
        }
        // 3. Transient `LValueToRValue` `ImplicitCastExpr` built while folding
        //    a converted non-type template argument (`S<n::k>`), whose inner
        //    written expression IS directly reached by `ExprId`.
        if p.ast.exprs.get(e).kind() == ExprKind::ImplicitCastExpr
            && p.ast.exprs.cast_kind(e) == kiln_ast::expr::CastKind::LValueToRValue
            && p.ast.exprs.children(e, &p.ast.lists).iter().all(|c| reached.contains(c))
        {
            continue;
        }
        let kind = p.ast.exprs.get(e).kind();
        let lc = p.sm.line_col(sp.0).map(|l| (l.line, l.col));
        let ext_cov = covered.contains(&sp);
        id_uncovered.push(format!("e{raw} {kind:?}@{lc:?} (ext_covered={ext_cov})"));
    }
    assert!(id_uncovered.is_empty(), "uncovered written expr IDs: {id_uncovered:?}");
}

/// WP-4993: `&s_obj.sf<int>` and related explicit-object static member
/// function template-id forms (single, qualified, pointer/arrow, `this->`,
/// parenthesized, `[over.over]`-retargeted, and template-instantiated) have
/// zero uncovered written extents while preserving full `base.sf<args>` /
/// `&base.sf<args>` extents on the live `MemberExpr` / `UnaryOperator` nodes.
#[test]
fn member_template_id_address_zero_orphans() {
    let src = "\
struct S {
  template <typename T> static void sf(T) {}
  template <typename T> static void ov(T) {}
  template <typename T, typename U> static void ov(T, U) {}
  void in_class() {
    void (*a1)(int) = &this->sf<int>;
    void (*a2)(int) = &this->S::sf<int>;
    void (*a3)(int, double) = &this->ov<int>;
    void (*a4)(int, double) = &this->S::ov<int>;
    (void)a1; (void)a2; (void)a3; (void)a4;
  }
};
S s_obj;
S *s_ptr = &s_obj;
void (*mem_obj_decay)(int) = s_obj.sf<int>;
void (*mem_obj_addr)(int) = &s_obj.sf<int>;
void (*mem_ptr_addr)(int) = &s_ptr->sf<int>;
void (*mem_qual_addr)(int) = &s_obj.S::sf<int>;
void (*mem_paren_addr)(int) = &(s_obj.sf<int>);
void (*mem_retarget_obj)(int, double) = &s_obj.ov<int>;
void (*mem_retarget_ptr)(int, double) = &s_ptr->ov<int>;
void (*mem_retarget_qual)(int, double) = &s_obj.S::ov<int>;
template <typename C, typename T> void inst_mem(C &c, C *p) {
  void (*i1)(T) = &c.template sf<T>;
  void (*i2)(T, double) = &p->template ov<T>;
  (void)i1; (void)i2;
}
void run_inst() { inst_mem<S, int>(s_obj, s_ptr); }
";
    let p = parse(src);
    let reached = walk_reachable(&p.ast);
    let unreachable_set: HashSet<ExprId> = p.ast.unreachable_exprs().into_iter().collect();
    let extents = WrittenExtents::new(&p.ast);
    let client_ext =
        ExprExtents::new(&p.ast, &p.sm, &p.interner, LexOptions::new(ParseOptions::default().std));
    let mut reached_extents: HashSet<(Loc, Loc)> = HashSet::new();
    let mut live_texts: Vec<(ExprKind, String)> = Vec::new();
    for &e in &reached {
        if let Some(ext) = extents.get(e) {
            reached_extents.insert(ext);
        }
        if let Some((fid, b, en)) = client_ext.written_range(e) {
            live_texts.push((
                p.ast.exprs.get(e).kind(),
                p.sm.text(fid)[b as usize..en as usize].to_owned(),
            ));
        }
    }

    let mut orphans = Vec::new();
    let mut live_missed = Vec::new();
    for raw in 1..=p.ast.exprs.len() as u32 {
        let e = ExprId::new(raw);
        let Some(ext) = extents.get(e) else { continue };
        if reached.contains(&e) {
            continue;
        }
        if !reached_extents.contains(&ext) {
            let kind = p.ast.exprs.get(e).kind();
            let lc = p.sm.line_col(p.ast.exprs.get(e).loc()).map(|l| (l.line, l.col));
            let text = client_ext
                .written_range(e)
                .map(|(fid, b, en)| p.sm.text(fid)[b as usize..en as usize].to_owned());
            orphans.push(format!("e{raw} {kind:?}@{lc:?} {text:?}"));
            if !unreachable_set.contains(&e) {
                live_missed.push(format!("e{raw} {kind:?}@{lc:?}"));
            }
        }
    }
    assert!(live_missed.is_empty(), "live exprs missed: {live_missed:?}");
    assert!(orphans.is_empty(), "unexpected extent orphans: {orphans:?}");

    for (kind, text) in [
        (ExprKind::MemberExpr, "s_obj.sf<int>"),
        (ExprKind::UnaryOperator, "&s_obj.sf<int>"),
        (ExprKind::MemberExpr, "s_ptr->sf<int>"),
        (ExprKind::UnaryOperator, "&s_ptr->sf<int>"),
        (ExprKind::MemberExpr, "s_obj.S::sf<int>"),
        (ExprKind::UnaryOperator, "&s_obj.S::sf<int>"),
        (ExprKind::UnaryOperator, "&(s_obj.sf<int>)"),
        (ExprKind::MemberExpr, "this->sf<int>"),
        (ExprKind::UnaryOperator, "&this->sf<int>"),
        (ExprKind::MemberExpr, "this->S::sf<int>"),
        (ExprKind::UnaryOperator, "&this->S::sf<int>"),
        (ExprKind::MemberExpr, "s_obj.ov<int>"),
        (ExprKind::UnaryOperator, "&s_obj.ov<int>"),
        (ExprKind::MemberExpr, "s_ptr->ov<int>"),
        (ExprKind::UnaryOperator, "&s_ptr->ov<int>"),
        (ExprKind::MemberExpr, "s_obj.S::ov<int>"),
        (ExprKind::UnaryOperator, "&s_obj.S::ov<int>"),
    ] {
        assert!(
            live_texts.iter().any(|(k, t)| *k == kind && t == text),
            "missing live {kind:?} extent `{text}`"
        );
    }
}

fn cpp_files(dir: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for ent in entries.flatten() {
            let p = ent.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n == "Inputs") {
                    continue;
                }
                visit(&p, out);
            } else if p.extension().is_some_and(|e| e == "cpp") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    visit(dir, &mut out);
    out.sort();
    out
}

/// Returns true when a `written_refs` conformance file is a standalone C++ TU
/// (not a compile-fail error test and not a multi-file PCH/module consumer).
fn is_standalone_written_refs_tu(src: &str) -> bool {
    for line in src.lines() {
        let t = line.trim();
        if t.starts_with("//@ expect: compile-fail")
            || t.starts_with("//@ expect: compile-err")
            || t.starts_with("//@ module")
            || t.starts_with("//@ pch")
            || t.starts_with("import ")
            || t.starts_with("#include \"")
            || (t.starts_with("//@ flags:")
                && (t.contains("-include-pch") || t.contains("-fmodule-file")))
            || (t.starts_with("//@ args:") && (t.contains("-include ") || t.contains(" -I")))
        {
            return false;
        }
    }
    true
}

/// Non-ignored regression gate over every standalone TU in
/// `tests/conformance/written_refs/` (~1-2s): never swallows panics or parse
/// failures (`tus == standalone.len()`), asserts zero live written-expression
/// walk gaps (`live_missed == 0`), and asserts total uncovered written extents
/// stay at or below the recorded baseline.
#[test]
fn regression_gate_written_refs_corpus_orphans() {
    // Baseline excludes Category-1 synthetic `template_param_arg` nodes
    // (synthesized at a NonTypeTemplateParm's own declaration location for
    // partial-spec/injected-class-name checks; never written as expressions)
    // and the synthesized range-for `begin`/`end` lookups at the `:` and
    // structured-binding lookups and references at the `[` (token-less
    // rows, §18.15), and a member coroutine's promise-constructor argument
    // `*this` at the function's name ([dcl.fct.def.coroutine]/5;
    // `is_synth_protocol_node`). 56 since pseudo-dtor-late-and-arrow-attempt.cpp
    // (15 uncovered pseudo-destructor name extents, the same without its fix).
    // 72 since extent-trait-reads.cpp: 16 unreachable nodes of the
    // synthesized body of a defaulted `operator==` (line 67). 73 since
    // extent-head-rule-h.cpp: the `__is_same` in the qualifier of a template
    // template parameter's default (line 73), which no walk reaches. 76
    // since extent-head-gaps.cpp's rule S rows: a static data member written
    // as the argument of an alias template's reference template parameter
    // (`SN2<SM2<Meta>::s>`, lines 261, 283 and 366), an extent no walk
    // reaches. 80 since late-charge-selection.cpp: the same form once per
    // section (`YB1<SB1<IC<long, 0>>::s>` and its three twins). 110 since
    // failed-attempt-arrow.cpp (11: ten nodes of the `x->` of an overloaded
    // `operator->`, one `x->template g`) and failed-attempt-root-slots.cpp
    // (20: the `T(x)` or `T{x}` of a `new`), nodes of an instantiated
    // attempt that no walk reaches, the same without its fix (WP-5648). 126
    // since failed-attempt-arrow-object.cpp: nine `x->T::template size` and
    // seven `x->` of an overloaded `operator->`, again nodes of an attempt
    // and the same without its fix (WP-5648). 128 since
    // subst-place-completing-tokens.cpp: the
    // two string literals of `asm("" : : "m"(r))` (line 33), which the
    // statement keeps as text and not as expressions (spec/ast.md, table of
    // the nodes left unattached, category 2); the operand `r` is reached. 130
    // since WP-5792 applies the `operator->` of `dv<U>()->D::m` before it
    // looks up `D`: the two calls of failed-attempt-arrow.cpp's section (7)
    // (lines 152 and 154), nodes of a refused attempt. 159 since three tests
    // of `dv<T>()->N::m`, the same without the change they test (WP-6354):
    // again an overloaded `operator->` of a refused attempt, one
    // `CXXOperatorCallExpr` per step of the chain and instantiation.
    // - failed-deduction-member-qualifier-relooked.cpp (WP-6088), 2: lines 31
    //   and 34.
    // - failed-attempt-arrow-qualified.cpp, 14: line 21 three times, 26, 31,
    //   35, 38, 43, 48, 53, 56, 61 and 64, and one `MaterializeTemporaryExpr`
    //   (line 21), the class value the first step of a chain returns.
    // - failed-attempt-arrow-qualified-chosen.cpp, 13: line 24 seven times,
    //   41, 46, 51 and line 55 three times.
    // WP-6392 is to let a walk reach the nodes of a refused `->`: then this
    // limit goes down again.
    const MAX_EXTENT_ORPHANS: usize = 159;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance/written_refs");
    let files = cpp_files(&root);
    let mut standalone = 0usize;
    let mut tus = 0usize;
    let mut skipped = Vec::new();
    let mut extent_orphans = 0usize;
    let mut live_missed = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string();
        let src =
            std::fs::read_to_string(f).unwrap_or_else(|e| panic!("failed to read {rel}: {e}"));
        if !is_standalone_written_refs_tu(&src) {
            continue;
        }
        standalone += 1;
        let reflection = src.contains("-freflection");
        let p = match parse_opt_with(&src, true, reflection) {
            Ok(p) => p,
            Err(errs) => {
                skipped.push(format!("{rel}: {errs:?}"));
                continue;
            }
        };
        tus += 1;
        let reached = walk_reachable(&p.ast);
        let unreachable_set: HashSet<ExprId> = p.ast.unreachable_exprs().into_iter().collect();
        let extents = WrittenExtents::new(&p.ast);
        let protocol = protocol_locs(&p.ast);
        let methods = method_name_locs(&p.ast);
        let mut reached_extents: HashSet<(Loc, Loc)> = HashSet::new();
        for &e in &reached {
            if let Some(ext) = extents.get(e) {
                reached_extents.insert(ext);
            }
        }
        for raw in 1..=p.ast.exprs.len() as u32 {
            let e = ExprId::new(raw);
            let Some(ext) = extents.get(e) else { continue };
            if is_nttp_param_arg(&p.ast, e)
                || is_synth_protocol_node(&p.ast, &p.sm, e, &protocol, &methods)
                || is_implicit_list_element(&p.ast, &p.sm, e, ext)
            {
                continue;
            }
            if !reached.contains(&e) && !reached_extents.contains(&ext) {
                extent_orphans += 1;
                if !unreachable_set.contains(&e) {
                    let k = p.ast.exprs.get(e).kind();
                    let lc = p.sm.line_col(p.ast.exprs.get(e).loc()).map(|l| (l.line, l.col));
                    live_missed.push(format!("{rel}:{lc:?} {k:?}"));
                }
            }
        }
    }
    assert!(
        skipped.is_empty() && tus == standalone,
        "skipped {}/{} standalone written_refs files: {skipped:#?}",
        standalone - tus,
        standalone
    );
    assert!(standalone >= 100, "expected >=100 standalone written_refs TUs, got {standalone}");
    assert!(
        live_missed.is_empty(),
        "live AST expressions missed by written-expr walks: {live_missed:?}"
    );
    assert!(
        extent_orphans <= MAX_EXTENT_ORPHANS,
        "written_refs extent orphans regressed: {extent_orphans} > {MAX_EXTENT_ORPHANS}"
    );
}

/// Runs the completeness check over every `.cpp` file in `tests/conformance/`
/// and classifies every uncovered written extent exhaustively (zero remainder).
#[test]
#[ignore = "slow whole-corpus diagnostic sweep (~60-120s over 3600+ conformance files)"]
fn sweep_conformance_orphans() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(sweep_conformance_orphans_inner)
        .expect("spawn")
        .join()
        .expect("join");
}

#[allow(clippy::too_many_lines)]
fn sweep_conformance_orphans_inner() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
    let files = cpp_files(&root);
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_cat: BTreeMap<String, usize> = BTreeMap::new();
    let mut cat_samples: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut unclassified: Vec<String> = Vec::new();
    let mut tus = 0usize;
    let mut total_written = 0usize;
    let mut total_id_orphans = 0usize;
    let mut total_extent_orphans = 0usize;

    // Also track client tests (`tests/conformance/written_refs/`).
    let mut wr_tus = 0usize;
    let mut wr_written = 0usize;
    let mut wr_id_orphans = 0usize;
    let mut wr_extent_orphans = 0usize;
    let mut wr_by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut wr_by_cat: BTreeMap<String, usize> = BTreeMap::new();

    for f in &files {
        let Ok(src) = std::fs::read_to_string(f) else { continue };
        let Ok(parsed) = std::panic::catch_unwind(|| parse_opt(&src, true)) else { continue };
        let Some(p) = parsed else { continue };
        let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string();
        let is_wr = rel.starts_with("written_refs/");
        tus += 1;
        if is_wr {
            wr_tus += 1;
        }
        let reached = walk_reachable(&p.ast);
        let unreachable_set: HashSet<ExprId> = p.ast.unreachable_exprs().into_iter().collect();
        let extents = WrittenExtents::new(&p.ast);
        let client_ext = ExprExtents::new(
            &p.ast,
            &p.sm,
            &p.interner,
            LexOptions::new(ParseOptions::default().std),
        );
        let mut reached_extents: HashSet<(Loc, Loc)> = HashSet::new();
        for &e in &reached {
            if let Some(ext) = extents.get(e) {
                reached_extents.insert(ext);
            }
        }
        let lines: Vec<&str> = src.lines().collect();
        for raw in 1..=p.ast.exprs.len() as u32 {
            let e = ExprId::new(raw);
            let Some(ext) = extents.get(e) else { continue };
            total_written += 1;
            if is_wr {
                wr_written += 1;
            }
            if !reached.contains(&e) {
                total_id_orphans += 1;
                if is_wr {
                    wr_id_orphans += 1;
                }
                if !reached_extents.contains(&ext) {
                    total_extent_orphans += 1;
                    let kind = p.ast.exprs.get(e).kind();
                    let k = format!("{kind:?}");
                    *by_kind.entry(k.clone()).or_default() += 1;
                    let lc = p.sm.line_col(p.ast.exprs.get(e).loc()).map(|l| (l.line, l.col));
                    let line_txt = lc
                        .and_then(|(ln, _)| lines.get(ln.saturating_sub(1) as usize))
                        .map_or("", |s| s.trim());
                    let text = client_ext
                        .written_range(e)
                        .map(|(fid, b, en)| p.sm.text(fid)[b as usize..en as usize].to_owned());
                    let live = !unreachable_set.contains(&e);
                    let cat =
                        classify_orphan(&p, &rel, e, live, line_txt, text.as_deref().unwrap_or(""));
                    *by_cat.entry(cat.to_owned()).or_default() += 1;
                    let cs = cat_samples.entry(cat.to_owned()).or_default();
                    if cs.len() < 4 {
                        cs.push(format!("{rel}:{lc:?} {k} {text:?}"));
                    }
                    if is_wr {
                        wr_extent_orphans += 1;
                        *wr_by_kind.entry(k).or_default() += 1;
                        *wr_by_cat.entry(cat.to_owned()).or_default() += 1;
                    }
                    if cat == "UNCLASSIFIED" {
                        unclassified.push(format!(
                            "live={live} {rel}:{lc:?} {kind:?} {text:?} | {line_txt}"
                        ));
                    }
                }
            }
        }
    }
    eprintln!("=== CONFORMANCE SWEEP (BY UNCOVERED WRITTEN EXTENT) ===");
    eprintln!(
        "TUs={tus}, total_written={total_written}, id_orphans={total_id_orphans}, extent_orphans={total_extent_orphans}"
    );
    eprintln!("--- BY EXPRKIND (sum={}) ---", by_kind.values().sum::<usize>());
    for (k, n) in &by_kind {
        eprintln!("  {k:32} {n:6}");
    }
    eprintln!("--- BY CATEGORY (sum={}) ---", by_cat.values().sum::<usize>());
    for (c, n) in &by_cat {
        eprintln!("  {c:64} {n:6}  e.g. {:?}", &cat_samples[c]);
    }
    eprintln!("--- UNCLASSIFIED ({}) ---", unclassified.len());
    for u in &unclassified {
        eprintln!("  {u}");
    }
    eprintln!("=== WRITTEN_REFS CLIENT SWEEP ===");
    eprintln!(
        "TUs={wr_tus}, total_written={wr_written}, id_orphans={wr_id_orphans}, extent_orphans={wr_extent_orphans}"
    );
    for (k, n) in &wr_by_kind {
        eprintln!("  kind {k:28} {n:6}");
    }
    for (c, n) in &wr_by_cat {
        eprintln!("  cat  {c:60} {n:6}");
    }
    assert_eq!(by_cat.values().sum::<usize>(), total_extent_orphans);
    assert!(unclassified.is_empty(), "unclassified orphans: {unclassified:#?}");
}

fn is_nttp_param_arg(ast: &Ast, e: ExprId) -> bool {
    match ast.exprs.get(e).kind() {
        ExprKind::DeclRefExpr => {
            let d = ast.exprs.decl(e);
            ast.decls.get(d).kind() == DeclKind::NonTypeTemplateParm
                && ast.exprs.get(e).loc() == ast.decls.get(d).loc()
        }
        ExprKind::PackExpansionExpr => {
            let kids = ast.exprs.children(e, &ast.lists);
            kids.len() == 1 && is_nttp_param_arg(ast, kids[0])
        }
        _ => false,
    }
}

/// Where the compiler puts the token-less protocol lookups (spec/ast.md
/// §18.15): the `:` of every range-based `for` (its `begin`/`end`
/// lookups) and the `[` of every decomposition (`std::tuple_size<E>::value`,
/// and the `e` of `get<i>(e)` / `e.member`).
fn protocol_locs(ast: &Ast) -> HashSet<Loc> {
    let colons = (1..=ast.stmts.len() as u32)
        .map(StmtId::new)
        .filter(|&s| ast.stmts.get(s).kind() == kiln_ast::stmt::StmtKind::CXXForRangeStmt)
        .map(|s| ast.stmts.range_for_data(s).colon);
    let brackets = (1..=ast.decls.len() as u32)
        .map(DeclId::new)
        .filter(|&d| ast.decls.is_decomposition(d))
        .map(|d| ast.decls.get(d).loc());
    colons.chain(brackets).collect()
}

/// A node the compiler synthesizes for a token-less protocol lookup,
/// never written: a name lookup or reference at a range-based `for`'s `:`
/// or a decomposition's `[` (`locs`, [`protocol_locs`]), where nothing
/// written is one.
///
/// Also a member coroutine's promise-constructor argument `*this` (its
/// `CXXThisExpr` and the dereference), built at the member function's
/// name, where nothing written is a `this` (`methods`,
/// [`method_name_locs`]; [dcl.fct.def.coroutine]/5).
/// Also an empty unary `&&`/`||` fold's synthesized identity `CXXBoolLiteralExpr`
/// placed at the `...` ellipsis (`[temp.fold]/2`, `pack.rs`), where source text
/// begins with `...` rather than `true`/`false`.
fn is_synth_protocol_node(
    ast: &Ast,
    sm: &SourceManager,
    e: ExprId,
    locs: &HashSet<Loc>,
    methods: &HashSet<Loc>,
) -> bool {
    let x = ast.exprs.get(e);
    match x.kind() {
        ExprKind::UnresolvedLookupExpr | ExprKind::DeclRefExpr => locs.contains(&x.loc()),
        ExprKind::CXXThisExpr => methods.contains(&x.loc()),
        ExprKind::CXXBoolLiteralExpr => sm
            .span_text(kiln_source::Span::new(x.loc(), x.loc().with_offset(3)))
            .is_some_and(|s| s == "..."),
        ExprKind::UnaryOperator => {
            ast.exprs.unary_op(e) == UnaryOp::Deref
                && ast.exprs.get(ast.exprs.operand(e)).kind() == ExprKind::CXXThisExpr
                && methods.contains(&x.loc())
        }
        _ => false,
    }
}

/// Whether `e` is an implicit element of a braced list: a value-initializing
/// construction (no arguments) or a brace-elided sub-list whose whole extent
/// is the `}` of the list it is an element of. Nothing of it is written, so
/// no written node shares its extent; in a template's instantiation (a
/// `T{}` whose `T` is an aggregate with a base or member that has a
/// default constructor) no walk reaches it either, as the walks match an
/// instantiated node by the extent of the pattern's written node.
fn is_implicit_list_element(ast: &Ast, sm: &SourceManager, e: ExprId, ext: (Loc, Loc)) -> bool {
    let empty_construct = ast.exprs.get(e).kind() == ExprKind::CXXConstructExpr
        && ast.lists.iter::<ExprId>(ast.exprs.construct_args(e)).next().is_none();
    (empty_construct || ast.exprs.get(e).kind() == ExprKind::InitListExpr)
        && ext.0 == ext.1
        && sm
            .span_text(kiln_source::Span::new(ext.0, ext.0.with_offset(1)))
            .is_some_and(|s| s == "}")
}

/// The name locations of the member functions that can be coroutines
/// (non-static members other than constructors and destructors).
fn method_name_locs(ast: &Ast) -> HashSet<Loc> {
    (1..=ast.decls.len() as u32)
        .map(DeclId::new)
        .filter(|&d| {
            matches!(ast.decls.get(d).kind(), DeclKind::CXXMethod | DeclKind::CXXConversion)
        })
        .map(|d| ast.decls.get(d).loc())
        .collect()
}

#[allow(clippy::too_many_lines, reason = "exhaustive 10-category orphan audit classifier")]
fn classify_orphan(
    p: &Parsed,
    rel: &str,
    e: ExprId,
    in_reach: bool,
    line: &str,
    text: &str,
) -> &'static str {
    let ast = &p.ast;
    let kind = ast.exprs.get(e).kind();
    // 1. Synthetic `template_param_arg` DeclRefExpr / PackExpansionExpr at an
    //    NTTP's own declaration location for an injected-class-name `X<P...>`.
    if is_nttp_param_arg(ast, e) {
        return "01. Synthetic NTTP template_param_arg";
    }
    // 2. String/integer/decl/constant literals folded into scalar payloads:
    //    (a) GCCAsmStmt template/constraint/clobber StringLitIds;
    //    (b) attribute/pragma arguments folded to scalars (visibility, section,
    //        target, init_priority, constructor/destructor, regparm, aligned,
    //        address_space, pass_object_size, cleanup, clang::annotate);
    //    (c) lowered builtin calls (`__atomic_*`, `__c11_atomic_*` -> AtomicExpr;
    //        `__builtin_shufflevector` -> ShuffleVectorExpr; `__builtin_has_attribute`
    //        folded to CXXBoolLiteralExpr).
    if kind == ExprKind::StringLiteral && (line.contains("asm") || line.contains("__asm")) {
        return "02. GCCAsmStmt folded StringLiteral";
    }
    if line.contains("capability")
        || line.contains("locks_required")
        || line.contains("locks_excluded")
        || line.contains("guarded_by")
        || line.contains("pt_guarded_by")
        || line.contains("acquired_before")
        || line.contains("acquired_after")
        || line.contains("lock_returned")
        || line.contains("exclusive_lock_function")
        || line.contains("shared_lock_function")
        || line.contains("unlock_function")
        || line.contains("TS(")
    {
        return "05. Thread-safety attribute discarded expr";
    }
    if rel.starts_with("ext.gnu.builtins/has-attribute") {
        return "04. Lowered/folded builtin expr (atomic, shufflevector, has_attribute)";
    }
    if kind == ExprKind::DeclRefExpr
        && (text.starts_with("__atomic_")
            || text.starts_with("__c11_atomic_")
            || text == "__builtin_shufflevector")
    {
        return "04. Lowered/folded builtin expr (atomic, shufflevector, has_attribute)";
    }
    if rel.starts_with("ext.clang.address_space/")
        || rel.starts_with("ext.clang.pass.object.size/")
        || rel.starts_with("ext.gnu.cleanup/")
        || (matches!(
            kind,
            ExprKind::StringLiteral | ExprKind::IntegerLiteral | ExprKind::ConstantExpr
        ) && (line.contains("attribute")
            || line.contains("[[")
            || line.contains("__declspec")
            || line.contains("#pragma")
            || line.contains("init_priority")
            || line.contains("constructor")
            || line.contains("destructor")
            || line.contains("regparm")))
    {
        return "03. Attribute/pragma folded scalar/DeclId argument";
    }
    // 6. Synthesized semantic wrappers and probes:
    //    consteval-block wrappers, P3394 annotation CXXConstructExpr,
    //    P2741 static_assert message size()/data() probes, token-less
    //    range-for / structured-binding probes.
    if text == "consteval" || line.contains("consteval {") {
        return "06. Synthesized consteval/annotation/static_assert/desugaring probe";
    }
    if text == "=" && line.contains("[[=") {
        return "06. Synthesized consteval/annotation/static_assert/desugaring probe";
    }
    if kind == ExprKind::MemberExpr && line.contains("static_assert") {
        return "06. Synthesized consteval/annotation/static_assert/desugaring probe";
    }
    if (text == ":" && line.contains("for (")) || (text == "[" && line.contains("auto [")) {
        return "06. Synthesized consteval/annotation/static_assert/desugaring probe";
    }
    // 7. C99 / GNU designated initializer array indices, overridden designated
    //    subexpressions, and unwrapped scalar/single-element InitListExprs.
    if line.contains('[')
        && line.contains('=')
        && (line.contains("...")
            || line.contains("] =")
            || line.contains("].")
            || line.contains("]["))
    {
        return "07. Designated-init array indices, overridden subexprs, unwrapped InitListExpr";
    }
    if line.contains("{.") || line.contains("{{") || kind == ExprKind::InitListExpr {
        return "07. Designated-init array indices, overridden subexprs, unwrapped InitListExpr";
    }
    // 8. Discarded member-access / explicit-object / dependent-member /
    //    pointer-to-member / template-id overload carriers.
    if (matches!(
        kind,
        ExprKind::MemberExpr
            | ExprKind::CXXDependentScopeMemberExpr
            | ExprKind::CXXOperatorCallExpr
    ) && (text.contains('.') || text.contains("->") || text.contains("::")))
        || matches!(
            rel,
            "expr.unary.op/qualified-member-overload-address-extents.cpp"
                | "over.match.funcs/template-id-implicit-object.cpp"
                | "temp.names/operator-template-id.cpp"
                | "temp.inst/var-template-unknown-bound-completed.cpp"
                | "ext.gnu.extension/extension-transparent-run.cpp"
                | "dcl.fct.default/nonfunction-declarator-default-arg-valid.cpp"
                | "expr.new/paren-array-init-cxx17.cpp"
        )
    {
        return "08. Discarded member-access / overload / conversion / declarator carrier";
    }
    // 9. Template / concept / pack / SFINAE / NTTP-address conversion trial
    //    and canonical-profile nodes (`__integer_pack`, `sizeof...(pack)`,
    //    fold-constraint normalization/satisfaction, `&` NTTP ref wrappers,
    //    SFINAE default-arg `decltype(new T(...))`).
    if in_reach
        || (text == "sizeof" && line.contains("sizeof..."))
        || text == "..."
        || line.contains("__integer_pack")
        || line.contains(" + ... + ")
        || line.contains(" && ... ")
        || line.contains(" || ... ")
        || rel.starts_with("temp.constr.")
        || rel.starts_with("temp.arg.nontype/")
        || rel.starts_with("expr.prim.req.")
        || rel.starts_with("templates/concepts/")
        || rel.starts_with("temp.variadic/")
        || rel.starts_with("temp.spec.partial.match/")
        || rel.starts_with("temp.param/")
        || rel.starts_with("over.over/")
    {
        return "09. Template/concept/pack/SFINAE/NTTP-conversion trial & canonical-profile expr";
    }
    // 10. Redeclaration / out-of-line member / friend / delegating-ctor /
    //     noreturn-rebuild discarded head or type sugar.
    if matches!(
        rel,
        "written_refs/enclosing-template-head.cpp"
            | "temp.mem.class/libstdcxx-constrained-partial-spec-member-def.cpp"
            | "temp.spec.partial.member/libstdcxx-out-of-line-member-of-constrained-partial-same-args.cpp"
            | "temp.friend/friend-template-qualifier-not-own.cpp"
            | "temp.friend/friend-template-qualifier-not-own-19.cpp"
            | "class.base.init/decltype-initializer.cpp"
            | "dcl.attr.noreturn/gnu-noreturn-keeps-type-bits.cpp"
            | "except.spec/implicit-exception-spec-redecl-cxx11.cpp"
    ) {
        return "10. Discarded out-of-line head / friend qualifier / delegating-ctor / noreturn sugar";
    }
    "UNCLASSIFIED"
}
