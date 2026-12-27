//! The variable templates whose specializations g++ defines otherwise than
//! clang does.
//!
//! g++ 13 and 14 give a specialization of a `const` variable template
//! internal linkage, so it has no guard and no TLS initialization function;
//! g++ 16 gives it both. And no version defines a specialization of a
//! template that is first declared `extern`: the object refers to it, and
//! another one has to define it.

use kiln_ast::Ast;
use kiln_ast::decl::{VarData, VarStorage};
use kiln_ast::ids::{DeclId, QualType};
use kiln_ast::templates::SpecKind;

/// Whether `d` is a specialization of a variable template that is `const`,
/// or whose partial or explicit specialization is. What the arguments make
/// `const` (`v<const int>` of `template <class T> T v`) is not meant.
pub(super) fn is_of_constant_template(ast: &Ast, d: DeclId) -> bool {
    let Some((_, s)) = ast.spec_info(d) else { return false };
    let is_const = |t: QualType| ast.types.effective_quals(t).is_const();
    let mut written = ast.redecls_of(s.template).filter_map(|t| ast.template_info(t)?.pattern);
    written.any(|v| ast.decls.get(v).ty().is_some_and(is_const))
        || ast.decls.var(s.from).is_some() && ast.decls.get(s.from).ty().is_some_and(is_const)
}

/// Whether `d` is instantiated from a variable template, or a partial
/// specialization of one, whose first declaration is `extern` and no
/// definition. A declaration directly in a linkage specification without
/// braces counts as `extern` ([dcl.link]/8).
pub(super) fn is_first_declared_extern(ast: &Ast, d: DeclId) -> bool {
    let Some((_, s)) = ast.spec_info(d) else { return false };
    if s.kind == SpecKind::ExplicitSpecialization {
        return false;
    }
    let of_template = || ast.template_info(ast.first(s.template))?.pattern;
    let of_partial = Some(ast.first(s.from))
        .filter(|&p| ast.decls.var(p).is_some() && of_template().is_none_or(|v| ast.first(v) != p));
    let Some(first) = of_partial.or_else(of_template) else { return false };
    let is_extern = |v: &VarData| {
        v.spec.storage() == VarStorage::Extern
            || ast.decls.is_single_line_linkage(first)
            || ast.decls.is_single_line_linkage(ast.first(s.template))
    };
    ast.decls.var(first).is_some_and(|v| v.init.is_none() && is_extern(v))
}
