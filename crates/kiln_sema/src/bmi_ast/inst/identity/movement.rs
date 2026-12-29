//! Selective namespace placement for cross-parse declaration identities.

use std::fmt;

use kiln_ast::decl::{DeclFlags, DeclKind, Defaulted, FriendKind, PayloadClass};
use kiln_ast::linkage::LanguageLinkage;
use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::templates::{SpecKind, is_template_parm_kind};
use kiln_ast::{Ast, DeclId};
use kiln_source::SourceManager;
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::super::MAX_DEPTH;
use super::{
    IdentityTarget, NamespaceRename, decl_identity_target, encode, encode_overload_signature,
    identity_parent, namespace_path, valid_rename,
};

/// A block declaration can occupy an identity without introducing a
/// binding into its target namespace. Index those names for this check only.
type BlockExterns = FxHashMap<(DeclId, DeclName), Vec<DeclId>>;

/// What the two declarations of a
/// [`DeclIdentityMoveError::DestinationCollision`] are to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DestinationCollisionKind {
    /// They declare one name for different things, or one function twice.
    Clash,
    /// They say the same thing: two typedefs of one type or two aliases of
    /// one namespace. Both may stand in one namespace, but they have one
    /// key. Equal using-declarations that name the same entities are no
    /// collision.
    Redundant,
    /// Equal using-declarations that name different entities, because one
    /// was declared between the two ([namespace.udecl]).
    DifferentTargets,
}

/// Why an identity could not be matched under a selective namespace move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclIdentityMoveError {
    /// The rule does not specify two nonempty namespace paths.
    InvalidNamespacePath,
    /// This declaration cannot be selected in the source namespace.
    InvalidSelection(DeclId),
    /// The stay is not a member of a selected namespace.
    InvalidStay(DeclId),
    /// Stays cannot single out an unnamed namespace or an entity in one.
    StayInUnnamedNamespace(DeclId),
    /// A specialization must be listed in `retained_specializations`.
    StayIsSpecialization(DeclId),
    /// An entry in the retained specialization list is not a selectable specialization.
    InvalidRetainedSpecialization(DeclId),
    /// Conflicting placements, including a split block-extern redeclaration chain.
    ConflictingSelection(DeclId),
    /// A selected specialization's primary or originating partial specialization stays.
    SpecializationWithoutTemplate(DeclId),
    /// The destination path or name is ambiguous from this namespace.
    DestinationAmbiguous {
        /// Declaration whose placement needs this destination.
        incoming: DeclId,
        /// Namespace from which lookup is ambiguous.
        scope: DeclId,
        /// The first declaration found there that `incoming` is ambiguous
        /// with: a using-declaration when the name comes from one.
        existing: DeclId,
    },
    /// The destination already contains a competing entity.
    DestinationCollision {
        /// Declaration proposed for the destination.
        incoming: DeclId,
        /// Declaration already occupying the corresponding identity.
        existing: DeclId,
        /// Why the two introductions cannot be merged.
        kind: DestinationCollisionKind,
    },
    /// A selected namespace would merge into one that differs in `inline`.
    /// No reopening can declare the result ([namespace.def.general]).
    DestinationInlineMismatch {
        /// The moving namespace.
        incoming: DeclId,
        /// The namespace at its destination.
        existing: DeclId,
    },
    /// The identity, or a competing destination declaration, cannot be
    /// encoded. Also a moving unnamed namespace whose destination has one:
    /// they would be one namespace, and its members have no keys.
    Unkeyable(DeclId),
}

/// A partial namespace correspondence prepared against a pre-edit parse.
///
/// The inputs name declarations in this parse. Selecting a namespace moves
/// its entire subtree except for entities passed to [`Self::with_stays`].
/// A namespace that exists at the destination takes in the moving members,
/// each checked as if it were selected alone.
/// Unnamed and inline namespaces inherit the move without individual
/// selections. Selecting an entity moves all its redeclarations,
/// nested declarations and specializations. A structured binding or an
/// injected member of an anonymous union selects its whole declaration.
/// Guides and friends defined inside a template or produced by instantiation
/// have no placement of their own. Other defined friends follow their class
/// unless listed separately. A listed retained specialization
/// and its members keep their original placement. Independently named
/// entities in signatures and template arguments use their own placement.
pub struct DeclIdentityMove<'a> {
    ast: &'a Ast,
    pub(super) rename: NamespaceRename<'a>,
    moved: FxHashSet<DeclId>,
    retained: FxHashSet<DeclId>,
    block_stays: FxHashSet<DeclId>,
}

impl fmt::Debug for DeclIdentityMove<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeclIdentityMove")
            .field("rename", &self.rename)
            .field("moved", &self.moved)
            .field("retained", &self.retained)
            .finish_non_exhaustive()
    }
}

struct Selection<'a> {
    ast: &'a Ast,
    rename: NamespaceRename<'a>,
    moved: FxHashSet<DeclId>,
    retained: FxHashSet<DeclId>,
}

impl<'a> Selection<'a> {
    fn prepare(
        ast: &'a Ast,
        rename: NamespaceRename<'a>,
        moved: &[DeclId],
        retained_specializations: &[DeclId],
    ) -> Result<Self, DeclIdentityMoveError> {
        if !valid_rename(rename) {
            return Err(DeclIdentityMoveError::InvalidNamespacePath);
        }
        let mut sel =
            Self { ast, rename, moved: FxHashSet::default(), retained: FxHashSet::default() };
        for &d in moved {
            let id = sel.selection(d).ok_or(DeclIdentityMoveError::InvalidSelection(d))?;
            if !namespace_level(ast, id) {
                return Err(DeclIdentityMoveError::InvalidSelection(d));
            }
            if let Some(entry) = listed(ast, id)? {
                sel.moved.insert(entry);
            }
        }
        for &d in retained_specializations {
            let id = sel
                .selection(d)
                .filter(|&d| specialization_owner(ast, d).is_some())
                .ok_or(DeclIdentityMoveError::InvalidRetainedSpecialization(d))?;
            if sel.moved.contains(&id) {
                return Err(DeclIdentityMoveError::ConflictingSelection(d));
            }
            sel.retained.insert(id);
        }
        Ok(sel)
    }

    fn selection(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        if d.index() as usize > ast.decls.len() {
            return None;
        }
        let id = canonical_selection(ast, d);
        let ns = ast.enclosing_namespace_by_ctx(id);
        namespace_path(ast, ns)?.starts_with(self.rename.from).then_some(id)
    }

