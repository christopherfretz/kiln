//! In-place namespace renames and the resulting namespace openings.

use super::{
    CHAIN_BOUND, ConflictClass, LookupLimit, NamespaceLookupAt, NsCounterfactual, NsHeld, NsRef,
    NsViewError, PositionedLookup, View, rule, semantic_namespace, tally,
};
use crate::Ast;
use crate::decl::{DeclFlags, DeclKind};
use crate::ids::DeclId;
use crate::lookup::LookupFlags;
use crate::lookup::{LookupKind, NsLookupResult};
use crate::names::DeclName;
use crate::written_refs::{
    QualLink, REF_BUILTIN, REF_DEPENDENT, REF_INEXACT, REF_MEMBER, REF_UNRESOLVED, RefRole,
    WrittenRefId,
};
use kiln_source::SourceManager;
use kiln_source::symbol::Symbol;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

type Path = Vec<DeclName>;

#[derive(Clone, Copy)]
struct Opening {
    parent: Option<NsRef>,
    name: DeclName,
    inline: bool,
}

pub(super) struct NamespaceGroup {
    pub(super) parent: Option<NsRef>,
    pub(super) name: DeclName,
    pub(super) inline: bool,
    members: Vec<NsRef>,
    wrappers: Vec<DeclId>,
    placed: bool,
}

pub(super) struct RenameLayout {
    pub(super) groups: HashMap<NsRef, NamespaceGroup>,
    canonical: HashMap<NsRef, NsRef>,
    children: HashMap<NsRef, Vec<NsRef>>,
    touched_namespaces: HashSet<DeclId>,
    touched_names: HashSet<DeclName>,
}

impl RenameLayout {
    #[allow(clippy::too_many_lines, reason = "build the namespace graph and its canonical groups")]
    pub(super) fn build(ast: &Ast, cf: &NsCounterfactual<'_>) -> Result<Self, NsViewError> {
        let RenameInputs { roots, rehomed } = rename_inputs(ast, cf)?;
        let root = NsRef::Real(ast.tu);
        let mut openings =
            HashMap::from([(root, Opening { parent: None, name: DeclName::EMPTY, inline: false })]);
        for d in ast.decls.ids() {
            if let Some(ns) = ast.decls.namespace(d)
                && ast.first(d) == d
                && !hidden_namespace(ast, d)
            {
                let parent = rehomed
                    .get(&d)
                    .copied()
                    .unwrap_or_else(|| NsRef::Real(semantic_namespace(ast, d)));
                openings.insert(
                    NsRef::Real(d),
                    Opening {
                        parent: Some(parent),
                        name: ast.decls.get(d).name(),
                        inline: ns.is_inline(),
                    },
                );
            }
        }
        for (i, n) in cf.new_ns.iter().enumerate() {
            if !valid_symbol(ast, n.name) {
                return Err(NsViewError::Unanswerable(ast.tu));
            }
            let parent = base_namespace(ast, cf, n.parent)?;
            openings.insert(
                NsRef::New(i as u32),
                Opening { parent: Some(parent), name: DeclName::ident(n.name), inline: n.inline },
            );
        }

        // Compare with the same view without the renames. This lets a
        // descendant explicitly re-homed out of a renamed subtree keep its
        // new parent, and preserves the old refusal for unrelated collisions.
        let before = paths(&openings, &HashMap::new())?;
        let after = paths(&openings, &roots)?;
        let mut by_path = BTreeMap::<Path, Vec<NsRef>>::new();
        for (&r, path) in &after {
            by_path.entry(path.clone()).or_default().push(r);
        }
        let mut wrappers = HashMap::<Path, Vec<DeclId>>::new();
        for (&r, path) in &roots {
            let NsRef::Real(d) = r else { unreachable!() };
            for len in 1..path.len() {
                let prefix = path[..len].to_vec();
                by_path.entry(prefix.clone()).or_default();
                wrappers.entry(prefix).or_default().push(d);
            }
        }

        let mut layout = Self {
            groups: HashMap::new(),
            canonical: HashMap::new(),
            children: HashMap::new(),
            touched_namespaces: HashSet::new(),
            touched_names: HashSet::new(),
        };
        let mut at_path = HashMap::<Path, NsRef>::new();
        let mut next_new = cf.new_ns.len() as u32;
        for (path, mut members) in by_path {
            // The same physical namespace may have several openings, but
            // each appears once here by its first declaration.
            members.sort_unstable_by_key(|r| (matches!(r, NsRef::New(_)), before[r] != path, *r));
            let affected = members.iter().any(|r| before[r] != path);
            let made = wrappers.remove(&path).unwrap_or_default();
            if members.len() > 1 && !affected {
                let r = members[0];
                return Err(NsViewError::Unanswerable(real_blame(r, ast.tu)));
            }
            let representative = members.first().copied().unwrap_or_else(|| {
                let r = NsRef::New(next_new);
                next_new += 1;
                r
            });
            let parent = path.len().checked_sub(1).map(|len| at_path[&path[..len]]);
            let name = path.last().copied().unwrap_or(DeclName::EMPTY);
            let inline = members.iter().any(|r| openings[r].inline);
            // A later 'inline' on an existing non-inline namespace is
            // ill-formed, and a wrapper introduces a non-inline opening.
            if inline && (members.iter().any(|r| !openings[r].inline) || !made.is_empty()) {
                return Err(NsViewError::Unanswerable(real_blame(representative, ast.tu)));
            }
            let placed = affected
                || !made.is_empty()
                || members.iter().any(|r| match r {
                    NsRef::Real(d) => rehomed.contains_key(d),
                    NsRef::New(_) => true,
                });
            if affected || members.len() > 1 || !made.is_empty() {
                layout.touched_names.insert(name);
                for r in &members {
                    layout.touched_names.extend(before[r].iter().copied());
                    if let NsRef::Real(d) = r {
                        layout.touched_namespaces.insert(*d);
                    }
                }
            }
            for &member in &members {
                layout.canonical.insert(member, representative);
            }
            if let Some(parent) = parent {
                layout.children.entry(parent).or_default().push(representative);
            }
            layout.groups.insert(
                representative,
                NamespaceGroup { parent, name, inline, members, wrappers: made, placed },
            );
            at_path.insert(path, representative);
        }
        Ok(layout)
    }

