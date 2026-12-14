//! Admission of restoring synthetic using-declarations in an exact view.

use std::cmp::Ordering;
use std::slice;

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclFlags, DeclKind, FriendTarget, ParamData};
use kiln_ast::decl_order::tu_cmp;
use kiln_ast::friend_form::{FriendBindingRule, FriendEntity, FriendFormKind};
use kiln_ast::lookup::{LookupKind, NsLookupEntry, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::ns_lookup::{
    NamespaceLookupAt, NsRef, NsViewError, SplitRedeclarations, SyntheticUsing,
};
use kiln_ast::templates::SpecKind;
use kiln_pp::{IncOutcome, RecordFlags};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc};

use super::{RequalSession, check_written_components, is_namespace_function};
use crate::placement::{Placement, PlacementReason, placement_admissible_with_base};
use crate::using_decl::{UsingDeclReason, check_macro_spelling, in_std};
use crate::{UsingDeclarationStep, decl_identity_key};

/// The insertion boundary and the frozen functions reached from its nominated name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwarderPreview {
    /// Namespace member boundary that receives the statement.
    pub placement: Placement,
    /// Declarations visible at the insertion, in translation-unit order,
    /// with their real using-declaration steps from outermost to innermost.
    pub brought: Vec<(DeclId, Vec<UsingDeclarationStep>)>,
}

/// An admitted statement and the proof computed at its insertion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledForwarder {
    /// File receiving the statement.
    pub file: FileId,
    /// Byte offset of the insertion.
    pub offset: u32,
    /// Namespace that holds the statement in the edited unit.
    pub scope: NsRef,
    /// Components of the rooted namespace qualifier.
    pub qualifier: Box<[Symbol]>,
    /// Name brought into the destination.
    pub name: DeclName,
    /// Insertion and frozen brought set.
    pub preview: ForwarderPreview,
}

/// The first refusal in a batch of proposed forwarders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwarderRefusal {
    /// Index of the refused proposal in the batch.
    pub index: usize,
    /// First failed admission check.
    pub reason: ForwarderReason,
}

/// A failed namespace placement check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForwarderPlacement {
    /// The proposed bytes are not an admissible namespace member boundary.
    Boundary(PlacementReason),
    /// The boundary is not a member boundary of the specified projected scope.
    ScopeMismatch,
}

/// Why the proposed statement was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForwarderReason {
    /// The statement cannot be placed in the requested scope.
    Placement(ForwarderPlacement),
    /// Its qualifier or terminal name finds nothing.
    NamesNothing,
    /// A declaration in the destination can conflict with a brought function.
    Conflict {
        /// First conflicting declaration in translation-unit order.
        with: DeclId,
    },
    /// The name finds a declaration that is neither a function nor a function template.
    NotFunction {
        /// The inadmissible declaration.
        decl: DeclId,
    },
    /// An active macro would expand a token of the proposed statement.
    MacroSpelling(Symbol),
    /// The original namespace did not find this function in its own set.
    NonRestoring {
        /// The function that would be new to the own set.
        decl: DeclId,
    },
    /// The projected namespace has no original counterpart for the restoring proof.
    RenameForwarder,
    /// The observer or counterfactual could not prove an admission property.
    Unproved(ForwarderUnproved),
}

