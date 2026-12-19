//! Semantic certificate for one namespace-scope using-declaration (WP-5215).

use crate::front_end::FrontEnd;
use crate::placement::{Placement, PlacementReason, placement_admissible_with_base};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::decl_order::tu_cmp;
use kiln_ast::lookup::{LookupFlags, LookupKind, NsLookupResult, is_tag_kind};
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsCounterfactual, NsViewError};
use kiln_ast::{Ast, DeclId};
use kiln_lex::TokKind;
use kiln_pp::{IncOutcome, RecordFlags};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, SourceManager};
use std::cmp::Ordering;
use std::iter;

/// A certified insertion in the finished observer translation unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsingDeclPlacement {
    /// The namespace opening and adjacent declarations at the paste.
    pub placement: Placement,
    /// The declaration as found at the insertion point.
    pub target: DeclId,
    /// The matching identifier occurrences checked before the insertion,
    /// in delivery order. Locations belong to this observer.
    pub checked: Vec<Loc>,
}

/// Why a using-declaration could not be certified in this observer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsingDeclReason {
    /// The bytes are not a namespace member boundary.
    Placement(PlacementReason),
    /// The observer lacks a complete textual parse or usable lookup evidence.
    IncompleteObserver,
    /// The observer uses features whose implicit lookups are not covered.
    UnsupportedObserver,
    /// The target or the spelling of its name is outside this proof.
    UnsupportedTarget,
    /// The preprocessor can expand a token of the proposed declaration.
    MacroSpelling(Symbol),
    /// The macro state of a token of the proposed declaration is unknown.
    UnknownMacroState(Symbol),
    /// A token of the proposed declaration is poisoned at the insertion.
    PoisonedSpelling(Symbol, Loc),
    /// Exact lookup at the insertion point lacked evidence.
    TargetLookup(NsViewError),
    /// The qualified-id does not find exactly the requested entity at the paste.
    TargetBinding,
    /// A declaration in the destination conflicts with the import.
    Conflict(DeclId),
    /// Coexistence with a same-name declaration could not be certified.
    UnprovedConflict(DeclId),
    /// Lookup at this delivered token or pragma might change. A dependent
    /// use can be written before the paste and resolved after it.
    UnprovedLookup(Loc),
    /// The unit was parsed with its namespace layout declined
    /// (`FrontEndOptions::ns_layout` off, WP-5457;
    /// `ast.written_refs.ns_layout_declined()`): nothing is certified or
    /// refused on its evidence. Says nothing about the source.
    LayoutNotRecorded,
}

/// Checks an insertion of `using ::path::name;` into one finished observer
/// TU. The last identifier is the name of `entity`. An empty `path` means
/// `using ::name;`. The path components and entity belong to `fe`.
///
/// Requires declaration extents, written refs, preprocessing record and
/// token table. The certificate concerns the declaration insertion with
/// other preprocessed tokens and position-dependent answers fixed. Check
/// any byte-layout effects of the actual edit separately. For a header,
/// run this query independently in every observer TU affected by the edit.
///
/// # Errors
/// Returns the first refused placement, target binding, conflict, or
/// potential affected lookup in this observer.
pub fn using_decl_admissible(
    fe: &FrontEnd<'_, '_>,
    file: FileId,
    offset: u32,
    path: &[Symbol],
    entity: DeclId,
) -> Result<UsingDeclPlacement, UsingDeclReason> {
    use UsingDeclReason as R;
    if fe.ast.written_refs.ns_layout_declined() {
        return Err(UsingDeclReason::LayoutNotRecorded);
    }
    let pp = fe.pp.record().ok_or(R::Placement(PlacementReason::NoRecord))?;
    let (placement, base) =
        placement_admissible_with_base(fe.ast, fe.sm, pp, file, offset).map_err(R::Placement)?;
    let at = base.with_offset(offset);
    let tokens = fe.token_table.ok_or(R::IncompleteObserver)?;
    let ast = fe.ast;
    let gaps = pp.gaps();
    if fe.diags.error_count() != 0
        || tokens.delivered() != fe.tokens
        || !ast.written_refs.is_on()
        || gaps.contains(RecordFlags::RESTORED)
        || gaps.contains(RecordFlags::IMPORTED)
        || pp.incs().iter().any(|inc| inc.outcome == IncOutcome::Imported)
        || ast.modules.active
        || ast.modules.units.len() > 1
        || fe.parse_options.ns_token_rewrites.is_some()
    {
        return Err(R::IncompleteObserver);
    }
    if !fe.lang.cplusplus || fe.parse_options.reflection {
        return Err(R::UnsupportedObserver);
    }
    let name = import_name(fe, entity)?;
    if path.iter().any(|s| s.index() as usize >= fe.interner.len()) {
        return Err(R::UnsupportedTarget);
    }
    for symbol in iter::once(fe.interner.intern("using")).chain(path.iter().copied()).chain([name])
    {
        check_macro_spelling(ast, fe.sm, symbol, at, fe.pp.poisoned_at(symbol))?;
    }
    let name = DeclName::ident(name);
    let lookup =
        NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).map_err(R::TargetLookup)?;
    let answer = lookup
        .lookup(at, placement.opening, path, true, name, LookupKind::All)
        .map_err(R::TargetLookup)?
        .ok_or(R::TargetBinding)?;
    let NsLookupResult::Found(found) = answer.found else { return Err(R::TargetBinding) };
    let [target] = found.as_slice() else { return Err(R::TargetBinding) };
    if ast.first(target.decl) != ast.first(entity) {
        return Err(R::TargetBinding);
    }
    let destination = ast.primary_context(placement.opening);
    if in_std(destination, ast.tu, fe.interner.get("std"), |scope| {
        let decl = ast.decls.get(scope);
        Some((decl.ctx()?, decl.name().as_ident()))
    }) {
        // Language facilities also look up named library types in std.
        return Err(R::UnsupportedObserver);
    }
    check_conflicts(ast, destination, name, target.decl)?;
    let checked = check_occurrences(fe, tokens, at, target.decl, name)?;
    Ok(UsingDeclPlacement { placement, target: target.decl, checked })
}

