//! Objects with no separate external declaration can nevertheless have
//! externally visible names through their enclosing inline/ODR entity.
use super::{
    DeclId, DeclKind, Emission, Linkage, LinkageKind as K, LinkageUnknown, Record, Symbols, mangle,
};

pub(super) enum Group {
    Nested(DeclId),
    Standalone(Linkage),
}

impl Record<'_> {
    pub(super) fn symbol_group(&self, d: DeclId, kind: K) -> Option<Group> {
        let ast = self.ast;
        let linkage = ast.linkage(d);
        if matches!(linkage, Linkage::External | Linkage::Module) {
            return Some(Group::Standalone(linkage));
        }
        // Follow the semantic owner, including lambdas in initializers
        // (whose declaration context can be the translation unit).
        if !matches!(kind, K::Class | K::Enum | K::Function) {
            return None;
        }
        let mut current = d;
        loop {
            let owner = ast.closure_owner(current).or_else(|| ast.semantic_parent(current))?;
            // [temp.param] A template parameter has no ABI group of its
            // own. A closure in its default can nevertheless emit externally
            // visible members, even for an alias or a type-only class.
            if matches!(
                ast.decls.get(owner).kind(),
                DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm
            ) && let Some(ns) = ast.semantic_parent(current)
                && ast.decls.get(ns).kind() == DeclKind::Namespace
                && ast.linkage(ns) == Linkage::External
            {
                return self
                    .externally_visible(d, kind)
                    .then_some(Group::Standalone(Linkage::External));
            }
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
                return self.externally_visible(d, kind).then_some(Group::Nested(current));
            }
        }
    }

    // Use code generation's visibility rule, not the standard
    // language linkage of the local declaration.
    fn externally_visible(&self, d: DeclId, kind: K) -> bool {
        match kind {
            K::Function => !self.emit.fn_internal(d),
            _ => !mangle::class_is_internal(self.ast, d),
        }
    }

    pub(super) fn group_names(
        &mut self,
        d: DeclId,
        kind: K,
        def: Option<DeclId>,
        emission: Emission,
    ) -> Symbols {
        let mut out = self.single_names(d, kind, def, emission)?;
        for (child, k) in self.nested.remove(&d).unwrap_or_default() {
            // The child has its own emission state. Failure invalidates
            // the entire group, including any names already collected.
            let child_def = self.definition(child, k);
            let child_emission = self.emission(child, k, child_def);
            out.extend(self.single_names(child, k, child_def, child_emission)?);
        }
        self.parameter_objects(d, &mut out);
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
