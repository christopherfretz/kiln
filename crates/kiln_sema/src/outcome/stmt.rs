//! Statements: one arm per kind, each side record by a pattern that names
//! every field.

use kiln_ast::fp::FpOverride;
use kiln_ast::ids::StringLitId;
use kiln_ast::roles::{Words, stmt_roles};
use kiln_ast::stmt::{
    AsmData, AsmOperand, CaseData, ContractSite, CoroutineBodyData, ExpansionData, IfData,
    LoopData, RangeForData, StmtKind as K, StmtNode, SwitchData,
};
use kiln_ast::{DeclId, StmtId};

use super::UnknownReason;
use super::masks::Site;
use super::stream::{Walker, Work, Written, fact};

impl Walker<'_, '_> {
    /// Writes statement `s`; its parts are deferred.
    pub(super) fn stmt(&mut self, s: StmtId) -> Written {
        let n = *self.ast.stmts.get(s);
        self.stmt_header(n.kind());
        match n.kind() {
            K::CompoundStmt => self.compound(s),
            K::DeclStmt => {
                self.decl_stmt(s);
                Ok(())
            }
            K::ExprStmt
            | K::NullStmt
            | K::DefaultStmt
            | K::BreakStmt
            | K::ContinueStmt
            | K::ReturnStmt
            | K::LabelStmt
            | K::GotoStmt
            | K::IndirectGotoStmt
            | K::AttributedStmt
            | K::CXXTryStmt
            | K::CoreturnStmt => self.stmt_words(&n),
            K::IfStmt => {
                self.if_stmt(s, &n);
                Ok(())
            }
            K::SwitchStmt => {
                self.switch_stmt(s);
                Ok(())
            }
            K::CaseStmt => {
                self.case_stmt(s);
                Ok(())
            }
            K::WhileStmt | K::DoStmt | K::ForStmt => {
                self.loop_stmt(s);
                Ok(())
            }
            K::CXXForRangeStmt => {
                self.range_for(s);
                Ok(())
            }
            K::CXXExpansionStmt => self.expansion(s),
            K::CXXCatchStmt => {
                self.defer(&[
                    Work::OptLocal(self.ast.stmts.catch_var(s)),
                    Work::Stmt(self.ast.stmts.catch_block(s)),
                ]);
                Ok(())
            }
            K::CoroutineBodyStmt => {
                self.coroutine_body(s);
                Ok(())
            }
            K::GCCAsmStmt => self.asm(s, &n),
            K::ContractAssertStmt => self.contract_assert(s, &n),
        }
    }

    /// Every header word by its role.
    fn stmt_words(&mut self, n: &StmtNode) -> Written {
        let roles = stmt_roles(n.kind());
        let words = Words { flags: 0, aux: n.aux(), a: n.a(), b: n.b() };
        self.words(words, &[(&roles.aux, u32::from(n.aux())), (&roles.a, n.a()), (&roles.b, n.b())])
    }

    fn compound(&mut self, s: StmtId) -> Written {
        if self.ast.stmts.compound_fp(s) != FpOverride::NONE {
            return Err(fact("floating-point pragma"));
        }
        self.stmts(self.ast.stmts.compound_body(s));
        Ok(())
    }

    fn decl_stmt(&mut self, s: StmtId) {
        let decls = super::local::declarations(self.ast, s);
        self.count(decls.len());
        self.defer(&decls);
    }

    fn if_stmt(&mut self, s: StmtId, n: &StmtNode) {
        let IfData { init, cond_var, cond, then, els } = *self.ast.stmts.if_data(s);
        self.out.byte(n.aux() as u8);
        let mut items = vec![Work::OptStmt(init), Work::OptLocal(cond_var), Work::OptExpr(cond)];
        // Written either way. What only a branch that is never emitted
        // names is not live by it.
        let taken = if cond_var.is_none() { self.taken_branch(s, cond) } else { None };
        for (branch, when) in [(then, true), (els, false)] {
            if taken.is_none_or(|t| t == when) {
                items.push(Work::OptStmt(branch));
            } else {
                items.extend([Work::Discarded, Work::OptStmt(branch), Work::Emitted]);
            }
        }
        self.defer(&items);
    }

    fn switch_stmt(&mut self, s: StmtId) {
        // Derived: the `case` statements, which are written inside `body`.
        let SwitchData { init, cond_var, cond, body, cases: _ } = *self.ast.stmts.switch_data(s);
        self.defer(&[
            Work::OptStmt(init),
            Work::OptLocal(cond_var),
            Work::Expr(cond),
            Work::Stmt(body),
        ]);
    }

    fn case_stmt(&mut self, s: StmtId) {
        let CaseData { lhs, rhs, sub } = *self.ast.stmts.case_data(s);
        self.defer(&[Work::Expr(lhs), Work::OptExpr(rhs), Work::Stmt(sub)]);
    }

    fn loop_stmt(&mut self, s: StmtId) {
        let LoopData { init, cond_var, cond, inc, body } = *self.ast.stmts.loop_data(s);
        self.defer(&[
            Work::OptStmt(init),
            Work::OptLocal(cond_var),
            Work::OptExpr(cond),
            Work::OptExpr(inc),
            Work::OptStmt(body),
        ]);
    }

