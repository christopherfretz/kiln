//! Lookup scopes of one written declaration occurrence
//! (spec/ast.md, "Namespace qualifier edits at a written site").

use std::collections::HashMap;

use kiln_ast::decl::{DeclKind, FriendKind, FriendTarget};
use kiln_ast::decl_extents::DeclExtent;
use kiln_ast::decl_order::tu_cmp;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::names::DeclNameKind;
use kiln_ast::ns_lookup::record_view_steps;
use kiln_ast::types::{ExcSpec, Nns};
use kiln_ast::written_refs::{QualLink, REF_DEPENDENT, WrittenRef};
use kiln_ast::{Ast, DeclId};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager, Span};

use super::position::{Positions, contains, token_before, token_contains};
use super::{RequalReason, RequalSession, lexical_opening};

/// Lookup of an unrooted spelling must agree in all applicable scopes.
pub(super) struct ScopeSet {
    pub(super) first: DeclId,
    second: Option<DeclId>,
}

impl ScopeSet {
    pub(super) fn iter(&self) -> impl Iterator<Item = DeclId> {
        std::iter::once(self.first).chain(self.second)
    }

    pub(super) fn is_only(&self, scope: DeclId) -> bool {
        self.first == scope && self.second.is_none()
    }

    pub(super) fn single(&self) -> Option<DeclId> {
        self.second.is_none().then_some(self.first)
    }

    fn one(first: DeclId) -> Self {
        Self { first, second: None }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    owner: DeclId,
    extent: DeclExtent,
    friend: bool,
    has_declarative_row: bool,
    declarator: DeclId,
    nominated: Option<DeclId>,
    exception: Option<Span>,
}

#[derive(Clone, Copy)]
enum ScopeRule {
    Lexical,
    Nominated,
    Both,
}

impl Frame {
    fn new(
        ast: &Ast,
        sm: &SourceManager,
        owner: DeclId,
        extent: DeclExtent,
        qualifier: Option<QualLink>,
    ) -> Self {
        let decl = ast.decls.get(owner);
        let friend = decl.kind() == DeclKind::Friend || decl.misc().friend() != FriendKind::None;
        let declarator = if decl.kind() == DeclKind::Friend {
            match ast.decls.friend_target(owner) {
                FriendTarget::Decl(d) => d,
                FriendTarget::Type { .. } => owner,
            }
        } else {
            owner
        };
        let nominated = decl_scope(ast, sm, owner, extent, qualifier, !friend);
        let exception = (friend && nominated.is_some_and(|d| is_class(ast, d)))
            .then(|| exception_operand(ast, sm, owner, declarator, extent))
            .flatten();
        Self {
            owner,
            extent,
            friend,
            has_declarative_row: qualifier.is_some(),
            declarator,
            nominated,
            exception,
        }
    }

    fn lookup_rule(self, ast: &Ast, sm: &SourceManager, at: Loc) -> ScopeRule {
        let name = self.extent.name;
        // A frame received from a macro expansion is ordered by token (KM-3).
        let contains = |span: Span, at: Loc| {
            if at.is_file() { contains(sm, span, at) } else { token_contains(sm, span, at) }
        };
        if token_before(sm, at, name.lo) {
            return ScopeRule::Lexical;
        }
        let class = self.nominated.is_some_and(|d| is_class(ast, d));
        let namespace = self.nominated.is_some() && !class;
        if contains(name, at) {
            return match ast.decls.get(self.declarator).name().kind() {
                DeclNameKind::Conversion => ScopeRule::Nominated,
                DeclNameKind::Operator if self.friend && namespace => ScopeRule::Lexical,
                DeclNameKind::Operator => ScopeRule::Both,
                _ => ScopeRule::Lexical,
            };
        }
        if ast.decls.get(self.owner).kind() == DeclKind::Enum {
            return ScopeRule::Lexical;
        }
        if !self.friend {
            return ScopeRule::Nominated;
        }
        if class && !self.exception.is_some_and(|span| contains(span, at)) {
            ScopeRule::Nominated
        } else {
            ScopeRule::Both
        }
    }

