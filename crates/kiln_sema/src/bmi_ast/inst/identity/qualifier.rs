//! Namespace qualifiers of names in a key, under a namespace map.

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::NnsId;
use kiln_ast::names::DeclName;
use kiln_ast::types::{Nns, TemplateName, TypeView};
use kiln_ast::{Ast, DeclId, ExprId, QualType};
use kiln_source::fx::FxHashSet;

use super::super::MAX_DEPTH;
use super::movement::is_moved_in;
use super::{
    IdentityCx, NNS_ALIAS, NNS_NAMESPACE, NamespaceRename, UnkeyableReason, Work, identity_parent,
    namespace_path,
};

#[cfg(test)]
mod decide_tests;

/// How a component of a qualifier is written.
#[derive(Clone, Copy)]
pub(super) enum Part {
    /// By its own identity: it names no namespace, or there is no map.
    Own,
    /// At the destination of the map (`true`) or at its own path.
    At(bool),
}

/// How a name reaches a declaration ([namespace.qual]): as a member of the
/// namespace or of its inline namespaces, or through a using-directive, that
/// of an unnamed namespace included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Kind {
    Member,
    Via,
}

/// What a qualified name reaches at the end of a unit.
#[derive(Debug, PartialEq, Eq)]
enum Reached {
    /// Each declaration once, sorted. One that is a member counts as such.
    Set(Vec<(DeclId, Kind)>),
    /// The map does not say: there is no such path, or a using-directive that
    /// stays nominates a namespace that moves, and the name is behind it.
    Unsure,
}

/// Where a qualifier is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Own,
    Mapped,
    /// From neither path the name reaches what it did.
    Undecided,
}

/// One namespace of the unit with the map applied: the members of `stay` that
/// do not move and those of `arrive` that do.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Side {
    stay: Option<DeclId>,
    arrive: Option<DeclId>,
}

/// The namespaces a map goes from and to, where the unit has them.
#[derive(Clone, Copy)]
struct Ends {
    from: Option<DeclId>,
    to: Option<DeclId>,
    /// The namespace directly above the destination.
    above_to: Option<DeclId>,
}

/// The namespace asked and the name looked up in it.
pub(super) type PlacedKey = (DeclId, DeclName);

/// The answer for one [`PlacedKey`], without its using-declarations.
#[derive(Clone)]
pub(super) struct Placed {
    answer: Answer,
    /// The namespaces in which the using-declarations found look the name up.
    used: Vec<DeclId>,
}

/// The path from which the name reaches what it reached `before`. A tie keeps
/// the namespace's own path. `mapped` is walked when it is needed, and `None`
/// is a walk that reached no decision.
fn decide(
    before: &[(DeclId, Kind)],
    own: &Reached,
    mapped: impl FnOnce() -> Option<Reached>,
    selected: bool,
) -> Option<Answer> {
    let same = |r: &Reached| matches!(r, Reached::Set(set) if set == before);
    // Nothing says where a namespace that moves takes a name it lacks.
    if before.is_empty() && selected {
        return Some(Answer::Undecided);
    }
    if same(own) {
        return Some(Answer::Own);
    }
    Some(if same(&mapped()?) { Answer::Mapped } else { Answer::Undecided })
}

