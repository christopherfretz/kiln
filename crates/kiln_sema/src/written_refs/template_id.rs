//! Sema-side capture and recording of per-written template-id recognition
//! records (`spec/ast.md` §18.18).
//!
//! All entry points check [`Sema::records_template_id_recognitions`] first
//! (`written_ref_keys` on and outside any instantiation frame), so keys-off
//! parses do zero extra work and allocate nothing.
//!
//! Capture reuses the parser's existing name classification (`NameClass` or
//! resolved template `DeclId`) rather than running a second provenance lookup;
//! visibility routes (`RouteSetId`) and injected-class-name provenance are
//! inherited in O(1) from the linked [`WrittenRefId`] once recorded.

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::DeclName;
use kiln_ast::templates::TtpKind;
use kiln_ast::written_refs::{
    AssumedTemplateLookup, QualPath, REF_DEPENDENT, ROUTES_COMPLETE, RefLookup, Route, RouteKind,
    TemplateDeclKind, TemplateIdContext, TemplateIdRecognition, TemplateIdRecognitionBasis,
    TemplateIdRecognitionId, WrittenRefId,
};
use kiln_ast::{DeclId, ExprId};
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::decl::NameClass;

/// Parse-time template-id recognition captured before parsing the
/// template-argument-list (which may contain nested template-ids).
///
/// Stack-allocated (`Copy`) with zero heap allocation on the hot path.
#[derive(Clone, Copy, Debug)]
pub struct TemplateIdCapture {
    pub(crate) basis: TemplateIdRecognitionBasis,
    pub(crate) found_template: Option<DeclId>,
}

impl TemplateIdCapture {
    #[inline]
    const fn fixed(basis: TemplateIdRecognitionBasis) -> Self {
        Self { basis, found_template: None }
    }
}

/// Site metadata recorded once the template-argument-list finishes.
#[derive(Clone, Copy, Debug)]
pub struct TemplateIdRecordSite {
    /// Written template name (`None` for splice template-ids).
    pub name: Option<DeclName>,
    /// Written span of the template name token(s).
    pub name_span: Span,
    /// Source location of `<`.
    pub langle: Loc,
    /// Source location of matching `>`.
    pub rangle: Loc,
    /// Syntactic context in which the template-id was parsed.
    pub context: TemplateIdContext,
    /// Bitflags (`TID_*`).
    pub flags: u8,
}

impl Sema<'_, '_> {
    /// Whether this parse is recording keys-only template-id recognition
    /// records (`written_ref_keys` on and not inside a template instantiation).
    #[inline]
    #[must_use]
    pub fn records_template_id_recognitions(&self) -> bool {
        self.ast.written_refs.subst_keys_on() && self.inst.stack.is_empty()
    }

    /// Captures a fixed recognition basis (such as `ExplicitTemplateKeyword`,
    /// `SpliceTemplate`, `DependentMember`, or `ErrorRecovery`) with zero
    /// lookup overhead.
    #[inline]
    #[must_use]
    pub fn capture_template_id_fixed(
        &self,
        basis: TemplateIdRecognitionBasis,
    ) -> Option<TemplateIdCapture> {
        self.records_template_id_recognitions().then_some(TemplateIdCapture::fixed(basis))
    }

