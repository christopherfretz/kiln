//! Selective namespace placement for cross-parse declaration identities.

use std::cell::OnceCell;
use std::fmt;

use kiln_ast::decl::{DeclKind, FriendKind, PayloadClass};
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::linkage::LanguageLinkage;
use kiln_ast::lookup::{
    LookupEdgeProvider, LookupKind, NsLookupEntry, NsLookupResult, is_type_kind,
};
use kiln_ast::names::DeclName;
use kiln_ast::types::{Nns, TypeView};
use kiln_ast::{Ast, DeclId, NnsId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{ExpansionKind, Loc, SourceManager};

use super::super::MAX_DEPTH;
use super::{
    IdentityTarget, NamespaceRename, decl_identity_target, encode, encode_overload_signature,
    identity_parent, namespace_path, valid_rename,
};

/// A block declaration can occupy an identity without introducing a
/// binding into its target namespace. Index those names for this check only.
type BlockExterns = FxHashMap<(DeclId, DeclName), Vec<DeclId>>;

/// What the first name that a moved using-declaration writes finds from its
/// new place, compared with what it found before.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FirstName {
    /// The declaration it named, declared before the using-declaration.
    Same,
    /// This one instead of it, or beside it.
    Other(DeclId),
    /// Nothing, or no answer that is certain.
    Unknown,
}

/// The first name that a using-declaration writes with identifiers and `::`.
enum Written {
    /// `::`, which every place reads alike.
    Global,
    /// A name for this declaration.
    Name(DeclId),
    /// The operand of `using enum` without a qualifier.
    Enumeration(DeclName),
    /// Anything else is written, and can name more in the destination.
    Unreadable,
}

/// The namespaces whose members one level of unqualified lookup sees, each
/// with the placement that its members must have to be seen there.
type Level = Vec<(DeclId, Option<bool>)>;

/// Why an identity could not be matched under a selective namespace move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclIdentityMoveError {
    /// The rule does not specify two nonempty namespace paths.
    InvalidNamespacePath,
    /// This declaration cannot be selected in the source namespace.
    InvalidSelection(DeclId),
    /// Only specializations can override inherited placement.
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
    },
    /// The destination already contains a competing entity.
    DestinationCollision {
        /// Declaration proposed for the destination.
        incoming: DeclId,
        /// Declaration already occupying the corresponding identity.
        existing: DeclId,
    },
    /// The identity, or a competing destination declaration, cannot be encoded.
    Unkeyable(DeclId),
}

