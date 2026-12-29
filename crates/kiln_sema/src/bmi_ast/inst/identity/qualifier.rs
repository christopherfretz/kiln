//! Namespace qualifiers of names in a key, under a namespace map.

use kiln_ast::ids::NnsId;
use kiln_ast::types::Nns;
use kiln_ast::{Ast, DeclId, ExprId};

use super::super::MAX_DEPTH;
use super::{IdentityCx, NNS_NAMESPACE, UnkeyableReason, Work, identity_parent, namespace_path};

impl IdentityCx<'_> {
    /// Encode the canonical qualifier `nns` of lookup `expr`, with the bytes
    /// of `step_nns`. The key holds no candidate, so a namespace the map does
    /// not place with what the lookup found would name another entity.
    pub(super) fn push_lookup_qualifier(&mut self, expr: ExprId, nns: NnsId) -> Option<()> {
        let ast = self.ast;
        let (Some(_), Nns::Namespace { ns, .. }) = (self.map_source(), ast.types.nns_view(nns))
        else {
            self.work.push(Work::Nns(nns));
            return Some(());
        };
        let found = ast.unresolved_found_pairs(expr).map(|(d, shadow)| shadow.unwrap_or(d));
        let Some(moved) = self.qualifier_moves(ns, found)? else {
            let name = ast.unresolved_name(expr);
            return self.fail(UnkeyableReason::UndecidedQualifier { ns, name });
        };
        self.work.push(Work::Byte(NNS_NAMESPACE));
        self.work.push(Work::Ent { d: ns, moved: Some(moved) });
        Some(())
    }

    /// Whether the map moves the qualifier that names namespace `ns` in a
    /// lookup that found `found` (using-shadows for what a using-declaration
    /// introduced); `Some(None)` when it does not decide.
    ///
    /// [namespace.qual]: the members of `ns` and of its inline namespaces
    /// come first, and only when there are none are its using-directives
    /// followed. So the members found decide, wherever `ns` itself goes. A
    /// using-directive is no entity of a map: it goes with a moving `ns`, but
    /// if `ns` stays while something found through it moves, the edited name
    /// can be written either way.
    fn qualifier_moves(
        &mut self,
        ns: DeclId,
        found: impl Iterator<Item = DeclId>,
    ) -> Option<Option<bool>> {
        let ast = self.ast;
        // An unnamed namespace has no path and refuses the key by itself.
        let Some(path) = namespace_path(ast, ns) else { return Some(Some(false)) };
        // Only a namespace under the source path has a destination.
        let has_destination = path.starts_with(self.map_source()?);
        let mut member = None;
        let mut directive_moves = false;
        for d in found {
            let moves = self.map_moves(d)?;
            if !is_namespace_member(ast, d, ns)? {
                directive_moves |= moves;
            } else if member.replace(moves).is_some_and(|m| m != moves) {
                return Some(None);
            }
        }
        Some(match member {
            Some(moves) => (has_destination || !moves).then_some(moves),
            None if !has_destination => Some(false),
            None => {
                let moves = self.map_moves(ns)?;
                (moves || !directive_moves).then_some(moves)
            }
        })
    }

    fn map_source(&self) -> Option<&[&str]> {
        self.movement.map(|m| m.rename.from).or(self.rename.map(|r| r.from))
    }

    /// Whether the map moves `d`: a plan by its selection, a rename by the
    /// path of the enclosing namespace. `None` when the placement walk
    /// reaches no decision.
    fn map_moves(&mut self, d: DeclId) -> Option<bool> {
        let ast = self.ast;
        if self.movement.is_some() {
            return self.identity_placement(d, None)?;
        }
        let ns = ast.enclosing_namespace_by_ctx(d);
        let from = self.map_source()?;
        Some(namespace_path(ast, ns).is_some_and(|p| p.starts_with(from)))
    }
}

/// Whether `d` is a member of namespace `ns` or of its inline namespace set
/// ([namespace.qual]). `None` when the walk exceeds its depth limit.
fn is_namespace_member(ast: &Ast, d: DeclId, ns: DeclId) -> Option<bool> {
    let ns = ast.entity_key(ns);
    let mut scope = identity_parent(ast, d);
    for _ in 0..MAX_DEPTH {
        let Some(s) = scope else { return Some(false) };
        if ast.entity_key(s) == ns {
            return Some(true);
        }
        if !ast.is_inline_namespace(s) {
            return Some(false);
        }
        scope = ast.semantic_parent(s);
    }
    None
}
