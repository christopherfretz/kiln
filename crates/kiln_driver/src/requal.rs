//! Exact-site namespace qualifier edits (spec/ast.md §4.3.1).

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::fmt;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, FriendTarget};
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::ns_lookup::{
    DeclarativeOwnership, DeclarativeSpelling, NamespaceLookupAt, NsCounterfactual, NsRef,
    NsViewError, RequalTag,
};
use kiln_ast::ns_placement::PlacementIndex;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::ExcSpec;
use kiln_ast::written_refs::{
    QualLink, REF_DEPENDENT, REF_INEXACT, REF_UNRESOLVED, REF_WOULD_BE_DEPENDENT, ROUTES_AMBIGUOUS,
    RefLookup, RefRole, RouteKind, RouteState, WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{LexOptions, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{PpRecord, RecordFlags};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, SourceManager, Span};

use crate::placement::{is_live, placement_admissible, precedes_line_splice, source_instances};

mod position;
mod signature;
use position::{Positions, contains};
use signature::SignaturePositions;

/// The finished unit and proposed namespace edits for exact-site spelling
/// queries. All declaration, reference and location IDs belong to this unit.
pub struct RequalSession<'a, 'c> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    cf: &'c NsCounterfactual<'c>,
    placements: &'c [(DeclId, Loc)],
    original: OnceCell<Result<NamespaceLookupAt<'a, 'static>, NsViewError>>,
    edited: OnceCell<Result<NamespaceLookupAt<'a, 'c>, NsViewError>>,
    qualifier_successors: OnceCell<Vec<Option<WrittenRefId>>>,
    qualified_declarator_ids: OnceCell<Positions<DeclId>>,
    qualified_friend_suffixes: OnceCell<Positions<FriendSuffix>>,
    mangled_signature_positions: OnceCell<SignaturePositions>,
    boundary_tokens: RefCell<HashMap<Loc, Vec<Token>>>,
}

impl fmt::Debug for RequalSession<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RequalSession")
            .field("view", self.cf)
            .field("placements", &self.placements)
            .finish_non_exhaustive()
    }
}

impl<'a, 'c> RequalSession<'a, 'c> {
    /// Uses the unit's written references, declaration extents and preprocessing
    /// record. The query refuses when any necessary evidence is unavailable.
    pub fn new(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        cf: &'c NsCounterfactual<'c>,
    ) -> Self {
        Self {
            ast,
            sm,
            pp,
            cf,
            placements: &[],
            original: OnceCell::new(),
            edited: OnceCell::new(),
            qualifier_successors: OnceCell::new(),
            qualified_declarator_ids: OnceCell::new(),
            qualified_friend_suffixes: OnceCell::new(),
            mangled_signature_positions: OnceCell::new(),
            boundary_tokens: RefCell::new(HashMap::new()),
        }
    }

    /// Uses the actual, independently admissible paste offsets for added
    /// declarations. Each location belongs to the destination opening in
    /// this unit. An addition without a supplied offset may have unknown
    /// visibility at a written site.
    ///
    /// # Errors
    /// A placement is invalid, repeated, or belongs to a different namespace.
    pub fn with_placements(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        cf: &'c NsCounterfactual<'c>,
        placements: &'c [(DeclId, Loc)],
    ) -> Result<Self, RequalReason> {
        use RequalReason as R;
        let session = Self { placements, ..Self::new(ast, sm, pp, cf) };
        let lookup = session.edited_lookup()?;
        for &(decl, at) in placements {
            let (file, offset) = sm.offset_of(at).ok_or(R::NoEvidence)?;
            check_source_site(&session, Span::new(at, at), Loc::from_raw(at.to_raw() - offset))?;
            let actual =
                placement_admissible(ast, sm, pp, file, offset).map_err(|_| R::NoEvidence)?;
            let expected = cf.add.iter().find(|&&(_, d)| d == decl).ok_or(R::NoEvidence)?.0;
            if lookup.namespace(NsRef::Real(actual.opening)).map_err(|_| R::NoEvidence)?
                != lookup.placement_namespace(expected).map_err(|_| R::NoEvidence)?
            {
                return Err(R::NoEvidence);
            }
        }
        Ok(session)
    }

    /// Gives the tag-specific refusal at a file-spelled name location.
    /// A declaring elaborated specifier can have a tag record and no
    /// written reference, because its name introduces a declaration.
    ///
    /// # Errors
    /// The original location or the namespace view lacks usable evidence.
    pub fn tag_refusal_at(&self, at: Loc) -> Result<Option<RequalReason>, RequalReason> {
        let (base, _) = self.sm.entry_bounds(at).ok_or(RequalReason::NoEvidence)?;
        check_source_site(self, Span::new(at, at), base)?;
        tag_hazard(self.edited_lookup()?, at)
    }

    fn edited_lookup(&self) -> Result<&NamespaceLookupAt<'a, 'c>, RequalReason> {
        self.edited
            .get_or_init(|| {
                let lookup = NamespaceLookupAt::with_placements(
                    self.ast,
                    self.sm,
                    self.cf,
                    self.placements,
                )?;
                self.check_cut_sources()?;
                Ok(lookup)
            })
            .as_ref()
            .map_err(|_| RequalReason::NoEvidence)
    }

    fn original_lookup(&self) -> Result<&NamespaceLookupAt<'a, 'static>, RequalReason> {
        self.original
            .get_or_init(|| NamespaceLookupAt::new(self.ast, self.sm, &NsCounterfactual::NONE))
            .as_ref()
            .map_err(|_| RequalReason::NoEvidence)
    }

    fn source_index(&self) -> Result<&PlacementIndex, RequalReason> {
        let gaps = self.pp.gaps();
        if gaps.contains(RecordFlags::TRUNCATED) || gaps.contains(RecordFlags::LOC_SPACE_EXHAUSTED)
        {
            return Err(RequalReason::NoEvidence);
        }
        self.ast
            .placement_index(self.sm, std::ptr::from_ref(self.pp).addr(), || {
                source_instances(self.sm, self.pp)
            })
            .ok_or(RequalReason::NoEvidence)
    }

