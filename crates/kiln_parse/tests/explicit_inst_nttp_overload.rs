//! Client unit tests for WP-3826: non-type template arguments naming an
//! overload set or function template in explicit instantiations, `extern
//! template`, explicit specializations, ordinary template-ids, partial
//! specializations, and default template arguments (spec/ast.md §5.11, §8.3,
//! §18.4).
#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::{DumpOptions, for_each_written_expr, written_stmts};
use kiln_ast::expr::ExprKind;
use kiln_ast::expr_extent::WrittenExtents;
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::written_refs::{REF_DEPENDENT, REF_UNRESOLVED, RefRole};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

struct Parsed {
    sm: SourceManager,
    _interner: Arc<Interner>,
    file: FileId,
    ast: Ast,
}

fn parse(src: &str) -> Parsed {
    let sm = SourceManager::new();
    let file: FileId = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let errs: Vec<_> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    drop(engine);
    assert!(errs.is_empty(), "parse/sema errors: {errs:?}\n{src}");
    Parsed { sm, _interner: interner, file, ast: tu.ast }
}

impl Parsed {
    fn line_col(&self, loc: Loc) -> (u32, u32) {
        self.sm.line_col(loc).map_or((0, 0), |lc| (lc.line, lc.col))
    }

    fn decl_at(&self, name: &str, kind: DeclKind, line: u32) -> DeclId {
        self.ast
            .decls
            .ids()
            .find(|&d| {
                let n = self.ast.decls.get(d);
                n.kind() == kind
                    && n.name().as_ident().is_some_and(|s| self.ast.symbols().as_str(s) == name)
                    && self.line_col(n.loc()).0 == line
            })
            .unwrap_or_else(|| panic!("missing {kind:?} {name:?} at line {line}"))
    }

    /// Asserts that `written_refs` has an `Expr` entry on `ref_line` naming
    /// `ident` that resolves to `want_target` (or a specialization of
    /// `want_target` when `is_template_spec` is true), with neither
    /// `REF_UNRESOLVED` nor `REF_DEPENDENT` set.
    fn assert_written_ref_at(
        &self,
        ref_line: u32,
        ident: &str,
        want_target: DeclId,
        is_template_spec: bool,
    ) {
        let mut found = Vec::new();
        for (_, r) in self.ast.written_refs.iter() {
            if r.role != RefRole::Expr {
                continue;
            }
            let lc = self.line_col(r.range.lo);
            if lc.0 != ref_line {
                continue;
            }
            let spelling = self.sm.span_text(r.range).unwrap_or("");
            if spelling == ident {
                found.push(*r);
            }
        }
        assert_eq!(
            found.len(),
            1,
            "line {ref_line}: expected 1 written_ref for {ident:?}, got {found:?}\n{}",
            self.ast.written_refs.dump(&self.ast, &self.sm, Some(self.file))
        );
        let r = found[0];
        assert_eq!(
            r.flags & (REF_UNRESOLVED | REF_DEPENDENT),
            0,
            "line {ref_line}: {ident:?} still unresolved/dependent (flags={:#x})\n{}",
            r.flags,
            self.ast.written_refs.dump(&self.ast, &self.sm, Some(self.file))
        );
        let got = r.entity.unwrap_or_else(|| panic!("line {ref_line}: {ident:?} has entity=None"));
        if is_template_spec {
            let tmpl = self.ast.spec_info(got).map(|(_, info)| self.ast.first(info.template));
            assert_eq!(
                tmpl,
                Some(self.ast.first(want_target)),
                "line {ref_line}: {ident:?} expected specialization of {want_target:?}, got {got:?}"
            );
        } else {
            assert_eq!(
                self.ast.first(got),
                self.ast.first(want_target),
                "line {ref_line}: {ident:?} expected {want_target:?}, got {got:?}"
            );
        }
    }

