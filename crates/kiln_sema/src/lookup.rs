//! Name lookup ([basic.lookup], spec/sema.md §3).
//!
//! Unqualified lookup walks the scope stack innermost-first: function-local
//! scopes search their own `locals`, context scopes (translation unit,
//! namespace, class, enumeration) the AST lookup table of their entity
//! plus the namespaces nominated by `using namespace` in that scope.
//! Qualified lookup searches one context's table.

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::lookup::ClassLookupOptions;
/// Lookup-table entry flags (owned by spec/sema-overload.md §2.3): a hidden
/// friend's entry is `ADL_ONLY`, invisible to ordinary and qualified
/// lookup ([namespace.memdef]/3) but seen by redeclaration lookup and ADL.
pub use kiln_ast::lookup::{LookupFlags, LookupKind, MemberAmbiguity, is_tag_kind, is_type_kind};
use kiln_ast::names::DeclName;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::Nns;
use kiln_ast::written_refs::{RefUdirPath, RouteSetId};
use kiln_ast::{DeclId, NnsId, QualType};
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::scope::{Ns, ScopeKind};

/// Named namespace declarations and aliases by spelling. A name with
/// distinct declarations has no unique candidate, even if only one is
/// visible. This is derived from the append-only declaration arena.
#[derive(Debug, Default)]
pub(crate) struct NamespaceNameIndex {
    scanned: usize,
    candidates: FxHashMap<Symbol, Option<DeclId>>,
}

/// The result of a lookup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The declarations found (latest redeclarations), at most one per
    /// entity; more than one is an ambiguity (or an overload set, which
    /// M2 does not support). Using-shadows are looked through: these are
    /// their targets.
    pub decls: Vec<DeclId>,
    /// Parallel to `decls`: the declaration lookup actually found (the
    /// `UsingShadow` when the entity was found through a
    /// using-declaration, else the same declaration), clang's
    /// `FoundDecl`.
    pub found: Vec<DeclId>,
    /// The naming class ([class.access.base]/5) when the name was found
    /// by class member lookup: the class searched (the qualifier's class,
    /// the object expression's class, or the class whose scope contained
    /// the unqualified name).
    pub naming: Option<DeclId>,
    /// Set when class member lookup is ambiguous
    /// ([class.member.lookup]/6); the diagnostic is
    /// [`Sema::diagnose_member_ambiguity`]'s.
    pub ambiguity: Option<MemberAmbiguity>,
}

/// Where a namespace nominated by a using-directive was made visible from,
/// for lookup provenance (spec/ast.md §18.7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UdirVia {
    /// A block-scope using-directive.
    Directive(DeclId),
    /// A using-directive of this namespace (a primary context, its inline
    /// namespace set included).
    Namespace(DeclId),
}

/// One declaration contributed by a nominated namespace during a scope walk
/// (spec/ast.md §18.7.3, §18.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UdirHit {
    /// The declaration as in the nominated namespace's lookup table.
    pub decl: DeclId,
    /// The nominated namespace (primary).
    pub nominated: DeclId,
    /// Where the directive nominating `nominated` lives (the first path
    /// the walk found; every path is in [`WalkProvenance::udir_graph`]).
    pub via: UdirVia,
}

/// How a using-directive walk reached a nominated namespace (spec/ast.md
/// §18.16.4, WP-3961).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UdirFrom {
    /// A directive active in a scope of the lookup: `via` names it (a
    /// block-scope directive) or its namespace, and `eff` is the namespace
    /// the directive's scope counts as ([namespace.udir]/2: the scope's
    /// namespace, or the innermost lexically enclosing one of a block).
    Root {
        /// Where the directive lives.
        via: UdirVia,
        /// The namespace standing for the directive's scope.
        eff: DeclId,
    },
    /// A directive of namespace `.0` (a primary context, its inline
    /// namespace set included), itself reached by the walk
    /// ([namespace.udir]/4).
    Ns(DeclId),
}

/// One edge of the using-directive graph a scope walk explored: namespace
/// `to` (primary) is nominated from `from` (spec/ast.md §18.16.4, WP-3961).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UdirArrival {
    /// The nominated namespace (primary).
    pub to: DeclId,
    /// Where the nominating directive lives.
    pub from: UdirFrom,
}

/// The raw origins of a qualified namespace lookup.
#[derive(Clone, Debug)]
pub(crate) struct QualifiedLookupProvenance {
    /// The name looked up.
    pub name: DeclName,
    /// Raw origins retained alongside the selected lookup representatives.
    pub raws: Vec<DeclId>,
    /// Every lookup representative has a verified origin in the walk.
    pub complete: bool,
    /// The result found distinct entities that are not an overload set.
    pub ambiguous: bool,
}

/// The provenance of a scope walk or a qualified namespace search
/// (spec/ast.md §18.7.1), returned beside its [`Found`] when asked for.
#[derive(Clone, Debug, Default)]
pub(crate) struct WalkProvenance {
    /// A qualified namespace lookup's recorded candidates.
    pub qualified: Option<QualifiedLookupProvenance>,
    /// Each declaration a nominated namespace contributed in the scope
    /// where the lookup stopped.
    pub udirs: Vec<UdirHit>,
    /// Every edge of the using-directive graph the walk explored, in
    /// discovery order, when `udirs` is not empty (spec/ast.md §18.16.4).
    /// The unqualified walk includes duplicate arrivals for route sets
    /// (WP-3961). Both walks keep first arrivals for the row path (WP-4004).
    pub udir_graph: Vec<UdirArrival>,
    /// For a block-scope lookup that found a function, function template or using-shadow:
    /// the raw visible declarations directly in that block scope (before
    /// `filter` strips shadows, spec/ast.md §18.16, WP-3885). Empty for
    /// namespace/TU scopes (read directly via `ast.lookup_local(scope, name)`)
    /// and for non-function block lookups.
    pub block_raws: Vec<DeclId>,
    /// The namespace, function or class whose scope the lookup stopped in
    /// (its own declarations come first).
    pub scope: Option<DeclId>,
    /// True when that is a class scope.
    pub in_class: bool,
    /// True when that is a block or function scope (so own declarations come
    /// from `block_raws`, not `ast.lookup_local`).
    pub in_block: bool,
}

/// Cached ordinary-lookup candidates and walk provenance for one operator name.
pub(crate) type OperWalkEntry = (DeclName, Vec<(DeclId, DeclId)>, WalkProvenance);

/// Ordinary-lookup provenance for a non-dependent operator expression whose
/// overload resolution failed, consumed by `note_written_oper_failure`.
#[derive(Debug)]
pub(crate) struct FailedOperWalk {
    pub loc: kiln_source::Loc,
    pub op: kiln_ast::names::OverloadedOperator,
    pub is_binary: bool,
    pub member_only: bool,
    pub provs: Vec<OperWalkEntry>,
}

/// The recorded lookup for a candidate of a pending overload set.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WrittenNameCandidate {
    pub decl: DeclId,
    pub routes: Option<RouteSetId>,
    pub udir: WrittenUdir,
}

/// The recorded terminal directive and independently verified path.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WrittenUdir {
    pub terminal: Option<DeclId>,
    pub path: RefUdirPath,
}

/// The name, raw candidates, and exhaustive walk for a namespace-name row.
#[derive(Debug)]
pub(crate) struct WrittenNamespaceWalk {
    pub name: DeclName,
    pub raws: Vec<DeclId>,
    pub ambiguous: bool,
    pub walk: Option<WalkProvenance>,
}

/// How an explicit destructor call's written type-name (`p->~T()`,
/// `p->N::~T()`, `p->~X<args>()`, `p->F::~Q()`) was resolved at parse time
/// (WP-4668).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DtorLookupOrigin {
    /// Qualified lookup in the written qualifier (`q.ctx`).
    InQual,
    /// Qualified lookup in the prefix of the written qualifier (`N` in
    /// `p->N::S::~Alias()`).
    InPrefix,
    /// Class member lookup in the object's class (`obj.def`, or `F` in a
    /// pseudo-destructor).
    InObjectClass,
    /// Unqualified lexical lookup (`lookup_name`).
    Lexical,
}

/// Parse-time destructor type-name lookup provenance carried from
/// `member_expr.rs` to written-reference recording (WP-4668).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DtorTypeLookup {
    pub destroyed: QualType,
    pub shadow: Option<DeclId>,
    pub origin: DtorLookupOrigin,
}

/// Transient ordinary-lookup provenance carried from the original lookup to
/// written-reference route recording (WP-3885), populated only when
/// `Sema::records_written_refs()` is on and never serialized.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent transient parse-time flags")]
pub(crate) struct WrittenWalkScratch {
    /// Unqualified function/overload expressions (`DeclRefExpr` /
    /// `UnresolvedLookupExpr`) awaiting written-name or direct-call recording.
    pub exprs: FxHashMap<kiln_ast::ExprId, WalkProvenance>,
    /// Qualified tag or declarator lookup before a new declaration can
    /// replace the raw result in its namespace's lookup table.
    pub declarators: FxHashMap<kiln_source::Loc, WalkProvenance>,
    /// Ordinary namespace-name lookup awaiting its parser's written row.
    pub namespace_names: FxHashMap<kiln_source::Loc, WrittenNamespaceWalk>,
    /// Candidate provenance captured before a pending non-dependent name's
    /// scope can change and consumed when overload resolution binds it.
    pub name_candidates: FxHashMap<kiln_ast::ExprId, Vec<WrittenNameCandidate>>,
    /// Most recent UDL lookup (`literal_op_forms` -> `udl_call` /
    /// `udl_template_call` or failed UDL), keyed by the built expression and
    /// consumed by `note_written_udl`.
    pub last_udl: Option<(kiln_ast::ExprId, DeclName, Vec<DeclId>, WalkProvenance)>,
    /// Most recent dependent operator lookup (`note_dependent_oper`), read
    /// by `note_written_oper_found`.
    pub last_dep_oper: Option<(kiln_ast::ExprId, Vec<(DeclName, WalkProvenance)>)>,
    /// Resolved non-member operator lookups (`oper_set` -> `finish_operator`),
    /// consumed by `note_written_oper_call`.
    pub opers: FxHashMap<kiln_ast::ExprId, Vec<OperWalkEntry>>,
    /// The candidate routes through using-directives of each non-dependent
    /// operator's unqualified lookups, by the location the operator was
    /// built at and the operator, consumed by `note_written_operator` and
    /// the token-less operator rows (spec/ast.md §18.16.7, WP-5417). A
    /// range-based `for` builds its `!=`, `++` and `*` at one location.
    pub oper_udir_candidates:
        FxHashMap<kiln_source::Loc, Vec<(kiln_ast::names::OverloadedOperator, RouteSetId)>>,
    /// The candidate routes through using-directives of an unqualified
    /// overloaded name in a template, by its written row, kept while the
    /// row is `DEPENDENT` until its call's arguments tell whether the call
    /// is (spec/ast.md §18.2, §18.16.7, WP-5417): the looked-up name, the
    /// routes, and whether they are complete. A non-dependent call interns
    /// them as its row's set; a dependent call drops them.
    pub pending_udir_candidates: FxHashMap<
        kiln_ast::written_refs::WrittenRefId,
        (DeclName, Vec<kiln_ast::written_refs::Route>, bool),
    >,
    /// Most recent failed non-dependent operator lookup, consumed by
    /// `note_written_oper_failure`.
    pub last_failed_oper: Option<FailedOperWalk>,
    /// Parse-time destructor type-name lookup provenance, keyed by the built
    /// destructor expression and consumed by written-reference recording
    /// (WP-4668).
    pub dtor_lookup: FxHashMap<kiln_ast::ExprId, DtorTypeLookup>,
    /// Destructor template-name lookup origin and using-shadow captured by
    /// `classify_member_destructor_template` before parsing `<args>`, keyed
    /// by the template-name token location and consumed by
    /// `act_on_member_destructor_type_q` (WP-4668).
    pub dtor_template_lookup: FxHashMap<kiln_source::Loc, (Option<DeclId>, DtorLookupOrigin)>,
    /// The namespace-scope using-directives of each scanned holder
    /// namespace (primary), keyed by nominated namespace (spec/ast.md
    /// §18.16.4, WP-3961): filled by one scan of the holder's members,
    /// then extended by `note_udir_decl` as directives are declared.
    pub udir_decls: FxHashMap<DeclId, FxHashMap<DeclId, Vec<DeclId>>>,
    /// Early-resolved multi-template-ids parsed inside a template body whose
    /// route sets stay fail-closed until a non-dependent use confirms or
    /// retargets them at parse time (WP-4964).
    pub unconfirmed_tid_routes: FxHashMap<kiln_ast::ExprId, kiln_ast::written_refs::WrittenRefId>,
    /// Cached primary `WrittenRefId` (or `None` when none exists) for an
    /// early-resolved function template-id's underlying `UnresolvedLookupExpr`,
    /// avoiding repeated full-table scans across many uses or instantiations
    /// (WP-5027).
    pub early_tid_entries:
        FxHashMap<kiln_ast::ExprId, Option<kiln_ast::written_refs::WrittenRefId>>,
    /// Per-specialization and keyed written-reference rows pushed for an
    /// early-resolved template-id during instantiation, so
    /// `repoint_written_name` can update them if a target type retargets the
    /// expression (WP-4964).
    pub spec_repoints: FxHashMap<
        kiln_ast::ExprId,
        (kiln_ast::written_refs::WrittenRefId, crate::written_specs::WrittenPush, Option<DeclId>),
    >,
    /// Using-shadow found by the most recent identifier nested-name-specifier
    /// component lookup (`act_on_nested_name_written` / `member_qualifier_first`),
    /// consumed by `note_written_nns` (WP-5497).
    pub nns_found_shadow: Option<DeclId>,
    /// True when `begin_member_qualifier` entered a qualifier after `.`/`->`
    /// on a type-dependent object (including `this` inside a class template),
    /// consumed by the first NNS component (WP-5523).
    pub member_scope_dependent: bool,
    /// True when the most recent identifier NNS component was resolved by
    /// `member_qualifier_first` in the object's class rather than in the
    /// enclosing namespace scope (WP-5497).
    pub nns_member_class_found: bool,
    /// Set when the most recent identifier NNS component was an unrooted first
    /// component after `.`/`->` that a specialization can look up again: why
    /// it can (WP-5523, WP-5764).
    pub nns_dep_member_first: Option<DepMemberFirst>,
    /// True while `note_written_type_found` is recording an elaborated-type-specifier
    /// referring to an existing tag (`struct S *p;`, role `Type`), which stays
    /// outside plain scope-walk route recording (WP-5497).
    pub in_elaborated_tag_ref: bool,
    /// Unqualified namespace-scope non-function rows whose parse-time scope
    /// walk did not resolve at namespace scope (for example, class-scope
    /// injected-class-name lookups inside an errored qualified declarator or
    /// typo-corrected template names), which stay `NotInScope` and must not
    /// trigger invariant P (WP-5497).
    pub non_plain_walk_entries: kiln_source::fx::FxHashSet<kiln_ast::written_refs::WrittenRefId>,
    /// Unrooted first NNS rows after `.`/`->` that a specialization can look
    /// up again, with what is known of the object; they and any later component rooted at one
    /// get definition-only routes instead of routes (WP-5523, WP-5764).
    pub dep_member_nns_entries:
        FxHashMap<kiln_ast::written_refs::WrittenRefId, kiln_ast::written_refs::DefOnlyObject>,
}

