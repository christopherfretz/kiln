//! In-place namespace renames and the resulting namespace openings.

use super::{
    ALIAS_DEPTH_BOUND, CHAIN_BOUND, LookupLimit, NsCounterfactual, NsHeld, NsRef, NsViewError,
    View, rule, semantic_namespace, tally,
};
use crate::Ast;
use crate::decl::{DeclFlags, DeclKind};
use crate::ids::DeclId;
use crate::lookup::LookupFlags;
use crate::names::DeclName;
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
    named_children: HashMap<(NsRef, DeclName), NsRef>,
    inline_children: HashMap<NsRef, Vec<NsRef>>,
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
            let old = &before[&r];
            if old.len() > 1 && !path[..path.len() - 1].starts_with(&old[..old.len() - 1]) {
                return Err(NsViewError::InvalidRename(d));
            }
            for len in 1..path.len() {
                if len < old.len() && old[..len] == path[..len] {
                    continue;
                }
                let prefix = path[..len].to_vec();
                by_path.entry(prefix.clone()).or_default();
                wrappers.entry(prefix).or_default().push(d);
            }
        }

        let mut layout = Self {
            groups: HashMap::new(),
            canonical: HashMap::new(),
            named_children: HashMap::new(),
            inline_children: HashMap::new(),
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
            if inline && !inline_openings_valid(&members, &made, &openings, &rehomed) {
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
                layout.named_children.insert((parent, name), representative);
                if inline {
                    layout.inline_children.entry(parent).or_default().push(representative);
                }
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
            if let Some(inline) = self.inline_children.get(&cur) {
                children.extend_from_slice(inline);
            }
            let Some(&child) = children.get(next) else { break };
            cur = child;
            next += 1;
        }
        children
    }

    fn child(&self, parent: NsRef, name: DeclName) -> Option<NsRef> {
        super::step(1);
        self.named_children.get(&(parent, name)).copied()
    }

    pub(super) fn merges(&self) -> Vec<NsMerge> {
        let mut merges = Vec::new();
        let mut groups: Vec<_> = self.groups.iter().collect();
        groups.sort_unstable_by_key(|&(&ns, _)| ns);
        for (&namespace, group) in groups {
            if group.members.len() > 1 || !group.members.is_empty() && !group.wrappers.is_empty() {
                let mut wrapper_roots = group.wrappers.clone();
                wrapper_roots.sort_unstable();
                merges.push(NsMerge { namespace, openings: group.members.clone(), wrapper_roots });
            }
        }
        merges
    }
}