    /// Asserts that `walk_reachable` reaches a resolved `DeclRefExpr` on
    /// `ref_line` naming `want_target` (or a specialization of it), that the
    /// `DeclRefExpr` is also reachable in `ast.unreachable_exprs()` (`reach.rs`),
    /// and that no `UnresolvedLookupExpr` at `ref_line` is reached directly.
    fn assert_reached_decl_ref(
        &self,
        reached: &HashSet<ExprId>,
        unreachable_rs: &HashSet<ExprId>,
        ref_line: u32,
        want_target: DeclId,
        is_template_spec: bool,
    ) {
        let mut refs = Vec::new();
        for &e in reached {
            let n = self.ast.exprs.get(e);
            if self.line_col(n.loc()).0 != ref_line {
                continue;
            }
            assert_ne!(
                n.kind(),
                ExprKind::UnresolvedLookupExpr,
                "line {ref_line}: reached unresolved UnresolvedLookupExpr {e:?} instead of resolved DeclRefExpr"
            );
            if n.kind() == ExprKind::DeclRefExpr {
                let target = self.ast.exprs.decl(e);
                let ok = if is_template_spec {
                    self.ast.spec_info(target).is_some_and(|(_, info)| {
                        self.ast.first(info.template) == self.ast.first(want_target)
                    })
                } else {
                    self.ast.first(target) == self.ast.first(want_target)
                };
                if ok {
                    refs.push(e);
                }
            }
        }
        assert!(!refs.is_empty(), "line {ref_line}: no reached DeclRefExpr naming {want_target:?}");
        for e in refs {
            assert!(
                !unreachable_rs.contains(&e),
                "line {ref_line}: reached DeclRefExpr {e:?} is still flagged unreachable by reach.rs"
            );
        }
    }
}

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
            if let Some(b) = f.body {
                seen_stmts.insert(b);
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
        if let Some(tp) = ast.template_parm(d) {
            if let Some(a) = ast.templates.defaults.get(d).copied() {
                ast.types.written_arg_expr(a, &mut todo);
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
            kiln_ast::stmt::StmtKind::ReturnStmt => todo.extend(stmts.return_value(s)),
            _ => {}
        }
    }

    while let Some(e) = todo.pop() {
        if !reached.insert(e) {
            continue;
        }
        todo.extend(ast.exprs.children(e, &ast.lists));
        ast.expr_written_exprs(e, &mut todo);
    }
    reached
}

