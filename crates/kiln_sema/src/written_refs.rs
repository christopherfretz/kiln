//! Recording into the written-reference table (spec/ast.md §18,
//! WP-1930). The parser calls these at the sites where it consumed a
//! name; sema itself only patches overloaded names after overload
//! resolution and records lambda captures. Every entry point is one
//! branch on the table's flag when recording is off.

mod declarative_verify;
mod inst_verify;
mod reflect;
mod selection_verify;
mod template_id;
pub use reflect::ReflectName;
pub use template_id::{TemplateIdCapture, TemplateIdRecordSite};

use kiln_ast::decl::{DeclFlags, DeclKind, FriendTarget};
use kiln_ast::expr::{ExprFlags, ExprKind};
use kiln_ast::names::{DeclName, OverloadedOperator as OO};
use kiln_ast::types::{ArgView, Nns, TemplateName, TypeFlags, TypeView};
use kiln_ast::written_refs::{
    AdlReach, AdlSet, DefOnlyObject, DefOnlyRoutes, FOUND_ADL, FOUND_DEPENDENT_BASE,
    FOUND_UNRESOLVED_USING, FormedType, FoundDecl, ObjectSite, ObjectSiteForm, PatternNode,
    QualLink, QualPath, QualStep, REF_DEPENDENT, REF_DEPENDENT_TYPE_MEMBER, REF_INEXACT,
    REF_MEMBER, REF_UNRESOLVED, ROUTES_AMBIGUOUS, ROUTES_COMPLETE, RangeFault, RefLookup, RefMark,
    RefQualifier, RefRole, RefUdirPath, Route, RouteKind, RouteSetId, WrittenRef, WrittenRefId,
};
use kiln_ast::{DeclId, ExprId, NnsId, QualType};
use kiln_diag::DiagId;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{FileId, Loc, SourceManager, Span};

use crate::Sema;
use crate::lookup::{
    UdirArrival, UdirFrom, UdirHit, UdirVia, WalkProvenance, WrittenNameCandidate,
    WrittenNamespaceWalk, WrittenUdir,
};

/// The work bound of one route collection's directive paths (spec/ast.md
/// §18.16.4, WP-3961): arrivals visited plus directives written into
/// paths. Past it the route set fails closed (`ROUTES_COMPLETE` clear),
/// so a lattice of directives with exponentially many paths stays cheap.
pub(crate) const MAX_UDIR_PATH_STEPS: usize = 1 << 18;

/// The directive lookup shared by all candidates from one walk.
#[derive(Default)]
pub(crate) struct WrittenUdirIndex<'a> {
    own_decls: FxHashSet<DeclId>,
    own_entities: FxHashSet<DeclId>,
    by_decl: FxHashMap<DeclId, UdirHit>,
    by_entity: FxHashMap<DeclId, UdirHit>,
    arrivals: &'a [UdirArrival],
    parents: Option<FxHashMap<DeclId, UdirFrom>>,
    paths: FxHashMap<DeclId, RefUdirPath>,
}

/// A name lookup found as an injected-class-name ([class.pre]/2,
/// [temp.local]/1; spec/ast.md §18.7.2): `base` is the base class (or base
/// specialization) whose injected-class-name it was, `None` for the
/// class's own.
#[derive(Clone, Copy)]
struct InjectedFind {
    base: Option<DeclId>,
}

/// A path's ordinary effective scope and its lexical entry to the
/// namespace graph. They can differ under [namespace.udir]/2.
struct OrdinaryUdirPath {
    scope: DeclId,
    start: Option<DeclId>,
    dirs: Vec<DeclId>,
}

/// Whether the caller relies on the lookup to replay a semantic read, or
/// only needs to add origin evidence for a lookup that already ran.
#[derive(Clone, Copy)]
enum MemberRouteRead {
    Replay,
    Evidence,
}

/// Where a name is recorded: the range the parser read it at
/// (`written`), the range its entry gets (`range`, mapped into one
/// location space) and whether that is exact (spec/ast.md §18.2.1). A
/// name the parser records only later (a declarator-id, recorded once
/// its declaration is made, after its parameters and body) is measured
/// with [`Sema::measure_written_name`] when the parser finishes it,
/// while its tokens are still the newest the window holds (WP-4973).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeasuredName {
    /// The name's tokens as the parser read them, first to last.
    pub written: Span,
    /// The entry's range.
    pub range: Span,
    /// The range is the name's text; otherwise it is the name's first
    /// token and the entry is [`REF_INEXACT`].
    pub exact: bool,
}

/// How many consumed tokens [`RecentTokens`] keeps: more than the
/// tokens of any operator-function-id and of a usual conversion-type-id
/// (a longer name is not checked).
const RECENT: usize = 32;

/// The last tokens the parser consumed while the written-reference table
/// is on, oldest overwritten first: what [`Sema::push_written_ref`]
/// checks a multi-token name against (spec/ast.md §18.2.1, WP-3866).
#[derive(Clone, Debug)]
pub(crate) struct RecentTokens {
    spans: [Span; RECENT],
    next: usize,
    len: usize,
}

impl Default for RecentTokens {
    fn default() -> Self {
        RecentTokens { spans: [Span::INVALID; RECENT], next: 0, len: 0 }
    }
}

impl RecentTokens {
    fn push(&mut self, span: Span) {
        self.spans[self.next] = span;
        self.next = (self.next + 1) % RECENT;
        self.len = (self.len + 1).min(RECENT);
    }

    /// The `k`th newest token (0 the newest), `k < len`.
    fn back(&self, k: usize) -> Span {
        self.spans[(self.next + RECENT - 1 - k) % RECENT]
    }

    /// The tokens of the name written at `range` as `(last, first)`
    /// indices for [`Self::back`] (`last <= first`), when all of them are
    /// still kept.
    fn name_tokens(&self, range: Span) -> Option<(usize, usize)> {
        let last = (0..self.len).find(|&k| self.back(k).hi == range.hi)?;
        let first = (last..self.len).find(|&k| self.back(k).lo == range.lo)?;
        Some((last, first))
    }
}

/// True if the source text between two consecutive tokens of a name,
/// the end of one at `a` and the start of the next at `b`, is blank
/// (whitespace, comments, line splices) in the location space
/// [`SourceManager::gap_range`] puts both in. False when it puts them in
/// none (an `#include` between them, different macro arguments, out of
/// order), or the text there is not blank (a directive between them,
/// `__VA_OPT__(` and `)` around a token of a macro body).
fn blank_between(sm: &SourceManager, a: Loc, b: Loc) -> bool {
    let Some(gap) = sm.gap_range(a, b) else { return false };
    if gap.lo == gap.hi {
        return true;
    }
    let Some(text) = sm.span_text(Span::new(sm.spelling_loc(gap.lo), sm.spelling_loc(gap.hi)))
    else {
        return false;
    };
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_whitespace() || c == '\\' || c == '\x0b' || kiln_lex::is_unicode_whitespace(c)
        {
            rest = &rest[c.len_utf8()..];
        } else if let Some(r) = rest.strip_prefix("//") {
            rest = r.find('\n').map_or("", |i| &r[i..]);
        } else if let Some(r) = rest.strip_prefix("/*") {
            rest = r.find("*/").map_or("", |i| &r[i + 2..]);
        } else {
            return false;
        }
    }
    true
}

/// What a built name expression resolved to.
#[derive(Clone, Copy)]
pub(crate) enum Target {
    /// The entity, and what lookup found when it differs.
    Decl(DeclId, Option<DeclId>),
    /// An overload set, resolved later.
    Overloaded(ExprId),
    /// A concept-id's concept.
    Concept(DeclId),
    /// A pseudo-destructor's destroyed scalar type (its type-name).
    Type(QualType),
    /// A dependent name (its node).
    Dependent(ExprId),
    /// Nothing (an error).
    Unresolved,
}

impl Sema<'_, '_> {
    /// True when names are recorded (one branch; spec/ast.md §18.1).
    #[inline]
    pub fn records_written_refs(&self) -> bool {
        self.ast.written_refs.is_on()
    }

    /// The explicit instantiation whose declarator-id is at `loc` names
    /// `target` (a function template, or a member of a class template
    /// specialization): the parser records the name with it after the
    /// declaration (stage 3, spec/ast.md §18.4).
    pub(crate) fn note_written_inst_target(&mut self, loc: Loc, target: DeclId) {
        if self.records_written_refs() {
            self.ast.written_refs.set_inst_target(loc, target);
        }
    }

