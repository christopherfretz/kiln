//! Written extents of statements (spec/ast.md §26, WP-3702): the first
//! and the last token of a statement as written (including the terminating `;`
//! where the grammar ends in one), exactly, or nothing.
//!
//! [`StmtExtents::get`] returns a pair of token locations as the tree holds
//! them; either may lie in a macro expansion. A client that needs bytes of one
//! file reads extents through `kiln_parse::StmtExtents`, which applies the
//! one-file-range rule of `kiln_lex::token_range_split` (§21.1).
#![warn(missing_docs)]

use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, Defaulted};
use crate::expr_extent::WrittenExtents;
use crate::ids::{DeclId, StmtId};
use crate::names::{DeclNameView, OverloadedOperator};
use crate::stmt::{ContractKind, StmtKind};

/// Bound on sub-statement chains (a well-formed tree is finite; guards a
/// malformed one).
const MAX_STEPS: u32 = 1 << 20;

/// The written extents of a finished tree's statements (spec/ast.md §26):
/// the tree, its expression-extent view (for `ExprStmt`'s first token), and
/// the desugared/synthesized statement nodes that stand for nothing written
/// (expansion-statement preludes and synthesized compounds, coroutine body
/// wrappers and synthesized statements), found once when the view is made.
/// A defaulted function's outer body can have a source anchor.
pub struct StmtExtents<'a> {
    ast: &'a Ast,
    exprs: WrittenExtents<'a>,
    unwritten: FxHashSet<StmtId>,
    defaulted_bodies: FxHashMap<StmtId, Loc>,
}

impl std::fmt::Debug for StmtExtents<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StmtExtents")
            .field("unwritten", &self.unwritten.len())
            .finish_non_exhaustive()
    }
}

impl std::ops::Deref for StmtExtents<'_> {
    type Target = Ast;
    fn deref(&self) -> &Ast {
        self.ast
    }
}

impl<'a> StmtExtents<'a> {
    /// The view of `ast`: builds the expression-extent view and makes one pass
    /// over `ast.stmts` to mark desugared expansion-statement and coroutine
    /// parts as unwritten.
    pub fn new(ast: &'a Ast) -> Self {
        Self::from_exprs(ast, WrittenExtents::new(ast))
    }

    /// Like [`Self::new`], reusing an already-constructed [`WrittenExtents`].
    pub fn from_exprs(ast: &'a Ast, exprs: WrittenExtents<'a>) -> Self {
        let mut unwritten = FxHashSet::default();
        let mut defaulted_bodies = FxHashMap::default();
        for i in 1..=ast.decls.len() {
            let d = DeclId::new(u32::try_from(i).unwrap_or(u32::MAX));
            if let Some(f) = ast.decls.function(d)
                && let Some(body) = f.body
            {
                let stmt = ast.stmts.get(body);
                let anchor = if stmt.kind() == StmtKind::CompoundStmt
                    && stmt.loc() == ast.stmts.rbrace(body)
                {
                    defaulted_body_anchor(ast, d, f.spec.defaulted(), stmt.loc())
                        .filter(|at| at.is_valid())
                } else {
                    None
                };
                if anchor.is_some()
                    || f.spec.defaulted() != Defaulted::No
                    || ast.decls.get(d).has(DeclFlags::IMPLICIT)
                {
                    mark_stmt_subtree_unwritten(ast, body, &mut unwritten);
                }
                if let Some(at) = anchor {
                    defaulted_bodies.insert(body, at);
                }
            }
        }
        for i in 1..=ast.stmts.len() {
            let s = StmtId::new(u32::try_from(i).unwrap_or(u32::MAX));
            match ast.stmts.get(s).kind() {
                StmtKind::CXXExpansionStmt => {
                    let x = ast.stmts.expansion_data(s);
                    let prefix_n =
                        if ast.stmts.expansion_form(s) == crate::stmt::ExpansionForm::Iterating {
                            2
                        } else {
                            1
                        };
                    unwritten.extend(ast.lists.iter::<StmtId>(x.prelude));
                    for comp in ast.lists.iter::<StmtId>(x.expansions) {
                        unwritten.insert(comp);
                        if ast.stmts.get(comp).kind() == StmtKind::CompoundStmt {
                            for st in ast
                                .lists
                                .iter::<StmtId>(ast.stmts.compound_body(comp))
                                .take(prefix_n)
                            {
                                if ast.stmts.get(st).kind() == StmtKind::DeclStmt {
                                    unwritten.insert(st);
                                }
                            }
                        }
                    }
                }
                StmtKind::CoroutineBodyStmt => {
                    let c = ast.stmts.coroutine_body(s);
                    unwritten.insert(s);
                    unwritten.insert(c.promise_stmt);
                    if let Some(st) = c.on_exception {
                        unwritten.insert(st);
                    }
                    if let Some(st) = c.on_fallthrough {
                        unwritten.insert(st);
                    }
                    if let Some(st) = c.return_stmt {
                        unwritten.insert(st);
                    }
                    if let Some(st) = c.return_on_alloc_failure {
                        unwritten.insert(st);
                    }
                    unwritten.extend(ast.lists.iter::<StmtId>(c.param_moves));
                }
                _ => {}
            }
        }
        StmtExtents { ast, exprs, unwritten, defaulted_bodies }
    }

