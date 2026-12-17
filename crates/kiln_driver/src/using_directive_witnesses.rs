//! The lookups that reached moved declarations through one namespace
//! using-directive (spec/ast.md §18.16.7).

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::ids::DeclId;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::written_refs::{
    QualLink, QualStep, REF_DEPENDENT, REF_MEMBER, REF_UNRESOLVED, RefLookup, RefRole, RefUdirPath,
    Route, RouteSetId, RouteState, SpecRefId, SubstKeyId, TokenLessId, Unrecorded, WrittenRefId,
};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use crate::{NamespaceRename, decl_identity_key};

/// Bounds the context and shadow walks of a malformed parse.
const MAX_WALK: usize = 4096;

/// The declarations that a move takes away.
#[derive(Clone, Copy, Debug)]
pub enum MovedDeclarations<'a> {
    /// Declarations of this parse, matched by their first declaration.
    Decls(&'a [DeclId]),
    /// Identity keys, compared with [`decl_identity_key`] of this parse's
    /// declarations under the same optional namespace rule.
    Keys {
        /// The moved declarations' keys.
        keys: &'a [Box<[u8]>],
        /// The namespace rule applied when this parse's keys are made.
        rename: Option<NamespaceRename<'a>>,
    },
}

/// One lookup of the unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectiveLookup {
    /// The lookup of a written reference.
    Written(WrittenRefId),
    /// The template-definition lookup of a dependent written reference,
    /// for one declaration it found.
    Definition {
        /// The dependent entry.
        entry: WrittenRefId,
        /// The first declaration of the found entity.
        candidate: DeclId,
    },
    /// The lookup of a per-specialization row.
    Spec(SpecRefId),
    /// The lookup of a substitution-key row.
    Subst {
        /// The key.
        key: SubstKeyId,
        /// The row's index in `WrittenRefs::subst_rows(key)`.
        row: u32,
    },
    /// The lookup of a token-less selection.
    TokenLess(TokenLessId),
}

/// A lookup that reached a moved declaration through the directive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectiveWitness {
    /// The lookup.
    pub lookup: DirectiveLookup,
    /// The declaration as lookup found it, including a using-shadow.
    pub found: DeclId,
    /// The moved declaration that `found` denotes, names as a
    /// using-declaration, or targets as a namespace alias.
    pub moved: DeclId,
    /// The using-directives of the route, in lookup order. The queried
    /// directive is one of them.
    pub path: Vec<DeclId>,
    /// Whether the row selected `found`. A definition-time candidate is
    /// never selected, and the specialization rows report its selection.
    pub selected: bool,
    /// The identity key of `moved` ([`decl_identity_key`]), under the
    /// namespace rule of [`MovedDeclarations::Keys`] (none for
    /// [`MovedDeclarations::Decls`]), or `None` when it has no key.
    pub key: Option<Box<[u8]>>,
}

/// Why a lookup may have reached a moved declaration through the directive
/// without a recorded route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectiveWitnessUnknown {
    /// The declaration is not a namespace using-directive.
    NotUsingDirective,
    /// The parse did not record written references.
    NotRecorded,
    /// A precompiled prefix or module unit has no written references.
    UnrecordedSource,
    /// The row's route set is incomplete.
    IncompleteRoutes,
    /// The row's directive path is fail-closed.
    FailClosedPath,
    /// The lookup found this moved declaration, which the directive can
    /// reach, and recorded no route.
    NoRouteEvidence(DeclId),
    /// A dependent name is looked up only at instantiation, and the
    /// directive can reach a moved declaration of that name.
    DependentName,
    /// A failed lookup's name matches a moved declaration that the
    /// directive can reach.
    UnresolvedName,
    /// This declaration has no identity key.
    Unkeyable(DeclId),
    /// A lookup that the compiler performs without a row, such as the
    /// global deallocation lookup of a destructor or a lookup in `std`,
    /// can see the directive and a moved declaration through it.
    ImplicitLookup,
}

/// One reason that a witness list cannot be exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectiveWitnessGap {
    /// The lookup without enough evidence. `None` for the whole unit.
    pub lookup: Option<DirectiveLookup>,
    /// The missing evidence.
    pub reason: DirectiveWitnessUnknown,
}

/// The answer for one using-directive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsingDirectiveWitnesses {
    /// Every lookup of the unit that reached a moved declaration through
    /// the directive, one entry per route. An empty list means no lookup did.
    Exact(Vec<DirectiveWitness>),
    /// Every lookup that may have used the directive without evidence.
    /// Proven witnesses are omitted because the list would be incomplete.
    Unknown(Vec<DirectiveWitnessGap>),
}

enum Moved<'a> {
    Decls(FxHashSet<DeclId>),
    Keys { keys: FxHashSet<&'a [u8]>, rename: Option<NamespaceRename<'a>> },
}

