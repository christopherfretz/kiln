//! Using-declarations recorded at the sites that find their shadows.

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::written_refs::{
    FoundSet, REF_DEPENDENT, REF_INEXACT, REF_MEMBER, REF_UNRESOLVED, ROUTES_AMBIGUOUS,
    ROUTES_COMPLETE, RefLookup, RefRole, RouteKind, RouteSetId, SpecRefId, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_source::{SourceManager, fx::FxHashSet};

use crate::{NamespaceRename, OpenDefinitionLookup, decl_identity_key};

/// A using-declaration that introduced a shadow on a lookup path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsingDeclarationStep {
    /// The declaration that introduced the shadow, in this parse.
    pub decl: DeclId,
    /// The declaration's identity from the shared declaration key encoder.
    pub key: Box<[u8]>,
}

/// One binding and the chain by which lookup found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsingDeclarationBinding {
    /// The entity that the name denotes.
    pub entity: DeclId,
    /// The entity's parse-independent identity.
    pub entity_key: Box<[u8]>,
    /// The raw declaration or shadow that supplies this origin.
    pub found: DeclId,
    /// How lookup found the entity.
    pub how: RefLookup,
    /// Using-declarations from the first shadow found to the last one named.
    /// An empty chain represents a direct route to the selected entity.
    pub chain: Vec<UsingDeclarationStep>,
}

/// The argument-dependent routes to the selected entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdlUsingRoutes {
    /// The row does not mark ADL as a channel that found the selected entity.
    NotUsed,
    /// The recorded routes are complete. Each entry represents a distinct
    /// argument-dependent chain, in introducer key order.
    Known(Vec<UsingDeclarationBinding>),
    /// The argument-dependent route evidence is incomplete.
    Unknown(UsingRouteUnknown),
}

/// Why a using-declaration route could not be reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsingRouteUnknown {
    /// The row has no recorded binding, or its token range is inexact.
    NoBinding,
    /// The lookup did not retain enough evidence to distinguish the raw origin.
    MissingOrigin,
    /// The lookup was ambiguous.
    Ambiguous,
    /// A declaration on the route has no key for this comparison.
    Unkeyable(DeclId),
}

/// The using-declarations that the written-reference table can attribute to a use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsingDeclarationRoutes {
    /// A selected binding and, when applicable, its independent ADL routes.
    Selected {
        /// The only recorded origin chain for the selected entity.
        binding: UsingDeclarationBinding,
        /// Separate evidence for argument-dependent lookup of the same entity.
        adl: AdlUsingRoutes,
    },
    /// Several origin chains reached the same selected entity.
    Several {
        /// All distinct chains, ordered by their introducer key sequences.
        bindings: Vec<UsingDeclarationBinding>,
        /// Separate evidence for argument-dependent lookup of the same entity.
        adl: AdlUsingRoutes,
    },
    /// Definition-time candidates of a name that has no selected binding.
    Definition {
        /// Each recorded candidate's distinct origin routes. An unavailable
        /// route for one candidate does not erase the others.
        candidates: Vec<Result<UsingDeclarationBinding, UsingRouteUnknown>>,
        /// Which kinds of lookup can add candidates during instantiation.
        open: OpenDefinitionLookup,
    },
    /// No exact selected or definition-time route is available.
    Unknown(UsingRouteUnknown),
}