fn assert_zero_extent_orphans_and_no_double_walks(p: &Parsed, reached: &HashSet<ExprId>) {
    let ast = &p.ast;
    let extents = WrittenExtents::new(ast);
    let mut covered: HashSet<(Loc, Loc)> = HashSet::new();
    for &e in reached {
        if let Some(sp) = extents.get(e) {
            covered.insert(sp);
        }
    }
    let mut orphans = Vec::new();
    for raw in 1..=ast.exprs.len() as u32 {
        let e = ExprId::new(raw);
        let Some(sp) = extents.get(e) else { continue };
        // Skip synthetic NTTP template_param_arg built at the parameter's own decl loc.
        if ast.exprs.get(e).kind() == ExprKind::DeclRefExpr {
            let d = ast.exprs.decl(e);
            if ast.decls.get(d).kind() == DeclKind::NonTypeTemplateParm
                && ast.exprs.get(e).loc() == ast.decls.get(d).loc()
            {
                continue;
            }
        }
        if !reached.contains(&e) && !covered.contains(&sp) {
            orphans.push(format!(
                "e{raw} {:?}@{:?}",
                ast.exprs.get(e).kind(),
                p.line_col(ast.exprs.get(e).loc())
            ));
        }
    }
    assert!(orphans.is_empty(), "extent orphans remain: {orphans:?}");

    // Every declaration's `decl_written_exprs` emits each ExprId at most once.
    for d in ast.decls.ids() {
        let mut out = Vec::new();
        ast.decl_written_exprs(d, &mut out);
        let uniq: HashSet<ExprId> = out.iter().copied().collect();
        assert_eq!(
            out.len(),
            uniq.len(),
            "decl {d:?} ({:?}) emitted duplicate written exprs: {out:?}",
            ast.decls.get(d).kind()
        );
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "comprehensive per-shape test table")]
fn explicit_instantiation_nttp_overload_sets_record_referent_and_have_zero_orphans() {
    let src = "\
int f(int);
int f(double);
int f_single(int);
struct C {
  int m(int);
  int m(double);
};
template <class T> int g(T);
template <class T> int h(T);
template <class T> int h(T, int);
struct Box { int (C::*p)(int); };
struct Outer { Box b; };
namespace ns {
  int nf(int);
  int nf(double);
  struct NC {
    int nm(int);
    int nm(double);
  };
}
template <int (*P)(int)> int ei() { return 0; }
template int ei<f>();
template <int (*P)(int)> int ei_single() { return 0; }
template int ei_single<f_single>();
template <int (*P)(int)> int ei_addr() { return 0; }
template int ei_addr<&f>();
template <int (C::*P)(int)> int em() { return 0; }
template int em<&C::m>();
template <int (*P)(int)> int eg() { return 0; }
template int eg<static_cast<int (*)(int)>(&g<int>)>();
template <int (*P)(int)> int eg_bare() { return 0; }
template int eg_bare<g>();
template <int (*P)(int)> int eg_ovl() { return 0; }
template int eg_ovl<h<int>>();
template <int (&R)(int)> int er() { return 0; }
template int er<f>();
template <Box B> int eb() { return 0; }
template int eb<Box{&C::m}>();
template <Outer O> int eo() { return 0; }
template int eo<Outer{Box{&C::m}}>();
template <Box B> int eb_brace() { return 0; }
template int eb_brace<{&C::m}>();
template <Outer O> int eo_brace() { return 0; }
template int eo_brace<{{&C::m}}>();
struct Host {
  template <int (*P)(int)> int mf() { return 0; }
  template <int (ns::NC::*P)(int)> int mm() { return 0; }
};
template int Host::mf<ns::nf>();
template int Host::mm<&ns::NC::nm>();
template <int (*P)(double)> int pick(double) { return 1; }
template <int (*P)(int)> int pick() { return 2; }
template int pick<ns::nf>();
template <int (*P)(int)> int eext() { return 0; }
extern template int eext<ns::nf>();
template <int (ns::NC::*P)(int)> int eext_m() { return 0; }
extern template int eext_m<&ns::NC::nm>();
template <int (*P)(int)> int espec() { return 0; }
template <> int espec<f>() { return 1; }
template <> int espec<ns::nf>() { return 2; }
template <int (ns::NC::*P)(int)> int espec_m() { return 0; }
template <> int espec_m<&ns::NC::nm>() { return 3; }
template <int (*P)(int)> struct Si {};
template struct Si<f>;
template <int (C::*P)(int)> struct Sm {};
template struct Sm<&C::m>;
template <int (*P)(int)> int vi = 1;
template int vi<f>;
template <int (C::*P)(int)> int vm = 1;
template int vm<&C::m>;
int ord_call() { return ei<f>() + em<&C::m>(); }
struct Fr { friend int ei<f>(); };
";
    let p = parse(src);
    let f_int = p.decl_at("f", DeclKind::Function, 1);
    let f_single = p.decl_at("f_single", DeclKind::Function, 3);
    let cm_int = p.decl_at("m", DeclKind::CXXMethod, 5);
    let g_tmpl = p.decl_at("g", DeclKind::FunctionTemplate, 8);
    let h_tmpl = p.decl_at("h", DeclKind::FunctionTemplate, 9);
    let ns_fn_int = p.decl_at("nf", DeclKind::Function, 14);
    let ns_meth_int = p.decl_at("nm", DeclKind::CXXMethod, 17);

    let reached = walk_reachable(&p.ast);
    let unreachable_rs: HashSet<ExprId> = p.ast.unreachable_exprs().into_iter().collect();
    assert_zero_extent_orphans_and_no_double_walks(&p, &reached);

    let checks: &[(u32, &str, DeclId, bool)] = &[
        (22, "f", f_int, false),           // template int ei<f>();
        (24, "f_single", f_single, false), // template int ei_single<f_single>();
        (26, "f", f_int, false),           // template int ei_addr<&f>();
        (28, "m", cm_int, false),          // template int em<&C::m>();
        (30, "g", g_tmpl, true),           // template int eg<static_cast<...>(&g<int>)>();
        (32, "g", g_tmpl, true),           // template int eg_bare<g>();
        (34, "h", h_tmpl, true),           // template int eg_ovl<h<int>>();
        (36, "f", f_int, false),           // template int er<f>();
        (38, "m", cm_int, false),          // template int eb<Box{&C::m}>();
        (40, "m", cm_int, false),          // template int eo<Outer{Box{&C::m}}>();
        (42, "m", cm_int, false),          // template int eb_brace<{&C::m}>();
        (44, "m", cm_int, false),          // template int eo_brace<{{&C::m}}>();
        (49, "nf", ns_fn_int, false),      // template int Host::mf<ns::nf>();
        (50, "nm", ns_meth_int, false),    // template int Host::mm<&ns::NC::nm>();
        (53, "nf", ns_fn_int, false),      // template int pick<ns::nf>();
        (55, "nf", ns_fn_int, false),      // extern template int eext<ns::nf>();
        (57, "nm", ns_meth_int, false),    // extern template int eext_m<&ns::NC::nm>();
        (59, "f", f_int, false),           // template <> int espec<f>()
        (60, "nf", ns_fn_int, false),      // template <> int espec<ns::nf>()
        (62, "nm", ns_meth_int, false),    // template <> int espec_m<&ns::NC::nm>()
        (64, "f", f_int, false),           // template struct Si<f>;
        (66, "m", cm_int, false),          // template struct Sm<&C::m>;
        (68, "f", f_int, false),           // template int vi<f>;
        (70, "m", cm_int, false),          // template int vm<&C::m>;
        (71, "f", f_int, false),           // ord_call: ei<f>()
        (71, "m", cm_int, false),          // ord_call: em<&C::m>()
        (72, "f", f_int, false),           // friend int ei<f>();
    ];

    for &(line, ident, target, is_spec) in checks {
        p.assert_written_ref_at(line, ident, target, is_spec);
        p.assert_reached_decl_ref(&reached, &unreachable_rs, line, target, is_spec);
    }
}