/// Witness queries for the using-directives of one completed parse.
///
/// Build this once for a moved set. Each query scans the rows once.
/// Identity keys are cached across queries.
pub struct UsingDirectiveWitnessIndex<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    moved: Moved<'a>,
    /// Identity keys, computed once per declaration.
    keys: FxHashMap<DeclId, Option<Box<[u8]>>>,
    /// Inhabiting scopes of the directives that nominate each namespace.
    nominators: FxHashMap<DeclId, Vec<DeclId>>,
}

impl std::fmt::Debug for UsingDirectiveWitnessIndex<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UsingDirectiveWitnessIndex")
            .field("nominators", &self.nominators.len())
            .finish_non_exhaustive()
    }
}

/// The directive path evidence of one row.
#[derive(Clone, Copy)]
enum PathEvidence<'r> {
    Absent,
    Complete(&'r [DeclId]),
    FailClosed,
}

impl<'r> PathEvidence<'r> {
    fn of(status: RefUdirPath, path: &'r [DeclId]) -> Self {
        match status {
            RefUdirPath::Absent => PathEvidence::Absent,
            RefUdirPath::Complete(_) => PathEvidence::Complete(path),
            RefUdirPath::FailClosed => PathEvidence::FailClosed,
        }
    }
}

/// The lookup facts of one row.
#[derive(Clone, Copy)]
struct Row<'r> {
    lookup: DirectiveLookup,
    entry: Option<WrittenRefId>,
    context: Option<DeclId>,
    entity: Option<DeclId>,
    found: Option<DeclId>,
    how: RefLookup,
    unresolved: bool,
    dependent: bool,
    routes: Option<RouteSetId>,
    path: PathEvidence<'r>,
    names: &'r [DeclName],
}

impl Row<'_> {
    fn resolved(&self) -> bool {
        !self.unresolved && (self.entity.is_some() || self.how == RefLookup::Builtin)
    }
}

/// The scope a row's name is looked up in.
#[derive(Clone, Copy)]
enum Qualifier {
    /// An unqualified name.
    None,
    /// A namespace or the global namespace.
    Namespace(DeclId),
    /// A class, enumeration, or other non-namespace scope.
    Class,
    /// The scope is not recorded.
    Unknown,
}

/// The names a row may have looked up.
enum Names {
    List(Vec<DeclName>),
    Any,
}

struct Query {
    directive: DeclId,
    /// Where the directive is declared.
    at: Loc,
    holder: DeclId,
    /// Namespaces whose members lookup through the directive can find.
    reach: FxHashSet<DeclId>,
    /// Scopes whose lookups can use the directive.
    seen: FxHashSet<DeclId>,
    names: FxHashMap<(DeclName, bool), bool>,
    any: [Option<bool>; 2],
    qualified: FxHashMap<DeclId, bool>,
    witnesses: Vec<DirectiveWitness>,
    gaps: Vec<DirectiveWitnessGap>,
}

impl Query {
    fn gap(&mut self, lookup: Option<DirectiveLookup>, reason: DirectiveWitnessUnknown) {
        let gap = DirectiveWitnessGap { lookup, reason };
        if !self.gaps.contains(&gap) {
            self.gaps.push(gap);
        }
    }
}

impl<'a> UsingDirectiveWitnessIndex<'a> {
    /// Prepare witness queries for the moved declarations of one parse.
    #[must_use]
    pub fn new(ast: &'a Ast, sm: &'a SourceManager, moved: MovedDeclarations<'a>) -> Self {
        let moved = match moved {
            MovedDeclarations::Decls(decls) => {
                Moved::Decls(decls.iter().map(|&d| ast.first(d)).collect())
            }
            MovedDeclarations::Keys { keys, rename } => {
                Moved::Keys { keys: keys.iter().map(|k| &**k).collect(), rename }
            }
        };
        let mut nominators: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
        for d in ast.decls.ids() {
            if ast.decls.get(d).kind() == DeclKind::UsingDirective
                && let Some((holder, nominee)) = ast.using_directive_scopes(d)
            {
                nominators.entry(nominee).or_default().push(holder);
            }
        }
        Self { ast, sm, moved, keys: FxHashMap::default(), nominators }
    }

