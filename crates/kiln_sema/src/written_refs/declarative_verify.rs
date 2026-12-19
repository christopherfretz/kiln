//! Cross-checks independently recorded declarative names, qualifiers, and extents.

use kiln_ast::decl::{DeclFlags, DeclKind, FriendTarget};
use kiln_ast::decl_extents::DeclExtent;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{Nns, TypeView};
use kiln_ast::written_refs::{QualLink, REF_DEPENDENT, RefRole, Unrecorded, WrittenRefId};
use kiln_ast::{DeclId, NnsId};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;

#[derive(Clone, Copy)]
enum DeclarativeSite {
    Qualified,
    Instantiation,
    Redeclaration,
}

impl Sema<'_, '_> {
    pub(super) fn report_declarative_ref_faults(&self) {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        if !refs.is_on() || !ast.decl_extents.is_on() {
            return;
        }

        let mut by_name = FxHashMap::<Loc, Vec<WrittenRefId>>::default();
        let mut by_decl = FxHashMap::<DeclId, Vec<WrittenRefId>>::default();
        for (id, row) in refs.iter().filter(|(_, r)| r.role.supports_declared()) {
            let name = refs.name_lo(id);
            by_name.entry(name).or_default().push(id);
            if name != row.range.lo {
                by_name.entry(row.range.lo).or_default().push(id);
            }
            if let Some(d) = refs.declared(id) {
                by_decl.entry(d).or_default().push(id);
            }
        }

        let mut seen = FxHashSet::default();
        for d in ast.decls.ids() {
            let Some(nns) = ast.decl_qualifier(d) else { continue };
            let d = self.written_declarative_decl(d);
            if !seen.insert(d) {
                continue;
            }
            let decl = ast.decls.get(d);
            if matches!(
                decl.kind(),
                DeclKind::Using
                    | DeclKind::UsingEnum
                    | DeclKind::UnresolvedUsingValue
                    | DeclKind::UnresolvedUsingTypename
            ) || decl.has(DeclFlags::IMPLICIT)
            {
                continue;
            }

            let at = ast.decls.friend_form_row(d).map_or(decl.loc(), |r| r.name_loc);
            if !at.is_valid() || self.unrecorded_declarative_site(at) {
                continue;
            }
            let mut extents = ast.decl_extents.rows_of(d).peekable();
            let has_extent = extents.peek().is_some();
            let extent = extents.find(|e| e.name.lo == at);
            if !has_extent
                && (self.carried_declarative_site(at) && !by_name.contains_key(&at)
                    || self.inherited_declarative_site(d, at))
            {
                continue;
            }
            // A type-only Friend can have a location at the class key,
            // with no name field on its extent. Its row must still occur
            // inside this exact friend declaration.
            let at = if decl.kind() == DeclKind::Friend && !by_name.contains_key(&at) {
                let mut names =
                    by_decl.get(&d).into_iter().flatten().map(|&id| refs.name_lo(id)).filter(
                        |&name| {
                            ast.decl_extents.rows_of(d).any(|e| self.in_declarative_extent(name, e))
                        },
                    );
                match (names.next(), names.next()) {
                    (Some(name), None) => name,
                    (None, _) => at,
                    _ => {
                        self.declarative_ref_fault(
                            at,
                            d,
                            "multiple declarative names in the friend extent",
                        );
                        continue;
                    }
                }
            } else {
                at
            };
            if by_name.contains_key(&at) || !decl.has(DeclFlags::INVALID) {
                self.check_declarative_ref(
                    &by_name,
                    d,
                    at,
                    extent.map(|e| e.qual),
                    Some(nns),
                    DeclarativeSite::Qualified,
                );
            }
        }

        self.check_instantiation_refs(&by_name);
        self.check_unqualified_redecl_refs(&by_name);
        self.check_enclosing_extents();
    }

