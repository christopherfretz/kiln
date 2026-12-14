//! Synthetic namespace using-declarations for exact positional lookup.

use std::collections::HashMap;

use kiln_source::{Loc, SourceManager};

use super::{BoundarySide, ExactSite, LookupLimit, NamespaceLookupAt, PositionedLookup};
use crate::decl::DeclKind;
use crate::exact_map::is_before_in_tu;
use crate::ids::DeclId;
use crate::lookup::{LookupKind, NsLookupResult};
use crate::names::{DeclName, DeclNameKind};
use crate::ns_lookup::{NsRef, NsViewError, SyntheticUsing};
use kiln_source::symbol::Symbol;

#[derive(Default)]
pub(super) struct SyntheticOverlay {
    items: Vec<Installed>,
    by_name: HashMap<(NsRef, DeclName), Vec<u32>>,
    first_named: HashMap<DeclName, u32>,
}

impl SyntheticOverlay {
    pub(super) fn push(&mut self, item: Installed) {
        let index = self.len();
        self.by_name.entry((item.scope, item.name)).or_default().push(index);
        self.first_named.entry(item.name).or_insert(index);
        self.items.push(item);
    }

    pub(super) fn items(&self) -> impl Iterator<Item = (u32, &Installed)> {
        (0..self.len()).zip(&self.items)
    }

    pub(super) fn len(&self) -> u32 {
        self.items.len() as u32
    }

    pub(super) fn get(&self, index: u32) -> Option<&Installed> {
        self.items.get(index as usize)
    }

    pub(super) fn positions(&self) -> impl Iterator<Item = Loc> + '_ {
        self.items.iter().map(|item| item.at)
    }

    pub(super) fn first_named(&self, name: DeclName) -> Option<u32> {
        self.first_named.get(&name).copied()
    }

    pub(super) fn named(&self, scope: NsRef, name: DeclName) -> impl Iterator<Item = u32> + '_ {
        self.by_name.get(&(scope, name)).into_iter().flatten().copied()
    }
}

pub(super) struct Installed {
    pub(super) at: Loc,
    pub(super) starts_segment: bool,
    pub(super) scope: NsRef,
    pub(super) name: DeclName,
    pub(super) qualifier: Box<[Symbol]>,
    pub(super) brought: Box<[DeclId]>,
}

impl Installed {
    pub(super) fn build(
        lookup: &NamespaceLookupAt<'_, '_>,
        spec: &SyntheticUsing<'_>,
    ) -> Option<Self> {
        let ast = lookup.view.ast;
        let sm = lookup.source_manager();
        if spec.qualifier.is_empty()
            || spec.name.is_empty()
            || !matches!(
                spec.name.kind(),
                DeclNameKind::Identifier | DeclNameKind::Operator | DeclNameKind::LiteralOperator
            )
        {
            return None;
        }
        let scope = lookup.namespace(spec.scope).ok()?;
        let at = sm.unique_file_loc(spec.file, spec.offset)?;
        let side = lookup.synthetic_insertion_side(at, scope).ok()?;
        let target = lookup.synthetic_qualifier_at(at, side, spec.qualifier).ok()??;
        let result = lookup.synthetic_name_at(at, side, target, spec.name).ok()?;
        let NsLookupResult::Found(entries) = result.found else { return None };
        if !result.new_namespaces.is_empty()
            || entries.is_empty()
            || entries.iter().any(|entry| {
                !matches!(
                    ast.decls.get(entry.decl).kind(),
                    DeclKind::Function | DeclKind::FunctionTemplate
                )
            })
        {
            return None;
        }
        Some(Self {
            at,
            starts_segment: side == Some(BoundarySide::StartsSegment),
            scope,
            name: spec.name,
            qualifier: spec.qualifier.into(),
            brought: entries.into_iter().map(|entry| entry.decl).collect(),
        })
    }

    pub(super) fn visible(&self, limit: LookupLimit, sm: &SourceManager) -> Option<bool> {
        match limit {
            LookupLimit::Site(site) => Some(inserted_before_site(
                sm,
                self.at,
                self.starts_segment,
                sm.expansion_loc(site.at),
                site.before_boundary,
            )),
            LookupLimit::EndOfTu => Some(true),
            LookupLimit::Decl(_) | LookupLimit::BeforeDeclIndex(_) => None,
        }
    }
}

impl NamespaceLookupAt<'_, '_> {
    /// The side of a namespace member insertion at the exact source location.
    ///
    /// # Errors
    /// The proposed scope does not hold the insertion on either side.
    pub fn synthetic_insertion_side(
        &self,
        at: Loc,
        scope: NsRef,
    ) -> Result<Option<BoundarySide>, NsViewError> {
        insertion_side(self, at, self.namespace(scope)?)
            .map_err(|()| NsViewError::Unanswerable(self.view.ast.tu))
    }

