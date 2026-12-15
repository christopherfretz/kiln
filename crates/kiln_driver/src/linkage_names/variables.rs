//! Storage, guards and Itanium TLS auxiliaries.
use kiln_ast::decl::TlsKind;
use kiln_ast::static_init::{StaticDestruction, StaticInit};
use kiln_ast::templates::SpecKind;

use super::{
    Always, DeclId, Elsewhere, Emission, FxHashMap, LinkageSymbol, LinkageUnknown,
    LinkageVariant as V, OnUse, Record, Symbols, Unknown, mangle, symbol,
};

impl Record<'_> {
    pub(super) fn variable_emission(&self, d: DeclId, def: Option<DeclId>) -> Emission {
        let ast = self.ast;
        if ast.alias_definition(d).is_some() || ast.weakref_target(d).is_some() {
            return Emission::Unknown(Unknown::Attribute);
        }
        if ast.governing_explicit_inst_kind(d) == Some(SpecKind::ExplicitInstantiationDeclaration) {
            return Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration);
        }
        let Some(def) = def else {
            return Emission::Elsewhere(Elsewhere::NoDefinition);
        };
        if self.emit.owned_by_imported_unit(def) {
            return Emission::Elsewhere(Elsewhere::ImportedModuleUnit);
        }
        if self.emit.is_explicit_inst_definition(d) || ast.is_selectany(d) {
            return Emission::Always(Always::WeakOdr);
        }
        if self.emit.is_implicit_instantiation(d) {
            return Emission::OnUse(OnUse::ImplicitInstantiation);
        }
        if ast.is_inline_variable(d) {
            return Emission::OnUse(OnUse::Inline);
        }
        Emission::Always(if ast.is_weak_decl(d) { Always::Weak } else { Always::Strong })
    }

    fn needs_init(&self, d: DeclId) -> Result<bool, LinkageUnknown> {
        let ast = self.ast;
        let fact = ast.static_init_fact(d).ok_or(LinkageUnknown::Initialization)?;
        match (fact.init, fact.destruction) {
            (StaticInit::NotEvaluated(_), _) | (_, None) => Err(LinkageUnknown::Initialization),
            (StaticInit::Dynamic, _) | (_, Some(StaticDestruction::Registered)) => Ok(true),
            _ => Ok(false),
        }
    }

    pub(super) fn variable_names(
        &mut self,
        d: DeclId,
        def: Option<DeclId>,
        emission: Emission,
    ) -> Symbols {
        let ast = self.ast;
        let mut out =
            vec![symbol(V::Ordinary, mangle::mangle_decl(ast, &mut self.anon, d), emission)];
        let tls = ast.decls.var(d).is_some_and(|v| v.spec.tls() == TlsKind::Dynamic);
        let vague = matches!(emission, Emission::OnUse(_) | Emission::Always(Always::WeakOdr));
        let needs =
            if let Some(def) = def { (vague || tls) && self.needs_init(def)? } else { false };
        if vague && needs {
            out.push(symbol(V::Guard, mangle::mangle_guard(ast, &mut self.anon, d, 0), emission));
        }
        if tls
            && (needs || def.is_none() && !ast.decls.var(d).is_some_and(|v| v.spec.is_constinit()))
        {
            let wrapper = if matches!(emission, Emission::Elsewhere(_)) {
                Emission::OnUse(OnUse::Inline)
            } else {
                emission
            };
            out.push(symbol(
                V::TlsWrapper,
                mangle::mangle_thread_local(ast, &mut self.anon, d, "_ZTW"),
                wrapper,
            ));
            out.push(symbol(
                V::TlsInit,
                mangle::mangle_thread_local(ast, &mut self.anon, d, "_ZTH"),
                emission,
            ));
        }
        Ok(out)
    }

    pub(super) fn local_names(
        &mut self,
        f: DeclId,
        emission: Emission,
        out: &mut Vec<LinkageSymbol>,
    ) -> Result<(), LinkageUnknown> {
        let Some(locals) = self.locals.remove(&f) else { return Ok(()) };
        if !self.emit.fn_is_inline(f)
            && !self.emit.is_implicit_instantiation(f)
            && !self.emit.is_explicit_inst_definition(f)
        {
            return Ok(());
        }
        let ast = self.ast;
        let mut counts = FxHashMap::<String, u32>::default();
        for d in locals {
            let index = counts.entry(mangle::decl_name(ast, d)).or_default();
            let name = mangle::mangle_static_local(ast, &mut self.anon, d, *index);
            out.push(symbol(V::StaticLocal, name, emission));
            if self.needs_init(d)? {
                out.push(symbol(
                    V::Guard,
                    mangle::mangle_guard(ast, &mut self.anon, d, *index),
                    emission,
                ));
            }
            *index += 1;
        }
        Ok(())
    }
}
