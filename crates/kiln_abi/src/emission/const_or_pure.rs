//! Which declarations of a function make a call of it `const` or `pure`
//! (spec/codegen.md, `__builtin_constant_p`).
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{DefinitionBits, FriendKind};
use kiln_ast::expr::note_search_steps;
use kiln_ast::stmt::StmtKind;
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, AttrId, DeclId, StmtId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// The declarations of functions that have the attribute `const` or `pure`,
/// themselves or from the declaration clang merges them with: the nearest one
/// before that lookup finds there, and the first of the function when it
/// finds none. Kept for a unit: a function's declarations are walked once,
/// and the unit's statements once, only if a function has the attribute.
#[derive(Debug, Default)]
pub struct ConstOrPure {
    /// By the first declaration.
    functions: FxHashMap<DeclId, FxHashSet<DeclId>>,
    block_ends: Option<FxHashMap<DeclId, Place>>,
}

/// Where a token stands in the text after the preprocessor: its place, after
/// those of the `#include`s and of the macro uses around it, the outermost
/// first.
type Place = Vec<Loc>;

fn place(sm: Option<&SourceManager>, loc: Loc) -> Place {
    let around = |&loc: &Loc| {
        let sm = sm?;
        let up =
            if loc.is_macro() { sm.expansion_info(loc)?.expansion.lo } else { sm.include_loc(loc) };
        up.is_valid().then_some(up)
    };
    let mut out: Place = std::iter::successors(Some(loc), around).collect();
    out.reverse();
    out
}

impl ConstOrPure {
    /// Whether declaration `f` of a function has one of the attributes.
    pub(super) fn contains(&mut self, ast: &Ast, sm: Option<&SourceManager>, f: DeclId) -> bool {
        let Self { functions, block_ends } = self;
        functions
            .entry(ast.first(f))
            .or_insert_with(|| {
                let mut decls: Vec<DeclId> = ast.redecls_of(f).collect();
                note_search_steps(decls.len() as u64);
                if !decls.iter().any(|&d| has_attribute(ast, d)) {
                    return FxHashSet::default();
                }
                decls.reverse();
                let ends = block_ends.get_or_insert_with(|| block_ends_of(ast, sm));
                attributed(ast, sm, &decls, ends)
            })
            .contains(&f)
    }
}

fn has_attribute(ast: &Ast, d: DeclId) -> bool {
    ast.lists
        .iter::<AttrId>(ast.attrs.of_decl(d))
        .any(|a| matches!(ast.attrs.get(a).kind, AttrKind::CONST | AttrKind::PURE))
}

/// Those of `decls`, a function's declarations in order, that have the
/// attribute.
fn attributed(
    ast: &Ast,
    sm: Option<&SourceManager>,
    decls: &[DeclId],
    block_ends: &FxHashMap<DeclId, Place>,
) -> FxHashSet<DeclId> {
    let mut out = FxHashSet::default();
    // What lookup may find, as indexes: the last declaration outside a
    // block; and by function those in blocks, with their place and the end of
    // the block, of which one that ends before a newer one's is not looked
    // for again. That, and none at or after a newer one's place, keeps them
    // sorted.
    let mut outside = None;
    let mut open: FxHashMap<DeclId, Vec<(Place, &Place, usize)>> = FxHashMap::default();
    note_search_steps(decls.len() as u64);
    for (i, &d) in decls.iter().enumerate() {
        let at = place(sm, ast.decls.get(d).loc());
        let block = ast.is_block_scope_extern(d);
        // clang does not find the attribute of a block-scope declaration
        // that the instantiation of a function makes.
        let own = has_attribute(ast, d) && !(block && is_instantiated_outside_lambda(ast, d));
        let parents = std::iter::successors(ast.semantic_parent(d), |&c| ast.semantic_parent(c));
        let mut stacks = parents.filter_map(|c| open.get(&c));
        let in_block = stacks.find_map(|s| {
            // A lambda can be instantiated after later declarations of the
            // function around it.
            let n = s.partition_point(|(before, end, _)| *before < at && at < **end);
            Some(s[n.checked_sub(1)?].2)
        });
        let nearest = outside.max(in_block);
        if own || i > 0 && out.contains(&decls[nearest.unwrap_or(0)]) {
            out.insert(d);
        }
        if ast.decls.get(d).misc().friend() != FriendKind::None {
            continue;
        }
        if !block {
            outside = Some(i);
            continue;
        }
        if let Some((end, parent)) = block_ends.get(&d).zip(ast.semantic_parent(d)) {
            let open = open.entry(parent).or_default();
            while open.pop_if(|(before, e, _)| *before >= at || *e < end).is_some() {}
            open.push((at, end, i));
        }
    }
    out
}

/// The end of the innermost block around each block-scope declaration of a
/// function.
fn block_ends_of(ast: &Ast, sm: Option<&SourceManager>) -> FxHashMap<DeclId, Place> {
    let mut decls: Vec<(Place, DeclId)> = ast
        .decls
        .ids()
        .filter(|&d| ast.decls.get(d).kind().is_function() && ast.is_block_scope_extern(d))
        .map(|d| (place(sm, ast.decls.get(d).loc()), d))
        .collect();
    decls.sort_unstable();
    let stmts = &ast.stmts;
    note_search_steps((ast.decls.len() + stmts.len()) as u64);
    let mut blocks: Vec<(Place, Place)> = (1..=stmts.len() as u32)
        .map(StmtId::new)
        .filter(|&s| stmts.get(s).kind() == StmtKind::CompoundStmt)
        .map(|s| (place(sm, stmts.get(s).loc()), place(sm, stmts.rbrace(s))))
        .collect();
    blocks.sort_unstable();
    let mut blocks = blocks.into_iter().peekable();
    let mut ends = BinaryHeap::new();
    let mut out = FxHashMap::default();
    for (at, d) in decls {
        while let Some((_, end)) = blocks.next_if(|(begin, _)| *begin < at) {
            ends.push(Reverse(end));
        }
        while ends.peek().is_some_and(|Reverse(end)| *end <= at) {
            ends.pop();
        }
        // The innermost block closes first.
        if let Some(Reverse(end)) = ends.peek() {
            out.insert(d, end.clone());
        }
    }
    out
}

/// Whether the block-scope declaration `d` was made by instantiating a
/// function around it other than a generic lambda's.
fn is_instantiated_outside_lambda(ast: &Ast, d: DeclId) -> bool {
    let implicit = |k: SpecKind| k != SpecKind::ExplicitSpecialization;
    ast.instantiated_from(d).is_some()
        && std::iter::successors(ast.semantic_parent(d), |&c| ast.semantic_parent(c))
            .filter(|&c| ast.decls.get(c).kind().is_function())
            .filter(|&f| {
                let class = ast.semantic_parent(f).and_then(|c| ast.decls.record(ast.first(c)));
                !class.is_some_and(|r| r.defn.contains(DefinitionBits::LAMBDA))
            })
            .map(|f| ast.first(f))
            .any(|f| {
                ast.spec_info(f).is_some_and(|(_, i)| implicit(i.kind))
                    || ast.member_spec_info(f).is_some_and(|(_, i)| implicit(i.kind))
            })
}