/// Read using-declaration evidence for a written reference in a completed parse.
///
/// Reads the recorded lookup, shadow links, and lexical declaration order. Different chains to the
/// same selected entity remain distinct. The optional namespace rule is used
/// for both the entity and introducer keys.
#[must_use]
pub fn using_declaration_routes(
    ast: &Ast,
    sm: &SourceManager,
    id: WrittenRefId,
    rename: Option<NamespaceRename<'_>>,
) -> UsingDeclarationRoutes {
    let refs = &ast.written_refs;
    let Some((_, row)) = refs.entry_id_at(id.index()) else {
        return UsingDeclarationRoutes::Unknown(UsingRouteUnknown::NoBinding);
    };
    if row.flags & (REF_INEXACT | REF_UNRESOLVED) != 0 {
        return UsingDeclarationRoutes::Unknown(UsingRouteUnknown::NoBinding);
    }
    let query = RouteQuery { ast, sm, rename };
    let routes = refs.route_set_id(id);
    if query.ambiguous(routes) {
        return UsingDeclarationRoutes::Unknown(UsingRouteUnknown::Ambiguous);
    }
    if let Some(set) = refs.found_at_definition(id) {
        if set.is_closed() && set.is_empty() {
            return UsingDeclarationRoutes::Unknown(UsingRouteUnknown::NoBinding);
        }
        return UsingDeclarationRoutes::Definition {
            candidates: query.definition_bindings(id, set, routes),
            open: OpenDefinitionLookup {
                adl: set.adl(),
                dependent_base: set.dependent_base(),
                unresolved_using: set.unresolved_using(),
            },
        };
    }
    // C1 represents a final direct implicit method by a complete empty
    // set. This entry-row convention does not apply to a specialization,
    // an unresolved lookup or a shadow missing its member origins.
    if row.how == RefLookup::Unqualified
        && row.role == RefRole::Expr
        && row.flags & (REF_DEPENDENT | REF_MEMBER) == 0
        && refs.routes_complete(id)
        && refs.routes(id).is_empty()
        && let Some(entity) = row.entity
        && ast.decls.get(entity).kind() == DeclKind::CXXMethod
        && row.found.is_none_or(|raw| !query.is_shadow(raw))
    {
        return match query.binding(entity, row.found.unwrap_or(entity), row.how) {
            Ok(binding) => {
                UsingDeclarationRoutes::Selected { binding, adl: AdlUsingRoutes::NotUsed }
            }
            Err(reason) => UsingDeclarationRoutes::Unknown(reason),
        };
    }
    query.selected(row.entity, row.found, row.how, routes)
}

/// Read the binding of a particular per-specialization lookup row.
///
/// The row's selection is reported separately from its pattern's candidates.
#[must_use]
pub fn spec_using_declaration_routes(
    ast: &Ast,
    sm: &SourceManager,
    id: SpecRefId,
    rename: Option<NamespaceRename<'_>>,
) -> UsingDeclarationRoutes {
    let refs = &ast.written_refs;
    let Some((_, row)) = refs.spec_id_at(id.index()) else {
        return UsingDeclarationRoutes::Unknown(UsingRouteUnknown::NoBinding);
    };
    let entry = refs.get(row.entry);
    if entry.flags & REF_INEXACT != 0 || row.flags & REF_UNRESOLVED != 0 {
        return UsingDeclarationRoutes::Unknown(UsingRouteUnknown::NoBinding);
    }
    RouteQuery { ast, sm, rename }.selected(row.entity, row.found, row.how, row.routes)
}

struct RouteQuery<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    rename: Option<NamespaceRename<'a>>,
}