    fn add_stay(&mut self, d: DeclId) -> Result<(), DeclIdentityMoveError> {
        let ast = self.ast;
        if d.index() as usize > ast.decls.len() {
            return Err(DeclIdentityMoveError::InvalidStay(d));
        }
        let id = canonical_selection(ast, d);
        let entry = listed(ast, id)?;
        if entry.is_some_and(|e| self.moved.contains(&e)) {
            return Err(DeclIdentityMoveError::ConflictingSelection(d));
        }
        if ast.is_anonymous_namespace(id) || ast.in_anonymous_namespace(id) {
            return Err(DeclIdentityMoveError::StayInUnnamedNamespace(d));
        }
        if specialization_owner(ast, id).is_some() {
            return Err(DeclIdentityMoveError::StayIsSpecialization(d));
        }
        // Only a selected namespace permits exceptions. A selected class
        // or function cannot be split by listing one of its members.
        if !under_namespace(ast, id, &self.moved)? {
            return Err(DeclIdentityMoveError::InvalidStay(d));
        }
        self.retained.extend(entry);
        Ok(())
    }

    fn staying_specialization_owner(
        &self,
        id: DeclId,
    ) -> Result<Option<DeclId>, DeclIdentityMoveError> {
        let Some(owner) = specialization_owner(self.ast, id) else {
            return Ok(None);
        };
        let owner_moved = is_moved_in(self.ast, &self.moved, &self.retained, None, owner)
            .ok_or(DeclIdentityMoveError::Unkeyable(id))?;
        Ok((!owner_moved).then(|| canonical_selection(self.ast, owner)))
    }
}

impl<'a> DeclIdentityMove<'a> {
    /// The entry used when comparing names in move and stay lists.
    /// Parts of a declaration share one entry. A deduction guide or a
    /// friend bound to its class has no independent entry. This does
    /// not check whether the name lies in the source namespace.
    ///
    /// # Errors
    ///
    /// Rejects an invalid declaration or an excessively deep chain of parts.
    pub fn selection_entry(ast: &Ast, d: DeclId) -> Result<Option<DeclId>, DeclIdentityMoveError> {
        if d.index() as usize > ast.decls.len() {
            return Err(DeclIdentityMoveError::InvalidSelection(d));
        }
        listed(ast, canonical_selection(ast, d))
    }

    /// Validate the selection and check for competing destination identities
    /// before making keys. The destination namespace may already contain
    /// distinct overloads. Unmatched prefix components describe new namespaces.
    ///
    /// # Errors
    ///
    /// Returns a typed error for invalid inputs, an ambiguous destination,
    /// a competing identity, or insufficient identity evidence.
    pub fn new(
        ast: &'a Ast,
        sm: &'a SourceManager,
        rename: NamespaceRename<'a>,
        moved: &[DeclId],
        retained_specializations: &[DeclId],
    ) -> Result<Self, DeclIdentityMoveError> {
        Self::with_stays(ast, sm, rename, moved, &[], retained_specializations)
    }

    /// Move selected namespaces except for the listed entities. Any
    /// redeclaration of one entity suffices: its members and specializations
    /// stay with it. A stay of `f(char)` leaves other overloads moving.
    /// List individual specializations in `retained_specializations`.
    ///
    /// # Errors
    ///
    /// In addition to [`Self::new`]'s checks, each stay must be a namespace
    /// member beneath a selected namespace, outside unnamed namespaces,
    /// and cannot also be selected to move.
    pub fn with_stays(
        ast: &'a Ast,
        _sm: &'a SourceManager,
        rename: NamespaceRename<'a>,
        moved: &[DeclId],
        stays: &[DeclId],
        retained_specializations: &[DeclId],
    ) -> Result<Self, DeclIdentityMoveError> {
        let mut sel = Selection::prepare(ast, rename, moved, retained_specializations)?;
        for &d in stays {
            sel.add_stay(d)?;
        }
        for &d in moved {
            let Some(id) = Self::selection_entry(ast, d)? else { continue };
            if !stays.is_empty() && under_namespace(ast, id, &sel.retained)? {
                return Err(DeclIdentityMoveError::ConflictingSelection(d));
            }
            if sel.staying_specialization_owner(id)?.is_some() {
                return Err(DeclIdentityMoveError::SpecializationWithoutTemplate(id));
            }
        }
        let mut plan = Self {
            ast,
            rename,
            moved: sel.moved,
            retained: sel.retained,
            block_stays: FxHashSet::default(),
        };
        plan.place_block_externs()?;
        plan.validate_destinations()?;
        Ok(plan)
    }

    /// Report every selected specialization whose placement owner stays
    /// behind, paired with that staying owner as `(specialization, owner)`.
    ///
    /// Both IDs in each pair are canonical selections. A partial
    /// specialization pairs with its primary template; a specialization
    /// instantiated from a partial specialization pairs with that partial
    /// specialization; any other specialization pairs with its primary
    /// template. The query is input-order-independent: it deduplicates the
    /// selection and checks every selected specialization in ascending
    /// `DeclId` order.
    ///
    /// # Errors
    ///
    /// Path and selection validation (`InvalidNamespacePath`,
    /// `InvalidSelection`, `InvalidRetainedSpecialization`,
    /// `ConflictingSelection`) and each specialization's staying-owner
    /// decision match [`Self::new`] one-to-one. However, because every
    /// selected specialization is walked in `DeclId` order before returning,
    /// if any selected specialization's placement walk exhausts the depth
    /// budget this query returns `Err(DeclIdentityMoveError::Unkeyable(..))`
    /// (discarding any pairs found), even when [`Self::new`] would first
    /// report `SpecializationWithoutTemplate` for an earlier failing
    /// specialization in input order.
    pub fn specializations_without_template(
        ast: &Ast,
        rename: NamespaceRename<'_>,
        moved: &[DeclId],
        retained_specializations: &[DeclId],
    ) -> Result<Vec<(DeclId, DeclId)>, DeclIdentityMoveError> {
        let sel = Selection::prepare(ast, rename, moved, retained_specializations)?;
        let mut candidates: Vec<DeclId> = sel.moved.iter().copied().collect();
        candidates.sort_unstable();
        let mut missing = Vec::new();
        for id in candidates {
            if let Some(owner) = sel.staying_specialization_owner(id)? {
                missing.push((id, owner));
            }
        }
        Ok(missing)
    }

    /// Immediate placement owners of a declaration. Taking this closure
    /// accounts for whole-declaration moves, including hidden friends,
    /// partial specializations, primary templates and their namespaces.
    /// A missing parent prevents certification.
    pub fn owners_of(ast: &Ast, d: DeclId) -> Option<Vec<DeclId>> {
        let mut owners = vec![placement_parent(ast, d)?];
        // A specialization's selection parent may be a partial. The
        // primary and the semantic context also control its placement.
        owners.extend(ast.spec_info(d).map(|(_, s)| s.template));
        // The implicit friend primary has no body of its own. Both its
        // instantiated class and the written definition control placement.
        if let Some((_, written)) = instantiated_friend_definition(ast, d) {
            owners.push(written);
        }
        owners.extend(identity_parent(ast, d));
        owners.push(canonical_selection(ast, d));
        owners.extend(Self::block_extern_hosts(ast, d)?);
        Some(owners)
    }

