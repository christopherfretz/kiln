//! Namespace qualifiers of names in a key, under a namespace map.

use kiln_ast::expr::ExprKind;
use kiln_ast::ids::NnsId;
use kiln_ast::names::DeclName;
use kiln_ast::types::{Nns, TemplateName, TypeView};
use kiln_ast::{Ast, DeclId, ExprId, QualType};

use super::super::MAX_DEPTH;
use super::{
    IdentityCx, NNS_ALIAS, NNS_NAMESPACE, UnkeyableReason, Work, identity_parent, namespace_path,
};

/// How a component of a qualifier is written.
#[derive(Clone, Copy)]
pub(super) enum Part {
    /// By its own identity: it names no namespace, or there is no map.
    Own,
    /// At the destination of the map (`true`) or at its own path.
    At(bool),
}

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
        let name = if ast.exprs.get(expr).kind() == ExprKind::UnresolvedLookupExpr {
            ast.unresolved_name(expr)
        } else {
            ast.dependent_member_name(expr)
        };
        let moved = self.qualifier_moves(ns, name, found)?;
        self.push_qualifier_part(nns, Part::At(moved));
        Some(())
    }

    /// The placement of a qualifier whose key records no found declaration:
    /// that of the namespace itself, when that decides.
    pub(super) fn bare_qualifier_part(&mut self, nns: NnsId) -> Option<Part> {
        let Some(ns) = self.mapped_namespace(nns) else { return Some(Part::Own) };
        self.placed_qualifier(ns, DeclName::EMPTY, std::iter::empty()).map(Part::At)
    }

    /// Encode one component of a qualifier with the bytes of `step_nns`, the
    /// namespace it names placed as `part` says. An alias is an entity of
    /// its own.
    pub(super) fn push_qualifier_part(&mut self, nns: NnsId, part: Part) {
        let (moved, tag, alias, ns) = match (part, self.ast.types.nns_view(nns)) {
            (Part::At(m), Nns::Namespace { ns, .. }) => (m, NNS_NAMESPACE, None, ns),
            (Part::At(m), Nns::NamespaceAlias { alias, ns, .. }) => (m, NNS_ALIAS, Some(alias), ns),
            _ => return self.work.push(Work::Nns(nns)),
        };
        self.work.push(Work::Byte(tag));
        self.work.extend(alias.map(|d| Work::Ent { d, moved: None }));
        self.work.push(Work::Ent { d: ns, moved: Some(moved) });
    }

    /// The placement of the last component of the qualifier written in the
    /// using-declaration of `of`: for a using-shadow what that shadow names,
    /// for the declaration itself all it introduces.
    pub(super) fn using_qualifier_part(&mut self, nns: NnsId, of: DeclId) -> Option<Part> {
        let ast = self.ast;
        let Some(ns) = self.mapped_namespace(nns) else { return Some(Part::Own) };
        let name = ast.decls.get(of).name();
        let named = |s: DeclId| ast.shadow_named(s).unwrap_or_else(|| ast.strip_shadow(s));
        let moves = if ast.shadow_using(of).is_some() {
            self.qualifier_moves(ns, name, std::iter::once(named(of)))?
        } else {
            self.qualifier_moves(ns, name, ast.using_shadows(of).map(named))?
        };
        Some(Part::At(moves))
    }

    /// The placement of component `prefix`, in which the lookup of the next
    /// component `inner` found what that names. `placed` is where `inner`
    /// itself is written when it is a namespace. The key leaves out a
    /// component that only repeats the parent of `inner` (not `written`):
    /// it goes along as far as it has a destination and refuses nothing.
    pub(super) fn outer_qualifier_part(
        &mut self,
        prefix: NnsId,
        inner: NnsId,
        placed: Part,
        written: bool,
    ) -> Option<Part> {
        let ast = self.ast;
        let Some(ns) = self.mapped_namespace(prefix) else { return Some(Part::Own) };
        let (found, placed) = match ast.types.nns_view(inner) {
            Nns::Namespace { ns, .. } => (Some(ns), placed),
            Nns::NamespaceAlias { alias, .. } => (Some(alias), Part::Own),
            Nns::Type { ty, .. } => (type_name(ast, ty), Part::Own),
            _ => (None, Part::Own),
        };
        let Some(found) = found else {
            return if written { self.fail(UnkeyableReason::Unsupported) } else { Some(Part::Own) };
        };
        let moves = match placed {
            Part::At(moves) => moves,
            Part::Own => self.map_moves(found)?,
        };
        if !written {
            return Some(Part::At(moves && self.has_destination(ns)));
        }
        let name = ast.decls.get(found).name();
        self.placed_qualifier(ns, name, std::iter::once((found, moves))).map(Part::At)
    }

    /// The namespace `nns` names, when a map can place it.
    fn mapped_namespace(&self, nns: NnsId) -> Option<DeclId> {
        self.map_source()?;
        match self.ast.types.nns_view(nns) {
            Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => Some(ns),
            _ => None,
        }
    }

    /// Whether the map moves the qualifier that names namespace `ns` in a
    /// lookup of `name` that found `found` (using-shadows for what a
    /// using-declaration introduced). Refuses the key when it does not decide.
    ///
    /// [namespace.qual]: the members of `ns` and of its inline namespaces
    /// come first, and only when there are none are its using-directives
    /// followed. So the members found decide, wherever `ns` itself goes. A
    /// using-directive is no entity of a map: it goes with a moving `ns`, but
    /// if `ns` stays while something found through it moves, the edited name
    /// can be written either way. Nothing found decides nothing.
    fn qualifier_moves(
        &mut self,
        ns: DeclId,
        name: DeclName,
        found: impl Iterator<Item = DeclId>,
    ) -> Option<bool> {
        let found = found.map(|d| Some((d, self.map_moves(d)?))).collect::<Option<Vec<_>>>()?;
        self.placed_qualifier(ns, name, found.into_iter())
    }

    /// [`Self::qualifier_moves`] for declarations whose placement is known.
    fn placed_qualifier(
        &mut self,
        ns: DeclId,
        name: DeclName,
        found: impl Iterator<Item = (DeclId, bool)>,
    ) -> Option<bool> {
        let ast = self.ast;
        // An unnamed namespace has no path and refuses the key by itself.
        if namespace_path(ast, ns).is_none() {
            return Some(false);
        }
        let undecided = UnkeyableReason::UndecidedQualifier { ns, name };
        let has_destination = self.has_destination(ns);
        let mut member = None;
        // Without a member, a staying `ns` decides when something was found
        // and all of it stays.
        let mut others_stay = None;
        for (d, moves) in found {
            if !is_namespace_member(ast, d, ns)? {
                others_stay = Some(others_stay.unwrap_or(true) && !moves);
            } else if member.replace(moves).is_some_and(|m| m != moves) {
                return self.fail(undecided);
            }
        }
        match member {
            Some(true) if !has_destination => self.fail(undecided),
            Some(moves) => Some(moves),
            None if !has_destination => Some(false),
            None => {
                let moves = self.map_moves(ns)?;
                if moves || others_stay == Some(true) { Some(moves) } else { self.fail(undecided) }
            }
        }
    }

    /// Only a namespace under the source path has a destination.
    fn has_destination(&self, ns: DeclId) -> bool {
        self.map_source()
            .is_some_and(|from| namespace_path(self.ast, ns).is_some_and(|p| p.starts_with(from)))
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

/// The declaration whose name `ty` was written with in a qualifier.
fn type_name(ast: &Ast, mut ty: QualType) -> Option<DeclId> {
    let types = &ast.types;
    for _ in 0..MAX_DEPTH {
        match types.view(ty.ty()) {
            TypeView::Typedef { decl, .. } => return Some(decl),
            TypeView::Using { shadow, .. } => return Some(shadow),
            TypeView::Record(d) | TypeView::InjectedClassName { pattern: d, .. } => return Some(d),
            TypeView::TemplateSpecialization { mut name, .. } => {
                while let TemplateName::Qualified { underlying, .. } =
                    types.template_name_view(name)
                {
                    name = underlying;
                }
                let TemplateName::Template(d) = types.template_name_view(name) else {
                    return None;
                };
                return Some(d);
            }
            _ => {}
        }
        let next = types.desugar_once(ty);
        if next == ty {
            return None;
        }
        ty = next;
    }
    None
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