/// A partial namespace correspondence prepared against a pre-edit parse.
///
/// The inputs name declarations in this parse. Selecting a namespace moves
/// its entire subtree. Selecting an entity moves all its redeclarations,
/// nested declarations and specializations. A listed retained specialization
/// and its members keep their original placement. Independently named
/// entities in signatures and template arguments use their own placement.
pub struct DeclIdentityMove<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    pub(super) rename: NamespaceRename<'a>,
    moved: FxHashSet<DeclId>,
    retained: FxHashSet<DeclId>,
    block_stays: FxHashSet<DeclId>,
    /// Where the text calls a macro, in order.
    macro_calls: OnceCell<Vec<Loc>>,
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
            sel.moved.insert(id);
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
        let sel = Selection::prepare(ast, rename, moved, retained_specializations)?;
        for &d in moved {
            let id = canonical_selection(ast, d);
            if sel.staying_specialization_owner(id)?.is_some() {
                return Err(DeclIdentityMoveError::SpecializationWithoutTemplate(id));
            }
        }
        let mut plan = Self {
            ast,
            sm,
            rename,
            moved: sel.moved,
            retained: sel.retained,
            block_stays: FxHashSet::default(),
            macro_calls: OnceCell::new(),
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

    /// The introduction that [`Self::declaration_key`] encodes for a name
    /// found as `found` in the edited text. A using-declaration for a member
    /// of the namespace it is in, or of an inline namespace of that one at
    /// any depth, adds no route: whether lookup finds the member or its
    /// shadow depends only on which was declared before the use. A target
    /// that lookup reaches there only through a using-directive is no such
    /// member: the using-declaration hides what else the directive brings.
    pub fn introduction(&self, found: DeclId) -> DeclId {
        introduction(self.ast, found, |d, ns| self.namespace_path_for(d, ns))
    }

    /// [`Self::introduction`] in a parse where nothing moves. A
    /// namespace-wide rename changes no answer: it makes one namespace of two
    /// only at its destination, whose own declarations have no key under it.
    pub fn introduction_in(ast: &Ast, found: DeclId) -> DeclId {
        introduction(ast, found, |_, _| None)
    }

    // The path by which the edited text names namespace `ns` for its member
    // `d`: under the destination if `d` moves. `None` for a path with an
    // unnamed namespace and for an undecided placement.
    fn namespace_path_for(&self, d: DeclId, ns: DeclId) -> Option<Vec<&'a str>> {
        let mut path = namespace_path(self.ast, ns)?;
        if self.is_moved(d)? && path.starts_with(self.rename.from) {
            path.splice(..self.rename.from.len(), self.rename.to.iter().copied());
        }
        Some(path)
    }

    fn validate_destinations(&self) -> Result<(), DeclIdentityMoveError> {
        if self.moved.is_empty() || self.rename.from == self.rename.to {
            return Ok(());
        }
        let ast = self.ast;
        let mut incoming = Vec::new();
        let mut nested = Vec::new();
        let mut blocks = BlockExterns::default();
        for d in ast.decls.ids() {
            if let Some(ns) = kiln_abi::mangle::local_extern_ns(ast, d) {
                blocks.entry((ast.first(ns), ast.decls.get(d).name())).or_default().push(d);
            }
            if matches!(ast.decls.get(d).kind(), DeclKind::Using | DeclKind::UsingEnum)
                && !self.moved.contains(&d)
                && self.is_moved(d) == Some(true)
                && ast.semantic_parent(d).is_some_and(|p| is_ns(ast.decls.get(p).kind()))
            {
                nested.push(d);
            }
            // A selected namespace must land at an unoccupied path. Its
            // descendants then cannot compete with a pre-image name there.
            // A defined friend can instead land beside its selected class.
            if !namespace_level(self.ast, d)
                || canonical_selection(ast, d) != d
                || ast.spec_info(d).is_some()
                || ast.partial_spec_info(d).is_some()
            {
                continue;
            }
            if !self.moved.contains(&d) {
                let Some(owner) = defined_friend_owner(ast, d) else { continue };
                if !self.is_moved(owner).ok_or(DeclIdentityMoveError::Unkeyable(d))? {
                    continue;
                }
            }
            incoming.push(d);
        }
        for d in incoming {
            self.check_destination(d, &blocks)?;
        }
        for d in nested {
            self.check_first_name(d)?;
        }
        Ok(())
    }

    fn check_destination(
        &self,
        d: DeclId,
        blocks: &BlockExterns,
    ) -> Result<(), DeclIdentityMoveError> {
        let ast = self.ast;
        let kind = ast.decls.get(d).kind();
        let effective = self.destination_path(d).ok_or(DeclIdentityMoveError::Unkeyable(d))?;
        let effective = effective.iter().copied();
        if kind == DeclKind::Namespace {
            if let Some(existing) = self.existing_namespace(d, effective)? {
                return Err(DeclIdentityMoveError::DestinationCollision { incoming: d, existing });
            }
        } else if let Some(scope) = self.existing_namespace(d, effective)? {
            self.check_destination_name(d, scope, blocks)?;
        }
        if matches!(kind, DeclKind::Using | DeclKind::UsingEnum) {
            self.check_first_name(d)?;
        }
        Ok(())
    }

    // The path of the namespace that the edited text has moved `d` in.
    fn destination_path(&self, d: DeclId) -> Option<Vec<&'a str>> {
        let path = namespace_path(self.ast, self.ast.enclosing_namespace_by_ctx(d))?;
        let tail = path.strip_prefix(self.rename.from)?;
        Some(self.rename.to.iter().chain(tail).copied().collect())
    }

    fn existing_namespace<'p>(
        &self,
        incoming: DeclId,
        path: impl Iterator<Item = &'p str>,
    ) -> Result<Option<DeclId>, DeclIdentityMoveError> {
        let ast = self.ast;
        let mut scope = ast.tu;
        for part in path {
            match ast.lookup_ns_qualified_name(scope, part, LookupKind::All) {
                NsLookupResult::NotFound => return Ok(None),
                NsLookupResult::Found(v) if v.len() == 1 => {
                    let d = v[0].decl;
                    if ast.decls.get(d).kind() != DeclKind::Namespace {
                        return Err(DeclIdentityMoveError::DestinationCollision {
                            incoming,
                            existing: d,
                        });
                    }
                    if ast.semantic_parent(d).map(|parent| ast.first(parent)) != Some(scope) {
                        return Err(DeclIdentityMoveError::DestinationAmbiguous {
                            incoming,
                            scope,
                        });
                    }
                    scope = ast.first(d);
                }
                NsLookupResult::Ambiguous(_) | NsLookupResult::Found(_) => {
                    return Err(DeclIdentityMoveError::DestinationAmbiguous { incoming, scope });
                }
            }
        }
        Ok(Some(scope))
    }

    // What a using-declaration introduces competes under the name and
    // kind of each target ([namespace.udecl]/1, [enum.udecl]/3): compare
    // target by target, never the using-declaration itself.
    fn check_destination_name(
        &self,
        incoming: DeclId,
        scope: DeclId,
        blocks: &BlockExterns,
    ) -> Result<(), DeclIdentityMoveError> {
        let ast = self.ast;
        let mut introduced: Vec<(DeclName, Vec<DeclId>)> = Vec::new();
        for shadow in ast.using_shadows(incoming) {
            let name = ast.decls.get(shadow).name();
            let target = canonical_selection(ast, ast.strip_shadow(shadow));
            match introduced.iter_mut().find(|(n, _)| *n == name) {
                Some((_, targets)) => targets.push(target),
                None => introduced.push((name, vec![target])),
            }
        }
        let node = ast.decls.get(incoming);
        if node.kind() == DeclKind::UsingEnum {
            self.check_enumeration_name(incoming, scope, &introduced)?;
        } else if introduced.is_empty() {
            introduced.push((node.name(), vec![incoming]));
        }
        for (name, targets) in introduced {
            self.check_introduced_name(incoming, name, &targets, scope, blocks)?;
        }
        Ok(())
    }

    fn check_first_name(&self, u: DeclId) -> Result<(), DeclIdentityMoveError> {
        match self.first_name(u) {
            FirstName::Other(existing) => {
                Err(DeclIdentityMoveError::DestinationCollision { incoming: u, existing })
            }
            FirstName::Same | FirstName::Unknown => Ok(()),
        }
    }

    // Look up the first name that using-declaration `u` writes from its new
    // place ([basic.lookup.unqual]): among what the destination and the
    // namespaces around it have before `u`, and what moves there with it.
    fn first_name(&self, u: DeclId) -> FirstName {
        let ast = self.ast;
        let from = self.rename.from.len();
        let to = self.rename.to.len();
        let mut source: Vec<_> = enclosing(ast, ast.enclosing_namespace_by_ctx(u)).collect();
        source.reverse();
        let leaves = source.get(from).is_none_or(|&ns| self.is_named_by_old_place(u, ns));
        let (first, name, kind) = match self.written_first(u) {
            Written::Global if leaves => return FirstName::Unknown,
            Written::Global => return FirstName::Same,
            Written::Unreadable => return FirstName::Unknown,
            Written::Name(d) => (d, ast.decls.get(d).name(), LookupKind::Nested),
            Written::Enumeration(name) => {
                let levels: Vec<Level> = source.iter().map(|&ns| vec![(ns, None)]).collect();
                let found = self.nearest(u, name, LookupKind::All, &levels);
                let [(first, _)] = found[..] else { return FirstName::Unknown };
                (first, name, LookupKind::All)
            }
        };
        let Some(path) = self.destination_path(u) else { return FirstName::Unknown };
        let level = |depth: usize| {
            let there = self.existing_namespace(u, path.iter().copied().take(depth));
            let there = there.ok().flatten().map(|ns| (ns, Some(false)));
            let along = depth.checked_sub(to).and_then(|below| source.get(from + below));
            there.into_iter().chain(along.map(|&ns| (ns, Some(true)))).collect()
        };
        let levels: Vec<Level> = (0..=path.len()).map(level).collect();
        let found = self.nearest(u, name, kind, &levels);
        let first = written_entity(ast, first);
        if let Some(&(other, _)) = found.iter().find(|(d, _)| *d != first) {
            FirstName::Other(other)
        } else if !leaves && found.iter().any(|&(_, before)| before) {
            FirstName::Same
        } else {
            FirstName::Unknown
        }
    }

    // Whether the qualifier of using-declaration `u` names `source`, the
    // namespace that is left, or one that has its members too because it is
    // inline. What moves is not found by that name any more.
    fn is_named_by_old_place(&self, u: DeclId, source: DeclId) -> bool {
        let ast = self.ast;
        let outer = |ns| ast.semantic_parent(ns).map(|p| ast.first(p));
        let around: Vec<_> = std::iter::successors(Some(ast.first(source)), |&ns| {
            outer(ns).filter(|_| ast.is_inline_namespace(ns))
        })
        .collect();
        std::iter::successors(ast.decl_qualifier(u), |&nns| ast.types.nns_prefix(nns)).any(|nns| {
            match ast.types.nns_view(nns) {
                Nns::Global => around.contains(&ast.first(ast.tu)),
                Nns::Namespace { ns, .. } => around.contains(&ast.first(ns)),
                _ => false,
            }
        })
    }

    fn written_first(&self, u: DeclId) -> Written {
        let ast = self.ast;
        let Some(last) = self.plain_name(u) else { return Written::Unreadable };
        let Some(mut first) = ast.decl_qualifier(u) else {
            let name = ast.symbols().get(last).map(DeclName::ident);
            return name.map_or(Written::Unreadable, Written::Enumeration);
        };
        while let Some(prefix) = ast.types.nns_prefix(first) {
            first = prefix;
        }
        match ast.types.nns_view(first) {
            Nns::Global => Written::Global,
            Nns::Namespace { ns, .. } => Written::Name(ns),
            Nns::NamespaceAlias { alias, .. } => Written::Name(alias),
            Nns::Type { ty, .. } => match ast.types.view(ty.ty()) {
                TypeView::Typedef { decl, .. } => Written::Name(decl),
                TypeView::Record(d) | TypeView::Enum(d) => Written::Name(d),
                _ => Written::Unreadable,
            },
            _ => Written::Unreadable,
        }
    }

    // The last name in the text of using-declaration `u` if nothing but
    // identifiers and `::` is written there. Only the first of those is looked
    // up from the place of `u`. Template arguments, `decltype` or a splice name
    // more, and the stored qualifier does not always show them. So does what
    // a macro can stand for. A comment is not read either.
    fn plain_name(&self, u: DeclId) -> Option<&'a str> {
        let node = self.ast.decls.get(u);
        let loc = node.loc();
        let (file, at) = self.sm.offset_of(loc).filter(|_| loc.is_file())?;
        let (before, after) = self.sm.text(file).split_at_checked(at as usize)?;
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let rest = after.trim_start_matches(is_word);
        if node.kind() == DeclKind::UsingEnum && !rest.trim_start().starts_with(';') {
            return None;
        }
        let mut start = before;
        loop {
            start = start.trim_end_matches(|c: char| c.is_whitespace() || c == ':');
            let next = start.trim_end_matches(is_word);
            match &start[next.len()..] {
                "using" | "enum" | "typename" => break,
                "" if start.ends_with(',') => break,
                "" | "template" => return None,
                _ => start = next,
            }
        }
        // Where the declaration seems to start can be in a line comment.
        let mut lines = start.rsplit('\n');
        let commented = lines.next().is_some_and(|line| line.contains("//"));
        let continued = lines.next().is_some_and(|line| line.trim_end().ends_with(['\\', '/']));
        if commented || continued {
            return None;
        }
        let calls = self.macro_calls.get_or_init(|| {
            let entries = self.sm.expansion_entries(0);
            let mut calls: Vec<_> = entries
                .filter_map(|entry| match entry.info.kind {
                    ExpansionKind::Macro { name } => Some(name.lo).filter(|lo| lo.is_file()),
                    _ => None,
                })
                .collect();
            calls.sort_unstable();
            calls
        });
        let last_call = calls[..calls.partition_point(|&call| call < loc)].last();
        let distance = last_call.and_then(|&call| self.sm.same_entry_distance(call, loc));
        let is_expanded = distance.is_some_and(|d| d as usize <= before.len() - start.len());
        (!is_expanded).then(|| &after[..after.len() - rest.len()])
    }

    // What `name` finds from the innermost of `levels`, and whether each is
    // certain to be declared before `u`. What is certain to come after `u`
    // is not found. A using-directive puts what it brings at the innermost
    // level around the nominated namespace ([namespace.udir]/2). The lookup
    // tables do not say where a directive stands: that is never certain.
    fn nearest(
        &self,
        u: DeclId,
        name: DeclName,
        kind: LookupKind,
        levels: &[Level],
    ) -> Vec<(DeclId, bool)> {
        let ast = self.ast;
        let mut found: Vec<Vec<(DeclId, bool)>> = vec![Vec::new(); levels.len()];
        for (depth, level) in levels.iter().enumerate() {
            for &(ns, moves) in level {
                for d in lookup_in(ast, &Members(ast), ns, name, kind) {
                    let entity = written_entity(ast, d.decl);
                    let orders: Vec<_> = ast
                        .local_ordinary(ns, name)
                        .filter(|&r| written_entity(ast, r) == entity)
                        .filter(|&r| moves.is_none() || self.is_moved(r) != moves.map(|m| !m))
                        .map(|r| self.is_moved(r).and_then(|_| self.is_before(r, u)))
                        .filter(|&before| before != Some(false))
                        .collect();
                    if !orders.is_empty() {
                        found[depth].push((entity, orders.contains(&Some(true))));
                    }
                }
                for d in lookup_in(ast, &Nominated(ast, ns), ns, name, kind) {
                    let around: Vec<_> =
                        enclosing(ast, ast.enclosing_namespace_by_ctx(d.found)).collect();
                    let at = levels[..=depth]
                        .iter()
                        .rposition(|level| level.iter().any(|(ns, _)| around.contains(ns)));
                    found[at.unwrap_or(0)].push((written_entity(ast, d.decl), false));
                }
            }
        }
        found.into_iter().rev().find(|at| !at.is_empty()).unwrap_or_default()
    }

    // Whether `d` was declared before `u`. `None` if their positions do not
    // say: in one macro expansion, or in another unit.
    fn is_before(&self, d: DeclId, u: DeclId) -> Option<bool> {
        let ast = self.ast;
        let unit = |d| ast.modules.owner(d).unit;
        let at = |d| ast.decls.get(d).loc();
        let known = |a, b| unit(a) == unit(b) && is_before_in_tu(self.sm, at(a), at(b));
        if ast.redecls_of(d).any(|r| known(r, u)) {
            return Some(true);
        }
        ast.redecls_of(d).all(|r| known(u, r)).then_some(false)
    }

    // The edit can put using-declaration `u` after whatever the namespace
    // it names has under `name` now. It still introduces its targets there
    // only if that is them and distinct overloads beside them. Anything else
    // hides a target, or conflicts with it.
    fn check_named_namespace(
        &self,
        u: DeclId,
        name: DeclName,
        targets: &[DeclId],
    ) -> Result<(), DeclIdentityMoveError> {
        let ast = self.ast;
        let Some(ns) = ast.using_qualifier(u).and_then(|nns| named_namespace(ast, nns)) else {
            return Ok(());
        };
        let ambiguity = DeclIdentityMoveError::DestinationAmbiguous { incoming: u, scope: ns };
        let now: Vec<_> = match ast.lookup_ns_qualified(ns, name, LookupKind::All) {
            NsLookupResult::NotFound => return Ok(()),
            NsLookupResult::Found(v) => {
                v.iter().map(|e| canonical_selection(ast, ast.strip_shadow(e.decl))).collect()
            }
            NsLookupResult::Ambiguous(_) => return Err(ambiguity),
        };
        let gained: Vec<_> = now.iter().copied().filter(|d| !targets.contains(d)).collect();
        let Some(&first) = gained.first() else { return Ok(()) };
        let collision =
            |existing| DeclIdentityMoveError::DestinationCollision { incoming: u, existing };
        if !gained.iter().chain(targets).all(|&d| overloadable(ast, d))
            || !targets.iter().all(|d| now.contains(d))
        {
            return Err(collision(first));
        }
        let shape = |&d: &DeclId| encode_overload_signature(ast, d, self, ambiguity);
        let shapes = targets.iter().map(shape).collect::<Result<Vec<_>, _>>()?;
        for d in &gained {
            if shapes.contains(&shape(d)?) {
                return Err(collision(*d));
            }
        }
        Ok(())
    }

    // Whether `scope` has `target` as a member before using-declaration `u`:
    // declared there or named by a using-declaration, not found through a
    // using-directive. Then the moved one adds nothing to any lookup.
    fn is_member_before(&self, u: DeclId, scope: DeclId, name: DeclName, target: DeclId) -> bool {
        let ast = self.ast;
        let is_target = |d| canonical_selection(ast, ast.strip_shadow(d)) == target;
        lookup_in(ast, ast, scope, name, LookupKind::All).iter().any(|e| is_target(e.decl))
            && ast
                .local_ordinary(scope, name)
                .any(|d| is_target(d) && self.is_before(d, u) == Some(true))
    }

    // A `using enum` where the destination has something under the name of the
    // enumeration. Only one that still names it and adds no enumerator is
    // accepted ([enum.udecl]/1).
    fn check_enumeration_name(
        &self,
        u: DeclId,
        scope: DeclId,
        introduced: &[(DeclName, Vec<DeclId>)],
    ) -> Result<(), DeclIdentityMoveError> {
        let ast = self.ast;
        let entity = |d| canonical_selection(ast, ast.strip_shadow(d));
        let collision =
            |existing| DeclIdentityMoveError::DestinationCollision { incoming: u, existing };
        let node = ast.decls.get(u);
        let found = match ast.lookup_ns_qualified(scope, node.name(), LookupKind::All) {
            NsLookupResult::NotFound => return Ok(()),
            NsLookupResult::Found(v) => v,
            NsLookupResult::Ambiguous(_) => {
                return Err(DeclIdentityMoveError::DestinationAmbiguous { incoming: u, scope });
            }
        };
        let known = |(name, targets): &(DeclName, Vec<DeclId>)| {
            targets.iter().all(|&t| self.is_member_before(u, scope, *name, t))
        };
        if self.first_name(u) != FirstName::Same || !introduced.iter().all(known) {
            return found.first().map_or(Ok(()), |e| Err(collision(entity(e.decl))));
        }
        let ns = ast.decl_qualifier(u).and_then(|nns| named_namespace(ast, nns));
        if ns != Some(scope) {
            return Ok(());
        }
        let named = ast.using_target(u).map(|d| canonical_selection(ast, d));
        let aliased = |d| canonical_selection(ast, self.target(d).unwrap_or(d));
        let other =
            |&d: &DeclId| is_type_kind(ast.decls.get(d).kind()) && Some(aliased(d)) != named;
        let other = found.iter().map(|e| entity(e.decl)).find(other);
        other.map_or(Ok(()), |d| Err(collision(d)))
    }

    // Where the destination has a target by a declaration of its own, later
    // uses of the name find that or the moved using-declaration. Both must
    // have one identity, or the query could not say which.
    fn check_introductions(
        &self,
        incoming: DeclId,
        name: DeclName,
        found: &[NsLookupEntry],
        scope: DeclId,
    ) -> Result<(), DeclIdentityMoveError> {
        let ast = self.ast;
        if ast.decls.get(incoming).kind() != DeclKind::Using {
            return Ok(());
        }
        let entity = |d| canonical_selection(ast, ast.strip_shadow(d));
        for shadow in ast.using_shadows(incoming).filter(|&s| ast.decls.get(s).name() == name) {
            let target = entity(shadow);
            let own = |e: &&NsLookupEntry| {
                entity(e.decl) == target && around(ast, e.found).any(|ns| ns == scope)
            };
            for entry in found.iter().filter(own) {
                let (new, old) = (self.introduction(shadow), self.introduction(entry.found));
                if new != old && self.declaration_key(new).ok() != self.declaration_key(old).ok() {
                    return Err(DeclIdentityMoveError::DestinationCollision {
                        incoming,
                        existing: canonical_selection(ast, target),
                    });
                }
            }
        }
        Ok(())
    }

    fn check_introduced_name(
        &self,
        incoming: DeclId,
        name: DeclName,
        targets: &[DeclId],
        scope: DeclId,
        blocks: &BlockExterns,
    ) -> Result<(), DeclIdentityMoveError> {
        let ast = self.ast;
        let ambiguity = DeclIdentityMoveError::DestinationAmbiguous { incoming, scope };
        let found = match ast.lookup_ns_qualified(scope, name, LookupKind::All) {
            NsLookupResult::NotFound => Vec::new(),
            NsLookupResult::Found(v) => v,
            // An enumerator hides what only using-directives bring.
            NsLookupResult::Ambiguous(v)
                if ast.decls.get(incoming).kind() == DeclKind::UsingEnum
                    && !v.iter().any(|e| around(ast, e.found).any(|ns| ns == scope)) =>
            {
                Vec::new()
            }
            NsLookupResult::Ambiguous(_) => return Err(ambiguity),
        };
        let entity = |d| canonical_selection(ast, ast.strip_shadow(d));
        self.check_introductions(incoming, name, &found, scope)?;
        // Hidden friends and module-invisible declarations in the direct
        // scope can occupy an identity even when qualified lookup omits them.
        let local = ast.lookup_local(scope, name);
        let hidden = blocks.get(&(scope, name)).into_iter().flatten().copied();
        let candidates = found.into_iter().map(|entry| entry.decl).chain(local.iter());
        let mut seen = FxHashSet::default();
        let candidates: Vec<_> =
            candidates.chain(hidden).map(entity).filter(|&d| seen.insert(d)).collect();
        if candidates.is_empty() {
            return Ok(());
        }
        self.check_named_namespace(incoming, name, targets)?;
        let collision =
            |existing| DeclIdentityMoveError::DestinationCollision { incoming, existing };
        let kind = ast.decls.get(incoming).kind();
        if matches!(kind, DeclKind::Using | DeclKind::UsingEnum) {
            // A call through either namespace would choose among the targets
            // and what else is there after the move: only a target is exempt,
            // and only if the using-declaration still names it and adds nothing.
            let new = |&t: &DeclId| {
                kind == DeclKind::Using && !self.is_member_before(incoming, scope, name, t)
            };
            let other = candidates.into_iter().find(|d| !targets.contains(d));
            let other = other.or_else(|| targets.iter().copied().find(new));
            let other = other.or_else(|| {
                let same = kind != DeclKind::Using || self.first_name(incoming) == FirstName::Same;
                targets.first().copied().filter(|_| !same)
            });
            return other.map_or(Ok(()), |existing| Err(collision(existing)));
        }
        let mut incoming_shape = None;
        for existing in candidates {
            if existing == incoming {
                continue;
            }
            if !overloadable(ast, existing) || !overloadable(ast, incoming) {
                return Err(collision(existing));
            }
            if identity_parent(ast, existing).map(|parent| ast.first(parent)) != Some(scope) {
                return Err(ambiguity);
            }
            let existing_shape = encode_overload_signature(ast, existing, self, ambiguity)?;
            if incoming_shape.is_none() {
                incoming_shape = Some(encode_overload_signature(ast, incoming, self, ambiguity)?);
            }
            if incoming_shape.as_ref() == Some(&existing_shape) {
                return Err(collision(existing));
            }
        }
        Ok(())
    }
}

