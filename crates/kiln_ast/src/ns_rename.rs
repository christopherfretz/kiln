//! In-place namespace renames and the resulting namespace openings.

use super::{
    ALIAS_DEPTH_BOUND, CHAIN_BOUND, LookupLimit, NamespaceLookupAt, NsCounterfactual, NsHeld,
    NsRef, NsViewError, PositionedLookup, View, rule, semantic_namespace, tally,
};
use crate::Ast;
use crate::attr::{AttrKind, AttrSyntax};
use crate::consts::{ConstValue, Scalar};
use crate::decl::{DeclFlags, DeclKind, ParamData, TagKind, VarStorage};
use crate::expr::ExprKind;
use crate::ids::{
    ArgListId, AttrId, DeclId, ExprId, QualType, RawId, TemplateNameId, TemplateParamListId,
};
use crate::linkage::Linkage;
use crate::lookup::LookupFlags;
use crate::lookup::{LookupKind, NsLookupResult};
use crate::names::{DeclName, OverloadedOperator};
use crate::static_init::StaticInit;
use crate::templates::SpecKind;
use crate::types::{ArgView, FuncProto, TemplateName, TypeView};
use crate::written_refs::{
    AdlSet, QualLink, REF_BUILTIN, REF_DEPENDENT, REF_INEXACT, REF_MEMBER, REF_UNRESOLVED,
    RefLookup, RefRole, TokenLessCause, TokenLessRole, TokenLessSelection, WrittenRef,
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
            let Some(parent) = group.parent.filter(|_| group.placed) else { continue };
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

/// How declarations of the same name from distinct openings interact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NsMergeConflictKind {
    /// The declarations conflict.
    Conflict,
    /// The declarations are compatible redeclarations of one entity.
    CompatibleRedeclaration,
    /// The available evidence cannot distinguish a conflict from an overload
    /// or compatible redeclaration.
    Unverified,
}

/// Declarations that conflict or become redeclarations after a merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NsMergeConflict {
    /// The merged namespace in which both declarations appear.
    pub namespace: NsRef,
    /// The shared declaration name.
    pub name: DeclName,
    /// The original declarations, in declaration order.
    pub declarations: [DeclId; 2],
    /// Whether the pair can redeclare a single entity.
    pub kind: NsMergeConflictKind,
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

/// An ordinary lookup performed for a compiler-initiated selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NsTokenLessLookupChange {
    /// The original implicit selection, including its location and holder.
    pub selection: TokenLessSelection,
    /// The operator name whose ordinary candidate set changed.
    pub name: DeclName,
    /// The original candidate set. This can be empty.
    pub before: PositionedLookup,
    /// The candidate set at the same site under the rename view.
    pub after: PositionedLookup,
}

/// The evidence a caller needs before applying an in-place namespace edit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NsRenameReport {
    /// Merged namespace scopes, including descendant scopes.
    pub merges: Vec<NsMerge>,
    /// Cross-opening declaration conflicts, compatible redeclarations,
    /// and declaration pairs that need further proof.
    pub collisions: Vec<NsMergeConflict>,
    /// Originally written lookups whose candidate sets changed.
    pub changed_lookups: Vec<NsLookupChange>,
    /// Potentially affected written names whose lookup could not be proved.
    pub unverified_lookups: Vec<WrittenRefId>,
    /// Compiler-initiated selections whose ordinary lookup changed.
    pub changed_token_less_lookups: Vec<NsTokenLessLookupChange>,
    /// Compiler-initiated selections whose lookup could not be proved.
    pub unverified_token_less: Vec<TokenLessSelection>,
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
    NamespaceLookupAt::new(ast, sm, cf)?.rename_report()
}

