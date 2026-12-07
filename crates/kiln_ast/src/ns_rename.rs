//! In-place namespace renames and the resulting namespace openings.

use super::{
    ALIAS_DEPTH_BOUND, CHAIN_BOUND, LookupLimit, NsCounterfactual, NsHeld, NsRef, NsViewError,
    View, rule, semantic_namespace, tally,
};
use crate::Ast;
use crate::decl::{DeclFlags, DeclKind};
use crate::exact_map::{RenameMapSpec, UnmappedReason};
use crate::expr::ExprKind;
use crate::ids::{DeclId, ExprId};
use crate::linkage::LanguageLinkage;
use crate::lookup::LookupFlags;
use crate::names::DeclName;
use crate::reflect::Reflectee;
use crate::written_refs::{LookupMark, RefRole, TokenLessRole, WrittenRefId};
use kiln_diag::{DiagId, SCRATCH_BUFFER_NAME};
use kiln_lex::{LexOptions, Lexer, Punct, Std, TokKind, Token};
use kiln_source::symbol::{Interner, Symbol};
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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
            check_root_path(ast, d, old, path)?;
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
                layout.groups.get(&h).is_some_and(|g| g.members.len() > 1 || !g.wrappers.is_empty())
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
                self.check_regrouping(physical, name, limit);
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

/// Classification of an entity collision or merge in a merged namespace scope
/// (WP-4534, spec/ast.md §4.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NsMergeConflictKind {
    /// `P'` diagnosed a redeclaration, redefinition, or ambiguity conflict.
    Conflict,
    /// Two entities from distinct original namespaces merged compatibly under
    /// Exemption 3 (`φ` quotient).
    CompatibleRedeclaration,
    /// Could not verify whether the merge is conflict-free.
    Unverified,
}

/// One entity collision or compatible redeclaration in a merged scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsMergeConflict {
    /// Kind of collision or merge.
    pub kind: NsMergeConflictKind,
    /// First entity in `P` (e.g. previous declaration or first merged entity).
    pub first: Option<DeclId>,
    /// Second entity in `P` (e.g. conflicting declaration or second merged entity).
    pub second: Option<DeclId>,
    /// Raw location of the conflict.
    pub loc: Loc,
    /// Diagnostic id if produced from a `P'` error diagnostic.
    pub diag_id: Option<DiagId>,
    /// Human-readable description or diagnostic message.
    pub detail: String,
}

/// Outcome summary of one written-reference or specialization lookup row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsLookupOutcome {
    /// Canonical resolved entity (`first(entity)` in `P`, or `P'` pre-image in `P`
    /// when mapped, else `None`).
    pub entity: Option<DeclId>,
    /// Canonical `found` declaration when distinct from `entity`.
    pub found: Option<DeclId>,
    /// Outcome flags (`REF_MEMBER | REF_BUILTIN | REF_REWRITTEN | REF_REVERSED | REF_UNRESOLVED`).
    pub flags: u8,
    /// Human-readable label of the outcome in `P` or `P'` (useful when `P'`
    /// resolves to a new/unmapped entity or built-in).
    pub label: String,
}

/// One written-reference or specialization lookup row whose outcome changed
/// between `P` and `P'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsLookupChange {
    /// Written-reference row in `P` (if aligned with a `P` row).
    pub row: Option<WrittenRefId>,
    /// Specialization in `P` when this change came from a per-specialization
    /// (`SpecRef`) lookup.
    pub spec: Option<DeclId>,
    /// Raw location of the lookup site.
    pub loc: Loc,
    /// Role of the written-reference row.
    pub role: RefRole,
    /// Outcome in `P`.
    pub before: NsLookupOutcome,
    /// Outcome in `P'`.
    pub after: NsLookupOutcome,
}

/// Outcome summary of one token-less selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsTokenLessOutcome {
    /// Canonical selected entity (`None` for built-in operation).
    pub entity: Option<DeclId>,
    /// Canonical `found` declaration when distinct from `entity`.
    pub found: Option<DeclId>,
    /// Outcome flags (`REF_REWRITTEN | REF_REVERSED`).
    pub flags: u8,
    /// Human-readable label of the outcome.
    pub label: String,
}

/// One token-less selection (range-for, structured bindings, defaulted
/// comparisons, coroutines, conversions, etc.) whose outcome changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsTokenLessChange {
    /// Raw location of the construct causing the selection.
    pub loc: Loc,
    /// Semantic role of the token-less selection.
    pub role: TokenLessRole,
    /// Ordinal for repeated roles (`TupleElement`/`Get`/`DefaultedCmpMember`).
    pub index: u32,
    /// Enclosing declaration in `P`, if any.
    pub holder: Option<DeclId>,
    /// Specialization in `P`, if any.
    pub spec: Option<DeclId>,
    /// Outcome in `P`.
    pub before: NsTokenLessOutcome,
    /// Outcome in `P'`.
    pub after: NsTokenLessOutcome,
}

/// Why a declaration failed certification between `P` and `P'`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NsDeclChangeKind {
    /// Signature, type, specifier, or attribute changed (`I-sig`).
    SignatureChanged,
    /// Owning declaration changed or failed certification (`I-owner`).
    OwnerChanged,
    /// Unexempted entity split or merge (`I-entity`).
    EntityChanged,
    /// Recorded constant value, layout, or satisfaction answer changed (`R-equal`).
    AnswerChanged,
    /// Declaration missing in `P'` or ambiguous.
    Unmapped,
    /// Secondary consequence: a referent changed (`ReferentUnmapped`).
    ReferentChanged,
    /// Certifier reached depth cap or an unattributed referent.
    CertifierUndecided,
}

/// One declaration whose certified identity or semantic answers changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsDeclChange {
    /// Declaration in `P`.
    pub decl: DeclId,
    /// Raw location in `P`.
    pub loc: Loc,
    /// Classification of the change.
    pub kind: NsDeclChangeKind,
    /// Underlying `DeclMap` reason.
    pub reason: UnmappedReason,
}

/// Advisory entry: definition-context candidate set of an uninstantiated
/// template's dependent lookup changed between `P` and `P'` (spec/ast.md §4.3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsDependentCandidateChange {
    /// Dependent written-reference row in `P`.
    pub row: WrittenRefId,
    /// Raw location of the dependent reference.
    pub loc: Loc,
    /// Role of the written-reference row.
    pub role: RefRole,
    /// Enclosing template declaration in `P`, if known.
    pub enclosing: Option<DeclId>,
    /// Number of definition-context candidates in `P`.
    pub before_count: usize,
    /// Number of definition-context candidates in `P'`.
    pub after_count: usize,
}