    fn nominated_scope(
        self,
        session: &RequalSession<'_, '_>,
        enclosing: DeclId,
        unrooted_leaders: &[Option<Symbol>],
    ) -> Result<DeclId, RequalReason> {
        let target = self.nominated.ok_or(RequalReason::NoEvidence)?;
        let ast = session.ast;
        if function_parameter_shadow(ast, self.declarator, unrooted_leaders) {
            return Err(RequalReason::QualifierUnstable);
        }
        if scope_reaches(ast, enclosing, target) {
            Ok(enclosing)
        } else if !session.opening_split {
            Ok(target)
        } else if scope_reaches(ast, self.declarator, target) {
            // Rule Q projects the declarator and its owner. A bare
            // namespace would lose which side of a split the entity uses.
            Ok(self.declarator)
        } else {
            Err(RequalReason::NoEvidence)
        }
    }
}

/// The end of the written declarator qualifier, with aliases resolved and
/// concrete class template-ids kept as their specialization. An explicit
/// instantiation can have a different qualifier from the entity it names.
fn decl_scope(
    ast: &Ast,
    sm: &SourceManager,
    d: DeclId,
    extent: DeclExtent,
    written: Option<QualLink>,
    use_semantic_owner: bool,
) -> Option<DeclId> {
    let prefix = Span::new(extent.full.lo, extent.name.lo);
    let qualifier = ast
        .explicit_inst_qualifiers(d)
        .find(|&(at, _)| contains(sm, prefix, sm.expansion_loc(at)))
        .map_or_else(|| ast.decl_qualifier(d), |(_, nns)| nns);
    if let Some(qualifier) = qualifier {
        return match ast.types.nns_view(qualifier) {
            Nns::Global => Some(ast.tu),
            Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => Some(ns),
            Nns::Type { ty, .. } => ast.types.as_record(ty).or_else(|| {
                // A dependent template-id has no record type to query.
                // The linked member still records its semantic owner.
                use_semantic_owner
                    .then(|| ast.decls.get(d).ctx().filter(|&ctx| is_class(ast, ctx)))
                    .flatten()
            }),
            Nns::Identifier { .. } | Nns::Splice(_) => None,
        };
    }
    // Some dependent friends carry only the written qualifier row. A
    // template-id needs its actual type above, because its Nns row can
    // name the primary even when its written arguments select a specialization.
    match written? {
        QualLink::Global => Some(ast.tu),
        QualLink::Entry(id) => {
            let refs = &ast.written_refs;
            let row = refs.get(id);
            if row.flags & REF_DEPENDENT != 0 || refs.template_args(id).is_some() {
                return None;
            }
            let entity = ast.resolve_alias(row.entity?);
            let node = ast.decls.get(entity);
            match node.kind() {
                DeclKind::Namespace => Some(entity),
                _ => ast.types.as_record(node.ty()?),
            }
        }
        QualLink::None | QualLink::Specifier => None,
    }
}

fn is_class(ast: &Ast, d: DeclId) -> bool {
    ast.decls.record(d).is_some()
}

fn exception_operand(
    ast: &Ast,
    sm: &SourceManager,
    owner: DeclId,
    target: DeclId,
    extent: DeclExtent,
) -> Option<Span> {
    let target = ast.template_info(target).and_then(|info| info.pattern).unwrap_or(target);
    ast.decls
        .written_decl_type(owner)
        .into_iter()
        .chain(ast.decls.get(target).ty())
        .filter_map(|ty| ast.types.proto_of(ast.types.desugar_top(ty).ty()))
        .find_map(|proto| {
            let ExcSpec::NoexceptExpr { expr, .. } = ast.types.exc_spec(proto) else { return None };
            let end = sm.expansion_loc(ast.end_loc(expr));
            contains(sm, Span::new(extent.name.hi, extent.own.hi), end)
                .then(|| Span::new(ast.begin_loc(expr), end.with_offset(1)))
        })
}

/// The qualified declarator frames: each declaration extent with a
/// written qualifier.
fn qualified_frames<'a>(
    ast: &'a Ast,
    sm: &'a SourceManager,
) -> impl Iterator<Item = (Span, Frame)> + 'a {
    let refs = &ast.written_refs;
    let qualifiers: HashMap<_, _> = refs
        .iter()
        .filter_map(|(id, row)| {
            let qualifier = row.qualifier.link();
            (qualifier != QualLink::None)
                .then(|| refs.declared(id).map(|d| ((d, row.range.lo), qualifier)))
                .flatten()
        })
        .collect();
    let decls = ast.decl_extents.iter().filter(|&(d, e)| {
        // A nested namespace definition's qualifier introduces a lexical
        // opening. It does not give its members a qualified declarator.
        e.qual.is_valid() && ast.decls.get(d).kind() != DeclKind::Namespace
    });
    decls.map(move |(d, e)| {
        let qualifier = qualifiers.get(&(d, e.name.lo)).copied();
        (e.full, Frame::new(ast, sm, d, *e, qualifier))
    })
}