    fn check_cut_sources(&self) -> Result<(), NsViewError> {
        let removals = self.cf.remove.iter().map(|&(_, d)| d);
        let rehomes = self.cf.rehome_ns.iter().flat_map(|&(d, _)| self.ast.redecls_of(d));
        for d in removals.chain(rehomes) {
            let d = self.ast.shadow_using(d).unwrap_or(d);
            if self.ast.decls.get(d).has(DeclFlags::IMPLICIT) {
                continue;
            }
            let unknown = || NsViewError::Unanswerable(d);
            let extent = self.ast.decl_extent(d).ok_or_else(unknown)?;
            let loc = self.sm.expansion_loc(extent.full.lo);
            let (file, _) = self.sm.offset_of(loc).ok_or_else(unknown)?;
            let index = self.source_index().map_err(|_| unknown())?;
            let sources = index.sources.files.get(&file).ok_or_else(unknown)?;
            if sources.precompiled || sources.instances.len() != 1 {
                return Err(unknown());
            }
        }
        Ok(())
    }

    /// The raw edit must preserve trivia through the terminal of the same
    /// written name even when the requested lookup is for a prefix row.
    fn written_terminal(&self, mut id: WrittenRefId) -> WrittenRefId {
        let refs = &self.ast.written_refs;
        let successors = self.qualifier_successors.get_or_init(|| {
            let mut successors = vec![None; refs.len()];
            for (id, row) in refs.iter() {
                if let QualLink::Entry(prefix) = row.qualifier.link()
                    && prefix.index() < id.index()
                {
                    let slot: &mut Option<WrittenRefId> = &mut successors[prefix.index()];
                    if slot.is_none_or(|other| refs.get(other).range.hi < row.range.hi) {
                        *slot = Some(id);
                    }
                }
            }
            successors
        });
        while let Some(next) = successors[id.index()] {
            id = next;
        }
        id
    }
}

/// Why a namespace qualifier edit could not be certified at the written site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RequalReason {
    /// An insertion needs the leader of an unqualified name.
    NotLeader,
    /// The reference does not have one editable identifier token as its name.
    NoNameToken,
    /// The written name is part of a macro invocation.
    InsideMacroInvocation,
    /// Lookup depends on substitution or the edit can change the
    /// mangling of a signature expression.
    DependentName,
    /// The name denotes an injected class name.
    InjectedClassName,
    /// Namespace lookup cannot find the written entity.
    NotNamespaceMember,
    /// The spelling has argument-dependent candidates that the namespace
    /// lookup cannot certify, even if ordinary lookup supplied the winner.
    HiddenEntity,
    /// The unqualified elaborated type declares a tag.
    DeclaresTag,
    /// Every declaration of the tag comes from a moved elaborated use.
    FindsMovedTag,
    /// The name declares a new entity.
    DeclaratorId,
    /// The name is a friend declaration that introduces an entity.
    FriendDeclares,
    /// Use the replacement query to certify a declarative reference.
    DeclarativeRow,
    /// The spelling resolves a different name or yields a different found set.
    QualifierUnstable,
    /// GCC rejects this qualifier on a definition, specialization or instantiation.
    GccPortability,
    /// Adding or removing a leading global qualifier changes the token boundary.
    QualifierGlues,
    /// A qualifier component is an active macro at the edit point.
    QualifierIsMacro(Symbol),
    /// A comment or phase-two line splice lies inside the written name.
    TriviaInExtent,
    /// The source form is outside the supported spelling grammar.
    UnsupportedForm,
    /// The unit lacks reliable evidence of the edit position or its lookup.
    NoEvidence,
}

/// Checks insertion of a namespace qualifier before an unqualified written
/// name and returns the components to insert. The caller writes a leading
/// `::` when `rooted` is true, then each component followed by `::`.
///
/// # Errors
/// Returns a closed refusal reason if the insertion cannot be certified.
pub fn requal_admissible(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    target: NsRef,
    rooted: bool,
) -> Result<Vec<Symbol>, RequalReason> {
    check_spelling(session, row, 0, target, rooted, false)
}

/// Checks replacing the first `replaced` named qualifier components of a
/// written name with the returned namespace path. The remaining qualifier
/// components and the terminal token stay in place. A zero-component
/// unrooted replacement with the TU as target tests the spelling as written.
///
/// # Errors
/// Returns the first reason why the proposed spelling cannot be certified.
pub fn respell_admissible(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
) -> Result<Vec<Symbol>, RequalReason> {
    check_spelling(session, row, replaced, target, rooted, true)
}

struct WrittenName {
    start: Loc,
    rooted: bool,
    qualifier: Vec<Symbol>,
    terminal: Symbol,
}

fn check_spelling(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    declarative: bool,
) -> Result<Vec<Symbol>, RequalReason> {
    let path = check_row_spelling(session, id, replaced, target, rooted, declarative)?;
    let refs = &session.ast.written_refs;
    let row = refs.get(id);
    let terminal = session.written_terminal(id);
    let head = refs.get(terminal);
    if (replaced != 0 || rooted || !path.is_empty())
        && !qualified_function_symbol_is_stable(session.ast, terminal, head)
        && session
            .mangled_signature_positions
            .get_or_init(|| SignaturePositions::new(session.ast, session.sm))
            .contains(session.sm, session.sm.expansion_loc(head.range.lo))
    {
        let written = written_name(session, id, row)?;
        if rooted != written.rooted
            || path.iter().chain(&written.qualifier[usize::from(replaced)..]).ne(&written.qualifier)
        {
            return Err(RequalReason::DependentName);
        }
    }
    if row.role == RefRole::Nns {
        // A qualifier edit can keep its own binding and still spell a
        // template directive in a form GCC rejects. Apply the directive's
        // portability rule using the complete name and the same edit.
        if head.role == RefRole::SpecTarget
            && matches!(
                check_row_spelling(session, terminal, replaced, target, rooted, true),
                Err(RequalReason::GccPortability)
            )
        {
            return Err(RequalReason::GccPortability);
        }
    }
    Ok(path)
}