/// Which admission property could not be established.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForwarderUnproved {
    /// There is no complete textual C++ observer.
    Observer,
    /// The statement is in the standard-library namespace.
    StdScope,
    /// The qualifier, terminal name, or either spelling's symbol is invalid.
    NameForm,
    /// Macro state is unknown at the insertion.
    MacroState(Symbol),
    /// The preprocessor has poisoned the token.
    Poisoned(Symbol),
    /// The qualifier does not resolve through namespaces alone.
    Qualifier,
    /// Exact lookup refused the proposed view or insertion.
    Lookup(NsViewError),
    /// The terminal name has an ambiguous lookup result.
    AmbiguousName,
    /// A real using-declaration chain could not be identified.
    Chain {
        /// The declaration reached by the incomplete chain.
        decl: DeclId,
    },
    /// The nominated name depends exclusively on an installed forwarder.
    ThroughForwarder {
        /// The installed forwarder's index.
        index: u32,
    },
    /// The function already belongs to the destination's inline namespace set.
    OwnMember {
        /// The existing member.
        decl: DeclId,
    },
    /// The edit moved an unrelated same-name function into the destination.
    MovedIn {
        /// The moved declaration.
        decl: DeclId,
    },
    /// A redeclaration after insertion adds a default argument.
    LaterDefault {
        /// The redeclaration with a default.
        decl: DeclId,
    },
    /// A real using-declaration already occupies the destination's inline set.
    RealUsing {
        /// The existing using-declaration.
        decl: DeclId,
    },
    /// Another installed statement in the same scope brings a different set.
    OtherForwarder {
        /// The installed forwarder's index.
        index: u32,
    },
    /// An external inserted using-directive nominates the destination.
    InsertedDirectiveRoute,
}

type Failure = ForwarderReason;
type Unproved = ForwarderUnproved;

impl From<ForwarderUnproved> for ForwarderReason {
    fn from(reason: ForwarderUnproved) -> Self {
        Self::Unproved(reason)
    }
}

fn lookup_error(error: NsViewError) -> Failure {
    Unproved::Lookup(error).into()
}

/// Checks a single restoring forwarder against the session's installed view.
///
/// # Errors
/// Returns the first failed check in the admission order.
pub fn forwarder_admissible(
    session: &RequalSession<'_, '_>,
    spec: &SyntheticUsing<'_>,
) -> Result<ForwarderPreview, ForwarderReason> {
    check_observer(session)?;
    let lookup = session.edited_lookup().map_err(|_| session.forwarder_error())?;
    admit(session, lookup, session.forwarders(), spec)
}

impl RequalSession<'_, '_> {
    fn forwarder_error(&self) -> Failure {
        self.forwarder_failure.get().map_or_else(
            || Unproved::Lookup(NsViewError::Unanswerable(self.ast.tu)).into(),
            |refusal| refusal.reason,
        )
    }

