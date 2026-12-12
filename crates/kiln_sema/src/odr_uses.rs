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
    /// sites (`Recursive`). An odr kind on a specialization, or on a
    /// member of one, is also recorded on the end of its
    /// `instantiated_from` chain as `ViaSpecialization`.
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
        let p = odr_uses::pattern_end(&self.ast, f);
        if p != f {
            self.ast.odr_uses.note(p, loc, holder, None, OdrUseKind::ViaSpecialization);
        }
    }

    /// Records a pattern witness: `d` is named at `loc` in a
    /// potentially-evaluated position of a template definition, outside a
    /// statement known to be discarded (spec/sema.md §5.2 "Pattern
    /// witnesses"). The instantiation unit is the outermost function
    /// enclosing the naming (a local class member or a closure's call
    /// operator counts with the function that contains it); `None` in a
    /// template-head or at class scope.
    #[cold]
    pub(crate) fn note_odr_pattern(&mut self, d: DeclId, loc: Loc) {
        let f = self.ast.first(d);
        if !odr_uses::is_entity(&self.ast, f) {
            return;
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
}