    /// Selectable owners containing block declarations of this entity.
    /// Returns `None` for missing context or an exhausted owner walk.
    /// The enclosing function, lambda or method does not enter the ABI
    /// spelling. Its placement determines the target namespace for C++
    /// names ([basic.link]/6). C language linkage has no host edge.
    pub fn block_extern_hosts(ast: &Ast, d: DeclId) -> Option<Vec<DeclId>> {
        let mut hosts = Vec::new();
        // [dcl.link]: the target namespace does not enter a C name.
        // Still check that all declarations move together in place_block_externs:
        // a block declaration can inherit C linkage from a visible redeclaration.
        for r in ast.redecls_of(d).filter(|&r| ast.is_block_scope_extern(r)) {
            if ast.language_linkage(d) == LanguageLinkage::C {
                break;
            }
            hosts.extend(block_host(ast, r)?.hosts);
        }
        Some(hosts)
    }

    // A single projected key cannot describe a chain split by the edit.
    // Decide each written block declaration from its host before adding
    // inherited selections to the destination collision check.
    fn place_block_externs(&mut self) -> Result<(), DeclIdentityMoveError> {
        if self.moved.is_empty() || self.rename.from == self.rename.to {
            return Ok(());
        }
        let ast = self.ast;
        let mut placements = FxHashMap::default();
        for d in ast.decls.ids().filter(|&d| ast.is_block_scope_extern(d)) {
            let err = DeclIdentityMoveError::Unkeyable(d);
            let ns = kiln_abi::mangle::local_extern_ns(ast, d).ok_or(err)?;
            if !namespace_path(ast, ns).is_some_and(|path| path.starts_with(self.rename.from)) {
                continue;
            }
            let id = canonical_selection(ast, d);
            let moving = self.is_moved(block_host(ast, d).ok_or(err)?.anchor).ok_or(err)?;
            if let Some(previous) = placements.insert(id, moving) {
                if previous != moving {
                    return Err(DeclIdentityMoveError::ConflictingSelection(id));
                }
            } else if (self.moved.contains(&id)
                || self.retained.contains(&id)
                || ast.redecls_of(id).any(|r| !ast.is_block_scope_extern(r)))
                && self.is_moved(id) != Some(moving)
            {
                return Err(DeclIdentityMoveError::ConflictingSelection(id));
            }
        }
        for (d, moving) in placements {
            if moving {
                self.moved.insert(d);
            } else {
                self.block_stays.insert(d);
            }
        }
        Ok(())
    }

    /// The pre-edit parse to which selection IDs and query IDs belong.
    pub const fn ast(&self) -> &Ast {
        self.ast
    }

