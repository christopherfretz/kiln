//! The held-variable check (spec/ast.md §5.1, WP-5619): in a unit without
//! errors every block-scope variable that has an initializer is declared
//! by a statement, and a variable that no statement declares is named by
//! nothing. A walk of the statements that finds a function's variables
//! therefore finds them all, but those of an expression that sema dropped.

use std::collections::HashSet;

use crate::ast::Ast;
use crate::consts::{ConstValue, PtrBase, Scalar};
use crate::decl::DeclKind;
use crate::expr::ExprKind;
use crate::ids::{ConstValueId, DeclId, ExprId, RawId, StmtId};
use crate::reach::Reach;
use crate::stmt::StmtKind;

/// A violation of the held-variable contract ([`Ast::held_var_faults`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum HeldVarFault {
    /// The variable has an initializer and no statement declares it.
    Unheld(DeclId),
    /// The variable, which sema made and no statement declares, is named
    /// by a reachable expression.
    NamedBy(DeclId, ExprId),
    /// The variable, which sema made and no statement declares, is named
    /// by a constant, a written-reference record or an odr-use record.
    Recorded(DeclId),
}

impl HeldVarFault {
    /// The variable.
    pub fn var(self) -> DeclId {
        match self {
            HeldVarFault::Unheld(d) | HeldVarFault::NamedBy(d, _) | HeldVarFault::Recorded(d) => d,
        }
    }
}

/// A range-based `for` ([stmt.ranged]) of a body sema made for the
/// evaluator ([`Ast::eval_loops`]): the expressions that say what the loop
/// selected. No statement of the unit holds them, and nothing evaluates or
/// emits them again.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub struct EvalLoop {
    /// `begin-expr`.
    pub begin: ExprId,
    /// `end-expr`.
    pub end: ExprId,
    /// The condition `__begin != __end`.
    pub cond: ExprId,
    /// The increment `++__begin`.
    pub inc: ExprId,
    /// The initializer of the loop variable, `*__begin`.
    pub elem: ExprId,
}

impl Ast {
    /// The range-based `for`s of the body that sema made in this unit for
    /// the evaluator to run library function `f`, a metafunction whose call
    /// iterates a range argument or is made through a pointer
    /// (spec/reflection.md §3.5): by parameter, and for a parameter from
    /// the outer loop inwards. `None`: no body was made here (this unit
    /// never evaluated such a call, though it can hold the result of one
    /// evaluated elsewhere). `Some` and empty: a body without a loop.
    pub fn eval_loops(&self, f: DeclId) -> Option<Vec<EvalLoop>> {
        let l = *self.decls.cold.eval_loops.get(f)?;
        let es: Vec<ExprId> = self.lists.iter(l).collect();
        let (loops, []) = es.as_chunks::<5>() else {
            panic!("invariant: a loop has five expressions")
        };
        Some(
            loops
                .iter()
                .map(|&[begin, end, cond, inc, elem]| EvalLoop { begin, end, cond, inc, elem })
                .collect(),
        )
    }
}

/// The variables declared by the statements and lambdas of a walk.
struct Held<'a> {
    ast: &'a Ast,
    vars: HashSet<DeclId>,
}

impl Held<'_> {
    fn hold(&mut self, d: DeclId) {
        self.vars.insert(d);
        // A structured binding declaration declares the variables that
        // hold its bindings too ([dcl.struct.bind]/7).
        if let Some(l) = self.ast.decls.decomp_bindings(d) {
            for b in self.ast.lists.iter::<DeclId>(l) {
                self.vars.extend(self.ast.decls.binding_var(b));
            }
        }
    }

    fn stmt(&mut self, s: StmtId) {
        let st = &self.ast.stmts;
        let vars: [Option<DeclId>; 4] = match st.get(s).kind() {
            StmtKind::DeclStmt => {
                for d in self.ast.lists.iter::<DeclId>(st.decl_stmt_decls(s)) {
                    self.hold(d);
                }
                return;
            }
            StmtKind::IfStmt => [st.if_data(s).cond_var, None, None, None],
            StmtKind::SwitchStmt => [st.switch_data(s).cond_var, None, None, None],
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                [st.loop_data(s).cond_var, None, None, None]
            }
            StmtKind::CXXForRangeStmt => {
                let r = st.range_for_data(s);
                [Some(r.range), r.begin, r.end, Some(r.loop_var)]
            }
            StmtKind::CXXExpansionStmt => [Some(st.expansion_data(s).decl), None, None, None],
            StmtKind::CXXCatchStmt => [st.catch_var(s), None, None, None],
            StmtKind::ContractAssertStmt => [st.contract_result_name(s), None, None, None],
            StmtKind::CoroutineBodyStmt => {
                let c = st.coroutine_body(s);
                [Some(c.promise), c.result_decl, None, None]
            }
            _ => return,
        };
        for d in vars.into_iter().flatten() {
            self.hold(d);
        }
    }

    fn expr(&mut self, e: ExprId) {
        if self.ast.exprs.get(e).kind() == ExprKind::LambdaExpr {
            for c in &self.ast.exprs.lambda(e).captures {
                if c.init {
                    self.vars.extend(c.var);
                }
            }
        }
    }
}