#[test]
fn partial_spec_and_default_nttp_overload_sets_record_referent_and_have_zero_orphans() {
    let src = "\
int f(int);
int f(double);
struct C {
  int m(int);
  int m(double);
};
template <class T> int g(T);
struct Box { int (C::*p)(int); };
template <class T, int (*P)(int)> struct Pf {};
template <class T> struct Pf<T, f> {};
template <class T, int (C::*P)(int)> struct Pm {};
template <class T> struct Pm<T, &C::m> {};
template <class T, int (*P)(int)> struct Pg {};
template <class T> struct Pg<T, static_cast<int (*)(int)>(&g<int>)> {};
template <class T, Box B> struct Pb {};
template <class T> struct Pb<T, Box{&C::m}> {};
template <int (*P)(int) = f> struct Df {};
template <int (C::*P)(int) = &C::m> struct Dm {};
template <int (*P)(int) = static_cast<int (*)(int)>(&g<int>)> struct Dg {};
template <Box B = Box{&C::m}> struct Db {};
Df<> use_df;
Dm<> use_dm;
Dg<> use_dg;
Db<> use_db;
template <int (*P)(int) = f> int df_fn() { return 0; }
template int df_fn<>();
";
    let p = parse(src);
    let f_int = p.decl_at("f", DeclKind::Function, 1);
    let cm_int = p.decl_at("m", DeclKind::CXXMethod, 4);
    let g_tmpl = p.decl_at("g", DeclKind::FunctionTemplate, 7);

    let reached = walk_reachable(&p.ast);
    let unreachable_rs: HashSet<ExprId> = p.ast.unreachable_exprs().into_iter().collect();
    assert_zero_extent_orphans_and_no_double_walks(&p, &reached);

    let checks_decl_ref: &[(u32, &str, DeclId, bool)] = &[
        (10, "f", f_int, false),  // Pf<T, f>
        (12, "m", cm_int, false), // Pm<T, &C::m>
        (14, "g", g_tmpl, true),  // Pg<T, static_cast<...>(&g<int>)>
        (16, "m", cm_int, false), // Pb<T, Box{&C::m}>
        (19, "g", g_tmpl, true),  // Dg default = static_cast<...>(&g<int>)
        (20, "m", cm_int, false), // Db default = Box{&C::m}
    ];

    for &(line, ident, target, is_spec) in checks_decl_ref {
        p.assert_written_ref_at(line, ident, target, is_spec);
        p.assert_reached_decl_ref(&reached, &unreachable_rs, line, target, is_spec);
    }

    // Bare overload / member-pointer default template arguments resolve their
    // `written_refs` row when instantiated while keeping `UnresolvedLookupExpr`
    // in `TemplateTables::defaults` (matching clang 19 and keeping AST/PCH/BMI
    // independent of use order).
    let default_ref_checks: &[(u32, &str, DeclId)] = &[
        (17, "f", f_int),  // Df default = f (instantiated)
        (18, "m", cm_int), // Dm default = &C::m (instantiated)
        (25, "f", f_int),  // df_fn default = f (explicitly instantiated)
    ];
    for &(line, ident, target) in default_ref_checks {
        p.assert_written_ref_at(line, ident, target, false);
        let has_ule = reached.iter().any(|&e| {
            let n = p.ast.exprs.get(e);
            n.kind() == ExprKind::UnresolvedLookupExpr && p.line_col(n.loc()).0 == line
        });
        assert!(
            has_ule,
            "line {line}: expected default AST to preserve UnresolvedLookupExpr (matching clang)"
        );
    }
}

