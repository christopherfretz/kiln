//! Terminal redeclaration lookup for declarator fragments.

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ids::{DeclId, QualType};
use kiln_ast::lookup::LookupFlags;
use kiln_ast::names::DeclName;
use kiln_ast::types::{ArgView, TemplateArg};
use kiln_diag::DiagEngine;

use crate::Sema;
use crate::declspec::{Chunk, Declarator, SpecialName};
use crate::target::Target;

/// Options for an end-of-translation-unit designator lookup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesignatorOptions {
    /// Include namespace friend functions that ordinary lookup cannot find.
    pub include_hidden_friends: bool,
}

/// Why an end-of-translation-unit designator lookup failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesignatorError {
    /// The input is not a C++ qualified declarator-id with an optional parameter clause.
    InvalidDesignator,
    /// A component of the qualifier did not resolve to a suitable scope.
    InvalidQualifier,
    /// No declaration in the finished translation unit corresponds to the designator.
    NotFound,
    /// The terminal name only designates targets of using-declarations.
    UsingDeclaration {
        /// The matching using-shadows in the original translation unit.
        shadows: Vec<DeclId>,
    },
    /// The designator does not identify a unique declaration or an overload set.
    Ambiguous {
        /// The conflicting canonical declarations in the original translation unit.
        candidates: Vec<DeclId>,
    },
    /// A private parsing context could not be constructed.
    ScratchSetup,
}

impl<'a, 'sm> Sema<'a, 'sm> {
    /// Starts a private designator query over a copy of a finished AST.
    /// Its implicit declarations are already present.
    pub fn for_designator(ast: kiln_ast::Ast, diags: &'a DiagEngine<'sm>, abi: Target) -> Self {
        let names = [
            "__int128_t",
            "__uint128_t",
            "__builtin_va_list",
            "__size_t",
            "__signed_size_t",
            "__ptrdiff_t",
        ];
        let names = names.map(|name| ast.symbols().get(name).map(DeclName::ident));
        let mut builtin_types = [None; 6];
        for d in ast.decls.ids() {
            let decl = ast.decls.get(d);
            if decl.ctx() == Some(ast.tu)
                && decl.has(DeclFlags::IMPLICIT)
                && !decl.loc().is_valid()
                && let Some(i) = names.iter().position(|&name| name == Some(decl.name()))
            {
                builtin_types[i] = decl.ty();
            }
        }
        let [i, u, va_list, size, signed_size, ptrdiff] = builtin_types;
        let types = abi.types.clone();
        let mut s = Self::with_abi(ast, diags, abi, types);
        s.int128_typedefs = [i, u];
        s.va_list_type = va_list;
        s.size_t_sugar = size.unwrap_or(s.size_t_sugar);
        s.signed_size_t_sugar = signed_size.unwrap_or(s.signed_size_t_sugar);
        s.ptrdiff_t_sugar = ptrdiff.unwrap_or(s.ptrdiff_t_sugar);
        s.restore_module_lookup();
        s
    }