    /// Checks the `spec/ast.md` §18.3 invariant that every written-reference
    /// row's `enclosing` declaration lexically contains the row (never an
    /// unrelated declaration or an implicit template instantiation without
    /// source text of its own).
    fn check_enclosing_extents(&self) {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        let sm = self.diags.sm();
        for (id, r) in refs.iter() {
            let Some(enclosing) = r.enclosing else { continue };
            if enclosing == ast.tu {
                continue;
            }
            let loc = r.range.lo;
            if !loc.is_valid()
                || self.unrecorded_declarative_site(loc)
                || self.carried_declarative_site(loc)
            {
                continue;
            }
            let mut extents = ast.decl_extents.rows_of(enclosing).peekable();
            if extents.peek().is_none() {
                // An implicit template instantiation has no source text of its
                // own and can never enclose a written reference (§18.3).
                let is_implicit_inst = ast
                    .spec_info(enclosing)
                    .is_some_and(|(_, i)| i.kind == SpecKind::ImplicitInstantiation)
                    || (ast.instantiated_from(enclosing).is_some_and(|p| p != enclosing)
                        && !ast.decls.get(enclosing).has(DeclFlags::IMPLICIT));
                if is_implicit_inst {
                    let at = sm.spelling_loc(loc);
                    let msg = format!(
                        "entry {} ({}) has implicit instantiation {} as enclosing",
                        id.index(),
                        r.role.spelling(),
                        enclosing.index(),
                    );
                    self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
                    self.note_fatal();
                }
                continue;
            }
            let mut comparable = false;
            let mut contained = false;
            for extent in extents {
                if !extent.full.lo.is_valid() || !extent.full.hi.is_valid() {
                    continue;
                }
                if self.loc_in_enclosing_extent(loc, extent) {
                    contained = true;
                    break;
                }
                let exp_lo = sm.expansion_loc(extent.full.lo);
                let exp_hi = sm.expansion_span(extent.full.hi).hi;
                if sm.same_entry_distance(exp_lo, exp_hi).is_some() {
                    comparable = true;
                }
            }
            if comparable && !contained {
                let at = sm.spelling_loc(loc);
                let msg = format!(
                    "entry {} ({}) at {} lies outside enclosing declaration {}",
                    id.index(),
                    r.role.spelling(),
                    loc.to_raw(),
                    enclosing.index(),
                );
                self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
                self.note_fatal();
            }
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "position: diagnostic verifier checks physical include containment"
    )]
    fn loc_in_enclosing_extent(&self, loc: Loc, extent: &DeclExtent) -> bool {
        if self.in_declarative_extent(loc, extent) {
            return true;
        }
        let sm = self.diags.sm();
        let mut cur = sm.include_loc(sm.expansion_loc(loc));
        let mut depth = 0;
        while cur.is_valid() && depth < 64 {
            if self.in_declarative_extent(cur, extent) {
                return true;
            }
            cur = sm.include_loc(sm.expansion_loc(cur));
            depth += 1;
        }
        false
    }

    fn check_unqualified_redecl_refs(&self, by_name: &FxHashMap<Loc, Vec<WrittenRefId>>) {
        let ast = &self.ast;
        // A function or tag declared by a friend can share its written
        // site with the Friend node. The Friend owns that single name.
        let friend_names: FxHashMap<_, _> = ast
            .decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .filter_map(|friend| {
                let target = match ast.decls.friend_target(friend) {
                    FriendTarget::Decl(target) => target,
                    FriendTarget::Type { ty, owned_tag } => {
                        owned_tag.or_else(|| self.written_type_entity(ty, 0).map(|(d, _)| d))?
                    }
                };
                let extent = ast.decl_extents.get(friend)?;
                let first = ast.first(self.written_declarative_decl(target));
                Some(((first, extent.full, extent.name.lo), friend))
            })
            .collect();
        for d in ast.decls.ids() {
            let decl = ast.decls.get(d);
            if decl.has(DeclFlags::IMPLICIT)
                || decl.has(DeclFlags::INVALID)
                || !(decl.kind().is_function()
                    || matches!(
                        decl.kind(),
                        DeclKind::Var
                            | DeclKind::VarTemplateSpecialization
                            | DeclKind::VarTemplatePartialSpecialization
                            | DeclKind::CXXRecord
                            | DeclKind::ClassTemplateSpecialization
                            | DeclKind::ClassTemplatePartialSpecialization
                            | DeclKind::Enum
                            | DeclKind::TypeAlias
                            | DeclKind::Typedef
                    ))
            {
                continue;
            }
            // Templates share their extent with the written pattern, which
            // owns the reference. A declaration without an extent may be an
            // instantiation, a synthetic redeclaration or a carried one.
            let linked = ast.prev(d).is_some();
            for (i, extent) in ast.decl_extents.rows_of(d).enumerate() {
                let at = extent.name.lo;
                // An opaque enum can be written several times under the
                // same DeclId, so the later extents have no `prev` of their own.
                if !linked && i == 0
                    || extent.qual.is_valid()
                    || !at.is_valid()
                    || self.unrecorded_declarative_site(at)
                    || ast
                        .explicit_inst_qualifiers(d)
                        .any(|(directive, _)| self.at_instantiation_extent(directive, extent))
                {
                    continue;
                }
                let first = ast.first(d);
                // A class-key friend puts its name on the tag's extent.
                // Its Friend has the same full extent and no name span.
                let owner = friend_names
                    .get(&(first, extent.full, at))
                    .or_else(|| friend_names.get(&(first, extent.full, Loc::INVALID)))
                    .copied()
                    .unwrap_or(d);
                self.check_declarative_ref(
                    by_name,
                    owner,
                    at,
                    None,
                    None,
                    DeclarativeSite::Redeclaration,
                );
            }
        }
    }