    /// Certifies and installs the additional statements in slice order.
    ///
    /// # Errors
    /// Returns the index and reason of the first refused proposal.
    pub fn with_forwarders(
        mut self,
        specs: &[SyntheticUsing<'_>],
    ) -> Result<Self, ForwarderRefusal> {
        if specs.is_empty() {
            return Ok(self);
        }
        self.edited_lookup().map_err(|_| {
            self.forwarder_failure
                .get()
                .cloned()
                .unwrap_or_else(|| ForwarderRefusal { index: 0, reason: self.forwarder_error() })
        })?;
        let lookup = *self.edited.take().expect("edited lookup was initialized").expect("checked");
        let installed = self.installed_forwarders.take().unwrap_or_default();
        let (lookup, installed) = install(&self, lookup, installed, specs)?;
        self.edited = Ok(Box::new(lookup)).into();
        self.installed_forwarders = installed.into();
        *self.sig_memo.get_mut() = super::namespace_declarator::SigMemo::default();
        self.retained_use_memo.get_mut().clear();
        self.landing.reset_lookup_memos();
        Ok(self)
    }

    /// Returns the statements admitted to this edited session, in install order.
    #[must_use]
    pub fn forwarders(&self) -> &[InstalledForwarder] {
        if self.edited_lookup().is_err() {
            return &[];
        }
        self.installed_forwarders.get().map_or(&[], Vec::as_slice)
    }
}

pub(super) fn install<'a, 'c>(
    session: &RequalSession<'a, 'c>,
    mut lookup: NamespaceLookupAt<'a, 'c>,
    mut installed: Vec<InstalledForwarder>,
    specs: &[SyntheticUsing<'_>],
) -> Result<(NamespaceLookupAt<'a, 'c>, Vec<InstalledForwarder>), ForwarderRefusal> {
    for (index, spec) in specs.iter().enumerate() {
        let preview = admit(session, &lookup, &installed, spec)
            .map_err(|reason| ForwarderRefusal { index, reason })?;
        lookup = lookup
            .with_synthetic_usings(slice::from_ref(spec))
            .map_err(|error| ForwarderRefusal { index, reason: lookup_error(error) })?;
        installed.push(InstalledForwarder {
            file: spec.file,
            offset: spec.offset,
            scope: spec.scope,
            qualifier: spec.qualifier.into(),
            name: spec.name,
            preview,
        });
    }
    Ok((lookup, installed))
}

fn check_observer(session: &RequalSession<'_, '_>) -> Result<(), Failure> {
    let gaps = session.pp.gaps();
    if !session.ast.has_textual_observer()
        || !session.ast.written_refs.is_on()
        || gaps.contains(RecordFlags::RESTORED)
        || gaps.contains(RecordFlags::IMPORTED)
        || gaps.contains(RecordFlags::TRUNCATED)
        || gaps.contains(RecordFlags::LOC_SPACE_EXHAUSTED)
        || session.pp.incs().iter().any(|inc| inc.outcome == IncOutcome::Imported)
        || session.ast.modules.active
        || session.ast.modules.units.len() > 1
    {
        return Err(Unproved::Observer.into());
    }
    Ok(())
}

fn admit<'a, 'c>(
    session: &RequalSession<'a, 'c>,
    lookup: &NamespaceLookupAt<'a, 'c>,
    installed: &[InstalledForwarder],
    spec: &SyntheticUsing<'_>,
) -> Result<ForwarderPreview, Failure> {
    check_observer(session)?;
    let scope = lookup.namespace(spec.scope);
    if let Ok(scope) = scope
        && in_std(scope, NsRef::Real(session.ast.tu), session.ast.symbols().get("std"), |scope| {
            let projected = lookup.projected_namespace(scope).ok()?;
            Some((projected.parent?, projected.name))
        })
    {
        return Err(Unproved::StdScope.into());
    }
    let (placement, base) =
        placement_admissible_with_base(session.ast, session.sm, session.pp, spec.file, spec.offset)
            .map_err(|reason| Failure::Placement(ForwarderPlacement::Boundary(reason)))?;
    let at = base.with_offset(spec.offset);
    let wrong_scope = |_| Failure::Placement(ForwarderPlacement::ScopeMismatch);
    let scope = scope.map_err(wrong_scope)?;
    let side = lookup.synthetic_insertion_side(at, scope).map_err(wrong_scope)?;
    check_spelling(session, spec, at)?;
    let target = lookup
        .synthetic_qualifier_at(at, side, spec.qualifier)
        .map_err(|_| Unproved::Qualifier)?
        .ok_or(Failure::NamesNothing)?;
    let result = lookup.synthetic_name_at(at, side, target, spec.name).map_err(lookup_error)?;
    let entries = match result.found {
        NsLookupResult::Found(entries) => entries,
        NsLookupResult::NotFound if result.new_namespaces.is_empty() => {
            return Err(Failure::NamesNothing);
        }
        NsLookupResult::Ambiguous(_) => return Err(Unproved::AmbiguousName.into()),
        NsLookupResult::NotFound => return Err(Unproved::Qualifier.into()),
    };
    if let Some(entry) =
        entries.iter().find(|entry| !is_namespace_function(session.ast, entry.decl))
    {
        return Err(Failure::NotFunction { decl: entry.decl });
    }
    if let Some(mark) = result.forwarded.first() {
        return Err(Unproved::ThroughForwarder { index: mark.forwarder }.into());
    }
    let mut brought = entries
        .iter()
        .map(|entry| chain(session, *entry).map(|steps| (entry.decl, steps)))
        .collect::<Result<Vec<_>, _>>()?;
    let check = Admission { session, lookup, at, scope, name: spec.name };
    let original = check.check_restoring(target, &entries)?;
    check.check_conflicts(&brought, original)?;
    check.check_later_defaults(&brought)?;
    check.check_other_usings(&brought, original, installed)?;
    check.check_inserted_routes(original)?;
    brought.sort_by(|(a, _), (b, _)| check.decl_cmp(*a, *b));
    brought.dedup_by_key(|(decl, _)| session.ast.first(*decl));
    Ok(ForwarderPreview { placement, brought })
}

fn check_spelling(
    session: &RequalSession<'_, '_>,
    spec: &SyntheticUsing<'_>,
    at: Loc,
) -> Result<(), Failure> {
    let ast = session.ast;
    let symbols = ast.symbols();
    let operator = match spec.name.kind() {
        DeclNameKind::Identifier if !spec.name.is_empty() => None,
        DeclNameKind::Operator | DeclNameKind::LiteralOperator => symbols.get("operator"),
        _ => return Err(Unproved::NameForm.into()),
    };
    let terminal = spec.name.as_ident().or_else(|| spec.name.as_literal_operator());
    if spec.qualifier.is_empty()
        || spec
            .qualifier
            .iter()
            .copied()
            .chain(terminal)
            .any(|symbol| symbol.index() as usize >= symbols.len())
    {
        return Err(Unproved::NameForm.into());
    }
    check_written_components(session, spec.qualifier).map_err(|_| Unproved::NameForm)?;
    if let Some(terminal) = terminal {
        check_written_components(session, slice::from_ref(&terminal))
            .map_err(|_| Unproved::NameForm)?;
    }
    for symbol in symbols
        .get("using")
        .into_iter()
        .chain(spec.qualifier.iter().copied())
        .chain(operator)
        .chain(terminal)
    {
        check_macro_spelling(
            ast,
            session.sm,
            symbol,
            at,
            session.ast.textual_observer_poisoned(symbol),
        )
        .map_err(|reason| match reason {
            UsingDeclReason::MacroSpelling(symbol) => Failure::MacroSpelling(symbol),
            UsingDeclReason::UnknownMacroState(symbol) => Unproved::MacroState(symbol).into(),
            UsingDeclReason::PoisonedSpelling(symbol, _) => Unproved::Poisoned(symbol).into(),
            _ => unreachable!("macro spelling returns a spelling refusal"),
        })?;
    }
    Ok(())
}

fn chain(
    session: &RequalSession<'_, '_>,
    entry: NsLookupEntry,
) -> Result<Vec<UsingDeclarationStep>, Failure> {
    let ast = session.ast;
    if ast.decls.get(entry.found).kind() != DeclKind::UsingShadow {
        return Ok(Vec::new());
    }
    let (terminal, shadows) = ast.using_terminal(entry.found);
    let unknown = || Unproved::Chain { decl: entry.decl };
    if ast.first(terminal) != ast.first(entry.decl) {
        return Err(unknown().into());
    }
    let mut steps = Vec::new();
    let mut next = Some(entry.found);
    for shadow in std::iter::once(entry.found).chain(shadows) {
        if next != Some(shadow) {
            return Err(unknown().into());
        }
        let decl = ast.shadow_using(shadow).ok_or_else(unknown)?;
        if steps.iter().any(|step: &UsingDeclarationStep| step.decl == decl) {
            return Err(unknown().into());
        }
        let key = decl_identity_key(ast, session.sm, decl, None).ok_or_else(unknown)?;
        steps.push(UsingDeclarationStep { decl, key });
        next = ast.shadow_named(shadow);
    }
    if next.is_some() {
        return Err(unknown().into());
    }
    Ok(steps)
}

struct Admission<'s, 'a, 'c> {
    session: &'s RequalSession<'a, 'c>,
    lookup: &'s NamespaceLookupAt<'a, 'c>,
    at: Loc,
    scope: NsRef,
    name: DeclName,
}

impl Admission<'_, '_, '_> {
    fn decl_cmp(&self, a: DeclId, b: DeclId) -> Ordering {
        let ast = self.session.ast;
        tu_cmp(self.session.sm, ast.decls.get(a).loc(), ast.decls.get(b).loc())
            .then_with(|| a.cmp(&b))
    }

