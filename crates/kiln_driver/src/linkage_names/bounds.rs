//! Conservative evidence for incomplete symbol rows. Use the same walk as
//! exact attribution, including implicit-tag trials and compound substitutions.

use std::sync::Arc;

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
            let Some(mut keys) =
                seen.iter().map(|&d| key(d).map(Arc::<[u8]>::from)).collect::<Option<Vec<_>>>()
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
