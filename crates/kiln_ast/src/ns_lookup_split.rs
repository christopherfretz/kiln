//! Exact-site lookup data for the lexical halves of an in-place namespace split.

use super::super::Written;
use super::{ExactCandidates, ExactSite, LookupLimit, NamespaceLookupAt};
use crate::decl::{DeclFlags, DeclKind, NamespaceData};
use crate::decl_order::tu_cmp;
use crate::exact_map::is_before_in_tu;
use crate::lookup::{LookupFlags, LookupKind};
use crate::names::DeclName;
use crate::ns_lookup::{NsRef, NsViewError, semantic_namespace};
use crate::{Ast, DeclId};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// One namespace-scope using-directive inserted in an opening split.
#[derive(Clone, Copy, Debug)]
pub struct SplitUsingDirective<'a> {
    /// Insertion before the original token at this location.
    pub at: Loc,
    /// Lexical namespace opening or translation unit at the insertion point.
    pub opening: DeclId,
    /// Components of the written nomination, in source order.
    pub written: &'a [Symbol],
    /// The written nomination starts with `::`.
    pub rooted: bool,
    /// Namespace intended by the nomination, as a path from global scope.
    pub target: &'a [Symbol],
}

struct DestinationNamespace {
    original: DeclId,
    parent: NsRef,
    name: Option<Symbol>,
}

#[derive(Clone, Copy)]
struct Directive {
    at: Loc,
    target: NsRef,
}

pub(super) struct OpeningSplit {
    /// Only the namespace-definition IDs that actually move, including nested openings.
    openings: HashMap<DeclId, NsRef>,
    destinations: Vec<DestinationNamespace>,
    by_original: HashMap<DeclId, NsRef>,
    inline: HashMap<NsRef, bool>,
    directives: HashMap<NsRef, Vec<Directive>>,
    written_targets: RefCell<HashMap<DeclId, Result<NsRef, NsViewError>>>,
}

impl OpeningSplit {
    pub(super) fn new(
        ast: &Ast,
        selected: &HashSet<DeclId>,
        new_root: Symbol,
    ) -> Result<Self, NsViewError> {
        let mut split = Self {
            openings: HashMap::new(),
            destinations: Vec::new(),
            by_original: HashMap::new(),
            inline: HashMap::new(),
            directives: HashMap::new(),
            written_targets: RefCell::new(HashMap::new()),
        };
        for opening in ast.namespace_defs() {
            let root = selected.contains(&opening.decl);
            let lexical = lexical_namespace(ast, opening.parent);
            let parent = if root {
                if opening.parent != ast.tu {
                    return Err(NsViewError::Unanswerable(opening.decl));
                }
                NsRef::Real(ast.tu)
            } else if let Some(&parent) = split.openings.get(&lexical) {
                parent
            } else {
                continue;
            };
            let original = ast.primary_context(opening.decl);
            if root && split.destinations.first().is_some_and(|d| d.original != original)
                || !root && semantic_namespace(ast, opening.decl) != split.original(parent)
            {
                return Err(NsViewError::Unanswerable(opening.decl));
            }
            let namespace = *split.by_original.entry(original).or_insert_with(|| {
                let id = NsRef::New(split.destinations.len() as u32);
                let name = if root {
                    Some(new_root)
                } else {
                    ast.decls.get(opening.decl).name().as_ident()
                };
                split.destinations.push(DestinationNamespace { original, parent, name });
                id
            });
            if split.parent(ast, namespace) != Some(parent) {
                return Err(NsViewError::Unanswerable(opening.decl));
            }
            split.openings.insert(opening.decl, namespace);
        }
        if selected.is_empty() || !selected.iter().all(|d| split.openings.contains_key(d)) {
            return Err(NsViewError::Unanswerable(ast.tu));
        }
        let original_root = split.destinations[0].original;
        let mut affected = HashSet::new();
        for opening in ast.namespace_defs() {
            let original = ast.primary_context(opening.decl);
            let lexical = lexical_namespace(ast, opening.parent);
            if original != original_root && !affected.contains(&lexical) {
                continue;
            }
            affected.insert(opening.decl);
            if ast.primary_context(lexical) != semantic_namespace(ast, opening.decl) {
                // An omitted inline parent can disappear or stop being
                // inline after the split, so this is not the same reopening.
                return Err(NsViewError::Unanswerable(opening.decl));
            }
            if !ast.decls.namespace(original).is_some_and(NamespaceData::is_inline) {
                continue;
            }
            let namespace = split.opening(ast, opening.decl);
            let written_inline = opening.inline_kw.is_some();
            let declared_inline = *split.inline.entry(namespace).or_insert(written_inline);
            if written_inline && !declared_inline {
                return Err(NsViewError::Unanswerable(opening.decl));
            }
        }
        Ok(split)
    }