/// Closed reason why a lookup or token-less entry could not be verified
/// (spec/ast.md §4.3.1, §4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NsUnverifiedReason {
    /// `P'` emitted errors (`ill_formed`), so recovery may omit or distort rows.
    IllFormedRecovery,
    /// Certifier reached depth cap or unattributed referent on a referenced entity.
    CertifierUndecided,
}

/// One written-reference row that could not be verified (closed reasons only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsUnverifiedLookup {
    /// Written-reference row in `P`.
    pub row: WrittenRefId,
    /// Raw location of the lookup site.
    pub loc: Loc,
    /// Closed reason.
    pub reason: NsUnverifiedReason,
}

/// One token-less selection that could not be verified (closed reasons only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsUnverifiedTokenLess {
    /// Raw location of the causing construct.
    pub loc: Loc,
    /// Semantic role.
    pub role: TokenLessRole,
    /// Closed reason.
    pub reason: NsUnverifiedReason,
}

/// One external-linkage declaration or definition in a renamed or merged
/// namespace path of `P'`, emitted for cross-unit collision intersection
/// (spec/driver.md "Rename report", WP-4534 §5).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NsRenameExport {
    /// Namespace path in `P'` after the rename (e.g. `["mason", "yaml"]`).
    pub namespace_path: Vec<String>,
    /// Unqualified declared name in `P'`.
    pub name: String,
    /// Declaration kind (`Function`, `Var`, `CXXRecord`, `FunctionTemplate`, ...).
    pub kind: DeclKind,
    /// Effective language linkage (`C` or `Cxx`).
    pub language_linkage: LanguageLinkage,
    /// True when this translation unit defines (not merely declares) the entity.
    pub is_definition: bool,
    /// Canonical Itanium ABI mangled symbol in `P'`, when the entity has a
    /// mangled symbol (distinguishes overloaded functions such as
    /// `mason::f(int)` vs `mason::f(long)`).
    pub mangled_name: Option<String>,
    /// Canonical function/template signature in `P'` (e.g. `"void(int)"`) for
    /// functions and function templates; `None` for non-functions.
    pub signature: Option<String>,
    /// Contributing entity `DeclId`s in `P`.
    pub p_decls: Vec<DeclId>,
}

/// One error diagnostic newly emitted by `P'` that `P` did not emit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsRenameDiag {
    /// Diagnostic identifier, if any.
    pub id: Option<DiagId>,
    /// Rendered diagnostic message.
    pub message: String,
    /// Primary raw location.
    pub loc: Loc,
    /// Attached note locations and messages.
    pub notes: Vec<(Option<DiagId>, String, Loc)>,
}

/// Complete impact report of an in-place namespace rename on one translation
/// unit, produced by `kiln_driver::rename_exact` (WP-4534, spec/ast.md §4.3.1,
/// spec/driver.md "Rename report").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NsRenameReport {
    /// Distinct namespace identities combined by the rename layout.
    pub merges: Vec<NsMerge>,
    /// Entity collisions (`Conflict`) and compatible redeclarations
    /// (`CompatibleRedeclaration`) in merged scopes.
    pub collisions: Vec<NsMergeConflict>,
    /// Written-reference and specialization lookup rows whose outcome changed.
    pub changed_lookups: Vec<NsLookupChange>,
    /// Token-less selections whose outcome changed.
    pub changed_token_less_lookups: Vec<NsTokenLessChange>,
    /// Primary declarations whose signature, owner, entity identity, constant
    /// value, layout, or satisfaction answer changed.
    pub changed_declarations: Vec<NsDeclChange>,
    /// Secondary declarations unmapped solely because a referent changed.
    pub consequence_declarations: Vec<NsDeclChange>,
    /// Advisory: uninstantiated template definition-context candidate sets
    /// that changed between `P` and `P'`.
    pub dependent_candidate_changes: Vec<NsDependentCandidateChange>,
    /// Written-reference rows that could not be verified (closed reasons only).
    pub unverified_lookups: Vec<NsUnverifiedLookup>,
    /// Token-less selections that could not be verified (closed reasons only).
    pub unverified_token_less: Vec<NsUnverifiedTokenLess>,
    /// Per-namespace-path external-linkage declarations/definitions in `P'`
    /// for cross-unit collision detection.
    pub exports: Vec<NsRenameExport>,
    /// True when `P'` emitted error diagnostics that `P` did not.
    pub ill_formed: bool,
    /// Error diagnostics newly introduced by `P'`.
    pub diagnostics: Vec<NsRenameDiag>,
}

impl NsRenameReport {
    /// True when the rename satisfies the §4.1 promise: `P'` is well-formed
    /// and has no `Conflict`/`Unverified` collision, no changed lookup or
    /// token-less selection, no primary changed declaration, and no unverified
    /// entry. (`CompatibleRedeclaration` merges, `dependent_candidate_changes`,
    /// and `exports` are advisory / modulo-merge and do not falsify `is_clean`.)
    pub fn is_clean(&self) -> bool {
        !self.ill_formed
            && !self
                .collisions
                .iter()
                .any(|c| c.kind != NsMergeConflictKind::CompatibleRedeclaration)
            && self.changed_lookups.is_empty()
            && self.changed_token_less_lookups.is_empty()
            && self.changed_declarations.is_empty()
            && self.unverified_lookups.is_empty()
            && self.unverified_token_less.is_empty()
    }
}

/// Precomputed layout, rewrite set, `DeclMap` exemption spec, and affected
/// namespace paths for `kiln_driver::rename_exact`.
#[derive(Clone, Debug)]
pub struct RenamePlan {
    /// Token-level rewrite set applied during `P'` parsing.
    pub rewrites: NsTokenRewrites,
    /// Merged namespace groups from the layout.
    pub merges: Vec<NsMerge>,
    /// Exemptions 1–3 passed to [`crate::exact_map::DeclMap::build_for_rename`].
    pub map_spec: RenameMapSpec,
    /// Canonical renamed and merged namespace paths in `P'` whose external
    /// entities populate [`NsRenameReport::exports`].
    pub export_paths: Vec<Vec<String>>,
    /// For every rewritten root reference token with `symbols.len() > 1`
    /// (wrapped rename), the expected namespace path of each emitted wrapper
    /// prefix component (`len == symbols.len() - 1`).
    pub wrapped_prefix_paths: HashMap<Loc, Vec<Vec<String>>>,
}