    /// The namespace paths of the move.
    pub(crate) const fn rename(&self) -> NamespaceRename<'a> {
        self.rename
    }

    /// Encode the target entity. A using-declaration with one target, a
    /// using-shadow, or an alias of a namespace, class or enumeration
    /// follows its target.
    ///
    /// # Errors
    ///
    /// Returns `Unkeyable` when the target has insufficient identity evidence.
    pub fn entity_key(&self, d: DeclId) -> Result<Box<[u8]>, DeclIdentityMoveError> {
        let ast = self.ast;
        if d.index() as usize > ast.decls.len() {
            return Err(DeclIdentityMoveError::Unkeyable(d));
        }
        let target = self.target(d).ok_or(DeclIdentityMoveError::Unkeyable(d))?;
        self.declaration_key(target)
    }

    fn target(&self, d: DeclId) -> Option<DeclId> {
        match decl_identity_target(self.ast, d) {
            Ok(IdentityTarget::Direct(target) | IdentityTarget::Aliased(target)) => Some(target),
            Ok(IdentityTarget::Template(_)) | Err(_) => None,
        }
    }

    /// Encode a declaration as recorded, preserving a using-shadow or
    /// alias introduction and the identities it names.
    ///
    /// # Errors
    ///
    /// Returns `Unkeyable` when the declaration lacks identity evidence.
    pub fn declaration_key(&self, d: DeclId) -> Result<Box<[u8]>, DeclIdentityMoveError> {
        encode(self.ast, d, None, Some(self)).map_err(|_| DeclIdentityMoveError::Unkeyable(d))
    }

    /// Returns `None` if the placement walk cannot reach a decision.
    pub(super) fn is_moved(&self, d: DeclId) -> Option<bool> {
        is_moved_in(self.ast, &self.moved, &self.retained, Some(&self.block_stays), d)
    }

    fn validate_destinations(&self) -> Result<(), DeclIdentityMoveError> {
        if self.moved.is_empty() || self.rename.from == self.rename.to {
            return Ok(());
        }
        let ast = self.ast;
        let mut incoming = Vec::new();
        let mut index = Destinations::default();
        for d in ast.decls.ids() {
            if let Some(ns) = kiln_abi::mangle::local_extern_ns(ast, d) {
                index.blocks.entry((ast.first(ns), ast.decls.get(d).name())).or_default().push(d);
            }
            if let Some(slot) = using_slot(ast, d) {
                index.usings.push(d);
                index.by_name.entry(slot).or_default().push(d);
            }
            // Members of a selected namespace can only compete with what
            // its destination holds, so they are checked when it exists.
            // A defined friend or guide can arrive with its selected owner.
            if !namespace_level(self.ast, d)
                || canonical_selection(ast, d) != d
                || ast.spec_info(d).is_some()
                || ast.partial_spec_info(d).is_some()
            {
                continue;
            }
            if !self.moved.contains(&d)
                && (follows(ast, d).is_none()
                    || !self.is_moved(d).ok_or(DeclIdentityMoveError::Unkeyable(d))?)
            {
                continue;
            }
            // No named destination path passes through an unnamed namespace.
            if ast.in_anonymous_namespace(d) {
                continue;
            }
            incoming.push(d);
        }
        incoming.reverse();
        let mut members = None;
        while let Some(d) = incoming.pop() {
            let Some(scope) = self.check_destination(d, &index)? else { continue };
            let members = members.get_or_insert_with(|| self.namespace_members());
            self.merge_members(d, scope, members, &mut incoming)?;
        }
        self.check_other_scopes(&index)
    }

    /// The members of each named namespace of the source, and the unnamed
    /// namespace of every namespace that has one.
    fn namespace_members(&self) -> NamespaceMembers {
        let ast = self.ast;
        let mut all = NamespaceMembers::default();
        let mut in_source = FxHashMap::default();
        for d in ast.decls.ids() {
            // The parameters of a template and of a declarator can have the
            // namespace as their parent, but are no members of it.
            let kind = ast.decls.get(d).kind();
            if is_template_parm_kind(kind)
                || matches!(kind, DeclKind::ParmVar | DeclKind::ImplicitParam)
                || canonical_selection(ast, d) != d
                || ast.spec_info(d).is_some()
                || ast.partial_spec_info(d).is_some()
            {
                continue;
            }
            let Some(parent) = identity_parent(ast, d).map(|p| ast.first(p)) else { continue };
            if ast.is_anonymous_namespace(d) {
                all.unnamed.insert(parent, d);
            }
            let in_source = *in_source.entry(parent).or_insert_with(|| {
                is_ns(ast.decls.get(parent).kind())
                    && namespace_path(ast, parent).is_some_and(|p| p.starts_with(self.rename.from))
            });
            if in_source {
                all.members.entry(parent).or_default().push(d);
            }
        }
        all
    }

    /// The namespace `d` lands in the existing `scope`: queue the members
    /// that move with it for the check a selected declaration gets.
    fn merge_members(
        &self,
        d: DeclId,
        scope: DeclId,
        all: &NamespaceMembers,
        incoming: &mut Vec<DeclId>,
    ) -> Result<(), DeclIdentityMoveError> {
        let ast = self.ast;
        if ast.is_inline_namespace(d) != ast.is_inline_namespace(scope) {
            return Err(DeclIdentityMoveError::DestinationInlineMismatch {
                incoming: d,
                existing: scope,
            });
        }
        for &m in all.members.get(&d).into_iter().flatten().rev() {
            // A member selected on its own is in the queue already.
            if self.moved.contains(&m)
                || !self.is_moved(m).ok_or(DeclIdentityMoveError::Unkeyable(m))?
            {
                continue;
            }
            if !ast.is_anonymous_namespace(m) {
                incoming.push(m);
            } else if all.unnamed.contains_key(&scope) {
                return Err(DeclIdentityMoveError::Unkeyable(m));
            }
        }
        Ok(())
    }

    /// Check what `d` meets at its destination. Returns the namespace that
    /// a moving namespace merges into.
    fn check_destination(
        &self,
        d: DeclId,
        index: &Destinations,
    ) -> Result<Option<DeclId>, DeclIdentityMoveError> {
        let ast = self.ast;
        let kind = ast.decls.get(d).kind();
        let ns = ast.enclosing_namespace_by_ctx(d);
        let path = namespace_path(ast, ns).ok_or(DeclIdentityMoveError::Unkeyable(d))?;
        let tail =
            path.strip_prefix(self.rename.from).ok_or(DeclIdentityMoveError::Unkeyable(d))?;
        let effective = self.rename.to.iter().chain(tail).copied();
        let scope = self.existing_namespace(d, effective)?;
        if kind == DeclKind::Namespace {
            return Ok(scope);
        }
        if let Some(scope) = scope {
            self.check_destination_name(d, scope, index)?;
        }
        Ok(None)
    }

    fn existing_namespace<'p>(
        &self,
        incoming: DeclId,
        path: impl Iterator<Item = &'p str>,
    ) -> Result<Option<DeclId>, DeclIdentityMoveError> {
        let ast = self.ast;
        let mut scope = ast.tu;
        let mut walked = Vec::new();
        for part in path {
            walked.push(part);
            match ast.lookup_ns_qualified_name(scope, part, LookupKind::All) {
                NsLookupResult::NotFound => return Ok(None),
                NsLookupResult::Found(v) if v.len() == 1 => {
                    let d = v[0].decl;
                    if ast.decls.get(d).kind() != DeclKind::Namespace {
                        return Err(DeclIdentityMoveError::DestinationCollision {
                            incoming,
                            existing: d,
                            kind: DestinationCollisionKind::Clash,
                        });
                    }
                    if ast.semantic_parent(d).map(|parent| ast.first(parent)) != Some(scope) {
                        // Found through a using-directive, so `scope` has
                        // no such member. The namespace that comes here is
                        // not in its own way.
                        if self.lands_at(d, &walked)? {
                            return Ok(None);
                        }
                        return Err(DeclIdentityMoveError::DestinationAmbiguous {
                            incoming,
                            scope,
                            existing: d,
                        });
                    }
                    scope = ast.first(d);
                }
                NsLookupResult::Ambiguous(v) | NsLookupResult::Found(v) => {
                    let existing =
                        v.first().ok_or(DeclIdentityMoveError::Unkeyable(incoming))?.found;
                    let existing = canonical_selection(ast, existing);
                    return Err(DeclIdentityMoveError::DestinationAmbiguous {
                        incoming,
                        scope,
                        existing,
                    });
                }
            }
        }
        Ok(Some(scope))
    }

    /// Whether namespace `ns` moves, and to `path`.
    fn lands_at(&self, ns: DeclId, path: &[&str]) -> Result<bool, DeclIdentityMoveError> {
        if !self.is_moved(ns).ok_or(DeclIdentityMoveError::Unkeyable(ns))? {
            return Ok(false);
        }
        let from = namespace_path(self.ast, ns).ok_or(DeclIdentityMoveError::Unkeyable(ns))?;
        Ok(from.strip_prefix(self.rename.from).is_some_and(|tail| {
            path.strip_prefix(self.rename.to).is_some_and(|landed| landed == tail)
        }))
    }

    /// A using-declaration outside the move can acquire the same key as
    /// another one in its scope when its qualifier changes. Compare it with
    /// the declarations already there, never with another arrival.
    fn check_other_scopes(&self, index: &Destinations) -> MoveResult<()> {
        for &d in &index.usings {
            let Some((scope, name)) = using_slot(self.ast, d) else { continue };
            let group = &index.by_name[&(scope, name)];
            if group.len() < 2 || self.is_moved(d) != Some(false) {
                continue;
            }
            let Ok(old) = encode(self.ast, d, None, None) else { continue };
            if old != self.declaration_key(d)? {
                self.repeat(d, group, true)?;
            }
        }
        Ok(())
    }

    /// Lookup can miss a previous declaration entirely. Its own shadows,
    /// including any hidden by later declarations, record the original set.
    fn repeat(&self, d: DeclId, group: &[DeclId], outside: bool) -> MoveResult<bool> {
        let ast = self.ast;
        let key = self.declaration_key(d)?;
        let mut last = None;
        let targets = used_entities(ast, d);
        for &other in group {
            if other == d || self.is_moved(other).ok_or(DeclIdentityMoveError::Unkeyable(other))? {
                continue;
            }
            if self.declaration_key(other)? != key
                || outside && encode(ast, other, None, None).ok().as_ref() != Some(&key)
            {
                continue;
            }
            if targets == used_entities(ast, other) {
                return Ok(true);
            }
            last = Some(other);
        }
        if let Some(existing) = last {
            return Err(DeclIdentityMoveError::DestinationCollision {
                incoming: d,
                existing,
                kind: DestinationCollisionKind::DifferentTargets,
            });
        }
        Ok(false)
    }

    fn check_destination_name(
        &self,
        incoming: DeclId,
        scope: DeclId,
        index: &Destinations,
    ) -> MoveResult<()> {
        let arrivals = introductions(self.ast, incoming)?;
        if let Some(name) = arrivals.repeat_name
            && let Some(group) = index.by_name.get(&(scope, name))
            && self.repeat(incoming, group, false)?
        {
            return Ok(());
        }
        let mut worst = None;
        let mut candidates = FxHashMap::default();
        for a in &arrivals.items {
            if let std::collections::hash_map::Entry::Vacant(slot) = candidates.entry(a.name) {
                let existing = self.existing(scope, incoming, a.name, index)?;
                slot.insert(existing);
            }
            for b in &candidates[&a.name] {
                let existing = b.item.introducer();
                let ambiguity =
                    DeclIdentityMoveError::DestinationAmbiguous { incoming, scope, existing };
                let relation = if b.ambiguous {
                    Relation::Compete
                } else {
                    self.judge(a, &b.item, ambiguity)?
                };
                let both = a.class == Bound::Callable && b.item.class == Bound::Callable;
                let same_set_member =
                    !b.ambiguous && arrivals.entities.contains(&(a.name, b.item.entity));
                let refusal = verdict(b.direct, relation, both, same_set_member);
                if let Some(kind) = refusal
                    && worst.is_none_or(|(prior, _)| kind > prior)
                {
                    worst = Some((kind, existing));
                }
            }
        }
        let Some((kind, existing)) = worst else { return Ok(()) };
        let kind = match kind {
            Refusal::Ambiguous => {
                return Err(DeclIdentityMoveError::DestinationAmbiguous {
                    incoming,
                    scope,
                    existing,
                });
            }
            Refusal::Redundant => DestinationCollisionKind::Redundant,
            Refusal::Clash => DestinationCollisionKind::Clash,
        };
        Err(DeclIdentityMoveError::DestinationCollision { incoming, existing, kind })
    }

    /// Qualified lookup sees the indirect routes. The local table also
    /// contains hidden friends and declarations behind a module boundary.
    fn existing(
        &self,
        scope: DeclId,
        incoming: DeclId,
        name: DeclName,
        index: &Destinations,
    ) -> MoveResult<Vec<Existing>> {
        let ast = self.ast;
        let (lookup, ambiguous) = match ast.lookup_ns_qualified(scope, name, LookupKind::All) {
            NsLookupResult::NotFound => (Vec::new(), false),
            NsLookupResult::Found(v) => (v, false),
            NsLookupResult::Ambiguous(v) => (v, true),
        };
        let local = ast.lookup_local(scope, name);
        let hidden = index.blocks.get(&(scope, name)).into_iter().flatten().copied();
        let source = home(ast, incoming);
        let mut out = Vec::new();
        let mut seen = FxHashSet::default();
        for candidate in lookup.into_iter().map(|e| e.found).chain(local.iter()).chain(hidden) {
            let item = Introduction::new(ast, candidate)?;
            let existing = item.introducer();
            if !seen.insert((item.entity, existing)) {
                continue;
            }
            // Siblings that move from one scope already coexisted there.
            let sibling = |d| -> MoveResult<bool> {
                Ok(d == incoming
                    || home(ast, d) == source
                        && self.is_moved(d).ok_or(DeclIdentityMoveError::Unkeyable(d))?)
            };
            if sibling(item.entity)? || sibling(existing)? {
                continue;
            }
            out.push(Existing {
                item,
                direct: !ambiguous && home(ast, existing) == Some(scope),
                ambiguous,
            });
        }
        Ok(out)
    }

    fn judge(
        &self,
        a: &Introduction,
        b: &Introduction,
        unavailable: DeclIdentityMoveError,
    ) -> MoveResult<Relation> {
        use Bound::{Callable, NamespaceName, Other, Tag, TypedefName, Value};
        use Relation::{Apart, Compete, Redundant, Same};
        if a.entity == b.entity {
            return Ok(Same);
        }
        let ast = self.ast;
        let ty = |d| ast.decls.get(d).ty().map(|t| ast.types.canonical(t));
        Ok(match (a.class, b.class) {
            (Callable, Callable) => {
                if a.signature(self, unavailable)? == b.signature(self, unavailable)? {
                    Compete
                } else {
                    Apart
                }
            }
            (Tag, Callable | Value) | (Callable | Value, Tag) => Apart,
            (TypedefName, TypedefName) => {
                if a.via.is_none()
                    && b.via.is_none()
                    && ty(a.entity).is_some_and(|a| ty(b.entity) == Some(a))
                {
                    Redundant
                } else {
                    Compete
                }
            }
            (NamespaceName, NamespaceName) => {
                if ast.resolve_alias(a.entity) == ast.resolve_alias(b.entity) {
                    Redundant
                } else {
                    Compete
                }
            }
            (Other, Other | Tag | Value | Callable | NamespaceName | TypedefName)
            | (Tag | Value | Callable | NamespaceName | TypedefName, Other)
            | (Value, Value | NamespaceName | TypedefName | Callable)
            | (Tag, Tag | NamespaceName | TypedefName)
            | (Callable, Value | NamespaceName | TypedefName)
            | (TypedefName, Tag | Value | Callable | NamespaceName)
            | (NamespaceName, Tag | Value | Callable | TypedefName) => Compete,
        })
    }
}