    /// Report every lookup in the unit that reached a moved declaration
    /// through `directive`.
    ///
    /// The answer is exact or [`UsingDirectiveWitnesses::Unknown`]. Find the
    /// directive of a `using-directive` row through its `enclosing` field.
    pub fn query(&mut self, directive: DeclId) -> UsingDirectiveWitnesses {
        let ast = self.ast;
        let refs = &ast.written_refs;
        let unit = |reason| {
            UsingDirectiveWitnesses::Unknown(vec![DirectiveWitnessGap { lookup: None, reason }])
        };
        let Some((holder, nominee)) = ast.using_directive_scopes(directive) else {
            return unit(DirectiveWitnessUnknown::NotUsingDirective);
        };
        if !refs.is_on() {
            return unit(DirectiveWitnessUnknown::NotRecorded);
        }
        if refs
            .unrecorded()
            .iter()
            .any(|u| matches!(u, Unrecorded::Prefix { .. } | Unrecorded::Module { .. }))
        {
            return unit(DirectiveWitnessUnknown::UnrecordedSource);
        }
        let mut q = Query {
            directive,
            at: ast.decls.get(directive).loc(),
            holder,
            reach: self.forward(nominee),
            seen: self.seen(holder),
            names: FxHashMap::default(),
            any: [None; 2],
            qualified: FxHashMap::default(),
            witnesses: Vec::new(),
            gaps: Vec::new(),
        };
        self.scan_entries(&mut q);
        self.scan_specs(&mut q);
        self.scan_substs(&mut q);
        self.scan_token_less(&mut q);
        self.implicit_lookups(&mut q);
        if q.gaps.is_empty() {
            UsingDirectiveWitnesses::Exact(q.witnesses)
        } else {
            UsingDirectiveWitnesses::Unknown(q.gaps)
        }
    }

    fn scan_entries(&mut self, q: &mut Query) {
        let refs = &self.ast.written_refs;
        for (id, r) in refs.iter() {
            let row = Row {
                lookup: DirectiveLookup::Written(id),
                entry: Some(id),
                context: r.enclosing,
                entity: r.entity,
                found: r.found,
                how: r.how,
                unresolved: r.flags & REF_UNRESOLVED != 0,
                dependent: r.flags & REF_DEPENDENT != 0,
                routes: refs.route_set_id(id),
                path: PathEvidence::of(refs.ref_udir_path_status(id), refs.ref_udir_path(id)),
                names: refs.lookup_names(id),
            };
            if row.dependent {
                self.dependent_entry(q, &row, id);
            } else {
                self.row(q, &row, &|route| refs.route_selected(id, route));
            }
        }
    }

    fn scan_specs(&mut self, q: &mut Query) {
        let ast = self.ast;
        let refs = &ast.written_refs;
        for (id, r) in refs.specs() {
            let entry = refs.get(r.entry);
            let row = Row {
                lookup: DirectiveLookup::Spec(id),
                entry: Some(r.entry),
                context: entry.enclosing,
                entity: r.entity,
                found: r.found,
                how: r.how,
                unresolved: r.flags & REF_UNRESOLVED != 0,
                dependent: false,
                routes: r.routes,
                path: PathEvidence::of(ast.spec_udir_path_status(r), ast.spec_udir_path(r)),
                names: refs.spec_lookup_names(r),
            };
            self.row(q, &row, &|route| refs.spec_route_selected(r, route));
        }
    }

    fn scan_substs(&mut self, q: &mut Query) {
        let ast = self.ast;
        let refs = &ast.written_refs;
        for (key, _) in refs.subst_keys() {
            for (index, r) in refs.subst_rows(key).iter().enumerate() {
                let entry = refs.get(r.entry);
                let row = Row {
                    lookup: DirectiveLookup::Subst {
                        key,
                        row: u32::try_from(index).unwrap_or(u32::MAX),
                    },
                    entry: Some(r.entry),
                    context: entry.enclosing,
                    entity: r.entity,
                    found: r.found,
                    how: r.how,
                    unresolved: r.flags & REF_UNRESOLVED != 0,
                    dependent: false,
                    routes: r.routes,
                    path: PathEvidence::of(ast.subst_udir_path_status(r), ast.subst_udir_path(r)),
                    names: refs.subst_lookup_names(r),
                };
                self.row(q, &row, &|route| refs.subst_route_selected(r, route));
            }
        }
    }

    fn scan_token_less(&mut self, q: &mut Query) {
        let ast = self.ast;
        let refs = &ast.written_refs;
        for (id, r) in refs.token_less_entries() {
            let row = Row {
                lookup: DirectiveLookup::TokenLess(id),
                entry: None,
                context: r.holder,
                entity: r.entity,
                found: r.found,
                how: r.how,
                unresolved: r.entity.is_none() && r.how != RefLookup::Builtin,
                dependent: false,
                routes: r.routes,
                path: PathEvidence::Absent,
                names: refs.token_less_lookup_names(r),
            };
            let selected = r.found.or(r.entity).map(|d| ast.first(ast.strip_shadow(d)));
            self.row(q, &row, &|route| {
                Some(route.found) == r.found.or(r.entity)
                    || Some(ast.first(ast.strip_shadow(route.found))) == selected
            });
        }
    }

