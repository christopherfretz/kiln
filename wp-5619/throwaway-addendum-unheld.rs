//! THROWAWAY WP-5619: the initialized variables of a function body that
//! no statement holds.
#![allow(missing_docs, clippy::all, clippy::pedantic)]
use crate::ast::Ast;
use crate::decl::{DeclFlags, DeclKind};
use crate::expr::ExprKind;
use crate::ids::{DeclId, ExprId, ListId, RawId, StmtId};
use crate::stmt::StmtKind as K;
use std::collections::HashSet;
use std::fmt::Write as _;

#[derive(Default)]
struct W {
    held: HashSet<DeclId>,
    stmts: Vec<StmtId>,
    exprs: Vec<ExprId>,
    seen: HashSet<ExprId>,
    seen_s: HashSet<StmtId>,
}

impl W {
    fn hold(&mut self, ast: &Ast, d: DeclId) {
        if !self.held.insert(d) {
            return;
        }
        if let Some(e) = ast.decls.var(d).and_then(|v| v.init) {
            self.exprs.push(e);
        }
        if let Some(l) = ast.decls.decomp_bindings(d) {
            for b in ast.lists.iter::<DeclId>(l) {
                self.held.insert(b);
                if let Some(h) = ast.decls.binding_var(b) {
                    self.hold(ast, h);
                }
            }
        }
    }
    fn list(&mut self, ast: &Ast, l: ListId) {
        self.stmts.extend(ast.lists.iter::<StmtId>(l));
    }
    fn stmt(&mut self, ast: &Ast, s: StmtId) {
        if !self.seen_s.insert(s) {
            return;
        }
        let st = &ast.stmts;
        match st.get(s).kind() {
            K::CompoundStmt => self.list(ast, st.compound_body(s)),
            K::ExprStmt => self.exprs.push(st.expr_stmt_expr(s)),
            K::DeclStmt => {
                for d in ast.lists.iter::<DeclId>(st.decl_stmt_decls(s)) {
                    self.hold(ast, d);
                }
            }
            K::IfStmt => {
                let i = *st.if_data(s);
                self.stmts.extend([i.init, i.then, i.els].into_iter().flatten());
                self.exprs.extend(i.cond);
                i.cond_var.into_iter().for_each(|v| self.hold(ast, v));
            }
            K::SwitchStmt => {
                let i = *st.switch_data(s);
                self.stmts.extend(i.init);
                self.stmts.push(i.body);
                self.exprs.push(i.cond);
                i.cond_var.into_iter().for_each(|v| self.hold(ast, v));
            }
            K::CaseStmt => self.stmts.push(st.case_data(s).sub),
            K::DefaultStmt => self.stmts.push(st.default_sub(s)),
            K::LabelStmt | K::AttributedStmt => self.stmts.push(st.sub_stmt(s)),
            K::WhileStmt | K::ForStmt | K::DoStmt => {
                let i = *st.loop_data(s);
                self.stmts.extend([i.init, i.body].into_iter().flatten());
                self.exprs.extend([i.cond, i.inc].into_iter().flatten());
                i.cond_var.into_iter().for_each(|v| self.hold(ast, v));
            }
            K::CXXForRangeStmt => {
                let i = *st.range_for_data(s);
                self.stmts.extend(i.init);
                self.stmts.push(i.body);
                self.exprs.extend([i.cond, i.inc].into_iter().flatten());
                for v in [Some(i.range), i.begin, i.end, Some(i.loop_var)].into_iter().flatten() {
                    self.hold(ast, v);
                }
            }
            K::CXXExpansionStmt => {
                let i = *st.expansion_data(s);
                self.stmts.extend(i.init);
                self.exprs.extend(i.range_init);
                self.exprs.extend(ast.lists.iter::<ExprId>(i.exprs));
                self.exprs.extend(ast.lists.iter::<ExprId>(i.count));
                self.hold(ast, i.decl);
                self.stmts.push(i.body);
                self.list(ast, i.prelude);
                self.list(ast, i.expansions);
            }
            K::ReturnStmt => self.exprs.extend(st.return_value(s)),
            K::CXXTryStmt => {
                self.stmts.push(st.try_block(s));
                self.list(ast, st.try_handlers(s));
            }
            K::CXXCatchStmt => {
                st.catch_var(s).into_iter().for_each(|v| self.hold(ast, v));
                self.stmts.push(st.catch_block(s));
            }
            K::IndirectGotoStmt => self.exprs.push(st.indirect_goto_target(s)),
            K::ContractAssertStmt => {
                self.exprs.push(st.contract_cond(s));
                st.contract_result_name(s).into_iter().for_each(|v| self.hold(ast, v));
            }
            K::CoreturnStmt => {
                self.exprs.extend(st.coreturn_operand(s));
                self.exprs.extend(st.coreturn_promise_call(s));
            }
            K::CoroutineBodyStmt => {
                let c = *st.coroutine_body(s);
                self.stmts.extend([c.body, c.promise_stmt]);
                self.hold(ast, c.promise);
                c.result_decl.into_iter().for_each(|v| self.hold(ast, v));
                self.exprs.extend([
                    c.init_suspend,
                    c.final_suspend,
                    c.allocate,
                    c.deallocate,
                    c.return_value,
                ]);
                self.stmts.extend(
                    [c.on_exception, c.on_fallthrough, c.return_stmt, c.return_on_alloc_failure]
                        .into_iter()
                        .flatten(),
                );
                self.list(ast, c.param_moves);
            }
            K::GCCAsmStmt => self.exprs.extend(st.asm_operands(s).iter().map(|o| o.expr)),
            _ => {}
        }
    }
    fn run(&mut self, ast: &Ast) {
        loop {
            if let Some(s) = self.stmts.pop() {
                self.stmt(ast, s);
            } else if let Some(e) = self.exprs.pop() {
                if !self.seen.insert(e) {
                    continue;
                }
                if ast.exprs.get(e).kind() == ExprKind::LambdaExpr {
                    let l = ast.exprs.lambda(e);
                    for c in l.captures.iter().filter(|c| c.init) {
                        if let Some(v) = c.var {
                            self.hold(ast, v);
                        }
                    }
                    self.stmts.extend(l.body);
                    if let Some(i) = l.inits {
                        self.exprs.extend(ast.lists.iter::<ExprId>(i));
                    }
                }
                if ast.exprs.get(e).kind() == ExprKind::StmtExpr {
                    self.stmts.push(ast.exprs.stmt_expr_body(e));
                }
                self.exprs.extend(ast.exprs.children(e, &ast.lists));
            } else {
                return;
            }
        }
    }
}

