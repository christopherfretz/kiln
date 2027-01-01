//! Selective namespace placement for cross-parse declaration identities.

use std::fmt;

use kiln_ast::decl::{DeclFlags, DeclKind, Defaulted, FriendKind, PayloadClass, TagKind};
use kiln_ast::linkage::{LanguageLinkage, Linkage};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::templates::{SpecKind, is_template_parm_kind};
use kiln_ast::types::{TypeFlags, TypeView};
use kiln_ast::{Ast, DeclId, QualType};
use kiln_source::SourceManager;
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::super::MAX_DEPTH;
use super::{
    IdentityTarget, NamespaceRename, UnkeyableReason, decl_identity_target, encode,
    encode_overload_signature, identity_parent, namespace_path, template_friend_owner,
    valid_rename,
};

/// A block declaration can occupy an identity without introducing a
/// binding into its target namespace. Index those names for this check only.
type BlockExterns = FxHashMap<(DeclId, DeclName), Vec<DeclId>>;

/// What the two declarations of a
/// [`DeclIdentityMoveError::DestinationCollision`] are to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DestinationCollisionKind {
    /// The two cannot stand in one namespace: one name for different
    /// things, two definitions, or declarations that do not agree.
    Clash,
    /// The edited unit reads the second as a redeclaration of the first.
    /// Two entities of this parse become one there, under one key. A
    /// repeated using-declaration is no collision.
    OneEntity(MergedEntity),
    /// One of the two is an explicit specialization, the other a function
    /// template that would stand beside the specialization's own. The edited
    /// unit can give the specialization to that template. The key that it
    /// has here would then name an instantiation with another body.
    SpecializationMayRebind {
        /// The function template that the specialization belongs to.
        primary: DeclId,
    },
}

/// What two declarations of a [`DestinationCollisionKind::OneEntity`]
/// become. A template counts as what it declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MergedEntity {
    /// One function or function template.
    Function,
    /// One variable or variable template.
    Variable,
    /// One class, class template or enumeration.
    ClassOrEnum,
    /// One name of the same type, or one alias template.
    TypedefName,
    /// One alias of the same namespace.
    NamespaceAlias,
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
    /// Returned only by the test entry `with_stays_refusing_unnamed`.
    /// Neither `with_stays` nor `new` returns this error.
    StayInUnnamedNamespace(DeclId),
    /// A specialization must be listed in `retained_specializations`.
    StayIsSpecialization(DeclId),
    /// An entry in the retained specialization list is not a selectable specialization.
    InvalidRetainedSpecialization(DeclId),
    /// Conflicting placements, including a split block-extern redeclaration chain.
    ConflictingSelection(DeclId),
    /// A selected specialization's primary or originating partial specialization stays.
    SpecializationWithoutTemplate(DeclId),
    /// A namespace of the destination path exists only in the inline
    /// namespace set of `scope`. The edited unit would open that one
    /// ([namespace.def.general]), not the one the path names.
    DestinationAmbiguous {
        /// Declaration whose placement needs this destination.
        incoming: DeclId,
        /// Namespace that has no such member itself.
        scope: DeclId,
        /// The namespace that the edited unit would open.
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
    /// A selected inline namespace would merge into one that is not inline.
    /// A reopening cannot add `inline` ([namespace.def.general]).
    DestinationInlineMismatch {
        /// The moving namespace.
        incoming: DeclId,
        /// The namespace at its destination.
        existing: DeclId,
    },
    /// The identity cannot be encoded, or the placement of this declaration
    /// cannot be decided.
    Unkeyable(DeclId),
    /// [`UnkeyableReason::UndecidedQualifier`]: the declarations a qualified
    /// name finds do not all go where one edited qualifier would name them.
    UndecidedQualifier {
        /// The namespace the qualifier names.
        ns: DeclId,
        /// The name looked up in it.
        name: DeclName,
    },
}

