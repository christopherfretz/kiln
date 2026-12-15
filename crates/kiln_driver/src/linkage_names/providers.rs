//! Source providers are a property of each ABI name, even when that
//! name has no separate verification key (e.g. an anonymous member).
use super::{
    Always, Arc, DeclId, Elsewhere, Emission, LinkageKind as K, LinkageLocation, NoSymbol, OnUse,
    PendingSymbol, ProviderKind, Record,
};

pub(super) struct Provider {
    pub(super) defined_here: bool,
    pub(super) site: Option<LinkageLocation>,
    pub(super) unit: Option<Arc<str>>,
    pub(super) kind: Option<ProviderKind>,
}

impl Record<'_> {
    // Instantiating a class does not by itself instantiate its static
    // members ([temp.inst]/3). Only a member that is still implicit can
    // use the generic definition ([temp.expl.spec]/14).
    fn passive_storage_pattern(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let (_, member) = ast.member_spec_info(d)?;
        if member.kind != super::SpecKind::ImplicitInstantiation
            || self.emit.var_instantiation_linkage(d)
                != Some(kiln_abi::emission::VariableInstantiation::Implicit)
        {
            return None;
        }
        ast.redecls_of(member.instantiated_from).find(|&r| ast.is_var_definition(r))
    }

    pub(super) fn provider(
        &mut self,
        d: DeclId,
        kind: K,
        def: Option<DeclId>,
        emission: Emission,
        key_body: Option<DeclId>,
    ) -> Provider {
        let ast = self.ast;
        let local = matches!(emission, Emission::Always(_) | Emission::OnUse(_));
        let passive = if kind == K::StaticMember
            && def.is_none()
            && emission == Emission::Elsewhere(Elsewhere::NoDefinition)
        {
            self.passive_storage_pattern(d)
        } else {
            None
        };
        let pattern = match emission {
            Emission::OnUse(
                OnUse::Inline
                | OnUse::ImplicitInstantiation
                | OnUse::NotUserProvided
                | OnUse::WeakOdr,
            ) => true,
            Emission::Always(Always::Retained) => match kind {
                K::Function => self.emit.discardable_fn(d),
                K::Variable | K::StaticMember => def.is_some_and(|r| self.emit.discardable_var(r)),
                _ => false,
            },
            _ => passive.is_some(),
        };
        let generated =
            kind == K::Function && def.is_none() && local && ast.closure_thunk(d).is_some();
        let source = if local || emission == Emission::Elsewhere(Elsewhere::ImportedModuleUnit) {
            key_body.or(def).or_else(|| {
                if generated {
                    Some(d)
                } else if kind == K::Function
                    && emission == Emission::OnUse(OnUse::ImplicitInstantiation)
                {
                    // Emit::function found a usable body, but [temp.inst]
                    // did not require the concrete member to be instantiated.
                    self.emit.pattern_definition(ast.instantiated_from(d)?)
                } else {
                    None
                }
            })
        } else {
            passive
        };
        // A visible body can be suppressed by an extern template. A
        // deleted definition likewise supplies no callable entry point.
        // Both the group and every individual entry use this predicate.
        let defined_here = !matches!(
            emission,
            Emission::Elsewhere(_)
                | Emission::NoSymbol(NoSymbol::Deleted)
                | Emission::Unknown(super::Unknown::AnonymousSubobject)
        ) && (generated
            || def.is_some_and(|r| local || !self.emit.owned_by_imported_unit(r)));
        let unit = source.and_then(|decl| {
            let owner = ast.modules.owner(decl).unit;
            if local || owner == 0 || !self.emit.owned_by_imported_unit(decl) {
                self.main.map(|file| self.path(file))
            } else {
                ast.modules.units.get(usize::from(owner)).map(|info| Arc::from(info.key.as_str()))
            }
        });
        Provider {
            defined_here,
            site: source.and_then(|r| self.definition_location(r)),
            unit,
            kind: source
                .map(|_| if pattern { ProviderKind::Pattern } else { ProviderKind::Definition }),
        }
    }

    pub(super) fn assign_providers(
        &mut self,
        rows: &mut [PendingSymbol],
        d: DeclId,
        kind: K,
        def: Option<DeclId>,
        emission: Emission,
        provider: &Provider,
    ) {
        for pending in rows {
            let row = &mut pending.symbol;
            let auxiliary;
            let source = if row.emission == emission {
                provider
            } else {
                // A client-side TLS wrapper or inline descriptor need not
                // share the storage or key function's emission obligation.
                auxiliary = self.provider(d, kind, def.or(Some(d)), row.emission, None);
                &auxiliary
            };
            row.defined_here = source.defined_here;
            row.provider.clone_from(&source.site);
            row.provider_unit.clone_from(&source.unit);
            row.provider_kind = source.kind;
        }
    }
}