    fn range_for(&mut self, s: StmtId) {
        // Location: the colon.
        let RangeForData { init, range, begin, end, cond, inc, loop_var, body, colon: _ } =
            *self.ast.stmts.range_for_data(s);
        self.defer(&[
            Work::OptStmt(init),
            Work::Local(range),
            Work::OptLocal(begin),
            Work::OptLocal(end),
            Work::OptExpr(cond),
            Work::OptExpr(inc),
            Work::Local(loop_var),
            Work::Stmt(body),
        ]);
    }

    /// `template for`: what it expanded to. An expansion that did not run
    /// is dependent and has no place outside a pattern.
    fn expansion(&mut self, s: StmtId) -> Written {
        if !self.ast.stmts.expansion_expanded(s) {
            return Err(UnknownReason::ErrorNode);
        }
        // The pattern the copies were made from: the loop declaration, the
        // operands, the body and the count. Location: the colon.
        let ExpansionData {
            init,
            decl: _,
            exprs: _,
            range_init: _,
            body: _,
            prelude,
            expansions,
            count: _,
            count_form: _,
            colon: _,
        } = *self.ast.stmts.expansion_data(s);
        let (before, copies) = (self.ast.lists.len(prelude), self.ast.lists.len(expansions));
        self.count(before);
        self.count(copies);
        let mut parts = vec![Work::OptStmt(init)];
        parts.extend(self.ast.lists.iter::<StmtId>(prelude).map(Work::Stmt));
        parts.extend(self.ast.lists.iter::<StmtId>(expansions).map(Work::Stmt));
        self.defer(&parts);
        Ok(())
    }

    fn coroutine_body(&mut self, s: StmtId) {
        let ast = self.ast;
        let CoroutineBodyData {
            body,
            promise,
            promise_stmt,
            init_suspend,
            final_suspend,
            on_exception,
            on_fallthrough,
            allocate,
            deallocate,
            return_value,
            result_decl,
            return_stmt,
            return_on_alloc_failure,
            param_moves,
        } = *ast.stmts.coroutine_body(s);
        self.count(ast.lists.len(param_moves));
        let mut parts: Vec<Work> = ast.lists.iter::<StmtId>(param_moves).map(Work::Stmt).collect();
        parts.extend([
            Work::Stmt(promise_stmt),
            Work::Ref(promise),
            Work::Expr(allocate),
            Work::Expr(deallocate),
            Work::Expr(return_value),
            Work::OptLocal(result_decl),
            Work::OptStmt(return_stmt),
            Work::OptStmt(return_on_alloc_failure),
            Work::Expr(init_suspend),
            Work::Stmt(body),
            Work::OptStmt(on_exception),
            Work::OptStmt(on_fallthrough),
            Work::Expr(final_suspend),
        ]);
        self.defer(&parts);
    }

    fn asm(&mut self, s: StmtId, n: &StmtNode) -> Written {
        // The assembler can construct a name from fragments.
        self.names.numbering_observable = true;
        let ast = self.ast;
        // Derived: where the operands start in their arena. Locations: the
        // template and the closing parenthesis.
        let AsmData {
            string,
            string_loc: _,
            operands: _,
            num_outputs,
            num_inputs,
            clobbers,
            labels,
            rparen: _,
            srclocs,
        } = *ast.stmts.asm_data(s);
        self.out.u32(u32::from(n.aux()));
        self.masked(Site::Asm, |w| {
            let places = ast.lists.get(srclocs);
            w.count(places.len());
            for &at in places {
                w.out.u32(at);
            }
            Ok(())
        })?;
        self.asm_string(string)?;
        self.out.u32(num_outputs);
        self.out.u32(num_inputs);
        self.count(ast.lists.len(clobbers));
        for text in ast.lists.iter::<StringLitId>(clobbers) {
            self.asm_string(text)?;
        }
        self.count(ast.lists.len(labels));
        for l in ast.lists.iter::<DeclId>(labels) {
            self.decl_ref(l)?;
        }
        let operands = ast.stmts.asm_operands(s);
        self.count(operands.len());
        let mut parts = Vec::with_capacity(operands.len());
        for o in operands {
            // Location: the constraint's.
            let AsmOperand { name, constraint, constraint_loc: _, expr } = *o;
            match name {
                Some(name) => {
                    self.names.check_asm_text(ast.symbols().as_str(name).as_bytes())?;
                    self.symbol(name);
                }
                None => self.none(),
            }
            self.string(constraint);
            parts.push(Work::Expr(expr));
        }
        self.defer(&parts);
        Ok(())
    }

    fn contract_assert(&mut self, s: StmtId, n: &StmtNode) -> Written {
        match self.ast.contract_sites.get(s) {
            Some(site) => {
                let ContractSite { file, function, comment, line, column } = *site;
                self.value(file)?;
                self.value(function)?;
                self.value(comment)?;
                self.masked(Site::ContractPlace, |w| {
                    w.out.u32(line);
                    w.out.u32(column);
                    Ok(())
                })?;
            }
            None => self.none(),
        }
        self.stmt_words(n)
    }
}