/// A plain opening can extend an inline namespace. A written inline
/// opening has to precede every plain one if both forms occur.
fn inline_openings_valid(
    members: &[NsRef],
    wrappers: &[DeclId],
    openings: &HashMap<NsRef, Opening>,
    rehomed: &HashMap<DeclId, NsRef>,
) -> bool {
    if wrappers.is_empty() && members.iter().all(|r| openings[r].inline) {
        return true;
    }
    // The paste point of a new or re-homed opening is not known.
    if members.iter().any(|r| match r {
        NsRef::Real(d) => rehomed.contains_key(d),
        NsRef::New(_) => true,
    }) {
        return false;
    }
    let first = members.iter().copied().min().and_then(|r| match r {
        NsRef::Real(d) => Some((d, openings[&r].inline)),
        NsRef::New(_) => None,
    });
    first.is_some_and(|(d, inline)| inline && wrappers.iter().all(|&wrapper| d < wrapper))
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
            let Some(parent) = group.parent else { continue };
            let scope_merged = std::iter::once(parent).chain(self.inline_set(parent)).any(|h| {
                layout
                    .groups
                    .get(&h)
                    .is_some_and(|g| g.members.len() > 1 || !g.wrappers.is_empty())
            });
            if !group.placed && !scope_merged {
                continue;
            }
            let name = group.name;
            for holder in std::iter::once(parent).chain(self.inline_set(parent)) {
                if let Some(other) = layout.child(holder, name).filter(|&other| other != ns) {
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
                    if let Some(d) = layout.child(outer, name).filter(|&other| other != ns) {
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

    /// Proves that a written namespace path still denotes the same scope
    /// without recursively evaluating the directive or declaration using it.
    pub(super) fn direct_namespace_path_survives(
        &self,
        comps: &[DeclId],
        global: bool,
        at: DeclId,
        depth: usize,
    ) -> bool {
        if depth >= ALIAS_DEPTH_BOUND
            || self.rename_layout.is_none()
            || !self.cf.new_ns.is_empty()
            || !self.cf.rehome_ns.is_empty()
            || !self.cf.add.is_empty()
            || !self.cf.remove.is_empty()
        {
            return false;
        }
        let ast = self.ast;
        let mut parent = NsRef::Real(ast.tu);
        let limit = Some(LookupLimit::Decl(at));
        if !global {
            let Some(ctx) = ast.decls.get(at).ctx() else { return false };
            if !matches!(ast.decls.get(ctx).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            {
                return false;
            }
            parent = self.norm(NsRef::Real(ctx));
        }
        for (i, &d) in comps.iter().rev().enumerate() {
            if ast.decls.get(d).kind() != DeclKind::Namespace {
                return false;
            }
            let name = ast.decls.get(d).name();
            let wanted = self.norm(NsRef::Real(d));
            let lexical = i == 0 && !global;
            loop {
                if lexical && self.directives_may_supply(parent, wanted, name, limit, depth) {
                    return false;
                }
                match self.direct_namespace_component(parent, wanted, name, limit) {
                    Some(true) => break,
                    Some(false) if lexical => {
                        let Some(outer) = self.parent(parent) else { return false };
                        parent = outer;
                    }
                    Some(false) | None => return false,
                }
            }
            parent = wanted;
        }
        !comps.is_empty()
    }

    /// `None` means another candidate prevents a direct check.
    /// `Some(false)` allows a lexical search to continue.
    fn direct_namespace_component(
        &self,
        parent: NsRef,
        wanted: NsRef,
        name: DeclName,
        limit: Option<LookupLimit>,
    ) -> Option<bool> {
        let layout = self.rename_layout.as_ref()?;
        let ast = self.ast;
        let mut found = false;
        for holder in std::iter::once(parent).chain(self.inline_set(parent)) {
            if let Some(child) = layout.child(holder, name)
                && self.renamed_namespace_before(child, limit)
            {
                if child != wanted {
                    return None;
                }
                found = true;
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
                    return None;
                }
            }
        }
        Some(found)
    }

    /// Earlier directives may introduce another candidate during a lexical
    /// search. Check their targets before relying on direct lookup.
    fn directives_may_supply(
        &self,
        parent: NsRef,
        wanted: NsRef,
        name: DeclName,
        limit: Option<LookupLimit>,
        depth: usize,
    ) -> bool {
        let mut pending = vec![parent];
        let mut seen = HashSet::from([parent]);
        let mut directives = Vec::new();
        while let Some(scope) = pending.pop() {
            for holder in std::iter::once(scope).chain(self.inline_set(scope)) {
                for physical in self.physical_namespaces(holder) {
                    self.directive_decls_of(physical, &mut directives);
                }
            }
            for d in directives.drain(..).filter(|&d| self.visible(d, limit)) {
                let unsafe_path = self.written_cache.borrow().get(&d).copied();
                match unsafe_path {
                    Some(true) => return true,
                    Some(false) => {}
                    None => {
                        if self.path_unsafe(&self.directive_written(d), d, depth + 1) {
                            return true;
                        }
                        // A positive proof is valid even with a reduced depth budget.
                        self.written_cache.borrow_mut().insert(d, false);
                    }
                }
                let Some(target) = self.ast.using_target(d) else { return true };
                let target = self.norm(NsRef::Real(target));
                if self.direct_namespace_component(target, wanted, name, limit) != Some(false) {
                    return true;
                }
                if seen.insert(target) {
                    pending.push(target);
                }
            }
        }
        false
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
        self.rename_layout.as_ref().is_some_and(|l| l.child(parent, name).is_some())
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
            if let Some(child) = layout.child(holder, name)
                && self.renamed_namespace_before(child, limit)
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
        ordinary.sort_unstable_by_key(|&(d, _, _)| d);
        for (d, held, holder) in ordinary {
            self.entry(d, held, holder, name, &usings, accept, f);
        }
    }

    pub(super) fn rename_merges(&self) -> Vec<NsMerge> {
        self.rename_layout.as_ref().map_or_else(Vec::new, RenameLayout::merges)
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
