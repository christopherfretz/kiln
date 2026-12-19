//! The per-site tables as they stood at the first fatal diagnostic
//! (spec/parse.md §2.9, spec/driver.md "Front-end library entry";
//! WP-5444).
//!
//! After a fatal error every later diagnostic is dropped, yet the parser
//! still finishes the constructs open at it (their end actions record
//! rows), replays the member bodies, default arguments, default member
//! initializers and noexcept-specifications of a class left open, and
//! processes the tokens already in its lookahead. Rows recorded then were
//! recorded with their diagnostics dropped, so a library caller that asks
//! for it ([`Sema::set_cut_at_fatal`]) gets the tables as they stood when
//! the fatal diagnostic was raised: [`Sema::note_fatal`] takes a
//! [`FatalCut`] right where a fatal can be raised (the cost is on the
//! error path only), and [`Sema::apply_fatal_cut`] puts it back once the
//! parse is over.

use kiln_ast::builtin_literals::BuiltinLiterals;
use kiln_ast::clause_extents::ClauseExtents;
use kiln_ast::decl_extents::DeclExtents;
use kiln_ast::exact_map::AnswerLog;
use kiln_ast::expr::ExprKind;
use kiln_ast::fn_names::FnNames;
use kiln_ast::ids::ExprId;
use kiln_ast::odr_uses::OdrUses;
use kiln_ast::written_refs::{RefCut, RefMark, WrittenRefId};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;

/// The per-site tables at the first fatal diagnostic ([`Sema::note_fatal`]):
/// the written-reference table's armed cut (a row is kept only if it was
/// complete then, [`RefCut`]), and a copy of each other table a later
/// record can change in place.
#[derive(Debug)]
pub(crate) struct FatalCut {
    /// The written-reference table's cut, and the declaration arena's
    /// length then.
    refs: RefCut,
    decl_extents: DeclExtents,
    clause_extents: ClauseExtents,
    fn_names: FnNames,
    odr_uses: OdrUses,
    builtin_literals: BuiltinLiterals,
    split_greaters: FxHashSet<Loc>,
    non_gluing_rparens: FxHashSet<Loc>,
    pos_reads: usize,
    answers: AnswerLog,
}

impl Sema<'_, '_> {
    /// Whether the tables are cut at the first fatal diagnostic
    /// ([`FatalCut`]); off by default (the command line never cuts).
    pub fn set_cut_at_fatal(&mut self, on: bool) {
        self.cut_at_fatal = on;
    }

    /// Whether the tables are cut at the first fatal diagnostic.
    #[inline]
    pub fn cuts_at_fatal(&self) -> bool {
        self.cut_at_fatal
    }

    /// Takes the [`FatalCut`] if a fatal diagnostic has been raised and
    /// none was taken yet. Called right after every emission that can
    /// raise one (the emit wrapper, the direct emissions of Sema and the
    /// parser) and by the parser's token reader after each preprocessor
    /// pull, so that nothing is recorded between the fatal and the cut.
    #[inline]
    pub fn note_fatal(&self) {
        if self.cut_at_fatal && self.diags.has_fatal() {
            self.take_fatal_cut();
        }
    }

    #[cold]
    #[inline(never)]
    fn take_fatal_cut(&self) {
        let mut slot = self.fatal_cut.borrow_mut();
        if slot.is_some() {
            return;
        }
        let ast = &self.ast;
        *slot = Some(Box::new(FatalCut {
            refs: ast.written_refs.arm_cut(ast.decls.len(), &self.open_dependent_calls()),
            decl_extents: ast.decl_extents.clone(),
            clause_extents: ast.clause_extents.clone(),
            fn_names: ast.fn_names.clone(),
            odr_uses: ast.odr_uses.clone(),
            builtin_literals: ast.builtin_literals.clone(),
            split_greaters: ast.split_greaters.clone(),
            non_gluing_rparens: ast.non_gluing_rparens.clone(),
            pos_reads: self.ambient.pos_reads_len(),
            answers: self.ambient.answer_log(),
        }));
    }

