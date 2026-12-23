//! Definition-only routes (spec/ast.md §18.16.9, WP-5764).
//!
//! A component of a member-access qualifier (`this->legacy::B::m()`) whose
//! object's class is dependent or has a dependent base has no lookup route
//! (§18.16.1, WP-5523): a specialization looks the name up in its class
//! again and can find something else there. What the definition context
//! found is recorded here, apart from every proven route: the table, its
//! types and its storage are its own, so no reader of [`Route`]s can take
//! an entry of it for one, and the interned ids of the proven routes do not
//! depend on it.

use std::collections::HashMap;

use super::{
    QualStep, ROUTES_AMBIGUOUS, ROUTES_COMPLETE, RefQualifier, Route, RouteKind, RouteSetId,
    WrittenRefId, WrittenRefs,
};
use crate::ids::DeclId;
use crate::names::DeclName;

/// Why a specialization can look the first name of a member-access
/// qualifier up again (spec/ast.md §18.16.9, WP-5764). Where several hold,
/// the first in this order is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, kiln_snap::Snap)]
pub enum DefOnlySite {
    /// The object's type is dependent and not the current instantiation
    /// (`t.legacy::B::m()`).
    DependentObject,
    /// The object's class is a templated class that is not the current
    /// instantiation: a nested, sibling or not yet defined member class of a
    /// class template, or a local class of a template with a dependent base
    /// (without one its routes are proven, WP-5661).
    TemplatedClass,
    /// The object's class is the current instantiation and has a dependent
    /// base, itself or through a base (`this->legacy::B::m()`).
    DependentBase,
}

impl DefOnlySite {
    /// Every site form, in the order of the stored value.
    pub const ALL: [Self; 3] = [Self::DependentObject, Self::TemplatedClass, Self::DependentBase];

    /// The form's name in the dump (§18.7.5).
    pub fn name(self) -> &'static str {
        match self {
            Self::DependentObject => "dependent-object",
            Self::TemplatedClass => "templated-class",
            Self::DependentBase => "dependent-base",
        }
    }
}

/// Whether the object's class of a member-access qualifier has a dependent
/// base ([temp.dep.type]), itself or through a base (spec/ast.md §18.16.9,
/// WP-5764). Only [`Self::No`] says that no dependent base is written; read
/// [`Self::Unknown`] like [`Self::Yes`]. `No` speaks of the template's
/// definition: an explicit specialization of a member class can have other
/// bases and members.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, kiln_snap::Snap)]
pub enum DependentBaseAnswer {
    /// Not known: the object's class is not known (its type is dependent),
    /// or the class or a base of it is not defined yet, is still being
    /// defined, or is invalid.
    #[default]
    Unknown,
    /// The class or a base of it has a base of dependent type. A member or
    /// local class of the template is a dependent type, whatever its bases
    /// are, and so is the template's own `A<T>` in a base clause.
    Yes,
    /// Every base, and every base of a base, is written with a type that is
    /// not dependent.
    No,
}

impl DependentBaseAnswer {
    /// Every answer, in the order of the stored value.
    pub const ALL: [Self; 3] = [Self::Unknown, Self::Yes, Self::No];

    /// The answer's name in the dump (§18.7.5).
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Yes => "yes",
            Self::No => "no",
        }
    }
}

/// What is known about the object of a member-access qualifier whose routes
/// are not proven, decided once for its first component (spec/ast.md
/// §18.16.9, WP-5764).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefOnlyObject {
    /// [`DefOnlyRoutes::site`].
    pub site: DefOnlySite,
    /// [`DefOnlyRoutes::object_dependent_base`].
    pub dependent_base: DependentBaseAnswer,
}

/// One route by which lookup in the definition context found a name
/// (spec/ast.md §18.16.9, WP-5764).
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct DefOnlyRoute {
    /// The visible declaration as lookup returned it (an alias, a
    /// using-shadow), as [`Route::found`].
    pub found: DeclId,
    /// For the first component of a qualifier, the scope where `found`
    /// appears to unqualified lookup; for a later one, the namespace the
    /// component before it names (an alias resolved).
    pub scope: DeclId,
    /// The namespace steps from `scope` to `found`, every using-directive
    /// among them, in lookup order.
    pub steps: Box<[QualStep]>,
}

