//! Auxiliary objects without a stand-alone external declaration.
use super::{
    Always, DeclId, Elsewhere, Emission, LinkageVariant as V, OnUse, PendingSymbol, Record, mangle,
    member_key, symbol_with_key,
};
use kiln_ast::ArgListId;
use kiln_ast::expr::ExprKind;
use kiln_ast::types::ArgView;

impl Record<'_> {
    // Cg::let_global either shares the extending variable's linkage, shares
    // storage across a module boundary, or makes a TU-private copy.
    pub(super) fn temporary_names(
        &mut self,
        d: DeclId,
        local: Option<(&str, u32)>,
        emission: Emission,
        out: &mut Vec<PendingSymbol>,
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
                local.map_or(0, |(_, idx)| idx),
                index,
            );
            out.push(symbol_with_key(
                V::ReferenceTemporary,
                Some(member_key::ref_temp_key(local, index)),
                name,
                state,
                &mut self.anon,
            ));
        }
    }

    // Template parameter objects are shared by value, not uniquely owned
    // by the first specialization that happened to instantiate them.
    pub(super) fn parameter_objects(
        &mut self,
        d: DeclId,
        out: &mut Vec<PendingSymbol>,
        missing_member_key: &mut bool,
    ) {
        if !self.has_parameter_objects {
            return;
        }
        let Some((_, spec)) = self.ast.spec_info(d) else { return };
        if !self.has_structural_argument(spec.args) {
            return;
        }
        let ast = self.ast;
        let mut objects = Vec::new();
        // Template parameter objects are interned by value across the TU.
        // A global REFERENCED bit alone would charge ignore<P{1}> when
        // only addr<P{1}> reads p. Follow the instantiated replacements.
        for decl in ast.redecls_of(d) {
            kiln_ast::dump::for_each_decl_expr(ast, decl, |e| {
                if ast.exprs.get(e).kind() == ExprKind::DeclRefExpr {
                    let target = ast.exprs.decl(e);
                    if ast.decls.get(target).kind() == super::DeclKind::TemplateParamObject
                        && !objects.contains(&target)
                    {
                        objects.push(target);
                    }
                }
            });
        }
        for obj in objects {
            if !mangle::is_internal_symbol(ast, obj) {
                let name = mangle::mangle_param_object(ast, &mut self.anon, obj);
                let mkey = member_key::param_object_key(ast, &mut self.tags, d, obj, self.key_of);
                if mkey.is_none() {
                    *missing_member_key = true;
                }
                out.push(symbol_with_key(
                    V::TemplateParameterObject,
                    mkey,
                    name,
                    Emission::OnUse(OnUse::Inline),
                    &mut self.anon,
                ));
            }
        }
    }

    fn has_structural_argument(&self, args: ArgListId) -> bool {
        let ast = self.ast;
        let mut stack = vec![args];
        while let Some(list) = stack.pop() {
            for arg in ast.types.args(list) {
                match arg.view() {
                    ArgView::Pack(pack) => stack.push(pack),
                    ArgView::Value { ty, .. } if ast.types.as_record(ty).is_some() => return true,
                    _ => {}
                }
            }
        }
        false
    }
}