    /// Matches the parsed `d` in the nominated scope's redeclaration
    /// table. Declarations added while parsing the fragment do not
    /// participate in the result.
    ///
    /// # Errors
    ///
    /// See [`DesignatorError`].
    pub fn resolve_designator(
        &mut self,
        d: &Declarator,
        arguments: Option<&[TemplateArg]>,
        original_len: usize,
        options: DesignatorOptions,
    ) -> Result<Vec<DeclId>, DesignatorError> {
        let scope = d.qualifier.ok_or(DesignatorError::InvalidQualifier)?;
        if scope.index() as usize > original_len || self.is_dependent_ctx(scope) {
            return Err(DesignatorError::NotFound);
        }
        let name = self.designator_name(d, scope)?;
        let entries = self.ast.lookup_local(scope, name).iter_with_flags().collect::<Vec<_>>();
        let mut candidates = Vec::new();
        let mut shadows = Vec::new();
        for (entry, flags) in entries {
            if flags.contains(LookupFlags::ADL_ONLY) && !options.include_hidden_friends {
                continue;
            }
            let Some(entry) = self.module_visible_redecl_in(scope, entry) else { continue };
            let shadow = self.kind_of(entry) == DeclKind::UsingShadow;
            let target = self.ast.strip_shadow(entry);
            if self.ast.is_block_scope_extern(target) {
                continue;
            }
            for matched in self.match_designator(target, d, arguments, original_len) {
                if shadow {
                    if entry.index() as usize <= original_len && !shadows.contains(&entry) {
                        shadows.push(entry);
                    }
                } else if !candidates.contains(&matched) {
                    candidates.push(matched);
                }
            }
        }
        if candidates.is_empty() {
            if shadows.is_empty() {
                return Err(DesignatorError::NotFound);
            }
            return Err(DesignatorError::UsingDeclaration { shadows });
        }

        // A tag is hidden by a non-tag in the same target scope.
        let visible = candidates.clone();
        candidates.retain(|&tag| {
            !kiln_ast::lookup::is_tag_kind(self.kind_of(tag))
                || !visible.iter().any(|&other| {
                    !kiln_ast::lookup::is_tag_kind(self.kind_of(other))
                        && self.designator_owner(tag) == self.designator_owner(other)
                })
        });
        candidates.sort_unstable_by_key(|d| d.index());
        if candidates.len() > 1 && self.ambiguous_designator(&candidates, !d.chunks.is_empty()) {
            return Err(DesignatorError::Ambiguous { candidates });
        }
        Ok(candidates)
    }

    fn designator_name(
        &mut self,
        d: &Declarator,
        scope: DeclId,
    ) -> Result<DeclName, DesignatorError> {
        match d.special.map(|(name, _)| name) {
            Some(SpecialName::Operator(op)) => Ok(DeclName::operator(op)),
            Some(SpecialName::LiteralOperator(suffix)) => Ok(DeclName::literal_operator(suffix)),
            Some(SpecialName::Conversion(ty)) => {
                let ty = self.ast.types.canonical(ty);
                Ok(self.ast.names.conversion(ty))
            }
            Some(s @ (SpecialName::Constructor(name) | SpecialName::Destructor(name))) => {
                if !kiln_ast::assoc::is_class_kind(self.kind_of(scope)) {
                    return Err(DesignatorError::InvalidQualifier);
                }
                if self.ast.decls.get(scope).name().as_ident() != Some(name) {
                    return Err(DesignatorError::InvalidDesignator);
                }
                let ty = self.ast.types.record_type(self.ast.first(scope));
                let name = match s {
                    SpecialName::Constructor(_) => self.ast.names.find_constructor(ty),
                    _ => self.ast.names.find_destructor(ty),
                };
                name.ok_or(DesignatorError::NotFound)
            }
            Some(SpecialName::DeductionGuide(_)) => Err(DesignatorError::InvalidDesignator),
            None => d
                .name
                .map(|(name, _)| DeclName::ident(name))
                .ok_or(DesignatorError::InvalidDesignator),
        }
    }