    /// Records the expression or member name the parser read at
    /// `at.written` (measured when it finished the name,
    /// [`Sema::measure_written_name`]), which built `e` (`None`: nothing
    /// was built), with qualifier `q`; `member` when it was written after
    /// `.` or `->`.
    #[allow(
        clippy::too_many_lines,
        reason = "records written name reference and drains stashed attempts"
    )]
    pub fn note_written_name(
        &mut self,
        e: Option<ExprId>,
        at: MeasuredName,
        role: RefRole,
        q: RefQualifier,
        member: bool,
    ) -> Option<WrittenRefId> {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return None;
        }
        let range = at.written;
        let target = e.map_or(Target::Unresolved, |e| self.written_target(e));
        // A variable template-id with dependent arguments (`n::v<T>`):
        // lookup resolved the template name, and a variable template is
        // never overloaded, so the name names it (spec/ast.md §18.5).
        // Remember its underlying dependent AST node so expression
        // substitution recognizes it as resolved-at-definition rather than
        // a missing pattern node (WP-3933).
        let mut resolved_dep_node = None;
        let target = match target {
            Target::Overloaded(x) => match self.written_var_template(x) {
                Some(t) => {
                    resolved_dep_node = Some(x);
                    t
                }
                None => target,
            },
            // The same for a member variable template of the current
            // instantiation named after `this->` (WP-3405).
            Target::Dependent(x) => {
                let probe = WrittenRef {
                    range,
                    entity: None,
                    found: None,
                    enclosing: None,
                    qualifier: q,
                    role,
                    flags: if member { REF_MEMBER } else { 0 },
                    extra_flags: 0,
                    how: RefLookup::None,
                };
                match self.written_member_var_template(&probe, x) {
                    Some(t) => {
                        resolved_dep_node = Some(x);
                        t
                    }
                    None => target,
                }
            }
            t => t,
        };
        self.note_written_name_target(e, target, resolved_dep_node, at, role, q, member)
    }

    /// Records the name at `at`, which built `e` and names `target`
    /// ([`Self::note_written_name`]; the operand of `^^`, whose `e` does
    /// not hold the name expression, says what its lookup found).
    #[allow(clippy::too_many_arguments, reason = "the parts of one written name")]
    fn note_written_name_target(
        &mut self,
        e: Option<ExprId>,
        target: Target,
        resolved_dep_node: Option<ExprId>,
        at: MeasuredName,
        role: RefRole,
        q: RefQualifier,
        member: bool,
    ) -> Option<WrittenRefId> {
        let range = at.written;
        let role = match target {
            Target::Concept(_) => RefRole::Concept,
            Target::Type(_) => RefRole::Type,
            _ => role,
        };
        let peeled_expr = e.map(|x| self.peel_written_expr(x));
        let (q, dtor_shadow, dtor_member) = self.take_pseudo_dtor_lookup(target, peeled_expr, q);
        let (entity, found, flags, pending) = match target {
            // `p->~T()` of a scalar type names the type `T` (a typedef or
            // template parameter), not a destructor (spec/ast.md §18.4).
            Target::Type(t) => match self.written_type_entity(t, 0) {
                Some((d, f)) => {
                    let f = f.or(dtor_shadow).filter(|&f| f != d);
                    (Some(d), f, if dtor_member { REF_MEMBER } else { 0 }, None)
                }
                None => (None, None, REF_DEPENDENT, None),
            },
            Target::Concept(c) => {
                let f = self.written_concept_shadow(q, c).filter(|&s| s != c);
                (Some(c), f, 0, None)
            }
            Target::Decl(d, f) => (Some(d), f.filter(|&f| f != d), 0, None),
            Target::Overloaded(x) => {
                let flags = if self.in_template() { REF_DEPENDENT } else { REF_UNRESOLVED };
                (None, None, flags, Some(x))
            }
            Target::Dependent(_) => (None, None, REF_DEPENDENT, None),
            Target::Unresolved => (None, None, REF_UNRESOLVED, None),
        };
        // A member (or member template) name after `.`/`->` is found by
        // class member lookup (spec/ast.md §18.7.2); a pseudo-destructor's
        // type name is not.
        let flags = if member && matches!(role, RefRole::Member | RefRole::Template) {
            flags | REF_MEMBER
        } else {
            flags
        };
        let id = self.push_written_ref_row(at, entity, found, role, q, flags)?;
        // `p->~V<T>()` in a template, or a pseudo-destructor `x->~I<int>()`:
        // a destructor name written as a template-id is keyed by the
        // destroyed type (spec/ast.md §18.12.10 (b)), as in
        // [`Self::note_written_dtor_type`].
        if let Target::Type(t) = target
            && self.written_as_template_id(t)
        {
            self.note_written_formed(id, Some(t));
        }
        self.finish_written_name_row(id, e, peeled_expr, entity, pending, q, flags);
        self.note_written_name_pattern_node(
            id,
            target,
            flags,
            peeled_expr,
            resolved_dep_node,
            range.lo,
        );
        self.note_template_name_place(id, e, peeled_expr, range.lo);
        if let Some(ex) = e {
            let attempts = self.take_expr_attempts(ex);
            if !attempts.is_empty() {
                self.attach_selection_attempts(
                    crate::performer::Performer::written_expr(id, range.lo),
                    attempts,
                );
            }
        }
        Some(id)
    }

    /// Whether pseudo-destructor `x` keeps the qualifier the definition
    /// found, to be looked up again in the object's class
    /// (`Sema::note_dtor_qualifier`; WP-5792).
    pub(crate) fn dtor_keeps_qualifier(&self, x: ExprId) -> bool {
        self.ast.exprs.get(x).kind() == ExprKind::CXXPseudoDestructorExpr
            && self.ast.templates.expr_nns.contains(x)
            && !self.ast.templates.pseudo_dtor_name.contains(x)
    }

    /// Registers the entry of `F` (type `ty`, written at `at`) of the
    /// pseudo-destructor `x`, `p->S::F::~Q()`, for its per-specialization
    /// rows, if `x` [keeps its qualifier](Self::dtor_keeps_qualifier).
    pub(crate) fn note_written_dtor_first_node(&mut self, x: ExprId, ty: QualType, at: Loc) {
        if self.ast.written_refs.records_pattern_nodes()
            && self.dtor_keeps_qualifier(x)
            && let Some(id) = self.ast.written_refs.last_entry_at(at)
            && self.ast.written_refs.get(id).role == RefRole::Type
        {
            let node = PatternNode::Type(ty.without_quals(), at);
            self.ast.written_refs.note_pattern_node(node, id);
        }
    }

    /// [`Sema::note_written_dtor_first_node`] for `x.S::F<A>::~Q()`, whose
    /// `F<A>` was parsed as the last component of the qualifier (`link`),
    /// where [`crate::templ::subst`] looks for it.
    pub fn note_written_dtor_qualifier_node(&mut self, x: ExprId, link: RefQualifier) {
        if self.ast.written_refs.records_pattern_nodes()
            && self.dtor_keeps_qualifier(x)
            && let QualLink::Entry(id) = link.link()
            && let Some(&nns) = self.ast.templates.expr_nns.get(x)
            && let Nns::Type { ty, .. } = self.ast.types.nns_view(nns)
        {
            let at = self.dtor_first_loc(x, nns);
            let node = PatternNode::Type(ty.without_quals(), at);
            self.ast.written_refs.note_pattern_node(node, id);
        }
    }

    /// Where `F` of the pseudo-destructor `x`, `p->S::F::~Q()` with
    /// qualifier `nns` (`S::F::`), is written; the qualifier's start if
    /// that was not recorded.
    pub(crate) fn dtor_first_loc(&self, x: ExprId, nns: NnsId) -> Loc {
        let loc = self.ast.exprs.get(x).loc();
        self.last_written_before(crate::templ::written::WrittenKey::Nns(nns), loc)
            .unwrap_or_else(|| self.ast.templates.expr_begin.get(x).copied().unwrap_or(loc))
    }

    /// Attaches lookup provenance, using-directive paths, overload walks, and
    /// route sets to newly pushed written-reference entry `id` (WP-4964).
    #[allow(clippy::too_many_arguments, reason = "forwards note_written_name row fields")]
    fn finish_written_name_row(
        &mut self,
        id: WrittenRefId,
        e: Option<ExprId>,
        peeled_expr: Option<ExprId>,
        entity: Option<DeclId>,
        pending: Option<ExprId>,
        q: RefQualifier,
        flags: u8,
    ) {
        let early_ule = if pending.is_none() && entity.is_some() {
            peeled_expr.and_then(|x| self.ovl.template_id_refs.get(&x).copied())
        } else {
            None
        };
        let has_multi_templates =
            early_ule.is_some_and(|u| self.ule_has_multiple_function_templates(u));
        self.note_qualified_expr_routes(id, early_ule.or(e), entity.is_some() || pending.is_some());
        if let Some(x) = pending
            && self.ast.exprs.get(x).kind() == ExprKind::UnresolvedLookupExpr
        {
            self.note_specifier_member_routes(id, q, Some(self.ast.unresolved_name(x)));
        }
        if let Some(ule) = early_ule {
            self.note_overload_walk(id, ule);
        }
        let mut early_cand = None;
        if let Some(ent) = entity {
            let r = *self.ast.written_refs.get(id);
            early_cand = early_ule
                .and_then(|u| self.find_written_name_candidate(u, ent, has_multi_templates));
            let udir = early_cand
                .map(|c| c.udir)
                .or_else(|| {
                    early_ule.and_then(|u| self.qualified_written_udir(&r, u, has_multi_templates))
                })
                .or_else(|| e.and_then(|x| self.take_qualified_written_udir(&r, x)));
            let dep_pseudo_dtor = peeled_expr.is_some_and(|x| {
                self.ast.exprs.get(x).kind() == ExprKind::CXXPseudoDestructorExpr
                    && self.ast.types.is_dependent(self.ety(self.ast.exprs.pseudo_destructor(x).0))
            });
            let prev_member_class = if dep_pseudo_dtor {
                Some(std::mem::replace(&mut self.written_walk_prov.nns_member_class_found, true))
            } else {
                None
            };
            self.fill_written_provenance_with_udir(id, udir);
            if let Some(prev) = prev_member_class {
                self.written_walk_prov.nns_member_class_found = prev;
                self.written_walk_prov.non_plain_walk_entries.insert(id);
            }
            if let Some(x) = peeled_expr {
                self.note_forwarded_member_routes(id, x);
            }
        }
        if let Some(x) = pending {
            self.ast.written_refs.defer(id, x);
            self.note_overload_walk(id, x);
        } else if let Some(x) = e
            && let Some(ent) = entity
        {
            if flags & REF_DEPENDENT == 0 {
                self.maybe_mark_would_be_dependent(id, x);
            }
            if let Some(ule) = early_ule {
                self.written_walk_prov.early_tid_entries.insert(ule, Some(id));
                let r = *self.ast.written_refs.get(id);
                // Inside a template body, an early-resolved overloaded
                // template-id may still retarget to a different template when
                // its target type is dependent; stay fail-closed until a
                // non-dependent use confirms or retargets it at parse time
                // (WP-4964).
                if self.in_template()
                    && has_multi_templates
                    && let Some(name) = self.unqualified_function_name(&r, ent)
                {
                    self.written_walk_prov.unconfirmed_tid_routes.insert(ule, id);
                    let set = self.ast.written_refs.intern_routes(&[name], &[], 0);
                    self.ast.written_refs.set_routes(id, set);
                } else {
                    self.note_function_name_routes(id, ule, early_cand);
                }
            } else {
                self.note_function_name_routes(id, x, None);
            }
        }
    }

    fn note_template_name_place(
        &mut self,
        id: WrittenRefId,
        e: Option<ExprId>,
        peeled_expr: Option<ExprId>,
        head: Loc,
    ) {
        if self.ast.written_refs.subst_keys_on()
            && let Some(ex) = e
        {
            let perf = Some(crate::performer::Performer::written_expr(id, head));
            self.note_expr_row_place(ex, perf);
            if let Some(px) = peeled_expr
                && px != ex
            {
                self.note_expr_row_place(px, perf);
            }
        }
    }

    /// Registers the pattern node a dependent name is rebuilt from, for its
    /// per-specialization entries (stage 4, spec/ast.md §18.9.4).
    fn note_written_name_pattern_node(
        &mut self,
        id: WrittenRefId,
        target: Target,
        flags: u8,
        peeled_expr: Option<ExprId>,
        resolved_dep_node: Option<ExprId>,
        at: Loc,
    ) {
        let (node, dtor_dep_ty) = match target {
            Target::Dependent(x) => (Some(x), None),
            Target::Overloaded(x) if flags & REF_DEPENDENT != 0 => (Some(x), None),
            Target::Type(t) if flags & REF_DEPENDENT != 0 => {
                if peeled_expr.is_some_and(|x| self.ast.templates.pseudo_dtor_name.get(x).is_some())
                {
                    (peeled_expr, None)
                } else {
                    (None, Some(t))
                }
            }
            _ => (None, None),
        };
        if let Some(x) = node {
            self.ast.written_refs.note_pattern_node(PatternNode::Expr(x), id);
            self.note_pattern_found(id, x);
        } else if let Some(x) = resolved_dep_node {
            self.ast.written_refs.note_pattern_node(PatternNode::Expr(x), id);
        } else if let Some(x) = peeled_expr
            && let Target::Type(t) = target
            && self.dtor_keeps_qualifier(x)
        {
            self.ast.written_refs.note_pattern_node(PatternNode::Expr(x), id);
            let t = self.unelaborated(t).without_quals();
            self.ast.written_refs.note_pattern_node(PatternNode::Type(t, at), id);
        } else if let Some(t) = dtor_dep_ty {
            self.note_written_type_pattern_node(id, t, at);
            self.note_written_loc(crate::templ::written::WrittenKey::Type(t.without_quals()), at);
        }
    }

    /// Consumes parse-time lookup provenance for a pseudo-destructor
    /// (`Target::Type`), returning the resolved qualifier, using-shadow, and
    /// whether the type-name was found in an object class (WP-4668).
    fn take_pseudo_dtor_lookup(
        &mut self,
        target: Target,
        peeled_expr: Option<ExprId>,
        q: RefQualifier,
    ) -> (RefQualifier, Option<DeclId>, bool) {
        let dtor_pseudo = if matches!(target, Target::Type(_)) {
            peeled_expr.and_then(|x| self.written_walk_prov.dtor_lookup.remove(&x))
        } else {
            None
        };
        let shadow = dtor_pseudo.and_then(|l| l.shadow);
        match dtor_pseudo.map(|l| l.origin) {
            Some(crate::lookup::DtorLookupOrigin::InPrefix) => {
                (self.prefix_qualifier_of(q), shadow, false)
            }
            Some(crate::lookup::DtorLookupOrigin::InObjectClass) => {
                (RefQualifier::NONE, shadow, true)
            }
            Some(crate::lookup::DtorLookupOrigin::Lexical) => (RefQualifier::NONE, shadow, false),
            _ => (q, shadow, false),
        }
    }

    /// Links the `CXXPseudoDestructorExpr` `e` to the names it was written
    /// with: `qualifier`, the last component before the `::~`, and `name`,
    /// the entry of the type name after the `~` (spec/ast.md §18.11.1,
    /// WP-5579). Nothing for a destructor call (a `MemberExpr` has its own
    /// qualifier).
    pub fn note_written_pseudo_dtor(
        &mut self,
        e: Option<ExprId>,
        qualifier: RefQualifier,
        name: Option<WrittenRefId>,
    ) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let Some(e) = e else { return };
        let x = self.peel_written_expr(e);
        if self.ast.exprs.get(x).kind() == ExprKind::CXXPseudoDestructorExpr {
            self.ast.written_refs.note_pseudo_dtor_link(x, qualifier, name);
        }
    }

    /// Records the written destructor type-name row (`RefRole::Type`, with
    /// `tilde`, a typed companion link to `member_id`, and the same lookup
    /// mark as `member_id`) alongside the tilde `Member` (or `Expr` for
    /// `X::~X()`) row of a class destructor `MemberExpr` (spec/ast.md §18.4,
    /// WP-4668, WP-4721).
    pub fn note_written_dtor_type(
        &mut self,
        e: Option<ExprId>,
        member_id: WrittenRefId,
        at: MeasuredName,
        q: RefQualifier,
        tilde: Loc,
    ) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let Some(e) = e else { return };
        let x = self.peel_written_expr(e);
        let lookup = self.written_walk_prov.dtor_lookup.remove(&x);
        let n = self.ast.exprs.get(x);
        let base_raw = n.a();
        if n.kind() != ExprKind::MemberExpr
            || self.kind_of(self.ast.exprs.decl(x)) != DeclKind::CXXDestructor
        {
            return;
        }
        let Some(destroyed) =
            lookup.map(|l| l.destroyed).or_else(|| self.ast.exprs.dtor_written_type(x))
        else {
            return;
        };
        let dep_object =
            ExprId::try_new(base_raw).is_some_and(|b| self.ast.types.is_dependent(self.ety(b)));
        self.push_written_dtor_type(destroyed, lookup, dep_object, member_id, at, q, tilde);
    }

    /// Records the type-name of a destructor name written at `at`, which
    /// names `destroyed`, beside the destructor's own entry `member_id`
    /// (spec/ast.md §18.11.2). `lookup` says where the type-name was
    /// found, `dep_object` that the object expression is dependent.
    #[allow(clippy::too_many_arguments, reason = "the parts of a destructor name")]
    fn push_written_dtor_type(
        &mut self,
        destroyed: QualType,
        lookup: Option<crate::lookup::DtorTypeLookup>,
        dep_object: bool,
        member_id: WrittenRefId,
        at: MeasuredName,
        q: RefQualifier,
        tilde: Loc,
    ) {
        let (entity, found) = match self.written_type_entity(destroyed, 0) {
            Some((d, f)) => {
                let f = f.or_else(|| lookup.and_then(|l| l.shadow)).filter(|&f| f != d);
                (Some(d), f)
            }
            None => (None, None),
        };
        if entity.is_none() {
            return;
        }
        let origin = lookup.map_or(
            if q == RefQualifier::NONE {
                crate::lookup::DtorLookupOrigin::Lexical
            } else {
                crate::lookup::DtorLookupOrigin::InQual
            },
            |l| l.origin,
        );
        let (type_q, type_flags) = match origin {
            crate::lookup::DtorLookupOrigin::InQual => (q, 0),
            crate::lookup::DtorLookupOrigin::InPrefix => (self.prefix_qualifier_of(q), 0),
            crate::lookup::DtorLookupOrigin::InObjectClass => (RefQualifier::NONE, REF_MEMBER),
            crate::lookup::DtorLookupOrigin::Lexical => (RefQualifier::NONE, 0),
        };
        let dep_member_dtor = dep_object && origin == crate::lookup::DtorLookupOrigin::Lexical;
        let prev_member_class = if dep_member_dtor {
            Some(std::mem::replace(&mut self.written_walk_prov.nns_member_class_found, true))
        } else {
            None
        };
        let pushed = self.push_written_ref_at(at, entity, found, RefRole::Type, type_q, type_flags);
        if let Some(prev) = prev_member_class {
            self.written_walk_prov.nns_member_class_found = prev;
            if let Some(id) = pushed {
                self.written_walk_prov.non_plain_walk_entries.insert(id);
            }
        }
        let Some(type_id) = pushed else {
            return;
        };
        if let QualLink::Entry(prev) = q.link()
            && origin == crate::lookup::DtorLookupOrigin::InPrefix
            && let Some(ns) = self.ast.written_refs.specifier_namespace(prev)
        {
            self.ast.written_refs.set_specifier_namespace(type_id, ns);
        }
        self.ast.written_refs.set_tilde(type_id, tilde);
        self.ast.written_refs.set_dtor_companion(type_id, member_id);
        self.ast.written_refs.copy_mark(member_id, type_id);
        // `~V<int>`: a destructor name written as a template-id is keyed
        // by the destroyed type (spec/ast.md §18.12.10 (b)).
        if self.written_as_template_id(destroyed) {
            self.note_written_formed(type_id, Some(destroyed));
        }
    }

    /// Whether type `t`, as written, is a simple-template-id (through
    /// elaboration).
    fn written_as_template_id(&self, mut t: QualType) -> bool {
        loop {
            match self.ast.types.view(t.ty()) {
                TypeView::Elaborated { named, .. } => t = named,
                TypeView::TemplateSpecialization { .. }
                | TypeView::DependentTemplateSpecialization { .. } => return true,
                _ => return false,
            }
        }
    }

    /// The qualifier immediately before the last component `q` (`N` for
    /// `N::S::`, `::` for `::S::`), preserving its lead token so a name
    /// resolved in the prefix of a destructor's qualifier records its true
    /// lookup scope (WP-4668).
    fn prefix_qualifier_of(&mut self, q: RefQualifier) -> RefQualifier {
        let QualLink::Entry(prev) = q.link() else {
            return RefQualifier::NONE;
        };
        let parent = self.ast.written_refs.get(prev).qualifier;
        match parent.link() {
            QualLink::Global => match self.ast.written_refs.global_colon(prev) {
                Some(colon) => self.ast.written_refs.global_link(colon),
                None => RefQualifier::GLOBAL,
            },
            QualLink::Specifier => match self.ast.written_refs.specifier_lo(prev) {
                Some(spec) => self.ast.written_refs.specifier_link(spec),
                None => RefQualifier::SPECIFIER,
            },
            QualLink::Entry(_) | QualLink::None => parent,
        }
    }

    /// Marks definition-resolved expression entry `id` (built from `e`) with
    /// `REF_WOULD_BE_DEPENDENT` when it names a member of the current
    /// instantiation (`[temp.dep.type]/1`, `[temp.dep.expr]/5`) or an
    /// enclosing template-dependent name inside a member template or generic
    /// lambda (spec/ast.md §18.9.1, WP-3933).
    fn maybe_mark_would_be_dependent(&mut self, id: WrittenRefId, e: ExprId) {
        let r = *self.ast.written_refs.get(id);
        let Some(entity) = r.entity else { return };
        if r.flags & REF_DEPENDENT != 0 {
            return;
        }
        if self.written_expr_would_be_dependent(e, entity, r.found, r.qualifier, r.role) {
            self.ast.written_refs.set_would_be_dependent(id);
        }
    }

    /// Records a lookup resolved while rebuilding an out-of-line member's
    /// leading type. The written spelling and declaration claim stay on
    /// the same entry.
    pub(crate) fn resolve_written_ci_name(
        &mut self,
        id: WrittenRefId,
        node: Option<PatternNode>,
        entity: DeclId,
        found: Option<DeclId>,
        expr: Option<ExprId>,
    ) {
        let refs = &mut self.ast.written_refs;
        let r = *refs.get(id);
        if r.flags & REF_DEPENDENT == 0 {
            return;
        }
        let found = found.filter(|&d| d != entity);
        refs.set_target(id, Some(entity), found, r.flags & !(REF_DEPENDENT | REF_UNRESOLVED));
        if let Some(node) = node {
            refs.forget_pattern_node(node, id);
        }
        if let Some(e) = expr {
            self.maybe_mark_would_be_dependent(id, e);
            self.finish_written_name_lookup(id, e);
            if let Some(class) =
                self.written_expr_qualifier(e).and_then(|q| self.written_nns_class(q))
                && let Some(routes) =
                    self.specifier_member_pattern_routes(&r, class, Some(entity), found)
            {
                self.ast.written_refs.set_routes(id, routes);
            }
        } else {
            self.fill_written_provenance(id);
        }
        self.mark_written_ref_now(id);
    }

    fn written_expr_would_be_dependent(
        &self,
        e: ExprId,
        entity: DeclId,
        found: Option<DeclId>,
        q: RefQualifier,
        role: RefRole,
    ) -> bool {
        if !self.in_template()
            || !self.inst.stack.is_empty()
            || !matches!(role, RefRole::Expr | RefRole::Member | RefRole::Template)
        {
            return false;
        }
        let e = self.peel_written_expr(e);
        let n = *self.ast.exprs.get(e);
        // 1. Member access on an object whose type is the current
        //    instantiation (`this->m`, implicit `m`, `other.m`, `this->bm`,
        //    `this->mw<T>`; [temp.dep.type]/1, [temp.dep.expr]/5).
        match n.kind() {
            ExprKind::MemberExpr => {
                let base = self.peel_member_base(self.ast.exprs.operand(e));
                let bt = self.ety(base);
                let obj = if n.has(ExprFlags::ARROW) {
                    self.pointee_sugared(bt).unwrap_or(bt)
                } else {
                    bt
                };
                if self.is_current_inst_type(obj) {
                    return true;
                }
            }
            ExprKind::CXXDependentScopeMemberExpr => {
                let obj = match <ExprId as kiln_ast::ids::RawId>::from_raw(n.a()) {
                    Some(b) => {
                        let base = self.peel_member_base(b);
                        let bt = self.ety(base);
                        if n.aux() & 1 != 0 { self.pointee_sugared(bt).unwrap_or(bt) } else { bt }
                    }
                    None => match self.this_class() {
                        Some((t, _)) => self.pointee_sugared(t).unwrap_or(t),
                        None => QualType::ERROR,
                    },
                };
                if obj != QualType::ERROR && self.is_current_inst_type(obj) {
                    return true;
                }
            }
            _ => {}
        }
        // 2. Qualified expression whose nested-name-specifier names the
        //    current instantiation (`R::m`, `C<T>::m`, `R::s`, `C<T>::s`,
        //    `&R::m`, `Self::s`; [temp.dep.type]/1).
        let nns =
            self.written_expr_qualifier(e).or_else(|| self.ovl.members.get(&e).and_then(|m| m.nns));
        if nns.is_some_and(|nns| self.is_current_inst_nns(nns)) {
            return true;
        }
        // 3. Unqualified member of the current instantiation or one of its
        //    non-dependent bases (`s`, `E`, `mw<T>`, `g(1)`).
        if q == RefQualifier::NONE && self.is_current_inst_member(entity, found) {
            return true;
        }
        // 4. Inside a nested template (member template of a templated class
        //    or generic lambda inside a template): an outer non-type template
        //    parameter, or a type-/value-dependent local or parameter of an
        //    enclosing dependent function.
        if self.ast.templates.dependent_depth >= 2 {
            if self.kind_of(entity) == DeclKind::NonTypeTemplateParm
                && self
                    .ast
                    .template_parm(entity)
                    .is_some_and(|p| u32::from(p.depth) + 1 < self.ast.templates.dependent_depth)
            {
                return true;
            }
            if matches!(self.kind_of(entity), DeclKind::Var | DeclKind::ParmVar | DeclKind::Binding)
                && (n.is_type_dependent() || n.is_value_dependent())
                && self.is_enclosing_dependent_local(entity)
            {
                return true;
            }
        }
        false
    }

    fn peel_written_expr(&self, mut e: ExprId) -> ExprId {
        let exprs = &self.ast.exprs;
        for _ in 0..16 {
            let n = exprs.get(e);
            match n.kind() {
                ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr | ExprKind::ParenExpr => {
                    e = exprs.operand(e);
                }
                ExprKind::PackIndexingExpr => match ExprId::try_new(n.a()) {
                    Some(p) => e = p,
                    None => return e,
                },
                _ => return e,
            }
        }
        e
    }

    fn peel_member_base(&self, mut e: ExprId) -> ExprId {
        let exprs = &self.ast.exprs;
        for _ in 0..16 {
            match exprs.get(e).kind() {
                ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr | ExprKind::ParenExpr => {
                    e = exprs.operand(e);
                }
                _ => return e,
            }
        }
        e
    }

    fn is_current_inst_type(&self, ty: QualType) -> bool {
        self.ast.types.is_dependent(ty)
            || self
                .ast
                .types
                .as_record(ty)
                .is_some_and(|r| self.ast.decls.get(r).has(DeclFlags::DEPENDENT_CTX))
    }

    fn is_current_inst_nns(&self, mut nns: NnsId) -> bool {
        if self.ast.types.nns_flags(nns).intersects(TypeFlags::DEPENDENT) {
            return true;
        }
        for _ in 0..32 {
            if let Nns::Type { ty, .. } = self.ast.types.nns_view(nns)
                && self.is_current_inst_type(ty)
            {
                return true;
            }
            let Some(p) = self.ast.types.nns_prefix(nns) else { break };
            nns = p;
        }
        false
    }

    fn is_current_inst_member(&self, entity: DeclId, found: Option<DeclId>) -> bool {
        for d in [Some(entity), found].into_iter().flatten() {
            if let Some(cls) = self.decl_class_owner(d)
                && (self.ast.decls.get(cls).has(DeclFlags::DEPENDENT_CTX)
                    || self.class_is_base_of_enclosing_dependent(cls))
            {
                return true;
            }
        }
        false
    }

    pub(crate) fn decl_class_owner(&self, mut d: DeclId) -> Option<DeclId> {
        if matches!(
            self.kind_of(d),
            DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm
                | DeclKind::ParmVar
                | DeclKind::ImplicitParam
                | DeclKind::Binding
                | DeclKind::Label
                | DeclKind::ContractResultName
        ) {
            return None;
        }
        for _ in 0..16 {
            let p = self.ast.semantic_parent(d)?;
            match self.kind_of(p) {
                DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization => return Some(p),
                DeclKind::Enum => d = p,
                _ if self.ast.is_transparent(p) => d = p,
                _ => return None,
            }
        }
        None
    }

    fn class_is_base_of_enclosing_dependent(&self, base_cls: DeclId) -> bool {
        let mut cur = Some(self.ctx);
        for _ in 0..64 {
            let Some(c) = cur else { break };
            if self.kind_of(c) == DeclKind::CXXRecord
                && self.ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX)
                && crate::conv::bases::is_derived_from(self, c, base_cls)
            {
                return true;
            }
            cur = self.ast.decls.get(c).ctx();
        }
        false
    }

    fn enclosing_fn_of(&self, mut d: DeclId) -> Option<DeclId> {
        for _ in 0..64 {
            if self.kind_of(d).is_function() {
                return Some(self.ast.first(d));
            }
            d = self.ast.semantic_parent(d)?;
        }
        None
    }

    fn is_enclosing_dependent_local(&self, entity: DeclId) -> bool {
        let Some(owner) = self.enclosing_fn_of(entity) else { return false };
        let cur = self.enclosing_fn_of(self.ctx);
        cur.is_some_and(|c| c != owner) && self.ast.decls.get(owner).has(DeclFlags::DEPENDENT_CTX)
    }

    /// The variable template the unresolved name `x` names: delegates to
    /// [`Ast::unresolved_var_template_with_shadow`] (spec/ast.md §8.8, §18.5;
    /// WP-4809) so written-refs and AST consumers share one rule.
    pub(crate) fn written_var_template(&self, x: ExprId) -> Option<Target> {
        let (t, found) = self.ast.unresolved_var_template_with_shadow(x)?;
        Some(Target::Decl(t, found))
    }

    /// The member variable template the dependent member access `x`
    /// names (`this->mw<T>`, `this->template mw<T>`, an entry shaped as
    /// `r`): class member lookup in the current instantiation found one
    /// variable template at the definition ([temp.dep.type]/6), which only
    /// its dependent template arguments keep unresolved, and the result
    /// is final: the class searched declares the name itself, which hides
    /// any base's ([class.member.lookup]/2), or has no dependent base
    /// (§18.12.2: else a dependent base could supply the name, the
    /// instantiation looks it up again, and the entry stays dependent with
    /// its found set). A member function template stays an overload set.
    fn written_member_var_template(&self, r: &WrittenRef, x: ExprId) -> Option<Target> {
        if self.ast.exprs.get(x).kind() != ExprKind::CXXDependentScopeMemberExpr {
            return None;
        }
        let (f, class) = self.written_member_found(r, x)?;
        let [d] = f.decls.as_slice() else { return None };
        let t = self.ast.strip_shadow(*d);
        if self.kind_of(t) != DeclKind::VarTemplate
            || !self.member_lookup_final(class, &f.decls, &f.found)
        {
            return None;
        }
        let found = f.found.first().copied().filter(|&s| s != t);
        let found = found.filter(|&s| self.kind_of(s) == DeclKind::UsingShadow);
        Some(Target::Decl(self.ast.first(t), found))
    }

    /// The found set of the dependent entry `id` made from the pattern
    /// node `x` (spec/ast.md §18.12): what the name's lookup at the
    /// definition found. An overload set's list is the node's own (an
    /// `UnresolvedLookupExpr`'s declarations, which instantiation itself
    /// selects from, and their using-shadows and naming class), or the
    /// overloaded member access's set; a dependent member access of the
    /// current instantiation re-runs the class member lookup that
    /// decided it was dependent (the same pure function over the same
    /// scopes, as §18.7.1 re-runs the scope walk). Nothing for a node no
    /// lookup ran for (a dependent qualifier, a member of an unknown
    /// specialization).
    fn note_pattern_found(&mut self, id: WrittenRefId, x: ExprId) {
        let r = *self.ast.written_refs.get(id);
        if r.flags & REF_DEPENDENT == 0 {
            return;
        }
        let n = *self.ast.exprs.get(x);
        if n.kind() == ExprKind::UnresolvedLookupExpr
            && r.role == RefRole::Expr
            && r.held_by_mangled_type().is_none()
        {
            // An unresolved function name can be taken by address. Call
            // formation replaces this baseline if ADL can use arguments.
            self.ast.written_refs.note_adl_reach(id, AdlReach::None);
        }
        // The definition lookup's kind: the entry's syntax.
        let how = WrittenRef { entity: Some(self.ast.tu), ..r }.default_how();
        let (decls, found, naming, mut flags) =
            match n.kind() {
                ExprKind::UnresolvedLookupExpr => {
                    let decls = self.ast.unresolved_decls(x);
                    let extra = self.ovl.ule_found.get(&x);
                    let found: Vec<DeclId> = decls
                        .iter()
                        .enumerate()
                        .map(|(i, &d)| {
                            extra
                                .and_then(|f| f.found.get(i).copied())
                                .filter(|&f| f != d)
                                .or_else(|| self.ast.unresolved_shadow(x, i))
                                .unwrap_or(d)
                        })
                        .collect();
                    let adl = if n.aux() != 0 { FOUND_ADL } else { 0 };
                    (decls, found, extra.and_then(|f| f.naming), adl)
                }
                ExprKind::MemberExpr => {
                    let Some(m) = self.ovl.members.get(&x) else { return };
                    (m.decls.clone(), m.found.clone(), Some(m.naming), 0)
                }
                ExprKind::CXXDependentScopeMemberExpr => {
                    let dep_found = self.ast.dependent_member_found(x);
                    if dep_found.is_empty() {
                        let Some((f, class)) = self.written_member_found(&r, x) else { return };
                        // The instantiation looks the qualifier up again in
                        // the object's class, so it can leave the set.
                        let open = self.written_member_qualifier_open(x);
                        if open && f.decls.is_empty() {
                            return;
                        }
                        let flags = if open { FOUND_DEPENDENT_BASE } else { 0 };
                        (f.decls, f.found, f.naming.or(Some(class)), flags)
                    } else {
                        let decls: Vec<DeclId> =
                            dep_found.iter().map(|&f| self.ast.strip_shadow(f)).collect();
                        let owner =
                            self.ast.templates.dependent_using_owner.get(x).copied().or_else(
                                || dep_found.first().and_then(|&f| self.decl_class_owner(f)),
                            );
                        (decls, dep_found, owner, 0)
                    }
                }
                ExprKind::DependentScopeDeclRefExpr => {
                    let Some((f, class)) = self.written_scope_ref_found(x) else { return };
                    (f.decls, f.found, Some(class), FOUND_DEPENDENT_BASE)
                }
                _ => return,
            };
        if naming.is_some_and(|c| !self.member_lookup_final(c, &decls, &found)) {
            flags |= FOUND_DEPENDENT_BASE;
        }
        let mut elems = Vec::with_capacity(decls.len());
        for (i, &d) in decls.iter().enumerate() {
            let target = self.ast.strip_shadow(d);
            if self.kind_of(target) == DeclKind::UnresolvedUsingValue {
                flags |= FOUND_UNRESOLVED_USING;
            }
            let decl = self.ast.first(target);
            let f = found.get(i).copied().unwrap_or(d);
            elems.push(FoundDecl { decl, found: f });
        }
        let s = self.ast.written_refs.intern_found(&elems, how, flags);
        self.ast.written_refs.set_found(id, s);
    }

    /// True when the class member lookup of a name in `class` that found
    /// `decls` (through `seen`, parallel: a using-shadow or the
    /// declaration itself) is final at the definition: `class` has no dependent base, or
    /// it declares the name itself ([class.member.lookup]/2: the
    /// declaration set of a class that declares the name is the result,
    /// whatever its bases, so a dependent base's member is hidden). A
    /// using-declaration in `class` is a declaration of it, unless it
    /// names a member of a dependent base (`using B<T>::m;`, an
    /// `UnresolvedUsingValue`, which only the instantiation resolves).
    /// Spec/ast.md §18.5, §18.12.2 (WP-3450).
    fn member_lookup_final(&self, class: DeclId, decls: &[DeclId], seen: &[DeclId]) -> bool {
        if !self.has_dependent_bases_in(class, 0) {
            return true;
        }
        let key = self.ast.first(class);
        !decls.is_empty()
            && decls.iter().enumerate().all(|(i, &d)| {
                let seen = seen.get(i).copied().unwrap_or(d);
                self.kind_of(self.ast.strip_shadow(d)) != DeclKind::UnresolvedUsingValue
                    && self.ast.semantic_parent(seen).is_some_and(|p| self.ast.first(p) == key)
            })
    }

    /// Whether the first name of the qualifier of member access `x` is
    /// looked up again in the object's class at instantiation although that
    /// class is known ([`Sema::object_class_qualifier_open`]).
    fn written_member_qualifier_open(&self, x: ExprId) -> bool {
        let n = self.ast.exprs.get(x);
        let Some(b) = <ExprId as kiln_ast::ids::RawId>::from_raw(n.a()) else { return false };
        self.ast
            .templates
            .expr_nns
            .get(x)
            .is_some_and(|&q| self.object_class_qualifier_open(self.ety(b), n.aux() & 1 != 0, q))
    }

    /// What the class member lookup at the definition found for the
    /// dependent member access `x` of entry `r` (spec/ast.md §18.12):
    /// written `this->m`, `o.m` (in the object's class), `C::m` (in the
    /// qualifier's class, a member of `*this`), or `m` with an implicit
    /// `this` (the scope walk, which stopped in the class). `None` when
    /// no lookup ran at the definition: a dependent qualifier or object
    /// type, a dependent conversion-function-id, or a name the current
    /// instantiation does not declare in a class with a dependent base
    /// (a member of an unknown specialization, [temp.dep.type]/6), also a
    /// qualified one if the object's class has the dependent base.
    fn written_member_found(
        &self,
        r: &WrittenRef,
        x: ExprId,
    ) -> Option<(crate::lookup::Found, DeclId)> {
        let name = self.ast.dependent_member_name(x);
        if name == DeclName::EMPTY || self.is_dependent_conversion_name(name) {
            return None;
        }
        let n = self.ast.exprs.get(x);
        let qual = match r.qualifier.link() {
            QualLink::None => None,
            // A `decltype(e)::` or splice qualifier keeps no scope.
            QualLink::Global | QualLink::Specifier => return None,
            QualLink::Entry(q) => {
                let ctx = self.written_qualifier_scope(self.ast.written_refs.get(q).entity?)?;
                (self.kind_of(ctx) == DeclKind::CXXRecord).then_some(ctx)?;
                Some(ctx)
            }
        };
        let (bt, arrow) = match <ExprId as kiln_ast::ids::RawId>::from_raw(n.a()) {
            Some(b) => (self.ety(b), n.aux() & 1 != 0),
            None => (self.this_class()?.0, true),
        };
        let obj = if arrow { self.pointee_sugared(bt)? } else { bt };
        let object = self.ast.types.as_record(obj);
        let class = qual.or(object)?;
        let found = if r.flags & REF_MEMBER == 0 && qual.is_none() {
            // `m` with an implicit `this`: the unqualified scope walk.
            self.lookup_name_dn(name, crate::lookup::LookupKind::Ordinary)
        } else {
            self.current_member_lookup(bt, arrow, qual, name)?
        };
        // Nothing in `C` of `this->C::m` either if only a dependent base of
        // the object's class can make `C` a base (WP-5792).
        if found.decls.is_empty()
            && [Some(class), object.or_else(|| self.friend_current_instantiation(obj))]
                .into_iter()
                .flatten()
                .any(|c| self.has_dependent_bases_in(c, 0))
        {
            return None;
        }
        Some((found, class))
    }

    /// What the class member lookup at the definition found for a deferred
    /// qualified inherited-member `DependentScopeDeclRefExpr` `x` (such as
    /// `Small::arg`, `Small::smf()`, `&Small::field`, `WithBase<T>::template
    /// f<T>()`, `Small::Sub::sub_arg`, or `Small::operator+`; spec/ast.md
    /// §18.12, WP-4801). `None` when `x` names a member of an unknown
    /// specialization (dependent qualifier, unentered dependent member class,
    /// dependent conversion-function-id, or name not found in non-dependent
    /// bases).
    fn written_scope_ref_found(&self, x: ExprId) -> Option<(crate::lookup::Found, DeclId)> {
        let n = self.ast.exprs.get(x);
        let nns = NnsId::try_new(n.a())?;
        let name = self.ast.dependent_scope_ref_name(x);
        if name == DeclName::EMPTY || self.is_dependent_conversion_name(name) {
            return None;
        }
        if !self.nns_traverses_dependent_base_inherited(nns, name) {
            return None;
        }
        let Nns::Type { ty, .. } = self.ast.types.nns_view(nns) else { return None };
        let class = self.nns_current_instantiation(ty).or_else(|| self.ast.types.as_record(ty))?;
        if self.is_unentered_dependent_member_qualifier(class)
            || self.is_unentered_dependent_enum(class)
        {
            return None;
        }
        let found = self.lookup_qualified_dn(class, name, crate::lookup::LookupKind::Ordinary);
        if found.decls.is_empty() || self.finds_member_dependent_using(&found) {
            return None;
        }
        Some((found, class))
    }

    /// Keeps expression `e`'s original lookup for its written row. It
    /// supplies ordinary routes of unqualified functions and directive
    /// paths of qualified names, including the winner of an overload set.
    #[inline]
    pub(crate) fn note_expr_walk_prov(&mut self, e: ExprId, p: Option<WalkProvenance>) {
        if let Some(p) = p
            && !p.in_class
            && p.scope.is_some()
        {
            self.written_walk_prov.exprs.insert(e, p);
        }
    }

    /// Attach original namespace routes before overload resolution or
    /// error recovery can replace the expression. Preserve the walk
    /// when the existing first-directive provenance still needs it.
    fn note_qualified_expr_routes(
        &mut self,
        id: WrittenRefId,
        expr: Option<ExprId>,
        keep_udir: bool,
    ) {
        let r = self.ast.written_refs.get(id);
        let Some(ns) = self.written_namespace_qualifier(id, r) else { return };
        let unresolved = r.entity.is_none();
        if let Some(x) = expr
            && let Some(p) = self.written_walk_prov.exprs.remove(&x)
        {
            self.record_qualified_routes(id, ns, &p);
            if keep_udir {
                self.written_walk_prov.exprs.insert(x, p);
            }
        }
        if unresolved && self.ast.written_refs.route_set_id(id).is_none() {
            self.fill_written_provenance(id);
        }
    }

    /// Records ordinary routes of the lookup for overloaded name `x` at
    /// the point it was written, before target-type selection or template
    /// instantiation can change which declarations and directives are
    /// visible. Dependent patterns also remember their using-directives.
    fn note_overload_walk(&mut self, id: WrittenRefId, x: ExprId) {
        if self.ast.exprs.get(x).kind() != ExprKind::UnresolvedLookupExpr {
            return;
        }
        let r = *self.ast.written_refs.get(id);
        let unqual = r.qualifier.link() == QualLink::None && r.flags & REF_MEMBER == 0;
        let dependent = r.flags & REF_DEPENDENT != 0;
        let record_pattern =
            dependent || (self.in_template() && self.ule_has_multiple_function_templates(x));
        if !unqual && !record_pattern {
            // The selected declaration uses the captured qualified walk.
            // No per-candidate paths are needed at this site.
            return;
        }
        let decls: Vec<DeclId> =
            self.ast.unresolved_found_pairs(x).map(|(decl, found)| found.unwrap_or(decl)).collect();
        if decls.is_empty() {
            return;
        }
        let name = self.ast.unresolved_name(x);
        if name == DeclName::EMPTY {
            return;
        }
        if unqual {
            let Some(p) = self.written_walk_prov.exprs.remove(&x) else {
                return;
            };
            let own_raws: Option<Vec<DeclId>> = (!p.in_block)
                .then(|| p.scope.map(|scope| self.namespace_scope_raws(scope, name)))
                .flatten();
            let mut index = self.index_written_udirs(name, &p);
            let mut seen_keys = FxHashSet::default();
            let mut candidates = Vec::new();
            for d in decls {
                let target = self.ast.strip_shadow(d);
                let key = self.ast.first(target);
                if !seen_keys.insert(key) {
                    continue;
                }
                if record_pattern {
                    self.note_pattern_udir_from_index(id, key, d, &mut index);
                }
                let udir = if dependent {
                    WrittenUdir::default()
                } else {
                    self.written_indexed_udir(key, d, &mut index)
                };
                let mut routes = None;
                let kind = self.kind_of(target);
                if (kind.is_function() || kind == DeclKind::FunctionTemplate)
                    && !self.is_member_or_builtin_fn(target)
                {
                    let (ord_routes, ord_ok) = self.collect_ordinary_routes_with_raws(
                        key,
                        &p,
                        own_raws.as_deref().unwrap_or(&p.block_raws),
                    );
                    if ord_ok && !ord_routes.is_empty() {
                        let rs = self.ast.written_refs.intern_routes(
                            &[name],
                            &ord_routes,
                            ROUTES_COMPLETE,
                        );
                        if record_pattern {
                            self.ast.written_refs.note_pattern_ord_routes(id, key, rs);
                        }
                        if !dependent {
                            routes = Some(rs);
                        }
                    }
                }
                if !dependent {
                    candidates.push(WrittenNameCandidate { decl: key, routes, udir });
                }
            }
            if !candidates.is_empty() {
                self.written_walk_prov.name_candidates.insert(x, candidates);
            }
            if dependent {
                // In a template the name stays `DEPENDENT` until its call's
                // arguments tell whether the call is (§18.2): keep the
                // routes for a non-dependent call (§18.16.7).
                let (routes, ok) = if p.udirs.is_empty() {
                    (Vec::new(), true)
                } else {
                    let found = self.ast.unresolved_decls(x);
                    self.udir_candidate_route_list(&[(&p, &found)])
                };
                self.written_walk_prov.pending_udir_candidates.insert(id, (name, routes, ok));
            } else {
                let found = self.ast.unresolved_decls(x);
                let rs = self.udir_candidate_routes(&[name], &[(&p, &found)]);
                self.ast.written_refs.set_udir_candidates(id, rs);
            }
            return;
        }
        self.note_qualified_pattern_udirs(id, x, name, &r, decls);
    }

    fn note_qualified_pattern_udirs(
        &mut self,
        id: WrittenRefId,
        x: ExprId,
        name: DeclName,
        r: &WrittenRef,
        mut decls: Vec<DeclId>,
    ) {
        if !self.any_using_directive()
            || !decls.iter().any(|&d| self.in_namespace_scope(self.ast.strip_shadow(d)))
        {
            return;
        }
        let p = if let Some(p) = self.written_walk_prov.exprs.remove(&x) {
            p
        } else {
            let Some((found, p)) = self.written_walk(r, name, crate::lookup::LookupKind::Ordinary)
            else {
                return;
            };
            let keys: FxHashSet<DeclId> =
                found.decls.iter().map(|&f| self.ast.first(self.ast.strip_shadow(f))).collect();
            decls.retain(|&d| keys.contains(&self.ast.first(self.ast.strip_shadow(d))));
            p
        };
        let mut index = self.index_written_udirs(name, &p);
        for d in decls {
            let key = self.ast.first(self.ast.strip_shadow(d));
            self.note_pattern_udir_from_index(id, key, d, &mut index);
        }
    }

    /// Records the first type-name `F` of a pseudo-destructor `p->[S::]F::~Q`
    /// (`parse_pseudo_dtor_first`), suppressing plain scope-walk routes when
    /// `dependent_member_object` is true (object-class lookup deferred to
    /// instantiation; WP-5497).
    pub fn note_written_pseudo_dtor_first_type(
        &mut self,
        range: Span,
        ty: Option<QualType>,
        q: RefQualifier,
        lookup: Option<(kiln_source::symbol::Symbol, Option<DeclId>)>,
        dependent_member_object: bool,
    ) -> Option<WrittenRefId> {
        let prev = if dependent_member_object {
            Some(std::mem::replace(&mut self.written_walk_prov.nns_member_class_found, true))
        } else {
            None
        };
        let id = self.note_written_type_found(range, ty, None, RefRole::Type, q, lookup);
        if let Some(prev) = prev {
            self.written_walk_prov.nns_member_class_found = prev;
            if let Some(id) = id {
                self.written_walk_prov.non_plain_walk_entries.insert(id);
            }
        }
        id
    }

    /// Records the nested-name-specifier component written at `range`
    /// that produced `n` (a template-id component names template
    /// `tmpl`), with qualifier `q`; returns the link for the next
    /// component (`q` unchanged when off).
    pub fn note_written_nns(
        &mut self,
        range: Span,
        n: NnsId,
        tmpl: Option<DeclId>,
        q: RefQualifier,
    ) -> RefQualifier {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return q;
        }
        let nns_shadow = self.written_walk_prov.nns_found_shadow.take();
        let component = self.ast.types.nns_view(n);
        // Compute template-id shadow before taking `self.templ.member_scope`,
        // because `written_nns_shadow` inspects `member_qualifier_class()` (WP-5523).
        let tmpl_shadow = match component {
            Nns::Type { .. } => {
                tmpl.and_then(|t| self.written_nns_shadow(q, t).filter(|&s| s != t))
            }
            _ => None,
        };
        let dep_member_scope = if q.link() == QualLink::None {
            let dependent = std::mem::take(&mut self.written_walk_prov.member_scope_dependent);
            let scope = if dependent { None } else { self.templ.member_scope.take() };
            self.def_only_site(dependent, scope)
        } else {
            None
        };
        // `t.::N::m()`: nothing is looked up in the object's class, but
        // without the `::` it would be (spec/ast.md §18.16.10, WP-5770).
        let rooted_member = self.written_walk_prov.nns_rooted_member.take().or_else(|| {
            let dependent = self.written_walk_prov.member_scope_dependent;
            self.def_only_site(dependent, self.templ.member_scope)
        });
        let rooted_member = rooted_member.filter(|_| q.link() == QualLink::Global);
        let nns_dep_member =
            self.written_walk_prov.nns_dep_member_first.take().or(dep_member_scope);
        let nns_member_class = std::mem::take(&mut self.written_walk_prov.nns_member_class_found)
            || nns_dep_member.is_some();
        let (entity, found, flags) = match component {
            Nns::Namespace { ns, .. } => (Some(ns), None, 0),
            Nns::NamespaceAlias { alias, .. } => (Some(alias), None, 0),
            Nns::Type { ty, .. } => match tmpl {
                Some(t) => (Some(t), tmpl_shadow, 0),
                None => match self.written_type_entity(ty, 0) {
                    Some((d, f)) => {
                        let shadow = f.or(nns_shadow).filter(|&s| {
                            s != d && self.ast.first(self.ast.strip_shadow(s)) == self.ast.first(d)
                        });
                        (Some(d), shadow, 0)
                    }
                    None if !self.ast.types.is_error(ty) && self.ast.types.is_dependent(ty) => {
                        (None, None, REF_DEPENDENT)
                    }
                    None => (None, None, REF_UNRESOLVED),
                },
            },
            Nns::Identifier { .. } | Nns::Splice(_) => (None, None, REF_DEPENDENT),
            Nns::Global => (None, None, REF_UNRESOLVED),
        };
        let prev_member_class =
            std::mem::replace(&mut self.written_walk_prov.nns_member_class_found, nns_member_class);
        self.written_walk_prov.nns_dep_member_first = nns_dep_member;
        let id = self.push_written_ref(range, entity, found, RefRole::Nns, q, flags);
        self.written_walk_prov.nns_dep_member_first = None;
        self.written_walk_prov.nns_member_class_found = prev_member_class;
        let Some(id) = id else {
            return q;
        };
        if nns_member_class {
            self.written_walk_prov.non_plain_walk_entries.insert(id);
        }
        if let Some(first) = nns_dep_member {
            self.written_walk_prov.dep_member_nns_entries.insert(id, first.object);
            let form = self.written_walk_prov.member_first_form;
            let site = ObjectSite::new(first.object, first.replaceable, form);
            self.ast.written_refs.note_object_site(id, site);
        } else if let Some(first) = rooted_member {
            let site = ObjectSite::new(first.object, first.replaceable, ObjectSiteForm::Rooted);
            self.ast.written_refs.note_object_site(id, site);
        }
        let link = RefQualifier::entry(id);
        let dependent_type = match component {
            Nns::Type { ty, .. } => self.ast.types.is_dependent(ty),
            Nns::Identifier { .. } => self.ast.written_refs.is_dependent_type_qualifier(q),
            _ => false,
        };
        if dependent_type {
            self.ast.written_refs.note_dependent_type_qualifier(link);
        }
        link
    }

    /// Records what the template-id of row `id` formed: `ty`, the type the
    /// recording site holds (`None` when forming it failed), classified
    /// without forming, completing or instantiating anything (spec/ast.md
    /// §18.12.10 (b), WP-5450). The caller knows the row's name was
    /// written as a simple-template-id; only a row naming a class template,
    /// an alias template, a builtin type template or a template template
    /// parameter (or naming nothing, dependent or unresolved) is recorded.
    pub fn note_written_formed(&mut self, id: WrittenRefId, ty: Option<QualType>) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let r = *self.ast.written_refs.get(id);
        let in_scope = match r.entity {
            Some(d) => matches!(
                self.kind_of(d),
                DeclKind::ClassTemplate
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::BuiltinTemplate
                    | DeclKind::TemplateTemplateParm
            ),
            None => r.flags & (REF_DEPENDENT | REF_UNRESOLVED) != 0,
        };
        if !in_scope {
            return;
        }
        let types = &self.ast.types;
        let formed = match ty {
            Some(t) if types.is_error(t) => FormedType::Failed,
            Some(t) if types.is_dependent(t) => FormedType::Dependent,
            Some(t) => match types.as_record(t).or_else(|| types.as_enum(t)) {
                Some(d) => FormedType::Class(d),
                None => FormedType::NoClass,
            },
            None if r.flags & REF_DEPENDENT != 0 => FormedType::Dependent,
            None => FormedType::Failed,
        };
        self.ast.written_refs.note_formed(id, formed);
    }

    /// [`Self::note_written_formed`] for the template-id component `n` of
    /// a nested-name-specifier recorded as `link`.
    pub fn note_written_formed_nns(&mut self, link: RefQualifier, n: Option<NnsId>) {
        if !self.records_written_refs() {
            return;
        }
        let QualLink::Entry(id) = link.link() else { return };
        let ty = n.and_then(|n| match self.ast.types.nns_view(n) {
            Nns::Type { ty, .. } => Some(ty),
            _ => None,
        });
        self.note_written_formed(id, ty);
    }

    /// Records type evidence for a qualifier whose specifier has no name
    /// row, such as `decltype(e)::` or a splice. A dependent splice of
    /// a direct type reflection preserves its operand category.
    pub fn note_written_specifier_qualifier(&mut self, link: RefQualifier, n: NnsId) {
        if !self.records_written_refs() {
            return;
        }
        let dependent_type = match self.ast.types.nns_view(n) {
            Nns::Type { ty, .. } => self.ast.types.is_dependent(ty),
            Nns::Splice(e) => {
                let e = self.ignore_parens(e);
                self.ast.exprs.get(e).kind() == ExprKind::CXXReflectExpr
                    && matches!(self.ast.reflect_operand(e), kiln_ast::reflect::Reflectee::Type(_))
            }
            _ => false,
        };
        if dependent_type {
            self.ast.written_refs.note_dependent_type_qualifier(link);
        }
    }

    /// Records the type or template name written at `range` (stage 2,
    /// spec/ast.md §18.4) with qualifier `q`: `ty` is the type the
    /// specifier built (its sugar gives the entity: a typedef, the
    /// using-shadow it was found through, the class, the template of a
    /// specialization), `tmpl` the template a template name denotes when
    /// the caller knows it. No entity: dependent when `ty` is, else
    /// unresolved.
    pub fn note_written_type(
        &mut self,
        range: Span,
        ty: Option<QualType>,
        tmpl: Option<DeclId>,
        role: RefRole,
        q: RefQualifier,
    ) -> Option<WrittenRefId> {
        self.note_written_type_found(range, ty, tmpl, role, q, None)
    }

    /// [`Sema::note_written_type`] for a name spelled `name` (`lookup`:
    /// the name and its qualifier's scope), whose `found` is the
    /// using-shadow lookup finds for it ([`Sema::written_template_shadow`]).
    pub fn note_written_type_found(
        &mut self,
        range: Span,
        ty: Option<QualType>,
        tmpl: Option<DeclId>,
        role: RefRole,
        q: RefQualifier,
        lookup: Option<(kiln_source::symbol::Symbol, Option<DeclId>)>,
    ) -> Option<WrittenRefId> {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return None;
        }
        let target = match tmpl {
            Some(t) => Some((t, None)),
            None => ty.and_then(|t| self.written_type_entity(t, 0)),
        };
        let target = match (target, lookup) {
            (Some((d, None)), Some((name, qual))) => {
                let kind = Self::written_lookup_kind(role, Some(self.kind_of(d)));
                Some((d, self.written_shadow_for(name, qual, d, kind)))
            }
            (t, _) => t,
        };
        let (entity, found, flags) = match target {
            Some((d, f)) => (Some(d), f.filter(|&f| f != d), 0),
            None if ty
                .is_some_and(|t| !self.ast.types.is_error(t) && self.ast.types.is_dependent(t)) =>
            {
                (None, None, REF_DEPENDENT)
            }
            None => (None, None, REF_UNRESOLVED),
        };
        let is_elab_tag = role == RefRole::Type
            && ty.is_some_and(|t| {
                matches!(
                    self.ast.types.view(t.ty()),
                    TypeView::Elaborated {
                        keyword: kiln_ast::types::TagKeyword::Struct
                            | kiln_ast::types::TagKeyword::Class
                            | kiln_ast::types::TagKeyword::Union
                            | kiln_ast::types::TagKeyword::Enum,
                        ..
                    }
                )
            });
        let prev_elab =
            std::mem::replace(&mut self.written_walk_prov.in_elaborated_tag_ref, is_elab_tag);
        let id = self.push_written_ref(range, entity, found, role, q, flags);
        self.written_walk_prov.in_elaborated_tag_ref = prev_elab;
        let id = id?;
        if flags == REF_UNRESOLVED
            && let Some((name, Some(_))) = lookup
        {
            self.note_empty_qualified_type_routes(id, DeclName::ident(name));
        }
        // A dependent typename-specifier or template-id is rebuilt from
        // its interned type, found again by where its name is written
        // (stage 4, spec/ast.md §18.9.4).
        if flags == REF_DEPENDENT
            && let Some(t) = ty
        {
            self.note_written_type_pattern_node(id, t, range.lo);
        }
        // A tag found through a using-directive or written with a namespace
        // qualifier has routes (spec/ast.md §18.16.1). The first keeps its
        // directive beside them: without routes it is a fault, not listed.
        let refs = &mut self.ast.written_refs;
        if is_elab_tag && refs.route_set_id(id).is_none() && refs.using_directive(id).is_none() {
            refs.note_elaborated_tag(id);
        }
        Some(id)
    }

    /// Registers `ty` as the pattern node of dependent type entry `id`
    /// written at `at` (stage 4, spec/ast.md §18.9.4).
    fn note_written_type_pattern_node(&mut self, id: WrittenRefId, ty: QualType, at: Loc) {
        let mut t = ty.without_quals();
        // A name a dependent `using typename T::x;` declared (an
        // `UnresolvedUsing` type, elaborated with or without a keyword
        // or qualifier, e.g. `Ty` or `typename DT::Ty`) has no §5.8
        // location of its own (no diagnostic needs it): the substituter
        // finds its occurrence by this one (WP-3731).
        let mut inner = t;
        while let TypeView::Elaborated { named, .. } = self.ast.types.view(inner.ty()) {
            inner = named.without_quals();
        }
        if matches!(self.ast.types.view(inner.ty()), TypeView::UnresolvedUsing(_)) {
            t = inner;
            self.note_written_loc(crate::templ::written::WrittenKey::Type(t), at);
        }
        self.ast.written_refs.note_pattern_node(PatternNode::Type(t, at), id);
    }

    /// A type-name whose lookup itself found nothing has an empty route
    /// set. An error after finding a candidate needs the original lookup
    /// result to say any more.
    fn note_empty_qualified_type_routes(&mut self, id: WrittenRefId, name: DeclName) {
        let Some(ns) = self.written_namespace_qualifier(id, self.ast.written_refs.get(id)) else {
            return;
        };
        if self.ast.written_refs.routes_complete(id) {
            return;
        }
        self.lmarks.suspend(true);
        let (found, p) =
            self.lookup_qualified_walk(ns, name, crate::lookup::LookupKind::Ordinary, true);
        self.lmarks.suspend(false);
        if found.is_empty() {
            self.record_qualified_routes(id, ns, &p);
        }
    }

    /// The mem-initializer-id recorded as `w` resolved as `id`
    /// (spec/ast.md §18.4): patches its entity to the non-static data
    /// member, or the class named (a base, or the constructor's own
    /// class for a delegating constructor).
    pub fn resolve_written_mem_init(&mut self, w: WrittenRefId, id: &crate::class::MemInitId) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let (entity, found, flags) = match *id {
            crate::class::MemInitId::Type(ty) => match self.written_type_entity(ty, 0) {
                Some((d, f)) => (Some(d), f.filter(|&f| f != d), 0),
                None if !self.ast.types.is_error(ty) && self.ast.types.is_dependent(ty) => {
                    (None, None, REF_DEPENDENT)
                }
                None => (None, None, REF_UNRESOLVED),
            },
            crate::class::MemInitId::Ident(name) => {
                // Looked up from the constructor's scope: its class's
                // members first ([class.base.init]/2).
                let f = self.lookup_name(name, crate::lookup::LookupKind::Ordinary);
                match f.decls.first().copied().zip(f.found.first().copied()) {
                    Some((d, f)) => {
                        // A class (a base's injected-class-name) names
                        // the class.
                        let d = if crate::lookup::is_tag_kind(self.kind_of(d)) {
                            self.written_type_entity(self.tag_type(d), 0).map_or(d, |x| x.0)
                        } else {
                            d
                        };
                        let shadow = self.kind_of(f) == DeclKind::UsingShadow;
                        (Some(d), Some(f).filter(|&f| f != d && shadow), 0)
                    }
                    None if self.in_template() => (None, None, REF_DEPENDENT),
                    None => (None, None, REF_UNRESOLVED),
                }
            }
        };
        self.ast.written_refs.set_target(w, entity, found, flags);
        if flags == REF_DEPENDENT
            && let crate::class::MemInitId::Type(ty) = *id
        {
            let at = self.ast.written_refs.get(w).range.lo;
            self.note_written_type_pattern_node(w, ty, at);
        }
        if flags & REF_DEPENDENT == 0
            && self.in_template()
            && let Some(d) = entity
            && matches!(self.kind_of(d), DeclKind::Field | DeclKind::IndirectField)
            && self.is_current_inst_member(d, found)
        {
            self.ast.written_refs.set_would_be_dependent(w);
        }
        self.fill_written_provenance(w);
    }

    /// The declaration lookup found for the type or template name `name`
    /// (unqualified, or in the scope `qual`) when it is a using-shadow of
    /// `entity` (`using std::vector; vector<int>`): the `found` of a
    /// name whose type keeps no shadow.
    pub fn written_template_shadow(
        &self,
        name: kiln_source::symbol::Symbol,
        qual: Option<DeclId>,
        entity: DeclId,
    ) -> Option<DeclId> {
        self.written_shadow_for(name, qual, entity, crate::lookup::LookupKind::Ordinary)
    }

    fn written_shadow_for(
        &self,
        name: kiln_source::symbol::Symbol,
        qual: Option<DeclId>,
        entity: DeclId,
        kind: crate::lookup::LookupKind,
    ) -> Option<DeclId> {
        self.suspend_attempt_lookup_count(true);
        let f = match qual {
            Some(q) => self.lookup_qualified(q, name, kind),
            None => self.lookup_name(name, kind),
        };
        self.suspend_attempt_lookup_count(false);
        f.decls
            .iter()
            .zip(&f.found)
            .find(|&(&d, &s)| {
                d != s
                    && self.kind_of(s) == DeclKind::UsingShadow
                    && self.ast.first(d) == self.ast.first(entity)
            })
            .map(|(_, &s)| s)
    }

    /// Recovers the `UsingShadow` for a concept name written after qualifier
    /// `q` (WP-5497), without adding extra lookup-time marks.
    fn written_concept_shadow(&mut self, q: RefQualifier, entity: DeclId) -> Option<DeclId> {
        let name = self.ast.decls.get(entity).name().as_ident()?;
        let kind = crate::lookup::LookupKind::Ordinary;
        self.lmarks.suspend(true);
        let shadow = match q.link() {
            QualLink::None => self.written_shadow_for(name, None, entity, kind),
            QualLink::Global => self.written_shadow_for(name, Some(self.ast.tu), entity, kind),
            QualLink::Entry(e) => self
                .ast
                .written_refs
                .get(e)
                .entity
                .and_then(|d| self.written_qualifier_scope(d))
                .and_then(|scope| self.written_shadow_for(name, Some(scope), entity, kind)),
            QualLink::Specifier => None,
        };
        self.lmarks.suspend(false);
        shadow
    }

    /// Recovers the `UsingShadow` for a template-id or scanned NNS component
    /// naming `entity` after qualifier `q` (WP-5497), without adding extra
    /// lookup-time marks.
    fn written_nns_shadow(&mut self, q: RefQualifier, entity: DeclId) -> Option<DeclId> {
        let name = self.ast.decls.get(entity).name().as_ident()?;
        let kind = crate::lookup::LookupKind::Nested;
        self.lmarks.suspend(true);
        let shadow = match q.link() {
            QualLink::None => {
                if let Some(c) = self.member_qualifier_class()
                    && let Some(s) = self.written_shadow_for(name, Some(c), entity, kind)
                {
                    Some(s)
                } else {
                    self.written_shadow_for(name, None, entity, kind)
                }
            }
            QualLink::Global => self.written_shadow_for(name, Some(self.ast.tu), entity, kind),
            QualLink::Entry(e) => self
                .ast
                .written_refs
                .get(e)
                .entity
                .and_then(|d| self.written_qualifier_scope(d))
                .and_then(|scope| self.written_shadow_for(name, Some(scope), entity, kind)),
            QualLink::Specifier => None,
        };
        self.lmarks.suspend(false);
        shadow
    }

    /// Records the nested-name-specifier component written at `range`
    /// that names `d` (a namespace or type the lookahead classified; no
    /// `NnsId` was built for it), after qualifier `q`; returns the link
    /// for the next component.
    pub fn note_written_nns_decl(
        &mut self,
        range: Span,
        d: Option<DeclId>,
        q: RefQualifier,
    ) -> RefQualifier {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return q;
        }
        let is_ns = d.is_some_and(|d| {
            matches!(self.kind_of(d), DeclKind::Namespace | DeclKind::NamespaceAlias)
        });
        if q.link() == QualLink::None
            && is_ns
            && let Some(d) = d
            && let Some(name) = self.ast.decls.get(d).name().as_ident()
        {
            // The scanned qualifier first classifies with ordinary lookup.
            // A value or function template makes it retry with the nested-name filter.
            let kind = match self.classify_name(name, None) {
                crate::NameClass::Value(_) | crate::NameClass::FunctionTemplate(_) => {
                    crate::lookup::LookupKind::Nested
                }
                _ => crate::lookup::LookupKind::Ordinary,
            };
            self.remember_written_namespace_walk(name, kind, range.lo, None);
        }
        let found = if !is_ns && let Some(d) = d {
            self.written_nns_shadow(q, d).filter(|&s| s != d)
        } else {
            None
        };
        let flags = if d.is_some() { 0 } else { REF_UNRESOLVED };
        match self.push_written_ref(range, d, found, RefRole::Nns, q, flags) {
            Some(id) => RefQualifier::entry(id),
            None => q,
        }
    }

    /// Records the template template argument written at `range` that
    /// parsed as `arg` (spec/ast.md §18.4): a template name (`X<vector>`),
    /// or a dependent member named without `template`, an expression.
    /// `lookup` is the name and its qualifier's scope, for `found`.
    pub fn note_written_template_arg(
        &mut self,
        range: Span,
        arg: kiln_ast::types::TemplateArg,
        q: RefQualifier,
        lookup: (kiln_source::symbol::Symbol, Option<DeclId>),
    ) -> Option<WrittenRefId> {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return None;
        }
        let (entity, role) = match arg.view() {
            ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } => {
                (self.written_template_decl(tn).map(|x| x.0), RefRole::Template)
            }
            ArgView::Expr { .. } => (None, RefRole::Expr),
            _ => return None,
        };
        let (found, flags) = match entity {
            Some(d) => (self.written_template_shadow(lookup.0, lookup.1, d), 0),
            None => (None, REF_DEPENDENT),
        };
        let id = self.push_written_ref(range, entity, found, role, q, flags)?;
        // A dependent `nns::template name` is resolved by the
        // instantiation, found again by where its name is written (stage
        // 4, spec/ast.md §18.9.4).
        if let ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } = arg.view()
            && flags == REF_DEPENDENT
            && matches!(
                self.ast.types.template_name_view(tn),
                TemplateName::DependentIdentifier { .. }
            )
        {
            self.note_written_loc(crate::templ::written::WrittenKey::Template(tn), range.lo);
            self.ast.written_refs.note_pattern_node(PatternNode::Template(tn, range.lo), id);
        }
        Some(id)
    }

    /// Records the pack named by `sizeof...(name)` at `range` (role
    /// `expr`, spec/ast.md §18.4): the pack lookup finds
    /// (`act_on_sizeof_pack_name`'s), `UNRESOLVED` when none.
    pub fn note_written_pack_name(&mut self, range: Span, name: kiln_source::symbol::Symbol) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let found = self.lookup_name(name, crate::lookup::LookupKind::Ordinary);
        let pack = found.decls.first().copied().filter(|&d| self.is_pack_decl(d));
        self.note_written_decl_name(range, pack, RefRole::Expr, RefQualifier::NONE, false);
    }

    /// Records a declarative name (stage 3, spec/ast.md §18.4) written at
    /// `range` with qualifier `q`, naming `entity`: `None` is a dependent
    /// name when `dependent`, else an unresolved one; an entity with
    /// `dependent` is a candidate decided per specialization (a friend's
    /// row entity, spec/ast.md §23.3).
    pub fn note_written_decl_name(
        &mut self,
        range: Span,
        entity: Option<DeclId>,
        role: RefRole,
        q: RefQualifier,
        dependent: bool,
    ) -> Option<WrittenRefId> {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return None;
        }
        let at = self.measure_written_name(range);
        self.note_written_decl_name_at(at, entity, role, q, dependent)
    }

    /// [`note_written_decl_name`](Self::note_written_decl_name) for a
    /// name measured when the parser finished it
    /// ([`Sema::measure_written_name`], WP-4973).
    pub fn note_written_decl_name_at(
        &mut self,
        at: MeasuredName,
        entity: Option<DeclId>,
        role: RefRole,
        q: RefQualifier,
        dependent: bool,
    ) -> Option<WrittenRefId> {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return None;
        }
        let flags = match entity {
            _ if dependent => REF_DEPENDENT,
            Some(_) => 0,
            None => REF_UNRESOLVED,
        };
        let found = if role == RefRole::Concept {
            entity.and_then(|c| self.written_concept_shadow(q, c).filter(|&s| s != c))
        } else {
            None
        };
        self.push_written_ref_at(at, entity, found, role, q, flags)
    }

    /// The dependent entry `id` names the dependent type `t` written at
    /// `loc` (`friend class T::X;`): `t`'s pattern node, for the rows of
    /// the specializations that substitute it (spec/ast.md §18.9.4).
    pub fn note_written_type_node(&mut self, id: WrittenRefId, t: QualType, loc: Loc) {
        if self.records_written_refs()
            && self.inst.stack.is_empty()
            && !self.ast.types.is_error(t)
            && self.ast.types.is_dependent(t)
        {
            self.ast.written_refs.note_pattern_node(PatternNode::Type(t.without_quals(), loc), id);
        }
    }

    /// The template-id declarator-id entry `id` (an explicit
    /// specialization's, an explicit instantiation's or a friend
    /// function template specialization's) names `t`, the template its
    /// declaration matched: lookup of the name may have found several,
    /// and the parser recorded the first (spec/ast.md §18.4).
    pub fn note_written_spec_template(&mut self, id: WrittenRefId, t: DeclId) {
        if !self.records_written_refs() {
            return;
        }
        let t = self.ast.first(t);
        let r = *self.ast.written_refs.get(id);
        if r.entity == Some(t) {
            return;
        }
        let flags = r.flags & !(REF_DEPENDENT | REF_UNRESOLVED);
        self.ast.written_refs.set_target(id, Some(t), None, flags);
        self.fill_written_provenance(id);
    }

    /// How the declarator-id of a friend that names a function template
    /// specialization by deduction (`friend int N::f(S &);`) is recorded:
    /// its role, and whether each specialization of a class template
    /// that a dependent one belongs to has a row of its own (spec/ast.md
    /// §18.9.4). This function alone decides both; for the rows of a
    /// friend with a template argument list (§18.4) it would return
    /// `(RefRole::Elaborated, true)`.
    pub fn deduced_friend_rows() -> (RefRole, bool) {
        (RefRole::SpecTarget, false)
    }

    /// The dependent friend function `fd` of a class template pattern,
    /// whose entry is `id`: its pattern node, for the rows of the
    /// specializations that match a function template specialization
    /// ([`Self::note_written_spec_deduced_friend`]).
    pub fn note_written_deduced_friend(&mut self, id: WrittenRefId, fd: DeclId) {
        let function = match self.ast.decls.friend_target(fd) {
            FriendTarget::Decl(f) => self.kind_of(f).is_function(),
            FriendTarget::Type { ty, .. } => self.ast.types.is_function(ty),
        };
        if function
            && Self::deduced_friend_rows().1
            && self.records_written_refs()
            && self.inst.stack.is_empty()
        {
            self.ast.written_refs.note_pattern_node(PatternNode::Decl(fd), id);
        }
    }

    /// What the qualified friend `fd` written with declarator `d` names
    /// when sema kept it with its type only (`FriendTarget::Type`): its
    /// row's entity and `DEPENDENT` flag (spec/ast.md §23.3, one source
    /// of truth); without a row, for a [temp.friend]/5 friend
    /// (`template<class T> friend void A<T>::f();`) the member of the
    /// class template pattern its qualifier names
    /// ([`Sema::member_friend_pattern_member`]), else nothing; and
    /// whether the name is dependent (spec/ast.md §18.4).
    pub fn written_friend_type_target(
        &mut self,
        fd: DeclId,
        d: &crate::declspec::Declarator,
    ) -> (Option<DeclId>, bool) {
        if !self.records_written_refs() {
            return (None, false);
        }
        if let Some(r) = self.ast.decls.friend_form_row(fd) {
            let dep = r.flags.contains(kiln_ast::friend_form::FriendFormFlags::DEPENDENT);
            return (r.entity, dep);
        }
        let e = self.member_friend_pattern_member(fd);
        let dep = e.is_none()
            && (d
                .qualifier_nns
                .is_some_and(|n| self.ast.types.nns_flags(n).intersects(TypeFlags::DEPENDENT))
                || d.qualifier.is_some_and(|q| self.is_dependent_ctx(q)));
        (e, dep)
    }

    /// The friend function template specialization `fd` of a template
    /// pattern (`friend void f<>(T);`, [temp.friend]/1.3) depends on the
    /// pattern's parameters: which of the function `templates` lookup of
    /// its name found (in `qualifier` when qualified) it befriends a
    /// specialization of is decided per specialization of the class
    /// (`templ/subst/decls.rs` `friend_decl`). Its entry `id` becomes
    /// `DEPENDENT` with those templates as its found set (closed: no
    /// argument-dependent lookup, [temp.friend]/1; clang's
    /// `DependentFunctionTemplateSpecializationInfo`), and `fd` its
    /// pattern node, for the instantiations' rows (spec/ast.md §18.4,
    /// §18.9.4, §18.12).
    pub(crate) fn note_written_friend_spec(
        &mut self,
        id: WrittenRefId,
        fd: DeclId,
        templates: &[DeclId],
        found: &crate::lookup::Found,
        qualifier: Option<DeclId>,
    ) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        // The row's candidate (the one template found), spec/ast.md §23.3.
        let entity = self.ast.decls.friend_form_row(fd).and_then(|r| r.entity);
        let refs = &mut self.ast.written_refs;
        refs.set_target(id, entity, None, REF_DEPENDENT);
        refs.set_how(id, RefLookup::None);
        refs.set_using_directive(id, None);
        let how = if qualifier.is_some() { RefLookup::Qualified } else { RefLookup::Unqualified };
        let elems: Vec<FoundDecl> = templates
            .iter()
            .map(|&t| {
                let decl = self.ast.first(t);
                let visible = found
                    .decls
                    .iter()
                    .zip(&found.found)
                    .find_map(|(&d, &raw)| (self.ast.first(d) == decl).then_some(raw))
                    .unwrap_or(t);
                FoundDecl { decl, found: visible }
            })
            .collect();
        let refs = &mut self.ast.written_refs;
        let set = refs.intern_found(&elems, how, 0);
        refs.set_found(id, set);
        refs.note_pattern_node(PatternNode::Decl(fd), id);
    }

    /// Records the name of the using-declarator the parser read at
    /// `at.written` (measured before the attributes after it,
    /// [`Sema::measure_written_name`]) that declared `d` (spec/ast.md
    /// §18.4): one entry whose entity is the first
    /// declaration it introduced (an inherited constructor for `using
    /// B::B;`), or, when it introduced none (all were introduced before),
    /// the first that qualified lookup of `name` in `qual` finds; a
    /// dependent using-declarator has none. `found` stays empty: the
    /// using-declaration is the declaration.
    pub fn note_written_using_declarator(
        &mut self,
        at: MeasuredName,
        d: Option<DeclId>,
        qual: Option<DeclId>,
        name: DeclName,
        q: RefQualifier,
    ) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let (entity, dependent) = match d.map(|d| (d, self.kind_of(d))) {
            Some((_, DeclKind::UnresolvedUsingValue | DeclKind::UnresolvedUsingTypename)) => {
                (None, true)
            }
            Some((d, _)) => {
                let first = self.ast.using_shadows(d).next().map(|s| self.ast.strip_shadow(s));
                let e = first.or_else(|| {
                    let f = self.lookup_using_target(qual?, name);
                    f.decls.first().map(|&x| self.ast.strip_shadow(x))
                });
                (e, false)
            }
            None => (None, qual.is_some_and(|c| self.is_dependent_ctx(c))),
        };
        let id = self.note_written_decl_name_at(at, entity, RefRole::UsingDecl, q, dependent);
        // The class template's instantiation redoes the declarator
        // (stage 4, spec/ast.md §18.9.4).
        if let (true, Some(id), Some(d)) = (dependent, id, d) {
            self.ast.written_refs.note_pattern_node(PatternNode::Decl(d), id);
        }
    }

    /// Records the field designator `.name` whose name is at `range`
    /// (spec/ast.md §18.4): unresolved (dependent in a template) until the
    /// initialization finds the member
    /// ([`resolve_written_designator`](Self::resolve_written_designator)).
    pub fn note_written_designator(&mut self, range: Span) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let flags = REF_MEMBER | if self.in_template() { REF_DEPENDENT } else { REF_UNRESOLVED };
        if let Some(id) =
            self.push_written_ref(range, None, None, RefRole::Designator, RefQualifier::NONE, flags)
        {
            self.ast.written_refs.defer_designator(range.lo, id);
        }
    }

    /// Records the name at `loc` of an offsetof member-designator
    /// component ([support.types.layout]/1, role `designator`, spec/ast.md
    /// §18.4): the member `field` lookup found (the member written, not
    /// the anonymous members on its way), dependent when the designator
    /// waits for instantiation, else unresolved when lookup found none.
    pub(crate) fn note_written_offsetof_member(
        &mut self,
        loc: Loc,
        field: Option<DeclId>,
        dependent: bool,
    ) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let hi = self.token_end(loc).unwrap_or(loc);
        let flags = REF_MEMBER
            | match field {
                Some(_) => 0,
                None if dependent => REF_DEPENDENT,
                None => REF_UNRESOLVED,
            };
        let range = Span::new(loc, hi);
        let _ = self.push_written_ref(
            range,
            field,
            None,
            RefRole::Designator,
            RefQualifier::NONE,
            flags,
        );
    }

    /// The field designator whose name is at `loc` designates `field` (a
    /// member of an anonymous member is designated after the anonymous
    /// member itself, so the last call names the member written). During
    /// instantiation (`!inst.stack.is_empty()`), records a specialization
    /// and/or keyed row once the direct field is reached (WP-4256).
    #[inline]
    pub(crate) fn resolve_written_designator(
        &mut self,
        loc: Loc,
        field: DeclId,
        direct: bool,
        naming_class: DeclId,
    ) {
        if self.inst.stack.is_empty() {
            if let Some(id) = self.ast.written_refs.designator_at(loc) {
                self.ast.written_refs.set_target(id, Some(field), None, REF_MEMBER);
                self.mark_written_ref_now(id);
                self.fill_written_provenance(id);
            }
        } else if direct {
            self.note_written_spec_designator(loc, Some(field), Some(naming_class));
        }
    }

    /// The end of the token starting at `at` (for a name whose token
    /// the parser no longer holds).
    pub fn token_end_of(&self, at: Loc) -> Option<Loc> {
        self.token_end(at)
    }

    /// The written-reference range check (spec/ast.md §18.2.1, WP-3866):
    /// at the end of the unit, every entry whose range breaks the range
    /// contract is an error `drv_verify_written_refs` naming its role,
    /// its raw range and the fault. Run under `KILN_VERIFY_WRITTEN_REFS=1`
    /// and with `-fkiln-dump-written-refs`. When declaration extents
    /// are also recorded, cross-check qualified declarations, unqualified
    /// redeclarations and explicit instantiations against their rows.
    pub fn report_written_ref_faults(&self) {
        let sm = self.diags.sm();
        for (id, r) in self.ast.written_refs.iter() {
            let Some(f) = kiln_ast::written_refs::range_fault(sm, r.range) else { continue };
            let at = sm.spelling_loc(r.range.lo);
            let msg = format!(
                "entry {} ({}) at {}..{}: {}",
                id.index(),
                r.role.spelling(),
                r.range.lo.to_raw(),
                r.range.hi.to_raw(),
                f.describe()
            );
            self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
        }
        self.report_declarative_ref_faults();
        self.report_route_presence_faults();
        self.report_unrowed_instantiated_dependent_type_faults();
        self.report_arg_list_span_faults();
        if self.ast.written_refs.subst_keys_on() {
            self.report_selection_partition_faults();
            self.verify_written_subst_accounts();
            for msg in self.ast.written_refs.subst_spelling_faults(&self.ast.types) {
                self.diag(DiagId::drv_verify_written_refs, Loc::INVALID).arg(msg).emit(self.diags);
            }
            self.verify_written_made_by();
            self.verify_completed_written_substitutions();
            #[cfg(debug_assertions)]
            self.report_stray_trait_reads();
            #[cfg(debug_assertions)]
            self.report_stray_naming_reads();
            self.report_unbound_holders();
            let open = self.open_extent_count();
            if open != 0 {
                let msg = format!("{open} entity extent(s) open at the end of the unit");
                self.diag(DiagId::drv_verify_written_refs, Loc::INVALID).arg(msg).emit(self.diags);
            }
            // The discarded-only marks (spec/ast.md §18.14.14).
            for msg in self.ast.written_refs.discard_mark_faults(self.ast.decls.len()) {
                self.diag(DiagId::drv_verify_written_refs, Loc::INVALID).arg(msg).emit(self.diags);
            }
        }
    }

    /// The argument-list span check (spec/ast.md §18.19 "Verify"): a
    /// dependent entry between the angles of a recorded list has its index
    /// in the list's span. Locations are compared, not file offsets, and
    /// only for a list whose angles are in one inclusion of a file: every
    /// inclusion of a header has lists and entries at the same offsets
    /// (WP-6375).
    fn report_arg_list_span_faults(&self) {
        let refs = &self.ast.written_refs;
        if refs.unit_errors() || self.is_c() {
            return;
        }
        let angles = refs.arg_list_angles();
        if angles.is_empty() {
            return;
        }
        let sm = self.diags.sm();
        let mut dependent: Vec<(Loc, u32)> = refs
            .iter()
            .filter(|(_, entry)| entry.flags & REF_DEPENDENT != 0 && entry.range.lo.is_file())
            .map(|(id, entry)| (entry.range.lo, id.index() as u32))
            .collect();
        dependent.sort_unstable();
        for &(l, r, lo, hi) in angles {
            if sm.same_entry_distance(l, r).is_none() {
                continue;
            }
            let start = dependent.partition_point(|&(at, _)| at <= l);
            for &(at, idx) in dependent[start..].iter().take_while(|&&(at, _)| at < r) {
                if !(lo <= idx && idx < hi) {
                    self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(at))
                        .arg(
                            "dependent entry inside template argument list lies outside recorded arg-list span",
                        )
                        .emit(self.diags);
                }
            }
        }
    }

    fn report_selection_partition_faults(&self) {
        let refs = &self.ast.written_refs;
        if refs.unit_errors() || self.is_c() {
            return;
        }
        let sm = self.diags.sm();
        let index = refs.selection_coverage_index(&self.ast, sm);
        for (at, message) in refs.selection_partition_faults(&self.ast, &index) {
            self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(at))
                .arg(message)
                .emit(self.diags);
        }
        for (at, message) in refs.selection_evidence_faults(&self.ast, &index) {
            self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(at))
                .arg(message)
                .emit(self.diags);
        }
        for at in refs.instantiation_verdict_faults(&self.ast, &index) {
            self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(at))
                .arg("instantiation witness without an attributed touch")
                .emit(self.diags);
        }
        self.verify_selection_twins(&index);
        let suspended = refs.suspended_instantiations();
        if suspended != 0 {
            self.diag(DiagId::drv_verify_written_refs, Loc::INVALID)
                .arg(format!(
                    "{suspended} instantiation(s) or cache fill(s) with recording suspended"
                ))
                .emit(self.diags);
        }
    }

    /// Verifies presence invariant P (spec/ast.md §18.16.1, WP-4730, WP-4789)
    /// on recorded failure rows and successful unqualified implicit-`this`
    /// member calls across entries, specializations, substitution keys, and
    /// in-scope token-less selections under `KILN_VERIFY_WRITTEN_REFS=1`.
    fn report_route_presence_faults(&self) {
        use kiln_ast::written_refs::{RouteState, TokenLessRole};

        if self.is_c() {
            return;
        }
        let sm = self.diags.sm();
        let refs = &self.ast.written_refs;
        for (id, r) in refs.iter() {
            self.check_route_presence(
                "entry",
                id,
                r.entity,
                r.flags,
                r.how,
                refs.adl_set(id).is_some(),
                false,
                |_| false,
                refs.route_state(id),
            );
        }
        for (_, r) in refs.specs() {
            self.check_route_presence(
                "spec",
                r.entry,
                r.entity,
                r.flags,
                r.how,
                refs.spec_adl_set(r).is_some(),
                r.naming_class.is_some(),
                |q| {
                    refs.specs_for(r.spec)
                        .any(|(_, s)| s.entry == q && self.row_names_class(s.entity))
                },
                refs.spec_route_state(r),
            );
        }
        for (kid, _) in refs.subst_keys() {
            for r in refs.subst_rows(kid) {
                self.check_route_presence(
                    "subst",
                    r.entry,
                    r.entity,
                    r.flags,
                    r.how,
                    refs.subst_adl_set(r).is_some(),
                    r.naming_class.is_some(),
                    |q| {
                        refs.subst_rows(kid)
                            .iter()
                            .any(|s| s.entry == q && self.row_names_class(s.entity))
                    },
                    refs.subst_route_state(r),
                );
            }
        }
        for r in refs.token_less_selections() {
            if matches!(
                r.role,
                TokenLessRole::RangeBegin
                    | TokenLessRole::RangeEnd
                    | TokenLessRole::RangeNe
                    | TokenLessRole::RangeInc
                    | TokenLessRole::RangeDeref
                    | TokenLessRole::Get
                    | TokenLessRole::OperatorCoAwait
                    | TokenLessRole::DefaultedCmpMember
            ) && refs.token_less_route_state(r) == RouteState::NotInScope
            {
                let at = sm.spelling_loc(r.loc);
                let msg = format!(
                    "token-less ({:?}): in-scope lookup row lacks a route set (invariant P)",
                    r.role
                );
                self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
            }
        }
    }

    /// Whether a row's `entity` is a type or template.
    fn row_names_class(&self, entity: Option<DeclId>) -> bool {
        entity.is_some_and(|d| self.kind_of(self.ast.resolve_alias(d)) != DeclKind::Namespace)
    }

    /// `class_prefix`: whether a qualifier entry that names a namespace at
    /// the definition names a class in the row's specialization (`N` of
    /// `t->N::B::~B()`, found in the object's class): a name after it is
    /// looked up in that class.
    #[allow(clippy::too_many_arguments, reason = "row fields for invariant P check")]
    fn check_route_presence(
        &self,
        label: &str,
        w: WrittenRefId,
        entity: Option<DeclId>,
        flags: u8,
        how: RefLookup,
        has_adl: bool,
        class_lookup: bool,
        class_prefix: impl Fn(WrittenRefId) -> bool,
        state: kiln_ast::written_refs::RouteState,
    ) {
        use kiln_ast::written_refs::{
            REF_BUILTIN, REF_DEPENDENT, REF_MEMBER, REF_UNRESOLVED, RouteState, SPEC_BUILTIN,
            SUBST_DEPENDENT,
        };

        if flags & (REF_DEPENDENT | SUBST_DEPENDENT | REF_BUILTIN | SPEC_BUILTIN) != 0
            || state != RouteState::NotInScope
        {
            return;
        }
        let sm = self.diags.sm();
        let refs = &self.ast.written_refs;
        let r = refs.get(w);
        if let Some(e) = entity {
            // WP-4789 / WP-4795: presence invariant P on resolved unqualified
            // member-function expressions (`Expr`, no qualifier, not `REF_MEMBER`,
            // non-builtin member function) — derived purely from the row so PCH
            // snapshots, BMI declaration images, and error TUs are all checked.
            let unqual_member_fn = r.role == RefRole::Expr
                && r.qualifier.link() == QualLink::None
                && r.flags & REF_MEMBER == 0
                && self.is_class_member_fn(e);
            if unqual_member_fn {
                let at = sm.spelling_loc(r.range.lo);
                let spelling = sm.span_text(r.range).unwrap_or("");
                let msg = format!(
                    "{label} ({}) {spelling:?}: unqualified member-function row lacks a route set (invariant P)",
                    r.role.spelling()
                );
                self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
                return;
            }
            // WP-5497: presence invariant P on resolved unqualified
            // namespace-scope non-function entries in covered roles.
            let target = r.found.filter(|&f| !self.is_injected_found(f)).unwrap_or(e);
            let key = self.ast.first(self.ast.strip_shadow(target));
            let key_kind = self.kind_of(key);
            let plain_ns_nonfn = label == "entry"
                && how == RefLookup::Unqualified
                && r.qualifier.link() == QualLink::None
                && r.flags & REF_MEMBER == 0
                && self.ast.decls.builtin_id(e).is_none()
                && self.ast.decls.get(target).name() != DeclName::EMPTY
                && self.in_namespace_scope(target)
                && self.in_namespace_scope(key)
                && Self::is_plain_ns_nonfn_role(r.role, key_kind)
                && !self.written_walk_prov.non_plain_walk_entries.contains(&w)
                && !self.is_enclosing_spec_template(r.enclosing, key)
                && !refs.is_elaborated_tag(w)
                && !(r.role == RefRole::Nns && Self::preceded_by_member_access(sm, r.range.lo));
            if plain_ns_nonfn {
                let at = sm.spelling_loc(r.range.lo);
                let spelling = sm.span_text(r.range).unwrap_or("");
                let msg = format!(
                    "{label} ({}) {spelling:?}: unqualified namespace-scope non-function row lacks a route set (invariant P)",
                    r.role.spelling()
                );
                self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
            }
            return;
        }
        if flags & REF_UNRESOLVED == 0 {
            return;
        }
        let allocation_syntax = r.role == RefRole::Operator
            && sm
                .span_text(r.range)
                .is_some_and(|text| text.starts_with("new") || text.starts_with("delete"));
        let failed_oper =
            matches!(r.role, RefRole::Operator | RefRole::UdSuffix) && !allocation_syntax;
        let failed_unqual_call = r.role == RefRole::Expr
            && r.qualifier.link() == QualLink::None
            && r.flags & REF_MEMBER == 0
            && !class_lookup
            && (has_adl
                || matches!(how, RefLookup::Adl | RefLookup::Both)
                || refs
                    .found_at_definition(w)
                    .is_some_and(|set| set.adl() || !set.dependent_base())
                || refs.is_failed_unqual_member_call(w));
        let qualified = !class_lookup
            && !allocation_syntax
            && r.flags & REF_MEMBER == 0
            && match r.qualifier.link() {
                QualLink::Global => true,
                QualLink::Entry(q) => {
                    refs.get(q).entity.is_some_and(|d| {
                        self.kind_of(self.ast.resolve_alias(d)) == DeclKind::Namespace
                    }) && !class_prefix(q)
                }
                QualLink::Specifier => refs.specifier_namespace(w).is_some(),
                QualLink::None => false,
            };
        if !failed_oper && !failed_unqual_call && !qualified {
            return;
        }
        let at = sm.spelling_loc(r.range.lo);
        let spelling = sm.span_text(r.range).unwrap_or("");
        let msg = format!(
            "{label} ({}) {spelling:?}: failed lookup row lacks a route set (invariant P)",
            r.role.spelling()
        );
        self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
    }

    /// Verifies that dumped key identities remain distinguishable.
    pub fn report_duplicate_written_key_headers(&self, main: Option<FileId>) {
        let refs = &self.ast.written_refs;
        for (decl, header) in refs.duplicate_subst_headers(&self.ast, self.diags.sm(), main) {
            let at = self.ast.decls.get(decl).loc();
            let msg = format!("distinct substitution keys share the header '{header}'");
            self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
        }
    }

    fn verify_completed_written_substitutions(&self) {
        use kiln_ast::written_refs::{SubstKind, SubstOutcome};

        let Some(completed) = &self.key_scopes.completed_substitutions else { return };
        let refs = &self.ast.written_refs;
        for &d in completed {
            let key = refs.subst_key_of(d.kind, d.template, d.args, d.extra);
            if let Some(id) = key {
                if refs.subst_key(id).outcome == SubstOutcome::Failed && refs.subst_diverged(id) {
                    continue;
                }
                if d.kind == SubstKind::Alias {
                    self.verify_unaccounted_alias_rows(id);
                }
                if d.kind == SubstKind::DefaultArg
                    && !matches!(refs.subst_root(id), [root] if root.as_args().is_some_and(|a| self.ast.types.args(a).len() == 1))
                {
                    let at = self.ast.decls.get(d.parameter().unwrap_or(d.template)).loc();
                    let msg = "completed DefaultArg key does not hold one converted argument";
                    self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
                }
                if d.kind == SubstKind::NttpType
                    && !matches!(refs.subst_root(id), [root] if root.as_type().is_some())
                {
                    let at = self.ast.decls.get(d.parameter().unwrap_or(d.template)).loc();
                    let msg = "completed NttpType key does not hold one substituted type";
                    self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
                }
                if d.kind == SubstKind::Satisfaction
                    && (refs.subst_root(id).is_empty()
                        || refs.subst_root(id).iter().any(|slot| {
                            use kiln_ast::written_refs::RootTag;
                            !matches!(
                                slot.tag,
                                RootTag::Expr | RootTag::Failed | RootTag::NotReached
                            )
                        }))
                {
                    let at = self.ast.decls.get(d.template).loc();
                    let msg = "completed Satisfaction key lacks atomic constraint roots";
                    self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
                }
                continue;
            }
            if self.delegation_trivial(d) {
                continue;
            }
            let name = self.decl_name(d.template);
            let (decl, msg) = if d.kind == SubstKind::DefaultArg
                && let Some(p) = d.parameter()
            {
                (
                    p,
                    format!(
                        "completed substitution of a default argument of '{name}' has no DefaultArg key"
                    ),
                )
            } else if d.kind == SubstKind::NttpType
                && let Some(p) = d.parameter()
            {
                (
                    p,
                    format!(
                        "completed substitution of a non-type parameter type of '{name}' has no NttpType key"
                    ),
                )
            } else if d.kind == SubstKind::Satisfaction {
                (
                    d.template,
                    format!("completed constraint check of '{name}' has no Satisfaction key"),
                )
            } else {
                (d.template, format!("completed substitution of alias '{name}' has no Alias key"))
            };
            let at = self.ast.decls.get(decl).loc();
            self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
        }
    }

    fn verify_unaccounted_alias_rows(&self, id: kiln_ast::written_refs::SubstKeyId) {
        use kiln_ast::written_refs::{RegionPart, SpecUnkeyedKind};

        let refs = &self.ast.written_refs;
        let key = refs.subst_key(id);
        if refs.subst_lookup_account(id) == Some(0) {
            return;
        }
        // An unlinked delegation can make the whole key incomplete. A
        // written row also needs its own evidence when the key missed it.
        let skipped = refs.subst_skipped_names(id);
        for (entry, part, _) in refs.subst_unaccounted_region_entries(&self.ast, id) {
            // This key never reached the name (it stands behind a failed
            // requirement): the row is another key's (WP-6252).
            if skipped.iter().any(|n| n.entry == Some(entry)) {
                continue;
            }
            let mut rows =
                refs.specs_of(entry).filter(|(_, r)| self.ast.first(r.spec) == key.template);
            let Some((_, first)) = rows.next() else { continue };
            let kind = match part {
                RegionPart::TtpParams => SpecUnkeyedKind::NttpType,
                _ => SpecUnkeyedKind::Alias,
            };
            if first.was_unkeyed(kind) || rows.any(|(_, row)| row.was_unkeyed(kind)) {
                continue;
            }
            let at = refs.get(entry).range.lo;
            let name = self.decl_name(key.template);
            let mark = kind.spelling();
            let msg = format!(
                "incomplete Alias key for '{name}' has an uncovered row without a {mark} mark"
            );
            self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
        }
    }

    /// The made-by guarantees (§18.14.12, WP-5087): every chain of `Subst`
    /// places ends at a construct or a `PLACE_INCOMPLETE` reason (no cycle,
    /// no dead end), and every template-keyed row that binds has a maker or
    /// an `unkeyed` mark.
    fn verify_written_made_by(&self) {
        use kiln_ast::written_refs::{NestedPlaceEnd, SPEC_BUILTIN};
        let wr = &self.ast.written_refs;
        let sm = self.diags.sm();
        let emit_err = |at: Loc, msg: String| {
            self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
        };
        for (i, end) in wr.nested_place_ends().into_iter().enumerate() {
            if let Some(end @ (NestedPlaceEnd::Cycle | NestedPlaceEnd::Dead)) = end
                && let Some((_, k)) = wr.subst_keys().nth(i)
            {
                emit_err(
                    sm.spelling_loc(self.ast.decls.get(k.template).loc()),
                    format!("key {i}'s chain of enclosing attempts ends in a {}", end.spelling()),
                );
            }
        }
        for (row, _, keys) in wr.spec_made_by_rows() {
            let r = wr.spec(row);
            if keys.is_empty()
                && r.unkeyed == 0
                && (r.entity.is_some() || r.flags & SPEC_BUILTIN != 0)
            {
                emit_err(
                    sm.spelling_loc(wr.get(r.entry).range.lo),
                    format!(
                        "template-keyed row {} has neither a maker nor an unkeyed mark",
                        row.index()
                    ),
                );
            }
        }
        // A row a template owns that no path noted as template-keyed is
        // none of made, unkeyed or unattributed (§18.14.12).
        let template_owner = |d: DeclId| kiln_ast::templates::is_template_kind(self.kind_of(d));
        for row in wr.unnoted_template_rows(&template_owner) {
            let r = wr.spec(row);
            emit_err(
                sm.spelling_loc(wr.get(r.entry).range.lo),
                format!("row {} of a template was never noted as template-keyed", row.index()),
            );
        }
        for (id, _, unkeyed, keys) in wr.token_less_made_by_rows() {
            let r = wr.token_less(id);
            if keys.is_empty()
                && unkeyed == 0
                && (r.entity.is_some() || r.how == RefLookup::Builtin)
            {
                emit_err(
                    sm.spelling_loc(r.loc),
                    format!(
                        "template-held token-less row {} has neither a maker nor an unkeyed mark",
                        id.index()
                    ),
                );
            }
        }
    }

    /// Differential verifier checks 1–3 for substitution-key completeness
    /// accounts (WP-4245 §7.1): recomputes each committed account and checks
    /// partial-match misses whose owner is identifiable in the ordinary table.
    #[allow(
        clippy::too_many_lines,
        reason = "independent differential verifier for substitution-key accounts"
    )]
    fn verify_written_subst_accounts(&self) {
        use kiln_ast::written_refs::{
            FailReason, SPEC_BUILTIN, SPEC_DEAD, SUBST_DEPENDENT, SUBST_EXPANDED,
            SUBST_UNACCOUNTED_MAX, SubstFail, SubstKind, SubstOutcome, WrittenRefId,
        };
        use std::collections::HashSet;

        let wr = &self.ast.written_refs;
        let sm = self.diags.sm();
        let emit_err = |at: Loc, msg: String| {
            self.diag(DiagId::drv_verify_written_refs, at).arg(msg).emit(self.diags);
        };

        // Pre-index live qualifying `specs()` rows by `(entry, spec)` once for
        // independent `outer_bound` verification (check 1 & check 3).
        let mut live_specs: HashSet<(WrittenRefId, DeclId)> = HashSet::new();
        for (_, sr) in wr.specs() {
            if sr.flags & SPEC_DEAD == 0 && (sr.entity.is_some() || sr.flags & SPEC_BUILTIN != 0) {
                live_specs.insert((sr.entry, sr.spec));
            }
        }

        for &(place, key, owner) in wr.rejected_attempt_links() {
            let at = sm.spelling_loc(
                wr.subst_keys()
                    .nth(key.index())
                    .map_or(Loc::INVALID, |(_, k)| self.ast.decls.get(k.template).loc()),
            );
            emit_err(
                at,
                format!(
                    "selection attempt link ({place:?}, key {}) rejected by sink for owner {owner:?}",
                    key.index()
                ),
            );
        }

        for &(place, key, head, row_loc) in wr.misheaded_attempt_links() {
            let at = sm.spelling_loc(if head.is_valid() { head } else { row_loc });
            emit_err(
                at,
                format!(
                    "misheaded link: selection attempt ({place:?}, key {}) row loc {:?} != performer head {:?}",
                    key.index(),
                    sm.spelling_loc(row_loc),
                    sm.spelling_loc(head),
                ),
            );
        }

        for &(loc, key) in wr.dangling_handovers() {
            emit_err(
                sm.spelling_loc(loc),
                format!(
                    "dangling expression attempt hand-over for key {} left at end of home",
                    key.index()
                ),
            );
        }
        for (_, loc, keys) in self.key_scopes.expr_attempts.values() {
            for &a in keys {
                emit_err(
                    sm.spelling_loc(*loc),
                    format!(
                        "dangling expression attempt hand-over for key {} left at end of TU",
                        a.key().index()
                    ),
                );
            }
        }

        for (place, key) in wr.selection_attempt_links() {
            let at = sm.spelling_loc(
                wr.subst_keys()
                    .nth(key.index())
                    .map_or(Loc::INVALID, |(_, k)| self.ast.decls.get(k.template).loc()),
            );
            if !wr.is_selection_place_live(place) {
                emit_err(
                    at,
                    format!(
                        "selection attempt forward link from dead/out-of-range place {:?} to key {}",
                        place,
                        key.index()
                    ),
                );
            }
            if let kiln_ast::written_refs::SelectionPlace::SpecEntry { spec, .. } = place
                && self.ast.first(spec) != spec
            {
                emit_err(
                    at,
                    format!(
                        "selection attempt SpecEntry place {:?} for key {} uses non-canonical spec decl",
                        place,
                        key.index()
                    ),
                );
            }
            if key.index() >= wr.subst_key_len() {
                emit_err(
                    at,
                    format!(
                        "selection attempt forward link from {:?} to out-of-range key {}",
                        place,
                        key.index()
                    ),
                );
            } else if !wr.subst_attempt_places(key).contains(&place) {
                emit_err(
                    at,
                    format!(
                        "selection attempt forward link ({:?}, key {}) missing from reverse index",
                        place,
                        key.index()
                    ),
                );
            }
        }

        // Deduction-input provenance invariants (§18.14.12, WP-5232).
        for (did, d) in wr.subst_deduction_inputs() {
            let at = sm.spelling_loc(self.ast.decls.get(d.template).loc());
            if !wr.is_selection_place_live(d.place) {
                emit_err(
                    at,
                    format!(
                        "deduction-input {} links to dead or out-of-range selection place {:?}",
                        did.index(),
                        d.place
                    ),
                );
            }
            if !wr.subst_deduction_inputs_at(d.place).contains(&did) {
                emit_err(
                    at,
                    format!(
                        "deduction-input {} missing from place index {:?}",
                        did.index(),
                        d.place
                    ),
                );
            }
            if let Some(k) = d.key {
                if k.index() >= wr.subst_key_len() {
                    emit_err(
                        at,
                        format!(
                            "deduction-input {} references out-of-range key {}",
                            did.index(),
                            k.index()
                        ),
                    );
                } else if !wr.subst_deduction_inputs_for_key(k).contains(&did) {
                    emit_err(
                        at,
                        format!(
                            "deduction-input {} missing from key index {}",
                            did.index(),
                            k.index()
                        ),
                    );
                }
                if d.place == kiln_ast::written_refs::SelectionPlace::Subst(k) {
                    emit_err(
                        at,
                        format!(
                            "deduction-input {} has self-link to Subst({})",
                            did.index(),
                            k.index()
                        ),
                    );
                }
            }
            for (pi, p) in wr.subst_deduction_input_params(d).iter().enumerate() {
                let ops = wr.subst_deduction_param_operands(p);
                if p.kind == kiln_ast::written_refs::DeductionParamKind::Deduced && ops.is_empty() {
                    emit_err(
                        at,
                        format!(
                            "deduction-input {} param {} is Deduced with no operands",
                            did.index(),
                            pi
                        ),
                    );
                }
                if d.complete
                    && !matches!(
                        p.kind,
                        kiln_ast::written_refs::DeductionParamKind::Deduced
                            | kiln_ast::written_refs::DeductionParamKind::Explicit
                    )
                {
                    emit_err(
                        at,
                        format!(
                            "deduction-input {} is marked complete but param {} has kind {:?}",
                            did.index(),
                            pi,
                            p.kind
                        ),
                    );
                }
                for &e in ops {
                    if e.index() == 0 || (e.index() as usize) > self.ast.exprs.len() {
                        emit_err(
                            at,
                            format!(
                                "deduction-input {} param {} operand {:?} out of range",
                                did.index(),
                                pi,
                                e
                            ),
                        );
                    }
                }
            }
        }

        for (id, k) in wr.subst_keys() {
            let at = sm.spelling_loc(self.ast.decls.get(k.template).loc());
            let region_decl = wr.subst_region_decl(&self.ast, id);
            let has_region = wr.has_subst_region_for(region_decl, k.kind);

            // Failure-point presence, reason, and child bounds across every key kind (WP-4670 PR 5).
            let fail = wr.subst_fail(id);
            let want_fail = k.outcome == SubstOutcome::Failed;
            if fail.is_some() != want_fail {
                emit_err(
                    at,
                    format!(
                        "key {} failure-point presence ({}) disagrees with outcome {:?}",
                        id.index(),
                        fail.is_some(),
                        k.outcome
                    ),
                );
            }
            if wr.subst_delegation_roles(id).len() != wr.subst_delegations(id).len() {
                emit_err(
                    at,
                    format!(
                        "key {} delegation role count ({}) differs from delegation count ({})",
                        id.index(),
                        wr.subst_delegation_roles(id).len(),
                        wr.subst_delegations(id).len()
                    ),
                );
            }
            if let Some(f) = fail {
                if f.reason == FailReason::CHILD {
                    if f.entry.is_some()
                        || f.child == SubstFail::NO_CHILD
                        || usize::from(f.child) >= wr.subst_delegations(id).len()
                    {
                        emit_err(
                            at,
                            format!(
                                "key {} has invalid CHILD failure point (entry={:?}, child={}, delegations={})",
                                id.index(),
                                f.entry,
                                f.child,
                                wr.subst_delegations(id).len()
                            ),
                        );
                    } else if wr.subst_delegation_roles(id)[usize::from(f.child)]
                        != kiln_ast::written_refs::DelegationRole::Produced
                    {
                        emit_err(
                            at,
                            format!(
                                "key {} CHILD failure point references non-Produced delegation {}",
                                id.index(),
                                f.child
                            ),
                        );
                    }
                } else if f.child != SubstFail::NO_CHILD {
                    emit_err(
                        at,
                        format!(
                            "key {} has non-CHILD failure reason {:?} with child index {}",
                            id.index(),
                            f.reason,
                            f.child
                        ),
                    );
                }
            }
            let after_fail = wr.subst_after_failure(id);
            if (!want_fail || k.kind == SubstKind::Deduction) && !after_fail.is_empty() {
                emit_err(
                    at,
                    format!(
                        "key {} ({:?}, {:?}) has unexpected after-failure entries ({})",
                        id.index(),
                        k.kind,
                        k.outcome,
                        after_fail.len()
                    ),
                );
            }

            // Selection-place links (§18.14.12, WP-4790; every key kind since
            // WP-4981): bidirectional consistency, liveness, and completeness.
            let attempt_places = wr.subst_attempt_places(id);
            {
                for &place in attempt_places {
                    if !wr.is_selection_place_live(place) {
                        emit_err(
                            at,
                            format!(
                                "key {} ({:?}) links to dead or out-of-range selection place {:?}",
                                id.index(),
                                k.kind,
                                place
                            ),
                        );
                    }
                    if place == kiln_ast::written_refs::SelectionPlace::Subst(id) {
                        emit_err(
                            at,
                            format!(
                                "key {} ({:?}) links to itself as selection place",
                                id.index(),
                                k.kind
                            ),
                        );
                    }
                    if !wr.subst_attempts_at(place).contains(&id) {
                        emit_err(
                            at,
                            format!(
                                "key {} ({:?}) reverse-links {:?} missing from forward index",
                                id.index(),
                                k.kind,
                                place
                            ),
                        );
                    }
                }
                if let Some(reason) = wr.subst_place_incomplete(id)
                    && !reason.is_exempt()
                {
                    emit_err(
                        at,
                        format!(
                            "key {} ({:?}, {:?}) is marked PLACE_INCOMPLETE (unplaced)",
                            id.index(),
                            k.kind,
                            k.outcome
                        ),
                    );
                }
                // Also strictly enforces the 0-owner invariant of
                // `SubstOutcomeIndex` (§18.14.12): `owners.is_empty()` implies
                // `attempt_places.is_empty()`, so every 0-owner committed key
                // must carry `PlaceIncomplete`.
                if attempt_places.is_empty()
                    && wr.subst_place_incomplete(id).is_none()
                    && wr.subst_keys_complete()
                {
                    emit_err(
                        at,
                        format!(
                            "key {} ({:?}, {:?}) has no linked selection place",
                            id.index(),
                            k.kind,
                            k.outcome
                        ),
                    );
                }
            }

            let Some(stored) = wr.subst_lookup_account(id) else {
                // `0xFFFF` ("no account"): only valid when no region spans exist
                // for `region_decl` (e.g. imported from a keys-off prefix/BMI).
                // `Deduction` keys always have a numeric account.
                if k.kind == SubstKind::Deduction {
                    emit_err(at, format!("deduction key {} has unaccounted=?", id.index()));
                } else if has_region
                    && matches!(
                        k.kind,
                        SubstKind::PartialMatch
                            | SubstKind::BaseClause
                            | SubstKind::VarInit
                            | SubstKind::ConstexprBody
                    )
                {
                    emit_err(
                        at,
                        format!(
                            "key {} has unaccounted=? despite recorded region for decl {}",
                            id.index(),
                            region_decl.index()
                        ),
                    );
                }
                continue;
            };

            if k.kind == SubstKind::Deduction {
                if !matches!(k.outcome, SubstOutcome::Failed | SubstOutcome::Rejected) {
                    emit_err(
                        at,
                        format!(
                            "deduction key {} has unexpected outcome {:?}",
                            id.index(),
                            k.outcome
                        ),
                    );
                }
                if !wr.subst_root(id).is_empty() {
                    emit_err(at, format!("deduction key {} has non-empty root", id.index()));
                }
                for r in wr.subst_rows(id) {
                    let qualifying = r.entity.is_some()
                        || r.flags & (SPEC_BUILTIN | SUBST_DEPENDENT | REF_UNRESOLVED) != 0;
                    if !qualifying {
                        emit_err(
                            at,
                            format!(
                                "key {} has non-qualifying row for entry {}",
                                id.index(),
                                r.entry.index()
                            ),
                        );
                    }
                }
                if has_region {
                    let mut region_entries: Vec<WrittenRefId> =
                        wr.subst_region(&self.ast, id).map(|(w, _, _)| w).collect();
                    region_entries.sort_unstable();
                    region_entries.dedup();
                    for r in wr.subst_rows(id) {
                        if r.flags & SUBST_EXPANDED == 0
                            && region_entries.binary_search(&r.entry).is_err()
                            && !wr.subst_resolved_entry_ok(&self.ast, id, r.entry, Some(r))
                        {
                            emit_err(
                                at,
                                format!(
                                    "deduction key {} row entry {} is outside its recorded region for decl {}",
                                    id.index(),
                                    r.entry.index(),
                                    region_decl.index()
                                ),
                            );
                        }
                    }
                    if let Some(failure) = wr.subst_fail(id)
                        && let Some(entry) = failure.entry
                        && region_entries.binary_search(&entry).is_err()
                        && !wr.subst_resolved_entry_ok(&self.ast, id, entry, None)
                        && !wr
                            .subst_rows(id)
                            .iter()
                            .any(|r| r.entry == entry && r.flags & SUBST_EXPANDED != 0)
                    {
                        emit_err(
                            at,
                            format!(
                                "deduction key {} failure entry {} is outside its recorded region for decl {}",
                                id.index(),
                                entry.index(),
                                region_decl.index()
                            ),
                        );
                    }
                }
                let stored_foreign = wr.subst_foreign(id);
                if stored_foreign != 0 {
                    emit_err(
                        at,
                        format!(
                            "deduction key {} has non-zero foreign count {}",
                            id.index(),
                            stored_foreign
                        ),
                    );
                }
                let reach_short = wr.subst_reach_short(id).len();
                let unlinked = wr
                    .subst_delegations(id)
                    .iter()
                    .filter(|&&d| match wr.subst_delegation_key(d) {
                        Some(target) => wr.subst_key(target).unaccounted().is_none(),
                        None => !self.delegation_trivial(d),
                    })
                    .count();
                let misses = usize::from(wr.subst_misses(id));
                let diverged = usize::from(wr.subst_diverged(id));
                let place = usize::from(wr.subst_place_charged(id));
                let recomputed = u16::try_from(
                    reach_short
                        .saturating_add(misses)
                        .saturating_add(unlinked)
                        .saturating_add(diverged)
                        .saturating_add(place),
                )
                .unwrap_or(SUBST_UNACCOUNTED_MAX)
                .min(SUBST_UNACCOUNTED_MAX);
                if stored != recomputed {
                    emit_err(
                        at,
                        format!(
                            "deduction key {} unaccounted mismatch: stored {} != recomputed {} (reach_short={}, misses={}, unlinked={}, diverged={}, place={})",
                            id.index(),
                            stored,
                            recomputed,
                            reach_short,
                            misses,
                            unlinked,
                            diverged,
                            place
                        ),
                    );
                }
                continue;
            }

            if !has_region {
                emit_err(
                    at,
                    format!(
                        "key {} has unaccounted={} without a recorded region for decl {}",
                        id.index(),
                        stored,
                        region_decl.index()
                    ),
                );
                continue;
            }

            // Check 1: independently rebuild region entries R from spans.
            let mut region_entries: Vec<WrittenRefId> =
                wr.subst_region(&self.ast, id).map(|(w, _, _)| w).collect();
            region_entries.sort_unstable();
            region_entries.dedup();

            let spans = wr.subst_region_spans(region_decl);
            let in_spans = |w: WrittenRefId| {
                let idx = w.index() as u32;
                spans.iter().any(|sp| sp.part.belongs_to(k.kind) && idx >= sp.lo && idx < sp.hi)
            };

            // Check 3: every row is qualifying, and either in region spans,
            // `expanded`, or counted in `foreign`.
            let rows = wr.subst_rows(id);
            let mut bound: HashSet<WrittenRefId> = HashSet::new();
            let mut recomputed_foreign = 0u16;
            for r in rows {
                let qualifying = r.entity.is_some()
                    || r.flags & (SPEC_BUILTIN | SUBST_DEPENDENT | REF_UNRESOLVED) != 0;
                if !qualifying {
                    emit_err(
                        at,
                        format!(
                            "key {} has non-qualifying row for entry {}",
                            id.index(),
                            r.entry.index()
                        ),
                    );
                }
                if r.flags & SUBST_EXPANDED != 0 {
                    continue;
                }
                if region_entries.binary_search(&r.entry).is_ok() {
                    if qualifying {
                        bound.insert(r.entry);
                    }
                } else if !in_spans(r.entry) {
                    recomputed_foreign = recomputed_foreign.saturating_add(1);
                }
            }
            let stored_foreign = wr.subst_foreign(id);
            if stored_foreign != recomputed_foreign {
                emit_err(
                    at,
                    format!(
                        "key {} foreign count mismatch: stored {} != recomputed {}",
                        id.index(),
                        stored_foreign,
                        recomputed_foreign
                    ),
                );
            }

            // Collect enclosing class specializations of `key.template` for D7.
            let mut enclosing_specs: HashSet<DeclId> = HashSet::new();
            let mut cur_ctx = self.ast.decls.get(k.template).ctx();
            for _ in 0..64 {
                let Some(c) = cur_ctx else { break };
                enclosing_specs.insert(c);
                enclosing_specs.insert(self.ast.first(c));
                cur_ctx = self.ast.decls.get(c).ctx();
            }

            // Checks 1 and 3: every stored `outer_bound` entry has a live `specs()`
            // row whose `spec` is an enclosing specialization of `key.template`.
            let mut outer: HashSet<WrittenRefId> = HashSet::new();
            for o in wr.subst_outer_bound(id) {
                if !live_specs.contains(&(o.entry, o.spec)) {
                    emit_err(
                        at,
                        format!(
                            "key {} outer_bound entry {} has no live specs() row for spec {}",
                            id.index(),
                            o.entry.index(),
                            o.spec.index()
                        ),
                    );
                }
                if !enclosing_specs.contains(&o.spec)
                    && !enclosing_specs.contains(&self.ast.first(o.spec))
                {
                    emit_err(
                        at,
                        format!(
                            "key {} outer_bound spec {} is not an enclosing context of template {}",
                            id.index(),
                            o.spec.index(),
                            k.template.index()
                        ),
                    );
                }
                outer.insert(o.entry);
            }

            // Check 3: no not-reached entry has a row under this key.
            let nr_slice = wr.subst_not_reached(id);
            let mut nr_set: HashSet<WrittenRefId> = HashSet::new();
            for &w in nr_slice {
                if bound.contains(&w) {
                    emit_err(
                        at,
                        format!(
                            "key {} entry {} is both bound and marked not-reached",
                            id.index(),
                            w.index()
                        ),
                    );
                }
                nr_set.insert(w);
            }

            let rs_set: HashSet<WrittenRefId> = wr.subst_reach_short(id).iter().copied().collect();

            // Failed key after-failure suffix invariants (WP-4670 PR 5): every
            // entry in `subst_after_failure` must be in the region, disjoint
            // from bound/outer/reach-short, strictly after the last bound
            // region entry, and strictly after `fail.entry` when present in the
            // region.
            if want_fail && !after_fail.is_empty() {
                let last_bound = region_entries.iter().rev().find(|w| bound.contains(w)).copied();
                let fail_in_region = fail
                    .and_then(|f| f.entry)
                    .filter(|fe| region_entries.binary_search(fe).is_ok());
                for &w in after_fail {
                    if region_entries.binary_search(&w).is_err()
                        || outer.contains(&w)
                        || rs_set.contains(&w)
                        || last_bound.is_some_and(|lb| w <= lb)
                        || fail_in_region.is_some_and(|fe| w <= fe)
                    {
                        emit_err(
                            at,
                            format!(
                                "key {} has invalid after-failure entry {}",
                                id.index(),
                                w.index()
                            ),
                        );
                    }
                }
            }

            // Check 2: recompute `unaccounted` independently and assert equality.
            let mut unacc_region = 0usize;
            for &w in &region_entries {
                if rs_set.contains(&w) {
                    unacc_region += 1;
                } else if bound.contains(&w) || outer.contains(&w) || nr_set.contains(&w) {
                    // Accounted.
                } else {
                    unacc_region += 1;
                }
            }
            let unlinked = wr
                .subst_delegations(id)
                .iter()
                .filter(|&&d| match wr.subst_delegation_key(d) {
                    Some(target) => wr.subst_key(target).unaccounted().is_none(),
                    None => !self.delegation_trivial(d),
                })
                .count();
            let misses = usize::from(wr.subst_misses(id));
            let diverged = usize::from(wr.subst_diverged(id));
            let place = usize::from(wr.subst_place_charged(id));
            let recomputed = u16::try_from(
                unacc_region
                    .saturating_add(misses)
                    .saturating_add(unlinked)
                    .saturating_add(diverged)
                    .saturating_add(place),
            )
            .unwrap_or(SUBST_UNACCOUNTED_MAX)
            .min(SUBST_UNACCOUNTED_MAX);
            if stored != recomputed {
                emit_err(
                    at,
                    format!(
                        "key {} unaccounted mismatch: stored {} != recomputed {} (region={}, misses={}, unlinked={}, diverged={}, place={})",
                        id.index(),
                        stored,
                        recomputed,
                        unacc_region,
                        misses,
                        unlinked,
                        diverged,
                        place
                    ),
                );
            }
        }
        self.verify_partial_match_miss_consistency();
        self.verify_failed_attempt_evidence();
        self.verify_dropped_attempts();
    }

    /// WP-4979: a failed function template deduction or partial
    /// specialization match whose scope buffered evidence and whose key was
    /// lost only to a recording gap ([`Sema::key_scope_lost_attempt`]) charges
    /// the key whose answer depended on it. One that did neither is lost: no
    /// key, no miss on an enclosing key, and the unit's keys still claim to be
    /// complete.
    fn verify_dropped_attempts(&self) {
        let Some(dropped) = &self.key_scopes.dropped_attempts else { return };
        let sm = self.diags.sm();
        for d in dropped {
            let name = self.decl_name(d.template);
            let what = match d.kind {
                kiln_ast::written_refs::SubstKind::PartialMatch => "partial specialization match",
                _ => "deduction",
            };
            let msg = format!(
                "failed {what} attempt of '{name}' buffered evidence but committed no key and charged no enclosing key"
            );
            self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(d.loc))
                .arg(msg)
                .emit(self.diags);
        }
    }

    /// WP-4670 PR 5 verifier checks for discarded attempts:
    /// 1. Every reached occurrence of a failed attempt has a covering keyed row
    ///    or a `SpecMiss`.
    /// 2. No `SpecMiss` remains at an occurrence covered by failed key(s) when
    ///    no uncovered attempt or non-attempt miss justifies it. A miss loaded
    ///    from a snapshot or a declaration image is justified: the unit that
    ///    wrote it had the attempts, and ran this check if it verified.
    fn verify_failed_attempt_evidence(&self) {
        use kiln_ast::written_refs::{SubstKind, SubstOutcome};

        let Some(attempts) = &self.key_scopes.failed_attempts else { return };
        let wr = &self.ast.written_refs;
        let sm = self.diags.sm();
        let mut covered_by_key: FxHashSet<(DeclId, Loc)> = FxHashSet::default();
        let mut needs_spec_miss: FxHashSet<(DeclId, Loc)> = FxHashSet::default();

        for attempt in attempts {
            let owner_first = self.ast.first(attempt.owner);
            for &(child_key, w) in &attempt.covered {
                let at = wr.get(w).range.lo;
                if crate::written_keys::attempt_rows_cover(wr.subst_rows(child_key), w) {
                    covered_by_key.insert((owner_first, at));
                } else {
                    let name = self.decl_name(attempt.owner);
                    let msg = format!(
                        "failed attempt occurrence {} of '{name}' was stripped for key {} without a covering row",
                        w.index(),
                        child_key.index()
                    );
                    self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(at))
                        .arg(msg)
                        .emit(self.diags);
                }
            }
            for &w in &attempt.occurrences {
                let at = wr.get(w).range.lo;
                let key_covers = attempt.key.is_some_and(|k| {
                    let sk = wr.subst_key(k);
                    matches!(sk.outcome, SubstOutcome::Failed | SubstOutcome::Rejected)
                        && if sk.kind == SubstKind::Deduction {
                            crate::written_keys::deduction_key_covers_occurrence(
                                wr,
                                sk.template,
                                sk.args,
                                wr.subst_rows(k),
                                wr.subst_delegations(k),
                                w,
                            )
                        } else {
                            crate::written_keys::attempt_rows_cover(wr.subst_rows(k), w)
                        }
                });
                if key_covers {
                    covered_by_key.insert((owner_first, at));
                } else {
                    needs_spec_miss.insert((owner_first, at));
                    let has_miss = wr
                        .spec_misses()
                        .iter()
                        .any(|m| m.at == at && self.ast.first(m.spec) == owner_first);
                    if !has_miss {
                        let name = self.decl_name(attempt.owner);
                        let msg = format!(
                            "failed attempt occurrence {} of '{name}' has neither a covering keyed row nor a SpecMiss",
                            w.index()
                        );
                        self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(at))
                            .arg(msg)
                            .emit(self.diags);
                    }
                }
            }
            self.verify_carried_bound_quals(attempt, owner_first);
            self.verify_carried_lookups(attempt, owner_first);
            if attempt.key.is_none() && attempt.occurrences.is_empty() {
                for &at in &attempt.missed_locs {
                    needs_spec_miss.insert((owner_first, at));
                }
            }
        }

        if !wr.subst_keys_complete() {
            return;
        }
        let non_attempt = self.key_scopes.non_attempt_spec_misses.as_ref();
        for miss in wr.spec_misses() {
            let pair = (self.ast.first(miss.spec), miss.at);
            if covered_by_key.contains(&pair)
                && !needs_spec_miss.contains(&pair)
                && !non_attempt.is_some_and(|s| s.contains(&pair))
            {
                let name = self.decl_name(miss.spec);
                let msg = format!(
                    "spurious SpecMiss for '{name}' remains at occurrence already covered by a failed key"
                );
                self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(miss.at))
                    .arg(msg)
                    .emit(self.diags);
            }
        }
    }

    /// WP-4670 PR 5 (F6): verifies that every dependent qualifier component
    /// bound during a still-dependent carry in a discarded attempt either has
    /// a concrete covering row under the attempt's key (or a child key) or
    /// fails closed with a `SpecMiss` (and never leaves `unaccounted=0` on the
    /// attempt key without a covering row).
    fn verify_carried_bound_quals(
        &self,
        attempt: &crate::written_keys::FailedAttemptCheck,
        owner_first: DeclId,
    ) {
        use kiln_ast::written_refs::{SubstKind, SubstOutcome};

        if attempt.carried_bound_quals.is_empty() {
            return;
        }
        let wr = &self.ast.written_refs;
        let sm = self.diags.sm();
        for &qid in &attempt.carried_bound_quals {
            let at = wr.get(qid).range.lo;
            let covered_by_child = attempt.covered.iter().any(|&(ck, w)| {
                w == qid && crate::written_keys::attempt_rows_cover(wr.subst_rows(ck), qid)
            });
            let covered_by_key = covered_by_child
                || attempt.key.is_some_and(|k| {
                    let sk = wr.subst_key(k);
                    matches!(sk.outcome, SubstOutcome::Failed | SubstOutcome::Rejected)
                        && if sk.kind == SubstKind::Deduction {
                            crate::written_keys::deduction_key_covers_occurrence(
                                wr,
                                sk.template,
                                sk.args,
                                wr.subst_rows(k),
                                wr.subst_delegations(k),
                                qid,
                            )
                        } else {
                            crate::written_keys::attempt_rows_cover(wr.subst_rows(k), qid)
                        }
                });
            if covered_by_key {
                continue;
            }
            let name = self.decl_name(attempt.owner);
            let key_claims_complete = attempt.key.is_some_and(|k| wr.subst_reached_accounted(k));
            let has_miss = wr
                .spec_misses()
                .iter()
                .any(|m| m.at == at && self.ast.first(m.spec) == owner_first);
            if key_claims_complete || !has_miss {
                let msg = if key_claims_complete {
                    format!(
                        "failed attempt bound qualifier {} of '{name}' has no covering row under complete key",
                        qid.index()
                    )
                } else {
                    format!(
                        "failed attempt bound qualifier {} of '{name}' has neither a covering keyed row nor a SpecMiss",
                        qid.index()
                    )
                };
                self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(at))
                    .arg(msg)
                    .emit(self.diags);
            }
        }
    }

    /// WP-4670 PR 5 (F7) & WP-4761 (F1/F8): independently verifies the
    /// by-construction fail-closed invariant on every still-dependent carry in
    /// a discarded attempt using only per-node `(node_id, bound, recorded)`
    /// counts—where `recorded` is counted directly from the row store
    /// (committed `WrittenRefs` rows and open committing `KeyScope` buffers)—
    /// and actual `WrittenRefs` (`subst_rows` / `spec_misses`), never
    /// consulting `recorded_lookups`, `charged_lookups`, or `kept_reached`.
    /// Sibling carries on one AST node share `node_id` and cannot excuse one
    /// another; only a strictly nested child node (`child.node_id > node_id`,
    /// pushed earlier in post-order) whose own carries verified against
    /// `WrittenRefs` reduces its parent's deficit.
    fn verify_carried_lookups(
        &self,
        attempt: &crate::written_keys::FailedAttemptCheck,
        owner_first: DeclId,
    ) {
        use kiln_ast::written_refs::{SubstKind, SubstOutcome};

        let checks = &attempt.carried_lookups;
        if checks.is_empty() {
            return;
        }
        let wr = &self.ast.written_refs;
        let sm = self.diags.sm();
        let key_claims_complete = attempt.key.is_some_and(|k| wr.subst_reached_accounted(k));
        // Post-order stack of `(node_id, verified_subtree_deficit)` for
        // strictly nested child nodes already verified against `WrittenRefs`.
        let mut verified_children: Vec<(u32, u32)> = Vec::new();
        let mut i = 0;
        while i < checks.len() {
            let node_id = checks[i].node_id;
            let mut end = i + 1;
            while end < checks.len() && checks[end].node_id == node_id {
                end += 1;
            }
            let mut child_deficit = 0u32;
            while verified_children.last().is_some_and(|&(cid, _)| cid > node_id) {
                let (_, d) = verified_children.pop().expect("non-empty");
                child_deficit = child_deficit.saturating_add(d);
            }
            let mut group_ok = true;
            let mut max_raw_deficit = 0u32;
            for check in &checks[i..end] {
                let raw_deficit = check.bound.saturating_sub(check.recorded);
                max_raw_deficit = max_raw_deficit.max(raw_deficit);
                let own_deficit = raw_deficit.saturating_sub(child_deficit);
                if own_deficit == 0 {
                    continue;
                }
                let covered_by_child = attempt.covered.iter().any(|&(ck, w)| {
                    w == check.entry
                        && crate::written_keys::attempt_rows_cover(wr.subst_rows(ck), check.entry)
                });
                let covered_by_key = covered_by_child
                    || attempt.key.is_some_and(|k| {
                        let sk = wr.subst_key(k);
                        matches!(sk.outcome, SubstOutcome::Failed | SubstOutcome::Rejected)
                            && if sk.kind == SubstKind::Deduction {
                                crate::written_keys::deduction_key_covers_occurrence(
                                    wr,
                                    sk.template,
                                    sk.args,
                                    wr.subst_rows(k),
                                    wr.subst_delegations(k),
                                    check.entry,
                                )
                            } else {
                                crate::written_keys::attempt_rows_cover(
                                    wr.subst_rows(k),
                                    check.entry,
                                )
                            }
                    });
                if covered_by_key {
                    continue;
                }
                let at = wr.get(check.entry).range.lo;
                let has_miss = wr
                    .spec_misses()
                    .iter()
                    .any(|m| m.at == at && self.ast.first(m.spec) == owner_first);
                if key_claims_complete || !has_miss {
                    group_ok = false;
                    let name = self.decl_name(attempt.owner);
                    let detail = if key_claims_complete {
                        "under complete key"
                    } else {
                        "with no covering row or SpecMiss"
                    };
                    let msg = format!(
                        "still-dependent carry occurrence {} of '{name}' had {own_deficit} own unrecorded bound lookup(s) ({} bound, {} recorded, {child_deficit} child-verified) {detail}",
                        check.entry.index(),
                        check.bound,
                        check.recorded,
                    );
                    self.diag(DiagId::drv_verify_written_refs, sm.spelling_loc(at))
                        .arg(msg)
                        .emit(self.diags);
                }
            }
            let push_deficit = if group_ok { max_raw_deficit } else { child_deficit };
            if push_deficit > 0 {
                verified_children.push((node_id, push_deficit));
            }
            i = end;
        }
    }

    /// Check 3: when every key of a written partial is complete, there
    /// must be no fallback miss at its template-id for a completed match.
    /// Rejected matches and other owners report misses at their actual
    /// lookup occurrences. A carriage gap can leave a miss for an omitted key.
    fn verify_partial_match_miss_consistency(&self) {
        use kiln_ast::written_refs::SubstKind;
        let wr = &self.ast.written_refs;
        if wr.spec_misses().is_empty() || !wr.subst_keys_complete() {
            return;
        }
        let mut all_complete = FxHashMap::<DeclId, bool>::default();
        for (id, _) in wr.subst_keys().filter(|(_, key)| key.kind == SubstKind::PartialMatch) {
            let decl = wr.subst_region_decl(&self.ast, id);
            let complete = wr.subst_reached_accounted(id);
            all_complete.entry(decl).and_modify(|all| *all &= complete).or_insert(complete);
        }
        for miss in wr.spec_misses() {
            if all_complete.get(&miss.spec) == Some(&true)
                && miss.at == self.ast.decls.get(miss.spec).loc()
            {
                let msg =
                    format!("partial {} has complete keys and a match miss", miss.spec.index());
                self.diag(DiagId::drv_verify_written_refs, miss.at).arg(msg).emit(self.diags);
            }
        }
    }

    /// Records a written label use (`goto l`, `&&l`, an `asm goto` label
    /// operand; spec/ast.md §18.4, WP-3688) at `range`, naming `label`
    /// (`None` when rejected outside a function, `UNRESOLVED`).
    pub fn note_written_label(&mut self, range: Span, label: Option<DeclId>) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let flags = if label.is_some() { 0 } else { REF_UNRESOLVED };
        let _ =
            self.push_written_ref(range, label, None, RefRole::Label, RefQualifier::NONE, flags);
    }

    /// Records a lambda capture's name `[x]` at `loc` naming `var`.
    pub(crate) fn note_written_capture(&mut self, loc: Loc, var: DeclId) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let hi = self.token_end(loc).unwrap_or(loc);
        let id = self.push_written_ref(
            Span::new(loc, hi),
            Some(var),
            None,
            RefRole::Expr,
            RefQualifier::NONE,
            0,
        );
        // The capture's lookup ran just now, after the parser left the
        // name (spec/ast.md §18.17.1).
        if let Some(id) = id {
            self.mark_written_ref_now(id);
        }
    }

    /// Overload resolution chose `d` (found as `found`) for the overload
    /// set `x`: patches the entry naming `x` (spec/ast.md §18.4).
    #[inline]
    pub(crate) fn resolve_written_ref(
        &mut self,
        x: ExprId,
        d: DeclId,
        found: Option<DeclId>,
        naming: Option<DeclId>,
    ) {
        if let Some(cap) = self.nttp_resolve.capture.last_mut()
            && self.inst.stack.len() == cap.inst_depth
            && (self.ast.written_refs.pending_for(x).is_some()
                || self.ast.written_refs.pattern_entry(PatternNode::Expr(x)).is_some())
        {
            cap.refs.push((x, d, found, naming));
            return;
        }
        if self.ast.written_refs.has_pending()
            && self.inst.stack.is_empty()
            && let Some(id) = self.ast.written_refs.resolve(x, d, found)
        {
            self.maybe_mark_would_be_dependent(id, x);
            self.finish_written_name_lookup(id, x);
        } else if self.ast.written_refs.has_spec_pending() {
            self.resolve_written_spec(x, Some(d), found, naming);
        }
    }

    /// Resolves a pending written-ref entry for `x` directly (used when
    /// committing a non-dependent default template argument's overload
    /// resolution even inside an outer instantiation frame, WP-3826, or after
    /// BMI import where `pending` is empty and the entry is linked through
    /// `PatternNode::Expr(x)`, WP-5035).
    pub(crate) fn resolve_pending_written_ref(
        &mut self,
        x: ExprId,
        d: DeclId,
        found: Option<DeclId>,
    ) {
        let id = if self.ast.written_refs.has_pending() {
            self.ast.written_refs.resolve(x, d, found)
        } else {
            None
        }
        .or_else(|| {
            let id = self.ast.written_refs.pattern_entry(PatternNode::Expr(x))?;
            let r = *self.ast.written_refs.get(id);
            if r.entity.is_some() {
                return None;
            }
            let flags = r.flags & !(REF_UNRESOLVED | REF_DEPENDENT);
            self.ast.written_refs.set_target(id, Some(d), found.filter(|&f| f != d), flags);
            Some(id)
        });
        if let Some(id) = id {
            self.maybe_mark_would_be_dependent(id, x);
            self.finish_written_name_lookup(id, x);
        }
    }

    /// The entry of the overloaded name `x` while it awaits resolution
    /// (one branch when nothing is pending).
    #[inline]
    pub(crate) fn pending_written_ref(&self, x: ExprId) -> Option<WrittenRefId> {
        if self.ast.written_refs.has_pending() && self.inst.stack.is_empty() {
            self.ast.written_refs.pending_for(x)
        } else {
            None
        }
    }

    /// Whether the rebuilt overload set `x` awaits resolution in an
    /// instantiation (stage 4) or in a key scope's substitution
    /// (spec/ast.md §18.14.3), with no specialization's row then: one
    /// branch when nothing is pending.
    #[inline]
    pub(crate) fn pending_written_spec(&self, x: ExprId) -> bool {
        self.ast.written_refs.has_spec_pending() && self.ast.written_refs.is_spec_pending(x)
    }

    /// The non-dependent call whose callee's entry is `w` failed: a name
    /// recorded `DEPENDENT` in a template pattern (where a callee is
    /// recorded before its call's arguments tell whether the call is
    /// dependent) is `UNRESOLVED`, as outside one (spec/ast.md §18.2).
    pub(crate) fn written_call_failed(&mut self, w: WrittenRefId) {
        let r = *self.ast.written_refs.get(w);
        if r.entity.is_none() && r.flags & REF_DEPENDENT != 0 {
            let flags = (r.flags & !REF_DEPENDENT) | REF_UNRESOLVED;
            self.ast.written_refs.set_target(w, None, None, flags);
        }
        self.settle_pending_udir_candidates(w);
    }

    /// The template call whose callee's entry is `w` is dependent: the
    /// candidate routes kept for it are not the row's (§18.16.7).
    pub(crate) fn written_call_dependent(&mut self, w: WrittenRefId) {
        if !self.written_walk_prov.pending_udir_candidates.is_empty() {
            self.written_walk_prov.pending_udir_candidates.remove(&w);
        }
    }

    /// Moves the candidate routes through using-directives kept for the
    /// template row `id` ([`Self::note_overload_walk`]) to the row once it
    /// is not `DEPENDENT` (§18.16.7, WP-5417).
    fn settle_pending_udir_candidates(&mut self, id: WrittenRefId) {
        if self.written_walk_prov.pending_udir_candidates.is_empty() {
            return;
        }
        let Some((name, routes, ok)) = self.written_walk_prov.pending_udir_candidates.remove(&id)
        else {
            return;
        };
        if self.ast.written_refs.get(id).flags & REF_DEPENDENT != 0 {
            return;
        }
        let flags = if ok { ROUTES_COMPLETE } else { 0 };
        let rs = self.ast.written_refs.intern_routes(&[name], &routes, flags);
        self.ast.written_refs.set_udir_candidates(id, rs);
    }

    /// The call whose callee's entry is `w` was resolved, after
    /// argument-dependent lookup saw `facts` (`None`: it was not
    /// performed): `how` becomes `Adl` or `Both` when it found the winner,
    /// the entry keeps the associated set (spec/ast.md §18.7.4), and an
    /// unqualified call records its looked-up names and lookup routes
    /// (§18.16, WP-3885).
    pub(crate) fn note_written_call_lookup(
        &mut self,
        w: WrittenRefId,
        named: ExprId,
        name: DeclName,
        facts: Option<&crate::overload::adl::AdlFacts>,
    ) {
        let mut r = *self.ast.written_refs.get(w);
        let failed_cands = if let Some(entity) = r.entity {
            if let Some(c) = self.take_written_name_candidate(named, entity) {
                self.set_written_udir(w, c.udir);
            }
            None
        } else {
            self.written_walk_prov.name_candidates.remove(&named)
        };
        if let Some(f) = facts
            && let Some((how, set)) = self.written_call_lookup(r.entity, r.found, f)
        {
            if let Some(how) = how {
                self.ast.written_refs.set_how(w, how);
                r.how = how;
                if how == RefLookup::Adl {
                    self.set_written_udir(w, WrittenUdir::default());
                }
            }
            self.ast.written_refs.set_adl(w, set);
        }
        if r.qualifier.link() == QualLink::None
            && r.flags & REF_MEMBER == 0
            && name != DeclName::EMPTY
        {
            let rs = if let Some(entity) = r.entity {
                if self.is_member_or_builtin_fn(entity) {
                    self.implicit_member_entry_routes(entity, r.found, name)
                } else if matches!(r.how, RefLookup::Adl | RefLookup::Both) {
                    let (routes, ord_ok) = if r.how == RefLookup::Both {
                        (
                            self.ast.written_refs.routes(w).to_vec(),
                            self.ast.written_refs.routes_complete(w),
                        )
                    } else {
                        (Vec::new(), true)
                    };
                    let winner_key = self.winner_lookup_key(entity);
                    let adl = facts
                        .map(|f| self.collect_adl_routes(name, winner_key, &f.assoc))
                        .unwrap_or_default();
                    self.intern_nonmember_routes(r.how, &[name], routes, ord_ok, adl)
                } else {
                    return;
                }
            } else {
                self.failed_written_call_routes(w, named, name, failed_cands.as_deref(), facts)
            };
            self.ast.written_refs.set_routes(w, rs);
        }
    }

    /// Records on the row `w` what the lookup of its call's name found
    /// before argument-dependent lookup, selected or not (spec/ast.md
    /// §18.13.11); nothing without `cands` (a class member's name).
    pub(crate) fn note_written_call_ordinary(
        &mut self,
        w: WrittenRefId,
        cands: Option<&[(DeclId, DeclId)]>,
    ) {
        let Some(cands) = cands else { return };
        let how = if self.ast.written_refs.get(w).qualifier.link() == QualLink::None {
            RefLookup::Unqualified
        } else {
            RefLookup::Qualified
        };
        let s = self.intern_cands(cands, how, 0);
        self.ast.written_refs.set_ordinary_candidates(w, s);
    }

    fn failed_written_call_routes(
        &mut self,
        w: WrittenRefId,
        named: ExprId,
        name: DeclName,
        cands: Option<&[WrittenNameCandidate]>,
        facts: Option<&crate::overload::adl::AdlFacts>,
    ) -> RouteSetId {
        let mut routes = Vec::new();
        let mut ord_ok = true;
        if self.ast.exprs.get(named).kind() == ExprKind::UnresolvedLookupExpr {
            let decls = self.ast.unresolved_decls(named);
            let mut seen_keys = FxHashSet::default();
            for d in decls {
                let target = self.ast.strip_shadow(d);
                let key = self.ast.first(target);
                if !seen_keys.insert(key) {
                    continue;
                }
                let kind = self.kind_of(target);
                if !(kind.is_function() || kind == DeclKind::FunctionTemplate)
                    || self.is_member_or_builtin_fn(target)
                {
                    continue;
                }
                let cand_routes = cands
                    .and_then(|list| list.iter().find(|c| c.decl == key))
                    .and_then(|c| c.routes)
                    .map(|rs| self.ast.written_refs.routes_of(rs))
                    .or_else(|| self.ast.written_refs.pattern_ord_routes(w, key));
                let Some(cand_routes) = cand_routes else {
                    ord_ok = false;
                    break;
                };
                for &rt in cand_routes {
                    if !routes.contains(&rt) {
                        routes.push(rt);
                    }
                }
            }
        } else {
            ord_ok = false;
        }
        if !ord_ok {
            return self.ast.written_refs.intern_routes(&[name], &[], 0);
        }
        if let Some(f) = facts {
            for rt in self.collect_all_adl_routes(name, &f.assoc) {
                if !routes.contains(&rt) {
                    routes.push(rt);
                }
            }
        }
        self.ast.written_refs.intern_routes(&[name], &routes, ROUTES_COMPLETE)
    }

    /// The name of an in-scope written reference to a non-member function.
    pub(crate) fn unqualified_function_name(&self, r: &WrittenRef, d: DeclId) -> Option<DeclName> {
        let kind = self.kind_of(d);
        if r.qualifier.link() != QualLink::None
            || r.flags & REF_MEMBER != 0
            || r.role != RefRole::Expr
            || !(kind.is_function() || kind == DeclKind::FunctionTemplate)
            || self.is_member_or_builtin_fn(d)
        {
            return None;
        }
        let name = self.ast.decls.get(self.winner_lookup_key(d)).name();
        (name != DeclName::EMPTY).then_some(name)
    }

    /// The name of an in-scope written reference to a namespace-scope
    /// anonymous-union member (WP-4290).
    fn unqualified_ns_anon_member_name(&self, r: &WrittenRef, d: DeclId) -> Option<DeclName> {
        if r.qualifier.link() != QualLink::None
            || r.flags & REF_MEMBER != 0
            || r.role != RefRole::Expr
            || !self.is_ns_anon_member(d)
        {
            return None;
        }
        let name = self.ast.decls.get(d).name();
        (name != DeclName::EMPTY).then_some(name)
    }

    /// Attaches ordinary routes to a direct name or to the selected
    /// function of an overload set. An unproven route is incomplete, even
    /// when the entity itself was resolved.
    fn note_function_name_routes(
        &mut self,
        id: WrittenRefId,
        x: ExprId,
        candidate: Option<WrittenNameCandidate>,
    ) {
        let r = *self.ast.written_refs.get(id);
        let Some(entity) = r.entity else { return };
        let Some(name) = self
            .unqualified_function_name(&r, entity)
            .or_else(|| self.unqualified_ns_anon_member_name(&r, entity))
        else {
            if r.role == RefRole::Expr
                && r.qualifier.link() == QualLink::None
                && r.flags & REF_MEMBER == 0
                && self.is_class_member_fn(entity)
                && self.ast.written_refs.route_set_id(id).is_none()
            {
                let name = self.ast.decls.get(self.winner_lookup_key(entity)).name();
                if name != DeclName::EMPTY {
                    let rs = self.implicit_member_entry_routes(entity, r.found, name);
                    self.ast.written_refs.set_routes(id, rs);
                }
            }
            return;
        };
        let key = self.winner_lookup_key(entity);
        let set = if self.ast.exprs.get(x).kind() == ExprKind::UnresolvedLookupExpr {
            candidate
                .and_then(|c| c.routes)
                .unwrap_or_else(|| self.pattern_function_name_routes(id, key, name))
        } else {
            let prov = self.written_walk_prov.exprs.remove(&x);
            if let Some(p) = prov.as_ref() {
                let udir = self.written_udir_from_walk(key, r.found.unwrap_or(entity), name, p);
                self.set_written_udir(id, udir);
            }
            let set = self.compute_ordinary_routes(name, entity, prov.as_ref());
            // A direct name: ordinary lookup found this declaration alone.
            if r.flags & REF_DEPENDENT == 0 && prov.is_some() {
                let cands = self.udir_routes_of(set);
                self.ast.written_refs.set_udir_candidates(id, cands);
            }
            set
        };
        self.ast.written_refs.set_routes(id, set);
    }

    pub(crate) fn ule_has_multiple_function_templates(&self, ule: ExprId) -> bool {
        if self.ast.exprs.get(ule).kind() != ExprKind::UnresolvedLookupExpr {
            return false;
        }
        let mut first_key: Option<DeclId> = None;
        for d in self.ast.unresolved_decls(ule) {
            let target = self.ast.strip_shadow(d);
            if self.kind_of(target) != DeclKind::FunctionTemplate {
                continue;
            }
            let key = self.ast.first(target);
            match first_key {
                None => first_key = Some(key),
                Some(prev) if prev != key => return true,
                Some(_) => {}
            }
        }
        false
    }

    /// Whether `expr` (possibly parenthesized and under `&`) is an
    /// early-resolved function template-id whose original overload set has
    /// more than one function template and can therefore retarget under
    /// `[over.over]` (WP-5027).
    pub(crate) fn is_retargetable_template_id(&self, expr: ExprId) -> bool {
        let x = self.addr_operand(expr);
        let ule = if self.ast.exprs.get(x).kind() == ExprKind::UnresolvedLookupExpr
            && self.ast.templates.expr_targs.get(x).is_some()
        {
            Some(x)
        } else {
            self.ovl.template_id_refs.get(&x).copied()
        };
        ule.is_some_and(|u| self.ule_has_multiple_function_templates(u))
    }

    /// Returns the cached primary `WrittenRefId` for early-resolved template-id
    /// expression `early` (keyed by its underlying `UnresolvedLookupExpr`),
    /// checking `early_tid_entries` and `unconfirmed_tid_routes` first and
    /// falling back to a single `find_entry_with_entity` scan when `search_all`
    /// is true (WP-5027).
    pub(crate) fn cached_primary_written_ref_for_early_tid(
        &mut self,
        early: ExprId,
        old: DeclId,
        search_all: bool,
    ) -> Option<WrittenRefId> {
        let lo = self.ast.exprs.get(early).loc();
        let ule = self.ovl.template_id_refs.get(&early).copied();
        let cache_key = ule.unwrap_or(early);
        if let Some(&cached) = self.written_walk_prov.early_tid_entries.get(&cache_key) {
            match cached {
                None => return None,
                Some(id) if id.index() < self.ast.written_refs.len() => {
                    let r = self.ast.written_refs.get(id);
                    if r.range.lo == lo || self.ast.written_refs.name_lo(id) == lo {
                        return Some(id);
                    }
                }
                Some(_) => {}
            }
        }
        if let Some(id) =
            ule.and_then(|u| self.written_walk_prov.unconfirmed_tid_routes.get(&u).copied())
            && id.index() < self.ast.written_refs.len()
            && self.ast.written_refs.get(id).entity == Some(old)
        {
            self.written_walk_prov.early_tid_entries.insert(cache_key, Some(id));
            return Some(id);
        }
        if search_all {
            let found = self.ast.written_refs.find_entry_with_entity(lo, old);
            self.written_walk_prov.early_tid_entries.insert(cache_key, found);
            return found;
        }
        None
    }

    fn find_written_name_candidate(
        &mut self,
        x: ExprId,
        entity: DeclId,
        keep: bool,
    ) -> Option<WrittenNameCandidate> {
        let key = self.winner_lookup_key(entity);
        if keep {
            self.written_walk_prov.name_candidates.get(&x)?.iter().copied().find(|c| c.decl == key)
        } else {
            self.written_walk_prov.name_candidates.remove(&x)?.into_iter().find(|c| c.decl == key)
        }
    }

    fn take_written_name_candidate(
        &mut self,
        x: ExprId,
        entity: DeclId,
    ) -> Option<WrittenNameCandidate> {
        self.find_written_name_candidate(x, entity, false)
    }

    fn qualified_written_udir(
        &mut self,
        r: &WrittenRef,
        x: ExprId,
        keep: bool,
    ) -> Option<WrittenUdir> {
        if r.qualifier.link() == QualLink::None {
            return None;
        }
        let entity = r.entity?;
        let p = self.written_walk_prov.exprs.remove(&x)?;
        let key = self.winner_lookup_key(entity);
        let name = self.ast.decls.get(key).name();
        let udir = self.written_udir_from_walk(key, r.found.unwrap_or(entity), name, &p);
        if keep {
            self.written_walk_prov.exprs.insert(x, p);
        }
        Some(udir)
    }

    fn take_qualified_written_udir(&mut self, r: &WrittenRef, x: ExprId) -> Option<WrittenUdir> {
        self.qualified_written_udir(r, x, false)
    }

    /// Confirms an early-resolved overloaded template-id inside a template body
    /// once a non-dependent use fixes its target at parse time, promoting its
    /// fail-closed route set to the proven ordinary routes captured at its
    /// original lookup (WP-4964).
    pub(crate) fn confirm_written_template_id_routes(&mut self, e: ExprId) {
        if !self.records_written_refs()
            || self.ovl.template_id_refs.is_empty()
            || !self.is_retargetable_template_id(e)
        {
            return;
        }
        if let Some(cap) = self.nttp_resolve.capture.last_mut()
            && cap.capture_repoints
            && self.inst.stack.len() == cap.inst_depth
        {
            cap.confirms.push(e);
            return;
        }
        if !self.inst.stack.is_empty() {
            return;
        }
        self.confirm_primary_written_template_id_routes(e);
    }

    /// Confirms the primary entry's routes for an early-resolved template-id
    /// directly (also used when committing a non-dependent default template
    /// argument inside an outer instantiation frame, WP-5027).
    pub(crate) fn confirm_primary_written_template_id_routes(&mut self, e: ExprId) {
        if !self.records_written_refs() || self.ovl.template_id_refs.is_empty() {
            return;
        }
        let early = self.addr_operand(e);
        let Some(&ule) = self.ovl.template_id_refs.get(&early) else { return };
        let id = if let Some(id) = self.written_walk_prov.unconfirmed_tid_routes.remove(&ule) {
            self.written_walk_prov.early_tid_entries.insert(ule, Some(id));
            id
        } else {
            let Target::Decl(old, _) = self.written_target(early) else { return };
            let Some(id) = self.cached_primary_written_ref_for_early_tid(early, old, true) else {
                return;
            };
            if self.ast.written_refs.routes_complete(id) {
                return;
            }
            id
        };
        let r = *self.ast.written_refs.get(id);
        if r.flags & REF_DEPENDENT != 0 {
            return;
        }
        let Some(entity) = r.entity else { return };
        let Some(name) = self.unqualified_function_name(&r, entity) else { return };
        if let Some(c) = self.find_written_name_candidate(ule, entity, true) {
            self.set_written_udir(id, c.udir);
            if let Some(rs) = c.routes {
                self.ast.written_refs.set_routes(id, rs);
            }
        } else {
            let udir_key = self.ast.first(self.ast.strip_shadow(r.found.unwrap_or(entity)));
            let terminal = self.ast.written_refs.pattern_udir(id, udir_key);
            self.ast.written_refs.set_using_directive(id, terminal);
            let key = self.winner_lookup_key(entity);
            let rs = self.pattern_function_name_routes(id, key, name);
            self.ast.written_refs.set_routes(id, rs);
        }
    }

    fn finish_written_name_lookup(&mut self, id: WrittenRefId, x: ExprId) {
        self.settle_pending_udir_candidates(id);
        let r = *self.ast.written_refs.get(id);
        let candidate = r.entity.and_then(|d| self.take_written_name_candidate(x, d));
        let udir =
            candidate.as_ref().map(|c| c.udir).or_else(|| self.take_qualified_written_udir(&r, x));
        let udir = udir.or_else(|| {
            let d = r.entity?;
            if self.ast.exprs.get(x).kind() != ExprKind::UnresolvedLookupExpr
                || self.ast.written_refs.pattern_entry(PatternNode::Expr(x)) != Some(id)
            {
                return None;
            }
            // After PCH/BMI restore `written_walk_prov` is empty; carry
            // the pattern's using-directive provenance instead of re-walking
            // in the importer's current scope (WP-5035).
            let udir_key = self.ast.first(self.ast.strip_shadow(r.found.unwrap_or(d)));
            let terminal = self.ast.written_refs.pattern_udir(id, udir_key);
            let path = self.ast.written_refs.pattern_udir_path_status(id, udir_key);
            Some(WrittenUdir { terminal, path })
        });
        self.fill_written_provenance_with_udir(id, udir);
        self.note_forwarded_member_routes(id, self.peel_written_expr(x));
        self.note_function_name_routes(id, x, candidate);
    }

    /// Reuses the pattern name's ordinary lookup for the selected
    /// specialization or substitution. New lookup cannot supply this evidence.
    pub(crate) fn pattern_function_name_routes(
        &mut self,
        id: WrittenRefId,
        key: DeclId,
        name: DeclName,
    ) -> RouteSetId {
        match self.ast.written_refs.pattern_ord_routes(id, key) {
            Some(routes) => {
                let routes = routes.to_vec();
                self.ast.written_refs.intern_routes(&[name], &routes, ROUTES_COMPLETE)
            }
            None => self.ast.written_refs.intern_routes(&[name], &[], 0),
        }
    }

    /// Enters a construct whose expressions a type that can be mangled may
    /// hold (spec/ast.md §18.12.8, WP-5114): a decl-specifier-seq, a
    /// declarator, a type-id, a `decltype` or `typeof` operand, a template
    /// argument list, a template head, a noexcept-specifier, a
    /// requires-clause. Paired with [`Sema::leave_mangled_type`].
    pub fn enter_mangled_type(&mut self) {
        self.mangled_types += 1;
    }

    /// Leaves the construct [`Sema::enter_mangled_type`] entered.
    pub fn leave_mangled_type(&mut self) {
        self.mangled_types = self.mangled_types.saturating_sub(1);
    }

    /// Enters a region that starts the position record again (spec/ast.md
    /// §18.12.8): `unmangled` for a function body with its
    /// ctor-initializer, or a default member initializer, whose positions no
    /// mangled type holds; else a class's member-specification, whose
    /// positions are not known to be unmangled (fail closed). A function
    /// body inside a mangled type (a lambda in a `decltype` operand) is a
    /// held region, sticky through every region nested in it (a local
    /// class's member-specification and member bodies there). Returns what
    /// [`Sema::leave_mangle_region`] restores.
    pub fn enter_mangle_region(&mut self, unmangled: bool) -> (u32, bool, bool) {
        let saved = (self.mangled_types, self.unmangled_region, self.held_region);
        if unmangled && self.mangled_types != 0 {
            self.held_region = true;
        } else {
            self.mangled_types = 0;
            self.unmangled_region = unmangled;
        }
        saved
    }

    /// Leaves the region [`Sema::enter_mangle_region`] entered.
    pub fn leave_mangle_region(&mut self, saved: (u32, bool, bool)) {
        (self.mangled_types, self.unmangled_region, self.held_region) = saved;
    }

    /// Records, for the dependent call of `callee` just formed at parse
    /// time, whether a type that can be mangled holds it (spec/ast.md
    /// §18.12.8, WP-5114): held unless the parser is in a region no
    /// mangled type holds and outside every construct one may hold.
    fn note_written_dependent_call(&mut self, callee: ExprId, args: &[ExprId], call: ExprId) {
        if !self.inst.stack.is_empty() {
            return;
        }
        let c = self.written_target_peeled(self.addr_operand(callee));
        let Some(w) = self.ast.written_refs.pattern_entry(PatternNode::Expr(c)) else {
            return;
        };
        let r = self.ast.written_refs.get(w);
        if r.flags & REF_DEPENDENT == 0 || r.entity.is_some() {
            return;
        }
        let held = self.held_region || self.mangled_types != 0 || !self.unmangled_region;
        let reach = self.ast.written_refs.subst_keys_on().then(|| {
            if r.qualifier.link() != QualLink::None || r.flags & REF_MEMBER != 0 {
                AdlReach::None
            } else {
                self.written_call_adl_reach(callee, args, call)
            }
        });
        self.ast.written_refs.note_dependent_call(w, held, reach);
    }

    /// ADL requires an unparenthesized unqualified-id ([basic.lookup.argdep]).
    /// Test the written callee's shape and use the finished callee's ordinary
    /// lookup gate when call formation turned a direct reference into a set.
    fn written_call_adl_reach(&self, callee: ExprId, args: &[ExprId], call: ExprId) -> AdlReach {
        let exprs = &self.ast.exprs;
        if args.is_empty()
            || !matches!(
                exprs.get(callee).kind(),
                ExprKind::UnresolvedLookupExpr | ExprKind::DeclRefExpr
            )
            || exprs.get(call).kind() != ExprKind::CallExpr
        {
            return AdlReach::None;
        }
        let n = exprs.get(exprs.callee(call));
        if n.kind() != ExprKind::UnresolvedLookupExpr || n.aux() == 0 {
            return AdlReach::None;
        }
        // Count only written arguments. Use the dependent call's rebuilt
        // braced lists, which retain nested initializer clauses.
        let rebuilt = self.ast.lists.iter::<ExprId>(exprs.call_args(call));
        if args.iter().zip(rebuilt).any(|(&written, arg)| {
            let e = if exprs.get(written).kind() == ExprKind::InitListExpr { arg } else { written };
            self.written_adl_arg_dependent(e)
        }) {
            AdlReach::Dependent
        } else {
            AdlReach::Fixed
        }
    }

    fn written_adl_arg_dependent(&self, e: ExprId) -> bool {
        let exprs = &self.ast.exprs;
        let n = exprs.get(e);
        // A pack expansion can also change the argument count while its
        // pattern has a fixed type.
        self.expr_is_type_dependent(e)
            || self.ast.types.is_dependent(n.ty())
            || n.kind() == ExprKind::PackExpansionExpr
            || n.kind() == ExprKind::InitListExpr
                && self
                    .ast
                    .lists
                    .iter::<ExprId>(exprs.init_list_inits(e))
                    .any(|item| self.written_adl_arg_dependent(item))
    }

    /// Computes and interns the route set for a direct (non-overloaded)
    /// unqualified call (`act_on_call`, WP-3885, WP-4789) when recording is on.
    pub(crate) fn note_written_direct_call(
        &mut self,
        callee: ExprId,
        args: &[ExprId],
        call: ExprId,
    ) {
        if !self.records_written_refs() {
            return;
        }
        self.note_written_dependent_call(callee, args, call);
        if !self.inst.stack.is_empty() {
            let c = self.written_target_peeled(callee);
            let n = *self.ast.exprs.get(c);
            if !matches!(n.kind(), ExprKind::DeclRefExpr | ExprKind::MemberExpr) {
                return;
            }
            let d = self.ast.exprs.decl(c);
            if !self.kind_of(d).is_function() || !self.is_member_or_builtin_fn(d) {
                return;
            }
            let name = self.ast.decls.get(self.winner_lookup_key(d)).name();
            if name == DeclName::EMPTY {
                return;
            }
            let spec = self.ast.written_refs.take_spec_last(c);
            let key = self.ast.written_refs.take_subst_last(c);
            if spec.is_some() || key.is_some() {
                self.attach_implicit_member_spec_routes(spec, key, name);
            }
            return;
        }
        let c = self.ignore_parens(callee);
        let ord_prov = self.written_walk_prov.exprs.remove(&c);
        let n = *self.ast.exprs.get(c);
        if !matches!(n.kind(), ExprKind::DeclRefExpr | ExprKind::MemberExpr) {
            return;
        }
        let d = self.ast.exprs.decl(c);
        if !self.kind_of(d).is_function() {
            return;
        }
        let loc = n.loc();
        let Some(id) = self.ast.written_refs.last_entry_at(loc) else { return };
        if self.ast.written_refs.route_set_id(id).is_some() {
            return;
        }
        let r = *self.ast.written_refs.get(id);
        if r.qualifier.link() != QualLink::None
            || r.flags & REF_MEMBER != 0
            || r.role != RefRole::Expr
        {
            return;
        }
        let Some(entity) = r.entity else { return };
        if self.ast.first(entity) != self.ast.first(d) {
            return;
        }
        let key = self.winner_lookup_key(entity);
        let name = self.ast.decls.get(key).name();
        if name == DeclName::EMPTY {
            return;
        }
        if let Some(p) = ord_prov.as_ref() {
            let udir = self.written_udir_from_walk(key, r.found.unwrap_or(entity), name, p);
            self.set_written_udir(id, udir);
        }
        let rs = if self.is_member_or_builtin_fn(entity) {
            self.implicit_member_entry_routes(entity, r.found, name)
        } else {
            self.compute_ordinary_routes(name, entity, ord_prov.as_ref())
        };
        self.ast.written_refs.set_routes(id, rs);
    }

    /// True when unqualified member lookup of `entity` (found as `found`) in
    /// the current enclosing class scope(s) cannot be affected by a dependent
    /// base (`[class.member.lookup]/2`, `[basic.lookup.unqual]`, WP-4789,
    /// WP-5028).
    fn implicit_member_lookup_final(&self, entity: DeclId, found: Option<DeclId>) -> bool {
        let seen = found.unwrap_or(entity);
        let parent = self.ast.semantic_parent(seen);
        let not_unresolved_using =
            self.kind_of(self.ast.strip_shadow(entity)) != DeclKind::UnresolvedUsingValue;
        let mut cur = match self.this_class().map(|(_, c)| c) {
            Some(tc) if !self.encloses(tc, self.ctx) => Some(tc),
            _ => Some(self.ctx),
        };
        for _ in 0..64 {
            let Some(c) = cur else { return true };
            if crate::overload::adl::is_class_kind(self.kind_of(c)) {
                let def = self.ast.definition(c).unwrap_or(c);
                if !self.member_lookup_final(def, &[entity], &[seen]) {
                    return false;
                }
                // Unqualified lookup stops at the first enclosing class whose
                // lookup (own members or non-dependent bases) finds `seen`.
                // `member_lookup_final` already ensured `def` either has no
                // dependent base at all or declares `seen` directly (not via
                // an unresolved using-declaration), so matching `def` or a
                // base of `def` cannot bypass any dependent base.
                if not_unresolved_using
                    && parent.is_some_and(|p| {
                        self.ast.first(p) == self.ast.first(def)
                            || crate::conv::bases::is_derived_from(self, def, p)
                    })
                {
                    return true;
                }
            }
            cur = self.ast.decls.get(c).ctx();
        }
        false
    }

    /// True when any enclosing class context has a dependent base (used for
    /// failed entry-row implicit-`this` calls in a template body).
    pub(crate) fn has_enclosing_dependent_base(&self) -> bool {
        let mut cur = self.this_class().map(|(_, c)| c).or(Some(self.ctx));
        for _ in 0..64 {
            let Some(c) = cur else { break };
            if crate::overload::adl::is_class_kind(self.kind_of(c)) {
                let def = self.ast.definition(c).unwrap_or(c);
                if self.has_dependent_bases_in(def, 0) {
                    return true;
                }
            }
            cur = self.ast.decls.get(c).ctx();
        }
        false
    }

    /// Route set for an entry-row unqualified implicit-`this` member call or
    /// built-in call (WP-4789): `Complete` (`routes=none`) when final,
    /// `Incomplete` when a dependent base could affect member lookup.
    pub(crate) fn implicit_member_entry_routes(
        &mut self,
        entity: DeclId,
        found: Option<DeclId>,
        name: DeclName,
    ) -> RouteSetId {
        if self.ast.decls.builtin_id(entity).is_some()
            || self.implicit_member_lookup_final(entity, found)
        {
            self.intern_empty_complete_routes(&[name])
        } else {
            self.ast.written_refs.intern_routes(&[name], &[], 0)
        }
    }

    /// Route set for a pattern-row (`SpecRef` / `SubstRef`) unqualified
    /// implicit-`this` member call (WP-4789): `Complete` (`routes=none`) only
    /// when definition-time lookup found a final class-member set with no
    /// dependent-base, unresolved-using, or ADL uncertainty; otherwise
    /// `Incomplete`.
    pub(crate) fn implicit_member_pattern_routes(
        &mut self,
        entry: WrittenRefId,
        name: DeclName,
    ) -> RouteSetId {
        let complete = self.ast.written_refs.found_at_definition(entry).is_some_and(|set| {
            !set.decls.is_empty()
                && !set.dependent_base()
                && !set.unresolved_using()
                && !set.adl()
                && set.decls.iter().all(|fd| self.is_member_or_builtin_fn(fd.decl))
        });
        let flags = if complete { ROUTES_COMPLETE } else { 0 };
        self.ast.written_refs.intern_routes(&[name], &[], flags)
    }

    /// The ordinary routes of a direct function name from its original
    /// lookup, including the empty complete set for a member or builtin call.
    fn compute_ordinary_routes(
        &mut self,
        name: DeclName,
        entity: DeclId,
        prov: Option<&WalkProvenance>,
    ) -> RouteSetId {
        if self.is_member_or_builtin_fn(entity) {
            return self.intern_empty_complete_routes(&[name]);
        }
        let winner_key = self.winner_lookup_key(entity);
        let (routes, ok) = prov.map_or((Vec::new(), false), |p| {
            self.collect_ordinary_routes_from_walk(winner_key, name, p)
        });
        self.intern_nonmember_routes(RefLookup::Unqualified, &[name], routes, ok, Vec::new())
    }

    /// The canonical lookup key for selected function `entity`: its
    /// `FunctionTemplate` when `entity` is a specialization, else its first
    /// declaration (WP-3885).
    pub(crate) fn winner_lookup_key(&self, entity: DeclId) -> DeclId {
        if let Some((_, info)) = self.ast.spec_info(entity) {
            self.ast.first(info.template)
        } else {
            self.ast.first(entity)
        }
    }

    /// True when `e` is a non-builtin class member function (or member function
    /// template): `CXXMethod`/`CXXConstructor`/`CXXDestructor`/`CXXConversion`,
    /// or a function/function-template whose enclosing context is a class.
    pub(crate) fn is_class_member_fn(&self, e: DeclId) -> bool {
        if self.ast.decls.builtin_id(e).is_some() {
            return false;
        }
        let k = self.kind_of(e);
        matches!(
            k,
            DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
        ) || ((k.is_function() || k == DeclKind::FunctionTemplate)
            && self
                .ast
                .decls
                .get(e)
                .ctx()
                .is_some_and(|c| crate::overload::adl::is_class_kind(self.kind_of(c))))
    }

    /// True when `e` is a class member function or compiler built-in (whose
    /// route set is empty + `ROUTES_COMPLETE` per C1).
    pub(crate) fn is_member_or_builtin_fn(&self, e: DeclId) -> bool {
        if self.ast.decls.builtin_id(e).is_some() {
            return true;
        }
        if self.is_ns_anon_member(e) {
            return false;
        }
        matches!(
            self.kind_of(e),
            DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
        ) || self
            .ast
            .decls
            .get(e)
            .ctx()
            .is_some_and(|c| crate::overload::adl::is_class_kind(self.kind_of(c)))
    }

    /// The looked-up names of operator `written_op` (`[over.match.oper]/3.4`,
    /// spec/ast.md §18.16, WP-3885).
    pub(crate) fn oper_lookup_names(&self, written_op: OO, is_binary: bool) -> Vec<DeclName> {
        let mut names = vec![DeclName::operator(written_op)];
        if is_binary
            && self.std >= kiln_lex::Std::Cxx20
            && let Some(rew) = crate::overload::oper::rewritten_of(written_op)
        {
            names.push(DeclName::operator(rew));
        }
        names
    }

    /// Unwraps an `IndirectField` to its leaf `Field`, leaving other declarations unchanged.
    fn unwrap_indirect_field(&self, d: DeclId) -> DeclId {
        self.ast.indirect_field_leaf(d).unwrap_or(d)
    }

    /// True when `d` is an `IndirectField` injected for a namespace-scope
    /// anonymous union (or nested anonymous record inside one).
    pub(crate) fn is_ns_anon_indirect(&self, d: DeclId) -> bool {
        self.ast.indirect_field_leaf(d).is_some_and(|leaf| self.is_ns_anon_member(leaf))
    }

    /// True when `d` is a non-static data member declared inside a
    /// namespace-scope anonymous union (or nested anonymous record inside one).
    pub(crate) fn is_ns_anon_member(&self, d: DeclId) -> bool {
        self.kind_of(d) == DeclKind::Field
            && self.ast.decls.get(d).ctx().is_some_and(|c| self.ast.is_anonymous_record(c))
            && self.in_namespace_scope(d)
    }

    /// The declaration whose context a route walk starts from: tag and
    /// class-template redeclarations (`struct L::C {}` defining `L::v1::C`)
    /// use `first(d)`, so routes keep the entity's owning inline namespace
    /// even though `Decl::ctx()` keeps `L` (WP-4235).
    fn route_start(&self, d: DeclId) -> DeclId {
        match self.kind_of(d) {
            DeclKind::CXXRecord
            | DeclKind::Enum
            | DeclKind::ClassTemplate
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => self.ast.first(d),
            _ => d,
        }
    }

    /// The innermost enclosing namespace (or translation unit) of `d`,
    /// skipping transparent contexts (`extern "C"`, `export`, unscoped
    /// enumerations) and enclosing anonymous unions/structs, together with
    /// those anonymous records ordered from outermost to innermost.
    fn enclosing_ns_and_anon_steps(&self, d: DeclId) -> Option<(DeclId, Vec<DeclId>)> {
        let mut anon = Vec::new();
        let mut cur = self.ast.decls.get(self.route_start(d)).ctx();
        for _ in 0..64 {
            let c = cur?;
            if self.ast.is_transparent(c) {
                cur = self.ast.decls.get(c).ctx();
                continue;
            }
            if self.ast.is_anonymous_record(c) {
                anon.push(self.ast.primary_context(c));
                cur = self.ast.decls.get(c).ctx();
                continue;
            }
            if matches!(self.kind_of(c), DeclKind::Namespace | DeclKind::TranslationUnit) {
                anon.reverse();
                return Some((self.ast.first(c), anon));
            }
            return None;
        }
        None
    }

    /// The innermost enclosing namespace (or translation unit) of `d`,
    /// skipping transparent contexts (`extern "C"`, `export`).
    /// For tag and class-template redeclarations (`struct L::C {}` defining
    /// `L::v1::C`), follows `first(d)` so routes preserve the entity's owning
    /// inline namespace even though `Decl::ctx()` keeps `L` (WP-4235).
    fn enclosing_ns_of(&self, d: DeclId) -> Option<DeclId> {
        let mut cur = self.ast.decls.get(self.route_start(d)).ctx();
        for _ in 0..64 {
            let c = cur?;
            if self.ast.is_transparent(c) {
                cur = self.ast.decls.get(c).ctx();
                continue;
            }
            return matches!(self.kind_of(c), DeclKind::Namespace | DeclKind::TranslationUnit)
                .then(|| self.ast.first(c));
        }
        None
    }

    /// Visible raw ordinary declarations of `name` directly in namespace/TU
    /// `scope` (O(1) table lookup, no scope walk; WP-3885).
    pub(crate) fn namespace_scope_raws(&self, scope: DeclId, name: DeclName) -> Vec<DeclId> {
        self.ast
            .lookup_local(scope, name)
            .iter_ordinary()
            .filter_map(|raw| {
                if self.ast.decls.hidden_shadow(raw).is_some() {
                    return None;
                }
                self.module_visible_redecl(raw)
            })
            .collect()
    }

    /// All ordinary-lookup routes for `winner_key` from walk provenance `p`
    /// and pre-fetched `own_raws` (preserving visible redeclarations and
    /// `UsingShadow`s without first-wins; C2, WP-3885).
    pub(crate) fn collect_ordinary_routes_with_raws(
        &mut self,
        winner_key: DeclId,
        p: &WalkProvenance,
        own_raws: &[DeclId],
    ) -> (Vec<Route>, bool) {
        self.collect_ordinary_routes_for_keys(p, own_raws, |key| key == winner_key)
    }

    /// Shares the direct and directive route construction between a
    /// selected function and a namespace lookup's whole candidate set.
    fn collect_ordinary_routes_for_keys(
        &mut self,
        p: &WalkProvenance,
        own_raws: &[DeclId],
        matches: impl Fn(DeclId) -> bool,
    ) -> (Vec<Route>, bool) {
        if p.in_class {
            return (Vec::new(), false);
        }
        let Some(scope) = p.scope else {
            return (Vec::new(), true);
        };
        let scope = self.ast.first(scope);
        let mut routes = Vec::new();
        let mut ok = true;
        for &raw in own_raws {
            if matches(self.ast.first(self.unwrap_indirect_field(self.ast.strip_shadow(raw)))) {
                let found = self.unwrap_indirect_field(raw);
                let rt = Route {
                    found,
                    kind: RouteKind::Ordinary { scope, udir: None, path: QualPath::EMPTY },
                };
                if !routes.contains(&rt) {
                    routes.push(rt);
                }
            }
        }
        ok &= self.record_ordinary_inline_paths(scope, p.in_block, &mut routes);
        self.collect_ordinary_udir_routes(scope, p, &mut routes, &mut ok, matches);
        (routes, ok)
    }

    /// All ordinary-lookup routes for `winner_key` from walk provenance `p`
    /// (preserving visible redeclarations and `UsingShadow`s without
    /// first-wins; C2, WP-3885). Reads namespace/TU own declarations directly
    /// from `ast.lookup_local(scope, name)` with zero intermediate allocation.
    /// Returns `(routes, ok)` where `ok == false` signals fail-closed.
    pub(crate) fn collect_ordinary_routes_from_walk(
        &mut self,
        winner_key: DeclId,
        name: DeclName,
        p: &WalkProvenance,
    ) -> (Vec<Route>, bool) {
        self.collect_matching_ordinary_routes(name, p, |key| key == winner_key)
    }

    fn collect_matching_ordinary_routes(
        &mut self,
        name: DeclName,
        p: &WalkProvenance,
        matches: impl Fn(DeclId) -> bool,
    ) -> (Vec<Route>, bool) {
        if p.in_class {
            return (Vec::new(), false);
        }
        let Some(scope_raw) = p.scope else {
            return (Vec::new(), true);
        };
        let scope = self.ast.first(scope_raw);
        let mut routes = Vec::new();
        let mut ok = true;
        if p.in_block {
            for &raw in &p.block_raws {
                if matches(self.ast.first(self.unwrap_indirect_field(self.ast.strip_shadow(raw)))) {
                    let found = self.unwrap_indirect_field(raw);
                    let rt = Route {
                        found,
                        kind: RouteKind::Ordinary { scope, udir: None, path: QualPath::EMPTY },
                    };
                    if !routes.contains(&rt) {
                        routes.push(rt);
                    }
                }
            }
        } else {
            for raw in self.ast.lookup_local(scope_raw, name).iter_ordinary() {
                if self.ast.decls.hidden_shadow(raw).is_some() {
                    continue;
                }
                if !matches(self.ast.first(self.unwrap_indirect_field(self.ast.strip_shadow(raw))))
                {
                    continue;
                }
                let Some(raw) = self.module_visible_redecl(raw) else { continue };
                let found = self.unwrap_indirect_field(raw);
                let rt = Route {
                    found,
                    kind: RouteKind::Ordinary { scope, udir: None, path: QualPath::EMPTY },
                };
                if !routes.contains(&rt) {
                    routes.push(rt);
                }
            }
        }
        ok &= self.record_ordinary_inline_paths(scope, p.in_block, &mut routes);
        self.collect_ordinary_udir_routes(scope, p, &mut routes, &mut ok, matches);
        (routes, ok)
    }

    /// The direct namespace table also contains entries projected through
    /// inline namespaces and anonymous unions. Keep their proven paths.
    fn record_ordinary_inline_paths(
        &mut self,
        scope: DeclId,
        in_block: bool,
        routes: &mut [Route],
    ) -> bool {
        if in_block {
            return true;
        }
        let has_inline = !self.ast.lookup.inline_children(scope).is_empty();
        for route in routes {
            if !has_inline && !self.is_ns_anon_member(route.found) {
                continue;
            }
            let Some((owner, anon_steps)) = self.enclosing_ns_and_anon_steps(route.found) else {
                return false;
            };
            let Some(mut steps) = self.namespace_route_steps(Some(scope), &[], owner) else {
                return false;
            };
            steps.extend(anon_steps.into_iter().map(QualStep::AnonRecord));
            let path = self.ast.written_refs.intern_qual_steps(&steps);
            route.kind = RouteKind::Ordinary { scope, udir: None, path };
        }
        true
    }

    /// The routes through using-directives of every declaration that an
    /// unqualified lookup returned for a non-dependent call, operator or
    /// literal operator (spec/ast.md §18.16.7, WP-5417): one walk per
    /// looked-up name, with what it found. The set is complete when every
    /// directive path of each walk was proved. A walk that stopped where no
    /// nominated namespace contributed a declaration adds no route, so the
    /// usual row costs one interning of an empty set.
    pub(crate) fn udir_candidate_routes(
        &mut self,
        names: &[DeclName],
        walks: &[(&WalkProvenance, &[DeclId])],
    ) -> RouteSetId {
        let (routes, ok) = self.udir_candidate_route_list(walks);
        let flags = if ok { ROUTES_COMPLETE } else { 0 };
        self.ast.written_refs.intern_routes(names, &routes, flags)
    }

    /// The routes of [`Self::udir_candidate_routes`], and whether they are
    /// complete, before interning.
    fn udir_candidate_route_list(
        &mut self,
        walks: &[(&WalkProvenance, &[DeclId])],
    ) -> (Vec<Route>, bool) {
        let mut routes = Vec::new();
        let mut ok = true;
        for &(p, found) in walks {
            if p.udirs.is_empty() {
                continue;
            }
            let Some(scope) = p.scope.filter(|_| !p.in_class) else {
                ok = false;
                continue;
            };
            let keys: FxHashSet<DeclId> = found
                .iter()
                .map(|&d| self.ast.first(self.unwrap_indirect_field(self.ast.strip_shadow(d))))
                .collect();
            let stop = self.ast.first(scope);
            self.collect_ordinary_udir_routes(stop, p, &mut routes, &mut ok, |k| keys.contains(&k));
        }
        (routes, ok)
    }

    /// The names and routes of route sets `a` and `b`, complete when both
    /// are (spec/ast.md §18.16.7, WP-5417).
    pub(crate) fn union_route_sets(&mut self, a: RouteSetId, b: RouteSetId) -> RouteSetId {
        if a == b {
            return a;
        }
        let refs = &self.ast.written_refs;
        let flags = refs.route_flags_of(a) & refs.route_flags_of(b) & ROUTES_COMPLETE;
        let mut names = refs.lookup_names_of(a).to_vec();
        for &n in refs.lookup_names_of(b) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        let mut routes = refs.routes_of(a).to_vec();
        for &r in refs.routes_of(b) {
            if !routes.contains(&r) {
                routes.push(r);
            }
        }
        self.ast.written_refs.intern_routes(&names, &routes, flags)
    }

    /// The routes through using-directives of route set `set`, with its
    /// completeness, as a candidate set (spec/ast.md §18.16.7, WP-5417).
    fn udir_routes_of(&mut self, set: RouteSetId) -> RouteSetId {
        let refs = &self.ast.written_refs;
        let flags = refs.route_flags_of(set) & ROUTES_COMPLETE;
        let names = refs.lookup_names_of(set).to_vec();
        let routes: Vec<Route> = refs
            .routes_of(set)
            .iter()
            .copied()
            .filter(|r| matches!(r.kind, RouteKind::Ordinary { udir: Some(_), .. }))
            .collect();
        self.ast.written_refs.intern_routes(&names, &routes, flags)
    }

    /// The `Ordinary` routes through using-directives (spec/ast.md
    /// §18.16.4, WP-3961): for each hit of walk `p` whose entity matches,
    /// one route per directive path that makes the hit's
    /// namespace visible where the walk stopped, ordered by the path's
    /// directives in declaration order. Clears `ok` when a path cannot be
    /// mapped to directives or the paths exceed [`MAX_UDIR_PATH_STEPS`].
    fn collect_ordinary_udir_routes(
        &mut self,
        stop: DeclId,
        p: &WalkProvenance,
        routes: &mut Vec<Route>,
        ok: &mut bool,
        matches: impl Fn(DeclId) -> bool,
    ) {
        // The matching hits: (found as lookup returned it, namespace).
        let mut hits: Vec<(DeclId, DeclId)> = Vec::new();
        for hit in &p.udirs {
            if self.ast.decls.hidden_shadow(hit.decl).is_some() {
                continue;
            }
            if !matches(self.ast.first(self.unwrap_indirect_field(self.ast.strip_shadow(hit.decl))))
            {
                continue;
            }
            let Some(raw) = self.module_visible_redecl(hit.decl) else { continue };
            let found_decl = self.unwrap_indirect_field(raw);
            let n = self.ast.first(hit.nominated);
            if !hits.contains(&(found_decl, n)) {
                hits.push((found_decl, n));
            }
        }
        if hits.is_empty() {
            return;
        }
        let mut by_to: FxHashMap<DeclId, Vec<usize>> = FxHashMap::default();
        for (i, a) in p.udir_graph.iter().enumerate() {
            by_to.entry(a.to).or_default().push(i);
        }
        let mut found: Vec<(Vec<DeclId>, Route)> = Vec::new();
        let mut done: Vec<DeclId> = Vec::new();
        for &(_, n) in &hits {
            if done.contains(&n) {
                continue;
            }
            done.push(n);
            let Some(paths) = self.udir_paths_to(n, stop, &p.udir_graph, &by_to) else {
                *ok = false;
                return;
            };
            if paths.is_empty() {
                *ok = false;
                return;
            }
            for OrdinaryUdirPath { scope, start, dirs } in paths {
                let udir = self.ast.written_refs.intern_udir_path(&dirs);
                for &(raw, hn) in &hits {
                    if hn != n {
                        continue;
                    }
                    let steps =
                        self.enclosing_ns_and_anon_steps(raw).and_then(|(owner, anon_steps)| {
                            let mut steps = self.namespace_route_steps(start, &dirs, owner)?;
                            steps.extend(anon_steps.into_iter().map(QualStep::AnonRecord));
                            Some(steps)
                        });
                    let Some(steps) = steps else {
                        *ok = false;
                        return;
                    };
                    let path = self.ast.written_refs.intern_qual_steps(&steps);
                    let rt = Route { found: raw, kind: RouteKind::Ordinary { scope, udir, path } };
                    if !routes.contains(&rt) && !found.iter().any(|(_, r)| *r == rt) {
                        found.push((dirs.clone(), rt));
                    }
                }
            }
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        routes.extend(found.into_iter().map(|(_, r)| r));
    }

    /// Every directive path in walk graph `graph` (indexed by nominated
    /// namespace in `by_to`) that makes namespace `n` visible in the scope
    /// `stop` where the walk stopped, as `(scope, directives)` (spec/ast.md
    /// §18.16.4, WP-3961): a path starts at a directive active in a scope
    /// of the lookup and visits each namespace at most once (a cycle of
    /// directives adds no route); its `scope` is the nearest namespace
    /// enclosing both `n` and the namespace of the first directive's scope
    /// ([namespace.udir]/2, [basic.lookup.unqual]/2-3), kept only when
    /// `stop` encloses it. `None` when a step names no directive or the
    /// walk exceeds [`MAX_UDIR_PATH_STEPS`].
    fn udir_paths_to(
        &mut self,
        n: DeclId,
        stop: DeclId,
        graph: &[UdirArrival],
        by_to: &FxHashMap<DeclId, Vec<usize>>,
    ) -> Option<Vec<OrdinaryUdirPath>> {
        use crate::lookup::{UdirFrom, UdirVia};
        // One step of a path: a block-scope directive, or the directives
        // of namespace `.0` nominating `.1`.
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Step {
            Dir(DeclId),
            Ns(DeclId, DeclId),
        }
        let mut budget = MAX_UDIR_PATH_STEPS;
        // Backward depth-first walk over simple paths: (namespace, next
        // arrival), the steps from each frame's namespace to `n` (last
        // edge first), and the namespaces on the current path.
        let mut frames: Vec<(DeclId, usize)> = vec![(n, 0)];
        let mut tail: Vec<Step> = Vec::new();
        let mut on_path: FxHashSet<DeclId> = FxHashSet::default();
        on_path.insert(n);
        let mut paths: Vec<(DeclId, Vec<Step>)> = Vec::new();
        while let Some(&mut (node, ref mut cursor)) = frames.last_mut() {
            let arrivals = by_to.get(&node).map_or(&[][..], Vec::as_slice);
            let Some(&ai) = arrivals.get(*cursor) else {
                frames.pop();
                on_path.remove(&node);
                if !frames.is_empty() {
                    tail.pop();
                }
                continue;
            };
            *cursor += 1;
            budget = budget.checked_sub(1)?;
            match graph[ai].from {
                UdirFrom::Root { via, eff } => {
                    let scope = self.common_namespace(n, eff);
                    if !self.encloses(stop, scope) {
                        continue;
                    }
                    let first = match via {
                        UdirVia::Directive(d) => Step::Dir(d),
                        UdirVia::Namespace(h) => Step::Ns(h, node),
                    };
                    let mut steps = Vec::with_capacity(tail.len() + 1);
                    steps.push(first);
                    steps.extend(tail.iter().rev().copied());
                    budget = budget.checked_sub(steps.len())?;
                    paths.push((scope, steps));
                }
                UdirFrom::Ns(m) => {
                    let m = self.ast.first(m);
                    if on_path.contains(&m) {
                        continue;
                    }
                    on_path.insert(m);
                    tail.push(Step::Ns(m, node));
                    frames.push((m, 0));
                }
            }
        }
        // Each step names one directive or every directive of its
        // namespace nominating the next one: one route per combination.
        let mut out: Vec<OrdinaryUdirPath> = Vec::new();
        for (scope, steps) in paths {
            let start = match steps.first() {
                Some(Step::Ns(ns, _)) => Some(*ns),
                _ => None,
            };
            let mut combos: Vec<Vec<DeclId>> = vec![Vec::with_capacity(steps.len())];
            for st in steps {
                let dirs = match st {
                    Step::Dir(d) => vec![d],
                    Step::Ns(h, to) => self.using_directive_decls(h, to).to_vec(),
                };
                if dirs.is_empty() {
                    return None;
                }
                if dirs.len() == 1 {
                    for c in &mut combos {
                        c.push(dirs[0]);
                    }
                } else {
                    let mut next = Vec::with_capacity(combos.len() * dirs.len());
                    for c in &combos {
                        for &d in &dirs {
                            budget = budget.checked_sub(c.len() + 1)?;
                            let mut c2 = c.clone();
                            c2.push(d);
                            next.push(c2);
                        }
                    }
                    combos = next;
                }
            }
            for c in combos {
                if !out.iter().any(|p| p.scope == scope && p.dirs == c) {
                    out.push(OrdinaryUdirPath { scope, start, dirs: c });
                }
            }
        }
        Some(out)
    }

    /// Re-scans `assoc.namespaces` for `name` matching `winner_key` to build
    /// all `AdlNamespace` and `AdlFriend` routes (C2, C4, WP-3885).
    /// `found` is the visible declaration as lookup returned it (before shadows
    /// are stripped, keeping the redeclaration in `ns` rather than collapsing
    /// via `first`).
    pub(crate) fn collect_adl_routes(
        &self,
        name: DeclName,
        winner_key: DeclId,
        assoc: &crate::overload::adl::AssocSet,
    ) -> Vec<Route> {
        self.collect_adl_routes_inner(name, Some(winner_key), assoc)
    }

    /// Re-scans `assoc.namespaces` for every function/template matching `name`
    /// to build all `AdlNamespace` and `AdlFriend` routes found by a failed
    /// ADL lookup (spec/ast.md §18.16.1, WP-4730).
    pub(crate) fn collect_all_adl_routes(
        &self,
        name: DeclName,
        assoc: &crate::overload::adl::AssocSet,
    ) -> Vec<Route> {
        self.collect_adl_routes_inner(name, None, assoc)
    }

    fn collect_adl_routes_inner(
        &self,
        name: DeclName,
        winner_key: Option<DeclId>,
        assoc: &crate::overload::adl::AssocSet,
    ) -> Vec<Route> {
        let mut routes = Vec::new();
        for &ns in &assoc.namespaces {
            let ns_first = self.ast.first(ns);
            let r = self.ast.lookup_local(ns, name);
            for (raw, flags) in r.iter_with_flags() {
                if flags.contains(crate::lookup::LookupFlags::VIA_INLINE) {
                    continue;
                }
                if self.ast.decls.hidden_shadow(raw).is_some() {
                    continue;
                }
                let d = self.ast.strip_shadow(raw);
                let k = self.kind_of(d);
                if !(k == DeclKind::Function || k == DeclKind::FunctionTemplate) {
                    continue;
                }
                if let Some(winner) = winner_key
                    && self.ast.first(d) != winner
                {
                    continue;
                }
                if flags.contains(crate::lookup::LookupFlags::ADL_ONLY) {
                    for class in self.friend_classes_in(d, &assoc.classes) {
                        let rt = Route { found: raw, kind: RouteKind::AdlFriend { class } };
                        if !routes.contains(&rt) {
                            routes.push(rt);
                        }
                    }
                } else if let Some(raw) = self.module_adl_redecl(raw, assoc)
                    && self.enclosing_ns_of(raw) == Some(ns_first)
                {
                    let rt = Route { found: raw, kind: RouteKind::AdlNamespace { ns: ns_first } };
                    if !routes.contains(&rt) {
                        routes.push(rt);
                    }
                }
            }
        }
        routes
    }

    /// Definition-context ordinary routes for every non-member function
    /// candidate in `found_at_definition(entry)` matching `names` (empty
    /// `names` accepts any name). Returns `(routes, true)` when exact and
    /// `(empty, false)` when provenance is unavailable or incomplete.
    pub(crate) fn pattern_failed_ord_routes(
        &self,
        entry: WrittenRefId,
        names: &[DeclName],
    ) -> (Vec<Route>, bool) {
        let Some(set) = self.ast.written_refs.found_at_definition(entry) else {
            return (Vec::new(), false);
        };
        let mut routes = Vec::new();
        let mut seen_keys = FxHashSet::default();
        for fd in set.decls {
            let key = fd.decl;
            if !seen_keys.insert(key) {
                continue;
            }
            let kind = self.kind_of(key);
            if !(kind.is_function() || kind == DeclKind::FunctionTemplate)
                || self.is_member_or_builtin_fn(key)
            {
                continue;
            }
            let dname = self.ast.decls.get(key).name();
            if !names.is_empty() && !names.contains(&dname) {
                continue;
            }
            let Some(cand_routes) = self.ast.written_refs.pattern_ord_routes(entry, key) else {
                return (Vec::new(), false);
            };
            for &rt in cand_routes {
                if !routes.contains(&rt) {
                    routes.push(rt);
                }
            }
        }
        (routes, true)
    }

    /// Computes and interns the route set for a failed lookup on pattern entry
    /// `entry` (looked up as `name`, with instantiation-time ADL `facts`).
    pub(crate) fn failed_pattern_call_routes(
        &mut self,
        entry: WrittenRefId,
        name: DeclName,
        facts: Option<&crate::overload::adl::AdlFacts>,
    ) -> Option<RouteSetId> {
        let pat = *self.ast.written_refs.get(entry);
        if pat.flags & REF_MEMBER != 0 {
            return None;
        }
        if pat.qualifier.link() != QualLink::None {
            return self.qualified_pattern_routes(entry, None);
        }
        if name == DeclName::EMPTY {
            return None;
        }
        let (mut routes, ord_ok) = self.pattern_failed_ord_routes(entry, &[name]);
        if !ord_ok {
            return Some(self.ast.written_refs.intern_routes(&[name], &[], 0));
        }
        if let Some(f) = facts {
            for rt in self.collect_all_adl_routes(name, &f.assoc) {
                if !routes.contains(&rt) {
                    routes.push(rt);
                }
            }
        }
        Some(self.ast.written_refs.intern_routes(&[name], &routes, ROUTES_COMPLETE))
    }

    /// Ordinary routes for every non-member function candidate in `decls`
    /// from the walk provenance `prov` of a failed non-dependent lookup
    /// (operator, `co_await`, or UDL).
    pub(crate) fn collect_walk_failed_ord_routes(
        &mut self,
        name: DeclName,
        decls: &[DeclId],
        prov: &WalkProvenance,
    ) -> (Vec<Route>, bool) {
        let mut routes = Vec::new();
        let mut seen_keys = FxHashSet::default();
        for &d in decls {
            let target = self.ast.strip_shadow(d);
            let key = self.ast.first(target);
            if !seen_keys.insert(key) {
                continue;
            }
            let kind = self.kind_of(target);
            if !(kind.is_function() || kind == DeclKind::FunctionTemplate)
                || self.is_member_or_builtin_fn(target)
            {
                continue;
            }
            let (cand_routes, ok) = self.collect_ordinary_routes_from_walk(key, name, prov);
            if !ok || cand_routes.is_empty() {
                return (Vec::new(), false);
            }
            for rt in cand_routes {
                if !routes.contains(&rt) {
                    routes.push(rt);
                }
            }
        }
        (routes, true)
    }

    /// Interns an empty complete route set for a member function or built-in
    /// selection (C1, C5).
    pub(crate) fn intern_empty_complete_routes(&mut self, names: &[DeclName]) -> RouteSetId {
        self.ast.written_refs.intern_routes(names, &[], ROUTES_COMPLETE)
    }

    /// Builds and interns the route set for a selected non-member name,
    /// enforcing C1, C3 and fail-closed `ROUTES_COMPLETE` (spec/ast.md §18.16).
    pub(crate) fn intern_nonmember_routes(
        &mut self,
        how: RefLookup,
        names: &[DeclName],
        ord_routes: Vec<Route>,
        ord_ok: bool,
        adl_routes: Vec<Route>,
    ) -> RouteSetId {
        let ord_expected = matches!(how, RefLookup::Unqualified | RefLookup::Both);
        let adl_expected = matches!(how, RefLookup::Adl | RefLookup::Both);
        let complete = ord_ok
            && (!ord_expected || !ord_routes.is_empty())
            && (ord_expected || ord_routes.is_empty())
            && (!adl_expected || !adl_routes.is_empty())
            && (adl_expected || adl_routes.is_empty());
        if !complete {
            return self.ast.written_refs.intern_routes(names, &[], 0);
        }
        let mut routes = ord_routes;
        for rt in adl_routes {
            if !routes.contains(&rt) {
                routes.push(rt);
            }
        }
        let flags = if routes.is_empty() { 0 } else { ROUTES_COMPLETE };
        self.ast.written_refs.intern_routes(names, &routes, flags)
    }

    /// What argument-dependent lookup's `f` says about a call that
    /// selected `entity` (found as `found`): the refined `how` (`Adl`,
    /// `Both`, or none to keep) and the associated set; `None` when a
    /// class member was selected (spec/ast.md §18.7.4).
    pub(crate) fn written_call_lookup(
        &mut self,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        f: &crate::overload::adl::AdlFacts,
    ) -> Option<(Option<RefLookup>, AdlSet)> {
        // A class member was selected (a template-id that named member
        // function templates, called on the implicit object): ordinary
        // lookup found a class member, which suppresses argument-dependent
        // lookup ([basic.lookup.argdep]/1), so no set is kept.
        if let Some(e) = entity
            && self
                .ast
                .decls
                .get(e)
                .ctx()
                .is_some_and(|c| crate::overload::adl::is_class_kind(self.kind_of(c)))
        {
            return None;
        }
        let how = entity.and_then(|e| {
            let key = found.map_or_else(
                || self.winner_lookup_key(e),
                |d| self.ast.first(self.ast.strip_shadow(d)),
            );
            if f.only.contains(&key) {
                Some(RefLookup::Adl)
            } else if f.also.contains(&key) {
                Some(RefLookup::Both)
            } else {
                None
            }
        });
        Some((how, self.adl_set_of_facts(f)))
    }

    /// Sets `how` and the using-directive of entry `id`, which just got
    /// its entity (spec/ast.md §18.7.2, §18.7.3).
    fn fill_written_provenance(&mut self, id: WrittenRefId) {
        self.fill_written_provenance_with_udir(id, None);
    }

    fn fill_written_provenance_with_udir(&mut self, id: WrittenRefId, known: Option<WrittenUdir>) {
        // Its walks re-run lookups the entry's own lookup already ran:
        // they note no lookup-time mark (spec/ast.md §18.17.1).
        self.lmarks.suspend(true);
        self.fill_written_provenance_walk(id, known);
        self.lmarks.suspend(false);
    }

    fn fill_written_provenance_walk(&mut self, id: WrittenRefId, known: Option<WrittenUdir>) {
        let r = *self.ast.written_refs.get(id);
        let mut how = r.default_how();
        let mut udir = WrittenUdir::default();
        if let Some(e) = r.entity
            && matches!(how, RefLookup::Unqualified | RefLookup::Qualified)
        {
            if self.ast.decls.builtin_id(e).is_some() {
                how = RefLookup::Builtin;
            } else if let Some(u) = known {
                udir = u;
            } else if let Some((injected, u)) = self.written_lookup_provenance(id, &r) {
                if let Some(inj) = injected {
                    how = RefLookup::Injected;
                    // A base's injected-class-name: `found` is the base
                    // class whose injected-class-name lookup found
                    // (spec/ast.md §18.2, WP-5069).
                    if let Some(base) = inj.base
                        && r.found.is_none_or(|f| self.is_injected_found(f))
                    {
                        self.ast.written_refs.set_injected_found(id, base);
                    }
                }
                udir = u;
            }
        }
        if how != r.how {
            self.ast.written_refs.set_how(id, how);
        }
        self.set_written_udir(id, udir);
        if self.written_namespace_qualifier(id, &r).is_some()
            && self.ast.written_refs.route_set_id(id).is_none()
            && self.ast.written_refs.def_only_routes(id).is_none()
        {
            if let Some(object) = self.dep_member_root_object(r.qualifier) {
                // As below, not proven even at the definition.
                let set = DefOnlyRoutes::incomplete(object);
                self.ast.written_refs.set_def_only_routes(id, set);
                return;
            }
            let name = r
                .found
                .or(r.entity)
                .map(|d| self.ast.decls.get(d).name())
                .filter(|&name| name != DeclName::EMPTY);
            let names: Vec<DeclName> = name.into_iter().collect();
            let set = self.ast.written_refs.intern_routes(&names, &[], 0);
            self.ast.written_refs.set_routes(id, set);
        }
    }

    pub(crate) fn set_written_udir(&mut self, id: WrittenRefId, udir: WrittenUdir) {
        if udir.terminal.is_some() || self.ast.written_refs.using_directive(id).is_some() {
            self.ast.written_refs.set_using_directive(id, udir.terminal);
        }
        self.ast.written_refs.set_ref_udir_path(id, udir.path);
    }

    /// Whether `found` of an entry is a base class recorded because lookup
    /// found its injected-class-name (spec/ast.md §18.2, WP-5069): the only
    /// class `found` holds (a using-shadow, a function or variable
    /// template otherwise).
    fn is_injected_found(&self, found: DeclId) -> bool {
        matches!(
            self.kind_of(found),
            DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
        )
    }

    /// Whether class `d` is a base of the class `scope` a lookup stopped in
    /// (not that class itself).
    fn is_strict_base_of_scope(&self, scope: Option<DeclId>, d: DeclId) -> bool {
        scope.is_some_and(|s| {
            self.ast.first(s) != self.ast.first(d)
                && crate::conv::bases::is_derived_from(
                    self,
                    self.ast.primary_context(s),
                    self.ast.first(d),
                )
        })
    }

    /// Whether the name of entry `r` was found as an injected-class-name
    /// (and, for a base's, which base class), and the using-directive it
    /// was found through: the lookup re-run in its provenance form over
    /// the current scopes, believed only when it finds `r`'s entity
    /// (spec/ast.md §18.7.1). `None` when neither can apply or the lookup
    /// disagrees.
    #[allow(
        clippy::too_many_lines,
        reason = "handles class/namespace walk provenance, shadow selection, and non-plain-walk exemptions in one pass"
    )]
    fn written_lookup_provenance(
        &mut self,
        id: WrittenRefId,
        r: &WrittenRef,
    ) -> Option<(Option<InjectedFind>, WrittenUdir)> {
        let entity = r.entity?;
        // A base recorded as `found` by an earlier fill is not what the
        // name denotes: look up the entity's name again.
        let target = r.found.filter(|&f| !self.is_injected_found(f)).unwrap_or(entity);
        let key = self.ast.first(self.ast.strip_shadow(target));
        let key_kind = self.kind_of(key);
        let class = self.written_class_of(key);
        // An elaborated class name (`friend class TO;`, `friend class
        // TO<K, int>;`) is looked up through the class scopes too, and
        // finds an injected-class-name there ([dcl.type.elab]/4,
        // [class.pre]/2; WP-5069 r2), and a using-declarator's name in a
        // class qualifier finds a base's as a member (`using M::B;`,
        // [class.member.lookup]).
        let may_inject = class.is_some()
            && matches!(
                r.role,
                RefRole::Type
                    | RefRole::Template
                    | RefRole::Nns
                    | RefRole::Base
                    | RefRole::MemInit
                    | RefRole::Elaborated
                    | RefRole::UsingDecl
            );
        let in_ns = self.in_namespace_scope(target);
        let may_udir = self.any_using_directive() && in_ns;
        // The shadow of a using-declaration or of a `using enum` ([enum.udecl]/1).
        let has_shadow = self.ast.shadow_using(target).is_some();
        let qual_ns = self.written_namespace_qualifier(id, r);
        let plain_ns_nonfn = self.is_plain_ns_nonfn_entry(r, in_ns, key, key_kind);
        if !may_inject && !may_udir && !has_shadow && qual_ns.is_none() && !plain_ns_nonfn {
            return None;
        }
        let name = self.ast.decls.get(target).name();
        if name == DeclName::EMPTY {
            return None;
        }
        let kind = Self::written_lookup_kind(r.role, Some(key_kind));
        let specifier = r.qualifier.link() == QualLink::Specifier;
        let (found, p) = if specifier {
            if r.role == RefRole::Redecl || self.ast.written_refs.routes_complete(id) {
                return None;
            }
            self.lookup_qualified_walk(qual_ns?, name, kind, true)
        } else if let Some(walk) = self.written_walk(r, name, kind) {
            walk
        } else {
            if plain_ns_nonfn {
                self.written_walk_prov.non_plain_walk_entries.insert(id);
            }
            return None;
        };
        // A class template's injected-class-name is found as its pattern
        // ([temp.local]/1).
        let class_key = class.map(|c| self.ast.first(c));
        // A class template's name is also found as the injected-class-name
        // of a base specialization (`TO<int, int>` in a class derived from
        // `TO<C, short>`, [temp.local]/1, /4; WP-5069).
        let names_template = self.kind_of(key) == DeclKind::ClassTemplate;
        let Some(hit) = found.decls.iter().map(|&d| self.unwrap_indirect_field(d)).find(|&d| {
            let f = self.ast.first(d);
            // A friend of a class template's pattern that is the first
            // declaration of the entity is its key (WP-6391). Only a
            // qualified name compares by it here. An unqualified row keeps
            // the record it had: `friend class M;` in `M` itself, which such
            // a friend declares first, does not say that the name was found
            // as the injected-class-name. That record is wrong, and to
            // correct it is WP-6710.
            f == key
                || (qual_ns.is_some() && self.ast.entity_key(f) == self.ast.entity_key(key))
                || (p.in_class
                    && (Some(f) == class_key
                        || (names_template
                            && self.is_injected_found(f)
                            && self.injected_template_of(f) == Some(key)
                            && self.is_strict_base_of_scope(p.scope, f))))
        }) else {
            if plain_ns_nonfn {
                self.written_walk_prov.non_plain_walk_entries.insert(id);
            }
            return None;
        };
        if plain_ns_nonfn && (p.in_class || p.in_block || p.scope.is_none()) {
            self.written_walk_prov.non_plain_walk_entries.insert(id);
        }
        if let Some(ns) = qual_ns
            && r.role != RefRole::Redecl
            && !self.ast.written_refs.routes_complete(id)
            && r.found.is_none_or(|raw| {
                p.qualified.as_ref().is_some_and(|q| q.raws.contains(&raw))
                    || (self.kind_of(raw) != DeclKind::UsingShadow
                        && found.found.iter().any(|&f| {
                            self.kind_of(f) != DeclKind::UsingShadow
                                && self.ast.first(f) == self.ast.first(raw)
                        }))
            })
        {
            self.record_qualified_routes(id, ns, &p);
        }
        if specifier {
            // Before namespace splices carried lookup scopes, this re-walk
            // could never supply their legacy using-directive provenance.
            return None;
        }
        let injected = if may_inject && p.in_class {
            self.written_injected_find(hit, class_key, p.scope)
        } else {
            None
        };
        let udir = self.written_udir_from_walk(key, target, name, &p);
        let candidate_through_directive = !p.udirs.is_empty()
            && (found.decls.len() > 1
                || p.udirs
                    .iter()
                    .any(|hit| self.ast.first(self.ast.strip_shadow(hit.decl)) == key));
        let def_only = self.def_only_type_object();
        if r.qualifier.link() == QualLink::None
            && (!self.written_walk_prov.nns_member_class_found || def_only.is_some())
            && (has_shadow
                || udir.path != RefUdirPath::Absent
                || candidate_through_directive
                || (plain_ns_nonfn && !p.in_block && p.scope.is_some()))
            && !p.in_class
            && !key_kind.is_function()
            && key_kind != DeclKind::FunctionTemplate
            && self.ast.written_refs.route_set_id(id).is_none()
        {
            // The selected declaration can be direct when another
            // declaration of the same type was found by a directive, or
            // when a plain namespace-scope walk found an in-scope non-function.
            self.record_ordinary_nonfunction_routes(id, name, key, &found, &p, def_only);
        }
        Some((injected, udir))
    }

    fn written_injected_find(
        &self,
        hit: DeclId,
        class_key: Option<DeclId>,
        scope: Option<DeclId>,
    ) -> Option<InjectedFind> {
        let hit_class =
            if self.is_injected_found(hit) { Some(self.ast.first(hit)) } else { class_key };
        match (hit_class, scope) {
            (Some(c), Some(s)) if self.ast.first(s) == c => Some(InjectedFind { base: None }),
            (Some(c), Some(_)) if self.is_strict_base_of_scope(scope, c) => {
                let base = if self.is_injected_found(hit) { hit } else { c };
                Some(InjectedFind { base: Some(base) })
            }
            _ => None,
        }
    }

    /// Whether `r` qualifies for plain namespace-scope non-function ordinary
    /// route recording during `written_lookup_provenance` (WP-5497).
    fn is_plain_ns_nonfn_entry(
        &self,
        r: &WrittenRef,
        in_ns: bool,
        key: DeclId,
        key_kind: DeclKind,
    ) -> bool {
        !self.is_c()
            && !self.written_walk_prov.in_elaborated_tag_ref
            && (!self.written_walk_prov.nns_member_class_found
                || self.def_only_type_object().is_some())
            && r.qualifier.link() == QualLink::None
            && r.flags & (REF_MEMBER | kiln_ast::written_refs::REF_BUILTIN) == 0
            && in_ns
            && self.in_namespace_scope(key)
            && Self::is_plain_ns_nonfn_role(r.role, key_kind)
    }

    /// True when `enclosing` lies (semantically or lexically, covering both
    /// out-of-line members and in-class friends) inside a class template
    /// specialization (explicit or partial) of `template_key`, where
    /// unqualified naming of the template resolves to the specialization's
    /// injected-class-name in class scope.
    fn is_enclosing_spec_template(&self, enclosing: Option<DeclId>, template_key: DeclId) -> bool {
        if self.kind_of(template_key) != DeclKind::ClassTemplate {
            return false;
        }
        let is_spec = |c: DeclId| {
            self.ast
                .partial_spec_info(c)
                .is_some_and(|(_, info)| self.ast.first(info.template) == template_key)
                || self
                    .ast
                    .spec_info(c)
                    .is_some_and(|(_, info)| self.ast.first(info.template) == template_key)
        };
        for lexical in [false, true] {
            let mut cur = enclosing;
            for _ in 0..64 {
                let Some(c) = cur else { break };
                if is_spec(c) {
                    return true;
                }
                cur = if lexical {
                    self.ast.decls.lexical_ctx(c)
                } else {
                    self.ast.decls.get(c).ctx()
                };
            }
        }
        false
    }

    /// True when `loc` in its spelling buffer is immediately preceded by `.` or
    /// `->` (with an optional `template` keyword), i.e., a member-access
    /// qualifier or pseudo-destructor first type name whose lookup starts in
    /// the object's class (`[basic.lookup.qual.general]/2`).
    fn preceded_by_member_access(sm: &SourceManager, loc: Loc) -> bool {
        let sp = sm.spelling_loc(loc);
        let Some((fid, off)) = sm.offset_of(sp) else { return false };
        let prefix = sm.text(fid).get(..off as usize).unwrap_or("");
        let mut trimmed = prefix.trim_end();
        if let Some(before) = trimmed.strip_suffix("template")
            && !before.as_bytes().last().is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            trimmed = before.trim_end();
        }
        trimmed.ends_with('.') || trimmed.ends_with("->")
    }

    /// The object when the component being recorded is a type name that
    /// gets definition-only routes (spec/ast.md §18.16.9, WP-5764).
    fn def_only_type_object(&self) -> Option<DefOnlyObject> {
        self.written_walk_prov
            .nns_dep_member_first
            .filter(|first| first.names_type)
            .map(|first| first.object)
    }

    /// Whether an unqualified, non-member, non-builtin written reference row
    /// naming `key_kind` at namespace scope is covered by plain scope-walk
    /// ordinary route recording (spec/ast.md §18.16, WP-5497).
    fn is_plain_ns_nonfn_role(role: RefRole, key_kind: DeclKind) -> bool {
        match role {
            RefRole::Type
            | RefRole::Nns
            | RefRole::Template
            | RefRole::Base
            | RefRole::Concept
            | RefRole::MemInit => matches!(
                key_kind,
                DeclKind::CXXRecord
                    | DeclKind::Enum
                    | DeclKind::Typedef
                    | DeclKind::TypeAlias
                    | DeclKind::ClassTemplate
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::VarTemplate
                    | DeclKind::Concept
            ),
            RefRole::Expr => matches!(
                key_kind,
                DeclKind::Var
                    | DeclKind::Binding
                    | DeclKind::VarTemplate
                    | DeclKind::VarTemplateSpecialization
                    | DeclKind::VarTemplatePartialSpecialization
                    | DeclKind::EnumConstant
            ),
            _ => false,
        }
    }

    /// A typedef or alias of a type found by the same lookup is another
    /// valid route even though its declaration has a distinct lookup key.
    fn record_ordinary_nonfunction_routes(
        &mut self,
        id: WrittenRefId,
        name: DeclName,
        key: DeclId,
        found: &crate::lookup::Found,
        p: &WalkProvenance,
        def_only: Option<DefOnlyObject>,
    ) {
        let mark = self.ast.written_refs.route_path_mark();
        let mut equivalents = Vec::new();
        if found.decls.len() > 1
            && let Some(ty) = self.designated_type(key)
        {
            equivalents.extend(
                found
                    .decls
                    .iter()
                    .copied()
                    .filter(|&d| self.designated_type(d) == Some(ty))
                    .map(|d| self.ast.first(d)),
            );
        }
        let (routes, complete) = self
            .collect_matching_ordinary_routes(name, p, |d| d == key || equivalents.contains(&d));
        let complete = complete
            && !self.is_ambiguous_lookup(found)
            && found.found.iter().all(|&raw| {
                routes.iter().any(|route| route.found == self.unwrap_indirect_field(raw))
            });
        if let Some(object) = def_only {
            // The rule of `intern_nonmember_routes`: no complete empty set.
            let flags = if complete && !routes.is_empty() { ROUTES_COMPLETE } else { 0 };
            self.ast.written_refs.record_def_only_routes(id, object, mark, &routes, flags);
            return;
        }
        let set = self.intern_nonmember_routes(
            RefLookup::Unqualified,
            &[name],
            routes,
            complete,
            Vec::new(),
        );
        self.ast.written_refs.set_routes(id, set);
    }

    fn written_lookup_kind(role: RefRole, target: Option<DeclKind>) -> crate::lookup::LookupKind {
        match role {
            RefRole::Nns => crate::lookup::LookupKind::Nested,
            RefRole::Type | RefRole::Base => crate::lookup::LookupKind::Type,
            RefRole::UsingDirective | RefRole::NamespaceAlias => {
                crate::lookup::LookupKind::Namespace
            }
            RefRole::UsingDecl => crate::lookup::LookupKind::All,
            RefRole::Elaborated if target.is_some_and(crate::lookup::is_tag_kind) => {
                crate::lookup::LookupKind::Tag
            }
            _ => crate::lookup::LookupKind::Ordinary,
        }
    }

    /// A type-valued specifier has no component entry from which to recover
    /// its class. Use the class established when the parser formed the
    /// specifier. The class's own lookup supplies the raw declarations.
    fn note_specifier_member_routes(
        &mut self,
        id: WrittenRefId,
        link: RefQualifier,
        name: Option<DeclName>,
    ) {
        let Some(class) = self.ast.written_refs.specifier_class(link) else { return };
        let row = *self.ast.written_refs.get(id);
        let name = name.or_else(|| {
            if row.flags & REF_INEXACT != 0 {
                return None;
            }
            let spelling = self.diags.sm().span_text(row.range)?;
            Some(DeclName::ident(self.ast.symbols().get(spelling)?))
        });
        if let Some(routes) = self.specifier_member_routes(
            class,
            row.role,
            row.entity,
            row.found,
            name,
            MemberRouteRead::Replay,
        ) {
            self.ast.written_refs.set_routes(id, routes);
        }
    }

    /// The selected raw declaration is a witness to one member path. Keep
    /// the full lookup's evidence while its naming class is still available.
    fn note_forwarded_member_routes(&mut self, id: WrittenRefId, x: ExprId) {
        // `~B` of `t->N::B::~B()` with `using ::B;` in `N`: what the
        // definition found is recorded and proves nothing (§18.16.9).
        if self.ast.written_refs.route_set_id(id).is_some()
            || self.ast.written_refs.def_only_routes(id).is_some()
        {
            return;
        }
        let row = *self.ast.written_refs.get(id);
        if (row.qualifier.link() == QualLink::None && row.flags & REF_MEMBER == 0)
            || row.found.is_none_or(|raw| self.ast.shadow_using(raw).is_none())
        {
            return;
        }
        let class = if let Some(qualifier) = self.written_expr_qualifier(x) {
            self.written_nns_class(qualifier)
        } else {
            let expr = self.ast.exprs.get(x);
            if expr.kind() != ExprKind::MemberExpr {
                return;
            }
            let base = self.peel_member_base(self.ast.exprs.operand(x));
            let mut ty = self.ety(base);
            if expr.has(ExprFlags::ARROW) {
                let Some(pointee) = self.pointee_sugared(ty) else { return };
                ty = pointee;
            }
            self.ast.types.as_record(ty)
        };
        if let Some(class) = class
            && let Some(routes) = self.specifier_member_routes(
                class,
                row.role,
                row.entity,
                row.found,
                None,
                MemberRouteRead::Evidence,
            )
        {
            self.ast.written_refs.set_routes(id, routes);
        }
    }

    /// A dependent type-valued specifier's actual naming class is known
    /// once substitution resolves the name. A pack-index-specifier keeps
    /// the pack's own written entry as its qualifier link.
    pub(crate) fn specifier_member_pattern_routes(
        &mut self,
        row: &WrittenRef,
        class: DeclId,
        entity: Option<DeclId>,
        found: Option<DeclId>,
    ) -> Option<RouteSetId> {
        let read = match row.qualifier.link() {
            QualLink::Specifier => MemberRouteRead::Replay,
            QualLink::Entry(q) if self.ast.written_refs.get(q).is_pack_index_qualifier() => {
                MemberRouteRead::Replay
            }
            _ if (row.qualifier.link() != QualLink::None || row.flags & REF_MEMBER != 0)
                && found.is_some_and(|raw| self.ast.shadow_using(raw).is_some()) =>
            {
                MemberRouteRead::Evidence
            }
            _ => return None,
        };
        self.specifier_member_routes(class, row.role, Some(entity?), found, None, read)
    }

    /// Replay the lookup that supplied a binding from an enclosing class.
    pub(crate) fn replayed_member_routes(
        &mut self,
        class: DeclId,
        role: RefRole,
        entity: Option<DeclId>,
        raw: Option<DeclId>,
    ) -> Option<RouteSetId> {
        self.specifier_member_routes(class, role, entity, raw, None, MemberRouteRead::Replay)
    }

    fn specifier_member_routes(
        &mut self,
        class: DeclId,
        role: RefRole,
        entity: Option<DeclId>,
        raw: Option<DeclId>,
        spelling: Option<DeclName>,
        read: MemberRouteRead,
    ) -> Option<RouteSetId> {
        let class = self.ast.first(class);
        if !kiln_ast::assoc::is_class_kind(self.kind_of(class)) {
            return None;
        }
        // Route bookkeeping, no read of the evaluation in progress (the
        // trait read-set audit skips it, spec/ast.md §18.14.11).
        let _quiet = kiln_ast::ast::audit_quiet();
        let target = raw.or(entity);
        let name = target.map(|d| self.ast.decls.get(d).name()).or(spelling)?;
        if name == DeclName::EMPTY {
            return None;
        }
        let kind =
            Self::written_lookup_kind(role, target.map(|d| self.kind_of(self.ast.strip_shadow(d))));
        if matches!(read, MemberRouteRead::Replay) {
            // These lookups account for the base and member reads of the
            // holder, including the member bit carried by a using-shadow.
            self.lmarks.suspend(true);
            self.suspend_attempt_lookup_count(true);
            self.lookup_in_class_dn(class, name, kind);
            self.suspend_attempt_lookup_count(false);
            self.lmarks.suspend(false);
        }
        let found = self.ast.lookup_in_class_core(
            class,
            name,
            kind,
            kiln_ast::lookup::ClassLookupOptions {
                is_c: self.is_c(),
                injected_all: false,
                require_complete_bases: true,
            },
            &mut |d| self.module_visible_redecl(d),
            &mut |_| false,
        );
        let selected = entity.is_none_or(|d| {
            let key = self.qualified_route_key(d);
            found.decls.iter().any(|&f| self.qualified_route_key(f) == key)
        });
        let origins = self.member_route_origins(class, name, kind, &found);
        let complete = selected
            && self.member_lookup_final(class, &found.decls, &found.found)
            && origins.as_ref().is_some_and(|origins| {
                raw.is_none_or(|raw| self.ast.shadow_using(raw).is_none() || origins.contains(&raw))
            });
        let mut routes = Vec::new();
        if complete {
            let mut seen = FxHashSet::default();
            routes.extend(origins.into_iter().flatten().filter_map(|raw| {
                let found = self.unwrap_indirect_field(raw);
                seen.insert(found).then_some(Route { found, kind: RouteKind::Member { class } })
            }));
        }
        let flags = if complete {
            ROUTES_COMPLETE | if found.ambiguity.is_some() { ROUTES_AMBIGUOUS } else { 0 }
        } else {
            0
        };
        Some(self.ast.written_refs.intern_routes(&[name], &routes, flags))
    }

    fn member_route_origins(
        &self,
        class: DeclId,
        name: DeclName,
        kind: crate::lookup::LookupKind,
        found: &kiln_ast::lookup::ClassLookupResult,
    ) -> Option<Vec<DeclId>> {
        if found.cut || found.unknown_base {
            return None;
        }
        if found.all_injected {
            return Some(found.found.clone());
        }
        // Class lookup coalesces equivalent declaration sets across base
        // subobjects. Without the per-leaf evidence its representative is
        // insufficient to prove all member origins.
        let [path] = found.paths.as_slice() else {
            return found.found.is_empty().then(Vec::new);
        };
        let mut origins = Vec::new();
        let leaf = path.classes.last().copied().unwrap_or(class);
        let leaf = self.ast.definition(leaf).unwrap_or(leaf);
        self.ast.filter_lookup_origins(
            self.ast.lookup_local(leaf, name).iter_ordinary(),
            kind,
            &mut |d| self.ast.accept_lookup(d, kind, self.is_c()),
            &mut |d| self.module_visible_redecl(d),
            Some(&mut origins),
        );
        found.found.iter().all(|raw| origins.contains(raw)).then_some(origins)
    }

    /// The lookup of entry `r`'s name `name` re-run in its provenance
    /// form (§18.7.1, §18.9.1): the scope walk (skipping class scopes for
    /// operator expressions, sharing [`Sema::lookup_operator_name`]'s rule),
    /// or the qualified walk in the scope its qualifier names.
    pub(crate) fn written_walk(
        &self,
        r: &WrittenRef,
        name: DeclName,
        kind: crate::lookup::LookupKind,
    ) -> Option<(crate::lookup::Found, WalkProvenance)> {
        // A re-run of the entry's lookup notes no lookup-time mark
        // (spec/ast.md §18.17.1).
        self.lmarks.suspend(true);
        let r = self.written_walk_inner(r, name, kind);
        self.lmarks.suspend(false);
        r
    }

    fn written_walk_inner(
        &self,
        r: &WrittenRef,
        name: DeclName,
        kind: crate::lookup::LookupKind,
    ) -> Option<(crate::lookup::Found, WalkProvenance)> {
        Some(match r.qualifier.link() {
            QualLink::None if r.role == RefRole::Operator => {
                self.lookup_operator_name_provenance(name)
            }
            QualLink::None => self.lookup_name_provenance(name, kind),
            // The scope a `decltype(e)::` or splice names is not kept
            // with the entry (WP-2828), and an unqualified walk would be
            // the wrong lookup: no provenance.
            QualLink::Specifier => return None,
            QualLink::Global => self.lookup_qualified_walk(self.ast.tu, name, kind, true),
            QualLink::Entry(q) => {
                let ctx = self.written_qualifier_scope(self.ast.written_refs.get(q).entity?)?;
                if r.role == RefRole::UsingDecl {
                    // As the declarator's own lookup: a base's
                    // injected-class-name is found too.
                    self.lookup_using_target_walk(ctx, name, true)
                } else {
                    self.lookup_qualified_walk(ctx, name, kind, true)
                }
            }
        })
    }

    /// A namespace-qualified row's actual lookup context. The written
    /// reference still names its alias; paths start at the aliased namespace.
    fn written_namespace_qualifier(&self, id: WrittenRefId, r: &WrittenRef) -> Option<DeclId> {
        if r.flags & REF_MEMBER != 0 {
            return None;
        }
        let ns = match r.qualifier.link() {
            QualLink::Global => self.ast.tu,
            QualLink::Entry(q) => {
                self.written_qualifier_scope(self.ast.written_refs.get(q).entity?)?
            }
            QualLink::Specifier => self.ast.written_refs.specifier_namespace(id)?,
            QualLink::None => return None,
        };
        matches!(self.kind_of(ns), DeclKind::Namespace | DeclKind::TranslationUnit)
            .then(|| self.ast.first(ns))
    }

    /// A namespace-name route names the declaration that lookup found as
    /// written, including an alias rather than its target namespace.
    /// `def_only`: the first component of a member-access qualifier that a
    /// specialization can look up in the object's class again, whose routes
    /// prove nothing (spec/ast.md §18.16.9, WP-5764).
    fn record_unqualified_namespace_routes(
        &mut self,
        id: WrittenRefId,
        captured: WrittenNamespaceWalk,
        def_only: Option<DefOnlyObject>,
    ) {
        let mark = self.ast.written_refs.route_path_mark();
        let WrittenNamespaceWalk { name, raws, ambiguous, walk } = captured;
        let mut routes = Vec::new();
        let mut flags = 0;
        if let Some(walk) = walk {
            let key = |raw| self.ast.first(self.ast.strip_shadow(raw));
            let keys: FxHashSet<_> = raws.iter().map(|&raw| key(raw)).collect();
            let original = self.ast.written_refs.get(id).entity;
            if original.is_none_or(|d| keys.contains(&key(d))) {
                let own = (!walk.in_block).then(|| {
                    walk.scope.map_or_else(Vec::new, |scope| self.namespace_scope_raws(scope, name))
                });
                let raws_from_scope = own.as_deref().unwrap_or(&walk.block_raws);
                let (found, complete) =
                    self.collect_ordinary_routes_for_keys(&walk, raws_from_scope, |key| {
                        keys.contains(&key)
                    });
                let reached: FxHashSet<_> = found.iter().map(|route| route.found).collect();
                if complete && raws.iter().all(|raw| reached.contains(raw)) {
                    routes = found;
                    flags = ROUTES_COMPLETE | if ambiguous { ROUTES_AMBIGUOUS } else { 0 };
                }
            }
        }
        if let Some(object) = def_only {
            self.ast.written_refs.record_def_only_routes(id, object, mark, &routes, flags);
            return;
        }
        let set = self.ast.written_refs.intern_routes(&[name], &routes, flags);
        self.ast.written_refs.set_routes(id, set);
    }

    /// The object when `q` is chained from an unrooted first NNS
    /// component after `.`/`->` that a specialization can look up again
    /// (WP-5523, WP-5764).
    fn dep_member_root_object(&self, mut q: RefQualifier) -> Option<DefOnlyObject> {
        if self.written_walk_prov.dep_member_nns_entries.is_empty() {
            return None;
        }
        loop {
            match q.link() {
                QualLink::Entry(id) => {
                    let object = self.written_walk_prov.dep_member_nns_entries.get(&id);
                    if object.is_some() {
                        return object.copied();
                    }
                    let next = self.ast.written_refs.get(id).qualifier;
                    if matches!(next.link(), QualLink::Entry(n) if n.index() >= id.index()) {
                        return None;
                    }
                    q = next;
                }
                _ => return None,
            }
        }
    }

    /// The qualified walk keeps every final raw candidate, even when
    /// overload resolution chooses one or the name is ambiguous. A
    /// component behind a member-access qualifier that a specialization can
    /// look up again gets definition-only routes (spec/ast.md §18.16.9,
    /// WP-5764).
    fn record_qualified_routes(&mut self, id: WrittenRefId, ns: DeclId, p: &WalkProvenance) {
        let def_only = self.dep_member_root_object(self.ast.written_refs.get(id).qualifier);
        if def_only.is_some()
            && self.ast.written_refs.def_only_routes(id).is_some_and(|set| set.complete)
        {
            return;
        }
        let mark = self.ast.written_refs.route_path_mark();
        let Some(qualified) = &p.qualified else { return };
        if p.scope.is_none_or(|s| self.ast.first(s) != ns) {
            return;
        }
        let mut index = self.index_written_udirs(qualified.name, p);
        let mut paths = FxHashMap::default();
        let key = self.ast.written_refs.get(id).entity.map(|e| self.qualified_route_key(e));
        // A declarator that redeclares a hidden friend reaches the entity by
        // redeclaration matching alone: one route to the declaration the
        // namespace's table holds. Other hidden friends of the name are not
        // candidates, and neither is any when the declarator matches none
        // (spec/ast.md §18.16.4, WP-6391).
        let raws: Vec<DeclId> = qualified
            .raws
            .iter()
            .chain(qualified.hidden.iter().filter(|&&h| Some(self.qualified_route_key(h)) == key))
            .copied()
            .collect();
        let mut routes = Vec::with_capacity(raws.len());
        for &raw in &raws {
            let n = if p.udirs.is_empty() {
                ns
            } else if let Some(hit) = index.by_decl.get(&raw) {
                self.ast.first(hit.nominated)
            } else {
                break;
            };
            let found = self.unwrap_indirect_field(raw);
            let Some((owner, anon_steps)) = self.enclosing_ns_and_anon_steps(found) else { break };
            let target_scope = anon_steps.last().copied().unwrap_or(owner);
            let path = if let Some(&path) = paths.get(&(n, target_scope)) {
                path
            } else {
                let udir = if p.udirs.is_empty() {
                    None
                } else {
                    let key =
                        self.ast.first(self.unwrap_indirect_field(self.ast.strip_shadow(raw)));
                    let udir = self.written_indexed_udir(key, raw, &mut index);
                    let RefUdirPath::Complete(path) = udir.path else { break };
                    Some(path)
                };
                let dirs = udir.as_ref().map_or(&[][..], |p| self.ast.written_refs.udir_path(p));
                let Some(mut steps) = self.namespace_route_steps(Some(ns), dirs, owner) else {
                    break;
                };
                steps.extend(anon_steps.into_iter().map(QualStep::AnonRecord));
                let path = self.ast.written_refs.intern_qual_steps(&steps);
                paths.insert((n, target_scope), path);
                path
            };
            routes.push(Route { found, kind: RouteKind::Qualified { ns, path } });
        }
        let complete = qualified.complete
            && routes.len() == raws.len()
            && key.is_none_or(|key| {
                routes.iter().any(|rt| self.qualified_route_key(rt.found) == key)
            });
        if !complete {
            routes.clear();
        }
        let flags = if complete {
            ROUTES_COMPLETE | if qualified.ambiguous { ROUTES_AMBIGUOUS } else { 0 }
        } else {
            0
        };
        if let Some(object) = def_only {
            self.ast.written_refs.record_def_only_routes(id, object, mark, &routes, flags);
            return;
        }
        let set = self.ast.written_refs.intern_routes(&[qualified.name], &routes, flags);
        self.ast.written_refs.set_routes(id, set);
    }

    /// Type, function, and variable specializations use their template
    /// as the lookup key. A declaration can also record the pattern of a
    /// template that the namespace table held. An entity that a friend of a
    /// class template's pattern declared first is recorded as that friend,
    /// so its declarations compare by [`Ast::entity_key`] (WP-6391).
    fn qualified_route_key(&self, d: DeclId) -> DeclId {
        let d = self.unwrap_indirect_field(self.ast.strip_shadow(d));
        self.ast.described_template(d).map_or_else(
            || self.ast.entity_key(self.winner_lookup_key(d)),
            |t| self.ast.entity_key(t),
        )
    }

    /// A qualified specialization's candidate set is the definition's
    /// set, never a re-lookup in the instantiation context.
    pub(crate) fn qualified_pattern_routes(
        &mut self,
        w: WrittenRefId,
        entity: Option<DeclId>,
    ) -> Option<RouteSetId> {
        self.written_namespace_qualifier(w, self.ast.written_refs.get(w))?;
        let set = self.ast.written_refs.route_set_id(w);
        if let Some(set) = set
            && entity.is_none_or(|e| {
                let key = self.qualified_route_key(e);
                self.ast
                    .written_refs
                    .routes_of(set)
                    .iter()
                    .any(|route| self.qualified_route_key(route.found) == key)
            })
        {
            return Some(set);
        }
        let names =
            set.map_or_else(Vec::new, |s| self.ast.written_refs.lookup_names_of(s).to_vec());
        Some(self.ast.written_refs.intern_routes(&names, &[], 0))
    }

    /// Expand the captured directive path with the inline namespace steps
    /// that lookup's projected tables collapse. Verify that every holder
    /// is reached through inline children of the previous scope.
    fn namespace_route_steps(
        &self,
        mut scope: Option<DeclId>,
        dirs: &[DeclId],
        owner: DeclId,
    ) -> Option<Vec<QualStep>> {
        let mut steps = Vec::new();
        for &dir in dirs {
            let (holder, target) = self.ast.using_directive_scopes(dir)?;
            if let Some(from) = scope {
                let holder = self.ast.first(self.ast.redecl_context(holder));
                self.append_inline_route(from, holder, &mut steps)?;
            }
            steps.push(QualStep::Udir(dir));
            scope = Some(self.ast.first(target));
        }
        self.append_inline_route(scope?, owner, &mut steps)?;
        Some(steps)
    }

    fn append_inline_route(
        &self,
        from: DeclId,
        mut to: DeclId,
        steps: &mut Vec<QualStep>,
    ) -> Option<()> {
        let start = steps.len();
        while to != from {
            if steps.len() - start >= 4096 {
                return None;
            }
            let decl = self.ast.decls.get(to);
            let parent = self.ast.first(self.ast.redecl_context(decl.ctx()?));
            if !self.ast.lookup.inline_children(parent).contains(&to) {
                return None;
            }
            steps.push(QualStep::Inline(to));
            to = parent;
        }
        steps[start..].reverse();
        Some(())
    }

    /// The terminal directive for a token-less lookup selection.
    pub(crate) fn written_udir_of(
        &mut self,
        key: DeclId,
        name: DeclName,
        p: &WalkProvenance,
    ) -> Option<DeclId> {
        let index = self.index_written_udirs(name, p);
        let hit = Self::written_udir_hit(key, key, &index)?;
        self.terminal_udir(hit)
    }

    fn terminal_udir(&mut self, hit: UdirHit) -> Option<DeclId> {
        match hit.via {
            UdirVia::Directive(d) => Some(d),
            UdirVia::Namespace(h) => self.find_using_directive(h, hit.nominated),
        }
    }

    /// Indexes the visible hits once before candidate matching. A walk's
    /// order selects the first hit for each raw declaration and entity.
    pub(crate) fn index_written_udirs<'a>(
        &self,
        name: DeclName,
        p: &'a WalkProvenance,
    ) -> WrittenUdirIndex<'a> {
        if p.in_class || p.udirs.is_empty() {
            return WrittenUdirIndex::default();
        }
        let mut index = WrittenUdirIndex { arrivals: &p.udir_graph, ..Default::default() };
        let visible = |d| {
            if self.ast.decls.hidden_shadow(d).is_some() {
                None
            } else {
                self.module_visible_redecl(d)
            }
        };
        let own_raws = if p.in_block {
            p.block_raws.clone()
        } else {
            p.scope.map_or_else(Vec::new, |ns| self.namespace_scope_raws(ns, name))
        };
        for d in own_raws {
            index.own_decls.insert(d);
            if let Some(leaf) = self.ast.indirect_field_leaf(d) {
                index.own_decls.insert(leaf);
            }
            index
                .own_entities
                .insert(self.ast.first(self.unwrap_indirect_field(self.ast.strip_shadow(d))));
        }
        for &hit in &p.udirs {
            kiln_ast::expr::note_search_steps(1);
            if let Some(raw) = visible(hit.decl) {
                index.by_decl.entry(raw).or_insert(hit);
                if let Some(leaf) = self.ast.indirect_field_leaf(raw) {
                    index.by_decl.entry(leaf).or_insert(hit);
                }
                index
                    .by_entity
                    .entry(self.ast.first(self.unwrap_indirect_field(self.ast.strip_shadow(raw))))
                    .or_insert(hit);
            }
        }
        index
    }

    /// Prefer the declaration the lookup returned, preserving its shadow or
    /// visible redeclaration. The canonical entity is the fallback when a
    /// rebuilt row has no matching raw hit.
    fn written_udir_hit(
        key: DeclId,
        found: DeclId,
        index: &WrittenUdirIndex<'_>,
    ) -> Option<UdirHit> {
        if index.own_decls.contains(&found) {
            None
        } else if let Some(&hit) = index.by_decl.get(&found) {
            Some(hit)
        } else if index.own_entities.contains(&key) {
            None
        } else {
            index.by_entity.get(&key).copied()
        }
    }

    /// The terminal directive and verified first path from one lookup.
    pub(crate) fn written_udir_from_walk(
        &mut self,
        key: DeclId,
        found: DeclId,
        name: DeclName,
        p: &WalkProvenance,
    ) -> WrittenUdir {
        let mut index = self.index_written_udirs(name, p);
        self.written_indexed_udir(key, found, &mut index)
    }

    fn written_indexed_udir(
        &mut self,
        key: DeclId,
        found: DeclId,
        index: &mut WrittenUdirIndex<'_>,
    ) -> WrittenUdir {
        let Some(hit) = Self::written_udir_hit(key, found, index) else {
            return WrittenUdir::default();
        };
        let terminal = self.terminal_udir(hit);
        let nominated = self.ast.first(hit.nominated);
        let path = *index.paths.entry(nominated).or_insert_with(|| {
            let parents = index.parents.get_or_insert_with(|| {
                let mut map = FxHashMap::default();
                for a in index.arrivals {
                    kiln_ast::expr::note_search_steps(1);
                    map.entry(a.to).or_insert(a.from);
                }
                map
            });
            self.first_udir_path(nominated, parents)
        });
        WrittenUdir { terminal, path }
    }

    /// Keeps directive provenance from a dependent name's original lookup.
    pub(crate) fn note_pattern_udir_from_index(
        &mut self,
        id: WrittenRefId,
        key: DeclId,
        found: DeclId,
        index: &mut WrittenUdirIndex<'_>,
    ) {
        let udir = self.written_indexed_udir(key, found, index);
        if let Some(d) = udir.terminal {
            self.ast.written_refs.note_pattern_udir(id, key, d);
        }
        self.ast.written_refs.note_pattern_udir_path(id, key, udir.path);
    }

    /// Follow the original first arrivals backwards from the hit. The
    /// namespace at every non-root arrival was reached earlier. This
    /// walk has its own failure state, independent of the route-set budget.
    fn first_udir_path(
        &mut self,
        mut n: DeclId,
        parents: &FxHashMap<DeclId, UdirFrom>,
    ) -> RefUdirPath {
        let mut path = Vec::new();
        for _ in 0..parents.len() {
            let Some(&from) = parents.get(&n) else { break };
            kiln_ast::expr::note_search_steps(1);
            let (via, prev) = match from {
                UdirFrom::Root { via, .. } => (via, None),
                UdirFrom::Ns(h) => (UdirVia::Namespace(h), Some(h)),
            };
            let d = match via {
                UdirVia::Directive(d) => Some(d),
                UdirVia::Namespace(h) => self.using_directive_decls(h, n).iter().copied().min(),
            };
            let Some(d) = d.filter(|&d| {
                self.kind_of(d) == DeclKind::UsingDirective
                    && self.ast.using_target(d).is_some_and(|x| self.ast.first(x) == n)
            }) else {
                break;
            };
            path.push(d);
            if let Some(parent) = prev {
                n = self.ast.first(parent);
            } else {
                path.reverse();
                return self
                    .ast
                    .written_refs
                    .intern_udir_path(&path)
                    .map_or(RefUdirPath::FailClosed, RefUdirPath::Complete);
            }
        }
        RefUdirPath::FailClosed
    }

    /// The class a class, class template or specialization `d` names.
    fn written_class_of(&self, d: DeclId) -> Option<DeclId> {
        match self.kind_of(d) {
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => Some(d),
            DeclKind::ClassTemplate => self.pattern_of(d),
            _ => None,
        }
    }

    /// True when some using-directive exists that a lookup could use.
    pub(crate) fn any_using_directive(&self) -> bool {
        !self.ast.lookup.has_no_using_directives()
            || self.scopes.iter().any(|s| s.is_local() && !s.using_dirs.is_empty())
    }

    /// True when `d` is declared in a namespace scope (through linkage
    /// specifications, `export` and unscoped enumerations), where a
    /// using-directive can make it visible.
    pub(crate) fn in_namespace_scope(&self, d: DeclId) -> bool {
        let mut cur = self.ast.decls.get(d).ctx();
        for _ in 0..64 {
            let Some(c) = cur else { return false };
            if self.ast.is_transparent(c) || self.ast.is_anonymous_record(c) {
                cur = self.ast.decls.get(c).ctx();
                continue;
            }
            return matches!(self.kind_of(c), DeclKind::Namespace | DeclKind::TranslationUnit);
        }
        false
    }

    /// The scope a qualifier component naming `q` designates: a namespace
    /// (an alias's target), or a class's definition.
    fn written_qualifier_scope(&self, q: DeclId) -> Option<DeclId> {
        let q = self.ast.resolve_alias(q);
        match self.kind_of(q) {
            DeclKind::Namespace => Some(q),
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => Some(self.ast.primary_context(q)),
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let t = self.ast.decls.get(q).ty()?;
                let c = self.ast.types.as_record(t)?;
                Some(self.ast.primary_context(c))
            }
            _ => None,
        }
    }

    /// The using-directive in namespace `holder` (its reopenings, linkage
    /// specifications and inline namespaces) that nominates `nominated`,
    /// earliest first; cached (spec/ast.md §18.7.3).
    fn find_using_directive(&mut self, holder: DeclId, nominated: DeclId) -> Option<DeclId> {
        self.using_directive_decls(holder, nominated).first().copied()
    }

    /// The using-directives in namespace `holder` (a primary context: its
    /// reopenings, linkage specifications, `export` blocks and inline
    /// namespaces) that nominate `nominated` (spec/ast.md §18.16.4,
    /// WP-3961). The holder's members are scanned once into
    /// `written_walk_prov.udir_decls`, which later directives extend.
    fn using_directive_decls(&mut self, holder: DeclId, nominated: DeclId) -> &[DeclId] {
        let holder = self.ast.first(holder);
        let nominated = self.ast.first(nominated);
        if !self.written_walk_prov.udir_decls.contains_key(&holder) {
            let mut map: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
            self.scan_directives_into(holder, 0, &mut map);
            self.written_walk_prov.udir_decls.insert(holder, map);
        }
        self.written_walk_prov
            .udir_decls
            .get(&holder)
            .and_then(|m| m.get(&nominated))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Every using-directive of namespace `ns` (its reopenings and inline
    /// namespaces), keyed by nominated namespace (first declaration).
    fn scan_directives_into(
        &self,
        ns: DeclId,
        depth: u32,
        map: &mut FxHashMap<DeclId, Vec<DeclId>>,
    ) {
        if depth > 32 {
            return;
        }
        let mut opened: Vec<DeclId> = self.ast.redecls_of(ns).collect();
        opened.reverse();
        for r in opened {
            self.scan_member_directives_into(r, 0, map);
        }
        let inline: Vec<DeclId> = self.ast.lookup.inline_children(self.ast.first(ns)).to_vec();
        for c in inline {
            self.scan_directives_into(c, depth + 1, map);
        }
    }

    fn scan_member_directives_into(
        &self,
        ctx: DeclId,
        depth: u32,
        map: &mut FxHashMap<DeclId, Vec<DeclId>>,
    ) {
        if depth > 32 {
            return;
        }
        for m in self.ast.decls.members(ctx) {
            match self.kind_of(m) {
                DeclKind::UsingDirective => {
                    if let Some(n) = self.ast.using_target(m) {
                        map.entry(self.ast.first(n)).or_default().push(m);
                    }
                }
                DeclKind::LinkageSpec | DeclKind::Export => {
                    self.scan_member_directives_into(m, depth + 1, map);
                }
                _ => {}
            }
        }
    }

    /// Notes namespace-scope using-directive `d` of namespace `ctx`
    /// nominating `nominated` in the directive index of every scanned
    /// holder that sees it (`ctx` and the namespaces it is an inline member
    /// of, as [`kiln_ast::Ast::add_using_directive`] records it; WP-3961).
    pub(crate) fn note_udir_decl(&mut self, ctx: DeclId, nominated: DeclId, d: DeclId) {
        if self.written_walk_prov.udir_decls.is_empty() {
            return;
        }
        let nominated = self.ast.first(nominated);
        let mut cur = self.ast.first(self.ast.primary_context(self.ast.redecl_context(ctx)));
        for _ in 0..4096 {
            if let Some(m) = self.written_walk_prov.udir_decls.get_mut(&cur) {
                let v = m.entry(nominated).or_default();
                if !v.contains(&d) {
                    v.push(d);
                }
            }
            let inline =
                self.ast.decls.namespace(cur).is_some_and(kiln_ast::decl::NamespaceData::is_inline);
            match self.ast.decls.get(cur).ctx() {
                Some(p) if inline => {
                    cur = self.ast.first(self.ast.primary_context(self.ast.redecl_context(p)));
                }
                _ => return,
            }
        }
    }

    /// The name `early` resolved to is resolved once more, to `to`
    /// (possibly under parentheses or `&`): a function template-id
    /// re-resolved against its target ([over.over]/1,
    /// [`Self::retarget_template_id`]). Its entry follows, so it names
    /// what the expression names (the join, spec/ast.md §18.11.1), and
    /// updates its using-directive provenance and lookup routes from the
    /// original overload walk (WP-4964).
    pub(crate) fn repoint_written_name(&mut self, early: ExprId, to: ExprId) {
        if !self.records_written_refs() {
            return;
        }
        if let Some(cap) = self.nttp_resolve.capture.last_mut()
            && cap.capture_repoints
            && self.inst.stack.len() == cap.inst_depth
        {
            cap.repoints.push((early, to));
            return;
        }
        if !self.inst.stack.is_empty() {
            self.repoint_written_spec(early, to);
            return;
        }
        self.repoint_primary_written_name(early, to, false);
    }

    /// Re-points a primary `written_refs` entry from `early` to `to` directly
    /// (also used when committing a non-dependent default template argument
    /// even inside an outer instantiation frame, WP-5027). When `search_all`
    /// is true, falls back beyond [`kiln_ast::written_refs::REPOINT_WINDOW`].
    pub(crate) fn repoint_primary_written_name(
        &mut self,
        early: ExprId,
        to: ExprId,
        search_all: bool,
    ) {
        if !self.records_written_refs() {
            return;
        }
        let (Target::Decl(old, _), Target::Decl(new, found)) =
            (self.written_target(early), self.written_target(self.addr_operand(to)))
        else {
            return;
        };
        let lo = self.ast.exprs.get(early).loc();
        let ule = self.ovl.template_id_refs.get(&early).copied();
        let cache_key = ule.unwrap_or(early);
        let id = if let Some(&cached) = self.written_walk_prov.early_tid_entries.get(&cache_key) {
            match cached {
                None => return,
                Some(id) if id.index() < self.ast.written_refs.len() => {
                    let r = self.ast.written_refs.get(id);
                    if r.range.lo == lo || self.ast.written_refs.name_lo(id) == lo {
                        if old != new && r.entity == Some(new) {
                            return;
                        }
                        self.ast.written_refs.repoint_id(id, old, new, found)
                    } else {
                        None
                    }
                }
                Some(_) => None,
            }
        } else {
            let found_id = ule
                .and_then(|u| self.written_walk_prov.unconfirmed_tid_routes.get(&u).copied())
                .and_then(|id| self.ast.written_refs.repoint_id(id, old, new, found))
                .or_else(|| self.ast.written_refs.repoint(lo, old, new, found))
                .or_else(|| {
                    search_all
                        .then(|| self.ast.written_refs.find_entry_with_entity(lo, old))
                        .flatten()
                        .and_then(|id| self.ast.written_refs.repoint_id(id, old, new, found))
                });
            if search_all || found_id.is_some() {
                self.written_walk_prov.early_tid_entries.insert(cache_key, found_id);
            }
            found_id
        };
        let Some(id) = id else {
            return;
        };
        let r = *self.ast.written_refs.get(id);
        if let Some(u) = ule {
            self.written_walk_prov.unconfirmed_tid_routes.remove(&u);
        }
        let same_key = self.winner_lookup_key(old) == self.winner_lookup_key(new);
        // Unqualified class-member template-ids need no route refresh here
        // (WP-4974): `old` and `new` come from the same unqualified
        // `lookup_in_class_unqual` scope, so `note_function_name_routes`
        // already attached the identical `implicit_member_entry_routes` set
        // for `(old, old_found)` (same name, class context, and
        // `semantic_parent` of `found`); class-template pattern members stay
        // unresolved until instantiation (WP-4971) and dispatch to
        // `repoint_written_spec` above. A member found in a non-dependent
        // base of a class template (or through a using-declaration naming
        // one) is resolved early and reaches this parse-time path too; the
        // refresh stays redundant there because `old` and `new` come from
        // the same lookup stop (`implicit_member_lookup_final` gives the
        // same answer for both).
        if let Some(name) = self.unqualified_function_name(&r, new) {
            if same_key && self.ast.written_refs.routes_complete(id) {
                return;
            }
            let cand = ule.and_then(|u| self.find_written_name_candidate(u, new, true));
            let key = self.winner_lookup_key(new);
            if let Some(c) = cand.as_ref() {
                self.set_written_udir(id, c.udir);
            } else {
                let udir_key = self.ast.first(self.ast.strip_shadow(r.found.unwrap_or(new)));
                let terminal = self.ast.written_refs.pattern_udir(id, udir_key);
                self.ast.written_refs.set_using_directive(id, terminal);
            }
            let set = cand
                .and_then(|c| c.routes)
                .unwrap_or_else(|| self.pattern_function_name_routes(id, key, name));
            self.ast.written_refs.set_routes(id, set);
        } else if self.written_namespace_qualifier(id, &r).is_some() && !same_key {
            let udir =
                ule.and_then(|u| self.qualified_written_udir(&r, u, true)).unwrap_or_default();
            self.set_written_udir(id, udir);
            let key = self.qualified_route_key(new);
            let covered = self.ast.written_refs.routes_complete(id)
                && self
                    .ast
                    .written_refs
                    .routes(id)
                    .iter()
                    .any(|rt| self.qualified_route_key(rt.found) == key);
            if !covered {
                let name = self.ast.decls.get(self.winner_lookup_key(new)).name();
                let names: Vec<DeclName> =
                    (name != DeclName::EMPTY).then_some(name).into_iter().collect();
                let set = self.ast.written_refs.intern_routes(&names, &[], 0);
                self.ast.written_refs.set_routes(id, set);
            }
        }
    }

    /// The overload set `from` goes on as the set `to`.
    #[inline]
    pub(crate) fn retarget_written_ref(&mut self, from: ExprId, to: ExprId) {
        if self.inst.stack.is_empty() {
            if self.ast.written_refs.has_pending() || self.ast.written_refs.has_pattern_nodes() {
                self.ast.written_refs.retarget(from, to);
            }
        } else if self.ast.written_refs.has_spec_pending()
            || self.ast.written_refs.has_pattern_nodes()
        {
            self.ast.written_refs.retarget_spec(from, to);
        }
    }

    /// The table position and declaration count, for
    /// [`claim_written_refs`](Self::claim_written_refs). Taken whether or
    /// not names are recorded: the same claims decide closure owners
    /// (spec/ast.md §5.9).
    #[inline]
    pub fn written_ref_mark(&self) -> Option<RefMark> {
        Some(self.ast.written_ref_mark())
    }

    /// Initial canonical owner for a function-prototype `ParmVar` parsed at
    /// the current lexical context, or `None` when inside a non-owning scope
    /// (`TranslationUnit`, `Namespace`, `LinkageSpec`, `Export`) or an
    /// out-of-line declarator qualifier scope (`S::f`), so the parameter stays
    /// pending until a real declaration claims it (spec/ast.md §18.3.2).
    fn proto_param_initial_owner(&self) -> Option<DeclId> {
        let ctx = self.written_holder_ctx();
        kiln_ast::written_refs::WrittenRefs::is_valid_prototype_param_owner_kind(self.kind_of(ctx))
            .then_some(ctx)
    }

    /// Records a function-prototype `ParmVar` (one created for a function type
    /// that does not declare a function or lambda) so the enclosing
    /// declaration's claim attaches its canonical text owner (spec/ast.md
    /// §18.3.2, WP-4702).
    #[inline]
    pub fn note_written_proto_param(&mut self, param: DeclId) {
        if self.records_written_refs() && self.inst.stack.is_empty() {
            let owner = self.proto_param_initial_owner();
            self.ast.written_refs.note_prototype_param(param, owner);
        }
    }

    /// Resolves `d` to a real non-`ParmVar`, non-scope canonical text owner
    /// and claims any function-prototype `ParmVar`s created after `decls` that
    /// are pending or whose current owner existed at or before `decls`
    /// (spec/ast.md §18.3.2, WP-4702).
    fn claim_proto_params_for(&mut self, decls: u32, d: DeclId) {
        let d = match self.ast.template_info(d) {
            Some(i) => i.pattern.unwrap_or(d),
            None => d,
        };
        let owner = if self.kind_of(d) == DeclKind::ParmVar {
            // Only an already-adopted function or friend parameter (e.g. a
            // late-parsed default argument) forwards to its owning declaration;
            // an unadopted parameter waits for the enclosing non-ParmVar
            // declaration so nested prototypes never link to a ParmVar.
            if !self.unowned_params.contains(&d)
                && let Some(ctx) = self.ast.decls.get(d).ctx()
                && (self.kind_of(ctx).is_function() || self.kind_of(ctx) == DeclKind::Friend)
            {
                ctx
            } else {
                return;
            }
        } else if kiln_ast::written_refs::WrittenRefs::is_valid_prototype_param_owner_kind(
            self.kind_of(d),
        ) {
            d
        } else {
            return;
        };
        self.ast.written_refs.claim_prototype_params(decls, owner);
    }

    /// Claims function-prototype `ParmVar`s created after `decls` for
    /// declaration `d` without changing `WrittenRef::enclosing` rows (e.g.
    /// non-template tag head attributes; spec/ast.md §18.3.2, WP-4702).
    #[inline]
    pub fn claim_written_proto_params(&mut self, decls: u32, d: Option<DeclId>) {
        if let Some(d) = d
            && self.records_written_refs()
        {
            self.claim_proto_params_for(decls, d);
        }
    }

    /// Declaration `d` claims the names recorded since `m` (spec/ast.md
    /// §18.3) and the closures created since (§5.9).
    #[inline]
    pub fn claim_written_refs(&mut self, m: Option<RefMark>, d: Option<DeclId>) {
        if let (Some(m), Some(d)) = (m, d) {
            if self.records_written_refs() {
                self.ast.written_refs.claim(m, d);
                self.claim_proto_params_for(m.decls, d);
            }
            self.claim_closures(m.decls, d);
        }
    }

    /// Declaration `d` claims the written-reference entries in `entries` and
    /// token-less rows in `token_less` recorded during a pre-annotated
    /// lookahead scope (WP-4149).
    #[inline]
    pub fn claim_written_ref_range(
        &mut self,
        entries: std::ops::Range<usize>,
        token_less: std::ops::Range<usize>,
        decls: u32,
        d: Option<DeclId>,
    ) {
        if let Some(d) = d
            && self.records_written_refs()
        {
            self.ast.written_refs.claim_range(entries, token_less, decls, d);
            self.claim_proto_params_for(decls, d);
        }
    }

    /// Declaration `d` claims the names recorded since `m`, not the
    /// closures: an enumerator and a `static_assert`, whose closures keep
    /// the lexical context (spec/ast.md §5.9, §18.3).
    #[inline]
    pub fn claim_written_names(&mut self, m: Option<RefMark>, d: Option<DeclId>) {
        if let (Some(m), Some(d)) = (m, d)
            && self.records_written_refs()
        {
            self.ast.written_refs.claim(m, d);
            self.claim_proto_params_for(m.decls, d);
        }
    }

    /// [`claim_written_refs`](Self::claim_written_refs) by the template
    /// parameter just parsed since `m` (closures only: a template
    /// parameter's names are its template's, spec/ast.md §18.3).
    #[inline]
    pub fn claim_template_param(&mut self, m: Option<RefMark>) {
        if let Some(m) = m {
            self.claim_template_param_closures(m.decls);
        }
    }

    /// The innermost template head opened since `m` is closed: the
    /// templated declaration it declared claims the head's names (its
    /// parameters' types and default arguments, its requires-clause;
    /// spec/ast.md §18.3) and the closures of its requires-clause (§5.9).
    /// The names go to `parsed` (the declaration the head's
    /// simple-declaration declared, its pattern for a template) when no
    /// template owns the head's parameter list: a class template partial
    /// specialization, an out-of-line member of a class template.
    #[inline]
    pub fn claim_template_head(&mut self, m: Option<RefMark>, parsed: Option<DeclId>) {
        if let Some(m) = m {
            self.claim_template_head_closures(m.decls);
            if self.records_written_refs() && self.ast.written_refs.has_unclaimed(m) {
                let templated = |d: DeclId| match self.ast.template_info(d) {
                    Some(i) => i.pattern.unwrap_or(d),
                    None => d,
                };
                let o = self.template_head_owner(m.decls).or_else(|| parsed.map(templated));
                if let Some(o) = o {
                    self.ast.written_refs.claim(m, o);
                    self.claim_proto_params_for(m.decls, o);
                }
            }
        }
    }

    /// The holder a name recorded now gets before any claim (spec/ast.md
    /// §18.3): the lexical context, unwinding any active out-of-line
    /// declarator qualifier scope (`S::f`, entered for lookup only and not
    /// lexically enclosing the declarator) and any requires-expression
    /// parameter scope (which is not a declaration a reader names).
    pub(crate) fn written_holder_ctx(&self) -> DeclId {
        let mut ctx = self.ctx;
        let mut dr_len = self.declarator_records.len();
        loop {
            if self.kind_of(ctx) == DeclKind::RequiresExprBody
                && let Some(c) = self.ast.decls.get(ctx).ctx()
            {
                ctx = c;
                continue;
            }
            if let Some(pos) =
                self.declarator_records[..dr_len].iter().rposition(|dr| dr.ctx == ctx)
            {
                ctx = self.declarator_records[pos].saved_ctx;
                dr_len = pos;
                continue;
            }
            break;
        }
        ctx
    }

    pub(crate) fn push_written_ref(
        &mut self,
        range: Span,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        role: RefRole,
        qualifier: RefQualifier,
        flags: u8,
    ) -> Option<WrittenRefId> {
        let at = self.measure_written_name(range);
        self.push_written_ref_at(at, entity, found, role, qualifier, flags)
    }

    /// [`push_written_ref`](Self::push_written_ref) for a name measured
    /// already ([`Sema::measure_written_name`]).
    pub(crate) fn push_written_ref_at(
        &mut self,
        at: MeasuredName,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        role: RefRole,
        qualifier: RefQualifier,
        flags: u8,
    ) -> Option<WrittenRefId> {
        let range = at.written;
        let id = self.push_written_ref_row(at, entity, found, role, qualifier, flags)?;
        let ns = self.written_namespace_qualifier(id, self.ast.written_refs.get(id));
        let captured = self.written_walk_prov.declarators.remove(&range.lo);
        if let Some(walk) = self.written_walk_prov.namespace_names.remove(&range.lo)
            && qualifier.link() == QualLink::None
            && matches!(role, RefRole::Nns | RefRole::UsingDirective | RefRole::NamespaceAlias)
        {
            let def_only = self.written_walk_prov.nns_dep_member_first.map(|first| first.object);
            if def_only.is_some() || !self.written_walk_prov.nns_member_class_found {
                self.record_unqualified_namespace_routes(id, walk, def_only);
            }
        }
        if let (Some(ns), Some(p)) = (ns, captured) {
            self.record_qualified_routes(id, ns, &p);
            let udir = entity.filter(|_| qualifier.link() != QualLink::Specifier).and_then(|d| {
                let name = p.qualified.as_ref()?.name;
                let raw = found.unwrap_or(d);
                let key = self.ast.first(self.ast.strip_shadow(raw));
                Some(self.written_udir_from_walk(key, raw, name, &p))
            });
            self.fill_written_provenance_with_udir(id, Some(udir.unwrap_or_default()));
        } else if entity.is_some() || ns.is_some() {
            self.fill_written_provenance(id);
        }
        Some(id)
    }

    fn push_written_ref_row(
        &mut self,
        at: MeasuredName,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        role: RefRole,
        qualifier: RefQualifier,
        flags: u8,
    ) -> Option<WrittenRefId> {
        let enclosing = Some(self.written_holder_ctx());
        let MeasuredName { written, range, exact } = at;
        let written_lo = written.lo;
        let flags = if exact { flags } else { flags | REF_INEXACT };
        let extra_flags = if flags & REF_DEPENDENT != 0
            && entity.is_none()
            && self.ast.written_refs.is_dependent_type_qualifier(qualifier)
        {
            REF_DEPENDENT_TYPE_MEMBER
        } else {
            0
        };
        let mut r = WrittenRef {
            range,
            entity,
            found,
            enclosing,
            qualifier,
            role,
            flags,
            extra_flags,
            how: RefLookup::None,
        };
        r.how = r.default_how();
        // The range contract (spec/ast.md §18.2.1, WP-3866): a name's
        // range is half-open, `lo <= hi` in one location space.
        debug_assert!(
            !self.ast.written_refs.is_on()
                || kiln_ast::written_refs::range_fault(self.diags.sm(), range)
                    .is_none_or(|f| { !matches!(f, RangeFault::Invalid | RangeFault::NotOrdered) }),
            "written reference {role:?} at {range:?} breaks the range contract"
        );
        // A label is not looked up ([stmt.label]), nor a dependent name in
        // a dependent scope before the instantiation ([temp.dep.type]/6);
        // an operator's lookup and a designator's member search run after
        // the parser left the token, and note their own marks
        // (spec/ast.md §18.17.1). Marks are keyed by the tokens as the
        // parser read them, not by the mapped range.
        let w = match role {
            _ if !self.records_ref_marks() => kiln_ast::written_refs::MARK_NO_CONTEXT,
            _ if role == RefRole::Label
                || (flags & REF_DEPENDENT != 0 && self.written_qualifier_dependent(qualifier)) =>
            {
                let _ = self.take_lookup_mark(written.hi);
                kiln_ast::written_refs::MARK_NO_CONTEXT
            }
            RefRole::Operator | RefRole::Designator => {
                self.take_own_lookup_mark(written.lo, written.hi)
            }
            _ => self.take_lookup_mark(written.hi),
        };
        let id = self.ast.written_refs.push_marked(r, w)?;
        #[cfg(debug_assertions)]
        if let Some(d) = entity
            && flags & REF_DEPENDENT == 0
            && !matches!(
                role,
                RefRole::Redecl
                    | RefRole::SpecTarget
                    | RefRole::UsingDecl
                    | RefRole::UsingDirective
                    | RefRole::NamespaceAlias
                    | RefRole::Label
                    | RefRole::Elaborated
            )
        {
            self.audit_named_row_target(d, range.lo);
        }
        if self.has_open_declared_performer() {
            self.ast.written_refs.note_written_row_under_declared_performer();
        }
        if range.lo != written_lo {
            // The expression keeps its own location for the join
            // (spec/ast.md §18.11.1).
            self.ast.written_refs.set_expr_lo(id, written_lo);
        }
        self.ast.written_refs.link_object_site(id);
        self.note_specifier_member_routes(id, qualifier, None);
        Some(id)
    }

    /// Notes a token the parser consumed (spec/ast.md §18.2.1; called
    /// only while the table is on).
    pub fn note_consumed_token(&mut self, span: Span) {
        self.recent_toks.push(span);
    }

    /// The range a name written at `range` is recorded with, and whether
    /// it is exact (spec/ast.md §18.2.1). A name whose tokens come from
    /// different location spaces (an operator-function-id whose
    /// `operator` a macro spells, `==` written in the file) is mapped into
    /// one by [`SourceManager::one_space_range`]. Exact only when its
    /// tokens are all among the parser's recent ones, each gap between
    /// two of them is blank ([`blank_between`]) and the mapping succeeds
    /// (which also checks that a macro argument the first token begins,
    /// or the last ends, has nothing else written at that edge);
    /// a name no longer all kept is exact only as one token. Otherwise
    /// the range is the name's first token, flagged [`REF_INEXACT`]:
    /// still a valid range, and never one that takes in text of other
    /// tokens.
    ///
    /// Measured when the name is recorded, or earlier, when the parser
    /// finishes a name it records only later (a declarator-id, WP-4973):
    /// then a long parameter list, attribute, trailing return type,
    /// requires-clause, exception specification or body after the name
    /// leaves its entry exact.
    pub fn measure_written_name(&self, range: Span) -> MeasuredName {
        let (mapped, exact) = self.written_range(range);
        MeasuredName { written: range, range: mapped, exact }
    }

    /// [`Self::measure_written_name`]'s range and exactness.
    fn written_range(&self, range: Span) -> (Span, bool) {
        let sm = self.diags.sm();
        let ring = &self.recent_toks;
        let first = match ring.name_tokens(range) {
            Some((last, first)) => {
                let blank =
                    (last..first).all(|k| blank_between(sm, ring.back(k + 1).hi, ring.back(k).lo));
                if blank && let Some(r) = sm.one_space_range(range) {
                    return (r, true);
                }
                ring.back(first)
            }
            // The name's tokens are no longer all kept (longer than the
            // window, or recorded later): exact only as one token.
            None => match self.token_end(range.lo) {
                Some(end) if end == range.hi => match sm.one_space_range(range) {
                    Some(r) => return (r, true),
                    None => Span::new(range.lo, end),
                },
                Some(end) => Span::new(range.lo, end),
                // No token found at the start: an empty range there, in
                // one location space whatever the ends were.
                None => Span::new(range.lo, range.lo),
            },
        };
        (first, false)
    }

    /// What the name expression `e` (implicit conversions peeled)
    /// resolved to.
    pub(crate) fn written_target(&self, mut e: ExprId) -> Target {
        let exprs = &self.ast.exprs;
        loop {
            let n = exprs.get(e);
            match n.kind() {
                ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr | ExprKind::ParenExpr => {
                    e = exprs.operand(e);
                }
                // `ts...[0]` names the pack its id-expression names, as
                // `ts...` does (clang's `PackIndexingExpr` holds a
                // `DeclRefExpr` to it): only the indexing is dependent
                // (WP-2721, spec/ast.md §18.5).
                ExprKind::PackIndexingExpr => match ExprId::try_new(n.a()) {
                    Some(p) => e = p,
                    None => return Target::Unresolved,
                },
                // An overloaded member access is a `MemberExpr` of the
                // overload type with its set on the side (`member_overload`).
                ExprKind::MemberExpr
                    if n.ty() == QualType::OVERLOAD && self.ovl.members.contains_key(&e) =>
                {
                    return Target::Overloaded(e);
                }
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let found = exprs.decl_ref_extra(e).and_then(|x| x.found_decl);
                    return Target::Decl(exprs.decl(e), found);
                }
                ExprKind::UnresolvedLookupExpr | ExprKind::UnresolvedMemberExpr => {
                    return Target::Overloaded(e);
                }
                ExprKind::CXXPseudoDestructorExpr => {
                    return Target::Type(exprs.pseudo_destructor(e).2);
                }
                ExprKind::ConceptSpecializationExpr => {
                    return DeclId::try_new(n.a()).map_or(Target::Unresolved, Target::Concept);
                }
                ExprKind::DependentScopeDeclRefExpr | ExprKind::CXXDependentScopeMemberExpr => {
                    return Target::Dependent(e);
                }
                // A name whose lookup failed (or a member name after an
                // invalid object expression) built a recovery expression,
                // type-dependent like clang's but not a dependent name:
                // `UNRESOLVED`, in a template pattern too (spec/ast.md
                // §18.2).
                ExprKind::RecoveryExpr => return Target::Unresolved,
                _ if n.is_type_dependent() || n.is_value_dependent() => {
                    return Target::Dependent(e);
                }
                _ => return Target::Unresolved,
            }
        }
    }

    /// True when `ty` is a placeholder for a deduced class type (a class
    /// template named for argument deduction, [dcl.type.class.deduct]).
    pub fn written_is_ctad(&self, ty: QualType) -> bool {
        let mut ty = ty;
        for _ in 0..8 {
            match self.ast.types.view(ty.ty()) {
                TypeView::Elaborated { named, .. } => ty = named,
                TypeView::DeducedTemplateSpecialization { .. } => return true,
                _ => return false,
            }
        }
        false
    }

    /// The declaration a type named in a nested-name-specifier denotes
    /// (and the using-shadow it was found through).
    pub(crate) fn written_type_entity(
        &self,
        ty: QualType,
        depth: u32,
    ) -> Option<(DeclId, Option<DeclId>)> {
        if depth > 8 {
            return None;
        }
        let types = &self.ast.types;
        match types.view(ty.ty()) {
            TypeView::Typedef { decl: d, .. }
            | TypeView::TemplateTypeParm(d)
            | TypeView::InjectedClassName { pattern: d, .. }
            | TypeView::Record(d)
            | TypeView::Enum(d) => Some((d, None)),
            TypeView::Using { shadow, underlying } => {
                self.written_type_entity(underlying, depth + 1).map(|(d, _)| (d, Some(shadow)))
            }
            TypeView::Elaborated { named, .. } => self.written_type_entity(named, depth + 1),
            TypeView::TemplateSpecialization { name, .. }
            | TypeView::DeducedTemplateSpecialization { name, .. } => {
                self.written_template_decl(name)
            }
            // `Ts...[i]` names the pack `Ts`; substituted, its element
            // (WP-3582).
            TypeView::PackIndexing { selected: Some(s), .. } => {
                self.written_type_entity(s, depth + 1)
            }
            TypeView::PackIndexing { pattern, .. } => self.written_type_entity(pattern, depth + 1),
            _ => types.as_record(ty).or_else(|| types.as_enum(ty)).map(|d| (d, None)),
        }
    }

    fn written_template_decl(
        &self,
        mut n: kiln_ast::TemplateNameId,
    ) -> Option<(DeclId, Option<DeclId>)> {
        for _ in 0..8 {
            match self.ast.types.template_name_view(n) {
                TemplateName::Template(d) | TemplateName::TemplateTemplateParm { decl: d, .. } => {
                    return Some((d, None));
                }
                TemplateName::Qualified { underlying, .. } => n = underlying,
                _ => return None,
            }
        }
        None
    }
}