    pub(super) fn name(&self, index: u32) -> Option<Symbol> {
        self.destinations.get(index as usize)?.name
    }

    pub(super) fn original(&self, ns: NsRef) -> DeclId {
        match ns {
            NsRef::Real(d) => d,
            NsRef::New(i) => self.destinations[i as usize].original,
        }
    }

    pub(super) fn parent(&self, ast: &Ast, ns: NsRef) -> Option<NsRef> {
        match ns {
            NsRef::Real(d) => (d != ast.tu).then(|| NsRef::Real(semantic_namespace(ast, d))),
            NsRef::New(i) => self.destinations.get(i as usize).map(|dest| dest.parent),
        }
    }

    fn opening(&self, ast: &Ast, opening: DeclId) -> NsRef {
        self.openings
            .get(&opening)
            .copied()
            .unwrap_or_else(|| NsRef::Real(ast.primary_context(opening)))
    }

    pub(super) fn decl_scope(&self, ast: &Ast, d: DeclId) -> NsRef {
        self.opening(ast, lexical_namespace(ast, ast.decls.lexical_ctx(d).unwrap_or(ast.tu)))
    }

    pub(super) fn site_scope(&self, ast: &Ast, sm: &SourceManager, d: DeclId, at: Loc) -> NsRef {
        if let Some(opening) = ast.namespace_def(d) {
            // A qualifier can also supply its semantic namespace's first
            // declaration. In that case its source interval need not contain the site.
            if opening.rbrace.is_some_and(|end| {
                is_before_in_tu(sm, opening.lbrace, at) && is_before_in_tu(sm, at, end)
            }) {
                return self.opening(ast, d);
            }
        }
        let semantic = ast.enclosing_namespace_by_ctx(d);
        let lexical = self.decl_scope(ast, d);
        if self.original(lexical) == semantic { lexical } else { NsRef::Real(semantic) }
    }

    pub(super) fn inline_set(&self, ast: &Ast, ns: NsRef) -> Vec<NsRef> {
        let mut result = Vec::new();
        let mut work = vec![ns];
        while let Some(parent) = work.pop() {
            for &child in ast.lookup.inline_children(self.original(parent)) {
                let child = ast.primary_context(child);
                let candidate = match parent {
                    NsRef::Real(_) => NsRef::Real(child),
                    NsRef::New(_) => {
                        let Some(&child) = self.by_original.get(&child) else { continue };
                        child
                    }
                };
                if self.inline.get(&candidate) != Some(&false)
                    && self.parent(ast, candidate) == Some(parent)
                {
                    result.push(candidate);
                    work.push(candidate);
                }
            }
        }
        result
    }

    pub(super) fn own(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        ns: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
        inline: bool,
    ) -> ExactCandidates {
        let ast = lookup.view.ast;
        let mut entries = ExactCandidates::default();
        let holders = if inline { self.inline_set(ast, ns) } else { Vec::new() };
        for holder in std::iter::once(ns).chain(holders) {
            self.direct(lookup, holder, name, kind, limit, &mut entries);
        }
        if ns == NsRef::Real(ast.tu) {
            let new = &self.destinations[0];
            if new.name.is_some_and(|symbol| DeclName::ident(symbol) == name)
                && self.opening_before(lookup, new.original, NsRef::New(0), limit).is_some()
            {
                entries.new.push(NsRef::New(0));
            }
        }
        entries
    }

    pub(super) fn membership(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        owner: NsRef,
        (name, kind): (DeclName, LookupKind),
        limit: LookupLimit,
        inline: bool,
        owns_entry: impl Fn(DeclId) -> bool,
    ) -> (bool, bool) {
        let direct =
            self.own(lookup, owner, name, kind, limit, false).raw.into_iter().any(&owns_entry);
        let owns = direct
            || inline
                && self.own(lookup, owner, name, kind, limit, true).raw.into_iter().any(owns_entry);
        (owns, direct)
    }

    fn opening_before(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        primary: DeclId,
        ns: NsRef,
        limit: LookupLimit,
    ) -> Option<DeclId> {
        let ast = lookup.view.ast;
        ast.redecls_of(primary).find(|&opening| {
            self.opening(ast, opening) == ns
                && ast.module_visible_redecl(opening, &lookup.module_visibility) == Some(opening)
                && lookup.view.before_limit(opening, limit)
        })
    }