    fn in_inline_set(&self, set: NsRef, mut scope: NsRef) -> Result<bool, Failure> {
        while scope != set {
            let projected = self.lookup.projected_namespace(scope).map_err(lookup_error)?;
            if !projected.inline || projected.anonymous {
                return Ok(false);
            }
            let Some(parent) = projected.parent else { return Ok(false) };
            scope = parent;
        }
        Ok(true)
    }

    fn owned_in(&self, set: NsRef, declaration: DeclId) -> Result<bool, Failure> {
        if let Some(owner) =
            self.lookup.namespace_of_declaration(declaration).map_err(lookup_error)?
        {
            return self.in_inline_set(set, owner);
        }
        Ok(false)
    }

    fn check_restoring(&self, target: NsRef, entries: &[NsLookupEntry]) -> Result<DeclId, Failure> {
        let ast = self.session.ast;
        for entry in entries {
            if self.owned_in(self.scope, entry.decl)? {
                return Err(Unproved::OwnMember { decl: entry.decl }.into());
            }
        }
        let original = match self.scope {
            NsRef::Real(decl) => decl,
            fresh @ NsRef::New(_) => {
                self.lookup.split_original_namespace(fresh).ok_or(Failure::RenameForwarder)?
            }
        };
        let original_lookup = self.session.original_lookup().map_err(|_| Unproved::Observer)?;
        let original_own = original_lookup
            .namespace_own_at(self.at, NsRef::Real(original), self.name, LookupKind::All)
            .map_err(lookup_error)?;
        let NsLookupResult::Found(original_own) = original_own.found else {
            return Err(Failure::NonRestoring { decl: entries[0].decl });
        };
        for entry in entries {
            let found = ast.shadow_using(entry.found).unwrap_or(entry.found);
            if !self.owned_in(target, found)?
                || !original_own.iter().any(|own| ast.first(own.decl) == ast.first(entry.decl))
            {
                return Err(Failure::NonRestoring { decl: entry.decl });
            }
        }
        Ok(original)
    }