/// Computes the complete [`RenamePlan`] (token rewrite set, layout merges,
/// `DeclMap` exemptions, export paths, and wrapped prefix expectations) for
/// `cf` in one validated pass over `ast` and `sm`.
///
/// # Errors
/// Returns [`NsViewError`] on any invalid rename or closed refusal rule of
/// [`rename_rewrites`].
pub fn rename_plan(
    ast: &Ast,
    sm: &SourceManager,
    cf: &NsCounterfactual<'_>,
) -> Result<RenamePlan, NsViewError> {
    let rewrites = rename_rewrites(ast, sm, cf)?;
    if cf.rename_ns.is_empty() {
        return Ok(RenamePlan {
            rewrites,
            merges: Vec::new(),
            map_spec: RenameMapSpec::default(),
            export_paths: Vec::new(),
            wrapped_prefix_paths: HashMap::new(),
        });
    }
    let merges = super::ns_rename_merges(ast, cf)?;
    let RenameInputs { roots, .. } = rename_inputs(ast, cf)?;
    let (before, after, _merged_real) = rename_paths_and_merges(ast, &roots)?;

    let mut path_to_group: BTreeMap<Path, u32> = BTreeMap::new();
    let mut group_members: HashMap<u32, Vec<DeclId>> = HashMap::new();
    let mut ns_group: HashMap<DeclId, u32> = HashMap::new();
    let mut renamed_ns: HashSet<DeclId> = HashSet::new();
    let mut export_path_set: BTreeSet<Vec<String>> = BTreeSet::new();

    for (&r, new_path) in &after {
        let NsRef::Real(d) = r else { continue };
        if d == ast.tu {
            continue;
        }
        let next_id = u32::try_from(path_to_group.len()).unwrap_or(u32::MAX);
        let gid = *path_to_group.entry(new_path.clone()).or_insert(next_id);
        ns_group.insert(d, gid);
        group_members.entry(gid).or_default().push(d);
        let old_path = &before[&r];
        if old_path != new_path {
            renamed_ns.insert(d);
            export_path_set.insert(path_to_strings(ast, new_path));
        }
    }
    let mut merged_groups: HashSet<u32> = HashSet::new();
    for (gid, members) in &group_members {
        if members.len() > 1 {
            merged_groups.insert(*gid);
            if let Some(p) = after.get(&NsRef::Real(members[0])) {
                export_path_set.insert(path_to_strings(ast, p));
            }
        }
    }
    // Wrapper paths that land on an existing namespace also merge (wrapper opens it).
    for m in &merges {
        if let NsRef::Real(d) = m.namespace
            && let Some(&gid) = ns_group.get(&d)
        {
            merged_groups.insert(gid);
            if let Some(p) = after.get(&NsRef::Real(d)) {
                export_path_set.insert(path_to_strings(ast, p));
            }
        }
    }

    // Build expected wrapper prefix paths for wrapped reference tokens.
    let mut wrapped_prefix_paths: HashMap<Loc, Vec<Vec<String>>> = HashMap::new();
    let mut root_full_paths: HashMap<DeclId, (Vec<String>, usize)> = HashMap::new();
    for (&r, new_path) in &after {
        if !roots.contains_key(&r) {
            continue;
        }
        let NsRef::Real(d) = r else { continue };
        let old_path = &before[&r];
        if new_path.len() > old_path.len() {
            root_full_paths.insert(d, (path_to_strings(ast, new_path), old_path.len() - 1));
        }
    }
    if !root_full_paths.is_empty() {
        for (_, row) in ast.written_refs.iter() {
            let Some(entity) = row.entity else { continue };
            let primary = ast.first(ast.strip_shadow(entity));
            if let Some((full, prefix_len)) = root_full_paths.get(&primary)
                && let Some(NsTokenAction::Replace { symbols, .. }) = rewrites.get(row.range.lo)
                && symbols.len() > 1
            {
                let mut prefixes = Vec::with_capacity(symbols.len() - 1);
                for k in 0..(symbols.len() - 1) {
                    prefixes.push(full[..=(*prefix_len + k)].to_vec());
                }
                wrapped_prefix_paths.insert(row.range.lo, prefixes);
            }
        }
    }

    Ok(RenamePlan {
        rewrites,
        merges,
        map_spec: RenameMapSpec { ns_group, renamed_ns, merged_groups },
        export_paths: export_path_set.into_iter().collect(),
        wrapped_prefix_paths,
    })
}

fn path_to_strings(ast: &Ast, path: &[DeclName]) -> Vec<String> {
    path.iter().filter_map(|n| n.as_ident().map(|s| ast.symbols().as_str(s).to_owned())).collect()
}

/// How [`NsTokenRewrites`] transforms one preprocessed token at its raw [`Loc`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NsTokenAction {
    /// Replace the identifier token with `symbols` separated by `::`
    /// (`s0`, `s0 :: s1`, ...). When `inline_last` is true (wrapping an
    /// `inline` namespace opening), `inline` is emitted immediately before
    /// the last symbol (`s0 :: inline s1`).
    Replace {
        /// Replacement identifier spellings (non-empty).
        symbols: Box<[Box<str>]>,
        /// Emit `inline` immediately before the final identifier component.
        inline_last: bool,
    },
    /// Omit the token from the parser's token stream (an `inline` keyword
    /// moved before the wrapped opening's final component).
    Drop,
    /// Emit `namespace w0 :: ... :: wk {` immediately before the token
    /// (wrapping an attributed single-component namespace opening).
    WrapOpen {
        /// Wrapper namespace spellings (non-empty).
        wrappers: Box<[Box<str>]>,
    },
    /// Emit `}` immediately after the token (closing a [`Self::WrapOpen`]).
    WrapClose,
}

/// Token-level rewrite set for an in-place namespace rename (WP-4534,
/// spec/ast.md §4.3.1, spec/parse.md §2.7).
///
/// Keyed by the raw [`Loc`] (`token.span.lo`) of each rewritten token in the
/// original preprocessed stream. Spellings are stored as strings so the set
/// can be applied to a fresh elaboration with its own [`Interner`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NsTokenRewrites {
    actions: HashMap<Loc, NsTokenAction>,
}

impl NsTokenRewrites {
    /// True when no token is rewritten.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    /// The number of distinct token locations rewritten.
    pub fn len(&self) -> usize {
        self.actions.len()
    }

    /// The rewrite action at raw token location `loc`, if any.
    pub fn get(&self, loc: Loc) -> Option<&NsTokenAction> {
        self.actions.get(&loc)
    }

    /// Replacement identifier spellings at `loc`, when the action is
    /// [`NsTokenAction::Replace`].
    pub fn replacement(&self, loc: Loc) -> Option<&[Box<str>]> {
        match self.actions.get(&loc) {
            Some(NsTokenAction::Replace { symbols, .. }) => Some(symbols),
            _ => None,
        }
    }

    /// Iterates over every `(loc, action)` entry in the rewrite set.
    pub fn iter(&self) -> impl Iterator<Item = (Loc, &NsTokenAction)> {
        self.actions.iter().map(|(&loc, action)| (loc, action))
    }
}