impl DefOnlyRoute {
    /// The using-directives among the steps, in lookup order.
    fn udirs(&self) -> impl Iterator<Item = DeclId> + '_ {
        self.steps.iter().filter_map(|s| if let QualStep::Udir(u) = *s { Some(u) } else { None })
    }
}

/// What lookup in the definition context found for a component of a
/// member-access qualifier that a specialization can look up again
/// (spec/ast.md §18.16.9, WP-5764). It is evidence for a proposal and
/// proves nothing about any specialization.
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct DefOnlyRoutes {
    /// Why the routes are not proven, decided for the qualifier's first
    /// component and the same for every component behind it.
    pub site: DefOnlySite,
    /// Whether the object's class has a dependent base, where a
    /// specialization can find the first component. Independent of `site`:
    /// a [`DefOnlySite::TemplatedClass`] can have one or not.
    pub object_dependent_base: DependentBaseAnswer,
    /// `routes` holds every route of the definition context's lookup. When
    /// false, a route could not be computed exactly and `routes` is empty.
    pub complete: bool,
    /// The definition context's lookup was ambiguous.
    pub ambiguous: bool,
    /// The routes, in lookup order.
    pub routes: Box<[DefOnlyRoute]>,
}

impl DefOnlyRoutes {
    /// The record of a component whose routes could not be computed.
    pub fn incomplete(object: DefOnlyObject) -> Self {
        Self {
            site: object.site,
            object_dependent_base: object.dependent_base,
            complete: false,
            ambiguous: false,
            routes: Box::default(),
        }
    }
}

/// The definition-only routes by entry.
pub(super) type DefOnlyTable = HashMap<WrittenRefId, DefOnlyRoutes>;

/// The lengths of the interned route path pools
/// ([`WrittenRefs::route_path_mark`]).
#[derive(Clone, Copy, Debug)]
pub struct RoutePathMark {
    chains: usize,
    chain_items: usize,
    qual_paths: usize,
}

impl WrittenRefs {
    /// The definition-only routes of entry `id` (§18.16.9, WP-5764), `None`
    /// for an entry that has none. An entry with some has no
    /// [`Self::routes`], and its [`Self::route_state`] is
    /// [`RouteState::NotInScope`](super::RouteState::NotInScope).
    #[inline]
    pub fn def_only_routes(&self, id: WrittenRefId) -> Option<&DefOnlyRoutes> {
        if self.def_only.is_empty() {
            return None;
        }
        self.def_only.get(&id)
    }

    /// The entries with definition-only routes, in entry order.
    pub fn def_only_entries(&self) -> impl Iterator<Item = (WrittenRefId, &DefOnlyRoutes)> {
        let mut ids: Vec<WrittenRefId> = self.def_only.keys().copied().collect();
        ids.sort_unstable();
        ids.into_iter().map(|id| (id, &self.def_only[&id]))
    }

    /// Records the definition-only routes of entry `id`. Nothing when off,
    /// or when the entry has routes: no entry holds both kinds.
    pub fn set_def_only_routes(&mut self, id: WrittenRefId, routes: DefOnlyRoutes) {
        if self.on && self.route_set_id(id).is_none() {
            self.def_only.insert(id, routes);
        }
    }

    /// The path pools before routes that will be recorded as
    /// definition-only are computed.
    pub fn route_path_mark(&self) -> RoutePathMark {
        RoutePathMark {
            chains: self.udir_chains.len(),
            chain_items: self.udir_chain_items.len(),
            qual_paths: self.qual_paths.len(),
        }
    }

