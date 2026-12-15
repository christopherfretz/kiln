//! Objects with no separate external declaration can nevertheless have
//! externally visible names through their enclosing inline/ODR entity.
use super::{
    DeclId, DeclKind, Emission, Linkage, LinkageKind as K, LinkageUnknown, Record, Symbols, mangle,
};

impl Record<'_> {
    pub(super) fn nested_owner(&self, d: DeclId, kind: K) -> Option<DeclId> {
        let ast = self.ast;
        // Follow the semantic owner, including lambdas in initializers
        // (whose declaration context can be the translation unit).
        if !matches!(kind, K::Class | K::Enum | K::Function) {
            return None;
        }
        let mut current = d;
        loop {
            let owner = ast.closure_owner(current).or_else(|| ast.semantic_parent(current))?;
            current = ast.first(owner);
            let k = ast.decls.get(current).kind();
            if current == ast.tu || k == DeclKind::Namespace {
                return None;
            }
            if (k.is_function()
                || matches!(
                    k,
                    DeclKind::Var
                        | DeclKind::VarTemplateSpecialization
                        | DeclKind::CXXRecord
                        | DeclKind::ClassTemplateSpecialization
                ))
                && matches!(ast.linkage(current), Linkage::External | Linkage::Module)
            {
                // Use code generation's visibility rule, not the standard
                // language linkage of the local declaration.
                let internal = match kind {
                    K::Function => self.emit.fn_internal(d),
                    _ => mangle::class_is_internal(ast, d),
                };
                return (!internal).then_some(current);
            }
        }
    }

    pub(super) fn group_names(
        &mut self,
        d: DeclId,
        kind: K,
        def: Option<DeclId>,
        emission: Emission,
        provider: &super::providers::Provider,
    ) -> Symbols {
        let mut out = self.single_names(d, kind, def, emission)?;
        self.assign_providers(&mut out, d, kind, def, emission, provider);
        for (child, k) in self.nested.remove(&d).unwrap_or_default() {
            // The child has its own emission state. Failure invalidates
            // the entire group, including any names already collected.
            let child_def = self.definition(child, k);
            let child_emission = self.emission(child, k, child_def);
            let start = out.len();
            out.extend(self.single_names(child, k, child_def, child_emission)?);
            if out.len() > start {
                let body = (k == K::Class)
                    .then(|| self.emit.key_function(child))
                    .flatten()
                    .and_then(|(_, body)| body);
                let child_provider = self.provider(child, k, child_def, child_emission, body);
                self.assign_providers(
                    &mut out[start..],
                    child,
                    k,
                    child_def,
                    child_emission,
                    &child_provider,
                );
            }
        }
        let start = out.len();
        self.parameter_objects(d, &mut out);
        self.assign_providers(&mut out[start..], d, kind, def, emission, provider);
        Ok(out)
    }

    fn single_names(
        &mut self,
        d: DeclId,
        kind: K,
        def: Option<DeclId>,
        emission: Emission,
    ) -> Symbols {
        if self.descriptors.unsupported.contains(&d) {
            return Err(LinkageUnknown::Descriptor);
        }
        match emission {
            Emission::Unknown(why) => Err(LinkageUnknown::Emission(why)),
            Emission::NoSymbol(_) => Ok(Vec::new()),
            _ => match kind {
                K::Class | K::Enum => self.class_names(d, emission),
                K::Function => self.function_names(d, emission),
                _ => self.variable_names(d, def, emission),
            },
        }
    }
}