    fn direct(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        holder: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
        entries: &mut ExactCandidates,
    ) {
        let view = &lookup.view;
        let ast = view.ast;
        let original = self.original(holder);
        if let Some(shadows) = lookup.source_index().shadows.get(&(original, name)) {
            for &shadow in shadows {
                let written = ast.shadow_using(shadow).unwrap_or(shadow);
                if self.decl_scope(ast, written) == holder
                    && ast.accept_lookup(ast.strip_shadow(shadow), kind, ast.lang_c)
                    && view.before_limit(shadow, limit)
                {
                    // The finished table can replace an earlier shadow.
                    // Its target set is unproved under the split either way.
                    view.refuse(NsViewError::Unanswerable(shadow));
                    return;
                }
            }
        }
        for (entry, flags) in ast.lookup_local(original, name).iter_with_flags() {
            if flags.contains(LookupFlags::VIA_INLINE)
                || flags.contains(LookupFlags::ADL_ONLY)
                || !ast.accept_lookup(ast.strip_shadow(entry), kind, ast.lang_c)
            {
                continue;
            }
            if ast.decls.get(entry).kind() == DeclKind::Namespace {
                let primary = ast.primary_context(entry);
                let child = match holder {
                    NsRef::Real(_) => NsRef::Real(primary),
                    NsRef::New(_) => {
                        let Some(&child) = self.by_original.get(&primary) else { continue };
                        child
                    }
                };
                if self.parent(ast, child) != Some(holder) {
                    continue;
                }
                if let Some(raw) = self.opening_before(lookup, primary, child, limit) {
                    if matches!(child, NsRef::New(_)) {
                        entries.new.push(child);
                    } else {
                        entries.raw.push(raw);
                    }
                }
                continue;
            }
            let mut visible = None;
            let mut other_side = false;
            for raw in ast.redecls_of(entry) {
                let decl = ast.decls.get(raw);
                if decl.has(DeclFlags::INVALID) || !view.ordinary_in(raw, original) {
                    continue;
                }
                let written = ast.shadow_using(raw).unwrap_or(raw);
                let scope = self.decl_scope(ast, written);
                // Declaration-id edits are checked against their earlier
                // owning declarations. A qualified definition does not
                // create a declaration in its lexical namespace.
                if self.original(scope) != original {
                    continue;
                }
                if scope != holder {
                    other_side = true;
                    continue;
                }
                if visible.is_none()
                    && ast.module_visible_redecl(raw, &lookup.module_visibility) == Some(raw)
                    && view.before_limit(raw, limit)
                {
                    visible = Some(raw);
                }
            }
            if let Some(raw) = visible {
                if other_side {
                    view.refuse(NsViewError::SplitRedeclaration(raw));
                } else if ast.shadow_using(raw).is_some() {
                    // Use its own source point and identity, but a using
                    // shadow's target set may change when its owner splits.
                    view.refuse(NsViewError::Unanswerable(raw));
                } else {
                    entries.raw.push(raw);
                }
            }
        }
    }

    pub(super) fn edges(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        ns: NsRef,
        limit: LookupLimit,
        out: &mut Vec<NsRef>,
    ) {
        let view = &lookup.view;
        let ast = view.ast;
        let LookupLimit::Site(site) = limit else { return };
        let Some(exact) = &view.exact else { return };
        for holder in std::iter::once(ns).chain(self.inline_set(ast, ns)) {
            let mut written = Vec::new();
            view.directive_decls_of(self.original(holder), &mut written);
            for directive in written {
                if ast.decls.get(directive).has(DeclFlags::IMPLICIT) {
                    let Some(target) = ast.using_target(directive) else {
                        view.refuse(NsViewError::Unanswerable(directive));
                        continue;
                    };
                    let anon = view.ns_primary(target);
                    let child = match holder {
                        NsRef::Real(_) => NsRef::Real(anon),
                        NsRef::New(_) => {
                            let Some(&child) = self.by_original.get(&anon) else { continue };
                            child
                        }
                    };
                    if self.parent(ast, child) == Some(holder)
                        && self.opening_before(lookup, anon, child, limit).is_some()
                    {
                        out.push(child);
                    }
                    continue;
                }
                if self.decl_scope(ast, directive) != holder || !view.before_limit(directive, limit)
                {
                    continue;
                }
                match self.written_target(lookup, directive) {
                    Ok(target) => out.push(target),
                    Err(error) => view.refuse(error),
                }
            }
            if let Some(added) = self.directives.get(&holder) {
                out.extend(
                    added
                        .iter()
                        .take_while(|d| d.at == site.at || is_before_in_tu(exact.sm, d.at, site.at))
                        .map(|d| d.target),
                );
            }
        }
    }