impl FrontEnd<'_, '_> {
    /// Checks an insertion in this observer. See [`using_decl_admissible`].
    ///
    /// # Errors
    /// Returns the first condition that prevents certification here.
    pub fn using_decl_admissible(
        &self,
        file: FileId,
        offset: u32,
        path: &[Symbol],
        entity: DeclId,
    ) -> Result<UsingDeclPlacement, UsingDeclReason> {
        using_decl_admissible(self, file, offset, path, entity)
    }
}

fn import_name(fe: &FrontEnd<'_, '_>, entity: DeclId) -> Result<Symbol, UsingDeclReason> {
    use UsingDeclReason as R;
    let ast = fe.ast;
    if entity.index() == 0 || entity.index() as usize > ast.decls.len() {
        return Err(R::UnsupportedTarget);
    }
    let decl = ast.decls.get(entity);
    if decl.has(DeclFlags::INVALID)
        || !matches!(
            decl.kind(),
            DeclKind::Function
                | DeclKind::FunctionTemplate
                | DeclKind::Var
                | DeclKind::VarTemplate
                | DeclKind::CXXRecord
                | DeclKind::ClassTemplate
                | DeclKind::Enum
                | DeclKind::EnumConstant
                | DeclKind::Typedef
                | DeclKind::TypeAlias
                | DeclKind::TypeAliasTemplate
        )
    {
        return Err(R::UnsupportedTarget);
    }
    let name = decl.name().as_ident().ok_or(R::UnsupportedTarget)?;
    let spelling = fe.interner.as_str(name);
    if implicit_lookup_name(spelling) || spelling.starts_with('_') {
        return Err(R::UnsupportedTarget);
    }
    Ok(name)
}

fn implicit_lookup_name(name: &str) -> bool {
    // Implicit namespace lookup can reach an introduction from another
    // namespace through a using-directive, including a directive in std.
    // The remaining tokenless operations use typed operator/constructor
    // names or look up members on a class. Reflection has its own guard.
    matches!(
        name,
        // Range-for and structured bindings.
        "begin" | "end" | "get" | "tuple_size" | "tuple_element"
        // List initialization and RTTI.
        | "initializer_list" | "type_info" | "bad_cast" | "bad_typeid"
        // Coroutine lowering.
        | "coroutine_traits" | "coroutine_handle" | "nothrow" | "nothrow_t"
        // Built-in source location and comparison categories.
        | "source_location" | "strong_ordering" | "weak_ordering" | "partial_ordering"
        // Allocation and deallocation.
        | "align_val_t" | "destroying_delete_t" | "type_identity"
        | "bad_alloc" | "bad_array_new_length"
        // Entry-point, standard namespace and library-builtin type lookup.
        | "main" | "std" | "FILE"
    )
}

pub(crate) fn check_macro_spelling(
    ast: &Ast,
    sm: &SourceManager,
    symbol: Symbol,
    at: Loc,
    poison: Option<Loc>,
) -> Result<(), UsingDeclReason> {
    if let Some(loc) = poison
        && (sm.offset_of(sm.expansion_loc(loc)).is_none()
            || tu_cmp(sm, loc, at) != Ordering::Greater)
    {
        return Err(UsingDeclReason::PoisonedSpelling(symbol, loc));
    }
    match ast.macro_state_at_checked(symbol, at) {
        Err(_) => Err(UsingDeclReason::LayoutNotRecorded),
        Ok(Some(MacroState::Undefined)) => Ok(()),
        Ok(Some(MacroState::Defined(_))) => Err(UsingDeclReason::MacroSpelling(symbol)),
        Ok(None) => Err(UsingDeclReason::UnknownMacroState(symbol)),
    }
}

