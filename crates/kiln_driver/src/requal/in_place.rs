//! Qualifier admission for a definition whose namespace opening changes in place.

use std::collections::HashSet;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, NamespaceData};
use kiln_ast::lookup::{LookupFlags, LookupKind, NsLookupResult};
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::NsRef;
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{Std, TokKind, is_identifier};
use kiln_parse::keywords::{Keywords, alternative_token};
use kiln_source::Loc;
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;

use super::{
    RequalReason, RequalSession, check_edit_site, found_set, lex_written_name, lookup_kind,
    original_found_set, written_name,
};
use kiln_ast::exact_map::is_before_in_tu;

/// Checks a qualified out-of-line namespace definition at its written site
/// when selected openings of its outermost namespace change to `new_root`.
/// Each selected ID identifies a lexical opening, including a component of
/// a nested-namespace-definition. The caller replaces the outermost name
/// token of that opening and writes the returned path with a leading `::`
/// in the definition's declarator-id. Neither edit moves text.
///
/// This query checks the namespace and the complete declarator lookup set
/// at the original position, including a prior owning declaration. It
/// uses the unit's declaration identities and types. The caller checks
/// other uses and edits independently, including names in the definition's
/// signature and body. The destination root must be new in the unit.
///
/// # Errors
/// The unit lacks applicable source or lookup evidence, the edit is
/// spelled through a macro, or the projected namespace does not provide
/// the same lookup set and ownership.
pub fn respell_out_of_line_in_place(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    openings: &[DeclId],
    new_root: Symbol,
) -> Result<Vec<Symbol>, RequalReason> {
    use RequalReason as R;

    let ast = session.ast;
    if !session.cf.is_empty() || openings.is_empty() {
        return Err(R::UnsupportedForm);
    }
    let refs = &ast.written_refs;
    let row = refs.slice(id.index()..id.index() + 1).first().ok_or(R::NoNameToken)?;
    if row.role != RefRole::Redecl {
        return Err(R::DeclarativeRow);
    }
    let definition = refs.declared(id).ok_or(R::DeclaratorId)?;
    let decl = ast.decls.get(definition);
    let is_definition = match decl.kind() {
        DeclKind::Function => decl.misc().is_definition(),
        DeclKind::Var => ast.is_var_definition(definition),
        _ => false,
    };
    if !is_definition
        || ast.spec_info(definition).is_some()
        || ast.described_template(definition).is_some()
        || decl.misc().friend() != FriendKind::None
    {
        return Err(R::UnsupportedForm);
    }
    let owner = namespace_parent(ast, definition, false).ok_or(R::NotNamespaceMember)?;
    let lexical = namespace_parent(ast, definition, true).ok_or(R::DeclaratorId)?;
    if owner == ast.tu || ast.primary_context(lexical) == owner {
        return Err(R::DeclaratorId);
    }

    let original = written_name(session, id, row)?;
    if original.qualifier.is_empty() || original.terminal != decl.name() {
        return Err(R::DeclaratorId);
    }
    let (kind, _) = lookup_kind(ast, id, row, true)?;
    let lookup = session.original_lookup()?;
    let mut path =
        lookup.path(NsRef::Real(owner)).map_err(|_| R::NoEvidence)?.ok_or(R::UnsupportedForm)?;
    let first = path.first_mut().ok_or(R::NotNamespaceMember)?;
    let old_root = *first;
    *first = new_root;
    let selected = selected_openings(session, openings, old_root, new_root)?;
    verify_owner_path(ast, owner, &selected)?;
    let scopes = check_edit_site(session, id, row, &original, &path, &path, true)?;
    if !scopes.is_only(lexical) && !scopes.is_only(ast.primary_context(lexical)) {
        return Err(R::NoEvidence);
    }
    if lexical != ast.tu
        && (!under_opening(ast, lexical, &selected) || !encloses(ast, lexical, owner))
    {
        return Err(R::QualifierUnstable);
    }
    let expected = original_found_set(session, id, row, &original, (scopes.first, kind))?;
    let projection = OpeningLookup { session, selected, definition, at: row.range.lo };
    let found = projection.find(owner, original.terminal, kind)?;
    let keys = found_set(ast, lookup, kind, &found).ok_or(R::QualifierUnstable)?;
    if keys != expected || !keys.iter().any(|&(d, _)| d == ast.first(definition)) {
        return Err(R::QualifierUnstable);
    }
    Ok(path)
}

