//! Macro-produced namespace opening report (spec/ast.md §4.3.1).
//!
//! Read-only per-TU query [`ns_macro_openings`] listing every macro-produced
//! opening of a namespace (and of namespaces nested in it), the declarations
//! lexically inside each opening, and the entities declared outside the macro
//! openings that the opening pins in the retained namespace.

use std::cmp::Ordering;

use kiln_source::fx::FxHashSet;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use crate::Ast;
use crate::decl::{CtorInitKind, DeclFlags, DeclKind, EnumData, FriendTarget, TemplLinkKind};
use crate::expr::{CastKind, ExprKind, GenericControl, TypeidOperand};
use crate::ids::{
    ArgListId, DeclId, ExprId, NnsId, ProfileId, QualType, StmtId, TemplateNameId,
    TemplateParamListId, TypeId,
};
use crate::ns_lookup::NsViewError;
use crate::stmt::StmtKind;
use crate::templates::{Requirement, SpecKind};
use crate::types::{
    ArgView, ExcSpec, ExprOperand, Nns, TemplateArg, TemplateName, TypeOfOperand, TypeView,
};
use crate::written_ref_coverage::{
    LocSource, TokenOrigin, TuLocOrder, WrittenRefCoverage, tripwire_canon,
};
use crate::written_refs::{QualLink, REF_BUILTIN, RefRole, WrittenRefId};

const CHAIN_BOUND: usize = 256;
const TYPE_DEPTH_BOUND: u32 = 128;
const EXPR_DEPTH_BOUND: u32 = 256;

/// One macro-produced opening of a queried namespace (or a nested namespace)
/// together with its lexical members and the entities it pins (spec/ast.md
/// §4.3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroOpening {
    /// The macro-produced `Namespace` declaration opening.
    pub opening: DeclId,
    /// Macro invoked at the outermost expansion site.
    pub macro_name: Symbol,
    /// File location of that outermost invocation.
    pub site: Loc,
    /// Spelling location of the opening's name, keyword, or brace token inside
    /// the `#define` that wrote it.
    pub spelled: Loc,
    /// Declarations lexically inside `opening` (R1).
    pub members: Vec<DeclId>,
    /// Entities declared outside the macro openings pinned by `opening`
    /// (R2–R5).
    pub pins: Vec<MacroPin>,
}

/// One entity pinned in the retained namespace by a macro-produced opening
/// (spec/ast.md §4.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MacroPin {
    /// Canonical first declaration of the pinned namespace-scope entity.
    pub decl: DeclId,
    /// Why the macro opening pins `decl`.
    pub why: PinWhy,
    /// File location where the pinning construct or reference is spelled
    /// (the argument file token for [`PinWhy::NamedByArgument`], or the
    /// `#define` / source token for body, specialization, and redeclaration
    /// pins).
    pub at: Loc,
}

/// Reason a macro-produced opening pins an entity declared outside the macro
/// openings (spec/ast.md §4.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PinWhy {
    /// Explicit or partial specialization or explicit instantiation pins its
    /// primary template (for a member specialization, the outermost enclosing
    /// namespace-scope primary; R2).
    Specializes,
    /// Redeclaration, definition, or out-of-line member definition (`X::f`)
    /// pins the entity first declared elsewhere in the namespace (R3).
    Redeclares,
    /// Written reference spelled in a macro replacement list resolving to a
    /// declaration of the namespace outside the macro openings (R4).
    NamedByBody,
    /// Written reference spelled in a macro argument (file text) resolving to
    /// a declaration of the namespace outside the macro openings, which may
    /// instead be requalified (R4).
    NamedByArgument,
}

/// Reports every macro-produced opening of `ns` (and of namespaces nested in
/// `ns`) in TU order, with its lexical members and pinned entities
/// (spec/ast.md §4.3.1, rules R1–R7).
///
/// Fails closed with [`NsViewError::MacroStateUnknown`] when written-reference
/// rows or macro-expansion evidence is missing or incomplete (R7).
pub fn ns_macro_openings(ast: &Ast, ns: DeclId) -> Result<Vec<MacroOpening>, NsViewError> {
    if (ns.index() as usize) > ast.decls.len() {
        return Err(NsViewError::NoSuchDecl(ns));
    }
    let resolved = ast.resolve_alias(ns);
    if ast.decls.get(resolved).kind() != DeclKind::Namespace {
        return Err(NsViewError::NotANamespace(ns));
    }
    let root_ns = ast.first(resolved);

    if !ast.written_refs.is_on() || !ast.decl_extents.is_on() {
        return Err(NsViewError::MacroStateUnknown);
    }
    let Some(table) = ast.written_refs.ns_layout.as_deref().filter(|t| t.ready && t.runs_known())
    else {
        return Err(NsViewError::MacroStateUnknown);
    };

    let scope_namespaces = collect_nested_namespaces(ast, root_ns);
    let mut all_macro_openings: FxHashSet<DeclId> = FxHashSet::default();
    for &ns_primary in &scope_namespaces {
        for o in ast.redecls_of(ns_primary) {
            if ast.decls.get(o).has(DeclFlags::IMPLICIT) {
                continue;
            }
            if table.macro_opening(o).is_some() {
                all_macro_openings.insert(o);
            }
        }
    }
    if all_macro_openings.is_empty() {
        return Ok(Vec::new());
    }

    // All namespace openings that are macro-produced or lexically nested inside
    // one, so declarations inside any macro opening are distinguished from
    // declarations outside them.
    let mut macro_opening_set = all_macro_openings.clone();
    for &o in &all_macro_openings {
        collect_lexical_nested_openings(ast, o, &mut macro_opening_set);
    }

    // Report outermost macro-produced openings within `scope_namespaces` (a
    // nested namespace opening inside an already macro-produced opening of `ns`
    // is covered as part of its enclosing macro opening).
    let mut top_openings: Vec<DeclId> = all_macro_openings
        .iter()
        .copied()
        .filter(|&o| !has_ancestor_in(ast, o, &all_macro_openings))
        .collect();
    top_openings.sort_by(|&a, &b| {
        let sa = table.macro_opening(a).map(|c| c.site);
        let sb = table.macro_opening(b).map(|c| c.site);
        match (sa, sb) {
            (Some(la), Some(lb)) => table.loc_order.cmp_in_tu(la, lb).then_with(|| a.cmp(&b)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a.cmp(&b),
        }
    });

    let loc_src = LocSource::Order(&table.loc_order);
    let cached = table.coverage.get_or_init(|| WrittenRefCoverage::build(ast, loc_src));
    let owned;
    let coverage: &WrittenRefCoverage = if cached.len() == ast.written_refs.len() {
        cached
    } else {
        owned = WrittenRefCoverage::build(ast, loc_src);
        &owned
    };

    let scope = OpeningScope {
        root_ns,
        scope_namespaces: &scope_namespaces,
        macro_opening_set: &macro_opening_set,
    };
    let mut out = Vec::with_capacity(top_openings.len());
    for o in top_openings {
        out.push(analyze_macro_opening(ast, table, coverage, loc_src, o, scope)?);
    }

    Ok(out)
}

#[derive(Clone, Copy)]
struct OpeningScope<'a> {
    root_ns: DeclId,
    scope_namespaces: &'a FxHashSet<DeclId>,
    macro_opening_set: &'a FxHashSet<DeclId>,
}

fn analyze_macro_opening(
    ast: &Ast,
    table: &crate::written_refs::NsLayout,
    coverage: &WrittenRefCoverage,
    loc_src: LocSource<'_>,
    o: DeclId,
    scope: OpeningScope<'_>,
) -> Result<MacroOpening, NsViewError> {
    let cause = table.macro_opening(o).ok_or(NsViewError::MacroStateUnknown)?;
    let o_ext = ast.decl_extent(o).ok_or(NsViewError::MacroStateUnknown)?;

    // R1: every non-implicit, non-invalid declaration lexically in `o`.
    let mut members = Vec::new();
    let mut all_decls_in_o = Vec::new();
    collect_opening_decls(ast, o, true, &mut members, &mut all_decls_in_o);

    let mut pins: Vec<MacroPin> = Vec::new();
    let mut pin_seen: FxHashSet<MacroPin> = FxHashSet::default();
    let mut push_pin = |pin: MacroPin| {
        if pin_seen.insert(pin) {
            pins.push(pin);
        }
    };

    // R2 (`Specializes`) & R3 (`Redeclares`).
    for &m in &all_decls_in_o {
        let kind = ast.decls.get(m).kind();
        if matches!(
            kind,
            DeclKind::Namespace
                | DeclKind::LinkageSpec
                | DeclKind::Export
                | DeclKind::UsingDirective
                | DeclKind::Using
                | DeclKind::UsingEnum
                | DeclKind::StaticAssert
                | DeclKind::NamespaceAlias
                | DeclKind::Friend
                | DeclKind::FriendTemplate
        ) {
            continue;
        }
        if let Some(primary) = specializes_primary(ast, m) {
            if decl_in_scope_namespaces(ast, primary, scope.scope_namespaces)
                && has_decl_outside_macro_openings(ast, primary, scope.macro_opening_set)
            {
                let at = member_pin_loc(ast, &table.loc_order, m)?;
                push_pin(MacroPin { decl: primary, why: PinWhy::Specializes, at });
            }
            continue;
        }
        if let Some(target) = redeclares_target(ast, m, scope) {
            let at = member_pin_loc(ast, &table.loc_order, m)?;
            push_pin(MacroPin { decl: target, why: PinWhy::Redeclares, at });
        }
    }

    // Collect all written-reference rows inside `o` (R4 + R7).
    let rows = collect_opening_rows(ast, coverage, loc_src, o, o_ext.full, &all_decls_in_o)?;
    collect_reference_pins_and_verify_r7(
        ast,
        &table.loc_order,
        &rows,
        &all_decls_in_o,
        scope,
        &mut push_pin,
    )?;

    Ok(MacroOpening {
        opening: o,
        macro_name: cause.macro_name,
        site: cause.site,
        spelled: cause.spelled,
        members,
        pins,
    })
}

fn collect_reference_pins_and_verify_r7(
    ast: &Ast,
    loc_order: &TuLocOrder,
    rows: &[WrittenRefId],
    all_decls_in_o: &[DeclId],
    scope: OpeningScope<'_>,
    push_pin: &mut impl FnMut(MacroPin),
) -> Result<(), NsViewError> {
    // Exclude declarator-head rows (`SpecTarget`, `Redecl`, and their NNS
    // qualifier prefixes) from R4 because R2/R3 own them.
    let mut declarator_head_rows: FxHashSet<WrittenRefId> = FxHashSet::default();
    for &id in rows {
        let wref = ast.written_refs.get(id);
        if matches!(wref.role, RefRole::SpecTarget | RefRole::Redecl) {
            mark_qualifier_chain(ast, id, &mut declarator_head_rows);
        }
    }

    // Build covered-entity set for the R7 semantic tripwire.
    let mut covered_entities: FxHashSet<DeclId> = FxHashSet::default();
    for &id in rows {
        let wref = ast.written_refs.get(id);
        if let Some(entity) = wref.entity {
            record_covered_entity(ast, entity, &mut covered_entities);
        }
        if let Some(found) = wref.found {
            record_covered_entity(ast, found, &mut covered_entities);
        }
        if let Some(fs_id) = ast.written_refs.found_set_id(id) {
            for fd in ast.written_refs.found_set(fs_id).decls {
                record_covered_entity(ast, fd.decl, &mut covered_entities);
                record_covered_entity(ast, fd.found, &mut covered_entities);
            }
        }
    }

    // R4 (`NamedByBody` / `NamedByArgument`) + R5 + R7 token-origin check.
    for &id in rows {
        let wref = ast.written_refs.get(id);
        if wref.flags & REF_BUILTIN != 0 {
            continue;
        }
        let origin = loc_order.token_origin(wref.range.lo).ok_or(NsViewError::MacroStateUnknown)?;
        if declarator_head_rows.contains(&id) {
            continue;
        }
        let (why, at) = match origin {
            TokenOrigin::MacroBody(loc) => (PinWhy::NamedByBody, loc),
            TokenOrigin::MacroArg(loc) | TokenOrigin::File(loc) => (PinWhy::NamedByArgument, loc),
        };
        let mut targets: Vec<DeclId> = Vec::new();
        if let Some(entity) = wref.entity {
            targets.push(entity);
        } else if let Some(fs_id) = ast.written_refs.found_set_id(id) {
            for fd in ast.written_refs.found_set(fs_id).decls {
                targets.push(fd.decl);
            }
        }
        for target in targets {
            let Some(top) = enclosing_ns_member_in_scope(ast, target, scope) else {
                continue;
            };
            if has_decl_outside_macro_openings(ast, top, scope.macro_opening_set) {
                push_pin(MacroPin { decl: top, why, at });
            }
        }
    }

    // R7 semantic coverage tripwire: fail closed (`MacroStateUnknown`) if
    // any semantic reference inside `o` lacks a written-reference row or if
    // any declaration/statement/expression/type form is not covered by the
    // exhaustive walk.
    let mut semantic_leaves: Vec<DeclId> = Vec::new();
    for &m in all_decls_in_o {
        collect_decl_semantic_leaves(ast, m, &mut semantic_leaves)?;
    }
    for leaf in semantic_leaves {
        let stripped = ast.strip_shadow(leaf);
        if ast.decls.get(stripped).has(DeclFlags::IMPLICIT) {
            continue;
        }
        if is_local_or_param(ast, stripped) {
            continue;
        }
        let canon = canon_r7_entity(ast, stripped);
        if !covered_entities.contains(&canon) {
            return Err(NsViewError::MacroStateUnknown);
        }
    }
    Ok(())
}

/// Collects `root_ns` and every primary `Namespace` declaration lexically or
/// semantically nested inside it.
fn collect_nested_namespaces(ast: &Ast, root_ns: DeclId) -> FxHashSet<DeclId> {
    let mut set = FxHashSet::default();
    let mut work = vec![ast.first(root_ns)];
    while let Some(ns) = work.pop() {
        if !set.insert(ns) {
            continue;
        }
        for opening in ast.redecls_of(ns) {
            collect_ns_children(ast, opening, &mut work);
        }
    }
    set
}

fn collect_ns_children(ast: &Ast, container: DeclId, out: &mut Vec<DeclId>) {
    for m in ast.members(container) {
        match ast.decls.get(m).kind() {
            DeclKind::Namespace => out.push(ast.first(m)),
            DeclKind::LinkageSpec | DeclKind::Export => collect_ns_children(ast, m, out),
            _ => {}
        }
    }
}

fn collect_lexical_nested_openings(ast: &Ast, container: DeclId, out: &mut FxHashSet<DeclId>) {
    for m in ast.members(container) {
        match ast.decls.get(m).kind() {
            DeclKind::Namespace => {
                if out.insert(m) {
                    collect_lexical_nested_openings(ast, m, out);
                }
            }
            DeclKind::LinkageSpec | DeclKind::Export => {
                collect_lexical_nested_openings(ast, m, out);
            }
            _ => {}
        }
    }
}

fn has_ancestor_in(ast: &Ast, d: DeclId, set: &FxHashSet<DeclId>) -> bool {
    let mut cur = ast.decls.lexical_ctx(d);
    for _ in 0..CHAIN_BOUND {
        let Some(c) = cur else { return false };
        if set.contains(&c) {
            return true;
        }
        let next = ast.decls.lexical_ctx(c);
        if next == Some(c) {
            return false;
        }
        cur = next;
    }
    false
}

fn collect_opening_decls(
    ast: &Ast,
    container: DeclId,
    top_level: bool,
    members: &mut Vec<DeclId>,
    all_decls: &mut Vec<DeclId>,
) {
    for m in ast.members(container) {
        let n = ast.decls.get(m);
        if n.has(DeclFlags::IMPLICIT) || n.has(DeclFlags::INVALID) {
            continue;
        }
        if top_level {
            members.push(m);
        }
        all_decls.push(m);
        match n.kind() {
            DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export => {
                collect_opening_decls(ast, m, false, members, all_decls);
            }
            _ => {}
        }
    }
}