    pub(super) fn canonical(&self, r: NsRef) -> NsRef {
        self.canonical.get(&r).copied().unwrap_or(r)
    }

    pub(super) fn inline_set(&self, root: NsRef) -> Vec<NsRef> {
        let mut children = Vec::new();
        let mut next = 0;
        let mut cur = root;
        loop {
            children
                .extend(self.children_of(cur).iter().copied().filter(|r| self.groups[r].inline));
            let Some(&child) = children.get(next) else { break };
            cur = child;
            next += 1;
        }
        children
    }

    fn children_of(&self, parent: NsRef) -> &[NsRef] {
        self.children.get(&parent).map_or(&[], Vec::as_slice)
    }
}

fn real_blame(ns: NsRef, fallback: DeclId) -> DeclId {
    match ns {
        NsRef::Real(d) => d,
        NsRef::New(_) => fallback,
    }
}

fn valid_symbol(ast: &Ast, name: Symbol) -> bool {
    (name.index() as usize) < ast.symbols().len() && !ast.symbols().as_str(name).is_empty()
}

fn hidden_namespace(ast: &Ast, d: DeclId) -> bool {
    let decl = ast.decls.get(d);
    decl.kind() == DeclKind::Namespace && decl.has(DeclFlags::IMPLICIT) && !decl.loc().is_valid()
}