fn introduction<'a>(
    ast: &'a Ast,
    found: DeclId,
    path: impl Fn(DeclId, DeclId) -> Option<Vec<&'a str>>,
) -> DeclId {
    let mut at = found;
    let mut seen = Vec::new();
    while let Some(using) = ast.shadow_using(at)
        && !seen.contains(&at)
        && let Some(home) = ast.semantic_parent(using).map(|ns| ast.first(ns))
        && is_ns(ast.decls.get(home).kind())
    {
        let member = ast.shadow_named(at).unwrap_or_else(|| ast.strip_shadow(at));
        let home_path = path(using, home);
        let own = around(ast, member).any(|ns| match (&home_path, path(member, ns)) {
            (Some(home), Some(ns)) => *home == ns,
            _ => home == ns,
        });
        if !own {
            break;
        }
        seen.push(at);
        at = member;
    }
    at
}

// The namespaces around `ns`, from itself to the translation unit.
fn enclosing(ast: &Ast, ns: DeclId) -> impl Iterator<Item = DeclId> + '_ {
    std::iter::successors(Some(ast.first(ns)), |&ns| ast.semantic_parent(ns).map(|p| ast.first(p)))
}

// A declaration as a name in the text denotes it: an alias is not what it
// names.
fn written_entity(ast: &Ast, d: DeclId) -> DeclId {
    canonical_selection(ast, ast.strip_shadow(d))
}