    /// A dependent entry: its definition-time candidates are bound, and
    /// instantiation adds only argument-dependent and class member
    /// lookup, which use no directive. A name without a definition-time
    /// lookup is unbound.
    fn dependent_entry(&mut self, q: &mut Query, row: &Row<'_>, id: WrittenRefId) {
        let ast = self.ast;
        let refs = &ast.written_refs;
        // Lookup at a point before the directive cannot use it.
        let early = self.before_directive(q, row);
        let Some(set) = refs.found_at_definition(id) else {
            if !early && self.may_find(q, row) {
                q.gap(Some(row.lookup), DirectiveWitnessUnknown::DependentName);
            }
            return;
        };
        for fd in set.decls {
            let lookup = DirectiveLookup::Definition { entry: id, candidate: fd.decl };
            let routes = refs
                .pattern_ord_route_set_id(id, fd.decl)
                .or_else(|| (set.how == RefLookup::Qualified).then_some(row.routes).flatten());
            if refs.route_state_of(routes) == RouteState::Complete
                && let Some(set) = routes
            {
                for route in refs.routes_of(set) {
                    if ast.first(ast.strip_shadow(route.found)) == fd.decl {
                        self.route(q, lookup, route, false);
                    }
                }
                continue;
            }
            let status = refs.pattern_udir_path_status(id, fd.decl);
            let path = refs.pattern_udir_path(id, fd.decl);
            let written = match PathEvidence::of(status, path) {
                PathEvidence::Complete(p) => self.written_path(q, p),
                _ => None,
            };
            match written {
                Some(p) => self.witness(q, lookup, fd.found, p, false),
                None if early => {}
                None => {
                    if let Some(reason) = self.unproven(q, row, fd.found) {
                        q.gap(Some(lookup), reason);
                    }
                }
            }
        }
    }

    fn row(&mut self, q: &mut Query, row: &Row<'_>, selects: &dyn Fn(&Route) -> bool) {
        let refs = &self.ast.written_refs;
        match refs.route_state_of(row.routes) {
            RouteState::Complete => {
                if let Some(set) = row.routes {
                    for route in refs.routes_of(set) {
                        let selected = selects(route);
                        self.route(q, row.lookup, route, selected);
                    }
                }
                return;
            }
            // Lookup at a point before the directive cannot use it, and one
            // that stopped in a class or block scope searched no namespace.
            _ if self.before_directive(q, row) || self.stopped_outside_namespaces(row) => return,
            RouteState::Incomplete => {
                if self.may_find(q, row) {
                    q.gap(Some(row.lookup), DirectiveWitnessUnknown::IncompleteRoutes);
                }
                return;
            }
            RouteState::NotInScope => {}
        }
        let written = match row.path {
            PathEvidence::Complete(path) => self.written_path(q, path),
            _ => None,
        };
        if let Some(path) = written {
            match row.found.or(row.entity) {
                Some(found) => self.witness(q, row.lookup, found, path, true),
                None => q.gap(Some(row.lookup), DirectiveWitnessUnknown::UnresolvedName),
            }
            return;
        }
        if matches!(row.path, PathEvidence::FailClosed) {
            if self.may_find(q, row) {
                q.gap(Some(row.lookup), DirectiveWitnessUnknown::FailClosedPath);
            }
            return;
        }
        if row.resolved() {
            if self.class_lookup(row) {
                return;
            }
            let Some(found) = row.found.or(row.entity) else { return };
            if let Some(reason) = self.unproven(q, row, found) {
                q.gap(Some(row.lookup), reason);
            }
        } else if self.may_find(q, row) {
            let reason = if row.dependent {
                DirectiveWitnessUnknown::DependentName
            } else {
                DirectiveWitnessUnknown::UnresolvedName
            };
            q.gap(Some(row.lookup), reason);
        }
    }

    /// Resolved lookups that search no namespace through a directive.
    fn class_lookup(&self, row: &Row<'_>) -> bool {
        if matches!(
            row.how,
            RefLookup::Member | RefLookup::Adl | RefLookup::Builtin | RefLookup::Injected
        ) {
            return true;
        }
        row.entry.is_some_and(|id| {
            matches!(self.ast.written_refs.get(id).role, RefRole::Label | RefRole::Designator)
        })
    }

    /// Whether a resolved lookup found its declaration in a class, block or
    /// template parameter scope. Unqualified lookup stops at the first
    /// scope that declares the name, before any namespace, and then
    /// performs no argument-dependent lookup ([basic.lookup.unqual],
    /// [basic.lookup.argdep]/3). Qualified lookup there has a class
    /// qualifier.
    fn stopped_outside_namespaces(&self, row: &Row<'_>) -> bool {
        row.resolved()
            && (self.class_lookup(row)
                || row.found.or(row.entity).is_some_and(|f| self.home_namespace(f).is_none()))
    }

    /// Whether the row's lookup ran at a point before the directive in
    /// translation-unit order ([basic.lookup.general]/2, [namespace.udir]/2).
    /// A non-dependent name in a template is bound at its definition, and
    /// a dependent name adds only argument-dependent and class member
    /// lookup at instantiation ([temp.res.general], [temp.dep.candidate]),
    /// so a specialization's row is placed at its written entry. A
    /// complete-class context cannot hold a namespace-scope directive, and
    /// a lookup outside a block cannot see the block's directive.
    fn before_directive(&self, q: &Query, row: &Row<'_>) -> bool {
        let Some(id) = row.entry else { return false };
        is_before_in_tu(self.sm, self.ast.written_refs.get(id).range.lo, q.at)
    }

