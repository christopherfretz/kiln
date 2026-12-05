//! The used-but-undefined inventory of a finished translation unit (WP-4517).

use std::fmt::Write as _;

use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{DeclFlags, DeclKind, Defaulted, PayloadClass};
use kiln_ast::dump::AstNames;
use kiln_ast::ids::AttrId;
use kiln_ast::modules::UnitKind;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::write_arg_list_scoped_of;
use kiln_ast::{Ast, DeclId};
use kiln_source::SourceManager;

/// Functions and variables, including members, whose first declaration is
/// `USED` and whose entity has no definition available in this translation
/// unit. Compiler and recognized library builtins are excluded.
///
/// Read the final AST, after end-of-unit instantiation. Yields each entity's
/// first declaration once, in declaration-arena order. Definitions in a
/// textual include or restored PCH count as part of the unit. Imported
/// header-unit definitions and usable inline or implicitly instantiated
/// definitions loaded from named modules also count.
pub fn used_but_undefined(ast: &Ast) -> impl Iterator<Item = DeclId> + '_ {
    let emit = Emit::new(ast, EmissionOpts::default());
    ast.decls.ids().filter(move |&d| {
        let decl = ast.decls.get(d);
        let kind = decl.kind();
        decl.has(DeclFlags::USED)
            && (kind.payload() == PayloadClass::Var
                || kind.is_function() && kind != DeclKind::CXXDeductionGuide)
            && ast.first(d) == d
            && !is_builtin(ast, d)
            && !defined_in_scope(ast, emit, d)
    })
}

fn is_builtin(ast: &Ast, d: DeclId) -> bool {
    ast.decls.builtin_id(d).is_some() || ast.decls.lib_builtin(d).is_some()
}

fn defined_in_scope(ast: &Ast, emit: Emit<'_>, d: DeclId) -> bool {
    ast.redecls_of(d).any(|r| {
        let defined = ast.is_var_definition(r)
            || ast.decls.function(r).is_some_and(|f| {
                f.body.is_some() || f.spec.defaulted() != Defaulted::No || f.spec.is_deleted()
            })
            || (ast.lists.iter::<AttrId>(ast.attrs.of_decl(r)).any(|id| {
                let a = ast.attrs.get(id);
                a.flags & AttrNode::INHERITED == 0
                    && matches!(a.kind, AttrKind::ALIAS | AttrKind::IFUNC)
            }) && ast.alias_definition(d).is_some());
        defined && definition_available(ast, emit, d, r)
    })
}

fn definition_available(ast: &Ast, emit: Emit<'_>, first: DeclId, def: DeclId) -> bool {
    let owner = ast.modules.owner(def).unit;
    if owner == 0 {
        return true;
    }
    if ast.governing_explicit_inst_kind(first) == Some(SpecKind::ExplicitInstantiationDeclaration)
        || emit.explicit_def_imported(first) == Some(true)
    {
        return false;
    }
    match ast.modules.units.get(usize::from(owner)).map(|u| u.kind) {
        Some(UnitKind::Header) => true,
        Some(kind) if kind.is_named() => {
            if ast.decls.get(first).kind().is_function() {
                emit.fn_is_inline(first)
            } else {
                emit.is_implicit_instantiation(first)
                    || ast
                        .redecls_of(first)
                        .any(|r| ast.decls.var(r).is_some_and(|v| v.spec.is_inline()))
            }
        }
        _ => false,
    }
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