    /// Captures the parse-time recognition basis directly from the parser's
    /// already-computed [`NameClass`] without running any additional lookup or
    /// route walk.
    #[must_use]
    pub fn capture_template_id_from_class(
        &self,
        class: NameClass,
        qual: Option<DeclId>,
        template_kw: Option<Loc>,
    ) -> Option<TemplateIdCapture> {
        if !self.records_template_id_recognitions() {
            return None;
        }
        if let Some(keyword_loc) = template_kw {
            return Some(TemplateIdCapture::fixed(
                TemplateIdRecognitionBasis::ExplicitTemplateKeyword { keyword_loc },
            ));
        }
        let qual_resolved = qual.map(|q| self.type_name_qualifier(q));
        if let Some(q) = qual_resolved {
            if let Some(owner_template) = self.known_template_qualifier(q) {
                let kind =
                    self.template_decl_kind_of_class(class).unwrap_or(TemplateDeclKind::Class);
                return Some(TemplateIdCapture::fixed(
                    TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate {
                        owner_template: self.ast.first(owner_template),
                        kind,
                    },
                ));
            }
            if self.is_dependent_ctx(q) || self.is_unentered_dependent_member_qualifier(q) {
                return Some(TemplateIdCapture::fixed(TemplateIdRecognitionBasis::DependentMember));
            }
        }
        let cap = match class {
            NameClass::Dependent => {
                TemplateIdCapture::fixed(TemplateIdRecognitionBasis::DependentMember)
            }
            NameClass::Undeclared | NameClass::UndeclaredTemplate => {
                if qual_resolved.is_none() {
                    TemplateIdCapture::fixed(TemplateIdRecognitionBasis::AssumedTemplate {
                        lookup: AssumedTemplateLookup::Empty,
                        routes: None,
                    })
                } else if qual_resolved.is_some_and(|q| {
                    self.kind_of(q) == DeclKind::CXXRecord && self.has_dependent_bases(q)
                }) {
                    TemplateIdCapture::fixed(TemplateIdRecognitionBasis::DependentMember)
                } else {
                    TemplateIdCapture::fixed(TemplateIdRecognitionBasis::ErrorRecovery)
                }
            }
            NameClass::Value(_) => {
                if qual_resolved.is_none() {
                    TemplateIdCapture::fixed(TemplateIdRecognitionBasis::AssumedTemplate {
                        lookup: AssumedTemplateLookup::FunctionsOnly,
                        routes: None,
                    })
                } else {
                    TemplateIdCapture::fixed(TemplateIdRecognitionBasis::ErrorRecovery)
                }
            }
            NameClass::TypeTemplate(d)
            | NameClass::FunctionTemplate(d)
            | NameClass::VarTemplate(d)
            | NameClass::Concept(d) => self.capture_template_id_resolved(d, qual_resolved),
            NameClass::Type(..) | NameClass::Namespace(_) => {
                TemplateIdCapture::fixed(TemplateIdRecognitionBasis::ErrorRecovery)
            }
        };
        Some(cap)
    }

    /// Captures the parse-time recognition basis directly from an already
    /// resolved template declaration `tmpl` without running any additional
    /// lookup or route walk.
    #[must_use]
    pub fn capture_template_id_from_decl(
        &self,
        tmpl: DeclId,
        qual: Option<DeclId>,
        template_kw: Option<Loc>,
    ) -> Option<TemplateIdCapture> {
        if !self.records_template_id_recognitions() {
            return None;
        }
        if let Some(keyword_loc) = template_kw {
            return Some(TemplateIdCapture::fixed(
                TemplateIdRecognitionBasis::ExplicitTemplateKeyword { keyword_loc },
            ));
        }
        let qual_resolved = qual.map(|q| self.type_name_qualifier(q));
        if let Some(q) = qual_resolved {
            if let Some(owner_template) = self.known_template_qualifier(q) {
                let kind = self
                    .template_decl_kind_of(self.ast.first(self.ast.strip_shadow(tmpl)))
                    .unwrap_or(TemplateDeclKind::Class);
                return Some(TemplateIdCapture::fixed(
                    TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate {
                        owner_template: self.ast.first(owner_template),
                        kind,
                    },
                ));
            }
            if self.is_dependent_ctx(q) || self.is_unentered_dependent_member_qualifier(q) {
                return Some(TemplateIdCapture::fixed(TemplateIdRecognitionBasis::DependentMember));
            }
        }
        Some(self.capture_template_id_resolved(tmpl, qual_resolved))
    }