    /// A name after `.` or `->` is looked up in the object's class. Only a
    /// type or class template name there can also be looked up in the
    /// context of the expression ([basic.lookup.classref]).
    fn member_access(&self, row: &Row<'_>) -> bool {
        row.entry.is_some_and(|id| self.ast.written_refs.get(id).flags & REF_MEMBER != 0)
    }

    /// Why a resolved lookup without route evidence may have found
    /// `found` through the directive, or `None` when it cannot have.
    fn unproven(
        &mut self,
        q: &mut Query,
        row: &Row<'_>,
        found: DeclId,
    ) -> Option<DirectiveWitnessUnknown> {
        // Cheap scope tests first: most rows never need a key.
        let home = self.home_namespace(found)?;
        if !q.reach.contains(&home) {
            return None;
        }
        let possible = match self.qualifier(row) {
            Qualifier::Class => false,
            Qualifier::Namespace(ns) => self.qualified_sees(q, ns),
            Qualifier::Unknown => true,
            Qualifier::None => !self.scope_stops_first(q, row.context, home),
        };
        if !possible {
            return None;
        }
        match self.moved_hit(found) {
            Ok(None) => None,
            Ok(Some(_)) => Some(DirectiveWitnessUnknown::NoRouteEvidence(found)),
            Err(decl) => Some(DirectiveWitnessUnknown::Unkeyable(decl)),
        }
    }

    /// Whether a lookup of the row's names through the directive can find
    /// a moved declaration (or one without a key).
    fn may_find(&mut self, q: &mut Query, row: &Row<'_>) -> bool {
        if row.entry.is_some_and(|id| {
            matches!(self.ast.written_refs.get(id).role, RefRole::Label | RefRole::Designator)
        }) {
            return false;
        }
        match self.qualifier(row) {
            Qualifier::Class => return false,
            Qualifier::Namespace(ns) if !self.qualified_sees(q, ns) => return false,
            _ => {}
        }
        let types = self.member_access(row);
        match self.names(row) {
            Names::List(names) => names.into_iter().any(|name| self.name_hit(q, name, types)),
            Names::Any => self.any_hit(q, types),
        }
    }

    fn names(&self, row: &Row<'_>) -> Names {
        let ast = self.ast;
        if !row.names.is_empty() {
            return Names::List(row.names.to_vec());
        }
        if let Some(id) = row.entry {
            let r = ast.written_refs.get(id);
            if r.role == RefRole::Operator {
                let ops = self.sm.span_text(r.range).and_then(operator_names);
                return ops.map_or(Names::Any, |ops| {
                    Names::List(ops.iter().map(|&op| DeclName::operator(op)).collect())
                });
            }
        }
        if let Some(d) = row.found.or(row.entity) {
            let name = ast.decls.get(d).name();
            if !name.is_empty() {
                return Names::List(vec![name]);
            }
        }
        let Some(id) = row.entry else { return Names::Any };
        let r = ast.written_refs.get(id);
        if r.role == RefRole::UdSuffix {
            return Names::Any;
        }
        let Some(mut text) = self.sm.span_text(r.range) else { return Names::Any };
        if self.member_access(row) {
            // Only a class template name or the type name of a destructor
            // is also looked up in the context; an operator or conversion
            // function name after `.` or `->` names a member.
            if text.starts_with("operator") {
                return Names::List(Vec::new());
            }
            text = text.strip_prefix('~').map_or(text, str::trim_start);
        }
        let ident = text.chars().next().is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
            && text.chars().all(|c| c == '_' || c.is_ascii_alphanumeric());
        if !ident {
            return Names::Any;
        }
        // A name never interned is the name of no declaration.
        Names::List(ast.symbols().get(text).map(DeclName::ident).into_iter().collect())
    }

    /// Whether a namespace the directive reaches declares `name` for a
    /// moved declaration or one without a key. With `types`, only type and
    /// class template declarations count.
    fn name_hit(&mut self, q: &mut Query, name: DeclName, types: bool) -> bool {
        if let Some(&hit) = q.names.get(&(name, types)) {
            return hit;
        }
        let ast = self.ast;
        let mut decls = Vec::new();
        for &ns in &q.reach {
            decls.extend(ast.lookup.lookup_local(ns, name).iter());
        }
        let hit = decls.into_iter().any(|d| {
            (!types || is_type(ast.decls.get(ast.strip_shadow(d)).kind()))
                && !matches!(self.moved_hit(d), Ok(None))
        });
        q.names.insert((name, types), hit);
        hit
    }