impl RouteQuery<'_> {
    fn key(&self, decl: DeclId) -> Result<Box<[u8]>, UsingRouteUnknown> {
        decl_identity_key(self.ast, self.sm, decl, self.rename)
            .ok_or(UsingRouteUnknown::Unkeyable(decl))
    }

    fn binding(
        &self,
        entity: DeclId,
        found: DeclId,
        how: RefLookup,
    ) -> Result<UsingDeclarationBinding, UsingRouteUnknown> {
        let entity_key = self.key(entity)?;
        let mut chain = Vec::new();
        let mut raw = found;
        while self.is_shadow(raw) {
            let using = self.ast.shadow_using(raw).ok_or(UsingRouteUnknown::MissingOrigin)?;
            if chain.iter().any(|s: &UsingDeclarationStep| s.decl == using) {
                return Err(UsingRouteUnknown::MissingOrigin);
            }
            chain.push(UsingDeclarationStep { decl: using, key: self.key(using)? });
            let Some(named) = self.ast.shadow_named(raw) else { break };
            if !self.is_shadow(named) {
                return Err(UsingRouteUnknown::MissingOrigin);
            }
            raw = named;
        }
        Ok(UsingDeclarationBinding { entity, entity_key, found, how, chain })
    }

    fn is_shadow(&self, d: DeclId) -> bool {
        matches!(
            self.ast.decls.get(d).kind(),
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow
        )
    }

    fn ambiguous(&self, routes: Option<RouteSetId>) -> bool {
        routes.is_some_and(|s| self.ast.written_refs.route_flags_of(s) & ROUTES_AMBIGUOUS != 0)
    }

    fn origins(&self, raw: DeclId, adl: bool) -> impl Iterator<Item = DeclId> + '_ {
        std::iter::once(raw).chain(if adl {
            Vec::new()
        } else {
            self.earlier_namespace_shadows(raw)
        })
    }

    fn earlier_namespace_shadows(&self, raw: DeclId) -> Vec<DeclId> {
        let ast = self.ast;
        let Some(using) = ast.shadow_using(raw) else { return Vec::new() };
        let mut scope = using;
        loop {
            let Some(parent) = ast.decls.lexical_ctx(scope) else { return Vec::new() };
            scope = parent;
            if !matches!(ast.decls.get(scope).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
                break;
            }
        }
        let name = ast.decls.get(raw).name();
        let target = ast.first(ast.strip_shadow(raw));
        let kind = ast.decls.get(target).kind();
        if ast.decls.get(using).kind() != DeclKind::Using
            || !matches!(
                ast.decls.get(scope).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            )
            || !(kind.is_function() || kind == DeclKind::FunctionTemplate)
        {
            return Vec::new();
        }
        let using_owner = ast.modules.owner(using);
        let shadow_owner = ast.modules.owner(raw);
        let mut earlier = Vec::new();
        // The recorded shadow witnesses visibility at the actual lookup.
        // Its lexical member list proves which using-declarations in this
        // opening preceded it, even when the lookup table dropped their shadows.
        let mut members = vec![ast.members(scope)];
        while let Some(iter) = members.last_mut() {
            let Some(member) = iter.next() else {
                members.pop();
                continue;
            };
            if member == using {
                return earlier;
            }
            let decl = ast.decls.get(member);
            if matches!(decl.kind(), DeclKind::LinkageSpec | DeclKind::Export) {
                members.push(ast.members(member));
                continue;
            }
            if decl.kind() == DeclKind::Using
                && decl.name() == name
                && !decl.has(DeclFlags::INVALID)
                && ast.modules.owner(member) == using_owner
            {
                earlier.extend(ast.using_shadows(member).filter(|&shadow| {
                    ast.modules.owner(shadow) == shadow_owner
                        && !ast.decls.get(shadow).has(DeclFlags::INVALID)
                        && ast.shadow_hider(shadow).is_none()
                        && ast.first(ast.strip_shadow(shadow)) == target
                }));
            }
        }
        // Without the witness in this member list, it cannot establish order.
        Vec::new()
    }

    fn definition_bindings(
        &self,
        id: WrittenRefId,
        set: FoundSet<'_>,
        routes: Option<RouteSetId>,
    ) -> Vec<Result<UsingDeclarationBinding, UsingRouteUnknown>> {
        let refs = &self.ast.written_refs;
        let qualified = routes.filter(|&rs| {
            set.how == RefLookup::Qualified
                && refs.routes_of(rs).iter().any(|r| matches!(r.kind, RouteKind::Qualified { .. }))
        });
        let mut candidates = Vec::new();
        let mut seen = FxHashSet::default();
        for d in set.decls {
            let routes = refs.pattern_ord_route_set_id(id, d.decl).or(qualified);
            let Some(routes) = routes else {
                if seen.insert((d.decl, d.found)) {
                    candidates.push(self.binding(d.decl, d.found, set.how));
                }
                continue;
            };
            // The found set may coalesce multiple ways of reaching one
            // candidate. Its representative must not hide other raw origins.
            let raws: Vec<_> =
                self.winner_routes(d.decl, Some(routes), false).into_iter().flatten().collect();
            if raws.is_empty() || (self.is_shadow(d.found) && !raws.contains(&d.found)) {
                if seen.insert((d.decl, d.found)) {
                    candidates.push(Err(UsingRouteUnknown::MissingOrigin));
                }
                continue;
            }
            for raw in raws.into_iter().flat_map(|raw| self.origins(raw, false)) {
                if seen.insert((d.decl, raw)) {
                    candidates.push(self.binding(d.decl, raw, set.how));
                }
            }
        }
        candidates
    }

    fn selected(
        &self,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        how: RefLookup,
        routes: Option<RouteSetId>,
    ) -> UsingDeclarationRoutes {
        use UsingDeclarationRoutes as R;
        let Some(entity) = entity.filter(|_| how != RefLookup::None) else {
            return R::Unknown(UsingRouteUnknown::NoBinding);
        };
        if self.ambiguous(routes) {
            return R::Unknown(UsingRouteUnknown::Ambiguous);
        }
        // A recorded shadow witnesses one of the origins. It can detect
        // missing evidence without making the raw representative decisive.
        if let Some(raw) = found.filter(|&raw| self.is_shadow(raw))
            && !self.has_origin(entity, raw, how, routes)
        {
            return R::Unknown(UsingRouteUnknown::MissingOrigin);
        }
        let ordinary = if matches!(how, RefLookup::Builtin | RefLookup::Injected) {
            self.binding(entity, found.unwrap_or(entity), how).map(|binding| vec![binding])
        } else {
            self.bindings(entity, how, routes, how == RefLookup::Adl)
        };
        let mut bindings = match ordinary {
            Ok(bindings) => bindings,
            Err(reason) => return R::Unknown(reason),
        };
        let adl = match how {
            RefLookup::Adl => AdlUsingRoutes::Known(bindings.clone()),
            RefLookup::Both => match self.bindings(entity, RefLookup::Adl, routes, true) {
                Ok(routes) => AdlUsingRoutes::Known(routes),
                Err(reason) => AdlUsingRoutes::Unknown(reason),
            },
            _ => AdlUsingRoutes::NotUsed,
        };
        if bindings.len() == 1 {
            R::Selected { binding: bindings.remove(0), adl }
        } else {
            R::Several { bindings, adl }
        }
    }

    fn has_origin(
        &self,
        entity: DeclId,
        raw: DeclId,
        how: RefLookup,
        routes: Option<RouteSetId>,
    ) -> bool {
        let reaches = |adl| {
            self.winner_routes(entity, routes, adl)
                .is_some_and(|mut origins| origins.any(|found| found == raw))
        };
        match how {
            RefLookup::Adl => reaches(true),
            RefLookup::Both => reaches(false) || reaches(true),
            _ => reaches(false),
        }
    }

    fn winner_routes(
        &self,
        entity: DeclId,
        routes: Option<RouteSetId>,
        adl: bool,
    ) -> Option<impl Iterator<Item = DeclId> + '_> {
        let ast = self.ast;
        let refs = &ast.written_refs;
        let set = routes?;
        if refs.route_flags_of(set) & (ROUTES_COMPLETE | ROUTES_AMBIGUOUS) != ROUTES_COMPLETE {
            return None;
        }
        let first = ast.first(ast.strip_shadow(entity));
        let family = ast
            .spec_info(first)
            .map(|(_, spec)| ast.first(spec.template))
            .or_else(|| ast.described_template(first).map(|t| ast.first(t)))
            .unwrap_or(first);
        Some(refs.routes_of(set).iter().filter_map(move |route| {
            let is_adl =
                matches!(route.kind, RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. });
            if is_adl != adl {
                return None;
            }
            let raw = ast.first(ast.strip_shadow(route.found));
            let template_candidate = ast.spec_info(raw).is_none()
                && ast.described_template(raw).map_or(raw, |t| ast.first(t)) == family;
            (raw == first || template_candidate).then_some(route.found)
        }))
    }

    fn bindings(
        &self,
        entity: DeclId,
        how: RefLookup,
        routes: Option<RouteSetId>,
        adl: bool,
    ) -> Result<Vec<UsingDeclarationBinding>, UsingRouteUnknown> {
        let raws =
            self.winner_routes(entity, routes, adl).ok_or(UsingRouteUnknown::MissingOrigin)?;
        let mut alternatives: Vec<UsingDeclarationBinding> = Vec::new();
        for raw in raws.flat_map(|raw| self.origins(raw, adl)) {
            if !alternatives.iter().any(|r| r.found == raw) {
                alternatives.push(self.binding(entity, raw, how)?);
            }
        }
        if alternatives.is_empty() {
            return Err(UsingRouteUnknown::MissingOrigin);
        }
        alternatives.sort_by(compare_chains);
        alternatives.dedup_by(|a, b| compare_chains(a, b).is_eq());
        Ok(alternatives)
    }
}

fn compare_chains(a: &UsingDeclarationBinding, b: &UsingDeclarationBinding) -> std::cmp::Ordering {
    a.chain.iter().map(|step| &step.key).cmp(b.chain.iter().map(|step| &step.key))
}