    /// The underlying expression-extent view.
    pub fn exprs(&self) -> &WrittenExtents<'a> {
        &self.exprs
    }

    /// The locations of the first and the last token of `s` as written
    /// (spec/ast.md §26), including the terminating `;` where the grammar
    /// ends in one, or `None` when nothing is written or the extent is not
    /// exact. A `Some` is never a fallback to `loc`.
    pub fn get(&self, s: StmtId) -> Option<(Loc, Loc)> {
        if self.unwritten.contains(&s) {
            return self.defaulted_bodies.get(&s).map(|&at| (at, at));
        }
        let first = self.written_first(s)?;
        let last = self.written_last(s)?;
        (first.is_valid() && last.is_valid()).then_some((first, last))
    }

    /// The first written token of `s`, or `None`.
    fn written_first(&self, s: StmtId) -> Option<Loc> {
        let n = self.ast.stmts.get(s);
        match n.kind() {
            StmtKind::CoroutineBodyStmt => None,
            StmtKind::CoreturnStmt if self.ast.stmts.coreturn_is_implicit(s) => None,
            StmtKind::ContractAssertStmt
                if self.ast.stmts.contract_kind(s) != ContractKind::Assert =>
            {
                None
            }
            StmtKind::ExprStmt => Some(self.exprs.get(self.ast.stmts.expr_stmt_expr(s))?.0),
            StmtKind::CompoundStmt
            | StmtKind::DeclStmt
            | StmtKind::NullStmt
            | StmtKind::IfStmt
            | StmtKind::SwitchStmt
            | StmtKind::CaseStmt
            | StmtKind::DefaultStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::WhileStmt
            | StmtKind::DoStmt
            | StmtKind::ForStmt
            | StmtKind::ReturnStmt
            | StmtKind::LabelStmt
            | StmtKind::GotoStmt
            | StmtKind::IndirectGotoStmt
            | StmtKind::AttributedStmt
            | StmtKind::CXXForRangeStmt
            | StmtKind::CXXExpansionStmt
            | StmtKind::CXXTryStmt
            | StmtKind::CXXCatchStmt
            | StmtKind::CoreturnStmt
            | StmtKind::GCCAsmStmt
            | StmtKind::ContractAssertStmt => Some(n.loc()),
        }
    }

    /// The last written token of `s` (including its terminating `;` where the
    /// grammar ends in one), or `None`.
    fn written_last(&self, mut s: StmtId) -> Option<Loc> {
        let st = &self.ast.stmts;
        for _ in 0..MAX_STEPS {
            if self.unwritten.contains(&s) {
                return None;
            }
            let n = st.get(s);
            match n.kind() {
                StmtKind::CoroutineBodyStmt => return None,
                StmtKind::CompoundStmt => {
                    let rb = st.rbrace(s);
                    return (n.loc() != rb).then_some(rb);
                }
                // Written `;` records `end_loc = loc`; synthetic and
                // error-recovery `NullStmt`s record none.
                StmtKind::NullStmt
                | StmtKind::ExprStmt
                | StmtKind::DeclStmt
                | StmtKind::BreakStmt
                | StmtKind::ContinueStmt
                | StmtKind::DoStmt
                | StmtKind::ReturnStmt
                | StmtKind::GotoStmt
                | StmtKind::IndirectGotoStmt
                | StmtKind::GCCAsmStmt => return st.end_loc(s),
                StmtKind::CoreturnStmt => {
                    return (!st.coreturn_is_implicit(s)).then(|| st.end_loc(s)).flatten();
                }
                StmtKind::ContractAssertStmt => {
                    return (st.contract_kind(s) == ContractKind::Assert)
                        .then(|| st.end_loc(s))
                        .flatten();
                }
                StmtKind::IfStmt => {
                    if let Some(end) = st.end_loc(s) {
                        return Some(end);
                    }
                    let d = st.if_data(s);
                    s = d.els.or(d.then)?;
                }
                StmtKind::SwitchStmt => s = st.switch_data(s).body,
                StmtKind::WhileStmt | StmtKind::ForStmt => s = st.loop_data(s).body?,
                StmtKind::CXXForRangeStmt => s = st.range_for_data(s).body,
                StmtKind::CXXExpansionStmt => s = st.expansion_data(s).body,
                // Normal labels end with their sub-statement; C++23 trailing
                // labels before `}` (`L: }`, `case 1: }`, `default: }`) hold a
                // synthetic `NullStmt` (whose last is `None`) and record `:`
                // in `end_loc`.
                StmtKind::CaseStmt => {
                    let sub = st.case_data(s).sub;
                    if let Some(end) = st.end_loc(s)
                        && st.get(sub).kind() == StmtKind::NullStmt
                        && st.end_loc(sub).is_none()
                    {
                        return Some(end);
                    }
                    s = sub;
                }
                StmtKind::DefaultStmt => {
                    let sub = st.default_sub(s);
                    if let Some(end) = st.end_loc(s)
                        && st.get(sub).kind() == StmtKind::NullStmt
                        && st.end_loc(sub).is_none()
                    {
                        return Some(end);
                    }
                    s = sub;
                }
                StmtKind::LabelStmt => {
                    let sub = st.sub_stmt(s);
                    if let Some(end) = st.end_loc(s)
                        && st.get(sub).kind() == StmtKind::NullStmt
                        && st.end_loc(sub).is_none()
                    {
                        return Some(end);
                    }
                    s = sub;
                }
                StmtKind::AttributedStmt => s = st.sub_stmt(s),
                StmtKind::CXXTryStmt => {
                    s = self.ast.lists.iter::<StmtId>(st.try_handlers(s)).last()?;
                }
                StmtKind::CXXCatchStmt => s = st.catch_block(s),
            }
        }
        None
    }
}