fn qualified_function_symbol_is_stable(ast: &Ast, id: WrittenRefId, row: &WrittenRef) -> bool {
    // A resolved qualified reference to one ordinary function mangles
    // by declaration. This proof does not apply to overloads, explicit
    // template arguments or unqualified calls that can use ADL.
    row.role == RefRole::Expr
        && row.how == RefLookup::Qualified
        && row.flags & (REF_DEPENDENT | REF_UNRESOLVED | REF_INEXACT) == 0
        && row.extra_flags & REF_WOULD_BE_DEPENDENT == 0
        && ast.written_refs.template_args(id).is_none()
        && ast.written_refs.route_state(id) == RouteState::Complete
        && ast.written_refs.routes(id).len() == 1
        && row
            .entity
            .is_some_and(|d| ast.decls.get(d).kind().is_function() && ast.spec_info(d).is_none())
}

fn check_row_spelling(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    declarative: bool,
) -> Result<Vec<Symbol>, RequalReason> {
    use RequalReason as R;
    let refs = &session.ast.written_refs;
    let row = refs.slice(id.index()..id.index() + 1).first().ok_or(R::NoNameToken)?;
    let original = written_name(session, id, row)?;
    let (mut kind, needs_ownership) = lookup_kind(session.ast, id, row, declarative)?;
    if refs.adl_set(id).is_some_and(|set| {
        !set.namespaces().is_empty() || !set.classes().is_empty() || !set.enums().is_empty()
    }) {
        return Err(R::HiddenEntity);
    }
    if session.ast.macro_state_at(original.terminal, original.start).is_none() {
        return Err(R::NoEvidence);
    }
    if !declarative && (original.rooted || !original.qualifier.is_empty()) {
        return Err(R::NotLeader);
    }
    let suffix = original.qualifier.get(usize::from(replaced)..).ok_or(R::UnsupportedForm)?;
    let lookup = session.edited_lookup()?;
    if row.role == RefRole::Type
        && lookup.is_elaborated_at(row.range.lo).map_err(|_| R::NoEvidence)?
    {
        kind = LookupKind::Tag;
    }
    let path = lookup.path(target).map_err(|_| R::NoEvidence)?.ok_or(R::UnsupportedForm)?;
    let unchanged = replaced == 0 && path.is_empty() && !rooted;
    let rooted = rooted || (unchanged && original.rooted);
    let tag_definition = (rooted || needs_ownership) && is_tag_definition_head(session, id, row);
    if rooted && tag_definition {
        return Err(R::GccPortability);
    }
    if !unchanged && let Some(reason) = tag_hazard(lookup, row.range.lo)? {
        return Err(reason);
    }
    let (enclosing, friend_lexical) =
        written_context(session, id, row, original.start, original.rooted && rooted)?;
    let edit_at = lookup.edit_site(original.start, enclosing).map_err(|_| R::NoEvidence)?;
    if rooted != original.rooted {
        check_root_boundary(session, original.start, edit_at, rooted)?;
    }
    for &component in &path {
        match session.ast.macro_state_at(component, edit_at) {
            Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(component)),
            Some(MacroState::Undefined) => {}
            None => return Err(R::NoEvidence),
        }
    }
    let qualifier: Vec<_> = path.iter().chain(suffix).copied().collect();
    if !rooted && qualifier.is_empty() && can_unqualify_to_adl(session, &original, row) {
        return Err(R::HiddenEntity);
    }
    let name = DeclName::ident(original.terminal);
    let original_set = original_found_set(session, id, row, &original, (enclosing, kind))?;
    let after = lookup
        .lookup(original.start, enclosing, &qualifier, rooted, name, kind)
        .map_err(|_| R::NoEvidence)?
        .ok_or(R::QualifierUnstable)?;
    check_target_namespace(
        lookup,
        (original.start, enclosing),
        &path,
        suffix.is_empty(),
        target,
        rooted,
        after.namespace,
    )?;
    if found_set(session.ast, lookup, kind, &after.found).as_ref() != Some(&original_set) {
        return Err(R::QualifierUnstable);
    }
    check_friend_suffix(
        session,
        lookup,
        friend_lexical,
        &original,
        (&qualifier, rooted),
        kind,
        &original_set,
    )?;
    if needs_ownership {
        let entity = row.entity.ok_or(R::DeclaratorId)?;
        let spelling = declarative_spelling(session.ast, id, row, unchanged, rooted, &qualifier);
        check_declarative_ownership(
            session.ast,
            lookup,
            (original.start, enclosing),
            after.namespace,
            entity,
            kind,
            (spelling, tag_definition),
        )?;
    }
    Ok(path)
}

fn check_target_namespace(
    lookup: &NamespaceLookupAt<'_, '_>,
    (at, enclosing): (Loc, DeclId),
    path: &[Symbol],
    no_suffix: bool,
    target: NsRef,
    rooted: bool,
    found: Option<NsRef>,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if !path.is_empty() || rooted && no_suffix {
        let expected = lookup.namespace(target).map_err(|_| R::NoEvidence)?;
        if no_suffix {
            if found != Some(expected) {
                return Err(R::QualifierUnstable);
            }
        } else if let Some((&last, prefix)) = path.split_last() {
            let resolved = lookup
                .lookup(at, enclosing, prefix, rooted, DeclName::ident(last), LookupKind::Nested)
                .map_err(|_| R::NoEvidence)?
                .ok_or(R::QualifierUnstable)?;
            let NsLookupResult::Found(entries) = resolved.found else {
                return Err(R::QualifierUnstable);
            };
            if !entries.iter().all(|e| lookup.namespace(NsRef::Real(e.decl)) == Ok(expected)) {
                return Err(R::QualifierUnstable);
            }
        }
    }
    Ok(())
}