fn selected_openings(
    session: &RequalSession<'_, '_>,
    openings: &[DeclId],
    old_root: Symbol,
    new_root: Symbol,
) -> Result<HashSet<DeclId>, RequalReason> {
    use RequalReason as R;

    let ast = session.ast;
    let opts = ast.placement_lex_options.ok_or(R::NoEvidence)?;
    let spelling = new_root.as_str(ast.symbols());
    let keywords = Keywords::with_std(
        ast.symbols(),
        opts.gnu,
        opts.std >= Std::Cxx11,
        opts.std >= Std::Cxx26,
        22,
    );
    if !is_identifier(spelling)
        || !keywords.is_ident(new_root)
        || alternative_token(spelling).is_some()
    {
        return Err(R::UnsupportedForm);
    }
    if ast.lookup_local(ast.tu, DeclName::ident(new_root)).iter().next().is_some() {
        return Err(R::QualifierUnstable);
    }
    let mut selected = HashSet::new();
    for &opening in openings {
        let mut root = ast.namespace_def(opening).ok_or(R::UnsupportedForm)?;
        while root.parent != ast.tu {
            root = ast.namespace_def(root.parent).ok_or(R::UnsupportedForm)?;
        }
        if ast.decls.get(root.decl).name() != DeclName::ident(old_root)
            || ast
                .decls
                .namespace(ast.primary_context(root.decl))
                .is_some_and(NamespaceData::is_inline)
            || root.rbrace.is_none()
        {
            return Err(R::UnsupportedForm);
        }
        let name = root.name.ok_or(R::UnsupportedForm)?;
        let raw = lex_written_name(session, name, name.hi)?;
        if !matches!(raw.as_slice(), [token] if token.kind == TokKind::Identifier(old_root) && token.span == name)
        {
            return Err(R::UnsupportedForm);
        }
        match ast.macro_state_at(new_root, name.lo) {
            Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(new_root)),
            Some(MacroState::Undefined) => {}
            None => return Err(R::NoEvidence),
        }
        selected.insert(root.decl);
    }
    Ok(selected)
}

/// The innermost namespace on the declaration's ownership or lexical path.
/// A class or block instead of a namespace cannot host this edit.
fn namespace_parent(ast: &Ast, d: DeclId, lexical: bool) -> Option<DeclId> {
    let mut at = if lexical { ast.decls.lexical_ctx(d) } else { ast.decls.get(d).ctx() };
    while let Some(ctx) = at {
        match ast.decls.get(ctx).kind() {
            DeclKind::Namespace | DeclKind::TranslationUnit => {
                return Some(if lexical { ctx } else { ast.primary_context(ctx) });
            }
            DeclKind::LinkageSpec | DeclKind::Export => at = ast.decls.lexical_ctx(ctx),
            _ => return None,
        }
    }
    None
}

/// Each retained qualifier component must denote one directly nested
/// namespace. An alternate through an inline set can be invisible to the
/// original spelling (which might use an alias) and ambiguous in the new one.
fn verify_owner_path(
    ast: &Ast,
    mut child: DeclId,
    selected: &HashSet<DeclId>,
) -> Result<(), RequalReason> {
    use RequalReason as R;

    while child != ast.tu {
        let parent = namespace_parent(ast, child, false).ok_or(R::NoEvidence)?;
        if parent != ast.tu {
            let name = ast.decls.get(child).name();
            if ast.lookup_local(parent, name).iter_with_flags().any(|(d, flags)| {
                flags.contains(LookupFlags::VIA_INLINE)
                    || ast.decls.get(d).kind() != DeclKind::Namespace
                    || ast.primary_context(d) != child
            }) {
                return Err(R::QualifierUnstable);
            }
        }
        for opening in ast.redecls_of(child) {
            if under_opening(ast, opening, selected)
                && namespace_parent(ast, opening, true)
                    .is_none_or(|lexical| ast.primary_context(lexical) != parent)
            {
                return Err(R::NoEvidence);
            }
        }
        child = parent;
    }
    Ok(())
}

