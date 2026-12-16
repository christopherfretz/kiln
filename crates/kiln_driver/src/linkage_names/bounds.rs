//! Conservative evidence for incomplete symbol rows. Use the same walk as
//! exact attribution, including implicit-tag trials and compound substitutions.

use std::sync::Arc;

use kiln_ast::decl::PayloadClass;

use super::{
    Ast, DeclId, DeclIdentityMove, DependencyBound, FxHashMap, FxHashSet, PendingSymbol,
    SourceManager, Undetermined, decl_identity_key, mangle::NameTrace,
};

#[derive(Default)]
pub(super) struct Evidence {
    names: Option<Arc<[Box<str>]>>,
    visits: Option<Vec<DeclId>>,
}

pub(super) type EvidenceMap = FxHashMap<(DeclId, Option<usize>), Evidence>;

impl Evidence {
    pub(super) fn group(rows: &[PendingSymbol]) -> Self {
        let names = rows.iter().map(|row| row.symbol.name.clone()).collect();
        let mut visits = Vec::new();
        let complete = rows
            .iter()
            .all(|row| row.trace.as_ref().is_some_and(|trace| append(&mut visits, trace)));
        Self { names: Some(names), visits: complete.then_some(visits) }
    }

    pub(super) fn symbol(trace: &NameTrace) -> Self {
        let mut visits = Vec::new();
        Self { names: None, visits: append(&mut visits, trace).then_some(visits) }
    }
}

fn append(visits: &mut Vec<DeclId>, trace: &NameTrace) -> bool {
    visits.extend(trace.declarations.iter().map(|&(d, _)| d));
    !trace.unresolved
}

impl Undetermined {
    pub(super) fn bound(
        &mut self,
        ast: &Ast,
        sm: &SourceManager,
        owner: DeclId,
        evidence: Evidence,
        project: &impl Fn(DeclId) -> Option<Box<[u8]>>,
        normalized: bool,
    ) {
        self.original_names = self.original_names.take().or(evidence.names);
        if !normalized {
            self.projected_names.clone_from(&self.original_names);
        }
        let Some(mut work) = evidence.visits else { return };
        // Include the owner even for a fixed assembler name. Conservatism
        // is intentional here: this path does not prove exact dependence.
        work.push(owner);
        let mut seen = FxHashSet::default();
        while let Some(raw) = work.pop() {
            let d = ast.first(raw);
            if d == ast.tu || !seen.insert(d) {
                continue;
            }
            let Some(owners) = DeclIdentityMove::owners_of(ast, d) else { return };
            work.extend(owners);
        }
        let encode = |key: &dyn Fn(DeclId) -> Option<Box<[u8]>>| {
            let Some(mut keys) = seen
                .iter()
                .filter(|&&d| !inherits_class_placement_without_key(ast, d, &seen))
                .map(|&d| key(d).map(Arc::<[u8]>::from))
                .collect::<Option<Vec<_>>>()
            else {
                return DependencyBound::Uncertified;
            };
            keys.sort_unstable();
            keys.dedup();
            DependencyBound::Certified(keys.into())
        };
        self.original_keys = encode(&|d| decl_identity_key(ast, sm, d, None));
        self.projected_keys = if normalized { encode(project) } else { self.original_keys.clone() };
    }
}