impl IdentityCx<'_> {
    /// Encode the canonical qualifier `nns` of lookup `expr`, with the bytes
    /// of `step_nns`. The key holds no candidate, so under a map the
    /// qualifier must say what the name finds. The candidates of `expr` do
    /// not tell: a canonical type keeps the expression of its first
    /// equivalent use ([temp.over.link]), and another declaration may have
    /// written it. A canonical qualifier names no alias.
    pub(super) fn push_lookup_qualifier(&mut self, expr: ExprId, nns: NnsId) -> Option<()> {
        let ast = self.ast;
        let ns = match ast.types.nns_view(nns) {
            Nns::Namespace { ns, .. } if self.map().is_some() => ns,
            Nns::Global if self.map().is_some() => ast.tu,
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
        let moved = self.place(ns, name)?;
        self.push_qualifier_part(nns, Part::At(moved));
        Some(())
    }

    /// Whether the qualifier `ns` of an unresolved `name` is written at its
    /// mapped path. Refuses the key when from neither path the name reaches
    /// what it reaches in the parse, or when a using-declaration it finds, or
    /// one that names, would name another set.
    fn place(&mut self, ns: DeclId, name: DeclName) -> Option<bool> {
        let ast = self.ast;
        // An unnamed namespace has no path and refuses the key by itself.
        if namespace_path(ast, ns).is_none() {
            return Some(false);
        }
        let mut answer = None;
        let mut seen = FxHashSet::default();
        let mut work = vec![primary(ast, ns)];
        while let Some(n) = work.pop() {
            if !seen.insert(n) {
                continue;
            }
            let placed = self.placed((n, name))?;
            let moves = match placed.answer {
                Answer::Own => false,
                Answer::Mapped => true,
                Answer::Undecided => {
                    return self.fail(UnkeyableReason::UndecidedQualifier { ns, name });
                }
            };
            answer.get_or_insert(moves);
            work.extend(placed.used);
        }
        answer
    }

    fn placed(&mut self, key: PlacedKey) -> Option<Placed> {
        let ast = self.ast;
        let known = match self.movement {
            Some(m) => m.placed.lock().ok()?.get(&key).cloned(),
            None => self.placed.get(&key).cloned(),
        };
        if known.is_some() {
            return known;
        }
        let (ns, name) = key;
        let map = self.map()?;
        let ends = Ends {
            from: namespace_at(ast, map.from),
            to: namespace_at(ast, map.to),
            above_to: map.to.split_last().and_then(|(_, above)| namespace_at(ast, above)),
        };
        let before = reach_as_parsed(ast, ns, name);
        let own = self.reach(&ends, at_own(ast, &ends, ns), name)?;
        let selected = self.moves(ns)?;
        let mapped = || match at_mapped(ast, &ends, ns) {
            Some(side) => self.reach(&ends, side, name),
            None => Some(Reached::Unsure),
        };
        let answer = decide(&before, &own, mapped, selected)?;
        let mut used = Vec::new();
        for &(d, _) in &before {
            let Some(nns) = ast.shadow_using(d).and_then(|u| ast.using_qualifier(u)) else {
                continue;
            };
            used.extend(match ast.types.nns_view(nns) {
                Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => {
                    Some(primary(ast, ns))
                }
                Nns::Global => Some(ast.tu),
                _ => None,
            });
        }
        let placed = Placed { answer, used };
        match self.movement {
            Some(m) => m.placed.lock().ok()?.insert(key, placed.clone()),
            None => self.placed.insert(key, placed.clone()),
        };
        Some(placed)
    }

    fn reach(&mut self, ends: &Ends, start: Side, name: DeclName) -> Option<Reached> {
        let ast = self.ast;
        let mut found = Vec::new();
        let mut seen = FxHashSet::default();
        let mut groups = vec![(start, Kind::Member, false)];
        while let Some(at) = groups.pop() {
            if !seen.insert(at) {
                continue;
            }
            let kind = at.1;
            let mut inner = vec![(at.0, at.2)];
            let mut visited = FxHashSet::default();
            let mut via = Vec::new();
            let before = found.len();
            while let Some((side, unsure)) = inner.pop() {
                if !visited.insert((side, unsure)) {
                    continue;
                }
                for (ns, arriving) in [(side.stay, false), (side.arrive, true)] {
                    for d in ns.into_iter().flat_map(|n| members_named(ast, n, name)) {
                        if self.moves(d)? == arriving {
                            if unsure {
                                return Some(Reached::Unsure);
                            }
                            found.push((d, kind));
                        }
                    }
                }
                for (child, below, open) in self.children(ends, side)? {
                    if below == Kind::Member {
                        inner.push((child, unsure || open));
                    } else {
                        via.push((child, Kind::Via, unsure || open));
                    }
                }
                if let Some(s) = side.stay
                    && !self.moves(s)?
                {
                    for x in own_directives(ast, s) {
                        let open = self.moves(x)?;
                        via.push((at_own(ast, ends, x), Kind::Via, unsure || open));
                        if open && let Some(side) = at_mapped(ast, ends, x) {
                            via.push((side, Kind::Via, true));
                        }
                    }
                }
                if let Some(a) = side.arrive
                    && self.moves(a)?
                {
                    for x in own_directives(ast, a) {
                        let to = if self.moves(x)? { at_mapped(ast, ends, x) } else { None };
                        let to = to.unwrap_or_else(|| at_own(ast, ends, x));
                        via.push((to, Kind::Via, unsure));
                    }
                }
            }
            if found.len() == before {
                groups.extend(via);
            }
        }
        Some(Reached::Set(sorted(found)))
    }

    /// The inline namespaces and the unnamed namespace of `side`, found by
    /// path: what lands in a child of the staying part need not come from a
    /// namespace that moves, nor from a child of the arriving part. The
    /// namespace that exists at a path says whether it is inline. Without
    /// one, a selected namespace brings its `inline` along; if only members
    /// of it move, the edit chooses (the flag).
    fn children(&mut self, ends: &Ends, side: Side) -> Option<Vec<(Side, Kind, bool)>> {
        let ast = self.ast;
        let mut out = Vec::new();
        for (c, kind) in side.stay.into_iter().flat_map(|s| transparent_children(ast, s)) {
            out.push((at_own(ast, ends, c), kind, false));
        }
        let mut landing: Vec<_> =
            side.arrive.into_iter().flat_map(|a| transparent_children(ast, a)).collect();
        if side.stay.is_some() && side.stay == ends.above_to {
            let from = ends.from.filter(|&f| ast.is_inline_namespace(f));
            landing.extend(from.map(|f| (f, Kind::Member)));
        }
        for (c, kind) in landing {
            if let Some(child @ Side { stay: None, .. }) = at_mapped(ast, ends, c) {
                out.push((child, kind, !self.moves(c)?));
            }
        }
        Some(out)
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
            let moves = self.moves(found)?;
            return self.placed_qualifier(ns, name, std::iter::once((found, moves))).map(Part::At);
        }
        let mut found = Vec::new();
        for d in ast.using_shadows(of).map(named) {
            found.push((d, self.moves(d)?));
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
            Part::Own => self.moves(found)?,
        };
        if !written {
            return Some(Part::At(moves && self.has_destination(ns)));
        }
        let name = ast.decls.get(found).name();
        self.placed_qualifier(ns, name, std::iter::once((found, moves))).map(Part::At)
    }

    /// The namespace `nns` names, when a map can place it.
    fn mapped_namespace(&self, nns: NnsId) -> Option<DeclId> {
        self.map()?;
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
                let moves = self.moves(ns)?;
                if moves || others_stay == Some(true) { Some(moves) } else { self.fail(undecided) }
            }
        }
    }

    /// Only a namespace under the source path has a destination.
    fn has_destination(&self, ns: DeclId) -> bool {
        self.map()
            .is_some_and(|m| namespace_path(self.ast, ns).is_some_and(|p| p.starts_with(m.from)))
    }

    fn map(&self) -> Option<NamespaceRename<'_>> {
        self.movement.map(|m| m.rename).or(self.rename)
    }

    /// Whether the map moves `d`: a plan by its selection, a rename as the
    /// plan that selects the namespace at its source path. `None` when the
    /// placement walk reaches no decision.
    fn moves(&mut self, d: DeclId) -> Option<bool> {
        if self.movement.is_some() {
            return self.identity_placement(d, None)?;
        }
        let (ast, rename) = (self.ast, self.rename?);
        let renamed = self
            .renamed
            .get_or_insert_with(|| namespace_at(ast, rename.from).into_iter().collect());
        is_moved_in(ast, renamed, &FxHashSet::default(), None, d)
    }
}