type MoveResult<T> = Result<T, DeclIdentityMoveError>;

#[derive(Default)]
struct Destinations {
    blocks: BlockExterns,
    usings: Vec<DeclId>,
    by_name: FxHashMap<(DeclId, DeclName), Vec<DeclId>>,
}

fn using_slot(ast: &Ast, d: DeclId) -> Option<(DeclId, DeclName)> {
    if ast.decls.get(d).kind() != DeclKind::Using {
        return None;
    }
    let scope = ast.first(identity_parent(ast, d)?);
    let first = ast.using_shadows(d).next()?;
    Some((scope, ast.decls.get(first).name()))
}

fn used_entities(ast: &Ast, d: DeclId) -> FxHashSet<DeclId> {
    ast.using_shadows(d).map(|s| canonical_selection(ast, ast.strip_shadow(s))).collect()
}

fn home(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let mut parent = identity_parent(ast, d)?;
    if ast.decls.get(d).kind() == DeclKind::EnumConstant && !ast.is_scoped_enum(parent) {
        parent = identity_parent(ast, parent)?;
    }
    Some(ast.first(parent))
}

struct Existing {
    item: Introduction,
    direct: bool,
    ambiguous: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bound {
    Callable,
    Value,
    Tag,
    TypedefName,
    NamespaceName,
    Other,
}

struct Introduction {
    name: DeclName,
    entity: DeclId,
    via: Option<DeclId>,
    class: Bound,
    signature: std::cell::OnceCell<Box<[u8]>>,
}

impl Introduction {
    fn new(ast: &Ast, found: DeclId) -> MoveResult<Self> {
        let entity = canonical_selection(ast, ast.strip_shadow(found));
        Ok(Self {
            name: ast.decls.get(found).name(),
            entity,
            via: ast.shadow_using(found),
            class: bound(ast, entity)?,
            signature: std::cell::OnceCell::new(),
        })
    }

    fn introducer(&self) -> DeclId {
        self.via.unwrap_or(self.entity)
    }