fn lookup_in(
    ast: &Ast,
    edges: &impl LookupEdgeProvider,
    ns: DeclId,
    name: DeclName,
    kind: LookupKind,
) -> Vec<NsLookupEntry> {
    match ast.lookup_ns_qualified_with_edges(edges, ns, name, kind) {
        NsLookupResult::NotFound => Vec::new(),
        NsLookupResult::Found(v) | NsLookupResult::Ambiguous(v) => v,
    }
}

// The members of a namespace without what its using-directives bring.
struct Members<'a>(&'a Ast);

impl LookupEdgeProvider for Members<'_> {
    fn local_ordinary(&self, ctx: DeclId, name: DeclName) -> impl Iterator<Item = DeclId> + '_ {
        self.0.local_ordinary(ctx, name)
    }

    fn using_directives(&self, _: DeclId) -> impl DoubleEndedIterator<Item = DeclId> + '_ {
        std::iter::empty()
    }

    fn has_no_using_directives(&self) -> bool {
        true
    }
}

// What the using-directives of a namespace bring, without its members.
struct Nominated<'a>(&'a Ast, DeclId);

impl LookupEdgeProvider for Nominated<'_> {
    fn local_ordinary(&self, ctx: DeclId, name: DeclName) -> impl Iterator<Item = DeclId> + '_ {
        let member = self.0.first(ctx) == self.0.first(self.1);
        self.0.local_ordinary(ctx, name).filter(move |_| !member)
    }

    fn using_directives(&self, ctx: DeclId) -> impl DoubleEndedIterator<Item = DeclId> + '_ {
        self.0.using_directives(ctx)
    }

    fn has_no_using_directives(&self) -> bool {
        self.0.has_no_using_directives()
    }
}