fn is_std_name(ast: &Ast, name: DeclName) -> bool {
    name.as_ident().is_some_and(|s| ast.symbols().as_str(s) == "std")
}

fn check_root_path(
    ast: &Ast,
    d: DeclId,
    old: &[DeclName],
    new: &[DeclName],
) -> Result<(), NsViewError> {
    if old.len() > 1 && !new[..new.len() - 1].starts_with(&old[..old.len() - 1]) {
        return Err(NsViewError::InvalidRename(d));
    }
    if old.iter().any(|n| n.is_empty()) || new.iter().any(|n| n.is_empty()) {
        return Err(NsViewError::InvalidRename(d));
    }
    let old_is_std = old.len() == 1 && is_std_name(ast, old[0]);
    let new_is_std = new.len() == 1 && is_std_name(ast, new[0]);
    let wraps_under_std = new.first().is_some_and(|&n| is_std_name(ast, n))
        && !old.first().is_some_and(|&n| is_std_name(ast, n));
    if old_is_std || new_is_std || wraps_under_std {
        return Err(NsViewError::InvalidRename(d));
    }
    Ok(())
}

/// Computes the token-level rewrite set for the in-place namespace renames in
/// `cf` (WP-4534, spec/ast.md §4.3.1).
///
/// The returned [`NsTokenRewrites`] covers:
/// - the namespace-name token of every opening of every rename root (via
///   [`crate::decl_extents::NamespaceHead`], preserving `inline` and
///   attributes when wrapping); and
/// - every written-reference token (and C++26 `^^` reflection operand) naming
///   a rename root.
///
/// Enforces the closed refusal rules of spec/ast.md §4.3.1: macro-origin
/// opening names (`MacroNamespaceName`), shared macro tokens where another
/// expansion does not receive the same rewrite (`SharedMacroToken`), tokens
/// produced by or operands of `#`/`##` or lying in directives
/// (`MacroOperatorOrDirective`), roots or merged destinations declared in
/// imported modules or PCH prefixes (`ImportedOrPchNamespace`), composition
/// with `new_ns`/`rehome_ns`/`add`/`remove` (`RenameComposedWithEdit`), and
/// `std` or unnamed-namespace paths (`InvalidRename`).
///
/// # Errors
/// Returns [`NsViewError`] when the rename is invalid, lacks AST source
/// tables, or violates any closed refusal rule.
pub fn rename_rewrites(
    ast: &Ast,
    sm: &SourceManager,
    cf: &NsCounterfactual<'_>,
) -> Result<NsTokenRewrites, NsViewError> {
    if !cf.new_ns.is_empty()
        || !cf.rehome_ns.is_empty()
        || !cf.add.is_empty()
        || !cf.remove.is_empty()
    {
        return Err(NsViewError::RenameComposedWithEdit);
    }
    if cf.rename_ns.is_empty() {
        return Ok(NsTokenRewrites::default());
    }
    if !ast.written_refs.is_on() || !ast.decl_extents.is_on() {
        return Err(NsViewError::Unanswerable(ast.tu));
    }

    let RenameInputs { roots, .. } = rename_inputs(ast, cf)?;
    let (before, after, merged_real) = rename_paths_and_merges(ast, &roots)?;

    // Check root paths and build each root's replacement suffix after its kept
    // lexical parent prefix.
    let mut root_suffixes: HashMap<DeclId, Box<[Box<str>]>> = HashMap::new();
    let mut ordered_roots: Vec<DeclId> = roots
        .keys()
        .map(|&r| match r {
            NsRef::Real(d) => d,
            NsRef::New(_) => unreachable!(),
        })
        .collect();
    ordered_roots.sort_unstable();

    for &root in &ordered_roots {
        let r = NsRef::Real(root);
        let old = &before[&r];
        let new = &after[&r];
        check_root_path(ast, root, old, new)?;
        if old == new {
            continue;
        }
        let suffix: Box<[Box<str>]> = new[old.len() - 1..]
            .iter()
            .map(|n| ast.symbols().as_str(n.as_ident().expect("valid rename symbol")).into())
            .collect();
        root_suffixes.insert(root, suffix);
    }

    // §4.3: refuse if any rename root or any merged destination has an opening
    // in an imported module / header unit or a restored PCH prefix.
    check_no_imported_or_pch_namespaces(ast, &ordered_roots, &merged_real)?;

    if root_suffixes.is_empty() {
        return Ok(NsTokenRewrites::default());
    }

    let mut actions: HashMap<Loc, NsTokenAction> = HashMap::new();

    // 1. Openings from NamespaceHead (§19.4).
    collect_opening_rewrites(ast, &ordered_roots, &root_suffixes, &mut actions)?;

    // 2. Reference tokens from ast.written_refs and C++26 CXXReflectExpr.
    collect_reference_rewrites(ast, sm, &root_suffixes, &mut actions)?;

    // 3. Macro, #/##, and directive refusal checks (§4.3).
    validate_rewrite_tokens(ast, sm, &actions)?;

    Ok(NsTokenRewrites { actions })
}

type PathsAndMerges = (HashMap<NsRef, Path>, HashMap<NsRef, Path>, Vec<DeclId>);

fn rename_paths_and_merges(
    ast: &Ast,
    roots: &HashMap<NsRef, Path>,
) -> Result<PathsAndMerges, NsViewError> {
    let tu = NsRef::Real(ast.tu);
    let mut openings =
        HashMap::from([(tu, Opening { parent: None, name: DeclName::EMPTY, inline: false })]);
    for d in ast.decls.ids() {
        if let Some(ns) = ast.decls.namespace(d)
            && ast.first(d) == d
            && !hidden_namespace(ast, d)
        {
            openings.insert(
                NsRef::Real(d),
                Opening {
                    parent: Some(NsRef::Real(semantic_namespace(ast, d))),
                    name: ast.decls.get(d).name(),
                    inline: ns.is_inline(),
                },
            );
        }
    }
    let before = paths(&openings, &HashMap::new())?;
    let after = paths(&openings, roots)?;

    let mut by_path = BTreeMap::<Path, Vec<DeclId>>::new();
    for (&r, path) in &after {
        if let NsRef::Real(d) = r
            && d != ast.tu
        {
            by_path.entry(path.clone()).or_default().push(d);
        }
    }
    let mut wrapper_paths: HashSet<Path> = HashSet::new();
    for (&r, path) in roots {
        let old = &before[&r];
        for len in 1..path.len() {
            if len < old.len() && old[..len] == path[..len] {
                continue;
            }
            wrapper_paths.insert(path[..len].to_vec());
        }
    }

    let mut merged = Vec::new();
    for (path, members) in by_path {
        let is_merged = members.len() > 1 || (!members.is_empty() && wrapper_paths.contains(&path));
        if is_merged {
            merged.extend(members);
        }
    }
    merged.sort_unstable();
    merged.dedup();
    Ok((before, after, merged))
}