    fn signature(
        &self,
        plan: &DeclIdentityMove<'_>,
        unavailable: DeclIdentityMoveError,
    ) -> MoveResult<&[u8]> {
        if let Some(s) = self.signature.get() {
            return Ok(s);
        }
        let shape = encode_overload_signature(plan.ast, self.entity, plan, unavailable)?;
        Ok(self.signature.get_or_init(|| shape))
    }
}

fn bound(ast: &Ast, d: DeclId) -> MoveResult<Bound> {
    use DeclKind as K;
    Ok(match ast.decls.get(d).kind() {
        K::Function | K::FunctionTemplate => Bound::Callable,
        K::Var | K::EnumConstant | K::Binding | K::IndirectField => Bound::Value,
        K::Enum | K::CXXRecord => Bound::Tag,
        K::Typedef | K::TypeAlias => Bound::TypedefName,
        K::NamespaceAlias => Bound::NamespaceName,
        K::ClassTemplate
        | K::VarTemplate
        | K::TypeAliasTemplate
        | K::Concept
        | K::Namespace
        | K::BuiltinTemplate => Bound::Other,
        K::TranslationUnit
        | K::LinkageSpec
        | K::Export
        | K::Empty
        | K::FileScopeAsm
        | K::UsingDirective
        | K::Using
        | K::UsingEnum
        | K::UsingShadow
        | K::ConstructorUsingShadow
        | K::UsingPack
        | K::UnresolvedUsingValue
        | K::UnresolvedUsingTypename
        | K::UnresolvedUsingIfExists
        | K::ClassTemplateSpecialization
        | K::ClassTemplatePartialSpecialization
        | K::Field
        | K::AccessSpec
        | K::Friend
        | K::FriendTemplate
        | K::CXXMethod
        | K::CXXConstructor
        | K::CXXDestructor
        | K::CXXConversion
        | K::CXXDeductionGuide
        | K::ParmVar
        | K::ImplicitParam
        | K::VarTemplateSpecialization
        | K::VarTemplatePartialSpecialization
        | K::TemplateTypeParm
        | K::NonTypeTemplateParm
        | K::TemplateTemplateParm
        | K::ImplicitConceptSpecialization
        | K::RequiresExprBody
        | K::LifetimeExtendedTemporary
        | K::TemplateParamObject
        | K::StaticAssert
        | K::Label
        | K::ContractResultName
        | K::ConstevalBlock => return Err(DeclIdentityMoveError::Unkeyable(d)),
    })
}

#[derive(Default)]
struct Introductions {
    items: Vec<Introduction>,
    entities: FxHashSet<(DeclName, DeclId)>,
    repeat_name: Option<DeclName>,
}

fn introductions(ast: &Ast, d: DeclId) -> MoveResult<Introductions> {
    use DeclKind as K;
    let mut out = Introductions::default();
    let mut add = |found| -> MoveResult<()> {
        if !ast.decls.get(found).name().is_empty() {
            let item = Introduction::new(ast, found)?;
            out.entities.insert((item.name, item.entity));
            out.items.push(item);
        }
        Ok(())
    };
    let kind = ast.decls.get(d).kind();
    match kind {
        K::Function
        | K::FunctionTemplate
        | K::Var
        | K::VarTemplate
        | K::Binding
        | K::IndirectField
        | K::CXXRecord
        | K::ClassTemplate
        | K::Typedef
        | K::TypeAlias
        | K::TypeAliasTemplate
        | K::Concept
        | K::NamespaceAlias => add(d)?,
        K::Enum => {
            add(d)?;
            if !ast.is_scoped_enum(d) {
                let def = ast.definition(d).unwrap_or(d);
                for m in ast.decls.members(def) {
                    if ast.decls.get(m).kind() == K::EnumConstant {
                        add(m)?;
                    }
                }
            }
        }
        K::Using | K::UsingEnum => {
            for s in ast.using_shadows(d) {
                add(s)?;
            }
            if kind == K::Using {
                out.repeat_name = out.items.first().map(|i| i.name);
            }
        }
        K::Namespace
        | K::LinkageSpec
        | K::Export
        | K::Empty
        | K::FileScopeAsm
        | K::UsingDirective
        | K::UsingShadow
        | K::EnumConstant
        | K::CXXDeductionGuide
        | K::StaticAssert
        | K::ConstevalBlock
        | K::ClassTemplateSpecialization
        | K::ClassTemplatePartialSpecialization
        | K::VarTemplateSpecialization
        | K::VarTemplatePartialSpecialization => {}
        K::TranslationUnit
        | K::ConstructorUsingShadow
        | K::UsingPack
        | K::UnresolvedUsingValue
        | K::UnresolvedUsingTypename
        | K::UnresolvedUsingIfExists
        | K::Field
        | K::AccessSpec
        | K::Friend
        | K::FriendTemplate
        | K::CXXMethod
        | K::CXXConstructor
        | K::CXXDestructor
        | K::CXXConversion
        | K::ParmVar
        | K::ImplicitParam
        | K::BuiltinTemplate
        | K::TemplateTypeParm
        | K::NonTypeTemplateParm
        | K::TemplateTemplateParm
        | K::ImplicitConceptSpecialization
        | K::RequiresExprBody
        | K::LifetimeExtendedTemporary
        | K::TemplateParamObject
        | K::Label
        | K::ContractResultName => return Err(DeclIdentityMoveError::Unkeyable(d)),
    }
    Ok(out)
}

enum Relation {
    Same,
    Redundant,
    Apart,
    Compete,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Refusal {
    Ambiguous,
    Redundant,
    Clash,
}

/// Through an indirect route a shared target clears that lookup result.
/// Direct introductions still compete with every other arriving target.
fn verdict(direct: bool, relation: Relation, both_callable: bool, shared: bool) -> Option<Refusal> {
    match (direct, relation) {
        (true | false, Relation::Same) | (true, Relation::Apart) => None,
        (true, Relation::Redundant) => Some(Refusal::Redundant),
        (true, Relation::Compete) => Some(Refusal::Clash),
        (false, Relation::Apart) => (!shared && !both_callable).then_some(Refusal::Ambiguous),
        (false, Relation::Redundant | Relation::Compete) => (!shared).then_some(Refusal::Ambiguous),
    }
}

#[derive(Default)]
struct NamespaceMembers {
    members: FxHashMap<DeclId, Vec<DeclId>>,
    unnamed: FxHashMap<DeclId, DeclId>,
}

struct BlockHost {
    anchor: DeclId,
    hosts: Vec<DeclId>,
}

struct Fuel(u32);

impl Fuel {
    fn step(&mut self) -> Option<()> {
        self.0 = self.0.checked_sub(1)?;
        Some(())
    }
}

fn is_ns(kind: DeclKind) -> bool {
    matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit)
}

fn through_linkage(ast: &Ast, mut ctx: DeclId, fuel: &mut Fuel) -> Option<DeclId> {
    while matches!(ast.decls.get(ctx).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
        fuel.step()?;
        ctx = ast.decls.get(ctx).ctx()?;
    }
    Some(ctx)
}

// An instantiated alias can put a closure at a use outside its written
// owner. Do not infer a placement for such a split context.
fn reaches(ast: &Ast, mut owner: DeclId, ctx: DeclId, fuel: &mut Fuel) -> Option<()> {
    let key = ast.entity_key(ctx);
    loop {
        fuel.step()?;
        if ast.entity_key(owner) == key {
            return Some(());
        }
        owner = ast.decls.get(owner).ctx()?;
    }
}

// Walk semantic contexts, as local_extern_ns does. Identity parents would
// jump from a nested block declaration directly to its target namespace.
fn block_host(ast: &Ast, r: DeclId) -> Option<BlockHost> {
    use DeclKind as K;
    let ns = ast.entity_key(kiln_abi::mangle::local_extern_ns(ast, r)?);
    let mut fuel = Fuel(MAX_DEPTH);
    let mut cur = ast.semantic_parent(r)?;
    let mut anchor = None;
    loop {
        fuel.step()?;
        let kind = ast.decls.get(cur).kind();
        if is_ns(kind) {
            if ast.entity_key(cur) != ns {
                return None;
            }
            break;
        }
        if ast.closure_lambda(cur).is_some() {
            let owner = ast.closure_owner(cur)?;
            let ctx = through_linkage(ast, ast.closure_owner_default(cur), &mut fuel)?;
            if ast.decls.get(ctx).kind().is_function() || ast.closure_lambda(ctx).is_some() {
                reaches(ast, owner, ctx, &mut fuel)?;
                cur = ctx;
                continue;
            }
            // A scope-level closure has no enclosing function to select.
            // Only a known written owner can identify its containing unit.
            cur = match ast.decls.get(owner).kind() {
                K::ParmVar => {
                    ast.decls.get(owner).ctx().filter(|&f| ast.decls.get(f).kind().is_function())?
                }
                k if k.is_function() => owner,
                K::Var
                | K::VarTemplateSpecialization
                | K::VarTemplatePartialSpecialization
                | K::Field
                | K::TypeAlias
                | K::Typedef
                | K::Concept
                | K::Enum => {
                    anchor = Some(owner);
                    ast.semantic_parent(owner)?
                }
                k if k.payload() == PayloadClass::Record && ast.closure_lambda(owner).is_none() => {
                    anchor = Some(owner);
                    ast.semantic_parent(owner)?
                }
                _ => return None,
            };
            continue;
        }
        if kind.is_function() {
            anchor = Some(cur);
        } else if kind.payload() != PayloadClass::Record {
            return None;
        }
        cur = ast.semantic_parent(cur)?;
    }
    block_placement(ast, anchor?, ns, &mut fuel)
}

// Only placement owners at or above the anchor can affect the name.
// In particular a generic lambda's call specialization is not a host.
fn block_placement(ast: &Ast, anchor: DeclId, ns: DeclId, fuel: &mut Fuel) -> Option<BlockHost> {
    if ast.is_block_scope_extern(anchor) {
        return None;
    }
    let mut d = anchor;
    let mut hosts = Vec::new();
    loop {
        fuel.step()?;
        d = canonical_selection(ast, d);
        if is_ns(ast.decls.get(d).kind()) {
            return (d == ns).then_some(BlockHost { anchor, hosts });
        }
        let parent = placement_parent(ast, d)?;
        if ast.spec_info(d).is_some()
            || ast.partial_spec_info(d).is_some()
            || is_ns(ast.decls.get(parent).kind())
            || namespace_level(ast, d)
        {
            hosts.push(d);
        }
        d = parent;
    }
}

// Check strict containment by declaration identity, including reopenings.
// This does not require a textual path for any intervening namespace.
fn under_namespace(
    ast: &Ast,
    d: DeclId,
    selections: &FxHashSet<DeclId>,
) -> Result<bool, DeclIdentityMoveError> {
    let mut parent = identity_parent(ast, d);
    for _ in 0..MAX_DEPTH {
        let Some(ns) = parent else { return Ok(false) };
        if ast.decls.get(ns).kind() != DeclKind::Namespace {
            return Ok(false);
        }
        if selections.contains(&canonical_selection(ast, ns)) {
            return Ok(true);
        }
        parent = ast.semantic_parent(ns);
    }
    Err(DeclIdentityMoveError::Unkeyable(d))
}

fn namespace_level(ast: &Ast, d: DeclId) -> bool {
    identity_parent(ast, d).is_some_and(|p| is_ns(ast.decls.get(p).kind()))
}

fn canonical_selection(ast: &Ast, d: DeclId) -> DeclId {
    let d = ast.shadow_using(d).unwrap_or(d);
    let d = ast.described_template(d).unwrap_or(d);
    let key = ast.entity_key(d);
    // A typedef and the tag it names for linkage are written together.
    // They keep different keys but share a placement decision.
    ast.decls.typedef_for_anon(key).map_or(key, |alias| ast.entity_key(alias))
}

fn is_moved_in(
    ast: &Ast,
    moved: &FxHashSet<DeclId>,
    retained: &FxHashSet<DeclId>,
    block_stays: Option<&FxHashSet<DeclId>>,
    mut d: DeclId,
) -> Option<bool> {
    for _ in 0..MAX_DEPTH {
        d = canonical_selection(ast, d);
        if retained.contains(&d) || block_stays.is_some_and(|s| s.contains(&d)) {
            return Some(false);
        }
        if moved.contains(&d) {
            return Some(true);
        }
        let Some(owner) = placement_parent(ast, d) else { return Some(false) };
        d = owner;
    }
    None
}

fn specialization_owner(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if let Some((_, p)) = ast.partial_spec_info(d) {
        return Some(p.template);
    }
    if let Some((_, s)) = ast.spec_info(d) {
        return Some(if ast.partial_spec_info(s.from).is_some() { s.from } else { s.template });
    }
    None
}

fn placement_parent(ast: &Ast, d: DeclId) -> Option<DeclId> {
    follows(ast, d).map(|(owner, _)| owner).or_else(|| identity_parent(ast, d))
}

#[derive(Clone, Copy)]
enum Tie {
    Part,    // A name or object of the same declaration.
    Bound,   // Only the owner's placement matters.
    Carried, // Follow the owner unless explicitly listed.
    Member,  // Not a namespace-level selection.
}

// Normalize before consulting either set. A guide or a friend of a
// templated class has no entry. Specializations retain their own checks.
fn listed(ast: &Ast, mut d: DeclId) -> Result<Option<DeclId>, DeclIdentityMoveError> {
    for _ in 0..MAX_DEPTH {
        match follows(ast, d) {
            Some((owner, Tie::Part)) => d = canonical_selection(ast, owner),
            Some((_, Tie::Bound)) if specialization_owner(ast, d).is_none() => return Ok(None),
            _ => return Ok(Some(d)),
        }
    }
    Err(DeclIdentityMoveError::Unkeyable(d))
}

/// An entity that fixes this declaration's placement more narrowly than
/// the enclosing namespace. Canonical selection already unites a template
/// and its pattern, redeclarations, and a linkage typedef and its tag.
fn follows(ast: &Ast, d: DeclId) -> Option<(DeclId, Tie)> {
    use DeclKind as K;
    if let Some(owner) = specialization_owner(ast, d) {
        return Some((owner, Tie::Bound));
    }
    // Even a definition written outside the class has the class as its
    // semantic parent. A block extern instead targets a namespace. Its
    // (possibly several) hosts are checked together in place_block_externs.
    let nested = || {
        identity_parent(ast, d)
            .filter(|&p| !is_ns(ast.decls.get(p).kind()))
            .map(|p| (p, Tie::Member))
    };
    match ast.decls.get(d).kind() {
        K::Function | K::FunctionTemplate | K::CXXDeductionGuide => {
            let pattern = ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
            if let DeclNameView::DeductionGuide(template) =
                ast.names.view(ast.decls.get(pattern).name())
            {
                return Some((template, Tie::Bound));
            }
            nested().or_else(|| defined_friend_owner(ast, d))
        }
        K::Binding => ast.decls.binding_decomp(d).map(|p| (p, Tie::Part)),
        K::IndirectField => ast.lists.at(ast.indirect_field_chain(d), 0).map(|p| (p, Tie::Part)),
        K::Var => nested().or_else(|| {
            let n = ast.decls.get(d);
            if !n.flags().contains(DeclFlags::IMPLICIT) {
                return None;
            }
            if n.name().is_empty() {
                let record = ast.types.as_record(n.ty()?)?;
                return (ast.is_anonymous_record(record)
                    && ast.semantic_parent(record) == ast.semantic_parent(d))
                .then_some((record, Tie::Part));
            }
            // A tuple-like binding's hidden variable has the binding's
            // name. Only implicit namespace variables need this lookup.
            let binding = ast.decls.holding_binding(d)?;
            ast.decls.binding_decomp(binding).map(|p| (p, Tie::Part))
        }),
        K::UsingShadow | K::ConstructorUsingShadow => ast.shadow_using(d).map(|p| (p, Tie::Part)),
        K::ClassTemplate
        | K::CXXRecord
        | K::Field
        | K::EnumConstant
        | K::CXXMethod
        | K::CXXConstructor
        | K::CXXDestructor
        | K::CXXConversion
        | K::AccessSpec
        | K::Friend
        | K::FriendTemplate
        | K::ParmVar
        | K::ImplicitParam
        | K::TemplateTypeParm
        | K::NonTypeTemplateParm
        | K::TemplateTemplateParm
        | K::ClassTemplateSpecialization
        | K::ClassTemplatePartialSpecialization
        | K::VarTemplateSpecialization
        | K::VarTemplatePartialSpecialization
        | K::VarTemplate
        | K::Enum
        | K::Typedef
        | K::TypeAlias
        | K::TypeAliasTemplate
        | K::Using
        | K::UsingEnum
        | K::UsingPack
        | K::UnresolvedUsingValue
        | K::UnresolvedUsingTypename
        | K::UnresolvedUsingIfExists => nested(),
        K::TranslationUnit
        | K::Namespace
        | K::NamespaceAlias
        | K::LinkageSpec
        | K::Export
        | K::Empty
        | K::FileScopeAsm
        | K::UsingDirective
        | K::Concept
        | K::BuiltinTemplate
        | K::ImplicitConceptSpecialization
        | K::RequiresExprBody
        | K::LifetimeExtendedTemporary
        | K::TemplateParamObject
        | K::StaticAssert
        | K::Label
        | K::ContractResultName
        | K::ConstevalBlock => None,
    }
}

// [dcl.fct.def.general] A defaulted definition need not have a synthesized
// body yet. A deleted definition never needs one.
fn written_definition(ast: &Ast, d: DeclId) -> bool {
    ast.decls.function(d).is_some_and(|f| {
        f.body.is_some() || f.spec.defaulted() == Defaulted::Explicit || f.spec.is_deleted()
    })
}

fn defined_friend_owner(ast: &Ast, d: DeclId) -> Option<(DeclId, Tie)> {
    let ordinary = ast.pattern_friend_declared(d).unwrap_or(d);
    let pattern = ast.template_info(ordinary).and_then(|t| t.pattern).unwrap_or(ordinary);
    let definition = ast.definition(pattern).unwrap_or(pattern);
    let owner = written_definition(ast, definition)
        .then(|| ast.decls.lexical_ctx(definition))
        .flatten()
        .filter(|&owner| ast.decls.get(owner).kind().payload() == PayloadClass::Record);
    let Some(owner) = owner else {
        return instantiated_friend_definition(ast, d).map(|(p, _)| (p, Tie::Bound));
    };
    let mut class = owner;
    for _ in 0..MAX_DEPTH {
        if ast.decls.get(class).kind().payload() != PayloadClass::Record {
            break;
        }
        let first = ast.first(class);
        let def = ast.definition(class).unwrap_or(class);
        // [temp.pre] A template or a partial specialization binds the
        // friend wherever the template itself was defined.
        if ast.described_template(first).is_some() || ast.partial_spec_info(first).is_some() {
            return Some((owner, Tie::Bound));
        }
        let kind = ast
            .spec_info(first)
            .map(|(_, s)| s.kind)
            .or_else(|| ast.member_spec_info(first).map(|(_, s)| s.kind));
        let next = match kind {
            // A member of a template can be defined out of line.
            None => ast.semantic_parent(def),
            // [temp.expl.spec] An explicit specialization can itself
            // be written inside a template. Follow its definition.
            Some(SpecKind::ExplicitSpecialization) => ast.decls.lexical_ctx(def),
            Some(
                SpecKind::Undeclared
                | SpecKind::ImplicitInstantiation
                | SpecKind::ExplicitInstantiationDeclaration
                | SpecKind::ExplicitInstantiationDefinition,
            ) => {
                // A member first produced by instantiation can still
                // have a written definition at namespace scope.
                if ast.has_written_out_of_class_member_def(first) {
                    break;
                }
                return Some((owner, Tie::Bound));
            }
        };
        let Some(parent) = next else { break };
        class = parent;
    }
    Some((owner, Tie::Carried))
}

// [temp.friend] Instantiating a class declares a namespace function or template,
// leaving its body on the source pattern until a specialization needs it.
// Check the written friend itself: a separate namespace definition does
// not make a friend *declaration* move with the class.
fn instantiated_friend_definition(ast: &Ast, d: DeclId) -> Option<(DeclId, DeclId)> {
    let template = ast.described_template(d).unwrap_or(d);
    if !matches!(ast.decls.get(template).kind(), DeclKind::FunctionTemplate | DeclKind::Function) {
        return None;
    }
    // A namespace redeclaration can be first in the chain.
    ast.redecls_of(template).find_map(|member| {
        let written = ast.instantiated_from(member)?;
        // An unused non-template friend also keeps its body on the
        // written declaration until the first call.
        let pattern = ast.template_info(written).and_then(|t| t.pattern).unwrap_or(written);
        if ast.decls.get(pattern).misc().friend() == FriendKind::None {
            return None;
        }
        if !written_definition(ast, pattern) {
            return None;
        }
        let owner = ast.decls.lexical_ctx(member)?;
        (ast.decls.get(owner).kind().payload() == PayloadClass::Record).then_some((owner, written))
    })
}

#[cfg(test)]
mod host_tests;