    fn match_designator(
        &mut self,
        target: DeclId,
        d: &Declarator,
        arguments: Option<&[TemplateArg]>,
        original_len: usize,
    ) -> Vec<DeclId> {
        let kind = self.kind_of(target);
        let target = self.ast.first(target);
        let existing = |x: DeclId| x.index() as usize <= original_len;
        if !existing(target) || self.ast.decls.get(target).has(DeclFlags::INVALID) {
            return Vec::new();
        }
        let clause = !d.chunks.is_empty();
        let Some(arguments) = arguments else {
            if !clause
                || kind != DeclKind::FunctionTemplate
                    && self.designator_signature_matches(target, d)
            {
                return vec![target];
            }
            return Vec::new();
        };
        let mut result = Vec::new();
        if kind == DeclKind::FunctionTemplate {
            let explicit = Some(self.ast.types.arg_list(arguments));
            if clause {
                let specs = self.ast.templates.specs_of(target).to_vec();
                for spec in specs {
                    if !existing(spec) || !self.designator_signature_matches(spec, d) {
                        continue;
                    }
                    if let Some(ty) = self.declared_fn_type(spec)
                        && let Ok(found) = self.deduce_decl(target, explicit, ty, d.loc)
                        && self.ast.first(found) == self.ast.first(spec)
                    {
                        result.push(self.ast.first(spec));
                    }
                }
            } else if let Ok(spec) = self.deduce_explicit_only(target, explicit, d.loc) {
                let first = self.ast.first(spec);
                if existing(first) {
                    result.push(first);
                }
            }
        } else if !clause
            && matches!(kind, DeclKind::ClassTemplate | DeclKind::VarTemplate)
            && let Ok(Some(args)) =
                self.check_dependent_template_args_converted(target, arguments, d.loc)
        {
            let args: Vec<_> = args.into_iter().map(|a| self.ast.types.canonical_arg(a)).collect();
            for &spec in self.ast.templates.specs_of(target) {
                if existing(spec)
                    && let Some((_, info)) = self.ast.spec_info(spec)
                {
                    let types = &self.ast.types;
                    let flat =
                        types.args(types.canonical_args(info.args)).iter().flat_map(
                            |arg| match arg.view() {
                                ArgView::Pack(pack) => types.args(pack),
                                _ => std::slice::from_ref(arg),
                            },
                        );
                    if flat.copied().eq(args.iter().copied()) {
                        result.push(self.ast.first(spec));
                    }
                }
            }
        }
        result
    }

    fn designator_signature_matches(&self, f: DeclId, d: &Declarator) -> bool {
        let [Chunk::Function { params, variadic, quals, ref_qual, .. }] = d.chunks.as_slice()
        else {
            return false;
        };
        let f = self.ast.latest(self.pattern_of(f).unwrap_or(f));
        let types = &self.ast.types;
        let Some(proto) = self.ast.decls.get(f).ty().and_then(|t| types.proto(t)) else {
            return false;
        };
        let fp = types.params(proto);
        proto.variadic() == *variadic
            && proto.info().this_quals() == *quals
            && proto.info().ref_qual() == *ref_qual
            && self.has_explicit_object(f)
                == params.first().is_some_and(|p| p.explicit_object.is_some())
            && fp.len() == params.len()
            && fp.iter().zip(params).all(|(&a, p)| {
                types.canonical(a).without_quals() == types.canonical(p.ty).without_quals()
            })
    }

    fn designator_owner(&self, d: DeclId) -> Option<DeclId> {
        self.ast.decls.get(d).ctx().map(|c| self.ast.primary_context(self.ast.redecl_context(c)))
    }

    fn ambiguous_designator(&self, candidates: &[DeclId], clause: bool) -> bool {
        if clause {
            return true;
        }
        let function = |d| {
            let decl = self.ast.decls.get(d);
            decl.kind().is_function() || decl.kind() == DeclKind::FunctionTemplate
        };
        if !candidates.iter().copied().all(function) {
            return true;
        }
        for (i, &a) in candidates.iter().enumerate() {
            for &b in &candidates[i + 1..] {
                let (Some(outer), Some(inner)) =
                    (self.designator_owner(a), self.designator_owner(b))
                else {
                    continue;
                };
                if outer != inner && self.same_designator_signature(a, b) {
                    return true;
                }
            }
        }
        false
    }

    fn same_designator_signature(&self, a: DeclId, b: DeclId) -> bool {
        if self.kind_of(a) != self.kind_of(b) {
            return false;
        }
        let types = &self.ast.types;
        let proto = |d| {
            let d = self.ast.latest(self.pattern_of(d).unwrap_or(d));
            self.ast.decls.get(d).ty().and_then(|t: QualType| types.proto(t))
        };
        let (Some(a), Some(b)) = (proto(a), proto(b)) else { return false };
        let pa = types.params(a);
        let pb = types.params(b);
        a.variadic() == b.variadic()
            && a.info().this_quals() == b.info().this_quals()
            && a.info().ref_qual() == b.info().ref_qual()
            && pa.len() == pb.len()
            && pa.iter().zip(pb).all(|(&x, &y)| types.same_type(x, y))
    }
}
