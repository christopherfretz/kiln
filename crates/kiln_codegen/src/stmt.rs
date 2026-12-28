//! Statement emission (spec/codegen.md §4): clang's `CodeGenFunction::EmitStmt`
//! family at `-O0`.

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::stmt::{IfKind, StmtKind};
use kiln_ast::{DeclId, ExprId, StmtId};
use kiln_llvm::{BinOp, Flags, IntPredicate, TypeId as LTy};

use crate::cleanup::{Cleanup, Depth, JumpDest, Kind};
use crate::coverage::pgo::Key;
use crate::fir::{Blk, Op, V};
use crate::func::{Jump, RetKind, SwitchCtx};
use crate::module::{Cg, R, err};

/// A `RunCleanupsScope` / `LexicalScope` in progress.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scope {
    depth: Depth,
    le: usize,
    /// The `CleanupDeactivationScope`'s `OldDeactivateCleanupStackSize`.
    deferred: usize,
    /// The length of `Cleanups::extended_done` at entry.
    extended_done: usize,
    lexical: bool,
    /// The enclosing `CurrentCleanupScopeDepth`.
    old_cur: Depth,
    /// The enclosing `DidCallStackSave` (WP-183).
    old_stack_save: bool,
    /// A `LexicalScope`'s debug block end (WP-814).
    pub(crate) dbg_end: Option<kiln_source::Loc>,
    /// CWG2867: the full-expression of a structured binding's holding
    /// variable: the lifetime-extended temporaries it creates are not
    /// pushed at its end but stay pending, guarded by deferred cleanups,
    /// until the declaration's full-expression ends
    /// ([`Cg::redefer_extended`]).
    pub(crate) hold_le: bool,
}

