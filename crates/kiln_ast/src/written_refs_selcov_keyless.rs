//! The dependent names a key without an account closes (spec/ast.md §18.19,
//! WP-5815).
//!
//! A committed key whose declaration has no region of its kind has no
//! account (`unaccounted() == None`): the names it left without a row are
//! not counted, and no declaration's `open_keys` names it. What such a key
//! checked is read from the AST instead, so the answer is the same for a key
//! of a precompiled header or a module: the source extents of the
//! constraints its declaration has. Every dependent entry inside them is
//! closed. For a constraint without a usable extent, and for a key without a
//! constraint, every part of the written declaration is closed; a lambda's
//! parts are those of the declaration it is written in as well.

use std::cmp::Ordering;

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use super::requires::RequiresSpans;
use super::{PatternPart, REF_DEPENDENT, SubstKeyId, SubstKind, WrittenRefId, WrittenRefs};
use crate::Ast;
use crate::expr::{BinaryOp, ExprKind};
use crate::ids::{DeclId, ExprId, QualType};

/// The dependent names closed by the unit's keys without an account.
#[derive(Clone, Debug, Default)]
pub(super) struct KeylessNames {
    /// Per entry the first key that closes it; empty when none does.
    entries: Vec<Option<SubstKeyId>>,
    /// A key of which neither the constraints nor the parts of the written
    /// declaration are known: it closes every entry.
    unit: Option<SubstKeyId>,
}

impl KeylessNames {
    /// The key without an account that closes entry `id`.
    pub(super) fn key_at(&self, id: WrittenRefId) -> Option<SubstKeyId> {
        self.unit.or_else(|| self.entries.get(id.index()).copied().flatten())
    }

    /// The first key without an account that closes an entry of `part`.
    pub(super) fn key_in(&self, part: &PatternPart) -> Option<SubstKeyId> {
        self.unit.or_else(|| {
            let hi = (part.span.hi as usize).min(self.entries.len());
            let lo = (part.span.lo as usize).min(hi);
            self.entries[lo..hi].iter().copied().flatten().next()
        })
    }

    pub(super) fn heap_bytes(&self) -> usize {
        self.entries.capacity() * size_of::<Option<SubstKeyId>>()
    }

    fn close(&mut self, refs: &WrittenRefs, id: WrittenRefId, key: SubstKeyId) {
        if refs.get(id).flags & REF_DEPENDENT != 0 {
            if self.entries.is_empty() {
                self.entries.resize(refs.len(), None);
            }
            self.entries[id.index()].get_or_insert(key);
        }
    }
}

/// The names the unit's keys without an account close. `parts`: the parts of
/// each written declaration.
pub(super) fn build(
    refs: &WrittenRefs,
    ast: &Ast,
    sm: &SourceManager,
    parts: &FxHashMap<DeclId, Vec<PatternPart>>,
) -> KeylessNames {
    let mut names = KeylessNames::default();
    let mut places: Option<Places> = None;
    let mut seen: FxHashSet<(SubstKind, DeclId)> = FxHashSet::default();
    for (key, k) in refs.subst_keys() {
        if k.unaccounted().is_some() {
            continue;
        }
        // A row shows that the key checks the name, wherever it is written.
        for row in refs.subst_rows(key) {
            names.close(refs, row.entry, key);
        }
        if !seen.insert((k.kind, k.template)) {
            continue;
        }
        let decls = checked_declarations(ast, k.template);
        let constraints = match k.kind {
            SubstKind::Satisfaction => constraints_of(ast, &decls),
            _ => Vec::new(),
        };
        if constraints.is_empty() && !close_parts(ast, refs, parts, &decls, k.kind, key, &mut names)
        {
            names.unit.get_or_insert(key);
        }
        for (constraint, param, holders) in constraints {
            if let Some(extents) = constraint_extents(ast, sm, constraint, param) {
                let places = places.get_or_insert_with(|| Places::new(refs, sm));
                for (lo, hi) in extents {
                    places.inside(refs, sm, &lo, &hi, |id| names.close(refs, id, key));
                }
            } else if !close_parts(ast, refs, parts, &holders, k.kind, key, &mut names) {
                names.unit.get_or_insert(key);
            }
        }
    }
    names
}

