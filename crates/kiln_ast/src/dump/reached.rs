//! What the evaluation of an initializer can reach (spec/ast.md §25.1,
//! WP-5584): the walk behind the mark of an instantiated variable whose
//! initialization is decided at the end of the translation unit.

use std::io;

use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use super::{DumpOptions, Dumper, Node};
use crate::decl::{DeclKind, DefinitionBits, PayloadClass};
use crate::expr::ExprKind;
use crate::ids::{DeclId, ExprId, QualType};
use crate::stmt::StmtKind;
use crate::types::{ArgView, TemplateArg};
use crate::Ast;

/// What [`reaches_late`] asks about each thing it reaches.
pub trait Late {
    /// Whether location `l` is seen too late.
    fn loc(&mut self, l: Loc) -> bool;
    /// The same for a declaration of an entity.
    fn decl(&mut self, d: DeclId) -> Reached;
}

/// What [`Late`] says about a declaration.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reached {
    /// It comes too late.
    Late,
    /// In time, and so is everything it reaches.
    Known,
    /// In time; what it reaches is asked about.
    Walk,
}

/// Whether the evaluation of initializer `init` can reach something `late`
/// calls late: an expression, a declaration or its definition (a function's
/// up to its closing brace, a variable's up to the end of its initializer).
/// Followed are the functions it calls or names, with their bodies and
/// constructor initializers, the variables and their initializers, the
/// classes of every expression and trait operand with their bases, members
/// and destructors, and after a virtual call the virtual functions of the
/// classes reached. In doubt true: also for a reflection, and once more than
/// `budget` nodes were visited.
pub fn reaches_late(ast: &Ast, init: ExprId, budget: u32, late: &mut dyn Late) -> bool {
    let opts = DumpOptions { all_files: true, implicit: true, ..DumpOptions::default() };
    let mut w = Walk {
        ast,
        tree: Dumper::new(ast, &opts, io::sink()),
        late,
        todo: vec![Node::Expr(init)],
        decls: FxHashSet::default(),
        exprs: FxHashSet::default(),
        virtual_call: false,
        virtuals: Vec::new(),
    };
    let mut left = budget;
    let mut kids = Vec::new();
    while let Some(n) = w.todo.pop() {
        left = left.saturating_sub(1);
        if left == 0 || w.node(n) {
            return true;
        }
        kids.clear();
        match n {
            // Its parameters' default arguments are evaluated where a call
            // uses them, its members where they are reached.
            Node::Decl(d) if ast.decls.get(d).kind().is_function() => w.function(d, &mut kids),
            Node::Decl(d) if ast.decls.record(d).is_some() => {}
            Node::Decl(d) if ast.decls.param(d).is_some() => {}
            _ => w.tree.children(n, &mut kids),
        }
        w.todo.extend(kids.iter().map(|&(k, _)| k));
    }
    false
}

struct Walk<'a, 'l> {
    ast: &'a Ast,
    tree: Dumper<'a, io::Sink>,
    late: &'l mut dyn Late,
    todo: Vec<Node>,
    decls: FxHashSet<DeclId>,
    exprs: FxHashSet<ExprId>,
    virtual_call: bool,
    virtuals: Vec<DeclId>,
}