/// R2: returns the outermost enclosing namespace-scope primary template pinned
/// by explicit/partial specialization or explicit instantiation `d`.
fn specializes_primary(ast: &Ast, d: DeclId) -> Option<DeclId> {
    // Out-of-line member explicit specializations (`template<> struct
    // Trait<int>::Inner {};`, `template<> int Trait<int>::v = 1;`) carry their
    // `MemberOfSpecialization` link on `ast.first(d)` rather than the
    // redeclaration itself; check `d` first, then `ast.first(d)`.
    let link = ast.templ_link(d).get().or_else(|| {
        let first = ast.first(d);
        (first != d).then(|| ast.templ_link(first).get()).flatten()
    });
    let target = match link {
        Some((TemplLinkKind::Specialization, i)) => {
            let info = ast.templates.spec(i)?;
            let is_explicit = matches!(
                info.kind,
                SpecKind::ExplicitSpecialization
                    | SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            ) || ast.decls.get(d).misc().expl_inst_directive();
            if !is_explicit {
                return None;
            }
            info.template
        }
        Some((TemplLinkKind::PartialSpecialization, i)) => ast.templates.partial(i)?.template,
        Some((TemplLinkKind::MemberOfSpecialization, i)) => {
            let info = ast.templates.member_spec(i)?;
            let is_explicit = matches!(
                info.kind,
                SpecKind::ExplicitSpecialization
                    | SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            ) || ast.decls.get(d).misc().expl_inst_directive();
            if !is_explicit {
                return None;
            }
            // Climb from `d`'s semantic context to the outermost enclosing
            // namespace-scope primary template.
            return outermost_ns_primary_template(ast, d);
        }
        _ => return None,
    };
    outermost_ns_primary_template(ast, target)
}

/// Climbs semantic contexts from `d` (which may be a member template or a member
/// of a class template specialization) to the outermost enclosing
/// namespace-scope primary template.
fn outermost_ns_primary_template(ast: &Ast, mut cur: DeclId) -> Option<DeclId> {
    let mut best: Option<DeclId> = None;
    for _ in 0..CHAIN_BOUND {
        // Unwrap specialization / partial specialization / pattern links at this
        // level to the primary template declaration.
        cur = match ast.templ_link(cur).get() {
            Some((TemplLinkKind::Specialization, i)) => {
                ast.templates.spec(i).map_or(cur, |s| s.template)
            }
            Some((TemplLinkKind::PartialSpecialization, i)) => {
                ast.templates.partial(i).map_or(cur, |p| p.template)
            }
            _ => ast.described_template(cur).unwrap_or(cur),
        };
        if matches!(
            ast.decls.get(cur).kind(),
            DeclKind::ClassTemplate
                | DeclKind::FunctionTemplate
                | DeclKind::VarTemplate
                | DeclKind::TypeAliasTemplate
        ) {
            best = Some(ast.first(cur));
        }
        let Some(parent) = ast.decls.get(cur).ctx() else { break };
        let parent = ast.redecl_context(parent);
        if matches!(ast.decls.get(parent).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return best;
        }
        if parent == cur {
            break;
        }
        cur = parent;
    }
    best
}