fn check_friend_suffix(
    session: &RequalSession<'_, '_>,
    edited: &NamespaceLookupAt<'_, '_>,
    lexical: Option<DeclId>,
    original: &WrittenName,
    (qualifier, rooted): (&[Symbol], bool),
    kind: LookupKind,
    expected: &[(DeclId, DeclId)],
) -> Result<(), RequalReason> {
    let Some(lexical) = lexical else { return Ok(()) };
    let ast = session.ast;
    // For a qualified friend, Clang can look up parts of the suffix
    // from the befriending class. A rooted spelling already starts
    // from the same namespace in both contexts.
    let name = DeclName::ident(original.terminal);
    for (lookup, parts, root) in [
        (session.original_lookup()?, original.qualifier.as_slice(), original.rooted),
        (edited, qualifier, rooted),
    ] {
        if root {
            continue;
        }
        let result = lookup
            .lookup(original.start, lexical, parts, false, name, kind)
            .map_err(|_| RequalReason::NoEvidence)?
            .and_then(|found| found_set(ast, lookup, kind, &found.found));
        if result.as_deref() != Some(expected) {
            return Err(RequalReason::QualifierUnstable);
        }
    }
    Ok(())
}

fn is_tag_definition_head(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
) -> bool {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let terminal = if row.role == RefRole::Nns { session.written_terminal(id) } else { id };
    let row = refs.get(terminal);
    if !matches!(row.role, RefRole::Redecl | RefRole::SpecTarget) {
        return false;
    }
    let Some(declared) = refs.declared(terminal) else { return false };
    let d = ast.decls.get(declared);
    matches!(
        d.kind(),
        DeclKind::Enum
            | DeclKind::CXXRecord
            | DeclKind::ClassTemplate
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    ) && ast
        .decl_extents
        .rows_of(declared)
        .any(|extent| extent.name.lo == row.range.lo && extent.body.is_valid())
}

fn declarative_spelling(
    ast: &Ast,
    id: WrittenRefId,
    row: &WrittenRef,
    unchanged: bool,
    rooted: bool,
    qualifier: &[Symbol],
) -> DeclarativeSpelling {
    if row.role == RefRole::Elaborated {
        return DeclarativeSpelling::Friend;
    }
    if row.role != RefRole::SpecTarget {
        return DeclarativeSpelling::Ordinary;
    }
    if !rooted && qualifier.is_empty() {
        return if unchanged {
            DeclarativeSpelling::KeepUnqualifiedSpecialization
        } else {
            DeclarativeSpelling::Ordinary
        };
    }
    let specialization = ast.written_refs.declared(id).is_some_and(|d| {
        // A later explicit instantiation can reuse the specialization's
        // declaration ID. Its written name has a different location.
        ast.decls.get(d).loc() == row.range.lo
            && (ast.partial_spec_info(d).is_some()
                || ast
                    .spec_info(d)
                    .or_else(|| ast.spec_info(ast.first(d)))
                    .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization))
    });
    if specialization {
        DeclarativeSpelling::QualifiedSpecialization { rooted }
    } else {
        DeclarativeSpelling::QualifiedInstantiation
    }
}

fn check_declarative_ownership(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    (at, enclosing): (Loc, DeclId),
    namespace: Option<NsRef>,
    entity: DeclId,
    kind: LookupKind,
    (spelling, tag_definition): (DeclarativeSpelling, bool),
) -> Result<(), RequalReason> {
    use DeclarativeSpelling::{QualifiedInstantiation, QualifiedSpecialization};
    use RequalReason as R;
    let entity_kind = ast.decls.get(ast.first(ast.strip_shadow(entity))).kind();
    match lookup
        .declarative_ownership_at(at, enclosing, namespace, entity, kind, spelling)
        .map_err(|_| R::NoEvidence)?
    {
        DeclarativeOwnership::Owned => {}
        DeclarativeOwnership::SemanticNamespaceOnly
            if spelling == QualifiedInstantiation
                && matches!(entity_kind, DeclKind::ClassTemplate | DeclKind::CXXRecord) =>
        {
            // GCC accepts a class instantiation through the inline
            // parent. The exact spelling still requires enclosure.
            return Err(R::QualifierUnstable);
        }
        DeclarativeOwnership::SemanticNamespaceOnly => return Err(R::GccPortability),
        DeclarativeOwnership::Unowned => return Err(R::QualifierUnstable),
    }
    if matches!(spelling, QualifiedSpecialization { .. } | QualifiedInstantiation)
        && let Some(namespace) = namespace
    {
        let scope = lookup.edit_namespace(at, enclosing).map_err(|_| R::NoEvidence)?;
        if gcc_rejects_template_qualification(
            entity_kind,
            spelling,
            tag_definition,
            scope == namespace,
        ) {
            return Err(R::GccPortability);
        }
    }
    Ok(())
}

fn gcc_rejects_template_qualification(
    kind: DeclKind,
    spelling: DeclarativeSpelling,
    tag_definition: bool,
    local: bool,
) -> bool {
    match kind {
        DeclKind::ClassTemplate => {
            local
                && tag_definition
                && matches!(spelling, DeclarativeSpelling::QualifiedSpecialization { .. })
        }
        DeclKind::VarTemplate => local,
        _ => false,
    }
}

fn tag_hazard(
    lookup: &NamespaceLookupAt<'_, '_>,
    at: Loc,
) -> Result<Option<RequalReason>, RequalReason> {
    Ok(lookup.tag_at(at).map_err(|_| RequalReason::NoEvidence)?.map(|tag| match tag {
        RequalTag::DeclaresTag => RequalReason::DeclaresTag,
        RequalTag::FindsMovedTag => RequalReason::FindsMovedTag,
    }))
}

