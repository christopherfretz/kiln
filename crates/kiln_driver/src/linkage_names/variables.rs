//! Storage, guards and Itanium TLS auxiliaries.
use kiln_abi::emission::VariableInstantiation;
use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{PayloadClass, TlsKind};
use kiln_ast::static_init::{StaticDestruction, StaticInit};

use super::{
    Always, DeclId, Elsewhere, Emission, FxHashMap, LinkageUnknown, LinkageVariant as V, OnUse,
    PendingSymbol, Record, Symbols, Unknown, mangle, member_key, symbol, symbol_with_key,
};

// A written specialization can be lexically at namespace scope. Its
// semantic context still determines membership ([class.static.data]).
pub(super) fn is_member(ast: &Ast, d: DeclId) -> bool {
    ast.decls
        .get(d)
        .ctx()
        .is_some_and(|c| ast.decls.get(c).kind().payload() == PayloadClass::Record)
}

impl Record<'_> {
    // Initializers and emission belong to the concrete specialization,
    // but its synthesized declaration may point into the class body.
    pub(super) fn definition_location(&mut self, d: DeclId) -> Option<super::LinkageLocation> {
        self.location(self.ast.out_of_line_var_instantiation(d).unwrap_or(d))
    }

    pub(super) fn variable_emission(&self, d: DeclId, def: Option<DeclId>) -> Emission {
        let ast = self.ast;
        if ast.alias_definition(d).is_some() || ast.weakref_target(d).is_some() {
            return Emission::Unknown(Unknown::Attribute);
        }
        if ast.is_immediate_var(d) {
            return Emission::NoSymbol(super::NoSymbol::Immediate);
        }
        if self.emit.elsewhere_reason(d) == Some(Elsewhere::ExplicitInstDeclaration) {
            return Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration);
        }
        let Some(def) = def else {
            return Emission::Elsewhere(Elsewhere::NoDefinition);
        };
        // Cg::emit_global_var and Cg::tls_defined_here emit discardable
        // definitions (including their guards) in importers too.
        if !self.emit.discardable_var(def) && self.emit.owned_by_imported_unit(def) {
            return Emission::Elsewhere(Elsewhere::ImportedModuleUnit);
        }
        let inst = self.emit.var_instantiation_linkage(d);
        if self.emit.discardable_var(def) {
            // As `Cg::var_must_emit`, a specialization that is only named
            // is not retained (WP-5674, WP-6004).
            let named_only = ast.is_only_named_var_spec(d, &self.handed_over_vars);
            // Code generation gets an implicit instantiation where a use
            // instantiates its definition and where its walk of the unit
            // finds one. Neither holds for an `auto` member of a class
            // template instance whose initializer Sema has, for the lambda
            // in it, before any use. The same for what an imported unit
            // instantiated.
            let handed_over = inst != Some(VariableInstantiation::Implicit)
                || self.handed_over_vars.contains(&d)
                || self.emit.walk_reaches_var(d);
            let retained = !named_only
                && handed_over
                && (ast.inherited_attr(def, AttrKind::USED).is_some()
                    || ast.static_init_fact(def).is_some_and(|fact| {
                        fact.destruction == Some(StaticDestruction::Registered)
                            || fact.init == StaticInit::Dynamic
                                && ast
                                    .decls
                                    .var(def)
                                    .and_then(|v| v.init)
                                    .is_some_and(|i| self.emit.may_have_side_effects(i))
                    }));
            return if retained {
                Emission::Always(Always::Retained)
            } else if inst.is_some() {
                Emission::OnUse(OnUse::ImplicitInstantiation)
            } else {
                Emission::OnUse(OnUse::Inline)
            };
        }
        Emission::Always(if ast.is_weak_decl(d) {
            Always::Weak
        } else if inst == Some(VariableInstantiation::Explicit)
            || ast.is_selectany(d)
            || self.emit.var_strong_inline(d)
        {
            Always::WeakOdr
        } else {
            Always::Strong
        })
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
        let mut out = vec![symbol(
            V::Ordinary,
            mangle::mangle_decl(ast, &mut self.anon, d),
            emission,
            &mut self.anon,
        )];
        let tls = ast.decls.var(d).is_some_and(|v| v.spec.tls() == TlsKind::Dynamic);
        let vague = matches!(
            emission,
            Emission::OnUse(_)
                | Emission::Always(Always::WeakOdr | Always::Weak | Always::Retained)
        );
        // An extern instantiation can have a definition-shaped AST node
        // without an instantiated initializer. Its zero-initialization
        // fact does not describe the provider (Cg::uses_thread_wrapper).
        let init_def = def.filter(|_| {
            !matches!(emission, Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration))
                || ast.redecls_of(d).any(|r| ast.decls.var(r).is_some_and(|v| v.init.is_some()))
        });
        let needs =
            if let Some(r) = init_def { (vague || tls) && self.needs_init(r)? } else { false };
        if vague && needs {
            out.push(symbol(
                V::Guard,
                mangle::mangle_guard(ast, &mut self.anon, d, 0),
                emission,
                &mut self.anon,
            ));
        }
        if tls {
            self.tls_names(d, init_def, emission, needs, &mut out)?;
        }
        self.temporary_names(d, None, emission, &mut out);
        Ok(out)
    }

    /// `Cg::emit_tls_trailer` exports the wrappers of non-discardable
    /// definitions. `Cg::emit_tls_wrapper_body` creates an initializer
    /// alias only when emitting the corresponding wrapper.
    fn tls_names(
        &mut self,
        d: DeclId,
        def: Option<DeclId>,
        storage: Emission,
        needs: bool,
        out: &mut Vec<PendingSymbol>,
    ) -> Result<(), LinkageUnknown> {
        let ast = self.ast;
        let supplied = matches!(storage, Emission::Elsewhere(_));
        let exported = !supplied && def.is_some_and(|r| !self.emit.discardable_var(r));
        let constant = ast.redecls_of(d).any(|r| {
            ast.decls.var(r).is_some_and(|v| v.spec.is_constinit() || v.spec.is_constexpr())
        });
        // Cg::uses_thread_wrapper checks destruction before constinit.
        let external_cleanup = def.is_none()
            && ast.inherited_attr(d, AttrKind::NO_DESTROY).is_none()
            && ast.decls.get(d).ty().is_some_and(|ty| ast.needs_destruction(ty));
        // Of a specialization that is only named nothing is instantiated, so
        // it is no declaration of a variable that is initialized elsewhere.
        let only_named = ast.is_declared_only_var_spec(d, &self.handed_over_vars);
        let dynamic = needs || external_cleanup || def.is_none() && !constant && !only_named;
        // Constant weak and selectany definitions can acquire an alias
        // through another ordered TLS initializer. The declaration's own
        // initialization evidence cannot settle that question. A discardable
        // weak definition also has no precise conditional weak state here.
        if def.is_some()
            && (ast.is_weak_decl(d) || ast.is_selectany(d))
            && ((!constant && !needs) || (!exported && !supplied))
        {
            return Err(LinkageUnknown::Initialization);
        }
        if !dynamic && !exported && (constant || supplied || !self.pending_tls_initializer(d)) {
            return Ok(());
        }
        let wrapper = if exported {
            Emission::Always(Always::WeakOdr)
        } else if supplied {
            // The wrapper body changes the client copy to linkonce_odr.
            Emission::OnUse(OnUse::Inline)
        } else {
            Emission::OnUse(OnUse::WeakOdr)
        };
        out.push(symbol(
            V::TlsWrapper,
            mangle::mangle_thread_local(ast, &mut self.anon, d, "_ZTW"),
            wrapper,
            &mut self.anon,
        ));
        if dynamic {
            // An initializer's side effects can retain the storage without
            // retaining its entry point. The alias has the storage's linkage.
            let init = if exported || supplied {
                storage
            } else if self.emit.var_instantiation_linkage(d).is_some() {
                Emission::OnUse(OnUse::ImplicitInstantiation)
            } else {
                Emission::OnUse(OnUse::Inline)
            };
            out.push(symbol(
                V::TlsInit,
                mangle::mangle_thread_local(ast, &mut self.anon, d, "_ZTH"),
                init,
                &mut self.anon,
            ));
        }
        Ok(())
    }

    // A use before a pending instantiation is handed to codegen can
    // request a wrapper even if the initializer later folds. No alias is
    // then needed when Cg::emit_tls_wrapper_body examines the final value.
    fn pending_tls_initializer(&self, d: DeclId) -> bool {
        self.emit.var_instantiation_linkage(d).is_some() && self.handed_over_vars.contains(&d)
    }

    pub(super) fn local_names(
        &mut self,
        f: DeclId,
        emission: Emission,
        out: &mut Vec<PendingSymbol>,
    ) -> Result<(), LinkageUnknown> {
        let Some(locals) = self.locals.remove(&f) else { return Ok(()) };
        if self.emit.fn_internal(f)
            || (!self.emit.fn_is_inline(f) && !self.emit.is_explicit_inst_definition(f))
        {
            return Ok(());
        }
        // Cg::static_local uses linkonce_odr for the local storage
        // and its guard even when the enclosing definition is retained.
        let emission = if matches!(emission, Emission::Elsewhere(_)) {
            emission
        } else {
            Emission::OnUse(OnUse::Inline)
        };
        let ast = self.ast;
        let mut counts = FxHashMap::<String, u32>::default();
        for d in locals {
            let var_name = mangle::decl_name(ast, d);
            let index = counts.entry(var_name.clone()).or_default();
            let local_idx = *index;
            let local_key = member_key::static_local_key(&var_name, local_idx);
            let name = mangle::mangle_static_local(ast, &mut self.anon, d, local_idx);
            out.push(symbol_with_key(
                V::StaticLocal,
                Some(local_key.clone()),
                name,
                emission,
                &mut self.anon,
            ));
            if self.needs_init(d)? {
                out.push(symbol_with_key(
                    V::Guard,
                    Some(local_key),
                    mangle::mangle_guard(ast, &mut self.anon, d, local_idx),
                    emission,
                    &mut self.anon,
                ));
            }
            self.temporary_names(d, Some((&var_name, local_idx)), emission, out);
            *index += 1;
        }
        Ok(())
    }
}