/// Closes the parts the declarations `decls` write for a key of `kind`.
/// `false` when none of them has such parts.
fn close_parts(
    ast: &Ast,
    refs: &WrittenRefs,
    parts: &FxHashMap<DeclId, Vec<PatternPart>>,
    decls: &[DeclId],
    kind: SubstKind,
    key: SubstKeyId,
    names: &mut KeylessNames,
) -> bool {
    let mut close = |list: &[PatternPart]| {
        for p in list {
            for i in p.span.lo..p.span.hi {
                names.close(refs, WrittenRefId::from_index(i as usize), key);
            }
        }
    };
    let own =
        |d: &DeclId| parts.get(d).filter(|list| list.iter().any(|p| p.span.part.belongs_to(kind)));
    let mut found = false;
    for list in decls.iter().filter_map(own) {
        close(list);
        found = true;
    }
    if found {
        return true;
    }
    // A lambda's clause and body have no part of their own: they are in a
    // part of the declaration around the lambda, whose own parts can be
    // those of a lambda again.
    for &d in decls {
        let mut at = Some(d);
        while let Some(e) = at {
            let ctx = ast.decls.lexical_ctx(e).or_else(|| ast.decls.get(e).ctx());
            if let Some(list) = parts.get(&e) {
                close(list);
                let in_lambda = ctx.is_some_and(|c| ast.closure_lambda(c).is_some());
                if e != d && !in_lambda {
                    found = true;
                    break;
                }
            }
            at = ctx;
        }
    }
    found
}

/// The declarations whose constraints a check of `template` reads:
/// its redeclarations, the declarations it was instantiated or built from (a
/// member specialization's pattern, a deduction guide's constructor, an
/// implicit `==`'s pattern), and each one's template or templated function.
fn checked_declarations(ast: &Ast, template: DeclId) -> Vec<DeclId> {
    let mut out: Vec<DeclId> = vec![template];
    let mut seen: FxHashSet<DeclId> = out.iter().copied().collect();
    let mut next = 0;
    while let Some(&d) = out.get(next) {
        next += 1;
        let related = ast
            .redecls_of(d)
            .chain(ast.instantiated_from(d))
            .chain(ast.described_template(d))
            .chain(ast.template_info(d).and_then(|i| i.pattern));
        out.extend(related.filter(|&r| seen.insert(r)));
    }
    out
}

/// The constraints `decls` declare, each with the parameter that writes it
/// as a type-constraint and the declarations that have it.
fn constraints_of(ast: &Ast, decls: &[DeclId]) -> Vec<(ExprId, Option<DeclId>, Vec<DeclId>)> {
    let mut out: Vec<(ExprId, Option<DeclId>, Vec<DeclId>)> = Vec::new();
    for &d in decls {
        let params = constrained_params(ast, d);
        for constraint in super::declared_constraints(ast, d) {
            match out.iter_mut().find(|c| c.0 == constraint) {
                Some(c) => c.2.push(d),
                None => out.push((constraint, params.get(&constraint).copied(), vec![d])),
            }
        }
    }
    out
}

/// The source extents of the operands of `constraint`; `None` when one
/// cannot be placed.
fn constraint_extents(
    ast: &Ast,
    sm: &SourceManager,
    constraint: ExprId,
    param: Option<DeclId>,
) -> Option<Vec<(Place, Place)>> {
    let mut atoms = Vec::new();
    constraint_atoms(ast, constraint, &mut atoms);
    atoms.into_iter().map(|atom| atom_extent(ast, sm, atom, param)).collect()
}

/// The template parameters of `decl` that write a type-constraint, by the
/// constraint.
fn constrained_params(ast: &Ast, decl: DeclId) -> FxHashMap<ExprId, DeclId> {
    let Some(head) = super::head_of(ast, decl) else { return FxHashMap::default() };
    ast.lists
        .iter::<DeclId>(ast.templates.param_list(head).params)
        .filter_map(|p| Some((ast.template_parm(p)?.constraint?, p)))
        .collect()
}

/// The operands of the logical operators at the top of constraint `e`. The
/// conjunction a deduction guide joins from two clauses is not written as
/// one, so its own extent would span the text between them.
fn constraint_atoms(ast: &Ast, e: ExprId, out: &mut Vec<ExprId>) {
    let mut open = vec![e];
    while let Some(e) = open.pop() {
        let n = ast.exprs.get(e);
        match n.kind() {
            ExprKind::ParenExpr => open.push(ast.exprs.operand(e)),
            ExprKind::ImplicitCastExpr if n.ty() == QualType::BOOL => {
                open.push(ast.exprs.operand(e));
            }
            ExprKind::BinaryOperator
                if matches!(ast.exprs.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr) =>
            {
                let [l, r] = ast.exprs.operands(e);
                open.extend([r, l]);
            }
            _ => out.push(e),
        }
    }
}