fn original_found_set(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
    original: &WrittenName,
    (enclosing, kind): (DeclId, LookupKind),
) -> Result<Vec<(DeclId, DeclId)>, RequalReason> {
    use RequalReason as R;

    let ast = session.ast;
    let refs = &ast.written_refs;
    let lookup = session.original_lookup()?;
    let entity = row.entity.ok_or(match row.role {
        RefRole::Elaborated => R::FriendDeclares,
        RefRole::SpecTarget | RefRole::Redecl => R::DeclaratorId,
        _ => R::NotNamespaceMember,
    })?;
    match refs.route_state(id) {
        RouteState::Complete => {
            if refs.route_flags(id) & ROUTES_AMBIGUOUS != 0 {
                return Err(R::NoEvidence);
            }
            let mut recorded = Vec::new();
            for route in refs.routes(id) {
                if !matches!(route.kind, RouteKind::Ordinary { .. } | RouteKind::Qualified { .. }) {
                    return Err(R::HiddenEntity);
                }
                let decl = ast.strip_shadow(route.found);
                recorded
                    .push(found_key(ast, lookup, kind, decl, route.found).ok_or(R::NoEvidence)?);
            }
            recorded.sort_unstable();
            recorded.dedup();
            Ok(recorded)
        }
        RouteState::Incomplete => Err(R::NoEvidence),
        RouteState::NotInScope => {
            let before = lookup
                .lookup(
                    original.start,
                    enclosing,
                    &original.qualifier,
                    original.rooted,
                    DeclName::ident(original.terminal),
                    kind,
                )
                .map_err(|_| R::NoEvidence)?
                .ok_or(R::NoEvidence)?;
            let original_set = found_set(ast, lookup, kind, &before.found).ok_or(R::NoEvidence)?;
            let (entity, _) = found_key(ast, lookup, kind, entity, entity).ok_or(R::NoEvidence)?;
            let template = ast.spec_info(entity).map(|(_, spec)| spec.template);
            if !original_set.iter().any(|&(decl, _)| decl == entity || Some(decl) == template) {
                return Err(R::NotNamespaceMember);
            }
            Ok(original_set)
        }
    }
}

fn instantiation_context(
    session: &RequalSession<'_, '_>,
    row: &WrittenRef,
    at: Loc,
) -> Result<Option<DeclId>, RequalReason> {
    let ast = session.ast;
    let Some(decl) = row.enclosing else { return Ok(None) };
    if ast.explicit_inst_qualifiers(decl).next().is_none() {
        return Ok(None);
    }
    let sm = session.sm;
    let occurrence = ast
        .decl_extents
        .rows_of(decl)
        .find(|extent| contains(sm, Span::new(extent.full.lo, extent.name.hi), at));
    let Some(extent) = occurrence else { return Ok(None) };
    let is_instantiation = ast.explicit_inst_qualifiers(decl).any(|(directive, _)| {
        contains(sm, Span::new(extent.full.lo, extent.name.lo), sm.expansion_loc(directive))
    });
    if !is_instantiation {
        return Ok(None);
    }
    // Written references on a class instantiation belong to the named
    // declaration, which can be reused by directives in different
    // namespaces. The source opening supplies the occurrence's scope.
    lexical_instantiation_opening(session, at).map(Some)
}

fn lexical_instantiation_opening(
    session: &RequalSession<'_, '_>,
    at: Loc,
) -> Result<DeclId, RequalReason> {
    let ast = session.ast;
    let sm = session.sm;
    let index = session.source_index()?;
    let mut site = at;
    while site.is_valid() {
        if let Some(opening) = index.lexical_opening_at(site) {
            // A header inherits its includer's scope, but it can close an
            // opening before the directive being queried. Check the actual
            // braces in TU order before using that opening or an ancestor.
            let mut scope = Some(opening);
            while let Some(d) = scope.filter(|&d| d != ast.tu) {
                let (lo, hi) = if let Some(ns) = ast.namespace_def(d) {
                    (ns.lbrace, ns.rbrace.ok_or(RequalReason::NoEvidence)?)
                } else {
                    let extent = ast.decl_extent(d).ok_or(RequalReason::NoEvidence)?;
                    (extent.body.lo, extent.body.hi)
                };
                if is_before_in_tu(sm, lo, at) && is_before_in_tu(sm, at, hi) {
                    return Ok(d);
                }
                scope = ast.decls.lexical_ctx(d);
            }
        }
        site = sm.include_loc(site);
    }
    Ok(ast.tu)
}

fn written_context(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
    start: Loc,
    both_rooted: bool,
) -> Result<(DeclId, Option<DeclId>), RequalReason> {
    if let Some(scope) = instantiation_context(session, row, start)? {
        return Ok((scope, None));
    }
    let ast = session.ast;
    let enclosing = row.enclosing.unwrap_or(ast.tu);
    let decl = ast.decls.get(enclosing);
    let declared_name = matches!(row.role, RefRole::SpecTarget | RefRole::Redecl)
        && ast.written_refs.declared(id) == Some(enclosing);
    if declared_name || in_lexical_prefix(session, enclosing, start) {
        return Ok((ast.decls.lexical_ctx(enclosing).unwrap_or(enclosing), None));
    }
    if let Some(suffix) = friend_suffix_at(session, start) {
        let Some(target) = suffix.target else {
            // A dependent friend target has no established target scope.
            return if both_rooted { Ok((enclosing, None)) } else { Err(RequalReason::NoEvidence) };
        };
        // A parameter provides the function's scope plus parameter shadow
        // evidence. The Friend node itself stays in the befriending class.
        let scope = if decl.kind() == DeclKind::ParmVar && decl.ctx() == Some(target) {
            enclosing
        } else {
            target
        };
        let terminal = ast.written_refs.get(session.written_terminal(id));
        let needs_lexical = suffix.namespace_target
            || suffix.exception.is_some_and(|range| contains(session.sm, range, terminal.range.lo));
        return Ok((scope, suffix.lexical.filter(|_| needs_lexical)));
    }
    // Operator template arguments of a member specialization can retain
    // the class as their holder. The declaration's name span still
    // identifies the written declarator-id that contains the argument.
    if !decl.kind().is_function() && decl.kind() != DeclKind::ParmVar {
        let ids = session.qualified_declarator_ids.get_or_init(|| {
            Positions::new(
                session.sm,
                ast.decl_extents.iter().filter_map(|(d, extent)| {
                    let name = ast.decls.get(d).name();
                    (extent.qual.is_valid()
                        && name.kind() != DeclNameKind::Conversion
                        && ast.decls.get(d).kind() != DeclKind::Namespace)
                        .then_some((extent.name, d))
                }),
            )
        });
        if let Some((_, owner)) = ids.at(session.sm, start).find(|&(_, owner)| {
            ast.decls.get(owner).ctx().is_some_and(|ctx| {
                ast.first(ctx) == ast.first(enclosing)
                    || ast
                        .instantiated_from(ctx)
                        .is_some_and(|pat| ast.first(pat) == ast.first(enclosing))
                    || ast.spec_info(ctx).is_some_and(|(_, spec)| {
                        ast.described_template(enclosing) == Some(spec.template)
                    })
            })
        }) {
            return Ok((ast.decls.lexical_ctx(owner).unwrap_or(enclosing), None));
        }
    }
    Ok((enclosing, None))
}

