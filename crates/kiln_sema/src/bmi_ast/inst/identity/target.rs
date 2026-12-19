//! What an alias-like declaration denotes for cross-parse identities
//! (spec/ast.md §18.12.9 `entity_key`, §18.12.10, WP-5445).

use kiln_ast::decl::DeclKind;
use kiln_ast::types::{TemplateName, TypeView};
use kiln_ast::{Ast, DeclId};

/// What [`decl_identity_target`] gives for a declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityTarget {
    /// The declaration is not alias-like: it is its own target (after a
    /// using-shadow, the declaration the shadow names).
    Direct(DeclId),
    /// What an alias-like declaration denotes: the class or enumeration
    /// of a typedef, alias-declaration or alias template (through a chain
    /// of aliases, without cv-qualifiers), the namespace of a namespace
    /// alias, the one declaration a using-declaration introduces.
    Aliased(DeclId),
    /// The class template of a typedef, alias-declaration or alias
    /// template whose type is a specialization of it that depends on
    /// template parameters (`template <class T> using V = vec<T>;`). Names
    /// the template only: `= vec<T>` and `= vec<T*>` give the same one.
    Template(DeclId),
}

/// Why an alias-like declaration has no [`IdentityTarget`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoIdentityTarget {
    /// The alias denotes no class, enumeration or namespace: a builtin,
    /// pointer, reference, array, member pointer or function type.
    NoClass,
    /// The alias denotes a type that depends on template parameters and is
    /// no specialization of a class template (`typename T::type`, `T`).
    Dependent,
    /// A using-declaration that introduces no declaration, or several
    /// different entities.
    NotOne,
}

/// The declaration that alias-like `d` denotes, by the rule
/// `DeclIdentityMove::entity_key` keys with (spec/ast.md §18.12.9): follow a
/// using-shadow, then a using-declaration with one target, then a
/// namespace alias to its namespace, an alias template to its pattern, and
/// a typedef or alias-declaration to the class or enumeration of its
/// canonical type, or the class template of a dependent specialization.
///
/// # Errors
///
/// An alias-like declaration with no such target, with the reason.
pub fn decl_identity_target(ast: &Ast, d: DeclId) -> Result<IdentityTarget, NoIdentityTarget> {
    let kind = |d| ast.decls.get(d).kind();
    let mut target = ast.strip_shadow(d);
    let mut aliased = false;
    if kind(target) == DeclKind::Using {
        aliased = true;
        let mut shadows = ast.using_shadows(target);
        target = ast.strip_shadow(shadows.next().ok_or(NoIdentityTarget::NotOne)?);
        if shadows.any(|s| ast.entity_key(ast.strip_shadow(s)) != ast.entity_key(target)) {
            return Err(NoIdentityTarget::NotOne);
        }
    }
    if kind(target) == DeclKind::NamespaceAlias {
        let ns = ast.resolve_alias(target);
        return if kind(ns) == DeclKind::Namespace {
            Ok(IdentityTarget::Aliased(ns))
        } else {
            Err(NoIdentityTarget::NoClass)
        };
    }
    if kind(target) == DeclKind::TypeAliasTemplate {
        aliased = true;
        target =
            ast.template_info(target).and_then(|t| t.pattern).ok_or(NoIdentityTarget::NoClass)?;
    }
    if !matches!(kind(target), DeclKind::Typedef | DeclKind::TypeAlias) {
        return Ok(if aliased {
            IdentityTarget::Aliased(target)
        } else {
            IdentityTarget::Direct(target)
        });
    }
    let types = &ast.types;
    let ty = ast.decls.get(target).ty().ok_or(NoIdentityTarget::NoClass)?;
    if let Some(class) = types.as_record(ty).or_else(|| types.as_enum(ty)) {
        return Ok(IdentityTarget::Aliased(class));
    }
    if let TypeView::TemplateSpecialization { name, .. } = types.view(types.canonical(ty).ty())
        && let TemplateName::Template(template) =
            types.template_name_view(types.canonical_template_name(name))
        && kind(template) == DeclKind::ClassTemplate
    {
        return Ok(IdentityTarget::Template(template));
    }
    Err(if types.is_dependent(ty) {
        NoIdentityTarget::Dependent
    } else {
        NoIdentityTarget::NoClass
    })
}
