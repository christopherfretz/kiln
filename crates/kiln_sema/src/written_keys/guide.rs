//! The declaration extent of an implicit deduction guide (spec/ast.md
//! §18.14.11, WP-5685).
//!
//! A guide's satisfaction key answers for clauses written on the class
//! template and on the constructor. What such a clause reads where it is
//! defined is in the declaration bits of those two, and what it reads when
//! a specialization's arguments are substituted into it is read while the
//! guide is formed. The key of the constructor itself, or of a function
//! template with the same clause, takes both; the guide's key opens later
//! and sees neither. So forming a constrained guide is an extent of its own
//! that sets the guide's bit, which its key reads when it opens (rule P).

use kiln_ast::DeclId;
use kiln_ast::names::DeclNameView;
use kiln_ast::written_refs::SubstDelegation;

use super::{ExtentKind, MemberExtent, MemberFact};
use crate::Sema;

impl Sema<'_, '_> {
    /// Forms the implicit guide of class template `class` from `ctor` (a
    /// constructor or constructor template; `None` for the hypothetical
    /// `C()`, the copy and the aggregate deduction candidate) with `form`,
    /// under its extent, and gives it its constraint region.
    pub(crate) fn form_guide(
        &mut self,
        class: DeclId,
        ctor: Option<DeclId>,
        form: impl FnOnce(&mut Self) -> Option<DeclId>,
    ) -> Option<DeclId> {
        let extent = self.begin_guide_extent(class, ctor);
        let guide = form(self);
        if let Some(g) = guide {
            match ctor {
                Some(ctor) => self.repeat_constraint_region(g, &[class, ctor]),
                None => self.repeat_constraint_region(g, &[class]),
            }
        }
        self.end_guide_extent(extent, guide);
        guide
    }

    /// Opens the extent of the guide of `class` and `ctor` when either is
    /// constrained: another guide has no satisfaction key to charge.
    fn begin_guide_extent(&mut self, class: DeclId, ctor: Option<DeclId>) -> Option<MemberExtent> {
        if !self.extent_events_possible() {
            return None;
        }
        let constrained = !self.associated_constraints(class).is_empty()
            || ctor.is_some_and(|c| {
                self.ast.templates.trailing_requires.get(c).is_some()
                    || !self.associated_constraints(c).is_empty()
            });
        if !constrained {
            return None;
        }
        let observed = self.extent_events_recorded();
        let extent = self.begin_member_extent(self.ast.tu, observed);
        // The two bits are read under the extent, so that a pending one
        // (WP-5121) leaves the guide's own bit pending.
        let class_missed = self.guide_source_missed(class) && !kiln_ast::mutant::kiln_mut("i-class");
        let ctor_missed = ctor.is_some_and(|c| self.guide_source_missed(c)) && !kiln_ast::mutant::kiln_mut("i-ctor");
        let outer = self.inst_template(class) != class && !kiln_ast::mutant::kiln_mut("ii");
        if let Some(e) = self.key_scopes.extents.last_mut() {
            e.kind = ExtentKind::Guide { outer, missed: class_missed || ctor_missed };
        }
        Some(extent)
    }

    /// Ends the extent of `guide` (`None`: it could not be formed). A miss
    /// sets the guide's bit; the holder below observes only what forming
    /// the guide charged, not the bits its sources already had.
    fn end_guide_extent(&mut self, extent: Option<MemberExtent>, guide: Option<DeclId>) {
        let Some(extent) = extent else { return };
        let missed = matches!(
            self.key_scopes.extents.last().map(|e| e.kind),
            Some(ExtentKind::Guide { missed: true, .. })
        );
        let _ =
            self.end_member_extent_as(extent, guide.map(|g| (Some(g), MemberFact::Declaration)));
        if let Some(g) = guide
            && (missed || self.guide_account_withheld(g))
        {
            let _ = self.insert_extent_miss(self.ast.first(g));
        }
    }

    /// Whether the declaration bit of class template, constructor or
    /// constructor template `d` is set, or that of a member template it was
    /// instantiated from, as a key that substitutes `d` reads them
    /// ([`Self::charge_key_for_template_extent`]).
    fn guide_source_missed(&self, d: DeclId) -> bool {
        let mut cur = Some(self.ast.first(d));
        for _ in 0..16 {
            let Some(first) = cur else { return false };
            if self.named_extent_missed(first) {
                return true;
            }
            cur = self
                .ast
                .instantiated_from(first)
                .map(|f| self.ast.first(f))
                .filter(|&f| f != first && !kiln_ast::mutant::kiln_mut("chain"));
        }
        // A longer chain is not read to its end: a bit there would be lost.
        true
    }

    /// The innermost extent relied on the substitution `d`. An extent
    /// publishes one bit and no edges, so what `d` read is lost to the key
    /// of a guide whose enclosing arguments took it, a certified `d`
    /// included: it counts as a miss of the guide.
    pub(super) fn note_guide_edge(&mut self, d: SubstDelegation) {
        let Some(ExtentKind::Guide { outer: true, missed: false }) =
            self.key_scopes.extents.last().map(|e| e.kind)
        else {
            return;
        };
        if self.ast.written_refs.subst_delegation_key(d).is_none() && self.delegation_trivial(d) {
            return;
        }
        if let Some(e) = self.key_scopes.extents.last_mut() {
            e.kind = ExtentKind::Guide { outer: true, missed: true };
        }
    }

    /// Whether implicit guide `g` has no account although its region is
    /// known: the class template is a constrained member of a class template
    /// specialization, whose own clause the guide checks without the
    /// enclosing arguments (WP-5676).
    pub(super) fn guide_account_withheld(&self, g: DeclId) -> bool {
        if !self.templ.ctad_origin.contains_key(&g) || kiln_ast::mutant::kiln_mut("withheld") {
            return false;
        }
        let Some(f) = self.pattern_of(g) else { return false };
        let DeclNameView::DeductionGuide(class) = self.ast.names.view(self.ast.decls.get(f).name())
        else {
            return false;
        };
        self.inst_template(class) != class && !self.associated_constraints(class).is_empty()
    }
}