/// Clang attaches a point range to the outer compound of a defaulted
/// function. Its generated child statements have no written range.
fn defaulted_body_anchor(ast: &Ast, d: DeclId, defaulted: Defaulted, body_loc: Loc) -> Option<Loc> {
    let decl = ast.decls.get(d);
    if defaulted == Defaulted::Implicit {
        return Some(decl.loc());
    }
    let name = ast.names.view(decl.name());
    let comparison = matches!(
        name,
        DeclNameView::Operator(
            OverloadedOperator::EqualEqual
                | OverloadedOperator::ExclaimEqual
                | OverloadedOperator::Spaceship
                | OverloadedOperator::Less
                | OverloadedOperator::LessEqual
                | OverloadedOperator::Greater
                | OverloadedOperator::GreaterEqual
        )
    );
    if comparison && decl.has(DeclFlags::IMPLICIT) && defaulted == Defaulted::Explicit {
        // Sema builds the implicit equality comparison's body at the
        // `default` token of the three-way comparison that declared it, so
        // the anchor is that body's own location, not a declarator end.
        return Some(body_loc);
    }
    let special = matches!(decl.kind(), DeclKind::CXXConstructor | DeclKind::CXXDestructor)
        || (decl.kind() == DeclKind::CXXMethod
            && matches!(name, DeclNameView::Operator(OverloadedOperator::Equal)));
    if !special && !comparison {
        return None;
    }
    let ends = &ast.decls.cold.declarator_end;
    let pattern = ast.instantiated_from(d);
    if defaulted == Defaulted::Explicit {
        return ends.get(d).or_else(|| pattern.and_then(|p| ends.get(p))).copied();
    }
    // An instance can synthesize an out-of-line definition while retaining
    // the first declaration's non-defaulted function specifiers.
    let written = ast.redecls_of(pattern?).find(|&p| {
        ast.decls.get(p).loc() == decl.loc()
            && ast.decls.function(p).is_some_and(|f| f.spec.defaulted() == Defaulted::Explicit)
    })?;
    ends.get(d).or_else(|| ends.get(written)).copied()
}