fn in_lexical_prefix(session: &RequalSession<'_, '_>, d: DeclId, at: Loc) -> bool {
    let decl = session.ast.decls.get(d);
    decl.kind() != DeclKind::Namespace
        && session.ast.decl_extents.rows_of(d).any(|extent| {
            if !extent.qual.is_valid() {
                return false;
            }
            let boundary = if decl.kind() == DeclKind::Enum {
                if extent.body.is_valid() { extent.body.lo } else { extent.own.hi }
            } else if decl.name().kind() == DeclNameKind::Conversion {
                extent.name.lo
            } else {
                extent.name.hi
            };
            contains(session.sm, Span::new(extent.full.lo, boundary), at)
        })
}

#[derive(Clone, Copy)]
struct FriendSuffix {
    target: Option<DeclId>,
    lexical: Option<DeclId>,
    namespace_target: bool,
    exception: Option<Span>,
}

fn friend_suffix_at(session: &RequalSession<'_, '_>, at: Loc) -> Option<FriendSuffix> {
    let ast = session.ast;
    let positions = session.qualified_friend_suffixes.get_or_init(|| {
        Positions::new(
            session.sm,
            ast.decl_extents.iter().filter_map(|(owner, extent)| {
                if !extent.qual.is_valid() {
                    return None;
                }
                let decl = ast.decls.get(owner);
                let range = Span::new(extent.name.hi, extent.own.hi);
                let (target, lexical) = if decl.kind() == DeclKind::Friend {
                    let d = match ast.decls.friend_target(owner) {
                        FriendTarget::Decl(d) => d,
                        FriendTarget::Type { .. } => {
                            return Some((
                                range,
                                FriendSuffix {
                                    target: None,
                                    lexical: None,
                                    namespace_target: false,
                                    exception: None,
                                },
                            ));
                        }
                    };
                    (ast.template_info(d).and_then(|info| info.pattern).unwrap_or(d), decl.ctx())
                } else if decl.kind().is_function() && decl.misc().friend() != FriendKind::None {
                    (owner, ast.decls.lexical_ctx(owner))
                } else {
                    return None;
                };
                let target_context = ast.redecl_context(ast.decls.get(target).ctx()?);
                let namespace = matches!(
                    ast.decls.get(target_context).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                );
                let exception = if namespace {
                    None
                } else {
                    friend_exception_operand(session, owner, target, range)
                };
                Some((
                    range,
                    FriendSuffix {
                        target: (ast.decls.get(target).misc().friend() != FriendKind::Undeclared)
                            .then_some(target),
                        lexical,
                        namespace_target: namespace,
                        exception,
                    },
                ))
            }),
        )
    });
    positions.at(session.sm, at).next().map(|(_, suffix)| suffix)
}

fn friend_exception_operand(
    session: &RequalSession<'_, '_>,
    owner: DeclId,
    target: DeclId,
    suffix: Span,
) -> Option<Span> {
    let ast = session.ast;
    // Clang's late-parsed exception specifier uses the befriending
    // context even when the rest of the suffix names a class member.
    ast.decls
        .written_decl_type(owner)
        .into_iter()
        .chain(ast.decls.get(target).ty())
        .filter_map(|ty| ast.types.proto_of(ast.types.desugar_top(ty).ty()))
        .find_map(|proto| {
            let ExcSpec::NoexceptExpr { expr, .. } = ast.types.exc_spec(proto) else { return None };
            let end = session.sm.expansion_loc(ast.end_loc(expr));
            contains(session.sm, suffix, end)
                .then(|| Span::new(ast.begin_loc(expr), end.with_offset(1)))
        })
}

fn lookup_kind(
    ast: &Ast,
    id: WrittenRefId,
    row: &WrittenRef,
    declarative: bool,
) -> Result<(LookupKind, bool), RequalReason> {
    use RequalReason as R;
    if row.flags & REF_DEPENDENT != 0 || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0 {
        return Err(R::DependentName);
    }
    if row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0 {
        return Err(R::NoEvidence);
    }
    match row.how {
        RefLookup::Injected => return Err(R::InjectedClassName),
        RefLookup::Adl | RefLookup::Both => return Err(R::HiddenEntity),
        RefLookup::Member => return Err(R::NotNamespaceMember),
        _ => {}
    }
    let friend_kind = ast.written_refs.declared(id).and_then(|d| {
        let entity = row.entity?;
        (ast.decls.get(d).kind() == DeclKind::Friend).then(|| ast.decls.get(entity).kind())
    });
    let friend_function = friend_kind.is_some_and(is_function_name);
    let needs_ownership = matches!(row.role, RefRole::Redecl | RefRole::SpecTarget)
        || friend_function
        || friend_kind == Some(DeclKind::ClassTemplate);
    let kind = match row.role {
        RefRole::Expr | RefRole::Type | RefRole::Template | RefRole::Concept => {
            LookupKind::Ordinary
        }
        RefRole::Base => LookupKind::Type,
        RefRole::Nns => LookupKind::Nested,
        RefRole::Elaborated if friend_function => LookupKind::Ordinary,
        RefRole::Elaborated => LookupKind::Tag,
        RefRole::UsingDecl if declarative => LookupKind::All,
        RefRole::UsingDirective | RefRole::NamespaceAlias if declarative => LookupKind::Namespace,
        RefRole::SpecTarget | RefRole::Redecl if declarative => LookupKind::Ordinary,
        RefRole::UsingDecl
        | RefRole::UsingDirective
        | RefRole::NamespaceAlias
        | RefRole::SpecTarget
        | RefRole::Redecl => return Err(R::DeclarativeRow),
        RefRole::Operator | RefRole::UdSuffix => return Err(R::NoNameToken),
        _ => return Err(R::UnsupportedForm),
    };
    Ok((kind, needs_ownership))
}