/// The first component of a member-access qualifier that a specialization
/// can look up again (WP-5523, WP-5764).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DepMemberFirst {
    pub object: kiln_ast::written_refs::DefOnlyObject,
    /// A type found here gets definition-only routes too, as a namespace
    /// does: the type of the object's class is not dependent (it is the
    /// pattern of a class template), the condition under which WP-5497
    /// recorded a route.
    pub names_type: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WalkPurpose {
    Lookup,
    Provenance,
    NamespaceRoutes,
}

impl Found {
    /// The single result.
    pub fn single(&self) -> Option<DeclId> {
        if self.decls.len() == 1 { Some(self.decls[0]) } else { None }
    }

    /// True if nothing was found.
    pub fn is_empty(&self) -> bool {
        self.decls.is_empty()
    }

    /// The using-shadow through which `decls[i]` was found, if any.
    pub fn shadow(&self, i: usize) -> Option<DeclId> {
        let f = *self.found.get(i)?;
        (f != self.decls[i]).then_some(f)
    }
}

/// A call (or the range of a range-based `for`) of a template's pattern
/// that is being substituted; kept in the instantiation's frame, so that a
/// nested instantiation has its own (WP-5941).
#[derive(Clone, Copy, Debug)]
pub(crate) struct InstCall {
    pattern: kiln_ast::ExprId,
    /// Where it is written.
    at: kiln_source::Loc,
    /// Whether its name or an argument is dependent, once asked.
    dependence: Option<CallDependence>,
}

/// Whether the name or an argument of a template's call is dependent
/// (spec/sema-overload.md §7 "In a template").
#[derive(Clone, Copy, Debug)]
enum CallDependence {
    Dependent,
    NotDependent,
    /// None of the forms that are recognized as either.
    Other,
}

impl InstCall {
    pub(crate) fn new(pattern: kiln_ast::ExprId, at: kiln_source::Loc) -> Self {
        InstCall { pattern, at, dependence: None }
    }
}

impl Sema<'_, '_> {
    /// Interns `s`.
    pub fn intern(&self, s: &str) -> Symbol {
        self.ast.symbols().intern(s)
    }

    pub(crate) fn kind_of(&self, d: DeclId) -> DeclKind {
        self.ast.decls.get(d).kind()
    }

    fn accept(&self, d: DeclId, kind: LookupKind) -> bool {
        self.ast.accept_lookup(d, kind, self.is_c())
    }