    fn check_conflicts(
        &self,
        brought: &[(DeclId, Vec<UsingDeclarationStep>)],
        original: DeclId,
    ) -> Result<(), Failure> {
        let ast = self.session.ast;
        let mut conflicting = Vec::new();
        for &(decl, _) in brought {
            match self.lookup.split_redeclarations_from_side(decl, None).map_err(lookup_error)? {
                SplitRedeclarations::Opposite(entries) => {
                    for entry in entries {
                        if self.lookup.namespace_of_declaration(entry.decl).map_err(lookup_error)?
                            == Some(self.scope)
                        {
                            conflicting.push(entry.decl);
                        }
                    }
                }
                SplitRedeclarations::NotApplicable => {
                    for redecl in ast.redecls_of(decl) {
                        if self.lookup.namespace_of_declaration(redecl).map_err(lookup_error)?
                            == Some(self.scope)
                        {
                            conflicting.push(redecl);
                        }
                    }
                }
            }
        }
        self.find_friend_conflicts(brought, &mut conflicting)?;
        if let Some(with) = conflicting.into_iter().min_by(|&a, &b| self.decl_cmp(a, b)) {
            return Err(Failure::Conflict { with });
        }
        for &(scope, decl) in self.session.cf.add {
            if ast.decls.get(decl).name() == self.name
                && is_namespace_function(ast, decl)
                && ast.enclosing_namespace_by_ctx(decl) != original
                && self.in_inline_set(
                    self.scope,
                    self.lookup.namespace(scope).map_err(lookup_error)?,
                )?
            {
                return Err(Unproved::MovedIn { decl }.into());
            }
        }
        Ok(())
    }