    /// Captures the parse-time recognition basis for an operator-function-id
    /// or literal-operator-id template-id where no `NameClass` was computed
    /// beforehand. Uses a non-provenance lookup with suspended lookup-time
    /// marks; routes are inherited from the linked written reference.
    #[must_use]
    pub fn capture_template_id_operator(
        &self,
        name: DeclName,
        qual: Option<DeclId>,
        template_kw: Option<Loc>,
    ) -> Option<TemplateIdCapture> {
        if !self.records_template_id_recognitions() {
            return None;
        }
        if let Some(keyword_loc) = template_kw {
            return Some(TemplateIdCapture::fixed(
                TemplateIdRecognitionBasis::ExplicitTemplateKeyword { keyword_loc },
            ));
        }
        let qual_resolved = qual.map(|q| self.type_name_qualifier(q));
        if let Some(q) = qual_resolved {
            if let Some(owner_template) = self.known_template_qualifier(q) {
                return Some(TemplateIdCapture::fixed(
                    TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate {
                        owner_template: self.ast.first(owner_template),
                        kind: TemplateDeclKind::Function,
                    },
                ));
            }
            if self.is_dependent_ctx(q) || self.is_unentered_dependent_member_qualifier(q) {
                return Some(TemplateIdCapture::fixed(TemplateIdRecognitionBasis::DependentMember));
            }
        }
        self.lmarks.suspend(true);
        let found = match qual_resolved {
            Some(q) => self.lookup_qualified_dn(q, name, LookupKind::Ordinary),
            None => self.lookup_name_dn(name, LookupKind::Ordinary),
        };
        self.lmarks.suspend(false);
        if found.decls.is_empty() {
            let basis = if let Some(q) = qual_resolved {
                if self.kind_of(q) == DeclKind::CXXRecord && self.has_dependent_bases(q) {
                    TemplateIdRecognitionBasis::DependentMember
                } else {
                    TemplateIdRecognitionBasis::ErrorRecovery
                }
            } else {
                TemplateIdRecognitionBasis::AssumedTemplate {
                    lookup: AssumedTemplateLookup::Empty,
                    routes: None,
                }
            };
            return Some(TemplateIdCapture::fixed(basis));
        }
        for &raw in &found.decls {
            let d = self.ast.strip_shadow(raw);
            if self.template_decl_kind_of(d).is_some() {
                return Some(self.capture_template_id_resolved(d, qual_resolved));
            }
        }
        if qual_resolved.is_none()
            && found.decls.iter().all(|&raw| self.is_assumable_function(self.ast.strip_shadow(raw)))
        {
            return Some(TemplateIdCapture::fixed(TemplateIdRecognitionBasis::AssumedTemplate {
                lookup: AssumedTemplateLookup::FunctionsOnly,
                routes: None,
            }));
        }
        Some(TemplateIdCapture::fixed(TemplateIdRecognitionBasis::ErrorRecovery))
    }

    /// Captures a member-access template-id (`e.template f<args>`, `e.f<args>`,
    /// `this->f<args>`) without allocating or building duplicate route sets.
    #[must_use]
    pub fn capture_member_template_id(
        &self,
        member_expr: Option<ExprId>,
        template_kw: Option<Loc>,
        dependent: bool,
        ambiguous: bool,
    ) -> Option<TemplateIdCapture> {
        if !self.records_template_id_recognitions() {
            return None;
        }
        if let Some(keyword_loc) = template_kw {
            return Some(TemplateIdCapture::fixed(
                TemplateIdRecognitionBasis::ExplicitTemplateKeyword { keyword_loc },
            ));
        }
        if ambiguous {
            return Some(TemplateIdCapture::fixed(TemplateIdRecognitionBasis::ErrorRecovery));
        }
        if dependent {
            return Some(TemplateIdCapture::fixed(TemplateIdRecognitionBasis::DependentMember));
        }
        if let Some(e) = member_expr
            && let Some(ovl) = self.member_overload(e)
        {
            for &raw in self.member_overload_decls(ovl) {
                let d = self.ast.strip_shadow(raw);
                if let Some(kind) = self.template_decl_kind_of(d) {
                    let first = self.ast.first(d);
                    if let Some(class) = self
                        .ast
                        .decls
                        .get(first)
                        .ctx()
                        .and_then(|c| self.written_class_of(c))
                        .map(|c| self.ast.first(c))
                    {
                        return Some(TemplateIdCapture {
                            basis: TemplateIdRecognitionBasis::ClassMemberTemplate {
                                class,
                                kind,
                                routes: None,
                                templates_start: 0,
                                templates_len: 0,
                            },
                            found_template: Some(first),
                        });
                    }
                }
            }
        }
        Some(TemplateIdCapture::fixed(TemplateIdRecognitionBasis::DependentMember))
    }