/// True when `d` is an unnamed non-closure, non-typedef record inside a named
/// (or typedef-named) class already present in `seen`, or a declaration/closure
/// nested inside one. Such declarations have no standalone `decl_identity_key`,
/// cannot be selected independently in a `DeclIdentityMove`, and inherit their
/// placement wholly from that enclosing class (which remains in `seen` and must
/// still encode).
fn inherits_class_placement_without_key(ast: &Ast, d: DeclId, seen: &FxHashSet<DeclId>) -> bool {
    let mut cur = ast.first(d);
    let mut saw_unnamed_record = false;
    let mut visited = FxHashSet::default();
    while visited.insert(cur) {
        let node = ast.decls.get(cur);
        if node.kind().payload() == PayloadClass::Record {
            if !node.name().is_empty() || ast.decls.typedef_for_anon(cur).is_some() {
                return saw_unnamed_record && seen.contains(&cur);
            }
            if ast.closure_lambda(cur).is_none() {
                saw_unnamed_record = true;
            } else if saw_unnamed_record {
                return false;
            }
        } else if saw_unnamed_record {
            return false;
        }
        let Some(parent) = ast.closure_owner(cur).or_else(|| ast.semantic_parent(cur)) else {
            return false;
        };
        cur = ast.first(parent);
        if cur == ast.tu {
            return false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{
        Ast, DeclIdentityMove, DependencyBound, Evidence, FxHashSet, NameTrace, SourceManager,
        Undetermined, inherits_class_placement_without_key,
    };
    use crate::AttributionUnknown;
    use kiln_abi::mangle::NamePosition;
    use kiln_ast::decl::{DeclFlags, DeclKind, DeclMisc, NewDecl, Payload};
    use kiln_ast::names::DeclName;
    use kiln_ast::types::TypeContext;
    use kiln_source::Loc;
    use kiln_source::symbol::Interner;
    use std::sync::Arc;

    #[test]
    fn missing_placement_parent_invalidates_both_bounds() {
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        let sm = SourceManager::new();
        // Model a truncated owner chain. A well-formed parse supplies a
        // parent for every non-TU declaration, so construct the gap here.
        let node = NewDecl {
            kind: DeclKind::Empty,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::EMPTY,
            ctx: None,
            loc: Loc::INVALID,
            ty: None,
        };
        let detached = ast.decls.push(node, Payload::None(0));
        let child = ast.decls.push(NewDecl { ctx: Some(detached), ..node }, Payload::None(0));
        assert!(DeclIdentityMove::owners_of(&ast, child).unwrap().contains(&detached));
        assert!(DeclIdentityMove::owners_of(&ast, detached).is_none());
        let mut trace = NameTrace::default();
        trace.declarations.push((child, NamePosition::Name));
        let mut row = Undetermined {
            entity: 0,
            symbol: Some(0),
            cause: AttributionUnknown::MissingWrittenRefs,
            original_keys: DependencyBound::Uncertified,
            projected_keys: DependencyBound::Uncertified,
            original_names: None,
            projected_names: None,
        };
        // An independently available projection must not mask incomplete
        // owner discovery. The ordinary encoder also rejects detached nodes.
        row.bound(
            &ast,
            &sm,
            child,
            Evidence::symbol(&trace),
            &|id| Some(id.index().to_le_bytes().into()),
            true,
        );
        assert_eq!(row.original_keys, DependencyBound::Uncertified);
        assert_eq!(row.projected_keys, DependencyBound::Uncertified);
    }

    #[test]
    fn unnamed_record_helper_requires_direct_enclosing_class_in_seen() {
        use kiln_ast::decl::{FnSpec, TagKind};
        use kiln_ast::lambda::LambdaData;
        use kiln_ast::{DeclHead, QualType};

        let interner = Arc::new(Interner::new());
        let w_sym = interner.intern("W");
        let f_sym = interner.intern("f");
        let mut ast = Ast::new(interner, TypeContext::default());
        let tu = ast.tu;
        let w = ast.builder().record(
            DeclHead::new(tu, DeclName::ident(w_sym), Loc::INVALID),
            TagKind::Struct,
            None,
        );
        let direct_anon = ast.builder().record(
            DeclHead::new(w, DeclName::EMPTY, Loc::INVALID),
            TagKind::Union,
            None,
        );
        let method = ast.builder().function(
            DeclHead::new(w, DeclName::ident(f_sym), Loc::INVALID),
            DeclKind::CXXMethod,
            QualType::ERROR,
            FnSpec::new(),
            None,
        );
        let local_anon = ast.builder().record(
            DeclHead::new(method, DeclName::EMPTY, Loc::INVALID),
            TagKind::Struct,
            None,
        );
        let closure =
            ast.builder().closure_record(DeclHead::new(w, DeclName::EMPTY, Loc::INVALID), false);
        let lambda = ast.exprs.lambdas.push(LambdaData::new(closure, Loc::INVALID));
        ast.decls.set_closure(closure, lambda);
        let under_closure = ast.builder().record(
            DeclHead::new(closure, DeclName::EMPTY, Loc::INVALID),
            TagKind::Struct,
            None,
        );

        // Direct anonymous member skips only when its enclosing class is in `seen`.
        let mut seen = FxHashSet::default();
        assert!(!inherits_class_placement_without_key(&ast, direct_anon, &seen));
        seen.insert(w);
        assert!(inherits_class_placement_without_key(&ast, direct_anon, &seen));

        // An unnamed record inside a member function or closure must NOT cross
        // out of that boundary to inherit `W`'s placement.
        seen.insert(method);
        seen.insert(closure);
        assert!(!inherits_class_placement_without_key(&ast, local_anon, &seen));
        assert!(!inherits_class_placement_without_key(&ast, under_closure, &seen));
    }
}