    fn find_friend_conflicts(
        &self,
        brought: &[(DeclId, Vec<UsingDeclarationStep>)],
        conflicting: &mut Vec<DeclId>,
    ) -> Result<(), Failure> {
        let ast = self.session.ast;
        let entity = |d| ast.entity_key(ast.described_template(d).unwrap_or(d));
        for (friend, binding) in ast.friend_bindings() {
            let node = ast.decls.get(friend);
            if node.has(DeclFlags::INVALID) || node.has(DeclFlags::IMPLICIT) {
                continue;
            }
            // A pattern friend can identify its entity without belonging
            // to the redeclaration chain. A template-id instead identifies
            // its selected specialization (or its known primary in a pattern).
            let target = match binding.rule {
                FriendBindingRule::InnermostNamespace => match ast.friend_entity(friend) {
                    FriendEntity::Redeclares(decl) | FriendEntity::NewFriendOnly(decl) => decl,
                    _ => continue,
                },
                FriendBindingRule::Ordinary
                    if ast
                        .decls
                        .friend_form_row(friend)
                        .is_some_and(|row| row.kind == FriendFormKind::Specialization) =>
                {
                    let Some(decl) = binding.bound else { continue };
                    ast.spec_info(decl).map_or(decl, |(_, spec)| spec.template)
                }
                _ => continue,
            };
            let Some(&(primary, _)) =
                brought.iter().find(|&&(decl, _)| entity(decl) == entity(target))
            else {
                continue;
            };
            let Some(scope) = self.friend_scope(friend)? else { continue };
            if scope != self.scope
                && (binding.rule != FriendBindingRule::Ordinary
                    || !self.lookup.namespace_encloses(self.scope, scope).map_err(lookup_error)?
                    || self.friend_keeps_closer_primary(friend, scope, primary)?)
            {
                continue;
            }
            if let FriendTarget::Decl(decl) = ast.decls.friend_target(friend) {
                let written = ast.template_info(decl).and_then(|info| info.pattern).unwrap_or(decl);
                if ast.decls.get(written).loc() == node.loc()
                    && ast.decls.lexical_ctx(written) == ast.decls.lexical_ctx(friend)
                {
                    if binding.rule == FriendBindingRule::InnermostNamespace
                        && self.uninstantiated_pattern_friend_before_paste(friend)
                    {
                        conflicting.retain(|&d| d != decl && d != written);
                        continue;
                    }
                    if let Some(existing) = conflicting.iter_mut().find(|d| **d == decl) {
                        *existing = friend;
                        continue;
                    }
                }
            }
            conflicting.push(friend);
        }
        Ok(())
    }

    fn uninstantiated_pattern_friend_before_paste(&self, friend: DeclId) -> bool {
        let ast = self.session.ast;
        let Some(class) = ast.decls.lexical_ctx(friend) else { return false };
        let Some(template) = ast.described_template(class) else { return false };
        let Some(owner) = ast.decls.lexical_ctx(class) else { return false };
        if ast.decls.get(template).kind() != DeclKind::ClassTemplate
            || ast.decls.get(owner).kind() != DeclKind::Namespace
        {
            return false;
        }
        let loc = ast.decls.get(friend).loc();
        if !loc.is_valid()
            || loc.is_macro()
            || !self
                .lookup
                .edit_site(loc, friend)
                .is_ok_and(|site| tu_cmp(self.session.sm, site, self.at) == Ordering::Less)
        {
            return false;
        }
        // [temp.friend]/1: the pattern introduces its friend at instantiation.
        // Keep the conflict if any member of the class family was instantiated
        // or if its specialization record does not prove it was only named.
        let template = ast.first(template);
        ast.templates.specs_of(template).iter().all(|&spec| {
            ast.spec_info(spec).is_some_and(|(_, info)| {
                info.kind == SpecKind::Undeclared
                    && info.from == template
                    && !info.point_of_instantiation.is_valid()
                    && !ast.decls.get(spec).has(DeclFlags::INVALID)
                    && ast.definition(spec).is_none()
            })
        })
    }

