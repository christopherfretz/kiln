//! The local classes ([class.local]) whose members code generation emits
//! or names without a use.

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{DeclFlags, DeclKind, PayloadClass, TemplLinkKind};
use kiln_ast::ids::{AttrId, DeclId};
use kiln_ast::{Ast, templates};

/// What code generation does with the members of a local class before
/// anything refers to them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EarlyLocalClass {
    /// The class is in this named module unit's purview: its member
    /// functions that are not inline are strong definitions
    /// (spec/modules.md §7).
    pub module_members: bool,
    /// The class or a class nested in it has a member function that is
    /// emitted for an attribute (GNU `used`, `constructor`, `destructor`),
    /// or an unnamed class's, whose name is taken in declaration order.
    pub inline_members: bool,
}

/// [`EarlyLocalClass`] of the declaration `x`: nothing for one that is not
/// the definition of a class directly in a function, a closure type, a
/// templated class and one that an imported named-module unit owns. A member
/// class of a local class is found through that class.
#[must_use]
pub fn early_local_class(ast: &Ast, x: DeclId) -> EarlyLocalClass {
    let n = ast.decls.get(x);
    if n.kind() != DeclKind::CXXRecord
        || n.has(DeclFlags::INVALID)
        || n.has(DeclFlags::DEPENDENT_CTX)
        || !n.ctx().is_some_and(|c| ast.decls.get(c).kind().payload() == PayloadClass::Function)
        || ast.definition(x) != Some(x)
        || ast.closure_lambda(x).is_some()
        // An imported named-module unit's own object already emits its
        // local classes' forced definitions and `global_ctors` entries;
        // emitting them again in an importer would duplicate them. A
        // template instantiated in the importer creates a local class
        // owned by this unit (`!is_imported_named_unit_decl`), so it
        // stays eligible.
        || ast.modules.is_imported_named_unit_decl(x)
    {
        return EarlyLocalClass::default();
    }
    EarlyLocalClass {
        // Only a named module unit has a purview of its own.
        module_members: ast.modules.units.first().is_some_and(|u| u.kind.is_named())
            && ast.module_attachment(x).is_some(),
        inline_members: !is_templated(ast, x) && has_early_inline_member(ast, x, 0),
    }
}

/// Whether a record has no identifier or typedef name for linkage.
#[must_use]
pub fn anonymous_class(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).name().is_empty()
        && ast.decls.typedef_for_anon(d).is_none()
        && ast.closure_lambda(d).is_none()
}

/// Whether `d` or any enclosing semantic context is a template pattern, a
/// partial specialization or, unlike in [`super::Emit::is_templated`], a
/// dependent context.
fn is_templated(ast: &Ast, d: DeclId) -> bool {
    let mut c = Some(d);
    for _ in 0..256 {
        let Some(x) = c else { break };
        let n = ast.decls.get(x);
        if n.has(DeclFlags::DEPENDENT_CTX) || templates::is_template_kind(n.kind()) {
            return true;
        }
        if matches!(
            ast.templ_link(x).get(),
            Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
        ) {
            return true;
        }
        if n.kind() == DeclKind::TranslationUnit {
            return false;
        }
        c = n.ctx();
    }
    false
}

/// Whether declaration `d` (or any of its redeclarations) carries a
/// forced-emission attribute: GNU `used`, or (when `ctor_dtor`) a
/// non-dependent GNU `constructor` / `destructor`.
fn has_decl_forced_attr(ast: &Ast, d: DeclId, ctor_dtor: bool) -> bool {
    ast.redecls_of(d).any(|r| {
        ast.lists.iter::<AttrId>(ast.attrs.of_decl(r)).any(|id| {
            let a = ast.attrs.get(id);
            a.kind == AttrKind::USED
                || (ctor_dtor
                    && matches!(a.kind, AttrKind::CONSTRUCTOR | AttrKind::DESTRUCTOR)
                    && a.flags & AttrNode::PRIORITY_DEPENDENT == 0)
        })
    })
}

/// Whether local class `d` or a nested class has an inline definition
/// that code generation must emit or name before its first reference.
fn has_early_inline_member(ast: &Ast, d: DeclId, depth: usize) -> bool {
    let n = ast.decls.get(d);
    if depth > 256
        || n.has(DeclFlags::INVALID)
        || n.has(DeclFlags::DEPENDENT_CTX)
        || ast.definition(d) != Some(d)
    {
        return false;
    }
    for m in ast.decls.members(d) {
        let mn = ast.decls.get(m);
        if mn.has(DeclFlags::INVALID) || mn.has(DeclFlags::DEPENDENT_CTX) {
            continue;
        }
        match mn.kind() {
            DeclKind::CXXMethod | DeclKind::CXXConversion => {
                let has_body = ast.decls.function(m).is_some_and(|f| {
                    f.body.is_some() && !matches!(f.templ.get(), Some((TemplLinkKind::Pattern, _)))
                });
                if has_body && (anonymous_class(ast, d) || has_decl_forced_attr(ast, m, true)) {
                    return true;
                }
            }
            DeclKind::CXXConstructor | DeclKind::CXXDestructor => {
                let has_body = ast.decls.function(m).is_some_and(|f| {
                    f.body.is_some() && !matches!(f.templ.get(), Some((TemplLinkKind::Pattern, _)))
                });
                if has_body && has_decl_forced_attr(ast, m, false) {
                    return true;
                }
            }
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                if has_early_inline_member(ast, m, depth + 1) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}
