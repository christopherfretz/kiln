//! Which lexical list a new class or enumeration joins (spec/ast.md §6.1
//! "Lexical lists", WP-5596).
//!
//! A class first declared by an elaborated-type-specifier inside another
//! declaration (`struct Q *p;`) has the nearest namespace or function as its
//! semantic context ([dcl.type.elab]/3), whatever it is written in. The parser
//! says what that is: it keeps a stack of the open class bodies and
//! statements, and a new tag joins the innermost one when it is declared, so
//! every list is in the order of the points of declaration. No position is
//! special: a contract, a requires-expression, an attribute argument or a
//! delayed member part is in the class or the statement that is open around it.
//!
//! The place goes into the overlay [`kiln_ast::lexical_lists`]; the member
//! lists and `DeclStmt`s are not touched.

use kiln_ast::decl::DeclKind;
use kiln_ast::{DeclId, StmtId};
use kiln_diag::DiagId;

use crate::Sema;

/// An open lexical container.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LexicalOwner {
    /// The body of a class, or the replay of its delayed member parts.
    Class(DeclId),
    /// A statement; its tags are those of `Sema::stmt_tags` from `start` on.
    Stmt {
        /// The number of tags collected when it was opened.
        start: usize,
    },
    /// A substitution: what it makes is in the lists of what it makes them
    /// for.
    None,
}

/// What [`Sema::open_lexical_class`] and [`Sema::open_lexical_stmt`] opened,
/// to close it: the containers open around it.
#[must_use]
#[derive(Clone, Copy, Debug)]
pub struct LexicalMark(usize);

impl Sema<'_, '_> {
    /// Opens the body of class `c`, or the replay of its delayed parts.
    pub fn open_lexical_class(&mut self, c: DeclId) -> LexicalMark {
        self.lexical_owners.push(LexicalOwner::Class(c));
        LexicalMark(self.lexical_owners.len() - 1)
    }

    /// Hides the open containers from a tag no text declares.
    pub(crate) fn open_lexical_none(&mut self) -> LexicalMark {
        self.lexical_owners.push(LexicalOwner::None);
        LexicalMark(self.lexical_owners.len() - 1)
    }

    /// Closes the class (or what [`Sema::open_lexical_none`] opened) at
    /// `mark`.
    pub fn close_lexical_class(&mut self, mark: LexicalMark) {
        self.lexical_owners.truncate(mark.0);
    }

    /// Opens a statement.
    pub fn open_lexical_stmt(&mut self) -> LexicalMark {
        self.lexical_owners.push(LexicalOwner::Stmt { start: self.stmt_tags.len() });
        LexicalMark(self.lexical_owners.len() - 1)
    }

    /// Closes the statement opened at `mark`, which became `s`: the tags it
    /// collected join the declarations of a `DeclStmt`
    /// (`Ast::stmt_lexical_decls`), or the statement's side list
    /// (`Ast::stmt_declared_classes`). The tags of a statement dropped after an
    /// error (`None`) stay with the statement around it.
    pub fn close_lexical_stmt(&mut self, mark: LexicalMark, s: Option<StmtId>) {
        let owner = self.lexical_owners.get(mark.0).copied();
        self.lexical_owners.truncate(mark.0);
        let (Some(LexicalOwner::Stmt { start }), Some(s)) = (owner, s) else { return };
        while self.stmt_tags.len() > start {
            if let Some(t) = self.stmt_tags.pop() {
                self.ast.place_tag_in_stmt(s, t);
            }
        }
    }

    /// The context that lists a new tag of semantic context `ctx`, which an
    /// elaborated-type-specifier declares if `reference`.
    fn lexical_tag_context(&self, ctx: DeclId, reference: bool) -> DeclId {
        if !reference && self.ast.decls.member_list(ctx).is_some() {
            return ctx;
        }
        match self.lexical_owners.last() {
            Some(&LexicalOwner::Class(c)) => c,
            Some(LexicalOwner::Stmt { .. } | LexicalOwner::None) => ctx,
            None => self.enclosing_block(ctx),
        }
    }

    /// `ctx`, or the innermost namespace, linkage-specification or `export`
    /// block around it if it owns no member list (a function whose contract is
    /// written at namespace scope).
    fn enclosing_block(&self, ctx: DeclId) -> DeclId {
        let mut c = ctx;
        while !matches!(
            self.kind_of(c),
            DeclKind::TranslationUnit
                | DeclKind::Namespace
                | DeclKind::LinkageSpec
                | DeclKind::Export
        ) {
            let Some(up) = self.ast.decls.lexical_ctx(c) else { return ctx };
            c = up;
        }
        c
    }

    /// Lists `d`, a new tag of semantic context `ctx` that `reference` says an
    /// elaborated-type-specifier declares, where it is written.
    pub(crate) fn place_tag(&mut self, d: DeclId, ctx: DeclId, reference: bool) {
        let owner = self.lexical_tag_context(ctx, reference);
        if owner != ctx {
            self.ast.place_tag_in_scope(owner, d);
        } else {
            self.collect_stmt_tag(d, ctx);
        }
    }

    /// Lists `d`, a new tag of lexical context `lexical`, with the open
    /// statement if no member list holds it.
    pub(crate) fn collect_stmt_tag(&mut self, d: DeclId, lexical: DeclId) {
        if self.ast.decls.member_list(lexical).is_none()
            && matches!(self.lexical_owners.last(), Some(LexicalOwner::Stmt { .. }))
        {
            self.stmt_tags.push(d);
        }
    }

    /// Emits the faults of the lexical lists as errors
    /// (`KILN_VERIFY_LEXICAL_LISTS=1`, spec/ast.md §6.1).
    pub fn report_lexical_list_faults(&self) {
        for f in self.ast.verify_lexical_lists() {
            let at = self.ast.decls.get(f.decl()).loc();
            let msg = self.ast.describe_lexical_list_fault(f);
            self.diag(DiagId::drv_verify_lexical_lists, at).arg(msg).emit(self.diags);
        }
    }
}