    fn friend_keeps_closer_primary(
        &self,
        friend: DeclId,
        mut scope: NsRef,
        primary: DeclId,
    ) -> Result<bool, Failure> {
        let Some(owner) = self.lookup.namespace_of_declaration(primary).map_err(lookup_error)?
        else {
            return Ok(false);
        };
        // An exact binding can survive if the edit places its primary directly
        // in a nearer namespace whose own set hides the receiving namespace.
        while scope != self.scope {
            if self.in_inline_set(scope, owner)? {
                let ast = self.session.ast;
                let at = self.session.sm.expansion_loc(ast.decls.get(friend).loc());
                let result = self
                    .lookup
                    .lookup(at, friend, &[], false, self.name, LookupKind::Ordinary)
                    .map_err(lookup_error)?;
                let key = ast.entity_key(primary);
                return Ok(result.is_some_and(|result| {
                    result.found.is_found()
                        && result.found.entries().iter().any(|entry| {
                            ast.entity_key(entry.decl) == key
                                && ast.shadow_using(entry.found).is_none()
                        })
                        && !result.forwarded.iter().any(|mark| ast.entity_key(mark.decl) == key)
                }));
            }
            scope = self
                .lookup
                .projected_namespace(scope)
                .map_err(lookup_error)?
                .parent
                .ok_or_else(|| lookup_error(NsViewError::Unanswerable(friend)))?;
        }
        Ok(false)
    }

    fn friend_scope(&self, friend: DeclId) -> Result<Option<NsRef>, Failure> {
        if self.session.opening_split
            && let Some(scope) =
                self.lookup.namespace_of_declaration(friend).map_err(lookup_error)?
        {
            return Ok(Some(scope));
        }
        let ast = self.session.ast;
        let Some(mut class) = ast.decls.lexical_ctx(friend) else { return Ok(None) };
        // In a placement session the containing class moves as a unit. In a
        // split, an out-of-line class may be defined outside its namespace.
        while let Some(parent) =
            ast.semantic_parent(class).filter(|&d| ast.decls.record(d).is_some())
        {
            class = parent;
        }
        self.lookup.projected_owner(class).map_err(lookup_error)
    }

    fn check_later_defaults(
        &self,
        brought: &[(DeclId, Vec<UsingDeclarationStep>)],
    ) -> Result<(), Failure> {
        let ast = self.session.ast;
        let mut defaults = Vec::new();
        for &(decl, _) in brought {
            for redecl in ast.redecls_of(decl).filter(|&d| self.has_written_default(d)) {
                let loc = ast.decls.get(redecl).loc();
                let at = self.lookup.edit_site(loc, redecl).map_err(lookup_error)?;
                if tu_cmp(self.session.sm, at, self.at) == Ordering::Greater {
                    defaults.push(redecl);
                }
            }
        }
        if let Some(decl) = defaults.into_iter().min_by(|&a, &b| self.decl_cmp(a, b)) {
            return Err(Unproved::LaterDefault { decl }.into());
        }
        Ok(())
    }

