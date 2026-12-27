//! The lookups that reached moved declarations through one namespace
//! using-directive (spec/ast.md §18.16.7).

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::expr::TypeTrait;
use kiln_ast::ids::{DeclId, StmtId};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::stmt::StmtKind;
use kiln_ast::written_refs::{
    QualLink, QualStep, REF_DEPENDENT, REF_MEMBER, REF_UNRESOLVED, ROUTES_COMPLETE, RefLookup,
    RefRole, RefUdirPath, Route, RouteKind, RouteSetId, RouteState, SpecRefId, SubstKeyId,
    TokenLessCause, TokenLessId, TokenLessRole, TokenLessSelection, Unrecorded, WrittenRefId,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// using-declaration, or targets as a namespace alias. An enumerator
    /// of an unscoped enumeration denotes its enumeration, and a member of
    /// an anonymous union denotes the union ([dcl.enum]/11,
    /// [class.union.anon]/1).
    pub moved: DeclId,
    /// The using-directives of the route, in lookup order. The queried
    /// directive is one of them.
    pub path: Vec<DeclId>,
    /// Whether the row selected `found`. A definition-time candidate is
    /// never selected, and the specialization rows report its selection.
    /// An unselected candidate of a call or operator is not selected.
    pub selected: bool,
    /// The identity key of `moved` ([`decl_identity_key`]), under the
    /// namespace rule of [`MovedDeclarations::Keys`] (none for
    /// [`MovedDeclarations::Decls`]), or `None` when it has no key.
    pub key: Option<Box<[u8]>>,
}

/// Why a lookup may have reached a moved declaration through the directive
/// without a recorded route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// Overload resolution of a call or operator selected another
    /// declaration. Only the selection's routes are recorded, and a moved
    /// declaration of the looked-up name that the directive can reach may
    /// have been an unselected candidate found through it.
    UnrecordedCandidates,
}

/// One reason that a witness list cannot be exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// The `:` of every expansion statement, once a row needs them.
    expansion_colons: Option<FxHashSet<Loc>>,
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
    /// Where the row's name is, which the scopes of its lookup depend on.
    at: Option<Loc>,
    /// Where the lookup ran, when that is proven: a lookup there sees only
    /// the declarations before it.
    ran_at: Option<Loc>,
    call: Call,
}

impl Row<'_> {
    fn resolved(&self) -> bool {
        !self.unresolved && (self.entity.is_some() || self.how == RefLookup::Builtin)
    }
}

/// Whether a row's lookup fed overload resolution, whose complete route
/// set holds only the selection's routes (spec/ast.md §18.16).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Call {
    /// Not a call, or a lookup whose route set holds every candidate.
    No,
    /// An unqualified name that can name a function.
    Name,
    /// The non-member lookup of an operator or literal operator, which
    /// ignores class members ([over.match.oper]/3.2, [over.literal]).
    Operator,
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
    nominee: DeclId,
    /// The namespace where the directive's names appear to unqualified
    /// lookup, for a namespace-scope directive.
    appear: Option<DeclId>,
    /// Namespaces whose members lookup through the directive can find.
    reach: FxHashSet<DeclId>,
    /// Scopes whose lookups can use the directive.
    seen: FxHashSet<DeclId>,
    names: FxHashMap<(DeclName, bool), bool>,
    any: [Option<bool>; 2],
    qualified: FxHashMap<DeclId, bool>,
    /// The moved declarations (or ones without a key) that the directive
    /// reaches under each name, with the namespaces whose tables hold them.
    candidates: FxHashMap<DeclName, Vec<(DeclId, Vec<DeclId>)>>,
    witnesses: Vec<DirectiveWitness>,
    /// The witnesses so far, by lookup, found, moved and path.
    witnessed: FxHashSet<(DirectiveLookup, DeclId, DeclId, Vec<DeclId>)>,
    gaps: Vec<DirectiveWitnessGap>,
    gapped: FxHashSet<DirectiveWitnessGap>,
}

