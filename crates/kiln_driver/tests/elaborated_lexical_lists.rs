//! WP-5596: lexical lists for elaborated-type-specifier tags (spec/ast.md §6.1).
//!
//! Verifies the single-list invariant (every user-written `CXXRecord` / `Enum`
//! appears in exactly one lexical list in creation order: namespace/TU members,
//! class members, `DeclStmt`, or `Ast::stmt_declared_classes`), creation order
//! across block, class, namespace, and non-`DeclStmt` positions, class
//! `lexical_ctx`, delayed class parts, friend exclusion,
//! templates, C mode, PCH snapshot round-trip, and all-headers units.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::path::Path;

use kiln_ast::decl::{DeclFlags, DeclKind, TemplLinkKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::stmt::StmtKind;
use kiln_ast::{Ast, DeclId, ExprId, StmtId};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn name_of(ast: &Ast, d: DeclId) -> String {
    let n = ast.decls.get(d);
    if let Some(sym) = n.name().as_ident() {
        ast.symbols().as_str(sym).to_owned()
    } else {
        format!("<{:?}>", n.kind())
    }
}

fn names_of(ast: &Ast, ds: impl IntoIterator<Item = DeclId>) -> Vec<String> {
    ds.into_iter().map(|d| name_of(ast, d)).collect()
}

struct SingleListChecker<'a> {
    ast: &'a Ast,
    counts: BTreeMap<DeclId, Vec<String>>,
    visited_stmts: std::collections::HashSet<StmtId>,
    visited_exprs: std::collections::HashSet<ExprId>,
    visited_decls: std::collections::HashSet<DeclId>,
}

fn is_instantiation_or_inside(ast: &Ast, mut d: DeclId) -> bool {
    for _ in 0..64 {
        if ast.instantiated_from(d).is_some_and(|f| f != d)
            || ast.spec_info(d).is_some_and(|(_, s)| {
                s.kind != kiln_ast::templates::SpecKind::ExplicitSpecialization
            })
        {
            return true;
        }
        let Some(p) = ast.decls.get(d).ctx() else { break };
        d = p;
    }
    false
}

impl<'a> SingleListChecker<'a> {
    fn new(ast: &'a Ast) -> Self {
        Self {
            ast,
            counts: BTreeMap::new(),
            visited_stmts: std::collections::HashSet::new(),
            visited_exprs: std::collections::HashSet::new(),
            visited_decls: std::collections::HashSet::new(),
        }
    }

    fn record(&mut self, d: DeclId, where_: String) {
        if matches!(self.ast.decls.get(d).kind(), DeclKind::CXXRecord | DeclKind::Enum) {
            self.counts.entry(d).or_default().push(where_);
        }
    }

