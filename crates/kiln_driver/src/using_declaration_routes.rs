//! Using-declarations recorded at the sites that find their shadows.

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{
    REF_INEXACT, REF_UNRESOLVED, ROUTES_AMBIGUOUS, ROUTES_COMPLETE, RefLookup, RefRole, RouteKind,
    RouteSetId, SpecRefId, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_source::SourceManager;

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
    /// The raw declaration or shadow found by lookup.
    pub found: DeclId,
    /// How lookup found the entity.
    pub how: RefLookup,
    /// Using-declarations from the first shadow found to the last one named.
    /// An empty chain means that this recorded binding used no using-declaration.
    pub chain: Vec<UsingDeclarationStep>,
}

/// The argument-dependent routes to the selected entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdlUsingRoutes {
    /// The row does not mark ADL as a channel that found the selected entity.
    NotUsed,
    /// The recorded routes are complete. Each entry represents a binding
    /// from argument-dependent lookup, with its own chain.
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
        /// The binding that the written reference recorded as selected.
        binding: UsingDeclarationBinding,
        /// Separate evidence for argument-dependent lookup of the same entity.
        adl: AdlUsingRoutes,
    },
    /// Definition-time candidates of a name that has no selected binding.
    Definition {
        /// Each recorded candidate's own route. An unavailable route for
        /// one candidate does not erase the others.
        candidates: Vec<Result<UsingDeclarationBinding, UsingRouteUnknown>>,
        /// Which kinds of lookup can add candidates during instantiation.
        open: OpenDefinitionLookup,
    },
    /// No exact selected or definition-time route is available.
    Unknown(UsingRouteUnknown),
}

/// Read using-declaration evidence for a written reference in a completed parse.
///
/// Uses only the recorded lookup and shadow links. An alternate lookup route
/// never substitutes for an explicitly recorded selected shadow. The optional
/// namespace rule is used for both the entity and introducer keys.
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
        return UsingDeclarationRoutes::Definition {
            candidates: set.decls.iter().map(|d| query.binding(d.decl, d.found, set.how)).collect(),
            open: OpenDefinitionLookup {
                adl: set.adl(),
                dependent_base: set.dependent_base(),
                unresolved_using: set.unresolved_using(),
            },
        };
    }
    query.selected(row.entity, row.found, row.how, row.role, routes)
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
    RouteQuery { ast, sm, rename }.selected(row.entity, row.found, row.how, entry.role, row.routes)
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

    fn selected(
        &self,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        how: RefLookup,
        role: RefRole,
        routes: Option<RouteSetId>,
    ) -> UsingDeclarationRoutes {
        use UsingDeclarationRoutes as R;
        let Some(entity) = entity.filter(|_| how != RefLookup::None) else {
            return R::Unknown(UsingRouteUnknown::NoBinding);
        };
        if self.ambiguous(routes) {
            return R::Unknown(UsingRouteUnknown::Ambiguous);
        }
        let Some(found) = self.selected_origin(entity, found, how, role, routes) else {
            return R::Unknown(UsingRouteUnknown::MissingOrigin);
        };
        match self.binding(entity, found, how) {
            Ok(binding) => R::Selected { binding, adl: self.adl_routes(entity, how, routes) },
            Err(reason) => R::Unknown(reason),
        }
    }

    fn selected_origin(
        &self,
        entity: DeclId,
        found: Option<DeclId>,
        how: RefLookup,
        role: RefRole,
        routes: Option<RouteSetId>,
    ) -> Option<DeclId> {
        if found.is_some_and(|d| self.is_shadow(d)) || !self.may_have_lost_shadow(entity, how, role)
        {
            return Some(found.unwrap_or(entity));
        }
        // Some producers record the denoted declaration even where the
        // lookup retained a shadow. Infer a route only if the complete
        // higher-fidelity evidence has a single origin for the winner.
        let mut paths = self.winner_routes(entity, routes, how == RefLookup::Adl)?;
        let first = paths.next()?;
        paths.all(|raw| raw == first).then_some(first)
    }

    fn may_have_lost_shadow(&self, entity: DeclId, how: RefLookup, role: RefRole) -> bool {
        matches!(how, RefLookup::Adl | RefLookup::Both)
            || matches!(
                role,
                RefRole::Type
                    | RefRole::MemInit
                    | RefRole::Elaborated
                    | RefRole::UsingDecl
                    | RefRole::Operator
                    | RefRole::UdSuffix
            )
            || (role == RefRole::Nns
                && !matches!(
                    self.ast.decls.get(entity).kind(),
                    DeclKind::Namespace | DeclKind::NamespaceAlias
                )
                && how != RefLookup::Injected)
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
        let key = |d| {
            let target = ast.strip_shadow(d);
            ast.first(
                ast.spec_info(target)
                    .map(|(_, spec)| spec.template)
                    .or_else(|| ast.described_template(target))
                    .unwrap_or(target),
            )
        };
        let winner = key(entity);
        Some(refs.routes_of(set).iter().filter_map(move |route| {
            let is_adl =
                matches!(route.kind, RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. });
            (is_adl == adl && key(route.found) == winner).then_some(route.found)
        }))
    }

    fn adl_routes(
        &self,
        entity: DeclId,
        how: RefLookup,
        routes: Option<RouteSetId>,
    ) -> AdlUsingRoutes {
        if !matches!(how, RefLookup::Adl | RefLookup::Both) {
            return AdlUsingRoutes::NotUsed;
        }
        let Some(raws) = self.winner_routes(entity, routes, true) else {
            return AdlUsingRoutes::Unknown(UsingRouteUnknown::MissingOrigin);
        };
        let mut alternatives = Vec::new();
        for raw in raws {
            if alternatives.iter().any(|r: &UsingDeclarationBinding| r.found == raw) {
                continue;
            }
            match self.binding(entity, raw, RefLookup::Adl) {
                Ok(route) => alternatives.push(route),
                Err(reason) => return AdlUsingRoutes::Unknown(reason),
            }
        }
        if alternatives.is_empty() {
            AdlUsingRoutes::Unknown(UsingRouteUnknown::MissingOrigin)
        } else {
            AdlUsingRoutes::Known(alternatives)
        }
    }
}
