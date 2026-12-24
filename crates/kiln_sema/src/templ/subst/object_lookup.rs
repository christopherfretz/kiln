//! Records what the object's class of an instantiated member access says
//! about the first name of its qualifier (spec/ast.md §18.16.10, WP-5770).
//!
//! The answer is [`crate::Sema::lookup_substituted_object_qualifier`]'s, the
//! lookup the instantiation itself acts on, asked once the access is formed
//! and has completed the class ([expr.ref]/4). Recording completes nothing,
//! diagnoses nothing and changes no binding.

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::NnsId;
use kiln_ast::templates::is_template_kind;
use kiln_ast::types::Nns;
use kiln_ast::written_refs::{
    ObjectClass, ObjectLookup, ObjectLookupGaps, ObjectLookupOutcome, ObjectSiteForm, WrittenRefId,
};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::{SubstResult, Substituter};
use crate::class::ObjectClassQualifier;

/// The substituted object of a member access whose qualifier starts with a
/// site.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SiteObject {
    base: ExprId,
    arrow: bool,
}

impl Substituter<'_, '_, '_> {
    /// Forms pattern member access `e`, whose member name is at `loc`, with
    /// `form` and records what its object's class says about the first name
    /// of its qualifier. One lookup in an empty map when nothing is recorded.
    pub(super) fn with_object_lookup(
        &mut self,
        e: ExprId,
        loc: Loc,
        form: impl FnOnce(&mut Self) -> SubstResult<ExprId>,
    ) -> SubstResult<ExprId> {
        let Some(site) = self.sema.ast.written_refs.object_site_at(loc) else {
            return form(self);
        };
        // An access nested in the template arguments of `e` has its own.
        let around = self.site_object.take();
        let r = form(self);
        if let Some(object) = std::mem::replace(&mut self.site_object, around) {
            self.note_object_lookup(site, e, object);
        }
        r
    }

    /// `base` is the substituted object of the member access being formed.
    #[inline]
    pub(super) fn note_site_object(&mut self, loc: Loc, base: ExprId, arrow: bool) {
        if self.sema.ast.written_refs.object_site_at(loc).is_some() {
            self.site_object = Some(SiteObject { base, arrow });
        }
    }

    fn note_object_lookup(&mut self, site: WrittenRefId, e: ExprId, object: SiteObject) {
        use ObjectLookupOutcome as O;
        let bt = self.sema.ety(object.base);
        let t = &self.sema.ast.types;
        if t.is_dependent(bt) || self.sema.is_err_expr(object.base) {
            // Still dependent: a later instantiation forms the access again.
            return;
        }
        let rooted = self
            .sema
            .ast
            .written_refs
            .object_site(site)
            .is_some_and(|s| s.form == ObjectSiteForm::Rooted);
        // The class of `x->m` through `operator->` is not known here.
        let obj = if object.arrow { t.pointee(bt) } else { Some(bt) };
        let Some(obj) = obj else { return self.note_object_gap(site) };
        let Some(rec) = t.as_record(obj) else {
            // Only a class has members to look the name up in.
            let outcome = if rooted { O::NotLookedUp } else { O::NotFound };
            return self.note_object_row(site, ObjectClass::NoClass, outcome, None);
        };
        let class = ObjectClass::Known(self.sema.ast.definition(rec).unwrap_or(rec));
        if rooted {
            return self.note_object_row(site, class, O::NotLookedUp, None);
        }
        let Some((root, name)) = self.pattern_first_name(e) else {
            return self.note_object_gap(site);
        };
        let (outcome, entity) = match self.sema.lookup_substituted_object_qualifier(obj, name) {
            ObjectClassQualifier::NotFound => (O::NotFound, None),
            ObjectClassQualifier::Found { entity, .. } => {
                (self.definition_names(root, entity), Some(entity))
            }
            ObjectClassQualifier::Ambiguous(_) => (O::Ambiguous, None),
            ObjectClassQualifier::NotKnown => return self.note_object_gap(site),
        };
        self.note_object_row(site, class, outcome, entity);
    }

    fn note_object_gap(&mut self, site: WrittenRefId) {
        self.sema.ast.written_refs.note_object_lookup_gap(site, ObjectLookupGaps::NOT_KNOWN);
    }

    fn note_object_row(
        &mut self,
        site: WrittenRefId,
        class: ObjectClass,
        outcome: ObjectLookupOutcome,
        entity: Option<DeclId>,
    ) {
        // A row keyed by a template (an alias, a default argument, a
        // signature substituted for deduction) names no specialization.
        let spec = match self.sema.written_spec_row() {
            Some((spec, None)) if !is_template_kind(self.sema.kind_of(spec)) => Some(spec),
            _ => None,
        };
        let refs = &mut self.sema.ast.written_refs;
        match spec {
            Some(spec) => {
                refs.note_object_lookup(site, ObjectLookup { spec, class, outcome, entity });
            }
            None => refs.note_object_lookup_gap(site, ObjectLookupGaps::NO_SPECIALIZATION),
        }
    }

    /// The first component of the qualifier of pattern member access `e` as
    /// the definition has it, and its name. `None` for a component that is
    /// no plain name.
    fn pattern_first_name(&self, e: ExprId) -> Option<(NnsId, Symbol)> {
        let ast = &self.sema.ast;
        let mut root = match ast.exprs.get(e).kind() {
            ExprKind::MemberExpr => ast
                .exprs
                .decl_ref_extra(e)
                .and_then(|x| x.qualifier)
                .or_else(|| self.sema.ovl.members.get(&e).and_then(|m| m.nns))?,
            _ => ast.templates.expr_nns.get(e).copied()?,
        };
        while let Some(p) = ast.types.nns_prefix(root) {
            root = p;
        }
        let name = match ast.types.nns_view(root) {
            Nns::Identifier { name, .. } => name,
            _ => self.sema.nns_component_name(root)?,
        };
        Some((root, name))
    }

    /// Whether `c`, found in the object's class, is what the definition
    /// context found for `root`.
    fn definition_names(&self, root: NnsId, c: DeclId) -> ObjectLookupOutcome {
        use ObjectLookupOutcome as O;
        let ast = &self.sema.ast;
        let class = |ty: QualType| ast.types.as_record(ty).or_else(|| ast.types.as_enum(ty));
        let was = match ast.types.nns_view(root) {
            // Looked up at the definition and not found.
            Nns::Identifier { .. } => return O::Different,
            Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => ns,
            Nns::Type { ty, .. } => match class(ty) {
                Some(r) => r,
                None => return O::Undecided,
            },
            _ => return O::Undecided,
        };
        let (was, c) = (ast.first(was), ast.first(c));
        if was == c {
            return O::Same;
        }
        if self.sema.kind_of(was) == DeclKind::Namespace
            || !self.sema.is_dependent_type(self.sema.tag_type(was))
        {
            return O::Different;
        }
        // The definition's name is a templated class: in this
        // specialization the one of it the instantiated code is in.
        let own = ast.spec_info(c).is_some_and(|(_, i)| {
            self.sema.spec_pattern_class(c, i.template).is_some_and(|p| ast.first(p) == was)
        });
        if own && self.sema.encloses(c, self.sema.ctx) { O::Same } else { O::Undecided }
    }
}