    fn walk_expr(&mut self, e: ExprId) {
        if !self.visited_exprs.insert(e) {
            return;
        }
        let k = self.ast.exprs.get(e).kind();
        match k {
            ExprKind::LambdaExpr => {
                let id = self.ast.exprs.lambda_id(e);
                let lam = self.ast.exprs.lambdas.get(id);
                let ms: Vec<DeclId> = self.ast.decls.members(lam.closure).collect();
                for m in ms {
                    self.walk_decl_body(m);
                }
            }
            ExprKind::StmtExpr => {
                let s = self.ast.exprs.stmt_expr_body(e);
                self.walk_stmt(s);
            }
            _ => {}
        }
        let children = self.ast.exprs.children(e, &self.ast.lists);
        for child in children {
            self.walk_expr(child);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn walk_stmt(&mut self, s: StmtId) {
        if !self.visited_stmts.insert(s) {
            return;
        }
        let side: Vec<DeclId> = self.ast.stmt_declared_classes(s).collect();
        for d in side {
            self.record(d, format!("stmt_declared_classes({s:?})"));
            self.walk_decl_body(d);
        }
        match self.ast.stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                let subs: Vec<StmtId> =
                    self.ast.lists.iter::<StmtId>(self.ast.stmts.compound_body(s)).collect();
                for sub in subs {
                    self.walk_stmt(sub);
                }
            }
            StmtKind::DeclStmt => {
                let ds: Vec<DeclId> =
                    self.ast.lists.iter::<DeclId>(self.ast.stmts.decl_stmt_decls(s)).collect();
                for d in ds {
                    self.record(d, format!("decl_stmt({s:?})"));
                    self.walk_decl_body(d);
                }
            }
            StmtKind::ExprStmt => {
                let e = self.ast.stmts.expr_stmt_expr(s);
                self.walk_expr(e);
            }
            StmtKind::IfStmt => {
                let d = self.ast.stmts.if_data(s);
                if let Some(i) = d.init {
                    self.walk_stmt(i);
                }
                if let Some(v) = d.cond_var {
                    self.walk_decl_body(v);
                }
                if let Some(c) = d.cond {
                    self.walk_expr(c);
                }
                if let Some(th) = d.then {
                    self.walk_stmt(th);
                }
                if let Some(el) = d.els {
                    self.walk_stmt(el);
                }
            }
            StmtKind::SwitchStmt => {
                let d = self.ast.stmts.switch_data(s);
                if let Some(i) = d.init {
                    self.walk_stmt(i);
                }
                if let Some(v) = d.cond_var {
                    self.walk_decl_body(v);
                }
                self.walk_expr(d.cond);
                self.walk_stmt(d.body);
            }
            StmtKind::CaseStmt => {
                let d = self.ast.stmts.case_data(s);
                self.walk_expr(d.lhs);
                if let Some(r) = d.rhs {
                    self.walk_expr(r);
                }
                self.walk_stmt(d.sub);
            }
            StmtKind::DefaultStmt => {
                let sub = self.ast.stmts.default_sub(s);
                self.walk_stmt(sub);
            }
            StmtKind::LabelStmt | StmtKind::AttributedStmt => {
                let sub = self.ast.stmts.sub_stmt(s);
                self.walk_stmt(sub);
            }
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let d = self.ast.stmts.loop_data(s);
                if let Some(i) = d.init {
                    self.walk_stmt(i);
                }
                if let Some(v) = d.cond_var {
                    self.walk_decl_body(v);
                }
                if let Some(c) = d.cond {
                    self.walk_expr(c);
                }
                if let Some(inc) = d.inc {
                    self.walk_expr(inc);
                }
                if let Some(b) = d.body {
                    self.walk_stmt(b);
                }
            }
            StmtKind::CXXForRangeStmt => {
                let d = self.ast.stmts.range_for_data(s);
                if let Some(i) = d.init {
                    self.walk_stmt(i);
                }
                self.walk_decl_body(d.range);
                self.walk_decl_body(d.loop_var);
                self.walk_stmt(d.body);
            }
            StmtKind::CXXExpansionStmt => {
                let d = self.ast.stmts.expansion_data(s);
                if let Some(i) = d.init {
                    self.walk_stmt(i);
                }
                if let Some(r) = d.range_init {
                    self.walk_expr(r);
                }
                let es: Vec<ExprId> = self.ast.lists.iter::<ExprId>(d.exprs).collect();
                for e in es {
                    self.walk_expr(e);
                }
                self.walk_stmt(d.body);
            }
            StmtKind::ReturnStmt => {
                if let Some(e) = self.ast.stmts.return_value(s) {
                    self.walk_expr(e);
                }
            }
            StmtKind::CoreturnStmt => {
                if let Some(e) = self.ast.stmts.coreturn_operand(s) {
                    self.walk_expr(e);
                }
            }
            StmtKind::CXXTryStmt => {
                let tb = self.ast.stmts.try_block(s);
                self.walk_stmt(tb);
                let hs: Vec<StmtId> =
                    self.ast.lists.iter::<StmtId>(self.ast.stmts.try_handlers(s)).collect();
                for h in hs {
                    self.walk_stmt(h);
                }
            }
            StmtKind::CXXCatchStmt => {
                let cb = self.ast.stmts.catch_block(s);
                self.walk_stmt(cb);
            }
            StmtKind::CoroutineBodyStmt => {
                let b = self.ast.stmts.coroutine_body(s).body;
                self.walk_stmt(b);
            }
            StmtKind::ContractAssertStmt => {
                let e = self.ast.stmts.contract_cond(s);
                self.walk_expr(e);
            }
            StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt
            | StmtKind::IndirectGotoStmt
            | StmtKind::GCCAsmStmt => {}
        }
    }

    fn walk_decl_body(&mut self, d: DeclId) {
        if !self.visited_decls.insert(d) {
            return;
        }
        let n = self.ast.decls.get(d);
        let is_closure = n.kind() == DeclKind::CXXRecord && self.ast.closure_lambda(d).is_some();
        if n.has(DeclFlags::IMPLICIT) && !is_closure {
            return;
        }
        if is_instantiation_or_inside(self.ast, d) {
            return;
        }
        match n.kind() {
            DeclKind::TranslationUnit
            | DeclKind::Namespace
            | DeclKind::LinkageSpec
            | DeclKind::Export => {
                let ms: Vec<DeclId> = self.ast.decls.members(d).collect();
                for m in ms {
                    self.record(m, format!("ns_members({d:?})"));
                    self.walk_decl_body(m);
                }
            }
            DeclKind::CXXRecord
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::ClassTemplateSpecialization => {
                let ms: Vec<DeclId> = self.ast.decls.members(d).collect();
                for m in ms {
                    self.record(m, format!("class_members({d:?})"));
                    self.walk_decl_body(m);
                }
            }
            DeclKind::Friend => {
                if let kiln_ast::decl::FriendTarget::Decl(t) = self.ast.decls.friend_target(d) {
                    self.walk_decl_body(t);
                }
            }
            DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate => {
                if let Some(pat) = self.ast.template_info(d).and_then(|t| t.pattern) {
                    self.walk_decl_body(pat);
                }
            }
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion => {
                if let Some(fd) = self.ast.decls.function(d) {
                    let params: Vec<DeclId> = self.ast.lists.iter::<DeclId>(fd.params).collect();
                    let body = fd.body;
                    for p in params {
                        if let Some(def) = self.ast.decls.param(p).and_then(|pd| pd.default_arg) {
                            self.walk_expr(def);
                        }
                    }
                    if let Some(b) = body {
                        self.walk_stmt(b);
                    }
                }
            }
            DeclKind::Var => {
                if let Some(init) = self.ast.decls.var(d).and_then(|vd| vd.init) {
                    self.walk_expr(init);
                }
            }
            DeclKind::Field => {
                if let Some(init) = self.ast.decls.field(d).and_then(|fd| fd.init) {
                    self.walk_expr(init);
                }
            }
            _ => {}
        }
    }
}