/// Marks `root` and every sub-statement reachable from it as unwritten (used
/// for bodies synthesized for defaulted and implicit functions).
fn mark_stmt_subtree_unwritten(ast: &Ast, root: StmtId, unwritten: &mut FxHashSet<StmtId>) {
    let st = &ast.stmts;
    let mut stack = vec![root];
    while let Some(s) = stack.pop() {
        if !unwritten.insert(s) {
            continue;
        }
        match st.get(s).kind() {
            StmtKind::CompoundStmt => {
                stack.extend(ast.lists.iter::<StmtId>(st.compound_body(s)));
            }
            StmtKind::IfStmt => {
                let d = st.if_data(s);
                stack.extend([d.init, d.then, d.els].into_iter().flatten());
            }
            StmtKind::SwitchStmt => {
                let d = st.switch_data(s);
                stack.extend(d.init);
                stack.push(d.body);
            }
            StmtKind::CaseStmt => stack.push(st.case_data(s).sub),
            StmtKind::DefaultStmt => stack.push(st.default_sub(s)),
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let d = st.loop_data(s);
                stack.extend([d.init, d.body].into_iter().flatten());
            }
            StmtKind::LabelStmt | StmtKind::AttributedStmt => stack.push(st.sub_stmt(s)),
            StmtKind::CXXForRangeStmt => {
                let d = st.range_for_data(s);
                stack.extend(d.init);
                stack.push(d.body);
            }
            StmtKind::CXXExpansionStmt => {
                let x = st.expansion_data(s);
                stack.extend(x.init);
                stack.push(x.body);
                stack.extend(ast.lists.iter::<StmtId>(x.prelude));
                stack.extend(ast.lists.iter::<StmtId>(x.expansions));
            }
            StmtKind::CXXTryStmt => {
                stack.push(st.try_block(s));
                stack.extend(ast.lists.iter::<StmtId>(st.try_handlers(s)));
            }
            StmtKind::CXXCatchStmt => stack.push(st.catch_block(s)),
            StmtKind::CoroutineBodyStmt => {
                let c = st.coroutine_body(s);
                stack.push(c.body);
                stack.push(c.promise_stmt);
                stack.extend(
                    [c.on_exception, c.on_fallthrough, c.return_stmt, c.return_on_alloc_failure]
                        .into_iter()
                        .flatten(),
                );
                stack.extend(ast.lists.iter::<StmtId>(c.param_moves));
            }
            StmtKind::DeclStmt
            | StmtKind::ExprStmt
            | StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::ReturnStmt
            | StmtKind::GotoStmt
            | StmtKind::IndirectGotoStmt
            | StmtKind::CoreturnStmt
            | StmtKind::GCCAsmStmt
            | StmtKind::ContractAssertStmt => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::stmt::StmtNode;

    #[test]
    fn stmt_node_stays_sixteen_bytes() {
        assert_eq!(size_of::<StmtNode>(), 16);
    }
}
