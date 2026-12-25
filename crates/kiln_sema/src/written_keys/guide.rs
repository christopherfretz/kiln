//! The constraint region of an implicit deduction guide (spec/ast.md
//! §18.14.11, WP-5685).
//!
//! A guide's satisfaction key answers for clauses written on the class
//! template and on the constructor. What such a clause reads where it is
//! defined, and what it reads while the guide is formed, is in no account
//! of the guide. So the key always counts a miss of its own and is never
//! certified ([`kiln_ast::written_refs::WrittenRefs::checks_implicit_guide`]).
//! There is no key, and no trace on the reader's, for an unconstrained guide
//! whose signature fails and for a guide whose deduction fails before its
//! constraints and signature are reached (WP-6094).

use kiln_ast::DeclId;

use crate::Sema;

impl Sema<'_, '_> {
    /// Forms the implicit guide of class template `class` from `ctor` (a
    /// constructor or constructor template; `None` for the hypothetical
    /// `C()`, the copy and the aggregate deduction candidate) with `form`,
    /// and gives it its constraint region.
    pub(crate) fn form_guide(
        &mut self,
        class: DeclId,
        ctor: Option<DeclId>,
        form: impl FnOnce(&mut Self) -> Option<DeclId>,
    ) -> Option<DeclId> {
        let guide = form(self)?;
        match ctor {
            Some(ctor) => self.repeat_constraint_region(guide, &[class, ctor]),
            None => self.repeat_constraint_region(guide, &[class]),
        }
        Some(guide)
    }
}