/// Walks every lexical list in `ast` (namespace/TU/linkage/export members,
/// class members, `DeclStmt` lists, and `stmt_declared_classes` side lists)
/// and returns all violations of the single-list invariant for user-written
/// `CXXRecord` / `Enum` declarations.
fn check_single_lexical_list(ast: &Ast) -> Vec<String> {
    let mut checker = SingleListChecker::new(ast);
    checker.walk_decl_body(ast.tu);
    let counts = checker.counts;

    let mut violations = Vec::new();
    // Verify all_stmt_declared_classes matches stmt_declared_classes(s).
    let all_side: Vec<(StmtId, DeclId)> = ast.all_stmt_declared_classes().collect();
    let mut from_per_stmt = Vec::new();
    for &(s, _) in ast.stmts.all_declared_classes() {
        for d in ast.stmt_declared_classes(s) {
            from_per_stmt.push((s, d));
        }
    }
    if all_side != from_per_stmt {
        violations.push("all_stmt_declared_classes diverged from per-stmt accessor".to_owned());
    }

    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if !matches!(n.kind(), DeclKind::CXXRecord | DeclKind::Enum) {
            continue;
        }
        if n.has(DeclFlags::IMPLICIT) || n.has(DeclFlags::INJECTED) {
            continue;
        }
        // Skip template patterns (owned by ClassTemplate) and instantiations.
        if ast.decls.record(d).is_some_and(|r| {
            matches!(r.templ.get(), Some((TemplLinkKind::Pattern, _))) || r.lambda.is_some()
        }) {
            continue;
        }
        if is_instantiation_or_inside(ast, d) {
            continue;
        }
        let places = counts.get(&d).map_or(&[][..], Vec::as_slice);
        if places.len() != 1 {
            let ctx_desc = n.ctx().map(|c| {
                format!(
                    "{c:?}({:?},{},in_counts={},inst_from={:?},spec={:?})",
                    ast.decls.get(c).kind(),
                    name_of(ast, c),
                    counts.contains_key(&c),
                    ast.instantiated_from(c),
                    ast.spec_info(c).map(|(_, s)| s.kind),
                )
            });
            let lex_desc = ast
                .decls
                .lexical_ctx(d)
                .map(|c| format!("{c:?}({:?},{})", ast.decls.get(c).kind(), name_of(ast, c)));
            violations.push(format!(
                "tag {:?} ({:?}, name={}, ctx={:?}, lex={:?}, loc={:?}) listed {} times: {:?}",
                d,
                n.kind(),
                name_of(ast, d),
                ctx_desc,
                lex_desc,
                n.loc(),
                places.len(),
                places
            ));
        }
    }
    violations
}

fn parse_cpp<T: Send>(
    name: &str,
    src: &str,
    extra: &[&str],
    f: impl FnOnce(&Ast) -> T + Send,
) -> T {
    let d = scratch::scratch(name);
    let path = d.join("t.cpp");
    std::fs::write(&path, src).unwrap();
    let mut args: Vec<String> = vec![
        "--target=x86_64-unknown-linux-gnu".into(),
        "-std=c++23".into(),
        "-fsyntax-only".into(),
        "-w".into(),
    ];
    args.extend(extra.iter().map(|&s| s.to_owned()));
    args.push(path.to_str().unwrap().to_owned());
    let rep = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        let viols = check_single_lexical_list(fe.ast);
        assert!(viols.is_empty(), "{name}: single-list violations:\n{viols:#?}");
        f(fe.ast)
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "{name}: parse errors: {:?}", rep.first_error);
    rep.value.unwrap()
}

fn find_fn_body(ast: &Ast, name: &str) -> StmtId {
    let f = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind().is_function()
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
                && ast.decls.function(d).and_then(|fd| fd.body).is_some()
        })
        .unwrap_or_else(|| panic!("function {name} not found"));
    ast.decls.function(f).unwrap().body.unwrap()
}

fn find_decl(ast: &Ast, kind: DeclKind, name: &str) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == kind
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("{kind:?} {name} not found"))
}

fn compound_children(ast: &Ast, s: StmtId) -> Vec<StmtId> {
    ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)).collect()
}

fn decl_stmt_names(ast: &Ast, s: StmtId) -> Vec<String> {
    assert_eq!(ast.stmts.get(s).kind(), StmtKind::DeclStmt);
    names_of(ast, ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)))
}

#[test]
fn block_decl_stmts_and_creation_order() {
    // 1. Simple variable declaration: Q, p
    parse_cpp("r1_simple", "void f() { struct Q *p; }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["Q", "p"]);
        assert_eq!(ast.all_stmt_declared_classes().count(), 0);
    });

    // 2. Twin with prior `struct Q;`: p only
    parse_cpp("r1_prior", "struct Q; void f() { struct Q *p; }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["p"]);
    });

    // 3. Multi-declarator: Q, p, q
    parse_cpp("r1_multi", "void f() { struct Q *p, *q; }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["Q", "p", "q"]);
    });

    // 4. Typedef & using alias: Q, T | R, U
    parse_cpp(
        "r1_typedef_using",
        "void f() { typedef struct Q *T; using U = struct R *; }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["Q", "T"]);
            assert_eq!(decl_stmt_names(ast, stmts[1]), vec!["R", "U"]);
        },
    );

    // 5. Block-scope function declaration parameter: P, g
    parse_cpp("r1_block_fn_param", "void f() { void g(struct P *); }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["P", "g"]);
    });

    // 6. Creation order in initializers: `int n = sizeof(struct Q *);` -> n, Q
    //    and `struct Q *p = (struct R *)0, *q;` -> Q, p, R, q
    parse_cpp(
        "r1_init_creation_order",
        "void f() { int n = sizeof(struct Q *); }\n\
         void g() { struct A *p = (struct A *)(struct B *)0, *q; }\n",
        &[],
        |ast| {
            let fs = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(decl_stmt_names(ast, fs[0]), vec!["n", "Q"]);
            let gs = compound_children(ast, find_fn_body(ast, "g"));
            assert_eq!(decl_stmt_names(ast, gs[0]), vec!["A", "p", "B", "q"]);
        },
    );

    // 7. `for` init-statement: Q, p
    parse_cpp(
        "r1_for_init",
        "int f() { for (struct Q *p = nullptr; p;) return 1; return 0; }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            let init = ast.stmts.loop_data(stmts[0]).init.expect("for init");
            assert_eq!(decl_stmt_names(ast, init), vec!["Q", "p"]);
            assert_eq!(ast.all_stmt_declared_classes().count(), 0);
        },
    );

    // 8. Redeclaration chain across two statements: first [Q1, p], second [Q2, x] with prev(Q2)==Q1
    parse_cpp(
        "r1_redecl_chain",
        "void f() { struct Q *p; struct Q { int v; } x; p = &x; }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            let d1: Vec<DeclId> =
                ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(stmts[0])).collect();
            let d2: Vec<DeclId> =
                ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(stmts[1])).collect();
            assert_eq!(names_of(ast, d1.iter().copied()), vec!["Q", "p"]);
            assert_eq!(names_of(ast, d2.iter().copied()), vec!["Q", "x"]);
            assert_eq!(ast.prev(d2[0]), Some(d1[0]));
        },
    );

    // 9. Macro expansion inside DeclStmt
    parse_cpp("r1_macro", "#define DECL struct Q *p;\nvoid f() { DECL }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["Q", "p"]);
    });
}