fn written_name(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    terminal: &WrittenRef,
) -> Result<WrittenName, RequalReason> {
    use RequalReason as R;
    let refs = &session.ast.written_refs;
    let mut tokens = vec![terminal.range];
    let mut current = id;
    let mut dependent = false;
    let mut inexact = false;
    let (start, rooted) = loop {
        let row = refs.get(current);
        dependent |=
            row.flags & REF_DEPENDENT != 0 || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0;
        inexact |= row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0;
        if refs.tilde(current).is_some() {
            return Err(R::NoNameToken);
        }
        if !row.range.lo.is_file() || !row.range.hi.is_file() {
            return Err(if current == id && row.role != RefRole::Nns {
                R::InsideMacroInvocation
            } else {
                written_macro(session, row.range.lo)
                    .map_or(R::InsideMacroInvocation, R::QualifierIsMacro)
            });
        }
        match row.qualifier.link() {
            QualLink::None => break (row.range.lo, false),
            QualLink::Global => break (refs.global_colon(current).ok_or(R::NoEvidence)?, true),
            QualLink::Specifier => return Err(R::UnsupportedForm),
            QualLink::Entry(q) if q.index() < current.index() => {
                current = q;
                tokens.push(refs.get(q).range);
            }
            QualLink::Entry(_) => return Err(R::NoEvidence),
        }
    };
    let end = if terminal.role == RefRole::Nns {
        refs.get(session.written_terminal(id)).range.hi
    } else {
        terminal.range.hi
    };
    let raw = lex_written_name(session, Span::new(start, end), terminal.range.hi)?;
    if dependent {
        return Err(R::DependentName);
    }
    if inexact {
        return Err(R::NoEvidence);
    }
    let mut spelled = Vec::new();
    let mut punct = rooted;
    for token in raw {
        if punct {
            if token.kind != TokKind::Punct(Punct::ColonColon) {
                return Err(R::UnsupportedForm);
            }
        } else {
            let TokKind::Identifier(name) = token.kind else { return Err(R::NoNameToken) };
            if tokens.pop() != Some(token.span) {
                return Err(R::UnsupportedForm);
            }
            spelled.push(name);
        }
        punct = !punct;
    }
    if !tokens.is_empty() || !punct {
        return Err(R::UnsupportedForm);
    }
    let terminal = spelled.pop().ok_or(R::NoNameToken)?;
    Ok(WrittenName { start, rooted, qualifier: spelled, terminal })
}

fn lex_written_name(
    session: &RequalSession<'_, '_>,
    extent: Span,
    lookup_end: Loc,
) -> Result<Vec<Token>, RequalReason> {
    use RequalReason as R;
    if !extent.lo.is_file() || !extent.hi.is_file() {
        return Err(R::InsideMacroInvocation);
    }
    let (file, lo, hi) = session.sm.editable_file_range(extent).ok_or(R::NoNameToken)?;
    let bytes = session.sm.text(file).get(lo as usize..hi as usize).ok_or(R::NoNameToken)?;
    let base = Loc::from_raw(extent.lo.to_raw() - lo);
    check_source_site(session, extent, base)?;
    let opts = session.ast.placement_lex_options.ok_or(R::NoEvidence)?;
    if bytes
        .match_indices(['\r', '\n'])
        .any(|(o, _)| precedes_line_splice(bytes, o, opts.trigraphs))
    {
        return Err(R::TriviaInExtent);
    }
    let mut lexer =
        Lexer::new_in_range(session.sm, session.ast.symbols(), file, lo..hi, base, opts);
    lexer.set_record_comments(true);
    lexer.set_keep_comments(false);
    let mut raw = Vec::new();
    loop {
        let token = lexer.next();
        if token.kind == TokKind::Eof {
            break;
        }
        if token.span.lo < lookup_end {
            raw.push(token);
        }
    }
    if !lexer.take_comments().is_empty() {
        return Err(R::TriviaInExtent);
    }
    Ok(raw)
}

fn written_macro(session: &RequalSession<'_, '_>, at: Loc) -> Option<Symbol> {
    let spelling = session.sm.expansion_loc(at);
    let (file, lo) = session.sm.offset_of(spelling)?;
    let hi = session.sm.file_len(file)?;
    let base = Loc::from_raw(spelling.to_raw() - lo);
    let opts = session.ast.placement_lex_options?;
    let token =
        Lexer::new_in_range(session.sm, session.ast.symbols(), file, lo..hi, base, opts).next();
    let TokKind::Identifier(name) = token.kind else { return None };
    matches!(session.ast.macro_state_at(name, spelling), Some(MacroState::Defined(_)))
        .then_some(name)
}

fn is_function_name(kind: DeclKind) -> bool {
    kind.is_function() || kind == DeclKind::FunctionTemplate
}

fn can_unqualify_to_adl(
    session: &RequalSession<'_, '_>,
    original: &WrittenName,
    row: &WrittenRef,
) -> bool {
    (original.rooted || !original.qualifier.is_empty())
        && row.role == RefRole::Expr
        && row.entity.is_some_and(|d| is_function_name(session.ast.decls.get(d).kind()))
        && can_activate_adl(session, row.range.hi)
}

fn can_activate_adl(session: &RequalSession<'_, '_>, end: Loc) -> bool {
    let Some((file, lo)) = session.sm.offset_of(end) else { return true };
    let Some(hi) = session.sm.file_len(file) else { return true };
    let Some(opts) = session.ast.placement_lex_options else { return true };
    let base = Loc::from_raw(end.to_raw() - lo);
    let mut lexer =
        Lexer::new_in_range(session.sm, session.ast.symbols(), file, lo..hi, base, opts);
    let next = lexer.next();
    match next.kind {
        TokKind::Punct(Punct::LParen) => lexer.next().kind != TokKind::Punct(Punct::RParen),
        TokKind::Punct(Punct::Less | Punct::Hash) => true,
        TokKind::Eof => session.sm.include_loc(end).is_valid(),
        TokKind::Identifier(name) => {
            !matches!(session.ast.macro_state_at(name, next.span.lo), Some(MacroState::Undefined))
        }
        _ => false,
    }
}

