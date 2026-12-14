//! Sema-side capture and recording of per-written template-id recognition
//! records (`spec/ast.md` §18.18).
//!
//! All entry points check [`Sema::records_template_id_recognitions`] first
//! (`written_ref_keys` on and outside any instantiation frame), so keys-off
//! parses do zero extra work and allocate nothing.

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::DeclName;
use kiln_ast::templates::TtpKind;
use kiln_ast::written_refs::{
    AssumedTemplateLookup, QualStep, ROUTES_AMBIGUOUS, ROUTES_COMPLETE, RefUdirPath, Route,
    RouteKind, RouteSetId, TemplateDeclKind, TemplateIdContext, TemplateIdRecognition,
    TemplateIdRecognitionBasis, TemplateIdRecognitionId, WrittenRefId,
};
use kiln_ast::{DeclId, ExprId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::decl::NameClass;
use crate::lookup::WalkProvenance;

/// Parse-time template-id recognition captured before parsing the
/// template-argument-list (which may contain nested template-ids).
#[derive(Clone, Debug)]
pub struct TemplateIdCapture {
    pub(crate) basis: TemplateIdRecognitionBasis,
    pub(crate) found_templates: Vec<DeclId>,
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
        self.records_template_id_recognitions()
            .then_some(TemplateIdCapture { basis, found_templates: Vec::new() })
    }

    /// Captures the parse-time recognition basis and visibility routes of a
    /// written template-id whose name `name` was classified in optional
    /// qualifier context `qual`, with optional `template` keyword at
    /// `template_kw`.
    #[allow(
        clippy::too_many_lines,
        reason = "covers every C++ template-id classification and route-building branch"
    )]
    pub fn capture_template_id_recognition(
        &mut self,
        name: DeclName,
        qual: Option<DeclId>,
        template_kw: Option<Loc>,
        lookup_kind: LookupKind,
    ) -> Option<TemplateIdCapture> {
        if !self.records_template_id_recognitions() {
            return None;
        }
        if let Some(keyword_loc) = template_kw {
            return Some(TemplateIdCapture {
                basis: TemplateIdRecognitionBasis::ExplicitTemplateKeyword { keyword_loc },
                found_templates: Vec::new(),
            });
        }
        let qual_resolved = qual.map(|q| self.type_name_qualifier(q));
        if let Some(q) = qual_resolved {
            if let Some(owner_template) = self.known_template_qualifier(q) {
                let kind = self.known_template_member_kind(q, name);
                return Some(TemplateIdCapture {
                    basis: TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate {
                        owner_template: self.ast.first(owner_template),
                        kind,
                    },
                    found_templates: Vec::new(),
                });
            }
            if self.is_dependent_ctx(q) || self.is_unentered_dependent_member_qualifier(q) {
                return Some(TemplateIdCapture {
                    basis: TemplateIdRecognitionBasis::DependentMember,
                    found_templates: Vec::new(),
                });
            }
        }
        // Suspend lookup-time marks so keys-only recording never perturbs
        // §18.17 mark snapshots.
        self.lmarks.suspend(true);
        let (found, walk) = match qual_resolved {
            Some(q) => self.lookup_qualified_walk(q, name, lookup_kind, true),
            None => self.lookup_name_provenance(name, lookup_kind),
        };
        self.lmarks.suspend(false);

        if found.decls.is_empty() {
            if let Some(q) = qual_resolved {
                if self.kind_of(q) == DeclKind::CXXRecord && self.has_dependent_bases(q) {
                    return Some(TemplateIdCapture {
                        basis: TemplateIdRecognitionBasis::DependentMember,
                        found_templates: Vec::new(),
                    });
                }
                return Some(TemplateIdCapture {
                    basis: TemplateIdRecognitionBasis::ErrorRecovery,
                    found_templates: Vec::new(),
                });
            }
            let routes = Some(self.ast.written_refs.intern_routes(&[name], &[], ROUTES_COMPLETE));
            return Some(TemplateIdCapture {
                basis: TemplateIdRecognitionBasis::AssumedTemplate {
                    lookup: AssumedTemplateLookup::Empty,
                    routes,
                },
                found_templates: Vec::new(),
            });
        }

        // Injected-class-name of a class template ([temp.local]/1).
        let first_stripped = self.ast.strip_shadow(found.decls[0]);
        if self.kind_of(first_stripped) == DeclKind::CXXRecord
            && let Some(tmpl) = self.injected_template_of(first_stripped)
        {
            return Some(TemplateIdCapture {
                basis: TemplateIdRecognitionBasis::InjectedClassName {
                    class_template: self.ast.first(tmpl),
                },
                found_templates: Vec::new(),
            });
        }

        let mut found_templates = Vec::new();
        let mut seen_templates = FxHashSet::default();
        let mut decl_kind: Option<TemplateDeclKind> = None;
        for &raw in &found.decls {
            let d = self.ast.strip_shadow(raw);
            let Some(tk) = self.template_decl_kind_of(d) else { continue };
            let first = self.ast.first(d);
            if seen_templates.insert(first) {
                found_templates.push(first);
            }
            if decl_kind.is_none() {
                decl_kind = Some(tk);
            }
        }

        let ambiguous = found.ambiguity.is_some() || self.is_ambiguous_lookup(&found);

        if let Some(kind) = decl_kind {
            if let Some(q) = qual_resolved {
                if matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit) {
                    let ns = self.ast.first(q);
                    let routes = self.build_template_id_qualified_routes(
                        ns,
                        &walk,
                        &seen_templates,
                        ambiguous,
                    );
                    return Some(TemplateIdCapture {
                        basis: TemplateIdRecognitionBasis::LookupFoundTemplate {
                            kind,
                            routes,
                            templates_start: 0,
                            templates_len: 0,
                        },
                        found_templates,
                    });
                }
                if let Some(cls) = self.written_class_of(q) {
                    let class = self.ast.first(cls);
                    let routes = Some(self.build_template_id_member_routes(
                        name,
                        class,
                        &found.decls,
                        &seen_templates,
                        ambiguous,
                    ));
                    return Some(TemplateIdCapture {
                        basis: TemplateIdRecognitionBasis::ClassMemberTemplate {
                            class,
                            kind,
                            routes,
                            templates_start: 0,
                            templates_len: 0,
                        },
                        found_templates,
                    });
                }
                return Some(TemplateIdCapture {
                    basis: TemplateIdRecognitionBasis::LookupFoundTemplate {
                        kind,
                        routes: None,
                        templates_start: 0,
                        templates_len: 0,
                    },
                    found_templates,
                });
            }

            // Unqualified lookup found template(s).
            if walk.in_class {
                let class = walk
                    .scope
                    .or(found.naming)
                    .or_else(|| self.ast.decls.get(found_templates[0]).ctx())
                    .map(|c| self.ast.first(c));
                if let Some(class) = class {
                    let routes = Some(self.build_template_id_member_routes(
                        name,
                        class,
                        &found.decls,
                        &seen_templates,
                        ambiguous,
                    ));
                    return Some(TemplateIdCapture {
                        basis: TemplateIdRecognitionBasis::ClassMemberTemplate {
                            class,
                            kind,
                            routes,
                            templates_start: 0,
                            templates_len: 0,
                        },
                        found_templates,
                    });
                }
            }
            let routes = Some(self.build_template_id_ordinary_routes(
                name,
                &walk,
                &seen_templates,
                ambiguous,
            ));
            return Some(TemplateIdCapture {
                basis: TemplateIdRecognitionBasis::LookupFoundTemplate {
                    kind,
                    routes,
                    templates_start: 0,
                    templates_len: 0,
                },
                found_templates,
            });
        }

        // No template found: check P0846 functions-only assumed template
        // (unqualified only).
        if qual_resolved.is_none()
            && found.decls.iter().all(|&raw| self.is_assumable_function(self.ast.strip_shadow(raw)))
        {
            let fn_keys: FxHashSet<DeclId> =
                found.decls.iter().map(|&raw| self.ast.first(self.ast.strip_shadow(raw))).collect();
            let routes =
                Some(self.build_template_id_ordinary_routes(name, &walk, &fn_keys, ambiguous));
            return Some(TemplateIdCapture {
                basis: TemplateIdRecognitionBasis::AssumedTemplate {
                    lookup: AssumedTemplateLookup::FunctionsOnly,
                    routes,
                },
                found_templates: Vec::new(),
            });
        }

        Some(TemplateIdCapture {
            basis: TemplateIdRecognitionBasis::ErrorRecovery,
            found_templates: Vec::new(),
        })
    }

    /// Captures a member-access template-id (`e.template f<args>`, `e.f<args>`,
    /// `this->f<args>`).
    pub fn capture_member_template_id(
        &mut self,
        member_expr: Option<ExprId>,
        name: DeclName,
        template_kw: Option<Loc>,
        dependent: bool,
        ambiguous: bool,
    ) -> Option<TemplateIdCapture> {
        if !self.records_template_id_recognitions() {
            return None;
        }
        if let Some(keyword_loc) = template_kw {
            return Some(TemplateIdCapture {
                basis: TemplateIdRecognitionBasis::ExplicitTemplateKeyword { keyword_loc },
                found_templates: Vec::new(),
            });
        }
        if ambiguous {
            return Some(TemplateIdCapture {
                basis: TemplateIdRecognitionBasis::ErrorRecovery,
                found_templates: Vec::new(),
            });
        }
        if dependent {
            return Some(TemplateIdCapture {
                basis: TemplateIdRecognitionBasis::DependentMember,
                found_templates: Vec::new(),
            });
        }
        if let Some(e) = member_expr
            && let Some(ovl) = self.member_overload(e)
        {
            let decls = self.member_overload_decls(ovl).to_vec();
            let mut found_templates = Vec::new();
            let mut seen = FxHashSet::default();
            let mut kind = None;
            let mut class = None;
            for &raw in &decls {
                let d = self.ast.strip_shadow(raw);
                if let Some(tk) = self.template_decl_kind_of(d) {
                    let first = self.ast.first(d);
                    if seen.insert(first) {
                        found_templates.push(first);
                    }
                    if kind.is_none() {
                        kind = Some(tk);
                    }
                    if class.is_none() {
                        class = self
                            .ast
                            .decls
                            .get(first)
                            .ctx()
                            .and_then(|c| self.written_class_of(c))
                            .map(|c| self.ast.first(c));
                    }
                }
            }
            if let (Some(class), Some(kind)) = (class, kind) {
                let routes =
                    Some(self.build_template_id_member_routes(name, class, &decls, &seen, false));
                return Some(TemplateIdCapture {
                    basis: TemplateIdRecognitionBasis::ClassMemberTemplate {
                        class,
                        kind,
                        routes,
                        templates_start: 0,
                        templates_len: 0,
                    },
                    found_templates,
                });
            }
        }
        Some(TemplateIdCapture {
            basis: TemplateIdRecognitionBasis::DependentMember,
            found_templates: Vec::new(),
        })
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
            &capture.found_templates,
        )
    }

    /// Links a previously committed template-id recognition record to its
    /// [`WrittenRefId`] once the written-reference entry is created.
    #[inline]
    pub fn link_template_id_entry(
        &mut self,
        tid: Option<TemplateIdRecognitionId>,
        entry: WrittenRefId,
    ) {
        if let Some(tid) = tid {
            self.ast.written_refs.link_template_id_entry(tid, entry);
        }
    }

    fn known_template_qualifier(&self, q: DeclId) -> Option<DeclId> {
        match self.kind_of(q) {
            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate => Some(q),
            _ => self.uninstantiated_spec_template(q),
        }
    }

    fn known_template_member_kind(&self, q: DeclId, name: DeclName) -> TemplateDeclKind {
        let Some(sym) = name.as_ident() else {
            return TemplateDeclKind::Function;
        };
        let tmpl = match self.kind_of(q) {
            DeclKind::ClassTemplate => Some(q),
            _ => self.uninstantiated_spec_template(q),
        };
        let Some(tmpl) = tmpl else {
            return TemplateDeclKind::Class;
        };
        match self.classify_template_member(tmpl, sym) {
            NameClass::TypeTemplate(d) => {
                self.template_decl_kind_of(d).unwrap_or(TemplateDeclKind::Class)
            }
            NameClass::FunctionTemplate(_) => TemplateDeclKind::Function,
            NameClass::VarTemplate(_) => TemplateDeclKind::Variable,
            NameClass::Concept(_) => TemplateDeclKind::Concept,
            _ => TemplateDeclKind::Class,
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

    fn build_template_id_ordinary_routes(
        &mut self,
        name: DeclName,
        walk: &WalkProvenance,
        target_keys: &FxHashSet<DeclId>,
        ambiguous: bool,
    ) -> RouteSetId {
        let (mut routes, ok) =
            self.collect_matching_ordinary_routes(name, walk, |key| target_keys.contains(&key));
        if !ok {
            routes.clear();
        }
        let flags =
            if ok { ROUTES_COMPLETE | if ambiguous { ROUTES_AMBIGUOUS } else { 0 } } else { 0 };
        self.ast.written_refs.intern_routes(&[name], &routes, flags)
    }

    fn build_template_id_qualified_routes(
        &mut self,
        ns: DeclId,
        walk: &WalkProvenance,
        target_keys: &FxHashSet<DeclId>,
        ambiguous: bool,
    ) -> Option<RouteSetId> {
        let qualified = walk.qualified.as_ref()?;
        if walk.scope.is_none_or(|s| self.ast.first(s) != ns) {
            return Some(self.ast.written_refs.intern_routes(&[qualified.name], &[], 0));
        }
        let mut index = self.index_written_udirs(qualified.name, walk);
        let mut paths = FxHashMap::default();
        let mut routes = Vec::new();
        let mut complete = qualified.complete;
        for &raw in &qualified.raws {
            let key = self.ast.first(self.unwrap_indirect_field(self.ast.strip_shadow(raw)));
            if !target_keys.contains(&key) {
                continue;
            }
            let n = if walk.udirs.is_empty() {
                ns
            } else if let Some(hit) = index.by_decl.get(&raw) {
                self.ast.first(hit.nominated)
            } else {
                complete = false;
                break;
            };
            let found = self.unwrap_indirect_field(raw);
            let Some((owner, anon_steps)) = self.enclosing_ns_and_anon_steps(found) else {
                complete = false;
                break;
            };
            let target_scope = anon_steps.last().copied().unwrap_or(owner);
            let path = if let Some(&path) = paths.get(&(n, target_scope)) {
                path
            } else {
                let udir = if walk.udirs.is_empty() {
                    None
                } else {
                    let udir = self.written_indexed_udir(key, raw, &mut index);
                    let RefUdirPath::Complete(path) = udir.path else {
                        complete = false;
                        break;
                    };
                    Some(path)
                };
                let dirs = udir.as_ref().map_or(&[][..], |p| self.ast.written_refs.udir_path(p));
                let Some(mut steps) = self.namespace_route_steps(Some(ns), dirs, owner) else {
                    complete = false;
                    break;
                };
                steps.extend(anon_steps.into_iter().map(QualStep::AnonRecord));
                let path = self.ast.written_refs.intern_qual_steps(&steps);
                paths.insert((n, target_scope), path);
                path
            };
            let rt = Route { found, kind: RouteKind::Qualified { ns, path } };
            if !routes.contains(&rt) {
                routes.push(rt);
            }
        }
        if !complete {
            routes.clear();
        }
        let flags = if complete {
            ROUTES_COMPLETE | if ambiguous || qualified.ambiguous { ROUTES_AMBIGUOUS } else { 0 }
        } else {
            0
        };
        Some(self.ast.written_refs.intern_routes(&[qualified.name], &routes, flags))
    }

    fn build_template_id_member_routes(
        &mut self,
        name: DeclName,
        class: DeclId,
        raws: &[DeclId],
        target_keys: &FxHashSet<DeclId>,
        ambiguous: bool,
    ) -> RouteSetId {
        let mut routes = Vec::new();
        for &raw in raws {
            let key = self.ast.first(self.ast.strip_shadow(raw));
            if !target_keys.contains(&key) {
                continue;
            }
            let rt = Route { found: raw, kind: RouteKind::Member { class } };
            if !routes.contains(&rt) {
                routes.push(rt);
            }
        }
        let flags = ROUTES_COMPLETE | if ambiguous { ROUTES_AMBIGUOUS } else { 0 };
        self.ast.written_refs.intern_routes(&[name], &routes, flags)
    }
}
