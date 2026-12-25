//! The written references of the operand of `^^` ([expr.reflect];
//! spec/ast.md §18.4.1): one entry for the operand's last name, equal to
//! the entry the same name gets without `^^` in the same scope. The
//! `CXXReflectExpr` holds the entity, not a name expression, so what the
//! operand's lookup found is handed over here.

use super::{DeclName, MeasuredName, Target};
use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{
    QualLink, REF_DEPENDENT, RefQualifier, RefRole, TemplateIdRecognitionId, WrittenRefId,
};
use kiln_ast::{DeclId, ExprId, NnsId, QualType};
use kiln_source::Loc;

use crate::Sema;
use crate::lookup::{DtorTypeLookup, Found, LookupKind, WalkProvenance};
use crate::using::Qualifier;

/// The last name of a `^^` operand as the parser read it: where it is
/// written, measured when its last token was consumed, and the link to
/// the qualifier before it. `None` everywhere when written references are
/// off, and at instantiation.
#[derive(Clone, Copy, Debug)]
pub struct ReflectName {
    /// Where the name is written ([`Sema::measure_written_name`]).
    pub at: MeasuredName,
    /// The qualifier entry before the name.
    pub q: RefQualifier,
}

impl Sema<'_, '_> {
    /// The lookup of a `^^` operand's name, with its walk when `written`
    /// asks for an entry (the operand's own lookup supplies the routes;
    /// no second one runs).
    #[inline]
    pub(crate) fn lookup_reflect_name(
        &self,
        qual: Option<Qualifier>,
        name: DeclName,
        written: Option<ReflectName>,
    ) -> (Found, Option<WalkProvenance>) {
        match qual {
            Some(q) if written.is_some() => self.lookup_qualified_expr_name(q.ctx, name),
            Some(q) => (self.lookup_qualified_dn(q.ctx, name, LookupKind::Ordinary), None),
            None if written.is_some() => {
                let (f, p) = self.lookup_name_provenance(name, LookupKind::Ordinary);
                (f, Some(p))
            }
            None => (self.lookup_name_dn(name, LookupKind::Ordinary), None),
        }
    }

    /// `^^` names `target`, which reads its declaration as any other use of
    /// the name does ([`Sema::probe_named_extent`]; spec/ast.md §18.14.11).
    /// A class template has no other reader here: `^^C` forms no
    /// specialization, whose name would read the template's head.
    pub(crate) fn probe_reflect_operand(&mut self, target: Target) {
        if let Target::Decl(d, _) = target {
            if self.kind_of(d) == DeclKind::ClassTemplate {
                self.note_class_template_head_bit(d);
            } else {
                self.probe_named_extent(d);
            }
        }
    }

    /// Marks entry `id` as the name of a `^^` operand (spec/ast.md §18.4.1).
    pub fn mark_reflect_operand(&mut self, id: Option<WrittenRefId>) -> Option<WrittenRefId> {
        self.ast.written_refs.set_reflect_operand(id?);
        id
    }

    /// Records the operand name `written` of the reflection `r`, which
    /// names `target`; `walk` is the walk of the lookup that found it.
    pub(crate) fn note_written_reflect_target(
        &mut self,
        r: ExprId,
        written: Option<ReflectName>,
        target: Target,
        walk: Option<WalkProvenance>,
        nns: Option<NnsId>,
    ) -> Option<WrittenRefId> {
        if written.is_some() {
            self.probe_reflect_operand(target);
        }
        let id = self.push_written_reflect_target(r, written, target, walk, nns);
        self.mark_reflect_operand(id)
    }