/// The innermost frame: the latest start, then the earliest end.
fn innermost_frame(
    frames: impl Iterator<Item = (Span, Frame)>,
    cmp: impl Fn(Loc, Loc) -> std::cmp::Ordering,
) -> Option<(Span, Frame)> {
    frames.max_by(|(a, left), (b, right)| {
        cmp(a.lo, b.lo)
            .then_with(|| cmp(b.hi, a.hi))
            // A friend specialization can give both the Friend node
            // and its target the same extent. Its declarative row
            // marks the node for this written occurrence.
            .then_with(|| left.has_declarative_row.cmp(&right.has_declarative_row))
    })
}

/// The innermost qualified frame applies only to its own header.
/// Its body retains the context recorded by its name's parser.
pub(super) fn scope_set(
    session: &RequalSession<'_, '_>,
    row: &WrittenRef,
    declared_head: Option<DeclId>,
    at: Loc,
    both_rooted: bool,
    unrooted_leaders: &[Option<Symbol>],
) -> Result<ScopeSet, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let sm = session.sm;
    let enclosing = row.enclosing.unwrap_or(ast.tu);
    if written_parameter_shadow(session, at, unrooted_leaders) {
        return Err(R::QualifierUnstable);
    }
    let frame = if at.is_file() {
        let frames = session
            .qualified_frames
            .get_or_init(|| Positions::new(sm, qualified_frames(ast, sm).collect::<Vec<_>>()));
        innermost_frame(
            frames.at(sm, at).filter(|&(_, f)| {
                !f.extent.specs_end.is_valid()
                    || is_before_in_tu(sm, at, f.extent.specs_end)
                    || contains(sm, f.extent.own, at)
            }),
            |a, b| tu_cmp(sm, a, b),
        )
    } else {
        // A name received from a macro expansion (KM-3): the frames written
        // in the same expansion, in token order.
        let frames = session.macro_frames.get_or_init(|| {
            let mut by_exp: HashMap<Loc, Vec<(Span, Frame)>> = HashMap::new();
            for (span, frame) in qualified_frames(ast, sm) {
                let exp = sm.expansion_loc(span.lo);
                if !span.lo.is_file() && exp == sm.expansion_loc(span.hi) {
                    by_exp.entry(exp).or_default().push((span, frame));
                }
            }
            by_exp
        });
        let found = frames.get(&sm.expansion_loc(at)).into_iter().flatten().copied();
        innermost_frame(
            found.filter(|&(span, f)| {
                token_contains(sm, span, at)
                    && (!f.extent.specs_end.is_valid()
                        || token_before(sm, at, f.extent.specs_end)
                        || token_contains(sm, f.extent.own, at))
            }),
            |a, b| kiln_ast::decl_order::token_cmp(sm, a, b),
        )
    };
    let Some((_, frame)) = frame else {
        if let Some(owner) = declared_head {
            if let Some(lexical) = ast.decls.lexical_ctx(owner)
                && ast.decls.get(lexical).kind().is_function()
            {
                return Ok(ScopeSet::one(lexical));
            }
            let extent =
                ast.decl_extents.rows_of(owner).find(|e| contains(sm, e.name, row.range.lo));
            return extent
                .map_or_else(
                    || ast.decls.lexical_ctx(owner).ok_or(R::NoEvidence),
                    |e| lexical_opening(session, sm.expansion_loc(e.full.lo)),
                )
                .map(ScopeSet::one);
        }
        return Ok(ScopeSet::one(enclosing));
    };
    let extent = frame.extent;
    if extent.body.is_valid()
        && (contains(sm, extent.body, at) || !at.is_file() && token_contains(sm, extent.body, at))
    {
        return Ok(ScopeSet::one(enclosing));
    }
    if !extent.name.is_valid() {
        return Err(R::NoEvidence);
    }
    let lexical = || {
        if frame.friend {
            return ast.decls.lexical_ctx(frame.owner).ok_or(R::NoEvidence);
        }
        lexical_opening(session, sm.expansion_loc(extent.full.lo))
    };
    // Rooted lookup does not need a nominated class scope. Still use
    // the written scope when checking ownership of a declarative head.
    if both_rooted && declared_head.is_some() {
        return lexical().map(ScopeSet::one);
    }
    if both_rooted && !session.opening_split {
        return Ok(ScopeSet::one(enclosing));
    }
    let nominated = || frame.nominated_scope(session, enclosing, unrooted_leaders);
    match frame.lookup_rule(ast, sm, at) {
        ScopeRule::Lexical => Ok(ScopeSet::one(lexical()?)),
        ScopeRule::Nominated => Ok(ScopeSet::one(nominated()?)),
        ScopeRule::Both => {
            let first = lexical()?;
            let second = nominated()?;
            Ok(ScopeSet { first, second: (second != first).then_some(second) })
        }
    }
}