    /// Commits a captured template-id recognition record once its
    /// template-argument-list has been parsed.
    pub fn record_template_id_recognition(
        &mut self,
        capture: Option<TemplateIdCapture>,
        site: TemplateIdRecordSite,
    ) -> Option<TemplateIdRecognitionId> {
        let capture = capture?;
        if !self.records_template_id_recognitions() {
            return None;
        }
        let enclosing = Some(self.written_holder_ctx());
        self.ast.written_refs.record_template_id(
            TemplateIdRecognition {
                entry: None,
                name: site.name,
                name_span: site.name_span,
                langle: site.langle,
                rangle: site.rangle,
                context: site.context,
                flags: site.flags,
                enclosing,
                basis: capture.basis,
            },
            capture.found_template.as_slice(),
        )
    }

    /// Links a previously committed template-id recognition record to its
    /// [`WrittenRefId`] once the written-reference entry is created, inheriting
    /// its §18.16 route set and injected-class-name provenance without running
    /// another lookup.
    pub fn link_template_id_entry(
        &mut self,
        tid: Option<TemplateIdRecognitionId>,
        entry: WrittenRefId,
    ) {
        self.link_template_id_entry_impl(tid, entry, None);
    }

    /// Expression-site variant of [`Self::link_template_id_entry`] that also
    /// inspects the parser's already-built expression node (`UnresolvedLookupExpr`
    /// or member overload) to capture the full deduplicated function-template
    /// overload set and member routes without running another lookup.
    pub fn link_template_id_expr_entry(
        &mut self,
        tid: Option<TemplateIdRecognitionId>,
        entry: WrittenRefId,
        expr: Option<ExprId>,
    ) {
        self.link_template_id_entry_impl(tid, entry, expr);
    }