    fn push_written_reflect_target(
        &mut self,
        r: ExprId,
        written: Option<ReflectName>,
        target: Target,
        walk: Option<WalkProvenance>,
        nns: Option<NnsId>,
    ) -> Option<WrittenRefId> {
        let ReflectName { at, q } = written?;
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return None;
        }
        let Target::Decl(d, found) = target else {
            // A dependent operand is keyed by its own node, which the
            // substituter rebuilds.
            let e = if let Target::Dependent(x) = target { x } else { r };
            self.note_expr_walk_prov(e, walk);
            let id =
                self.note_written_name_target(Some(e), target, None, at, RefRole::Expr, q, false);
            self.written_walk_prov.exprs.remove(&e);
            return id;
        };
        let found = found.filter(|&f| f != d);
        match self.kind_of(d) {
            DeclKind::Namespace | DeclKind::NamespaceAlias => {
                match self.note_written_nns_decl(at.written, Some(d), q).link() {
                    QualLink::Entry(id) => Some(id),
                    _ => None,
                }
            }
            DeclKind::ClassTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::TemplateTemplateParm => {
                self.push_written_ref_at(at, Some(d), found, RefRole::Template, q, 0)
            }
            DeclKind::Concept => {
                self.note_written_decl_name_at(at, Some(d), RefRole::Concept, q, false)
            }
            DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::CXXRecord
            | DeclKind::Enum
            | DeclKind::TemplateTypeParm => {
                self.push_written_ref_at(at, Some(d), found, RefRole::Type, q, 0)
            }
            _ => {
                self.note_expr_walk_prov(r, walk);
                let id = self.note_written_name_target(
                    Some(r),
                    target,
                    None,
                    at,
                    RefRole::Expr,
                    q,
                    false,
                );
                self.written_walk_prov.exprs.remove(&r);
                // `^^X::a` in `X`'s own template: the qualifier names the
                // current instantiation, which `r` does not hold.
                if let Some(id) = id
                    && self.in_template()
                    && nns.is_some_and(|n| self.is_current_inst_nns(n))
                {
                    self.ast.written_refs.set_would_be_dependent(id);
                }
                id
            }
        }
    }

    /// Records the operand name `written`, which the expression `e` names
    /// (a template-id's overload set or variable, before `^^` resolves
    /// it), linked with its template-id recognition record `tid`.
    pub fn note_written_reflect_expr(
        &mut self,
        e: ExprId,
        written: Option<ReflectName>,
        tid: Option<TemplateIdRecognitionId>,
    ) {
        let Some(ReflectName { at, q }) = written else { return };
        let id = self.note_written_name(Some(e), at, RefRole::Expr, q, false);
        if let Some(id) = self.mark_reflect_operand(id) {
            self.link_template_id_expr_entry(tid, id, Some(e));
        }
    }

    /// Records the operand name `written` that names no single entity
    /// (`^^S::S`): the entry is unresolved.
    pub fn note_written_reflect_unresolved(&mut self, written: Option<ReflectName>) {
        if let Some(ReflectName { at, q }) = written {
            let id = self.note_written_decl_name_at(at, None, RefRole::Expr, q, false);
            self.mark_reflect_operand(id);
        }
    }

    /// Records the type-name of the destructor name `written` beside its
    /// entry `id`: `lookup` says what it names and where it was found.
    pub(crate) fn note_written_reflect_dtor_type(
        &mut self,
        id: Option<WrittenRefId>,
        written: Option<ReflectName>,
        lookup: DtorTypeLookup,
        tilde: Loc,
    ) {
        let (Some(id), Some(ReflectName { at, q })) = (id, written) else { return };
        self.ast.written_refs.set_tilde(id, tilde);
        self.push_written_dtor_type(lookup.destroyed, Some(lookup), false, id, at, q, tilde);
    }

    /// The one entity `found` holds for a `^^` operand, and what lookup
    /// found; several, or none, are unresolved ([expr.reflect]/7).
    pub(crate) fn reflect_target(&self, found: &Found, decls: &[DeclId]) -> Target {
        match *decls {
            [d] => {
                let shadow =
                    found.found.iter().copied().find(|&f| f != d && self.ast.strip_shadow(f) != f);
                // A member of an anonymous union outside a class is named
                // itself, not through its `IndirectField`.
                let in_class = |c| crate::overload::adl::is_class_kind(self.kind_of(c));
                let d = if self.ast.decls.get(d).ctx().is_some_and(in_class) {
                    d
                } else {
                    self.unwrap_indirect_field(d)
                };
                Target::Decl(d, shadow)
            }
            _ => Target::Unresolved,
        }
    }

    /// The operand `e` of `^^` (the node of a dependent operand in the
    /// pattern) was rebuilt as the reflection `r`, whose name names
    /// `target` with qualifier `nns` in the current specialization: its
    /// per-specialization entry (spec/ast.md §18.9.4), as the same name
    /// without `^^` gets it ([`Self::note_written_spec_expr`]).
    pub(crate) fn note_written_spec_reflect(
        &mut self,
        e: ExprId,
        r: ExprId,
        target: Target,
        nns: Option<NnsId>,
        carry_mark: crate::written_specs::CarryLookupMark,
    ) -> bool {
        if let Target::Dependent(x) = target {
            return self.note_written_spec_expr(e, x, nns, carry_mark);
        }
        let node = kiln_ast::written_refs::PatternNode::Expr(e);
        let Some(w) = self.ast.written_refs.pattern_entry(node) else {
            self.maybe_note_expr_spec_miss(e, Some(r));
            return false;
        };
        // `e` is a `DependentScopeDeclRefExpr`, whose entry is dependent
        // (`act_on_reflect_dependent`): no operand resolved in the pattern
        // gets here.
        debug_assert!(self.ast.written_refs.get(w).flags & REF_DEPENDENT != 0);
        // A substitution failure names nothing (§18.9.3), whatever the name
        // found; a failed attempt's row says what that was (§18.14.12).
        let target = if self.inst.stack.is_sfinae() && self.is_err_expr(r) {
            match target {
                Target::Decl(d, shadow) if self.in_failed_attempt_scope() => {
                    self.note_last_found(r, shadow.unwrap_or(d));
                }
                _ => {}
            }
            Target::Unresolved
        } else {
            target
        };
        self.probe_reflect_operand(target);
        self.note_written_spec_target(w, e, r, target, nns, nns, carry_mark)
    }

    /// The destroyed type of a destructor name `~C` in a `^^` operand,
    /// with where its type-name was found: in the qualifier's class
    /// (`found` is that lookup), or by unqualified lookup.
    pub(crate) fn reflect_dtor_lookup(
        &self,
        destroyed: QualType,
        d: DeclId,
        found: &Found,
        in_class: bool,
    ) -> DtorTypeLookup {
        use crate::lookup::DtorLookupOrigin;
        let origin = if in_class { DtorLookupOrigin::InQual } else { DtorLookupOrigin::Lexical };
        DtorTypeLookup { destroyed, shadow: self.found_using_shadow(found, d), origin }
    }
}