fn scope_reaches(ast: &Ast, mut context: DeclId, target: DeclId) -> bool {
    let target = ast.first(target);
    for _ in 0..64 {
        if ast.first(context) == target {
            return true;
        }
        let Some(parent) = ast.decls.get(context).ctx() else { return false };
        context = parent;
    }
    false
}

/// Index each written parameter from its declaration locus to the end of
/// the declaration bearing its head. This includes the distinct names of
/// outer heads on an out-of-line redeclaration.
pub(super) fn written_parameter_shadow(
    session: &RequalSession<'_, '_>,
    at: Loc,
    leaders: &[Option<Symbol>],
) -> bool {
    if leaders.iter().all(Option::is_none) {
        return false;
    }
    let ast = session.ast;
    let sm = session.sm;
    let scopes = session.written_template_scopes.get_or_init(|| {
        let mut heads: Vec<_> = ast
            .templates
            .param_lists()
            .map(|head| (sm.expansion_loc(head.template_loc), head))
            .collect();
        if heads.is_empty() {
            return Positions::empty();
        }
        heads.sort_unstable_by_key(|&(at, _)| at);
        let declarations =
            Positions::new(sm, ast.decl_extents.iter().map(|(_, e)| (e.full, e.full)));
        let mut scopes = Vec::new();
        declarations.visit_innermost_sorted(sm, &heads, |_, head, owner_full| {
            for param in ast.lists.iter::<DeclId>(head.params) {
                record_view_steps(1);
                let Some(name) = ast.decls.get(param).name().as_ident() else { continue };
                let Some(extent) = ast.decl_extent(param) else { continue };
                if contains(sm, owner_full, sm.expansion_loc(extent.full.lo)) {
                    scopes.push((Span::new(extent.full.hi, owner_full.hi), name));
                }
            }
        });
        Positions::new(sm, scopes)
    });
    scopes.at(sm, at).any(|(_, name)| leaders.contains(&Some(name)))
}

fn function_parameter_shadow(ast: &Ast, decl: DeclId, leaders: &[Option<Symbol>]) -> bool {
    let function = ast.template_info(decl).and_then(|info| info.pattern).unwrap_or(decl);
    ast.decls.function(function).is_some_and(|f| {
        ast.lists.iter::<DeclId>(f.params).any(|d| {
            ast.decls.get(d).name().as_ident().is_some_and(|name| leaders.contains(&Some(name)))
        })
    })
}