fn is_imported_or_pch_decl(ast: &Ast, d: DeclId) -> bool {
    ast.modules.owner(d).unit != 0 || d.index() <= ast.restored_decls
}

fn check_no_imported_or_pch_namespaces(
    ast: &Ast,
    roots: &[DeclId],
    merged_real: &[DeclId],
) -> Result<(), NsViewError> {
    let mut checked = HashSet::new();
    for &ns in roots.iter().chain(merged_real.iter()) {
        if !checked.insert(ns) {
            continue;
        }
        for opening in ast.redecls_of(ns) {
            if ast.decls.get(opening).has(DeclFlags::IMPLICIT) {
                continue;
            }
            if is_imported_or_pch_decl(ast, opening) {
                return Err(NsViewError::ImportedOrPchNamespace(opening));
            }
        }
    }
    Ok(())
}

fn collect_opening_rewrites(
    ast: &Ast,
    ordered_roots: &[DeclId],
    root_suffixes: &HashMap<DeclId, Box<[Box<str>]>>,
    actions: &mut HashMap<Loc, NsTokenAction>,
) -> Result<(), NsViewError> {
    for &root in ordered_roots {
        let Some(suffix) = root_suffixes.get(&root) else { continue };
        let old_name = ast.decls.get(root).name().as_ident().map(|s| ast.symbols().as_str(s));
        for opening in ast.redecls_of(root) {
            if ast.decls.get(opening).has(DeclFlags::IMPLICIT) {
                continue;
            }
            let def = ast.namespace_def(opening).ok_or(NsViewError::Unanswerable(opening))?;
            let name_span = def.name.ok_or(NsViewError::InvalidRename(opening))?;
            let name_loc = name_span.lo;
            if name_loc.is_macro() {
                return Err(NsViewError::MacroNamespaceName { decl: opening, at: name_loc });
            }
            if !name_loc.is_file() {
                return Err(NsViewError::InvalidRename(opening));
            }
            if suffix.len() == 1 {
                insert_action(
                    actions,
                    name_loc,
                    NsTokenAction::Replace { symbols: suffix.clone(), inline_last: false },
                )?;
            } else if def.has_attrs && def.component_count == 1 {
                // [namespace.def.general]/1 forbids attributes on a nested
                // namespace definition, so wrap the opening in braces.
                let first_tok = def.inline_kw.unwrap_or(def.namespace_kw);
                if first_tok.is_macro() {
                    return Err(NsViewError::MacroNamespaceName { decl: opening, at: first_tok });
                }
                if !first_tok.is_file() {
                    return Err(NsViewError::InvalidRename(opening));
                }
                let rbrace = def.rbrace.ok_or(NsViewError::InvalidRename(opening))?;
                if rbrace.is_macro() {
                    return Err(NsViewError::MacroNamespaceName { decl: opening, at: rbrace });
                }
                if !rbrace.is_file() {
                    return Err(NsViewError::InvalidRename(opening));
                }
                let wrappers: Box<[Box<str>]> = suffix[..suffix.len() - 1].to_vec().into();
                insert_action(actions, first_tok, NsTokenAction::WrapOpen { wrappers })?;
                insert_action(actions, rbrace, NsTokenAction::WrapClose)?;
                let last = &suffix[suffix.len() - 1];
                if old_name != Some(last.as_ref()) {
                    insert_action(
                        actions,
                        name_loc,
                        NsTokenAction::Replace {
                            symbols: Box::from([last.clone()]),
                            inline_last: false,
                        },
                    )?;
                }
            } else if let Some(inl) = def.inline_kw {
                // [namespace.def.general]/1: `inline namespace a::b` is
                // ill-formed; move `inline` right before the wrapped root's
                // own name (`namespace a::inline b`).
                if inl.is_macro() {
                    return Err(NsViewError::MacroNamespaceName { decl: opening, at: inl });
                }
                if !inl.is_file() {
                    return Err(NsViewError::InvalidRename(opening));
                }
                insert_action(actions, inl, NsTokenAction::Drop)?;
                insert_action(
                    actions,
                    name_loc,
                    NsTokenAction::Replace { symbols: suffix.clone(), inline_last: true },
                )?;
            } else {
                insert_action(
                    actions,
                    name_loc,
                    NsTokenAction::Replace { symbols: suffix.clone(), inline_last: false },
                )?;
            }
        }
    }
    Ok(())
}

fn collect_reference_rewrites(
    ast: &Ast,
    sm: &SourceManager,
    root_suffixes: &HashMap<DeclId, Box<[Box<str>]>>,
    actions: &mut HashMap<Loc, NsTokenAction>,
) -> Result<(), NsViewError> {
    for (id, r) in ast.written_refs.iter() {
        let Some(ent) = r.entity else { continue };
        if ast.decls.get(ent).kind() != DeclKind::Namespace {
            continue;
        }
        if r.found.is_some_and(|f| ast.decls.get(f).kind() != DeclKind::Namespace) {
            continue;
        }
        let root = ast.first(ent);
        let Some(suffix) = root_suffixes.get(&root) else { continue };
        if ast.written_refs.mark_of(id) == LookupMark::Imported {
            return Err(NsViewError::ImportedOrPchNamespace(r.enclosing.unwrap_or(root)));
        }
        if let Some(enc) = r.enclosing
            && is_imported_or_pch_decl(ast, enc)
        {
            return Err(NsViewError::ImportedOrPchNamespace(enc));
        }
        let loc = r.range.lo;
        if !loc.is_valid() {
            return Err(NsViewError::Unanswerable(root));
        }
        insert_action(
            actions,
            loc,
            NsTokenAction::Replace { symbols: suffix.clone(), inline_last: false },
        )?;
    }

    // C++26 `^^ns` / `^^a::ns` reflection operands (`ExprKind::CXXReflectExpr`)
    // naming a rename root directly (when not already covered by a written-ref
    // row).
    let lex_opts = ast.placement_lex_options.unwrap_or_else(|| LexOptions::new(Std::Cxx26));
    for i in 1..=ast.exprs.len() {
        let e = ExprId::new(u32::try_from(i).unwrap_or(u32::MAX));
        let node = ast.exprs.get(e);
        if node.kind() != ExprKind::CXXReflectExpr {
            continue;
        }
        let Reflectee::Namespace(ns) = ast.exprs.reflect_operand(e) else { continue };
        let root = ast.first(ns);
        let Some(suffix) = root_suffixes.get(&root) else { continue };
        let Some(old_sym) = ast.decls.get(root).name().as_ident() else { continue };
        let expected_name = ast.symbols().as_str(old_sym);
        let Some(end) = ast.exprs.end_loc(e) else {
            return Err(NsViewError::Unanswerable(root));
        };
        if end == node.loc() {
            // Synthetic reflection materialized from an NTTP (`R` in
            // `template <decltype(^^int) R>`): has an empty span and no
            // written `^^ns` spelling token to rewrite.
            continue;
        }
        let Some(name_loc) =
            reflect_namespace_name_loc(sm, node.loc(), end, expected_name, lex_opts)
        else {
            return Err(NsViewError::Unanswerable(root));
        };
        insert_action(
            actions,
            name_loc,
            NsTokenAction::Replace { symbols: suffix.clone(), inline_last: false },
        )?;
    }

    Ok(())
}

