//! The single writer of `DeclFlags::USED` and the odr-use records
//! (spec/sema.md §5.2 "Odr-use records (WP-5133)"; the query is
//! `Ast::odr_use`, spec/ast.md §29.6).

use kiln_ast::DeclId;
use kiln_ast::decl::DeclFlags;
use kiln_ast::odr_uses::{self, OdrUseKind};
use kiln_source::Loc;

use crate::Sema;

impl Sema<'_, '_> {
    /// Marks `d` used: sets `DeclFlags::USED` on its first declaration
    /// (clang's `markUsed`) and, while recording, records the use with
    /// its location and kind (spec/sema.md §5.2, the table of mark sites).
    /// A mark with no location of its own is located at the entity.
    pub(crate) fn mark_used_as(&mut self, d: DeclId, loc: Option<Loc>, kind: OdrUseKind) {
        let f = self.ast.first(d);
        self.mark_used_on(f, loc, kind);
    }

    /// The only writer of `DeclFlags::USED` (lint V3, `xtask` `odr_use_lint`):
    /// sets it on `target` itself. [`Sema::mark_used_as`] passes the first
    /// declaration; an image's replay of the flags it carries passes the
    /// declaration the image marked (`bmi_image::image_flags`).
    pub(crate) fn mark_used_on(&mut self, target: DeclId, loc: Option<Loc>, kind: OdrUseKind) {
        self.ast.decls.set_flags(target, DeclFlags::USED);
        if self.ast.odr_uses.is_on() {
            let f = self.ast.first(target);
            self.note_odr_use(f, loc, kind);
        }
    }

    /// Runs `f`, which builds a use the source does not write (a
    /// range-based `for`'s functions, a structured binding's `get`, the
    /// coroutine protocol, a conversion function or literal operator
    /// call): the names it resolves at this instantiation depth are
    /// recorded `Implicit` (spec/ast.md §29.6.4). An instantiation `f`
    /// runs is deeper, so its own names stay `Named`.
    pub(crate) fn odr_implicit<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = self.odr_implicit_at.replace(self.inst.stack.len());
        let r = f(self);
        self.odr_implicit_at = saved;
        r
    }

    /// The kind of a record for a name resolved now: `Implicit` inside
    /// [`Sema::odr_implicit`] at its depth, else `Named`.
    pub(crate) fn odr_name_kind(&self) -> OdrUseKind {
        if self.odr_implicit_at == Some(self.inst.stack.len()) {
            OdrUseKind::Implicit
        } else {
            OdrUseKind::Named
        }
    }

    /// The holder of a record made now (spec/ast.md §29.6.3): the
    /// function whose body, mem-initializers or default arguments are
    /// being analysed (a lambda's call operator, an implicitly defined
    /// member), else the variable or static data member whose
    /// initializer is.
    fn odr_holder(&self) -> Option<DeclId> {
        self.func.as_ref().map(|s| s.decl).or(self.depr_init).or(self.member_depr_init)
    }

    /// Records a mark of `f`, a first declaration, without touching
    /// `USED`: the record of [`Sema::mark_used_on`], and the record-only
    /// sites (`Recursive`). An odr kind on a specialization, on a member
    /// of one, on a local of an instantiated function or on a member of a
    /// rebuilt closure is also recorded as `ViaSpecialization` on each
    /// templated entity of its chain (`odr_uses::pattern_chain`).
    #[cold]
    pub(crate) fn note_odr_use(&mut self, f: DeclId, loc: Option<Loc>, kind: OdrUseKind) {
        if !odr_uses::is_entity(&self.ast, f) {
            return;
        }
        let loc = loc.unwrap_or_else(|| self.ast.decls.get(f).loc());
        let holder = self.odr_holder();
        self.ast.odr_uses.note(f, loc, holder, None, kind);
        if !kind.is_odr() {
            return;
        }
        for p in odr_uses::pattern_chain(&self.ast, f) {
            self.ast.odr_uses.note(p, loc, holder, None, OdrUseKind::ViaSpecialization);
        }
    }

    /// Links `inst`, declared by an instantiation from the pattern's
    /// declaration `pattern` (the substituter's map of locals), for the
    /// roll-up and D3 (`OdrUses::note_local_link`): only a variable local
    /// to a function, the one entity that map declares without an
    /// `instantiated_from` link.
    pub(crate) fn note_odr_local_link(&mut self, inst: DeclId, pattern: DeclId) {
        if !self.ast.odr_uses.is_on() || inst == pattern {
            return;
        }
        let (i, p) = (self.ast.first(inst), self.ast.first(pattern));
        if self.ast.decls.get(i).kind().payload() == kiln_ast::decl::PayloadClass::Var
            && odr_uses::is_entity(&self.ast, i)
            && self.ast.is_function_local(i)
            && self.ast.instantiated_from(i).is_none()
        {
            self.ast.odr_uses.note_local_link(i, p);
        }
    }

    /// Records a pattern witness: `d` is named at `loc` in a
    /// potentially-evaluated position of a template definition, outside a
    /// statement known to be discarded (spec/sema.md §5.2 "Pattern
    /// witnesses"). The instantiation unit is the outermost function
    /// enclosing the naming (a local class member or a closure's call
    /// operator counts with the function that contains it); `None` in a
    /// template-head or at class scope.
    ///
    /// `kind` is the kind the mark would have outside a template: an
    /// `Implicit` witness is remembered, so that an instantiation which
    /// keeps the expression marks the entity `Implicit` again
    /// (`OdrUses::is_implicit_site`).
    #[cold]
    pub(crate) fn note_odr_pattern(&mut self, d: DeclId, loc: Loc, kind: OdrUseKind) {
        let f = self.ast.first(d);
        if !odr_uses::is_entity(&self.ast, f) {
            return;
        }
        if kind == OdrUseKind::Implicit {
            self.ast.odr_uses.note_implicit_site(f, loc);
        }
        let holder = self.odr_holder();
        let mut unit = self.func.as_ref().map(|s| s.decl);
        if let Some(h) = unit {
            let mut c = self.ast.decls.get(h).ctx();
            for _ in 0..256 {
                let Some(x) = c else { break };
                if self.ast.decls.get(x).kind().is_function() {
                    unit = Some(x);
                }
                c = self.ast.decls.get(x).ctx();
            }
        }
        let unit = unit.map(|u| self.ast.first(u));
        self.ast.odr_uses.note(f, loc, holder, unit, OdrUseKind::Pattern);
    }

    /// Records a pattern witness at `loc` on `d`, a variable local to the
    /// template being defined (spec/sema.md §5.2 "Pattern witnesses"):
    /// the instantiation keeps the node that names it, so each copy of
    /// `d` an instantiation declares is used (D3).
    #[cold]
    pub(crate) fn note_odr_local_pattern(&mut self, d: DeclId, loc: Loc) {
        let f = self.ast.first(d);
        if !odr_uses::is_entity(&self.ast, f) {
            return;
        }
        let holder = self.odr_holder();
        self.ast.odr_uses.note_local_pattern(f, loc, holder);
    }

    /// The kind of the mark of `d` at `loc` an instantiation makes again
    /// for a node it keeps from the template definition: `Implicit` when
    /// the definition's mark was ([`Sema::note_odr_pattern`]), else the
    /// kind of a name resolved now.
    pub(crate) fn odr_kept_kind(&self, d: DeclId, loc: Loc) -> OdrUseKind {
        if self.ast.odr_uses.is_on() && self.ast.odr_uses.is_implicit_site(self.ast.first(d), loc) {
            OdrUseKind::Implicit
        } else {
            self.odr_name_kind()
        }
    }
}
