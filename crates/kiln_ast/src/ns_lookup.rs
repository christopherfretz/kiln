//! Qualified lookup into a namespace on the finished unit
//! ([namespace.qual]/2; spec/ast.md §4.3.1, WP-3848).
//!
//! [`lookup_in_namespace`] answers `N::name` from the `Ast` alone, after
//! the translation unit, with no live sema: the found set of
//! [namespace.qual]/2 as of the end of the unit, each declaration with
//! how it became visible ([`NsHow`]). A counterfactual input
//! ([`NsCounterfactual`]) answers what the lookup would find if
//! declarations were added to or removed from namespaces (a tooling
//! client moving a declaration), with the same hiding and closure rule.
//!
//! The using-directive closure walk itself is
//! [`walk_using_directive_closure`], which sema's qualified lookup uses
//! too, so the two cannot diverge. Point of declaration does not matter
//! here (end-of-unit answer); a position-aware variant is WP-3696
//! package 5a.
#![warn(missing_docs)]

use std::collections::VecDeque;

use crate::Ast;
use crate::decl::DeclKind;
use crate::ids::DeclId;
use crate::lookup::LookupFlags;
use crate::names::DeclName;

/// The order in which [`walk_using_directive_closure`] visits the
/// nominated namespaces. Both visit the same set of namespaces.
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

/// The using-directive closure of [namespace.qual]/2 from namespace (or
/// translation unit) `ns`: visits each namespace nominated by a
/// using-directive of `ns` (its inline namespace set included, spec/ast.md
/// §4.3), then, for each visited namespace `m` for which `visit(m, via)`
/// returns `false` (`m` declares nothing acceptable), the namespaces `m`'s
/// directives nominate, transitively. `via` is the namespace whose
/// directive nominated `m`. Each namespace is visited at most once, and
/// `ns` itself never (a cycle back to it ends there). Block-scope
/// directives are not in the tables and are never followed.
pub fn walk_using_directive_closure(
    ast: &Ast,
    ns: DeclId,
    order: ClosureOrder,
    mut visit: impl FnMut(DeclId, DeclId) -> bool,
) {
    let mut seen = vec![ast.first(ns)];
    let holder = ast.primary_context(ns);
    let dirs = |n: DeclId| ast.lookup.using_directives(n);
    match order {
        ClosureOrder::DepthFirst => {
            let mut work: Vec<(DeclId, DeclId)> =
                dirs(holder).iter().rev().map(|&n| (n, holder)).collect();
            while let Some((n, via)) = work.pop() {
                if seen.contains(&n) {
                    continue;
                }
                seen.push(n);
                if !visit(n, via) {
                    work.extend(dirs(n).iter().rev().map(|&m| (m, n)));
                }
            }
        }
        ClosureOrder::BreadthFirst => {
            let mut work: VecDeque<(DeclId, DeclId)> =
                dirs(holder).iter().map(|&n| (n, holder)).collect();
            while let Some((n, via)) = work.pop_front() {
                if seen.contains(&n) {
                    continue;
                }
                seen.push(n);
                if !visit(n, via) {
                    work.extend(dirs(n).iter().map(|&m| (m, n)));
                }
            }
        }
    }
}

/// A hypothetical change to the unit for [`lookup_in_namespace`]: what
/// the lookup would find if each `add` declaration were a member of its
/// namespace and each `remove` declaration were absent. A move is an add
/// at the destination plus a remove at the source.
#[derive(Clone, Copy, Debug, Default)]
pub struct NsCounterfactual<'a> {
    /// `(namespace, declaration)`: the declaration is treated as an own
    /// member of the namespace, under its own name. Never subject to
    /// `remove`.
    pub add: &'a [(DeclId, DeclId)],
    /// Declarations treated as absent from wherever the unit declares
    /// them: a table entry is dropped when it is a declaration of the same
    /// entity (same first declaration). A using-shadow is its own entity;
    /// removing a shadow's target does not remove the shadow.
    pub remove: &'a [DeclId],
}

impl NsCounterfactual<'_> {
    /// No change: the plain end-of-unit answer.
    pub const NONE: NsCounterfactual<'static> = NsCounterfactual { add: &[], remove: &[] };

    /// True when it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }
}