#[test]
#[allow(clippy::too_many_lines)]
fn class_bodies_delayed_parts_local_class_and_friends() {
    // 1. Out-of-namespace class definition: members(N) = [Y, p], lexical_ctx(Y) = N, ctx(Y) = legacy
    parse_cpp(
        "r2_out_of_ns",
        "namespace legacy { struct A { struct N; }; }\n\
         struct legacy::A::N { struct Y *p; };\n",
        &[],
        |ast| {
            let legacy = find_decl(ast, DeclKind::Namespace, "legacy");
            let n_def = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && name_of(ast, d) == "N"
                        && ast.definition(d) == Some(d)
                })
                .expect("N def");
            let y = find_decl(ast, DeclKind::CXXRecord, "Y");
            assert_eq!(names_of(ast, ast.decls.members(n_def)), vec!["Y", "p"]);
            assert_eq!(ast.decls.lexical_ctx(y), Some(n_def));
            assert_eq!(ast.decls.get(y).ctx(), Some(legacy));
            assert!(!ast.decls.members(legacy).any(|m| m == y));
        },
    );

    // 2. Twin with prior `struct Y;` in namespace: nothing new in N
    parse_cpp(
        "r2_prior_in_ns",
        "namespace legacy { struct Y; struct A { struct N; }; }\n\
         struct legacy::A::N { struct Y *p; };\n",
        &[],
        |ast| {
            let n_def = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && name_of(ast, d) == "N"
                        && ast.definition(d) == Some(d)
                })
                .expect("N def");
            assert_eq!(names_of(ast, ast.decls.members(n_def)), vec!["p"]);
        },
    );

    // 3. In-namespace class body: members(N) = [a, Y, p] and [R, P, h]
    parse_cpp(
        "r2_in_ns",
        "namespace n { struct N { int a; struct Y *p; struct R *h(struct P *); }; }\n",
        &[],
        |ast| {
            let n = find_decl(ast, DeclKind::CXXRecord, "N");
            assert_eq!(names_of(ast, ast.decls.members(n)), vec!["a", "Y", "p", "R", "P", "h"]);
        },
    );

    // 4. Delayed class parts (default arg, noexcept, NSDMI): appended after members in replay order
    parse_cpp(
        "r2_delayed_parts",
        "struct N {\n\
           int a;\n\
           void g(struct Q * = (struct Q *)(struct R *)0) noexcept(sizeof(struct S *) > 0);\n\
           int x = sizeof(struct T *);\n\
         };\n",
        &[],
        |ast| {
            let n = find_decl(ast, DeclKind::CXXRecord, "N");
            assert_eq!(
                names_of(ast, ast.decls.members(n)),
                vec!["a", "Q", "g", "x", "R", "S", "T"]
            );
            for nm in ["Q", "R", "S", "T"] {
                let tag = find_decl(ast, DeclKind::CXXRecord, nm);
                assert_eq!(ast.decls.lexical_ctx(tag), Some(n));
            }
            for nm in ["Q", "R", "T"] {
                let tag = find_decl(ast, DeclKind::CXXRecord, nm);
                assert_eq!(ast.decls.get(tag).ctx(), Some(ast.tu));
            }
        },
    );

    // 5. Local class member: DeclStmt = [L], members(L) = [Q, g], lexical_ctx(Q) = L, ctx(Q) = f
    parse_cpp(
        "r2_local_class",
        "void f() { struct L { void g(struct Q *); }; struct Q { int v; } x; }\n",
        &[],
        |ast| {
            let f = find_decl(ast, DeclKind::Function, "f");
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            let l = find_decl(ast, DeclKind::CXXRecord, "L");
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["L"]);
            assert_eq!(names_of(ast, ast.decls.members(l)), vec!["Q", "g"]);
            let q1 = ast.decls.members(l).next().unwrap();
            assert_eq!(ast.decls.lexical_ctx(q1), Some(l));
            assert_eq!(ast.decls.get(q1).ctx(), Some(f));
            let d2: Vec<DeclId> =
                ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(stmts[1])).collect();
            assert_eq!(names_of(ast, d2.iter().copied()), vec!["Q", "x"]);
            assert_eq!(ast.prev(d2[0]), Some(q1));
        },
    );

    // 6. Friend declaration stays unchanged (`FriendKind::Undeclared`, not a
    //    regular non-friend elaborated member, and not duplicated into ns).
    parse_cpp(
        "r2_friend_unchanged",
        "namespace n { struct N { friend struct Y; int a; }; }\n",
        &[],
        |ast| {
            let ns = find_decl(ast, DeclKind::Namespace, "n");
            let y = find_decl(ast, DeclKind::CXXRecord, "Y");
            assert_eq!(ast.decls.get(y).misc().friend(), kiln_ast::decl::FriendKind::Undeclared);
            assert!(!ast.decls.members(ns).any(|m| m == y));
        },
    );
}