/// The first and last token of `atom`; `None` when they are not in the
/// text of one translation unit in this order. The concept-id of a
/// type-constraint does not always carry the location of its written
/// arguments: it reaches to the declared parameter then.
fn atom_extent(
    ast: &Ast,
    sm: &SourceManager,
    atom: ExprId,
    param: Option<DeclId>,
) -> Option<(Place, Place)> {
    let (mut lo, mut hi) = (Place::of(sm, ast.begin_loc(atom))?, Place::of(sm, ast.end_loc(atom))?);
    if let Some(param) = param {
        for at in [ast.exprs.get(atom).loc(), ast.decls.get(param).loc()] {
            let Some(at) = Place::of(sm, at) else { continue };
            if at.order(&lo) == Ordering::Less {
                lo = at;
            } else if at.order(&hi) == Ordering::Greater {
                hi = at;
            }
        }
    }
    let root = |p: &Place| sm.offset_of(p.path[0]).map(|(file, _)| file);
    (lo.order(&hi) != Ordering::Greater && root(&lo) == root(&hi)).then_some((lo, hi))
}

/// A token's place in the text of its translation unit: the locations of
/// the `#include`s it is under, outermost first, then its own expansion
/// location. Two places compare in the order of the text: locations of one
/// inclusion are ordered, and two inclusions are entered at different places.
struct Place {
    path: Vec<Loc>,
    token: Loc,
}

impl Place {
    fn of(sm: &SourceManager, token: Loc) -> Option<Self> {
        let mut at = sm.expansion_loc(token);
        sm.offset_of(at)?;
        let mut path = vec![at];
        loop {
            at = sm.include_loc(at);
            if !at.is_valid() {
                break;
            }
            path.push(at);
        }
        path.reverse();
        Some(Self { path, token })
    }

    fn order(&self, other: &Self) -> Ordering {
        self.path.cmp(&other.path)
    }
}

/// The dependent entries by the place their first token expands at.
struct Places {
    /// Sorted: the entries of one inclusion are next to each other.
    entries: Vec<(Loc, WrittenRefId)>,
    /// Per inclusion its `#include` path and its entries.
    inclusions: Vec<(Vec<Loc>, std::ops::Range<usize>)>,
}

impl Places {
    fn new(refs: &WrittenRefs, sm: &SourceManager) -> Self {
        let mut entries: Vec<(Loc, WrittenRefId)> = refs
            .iter()
            .filter(|(_, e)| e.flags & REF_DEPENDENT != 0)
            .map(|(id, e)| (sm.expansion_loc(e.range.lo), id))
            .filter(|&(at, _)| sm.offset_of(at).is_some())
            .collect();
        entries.sort_unstable();
        let mut inclusions = Vec::new();
        let mut lo = 0;
        while let Some(&(at, _)) = entries.get(lo) {
            let start = sm.loc_in_range_of(at, 0);
            let len =
                entries[lo..].partition_point(|&(other, _)| sm.loc_in_range_of(other, 0) == start);
            let mut path = Place::of(sm, at).map(|p| p.path).unwrap_or_default();
            path.pop();
            inclusions.push((path, lo..lo + len.max(1)));
            lo += len.max(1);
        }
        Self { entries, inclusions }
    }

    /// Calls `f` for each dependent entry written from `lo` to `hi`.
    fn inside(
        &self,
        refs: &WrittenRefs,
        sm: &SourceManager,
        lo: &Place,
        hi: &Place,
        mut f: impl FnMut(WrittenRefId),
    ) {
        // Tokens of one macro invocation expand at one place: there the
        // span decides, when both ends are in one file.
        let span = RequiresSpans::of(sm, lo.token, hi.token);
        let ends = [lo.path.last(), hi.path.last()];
        for (path, entries) in &self.inclusions {
            let place = |at: Loc| path.iter().copied().chain([at]);
            let entries = &self.entries[entries.clone()];
            let first =
                entries.partition_point(|&(at, _)| place(at).cmp(lo.path.iter().copied()).is_lt());
            let end =
                entries.partition_point(|&(at, _)| place(at).cmp(hi.path.iter().copied()).is_le());
            for &(at, id) in entries.get(first..end).unwrap_or_default() {
                let at_end = ends.contains(&Some(&at));
                if !at_end || span.is_empty() || span.contains(sm, refs.get(id).range.lo) {
                    f(id);
                }
            }
        }
    }
}