impl DeclIdentityMoveError {
    /// The error for declaration `d` without a key.
    const fn unkeyable(d: DeclId, why: UnkeyableReason) -> Self {
        match why {
            UnkeyableReason::UndecidedQualifier { ns, name } => {
                Self::UndecidedQualifier { ns, name }
            }
            _ => Self::Unkeyable(d),
        }
    }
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

#[derive(Clone, Copy)]
enum MoveRules {
    NamedStays,
    SelectableRetained,
    Current,
}

struct Selection<'a> {
    unnamed_stay: bool,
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
        ordinary_stays: Option<&[DeclId]>,
    ) -> Result<Self, DeclIdentityMoveError> {
        if !valid_rename(rename) {
            return Err(DeclIdentityMoveError::InvalidNamespacePath);
        }
        let mut sel = Self {
            ast,
            rename,
            moved: FxHashSet::default(),
            retained: FxHashSet::default(),
            unnamed_stay: false,
        };
        for &d in moved {
            let id = sel.selection(d).ok_or(DeclIdentityMoveError::InvalidSelection(d))?;
            if !namespace_level(ast, id) {
                return Err(DeclIdentityMoveError::InvalidSelection(d));
            }
            if let Some(entry) = listed(ast, id)? {
                sel.moved.insert(entry);
            }
        }
        let mut stay_entries = None;
        for &d in retained_specializations {
            // Keep the selectable path first, including its error order.
            // A previously invalid entry may only be omitted, never inserted.
            let Some(id) = sel.selection(d).filter(|&d| specialization_owner(ast, d).is_some())
            else {
                if let Some(ordinary) = ordinary_stays
                    && let Some(owner) = sel.explicit_owner(d)
                {
                    // Only ordinary stays can stop this walk. Retaining a
                    // class instance does not make its template stay.
                    let entries = stay_entries.get_or_insert_with(|| {
                        ordinary
                            .iter()
                            .copied()
                            .filter(|d| d.index() as usize <= ast.decls.len())
                            .map(|d| canonical_selection(ast, d))
                            .filter(|&d| {
                                // A friend bound to its class has no stay of its own.
                                namespace_level(ast, d)
                                    && specialization_owner(ast, d).is_none()
                                    && listed(ast, d) == Ok(Some(d))
                            })
                            .collect()
                    });
                    if is_moved_in(ast, &sel.moved, entries, None, owner) == Some(false) {
                        continue;
                    }
                }
                return Err(DeclIdentityMoveError::InvalidRetainedSpecialization(d));
            };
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

    // [temp.expl.spec] An explicit member specialization follows its class. An
    // explicit specialization in an unnamed namespace follows its template.
    // Neither needs an independent placement if that owner already stays.
    fn explicit_owner(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        if d.index() as usize > ast.decls.len() {
            return None;
        }
        let id = canonical_selection(ast, d);
        let ns = ast.enclosing_namespace_by_ctx(id);
        if !super::namespace_path_in(ast, ns, true)?.starts_with(self.rename.from) {
            return None;
        }
        if let Some((_, member)) = ast.member_spec_info(id) {
            return match member.kind {
                SpecKind::ExplicitSpecialization => ast.semantic_parent(id),
                _ => None,
            };
        }
        let (_, spec) = ast.spec_info(id)?;
        (spec.kind == SpecKind::ExplicitSpecialization && ast.in_anonymous_namespace(spec.template))
            .then_some(spec.template)
    }

    fn add_stay(&mut self, d: DeclId, mode: MoveRules) -> Result<(), DeclIdentityMoveError> {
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
            match mode {
                MoveRules::NamedStays => {
                    return Err(DeclIdentityMoveError::StayInUnnamedNamespace(d));
                }
                MoveRules::SelectableRetained | MoveRules::Current => self.unnamed_stay = true,
            }
        }
        if specialization_owner(ast, id).is_some() {
            return Err(DeclIdentityMoveError::StayIsSpecialization(d));
        }
        // Only a selected namespace permits exceptions. A selected class
        // or function cannot be split by listing one of its members.
        // An unnamed namespace has no selectable path, but it and its
        // members have the same containment and placement rules as named ones.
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

    /// Validate the selection and compare each arriving declaration with the
    /// members of its landing namespace itself. If the edited unit parses
    /// without error, a key under an accepted plan that equals a key of that
    /// unit belongs to the same declaration, and no two declarations share a
    /// key. spec/ast.md has the two exceptions, a repeated using-declaration
    /// and an explicit instantiation. Acceptance does not say that the edited unit is well-formed or
    /// that its uses of names mean what they meant.
    ///
    /// # Errors
    ///
    /// Returns a typed error for invalid inputs, a destination that the edited
    /// unit would not open, two declarations that collide in it, or
    /// insufficient identity evidence.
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
    /// An explicit member specialization or an explicit specialization of
    /// a template in an unnamed namespace below the source can be omitted
    /// when its placement owner already stays. Listing it has the same effect.
    ///
    /// # Errors
    ///
    /// In addition to [`Self::new`]'s checks, each stay must be a namespace
    /// member beneath a selected namespace and cannot also be selected to move.
    /// A stay may name an unnamed namespace or one of its members.
    pub fn with_stays(
        ast: &'a Ast,
        _sm: &'a SourceManager,
        rename: NamespaceRename<'a>,
        moved: &[DeclId],
        stays: &[DeclId],
        retained_specializations: &[DeclId],
    ) -> Result<Self, DeclIdentityMoveError> {
        Self::build(ast, rename, moved, stays, retained_specializations, MoveRules::Current)
    }

    /// Answers as `with_stays` did before a stay could name an unnamed
    /// namespace or a declaration inside one. Test support.
    #[doc(hidden)]
    pub fn with_stays_refusing_unnamed(
        ast: &'a Ast,
        _sm: &'a SourceManager,
        rename: NamespaceRename<'a>,
        moved: &[DeclId],
        stays: &[DeclId],
        retained_specializations: &[DeclId],
    ) -> Result<Self, DeclIdentityMoveError> {
        Self::build(ast, rename, moved, stays, retained_specializations, MoveRules::NamedStays)
    }

    /// Answer as before redundant explicit specializations were accepted.
    /// Test support.
    #[doc(hidden)]
    pub fn with_stays_selectable_retained(
        ast: &'a Ast,
        _sm: &'a SourceManager,
        rename: NamespaceRename<'a>,
        moved: &[DeclId],
        stays: &[DeclId],
        retained_specializations: &[DeclId],
    ) -> Result<Self, DeclIdentityMoveError> {
        Self::build(
            ast,
            rename,
            moved,
            stays,
            retained_specializations,
            MoveRules::SelectableRetained,
        )
    }

    /// Compare the placement sets of two plans for the same unit and rename.
    /// Test support.
    #[doc(hidden)]
    pub fn same_placement(&self, other: &Self) -> bool {
        self.moved == other.moved
            && self.retained == other.retained
            && self.block_stays == other.block_stays
    }

    fn build(
        ast: &'a Ast,
        rename: NamespaceRename<'a>,
        moved: &[DeclId],
        stays: &[DeclId],
        retained_specializations: &[DeclId],
        mode: MoveRules,
    ) -> Result<Self, DeclIdentityMoveError> {
        let ordinary = matches!(mode, MoveRules::Current).then_some(stays);
        let mut sel = Selection::prepare(ast, rename, moved, retained_specializations, ordinary)?;
        for &d in stays {
            sel.add_stay(d, mode)?;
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
        let walk_unnamed = match mode {
            MoveRules::NamedStays => false,
            MoveRules::SelectableRetained | MoveRules::Current => sel.unnamed_stay,
        };
        plan.place_block_externs(walk_unnamed)?;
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
        let sel = Selection::prepare(ast, rename, moved, retained_specializations, Some(&[]))?;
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
    fn place_block_externs(&mut self, walk_unnamed: bool) -> Result<(), DeclIdentityMoveError> {
        if self.moved.is_empty() || self.rename.from == self.rename.to {
            return Ok(());
        }
        let ast = self.ast;
        let mut placements = FxHashMap::default();
        for d in ast.decls.ids().filter(|&d| ast.is_block_scope_extern(d)) {
            let err = DeclIdentityMoveError::Unkeyable(d);
            let ns = kiln_abi::mangle::local_extern_ns(ast, d).ok_or(err)?;
            // Walk unnamed namespaces only for a stay that names one or
            // an entity first declared inside one.
            if !super::namespace_path_in(ast, ns, walk_unnamed)
                .is_some_and(|path| path.starts_with(self.rename.from))
            {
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
    /// Returns `Unkeyable` when the target has insufficient identity evidence,
    /// and `UndecidedQualifier` as [`Self::declaration_key`] does.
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
    /// Returns `Unkeyable` when the declaration lacks identity evidence, and
    /// `UndecidedQualifier` when the plan does not place a qualifier in it.
    pub fn declaration_key(&self, d: DeclId) -> Result<Box<[u8]>, DeclIdentityMoveError> {
        encode(self.ast, d, None, Some(self))
            .map_err(|why| DeclIdentityMoveError::unkeyable(d, why))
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
        self.check_specializations()
    }

    /// Refuses a merge that puts another function template beside the one of
    /// an explicit specialization. Which of them the edited unit chooses
    /// depends on deduction, partial ordering and the order of the
    /// declarations ([temp.deduct.decl]), so any other template counts. The
    /// lookup for the template of a specialization looks into the inline
    /// namespace set, and so does this check.
    fn check_specializations(&self) -> MoveResult<()> {
        let ast = self.ast;
        let kind = |d| ast.decls.get(d).kind();
        let mut specializations = Vec::new();
        for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
            if let Some((_, info)) = ast.spec_info(d)
                && info.kind == SpecKind::ExplicitSpecialization
                && kind(info.template) == DeclKind::FunctionTemplate
            {
                specializations.push((d, canonical_selection(ast, info.template)));
            }
        }
        if specializations.is_empty() {
            return Ok(());
        }
        let mut templates = FxHashMap::<DeclName, Vec<DeclId>>::default();
        let mut inline = FxHashSet::default();
        for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
            if kind(d) == DeclKind::FunctionTemplate && canonical_selection(ast, d) == d {
                templates.entry(ast.decls.get(d).name()).or_default().push(d);
            } else if ast.is_inline_namespace(d)
                && let Some(path) = namespace_path(ast, d)
            {
                inline.extend(self.renamed(&path));
                inline.insert(path);
            }
        }
        let moves = |d| self.is_moved(d).ok_or(DeclIdentityMoveError::Unkeyable(d));
        for (special, primary) in specializations {
            let Some(mut place) = self.landing(primary)? else { continue };
            // Written outside the namespace of its template, it finds the
            // template through the inline namespaces between.
            if ast.decls.lexical_ctx(special).map(|c| ast.first(c)) != home(ast, primary) {
                while inline.contains(&place) {
                    place.pop();
                }
            }
            let arrives = moves(primary)?;
            for &other in templates.get(&ast.decls.get(primary).name()).into_iter().flatten() {
                // Two that move together, or stay together, are together now.
                if moves(other)? == arrives {
                    continue;
                }
                let Some(mut found) = self.landing(other)? else { continue };
                while found != place && inline.contains(&found) {
                    found.pop();
                }
                if found != place {
                    continue;
                }
                let (incoming, existing) =
                    if arrives { (special, other) } else { (other, special) };
                return Err(DeclIdentityMoveError::DestinationCollision {
                    incoming,
                    existing,
                    kind: DestinationCollisionKind::SpecializationMayRebind { primary },
                });
            }
        }
        Ok(())
    }

    fn renamed(&self, path: &[&'a str]) -> Option<Vec<&'a str>> {
        let tail = path.strip_prefix(self.rename.from)?;
        Some(self.rename.to.iter().chain(tail).copied().collect())
    }

    /// The path of the namespace that the function template `d` is a member
    /// of after the move. `None` in a class or an unnamed namespace.
    fn landing(&self, d: DeclId) -> MoveResult<Option<Vec<&'a str>>> {
        let ast = self.ast;
        let Some(scope) = home(ast, d).filter(|&s| is_ns(ast.decls.get(s).kind())) else {
            return Ok(None);
        };
        let Some(path) = namespace_path(ast, scope) else { return Ok(None) };
        let moves = self.is_moved(d).ok_or(DeclIdentityMoveError::Unkeyable(d))?;
        Ok(Some(moves.then(|| self.renamed(&path)).flatten().unwrap_or(path)))
    }

    /// The members of each named namespace of the source.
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
            let in_source = *in_source.entry(parent).or_insert_with(|| {
                is_ns(ast.decls.get(parent).kind())
                    && namespace_path(ast, parent).is_some_and(|p| p.starts_with(self.rename.from))
            });
            if in_source {
                all.entry(parent).or_default().push(d);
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
        if ast.is_inline_namespace(d)
            && !ast.is_inline_namespace(scope)
            && !self.is_moved(scope).ok_or(DeclIdentityMoveError::Unkeyable(scope))?
        {
            return Err(DeclIdentityMoveError::DestinationInlineMismatch {
                incoming: d,
                existing: scope,
            });
        }
        for &m in all.get(&d).into_iter().flatten().rev() {
            // A member selected on its own is in the queue already. What an
            // unnamed namespace holds has no key.
            if !self.moved.contains(&m)
                && !ast.is_anonymous_namespace(m)
                && self.is_moved(m).ok_or(DeclIdentityMoveError::Unkeyable(m))?
            {
                incoming.push(m);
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

    /// The namespace at `path`, by the rule that a namespace definition
    /// follows in the edited unit ([namespace.def.general]): a member of the
    /// scope itself, else one of its inline namespace set. It never consults
    /// a using-directive. What moves away is no member any more.
    fn existing_namespace<'p>(
        &self,
        incoming: DeclId,
        path: impl Iterator<Item = &'p str>,
    ) -> MoveResult<Option<DeclId>> {
        let ast = self.ast;
        let mut scope = ast.tu;
        for part in path {
            let Some(name) = ast.symbols().get(part).map(DeclName::ident) else {
                return Ok(None);
            };
            let mut other = None;
            let mut inline = None;
            let mut next = None;
            for found in ast.lookup_local(scope, name).iter_ordinary() {
                let via = ast.shadow_using(found);
                let d = via.unwrap_or_else(|| canonical_selection(ast, found));
                let namespace = is_ns(ast.decls.get(d).kind());
                let direct = home(ast, d) == Some(scope);
                if direct && namespace {
                    // Some of its members can stay. The rest are skipped
                    // one by one.
                    next = Some(ast.first(d));
                    break;
                }
                let slot = if direct {
                    &mut other
                } else if namespace {
                    &mut inline
                } else {
                    continue;
                };
                if slot.is_none() && !self.is_moved(d).ok_or(DeclIdentityMoveError::Unkeyable(d))? {
                    *slot = Some(d);
                }
            }
            if let Some(next) = next {
                scope = next;
                continue;
            }
            return match (other, inline) {
                (Some(existing), _) => Err(DeclIdentityMoveError::DestinationCollision {
                    incoming,
                    existing,
                    kind: DestinationCollisionKind::Clash,
                }),
                (None, Some(existing)) => {
                    Err(DeclIdentityMoveError::DestinationAmbiguous { incoming, scope, existing })
                }
                (None, None) => Ok(None),
            };
        }
        Ok(Some(scope))
    }

    /// Whether the using-declaration `d` repeats one that stays in `group`.
    /// Both have that one key in the edited unit too, whatever they name.
    /// Lookup can miss the previous declaration entirely.
    fn repeats(&self, d: DeclId, group: &[DeclId]) -> MoveResult<bool> {
        let Ok(key) = self.declaration_key(d) else { return Ok(false) };
        for &other in group {
            if other != d
                && !self.is_moved(other).ok_or(DeclIdentityMoveError::Unkeyable(other))?
                && self.declaration_key(other).is_ok_and(|k| k == key)
            {
                return Ok(true);
            }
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
        if self.ast.decls.get(incoming).kind() == DeclKind::Using
            && let Some(first) = arrivals.first()
            && let Some(group) = index.by_name.get(&(scope, first.name))
            && self.repeats(incoming, group)?
        {
            return Ok(());
        }
        let mut worst = None;
        let mut candidates = FxHashMap::default();
        for a in &arrivals {
            if let std::collections::hash_map::Entry::Vacant(slot) = candidates.entry(a.name) {
                let existing = self.existing(scope, incoming, a.name, index)?;
                slot.insert(existing);
            }
            for b in &candidates[&a.name] {
                let Some(kind) = self.judge(a, b)? else { continue };
                // A pair that cannot stand together outranks one that merges.
                if worst.is_none()
                    || kind == DestinationCollisionKind::Clash
                        && worst.is_some_and(|(prior, _)| prior != kind)
                {
                    worst = Some((kind, b.introducer()));
                }
            }
        }
        worst.map_or(Ok(()), |(kind, existing)| {
            Err(DeclIdentityMoveError::DestinationCollision { incoming, existing, kind })
        })
    }

    /// The introductions of `name` that are members of `scope` itself. What
    /// it reaches through an inline or unnamed namespace or a using-directive
    /// has another key, or none. The local table adds hidden friends and
    /// declarations behind a module boundary to what qualified lookup sees.
    fn existing(
        &self,
        scope: DeclId,
        incoming: DeclId,
        name: DeclName,
        index: &Destinations,
    ) -> MoveResult<Vec<Introduction>> {
        let ast = self.ast;
        let local = ast.lookup_local(scope, name);
        let hidden = index.blocks.get(&(scope, name)).into_iter().flatten().copied();
        let source = home(ast, incoming);
        let mut out = Vec::new();
        let mut seen = FxHashSet::default();
        for candidate in local.iter().chain(hidden) {
            let entity = canonical_selection(ast, ast.strip_shadow(candidate));
            let introducer = ast.shadow_using(candidate).unwrap_or(entity);
            if home(ast, introducer) != Some(scope) || !seen.insert((entity, introducer)) {
                continue;
            }
            let moves = |d| self.is_moved(d).ok_or(DeclIdentityMoveError::Unkeyable(d));
            // What moves away is not there. What moves from the scope of
            // `incoming` coexisted with it already.
            if moves(introducer)? || home(ast, entity) == source && moves(entity)? {
                continue;
            }
            out.push(Introduction::new(ast, candidate)?);
        }
        Ok(out)
    }

    /// What keeps `a` and `b` from standing in one namespace as two
    /// entities. `None` where they can, or where that is in doubt.
    fn judge(
        &self,
        a: &Introduction,
        b: &Introduction,
    ) -> MoveResult<Option<DestinationCollisionKind>> {
        use Bound::{Callable, NamespaceName, Other, Tag, TypedefName, Value};
        use DestinationCollisionKind::{Clash, OneEntity};
        if a.entity == b.entity {
            return Ok(None);
        }
        let ast = self.ast;
        let direct = a.via.is_none() && b.via.is_none();
        let ty = |d| ast.decls.get(d).ty().map(|t| ast.types.canonical(t));
        let names_tag = |alias: &Introduction, tag: &Introduction| {
            ty(alias.entity)
                .and_then(|t| ast.types.as_record(t).or_else(|| ast.types.as_enum(t)))
                .is_some_and(|d| canonical_selection(ast, d) == tag.entity)
        };
        Ok(match (a.class, b.class) {
            (Callable, Callable) if !self.same_signature(a, b)? => None,
            (Tag, Callable | Value) | (Callable | Value, Tag) => None,
            (TypedefName, TypedefName) if ty(a.entity) == ty(b.entity) => {
                // A using-declaration has a key of its own.
                direct.then_some(OneEntity(MergedEntity::TypedefName))
            }
            (TypedefName, Tag) if names_tag(a, b) => None,
            (Tag, TypedefName) if names_tag(b, a) => None,
            (NamespaceName, NamespaceName)
                if ast.resolve_alias(a.entity) == ast.resolve_alias(b.entity) =>
            {
                Some(OneEntity(MergedEntity::NamespaceAlias))
            }
            (Callable, Callable) | (Value, Value) | (Tag, Tag) | (Other, Other) if direct => {
                Some(self.redeclared(a.entity, b.entity).map_or(Clash, OneEntity))
            }
            (
                Other | Tag | Value | Callable | NamespaceName | TypedefName,
                Other | Tag | Value | Callable | NamespaceName | TypedefName,
            ) => Some(Clash),
        })
    }

    /// What two members of one kind and name become when the edited unit
    /// takes the second as a redeclaration of the first ([basic.link]).
    /// `None` when they are known to disagree. A repeated default argument
    /// and an attribute are not compared.
    fn redeclared(&self, a: DeclId, b: DeclId) -> Option<MergedEntity> {
        use DeclKind as K;
        let ast = self.ast;
        let kind = ast.decls.get(a).kind();
        if ast.decls.get(b).kind() != kind {
            return None;
        }
        // The key has the template head. Two functions have been compared
        // with theirs, and a friend's key can name its owner as well.
        if kind != K::FunctionTemplate
            && matches!(kind, K::ClassTemplate | K::VarTemplate | K::TypeAliasTemplate)
            && let (Ok(x), Ok(y)) = (self.declaration_key(a), self.declaration_key(b))
            && x != y
        {
            return None;
        }
        let pattern = |d| ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
        let (first, second) = (pattern(a.min(b)), pattern(a.max(b)));
        if kind != K::TypeAliasTemplate && defined(ast, first) && defined(ast, second) {
            return None;
        }
        // `static` cannot follow a declaration with external linkage.
        let internal = |d| ast.formal_linkage(d) == Linkage::Internal;
        let agree = || types_agree(ast, first, second) && (internal(first) || !internal(second));
        let (agree, entity) = match kind {
            K::Function | K::FunctionTemplate => {
                let spec = |d| ast.decls.function(d).map(|f| f.spec);
                let constant = |d| spec(d).map(kiln_ast::decl::FnSpec::constexpr_kind);
                // [dcl.fct.def.delete] Only a first declaration is deleted.
                let deleted = spec(second).is_some_and(kiln_ast::decl::FnSpec::is_deleted);
                // [dcl.link] A later declaration cannot add C linkage.
                let adds_c = ast.is_extern_c(second) && !ast.is_extern_c(first);
                let same = !deleted && !adds_c && constant(first) == constant(second);
                (agree() && same, MergedEntity::Function)
            }
            K::Var | K::VarTemplate => (agree(), MergedEntity::Variable),
            K::CXXRecord | K::ClassTemplate => {
                let union = |d| ast.decls.record(d).map(|r| r.tag == TagKind::Union);
                (union(first) == union(second), MergedEntity::ClassOrEnum)
            }
            K::Enum => {
                let ty = |d| ast.decls.enumeration(d)?.int_type.map(|t| ast.types.canonical(t));
                let scoped = ast.is_scoped_enum(first) == ast.is_scoped_enum(second);
                (scoped && ty(first) == ty(second), MergedEntity::ClassOrEnum)
            }
            K::TypeAliasTemplate => (types_agree(ast, first, second), MergedEntity::TypedefName),
            _ => return None,
        };
        agree.then_some(entity)
    }

    /// Whether two functions or function templates meet. A template and a
    /// function never do ([basic.scope.scope]). A signature that cannot be
    /// written belongs to a declaration without a key, which no other key
    /// can equal. Only two such functions with the same parameter types are
    /// taken as one. Friends that two class templates define stay two
    /// declarations, and their keys name the templates.
    fn same_signature(&self, a: &Introduction, b: &Introduction) -> MoveResult<bool> {
        let ast = self.ast;
        let template = |d| ast.decls.get(d).kind() == DeclKind::FunctionTemplate;
        if template(a.entity) != template(b.entity) {
            return Ok(false);
        }
        let owner = |d: DeclId| {
            template_friend_owner(ast, ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d))
        };
        if let (Some(x), Some(y)) = (owner(a.entity), owner(b.entity))
            && x != y
        {
            return Ok(false);
        }
        match (a.signature(self)?, b.signature(self)?) {
            (Some(x), Some(y)) => Ok(x == y),
            (None, None) if !template(a.entity) => {
                let params = |d| {
                    let ty = ast.types.canonical(ast.decls.get(d).ty()?);
                    let TypeView::Function(proto) = ast.types.view(ty.ty()) else { return None };
                    Some((proto.info().variadic(), ast.types.params(&proto)))
                };
                Ok(params(a.entity) == params(b.entity))
            }
            _ => Ok(false),
        }
    }
}

/// Whether two declarations of one entity can have these types. An array
/// can get its bound from the other one. A placeholder agrees with a type
/// only where that can come from a definition: the redeclaration has to be
/// written with the same placeholder ([dcl.spec.auto.general]).
fn types_agree(ast: &Ast, x: DeclId, y: DeclId) -> bool {
    let ty = |d| ast.decls.get(d).ty().map(|t| ast.types.canonical(t));
    let (Some(a), Some(b)) = (ty(x), ty(y)) else { return false };
    let undeduced = |t: QualType| ast.types.flags(t.ty()).intersects(TypeFlags::UNDEDUCED);
    let unbounded = |t: QualType| matches!(ast.types.view(t.ty()), TypeView::IncompleteArray(_));
    a == b
        || undeduced(a) && !undeduced(b) && defined(ast, y)
        || undeduced(b) && !undeduced(a) && defined(ast, x)
        || (unbounded(a) || unbounded(b))
            && ast.types.element(a).is_some()
            && ast.types.element(a) == ast.types.element(b)
}

fn defined(ast: &Ast, d: DeclId) -> bool {
    if ast.decls.get(d).kind() == DeclKind::Var {
        ast.redecls_of(d).any(|r| ast.is_var_definition(r))
    } else {
        // A friend's instantiation gets its body when it is used.
        ast.definition(d).is_some()
            || ast.instantiated_from(d).is_some_and(|p| ast.definition(p).is_some())
    }
}

type MoveResult<T> = Result<T, DeclIdentityMoveError>;

#[derive(Default)]
struct Destinations {
    blocks: BlockExterns,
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

fn home(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let mut parent = identity_parent(ast, d)?;
    if ast.decls.get(d).kind() == DeclKind::EnumConstant && !ast.is_scoped_enum(parent) {
        parent = identity_parent(ast, parent)?;
    }
    Some(ast.first(parent))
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
    signature: std::cell::OnceCell<Option<Box<[u8]>>>,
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

    /// `None` when the signature cannot be written, as with a type that is
    /// local to a function.
    fn signature(&self, plan: &DeclIdentityMove<'_>) -> MoveResult<Option<&[u8]>> {
        if self.signature.get().is_none() {
            let shape = encode_overload_signature(plan.ast, self.entity, plan)?;
            return Ok(self.signature.get_or_init(|| shape).as_deref());
        }
        Ok(self.signature.get().and_then(Option::as_deref))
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

/// The names that `d` puts into its namespace.
fn introductions(ast: &Ast, d: DeclId) -> MoveResult<Vec<Introduction>> {
    use DeclKind as K;
    let mut out = Vec::new();
    let mut add = |found| -> MoveResult<()> {
        if !ast.decls.get(found).name().is_empty() {
            out.push(Introduction::new(ast, found)?);
        }
        Ok(())
    };
    match ast.decls.get(d).kind() {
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
        | K::VarTemplatePartialSpecialization
        | K::ImplicitConceptSpecialization
        | K::RequiresExprBody
        | K::LifetimeExtendedTemporary
        | K::TemplateParamObject
        | K::ContractResultName => {}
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
        | K::Label => return Err(DeclIdentityMoveError::Unkeyable(d)),
    }
    Ok(out)
}

type NamespaceMembers = FxHashMap<DeclId, Vec<DeclId>>;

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
