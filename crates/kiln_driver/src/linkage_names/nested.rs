//! Objects with no separate external declaration can nevertheless have
//! externally visible names through their enclosing inline/ODR entity.
use super::{
    DeclFlags, DeclId, DeclKind, Emission, Linkage, LinkageKind as K, LinkageUnknown,
    PendingSymbol, Record, Unknown, mangle, member_key,
};

pub(super) struct GroupRows {
    pub(super) rows: Vec<PendingSymbol>,
    pub(super) anon_subobject: bool,
    pub(super) missing_member_key: bool,
}

pub(super) enum Group {
    Nested(DeclId),
    Standalone(Linkage),
    /// Codegen can expose this closure member, but no provider owns it.
    /// A declaration key alone cannot certify its missing owner.
    Unattributed(Linkage),
}

impl Record<'_> {
    // Both the main walk and a prospective enclosing provider must
    // survive the same filter. A dependent pattern supplies no group.
    pub(super) fn group_candidate(&self, d: DeclId) -> bool {
        !self.ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
            && !self.emit.is_templated(d)
            && self.ast.decls.builtin_id(d).is_none()
    }

    pub(super) fn symbol_group(&self, d: DeclId, kind: K) -> Option<Group> {
        let ast = self.ast;
        let linkage = ast.linkage(d);
        if matches!(linkage, Linkage::External | Linkage::Module) {
            return Some(Group::Standalone(linkage));
        }
        if !matches!(kind, K::Class | K::Enum | K::Function) {
            return None;
        }
        let mut current = d;
        let mut closure = None;
        loop {
            // A closure's written owner can differ from its declaration
            // context. Remember crossing it even if the chain ends at a
            // namespace or an owner that cannot supply a record.
            let written = ast.closure_owner(current);
            if written.is_some() {
                closure = Some(current);
            }
            let Some(owner) = written.or_else(|| ast.semantic_parent(current)) else { break };
            if matches!(
                ast.decls.get(owner).kind(),
                DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm
            ) && let Some(context) = ast.semantic_parent(current)
                && let context_linkage @ (Linkage::External | Linkage::Module) =
                    ast.linkage(context)
            {
                // [temp.param] The parameter itself has no ABI group.
                // Use the instantiated closure's class, function or
                // namespace context, including in a named module.
                return self.closure_group(d, kind, Group::Standalone(context_linkage));
            }
            current = ast.first(owner);
            let k = ast.decls.get(current).kind();
            if current == ast.tu || k == DeclKind::Namespace {
                break;
            }
            if (k.is_function()
                || matches!(
                    k,
                    DeclKind::Var
                        | DeclKind::VarTemplateSpecialization
                        | DeclKind::CXXRecord
                        | DeclKind::ClassTemplateSpecialization
                ))
                && let owner_linkage @ (Linkage::External | Linkage::Module) = ast.linkage(current)
            {
                if closure.is_some()
                    && (!self.group_candidate(current)
                        || k == DeclKind::CXXDeductionGuide
                        || ast.is_static_local(current))
                {
                    return self.closure_group(d, kind, Group::Unattributed(owner_linkage));
                }
                return self.externally_visible(d, kind).then_some(Group::Nested(current));
            }
        }
        // No owner was available. An externally emitted closure member
        // still has to make reverse queries partial, even for a context
        // we did not classify above.
        let outer = closure?;
        let linkage =
            if ast.semantic_parent(outer).is_some_and(|p| ast.linkage(p) == Linkage::Module) {
                Linkage::Module
            } else {
                Linkage::External
            };
        self.closure_group(d, kind, Group::Unattributed(linkage))
    }

    fn closure_group(&self, d: DeclId, kind: K, group: Group) -> Option<Group> {
        if kind == K::Function && self.unused_implicit_member(d) {
            return None;
        }
        self.externally_visible(d, kind).then_some(group)
    }

    // A closure declares special members and conversion helpers even
    // when none are needed. On conversion, sema supplies bodies for both
    // the conversion and its invoker. Keep either a body or a use as
    // evidence, and never discard an unconditional or uncertain emission.
    fn unused_implicit_member(&self, d: DeclId) -> bool {
        let ast = self.ast;
        ast.semantic_parent(d).is_some_and(|parent| ast.closure_lambda(parent).is_some())
            && ast.decls.get(d).has(DeclFlags::IMPLICIT)
            && matches!(self.emit.function(d), Emission::OnUse(_))
            && ast.redecls_of(d).all(|r| {
                !ast.decls.get(r).has(DeclFlags::USED)
                    && ast.decls.function(r).is_some_and(|f| f.body.is_none())
            })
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
        provider: &super::providers::Provider,
    ) -> Result<GroupRows, LinkageUnknown> {
        let mut missing_member_key = false;
        let (mut out, mut anon_subobject) =
            self.single_names(d, d, kind, def, emission, &mut missing_member_key)?;
        self.assign_providers(&mut out, d, kind, def, emission, provider);
        for (child, k) in self.nested.remove(&d).unwrap_or_default() {
            // The child has its own emission state. Failure invalidates
            // the entire group, including any names already collected.
            let child_def = self.definition(child, k);
            let child_emission = self.emission(child, k, child_def);
            let start = out.len();
            let (child_rows, child_anon) =
                self.single_names(d, child, k, child_def, child_emission, &mut missing_member_key)?;
            anon_subobject |= child_anon;
            out.extend(child_rows);
            if out.len() > start {
                if let Some(child_key) =
                    member_key::nested_member_key(self.ast, &mut self.tags, d, child, self.key_of)
                {
                    for row in &mut out[start..] {
                        row.symbol.member_key = Some(match row.symbol.member_key.take() {
                            Some(aux) => member_key::scope_under(&child_key, &aux),
                            None => child_key.clone(),
                        });
                    }
                } else {
                    missing_member_key = true;
                }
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
        self.parameter_objects(d, &mut out, &mut missing_member_key);
        self.assign_providers(&mut out[start..], d, kind, def, emission, provider);
        Ok(GroupRows { rows: out, anon_subobject, missing_member_key })
    }

    fn single_names(
        &mut self,
        owner: DeclId,
        d: DeclId,
        kind: K,
        def: Option<DeclId>,
        emission: Emission,
        missing_member_key: &mut bool,
    ) -> Result<(Vec<PendingSymbol>, bool), LinkageUnknown> {
        if self.descriptors.unsupported.contains(&d) {
            return Err(LinkageUnknown::Descriptor);
        }
        let anon_subobject = match emission {
            Emission::Unknown(Unknown::AnonymousSubobject) => true,
            Emission::Unknown(why) => return Err(LinkageUnknown::Emission(why)),
            Emission::NoSymbol(_) => return Ok((Vec::new(), false)),
            _ => false,
        };
        let rows = match kind {
            K::Class | K::Enum => self.class_names(owner, d, emission, missing_member_key)?,
            K::Function => self.function_names(d, emission)?,
            _ => self.variable_names(d, def, emission)?,
        };
        Ok((rows, anon_subobject))
    }
}