/// R3: returns the namespace-scope entity in `scope.scope_namespaces` first
/// declared outside `scope.macro_opening_set` that `m` redeclares or defines
/// (including out-of-line member definitions `X::f` pinning `X`).
fn redeclares_target(ast: &Ast, m: DeclId, scope: OpeningScope<'_>) -> Option<DeclId> {
    let sem_ctx = ast.decls.get(m).ctx().map(|c| ast.redecl_context(c));
    if let Some(ctx) = sem_ctx
        && !matches!(ast.decls.get(ctx).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
    {
        // Out-of-line member definition (`void S::m() {}`, `int S::x = 1;`,
        // `struct S::Inner {}`, `template<class T> void S<T>::m() {}`): pin the
        // enclosing namespace-scope class / class template `S`.
        let owner = enclosing_ns_member_in_scope(ast, ctx, scope)?;
        if has_decl_outside_macro_openings(ast, owner, scope.macro_opening_set) {
            return Some(owner);
        }
        return None;
    }

    // Namespace-scope redeclaration / definition (`void f() {}`, `struct S {}`,
    // `int v = 1;`): check if `canon` has another written declaration outside
    // the macro openings.
    let canon = ast.first(ast.described_template(m).unwrap_or(m));
    if !decl_in_scope_namespaces(ast, canon, scope.scope_namespaces) {
        return None;
    }
    let has_other_outside = ast.redecls_of(canon).any(|r| {
        if r == m {
            return false;
        }
        let n = ast.decls.get(r);
        if n.has(DeclFlags::IMPLICIT) || n.has(DeclFlags::INVALID) {
            return false;
        }
        !decl_lexically_in_any(ast, r, scope.macro_opening_set)
    });
    has_other_outside.then_some(canon)
}

fn decl_in_scope_namespaces(ast: &Ast, d: DeclId, scope_namespaces: &FxHashSet<DeclId>) -> bool {
    let ns = ast.enclosing_namespace_by_ctx(d);
    ast.decls.get(ns).kind() == DeclKind::Namespace && scope_namespaces.contains(&ast.first(ns))
}

/// Maps `d` to its outermost enclosing namespace-scope declaration in
/// `scope.scope_namespaces` (including nested namespaces inside
/// `scope.root_ns`, while excluding `scope.root_ns` itself, local
/// variables/parameters, and declarations outside `scope.scope_namespaces` per
/// R5).
fn enclosing_ns_member_in_scope(ast: &Ast, d: DeclId, scope: OpeningScope<'_>) -> Option<DeclId> {
    let mut cur = ast.strip_shadow(d);
    if is_local_or_param(ast, cur) {
        return None;
    }
    match ast.decls.get(cur).kind() {
        DeclKind::TranslationUnit => return None,
        DeclKind::Namespace => {
            let ns_primary = ast.first(cur);
            return (ns_primary != scope.root_ns && scope.scope_namespaces.contains(&ns_primary))
                .then_some(ns_primary);
        }
        _ => {}
    }
    for _ in 0..CHAIN_BOUND {
        cur = match ast.templ_link(cur).get() {
            Some((TemplLinkKind::Specialization, i)) => {
                ast.templates.spec(i).map_or(cur, |s| s.template)
            }
            Some((TemplLinkKind::PartialSpecialization, i)) => {
                ast.templates.partial(i).map_or(cur, |p| p.template)
            }
            _ => ast.described_template(cur).unwrap_or(cur),
        };
        let parent = ast.redecl_context(ast.decls.get(cur).ctx()?);
        match ast.decls.get(parent).kind() {
            DeclKind::Namespace => {
                let ns_primary = ast.first(parent);
                if scope.scope_namespaces.contains(&ns_primary) {
                    return Some(ast.first(cur));
                }
                return None;
            }
            DeclKind::TranslationUnit
            | DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide => return None,
            _ => {
                if parent == cur {
                    return None;
                }
                cur = parent;
            }
        }
    }
    None
}

fn is_local_or_param(ast: &Ast, d: DeclId) -> bool {
    if matches!(
        ast.decls.get(d).kind(),
        DeclKind::ParmVar
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
    ) {
        return true;
    }
    let mut cur = ast.decls.get(d).ctx();
    for _ in 0..CHAIN_BOUND {
        let Some(c) = cur else { return false };
        match ast.decls.get(c).kind() {
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide => return true,
            DeclKind::Namespace | DeclKind::TranslationUnit => return false,
            _ => {
                let next = ast.decls.get(c).ctx();
                if next == Some(c) {
                    return false;
                }
                cur = next;
            }
        }
    }
    false
}

fn decl_lexically_in_any(ast: &Ast, d: DeclId, openings: &FxHashSet<DeclId>) -> bool {
    let mut cur = ast.decls.lexical_ctx(d);
    for _ in 0..CHAIN_BOUND {
        let Some(c) = cur else { return false };
        if openings.contains(&c) {
            return true;
        }
        let next = ast.decls.lexical_ctx(c);
        if next == Some(c) {
            return false;
        }
        cur = next;
    }
    false
}

fn has_decl_outside_macro_openings(
    ast: &Ast,
    entity: DeclId,
    macro_openings: &FxHashSet<DeclId>,
) -> bool {
    let canon = ast.first(ast.described_template(entity).unwrap_or(entity));
    ast.redecls_of(canon).any(|r| {
        let n = ast.decls.get(r);
        !n.has(DeclFlags::IMPLICIT)
            && !n.has(DeclFlags::INVALID)
            && !decl_lexically_in_any(ast, r, macro_openings)
    })
}

fn member_pin_loc(ast: &Ast, order: &TuLocOrder, m: DeclId) -> Result<Loc, NsViewError> {
    let raw = ast
        .decl_extent(m)
        .and_then(|e| {
            if e.name.lo.is_valid() {
                Some(e.name.lo)
            } else if e.full.lo.is_valid() {
                Some(e.full.lo)
            } else {
                None
            }
        })
        .unwrap_or_else(|| ast.decls.get(m).loc());
    order.token_origin(raw).map(TokenOrigin::file_loc).ok_or(NsViewError::MacroStateUnknown)
}

fn collect_opening_rows(
    ast: &Ast,
    coverage: &WrittenRefCoverage,
    loc_src: LocSource<'_>,
    o: DeclId,
    o_full: Span,
    all_decls_in_o: &[DeclId],
) -> Result<Vec<WrittenRefId>, NsViewError> {
    let mut seen: FxHashSet<WrittenRefId> = FxHashSet::default();
    let mut rows: Vec<(Loc, WrittenRefId)> = Vec::new();

    let opening_rows =
        coverage.rows_covering(ast, loc_src, o, o_full).ok_or(NsViewError::MacroStateUnknown)?;
    for (at, id) in opening_rows {
        if row_proved_outside_opening(ast, o, id) {
            continue;
        }
        if seen.insert(id) {
            rows.push((at, id));
        }
    }

    for &m in all_decls_in_o {
        if let Some(ext) = ast.decl_extent(m) {
            let m_rows = coverage
                .rows_covering(ast, loc_src, m, ext.full)
                .ok_or(NsViewError::MacroStateUnknown)?;
            for (at, id) in m_rows {
                if row_proved_outside_opening(ast, o, id) {
                    continue;
                }
                if seen.insert(id) {
                    rows.push((at, id));
                }
            }
        }
    }

    rows.sort_by(|&(a, ai), &(b, bi)| loc_src.cmp_in_tu(a, b).then_with(|| ai.cmp(&bi)));
    Ok(rows.into_iter().map(|(_, id)| id).collect())
}

/// True when row `id` is proved by its `holders` / `enclosing` lexical chain
/// to belong strictly to a declaration outside namespace opening `o` (e.g., a
/// sibling namespace expanded from the same macro invocation).
fn row_proved_outside_opening(ast: &Ast, o: DeclId, id: WrittenRefId) -> bool {
    let refs = &ast.written_refs;
    let holders = refs.holders(id);
    if !holders.is_empty() {
        return holders.iter().all(|&h| decl_proved_outside_opening(ast, o, h));
    }
    if let Some(enc) = refs.get(id).enclosing {
        return decl_proved_outside_opening(ast, o, enc);
    }
    false
}

fn decl_proved_outside_opening(ast: &Ast, o: DeclId, d: DeclId) -> bool {
    let refs = &ast.written_refs;
    let mut cur = Some(d);
    for _ in 0..CHAIN_BOUND {
        let Some(c) = cur else { return false };
        if c == o {
            return false;
        }
        let kind = ast.decls.get(c).kind();
        if kind == DeclKind::TranslationUnit {
            return true;
        }
        if let Some(owner) = refs.prototype_param_owner(c) {
            cur = Some(owner);
            continue;
        }
        if let Some(owner) = ast.closure_owner(c)
            && owner != c
        {
            cur = Some(owner);
            continue;
        }
        let next = ast.decls.lexical_ctx(c);
        if next == Some(c) {
            return false;
        }
        if kind == DeclKind::Namespace && next.is_none() {
            return true;
        }
        cur = next;
    }
    false
}

fn mark_qualifier_chain(ast: &Ast, mut id: WrittenRefId, out: &mut FxHashSet<WrittenRefId>) {
    for _ in 0..CHAIN_BOUND {
        if !out.insert(id) {
            break;
        }
        match ast.written_refs.get(id).qualifier.link() {
            QualLink::Entry(prev) => id = prev,
            QualLink::None | QualLink::Global | QualLink::Specifier => break,
        }
    }
}

/// Canonicalizes a declaration for R7 coverage-tripwire matching:
/// - strips using-shadows,
/// - follows `NamespaceAlias` chains to the target primary namespace, and
/// - delegates to [`tripwire_canon`] (which maps template specializations and
///   partial specializations to their primary template and namespaces to their
///   primary context).
fn canon_r7_entity(ast: &Ast, d: DeclId) -> DeclId {
    let mut cur = ast.strip_shadow(d);
    for _ in 0..CHAIN_BOUND {
        if ast.decls.get(cur).kind() == DeclKind::NamespaceAlias
            && let Some(target) = ast.using_target(cur)
        {
            cur = ast.strip_shadow(target);
            continue;
        }
        break;
    }
    tripwire_canon(ast, cur)
}

/// Unwraps a `Typedef` / `TypeAlias` / `TypeAliasTemplate` to its top-level
/// referenced target declaration (following chained alias templates/typedefs
/// up to `CHAIN_BOUND`) so canonicalized template-argument types (e.g.
/// `AV<int>` -> `V<int>`) match the written alias's coverage row.
fn record_alias_target_entities(ast: &Ast, start: DeclId, out: &mut FxHashSet<DeclId>) {
    let mut cur = start;
    for _ in 0..CHAIN_BOUND {
        let underlying = match ast.decls.get(cur).kind() {
            DeclKind::TypeAliasTemplate => ast
                .template_info(cur)
                .and_then(|i| i.pattern)
                .and_then(|pat| ast.decls.typedef(pat))
                .map(|t| t.underlying),
            DeclKind::Typedef | DeclKind::TypeAlias => ast.decls.typedef(cur).map(|t| t.underlying),
            _ => None,
        };
        let Some(mut ty) = underlying else { return };
        let mut next_decl: Option<DeclId> = None;
        for _ in 0..TYPE_DEPTH_BOUND {
            match ast.types.view(ty.ty()) {
                TypeView::Elaborated { named, .. }
                | TypeView::Paren(named)
                | TypeView::Pointer(named)
                | TypeView::LValueRef(named)
                | TypeView::RValueRef(named)
                | TypeView::ExtQual { base: named, .. }
                | TypeView::Using { underlying: named, .. }
                | TypeView::Attributed { modified: named, .. }
                | TypeView::Decayed { original: named, .. }
                | TypeView::SubstTemplateTypeParm { replacement: named, .. } => ty = named,
                TypeView::Record(d) | TypeView::Enum(d) | TypeView::Typedef { decl: d, .. } => {
                    next_decl = Some(d);
                    break;
                }
                TypeView::TemplateSpecialization { mut name, .. } => {
                    for _ in 0..TYPE_DEPTH_BOUND {
                        match ast.types.template_name_view(name) {
                            TemplateName::Template(t) => {
                                next_decl = Some(t);
                                break;
                            }
                            TemplateName::Qualified { underlying, .. }
                            | TemplateName::Using { underlying, .. }
                            | TemplateName::SubstTemplateTemplateParm {
                                replacement: underlying,
                                ..
                            } => name = underlying,
                            _ => break,
                        }
                    }
                    break;
                }
                _ => break,
            }
        }
        let Some(target) = next_decl else { return };
        let stripped = ast.strip_shadow(target);
        let canon = canon_r7_entity(ast, stripped);
        if !out.insert(canon) {
            return;
        }
        cur = stripped;
    }
}

fn record_covered_entity(ast: &Ast, entity: DeclId, out: &mut FxHashSet<DeclId>) {
    let stripped = ast.strip_shadow(entity);
    out.insert(canon_r7_entity(ast, stripped));
    if let Some(tmpl) = ast.described_template(stripped) {
        out.insert(canon_r7_entity(ast, tmpl));
    }
    if let Some(pat) = ast.template_info(stripped).and_then(|i| i.pattern) {
        out.insert(canon_r7_entity(ast, pat));
    }
    if let Some((_, info)) = ast.spec_info(stripped) {
        out.insert(canon_r7_entity(ast, info.template));
    }
    if let Some((TemplLinkKind::PartialSpecialization, i)) = ast.templ_link(stripped).get()
        && let Some(p) = ast.templates.partial(i)
    {
        out.insert(canon_r7_entity(ast, p.template));
    }
    if matches!(
        ast.decls.get(stripped).kind(),
        DeclKind::TypeAliasTemplate | DeclKind::TypeAlias | DeclKind::Typedef
    ) {
        record_alias_target_entities(ast, stripped, out);
    }
}

/// Finds the written template argument list recorded for explicit or partial
/// specialization declaration `d`, if available.
fn spec_written_args_for_decl(ast: &Ast, d: DeclId) -> Option<ArgListId> {
    if let Some(w) = ast.templates.args_as_written(d) {
        return Some(w);
    }
    let first = ast.first(d);
    if first != d {
        let loc = ast.decls.get(d).loc();
        if let Some(extra) = ast.templates.spec_written_args_extra(first)
            && let Some(&(_, w)) = extra.iter().find(|&&(l, _)| l == loc)
        {
            return Some(w);
        }
    }
    None
}

fn collect_decl_template_leaves(
    ast: &Ast,
    d: DeclId,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    let n = ast.decls.get(d);
    match ast.templ_link(d).get() {
        Some((TemplLinkKind::Specialization, i)) => {
            if let Some(info) = ast.templates.spec(i)
                && (matches!(
                    info.kind,
                    SpecKind::ExplicitSpecialization
                        | SpecKind::ExplicitInstantiationDeclaration
                        | SpecKind::ExplicitInstantiationDefinition
                ) || n.misc().expl_inst_directive())
            {
                out.push(info.template);
                if let Some(written) = spec_written_args_for_decl(ast, d) {
                    scan_args(ast, written, 0, 0, out)?;
                } else {
                    scan_args(ast, info.args, info.defaulted, 0, out)?;
                }
            }
        }
        Some((TemplLinkKind::PartialSpecialization, i)) => {
            if let Some(info) = ast.templates.partial(i) {
                out.push(info.template);
                scan_template_param_list(ast, info.params, out)?;
                if let Some(written) = spec_written_args_for_decl(ast, d) {
                    scan_args(ast, written, 0, 0, out)?;
                } else {
                    scan_args(ast, info.args, 0, 0, out)?;
                }
            }
        }
        Some((TemplLinkKind::MemberOfSpecialization | TemplLinkKind::Pattern, _)) | None => {}
    }
    Ok(())
}

fn scan_template_param_list(
    ast: &Ast,
    list: TemplateParamListId,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    let pl = ast.templates.param_list(list);
    for p in ast.lists.iter::<DeclId>(pl.params) {
        collect_decl_semantic_leaves(ast, p, out)?;
    }
    if let Some(req) = pl.requires {
        scan_expr(ast, req, 0, out)?;
    }
    Ok(())
}

/// R7 semantic coverage walk: collects referenced non-implicit entities from
/// declarations lexically inside a macro opening so any missing
/// written-reference row or unsupported AST node fails closed with
/// [`NsViewError::MacroStateUnknown`].
#[allow(clippy::too_many_lines, reason = "exhaustive fail-closed walk over all DeclKind variants")]
fn collect_decl_semantic_leaves(
    ast: &Ast,
    d: DeclId,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    let n = ast.decls.get(d);
    if n.has(DeclFlags::INVALID) {
        return Err(NsViewError::MacroStateUnknown);
    }
    if n.has(DeclFlags::IMPLICIT) {
        return Ok(());
    }
    collect_decl_template_leaves(ast, d, out)?;
    if let Some(&req) = ast.templates.trailing_requires.get(d) {
        scan_expr(ast, req, 0, out)?;
    }

    match n.kind() {
        DeclKind::CXXRecord
        | DeclKind::ClassTemplateSpecialization
        | DeclKind::ClassTemplatePartialSpecialization => {
            if let Some(rec) = ast.decls.record(d) {
                for &idx in ast.lists.get(rec.bases) {
                    let b = ast.decls.base_spec(idx);
                    scan_type(ast, b.ty, 0, out)?;
                }
                for mem in ast.members(d) {
                    collect_decl_semantic_leaves(ast, mem, out)?;
                }
            }
        }
        DeclKind::ClassTemplate
        | DeclKind::FunctionTemplate
        | DeclKind::VarTemplate
        | DeclKind::TypeAliasTemplate => {
            if let Some(info) = ast.template_info(d) {
                scan_template_param_list(ast, info.params, out)?;
                if let Some(pat) = info.pattern {
                    collect_decl_semantic_leaves(ast, pat, out)?;
                }
            }
        }
        DeclKind::Concept => {
            if let Some(info) = ast.template_info(d) {
                scan_template_param_list(ast, info.params, out)?;
                if let Some(c) = info.constraint {
                    scan_expr(ast, c, 0, out)?;
                }
            }
        }
        DeclKind::TemplateTypeParm
        | DeclKind::NonTypeTemplateParm
        | DeclKind::TemplateTemplateParm => {
            if n.kind() == DeclKind::NonTypeTemplateParm
                && let Some(ty) = ast.decls.written_decl_type(d).or_else(|| n.ty())
            {
                scan_type(ast, ty, 0, out)?;
            }
            if let Some(info) = ast.template_parm(d) {
                if let Some(c) = info.constraint {
                    scan_expr(ast, c, 0, out)?;
                }
                if let Some(params) = info.params {
                    scan_template_param_list(ast, params, out)?;
                }
            }
            if let Some(&def) = ast.templates.defaults.get(d) {
                scan_template_arg(ast, def, 0, out)?;
            }
        }
        DeclKind::Function
        | DeclKind::CXXMethod
        | DeclKind::CXXConstructor
        | DeclKind::CXXDestructor
        | DeclKind::CXXConversion
        | DeclKind::CXXDeductionGuide => {
            if let Some(ty) = ast.decls.written_decl_type(d).or_else(|| n.ty()) {
                scan_type(ast, ty, 0, out)?;
            }
            if let Some(f) = ast.decls.function(d) {
                for p in ast.lists.iter::<DeclId>(f.params) {
                    if let Some(arg) = ast.decls.param(p).and_then(|pd| pd.default_arg) {
                        scan_expr(ast, arg, 0, out)?;
                    }
                }
                if n.kind() == DeclKind::CXXConstructor {
                    for ci in ast.decls.ctor_inits(d, &ast.lists) {
                        if !ci.is_written() {
                            continue;
                        }
                        match ci.kind {
                            CtorInitKind::Base | CtorInitKind::VirtualBase => {
                                if let Some(tid) = TypeId::try_new(ci.target) {
                                    scan_type(ast, QualType::new(tid, 0), 0, out)?;
                                }
                            }
                            CtorInitKind::Field | CtorInitKind::IndirectField => {
                                if let Some(fd) = DeclId::try_new(ci.target) {
                                    out.push(fd);
                                }
                            }
                            CtorInitKind::Delegating => {}
                        }
                        scan_expr(ast, ci.init, 0, out)?;
                    }
                }
                if let Some(body) = f.body {
                    scan_stmt(ast, body, 0, out)?;
                }
            }
        }
        DeclKind::Var
        | DeclKind::VarTemplateSpecialization
        | DeclKind::VarTemplatePartialSpecialization => {
            if let Some(ty) = ast.decls.written_decl_type(d).or_else(|| n.ty()) {
                scan_type(ast, ty, 0, out)?;
            }
            if let Some(init) = ast.decls.var(d).and_then(|v| v.init) {
                scan_expr(ast, init, 0, out)?;
            }
        }
        DeclKind::ParmVar => {
            if let Some(ty) = ast.decls.written_decl_type(d).or_else(|| n.ty()) {
                scan_type(ast, ty, 0, out)?;
            }
            if let Some(arg) = ast.decls.param(d).and_then(|pd| pd.default_arg) {
                scan_expr(ast, arg, 0, out)?;
            }
        }
        DeclKind::Field => {
            if let Some(ty) = ast.decls.written_decl_type(d).or_else(|| n.ty()) {
                scan_type(ast, ty, 0, out)?;
            }
            if let Some(f) = ast.decls.field(d) {
                if let Some(bw) = f.bit_width {
                    scan_expr(ast, bw, 0, out)?;
                }
                if let Some(init) = f.init {
                    scan_expr(ast, init, 0, out)?;
                }
            }
        }
        DeclKind::Typedef | DeclKind::TypeAlias => {
            if let Some(ty) = ast
                .decls
                .written_decl_type(d)
                .or_else(|| ast.decls.typedef(d).map(|t| t.underlying))
            {
                scan_type(ast, ty, 0, out)?;
            }
        }
        DeclKind::Enum => {
            if let Some(e) = ast.decls.enumeration(d) {
                if (e.flags & EnumData::FIXED) != 0
                    && let Some(ty) = ast.decls.written_decl_type(d).or(e.int_type)
                {
                    scan_type(ast, ty, 0, out)?;
                }
                for mem in ast.members(d) {
                    collect_decl_semantic_leaves(ast, mem, out)?;
                }
            }
        }
        DeclKind::EnumConstant => {
            if let Some(init) = ast.decls.enumerator(d).and_then(|e| e.init) {
                scan_expr(ast, init, 0, out)?;
            }
        }
        DeclKind::Using => {
            for s in ast.using_shadows(d) {
                if let Some(t) = ast.using_target(s) {
                    out.push(t);
                }
            }
        }
        DeclKind::UsingDirective | DeclKind::UsingEnum | DeclKind::NamespaceAlias => {
            if let Some(t) = ast.using_target(d) {
                out.push(t);
            }
        }
        DeclKind::StaticAssert | DeclKind::ConstevalBlock => {
            if let Some(sa) = ast.decls.static_assert(d) {
                scan_expr(ast, sa.cond, 0, out)?;
            }
        }
        DeclKind::Friend => match ast.decls.friend_target(d) {
            FriendTarget::Type { ty, .. } => scan_type(ast, ty, 0, out)?,
            FriendTarget::Decl(td) => collect_decl_semantic_leaves(ast, td, out)?,
        },
        DeclKind::LinkageSpec | DeclKind::Export | DeclKind::Namespace => {
            for mem in ast.members(d) {
                collect_decl_semantic_leaves(ast, mem, out)?;
            }
        }
        DeclKind::Empty
        | DeclKind::AccessSpec
        | DeclKind::FileScopeAsm
        | DeclKind::Label
        | DeclKind::UsingShadow
        | DeclKind::ConstructorUsingShadow
        | DeclKind::IndirectField
        | DeclKind::Binding
        | DeclKind::ImplicitParam
        | DeclKind::ContractResultName => {}
        DeclKind::TranslationUnit
        | DeclKind::FriendTemplate
        | DeclKind::UsingPack
        | DeclKind::UnresolvedUsingValue
        | DeclKind::UnresolvedUsingTypename
        | DeclKind::UnresolvedUsingIfExists
        | DeclKind::BuiltinTemplate
        | DeclKind::ImplicitConceptSpecialization
        | DeclKind::RequiresExprBody
        | DeclKind::LifetimeExtendedTemporary
        | DeclKind::TemplateParamObject => {
            return Err(NsViewError::MacroStateUnknown);
        }
    }
    Ok(())
}

fn scan_profile(ast: &Ast, prof: ProfileId, out: &mut Vec<DeclId>) -> Result<(), NsViewError> {
    let Some(e) = ast.types.profile_expr(prof) else {
        return Err(NsViewError::MacroStateUnknown);
    };
    scan_expr(ast, e, 0, out)
}

fn scan_expr_operand(ast: &Ast, op: ExprOperand, out: &mut Vec<DeclId>) -> Result<(), NsViewError> {
    match op {
        ExprOperand::Expr(e) => scan_expr(ast, e, 0, out),
        ExprOperand::Profile(prof) => scan_profile(ast, prof, out),
    }
}

#[allow(clippy::too_many_lines, reason = "exhaustive fail-closed walk over all TypeView variants")]
fn scan_type(ast: &Ast, q: QualType, depth: u32, out: &mut Vec<DeclId>) -> Result<(), NsViewError> {
    if depth >= TYPE_DEPTH_BOUND {
        return Err(NsViewError::MacroStateUnknown);
    }
    let next = depth + 1;
    let types = &ast.types;
    match types.view(q.ty()) {
        TypeView::Invalid => return Err(NsViewError::MacroStateUnknown),
        TypeView::Builtin(_)
        | TypeView::TemplateTypeParm(_)
        | TypeView::CanonTemplateTypeParm { .. }
        | TypeView::InjectedClassName { .. } => {}
        TypeView::Typedef { decl, .. } => out.push(decl),
        TypeView::Record(d) | TypeView::Enum(d) | TypeView::UnresolvedUsing(d) => out.push(d),
        TypeView::Pointer(p)
        | TypeView::LValueRef(p)
        | TypeView::RValueRef(p)
        | TypeView::IncompleteArray(p)
        | TypeView::Paren(p)
        | TypeView::Complex(p)
        | TypeView::Atomic(p)
        | TypeView::ExtQual { base: p, .. }
        | TypeView::Using { underlying: p, .. }
        | TypeView::Attributed { modified: p, .. }
        | TypeView::Decayed { original: p, .. }
        | TypeView::SubstTemplateTypeParm { replacement: p, .. }
        | TypeView::PackExpansion { pattern: p, .. }
        | TypeView::UnaryTransform { base: p, .. } => scan_type(ast, p, next, out)?,
        TypeView::BitInt { width_expr, .. } => {
            if let Some(e) = width_expr {
                scan_expr(ast, e, 0, out)?;
            }
        }
        TypeView::DependentBitInt { width, .. } => scan_expr_operand(ast, width, out)?,
        TypeView::ConstantArray(a) => scan_type(ast, a.elem, next, out)?,
        TypeView::VariableArray { elem, size } => {
            scan_type(ast, elem, next, out)?;
            scan_expr(ast, size, 0, out)?;
        }
        TypeView::DependentSizedArray { elem, size } => {
            scan_type(ast, elem, next, out)?;
            scan_expr_operand(ast, size, out)?;
        }
        TypeView::Vector { elem, size_expr, .. } => {
            scan_type(ast, elem, next, out)?;
            if let Some(e) = size_expr {
                scan_expr(ast, e, 0, out)?;
            }
        }
        TypeView::DependentVector { elem, size, .. } => {
            scan_type(ast, elem, next, out)?;
            scan_expr_operand(ast, size, out)?;
        }
        TypeView::DependentAddrSpace { pointee, space } => {
            scan_type(ast, pointee, next, out)?;
            scan_expr_operand(ast, space, out)?;
        }
        TypeView::QualifiedArray { base, .. } => {
            scan_type(ast, QualType::new(base, 0), next, out)?;
        }
        TypeView::MemberPointer { pointee, class } => {
            scan_type(ast, pointee, next, out)?;
            scan_type(ast, QualType::new(class, 0), next, out)?;
        }
        TypeView::Function(p) => {
            scan_type(ast, p.ret, next, out)?;
            for &param in types.params(&p) {
                scan_type(ast, param, next, out)?;
            }
            match types.exc_spec(&p) {
                ExcSpec::None
                | ExcSpec::Nothrow
                | ExcSpec::DynamicNone
                | ExcSpec::NothrowAttr
                | ExcSpec::BasicNoexcept
                | ExcSpec::Deferred(_) => {}
                ExcSpec::NoexceptExpr { expr, .. } => scan_expr(ast, expr, 0, out)?,
                ExcSpec::DependentNoexcept(prof) => scan_profile(ast, prof, out)?,
                ExcSpec::Dynamic(list) => {
                    for &ty in types.type_list_types(list) {
                        scan_type(ast, ty, next, out)?;
                    }
                }
            }
        }
        TypeView::Elaborated { nns, named, .. } => {
            scan_nns(ast, nns, next, out)?;
            scan_type(ast, named, next, out)?;
        }
        TypeView::TemplateSpecialization { name, args, .. } => {
            scan_template_name(ast, name, next, out)?;
            scan_args(ast, args, 0, next, out)?;
        }
        TypeView::DependentName { nns, .. } => scan_nns(ast, Some(nns), next, out)?,
        TypeView::DependentTemplateSpecialization { nns, args, .. } => {
            scan_nns(ast, Some(nns), next, out)?;
            scan_args(ast, args, 0, next, out)?;
        }
        TypeView::Decltype { expr, .. } => scan_expr(ast, expr, 0, out)?,
        TypeView::DependentDecltype(prof) => scan_profile(ast, prof, out)?,
        TypeView::TypeOf { operand, .. } => match operand {
            TypeOfOperand::Expr(e) => scan_expr(ast, e, 0, out)?,
            TypeOfOperand::Type(t) => scan_type(ast, t, next, out)?,
            TypeOfOperand::Profile(prof) => scan_profile(ast, prof, out)?,
        },
        TypeView::Auto { concept, args, .. } => {
            if let Some(c) = concept {
                out.push(c);
            }
            if let Some(a) = args {
                scan_args(ast, a, 0, next, out)?;
            }
        }
        TypeView::DeducedTemplateSpecialization { name, .. } => {
            scan_template_name(ast, name, next, out)?;
        }
        TypeView::PackIndexing { pattern, index, .. } => {
            scan_type(ast, pattern, next, out)?;
            scan_expr_operand(ast, index, out)?;
        }
        TypeView::SubstTemplateTypeParmPack { pack, .. } => {
            scan_args(ast, pack, 0, next, out)?;
        }
        TypeView::Splice { operand, .. } => scan_expr_operand(ast, operand, out)?,
    }
    Ok(())
}

fn scan_template_name(
    ast: &Ast,
    mut name: TemplateNameId,
    depth: u32,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    if depth >= TYPE_DEPTH_BOUND {
        return Err(NsViewError::MacroStateUnknown);
    }
    for _ in 0..TYPE_DEPTH_BOUND {
        match ast.types.template_name_view(name) {
            TemplateName::Template(t) => {
                out.push(t);
                return Ok(());
            }
            TemplateName::Qualified { nns, underlying, .. } => {
                scan_nns(ast, Some(nns), depth + 1, out)?;
                name = underlying;
            }
            TemplateName::Using { underlying, .. }
            | TemplateName::SubstTemplateTemplateParm { replacement: underlying, .. } => {
                name = underlying;
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => {
                return scan_nns(ast, Some(nns), depth + 1, out);
            }
            TemplateName::TemplateTemplateParm { .. }
            | TemplateName::CanonTemplateTemplateParm { .. } => return Ok(()),
            TemplateName::SubstTemplateTemplateParmPack { args, .. } => {
                return scan_args(ast, args, 0, depth + 1, out);
            }
            TemplateName::Splice { expr, .. } => return scan_expr(ast, expr, 0, out),
            TemplateName::SpliceProfile(prof) => return scan_profile(ast, prof, out),
            TemplateName::Overloaded(_) => return Err(NsViewError::MacroStateUnknown),
        }
    }
    Err(NsViewError::MacroStateUnknown)
}

fn scan_nns(
    ast: &Ast,
    mut nns: Option<NnsId>,
    depth: u32,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    if depth >= TYPE_DEPTH_BOUND {
        return Err(NsViewError::MacroStateUnknown);
    }
    for _ in 0..TYPE_DEPTH_BOUND {
        let Some(id) = nns else { return Ok(()) };
        nns = match ast.types.nns_view(id) {
            Nns::Global => None,
            Nns::Namespace { ns, prefix } => {
                out.push(ns);
                prefix
            }
            Nns::NamespaceAlias { alias, prefix, .. } => {
                out.push(alias);
                prefix
            }
            Nns::Type { prefix, ty, .. } => {
                scan_type(ast, ty, depth + 1, out)?;
                prefix
            }
            Nns::Identifier { prefix, .. } => prefix,
            Nns::Splice(e) => {
                scan_expr(ast, e, 0, out)?;
                None
            }
        };
    }
    Err(NsViewError::MacroStateUnknown)
}

fn scan_template_arg(
    ast: &Ast,
    a: TemplateArg,
    depth: u32,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    if depth >= TYPE_DEPTH_BOUND {
        return Err(NsViewError::MacroStateUnknown);
    }
    match a.view() {
        ArgView::Null | ArgView::Value { .. } => Ok(()),
        ArgView::Type(t) => scan_type(ast, t, depth + 1, out),
        ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } => {
            scan_template_name(ast, tn, depth + 1, out)
        }
        ArgView::Expr { expr, .. } => scan_expr(ast, expr, 0, out),
        ArgView::Profile(prof) => scan_profile(ast, prof, out),
        ArgView::Pack(pack) => scan_args(ast, pack, 0, depth + 1, out),
    }
}

fn scan_args(
    ast: &Ast,
    list: ArgListId,
    defaulted: u64,
    depth: u32,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    if depth >= TYPE_DEPTH_BOUND {
        return Err(NsViewError::MacroStateUnknown);
    }
    for (idx, &a) in ast.types.args(list).iter().enumerate() {
        if idx < 64 && (defaulted & (1u64 << idx)) != 0 {
            continue;
        }
        scan_template_arg(ast, a, depth, out)?;
    }
    Ok(())
}

#[allow(clippy::too_many_lines, reason = "exhaustive walk over all 26 StmtKind variants")]
fn scan_stmt(
    ast: &Ast,
    stmt: StmtId,
    depth: u32,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    if depth >= EXPR_DEPTH_BOUND {
        return Err(NsViewError::MacroStateUnknown);
    }
    let next = depth + 1;
    match ast.stmts.get(stmt).kind() {
        StmtKind::CompoundStmt => {
            for child in ast.lists.iter::<StmtId>(ast.stmts.compound_body(stmt)) {
                scan_stmt(ast, child, next, out)?;
            }
        }
        StmtKind::DeclStmt => {
            for decl in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(stmt)) {
                collect_decl_semantic_leaves(ast, decl, out)?;
            }
        }
        StmtKind::ExprStmt => scan_expr(ast, ast.stmts.expr_stmt_expr(stmt), next, out)?,
        StmtKind::IfStmt => {
            let i = ast.stmts.if_data(stmt);
            if let Some(init) = i.init {
                scan_stmt(ast, init, next, out)?;
            }
            if let Some(cv) = i.cond_var {
                collect_decl_semantic_leaves(ast, cv, out)?;
            }
            if let Some(cond) = i.cond {
                scan_expr(ast, cond, next, out)?;
            }
            if let Some(then) = i.then {
                scan_stmt(ast, then, next, out)?;
            }
            if let Some(el) = i.els {
                scan_stmt(ast, el, next, out)?;
            }
        }
        StmtKind::SwitchStmt => {
            let sw = ast.stmts.switch_data(stmt);
            if let Some(init) = sw.init {
                scan_stmt(ast, init, next, out)?;
            }
            if let Some(cv) = sw.cond_var {
                collect_decl_semantic_leaves(ast, cv, out)?;
            }
            scan_expr(ast, sw.cond, next, out)?;
            scan_stmt(ast, sw.body, next, out)?;
        }
        StmtKind::CaseStmt => {
            let c = ast.stmts.case_data(stmt);
            scan_expr(ast, c.lhs, next, out)?;
            if let Some(rhs) = c.rhs {
                scan_expr(ast, rhs, next, out)?;
            }
            scan_stmt(ast, c.sub, next, out)?;
        }
        StmtKind::DefaultStmt => scan_stmt(ast, ast.stmts.default_sub(stmt), next, out)?,
        StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
            let lp = ast.stmts.loop_data(stmt);
            if let Some(init) = lp.init {
                scan_stmt(ast, init, next, out)?;
            }
            if let Some(cv) = lp.cond_var {
                collect_decl_semantic_leaves(ast, cv, out)?;
            }
            if let Some(cond) = lp.cond {
                scan_expr(ast, cond, next, out)?;
            }
            if let Some(inc) = lp.inc {
                scan_expr(ast, inc, next, out)?;
            }
            if let Some(body) = lp.body {
                scan_stmt(ast, body, next, out)?;
            }
        }
        StmtKind::ReturnStmt => {
            if let Some(v) = ast.stmts.return_value(stmt) {
                scan_expr(ast, v, next, out)?;
            }
        }
        StmtKind::LabelStmt | StmtKind::AttributedStmt => {
            scan_stmt(ast, ast.stmts.sub_stmt(stmt), next, out)?;
        }
        StmtKind::IndirectGotoStmt => {
            scan_expr(ast, ast.stmts.indirect_goto_target(stmt), next, out)?;
        }
        StmtKind::CXXForRangeStmt => {
            let rf = ast.stmts.range_for_data(stmt);
            if let Some(init) = rf.init {
                scan_stmt(ast, init, next, out)?;
            }
            if let Some(init) = ast.decls.var(rf.range).and_then(|v| v.init) {
                scan_expr(ast, init, next, out)?;
            }
            collect_decl_semantic_leaves(ast, rf.loop_var, out)?;
            scan_stmt(ast, rf.body, next, out)?;
        }
        StmtKind::CXXExpansionStmt => {
            let ex = ast.stmts.expansion_data(stmt);
            if ast.stmts.expansion_expanded(stmt) {
                for child in ast.lists.iter::<StmtId>(ex.prelude) {
                    scan_stmt(ast, child, next, out)?;
                }
                for child in ast.lists.iter::<StmtId>(ex.expansions) {
                    scan_stmt(ast, child, next, out)?;
                }
            } else {
                if let Some(init) = ex.init {
                    scan_stmt(ast, init, next, out)?;
                }
                collect_decl_semantic_leaves(ast, ex.decl, out)?;
                for expr in ast.lists.iter::<ExprId>(ex.exprs) {
                    scan_expr(ast, expr, next, out)?;
                }
                if let Some(init) = ex.range_init {
                    scan_expr(ast, init, next, out)?;
                }
                scan_stmt(ast, ex.body, next, out)?;
            }
        }
        StmtKind::CXXTryStmt => {
            scan_stmt(ast, ast.stmts.try_block(stmt), next, out)?;
            for h in ast.lists.iter::<StmtId>(ast.stmts.try_handlers(stmt)) {
                scan_stmt(ast, h, next, out)?;
            }
        }
        StmtKind::CXXCatchStmt => {
            if let Some(var) = ast.stmts.catch_var(stmt) {
                collect_decl_semantic_leaves(ast, var, out)?;
            }
            scan_stmt(ast, ast.stmts.catch_block(stmt), next, out)?;
        }
        StmtKind::CoroutineBodyStmt => {
            scan_stmt(ast, ast.stmts.coroutine_body(stmt).body, next, out)?;
        }
        StmtKind::CoreturnStmt => {
            if !ast.stmts.coreturn_is_implicit(stmt)
                && let Some(op) = ast.stmts.coreturn_operand(stmt)
            {
                scan_expr(ast, op, next, out)?;
            }
        }
        StmtKind::GCCAsmStmt => {
            for op in ast.stmts.asm_operands(stmt) {
                scan_expr(ast, op.expr, next, out)?;
            }
        }
        StmtKind::ContractAssertStmt => {
            scan_expr(ast, ast.stmts.contract_cond(stmt), next, out)?;
        }
        StmtKind::NullStmt | StmtKind::BreakStmt | StmtKind::ContinueStmt | StmtKind::GotoStmt => {}
    }
    Ok(())
}