    fn any_hit(&mut self, q: &mut Query, types: bool) -> bool {
        if let Some(hit) = q.any[usize::from(types)] {
            return hit;
        }
        let ast = self.ast;
        let names: Vec<DeclName> = ast
            .lookup
            .keys()
            .filter(|(ctx, _)| q.reach.contains(ctx))
            .map(|(_, name)| name)
            .collect();
        let hit = names.into_iter().any(|name| self.name_hit(q, name, types));
        q.any[usize::from(types)] = Some(hit);
        hit
    }

    fn route(&mut self, q: &mut Query, lookup: DirectiveLookup, route: &Route, selected: bool) {
        let refs = &self.ast.written_refs;
        let mut path: Vec<DeclId> = refs
            .qual_steps(route)
            .iter()
            .filter_map(|step| match *step {
                QualStep::Udir(d) => Some(self.written_directive(d)),
                QualStep::Inline(_) | QualStep::AnonRecord(_) => None,
            })
            .collect();
        if path.is_empty() {
            path = refs.route_udirs(route).iter().map(|&d| self.written_directive(d)).collect();
        }
        if path.contains(&q.directive) {
            self.witness(q, lookup, route.found, path, selected);
        }
    }

    /// The written directive of a block-scope directive that an
    /// instantiation copied (spec/ast.md §18.17.3).
    fn written_directive(&self, d: DeclId) -> DeclId {
        let ast = self.ast;
        let mut d = d;
        for _ in 0..MAX_WALK {
            match ast.instantiated_from(d) {
                Some(from) if ast.decls.get(from).kind() == DeclKind::UsingDirective => d = from,
                _ => break,
            }
        }
        d
    }

    /// A first directive path in written directives, if it holds the queried one.
    fn written_path(&self, q: &Query, path: &[DeclId]) -> Option<Vec<DeclId>> {
        let path: Vec<DeclId> = path.iter().map(|&d| self.written_directive(d)).collect();
        path.contains(&q.directive).then_some(path)
    }

    fn witness(
        &mut self,
        q: &mut Query,
        lookup: DirectiveLookup,
        found: DeclId,
        path: Vec<DeclId>,
        selected: bool,
    ) {
        match self.moved_hit(found) {
            Ok(Some(moved)) => {
                let key = self.key(moved).map(Box::from);
                let witness = DirectiveWitness { lookup, found, moved, path, selected, key };
                if !q.witnesses.contains(&witness) {
                    q.witnesses.push(witness);
                }
            }
            Ok(None) => {}
            Err(decl) => q.gap(Some(lookup), DirectiveWitnessUnknown::Unkeyable(decl)),
        }
    }

