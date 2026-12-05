//! The used-but-undefined inventory of a finished translation unit (WP-4517).

use std::fmt::Write as _;

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{DeclFlags, DeclKind, Defaulted, PayloadClass};
use kiln_ast::dump::AstNames;
use kiln_ast::ids::AttrId;
use kiln_ast::types::write_arg_list_scoped_of;
use kiln_ast::{Ast, DeclId};
use kiln_source::SourceManager;

/// Functions and variables, including members, whose first declaration is
/// `USED` and whose entity has no definition in this translation unit.
///
/// Read the final AST, after end-of-unit instantiation. Yields each entity's
/// first declaration once, in declaration-arena order. Definitions in a
/// textual include or restored PCH count as part of the unit. Definitions
/// owned by a separately imported module or header unit belong to that unit.
pub fn used_but_undefined(ast: &Ast) -> impl Iterator<Item = DeclId> + '_ {
    ast.decls.ids().filter(|&d| {
        let decl = ast.decls.get(d);
        let kind = decl.kind();
        decl.has(DeclFlags::USED)
            && (kind.payload() == PayloadClass::Var
                || kind.is_function() && kind != DeclKind::CXXDeductionGuide)
            && ast.first(d) == d
            && !defined_in_unit(ast, d)
    })
}

fn defined_in_unit(ast: &Ast, d: DeclId) -> bool {
    ast.redecls_of(d).filter(|&r| ast.modules.owner(r).unit == 0).any(|r| {
        ast.is_var_definition(r)
            || ast.decls.function(r).is_some_and(|f| {
                f.body.is_some() || f.spec.defaulted() != Defaulted::No || f.spec.is_deleted()
            })
            || (ast.lists.iter::<AttrId>(ast.attrs.of_decl(r)).any(|id| {
                let a = ast.attrs.get(id);
                a.flags & AttrNode::INHERITED == 0
                    && matches!(a.kind, AttrKind::ALIAS | AttrKind::IFUNC)
            }) && ast.alias_definition(d).is_some())
    })
}

pub(crate) fn dump(ast: &Ast, sm: &SourceManager, out: &mut String) {
    let names = AstNames::for_keys(ast, sm);
    for d in used_but_undefined(ast) {
        let decl = ast.decls.get(d);
        let mut key = names.decl_key(d);
        if decl.kind().payload() == PayloadClass::Var
            && let Some((_, spec)) = ast.spec_info(d)
        {
            let args = ast.types.canonical_args(spec.args);
            write_arg_list_scoped_of(&ast.types, &names, d, args, &mut key);
        }
        let _ = write!(out, "used-but-undefined {} {key:?}", decl.kind().name());
        if let Some(at) = sm.line_col(decl.loc()) {
            let path = sm.file_name(at.file);
            let _ = write!(out, " at {path:?}:{}:{}", at.line, at.col);
        }
        out.push('\n');
    }
}