fn base_namespace(ast: &Ast, cf: &NsCounterfactual<'_>, ns: NsRef) -> Result<NsRef, NsViewError> {
    match ns {
        NsRef::Real(d) => {
            if d.index() >= ast.decls.next_id().index() {
                return Err(NsViewError::NoSuchDecl(d));
            }
            if !matches!(
                ast.decls.get(d).kind(),
                DeclKind::Namespace | DeclKind::NamespaceAlias | DeclKind::TranslationUnit
            ) {
                return Err(NsViewError::NotANamespace(d));
            }
            let resolved = ast.primary_context(ast.redecl_context(ast.resolve_alias(d)));
            if hidden_namespace(ast, resolved) {
                return Err(NsViewError::NotANamespace(d));
            }
            Ok(NsRef::Real(resolved))
        }
        NsRef::New(i) if (i as usize) < cf.new_ns.len() => Ok(ns),
        NsRef::New(i) => Err(NsViewError::NoSuchNewNs(i)),
    }
}

struct RenameInputs {
    roots: HashMap<NsRef, Path>,
    rehomed: HashMap<DeclId, NsRef>,
}

fn rename_inputs(ast: &Ast, cf: &NsCounterfactual<'_>) -> Result<RenameInputs, NsViewError> {
    let mut roots = HashMap::new();
    for &(d, path) in cf.rename_ns {
        if d.index() >= ast.decls.next_id().index() {
            return Err(NsViewError::NoSuchDecl(d));
        }
        if ast.decls.get(d).kind() != DeclKind::Namespace
            || hidden_namespace(ast, d)
            || ast.decls.get(d).name().is_empty()
            || path.is_empty()
            || path.len() > CHAIN_BOUND
            || path.iter().any(|&name| !valid_symbol(ast, name))
        {
            return Err(NsViewError::InvalidRename(d));
        }
        let root = ast.first(d);
        let path = path.iter().copied().map(DeclName::ident).collect();
        if roots.insert(NsRef::Real(root), path).is_some() {
            return Err(NsViewError::OverlappingRename(root));
        }
        for opening in ast.redecls_of(root) {
            if ast.decls.get(opening).has(DeclFlags::IMPLICIT) {
                continue;
            }
            let at = ast.decl_extent(opening).map_or(ast.decls.get(opening).loc(), |e| e.name.lo);
            if at.is_macro() {
                return Err(NsViewError::MacroNamespaceName { decl: opening, at });
            }
            if !at.is_file() {
                return Err(NsViewError::InvalidRename(opening));
            }
        }
    }
    let mut rehomed = HashMap::new();
    for &(d, dest) in cf.rehome_ns {
        if d.index() >= ast.decls.next_id().index() {
            return Err(NsViewError::NoSuchDecl(d));
        }
        if ast.decls.get(d).kind() != DeclKind::Namespace {
            return Err(NsViewError::RehomeNotNamespace(d));
        }
        if ast.decls.get(d).name().is_empty() || hidden_namespace(ast, d) {
            return Err(NsViewError::Unanswerable(d));
        }
        rehomed.insert(ast.first(d), base_namespace(ast, cf, dest)?);
    }
    for &r in roots.keys() {
        let NsRef::Real(root) = r else { unreachable!() };
        let mut cur = root;
        while cur != ast.tu {
            if rehomed.contains_key(&cur) || (cur != root && roots.contains_key(&NsRef::Real(cur)))
            {
                return Err(NsViewError::OverlappingRename(cur));
            }
            cur = semantic_namespace(ast, cur);
        }
    }
    Ok(RenameInputs { roots, rehomed })
}

/// Absolute namespace paths after following all parent edges. Explicit
/// rename paths are anchors even when they refer to implied parents.
fn paths(
    openings: &HashMap<NsRef, Opening>,
    roots: &HashMap<NsRef, Path>,
) -> Result<HashMap<NsRef, Path>, NsViewError> {
    let mut paths = roots.clone();
    let mut nodes: Vec<_> = openings.keys().copied().collect();
    nodes.sort_unstable();
    for start in nodes {
        let mut chain = Vec::new();
        let mut cur = start;
        while !paths.contains_key(&cur) {
            if chain.len() >= CHAIN_BOUND || chain.contains(&cur) {
                return Err(NsViewError::ParentCycle(cur));
            }
            let Some(opening) = openings.get(&cur) else {
                return Err(match cur {
                    NsRef::Real(d) => NsViewError::NotANamespace(d),
                    NsRef::New(i) => NsViewError::NoSuchNewNs(i),
                });
            };
            let Some(parent) = opening.parent else {
                paths.insert(cur, Vec::new());
                break;
            };
            chain.push(cur);
            cur = parent;
        }
        let mut path = paths[&cur].clone();
        for ns in chain.into_iter().rev() {
            path.push(openings[&ns].name);
            paths.insert(ns, path.clone());
        }
    }
    Ok(paths)
}