fn insert_action(
    actions: &mut HashMap<Loc, NsTokenAction>,
    loc: Loc,
    action: NsTokenAction,
) -> Result<(), NsViewError> {
    if let Some(existing) = actions.get(&loc)
        && existing != &action
    {
        return Err(NsViewError::SharedMacroToken { at: loc, other: loc });
    }
    actions.insert(loc, action);
    Ok(())
}

fn reflect_namespace_name_loc(
    sm: &SourceManager,
    expr_loc: Loc,
    expr_end: Loc,
    expected_name: &str,
    lex_opts: LexOptions,
) -> Option<Loc> {
    if !expr_end.is_valid() {
        return None;
    }
    if let Ok(len) = u32::try_from(expected_name.len())
        && let Some(raw_start) = expr_end.to_raw().checked_sub(len)
    {
        let start = Loc::from_raw(raw_start);
        if sm.same_entry_distance(start, expr_end) == Some(len)
            && sm.span_text(Span::new(start, expr_end)) == Some(expected_name)
        {
            return Some(start);
        }
    }
    // Slow path for line splices or UCNs inside the reflected identifier.
    let (entry_lo, _) = sm.entry_bounds(expr_end)?;
    let scan_lo =
        if sm.same_entry_distance(expr_loc, expr_end).is_some() { expr_loc } else { entry_lo };
    let sp_lo = sm.spelling_loc(scan_lo);
    let sp_end = sm.spelling_loc(expr_end);
    let (file, lo_off) = sm.offset_of(sp_lo)?;
    let (file_end, end_off) = sm.offset_of(sp_end)?;
    if file != file_end || lo_off > end_off {
        return None;
    }
    let file_base = Loc::from_raw(sp_lo.to_raw().checked_sub(lo_off)?);
    let interner = Interner::new();
    let wanted = interner.intern(expected_name);
    let mut lexer = Lexer::new_in_range(sm, &interner, file, lo_off..end_off, file_base, lex_opts);
    let mut found_sp: Option<Loc> = None;
    loop {
        let tok = lexer.next();
        if tok.kind == TokKind::Eof || tok.span.lo >= sp_end {
            break;
        }
        if let TokKind::Identifier(sym) = tok.kind
            && sym == wanted
            && tok.span.hi == sp_end
        {
            found_sp = Some(tok.span.lo);
        }
    }
    let tok_sp_lo = found_sp?;
    let dist = sp_end.to_raw().checked_sub(tok_sp_lo.to_raw())?;
    let start = Loc::from_raw(expr_end.to_raw().checked_sub(dist)?);
    sm.same_entry_distance(start, expr_end).map(|_| start)
}

#[expect(
    clippy::disallowed_methods,
    reason = "position: check synthetic virtual buffer name for macro/paste refusal"
)]
fn is_synthetic_buffer(sm: &SourceManager, file: FileId) -> bool {
    matches!(sm.file_name(file), SCRATCH_BUFFER_NAME | "<built-in>" | "<command line>")
}

fn validate_rewrite_tokens(
    ast: &Ast,
    sm: &SourceManager,
    actions: &HashMap<Loc, NsTokenAction>,
) -> Result<(), NsViewError> {
    let lex_opts = ast.placement_lex_options.unwrap_or_else(|| LexOptions::new(Std::Cxx26));
    let mut ordered: Vec<(Loc, &NsTokenAction)> = actions.iter().map(|(&l, a)| (l, a)).collect();
    ordered.sort_unstable_by_key(|&(l, _)| l);

    // Physical (file, offset) -> (first rewritten Loc, action) for every
    // macro-origin rewritten token.
    let mut watched: HashMap<(FileId, u32), (Loc, &NsTokenAction)> = HashMap::new();
    let mut watched_by_file: HashMap<FileId, Vec<u32>> = HashMap::new();
    let mut dir_cache: HashMap<FileId, Vec<(u32, u32)>> = HashMap::new();

    for &(loc, action) in &ordered {
        let spell = sm.spelling_loc(loc);
        let Some((spell_file, spell_off)) = sm.offset_of(spell) else {
            return Err(NsViewError::MacroOperatorOrDirective(loc));
        };
        if is_synthetic_buffer(sm, spell_file) {
            return Err(NsViewError::MacroOperatorOrDirective(loc));
        }
        let exp = sm.expansion_loc(loc);
        if !exp.is_file() || lies_in_directive(sm, exp, lex_opts, &mut dir_cache) {
            return Err(NsViewError::MacroOperatorOrDirective(loc));
        }
        if !loc.is_macro() {
            continue;
        }
        // Walk the spelling chain for macro-argument `#`/`##` operands and
        // `#embed`.
        let mut cur = loc;
        while cur.is_macro() {
            let Some(info) = sm.expansion_info(cur) else {
                return Err(NsViewError::MacroOperatorOrDirective(loc));
            };
            match info.kind {
                ExpansionKind::Embed => return Err(NsViewError::MacroOperatorOrDirective(loc)),
                ExpansionKind::MacroArg => {
                    let Some(parent_info) = sm.expansion_info(info.expansion.lo) else {
                        return Err(NsViewError::MacroOperatorOrDirective(loc));
                    };
                    if param_used_with_hash_or_paste(
                        sm,
                        parent_info.spelling_range(),
                        info.expansion,
                        lex_opts,
                    ) {
                        return Err(NsViewError::MacroOperatorOrDirective(loc));
                    }
                }
                ExpansionKind::Macro { .. } => {}
            }
            let next = sm.immediate_spelling_loc(cur);
            if !next.is_valid() || next == cur {
                return Err(NsViewError::MacroOperatorOrDirective(loc));
            }
            cur = next;
        }
        if let Some(&(first_loc, first_action)) = watched.get(&(spell_file, spell_off)) {
            if first_action != action {
                return Err(NsViewError::SharedMacroToken { at: first_loc, other: loc });
            }
        } else {
            watched.insert((spell_file, spell_off), (loc, action));
            watched_by_file.entry(spell_file).or_default().push(spell_off);
        }
    }

    if watched.is_empty() {
        return Ok(());
    }
    for offs in watched_by_file.values_mut() {
        offs.sort_unstable();
        offs.dedup();
    }

    // Build the spelling-forwarding DAG over all expansion entries covering
    // any watched physical spelling site. Every leaf expansion of a watched
    // spelling site must receive the exact same rewrite action.
    let mut nodes: Vec<((FileId, u32), Loc)> = Vec::new();
    let mut forwarded: HashSet<Loc> = HashSet::new();

    for entry in sm.expansion_entries(0) {
        let base_spell = sm.spelling_loc(entry.info.base);
        let Some((file, start_off)) = sm.offset_of(base_spell) else { continue };
        let Some(offs) = watched_by_file.get(&file) else { continue };
        let end_off = start_off.saturating_add(entry.info.len);
        let lo = offs.partition_point(|&o| o < start_off);
        for &off in &offs[lo..] {
            if off >= end_off {
                break;
            }
            let cand = entry.info.base.with_offset(off - start_off);
            let imm = sm.immediate_spelling_loc(cand);
            if imm.is_macro() {
                forwarded.insert(imm);
            }
            nodes.push(((file, off), cand));
        }
    }

    for (key, cand) in nodes {
        if forwarded.contains(&cand) {
            continue;
        }
        let &(at, expected_action) = &watched[&key];
        if actions.get(&cand) != Some(expected_action) {
            return Err(NsViewError::SharedMacroToken { at, other: cand });
        }
    }

    Ok(())
}