pub(crate) fn in_std<N: Copy + Eq>(
    mut scope: N,
    root: N,
    std: Option<Symbol>,
    parent_and_name: impl Fn(N) -> Option<(N, Option<Symbol>)>,
) -> bool {
    let Some(std) = std else { return false };
    while let Some((parent, name)) = parent_and_name(scope) {
        if parent == root {
            return name == Some(std);
        }
        scope = parent;
    }
    false
}

fn check_conflicts(
    ast: &Ast,
    destination: DeclId,
    name: DeclName,
    target: DeclId,
) -> Result<(), UsingDeclReason> {
    use UsingDeclReason as R;
    // The namespace's final direct table includes reopenings and later
    // declarations. An import must coexist with those too.
    // A replaced shadow may no longer appear there. Its written using
    // declaration is still evidence of a potential conflict at the paste.
    if let Some(other) = ast.decls.ids().find(|&d| {
        let decl = ast.decls.get(d);
        decl.name() == name
            && matches!(
                decl.kind(),
                DeclKind::Using | DeclKind::UnresolvedUsingIfExists | DeclKind::UsingShadow
            )
            && decl.ctx().is_some_and(|c| ast.primary_context(ast.redecl_context(c)) == destination)
    }) {
        return Err(R::UnprovedConflict(other));
    }
    for (other, flags) in ast.lookup_local(destination, name).iter_with_flags() {
        let existing = ast.strip_shadow(other);
        if ast.first(existing) == ast.first(target) {
            continue;
        }
        if flags.contains(LookupFlags::VIA_INLINE) || flags.contains(LookupFlags::ADL_ONLY) {
            return Err(R::UnprovedConflict(other));
        }
        let target_kind = ast.decls.get(target).kind();
        let existing_kind = ast.decls.get(existing).kind();
        if target_kind == DeclKind::Function && existing_kind == DeclKind::Function {
            match distinct_overload(ast, target, existing) {
                Some(true) => continue,
                Some(false) => return Err(R::Conflict(other)),
                None => return Err(R::UnprovedConflict(other)),
            }
        }
        if is_tag_kind(target_kind) && is_tag_kind(existing_kind)
            || (target_kind == DeclKind::Var && existing_kind == DeclKind::Var)
        {
            return Err(R::Conflict(other));
        }
        return Err(R::UnprovedConflict(other));
    }
    Ok(())
}

fn distinct_overload(ast: &Ast, a: DeclId, b: DeclId) -> Option<bool> {
    if [a, b].into_iter().any(|d| {
        ast.is_extern_c(d)
            || ast.described_template(d).is_some()
            || ast.spec_info(d).is_some()
            || ast.templates.trailing_requires.get(d).is_some()
            || !ast.pass_object_size_params(d).is_empty()
    }) {
        return None;
    }
    let proto = |d| ast.decls.get(d).ty().and_then(|t| ast.types.proto(ast.types.canonical(t)));
    let (a, b) = (proto(a)?, proto(b)?);
    let (ap, bp) = (ast.types.params(a), ast.types.params(b));
    Some(
        a.variadic() != b.variadic()
            || ap.len() != bp.len()
            || ap.iter().zip(bp).any(|(&a, &b)| !ast.types.same_type(a, b)),
    )
}

fn check_occurrences(
    fe: &FrontEnd<'_, '_>,
    tokens: &kiln_parse::TokenTable,
    at: Loc,
    target: DeclId,
    name: DeclName,
) -> Result<Vec<Loc>, UsingDeclReason> {
    use UsingDeclReason as R;
    let ast = fe.ast;
    let sym = name.as_ident().expect("an import has an identifier");
    if let Some(&(_, loc)) = tokens.pragma_identifiers().iter().find(|&&(s, _)| s == sym) {
        return Err(R::UnprovedLookup(loc));
    }
    // Substitution can consult a namespace after the insertion even when
    // all tokens of the name precede it. Without a complete per-pattern
    // proof, only the target's own introducing name is certified then.
    let has_deferred = ast.decls.ids().any(|d| {
        let decl = ast.decls.get(d);
        decl.loc().is_valid()
            && decl.kind() != DeclKind::BuiltinTemplate
            && (decl.has(DeclFlags::DEPENDENT_CTX) || ast.template_info(d).is_some())
    });
    let first = ast.first(target);
    let introduction = ast.decls.get(first).loc();
    let introduces_target = ast.decl_qualifier(first).is_none()
        && ast.decls.lexical_ctx(first).is_some_and(|ctx| {
            matches!(
                ast.decls.get(ast.redecl_context(ctx)).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            )
        });
    let mut checked = Vec::new();
    for token in tokens.rows().iter().filter(|token| token.kind() == TokKind::Identifier(sym)) {
        let loc = token.loc();
        let expansion = fe.sm.expansion_loc(loc);
        if !expansion.is_file() || fe.sm.offset_of(expansion).is_none() {
            return Err(R::UnprovedLookup(loc));
        }
        if tu_cmp(fe.sm, loc, at) != Ordering::Less
            || (has_deferred && !(introduces_target && loc == introduction))
        {
            return Err(R::UnprovedLookup(loc));
        }
        checked.push(loc);
    }
    Ok(checked)
}