/// Walks a `LambdaExpr`'s explicit captures, capture initializers, call
/// operator signature (when explicitly written), requires-clause, and body.
/// Does NOT skip on `DeclFlags::IMPLICIT`, since closure classes and call
/// operators carry `IMPLICIT` even for user-written lambdas.
fn scan_lambda(
    ast: &Ast,
    expr: ExprId,
    next: u32,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    let lam = ast.exprs.lambda(expr);
    for cap in &lam.captures {
        if !cap.implicit
            && !cap.init
            && let Some(var) = cap.var
        {
            out.push(var);
        }
    }
    if let Some(inits) = lam.inits {
        for init in ast.lists.iter::<ExprId>(inits) {
            scan_expr(ast, init, next, out)?;
        }
    }
    if let Some(call_op) = lam.call_op {
        if let Some(tmpl) = ast.described_template(call_op)
            && let Some(info) = ast.template_info(tmpl)
        {
            scan_template_param_list(ast, info.params, out)?;
        }
        if let Some(&req) = ast.templates.trailing_requires.get(call_op) {
            scan_expr(ast, req, next, out)?;
        }
        if let Some(f) = ast.decls.function(call_op) {
            if lam.explicit_params {
                for p in ast.lists.iter::<DeclId>(f.params) {
                    if let Some(ty) =
                        ast.decls.written_decl_type(p).or_else(|| ast.decls.get(p).ty())
                    {
                        scan_type(ast, ty, 0, out)?;
                    }
                    if let Some(arg) = ast.decls.param(p).and_then(|pd| pd.default_arg) {
                        scan_expr(ast, arg, next, out)?;
                    }
                }
            }
            if lam.explicit_result
                && let Some(fn_ty) =
                    ast.decls.written_decl_type(call_op).or_else(|| ast.decls.get(call_op).ty())
                && let TypeView::Function(proto) = ast.types.view(fn_ty.ty())
            {
                scan_type(ast, proto.ret, 0, out)?;
            }
        }
    }
    if let Some(body) = lam.body {
        scan_stmt(ast, body, next, out)?;
    }
    Ok(())
}