fn primary(ast: &Ast, ns: DeclId) -> DeclId {
    ast.primary_context(ast.redecl_context(ns))
}

/// The member namespace `name` of `parent`.
fn child_named(ast: &Ast, parent: DeclId, name: DeclName) -> Option<DeclId> {
    ast.lookup_local(parent, name)
        .iter_with_inline()
        .find(|&(d, inline)| !inline && ast.decls.get(d).kind() == DeclKind::Namespace)
        .map(|(d, _)| ast.first(d))
}

/// The namespace at `path`, by membership alone.
fn namespace_at(ast: &Ast, path: &[&str]) -> Option<DeclId> {
    path.iter().try_fold(ast.tu, |ns, part| {
        child_named(ast, ns, DeclName::ident(ast.symbols().get(part)?))
    })
}

/// The unnamed namespace of `ns`. Its implicit using-directive nominates it,
/// and is recorded in the namespaces of which `ns` is an inline member too.
fn unnamed_child(ast: &Ast, ns: DeclId) -> Option<DeclId> {
    ast.lookup.using_directives(ns).iter().copied().find(|&x| {
        ast.is_anonymous_namespace(x) && ast.semantic_parent(x).map(|p| primary(ast, p)) == Some(ns)
    })
}

/// The namespaces of `ns` whose members its lookup finds without a written
/// using-directive.
fn transparent_children(ast: &Ast, ns: DeclId) -> Vec<(DeclId, Kind)> {
    let inline = ast.lookup.inline_children(ns);
    let unnamed = unnamed_child(ast, ns).filter(|u| !inline.contains(u));
    inline.iter().map(|&c| (c, Kind::Member)).chain(unnamed.map(|u| (u, Kind::Via))).collect()
}