    #[allow(
        clippy::too_many_lines,
        reason = "links entry, upgrades injected class names, collects full overload set, and attaches routes"
    )]
    fn link_template_id_entry_impl(
        &mut self,
        tid: Option<TemplateIdRecognitionId>,
        entry: WrittenRefId,
        expr: Option<ExprId>,
    ) {
        let Some(tid) = tid else {
            return;
        };
        self.ast.written_refs.link_template_id_entry(tid, entry);
        let r = *self.ast.written_refs.get(entry);
        let Some(rec) = self.ast.written_refs.template_id_recognition_by_id(tid) else {
            return;
        };
        let basis = rec.basis;
        let rec_name = rec.name;
        let is_qualified = rec.is_qualified();
        let first_tmpl = self.ast.written_refs.template_id_found_templates(rec).first().copied();

        // Upgrade to InjectedClassName when written_refs provenance detected
        // own or base-class injected-class-name lookup ([temp.local]/1).
        if r.how == RefLookup::Injected
            && matches!(
                basis,
                TemplateIdRecognitionBasis::LookupFoundTemplate {
                    kind: TemplateDeclKind::Class,
                    ..
                } | TemplateIdRecognitionBasis::ClassMemberTemplate {
                    kind: TemplateDeclKind::Class,
                    ..
                }
            )
            && let Some(class_template) = first_tmpl
        {
            self.ast.written_refs.upgrade_template_id_injected(tid, class_template);
            return;
        }

        let peeled = expr.map(|x| self.peel_written_expr(x));
        let ule = peeled.and_then(|x| {
            if self.ast.exprs.get(x).kind() == ExprKind::UnresolvedLookupExpr {
                Some(x)
            } else {
                self.ovl.template_id_refs.get(&x).copied()
            }
        });
        let member_ovl = peeled.and_then(|x| self.member_overload(x));

        // For function template-ids, record the full deduplicated set of found
        // FunctionTemplate first-declarations from the parser's existing
        // UnresolvedLookupExpr / member overload / definition-time found set
        // without running another lookup.
        if matches!(
            basis,
            TemplateIdRecognitionBasis::LookupFoundTemplate {
                kind: TemplateDeclKind::Function,
                ..
            } | TemplateIdRecognitionBasis::ClassMemberTemplate {
                kind: TemplateDeclKind::Function,
                ..
            }
        ) {
            let mut extra = Vec::new();
            if let Some(u) = ule {
                for (decl, _) in self.ast.unresolved_found_pairs(u) {
                    let d = self.ast.strip_shadow(decl);
                    if self.kind_of(d) == DeclKind::FunctionTemplate {
                        let first = self.ast.first(d);
                        if Some(first) != first_tmpl && !extra.contains(&first) {
                            extra.push(first);
                        }
                    }
                }
            } else if let Some(ovl) = member_ovl {
                for &raw in self.member_overload_decls(ovl) {
                    let d = self.ast.strip_shadow(raw);
                    if self.kind_of(d) == DeclKind::FunctionTemplate {
                        let first = self.ast.first(d);
                        if Some(first) != first_tmpl && !extra.contains(&first) {
                            extra.push(first);
                        }
                    }
                }
            } else if let Some(fs) = self.ast.written_refs.found_at_definition(entry)
                && fs.decls.len() > 1
            {
                for fd in fs.decls {
                    let d = self.ast.strip_shadow(fd.decl);
                    if self.kind_of(d) == DeclKind::FunctionTemplate {
                        let first = self.ast.first(d);
                        if Some(first) != first_tmpl && !extra.contains(&first) {
                            extra.push(first);
                        }
                    }
                }
            }
            if !extra.is_empty() {
                self.ast.written_refs.append_template_id_found_templates(tid, &extra);
            }
        }

        // Inherit the written reference's §18.16 route set (or pattern ordinary
        // routes for dependent function template-ids) without re-walking.
        let inherited = self.ast.written_refs.route_set_id(entry).or_else(|| {
            if r.flags & REF_DEPENDENT != 0 {
                first_tmpl.and_then(|d| self.ast.written_refs.pattern_ord_route_set_id(entry, d))
            } else {
                None
            }
        });
        if let Some(rs) = inherited {
            self.ast.written_refs.set_template_id_routes(tid, rs);
            return;
        }

        // A non-dependent deferred call (`UnresolvedLookupExpr` awaiting
        // `resolve_written_call`) will populate `route_set_id(entry)` when its
        // call resolves; `WrittenRefs::template_id_route_set` inherits it then.
        let is_deferred_ule = ule.is_some() && r.entity.is_none() && (r.flags & REF_DEPENDENT == 0);
        if is_deferred_ule {
            return;
        }

        // Synthesize minimal O(1) routes when §18.16 intentionally skipped a
        // redundant provenance walk (direct unqualified templates with no
        // using-directive/shadow and class-member templates).
        let Some(name) = rec_name else {
            return;
        };
        match basis {
            TemplateIdRecognitionBasis::ClassMemberTemplate { class, .. } => {
                let mut routes = Vec::new();
                if let Some(ovl) = member_ovl {
                    for &raw in self.member_overload_decls(ovl) {
                        if self.template_decl_kind_of(self.ast.strip_shadow(raw)).is_some() {
                            let rt = Route { found: raw, kind: RouteKind::Member { class } };
                            if !routes.contains(&rt) {
                                routes.push(rt);
                            }
                        }
                    }
                }
                if routes.is_empty()
                    && let Some(found) = r.found.or(r.entity).or(first_tmpl)
                {
                    routes.push(Route { found, kind: RouteKind::Member { class } });
                }
                if !routes.is_empty() {
                    let rs = self.ast.written_refs.intern_routes(&[name], &routes, ROUTES_COMPLETE);
                    self.ast.written_refs.set_template_id_routes(tid, rs);
                }
            }
            TemplateIdRecognitionBasis::LookupFoundTemplate { .. } if !is_qualified => {
                if let Some(found) = r.found.or(r.entity).or(first_tmpl)
                    && let Some(ctx) = self.ast.decls.get(found).ctx()
                {
                    let scope = self.ast.first(ctx);
                    let rt = Route {
                        found,
                        kind: RouteKind::Ordinary { scope, udir: None, path: QualPath::EMPTY },
                    };
                    let rs = self.ast.written_refs.intern_routes(&[name], &[rt], ROUTES_COMPLETE);
                    self.ast.written_refs.set_template_id_routes(tid, rs);
                }
            }
            TemplateIdRecognitionBasis::AssumedTemplate {
                lookup: AssumedTemplateLookup::Empty,
                ..
            } => {
                let rs = self.ast.written_refs.intern_routes(&[name], &[], ROUTES_COMPLETE);
                self.ast.written_refs.set_template_id_routes(tid, rs);
            }
            _ => {}
        }
    }

    fn capture_template_id_resolved(
        &self,
        decl: DeclId,
        qual_resolved: Option<DeclId>,
    ) -> TemplateIdCapture {
        let d = self.ast.strip_shadow(decl);
        let first = self.ast.first(d);
        let Some(kind) = self.template_decl_kind_of(first) else {
            return TemplateIdCapture::fixed(TemplateIdRecognitionBasis::ErrorRecovery);
        };
        // Fast O(depth) own injected-class-name check ([temp.local]/1);
        // base-class injected-class-names are also upgraded via
        // `RefLookup::Injected` in `link_template_id_entry`.
        if kind == TemplateDeclKind::Class
            && qual_resolved.is_none()
            && self.defining.iter().any(|&c| self.injected_template_of(c) == Some(first))
        {
            return TemplateIdCapture::fixed(TemplateIdRecognitionBasis::InjectedClassName {
                class_template: first,
            });
        }
        if let Some(q) = qual_resolved {
            if let Some(cls) = self.written_class_of(q) {
                return TemplateIdCapture {
                    basis: TemplateIdRecognitionBasis::ClassMemberTemplate {
                        class: self.ast.first(cls),
                        kind,
                        routes: None,
                        templates_start: 0,
                        templates_len: 0,
                    },
                    found_template: Some(first),
                };
            }
        } else if let Some(cls) =
            self.ast.decls.get(first).ctx().and_then(|c| self.written_class_of(c))
        {
            return TemplateIdCapture {
                basis: TemplateIdRecognitionBasis::ClassMemberTemplate {
                    class: self.ast.first(cls),
                    kind,
                    routes: None,
                    templates_start: 0,
                    templates_len: 0,
                },
                found_template: Some(first),
            };
        }
        TemplateIdCapture {
            basis: TemplateIdRecognitionBasis::LookupFoundTemplate {
                kind,
                routes: None,
                templates_start: 0,
                templates_len: 0,
            },
            found_template: Some(first),
        }
    }

    fn known_template_qualifier(&self, q: DeclId) -> Option<DeclId> {
        match self.kind_of(q) {
            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate => Some(q),
            _ => self.uninstantiated_spec_template(q),
        }
    }

    fn template_decl_kind_of_class(&self, class: NameClass) -> Option<TemplateDeclKind> {
        match class {
            NameClass::TypeTemplate(d) => self.template_decl_kind_of(self.ast.strip_shadow(d)),
            NameClass::FunctionTemplate(_) => Some(TemplateDeclKind::Function),
            NameClass::VarTemplate(_) => Some(TemplateDeclKind::Variable),
            NameClass::Concept(_) => Some(TemplateDeclKind::Concept),
            _ => None,
        }
    }

    fn template_decl_kind_of(&self, d: DeclId) -> Option<TemplateDeclKind> {
        match self.kind_of(d) {
            DeclKind::ClassTemplate | DeclKind::BuiltinTemplate => Some(TemplateDeclKind::Class),
            DeclKind::TypeAliasTemplate => Some(TemplateDeclKind::TypeAlias),
            DeclKind::FunctionTemplate => Some(TemplateDeclKind::Function),
            DeclKind::VarTemplate => Some(TemplateDeclKind::Variable),
            DeclKind::Concept => Some(TemplateDeclKind::Concept),
            DeclKind::TemplateTemplateParm if !self.templ.keyless_ttps.contains(&d) => {
                match self.ttp_kind(d) {
                    TtpKind::Type => Some(TemplateDeclKind::TemplateTemplateParam),
                    TtpKind::Variable => Some(TemplateDeclKind::Variable),
                    TtpKind::Concept => Some(TemplateDeclKind::Concept),
                }
            }
            _ => None,
        }
    }
}