#[test]
fn namespace_scope_creation_order() {
    parse_cpp(
        "r3_ns_order",
        "namespace n {\n\
           void g(struct P *);\n\
           struct R *h();\n\
           int x = sizeof(struct Q *);\n\
           auto lam = [](struct S *) -> struct T * { return nullptr; };\n\
         }\n",
        &[],
        |ast| {
            let ns = find_decl(ast, DeclKind::Namespace, "n");
            let user_names: Vec<String> = ast
                .decls
                .members(ns)
                .filter(|&m| !ast.decls.get(m).has(DeclFlags::IMPLICIT))
                .map(|m| name_of(ast, m))
                .collect();
            assert_eq!(user_names, vec!["P", "g", "R", "h", "x", "Q", "lam", "S", "T"]);
        },
    );
}

#[test]
fn non_decl_stmt_innermost_attachment() {
    // 1. if condition
    parse_cpp(
        "r4_if_cond",
        "int f(void *v) { if (struct Q *p = static_cast<struct Q *>(v)) return p != nullptr; return 0; }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(ast.stmts.get(stmts[0]).kind(), StmtKind::IfStmt);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[0])), vec!["Q"]);
            let all: Vec<(StmtId, String)> =
                ast.all_stmt_declared_classes().map(|(s, d)| (s, name_of(ast, d))).collect();
            assert_eq!(all, vec![(stmts[0], "Q".to_owned())]);
        },
    );

    // 2. return statement, expr statement, nested innermost statement
    parse_cpp(
        "r4_return_expr_nested",
        "int f(bool b) {\n\
           (void)sizeof(struct A *);\n\
           if (b) { return (struct B *)0 == 0; }\n\
           return (struct C *)0 == 0;\n\
         }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[0])), vec!["A"]);
            // Outer IfStmt and its CompoundStmt must NOT claim B; inner ReturnStmt owns B.
            assert_eq!(ast.stmt_declared_classes(stmts[1]).count(), 0);
            let then_block = ast.stmts.if_data(stmts[1]).then.expect("if then");
            assert_eq!(ast.stmt_declared_classes(then_block).count(), 0);
            let inner_ret = compound_children(ast, then_block)[0];
            assert_eq!(ast.stmts.get(inner_ret).kind(), StmtKind::ReturnStmt);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(inner_ret)), vec!["B"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[2])), vec!["C"]);
        },
    );

    // 3. while, for cond+inc, range-for, catch, ctor mem-initializer
    parse_cpp(
        "r4_control_catch_ctor",
        "struct C { int x; C() : x(sizeof(struct M *)) {} };\n\
         void f() {\n\
           while (struct W *w = nullptr) {}\n\
           for (; struct Fc *c = nullptr; (void)(struct Fi *)0) {}\n\
           for (struct Fr *r : *(struct Fr *(*)[1])0) {}\n\
           try {} catch (struct E **e) {}\n\
         }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[0])), vec!["W"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[1])), vec!["Fc", "Fi"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[2])), vec!["Fr"]);
            let catch_stmt =
                ast.lists.iter::<StmtId>(ast.stmts.try_handlers(stmts[3])).next().unwrap();
            assert_eq!(names_of(ast, ast.stmt_declared_classes(catch_stmt)), vec!["E"]);
        },
    );
}

#[test]
fn templates_instantiations_unchanged_and_pattern_listed() {
    let src = r"
template<class T> struct N { struct Y *p; int a; };
N<int> n1;
N<double> n2;

template<class T> struct M {
    void m() {
        struct Mq *p;
        (void)(struct Mr *)0;
        (void)p;
    }
    void m_inst() {
        struct Md { int v; } d;
        (void)d;
    }
};

template<class T> void f() {
    struct Q *p;
    struct Q { int v; } x;
    p = &x;
}
void call_f() {
    f<int>();
    f<double>();
    M<int>().m_inst();
    auto gl = [](auto v) {
        struct Gq *p;
        (void)p;
        (void)v;
        return (struct Gr *)0;
    };
    (void)gl(1);
    (void)gl(2.0);
}
";
    parse_cpp("templates", src, &[], |ast| {
        let ct = find_decl(ast, DeclKind::ClassTemplate, "N");
        let pat = ast.template_info(ct).and_then(|t| t.pattern).unwrap();
        assert_eq!(names_of(ast, ast.decls.members(pat)), vec!["Y", "p", "a"]);

        // Inspect instantiations of `f<T>`: check whether `p`'s pointee record
        // and `x`'s record match in each specialization, and pin that each
        // instantiated `DeclStmt` did not duplicate the reference-only tag.
        let ft = find_decl(ast, DeclKind::FunctionTemplate, "f");
        let mut specs = 0;
        for &s in ast.templates.specs_of(ft) {
            let Some(body) = ast.decls.function(s).and_then(|fd| fd.body) else { continue };
            let stmts = compound_children(ast, body);
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["p"]);
            assert_eq!(decl_stmt_names(ast, stmts[1]), vec!["Q", "x"]);
            let p_decl =
                ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(stmts[0])).next().unwrap();
            let d2: Vec<DeclId> =
                ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(stmts[1])).collect();
            let x_decl = d2[1];
            let p_ty = ast.decls.get(p_decl).ty().unwrap();
            let p_pointee = ast.types.pointee(p_ty).and_then(|t| ast.types.as_record(t));
            let x_rec = ast.decls.get(x_decl).ty().and_then(|t| ast.types.as_record(t));
            eprintln!(
                "f spec #{specs}: p_pointee={p_pointee:?} x_rec={x_rec:?} same_first={}",
                p_pointee.map(|a| ast.first(a)) == x_rec.map(|b| ast.first(b))
            );
            assert_eq!(
                p_pointee.map(|a| ast.first(a)),
                x_rec.map(|b| ast.first(b)),
                "p and x in f<T> instantiation share the same record entity"
            );
            specs += 1;
        }
        assert_eq!(specs, 2);
    });
}