pub(super) fn rename_report(
    renamed: &NamespaceLookupAt<'_, '_>,
    sm: &SourceManager,
) -> Result<NsRenameReport, NsViewError> {
    let view = &renamed.view;
    let ast = view.ast;
    let Some(layout) = &view.rename_layout else { return Ok(NsRenameReport::default()) };
    if !ast.written_refs.is_on() || !ast.written_refs.unrecorded().is_empty() {
        return Err(NsViewError::Unanswerable(ast.tu));
    }
    let plain = NamespaceLookupAt::new(ast, sm, &NsCounterfactual::NONE)?;
    let (merges, collisions, watch_names) = merge_evidence(view, layout);
    let mut report = NsRenameReport { merges, collisions, ..Default::default() };
    let refs = &ast.written_refs;
    let mut adl = RenameAdl { view, plain: &plain.view, touched: HashMap::new() };
    for row in refs.token_less_selections() {
        let adl_set = refs.token_less_adl_set(row);
        let ordinary_unverified = token_less_ordinary_changes(
            &plain,
            renamed,
            row,
            &watch_names,
            &mut report.changed_token_less_lookups,
        );
        if adl.touches(adl_set, row.how) || ordinary_unverified {
            report.unverified_token_less.push(*row);
        }
    }
    let mut instantiated_adl = HashSet::new();
    for (_, spec) in refs.specs() {
        if adl.touches(refs.spec_adl_set(spec), spec.how) {
            instantiated_adl.insert(spec.entry);
        }
    }
    for (key, _) in refs.subst_keys() {
        for row in refs.subst_rows(key) {
            if adl.touches(refs.subst_adl_set(row), row.how) {
                instantiated_adl.insert(row.entry);
            }
        }
    }
    for (id, row) in refs.iter() {
        if instantiated_adl.contains(&id) || adl.touches(refs.adl_set(id), row.how) {
            report.unverified_lookups.push(id);
            continue;
        }
        if outside_namespace_lookup(ast, row) {
            continue;
        }
        if dependent_adl_call(ast, sm, id, row) {
            report.unverified_lookups.push(id);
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
        let (Ok(Some(before)), Ok(after)) = (get(&plain), get(renamed)) else {
            report.unverified_lookups.push(id);
            continue;
        };
        // Reject cases where a namespace-only query already failed to
        // reproduce the recorded reference.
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

/// Reports ordinary operator lookup independently of ADL and overload
/// resolution. Optional searches still count when their original set was
/// empty, such as an implicit await using its operand as the awaiter.
fn token_less_ordinary_changes(
    plain: &NamespaceLookupAt<'_, '_>,
    renamed: &NamespaceLookupAt<'_, '_>,
    row: &TokenLessSelection,
    watch_names: &HashSet<DeclName>,
    changes: &mut Vec<NsTokenLessLookupChange>,
) -> bool {
    use OverloadedOperator as Op;
    use TokenLessRole::{DefaultedCmpMember, OperatorCoAwait, RangeDeref, RangeInc, RangeNe};

    let view = &renamed.view;
    let ast = view.ast;
    let fallback = match row.role {
        OperatorCoAwait => DeclName::operator(Op::Coawait),
        RangeDeref => DeclName::operator(Op::Star),
        RangeInc => DeclName::operator(Op::PlusPlus),
        RangeNe => DeclName::operator(Op::ExclaimEqual),
        DefaultedCmpMember => match row.cause {
            TokenLessCause::Decl(d) => ast.decls.get(d).name(),
            _ => DeclName::EMPTY,
        },
        _ => return false,
    };
    let refs = &ast.written_refs;
    if row.how == RefLookup::Builtin && refs.token_less_adl_set(row).is_none() {
        return false;
    }
    let names = match refs.token_less_lookup_names(row) {
        [] if fallback.is_empty() => return row.holder.is_none_or(|d| view.inside_rename(d)),
        [] => std::slice::from_ref(&fallback),
        names => names,
    };
    let inside = row.holder.is_some_and(|d| view.inside_rename(d));
    let mut unverified = false;
    for &name in names {
        if !inside && !watch_names.contains(&name) {
            continue;
        }
        let Some(holder) = row.holder else { return true };
        let (Ok(before), Ok(after)) = (
            plain.implicit_operator_lookup(row.loc, holder, name),
            renamed.implicit_operator_lookup(row.loc, holder, name),
        ) else {
            unverified = true;
            continue;
        };
        if !same_lookup(view, &before, &after) {
            changes.push(NsTokenLessLookupChange { selection: *row, name, before, after });
        }
    }
    unverified
}

struct RenameAdl<'v, 'a, 'c, 'p> {
    view: &'v View<'a, 'c>,
    plain: &'v View<'a, 'p>,
    touched: HashMap<DeclId, bool>,
}

impl RenameAdl<'_, '_, '_, '_> {
    fn touches(&mut self, set: Option<&AdlSet>, how: RefLookup) -> bool {
        let Some(set) = set else { return matches!(how, RefLookup::Adl | RefLookup::Both) };
        let view = self.view;
        set.namespaces().iter().any(|&d| {
            *self.touched.entry(d).or_insert_with(|| {
                let original = NsRef::Real(d);
                view.inside_rename(d)
                    || self.plain.inline_set(original) != view.inline_set(view.norm(original))
            })
        }) || set
            .classes()
            .iter()
            .chain(set.enums())
            .chain(set.bringers_raw())
            .any(|&d| view.inside_rename(d))
    }
}

fn dependent_adl_call(ast: &Ast, sm: &SourceManager, id: WrittenRefId, row: &WrittenRef) -> bool {
    if row.flags & REF_DEPENDENT == 0 && !row.would_be_dependent() {
        return false;
    }
    if row.role == RefRole::Operator {
        return true;
    }
    if row.role != RefRole::Expr
        || !matches!(row.qualifier.link(), QualLink::None)
        || row.flags & REF_MEMBER != 0
    {
        return false;
    }
    let refs = &ast.written_refs;
    if refs.found_set_id(id).is_some_and(|set| refs.found_set(set).adl()) {
        return true;
    }
    // With no recorded candidate set, a dependent unqualified call may
    // still acquire candidates from any renamed namespace on instantiation.
    let end = refs.template_args(id).map_or(row.range.hi, |(_, hi)| hi);
    let Some((file, offset)) = sm.offset_of(end) else { return true };
    let Some(mut tail) = sm.text(file).get(offset as usize..) else { return true };
    loop {
        tail = tail.trim_start();
        if let Some(comment) = tail.strip_prefix("/*") {
            let Some((_, rest)) = comment.split_once("*/") else { return true };
            tail = rest;
        } else if let Some(comment) = tail.strip_prefix("//") {
            let Some((_, rest)) = comment.split_once('\n') else { return false };
            tail = rest;
        } else {
            return tail.starts_with(['(', '<', '>']);
        }
    }
}

fn outside_namespace_lookup(ast: &Ast, row: &WrittenRef) -> bool {
    match row.role {
        RefRole::UsingDecl | RefRole::UsingDirective | RefRole::NamespaceAlias => return false,
        RefRole::Label | RefRole::Designator | RefRole::Member | RefRole::MemInit => return true,
        _ => {}
    }
    if row.flags & (REF_BUILTIN | REF_MEMBER) != 0 || row.how == RefLookup::Injected {
        return true;
    }
    row.entity.is_some_and(|d| {
        let decl = ast.decls.get(d);
        matches!(
            decl.kind(),
            DeclKind::ParmVar
                | DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm
        ) || ast.is_function_local(d)
            || decl.ctx().is_some_and(|ctx| crate::assoc::is_class_kind(ast.decls.get(ctx).kind()))
    })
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
    let symbol = |r: &WrittenRef| {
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
    let mut block = HashMap::<NsRef, Vec<(DeclName, NsRef, DeclId)>>::new();
    for (&(home, name), rows) in view.local_externs() {
        let dest = view.norm(home);
        if layout.groups.get(&dest).is_some_and(|group| group.members.len() > 1) {
            block.entry(dest).or_default().extend(
                rows.iter().copied().filter(|&d| !view.removed(d)).map(|d| (name, home, d)),
            );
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
        for &(name, home, d) in block.get(&namespace).into_iter().flatten() {
            by_name.entry(name).or_default().push((home, d));
        }
        for &(_, d) in view.cf.add.iter().filter(|&&(ns, _)| view.norm(ns) == namespace) {
            let name = ast.decls.get(d).name();
            by_name.entry(name).or_default().push((NsRef::Real(view.member_home(d)), d));
        }
        for (name, mut rows) in by_name {
            rows.sort_unstable_by_key(|&(_, d)| d);
            for (i, &(home, left)) in rows.iter().enumerate() {
                for &(right_home, right) in &rows[i + 1..] {
                    if home != right_home
                        && let Some(kind) = merge_conflict(view, left, right)
                    {
                        collisions.push(NsMergeConflict {
                            namespace,
                            name,
                            declarations: [left, right],
                            kind,
                        });
                    }
                }
            }
        }
    }
    collisions.dedup();
    (merges, collisions, watched)
}

fn merge_conflict(view: &View<'_, '_>, left: DeclId, right: DeclId) -> Option<NsMergeConflictKind> {
    use NsMergeConflictKind::{CompatibleRedeclaration, Conflict};
    let ast = view.ast;
    let direct = ast.strip_shadow(left) == left && ast.strip_shadow(right) == right;
    let left = ast.strip_shadow(left);
    let right = ast.strip_shadow(right);
    if ast.first(left) == ast.first(right)
        || (ast.decls.get(left).kind() == DeclKind::Namespace
            && ast.decls.get(right).kind() == DeclKind::Namespace
            && view.norm(NsRef::Real(left)) == view.norm(NsRef::Real(right)))
        || (view.plain_tag(left) && view.hides_tags(right))
        || (view.plain_tag(right) && view.hides_tags(left))
    {
        return None;
    }
    let kind = |d| ast.decls.get(d).kind();
    let defined = |d| ast.redecls_of(d).any(|r| ast.decls.get(r).misc().is_definition());
    let same_type = || match (ast.decls.get(left).ty(), ast.decls.get(right).ty()) {
        (Some(l), Some(r)) => ast.types.same_type(l, r),
        _ => false,
    };
    let same_linkage = || {
        ast.linkage(left) == ast.linkage(right)
            && ast.module_attachment(left) == ast.module_attachment(right)
            && ast.is_extern_c(left) == ast.is_extern_c(right)
    };
    let classify =
        |compatible| Some(if direct && compatible { CompatibleRedeclaration } else { Conflict });
    match (kind(left), kind(right)) {
        (DeclKind::CXXRecord, DeclKind::CXXRecord)
            if view.plain_tag(left) && view.plain_tag(right) =>
        {
            let union = |d| ast.decls.record(d).is_some_and(|r| r.tag == TagKind::Union);
            return classify(
                union(left) == union(right) && same_linkage() && !(defined(left) && defined(right)),
            );
        }
        (DeclKind::TypeAlias | DeclKind::Typedef, DeclKind::TypeAlias | DeclKind::Typedef) => {
            return classify(same_type() && same_linkage());
        }
        (DeclKind::Var, DeclKind::Var) => {
            return Some(if direct {
                variable_merge(view, left, right, same_linkage())
            } else {
                Conflict
            });
        }
        (DeclKind::ClassTemplate, DeclKind::ClassTemplate) => {
            return Some(if direct && same_linkage() {
                class_template_merge(view, left, right)
            } else {
                Conflict
            });
        }
        (DeclKind::Enum, DeclKind::Enum) => {
            return classify(
                opaque_enums_match(ast, left, right)
                    && same_linkage()
                    && !(defined(left) && defined(right)),
            );
        }
        (DeclKind::FunctionTemplate, DeclKind::FunctionTemplate) => {
            return function_merge(view, left, right, true, direct, same_linkage());
        }
        (DeclKind::Function, DeclKind::Function) => {
            return function_merge(view, left, right, false, direct, same_linkage());
        }
        (DeclKind::FunctionTemplate, DeclKind::Function)
        | (DeclKind::Function, DeclKind::FunctionTemplate) => return None,
        _ => {}
    }
    Some(Conflict)
}

fn opaque_enums_match(ast: &Ast, left: DeclId, right: DeclId) -> bool {
    let (Some(left), Some(right)) = (ast.decls.enumeration(left), ast.decls.enumeration(right))
    else {
        return false;
    };
    left.is_scoped() == right.is_scoped()
        && left.is_fixed()
        && right.is_fixed()
        && left.int_type.zip(right.int_type).is_some_and(|(l, r)| ast.types.same_type(l, r))
}

fn class_template_merge(view: &View<'_, '_>, left: DeclId, right: DeclId) -> NsMergeConflictKind {
    let ast = view.ast;
    let template = |d| {
        let info = ast.template_info(d)?;
        let pattern = info.pattern?;
        let union = ast.decls.record(pattern)?.tag == TagKind::Union;
        let defined = ast.redecls_of(pattern).any(|d| ast.decls.get(d).misc().is_definition());
        Some((info.params, union, defined))
    };
    let (
        Some((left_head, left_union, left_defined)),
        Some((right_head, right_union, right_defined)),
    ) = (template(left), template(right))
    else {
        return NsMergeConflictKind::Unverified;
    };
    if left_union != right_union
        || left_defined && right_defined
        || template_defaults_overlap(ast, left, right)
    {
        return NsMergeConflictKind::Conflict;
    }
    let heads = compare_template_heads(view, left_head, right_head, 0);
    let specializations = |d| {
        ast.templates.specs_of(ast.first(d)).iter().filter_map(|&s| {
            let (_, spec) = ast.spec_info(s)?;
            (spec.kind == SpecKind::ExplicitSpecialization).then_some(spec.args)
        })
    };
    let partials = |d| !ast.templates.partials_of(ast.first(d)).is_empty();
    let partial_overlap = partials(left)
        && (partials(right) || specializations(right).next().is_some())
        || partials(right) && specializations(left).next().is_some();
    let explicit_overlap = specializations(left).any(|l| {
        specializations(right).any(|r| compare_template_args(view, l, r, 0) != TypeMatch::Different)
    });
    if partial_overlap || explicit_overlap {
        heads.and(TypeMatch::Unknown).into_redeclaration()
    } else {
        heads.into_redeclaration()
    }
}

fn variable_merge(
    view: &View<'_, '_>,
    left: DeclId,
    right: DeclId,
    same_linkage: bool,
) -> NsMergeConflictKind {
    use TypeMatch::{Same, Unknown};
    let ast = view.ast;
    let var = |d| ast.decls.var(d).expect("namespace variable");
    let first_left = ast.first(left);
    let first_right = ast.first(right);
    let (early, late) = (first_left.min(first_right), first_left.max(first_right));
    if var(early).spec.tls() != var(late).spec.tls() {
        return NsMergeConflictKind::Conflict;
    }
    let types = match (ast.decls.get(left).ty(), ast.decls.get(right).ty()) {
        (Some(l), Some(r)) => compare_variable_types(view, l, r),
        _ => Unknown,
    };
    let linkage = if same_linkage { Same } else { compare_variable_linkage(ast, early, late) };
    let mut decls = ast.redecls_of(left).chain(ast.redecls_of(right)).collect::<Vec<_>>();
    decls.sort_unstable();
    let mut definitions = decls.iter().copied().filter(|&d| ast.is_var_definition(d));
    let definition = definitions.next();
    if definitions.next().is_some() {
        return NsMergeConflictKind::Conflict;
    }
    let inline = decls.iter().copied().find(|&d| var(d).spec.is_inline());
    let late_inline =
        !ast.lang_c && inline.zip(definition).is_some_and(|(inline, def)| def < inline);
    if late_inline {
        return NsMergeConflictKind::Conflict;
    }
    types
        .and(linkage)
        .and(variable_alignment(ast, &decls, definition))
        .and(variable_constinit(ast, &decls, definition))
        .into_redeclaration()
}

fn compare_variable_linkage(ast: &Ast, early: DeclId, late: DeclId) -> TypeMatch {
    use TypeMatch::{Different, Same, Unknown};
    let storage = |d| ast.decls.var(d).expect("namespace variable").spec.storage();
    if ast.module_attachment(early) != ast.module_attachment(late)
        || ast.is_extern_c(early) != ast.is_extern_c(late)
    {
        return Unknown;
    }
    if storage(late) == VarStorage::Static {
        return Different;
    }
    if storage(early) == VarStorage::Static && storage(late) == VarStorage::Extern {
        return Same;
    }
    // A non-volatile const variable inherits the linkage of an earlier
    // external declaration ([basic.link]/3.2).
    if ast.formal_linkage(early) == Linkage::External
        && ast.formal_linkage(late) == Linkage::Internal
        && !ast.in_anonymous_namespace(late)
        && !ast.has_internal_linkage_attr(late)
        && ast
            .decls
            .get(late)
            .ty()
            .is_some_and(|ty| ast.const_non_volatile(ast.types.canonical(ty)))
    {
        return Same;
    }
    Unknown
}

fn compare_variable_types(view: &View<'_, '_>, left: QualType, right: QualType) -> TypeMatch {
    let types = &view.ast.types;
    match (types.canonical_view(left), types.canonical_view(right)) {
        (TypeView::IncompleteArray(elem), TypeView::ConstantArray(array))
        | (TypeView::ConstantArray(array), TypeView::IncompleteArray(elem)) => {
            compare_types(view, elem, array.elem, 0)
        }
        _ => compare_types(view, left, right, 0),
    }
}

/// Checks declaration-order requirements on keyword alignments. Exact
/// numeric requests can be compared using the finished AST; dependent or
/// unevaluated requests remain unverified.
fn variable_alignment(ast: &Ast, decls: &[DeclId], definition: Option<DeclId>) -> TypeMatch {
    use TypeMatch::{Different, Same, Unknown};
    let own_aligned = |d| {
        ast.lists
            .iter::<AttrId>(ast.attrs.of_decl(d))
            .map(|a| ast.attrs.get(a))
            .filter(|a| a.kind == AttrKind::ALIGNED)
    };
    let keyword = |d| own_aligned(d).any(|a| a.syntax == AttrSyntax::Keyword);
    if !decls.iter().copied().any(keyword) {
        return Same;
    }
    if let Some(def) = definition.filter(|&def| !keyword(def)) {
        if own_aligned(def).next().is_none() || decls.iter().copied().any(|d| d < def && keyword(d))
        {
            return Different;
        }
        return Unknown;
    }
    let mut alignment = None;
    let mut verdict = Same;
    for d in decls.iter().copied().filter(|&d| keyword(d)) {
        let max = own_aligned(d)
            .map(|a| ExprId::from_raw(a.a).and_then(|e| alignment_literal(ast, e)))
            .try_fold(0, |max, n| Some(max.max(n?)));
        if let Some(prior) = alignment {
            verdict = verdict.and(match (prior, max) {
                (Some(l), Some(r)) if l == r => Same,
                (Some(l), Some(r)) if l != 0 && r != 0 => Different,
                _ => Unknown,
            });
        }
        alignment = Some(max);
    }
    verdict
}

fn alignment_literal(ast: &Ast, mut e: ExprId) -> Option<u64> {
    for _ in 0..64 {
        match ast.exprs.get(e).kind() {
            ExprKind::IntegerLiteral => return ast.exprs.int_value(e),
            ExprKind::ConstantExpr => {
                if let Some(value) = ast.exprs.constant_value(e) {
                    let ConstValue::Scalar(Scalar::Int { bits, .. }) = ast.consts.get(value) else {
                        return None;
                    };
                    return bits.to_u128().and_then(|n| u64::try_from(n).ok());
                }
            }
            ExprKind::ParenExpr | ExprKind::ImplicitCastExpr => {}
            _ => return None,
        }
        e = ast.exprs.first_child(e, &ast.lists)?;
    }
    None
}

fn variable_constinit(ast: &Ast, decls: &[DeclId], definition: Option<DeclId>) -> TypeMatch {
    use TypeMatch::{Different, Same, Unknown};
    let requires_constinit = |d| {
        ast.decls.var(d).is_some_and(|v| v.spec.is_constinit())
            || ast
                .lists
                .iter::<AttrId>(ast.attrs.of_decl(d))
                .any(|a| ast.attrs.get(a).kind == AttrKind::REQUIRE_CONSTANT_INIT)
    };
    let Some(first) = decls.iter().copied().find(|&d| requires_constinit(d)) else { return Same };
    let Some(def) = definition else { return Same };
    if def < first {
        return Different;
    }
    // The original declaration chain already required constant initialization.
    if ast.redecls_of(def).any(|d| d <= def && requires_constinit(d)) {
        return Same;
    }
    match ast.static_init_fact(def).map(|fact| fact.init) {
        Some(StaticInit::Constant) => Same,
        Some(StaticInit::EarlyStatic | StaticInit::Dynamic) => Different,
        _ => match ast.decls.var(def).and_then(|v| v.init) {
            None => Same,
            Some(e) if simple_constant_initializer(ast, e) => Same,
            Some(_) => Unknown,
        },
    }
}

fn simple_constant_initializer(ast: &Ast, mut e: ExprId) -> bool {
    for _ in 0..64 {
        match ast.exprs.get(e).kind() {
            ExprKind::IntegerLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr => return true,
            ExprKind::ConstantExpr if ast.exprs.constant_value(e).is_some() => return true,
            ExprKind::ConstantExpr | ExprKind::ParenExpr => {}
            _ => return false,
        }
        let Some(inner) = ast.exprs.first_child(e, &ast.lists) else { return false };
        e = inner;
    }
    false
}

fn function_merge(
    view: &View<'_, '_>,
    left: DeclId,
    right: DeclId,
    templates: bool,
    direct: bool,
    same_linkage: bool,
) -> Option<NsMergeConflictKind> {
    use NsMergeConflictKind::{CompatibleRedeclaration, Conflict, Unverified};
    let ast = view.ast;
    let (l, r) = if templates {
        let template = |d| {
            let info = ast.template_info(d)?;
            Some((info.pattern?, info.params))
        };
        let (Some((l, lh)), Some((r, rh))) = (template(left), template(right)) else {
            return Some(Unverified);
        };
        match compare_template_heads(view, lh, rh, 0) {
            TypeMatch::Different => return None,
            TypeMatch::Unknown => return Some(Unverified),
            TypeMatch::Same => {}
        }
        (l, r)
    } else {
        (left, right)
    };
    let requires = |d| ast.templates.trailing_requires.get(d).copied();
    if !equivalent_expressions(ast, requires(l), requires(r)) {
        return None;
    }
    let proto = |d| ast.decls.get(d).ty().and_then(|ty| ast.types.proto(ty));
    let (Some(lp), Some(rp)) = (proto(l), proto(r)) else { return Some(Unverified) };
    let params = compare_parameters(view, lp, rp, 0);
    if params == TypeMatch::Different && !(ast.is_extern_c(l) && ast.is_extern_c(r)) {
        return None;
    }
    if ast
        .redecls_of(l)
        .chain(ast.redecls_of(r))
        .any(|d| ast.decls.function(d).is_some_and(|f| f.spec.return_deduced()))
    {
        // Only sema retains the original placeholder return type.
        return Some(Unverified);
    }
    let ret = compare_types(view, lp.ret(), rp.ret(), 0);
    if templates && ret == TypeMatch::Different {
        return None;
    }
    if params == TypeMatch::Unknown || ret == TypeMatch::Unknown {
        return Some(Unverified);
    }
    if params == TypeMatch::Different
        || ret == TypeMatch::Different
        || !direct
        || !same_linkage
        || lp.info() != rp.info()
        || ast.types.exc_spec(lp) != ast.types.exc_spec(rp)
        || function_redecl_conflicts(ast, l, r)
    {
        return Some(Conflict);
    }
    if templates && template_defaults_overlap(ast, left, right) {
        return Some(Conflict);
    }
    Some(CompatibleRedeclaration)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TypeMatch {
    Same,
    Different,
    Unknown,
}

impl TypeMatch {
    fn into_redeclaration(self) -> NsMergeConflictKind {
        match self {
            Self::Same => NsMergeConflictKind::CompatibleRedeclaration,
            Self::Different => NsMergeConflictKind::Conflict,
            Self::Unknown => NsMergeConflictKind::Unverified,
        }
    }

    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Different, _) | (_, Self::Different) => Self::Different,
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::Same, Self::Same) => Self::Same,
        }
    }
}

fn compare_parameters(view: &View<'_, '_>, a: &FuncProto, b: &FuncProto, depth: u32) -> TypeMatch {
    let ast = view.ast;
    let (ap, bp) = (ast.types.params(a), ast.types.params(b));
    if a.variadic() != b.variadic() || ap.len() != bp.len() {
        return TypeMatch::Different;
    }
    ap.iter()
        .zip(bp)
        .fold(TypeMatch::Same, |rel, (&a, &b)| rel.and(compare_types(view, a, b, depth)))
}

/// Like canonical type equality, with the identities of tags that now
/// declare one entity in a merged namespace.
fn compare_types(view: &View<'_, '_>, a: QualType, b: QualType, depth: u32) -> TypeMatch {
    use TypeMatch::{Different, Same, Unknown};
    let ast = view.ast;
    let types = &ast.types;
    let (a, b) = (types.canonical(a), types.canonical(b));
    if a == b {
        return Same;
    }
    if depth >= 64 {
        return Unknown;
    }
    if a.quals() != b.quals() || types.kind(a.ty()) != types.kind(b.ty()) {
        return Different;
    }
    let recurse = |a, b| compare_types(view, a, b, depth + 1);
    match (types.view(a.ty()), types.view(b.ty())) {
        (TypeView::Record(l), TypeView::Record(r)) | (TypeView::Enum(l), TypeView::Enum(r)) => {
            if let (Some((_, l)), Some((_, r))) = (ast.spec_info(l), ast.spec_info(r)) {
                return compare_template_decls(view, l.template, r.template)
                    .and(compare_template_args(view, l.args, r.args, depth + 1));
            }
            let (ld, rd) = (ast.decls.get(l), ast.decls.get(r));
            let (lh, rh) = (view.member_home(l), view.member_home(r));
            if ld.name() != rd.name() || view.norm(NsRef::Real(lh)) != view.norm(NsRef::Real(rh)) {
                return Different;
            }
            if lh != rh
                && ld.kind() == DeclKind::CXXRecord
                && rd.kind() == DeclKind::CXXRecord
                && !ld.name().is_empty()
                && ld.ctx().is_some_and(|d| ast.decls.get(d).kind() == DeclKind::Namespace)
                && rd.ctx().is_some_and(|d| ast.decls.get(d).kind() == DeclKind::Namespace)
                && view.plain_tag(l)
                && view.plain_tag(r)
                && ast.decls.record(l).is_some_and(|l| {
                    ast.decls
                        .record(r)
                        .is_some_and(|r| (l.tag == TagKind::Union) == (r.tag == TagKind::Union))
                })
                && ast.module_attachment(l) == ast.module_attachment(r)
            {
                Same
            } else {
                // Nested tags and specializations may depend on a merged
                // declaration, even when their canonical IDs differ.
                Unknown
            }
        }
        (TypeView::Pointer(a), TypeView::Pointer(b))
        | (TypeView::LValueRef(a), TypeView::LValueRef(b))
        | (TypeView::RValueRef(a), TypeView::RValueRef(b))
        | (TypeView::Complex(a), TypeView::Complex(b))
        | (TypeView::Atomic(a), TypeView::Atomic(b))
        | (TypeView::IncompleteArray(a), TypeView::IncompleteArray(b)) => recurse(a, b),
        (TypeView::ConstantArray(a), TypeView::ConstantArray(b)) => {
            if a.size == b.size {
                recurse(a.elem, b.elem)
            } else {
                Different
            }
        }
        (
            TypeView::MemberPointer { pointee: l, class: lc },
            TypeView::MemberPointer { pointee: r, class: rc },
        ) => recurse(l, r).and(recurse(QualType::new(lc, 0), QualType::new(rc, 0))),
        (
            TypeView::TemplateSpecialization { name: l, args: la, .. },
            TypeView::TemplateSpecialization { name: r, args: ra, .. },
        ) => compare_template_names(view, l, r).and(compare_template_args(view, la, ra, depth + 1)),
        (
            TypeView::DependentTemplateSpecialization { nns: l, name: ln, args: la, .. },
            TypeView::DependentTemplateSpecialization { nns: r, name: rn, args: ra, .. },
        ) => {
            if ln != rn {
                Different
            } else if types.canonical_nns(l) == types.canonical_nns(r) {
                compare_template_args(view, la, ra, depth + 1)
            } else {
                Unknown
            }
        }
        (TypeView::Function(a), TypeView::Function(b)) => {
            if a.info() != b.info() || types.exc_spec(&a) != types.exc_spec(&b) {
                Different
            } else {
                recurse(a.ret(), b.ret()).and(compare_parameters(view, &a, &b, depth + 1))
            }
        }
        (TypeView::Builtin(_), TypeView::Builtin(_))
        | (TypeView::BitInt { .. }, TypeView::BitInt { .. })
        | (TypeView::DependentDecltype(_), TypeView::DependentDecltype(_))
        | (TypeView::CanonTemplateTypeParm { .. }, TypeView::CanonTemplateTypeParm { .. }) => {
            Different
        }
        _ => Unknown,
    }
}

fn compare_template_decls(view: &View<'_, '_>, left: DeclId, right: DeclId) -> TypeMatch {
    let ast = view.ast;
    if ast.first(left) == ast.first(right) {
        return TypeMatch::Same;
    }
    let home = |d| view.norm(NsRef::Real(view.member_home(d)));
    if ast.decls.get(left).name() != ast.decls.get(right).name() || home(left) != home(right) {
        TypeMatch::Different
    } else {
        // These template names may become one entity in the merged scope.
        TypeMatch::Unknown
    }
}

fn compare_template_names(
    view: &View<'_, '_>,
    left: TemplateNameId,
    right: TemplateNameId,
) -> TypeMatch {
    let types = &view.ast.types;
    let left = types.canonical_template_name(left);
    let right = types.canonical_template_name(right);
    if left == right {
        return TypeMatch::Same;
    }
    match (types.template_name_view(left), types.template_name_view(right)) {
        (TemplateName::Template(l), TemplateName::Template(r)) => {
            compare_template_decls(view, l, r)
        }
        (
            TemplateName::DependentIdentifier { name: l, .. },
            TemplateName::DependentIdentifier { name: r, .. },
        ) if l != r => TypeMatch::Different,
        (
            TemplateName::CanonTemplateTemplateParm { .. },
            TemplateName::CanonTemplateTemplateParm { .. },
        ) => TypeMatch::Different,
        _ => TypeMatch::Unknown,
    }
}

fn compare_template_args(
    view: &View<'_, '_>,
    left: ArgListId,
    right: ArgListId,
    depth: u32,
) -> TypeMatch {
    use TypeMatch::{Different, Same, Unknown};
    if depth >= 64 {
        return Unknown;
    }
    let ast = view.ast;
    let (left, right) = (ast.types.args(left), ast.types.args(right));
    if left.len() != right.len() {
        return Different;
    }
    let compare_arg = |&l, &r| {
        let l = ast.types.canonical_arg(l);
        let r = ast.types.canonical_arg(r);
        if l == r {
            return Same;
        }
        match (l.view(), r.view()) {
            (ArgView::Type(l), ArgView::Type(r)) => compare_types(view, l, r, depth + 1),
            (ArgView::Template(l), ArgView::Template(r)) => compare_template_names(view, l, r),
            (ArgView::Pack(l), ArgView::Pack(r)) => compare_template_args(view, l, r, depth + 1),
            (ArgView::Profile(_), ArgView::Profile(_)) => Different,
            (ArgView::Value { ty: lt, value: l }, ArgView::Value { ty: rt, value: r }) => {
                compare_types(view, lt, rt, depth + 1)
                    .and(compare_template_values(ast.consts.get(l), ast.consts.get(r)))
            }
            _ => Unknown,
        }
    };
    left.iter().zip(right).fold(Same, |rel, (l, r)| rel.and(compare_arg(l, r)))
}

fn compare_template_values(left: ConstValue<'_>, right: ConstValue<'_>) -> TypeMatch {
    use ConstValue::Scalar as Value;
    let equal = match (left, right) {
        (
            Value(Scalar::Int { signed: ls, bits: lb, .. }),
            Value(Scalar::Int { signed: rs, bits: rb, .. }),
        ) => ls == rs && lb == rb,
        (Value(Scalar::Bool { value: l, .. }), Value(Scalar::Bool { value: r, .. })) => l == r,
        (
            Value(Scalar::Float { kind: lk, bits: lb, .. }),
            Value(Scalar::Float { kind: rk, bits: rb, .. }),
        ) => lk == rk && lb == rb,
        (Value(Scalar::Null { kind: l, .. }), Value(Scalar::Null { kind: r, .. })) => l == r,
        // Pointers and aggregates can contain references to declarations
        // that will denote one entity after the merge.
        _ => return TypeMatch::Unknown,
    };
    if equal { TypeMatch::Same } else { TypeMatch::Different }
}

fn equivalent_expressions(ast: &Ast, a: Option<ExprId>, b: Option<ExprId>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => ast.exprs_equivalent(a, b),
        _ => a == b,
    }
}

/// Template-head equivalence in [temp.over.link]. Defaults and parameter
/// names do not participate.
fn compare_template_heads(
    view: &View<'_, '_>,
    left: TemplateParamListId,
    right: TemplateParamListId,
    depth: u32,
) -> TypeMatch {
    use TypeMatch::{Different, Same, Unknown};
    if left == right {
        return Same;
    }
    if depth >= 64 {
        return Unknown;
    }
    let ast = view.ast;
    let (left, right) = (ast.templates.param_list(left), ast.templates.param_list(right));
    let left_params = ast.lists.iter::<DeclId>(left.params);
    let right_params = ast.lists.iter::<DeclId>(right.params);
    if left_params.len() != right_params.len()
        || !equivalent_expressions(ast, left.requires, right.requires)
    {
        return Different;
    }
    let compare_param = |l, r| {
        let (ld, rd) = (ast.decls.get(l), ast.decls.get(r));
        if ld.kind() != rd.kind() {
            return Different;
        }
        let (Some(l), Some(r)) = (ast.template_parm(l), ast.template_parm(r)) else {
            return Unknown;
        };
        if l.ttp_kind != r.ttp_kind
            || l.pack != r.pack
            || !equivalent_expressions(ast, l.constraint, r.constraint)
        {
            return Different;
        }
        if ld.kind() == DeclKind::NonTypeTemplateParm {
            let (Some(l), Some(r)) = (ld.ty(), rd.ty()) else { return Unknown };
            let adjust = |p| {
                let p = ast.types.canonical(p);
                if ast.types.is_reference(p) { p } else { p.without_quals() }
            };
            return compare_types(view, adjust(l), adjust(r), depth);
        }
        match (l.params, r.params) {
            (Some(a), Some(b)) => compare_template_heads(view, a, b, depth + 1),
            (None, None) => Same,
            _ => Unknown,
        }
    };
    left_params.zip(right_params).fold(Same, |rel, (l, r)| rel.and(compare_param(l, r)))
}

fn template_defaults_overlap(ast: &Ast, left: DeclId, right: DeclId) -> bool {
    let defaults = |tmpl| {
        ast.redecls_of(tmpl).filter_map(|d| ast.template_info(d)).flat_map(|info| {
            ast.lists
                .iter::<DeclId>(ast.templates.param_list(info.params).params)
                .enumerate()
                .filter(|&(_, p)| ast.templates.defaults.contains(p))
                .map(|(i, _)| i)
        })
    };
    let left: HashSet<_> = defaults(left).collect();
    defaults(right).any(|i| left.contains(&i))
}

fn function_redecl_conflicts(ast: &Ast, left: DeclId, right: DeclId) -> bool {
    let (l, r) = (ast.first(left), ast.first(right));
    let first = l.min(r);
    let f = |d| ast.decls.function(d).expect("namespace function");
    let constexpr_mismatch = f(l).spec.constexpr_kind() != f(r).spec.constexpr_kind();
    let cxx_noreturn = |d| {
        ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)).any(|a| {
            let a = ast.attrs.get(a);
            a.kind == AttrKind::NORETURN && a.syntax == AttrSyntax::Cxx11 && !a.is_gnu_spelling()
        })
    };
    let redecls = || ast.redecls_of(l).chain(ast.redecls_of(r));
    let late_noreturn = !ast.lang_c && !cxx_noreturn(first) && redecls().any(cxx_noreturn);
    let late_delete = [l, r].into_iter().any(|d| d != first && f(d).spec.is_deleted());
    let definition = |d| ast.decls.get(d).misc().is_definition();
    let double_definition = ast.redecls_of(l).any(definition) && ast.redecls_of(r).any(definition);
    let first_inline =
        redecls().filter(|&d| f(d).spec.is_inline() || f(d).spec.implicit_inline()).min();
    let late_inline =
        !ast.lang_c && first_inline.is_some_and(|i| redecls().any(|d| d < i && definition(d)));
    let default_positions = |d| {
        ast.redecls_of(d).filter(|&d| !ast.is_block_scope_extern(d)).flat_map(|d| {
            ast.lists
                .iter::<DeclId>(f(d).params)
                .enumerate()
                .filter(|&(_, p)| {
                    ast.decls.param(p).is_some_and(|p| {
                        p.default_arg.is_some() || p.flags & ParamData::DEFAULT_ARG_PENDING != 0
                    })
                })
                .map(|(i, _)| i)
        })
    };
    let left_defaults: HashSet<_> = default_positions(l).collect();
    let repeated_defaults = default_positions(r).any(|i| left_defaults.contains(&i));
    constexpr_mismatch
        || late_noreturn
        || late_delete
        || double_definition
        || late_inline
        || repeated_defaults
}