impl Query {
    fn gap(&mut self, lookup: Option<DirectiveLookup>, reason: DirectiveWitnessUnknown) {
        let gap = DirectiveWitnessGap { lookup, reason };
        if self.gapped.insert(gap) {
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
        Self { ast, sm, moved, keys: FxHashMap::default(), nominators, expansion_colons: None }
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
            nominee,
            appear: self.appears_in(holder, nominee),
            reach: self.forward(nominee),
            seen: self.seen(holder),
            names: FxHashMap::default(),
            any: [None; 2],
            qualified: FxHashMap::default(),
            candidates: FxHashMap::default(),
            witnesses: Vec::new(),
            witnessed: FxHashSet::default(),
            gaps: Vec::new(),
            gapped: FxHashSet::default(),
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
                at: Some(r.range.lo),
                ran_at: Some(r.range.lo),
                call: self.entry_call(id),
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
                at: Some(entry.range.lo),
                ran_at: Some(entry.range.lo),
                call: self.entry_call(r.entry),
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
                    at: Some(entry.range.lo),
                    ran_at: Some(entry.range.lo),
                    call: self.entry_call(r.entry),
                };
                self.row(q, &row, &|route| refs.subst_route_selected(r, route));
            }
        }
    }

    fn scan_token_less(&mut self, q: &mut Query) {
        let ast = self.ast;
        let refs = &ast.written_refs;
        for (id, r) in refs.token_less_entries() {
            // A deleted defaulted comparison's lookups ran when its class
            // was completed or it was used, not at its declarator-id.
            let ran_at = if self.function_cause(r).is_some() { None } else { token_less_ran_at(r) };
            match self.anchor(r) {
                Anchor::No => {}
                Anchor::Clear => continue,
                anchor @ (Anchor::Operators(ops) | Anchor::LateOperators(ops)) => {
                    let early = matches!(anchor, Anchor::Operators(_))
                        && ran_at.is_some_and(|at| tu_order(self.sm, at, q.at) == TuOrder::Before);
                    if !early
                        && ops.iter().any(|&op| self.name_hit(q, DeclName::operator(op), false))
                    {
                        q.gap(
                            Some(DirectiveLookup::TokenLess(id)),
                            DirectiveWitnessUnknown::ImplicitLookup,
                        );
                    }
                    continue;
                }
            }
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
                at: Some(r.loc),
                ran_at,
                // Range-for `begin`/`end` and structured-binding `get` use
                // argument-dependent lookup only ([stmt.ranged]/1,
                // [dcl.struct.bind]/4); the other selections are member or
                // `std` lookups.
                call: match r.role {
                    TokenLessRole::RangeNe
                    | TokenLessRole::RangeInc
                    | TokenLessRole::RangeDeref
                    | TokenLessRole::OperatorCoAwait
                    | TokenLessRole::DefaultedCmpMember
                        if !r.is_dependent() =>
                    {
                        Call::Operator
                    }
                    _ => Call::No,
                },
            };
            let selected = r.found.or(r.entity).map(|d| ast.first(ast.strip_shadow(d)));
            self.row(q, &row, &|route| {
                Some(route.found) == r.found.or(r.entity)
                    || Some(ast.first(ast.strip_shadow(route.found))) == selected
            });
        }
    }

    /// What the construct of an on-demand anchor row looks up (spec/ast.md
    /// §18.16.7). An anchor row (`decl-init`, `lambda-capture`,
    /// `decltype-scope`, `return-init`, `type-query`, `throw-init`,
    /// `new-init`) records no selection: it is where the construct's
    /// substitution attempts are placed (§18.15.2). The construct's own
    /// lookups are class member lookups of constructors, conversion
    /// functions and destructors ([over.match.ctor], [over.match.copy],
    /// [over.match.conv], [class.dtor]), which no directive reaches, or
    /// have rows of their own: its written names, the rows of its
    /// substitutions and instantiations, its conversion, constructor,
    /// allocation, structured-binding and range-for rows, and the unit's
    /// lookups in `std`. Three kinds of construct also look up non-member
    /// operators without a row: an expansion statement over an iterator
    /// ([stmt.expand]/5.2), a type trait that forms a comparison or an
    /// indirection ([`type_query`]), and a deleted defaulted comparison,
    /// whose subobject comparisons' attempts go to a `decl-init` row at its
    /// declarator-id (§18.15.2). Sema makes such a trait's row whenever its
    /// evaluation ran those lookups, and the deleted comparison's row
    /// whenever its subobject comparisons looked up non-member operators
    /// (WP-5437).
    fn anchor(&mut self, r: &TokenLessSelection) -> Anchor {
        if r.entity.is_some()
            || r.found.is_some()
            || r.how != RefLookup::None
            || r.routes.is_some()
            || r.udir.is_some()
            || r.adl.is_some()
        {
            return Anchor::No;
        }
        match r.role {
            // At the `:` of an expansion statement, the iterating form
            // looks up `+`, `-`, `!=`, `++` and `*` on its iterator.
            TokenLessRole::DeclInit if self.expansion_colon(r.loc) => {
                Anchor::Operators(EXPANSION_OPERATORS)
            }
            // The row of a function is a defaulted comparison's
            // (`Sema::attach_cmp_attempts`).
            TokenLessRole::DeclInit => {
                self.function_cause(r).map_or(Anchor::Clear, |f| self.comparison(f))
            }
            TokenLessRole::LambdaCapture
            | TokenLessRole::DecltypeScope
            | TokenLessRole::ReturnInit
            | TokenLessRole::ThrowInit
            | TokenLessRole::NewInit => Anchor::Clear,
            // A row a failed deduction kept is at its call, or at the
            // place that holds it, or has no position, and names its
            // trait by index (WP-5437).
            TokenLessRole::TypeQuery => {
                let word = r.kept_type_query_keyword().or_else(|| word_at(self.sm, r.loc));
                if word.is_none() && completing_punctuator_at(self.sm, r.loc) {
                    Anchor::Clear
                } else {
                    type_query(word)
                }
            }
            _ => Anchor::No,
        }
    }

    /// The function that caused row `r`, if any.
    fn function_cause(&self, r: &TokenLessSelection) -> Option<DeclId> {
        let TokenLessCause::Decl(d) = r.cause else { return None };
        self.ast.decls.function(d).is_some().then_some(d)
    }

    /// The operators a defaulted comparison `f` looks up for its subobject
    /// comparisons, from the class's context ([class.compare.default]): `==`
    /// for `==` ([class.eq]), `x @ y` with its rewritten candidates for a
    /// secondary comparison ([class.compare.secondary]), and `<=>`, or the
    /// `==` and `<` of a synthesized three-way comparison, for `<=>`
    /// ([class.spaceship]). It may run after a later directive, when the
    /// comparison is first used, so the row has no position. A function
    /// that is none of these is read as a lookup of any name.
    fn comparison(&self, f: DeclId) -> Anchor {
        use OverloadedOperator as O;
        let ops: &'static [O] = match self.ast.decls.get(f).name().as_operator() {
            Some(O::EqualEqual) => &[O::EqualEqual],
            Some(O::ExclaimEqual) => &[O::ExclaimEqual, O::EqualEqual],
            Some(O::Less) => &[O::Less, O::Spaceship],
            Some(O::LessEqual) => &[O::LessEqual, O::Spaceship],
            Some(O::Greater) => &[O::Greater, O::Spaceship],
            Some(O::GreaterEqual) => &[O::GreaterEqual, O::Spaceship],
            Some(O::Spaceship) => &[O::Spaceship, O::EqualEqual, O::Less],
            _ => return Anchor::No,
        };
        Anchor::LateOperators(ops)
    }

    /// Whether `loc` is the `:` of an expansion statement.
    fn expansion_colon(&mut self, loc: Loc) -> bool {
        let stmts = &self.ast.stmts;
        self.expansion_colons
            .get_or_insert_with(|| {
                (0..=stmts.len())
                    .filter_map(|i| StmtId::try_new(u32::try_from(i).ok()?))
                    .filter(|&s| stmts.get(s).kind() == StmtKind::CXXExpansionStmt)
                    .map(|s| stmts.expansion_data(s).colon)
                    .collect()
            })
            .contains(&loc)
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
                    self.unselected_candidates(q, row, set);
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

    /// How the lookup of a non-dependent entry feeds overload resolution.
    /// A dependent entry's definition-time candidates are its
    /// [`DirectiveLookup::Definition`] lookups.
    fn entry_call(&self, id: WrittenRefId) -> Call {
        let r = self.ast.written_refs.get(id);
        if r.flags & (REF_DEPENDENT | REF_MEMBER) != 0 {
            return Call::No;
        }
        match r.role {
            RefRole::Expr | RefRole::Template => Call::Name,
            RefRole::Operator | RefRole::UdSuffix => Call::Operator,
            _ => Call::No,
        }
    }

    /// The unselected candidates of a resolved call or operator row with a
    /// complete route set, which holds only the selection's routes
    /// (spec/ast.md §18.16.7).
    ///
    /// Unqualified lookup of the name stops at the first scope with a
    /// declaration of it, and every declaration of the name there is a
    /// candidate ([basic.lookup.unqual], [over.match.call]). A moved
    /// declaration that the directive reaches under the name, declared
    /// before the lookup in the namespace where an ordinary route of the
    /// selection found it through the directive, was such a candidate: it
    /// is a witness that is not selected. Any other moved declaration
    /// that the lookup may have found is a gap, unless an ordinary route
    /// shows that the lookup stopped before the directive's names.
    fn unselected_candidates(&mut self, q: &mut Query, row: &Row<'_>, set: RouteSetId) {
        let ast = self.ast;
        let refs = &ast.written_refs;
        // A lookup before the directive cannot use it.
        if row.call == Call::No
            || !row.resolved()
            || row.at.is_some_and(|at| tu_order(self.sm, at, q.at) == TuOrder::Before)
        {
            return;
        }
        if self.recorded_candidates(q, row, set) {
            return;
        }
        if row.call == Call::Name {
            // A class member, built-in or qualified selection: lookup
            // stopped in a class, or the route set lists every candidate.
            if !matches!(row.how, RefLookup::Unqualified | RefLookup::Adl | RefLookup::Both) {
                return;
            }
            let Some(selected) = row.found.or(row.entity) else { return };
            // Lookup that finds no function has one result and performs
            // no argument-dependent lookup ([basic.lookup.argdep]/3), and
            // ordinary lookup that selected a class member stopped in the
            // class.
            if !self.function_like(selected)
                || (row.how == RefLookup::Unqualified && self.home_namespace(selected).is_none())
            {
                return;
            }
        }
        if !matches!(self.qualifier(row), Qualifier::None | Qualifier::Unknown) {
            return;
        }
        if !self.sees(q, row) {
            return;
        }
        let routes = refs.routes_of(set);
        for route in routes {
            let RouteKind::Ordinary { scope, .. } = route.kind else { continue };
            if !matches!(
                ast.decls.get(scope).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) {
                // Lookup stopped in a block scope.
                return;
            }
            if self
                .home_namespace(route.found)
                .is_some_and(|home| self.scope_stops_first(q, row, home))
            {
                return;
            }
        }
        let names = match self.names(row) {
            Names::List(names) => names,
            Names::Any => {
                if self.any_hit(q, false) {
                    q.gap(Some(row.lookup), DirectiveWitnessUnknown::UnrecordedCandidates);
                }
                return;
            }
        };
        let sm = self.sm;
        let same = |a: DeclId, b: DeclId| {
            a == b || ast.first(ast.strip_shadow(a)) == ast.first(ast.strip_shadow(b))
        };
        for name in names {
            let candidates = self.candidates(q, name);
            if candidates.is_empty() || self.name_stops_first(q, row, name) {
                continue;
            }
            let reaches = self.name_reaches_directive(q, row, name);
            for (cand, tables) in candidates {
                if routes.iter().any(|route| same(route.found, cand)) {
                    continue;
                }
                // A declaration whose order against the use is not proven
                // counts as possibly declared before it, and only a proven
                // order lets a route prove the candidate.
                let order = |d: DeclId| {
                    row.at.map_or(TuOrder::Unknown, |at| tu_order(sm, ast.decls.get(d).loc(), at))
                };
                let declared = order(cand) == TuOrder::Before;
                if order(cand) == TuOrder::After
                    && order(ast.first(ast.strip_shadow(cand))) == TuOrder::After
                {
                    continue;
                }
                // A class or enumeration name is hidden by the function
                // found in the same scope ([basic.scope.hiding]/2).
                let hidden = is_type(ast.decls.get(ast.strip_shadow(cand)).kind());
                let proof = routes
                    .iter()
                    .find_map(|route| {
                        (declared
                            && matches!(route.kind, RouteKind::Ordinary { .. })
                            && self
                                .home_namespace(route.found)
                                .is_some_and(|ns| tables.contains(&ns)))
                        .then(|| self.route_path(q, route))
                        .flatten()
                    })
                    .or_else(|| {
                        (declared && reaches && tables.contains(&q.nominee))
                            .then(|| vec![q.directive])
                    });
                match proof {
                    Some(_) if hidden => {}
                    Some(path) => self.witness(q, row.lookup, cand, path, false),
                    None => q.gap(Some(row.lookup), DirectiveWitnessUnknown::UnrecordedCandidates),
                }
            }
        }
    }

    /// Reads the recorded candidate routes through using-directives of a
    /// call or operator row's unqualified lookup (spec/ast.md §18.16.7,
    /// WP-5417). A per-specialization or substitution row uses its entry's:
    /// a non-dependent name is bound at the definition. Each candidate
    /// route through the directive to a moved declaration that the
    /// selection did not find is a witness with `selected: false`. Returns
    /// false when the set is missing or incomplete.
    fn recorded_candidates(&mut self, q: &mut Query, row: &Row<'_>, set: RouteSetId) -> bool {
        let ast = self.ast;
        let refs = &ast.written_refs;
        let cands = match row.lookup {
            DirectiveLookup::TokenLess(id) => refs.token_less_udir_candidates(id),
            DirectiveLookup::Definition { .. } => None,
            _ => row.entry.and_then(|id| refs.udir_candidates(id)),
        };
        let Some(cands) = cands.filter(|&c| refs.route_flags_of(c) & ROUTES_COMPLETE != 0) else {
            return false;
        };
        let same = |a: DeclId, b: DeclId| {
            a == b || ast.first(ast.strip_shadow(a)) == ast.first(ast.strip_shadow(b))
        };
        let selection = refs.routes_of(set);
        for route in refs.routes_of(cands) {
            // The selection's own routes are reported from its route set.
            if selection.iter().any(|s| same(s.found, route.found)) {
                continue;
            }
            if let Some(path) = self.route_path(q, route) {
                self.witness(q, row.lookup, route.found, path, false);
            }
        }
        true
    }

    /// The nearest namespace that encloses both a namespace-scope
    /// directive's scope and its nominated namespace, where the nominated
    /// names appear to unqualified lookup ([namespace.udir]/2).
    fn appears_in(&self, holder: DeclId, nominee: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        if !matches!(ast.decls.get(holder).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
        {
            return None;
        }
        let mut nominee_scopes = vec![nominee];
        let mut ns = nominee;
        for _ in 0..MAX_WALK {
            let Some(parent) = self.parent_namespace(ns) else { break };
            nominee_scopes.push(parent);
            ns = parent;
        }
        let mut ns = holder;
        for _ in 0..MAX_WALK {
            if nominee_scopes.contains(&ns) {
                return Some(ns);
            }
            ns = self.parent_namespace(ns)?;
        }
        None
    }

    /// Whether the unqualified lookup of `name` for a call or operator
    /// row provably reaches the namespace where the directive's names
    /// appear: the use is in the directive's namespace, and no scope of the
    /// use inside that namespace can hold a declaration of `name` or
    /// another directive's names. Class members are ignored by the
    /// non-member operator lookup, and a call that ran argument-dependent
    /// lookup found no class member and no block-scope function
    /// ([over.match.oper]/3.2, [basic.lookup.argdep]/3).
    fn name_reaches_directive(&self, q: &Query, row: &Row<'_>, name: DeclName) -> bool {
        let ast = self.ast;
        let (Some(at), Some(appear)) = (row.at, q.appear) else { return false };
        let ignores_classes =
            row.call == Call::Operator || matches!(row.how, RefLookup::Adl | RefLookup::Both);
        let mut cur = row.context;
        let mut inside_holder = false;
        for _ in 0..MAX_WALK {
            let Some(d) = cur else { return false };
            let s = self.scope_of(d);
            if s == q.holder {
                inside_holder = true;
            }
            if s == appear {
                return inside_holder;
            }
            let declared = ast.lookup.lookup_local(s, name);
            match ast.decls.get(s).kind() {
                DeclKind::Namespace => {
                    // Unless proven later, a declaration may stop the lookup.
                    let visible = declared.iter_ordinary().any(|d| {
                        tu_order(self.sm, ast.decls.get(d).loc(), at) != TuOrder::After
                            || tu_order(self.sm, ast.decls.get(ast.first(d)).loc(), at)
                                != TuOrder::After
                    });
                    let nominee = ast.primary_context(q.nominee);
                    if visible
                        || ast
                            .lookup
                            .using_directives(s)
                            .iter()
                            .any(|&n| ast.primary_context(n) != nominee)
                    {
                        return false;
                    }
                }
                DeclKind::TranslationUnit => return false,
                DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
                    if ignores_classes => {}
                // A block or template parameter scope: a call that ran
                // argument-dependent lookup found nothing there, and an
                // operator lookup finds no declaration of the name.
                _ if (row.call == Call::Name && ignores_classes) || declared.is_empty() => {}
                _ => return false,
            }
            let Ok(next) = self.lookup_parent(d, row.at) else { return false };
            cur = next;
        }
        false
    }

    /// Whether `d` is a function or function template, or a using-shadow
    /// of one.
    fn function_like(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let d = ast.strip_shadow(d);
        matches!(
            ast.decls.get(d).kind(),
            DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
                | DeclKind::FunctionTemplate
        ) || ast
            .described_template(d)
            .is_some_and(|t| ast.decls.get(t).kind() == DeclKind::FunctionTemplate)
    }

    /// The moved declarations, or ones without a key, that ordinary lookup
    /// through the directive reaches under `name`, each with the
    /// namespaces whose tables hold it (an inline namespace's member is
    /// also in its enclosing namespace's table). A hidden friend is visible
    /// only to argument-dependent lookup.
    fn candidates(&mut self, q: &mut Query, name: DeclName) -> Vec<(DeclId, Vec<DeclId>)> {
        if let Some(found) = q.candidates.get(&name) {
            return found.clone();
        }
        let ast = self.ast;
        let mut decls: Vec<(DeclId, Vec<DeclId>)> = Vec::new();
        for &ns in &q.reach {
            for d in ast.lookup.lookup_local(ns, name).iter_ordinary() {
                match decls.iter_mut().find(|(seen, _)| *seen == d) {
                    Some((_, tables)) => tables.push(ns),
                    None => decls.push((d, vec![ns])),
                }
            }
        }
        decls.retain(|&(d, _)| !matches!(self.moved_hit(d), Ok(None)));
        q.candidates.insert(name, decls.clone());
        decls
    }

    /// Whether the unqualified lookup of `name` for the row stops in a
    /// namespace scope of the use before the directive's names appear: a
    /// namespace that every scope of the use that can follow the directive
    /// strictly encloses, and that declares `name` visibly before the use
    /// ([basic.lookup.unqual]/2, [namespace.udir]/2).
    fn name_stops_first(&self, q: &Query, row: &Row<'_>, name: DeclName) -> bool {
        let ast = self.ast;
        let Some(at) = row.at else { return false };
        let Some((lexical, seeing)) = self.lookup_scopes(q, row) else { return false };
        if seeing.is_empty() {
            return true;
        }
        lexical
            .iter()
            .filter(|&&s| {
                matches!(ast.decls.get(s).kind(), DeclKind::Namespace)
                    && seeing.iter().all(|&h| self.strictly_encloses(h, s))
            })
            .any(|&s| {
                ast.lookup
                    .lookup_local(s, name)
                    .iter_ordinary()
                    .any(|d| tu_order(self.sm, ast.decls.get(d).loc(), at) == TuOrder::Before)
            })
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
    ///
    /// A token-less selection outside a template runs where its construct
    /// is, except the ones whose lookups may run later
    /// ([`token_less_ran_at`]).
    fn before_directive(&self, q: &Query, row: &Row<'_>) -> bool {
        row.ran_at.is_some_and(|at| tu_order(self.sm, at, q.at) == TuOrder::Before)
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
            Qualifier::None => !self.scope_stops_first(q, row, home),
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
        if let Some(path) = self.route_path(q, route) {
            self.witness(q, lookup, route.found, path, selected);
        }
    }

    /// The written directives of a route, if they hold the queried one.
    fn route_path(&self, q: &Query, route: &Route) -> Option<Vec<DeclId>> {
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
        path.contains(&q.directive).then_some(path)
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
                if q.witnessed.insert((lookup, found, moved, path.clone())) {
                    let key = self.key(moved).map(Box::from);
                    q.witnesses.push(DirectiveWitness {
                        lookup,
                        found,
                        moved,
                        path,
                        selected,
                        key,
                    });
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

    /// Whether the row's unqualified lookup, which found a declaration of
    /// namespace `home`, stopped before any scope where the directive's
    /// names appear.
    ///
    /// Lookup stops at the first scope with a declaration. A declaration
    /// that lookup found existed then and is a member of `home`'s scope and
    /// the scopes of its inline parents. If one of those scopes encloses the
    /// lookup, and every scope of the lookup that can follow the directive
    /// strictly encloses it, the lookup stopped there first
    /// ([basic.lookup.unqual], [namespace.udir]/2).
    fn scope_stops_first(&self, q: &Query, row: &Row<'_>, home: DeclId) -> bool {
        let ast = self.ast;
        let mut visible = vec![home];
        let mut ns = home;
        while ast.is_inline_namespace(ns) {
            let Some(parent) = self.parent_namespace(ns) else { break };
            visible.push(parent);
            ns = parent;
        }
        let Some((lexical, seeing)) = self.lookup_scopes(q, row) else { return false };
        if seeing.is_empty() {
            return true;
        }
        lexical
            .iter()
            .filter(|s| visible.contains(s))
            .any(|&s| seeing.iter().all(|&h| self.strictly_encloses(h, s)))
    }

    /// Whether the row's unqualified lookup can follow the directive.
    fn sees(&self, q: &Query, row: &Row<'_>) -> bool {
        self.lookup_scopes(q, row).is_none_or(|(_, seeing)| !seeing.is_empty())
    }

    /// The scopes of the row's unqualified lookup, inner first
    /// ([`Self::lookup_parent`]), and the scopes of the lookup that can
    /// follow the directive. `None` when the walk did not reach the
    /// translation unit.
    fn lookup_scopes(&self, q: &Query, row: &Row<'_>) -> Option<(Vec<DeclId>, Vec<DeclId>)> {
        let ast = self.ast;
        let mut lexical = Vec::new();
        let mut seeing = Vec::new();
        let mut cur = row.context;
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
            cur = self.lookup_parent(d, row.at).ok()?;
        }
        if cur.is_some() {
            return None;
        }
        if lexical.last() != Some(&ast.tu) {
            lexical.push(ast.tu);
        }
        if q.seen.contains(&ast.tu) && !seeing.contains(&ast.tu) {
            seeing.push(ast.tu);
        }
        Some((lexical, seeing))
    }

    /// The scope that an unqualified lookup at `at` searches after the
    /// scope of `d`, which encloses `at`: the lexical parent, except after
    /// the qualified declarator-id of a declaration at namespace scope.
    /// The names after it (parameters, trailing return type, default
    /// arguments, member initializers and body, or a static data member's
    /// initializer) are looked up in the scope it names and that scope's
    /// enclosing scopes, which include the lexical ones ([basic.lookup.unqual]/1,
    /// [class.mfct]/1, [class.static.data]/3, [namespace.memdef]/2). Its
    /// leading decl-specifiers and the qualifier itself are not after it.
    /// The same holds in a class defined with a qualified class-head-name.
    /// A friend declaration is lexically in its class ([class.friend]/7)
    /// and keeps the lexical walk. `Err` when the order of `at` and the
    /// declarator-id is not proven.
    fn lookup_parent(&self, d: DeclId, at: Option<Loc>) -> Result<Option<DeclId>, Unproven> {
        let ast = self.ast;
        let lexical = ast.decls.lexical_ctx(d);
        if ast.decl_qualifier(d).is_none() || !lexical.is_some_and(|l| self.at_namespace_scope(l)) {
            return Ok(lexical);
        }
        let Some(at) = at else { return Err(Unproven) };
        match tu_order(self.sm, ast.decls.get(d).loc(), at) {
            TuOrder::Before => ast.semantic_parent(d).map(Some).ok_or(Unproven),
            TuOrder::After => Ok(lexical),
            TuOrder::Unknown => Err(Unproven),
        }
    }

    /// Whether lexical context `l` is a namespace scope, looking through
    /// linkage specifications and `export` declarations.
    fn at_namespace_scope(&self, l: DeclId) -> bool {
        let ast = self.ast;
        let mut l = l;
        for _ in 0..MAX_WALK {
            match ast.decls.get(l).kind() {
                DeclKind::Namespace | DeclKind::TranslationUnit => return true,
                DeclKind::LinkageSpec | DeclKind::Export => {
                    let Some(parent) = ast.decls.lexical_ctx(l) else { return false };
                    l = parent;
                }
                _ => return false,
            }
        }
        false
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
    ///
    /// An enumeration and an anonymous union declare their members in the
    /// enclosing scope ([dcl.enum]/11, [class.union.anon]/1).
    fn home_namespace(&self, found: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let mut parent = ast.semantic_parent(found)?;
        if ast.decls.get(parent).kind() == DeclKind::Enum {
            parent = ast.semantic_parent(parent)?;
        }
        for _ in 0..MAX_WALK {
            if !(ast.decls.get(parent).kind() == DeclKind::CXXRecord
                && ast.is_anonymous_record(parent))
            {
                break;
            }
            parent = ast.semantic_parent(parent)?;
        }
        matches!(ast.decls.get(parent).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            .then(|| ast.primary_context(parent))
    }

    /// The moved declaration that `found` denotes, names through its
    /// using-declarations, or targets as an alias. `Err` names a
    /// declaration without a key when none matched.
    ///
    /// An enumerator of an unscoped enumeration is declared in the
    /// enclosing scope and moves with its enumeration ([dcl.enum]/11), and
    /// a member of an anonymous union is a member of the enclosing scope
    /// that moves with the union ([class.union.anon]/1), so each also
    /// denotes its enumeration or anonymous record.
    fn moved_hit(&mut self, found: DeclId) -> Result<Option<DeclId>, DeclId> {
        let ast = self.ast;
        let entity = ast.first(ast.strip_shadow(found));
        let mut candidates = vec![entity];
        if let Some(template) = ast.described_template(entity) {
            candidates.push(ast.first(template));
        }
        match ast.decls.get(entity).kind() {
            DeclKind::NamespaceAlias => candidates.push(ast.first(ast.resolve_alias(entity))),
            DeclKind::EnumConstant => {
                if let Some(en) = ast.semantic_parent(entity)
                    && ast.decls.get(en).kind() == DeclKind::Enum
                    && !ast.is_scoped_enum(en)
                {
                    candidates.push(ast.first(en));
                }
            }
            DeclKind::IndirectField => {
                for field in ast.lists.iter::<DeclId>(ast.indirect_field_chain(entity)) {
                    if let Some(record) = ast.semantic_parent(field)
                        && ast.is_anonymous_record(record)
                    {
                        candidates.push(ast.first(record));
                    }
                }
            }
            DeclKind::Field => {
                let mut parent = ast.semantic_parent(entity);
                for _ in 0..MAX_WALK {
                    let Some(record) = parent else { break };
                    if !(ast.decls.get(record).kind() == DeclKind::CXXRecord
                        && ast.is_anonymous_record(record))
                    {
                        break;
                    }
                    candidates.push(ast.first(record));
                    parent = ast.semantic_parent(record);
                }
            }
            _ => {}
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

/// An order or scope that could not be proven.
#[derive(Debug)]
struct Unproven;

/// What the construct of an on-demand anchor row looks up.
#[derive(Clone, Copy)]
enum Anchor {
    /// Not an anchor row: the row is read as a lookup.
    No,
    /// No lookup without a row of its own can use a directive.
    Clear,
    /// The non-member lookups of these operators run without a row, where
    /// the row's construct is.
    Operators(&'static [OverloadedOperator]),
    /// The same, at a position that is not proven.
    LateOperators(&'static [OverloadedOperator]),
}

/// The operators an iterating expansion statement uses on its iterator:
/// `begin + i`, `begin - begin` and `end - begin`, `begin + i != end` (or
/// a rewritten `==`), `++begin` and `*iter` ([stmt.expand]/5.2).
const EXPANSION_OPERATORS: &[OverloadedOperator] = &[
    OverloadedOperator::Plus,
    OverloadedOperator::Minus,
    OverloadedOperator::ExclaimEqual,
    OverloadedOperator::EqualEqual,
    OverloadedOperator::PlusPlus,
    OverloadedOperator::Star,
];

/// The lookups of a `type-query` row's operator or trait keyword.
/// `sizeof`, `alignof`, `typeid` and the like complete and instantiate
/// types, whose lookups have rows. The cleared traits read types and
/// classes, or form an initialization, assignment or destruction, which
/// look up constructors, conversion functions, assignment operators and
/// destructors as class members only, and `=` has no non-member
/// candidates ([over.match.oper]/3.2). The comparison traits look up
/// their non-member operators from the translation unit, and so do
/// `__is_invocable` and `__is_nothrow_invocable` for the `*t1` of a
/// pointer to member whose object is not of its class ([func.require]/1.3,
/// /1.6). `switch`, `asm`, a coroutine keyword, `__builtin_offsetof` and
/// `__builtin_va_arg` have a row only for the class they complete, or for
/// the promise's initialization, which looks up class members only
/// (WP-5819). `decltype` has one only as the type of a non-type template
/// parameter (`template <decltype(e) V>`), for the class whose structure
/// is checked. A trait that such a check runs, or whose operand is written
/// `decltype(...)`, has a row of its own at its keyword, or one that names
/// it (WP-5437). Any other keyword is read as a lookup of any name.
#[allow(clippy::too_many_lines)] // One line per trait.
fn type_query(word: Option<&str>) -> Anchor {
    let Some(word) = word else { return Anchor::No };
    if matches!(
        word,
        "sizeof"
            | "alignof"
            | "_Alignof"
            | "__alignof"
            | "__alignof__"
            | "__datasizeof"
            | "vec_step"
            | "typeid"
            | "switch"
            | "asm"
            | "__asm"
            | "__asm__"
            | "co_await"
            | "co_yield"
            | "co_return"
            | "decltype"
            | "__builtin_offsetof"
            | "__builtin_va_arg"
    ) {
        return Anchor::Clear;
    }
    // `__builtin_invoke`'s `*t1` on an object not of the member's class.
    if word == "__builtin_invoke" {
        return Anchor::Operators(&[OverloadedOperator::Star]);
    }
    let Some(t) = TypeTrait::from_name(word) else { return Anchor::No };
    let operator = match t {
        TypeTrait::IsTriviallyEqualityComparable => "==",
        TypeTrait::LtSynthesizesFromSpaceship => "<",
        TypeTrait::LeSynthesizesFromSpaceship => "<=",
        TypeTrait::GtSynthesizesFromSpaceship => ">",
        TypeTrait::GeSynthesizesFromSpaceship => ">=",
        TypeTrait::IsInvocable | TypeTrait::IsNothrowInvocable => "*",
        // Each of these is listed, so that a new trait gets a decision.
        TypeTrait::HasNothrowAssign
        | TypeTrait::HasNothrowConstructor
        | TypeTrait::HasNothrowCopy
        | TypeTrait::HasNothrowMoveAssign
        | TypeTrait::HasTrivialAssign
        | TypeTrait::HasTrivialDefaultConstructor
        | TypeTrait::HasTrivialCopy
        | TypeTrait::HasTrivialDestructor
        | TypeTrait::HasTrivialMoveAssign
        | TypeTrait::HasTrivialMoveConstructor
        | TypeTrait::HasUniqueObjectRepresentations
        | TypeTrait::HasVirtualDestructor
        | TypeTrait::IsAbstract
        | TypeTrait::IsAggregate
        | TypeTrait::IsArithmetic
        | TypeTrait::IsArray
        | TypeTrait::IsBoundedArray
        | TypeTrait::IsClass
        | TypeTrait::IsCompleteType
        | TypeTrait::IsCompound
        | TypeTrait::IsConst
        | TypeTrait::IsDestructible
        | TypeTrait::IsEmpty
        | TypeTrait::IsEnum
        | TypeTrait::IsFinal
        | TypeTrait::IsFloatingPoint
        | TypeTrait::IsFunction
        | TypeTrait::IsFundamental
        | TypeTrait::IsIntegral
        | TypeTrait::IsLiteral
        | TypeTrait::IsLiteralType
        | TypeTrait::IsLvalueReference
        | TypeTrait::IsMemberFunctionPointer
        | TypeTrait::IsMemberObjectPointer
        | TypeTrait::IsMemberPointer
        | TypeTrait::IsNothrowDestructible
        | TypeTrait::IsNullptr
        | TypeTrait::IsObject
        | TypeTrait::IsPod
        | TypeTrait::IsPointer
        | TypeTrait::IsPolymorphic
        | TypeTrait::IsReference
        | TypeTrait::IsReferenceable
        | TypeTrait::IsRvalueReference
        | TypeTrait::IsScalar
        | TypeTrait::IsScopedEnum
        | TypeTrait::IsSigned
        | TypeTrait::IsStandardLayout
        | TypeTrait::IsTrivial
        | TypeTrait::IsTriviallyCopyable
        | TypeTrait::IsTriviallyDestructible
        | TypeTrait::IsTriviallyRelocatable
        | TypeTrait::IsUnboundedArray
        | TypeTrait::IsUnion
        | TypeTrait::IsUnsigned
        | TypeTrait::IsVoid
        | TypeTrait::IsVolatile
        | TypeTrait::CanPassInRegs
        | TypeTrait::IsBitwiseCloneable
        | TypeTrait::IsImplicitLifetime
        | TypeTrait::IsCppTriviallyRelocatable
        | TypeTrait::IsBaseOf
        | TypeTrait::IsVirtualBaseOf
        | TypeTrait::IsSame
        | TypeTrait::IsSameAs
        | TypeTrait::IsAssignable
        | TypeTrait::IsConvertible
        | TypeTrait::IsConvertibleTo
        | TypeTrait::IsLayoutCompatible
        | TypeTrait::IsNothrowAssignable
        | TypeTrait::IsNothrowConvertible
        | TypeTrait::IsPointerInterconvertibleBaseOf
        | TypeTrait::IsTriviallyAssignable
        | TypeTrait::ReferenceBindsToTemporary
        | TypeTrait::ReferenceConstructsFromTemporary
        | TypeTrait::ReferenceConvertsFromTemporary
        | TypeTrait::IsConstructible
        | TypeTrait::IsNothrowConstructible
        | TypeTrait::IsTriviallyConstructible
        | TypeTrait::ArrayRank
        | TypeTrait::ArrayExtent
        | TypeTrait::IsLvalueExpr
        | TypeTrait::IsRvalueExpr
        | TypeTrait::TypesCompatible
        | TypeTrait::IsStructural
        | TypeTrait::StructuredBindingSize => return Anchor::Clear,
    };
    operator_names(operator).map_or(Anchor::No, Anchor::Operators)
}

/// Whether the operator spelled at `loc` is one whose `type-query` row
/// only completes the class behind a pointer or of an operand (`++`, `--`,
/// `[]`, `?:`, a discarded `*p`; WP-5819): the built-in operator looks up
/// nothing, and an overloaded one has an operator row. A discarded result
/// of an overloaded `*` is a call, which completes nothing here.
fn completing_punctuator_at(sm: &SourceManager, loc: Loc) -> bool {
    let at = || {
        let (file, offset) = sm.offset_of(sm.spelling_loc(loc))?;
        sm.text(file).get(offset as usize..)
    };
    at().is_some_and(|t| ["++", "--", "[", "<:", "?", "*"].iter().any(|p| t.starts_with(p)))
}

/// The identifier or keyword spelled at `loc`.
fn word_at(sm: &SourceManager, loc: Loc) -> Option<&str> {
    let (file, offset) = sm.offset_of(sm.spelling_loc(loc))?;
    let text = sm.text(file).get(offset as usize..)?;
    let end = text.find(|c: char| c != '_' && !c.is_ascii_alphanumeric()).unwrap_or(text.len());
    (end > 0).then(|| &text[..end])
}

/// Where a token-less selection's lookups ran, when proven: at its
/// construct, for a selection outside any template whose lookups run as the
/// construct is parsed. A defaulted comparison's member comparisons are
/// formed when it is defined ([class.compare.default]), a closure's
/// special members when they are used, and a coroutine's promise and
/// final-suspend lookups at the end of its body, so those have none. Nor
/// does a row without a position (a trait row a failed deduction kept
/// where no place could hold it, WP-5437).
fn token_less_ran_at(r: &TokenLessSelection) -> Option<Loc> {
    let in_place = matches!(
        r.role,
        TokenLessRole::RangeBegin
            | TokenLessRole::RangeEnd
            | TokenLessRole::RangeNe
            | TokenLessRole::RangeInc
            | TokenLessRole::RangeDeref
            | TokenLessRole::TupleSize
            | TokenLessRole::TupleElement
            | TokenLessRole::Get
            | TokenLessRole::ConversionFunction
            | TokenLessRole::ConvertingCtor
            | TokenLessRole::BuiltinConversion
            | TokenLessRole::ConditionalArm
            | TokenLessRole::SelectedCtor
            | TokenLessRole::DeclInit
            | TokenLessRole::DecltypeScope
            | TokenLessRole::ReturnInit
            | TokenLessRole::TypeQuery
            | TokenLessRole::ThrowInit
            | TokenLessRole::NewInit
    );
    (in_place && r.spec.is_none() && !r.is_dependent() && r.loc.is_valid()).then_some(r.loc)
}

/// The order of two locations in the translation unit's token stream.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TuOrder {
    Before,
    After,
    /// Equal, or not proven either way.
    Unknown,
}

/// The order of `a` and `b` in the translation unit. Locations of
/// different macro invocations (or of files) are ordered by
/// [`is_before_in_tu`]. Within one invocation, each location is followed
/// outward through its expansion entries: an argument's tokens to their
/// parameter in the replacement list, a nested expansion to its
/// invocation. At the first level where the two differ, two locations of
/// one entry are in token order by offset; anything else is unknown.
fn tu_order(sm: &SourceManager, a: Loc, b: Loc) -> TuOrder {
    let outward = |loc: Loc| {
        let mut chain = vec![loc];
        let mut cur = loc;
        for _ in 0..MAX_WALK {
            if !cur.is_macro() {
                break;
            }
            cur = sm.expansion_info(cur)?.expansion.lo;
            chain.push(cur);
        }
        chain.reverse();
        cur.is_file().then_some(chain)
    };
    let (Some(ca), Some(cb)) = (outward(a), outward(b)) else { return TuOrder::Unknown };
    if ca[0] != cb[0] {
        return if is_before_in_tu(sm, ca[0], cb[0]) {
            TuOrder::Before
        } else if is_before_in_tu(sm, cb[0], ca[0]) {
            TuOrder::After
        } else {
            TuOrder::Unknown
        };
    }
    for (&x, &y) in ca.iter().zip(&cb).skip(1) {
        if x == y {
            continue;
        }
        return match (sm.entry_bounds(x), sm.entry_bounds(y)) {
            (Some(ex), Some(ey)) if ex == ey && x < y => TuOrder::Before,
            (Some(ex), Some(ey)) if ex == ey => TuOrder::After,
            _ => TuOrder::Unknown,
        };
    }
    TuOrder::Unknown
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

#[cfg(test)]
mod tests {
    use kiln_ast::names::{DeclName, OverloadedOperator as O};
    use kiln_ast::written_refs::{RefLookup, TokenLessCause, TokenLessRole, TokenLessSelection};

    use super::{Anchor, MovedDeclarations, UsingDirectiveWitnessIndex};
    use crate::front_end::{FrontEndOptions, run_front_end};

    /// The operators a `decl-init` row caused by each function looks up
    /// without a row: a defaulted comparison's by its operator, and any name
    /// (`None`) for a function that is no comparison. Kiln makes a
    /// function's `decl-init` row only for a defaulted comparison
    /// (`Sema::attach_cmp_attempts`), so this pins the other arm directly.
    #[test]
    fn decl_init_anchor_of_a_function() {
        let source = "struct W {};
bool operator==(W, W); bool operator!=(W, W); bool operator<(W, W); bool operator<=(W, W);
bool operator>(W, W); bool operator>=(W, W); int operator<=>(W, W);
W operator+(W, W); bool operator!(W); W &operator*(W); int g(W);
";
        let dir = std::env::temp_dir().join(format!("kiln-wp5436-cmp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("cmp.cpp");
        std::fs::write(&file, source).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            file.to_string_lossy().into_owned(),
        ];
        let options = FrontEndOptions { written_refs: true, ..Default::default() };
        let report = run_front_end("kiln++", &args, options, |fe| {
            let ast = fe.ast;
            let mut index =
                UsingDirectiveWitnessIndex::new(ast, fe.sm, MovedDeclarations::Decls(&[]));
            let mut anchor = |name: DeclName| {
                let f = ast.lookup_local(ast.tu, name).iter().next().unwrap();
                let row = TokenLessSelection {
                    cause: TokenLessCause::Decl(f),
                    loc: ast.decls.get(f).loc(),
                    holder: Some(f),
                    spec: None,
                    entity: None,
                    found: None,
                    udir: None,
                    adl: None,
                    routes: None,
                    index: 0,
                    role: TokenLessRole::DeclInit,
                    how: RefLookup::None,
                    flags: 0,
                };
                match index.anchor(&row) {
                    Anchor::LateOperators(ops) => Some(ops.to_vec()),
                    Anchor::No => None,
                    Anchor::Clear => panic!("cleared"),
                    Anchor::Operators(_) => panic!("positioned"),
                }
            };
            let cmp = [
                (O::EqualEqual, &[O::EqualEqual][..]),
                (O::ExclaimEqual, &[O::ExclaimEqual, O::EqualEqual]),
                (O::Less, &[O::Less, O::Spaceship]),
                (O::LessEqual, &[O::LessEqual, O::Spaceship]),
                (O::Greater, &[O::Greater, O::Spaceship]),
                (O::GreaterEqual, &[O::GreaterEqual, O::Spaceship]),
                (O::Spaceship, &[O::Spaceship, O::EqualEqual, O::Less]),
            ];
            for (op, ops) in cmp {
                assert_eq!(anchor(DeclName::operator(op)).as_deref(), Some(ops), "{op:?}");
            }
            for op in [O::Plus, O::Exclaim, O::Star] {
                assert_eq!(anchor(DeclName::operator(op)), None, "{op:?}");
            }
            let g = DeclName::ident(ast.symbols().get("g").unwrap());
            assert_eq!(anchor(g), None);
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A trait row a failed deduction kept where no place could hold it
    /// has no position, so it never ran before a directive (WP-5437).
    #[test]
    fn a_row_without_a_position_has_no_place_in_the_unit() {
        let row = TokenLessSelection {
            cause: TokenLessCause::None,
            loc: kiln_source::Loc::INVALID,
            holder: None,
            spec: None,
            entity: None,
            found: None,
            udir: None,
            adl: None,
            routes: None,
            index: TokenLessSelection::kept_type_query_index(None),
            role: TokenLessRole::TypeQuery,
            how: RefLookup::None,
            flags: 0,
        };
        assert_eq!(super::token_less_ran_at(&row), None);
    }
}