impl Ast {
    /// The violations of the held-variable contract (spec/ast.md §5.1), in
    /// declaration order: a block-scope variable with an initializer that
    /// no statement or lambda declares that a walk from the roots, a
    /// statement expression or a lambda reaches; and a use of a variable
    /// that is retired, or that sema made and none declares, by an
    /// expression, a capture, a constant, a written reference or an odr-use
    /// record. A variable is a block-scope one if it is local to a
    /// function, whatever its context: that of a statement expression in a
    /// local class or enumeration has the class or enumeration as its
    /// context (a local class has no static data members,
    /// [class.local]/4). A function merged into another module unit's
    /// definition has no body, so its variables do not count. Meaningful for
    /// a unit without errors: a failed declaration can leave both.
    pub fn held_var_faults(&self) -> Vec<HeldVarFault> {
        let walk = Reach::over(self, None);
        let mut held = Held { ast: self, vars: HashSet::new() };
        // Nothing else reaches a statement expression or lambda of an
        // expression that sema substituted into and dropped (a constraint,
        // a `requires`-expression, a pack element's first attempt).
        for walk in [&walk, &Reach::from_block_exprs(self)] {
            for s in walk.stmts_reached() {
                held.stmt(s);
            }
            for e in walk.exprs_reached() {
                held.expr(e);
            }
        }
        let mut faults = Vec::new();
        let mut loose = HashSet::new();
        for d in self.decls.ids() {
            let n = self.decls.get(d);
            let retired = self.decls.var_is_retired(d);
            if n.kind() != DeclKind::Var
                || !retired
                    && (held.vars.contains(&d)
                        || !self.is_function_local(d)
                        || self.in_merged_body(d))
            {
                continue;
            }
            if self.decls.var(d).is_some_and(|v| v.init.is_some()) {
                faults.push(HeldVarFault::Unheld(d));
            } else if self.decls.var_is_synthesized(d) {
                loose.insert(d);
            }
        }
        if !loose.is_empty() {
            self.named_loose_vars(&loose, &mut faults);
        }
        faults.sort_by_key(|f| f.var().raw());
        faults
    }

    /// Whether `d` is local to a function whose definition here is merged into
    /// that of another module unit (spec/modules.md §6): its body is left out.
    fn in_merged_body(&self, d: DeclId) -> bool {
        self.modules.active
            && std::iter::successors(self.decls.get(d).ctx(), |&c| self.decls.get(c).ctx()).any(
                |c| {
                    self.decls.function(c).is_some_and(|f| f.body.is_none())
                        && self.definition(c).is_some_and(|p| {
                            self.modules.owner(p).unit != self.modules.owner(c).unit
                        })
                },
            )
    }

    /// The uses of `loose`, variables that are retired, or that sema made
    /// and no statement declares.
    fn named_loose_vars(&self, loose: &HashSet<DeclId>, faults: &mut Vec<HeldVarFault>) {
        // The bindings of a retired structured binding declaration are as
        // loose as it is.
        let apart = |d: DeclId| {
            loose.contains(&d) || self.decls.binding_decomp(d).is_some_and(|v| loose.contains(&v))
        };
        let walk = Reach::over(self, Some(&apart));
        for e in walk.exprs_reached() {
            match self.exprs.get(e).kind() {
                ExprKind::DeclRefExpr => {
                    let d = self.exprs.decl(e);
                    if apart(d) {
                        faults.push(HeldVarFault::NamedBy(d, e));
                    }
                }
                ExprKind::LambdaExpr => {
                    let vars = self.exprs.lambda(e).captures.iter().filter_map(|c| c.var);
                    faults.extend(
                        vars.filter(|d| loose.contains(d)).map(|d| HeldVarFault::NamedBy(d, e)),
                    );
                }
                _ => {}
            }
        }
        for c in walk.consts_reached() {
            if let Some(d) = self.const_base_decl(c)
                && loose.contains(&d)
            {
                faults.push(HeldVarFault::Recorded(d));
            }
        }
        for (_, r) in self.written_refs.iter() {
            if let Some(d) = r.entity
                && loose.contains(&d)
            {
                faults.push(HeldVarFault::Recorded(d));
            }
        }
        let used: HashSet<DeclId> = self.odr_uses.named().filter(|&d| apart(d)).collect();
        faults.extend(used.into_iter().map(HeldVarFault::Recorded));
    }

    /// The object constant `c` points at or refers to, if it is a
    /// declaration.
    fn const_base_decl(&self, c: ConstValueId) -> Option<DeclId> {
        match self.consts.get(c) {
            ConstValue::Scalar(Scalar::Pointer { base: PtrBase::Decl(d), .. }) => Some(d),
            _ => None,
        }
    }
}