#[test]
fn member_template_dependent_param_default_stays_dependent() {
    let src = "\
int f(int);
int f(double);
template<class T> struct O { template<T P = f> struct I {}; };
O<int(*)(int)>::I<> a;
O<int(*)(double)>::I<> b;
template<int(*P)(int) = f> struct Df {};
Df<> use_df;
";
    let p = parse(src);
    let f_int = p.decl_at("f", DeclKind::Function, 1);
    let reached = walk_reachable(&p.ast);
    assert_zero_extent_orphans_and_no_double_walks(&p, &reached);

    // Non-dependent default on a non-dependent parameter resolves to f(int).
    p.assert_written_ref_at(6, "f", f_int, false);

    // Member template `O::I` has dependent parameter type `T` in the pattern:
    // its default `f` at line 3 must stay `(dependent)` with `entity == None`,
    // NOT be prematurely resolved to `f(int)` at the first instantiation `a`.
    let mut found = Vec::new();
    for (_, r) in p.ast.written_refs.iter() {
        if r.role != RefRole::Expr || p.line_col(r.range.lo).0 != 3 {
            continue;
        }
        if p.sm.span_text(r.range) == Some("f") {
            found.push(*r);
        }
    }
    assert_eq!(
        found.len(),
        1,
        "expected 1 written_ref for 'f' on line 3, got {found:?}\n{}",
        p.ast.written_refs.dump(&p.ast, &p.sm, Some(p.file))
    );
    let r = found[0];
    assert_eq!(
        r.entity,
        None,
        "line 3 'f' must remain unresolved/dependent across distinct instantiations\n{}",
        p.ast.written_refs.dump(&p.ast, &p.sm, Some(p.file))
    );
    assert_ne!(
        r.flags & REF_DEPENDENT,
        0,
        "line 3 'f' must keep REF_DEPENDENT\n{}",
        p.ast.written_refs.dump(&p.ast, &p.sm, Some(p.file))
    );
}

#[test]
fn namespace_template_default_instantiated_member_resolves() {
    let src = "\
template<class T> struct C { int m(int); int m(double); };
template<int (C<int>::*P)(int) = &C<int>::m> struct D {};
D<> d;
";
    let p = parse(src);
    let reached = walk_reachable(&p.ast);
    assert_zero_extent_orphans_and_no_double_walks(&p, &reached);

    // Find C<int>::m(int) via written_refs on line 2: 'm' must resolve to an
    // instantiated member method (entity.is_some(), neither unresolved nor
    // dependent), NOT be dropped by `instantiated_from(d).is_none()`.
    let mut found = Vec::new();
    for (_, r) in p.ast.written_refs.iter() {
        if r.role != RefRole::Expr || p.line_col(r.range.lo).0 != 2 {
            continue;
        }
        if p.sm.span_text(r.range) == Some("m") {
            found.push(*r);
        }
    }
    assert_eq!(
        found.len(),
        1,
        "expected 1 written_ref for 'm' on line 2, got {found:?}\n{}",
        p.ast.written_refs.dump(&p.ast, &p.sm, Some(p.file))
    );
    let r = found[0];
    let target = r.entity.unwrap_or_else(|| {
        panic!(
            "line 2 'm' must resolve to C<int>::m(int), got entity=None\n{}",
            p.ast.written_refs.dump(&p.ast, &p.sm, Some(p.file))
        )
    });
    assert_eq!(
        r.flags & (REF_UNRESOLVED | REF_DEPENDENT),
        0,
        "line 2 'm' must not stay unresolved/dependent\n{}",
        p.ast.written_refs.dump(&p.ast, &p.sm, Some(p.file))
    );
    assert_eq!(p.ast.decls.get(target).kind(), DeclKind::CXXMethod);
    assert!(
        p.ast.instantiated_from(target).is_some(),
        "expected resolved target to be instantiated C<int>::m(int)"
    );
}