fn check_source_site(
    session: &RequalSession<'_, '_>,
    extent: Span,
    base: Loc,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let sm = session.sm;
    let pp = session.pp;
    let index = session.source_index()?;
    let (file, offset) = sm.offset_of(extent.lo).ok_or(R::NoEvidence)?;
    let sources = index.sources.files.get(&file).ok_or(R::NoEvidence)?;
    let mut live = sources.instances.iter().copied().filter(|&b| {
        !sm.is_snapshot_prefix_loc(b)
            && !sm.is_partial_entry(b)
            && is_live(sm, pp, b, b.with_offset(offset))
    });
    if sources.precompiled || live.next() != Some(base) || live.next().is_some() {
        return Err(R::NoEvidence);
    }
    let (a, inside) = index.macro_position(extent.lo);
    let (b, end_inside) = index.macro_position(extent.hi);
    if inside || end_inside || a != b {
        return Err(R::InsideMacroInvocation);
    }
    Ok(())
}

fn check_root_boundary(
    session: &RequalSession<'_, '_>,
    start: Loc,
    edit_at: Loc,
    adding: bool,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let (file, offset) = session.sm.offset_of(start).ok_or(R::NoEvidence)?;
    let base = Loc::from_raw(start.to_raw() - offset);
    let len = session.sm.file_len(file).ok_or(R::NoEvidence)?;
    let opts = session.ast.placement_lex_options.ok_or(R::NoEvidence)?;
    let mut cache = session.boundary_tokens.borrow_mut();
    let tokens =
        cache.entry(base).or_insert_with(|| lex_boundary_tokens(session, file, base, len, opts));
    let pos = tokens.partition_point(|t| t.span.lo < start);
    let current = tokens.get(pos).filter(|t| t.span.lo == start).ok_or(R::NoEvidence)?;
    let separated = current.has(TokFlags::LEADING_SPACE) || current.has(TokFlags::START_OF_LINE);
    if !adding && separated {
        return Ok(());
    }
    // Even at the start of the main buffer, a forced include can supply
    // the preceding token.
    let prev = pos.checked_sub(1).and_then(|i| tokens.get(i)).ok_or(R::NoEvidence)?;
    if prev.span.hi > start
        || prev.kind == TokKind::Eod
        || !is_live(session.sm, session.pp, base, prev.span.lo)
    {
        return Err(R::NoEvidence);
    }
    if !adding {
        return match prev.kind {
            TokKind::Identifier(_)
            | TokKind::PpNumber
            | TokKind::CharLit(_)
            | TokKind::StringLit(_)
            | TokKind::RawStringLit(_) => Err(R::QualifierGlues),
            TokKind::Other(_) | TokKind::Unknown => Err(R::NoEvidence),
            _ => Ok(()),
        };
    }
    match prev.kind {
        TokKind::Punct(Punct::Greater | Punct::GreaterGreater | Punct::RParen) => {
            Err(R::QualifierGlues)
        }
        TokKind::Punct(Punct::Colon | Punct::ColonColon) if !separated => Err(R::QualifierGlues),
        TokKind::Identifier(word) => {
            if !matches!(
                word.as_str(session.ast.symbols()),
                "return"
                    | "throw"
                    | "new"
                    | "delete"
                    | "using"
                    | "typename"
                    | "struct"
                    | "class"
                    | "union"
                    | "enum"
                    | "namespace"
                    | "int"
                    | "void"
                    | "char"
                    | "short"
                    | "long"
                    | "signed"
                    | "unsigned"
                    | "bool"
                    | "float"
                    | "double"
                    | "auto"
                    | "const"
                    | "volatile"
                    | "static"
                    | "extern"
                    | "inline"
                    | "typedef"
                    | "wchar_t"
            ) {
                return Err(R::QualifierGlues);
            }
            if [prev.span.lo, edit_at].into_iter().all(|at| {
                matches!(session.ast.macro_state_at(word, at), Some(MacroState::Undefined))
            }) {
                Ok(())
            } else {
                Err(R::NoEvidence)
            }
        }
        TokKind::Other(_) | TokKind::Unknown => Err(R::NoEvidence),
        _ => Ok(()),
    }
}

fn lex_boundary_tokens(
    session: &RequalSession<'_, '_>,
    file: FileId,
    base: Loc,
    len: u32,
    opts: LexOptions,
) -> Vec<Token> {
    let mut lex = Lexer::new_in_range(session.sm, session.ast.symbols(), file, 0..len, base, opts);
    lex.set_keep_comments(false);
    let mut tokens = Vec::new();
    loop {
        let token = lex.next();
        match token.kind {
            TokKind::Eof => break,
            TokKind::Punct(Punct::Hash) if token.has(TokFlags::START_OF_LINE) => {
                lex.set_in_directive(true);
                while !matches!(lex.next().kind, TokKind::Eod | TokKind::Eof) {}
                lex.set_in_directive(false);
                // An include or a conditional can change the previous token.
                tokens.push(Token { kind: TokKind::Eod, ..token });
            }
            _ => tokens.push(token),
        }
    }
    tokens
}

fn found_set(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    kind: LookupKind,
    found: &NsLookupResult,
) -> Option<Vec<(DeclId, DeclId)>> {
    let NsLookupResult::Found(entries) = found else { return None };
    let mut result: Vec<_> = entries
        .iter()
        .map(|e| found_key(ast, lookup, kind, e.decl, e.found))
        .collect::<Option<_>>()?;
    result.sort_unstable();
    result.dedup();
    Some(result)
}

fn found_key(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    kind: LookupKind,
    decl: DeclId,
    found: DeclId,
) -> Option<(DeclId, DeclId)> {
    let found_kind = ast.decls.get(found).kind();
    if kind == LookupKind::Nested
        && matches!(found_kind, DeclKind::Namespace | DeclKind::NamespaceAlias)
    {
        let NsRef::Real(target) = lookup.namespace(NsRef::Real(found)).ok()? else { return None };
        return Some((target, target));
    }
    let raw = match found_kind {
        DeclKind::UsingShadow | DeclKind::NamespaceAlias => found,
        _ => ast.first(found),
    };
    Some((ast.first(decl), raw))
}
