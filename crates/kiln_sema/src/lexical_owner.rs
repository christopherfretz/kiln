//! Which lexical list a new class or enumeration joins (spec/ast.md §6.1
//! "Lexical lists", WP-5596).
//!
//! A class first declared by an elaborated-type-specifier inside another
//! declaration (`struct Q *p;`) has the nearest namespace or function as its
//! semantic context ([dcl.type.elab]/3), whatever it is written in. The parser
//! says what that is: `Sema::lexical_owners` has the containers open around the
//! token it is at, innermost last: namespace blocks, linkage-specifications,
//! `export` declarations, class bodies and statements. With none open it is at
//! the translation unit. A new tag joins the innermost one when it is declared,
//! so every list is in the order of the points of declaration. Nothing else is
//! read, the semantic context least of all: it is another block for a class
//! written in `int n::S::x = sizeof(struct Q *);`.
//!
//! The place goes into the overlay [`kiln_ast::lexical_lists`]; the member
//! lists and `DeclStmt`s are not touched.

use kiln_ast::decl::DeclKind;
use kiln_ast::lexical_lists::TextCheck;
use kiln_ast::lexical_text::{LexicalText, TextBody};
use kiln_ast::{DeclId, StmtId};
use kiln_diag::DiagId;

use kiln_source::{Loc, SourceManager};

use crate::Sema;

/// An open lexical container.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LexicalOwner {
    /// The body of a class, or the replay of its delayed member parts.
    Class(DeclId),
    /// A namespace block, linkage-specification or `export` declaration.
    Block(DeclId),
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
        self.ast.note_class_body(c);
        self.lexical_owners.push(LexicalOwner::Class(c));
        LexicalMark(self.lexical_owners.len() - 1)
    }

    /// Opens block `b`, which has just become the current context.
    pub(crate) fn open_lexical_block(&mut self, b: DeclId) {
        self.lexical_owners.push(LexicalOwner::Block(b));
    }

    /// Closes the innermost block.
    pub(crate) fn close_lexical_block(&mut self) {
        let owner = self.lexical_owners.pop();
        debug_assert!(matches!(owner, Some(LexicalOwner::Block(_))), "{owner:?} is open");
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

    /// Lists `d`, a tag of C++ text just declared, in the innermost open
    /// container.
    pub(crate) fn place_written_tag(&mut self, d: DeclId) {
        if self.lexical_fault.is_some()
            && self.ast.decls.get(d).name().as_ident() == self.lexical_fault
        {
            return;
        }
        let tu = self.ast.tu;
        // Where the compiler's lists have it.
        let listed = self.ast.decls.lexical_ctx(d).unwrap_or(tu);
        let scope = match self.lexical_owners.last() {
            Some(LexicalOwner::None) => return,
            Some(LexicalOwner::Stmt { .. }) => return self.collect_stmt_tag(d, listed),
            Some(&(LexicalOwner::Class(c) | LexicalOwner::Block(c))) => c,
            None => tu,
        };
        if scope != listed {
            self.ast.place_tag_in_scope(scope, d);
        }
    }

    /// The context a C tag is written in: the current one, but around a
    /// structure whose `}` was read, for the attributes after it.
    pub(crate) fn c_written_context(&self) -> DeclId {
        let mut c = self.ctx;
        while self.kind_of(c) == DeclKind::CXXRecord
            && !self.lexical_owners.iter().any(|o| matches!(o, LexicalOwner::Class(r) if *r == c))
        {
            c = self.ast.decls.lexical_ctx(c).unwrap_or(self.ast.tu);
        }
        c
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

    /// Collects the bodies of the text parsed from here on if `on`, for
    /// [`Sema::report_lexical_list_faults`].
    pub fn collect_lexical_text(&mut self, on: bool) {
        let since = self.ast.decls.next_id();
        self.lexical_text = on.then(|| LexicalText { since, bodies: Vec::new(), errors: false });
    }

    /// Leaves the classes named `name` out of the overlay, a fault for
    /// [`Sema::report_lexical_list_faults`] to find.
    pub fn set_fault_lexical_lists(&mut self, name: Option<&str>) {
        self.lexical_fault = name.map(|n| self.ast.symbols().intern(n));
    }

    /// The body of `decl` is the tokens from `lo` to the one `hi` is in.
    #[inline]
    pub fn note_lexical_body(&mut self, decl: DeclId, lo: Loc, hi: Loc) {
        if let Some(t) = &mut self.lexical_text {
            t.bodies.push(TextBody { decl, lo, hi });
        }
    }

    /// Emits the faults of the lexical lists as errors
    /// (`KILN_VERIFY_LEXICAL_LISTS=1`, spec/ast.md §6.1).
    pub fn report_lexical_list_faults(&mut self, sm: &SourceManager) {
        let mut faults = self.ast.verify_lexical_lists();
        let errors = self.has_errors();
        if let Some(mut text) = self.lexical_text.take() {
            text.errors = errors;
            let (compared, skips) = self.ast.check_lexical_text(sm, &text, &mut faults);
            self.ast.set_lexical_text_check(TextCheck { compared, skips });
        }
        if errors {
            faults.retain(|f| f.holds_after_errors());
        }
        for f in faults {
            let at = self.ast.decls.get(f.decl()).loc();
            let msg = self.ast.describe_lexical_list_fault(f);
            self.diag(DiagId::drv_verify_lexical_lists, at).arg(msg).emit(self.diags);
        }
    }
}
