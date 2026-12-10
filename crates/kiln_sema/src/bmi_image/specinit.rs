//! In-class initializers of static data members of class template
//! patterns as expression sections (spec/modules.md §11.11, "Forms
//! carried by WP-1344").
//!
//! The importer instantiates a specialization the unit completed while
//! it builds the records ([`super::spec`]). An instantiation made then
//! may need the value of a static data member of another specialization
//! (`template <class T, bool = (A<T>::n > 2)> struct B;` named in a
//! member of the completed class): its pattern's in-class initializer
//! has to be there, so it is carried as an expression section
//! ([`super::exprs`]) built with the member's record, as the parser sets
//! it, rather than in the image's bodies. An initializer a section
//! cannot hold stays in the bodies.
//!
//! Such a member with a placeholder type (`static constexpr auto lam =
//! [](auto x) { .. };`, a lambda never being a section, WP-5041) cannot
//! be declared by an instantiation made before the bodies: its type is
//! deduced from the initializer ([dcl.spec.auto.general]/4), and without
//! one the instantiation made it invalid, so the importer's
//! `G<int>::lam` named nothing. The reader notes each pattern variable
//! whose initializer comes with the bodies (`TexprState::pending_inits`);
//! an instantiation meanwhile declares the member as replay's does but
//! leaves its initializer, and with it the type, to
//! [`Sema::image_late_member_inits`], once the bodies are in.

use kiln_ast::{DeclId, ExprId, QualType};

use super::{Image, Payload, QRef, Res, Writer, bad, body};
use crate::Sema;

/// The `Var` record `spec` bit of an initializer that is an expression
/// section (the `VarSpec` bits stop at bit 15).
pub(super) const INIT_SECT: u32 = 1 << 31;

impl Writer<'_, '_, '_> {
    /// The expression section of initializer `e` of static data member
    /// `d` of a carried class template pattern; `None` for any other
    /// variable or an initializer a section cannot hold.
    pub(super) fn static_init_section(&mut self, d: DeclId, e: ExprId) -> Option<u32> {
        let ast = &self.s.ast;
        let member = ast.decls.get(d).ctx().is_some_and(|c| ast.decls.record(c).is_some());
        if !member || !self.dep_member(d) {
            return None;
        }
        self.texpr(e).ok()
    }
}

/// Checks the section initializer of `Var` record `i` (`payload`): a
/// section whose records and types are all before the record.
pub(super) fn validate_init_section(
    img: &Image,
    i: usize,
    payload: &Payload,
    qref_at: &dyn Fn(QRef, usize) -> bool,
) -> Res<()> {
    let Payload::Var { spec, init, .. } = payload else { return Ok(()) };
    if spec & INIT_SECT == 0 {
        return Ok(());
    }
    let Some(b) = img.texprs.get(*init as usize) else {
        return bad("bad variable initializer");
    };
    if body::section_decl_bound(b) > i {
        return bad("bad variable initializer");
    }
    body::validate_section(img, b, 0, &|q| qref_at(q, i), true)
}

/// The importer's side.
impl Sema<'_, '_> {
    /// Gives variable `v` the initializer of section `i`, now.
    pub(super) fn image_init_section(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        v: DeclId,
        i: u32,
    ) {
        if let Some(e) = self.image_record_section(img, tys, ids, i) {
            let _ = self.builder().set_var_init(v, e);
        }
    }

    /// The initializers of the members [`specinit`](self) left to after
    /// the bodies, instantiated as the class's instantiation would have
    /// (at its point of instantiation), before the unit's uses are marked
    /// (a `constexpr` function the unit used may name the member). The
    /// unit's instantiation recorded their written references, which the
    /// image carries (spec/ast.md §18.10.2): this one, part of the
    /// importer's instantiation of the class from its record, records
    /// none, as the rest of that instantiation does not. It still links
    /// the closure and call operator it instantiates to their patterns
    /// (`written_tl_patterns`), as the class's instantiation would: the
    /// importer's rows of the call operator's specializations are held by
    /// the pattern's operator (spec/ast.md §18.15.1).
    pub(super) fn image_late_member_inits(&mut self) {
        let late = std::mem::take(&mut self.image_texprs.late_inits);
        if late.is_empty() {
            return;
        }
        self.key_scope_suspend();
        let nodes = self.ast.written_refs.set_pattern_nodes(false);
        let on = self.ast.written_refs.is_on();
        self.ast.written_refs.set_on(false);
        self.image_texprs.late_patterns = on;
        for (v, poi) in late {
            if self.ast.decls.var(v).is_some_and(|x| x.init.is_none()) {
                let poi = if poi.is_valid() { poi } else { self.ast.decls.get(v).loc() };
                self.instantiate_missing_static_member_init(v, poi);
            }
        }
        self.image_texprs.late_patterns = false;
        self.ast.written_refs.set_on(on);
        self.ast.written_refs.set_pattern_nodes(nodes);
        self.key_scope_resume();
    }

    /// Builds section `i` while the records are built: the types it
    /// names first, in order, as a section cannot be built while another
    /// is (a type's own sections are built before the type).
    pub(super) fn image_record_section(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        i: u32,
    ) -> Option<ExprId> {
        let hi = std::cell::Cell::new(0u32);
        if let Some(b) = img.texprs.get(i as usize) {
            let _ = body::validate_section(
                img,
                b,
                0,
                &|q| {
                    hi.set(hi.get().max(q.ty));
                    true
                },
                true,
            );
        }
        if hi.get() > 0 {
            let _ = self.image_ty(img, tys, ids, QRef { ty: hi.get(), quals: 0 });
        }
        self.image_texpr_build(img, tys, ids, i)
    }
}