    fn written_target(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        decl: DeclId,
    ) -> Result<NsRef, NsViewError> {
        if let Some(target) = self.written_targets.borrow().get(&decl).copied() {
            return target;
        }
        // Re-entering the same declaration is a proof failure, even if
        // malformed source locations suggest that it precedes itself.
        let refuse = NsViewError::Unanswerable(decl);
        self.written_targets.borrow_mut().insert(decl, Err(refuse));
        let target = self.resolve_written_target(lookup, decl);
        self.written_targets.borrow_mut().insert(decl, target);
        target
    }

    fn resolve_written_target(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        decl: DeclId,
    ) -> Result<NsRef, NsViewError> {
        let view = &lookup.view;
        let ast = view.ast;
        let refuse = NsViewError::Unanswerable(decl);
        let scope = self.decl_scope(ast, decl);
        let alias = ast.decls.get(decl).kind() == DeclKind::NamespaceAlias;
        let (written, original) = if alias {
            (view.alias_written(decl), view.ns_primary(decl))
        } else {
            let target = ast.using_target(decl).ok_or(refuse)?;
            (view.directive_written(decl), view.ns_primary(target))
        };
        let Written::Known { names, global, .. } = written else { return Err(refuse) };
        let path: Vec<_> = names
            .iter()
            .rev()
            .copied()
            .map(DeclName::as_ident)
            .collect::<Option<_>>()
            .ok_or(refuse)?;
        let at = ast.decl_extent(decl).ok_or(refuse)?.name.lo;
        let target = lookup.resolve_split_nomination(scope, at, &path, global)?.ok_or(refuse)?;
        (self.original(target) == original).then_some(target).ok_or(refuse)
    }

    pub(super) fn namespace(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        target: NsRef,
    ) -> Result<NsRef, NsViewError> {
        match target {
            NsRef::New(i) if (i as usize) < self.destinations.len() => Ok(target),
            NsRef::New(i) => Err(NsViewError::NoSuchNewNs(i)),
            NsRef::Real(d) => {
                lookup.view.check_decl(d)?;
                if lookup.view.ast.decls.get(d).kind() == DeclKind::NamespaceAlias {
                    self.written_target(lookup, d)
                } else {
                    lookup.view.check_ns(target)
                }
            }
        }
    }
}

fn lexical_namespace(ast: &Ast, mut d: DeclId) -> DeclId {
    while !matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
        let Some(parent) = ast.decls.lexical_ctx(d) else { return ast.tu };
        d = parent;
    }
    d
}

impl NamespaceLookupAt<'_, '_> {
    pub(super) fn add_split_directives(
        &mut self,
        sm: &SourceManager,
        directives: &[SplitUsingDirective<'_>],
    ) -> Result<(), NsViewError> {
        let mut ordered: Vec<_> = directives.iter().collect();
        ordered.sort_by(|a, b| tu_cmp(sm, a.at, b.at));
        for &directive in ordered {
            let invalid = || NsViewError::InvalidAddedDirective(directive.at);
            self.view.check_decl(directive.opening)?;
            if !matches!(
                self.view.ast.decls.get(directive.opening).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) || sm.offset_of(directive.at).is_none()
            {
                return Err(invalid());
            }
            let scope = self
                .split
                .as_ref()
                .expect("split lookup")
                .opening(self.view.ast, directive.opening);
            let check = |path, rooted| {
                self.resolve_split_nomination(scope, directive.at, path, rooted)
                    .map_err(|_| invalid())?
                    .ok_or_else(invalid)
            };
            let target = check(directive.target, true)?;
            if self.path(target).map_err(|_| invalid())?.as_deref() != Some(directive.target)
                || check(directive.written, directive.rooted)? != target
            {
                return Err(invalid());
            }
            self.split
                .as_mut()
                .expect("split lookup")
                .directives
                .entry(scope)
                .or_default()
                .push(Directive { at: directive.at, target });
        }
        Ok(())
    }

    fn resolve_split_nomination(
        &self,
        scope: NsRef,
        at: Loc,
        path: &[Symbol],
        rooted: bool,
    ) -> Result<Option<NsRef>, NsViewError> {
        let view = &self.view;
        let limit =
            LookupLimit::Site(ExactSite { at, written: at, moved: None, member_owner: None });
        let mut cur = rooted.then_some(NsRef::Real(view.ast.tu));
        for (i, &part) in path.iter().enumerate() {
            let name = DeclName::ident(part);
            let kind = if i + 1 == path.len() { LookupKind::Namespace } else { LookupKind::Nested };
            let found = match cur {
                Some(ns) => self.qualified(ns, name, kind, limit),
                None => self.unqualified(scope, name, kind, limit),
            };
            cur = self.qualifier_scope(view.finish(found)?)?;
            if cur.is_none() {
                break;
            }
        }
        Ok((!path.is_empty()).then_some(cur).flatten())
    }
}