    /// The result of a lookup, as of now: a declaration found through a
    /// using-shadow gives way to the entity's newest one
    /// ([`Sema::newest_in_host_scope`]). `found` keeps the shadow, whose
    /// own target stays the declaration the using-declaration named.
    ///
    /// Inline in each of its callers: every lookup ends here, few have a
    /// using-declaration, and a call costs more than the test.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn found_now(&self, mut filtered: kiln_ast::lookup::FilteredLookup) -> Found {
        if filtered.decls != filtered.found {
            self.redirect_found(&mut filtered);
        }
        let kiln_ast::lookup::FilteredLookup { decls, found } = filtered;
        Found { decls, found, ..Found::default() }
    }

    /// [`Self::found_now`] for a result with a using-declaration in it.
    #[inline(never)]
    fn redirect_found(&self, filtered: &mut kiln_ast::lookup::FilteredLookup) {
        for (d, &raw) in filtered.decls.iter_mut().zip(&filtered.found) {
            if *d != raw {
                *d = self.newest_in_host_scope(*d);
            }
        }
    }

    /// The newest visible declaration of `target`'s entity, `target` being
    /// the one a using-declaration named; `target` itself for anything but
    /// a function or variable, and when there is none newer. What a
    /// redeclaration adds (a default argument, an array bound, an
    /// alignment) holds from there on through every using-declaration that
    /// named an earlier declaration ([namespace.udecl]/9 note 4,
    /// [over.match.viable]/2.3, spec/sema-overload.md §7; WP-5941).
    ///
    /// `target` also when the entity is declared in more than one scope (an
    /// `extern "C"` function's in two namespaces): each has a set of
    /// default arguments of its own ([dcl.fct.default]/4). While a template
    /// is instantiated, a function called by a call with no dependent name
    /// or argument is the newest one written before the call
    /// ([temp.nondep]/1), and one named outside of a call is `target`.
    ///
    /// Passed over: a declaration at block scope; one the current unit does
    /// not see, as for a name found directly; a friend declaration, which
    /// can add no default argument and is no member of the scope; an
    /// explicit instantiation; a class template member function's explicit
    /// specialization.
    #[inline(never)]
    pub(crate) fn newest_in_host_scope(&self, target: DeclId) -> DeclId {
        let kind = self.kind_of(target);
        if !matches!(kind, DeclKind::Function | DeclKind::CXXMethod | DeclKind::Var)
            || (self.ast.latest(target) == target && self.ast.prev(target).is_none())
        {
            return target;
        }
        // Its written declaration may add no default argument
        // ([temp.expl.spec]/19) and does not repeat the template's.
        if self.ast.decls.function(target).is_some()
            && self
                .ast
                .member_spec_info(self.ast.first(target))
                .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
        {
            return target;
        }
        let ordinary = |r: DeclId| {
            !self.is_friend_redecl(r) && !self.ast.decls.get(r).misc().expl_inst_directive()
        };
        let elsewhere =
            |r| !self.same_host_scope(r, target) && self.in_namespace_scope(r) && ordinary(r);
        if kind != DeclKind::CXXMethod && self.ast.redecls_of(target).any(elsewhere) {
            return target;
        }
        let (before, unknown) = if kind == DeclKind::Var || self.inst.stack.is_empty() {
            (None, None)
        } else {
            match self.instantiated_call() {
                Some((_, CallDependence::Dependent)) => (None, None),
                Some((at, CallDependence::NotDependent)) => (Some(at), None),
                Some((at, CallDependence::Other)) => (None, Some(at)),
                None => return target,
            }
        };
        let newest = self
            .ast
            .redecls_of(target)
            .find(|&r| {
                r == target && before.is_none()
                    || self.same_host_scope(r, target)
                        && ordinary(r)
                        && self.module_visible(r)
                        && self.member_unit_visible(r)
                        && before.is_none_or(|at| self.written_before(r, at))
            })
            .unwrap_or(target);
        // A name that is not dependent is looked up from the definition, a
        // dependent one for the specialization ([temp.res.general]/1). A
        // declaration written before the call is reachable from both, so it
        // counts whichever kind the call is of.
        if unknown.is_some_and(|at| !self.written_before(newest, at)) { target } else { newest }
    }

    /// The call the innermost instantiation is substituting.
    pub(crate) fn inst_call(&self) -> Option<InstCall> {
        self.inst.stack.frames.last().and_then(|f| f.call.get())
    }

    pub(crate) fn set_inst_call(&self, call: Option<InstCall>) {
        if let Some(f) = self.inst.stack.frames.last() {
            f.call.set(call);
        }
    }

    /// Whether the declaration `d` precedes the place `at` of the template
    /// being instantiated.
    fn written_before(&self, d: DeclId, at: kiln_source::Loc) -> bool {
        let mt = &self.ast.modules;
        let unit =
            self.inst.stack.frames.last().map_or(0, |f| mt.owner(self.ast.first(f.template)).unit);
        if mt.owner(d).unit == unit {
            let loc = self.ast.decls.get(d).loc();
            crate::templ::written::token_cmp(self.diags.sm(), loc, at).is_lt()
        } else {
            // An import precedes the main file's templates.
            unit == 0
        }
    }

    /// The call of a template that is being instantiated here: where it is
    /// written, and whether its name or an argument is dependent.
    fn instantiated_call(&self) -> Option<(kiln_source::Loc, CallDependence)> {
        let mut c = self.inst_call()?;
        let dependence = c.dependence.unwrap_or_else(|| {
            // The test looks names up itself.
            self.set_inst_call(None);
            if self.call_depends(c.pattern, 0) {
                CallDependence::Dependent
            } else if self.call_is_fixed(c.pattern, 0) {
                CallDependence::NotDependent
            } else {
                CallDependence::Other
            }
        });
        c.dependence = Some(dependence);
        self.set_inst_call(Some(c));
        Some((c.at, dependence))
    }

    /// Whether what the pattern's expression `e` calls or names depends on
    /// a template parameter ([temp.dep]), rather than on the current
    /// instantiation alone (`this->m(0)` with `m` of a non-dependent
    /// base). False when in doubt.
    fn call_depends(&self, e: kiln_ast::ExprId, level: u32) -> bool {
        use kiln_ast::expr::ExprKind;
        let ex = &self.ast.exprs;
        let n = ex.get(e);
        if level > 64 || !self.expr_is_type_dependent(e) {
            return false;
        }
        let unresolved =
            |ds: &[DeclId]| ds.iter().any(|&d| self.kind_of(d) == DeclKind::UnresolvedUsingValue);
        let nns = self.ast.templates.expr_nns.get(e).copied();
        match n.kind() {
            ExprKind::PackExpansionExpr => true,
            ExprKind::DependentScopeDeclRefExpr => nns.is_some_and(|q| self.nns_of_parameter(q)),
            ExprKind::UnresolvedLookupExpr => unresolved(&self.ast.unresolved_decls(e)),
            ExprKind::CXXDependentScopeMemberExpr => {
                // None: an implicit `this`.
                let base = <kiln_ast::ExprId as kiln_ast::RawId>::from_raw(n.a());
                let arrow = n.aux() & 1 != 0;
                let object = base.map(|b| self.ety(b));
                let class =
                    object.and_then(|t| if arrow { self.ast.types.pointee(t) } else { Some(t) });
                if nns.is_some_and(|q| self.nns_of_parameter(q))
                    || class.is_some_and(|t| self.type_of_parameter(t))
                    || base.is_some_and(|b| self.call_depends(b, level + 1))
                {
                    return true;
                }
                let known = self.ast.dependent_member_found(e);
                if !known.is_empty() {
                    return unresolved(&known);
                }
                let Some(object) = object else { return false };
                let qual = match nns {
                    Some(q) => match self.nns_last_context(q) {
                        Some(c) => Some(c),
                        None => return false,
                    },
                    None => None,
                };
                let name = self.ast.dependent_member_name(e);
                self.current_member_lookup(object, arrow, qual, name)
                    .is_some_and(|f| f.decls.is_empty() || unresolved(&f.decls))
            }
            _ if self.type_of_parameter(self.ety(e)) => true,
            _ => {
                ex.children(e, &self.ast.lists).into_iter().any(|c| self.call_depends(c, level + 1))
            }
        }
    }

    /// Whether `t` is a template parameter, a member of one, or built from
    /// one by `*`, `&` or `[]`.
    fn type_of_parameter(&self, t: QualType) -> bool {
        use kiln_ast::types::TypeView;
        let mut t = self.ast.types.canonical(t);
        for _ in 0..64 {
            t = match self.ast.types.view(t.ty()) {
                TypeView::TemplateTypeParm(_) | TypeView::CanonTemplateTypeParm { .. } => {
                    return true;
                }
                TypeView::DependentName { nns, .. }
                | TypeView::DependentTemplateSpecialization { nns, .. } => {
                    return self.nns_of_parameter(nns);
                }
                TypeView::Pointer(p)
                | TypeView::LValueRef(p)
                | TypeView::RValueRef(p)
                | TypeView::IncompleteArray(p) => p,
                TypeView::DependentSizedArray { elem, .. } => elem,
                _ => return false,
            };
        }
        false
    }

    /// Whether the qualifier `q` begins with a template parameter (`T::`,
    /// `T::type::`).
    fn nns_of_parameter(&self, mut q: NnsId) -> bool {
        loop {
            match self.ast.types.nns_view(q) {
                Nns::Identifier { prefix: Some(p), .. } => q = p,
                Nns::Type { ty, .. } => return self.type_of_parameter(ty),
                _ => return false,
            }
        }
    }

    /// Whether the pattern's expression `e` is known not to depend on a
    /// template parameter other than as the current instantiation: the
    /// closed list of spec/sema-overload.md §7 "In a template".
    fn call_is_fixed(&self, e: kiln_ast::ExprId, level: u32) -> bool {
        use kiln_ast::expr::ExprKind;
        let ex = &self.ast.exprs;
        let n = ex.get(e);
        if level > 64 {
            return false;
        }
        let parts = ex.children(e, &self.ast.lists);
        let fixed_parts = || parts.iter().all(|&c| self.call_is_fixed(c, level + 1));
        if !self.expr_is_type_dependent(e) {
            // GCC takes a call of the current instantiation's member and a
            // compound literal for dependent, whatever their type.
            return !(level > 0 && self.calls_instantiated_member(e))
                && n.kind() != ExprKind::CompoundLiteralExpr
                && fixed_parts();
        }
        let of_class = |e: kiln_ast::ExprId| self.is_dependent_class(self.ety(e));
        let nns = self.ast.templates.expr_nns.get(e).copied();
        let found_fixed = |ds: &[DeclId]| {
            !ds.is_empty() && ds.iter().all(|&d| self.kind_of(d) != DeclKind::UnresolvedUsingValue)
        };
        match n.kind() {
            ExprKind::CXXThisExpr => true,
            // A call through an object of class type is an operator's. An
            // argument has no type-dependent part, not even `this`.
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr if level == 0 => {
                parts.split_first().is_none_or(|(&f, args)| {
                    !of_class(f) && !args.iter().any(|&a| self.expr_is_type_dependent(a))
                }) && fixed_parts()
            }
            ExprKind::ParenExpr => fixed_parts(),
            ExprKind::UnaryOperator => !parts.iter().any(|&c| of_class(c)) && fixed_parts(),
            ExprKind::DeclRefExpr
            | ExprKind::MemberExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXUnresolvedConstructExpr => {
                (self.type_is_fixed(self.ety(e)) || self.ast.types.is_function(self.ety(e)))
                    && fixed_parts()
            }
            ExprKind::UnresolvedLookupExpr => {
                found_fixed(&self.ast.unresolved_decls(e))
                    && nns.is_none_or(|q| self.nns_is_fixed(q))
            }
            ExprKind::DependentScopeDeclRefExpr => {
                <NnsId as kiln_ast::RawId>::from_raw(n.a()).is_some_and(|q| self.nns_is_fixed(q))
            }
            ExprKind::CXXDependentScopeMemberExpr => {
                if !fixed_parts() || nns.is_some_and(|q| !self.nns_is_fixed(q)) {
                    return false;
                }
                let known = self.ast.dependent_member_found(e);
                if !known.is_empty() {
                    return found_fixed(&known);
                }
                // None: an implicit `this`.
                let Some(base) = <kiln_ast::ExprId as kiln_ast::RawId>::from_raw(n.a()) else {
                    return true;
                };
                let qual = match nns {
                    Some(q) => match self.nns_last_context(q) {
                        Some(c) => Some(c),
                        None => return true,
                    },
                    None => None,
                };
                let name = self.ast.dependent_member_name(e);
                self.current_member_lookup(self.ety(base), n.aux() & 1 != 0, qual, name)
                    .is_none_or(|f| found_fixed(&f.decls))
            }
            _ => false,
        }
    }

    /// Whether `e` calls a member function of a class that encloses the
    /// template being instantiated.
    fn calls_instantiated_member(&self, e: kiln_ast::ExprId) -> bool {
        use kiln_ast::expr::ExprKind;
        matches!(self.ast.exprs.get(e).kind(), ExprKind::CallExpr | ExprKind::CXXMemberCallExpr)
            && kiln_ast::side_effects::callee_decl(&self.ast, e)
                .and_then(|f| self.ast.decls.get(f).ctx())
                .is_some_and(|c| {
                    kiln_ast::assoc::is_class_kind(self.kind_of(c)) && self.is_instantiated_class(c)
                })
    }

    /// Whether `t` is a class whose type is dependent.
    fn is_dependent_class(&self, t: QualType) -> bool {
        use kiln_ast::types::TypeView;
        let t = self.ast.types.canonical(t);
        self.ast.types.is_dependent(t)
            && matches!(
                self.ast.types.view(t.ty()),
                TypeView::Record(_) | TypeView::TemplateSpecialization { .. }
            )
    }

    /// Whether `t` is not dependent, or is the current instantiation
    /// ([temp.dep.type]/1) or built from it by `*`, `&` or `[]`.
    fn type_is_fixed(&self, t: QualType) -> bool {
        use kiln_ast::types::TypeView;
        if !self.ast.types.is_dependent(t) {
            return true;
        }
        let mut t = self.ast.types.canonical(t);
        loop {
            t = match self.ast.types.view(t.ty()) {
                TypeView::Record(d) => return self.is_instantiated_class(d),
                TypeView::TemplateSpecialization { name, args, .. } => {
                    return self.names_instantiated_class(name, args);
                }
                TypeView::Pointer(p) | TypeView::LValueRef(p) | TypeView::RValueRef(p) => p,
                _ => return false,
            };
        }
    }

    /// Whether the qualifier `q` names a namespace, a class that is not
    /// dependent, or the current instantiation.
    fn nns_is_fixed(&self, q: NnsId) -> bool {
        match self.ast.types.nns_view(q) {
            Nns::Identifier { .. } => false,
            Nns::Type { ty, .. } => self.type_is_fixed(ty),
            _ => true,
        }
    }

    /// The template being instantiated and what encloses it, as written.
    fn instantiated_contexts(&self) -> impl Iterator<Item = DeclId> + '_ {
        let ast = &self.ast;
        let entity = self.inst.stack.frames.last().map(|f| ast.first(f.entity));
        std::iter::successors(entity.map(|e| kiln_ast::odr_uses::pattern_end(ast, e)), |&d| {
            ast.decls.get(d).ctx()
        })
        .map(|d| ast.first(d))
    }

    /// Whether the class `class` encloses the template being instantiated.
    fn is_instantiated_class(&self, class: DeclId) -> bool {
        let class = self.ast.first(class);
        self.instantiated_contexts().any(|d| d == class)
    }

    /// [`Self::is_instantiated_class`] for the class `name<args>`.
    fn names_instantiated_class(
        &self,
        name: kiln_ast::ids::TemplateNameId,
        args: kiln_ast::ids::ArgListId,
    ) -> bool {
        let ast = &self.ast;
        let Some(tmpl) = ast.types.template_decl(name).map(|t| ast.first(t)) else { return false };
        self.instantiated_contexts().any(|d| match ast.partial_spec_info(d) {
            Some((_, p)) => {
                ast.first(p.template) == tmpl
                    && ast.types.canonical_args(p.args) == ast.types.canonical_args(args)
            }
            None => {
                ast.described_template(d).is_some_and(|t| ast.first(t) == tmpl)
                    && self.names_own_args(tmpl, args)
            }
        })
    }

    /// Whether `a` and `b` are declared in the same class or namespace.
    pub(crate) fn same_host_scope(&self, a: DeclId, b: DeclId) -> bool {
        let scope = |d: DeclId| {
            let c = self.ast.decls.get(d).ctx()?;
            Some(self.ast.primary_context(self.ast.redecl_context(c)))
        };
        scope(a) == scope(b)
    }

    /// Filters the results of one scope via [`kiln_ast::Ast::filter_lookup`].
    fn filter(&self, v: impl IntoIterator<Item = DeclId>, kind: LookupKind) -> Found {
        let filtered = self.ast.filter_lookup(v, kind, &mut |d| self.accept(d, kind), &mut |raw| {
            self.module_visible_redecl(raw)
        });
        self.found_now(filtered)
    }

    /// The members of context `ctx` named `name` (its own table, inline
    /// namespaces included).
    pub fn lookup_in(&self, ctx: DeclId, name: Symbol, kind: LookupKind) -> Found {
        self.lookup_in_dn(ctx, DeclName::ident(name), kind)
    }

    /// [`Sema::lookup_in`] for any declaration name (operator-function-ids,
    /// WP-068b).
    pub(crate) fn lookup_in_dn(&self, ctx: DeclId, name: DeclName, kind: LookupKind) -> Found {
        self.note_lookup_mark();
        let r = self.ast.lookup_local(ctx, name);
        match self.kind_of(ctx) {
            DeclKind::Enum => {
                // [module.reach]/5: enumerators of a reachable enumeration
                // are visible when looked up in that enumeration (WP-4300).
                let filtered = self.ast.filter_lookup(
                    r.iter_ordinary(),
                    kind,
                    &mut |d| self.accept(d, kind),
                    &mut Some,
                );
                Found { decls: filtered.decls, found: filtered.found, ..Found::default() }
            }
            DeclKind::Namespace | DeclKind::TranslationUnit => {
                let filtered = self.ast.filter_lookup(
                    r.iter_ordinary(),
                    kind,
                    &mut |d| self.accept(d, kind),
                    &mut |raw| self.module_visible_redecl_in(ctx, raw),
                );
                self.found_now(filtered)
            }
            _ => self.filter(r.iter_ordinary(), kind),
        }
    }

    /// Qualified lookup of `name` in `ctx` ([namespace.qual],
    /// [class.qual]). Namespaces nominated by using-directives in `ctx`
    /// are searched when `ctx` itself has no result.
    pub fn lookup_qualified(&self, ctx: DeclId, name: Symbol, kind: LookupKind) -> Found {
        self.lookup_qualified_dn(ctx, DeclName::ident(name), kind)
    }

    /// [`Sema::lookup_qualified`] for any declaration name.
    pub(crate) fn lookup_qualified_dn(
        &self,
        ctx: DeclId,
        name: DeclName,
        kind: LookupKind,
    ) -> Found {
        self.lookup_qualified_walk(ctx, name, kind, false).0
    }

    /// [`Sema::lookup_qualified_dn`] with its provenance when `prov`
    /// (spec/ast.md §18.7.1). Delegates the namespace walk to
    /// [`kiln_ast::Ast::walk_ns_qualified`].
    pub(crate) fn lookup_qualified_walk(
        &self,
        ctx: DeclId,
        name: DeclName,
        kind: LookupKind,
        prov: bool,
    ) -> (Found, WalkProvenance) {
        kiln_ast::expr::note_search_steps(1);
        let mut p = WalkProvenance::default();
        if self.is_dependent_ctx(ctx) {
            // [temp.dep.type]/6: nothing is known about a dependent scope.
            return (Found::default(), p);
        }
        if !prov {
            self.note_lookup_mark();
        }
        if self.kind_of(ctx) == DeclKind::CXXRecord {
            if prov {
                p.scope = Some(ctx);
                p.in_class = true;
            }
            return (self.lookup_in_class_dn(ctx, name, kind), p);
        }
        if self.kind_of(ctx) == DeclKind::Enum {
            if prov {
                p.scope = Some(ctx);
            }
            self.note_lookup_mark();
            // [module.reach]/5: once an enumeration is reachable (named as
            // the qualifier of `En::ea` / `E::ea`), every enumerator of its
            // definition is visible, whether scoped or unscoped (WP-4300).
            let holder = self.ast.primary_context(ctx);
            let filtered = self.ast.filter_lookup(
                self.ast.lookup_local(holder, name).iter_ordinary(),
                kind,
                &mut |d| self.accept(d, kind),
                &mut Some,
            );
            let found = Found { decls: filtered.decls, found: filtered.found, ..Found::default() };
            if !prov && !found.decls.is_empty() {
                self.note_attempt_bound_lookup();
            }
            return (found, p);
        }
        if prov {
            p.scope = Some(ctx);
        }
        self.note_lookup_mark();
        let record_qualified =
            prov && matches!(self.kind_of(ctx), DeclKind::Namespace | DeclKind::TranslationUnit);
        let mut origins = Vec::new();
        let holder = self.ast.primary_context(ctx);
        let filtered = self.ast.walk_ns_qualified_origins(
            &self.ast,
            ctx,
            name,
            kind,
            &mut |d| self.accept(d, kind),
            &mut |raw| self.module_visible_redecl(raw),
            &mut |n, via| {
                if prov {
                    let from = if via == holder {
                        UdirFrom::Root { via: UdirVia::Namespace(holder), eff: holder }
                    } else {
                        UdirFrom::Ns(self.ast.first(via))
                    };
                    p.udir_graph.push(UdirArrival { to: self.ast.first(n), from });
                }
            },
            &mut |decl, nominated, via| {
                if prov {
                    p.udirs.push(UdirHit { decl, nominated, via: UdirVia::Namespace(via) });
                }
            },
            record_qualified.then_some(&mut origins),
        );
        if p.udirs.is_empty() {
            p.udir_graph.clear();
        }
        let found = self.found_now(filtered);
        if !prov && !found.decls.is_empty() {
            self.note_attempt_bound_lookup();
        }
        if record_qualified {
            self.keep_qualified_candidates(&mut p, name, kind, &found, origins);
        }
        (found, p)
    }

    /// The qualified lookup of a using-declarator's name `name` in `ctx`
    /// ([namespace.udecl]/1): [`LookupKind::All`], except that in a class
    /// it also finds an injected-class-name ([class.pre]/2): a class's
    /// members include its injected-class-name, so class member lookup
    /// ([class.member.lookup]) finds a base's (`using M::B;` in a class
    /// derived from `M`, itself derived from `B`). A declaration-matching
    /// [`LookupKind::All`] lookup does not ([`kiln_ast::Ast::lookup_in_class_core`]).
    pub(crate) fn lookup_using_target(&self, ctx: DeclId, name: DeclName) -> Found {
        self.lookup_using_target_walk(ctx, name, false).0
    }

    /// [`Sema::lookup_using_target`] with its provenance when `prov`
    /// (spec/ast.md §18.7.1).
    pub(crate) fn lookup_using_target_walk(
        &self,
        ctx: DeclId,
        name: DeclName,
        prov: bool,
    ) -> (Found, WalkProvenance) {
        if self.kind_of(ctx) != DeclKind::CXXRecord || self.is_dependent_ctx(ctx) {
            return self.lookup_qualified_walk(ctx, name, LookupKind::All, prov);
        }
        kiln_ast::expr::note_search_steps(1);
        let mut p = WalkProvenance::default();
        if prov {
            p.scope = Some(ctx);
            p.in_class = true;
        } else {
            self.note_lookup_mark();
        }
        // As `lookup_in_class_dn`.
        self.note_lookup_mark();
        let found = self.lookup_in_class_with(ctx, name, LookupKind::All, false, true);
        if !found.decls.is_empty() {
            self.note_attempt_bound_lookup();
            self.note_member_bits_read(&found.decls, &found.found);
        }
        (found, p)
    }

    fn keep_qualified_candidates(
        &self,
        p: &mut WalkProvenance,
        name: DeclName,
        kind: LookupKind,
        found: &Found,
        origins: Vec<DeclId>,
    ) {
        let complete = found.found.iter().all(|d| origins.contains(d));
        let mut raws = found.found.clone();
        for raw in origins {
            if !raws.contains(&raw) {
                raws.push(raw);
            }
        }
        let ambiguous = match kind {
            LookupKind::Namespace | LookupKind::Nested => {
                self.is_ambiguous_namespace_scope_lookup(found)
            }
            // An All lookup can legitimately name one tag alongside one
            // non-tag (or function overload set), while applying the same
            // type-equivalence, invalid-decl, unresolved-using, and ambiguity
            // rules as `is_ambiguous_lookup` (WP-4236).
            LookupKind::All => self.is_ambiguous_all_lookup(found),
            _ => {
                found.decls.len() > 1
                    && found.decls.iter().any(|&d| {
                        let kind = self.kind_of(self.ast.strip_shadow(d));
                        !kind.is_function() && kind != DeclKind::FunctionTemplate
                    })
                    && self.is_ambiguous_lookup(found)
            }
        };
        p.qualified = Some(QualifiedLookupProvenance { name, raws, complete, ambiguous });
    }

    /// Whether `found` from a `LookupKind::All` qualified lookup is ambiguous
    /// ([basic.lookup.general]/1, [dcl.typedef]/3, WP-4236): mirrors
    /// [`Self::is_ambiguous_lookup`] while allowing one tag alongside one
    /// non-tag entity (or function overload set).
    fn is_ambiguous_all_lookup(&self, found: &Found) -> bool {
        if found.ambiguity.is_some() {
            return true;
        }
        if found
            .decls
            .iter()
            .any(|&x| self.kind_of(self.ast.strip_shadow(x)) == DeclKind::UnresolvedUsingIfExists)
        {
            return false;
        }
        let mut tag_types: Vec<QualType> = Vec::new();
        let mut tag_decls: Vec<DeclId> = Vec::new();
        let mut nontag_types: Vec<QualType> = Vec::new();
        let mut nontag_decls: Vec<DeclId> = Vec::new();
        let mut all_nontag_fns = true;
        for &x in &found.decls {
            let s = self.ast.strip_shadow(x);
            if self.ast.decls.get(s).has(DeclFlags::INVALID) {
                continue;
            }
            let k = self.kind_of(s);
            if is_tag_kind(k) {
                if let Some(c) = self.designated_type(s) {
                    if !tag_types.contains(&c) {
                        tag_types.push(c);
                    }
                } else {
                    let f = self.ast.first(s);
                    if !tag_decls.contains(&f) {
                        tag_decls.push(f);
                    }
                }
            } else {
                if !k.is_function()
                    && k != DeclKind::FunctionTemplate
                    && k != DeclKind::UnresolvedUsingValue
                {
                    all_nontag_fns = false;
                }
                if let Some(c) = self.designated_type(s) {
                    if !nontag_types.contains(&c) {
                        nontag_types.push(c);
                    }
                } else {
                    let f = self.ast.first(s);
                    if !nontag_decls.contains(&f) {
                        nontag_decls.push(f);
                    }
                }
            }
        }
        tag_types.len() + tag_decls.len() > 1
            || (!all_nontag_fns && nontag_types.len() + nontag_decls.len() > 1)
    }

    /// Keep the original qualified name lookup until the parser records the written name.
    pub(crate) fn lookup_qualified_written(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        kind: LookupKind,
        loc: kiln_source::Loc,
    ) -> Found {
        let record = self.records_namespace_lookup(ctx, loc);
        let (found, p) = self.lookup_qualified_walk(ctx, name, kind, record);
        if record {
            self.written_walk_prov.declarators.insert(loc, p);
        }
        found
    }

    /// Keep the direct namespace lookup of a qualified friend template.
    pub(crate) fn lookup_in_written_namespace(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        kind: LookupKind,
        loc: kiln_source::Loc,
    ) -> Found {
        if !self.records_namespace_lookup(ctx, loc) {
            return self.lookup_in_dn(ctx, name, kind);
        }
        self.note_lookup_mark();
        let mut origins = Vec::new();
        let filtered = self.ast.filter_lookup_origins(
            self.ast.lookup_local(ctx, name).iter_ordinary(),
            kind,
            &mut |d| self.accept(d, kind),
            &mut |raw| self.module_visible_redecl_in(ctx, raw),
            Some(&mut origins),
        );
        let found = self.found_now(filtered);
        let mut p = WalkProvenance { scope: Some(ctx), ..Default::default() };
        self.keep_qualified_candidates(&mut p, name, kind, &found, origins);
        self.written_walk_prov.declarators.insert(loc, p);
        found
    }

    /// Capture a qualified redeclaration's namespace/inline members
    /// before insertion. Using-directive visibility does not let a
    /// declaration redeclare an entity there ([dcl.meaning]/2).
    pub(crate) fn note_qualified_redecl_walk(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        kind: LookupKind,
        loc: kiln_source::Loc,
    ) {
        if !self.records_namespace_lookup(ctx, loc) {
            return;
        }
        self.lmarks.suspend(true);
        self.lookup_in_written_namespace(ctx, name, kind, loc);
        self.lmarks.suspend(false);
    }

    pub(crate) fn records_namespace_lookup(&self, ctx: DeclId, loc: kiln_source::Loc) -> bool {
        self.records_written_refs()
            && self.inst.stack.is_empty()
            && loc.is_valid()
            && matches!(self.kind_of(ctx), DeclKind::Namespace | DeclKind::TranslationUnit)
    }

    /// Unqualified lookup of `name` from the current scope
    /// ([basic.lookup.unqual]).
    pub fn lookup_name(&self, name: Symbol, kind: LookupKind) -> Found {
        self.lookup_name_dn(DeclName::ident(name), kind)
    }

    /// Unqualified ordinary lookup without recording lookup marks or
    /// tentative-parse counters, for side-effect-free queries such as
    /// checking whether a resolved class name was found as an
    /// injected-class-name.
    pub(crate) fn lookup_name_unrecorded(&self, name: Symbol, kind: LookupKind) -> Found {
        self.lookup_name_walk(DeclName::ident(name), kind, false, WalkPurpose::Lookup).0
    }

    /// [`Sema::lookup_name`] for any declaration name: a name that is not
    /// an identifier (an operator-function-id) is never a parameter,
    /// template parameter or block-scope name here.
    pub(crate) fn lookup_name_dn(&self, dname: DeclName, kind: LookupKind) -> Found {
        self.lookup_name_scoped(dname, kind, false)
    }

    /// [`Sema::lookup_name_dn`] with the provenance of its scope walk
    /// (spec/ast.md §18.7.1). Like it, the lookup of a name notes its
    /// lookup-time mark (§18.17.1); the table's re-walk
    /// ([`Sema::written_walk`]) does not.
    pub(crate) fn lookup_name_provenance(
        &self,
        dname: DeclName,
        kind: LookupKind,
    ) -> (Found, WalkProvenance) {
        self.note_lookup_mark();
        self.lookup_name_walk(dname, kind, false, WalkPurpose::Provenance)
    }

    /// An unqualified namespace-name lookup can take a direct-hit shortcut
    /// even when directives provide additional paths to the same declaration.
    /// Record those paths from the full walk while preserving the original
    /// semantic result and lookup-time mark.
    pub(crate) fn remember_written_namespace_walk(
        &mut self,
        name: Symbol,
        kind: LookupKind,
        loc: kiln_source::Loc,
        original: Option<&Found>,
    ) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() || !loc.is_valid() {
            return;
        }
        let name = DeclName::ident(name);
        self.lmarks.suspend(true);
        let (covered, walk) =
            self.lookup_name_walk(name, kind, false, WalkPurpose::NamespaceRoutes);
        self.lmarks.suspend(false);
        let found = original.unwrap_or(&covered);
        let walk = (covered == *found).then_some(walk);
        let record = WrittenNamespaceWalk {
            name,
            raws: found.found.clone(),
            ambiguous: self.is_ambiguous_namespace_scope_lookup(found),
            walk,
        };
        self.written_walk_prov.namespace_names.insert(loc, record);
    }

    /// The unqualified lookup of an operator function name for an operator
    /// expression ([over.match.oper]/3.2): class scopes are skipped.
    pub(crate) fn lookup_operator_name(&self, dname: DeclName) -> Found {
        // An operator's lookup notes its own mark, under its token
        // (spec/ast.md §18.17.1), not the parser's window.
        let found = self.lookup_operator_name_walk(dname, false).0;
        if !found.decls.is_empty() {
            self.note_attempt_bound_lookup();
        }
        found
    }

    /// [`Sema::lookup_operator_name`] with the provenance of its scope walk
    /// (spec/ast.md §18.7.3, §18.9.1).
    pub(crate) fn lookup_operator_name_provenance(
        &self,
        dname: DeclName,
    ) -> (Found, WalkProvenance) {
        self.lookup_operator_name_walk(dname, true)
    }

    fn lookup_operator_name_walk(&self, dname: DeclName, prov: bool) -> (Found, WalkProvenance) {
        let purpose = if prov { WalkPurpose::Provenance } else { WalkPurpose::Lookup };
        self.lookup_name_walk(dname, LookupKind::Ordinary, true, purpose)
    }

    /// The declarations block scope `s` gives for `name` when `raw` is
    /// the last one found: a function is one of an overload set of every
    /// block-scope function and using-declarator target of the name
    /// ([basic.lookup.general]/1, [namespace.udecl]/1).
    fn block_scope_set(
        &self,
        s: &crate::scope::Scope,
        name: Symbol,
        raw: DeclId,
        kind: LookupKind,
    ) -> Vec<DeclId> {
        let fnlike = |d: DeclId| {
            matches!(
                self.kind_of(self.ast.strip_shadow(d)),
                DeclKind::Function | DeclKind::FunctionTemplate
            )
        };
        // [basic.scope.scope]/5 (P2169): every declaration of the scope
        // is found with a name-independent one (an ambiguity unless it is
        // the only one).
        if self.ast.decls.get(raw).misc().name_independent() {
            return s
                .locals
                .iter()
                .filter(|e| e.0 == name && e.2 == Ns::Ordinary)
                .map(|e| e.1)
                .collect();
        }
        // An unscoped enumerator declared after block-scope functions of
        // its name (clang accepts it, WP-929) is found with them: an
        // ambiguity, latest first.
        if kind == LookupKind::Ordinary && self.kind_of(raw) == DeclKind::EnumConstant {
            let mut v: Vec<DeclId> = s
                .locals
                .iter()
                .rev()
                .filter(|e| e.0 == name && e.2 == Ns::Ordinary && (e.1 == raw || fnlike(e.1)))
                .map(|e| e.1)
                .collect();
            v.dedup();
            return v;
        }
        if kind != LookupKind::Ordinary || !fnlike(raw) {
            return vec![raw];
        }
        s.locals
            .iter()
            .filter(|e| e.0 == name && e.2 == Ns::Ordinary && fnlike(e.1))
            .map(|e| e.1)
            .collect()
    }

    /// The declarations of `name` that block scope `s` makes visible to a
    /// lookup of `kind`, or `None` when there are none.
    fn lookup_in_block_scope(
        &self,
        s: &crate::scope::Scope,
        name: Symbol,
        kind: LookupKind,
    ) -> Option<Found> {
        // A hidden friend class of a local class ([class.friend]/11) is
        // found by no lookup; the recovery tag only by a tag lookup.
        let hidden = |d: DeclId| self.is_elab_only_local(d) || self.is_hidden_local_friend(d);
        let hit = match kind {
            LookupKind::Tag => s
                .locals
                .iter()
                .rev()
                .find(|e| e.0 == name && e.2 == Ns::Tag && !self.is_hidden_local_friend(e.1))
                .map(|e| e.1),
            LookupKind::Ordinary => s.find(name, Ns::Ordinary).or_else(|| {
                s.locals
                    .iter()
                    .rev()
                    .find(|e| e.0 == name && e.2 == Ns::Tag && !hidden(e.1))
                    .map(|e| e.1)
            }),
            LookupKind::All => {
                let v: Vec<DeclId> =
                    s.locals.iter().filter(|e| e.0 == name && !hidden(e.1)).map(|e| e.1).collect();
                let found = self.filter(v, kind);
                return (!found.is_empty()).then_some(found);
            }
            LookupKind::Nested | LookupKind::Type | LookupKind::Namespace => s
                .locals
                .iter()
                .rev()
                .find(|(n, d, _)| {
                    *n == name && !hidden(*d) && self.accept(self.ast.strip_shadow(*d), kind)
                })
                .map(|e| e.1),
        };
        let mut hit = self.prefer_valid_local(s, hit?);
        // As `filter`: an invalid typedef-name gives way to a class or
        // enumeration of the block.
        if kind != LookupKind::Tag
            && self.is_invalid_typedef_name(hit)
            && let Some(t) = s.find(name, Ns::Tag)
            && !hidden(t)
        {
            hit = t;
        }
        let found = self.filter(self.block_scope_set(s, name, hit, kind), kind);
        (!found.is_empty()).then_some(found)
    }

    /// Whether block-scope entry `d` is the invalid recovery tag of an
    /// elaborated reference to a typedef-name ([`Sema::act_on_tag`]):
    /// only a tag lookup (a later elaborated-type-specifier) finds it, so
    /// `I x;` still names the typedef (WP-1448).
    pub(crate) fn is_elab_only_local(&self, d: DeclId) -> bool {
        let n = self.ast.decls.get(d);
        n.has(DeclFlags::INVALID)
            && n.misc().friend() == kiln_ast::decl::FriendKind::Undeclared
            && is_tag_kind(n.kind())
    }

    /// A typedef or alias-declaration diagnosed as invalid.
    fn is_invalid_typedef_name(&self, d: DeclId) -> bool {
        kiln_ast::lookup::is_invalid_typedef_name(&self.ast, d)
    }

    /// clang `LookupResult::resolveKind` ("ignore an invalid declaration
    /// unless it's the only one left"): an invalid block-scope `hit`
    /// gives way to the latest valid declaration of its name in the same
    /// name space of scope `s`. So `R::X x; R::f(x);`, where the unknown
    /// type `R::f` makes `x` an invalid redeclaration, leaves later uses
    /// naming the first `x` (spec/sema.md §3).
    fn prefer_valid_local(&self, s: &crate::scope::Scope, hit: DeclId) -> DeclId {
        if !self.ast.decls.get(hit).has(DeclFlags::INVALID) {
            return hit;
        }
        let Some(&(name, _, ns)) = s.locals.iter().find(|e| e.1 == hit) else { return hit };
        s.locals
            .iter()
            .rev()
            .find(|e| e.0 == name && e.2 == ns && !self.ast.decls.get(e.1).has(DeclFlags::INVALID))
            .map_or(hit, |e| e.1)
    }

    /// A template parameter named `name` in a template parameter scope
    /// outside class scope `i` (of class `entity`) that belongs to a
    /// member of the class rather than to the class's own templates: its
    /// depth is at least the class's template levels. Such scopes are
    /// outside the class scope only for an out-of-line member definition.
    ///
    /// `tparams` lists the indices of the template parameter scopes,
    /// innermost last (found once per walk: a scan of the scopes below
    /// each class scope made a lookup from N nested classes O(N^2)).
    fn own_template_param_outside(
        &self,
        i: usize,
        tparams: &[usize],
        entity: DeclId,
        name: Symbol,
        kind: LookupKind,
    ) -> Option<DeclId> {
        let below = tparams.partition_point(|&j| j < i);
        if below == 0 {
            return None;
        }
        let levels = self.ctx_template_levels(entity);
        tparams[..below].iter().rev().find_map(|&j| {
            kiln_ast::expr::note_search_steps(1);
            let d = self.scopes[j].find(name, Ns::Ordinary)?;
            let depth = self.ast.template_parm(d)?.depth;
            (depth >= levels && self.accept(d, kind)).then_some(d)
        })
    }

    /// A template parameter named `name` in a template parameter scope
    /// immediately outside re-entered namespace scope `i` ([temp.local]/7-8,
    /// [basic.lookup.unqual]): in an out-of-line definition of a namespace
    /// member template (or a member of a class template defined outside its
    /// namespace), the declaration's template parameter scopes lie below the
    /// re-entered namespace scope(s) on the scope stack, yet those template
    /// parameters hide members of the re-entered namespaces.
    ///
    /// Stops at any non-namespace scope between `i` and the template
    /// parameter scopes (such as an enclosing class or block scope of a
    /// qualified friend declaration), so unrelated outer template parameters
    /// do not hide members of the qualified namespace. `checked` remembers
    /// the last template parameter scope index already searched for an inner
    /// namespace in the same contiguous chain so nested namespaces (`a::b::g`)
    /// scan the template heads at most once per lookup walk.
    fn template_param_outside_namespace(
        &self,
        i: usize,
        tparams: &[usize],
        checked: &mut usize,
        name: Symbol,
        kind: LookupKind,
    ) -> Option<DeclId> {
        let below = tparams.partition_point(|&j| j < i);
        if below == 0 {
            return None;
        }
        let last_tp = tparams[below - 1];
        if *checked == last_tp {
            return None;
        }
        if !self.scopes[last_tp + 1..i].iter().rev().all(|s| s.kind == ScopeKind::Namespace) {
            return None;
        }
        *checked = last_tp;
        let mut k = last_tp + 1;
        while k > 0 && self.scopes[k - 1].kind == ScopeKind::TemplateParams {
            k -= 1;
            kiln_ast::expr::note_search_steps(1);
            if let Some(d) = self.scopes[k].find(name, Ns::Ordinary)
                && self.accept(d, kind)
            {
                return Some(d);
            }
        }
        None
    }

    /// The indices of the template parameter scopes, innermost last.
    fn template_param_scopes(&self) -> Vec<usize> {
        self.scopes.template_param_scopes()
    }

    fn lookup_name_scoped(&self, dname: DeclName, kind: LookupKind, skip_records: bool) -> Found {
        self.note_lookup_mark();
        let found = self.lookup_name_walk(dname, kind, skip_records, WalkPurpose::Lookup).0;
        if !found.decls.is_empty() {
            self.note_attempt_bound_lookup();
        }
        found
    }

    /// Finds a namespace name declared directly in an open namespace
    /// scope, when its spelling has only one candidate in the TU.
    fn direct_namespace_name(&self, name: Symbol) -> Option<(DeclId, Found)> {
        let candidate = {
            let mut memo = self.classify_memo.borrow_mut();
            let index = &mut memo.namespaces;
            let end = self.ast.decls.len();
            // Start at the first new ID. Advancing the mapped DeclArena
            // iterator with skip would still construct the earlier IDs.
            for raw in index.scanned + 1..=end {
                kiln_ast::expr::note_search_steps(1);
                let d = DeclId::new(raw as u32);
                let decl = self.ast.decls.get(d);
                if matches!(decl.kind(), DeclKind::Namespace | DeclKind::NamespaceAlias)
                    && let Some(name) = decl.name().as_ident()
                {
                    let first = self.ast.first(d);
                    let entry = index.candidates.entry(name).or_insert(Some(first));
                    if *entry != Some(first) {
                        *entry = None;
                    }
                }
            }
            index.scanned = end;
            index.candidates.get(&name).copied().flatten()?
        };
        let owner = self.ast.decls.get(candidate).ctx()?;
        let owner = self.ast.primary_context(self.ast.redecl_context(owner));
        let scope = self
            .scopes
            .walk()
            .map(|(_, s)| s)
            .filter(|s| matches!(s.kind, ScopeKind::Namespace | ScopeKind::TranslationUnit))
            .filter_map(|s| s.entity)
            .find(|&e| self.ast.primary_context(e) == owner)?;
        let found = self.lookup_in(scope, name, LookupKind::Namespace);
        match found.decls.as_slice() {
            [d] if self.ast.first(*d) == candidate => Some((scope, found)),
            _ => None,
        }
    }

    /// The scope walk of [`Sema::lookup_name_scoped`], with its provenance
    /// when `prov` (spec/ast.md §18.7.1; empty otherwise, nothing
    /// allocated).
    #[allow(clippy::too_many_lines, reason = "one arm per scope kind")]
    fn lookup_name_walk(
        &self,
        dname: DeclName,
        kind: LookupKind,
        skip_records: bool,
        purpose: WalkPurpose,
    ) -> (Found, WalkProvenance) {
        let prov = purpose != WalkPurpose::Lookup;
        let mut p = WalkProvenance::default();
        let ident = dname.as_ident();
        let name = ident.unwrap_or(Symbol::from_index(0));
        // The namespaces nominated by the using-directives in scope here
        // and the namespace each one's members appear in (computed when
        // the walk first reaches a namespace scope; [namespace.udir]/2).
        let mut udirs: Option<Vec<(DeclId, DeclId, UdirVia, bool)>> = None;
        // With provenance: every edge of the directive graph explored
        // (spec/ast.md §18.16.4, WP-3961).
        let mut graph: Vec<UdirArrival> = Vec::new();
        // The template parameter scopes, found when a class or namespace
        // scope is first reached.
        let mut tparams: Option<Vec<usize>> = None;
        let mut checked_ns_tparams = usize::MAX;
        // The walk skips the local scopes that hold nothing (the scope
        // stack's walk index; an `else if` chain N deep made every lookup
        // O(N)) unless a prototype parameter list or a lambda's
        // init-captures attach to a scope position.
        let skip_empty = self.prototype_params.is_empty() && self.lambdas.is_empty();
        let mut next = self.scopes.len().checked_sub(1);
        while let Some(i) = next {
            let s = &self.scopes[i];
            next = if skip_empty {
                self.scopes.walk_below(i)
            } else {
                kiln_ast::expr::note_search_steps(1);
                i.checked_sub(1)
            };
            // [basic.scope.param]: the parameters of a declarator being
            // parsed, before the scope the declarator appears in.
            if kind != LookupKind::Tag
                && ident.is_some()
                && !self.prototype_params.is_empty()
                && let Some(d) = self.prototype_param_named(i + 1, name)
            {
                let found = self.filter(vec![d], kind);
                if !found.is_empty() {
                    return (found, p);
                }
            }
            // [expr.prim.lambda.capture]/6 (P2036): a lambda's
            // init-captures, from its introducer on.
            if kind != LookupKind::Tag
                && ident.is_some()
                && !self.lambdas.is_empty()
                && let v = self.lambda_init_captures_named(i + 1, name)
                && !v.is_empty()
            {
                let found = self.filter(v, kind);
                if !found.is_empty() {
                    return (found, p);
                }
            }
            if s.kind == ScopeKind::TemplateParams {
                // [temp.local]/6: template parameter names.
                if kind != LookupKind::Tag
                    && ident.is_some()
                    && let Some(d) = s.find(name, Ns::Ordinary)
                    && self.accept(d, kind)
                {
                    return (self.filter(vec![d], kind), p);
                }
                continue;
            }
            if s.is_local() {
                if ident.is_some()
                    && let Some(found) = self.lookup_in_block_scope(s, name, kind)
                {
                    if prov {
                        p.scope = self.enclosing_scope_decl(i);
                        p.in_block = true;
                        if purpose == WalkPurpose::NamespaceRoutes
                            || found.found.iter().any(|&raw| self.ast.shadow_using(raw).is_some())
                            || found.decls.iter().any(|&d| {
                                matches!(
                                    self.kind_of(d),
                                    DeclKind::Function | DeclKind::FunctionTemplate
                                ) || self.is_ns_anon_indirect(d)
                            })
                        {
                            p.block_raws = self.block_scope_raws(s, name, kind);
                        }
                    }
                    return (found, p);
                }
                // An operator or literal-operator name a block-scope
                // using-declarator introduced hides the outer ones
                // ([basic.lookup.unqual]/4, [lex.ext]/5).
                if ident.is_none() && !s.local_names.is_empty() {
                    let v: Vec<DeclId> =
                        s.local_names.iter().filter(|e| e.0 == dname).map(|e| e.1).collect();
                    let found = self.filter(v.iter().copied(), kind);
                    if !found.is_empty() {
                        if prov {
                            p.scope = self.enclosing_scope_decl(i);
                            p.in_block = true;
                            if found.decls.iter().any(|&d| {
                                matches!(
                                    self.kind_of(d),
                                    DeclKind::Function | DeclKind::FunctionTemplate
                                )
                            }) {
                                p.block_raws = v
                                    .into_iter()
                                    .filter_map(|raw| {
                                        if self.ast.decls.hidden_shadow(raw).is_some() {
                                            return None;
                                        }
                                        self.module_visible_redecl(raw)
                                    })
                                    .collect();
                            }
                        }
                        return (found, p);
                    }
                }
                continue;
            }
            if s.kind == ScopeKind::LinkageSpec {
                continue;
            }
            let Some(entity) = s.entity else { continue };
            if s.kind == ScopeKind::Record {
                if skip_records {
                    continue;
                }
                // [temp.local]/7: in a member template defined outside its
                // class, the class's members (and its bases') do not hide
                // the member's own template parameters, whose scopes lie
                // outside the re-entered class scope (`template <unsigned
                // size> void P::f() { size; }` with a base `size()`).
                if kind != LookupKind::Tag
                    && ident.is_some()
                    && let Some(d) = self.own_template_param_outside(
                        i,
                        tparams.get_or_insert_with(|| self.template_param_scopes()),
                        entity,
                        name,
                        kind,
                    )
                {
                    return (self.filter(vec![d], kind), p);
                }
                let found = self.lookup_in_class_unqual(entity, dname, kind);
                if !found.is_empty() || found.ambiguity.is_some() {
                    if prov {
                        p.scope = Some(entity);
                        p.in_class = true;
                    }
                    return (found, p);
                }
                continue;
            }
            // [dcl.enum]/11: an unscoped enumeration's enumerators are
            // declared in the enclosing scope, where the lookup finds them
            // together with whatever else that scope declares (an overload
            // set of the same name makes `enum { f, g = f }` ambiguous;
            // WP-929).
            if s.kind == ScopeKind::Enum && !self.is_scoped_enum(entity) {
                continue;
            }
            // [temp.local]/7-8: in an out-of-line definition of a template or
            // class template member outside its namespace, the declaration's
            // template parameters hide members of the re-entered namespace(s)
            // (and namespaces nominated by using-directives there), even
            // though their scopes lie below the re-entered namespace scopes.
            if s.kind == ScopeKind::Namespace
                && kind != LookupKind::Tag
                && ident.is_some()
                && let Some(d) = self.template_param_outside_namespace(
                    i,
                    tparams.get_or_insert_with(|| self.template_param_scopes()),
                    &mut checked_ns_tparams,
                    name,
                    kind,
                )
            {
                return (self.filter(vec![d], kind), p);
            }
            let local = self.ast.lookup_local(entity, dname);
            if !matches!(s.kind, ScopeKind::Namespace | ScopeKind::TranslationUnit) {
                let own = self.filter(local.iter_ordinary(), kind);
                if !own.is_empty() {
                    return (own, p);
                }
                continue;
            }
            // A directive can make the unique candidate appear in its
            // declaring namespace or an enclosing namespace. The open
            // declaring scope already finds it directly. At that scope,
            // written references record the direct declaration's provenance.
            if kind == LookupKind::Namespace
                && purpose != WalkPurpose::NamespaceRoutes
                && udirs.is_none()
                && self.any_using_directive()
                && let Some((scope, found)) = self.direct_namespace_name(name)
            {
                if prov {
                    p.scope = Some(scope);
                }
                return (found, p);
            }
            // The nominated namespaces' results, after the namespace's own.
            let mut nominated: Vec<DeclId> = Vec::new();
            // [namespace.udir]/2: the members of a nominated namespace
            // appear as if declared in the nearest enclosing namespace of
            // both the directive's scope and the nominated namespace; the
            // first namespace scope out from there that encloses it when
            // that namespace has no open scope.
            let dirs = udirs.get_or_insert_with(|| {
                self.visible_using_directives(if prov { Some(&mut graph) } else { None })
            });
            // A stable partition: the entries whose members appear here
            // are taken in order, the rest keep theirs (one pass, not a
            // `remove` per entry; WP-3961).
            let mut kept = 0;
            for j in 0..dirs.len() {
                if self.encloses(entity, dirs[j].1) {
                    let (n, _, via, _) = dirs[j];
                    for decl in self.ast.lookup_local(n, dname).iter_ordinary() {
                        if prov {
                            p.udirs.push(UdirHit { decl, nominated: n, via });
                        }
                        if self.ast.decls.hidden_shadow(decl).is_none()
                            && let Some(resolved) = self.module_visible_redecl_in(n, decl)
                        {
                            nominated.push(resolved);
                        }
                    }
                } else {
                    dirs.swap(kept, j);
                    kept += 1;
                }
            }
            dirs.truncate(kept);
            // United with the namespace's own declarations (clang's
            // `CppNamespaceLookup`); nothing found filters to nothing.
            let local_visible = local
                .iter_ordinary()
                .filter(|&raw| self.ast.decls.hidden_shadow(raw).is_none())
                .filter_map(|raw| self.module_visible_redecl_in(entity, raw));
            let filtered = self.ast.filter_lookup(
                local_visible.chain(nominated),
                kind,
                &mut |d| self.accept(d, kind),
                &mut Some,
            );
            let found = self.found_now(filtered);
            if !found.is_empty() {
                if prov {
                    p.scope = Some(entity);
                    if !p.udirs.is_empty() {
                        p.udir_graph = graph;
                    }
                }
                return (found, p);
            }
            p.udirs.clear();
        }
        (Found::default(), p)
    }

    /// The nearest enclosing declaration owning scope index `idx` (used only
    /// when provenance is requested for a block-scope lookup, WP-3885).
    fn enclosing_scope_decl(&self, idx: usize) -> Option<DeclId> {
        self.scopes[..=idx].iter().rev().find_map(|s| s.entity).or(Some(self.ctx))
    }

    /// All visible raw declarations of `name` in block scope `s` (before
    /// `filter` deduplicates shadows, keeping the latest non-shadow redecl
    /// of each entity; WP-3885).
    fn block_scope_raws(
        &self,
        s: &crate::scope::Scope,
        name: Symbol,
        kind: LookupKind,
    ) -> Vec<DeclId> {
        let hidden = |d: DeclId| self.is_elab_only_local(d) || self.is_hidden_local_friend(d);
        let mut out: Vec<DeclId> = Vec::new();
        for e in &s.locals {
            if e.0 != name || hidden(e.1) || (kind == LookupKind::Ordinary && e.2 != Ns::Ordinary) {
                continue;
            }
            let raw = e.1;
            if self.ast.decls.hidden_shadow(raw).is_some() {
                continue;
            }
            let Some(raw) = self.module_visible_redecl(raw) else { continue };
            let target = self.ast.strip_shadow(raw);
            if !self.accept(target, kind) {
                continue;
            }
            if raw == target {
                let key = self.ast.first(target);
                if let Some(slot) = out.iter_mut().find(|&&mut prev| {
                    prev == self.ast.strip_shadow(prev) && self.ast.first(prev) == key
                }) {
                    *slot = raw;
                    continue;
                }
            }
            out.push(raw);
        }
        out
    }

    /// The namespaces nominated by the using-directives visible from the
    /// current scope, transitively ([namespace.udir]/4), each with the
    /// namespace its members appear in for unqualified lookup: the
    /// nearest enclosing namespace of the nominated namespace and of the
    /// innermost namespace containing the directive's scope (clang's
    /// `UnqualUsingDirectiveSet`). A block-scope directive counts as in
    /// its innermost lexical namespace, even when a qualified definition
    /// re-enters a more deeply nested namespace for lookup. Each namespace
    /// appears once; the trailing `bool` is true when the namespace was
    /// reached transitively (chain length >= 2) or via more than one
    /// directive path (deduplicated). With `graph`, every edge explored
    /// is appended to it, the deduplicated ones included (spec/ast.md
    /// §18.16.4, WP-3961).
    fn visible_using_directives(
        &self,
        mut graph: Option<&mut Vec<UdirArrival>>,
    ) -> Vec<(DeclId, DeclId, UdirVia, bool)> {
        let mut out: Vec<(DeclId, DeclId, UdirVia, bool)> = Vec::new();
        let tables = &self.ast.lookup;
        // The scopes that hold nothing do not matter here (the scope
        // stack's walk).
        let has_local = self.scopes.walk().any(|(_, s)| s.is_local() && !s.using_dirs.is_empty());
        if tables.has_no_using_directives() && !has_local {
            return out;
        }
        let mut local: FxHashMap<DeclId, Vec<(DeclId, DeclId)>> = FxHashMap::default();
        let mut work: Vec<(DeclId, DeclId, UdirVia, bool)> = Vec::new();
        // `out`'s index by namespace once it is long (a linear search made a
        // file of N directives O(N^2) per lookup; WP-3961).
        let mut index: FxHashMap<DeclId, usize> = FxHashMap::default();
        for (_, s) in self.scopes.walk() {
            if s.is_local() {
                for &d in &s.using_dirs {
                    if let Some(n) = self.ast.using_target(d) {
                        let holder = self.local_using_lexical_namespace(d);
                        local.entry(holder).or_default().push((n, d));
                    }
                }
            } else if matches!(s.kind, ScopeKind::Namespace | ScopeKind::TranslationUnit)
                && let Some(e) = s.entity
            {
                let holder = self.ast.primary_context(e);
                let dirs = tables.using_directives(holder);
                work.extend(dirs.iter().rev().map(|&n| (n, e, UdirVia::Namespace(holder), false)));
                // Process local directives at their lexical namespace's
                // turn. A directive in a re-entered namespace can reach
                // the same nominee at a nearer lookup level.
                if let Some(dirs) = local.remove(&holder) {
                    work.extend(
                        dirs.into_iter()
                            .rev()
                            .map(|(n, d)| (n, holder, UdirVia::Directive(d), false)),
                    );
                }
            }
            while let Some((n, eff, via, transitive)) = work.pop() {
                // The parse_scaling regression counts these steps to catch
                // namespace-name lookups that walk using-directives again.
                kiln_ast::expr::note_search_steps(1);
                let n = self.ast.first(n);
                if let Some(g) = graph.as_deref_mut() {
                    let from = match via {
                        UdirVia::Namespace(m) if transitive => UdirFrom::Ns(m),
                        _ => UdirFrom::Root { via, eff },
                    };
                    g.push(UdirArrival { to: n, from });
                }
                let at = if out.len() > 16 {
                    if index.is_empty() {
                        index.extend(out.iter().enumerate().map(|(i, e)| (e.0, i)));
                    }
                    index.get(&n).copied()
                } else {
                    out.iter().position(|e| e.0 == n)
                };
                if let Some(at) = at {
                    let existing = &mut out[at];
                    if !transitive
                        && !existing.3
                        && let (UdirVia::Namespace(prev_h), UdirVia::Namespace(cur_h)) =
                            (existing.2, via)
                        && self.is_inline_descendant(prev_h, cur_h)
                    {
                        // Same directive in inline namespace `prev_h` propagated
                        // into enclosing `cur_h`; widen `via` so duplicate checks
                        // scan both `cur_h` and `prev_h`.
                        existing.2 = UdirVia::Namespace(cur_h);
                    } else {
                        existing.3 = true;
                    }
                    continue;
                }
                if !index.is_empty() {
                    index.insert(n, out.len());
                }
                out.push((n, self.common_namespace(n, eff), via, transitive));
                let next = tables.using_directives(n);
                work.extend(next.iter().rev().map(|&m| (m, eff, UdirVia::Namespace(n), true)));
            }
        }
        out
    }

    fn local_using_lexical_namespace(&self, d: DeclId) -> DeclId {
        let mut cur = Some(d);
        for _ in 0..10_000 {
            let Some(c) = cur else { break };
            cur = match self.kind_of(c) {
                DeclKind::Namespace | DeclKind::TranslationUnit => {
                    return self.ast.primary_context(c);
                }
                // A rebuilt directive still belongs to its written block.
                DeclKind::UsingDirective => {
                    self.ast.instantiated_from(c).or_else(|| self.ast.decls.lexical_ctx(c))
                }
                DeclKind::CXXRecord => {
                    self.block_using_closure_parent(c).or_else(|| self.ast.decls.lexical_ctx(c))
                }
                _ => self.ast.decls.lexical_ctx(c),
            };
        }
        self.ast.tu
    }

    /// True when namespace `child` (primary) is nested inside `ancestor`
    /// (primary) solely through inline namespaces (matching
    /// [`Ast::add_using_directive`]).
    fn is_inline_descendant(&self, child: DeclId, ancestor: DeclId) -> bool {
        let mut cur = self.ast.first(child);
        let target = self.ast.first(ancestor);
        for _ in 0..64 {
            if !self.ast.decls.namespace(cur).is_some_and(kiln_ast::decl::NamespaceData::is_inline)
            {
                return false;
            }
            let Some(parent) = self.ast.decls.get(cur).ctx() else { return false };
            let p = self.ast.first(self.ast.redecl_context(parent));
            if p == target {
                return true;
            }
            cur = p;
        }
        false
    }

    /// The nearest namespace (or the translation unit) that encloses
    /// both namespace `a` and namespace `b` (each encloses itself).
    pub(crate) fn common_namespace(&self, a: DeclId, b: DeclId) -> DeclId {
        let mut cur = Some(b);
        for _ in 0..10_000 {
            let Some(c) = cur else { break };
            if matches!(self.kind_of(c), DeclKind::Namespace | DeclKind::TranslationUnit)
                && self.encloses(c, a)
            {
                return self.ast.first(c);
            }
            cur = self.ast.decls.get(c).ctx();
        }
        self.ast.tu
    }

    /// The order in which clang lists the declarations of an ambiguous
    /// lookup result `decls` (in lookup-table order). An unqualified
    /// lookup that ends at a namespace scope first finds the names
    /// declared in that open scope instance, most recent first (clang's
    /// `IdentifierResolver` chain), then the namespace's lookup table;
    /// duplicates are then removed by moving the last entry into the
    /// duplicate's place (`LookupResult::resolveKind`).
    /// Whether the current context is written inside the definition of
    /// class `c` (its lexical parents reach `c`): an out-of-line member
    /// definition (including its parameter list while `declarator_records`
    /// temporarily sets `self.ctx` to `c`) is not.
    fn lexically_within(&self, c: DeclId) -> bool {
        let mut cur = Some(self.declarator_records.first().map_or(self.ctx, |r| r.saved_ctx));
        let mut n = 0;
        while let Some(x) = cur
            && n < 1024
        {
            if self.ast.first(x) == c {
                return true;
            }
            cur = self.ast.decls.lexical_ctx(x).or_else(|| self.ast.decls.get(x).ctx());
            n += 1;
        }
        false
    }

    pub(crate) fn ambiguity_order(&self, decls: &[DeclId], unqualified: bool) -> Vec<DeclId> {
        if !unqualified {
            return decls.to_vec();
        }
        // An unscoped enumerator belongs to the scope enclosing its
        // enumeration ([dcl.enum]/11), where clang lists it among the
        // scope's own declarations, latest first (WP-929).
        let ctx_of = |d: DeclId| {
            let mut c = self.ast.decls.get(d).ctx()?;
            if self.kind_of(c) == DeclKind::Enum && !self.is_scoped_enum(c) {
                c = self.ast.decls.get(c).ctx()?;
            }
            Some(self.ast.first(self.ast.redecl_context(c)))
        };
        // Members of one class looked up from inside its definition
        // (clang's scope chain, not the class's lookup table): latest
        // first, as the namespace-scope ones below. Not in an out-of-line
        // member (`int S::g() { ... }`), which looks into the class.
        if let Some(c) = decls.first().and_then(|&d| ctx_of(d))
            && self.kind_of(c) == DeclKind::CXXRecord
            && decls.iter().all(|&d| ctx_of(d) == Some(c))
            && self.lexically_within(c)
        {
            let mut v = decls.to_vec();
            v.sort_by_key(|d| std::cmp::Reverse(d.index()));
            return v;
        }
        let Some(scope) = self.scopes.iter().rev().find(|s| {
            matches!(s.kind, ScopeKind::Namespace | ScopeKind::TranslationUnit)
                && s.entity.is_some_and(|e| {
                    let e = self.ast.first(e);
                    decls.iter().any(|&d| ctx_of(d) == Some(e))
                })
        }) else {
            return decls.to_vec();
        };
        let entity = scope.entity.map(|e| self.ast.first(e));
        let mut in_scope: Vec<DeclId> = decls
            .iter()
            .copied()
            .filter(|&d| ctx_of(d) == entity && d.index() >= scope.first_decl)
            .collect();
        if in_scope.is_empty() {
            return decls.to_vec();
        }
        in_scope.sort_by_key(|d| std::cmp::Reverse(d.index()));
        let mut v = in_scope;
        v.extend_from_slice(decls);
        let mut i = 0;
        while i < v.len() {
            if v[..i].contains(&v[i]) {
                let last = v.pop().expect("non-empty");
                if i < v.len() {
                    v[i] = last;
                }
                continue;
            }
            i += 1;
        }
        v
    }

    /// Class member lookup of `name` in class `c` ([class.member.lookup]):
    /// the class's own members (its injected-class-name included,
    /// [class.pre]/2), else the members found in its direct bases,
    /// searched recursively. A name found in a class hides the same name
    /// in that class's bases. Different declaration sets found through
    /// different bases, or one non-static member found in distinct base
    /// subobjects, make the lookup ambiguous ([`Found::ambiguity`]); a
    /// static member, type or enumerator found in several subobjects of
    /// the same type is not ([class.member.lookup]/6).
    /// A declaration found in a class dominates the declarations found in
    /// that class's virtual bases (WP-078a).
    pub fn lookup_in_class(&self, c: DeclId, name: Symbol, kind: LookupKind) -> Found {
        self.lookup_in_class_dn(c, DeclName::ident(name), kind)
    }

    /// [`Sema::lookup_in_class`] for any declaration name.
    pub(crate) fn lookup_in_class_dn(&self, c: DeclId, name: DeclName, kind: LookupKind) -> Found {
        self.note_lookup_mark();
        let found = self.lookup_in_class_with(c, name, kind, false, false);
        if !found.decls.is_empty() {
            self.note_attempt_bound_lookup();
            self.note_member_bits_read(&found.decls, &found.found);
        }
        found
    }

    /// The class-scope step of unqualified lookup ([basic.lookup.unqual]/2,
    /// [class.member.lookup]): as [`Sema::lookup_in_class_dn`], except that
    /// in a template definition a dependent base class is not searched
    /// ([temp.dep.general]/3): a base declared in a dependent context (a
    /// local class of a function template, a member class of a class
    /// template) that is not the current instantiation here (clang
    /// `lookupInBases` skips such a base). The names it declares are
    /// found by a qualified name (`this->m`, `A::m`) only
    /// (spec/sema-templates.md §3.1.1, WP-1084).
    pub(crate) fn lookup_in_class_unqual(
        &self,
        c: DeclId,
        name: DeclName,
        kind: LookupKind,
    ) -> Found {
        let found = self.lookup_in_class_with(c, name, kind, self.inst.stack.is_empty(), false);
        if !found.decls.is_empty() {
            self.note_member_bits_read(&found.decls, &found.found);
        }
        found
    }

    /// Whether base class `b` is a dependent base here: a class declared
    /// in a dependent context ([temp.dep.type]/9) that is not the current
    /// instantiation, i.e. the context of the lookup is not nested in it
    /// ([temp.dep.type]/1, clang `isCurrentInstantiation`).
    fn is_dependent_base(&self, b: DeclId) -> bool {
        self.ast.decls.get(b).has(DeclFlags::DEPENDENT_CTX)
            && self.kind_of(b) == DeclKind::CXXRecord
            && !self.encloses(b, self.ctx)
    }

    /// The class member search of `name` in `c`: a qualified name, a
    /// member access, a class-specific operator, or the class-scope step
    /// of an unqualified lookup (which goes on to the enclosing scopes).
    /// Delegates to [`kiln_ast::Ast::lookup_in_class_core`].
    fn lookup_in_class_with(
        &self,
        c: DeclId,
        name: DeclName,
        kind: LookupKind,
        skip_dependent_bases: bool,
        injected_all: bool,
    ) -> Found {
        let res = self.ast.lookup_in_class_core(
            c,
            name,
            kind,
            ClassLookupOptions { is_c: self.is_c(), injected_all, require_complete_bases: false },
            &mut |raw| self.module_visible_redecl(raw),
            &mut |b| skip_dependent_bases && self.is_dependent_base(b),
        );
        // The search read the base-specifier choice of every class it went
        // through (spec/ast.md §18.14.11, rule L), whatever it found and
        // whatever its form: an unqualified name's class-scope step that
        // finds nothing read it too (a choice that brought the name in
        // would hide the outer declaration).
        self.note_base_choice_reads(&res.through);
        let filtered = kiln_ast::lookup::FilteredLookup { decls: res.decls, found: res.found };
        Found { naming: res.naming, ambiguity: res.ambiguity, ..self.found_now(filtered) }
    }

    /// The number of classes the class member search of `name` in `c`
    /// ([`Sema::lookup_in_class`]) searches: at most one per class and
    /// virtual base subobject of `c`, plus one per non-virtual base
    /// subobject on the way to the classes the name is found in
    /// (spec/sema.md, "Class member lookup cost"; WP-3404).
    pub fn class_member_search_visits(&self, c: DeclId, name: DeclName, kind: LookupKind) -> usize {
        self.ast
            .lookup_in_class_core(
                c,
                name,
                kind,
                ClassLookupOptions {
                    is_c: self.is_c(),
                    injected_all: false,
                    require_complete_bases: false,
                },
                &mut |raw| self.module_visible_redecl(raw),
                &mut |_| false,
            )
            .visits
    }

    /// True if `class` has `v` as a (direct or indirect) virtual base
    /// (clang `isVirtuallyDerivedFrom`).
    /// Each class is walked once (WP-400).
    pub(crate) fn has_virtual_base(&self, class: DeclId, v: DeclId) -> bool {
        self.ast.has_virtual_base(class, v)
    }

    /// Reports an ambiguous class member lookup ([class.member.lookup]/6)
    /// with clang's diagnostics; true if `found` was ambiguous.
    pub(crate) fn diagnose_member_ambiguity(
        &self,
        found: &Found,
        name: DeclName,
        loc: kiln_source::Loc,
    ) -> bool {
        let Some(amb) = &found.ambiguity else { return false };
        let text = self.decl_name_str(name);
        match amb {
            MemberAmbiguity::Types(decls) => {
                let mut msg =
                    self.diag(kiln_diag::DiagId::sema_ambiguous_member_types, loc).arg(text);
                for &d in decls {
                    // A type is printed (clang: a typedef-name's
                    // underlying type, else the declared type).
                    let loc = self.ast.decls.get(d).loc();
                    let k = self.kind_of(d);
                    let note = if matches!(k, DeclKind::Typedef | DeclKind::TypeAlias) {
                        let ty = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
                        let ty = match self.ast.types.view(ty.ty()) {
                            kiln_ast::types::TypeView::Typedef { underlying, .. } => underlying,
                            _ => ty,
                        };
                        self.diag(kiln_diag::DiagId::note_ambiguous_member_type_found, loc)
                            .arg(self.ty_arg(ty))
                    } else if is_type_kind(k) {
                        // clang prints the class's type with its scope
                        // (`getTypeDeclType`), without an `aka`.
                        let names = crate::names::sema_names(self);
                        let ty = kiln_ast::types::print_type(
                            &self.ast.types,
                            &names,
                            self.tag_type(d),
                            kiln_ast::types::PrintOptions::CANONICAL,
                        );
                        self.diag(kiln_diag::DiagId::note_ambiguous_member_type_found, loc)
                            .arg(format!("'{ty}'"))
                    } else {
                        self.diag(kiln_diag::DiagId::note_ambiguous_member_found, loc)
                    };
                    msg = msg.with_note(note);
                }
                self.emit(msg);
            }
            MemberAmbiguity::Subobjects { decl, paths } => {
                let naming = found.naming.unwrap_or(*decl);
                let nty = self.tag_type(naming);
                let base_ty = paths.first().and_then(|p| p.written.last().copied()).unwrap_or(nty);
                let display = crate::conv::bases::ambiguous_paths_string(self, nty, paths);
                let note = self.diag(
                    kiln_diag::DiagId::note_ambiguous_member_found,
                    self.ast.decls.get(*decl).loc(),
                );
                let msg = self
                    .diag(kiln_diag::DiagId::sema_ambiguous_member_subobjects, loc)
                    .arg(text)
                    .arg(self.ty_arg(base_ty))
                    .arg(display)
                    .with_note(note);
                self.emit(msg);
            }
        }
        true
    }

    /// True if namespace `outer` is `inner` or encloses it.
    pub(crate) fn encloses(&self, outer: DeclId, inner: DeclId) -> bool {
        let outer = self.ast.first(outer);
        let mut cur = Some(inner);
        for _ in 0..10_000 {
            let Some(c) = cur else { return false };
            if self.ast.first(c) == outer {
                return true;
            }
            cur = self.ast.decls.get(c).ctx();
        }
        false
    }

    /// Looks `name` up in the innermost scope only (for redeclaration
    /// checks, [basic.scope.declarative]): its locals, or the table of
    /// its entity. Using-shadows are not included (see
    /// [`Sema::current_scope_shadows`]).
    pub fn lookup_current_scope(&self, name: Symbol) -> Vec<DeclId> {
        let mut v = self.current_scope_raw(name);
        v.retain(|&d| self.kind_of(d) != DeclKind::UsingShadow);
        v
    }

    /// The using-shadows named `name` in the innermost scope (for the
    /// [namespace.udecl]/11 conflict checks).
    pub fn current_scope_shadows(&self, name: Symbol) -> Vec<DeclId> {
        let mut v = self.current_scope_raw(name);
        v.retain(|&d| self.kind_of(d) == DeclKind::UsingShadow);
        v
    }

    pub(crate) fn current_scope_raw(&self, name: Symbol) -> Vec<DeclId> {
        self.current_scope_raw_dn(DeclName::ident(name))
    }

    /// [`Sema::current_scope_raw`] for any declaration name (block scopes
    /// hold identifiers only). The members of a namespace's inline
    /// namespaces are in other scopes and are not included
    /// ([basic.scope.scope]/4, [namespace.def.general]/6; clang's
    /// `FilterLookupForScope` without `AllowInlineNamespace`).
    pub(crate) fn current_scope_raw_dn(&self, dname: DeclName) -> Vec<DeclId> {
        self.current_scope_raw_impl(dname, false)
    }

    /// [`Sema::current_scope_raw_dn`] including the members of inline
    /// namespaces: what an explicit specialization may name
    /// ([temp.expl.spec]/3, [namespace.memdef]/2).
    pub(crate) fn current_scope_with_inline_dn(&self, dname: DeclName) -> Vec<DeclId> {
        self.current_scope_raw_impl(dname, true)
    }

    fn current_scope_raw_impl(&self, dname: DeclName, with_inline: bool) -> Vec<DeclId> {
        let Some(i) = self.scopes.iter().rposition(|s| !s.is_transparent()) else {
            return Vec::new();
        };
        let s = &self.scopes[i];
        if s.is_local() {
            let Some(name) = dname.as_ident() else {
                return s.local_names.iter().filter(|e| e.0 == dname).map(|e| e.1).collect();
            };
            let mut out: Vec<DeclId> = Vec::new();
            // The outermost block of a control statement's sub-statement
            // also conflicts with the condition's names ([basic.scope.block]/2).
            let parent = i.checked_sub(1).map(|j| &self.scopes[j]);
            if s.kind == ScopeKind::Block
                && let Some(c) = parent
                && c.kind == ScopeKind::Control
            {
                out.extend(c.locals.iter().filter(|e| e.0 == name).map(|e| e.1));
            }
            // The compound statement of a function-try-block, and each of
            // its handlers (its exception-declaration and its outermost
            // block), conflict with the parameters ([basic.scope.block]/2).
            let fn_try = if s.fn_try_block {
                parent
            } else if s.kind == ScopeKind::Block
                && parent.is_some_and(|c| c.fn_try_block && c.kind == ScopeKind::Control)
            {
                i.checked_sub(2).map(|j| &self.scopes[j])
            } else {
                None
            };
            if let Some(f) = fn_try
                && f.kind == ScopeKind::Function
            {
                out.extend(f.locals.iter().filter(|e| e.0 == name).map(|e| e.1));
            }
            out.extend(s.locals.iter().filter(|e| e.0 == name).map(|e| e.1));
            return out;
        }
        match s.entity {
            Some(e) => self
                .ast
                .lookup_local(e, dname)
                .iter_with_inline()
                .filter(|&(d, via_inline)| {
                    (with_inline || !via_inline) && self.module_redecl_candidate(d)
                })
                .map(|(d, _)| d)
                .collect(),
            None => Vec::new(),
        }
    }

    /// Adds a function-local declaration to the innermost local scope.
    pub fn push_local(&mut self, name: Symbol, d: DeclId) {
        let ns = if is_tag_kind(self.kind_of(self.ast.strip_shadow(d))) {
            Ns::Tag
        } else {
            Ns::Ordinary
        };
        // Every local variable may take the return slot (clang
        // `Scope::AddDecl` fills `ReturnSlots`; parameters do not).
        let var = self.kind_of(d) == DeclKind::Var;
        if let Some(i) = self.scopes.iter().rposition(crate::scope::Scope::is_local) {
            let s = self.scopes.scope_mut(i);
            s.locals.push((name, d, ns));
            if var {
                s.nrvo.slots.push(d);
            }
        }
    }

    /// Adds the tag `d`, declared from a class scope nested in a block
    /// (an elaborated-type-specifier in a local class's member
    /// declaration; [basic.scope.pdecl]/7), to the innermost block or
    /// function scope below that class scope, past a member function's
    /// replayed parameter scope.
    pub(crate) fn push_local_block(&mut self, name: Symbol, d: DeclId) {
        let block = |s: &crate::scope::Scope| {
            matches!(s.kind, ScopeKind::Block | ScopeKind::Control | ScopeKind::Function)
        };
        if let Some(i) = self.scopes.iter().rposition(block) {
            self.scopes.scope_mut(i).locals.push((name, d, Ns::Tag));
        }
    }

    /// Adds a block-scope declaration of operator function `d` to the
    /// innermost local scope ([`crate::scope::Scope::local_ops`]).
    pub(crate) fn push_local_operator(
        &mut self,
        op: kiln_ast::names::OverloadedOperator,
        d: DeclId,
    ) {
        if self.in_local_scope()
            && let Some(s) = self.scopes.iter_mut().rev().find(|s| s.is_local())
        {
            s.local_ops.push((op, d));
        }
    }

    /// Adds the `UsingShadow` `d` of an operator or literal-operator name
    /// to the innermost local scope ([`crate::scope::Scope::local_names`]).
    pub(crate) fn push_local_name(&mut self, name: DeclName, d: DeclId) {
        if let Some(s) = self.scopes.iter_mut().rev().find(|s| s.is_local()) {
            s.local_names.push((name, d));
        }
    }

    /// True while the innermost non-linkage scope is function-local.
    pub fn in_local_scope(&self) -> bool {
        self.scopes
            .iter()
            .rev()
            .find(|s| !s.is_transparent() && s.kind != ScopeKind::Enum)
            .is_some_and(super::scope::Scope::is_local)
    }
}