    /// Lookups the compiler runs without a row: the qualified lookups in
    /// `std`, such as `std::initializer_list` ([dcl.init.list]), a
    /// comparison category ([cmp.categories]) or `std::tuple_size`
    /// ([dcl.struct.bind]). Allocation functions are global
    /// ([basic.stc.dynamic.general]), so no directive brings one.
    fn implicit_lookups(&mut self, q: &mut Query) {
        let ast = self.ast;
        let Some(std) = ast.symbols().get("std") else { return };
        let namespaces: Vec<DeclId> = ast
            .lookup
            .lookup_local(ast.tu, DeclName::ident(std))
            .iter()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Namespace)
            .map(|d| ast.primary_context(d))
            .collect();
        for ns in namespaces {
            if self.qualified_sees(q, ns) && self.any_hit(q, false) {
                q.gap(None, DirectiveWitnessUnknown::ImplicitLookup);
            }
        }
    }

    fn qualifier(&self, row: &Row<'_>) -> Qualifier {
        let ast = self.ast;
        let refs = &ast.written_refs;
        let Some(id) = row.entry else { return Qualifier::Unknown };
        let r = refs.get(id);
        let scope = |d: DeclId| {
            let target = ast.resolve_alias(ast.strip_shadow(d));
            match ast.decls.get(target).kind() {
                DeclKind::Namespace | DeclKind::TranslationUnit => {
                    Qualifier::Namespace(ast.primary_context(target))
                }
                _ => Qualifier::Class,
            }
        };
        match r.qualifier.link() {
            QualLink::None => Qualifier::None,
            QualLink::Global => Qualifier::Namespace(ast.tu),
            QualLink::Specifier => refs.specifier_namespace(id).map_or(Qualifier::Unknown, scope),
            QualLink::Entry(q) => refs.get(q).entity.map_or(Qualifier::Unknown, scope),
        }
    }

    /// Whether qualified lookup in `ns` follows the directive
    /// ([namespace.qual]/2): it inhabits a namespace that `ns` reaches.
    fn qualified_sees(&self, q: &mut Query, ns: DeclId) -> bool {
        if let Some(&sees) = q.qualified.get(&ns) {
            return sees;
        }
        let sees = self.forward(ns).contains(&q.holder);
        q.qualified.insert(ns, sees);
        sees
    }

    /// The namespaces whose lookup tables a lookup in `start` searches:
    /// inline namespaces and nominated namespaces, transitively.
    fn forward(&self, start: DeclId) -> FxHashSet<DeclId> {
        let lookup = &self.ast.lookup;
        let mut out = FxHashSet::default();
        let mut stack = vec![start];
        while let Some(ns) = stack.pop() {
            if out.insert(ns) {
                stack.extend_from_slice(lookup.inline_children(ns));
                stack.extend_from_slice(lookup.using_directives(ns));
            }
        }
        out
    }

    /// The scopes whose unqualified lookups can follow a directive of
    /// `holder`: the holder, the enclosing namespaces of an inline holder,
    /// and the scopes of directives nominating any of them.
    fn seen(&self, holder: DeclId) -> FxHashSet<DeclId> {
        let mut out = FxHashSet::default();
        let mut stack = vec![holder];
        while let Some(scope) = stack.pop() {
            if !out.insert(scope) {
                continue;
            }
            if self.ast.is_inline_namespace(scope)
                && let Some(parent) = self.parent_namespace(scope)
            {
                stack.push(parent);
            }
            if let Some(holders) = self.nominators.get(&scope) {
                stack.extend_from_slice(holders);
            }
        }
        out
    }

    /// Whether an unqualified lookup from `context` that found a
    /// declaration of namespace `home` stopped before any scope where the
    /// directive's names appear.
    ///
    /// Lookup stops at the first scope with a declaration. A declaration
    /// that lookup found existed then and is a member of `home`'s scope and
    /// the scopes of its inline parents. If one of those scopes encloses the
    /// lookup, and every scope of the lookup that can follow the directive
    /// strictly encloses it, the lookup stopped there first
    /// ([basic.lookup.unqual], [namespace.udir]/2).
    fn scope_stops_first(&self, q: &Query, context: Option<DeclId>, home: DeclId) -> bool {
        let ast = self.ast;
        let mut visible = vec![home];
        let mut ns = home;
        while ast.is_inline_namespace(ns) {
            let Some(parent) = self.parent_namespace(ns) else { break };
            visible.push(parent);
            ns = parent;
        }
        let mut lexical = Vec::new();
        let mut seeing = Vec::new();
        let mut cur = context;
        for _ in 0..MAX_WALK {
            let Some(d) = cur else { break };
            lexical.push(self.scope_of(d));
            let mut semantic = Some(d);
            for _ in 0..MAX_WALK {
                let Some(s) = semantic else { break };
                let s = self.scope_of(s);
                if q.seen.contains(&s) && !seeing.contains(&s) {
                    seeing.push(s);
                }
                semantic = ast.semantic_parent(s);
            }
            cur = ast.decls.lexical_ctx(d);
        }
        if cur.is_some() {
            return false;
        }
        if lexical.last() != Some(&ast.tu) {
            lexical.push(ast.tu);
        }
        if q.seen.contains(&ast.tu) && !seeing.contains(&ast.tu) {
            seeing.push(ast.tu);
        }
        if seeing.is_empty() {
            return true;
        }
        lexical
            .iter()
            .filter(|s| visible.contains(s))
            .any(|&s| seeing.iter().all(|&h| self.strictly_encloses(h, s)))
    }

    fn scope_of(&self, d: DeclId) -> DeclId {
        match self.ast.decls.get(d).kind() {
            DeclKind::Namespace => self.ast.primary_context(d),
            _ => d,
        }
    }

    fn strictly_encloses(&self, outer: DeclId, inner: DeclId) -> bool {
        let mut ns = inner;
        for _ in 0..MAX_WALK {
            let Some(parent) = self.parent_namespace(ns) else { return false };
            if parent == outer {
                return true;
            }
            ns = parent;
        }
        false
    }

    fn parent_namespace(&self, ns: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        if ns == ast.tu {
            return None;
        }
        let parent = ast.semantic_parent(ast.first(ns))?;
        matches!(ast.decls.get(parent).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            .then(|| ast.primary_context(parent))
    }

    /// The namespace whose scope holds `found` for ordinary lookup, or
    /// `None` for a block, class or template parameter scope, where lookup
    /// stops before any namespace.
    fn home_namespace(&self, found: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let mut parent = ast.semantic_parent(found)?;
        if ast.decls.get(parent).kind() == DeclKind::Enum {
            parent = ast.semantic_parent(parent)?;
        }
        matches!(ast.decls.get(parent).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            .then(|| ast.primary_context(parent))
    }

    /// The moved declaration that `found` denotes, names through its
    /// using-declarations, or targets as an alias. `Err` names a
    /// declaration without a key when none matched.
    fn moved_hit(&mut self, found: DeclId) -> Result<Option<DeclId>, DeclId> {
        let ast = self.ast;
        let entity = ast.first(ast.strip_shadow(found));
        let mut candidates = vec![entity];
        if let Some(template) = ast.described_template(entity) {
            candidates.push(ast.first(template));
        }
        if ast.decls.get(entity).kind() == DeclKind::NamespaceAlias {
            candidates.push(ast.first(ast.resolve_alias(entity)));
        }
        let mut raw = found;
        for _ in 0..MAX_WALK {
            if !matches!(
                ast.decls.get(raw).kind(),
                DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow
            ) {
                break;
            }
            if let Some(using) = ast.shadow_using(raw)
                && ast.decls.get(using).kind() == DeclKind::Using
            {
                candidates.push(ast.first(using));
            }
            let Some(next) = ast.shadow_named(raw) else { break };
            raw = next;
        }
        let mut unkeyable = None;
        for d in candidates {
            match self.is_moved(d) {
                Some(true) => return Ok(Some(d)),
                Some(false) => {}
                None => {
                    unkeyable.get_or_insert(d);
                }
            }
        }
        unkeyable.map_or(Ok(None), Err)
    }

    fn is_moved(&mut self, d: DeclId) -> Option<bool> {
        match &self.moved {
            Moved::Decls(decls) => Some(decls.contains(&d)),
            Moved::Keys { keys, rename } => {
                cached_key(&mut self.keys, self.ast, self.sm, *rename, d).map(|k| keys.contains(k))
            }
        }
    }

    /// The identity key of `d` under the moved set's namespace rule, from
    /// the index's cache.
    fn key(&mut self, d: DeclId) -> Option<&[u8]> {
        let rename = match &self.moved {
            Moved::Decls(_) => None,
            Moved::Keys { rename, .. } => *rename,
        };
        cached_key(&mut self.keys, self.ast, self.sm, rename, d)
    }
}

fn is_type(kind: DeclKind) -> bool {
    matches!(
        kind,
        DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::Enum
            | DeclKind::CXXRecord
            | DeclKind::ClassTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::UnresolvedUsingTypename
    )
}

/// The operator function names that the non-member lookup of an operator
/// token can find, or `None` for a spelling this table does not know.
/// Assignment, call, subscript and `->` take only member functions
/// ([over.ass], [over.call], [over.sub], [over.ref]); allocation functions
/// are global ([basic.stc.dynamic.general]); `.*` cannot be overloaded. A
/// comparison can select a rewritten `==` or `<=>` ([over.match.oper]/3.4).
fn operator_names(text: &str) -> Option<&'static [OverloadedOperator]> {
    use OverloadedOperator as O;
    Some(match text {
        "(" | "[" | "->" | "=" | ".*" => &[],
        _ if text.starts_with("new") || text.starts_with("delete") => &[],
        "+" => &[O::Plus],
        "-" => &[O::Minus],
        "*" => &[O::Star],
        "/" => &[O::Slash],
        "%" => &[O::Percent],
        "^" | "xor" => &[O::Caret],
        "&" | "bitand" => &[O::Amp],
        "|" | "bitor" => &[O::Pipe],
        "~" | "compl" => &[O::Tilde],
        "!" | "not" => &[O::Exclaim],
        "+=" => &[O::PlusEqual],
        "-=" => &[O::MinusEqual],
        "*=" => &[O::StarEqual],
        "/=" => &[O::SlashEqual],
        "%=" => &[O::PercentEqual],
        "^=" | "xor_eq" => &[O::CaretEqual],
        "&=" | "and_eq" => &[O::AmpEqual],
        "|=" | "or_eq" => &[O::PipeEqual],
        "<<" => &[O::LessLess],
        ">>" => &[O::GreaterGreater],
        "<<=" => &[O::LessLessEqual],
        ">>=" => &[O::GreaterGreaterEqual],
        "==" => &[O::EqualEqual],
        "!=" | "not_eq" => &[O::ExclaimEqual, O::EqualEqual],
        "<" => &[O::Less, O::Spaceship],
        ">" => &[O::Greater, O::Spaceship],
        "<=" => &[O::LessEqual, O::Spaceship],
        ">=" => &[O::GreaterEqual, O::Spaceship],
        "<=>" => &[O::Spaceship],
        "&&" | "and" => &[O::AmpAmp],
        "||" | "or" => &[O::PipePipe],
        "++" => &[O::PlusPlus],
        "--" => &[O::MinusMinus],
        "," => &[O::Comma],
        "->*" => &[O::ArrowStar],
        "co_await" => &[O::Coawait],
        _ => return None,
    })
}

fn cached_key<'k>(
    cache: &'k mut FxHashMap<DeclId, Option<Box<[u8]>>>,
    ast: &Ast,
    sm: &SourceManager,
    rename: Option<NamespaceRename<'_>>,
    d: DeclId,
) -> Option<&'k [u8]> {
    cache.entry(d).or_insert_with(|| decl_identity_key(ast, sm, d, rename)).as_deref()
}