impl View<'_, '_> {
    pub(super) fn namespace_name(&self, ns: NsRef) -> DeclName {
        if let Some(group) = self.rename_layout.as_ref().and_then(|l| l.groups.get(&self.norm(ns)))
        {
            return group.name;
        }
        match ns {
            NsRef::Real(d) => self.ast.decls.get(d).name(),
            NsRef::New(i) => DeclName::ident(self.cf.new_ns[i as usize].name),
        }
    }

    pub(super) fn physical_namespaces(&self, ns: NsRef) -> impl Iterator<Item = DeclId> + '_ {
        let merged = self.rename_layout.as_ref().and_then(|l| l.groups.get(&self.norm(ns)));
        let single = merged.is_none().then_some(ns);
        merged.into_iter().flat_map(|g| g.members.iter().copied()).chain(single).filter_map(|ns| {
            match ns {
                NsRef::Real(d) => Some(d),
                NsRef::New(_) => None,
            }
        })
    }

    pub(super) fn check_rename_layout_names(&self) -> Result<(), NsViewError> {
        let layout = self.rename_layout.as_ref().expect("rename layout");
        let mut ordered: Vec<_> = layout.groups.iter().collect();
        ordered.sort_unstable_by_key(|&(&ns, _)| ns);
        for (&ns, group) in ordered {
            let Some(parent) = group.parent.filter(|_| group.placed) else { continue };
            let name = group.name;
            for holder in std::iter::once(parent).chain(self.inline_set(parent)) {
                if let Some(&other) = layout
                    .children_of(holder)
                    .iter()
                    .find(|&&other| other != ns && layout.groups[&other].name == name)
                {
                    return Err(NsViewError::Unanswerable(self.real_above(other)));
                }
                for physical in self.physical_namespaces(holder) {
                    let rows = self.ast.lookup.lookup_local(physical, name);
                    if let Some((d, _)) = rows.iter_with_flags().find(|&(d, flags)| {
                        !flags.contains(LookupFlags::VIA_INLINE)
                            && self.ast.decls.get(d).kind() != DeclKind::Namespace
                            && !self.removed(d)
                    }) {
                        return Err(NsViewError::Unanswerable(d));
                    }
                }
                if let Some(&d) = self.add_names().get(&(holder, name)).and_then(|v| v.first()) {
                    return Err(NsViewError::Unanswerable(d));
                }
            }
            if matches!(ns, NsRef::New(_)) {
                let mut ancestor = parent;
                while self.is_inline(ancestor) {
                    let Some(outer) = self.parent(ancestor) else { break };
                    if let Some(&d) = layout
                        .children_of(outer)
                        .iter()
                        .find(|&&other| other != ns && layout.groups[&other].name == name)
                    {
                        tally(rule::INLINE_ANCESTOR);
                        return Err(NsViewError::Unanswerable(self.real_above(d)));
                    }
                    ancestor = outer;
                }
            }
        }
        Ok(())
    }

    pub(super) fn rename_touches_names(
        &self,
        names: &[DeclName],
        global: bool,
        at: DeclId,
    ) -> bool {
        self.rename_layout.as_ref().is_some_and(|layout| {
            names.iter().any(|n| layout.touched_names.contains(n))
                || (!global && self.inside_rename(at))
        })
    }

    /// A rooted name with only direct namespace components can be checked
    /// at its declaration without following a using-directive back into
    /// the lookup that is testing it.
    pub(super) fn rooted_namespace_path_survives(&self, comps: &[DeclId], at: DeclId) -> bool {
        let Some(layout) = &self.rename_layout else { return false };
        if !self.cf.new_ns.is_empty()
            || !self.cf.rehome_ns.is_empty()
            || !self.cf.add.is_empty()
            || !self.cf.remove.is_empty()
        {
            return false;
        }
        let ast = self.ast;
        let mut parent = NsRef::Real(ast.tu);
        let limit = Some(LookupLimit::Decl(at));
        for &d in comps.iter().rev() {
            if ast.decls.get(d).kind() != DeclKind::Namespace {
                return false;
            }
            let name = ast.decls.get(d).name();
            let wanted = self.norm(NsRef::Real(d));
            let mut found = false;
            for holder in std::iter::once(parent).chain(self.inline_set(parent)) {
                for &child in layout.children_of(holder) {
                    if layout.groups[&child].name == name
                        && self.renamed_namespace_before(child, limit)
                    {
                        if child != wanted {
                            return false;
                        }
                        found = true;
                    }
                }
                for physical in self.physical_namespaces(holder) {
                    if ast.lookup.lookup_local(physical, name).iter_with_flags().any(
                        |(candidate, flags)| {
                            !flags.contains(LookupFlags::VIA_INLINE)
                                && ast.decls.get(candidate).kind() != DeclKind::Namespace
                                && self.nested_name_kind(NsRef::Real(ast.strip_shadow(candidate)))
                                && self.visible(candidate, limit)
                        },
                    ) {
                        return false;
                    }
                }
            }
            if !found {
                return false;
            }
            parent = wanted;
        }
        !comps.is_empty()
    }

    fn inside_rename(&self, at: DeclId) -> bool {
        let Some(layout) = &self.rename_layout else { return false };
        let mut ns = if self.ast.decls.get(at).kind() == DeclKind::Namespace {
            self.ast.first(at)
        } else {
            semantic_namespace(self.ast, at)
        };
        while ns != self.ast.tu {
            if layout.touched_namespaces.contains(&ns) {
                return true;
            }
            ns = semantic_namespace(self.ast, ns);
        }
        false
    }

    fn renamed_namespace_before(&self, ns: NsRef, limit: Option<LookupLimit>) -> bool {
        let Some(limit) = limit else { return true };
        let layout = self.rename_layout.as_ref().expect("rename layout");
        let group = &layout.groups[&ns];
        if self.physical_namespaces(ns).any(|d| self.visible(d, Some(limit)))
            || group.wrappers.iter().any(|&d| self.visible(d, Some(limit)))
        {
            return true;
        }
        group
            .members
            .iter()
            .any(|&r| matches!(r, NsRef::New(_)) && self.new_ns_before(r, Some(limit)))
    }

    pub(super) fn renamed_namespace_child(&self, parent: NsRef, name: DeclName) -> bool {
        self.rename_layout
            .as_ref()
            .is_some_and(|l| l.children_of(parent).iter().any(|r| l.groups[r].name == name))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn renamed_own_set(
        &self,
        ns: NsRef,
        name: DeclName,
        limit: Option<LookupLimit>,
        accept: &dyn Fn(NsRef) -> bool,
        f: &mut dyn FnMut(NsRef, NsHeld),
    ) {
        let layout = self.rename_layout.as_ref().expect("rename layout");
        let ast = self.ast;
        let usings = RefCell::default();
        let mut ordinary = Vec::new();
        for holder in std::iter::once(ns).chain(layout.inline_set(ns)) {
            let held = if holder == ns { NsHeld::Own } else { NsHeld::Inline { via: holder } };
            for physical in self.physical_namespaces(holder) {
                self.check_regrouping(physical, name);
                let rows = ast.lookup.lookup_local(physical, name);
                for (d, flags) in rows.iter_with_flags() {
                    if flags.contains(LookupFlags::VIA_INLINE)
                        || flags.contains(LookupFlags::ADL_ONLY)
                        || ast.decls.get(d).kind() == DeclKind::Namespace
                    {
                        continue;
                    }
                    if self.carried_apart(d) {
                        self.refuse(NsViewError::Unanswerable(d));
                        continue;
                    }
                    let d = if self.removed(d) {
                        let Some(shadow) = self.kept_shadow(d) else { continue };
                        shadow
                    } else {
                        d
                    };
                    if self.visible(d, limit) {
                        ordinary.push((self.present(d), held, holder));
                    }
                }
            }
            for &child in layout.children_of(holder) {
                if layout.groups[&child].name == name && self.renamed_namespace_before(child, limit)
                {
                    let item = match (child, limit) {
                        (NsRef::Real(d), None) => NsRef::Real(ast.latest(d)),
                        _ => child,
                    };
                    if accept(item) {
                        f(item, held);
                    }
                }
            }
        }
        ordinary.sort_unstable_by_key(|&(d, _, _)| d);
        for (d, held, holder) in ordinary {
            self.entry(d, held, holder, name, &usings, accept, f);
        }
    }
}