#[allow(clippy::too_many_lines, reason = "exhaustive fail-closed walk over all ExprKind variants")]
fn scan_expr(
    ast: &Ast,
    expr: ExprId,
    depth: u32,
    out: &mut Vec<DeclId>,
) -> Result<(), NsViewError> {
    if depth >= EXPR_DEPTH_BOUND {
        return Err(NsViewError::MacroStateUnknown);
    }
    let next = depth + 1;
    let node = ast.exprs.get(expr);
    match node.kind() {
        ExprKind::DeclRefExpr => {
            if node.loc().is_valid() {
                out.push(ast.exprs.decl(expr));
                if let Some(extra) = ast.exprs.decl_ref_extra(expr) {
                    if let Some(q) = extra.qualifier {
                        scan_nns(ast, Some(q), 0, out)?;
                    }
                    if let Some(args) = extra.template_args {
                        scan_args(ast, args, 0, 0, out)?;
                    }
                }
            }
        }
        ExprKind::MemberExpr => {
            if node.loc().is_valid() {
                let member = ast.exprs.decl(expr);
                if !ast.decls.get(member).has(DeclFlags::IMPLICIT) {
                    out.push(member);
                }
                if let Some(extra) = ast.exprs.decl_ref_extra(expr) {
                    if let Some(q) = extra.qualifier {
                        scan_nns(ast, Some(q), 0, out)?;
                    }
                    if let Some(args) = extra.template_args {
                        scan_args(ast, args, 0, 0, out)?;
                    }
                }
                if let Some(ov) = ast.exprs.member_overload(expr) {
                    if let Some(q) = ov.qualifier {
                        scan_nns(ast, Some(q), 0, out)?;
                    }
                    if let Some(args) = ov.template_args {
                        scan_args(ast, args, 0, 0, out)?;
                    }
                }
            }
        }
        ExprKind::UnresolvedLookupExpr => {
            if let Some(&q) = ast.templates.expr_nns.get(expr) {
                scan_nns(ast, Some(q), 0, out)?;
            }
            if let Some(&args) = ast.templates.expr_targs.get(expr) {
                scan_args(ast, args, 0, 0, out)?;
            }
            for d in ast.unresolved_decls(expr) {
                out.push(d);
            }
        }
        ExprKind::DependentScopeDeclRefExpr => {
            if let Some(q) = NnsId::try_new(node.a()) {
                scan_nns(ast, Some(q), 0, out)?;
            }
            if let Some(&args) = ast.templates.expr_targs.get(expr) {
                scan_args(ast, args, 0, 0, out)?;
            }
        }
        ExprKind::CXXDependentScopeMemberExpr | ExprKind::UnresolvedMemberExpr => {
            if let Some(&q) = ast.templates.expr_nns.get(expr) {
                scan_nns(ast, Some(q), 0, out)?;
            }
            if let Some(&args) = ast.templates.expr_targs.get(expr) {
                scan_args(ast, args, 0, 0, out)?;
            }
        }
        ExprKind::ImplicitCastExpr => {
            if ast.exprs.cast_kind(expr) == CastKind::UserDefinedConversion
                && let Some(call) = ast.exprs.first_child(expr, &ast.lists)
                && ast.exprs.get(call).kind() == ExprKind::CXXMemberCallExpr
            {
                return scan_expr(ast, ast.exprs.member_call_object(call), next, out);
            }
        }
        ExprKind::CStyleCastExpr
        | ExprKind::CXXFunctionalCastExpr
        | ExprKind::CXXStaticCastExpr
        | ExprKind::CXXConstCastExpr
        | ExprKind::CXXReinterpretCastExpr
        | ExprKind::CXXDynamicCastExpr
        | ExprKind::BuiltinBitCastExpr => {
            if let Some(ty) = ast.exprs.cast_written_type(expr) {
                scan_type(ast, ty, 0, out)?;
            } else {
                scan_type(ast, node.ty(), 0, out)?;
            }
        }
        ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => return Ok(()),
        ExprKind::StmtExpr => {
            return scan_stmt(ast, ast.exprs.stmt_expr_body(expr), next, out);
        }
        ExprKind::LambdaExpr => {
            return scan_lambda(ast, expr, next, out);
        }
        ExprKind::RequiresExpr => {
            let req = ast.requires_of(expr).ok_or(NsViewError::MacroStateUnknown)?;
            for p in ast.lists.iter::<DeclId>(req.params) {
                collect_decl_semantic_leaves(ast, p, out)?;
            }
            for r in ast.templates.requirements(req) {
                match *r {
                    Requirement::Simple(e) | Requirement::Nested(e) => {
                        scan_expr(ast, e, next, out)?;
                    }
                    Requirement::Type(ty, _) => scan_type(ast, ty, 0, out)?,
                    Requirement::Compound { expr: e, constraint, .. } => {
                        scan_expr(ast, e, next, out)?;
                        if let Some(c) = constraint {
                            scan_expr(ast, c, next, out)?;
                        }
                    }
                }
            }
            return Ok(());
        }
        ExprKind::ConceptSpecializationExpr => {
            let concept = DeclId::new(node.a());
            out.push(concept);
            if let Some(args) = ast.exprs.concept_spec_args(expr) {
                scan_args(ast, args, 0, 0, out)?;
            }
            return Ok(());
        }
        ExprKind::CXXNewExpr => {
            scan_type(ast, ast.exprs.new_extra(expr).allocated_ty, 0, out)?;
        }
        ExprKind::UnaryExprOrTypeTraitExpr => {
            if let Some(ty) = ast.exprs.trait_type_arg(expr) {
                scan_type(ast, ty, 0, out)?;
            }
        }
        ExprKind::CXXTypeidExpr => {
            if let TypeidOperand::Type(ty) = ast.exprs.typeid_operand(expr) {
                scan_type(ast, ty, 0, out)?;
            }
        }
        ExprKind::TypeTraitExpr => {
            for ty in ast.lists.iter::<QualType>(ast.exprs.type_trait_args(expr)) {
                scan_type(ast, ty, 0, out)?;
            }
        }
        ExprKind::ArrayTypeTraitExpr => {
            scan_type(ast, ast.exprs.array_trait_type(expr), 0, out)?;
        }
        ExprKind::CXXTemporaryObjectExpr | ExprKind::CXXScalarValueInitExpr => {
            if node.loc().is_valid() {
                scan_type(ast, node.ty(), 0, out)?;
            }
        }
        ExprKind::CXXUnresolvedConstructExpr => {
            scan_type(ast, ast.exprs.unresolved_construct_type(expr), 0, out)?;
        }
        ExprKind::CXXPseudoDestructorExpr => {
            let (_, _, ty) = ast.exprs.pseudo_destructor(expr);
            scan_type(ast, ty, 0, out)?;
        }
        ExprKind::CompoundLiteralExpr => {
            scan_type(ast, ast.exprs.compound_literal_written_type(expr), 0, out)?;
        }
        ExprKind::VAArgExpr => {
            let (_, ty, _) = ast.exprs.va_arg(expr);
            scan_type(ast, ty, 0, out)?;
        }
        ExprKind::ConvertVectorExpr => {
            scan_type(ast, node.ty(), 0, out)?;
        }
        ExprKind::OffsetOfExpr => {
            if let Some((ty, _)) = ast.exprs.offsetof_designator(expr) {
                scan_type(ast, ty, 0, out)?;
            } else if let Some((ty, _)) = ast.exprs.offsetof_pattern(expr) {
                scan_type(ast, ty, 0, out)?;
            }
        }
        ExprKind::GenericSelectionExpr => {
            if let GenericControl::Type(ty, _) = ast.exprs.generic_control(expr, &ast.lists) {
                scan_type(ast, ty, 0, out)?;
            }
            for assoc in ast.exprs.generic_assocs(expr, &ast.lists) {
                if let Some(ty) = assoc.ty {
                    scan_type(ast, ty, 0, out)?;
                }
            }
        }
        ExprKind::IntegerLiteral
        | ExprKind::FloatingLiteral
        | ExprKind::CharacterLiteral
        | ExprKind::StringLiteral
        | ExprKind::CXXBoolLiteralExpr
        | ExprKind::CXXNullPtrLiteralExpr
        | ExprKind::UserDefinedLiteral
        | ExprKind::ImaginaryLiteral
        | ExprKind::EmbedExpr
        | ExprKind::GNUNullExpr
        | ExprKind::CXXThisExpr
        | ExprKind::PredefinedExpr
        | ExprKind::SourceLocExpr
        | ExprKind::SubstNonTypeTemplateParmExpr
        | ExprKind::SubstNonTypeTemplateParmPackExpr
        | ExprKind::FunctionParmPackExpr
        | ExprKind::UnaryOperator
        | ExprKind::BinaryOperator
        | ExprKind::CompoundAssignOperator
        | ExprKind::ConditionalOperator
        | ExprKind::BinaryConditionalOperator
        | ExprKind::ArraySubscriptExpr
        | ExprKind::ParenExpr
        | ExprKind::CallExpr
        | ExprKind::CXXMemberCallExpr
        | ExprKind::CXXOperatorCallExpr
        | ExprKind::CXXRewrittenBinaryOperator
        | ExprKind::ParenListExpr
        | ExprKind::InitListExpr
        | ExprKind::ImplicitValueInitExpr
        | ExprKind::DesignatedInitExpr
        | ExprKind::CXXConstructExpr
        | ExprKind::CXXInheritedCtorInitExpr
        | ExprKind::CXXParenListInitExpr
        | ExprKind::ArrayInitLoopExpr
        | ExprKind::ArrayInitIndexExpr
        | ExprKind::CXXStdInitializerListExpr
        | ExprKind::NoInitExpr
        | ExprKind::DesignatedInitUpdateExpr
        | ExprKind::MaterializeTemporaryExpr
        | ExprKind::CXXBindTemporaryExpr
        | ExprKind::ExprWithCleanups
        | ExprKind::OpaqueValueExpr
        | ExprKind::CXXDeleteExpr
        | ExprKind::CXXThrowExpr
        | ExprKind::CXXNoexceptExpr
        | ExprKind::ExpressionTraitExpr
        | ExprKind::SizeOfPackExpr
        | ExprKind::PackExpansionExpr
        | ExprKind::CXXFoldExpr
        | ExprKind::PackIndexingExpr
        | ExprKind::CoawaitExpr
        | ExprKind::DependentCoawaitExpr
        | ExprKind::CoyieldExpr
        | ExprKind::ConstantExpr
        | ExprKind::AddrLabelExpr
        | ExprKind::ChooseExpr
        | ExprKind::AtomicExpr
        | ExprKind::ShuffleVectorExpr
        | ExprKind::ExtVectorElementExpr
        | ExprKind::PseudoObjectExpr
        | ExprKind::IntegerPackExpr => {}
        ExprKind::RecoveryExpr
        | ExprKind::CXXReflectExpr
        | ExprKind::CXXSpliceExpr
        | ExprKind::CXXExpansionSelectExpr => {
            return Err(NsViewError::MacroStateUnknown);
        }
    }
    for child in ast.exprs.children(expr, &ast.lists) {
        scan_expr(ast, child, next, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_source::symbol::Interner;
    use kiln_source::{ExpansionKind, Loc, SourceManager, Span};

    use super::*;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl_extents::{DeclEnd, DeclExtent, NamespaceHead};
    use crate::names::DeclName;
    use crate::types::{TargetTypes, TypeContext};
    use crate::written_refs::{RefLookup, RefQualifier, WrittenRef};

    fn make_ns_ext(kw: Loc, name: Span, lbrace: Loc, rbrace: Loc) -> DeclExtent {
        let full = Span::new(kw, rbrace.with_offset(1));
        DeclExtent {
            full,
            own: full,
            name,
            body: Span::new(lbrace, rbrace.with_offset(1)),
            qual: Loc::INVALID,
            specs_end: Loc::INVALID,
            locus: name.hi,
            end: DeclEnd::Brace,
            order_exempt: false,
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn layout_cause_records_partial_macro_opening_and_skips_complete_or_directive() {
        let interner = Arc::new(Interner::new());
        let sm = SourceManager::new();
        let src = "\
#define INNER namespace outer { namespace inner { } }
#define OUTER INNER
OUTER
namespace plain { #if 1
}
";
        let file = sm.add_virtual("unit.cpp", src.to_owned()).unwrap();
        let at = |s: &str| {
            let off = src.find(s).unwrap();
            sm.loc(file, u32::try_from(off).unwrap())
        };
        let rfind = |s: &str| {
            let off = src.rfind(s).unwrap();
            sm.loc(file, u32::try_from(off).unwrap())
        };

        // Expand `OUTER` -> `INNER` -> `namespace outer { namespace inner { } }`.
        let outer_site = rfind("OUTER");
        let outer_span = Span::new(outer_site, outer_site.with_offset(5));
        let outer_body_sp = at("INNER\n");
        let outer_base = sm
            .add_expansion(outer_body_sp, 5, outer_span, ExpansionKind::Macro { name: outer_span })
            .unwrap();
        let inner_call_in_outer = Span::new(outer_base, outer_base.with_offset(5));
        let inner_body_text = "namespace outer { namespace inner { } }";
        let inner_body_sp = at(inner_body_text);
        let inner_base = sm
            .add_expansion(
                inner_body_sp,
                u32::try_from(inner_body_text.len()).unwrap(),
                inner_call_in_outer,
                ExpansionKind::Macro { name: inner_call_in_outer },
            )
            .unwrap();

        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        ast.written_refs.set_on(true);
        ast.decl_extents.set_on(true);
        let tu = ast.tu;
        let outer_sym = interner.intern("outer");
        let inner_sym = interner.intern("inner");
        let plain_sym = interner.intern("plain");

        let (outer_ns, inner_ns, plain_ns) = {
            let mut b = AstBuilder::new(&mut ast);
            let outer_ns = b.namespace(
                DeclHead::new(tu, DeclName::ident(outer_sym), inner_base.with_offset(10)),
                false,
                None,
            );
            let inner_ns = b.namespace(
                DeclHead::new(outer_ns, DeclName::ident(inner_sym), inner_base.with_offset(28)),
                false,
                None,
            );
            let plain_ns = b.namespace(
                DeclHead::new(tu, DeclName::ident(plain_sym), at("plain")),
                false,
                None,
            );
            (outer_ns, inner_ns, plain_ns)
        };

        // `outer_ns`: complete outermost invocation (`namespace outer { ... }`).
        ast.decl_extents.set(
            outer_ns,
            make_ns_ext(
                inner_base,
                Span::new(inner_base.with_offset(10), inner_base.with_offset(15)),
                inner_base.with_offset(16),
                inner_base.with_offset(38),
            ),
        );
        ast.decl_extents.set_namespace_head(
            outer_ns,
            NamespaceHead {
                namespace_kw: inner_base,
                inline_kw: Loc::INVALID,
                rbrace: inner_base.with_offset(38),
                flags: 0,
            },
        );

        // `inner_ns`: starts & ends strictly inside `OUTER` -> `INNER`.
        ast.decl_extents.set(
            inner_ns,
            make_ns_ext(
                inner_base.with_offset(18),
                Span::new(inner_base.with_offset(28), inner_base.with_offset(33)),
                inner_base.with_offset(34),
                inner_base.with_offset(36),
            ),
        );
        ast.decl_extents.set_namespace_head(
            inner_ns,
            NamespaceHead {
                namespace_kw: inner_base.with_offset(18),
                inline_kw: Loc::INVALID,
                rbrace: inner_base.with_offset(36),
                flags: 0,
            },
        );

        // `plain_ns`: directive `#if` inside plain opening.
        let plain_kw = at("namespace plain");
        let plain_name = at("plain");
        let plain_open = plain_name.with_offset(6);
        let plain_close = rfind("}");
        ast.decl_extents.set(
            plain_ns,
            make_ns_ext(
                plain_kw,
                Span::new(plain_name, plain_name.with_offset(5)),
                plain_open,
                plain_close,
            ),
        );
        ast.decl_extents.set_namespace_head(
            plain_ns,
            NamespaceHead {
                namespace_kw: plain_kw,
                inline_kw: Loc::INVALID,
                rbrace: plain_close,
                flags: 0,
            },
        );

        let directive_loc = at("#if");
        ast.written_refs.begin_ns_layout();
        ast.finish_ns_layout(
            &sm,
            &interner,
            kiln_lex::LexOptions::default(),
            vec![directive_loc],
            None,
        );

        let table = ast.written_refs.ns_layout.as_deref().unwrap();
        // Complete outermost invocation keeps its plain run and has no macro-opening cause.
        assert!(table.plain_run(ast.decl_extent(outer_ns).unwrap().full).is_some());
        assert_eq!(table.macro_opening(outer_ns), None);

        // Partial macro opening records outermost macro name (`OUTER`), site, and spelling in `INNER`.
        assert!(table.plain_run(ast.decl_extent(inner_ns).unwrap().full).is_none());
        let cause = table.macro_opening(inner_ns).expect("inner macro opening cause");
        assert_eq!(cause.macro_name, interner.intern("OUTER"));
        assert_eq!(cause.site, outer_site);
        assert_eq!(cause.spelled, inner_body_sp.with_offset(28));

        // Directive crossing has no plain run and NO macro-opening cause (stays `NotPlainText`).
        assert!(table.plain_run(ast.decl_extent(plain_ns).unwrap().full).is_none());
        assert_eq!(table.macro_opening(plain_ns), None);
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn ns_macro_openings_r7_fails_closed_on_missing_written_ref_and_missing_evidence() {
        let build = |with_ref: bool| {
            let interner = Arc::new(Interner::new());
            let sm = SourceManager::new();
            let src = "\
namespace outer { namespace inner { using Base = int; } }
#define REG namespace outer { namespace inner { using Alias = Base; } }
REG
";
            let file = sm.add_virtual("r7.cpp", src.to_owned()).unwrap();
            let at = |s: &str| sm.loc(file, u32::try_from(src.find(s).unwrap()).unwrap());
            let rfind = |s: &str| sm.loc(file, u32::try_from(src.rfind(s).unwrap()).unwrap());

            let reg_site = rfind("REG");
            let reg_span = Span::new(reg_site, reg_site.with_offset(3));
            let body = "namespace outer { namespace inner { using Alias = Base; } }";
            let body_sp = sm.loc(file, u32::try_from(src.rfind(body).unwrap()).unwrap());
            let mac = sm
                .add_expansion(
                    body_sp,
                    u32::try_from(body.len()).unwrap(),
                    reg_span,
                    ExpansionKind::Macro { name: reg_span },
                )
                .unwrap();

            let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
            ast.written_refs.set_on(true);
            ast.decl_extents.set_on(true);
            let tu = ast.tu;
            let outer_sym = interner.intern("outer");
            let inner_sym = interner.intern("inner");
            let base_sym = interner.intern("Base");
            let alias_sym = interner.intern("Alias");

            let (inner_primary, base_decl, inner_macro, alias_decl) = {
                let mut b = AstBuilder::new(&mut ast);
                let outer1 = b.namespace(
                    DeclHead::new(tu, DeclName::ident(outer_sym), at("outer")),
                    false,
                    None,
                );
                let inner1 = b.namespace(
                    DeclHead::new(outer1, DeclName::ident(inner_sym), at("inner")),
                    false,
                    None,
                );
                let base = b.typedef(
                    DeclHead::new(inner1, DeclName::ident(base_sym), at("Base")),
                    DeclKind::TypeAlias,
                    QualType::INT,
                    None,
                );
                let base_ty = b.ast.types.typedef_type(base, QualType::INT);
                let outer2 = b.namespace(
                    DeclHead::new(tu, DeclName::ident(outer_sym), mac.with_offset(10)),
                    false,
                    Some(outer1),
                );
                let inner2 = b.namespace(
                    DeclHead::new(outer2, DeclName::ident(inner_sym), mac.with_offset(28)),
                    false,
                    Some(inner1),
                );
                let alias = b.typedef(
                    DeclHead::new(inner2, DeclName::ident(alias_sym), mac.with_offset(42)),
                    DeclKind::TypeAlias,
                    QualType::new(base_ty, 0),
                    None,
                );
                (inner1, base, inner2, alias)
            };

            let inner1_kw = at("namespace inner");
            let inner1_name = at("inner");
            let inner1_open = inner1_name.with_offset(6);
            let inner1_close = sm.loc(file, u32::try_from(src.find("} }").unwrap()).unwrap());
            ast.decl_extents.set(
                inner_primary,
                make_ns_ext(
                    inner1_kw,
                    Span::new(inner1_name, inner1_name.with_offset(5)),
                    inner1_open,
                    inner1_close,
                ),
            );
            ast.decl_extents.set_namespace_head(
                inner_primary,
                NamespaceHead {
                    namespace_kw: inner1_kw,
                    inline_kw: Loc::INVALID,
                    rbrace: inner1_close,
                    flags: 0,
                },
            );

            ast.decl_extents.set(
                inner_macro,
                make_ns_ext(
                    mac.with_offset(18),
                    Span::new(mac.with_offset(28), mac.with_offset(33)),
                    mac.with_offset(34),
                    mac.with_offset(56),
                ),
            );
            ast.decl_extents.set_namespace_head(
                inner_macro,
                NamespaceHead {
                    namespace_kw: mac.with_offset(18),
                    inline_kw: Loc::INVALID,
                    rbrace: mac.with_offset(56),
                    flags: 0,
                },
            );

            let alias_ext = DeclExtent {
                full: Span::new(mac.with_offset(36), mac.with_offset(55)),
                own: Span::new(mac.with_offset(36), mac.with_offset(55)),
                name: Span::new(mac.with_offset(42), mac.with_offset(47)),
                body: Span::INVALID,
                qual: Loc::INVALID,
                specs_end: Loc::INVALID,
                locus: mac.with_offset(47),
                end: DeclEnd::Semi,
                order_exempt: false,
            };
            ast.decl_extents.set(alias_decl, alias_ext);

            if with_ref {
                ast.written_refs
                    .push(WrittenRef {
                        range: Span::new(mac.with_offset(50), mac.with_offset(54)),
                        enclosing: Some(alias_decl),
                        entity: Some(base_decl),
                        found: Some(base_decl),
                        qualifier: RefQualifier::NONE,
                        role: RefRole::Type,
                        how: RefLookup::Unqualified,
                        flags: 0,
                        extra_flags: 0,
                    })
                    .unwrap();
            }

            ast.written_refs.begin_ns_layout();
            ast.finish_ns_layout(&sm, &interner, kiln_lex::LexOptions::default(), Vec::new(), None);
            (ast, inner_primary, base_decl, inner_macro, alias_decl, body_sp.with_offset(50))
        };

        // With written-ref row present: certifies and pins `Base` as `NamedByBody`.
        let (mut ast, ns, base, inner_macro, alias_decl, base_spelled) = build(true);
        let openings = ns_macro_openings(&ast, ns).expect("present written ref certifies");
        assert_eq!(openings.len(), 1);
        assert_eq!(openings[0].opening, inner_macro);
        assert_eq!(openings[0].members, vec![alias_decl]);
        assert_eq!(
            openings[0].pins,
            vec![MacroPin { decl: base, why: PinWhy::NamedByBody, at: base_spelled }]
        );

        // Non-namespace and out-of-range ids return exact `NsViewError` variants.
        assert_eq!(ns_macro_openings(&ast, base), Err(NsViewError::NotANamespace(base)));
        let bogus = DeclId::new(99_999);
        assert_eq!(ns_macro_openings(&ast, bogus), Err(NsViewError::NoSuchDecl(bogus)));

        // Abandoned layout fails closed (R7).
        ast.written_refs.abandon_ns_layout();
        assert_eq!(ns_macro_openings(&ast, ns), Err(NsViewError::MacroStateUnknown));

        // Missing written-ref row for `Base` inside `Alias` fails closed (R7).
        let (ast_missing, ns_missing, _, _, _, _) = build(false);
        assert_eq!(
            ns_macro_openings(&ast_missing, ns_missing),
            Err(NsViewError::MacroStateUnknown)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn layout_runs_unknown_clears_macro_opening_and_fails_closed() {
        let interner = Arc::new(Interner::new());
        let sm = SourceManager::new();
        let src = "\
namespace outer { namespace inner { } }
#define REG namespace outer { namespace inner { } }
REG
";
        let file = sm.add_virtual("runs_unknown.cpp", src.to_owned()).unwrap();
        let at = |s: &str| sm.loc(file, u32::try_from(src.find(s).unwrap()).unwrap());
        let rfind = |s: &str| sm.loc(file, u32::try_from(src.rfind(s).unwrap()).unwrap());
        let reg_site = rfind("REG");
        let reg_span = Span::new(reg_site, reg_site.with_offset(3));
        let body = "namespace outer { namespace inner { } }";
        let body_sp = sm.loc(file, u32::try_from(src.rfind(body).unwrap()).unwrap());
        let mac = sm
            .add_expansion(
                body_sp,
                u32::try_from(body.len()).unwrap(),
                reg_span,
                ExpansionKind::Macro { name: reg_span },
            )
            .unwrap();

        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        ast.written_refs.set_on(true);
        ast.decl_extents.set_on(true);
        let tu = ast.tu;
        let outer_sym = interner.intern("outer");
        let inner_sym = interner.intern("inner");
        let (inner_primary, inner_macro) = {
            let mut b = AstBuilder::new(&mut ast);
            let outer1 = b.namespace(
                DeclHead::new(tu, DeclName::ident(outer_sym), at("outer")),
                false,
                None,
            );
            let inner1 = b.namespace(
                DeclHead::new(outer1, DeclName::ident(inner_sym), at("inner")),
                false,
                None,
            );
            let outer2 = b.namespace(
                DeclHead::new(tu, DeclName::ident(outer_sym), mac.with_offset(10)),
                false,
                Some(outer1),
            );
            let inner2 = b.namespace(
                DeclHead::new(outer2, DeclName::ident(inner_sym), mac.with_offset(28)),
                false,
                Some(inner1),
            );
            (inner1, inner2)
        };
        ast.decl_extents.set(
            inner_macro,
            make_ns_ext(
                mac.with_offset(18),
                Span::new(mac.with_offset(28), mac.with_offset(33)),
                mac.with_offset(34),
                mac.with_offset(36),
            ),
        );
        ast.decl_extents.set_namespace_head(
            inner_macro,
            NamespaceHead {
                namespace_kw: mac.with_offset(18),
                inline_kw: Loc::INVALID,
                rbrace: mac.with_offset(36),
                flags: 0,
            },
        );
        ast.written_refs.begin_ns_layout();
        ast.finish_ns_layout(&sm, &interner, kiln_lex::LexOptions::default(), Vec::new(), None);

        // Baseline: `runs_known` is true, so the macro opening cause is recorded and reported.
        assert!(
            ast.written_refs.ns_layout.as_deref().unwrap().macro_opening(inner_macro).is_some()
        );
        assert_eq!(ns_macro_openings(&ast, inner_primary).unwrap().len(), 1);

        // Flip `runs_known = false` while keeping `ready = true` and the recorded map entry:
        // both `NsLayout::macro_opening` and `ns_macro_openings` MUST fail closed.
        ast.written_refs.ns_layout.as_deref_mut().unwrap().set_runs_known_for_test(false);
        assert_eq!(ast.written_refs.ns_layout.as_deref().unwrap().macro_opening(inner_macro), None);
        assert_eq!(ns_macro_openings(&ast, inner_primary), Err(NsViewError::MacroStateUnknown));
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn ns_macro_openings_r7_fails_closed_on_embed_origin_and_dropped_row() {
        let make_unit = |mode: u8| {
            let interner = Arc::new(Interner::new());
            let sm = SourceManager::new();
            let src = "\
namespace outer { namespace inner { using Base = int; } }
#define REG namespace outer { namespace inner { using Alias = Base; } }
REG
";
            let file = sm.add_virtual("r7_extra.cpp", src.to_owned()).unwrap();
            let at = |s: &str| sm.loc(file, u32::try_from(src.find(s).unwrap()).unwrap());
            let rfind = |s: &str| sm.loc(file, u32::try_from(src.rfind(s).unwrap()).unwrap());
            let reg_site = rfind("REG");
            let reg_span = Span::new(reg_site, reg_site.with_offset(3));
            let body = "namespace outer { namespace inner { using Alias = Base; } }";
            let body_sp = sm.loc(file, u32::try_from(src.rfind(body).unwrap()).unwrap());
            let mac = sm
                .add_expansion(
                    body_sp,
                    u32::try_from(body.len()).unwrap(),
                    reg_span,
                    ExpansionKind::Macro { name: reg_span },
                )
                .unwrap();
            let embed_loc = sm
                .add_expansion(body_sp.with_offset(50), 4, reg_span, ExpansionKind::Embed)
                .unwrap();

            let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
            ast.written_refs.set_on(true);
            ast.decl_extents.set_on(true);
            let tu = ast.tu;
            let outer_sym = interner.intern("outer");
            let inner_sym = interner.intern("inner");
            let base_sym = interner.intern("Base");
            let alias_sym = interner.intern("Alias");
            let (inner_primary, base_decl, inner_macro, alias_decl) = {
                let mut b = AstBuilder::new(&mut ast);
                let outer1 = b.namespace(
                    DeclHead::new(tu, DeclName::ident(outer_sym), at("outer")),
                    false,
                    None,
                );
                let inner1 = b.namespace(
                    DeclHead::new(outer1, DeclName::ident(inner_sym), at("inner")),
                    false,
                    None,
                );
                let base = b.typedef(
                    DeclHead::new(inner1, DeclName::ident(base_sym), at("Base")),
                    DeclKind::TypeAlias,
                    QualType::INT,
                    None,
                );
                let base_ty = b.ast.types.typedef_type(base, QualType::INT);
                let outer2 = b.namespace(
                    DeclHead::new(tu, DeclName::ident(outer_sym), mac.with_offset(10)),
                    false,
                    Some(outer1),
                );
                let inner2 = b.namespace(
                    DeclHead::new(outer2, DeclName::ident(inner_sym), mac.with_offset(28)),
                    false,
                    Some(inner1),
                );
                let alias = if mode == 1 {
                    None
                } else {
                    let alias_ty =
                        if mode == 2 { QualType::INT } else { QualType::new(base_ty, 0) };
                    Some(b.typedef(
                        DeclHead::new(inner2, DeclName::ident(alias_sym), mac.with_offset(42)),
                        DeclKind::TypeAlias,
                        alias_ty,
                        None,
                    ))
                };
                (inner1, base, inner2, alias)
            };
            ast.decl_extents.set(
                inner_macro,
                make_ns_ext(
                    mac.with_offset(18),
                    Span::new(mac.with_offset(28), mac.with_offset(33)),
                    mac.with_offset(34),
                    mac.with_offset(56),
                ),
            );
            ast.decl_extents.set_namespace_head(
                inner_macro,
                NamespaceHead {
                    namespace_kw: mac.with_offset(18),
                    inline_kw: Loc::INVALID,
                    rbrace: mac.with_offset(56),
                    flags: 0,
                },
            );
            if let Some(alias_decl) = alias_decl {
                let full_span = if mode == 2 {
                    Span::INVALID
                } else {
                    Span::new(mac.with_offset(36), mac.with_offset(55))
                };
                ast.decl_extents.set(
                    alias_decl,
                    DeclExtent {
                        full: full_span,
                        own: full_span,
                        name: Span::new(mac.with_offset(42), mac.with_offset(47)),
                        body: Span::INVALID,
                        qual: Loc::INVALID,
                        specs_end: Loc::INVALID,
                        locus: mac.with_offset(47),
                        end: DeclEnd::Semi,
                        order_exempt: false,
                    },
                );
            }
            if mode == 0 {
                // `Embed` expansion entry: `expansion_loc` is known, so `rows_covering`
                // returns the row, while `token_origin` returns `None` -> `MacroStateUnknown`.
                ast.written_refs
                    .push(WrittenRef {
                        range: Span::new(embed_loc, embed_loc.with_offset(4)),
                        enclosing: alias_decl,
                        entity: Some(base_decl),
                        found: Some(base_decl),
                        qualifier: RefQualifier::NONE,
                        role: RefRole::Type,
                        how: RefLookup::Unqualified,
                        flags: 0,
                        extra_flags: 0,
                    })
                    .unwrap();
            } else if mode == 1 {
                // Empty macro opening + unattributed row with `Span::INVALID`:
                // `WrittenRefCoverage` drops it without a holder proof, so the opening's
                // `rows_covering` call returns `None` -> `MacroStateUnknown`.
                ast.written_refs
                    .push(WrittenRef {
                        range: Span::INVALID,
                        enclosing: None,
                        entity: Some(base_decl),
                        found: Some(base_decl),
                        qualifier: RefQualifier::NONE,
                        role: RefRole::Type,
                        how: RefLookup::Unqualified,
                        flags: 0,
                        extra_flags: 0,
                    })
                    .unwrap();
            }
            ast.written_refs.begin_ns_layout();
            ast.finish_ns_layout(&sm, &interner, kiln_lex::LexOptions::default(), Vec::new(), None);
            (ast, inner_primary)
        };

        let (ast_embed, ns_embed) = make_unit(0);
        assert_eq!(ns_macro_openings(&ast_embed, ns_embed), Err(NsViewError::MacroStateUnknown));

        let (ast_dropped, ns_dropped) = make_unit(1);
        assert_eq!(
            ns_macro_openings(&ast_dropped, ns_dropped),
            Err(NsViewError::MacroStateUnknown)
        );

        let (ast_member_cov, ns_member_cov) = make_unit(2);
        assert_eq!(
            ns_macro_openings(&ast_member_cov, ns_member_cov),
            Err(NsViewError::MacroStateUnknown)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn ns_macro_openings_r7_walks_loop_body_statements() {
        use crate::decl::{FnSpec, VarSpec};
        use crate::expr::{ExprFlags, NonOdrUse};
        use crate::stmt::LoopData;
        use crate::types::{ExcSpec, FuncInfo};

        let build = |with_ref: bool| {
            let interner = Arc::new(Interner::new());
            let sm = SourceManager::new();
            let src = "\
namespace outer { namespace inner { extern int val; } }
#define REG namespace outer { namespace inner { void f() { for (;;) { val; } } } }
REG
";
            let file = sm.add_virtual("r7_loop.cpp", src.to_owned()).unwrap();
            let at = |s: &str| sm.loc(file, u32::try_from(src.find(s).unwrap()).unwrap());
            let rfind = |s: &str| sm.loc(file, u32::try_from(src.rfind(s).unwrap()).unwrap());
            let reg_site = rfind("REG");
            let reg_span = Span::new(reg_site, reg_site.with_offset(3));
            let body = "namespace outer { namespace inner { void f() { for (;;) { val; } } } }";
            let body_sp = sm.loc(file, u32::try_from(src.rfind(body).unwrap()).unwrap());
            let mac = sm
                .add_expansion(
                    body_sp,
                    u32::try_from(body.len()).unwrap(),
                    reg_span,
                    ExpansionKind::Macro { name: reg_span },
                )
                .unwrap();

            let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
            ast.written_refs.set_on(true);
            ast.decl_extents.set_on(true);
            let tu = ast.tu;
            let outer_sym = interner.intern("outer");
            let inner_sym = interner.intern("inner");
            let val_sym = interner.intern("val");
            let f_sym = interner.intern("f");

            let (inner_primary, val_decl, inner_macro, fn_decl) = {
                let mut b = AstBuilder::new(&mut ast);
                let outer1 = b.namespace(
                    DeclHead::new(tu, DeclName::ident(outer_sym), at("outer")),
                    false,
                    None,
                );
                let inner1 = b.namespace(
                    DeclHead::new(outer1, DeclName::ident(inner_sym), at("inner")),
                    false,
                    None,
                );
                let val = b.var(
                    DeclHead::new(inner1, DeclName::ident(val_sym), at("val")),
                    QualType::INT,
                    VarSpec::default(),
                    None,
                );
                let outer2 = b.namespace(
                    DeclHead::new(tu, DeclName::ident(outer_sym), mac.with_offset(10)),
                    false,
                    Some(outer1),
                );
                let inner2 = b.namespace(
                    DeclHead::new(outer2, DeclName::ident(inner_sym), mac.with_offset(28)),
                    false,
                    Some(inner1),
                );
                let fn_ty =
                    b.ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
                let fn_d = b.function(
                    DeclHead::new(inner2, DeclName::ident(f_sym), mac.with_offset(41)),
                    DeclKind::Function,
                    fn_ty,
                    FnSpec::default(),
                    None,
                );
                let val_ref = b.decl_ref(
                    val,
                    QualType::INT,
                    mac.with_offset(58),
                    None,
                    NonOdrUse::None,
                    ExprFlags::NONE,
                );
                let ref_stmt = b.expr_stmt(val_ref);
                let loop_body = b.compound(&[ref_stmt], mac.with_offset(56), mac.with_offset(63));
                let for_s = b.for_stmt(
                    LoopData { body: Some(loop_body), ..LoopData::default() },
                    mac.with_offset(47),
                );
                let fn_body = b.compound(&[for_s], mac.with_offset(45), mac.with_offset(65));
                b.set_body(fn_d, fn_body).unwrap();
                (inner1, val, inner2, fn_d)
            };

            ast.decl_extents.set(
                inner_macro,
                make_ns_ext(
                    mac.with_offset(18),
                    Span::new(mac.with_offset(28), mac.with_offset(33)),
                    mac.with_offset(34),
                    mac.with_offset(67),
                ),
            );
            ast.decl_extents.set_namespace_head(
                inner_macro,
                NamespaceHead {
                    namespace_kw: mac.with_offset(18),
                    inline_kw: Loc::INVALID,
                    rbrace: mac.with_offset(67),
                    flags: 0,
                },
            );
            ast.decl_extents.set(
                fn_decl,
                DeclExtent {
                    full: Span::new(mac.with_offset(36), mac.with_offset(66)),
                    own: Span::new(mac.with_offset(36), mac.with_offset(66)),
                    name: Span::new(mac.with_offset(41), mac.with_offset(42)),
                    body: Span::new(mac.with_offset(45), mac.with_offset(66)),
                    qual: Loc::INVALID,
                    specs_end: Loc::INVALID,
                    locus: mac.with_offset(42),
                    end: DeclEnd::Brace,
                    order_exempt: false,
                },
            );
            if with_ref {
                ast.written_refs
                    .push(WrittenRef {
                        range: Span::new(mac.with_offset(58), mac.with_offset(61)),
                        enclosing: Some(fn_decl),
                        entity: Some(val_decl),
                        found: Some(val_decl),
                        qualifier: RefQualifier::NONE,
                        role: RefRole::Expr,
                        how: RefLookup::Unqualified,
                        flags: 0,
                        extra_flags: 0,
                    })
                    .unwrap();
            }
            ast.written_refs.begin_ns_layout();
            ast.finish_ns_layout(&sm, &interner, kiln_lex::LexOptions::default(), Vec::new(), None);
            (ast, inner_primary, val_decl, body_sp.with_offset(58))
        };

        let (ast_ok, ns_ok, val_ok, val_spelled) = build(true);
        let openings = ns_macro_openings(&ast_ok, ns_ok).expect("present loop-body ref certifies");
        assert_eq!(openings.len(), 1);
        assert_eq!(
            openings[0].pins,
            vec![MacroPin { decl: val_ok, why: PinWhy::NamedByBody, at: val_spelled }]
        );

        let (ast_missing, ns_missing, _, _) = build(false);
        assert_eq!(
            ns_macro_openings(&ast_missing, ns_missing),
            Err(NsViewError::MacroStateUnknown)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn ns_macro_openings_r7_walks_all_stmt_expr_type_decl_arms() {
        use crate::decl::{DeclMisc, FnSpec, NewDecl, Payload, TagKind, VarSpec};
        use crate::expr::{
            DeclRefExtra, ExprFlags, NewExtra, NewInitStyle, NonOdrUse, Radix, ValueCategory,
        };
        use crate::ids::{ListId, RawId};
        use crate::lambda::LambdaData;
        use crate::stmt::{CaseData, CoroutineBodyData, IfData, IfKind, RangeForData, SwitchData};
        use crate::templates::{Requirement, SpecKind};
        use crate::types::{ExcSpec, FuncInfo, TagKeyword, TemplateArg};

        #[derive(Clone, Copy, Debug)]
        enum Case {
            SwitchBody,
            CaseSub,
            IfCondVar,
            CatchBlock,
            RangeForBody,
            CoroutineBody,
            LambdaBody,
            StmtExprBody,
            NewAllocatedType,
            ExplicitCastType,
            DeclRefQualifier,
            UsingDirectiveAlias,
            StaticAssertCond,
            MemberExprTarget,
            RequiresExprReq,
            ConceptSpecExpr,
            DecltypeOperand,
            TemplateIdQualifier,
            AliasTemplateSpecArg,
            RecoveryExprFailsClosed,
        }

        let run_case = |case: Case,
                        with_target_ref: bool|
         -> Result<Vec<MacroOpening>, NsViewError> {
            let interner = Arc::new(Interner::new());
            let sm = SourceManager::new();
            let src = "\
namespace outer { namespace inner { extern int val; } }
#define REG namespace outer { namespace inner { /* body placeholder padding for offsets */ } }
REG
";
            let file = sm.add_virtual("r7_matrix.cpp", src.to_owned()).unwrap();
            let at = |s: &str| sm.loc(file, u32::try_from(src.find(s).unwrap()).unwrap());
            let rfind = |s: &str| sm.loc(file, u32::try_from(src.rfind(s).unwrap()).unwrap());
            let reg_site = rfind("REG");
            let reg_span = Span::new(reg_site, reg_site.with_offset(3));
            let body = "namespace outer { namespace inner { /* body placeholder padding for offsets */ } }";
            let body_sp = sm.loc(file, u32::try_from(src.rfind(body).unwrap()).unwrap());
            let mac = sm
                .add_expansion(
                    body_sp,
                    u32::try_from(body.len()).unwrap(),
                    reg_span,
                    ExpansionKind::Macro { name: reg_span },
                )
                .unwrap();

            let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
            ast.written_refs.set_on(true);
            ast.decl_extents.set_on(true);
            let tu = ast.tu;
            let sym = |s: &str| interner.intern(s);

            let (inner_primary, inner_macro, member_decl, extra_refs, target_ref) = {
                let mut b = AstBuilder::new(&mut ast);
                let outer1 = b.namespace(
                    DeclHead::new(tu, DeclName::ident(sym("outer")), at("outer")),
                    false,
                    None,
                );
                let inner1 = b.namespace(
                    DeclHead::new(outer1, DeclName::ident(sym("inner")), at("inner")),
                    false,
                    None,
                );
                let detail = b.namespace(
                    DeclHead::new(inner1, DeclName::ident(sym("detail")), at("inner")),
                    false,
                    None,
                );
                let pd_alias = b.namespace_alias(
                    DeclHead::new(inner1, DeclName::ident(sym("pd")), at("inner")),
                    detail,
                    None,
                );
                let val = b.var(
                    DeclHead::new(inner1, DeclName::ident(sym("val")), at("val")),
                    QualType::INT,
                    VarSpec::default(),
                    None,
                );
                let target_rec = b.record(
                    DeclHead::new(inner1, DeclName::ident(sym("Target")), at("val")),
                    TagKind::Struct,
                    None,
                );
                let target_ty = QualType::unqual(b.ast.types.record_type(target_rec));
                let target_ptr = b.ast.types.pointer_to(target_ty);
                let fld = b.field(
                    DeclHead::new(target_rec, DeclName::ident(sym("fld")), at("val")),
                    QualType::INT,
                    None,
                    0,
                );
                let obj = b.var(
                    DeclHead::new(inner1, DeclName::ident(sym("obj")), at("val")),
                    target_ty,
                    VarSpec::default(),
                    None,
                );

                let outer2 = b.namespace(
                    DeclHead::new(tu, DeclName::ident(sym("outer")), mac.with_offset(10)),
                    false,
                    Some(outer1),
                );
                let inner2 = b.namespace(
                    DeclHead::new(outer2, DeclName::ident(sym("inner")), mac.with_offset(28)),
                    false,
                    Some(inner1),
                );

                let zero = b.int_literal(QualType::INT, 0, Radix::Decimal, mac.with_offset(46));
                let val_ref = b.decl_ref(
                    val,
                    QualType::INT,
                    mac.with_offset(52),
                    None,
                    NonOdrUse::None,
                    ExprFlags::NONE,
                );
                let val_stmt = b.expr_stmt(val_ref);
                let fn_ty =
                    b.ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);

                let make_fn_with = |b: &mut AstBuilder<'_>, stmt: StmtId| -> DeclId {
                    let fn_d = b.function(
                        DeclHead::new(inner2, DeclName::ident(sym("f")), mac.with_offset(40)),
                        DeclKind::Function,
                        fn_ty,
                        FnSpec::default(),
                        None,
                    );
                    let body_s = b.compound(&[stmt], mac.with_offset(42), mac.with_offset(70));
                    b.set_body(fn_d, body_s).unwrap();
                    fn_d
                };

                let mut extra_refs: Vec<(DeclId, RefRole, u32)> = Vec::new();
                let (member_decl, target_ref) = match case {
                    Case::SwitchBody => {
                        let sw_body =
                            b.compound(&[val_stmt], mac.with_offset(50), mac.with_offset(62));
                        let sw = b.switch_stmt(
                            SwitchData {
                                init: None,
                                cond_var: None,
                                cond: zero,
                                body: sw_body,
                                cases: ListId::EMPTY,
                            },
                            mac.with_offset(44),
                        );
                        (make_fn_with(&mut b, sw), Some((val, RefRole::Expr, 52)))
                    }
                    Case::CaseSub => {
                        let cs = b.case_stmt(
                            CaseData { lhs: zero, rhs: None, sub: val_stmt },
                            mac.with_offset(48),
                        );
                        let sw_body = b.compound(&[cs], mac.with_offset(46), mac.with_offset(62));
                        let sw = b.switch_stmt(
                            SwitchData {
                                init: None,
                                cond_var: None,
                                cond: zero,
                                body: sw_body,
                                cases: ListId::EMPTY,
                            },
                            mac.with_offset(44),
                        );
                        (make_fn_with(&mut b, sw), Some((val, RefRole::Expr, 52)))
                    }
                    Case::IfCondVar => {
                        let fn_d = b.function(
                            DeclHead::new(inner2, DeclName::ident(sym("f")), mac.with_offset(40)),
                            DeclKind::Function,
                            fn_ty,
                            FnSpec::default(),
                            None,
                        );
                        let cv = b.var(
                            DeclHead::new(fn_d, DeclName::ident(sym("cv")), mac.with_offset(50)),
                            target_ty,
                            VarSpec::default(),
                            None,
                        );
                        let empty_then = b.compound(&[], mac.with_offset(56), mac.with_offset(58));
                        let ifs = b.if_stmt(
                            IfKind::Ordinary,
                            IfData {
                                init: None,
                                cond_var: Some(cv),
                                cond: None,
                                then: Some(empty_then),
                                els: None,
                            },
                            mac.with_offset(44),
                        );
                        let body_s = b.compound(&[ifs], mac.with_offset(42), mac.with_offset(70));
                        b.set_body(fn_d, body_s).unwrap();
                        (fn_d, Some((target_rec, RefRole::Type, 48)))
                    }
                    Case::CatchBlock => {
                        let empty_try = b.compound(&[], mac.with_offset(46), mac.with_offset(48));
                        let catch_blk =
                            b.compound(&[val_stmt], mac.with_offset(50), mac.with_offset(62));
                        let catch_s = b.catch_stmt(None, catch_blk, mac.with_offset(49));
                        let try_s = b.try_stmt(empty_try, &[catch_s], mac.with_offset(44));
                        (make_fn_with(&mut b, try_s), Some((val, RefRole::Expr, 52)))
                    }
                    Case::RangeForBody => {
                        let fn_d = b.function(
                            DeclHead::new(inner2, DeclName::ident(sym("f")), mac.with_offset(40)),
                            DeclKind::Function,
                            fn_ty,
                            FnSpec::default(),
                            None,
                        );
                        let range_v = b.var(
                            DeclHead::new(fn_d, DeclName::ident(sym("__r")), mac.with_offset(45)),
                            QualType::INT,
                            VarSpec::default(),
                            None,
                        );
                        let loop_v = b.var(
                            DeclHead::new(fn_d, DeclName::ident(sym("x")), mac.with_offset(48)),
                            QualType::INT,
                            VarSpec::default(),
                            None,
                        );
                        let rf_body =
                            b.compound(&[val_stmt], mac.with_offset(50), mac.with_offset(62));
                        let rf = b.cxx_for_range_stmt(
                            RangeForData {
                                init: None,
                                range: range_v,
                                begin: None,
                                end: None,
                                cond: None,
                                inc: None,
                                loop_var: loop_v,
                                body: rf_body,
                                colon: mac.with_offset(49),
                            },
                            mac.with_offset(44),
                        );
                        let body_s = b.compound(&[rf], mac.with_offset(42), mac.with_offset(70));
                        b.set_body(fn_d, body_s).unwrap();
                        (fn_d, Some((val, RefRole::Expr, 52)))
                    }
                    Case::CoroutineBody => {
                        let fn_d = b.function(
                            DeclHead::new(inner2, DeclName::ident(sym("f")), mac.with_offset(40)),
                            DeclKind::Function,
                            fn_ty,
                            FnSpec::default(),
                            None,
                        );
                        let prom = b.var(
                            DeclHead::new(fn_d, DeclName::ident(sym("__p")), mac.with_offset(45)),
                            QualType::INT,
                            VarSpec::default(),
                            None,
                        );
                        let prom_s = b.decl_stmt(&[prom], mac.with_offset(45));
                        let user_body =
                            b.compound(&[val_stmt], mac.with_offset(50), mac.with_offset(62));
                        let coro = b.coroutine_body_stmt(
                            CoroutineBodyData {
                                body: user_body,
                                promise: prom,
                                promise_stmt: prom_s,
                                init_suspend: zero,
                                final_suspend: zero,
                                on_exception: None,
                                on_fallthrough: None,
                                allocate: zero,
                                deallocate: zero,
                                return_value: zero,
                                result_decl: None,
                                return_stmt: None,
                                return_on_alloc_failure: None,
                                param_moves: ListId::EMPTY,
                            },
                            mac.with_offset(44),
                        );
                        b.set_body(fn_d, coro).unwrap();
                        (fn_d, Some((val, RefRole::Expr, 52)))
                    }
                    Case::LambdaBody => {
                        let fn_d = b.function(
                            DeclHead::new(inner2, DeclName::ident(sym("f")), mac.with_offset(40)),
                            DeclKind::Function,
                            fn_ty,
                            FnSpec::default(),
                            None,
                        );
                        let closure = b.closure_record(
                            DeclHead::new(fn_d, DeclName::EMPTY, mac.with_offset(46))
                                .flags(DeclFlags::IMPLICIT),
                            false,
                        );
                        let closure_ty = QualType::unqual(b.ast.types.record_type(closure));
                        let lam_body =
                            b.compound(&[val_stmt], mac.with_offset(50), mac.with_offset(62));
                        let mut lam_data = LambdaData::new(closure, mac.with_offset(46));
                        lam_data.body = Some(lam_body);
                        let lam_id = b.ast.exprs.lambdas.push(lam_data);
                        let lam_e = b.lambda_expr(
                            lam_id,
                            closure_ty,
                            false,
                            mac.with_offset(46),
                            mac.with_offset(62),
                        );
                        let es = b.expr_stmt(lam_e);
                        let body_s = b.compound(&[es], mac.with_offset(42), mac.with_offset(70));
                        b.set_body(fn_d, body_s).unwrap();
                        (fn_d, Some((val, RefRole::Expr, 52)))
                    }
                    Case::StmtExprBody => {
                        let se_body =
                            b.compound(&[val_stmt], mac.with_offset(50), mac.with_offset(62));
                        let se = b.stmt_expr(
                            se_body,
                            QualType::VOID,
                            None,
                            false,
                            mac.with_offset(46),
                            mac.with_offset(63),
                        );
                        let es = b.expr_stmt(se);
                        (make_fn_with(&mut b, es), Some((val, RefRole::Expr, 52)))
                    }
                    Case::NewAllocatedType => {
                        let ne = b.cxx_new(
                            target_ptr,
                            ExprFlags::NONE,
                            NewInitStyle::None,
                            NewExtra {
                                allocated_ty: target_ty,
                                array_size: None,
                                init: None,
                                placement: None,
                                operator_new: None,
                                operator_delete: None,
                                type_loc: mac.with_offset(52),
                            },
                            mac.with_offset(46),
                            mac.with_offset(58),
                        );
                        let es = b.expr_stmt(ne);
                        (make_fn_with(&mut b, es), Some((target_rec, RefRole::Type, 52)))
                    }
                    Case::ExplicitCastType => {
                        let ce = b.cast(
                            ExprKind::CXXStaticCastExpr,
                            CastKind::NullToPointer,
                            zero,
                            target_ptr,
                            ValueCategory::PRValue,
                            None,
                            mac.with_offset(46),
                            ExprFlags::NONE,
                        );
                        b.set_cast_written_type(ce, target_ptr);
                        let es = b.expr_stmt(ce);
                        (make_fn_with(&mut b, es), Some((target_rec, RefRole::Type, 52)))
                    }
                    Case::DeclRefQualifier => {
                        let nns = b.ast.types.nns(Nns::Namespace { prefix: None, ns: detail });
                        let qref = b.decl_ref(
                            val,
                            QualType::INT,
                            mac.with_offset(54),
                            Some(DeclRefExtra {
                                qualifier: Some(nns),
                                template_args: None,
                                found_decl: None,
                            }),
                            NonOdrUse::None,
                            ExprFlags::NONE,
                        );
                        let es = b.expr_stmt(qref);
                        extra_refs.push((val, RefRole::Expr, 54));
                        (make_fn_with(&mut b, es), Some((detail, RefRole::Nns, 48)))
                    }
                    Case::UsingDirectiveAlias => {
                        let ud = b.ast.decls.push(
                            NewDecl {
                                kind: DeclKind::UsingDirective,
                                flags: DeclFlags::empty(),
                                misc: DeclMisc::default(),
                                name: DeclName::EMPTY,
                                ctx: Some(inner2),
                                loc: mac.with_offset(44),
                                ty: None,
                            },
                            Payload::None(detail.raw()),
                        );
                        b.ast.decls.append_member(inner2, ud);
                        // Written ref names the namespace alias `pd` (`pd -> detail`).
                        (ud, Some((pd_alias, RefRole::UsingDirective, 52)))
                    }
                    Case::StaticAssertCond => {
                        let sa = b.static_assert(inner2, mac.with_offset(44), val_ref, None);
                        (sa, Some((val, RefRole::Expr, 52)))
                    }
                    Case::MemberExprTarget => {
                        let obj_ref = b.decl_ref(
                            obj,
                            target_ty,
                            mac.with_offset(46),
                            None,
                            NonOdrUse::None,
                            ExprFlags::NONE,
                        );
                        let mem_e =
                            b.member(obj_ref, fld, QualType::INT, false, mac.with_offset(52), None);
                        let es = b.expr_stmt(mem_e);
                        extra_refs.push((obj, RefRole::Expr, 46));
                        (make_fn_with(&mut b, es), Some((fld, RefRole::Member, 52)))
                    }
                    Case::RequiresExprReq => {
                        let fn_d = b.function(
                            DeclHead::new(inner2, DeclName::ident(sym("f")), mac.with_offset(40)),
                            DeclKind::Function,
                            fn_ty,
                            FnSpec::default(),
                            None,
                        );
                        let req_body = b.requires_body(fn_d, mac.with_offset(46));
                        let req_e = b.requires_expr(
                            req_body,
                            &[],
                            &[Requirement::Simple(val_ref)],
                            QualType::BOOL,
                            mac.with_offset(46),
                            mac.with_offset(60),
                        );
                        let es = b.expr_stmt(req_e);
                        let body_s = b.compound(&[es], mac.with_offset(42), mac.with_offset(70));
                        b.set_body(fn_d, body_s).unwrap();
                        (fn_d, Some((val, RefRole::Expr, 52)))
                    }
                    Case::ConceptSpecExpr => {
                        let tpl =
                            b.template_param_list(at("val"), at("val"), at("val"), 0, &[], None);
                        let concept_d = b.concept(
                            DeclHead::new(inner1, DeclName::ident(sym("MyConcept")), at("val")),
                            tpl,
                            zero,
                        );
                        let empty_args = b.ast.types.arg_list(&[]);
                        let cse = b.concept_spec_expr(
                            concept_d,
                            empty_args,
                            QualType::BOOL,
                            mac.with_offset(48),
                        );
                        let es = b.expr_stmt(cse);
                        (make_fn_with(&mut b, es), Some((concept_d, RefRole::Concept, 48)))
                    }
                    Case::DecltypeOperand => {
                        let dt = b.ast.types.decltype_type(val_ref, QualType::INT, None);
                        let v = b.var(
                            DeclHead::new(inner2, DeclName::ident(sym("dv")), mac.with_offset(44)),
                            dt,
                            VarSpec::default(),
                            None,
                        );
                        (v, Some((val, RefRole::Expr, 52)))
                    }
                    Case::TemplateIdQualifier => {
                        let outer_t = b.record(
                            DeclHead::new(inner1, DeclName::ident(sym("Outer")), at("val")),
                            TagKind::Struct,
                            None,
                        );
                        let in_t = b.record(
                            DeclHead::new(outer_t, DeclName::ident(sym("In")), at("val")),
                            TagKind::Struct,
                            None,
                        );
                        let outer_ty = QualType::unqual(b.ast.types.record_type(outer_t));
                        let in_ty = QualType::unqual(b.ast.types.record_type(in_t));
                        let nns_outer = b.ast.types.nns(Nns::Type {
                            prefix: None,
                            ty: outer_ty,
                            template_kw: false,
                        });
                        let elab = b.ast.types.elaborated(TagKeyword::None, Some(nns_outer), in_ty);
                        let v = b.var(
                            DeclHead::new(inner2, DeclName::ident(sym("qv")), mac.with_offset(44)),
                            elab,
                            VarSpec::default(),
                            None,
                        );
                        extra_refs.push((in_t, RefRole::Type, 54));
                        (v, Some((outer_t, RefRole::Type, 48)))
                    }
                    Case::AliasTemplateSpecArg => {
                        let tpl =
                            b.template_param_list(at("val"), at("val"), at("val"), 0, &[], None);
                        let box_pat = b.record(
                            DeclHead::new(inner1, DeclName::ident(sym("Box")), at("val")),
                            TagKind::Struct,
                            None,
                        );
                        let box_tmpl = b.template_decl(DeclKind::ClassTemplate, box_pat, tpl, None);
                        let box_ty = QualType::unqual(b.ast.types.record_type(box_pat));
                        let at_pat = b.typedef(
                            DeclHead::new(inner1, DeclName::ident(sym("AT")), at("val")),
                            DeclKind::TypeAlias,
                            box_ty,
                            None,
                        );
                        let at_tmpl =
                            b.template_decl(DeclKind::TypeAliasTemplate, at_pat, tpl, None);
                        let trait_pat = b.record(
                            DeclHead::new(inner1, DeclName::ident(sym("Trait")), at("val")),
                            TagKind::Struct,
                            None,
                        );
                        let trait_tmpl =
                            b.template_decl(DeclKind::ClassTemplate, trait_pat, tpl, None);
                        let at_tn = b.ast.types.template_name(TemplateName::Template(at_tmpl));
                        let empty_args = b.ast.types.arg_list(&[]);
                        let at_spec_ty = b.ast.types.template_specialization(
                            at_tn,
                            empty_args,
                            Some(box_ty),
                            true,
                        );
                        let written_args = b.ast.types.arg_list(&[TemplateArg::ty(at_spec_ty)]);
                        let canon_args = b.ast.types.arg_list(&[TemplateArg::ty(box_ty)]);
                        let spec =
                            b.class_spec(trait_tmpl, canon_args, canon_args, TagKind::Struct);
                        if let Some((idx, _)) = b.ast.spec_info(spec) {
                            b.ast
                                .templates
                                .update_spec(idx, |s| s.kind = SpecKind::ExplicitSpecialization);
                        }
                        b.ast.templates.set_args_as_written(spec, written_args, true);
                        b.ast.decls.set_lexical_ctx(spec, inner2).unwrap();
                        b.ast.decls.append_member(inner2, spec);
                        // Keep both `Trait` and `Box` rows; dropping `AT` must still fail closed!
                        extra_refs.push((trait_tmpl, RefRole::SpecTarget, 46));
                        extra_refs.push((box_tmpl, RefRole::Type, 48));
                        (spec, Some((at_tmpl, RefRole::Template, 52)))
                    }
                    Case::RecoveryExprFailsClosed => {
                        let rec_e = b.recovery(
                            Some(QualType::INT),
                            ValueCategory::PRValue,
                            &[],
                            mac.with_offset(46),
                        );
                        let es = b.expr_stmt(rec_e);
                        (make_fn_with(&mut b, es), None)
                    }
                };
                (inner1, inner2, member_decl, extra_refs, target_ref)
            };

            ast.decl_extents.set(
                inner_macro,
                make_ns_ext(
                    mac.with_offset(18),
                    Span::new(mac.with_offset(28), mac.with_offset(33)),
                    mac.with_offset(34),
                    mac.with_offset(79),
                ),
            );
            ast.decl_extents.set_namespace_head(
                inner_macro,
                NamespaceHead {
                    namespace_kw: mac.with_offset(18),
                    inline_kw: Loc::INVALID,
                    rbrace: mac.with_offset(79),
                    flags: 0,
                },
            );
            ast.decl_extents.set(
                member_decl,
                DeclExtent {
                    full: Span::new(mac.with_offset(36), mac.with_offset(76)),
                    own: Span::new(mac.with_offset(36), mac.with_offset(76)),
                    name: Span::new(mac.with_offset(40), mac.with_offset(41)),
                    body: Span::new(mac.with_offset(42), mac.with_offset(70)),
                    qual: Loc::INVALID,
                    specs_end: Loc::INVALID,
                    locus: mac.with_offset(41),
                    end: DeclEnd::Brace,
                    order_exempt: false,
                },
            );

            for (ent, role, off) in extra_refs {
                ast.written_refs
                    .push(WrittenRef {
                        range: Span::new(mac.with_offset(off), mac.with_offset(off + 3)),
                        enclosing: Some(member_decl),
                        entity: Some(ent),
                        found: Some(ent),
                        qualifier: RefQualifier::NONE,
                        role,
                        how: RefLookup::Unqualified,
                        flags: 0,
                        extra_flags: 0,
                    })
                    .unwrap();
            }
            if with_target_ref && let Some((ent, role, off)) = target_ref {
                ast.written_refs
                    .push(WrittenRef {
                        range: Span::new(mac.with_offset(off), mac.with_offset(off + 3)),
                        enclosing: Some(member_decl),
                        entity: Some(ent),
                        found: Some(ent),
                        qualifier: RefQualifier::NONE,
                        role,
                        how: RefLookup::Unqualified,
                        flags: 0,
                        extra_flags: 0,
                    })
                    .unwrap();
            }
            ast.written_refs.begin_ns_layout();
            ast.finish_ns_layout(&sm, &interner, kiln_lex::LexOptions::default(), Vec::new(), None);
            ns_macro_openings(&ast, inner_primary)
        };

        for case in [
            Case::SwitchBody,
            Case::CaseSub,
            Case::IfCondVar,
            Case::CatchBlock,
            Case::RangeForBody,
            Case::CoroutineBody,
            Case::LambdaBody,
            Case::StmtExprBody,
            Case::NewAllocatedType,
            Case::ExplicitCastType,
            Case::DeclRefQualifier,
            Case::UsingDirectiveAlias,
            Case::StaticAssertCond,
            Case::MemberExprTarget,
            Case::RequiresExprReq,
            Case::ConceptSpecExpr,
            Case::DecltypeOperand,
            Case::TemplateIdQualifier,
            Case::AliasTemplateSpecArg,
        ] {
            let ok = run_case(case, true);
            assert!(ok.is_ok(), "{case:?}: expected Ok with row present, got {ok:?}");
            let missing = run_case(case, false);
            assert_eq!(
                missing,
                Err(NsViewError::MacroStateUnknown),
                "{case:?}: expected MacroStateUnknown with row dropped"
            );
        }

        assert_eq!(
            run_case(Case::RecoveryExprFailsClosed, true),
            Err(NsViewError::MacroStateUnknown),
            "RecoveryExpr must fail closed with MacroStateUnknown"
        );
    }
}