    /// The rows of the dependent names awaiting overload resolution
    /// whose completing construct is still open at the fatal error. Such
    /// a name is completed, if at all, by the call it is in (its callee or
    /// an argument): sema resolves it in place when it builds the call,
    /// after the call's arguments. So a name no call built by now holds
    /// is open: its row may still change. A name a call holds is complete
    /// (a dependent call is resolved per specialization). A pass over the
    /// expressions, on the fatal error's path only.
    fn open_dependent_calls(&self) -> Vec<WrittenRefId> {
        let mut open: FxHashMap<ExprId, WrittenRefId> =
            self.ast.written_refs.pending_dependent().collect();
        if open.is_empty() {
            return Vec::new();
        }
        let exprs = &self.ast.exprs;
        let mut seen = vec![false; exprs.len() + 1];
        let mut stack = Vec::new();
        for i in 1..=exprs.len() {
            let Some(e) = u32::try_from(i).ok().and_then(ExprId::try_new) else { break };
            if seen[i] || !holds_names(exprs.get(e).kind()) {
                continue;
            }
            stack.push(e);
            while let Some(x) = stack.pop() {
                let at = x.index() as usize;
                if std::mem::replace(&mut seen[at], true) {
                    continue;
                }
                open.remove(&x);
                exprs.children_into(x, &self.ast.lists, &mut stack);
            }
            if open.is_empty() {
                break;
            }
        }
        open.into_values().collect()
    }

    /// Puts the tables back as they stood at the first fatal diagnostic
    /// ([`FatalCut`]), when the cut is on and a fatal error was emitted:
    /// the written-reference rows not complete then are dropped (those
    /// recorded after it, awaiting completion then, or written since;
    /// [`RefCut`]), the other tables are their copy
    /// then, without the declaration-extent rows not completed by then
    /// (the declarations the fatal left open). Returns the declaration
    /// arena's length at the fatal (declarations past it were made after
    /// it). A fatal no raiser noted (none is known) drops every row.
    pub fn apply_fatal_cut(&mut self) -> Option<u32> {
        if !self.cut_at_fatal || !self.diags.has_fatal() {
            return None;
        }
        let cut = self.fatal_cut.get_mut().take();
        debug_assert!(cut.is_some(), "a fatal diagnostic was raised where no cut was taken");
        let Some(cut) = cut else {
            return Some(self.drop_every_row());
        };
        let FatalCut {
            refs,
            mut decl_extents,
            clause_extents,
            fn_names,
            odr_uses,
            builtin_literals,
            split_greaters,
            non_gluing_rparens,
            pos_reads,
            answers,
        } = *cut;
        let ast = &mut self.ast;
        let decls = refs.decls();
        ast.written_refs.apply_cut(&refs);
        decl_extents.drop_unfinished();
        ast.decl_extents = decl_extents;
        ast.clause_extents = clause_extents;
        ast.fn_names = fn_names;
        let invalid = ast.odr_uses.invalid_unit();
        ast.odr_uses = odr_uses;
        if invalid {
            ast.odr_uses.set_invalid_unit();
        }
        ast.builtin_literals = builtin_literals;
        ast.split_greaters = split_greaters;
        ast.non_gluing_rparens = non_gluing_rparens;
        self.ambient.cut_exact_logs(pos_reads, answers);
        Some(decls)
    }

    /// The fallback of [`Self::apply_fatal_cut`]: no row is kept.
    fn drop_every_row(&mut self) -> u32 {
        let decls = 0;
        let ast = &mut self.ast;
        ast.written_refs.truncate(RefMark { entries: 0, decls, token_less: 0 });
        ast.decl_extents.drop_rows();
        ast.clause_extents = clause_cleared(&ast.clause_extents);
        ast.fn_names = fn_names_cleared(&ast.fn_names);
        ast.odr_uses.drop_rows();
        ast.builtin_literals = BuiltinLiterals::default();
        ast.split_greaters.clear();
        ast.non_gluing_rparens.clear();
        self.ambient.cut_exact_logs(0, AnswerLog::default());
        decls
    }
}

/// An empty clause-extent table, on as `t` is.
fn clause_cleared(t: &ClauseExtents) -> ClauseExtents {
    let mut c = ClauseExtents::default();
    c.set_on(t.is_on());
    c
}

/// An empty `__func__` table, on as `t` is.
fn fn_names_cleared(t: &FnNames) -> FnNames {
    let mut c = FnNames::default();
    c.set_on(t.is_on());
    c
}

/// Whether an expression of kind `k` is a call: built once its arguments
/// are, it ends the overload resolution of the names it holds.
fn holds_names(k: ExprKind) -> bool {
    matches!(
        k,
        ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::UserDefinedLiteral
            | ExprKind::CXXNewExpr
            | ExprKind::RecoveryExpr
    )
}