    /// Resolves a rooted, namespace-only qualifier at a synthetic insertion.
    ///
    /// # Errors
    /// A component is ambiguous, is not a namespace, or requires uncertain lookup.
    pub fn synthetic_qualifier_at(
        &self,
        at: Loc,
        side: Option<BoundarySide>,
        qualifier: &[Symbol],
    ) -> Result<Option<NsRef>, NsViewError> {
        self.view.take_fail();
        let ast = self.view.ast;
        let mut target = NsRef::Real(ast.tu);
        for &part in qualifier {
            let found = self.view.finish(self.qualified(
                target,
                DeclName::ident(part),
                LookupKind::Nested,
                insertion_limit(at, side),
            ))?;
            if found.found == NsLookupResult::NotFound && found.new.is_empty() {
                return Ok(None);
            }
            if let Some(alias) = found.found.entries().iter().find_map(|entry| {
                (ast.decls.get(entry.found).kind() == DeclKind::NamespaceAlias)
                    .then_some(entry.found)
            }) {
                return Err(NsViewError::NotANamespace(alias));
            }
            target = self.qualifier_scope(found)?.ok_or(NsViewError::NotANamespace(ast.tu))?;
        }
        Ok(Some(target))
    }

    /// Looks up the using-declarator's name before the current statement.
    ///
    /// # Errors
    /// The qualified lookup lacks exact evidence.
    pub fn synthetic_name_at(
        &self,
        at: Loc,
        side: Option<BoundarySide>,
        target: NsRef,
        name: DeclName,
    ) -> Result<PositionedLookup, NsViewError> {
        self.view.take_fail();
        let target = self.namespace(target)?;
        let was_reading = self.reading_forwarder.replace(true);
        let answer = self.qualified(target, name, LookupKind::All, insertion_limit(at, side));
        self.reading_forwarder.set(was_reading);
        self.view.finish(answer).map(|found| found.positioned(Some(target)))
    }
}

fn insertion_limit(at: Loc, side: Option<BoundarySide>) -> LookupLimit {
    LookupLimit::Site(ExactSite {
        before_boundary: side == Some(BoundarySide::EndsSegment),
        ..ExactSite::kept_at(at)
    })
}

fn insertion_side(
    lookup: &NamespaceLookupAt<'_, '_>,
    at: Loc,
    scope: NsRef,
) -> Result<Option<BoundarySide>, ()> {
    let ast = lookup.view.ast;
    let sm = lookup.source_manager();
    // The closing brace belongs to the opening on its left when text is
    // inserted immediately before it. For a shorthand nested definition,
    // the innermost namespace is the last one recorded at that brace.
    let opening = ast
        .namespace_defs()
        .filter(|def| {
            let lo = sm.expansion_loc(def.lbrace);
            def.rbrace.is_some_and(|hi| {
                let hi = sm.expansion_loc(hi);
                is_before_in_tu(sm, lo, at) && (at == hi || is_before_in_tu(sm, at, hi))
            })
        })
        .last()
        .map_or(ast.tu, |def| def.decl);
    if let Some(split) = &lookup.split {
        return split.insertion_side(lookup, opening, at, scope).map_err(|_| ());
    }
    let physical = lookup.view.norm(NsRef::Real(ast.primary_context(opening)));
    (scope == physical
        || matches!(scope, NsRef::New(_))
            && lookup.view.new_ns_position(scope) == Some(at)
            && lookup.view.real_above(scope) == ast.primary_context(opening))
    .then_some(None)
    .ok_or(())
}

pub(super) fn inserted_before_site(
    sm: &SourceManager,
    at: Loc,
    starts_segment: bool,
    site_at: Loc,
    before_boundary: bool,
) -> bool {
    if at == site_at {
        !before_boundary || !starts_segment
    } else {
        is_before_in_tu(sm, at, site_at)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_source::symbol::Interner;

    use super::*;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl::FnSpec;
    use crate::ns_lookup::{NsCounterfactual, NsViewError};
    use crate::types::{ExcSpec, FuncInfo, TargetTypes, TypeContext};
    use crate::{Ast, QualType};

    #[test]
    fn declaration_order_limits_refuse_only_matching_function_searches() {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", "namespace N { void f(); }".into()).unwrap();
        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        let tu = ast.tu;
        let ns_name = interner.intern("N");
        let name = DeclName::ident(interner.intern("f"));
        let fn_ty = ast.types.function(QualType::VOID, &[], FuncInfo::new(), ExcSpec::None);
        let mut build = AstBuilder::new(&mut ast);
        let ns = build.namespace(
            DeclHead::new(tu, DeclName::ident(ns_name), sm.loc(file, 10)),
            false,
            None,
        );
        let f = build.function(
            DeclHead::new(ns, name, sm.loc(file, 19)),
            DeclKind::Function,
            fn_ty,
            FnSpec::new(),
            None,
        );
        let input = SyntheticUsing {
            file,
            offset: sm.file_len(file).unwrap(),
            scope: NsRef::Real(tu),
            qualifier: &[ns_name],
            name,
        };
        let lookup = NamespaceLookupAt::new(&ast, &sm, &NsCounterfactual::NONE)
            .unwrap()
            .with_synthetic_usings(&[input])
            .unwrap();
        for limit in [LookupLimit::Decl(f), LookupLimit::BeforeDeclIndex(f.index())] {
            for kind in [LookupKind::Ordinary, LookupKind::All] {
                assert!(matches!(
                    lookup.view.finish(lookup.qualified(NsRef::Real(tu), name, kind, limit)),
                    Err(NsViewError::Forwarder(0)),
                ));
            }
            let tag = lookup
                .view
                .finish(lookup.qualified(NsRef::Real(tu), name, LookupKind::Tag, limit))
                .unwrap();
            assert!(tag.is_empty());
        }
    }
}
