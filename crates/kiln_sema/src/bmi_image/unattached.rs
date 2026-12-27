//! The declarations that only an unattached written name reaches
//! (spec/ast.md §18.8, WP-6602).
//!
//! The type-id of `preferred_type` is parsed and its names are entries,
//! but sema keeps no attribute, so no type or expression of the unit holds
//! what it names. A specialization, a member of one or a closure that the
//! argument alone makes (`preferred_type(W<X>::type)`) is written when
//! something carried names it, and here only the entry does. It is written
//! for the entry, as for a name in a body.

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclFlags, DefinitionBits};
use kiln_ast::templates::{SpecKind, is_template_kind};
use kiln_ast::written_refs::{AdlSetId, RouteKind, RouteSetId, UnattachedRows, WrittenRefs};
use kiln_source::Loc;

use super::{W, Writer};

/// The declarations of ADL set `s`.
fn adl_decls(t: &WrittenRefs, s: AdlSetId, out: &mut Vec<DeclId>) {
    let set = t.adl_set_of(s);
    out.extend(set.namespaces().iter().chain(set.classes()).chain(set.enums()));
    out.extend(set.bringers_raw());
}

/// The declarations of route set `s` that can be members of a
/// specialization or a closure.
fn route_decls(t: &WrittenRefs, s: RouteSetId, out: &mut Vec<DeclId>) {
    for r in t.routes_of(s) {
        out.push(r.found);
        match r.kind {
            RouteKind::Ordinary { scope, .. } => out.push(scope),
            RouteKind::AdlFriend { class } | RouteKind::Member { class } => out.push(class),
            RouteKind::Qualified { .. } | RouteKind::AdlNamespace { .. } => {}
        }
    }
}

impl Writer<'_, '_, '_> {
    /// Writes what the rows of the unattached regions name and no record
    /// has yet. Before the steps that finish the specializations and walk
    /// the bodies, as for one a declaration names. One the image cannot
    /// carry is left to [`Writer::refs_section`], which then refuses the
    /// image.
    pub(super) fn unattached_decls(&mut self) -> W<()> {
        let s = self.s;
        let t = &s.ast.written_refs;
        // The declaration around a name first: a closure is written
        // before the names in it.
        let mut named: Vec<DeclId> = Vec::new();
        let mut keyed: Vec<DeclId> = Vec::new();
        for rows in t.unattached() {
            for i in rows.entries.0..rows.entries.1 {
                let Some((id, r)) = t.entry_id_at(i as usize) else { break };
                named.extend([r.enclosing, r.entity, r.found, t.declared(id)].iter().flatten());
                if let Some(set) = t.adl_set_id(id) {
                    adl_decls(t, set, &mut named);
                }
                if let Some(set) = t.route_set_id(id) {
                    route_decls(t, set, &mut named);
                }
            }
            for (_, r) in t.specs_in(rows.specs) {
                // Only of a substitution keyed by a template: the importer
                // makes the rows of an instantiation itself, or has them
                // with the complete class (`Writer::rows_from_image`).
                if is_template_kind(s.kind_of(r.spec)) || s.ast.described_template(r.spec).is_some()
                {
                    keyed.extend([r.naming_class, r.entity, r.found].iter().flatten());
                    if let Some(set) = r.adl {
                        adl_decls(t, set, &mut named);
                    }
                    if let Some(set) = r.routes {
                        route_decls(t, set, &mut named);
                    }
                }
            }
            for (id, r) in t.token_less_entries() {
                let i = id.index() as u32;
                if (rows.token_less.0..rows.token_less.1).contains(&i) {
                    named.extend([r.spec, r.entity, r.found].iter().flatten());
                    if let Some(set) = r.adl {
                        adl_decls(t, set, &mut named);
                    }
                    if let Some(set) = r.routes {
                        route_decls(t, set, &mut named);
                    }
                }
            }
        }
        for &d in named.iter().chain(&keyed) {
            if self.ref_word(d).is_none() {
                self.unattached_decl(d);
            }
        }
        // `ref_specs` leaves out a row it has no word for, and nobody makes
        // these again.
        if keyed.iter().any(|&d| self.ref_word(d).is_none()) {
            return Err("a written name of a declaration the image does not carry");
        }
        for rows in t.unattached() {
            self.completed_in(rows)?;
        }
        Ok(())
    }

    /// Writes the class specializations that a region completed, named by
    /// a row or not (`sizeof(W<X>)`; any, when nothing is recorded):
    /// completed by the importer's own use instead, one would have the
    /// importer's friends. One completed in the region's own text has to
    /// be carried. Of the others, some come with it (a base, which the
    /// importer completes the same way) and some do not (what an alias or
    /// a default argument names), so one that cannot be carried is a
    /// reason to refuse the image only when it has friends.
    fn completed_in(&mut self, rows: &UnattachedRows) -> W<()> {
        let s = self.s;
        let sm = s.diags.sm();
        let at = |l: Loc| sm.expansion_loc(l);
        let text = at(rows.text.0)..=at(rows.text.1);
        for i in rows.decls.0..rows.decls.1 {
            let d = DeclId::new(i);
            let complete = s.ast.decls.record(d).is_some_and(|r| {
                r.defn.contains(DefinitionBits::COMPLETE)
                    && !s.ast.decls.get(d).has(DeclFlags::INVALID)
            });
            if complete
                && !self.recs.contains_key(&d)
                && let Some((_, si)) = s.ast.spec_info(d)
                && si.kind == SpecKind::ImplicitInstantiation
            {
                if text.contains(&at(si.point_of_instantiation)) {
                    self.spec_rec(d)?;
                } else {
                    self.unattached_decl(d);
                    if self.ref_word(d).is_none() && s.ast.decls.cold.friends.get(d).is_some() {
                        return Err("a friend of a specialization the image does not carry");
                    }
                }
            }
        }
        Ok(())
    }

    /// Writes `d` if it is one that a use writes, as [`Writer::dref`] does
    /// for a name in a body; drops what a refusal had written.
    fn unattached_decl(&mut self, d: DeclId) {
        let (before, complete) = (self.marks(), self.complete_specs.len());
        if self.on_use(d).is_err() {
            self.rollback(before);
            self.complete_specs.truncate(complete);
        }
    }

    fn on_use(&mut self, d: DeclId) -> W<Option<u32>> {
        if let Some(r) = self.lazy_ref(d)? {
            return Ok(Some(r));
        }
        if let Some(r) = self.spec_rec(d)? {
            return Ok(Some(r));
        }
        if let Some(r) = self.member_rec(d)? {
            return Ok(Some(r));
        }
        if let Some(r) = self.global_op_stub(d)? {
            return Ok(Some(r));
        }
        Ok(self.va_member(d).or_else(|| self.implicit_member_now(d)))
    }
}
