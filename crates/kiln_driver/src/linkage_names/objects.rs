//! Auxiliary objects without a stand-alone external declaration.
use super::{
    Always, DeclFlags, DeclId, Elsewhere, Emission, LinkageSymbol, LinkageVariant as V, OnUse,
    Record, mangle, symbol,
};
use kiln_ast::ArgListId;
use kiln_ast::types::ArgView;

impl Record<'_> {
    // Cg::let_global either shares the extending variable's linkage, shares
    // storage across a module boundary, or makes a TU-private copy.
    pub(super) fn temporary_names(
        &mut self,
        d: DeclId,
        local: Option<u32>,
        emission: Emission,
        out: &mut Vec<LinkageSymbol>,
    ) {
        let Some(indices) = self.temporaries.remove(&d) else { return };
        let state = if let Some(imported) = self.emit.module_shared_temporary(d, local.is_some()) {
            if imported {
                Emission::Elsewhere(Elsewhere::ImportedModuleUnit)
            } else {
                Emission::Always(Always::Strong)
            }
        } else if local.is_some()
            || matches!(emission, Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration))
        {
            emission
        } else if mangle::is_internal_symbol(self.ast, d)
            || (!self.emit.var_is_inline(d) && self.emit.var_instantiation_linkage(d).is_none())
        {
            return;
        } else {
            emission
        };
        for index in indices {
            let name = mangle::mangle_ref_temporary(
                self.ast,
                &mut self.anon,
                d,
                local.unwrap_or(0),
                index,
            );
            out.push(symbol(V::ReferenceTemporary, name, state));
        }
    }

    // Template parameter objects are shared by value, not uniquely owned
    // by the first specialization that happened to instantiate them.
    pub(super) fn parameter_objects(&mut self, d: DeclId, out: &mut Vec<LinkageSymbol>) {
        if !self.has_parameter_objects {
            return;
        }
        let Some((_, spec)) = self.ast.spec_info(d) else { return };
        let mut stack = vec![spec.args];
        while let Some(args) = stack.pop() {
            self.parameter_list(args, &mut stack, out);
        }
    }

    fn parameter_list(
        &mut self,
        args: ArgListId,
        stack: &mut Vec<ArgListId>,
        out: &mut Vec<LinkageSymbol>,
    ) {
        let ast = self.ast;
        for a in ast.types.args(args) {
            match a.view() {
                ArgView::Pack(pack) => stack.push(pack),
                ArgView::Value { ty, value } if ast.types.as_record(ty).is_some() => {
                    let key = ast.types.reflection_arg_key(value);
                    let Some(obj) = ast.templates.param_object(key) else { continue };
                    if !ast.decls.get(obj).has(DeclFlags::REFERENCED)
                        || mangle::is_internal_symbol(ast, obj)
                    {
                        continue;
                    }
                    let name = mangle::mangle_param_object(ast, &mut self.anon, obj);
                    if !out.iter().any(|s| s.name.as_ref() == name) {
                        out.push(symbol(
                            V::TemplateParameterObject,
                            name,
                            Emission::OnUse(OnUse::Inline),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
}