/// How the namespace that holds a declaration holds it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NsHeld {
    /// Declared in the namespace itself (any reopening).
    Own,
    /// Declared in inline namespace `via` (first declaration) of its
    /// inline namespace set ([namespace.def.general]/7).
    Inline {
        /// The inline namespace that declares it.
        via: DeclId,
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
        /// The inline namespace that declares it (first declaration).
        via: DeclId,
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
        /// declaration (first declarations): a shortest chain, the first
        /// in declaration order.
        path: Vec<DeclId>,
        /// The `UsingDirective` declaration in `N` (or a namespace of its
        /// inline set) that nominates `path[0]`, the earliest if several;
        /// the implicit one of an unnamed namespace included. `None`
        /// when the `Ast` keeps none (a directive restored from a module
        /// image without its declaration).
        directive: Option<DeclId>,
        /// How the last namespace of `path` holds it.
        held: NsHeld,
    },
}

/// One declaration found by [`lookup_in_namespace`].
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct NsFound {
    /// The declaration found: the latest declaration of its entity, or a
    /// using-shadow's target.
    pub decl: DeclId,
    /// How it became visible.
    pub how: NsHow,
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

    /// The declarations found, without their provenance.
    pub fn decls(&self) -> impl Iterator<Item = DeclId> + '_ {
        self.found.iter().map(|f| f.decl)
    }
}

