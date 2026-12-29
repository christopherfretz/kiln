//! Namespace qualifiers of names in a key, under a namespace map.

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::NnsId;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{ClosureOrder, walk_closure};
use kiln_ast::types::{Nns, TemplateName, TypeView};
use kiln_ast::{Ast, DeclId, ExprId, QualType};
use kiln_source::fx::{FxHashMap, FxHashSet};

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
    /// not place with what the name can find would name another entity. The
    /// candidates of `expr` do not say that: a canonical type keeps the
    /// expression of its first equivalent use ([temp.over.link]), and
    /// another declaration may have written it.
    pub(super) fn push_lookup_qualifier(&mut self, expr: ExprId, nns: NnsId) -> Option<()> {
        let ast = self.ast;
        let ns = match ast.types.nns_view(nns) {
            Nns::Namespace { ns, .. } if self.map_source().is_some() => ns,
            Nns::Global if self.map_source().is_some() => ast.tu,
            _ => {
                self.work.push(Work::Nns(nns));
                return Some(());
            }
        };
        let name = if ast.exprs.get(expr).kind() == ExprKind::UnresolvedLookupExpr {
            ast.unresolved_name(expr)
        } else {
            ast.dependent_member_name(expr)
        };
        let moved = self.closure_moves(ns, name)?;
        self.push_qualifier_part(nns, Part::At(moved));
        Some(())
    }

    /// Whether the map moves the qualifier `ns` of an unresolved `name`, by
    /// the [`Closure`] of the two. When every declaration of it moves, `ns` is
    /// mapped if the map moves `ns` itself and each namespace on a route,
    /// or if there is no route: only direct members, which land at the
    /// mapped path of `ns`. When none moves, a staying `ns` keeps its spelling.
    /// Anything else refuses the key, also where the name's own lookup found
    /// only a part of the closure.
    fn closure_moves(&mut self, ns: DeclId, name: DeclName) -> Option<bool> {
        let ast = self.ast;
        // An unnamed namespace has no path and refuses the key by itself.
        if namespace_path(ast, ns).is_none() {
            return Some(false);
        }
        let closure = Closure::new(ast, ns, name)?;
        let (mut any_moves, mut any_stays) = (false, false);
        for &d in &closure.decls {
            let moves = self.map_moves(d)?;
            any_moves |= moves;
            any_stays |= !moves;
        }
        let itself = self.map_moves(ns)?;
        let mut routes_move = true;
        for &n in &closure.routes {
            routes_move &= self.map_moves(n)?;
        }
        match (any_moves, any_stays) {
            (true, false) if itself && routes_move => Some(true),
            (true, false) if closure.direct => Some(true),
            (false, true) if !itself => Some(false),
            _ => self.fail(UnkeyableReason::UndecidedQualifier { ns, name }),
        }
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
        if ast.shadow_using(of).is_some() {
            let found = named(of);
            let moves = self.map_moves(found)?;
            return self.placed_qualifier(ns, name, std::iter::once((found, moves))).map(Part::At);
        }
        let mut found = Vec::new();
        for d in ast.using_shadows(of).map(named) {
            found.push((d, self.map_moves(d)?));
        }
        // Unlike a shadow's key, this one does not name what was found.
        if found.iter().any(|&(_, moves)| moves) && !self.has_destination(ns) {
            return self.fail(UnkeyableReason::UndecidedQualifier { ns, name });
        }
        self.placed_qualifier(ns, name, found.into_iter()).map(Part::At)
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

    /// Whether the map moves the qualifier `ns` of a using-declaration or an
    /// outer component that found `found`, each with its placement. Refuses
    /// the key when that does not decide.
    ///
    /// [namespace.qual]: the members of `ns` and of its inline namespaces
    /// come first, and only when there are none are its using-directives
    /// followed. So the members found decide, wherever `ns` itself goes. A
    /// using-directive is no entity of a map: it goes with a moving `ns`, but
    /// if `ns` stays while something found through it moves, the edited name
    /// can be written either way.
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

/// What a lookup of a name qualified by a namespace can find at some point of
/// the unit ([namespace.qual]), as of the end of the unit.
struct Closure {
    /// The members of the namespace and of each one its using-directives
    /// reach, transitively and without hiding. A using-declaration stands for
    /// itself and for what it names.
    decls: Vec<DeclId>,
    /// The other namespaces on the ways to `decls`: nominated by a
    /// using-directive, or inline and entered from the enclosing one.
    routes: Vec<DeclId>,
    /// Whether `decls` are direct members of the namespace, none introduced
    /// by a using-declaration.
    direct: bool,
}

impl Closure {
    /// `None` when a chain of using-declarations exceeds the depth limit.
    fn new(ast: &Ast, ns: DeclId, name: DeclName) -> Option<Self> {
        let start = ast.primary_context(ast.redecl_context(ns));
        let next = |n: DeclId, out: &mut Vec<DeclId>| {
            let nominated = ast.lookup.using_directives(n).iter();
            out.extend(nominated.map(|&m| ast.primary_context(ast.redecl_context(m))));
            out.extend(ast.lookup.inline_children(n));
        };
        let mut reached = vec![start];
        walk_closure(start, ClosureOrder::BreadthFirst, next, |n, _| {
            reached.push(n);
            false
        });
        let mut into: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
        let (mut decls, mut on_way, mut work) = (Vec::new(), FxHashSet::default(), Vec::new());
        let mut direct = true;
        for &n in &reached {
            let mut nexts = Vec::new();
            next(n, &mut nexts);
            for m in nexts {
                into.entry(m).or_default().push(n);
            }
            let found = ast.lookup_local(n, name);
            if !found.is_empty() && on_way.insert(n) {
                work.push(n);
            }
            for d in found.iter() {
                let mark = decls.len();
                decls.push(d);
                push_named(ast, d, &mut decls)?;
                direct &= decls.len() == mark + 1
                    && scope_of_member(ast, d).map(|s| ast.entity_key(s))
                        == Some(ast.entity_key(start));
            }
        }
        while let Some(n) = work.pop() {
            for &via in into.get(&n).into_iter().flatten() {
                if on_way.insert(via) {
                    work.push(via);
                }
            }
        }
        let routes = reached.into_iter().filter(|n| *n != start && on_way.contains(n)).collect();
        Some(Self { decls, routes, direct })
    }
}

/// Append what using-shadow `d` names: each shadow of a chain of
/// using-declarations, and the declaration at its end.
fn push_named(ast: &Ast, d: DeclId, out: &mut Vec<DeclId>) -> Option<()> {
    let mut named = d;
    for _ in 0..MAX_DEPTH {
        let Some(next) = ast.shadow_named(named) else {
            let target = ast.strip_shadow(d);
            if target != named {
                out.push(target);
            }
            return Some(());
        };
        out.push(next);
        named = next;
    }
    None
}

/// The scope `d` is a member of; for an enumerator of an unscoped
/// enumeration, that of the enumeration ([dcl.enum]).
fn scope_of_member(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let scope = identity_parent(ast, d)?;
    if ast.decls.get(scope).kind() == DeclKind::Enum && !ast.is_scoped_enum(scope) {
        return ast.semantic_parent(scope);
    }
    Some(scope)
}

/// Whether `d` is a member of namespace `ns` or of its inline namespace set
/// ([namespace.qual]). `None` when the walk exceeds its depth limit.
fn is_namespace_member(ast: &Ast, d: DeclId, ns: DeclId) -> Option<bool> {
    let ns = ast.entity_key(ns);
    let mut scope = scope_of_member(ast, d);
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