fn named_namespace(ast: &Ast, nns: NnsId) -> Option<DeclId> {
    match ast.types.nns_view(nns) {
        Nns::Global => Some(ast.tu),
        Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => Some(ast.first(ns)),
        _ => None,
    }
}

// The namespaces that have `d` as a member: the one it is in, and those of
// which that is an inline namespace, at any depth. An enumerator of an
// unscoped enumeration is a member of the enumeration's namespace too.
fn around(ast: &Ast, d: DeclId) -> impl Iterator<Item = DeclId> + '_ {
    let parent = |d| ast.semantic_parent(d).map(|p| ast.first(p));
    let unscoped = |&p: &DeclId| {
        ast.decls.enumeration(p).is_some_and(|e| !e.is_scoped())
            && ast.decls.get(d).kind() == DeclKind::EnumConstant
    };
    let start = parent(d).and_then(|p| if unscoped(&p) { parent(p) } else { Some(p) });
    std::iter::successors(start, move |&ns| parent(ns).filter(|_| ast.is_inline_namespace(ns)))
}

fn overloadable(ast: &Ast, d: DeclId) -> bool {
    let kind = ast.decls.get(d).kind();
    kind.is_function() || kind == DeclKind::FunctionTemplate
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
    if let Some(owner) = specialization_owner(ast, d) {
        return Some(owner);
    }
    let parent = identity_parent(ast, d)?;
    if matches!(ast.decls.get(parent).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
        && let Some(owner) = defined_friend_owner(ast, d)
    {
        return Some(owner);
    }
    Some(parent)
}

fn defined_friend_owner(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let ordinary = ast.pattern_friend_declared(d).unwrap_or(d);
    let pattern = ast.template_info(ordinary).and_then(|t| t.pattern).unwrap_or(ordinary);
    let definition = ast.definition(pattern).unwrap_or(pattern);
    ast.decls
        .function(definition)
        .filter(|f| f.body.is_some())
        .and_then(|_| ast.decls.lexical_ctx(definition))
        .filter(|&owner| ast.decls.get(owner).kind().payload() == PayloadClass::Record)
        .or_else(|| instantiated_friend_definition(ast, d).map(|(owner, _)| owner))
}

// [temp.friend] Instantiating a class declares a new namespace template,
// leaving its body on the source pattern until a specialization needs it.
// Check the written friend itself: a separate namespace definition does
// not make a friend *declaration* move with the class.
fn instantiated_friend_definition(ast: &Ast, d: DeclId) -> Option<(DeclId, DeclId)> {
    let template = ast.described_template(d).unwrap_or(d);
    if ast.decls.get(template).kind() != DeclKind::FunctionTemplate {
        return None;
    }
    // A namespace redeclaration can be first in the chain.
    ast.redecls_of(template).find_map(|member| {
        let written = ast.instantiated_from(member)?;
        let pattern = ast.template_info(written)?.pattern?;
        if ast.decls.get(pattern).misc().friend() == FriendKind::None {
            return None;
        }
        ast.decls.function(pattern)?.body?;
        let owner = ast.decls.lexical_ctx(member)?;
        (ast.decls.get(owner).kind().payload() == PayloadClass::Record).then_some((owner, written))
    })
}

#[cfg(test)]
mod host_tests;