#[test]
fn union_enum_lambdas_and_extended_stmt_positions() {
    // Unions and opaque enums at block and class scope.
    parse_cpp(
        "union_enum",
        "void f() {\n\
           union U *u;\n\
           enum E : int;\n\
           enum E *ep;\n\
           enum class SC : int;\n\
           (void)u; (void)ep;\n\
         }\n\
         struct C {\n\
           union V *v;\n\
           enum CE : int;\n\
           enum CE *cep;\n\
         };\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["U", "u"]);
            assert_eq!(decl_stmt_names(ast, stmts[1]), vec!["E"]);
            assert_eq!(decl_stmt_names(ast, stmts[2]), vec!["ep"]);
            assert_eq!(decl_stmt_names(ast, stmts[3]), vec!["SC"]);
            let c = find_decl(ast, DeclKind::CXXRecord, "C");
            assert_eq!(names_of(ast, ast.decls.members(c)), vec!["V", "v", "CE", "cep"]);
        },
    );

    // Lambdas in block scope and in class NSDMI.
    parse_cpp(
        "lambdas_block_and_nsdmi",
        "void f() {\n\
           auto l = [](struct Lp *p) -> struct Lr * { (void)p; (void)(struct Lb *)0; return nullptr; };\n\
           (void)l;\n\
         }\n\
         struct C {\n\
           int x = [](struct Np *p) -> struct Nr * { (void)p; (void)(struct Nb *)0; return nullptr; }(nullptr) == nullptr;\n\
         };\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["l", "Lp", "Lr"]);
            let c = find_decl(ast, DeclKind::CXXRecord, "C");
            let user_c: Vec<String> = ast
                .decls
                .members(c)
                .filter(|&m| !ast.decls.get(m).has(DeclFlags::IMPLICIT))
                .map(|m| name_of(ast, m))
                .collect();
            assert_eq!(user_c, vec!["x", "Np", "Nr"]);
        },
    );

    // Remaining non-DeclStmt positions: alignof, typeid, new, template argument,
    // switch cond, noexcept/requires, trailing return type, nested blocks, macro.
    parse_cpp(
        "r4_extended",
        "#define CAST_MACRO (void)(struct MacroR4 *)0\n\
         namespace std { class type_info { public: virtual ~type_info(); }; }\n\
         template<class T> struct Box {};\n\
         auto tr() -> struct Tr * { return nullptr; }\n\
         void f(int k) {\n\
           (void)alignof(struct Al *);\n\
           (void)typeid(struct Ti *);\n\
           (void)new struct Nw *;\n\
           (void)sizeof(Box<struct Ta *>);\n\
           switch (int s = sizeof(struct Sw *)) { default: (void)s; break; }\n\
           (void)noexcept(sizeof(struct Nx *) > 0);\n\
           (void)requires { sizeof(struct Rq *); };\n\
           if (k) { { (void)(struct Deep *)0; } }\n\
           CAST_MACRO;\n\
         }\n",
        &[],
        |ast| {
            let tu_names: Vec<String> = ast
                .decls
                .members(ast.tu)
                .filter(|&m| !ast.decls.get(m).has(DeclFlags::IMPLICIT))
                .map(|m| name_of(ast, m))
                .collect();
            let tr_pos = tu_names.iter().position(|n| n == "Tr").unwrap();
            let fn_pos = tu_names.iter().position(|n| n == "tr").unwrap();
            assert!(tr_pos < fn_pos, "Tr must precede tr in TU members: {tu_names:?}");

            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[0])), vec!["Al"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[1])), vec!["Ti"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[2])), vec!["Nw"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[3])), vec!["Ta"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[4])), vec!["Sw"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[5])), vec!["Nx"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[6])), vec!["Rq"]);
            // Deep must be attached to the innermost ExprStmt, not the IfStmt or blocks.
            assert_eq!(ast.stmt_declared_classes(stmts[7]).count(), 0);
            let outer_block = ast.stmts.if_data(stmts[7]).then.unwrap();
            let inner_block = compound_children(ast, outer_block)[0];
            let deep_stmt = compound_children(ast, inner_block)[0];
            assert_eq!(ast.stmt_declared_classes(outer_block).count(), 0);
            assert_eq!(ast.stmt_declared_classes(inner_block).count(), 0);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(deep_stmt)), vec!["Deep"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[8])), vec!["MacroR4"]);
        },
    );
}