#[test]
fn explicitly_specialized_member_template_nttp_default() {
    let src = "\
int f(int);
int f(double);
template<class T> struct O {
    template<int(*P)(int) = f> struct I { static constexpr int v = 1; };
};
template<> struct O<int> {
    template<int(*P)(int) = f> struct I { static constexpr int v = 2; };
};
O<int>::I<> a;
O<double>::I<> b;
O<int>::I<f> c;
";
    let p = parse(src);
    let f_int = p.decl_at("f", DeclKind::Function, 1);
    let reached = walk_reachable(&p.ast);
    let unreachable_rs: HashSet<ExprId> = p.ast.unreachable_exprs().into_iter().collect();
    assert_zero_extent_orphans_and_no_double_walks(&p, &reached);

    // Line 4 (primary O<T>::I default = f, non-dependent param & ::f),
    // line 7 (explicit specialization O<int>::I default = f), and
    // line 11 (explicit arg O<int>::I<f>) all resolve to f(int).
    p.assert_written_ref_at(4, "f", f_int, false);
    p.assert_written_ref_at(7, "f", f_int, false);
    p.assert_written_ref_at(11, "f", f_int, false);
    p.assert_reached_decl_ref(&reached, &unreachable_rs, 11, f_int, false);
}

#[test]
fn nested_template_id_in_explicit_arg_substitution_resolves_both() {
    let src = "\
int f(int);
int f(double);
int g(int);
int g(double);
template<int(*P)(int), class U> struct Inner { using fn_t = U(*)(U); };
template<class T> struct Wrap { using fn_t = typename Inner<g, T>::fn_t; };
template<class T, typename Wrap<T>::fn_t P> int outer(int) { return 0; }
int use5() { return outer<int, f>(0); }
";
    let p = parse(src);
    let f_int = p.decl_at("f", DeclKind::Function, 1);
    let reached = walk_reachable(&p.ast);
    let unreachable_rs: HashSet<ExprId> = p.ast.unreachable_exprs().into_iter().collect();
    assert_zero_extent_orphans_and_no_double_walks(&p, &reached);

    p.assert_written_ref_at(8, "f", f_int, false);
    p.assert_reached_decl_ref(&reached, &unreachable_rs, 8, f_int, false);
}

#[test]
fn explicit_arg_subst_instantiation_does_not_patch_dependent_pattern_ref() {
    let src = "\
int g(int);
double g(double);
template<class U, U(*P)(U)> struct In { using t = U; };
template<class T> struct W { using t = typename In<T, g>::t; };
template<class T, typename W<T>::t V> int outer() { return 0; }
int a = outer<int, 0>();
int b = outer<double, 0.0>();
";
    let p = parse(src);
    let mut found = Vec::new();
    for (_, r) in p.ast.written_refs.iter() {
        if r.role != RefRole::Expr {
            continue;
        }
        if p.line_col(r.range.lo).0 != 4 {
            continue;
        }
        if p.sm.span_text(r.range) == Some("g") {
            found.push(*r);
        }
    }
    assert_eq!(
        found.len(),
        1,
        "line 4: expected 1 written_ref for 'g', got {found:?}\n{}",
        p.ast.written_refs.dump(&p.ast, &p.sm, Some(p.file))
    );
    let r = found[0];
    assert_eq!(
        r.entity,
        None,
        "line 4: dependent pattern ref 'g' in W<T> was wrongly resolved to {:?}\n{}",
        r.entity,
        p.ast.written_refs.dump(&p.ast, &p.sm, Some(p.file))
    );
    assert_ne!(
        r.flags & REF_DEPENDENT,
        0,
        "line 4: dependent pattern ref 'g' in W<T> must keep REF_DEPENDENT (flags={:#x})\n{}",
        r.flags,
        p.ast.written_refs.dump(&p.ast, &p.sm, Some(p.file))
    );
}