impl Cg<'_> {
    /// Emits a function body (clang `EmitFunctionBody`: a compound body
    /// without a lexical scope of its own).
    pub(crate) fn emit_body(&mut self, body: StmtId) -> R<()> {
        let ast = self.ast;
        match ast.stmts.get(body).kind() {
            StmtKind::CompoundStmt => return self.emit_compound_without_scope(body),
            StmtKind::CoroutineBodyStmt => return self.emit_coroutine_body(body),
            _ => {}
        }
        self.emit_stmt(body)
    }

    fn emit_compound_without_scope(&mut self, s: StmtId) -> R<()> {
        let ast = self.ast;
        let list: Vec<StmtId> = ast.lists.iter(ast.stmts.compound_body(s)).collect();
        let fp = self.enter_fp(s);
        let r = self.emit_stmt_list(&list);
        self.leave_fp(fp);
        r
    }

    // ---- scopes --------------------------------------------------------

    /// Enters a `RunCleanupsScope` (or, with `lexical`, a `LexicalScope`).
    pub(crate) fn begin_scope(&mut self, lexical: bool) -> Scope {
        if lexical {
            self.f.lex_labels.push(Vec::new());
        }
        let depth = self.f.cl.depth();
        let old_cur = std::mem::replace(&mut self.f.cl.cur_scope, depth);
        let old_stack_save = std::mem::replace(&mut self.f.did_stack_save, false);
        Scope {
            depth,
            le: self.f.cl.lifetime_extended.len(),
            deferred: self.f.cl.deferred.len(),
            extended_done: self.f.cl.extended_done.len(),
            lexical,
            old_cur,
            old_stack_save,
            dbg_end: None,
            hold_le: false,
        }
    }

    /// `RunCleanupsScope::requiresCleanups`.
    pub(crate) fn requires_cleanups(&self, s: &Scope) -> bool {
        self.f.cl.depth() != s.depth
    }

    /// `ForceCleanup` (and the scope's destructor): deactivates the
    /// deferred cleanups (`CleanupDeactivationScope::ForceDeactivate`),
    /// pops the cleanups pushed since `s` began, then pushes the
    /// lifetime-extended ones; a lexical scope rescopes its labels.
    pub(crate) fn end_scope(&mut self, s: Scope) {
        self.end_scope_reload(s, &mut []);
    }

    /// [`Cg::end_scope`] of a full-expression (or an element's
    /// initialization) that has just completed `obj` (destroyed by that
    /// cleanup): while the scope's temporaries are destroyed, a
    /// destructor that throws first destroys `obj` and the
    /// lifetime-extended temporaries of the scope ([except.ctor]/2,
    /// [`crate::cleanup::Guard`]). Nothing changes unless one of those
    /// destructors may throw.
    pub(crate) fn end_scope_guarded(&mut self, s: Scope, obj: Option<Cleanup>) {
        self.end_scope_with(s, &mut [], obj);
    }

    /// Takes the pending [`crate::cleanup::Guard`] object of an
    /// initializer whose top-level full-expression initializes `dest`.
    pub(crate) fn take_pending_guard(&mut self, dest: V) -> Option<Cleanup> {
        match self.f.cl.pending_guard.take() {
            Some((a, c)) if a == dest => Some(c),
            other => {
                self.f.cl.pending_guard = other;
                None
            }
        }
    }

    /// `ForceCleanup(ValuesToReload)`: [`Cg::end_scope`], keeping the
    /// values in `reload` usable at the insertion point when the popped
    /// cleanups are shared with a branch out of the scope (a `co_await`
    /// suspension's destroy path, a statement expression's jump).
    pub(crate) fn end_scope_reload(&mut self, s: Scope, reload: &mut [&mut V]) {
        self.end_scope_with(s, reload, None);
    }

    /// The body of [`Cg::end_scope_reload`] and
    /// [`Cg::end_scope_guarded`].
    fn end_scope_with(&mut self, s: Scope, reload: &mut [&mut V], obj: Option<Cleanup>) {
        let base = s.depth;
        // ~LexicalScope: the block ends, then the cleanups run at its end.
        let dbg = s.dbg_end.and_then(|end| {
            self.dbg_block_end(true, end);
            self.dbg_apply(end)
        });
        let labels = if s.lexical { self.f.lex_labels.pop() } else { None };
        self.deactivate_deferred(s.deferred);
        // The lifetime-extended temporaries and `obj` are complete: guard
        // them while the scope's other cleanups run.
        let mut objs: Vec<Cleanup> = self.f.cl.extended_done.drain(s.extended_done..).collect();
        objs.extend(obj);
        let guarded = !objs.is_empty() && self.opts.exceptions && self.scope_may_throw(base);
        if guarded {
            for obj in objs {
                let g = crate::cleanup::Guard { base, top: usize::MAX, obj, flag: None };
                self.f.cl.guards.push(g);
            }
        }
        if s.hold_le {
            self.pop_cleanup_blocks_reload(s.depth, reload);
            self.redefer_extended(s.le);
        } else {
            self.pop_cleanup_blocks_le_reload(s.depth, s.le, reload);
        }
        if guarded {
            self.f.cl.guards.retain(|g| g.base < base);
        }
        self.dbg_restore(dbg);
        self.f.cl.cur_scope = s.old_cur;
        self.f.did_stack_save = s.old_stack_save;
        if let Some(labels) = labels
            && !labels.is_empty()
        {
            // rescopeLabels.
            let innermost = self.f.cl.innermost_normal();
            for l in &labels {
                if let Some(j) = self.f.labels.get_mut(l) {
                    j.depth = Some(innermost);
                }
            }
            if innermost != 0
                && let Some(parent) = self.f.lex_labels.last_mut()
            {
                parent.extend(labels);
            }
        }
    }

    /// `getJumpDestInCurrentScope` for an existing block.
    fn jump_dest_at(&mut self, blk: Blk) -> JumpDest {
        let index = self.f.cl.next_index;
        self.f.cl.next_index += 1;
        JumpDest { blk, depth: Some(self.f.cl.depth()), index }
    }

    /// `getJumpDestForLabel`.
    pub(crate) fn label_dest(&mut self, d: DeclId) -> JumpDest {
        if let Some(&j) = self.f.labels.get(&d) {
            return j;
        }
        let blk = self.f.fir.create_block();
        let index = self.f.cl.next_index;
        self.f.cl.next_index += 1;
        let j = JumpDest { blk, depth: None, index };
        self.f.labels.insert(d, j);
        j
    }

    /// clang `GetAddrOfLabel`: `blockaddress` of label `d`'s block, which
    /// joins the destinations of the function's indirect `goto` block
    /// (made here if it is the first; once per use, so a label taken
    /// twice is listed twice, as clang's `addDestination` does).
    pub(crate) fn addr_of_label(
        &mut self,
        d: DeclId,
        at: Option<kiln_source::Loc>,
    ) -> R<kiln_llvm::Value> {
        let ast = self.ast;
        let here = self.f.decl.map(|f| ast.first(f));
        let owner = kiln_abi::mangle::enclosing_function(ast, d).map(|f| ast.first(f));
        let (Some(f), true) = (self.f.func, here.is_some() && here == owner) else {
            return err(at, "address of a label of another function in a constant");
        };
        self.label_addrs += 1;
        let g = self.f.fir.indirect_goto();
        let j = self.label_dest(d);
        self.f.fir.add_indirect_dest(g.br, j.blk);
        let bb = self.f.fir.block_id(&mut self.m, f, j.blk);
        Ok(self.m.const_blockaddress(f, bb))
    }

    /// clang `EmitIndirectGotoStmt`: a constant target (`goto *&&l;`) is a
    /// `goto l;`; otherwise the target joins the indirect `goto` block's
    /// `phi` and control branches there, running no cleanups (the jump
    /// checks reject leaving a scope that has any).
    fn emit_indirect_goto(&mut self, s: StmtId) -> R<()> {
        let ast = self.ast;
        if let Some(l) = ast.indirect_goto_constant_target(s) {
            let j = self.label_dest(l);
            self.branch_through_cleanup(j);
            return Ok(());
        }
        let v = self.emit_scalar(ast.stmts.indirect_goto_target(s))?;
        let g = self.f.fir.indirect_goto();
        if let Some(cur) = self.f.fir.cur() {
            self.f.fir.add_incoming(g.phi, v, cur);
        }
        self.emit_branch(g.blk);
        Ok(())
    }

    /// `FinishFunction`: the indirect `goto` block, if any, goes after the
    /// return block; with no computed `goto` its empty `phi` becomes
    /// `poison` (clang 19: `undef`). A label whose address was taken keeps its block.
    pub(crate) fn finish_indirect_goto(&mut self) -> R<()> {
        let Some(g) = self.f.fir.indirect_goto_made() else { return Ok(()) };
        self.emit_block(g.blk, false);
        self.f.fir.set_cur(None);
        if let Op::Phi { inc, .. } = self.f.fir.op(g.phi)
            && inc.is_empty()
        {
            let p = if self.opts.clang_compat >= 22 {
                self.m.const_poison(LTy::PTR)
            } else {
                self.m.const_undef(LTy::PTR)
            };
            self.f.fir.replace_all_uses(V::I(g.phi), V::C(p));
            self.f.fir.erase(g.phi);
        }
        if let Op::IndirectBr { dests, .. } = self.f.fir.op(g.br)
            && dests.iter().any(|&d| !self.f.fir.is_placed(d))
        {
            return err(None, "address of a label whose block was never emitted");
        }
        Ok(())
    }

    /// clang `EmitLabel`.
    /// clang `EmitLabel` of label `d` defined by the statement at `at`.
    pub(crate) fn emit_label(&mut self, d: DeclId, at: kiln_source::Loc) {
        let blk = match self.f.labels.get(&d).copied() {
            None => {
                let b = self.f.fir.create_block();
                let j = self.jump_dest_at(b);
                self.f.labels.insert(d, j);
                b
            }
            Some(j) => {
                let depth: Depth = self.f.cl.depth();
                if let Some(x) = self.f.labels.get_mut(&d) {
                    x.depth = Some(depth);
                }
                self.resolve_branch_fixups(j.blk);
                j.blk
            }
        };
        if self.f.cl.has_normal_cleanups()
            && let Some(l) = self.f.lex_labels.last_mut()
        {
            l.push(d);
        }
        self.emit_block(blk, false);
        if self.dbg_on() {
            self.di_label(d, at);
        }
    }

    fn stmt_children(&self, s: StmtId) -> Vec<StmtId> {
        let st = &self.ast.stmts;
        let n = *st.get(s);
        match n.kind() {
            StmtKind::CompoundStmt => self.ast.lists.iter(st.compound_body(s)).collect(),
            StmtKind::IfStmt => {
                let d = *st.if_data(s);
                d.init.into_iter().chain(d.then).chain(d.els).collect()
            }
            StmtKind::SwitchStmt => {
                let d = *st.switch_data(s);
                d.init.into_iter().chain(Some(d.body)).collect()
            }
            StmtKind::CaseStmt => vec![st.case_data(s).sub],
            StmtKind::DefaultStmt => vec![st.default_sub(s)],
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let d = *st.loop_data(s);
                d.init.into_iter().chain(d.body).collect()
            }
            StmtKind::CXXForRangeStmt => {
                let d = *st.range_for_data(s);
                d.init.into_iter().chain(Some(d.body)).collect()
            }
            StmtKind::CXXExpansionStmt if st.expansion_expanded(s) => {
                let d = *st.expansion_data(s);
                let l = &self.ast.lists;
                d.init.into_iter().chain(l.iter(d.prelude)).chain(l.iter(d.expansions)).collect()
            }
            StmtKind::LabelStmt | StmtKind::AttributedStmt => vec![StmtId::new(n.b())],
            _ => Vec::new(),
        }
    }

    /// The expressions `s` evaluates itself (not those of its
    /// [`Cg::stmt_children`]).
    fn stmt_exprs(&self, s: StmtId) -> Vec<ExprId> {
        let st = &self.ast.stmts;
        let init = |v: DeclId| self.ast.decls.var(v).and_then(|v| v.init);
        match st.get(s).kind() {
            StmtKind::ExprStmt => vec![st.expr_stmt_expr(s)],
            StmtKind::ReturnStmt => st.return_value(s).into_iter().collect(),
            StmtKind::IndirectGotoStmt => vec![st.indirect_goto_target(s)],
            StmtKind::DeclStmt => self
                .ast
                .lists
                .iter::<DeclId>(st.decl_stmt_decls(s))
                .flat_map(|d| self.declared_bounds(d).into_iter().chain(init(d)))
                .collect(),
            StmtKind::IfStmt => {
                let d = st.if_data(s);
                d.cond_var.and_then(init).into_iter().chain(d.cond).collect()
            }
            StmtKind::SwitchStmt => {
                let d = st.switch_data(s);
                d.cond_var.and_then(init).into_iter().chain(Some(d.cond)).collect()
            }
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let d = st.loop_data(s);
                d.cond_var.and_then(init).into_iter().chain(d.cond).chain(d.inc).collect()
            }
            StmtKind::GCCAsmStmt => st.asm_operands(s).iter().map(|o| o.expr).collect(),
            _ => Vec::new(),
        }
    }

    /// The variable length array bounds in the type of the variable or
    /// typedef `d`, as clang's `StmtIterator` visits them: of an array
    /// written there, not through a pointer and not behind a type's name.
    fn declared_bounds(&self, d: DeclId) -> Vec<ExprId> {
        let decls = &self.ast.decls;
        let mut ty = match decls.get(d).kind() {
            DeclKind::Var => decls.get(d).ty(),
            DeclKind::Typedef | DeclKind::TypeAlias => decls.typedef(d).map(|t| t.underlying),
            _ => None,
        };
        let mut bounds = Vec::new();
        while let Some(q) = ty {
            use kiln_ast::types::TypeView as V;
            ty = match self.ast.types.view(q.ty()) {
                V::VariableArray { elem, size } => {
                    bounds.push(size);
                    Some(elem)
                }
                V::ConstantArray(a) => Some(a.elem),
                V::IncompleteArray(elem) => Some(elem),
                _ => None,
            };
        }
        bounds
    }

    /// Whether `d` defines a variable whose destructor runs. That of a
    /// variable length array always does: how many elements it has is not
    /// known where constant destruction is decided.
    fn declares_destroyed_object(&self, d: DeclId) -> bool {
        if self.ast.decls.var(d).is_none() || !self.ast.is_var_definition(d) {
            return false;
        }
        let Some(q) = self.ast.decls.get(d).ty() else { return false };
        let class =
            if self.ast.types.qflags(q).contains(kiln_ast::types::TypeFlags::VARIABLY_MODIFIED) {
                self.destructed_class(q)
            } else {
                self.var_destructed_class(d, q)
            };
        class.is_some()
    }

    /// Whether the operand of `__builtin_constant_p` may have side effects:
    /// unlike [`Emit::may_have_side_effects`](kiln_abi::emission::Emit::may_have_side_effects),
    /// a statement expression has those
    /// of the expressions in its body (clang `SideEffectFinder`), so the
    /// optimizer still answers for one that only computes, and a call to a
    /// `const` or `pure` function has those of its arguments only. A
    /// statement whose parts are not looked at here counts as an effect.
    pub(crate) fn operand_may_have_side_effects(&self, e: ExprId) -> bool {
        let std_builtin = |d| self.is_std_builtin(d);
        let effects = |x, stmts: &mut Vec<StmtId>| {
            let known = &mut self.const_or_pure.borrow_mut();
            self.em().may_have_side_effects_outside_bodies(x, stmts, known, self.sm, &std_builtin)
        };
        let mut stmts = Vec::new();
        if effects(e, &mut stmts) {
            return true;
        }
        while let Some(s) = stmts.pop() {
            if matches!(
                self.ast.stmts.get(s).kind(),
                StmtKind::CXXForRangeStmt
                    | StmtKind::CXXExpansionStmt
                    | StmtKind::CoroutineBodyStmt
                    | StmtKind::CoreturnStmt
                    | StmtKind::ContractAssertStmt
            ) || self.stmt_exprs(s).into_iter().any(|x| effects(x, &mut stmts))
            {
                return true;
            }
            // A variable's destructor is not in its initializer.
            if self.ast.stmts.get(s).kind() == StmtKind::DeclStmt
                && self
                    .ast
                    .lists
                    .iter::<DeclId>(self.ast.stmts.decl_stmt_decls(s))
                    .any(|d| self.declares_destroyed_object(d))
            {
                return true;
            }
            stmts.extend(self.stmt_children(s));
            match self.ast.stmts.get(s).kind() {
                StmtKind::CXXTryStmt => {
                    stmts.push(self.ast.stmts.try_block(s));
                    stmts.extend(self.ast.lists.iter::<StmtId>(self.ast.stmts.try_handlers(s)));
                }
                StmtKind::CXXCatchStmt => stmts.push(self.ast.stmts.catch_block(s)),
                _ => {}
            }
        }
        false
    }

    /// clang `ContainsLabel` (with `IgnoreCaseStmts` = false).
    fn contains_label(&self, s: StmtId) -> bool {
        let k = self.ast.stmts.get(s).kind();
        if matches!(k, StmtKind::LabelStmt | StmtKind::CaseStmt | StmtKind::DefaultStmt) {
            return true;
        }
        if k == StmtKind::SwitchStmt {
            // Case labels inside a nested switch belong to it.
            return self.stmt_children(s).into_iter().any(|c| self.contains_label_no_case(c));
        }
        self.stmt_children(s).into_iter().any(|c| self.contains_label(c))
    }

    fn contains_label_no_case(&self, s: StmtId) -> bool {
        let k = self.ast.stmts.get(s).kind();
        if k == StmtKind::LabelStmt {
            return true;
        }
        self.stmt_children(s).into_iter().any(|c| self.contains_label_no_case(c))
    }

    /// clang `EmitStmt`.
    pub(crate) fn emit_stmt(&mut self, s: StmtId) -> R<()> {
        let ast = self.ast;
        let n = *ast.stmts.get(s);
        let simple = matches!(
            n.kind(),
            StmtKind::NullStmt
                | StmtKind::CompoundStmt
                | StmtKind::DeclStmt
                | StmtKind::LabelStmt
                | StmtKind::AttributedStmt
                | StmtKind::GotoStmt
                | StmtKind::BreakStmt
                | StmtKind::ContinueStmt
                | StmtKind::CaseStmt
                | StmtKind::DefaultStmt
        );
        if !simple && self.f.fir.cur().is_none() {
            if !self.contains_label(s) {
                return Ok(());
            }
            self.ensure_insert_point();
        }
        if !simple
            || matches!(
                n.kind(),
                StmtKind::DeclStmt
                    | StmtKind::BreakStmt
                    | StmtKind::ContinueStmt
                    | StmtKind::GotoStmt
            ) && self.f.fir.cur().is_some()
        {
            self.dbg_stmt(s);
        }
        match n.kind() {
            StmtKind::NullStmt => Ok(()),
            StmtKind::CompoundStmt => {
                let sc = self.begin_lexical(n.loc(), ast.stmts.rbrace(s));
                self.emit_compound_without_scope(s)?;
                self.end_scope(sc);
                Ok(())
            }
            StmtKind::DeclStmt => {
                for d in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)).collect::<Vec<_>>()
                {
                    match ast.decls.get(d).kind() {
                        DeclKind::Var => self.emit_var_decl(d)?,
                        // clang `EmitDecl`: a typedef of a variably
                        // modified type evaluates its bounds.
                        DeclKind::Typedef | DeclKind::TypeAlias => {
                            if let Some(t) = ast.decls.typedef(d) {
                                self.emit_vla_bounds(t.underlying)?;
                            }
                        }
                        // clang `EmitDecl` -> `CGDebugInfo` (WP-1365).
                        DeclKind::UsingDirective | DeclKind::Using | DeclKind::NamespaceAlias => {
                            if self.di.is_some() {
                                self.di_using_local(d);
                            }
                        }
                        _ => {}
                    }
                }
                Ok(())
            }
            StmtKind::ExprStmt => {
                let incoming = self.f.fir.cur();
                self.emit_ignored(ast.stmts.expr_stmt_expr(s))?;
                // A noreturn call (`__builtin_unreachable()`) leaves the
                // insertion point in a fresh block nothing branches to:
                // drop it, so what follows is unreachable and skipped.
                if let Some(out) = self.f.fir.cur()
                    && Some(out) != incoming
                    && self.f.fir.block_uses(out) == 0
                    && out != self.f.fir.entry()
                {
                    self.f.fir.erase_block(out);
                }
                Ok(())
            }
            StmtKind::AttributedStmt => {
                self.emit_assumptions(s)?;
                let sub = StmtId::new(n.b());
                self.f.loop_hints = Some((sub, s));
                // clang `EmitAttributedStmt`: `SaveAndRestore` of the
                // statement's own `nomerge` / `noinline` / `always_inline`,
                // and the returned call of a `musttail` return
                // (`MustTailCall`).
                let calls = self.stmt_calls_of(s);
                let saved_calls = std::mem::replace(&mut self.f.stmt_calls, calls);
                let mt = self.musttail_call(s, sub);
                let mt = mt.or(self.f.musttail);
                let saved = std::mem::replace(&mut self.f.musttail, mt);
                let r = self.emit_stmt(sub);
                self.f.musttail = saved;
                self.f.stmt_calls = saved_calls;
                r
            }
            StmtKind::LabelStmt => {
                self.emit_label(DeclId::new(n.a()), n.loc());
                self.prof_inc(Key::Stmt(s));
                self.emit_stmt(StmtId::new(n.b()))
            }
            StmtKind::GotoStmt => {
                let j = self.label_dest(DeclId::new(n.a()));
                self.branch_through_cleanup(j);
                Ok(())
            }
            StmtKind::IndirectGotoStmt => self.emit_indirect_goto(s),
            StmtKind::BreakStmt => {
                let j = self.f.jumps.last().expect("Sema: break in a loop or switch").brk;
                self.branch_through_cleanup(j);
                Ok(())
            }
            StmtKind::ContinueStmt => {
                let c = self.f.jumps.last().and_then(|j| j.cont).expect("Sema: continue in a loop");
                self.branch_through_cleanup(c);
                Ok(())
            }
            StmtKind::ReturnStmt => self.emit_return(s),
            StmtKind::IfStmt => self.emit_if(s),
            StmtKind::WhileStmt => self.emit_while(s),
            StmtKind::DoStmt => self.emit_do(s),
            StmtKind::ForStmt => self.emit_for(s),
            StmtKind::CXXForRangeStmt => self.emit_range_for(s),
            StmtKind::CXXExpansionStmt => self.emit_expansion(s),
            StmtKind::SwitchStmt => self.emit_switch(s),
            StmtKind::CaseStmt => self.emit_case(s),
            StmtKind::DefaultStmt => {
                let sw = self.f.sw.expect("Sema: default in a switch");
                self.emit_block_with_fallthrough(sw.default, Key::Stmt(s));
                self.emit_stmt(ast.stmts.default_sub(s))
            }
            StmtKind::CXXTryStmt => self.emit_try_stmt(s),
            StmtKind::GCCAsmStmt => self.emit_asm(s),
            StmtKind::CoreturnStmt => self.emit_coreturn(s),
            StmtKind::CoroutineBodyStmt => self.emit_coroutine_body(s),
            // [stmt.contract.assert] (spec/contracts.md §6.3).
            StmtKind::ContractAssertStmt => self.emit_contract_check(s),
            // A handler is only a `CXXTryStmt`'s, emitted by
            // `exit_try_stmt` (its compound statement), never alone.
            StmtKind::CXXCatchStmt => unreachable!("a handler outside its try-block (WP-1739)"),
        }
    }

    /// The call returned by `sub` when the `AttributedStmt` `s` carries
    /// `[[clang::musttail]]`: through parentheses and the implicit nodes
    /// sema's `check_musttail` looks through.
    fn musttail_call(&self, s: StmtId, sub: StmtId) -> Option<ExprId> {
        let ast = self.ast;
        let has = ast
            .lists
            .iter::<kiln_ast::AttrId>(ast.stmts.stmt_attrs(s))
            .any(|a| ast.attrs.get(a).kind == kiln_ast::attr::AttrKind::MUSTTAIL);
        if !has || ast.stmts.get(sub).kind() != StmtKind::ReturnStmt {
            return None;
        }
        let mut e = ast.stmts.return_value(sub)?;
        for _ in 0..64 {
            match ast.exprs.get(e).kind() {
                ExprKind::ParenExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr => e = self.sub(e),
                // The elided copy of the result before C++17.
                ExprKind::CXXConstructExpr if self.opts.elide_constructors => {
                    match ast.elidable_copy_source(e) {
                        Some(x) => e = x,
                        None => break,
                    }
                }
                _ => break,
            }
        }
        Some(e)
    }

    fn emit_return(&mut self, s: StmtId) -> R<()> {
        let ast = self.ast;
        self.ub_ret_nonnull_stmt(s)?;
        let sc = self.begin_scope(false);
        let mut rv = ast.stmts.return_value(s);
        if let Some(e) = rv
            && ast.exprs.get(e).kind() == ExprKind::ExprWithCleanups
        {
            rv = Some(self.sub(e));
        }
        self.dbg_count_return(rv);
        // clang `EmitReturnStmt`: in a `swiftasynccall` function, a
        // returned call of a `swiftasynccall` callee is the musttail call.
        let swift_tail = rv.filter(|&e| self.is_swift_async_tail(e));
        let saved_tail = match swift_tail {
            Some(e) => self.f.musttail.replace(e),
            None => self.f.musttail,
        };
        let r = self.emit_return_value(s, rv);
        self.f.musttail = saved_tail;
        r?;
        self.end_scope(sc);
        let rd = self.f.ret_dest.expect("set by the prologue");
        self.branch_through_cleanup(rd);
        Ok(())
    }

    /// clang `isSwiftAsyncCallee` of a returned `e` in a `swiftasynccall`
    /// function: `e` is a call whose callee's function type (through a
    /// pointer, reference or member pointer) is `swiftasynccall`.
    fn is_swift_async_tail(&self, e: ExprId) -> bool {
        use kiln_ast::types::CallConv;
        let ast = self.ast;
        if self.f.sig.as_ref().is_none_or(|g| g.cc != CallConv::SwiftAsync) {
            return false;
        }
        if !matches!(
            ast.exprs.get(e).kind(),
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr
        ) {
            return false;
        }
        let callee = ast.exprs.callee(e);
        // A member-pointer call's callee is of the bound member function
        // type, which is no function type (and `getMethodDecl` is null).
        let mut c = callee;
        while ast.exprs.get(c).kind() == ExprKind::ParenExpr {
            c = ast.exprs.operand(c);
        }
        if ast.exprs.get(c).kind() == ExprKind::BinaryOperator {
            return false;
        }
        // A member call: the method's type (clang `getMethodDecl`).
        let ct = if ast.exprs.get(c).kind() == ExprKind::MemberExpr {
            ast.decls.get(ast.exprs.decl(c)).ty().unwrap_or_else(|| ast.exprs.get(callee).ty())
        } else {
            ast.exprs.get(callee).ty()
        };
        let ft = match ast.types.canonical_view(ct) {
            kiln_ast::types::TypeView::Pointer(p)
            | kiln_ast::types::TypeView::LValueRef(p)
            | kiln_ast::types::TypeView::RValueRef(p)
            | kiln_ast::types::TypeView::MemberPointer { pointee: p, .. } => p,
            _ => ct,
        };
        ast.types.proto(ft).is_some_and(|p| p.info().cc() == CallConv::SwiftAsync)
    }

    /// The value part of [`Self::emit_return`].
    fn emit_return_value(&mut self, s: StmtId, rv: Option<ExprId>) -> R<()> {
        let ast = self.ast;
        let nrvo = ast.stmts.return_nrvo(s).filter(|&v| {
            self.opts.elide_constructors && ast.decls.var(v).is_some_and(|x| x.spec.is_nrvo())
        });
        if let Some(v) = nrvo {
            if let Some(&flag) = self.f.nrvo_flags.get(&v) {
                let t = V::C(self.m.const_bool(true));
                self.store(t, flag, 1, false);
            }
            if let Some(q) = ast.decls.get(v).ty() {
                self.guard_return_value(q);
            }
        } else if let Some(e) = rv {
            self.store_return_value(e)?;
            self.guard_return_value(ast.exprs.get(e).ty());
        }
        Ok(())
    }

    /// CWG2176 ([except.ctor]/2): once a return statement has
    /// initialized the returned object (of type `q`, a class; or named it,
    /// for a named return value), a destructor of a temporary or a local
    /// that throws before the function returns destroys it first. A
    /// function-wide flagged [`crate::cleanup::Guard`], set here; only
    /// when a cleanup still to run may throw.
    fn guard_return_value(&mut self, q: kiln_ast::QualType) {
        if !self.opts.exceptions || self.f.ret_kind != RetKind::Sret {
            return;
        }
        let Some(slot) = self.f.ret_slot else { return };
        let Some(obj) = self.destroy_cleanup(slot, q) else { return };
        // A named return value's own EH cleanup already covers the
        // cleanups pushed after it.
        let top = self
            .f
            .cl
            .stack
            .iter()
            .position(|s| {
                matches!(&s.kind, Kind::Cleanup(Cleanup::NrvoDtor { addr, .. }) if *addr == slot.v)
            })
            .map_or(usize::MAX, |i| i + 1);
        let guarded = self.f.cl.stack.iter().enumerate().any(|(i, s)| {
            i + 1 < top
                && s.normal
                && s.active
                && matches!(&s.kind, Kind::Cleanup(c) if self.cleanup_may_throw(c))
        });
        if !guarded {
            return;
        }
        let flag = self.f.fir.alloca(LTy::I1, 1);
        let V::I(i) = flag else { return };
        let f0 = V::C(self.m.const_bool(false));
        self.f.fir.insert_after(
            i,
            Op::Store { val: f0, ptr: flag, mem: crate::func::mem(1, false) },
            LTy::VOID,
        );
        let t = V::C(self.m.const_bool(true));
        self.store(t, flag, 1, false);
        self.f.cl.guards.push(crate::cleanup::Guard { base: 0, top, obj, flag: Some(flag) });
    }

    /// Evaluates the returned expression `e` into the return slot
    /// (clang `EmitReturnStmt` without the branch).
    pub(crate) fn store_return_value(&mut self, e: ExprId) -> R<()> {
        let ast = self.ast;
        let q = ast.exprs.get(e).ty();
        let ret_ref = self.f.sig.as_ref().is_some_and(|g| self.referee(g.ret).is_some());
        if ast.types.is_void(q) || self.f.ret_slot.is_none() {
            self.emit_ignored(e)?;
        } else if ret_ref {
            let p = self.emit_ref_binding(e)?;
            let slot = self.f.ret_slot.expect("is_none() returned above");
            self.store(p, slot.v, slot.align, false);
        } else if self.is_aggregate(q) || self.is_atomic_aggregate(q) {
            let slot = self.f.ret_slot.expect("is_none() returned above");
            self.emit_agg_slot(e, slot, false, false)?;
        } else if self.is_complex(q) {
            let v = self.emit_complex(e)?;
            let slot = self.f.ret_slot.expect("is_none() returned above");
            self.cx_store(v, slot, q);
        } else {
            let v = self.emit_scalar(e)?;
            let slot = self.f.ret_slot.expect("is_none() returned above");
            if self.f.ret_kind == RetKind::Sret {
                self.store_scalar(v, slot, q);
            } else {
                self.store(v, slot.v, slot.align, false);
            }
        }
        Ok(())
    }

    fn emit_if(&mut self, s: StmtId) -> R<()> {
        let ast = self.ast;
        let d = *ast.stmts.if_data(s);
        let kind = ast.stmts.if_kind(s);
        if matches!(kind, IfKind::Consteval | IfKind::NotConsteval) {
            let live = if kind == IfKind::Consteval { d.els } else { d.then };
            if let Some(l) = live {
                let sc = self.begin_scope(false);
                self.emit_stmt(l)?;
                self.end_scope(sc);
            }
            return Ok(());
        }
        let cond = d.cond.expect("Sema: if has a condition");
        let cond_end = self.di_expr_end(cond);
        let cond_scope = self.begin_lexical(ast.begin_loc(cond), cond_end);
        if let Some(i) = d.init {
            self.emit_stmt(i)?;
        }
        let deferred = match d.cond_var {
            Some(v) => self.emit_cond_var_decl(v)?.then_some(v),
            None => None,
        };
        if let Some(b) = self.fold_bool(cond).filter(|_| deferred.is_none()) {
            let (live, dead) = if b { (d.then, d.els) } else { (d.els, d.then) };
            if kind == IfKind::Constexpr || !dead.is_some_and(|x| self.contains_label(x)) {
                if b {
                    self.prof_inc(Key::Stmt(s));
                }
                if let Some(l) = live {
                    let sc = self.begin_scope(false);
                    self.emit_stmt(l)?;
                    self.end_scope(sc);
                }
                self.end_scope(cond_scope);
                return Ok(());
            }
        }
        let then_b = self.f.fir.create_block();
        let end_b = self.f.fir.create_block();
        let else_b = if d.els.is_some() { self.f.fir.create_block() } else { end_b };
        if let Some(v) = deferred {
            let cv = self.eval_bool(cond)?;
            self.emit_binding_vars(v)?;
            self.cond_br(cv, then_b, else_b);
        } else {
            self.branch_on_bool(cond, then_b, else_b)?;
        }
        self.emit_block(then_b, false);
        self.prof_inc(Key::Stmt(s));
        if let Some(t) = d.then {
            let sc = self.begin_scope(false);
            self.emit_stmt(t)?;
            self.end_scope(sc);
        }
        self.emit_branch(end_b);
        if let Some(e) = d.els {
            let nl = self.dbg_apply_empty();
            self.emit_block(else_b, false);
            self.dbg_restore(nl);
            let sc = self.begin_scope(false);
            self.emit_stmt(e)?;
            self.end_scope(sc);
            let nl = self.dbg_apply_empty();
            self.emit_branch(end_b);
            self.dbg_restore(nl);
        }
        self.emit_block(end_b, true);
        self.end_scope(cond_scope);
        Ok(())
    }

    /// clang `EmitAttributedStmt`: `llvm.assume` of each `[[assume]]`
    /// assumption without possible side effects ([dcl.attr.assume]),
    /// when the point is reachable (even at `-O0`).
    fn emit_assumptions(&mut self, s: StmtId) -> R<()> {
        use kiln_ast::attr::{AttrKind, AttrNode};
        use kiln_ast::ids::RawId;
        let ast = self.ast;
        for a in ast.lists.iter::<kiln_ast::AttrId>(ast.stmts.stmt_attrs(s)) {
            let node = *ast.attrs.get(a);
            if node.kind != AttrKind::ASSUME
                || node.flags & AttrNode::ASSUME_IGNORED != 0
                || self.f.fir.cur().is_none()
            {
                continue;
            }
            let Some(e) = ExprId::from_raw(node.a) else { continue };
            let c = self.emit_scalar(e)?;
            let f = kiln_llvm::intrinsics::assume(&mut self.m);
            self.intrinsic_call(f, vec![c]);
        }
        Ok(())
    }

    fn is_empty_body(&self, body: Option<StmtId>) -> bool {
        match body {
            None => true,
            Some(b) => {
                let n = self.ast.stmts.get(b);
                match n.kind() {
                    StmtKind::NullStmt => true,
                    StmtKind::CompoundStmt => {
                        self.ast.lists.get(self.ast.stmts.compound_body(b)).is_empty()
                    }
                    _ => false,
                }
            }
        }
    }

    /// clang `checkIfLoopMustProgress`: whether the loop gets
    /// `llvm.loop.mustprogress`; a loop with a constant-true condition
    /// and an empty body also takes `mustprogress` off the function.
    /// `-fno-finite-loops`: none does.
    fn loop_must_progress(&mut self, cond: Option<ExprId>, body: Option<StmtId>) -> bool {
        if self.opts.finite_loops == Some(false) {
            return false;
        }
        let cond_true = if let Some(c) = self.opts.c {
            // C ([C11 6.8.5]/6): only a loop whose controlling expression is
            // not a constant expression may be assumed to terminate, from
            // C11. With `-ffinite-loops` the others follow C++'s rule.
            let value = cond.map_or(Some(1), |e| self.fold_int(e));
            if value.is_none() && c >= kiln_lex::CStd::C11 {
                return true;
            }
            if self.opts.finite_loops.is_none() {
                return false;
            }
            value.is_some_and(|v| v != 0)
        } else {
            cond.is_none_or(|c| self.fold_bool(c) == Some(true))
        };
        if cond_true && self.is_empty_body(body) {
            self.f.mustprogress = false;
            return false;
        }
        true
    }

    /// The loop hints for loop statement `s` (the `AttributedStmt` around
    /// it), taken.
    fn take_loop_hints(&mut self, s: StmtId) -> Option<StmtId> {
        self.f.loop_hints.take().filter(|&(l, _)| l == s).map(|(_, a)| a)
    }

    fn emit_while(&mut self, s: StmtId) -> R<()> {
        let hints = self.take_loop_hints(s);
        let ast = self.ast;
        let d = *ast.stmts.loop_data(s);
        let header_b = self.f.fir.create_block();
        let header = self.jump_dest_at(header_b);
        self.emit_block(header_b, false);
        let end = self.jump_dest_here();
        self.f.jumps.push(Jump { brk: end, cont: Some(header) });
        let cond_scope = self.begin_scope(false);
        let deferred = match d.cond_var {
            Some(v) => self.emit_cond_var_decl(v)?.then_some(v),
            None => None,
        };
        let cond = d.cond.expect("Sema: while has a condition");
        let cv = self.eval_bool(cond)?;
        if let Some(v) = deferred {
            self.emit_binding_vars(v)?;
        }
        let const_true = matches!(self.cint(cv), Some((_, 1, _)));
        let mp = self.loop_must_progress(Some(cond), d.body);
        let locs = self.di_loop_locs(s);
        self.push_loop(header_b, hints, mp, locs);
        let body = self.f.fir.create_block();
        if !const_true {
            let exit = if self.requires_cleanups(&cond_scope) {
                self.f.fir.create_block()
            } else {
                end.blk
            };
            self.cond_br(cv, body, exit);
            if exit != end.blk {
                self.emit_block(exit, false);
                self.branch_through_cleanup(end);
            }
        }
        let body_scope = self.begin_scope(false);
        self.emit_block(body, false);
        self.prof_inc(Key::Stmt(s));
        if let Some(b) = d.body {
            self.emit_stmt(b)?;
        }
        self.end_scope(body_scope);
        self.f.jumps.pop();
        self.end_scope(cond_scope);
        self.dbg_stmt(s);
        self.emit_branch(header_b);
        self.pop_loop();
        self.emit_block(end.blk, true);
        if const_true {
            self.simplify_forwarding(header_b);
        }
        Ok(())
    }

    fn emit_do(&mut self, s: StmtId) -> R<()> {
        let hints = self.take_loop_hints(s);
        let ast = self.ast;
        let d = *ast.stmts.loop_data(s);
        let end = self.jump_dest_here();
        let cond_d = self.jump_dest_here();
        self.f.jumps.push(Jump { brk: end, cont: Some(cond_d) });
        let body_b = self.f.fir.create_block();
        self.emit_block_with_fallthrough(body_b, Key::Stmt(s));
        if let Some(b) = d.body {
            let sc = self.begin_scope(false);
            self.emit_stmt(b)?;
            self.end_scope(sc);
        }
        self.emit_block(cond_d.blk, false);
        let cond = d.cond.expect("Sema: do has a condition");
        let cv = self.eval_bool(cond)?;
        self.f.jumps.pop();
        let const_false = matches!(self.cint(cv), Some((_, 0, _)));
        let mp = self.loop_must_progress(Some(cond), d.body);
        let locs = self.di_loop_locs(s);
        self.push_loop(body_b, hints, mp, locs);
        if !const_false {
            self.cond_br(cv, body_b, end.blk);
        }
        self.pop_loop();
        self.emit_block(end.blk, false);
        if const_false {
            self.simplify_forwarding(cond_d.blk);
        }
        Ok(())
    }

    fn emit_for(&mut self, s: StmtId) -> R<()> {
        let hints = self.take_loop_hints(s);
        let ast = self.ast;
        let d = *ast.stmts.loop_data(s);
        let end = self.jump_dest_here();
        let (begin_l, end_l) = (ast.stmts.get(s).loc(), self.di_stmt_end(s));
        let mut for_scope = self.begin_lexical(begin_l, end_l);
        if let Some(i) = d.init {
            self.emit_stmt(i)?;
        }
        let cond_d = self.jump_dest_here();
        let cond_b = cond_d.blk;
        self.emit_block(cond_b, false);
        let mp = self.loop_must_progress(d.cond, d.body);
        let locs = self.di_loop_locs(s);
        self.push_loop(cond_b, hints, mp, locs);
        let mut cond_scope = self.begin_lexical(begin_l, end_l);
        let mut cont = if d.inc.is_none() {
            Some(cond_d)
        } else if d.cond_var.is_none() {
            Some(self.jump_dest_here())
        } else {
            None
        };
        self.f.jumps.push(Jump { brk: end, cont });
        if let Some(c) = d.cond {
            let deferred = match d.cond_var {
                Some(v) => self.emit_cond_var_decl(v)?.then_some(v),
                None => None,
            };
            if d.cond_var.is_some() {
                cont = Some(if d.inc.is_some() { self.jump_dest_here() } else { cond_d });
                self.f.jumps.last_mut().expect("emit_for pushed its jump scope").cont = cont;
            }
            let cv = self.eval_bool(c)?;
            if let Some(v) = deferred {
                self.emit_binding_vars(v)?;
            }
            let exit = if self.requires_cleanups(&for_scope) {
                self.f.fir.create_block()
            } else {
                end.blk
            };
            let body_b = self.f.fir.create_block();
            self.cond_br(cv, body_b, exit);
            if exit != end.blk {
                self.emit_block(exit, false);
                self.branch_through_cleanup(end);
            }
            self.emit_block(body_b, false);
        }
        self.prof_inc(Key::Stmt(s));
        if let Some(b) = d.body {
            let sc = self.begin_scope(false);
            self.emit_stmt(b)?;
            self.end_scope(sc);
        }
        if let Some(inc) = d.inc {
            let c = cont.expect("set when there is an increment");
            self.emit_block(c.blk, false);
            self.dbg_expr_stmt(inc);
            self.emit_ignored(inc)?;
        }
        self.f.jumps.pop();
        // `ForceCleanup` leaves the debug blocks to the scopes' ends.
        let cond_dbg = cond_scope.dbg_end.take();
        self.end_scope(cond_scope);
        self.dbg_stmt(s);
        self.emit_branch(cond_b);
        let for_dbg = for_scope.dbg_end.take();
        self.end_scope(for_scope);
        self.pop_loop();
        self.emit_block(end.blk, true);
        self.dbg_block_end(cond_dbg.is_some(), end_l);
        self.dbg_block_end(for_dbg.is_some(), end_l);
        Ok(())
    }

    /// clang `EmitCXXForRangeStmt`: the implicit variables, then the
    /// loop. clang pushes the loop without `mustprogress`, so it carries
    /// `llvm.loop` metadata only at `-O1` (`unroll.disable`).
    fn emit_range_for(&mut self, s: StmtId) -> R<()> {
        let hints = self.take_loop_hints(s);
        let ast = self.ast;
        let d = *ast.stmts.range_for_data(s);
        let loc = ast.stmts.get(s).loc();
        let (Some(begin), Some(end_var), Some(cond), Some(inc)) = (d.begin, d.end, d.cond, d.inc)
        else {
            return err(Some(loc), "a dependent range-based for statement");
        };
        let end = self.jump_dest_here();
        let end_l = self.di_stmt_end(s);
        let mut for_scope = self.begin_lexical(loc, end_l);
        if let Some(i) = d.init {
            self.emit_stmt(i)?;
        }
        // The implicit `DeclStmt`s' stop points (at the range and the `:`).
        for v in [d.range, begin, end_var] {
            if self.dbg_on() {
                self.dbg_stop_point(ast.decls.get(v).loc());
            }
            self.emit_var_decl(v)?;
        }
        let cond_d = self.jump_dest_here();
        let cond_b = cond_d.blk;
        self.emit_block(cond_b, false);
        let locs = self.di_loop_locs(s);
        self.push_loop(cond_b, hints, false, locs);
        let exit =
            if self.requires_cleanups(&for_scope) { self.f.fir.create_block() } else { end.blk };
        let body_b = self.f.fir.create_block();
        let cv = self.eval_bool(cond)?;
        self.cond_br(cv, body_b, exit);
        if exit != end.blk {
            self.emit_block(exit, false);
            self.branch_through_cleanup(end);
        }
        self.emit_block(body_b, false);
        self.prof_inc(Key::Stmt(s));
        let next = self.jump_dest_here();
        self.f.jumps.push(Jump { brk: end, cont: Some(next) });
        let mut sc = self.begin_scope(false);
        if self.dbg_block_start(loc) {
            sc.dbg_end = Some(end_l);
        }
        self.emit_var_decl(d.loop_var)?;
        self.emit_stmt(d.body)?;
        self.end_scope(sc);
        self.dbg_stmt(s);
        self.emit_block(next.blk, false);
        self.dbg_expr_stmt(inc);
        self.emit_ignored(inc)?;
        self.f.jumps.pop();
        self.emit_branch(cond_b);
        let for_dbg = for_scope.dbg_end.take();
        self.end_scope(for_scope);
        self.pop_loop();
        self.emit_block(end.blk, true);
        self.dbg_block_end(for_dbg.is_some(), end_l);
        Ok(())
    }

    /// An expanded expansion statement ([stmt.expand]/5, P1306R5): the
    /// init-statement and the prelude, then each element's block in
    /// order, with no loop. `break` leaves the statement; `continue`
    /// ends the current element (the next one follows).
    fn emit_expansion(&mut self, s: StmtId) -> R<()> {
        let ast = self.ast;
        let loc = ast.stmts.get(s).loc();
        if !ast.stmts.expansion_expanded(s) {
            return err(Some(loc), "a dependent expansion statement");
        }
        let d = *ast.stmts.expansion_data(s);
        let end = self.jump_dest_here();
        let scope = self.begin_scope(true);
        if let Some(i) = d.init {
            self.emit_stmt(i)?;
        }
        for p in ast.lists.iter::<StmtId>(d.prelude) {
            self.emit_stmt(p)?;
        }
        // Large expansions emit their elements into helpers (WP-793,
        // spec/landed/codegen/WP-793.md).
        let elems: Vec<StmtId> = ast.lists.iter(d.expansions).collect();
        let plan = self.expansion_plan(&elems);
        for (i, &e) in elems.iter().enumerate() {
            if let Some(sc) = plan.as_ref().and_then(|p| p[i].as_ref())
                && self.emit_outlined_element(e, sc, end)?
            {
                continue;
            }
            let next = self.jump_dest_here();
            self.f.jumps.push(Jump { brk: end, cont: Some(next) });
            let r = self.emit_stmt(e);
            self.f.jumps.pop();
            r?;
            self.emit_block(next.blk, true);
        }
        self.end_scope(scope);
        self.emit_block(end.blk, true);
        Ok(())
    }

    fn emit_switch(&mut self, s: StmtId) -> R<()> {
        let ast = self.ast;
        let d = *ast.stmts.switch_data(s);
        let epilog = self.jump_dest_here();
        let cond_scope = self.begin_scope(false);
        if let Some(i) = d.init {
            self.emit_stmt(i)?;
        }
        // [stmt.pre]/4 (P0963): a structured binding declaration's
        // tuple-like bindings are initialized after the condition.
        let deferred = match d.cond_var {
            Some(v) => self.emit_cond_var_decl(v)?.then_some(v),
            None => None,
        };
        let c = self.emit_scalar(d.cond)?;
        if let Some(v) = deferred {
            self.emit_binding_vars(v)?;
        }
        let cond_ty = self.f.fir.ty(&self.m, c);
        let default = self.f.fir.create_block();
        let sw = self.f.fir.push(Op::Switch { c, default, cases: Vec::new() }, LTy::VOID);
        self.f.fir.set_cur(None);
        let outer_cont = self.f.jumps.last().and_then(|j| j.cont);
        self.f.jumps.push(Jump { brk: epilog, cont: outer_cont });
        let inst = crate::fir::Fir::last_inst(sw);
        // clang `EmitSwitchStmt`: the condition itself (no conversion
        // stripped) a call of `__builtin_unpredictable`.
        self.mark_unpredictable(inst, d.cond);
        let ctx = SwitchCtx { inst, cond: c, cond_ty, default, range_head: default };
        let saved = self.f.sw.replace(ctx);
        self.emit_stmt(d.body)?;
        self.f.jumps.pop();
        // `setDefaultDest(CaseRangeBlock)`.
        let head = self.f.sw.expect("emit_switch set f.sw").range_head;
        if head != default {
            self.f.fir.set_successor(inst, default, head);
        }
        if !self.f.fir.is_placed(default) {
            if self.requires_cleanups(&cond_scope) {
                self.emit_block(default, false);
            } else {
                self.f.fir.replace_block_uses(default, epilog.blk);
            }
        }
        self.end_scope(cond_scope);
        self.emit_block(epilog.blk, true);
        self.prof_inc(Key::Stmt(s));
        self.f.sw = saved;
        Ok(())
    }

    fn emit_case(&mut self, s: StmtId) -> R<()> {
        let ast = self.ast;
        let mut s = s;
        let mut b = self.f.fir.create_block();
        self.emit_block_with_fallthrough(b, Key::Stmt(s));
        let mut first = true;
        loop {
            let cd = *ast.stmts.case_data(s);
            // clang `EmitCaseStmtRange`: a range always starts its own
            // block, also at the end of a run of plain cases.
            if let Some(rhs) = cd.rhs {
                if !first {
                    b = self.f.fir.create_block();
                    self.emit_block_with_fallthrough(b, Key::Stmt(s));
                }
                return self.emit_case_range(b, cd.lhs, rhs, cd.sub);
            }
            let sw = self.f.sw.expect("Sema: case in a switch");
            // clang `EmitCaseStmt`: with InstrProf counters, each of a
            // run of cases takes its own block.
            if !first && self.instr_regions() {
                b = self.f.fir.create_block();
                self.emit_block_with_fallthrough(b, Key::Stmt(s));
            }
            first = false;
            let k = if let Some(v) = self.fold_int(cd.lhs) {
                V::C(self.m.const_int(sw.cond_ty, v))
            } else {
                // A wide `_BitInt` value: its constant (WP-465).
                let c = self.folds.get(cd.lhs).expect("Sema folded the case value");
                let q = ast.exprs.get(cd.lhs).ty();
                V::C(self.const_scalar_value(c, q)?)
            };
            self.f.fir.add_switch_case(sw.inst, k, b);
            if ast.stmts.get(cd.sub).kind() == StmtKind::CaseStmt
                && ast.stmts.case_data(cd.sub).rhs.is_none()
            {
                s = cd.sub;
                continue;
            }
            return self.emit_stmt(cd.sub);
        }
    }

    /// clang `EmitCaseStmtRange`: the block `dest` of `case lo ... hi:
    /// sub` (already started by [`Self::emit_case`]) and its
    /// sub-statement, then a switch case per value when the range has
    /// fewer than 64 more, else an unsigned range test chained before the
    /// default.
    fn emit_case_range(&mut self, dest: Blk, lo: ExprId, hi: ExprId, sub: StmtId) -> R<()> {
        self.emit_stmt(sub)?;
        let mut sw = self.f.sw.expect("Sema: case in a switch");
        let lo = self.fold_int(lo).expect("Sema folded the case value");
        let hi = self.fold_int(hi).expect("Sema folded the case value");
        if hi < lo {
            return Ok(());
        }
        let range = hi - lo;
        if range < 64 {
            for v in lo..=hi {
                let k = V::C(self.m.const_int(sw.cond_ty, v));
                self.f.fir.add_switch_case(sw.inst, k, dest);
            }
            return Ok(());
        }
        let restore = self.f.fir.cur();
        let false_dest = sw.range_head;
        let b = self.f.fir.create_block();
        sw.range_head = b;
        self.f.sw = Some(sw);
        self.f.fir.place_at_end(b);
        self.f.fir.set_cur(Some(b));
        let lv = V::C(self.m.const_int(sw.cond_ty, lo));
        let diff = self.bin(BinOp::Sub, Flags::NONE, sw.cond, lv);
        let rv = V::C(self.m.const_int(sw.cond_ty, range));
        let inbounds = self.icmp(IntPredicate::Ule, diff, rv);
        self.cond_br(inbounds, dest, false_dest);
        self.f.fir.set_cur(restore);
        Ok(())
    }
}