    fn check_instantiation_refs(&self, by_name: &FxHashMap<Loc, Vec<WrittenRefId>>) {
        let ast = &self.ast;
        for (d, occurrences) in ast.templates.explicit_inst_qualifiers_iter() {
            for &(directive, nns) in occurrences {
                if self.unrecorded_declarative_site(directive) {
                    continue;
                }
                let mut extents = ast.redecls_of(d).flat_map(|r| {
                    ast.decl_extents
                        .rows_of(r)
                        .filter(|e| self.at_instantiation_extent(directive, e))
                        .map(move |e| (r, e))
                });
                let Some((owner, extent)) = extents.next() else {
                    let decl = ast.decls.get(d);
                    // Recovery can attach a directive to an implicitly
                    // declared special member while rejecting its declarator.
                    if !self.carried_declarative_site(directive)
                        && !decl.has(DeclFlags::INVALID)
                        && !decl.has(DeclFlags::IMPLICIT)
                    {
                        self.declarative_ref_fault(
                            directive,
                            d,
                            "no explicit-instantiation extent",
                        );
                    }
                    continue;
                };
                if extents.next().is_some() {
                    self.declarative_ref_fault(
                        directive,
                        owner,
                        "multiple explicit-instantiation extents",
                    );
                    continue;
                }
                self.check_declarative_ref(
                    by_name,
                    owner,
                    extent.name.lo,
                    Some(extent.qual),
                    nns,
                    DeclarativeSite::Instantiation,
                );
            }
        }
    }

    fn written_declarative_decl(&self, decl: DeclId) -> DeclId {
        self.ast.template_info(decl).and_then(|i| i.pattern).unwrap_or(decl)
    }

    fn inherited_declarative_site(&self, decl: DeclId, at: Loc) -> bool {
        let ast = &self.ast;
        if ast.instantiated_from(decl).is_some_and(|p| p != decl && ast.decls.get(p).loc() == at) {
            return true;
        }
        let node = ast.decls.get(decl);
        // Substitution of a type friend calls the regular friend action,
        // which records the substituted qualifier. The copy has no
        // declaration extent or own template link. Only its owner shows
        // that it was synthesized during class instantiation.
        node.kind() == DeclKind::Friend
            && node.ctx().is_some_and(|owner| {
                ast.instantiated_from(owner).is_some_and(|p| p != owner)
                    || ast.spec_info(owner).is_some_and(|(_, i)| {
                        matches!(
                            i.kind,
                            SpecKind::ImplicitInstantiation
                                | SpecKind::ExplicitInstantiationDeclaration
                                | SpecKind::ExplicitInstantiationDefinition
                        )
                    })
            })
    }

    fn at_instantiation_extent(&self, directive: Loc, extent: &DeclExtent) -> bool {
        if !extent.name.lo.is_valid() {
            return false;
        }
        let sm = self.diags.sm();
        extent.full.lo == directive
            || (sm.same_entry_distance(extent.full.lo, directive).is_some()
                && sm.same_entry_distance(directive, extent.name.lo).is_some_and(|n| n != 0))
    }

    fn in_declarative_extent(&self, name: Loc, extent: &DeclExtent) -> bool {
        let sm = self.diags.sm();
        if sm.same_entry_distance(extent.full.lo, name).is_some()
            && sm.same_entry_distance(name, extent.full.hi).is_some_and(|n| n != 0)
        {
            return true;
        }
        let name = sm.expansion_loc(name);
        sm.same_entry_distance(sm.expansion_loc(extent.full.lo), name).is_some()
            && sm
                .same_entry_distance(name, sm.expansion_span(extent.full.hi).hi)
                .is_some_and(|n| n != 0)
    }

    /// An image or snapshot can carry the declaration and qualifier without
    /// the optional written-reference and extent tables used by this check.
    fn carried_declarative_site(&self, at: Loc) -> bool {
        let sm = self.diags.sm();
        sm.is_snapshot_prefix_loc(sm.expansion_loc(at))
            || sm.entry_bounds(at).is_some_and(|(base, _)| sm.is_partial_entry(base))
    }

    fn unrecorded_declarative_site(&self, at: Loc) -> bool {
        let sm = self.diags.sm();
        let outer = sm.expansion_loc(at);
        self.ast.written_refs.unrecorded().iter().any(|gap| match gap {
            Unrecorded::Prefix { .. } => sm.is_snapshot_prefix_loc(outer),
            Unrecorded::Module { files, .. } => {
                sm.entry_bounds(at).is_some_and(|(base, _)| sm.is_partial_entry(base))
                    && sm.offset_of(outer).is_some_and(|(f, _)| files.contains(&f))
            }
            _ => false,
        })
    }