#[test]
fn c_mode_block_and_prototype_scope() {
    let d = scratch::scratch("c_mode_wp5596");
    let path = d.join("t.c");
    std::fs::write(
        &path,
        "void g(struct P *p);\nvoid f(void) { struct Q *q; (void)sizeof(struct R *); }\n",
    )
    .unwrap();
    let args: Vec<String> = vec![
        "--target=x86_64-unknown-linux-gnu".into(),
        "-std=c17".into(),
        "-fsyntax-only".into(),
        "-w".into(),
        path.to_str().unwrap().to_owned(),
    ];
    let rep = run_front_end("kiln", &args, FrontEndOptions::default(), |fe| {
        let viols = check_single_lexical_list(fe.ast);
        assert!(viols.is_empty(), "C mode violations:\n{viols:#?}");
        let p = find_decl(fe.ast, DeclKind::CXXRecord, "P");
        assert!(fe.ast.decls.members(fe.ast.tu).any(|m| m == p));
        let stmts = compound_children(fe.ast, find_fn_body(fe.ast, "f"));
        assert_eq!(decl_stmt_names(fe.ast, stmts[0]), vec!["Q", "q"]);
        assert_eq!(names_of(fe.ast, fe.ast.stmt_declared_classes(stmts[1])), vec!["R"]);
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "C mode errors: {:?}", rep.first_error);
}

#[test]
fn pch_snapshot_preserves_stmt_declared_classes_and_lists() {
    let hdr = r"
namespace legacy { struct A { struct N; }; }
struct legacy::A::N { struct Y *p; };
inline int h_fn(void *v) {
    struct Q *q;
    if (struct I *i = static_cast<struct I *>(v)) return (struct R *)0 == 0;
    return 0;
}
";
    let body = "int main() { return h_fn(nullptr); }\n";
    let d = scratch::scratch("pch_wp5596");
    std::fs::write(d.join("h.h"), hdr).unwrap();
    std::fs::write(d.join("t.cpp"), body).unwrap();
    std::fs::write(d.join("textual.cpp"), format!("#include \"h.h\"\n{body}")).unwrap();

    let pre_args = vec![
        "--target=x86_64-unknown-linux-gnu".to_owned(),
        "-std=c++23".to_owned(),
        "-fkiln-pch-snapshot".to_owned(),
        "-x".to_owned(),
        "c++-header".to_owned(),
        d.join("h.h").to_str().unwrap().to_owned(),
        "-o".to_owned(),
        d.join("h.pch").to_str().unwrap().to_owned(),
    ];
    let code = kiln_driver::run(
        &pre_args,
        kiln_driver::Io {
            stdout: Box::new(std::io::sink()),
            stderr: kiln_driver::SharedWriter::new(std::io::sink()),
            stdin: Box::new(std::io::empty()),
        },
    );
    assert_eq!(code, 0, "pch build failed");

    let summarize = |ast: &Ast| -> (Vec<String>, Vec<String>, Vec<String>) {
        let viols = check_single_lexical_list(ast);
        assert!(viols.is_empty(), "single-list violations:\n{viols:#?}");
        let n_def = ast
            .decls
            .ids()
            .find(|&id| {
                ast.decls.get(id).kind() == DeclKind::CXXRecord
                    && name_of(ast, id) == "N"
                    && ast.definition(id) == Some(id)
            })
            .unwrap();
        let class_m = names_of(ast, ast.decls.members(n_def));
        let stmts = compound_children(ast, find_fn_body(ast, "h_fn"));
        let decl_s = decl_stmt_names(ast, stmts[0]);
        let side: Vec<String> =
            ast.all_stmt_declared_classes().map(|(_, id)| name_of(ast, id)).collect();
        (class_m, decl_s, side)
    };

    let pch_bytes = std::fs::read(d.join("h.pch")).unwrap();
    let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
    let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
    let roots_start =
        kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
    let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
    let sm: kiln_source::SourceManager = reader.get().expect("SourceManager");
    let interner: std::sync::Arc<kiln_source::symbol::Interner> = reader.get().expect("Interner");
    let mut engine = kiln_diag::DiagEngine::new(
        &sm,
        &kiln_diag::DiagOptions::default(),
        kiln_diag::MemorySink::new(),
    );
    engine.snap_restore(&mut reader).expect("DiagEngine");
    let pp_opts = kiln_pp::PpOptions::new(kiln_lex::Std::Cxx23);
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.snap_restore(&mut reader).expect("Preprocessor");
    let popts = kiln_parse::ParseOptions { std: kiln_lex::Std::Cxx23, ..Default::default() };
    let target = kiln_sema::target::Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
    let mut sema = kiln_parse::new_sema(
        std::sync::Arc::clone(&interner),
        &engine,
        target.clone(),
        &popts,
        kiln_parse::ConstexprLimits::default(),
    );
    sema.snap_restore(&mut reader).expect("Sema");
    let main_id = sm.add_virtual(&d.join("t.cpp").to_string_lossy(), body.to_owned()).unwrap();
    pp.enter_next_main_file(main_id).unwrap();
    let (tu, _) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
    assert_eq!(engine.error_count(), 0, "pch restored errors");
    let r_restored = summarize(&tu.ast);

    let textual_args = vec![
        "--target=x86_64-unknown-linux-gnu".to_owned(),
        "-std=c++23".to_owned(),
        "-fsyntax-only".to_owned(),
        d.join("textual.cpp").to_str().unwrap().to_owned(),
    ];
    let r_textual =
        run_front_end("kiln++", &textual_args, FrontEndOptions::default(), |fe| summarize(fe.ast))
            .unwrap();
    assert_eq!(r_textual.errors, 0, "textual errors: {:?}", r_textual.first_error);
    let r_textual = r_textual.value.expect("textual value");

    assert_eq!(r_restored, r_textual);
    assert_eq!(r_restored.0, vec!["Y", "p"]);
    assert_eq!(r_restored.1, vec!["Q", "q"]);
    assert_eq!(r_restored.2, vec!["R", "I"]);
}

#[test]
fn checker_catches_seeded_unlisted_and_duplicate_tags() {
    use kiln_ast::builder::{AstBuilder, DeclHead};
    use kiln_ast::decl::{FnSpec, TagKind};
    use kiln_ast::names::DeclName;
    use kiln_ast::types::{ExcSpec, FuncInfo, TargetTypes, TypeContext};
    use kiln_source::Loc;
    use kiln_source::symbol::Interner;
    use std::sync::Arc;

    let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(TargetTypes::default()));
    let tu = ast.tu;
    let fty = ast.types.function(kiln_ast::QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
    let mut b = AstBuilder::new(&mut ast);
    let f = b.function(
        DeclHead::new(tu, DeclName::ident(b.ast().symbols().intern("f")), Loc::INVALID),
        DeclKind::Function,
        fty,
        FnSpec::default(),
        None,
    );
    // Unlisted tag in function scope -> checker MUST report count == 0.
    let orphan = b.record(
        DeclHead::new(f, DeclName::ident(b.ast().symbols().intern("Orphan")), Loc::INVALID),
        TagKind::Struct,
        None,
    );
    let _ = orphan;
    let viols = check_single_lexical_list(&ast);
    assert_eq!(viols.len(), 1, "expected 1 violation for orphan tag, got {viols:?}");
    assert!(viols[0].contains("listed 0 times"), "{viols:?}");

    // Seed a duplicate listing: attach `orphan` to BOTH a DeclStmt AND the
    // statement's `stmt_declared_classes` side list -> checker MUST report count == 2.
    {
        let mut b = AstBuilder::new(&mut ast);
        let ds = b.decl_stmt(&[orphan], Loc::INVALID);
        let list = b.ast().stmts.decl_stmt_decls(ds);
        let body = b.compound(&[ds], Loc::INVALID, Loc::INVALID);
        b.set_body(f, body).unwrap();
        ast.stmts.set_declared_classes(ds, list);
    }
    let viols = check_single_lexical_list(&ast);
    assert_eq!(viols.len(), 1, "expected 1 violation for duplicate tag, got {viols:?}");
    assert!(viols[0].contains("listed 2 times"), "{viols:?}");
}

#[test]
fn conformance_elab_corpus_single_list_invariant() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
    let dirs = [
        "dcl.type.elab",
        "basic.scope.pdecl",
        "class.local",
        "class.friend",
        "temp.local",
        "temp.friend",
    ];
    let mut checked = 0usize;
    let mut skipped_errors = 0usize;
    let mut all_viols = Vec::new();
    for dir in dirs {
        let mut files: Vec<_> = std::fs::read_dir(root.join(dir))
            .unwrap()
            .filter_map(|e| {
                let p = e.ok()?.path();
                (p.extension().and_then(|s| s.to_str()) == Some("cpp")).then_some(p)
            })
            .collect();
        files.sort();
        for path in files {
            let content = std::fs::read_to_string(&path).unwrap_or_default();
            // Skip expect-error / negative tests or tests needing special flags.
            if content.contains("// expected-error") || content.contains("// RUN:") {
                continue;
            }
            let args = vec![
                "--target=x86_64-unknown-linux-gnu".to_owned(),
                "-std=c++23".to_owned(),
                "-fsyntax-only".to_owned(),
                "-w".to_owned(),
                path.to_str().unwrap().to_owned(),
            ];
            let Ok(rep) = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
                if fe.diags.error_count() == 0 {
                    check_single_lexical_list(fe.ast)
                } else {
                    Vec::new()
                }
            }) else {
                continue;
            };
            if rep.errors > 0 {
                skipped_errors += 1;
                continue;
            }
            checked += 1;
            if let Some(vs) = rep.value
                && !vs.is_empty()
            {
                all_viols.push(format!("{}: {vs:?}", path.display()));
            }
        }
    }
    eprintln!(
        "conformance_elab_corpus: checked={checked} skipped_errors={skipped_errors} violations={}",
        all_viols.len()
    );
    assert!(checked > 50, "expected >50 clean conformance files, got {checked}");
    assert!(all_viols.is_empty(), "conformance corpus violations:\n{all_viols:#?}");
}