    /// Records `routes`, computed since `mark`, as the definition-only
    /// routes of entry `id`, and takes the paths they interned out of the
    /// pools again. The ids of proven routes' paths stay what they are
    /// without this entry.
    pub fn record_def_only_routes(
        &mut self,
        id: WrittenRefId,
        object: DefOnlyObject,
        mark: RoutePathMark,
        routes: &[Route],
        flags: u8,
    ) {
        let owned: Option<Box<[DefOnlyRoute]>> = routes
            .iter()
            .map(|r| {
                let (RouteKind::Ordinary { scope, .. } | RouteKind::Qualified { ns: scope, .. }) =
                    r.kind
                else {
                    return None;
                };
                Some(DefOnlyRoute { found: r.found, scope, steps: self.qual_steps(r).into() })
            })
            .collect();
        let set = match owned {
            Some(routes) if flags & ROUTES_COMPLETE != 0 => DefOnlyRoutes {
                site: object.site,
                object_dependent_base: object.dependent_base,
                complete: true,
                ambiguous: flags & ROUTES_AMBIGUOUS != 0,
                routes,
            },
            // A route of another kind has no form here: no list with a gap.
            _ => DefOnlyRoutes::incomplete(object),
        };
        for path in self.qual_paths.drain(mark.qual_paths..) {
            self.qual_path_index.remove(&path);
        }
        for chain in self.udir_chains.drain(mark.chains..) {
            let lo = chain.start as usize;
            self.udir_chain_index.remove(&self.udir_chain_items[lo..lo + chain.len as usize]);
        }
        self.udir_chain_items.truncate(mark.chain_items);
        self.set_def_only_routes(id, set);
    }

    /// The definition-only routes of entry `id` as an interned route set for
    /// the row of a specialization whose object's class does not declare the
    /// qualifier's first name: there the definition's lookup is the lookup
    /// ([basic.lookup.qual.general]/3; §18.9.1, WP-5661). `name` is the name
    /// looked up. An incomplete or ambiguous record gives an incomplete set.
    /// `None` for an entry without a record.
    pub fn confirmed_def_only_routes(
        &mut self,
        id: WrittenRefId,
        name: DeclName,
    ) -> Option<RouteSetId> {
        let set = self.def_only_routes(id)?;
        if !set.complete || set.ambiguous {
            return Some(self.intern_routes(&[name], &[], 0));
        }
        let ordinary = self.get(id).qualifier.link() == super::QualLink::None;
        let owned = set.routes.clone();
        let routes: Vec<Route> = owned
            .iter()
            .map(|r| {
                let path = self.intern_qual_steps(&r.steps);
                let kind = if ordinary {
                    let dirs: Vec<DeclId> = r.udirs().collect();
                    let udir = self.intern_udir_path(&dirs);
                    RouteKind::Ordinary { scope: r.scope, udir, path }
                } else {
                    RouteKind::Qualified { ns: r.scope, path }
                };
                Route { found: r.found, kind }
            })
            .collect();
        Some(self.intern_routes(&[name], &routes, ROUTES_COMPLETE))
    }

    /// Whether `set` is one the recorder makes: only a complete set lists
    /// routes, or is ambiguous.
    pub(super) fn def_only_well_formed(set: &DefOnlyRoutes) -> bool {
        set.complete || (set.routes.is_empty() && !set.ambiguous)
    }

    /// The dump's `def-only=` field (§18.7.5).
    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    pub(super) fn dump_def_only(
        set: &DefOnlyRoutes,
        qualifier: RefQualifier,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(kiln_source::Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        // Not spelled with `routes=`: a reader that looks for that text
        // must not take these for proven routes.
        out.push_str(" def-only=");
        out.push_str(set.site.name());
        out.push_str(",base=");
        out.push_str(set.object_dependent_base.name());
        out.push(':');
        if !set.complete {
            out.push_str("incomplete");
            return;
        }
        if set.routes.is_empty() {
            out.push_str("none");
            return;
        }
        for (k, r) in set.routes.iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            if qualifier.link() == super::QualLink::None {
                let dirs: Vec<DeclId> = r.udirs().collect();
                Self::dump_ord_route(r.scope, &dirs, &r.steps, r.found, ast, names, pos, decl, out);
            } else {
                Self::dump_qual_route(r.scope, &r.steps, r.found, ast, names, pos, decl, out);
            }
        }
    }
}