    fn check_declarative_ref(
        &self,
        by_name: &FxHashMap<Loc, Vec<WrittenRefId>>,
        decl: DeclId,
        name: Loc,
        qual_start: Option<Loc>,
        nns: Option<NnsId>,
        site: DeclarativeSite,
    ) {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        let rows = by_name.get(&name).map_or(&[][..], Vec::as_slice);
        let [id] = rows else {
            let msg =
                format!("expected exactly one declarative row at the name, found {}", rows.len());
            self.declarative_ref_fault(name, decl, &msg);
            return;
        };
        let r = refs.get(*id);
        let owner = refs.declared(*id);
        let correct_owner = owner.is_some_and(|d| match site {
            DeclarativeSite::Redeclaration => d == decl,
            DeclarativeSite::Instantiation => {
                r.role == RefRole::SpecTarget && self.written_declarative_decl(d) == decl
            }
            DeclarativeSite::Qualified => {
                let d = self.written_declarative_decl(d);
                d == decl
                    || (ast.decls.get(d).kind() == DeclKind::Friend
                        && matches!(
                            ast.decls.friend_target(d),
                            FriendTarget::Decl(target)
                                if self.written_declarative_decl(target) == decl
                        ))
            }
        });
        if !correct_owner {
            let msg =
                format!("{} row has the wrong written declaration ({owner:?})", r.role.spelling());
            self.declarative_ref_fault(name, decl, &msg);
        }
        if !self.declarative_qualifier_matches(*id, nns) {
            self.declarative_ref_fault(name, decl, "wrong last nested-name-specifier component");
        } else if let Some(start) = qual_start.filter(|start| start.is_valid())
            && refs.qualified_lo(*id) != start
        {
            self.declarative_ref_fault(
                name,
                decl,
                "qualifier links to a different source occurrence",
            );
        }
    }

    fn declarative_qualifier_matches(&self, id: WrittenRefId, nns: Option<NnsId>) -> bool {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        let link = refs.get(id).qualifier.link();
        let Some(nns) = nns else { return link == QualLink::None };
        let nns = ast.types.nns_view(nns);
        match nns {
            Nns::Global => return link == QualLink::Global,
            Nns::Splice(_) => return link == QualLink::Specifier,
            Nns::Type { ty, .. }
                if matches!(ast.types.view(ty.ty()), TypeView::Decltype { .. }) =>
            {
                return link == QualLink::Specifier;
            }
            _ => {}
        }
        let QualLink::Entry(component) = link else { return false };
        let component = refs.get(component);
        if component.role != RefRole::Nns {
            return false;
        }
        match nns {
            Nns::Namespace { ns, .. } | Nns::NamespaceAlias { alias: ns, .. } => {
                component.entity.is_some_and(|d| ast.first(d) == ast.first(ns))
            }
            Nns::Type { ty, .. } => {
                if let Some((decl, _)) = self.written_type_entity(ty, 0) {
                    let key = |d| ast.first(self.written_declarative_decl(ast.strip_shadow(d)));
                    component.entity.is_some_and(|d| key(d) == key(decl))
                } else {
                    component.entity.is_none()
                        && ast.types.is_dependent(ty)
                        && component.flags & REF_DEPENDENT != 0
                }
            }
            Nns::Identifier { name, .. } => {
                component.entity.is_none()
                    && component.flags & REF_DEPENDENT != 0
                    && self.declarative_identifier(component.range.lo) == Some(name)
            }
            Nns::Global | Nns::Splice(_) => unreachable!("specifier links handled above"),
        }
    }

    fn declarative_identifier(&self, at: Loc) -> Option<kiln_source::symbol::Symbol> {
        let sm = self.diags.sm();
        let at = sm.spelling_loc(at);
        let (file, offset) = sm.offset_of(at)?;
        let text = sm.text(file);
        if !text.is_char_boundary(offset as usize) {
            return None;
        }
        let (base, _) = sm.entry_bounds(at)?;
        let opts = self.lex_opts.unwrap_or_default();
        let token = kiln_lex::Lexer::new_in_range(
            sm,
            self.ast.symbols(),
            file,
            offset..text.len() as u32,
            base,
            opts,
        )
        .next();
        match token.kind {
            kiln_lex::TokKind::Identifier(name) => Some(name),
            _ => None,
        }
    }

    fn declarative_ref_fault(&self, at: Loc, d: DeclId, fault: &str) {
        let sm = self.diags.sm();
        let at = sm.spelling_loc(at);
        let msg = format!("declared {} at {}: {fault}", d.index(), at.to_raw());
        self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
        self.note_fatal();
    }
}
