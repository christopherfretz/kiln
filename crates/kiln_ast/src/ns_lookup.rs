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
//! applies the hiding and the directive closure; the client does not.
//! [`resolve_ns_path`] names a namespace under the view and [`ns_closure`]
//! lists the namespaces a lookup walks.
//!
//! The closure walk itself is [`walk_closure`], which sema's qualified
//! lookup uses too ([`walk_using_directive_closure`]), so the two cannot
//! diverge. Point of declaration does not matter here (end-of-unit
//! answer); a position-aware variant is WP-3696 package 5a.
#![warn(missing_docs)]

use std::collections::VecDeque;

use kiln_source::symbol::Symbol;

use crate::Ast;
use crate::decl::{DeclKind, NamespaceData};
use crate::ids::DeclId;
use crate::lookup::LookupFlags;
use crate::names::DeclName;

/// The bound on every walk up a chain of enclosing namespaces (a
/// counterfactual re-homing can make a cycle).
const CHAIN_BOUND: usize = 4096;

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
/// never (a cycle back to it ends there).
pub fn walk_closure<N: Copy + PartialEq>(
    start: N,
    order: ClosureOrder,
    mut edges: impl FnMut(N, &mut Vec<N>),
    mut visit: impl FnMut(N, N) -> bool,
) {
    let mut seen = vec![start];
    let mut buf = Vec::new();
    edges(start, &mut buf);
    match order {
        ClosureOrder::DepthFirst => {
            let mut work: Vec<(N, N)> = buf.iter().rev().map(|&n| (n, start)).collect();
            while let Some((n, via)) = work.pop() {
                if seen.contains(&n) {
                    continue;
                }
                seen.push(n);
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
                if seen.contains(&n) {
                    continue;
                }
                seen.push(n);
                if !visit(n, via) {
                    buf.clear();
                    edges(n, &mut buf);
                    work.extend(buf.iter().map(|&m| (m, n)));
                }
            }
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
/// into [`NsCounterfactual::new_ns`]). In results, `Real` holds the
/// namespace's first declaration, or for a found declaration the
/// declaration itself.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum NsRef {
    /// A namespace (or, in [`NsFound::decl`], a declaration) of the unit.
    Real(DeclId),
    /// The namespace `NsCounterfactual::new_ns[i]`.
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

/// A hypothetical change to the unit for [`lookup_in_namespace`],
/// [`resolve_ns_path`] and [`ns_closure`]: the lookup is answered as if
/// the namespaces of `new_ns` existed, each namespace of `rehome_ns` were
/// a member of its new parent (keeping its identity and its whole
/// content), each `add` declaration were a member of its namespace and
/// each `remove` declaration were absent. A move is an `add` at the
/// destination plus a `remove` at the source. The default is the empty
/// view: the plain answer.
#[derive(Clone, Copy, Debug, Default)]
pub struct NsCounterfactual<'a> {
    /// Namespaces that do not exist in the unit.
    pub new_ns: &'a [NewNs],
    /// `(namespace, new parent)`: the namespace leaves its parent (its
    /// name is no longer a member there) and becomes a member of the new
    /// parent, with its content, its using-directives and its inline
    /// namespaces. The last entry for a namespace wins.
    pub rehome_ns: &'a [(DeclId, NsRef)],
    /// `(namespace, declaration)`: the declaration is a member of the
    /// namespace. A declaration is matched by its own name and hides the
    /// namespace's directive closure like any own declaration; a
    /// `UsingDirective` adds the directive (a namespace alias as its
    /// target resolves); a `Using` brings its shadows (each found as
    /// [`NsHeld::UsingDecl`]); a `NamespaceAlias` is found by its name
    /// (and [`resolve_ns_path`] follows it). Never subject to `remove`.
    pub add: &'a [(NsRef, DeclId)],
    /// Declarations treated as absent from wherever the unit declares
    /// them: a table entry is dropped when it is a declaration of the same
    /// entity (same first declaration); removing a `Using` drops its
    /// shadows, removing a `UsingDirective` drops that directive (the
    /// namespace still nominates the target if another directive of it
    /// does). A using-shadow is its own entity: removing a target keeps
    /// its shadows.
    pub remove: &'a [DeclId],
}

impl NsCounterfactual<'_> {
    /// No change: the plain end-of-unit answer.
    pub const NONE: NsCounterfactual<'static> =
        NsCounterfactual { new_ns: &[], rehome_ns: &[], add: &[], remove: &[] };

    /// True when it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.new_ns.is_empty()
            && self.rehome_ns.is_empty()
            && self.add.is_empty()
            && self.remove.is_empty()
    }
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
    /// Introduced by a using-declaration: `shadow` is the `UsingShadow`
    /// (whose context says which namespace of the set holds it).
    UsingDecl {
        /// The using-shadow.
        shadow: DeclId,
    },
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
    UsingDecl {
        /// The using-shadow; the found declaration is its target.
        shadow: DeclId,
    },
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
    /// a using-shadow's target; `New(i)`, a namespace the view creates,
    /// found by its name.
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
/// same way. Overload sets are returned whole; nothing is resolved. Point
/// of declaration does not matter (end-of-unit answer; a position-aware
/// variant is WP-3696 package 5a). Computed from the existing tables,
/// nothing is stored. An `ns` that names no namespace finds nothing.
pub fn lookup_in_namespace(
    ast: &Ast,
    ns: NsRef,
    name: DeclName,
    cf: &NsCounterfactual<'_>,
) -> NsLookup {
    View::new(ast, cf).lookup(ns, name, &|_| true)
}

/// The namespace `path` names from namespace `from` under view `cf`
/// (`acme::a` is `resolve_ns_path(ast, cf, tu, [acme, a])`): each
/// component is looked up as a nested-name-specifier
/// ([basic.lookup.qual.general]/1: only namespaces and types are
/// considered) with [`lookup_in_namespace`]'s rule, following namespace
/// aliases. `None` when a component finds no namespace, finds a type, or
/// finds two different namespaces. An empty path is `from`.
pub fn resolve_ns_path(
    ast: &Ast,
    cf: &NsCounterfactual<'_>,
    from: NsRef,
    path: &[Symbol],
) -> Option<NsRef> {
    let v = View::new(ast, cf);
    let mut cur = v.norm(from)?;
    for &sym in path {
        let r = v.lookup(cur, DeclName::ident(sym), &|item| v.nested_name_kind(item));
        let mut next: Option<NsRef> = None;
        for f in &r.found {
            let n = match f.decl {
                NsRef::New(i) => NsRef::New(i),
                NsRef::Real(d) => match ast.decls.get(d).kind() {
                    DeclKind::Namespace | DeclKind::NamespaceAlias => v.norm(f.decl)?,
                    _ => return None,
                },
            };
            if next.is_some_and(|m| m != n) {
                return None;
            }
            next = Some(n);
        }
        cur = next?;
    }
    Some(cur)
}

/// The namespaces a lookup in `ns` under view `cf` walks when `ns` itself
/// declares nothing and no namespace of the closure stops the walk: every
/// namespace of `ns`'s using-directive closure, `ns` excluded, in
/// [`lookup_in_namespace`]'s walk order (breadth first), each with its
/// path (as [`NsHow::Directive`]'s: a shortest chain, the first in
/// declaration order).
pub fn ns_closure(ast: &Ast, ns: NsRef, cf: &NsCounterfactual<'_>) -> Vec<(NsRef, Vec<NsRef>)> {
    let v = View::new(ast, cf);
    let Some(n) = v.norm(ns) else { return Vec::new() };
    let mut parents: Vec<(NsRef, NsRef)> = Vec::new();
    walk_closure(
        n,
        ClosureOrder::BreadthFirst,
        |m, out| v.edges(m, &mut |t, _| out.push(t)),
        |m, via| {
            parents.push((m, via));
            false
        },
    );
    parents.iter().map(|&(m, _)| (m, chain(&parents, n, m))).collect()
}

/// The chain of namespaces from `n` (excluded) to `m` through the
/// recorded parents.
fn chain(parents: &[(NsRef, NsRef)], n: NsRef, m: NsRef) -> Vec<NsRef> {
    let mut path = vec![m];
    let mut cur = m;
    while let Some(&(_, via)) = parents.iter().find(|(x, _)| *x == cur) {
        if via == n || path.len() > parents.len() {
            break;
        }
        path.push(via);
        cur = via;
    }
    path.reverse();
    path
}

/// The unit under a counterfactual.
struct View<'a, 'c> {
    ast: &'a Ast,
    cf: &'c NsCounterfactual<'c>,
    /// `new_ns` or `rehome_ns` is not empty: the namespace tree (and with
    /// it the inline namespace sets) differs from the unit's.
    layout: bool,
    /// The using-directives differ from the unit's tables: `layout`, or a
    /// `UsingDirective` is added or removed.
    dirs: bool,
}

impl<'a, 'c> View<'a, 'c> {
    fn new(ast: &'a Ast, cf: &'c NsCounterfactual<'c>) -> Self {
        let layout = !cf.new_ns.is_empty() || !cf.rehome_ns.is_empty();
        let is_dir = |d: DeclId| ast.decls.get(d).kind() == DeclKind::UsingDirective;
        let dirs = layout
            || cf.add.iter().any(|&(_, d)| is_dir(d))
            || cf.remove.iter().any(|&d| is_dir(d));
        View { ast, cf, layout, dirs }
    }

    /// The primary namespace a declaration of a namespace (or an alias)
    /// names.
    fn ns_primary(&self, d: DeclId) -> DeclId {
        let ast = self.ast;
        ast.primary_context(ast.redecl_context(ast.resolve_alias(d)))
    }

    /// `r` as the view names namespaces; `None` for an index past
    /// `new_ns`.
    fn norm(&self, r: NsRef) -> Option<NsRef> {
        match r {
            NsRef::Real(d) => Some(NsRef::Real(self.ns_primary(d))),
            NsRef::New(i) => ((i as usize) < self.cf.new_ns.len()).then_some(r),
        }
    }

    /// The enclosing namespace of `y` in the view.
    fn parent(&self, y: NsRef) -> Option<NsRef> {
        match y {
            NsRef::New(i) => self.cf.new_ns.get(i as usize).and_then(|n| self.norm(n.parent)),
            NsRef::Real(d) => {
                if let Some(&(_, p)) =
                    self.cf.rehome_ns.iter().rev().find(|&&(r, _)| self.ns_primary(r) == d)
                {
                    return self.norm(p);
                }
                if d == self.ast.tu || self.ast.decls.get(d).kind() != DeclKind::Namespace {
                    return None;
                }
                Some(NsRef::Real(semantic_namespace(self.ast, d)))
            }
        }
    }

    fn is_inline(&self, y: NsRef) -> bool {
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
    fn inline_set(&self, x: NsRef) -> Vec<NsRef> {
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

    /// True when table entry `d` is absent from the view: removed, a
    /// shadow of a removed using-declaration, or a re-homed namespace's
    /// name in its old parent.
    fn removed(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let e = ast.first(d);
        if self.cf.remove.iter().any(|&r| ast.first(r) == e) {
            return true;
        }
        if let Some(u) = ast.shadow_using(d)
            && self.cf.remove.contains(&u)
        {
            return true;
        }
        ast.decls.get(d).kind() == DeclKind::Namespace
            && self.cf.rehome_ns.iter().any(|&(r, _)| self.ns_primary(r) == e)
    }

    /// Calls `f(item, held)` for each declaration namespace `x` holds
    /// under `name` in the view, `accept`ed ones only: its table entries
    /// (inline namespace set included, `ADL_ONLY` and absent entries
    /// skipped) in table order; with a changed layout, the entries of
    /// namespaces moved into its inline set, re-homed and new namespaces
    /// named `name`; then the `add`s for `x` or its inline set, in `add`
    /// order. A using-shadow is reported as its target.
    fn own_set(
        &self,
        x: NsRef,
        name: DeclName,
        accept: &dyn Fn(NsRef) -> bool,
        f: &mut dyn FnMut(NsRef, NsHeld),
    ) {
        let ast = self.ast;
        let cf = self.cf;
        let emit = |d: DeclId, held: NsHeld, f: &mut dyn FnMut(NsRef, NsHeld)| {
            let (item, held) = match ast.decls.get(d).kind() {
                DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                    (NsRef::Real(ast.strip_shadow(d)), NsHeld::UsingDecl { shadow: d })
                }
                _ => (NsRef::Real(d), held),
            };
            if accept(item) {
                f(item, held);
            }
        };
        let gone = |d: DeclId, flags: LookupFlags| {
            flags.contains(LookupFlags::ADL_ONLY) || (!cf.is_empty() && self.removed(d))
        };
        if let NsRef::Real(xd) = x {
            for (d, flags) in ast.lookup.lookup_local(xd, name).iter_with_flags() {
                if gone(d, flags) {
                    continue;
                }
                let held = if flags.contains(LookupFlags::VIA_INLINE) {
                    let h = NsRef::Real(semantic_namespace(ast, d));
                    if self.layout && self.holds(h, x).is_none() {
                        continue;
                    }
                    NsHeld::Inline { via: h }
                } else {
                    NsHeld::Own
                };
                emit(d, held, f);
            }
        }
        if self.layout {
            for y in self.inline_set(x) {
                let NsRef::Real(yd) = y else { continue };
                if let NsRef::Real(xd) = x
                    && inline_member_of(ast, yd, xd)
                {
                    // Already in `x`'s table as `VIA_INLINE` entries.
                    continue;
                }
                for (d, flags) in ast.lookup.lookup_local(yd, name).iter_with_flags() {
                    if !flags.contains(LookupFlags::VIA_INLINE) && !gone(d, flags) {
                        emit(d, NsHeld::Inline { via: y }, f);
                    }
                }
            }
            for &(r, p) in cf.rehome_ns {
                let r = self.ns_primary(r);
                if ast.decls.get(r).name() == name
                    && self.parent(NsRef::Real(r)) == self.norm(p)
                    && let Some(held) = self.norm(p).and_then(|p| self.holds(p, x))
                {
                    let item = NsRef::Real(ast.latest(r));
                    if accept(item) {
                        f(item, held);
                    }
                }
            }
            for (i, n) in cf.new_ns.iter().enumerate() {
                if DeclName::ident(n.name) == name
                    && let Some(held) = self.norm(n.parent).and_then(|p| self.holds(p, x))
                {
                    let item = NsRef::New(i as u32);
                    if accept(item) {
                        f(item, held);
                    }
                }
            }
        }
        for &(t, d) in cf.add {
            match ast.decls.get(d).kind() {
                DeclKind::UsingDirective => {}
                DeclKind::Using | DeclKind::UsingEnum => {
                    for s in ast.using_shadows(d) {
                        if ast.decls.get(s).name() == name
                            && let Some(held) = self.norm(t).and_then(|t| self.holds(t, x))
                        {
                            emit(s, held, f);
                        }
                    }
                }
                _ => {
                    if ast.decls.get(d).name() == name
                        && let Some(held) = self.norm(t).and_then(|t| self.holds(t, x))
                    {
                        emit(d, held, f);
                    }
                }
            }
        }
    }

    /// Calls `f(target, directive)` for each namespace `x`'s
    /// using-directives (its inline set's included) nominate in the view,
    /// once each, in declaration order (`add`ed ones last, in `add`
    /// order). `directive` is the `UsingDirective` declaration when the
    /// view had to read the declarations (else `None`: the unit's tables).
    fn edges(&self, x: NsRef, f: &mut dyn FnMut(NsRef, Option<DeclId>)) {
        let ast = self.ast;
        if !self.dirs {
            if let NsRef::Real(xd) = x {
                for &t in ast.lookup.using_directives(xd) {
                    f(NsRef::Real(t), None);
                }
            }
            return;
        }
        let mut holders = vec![x];
        holders.extend(self.inline_set(x));
        let mut decls: Vec<DeclId> = Vec::new();
        for &y in &holders {
            if let NsRef::Real(yd) = y {
                directive_decls(ast, yd, &mut decls);
            }
        }
        decls.sort_unstable();
        decls.dedup();
        decls.retain(|d| !self.cf.remove.contains(d));
        for &(t, d) in self.cf.add {
            if ast.decls.get(d).kind() == DeclKind::UsingDirective
                && self.norm(t).is_some_and(|t| holders.contains(&t))
            {
                decls.push(d);
            }
        }
        let mut seen: Vec<NsRef> = Vec::new();
        for d in decls {
            let Some(t) = ast.using_target(d) else { continue };
            let t = NsRef::Real(self.ns_primary(t));
            if !seen.contains(&t) {
                seen.push(t);
                f(t, Some(d));
            }
        }
    }

    /// The `UsingDirective` declaration through which `x` nominates
    /// `target`.
    fn directive_for(&self, x: NsRef, target: NsRef) -> Option<DeclId> {
        if self.dirs {
            let mut found = None;
            self.edges(x, &mut |t, d| {
                if t == target && found.is_none() {
                    found = d;
                }
            });
            return found;
        }
        match (x, target) {
            (NsRef::Real(xd), NsRef::Real(td)) => directive_decl(self.ast, xd, td),
            _ => None,
        }
    }

    /// Accepted by a nested-name-specifier lookup: namespaces, aliases
    /// and types ([basic.lookup.qual.general]/1).
    fn nested_name_kind(&self, item: NsRef) -> bool {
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

    fn lookup(&self, ns: NsRef, name: DeclName, accept: &dyn Fn(NsRef) -> bool) -> NsLookup {
        let ast = self.ast;
        let mut out = NsLookup::default();
        let Some(n) = self.norm(ns) else { return out };
        let mut entities: Vec<NsRef> = Vec::new();
        let entity = |r: NsRef| match r {
            NsRef::Real(d) => NsRef::Real(ast.first(d)),
            NsRef::New(_) => r,
        };
        self.own_set(n, name, accept, &mut |decl, held| {
            let e = entity(decl);
            if !entities.contains(&e) {
                entities.push(e);
                let how = match held {
                    NsHeld::Own => NsHow::Own,
                    NsHeld::Inline { via } => NsHow::Inline { via },
                    NsHeld::UsingDecl { shadow } => NsHow::UsingDecl { shadow },
                };
                out.found.push(NsFound { decl, how });
            }
        });
        if !out.found.is_empty() || (!self.dirs && ast.lookup.has_no_using_directives()) {
            return out;
        }
        // `(namespace, the namespace whose directive nominated it)` per
        // visited namespace: the breadth-first walk's first visit is
        // through a shortest chain, the first in declaration order.
        let mut parents: Vec<(NsRef, NsRef)> = Vec::new();
        let mut first_dir: Vec<(NsRef, Option<DeclId>)> = Vec::new();
        walk_closure(
            n,
            ClosureOrder::BreadthFirst,
            |m, buf| self.edges(m, &mut |t, _| buf.push(t)),
            |m, via| {
                parents.push((m, via));
                let mut path: Option<Vec<NsRef>> = None;
                let mut hit = false;
                self.own_set(m, name, accept, &mut |decl, held| {
                    hit = true;
                    let e = entity(decl);
                    if entities.contains(&e) {
                        return;
                    }
                    entities.push(e);
                    let path = path.get_or_insert_with(|| chain(&parents, n, m)).clone();
                    let head = path[0];
                    let known = first_dir.iter().find(|(h, _)| *h == head).map(|&(_, d)| d);
                    let directive = known.unwrap_or_else(|| {
                        let d = self.directive_for(n, head);
                        first_dir.push((head, d));
                        d
                    });
                    out.found
                        .push(NsFound { decl, how: NsHow::Directive { path, directive, held } });
                });
                hit
            },
        );
        out
    }
}

/// The namespace (primary) a declaration is a member of, past transparent
/// contexts (`extern "C"` blocks, `export`, unscoped enumerations).
fn semantic_namespace(ast: &Ast, d: DeclId) -> DeclId {
    let mut c = ast.decls.get(ast.first(d)).ctx().unwrap_or(ast.tu);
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

/// The earliest `UsingDirective` declaration nominating `target` among
/// the members of namespace `n` (primary) and of its inline namespace set
/// in the unit.
fn directive_decl(ast: &Ast, n: DeclId, target: DeclId) -> Option<DeclId> {
    let mut spaces = vec![n];
    let mut i = 0;
    let mut decls = Vec::new();
    while let Some(&s) = spaces.get(i) {
        i += 1;
        for &c in ast.lookup.inline_children(s) {
            if !spaces.contains(&c) {
                spaces.push(c);
            }
        }
        directive_decls(ast, s, &mut decls);
    }
    decls.into_iter().filter(|&m| ast.using_target(m).map(|t| ast.first(t)) == Some(target)).min()
}