fn encloses(ast: &Ast, lexical: DeclId, mut owner: DeclId) -> bool {
    let parent = ast.primary_context(lexical);
    while let Some(upper) = namespace_parent(ast, owner, false) {
        if upper == parent {
            return true;
        }
        if upper == ast.tu {
            break;
        }
        owner = upper;
    }
    false
}

fn under_opening(ast: &Ast, mut at: DeclId, selected: &HashSet<DeclId>) -> bool {
    while let Some(opening) = ast.namespace_def(at) {
        if selected.contains(&opening.decl) || selected.contains(&opening.first_decl) {
            return true;
        }
        at = opening.parent;
    }
    false
}

struct OpeningLookup<'a, 'b, 'c> {
    session: &'a RequalSession<'b, 'c>,
    selected: HashSet<DeclId>,
    definition: DeclId,
    at: Loc,
}

impl OpeningLookup<'_, '_, '_> {
    fn find(
        &self,
        owner: DeclId,
        name: DeclName,
        kind: LookupKind,
    ) -> Result<NsLookupResult, RequalReason> {
        use RequalReason as R;
        let ast = self.session.ast;
        if self.has_using(owner, name) {
            return Err(R::NoEvidence);
        }
        let vis = ast.module_visibility();
        let mut direct = Vec::new();
        for (entry, flags) in ast.lookup_local(owner, name).iter_with_flags() {
            if flags.contains(LookupFlags::ADL_ONLY) {
                continue;
            }
            if flags.contains(LookupFlags::VIA_INLINE)
                || ast.shadow_using(entry).is_some()
                || ast.decls.get(entry).kind() == DeclKind::Using
            {
                // Projecting a using-declaration or an inline set can
                // change which declarations that entry stands for.
                return Err(R::NoEvidence);
            }
            let mut earlier = Vec::new();
            let mut kept = false;
            for raw in ast.redecls_of(entry) {
                let decl = ast.decls.get(raw);
                let carried = raw == self.definition
                    || namespace_parent(ast, raw, true).is_some_and(|ns| {
                        ast.primary_context(ns) == owner && under_opening(ast, ns, &self.selected)
                    });
                if !carried {
                    kept = true;
                    continue;
                }
                if ast.modules.owner(raw).unit != 0
                    || decl.has(DeclFlags::INVALID)
                    || decl.misc().friend() != FriendKind::None
                    || decl.misc().local_extern()
                    || self
                        .session
                        .sm
                        .offset_of(self.session.sm.expansion_loc(decl.loc()))
                        .is_none()
                {
                    return Err(R::NoEvidence);
                }
                if raw != self.definition && is_before_in_tu(self.session.sm, decl.loc(), self.at) {
                    earlier.push(raw);
                }
            }
            if !earlier.is_empty() && kept {
                return Err(R::QualifierUnstable);
            }
            direct.extend(earlier);
        }
        // An own-set with a prior declaration of the definition stops the
        // qualified using-directive search. Keep normal name hiding, lookup
        // filtering and overload classification on the remaining candidates.
        let filtered = ast.filter_lookup(
            direct,
            kind,
            &mut |d| ast.accept_lookup(d, kind, ast.lang_c),
            &mut |d| ast.module_visible_redecl(d, &vis),
        );
        Ok(ast.classify_ns_lookup(&filtered, kind))
    }

    fn has_using(&self, owner: DeclId, name: DeclName) -> bool {
        let ast = self.session.ast;
        let mut contexts: Vec<_> = ast
            .redecls_of(owner)
            .filter(|&opening| under_opening(ast, opening, &self.selected))
            .collect();
        while let Some(ctx) = contexts.pop() {
            for d in ast.members(ctx) {
                let decl = ast.decls.get(d);
                match decl.kind() {
                    DeclKind::Export | DeclKind::LinkageSpec => contexts.push(d),
                    DeclKind::Using | DeclKind::UsingEnum
                        if (decl.name() == name
                            || ast.using_shadows(d).any(|s| ast.decls.get(s).name() == name))
                            && is_before_in_tu(self.session.sm, decl.loc(), self.at) =>
                    {
                        return true;
                    }
                    _ => {}
                }
            }
        }
        false
    }
}