pub fn report(ast: &Ast, sm: &kiln_source::SourceManager, errors: bool) -> String {
    let name = |d: DeclId| {
        ast.decls
            .get(d)
            .name()
            .as_ident()
            .map_or_else(|| "<unnamed>".to_owned(), |s| ast.symbols().as_str(s).to_owned())
    };
    let mut w = W::default();
    let mut fns = 0;
    let heads = String::new();
    let mut evals: Vec<(DeclId, ListId)> = Vec::new();
    for f in ast.decls.ids() {
        if ast.decls.get(f).kind().is_function() {
            w.exprs.extend(ast.ctor_inits(f).map(|c| c.init));
            if let Some(p) = ast.templates.pattern_mem_inits.get(f) {
                for i in &p.inits {
                    match &i.init {
                        crate::templates::PatternMemInitArgs::Paren { args, .. } => {
                            w.exprs.extend(args.iter().copied());
                        }
                        crate::templates::PatternMemInitArgs::List(e) => w.exprs.push(*e),
                    }
                }
            }
            if let Some(&cs) = ast.decls.cold.contracts.get(f) {
                w.stmts.extend(ast.lists.iter::<StmtId>(cs));
            }
            if let Some(&b) = ast.decls.cold.eval_bodies.get(f) {
                evals.push((f, b));
                w.exprs.extend(ast.lists.iter::<ExprId>(b));
            }
            if let Some(b) = ast.decls.function(f).and_then(|x| x.body) {
                fns += 1;
                w.stmts.push(b);
            }
        }
    }
    w.run(ast);
    // The same with the default arguments and default member initializers
    // as roots, and the captures of every lambda of the arena.
    let mut decl_roots = W::default();
    for d in ast.decls.ids() {
        decl_roots.exprs.extend(ast.decls.var(d).and_then(|v| v.init).filter(|_| {
            ast.decls.get(d).kind() != DeclKind::Var
                || !ast.decls.get(d).ctx().is_some_and(|c| ast.decls.get(c).kind().is_function())
        }));
        if ast.decls.get(d).kind() == DeclKind::Field {
            decl_roots.exprs.extend(ast.decls.field(d).and_then(|f| f.init));
        }
    }
    decl_roots.run(ast);
    let mut arena_exprs = W::default();
    for i in 1..=ast.exprs.len() {
        arena_exprs.exprs.push(ExprId::new(i as u32));
    }
    arena_exprs.run(ast);
    // Any statement of the arena, attached to a body or not.
    let mut any = W::default();
    for i in 1..=ast.stmts.len() {
        any.stmt(ast, StmtId::new(i as u32));
    }
    let mut out = heads;
    let (mut total, mut unheld, mut uninit) = (0, 0, 0);
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.kind() != DeclKind::Var {
            continue;
        }
        let Some(f) = n.ctx().filter(|&c| ast.decls.get(c).kind().is_function()) else { continue };
        total += 1;
        if w.held.contains(&d) {
            continue;
        }
        if ast.decls.var(d).and_then(|v| v.init).is_none() {
            uninit += 1;
            continue;
        }
        unheld += 1;
        let body = ast.decls.function(f).and_then(|x| x.body).is_some();
        let which = if ast.spec_info(f).is_some() {
            "instantiation"
        } else if ast.described_template(f).is_some() {
            "pattern"
        } else {
            "function"
        };
        let at = sm.line_col(n.loc()).map_or((0, 0), |l| (l.line, l.col));
        let _ = writeln!(
            out,
            "UNHELD\t{}\tin={}\t{which}\t{}:{}\t{}{}{}{}{}{}{}",
            name(d),
            name(f),
            at.0,
            at.1,
            if n.has(DeclFlags::IMPLICIT) { "implicit " } else { "" },
            if n.has(DeclFlags::INVALID) { "invalid " } else { "" },
            if ast.decls.subst_failed(d).is_some() { "substfailed " } else { "" },
            if any.held.contains(&d) { "detached-stmt " } else { "" },
            if decl_roots.held.contains(&d) { "in-decl-init " } else { "" },
            if arena_exprs.held.contains(&d) { "detached-expr " } else { "" },
            if body { "" } else { "fn-has-no-body " },
        );
    }
        let mut callees = |at: (u32, u32), label: &str, root: ExprId| {
            let mut st = vec![root];
            let mut o = String::new();
            while let Some(e) = st.pop() {
                let k = ast.exprs.get(e).kind();
                if matches!(k, ExprKind::DeclRefExpr | ExprKind::MemberExpr) {
                    let d = ast.exprs.decl(e);
                    if ast.decls.get(d).kind().is_function() {
                        let l = sm.line_col(ast.decls.get(d).loc()).map_or((0, 0), |l| (l.line, l.col));
                        let nm = ast.decls.get(d).name();
                        let _ = write!(o, " {}@{}:{}", nm.as_ident().map_or_else(|| format!("{nm:?}"), |s| ast.symbols().as_str(s).to_owned()), l.0, l.1);
                    }
                }
                st.extend(ast.exprs.children(e, &ast.lists));
            }
            let _ = writeln!(out, "HEAD\t{}:{}\t{label}\t{:?}\t{}", at.0, at.1, ast.exprs.get(root).kind(), if o.is_empty() { " (builtin)" } else { &o });
        };
        for (f, l) in evals {
            let at = sm.line_col(ast.decls.get(f).loc()).map_or((0, 0), |l| (l.line, l.col));
            for e in ast.lists.iter::<ExprId>(l) { callees(at, name(f).as_str(), e); }
        }
    // What each expanded iterating statement's own record names.
    for i in 1..=ast.stmts.len() {
        let s = StmtId::new(i as u32);
        if !matches!(ast.stmts.get(s).kind(), K::CXXExpansionStmt | K::CXXForRangeStmt) || !w.seen_s.contains(&s) {
            continue;
        }
        let at = sm.line_col(ast.stmts.get(s).loc()).map_or((0, 0), |l| (l.line, l.col));
        if ast.stmts.get(s).kind() == K::CXXForRangeStmt {
            let r = *ast.stmts.range_for_data(s);
            let init = |v: Option<DeclId>| v.and_then(|v| ast.decls.var(v)).and_then(|v| v.init);
            for (l, e) in [("begin", init(r.begin)), ("end", init(r.end)), ("cond", r.cond), ("inc", r.inc), ("var", init(Some(r.loop_var)))] {
                if let Some(e) = e { callees(at, l, e); }
            }
        } else if ast.stmts.expansion_expanded(s) && ast.stmts.expansion_form(s) == crate::stmt::ExpansionForm::Iterating {
            let x = *ast.stmts.expansion_data(s);
            for e in ast.lists.iter::<ExprId>(x.count) { callees(at, "count", e); }
            for ds in ast.lists.iter::<StmtId>(x.prelude).skip(1) {
                for d in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(ds)) {
                    if let Some(e) = ast.decls.var(d).and_then(|v| v.init) { callees(at, "begin", e); }
                }
            }
            if let Some(c) = ast.lists.iter::<StmtId>(x.expansions).next() {
                for ds in ast.lists.iter::<StmtId>(ast.stmts.compound_body(c)).take(2) {
                    if ast.stmts.get(ds).kind() != K::DeclStmt { continue; }
                    for d in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(ds)) {
                        if let Some(e) = ast.decls.var(d).and_then(|v| v.init) { callees(at, "elem0", e); }
                    }
                }
            }
        }
    }
    let orphans = ast.unreachable_exprs();
    let lits = orphans.iter().filter(|&&e| ast.exprs.get(e).kind() == ExprKind::IntegerLiteral).count();
    let _ = writeln!(out, "ORPHANS\texprs={}\tliterals={lits}", orphans.len());
    let _ = writeln!(
        out,
        "UNHELD-TOTAL\tbodies={fns}\tblock-vars={total}\tunheld-init={unheld}\tunheld-noinit={uninit}\terrors={errors}"
    );
    out
}