/// True when file location `loc` lies on a preprocessing directive line
/// (`#` or `%:` at the start of a logical line).
fn lies_in_directive(
    sm: &SourceManager,
    loc: Loc,
    lex_opts: LexOptions,
    cache: &mut HashMap<FileId, Vec<(u32, u32)>>,
) -> bool {
    let Some((file, off)) = sm.offset_of(loc) else { return true };
    let ranges = cache.entry(file).or_insert_with(|| directive_ranges(sm, file, lex_opts));
    offset_in_ranges(ranges, off)
}

fn offset_in_ranges(ranges: &[(u32, u32)], off: u32) -> bool {
    let idx = ranges.partition_point(|&(_, end)| end <= off);
    ranges.get(idx).is_some_and(|&(start, end)| off >= start && off < end)
}

/// Scans `file` with `kiln_lex::Lexer`, returning sorted half-open byte ranges
/// `[start, end)` of preprocessing directives. Driving the scan through the
/// real lexer ensures exact agreement on comments, raw strings, UCNs, line
/// splices, digraphs, trigraphs, pp-numbers, and Unicode whitespace.
fn directive_ranges(sm: &SourceManager, file: FileId, lex_opts: LexOptions) -> Vec<(u32, u32)> {
    let base = sm.loc(file, 0);
    let opts = LexOptions { keep_comments: false, ..lex_opts };
    let interner = Interner::new();
    let mut lexer = Lexer::new(sm, &interner, file, base, opts);
    let mut ranges = Vec::new();
    let mut dir_start: Option<u32> = None;
    let mut dir_end: u32 = 0;

    loop {
        let tok = lexer.next();
        if tok.kind == TokKind::Eof {
            break;
        }
        let lo = tok.span.lo.to_raw().saturating_sub(base.to_raw());
        let hi = tok.span.hi.to_raw().saturating_sub(base.to_raw());
        if tok.kind == TokKind::Eod {
            if let Some(start) = dir_start.take() {
                ranges.push((start, dir_end.max(lo)));
            }
            continue;
        }
        if tok.has(kiln_lex::TokFlags::START_OF_LINE) {
            if let Some(start) = dir_start.take() {
                ranges.push((start, dir_end));
            }
            if tok.kind == TokKind::Punct(Punct::Hash) {
                dir_start = Some(lo);
                dir_end = hi;
                lexer.set_in_directive(true);
            }
        } else if dir_start.is_some() {
            dir_end = hi;
        }
    }
    if let Some(start) = dir_start {
        ranges.push((start, dir_end));
    }
    ranges
}