/// Distinct namespace identities combined by the rename.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsMerge {
    /// The namespace representing the merged scope.
    pub namespace: NsRef,
    /// The original namespaces, including any explicitly created namespace.
    pub openings: Vec<NsRef>,
    /// Renamed roots whose wrapping opens this existing namespace.
    pub wrapper_roots: Vec<DeclId>,
}

/// Declarations that may conflict or become redeclarations after a merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NsMergeConflict {
    /// The merged namespace in which both declarations appear.
    pub namespace: NsRef,
    /// The shared declaration name.
    pub name: DeclName,
    /// The original declarations, in declaration order.
    pub declarations: [DeclId; 2],
}

/// A written lookup whose namespace or candidate set changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsLookupChange {
    /// The written-reference row whose original spelling was queried.
    pub entry: WrittenRefId,
    /// Its result in the original source order.
    pub before: PositionedLookup,
    /// Its result with the in-place edits. A missing qualifier yields `None`.
    pub after: Option<PositionedLookup>,
}

/// The evidence a caller needs before applying an in-place namespace edit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NsRenameReport {
    /// Merged namespace scopes, including descendant scopes.
    pub merges: Vec<NsMerge>,
    /// Cross-opening declaration collisions, including possible redeclarations.
    pub collisions: Vec<NsMergeConflict>,
    /// Originally written lookups whose candidate sets changed.
    pub changed_lookups: Vec<NsLookupChange>,
    /// Potentially affected written names whose lookup could not be proved.
    pub unverified_lookups: Vec<WrittenRefId>,
}

