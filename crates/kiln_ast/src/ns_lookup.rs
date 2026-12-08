//! Qualified lookup into a namespace on the finished unit
//! ([namespace.qual]/2; spec/ast.md §4.3.1, WP-3848).
//!
//! [`lookup_in_namespace`] answers `N::name` from the `Ast` alone, after
//! the translation unit, with no live sema: the found set of
//! [namespace.qual]/2 as of the end of the unit, each declaration with
//! how it became visible ([`NsHow`]). A counterfactual view
//! ([`NsCounterfactual`]) answers what the lookup would find if namespaces
//! were created or re-homed and declarations (using-directives,
//! using-declarations and namespace aliases included) were added to or
//! removed from namespaces: a tooling client moving declarations. kiln
//! applies the hiding, the directive closure and the using-declarations
//! (recomputed by their point of declaration); the client does not.
//! Under a view the answer is exact or refused, never approximated: a
//! using-declaration set kiln cannot recompute is flagged
//! ([`NsUsingSet::NotRecomputed`]), a lookup through a using-directive
//! whose written name the view may change is an error
//! ([`NsViewError::Unanswerable`]). [`resolve_ns_path`] names a namespace
//! under the view and [`ns_closure`] lists the namespaces a lookup walks.
//!
//! The closure walk itself is [`walk_closure`], which sema's qualified
//! lookup uses too ([`walk_using_directive_closure`]), so the two cannot
//! diverge. The point of the query does not matter here (end-of-unit
//! answer); a position-aware variant is WP-3696 package 5a.
#![warn(missing_docs)]

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};

use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, Span};

use crate::Ast;
use crate::decl::{
    DeclFlags, DeclKind, Defaulted, FnStorage, FriendKind, NamespaceData, ParamData,
};
use crate::ids::DeclId;
use crate::lookup::LookupFlags;
use crate::names::DeclName;
use crate::templates::SpecKind;
use crate::types::{ExcSpec, Nns};
use crate::written_ref_coverage::{
    LocSource, WrittenRefCoverage, expansion_bounds, in_strict_decl_default_arg,
    in_strict_default_arg, in_strict_enclosing_body, tripwire_canon,
};
use crate::written_refs::{
    ElaboratedOutcome, ElaboratedUse, QualLink, RefRole, RefUdirPath, WrittenRefId,
};

#[path = "ns_lookup_exact.rs"]
mod exact;
pub use exact::{
    BoundarySide, DeclarativeOwnership, DeclarativeSpelling, NamespaceLookupAt, PositionedLookup,
    RequalTag, SplitSegment, SplitSide, SplitUsingDirective,
};
use exact::{ExactPositions, LookupLimit};

#[path = "ns_lookup_default_reach.rs"]
mod default_reach;

#[path = "ns_rename.rs"]
mod rename;
use rename::RenameLayout;
pub use rename::{NsMerge, NsTokenAction, NsTokenRewrites, rename_rewrites};

/// The bound on every walk up a chain of enclosing namespaces (a
/// counterfactual re-homing can make a cycle).
const CHAIN_BOUND: usize = 4096;

/// True when expansion location `at` is proved inside `skip_span` (`[lo, hi)`
/// in TU order with `lo < hi`).
fn in_skip_span(loc_src: LocSource<'_>, skip_span: Option<Span>, at: Loc) -> bool {
    let Some(span) = skip_span else { return false };
    if !span.is_valid() || !loc_src.is_known_file_loc(at) {
        return false;
    }
    let slo = loc_src.expansion_loc(span.lo);
    let shi = loc_src.expansion_loc(span.hi);
    if !loc_src.is_known_file_loc(slo)
        || !loc_src.is_known_file_loc(shi)
        || !loc_src.cmp_in_tu(slo, shi).is_lt()
    {
        return false;
    }
    let after_lo = if span.lo.is_file() {
        !loc_src.cmp_in_tu(at, slo).is_lt()
    } else {
        loc_src.cmp_in_tu(slo, at).is_lt()
    };
    after_lo && loc_src.cmp_in_tu(at, shi).is_lt()
}

#[cfg(test)]
thread_local! {
    /// Test hook: drops a single `WrittenRefId` from `View::stable_uncached`'s
    /// `rows_covering` collection to pin the coverage tripwire.
    static TEST_DROP_STABLE_ROW: Cell<Option<WrittenRefId>> = const { Cell::new(None) };
}

/// True when `q` is a written function-type typedef (`using Fn = void(S); Fn f;`).
fn is_written_typedef(ast: &Ast, mut q: crate::ids::QualType) -> bool {
    for _ in 0..STABLE_DEPTH {
        match ast.types.view(q.ty()) {
            crate::types::TypeView::Typedef { .. } => return true,
            crate::types::TypeView::Paren(inner)
            | crate::types::TypeView::Attributed { modified: inner, .. }
            | crate::types::TypeView::ExtQual { base: inner, .. }
            | crate::types::TypeView::Using { underlying: inner, .. }
            | crate::types::TypeView::Elaborated { named: inner, .. } => q = inner,
            _ => return false,
        }
    }
    false
}

/// What [`View::carried_names`] collects a declaration's names for.
#[derive(Clone, Copy)]
enum Carry {
    /// A lookup in its new namespace: every name it may answer for.
    Lookup,
    /// [`View::delta_names`], a removed declaration.
    Removed,
    /// [`View::delta_names`], a declaration added to this namespace.
    AddedTo(NsRef),
}

/// How deep [`View::stable`] follows typedefs (and a type's structure)
/// before it answers "not stable".
const STABLE_DEPTH: u32 = 64;

/// Maximum inheritance depth walked by rule K′ (`+C:K-bases`) before
/// marking the hierarchy open (`-C:K-base-open`).
const BASE_HIERARCHY_DEPTH: usize = 64;

/// Maximum number of class/pattern nodes in a rule K′ base hierarchy before
/// marking it open (`-C:K-base-open`).
const BASE_HIERARCHY_NODES: usize = 256;

thread_local! {
    /// The work units ([`view_steps`]) counted on this thread.
    static STEPS: Cell<u64> = const { Cell::new(0) };
}

/// Counts `n` work units of a view's lookup.
pub(crate) fn step(n: usize) {
    STEPS.with(|s| s.set(s.get().saturating_add(n as u64)));
}

/// The work units the counterfactual lookups on this thread have done
/// since the last call, which resets the count: each namespace whose own
/// set is read, each `add` read there, each declaration put in or
/// compared by the conflict test, each written name a moved function's
/// parameter types are checked for. A deterministic cost measure for the
/// scaling tests (spec/ast.md §4.3.1 Cost), in place of wall time.
#[doc(hidden)]
pub fn view_steps() -> u64 {
    STEPS.with(|s| s.replace(0))
}

thread_local! {
    /// The accept arms and refusal rules of [`View::stable`] counted on
    /// this thread ([`view_tally`]).
    static TALLY: RefCell<Vec<(&'static str, u64)>> =
        const { RefCell::new(Vec::new()) };
}

/// Counts one use of accept arm or refusal rule `name`.
pub(crate) fn tally(name: &'static str) {
    TALLY.with(|t| {
        let mut t = t.borrow_mut();
        match t.iter_mut().find(|(n, _)| *n == name) {
            Some((_, k)) => *k += 1,
            None => t.push((name, 1)),
        }
    });
}

/// The accept arms ([`STABLE_ARMS`]) and refusal rules
/// ([`STABLE_RULES`]) of the view (spec/ast.md §4.3.1) used on
/// this thread since the last call, which resets them: an arm for each
/// written reference it accepted (and R0 for each declaration), a rule
/// for each declaration it refused. For the differential harness.
#[doc(hidden)]
pub fn view_tally() -> Vec<(&'static str, u64)> {
    TALLY.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

/// The accept arms of the stability test, by [`view_tally`] name.
mod arm {
    /// R0: unmoved, before the edit front.
    pub const R0: &str = "+R0";
    /// A class or enumeration's identity (ID).
    pub const CLASS: &str = "+A:class-id";
    /// A typedef stable where it stands.
    pub const TYPEDEF: &str = "+A:typedef";
    /// Rule T: a class template with identity-only defaults.
    pub const T: &str = "+C:T";
    /// A namespace in a nested-name-specifier.
    pub const NS: &str = "+A:nns-namespace";
    /// E1: an elaborated-type-specifier that names a class at every
    /// paste position.
    pub const E1: &str = "+A:E1";
    /// C1: frozen class content.
    pub const C1: &str = "+A:C1";
    /// C2: a direct nested class or enumeration of a plain class.
    pub const C2: &str = "+A:C2";
    /// Rule K: a direct member of a class around the name.
    pub const K_MEMBER: &str = "+C:K-member";
    /// Rule K′: a class around the declaration has base-specifiers whose closed
    /// hierarchy holds none of the checked names (WP-4001 stage 1b).
    pub const K_BASES: &str = "+C:K-bases";
    /// The injected-class-name of a class around the name, under rule K.
    pub const INJECTED_OWN: &str = "+A:injected-own";
    /// A parameter or template parameter of the declaration itself.
    pub const LOCAL: &str = "+skip:local";
    /// The declaration's own declarator-id.
    pub const OWN: &str = "+skip:own";
    /// A builtin name without an entity.
    pub const BUILTIN: &str = "+skip:builtin";
}

/// The named refusal rules, by [`view_tally`] name.
pub(crate) mod rule {
    /// A new namespace could merge with one found from an inline ancestor.
    pub const INLINE_ANCESTOR: &str = "-L1:inline-ancestor";
    /// A declaration's text cannot be cut or pasted as one file run.
    pub const NOT_PLAIN_TEXT: &str = "-layout:plain-text";
    pub const MACRO_STATE: &str = "-layout:macro-state";
    pub const POSITION_BUILTIN: &str = "-layout:position-builtin";
    pub const MACRO_STATE_UNKNOWN: &str = "-layout:macro-state-unknown";
    /// A moved or kept elaborated specifier can change namespace tags.
    pub const ELABORATED_TAG: &str = "-layout:elaborated-tag";
    /// No written-reference table or extent.
    pub const NO_TABLE: &str = "-no-table";
    /// Too deep, or a question met while answering it.
    pub const DEPTH: &str = "-depth";
    /// Not a function or typedef (a function template).
    pub const NOT_SIGNATURE: &str = "-not-signature";
    /// Table B: an operand, placeholder, dependent or unhandled form.
    pub const FORM: &str = "-B:form";
    /// Table B: a value with a name in the signature.
    pub const VALUE: &str = "-B:value";
    /// Rule K: a templated class, specialization, or non-class context around it.
    pub const K: &str = "-C:K";
    /// Rule K′: a base-specifier is not a plain class or class-template-id with
    /// namespace qualifiers only, or its `RefRole::Base` / qualifier row fails Bind.
    pub const K_BASE_NAME: &str = "-C:K-base-name";
    /// Rule K′: the base hierarchy is open (dependent/incomplete/pack/decltype
    /// base, dependent `using`/`using enum`, or past 64 levels / 256 nodes).
    pub const K_BASE_OPEN: &str = "-C:K-base-open";
    /// Rule K′: a node in the closed base hierarchy holds a checked name
    /// (member table entry or injected-class-name).
    pub const K_BASE_FOUND: &str = "-C:K-base-found";
    /// Rule K′: a checked name binds to a using-declaration or using-shadow
    /// member of a class around the declaration.
    pub const K_USING: &str = "-C:K-using";
    /// E2: an elaborated-type-specifier that declares.
    pub const E2: &str = "-A:E2";
    /// E1: an elaborated-type-specifier that may declare at some paste
    /// position.
    pub const E1: &str = "-A:E1";
    /// A name without an entity.
    pub const NO_ENTITY: &str = "-A:no-entity";
    /// A lookup kind with no accept arm (dependent, member, ADL).
    pub const HOW: &str = "-A:how";
    /// An injected-class-name other than a class around the name's own.
    pub const INJECTED: &str = "-A:injected";
    /// A role with no accept arm (an operand's names).
    pub const ROLE: &str = "-A:role";
    /// A `decltype`, splice or member-access qualifier.
    pub const QUALIFIER: &str = "-A:qualifier";
    /// A name the view changes.
    pub const DELTA: &str = "-A:delta";
    /// A moved name that may find another entity at `place`.
    pub const CHAIN: &str = "-A:chain";
    /// A name after a class qualifier passing neither C1 nor C2.
    pub const CONTENT: &str = "-A:content";
    /// An entity kind with no ID arm, or a class (in) a specialization
    /// or template.
    pub const KIND: &str = "-A:kind";
    /// A typedef not stable where it stands.
    pub const TYPEDEF: &str = "-A:typedef";
    /// Rule T fails.
    pub const T: &str = "-C:T";
    /// Coverage tripwire: a name-bearing leaf walked in the signature was not
    /// discharged by any checked written-reference row.
    pub const COVERAGE: &str = "-A:coverage";
}

/// The accept arms of [`view_tally`] that decide a stable answer.
#[doc(hidden)]
pub const STABLE_ARMS: &[&str] = &[
    arm::R0,
    arm::CLASS,
    arm::TYPEDEF,
    arm::T,
    arm::NS,
    arm::E1,
    arm::C1,
    arm::C2,
    arm::K_MEMBER,
    arm::K_BASES,
    arm::INJECTED_OWN,
];

/// The refusal rules of [`view_tally`].
#[doc(hidden)]
pub const STABLE_RULES: &[&str] = &[
    rule::INLINE_ANCESTOR,
    rule::ELABORATED_TAG,
    rule::NOT_PLAIN_TEXT,
    rule::NO_TABLE,
    rule::DEPTH,
    rule::NOT_SIGNATURE,
    rule::FORM,
    rule::VALUE,
    rule::K,
    rule::K_BASE_NAME,
    rule::K_BASE_OPEN,
    rule::K_BASE_FOUND,
    rule::K_USING,
    rule::E2,
    rule::E1,
    rule::NO_ENTITY,
    rule::HOW,
    rule::INJECTED,
    rule::ROLE,
    rule::QUALIFIER,
    rule::DELTA,
    rule::CHAIN,
    rule::CONTENT,
    rule::KIND,
    rule::TYPEDEF,
    rule::T,
    rule::COVERAGE,
];

/// What [`View::written_scan`] found in a signature's written types
/// besides an unverified form.
#[derive(Default)]
struct Scan {
    /// A value (table B).
    value: bool,
    /// The classes and enumerations (first declarations) an unqualified
    /// elaborated-type-specifier names (E1).
    elab: Vec<DeclId>,
    /// Canonical entities (`tripwire_canon`) of every name-bearing leaf
    /// encountered by the written-type walk, checked by the coverage tripwire.
    leaves: Vec<DeclId>,
}

/// How deep [`View::friend_index`] follows nested classes; an added
/// class nested deeper makes every lookup in its destination refused.
const NEST_BOUND: u32 = 64;

/// How deep using-declaration recomputations nest before the set is
/// refused (`NotRecomputed`).
const USING_DEPTH_BOUND: usize = 64;

/// How deep namespace aliases' written targets are followed before the
/// written name is refused.
const ALIAS_DEPTH_BOUND: usize = 16;

/// How many namespaces of a re-homed namespace's subtree are checked
/// against a written name before it is refused.
const SUBTREE_BOUND: usize = 4096;

/// The order in which [`walk_closure`] visits the nominated namespaces.
/// Both visit the same set of namespaces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClosureOrder {
    /// A depth-first walk, each namespace's directives in declaration
    /// order (sema's qualified lookup: the order of its results).
    DepthFirst,
    /// A breadth-first walk, each namespace's directives in declaration
    /// order: a namespace is first visited through a shortest chain of
    /// directives, the first such chain in declaration order.
    BreadthFirst,
}

/// The using-directive closure of [namespace.qual]/2 from `start`, over
/// any namespace representation: `edges(n, out)` appends the namespaces
/// `n`'s using-directives nominate (its inline namespace set included),
/// in declaration order. Visits each namespace `start` nominates, then,
/// for each visited namespace `m` for which `visit(m, via)` returns
/// `false` (`m` declares nothing acceptable), the namespaces `m`
/// nominates, transitively. `via` is the namespace whose directive
/// nominated `m`. Each namespace is visited at most once and `start`
/// never (a cycle back to it ends there). The visited set is a list up to
/// [`SEEN_LIST_BOUND`] namespaces and a hash set past it, so a walk costs
/// time linear in the namespaces and directives it meets.
pub fn walk_closure<N: Copy + Eq + std::hash::Hash>(
    start: N,
    order: ClosureOrder,
    mut edges: impl FnMut(N, &mut Vec<N>),
    mut visit: impl FnMut(N, N) -> bool,
) {
    let mut seen = Seen::new(start);
    let mut buf = Vec::new();
    edges(start, &mut buf);
    match order {
        ClosureOrder::DepthFirst => {
            let mut work: Vec<(N, N)> = buf.iter().rev().map(|&n| (n, start)).collect();
            while let Some((n, via)) = work.pop() {
                if !seen.insert(n) {
                    continue;
                }
                if !visit(n, via) {
                    buf.clear();
                    edges(n, &mut buf);
                    work.extend(buf.iter().rev().map(|&m| (m, n)));
                }
            }
        }
        ClosureOrder::BreadthFirst => {
            let mut work: VecDeque<(N, N)> = buf.iter().map(|&n| (n, start)).collect();
            while let Some((n, via)) = work.pop_front() {
                if !seen.insert(n) {
                    continue;
                }
                if !visit(n, via) {
                    buf.clear();
                    edges(n, &mut buf);
                    work.extend(buf.iter().map(|&m| (m, n)));
                }
            }
        }
    }
}

/// Up to how many namespaces [`walk_closure`] keeps its visited set as a
/// list (most closures are small: a list is faster than hashing there).
const SEEN_LIST_BOUND: usize = 32;

/// [`walk_closure`]'s visited set.
enum Seen<N> {
    List(Vec<N>),
    Set(HashSet<N>),
}

impl<N: Copy + Eq + std::hash::Hash> Seen<N> {
    fn new(start: N) -> Self {
        Seen::List(vec![start])
    }

    /// Adds `n`; false when it was there.
    fn insert(&mut self, n: N) -> bool {
        match self {
            Seen::List(v) if v.contains(&n) => false,
            Seen::List(v) if v.len() < SEEN_LIST_BOUND => {
                v.push(n);
                true
            }
            Seen::List(v) => {
                let mut set: HashSet<N> = v.drain(..).collect();
                set.insert(n);
                *self = Seen::Set(set);
                true
            }
            Seen::Set(set) => set.insert(n),
        }
    }
}

/// [`walk_closure`] over the unit's own using-directive tables
/// (`LookupTables::using_directives`, spec/ast.md §4.3) from namespace
/// (or translation unit) `ns`: sema's qualified lookup.
pub fn walk_using_directive_closure(
    ast: &Ast,
    ns: DeclId,
    order: ClosureOrder,
    visit: impl FnMut(DeclId, DeclId) -> bool,
) {
    walk_closure(
        ast.primary_context(ns),
        order,
        |n, out| out.extend_from_slice(ast.lookup.using_directives(n)),
        visit,
    );
}

/// A namespace under a counterfactual view: one of the unit
/// (`Real`, any declaration of it or a namespace alias naming it; the
/// translation unit too), or a namespace the view creates (`New`, an index
/// into [`NsCounterfactual::new_ns`], followed by implied rename parents).
/// In results, `Real` holds the
/// namespace's first declaration, or for a found declaration the
/// declaration itself.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum NsRef {
    /// A namespace (or, in [`NsFound::decl`], a declaration) of the unit.
    Real(DeclId),
    /// A namespace explicitly created by the view or implied by a rename.
    New(u32),
}

/// A namespace the counterfactual view creates.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NewNs {
    /// The enclosing namespace (or translation unit).
    pub parent: NsRef,
    /// Its name.
    pub name: Symbol,
    /// An inline namespace ([namespace.def.general]/7 applies to it as to
    /// a real one).
    pub inline: bool,
}

/// An absolute path of named namespace components, starting at the translation unit.
pub type NsPath<'a> = &'a [Symbol];

/// A hypothetical change to the unit for [`lookup_in_namespace`],
/// [`resolve_ns_path`] and [`ns_closure`]: the lookup is answered as if
/// the namespaces of `new_ns` existed, each namespace of `rehome_ns` were
/// a member of its new parent (keeping its identity and its whole
/// content), each `add` declaration were a member of its namespace and
/// each `remove` declaration were absent from its namespace. A move is an
/// `add` at the destination plus a `remove` at the source; a namespace
/// moves only through `rehome_ns`. The default is the empty view: the
/// plain answer. An invalid entry is an [`NsViewError`].
#[derive(Clone, Copy, Debug, Default)]
pub struct NsCounterfactual<'a> {
    /// Namespaces that do not exist in the unit.
    pub new_ns: &'a [NewNs],
    /// `(namespace, new parent)`: the namespace (a `Namespace`
    /// declaration, not an alias) leaves its parent (its name is no longer
    /// a member there) and becomes a member of the new parent, with its
    /// content, its using-directives and its inline namespaces. The last
    /// entry for a namespace wins.
    pub rehome_ns: &'a [(DeclId, NsRef)],
    /// Rename or wrap every opening of a namespace in place. Descendant
    /// paths follow it except where explicitly re-homed.
    pub rename_ns: &'a [(DeclId, NsPath<'a>)],
    /// `(namespace, declaration)`: the declaration is a member of the
    /// namespace. A declaration is matched by its own name and hides the
    /// namespace's directive closure like any own declaration (an
    /// unscoped enumeration's enumerators and an anonymous union's
    /// members are listed as declarations of their own, moved with it,
    /// else refused; an explicit or partial specialization is skipped
    /// when its template is added with it, else refused); a
    /// `UsingDirective` adds the directive, whose written name must name
    /// the same namespace from its new place, else refused (a namespace
    /// alias as its target resolves); a `Using` (or one of its shadows, which stands
    /// for it) brings what its qualified name finds under the view, each
    /// found as [`NsHeld::UsingDecl`]; a `NamespaceAlias` is found by its
    /// name (and [`resolve_ns_path`] follows it). Never subject to
    /// `remove`. Where the declaration is inserted is not given, so it
    /// has no place in the declaration order: a using-declaration whose
    /// recomputation meets it is [`NsUsingSet::NotRecomputed`]; an added
    /// using-declaration is recomputed when every place in the namespace
    /// gives the same set. To move an entity, list every declaration of
    /// it in `remove` and the moved ones here: a declaration whose entity
    /// keeps another declaration (a template: an explicit or partial
    /// specialization, or any explicit instantiation) is a partial move,
    /// and so is one that may conflict with or redeclare a declaration of
    /// its name in the namespace; a lookup that meets either is
    /// [`NsViewError::Unanswerable`]. A
    /// `Namespace` declaration is an error (use `rehome_ns`).
    pub add: &'a [(NsRef, DeclId)],
    /// `(namespace, declaration)`: the declaration is absent from the
    /// namespace (so removing `a::f` of an `extern "C"` function keeps
    /// `b::f`); its entity stays a member while an ordinary declaration of
    /// it there (not a friend, not a block-scope `extern`) is left, so an
    /// entity declared twice is removed by removing both (the declaration
    /// left is reported in place of a removed one). The namespace
    /// must be the one the declaration is a
    /// member of, past `extern "C"`/`export` blocks (for a shadow, its
    /// using-declaration's), else [`NsViewError::NotAMember`] (an inline
    /// namespace's own members are removed from the inline namespace, not
    /// its enclosing one). Removing a `Using`,
    /// or one of its shadows, removes the using-declaration; removing a
    /// `UsingDirective` drops that directive (the namespace still
    /// nominates the target if another directive of it does). A
    /// `Namespace` declaration is an error (use `rehome_ns`).
    pub remove: &'a [(NsRef, DeclId)],
}

impl NsCounterfactual<'_> {
    /// No change: the plain end-of-unit answer.
    pub const NONE: NsCounterfactual<'static> =
        NsCounterfactual { new_ns: &[], rehome_ns: &[], rename_ns: &[], add: &[], remove: &[] };

    /// True when it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.new_ns.is_empty()
            && self.rehome_ns.is_empty()
            && self.rename_ns.is_empty()
            && self.add.is_empty()
            && self.remove.is_empty()
    }
}

/// An invalid [`NsCounterfactual`] or query namespace, a view kiln
/// refuses to answer, or a view that makes the program ill-formed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NsViewError {
    /// A `DeclId` past the unit's declarations.
    NoSuchDecl(DeclId),
    /// `NsRef::New(i)` with `i` past `new_ns`.
    NoSuchNewNs(u32),
    /// A namespace position (the query, a parent, an `add` or `remove`
    /// namespace) holds a declaration that is neither a namespace, a
    /// namespace alias nor the translation unit.
    NotANamespace(DeclId),
    /// A `rehome_ns` entry is not a `Namespace` declaration (an alias, or
    /// any other declaration).
    RehomeNotNamespace(DeclId),
    /// The rename has no named source namespace or valid target path.
    InvalidRename(DeclId),
    /// Two root renames overlap, or a re-home cuts a renamed root or ancestor.
    OverlappingRename(DeclId),
    /// The opening's namespace name came from an expanded token.
    MacroNamespaceName {
        /// The opening being renamed.
        decl: DeclId,
        /// The raw location of its name token.
        at: Loc,
    },
    /// A renamed reference token comes from a macro expansion whose spelled
    /// token also expands to another token not receiving the same rewrite.
    SharedMacroToken {
        /// Raw location of the rewritten token.
        at: Loc,
        /// Raw location of another expansion of the same spelled token that
        /// does not receive the same rewrite.
        other: Loc,
    },
    /// A renamed token is produced by or also an operand of `#` or `##`,
    /// comes from a predefined/scratch buffer, or lies in a preprocessing
    /// directive.
    MacroOperatorOrDirective(Loc),
    /// A rename root or merged destination is declared in an imported module
    /// or a precompiled header consumed by this unit.
    ImportedOrPchNamespace(DeclId),
    /// An in-place token rewrite cannot be composed with `new_ns`,
    /// `rehome_ns`, `add`, or `remove`.
    RenameComposedWithEdit,
    /// An `add` or `remove` of a `Namespace` declaration (namespaces move
    /// with `rehome_ns`), or of an `extern "C"` or `export` block (a
    /// `LinkageSpec` or `Export` declaration: list its members instead).
    NamespaceInAddRemove(DeclId),
    /// A `remove` entry names a namespace `decl` is not a member of: not
    /// its namespace past `extern "C"`/`export` blocks (for a shadow, its
    /// using-declaration's), e.g. the enclosing namespace of the inline
    /// namespace that declares it.
    NotAMember {
        /// The `remove` entry's namespace.
        ns: NsRef,
        /// The `remove` entry's declaration.
        decl: DeclId,
    },
    /// The view's namespace tree has a cycle through this namespace.
    ParentCycle(NsRef),
    /// The declaration being cut or pasted lacks a verified plain
    /// file-text run. The source evidence is absent, or a directive,
    /// inclusion or partial macro invocation crosses its extent.
    NotPlainText(DeclId),
    /// The macro's definition or undefined state differs at an eligible paste.
    MacroStateDiffers(Symbol),
    /// The edit would change a counter or an unverified position builtin.
    PositionBuiltin,
    /// The unit or a destination lacks reliable preprocessing evidence.
    MacroStateUnknown,
    /// A new or re-homed namespace collides with a namespace in an
    /// inline namespace set or one of its inline ancestors.
    InlineNamespaceCollision(DeclId),
    /// The original entity has declarations in both sides of an opening split.
    SplitRedeclaration(DeclId),
    /// An inserted using-directive cannot nominate its specified namespace.
    InvalidAddedDirective(Loc),
    /// Refused: kiln cannot answer exactly under the view, because of
    /// this declaration the lookup met. It is a using-directive, a
    /// using-declaration or a namespace alias whose written name the view
    /// may change (it introduces, moves, adds or removes a name the
    /// written name is made of or one its lookup depends on, the
    /// declaration moves into a re-homed namespace, or kiln does not have
    /// the written name); a declaration the view adds that may conflict
    /// with, or redeclare, one in its new namespace, or moves only part
    /// of its entity (a redeclaration or a specialization left behind);
    /// a friend an added class carries into its new namespace that may
    /// conflict there; an enumerator, anonymous union member or
    /// structured binding moved apart from what carries it, or such a
    /// carrier; or a declaration whose relative order the view leaves
    /// unknown. An added declaration's written
    /// names are looked up again from its new namespace, on the unit (not
    /// under the view); written names are never re-resolved in place.
    Unanswerable(DeclId),
    /// The view makes the program ill-formed: this using-declaration,
    /// reached by the lookup, names nothing under the view
    /// ([namespace.udecl]/1).
    UsingNamesNothing(DeclId),
}

impl std::fmt::Display for NsViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NsViewError::NoSuchDecl(d) => write!(f, "no declaration {}", d.index()),
            NsViewError::NoSuchNewNs(i) => write!(f, "no new namespace {i}"),
            NsViewError::NotANamespace(d) => {
                write!(f, "declaration {} is not a namespace", d.index())
            }
            NsViewError::RehomeNotNamespace(d) => {
                write!(f, "re-homed declaration {} is not a namespace declaration", d.index())
            }
            NsViewError::InvalidRename(d) => write!(f, "invalid namespace rename {}", d.index()),
            NsViewError::OverlappingRename(d) => {
                write!(f, "overlapping namespace rename at declaration {}", d.index())
            }
            NsViewError::MacroNamespaceName { decl, at } => {
                write!(f, "macro namespace name at {at:?} for declaration {}", decl.index())
            }
            NsViewError::SharedMacroToken { at, other } => {
                write!(
                    f,
                    "macro token at {at:?} shares spelling with unrewritten expansion {other:?}"
                )
            }
            NsViewError::MacroOperatorOrDirective(at) => {
                write!(f, "renamed token at {at:?} is an operand of #/## or lies in a directive")
            }
            NsViewError::ImportedOrPchNamespace(d) => {
                write!(
                    f,
                    "renamed or merged namespace {} is declared in an import or PCH",
                    d.index()
                )
            }
            NsViewError::RenameComposedWithEdit => {
                write!(
                    f,
                    "in-place namespace token rewrite cannot be composed with cut/paste edits"
                )
            }
            NsViewError::NamespaceInAddRemove(d) => write!(
                f,
                "namespace or linkage block {} in add or remove; move namespaces with \
                 rehome_ns and a block's members one by one",
                d.index()
            ),
            NsViewError::NotAMember { ns, decl } => {
                write!(f, "declaration {} is not a member of namespace {ns:?}", decl.index())
            }
            NsViewError::ParentCycle(r) => write!(f, "namespace parent cycle through {r:?}"),
            NsViewError::NotPlainText(d) => {
                write!(f, "no verified plain file-text run for declaration {}", d.index())
            }
            NsViewError::MacroStateDiffers(name) => {
                write!(f, "macro state differs at a paste point for {name:?}")
            }
            NsViewError::PositionBuiltin => write!(f, "position-dependent builtin in edited text"),
            NsViewError::MacroStateUnknown => write!(f, "macro-state history is unavailable"),
            NsViewError::InlineNamespaceCollision(d) => {
                write!(f, "edited namespace overlaps inline namespace member {}", d.index())
            }
            NsViewError::SplitRedeclaration(d) => {
                write!(f, "declaration {} spans both halves of the namespace split", d.index())
            }
            NsViewError::InvalidAddedDirective(at) => {
                write!(f, "using-directive at {at:?} does not name its intended namespace")
            }
            NsViewError::Unanswerable(d) => {
                write!(f, "declaration {} makes the lookup unanswerable under the view", d.index())
            }
            NsViewError::UsingNamesNothing(d) => write!(
                f,
                "using-declaration {} names nothing under the view (ill-formed)",
                d.index()
            ),
        }
    }
}

impl std::error::Error for NsViewError {}

/// What a using-declaration found by a lookup brings in, under the view.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NsUsingSet {
    /// The empty view: the unit's own shadows (exact).
    Unit,
    /// Recomputed under the view, exactly: a qualified lookup of the
    /// using-declarator's name in the namespace its qualifier names,
    /// seeing only the declarations and using-directives that precede the
    /// using-declaration ([namespace.udecl]/11), the same rule the unit's
    /// shadows follow.
    Recomputed,
    /// Refused, under a non-empty view: kiln cannot compute the set
    /// exactly, and the entry is the unit's shadow, which may be stale.
    /// The qualifier names no namespace (a `using enum`, an enumeration or
    /// class qualifier); the view may change what the qualifier as
    /// written denotes; the view leaves the order of a declaration and the
    /// using-declaration unknown (an added declaration, using-directive or
    /// using-declaration, a re-homing moving one of them); the
    /// recomputation reached a using-declaration or using-directive that
    /// is itself refused, or found a namespace; or it passed the depth
    /// bound.
    NotRecomputed,
}

/// How a using-declaration makes a declaration a member of a namespace.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NsUsing {
    /// The `Using` (or `UsingEnum`) declaration; `None` for a shadow the
    /// `Ast` links to none.
    pub using_decl: Option<DeclId>,
    /// The unit's `UsingShadow` of the found declaration; `None` when only
    /// the view brings it in.
    pub shadow: Option<DeclId>,
    /// The namespace that holds the using-declaration: where the unit
    /// declares it (an inline namespace of the queried one included), or
    /// the `add` namespace for an added one.
    pub at: NsRef,
    /// Whether the set was recomputed under the view.
    pub set: NsUsingSet,
}

/// How the namespace that holds a declaration holds it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NsHeld {
    /// Declared in the namespace itself (any reopening).
    Own,
    /// Declared in inline namespace `via` of its inline namespace set
    /// ([namespace.def.general]/7).
    Inline {
        /// The inline namespace that declares it (the innermost).
        via: NsRef,
    },
    /// Introduced by a using-declaration of the namespace or its inline
    /// set.
    UsingDecl(NsUsing),
}

/// How a declaration found by [`lookup_in_namespace`] became visible in
/// the queried namespace `N`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum NsHow {
    /// Declared in `N`.
    Own,
    /// Declared in inline namespace `via` of `N`'s inline namespace set.
    Inline {
        /// The inline namespace that declares it (the innermost).
        via: NsRef,
    },
    /// Introduced into `N` (or its inline namespace set) by a
    /// using-declaration.
    UsingDecl(NsUsing),
    /// Found through `N`'s using-directive closure.
    Directive {
        /// The namespaces nominated along the chain of directives, from
        /// the one `N`'s directive nominates to the one that holds the
        /// declaration: a shortest chain, the first in declaration order.
        path: Vec<NsRef>,
        /// The `UsingDirective` declaration in `N` (or a namespace of its
        /// inline set) that nominates `path[0]`, the earliest if several
        /// (the implicit one of an unnamed namespace included; an `add`ed
        /// one after the unit's). `None` when the `Ast` keeps none.
        directive: Option<DeclId>,
        /// How the last namespace of `path` holds it.
        held: NsHeld,
    },
}

/// One declaration found by [`lookup_in_namespace`].
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct NsFound {
    /// What was found: `Real(d)`, the latest declaration of its entity or
    /// a using-declaration's target; `New(i)`, a namespace the view
    /// creates, found by its name.
    pub decl: NsRef,
    /// How it became visible.
    pub how: NsHow,
}

impl NsFound {
    /// The declaration found, unless it is a namespace the view creates.
    pub fn decl_id(&self) -> Option<DeclId> {
        match self.decl {
            NsRef::Real(d) => Some(d),
            NsRef::New(_) => None,
        }
    }
}

/// The result of [`lookup_in_namespace`]: every declaration found, each
/// once (by entity), never an overload verdict.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Default)]
pub struct NsLookup {
    /// The declarations, in the order of spec/ast.md §4.3.1.
    pub found: Vec<NsFound>,
}

impl NsLookup {
    /// True if nothing was found.
    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// The declarations found (not the namespaces the view creates),
    /// without their provenance.
    pub fn decls(&self) -> impl Iterator<Item = DeclId> + '_ {
        self.found.iter().filter_map(NsFound::decl_id)
    }
}

/// Qualified lookup of `name` in namespace (or translation unit) `ns`
/// ([namespace.qual]/2) on the finished unit, under counterfactual view
/// `cf` ([`NsCounterfactual::NONE`] for the plain answer).
///
/// If `ns`, its inline namespace set, or the view's additions to them
/// declare `name` (an identifier or operator-function-id; hidden friends
/// visible only to argument-dependent lookup excluded), the result is
/// those declarations and the using-directive closure is not searched.
/// Otherwise it is the union over the closure ([`walk_closure`], breadth
/// first), each nominated namespace stopping at its own declarations the
/// same way. This is ordinary lookup, which considers every kind of
/// declaration: a type-only lookup (`struct N::S`, a
/// nested-name-specifier component), which would search the closure past
/// an own set holding only non-types, is not answered by it
/// ([`resolve_ns_path`] does the nested-name-specifier lookup for
/// namespaces). Overload sets are returned whole; nothing is resolved (a
/// class and a variable of one name are both reported; the type is
/// hidden, [basic.scope.hiding]/2). The point of the query does not
/// matter (end-of-unit answer; a
/// position-aware variant is WP-3696 package 5a); a using-declaration
/// brings in what precedes it ([namespace.udecl]/11). Computed from the
/// existing tables, nothing is stored.
///
/// # Errors
/// An invalid view entry or query namespace, an edit without a verified
/// plain file-text run ([`NsViewError::NotPlainText`]), a refusal
/// ([`NsViewError::Unanswerable`]), or a view making a using-declaration
/// the lookup reaches name nothing ([`NsViewError::UsingNamesNothing`]).
pub fn lookup_in_namespace(
    ast: &Ast,
    ns: NsRef,
    name: DeclName,
    cf: &NsCounterfactual<'_>,
) -> Result<NsLookup, NsViewError> {
    lookup_complete(&View::new(ast, cf)?, ns, name)
}

pub(super) fn lookup_complete(
    v: &View<'_, '_>,
    ns: NsRef,
    name: DeclName,
) -> Result<NsLookup, NsViewError> {
    v.take_fail();
    let n = v.check_ns(ns)?;
    let r = v.lookup(n, name, &|_| true, None, true);
    v.moved_block_externs(name);
    v.finish(r)
}

/// The namespace `path` names from namespace `from` under view `cf`
/// (`acme::a` is `resolve_ns_path(ast, cf, tu, [acme, a])`): each
/// component is looked up as a nested-name-specifier
/// ([basic.lookup.qual.general]/1: only namespaces and types are
/// considered) with [`lookup_in_namespace`]'s rule, following namespace
/// aliases. `Ok(None)` when a component finds no namespace, finds a type,
/// or finds two different namespaces. An empty path is `from`.
///
/// # Errors
/// An invalid view entry or `from` ([`NsViewError`]).
pub fn resolve_ns_path(
    ast: &Ast,
    cf: &NsCounterfactual<'_>,
    from: NsRef,
    path: &[Symbol],
) -> Result<Option<NsRef>, NsViewError> {
    resolve_complete(&View::new(ast, cf)?, from, path)
}

pub(super) fn resolve_complete(
    v: &View<'_, '_>,
    from: NsRef,
    path: &[Symbol],
) -> Result<Option<NsRef>, NsViewError> {
    v.take_fail();
    let ast = v.ast;
    let mut cur = v.check_ns(from)?;
    for &sym in path {
        let r = v.lookup(cur, DeclName::ident(sym), &|item| v.nested_name_kind(item), None, false);
        let mut next: Option<NsRef> = None;
        for f in &r.found {
            let n = match f.decl {
                NsRef::New(i) => NsRef::New(i),
                NsRef::Real(d) => match ast.decls.get(d).kind() {
                    DeclKind::NamespaceAlias if v.alias_unsafe(d) => {
                        v.refuse(NsViewError::Unanswerable(d));
                        return v.finish(None);
                    }
                    DeclKind::Namespace | DeclKind::NamespaceAlias => v.norm(NsRef::Real(d)),
                    _ => return v.finish(None),
                },
            };
            if next.is_some_and(|m| m != n) {
                return v.finish(None);
            }
            next = Some(n);
        }
        match next {
            Some(n) => cur = n,
            None => return v.finish(None),
        }
    }
    v.finish(Some(cur))
}

/// The namespaces a lookup in `ns` under view `cf` walks when `ns` itself
/// declares nothing and no namespace of the closure stops the walk: every
/// namespace of `ns`'s using-directive closure, `ns` excluded, in
/// [`lookup_in_namespace`]'s walk order (breadth first), each with its
/// path (as [`NsHow::Directive`]'s: a shortest chain, the first in
/// declaration order).
///
/// # Errors
/// An invalid view entry or `ns` ([`NsViewError`]).
pub fn ns_closure(
    ast: &Ast,
    ns: NsRef,
    cf: &NsCounterfactual<'_>,
) -> Result<Vec<(NsRef, Vec<NsRef>)>, NsViewError> {
    closure_complete(&View::new(ast, cf)?, ns)
}

/// Merged namespace scopes produced by the in-place renames in `cf`.
///
/// # Errors
/// The view is invalid or unanswerable.
pub fn ns_rename_merges(ast: &Ast, cf: &NsCounterfactual<'_>) -> Result<Vec<NsMerge>, NsViewError> {
    Ok(View::new(ast, cf)?.rename_merges())
}

pub(super) fn closure_complete(
    v: &View<'_, '_>,
    ns: NsRef,
) -> Result<Vec<(NsRef, Vec<NsRef>)>, NsViewError> {
    v.take_fail();
    let n = v.check_ns(ns)?;
    // Each namespace's path extends its parent's (visited before it).
    let mut out: Vec<(NsRef, Vec<NsRef>)> = Vec::new();
    let mut at: HashMap<NsRef, usize> = HashMap::new();
    // Route uniqueness (spec/ast.md §4.3.1): a namespace reached by two
    // or more routes, one through an added directive, has the path the
    // paste decides.
    let check = !v.cf.is_empty();
    let mut graph: Vec<(NsRef, NsRef, Option<DeclId>)> = Vec::new();
    walk_closure(
        n,
        ClosureOrder::BreadthFirst,
        |m, buf| {
            let mut seen: HashSet<NsRef> = HashSet::new();
            v.edges_all(m, None, &mut |t, d, added| {
                if check {
                    graph.push((m, t, if added { d } else { None }));
                }
                if seen.insert(t) {
                    buf.push(t);
                }
            });
        },
        |m, via| {
            let mut path = match at.get(&via) {
                Some(&i) if via != n => out[i].1.clone(),
                _ => Vec::new(),
            };
            path.push(m);
            at.insert(m, out.len());
            out.push((m, path));
            false
        },
    );
    if check {
        let reports: Vec<RouteReport> = out
            .iter()
            .map(|&(m, _)| RouteReport { entity: m, at: m, key: (0, None), added: None })
            .collect();
        if let Some(d) = route_refusal(n, &reports, &graph) {
            v.refuse(NsViewError::Unanswerable(d));
        }
    }
    v.finish(out)
}

/// The chain of namespaces from `n` (excluded) to `m` through the
/// recorded parents (each namespace's first visit). Linear in its length.
fn chain(parents: &HashMap<NsRef, NsRef>, n: NsRef, m: NsRef) -> Vec<NsRef> {
    let mut path = vec![m];
    let mut cur = m;
    while let Some(&via) = parents.get(&cur) {
        if via == n || path.len() > parents.len() {
            break;
        }
        path.push(via);
        cur = via;
    }
    path.reverse();
    path
}

/// Whether friend declarations left behind count as a partial move
/// ([`View::partial_move`]): namespace lookups keep refusing (`Attached`);
/// friend-binding queries allow them (`Detached`, WP-4001).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Friends {
    /// Friend redeclarations left behind count as a partial move.
    Attached,
    /// Friend redeclarations left behind do not count as a partial move.
    Detached,
}

/// Options for [`View::stable_result`]: no mode cell on [`View`].
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct StableOpts {
    /// How [`View::partial_move`] treats friend declarations left behind.
    pub(crate) friends: Friends,
    /// Include a function's written return type in the table-B scan.
    pub(crate) include_return: bool,
    /// Require every unqualified namespace-member name on a moved
    /// declaration to be found on `place`'s chain (friend declarators:
    /// an undeclared qualifier or type fails at the friend itself).
    pub(crate) must_find: bool,
    /// Written-reference range `[lo, hi)` to skip (a replaced declarator-id
    /// qualifier under `as_if`).
    pub(crate) skip_span: Option<Span>,
    /// Treat the declaration as re-parsed even if kept before `edit_front`
    /// (used for `as_if` rewriting the declarator-id qualifier, which
    /// changes declarator-scope lookup even in the frozen prefix).
    pub(crate) force_recheck: bool,
}

impl StableOpts {
    /// The plain WP-3848 stability options for namespace lookups.
    pub(crate) const LOOKUP: Self = Self {
        friends: Friends::Attached,
        include_return: false,
        must_find: false,
        skip_span: None,
        force_recheck: false,
    };
}

/// The unit under a counterfactual.
pub(crate) struct View<'a, 'c> {
    pub(crate) ast: &'a Ast,
    pub(crate) cf: &'c NsCounterfactual<'c>,
    /// Source order and known placements for an exact-site lookup.
    exact: Option<Box<ExactPositions<'a>>>,
    /// `new_ns` or `rehome_ns` is not empty: the namespace tree (and with
    /// it the inline namespace sets) differs from the unit's.
    pub(crate) layout: bool,
    /// The composed namespace topology for an in-place rename.
    rename_layout: Option<RenameLayout>,
    /// The using-declarations being recomputed (the depth bound; a cycle
    /// guard, though the point-of-declaration rule already rules cycles
    /// out).
    using_stack: RefCell<Vec<DeclId>>,
    /// The `UsingDirective` declarations of each namespace read so far
    /// (non-empty views only).
    dir_cache: RefCell<HashMap<DeclId, Vec<DeclId>>>,
    /// The first refusal or ill-formedness met; scoped by
    /// [`View::using_outcome`] around a recomputation.
    fail: RefCell<Option<NsViewError>>,
    /// A recomputation was cut by the depth bound or the cycle guard, so
    /// its outcome depends on where it was computed (not cached).
    cut: Cell<bool>,
    /// Recomputed using-declarations, by `(using-declaration, name,
    /// namespace holding it)`.
    using_cache: RefCell<HashMap<UsingKey, UsingOutcome>>,
    /// An added using-declaration is being recomputed with no point of
    /// declaration: meeting an added declaration or using-directive, or
    /// one inside a re-homed namespace, is a refusal, and every
    /// declaration and using-directive read is noted in `seen_max`.
    unplaced: Cell<bool>,
    /// The largest `DeclId` index read while `unplaced`.
    seen_max: Cell<u32>,
    /// Whether the view may change what a using-directive's or
    /// using-declaration's written name denotes, by declaration.
    written_cache: RefCell<HashMap<DeclId, bool>>,
    /// Whether an added using-directive nominates the same namespace in
    /// its new namespace, by `(directive, namespace)`.
    moved_dir_cache: RefCell<HashMap<(DeclId, NsRef), bool>>,
    /// `(namespace, entity)` of each `add`: its namespace normalized
    /// ([`View::norm`]) and its declaration's first declaration. Built on
    /// first use ([`View::added_to`]).
    add_index: OnceCell<HashSet<(NsRef, DeclId)>>,
    /// The `add`s that are not using-directives, by `(namespace
    /// normalized, name)`, in `add` order; a using-declaration (or a
    /// shadow standing for it) under its own name and each of its
    /// shadows' names. Built on first use ([`View::dest_conflict`]).
    add_names: OnceCell<HashMap<(NsRef, DeclName), Vec<DeclId>>>,
    /// The positions in `add` of each namespace's (normalized) adds, in
    /// `add` order. Built on first use ([`View::added_entries`]).
    add_by_ns: OnceCell<HashMap<NsRef, Vec<u32>>>,
    /// The namespaces each declaration is added to
    /// ([`View::add_namespaces_of`]).
    add_ns_of: OnceCell<HashMap<DeclId, Vec<NsRef>>>,
    /// The names every `add` and `remove` declares (a using-declaration's
    /// shadows' too), and the namespaces the added and removed
    /// using-directives nominate ([`View::touches_names`]).
    touch_index: OnceCell<(HashSet<DeclName>, Vec<DeclId>)>,
    /// [`View::touches_nested_names`]'s scan of `add` and `remove`.
    nested_touch: OnceCell<bool>,
    /// The namespaces the `touch_index` targets reach, and (once
    /// probing them has cost a scan of the unit's lookup table) the names
    /// their tables have entries for ([`View::targets_find`]).
    reach: OnceCell<Reach>,
    /// [`View::targets_find`]'s answers, by name.
    finds_cache: RefCell<HashMap<DeclName, bool>>,
    /// The friend declarations the added classes carry into their new
    /// namespace, and what else their walk finds ([`View::friends`]).
    friend_index: OnceCell<FriendIndex>,
    /// What namespace `t` declares under a name in the view, for the
    /// conflict test, by `(t, name)` ([`View::summary`]).
    summaries: RefCell<HashMap<(NsRef, DeclName), std::rc::Rc<NameSummary>>>,
    /// Per-declaration keys standing in exact namespace `t` under `name`
    /// ([`View::standing`], WP-4001).
    standing_memo: StandingMemo,
    /// `remove`, indexed. Built on first use ([`View::rm`]).
    remove_index: OnceCell<RemoveIndex>,
    /// The shadows of the namespaces a removed using-declaration was a
    /// member of, by `(namespace, first declaration named)`, in
    /// declaration order ([`View::kept_shadow`]).
    shadow_index: OnceCell<HashMap<(DeclId, DeclId), Vec<DeclId>>>,
    /// [`View::check_regrouping`]'s answers by `(namespace, name, limit)`.
    regroup_memo: RegroupMemo,
    /// The first directive of `x` nominating each namespace, by `(x,
    /// limit)` ([`View::directive_for`]).
    dir_index: DirIndex,
    /// The members of each lexical context read by
    /// [`View::tag_carriers`], by their source extents.
    tag_spans: RefCell<HashMap<DeclId, std::rc::Rc<CtxSpans>>>,
    /// The block-scope function and `extern` variable declarations of the
    /// unit, by `(innermost enclosing namespace, name)` (one scan of the
    /// declarations, on first use: [`View::local_externs`]).
    local_externs: OnceCell<HashMap<(NsRef, DeclName), Vec<DeclId>>>,
    /// Moved declarations enclosing a block-scope `extern`, indexed by
    /// `(destination namespace, extern name)` ([`View::moved_block_extern_in`]).
    moved_block_externs: OnceCell<HashMap<(NsRef, DeclName), DeclId>>,
    /// [`View::tags_named`]'s answers, by `(namespace, name)`.
    tag_names: TagNames,
    /// The elaborated uses and type entries the view cuts or pastes.
    tag_edits: OnceCell<TagEdits>,
    /// The first cause, if any, of instability for a queried tag name.
    tag_stability: RefCell<HashMap<DeclName, Option<DeclId>>>,
    /// Names whose stability proof is in progress.
    tag_busy: RefCell<HashSet<DeclName>>,
    /// [`View::stable_result`]'s answers, by `(declaration, namespace, opts)`.
    stable_memo: StableMemo,
    /// The questions [`View::stable_result`] is answering (a nested question
    /// about one of them is "not stable").
    stable_busy: RefCell<HashSet<(DeclId, NsRef, StableOpts)>>,
    /// [`View::stable`]'s nesting.
    stable_depth: Cell<u32>,
    /// [`View::delta_names`]'s answer.
    delta: OnceCell<Option<HashSet<DeclName>>>,
    /// [`View::edit_front`]'s answer.
    front: OnceCell<u32>,
    /// [`View::scope_entities`]'s answers, by `(namespace, name)`.
    scope_names: ScopeNames,
    /// [`View::holder_adds`]'s answers, by namespace.
    holder_adds: RefCell<HashMap<NsRef, std::rc::Rc<HolderAdds>>>,
    /// [`View::extentless_tags`]'s answer.
    extentless: OnceCell<HashSet<(DeclId, DeclName)>>,
    /// [`View::visible_from`]'s answers (`None`: not known).
    visible: RefCell<HashMap<NsRef, Option<std::rc::Rc<HashSet<NsRef>>>>>,
    /// [`View::visible_from`]'s namespaces being answered.
    visible_busy: RefCell<HashSet<NsRef>>,
    /// The written-reference entries of using-directives' namespace names
    /// and namespace aliases' targets, when the table has grown since the
    /// shared index ([`WrittenRefs`](crate::written_refs::WrittenRefs)'s)
    /// was built: built on first use.
    ref_index: RefCell<Option<RefIndex>>,
    /// Fallback expansion-mapped written-reference coverage index when
    /// `NsLayout::coverage` is unavailable or stale.
    coverage: RefCell<Option<WrittenRefCoverage>>,
    /// Closed base hierarchies built under rule K′, by `(class_def, friends)`
    /// (WP-4001 stage 1b).
    base_hierarchies: BaseHierarchyMemo,
    /// Whether checked name `name` appears in `class_def`'s closed base
    /// hierarchy (member or injected-class-name), by `(class_def, name, friends)`.
    base_name_found: RefCell<HashMap<(DeclId, DeclName, Friends), bool>>,
    /// Explicit specializations (`SpecKind::ExplicitSpecialization`) of a
    /// class template (first decl), filtered once from `templates.specs_of`.
    explicit_specs: RefCell<HashMap<DeclId, std::rc::Rc<Vec<DeclId>>>>,
    /// Whether class/pattern definition `def` directly contains an open
    /// `using`-declaration (`UnresolvedUsingValue`, `UnresolvedUsingTypename`,
    /// or `UsingEnum`), memoized once per definition.
    node_open_using: RefCell<HashMap<DeclId, bool>>,
    /// Distinct canonical entities appearing in namespace-scope lookup tables
    /// under each name, built lazily on first declaring elaborated-type-specifier
    /// check under `Friends::Detached` (WP-4086).
    ns_name_presence: OnceCell<HashMap<DeclName, NsNamePresence>>,
    /// Added declarations (direct and carried by added classes) whose entity
    /// carries at least one written or inherited default argument, indexed
    /// once per view by `(scope, first_decl)` (WP-4776).
    default_arg_adds: OnceCell<DefaultArgAdds>,
    /// Memoized `entity_has_any_default` for multi-declaration entities
    /// (WP-4776).
    entity_has_default: RefCell<HashMap<DeclId, bool>>,
    /// Per-name expansion-mapped TU locations of all written references and
    /// lookup-sensitive declarations (`using`, friend, explicit spec/inst),
    /// built lazily once per view for the gained-region check on moved
    /// function-template redeclarations (WP-4783).
    name_ref_index: OnceCell<Option<Box<NameRefIndex>>>,
}

/// Expansion-mapped TU locations of references and lookup-sensitive
/// declarations, indexed by [`DeclName`] once per [`View`] (WP-4783).
struct NameRefIndex {
    /// Known file expansion locations per referenced name, sorted by TU order.
    by_name: HashMap<DeclName, Vec<Loc>>,
    /// Names with any unlocated or non-main-unit reference/declaration
    /// (fail closed on gained-region queries for those names).
    unlocated_names: HashSet<DeclName>,
    /// Non-builtin written references with neither `entity` nor `found`
    /// (e.g. unresolved dependent calls), sorted by TU order.
    unresolved_locs: Vec<Loc>,
    /// True if any unresolved non-builtin written reference lacked a known loc.
    has_unlocated_unresolved: bool,
    /// All `RefRole::Operator` written references (guards C++20 rewritten
    /// operators), sorted by TU order.
    operator_locs: Vec<Loc>,
    /// True if any `RefRole::Operator` written reference lacked a known loc.
    has_unlocated_operator: bool,
}

impl NameRefIndex {
    fn record_name(
        by_name: &mut HashMap<DeclName, Vec<Loc>>,
        unlocated_names: &mut HashSet<DeclName>,
        name: DeclName,
        exp: Loc,
        known: bool,
    ) {
        if name.is_empty() {
            return;
        }
        if known {
            by_name.entry(name).or_default().push(exp);
        } else {
            unlocated_names.insert(name);
        }
    }

    fn record_lookup_decls(
        ast: &Ast,
        loc_src: LocSource<'_>,
        by_name: &mut HashMap<DeclName, Vec<Loc>>,
        unlocated_names: &mut HashSet<DeclName>,
    ) {
        for d in ast.decls.ids() {
            step(1);
            let node = ast.decls.get(d);
            if node.has(DeclFlags::INVALID) || node.has(DeclFlags::IMPLICIT) {
                continue;
            }
            let interesting = matches!(
                node.kind(),
                DeclKind::Using | DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow
            ) || is_friend_decl(ast, d)
                || ast.spec_info(d).is_some_and(|(_, s)| {
                    matches!(
                        s.kind,
                        SpecKind::ExplicitSpecialization
                            | SpecKind::ExplicitInstantiationDeclaration
                            | SpecKind::ExplicitInstantiationDefinition
                    )
                });
            if !interesting {
                continue;
            }
            let name = node.name();
            if name.is_empty() {
                continue;
            }
            if ast.modules.owner(d).unit != 0 {
                unlocated_names.insert(name);
                continue;
            }
            let raw =
                ast.decl_extent(d).filter(|e| e.full.is_valid()).map_or(node.loc(), |e| e.full.lo);
            let exp = loc_src.expansion_loc(raw);
            Self::record_name(by_name, unlocated_names, name, exp, loc_src.is_known_file_loc(exp));
        }
    }

    fn build(ast: &Ast, loc_src: LocSource<'_>) -> Option<Self> {
        if !ast.written_refs.is_on() {
            return None;
        }
        let mut by_name: HashMap<DeclName, Vec<Loc>> = HashMap::new();
        let mut unlocated_names: HashSet<DeclName> = HashSet::new();
        let mut unresolved_locs: Vec<Loc> = Vec::new();
        let mut has_unlocated_unresolved = false;
        let mut operator_locs: Vec<Loc> = Vec::new();
        let mut has_unlocated_operator = false;

        for (_, wref) in ast.written_refs.iter() {
            step(1);
            if wref.flags & crate::written_refs::REF_BUILTIN != 0
                && wref.entity.is_none()
                && wref.found.is_none()
            {
                continue;
            }
            let exp = loc_src.expansion_loc(wref.range.lo);
            let known = loc_src.is_known_file_loc(exp);
            if wref.role == RefRole::Operator {
                if known {
                    operator_locs.push(exp);
                } else {
                    has_unlocated_operator = true;
                }
            }
            let mut saw_decl = false;
            for ent in [wref.entity, wref.found].into_iter().flatten() {
                saw_decl = true;
                let n1 = ast.decls.get(ent).name();
                Self::record_name(&mut by_name, &mut unlocated_names, n1, exp, known);
                let stripped = ast.strip_shadow(ent);
                if stripped != ent {
                    let n2 = ast.decls.get(stripped).name();
                    if n2 != n1 {
                        Self::record_name(&mut by_name, &mut unlocated_names, n2, exp, known);
                    }
                }
            }
            if !saw_decl {
                if known {
                    unresolved_locs.push(exp);
                } else {
                    has_unlocated_unresolved = true;
                }
            }
        }

        Self::record_lookup_decls(ast, loc_src, &mut by_name, &mut unlocated_names);

        for locs in by_name.values_mut() {
            locs.sort_by(|&a, &b| loc_src.cmp_in_tu(a, b));
        }
        unresolved_locs.sort_by(|&a, &b| loc_src.cmp_in_tu(a, b));
        operator_locs.sort_by(|&a, &b| loc_src.cmp_in_tu(a, b));

        Some(Self {
            by_name,
            unlocated_names,
            unresolved_locs,
            has_unlocated_unresolved,
            operator_locs,
            has_unlocated_operator,
        })
    }

    fn has_loc_in_half_open(locs: &[Loc], loc_src: LocSource<'_>, lo: Loc, hi: Loc) -> bool {
        let idx = locs.partition_point(|&loc| loc_src.cmp_in_tu(loc, lo).is_lt());
        locs.get(idx).is_some_and(|&loc| loc_src.cmp_in_tu(loc, hi).is_lt())
    }

    fn has_any_in_half_open(
        &self,
        loc_src: LocSource<'_>,
        name: DeclName,
        lo: Loc,
        hi: Loc,
    ) -> bool {
        if self.has_unlocated_unresolved
            || self.unlocated_names.contains(&name)
            || Self::has_loc_in_half_open(&self.unresolved_locs, loc_src, lo, hi)
        {
            return true;
        }
        if name.as_operator().is_some()
            && (self.has_unlocated_operator
                || Self::has_loc_in_half_open(&self.operator_locs, loc_src, lo, hi))
        {
            return true;
        }
        self.by_name
            .get(&name)
            .is_some_and(|locs| Self::has_loc_in_half_open(locs, loc_src, lo, hi))
    }
}

/// How many distinct canonical entities (`ast.first(d)`) appear under a name
/// across all namespace-scope lookup tables of the unit (WP-4086).
#[derive(Clone, Copy, PartialEq, Eq)]
enum NsNamePresence {
    /// Exactly one canonical entity appears under this name.
    One(DeclId),
    /// Two or more distinct canonical entities appear under this name.
    Many,
}

/// A friend declaration an added class carries into its new namespace.
#[derive(Clone, Copy)]
struct MovedFriend {
    /// The friend function or function template; the befriended (or
    /// declared) class; for a specialization, the friend's target.
    decl: DeclId,
    /// How it conflicts there.
    side: Side,
}

/// How a declaration brought into a namespace conflicts with what the
/// namespace declares ([`View::dest_conflict`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// By its [`ConflictClass`].
    Decl,
    /// A friend of a templated class: its types may be dependent, so it
    /// may conflict with any declaration of another entity.
    Templated,
    /// An unqualified `friend class-key identifier`: the class is looked
    /// up (or declared) again in the innermost enclosing namespace,
    /// which any declaration of the name but a class makes ill-formed
    /// ([dcl.type.elab]/4, [namespace.memdef]/3).
    Class,
    /// A friend naming a specialization by an unqualified template-id
    /// (`friend void g<>(int);`, `friend class D<int>;`): its template
    /// is looked up again from the new place, so the lookups of the name
    /// there are refused.
    Specialization,
}

/// What the walk of the classes the view adds reads ([`View::friends`]).
#[derive(Default)]
pub(crate) struct FriendIndex {
    /// The friends each added class carries, by `(namespace normalized,
    /// name)`.
    by_name: HashMap<(NsRef, DeclName), Vec<MovedFriend>>,
    /// Qualified function or function-template friends carried by added
    /// classes, indexed by function name (WP-4001): a moved qualified friend
    /// may redeclare an unqualified friend in its target namespace.
    pub(crate) moved_qual_by_name: HashMap<DeclName, Vec<DeclId>>,
    /// The destinations (normalized) of an added class the walk could not
    /// read whole: nested deeper than [`NEST_BOUND`], or befriending a
    /// class it cannot name. Every lookup there is refused.
    pub(crate) unread: HashMap<NsRef, DeclId>,
    /// Added classes with a member declared outside the class (an
    /// out-of-line definition, left behind by the move).
    out_of_line: HashSet<DeclId>,
}

/// The namespaces some namespaces reach in the unit through
/// using-directives and inline namespaces ([`View::targets_find`]).
struct Reach {
    /// The namespaces (primary).
    spaces: HashSet<DeclId>,
    /// The table probes made so far (one per namespace per name).
    probes: Cell<usize>,
    /// Once the probes would exceed the unit's table entries, every name
    /// the namespaces' tables have an entry for (one scan).
    names: OnceCell<HashSet<DeclName>>,
}

/// Up to two distinct entities (first declarations).
#[derive(Clone, Copy, Default)]
struct Two([Option<DeclId>; 2]);

impl Two {
    fn put(&mut self, e: DeclId) {
        if self.0.contains(&Some(e)) {
            return;
        }
        if let Some(slot) = self.0.iter_mut().find(|x| x.is_none()) {
            *slot = Some(e);
        }
    }

    /// True when an entity other than `e` was put.
    fn other_than(self, e: DeclId) -> bool {
        self.0.iter().flatten().any(|&x| x != e)
    }
}

/// How the conflict test classifies a declaration: a function without C
/// language linkage with a known parameter-type-list (keyed by it) that
/// is the same in every program the view stands for
/// ([`View::stable_function`]), a
/// function template, or anything else. Two declarations of different
/// entities cannot correspond ([basic.scope.scope]/4) when they are two
/// such functions whose parameter-type-lists (or `...`) differ, a
/// function and a function template, or a class or enumeration and a
/// variable, function, function template or enumerator (the type is
/// hidden, [basic.scope.hiding]/2); anything else may.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum ConflictClass {
    /// `(variadic, canonical parameter types)`.
    Plain(bool, Vec<crate::ids::QualType>),
    Template,
    Other,
}

/// What a namespace declares under one name in the view, for
/// [`View::dest_conflict`]: its own table entries (not through an inline
/// namespace, not removed), the `add`s to it and the friends added
/// classes carry into it, by entity and [`ConflictClass`].
#[derive(Default)]
pub(crate) struct NameSummary {
    /// Every non-using declaration.
    any: Two,
    /// Functions by parameter-type-list.
    plain: HashMap<(bool, Vec<crate::ids::QualType>), Two>,
    /// Function templates.
    template: Two,
    /// The others.
    other: Two,
    /// Every declaration but a class (not a template), for a
    /// [`Side::Class`] friend.
    nonclass: Two,
    /// Every declaration but a class or enumeration (not a template).
    nontag: Two,
    /// The others, but a class or enumeration.
    other_nontag: Two,
    /// Every declaration but a variable, function, function template or
    /// enumerator (which hide a class or enumeration of their name,
    /// [basic.scope.hiding]/2).
    nonhider: Two,
    /// The using-declarations of the namespace's table (by a shadow
    /// present in the view).
    pub(crate) table_usings: Vec<DeclId>,
    /// The added using-declarations (a shadow stands for its own).
    pub(crate) added_usings: Vec<DeclId>,
    /// A namespace the view re-homes or creates there has the name.
    pub(crate) namespace: bool,
}

/// [`NsCounterfactual::remove`], indexed for O(1) membership tests.
#[derive(Default)]
struct RemoveIndex {
    /// Each removed declaration.
    decls: HashSet<DeclId>,
    /// The first declaration of each removed declaration's entity.
    entities: HashSet<DeclId>,
    /// `(namespace normalized, first declaration)` of each entry.
    at: HashSet<(NsRef, DeclId)>,
    /// `(namespace normalized, d)` of each entry `d`, and `(namespace,
    /// using-declaration)` of each entry that is a using-declaration's
    /// shadow.
    using_at: HashSet<(NsRef, DeclId)>,
    /// The namespaces (normalized) of the entries.
    spaces: HashSet<NsRef>,
}

/// The positions in `add` of the adds to one namespace, by what a lookup
/// there must read ([`View::holder_adds`]).
#[derive(Default)]
struct HolderAdds {
    /// By the names a lookup of which must read the add: its own (a
    /// using-declaration's and its shadows'), and those of the members it
    /// carries, the classes its elaborated-type-specifiers declare and the
    /// classes it names ([`View::carried_left`]).
    by_name: HashMap<DeclName, Vec<u32>>,
    /// Read by a lookup of any name (what they carry is not known).
    every: Vec<u32>,
    /// The using-directives.
    dirs: Vec<u32>,
}

/// The elaborated occurrences and declaration names changed by the view.
#[derive(Default)]
struct TagEdits {
    moved: HashMap<DeclName, Vec<(usize, NsRef, DeclId)>>,
    removed: HashSet<usize>,
    changed: HashSet<DeclName>,
    added_types: HashMap<DeclName, HashSet<NsRef>>,
    /// A lookup can see a different namespace or alias along a route.
    changes_routes: bool,
    /// The set of edges or scope parents changes directly.
    changes_graph: bool,
    changes_types: bool,
}

/// Canonical parameter-type-list key `(variadic, canonical_params)` for
/// indexing plain functions standing in a namespace (WP-4001).
pub(crate) type FnParamKey = (bool, Vec<crate::ids::QualType>);

/// Indexed summary of every function or function-template declaration
/// standing in exact namespace `t` under `name` in the view (WP-4001).
/// Built once per `(t, name, friends)` and memoized on [`View`].
#[derive(Default)]
pub(crate) struct StandingIndex {
    /// Plain ordinary functions and unqualified friends grouped by canonical
    /// parameter-type-list key.
    pub(crate) by_key: HashMap<FnParamKey, Vec<DeclId>>,
    /// Up to two function templates standing in `t` under `name` (enough to
    /// find a template other than the queried friend itself).
    pub(crate) templates: Vec<DeclId>,
    /// Up to two `ConflictClass::Other` function candidates in `t` under
    /// `name`, in table/add order.
    pub(crate) others: Vec<DeclId>,
    /// Kept qualified function friends targeting `t` with stable signature,
    /// grouped by canonical parameter-type-list key (cannot introduce in `t`,
    /// but can redeclare an unqualified friend that introduces the same entity).
    pub(crate) qual_by_key: HashMap<FnParamKey, Vec<DeclId>>,
    /// Up to two kept/moved qualified function friends targeting `t` whose
    /// signature is unstable or non-plain.
    pub(crate) qual_others: Vec<DeclId>,
    /// Up to two kept/moved qualified function-template friends targeting `t`.
    pub(crate) qual_templates: Vec<DeclId>,
    /// First non-function, non-template, non-plain-tag entity standing in
    /// exact `t` under `name`, if any.
    pub(crate) non_fn_non_tag: Option<DeclId>,
    /// First kept or added using-declaration of `name` in exact `t`, if any.
    pub(crate) first_using: Option<DeclId>,
}

/// [`View::scope_names`]'s type.
type ScopeNames =
    RefCell<HashMap<(NsRef, DeclName, Friends, bool), Option<std::rc::Rc<Vec<NsRef>>>>>;
/// [`View::standing_memo`]'s type.
type StandingMemo = RefCell<HashMap<(NsRef, DeclName, Friends), std::rc::Rc<StandingIndex>>>;
/// [`View::stable_memo`]'s type.
type StableMemo = RefCell<HashMap<(DeclId, NsRef, StableOpts), Result<(), &'static str>>>;
/// [`View::tag_names`]'s type.
type TagNames = RefCell<HashMap<(DeclId, DeclName), std::rc::Rc<Vec<DeclId>>>>;
/// [`View::dir_index`]'s type.
type DirIndex = RefCell<HashMap<(NsRef, Option<LookupLimit>), HashMap<NsRef, Option<DeclId>>>>;
/// [`View::regroup_memo`]'s type.
type RegroupMemo = RefCell<HashMap<(DeclId, DeclName, Option<LookupLimit>), Option<NsViewError>>>;
/// [`View::base_hierarchies`]'s type.
type BaseHierarchyMemo =
    RefCell<HashMap<(DeclId, Friends), Result<std::rc::Rc<BaseHierarchy>, &'static str>>>;

/// The closed base hierarchy `H` of a class definition under rule K′
/// (spec/ast.md §4.3.1, WP-4001 stage 1b): every base class, class template
/// primary pattern, partial specialization, and explicit specialization
/// reachable from the class's base-specifiers, together with all of their
/// injected-class-names.
struct BaseHierarchy {
    /// Complete definitions of every node in `H` (not including the root class).
    nodes: Vec<DeclId>,
    /// Injected-class-names of every node (and owning class template) in `H`.
    injected_names: HashSet<DeclName>,
}

/// The resolved syntactic target of one base-specifier under rule K′.
#[derive(Clone, Copy)]
enum BaseTarget {
    /// A plain non-templated, non-specialization `CXXRecord` (first decl).
    Record(DeclId),
    /// A `ClassTemplate` (first decl) named by a template-id.
    ClassTemplate(DeclId),
}

/// The members of a lexical context with a source extent, for
/// [`View::tag_carriers`]: `(full.lo, full.hi, member)` sorted by start,
/// and the running maximum of the ends.
struct CtxSpans {
    rows: Vec<(u32, u32, DeclId)>,
    max_hi: Vec<u32>,
}

/// A recomputation's cache key: `(using-declaration, name, namespace
/// holding it)`.
type UsingKey = (DeclId, DeclName, NsRef);

/// What a using-declaration brings in under the view.
#[derive(Clone)]
enum UsingOutcome {
    /// Exactly these declarations (never empty).
    Exact(Vec<DeclId>),
    /// Refused: the unit's shadows, flagged.
    NotExact,
    /// The view makes the program ill-formed: this using-declaration
    /// names nothing.
    IllFormed(DeclId),
}

/// Entries of the written-reference table, for written names.
#[derive(Clone, Debug, Default)]
pub(crate) struct RefIndex {
    /// The table's length when built.
    len: usize,
    /// The first `UsingDirective` entry by `(range.lo, range.hi)`.
    udir: HashMap<(u32, u32), WrittenRefId>,
    /// The first `NamespaceAlias` entry by its enclosing alias.
    alias: HashMap<DeclId, WrittenRefId>,
    /// The unqualified names that a declaration's type may depend on
    /// (`Type`, `Template`, `Expr`, `Nns`, `Elaborated`, `Concept`,
    /// `Operator`, `UdSuffix` entries without a qualifier, not after
    /// `.`/`->`), `(range.lo, entry)`, ascending ([`View::stable`]).
    unqual: Vec<(u32, WrittenRefId)>,
    /// The same roles' entries with a qualifier or after `.`/`->`,
    /// `(range.lo, entry)`, ascending ([`View::stable`]: what they find
    /// reads differently when the view adds or removes their name).
    named: Vec<(u32, WrittenRefId)>,
    /// The `RefRole::Base` entries, by their enclosing class definition
    /// `DeclId`, in table order (rule K′).
    bases: HashMap<DeclId, Vec<WrittenRefId>>,
}

impl RefIndex {
    /// Scans the written-reference table once.
    fn build(ast: &Ast) -> RefIndex {
        let refs = &ast.written_refs;
        let mut x = RefIndex { len: refs.len(), ..RefIndex::default() };
        for (id, r) in refs.iter() {
            if matches!(
                r.role,
                RefRole::Type
                    | RefRole::Template
                    | RefRole::Expr
                    | RefRole::Nns
                    | RefRole::Elaborated
                    | RefRole::Concept
                    | RefRole::Operator
                    | RefRole::UdSuffix
            ) {
                if r.qualifier == crate::written_refs::RefQualifier::NONE
                    && r.flags & crate::written_refs::REF_MEMBER == 0
                {
                    x.unqual.push((r.range.lo.to_raw(), id));
                } else {
                    x.named.push((r.range.lo.to_raw(), id));
                }
            }
            match r.role {
                RefRole::UsingDirective => {
                    x.udir.entry((r.range.lo.to_raw(), r.range.hi.to_raw())).or_insert(id);
                }
                RefRole::NamespaceAlias => {
                    if let Some(a) = r.enclosing {
                        x.alias.entry(a).or_insert(id);
                    }
                }
                RefRole::Base => {
                    if let Some(enc) = r.enclosing {
                        x.bases.entry(enc).or_default().push(id);
                    }
                }
                _ => {}
            }
        }
        x.unqual.sort_unstable();
        x.named.sort_unstable();
        x
    }
}

/// A name as written: its components, outermost first, or not known.
enum Written {
    /// Known components.
    Known {
        /// The component names (namespaces, aliases), innermost last.
        names: Vec<DeclName>,
        /// It starts with `::`.
        global: bool,
        /// The namespace aliases among the components.
        aliases: Vec<DeclId>,
        /// The declarations the components found in the unit
        /// (namespaces, aliases), innermost first.
        comps: Vec<DeclId>,
    },
    /// Not recorded (the written-reference table or the
    /// declaration-extent table was off, a module image), or not a
    /// chain of namespace names.
    Unknown,
}

impl<'a, 'c> View<'a, 'c> {
    /// The view, after checking every entry of `cf`.
    pub(crate) fn new(ast: &'a Ast, cf: &'c NsCounterfactual<'c>) -> Result<Self, NsViewError> {
        Self::new_with_positions(ast, cf, None)
    }

    #[cfg(test)]
    fn new_for_test(ast: &'a Ast, cf: &'c NsCounterfactual<'c>) -> Self {
        Self::init(ast, cf, None).expect("valid test counterfactual")
    }

    #[allow(clippy::too_many_lines, reason = "one initialization per view cache")]
    fn init(
        ast: &'a Ast,
        cf: &'c NsCounterfactual<'c>,
        exact: Option<Box<ExactPositions<'a>>>,
    ) -> Result<Self, NsViewError> {
        let layout = !cf.new_ns.is_empty() || !cf.rehome_ns.is_empty() || !cf.rename_ns.is_empty();
        Ok(View {
            ast,
            cf,
            exact,
            layout,
            rename_layout: (!cf.rename_ns.is_empty())
                .then(|| RenameLayout::build(ast, cf))
                .transpose()?,
            using_stack: RefCell::default(),
            dir_cache: RefCell::default(),
            fail: RefCell::default(),
            cut: Cell::new(false),
            using_cache: RefCell::default(),
            unplaced: Cell::new(false),
            seen_max: Cell::new(0),
            written_cache: RefCell::default(),
            moved_dir_cache: RefCell::default(),
            add_index: OnceCell::new(),
            add_names: OnceCell::new(),
            add_by_ns: OnceCell::new(),
            add_ns_of: OnceCell::new(),
            touch_index: OnceCell::new(),
            nested_touch: OnceCell::new(),
            reach: OnceCell::new(),
            finds_cache: RefCell::default(),
            friend_index: OnceCell::new(),
            summaries: RefCell::default(),
            standing_memo: RefCell::default(),
            remove_index: OnceCell::new(),
            shadow_index: OnceCell::new(),
            regroup_memo: RefCell::default(),
            dir_index: RefCell::default(),
            tag_spans: RefCell::default(),
            local_externs: OnceCell::new(),
            moved_block_externs: OnceCell::new(),
            tag_names: RefCell::default(),
            tag_edits: OnceCell::new(),
            tag_stability: RefCell::default(),
            tag_busy: RefCell::default(),
            stable_memo: RefCell::default(),
            stable_busy: RefCell::default(),
            stable_depth: Cell::new(0),
            delta: OnceCell::new(),
            front: OnceCell::new(),
            scope_names: RefCell::default(),
            holder_adds: RefCell::default(),
            extentless: OnceCell::new(),
            visible: RefCell::default(),
            visible_busy: RefCell::default(),
            ref_index: RefCell::default(),
            coverage: RefCell::default(),
            base_hierarchies: RefCell::default(),
            base_name_found: RefCell::default(),
            explicit_specs: RefCell::default(),
            node_open_using: RefCell::default(),
            ns_name_presence: OnceCell::new(),
            default_arg_adds: OnceCell::new(),
            entity_has_default: RefCell::default(),
            name_ref_index: OnceCell::new(),
        })
    }

    fn new_with_positions(
        ast: &'a Ast,
        cf: &'c NsCounterfactual<'c>,
        exact: Option<Box<ExactPositions<'a>>>,
    ) -> Result<Self, NsViewError> {
        let v = Self::init(ast, cf, exact)?;
        let layout = v.layout;
        if cf.is_empty() {
            return Ok(v);
        }
        for &(t, d) in cf.add.iter().chain(cf.remove) {
            v.check_decl(d)?;
            match t {
                NsRef::Real(t) => v.check_decl(t)?,
                NsRef::New(i) if i as usize >= cf.new_ns.len() => {
                    return Err(NsViewError::NoSuchNewNs(i));
                }
                NsRef::New(_) => {}
            }
        }
        for n in cf.new_ns {
            v.check_ns(n.parent)?;
        }
        for &(d, p) in cf.rehome_ns {
            v.check_decl(d)?;
            if ast.decls.get(d).kind() != DeclKind::Namespace {
                return Err(NsViewError::RehomeNotNamespace(d));
            }
            v.check_ns(p)?;
        }
        for &(t, d) in cf.add.iter().chain(cf.remove) {
            v.check_ns(t)?;
            if matches!(
                ast.decls.get(d).kind(),
                DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export
            ) {
                return Err(NsViewError::NamespaceInAddRemove(d));
            }
        }
        for &(t, d) in cf.remove {
            if v.norm(t) != v.norm(NsRef::Real(v.member_home(d))) {
                return Err(NsViewError::NotAMember { ns: t, decl: d });
            }
        }
        if layout {
            v.check_parent_cycles()?;
            v.check_layout_names()?;
        }
        if cf.rename_ns.is_empty()
            || !cf.new_ns.is_empty()
            || !cf.rehome_ns.is_empty()
            || !cf.add.is_empty()
            || !cf.remove.is_empty()
        {
            v.check_plain_runs()?;
            v.check_macro_state(None)?;
        }
        Ok(v)
    }

    /// Refuses ([`NsViewError::ParentCycle`]) a namespace the view
    /// creates or re-homes whose parent chain returns to itself.
    fn check_parent_cycles(&self) -> Result<(), NsViewError> {
        let cf = self.cf;
        let starts = (0..cf.new_ns.len() as u32)
            .map(NsRef::New)
            .chain(cf.rehome_ns.iter().map(|&(d, _)| NsRef::Real(self.ns_primary(d))));
        for s in starts {
            let mut seen = vec![s];
            let mut cur = s;
            while let Some(p) = self.parent(cur) {
                if seen.contains(&p) {
                    return Err(NsViewError::ParentCycle(p));
                }
                seen.push(p);
                cur = p;
            }
        }
        Ok(())
    }

    /// Refuses a namespace the view
    /// re-homes or creates that would be one namespace with another, or
    /// make the program ill-formed ([namespace.def.general]/2, whose
    /// lookup searches the parent and its inline namespace set): its new
    /// parent (or a namespace of the parent's inline set in the view)
    /// declares its name (a namespace, which it would extend; anything
    /// else, an error), the view adds a declaration of that name there,
    /// or another namespace re-homed or created there shares it. For a
    /// new namespace, rule L1 also checks the parent's inline ancestors.
    /// The view does not merge namespaces. Refused too: re-homing an unnamed
    /// namespace, whose implicit using-directive ([namespace.unnamed]/1)
    /// belongs to its old parent, and creating one. Blames the declaration
    /// met, else the namespace (for a new one, its nearest real
    /// enclosing namespace). Quadratic in the namespaces re-homed and
    /// created (each one's parent's inline set), linear in the rest.
    fn check_layout_names(&self) -> Result<(), NsViewError> {
        if self.rename_layout.is_some() {
            return self.check_rename_layout_names();
        }
        let ast = self.ast;
        // `(namespace, parent in the view, name)`, each namespace once.
        let mut placed: Vec<(NsRef, NsRef, DeclName)> = Vec::new();
        let mut once: HashSet<DeclId> = HashSet::new();
        for &(r, _) in self.cf.rehome_ns {
            let r = self.ns_primary(r);
            if !once.insert(r) {
                continue;
            }
            let name = ast.decls.get(r).name();
            if name.is_empty() {
                return Err(NsViewError::Unanswerable(r));
            }
            let p = self.parent(NsRef::Real(r)).unwrap_or(NsRef::Real(ast.tu));
            placed.push((NsRef::Real(r), p, name));
        }
        for (i, n) in self.cf.new_ns.iter().enumerate() {
            let me = NsRef::New(i as u32);
            let name = DeclName::ident(n.name);
            if name.is_empty() || ast.symbols().as_str(n.name).is_empty() {
                return Err(NsViewError::Unanswerable(self.real_above(me)));
            }
            placed.push((me, self.norm(n.parent), name));
        }
        let blame = |me: NsRef| match me {
            NsRef::Real(d) => d,
            NsRef::New(_) => self.real_above(me),
        };
        let mut by_key: HashMap<(NsRef, DeclName), NsRef> = HashMap::new();
        for &(me, p, name) in &placed {
            if let Some(&other) = by_key.get(&(p, name)) {
                let d = if matches!(me, NsRef::Real(_)) { me } else { other };
                return Err(NsViewError::Unanswerable(blame(d)));
            }
            by_key.insert((p, name), me);
        }
        for &(me, p, name) in &placed {
            if matches!(me, NsRef::New(_))
                && let Some(collision) = self.inline_ancestor_namespace_collision(p, name)
            {
                tally(rule::INLINE_ANCESTOR);
                return Err(NsViewError::InlineNamespaceCollision(collision));
            }
            for h in std::iter::once(p).chain(self.inline_set(p)) {
                if h != p && by_key.contains_key(&(h, name)) {
                    return Err(NsViewError::InlineNamespaceCollision(blame(me)));
                }
                if let NsRef::Real(hd) = h {
                    for x in ast.lookup.lookup_local(hd, name).iter() {
                        let same = ast.decls.get(x).kind() == DeclKind::Namespace
                            && NsRef::Real(self.ns_primary(x)) == me;
                        if !same && !self.removed(x) {
                            if ast.decls.get(x).kind() == DeclKind::Namespace
                                && self.parent(NsRef::Real(self.ns_primary(x))) != Some(p)
                            {
                                return Err(NsViewError::InlineNamespaceCollision(x));
                            }
                            return Err(NsViewError::Unanswerable(x));
                        }
                    }
                }
                if let Some(&a) = self.add_names().get(&(h, name)).and_then(|v| v.first()) {
                    return Err(NsViewError::Unanswerable(a));
                }
            }
        }
        Ok(())
    }

    /// Rule L1: a namespace opening in an inline ancestor of `parent`
    /// can extend the new namespace. The view cannot merge those entities
    /// ([namespace.def.general]/2, WP-4032).
    fn inline_ancestor_namespace_collision(
        &self,
        mut parent: NsRef,
        name: DeclName,
    ) -> Option<DeclId> {
        while self.is_inline(parent) {
            parent = self.parent(parent)?;
            if let NsRef::Real(ancestor) = parent
                && let Some(same) = self.ast.lookup.lookup_local(ancestor, name).iter().find(|&d| {
                    self.ast.decls.get(d).kind() == DeclKind::Namespace && !self.removed(d)
                })
            {
                return Some(same);
            }
        }
        None
    }

    /// The nearest real namespace enclosing `r` in the view (itself when
    /// real; checked views have no parent cycle).
    fn real_above(&self, r: NsRef) -> DeclId {
        let mut cur = r;
        for _ in 0..CHAIN_BOUND {
            match cur {
                NsRef::Real(d) => return d,
                NsRef::New(_) => match self.parent(cur) {
                    Some(p) => cur = p,
                    None => break,
                },
            }
        }
        self.ast.tu
    }

    /// The answer, unless the lookup met a refusal or an ill-formed
    /// using-declaration.
    fn finish<T>(&self, t: T) -> Result<T, NsViewError> {
        match self.fail.take() {
            Some(e) => Err(e),
            None => Ok(t),
        }
    }

    /// Records the first refusal or ill-formedness.
    fn refuse(&self, e: NsViewError) {
        let mut f = self.fail.borrow_mut();
        if f.is_none() {
            *f = Some(e);
        }
    }

    fn check_decl(&self, d: DeclId) -> Result<(), NsViewError> {
        if d.index() < self.ast.decls.next_id().index() {
            Ok(())
        } else {
            Err(NsViewError::NoSuchDecl(d))
        }
    }

    /// `r` as the view names namespaces, after checking it names one.
    fn check_ns(&self, r: NsRef) -> Result<NsRef, NsViewError> {
        match r {
            NsRef::Real(d) => {
                self.check_decl(d)?;
                match self.ast.decls.get(d).kind() {
                    DeclKind::NamespaceAlias if self.alias_unsafe(d) => {
                        Err(NsViewError::Unanswerable(d))
                    }
                    DeclKind::Namespace | DeclKind::NamespaceAlias | DeclKind::TranslationUnit => {
                        Ok(self.norm(r))
                    }
                    _ => Err(NsViewError::NotANamespace(d)),
                }
            }
            NsRef::New(i)
                if (i as usize) < self.cf.new_ns.len()
                    || self.rename_layout.as_ref().is_some_and(|l| l.groups.contains_key(&r)) =>
            {
                Ok(self.norm(r))
            }
            NsRef::New(i) => Err(NsViewError::NoSuchNewNs(i)),
        }
    }

    /// True when the view may change what namespace alias `a` names (its
    /// unit target is then not followed): the view may change its written
    /// target ([`View::path_unsafe`]), or adds the alias to a namespace
    /// from where the target as written does not name the same namespace
    /// ([`View::written_same_from`]; a new namespace, or one inside a
    /// re-homed one, is not known to).
    pub(crate) fn alias_unsafe(&self, a: DeclId) -> bool {
        if self.cf.is_empty() {
            return false;
        }
        let w = self.alias_written(a);
        if self.path_unsafe(&w, a, 0) {
            return true;
        }
        let ast = self.ast;
        self.add_namespaces_of(a).iter().any(|&t| match (t, &w) {
            (NsRef::Real(td), Written::Known { global, comps, .. }) => {
                let first_t = ast.first(td);
                let same = match self.exact.as_ref().and_then(|exact| exact.placement(a)) {
                    Some(paste) => self.written_same_at(comps, *global, first_t, paste),
                    None => self.written_same_from(comps, *global, first_t),
                };
                !self.rehomed_around(first_t).is_empty() || !same
            }
            _ => true,
        })
    }

    /// The namespace (primary) declaration `d` is a member of, a shadow
    /// by its using-declaration.
    fn member_home(&self, d: DeclId) -> DeclId {
        let ast = self.ast;
        let d = match ast.decls.get(d).kind() {
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                ast.shadow_using(d).unwrap_or(d)
            }
            _ => d,
        };
        semantic_namespace(ast, d)
    }

    /// The primary namespace a declaration of a namespace (or an alias)
    /// names.
    pub(crate) fn ns_primary(&self, d: DeclId) -> DeclId {
        let ast = self.ast;
        ast.primary_context(ast.redecl_context(ast.resolve_alias(d)))
    }

    /// `r` (checked by [`View::new`]) as the view names namespaces.
    pub(crate) fn norm(&self, r: NsRef) -> NsRef {
        let primary = match r {
            NsRef::Real(d) => NsRef::Real(self.ns_primary(d)),
            NsRef::New(_) => r,
        };
        self.rename_layout.as_ref().map_or(primary, |l| l.canonical(primary))
    }

    /// The enclosing namespace of `y` in the view.
    pub(crate) fn parent(&self, y: NsRef) -> Option<NsRef> {
        if let Some(layout) = &self.rename_layout {
            return layout.groups.get(&self.norm(y))?.parent;
        }
        match y {
            NsRef::New(i) => self.cf.new_ns.get(i as usize).map(|n| self.norm(n.parent)),
            NsRef::Real(d) => {
                if let Some(&(_, p)) =
                    self.cf.rehome_ns.iter().rev().find(|&&(r, _)| self.ns_primary(r) == d)
                {
                    return Some(self.norm(p));
                }
                if d == self.ast.tu || self.ast.decls.get(d).kind() != DeclKind::Namespace {
                    return None;
                }
                Some(NsRef::Real(semantic_namespace(self.ast, d)))
            }
        }
    }

    fn is_inline(&self, y: NsRef) -> bool {
        if let Some(layout) = &self.rename_layout {
            return layout.groups.get(&self.norm(y)).is_some_and(|g| g.inline);
        }
        match y {
            NsRef::New(i) => self.cf.new_ns.get(i as usize).is_some_and(|n| n.inline),
            NsRef::Real(d) => self.ast.decls.namespace(d).is_some_and(NamespaceData::is_inline),
        }
    }

    /// How namespace `x` holds a member of namespace `y`: `Own` when they
    /// are the same, `Inline` when `y` is in `x`'s inline namespace set.
    fn holds(&self, y: NsRef, x: NsRef) -> Option<NsHeld> {
        if y == x {
            return Some(NsHeld::Own);
        }
        let mut cur = y;
        for _ in 0..CHAIN_BOUND {
            if !self.is_inline(cur) {
                return None;
            }
            match self.parent(cur) {
                Some(p) if p == x => return Some(NsHeld::Inline { via: y }),
                Some(p) => cur = p,
                None => return None,
            }
        }
        None
    }

    /// `x`'s inline namespace set in the view, outermost first.
    pub(crate) fn inline_set(&self, x: NsRef) -> Vec<NsRef> {
        if let Some(layout) = &self.rename_layout {
            return layout.inline_set(self.norm(x));
        }
        let mut set: Vec<NsRef> = Vec::new();
        let mut i = 0;
        let mut cur = Some(x);
        while let Some(c) = cur {
            let mut push = |k: NsRef| {
                if k != x && !set.contains(&k) && self.parent(k) == Some(c) && self.is_inline(k) {
                    set.push(k);
                }
            };
            if let NsRef::Real(cd) = c {
                for &k in self.ast.lookup.inline_children(cd) {
                    push(NsRef::Real(k));
                }
            }
            for &(r, _) in self.cf.rehome_ns {
                push(NsRef::Real(self.ns_primary(r)));
            }
            for k in 0..self.cf.new_ns.len() {
                push(NsRef::New(k as u32));
            }
            cur = set.get(i).copied();
            i += 1;
        }
        set
    }

    /// True when table entry `d` is absent from the view: removed from the
    /// namespace it is a member of (a shadow with its using-declaration),
    /// or a re-homed namespace's name in its old parent.
    fn removed(&self, d: DeclId) -> bool {
        let ast = self.ast;
        if ast.decls.get(d).kind() == DeclKind::Namespace {
            let e = ast.first(d);
            return self.cf.rehome_ns.iter().any(|&(r, _)| self.ns_primary(r) == e);
        }
        if self.cf.remove.is_empty() {
            return false;
        }
        let hd = semantic_namespace(ast, d);
        let home = self.norm(NsRef::Real(hd));
        let e = ast.first(d);
        let rm = self.rm();
        if let Some(u) = ast.shadow_using(d) {
            return rm.at.contains(&(home, e)) || rm.using_at.contains(&(home, u));
        }
        // Per declaration: the entity stays while an ordinary declaration
        // of it in `home` is left.
        rm.at.contains(&(home, e)) && !ast.redecls_of(d).any(|r| self.ordinary_in(r, hd))
    }

    /// True when declaration `d`'s entity is visible as a member of its
    /// namespace before declaration `limit` ([namespace.udecl]/11): an
    /// ordinary declaration of it there (not a friend declaration, not a
    /// block-scope `extern`, not removed by the view) was made before
    /// `limit`. Always true without a limit. Where the view moves one of
    /// them relative to the other the order is not known: a refusal
    /// ([`View::precedes`]).
    fn visible(&self, d: DeclId, limit: Option<LookupLimit>) -> bool {
        let Some(l) = limit else {
            self.note(d);
            if self.unplaced.get()
                && !self.cf.rehome_ns.is_empty()
                && !self.rehomed_around(d).is_empty()
            {
                self.refuse(NsViewError::Unanswerable(d));
                return false;
            }
            return true;
        };
        let ast = self.ast;
        let home = semantic_namespace(ast, d);
        ast.redecls_of(d).any(|r| self.ordinary_in(r, home) && self.before_limit(r, l))
    }

    /// True when declaration `r` makes its entity a member of namespace
    /// `home` (primary) in the view: an ordinary declaration there (not a
    /// friend declaration, not a block-scope `extern`) that the view does
    /// not remove.
    fn ordinary_in(&self, r: DeclId, home: DeclId) -> bool {
        let m = self.ast.decls.get(r).misc();
        m.friend() == FriendKind::None
            && !m.local_extern()
            && semantic_namespace(self.ast, r) == home
            && !self.in_remove(r)
    }

    /// True when declaration `d` precedes declaration `l` in the unit and
    /// the view keeps their order: a re-homing that moves one of them
    /// (inside a re-homed namespace) without the other leaves the order
    /// unknown, a refusal ([`NsViewError::Unanswerable`]).
    fn precedes(&self, d: DeclId, l: DeclId) -> bool {
        if !self.cf.rehome_ns.is_empty() && self.rehomed_around(d) != self.rehomed_around(l) {
            self.refuse(NsViewError::Unanswerable(l));
            return false;
        }
        d.index() < l.index()
    }

    /// The re-homed namespaces (primary, sorted) declaration `d` is, or
    /// is inside, lexically or semantically.
    fn rehomed_around(&self, d: DeclId) -> Vec<DeclId> {
        let ast = self.ast;
        let mut out = Vec::new();
        for lexical in [false, true] {
            let mut cur = Some(d);
            for _ in 0..CHAIN_BOUND {
                let Some(c) = cur else { break };
                if ast.decls.get(c).kind() == DeclKind::Namespace {
                    let p = self.ns_primary(c);
                    if !out.contains(&p)
                        && self.cf.rehome_ns.iter().any(|&(r, _)| self.ns_primary(r) == p)
                    {
                        out.push(p);
                    }
                }
                cur = if lexical { ast.decls.lexical_ctx(c) } else { ast.decls.get(c).ctx() };
            }
        }
        out.sort_unstable();
        out
    }

    /// Notes declaration `d` read by an unplaced recomputation (a
    /// namespace by its first declaration, where its name is declared).
    fn note(&self, d: DeclId) {
        if self.unplaced.get() {
            let ast = self.ast;
            let d = if ast.decls.get(d).kind() == DeclKind::Namespace { ast.first(d) } else { d };
            self.seen_max.set(self.seen_max.get().max(d.index()));
        }
    }

    /// True when the view adds using-declaration `u` (or one of its
    /// shadows) to namespace `at`.
    fn added_at(&self, u: DeclId, at: NsRef) -> bool {
        self.add_namespaces_of(u).contains(&at)
    }

    /// True when added declaration `d` moves only part of its entity:
    /// another declaration of it is not removed, so the pasted one would
    /// declare a different entity (or redeclare one elsewhere), which the
    /// view cannot answer. With [`Friends::Attached`], a friend declaration
    /// left elsewhere counts too (an over-refusal for namespace lookups);
    /// with [`Friends::Detached`], friend declarations left behind do not
    /// count (WP-4001).
    pub(crate) fn partial_move(&self, d: DeclId, friends: Friends) -> bool {
        self.partial_move_with_owner(d, friends, None, false)
    }

    /// Like [`Self::partial_move`], but ignores block-scope `extern`
    /// redeclarations (`Ast::is_block_scope_extern`) after the caller has
    /// already verified their enclosing declarations moved to the same target.
    pub(crate) fn partial_move_excluding_block_externs(&self, d: DeclId, friends: Friends) -> bool {
        self.partial_move_with_owner(d, friends, None, true)
    }

    fn partial_move_with_owner(
        &self,
        d: DeclId,
        friends: Friends,
        member_owner: Option<DeclId>,
        skip_block_externs: bool,
    ) -> bool {
        let ast = self.ast;
        let editable_members = member_owner == Some(ast.first(d));
        if !editable_members && self.friends().out_of_line.contains(&d) {
            return true;
        }
        if (!ast.all_redecls_c_language_linkage(d)
            || ast.c_language_linkage_entity_has_default_arg(d))
            && ast.redecls_of(d).any(|r| {
                !(r == d
                    || self.in_remove(r)
                    || (skip_block_externs && ast.is_block_scope_extern(r))
                    || (friends == Friends::Detached && is_friend_decl(ast, r)))
            })
        {
            return true;
        }
        self.keeps_template_move_declaration(d, editable_members, |r| self.in_remove(r))
    }

    pub(super) fn keeps_template_move_declaration(
        &self,
        d: DeclId,
        editable_members: bool,
        carried: impl Fn(DeclId) -> bool,
    ) -> bool {
        let ast = self.ast;
        // A template's explicit specializations and partial
        // specializations are declarations of it too, and an explicit
        // instantiation names it where it is written (no declaration the
        // view could remove).
        let template = match ast.decls.get(d).kind() {
            DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate => ast.first(d),
            _ => match ast.described_template(d) {
                Some(t) => ast.first(t),
                None => return false,
            },
        };
        // A written declaration of `s` (one in its context's member
        // list, not one made while matching it) the view keeps.
        let kept = |s: DeclId| {
            ast.redecls_of(s).any(|r| {
                !carried(r)
                    && ast.decls.lexical_ctx(r).is_some_and(|c| ast.members(c).any(|m| m == r))
            })
        };
        let t = &ast.templates;
        t.specs_of(template).iter().any(|&s| match ast.spec_info(s).map(|(_, i)| i.kind) {
            Some(
                SpecKind::ExplicitInstantiationDeclaration
                | SpecKind::ExplicitInstantiationDefinition,
            ) => true,
            Some(SpecKind::ExplicitSpecialization) => kept(s),
            _ => false,
        }) || t.partials_of(template).iter().any(|&i| t.partial(i).is_some_and(|p| kept(p.partial)))
            || (ast.decls.get(template).kind() == DeclKind::ClassTemplate
                && (self.member_explicit_left(template, editable_members)
                    || self.guide_left(template, &carried)))
    }

    /// True when a declaration of class template `template`'s members
    /// is left where the template was: an explicit specialization of a
    /// member of one of its specializations declared in a namespace
    /// (`template<> void C<int>::m() {}`, `template<> struct C<int>::D
    /// {};`, `template<> int C<int>::v = 1;`), an explicit instantiation
    /// of such a member (`template void C<int>::m();`), or an explicit
    /// specialization or instantiation, or a partial specialization, of
    /// a member template of one of its specializations
    /// ([temp.expl.spec]/2, [temp.explicit]/3). These class members cannot
    /// be removed by the view. An exact member query treats the owner's
    /// out-of-line explicit specializations as independently editable.
    /// Linear in the members of the template's specializations.
    fn member_explicit_left(&self, template: DeclId, editable_members: bool) -> bool {
        let ast = self.ast;
        let outside = |r: DeclId| {
            ast.decls.lexical_ctx(r).is_some_and(|c| {
                matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::Namespace
                        | DeclKind::TranslationUnit
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                )
            })
        };
        let t = &ast.templates;
        for &s in t.specs_of(template) {
            if ast.decls.member_list(s).is_none() {
                continue;
            }
            for m in ast.members(s) {
                if let Some((_, i)) = ast.member_spec_info(m) {
                    match i.kind {
                        SpecKind::ExplicitInstantiationDeclaration
                        | SpecKind::ExplicitInstantiationDefinition => return true,
                        SpecKind::ExplicitSpecialization
                            if !editable_members && ast.redecls_of(m).any(outside) =>
                        {
                            return true;
                        }
                        _ => {}
                    }
                }
                if matches!(
                    ast.decls.get(m).kind(),
                    DeclKind::FunctionTemplate | DeclKind::ClassTemplate | DeclKind::VarTemplate
                ) {
                    let mt = ast.first(m);
                    if t.specs_of(mt).iter().any(|&x| {
                        ast.spec_info(x).is_some_and(|(_, i)| match i.kind {
                            SpecKind::ExplicitInstantiationDeclaration
                            | SpecKind::ExplicitInstantiationDefinition => true,
                            SpecKind::ExplicitSpecialization => !editable_members,
                            _ => false,
                        })
                    }) || !t.partials_of(mt).is_empty()
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// True when a deduction guide for class template `template` (first
    /// declaration) written in its namespace is not removed
    /// ([temp.deduct.guide]/3: it must be declared in the template's
    /// scope, which the move leaves).
    fn guide_left(&self, template: DeclId, carried: &impl Fn(DeclId) -> bool) -> bool {
        let ast = self.ast;
        let Some(g) = ast.names.find_deduction_guide(template) else { return false };
        let written = |r: DeclId| {
            let pattern = ast.template_info(r).and_then(|i| i.pattern);
            !ast.decls.get(r).has(DeclFlags::IMPLICIT)
                && !pattern.is_some_and(|p| ast.decls.get(p).has(DeclFlags::IMPLICIT))
        };
        ast.lookup
            .lookup_local(semantic_namespace(ast, template), g)
            .iter()
            .any(|x| ast.redecls_of(x).any(|r| written(r) && !carried(r)))
    }

    /// True when `x` is a tuple-like structured binding's holding
    /// variable (implicit, so the scan of the bindings runs for those
    /// alone).
    fn is_holding(&self, x: DeclId) -> bool {
        let decl = self.ast.decls.get(x);
        decl.kind() == DeclKind::Var
            && decl.has(DeclFlags::IMPLICIT)
            && self.ast.decls.is_holding_var(x)
    }

    /// For table entry `d`, a shadow the view removes: the latest shadow
    /// of another using-declaration of `d`'s namespace naming the same
    /// entity that the view leaves, which the unit's table replaced with
    /// `d`. `None` for others. The index is built once per view, linear
    /// in the members of the namespaces a removed using-declaration (or
    /// shadow) was a member of.
    fn kept_shadow(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        ast.shadow_using(d)?;
        let index = self.shadow_index.get_or_init(|| {
            let mut spaces: Vec<DeclId> = Vec::new();
            let mut seen: HashSet<DeclId> = HashSet::new();
            for &(_, r) in self.cf.remove {
                step(1);
                if ast.decls.get(r).kind() == DeclKind::Using || ast.shadow_using(r).is_some() {
                    let n = semantic_namespace(ast, r);
                    if seen.insert(n) {
                        spaces.push(n);
                    }
                }
            }
            let mut index: HashMap<(DeclId, DeclId), Vec<DeclId>> = HashMap::new();
            for n in spaces {
                let mut ctxs: Vec<DeclId> = if ast.decls.get(n).kind() == DeclKind::Namespace {
                    ast.redecls_of(n).collect()
                } else {
                    vec![n]
                };
                while let Some(c) = ctxs.pop() {
                    if ast.decls.member_list(c).is_none() {
                        continue;
                    }
                    for m in ast.members(c) {
                        step(1);
                        match ast.decls.get(m).kind() {
                            DeclKind::UsingShadow => index
                                .entry((n, ast.first(ast.strip_shadow(m))))
                                .or_default()
                                .push(m),
                            DeclKind::LinkageSpec | DeclKind::Export => ctxs.push(m),
                            _ => {}
                        }
                    }
                }
            }
            for v in index.values_mut() {
                v.sort_unstable_by_key(|s| s.index());
            }
            index
        });
        let n = semantic_namespace(ast, d);
        let v = index.get(&(n, ast.first(ast.strip_shadow(d))))?;
        v.iter().rev().copied().find(|&s| {
            step(1);
            s != d && !self.removed(s)
        })
    }

    /// True when the view removes declaration `d` itself.
    pub(crate) fn in_remove(&self, d: DeclId) -> bool {
        !self.cf.remove.is_empty() && self.rm().decls.contains(&d)
    }

    /// [`View::remove_index`], built on first use.
    fn rm(&self) -> &RemoveIndex {
        let ast = self.ast;
        self.remove_index.get_or_init(|| {
            let mut x = RemoveIndex::default();
            for &(ns, r) in self.cf.remove {
                let ns = self.norm(ns);
                x.decls.insert(r);
                x.entities.insert(ast.first(r));
                x.at.insert((ns, ast.first(r)));
                x.using_at.insert((ns, r));
                x.spaces.insert(ns);
                if let Some(u) = ast.shadow_using(r) {
                    x.using_at.insert((ns, u));
                }
            }
            x
        })
    }

    /// The declarations (first ones) whose move carries table entry `x`
    /// with it, as its namespace declares both: an unscoped enumeration
    /// for its enumerator; a namespace-scope anonymous union's variable
    /// and class for a member reached through it; a structured binding
    /// declaration's variable for a binding. Empty for others.
    fn carriers(&self, x: DeclId) -> Vec<DeclId> {
        let ast = self.ast;
        let mut out = Vec::new();
        match ast.decls.get(x).kind() {
            DeclKind::EnumConstant => {
                if let Some(c) = ast.decls.get(x).ctx()
                    && ast.decls.get(c).kind() == DeclKind::Enum
                    && ast.is_transparent(c)
                {
                    out.push(ast.first(c));
                }
            }
            DeclKind::Binding => {
                if let Some(v) = ast.decls.binding_decomp(x)
                    && ast.decls.get(v).kind() == DeclKind::Var
                {
                    out.push(ast.first(v));
                }
            }
            DeclKind::IndirectField => {
                let mut chain = ast.lists.iter::<DeclId>(ast.indirect_field_chain(x));
                if let Some(v) = chain.next()
                    && ast.decls.get(v).kind() == DeclKind::Var
                {
                    out.push(ast.first(v));
                    if let Some(rec) = chain.next().and_then(|fl| ast.decls.get(fl).ctx()) {
                        out.push(ast.first(rec));
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// True when the view moves table entry `x` and what carries it
    /// ([`View::carriers`]) apart: one is removed without the other; or
    /// `x` is a class or enumeration that leaves with, or moves without,
    /// a declaration that declares it ([`View::tag_apart`]).
    fn carried_apart(&self, x: DeclId) -> bool {
        let c = self.carriers(x);
        if c.is_empty() {
            return self.tag_apart(x);
        }
        self.in_remove(x) != c.iter().any(|x| self.rm().entities.contains(x))
    }

    /// True when `x` is a class or enumeration declaration of a
    /// namespace (lexically, an `extern "C++"` or `export` block
    /// included): not a template's pattern, a specialization or an
    /// implicit declaration. An elaborated-type-specifier may have
    /// declared it ([basic.scope.pdecl]/7, [dcl.type.elab]/3).
    fn is_tag(&self, x: DeclId) -> bool {
        let ast = self.ast;
        let decl = ast.decls.get(x);
        matches!(decl.kind(), DeclKind::CXXRecord | DeclKind::Enum)
            && !decl.has(DeclFlags::IMPLICIT)
            && ast.described_template(x).is_none()
            && ast.spec_info(x).is_none()
            && ast.decls.lexical_ctx(x).is_some_and(|c| {
                matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::Namespace
                        | DeclKind::TranslationUnit
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                )
            })
    }

    /// The declarations that carry tag declaration `r` ([`View::is_tag`]):
    /// the members of its lexical context whose declaration as written
    /// contains it (`struct C { struct Impl* p; };` for `Impl`,
    /// `void f(struct E*);` for `E`, `struct G* q;` for `G`, `struct S {}
    /// s;` for `S`), which a move takes along as text, moving the name
    /// they declare with them ([basic.scope.pdecl]/7). Empty for a
    /// declaration of its own (`struct T;`). `None` when the
    /// declaration-extent table has no row for `r` (the table was off, a
    /// module image): not known. O(log n) in the context's members after
    /// one sort of them per query.
    fn tag_carriers(&self, r: DeclId) -> Option<Vec<DeclId>> {
        let ast = self.ast;
        let own = self.extent_file_range(ast.decl_extent(r)?.own)?;
        let mut out = Vec::new();
        let mut ctxs: Vec<DeclId> = ast.decls.lexical_ctx(r).into_iter().collect();
        let (lo, hi) = (own.lo.to_raw(), own.hi.to_raw());
        let mut depth = 0;
        while let Some(c) = ctxs.pop() {
            depth += 1;
            if depth > NEST_BOUND as usize {
                return None;
            }
            let spans = self.ctx_spans(c);
            let mut k = spans.rows.partition_point(|&(l, _, _)| l <= lo);
            while k > 0 {
                k -= 1;
                if spans.max_hi[k] < hi {
                    break;
                }
                let (start, end, member) = spans.rows[k];
                if member == r || start > lo || end < hi {
                    continue;
                }
                match ast.decls.get(member).kind() {
                    DeclKind::LinkageSpec | DeclKind::Export => ctxs.push(member),
                    _ => out.push(member),
                }
            }
        }
        Some(out)
    }

    fn extent_file_range(&self, span: Span) -> Option<Span> {
        match self.layout_evidence() {
            Some(table) => table.file_range(span),
            None => (span.is_valid() && span.lo < span.hi).then_some(span),
        }
    }

    /// The [`CtxSpans`] of lexical context `c`, built once per query.
    fn ctx_spans(&self, c: DeclId) -> std::rc::Rc<CtxSpans> {
        if let Some(x) = self.tag_spans.borrow().get(&c) {
            return std::rc::Rc::clone(x);
        }
        let ast = self.ast;
        let mut rows: Vec<(u32, u32, DeclId)> = Vec::new();
        if ast.decls.member_list(c).is_some() {
            for m in ast.members(c) {
                if ast.decls.get(m).has(DeclFlags::IMPLICIT) {
                    continue;
                }
                if let Some(full) = ast.decl_extent(m).and_then(|e| self.extent_file_range(e.full))
                {
                    rows.push((full.lo.to_raw(), full.hi.to_raw(), m));
                }
            }
        }
        rows.sort_unstable();
        let mut max_hi = Vec::with_capacity(rows.len());
        let mut top = 0;
        for &(_, h, _) in &rows {
            top = top.max(h);
            max_hi.push(top);
        }
        let x = std::rc::Rc::new(CtxSpans { rows, max_hi });
        self.tag_spans.borrow_mut().insert(c, std::rc::Rc::clone(&x));
        x
    }

    /// True when table entry `x`, a class or enumeration
    /// ([`View::is_tag`]), is moved apart from a declaration that carries
    /// one of its declarations ([`View::tag_carriers`]): a declaration of
    /// it removed while its carrier stays, or a kept declaration whose
    /// carrier is removed. An unknown extent is also a refusal when the
    /// view removes something from its namespace. O(1) unless the view removes something from its
    /// namespace.
    fn tag_apart(&self, x: DeclId) -> bool {
        let ast = self.ast;
        if self.cf.remove.is_empty() || !self.is_tag(x) {
            return false;
        }
        let rm = self.rm();
        let home = NsRef::Real(semantic_namespace(ast, x));
        if !rm.entities.contains(&ast.first(x)) && !rm.spaces.contains(&home) {
            return false;
        }
        for r in ast.redecls_of(x) {
            if !self.is_tag(r) {
                continue;
            }
            let Some(cs) = self.tag_carriers(r) else { return true };
            let gone = self.in_remove(r);
            let carried = cs.iter().any(|&c| self.in_remove(c));
            if !cs.is_empty() && gone != carried {
                return true;
            }
        }
        false
    }

    /// True when the view adds a declaration of `x`'s entity to namespace
    /// `t` (normalized). O(1) after one pass over `add`.
    fn added_to(&self, t: NsRef, x: DeclId) -> bool {
        let ast = self.ast;
        self.add_index
            .get_or_init(|| {
                self.cf.add.iter().map(|&(at, a)| (self.norm(at), ast.first(a))).collect()
            })
            .contains(&(t, ast.first(x)))
    }

    /// True when added declaration `d` carries a member named `name`
    /// ([`View::carriers`]: an enumerator, an anonymous union's member, a
    /// structured binding)
    /// that the view does not add to namespace `t` with it, or is such a
    /// member, named `name`, added without what carries it. Costs O(1)
    /// for a `d` that is neither named `name` nor a possible carrier (an
    /// enumeration, a variable, a class), so a query stays linear in the
    /// view's size.
    fn carried_left(&self, d: DeclId, name: DeclName, t: NsRef) -> bool {
        let ast = self.ast;
        let decl = ast.decls.get(d);
        if decl.name() == name {
            let c = self.carriers(d);
            if !c.is_empty() && !c.iter().any(|&x| self.added_to(t, x)) {
                return true;
            }
            if self.is_tag(d) {
                match self.tag_carriers(d) {
                    None => return true,
                    Some(c) if !c.is_empty() && !c.iter().any(|&x| self.added_to(t, x)) => {
                        return true;
                    }
                    _ => {}
                }
            }
        }
        let e = ast.first(d);
        let home = semantic_namespace(ast, d);
        if matches!(decl.kind(), DeclKind::Enum | DeclKind::Var | DeclKind::CXXRecord)
            && ast
                .lookup
                .lookup_local(home, name)
                .iter()
                .any(|x| self.carriers(x).contains(&e) && !self.added_to(t, x))
        {
            return true;
        }
        for &x in self.tags_named(home, name).iter() {
            if self.added_to(t, x) {
                continue;
            }
            for r in ast.redecls_of(x) {
                if !self.is_tag(r) {
                    continue;
                }
                match self.tag_carriers(r) {
                    None => return true,
                    Some(c) if c.contains(&d) => return true,
                    _ => {}
                }
            }
        }
        false
    }

    /// The classes and enumerations ([`View::is_tag`]) namespace `home`
    /// declares under `name` (table entries), once per query.
    fn tags_named(&self, home: DeclId, name: DeclName) -> std::rc::Rc<Vec<DeclId>> {
        if let Some(x) = self.tag_names.borrow().get(&(home, name)) {
            return std::rc::Rc::clone(x);
        }
        let v: Vec<DeclId> =
            self.ast.lookup.lookup_local(home, name).iter().filter(|&x| self.is_tag(x)).collect();
        let v = std::rc::Rc::new(v);
        self.tag_names.borrow_mut().insert((home, name), std::rc::Rc::clone(&v));
        v
    }

    fn layout_evidence(&self) -> Option<&crate::written_refs::NsLayout> {
        self.ast.written_refs.ns_layout.as_deref().filter(|t| t.ready)
    }

    /// Deduplicated `(primary_ns, effective_new_parent)` pairs for `rehome_ns`
    /// entries that actually move a namespace to a different parent (last entry
    /// for a namespace wins; no-op rehomes to the original parent are skipped).
    fn effective_rehomes(&self) -> Vec<(DeclId, NsRef)> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for &(r, _) in self.cf.rehome_ns {
            let primary = self.ns_primary(r);
            if !seen.insert(primary) {
                continue;
            }
            let orig = self.norm(NsRef::Real(semantic_namespace(self.ast, primary)));
            let dest = self.parent(NsRef::Real(primary)).unwrap_or(NsRef::Real(self.ast.tu));
            if dest != orig {
                out.push((primary, dest));
            }
        }
        out
    }

    /// PP1 requires complete source evidence before certifying an edit.
    fn check_plain_runs(&self) -> Result<(), NsViewError> {
        let rehomes = self.effective_rehomes();
        let Some(table) = self.layout_evidence() else {
            if !(self.cf.new_ns.is_empty()
                && self.cf.add.is_empty()
                && self.cf.remove.is_empty()
                && rehomes.is_empty())
            {
                tally(rule::MACRO_STATE_UNKNOWN);
                return Err(NsViewError::MacroStateUnknown);
            }
            let d = self
                .cf
                .add
                .first()
                .or_else(|| self.cf.remove.first())
                .map(|&(_, d)| self.using_of(d).unwrap_or(d))
                .or_else(|| self.cf.rehome_ns.first().map(|&(d, _)| d))
                .unwrap_or_else(|| self.real_above(NsRef::New(0)));
            tally(rule::NOT_PLAIN_TEXT);
            return Err(NsViewError::NotPlainText(d));
        };
        let ast = self.ast;
        for &(_, d) in self.cf.add.iter().chain(self.cf.remove) {
            let d = self.using_of(d).unwrap_or(d);
            if ast.decls.get(d).has(DeclFlags::IMPLICIT) {
                continue;
            }
            if ast.decl_extent(d).and_then(|e| table.plain_run(e.full)).is_none() {
                tally(rule::NOT_PLAIN_TEXT);
                return Err(NsViewError::NotPlainText(d));
            }
        }
        for &(primary, _) in &rehomes {
            for o in ast.redecls_of(primary) {
                if ast.decls.get(o).has(DeclFlags::IMPLICIT) {
                    continue;
                }
                if ast.decl_extent(o).and_then(|e| table.plain_run(e.full)).is_none() {
                    tally(rule::NOT_PLAIN_TEXT);
                    return Err(NsViewError::NotPlainText(o));
                }
            }
        }
        Ok(())
    }

    /// PP2/PP3. The floor is for the lookup tally harness until WP-4076.
    /// An edit without an exact position is checked at every eligible
    /// placement, after the floor when one is given.
    #[allow(clippy::too_many_lines, reason = "one pass over each edit's preprocessor evidence")]
    fn check_macro_state(&self, floor: Option<Loc>) -> Result<(), NsViewError> {
        let rehomes = self.effective_rehomes();
        if self.cf.new_ns.is_empty()
            && self.cf.add.is_empty()
            && self.cf.remove.is_empty()
            && rehomes.is_empty()
        {
            return Ok(());
        }
        let unknown = || {
            tally(rule::MACRO_STATE_UNKNOWN);
            NsViewError::MacroStateUnknown
        };
        let table = self.layout_evidence().ok_or_else(unknown)?;
        let history = table.macros.as_ref().ok_or_else(unknown)?;
        if table.compiler_positions_unknown {
            return Err(unknown());
        }
        let floor = floor.map_or(Some(0), |at| history.epoch_at(at)).ok_or_else(unknown)?;
        let has_hazards = !history.kept_hazards.is_empty() || !table.compiler_hazards.is_empty();
        let position_error = || {
            tally(rule::POSITION_BUILTIN);
            NsViewError::PositionBuiltin
        };
        self.check_generated_openings(floor, table, history, &rehomes)?;
        let rehome_edits = rehomes.iter().flat_map(|&(primary, dest)| {
            let orig = NsRef::Real(semantic_namespace(self.ast, primary));
            self.ast.redecls_of(primary).flat_map(move |o| [(false, orig, o), (true, dest, o)])
        });
        let member_edits = self
            .cf
            .remove
            .iter()
            .map(|&(at, d)| (false, at, d))
            .chain(self.cf.add.iter().map(|&(at, d)| (true, at, d)));
        for (adding, at, entry) in member_edits.chain(rehome_edits) {
            let d = self.using_of(entry).unwrap_or(entry);
            if self.ast.decls.get(d).has(DeclFlags::IMPLICIT) {
                continue;
            }
            let extent = self
                .ast
                .decl_extent(d)
                .and_then(|e| table.plain_run(e.full))
                .ok_or_else(unknown)?;
            if !table.check_position_builtins(extent, adding, history) {
                return Err(position_error());
            }
            let names = adding.then(|| table.macro_names(extent, history));
            if !has_hazards
                && names.as_ref().map_or(history.counter_sites.is_empty(), |names| names.is_empty())
            {
                continue;
            }
            let source = history.run_at(extent.lo).ok_or_else(unknown)?;
            let offset = source.offset_of(extent.lo);
            let end = source.offset_of(extent.hi);
            let hazards = history.hazards_after(source.file, offset);
            let compiler_hazards = table.compiler_hazards_after(source.file, offset);
            let hazard_changes = if adding {
                hazards.iter().any(|site| {
                    site.preprocessing && extent.lo < site.span.hi && site.span.lo < extent.hi
                })
            } else {
                // A physical cut can also delete an expansion that a
                // different inclusion still keeps under the view.
                history.counter_in(source.file, offset, end)
                    || hazards.iter().any(|site| {
                        site.end > offset
                            && self.keeps_position_site(site.span, table, &rehomes)
                            && !(site.start >= end && table.is_safe_kept_hazard(*site))
                            && !history.has_line_reset_between(*site, end)
                    })
                    || compiler_hazards.iter().any(|site| {
                        site.end > offset
                            && self.keeps_position_site(site.span, table, &rehomes)
                            && !history.has_line_reset_between_range(site.start, site.span.lo, end)
                    })
            };
            if hazard_changes {
                return Err(position_error());
            }
            let Some(names) = names else { continue };
            if let Some(paste) = self.exact.as_ref().and_then(|exact| exact.placement(entry)) {
                let before = history.epoch_in(source, extent.lo);
                let after = self.exact_paste_epoch(paste, table, history, &rehomes)?;
                for &name in &*names {
                    if history.state_at(name, before) != history.state_at(name, after) {
                        tally(rule::MACRO_STATE);
                        return Err(NsViewError::MacroStateDiffers(name));
                    }
                }
                continue;
            }
            let scope = self.real_above(self.norm(at));
            let destination = table
                .macro_destination(scope, || self.macro_destination_epochs(scope, table, history))
                .ok_or_else(unknown)?;
            if destination.hazards.iter().any(|&(site, latest)| {
                latest >= floor && self.keeps_position_site(site, table, &rehomes)
            }) {
                return Err(position_error());
            }
            let epoch = history.epoch_in(source, extent.lo);
            for &name in &*names {
                let wanted = history.state_at(name, epoch);
                if destination.epochs.iter().any(|&(lo, hi)| {
                    hi >= floor && !history.state_through(name, lo.max(floor), hi, wanted)
                }) {
                    tally(rule::MACRO_STATE);
                    return Err(NsViewError::MacroStateDiffers(name));
                }
            }
        }
        Ok(())
    }

    /// The known epoch of an actual paste, provided any shifted sites
    /// in that file keep their preprocessing and compiler meaning.
    fn exact_paste_epoch(
        &self,
        paste: Loc,
        table: &crate::written_refs::NsLayout,
        history: &kiln_source::macro_history::MacroHistory,
        rehomes: &[(DeclId, NsRef)],
    ) -> Result<u32, NsViewError> {
        let dest = history.run_at(paste).ok_or(NsViewError::MacroStateUnknown)?;
        let offset = dest.offset_of(paste);
        if history.hazards_after(dest.file, offset).iter().any(|site| {
            self.keeps_position_site(site.span, table, rehomes)
                && (site.start < offset || !table.is_safe_kept_hazard(*site))
                && !history.has_line_reset_between(*site, offset)
        }) || table.compiler_hazards_after(dest.file, offset).iter().any(|site| {
            self.keeps_position_site(site.span, table, rehomes)
                && !history.has_line_reset_between_range(site.start, site.span.lo, offset)
        }) {
            tally(rule::POSITION_BUILTIN);
            return Err(NsViewError::PositionBuiltin);
        }
        Ok(history.epoch_in(dest, paste))
    }

    fn check_generated_openings(
        &self,
        floor: u32,
        table: &crate::written_refs::NsLayout,
        history: &kiln_source::macro_history::MacroHistory,
        rehomes: &[(DeclId, NsRef)],
    ) -> Result<(), NsViewError> {
        use kiln_source::macro_history::MacroState;
        for (index, n) in self.cf.new_ns.iter().enumerate() {
            let names = [
                Some(n.name),
                history.namespace_macro,
                if n.inline { history.inline_macro } else { None },
            ];
            let names = names.into_iter().flatten().filter(|s| history.events.contains_key(s));
            let mut names = names.peekable();
            if names.peek().is_none()
                && history.kept_hazards.is_empty()
                && table.compiler_hazards.is_empty()
            {
                continue;
            }
            if let Some(paste) = self.new_ns_position(NsRef::New(index as u32)) {
                let epoch = self.exact_paste_epoch(paste, table, history, rehomes)?;
                for name in names {
                    if history.state_at(name, epoch) != MacroState::Undefined {
                        tally(rule::MACRO_STATE);
                        return Err(NsViewError::MacroStateDiffers(name));
                    }
                }
                continue;
            }
            let scope = self.real_above(self.norm(n.parent));
            let Some(destination) = table
                .macro_destination(scope, || self.macro_destination_epochs(scope, table, history))
            else {
                tally(rule::MACRO_STATE_UNKNOWN);
                return Err(NsViewError::MacroStateUnknown);
            };
            if destination.hazards.iter().any(|&(site, latest)| {
                latest >= floor && self.keeps_position_site(site, table, rehomes)
            }) {
                tally(rule::POSITION_BUILTIN);
                return Err(NsViewError::PositionBuiltin);
            }
            for name in names {
                if destination.epochs.iter().any(|&(lo, hi)| {
                    hi >= floor
                        && !history.state_through(name, lo.max(floor), hi, MacroState::Undefined)
                }) {
                    tally(rule::MACRO_STATE);
                    return Err(NsViewError::MacroStateDiffers(name));
                }
            }
        }
        Ok(())
    }

    fn keeps_position_site(
        &self,
        span: Span,
        table: &crate::written_refs::NsLayout,
        rehomes: &[(DeclId, NsRef)],
    ) -> bool {
        let outside = |d: DeclId| {
            self.ast
                .decl_extent(d)
                .and_then(|e| table.plain_run(e.full))
                .is_none_or(|extent| span.lo < extent.lo || extent.hi < span.hi)
        };
        self.cf.remove.iter().all(|&(_, d)| outside(self.using_of(d).unwrap_or(d)))
            && rehomes.iter().all(|&(primary, _)| {
                self.ast
                    .redecls_of(primary)
                    .all(|o| self.ast.decls.get(o).has(DeclFlags::IMPLICIT) || outside(o))
            })
    }

    /// Inclusive ranges of active translation epochs at member boundaries.
    /// Macro events from suspended files cannot introduce a paste state in
    /// this opening until control returns to it.
    fn macro_destination_epochs(
        &self,
        scope: DeclId,
        table: &crate::written_refs::NsLayout,
        history: &kiln_source::macro_history::MacroHistory,
    ) -> Option<crate::written_refs::MacroDestination> {
        let ast = self.ast;
        let mut out = crate::written_refs::MacroDestination::default();
        let mut sensitive_gaps = Vec::new();
        if scope == ast.tu {
            let blocks = self.macro_member_spans(scope, table);
            for run in history.runs.iter().filter(|r| r.main_unit) {
                let mut include = run.included_from;
                while include.is_valid() && !Self::inside_macro_member(include, &blocks) {
                    include = history.run_at(include)?.included_from;
                }
                if !include.is_valid() {
                    Self::macro_gap_epochs(
                        run.span,
                        &blocks,
                        table,
                        history,
                        &mut out.epochs,
                        &mut sensitive_gaps,
                    );
                }
            }
        } else {
            for opening in ast.redecls_of(scope) {
                let body = ast.decl_extent(opening)?.body;
                if !body.is_valid() || !body.lo.is_file() || !body.hi.is_file() {
                    return None;
                }
                let body = table.file_range(body)?;
                let end = Loc::from_raw(body.hi.to_raw().checked_sub(1)?);
                let span = Span::new(body.lo.with_offset(1), end);
                let blocks = self.macro_member_spans(opening, table);
                Self::macro_gap_epochs(
                    span,
                    &blocks,
                    table,
                    history,
                    &mut out.epochs,
                    &mut sensitive_gaps,
                );
            }
        }
        out.epochs.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::new();
        for (lo, hi) in out.epochs {
            match merged.last_mut() {
                Some((_, end)) if lo <= end.saturating_add(1) => *end = (*end).max(hi),
                _ => merged.push((lo, hi)),
            }
        }
        out.epochs = merged;
        sensitive_gaps.sort_unstable_by_key(|&(_, base, span)| (base, span.lo, span.hi));
        for gaps in sensitive_gaps.chunk_by(|a, b| a.1 == b.1) {
            let (file, base, first) = gaps[0];
            let start = first.lo.to_raw() - base.to_raw();
            for site in history.hazards_after(file, start) {
                // Compare positions in this inclusion to find the latest
                // paste. The hazardous occurrence may be in another one.
                let here = base.with_offset(site.end);
                let end = gaps.partition_point(|(_, _, span)| span.lo < here);
                let latest = gaps[end - 1].2.hi.min(here);
                let latest_off = latest.to_raw() - base.to_raw();
                if (latest_off <= site.start && table.is_safe_kept_hazard(*site))
                    || history.has_line_reset_between(*site, latest_off)
                {
                    continue;
                }
                out.hazards.push((site.span, history.epoch_at(latest)?));
            }
            for site in table.compiler_hazards_after(file, start) {
                let here = base.with_offset(site.end);
                let end = gaps.partition_point(|(_, _, span)| span.lo < here);
                let latest = gaps[end - 1].2.hi.min(here);
                let latest_off = latest.to_raw() - base.to_raw();
                if history.has_line_reset_between_range(site.start, site.span.lo, latest_off) {
                    continue;
                }
                out.hazards.push((site.span, history.epoch_at(latest)?));
            }
        }
        out.hazards
            .sort_unstable_by_key(|&(site, epoch)| (site.lo, site.hi, std::cmp::Reverse(epoch)));
        out.hazards.dedup_by_key(|entry| entry.0);
        (!out.epochs.is_empty()).then_some(out)
    }

    fn inside_macro_member(at: Loc, blocks: &[Span]) -> bool {
        let i = blocks.partition_point(|b| b.lo <= at);
        i != 0 && at < blocks[i - 1].hi
    }

    fn macro_member_spans(
        &self,
        scope: DeclId,
        table: &crate::written_refs::NsLayout,
    ) -> Vec<Span> {
        let mut spans: Vec<_> = self
            .ast
            .members(scope)
            .filter_map(|member| table.file_range(self.ast.decl_extent(member)?.full))
            .collect();
        spans.sort_unstable_by_key(|s| (s.lo, s.hi));
        let mut merged: Vec<Span> = Vec::new();
        for span in spans {
            match merged.last_mut() {
                Some(prev) if span.lo < prev.hi => prev.hi = prev.hi.max(span.hi),
                _ => merged.push(span),
            }
        }
        merged
    }

    fn macro_gap_epochs(
        span: Span,
        blocks: &[Span],
        table: &crate::written_refs::NsLayout,
        history: &kiln_source::macro_history::MacroHistory,
        epochs: &mut Vec<(u32, u32)>,
        sensitive_gaps: &mut Vec<(FileId, Loc, Span)>,
    ) {
        let mut gap = |lo, hi| {
            let i = history.runs.partition_point(|r| r.span.hi < lo);
            for run in history.runs[i..].iter().take_while(|r| r.span.lo <= hi) {
                let lo = lo.max(run.span.lo);
                let hi = hi.min(run.span.hi);
                epochs.push((history.epoch_in(run, lo), history.epoch_in(run, hi)));
                let off = run.offset_of(lo);
                if !history.hazards_after(run.file, off).is_empty()
                    || !table.compiler_hazards_after(run.file, off).is_empty()
                {
                    sensitive_gaps.push((run.file, run.base, Span::new(lo, hi)));
                }
            }
        };
        let mut lo = span.lo;
        let start = blocks.partition_point(|b| b.hi <= span.lo);
        for block in blocks[start..].iter().take_while(|b| b.lo < span.hi) {
            if lo <= block.lo {
                gap(lo, block.lo);
            }
            lo = lo.max(block.hi);
        }
        if lo <= span.hi {
            gap(lo, span.hi);
        }
    }

    fn elaborated_in<'e>(
        &self,
        d: DeclId,
        table: &'e crate::written_refs::NsLayout,
    ) -> Option<(usize, &'e [ElaboratedUse])> {
        let full = table.plain_run(self.ast.decl_extent(d)?.full)?;
        let lo = table.uses.partition_point(|u| u.site < full.lo);
        let hi = table.uses.partition_point(|u| u.site < full.hi);
        Some((lo, &table.uses[lo..hi]))
    }

    fn type_entry(&self, entry: NsRef) -> bool {
        let NsRef::Real(d) = entry else { return false };
        matches!(
            self.ast.decls.get(self.ast.strip_shadow(d)).kind(),
            DeclKind::CXXRecord
                | DeclKind::Enum
                | DeclKind::Typedef
                | DeclKind::TypeAlias
                | DeclKind::ClassTemplate
                | DeclKind::TypeAliasTemplate
        )
    }

    fn tag_edits(&self, table: &crate::written_refs::NsLayout) -> &TagEdits {
        self.tag_edits.get_or_init(|| {
            let ast = self.ast;
            let mut edits = TagEdits {
                changes_routes: !self.cf.new_ns.is_empty(),
                changes_graph: !self.cf.rehome_ns.is_empty() || !self.cf.rename_ns.is_empty(),
                ..TagEdits::default()
            };
            for (adding, &(at, d)) in self
                .cf
                .add
                .iter()
                .map(|a| (true, a))
                .chain(self.cf.remove.iter().map(|r| (false, r)))
            {
                let at = self.norm(at);
                let text = self.using_of(d).unwrap_or(d);
                match ast.decls.get(d).kind() {
                    DeclKind::UsingDirective => edits.changes_graph = true,
                    DeclKind::NamespaceAlias => edits.changes_routes = true,
                    _ => {}
                }
                for r in std::iter::once(d).chain(ast.using_shadows(text)) {
                    if self.type_entry(NsRef::Real(r)) {
                        edits.changes_types = true;
                        let name = ast.decls.get(r).name();
                        edits.changed.insert(name);
                        if adding {
                            edits.added_types.entry(name).or_default().insert(at);
                        }
                    }
                }
                let Some((start, rows)) = self.elaborated_in(text, table) else { continue };
                for (offset, row) in rows.iter().enumerate() {
                    let i = start + offset;
                    edits.changed.insert(row.name);
                    if adding {
                        edits.moved.entry(row.name).or_default().push((i, at, d));
                    } else {
                        edits.removed.insert(i);
                    }
                }
            }
            edits
        })
    }

    /// The tag-set invariant (L-tag and L-kept). Each name is proved once
    /// in a view, independently of the namespace the caller is reading.
    fn tag_name_stable(&self, name: DeclName) -> Result<(), DeclId> {
        if self.cf.is_empty() {
            return Ok(());
        }
        if let Some(&why) = self.tag_stability.borrow().get(&name) {
            return why.map_or(Ok(()), Err);
        }
        // An in-place rename needs the opening's name location, not the
        // cut/paste table.
        let Some(table) = self.layout_evidence() else { return Ok(()) };
        let Some(rows) = table.by_name.get(&name) else { return Ok(()) };
        if !self.tag_busy.borrow_mut().insert(name) {
            return Err(self.ast.tu);
        }
        let edits = self.tag_edits(table);
        let bad = edits
            .moved
            .get(&name)
            .and_then(|moved| {
                moved.iter().find_map(|&(i, at, d)| {
                    (!self.moved_elaborated_use(table.uses[i], at, false)).then_some(d)
                })
            })
            .or_else(|| {
                let scope_changed =
                    edits.changes_routes || edits.changes_graph || edits.changes_types;
                if !scope_changed && !edits.changed.contains(&name) {
                    return None;
                }
                rows.iter().find_map(|&i| {
                    let i = i as usize;
                    if edits.removed.contains(&i) {
                        return None;
                    }
                    let use_ = table.uses[i];
                    if use_.before < self.edit_front() {
                        return None;
                    }
                    // A changed base name can move a kept tag into or
                    // out of the lookup even though this name was never
                    // directly edited.
                    let base_changed = scope_changed && !self.no_enclosing_bases(use_.context);
                    (base_changed || !self.kept_elaborated_use(use_, edits))
                        .then_some(Self::elaborated_decl(use_))
                })
            });
        self.tag_busy.borrow_mut().remove(&name);
        self.tag_stability.borrow_mut().insert(name, bad);
        bad.map_or(Ok(()), Err)
    }

    fn elaborated_decl(use_: ElaboratedUse) -> DeclId {
        match use_.outcome {
            ElaboratedOutcome::Found { found, .. } => found,
            ElaboratedOutcome::Declared(d) => d,
        }
    }

    /// A declaration and all text that contains it survive the edit.
    fn tag_decl_survives(&self, r: DeclId) -> bool {
        let ast = self.ast;
        let d = ast.decls.get(r);
        let anchor = self.anchor(r);
        d.misc().friend() == FriendKind::None
            && !d.misc().local_extern()
            && !self.in_remove(r)
            && !self.in_remove(anchor)
            && (self.cf.rehome_ns.is_empty() || self.rehomed_around(r).is_empty())
            && (!self.is_tag(r)
                || self.tag_carriers(r).is_some_and(|cs| !cs.iter().any(|&c| self.in_remove(c))))
    }

    /// The F witness is a surviving declaration visible through the new
    /// scope's lexical chain or an unre-homed inline namespace on it.
    fn frozen_tag_from(&self, entity: DeclId, place: NsRef) -> bool {
        let ast = self.ast;
        let NsRef::Real(ns) = place else { return false };
        if !self.cf.rehome_ns.is_empty() && !self.rehomed_around(ns).is_empty() {
            return false;
        }
        ast.redecls_of(entity).any(|r| {
            r < ast.first(ns)
                && ast.semantic_parent(r).is_some_and(|p| {
                    matches!(
                        ast.decls.get(p).kind(),
                        DeclKind::Namespace | DeclKind::TranslationUnit
                    ) || ast.is_transparent(p)
                })
                && self.tag_decl_survives(r)
                && self.tag_directly_on_chain(place, semantic_namespace(ast, r))
        })
    }

    fn tag_directly_on_chain(&self, place: NsRef, ns: DeclId) -> bool {
        let mut chain = Some(place);
        for _ in 0..CHAIN_BOUND {
            let Some(s) = chain else { return false };
            if self.holds(NsRef::Real(ns), s).is_some() {
                return true;
            }
            chain = self.parent(s);
        }
        false
    }

    fn no_enclosing_bases(&self, mut ctx: DeclId) -> bool {
        let ast = self.ast;
        for _ in 0..CHAIN_BOUND {
            let k = ast.decls.get(ctx).kind();
            if matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit) {
                return true;
            }
            if ast.decls.record(ctx).is_some()
                && ast.decls.bases(ast.definition(ctx).unwrap_or(ctx), &ast.lists).next().is_some()
            {
                return false;
            }
            let Some(parent) = ast.decls.get(ctx).ctx() else { return false };
            ctx = parent;
        }
        false
    }

    /// L-tag's two arms. E1 also needs the upper bound if F applies.
    fn moved_elaborated_use(&self, use_: ElaboratedUse, at: NsRef, same_entity: bool) -> bool {
        let ast = self.ast;
        let entity = ast.first(ast.strip_shadow(Self::elaborated_decl(use_)));
        let co_pasted = self.is_tag(entity)
            && ast
                .redecls_of(entity)
                .all(|r| self.in_remove(r) && self.add_namespaces_of(r) == [at]);
        let introduces = matches!(use_.outcome, ElaboratedOutcome::Declared(_));
        if !(introduces && co_pasted) && self.frozen_tag_from(entity, at) {
            return !same_entity || self.sole_tag_on_chain(entity, at);
        }
        co_pasted && self.no_enclosing_bases(use_.context) && self.sole_tag_on_chain(entity, at)
    }

    /// L-kept. A surviving declaration and route keep lookup nonempty.
    /// A declaration can disappear from the tag set if a paste can put a
    /// type where its elaborated lookup would find it.
    fn kept_elaborated_use(&self, use_: ElaboratedUse, edits: &TagEdits) -> bool {
        match use_.outcome {
            ElaboratedOutcome::Found { found, route } => {
                let ast = self.ast;
                let entity = ast.strip_shadow(found);
                if let Some(using) = ast.shadow_using(found)
                    && (self.removed(found) || self.is_moved(using) || self.written_unsafe(using))
                {
                    return false;
                }
                let routed = match route {
                    RefUdirPath::Absent => true,
                    RefUdirPath::Complete(path) => {
                        ast.written_refs.udir_path(&path).iter().all(|&d| {
                            !self.removed(d) && !self.is_moved(d) && !self.written_unsafe(d)
                        })
                    }
                    RefUdirPath::FailClosed => false,
                };
                // `before` is the last allocated DeclId's index.
                routed
                    && self.rehomed_around(use_.context).is_empty()
                    && ast
                        .redecls_of(entity)
                        .any(|r| r.index() <= use_.before && self.tag_decl_survives(r))
            }
            ElaboratedOutcome::Declared(d) => {
                if self.tag_apart(d) || edits.changes_graph {
                    return false;
                }
                let added = edits.added_types.get(&use_.name);
                if added.is_none() && !edits.changes_routes && !edits.changes_types {
                    return true;
                }
                // A qualified friend declarator looks up the name in the
                // qualifier's namespace (`use_.context`) while declaring the
                // tag in the enclosing lexical namespace (`use_.namespace`,
                // WP-3868). Refuse when an edit can affect lookup in the
                // qualifier scope. Non-friend out-of-line declarators record
                // the same enclosing namespace on both (WP-4055).
                if self.ast.enclosing_namespace_by_ctx(use_.context) != use_.namespace {
                    return false;
                }
                // Even with no new edges or tag additions, an enclosing
                // directive can now read a different namespace alias.
                self.visible_from(NsRef::Real(use_.namespace))
                    .is_some_and(|visible| added.is_none_or(|added| added.is_disjoint(&visible)))
            }
        }
    }

    /// True when unqualified lookup from namespace `t` searches namespace
    /// `n` in the view ([`View::visible_from`]); when that is not known,
    /// when `n` is `t` or encloses it.
    fn sees_from(&self, n: NsRef, t: NsRef) -> bool {
        match self.visible_from(t) {
            Some(v) => v.contains(&n),
            None => self.encloses_in_view(n, t),
        }
    }

    /// The namespaces unqualified lookup from namespace `t` searches in
    /// the view, wherever the view places a declaration: `t` and the
    /// namespaces enclosing it, each with its inline namespaces and the
    /// namespaces its using-directives nominate, transitively
    /// ([namespace.udir]/2). `None` when reading a using-directive meets a
    /// refusal, or while the same question is being answered. Cached per
    /// query; O(namespaces reached) the first time.
    fn visible_from(&self, t: NsRef) -> Option<std::rc::Rc<HashSet<NsRef>>> {
        if let Some(x) = self.visible.borrow().get(&t) {
            return x.clone();
        }
        if !self.visible_busy.borrow_mut().insert(t) {
            return None;
        }
        let v = self.namespaces_searched(t).map(std::rc::Rc::new);
        self.visible_busy.borrow_mut().remove(&t);
        self.visible.borrow_mut().insert(t, v.clone());
        v
    }

    /// [`View::visible_from`] uncached; the outer query's refusal state is
    /// kept apart.
    fn namespaces_searched(&self, t: NsRef) -> Option<HashSet<NsRef>> {
        let saved_fail = self.fail.take();
        let saved_unplaced = self.unplaced.replace(false);
        let saved_max = self.seen_max.get();
        let mut seen: HashSet<NsRef> = HashSet::new();
        let mut queue = Vec::new();
        let mut chain = Some(t);
        let mut ended = false;
        for _ in 0..CHAIN_BOUND {
            step(1);
            let Some(x) = chain else {
                ended = true;
                break;
            };
            if seen.insert(x) {
                queue.push(x);
            }
            chain = self.parent(x);
        }
        while let Some(x) = queue.pop() {
            step(1);
            for y in self.inline_set(x) {
                if seen.insert(y) {
                    queue.push(y);
                }
            }
            self.edges(x, None, &mut |y, _| {
                if seen.insert(y) {
                    queue.push(y);
                }
            });
        }
        self.unplaced.set(saved_unplaced);
        self.seen_max.set(saved_max);
        let failed = self.fail.replace(saved_fail).is_some();
        (ended && !failed).then_some(seen)
    }

    /// True when expansion location `pos`, in declaration `enc`, is proved
    /// strictly inside `enc`'s default argument (`enc` a parameter with one),
    /// which plays no part in the parameter-type-list ([dcl.fct]/5).
    fn in_default_arg(&self, loc_src: LocSource<'_>, enc: DeclId, pos: Loc) -> bool {
        in_strict_default_arg(self.ast, loc_src, enc, pos)
    }

    /// True when namespace `n` is `t` or encloses it in the view.
    fn encloses_in_view(&self, n: NsRef, t: NsRef) -> bool {
        let mut cur = Some(t);
        for _ in 0..CHAIN_BOUND {
            match cur {
                Some(c) if c == n => return true,
                Some(c) => cur = self.parent(c),
                None => return false,
            }
        }
        false
    }

    /// True when expansion location `at`, inside declaration `enc`, is proved
    /// strictly inside the body of a function that is `enc` or encloses it.
    fn in_function_body(&self, loc_src: LocSource<'_>, enc: DeclId, at: Loc) -> bool {
        in_strict_enclosing_body(self.ast, loc_src, enc, at)
    }

    /// Source of expansion mapping and TU-order comparison for this view:
    /// prefers the live `SourceManager` when exact positions are attached,
    /// falling back to `NsLayout`'s `TuLocOrder` snapshot.
    fn loc_source(&self) -> Option<LocSource<'_>> {
        if let Some(exact) = self.exact.as_ref() {
            return Some(LocSource::Sm(exact.sm));
        }
        self.layout_evidence().map(|table| LocSource::Order(&table.loc_order))
    }

    /// Runs `f` against a current [`WrittenRefCoverage`] index for this view.
    fn with_coverage<T>(
        &self,
        loc_src: LocSource<'_>,
        f: impl FnOnce(&WrittenRefCoverage) -> T,
    ) -> T {
        let refs_len = self.ast.written_refs.len();
        if let Some(table) = self.layout_evidence() {
            let shared =
                table.coverage.get_or_init(|| WrittenRefCoverage::build(self.ast, loc_src));
            if shared.len() == refs_len {
                return f(shared);
            }
        }
        let mut own = self.coverage.borrow_mut();
        let stale = own.as_ref().is_none_or(|c| c.len() != refs_len);
        if stale {
            *own = Some(WrittenRefCoverage::build(self.ast, loc_src));
        }
        f(own.as_ref().expect("populated above"))
    }

    /// The names the view adds or removes anywhere ([`View::stable`]):
    /// each added or removed declaration's own name and the names it
    /// carries ([`View::carried_names`]: enumerators, classes its
    /// elaborated-type-specifiers declare; a using-declaration's shadows').
    /// `None`, every name, when the view creates or re-homes a namespace,
    /// adds or removes a using-directive or namespace alias, or moves a
    /// declaration whose carried names are not known (an unnamed variable
    /// or class, no extent or written-reference table). Built once per
    /// query.
    fn delta_names(&self) -> Option<&HashSet<DeclName>> {
        let ast = self.ast;
        self.delta
            .get_or_init(|| {
                if self.layout {
                    return None;
                }
                let mut out = HashSet::new();
                let adds = self.cf.add.iter().map(|&(at, d)| (Carry::AddedTo(self.norm(at)), d));
                let removes = self.cf.remove.iter().map(|&(_, d)| (Carry::Removed, d));
                // Each using-declaration's names once (an add or removal
                // lists each shadow).
                let mut usings_seen: HashSet<DeclId> = HashSet::new();
                for (carry, d) in adds.chain(removes) {
                    step(1);
                    if matches!(
                        ast.decls.get(d).kind(),
                        DeclKind::UsingDirective | DeclKind::NamespaceAlias
                    ) {
                        return None;
                    }
                    let mut names = Vec::new();
                    match self.using_of(d) {
                        Some(u) if !usings_seen.insert(u) => {}
                        Some(u) => {
                            names.push(ast.decls.get(u).name());
                            names.extend(ast.using_shadows(u).map(|sh| ast.decls.get(sh).name()));
                        }
                        None => {
                            if !self.carried_names(d, &mut names, carry) {
                                return None;
                            }
                        }
                    }
                    step(names.len());
                    // A deduction guide changes what its template's name
                    // deduces ([over.match.class.deduct]).
                    for &n in &names {
                        if let crate::names::DeclNameView::DeductionGuide(t) = ast.names.view(n) {
                            out.insert(ast.decls.get(t).name());
                        }
                    }
                    out.extend(names);
                }
                Some(out)
            })
            .as_ref()
    }

    /// The edit front ([`View::stable`]): the first declaration (by
    /// declaration order) the view removes, or the first opening of a
    /// namespace it adds to; every declaration before it reads the same
    /// in any program the view stands for. `0` when the view creates or
    /// re-homes a namespace. Built once per query.
    pub(crate) fn edit_front(&self) -> u32 {
        let ast = self.ast;
        *self.front.get_or_init(|| {
            if self.layout {
                return 0;
            }
            let mut front = u32::MAX;
            for &(_, r) in self.cf.remove {
                step(1);
                front = front.min(r.index());
            }
            let mut dests: HashSet<NsRef> = HashSet::new();
            for &(at, _) in self.cf.add {
                step(1);
                let at = self.norm(at);
                if !dests.insert(at) {
                    continue;
                }
                match at {
                    NsRef::Real(ns) => {
                        for o in ast.redecls_of(ns) {
                            step(1);
                            front = front.min(o.index());
                        }
                    }
                    NsRef::New(_) => return 0,
                }
            }
            front
        })
    }

    /// True when kept declaration `d` precedes the view's edit front (by
    /// declaration order, or by exact cut/paste positions when available).
    pub(super) fn before_edit_front(&self, d: DeclId) -> bool {
        d.index() < self.edit_front() || self.before_exact_front(d)
    }

    /// The declaration `x` is written in that is a namespace member: `x`,
    /// or the outermost class (or function) around it.
    pub(crate) fn anchor(&self, x: DeclId) -> DeclId {
        let ast = self.ast;
        let mut a = x;
        for _ in 0..CHAIN_BOUND {
            step(1);
            match ast.decls.lexical_ctx(a) {
                Some(c)
                    if !matches!(
                        ast.decls.get(c).kind(),
                        DeclKind::Namespace
                            | DeclKind::TranslationUnit
                            | DeclKind::LinkageSpec
                            | DeclKind::Export
                    ) =>
                {
                    a = c;
                }
                _ => break,
            }
        }
        a
    }

    /// True when the view moves declaration `x` (or the namespace member
    /// it is written in).
    pub(crate) fn is_moved(&self, x: DeclId) -> bool {
        !self.add_namespaces_of(self.anchor(x)).is_empty()
    }

    /// The namespace declaration `x` (a shadow: its target) stands in in
    /// the view: the one the view moves it (or the namespace member it is
    /// written in) to, else its own. `None` when it is absent from the
    /// view or stands in more than one namespace (added without being
    /// removed, or added twice).
    pub(crate) fn place_of(&self, x: DeclId) -> Option<NsRef> {
        let ast = self.ast;
        let anchor = self.anchor(ast.strip_shadow(x));
        match self.add_namespaces_of(anchor) {
            [] if self.in_remove(anchor) => None,
            [] => Some(self.norm(NsRef::Real(self.member_home(anchor)))),
            &[t] if self.in_remove(anchor) => Some(t),
            _ => None,
        }
    }

    /// True when function `x` is compared by its parameter-type-list in
    /// the conflict test: it is [`View::stable`] where it stands in the
    /// view, with explicit [`Friends`] mode.
    pub(crate) fn stable_function_with(&self, x: DeclId, friends: Friends) -> bool {
        let x = self.ast.strip_shadow(x);
        self.place_of(x).is_some_and(|p| self.stable_function_at(x, p, friends))
    }

    /// True when function `x`, standing in namespace `place` in the view, is
    /// [`View::stable`] for parameter-type-list comparison, with explicit
    /// [`Friends`] mode. Works for add-only counterfactual declarations whose
    /// `place_of` is `None` because the donor also remains in its original
    /// namespace (WP-4726).
    pub(crate) fn stable_function_at(&self, x: DeclId, place: NsRef, friends: Friends) -> bool {
        let x = self.ast.strip_shadow(x);
        let opts = StableOpts {
            friends,
            include_return: false,
            must_find: false,
            skip_span: None,
            force_recheck: false,
        };
        self.stable_result(x, place, opts).is_ok()
    }

    /// True when declaration `d` (a function or typedef), standing in
    /// namespace `place` in the view, has the same meaning (for a
    /// function, the same parameter-type-list) in every program the view
    /// stands for (each added declaration's text pasted anywhere in an
    /// opening of its namespace, each removed one deleted). Default deny,
    /// by a closed table (spec/ast.md §4.3.1, tables A–C):
    /// - R0: not moved and before the edit front ([`View::edit_front`]):
    ///   nothing before the first edit reads differently.
    /// - Otherwise its written types pass [`View::written_scan`] (table
    ///   B), the classes around it pass rule K
    ///   ([`View::classes_around_k`]), no elaborated-type-specifier of it
    ///   declares a class (E2), and each written reference in it (outside
    ///   a function body or default argument) passes
    ///   [`View::row_rule`] (table A): matched by role and lookup kind,
    ///   then bound, then by the found entity's kind, telling a type's
    ///   identity (ID) from what lookup into a class finds (CONTENT).
    ///
    /// No written-reference table or extent, a nesting deeper than
    /// [`STABLE_DEPTH`], or a question met while answering it: not stable.
    /// Cached per query; each answer is counted in [`view_tally`].
    pub(super) fn stable(&self, d: DeclId, place: NsRef) -> bool {
        self.stable_result(d, place, StableOpts::LOOKUP).is_ok()
    }

    /// [`View::stable`] returning the exact refusing rule name on failure,
    /// parameterized by [`StableOpts`].
    pub(crate) fn stable_result(
        &self,
        d: DeclId,
        place: NsRef,
        opts: StableOpts,
    ) -> Result<(), &'static str> {
        let key = (d, place, opts);
        if let Some(&r) = self.stable_memo.borrow().get(&key) {
            return r;
        }
        if self.stable_depth.get() >= STABLE_DEPTH || !self.stable_busy.borrow_mut().insert(key) {
            tally(rule::DEPTH);
            return Err(rule::DEPTH);
        }
        self.stable_depth.set(self.stable_depth.get() + 1);
        let r = self.stable_uncached(d, place, opts);
        self.stable_depth.set(self.stable_depth.get() - 1);
        self.stable_busy.borrow_mut().remove(&key);
        if let Err(why) = r {
            tally(why);
        }
        self.stable_memo.borrow_mut().insert(key, r);
        r
    }

    /// Rule K′ (table C, WP-4001 stage 1b): each class around `d`, out to its
    /// namespace (through `extern` and `export` blocks only), is not templated,
    /// not (in) a specialization, and completely defined. With no
    /// base-specifiers nothing changes. When any enclosing class has
    /// base-specifiers, every base-specifier in its closed hierarchy `H` must
    /// be a plain class or class-template-id with namespace qualifiers only
    /// passing table A's *Bind* (`-C:K-base-name`), `H` must be closed within
    /// 64 levels and 256 nodes with no open bases or dependent/enum `using`
    /// (`-C:K-base-open`), no checked name may bind to a `using`-declaration
    /// or `using`-shadow member of an enclosing class (`-C:K-using`), and no
    /// node in `H` may declare or be named by any checked name
    /// (`-C:K-base-found`). When all four hold, tallies `+C:K-bases`.
    pub(crate) fn classes_around_k(
        &self,
        d: DeclId,
        checked_names: &[DeclName],
        friends: Friends,
    ) -> Result<(), &'static str> {
        let (classes, any_bases) = self.enclosing_classes_k(d)?;
        if !any_bases {
            return Ok(());
        }
        self.check_classes_k_bases(&classes, checked_names, friends)
    }

    /// Walks the lexical contexts enclosing `d` up to its namespace (through
    /// `extern` and `export` blocks only), returning `(class_defs, any_bases)`
    /// or `Err(rule::K)` if any enclosing context is templated, a
    /// specialization, incomplete, or not a class/namespace.
    fn enclosing_classes_k(&self, d: DeclId) -> Result<(Vec<DeclId>, bool), &'static str> {
        let ast = self.ast;
        let mut classes = Vec::new();
        let mut any_bases = false;
        let mut cur = ast.decls.lexical_ctx(d);
        for _ in 0..CHAIN_BOUND {
            step(1);
            let Some(ctx) = cur else { return Ok((classes, any_bases)) };
            match ast.decls.get(ctx).kind() {
                DeclKind::Namespace | DeclKind::TranslationUnit => {
                    return Ok((classes, any_bases));
                }
                DeclKind::LinkageSpec | DeclKind::Export => {}
                DeclKind::CXXRecord => {
                    if self.in_specialization(ctx) {
                        return Err(rule::K);
                    }
                    let Some(def) = self.complete_record_def(ctx) else {
                        return Err(rule::K);
                    };
                    if ast.decls.bases(def, &ast.lists).next().is_some() {
                        any_bases = true;
                    }
                    classes.push(def);
                }
                _ => return Err(rule::K),
            }
            cur = ast.decls.lexical_ctx(ctx);
        }
        Err(rule::K)
    }

    /// Checks rule K′'s four base-hierarchy conditions on `classes` (at least
    /// one of which has base-specifiers) for every name in `checked_names`.
    fn check_classes_k_bases(
        &self,
        classes: &[DeclId],
        checked_names: &[DeclName],
        friends: Friends,
    ) -> Result<(), &'static str> {
        let ast = self.ast;
        let mut hierarchies: Vec<(DeclId, std::rc::Rc<BaseHierarchy>)> = Vec::new();
        for &def in classes {
            if ast.decls.bases(def, &ast.lists).next().is_some() {
                let h = self.base_hierarchy(def, friends)?;
                hierarchies.push((def, h));
            }
        }
        // Check `-C:K-using` before `-C:K-base-found`: a class-scope
        // `using Base::x;` always names a member `x` of `Base`, so checking
        // enclosing `using` members first reports `-C:K-using` accurately.
        for &name in checked_names {
            for &def in classes {
                if self.class_has_using_for(def, name) {
                    return Err(rule::K_USING);
                }
            }
            for &(def, ref h) in &hierarchies {
                if self.name_in_hierarchy(def, h, name, friends) {
                    return Err(rule::K_BASE_FOUND);
                }
            }
        }
        tally(arm::K_BASES);
        Ok(())
    }

    /// The complete `CXXRecord` definition of `cls`, or `None` if incomplete
    /// or forward-declared only.
    fn complete_record_def(&self, cls: DeclId) -> Option<DeclId> {
        let def = self.ast.definition(cls)?;
        let node = self.ast.decls.get(def);
        if !node.misc().is_definition() {
            return None;
        }
        let rec = self.ast.decls.record(def)?;
        rec.defn.contains(crate::decl::DefinitionBits::COMPLETE).then_some(def)
    }

    /// The complete pattern definition of `ClassTemplate` `tmpl`, or `None`
    /// if the primary pattern has no complete definition in the unit.
    fn class_template_pattern_def(&self, tmpl: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        for r in ast.redecls_of(tmpl) {
            step(1);
            if let Some(pat) = ast.template_info(r).and_then(|i| i.pattern)
                && let Some(def) = self.complete_record_def(pat)
            {
                return Some(def);
            }
        }
        None
    }

    /// Explicit specializations (`SpecKind::ExplicitSpecialization`) of class
    /// template `tmpl` (first decl), filtered once from `templates.specs_of`
    /// so CRTP templates with N implicit instantiations stay O(N) total.
    fn explicit_specs_of(&self, tmpl: DeclId) -> std::rc::Rc<Vec<DeclId>> {
        if let Some(cached) = self.explicit_specs.borrow().get(&tmpl) {
            return std::rc::Rc::clone(cached);
        }
        let mut out = Vec::new();
        for &s in self.ast.templates.specs_of(tmpl) {
            step(1);
            if self
                .ast
                .spec_info(s)
                .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization)
            {
                out.push(s);
            }
        }
        let rc = std::rc::Rc::new(out);
        self.explicit_specs.borrow_mut().insert(tmpl, std::rc::Rc::clone(&rc));
        rc
    }

    /// True when class/pattern definition `def` directly contains an open
    /// `using`-declaration (`UnresolvedUsingValue`, `UnresolvedUsingTypename`,
    /// or `UsingEnum`) that `lookup_local` may not key. Memoized per `def`.
    fn node_has_open_using(&self, def: DeclId) -> bool {
        if let Some(&cached) = self.node_open_using.borrow().get(&def) {
            return cached;
        }
        let open = self.ast.members(def).any(|m| {
            step(1);
            matches!(
                self.ast.decls.get(m).kind(),
                DeclKind::UnresolvedUsingValue
                    | DeclKind::UnresolvedUsingTypename
                    | DeclKind::UsingEnum
            )
        });
        self.node_open_using.borrow_mut().insert(def, open);
        open
    }

    /// True when class definition `def` has a `using`-declaration or
    /// `using`-shadow member matching `name` (or carries an open `using enum` /
    /// unresolved `using`).
    fn class_has_using_for(&self, def: DeclId, name: DeclName) -> bool {
        step(1);
        if self.ast.lookup.lookup_local(def, name).iter().any(|m| {
            matches!(
                self.ast.decls.get(m).kind(),
                DeclKind::UsingShadow
                    | DeclKind::ConstructorUsingShadow
                    | DeclKind::Using
                    | DeclKind::UsingEnum
                    | DeclKind::UnresolvedUsingValue
                    | DeclKind::UnresolvedUsingTypename
            )
        }) {
            return true;
        }
        self.node_has_open_using(def)
    }

    /// Classifies a written base-specifier type under rule K′ into either a
    /// plain class (`BaseTarget::Record`) or a class-template-id
    /// (`BaseTarget::ClassTemplate`) with namespace qualifiers only, else
    /// refuses `-C:K-base-name` (typedef, alias template, class qualifier,
    /// injected-class-name) or `-C:K-base-open` (dependent, pack, decltype,
    /// splice, etc.).
    fn classify_base_type(
        &self,
        ty: crate::ids::QualType,
        depth: u32,
    ) -> Result<BaseTarget, &'static str> {
        use crate::types::{TemplateName, TypeView};
        let ast = self.ast;
        let types = &ast.types;
        step(1);
        if depth >= STABLE_DEPTH {
            return Err(rule::K_BASE_OPEN);
        }
        match types.view(ty.ty()) {
            TypeView::Elaborated { nns, named, .. } => {
                if !self.namespace_nns(nns) {
                    return Err(rule::K_BASE_NAME);
                }
                self.classify_base_type(named, depth + 1)
            }
            TypeView::Using { shadow, underlying } => {
                if ast
                    .decls
                    .lexical_ctx(shadow)
                    .is_some_and(|c| ast.decls.get(c).kind() == DeclKind::CXXRecord)
                {
                    return Err(rule::K_BASE_NAME);
                }
                self.classify_base_type(underlying, depth + 1)
            }
            TypeView::Record(r) => {
                if ast.decls.get(r).kind() != DeclKind::CXXRecord || self.in_specialization(r) {
                    return Err(rule::K_BASE_NAME);
                }
                Ok(BaseTarget::Record(ast.first(r)))
            }
            TypeView::TemplateSpecialization { name, alias, .. } => {
                if alias {
                    return Err(rule::K_BASE_NAME);
                }
                let mut n = name;
                for _ in 0..STABLE_DEPTH {
                    step(1);
                    match types.template_name_view(n) {
                        TemplateName::Template(t) => {
                            if ast.decls.get(t).kind() != DeclKind::ClassTemplate {
                                return Err(rule::K_BASE_NAME);
                            }
                            return Ok(BaseTarget::ClassTemplate(ast.first(t)));
                        }
                        TemplateName::Qualified { nns, underlying, .. } => {
                            if !self.namespace_nns(Some(nns)) {
                                return Err(rule::K_BASE_NAME);
                            }
                            n = underlying;
                        }
                        TemplateName::Using { shadow, underlying } => {
                            if ast
                                .decls
                                .lexical_ctx(shadow)
                                .is_some_and(|c| ast.decls.get(c).kind() == DeclKind::CXXRecord)
                            {
                                return Err(rule::K_BASE_NAME);
                            }
                            n = underlying;
                        }
                        TemplateName::DependentIdentifier { .. }
                        | TemplateName::DependentOperator { .. }
                        | TemplateName::TemplateTemplateParm { .. }
                        | TemplateName::CanonTemplateTemplateParm { .. }
                        | TemplateName::SubstTemplateTemplateParm { .. }
                        | TemplateName::SubstTemplateTemplateParmPack { .. }
                        | TemplateName::Splice { .. }
                        | TemplateName::SpliceProfile(_) => return Err(rule::K_BASE_OPEN),
                        TemplateName::Overloaded(_) => return Err(rule::K_BASE_NAME),
                    }
                }
                Err(rule::K_BASE_OPEN)
            }
            TypeView::Typedef { .. } | TypeView::InjectedClassName { .. } => Err(rule::K_BASE_NAME),
            _ => Err(rule::K_BASE_OPEN),
        }
    }

    /// Checks table A's *Bind* on `RefRole::Base` row `row_id` and its
    /// namespace qualifier chain (`RefRole::Nns` rows) for a class at `place`.
    fn check_base_ref_bind(
        &self,
        row_id: WrittenRefId,
        moved: bool,
        place: NsRef,
        friends: Friends,
    ) -> Result<(), &'static str> {
        use crate::written_refs::{REF_MEMBER, RefLookup as L};
        let ast = self.ast;
        let refs = &ast.written_refs;
        let delta = self.delta_names();
        let mut cur_id = row_id;
        let mut is_base = true;
        for _ in 0..STABLE_DEPTH {
            step(1);
            if cur_id.index() >= refs.len() {
                return Err(rule::K_BASE_NAME);
            }
            let wref = refs.get(cur_id);
            if wref.flags & REF_MEMBER != 0 {
                return Err(rule::K_BASE_NAME);
            }
            let Some(entity) = wref.entity else {
                return Err(rule::K_BASE_NAME);
            };
            if !matches!(wref.how, L::Unqualified | L::Qualified) {
                return Err(rule::K_BASE_NAME);
            }
            let target = ast.strip_shadow(entity);
            if is_base {
                if wref.role != RefRole::Base
                    || !matches!(
                        ast.decls.get(target).kind(),
                        DeclKind::CXXRecord | DeclKind::ClassTemplate
                    )
                {
                    return Err(rule::K_BASE_NAME);
                }
            } else {
                if wref.role != RefRole::Nns {
                    return Err(rule::K_BASE_NAME);
                }
                match ast.decls.get(target).kind() {
                    DeclKind::Namespace => {}
                    DeclKind::NamespaceAlias => {
                        if self.is_moved(target)
                            || !self.add_namespaces_of(target).is_empty()
                            || self.alias_unsafe(target)
                        {
                            return Err(rule::K_BASE_NAME);
                        }
                    }
                    _ => return Err(rule::K_BASE_NAME),
                }
            }
            let (qualified, next_id) = match wref.qualifier.link() {
                QualLink::None => (false, None),
                QualLink::Global => (true, None),
                QualLink::Entry(q) => (true, Some(q)),
                QualLink::Specifier => return Err(rule::K_BASE_NAME),
            };
            let name = ast.decls.get(wref.found.unwrap_or(entity)).name();
            if self.tag_name_stable(name).is_err() {
                return Err(rule::ELABORATED_TAG);
            }
            if !moved || qualified {
                if delta.is_none_or(|d| d.contains(&name)) {
                    return Err(rule::K_BASE_NAME);
                }
            } else {
                let Some(parent) = ast.semantic_parent(entity) else {
                    return Err(rule::K_BASE_NAME);
                };
                let pk = ast.decls.get(parent).kind();
                if !matches!(pk, DeclKind::Namespace | DeclKind::TranslationUnit)
                    && !ast.is_transparent(parent)
                {
                    if wref.found.is_some()
                        || !wref
                            .enclosing
                            .is_some_and(|enc| self.declared_within(enc, parent) || enc == parent)
                    {
                        return Err(rule::K_BASE_NAME);
                    }
                } else if !self.sole_on_chain_with(entity, place, true, friends, false) {
                    return Err(rule::K_BASE_NAME);
                }
            }
            match next_id {
                Some(q) => {
                    cur_id = q;
                    is_base = false;
                }
                None => return Ok(()),
            }
        }
        Err(rule::K_BASE_NAME)
    }

    /// Memoized closed base hierarchy `H` for class definition `root_def`.
    fn base_hierarchy(
        &self,
        root_def: DeclId,
        friends: Friends,
    ) -> Result<std::rc::Rc<BaseHierarchy>, &'static str> {
        let key = (root_def, friends);
        if let Some(cached) = self.base_hierarchies.borrow().get(&key) {
            return cached.clone();
        }
        let res = self.build_base_hierarchy(root_def, friends).map(std::rc::Rc::new);
        self.base_hierarchies.borrow_mut().insert(key, res.clone());
        res
    }

    /// Builds the closed base hierarchy `H` for `root_def`, verifying
    /// `-C:K-base-name` (syntactic form and *Bind* for every base-specifier
    /// of `root_def` and every node in `H`) and `-C:K-base-open` (complete
    /// definitions, primary + all partial + all explicit specializations for
    /// class-template bases, no open bases or dependent/enum `using`, within
    /// `BASE_HIERARCHY_DEPTH` levels and `BASE_HIERARCHY_NODES` nodes).
    fn build_base_hierarchy(
        &self,
        root_def: DeclId,
        friends: Friends,
    ) -> Result<BaseHierarchy, &'static str> {
        let ast = self.ast;
        let front = self.edit_front();
        let mut nodes: Vec<DeclId> = Vec::new();
        let mut injected_names: HashSet<DeclName> = HashSet::new();
        let mut visited: HashSet<DeclId> = HashSet::from([root_def]);
        let mut queue: VecDeque<(DeclId, usize)> = VecDeque::from([(root_def, 0)]);

        while let Some((cls_def, depth)) = queue.pop_front() {
            step(1);
            let bases: Vec<crate::decl::BaseSpec> =
                ast.decls.bases(cls_def, &ast.lists).copied().collect();
            if bases.is_empty() {
                continue;
            }
            // Classify syntactic base forms first so open forms (`decltype`,
            // packs, template params) report `-C:K-base-open` cleanly.
            let mut targets = Vec::with_capacity(bases.len());
            for base in &bases {
                if base.pack_expansion {
                    return Err(rule::K_BASE_OPEN);
                }
                targets.push(self.classify_base_type(base.ty, 0)?);
            }
            // Verify *Bind* on every `RefRole::Base` row (and qualifier chain)
            // for classes not frozen strictly before `edit_front`.
            let owner = ast.described_template(cls_def).unwrap_or(cls_def);
            let moved = self.is_moved(owner);
            let Some(place) = self.place_of(owner) else {
                return Err(rule::K_BASE_NAME);
            };
            let frozen = !moved && owner.index() < front && cls_def.index() < front;
            if !frozen {
                if !ast.written_refs.is_on() {
                    return Err(rule::K_BASE_NAME);
                }
                let base_rows =
                    self.with_ref_index(|idx| idx.bases.get(&cls_def).cloned().unwrap_or_default());
                if base_rows.len() != bases.len() {
                    return Err(rule::K_BASE_NAME);
                }
                for row_id in base_rows {
                    self.check_base_ref_bind(row_id, moved, place, friends)?;
                }
            }
            let next_depth = depth + 1;
            if next_depth > BASE_HIERARCHY_DEPTH {
                return Err(rule::K_BASE_OPEN);
            }
            let mut push_node =
                |node_def: DeclId, extra_name: Option<DeclName>| -> Result<(), &'static str> {
                    if !visited.insert(node_def) {
                        return Ok(());
                    }
                    if self.node_has_open_using(node_def) {
                        return Err(rule::K_BASE_OPEN);
                    }
                    if nodes.len() >= BASE_HIERARCHY_NODES {
                        return Err(rule::K_BASE_OPEN);
                    }
                    nodes.push(node_def);
                    injected_names.insert(ast.decls.get(node_def).name());
                    if let Some(en) = extra_name {
                        injected_names.insert(en);
                    }
                    queue.push_back((node_def, next_depth));
                    Ok(())
                };
            for target in targets {
                match target {
                    BaseTarget::Record(cls) => {
                        let Some(def) = self.complete_record_def(cls) else {
                            return Err(rule::K_BASE_OPEN);
                        };
                        push_node(def, None)?;
                    }
                    BaseTarget::ClassTemplate(tmpl) => {
                        let tmpl_name = ast.decls.get(tmpl).name();
                        let Some(pat_def) = self.class_template_pattern_def(tmpl) else {
                            return Err(rule::K_BASE_OPEN);
                        };
                        push_node(pat_def, Some(tmpl_name))?;
                        for &pi_idx in ast.templates.partials_of(tmpl) {
                            step(1);
                            let Some(pi) = ast.templates.partial(pi_idx) else {
                                return Err(rule::K_BASE_OPEN);
                            };
                            let Some(pdef) = self.complete_record_def(pi.partial) else {
                                return Err(rule::K_BASE_OPEN);
                            };
                            push_node(pdef, Some(tmpl_name))?;
                        }
                        for &s in self.explicit_specs_of(tmpl).iter() {
                            step(1);
                            let Some(sdef) = self.complete_record_def(s) else {
                                return Err(rule::K_BASE_OPEN);
                            };
                            push_node(sdef, Some(tmpl_name))?;
                        }
                    }
                }
            }
        }
        Ok(BaseHierarchy { nodes, injected_names })
    }

    /// True when checked name `name` appears in `root_def`'s closed base
    /// hierarchy `h` (as a member table entry or injected-class-name).
    /// Memoized per `(root_def, name, friends)`.
    fn name_in_hierarchy(
        &self,
        root_def: DeclId,
        h: &BaseHierarchy,
        name: DeclName,
        friends: Friends,
    ) -> bool {
        let key = (root_def, name, friends);
        if let Some(&cached) = self.base_name_found.borrow().get(&key) {
            return cached;
        }
        step(1);
        let found = h.injected_names.contains(&name)
            || h.nodes.iter().any(|&node| {
                step(1);
                !self.ast.lookup.lookup_local(node, name).is_empty()
            });
        self.base_name_found.borrow_mut().insert(key, found);
        found
    }

    /// Collects the written parameter types (and return type when
    /// `include_return` is true) of function declaration `fn_d`.
    fn collect_fn_written_types(
        &self,
        fn_d: DeclId,
        include_return: bool,
        written: &mut Vec<crate::ids::QualType>,
    ) -> Option<()> {
        let ast = self.ast;
        if let Some(fn_ty) = ast.decls.get(fn_d).ty()
            && is_written_typedef(ast, fn_ty)
        {
            written.push(fn_ty);
            return Some(());
        }
        let f = ast.decls.function(fn_d)?;
        for p in ast.lists.iter::<DeclId>(f.params) {
            step(1);
            let ty = ast.decls.param(p).and_then(|x| x.original_ty);
            written.push(ty.or_else(|| ast.decls.get(p).ty())?);
        }
        if include_return {
            let mut cur = ast.decls.get(fn_d).ty()?;
            for _ in 0..STABLE_DEPTH {
                match ast.types.view(cur.ty()) {
                    crate::types::TypeView::Function(p) => {
                        written.push(p.ret);
                        break;
                    }
                    crate::types::TypeView::Paren(inner)
                    | crate::types::TypeView::Attributed { modified: inner, .. }
                    | crate::types::TypeView::ExtQual { base: inner, .. } => {
                        cur = inner;
                    }
                    _ => {
                        written.push(cur);
                        break;
                    }
                }
            }
        }
        Some(())
    }

    /// Walks a template parameter list (`[temp.over.link]/6`), rejecting
    /// requires-clauses, type-constraints, and invalid parameters, recording
    /// every local template parameter in `local_tparams`, and pushing each
    /// non-type template parameter's written type into `written`.
    fn collect_template_head_types(
        &self,
        list: crate::ids::TemplateParamListId,
        depth: u32,
        written: &mut Vec<crate::ids::QualType>,
        local_tparams: &mut HashSet<DeclId>,
    ) -> Option<()> {
        if depth >= STABLE_DEPTH {
            return None;
        }
        let ast = self.ast;
        let pl = ast.templates.param_list(list);
        if pl.requires.is_some() {
            return None;
        }
        for p in ast.lists.iter::<DeclId>(pl.params) {
            step(1);
            let node = ast.decls.get(p);
            if node.has(DeclFlags::INVALID) {
                return None;
            }
            let pinfo = ast.template_parm(p)?;
            if pinfo.constraint.is_some() {
                return None;
            }
            local_tparams.insert(p);
            match node.kind() {
                DeclKind::TemplateTypeParm => {}
                DeclKind::NonTypeTemplateParm => {
                    let ty = node.ty()?;
                    // Unconstrained `template<auto N>` / `template<auto... Ns>`
                    // has fixed keyword identity in `[temp.over.link]` and does
                    // not deduce from a body or concept.
                    if !matches!(
                        ast.types.view(ty.ty()),
                        crate::types::TypeView::Auto {
                            deduced: None,
                            concept: None,
                            args: None,
                            ..
                        }
                    ) {
                        written.push(ty);
                    }
                }
                DeclKind::TemplateTemplateParm => {
                    let inner = pinfo.params?;
                    self.collect_template_head_types(inner, depth + 1, written, local_tparams)?;
                }
                _ => return None,
            }
        }
        Some(())
    }

    /// The types `d`'s signature writes, as written (sugared): a
    /// function's parameter types (plus its written return type when
    /// `include_return` is true, WP-4001), an unconstrained namespace-scope
    /// function template's template-head non-type parameter types, written
    /// parameter types, and written return type (`[temp.over.link]/4,6`,
    /// WP-4783), or a typedef's aliased type.
    /// `None` for any other declaration, or one missing its types.
    fn written_types(
        &self,
        d: DeclId,
        include_return: bool,
        local_tparams: &mut HashSet<DeclId>,
    ) -> Option<Vec<crate::ids::QualType>> {
        let ast = self.ast;
        let mut written = Vec::new();
        match ast.decls.get(d).kind() {
            DeclKind::Typedef | DeclKind::TypeAlias => {
                written.push(ast.decls.typedef(d)?.underlying);
            }
            DeclKind::Function => {
                self.collect_fn_written_types(d, include_return, &mut written)?;
            }
            DeclKind::FunctionTemplate => {
                let info = ast.template_info(d)?;
                let pattern = info.pattern?;
                if ast.decls.get(pattern).kind() != DeclKind::Function {
                    return None;
                }
                if ast.templates.param_list(info.params).depth != 0
                    || ast.templates.trailing_requires.get(pattern).is_some()
                {
                    return None;
                }
                self.collect_template_head_types(info.params, 0, &mut written, local_tparams)?;
                // `[temp.over.link]/4`: a function template's return type is
                // part of its signature for redeclaration equivalence.
                self.collect_fn_written_types(pattern, true, &mut written)?;
            }
            _ => return None,
        }
        Some(written)
    }

    /// True when `d` is a function-template definition (has a body, or is
    /// `= delete` / `= default` / otherwise marked as a definition on its
    /// pattern).
    fn is_fn_template_definition(ast: &Ast, d: DeclId) -> bool {
        let Some(pat) = ast.template_info(d).and_then(|i| i.pattern) else {
            return true;
        };
        ast.decls.get(pat).misc().is_definition()
            || ast.decls.function(pat).is_some_and(|f| f.body.is_some())
    }

    fn is_fn_template_inline(ast: &Ast, d: DeclId) -> bool {
        ast.template_info(d)
            .and_then(|i| i.pattern)
            .and_then(|pat| ast.decls.function(pat))
            .is_some_and(|f| f.spec.is_inline())
    }

    /// Earliest start location across all openings of namespace `home`, or
    /// `None` if `home` is the translation unit, any opening is from another
    /// module/unit, or any opening lacks a known file expansion location.
    fn namespace_earliest_opening_loc(&self, home: DeclId, loc_src: LocSource<'_>) -> Option<Loc> {
        let ast = self.ast;
        if ast.decls.get(home).kind() != DeclKind::Namespace {
            return None;
        }
        let mut earliest: Option<Loc> = None;
        for op in ast.redecls_of(home) {
            step(1);
            if ast.modules.owner(op).unit != 0 {
                return None;
            }
            let raw = ast
                .decl_extent(op)
                .filter(|e| e.full.is_valid())
                .map_or(ast.decls.get(op).loc(), |e| e.full.lo);
            let exp = loc_src.expansion_loc(raw);
            if !loc_src.is_known_file_loc(exp) {
                return None;
            }
            if earliest.is_none_or(|eloc| loc_src.cmp_in_tu(exp, eloc).is_lt()) {
                earliest = Some(exp);
            }
        }
        earliest
    }

    /// True when the gained region `[gained_start, earliest_loc)` contains no
    /// lookup, reference, `using`-declaration, friend, explicit specialization/
    /// instantiation, or unresolved dependent reference that could newly see
    /// `name` when a declaration moves earlier (WP-4783).
    fn gained_region_has_no_lookup(
        &self,
        loc_src: LocSource<'_>,
        name: DeclName,
        gained_start: Loc,
        earliest_loc: Loc,
    ) -> bool {
        if !loc_src.cmp_in_tu(gained_start, earliest_loc).is_lt() {
            return true;
        }
        let Some(index) = self
            .name_ref_index
            .get_or_init(|| NameRefIndex::build(self.ast, loc_src).map(Box::new))
            .as_deref()
        else {
            return false;
        };
        !index.has_any_in_half_open(loc_src, name, gained_start, earliest_loc)
    }

    /// Narrow admissibility guard for a moved `FunctionTemplate` declaration
    /// `d` in [`View::stable_uncached`] (WP-4783):
    /// - `d` must be non-defining, non-friend, non-local-extern, and stay in
    ///   its own home namespace (`place == norm(Real(home))`).
    /// - `d` must not be the sole surviving non-friend primary declaration of
    ///   its template in `home` (definitions and sole primaries keep
    ///   `NoEvidence`).
    /// - Every existing use (call, constant evaluation, qualified friend,
    ///   explicit specialization/instantiation) must retain a reachable
    ///   declaration strictly before it, AND the reachable region must not
    ///   grow over any lookup of `d`'s name (unqualified in `home`, qualified
    ///   `home::name`, `using home::name`, partial ordering, or ADL call):
    ///   - When the earliest original non-friend primary `earliest` stays
    ///     untouched in place (matching `inline` if `d` is `inline`):
    ///     - if `d` has an exact placement at or after `earliest`, the
    ///       reachable region does not grow;
    ///     - if `d` is placed before `earliest`, `[paste_loc, earliest_loc)`
    ///       must hold no lookup of `d`'s name;
    ///     - if `d` is unplaced, `[earliest_opening(home), earliest_loc)`
    ///       must hold no lookup of `d`'s name (and namespace layout must be
    ///       unchanged).
    ///   - When `earliest == d` with an exact placement `paste_loc` at or
    ///     before `earliest_loc`, `[paste_loc, earliest_loc)` must hold no
    ///     lookup of `d`'s name.
    fn moved_fn_template_reorder_safe(&self, d: DeclId, place: NsRef) -> bool {
        let ast = self.ast;
        if Self::is_fn_template_definition(ast, d)
            || is_friend_decl(ast, d)
            || ast.decls.get(d).misc().local_extern()
        {
            return false;
        }
        let home = self.member_home(d);
        if place != self.norm(NsRef::Real(home)) {
            return false;
        }
        let Some(loc_src) = self.loc_source() else {
            return false;
        };
        let mut earliest: Option<(DeclId, Loc, Loc)> = None;
        let mut has_other_surviving_primary = false;
        for r in ast.redecls_of(d) {
            step(1);
            let node = ast.decls.get(r);
            if node.has(DeclFlags::INVALID)
                || node.misc().local_extern()
                || is_friend_decl(ast, r)
                || ast.spec_info(r).is_some()
                || semantic_namespace(ast, r) != home
            {
                continue;
            }
            if ast.modules.owner(r).unit != 0 {
                return false;
            }
            let raw_loc =
                ast.decl_extent(r).filter(|e| e.full.is_valid()).map_or(node.loc(), |e| e.full.lo);
            let r_loc = loc_src.expansion_loc(raw_loc);
            if !loc_src.is_known_file_loc(r_loc) {
                return false;
            }
            if r != d && self.place_of(r) == Some(place) {
                has_other_surviving_primary = true;
            }
            if earliest.is_none_or(|(_, _, eloc)| loc_src.cmp_in_tu(r_loc, eloc).is_lt()) {
                earliest = Some((r, raw_loc, r_loc));
            }
        }
        if !has_other_surviving_primary {
            return false;
        }
        let Some((earliest_decl, earliest_raw, earliest_loc)) = earliest else {
            return false;
        };
        let name = ast.decls.get(d).name();
        let exact_paste = (!self.layout && self.rename_layout.is_none())
            .then(|| self.exact.as_ref().and_then(|ex| ex.placement(d)))
            .flatten()
            .map(|raw| loc_src.expansion_loc(raw))
            .filter(|&loc| loc_src.is_known_file_loc(loc));

        if earliest_decl != d && !self.in_remove(earliest_decl) && !self.is_moved(earliest_decl) {
            // Guard `[dcl.inline]/6`: do not move an `inline` redeclaration
            // when `earliest_decl` itself was not declared `inline`.
            if Self::is_fn_template_inline(ast, d)
                && !Self::is_fn_template_inline(ast, earliest_decl)
            {
                return false;
            }
            if let Some(paste_loc) = exact_paste {
                if !loc_src.cmp_in_tu(paste_loc, earliest_loc).is_lt() {
                    // Placed at or after `earliest_decl`: reachable region
                    // `[earliest_loc, EOF)` does not grow.
                    return true;
                }
                // Placed before `earliest_decl`: require a literal file locus
                // on `earliest_decl` and no lookup of `name` in
                // `[paste_loc, earliest_loc)`.
                return earliest_raw.is_file()
                    && self.gained_region_has_no_lookup(loc_src, name, paste_loc, earliest_loc);
            }
            // Unplaced: paste may land as early as `home`'s earliest opening.
            if self.layout
                || self.rename_layout.is_some()
                || !self.cf.rehome_ns.is_empty()
                || !self.cf.new_ns.is_empty()
                || !earliest_raw.is_file()
            {
                return false;
            }
            let Some(opening_start) = self.namespace_earliest_opening_loc(home, loc_src) else {
                return false;
            };
            return self.gained_region_has_no_lookup(loc_src, name, opening_start, earliest_loc);
        }
        if earliest_decl == d
            && let Some(paste_loc) = exact_paste
            && !loc_src.cmp_in_tu(earliest_loc, paste_loc).is_lt()
        {
            if !loc_src.cmp_in_tu(paste_loc, earliest_loc).is_lt() {
                return true;
            }
            return earliest_raw.is_file()
                && self.gained_region_has_no_lookup(loc_src, name, paste_loc, earliest_loc);
        }
        false
    }

    /// [`View::stable_result`]'s answer: `Err` names the refusing rule.
    fn stable_uncached(
        &self,
        d: DeclId,
        place: NsRef,
        opts: StableOpts,
    ) -> Result<(), &'static str> {
        let ast = self.ast;
        step(1);
        let moved = self.is_moved(d);
        if !moved && !opts.force_recheck && self.before_edit_front(d) {
            tally(arm::R0);
            return Ok(());
        }
        if moved
            && ast.decls.get(d).kind() == DeclKind::FunctionTemplate
            && !self.moved_fn_template_reorder_safe(d, place)
        {
            return Err(rule::NOT_SIGNATURE);
        }
        let full = match ast.decl_extent(d) {
            Some(ext) if ast.written_refs.is_on() && ext.full.is_valid() => ext.full,
            _ => return Err(rule::NO_TABLE),
        };
        let mut local_tparams = HashSet::new();
        let Some(written) = self.written_types(d, opts.include_return, &mut local_tparams) else {
            return Err(rule::NOT_SIGNATURE);
        };
        // Table B. An operand (`decltype`, `typeof`, a splice), a
        // placeholder, a dependent form or an unhandled form: what it
        // reads (a deduction guide, an overload) has no written reference
        // to check. A value (a non-type template argument, an array
        // bound, a `noexcept(expr)`; `sizeof`, `alignof` and `noexcept`
        // operands live there): every name the signature writes is
        // unverified.
        let mut scan = Scan::default();
        if written.iter().any(|&q| self.written_scan(q, 0, &mut scan)) {
            return Err(rule::FORM);
        }
        let check_exc =
            opts.include_return || ast.decls.get(d).kind() == DeclKind::FunctionTemplate;
        if check_exc
            && let Some(fn_d) = fn_decl_of(ast, d)
            && let Some(fn_ty) = ast.decls.get(fn_d).ty()
            && let Some(p) = ast.types.proto(fn_ty)
        {
            match ast.types.exc_spec(p) {
                ExcSpec::NoexceptExpr { .. } => scan.value = true,
                ExcSpec::None
                | ExcSpec::Nothrow
                | ExcSpec::DynamicNone
                | ExcSpec::NothrowAttr
                | ExcSpec::BasicNoexcept => {}
                _ => return Err(rule::FORM),
            }
        }
        let (classes, any_bases) = self.enclosing_classes_k(d)?;
        let loc_src = self.loc_source().ok_or(rule::NO_TABLE)?;
        let (exp_lo, exp_hi) = expansion_bounds(loc_src, full).ok_or(rule::NO_TABLE)?;
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut rows = self
            .with_coverage(loc_src, |cov| cov.rows_covering(ast, loc_src, d, full))
            .ok_or(rule::NO_TABLE)?;
        #[cfg(test)]
        if let Some(drop_id) = TEST_DROP_STABLE_ROW.with(Cell::get) {
            rows.retain(|&(_, id)| id != drop_id);
        }
        let me = ast.first(ast.described_template(d).unwrap_or(d));
        if any_bases {
            let checked_names = self.collect_checked_names(
                loc_src,
                d,
                me,
                &local_tparams,
                &rows,
                &scan,
                opts.skip_span,
            )?;
            self.check_classes_k_bases(&classes, &checked_names, opts.friends)?;
        }
        let allowed_tags =
            self.declares_no_tag(loc_src, d, moved, exp_lo, exp_hi, &classes, opts)?;
        let delta = self.delta_names();
        self.macro_elaborated_signature(d, place, moved, delta)?;
        self.check_stable_rows(
            loc_src,
            d,
            me,
            &local_tparams,
            moved,
            place,
            opts,
            &rows,
            &scan,
            delta,
            &allowed_tags,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn check_stable_rows(
        &self,
        loc_src: LocSource<'_>,
        d: DeclId,
        me: DeclId,
        local_tparams: &HashSet<DeclId>,
        moved: bool,
        place: NsRef,
        opts: StableOpts,
        rows: &[(Loc, WrittenRefId)],
        scan: &Scan,
        delta: Option<&HashSet<DeclName>>,
        allowed_tags: &[DeclId],
    ) -> Result<(), &'static str> {
        let ast = self.ast;
        let refs = &ast.written_refs;
        let mut checked_entities: HashSet<DeclId> =
            allowed_tags.iter().map(|&tag| tripwire_canon(ast, tag)).collect();
        for &(pos, id) in rows {
            step(1);
            if in_skip_span(loc_src, opts.skip_span, pos) {
                continue;
            }
            if id.index() >= refs.len() {
                return Err(rule::NO_TABLE);
            }
            let wref = refs.get(id);
            if wref.enclosing.is_some_and(|enc| {
                self.in_function_body(loc_src, enc, pos) || self.in_default_arg(loc_src, enc, pos)
            }) {
                continue;
            }
            let Some(entity) = wref.entity else {
                if wref.flags & crate::written_refs::REF_BUILTIN != 0 {
                    tally(arm::BUILTIN);
                    continue;
                }
                return Err(rule::NO_ENTITY);
            };
            if Self::is_own_decl(ast, entity, me) {
                // Its own declarator-id.
                tally(arm::OWN);
                continue;
            }
            if self.local_to_with(entity, d, Some(local_tparams)) {
                tally(arm::LOCAL);
                continue;
            }
            if scan.value {
                return Err(rule::VALUE);
            }
            self.row_rule(
                moved,
                place,
                wref,
                pos,
                entity,
                delta,
                &scan.elab,
                opts.friends,
                opts.must_find,
            )?;
            checked_entities.insert(tripwire_canon(ast, entity));
        }
        for &leaf in &scan.leaves {
            if !checked_entities.contains(&leaf) {
                return Err(rule::COVERAGE);
            }
        }
        Ok(())
    }

    /// Collects the unqualified written names in `rows` and unqualified
    /// elaborated-type-specifiers of `d`'s signature (declaring ones included,
    /// outside bodies, default arguments, `skip_span`, the declarator-id `me`,
    /// and parameters local to `d`) that rule K′ must check against enclosing
    /// classes' bases.
    #[allow(clippy::too_many_arguments)]
    fn collect_checked_names(
        &self,
        loc_src: LocSource<'_>,
        d: DeclId,
        me: DeclId,
        local_tparams: &HashSet<DeclId>,
        rows: &[(Loc, WrittenRefId)],
        scan: &Scan,
        skip_span: Option<Span>,
    ) -> Result<Vec<DeclName>, &'static str> {
        let ast = self.ast;
        let refs = &ast.written_refs;
        let mut checked_names = Vec::new();
        let mut push_name = |name: DeclName| {
            if !checked_names.contains(&name) {
                checked_names.push(name);
            }
        };
        for &(pos, id) in rows {
            if in_skip_span(loc_src, skip_span, pos) {
                continue;
            }
            if id.index() >= refs.len() {
                return Err(rule::NO_TABLE);
            }
            let wref = refs.get(id);
            if wref.enclosing.is_some_and(|enc| {
                self.in_function_body(loc_src, enc, pos) || self.in_default_arg(loc_src, enc, pos)
            }) {
                continue;
            }
            let Some(entity) = wref.entity else { continue };
            if Self::is_own_decl(ast, entity, me)
                || self.local_to_with(entity, d, Some(local_tparams))
            {
                continue;
            }
            if wref.qualifier.link() == QualLink::None
                && wref.flags & crate::written_refs::REF_MEMBER == 0
            {
                push_name(ast.decls.get(wref.found.unwrap_or(entity)).name());
            }
        }
        // Unqualified elaborated-type-specifiers (including declaring ones
        // that have no written-reference row, and macro-expanded ones outside
        // `rows`).
        let elab_uses = self.layout_evidence().and_then(|table| self.elaborated_in(d, table));
        if let Some((_, uses)) = elab_uses {
            for &use_ in uses {
                let pos = loc_src.expansion_loc(use_.site);
                if in_skip_span(loc_src, skip_span, pos)
                    || self.in_function_body(loc_src, d, pos)
                    || self.in_decl_default_arg(loc_src, d, pos)
                {
                    continue;
                }
                push_name(use_.name);
            }
        } else if scan.value {
            // Without `elaborated_in` evidence (e.g. an image-loaded unit or a
            // non-plain-run declaration), a value expression inside the
            // signature may contain an elaborated-type-specifier with no row.
            return Err(rule::K_BASE_FOUND);
        }
        // Also include every unqualified elaborated tag seen by `written_scan`
        // (covers image-loaded units and non-plain-run declarations where
        // `elaborated_in` is absent).
        for &tag in &scan.elab {
            push_name(ast.decls.get(tag).name());
        }
        Ok(checked_names)
    }

    /// True when expansion location `pos` is proved inside a default argument of
    /// function declaration `d`.
    fn in_decl_default_arg(&self, loc_src: LocSource<'_>, d: DeclId, pos: Loc) -> bool {
        in_strict_decl_default_arg(self.ast, loc_src, d, pos)
    }

    /// Expanded tokens can live outside the written-reference interval
    /// of the signature. Check their elaborated decisions by invocation
    /// site, including a declaration that produced no reference row.
    fn macro_elaborated_signature(
        &self,
        d: DeclId,
        place: NsRef,
        moved: bool,
        delta: Option<&HashSet<DeclName>>,
    ) -> Result<(), &'static str> {
        let Some((_, uses)) = self.layout_evidence().and_then(|table| self.elaborated_in(d, table))
        else {
            return Ok(());
        };
        for &use_ in uses.iter().filter(|u| u.token.is_macro()) {
            if matches!(use_.outcome, ElaboratedOutcome::Declared(_)) {
                return Err(rule::E2);
            }
            if self.tag_name_stable(use_.name).is_err()
                || (moved && !self.moved_elaborated_use(use_, place, true))
            {
                return Err(rule::E1);
            }
            if !moved && delta.is_none_or(|names| names.contains(&use_.name)) {
                return Err(rule::DELTA);
            }
        }
        Ok(())
    }

    /// E2 (table A, `Elaborated`): an elaborated-type-specifier that
    /// declares its class (`void f(struct S*);`) has no written
    /// reference; written elsewhere it may name an existing class
    /// instead ([basic.lookup.elab]): stable only by R0, except under
    /// `Friends::Detached` (`FriendView`, WP-4086) when the declared name is
    /// not in `ΔNames`, the enclosing classes have no bases or K′ already
    /// cleared them, and the tag is not found anywhere in `P′`. A
    /// class-specifier inside the declaration (`typedef struct S {} X;`)
    /// always declares. A class of its namespace with no extent may be
    /// one.
    #[allow(clippy::too_many_arguments)]
    fn declares_no_tag(
        &self,
        loc_src: LocSource<'_>,
        d: DeclId,
        moved: bool,
        exp_lo: Loc,
        exp_hi: Loc,
        classes: &[DeclId],
        opts: StableOpts,
    ) -> Result<Vec<DeclId>, &'static str> {
        let ast = self.ast;
        let home = semantic_namespace(ast, d);
        if self.extentless_tags().iter().any(|&(h, _)| h == home) {
            return Err(rule::E2);
        }
        let mut allowed_tags: Vec<DeclId> = Vec::new();
        if let Some(table) = self.layout_evidence()
            && let Some((_, uses)) = self.elaborated_in(d, table)
        {
            for &use_ in uses {
                let ElaboratedOutcome::Declared(decl_tag) = use_.outcome else {
                    continue;
                };
                let pos = loc_src.expansion_loc(use_.site);
                if in_skip_span(loc_src, opts.skip_span, pos)
                    || self.in_function_body(loc_src, d, pos)
                    || self.in_decl_default_arg(loc_src, d, pos)
                {
                    continue;
                }
                if opts.friends == Friends::Detached
                    && self.allow_friend_declared_tag(
                        loc_src, d, moved, exp_lo, exp_hi, classes, table, use_, decl_tag,
                    )
                {
                    allowed_tags.push(decl_tag);
                    continue;
                }
                return Err(rule::E2);
            }
        }
        // Check `d`'s lexical context and any enclosing lexical context up to
        // its namespace block (a friend inside a class declares an elaborated
        // tag in the enclosing namespace block, not in the class).
        let mut cur = ast.decls.lexical_ctx(d);
        for _ in 0..CHAIN_BOUND {
            let Some(c) = cur else { break };
            let spans = self.ctx_spans(c);
            let first = spans.rows.partition_point(|&(l, _, _)| Loc::from_raw(l) < exp_lo);
            for &(_, _, m) in
                spans.rows[first..].iter().take_while(|&&(l, _, _)| Loc::from_raw(l) <= exp_hi)
            {
                step(1);
                if m != d
                    && self.is_tag(m)
                    && !ast.decls.get(m).misc().is_definition()
                    && !allowed_tags.contains(&m)
                {
                    return Err(rule::E2);
                }
            }
            if matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                break;
            }
            cur = ast.decls.lexical_ctx(c);
        }
        Ok(allowed_tags)
    }

    /// Whether friend declaration `d` (under `Friends::Detached`) may pass E2
    /// for its declaring elaborated-type-specifier `use_`
    /// (`ElaboratedOutcome::Declared(decl_tag)`), WP-4086.
    ///
    /// Returns `true` only when all three hold:
    /// (i) `use_.name` is not in `ΔNames` (excluding `d`'s own moved carrier
    ///     carrying `decl_tag`),
    /// (ii) `d`'s enclosing classes have no bases or K′ already cleared them
    ///      (`check_classes_k_bases`), and no enclosing class directly holds
    ///      `use_.name` or is named `use_.name`,
    /// (iii) `use_.name` is not found anywhere in `P′` (no other
    ///       namespace-scope declaration of `use_.name` exists in the unit,
    ///       `decl_tag` has no other redeclaration, and no other
    ///       `ElaboratedUse` outside `[lo, hi]` declares `use_.name` or
    ///       resolves to `decl_tag`).
    #[allow(clippy::too_many_arguments)]
    fn allow_friend_declared_tag(
        &self,
        loc_src: LocSource<'_>,
        d: DeclId,
        moved: bool,
        exp_lo: Loc,
        exp_hi: Loc,
        classes: &[DeclId],
        table: &crate::written_refs::NsLayout,
        use_: ElaboratedUse,
        decl_tag: DeclId,
    ) -> bool {
        let ast = self.ast;
        if self.layout
            || use_.token.is_macro()
            || classes.is_empty()
            || !is_friend_decl(ast, d)
            || ast.decls.get(decl_tag).kind() != DeclKind::CXXRecord
            || ast.decls.get(decl_tag).misc().is_definition()
        {
            return false;
        }
        let name = use_.name;
        if !self.declared_tag_not_in_delta(d, moved, name) {
            return false;
        }
        for &c in classes {
            step(1);
            if ast.decls.get(c).name() == name || !ast.lookup.lookup_local(c, name).is_empty() {
                return false;
            }
        }
        let first_tag = ast.first(decl_tag);
        step(1);
        match self.ns_name_presence().get(&name).copied() {
            Some(NsNamePresence::One(only)) if only == first_tag => {}
            _ => return false,
        }
        if ast.redecls_of(decl_tag).any(|r| r != decl_tag) {
            return false;
        }
        if let Some(indices) = table.by_name.get(&name) {
            for &idx in indices {
                step(1);
                let other = table.uses[idx as usize];
                let pos = loc_src.expansion_loc(other.site);
                if loc_src.is_known_file_loc(pos)
                    && !loc_src.cmp_in_tu(pos, exp_lo).is_lt()
                    && !loc_src.cmp_in_tu(pos, exp_hi).is_gt()
                {
                    continue;
                }
                match other.outcome {
                    ElaboratedOutcome::Declared(_) => return false,
                    ElaboratedOutcome::Found { found, .. } => {
                        if ast.first(ast.strip_shadow(found)) == first_tag {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// True when `name` is not in `ΔNames` (excluding `d`'s own moved carrier
    /// class carrying `d`'s declared tag when `moved` is true).
    fn declared_tag_not_in_delta(&self, d: DeclId, moved: bool, name: DeclName) -> bool {
        let Some(delta) = self.delta_names() else {
            return false;
        };
        if !delta.contains(&name) {
            return true;
        }
        if !moved {
            return false;
        }
        let ast = self.ast;
        let anchor = ast.first(self.anchor(d));
        if ast.decls.get(anchor).name() == name {
            return false;
        }
        let adds = self.cf.add.iter().map(|&(at, item)| (Carry::AddedTo(self.norm(at)), item));
        let removes = self.cf.remove.iter().map(|&(_, item)| (Carry::Removed, item));
        let mut usings_seen: HashSet<DeclId> = HashSet::new();
        for (carry, item) in adds.chain(removes) {
            step(1);
            let raw = self.using_of(item).unwrap_or(item);
            if ast.first(raw) == anchor {
                continue;
            }
            if matches!(
                ast.decls.get(item).kind(),
                DeclKind::UsingDirective | DeclKind::NamespaceAlias
            ) {
                return false;
            }
            let mut names = Vec::new();
            match self.using_of(item) {
                Some(u) if !usings_seen.insert(u) => {}
                Some(u) => {
                    names.push(ast.decls.get(u).name());
                    names.extend(ast.using_shadows(u).map(|sh| ast.decls.get(sh).name()));
                }
                None => {
                    if !self.carried_names(item, &mut names, carry) {
                        return false;
                    }
                }
            }
            for &n in &names {
                if n == name {
                    return false;
                }
                if let crate::names::DeclNameView::DeductionGuide(t) = ast.names.view(n)
                    && ast.decls.get(t).name() == name
                {
                    return false;
                }
            }
        }
        true
    }

    /// Lazy map of distinct canonical entities appearing in namespace-scope
    /// lookup tables of the unit, by `DeclName` (WP-4086).
    fn ns_name_presence(&self) -> &HashMap<DeclName, NsNamePresence> {
        let ast = self.ast;
        self.ns_name_presence.get_or_init(|| {
            let mut map: HashMap<DeclName, NsNamePresence> = HashMap::new();
            for (ctx, name) in ast.lookup.keys() {
                if !matches!(
                    ast.decls.get(ctx).kind(),
                    DeclKind::Namespace
                        | DeclKind::TranslationUnit
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                ) {
                    continue;
                }
                for e in ast.lookup.lookup_local(ctx, name).iter() {
                    let first = ast.first(e);
                    map.entry(name)
                        .and_modify(|slot| {
                            if let NsNamePresence::One(prev) = *slot
                                && prev != first
                            {
                                *slot = NsNamePresence::Many;
                            }
                        })
                        .or_insert(NsNamePresence::One(first));
                }
            }
            map
        })
    }

    /// Table A for written reference `wref` of a signature, found entity
    /// `entity`: matched by role and lookup kind (no arm accepts by
    /// default), then CONTENT for a name after a class qualifier
    /// ([`View::qualifier_content`]), then bound (kept: its name is not
    /// one the view changes; moved and unqualified: the only entity of
    /// its name on `place`'s chain, or a direct member of a class around
    /// it, rule K), then E1 for a moved elaborated-type-specifier, then
    /// ID by the entity's kind.
    #[allow(clippy::too_many_arguments)]
    fn row_rule(
        &self,
        moved: bool,
        place: NsRef,
        wref: &crate::written_refs::WrittenRef,
        exp_pos: Loc,
        entity: DeclId,
        delta: Option<&HashSet<DeclName>>,
        elab: &[DeclId],
        friends: Friends,
        must_find: bool,
    ) -> Result<(), &'static str> {
        use crate::written_refs::{REF_MEMBER, RefLookup as L};
        let ast = self.ast;
        // An elaborated-type-specifier naming an existing class is a
        // `Type` row; the written types tell it (any unqualified one
        // naming the class counts).
        let elaborated = wref.role == RefRole::Elaborated
            || (wref.role == RefRole::Type && elab.contains(&ast.first(entity)));
        match (wref.role, wref.how) {
            (_, L::None | L::Member | L::Adl | L::Both | L::Builtin) => return Err(rule::HOW),
            (_, L::Injected) => return self.injected_own(wref, entity),
            // An operand, a constraint, or not part of a signature.
            (
                RefRole::Expr
                | RefRole::Member
                | RefRole::Base
                | RefRole::MemInit
                | RefRole::UsingDecl
                | RefRole::UsingDirective
                | RefRole::NamespaceAlias
                | RefRole::SpecTarget
                | RefRole::Concept
                | RefRole::Designator
                | RefRole::Redecl
                | RefRole::Operator
                | RefRole::UdSuffix
                | RefRole::Label,
                L::Unqualified | L::Qualified,
            ) => return Err(rule::ROLE),
            (
                RefRole::Type | RefRole::Template | RefRole::Nns | RefRole::Elaborated,
                L::Unqualified | L::Qualified,
            ) => {}
        }
        let qualified = match wref.qualifier.link() {
            _ if wref.flags & REF_MEMBER != 0 => return Err(rule::QUALIFIER),
            QualLink::None => false,
            QualLink::Global => true,
            QualLink::Specifier => return Err(rule::QUALIFIER),
            QualLink::Entry(q) => {
                self.qualifier_content(q, wref, entity)?;
                true
            }
        };
        let name = ast.decls.get(wref.found.unwrap_or(entity)).name();
        let elaborated_use = self.layout_evidence().and_then(|table| {
            table.by_name.get(&name)?.iter().map(|&i| table.uses[i as usize]).find(|row| {
                row.token == wref.range.lo || row.site == wref.range.lo || row.site == exp_pos
            })
        });
        if self.tag_name_stable(name).is_err() {
            return Err(if moved && !qualified && elaborated {
                rule::E1
            } else {
                rule::ELABORATED_TAG
            });
        }
        if !moved || qualified {
            // Kept, and a moved declaration's qualified names: what the
            // name finds does not change.
            if delta.is_none_or(|n| n.contains(&name)) {
                return Err(rule::DELTA);
            }
        } else {
            // An unqualified name read again at `place`.
            let Some(parent) = ast.semantic_parent(entity) else { return Err(rule::CHAIN) };
            let elaborated =
                elaborated_use.is_some() || (self.layout_evidence().is_none() && elaborated);
            if elaborated {
                // E1 needs the same entity as well as the same tag set.
                let proved = if let Some(use_) = elaborated_use {
                    self.moved_elaborated_use(use_, place, true)
                } else {
                    self.frozen_tag_from(ast.strip_shadow(entity), place)
                        && self.sole_tag_on_chain(entity, place)
                };
                if !proved {
                    return Err(rule::E1);
                }
            }
            let pk = ast.decls.get(parent).kind();
            if !matches!(pk, DeclKind::Namespace | DeclKind::TranslationUnit)
                && !ast.is_transparent(parent)
            {
                // A direct member of a class around the name (rule K: no
                // bases, not templated) is found in that class's scope,
                // before any namespace.
                if !wref
                    .enclosing
                    .is_some_and(|enc| self.declared_within(enc, parent) || enc == parent)
                {
                    return Err(rule::CHAIN);
                }
                tally(arm::K_MEMBER);
            } else if (!elaborated || friends == Friends::Detached)
                && !self.sole_on_chain_with(entity, place, elaborated || must_find, friends, false)
            {
                return Err(rule::CHAIN);
            }
            if elaborated {
                tally(arm::E1);
            }
        }
        if wref.role == RefRole::Nns && matches!(ast.decls.get(entity).kind(), DeclKind::Namespace)
        {
            tally(arm::NS);
            return Ok(());
        }
        self.type_id(entity, 0, friends)
    }

    /// Table A, `Injected`: the unqualified injected-class-name of a
    /// class around the name (written inside its definition), as a type,
    /// a nested-name-specifier or an elaborated-type-specifier. Rule K
    /// has checked every class around the declaration: no base, not
    /// templated, not (in) a specialization. So the name is found in
    /// class scope, as a member of that class, before any namespace, in
    /// every program the view stands for (the class's text goes wherever
    /// the declaration goes), and it names the class, an entity of its
    /// own (ID). A base's injected-class-name, a qualified one and the
    /// rest are refused.
    fn injected_own(
        &self,
        wref: &crate::written_refs::WrittenRef,
        entity: DeclId,
    ) -> Result<(), &'static str> {
        let ast = self.ast;
        let cls = ast.strip_shadow(entity);
        let def = match ast.decls.get(cls).kind() {
            DeclKind::CXXRecord => ast.definition(cls),
            _ => None,
        };
        let own = match (wref.role, wref.qualifier.link(), def) {
            (RefRole::Type | RefRole::Nns | RefRole::Elaborated, QualLink::None, Some(def)) => {
                !self.in_specialization(cls)
                    && wref.enclosing.is_some_and(|enc| self.declared_within(enc, def))
            }
            _ => false,
        };
        if !own {
            return Err(rule::INJECTED);
        }
        tally(arm::INJECTED_OWN);
        Ok(())
    }

    /// ID (tables A, C): the type entity `e` (a using-declaration's
    /// target) names is the same in every program the view stands for,
    /// once its name binds to it: a class or enumeration not (in) a
    /// specialization or template is an entity of its own; a typedef is
    /// when [`View::stable`] where it stands; a class template by rule T
    /// ([`View::rule_t`]); nothing else.
    fn type_id(&self, e: DeclId, depth: u32, friends: Friends) -> Result<(), &'static str> {
        let ast = self.ast;
        let e = ast.strip_shadow(e);
        match ast.decls.get(e).kind() {
            DeclKind::CXXRecord | DeclKind::Enum => {
                if self.in_specialization(e) {
                    return Err(rule::KIND);
                }
                tally(arm::CLASS);
                Ok(())
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let opts = StableOpts {
                    friends,
                    include_return: false,
                    must_find: false,
                    skip_span: None,
                    force_recheck: false,
                };
                if self.place_of(e).is_none_or(|p| self.stable_result(e, p, opts).is_err()) {
                    return Err(rule::TYPEDEF);
                }
                tally(arm::TYPEDEF);
                Ok(())
            }
            DeclKind::ClassTemplate => self.rule_t(e, depth),
            _ => Err(rule::KIND),
        }
    }

    /// Rule T (table C): a specialization of class template `e` named by
    /// a template-id is a function of the written arguments' identity
    /// alone when every declaration of the template precedes the front
    /// (none is moved), and
    /// each default template argument of it is identity-only
    /// ([`View::identity_only`]): a default that reads a member, a value
    /// or an operand reads the arguments' content.
    fn rule_t(&self, e: DeclId, depth: u32) -> Result<(), &'static str> {
        let ast = self.ast;
        if depth >= STABLE_DEPTH || !self.before_edit_front(ast.first(e)) {
            return Err(rule::T);
        }
        for r in ast.redecls_of(e) {
            step(1);
            // Every declaration precedes the front (a moved one does not):
            // a later redeclaration may add a default whose names bind
            // differently in the moved program.
            if !self.before_edit_front(r) {
                return Err(rule::T);
            }
            let Some(info) = ast.template_info(r) else { return Err(rule::T) };
            let pl = ast.templates.param_list(info.params);
            for p in ast.lists.iter::<DeclId>(pl.params) {
                step(1);
                let Some(&def) = ast.templates.defaults.get(p) else { continue };
                let ok = match def.view() {
                    crate::types::ArgView::Type(t) => self.identity_only(t, depth + 1),
                    _ => false,
                };
                if !ok {
                    return Err(rule::T);
                }
            }
        }
        if depth == 0 {
            tally(arm::T);
        }
        Ok(())
    }

    /// True when default template argument type `q` is identity-only
    /// (rule T): built from template parameters, builtin types, cv,
    /// pointers, references, plain classes and enumerations, typedefs of
    /// such, and template-ids of class templates passing rule T, with
    /// namespace-only qualifiers.
    fn identity_only(&self, q: crate::ids::QualType, depth: u32) -> bool {
        use crate::types::{ArgView, TemplateName, TypeView};
        let ast = self.ast;
        let types = &ast.types;
        step(1);
        if depth >= STABLE_DEPTH {
            return false;
        }
        let next = depth + 1;
        match types.view(q.ty()) {
            TypeView::Builtin(_) | TypeView::TemplateTypeParm(_) => true,
            TypeView::Record(d) | TypeView::Enum(d) => !self.in_specialization(d),
            TypeView::Pointer(p)
            | TypeView::LValueRef(p)
            | TypeView::RValueRef(p)
            | TypeView::Paren(p)
            | TypeView::ExtQual { base: p, .. } => self.identity_only(p, next),
            TypeView::Typedef { underlying, .. } => self.identity_only(underlying, next),
            TypeView::Elaborated { nns, named, .. } => {
                self.namespace_nns(nns) && self.identity_only(named, next)
            }
            TypeView::TemplateSpecialization { name, args, alias: false, .. } => {
                let mut n = name;
                for _ in 0..STABLE_DEPTH {
                    match types.template_name_view(n) {
                        TemplateName::Template(t) => {
                            return ast.decls.get(t).kind() == DeclKind::ClassTemplate
                                && self.rule_t(t, next).is_ok()
                                && types.args(args).iter().all(|a| match a.view() {
                                    ArgView::Type(t) => self.identity_only(t, next),
                                    _ => false,
                                });
                        }
                        TemplateName::Qualified { nns, underlying, .. } => {
                            if !self.namespace_nns(Some(nns)) {
                                return false;
                            }
                            n = underlying;
                        }
                        _ => return false,
                    }
                }
                false
            }
            _ => false,
        }
    }

    /// True when nested-name-specifier `nns` names only namespaces (or
    /// is absent).
    pub(crate) fn namespace_nns(&self, nns: Option<crate::ids::NnsId>) -> bool {
        let types = &self.ast.types;
        let mut cur = nns;
        for _ in 0..STABLE_DEPTH {
            step(1);
            let Some(id) = cur else { return true };
            cur = match types.nns_view(id) {
                Nns::Global => None,
                Nns::Namespace { prefix, .. } | Nns::NamespaceAlias { prefix, .. } => prefix,
                Nns::Type { .. } | Nns::Identifier { .. } | Nns::Splice(_) => return false,
            };
        }
        false
    }

    /// CONTENT (tables A, C) for a name after qualifier entry `q` finding
    /// `member`: after a namespace, nothing (its binding decides); after
    /// a class (a typedef of one, a template-id), what lookup into the
    /// class finds is the same when (C1) the class's definition and the
    /// member's declaration both precede the front and neither is moved
    /// (a specialization instantiated after the front fails by its
    /// index), or (C2) the class is a plain class (not templated, not a
    /// specialization) and the member is a class or enumeration declared
    /// directly in its body, found without a using-declaration.
    fn qualifier_content(
        &self,
        q: WrittenRefId,
        wref: &crate::written_refs::WrittenRef,
        member: DeclId,
    ) -> Result<(), &'static str> {
        use crate::types::TypeView;
        let ast = self.ast;
        let refs = &ast.written_refs;
        if q.index() >= refs.len() {
            return Err(rule::CONTENT);
        }
        let Some(qe) = refs.get(q).entity else { return Err(rule::CONTENT) };
        let qe = ast.strip_shadow(qe);
        let class = match ast.decls.get(qe).kind() {
            // The qualifier's own row decides a namespace alias.
            DeclKind::Namespace | DeclKind::NamespaceAlias => return Ok(()),
            DeclKind::CXXRecord | DeclKind::Enum | DeclKind::ClassTemplateSpecialization => qe,
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let Some(t) = ast.decls.typedef(qe) else { return Err(rule::CONTENT) };
                match ast.types.view(ast.types.canonical(t.underlying).ty()) {
                    TypeView::Record(c) | TypeView::Enum(c) => c,
                    _ => return Err(rule::CONTENT),
                }
            }
            // A template-id: the specialization holding the member.
            DeclKind::ClassTemplate => match ast.semantic_parent(member) {
                Some(c)
                    if ast
                        .spec_info(c)
                        .is_some_and(|(_, i)| ast.first(i.template) == ast.first(qe)) =>
                {
                    c
                }
                _ => return Err(rule::CONTENT),
            },
            _ => return Err(rule::CONTENT),
        };
        let front = self.edit_front();
        let frozen = |x: DeclId| x.index() < front && !self.is_moved(x);
        let found = wref.found.unwrap_or(member);
        if ast.definition(class).is_some_and(frozen) && frozen(found) && frozen(member) {
            tally(arm::C1);
            return Ok(());
        }
        let direct = ast.semantic_parent(member).is_some_and(|p| ast.first(p) == ast.first(class));
        if ast.decls.get(class).kind() == DeclKind::CXXRecord
            && !self.in_specialization(class)
            && found == member
            && matches!(ast.decls.get(member).kind(), DeclKind::CXXRecord | DeclKind::Enum)
            && !self.in_specialization(member)
            && direct
        {
            tally(arm::C2);
            return Ok(());
        }
        Err(rule::CONTENT)
    }

    /// The tag-layout proof uses type-only lookup. Friend declarators
    /// also run their ordinary declarator-scope check.
    fn sole_tag_on_chain(&self, entity: DeclId, place: NsRef) -> bool {
        self.sole_on_chain_with(entity, place, true, Friends::Attached, true)
    }

    /// End-of-unit upper bound: no enclosing namespace may reach a
    /// competing entity. A plain tag use must retain a type; elaborated
    /// lookup ignores non-types ([basic.lookup.elab]).
    fn sole_on_chain_with(
        &self,
        entity: DeclId,
        place: NsRef,
        must_find: bool,
        friends: Friends,
        types_only: bool,
    ) -> bool {
        let ast = self.ast;
        let target = self.entity_of(NsRef::Real(entity));
        let name = ast.decls.get(entity).name();
        let mut scope = Some(place);
        let mut found_any = false;
        // A plain spelling of a namespace tag must still name a type
        // in a signature. The layout rule only concerns tag creation.
        let must_find = must_find || self.is_tag(entity);
        for _ in 0..CHAIN_BOUND {
            step(1);
            let Some(x) = scope else { return found_any || !must_find };
            match self.scope_entities(x, name, friends, types_only) {
                Some(found) if found.iter().all(|&f| f == target) => {
                    found_any |= !found.is_empty();
                }
                _ => return false,
            }
            scope = self.parent(x);
        }
        false
    }

    /// Scans written type `q` (its sugar read, not its canonical type).
    /// Returns true (unverified) when it holds an operand whose lookups
    /// have no written reference (`decltype`, `typeof(expr)`, a splice, a
    /// pack index), a placeholder (`auto`, a deduced class template), a
    /// dependent form, or a form this walk does not handle: deny by
    /// default (table B). Sets `scan.value` when it holds a value: a non-type template
    /// argument anywhere in a written template-id (a nested-name prefix
    /// included; `sizeof`, `alignof` and `noexcept` operands live there),
    /// an array bound, a `noexcept(expr)`, a bit-precise or vector width,
    /// or a class or enumeration reached without its template-id sugar
    /// that is (or is a member of) a specialization, whose arguments the
    /// written form does not show. Typedef sugar stops the walk (the
    /// typedef is checked as a name the signature writes, by its own
    /// written type). Notes in `scan.elab` the classes an unqualified
    /// elaborated-type-specifier names.
    fn written_scan(&self, q: crate::ids::QualType, depth: u32, scan: &mut Scan) -> bool {
        use crate::types::{ExcSpec, TypeView};
        let ast = self.ast;
        let types = &ast.types;
        step(1);
        if depth >= STABLE_DEPTH {
            return true;
        }
        let next = depth + 1;
        match types.view(q.ty()) {
            TypeView::Builtin(_) | TypeView::TemplateTypeParm(_) => false,
            TypeView::Typedef { decl, .. } => {
                scan.leaves.push(tripwire_canon(ast, decl));
                false
            }
            // The current instantiation of a class template (or partial
            // specialization): a dependent form, whose arguments the
            // written form does not show.
            TypeView::InjectedClassName { pattern, .. } => {
                if self.in_specialization(pattern) {
                    scan.value = true;
                }
                true
            }
            TypeView::Record(d) | TypeView::Enum(d) => {
                if self.in_specialization(d) {
                    scan.value = true;
                }
                scan.leaves.push(tripwire_canon(ast, d));
                false
            }
            TypeView::Pointer(p)
            | TypeView::LValueRef(p)
            | TypeView::RValueRef(p)
            | TypeView::IncompleteArray(p)
            | TypeView::Paren(p)
            | TypeView::ExtQual { base: p, .. }
            | TypeView::Using { underlying: p, .. }
            | TypeView::Attributed { modified: p, .. }
            | TypeView::Decayed { original: p, .. }
            | TypeView::PackExpansion { pattern: p, .. }
            | TypeView::SubstTemplateTypeParm { replacement: p, .. } => {
                self.written_scan(p, next, scan)
            }
            TypeView::ConstantArray(a) => {
                scan.value = true;
                self.written_scan(a.elem, next, scan)
            }
            TypeView::QualifiedArray { base, .. } => {
                self.written_scan(crate::ids::QualType::new(base, 0), next, scan)
            }
            TypeView::MemberPointer { pointee, class } => {
                self.written_scan(pointee, next, scan)
                    || self.written_scan(crate::ids::QualType::new(class, 0), next, scan)
            }
            TypeView::Function(p) => {
                match types.exc_spec(&p) {
                    ExcSpec::NoexceptExpr { .. } => scan.value = true,
                    ExcSpec::None
                    | ExcSpec::Nothrow
                    | ExcSpec::DynamicNone
                    | ExcSpec::NothrowAttr
                    | ExcSpec::BasicNoexcept => {}
                    _ => return true,
                }
                self.written_scan(p.ret, next, scan)
                    || types.params(&p).iter().any(|&x| self.written_scan(x, next, scan))
            }
            TypeView::Elaborated { keyword, nns, named } => {
                self.elaborated_scan(keyword, nns, named, next, scan)
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.written_template_name_scan(name, next, scan)
                    || self.written_args_scan(args, next, scan)
            }
            _ => true,
        }
    }

    /// [`View::written_scan`] over a written template name: collects NNS
    /// components and the resolved template declaration for the coverage tripwire.
    fn written_template_name_scan(
        &self,
        mut name: crate::ids::TemplateNameId,
        depth: u32,
        scan: &mut Scan,
    ) -> bool {
        use crate::types::TemplateName;
        let ast = self.ast;
        let types = &ast.types;
        for _ in 0..STABLE_DEPTH {
            step(1);
            match types.template_name_view(name) {
                TemplateName::Template(t) => {
                    scan.leaves.push(tripwire_canon(ast, t));
                    return false;
                }
                TemplateName::Qualified { nns, underlying, .. } => {
                    if self.written_nns_scan(Some(nns), depth + 1, scan) {
                        return true;
                    }
                    name = underlying;
                }
                TemplateName::Using { underlying, .. } => {
                    name = underlying;
                }
                TemplateName::TemplateTemplateParm { .. } => return false,
                _ => return true,
            }
        }
        true
    }

    /// [`View::written_scan`] over a written nested-name-specifier: collects
    /// namespace/alias components for the coverage tripwire and walks type
    /// components.
    fn written_nns_scan(&self, nns: Option<crate::ids::NnsId>, next: u32, scan: &mut Scan) -> bool {
        let ast = self.ast;
        let types = &ast.types;
        let mut cur = nns;
        for _ in 0..STABLE_DEPTH {
            step(1);
            let Some(id) = cur else { return false };
            cur = match types.nns_view(id) {
                Nns::Global => None,
                Nns::Namespace { ns, prefix } => {
                    scan.leaves.push(tripwire_canon(ast, ns));
                    prefix
                }
                Nns::NamespaceAlias { alias, prefix, .. } => {
                    scan.leaves.push(tripwire_canon(ast, alias));
                    prefix
                }
                Nns::Type { prefix, ty, .. } => {
                    if self.written_scan(ty, next, scan) {
                        return true;
                    }
                    prefix
                }
                Nns::Identifier { .. } | Nns::Splice(_) => return true,
            };
        }
        true
    }

    /// [`View::written_scan`] over a written template argument list.
    fn written_args_scan(&self, list: crate::ids::ArgListId, depth: u32, scan: &mut Scan) -> bool {
        use crate::types::ArgView;
        if depth >= STABLE_DEPTH {
            return true;
        }
        let types = &self.ast.types;
        for a in types.args(list) {
            step(1);
            let unverified = match a.view() {
                ArgView::Type(t) => self.written_scan(t, depth + 1, scan),
                ArgView::Template(tn) => self.written_template_name_scan(tn, depth + 1, scan),
                ArgView::Value { .. } | ArgView::Expr { .. } => {
                    scan.value = true;
                    false
                }
                ArgView::Null
                | ArgView::TemplateExpansion { .. }
                | ArgView::Profile(_)
                | ArgView::Pack(_) => true,
            };
            if unverified {
                return true;
            }
        }
        false
    }

    /// [`View::written_scan`] of an elaborated type: notes an unqualified
    /// elaborated-type-specifier's class in `scan.elab` (looked up as one,
    /// [basic.lookup.elab], E1), walks the type prefixes of its
    /// nested-name-specifier, then the named type.
    fn elaborated_scan(
        &self,
        keyword: crate::types::TagKeyword,
        nns: Option<crate::ids::NnsId>,
        named: crate::ids::QualType,
        next: u32,
        scan: &mut Scan,
    ) -> bool {
        use crate::types::{TagKeyword, TypeView};
        let types = &self.ast.types;
        if nns.is_none()
            && matches!(
                keyword,
                TagKeyword::Struct | TagKeyword::Class | TagKeyword::Union | TagKeyword::Enum
            )
            && let TypeView::Record(d) | TypeView::Enum(d) = types.view(named.ty())
        {
            scan.elab.push(self.ast.first(d));
        }
        if self.written_nns_scan(nns, next, scan) {
            return true;
        }
        self.written_scan(named, next, scan)
    }

    /// True when class or enumeration `d`, or a class around it, is a
    /// template specialization (its arguments are not in the written
    /// form that reached it).
    pub(crate) fn in_specialization(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let mut cur = Some(d);
        for _ in 0..CHAIN_BOUND {
            step(1);
            let Some(c) = cur else { return false };
            match ast.decls.get(c).kind() {
                DeclKind::CXXRecord | DeclKind::Enum => {}
                DeclKind::Namespace | DeclKind::TranslationUnit => return false,
                // A class template specialization (explicit or partial), a
                // function (a local class), a template pattern, a linkage
                // block or any other context: one, or not known not to be
                // one.
                _ => return true,
            }
            if ast.spec_info(c).is_some()
                || ast.partial_spec_info(c).is_some()
                || ast.described_template(c).is_some()
            {
                return true;
            }
            cur = ast.semantic_parent(c);
        }
        true
    }

    /// True when `entity` is `me`'s own declaration (including a template
    /// declaration and its described pattern).
    fn is_own_decl(ast: &Ast, entity: DeclId, me: DeclId) -> bool {
        let ent = ast.described_template(entity).unwrap_or(entity);
        ast.first(ent) == me
    }

    fn template_param_in_list(
        ast: &Ast,
        list: crate::ids::TemplateParamListId,
        target: DeclId,
        depth: u32,
    ) -> bool {
        if depth >= STABLE_DEPTH {
            return false;
        }
        let pl = ast.templates.param_list(list);
        for p in ast.lists.iter::<DeclId>(pl.params) {
            step(1);
            if p == target {
                return true;
            }
            if ast.decls.get(p).kind() == DeclKind::TemplateTemplateParm
                && let Some(inner) = ast.template_parm(p).and_then(|i| i.params)
                && Self::template_param_in_list(ast, inner, target, depth + 1)
            {
                return true;
            }
        }
        false
    }

    /// True when declaration `e`, found by a name signature `s` writes,
    /// is local to `s` wherever `s` is written: a parameter or template
    /// parameter written inside `s` (for a template `s`, including its
    /// pattern's function parameters and its own template parameter lists).
    /// Nothing else is skipped: a class an elaborated-type-specifier names or
    /// declares there is checked (E1, E2).
    fn local_to(&self, e: DeclId, s: DeclId) -> bool {
        self.local_to_with(e, s, None)
    }

    fn local_to_with(&self, e: DeclId, s: DeclId, local_tparams: Option<&HashSet<DeclId>>) -> bool {
        let ast = self.ast;
        match ast.decls.get(e).kind() {
            DeclKind::ParmVar => {
                self.declared_within(e, s)
                    || ast
                        .template_info(s)
                        .and_then(|i| i.pattern)
                        .is_some_and(|pat| self.declared_within(e, pat))
            }
            DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm => {
                if let Some(tparams) = local_tparams {
                    tparams.contains(&e) || self.declared_within(e, s)
                } else {
                    self.declared_within(e, s)
                        || ast
                            .template_info(s)
                            .is_some_and(|i| Self::template_param_in_list(ast, i.params, e, 0))
                }
            }
            _ => false,
        }
    }

    /// True when declaration `e` is written inside `s` (its lexical
    /// context chain reaches `s` before a namespace).
    fn declared_within(&self, e: DeclId, s: DeclId) -> bool {
        let ast = self.ast;
        let mut cur = ast.decls.lexical_ctx(e);
        for _ in 0..CHAIN_BOUND {
            match cur {
                Some(c) if c == s => return true,
                Some(c)
                    if matches!(
                        ast.decls.get(c).kind(),
                        DeclKind::Namespace | DeclKind::TranslationUnit
                    ) =>
                {
                    return false;
                }
                Some(c) => cur = ast.decls.lexical_ctx(c),
                None => return false,
            }
        }
        false
    }

    /// The entity `r` stands for: a namespace by its primary declaration,
    /// a shadow by its target, else the first declaration.
    fn entity_of(&self, r: NsRef) -> NsRef {
        let ast = self.ast;
        match r {
            NsRef::Real(d) if ast.decls.get(d).kind() == DeclKind::Namespace => {
                NsRef::Real(self.ns_primary(d))
            }
            NsRef::Real(d) => NsRef::Real(ast.first(ast.strip_shadow(d))),
            NsRef::New(_) => r,
        }
    }

    /// The entities ([`View::entity_of`]) named `name` that namespace `n`
    /// and every namespace its using-directives nominate (transitively,
    /// in the view) hold in the view at the end of the unit (own sets,
    /// inline sets included), or `None` when reading them meets a
    /// refusal. Cached per query; the outer query's refusal state is
    /// kept apart.
    pub(crate) fn scope_entities_with(
        &self,
        n: NsRef,
        name: DeclName,
        friends: Friends,
    ) -> Option<std::rc::Rc<Vec<NsRef>>> {
        self.scope_entities(n, name, friends, false)
    }

    fn scope_entities(
        &self,
        n: NsRef,
        name: DeclName,
        friends: Friends,
        types_only: bool,
    ) -> Option<std::rc::Rc<Vec<NsRef>>> {
        let key = (n, name, friends, types_only);
        if let Some(x) = self.scope_names.borrow().get(&key) {
            return x.clone();
        }
        let saved_fail = self.fail.take();
        let saved_unplaced = self.unplaced.replace(false);
        let saved_max = self.seen_max.get();
        let mut out: Vec<NsRef> = Vec::new();
        let mut entities: HashSet<NsRef> = HashSet::new();
        let mut seen: HashSet<NsRef> = HashSet::from([n]);
        let mut queue = vec![n];
        while let Some(x) = queue.pop() {
            step(1);
            self.own_set(
                x,
                name,
                None,
                &|d| !types_only || self.type_entry(d),
                friends,
                &mut |decl, _| {
                    let e = self.entity_of(decl);
                    if entities.insert(e) {
                        out.push(e);
                    }
                },
            );
            self.edges(x, None, &mut |y, _| {
                if seen.insert(y) {
                    queue.push(y);
                }
            });
        }
        self.unplaced.set(saved_unplaced);
        self.seen_max.set(saved_max);
        let failed = self.fail.replace(saved_fail).is_some();
        let v = if failed { None } else { Some(std::rc::Rc::new(out)) };
        self.scope_names.borrow_mut().insert(key, v.clone());
        v
    }

    /// The template (first declaration) whose explicit specialization or
    /// partial specialization `d` is, which no lookup finds by name.
    fn specialized_template(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        match ast.spec_info(d) {
            Some((_, i)) if i.kind == SpecKind::ExplicitSpecialization => Some(i.template),
            _ => ast.partial_spec_info(d).map(|(_, p)| p.template),
        }
    }

    /// True when added declaration (or using-declaration, or a friend an
    /// added class carries) `d`, bringing `sides` into namespace `t` (`d`
    /// itself, or a using-declaration's set), may conflict with, or
    /// redeclare, something `t` declares under `name` in the view
    /// ([namespace.udecl]/14, [basic.scope.scope]/4, [basic.link]/11):
    /// its own table entries (not those through an inline namespace;
    /// hidden friends included; a using-declaration's shadows as its set
    /// in the view), namespaces the view re-homes or creates in it, other
    /// `add`s to it (from any namespace: a using-declaration's set may
    /// have grown since they stood together) and the friends added
    /// classes carry into it, not `d`'s entity. Two declarations conflict
    /// unless their [`ConflictClass`]es rule it out; another added
    /// using-declaration counts by its set recomputed there, and always
    /// when `d` is a using-declaration too, or when two are added. Costs
    /// O(|sides|) for each using-declaration of `name` there (whose set
    /// is summarized in O(|set|)) and once more: the rest is a
    /// [`NameSummary`] built once per query and name.
    fn dest_conflict(
        &self,
        t: NsRef,
        name: DeclName,
        d: DeclId,
        sides: &[DeclId],
        how: Side,
    ) -> bool {
        let ast = self.ast;
        let t = self.norm(t);
        if t == NsRef::Real(self.member_home(d)) {
            return false;
        }
        let sum = self.summary(t, name);
        if sum.namespace {
            return true;
        }
        let d_using = self.using_of(d);
        let clash_one = |sum: &NameSummary, side: DeclId| {
            step(1);
            let side = ast.strip_shadow(side);
            let ent = ast.first(side);
            if how == Side::Class {
                return sum.nonclass.other_than(ent);
            }
            // A class or enumeration and a variable, function or
            // enumerator of one name coexist, the type hidden
            // ([basic.scope.hiding]/2).
            if self.plain_tag(side) {
                return sum.nonhider.other_than(ent);
            }
            let hider = self.hides_tags(side);
            let (other, any) =
                if hider { (sum.other_nontag, sum.nontag) } else { (sum.other, sum.any) };
            match self.conflict_class_at(
                side,
                Some(t),
                how == Side::Templated,
                false,
                Friends::Attached,
            ) {
                ConflictClass::Plain(variadic, params) => {
                    sum.plain.get(&(variadic, params)).is_some_and(|two| two.other_than(ent))
                        || other.other_than(ent)
                }
                ConflictClass::Template => sum.template.other_than(ent) || other.other_than(ent),
                ConflictClass::Other => any.other_than(ent),
            }
        };
        if sides.iter().any(|&s| clash_one(&sum, s)) {
            return true;
        }
        // A using-declaration's set is summarized like the table entries
        // (each member read where it stands), so that `sides` are matched
        // against it by parameter-type-list in O(|sides| + |set|).
        let set_clashes = |u: DeclId| match self.using_outcome(u, name, t) {
            UsingOutcome::Exact(found) => {
                let mut set = NameSummary::default();
                for &f in &found {
                    self.put_summary(&mut set, ast.strip_shadow(f), None, false, false);
                }
                sides.iter().any(|&s| clash_one(&set, s))
            }
            _ => true,
        };
        if sum.table_usings.iter().any(|&u| Some(u) != d_using && set_clashes(u)) {
            return true;
        }
        let others: Vec<DeclId> =
            sum.added_usings.iter().copied().filter(|&u| Some(u) != d_using).collect();
        match others.as_slice() {
            [] => false,
            // Recomputing it would check it against `d` again.
            [u] if d_using.is_none() => set_clashes(*u),
            // Two added using-declarations of one name are not compared.
            _ => true,
        }
    }

    /// True when `x` is a class or enumeration that is not a template, a
    /// template's pattern or a specialization: a variable, function,
    /// function template or enumerator of its name hides it.
    fn plain_tag(&self, x: DeclId) -> bool {
        let ast = self.ast;
        matches!(ast.decls.get(x).kind(), DeclKind::CXXRecord | DeclKind::Enum)
            && ast.described_template(x).is_none()
            && ast.spec_info(x).is_none()
            && ast.partial_spec_info(x).is_none()
    }

    /// True when `x` is a variable, function, function template or
    /// enumerator, which hides a class or enumeration of its name
    /// ([basic.scope.hiding]/2).
    fn hides_tags(&self, x: DeclId) -> bool {
        matches!(
            self.ast.decls.get(x).kind(),
            DeclKind::Var
                | DeclKind::Function
                | DeclKind::FunctionTemplate
                | DeclKind::EnumConstant
        )
    }

    /// The positions in `add` of the adds to namespace `y` (normalized),
    /// in `add` order. Indexed once per query.
    fn adds_in(&self, y: NsRef) -> &[u32] {
        self.add_by_ns
            .get_or_init(|| {
                let mut index: HashMap<NsRef, Vec<u32>> = HashMap::new();
                for (i, &(at, _)) in self.cf.add.iter().enumerate() {
                    index.entry(self.norm(at)).or_default().push(i as u32);
                }
                index
            })
            .get(&y)
            .map_or(&[][..], Vec::as_slice)
    }

    /// The adds to namespace `y` (normalized), indexed by the names a
    /// lookup in `y` must read each one for ([`HolderAdds`]), built once
    /// per query and namespace: the arms of [`View::added_entries`] act
    /// on an add only for those names (its own, a using-declaration's
    /// shadows', and the names [`View::carried_left`] may answer `true`
    /// for). An add whose carried names are not known (an unnamed
    /// variable or class, no extent or written-reference table) is read
    /// for every name.
    fn holder_adds(&self, y: NsRef) -> std::rc::Rc<HolderAdds> {
        if let Some(h) = self.holder_adds.borrow().get(&y) {
            return std::rc::Rc::clone(h);
        }
        let ast = self.ast;
        let mut h = HolderAdds::default();
        // A using-declaration is read once, through its first add (an add
        // lists each shadow; [`View::added_entries`] reads the set).
        let mut usings_seen: HashSet<DeclId> = HashSet::new();
        for &pos in self.adds_in(y) {
            step(1);
            let (_, d) = self.cf.add[pos as usize];
            if ast.decls.get(d).kind() == DeclKind::UsingDirective {
                h.dirs.push(pos);
                continue;
            }
            let mut names = Vec::new();
            match self.using_of(d) {
                Some(u) if !usings_seen.insert(u) => continue,
                Some(u) => {
                    names.push(ast.decls.get(u).name());
                    names.extend(ast.using_shadows(u).map(|sh| ast.decls.get(sh).name()));
                    step(names.len());
                }
                None if self.specialized_template(d).is_some() || self.is_holding(d) => {
                    names.push(ast.decls.get(d).name());
                }
                None => {
                    if !self.carried_names(d, &mut names, Carry::Lookup) {
                        h.every.push(pos);
                        continue;
                    }
                }
            }
            names.sort_unstable();
            names.dedup();
            for n in names {
                h.by_name.entry(n).or_default().push(pos);
            }
        }
        let h = std::rc::Rc::new(h);
        self.holder_adds.borrow_mut().insert(y, std::rc::Rc::clone(&h));
        h
    }

    /// Pushes onto `names` every name [`View::carried_left`] may answer
    /// `true` for added declaration `d` (its own; an unscoped
    /// enumeration's enumerators; the classes declared by its
    /// elaborated-type-specifiers, and those of its namespace that have
    /// no extent; the classes it names unqualified), or returns `false`
    /// when they are not known. For [`View::delta_names`] (`carry` other
    /// than [`Carry::Lookup`]), the names `d` may declare in the view
    /// instead: of the classes it names unqualified, only those an
    /// elaborated-type-specifier may declare anew in its new namespace
    /// (none for a removal).
    fn carried_names(&self, d: DeclId, names: &mut Vec<DeclName>, carry: Carry) -> bool {
        let ast = self.ast;
        let decl = ast.decls.get(d);
        names.push(decl.name());
        // An unnamed variable carries a structured binding's bindings or
        // an anonymous union's members; an unnamed class, the members.
        let unnamed = decl.name().as_ident().is_none_or(|n| ast.symbols().as_str(n).is_empty());
        match decl.kind() {
            DeclKind::Enum => {
                for r in ast.redecls_of(d) {
                    names.extend(
                        ast.members(r)
                            .filter(|&m| ast.decls.get(m).kind() == DeclKind::EnumConstant)
                            .map(|m| ast.decls.get(m).name()),
                    );
                }
            }
            DeclKind::CXXRecord | DeclKind::Var if unnamed => return false,
            _ => {}
        }
        let Some(ext) = ast.decl_extent(d) else { return false };
        if !ast.written_refs.is_on() || !ext.full.is_valid() {
            return false;
        }
        let Some(full) = self.extent_file_range(ext.full) else { return false };
        let (lo, hi) = (full.lo.to_raw(), full.hi.to_raw());
        // The classes its elaborated-type-specifiers declare
        // ([`View::tag_carriers`]): members of its lexical context
        // written inside it.
        if let Some(c) = ast.decls.lexical_ctx(d) {
            let spans = self.ctx_spans(c);
            let first = spans.rows.partition_point(|&(l, _, _)| l < lo);
            for &(_, _, m) in spans.rows[first..].iter().take_while(|&&(l, _, _)| l <= hi) {
                if m != d && self.is_tag(m) {
                    names.push(ast.decls.get(m).name());
                }
            }
        }
        let home = semantic_namespace(ast, d);
        names.extend(self.extentless_tags().iter().filter(|&&(h, _)| h == home).map(|&(_, n)| n));
        if matches!(carry, Carry::Lookup) {
            if let Some(table) = self.layout_evidence()
                && let Some((_, uses)) = self.elaborated_in(d, table)
            {
                names.extend(uses.iter().map(|u| u.name));
            }
            return true;
        }
        // Retain the signature stability test's delta-name envelope.
        let (lo, hi) = (ext.full.lo.to_raw(), ext.full.hi.to_raw());
        let refs = &ast.written_refs;
        self.with_ref_index(|index| {
            let first = index.unqual.partition_point(|&(l, _)| l < lo);
            for &(_, id) in index.unqual[first..].iter().take_while(|&&(l, _)| l <= hi) {
                if id.index() >= refs.len() {
                    return false;
                }
                let r = refs.get(id);
                if r.role == RefRole::Type
                    && let Some(e) = r.entity
                    && matches!(ast.decls.get(e).kind(), DeclKind::CXXRecord | DeclKind::Enum)
                {
                    let declares = match carry {
                        Carry::Lookup => true,
                        Carry::Removed => false,
                        Carry::AddedTo(t) => {
                            !self.added_to(t, e)
                                && !self.sees_from(NsRef::Real(semantic_namespace(ast, e)), t)
                        }
                    };
                    if declares {
                        names.push(ast.decls.get(e).name());
                    }
                }
            }
            true
        })
    }

    /// The `(namespace, name)` pairs of the classes and enumerations
    /// ([`View::is_tag`]) of the namespaces the view adds declarations
    /// from that have no extent ([`View::tag_carriers`] is `None`): every
    /// add from that namespace is read for that name. One scan of the
    /// unit's lookup-table keys, once per query that needs it.
    fn extentless_tags(&self) -> &HashSet<(DeclId, DeclName)> {
        let ast = self.ast;
        self.extentless.get_or_init(|| {
            let homes: HashSet<DeclId> = self
                .cf
                .add
                .iter()
                .chain(self.cf.remove)
                .map(|&(_, a)| semantic_namespace(ast, a))
                .collect();
            let mut out = HashSet::new();
            for (c, n) in ast.lookup.keys() {
                if !homes.contains(&c) {
                    continue;
                }
                if ast.lookup.lookup_local(c, n).iter().any(|x| {
                    self.is_tag(x)
                        && ast
                            .redecls_of(x)
                            .any(|r| self.is_tag(r) && self.tag_carriers(r).is_none())
                }) {
                    out.insert((c, n));
                }
            }
            out
        })
    }

    /// The namespaces (normalized) the view adds declaration `a` to; for a
    /// using-declaration, also those it adds one of its shadows to.
    /// Indexed once per query.
    pub(crate) fn add_namespaces_of(&self, a: DeclId) -> &[NsRef] {
        let ast = self.ast;
        self.add_ns_of
            .get_or_init(|| {
                let mut index: HashMap<DeclId, Vec<NsRef>> = HashMap::new();
                for &(at, x) in self.cf.add {
                    let at = self.norm(at);
                    index.entry(x).or_default().push(at);
                    if matches!(
                        ast.decls.get(x).kind(),
                        DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow
                    ) && let Some(u) = ast.shadow_using(x)
                    {
                        index.entry(u).or_default().push(at);
                    }
                }
                index
            })
            .get(&a)
            .map_or(&[][..], Vec::as_slice)
    }

    /// The using-declaration `a` is or stands for (a shadow's).
    fn using_of(&self, a: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        match ast.decls.get(a).kind() {
            DeclKind::Using | DeclKind::UsingEnum => Some(a),
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => ast.shadow_using(a),
            _ => None,
        }
    }

    /// Canonical parameter-type-list key `(variadic, canonical params)` of
    /// function `s`.
    pub(crate) fn fn_key(&self, s: DeclId) -> Option<(bool, Vec<crate::ids::QualType>)> {
        let types = &self.ast.types;
        let p = self.ast.decls.get(s).ty().and_then(|q| types.proto(q))?;
        Some((p.variadic(), types.params(p).iter().map(|&x| types.canonical(x)).collect()))
    }

    /// `s`'s [`ConflictClass`] with explicit [`Friends`] mode; `templated`
    /// (a friend of a templated class) is always `Other`, and so is a
    /// block-scope declaration (`block`) or a function that is not
    /// [`View::stable_function_with`].
    fn conflict_class_with(
        &self,
        s: DeclId,
        templated: bool,
        block: bool,
        friends: Friends,
    ) -> ConflictClass {
        self.conflict_class_at(s, None, templated, block, friends)
    }

    /// [`View::conflict_class`] with explicit destination `place` (when known)
    /// and [`Friends`] mode.
    pub(crate) fn conflict_class_at(
        &self,
        s: DeclId,
        place: Option<NsRef>,
        templated: bool,
        block: bool,
        friends: Friends,
    ) -> ConflictClass {
        let ast = self.ast;
        match ast.decls.get(s).kind() {
            _ if templated || block => ConflictClass::Other,
            DeclKind::Function
                if !ast.is_extern_c(s)
                    && match place {
                        Some(p) => self.stable_function_at(s, p, friends),
                        None => self.stable_function_with(s, friends),
                    } =>
            {
                match self.fn_key(s) {
                    Some((v, params)) => ConflictClass::Plain(v, params),
                    None => ConflictClass::Other,
                }
            }
            DeclKind::FunctionTemplate => ConflictClass::Template,
            _ => ConflictClass::Other,
        }
    }

    /// Puts declaration `x` (a friend of a templated class when
    /// `templated`, a block-scope declaration when `block`) into summary
    /// `sum`.
    fn put_summary(
        &self,
        sum: &mut NameSummary,
        x: DeclId,
        place: Option<NsRef>,
        templated: bool,
        block: bool,
    ) {
        let ast = self.ast;
        step(1);
        if self.is_holding(x) {
            // It moves with its binding ([dcl.struct.bind]/4).
            return;
        }
        let e = ast.first(x);
        let tag = self.plain_tag(x);
        sum.any.put(e);
        if ast.decls.get(x).kind() != DeclKind::CXXRecord {
            sum.nonclass.put(e);
        }
        if !tag {
            sum.nontag.put(e);
        }
        if !self.hides_tags(x) {
            sum.nonhider.put(e);
        }
        match self.conflict_class_at(x, place, templated, block, Friends::Attached) {
            ConflictClass::Plain(v, k) => sum.plain.entry((v, k)).or_default().put(e),
            ConflictClass::Template => sum.template.put(e),
            ConflictClass::Other => {
                sum.other.put(e);
                if !tag {
                    sum.other_nontag.put(e);
                }
            }
        }
    }

    /// The [`NameSummary`] of `name` in namespace `t` (normalized), built
    /// once per query.
    pub(crate) fn summary(&self, t: NsRef, name: DeclName) -> std::rc::Rc<NameSummary> {
        if let Some(x) = self.summaries.borrow().get(&(t, name)) {
            return std::rc::Rc::clone(x);
        }
        let ast = self.ast;
        let mut sum = NameSummary::default();
        let put = |sum: &mut NameSummary,
                   x: DeclId,
                   place: Option<NsRef>,
                   templated: bool,
                   block: bool| {
            self.put_summary(sum, x, place, templated, block);
        };
        for td in self.physical_namespaces(t) {
            for (x, flags) in ast.lookup.lookup_local(td, name).iter_with_flags() {
                if flags.contains(LookupFlags::VIA_INLINE) || self.removed(x) {
                    continue;
                }
                if self.rename_layout.is_some() && ast.decls.get(x).kind() == DeclKind::Namespace {
                    continue;
                }
                match self.using_of(x) {
                    Some(u) => {
                        if !sum.table_usings.contains(&u) {
                            sum.table_usings.push(u);
                        }
                    }
                    None => put(&mut sum, x, Some(t), false, false),
                }
            }
        }
        for &a in self.add_names().get(&(t, name)).map_or(&[][..], Vec::as_slice) {
            match self.using_of(a) {
                Some(u) => {
                    if !sum.added_usings.contains(&u) {
                        sum.added_usings.push(u);
                    }
                }
                None => put(&mut sum, a, Some(t), false, false),
            }
        }
        for fr in self.moved_friends(t, name) {
            if fr.side != Side::Specialization {
                put(&mut sum, fr.decl, Some(t), fr.side == Side::Templated, false);
            }
        }
        // Block-scope declarations bind their names in `t`
        // ([dcl.meaning.general]/3.5, [basic.link]/7): a declaration
        // brought into `t` conflicts with or redeclares them too.
        for &x in self.local_externs().get(&(t, name)).map_or(&[][..], Vec::as_slice) {
            if !self.in_remove(x) {
                put(&mut sum, x, None, self.in_templated(x), true);
            }
        }
        sum.namespace = if self.rename_layout.is_some() {
            self.renamed_namespace_child(t, name)
        } else {
            self.cf.rehome_ns.iter().any(|&(r, p)| {
                ast.decls.get(self.ns_primary(r)).name() == name && self.norm(p) == t
            }) || self
                .cf
                .new_ns
                .iter()
                .any(|n| DeclName::ident(n.name) == name && self.norm(n.parent) == t)
        };
        let sum = std::rc::Rc::new(sum);
        self.summaries.borrow_mut().insert((t, name), std::rc::Rc::clone(&sum));
        sum
    }

    /// Indexed summary of every function or function-template declaration
    /// standing in exact namespace `t` (not its inline namespace set) under
    /// `name` in the view, together with `non_fn_non_tag` and `first_using`
    /// computed in the same pass (WP-4001). Memoized per `(t, name, friends)`.
    pub(crate) fn standing_index(
        &self,
        t: NsRef,
        name: DeclName,
        friends: Friends,
    ) -> std::rc::Rc<StandingIndex> {
        if let Some(x) = self.standing_memo.borrow().get(&(t, name, friends)) {
            return std::rc::Rc::clone(x);
        }
        let mut idx = StandingIndex::default();
        let mut seen: HashSet<DeclId> = HashSet::new();
        if let NsRef::Real(td) = t {
            self.standing_table(td, name, friends, &mut seen, &mut idx);
        }
        self.standing_added(t, name, friends, &mut seen, &mut idx);
        let idx = std::rc::Rc::new(idx);
        self.standing_memo.borrow_mut().insert((t, name, friends), std::rc::Rc::clone(&idx));
        idx
    }

    /// Inserts declaration `r` with its [`ConflictClass`] into `idx`.
    fn standing_push(idx: &mut StandingIndex, r: DeclId, cc: ConflictClass) {
        match cc {
            ConflictClass::Plain(v, params) => {
                idx.by_key.entry((v, params)).or_default().push(r);
            }
            ConflictClass::Template => {
                if idx.templates.len() < 2 {
                    idx.templates.push(r);
                }
            }
            ConflictClass::Other => {
                if idx.others.len() < 2 {
                    idx.others.push(r);
                }
            }
        }
    }

    /// Kept redeclarations of functions and function templates standing in
    /// real namespace `td` under `name` (exact scope, hidden included), plus
    /// exact-scope using-declarations and non-function non-tag conflicts.
    fn standing_table(
        &self,
        td: DeclId,
        name: DeclName,
        friends: Friends,
        seen: &mut HashSet<DeclId>,
        idx: &mut StandingIndex,
    ) {
        let ast = self.ast;
        for (x, flags) in ast.lookup.lookup_local(td, name).iter_with_flags() {
            step(1);
            if flags.contains(LookupFlags::VIA_INLINE) || self.is_holding(x) {
                continue;
            }
            if let Some(u) = self.using_of(x) {
                if idx.first_using.is_none() {
                    if !self.removed(x) {
                        idx.first_using = Some(u);
                    } else if let Some(ks) = self.kept_shadow(x)
                        && let Some(ku) = self.using_of(ks)
                    {
                        idx.first_using = Some(ku);
                    }
                }
                continue;
            }
            if !matches!(ast.decls.get(x).kind(), DeclKind::Function | DeclKind::FunctionTemplate) {
                if idx.non_fn_non_tag.is_none() && !self.removed(x) && !self.plain_tag(x) {
                    idx.non_fn_non_tag = Some(x);
                }
                continue;
            }
            for r in ast.redecls_of(x) {
                step(1);
                if semantic_namespace(ast, r) != td
                    || ast.decls.get(r).misc().local_extern()
                    || ast.spec_info(r).is_some()
                {
                    continue;
                }
                let cc = if is_friend_decl(ast, r) {
                    let anc = self.anchor(r);
                    if ast.decl_qualifier(r).is_some() {
                        if self.place_of(r).is_none() || !seen.insert(r) {
                            continue;
                        }
                        if ast.decls.get(r).kind() == DeclKind::FunctionTemplate {
                            if idx.qual_templates.len() < 2 {
                                idx.qual_templates.push(r);
                            }
                        } else if self.is_moved(r)
                            || self.in_templated(r)
                            || self.in_specialization(anc)
                        {
                            if idx.qual_others.len() < 2 {
                                idx.qual_others.push(r);
                            }
                        } else {
                            match self.conflict_class_with(r, false, false, friends) {
                                ConflictClass::Plain(v, params) => {
                                    idx.qual_by_key.entry((v, params)).or_default().push(r);
                                }
                                ConflictClass::Template => {
                                    if idx.qual_templates.len() < 2 {
                                        idx.qual_templates.push(r);
                                    }
                                }
                                ConflictClass::Other => {
                                    if idx.qual_others.len() < 2 {
                                        idx.qual_others.push(r);
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    if self.in_remove(anc) || !seen.insert(r) {
                        continue;
                    }
                    if ast.decls.get(r).kind() == DeclKind::FunctionTemplate {
                        ConflictClass::Template
                    } else if self.in_templated(r) || self.in_specialization(anc) {
                        ConflictClass::Other
                    } else {
                        self.conflict_class_with(r, false, false, friends)
                    }
                } else {
                    if self.in_remove(r) || !seen.insert(r) {
                        continue;
                    }
                    self.conflict_class_with(r, false, false, friends)
                };
                Self::standing_push(idx, r, cc);
            }
        }
    }

    /// Added functions/templates, carried unqualified friends, added
    /// using-declarations, and added non-function non-tag entities standing in
    /// namespace `t` under `name`.
    fn standing_added(
        &self,
        t: NsRef,
        name: DeclName,
        friends: Friends,
        seen: &mut HashSet<DeclId>,
        idx: &mut StandingIndex,
    ) {
        let ast = self.ast;
        for &a in self.add_names().get(&(t, name)).map_or(&[][..], Vec::as_slice) {
            step(1);
            if self.is_holding(a) {
                continue;
            }
            if let Some(u) = self.using_of(a) {
                if idx.first_using.is_none() {
                    idx.first_using = Some(u);
                }
                continue;
            }
            if self.specialized_template(a).is_some() {
                continue;
            }
            if !matches!(ast.decls.get(a).kind(), DeclKind::Function | DeclKind::FunctionTemplate) {
                if idx.non_fn_non_tag.is_none() && !self.plain_tag(a) {
                    idx.non_fn_non_tag = Some(a);
                }
                continue;
            }
            if !seen.insert(a) {
                continue;
            }
            let cc = if ast.decls.get(a).kind() == DeclKind::FunctionTemplate {
                ConflictClass::Template
            } else if self.partial_move(a, friends) {
                ConflictClass::Other
            } else {
                self.conflict_class_at(a, Some(t), false, false, friends)
            };
            Self::standing_push(idx, a, cc);
        }
        for fr in self.moved_friends(t, name) {
            step(1);
            if matches!(fr.side, Side::Specialization | Side::Class) {
                continue;
            }
            let r = fr.decl;
            if !matches!(ast.decls.get(r).kind(), DeclKind::Function | DeclKind::FunctionTemplate)
                || ast.decl_qualifier(r).is_some()
                || ast.spec_info(r).is_some()
                || !seen.insert(r)
            {
                continue;
            }
            let cc = if ast.decls.get(r).kind() == DeclKind::FunctionTemplate {
                ConflictClass::Template
            } else if fr.side == Side::Templated || self.partial_move(self.anchor(r), friends) {
                ConflictClass::Other
            } else {
                self.conflict_class_at(r, Some(t), false, false, friends)
            };
            Self::standing_push(idx, r, cc);
        }
    }

    /// Checks every unqualified written reference appearing after the
    /// declarator-id of qualified friend `fd` against the declarator-scope
    /// namespaces `pushed` (`[dcl.meaning]`, WP-4001).
    ///
    /// Kiln enters `act_on_enter_declarator_scope(q_prime)` after a qualified
    /// declarator-id, pushing `pushed` above the befriending class's scope.
    /// Every unqualified name after `after_lo` (including injected-class-names
    /// and leading unqualified components of qualified names) is looked up in
    /// `pushed` first. Refuses if any namespace in `pushed` (or its inline set
    /// / transitive using-directives) holds an entity of that name other than
    /// the resolved entity `target`, or cannot be answered. When
    /// `require_n_prime_chain` is true (`as_if` replaced a different written
    /// qualifier), also verifies `target` is still found without the replaced
    /// qualifier (in an enclosing class or as the sole entity on `n_prime`'s
    /// chain).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_declarator_scope(
        &self,
        fd: DeclId,
        skip_span: Option<Span>,
        n_prime: NsRef,
        pushed: &[NsRef],
        require_n_prime_chain: bool,
        friends: Friends,
    ) -> Result<(), DeclId> {
        let ast = self.ast;
        let ext = match ast.decl_extent(fd) {
            Some(ext) if ast.written_refs.is_on() && ext.full.is_valid() => ext,
            _ => return Err(fd),
        };
        let loc_src = self.loc_source().ok_or(fd)?;
        let (exp_lo, exp_hi) = expansion_bounds(loc_src, ext.full).ok_or(fd)?;
        let start_lo = if ext.name.is_valid() {
            let nlo = loc_src.expansion_loc(ext.name.lo);
            if loc_src.is_known_file_loc(nlo)
                && !loc_src.cmp_in_tu(nlo, exp_lo).is_lt()
                && !loc_src.cmp_in_tu(nlo, exp_hi).is_gt()
            {
                nlo
            } else {
                exp_lo
            }
        } else {
            exp_lo
        };
        let refs = &ast.written_refs;
        let rows = self
            .with_coverage(loc_src, |cov| cov.rows_covering(ast, loc_src, fd, ext.full))
            .ok_or(fd)?;
        let me = ast.first(ast.described_template(fd).unwrap_or(fd));
        for (pos, id) in rows {
            step(1);
            if loc_src.cmp_in_tu(pos, start_lo).is_lt() {
                continue;
            }
            if in_skip_span(loc_src, skip_span, pos) {
                continue;
            }
            if id.index() >= refs.len() {
                return Err(fd);
            }
            let wref = refs.get(id);
            if wref.enclosing.is_some_and(|enc| {
                self.in_function_body(loc_src, enc, pos) || self.in_default_arg(loc_src, enc, pos)
            }) {
                continue;
            }
            let Some(entity) = wref.entity else {
                if wref.flags & crate::written_refs::REF_BUILTIN != 0 {
                    continue;
                }
                return Err(fd);
            };
            if Self::is_own_decl(ast, entity, me) || self.local_to(entity, fd) {
                continue;
            }
            // Only unqualified names (including injected-class-names and the
            // leading unqualified component of `X::Y`) are searched in the
            // pushed declarator-scope namespaces.
            if wref.qualifier.link() != QualLink::None {
                continue;
            }
            if require_n_prime_chain && wref.how != crate::written_refs::RefLookup::Injected {
                let Some(parent) = ast.semantic_parent(entity) else { return Err(fd) };
                let pk = ast.decls.get(parent).kind();
                if !matches!(pk, DeclKind::Namespace | DeclKind::TranslationUnit)
                    && !ast.is_transparent(parent)
                {
                    if !wref
                        .enclosing
                        .is_some_and(|enc| self.declared_within(enc, parent) || enc == parent)
                    {
                        return Err(fd);
                    }
                } else if !self.sole_on_chain_with(entity, n_prime, true, friends, false) {
                    return Err(fd);
                }
            }
            let ref_name = ast.decls.get(wref.found.unwrap_or(entity)).name();
            let target = self.entity_of(NsRef::Real(entity));
            for &p in pushed {
                step(1);
                let Some(found) = self.scope_entities_with(p, ref_name, friends) else {
                    return Err(fd);
                };
                if found.iter().any(|&e| e != target) {
                    return Err(fd);
                }
            }
        }
        Ok(())
    }

    /// The first declaration enclosing a moved block-scope extern of `name`
    /// that moves into `ns`, if any. Built once per view.
    pub(crate) fn moved_block_extern_in(&self, ns: NsRef, name: DeclName) -> Option<DeclId> {
        let ast = self.ast;
        if self.cf.add.is_empty() {
            return None;
        }
        let map = self.moved_block_externs.get_or_init(|| {
            let mut out: HashMap<(NsRef, DeclName), DeclId> = HashMap::new();
            for (&(_, n), xs) in self.local_externs() {
                step(1);
                for &x in xs {
                    let mut cur = ast.decls.lexical_ctx(x);
                    for _ in 0..CHAIN_BOUND {
                        step(1);
                        let Some(c) = cur else { break };
                        if matches!(
                            ast.decls.get(c).kind(),
                            DeclKind::Namespace | DeclKind::TranslationUnit
                        ) {
                            break;
                        }
                        for &dest in self.add_namespaces_of(c) {
                            out.entry((dest, n)).or_insert(c);
                        }
                        cur = ast.decls.lexical_ctx(c);
                    }
                }
            }
            out
        });
        map.get(&(ns, name)).copied()
    }

    /// Refuses when a declaration the view adds contains a block-scope
    /// function or `extern` variable declaration named `name`: it binds
    /// the name in the declaration's new namespace
    /// ([dcl.meaning.general]/3.5, [basic.link]/7), which the view does
    /// not check against what is declared there. One pass over the
    /// block-scope declarations of the unit ([`View::local_externs`]).
    fn moved_block_externs(&self, name: DeclName) {
        let ast = self.ast;
        if self.cf.add.is_empty() {
            return;
        }
        for (&(_, n), xs) in self.local_externs() {
            step(1);
            if n != name {
                continue;
            }
            for &x in xs {
                let mut cur = ast.decls.lexical_ctx(x);
                for _ in 0..CHAIN_BOUND {
                    step(1);
                    let Some(c) = cur else { break };
                    if matches!(
                        ast.decls.get(c).kind(),
                        DeclKind::Namespace | DeclKind::TranslationUnit
                    ) {
                        break;
                    }
                    if !self.add_namespaces_of(c).is_empty() {
                        self.refuse(NsViewError::Unanswerable(c));
                        return;
                    }
                    cur = ast.decls.lexical_ctx(c);
                }
            }
        }
    }

    /// The block-scope function and `extern` variable declarations of the
    /// unit ([`Ast::is_block_scope_extern`]), by `(innermost enclosing
    /// namespace, name)`: one scan of the declarations, on the first
    /// conflict test of the query.
    pub(crate) fn local_externs(&self) -> &HashMap<(NsRef, DeclName), Vec<DeclId>> {
        let ast = self.ast;
        self.local_externs.get_or_init(|| {
            let mut index: HashMap<(NsRef, DeclName), Vec<DeclId>> = HashMap::new();
            for k in 1..ast.decls.next_id().index() {
                let d = DeclId::new(k);
                if !matches!(ast.decls.get(d).kind(), DeclKind::Function | DeclKind::Var)
                    || !ast.is_block_scope_extern(d)
                {
                    continue;
                }
                let mut cur = ast.decls.get(d).ctx();
                for _ in 0..CHAIN_BOUND {
                    let Some(c) = cur else { break };
                    if matches!(
                        ast.decls.get(c).kind(),
                        DeclKind::Namespace | DeclKind::TranslationUnit
                    ) {
                        let ns = NsRef::Real(ast.primary_context(c));
                        index.entry((ns, ast.decls.get(d).name())).or_default().push(d);
                        break;
                    }
                    cur = ast.decls.get(c).ctx();
                }
            }
            index
        })
    }

    /// True when declaration `d` is inside a templated entity (a
    /// template's pattern, a partial specialization): its types may be
    /// dependent.
    pub(crate) fn in_templated(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let mut cur = ast.decls.get(d).ctx();
        for _ in 0..CHAIN_BOUND {
            let Some(c) = cur else { return false };
            let k = ast.decls.get(c).kind();
            if matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit) {
                return false;
            }
            if ast.described_template(c).is_some()
                || ast.partial_spec_info(c).is_some()
                || matches!(
                    k,
                    DeclKind::ClassTemplatePartialSpecialization
                        | DeclKind::VarTemplatePartialSpecialization
                )
            {
                return true;
            }
            cur = ast.decls.get(c).ctx();
        }
        true
    }

    /// The `add`s that are not using-directives, by `(namespace
    /// normalized, name)` ([`View::add_names`]).
    fn add_names(&self) -> &HashMap<(NsRef, DeclName), Vec<DeclId>> {
        let ast = self.ast;
        self.add_names.get_or_init(|| {
            let mut index: HashMap<(NsRef, DeclName), Vec<DeclId>> = HashMap::new();
            // A using-declaration under its first add per namespace (an
            // add lists each shadow).
            let mut usings_seen: HashSet<(NsRef, DeclId)> = HashSet::new();
            for &(at, a) in self.cf.add {
                let at = self.norm(at);
                let mut names = Vec::new();
                match self.using_of(a) {
                    Some(u) if !usings_seen.insert((at, u)) => {}
                    Some(u) => {
                        names.push(ast.decls.get(u).name());
                        names.extend(ast.using_shadows(u).map(|sh| ast.decls.get(sh).name()));
                    }
                    None if ast.decls.get(a).kind() == DeclKind::UsingDirective => {}
                    None => names.push(ast.decls.get(a).name()),
                }
                names.sort_unstable();
                names.dedup();
                for n in names {
                    index.entry((at, n)).or_default().push(a);
                }
            }
            index
        })
    }

    /// The friends named `name` that the classes added to namespace `t`
    /// (normalized) carry there ([`View::friends`]).
    fn moved_friends(&self, t: NsRef, name: DeclName) -> Vec<MovedFriend> {
        self.friends().by_name.get(&(t, name)).cloned().unwrap_or_default()
    }

    /// The walk of the classes the view adds, once per query: each added
    /// class (a class template's pattern, a partial specialization)
    /// through every declaration of it, and of each class and class
    /// template nested in it (one defined outside its class included), at
    /// most [`NEST_BOUND`] deep. It indexes the friends each carries into
    /// its new namespace ([`View::index_friend`]), the destinations of
    /// classes it cannot read whole, and the classes with a member
    /// declared outside the class ([`View::declared_outside`]). Linear in
    /// the declarations of the added classes.
    pub(crate) fn friends(&self) -> &FriendIndex {
        let ast = self.ast;
        self.friend_index.get_or_init(|| {
            let mut x = FriendIndex::default();
            for &(at, a) in self.cf.add {
                let templated = match ast.decls.get(a).kind() {
                    DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => false,
                    DeclKind::ClassTemplate | DeclKind::ClassTemplatePartialSpecialization => true,
                    _ => continue,
                };
                let at = self.norm(at);
                let mut seen: HashSet<DeclId> = HashSet::new();
                let mut stack = vec![(a, templated, 0u32)];
                while let Some((c, templated, depth)) = stack.pop() {
                    if !seen.insert(ast.first(c)) {
                        continue;
                    }
                    for body in self.class_bodies(c) {
                        for m in ast.members(body) {
                            let md = ast.decls.get(m);
                            if md.has(DeclFlags::IMPLICIT) {
                                continue;
                            }
                            let nested = match md.kind() {
                                DeclKind::Friend => {
                                    self.index_friend(&mut x, m, at, a, templated);
                                    continue;
                                }
                                _ if is_friend_decl(ast, m) => continue,
                                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                                    Some(templated)
                                }
                                DeclKind::ClassTemplate
                                | DeclKind::ClassTemplatePartialSpecialization => Some(true),
                                _ => None,
                            };
                            if self.declared_outside(m) {
                                x.out_of_line.insert(a);
                            }
                            match nested {
                                Some(_) if depth >= NEST_BOUND => {
                                    x.unread.entry(at).or_insert(a);
                                }
                                Some(t) => stack.push((m, t, depth + 1)),
                                None => {}
                            }
                        }
                    }
                }
            }
            x
        })
    }

    /// The declarations whose member lists make up class (or class
    /// template, or partial specialization) `c`: every declaration of it
    /// (of each declaration's pattern, for a class template).
    fn class_bodies(&self, c: DeclId) -> Vec<DeclId> {
        let ast = self.ast;
        let mut out: Vec<DeclId> = Vec::new();
        for r in ast.redecls_of(c) {
            let rec = match ast.decls.get(r).kind() {
                DeclKind::ClassTemplate => ast.template_info(r).and_then(|i| i.pattern),
                _ => Some(r),
            };
            for b in rec.into_iter().flat_map(|p| ast.redecls_of(p)) {
                if !out.contains(&b) {
                    out.push(b);
                }
            }
        }
        out
    }

    /// True when member `m` (or its template's pattern) has a declaration
    /// outside its class: an out-of-line definition in a namespace
    /// (`void C::m() {}`, `struct C::D {};`, `int C::v;`), which a move
    /// of the class leaves behind ill-formed ([class.mfct]/2,
    /// [class.nest]/3, [class.static.data]/3; the view cannot move it,
    /// as a class member).
    fn declared_outside(&self, m: DeclId) -> bool {
        let ast = self.ast;
        let outside = |r: DeclId| {
            ast.decls.lexical_ctx(r).is_some_and(|c| {
                matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::Namespace
                        | DeclKind::TranslationUnit
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                )
            })
        };
        ast.redecls_of(m).any(outside)
            || ast
                .template_info(m)
                .and_then(|i| i.pattern)
                .is_some_and(|p| ast.redecls_of(p).any(outside))
    }

    /// Indexes `Friend` member `m` of (a class nested in) added class `a`,
    /// in a templated class when `templated`, moved to `at`
    /// ([namespace.memdef]/3: an unqualified friend is looked up in, or
    /// declares a member of, the innermost enclosing namespace, which
    /// moves with the class):
    /// - a friend function or function template of `a`'s namespace (a
    ///   qualified friend naming it too, an over-refusal), by its
    ///   [`ConflictClass`] ([`Side::Templated`] in a templated class);
    /// - one named by an unqualified template-id, or read from a module
    ///   image (whose written form is not carried): [`Side::Specialization`];
    /// - an unqualified `friend class-key identifier` naming a class of a
    ///   namespace (not one found in the class's scope: `a`, a class
    ///   enclosing the friend, or a base's member), or declaring one:
    ///   [`Side::Class`]; one naming a specialization by an unqualified
    ///   template-id: [`Side::Specialization`] under the template's name;
    ///   one the walk cannot name makes `at` unread.
    fn index_friend(&self, x: &mut FriendIndex, m: DeclId, at: NsRef, a: DeclId, templated: bool) {
        use crate::decl::FriendTarget;
        use crate::friend_form::FriendFormAnswer;
        use crate::types::{TemplateName, TypeView};
        let ast = self.ast;
        let mut push = |d: DeclId, side: Side| {
            let name = ast.decls.get(d).name();
            x.by_name.entry((at, name)).or_default().push(MovedFriend { decl: d, side });
        };
        match ast.decls.friend_target(m) {
            FriendTarget::Decl(fd) => {
                let spec = match ast.friend_form(m) {
                    FriendFormAnswer::Row(v) => v.args().is_some() && v.qualifier().is_none(),
                    FriendFormAnswer::None => false,
                    FriendFormAnswer::NotCarried => true,
                };
                if spec {
                    push(fd, Side::Specialization);
                } else if ast.decl_qualifier(fd).is_some()
                    && matches!(
                        ast.decls.get(fd).kind(),
                        DeclKind::Function | DeclKind::FunctionTemplate
                    )
                {
                    let name = ast.decls.get(fd).name();
                    x.moved_qual_by_name.entry(name).or_default().push(fd);
                } else if semantic_namespace(ast, fd) == semantic_namespace(ast, a) {
                    push(fd, if templated { Side::Templated } else { Side::Decl });
                }
            }
            FriendTarget::Type { ty, owned_tag } => {
                // `friend T;` (looked up as any name in the class) or a
                // qualified name is not looked up in the namespace.
                let TypeView::Elaborated { nns: None, named, .. } = ast.types.view(ty.ty()) else {
                    if let Some(o) = owned_tag {
                        push(o, Side::Class);
                    }
                    return;
                };
                // Found in a class scope: `a` itself (its injected name),
                // or a member of an enclosing class or of a base.
                let own = [ast.first(a), self.class_pattern(a)];
                let in_scope = |r: DeclId| {
                    own.contains(&ast.first(r))
                        || ast.semantic_parent(r).is_some_and(|p| {
                            !matches!(
                                ast.decls.get(p).kind(),
                                DeclKind::Namespace | DeclKind::TranslationUnit
                            )
                        })
                };
                match ast.types.view(named.ty()) {
                    TypeView::Record(r) | TypeView::Enum(r) => {
                        if !in_scope(r) {
                            push(ast.first(r), Side::Class);
                        }
                    }
                    TypeView::InjectedClassName { .. } => {}
                    TypeView::TemplateSpecialization { name, .. } => {
                        match ast.types.template_name_view(name) {
                            TemplateName::Template(t) => {
                                if !in_scope(t) {
                                    push(t, Side::Specialization);
                                }
                            }
                            TemplateName::Qualified { .. } => {}
                            _ => {
                                x.unread.entry(at).or_insert(a);
                            }
                        }
                    }
                    _ => {
                        x.unread.entry(at).or_insert(a);
                    }
                }
            }
        }
    }

    /// The pattern of class template `a` (first declaration), or `a`'s
    /// first declaration.
    fn class_pattern(&self, a: DeclId) -> DeclId {
        let ast = self.ast;
        ast.first(ast.template_info(a).and_then(|i| i.pattern).unwrap_or(a))
    }

    /// The declaration to report for table entry `d` (not removed): `d`,
    /// or, when the view removes `d` itself, the latest ordinary
    /// declaration of its entity left in its namespace.
    fn present(&self, d: DeclId) -> DeclId {
        if !self.in_remove(d) {
            return d;
        }
        let home = semantic_namespace(self.ast, d);
        self.ast.redecls_of(d).find(|&r| self.ordinary_in(r, home)).unwrap_or(d)
    }

    /// Calls `f(item, held)` for each declaration namespace `x` holds
    /// under `name` in the view (before `limit` when there is one),
    /// `accept`ed ones only: its table entries (inline namespace set
    /// included, `ADL_ONLY` and absent entries skipped) in table order;
    /// with a changed layout, the entries of namespaces moved into its
    /// inline set, re-homed and new namespaces named `name`; then the
    /// `add`s for `x` or its inline set, in `add` order. A
    /// using-declaration is reported as what it brings in.
    #[allow(clippy::too_many_arguments)]
    fn own_set(
        &self,
        x: NsRef,
        name: DeclName,
        limit: Option<LookupLimit>,
        accept: &dyn Fn(NsRef) -> bool,
        friends: Friends,
        f: &mut dyn FnMut(NsRef, NsHeld),
    ) {
        let ast = self.ast;
        step(1);
        let usings: RefCell<Vec<DeclId>> = RefCell::default();
        if self.rename_layout.is_some() {
            self.renamed_own_set(self.norm(x), name, limit, accept, f);
            self.added_entries(self.norm(x), name, limit, &usings, accept, friends, f);
            return;
        }
        if let NsRef::Real(xd) = x {
            if !self.cf.is_empty() {
                self.check_regrouping(xd, name, limit);
            }
            for (d, flags) in ast.lookup.lookup_local(xd, name).iter_with_flags() {
                if flags.contains(LookupFlags::ADL_ONLY) {
                    continue;
                }
                if !self.cf.is_empty() && self.carried_apart(d) {
                    self.refuse(NsViewError::Unanswerable(d));
                    continue;
                }
                let d = if !self.cf.is_empty() && self.removed(d) {
                    // The table keeps one shadow per entity: another
                    // using-declaration's (`using ::g; using ::g;`) is
                    // left.
                    match self.kept_shadow(d) {
                        Some(s) => s,
                        None => continue,
                    }
                } else {
                    d
                };
                let home = NsRef::Real(semantic_namespace(ast, d));
                let held = if flags.contains(LookupFlags::VIA_INLINE) {
                    if self.layout && self.holds(home, x).is_none() {
                        continue;
                    }
                    NsHeld::Inline { via: home }
                } else {
                    NsHeld::Own
                };
                if !self.visible(d, limit) {
                    continue;
                }
                let d = if self.cf.is_empty() { d } else { self.present(d) };
                self.entry(d, held, home, name, &usings, accept, f);
            }
        }
        if self.layout {
            self.layout_entries(x, name, limit, &usings, accept, f);
        }
        self.added_entries(x, name, limit, &usings, accept, friends, f);
    }

    /// Refuses when the view may regroup the functions `xd`'s table holds
    /// under `name` into entities: with two or more declarations of them
    /// left in the view (before `limit` when supplied; redeclarations
    /// included; not with C language linkage), each must be [`View::stable`]
    /// where it stands, else a changed name in one signature (`void f(W<int>);
    /// void f(decltype(W(0)));` with a `W` added before them) can split an
    /// entity or merge two. What is added is checked against them by
    /// [`View::dest_conflict`]. Memoized per `(namespace, name, limit)`.
    fn check_regrouping(&self, xd: DeclId, name: DeclName, limit: Option<LookupLimit>) {
        let key = (xd, name, limit);
        if let Some(&err) = self.regroup_memo.borrow().get(&key) {
            if let Some(e) = err {
                self.refuse(e);
            }
            return;
        }
        let saved_fail = self.fail.take();
        let refusal = self.regrouping_refusal(xd, name, limit);
        let inner_fail = self.fail.replace(saved_fail);
        let err = inner_fail.or_else(|| refusal.map(NsViewError::Unanswerable));
        self.regroup_memo.borrow_mut().insert(key, err);
        if let Some(e) = err {
            self.refuse(e);
        }
    }

    /// [`View::check_regrouping`]'s answer: the first declaration that is
    /// not stable where it stands, when there are two or more before `limit`.
    fn regrouping_refusal(
        &self,
        xd: DeclId,
        name: DeclName,
        limit: Option<LookupLimit>,
    ) -> Option<DeclId> {
        let ast = self.ast;
        let mut decls: Vec<DeclId> = Vec::new();
        for (d, flags) in ast.lookup.lookup_local(xd, name).iter_with_flags() {
            step(1);
            if flags.contains(LookupFlags::ADL_ONLY)
                || !matches!(
                    ast.decls.get(d).kind(),
                    DeclKind::Function | DeclKind::FunctionTemplate
                )
                || ast.is_extern_c(d)
            {
                continue;
            }
            let home = semantic_namespace(ast, d);
            if flags.contains(LookupFlags::VIA_INLINE)
                && self.layout
                && self.holds(NsRef::Real(home), NsRef::Real(xd)).is_none()
            {
                continue;
            }
            decls.extend(ast.redecls_of(d).filter(|&r| {
                step(1);
                self.ordinary_in(r, home) && limit.is_none_or(|l| self.before_limit(r, l))
            }));
        }
        if decls.len() < 2 {
            return None;
        }
        decls.into_iter().find(|&r| !self.place_of(r).is_some_and(|p| self.stable(r, p)))
    }

    /// Reports table entry (or added declaration) `d` of namespace
    /// `holder`, held as `held`; a shadow stands for its using-declaration
    /// (reported once per query, through `usings`).
    #[allow(clippy::too_many_arguments)]
    fn entry(
        &self,
        d: DeclId,
        held: NsHeld,
        holder: NsRef,
        name: DeclName,
        usings: &RefCell<Vec<DeclId>>,
        accept: &dyn Fn(NsRef) -> bool,
        f: &mut dyn FnMut(NsRef, NsHeld),
    ) {
        let ast = self.ast;
        match ast.decls.get(d).kind() {
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                let u = ast.shadow_using(d);
                if self.cf.is_empty() || u.is_none() {
                    let set = if self.cf.is_empty() {
                        NsUsingSet::Unit
                    } else {
                        NsUsingSet::NotRecomputed
                    };
                    let item = NsRef::Real(self.present(ast.strip_shadow(d)));
                    let how = NsUsing { using_decl: u, shadow: Some(d), at: holder, set };
                    if accept(item) {
                        f(item, NsHeld::UsingDecl(how));
                    }
                } else if let Some(u) = u
                    && !usings.borrow().contains(&u)
                {
                    usings.borrow_mut().push(u);
                    self.using_set(u, name, holder, accept, f);
                }
            }
            _ => {
                if accept(NsRef::Real(d)) {
                    f(NsRef::Real(d), held);
                }
            }
        }
    }

    /// The part of `x`'s own set that only a view changing the namespace
    /// tree has: entries of real namespaces moved into its inline set, and
    /// re-homed and new namespaces named `name`.
    #[allow(clippy::too_many_arguments)]
    fn layout_entries(
        &self,
        x: NsRef,
        name: DeclName,
        limit: Option<LookupLimit>,
        usings: &RefCell<Vec<DeclId>>,
        accept: &dyn Fn(NsRef) -> bool,
        f: &mut dyn FnMut(NsRef, NsHeld),
    ) {
        let ast = self.ast;
        for y in self.inline_set(x) {
            let NsRef::Real(yd) = y else { continue };
            if let NsRef::Real(xd) = x
                && inline_member_of(ast, yd, xd)
            {
                // Already in `x`'s table as `VIA_INLINE` entries.
                continue;
            }
            for (d, flags) in ast.lookup.lookup_local(yd, name).iter_with_flags() {
                if flags.contains(LookupFlags::VIA_INLINE) || flags.contains(LookupFlags::ADL_ONLY)
                {
                    continue;
                }
                if self.carried_apart(d) {
                    self.refuse(NsViewError::Unanswerable(d));
                    continue;
                }
                if !self.removed(d) && self.visible(d, limit) {
                    let d = self.present(d);
                    self.entry(d, NsHeld::Inline { via: y }, y, name, usings, accept, f);
                }
            }
        }
        for &(r, p) in self.cf.rehome_ns {
            let r = self.ns_primary(r);
            let p = self.norm(p);
            if ast.decls.get(r).name() == name
                && self.parent(NsRef::Real(r)) == Some(p)
                && let Some(held) = self.holds(p, x)
                && self.rehome_before(r, limit)
                && self.visible(r, limit)
            {
                let item = NsRef::Real(ast.latest(r));
                if accept(item) {
                    f(item, held);
                }
            }
        }
        for (i, n) in self.cf.new_ns.iter().enumerate() {
            if DeclName::ident(n.name) == name
                && let Some(held) = self.holds(self.norm(n.parent), x)
            {
                let item = NsRef::New(i as u32);
                if accept(item) && self.new_ns_before(item, limit) {
                    f(item, held);
                }
            }
        }
    }

    /// The `add`s for `x` or its inline set, in `add` order (only those
    /// namespaces' adds are read). A friend an added class carries there
    /// that may conflict with a declaration of `name` refuses the lookup
    /// ([`View::moved_friends`]; it is not found, being a friend).
    #[allow(clippy::too_many_arguments)]
    fn added_entries(
        &self,
        x: NsRef,
        name: DeclName,
        limit: Option<LookupLimit>,
        usings: &RefCell<Vec<DeclId>>,
        accept: &dyn Fn(NsRef) -> bool,
        friends: Friends,
        f: &mut dyn FnMut(NsRef, NsHeld),
    ) {
        let ast = self.ast;
        if self.cf.add.is_empty() {
            return;
        }
        let mut positions: Vec<u32> = Vec::new();
        for holder in std::iter::once(x).chain(self.inline_set(x)) {
            let adds = self.holder_adds(holder);
            positions.extend_from_slice(adds.by_name.get(&name).map_or(&[][..], Vec::as_slice));
            positions.extend_from_slice(&adds.every);
            if let Some(&c) = self.friends().unread.get(&holder) {
                self.refuse(NsViewError::Unanswerable(c));
            }
            for fr in self.moved_friends(holder, name) {
                if fr.side == Side::Specialization
                    || (self.dest_conflict(holder, name, fr.decl, &[fr.decl], fr.side)
                        && !self.harmless_friend_redecl(holder, name, fr))
                {
                    self.refuse(NsViewError::Unanswerable(fr.decl));
                }
            }
        }
        positions.sort_unstable();
        positions.dedup();
        step(positions.len());
        // The using-declarations already read (an add lists each shadow).
        let mut uds: HashSet<DeclId> = HashSet::new();
        let member_owner = match limit {
            Some(LookupLimit::Site(site)) => site.member_owner,
            _ => None,
        };
        for pos in positions {
            let (t, d) = self.cf.add[pos as usize];
            let t = self.norm(t);
            let Some(held) = self.holds(t, x) else { continue };
            let kind = ast.decls.get(d).kind();
            let using = match kind {
                DeclKind::Using | DeclKind::UsingEnum => Some(d),
                DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => ast.shadow_using(d),
                _ => None,
            };
            let spec_of = self.specialized_template(d);
            match (kind, using) {
                (DeclKind::UsingDirective, _) => {}
                // Found only through its template: answered when the
                // template moves with it (its declarations to `t`).
                (_, None) if let Some(tp) = spec_of => {
                    if ast.decls.get(d).name() == name && !self.added_to(t, tp) {
                        self.refuse(NsViewError::Unanswerable(d));
                    }
                }
                (_, Some(ud)) if !uds.insert(ud) => {}
                (_, Some(ud)) => {
                    let named = ast.decls.get(ud).name() == name
                        || ast.using_shadows(ud).any(|s| {
                            step(1);
                            ast.decls.get(s).name() == name
                        });
                    if named {
                        if self.added_before(ud, limit) {
                            if !usings.borrow().contains(&ud) {
                                usings.borrow_mut().push(ud);
                                self.using_set(ud, name, t, accept, f);
                            }
                        } else {
                            self.check_added_using_conflict(ud, name, t);
                        }
                    }
                }
                // Not in any table: it moves with its binding.
                _ if self.is_holding(d) => {}
                _ if self.carried_left(d, name, t) => {
                    self.refuse(NsViewError::Unanswerable(d));
                }
                _ if ast.decls.get(d).name() != name => {}
                _ if let Some(r) = self.added_regroup(d, t) => {
                    self.refuse(NsViewError::Unanswerable(r));
                }
                _ if self.dest_conflict(t, name, d, &[d], Side::Decl) => {
                    self.refuse(NsViewError::Unanswerable(d));
                }
                _ if is_default_arg_decl_kind(kind)
                    && !self.check_entity_defaults(self.default_arg_scope(t, d), ast.first(d)) => {}
                _ if !self.added_before(d, limit) => {}
                _ if self.partial_move_with_owner(d, friends, member_owner, false) => {
                    self.refuse(NsViewError::Unanswerable(d));
                }
                _ => self.entry(d, held, t, name, usings, accept, f),
            }
        }
    }

    /// Checks whether an added `using`-declaration `ud` (for `name` in `t`)
    /// is ill-formed or conflicts with declarations in `t` even when `ud` is
    /// pasted after the queried site (WP-4726).
    fn check_added_using_conflict(&self, ud: DeclId, name: DeclName, t: NsRef) {
        match self.using_outcome(ud, name, t) {
            UsingOutcome::IllFormed(w) => self.refuse(NsViewError::UsingNamesNothing(w)),
            UsingOutcome::Exact(found) => {
                if self.dest_conflict(t, name, ud, &found, Side::Decl) {
                    self.refuse(NsViewError::Unanswerable(ud));
                }
            }
            UsingOutcome::NotExact => {
                let sum = self.summary(t, name);
                if sum.namespace
                    || sum.any.0[0].is_some()
                    || !sum.table_usings.is_empty()
                    || sum.added_usings.iter().any(|&u| u != ud)
                {
                    self.refuse(NsViewError::Unanswerable(ud));
                }
            }
        }
    }

    /// True when moved/added unqualified friend `fr` in namespace `t` is a
    /// provably harmless non-defining friend redeclaration of a single kept
    /// external-linkage non-`extern "C"` function entity in `t` with identical
    /// canonical signature, return type, exception specification, and
    /// `constexpr`/`consteval` kind (WP-4726, `[class.friend]`, `[basic.link]`).
    fn harmless_friend_redecl(&self, t: NsRef, name: DeclName, fr: MovedFriend) -> bool {
        let ast = self.ast;
        if fr.side != Side::Decl {
            return false;
        }
        let NsRef::Real(_) = t else { return false };
        let d = fr.decl;
        if ast.decls.get(d).kind() != DeclKind::Function
            || ast.described_template(d).is_some()
            || ast.spec_info(d).is_some()
            || ast.decl_qualifier(d).is_some()
            || ast.is_extern_c(d)
            || ast.modules.owner(d).unit != 0
            || in_export_decl(ast, d)
            || ast.templates.trailing_requires.get(d).is_some()
        {
            return false;
        }
        let Some(fr_fn) = ast.decls.function(d) else { return false };
        if fr_fn.body.is_some()
            || fr_fn.spec.is_deleted()
            || fr_fn.spec.defaulted() != Defaulted::No
            || fr_fn.spec.is_inline()
            || fr_fn.spec.storage() == FnStorage::Static
            || fr_fn.spec.return_deduced()
            || fr_fn.spec.has_contracts()
            || fr_fn.spec.escalated()
            || fn_has_default_arg(ast, fr_fn)
            || ast.lists.iter::<crate::ids::AttrId>(ast.attrs.of_decl(d)).next().is_some()
        {
            return false;
        }
        let Some((fr_v, fr_params)) = self.fn_key(d) else { return false };
        let Some(fr_proto) = ast.decls.get(d).ty().and_then(|q| ast.types.proto(q)) else {
            return false;
        };
        let fr_exc = ast.types.exc_spec(fr_proto);
        if !matches!(
            fr_exc,
            ExcSpec::None
                | ExcSpec::BasicNoexcept
                | ExcSpec::Nothrow
                | ExcSpec::DynamicNone
                | ExcSpec::NothrowAttr
        ) {
            return false;
        }
        let stable_opts = StableOpts { include_return: true, ..StableOpts::LOOKUP };
        let sum = self.summary(t, name);
        if self.stable_result(d, t, stable_opts).is_err()
            || sum.namespace
            || !sum.table_usings.is_empty()
            || !sum.added_usings.is_empty()
            || sum.other_nontag.0[0].is_some()
            || self
                .local_externs()
                .get(&(t, name))
                .is_some_and(|v| v.iter().any(|&x| !self.in_remove(x)))
        {
            return false;
        }
        let fr_ent = ast.first(d);
        for &a in self.add_names().get(&(t, name)).map_or(&[][..], Vec::as_slice) {
            if self.is_holding(a) || self.using_of(a).is_some() {
                continue;
            }
            if let ConflictClass::Plain(av, ap) =
                self.conflict_class_at(a, Some(t), false, false, Friends::Attached)
                && av == fr_v
                && ap == fr_params
                && ast.first(a) != fr_ent
            {
                return false;
            }
        }
        let mut matched: Option<DeclId> = None;
        for td in self.physical_namespaces(t) {
            for (x, flags) in ast.lookup.lookup_local(td, name).iter_with_flags() {
                if flags.contains(LookupFlags::VIA_INLINE)
                    || self.removed(x)
                    || self.using_of(x).is_some()
                    || self.is_holding(x)
                {
                    continue;
                }
                if let ConflictClass::Plain(xv, xp) =
                    self.conflict_class_at(x, Some(t), false, false, Friends::Attached)
                    && xv == fr_v
                    && xp == fr_params
                {
                    let ent = ast.first(x);
                    if matched.is_some_and(|prev| prev != ent) {
                        return false;
                    }
                    matched = Some(ent);
                }
            }
        }
        let Some(ent) = matched else { return false };
        self.friend_redecl_matches_kept(t, ent, d, stable_opts)
    }

    /// Checks that every kept redeclaration of `ent` in `t` is compatible with
    /// harmless friend redeclaration `fr_decl` (WP-4726, WP-4770).
    fn friend_redecl_matches_kept(
        &self,
        t: NsRef,
        ent: DeclId,
        fr_decl: DeclId,
        stable_opts: StableOpts,
    ) -> bool {
        let ast = self.ast;
        let Some(fr_fn) = ast.decls.function(fr_decl) else { return false };
        let Some(fr_proto) = ast.decls.get(fr_decl).ty().and_then(|q| ast.types.proto(q)) else {
            return false;
        };
        let fr_ret = ast.types.canonical(fr_proto.ret());
        let fr_exc = ast.types.exc_spec(fr_proto);
        let fr_info = fr_proto.info();
        let mut saw_kept = false;
        for r in ast.redecls_of(ent) {
            if self.in_remove(r) {
                continue;
            }
            saw_kept = true;
            if ast.decls.get(r).kind() != DeclKind::Function
                || ast.described_template(r).is_some()
                || ast.spec_info(r).is_some()
                || ast.is_extern_c(r)
                || ast.decls.get(r).misc().local_extern()
                || ast.modules.owner(r).unit != 0
                || in_export_decl(ast, r)
                || ast.templates.trailing_requires.get(r).is_some()
            {
                return false;
            }
            let Some(r_fn) = ast.decls.function(r) else { return false };
            // [dcl.fct.default]/4 (WP-4770): a friend declaration specifying a
            // default argument must be the only declaration of its function.
            if r_fn.spec.storage() == FnStorage::Static
                || r_fn.spec.is_deleted()
                || r_fn.spec.return_deduced()
                || r_fn.spec.has_contracts()
                || r_fn.spec.escalated()
                || r_fn.spec.constexpr_kind() != fr_fn.spec.constexpr_kind()
                || (is_friend_decl(ast, r) && fn_has_default_arg(ast, r_fn))
                || ast.lists.iter::<crate::ids::AttrId>(ast.attrs.of_decl(r)).next().is_some()
            {
                return false;
            }
            let Some(r_proto) = ast.decls.get(r).ty().and_then(|q| ast.types.proto(q)) else {
                return false;
            };
            let r_info = r_proto.info();
            if ast.types.canonical(r_proto.ret()) != fr_ret
                || ast.types.exc_spec(r_proto) != fr_exc
                || r_info.cc() != fr_info.cc()
                || r_info.noreturn() != fr_info.noreturn()
                || r_info.no_caller_saved_regs() != fr_info.no_caller_saved_regs()
            {
                return false;
            }
            if self.stable_result(r, t, stable_opts).is_err() {
                return false;
            }
        }
        saw_kept
    }

    /// Checks every added declaration, carried friend, and touched function or
    /// template default-argument chain in this view for destination conflicts,
    /// regrouping hazards, or `[dcl.fct.default]/4` / `[temp.param]/12,14`
    /// violations across the entire translation unit, so a conflict with a later
    /// kept declaration or an ill-formed default-argument edit is refused at
    /// earlier sites as well (WP-4726, WP-4775, WP-4776).
    pub(crate) fn check_added_conflicts(&self) -> Result<(), NsViewError> {
        if self.cf.add.is_empty() && self.cf.remove.is_empty() {
            return Ok(());
        }
        let ast = self.ast;
        let saved = self.fail.take();
        if !self.cf.add.is_empty() {
            let mut uds: HashSet<(NsRef, DeclId)> = HashSet::new();
            for &(raw_t, d) in self.cf.add {
                let t = self.norm(raw_t);
                let kind = ast.decls.get(d).kind();
                let using = match kind {
                    DeclKind::Using | DeclKind::UsingEnum => Some(d),
                    DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => ast.shadow_using(d),
                    _ => None,
                };
                let spec_of = self.specialized_template(d);
                match (kind, using) {
                    (DeclKind::UsingDirective, _) => {}
                    (_, None) if let Some(tp) = spec_of => {
                        if !self.added_to(t, tp) {
                            self.refuse(NsViewError::Unanswerable(d));
                        }
                    }
                    (_, Some(ud)) => {
                        if uds.insert((t, ud)) {
                            let mut names = vec![ast.decls.get(ud).name()];
                            names.extend(ast.using_shadows(ud).map(|s| ast.decls.get(s).name()));
                            names.sort_unstable();
                            names.dedup();
                            for name in names {
                                self.check_added_using_conflict(ud, name, t);
                            }
                        }
                    }
                    _ if self.is_holding(d) => {}
                    _ => {
                        let name = ast.decls.get(d).name();
                        if let Some(r) = self.added_regroup(d, t) {
                            self.refuse(NsViewError::Unanswerable(r));
                        } else if self.dest_conflict(t, name, d, &[d], Side::Decl) {
                            self.refuse(NsViewError::Unanswerable(d));
                        }
                    }
                }
                if self.fail.borrow().is_some() {
                    break;
                }
            }
            if self.fail.borrow().is_none() {
                let friends = self.friends();
                if let Some(&c) = friends.unread.values().next() {
                    self.refuse(NsViewError::Unanswerable(c));
                } else {
                    'friends: for (&(holder, name), list) in &friends.by_name {
                        for &fr in list {
                            if fr.side == Side::Specialization
                                || (self.dest_conflict(holder, name, fr.decl, &[fr.decl], fr.side)
                                    && !self.harmless_friend_redecl(holder, name, fr))
                            {
                                self.refuse(NsViewError::Unanswerable(fr.decl));
                                break 'friends;
                            }
                        }
                    }
                }
            }
        }
        if self.fail.borrow().is_none() {
            self.check_default_arg_edits();
        }
        if self.fail.borrow().is_none() {
            self.check_default_arg_reachability();
        }
        let inner = self.fail.replace(saved);
        match inner {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// Checks `[dcl.fct.default]/4` function-parameter defaults and
    /// `[temp.param]/12,14` template-parameter defaults for every function,
    /// template, or class carrying member/friend templates or functions
    /// touched by `cf.add` or `cf.remove` (WP-4775, WP-4776).
    fn check_default_arg_edits(&self) {
        let ast = self.ast;
        let mut seen: HashSet<(DefaultArgScope, DeclId)> = HashSet::new();
        let mut check_pair = |scope: DefaultArgScope, ent: DeclId| -> bool {
            if seen.insert((scope, ent)) { self.check_entity_defaults(scope, ent) } else { true }
        };
        let mut carried_members = Vec::new();
        let mut carried_friends = Vec::new();
        for &(raw_t, d) in self.cf.add.iter().chain(self.cf.remove) {
            step(1);
            if self.is_holding(d) || self.using_of(d).is_some() || ast.spec_info(d).is_some() {
                continue;
            }
            let kind = ast.decls.get(d).kind();
            if is_default_arg_decl_kind(kind) {
                let ent = ast.first(d);
                if self.entity_has_any_default(ent) {
                    let dst = self.default_arg_scope(raw_t, d);
                    if !check_pair(dst, ent) {
                        return;
                    }
                    let home = self.default_arg_home(d);
                    if home != dst && !check_pair(home, ent) {
                        return;
                    }
                }
            }
            if class_direct_body(ast, d).is_some() {
                carried_members.clear();
                carried_friends.clear();
                collect_carried_default_decls(ast, d, &mut carried_members, &mut carried_friends);
                let dst_ns = self.norm(raw_t);
                for &fd in &carried_friends {
                    let ent = ast.first(fd);
                    if !self.entity_has_any_default(ent) {
                        continue;
                    }
                    let dst = DefaultArgScope { ns: dst_ns, class: None };
                    if !check_pair(dst, ent) {
                        return;
                    }
                    let home = self.default_arg_home(fd);
                    if home != dst && !check_pair(home, ent) {
                        return;
                    }
                }
                for &m in &carried_members {
                    let ent = ast.first(m);
                    if !self.entity_has_any_default(ent) {
                        continue;
                    }
                    let sem_class = semantic_namespace(ast, m);
                    let dst = DefaultArgScope { ns: dst_ns, class: Some(sem_class) };
                    if !check_pair(dst, ent) {
                        return;
                    }
                    let home = self.default_arg_home(m);
                    if home != dst && !check_pair(home, ent) {
                        return;
                    }
                }
            }
        }
    }

    fn entity_has_any_default(&self, ent: DeclId) -> bool {
        let ast = self.ast;
        if ast.latest(ent) == ent && ast.prev(ent).is_none() {
            step(1);
            return decl_has_any_default(ast, ent);
        }
        if let Some(&cached) = self.entity_has_default.borrow().get(&ent) {
            return cached;
        }
        let mut has = false;
        for r in ast.redecls_of(ent) {
            step(1);
            if decl_has_any_default(ast, r) {
                has = true;
                break;
            }
        }
        self.entity_has_default.borrow_mut().insert(ent, has);
        has
    }

    fn default_arg_adds(&self) -> &DefaultArgAdds {
        self.default_arg_adds.get_or_init(|| {
            let ast = self.ast;
            let mut out = DefaultArgAdds::default();
            let mut carried_members = Vec::new();
            let mut carried_friends = Vec::new();
            for &(raw_t, a) in self.cf.add {
                step(1);
                if self.is_holding(a) || self.using_of(a).is_some() || ast.spec_info(a).is_some() {
                    continue;
                }
                let kind = ast.decls.get(a).kind();
                if is_default_arg_decl_kind(kind) {
                    let ent = ast.first(a);
                    if self.entity_has_any_default(ent) {
                        let scope = self.default_arg_scope(raw_t, a);
                        out.by_entity.entry((scope, ent)).or_default().push((a, a));
                    }
                }
                if class_direct_body(ast, a).is_some() {
                    carried_members.clear();
                    carried_friends.clear();
                    collect_carried_default_decls(
                        ast,
                        a,
                        &mut carried_members,
                        &mut carried_friends,
                    );
                    let dst_ns = self.norm(raw_t);
                    for &fd in &carried_friends {
                        let ent = ast.first(fd);
                        if self.entity_has_any_default(ent) {
                            let scope = DefaultArgScope { ns: dst_ns, class: None };
                            out.by_entity.entry((scope, ent)).or_default().push((fd, a));
                        }
                    }
                    for &m in &carried_members {
                        let ent = ast.first(m);
                        if self.entity_has_any_default(ent) {
                            let scope = DefaultArgScope {
                                ns: dst_ns,
                                class: Some(semantic_namespace(ast, m)),
                            };
                            out.by_entity.entry((scope, ent)).or_default().push((m, a));
                        }
                    }
                }
            }
            out
        })
    }

    fn decl_anchor(&self, d: DeclId) -> DeclId {
        let a = self.anchor(d);
        self.ast.described_template(a).unwrap_or(a)
    }

    fn default_arg_home(&self, d: DeclId) -> DefaultArgScope {
        let ast = self.ast;
        let sem = semantic_namespace(ast, d);
        if matches!(ast.decls.get(sem).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            DefaultArgScope { ns: self.norm(NsRef::Real(sem)), class: None }
        } else {
            let ns = enclosing_namespace(ast, sem);
            DefaultArgScope { ns: self.norm(NsRef::Real(ns)), class: Some(sem) }
        }
    }

    fn default_arg_scope(&self, target_ns: NsRef, d: DeclId) -> DefaultArgScope {
        let ast = self.ast;
        let sem = semantic_namespace(ast, d);
        if matches!(ast.decls.get(sem).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            DefaultArgScope { ns: self.norm(target_ns), class: None }
        } else {
            // An out-of-class member declaration added directly into a
            // namespace still redeclares the member of its owning class `sem`.
            let ns = enclosing_namespace(ast, sem);
            DefaultArgScope { ns: self.norm(NsRef::Real(ns)), class: Some(sem) }
        }
    }

    /// Validates `[dcl.fct.default]/4` and `[temp.param]/12,14` across all
    /// kept and added redeclarations of function or template `ent` standing in
    /// `scope` in the view (WP-4775, WP-4776). Returns `false` after refusing
    /// when the resulting sequence is ill-formed or has ambiguous hazardous
    /// ordering.
    fn check_entity_defaults(&self, scope: DefaultArgScope, ent: DeclId) -> bool {
        let ast = self.ast;
        let kind = ast.decls.get(ent).kind();
        if !is_default_arg_decl_kind(kind)
            || ast.spec_info(ent).is_some()
            || !self.entity_has_any_default(ent)
        {
            return true;
        }
        // `(decl, added, paste_decl)`, kept entries first in original
        // `first -> ... -> latest` translation-unit order.
        let mut entries: Vec<(DeclId, bool, DeclId)> = Vec::new();
        if matches!(scope.ns, NsRef::Real(_)) {
            let mut kept: Vec<DeclId> = Vec::new();
            for r in ast.redecls_of(ent) {
                step(1);
                if ast.decls.get(r).misc().local_extern()
                    || ast.spec_info(r).is_some()
                    || self.default_arg_home(r) != scope
                {
                    continue;
                }
                if self.in_remove(r) {
                    continue;
                }
                if is_friend_decl(ast, r) || scope.class.is_some() {
                    let owner = self.decl_anchor(r);
                    if owner != r && self.in_remove(owner) {
                        continue;
                    }
                }
                kept.push(r);
            }
            kept.reverse();
            for r in kept {
                entries.push((r, false, r));
            }
        }
        if !self.cf.add.is_empty()
            && let Some(added) = self.default_arg_adds().by_entity.get(&(scope, ent))
        {
            for &(decl, paste_decl) in added {
                step(1);
                entries.push((decl, true, paste_decl));
            }
        }
        if entries.is_empty() {
            return true;
        }
        match kind {
            DeclKind::Function => self.check_rule_defaults(ent, &entries, DefaultArgRule::FnParam),
            DeclKind::FunctionTemplate => {
                self.check_rule_defaults(ent, &entries, DefaultArgRule::FnTemplateParam)
                    && self.check_rule_defaults(
                        ent,
                        &entries,
                        DefaultArgRule::TemplateParamUnordered,
                    )
            }
            DeclKind::ClassTemplate | DeclKind::VarTemplate | DeclKind::TypeAliasTemplate => {
                self.check_rule_defaults(ent, &entries, DefaultArgRule::TemplateParamOrdered)
            }
            _ => true,
        }
    }

    fn check_rule_defaults(
        &self,
        ent: DeclId,
        entries: &[(DeclId, bool, DeclId)],
        rule: DefaultArgRule,
    ) -> bool {
        let ast = self.ast;
        let mut occs: Vec<DefaultArgOcc> = Vec::with_capacity(entries.len());
        let mut any_default = false;
        for &(decl, added, paste_decl) in entries {
            step(1);
            let info = match rule {
                DefaultArgRule::FnParam | DefaultArgRule::FnTemplateParam => {
                    written_default_info(ast, ent, decl)
                }
                DefaultArgRule::TemplateParamOrdered | DefaultArgRule::TemplateParamUnordered => {
                    written_template_default_info(ast, decl)
                }
            };
            let Some(info) = info else { continue };
            any_default |= info.any_default;
            occs.push(DefaultArgOcc { decl, paste_decl, added, loc: None, info });
        }
        if occs.is_empty() || !any_default {
            return true;
        }
        if let Some(o) = occs.iter().find(|o| o.info.unknown_pending) {
            self.refuse(NsViewError::Unanswerable(o.decl));
            return false;
        }
        if !occs.iter().any(|o| o.info.has_written()) {
            return true;
        }
        if occs.len() > 1
            && let Some(o) =
                occs.iter().find(|o| is_friend_decl(ast, o.decl) && o.info.has_written())
        {
            self.refuse(NsViewError::Unanswerable(o.decl));
            return false;
        }
        let has_added = occs.iter().any(|o| o.added);
        if occs.len() == 1 || !has_added {
            // Kept declarations are already in original `first -> ... -> latest`
            // translation-unit order.
            return self.validate_ordered_default_args(&occs, rule);
        }
        let order_known = self.populate_default_arg_locs(&mut occs);
        if order_known {
            if let Some(exact) = self.exact.as_ref() {
                let sm = exact.sm;
                occs.sort_by(|a, b| compare_default_arg_occs(sm, a, b));
            }
            return self.validate_ordered_default_args(&occs, rule);
        }
        self.validate_unordered_default_args(&occs, rule)
    }

    fn populate_default_arg_locs(&self, occs: &mut [DefaultArgOcc]) -> bool {
        if occs.len() <= 1 {
            return true;
        }
        if self.layout || self.rename_layout.is_some() {
            return false;
        }
        let Some(exact) = self.exact.as_ref() else { return false };
        let ast = self.ast;
        let sm = exact.sm;
        let mut seen_loc_paste: HashMap<Loc, DeclId> = HashMap::new();
        let mut seen_added_decls: HashSet<(Loc, DeclId)> = HashSet::new();
        for occ in occs.iter_mut() {
            step(1);
            if ast.modules.owner(occ.decl).unit != 0 {
                return false;
            }
            let loc = if occ.added {
                match exact.placement(occ.paste_decl) {
                    Some(p) => p,
                    None => return false,
                }
            } else {
                ast.decls.get(occ.decl).loc()
            };
            if !loc.is_valid() || sm.entry_bounds(loc).is_none() {
                return false;
            }
            occ.loc = Some(loc);
            // Two distinct added declarations (or duplicate copies of one
            // declaration) at the exact same paste location have unknown
            // relative order.
            if occ.added {
                let li = sm.expansion_loc(loc);
                if seen_loc_paste.get(&li).is_some_and(|&prev| prev != occ.paste_decl)
                    || !seen_added_decls.insert((li, occ.decl))
                {
                    return false;
                }
                seen_loc_paste.insert(li, occ.paste_decl);
            }
        }
        true
    }

    fn validate_ordered_default_args(&self, occs: &[DefaultArgOcc], rule: DefaultArgRule) -> bool {
        let n_params = occs[0].info.written.len();
        let mut acc = vec![false; n_params];
        let require_suffix = matches!(
            rule,
            DefaultArgRule::FnParam
                | DefaultArgRule::FnTemplateParam
                | DefaultArgRule::TemplateParamOrdered
        );
        let first_only = rule == DefaultArgRule::FnTemplateParam;
        for (idx, occ) in occs.iter().enumerate() {
            if occ.info.written.len() != n_params {
                self.refuse(NsViewError::Unanswerable(occ.decl));
                return false;
            }
            if first_only && idx > 0 && occ.info.has_written() {
                self.refuse(NsViewError::Unanswerable(occ.decl));
                return false;
            }
            for (i, &w) in occ.info.written.iter().enumerate() {
                if w {
                    if acc[i] {
                        self.refuse(NsViewError::Unanswerable(occ.decl));
                        return false;
                    }
                    acc[i] = true;
                }
            }
            if require_suffix && !is_default_suffix(&acc, &occ.info.is_pack) {
                self.refuse(NsViewError::Unanswerable(occ.decl));
                return false;
            }
        }
        true
    }

    /// Validates default arguments when kept declarations stay in their
    /// original `first -> ... -> latest` order while added declarations have
    /// unknown insertion positions (WP-4775, WP-4776).
    fn validate_unordered_default_args(
        &self,
        occs: &[DefaultArgOcc],
        rule: DefaultArgRule,
    ) -> bool {
        if rule == DefaultArgRule::FnTemplateParam {
            let blame = occs.iter().find(|o| o.info.has_written()).unwrap_or(&occs[0]).decl;
            self.refuse(NsViewError::Unanswerable(blame));
            return false;
        }
        let n_params = occs[0].info.written.len();
        if rule == DefaultArgRule::TemplateParamUnordered {
            let mut seen = vec![false; n_params];
            for occ in occs {
                if occ.info.written.len() != n_params {
                    self.refuse(NsViewError::Unanswerable(occ.decl));
                    return false;
                }
                for (i, &w) in occ.info.written.iter().enumerate() {
                    if w {
                        if seen[i] {
                            self.refuse(NsViewError::Unanswerable(occ.decl));
                            return false;
                        }
                        seen[i] = true;
                    }
                }
            }
            return true;
        }
        // Suffix-requiring accumulation (`FnParam` or `TemplateParamOrdered`):
        // every interleaving of ordered `kept` with unordered `added` is valid
        // iff `kept` is valid in its original order, every `added` declaration
        // is a valid suffix on its own, and no parameter index is written twice.
        let mut seen = vec![false; n_params];
        for occ in occs.iter().filter(|o| !o.added) {
            if occ.info.written.len() != n_params {
                self.refuse(NsViewError::Unanswerable(occ.decl));
                return false;
            }
            for (i, &w) in occ.info.written.iter().enumerate() {
                if w {
                    if seen[i] {
                        self.refuse(NsViewError::Unanswerable(occ.decl));
                        return false;
                    }
                    seen[i] = true;
                }
            }
            if !is_default_suffix(&seen, &occ.info.is_pack) {
                self.refuse(NsViewError::Unanswerable(occ.decl));
                return false;
            }
        }
        for occ in occs.iter().filter(|o| o.added) {
            if occ.info.written.len() != n_params
                || !is_default_suffix(&occ.info.written, &occ.info.is_pack)
            {
                self.refuse(NsViewError::Unanswerable(occ.decl));
                return false;
            }
            for (i, &w) in occ.info.written.iter().enumerate() {
                if w {
                    if seen[i] {
                        self.refuse(NsViewError::Unanswerable(occ.decl));
                        return false;
                    }
                    seen[i] = true;
                }
            }
        }
        true
    }

    /// [`View::check_regrouping`] for the declarations a view adds to
    /// `t`: when added function `d`'s entity has two or more declarations
    /// placed in `t`, they stay one entity only when each is
    /// [`View::stable`] there (`void g(struct B2*); typedef B2 Base; void
    /// g(Base*);` moved away from that `Base` declares two). The first that
    /// is not, if any.
    fn added_regroup(&self, d: DeclId, t: NsRef) -> Option<DeclId> {
        let ast = self.ast;
        if !matches!(ast.decls.get(d).kind(), DeclKind::Function | DeclKind::FunctionTemplate)
            || ast.is_extern_c(d)
        {
            return None;
        }
        let placed: Vec<DeclId> = ast
            .redecls_of(d)
            .filter(|&r| {
                step(1);
                self.place_of(r) == Some(t)
            })
            .collect();
        if placed.len() < 2 {
            return None;
        }
        placed.into_iter().find(|&r| !self.stable(r, t))
    }

    /// What using-declaration `u`, held by namespace `at`, brings in under
    /// `name` in a non-empty view ([`View::using_outcome`]): the exact set,
    /// or the unit's shadows flagged `NotRecomputed`; an ill-formed one is
    /// recorded as the query's error.
    fn using_set(
        &self,
        u: DeclId,
        name: DeclName,
        at: NsRef,
        accept: &dyn Fn(NsRef) -> bool,
        f: &mut dyn FnMut(NsRef, NsHeld),
    ) {
        let ast = self.ast;
        // An added using-declaration's set is exact only when it is the
        // same at every place in `at`, all after `at`'s first declaration.
        // Added, it is pasted anywhere in an opening of `at`: the
        // declaration of an entity it names is the latest before `at`'s
        // first opening, and one redeclared between `at`'s first and last
        // openings has no single answer.
        let (bound, last_opening) = match at {
            NsRef::Real(t) if self.added_at(u, at) => {
                let last = ast.redecls_of(t).map(DeclId::index).max().unwrap_or(0);
                (ast.first(t), Some(last))
            }
            _ => (u, None),
        };
        match self.using_outcome(u, name, at) {
            UsingOutcome::Exact(found) => {
                // The unit's shadows by the entity they name (the first
                // one, as `find` would), built once per set.
                let mut shadows: HashMap<DeclId, DeclId> = HashMap::new();
                for s in ast.using_shadows(u) {
                    step(1);
                    shadows.entry(ast.first(ast.strip_shadow(s))).or_insert(s);
                }
                for t in found {
                    step(1);
                    // The declaration the unit's shadow names, else the
                    // latest one before the using-declaration.
                    let shadow = shadows.get(&ast.first(t)).copied();
                    if let Some(last) = last_opening
                        && let Some(r) = ast.redecls_of(t).find(|&r| {
                            step(1);
                            (bound.index()..last).contains(&r.index()) && !self.in_remove(r)
                        })
                    {
                        self.refuse(NsViewError::Unanswerable(r));
                        return;
                    }
                    let decl = match shadow {
                        Some(s)
                            if last_opening.is_none() && !self.in_remove(ast.strip_shadow(s)) =>
                        {
                            ast.strip_shadow(s)
                        }
                        _ => ast
                            .redecls_of(t)
                            .find(|&r| {
                                step(1);
                                let m = ast.decls.get(r).misc();
                                r.index() < bound.index()
                                    && m.friend() == FriendKind::None
                                    && !m.local_extern()
                                    && !self.in_remove(r)
                            })
                            .unwrap_or(t),
                    };
                    let how =
                        NsUsing { using_decl: Some(u), shadow, at, set: NsUsingSet::Recomputed };
                    if accept(NsRef::Real(decl)) {
                        f(NsRef::Real(decl), NsHeld::UsingDecl(how));
                    }
                }
            }
            UsingOutcome::IllFormed(w) => self.refuse(NsViewError::UsingNamesNothing(w)),
            UsingOutcome::NotExact => {
                for s in ast.using_shadows(u) {
                    if ast.decls.get(s).name() != name {
                        continue;
                    }
                    let item = NsRef::Real(self.present(ast.strip_shadow(s)));
                    let how = NsUsing {
                        using_decl: Some(u),
                        shadow: Some(s),
                        at,
                        set: NsUsingSet::NotRecomputed,
                    };
                    if accept(item) {
                        f(item, NsHeld::UsingDecl(how));
                    }
                }
            }
        }
    }

    /// Recomputes using-declaration `u`, held by namespace `at`, under the
    /// view: a qualified lookup of `name` in the namespace its qualifier
    /// named in the unit, exact only when nothing it relied on was refused
    /// and the qualifier as written still names that namespace. In the
    /// unit's place it sees what precedes `u` ([namespace.udecl]/11). Added
    /// to `at`, it has no place: see [`View::unplaced_outcome`]. Cached
    /// per query.
    fn using_outcome(&self, u: DeclId, name: DeclName, at: NsRef) -> UsingOutcome {
        let key = (u, name, at);
        if let Some(o) = self.using_cache.borrow().get(&key) {
            return o.clone();
        }
        let ast = self.ast;
        let target = match (ast.decls.get(u).kind(), ast.using_qualifier(u)) {
            (DeclKind::Using, Some(q)) => match ast.types.nns_view(q) {
                Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => {
                    Some(NsRef::Real(self.ns_primary(ns)))
                }
                Nns::Global => Some(NsRef::Real(ast.tu)),
                _ => None,
            },
            _ => None,
        };
        let added = self.added_at(u, at);
        let outcome = match target {
            None => UsingOutcome::NotExact,
            Some(_) if self.written_unsafe(u) => UsingOutcome::NotExact,
            Some(_)
                if self.using_stack.borrow().len() >= USING_DEPTH_BOUND
                    || self.using_stack.borrow().contains(&u) =>
            {
                self.cut.set(true);
                return UsingOutcome::NotExact;
            }
            Some(tns) if added => match at {
                NsRef::Real(t) => self.unplaced_outcome(u, name, tns, t),
                NsRef::New(_) => UsingOutcome::NotExact,
            },
            Some(tns) => self.recompute(u, name, tns, Some(u)),
        };
        if self.cut.get() {
            return outcome;
        }
        self.using_cache.borrow_mut().insert(key, outcome.clone());
        outcome
    }

    /// The lookup of `name` in `tns` for using-declaration `u`, before
    /// `limit` when there is one, classified: an inner ill-formed
    /// using-declaration propagates, any other refusal or inexact member
    /// makes it `NotExact`, an empty set is ill-formed.
    fn recompute(
        &self,
        u: DeclId,
        name: DeclName,
        tns: NsRef,
        limit: Option<DeclId>,
    ) -> UsingOutcome {
        let saved_fail = self.fail.take();
        let saved_cut = self.cut.replace(false);
        self.using_stack.borrow_mut().push(u);
        let r = self.lookup(tns, name, &|_| true, limit.map(LookupLimit::Decl), false);
        self.using_stack.borrow_mut().pop();
        let inner = self.fail.replace(saved_fail);
        self.cut.set(saved_cut || self.cut.get());
        match inner {
            Some(NsViewError::UsingNamesNothing(w)) => UsingOutcome::IllFormed(w),
            Some(_) => UsingOutcome::NotExact,
            None if !r.found.iter().all(|fd| self.exact_member(fd)) => UsingOutcome::NotExact,
            None if r.found.is_empty() => UsingOutcome::IllFormed(u),
            None => UsingOutcome::Exact(r.decls().collect()),
        }
    }

    /// Using-declaration `u` added to real namespace `t`: the view does
    /// not say where in `t`, so its set is exact only when every place in
    /// `t` gives the same one. That holds when
    /// 1. its qualifier still names `tns` written in `t`
    ///    ([`View::qualifier_same_from`]), and `t` is not inside a
    ///    re-homed namespace;
    /// 2. the lookup, with no point of declaration, meets no added
    ///    declaration or using-directive and none inside a re-homed
    ///    namespace;
    /// 3. every declaration and using-directive it reads (nested
    ///    recomputations included) precedes `t`'s first declaration, so
    ///    every place in `t` sees them all;
    /// 4. nothing it brings in may conflict with a declaration of its
    ///    name in `t`, before or after ([namespace.udecl]/14,
    ///    [`View::dest_conflict`]).
    ///
    /// Otherwise `NotExact`.
    fn unplaced_outcome(&self, u: DeclId, name: DeclName, tns: NsRef, t: DeclId) -> UsingOutcome {
        let first_t = self.ast.first(t);
        if !self.rehomed_around(first_t).is_empty() || !self.qualifier_same_from(u, first_t) {
            return UsingOutcome::NotExact;
        }
        let saved_unplaced = self.unplaced.replace(true);
        let saved_max = self.seen_max.replace(0);
        let o = self.recompute(u, name, tns, None);
        let max = self.seen_max.replace(saved_max.max(self.seen_max.get()));
        self.unplaced.set(saved_unplaced);
        if max >= first_t.index() && !matches!(o, UsingOutcome::NotExact) {
            return UsingOutcome::NotExact;
        }
        if let UsingOutcome::Exact(found) = &o
            && self.dest_conflict(NsRef::Real(t), name, u, found, Side::Decl)
        {
            return UsingOutcome::NotExact;
        }
        o
    }

    /// True when the qualifier of using-declaration `using`, written
    /// anywhere in namespace `dest` (a first declaration), names what it
    /// named in the unit ([`View::written_same_from`]).
    fn qualifier_same_from(&self, using: DeclId, dest: DeclId) -> bool {
        match self.using_written(using) {
            Written::Known { global, comps, .. } => self.written_same_from(&comps, global, dest),
            Written::Unknown => false,
        }
    }

    /// True when the name written as components `comps` (innermost
    /// first; what each found in the unit), after `::` when `global`,
    /// written anywhere in namespace `dest` (a first declaration), names
    /// what it named in the unit: every component, looked up with only
    /// the declarations and using-directives that precede `dest`, finds
    /// exactly the namespace (or alias) it found in the unit. The first
    /// component, unless after `::`, is an unqualified name: no namespace
    /// from `dest` out to the translation unit (excluded), nor any
    /// namespace their using-directives nominate (transitively), may
    /// declare its name anywhere in the unit, nor any namespace the
    /// translation unit's using-directives nominate; it is then looked
    /// up in the translation unit. Each later component is looked up in
    /// the namespace the one before it names ([namespace.qual]). Those
    /// lookups run on the unit, not under the view, unplaced: every
    /// declaration and using-directive they read must precede `dest`, or
    /// be `dest` itself (a namespace's name is declared at its opening, so
    /// `namespace X { namespace AX = X; }` is well-formed). The callers
    /// apply the view-may-change checks on top.
    fn written_same_from(&self, comps: &[DeclId], global: bool, dest: DeclId) -> bool {
        let ast = self.ast;
        let Some(&first_comp) = comps.last() else { return global };
        if !global {
            let n0 = ast.decls.get(first_comp).name();
            let mut scope = dest;
            for _ in 0..CHAIN_BOUND {
                if scope == ast.tu || self.closure_declares(scope, n0, true) {
                    break;
                }
                scope = semantic_namespace(ast, scope);
            }
            if scope != ast.tu || self.closure_declares(scope, n0, false) {
                return false;
            }
        }
        let Ok(plain) = View::new(ast, &NsCounterfactual::NONE) else { return false };
        plain.unplaced.set(true);
        let mut scope = NsRef::Real(ast.tu);
        for &c in comps.iter().rev() {
            let name = ast.decls.get(c).name();
            let r = plain.lookup(scope, name, &|i| plain.nested_name_kind(i), None, false);
            let [fd] = r.found.as_slice() else { return false };
            let NsRef::Real(d) = fd.decl else { return false };
            let kind = ast.decls.get(c).kind();
            let same = ast.decls.get(d).kind() == kind
                && match kind {
                    DeclKind::Namespace => self.ns_primary(d) == self.ns_primary(c),
                    _ => ast.first(d) == ast.first(c),
                };
            if !same {
                return false;
            }
            scope = NsRef::Real(self.ns_primary(c));
        }
        plain.fail.take().is_none() && plain.seen_max.get() <= dest.index()
    }

    /// True when using-directive `d`, added to namespace `t`, nominates
    /// there what it nominated in the unit (cached): an implicit one (an
    /// unnamed namespace's) writes no name; otherwise `t` is real and not
    /// inside a re-homed namespace and the name as written names the same
    /// namespace from anywhere in `t` ([`View::written_same_from`]). A
    /// name not recorded is not.
    fn added_directive_same(&self, d: DeclId, t: NsRef) -> bool {
        if let Some(&b) = self.moved_dir_cache.borrow().get(&(d, t)) {
            return b;
        }
        let ast = self.ast;
        let b = if ast.decls.get(d).flags().contains(DeclFlags::IMPLICIT) {
            true
        } else {
            match (t, self.directive_written(d)) {
                (NsRef::Real(td), Written::Known { global, comps, .. }) => {
                    let first_t = ast.first(td);
                    self.rehomed_around(first_t).is_empty()
                        && match self.exact.as_ref().and_then(|exact| exact.placement(d)) {
                            Some(paste) => self.written_same_at(&comps, global, first_t, paste),
                            None => self.written_same_from(&comps, global, first_t),
                        }
                }
                _ => false,
            }
        };
        self.moved_dir_cache.borrow_mut().insert((d, t), b);
        b
    }

    /// True when namespace `s` (when `own`) or a namespace its
    /// using-directives nominate, transitively (the unit's), declares
    /// something named `n`.
    fn closure_declares(&self, s: DeclId, n: DeclName, own: bool) -> bool {
        let ast = self.ast;
        if own && !ast.lookup.lookup_local(s, n).is_empty() {
            return true;
        }
        let mut hit = false;
        walk_closure(
            s,
            ClosureOrder::BreadthFirst,
            |m, buf| buf.extend_from_slice(ast.lookup.using_directives(m)),
            |m, _| {
                hit |= !ast.lookup.lookup_local(m, n).is_empty();
                hit
            },
        );
        hit
    }

    /// A recomputed using-declaration may bring `fd` in: a declaration
    /// (not a namespace) found exactly.
    fn exact_member(&self, fd: &NsFound) -> bool {
        let NsRef::Real(d) = fd.decl else { return false };
        if matches!(self.ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias) {
            return false;
        }
        match &fd.how {
            NsHow::UsingDecl(u) | NsHow::Directive { held: NsHeld::UsingDecl(u), .. } => {
                u.set != NsUsingSet::NotRecomputed
            }
            _ => true,
        }
    }

    /// True when the view may change what the name written in
    /// using-directive or using-declaration `d` denotes (cached).
    fn written_unsafe(&self, d: DeclId) -> bool {
        if let Some(&b) = self.written_cache.borrow().get(&d) {
            return b;
        }
        let w = if self.ast.decls.get(d).kind() == DeclKind::UsingDirective {
            self.directive_written(d)
        } else {
            self.using_written(d)
        };
        let b = self.path_unsafe(&w, d, 0);
        self.written_cache.borrow_mut().insert(d, b);
        b
    }

    /// True when the view may change what written name `w` (written in
    /// declaration `at`) denotes: it introduces, moves, adds or removes a
    /// namespace or declaration named like a component (or, for a name
    /// not known, any name a nested-name-specifier can find), adds or
    /// removes a using-directive nominating a namespace where a
    /// component's name is found, or re-homes a namespace that encloses
    /// `at` (when the first component is unqualified) or that holds,
    /// directly or in a nested namespace, a namespace where a component's
    /// name is found ([`View::rehome_touches`]). Each alias component's
    /// own written target too.
    fn path_unsafe(&self, w: &Written, at: DeclId, depth: usize) -> bool {
        match w {
            Written::Unknown => self.touches_nested_names(),
            Written::Known { names, global, aliases, comps } => {
                if aliases.is_empty()
                    && self.direct_namespace_path_survives(comps, *global, at, depth)
                {
                    return false;
                }
                self.touches_names(names, *global, at)
                    || names.iter().any(|&n| self.tag_name_stable(n).is_err())
                    || (!aliases.is_empty() && depth >= ALIAS_DEPTH_BOUND)
                    || aliases
                        .iter()
                        .any(|&a| self.path_unsafe(&self.alias_written(a), a, depth + 1))
            }
        }
    }

    /// The view changes something a nested-name-specifier lookup can
    /// find: a namespace (new or re-homed), or an added or removed
    /// alias, type, using-declaration or using-directive.
    fn touches_nested_names(&self) -> bool {
        let cf = self.cf;
        !cf.new_ns.is_empty()
            || !cf.rehome_ns.is_empty()
            || !cf.rename_ns.is_empty()
            || *self.nested_touch.get_or_init(|| {
                cf.add.iter().chain(cf.remove).any(|&(_, d)| {
                    matches!(
                        self.ast.decls.get(d).kind(),
                        DeclKind::NamespaceAlias
                            | DeclKind::UsingDirective
                            | DeclKind::Using
                            | DeclKind::UsingEnum
                            | DeclKind::UsingShadow
                            | DeclKind::ConstructorUsingShadow
                    ) || self.nested_name_kind(NsRef::Real(d))
                })
            })
    }

    /// [`View::path_unsafe`] for known component `names` written in `at`.
    fn touches_names(&self, names: &[DeclName], global: bool, at: DeclId) -> bool {
        let ast = self.ast;
        let cf = self.cf;
        let hit = |n: DeclName| names.contains(&n);
        if cf.new_ns.iter().any(|n| hit(DeclName::ident(n.name))) {
            return true;
        }
        if !cf.rehome_ns.is_empty() && self.rehome_touches(names, global, at) {
            return true;
        }
        if self.rename_touches_names(names, global, at) {
            return true;
        }
        let (moved_names, targets) = self.touch_index.get_or_init(|| {
            let mut moved_names = HashSet::new();
            let mut targets = Vec::new();
            let mut seen = HashSet::new();
            // Each using-declaration's shadows once (its shadows are
            // listed one by one).
            let mut usings_seen = HashSet::new();
            // A per-query index: linear in the view, not counted (like the
            // other indexes of the adds).
            for &(_, d) in cf.add.iter().chain(cf.remove) {
                moved_names.insert(ast.decls.get(d).name());
                let using = match ast.decls.get(d).kind() {
                    DeclKind::Using | DeclKind::UsingEnum => Some(d),
                    DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => ast.shadow_using(d),
                    DeclKind::UsingDirective => {
                        if let Some(t) = ast.using_target(d) {
                            let t = self.ns_primary(t);
                            if seen.insert(t) {
                                targets.push(t);
                            }
                        }
                        None
                    }
                    _ => None,
                };
                if let Some(u) = using
                    && usings_seen.insert(u)
                {
                    moved_names.insert(ast.decls.get(u).name());
                    moved_names.extend(ast.using_shadows(u).map(|sh| ast.decls.get(sh).name()));
                }
            }
            (moved_names, targets)
        });
        names.iter().any(|n| moved_names.contains(n))
            || (!targets.is_empty() && names.iter().any(|&n| self.targets_find(targets, n)))
    }

    /// A nested-name-specifier lookup of `n` in one of `targets` (the
    /// namespaces the added and removed using-directives nominate) finds
    /// something in the unit ([`View::unit_finds`]), answered once per
    /// name: the lookups run only when a namespace the targets reach
    /// (through using-directives and inline namespaces, which every such
    /// lookup's entries come from) has an entry for `n` in its table.
    /// Each name probes every reached namespace's table until the probes
    /// would exceed the unit's table entries; then the names of their
    /// tables are collected in one scan of the unit's table, so a query
    /// costs at most about twice the cheaper of the two.
    fn targets_find(&self, targets: &[DeclId], n: DeclName) -> bool {
        if let Some(&b) = self.finds_cache.borrow().get(&n) {
            return b;
        }
        let ast = self.ast;
        let reach = self.reach.get_or_init(|| {
            let mut spaces: HashSet<DeclId> = HashSet::new();
            let mut work: Vec<DeclId> = targets.to_vec();
            while let Some(s) = work.pop() {
                let s = self.ns_primary(s);
                if spaces.insert(s) {
                    work.extend_from_slice(ast.lookup.using_directives(s));
                    work.extend_from_slice(ast.lookup.inline_children(s));
                }
            }
            Reach { spaces, probes: Cell::new(0), names: OnceCell::new() }
        });
        let probes = reach.probes.get() + reach.spaces.len();
        let entered = if reach.names.get().is_none() && probes <= ast.lookup.len() {
            reach.probes.set(probes);
            reach.spaces.iter().any(|&s| !ast.lookup.lookup_local(s, n).is_empty())
        } else {
            reach
                .names
                .get_or_init(|| {
                    ast.lookup
                        .keys()
                        .filter(|(c, _)| reach.spaces.contains(c))
                        .map(|(_, x)| x)
                        .collect()
                })
                .contains(&n)
        };
        let b = entered && targets.iter().any(|&t| self.unit_finds(t, n));
        self.finds_cache.borrow_mut().insert(n, b);
        b
    }

    /// A re-homing may change what component `names` written in `at`
    /// denote: a re-homed namespace
    /// - is named like a component;
    /// - encloses `at` (lexically or semantically) when the first
    ///   component is unqualified: the scopes its unqualified lookup
    ///   searches move;
    /// - or holds a namespace (itself, or one nested in it, at most
    ///   [`SUBTREE_BOUND`] of them, else assumed) whose own set, inline
    ///   set or nominated namespaces find a component's name in the unit:
    ///   what it contributes moves with it (an inline set, and where a
    ///   using-directive's names appear, [namespace.udir]/2).
    ///
    /// A re-homed namespace that does none of these leaves the lookups of
    /// the written name as they are.
    fn rehome_touches(&self, names: &[DeclName], global: bool, at: DeclId) -> bool {
        let ast = self.ast;
        if !global && !self.rehomed_around(at).is_empty() {
            return true;
        }
        for &(r, _) in self.cf.rehome_ns {
            let r = self.ns_primary(r);
            if names.contains(&ast.decls.get(r).name()) {
                return true;
            }
            // The namespaces of `r`'s subtree, through every reopening.
            let mut spaces = vec![r];
            let mut listed: HashSet<DeclId> = HashSet::from([r]);
            let mut i = 0;
            while let Some(&s) = spaces.get(i) {
                i += 1;
                if names.iter().any(|&n| self.unit_finds(s, n)) {
                    return true;
                }
                let mut ctxs: Vec<DeclId> = ast.redecls_of(s).collect();
                while let Some(c) = ctxs.pop() {
                    if ast.decls.member_list(c).is_none() {
                        continue;
                    }
                    for m in ast.members(c) {
                        match ast.decls.get(m).kind() {
                            DeclKind::Namespace => {
                                let p = ast.first(m);
                                if !listed.contains(&p) {
                                    if spaces.len() >= SUBTREE_BOUND {
                                        return true;
                                    }
                                    listed.insert(p);
                                    spaces.push(p);
                                }
                            }
                            DeclKind::LinkageSpec | DeclKind::Export => ctxs.push(m),
                            _ => {}
                        }
                    }
                }
            }
        }
        false
    }

    /// A nested-name-specifier lookup of `name` in namespace `ns` finds
    /// something in the unit (its own set or its closure).
    fn unit_finds(&self, ns: DeclId, name: DeclName) -> bool {
        let Ok(plain) = View::new(self.ast, &NsCounterfactual::NONE) else { return true };
        !plain.lookup(NsRef::Real(ns), name, &|i| plain.nested_name_kind(i), None, false).is_empty()
    }

    /// The qualifier written in using-declaration `u`, from its
    /// nested-name-specifier.
    fn using_written(&self, u: DeclId) -> Written {
        let ast = self.ast;
        let Some(mut q) = ast.using_qualifier(u) else { return Written::Unknown };
        let mut names = Vec::new();
        let mut aliases = Vec::new();
        let mut comps = Vec::new();
        for _ in 0..CHAIN_BOUND {
            let prefix = match ast.types.nns_view(q) {
                Nns::Global => return Written::Known { names, global: true, aliases, comps },
                Nns::Namespace { prefix, ns } => {
                    names.push(ast.decls.get(ns).name());
                    comps.push(ns);
                    prefix
                }
                Nns::NamespaceAlias { prefix, alias, .. } => {
                    names.push(ast.decls.get(alias).name());
                    aliases.push(alias);
                    comps.push(alias);
                    prefix
                }
                _ => return Written::Unknown,
            };
            match prefix {
                Some(p) => q = p,
                None => return Written::Known { names, global: false, aliases, comps },
            }
        }
        Written::Unknown
    }

    /// The namespace name written in using-directive `d`, from the
    /// written-reference table (its entry is the one over the name the
    /// declaration-extent table records). An implicit directive (an
    /// unnamed namespace's) writes nothing.
    fn directive_written(&self, d: DeclId) -> Written {
        let ast = self.ast;
        if ast.decls.get(d).flags().contains(DeclFlags::IMPLICIT) {
            return Written::Known {
                names: Vec::new(),
                global: true,
                aliases: Vec::new(),
                comps: Vec::new(),
            };
        }
        let Some(ext) = ast.decl_extent(d) else { return Written::Unknown };
        let (lo, hi) = (ext.name.lo.to_raw(), ext.name.hi.to_raw());
        let id = self.with_ref_index(|x| x.udir.get(&(lo, hi)).copied());
        let refs = &ast.written_refs;
        match id {
            Some(id)
                if refs.get(id).role == RefRole::UsingDirective
                    && refs.get(id).range.lo.to_raw() == lo
                    && refs.get(id).range.hi.to_raw() == hi =>
            {
                self.entry_written(id)
            }
            _ => Written::Unknown,
        }
    }

    /// The target written in namespace alias `a`'s definition.
    fn alias_written(&self, a: DeclId) -> Written {
        let id = self.with_ref_index(|x| x.alias.get(&a).copied());
        let refs = &self.ast.written_refs;
        match id {
            Some(id)
                if refs.get(id).role == RefRole::NamespaceAlias
                    && refs.get(id).enclosing == Some(a) =>
            {
                self.entry_written(id)
            }
            _ => Written::Unknown,
        }
    }

    /// The written name ending at entry `id`, through its qualifier links.
    fn entry_written(&self, mut id: WrittenRefId) -> Written {
        let ast = self.ast;
        let refs = &ast.written_refs;
        let mut names = Vec::new();
        let mut aliases = Vec::new();
        let mut comps = Vec::new();
        for _ in 0..CHAIN_BOUND {
            let r = refs.get(id);
            let Some(t) = r.found.or(r.entity) else { return Written::Unknown };
            match ast.decls.get(t).kind() {
                DeclKind::Namespace => {}
                DeclKind::NamespaceAlias => aliases.push(t),
                _ => return Written::Unknown,
            }
            names.push(ast.decls.get(t).name());
            comps.push(t);
            match r.qualifier.link() {
                QualLink::None => return Written::Known { names, global: false, aliases, comps },
                QualLink::Global => return Written::Known { names, global: true, aliases, comps },
                QualLink::Specifier => return Written::Unknown,
                QualLink::Entry(p) => id = p,
            }
        }
        Written::Unknown
    }

    /// `f` on the index of the written-reference table: the unit's
    /// shared one (built by the first view that needs it), or this
    /// query's own when the table has grown since. Entries taken from it
    /// are checked by the caller; one missing is a written name not known.
    fn with_ref_index<T>(&self, f: impl FnOnce(&RefIndex) -> T) -> T {
        let refs = &self.ast.written_refs;
        let shared = refs.ns_index.get_or_init(|| RefIndex::build(self.ast));
        if shared.len == refs.len() {
            return f(shared);
        }
        let mut own = self.ref_index.borrow_mut();
        f(own.get_or_insert_with(|| RefIndex::build(self.ast)))
    }

    /// The `UsingDirective` declarations of namespace `y` (primary), read
    /// once per query.
    fn directive_decls_of(&self, y: DeclId, out: &mut Vec<DeclId>) {
        if let Some(v) = self.dir_cache.borrow().get(&y) {
            out.extend_from_slice(v);
            return;
        }
        let mut v = Vec::new();
        directive_decls(self.ast, y, &mut v);
        out.extend_from_slice(&v);
        self.dir_cache.borrow_mut().insert(y, v);
    }

    /// Calls `f(target, directive)` for each namespace `x`'s
    /// using-directives (its inline set's included) nominate in the view
    /// (before `limit` when there is one), once each, in declaration order
    /// (`add`ed ones last, in `add` order). `directive` is the
    /// `UsingDirective` declaration when the view had to read the
    /// declarations (else `None`: the unit's tables). Under a non-empty
    /// view a directive whose written name the view may change is a
    /// refusal ([`NsViewError::Unanswerable`]).
    fn edges(
        &self,
        x: NsRef,
        limit: Option<LookupLimit>,
        f: &mut dyn FnMut(NsRef, Option<DeclId>),
    ) {
        let mut seen: HashSet<NsRef> = HashSet::new();
        self.edges_all(x, limit, &mut |t, d, _| {
            if seen.insert(t) {
                f(t, d);
            }
        });
    }

    /// [`View::edges`] with every directive reported (two nominating one
    /// namespace both are), each with `true` when the view adds it (or
    /// changes the namespace layout, which may add it to `x`'s inline
    /// set): its order against the others is the paste's.
    fn edges_all(
        &self,
        x: NsRef,
        limit: Option<LookupLimit>,
        f: &mut dyn FnMut(NsRef, Option<DeclId>, bool),
    ) {
        let ast = self.ast;
        if self.cf.is_empty() && limit.is_none() && !self.unplaced.get() {
            if let NsRef::Real(xd) = x {
                for &t in ast.lookup.using_directives(xd) {
                    f(NsRef::Real(t), None, false);
                }
            }
            return;
        }
        let before = |d: DeclId| limit.is_none_or(|l| self.before_limit(d, l));
        let mut holders = vec![x];
        holders.extend(self.inline_set(x));
        let mut decls: Vec<DeclId> = Vec::new();
        for &y in &holders {
            for yd in self.physical_namespaces(y) {
                self.directive_decls_of(yd, &mut decls);
            }
        }
        decls.sort_unstable();
        decls.dedup();
        decls.retain(|&d| !self.removed(d) && before(d));
        if self.unplaced.get() && limit.is_none() {
            for &d in &decls {
                self.note(d);
                if !self.cf.rehome_ns.is_empty() && !self.rehomed_around(d).is_empty() {
                    self.refuse(NsViewError::Unanswerable(d));
                }
            }
        }
        let kept = decls.len();
        let mut positions: Vec<u32> = Vec::new();
        for &y in &holders {
            positions.extend_from_slice(&self.holder_adds(y).dirs);
        }
        positions.sort_unstable();
        positions.dedup();
        step(positions.len());
        for i in positions {
            let (t, d) = self.cf.add[i as usize];
            if ast.decls.get(d).kind() == DeclKind::UsingDirective {
                if !self.added_before(d, limit) {
                    continue;
                }
                if self.added_directive_same(d, self.norm(t)) {
                    decls.push(d);
                } else {
                    // Its written name, looked up from its new place,
                    // may name another namespace (or none).
                    self.refuse(NsViewError::Unanswerable(d));
                }
            }
        }
        for (i, d) in decls.into_iter().enumerate() {
            let Some(t) = ast.using_target(d) else { continue };
            if !self.cf.is_empty() && self.written_unsafe(d) {
                self.refuse(NsViewError::Unanswerable(d));
            }
            f(self.norm(NsRef::Real(t)), Some(d), i >= kept || self.layout_held(x, d));
        }
    }

    /// The `UsingDirective` declaration through which `x` nominates
    /// `target`.
    /// Indexed once per `(x, limit)` per query, so a lookup reaching
    /// many namespaces through `x`'s directives stays linear.
    fn directive_for(&self, x: NsRef, target: NsRef, limit: Option<LookupLimit>) -> Option<DeclId> {
        if let Some(index) = self.dir_index.borrow().get(&(x, limit)) {
            return index.get(&target).copied().flatten();
        }
        let mut index: HashMap<NsRef, Option<DeclId>> = HashMap::new();
        if !self.cf.is_empty() || limit.is_some() {
            self.edges(x, limit, &mut |t, d| {
                index.entry(t).or_insert(d);
            });
        } else if let NsRef::Real(xd) = x {
            for (t, d) in directive_decls_by_target(self.ast, xd) {
                index.insert(NsRef::Real(t), Some(d));
            }
        }
        let found = index.get(&target).copied().flatten();
        self.dir_index.borrow_mut().insert((x, limit), index);
        found
    }

    /// Accepted by a nested-name-specifier lookup: namespaces, aliases
    /// and types ([basic.lookup.qual.general]/1).
    pub(crate) fn nested_name_kind(&self, item: NsRef) -> bool {
        match item {
            NsRef::New(_) => true,
            NsRef::Real(d) => matches!(
                self.ast.decls.get(d).kind(),
                DeclKind::Namespace
                    | DeclKind::NamespaceAlias
                    | DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
                    | DeclKind::ClassTemplate
                    | DeclKind::Enum
                    | DeclKind::Typedef
                    | DeclKind::TypeAlias
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::UnresolvedUsingTypename
            ),
        }
    }

    /// The lookup of `name` in `n` (checked) under the view, seeing only
    /// what precedes `limit` when there is one (a using-declaration's
    /// recomputation). With `routes` (the query's own lookup, whose
    /// `how` is reported), a route the paste orders is refused
    /// ([`route_refusal`]).
    fn lookup(
        &self,
        n: NsRef,
        name: DeclName,
        accept: &dyn Fn(NsRef) -> bool,
        limit: Option<LookupLimit>,
        routes: bool,
    ) -> NsLookup {
        self.lookup_with(n, name, accept, limit, routes, Friends::Attached)
    }

    /// [`View::lookup`] with explicit [`Friends`] mode (WP-4001).
    pub(crate) fn lookup_with(
        &self,
        n: NsRef,
        name: DeclName,
        accept: &dyn Fn(NsRef) -> bool,
        limit: Option<LookupLimit>,
        routes: bool,
        friends: Friends,
    ) -> NsLookup {
        let ast = self.ast;
        let mut out = NsLookup::default();
        if let Err(d) = self.tag_name_stable(name) {
            tally(rule::ELABORATED_TAG);
            self.refuse(NsViewError::Unanswerable(d));
            return out;
        }
        let check = routes && !self.cf.is_empty();
        let mut reports: Vec<RouteReport> = Vec::new();
        let mut graph: Vec<(NsRef, NsRef, Option<DeclId>)> = Vec::new();
        // The entities reported, by their index in `out.found` (a map: an
        // overload set can be large).
        let mut entities: HashMap<NsRef, usize> = HashMap::new();
        let entity = |r: NsRef| match r {
            NsRef::Real(d) if ast.decls.get(d).kind() == DeclKind::Namespace => self.norm(r),
            NsRef::Real(d) => NsRef::Real(ast.first(d)),
            NsRef::New(_) => r,
        };
        // A later declaration of an entity already reported the same way
        // (an added redeclaration) replaces it: the latest is reported. An
        // entity both declared in the namespace and named by one of its
        // using-declarations (`using ::f;` in `::`) is reported as declared,
        // as the unit's table order gives it: a recomputed set is reported
        // whole at its first shadow, ahead of its place in the table.
        let later = |found: &mut NsFound, decl: NsRef, how: &NsHow| {
            if matches!(found.how, NsHow::UsingDecl(_)) && *how == NsHow::Own {
                found.decl = decl;
                found.how = how.clone();
            } else if let (NsRef::Real(old), NsRef::Real(new)) = (found.decl, decl)
                && new.index() > old.index()
                && found.how == *how
            {
                found.decl = decl;
            }
        };
        self.own_set(n, name, limit, accept, friends, &mut |decl, held| {
            if check {
                reports.push(self.route_report(n, entity(decl), &held));
            }
            let how = match held {
                NsHeld::Own => NsHow::Own,
                NsHeld::Inline { via } => NsHow::Inline { via },
                NsHeld::UsingDecl(u) => NsHow::UsingDecl(u),
            };
            match entities.entry(entity(decl)) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    later(&mut out.found[*e.get()], decl, &how);
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(out.found.len());
                    out.found.push(NsFound { decl, how });
                }
            }
        });
        if !out.found.is_empty() || (self.cf.is_empty() && ast.lookup.has_no_using_directives()) {
            if check && let Some(d) = route_refusal(n, &reports, &graph) {
                self.refuse(NsViewError::Unanswerable(d));
            }
            return out;
        }
        // `(namespace, the namespace whose directive nominated it)` per
        // visited namespace: the breadth-first walk's first visit is
        // through a shortest chain, the first in declaration order.
        let mut parents: HashMap<NsRef, NsRef> = HashMap::new();
        let mut first_dir: HashMap<NsRef, Option<DeclId>> = HashMap::new();
        walk_closure(
            n,
            ClosureOrder::BreadthFirst,
            |m, buf| {
                self.edges_all(m, limit, &mut |t, d, added| {
                    if check {
                        graph.push((m, t, if added { d } else { None }));
                    }
                    buf.push(t);
                });
            },
            |m, via| {
                parents.insert(m, via);
                let mut path: Option<Vec<NsRef>> = None;
                let mut hit = false;
                self.own_set(m, name, limit, accept, friends, &mut |decl, held| {
                    hit = true;
                    if check {
                        reports.push(self.route_report(m, entity(decl), &held));
                    }
                    let path = path.get_or_insert_with(|| chain(&parents, n, m)).clone();
                    let head = path[0];
                    let directive = *first_dir
                        .entry(head)
                        .or_insert_with(|| self.directive_for(n, head, limit));
                    let how = NsHow::Directive { path, directive, held };
                    match entities.entry(entity(decl)) {
                        std::collections::hash_map::Entry::Occupied(e) => {
                            later(&mut out.found[*e.get()], decl, &how);
                        }
                        std::collections::hash_map::Entry::Vacant(e) => {
                            e.insert(out.found.len());
                            out.found.push(NsFound { decl, how });
                        }
                    }
                });
                hit
            },
        );
        if check && let Some(d) = route_refusal(n, &reports, &graph) {
            self.refuse(NsViewError::Unanswerable(d));
        }
        out
    }

    /// Takes any refusal recorded on this view (used by `FriendView` when
    /// running nested lookups).
    pub(crate) fn take_fail(&self) -> Option<NsViewError> {
        self.fail.take()
    }

    /// True when the view's layout puts declaration `d` in `x`'s reach:
    /// its namespace is in `x`'s inline set in the view but not in the
    /// unit.
    fn layout_held(&self, x: NsRef, d: DeclId) -> bool {
        if !self.layout {
            return false;
        }
        if self.rename_layout.is_some() && self.rehomed_around(d).is_empty() {
            return false;
        }
        let h = semantic_namespace(self.ast, d);
        match x {
            NsRef::Real(xd) => {
                self.ns_primary(xd) != h && !inline_member_of(self.ast, h, self.ns_primary(xd))
            }
            NsRef::New(_) => true,
        }
    }

    /// The route by which namespace `m`'s own set holds `entity` as
    /// `held`, for [`route_refusal`].
    fn route_report(&self, m: NsRef, entity: NsRef, held: &NsHeld) -> RouteReport {
        let moved = |d: DeclId| self.is_moved(d).then_some(d);
        let (key, added) = match held {
            NsHeld::Own => ((0, None), entity_decl(entity).and_then(moved)),
            NsHeld::Inline { via } => (
                (1, Some(*via)),
                entity_decl(entity)
                    .and_then(|d| (self.layout_held(m, d) || self.is_moved(d)).then_some(d)),
            ),
            NsHeld::UsingDecl(u) => (
                (2, u.using_decl.or(u.shadow).map(NsRef::Real)),
                u.using_decl
                    .and_then(moved)
                    .or_else(|| u.shadow.and_then(moved))
                    .or_else(|| u.using_decl.filter(|&x| self.layout_held(m, x))),
            ),
        };
        RouteReport { entity, at: m, key, added }
    }
}

/// Route uniqueness (spec/ast.md §4.3.1): an entity of the result
/// reached by two or more routes, one of which uses an added edge (a
/// moved or added using-declaration or using-directive, also through
/// an inline set or transitively through directives), has a route
/// the paste decides: added and kept edges are ordered by where the
/// text goes. Returns the added declaration to refuse with. Routes
/// to a namespace of the walk are its incoming directives
/// (`graph`: `(from, to, the added directive)`) from the namespaces
/// the walk expanded; within a namespace, its distinct holdings.
/// Linear in the reports and edges.
fn route_refusal(
    n: NsRef,
    reports: &[RouteReport],
    graph: &[(NsRef, NsRef, Option<DeclId>)],
) -> Option<DeclId> {
    let mut indeg: HashMap<NsRef, u32> = HashMap::new();
    let mut succ: HashMap<NsRef, Vec<NsRef>> = HashMap::new();
    let mut tainted: HashMap<NsRef, DeclId> = HashMap::new();
    let mut taint_work: Vec<NsRef> = Vec::new();
    for &(from, to, added) in graph {
        step(1);
        if to == n {
            continue;
        }
        *indeg.entry(to).or_default() += 1;
        succ.entry(from).or_default().push(to);
        if let Some(d) = added
            && let std::collections::hash_map::Entry::Vacant(e) = tainted.entry(to)
        {
            e.insert(d);
            taint_work.push(to);
        }
    }
    // Tainted: reached through an added directive.
    while let Some(x) = taint_work.pop() {
        step(1);
        let d = tainted[&x];
        for &y in succ.get(&x).map_or(&[][..], Vec::as_slice) {
            if y != n
                && let std::collections::hash_map::Entry::Vacant(e) = tainted.entry(y)
            {
                e.insert(d);
                taint_work.push(y);
            }
        }
    }
    // Many: reached by two or more routes.
    let mut many: HashSet<NsRef> = HashSet::new();
    let mut work: Vec<NsRef> = indeg.iter().filter(|&(_, &k)| k >= 2).map(|(&x, _)| x).collect();
    many.extend(work.iter().copied());
    while let Some(x) = work.pop() {
        step(1);
        for &y in succ.get(&x).map_or(&[][..], Vec::as_slice) {
            if y != n && many.insert(y) {
                work.push(y);
            }
        }
    }
    // Per entity: its distinct routes, and an added one.
    let mut per: HashMap<NsRef, RouteTally> = HashMap::new();
    for r in reports {
        step(1);
        let e = per.entry(r.entity).or_default();
        e.0.insert((r.at, r.key));
        e.1 |= many.contains(&r.at);
        e.2 = e.2.or(r.added).or_else(|| tainted.get(&r.at).copied());
    }
    per.into_values().find_map(
        |(keys, many, added)| {
            if keys.len() >= 2 || many { added } else { None }
        },
    )
}

/// An entity's distinct routes, whether one reaches a namespace by
/// several, and an added declaration one uses.
type RouteTally = (HashSet<(NsRef, RouteKey)>, bool, Option<DeclId>);

/// How a namespace holds an entity, for [`route_refusal`]: `0`
/// declared there, `1` through inline namespace `via`, `2` through a
/// using-declaration (or shadow).
type RouteKey = (u8, Option<NsRef>);

/// One entity a lookup found, the namespace whose own set held it, how,
/// and the added declaration its holding uses (if any).
struct RouteReport {
    entity: NsRef,
    at: NsRef,
    key: RouteKey,
    added: Option<DeclId>,
}

/// The declaration `r` stands for, if real.
fn entity_decl(r: NsRef) -> Option<DeclId> {
    match r {
        NsRef::Real(d) => Some(d),
        NsRef::New(_) => None,
    }
}

/// True when declaration `d` (or its template pattern) is a friend
/// declaration.
pub(crate) fn is_friend_decl(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).misc().friend() != FriendKind::None
        || ast
            .template_info(d)
            .and_then(|i| i.pattern)
            .is_some_and(|p| ast.decls.get(p).misc().friend() != FriendKind::None)
}

fn in_export_decl(ast: &Ast, d: DeclId) -> bool {
    let mut c = ast.decls.lexical_ctx(d);
    for _ in 0..CHAIN_BOUND {
        let Some(x) = c else { return false };
        if ast.decls.get(x).kind() == DeclKind::Export {
            return true;
        }
        c = ast.decls.lexical_ctx(x);
    }
    true
}

pub(crate) fn fn_has_default_arg(ast: &Ast, f: &crate::decl::FunctionData) -> bool {
    ast.lists.iter::<DeclId>(f.params).any(|p| {
        ast.decls.param(p).is_some_and(|pd| {
            pd.default_arg.is_some() || pd.flags & ParamData::DEFAULT_ARG_PENDING != 0
        })
    })
}

#[derive(Default)]
struct DefaultArgAdds {
    by_entity: HashMap<(DefaultArgScope, DeclId), Vec<(DeclId, DeclId)>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct DefaultArgScope {
    ns: NsRef,
    class: Option<DeclId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DefaultArgRule {
    FnParam,
    FnTemplateParam,
    TemplateParamOrdered,
    TemplateParamUnordered,
}

fn is_default_arg_decl_kind(kind: DeclKind) -> bool {
    matches!(
        kind,
        DeclKind::Function
            | DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
    )
}

fn decl_has_any_default(ast: &Ast, d: DeclId) -> bool {
    if let Some(f) = fn_decl_of(ast, d)
        && let Some(fd) = ast.decls.function(f)
        && fn_has_default_arg(ast, fd)
    {
        return true;
    }
    if let Some(info) = ast.template_info(d) {
        let pl = ast.templates.param_list(info.params);
        if ast.lists.iter::<DeclId>(pl.params).any(|p| {
            ast.templates.defaults.contains(p) || ast.templates.inherited_defaults.contains(p)
        }) {
            return true;
        }
    }
    false
}

fn class_direct_body(ast: &Ast, d: DeclId) -> Option<DeclId> {
    match ast.decls.get(d).kind() {
        DeclKind::CXXRecord
        | DeclKind::ClassTemplateSpecialization
        | DeclKind::ClassTemplatePartialSpecialization => {
            ast.decls.member_list(d).is_some().then_some(d)
        }
        DeclKind::ClassTemplate => ast
            .template_info(d)
            .and_then(|i| i.pattern)
            .filter(|&p| ast.decls.member_list(p).is_some()),
        _ => None,
    }
}

fn collect_carried_default_decls(
    ast: &Ast,
    root: DeclId,
    out_members: &mut Vec<DeclId>,
    out_friends: &mut Vec<DeclId>,
) {
    use crate::decl::FriendTarget;
    let mut stack = vec![(root, 0u32)];
    while let Some((c, depth)) = stack.pop() {
        step(1);
        let Some(body) = class_direct_body(ast, c) else { continue };
        for m in ast.members(body) {
            step(1);
            let md = ast.decls.get(m);
            if md.has(DeclFlags::IMPLICIT) {
                continue;
            }
            let kind = md.kind();
            if kind == DeclKind::Friend {
                if let FriendTarget::Decl(fd) = ast.decls.friend_target(m)
                    && is_default_arg_decl_kind(ast.decls.get(fd).kind())
                    && ast.spec_info(fd).is_none()
                {
                    out_friends.push(fd);
                }
                continue;
            }
            if is_friend_decl(ast, m) {
                continue;
            }
            if is_default_arg_decl_kind(kind) && ast.spec_info(m).is_none() {
                out_members.push(m);
            }
            if depth < NEST_BOUND && class_direct_body(ast, m).is_some() {
                stack.push((m, depth + 1));
            }
        }
    }
}

fn enclosing_namespace(ast: &Ast, d: DeclId) -> DeclId {
    let mut c = d;
    for _ in 0..CHAIN_BOUND {
        if matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return ast.primary_context(c);
        }
        match ast.decls.get(c).ctx() {
            Some(p) => c = p,
            None => return ast.tu,
        }
    }
    ast.tu
}

struct WrittenDefaults {
    written: Vec<bool>,
    is_pack: Vec<bool>,
    any_default: bool,
    unknown_pending: bool,
}

impl WrittenDefaults {
    fn has_written(&self) -> bool {
        self.written.iter().any(|&b| b)
    }
}

struct DefaultArgOcc {
    decl: DeclId,
    paste_decl: DeclId,
    added: bool,
    loc: Option<Loc>,
    info: WrittenDefaults,
}

fn fn_decl_of(ast: &Ast, d: DeclId) -> Option<DeclId> {
    match ast.decls.get(d).kind() {
        DeclKind::Function => Some(d),
        DeclKind::FunctionTemplate => ast.template_info(d).and_then(|i| i.pattern),
        _ => None,
    }
}

/// Computes which template parameters of template declaration `r` have default
/// template arguments *written* on `r` itself (`TemplateTables::defaults`),
/// rather than inherited from an earlier redeclaration
/// (`[temp.param]/12,14`, WP-4776).
fn written_template_default_info(ast: &Ast, r: DeclId) -> Option<WrittenDefaults> {
    let info = ast.template_info(r)?;
    let pl = ast.templates.param_list(info.params);
    let params: Vec<DeclId> = ast.lists.iter::<DeclId>(pl.params).collect();
    let mut written = vec![false; params.len()];
    let mut is_pack = vec![false; params.len()];
    let mut any_default = false;
    for (i, &p) in params.iter().enumerate() {
        is_pack[i] = ast.template_parm(p).is_some_and(|tp| tp.pack);
        if ast.templates.defaults.get(p).is_some() {
            written[i] = true;
            any_default = true;
        } else if ast.templates.inherited_defaults.contains(p) {
            any_default = true;
        }
    }
    Some(WrittenDefaults { written, is_pack, any_default, unknown_pending: false })
}

/// Computes which parameters of function or function-template declaration `r`
/// (part of entity `ent`) have default arguments *written* on `r` itself,
/// rather than inherited from an earlier redeclaration in the same namespace
/// (`[dcl.fct.default]/4`, WP-4775).
fn written_default_info(ast: &Ast, ent: DeclId, r: DeclId) -> Option<WrittenDefaults> {
    let f = fn_decl_of(ast, r)?;
    let fd = ast.decls.function(f)?;
    let r_home = semantic_namespace(ast, r);
    let params: Vec<DeclId> = ast.lists.iter::<DeclId>(fd.params).collect();
    let mut written = vec![false; params.len()];
    let mut is_pack = vec![false; params.len()];
    let mut any_default = false;
    let mut unknown_pending = false;
    for (i, &p) in params.iter().enumerate() {
        let pd = ast.decls.param(p)?;
        is_pack[i] = pd.flags & ParamData::PACK != 0;
        if let Some(e) = pd.default_arg {
            any_default = true;
            let inherited = ast.redecls_of(ent).any(|prev| {
                prev.index() < r.index()
                    && !ast.decls.get(prev).misc().local_extern()
                    && semantic_namespace(ast, prev) == r_home
                    && fn_decl_of(ast, prev)
                        .and_then(|pf| ast.decls.function(pf))
                        .and_then(|pfd| ast.lists.at::<DeclId>(pfd.params, i))
                        .and_then(|pp| ast.decls.param(pp))
                        .is_some_and(|ppd| ppd.default_arg == Some(e))
            });
            if !inherited {
                written[i] = true;
            }
        } else if pd.flags & ParamData::DEFAULT_ARG_PENDING != 0 {
            any_default = true;
            unknown_pending = true;
            written[i] = true;
        }
    }
    Some(WrittenDefaults { written, is_pack, any_default, unknown_pending })
}

fn is_default_suffix(acc: &[bool], is_pack: &[bool]) -> bool {
    let Some(first) = acc.iter().position(|&b| b) else {
        return true;
    };
    acc.iter().zip(is_pack).skip(first + 1).all(|(&has, &pack)| has || pack)
}

fn compare_default_arg_occs(
    sm: &kiln_source::SourceManager,
    a: &DefaultArgOcc,
    b: &DefaultArgOcc,
) -> std::cmp::Ordering {
    let la = a.loc.unwrap();
    let lb = b.loc.unwrap();
    if crate::exact_map::is_before_in_tu(sm, la, lb) {
        std::cmp::Ordering::Less
    } else if crate::exact_map::is_before_in_tu(sm, lb, la) {
        std::cmp::Ordering::Greater
    } else {
        match (a.added, b.added) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.decl.index().cmp(&b.decl.index()),
        }
    }
}

/// The namespace (primary) declaration `d` is a member of, past
/// transparent contexts (`extern "C"` blocks, `export`, unscoped
/// enumerations).
pub(crate) fn semantic_namespace(ast: &Ast, d: DeclId) -> DeclId {
    let mut c = ast.decls.get(d).ctx().unwrap_or(ast.tu);
    for _ in 0..CHAIN_BOUND {
        if !ast.is_transparent(c) {
            break;
        }
        match ast.decls.get(c).ctx() {
            Some(p) => c = p,
            None => break,
        }
    }
    ast.primary_context(c)
}

/// True when namespace `y` (primary) is in namespace `x`'s inline
/// namespace set in the unit (not the view).
fn inline_member_of(ast: &Ast, y: DeclId, x: DeclId) -> bool {
    let mut cur = y;
    for _ in 0..CHAIN_BOUND {
        if cur == x {
            return cur != y;
        }
        let inline = ast.decls.namespace(cur).is_some_and(NamespaceData::is_inline);
        match ast.decls.get(cur).ctx() {
            Some(p) if inline => cur = ast.primary_context(ast.redecl_context(p)),
            _ => return false,
        }
    }
    false
}

/// Appends the `UsingDirective` declarations among the members of
/// namespace (or translation unit) `n` (primary, every reopening),
/// through `extern "C++"` and `export` blocks; not those of its inline
/// namespaces.
fn directive_decls(ast: &Ast, n: DeclId, out: &mut Vec<DeclId>) {
    let reopenings: Vec<DeclId> = if ast.decls.get(n).kind() == DeclKind::Namespace {
        ast.redecls_of(n).collect()
    } else {
        vec![n]
    };
    let mut ctxs = reopenings;
    while let Some(c) = ctxs.pop() {
        if ast.decls.member_list(c).is_none() {
            continue;
        }
        for m in ast.members(c) {
            match ast.decls.get(m).kind() {
                DeclKind::UsingDirective => out.push(m),
                DeclKind::LinkageSpec | DeclKind::Export => ctxs.push(m),
                _ => {}
            }
        }
    }
}

/// The earliest `UsingDirective` declaration nominating each namespace
/// (by its first declaration) among the members of namespace `n`
/// (primary) and of its inline namespace set in the unit. Linear in
/// their members.
fn directive_decls_by_target(ast: &Ast, n: DeclId) -> HashMap<DeclId, DeclId> {
    let mut spaces = vec![n];
    let mut seen: HashSet<DeclId> = HashSet::from([n]);
    let mut i = 0;
    let mut decls = Vec::new();
    while let Some(&s) = spaces.get(i) {
        i += 1;
        for &c in ast.lookup.inline_children(s) {
            if seen.insert(c) {
                spaces.push(c);
            }
        }
        directive_decls(ast, s, &mut decls);
    }
    let mut out: HashMap<DeclId, DeclId> = HashMap::new();
    for m in decls {
        if let Some(t) = ast.using_target(m) {
            let e = out.entry(ast.first(t)).or_insert(m);
            *e = (*e).min(m);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_source::Loc;
    use kiln_source::symbol::Interner;

    use super::*;
    use crate::QualType;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl::FnSpec;
    use crate::types::{ExcSpec, FuncInfo, TargetTypes, TypeContext};

    #[test]
    fn regroup_memo_preserves_inner_refusal_when_another_fail_is_pending() {
        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        let tu = ast.tu;
        let fn_ty = ast.types.function(QualType::VOID, &[], FuncInfo::new(), ExcSpec::None);
        let n_sym = interner.intern("N");
        let m_sym = interner.intern("M");
        let f_sym = interner.intern("f");
        let f_name = DeclName::ident(f_sym);

        let (n, m, f1) = {
            let mut b = AstBuilder::new(&mut ast);
            let n =
                b.namespace(DeclHead::new(tu, DeclName::ident(n_sym), Loc::INVALID), false, None);
            let m =
                b.namespace(DeclHead::new(tu, DeclName::ident(m_sym), Loc::INVALID), false, None);
            let f1 = b.function(
                DeclHead::new(n, f_name, Loc::INVALID),
                DeclKind::Function,
                fn_ty,
                FnSpec::new(),
                None,
            );
            (n, m, f1)
        };

        let cf = NsCounterfactual { rehome_ns: &[(n, NsRef::Real(m))], ..NsCounterfactual::NONE };
        let view = View::new_for_test(&ast, &cf);
        let limit = Some(LookupLimit::Site(exact::ExactSite::test_site(Loc::INVALID)));

        // Trigger check_regrouping while another refusal is already pending.
        // `before_limit` refuses `Unanswerable(f1)` because `n` is rehomed
        // and returns `false`, so `regrouping_refusal` returns `None`.
        view.refuse(NsViewError::UsingNamesNothing(m));
        view.check_regrouping(n, f_name, limit);
        assert_eq!(view.finish(()), Err(NsViewError::UsingNamesNothing(m)));

        // A subsequent check for the same `(n, f_name, limit)` must replay
        // the inner refusal rather than reading a dropped `None` from the memo.
        view.check_regrouping(n, f_name, limit);
        assert_eq!(view.finish(()), Err(NsViewError::Unanswerable(f1)));
    }

    /// WP-4707 (`[dcl.meaning.general]`, `[basic.lookup.general]`,
    /// `[lex.phases]`, `[cpp.replace]`): dropping a written-reference row from
    /// `rows_covering` triggers the `View::stable` coverage tripwire and fails
    /// closed with `rule::COVERAGE`.
    #[test]
    fn coverage_tripwire_refuses_when_row_is_dropped_from_view_stable() {
        use crate::decl_extents::{DeclEnd, DeclExtent};
        use crate::written_refs::{RefLookup, RefQualifier, WrittenRef};
        use kiln_source::SourceManager;

        let sm = SourceManager::new();
        let file = sm
            .add_virtual("tripwire.cpp", "using T = int; using U = long; using T2 = T;".to_owned())
            .expect("virtual file");
        let loc = |off: u32| sm.loc(file, off);

        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        ast.written_refs.set_on(true);
        ast.decl_extents.set_on(true);
        let tu = ast.tu;
        let base_sym = interner.intern("T");
        let benign_sym = interner.intern("U");
        let alias_sym = interner.intern("T2");

        let (base_decl, benign_decl, alias_decl) = {
            let mut b = AstBuilder::new(&mut ast);
            let base = b.typedef(
                DeclHead::new(tu, DeclName::ident(base_sym), loc(6)),
                DeclKind::TypeAlias,
                QualType::INT,
                None,
            );
            let base_ty = b.ast.types.typedef_type(base, QualType::INT);
            let benign = b.typedef(
                DeclHead::new(tu, DeclName::ident(benign_sym), loc(21)),
                DeclKind::TypeAlias,
                QualType::LONG,
                None,
            );
            let alias = b.typedef(
                DeclHead::new(tu, DeclName::ident(alias_sym), loc(37)),
                DeclKind::TypeAlias,
                QualType::new(base_ty, 0),
                None,
            );
            (base, benign, alias)
        };

        let make_ext = |lo: u32, hi: u32, nlo: u32, nhi: u32| DeclExtent {
            full: Span::new(loc(lo), loc(hi)),
            own: Span::new(loc(lo), loc(hi)),
            name: Span::new(loc(nlo), loc(nhi)),
            body: Span::INVALID,
            qual: Loc::INVALID,
            specs_end: Loc::INVALID,
            end: DeclEnd::Semi,
            order_exempt: false,
        };
        ast.decl_extents.set(base_decl, make_ext(0, 14, 6, 7));
        ast.decl_extents.set(benign_decl, make_ext(15, 30, 21, 22));
        ast.decl_extents.set(alias_decl, make_ext(31, 44, 37, 39));

        let t_row = ast
            .written_refs
            .push(WrittenRef {
                range: Span::new(loc(42), loc(43)),
                enclosing: Some(alias_decl),
                entity: Some(base_decl),
                found: Some(base_decl),
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                how: RefLookup::Unqualified,
                flags: 0,
                extra_flags: 0,
            })
            .expect("push T row");

        // Benign counterfactual adding `U` at TU (does not touch `T`).
        ast.written_refs.begin_ns_layout();
        ast.finish_ns_layout(&sm, &interner, kiln_lex::LexOptions::default(), Vec::new(), None);
        let cf =
            NsCounterfactual { add: &[(NsRef::Real(tu), benign_decl)], ..NsCounterfactual::NONE };
        let exact = Box::new(ExactPositions::new_for_test(&sm));
        let view = View::init(&ast, &cf, Some(exact)).expect("valid test counterfactual");
        let opts = StableOpts { force_recheck: true, ..StableOpts::LOOKUP };

        // Baseline: `T` row is present, so `T2` certifies.
        assert_eq!(view.stable_result(alias_decl, NsRef::Real(tu), opts), Ok(()));

        // Clear memo, drop `t_row` via test hook: tripwire MUST refuse with `rule::COVERAGE`.
        view.stable_memo.borrow_mut().clear();
        TEST_DROP_STABLE_ROW.with(|slot| slot.set(Some(t_row)));
        let res = view.stable_result(alias_decl, NsRef::Real(tu), opts);
        TEST_DROP_STABLE_ROW.with(|slot| slot.set(None));
        assert_eq!(res, Err(rule::COVERAGE));
    }
}