#[test]
fn all_headers_single_list_invariant() {
    let d = scratch::scratch("all_headers_wp5596");
    let path = d.join("headers.cpp");
    let src = "\
#include <algorithm>
#include <functional>
#include <iostream>
#include <map>
#include <memory>
#include <optional>
#include <ostream>
#include <ranges>
#include <set>
#include <sstream>
#include <string>
#include <string_view>
#include <tuple>
#include <type_traits>
#include <unordered_map>
#include <variant>
#include <vector>
";
    std::fs::write(&path, src).unwrap();

    // 1. libstdc++
    let args = vec![
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        path.to_str().unwrap().to_owned(),
    ];
    let rep = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        let viols = check_single_lexical_list(fe.ast);
        eprintln!(
            "libstdcxx all-headers: side_entries={} violations={}",
            fe.ast.all_stmt_declared_classes().count(),
            viols.len()
        );
        assert!(viols.is_empty(), "libstdc++ violations:\n{viols:#?}");
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "libstdc++ errors: {:?}", rep.first_error);

    // 2. libc++ (when installed)
    if Path::new("/usr/include/c++/v1/type_traits").is_file() {
        let args = vec![
            "-std=c++20".to_owned(),
            "-stdlib=libc++".to_owned(),
            "-fsyntax-only".to_owned(),
            path.to_str().unwrap().to_owned(),
        ];
        let rep = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            let viols = check_single_lexical_list(fe.ast);
            eprintln!(
                "libcxx all-headers: side_entries={} violations={}",
                fe.ast.all_stmt_declared_classes().count(),
                viols.len()
            );
            assert!(viols.is_empty(), "libc++ violations:\n{viols:#?}");
        })
        .unwrap();
        assert_eq!(rep.errors, 0, "libc++ errors: {:?}", rep.first_error);
    }
}