/// Compares written namespace lookups at their original source positions
/// and reports the namespace merges and collisions introduced by `cf`.
///
/// # Errors
/// The view is invalid, or the unit has no written-reference table.
pub fn analyze_ns_rename(
    ast: &Ast,
    sm: &SourceManager,
    cf: &NsCounterfactual<'_>,
) -> Result<NsRenameReport, NsViewError> {
    let renamed = NamespaceLookupAt::new(ast, sm, cf)?;
    let view = &renamed.view;
    let Some(layout) = &view.rename_layout else { return Ok(NsRenameReport::default()) };
    if !ast.written_refs.is_on() || !ast.written_refs.unrecorded().is_empty() {
        return Err(NsViewError::Unanswerable(ast.tu));
    }
    let plain = NamespaceLookupAt::new(ast, sm, &NsCounterfactual::NONE)?;
    let (merges, collisions, watch_names) = merge_evidence(view, layout);
    let mut report = NsRenameReport { merges, collisions, ..Default::default() };
    let refs = &ast.written_refs;
    for (id, row) in refs.iter() {
        if matches!(row.role, RefRole::Label | RefRole::Designator) || row.flags & REF_BUILTIN != 0
        {
            continue;
        }
        let written = written_query(ast, sm, id);
        let namespace_name = row.entity.is_some_and(|d| {
            matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias)
                && layout.touched_namespaces.contains(&view.ns_primary(d))
        });
        let relevant = namespace_name
            || row.enclosing.is_some_and(|d| view.inside_rename(d))
            || written.as_ref().is_some_and(|q| {
                watch_names.contains(&q.name)
                    || q.qualifier.iter().any(|&s| watch_names.contains(&DeclName::ident(s)))
            })
            || row.entity.is_some_and(|d| watch_names.contains(&ast.decls.get(d).name()));
        if !relevant {
            continue;
        }
        let Some(q) = written else {
            report.unverified_lookups.push(id);
            continue;
        };
        let enclosing = row.enclosing.unwrap_or(ast.tu);
        let get = |lookup: &NamespaceLookupAt<'_, '_>| {
            lookup.lookup(row.range.lo, enclosing, &q.qualifier, q.rooted, q.name, q.kind)
        };
        let (Ok(Some(before)), Ok(after)) = (get(&plain), get(&renamed)) else {
            report.unverified_lookups.push(id);
            continue;
        };
        // Reject cases where a namespace-only query already failed to
        // reproduce the recorded reference, e.g. ADL or class members.
        if let Some(entity) = row.entity
            && !before.found.entries().iter().any(|e| {
                ast.first(ast.strip_shadow(e.decl)) == ast.first(ast.strip_shadow(entity))
                    || ast.strip_shadow(e.decl) == ast.strip_shadow(row.found.unwrap_or(entity))
            })
        {
            report.unverified_lookups.push(id);
        } else if !after.as_ref().is_some_and(|after| same_lookup(view, &before, after)) {
            report.changed_lookups.push(NsLookupChange { entry: id, before, after });
        }
    }
    Ok(report)
}