impl Walk<'_, '_> {
    /// Visits `n`, queueing what it reaches besides its children; true if
    /// it is late.
    fn node(&mut self, n: Node) -> bool {
        match n {
            Node::Decl(d) => self.ast.decls.get(d).ty().is_some_and(|t| self.ty(t, false)),
            Node::Expr(e) => self.expr(e),
            Node::Arg(a) => self.arg(a),
            Node::Stmt(s) => {
                // The variables a statement declares are its own.
                if self.ast.stmts.get(s).kind() == StmtKind::DeclStmt {
                    for d in self.ast.lists.iter::<DeclId>(self.ast.stmts.decl_stmt_decls(s)) {
                        self.decls.insert(self.ast.first(d));
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn function(&self, d: DeclId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        self.tree.function_children(d, kids);
        kids.retain(|&(k, _)| !matches!(k, Node::Decl(p) if self.ast.decls.param(p).is_some()));
    }

    fn expr(&mut self, e: ExprId) -> bool {
        if !self.exprs.insert(e) {
            return false;
        }
        let (ast, exprs) = (self.ast, &self.ast.exprs);
        let n = exprs.get(e);
        if self.late.loc(n.loc()) || self.ty(n.ty(), false) {
            return true;
        }
        match n.kind() {
            // What a reflection query answers is not followed.
            ExprKind::CXXReflectExpr | ExprKind::CXXSpliceExpr => true,
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => self.decl(exprs.decl(e)),
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                self.decl(exprs.constructor(e))
            }
            ExprKind::CXXMemberCallExpr => {
                self.virtual_call = true;
                std::mem::take(&mut self.virtuals).into_iter().any(|f| self.decl(f))
            }
            ExprKind::CXXNewExpr => {
                let x = exprs.new_extra(e);
                let (ty, ops) = (x.allocated_ty, [x.operator_new, x.operator_delete]);
                self.ty(ty, false) || ops.into_iter().flatten().any(|f| self.decl(f))
            }
            ExprKind::CXXDeleteExpr => {
                let ty = exprs.get(exprs.delete_operand(e)).ty();
                self.ty(ty, true) || exprs.operator_delete(e).is_some_and(|f| self.decl(f))
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                exprs.trait_type_arg(e).is_some_and(|t| self.ty(t, true))
            }
            ExprKind::ArrayTypeTraitExpr => self.ty(exprs.array_trait_type(e), true),
            ExprKind::TypeTraitExpr => {
                ast.lists.iter::<QualType>(exprs.type_trait_args(e)).any(|t| self.ty(t, true))
            }
            ExprKind::ConceptSpecializationExpr => exprs
                .concept_spec_args(e)
                .is_some_and(|l| ast.types.args(l).iter().any(|&a| self.arg(a))),
            k if k.is_cast() => {
                // A conversion between class pointers needs both complete.
                let from = exprs.get(exprs.operand(e)).ty();
                self.ty(from, true) || self.ty(n.ty(), true)
            }
            _ => false,
        }
    }

    fn arg(&mut self, a: TemplateArg) -> bool {
        match a.view() {
            ArgView::Type(t) => self.ty(t, true),
            ArgView::Pack(l) => self.ast.types.args(l).iter().any(|&a| self.arg(a)),
            _ => false,
        }
    }

    /// The class of an object of type `t` (an array's element, with
    /// `pointees` also what a pointer points to).
    fn ty(&mut self, mut t: QualType, pointees: bool) -> bool {
        let types = &self.ast.types;
        for _ in 0..64 {
            let next = types.element(t).or_else(|| {
                (pointees || types.is_reference(t)).then(|| types.pointee(t)).flatten()
            });
            match next {
                Some(n) => t = n,
                None => break,
            }
        }
        match types.as_record(t).or_else(|| types.as_enum(t)) {
            Some(r) => self.decl(r),
            None => false,
        }
    }

    /// Declaration `d` is named: it, and its definition, must be in time.
    fn decl(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        let first = ast.first(d);
        if !self.decls.insert(first) {
            return false;
        }
        match self.late.decl(first) {
            Reached::Late => return true,
            Reached::Known => return false,
            Reached::Walk => {}
        }
        let kind = ast.decls.get(d).kind();
        // The class a member belongs to.
        if let Some(c) = ast.decls.get(first).ctx()
            && ast.decls.record(c).is_some()
            && self.decl(c)
        {
            return true;
        }
        if kind.is_function() {
            return self.function_def(first);
        }
        if ast.decls.var(d).is_some() {
            return self.variable(first);
        }
        if ast.decls.record(d).is_some() {
            return self.record(first);
        }
        if kind.payload() == PayloadClass::Enum {
            return ast.definition(first).is_some_and(|x| self.late_def(x));
        }
        // A field, an enumerator or a binding.
        if kind == DeclKind::Binding {
            self.todo.push(Node::Decl(d));
        }
        false
    }

    /// Whether definition `x` is late.
    fn late_def(&mut self, x: DeclId) -> bool {
        self.late.decl(x) == Reached::Late
    }

    fn function_def(&mut self, f: DeclId) -> bool {
        let ast = self.ast;
        let Some(x) = ast.definition(f) else { return false };
        if self.late_def(x) {
            return true;
        }
        let body = ast.decls.function(x).and_then(|f| f.body);
        if let Some(b) = body
            && ast.stmts.get(b).kind() == StmtKind::CompoundStmt
            && self.late.loc(ast.stmts.rbrace(b))
        {
            return true;
        }
        self.todo.push(Node::Decl(x));
        false
    }

    fn variable(&mut self, v: DeclId) -> bool {
        let ast = self.ast;
        let mut ty = None;
        for r in ast.redecls_of(v) {
            // A later declaration may complete an array's type.
            let t = ast.decls.get(r).ty();
            if ty.replace(t).is_some_and(|p| p != t) && self.late_def(r) {
                return true;
            }
            if let Some(e) = ast.decls.var(r).and_then(|x| x.init) {
                if self.late_def(r) || self.late.loc(ast.end_loc(e)) {
                    return true;
                }
                self.todo.push(Node::Expr(e));
            }
        }
        ast.decls.get(v).ty().is_some_and(|t| self.ty(t, false))
    }

    fn record(&mut self, r: DeclId) -> bool {
        let ast = self.ast;
        let Some(x) = ast.definition(r) else { return false };
        if self.late_def(x) {
            return true;
        }
        let bases: Vec<QualType> =
            ast.decls.bases(x, &ast.lists).map(|b| b.ty).collect();
        if bases.into_iter().any(|t| self.ty(t, false)) {
            return true;
        }
        for m in ast.members(x) {
            let n = ast.decls.get(m);
            if n.kind() == DeclKind::Field {
                if n.ty().is_some_and(|t| self.ty(t, false)) {
                    return true;
                }
            } else if ast.decls.function(m).is_some_and(|f| f.spec.is_virtual()) {
                if self.virtual_call {
                    if self.decl(m) {
                        return true;
                    }
                } else {
                    self.virtuals.push(m);
                }
            }
        }
        ast.decls.record(x).is_some_and(|r| !r.defn.contains(DefinitionBits::TRIVIAL_DTOR))
            && ast.destructor(x).is_some_and(|d| self.decl(d))
    }
}
