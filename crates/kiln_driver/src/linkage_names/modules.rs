//! Semantic attachment and the ABI entities named by module imports.
use super::{
    Always, Arc, Ast, AttributionUnknown, DeclId, DeclKind, Elsewhere, Emission, LanguageLinkage,
    Linkage, LinkageEntity, LinkageKind, LinkageSymbol, LinkageVariant, ProviderKind, Record,
    decl_identity_key, mangle,
};

/// The module prefix comes from the template, or from the enclosing type
/// for a member. The instantiation's arena owner can be the importing TU.
pub(super) fn attachment(ast: &Ast, mut d: DeclId) -> Option<Arc<str>> {
    if !ast.modules.active {
        return None;
    }
    loop {
        d = ast.first(d);
        if let Some((_, spec)) = ast.spec_info(d) {
            d = ast.first(spec.template);
        }
        if let Some(owner) = ast.semantic_parent(d)
            && matches!(
                ast.decls.get(owner).kind(),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
            )
        {
            d = owner;
            continue;
        }
        return ast.module_attachment(d).map(Arc::from);
    }
}

impl Record<'_> {
    pub(super) fn module_units(&self, out: &mut Vec<LinkageEntity>) {
        let ast = self.ast;
        if !ast.modules.active {
            return;
        }
        if let Some(name) = self.emit.own_module_init_name() {
            out.push(self.initializer(0, name));
        }
        for unit in self.emit.module_import_units() {
            let info = &ast.modules.units[usize::from(unit)];
            if let Some(m) = info.module.as_deref() {
                let name = mangle::mangle_module_initializer(ast, m, info.partition.as_deref());
                out.push(self.initializer(unit, name));
            }
        }
    }

    fn initializer(&self, unit: u16, name: String) -> LinkageEntity {
        let ast = self.ast;
        let info = &ast.modules.units[usize::from(unit)];
        let own = unit == 0;
        let module = info.module.as_deref().expect("named module");
        let qualified =
            info.partition.as_ref().map_or_else(|| module.to_owned(), |p| format!("{module}:{p}"));
        // Module units have no DeclId. The TU identity is a terminal tag
        // in the declaration codec, so extending it is disjoint from all
        // declaration keys. Include the partition, unlike W prefixes.
        let mut key =
            decl_identity_key(ast, self.sm, ast.tu, None).expect("translation unit").into_vec();
        key.extend_from_slice(qualified.as_bytes());
        let emission = if own {
            Emission::Always(Always::Strong)
        } else {
            Emission::Elsewhere(Elsewhere::ImportedModuleUnit)
        };
        let provider_unit: Arc<str> = Arc::from(qualified.as_str());
        let symbol = LinkageSymbol {
            defined_here: own,
            provider: None,
            provider_unit: Some(provider_unit.clone()),
            provider_kind: Some(ProviderKind::Definition),
            variant: LinkageVariant::ModuleInitializer,
            member_key: None,
            name: name.into(),
            emission,
            // The module-unit name is independent of declaration identities.
            attribution: if self.attribution.is_some() {
                Ok(Box::new([]))
            } else {
                Err(AttributionUnknown::NotRequested)
            },
        };
        LinkageEntity {
            decl: ast.tu,
            key: Some(key.into_boxed_slice()),
            kind: LinkageKind::ModuleUnit,
            linkage: Linkage::External,
            location: None,
            definition: None,
            defined_here: own,
            provider: None,
            provider_unit: Some(provider_unit),
            provider_kind: Some(ProviderKind::Definition),
            qualified_name: qualified.into_boxed_str(),
            module: Some(Arc::from(module)),
            language: LanguageLinkage::None,
            inline_odr: false,
            holds_key_function: None,
            emission,
            symbols: Ok(Box::new([symbol])),
        }
    }
}