struct WrittenQuery {
    qualifier: Vec<Symbol>,
    rooted: bool,
    name: DeclName,
    kind: LookupKind,
}

fn written_query(ast: &Ast, sm: &SourceManager, id: WrittenRefId) -> Option<WrittenQuery> {
    let refs = &ast.written_refs;
    let row = refs.get(id);
    let kind = match row.role {
        RefRole::Expr | RefRole::Type | RefRole::Template | RefRole::Concept => {
            LookupKind::Ordinary
        }
        RefRole::Nns => LookupKind::Nested,
        RefRole::Base => LookupKind::Type,
        RefRole::Elaborated => LookupKind::Tag,
        RefRole::UsingDecl => LookupKind::All,
        RefRole::UsingDirective | RefRole::NamespaceAlias => LookupKind::Namespace,
        RefRole::Redecl | RefRole::SpecTarget => LookupKind::Ordinary,
        _ => return None,
    };
    let symbol = |r: &crate::written_refs::WrittenRef| {
        if !r.range.lo.is_file()
            || !r.range.hi.is_file()
            || r.flags & (REF_DEPENDENT | REF_INEXACT | REF_MEMBER | REF_UNRESOLVED) != 0
        {
            return None;
        }
        ast.symbols().get(sm.span_text(r.range)?)
    };
    let name = DeclName::ident(symbol(row)?);
    let mut qualifier = Vec::new();
    let mut cur = id;
    let rooted = loop {
        match refs.get(cur).qualifier.link() {
            QualLink::None => break false,
            QualLink::Global => break true,
            QualLink::Entry(q) if q.index() < cur.index() && qualifier.len() < CHAIN_BOUND => {
                let row = refs.get(q);
                let entity = row.entity?;
                if !matches!(
                    ast.decls.get(entity).kind(),
                    DeclKind::Namespace | DeclKind::NamespaceAlias
                ) {
                    return None;
                }
                qualifier.push(symbol(row)?);
                cur = q;
            }
            QualLink::Entry(_) | QualLink::Specifier => return None,
        }
    };
    qualifier.reverse();
    Some(WrittenQuery { qualifier, rooted, name, kind })
}