/// Qualified lookup of `name` in namespace (or translation unit) `ns`
/// ([namespace.qual]/2) on the finished unit, under counterfactual `cf`
/// ([`NsCounterfactual::NONE`] for the plain answer).
///
/// If `ns`, its inline namespace set, or the `add`s for them declare
/// `name` (an identifier or operator-function-id; hidden friends visible
/// only to argument-dependent lookup excluded), the result is those
/// declarations and the using-directive closure is not searched.
/// Otherwise it is the union over the closure
/// ([`walk_using_directive_closure`], breadth first), each nominated
/// namespace stopping at its own declarations the same way. Overload sets
/// are returned whole; nothing is resolved. Point of declaration does not
/// matter (end-of-unit answer; a position-aware variant is WP-3696
/// package 5a). Computed from the existing tables, nothing is stored.
pub fn lookup_in_namespace(
    ast: &Ast,
    ns: DeclId,
    name: DeclName,
    cf: &NsCounterfactual<'_>,
) -> NsLookup {
    let ns = ast.resolve_alias(ns);
    let n = ast.primary_context(ast.redecl_context(ns));
    let mut out = NsLookup::default();
    let mut entities: Vec<DeclId> = Vec::new();
    own_set(ast, n, name, cf, |decl, held| {
        let e = ast.first(decl);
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
    if !out.found.is_empty() || ast.lookup.has_no_using_directives() {
        return out;
    }
    // `(namespace, the namespace whose directive nominated it)` per
    // visited namespace: the breadth-first walk's first visit is through a
    // shortest chain, the first in declaration order.
    let mut parents: Vec<(DeclId, DeclId)> = Vec::new();
    let mut first_dir: Vec<(DeclId, Option<DeclId>)> = Vec::new();
    walk_using_directive_closure(ast, n, ClosureOrder::BreadthFirst, |m, via| {
        parents.push((m, via));
        let mut path: Option<Vec<DeclId>> = None;
        let mut hit = false;
        own_set(ast, m, name, cf, |decl, held| {
            hit = true;
            let e = ast.first(decl);
            if entities.contains(&e) {
                return;
            }
            entities.push(e);
            let path = path.get_or_insert_with(|| chain(&parents, n, m)).clone();
            let head = path[0];
            let directive = match first_dir.iter().find(|(h, _)| *h == head) {
                Some(&(_, d)) => d,
                None => {
                    let d = directive_decl(ast, n, head);
                    first_dir.push((head, d));
                    d
                }
            };
            out.found.push(NsFound { decl, how: NsHow::Directive { path, directive, held } });
        });
        hit
    });
    out
}

/// The chain of namespaces from `n` (excluded) to `m` through the
/// recorded parents.
fn chain(parents: &[(DeclId, DeclId)], n: DeclId, m: DeclId) -> Vec<DeclId> {
    let mut path = vec![m];
    let mut cur = m;
    while let Some(&(_, via)) = parents.iter().find(|(x, _)| *x == cur) {
        if via == n {
            break;
        }
        path.push(via);
        cur = via;
    }
    path.reverse();
    path
}

/// Calls `f(decl, held)` for each declaration namespace `x` (primary)
/// holds under `name` with counterfactual `cf`: its table entries
/// (inline namespace set included, `ADL_ONLY` and removed entities
/// skipped) in table order, then the `add`s for `x` or a namespace of its
/// inline set, in `add` order.
fn own_set(
    ast: &Ast,
    x: DeclId,
    name: DeclName,
    cf: &NsCounterfactual<'_>,
    mut f: impl FnMut(DeclId, NsHeld),
) {
    let removed = |d: DeclId| {
        let e = ast.first(d);
        cf.remove.iter().any(|&r| ast.first(r) == e)
    };
    for (d, flags) in ast.lookup.lookup_local(x, name).iter_with_flags() {
        if flags.contains(LookupFlags::ADL_ONLY) || (!cf.remove.is_empty() && removed(d)) {
            continue;
        }
        let (decl, held) = classify(ast, d, || {
            if flags.contains(LookupFlags::VIA_INLINE) {
                NsHeld::Inline { via: semantic_namespace(ast, d) }
            } else {
                NsHeld::Own
            }
        });
        f(decl, held);
    }
    for &(ns, d) in cf.add {
        if ast.decls.get(d).name() != name {
            continue;
        }
        let Some(held) = inline_member_of(ast, ns, x) else { continue };
        let (decl, held) = classify(ast, d, || held);
        f(decl, held);
    }
}

/// A using-shadow is reported as its target, held by a using-declaration;
/// anything else as itself, held as `other` says.
fn classify(ast: &Ast, d: DeclId, other: impl FnOnce() -> NsHeld) -> (DeclId, NsHeld) {
    match ast.decls.get(d).kind() {
        DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
            (ast.strip_shadow(d), NsHeld::UsingDecl { shadow: d })
        }
        _ => (d, other()),
    }
}

/// The namespace (primary) a declaration is a member of, past transparent
/// contexts (`extern "C"` blocks, `export`, unscoped enumerations).
fn semantic_namespace(ast: &Ast, d: DeclId) -> DeclId {
    let mut c = ast.decls.get(d).ctx().unwrap_or(ast.tu);
    for _ in 0..4096 {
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

/// How namespace `x` (primary) holds a member of namespace `ns`: `Own`
/// when they are the same namespace, `Inline` when `ns` is in `x`'s
/// inline namespace set, else `None`.
fn inline_member_of(ast: &Ast, ns: DeclId, x: DeclId) -> Option<NsHeld> {
    let start = ast.primary_context(ast.redecl_context(ast.resolve_alias(ns)));
    let mut cur = start;
    for _ in 0..4096 {
        if cur == x {
            return Some(if cur == start { NsHeld::Own } else { NsHeld::Inline { via: start } });
        }
        let inline = ast.decls.namespace(cur).is_some_and(crate::decl::NamespaceData::is_inline);
        match ast.decls.get(cur).ctx() {
            Some(p) if inline => cur = ast.primary_context(ast.redecl_context(p)),
            _ => return None,
        }
    }
    None
}

/// The earliest `UsingDirective` declaration nominating `target` among
/// the members of namespace `n` (primary, every reopening) and of its
/// inline namespace set, through transparent contexts.
fn directive_decl(ast: &Ast, n: DeclId, target: DeclId) -> Option<DeclId> {
    let mut best: Option<DeclId> = None;
    let mut spaces = vec![n];
    let mut i = 0;
    while let Some(&s) = spaces.get(i) {
        i += 1;
        for &c in ast.lookup.inline_children(s) {
            if !spaces.contains(&c) {
                spaces.push(c);
            }
        }
        let reopenings: Vec<DeclId> = if ast.decls.get(s).kind() == DeclKind::Namespace {
            ast.redecls_of(s).collect()
        } else {
            vec![s]
        };
        for r in reopenings {
            let mut ctxs = vec![r];
            while let Some(c) = ctxs.pop() {
                if ast.decls.member_list(c).is_none() {
                    continue;
                }
                for m in ast.members(c) {
                    match ast.decls.get(m).kind() {
                        DeclKind::UsingDirective => {
                            if ast.using_target(m) == Some(target) && best.is_none_or(|b| m < b) {
                                best = Some(m);
                            }
                        }
                        DeclKind::LinkageSpec | DeclKind::Export => ctxs.push(m),
                        _ => {}
                    }
                }
            }
        }
    }
    best
}