/// True if the parameter named by `param_exp` in the macro replacement list
/// `body_range` appears as an operand of `#` or `##` (including inside
/// `#__VA_OPT__(...)` or adjacent `## __VA_OPT__(...)`).
fn param_used_with_hash_or_paste(
    sm: &SourceManager,
    body_range: Span,
    param_exp: Span,
    lex_opts: LexOptions,
) -> bool {
    let body_lo = sm.spelling_loc(body_range.lo);
    let body_hi = sm.spelling_loc(body_range.hi);
    let param_lo = sm.spelling_loc(param_exp.lo);
    let param_hi = sm.spelling_loc(param_exp.hi);
    let Some((file, body_lo_off)) = sm.offset_of(body_lo) else { return true };
    let Some((file_hi, body_hi_off)) = sm.offset_of(body_hi) else { return true };
    let Some((pfile, param_lo_off)) = sm.offset_of(param_lo) else { return true };
    let Some((pfile_hi, param_hi_off)) = sm.offset_of(param_hi) else { return true };
    if file != file_hi
        || pfile != pfile_hi
        || body_lo_off > body_hi_off
        || param_lo_off > param_hi_off
        || sm.same_entry_distance(body_lo, body_hi).is_none()
        || sm.same_entry_distance(param_lo, param_hi).is_none()
    {
        return true;
    }
    let Some(body_base) = body_lo.to_raw().checked_sub(body_lo_off).map(Loc::from_raw) else {
        return true;
    };
    let Some(param_base) = param_lo.to_raw().checked_sub(param_lo_off).map(Loc::from_raw) else {
        return true;
    };

    let interner = Interner::new();
    let mut plex =
        Lexer::new_in_range(sm, &interner, pfile, param_lo_off..param_hi_off, param_base, lex_opts);
    let param_tok = plex.next();
    let TokKind::Identifier(param_sym) = param_tok.kind else { return true };
    let va_opt_sym = interner.intern("__VA_OPT__");

    let mut toks: Vec<Token> = Vec::new();
    let mut blex =
        Lexer::new_in_range(sm, &interner, file, body_lo_off..body_hi_off, body_base, lex_opts);
    loop {
        let tok = blex.next();
        if tok.kind == TokKind::Eof || tok.span.lo >= body_hi {
            break;
        }
        if tok.kind != TokKind::Comment {
            toks.push(tok);
        }
    }

    let is_hash = |idx: usize| matches!(toks[idx].kind, TokKind::Punct(Punct::Hash));
    let is_paste = |idx: usize| matches!(toks[idx].kind, TokKind::Punct(Punct::HashHash));

    for (i, tok) in toks.iter().enumerate() {
        if let TokKind::Identifier(sym) = tok.kind
            && sym == param_sym
        {
            if i > 0 && (is_hash(i - 1) || is_paste(i - 1)) {
                return true;
            }
            if i >= 2 && is_hash(i - 2) && sm.span_text(toks[i - 1].span) == Some("@") {
                return true;
            }
            if i + 1 < toks.len() && is_paste(i + 1) {
                return true;
            }
        }
        if let TokKind::Identifier(sym) = tok.kind
            && sym == va_opt_sym
            && toks.get(i + 1).is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen))
        {
            let mut depth = 1u32;
            let mut j = i + 2;
            let mut mentions_param = false;
            while j < toks.len() && depth > 0 {
                match toks[j].kind {
                    TokKind::Punct(Punct::LParen) => depth += 1,
                    TokKind::Punct(Punct::RParen) => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    TokKind::Identifier(s) if s == param_sym => mentions_param = true,
                    _ => {}
                }
                j += 1;
            }
            let close_idx = j;
            if mentions_param
                && ((i > 0 && (is_hash(i - 1) || is_paste(i - 1)))
                    || (close_idx + 1 < toks.len() && is_paste(close_idx + 1)))
            {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::DeclHead;
    use crate::modules::{Owner, UnitInfo, UnitKind};
    use crate::types::TypeContext;
    use std::sync::Arc;

    #[test]
    fn empty_and_imported_module_unit_checks() {
        let interner = Arc::new(Interner::new());
        let sm = SourceManager::new();
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::default());
        ast.written_refs.set_on(true);
        ast.decl_extents.set_on(true);

        // Empty counterfactual returns an empty rewrite set.
        let empty = rename_rewrites(&ast, &sm, &NsCounterfactual::NONE).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert_eq!(empty.get(Loc::INVALID), None);
        assert_eq!(empty.replacement(Loc::INVALID), None);

        // A namespace owned by an imported module unit (`unit != 0`) is refused.
        let file = sm.add_virtual("mod.cpp", "namespace m_ns {}".to_owned()).unwrap();
        let loc = sm.loc(file, 10);
        let name_span = Span::new(loc, sm.loc(file, 14));
        ast.modules.active = true;
        ast.modules.units.push(UnitInfo::default());
        ast.modules.units.push(UnitInfo {
            key: "M".to_owned(),
            kind: UnitKind::Interface,
            module: Some("M".to_owned()),
            ..Default::default()
        });
        let sym = interner.intern("m_ns");
        let next_id = ast.decls.next_id();
        ast.modules.set_owner_from(next_id, Owner { unit: 1, purview: true, exported: true });
        let head = DeclHead::new(ast.tu, DeclName::ident(sym), loc);
        let ns = ast.builder().namespace(head, false, None);
        ast.decl_extents.entry(ns).unwrap().name = name_span;
        let target = [interner.intern("renamed")];
        let cf = NsCounterfactual { rename_ns: &[(ns, &target)], ..Default::default() };
        assert_eq!(rename_rewrites(&ast, &sm, &cf), Err(NsViewError::ImportedOrPchNamespace(ns)));
    }

    #[test]
    fn directive_ranges_handles_multiline_comments_splices_raw_strings_and_unicode_ws() {
        let scan = |src: &str| {
            let sm = SourceManager::new();
            let file = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
            directive_ranges(&sm, file, LexOptions::new(Std::Cxx26))
        };

        // Multi-line block comment containing a line starting with `#` does not
        // turn following code into a directive.
        let src = "namespace llvm { int v = 1; }\n/* c\n#x */ int a = llvm::v;\n";
        let ranges = scan(src);
        assert!(ranges.is_empty(), "{ranges:?}");

        // Block comment preceding `#define` keeps `#` at start of logical line.
        let src = "/* c\n*/ #define X llvm::v\nint ok = llvm::v;\n";
        let ranges = scan(src);
        let dir_off = u32::try_from(src.find("llvm::v").unwrap()).unwrap();
        let ok_off = u32::try_from(src.find("int ok").unwrap()).unwrap();
        assert!(offset_in_ranges(&ranges, dir_off));
        assert!(!offset_in_ranges(&ranges, ok_off));

        // Block comment spanning lines inside a directive keeps the directive open.
        let src = "#define FOO /* c\n*/ bar\nint ok;\n";
        let ranges = scan(src);
        let bar_off = u32::try_from(src.find("bar").unwrap()).unwrap();
        let ok_off = u32::try_from(src.find("int ok").unwrap()).unwrap();
        assert!(offset_in_ranges(&ranges, bar_off));
        assert!(!offset_in_ranges(&ranges, ok_off));

        // Raw string containing `#` at start of line, and digit separator before directive.
        let src = "const char* s = R\"(\n#not_dir\n)\";\nint n = 1'000;\n%:define Z 1\n";
        let ranges = scan(src);
        let not_dir = u32::try_from(src.find("#not_dir").unwrap()).unwrap();
        let z_off = u32::try_from(src.find("define Z").unwrap()).unwrap();
        assert!(!offset_in_ranges(&ranges, not_dir));
        assert!(offset_in_ranges(&ranges, z_off));

        // Non-raw-string prefixes (`$`, UTF-8, UCN, spliced, pp-number) and
        // Unicode whitespace (NBSP U+00A0, ideographic space U+3000, and NBSP
        // before a raw string containing `/*`) all agree with `kiln_lex`.
        for src in [
            "const char *k = a$R\"(\";\n#pragma foo llvm::tag\nconst char *z = \")\";\n",
            "const char *k = \u{00e9}R\"(\";\n#pragma foo llvm::tag\nconst char *z = \")\";\n",
            "const char *k = \\u00e9R\"(\";\n#pragma foo llvm::tag\nconst char *z = \")\";\n",
            "const char *k = a\\\nR\"(\";\n#pragma foo llvm::tag\nconst char *z = \")\";\n",
            "auto k = .5R\"(\";\n#pragma foo llvm::tag\nconst char *z = \")\";\n",
            "\u{00a0}#pragma foo llvm::tag\n",
            "\u{3000}#pragma foo llvm::tag\n",
            "const char *k =\u{00a0}R\"(a\"/*)\";\n#pragma foo llvm::tag\n/* */\n",
        ] {
            let ranges = scan(src);
            let tag_off = u32::try_from(src.find("llvm::tag").unwrap()).unwrap();
            assert!(offset_in_ranges(&ranges, tag_off), "missed pragma in:\n{src}");
        }
    }
}