fn same_lookup(view: &View<'_, '_>, before: &PositionedLookup, after: &PositionedLookup) -> bool {
    let ast = view.ast;
    let key = |d| {
        let d = ast.first(d);
        if ast.decls.get(d).kind() == DeclKind::Namespace {
            view.norm(NsRef::Real(d))
        } else {
            NsRef::Real(d)
        }
    };
    let ids = |result: &NsLookupResult| {
        let mut ids: Vec<_> =
            result.entries().iter().map(|e| (key(e.decl), key(e.found))).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    before.namespace.map(|ns| view.norm(ns)) == after.namespace
        && before.found.is_ambiguous() == after.found.is_ambiguous()
        && ids(&before.found) == ids(&after.found)
}

fn merge_evidence(
    view: &View<'_, '_>,
    layout: &RenameLayout,
) -> (Vec<NsMerge>, Vec<NsMergeConflict>, HashSet<DeclName>) {
    let ast = view.ast;
    let mut merges = Vec::new();
    let mut collisions = Vec::new();
    let mut watched = layout.touched_names.clone();
    // If an affected scope contributes directives, their transitive
    // targets can contribute additional names to clients outside it.
    let mut spaces = layout.touched_namespaces.clone();
    let mut pending: Vec<_> = spaces.iter().copied().collect();
    while let Some(ns) = pending.pop() {
        for &other in ast.lookup.using_directives(ns) {
            if spaces.insert(other) {
                pending.push(other);
            }
        }
    }
    let mut names = BTreeMap::<DeclId, HashSet<DeclName>>::new();
    for d in ast.decls.ids() {
        let name = ast.decls.get(d).name();
        if name.is_empty() {
            continue;
        }
        let home = semantic_namespace(ast, d);
        if spaces.contains(&home) {
            names.entry(home).or_default().insert(name);
            watched.insert(name);
        }
    }
    let mut groups: Vec<_> = layout.groups.iter().collect();
    groups.sort_unstable_by_key(|&(&ns, _)| ns);
    for (&namespace, group) in groups {
        if group.members.len() > 1 || !group.members.is_empty() && !group.wrappers.is_empty() {
            let mut wrapper_roots = group.wrappers.clone();
            wrapper_roots.sort_unstable();
            merges.push(NsMerge { namespace, openings: group.members.clone(), wrapper_roots });
        }
        if group.members.len() < 2 {
            continue;
        }
        let mut by_name = BTreeMap::<DeclName, Vec<(NsRef, DeclId)>>::new();
        for home in view.physical_namespaces(namespace) {
            for &name in names.get(&home).into_iter().flatten() {
                let rows = ast.lookup.lookup_local(home, name);
                by_name.entry(name).or_default().extend(rows.iter_with_flags().filter_map(
                    |(d, flags)| {
                        (!flags.contains(LookupFlags::VIA_INLINE) && !view.removed(d))
                            .then_some((NsRef::Real(home), view.present(d)))
                    },
                ));
            }
        }
        for &(_, d) in view.cf.add.iter().filter(|&&(ns, _)| view.norm(ns) == namespace) {
            let name = ast.decls.get(d).name();
            by_name.entry(name).or_default().push((NsRef::Real(view.member_home(d)), d));
        }
        for (name, mut rows) in by_name {
            rows.sort_unstable_by_key(|&(_, d)| d);
            for (i, &(home, left)) in rows.iter().enumerate() {
                for &(right_home, right) in &rows[i + 1..] {
                    if home != right_home && merge_conflict(view, left, right) {
                        collisions.push(NsMergeConflict {
                            namespace,
                            name,
                            declarations: [left, right],
                        });
                    }
                }
            }
        }
    }
    collisions.dedup();
    (merges, collisions, watched)
}

fn merge_conflict(view: &View<'_, '_>, left: DeclId, right: DeclId) -> bool {
    let ast = view.ast;
    let left = ast.strip_shadow(left);
    let right = ast.strip_shadow(right);
    if ast.first(left) == ast.first(right)
        || (ast.decls.get(left).kind() == DeclKind::Namespace
            && ast.decls.get(right).kind() == DeclKind::Namespace
            && view.norm(NsRef::Real(left)) == view.norm(NsRef::Real(right)))
        || (view.plain_tag(left) && view.hides_tags(right))
        || (view.plain_tag(right) && view.hides_tags(left))
    {
        return false;
    }
    match (view.conflict_class(left, false, false), view.conflict_class(right, false, false)) {
        (ConflictClass::Plain(lv, lp), ConflictClass::Plain(rv, rp)) => lv == rv && lp == rp,
        (ConflictClass::Template, ConflictClass::Plain(..))
        | (ConflictClass::Plain(..), ConflictClass::Template) => false,
        _ => true,
    }
}