/// The namespaces that the using-directives written in `ns` nominate. The
/// table of `ns` has those of its inline namespaces too, which go where these
/// go.
fn own_directives(ast: &Ast, ns: DeclId) -> Vec<DeclId> {
    let inherited = |x: &DeclId| {
        ast.lookup.inline_children(ns).iter().any(|&c| ast.lookup.using_directives(c).contains(x))
    };
    let written_here = |x: DeclId| {
        let mut work: Vec<DeclId> = ast.redecls_of(ns).collect();
        while let Some(scope) = work.pop() {
            for d in ast.members(scope) {
                match ast.decls.get(d).kind() {
                    DeclKind::UsingDirective
                        if ast.using_target(d).is_some_and(|t| primary(ast, t) == x) =>
                    {
                        return true;
                    }
                    DeclKind::LinkageSpec | DeclKind::Export => work.push(d),
                    _ => {}
                }
            }
        }
        false
    };
    let all = ast.lookup.using_directives(ns).iter().copied();
    all.filter(|&x| !ast.is_anonymous_namespace(x) && (!inherited(&x) || written_here(x))).collect()
}

/// The declarations of `name` that inhabit `ns`, hidden friends included, but
/// not those of its inline namespaces. A using-shadow stands for itself.
fn members_named(ast: &Ast, ns: DeclId, name: DeclName) -> impl Iterator<Item = DeclId> + '_ {
    let found = ast.lookup_local(ns, name);
    let all = (0..found.len()).filter_map(move |i| found.get(i));
    all.filter(|&(_, inline)| !inline)
        .map(|(d, _)| if ast.shadow_using(d).is_some() { d } else { ast.entity_key(d) })
}

/// Each declaration once, by its strongest kind.
fn sorted(mut found: Vec<(DeclId, Kind)>) -> Vec<(DeclId, Kind)> {
    found.sort_unstable();
    found.dedup_by_key(|&mut (d, _)| d);
    found
}

/// What `name` reaches from `ns` in the unit as parsed.
fn reach_as_parsed(ast: &Ast, ns: DeclId, name: DeclName) -> Vec<(DeclId, Kind)> {
    let (mut found, mut seen) = (Vec::new(), FxHashSet::default());
    let mut groups = vec![(ns, Kind::Member)];
    while let Some((n, kind)) = groups.pop() {
        if !seen.insert((n, kind)) {
            continue;
        }
        let (mut inner, mut via, before) = (vec![n], Vec::new(), found.len());
        while let Some(n) = inner.pop() {
            found.extend(members_named(ast, n, name).map(|d| (d, kind)));
            for (c, k) in transparent_children(ast, n) {
                if k == Kind::Member { inner.push(c) } else { via.push((c, k)) }
            }
            via.extend(own_directives(ast, n).into_iter().map(|x| (x, Kind::Via)));
        }
        if found.len() == before {
            groups.extend(via);
        }
    }
    sorted(found)
}

/// The namespaces from `root`, not included, down to `ns`; `None` when `ns` is
/// not `root` or below it.
fn below(ast: &Ast, ns: DeclId, root: Option<DeclId>) -> Option<Vec<DeclId>> {
    let root = root?;
    let (mut at, mut path) = (ns, Vec::new());
    while at != root {
        path.push(at);
        at = primary(ast, ast.semantic_parent(at)?);
    }
    path.reverse();
    Some(path)
}

/// The namespace at the same `path` below `root`, where the unit has one.
fn follow(ast: &Ast, root: Option<DeclId>, path: &[DeclId]) -> Option<DeclId> {
    path.iter().try_fold(root?, |parent, &c| {
        if ast.is_anonymous_namespace(c) {
            unnamed_child(ast, parent)
        } else {
            child_named(ast, parent, ast.decls.get(c).name())
        }
    })
}

/// The namespace at the path `ns` has in the parse, with what lands there.
fn at_own(ast: &Ast, ends: &Ends, ns: DeclId) -> Side {
    let arrive = below(ast, ns, ends.to).and_then(|path| follow(ast, ends.from, &path));
    Side { stay: Some(ns), arrive }
}

/// The namespace at the mapped path of `ns`, which must lie below the source.
fn at_mapped(ast: &Ast, ends: &Ends, ns: DeclId) -> Option<Side> {
    let path = below(ast, ns, ends.from)?;
    Some(Side { stay: follow(ast, ends.to, &path), arrive: Some(ns) })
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