    fn check_other_usings(
        &self,
        brought: &[(DeclId, Vec<UsingDeclarationStep>)],
        original: DeclId,
        installed: &[InstalledForwarder],
    ) -> Result<(), Failure> {
        let ast = self.session.ast;
        let original_lookup = self.session.original_lookup().map_err(|_| Unproved::Observer)?;
        let original = NsRef::Real(original);
        let namespaces = std::iter::once(original)
            .chain(original_lookup.inline_namespace_children(original).map_err(lookup_error)?);
        let mut usings = Vec::new();
        for namespace in namespaces {
            let NsRef::Real(namespace) = namespace else { unreachable!("original namespace") };
            let mut contexts: Vec<_> = ast.redecls_of(namespace).collect();
            while let Some(context) = contexts.pop() {
                for decl in ast.members(context) {
                    let node = ast.decls.get(decl);
                    match node.kind() {
                        DeclKind::LinkageSpec | DeclKind::Export => contexts.push(decl),
                        DeclKind::Using if node.name() == self.name => {
                            if self.owned_in(self.scope, decl)? {
                                usings.push(decl);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        for &(scope, decl) in self.session.cf.add {
            let using = ast.shadow_using(decl).unwrap_or(decl);
            if ast.decls.get(using).kind() == DeclKind::Using
                && ast.decls.get(using).name() == self.name
                && self.in_inline_set(
                    self.scope,
                    self.lookup.namespace(scope).map_err(lookup_error)?,
                )?
            {
                usings.push(using);
            }
        }
        if let Some(decl) = usings.into_iter().min_by(|&a, &b| self.decl_cmp(a, b)) {
            return Err(Unproved::RealUsing { decl }.into());
        }
        for (index, other) in installed.iter().enumerate() {
            if self.lookup.namespace(other.scope).map_err(lookup_error)? != self.scope
                || other.name != self.name
            {
                continue;
            }
            let same = brought.len() == other.preview.brought.len()
                && brought.iter().all(|&(decl, _)| {
                    other
                        .preview
                        .brought
                        .iter()
                        .any(|&(other, _)| ast.first(decl) == ast.first(other))
                });
            if !same {
                return Err(Unproved::OtherForwarder {
                    index: u32::try_from(index).expect("installed index"),
                }
                .into());
            }
        }
        Ok(())
    }

    fn check_inserted_routes(&self, original: DeclId) -> Result<(), Failure> {
        if self.lookup.has_external_inserted_route(self.scope, original) {
            return Err(Unproved::InsertedDirectiveRoute.into());
        }
        let ast = self.session.ast;
        for &(scope, decl) in self.session.cf.add {
            if ast.decls.get(decl).kind() != DeclKind::UsingDirective {
                continue;
            }
            let nominated = ast
                .using_target(decl)
                .ok_or(NsViewError::Unanswerable(decl))
                .map_err(lookup_error)?;
            let target = self.lookup.projected_namespace_target(nominated).map_err(lookup_error)?;
            if target == self.scope
                && self.lookup.namespace(scope).map_err(lookup_error)? != NsRef::Real(original)
            {
                return Err(Unproved::InsertedDirectiveRoute.into());
            }
        }
        Ok(())
    }

    fn has_written_default(&self, decl: DeclId) -> bool {
        let ast = self.session.ast;
        let mut function = decl;
        if let Some(info) = ast.template_info(decl) {
            let params = ast.templates.param_list(info.params);
            if ast
                .lists
                .iter::<DeclId>(params.params)
                .any(|param| ast.templates.defaults.contains(param))
            {
                return true;
            }
            function = info.pattern.unwrap_or(decl);
        }
        ast.decls.function(function).is_some_and(|function| {
            ast.lists.iter::<DeclId>(function.params).enumerate().any(|(index, id)| {
                let Some(param) = ast.decls.param(id) else { return false };
                if param.flags & ParamData::DEFAULT_ARG_PENDING != 0 {
                    return true;
                }
                let Some(default) = param.default_arg else { return false };
                // Inheriting a default copies its ExprId. The earliest declaration
                // for this parameter and expression is its written origin.
                let at = ast.decls.get(id).loc();
                !ast.redecls_of(decl).any(|other| {
                    let pattern =
                        ast.template_info(other).and_then(|info| info.pattern).unwrap_or(other);
                    ast.decls
                        .function(pattern)
                        .and_then(|function| ast.lists.at::<DeclId>(function.params, index))
                        .is_some_and(|previous| {
                            ast.decls.param(previous).and_then(|p| p.default_arg) == Some(default)
                                && tu_cmp(self.session.sm, ast.decls.get(previous).loc(), at)
                                    == Ordering::Less
                        })
                })
            })
        })
    }
}
