//! Class heads repeated by out-of-class member declarations (spec/ast.md
//! §18.19 "Copies of a class's head", WP-5691).
//!
//! `template <C T> void G<T>::m() {}` writes `G`'s template head again
//! ([temp.mem]/1). No substitution reads that copy, and a change of a name
//! in one of them must be made in all of them. The parser records the
//! copy's spans on the member's declaration as `Enclosing` parts, only
//! where it checked that the two heads are equivalent. This module pairs
//! them with the class's own parts:
//!
//! - the class's site names every copy, in source order;
//! - a copy names the class's declarations, not the other copies, so that
//!   all answers together stay linear in the number of members;
//! - a declaration that repeats the head and cannot be paired leaves the
//!   class's group open.
//!
//! A member whose declaration is repeated where kiln keeps no pair opens
//! the groups of that member ([`EnclosingIndex::member_open`]).

use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::{
    CoverageGap, OpenWhy, PatternPart, SelectionCoverageIndex, alias, head_of, is_template_parm,
    template_name_decl, unique_part, written_partial,
};
use crate::decl::{DeclKind, FriendKind, FriendTarget};
use crate::expr::ExprKind;
use crate::friend_form::{FriendBindingRule, FriendFormAnswer, FriendFormFlags};
use crate::ids::{ArgListId, DeclId, NnsId, TemplateNameId};
use crate::names::{DeclName, DeclNameKind};
use crate::types::{ArgView, ExcSpec, Nns, TemplateArg, TemplateName, TypeFlags, TypeView};
use crate::written_refs::{RefLookup, RegionPart, WrittenRefId, WrittenRefs};
use crate::{Ast, QualType};

/// The parts of a class that a member's declaration repeats: those of its
/// template head and a partial specialization's arguments.
const REPEATED_PARTS: [RegionPart; 4] =
    [RegionPart::NttpType, RegionPart::TtpParams, RegionPart::Constraint, RegionPart::Args];

/// A declaration that leaves a group open, and why.
type Open = (DeclId, OpenWhy);

/// One part of a class's head and the declarations that repeat it.
#[derive(Clone, Debug)]
struct RepeatedPart {
    /// The part in the first declaration of the class that records it.
    base: PatternPart,
    /// The paired copies, in source order.
    copies: Vec<PatternPart>,
    open: Option<Open>,
}

/// The repeated heads of the unit, built once in time linear in the
/// out-of-class declarations and their heads.
#[derive(Clone, Debug, Default)]
pub(super) struct EnclosingIndex {
    parts: Vec<RepeatedPart>,
    /// The class's first declaration, the kind of part and its rank among
    /// the declaration's parts of that kind.
    of_class: FxHashMap<(DeclId, RegionPart, usize), usize>,
    /// The repeating declaration and the start of its span.
    of_copy: FxHashMap<(DeclId, u32), usize>,
    /// Classes with a declaration that repeats the whole head unpaired.
    open: FxHashMap<DeclId, Open>,
    /// Partial specializations whose arguments a friend repeats, and class
    /// templates whose friend does not tell which one it means.
    open_args: FxHashMap<DeclId, Open>,
    /// Out-of-class declarations without a record of a head they repeat.
    unrecorded: Vec<DeclId>,
    /// Members that a qualified friend or the explicit specialization of a
    /// member template declares again.
    open_members: FxHashMap<DeclId, Open>,
    /// The first friend that kiln did not bind ([`Binding::Unknown`]). It can
    /// repeat any class or function of the unit.
    unit: Option<Open>,
}

/// A bound friend that repeats the declaration of a member.
#[derive(Clone, Copy)]
struct Befriended {
    fd: DeclId,
    /// The member it is bound to is written in the class that the qualifier
    /// names, so that only the members of that name in its specializations
    /// are left.
    selects: bool,
    /// The qualifier's last component is the class itself, and not a class
    /// inside it (`A<T>::N::`).
    direct: bool,
    /// It is a template, as what it repeats is then.
    template: bool,
}

/// The befriended members by the class that the qualifier names and by the
/// member's name.
type BefriendedMembers = FxHashMap<(DeclId, NameKey), Vec<Befriended>>;

/// What a friend repeats.
enum Binding {
    /// Nothing: it has no template head, no requires-clause and no type that
    /// can hold a constraint. Such types are compared after substitution.
    Nothing,
    /// The declaration it is bound to.
    Bound(DeclId),
    /// Kiln did not bind it.
    Unknown,
}

/// A member's name as a repeated declaration of it has it. The name of a
/// special member holds the type of its class, so only its kind counts.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum NameKey {
    Name(DeclName),
    Special(DeclNameKind),
}

impl NameKey {
    fn of(name: DeclName) -> Self {
        match name.kind() {
            kind @ (DeclNameKind::Constructor
            | DeclNameKind::Destructor
            | DeclNameKind::Conversion) => NameKey::Special(kind),
            _ => NameKey::Name(name),
        }
    }
}

impl EnclosingIndex {
    pub(super) fn heap_bytes(&self) -> usize {
        self.parts.capacity() * size_of::<RepeatedPart>()
            + self
                .parts
                .iter()
                .map(|p| p.copies.capacity() * size_of::<PatternPart>())
                .sum::<usize>()
            + self.of_class.capacity() * size_of::<((DeclId, RegionPart, usize), usize)>()
            + self.of_copy.capacity() * size_of::<((DeclId, u32), usize)>()
            + self.open.capacity() * size_of::<(DeclId, Open)>()
            + self.open_args.capacity() * size_of::<(DeclId, Open)>()
            + self.unrecorded.capacity() * size_of::<DeclId>()
            + self.open_members.capacity() * size_of::<(DeclId, Open)>()
    }

    /// The declarations that repeat a class head without a record of it.
    pub(super) fn unrecorded(&self) -> &[DeclId] {
        &self.unrecorded
    }

    /// Whether the unit is open because of friend `fd`.
    pub(super) fn unit_open_by(&self, fd: DeclId) -> bool {
        self.unit.is_some_and(|(by, _)| by == fd)
    }

    /// The declaration that repeats the one of `decl`'s entity without a
    /// pair: a qualified friend (`template <class T> friend auto A<T>::g(T)
    /// -> decltype(f(T()));`) or the explicit specialization of a member
    /// template (`template <> template <class U> auto A<int>::g(U) ->
    /// decltype(f(U()));`).
    pub(super) fn member_open(&self, ast: &Ast, decl: DeclId) -> Option<Open> {
        if self.open_members.is_empty() && self.unit.is_none() {
            return None;
        }
        let entity = class_entity(ast, decl);
        self.open_members.get(&entity).copied().or_else(|| {
            // No friend declares an alias, a variable or a concept.
            self.unit.filter(|_| {
                !is_type_name(ast, entity)
                    && !matches!(
                        ast.decls.get(entity).kind(),
                        DeclKind::VarTemplate | DeclKind::Var | DeclKind::Concept
                    )
            })
        })
    }

    /// The parts that repeat class part `part`; none for another part.
    pub(super) fn copies_of(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        part: &PatternPart,
    ) -> Result<&[PatternPart], Open> {
        if !REPEATED_PARTS.contains(&part.span.part) {
            return Ok(&[]);
        }
        // A member of a partial specialization writes its arguments as well.
        let of = (part.span.part == RegionPart::Args)
            .then(|| written_partial(ast, part.decl))
            .flatten()
            .unwrap_or(part.decl);
        let class = class_entity(ast, of);
        if let Some(open) = self.class_open(ast, class, part.span.part) {
            return Err(open);
        }
        let rank = head_parts(ix, part.decl, part.span.part, None)
            .iter()
            .take_while(|p| p.span.lo < part.span.lo)
            .count();
        let Some(&n) = self.of_class.get(&(class, part.span.part, rank)) else {
            return Ok(&[]);
        };
        match self.parts[n].open {
            Some(open) => Err(open),
            None => Ok(&self.parts[n].copies),
        }
    }

    /// The class's part that the `Enclosing` part `copy` repeats.
    pub(super) fn base_of(&self, ast: &Ast, copy: &PatternPart) -> Result<PatternPart, Open> {
        let Some(&n) = self.of_copy.get(&(copy.decl, copy.span.lo)) else {
            return Err((copy.decl, OpenWhy::NoRegion));
        };
        let part = &self.parts[n];
        let class = class_entity(ast, part.base.decl);
        match self.class_open(ast, class, part.base.span.part).or(part.open) {
            // The copy itself is the one that has no pair.
            Some((decl, why)) if decl == copy.decl => Err((part.base.decl, why)),
            Some(open) => Err(open),
            None => Ok(part.base),
        }
    }

    /// Why every part of `kind` of the class is open. A qualifier names a
    /// partial specialization by its primary, so a friend that repeats a
    /// class head leaves those of the partial specializations open too. It
    /// repeats their arguments only if its own are not the parameters.
    fn class_open(&self, ast: &Ast, class: DeclId, kind: RegionPart) -> Option<Open> {
        let by_primary = match kind {
            RegionPart::Args | RegionPart::EnclosingArgs => &self.open_args,
            _ => &self.open,
        };
        if self.unit.is_some() {
            return self.unit;
        }
        if self.open.is_empty() && by_primary.is_empty() {
            return None;
        }
        let of_class = [&self.open, by_primary];
        of_class.into_iter().find_map(|open| open.get(&class)).copied().or_else(|| {
            let (_, partial) = ast.partial_spec_info(class)?;
            by_primary.get(&ast.first(partial.template)).copied()
        })
    }
}

/// The entity of a template, its pattern or a partial specialization, as one
/// declaration.
fn class_entity(ast: &Ast, d: DeclId) -> DeclId {
    ast.first(ast.described_template(d).unwrap_or(d))
}

/// `decl`'s non-empty spans of `kind` (at head depth `index` when given), in
/// source order.
fn head_parts(
    ix: &SelectionCoverageIndex,
    decl: DeclId,
    kind: RegionPart,
    index: Option<u16>,
) -> Vec<PatternPart> {
    let mut out: Vec<PatternPart> = ix
        .parts_of(decl)
        .iter()
        .copied()
        .filter(|p| p.span.part == kind && index.is_none_or(|i| p.span.index == i))
        .collect();
    out.sort_unstable_by_key(|p| (p.span.lo, p.span.hi));
    out
}

fn is_friend(ast: &Ast, d: DeclId) -> bool {
    let pattern = ast.template_info(d).and_then(|i| i.pattern).unwrap_or(d);
    [d, pattern].iter().any(|&d| ast.decls.get(d).misc().friend() != FriendKind::None)
}

/// The classes around `d` with a template head of their own, innermost
/// first, each with that head's depth.
fn enclosing_heads(ast: &Ast, d: DeclId) -> Vec<(DeclId, u16)> {
    let mut out = Vec::new();
    let mut ctx = ast.decls.get(d).ctx();
    while let Some(c) = ctx.filter(|&c| ast.decls.record(c).is_some()) {
        let head = head_of(ast, c).or_else(|| head_of(ast, ast.latest(c)));
        if let Some(depth) = head.and_then(|h| {
            let first = ast.lists.iter::<DeclId>(ast.templates.param_list(h).params).next()?;
            Some(ast.template_parm(first)?.depth)
        }) {
            out.push((class_entity(ast, c), depth));
        }
        ctx = ast.decls.get(c).ctx();
    }
    out
}

/// The class around `d`.
fn parent_class(ast: &Ast, d: DeclId) -> Option<DeclId> {
    ast.decls.get(d).ctx().filter(|&c| ast.decls.record(c).is_some())
}

/// The partial specializations around `d` of which `d`, or a declaration around
/// it, is a member defined outside the class, each with that definition.
fn defined_outside(ast: &Ast, d: DeclId) -> Vec<(DeclId, DeclId)> {
    let mut out = Vec::new();
    let mut by = None;
    let mut cur = Some(d);
    while let Some(d) = cur {
        if by.is_some() && ast.partial_spec_info(d).is_some() {
            out.extend(by.map(|by| (by, class_entity(ast, d))));
        }
        let member = class_pattern(ast, d);
        // The qualifier of a friend names another class than the one around it.
        if is_friend(ast, d) {
            cur = ast.decls.lexical_ctx(member);
            continue;
        }
        if ast.decl_qualifier(member).or(ast.decl_qualifier(d)).is_some() {
            by = Some(d);
        }
        cur = ast.decls.get(member).ctx();
    }
    out
}

/// The template of which class `c` is a partial or explicit specialization.
fn specialized_template(ast: &Ast, c: DeclId) -> Option<DeclId> {
    let partial = ast.partial_spec_info(c).map(|(_, info)| info.template);
    partial.or_else(|| ast.spec_info(c).map(|(_, info)| info.template)).map(|t| ast.first(t))
}

/// The class templates the components of qualifier `cur` name.
fn qualifier_classes(ast: &Ast, mut cur: Option<NnsId>) -> Vec<DeclId> {
    let mut out = Vec::new();
    while let Some(id) = cur {
        cur = match ast.types.nns_view(id) {
            Nns::Type { prefix, ty, .. } => {
                let mut view = ast.types.view(ty.ty());
                if let TypeView::Elaborated { named, .. } = view {
                    view = ast.types.view(named.ty());
                }
                if let TypeView::TemplateSpecialization { name, .. } = view {
                    out.extend(template_name_decl(ast, name));
                }
                prefix
            }
            Nns::Namespace { prefix, .. }
            | Nns::NamespaceAlias { prefix, .. }
            | Nns::Identifier { prefix, .. } => prefix,
            Nns::Global | Nns::Splice(_) => None,
        };
    }
    out
}

/// What `qualifier` names with other arguments than distinct template
/// parameters: the partial specialization that has these arguments, else the
/// class template.
fn named_with_arguments(ast: &Ast, qualifier: Option<NnsId>) -> Vec<DeclId> {
    let mut out = Vec::new();
    let mut cur = qualifier;
    while let Some(id) = cur {
        cur = match ast.types.nns_view(id) {
            Nns::Type { prefix, ty, .. } => {
                let mut view = ast.types.view(ty.ty());
                if let TypeView::Elaborated { named, .. } = view {
                    view = ast.types.view(named.ty());
                }
                if let TypeView::TemplateSpecialization { name, args, .. } = view
                    && !distinct_parameters(ast, args)
                {
                    out.extend(template_name_decl(ast, name).map(|t| {
                        let t = WrittenRefs::subst_written_decl(ast, t);
                        let canonical = ast.types.canonical_args(args);
                        ast.templates
                            .partials_of(ast.first(t))
                            .iter()
                            .filter_map(|&i| ast.templates.partial(i))
                            .find(|p| p.canonical == canonical)
                            .map_or(class_entity(ast, t), |p| class_entity(ast, p.partial))
                    }));
                }
                prefix
            }
            Nns::Namespace { prefix, .. }
            | Nns::NamespaceAlias { prefix, .. }
            | Nns::Identifier { prefix, .. } => prefix,
            Nns::Global | Nns::Splice(_) => None,
        };
    }
    out
}

/// Depth and index of the template parameter that `arg`, or its pattern, is.
fn parameter(ast: &Ast, arg: TemplateArg) -> Option<(u32, u32)> {
    match arg.view() {
        ArgView::Type(ty) => {
            let mut view = ast.types.canonical_view(ty);
            if let TypeView::PackExpansion { pattern, .. } = view {
                view = ast.types.canonical_view(pattern);
            }
            match view {
                TypeView::CanonTemplateTypeParm { depth, index, .. } => Some((depth, index)),
                _ => None,
            }
        }
        ArgView::Template(name) | ArgView::TemplateExpansion { name, .. } => {
            match ast.types.template_name_view(name) {
                TemplateName::TemplateTemplateParm { depth, index, .. }
                | TemplateName::CanonTemplateTemplateParm { depth, index, .. } => {
                    Some((depth, index))
                }
                _ => None,
            }
        }
        ArgView::Expr { mut expr, .. } => {
            if ast.exprs.get(expr).kind() == ExprKind::PackExpansionExpr {
                expr = ast.exprs.first_child(expr, &ast.lists)?;
            }
            if ast.exprs.get(expr).kind() != ExprKind::DeclRefExpr {
                return None;
            }
            let parm = ast.template_parm(ast.exprs.decl(expr))?;
            Some((u32::from(parm.depth), u32::from(parm.index)))
        }
        _ => None,
    }
}

/// Whether the arguments `args` are template parameters or their
/// expansions, each another one.
fn distinct_parameters(ast: &Ast, args: ArgListId) -> bool {
    let mut seen = Vec::new();
    ast.types.args(args).iter().all(|&arg| {
        let Some(at) = parameter(ast, arg).filter(|at| !seen.contains(at)) else { return false };
        seen.push(at);
        true
    })
}

/// The template of class `c` if it has one, else the class.
fn template_or_class(ast: &Ast, c: DeclId) -> DeclId {
    specialized_template(ast, c).unwrap_or_else(|| class_entity(ast, c))
}

/// The template heads of classes around `d` that friend `fd` has to write:
/// those that its own class is not in.
fn foreign_heads(ast: &Ast, fd: DeclId, d: DeclId) -> usize {
    let around: Vec<DeclId> = enclosing_heads(ast, fd).into_iter().map(|(c, _)| c).collect();
    enclosing_heads(ast, d).iter().filter(|(c, _)| !around.contains(c)).count()
}

/// Whether `qualifier` shows that it writes no template parameter but those
/// of the classes around friend `fd`.
fn writes_outer_parameters(ast: &Ast, fd: DeclId, qualifier: Option<NnsId>) -> bool {
    let around = enclosing_heads(ast, fd).iter().map(|&(_, depth)| depth + 1).max().unwrap_or(0);
    let outer = |arg: TemplateArg| {
        !ast.types.arg_flags(arg).intersects(TypeFlags::DEPENDENT)
            || parameter(ast, arg).is_some_and(|(depth, _)| depth < u32::from(around))
    };
    let mut cur = qualifier;
    while let Some(id) = cur {
        cur = match ast.types.nns_view(id) {
            Nns::Type { prefix, ty, .. } => {
                let mut view = ast.types.view(ty.ty());
                if let TypeView::Elaborated { named, .. } = view {
                    view = ast.types.view(named.ty());
                }
                let shown = match view {
                    TypeView::TemplateSpecialization { args, alias: false, .. } => {
                        ast.types.args(args).iter().all(|&arg| outer(arg))
                    }
                    // A member's name: its class is in the prefix.
                    TypeView::Record(_)
                    | TypeView::InjectedClassName { .. }
                    | TypeView::Typedef { .. } => true,
                    TypeView::DependentName { nns, .. } => {
                        writes_outer_parameters(ast, fd, Some(nns))
                    }
                    _ => outer(TemplateArg::ty(ty)),
                };
                if !shown {
                    return false;
                }
                prefix
            }
            Nns::Identifier { prefix, .. } => prefix,
            Nns::Namespace { .. } | Nns::NamespaceAlias { .. } | Nns::Global => None,
            Nns::Splice(_) => return false,
        };
    }
    true
}

/// Whether friend `fd` may have a template head that its record lacks: the
/// head of a class that its qualifier names. The friend of an instance needs
/// none.
pub(super) fn friend_head_lost(ast: &Ast, fd: DeclId) -> bool {
    let named = match ast.decls.friend_target(fd) {
        FriendTarget::Decl(t) => Some(t),
        FriendTarget::Type { ty, .. } => ast.types.as_record(ty),
    };
    named.is_some_and(|d| {
        let own = usize::from(is_template(ast, class_entity(ast, d)));
        let wanted = foreign_heads(ast, fd, d);
        let qualifier = match ast.friend_form(fd) {
            FriendFormAnswer::Row(v) => v.form().qualifier,
            FriendFormAnswer::NotCarried | FriendFormAnswer::None => None,
        };
        wanted > 0
            && ast.friend_own_heads(fd).len() < wanted + own
            && !writes_outer_parameters(ast, fd, qualifier.or(ast.decl_qualifier(fd)))
    })
}

/// Whether neither class `c` nor a class around it is a template, a
/// specialization or an instance, or is local to a function.
fn outside_templates(ast: &Ast, c: DeclId) -> bool {
    let mut around = Some(c);
    while let Some(d) = around {
        match ast.decls.get(d).kind() {
            DeclKind::TranslationUnit | DeclKind::Namespace => return true,
            _ if ast.decls.record(d).is_none() => return false,
            _ => {}
        }
        if specialized_template(ast, d).is_some() || is_template(ast, class_entity(ast, d)) {
            return false;
        }
        around = ast.decls.get(d).ctx();
    }
    true
}

/// Whether qualifier `id` of friend `fd` is a type name that stands for
/// class `c`, and `c` has no head and no arguments that the name could hide:
///
/// ```cpp
/// template <class R> class promise {
///   typedef Base::State S;
///   template <class, class> friend struct S::Setter;
/// };
/// ```
///
/// The name has to be a member of a class that the friend is written in. One
/// that a base class or a namespace declares, or a using-declaration brings,
/// is not followed.
fn stands_for_class(ast: &Ast, fd: DeclId, id: NnsId, c: DeclId) -> bool {
    let Nns::Type { prefix: None, ty, .. } = ast.types.nns_view(id) else { return false };
    let mut view = ast.types.view(ty.ty());
    if let TypeView::Elaborated { named, nns: None, .. } = view {
        view = ast.types.view(named.ty());
    }
    let TypeView::Typedef { decl, underlying } = view else { return false };
    let written = |c: DeclId| class_entity(ast, WrittenRefs::subst_written_decl(ast, c));
    let Some(of) = parent_class(ast, decl).map(written) else { return false };
    let mut around = parent_class(ast, fd);
    while around.is_some_and(|a| written(a) != of) {
        around = around.and_then(|a| parent_class(ast, a));
    }
    around.is_some()
        && ast.types.as_record(underlying).is_some_and(|r| ast.first(r) == ast.first(c))
        && outside_templates(ast, c)
}

/// Whether `ty`, as written, is made only of kinds that hold no expression
/// and no constraint. A type name is a name.
fn is_plain_type(ast: &Ast, ty: QualType) -> bool {
    match ast.types.view(ty.ty()) {
        TypeView::Builtin(_)
        | TypeView::Record(_)
        | TypeView::Enum(_)
        | TypeView::TemplateTypeParm(_)
        | TypeView::CanonTemplateTypeParm { .. }
        | TypeView::SubstTemplateTypeParm { .. }
        | TypeView::InjectedClassName { .. }
        | TypeView::Typedef { .. }
        | TypeView::Using { .. } => true,
        TypeView::Pointer(t)
        | TypeView::LValueRef(t)
        | TypeView::RValueRef(t)
        | TypeView::Paren(t)
        | TypeView::PackExpansion { pattern: t, .. } => is_plain_type(ast, t),
        TypeView::Elaborated { nns, named, .. } => {
            is_plain_type(ast, named) && nns.is_none_or(|n| is_plain_qualifier(ast, n))
        }
        TypeView::DependentName { nns, .. } => is_plain_qualifier(ast, nns),
        TypeView::TemplateSpecialization { name, args, .. } => {
            is_plain_template_name(ast, name)
                && ast.types.args(args).iter().all(|arg| match arg.view() {
                    ArgView::Type(t) => is_plain_type(ast, t),
                    ArgView::Template(name) => is_plain_template_name(ast, name),
                    ArgView::Value { .. } => true,
                    _ => false,
                })
        }
        TypeView::Function(proto) => {
            matches!(
                ast.types.exc_spec(&proto),
                ExcSpec::None | ExcSpec::BasicNoexcept | ExcSpec::Nothrow
            ) && is_plain_type(ast, proto.ret())
                && ast.types.params(&proto).iter().all(|&t| is_plain_type(ast, t))
        }
        _ => false,
    }
}

/// [`is_plain_type`] for each type in a template name's qualifier.
fn is_plain_template_name(ast: &Ast, name: TemplateNameId) -> bool {
    match ast.types.template_name_view(name) {
        TemplateName::Template(_) => true,
        TemplateName::Qualified { nns, underlying, .. } => {
            is_plain_qualifier(ast, nns) && is_plain_template_name(ast, underlying)
        }
        TemplateName::DependentIdentifier { nns, .. } => is_plain_qualifier(ast, nns),
        _ => false,
    }
}

/// [`is_plain_type`] for each type in a qualifier.
fn is_plain_qualifier(ast: &Ast, qualifier: NnsId) -> bool {
    let mut cur = Some(qualifier);
    while let Some(id) = cur {
        cur = match ast.types.nns_view(id) {
            Nns::Type { prefix, ty, .. } if is_plain_type(ast, ty) => prefix,
            Nns::Identifier { prefix, .. } => prefix,
            Nns::Namespace { .. } | Nns::NamespaceAlias { .. } | Nns::Global => None,
            Nns::Type { .. } | Nns::Splice(_) => return false,
        };
    }
    true
}

/// Whether nothing that friend `fd` writes can hold a constraint or an
/// expression: neither its qualifier nor a function's type.
fn writes_plain_types(ast: &Ast, fd: DeclId, qualifier: Option<NnsId>) -> bool {
    let Some(qualifier) = qualifier else { return true };
    let FriendTarget::Decl(t) = ast.decls.friend_target(fd) else {
        return is_plain_qualifier(ast, qualifier);
    };
    // The type holds the deduced one, whatever the placeholder was.
    let deduced =
        ast.redecls_of(t).any(|r| ast.decls.function(r).is_some_and(|f| f.spec.return_deduced()));
    let function = ast.decls.get(t).ty();
    !deduced && is_plain_qualifier(ast, qualifier) && function.is_none_or(|t| is_plain_type(ast, t))
}

/// Whether each class of `qualifier` is written by its own name (a class
/// template's with arguments) and is the class around `member` at its place.
/// An alias template, `decltype` and a class that is known only at
/// instantiation are not, and neither is a class that inherits the member. Of
/// the type names only those of [`stands_for_class`] count.
fn names_each_class(ast: &Ast, fd: DeclId, qualifier: NnsId, member: DeclId) -> bool {
    let mut class = parent_class(ast, member);
    let mut cur = Some(qualifier);
    while let Some(id) = cur {
        if class.is_some_and(|c| stands_for_class(ast, fd, id, c)) {
            // The type name writes the classes around its class as well.
            return true;
        }
        let (prefix, same) = match ast.types.nns_view(id) {
            Nns::Namespace { .. } | Nns::NamespaceAlias { .. } | Nns::Global => {
                return class.is_none();
            }
            Nns::Splice(_) => return false,
            Nns::Identifier { prefix, name } => {
                (prefix, class.is_some_and(|c| ast.decls.get(c).name().as_ident() == Some(name)))
            }
            Nns::Type { prefix, ty, .. } => {
                let mut view = ast.types.view(ty.ty());
                if let TypeView::Elaborated { named, .. } = view {
                    view = ast.types.view(named.ty());
                }
                let same = class.is_some_and(|c| match view {
                    TypeView::TemplateSpecialization { name, alias: false, .. } => {
                        template_name_decl(ast, name) == Some(template_or_class(ast, c))
                    }
                    TypeView::Record(r) => ast.first(r) == ast.first(c),
                    _ => false,
                });
                (prefix, same)
            }
        };
        if !same {
            return false;
        }
        class = class.and_then(|c| parent_class(ast, c));
        cur = prefix;
    }
    true
}

/// The declaration that a template describes, else `d`.
fn class_pattern(ast: &Ast, d: DeclId) -> DeclId {
    ast.template_info(d).and_then(|i| i.pattern).unwrap_or(d)
}

/// Whether `d` declares a name for a type.
fn is_type_name(ast: &Ast, d: DeclId) -> bool {
    matches!(
        ast.decls.get(class_entity(ast, d)).kind(),
        DeclKind::Typedef | DeclKind::TypeAlias | DeclKind::TypeAliasTemplate
    )
}

/// Whether a written name of `d` can stand for a type that the name does not
/// show: a type name, or a template with default arguments.
fn names_a_type(ast: &Ast, d: DeclId) -> bool {
    is_type_name(ast, d) || is_template(ast, d) || ast.template_info(d).is_some()
}

/// Whether `name` stands for a type that names `template`: through the names
/// in its declaration or its default arguments. A dependent type name without
/// a record of these can be any type.
fn reaches(
    ast: &Ast,
    stands_for: &FxHashMap<DeclId, Vec<DeclId>>,
    name: DeclId,
    template: DeclId,
) -> bool {
    let mut seen = FxHashSet::default();
    let mut left = vec![name];
    while let Some(d) = left.pop() {
        if d == template {
            return true;
        }
        if !seen.insert(d) {
            continue;
        }
        match stands_for.get(&d) {
            Some(names) => left.extend(names),
            None if is_type_name(ast, d) => {
                let ty = ast.decls.typedef(class_pattern(ast, d)).map(|t| t.underlying);
                if ty.is_none_or(|ty| ast.types.is_dependent(ty)) {
                    return true;
                }
            }
            None => {}
        }
    }
    false
}

/// Whether `d` is a template of its own.
fn is_template(ast: &Ast, d: DeclId) -> bool {
    matches!(
        ast.decls.get(d).kind(),
        DeclKind::ClassTemplate | DeclKind::FunctionTemplate | DeclKind::VarTemplate
    )
}

impl WrittenRefs {
    /// Pairs the class heads that out-of-class declarations repeat. `ix`
    /// has the parts, the names and the `requires`-expression marks.
    pub(super) fn enclosing_index(&self, ast: &Ast, ix: &SelectionCoverageIndex) -> EnclosingIndex {
        let mut out = EnclosingIndex::default();
        let repeats = |d: DeclId| self.subst_region_spans(d).iter().any(|s| s.part.is_enclosing());
        let mut decls: Vec<DeclId> = ast
            .decls
            .cold
            .lexical_ctx
            .iter()
            .map(|(d, _)| d)
            .chain(self.subst_regions().map(|(d, _)| d).filter(|&d| repeats(d)))
            .map(|d| ast.described_template(d).unwrap_or(d))
            .filter(|&d| !is_template_parm(ast, d) && Self::subst_written_decl(ast, d) == d)
            .collect();
        decls.sort_unstable();
        decls.dedup();
        let mut specialized: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
        for d in decls {
            // A qualified friend is found by its `Friend` declaration.
            if is_friend(ast, d) {
                continue;
            }
            let heads = enclosing_heads(ast, d);
            // `template <> template <class U> void A<int>::g(U) {}`: its
            // first declaration was instantiated from the written member,
            // but does not name it any more.
            if let Some(class) = parent_class(ast, d)
                && (ast.template_info(d).is_some() || !heads.is_empty())
            {
                let written = Self::subst_written_decl(ast, class);
                if written != class {
                    specialized.entry(class_entity(ast, written)).or_default().push(d);
                }
            }
            for (class, depth) in heads {
                self.pair_head(ast, ix, &mut out, (d, class, depth));
            }
        }
        for part in &mut out.parts {
            part.copies.sort_unstable_by_key(|p| (p.span.lo, p.decl));
        }
        self.open_specialized_members(ast, &specialized, &mut out);
        self.open_befriended(ast, &mut out);
        self.open_spelled_arguments(ast, ix, &mut out);
        out
    }

    /// Pairs the head of `class` that `d` repeats at template depth `depth`,
    /// and the arguments of a partial specialization.
    fn pair_head(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        out: &mut EnclosingIndex,
        (d, class, depth): (DeclId, DeclId, u16),
    ) {
        let written = Self::subst_written_decl(ast, class);
        let head_of_kind = |decl, kind| head_parts(ix, decl, kind, None);
        let base = Self::writing_decls(ast, written)
            .find(|&r| REPEATED_PARTS.iter().any(|&kind| !head_of_kind(r, kind).is_empty()));
        // The arguments that a function or a variable of the partial
        // specialization writes are its own part (`member_args`).
        let own_args = ast.partial_spec_info(d).is_none()
            && written_partial(ast, d).is_some_and(|c| class_entity(ast, c) == class)
            && [Some(d), ast.template_info(d).and_then(|i| i.pattern)]
                .into_iter()
                .flatten()
                .any(|d| !head_of_kind(d, RegionPart::Args).is_empty());
        for kind in REPEATED_PARTS {
            if kind == RegionPart::Args && own_args {
                continue;
            }
            let copy_kind = kind.repeated().expect("a part of a template head");
            let copies = head_parts(ix, d, copy_kind, Some(depth));
            let parts = base.map_or_else(Vec::new, |b| head_of_kind(b, kind));
            // The head of a specialized member template (`template <>
            // template <class U, typename U::x V> struct G<int>::I`) has no
            // parts, so a member that repeats it has nothing to pair with. A
            // member of `G<int>::I` without that specialization is an error,
            // and only error recovery gets here with a class that is not
            // `written`.
            let same_class = written == class;
            if !same_class || copies.len() != parts.len() {
                let same_run = |p: RegionPart| {
                    p.is_enclosing()
                        && (p == RegionPart::EnclosingArgs) == (kind == RegionPart::Args)
                };
                let lost = !self.subst_region_spans(d).iter().any(|s| same_run(s.part));
                let why = if !same_class || lost || parts.is_empty() {
                    OpenWhy::NoRegion
                } else {
                    OpenWhy::Shape
                };
                if !parts.is_empty() {
                    out.open.entry(class_entity(ast, written)).or_insert((d, why));
                    if same_class && lost && out.unrecorded.last() != Some(&d) {
                        out.unrecorded.push(d);
                    }
                }
                for copy in copies {
                    out.of_copy.insert((d, copy.span.lo), out.parts.len());
                    let open = Some((class, why));
                    out.parts.push(RepeatedPart { base: copy, copies: Vec::new(), open });
                }
                continue;
            }
            for (rank, (copy, base)) in copies.into_iter().zip(parts).enumerate() {
                let n = *out.of_class.entry((class, kind, rank)).or_insert_with(|| {
                    out.parts.push(RepeatedPart { base, copies: Vec::new(), open: None });
                    out.parts.len() - 1
                });
                out.of_copy.insert((d, copy.span.lo), n);
                let paired = if alias::opaque_lists_match(self, ix, base.span, copy.span) {
                    match self.parts_align(ast, ix, base.span, copy.span) {
                        Ok(true) => Ok(()),
                        Ok(false) => Err(OpenWhy::Shape),
                        Err(at) => Err(OpenWhy::Found { at }),
                    }
                } else {
                    Err(OpenWhy::NotEquivalent)
                };
                match paired {
                    Ok(()) => out.parts[n].copies.push(copy),
                    Err(why) => {
                        out.parts[n].open.get_or_insert((d, why));
                    }
                }
            }
        }
    }

    /// `template <C T> friend void G<T>::m();` repeats `G`'s head and the
    /// declaration of `m`, and its sites are not covered
    /// (`FriendTemplateDecl`): the groups of both are open. So are those of
    /// the entity that any other friend with a template head is bound to,
    /// however its name is qualified.
    fn open_befriended(&self, ast: &Ast, out: &mut EnclosingIndex) {
        let mut befriended = BefriendedMembers::default();
        let mut friends: Vec<DeclId> = ast
            .decls
            .friend_forms()
            .map(|(fd, _)| fd)
            .chain(ast.decls.cold.friend_form.iter().map(|(fd, _)| fd))
            .chain(ast.decls.cold.friend_bindings.iter().map(|(fd, _)| fd))
            .chain(ast.decls.cold.decl_qualifier.iter().map(|(fd, _)| fd))
            .filter(|&fd| ast.decls.get(fd).kind() == DeclKind::Friend)
            .collect();
        friends.sort_unstable();
        friends.dedup();
        for fd in friends {
            Self::open_befriended_by(ast, fd, &mut befriended, out);
        }
        self.open_befriended_members(ast, &befriended, out);
    }

    /// What friend `fd` with qualifier `written` repeats. It is bound if kiln
    /// recorded the declaration that it declares again and its qualifier
    /// writes each class around that declaration by the class's own name.
    /// Every other friend that writes a template head, a requires-clause or a
    /// type that can hold a constraint can repeat any class or function.
    fn friend_repeats(ast: &Ast, fd: DeclId, written: Option<NnsId>) -> Binding {
        let binding = ast.decls.cold.friend_bindings.get(fd);
        // A friend that introduces its entity repeats nothing.
        if binding.is_some_and(|b| b.introduces) {
            return Binding::Nothing;
        }
        let every_or_requires = match ast.friend_form(fd) {
            FriendFormAnswer::Row(v) => {
                let row = v.form();
                row.flags.contains(FriendFormFlags::EVERY_SPEC) || row.requires.is_some()
            }
            FriendFormAnswer::NotCarried => return Binding::Unknown,
            FriendFormAnswer::None => false,
        };
        let lost = friend_head_lost(ast, fd);
        let repeats = every_or_requires || lost;
        if !repeats && ast.friend_own_heads(fd).is_empty() && writes_plain_types(ast, fd, written) {
            return Binding::Nothing;
        }
        match (binding.and_then(|b| b.bound), written) {
            // The function or class is declared later: a friend of an
            // instance is one of its declarations.
            (None, None)
                if binding.is_some_and(|b| b.rule == FriendBindingRule::InnermostNamespace) =>
            {
                Binding::Nothing
            }
            (Some(b), None) if !lost => Binding::Bound(b),
            (Some(b), Some(q)) if !lost && names_each_class(ast, fd, q, class_entity(ast, b)) => {
                Binding::Bound(b)
            }
            _ => Binding::Unknown,
        }
    }

    /// Opens what friend `fd` is bound to, or the unit
    /// ([`Self::friend_repeats`]), and adds to `befriended` the members that
    /// only its qualifier and its name tell.
    fn open_befriended_by(
        ast: &Ast,
        fd: DeclId,
        befriended: &mut BefriendedMembers,
        out: &mut EnclosingIndex,
    ) {
        let target = match ast.decls.friend_target(fd) {
            FriendTarget::Decl(t) => Some(t),
            FriendTarget::Type { .. } => None,
        };
        let row = match ast.friend_form(fd) {
            FriendFormAnswer::Row(v) => Some(v.form()),
            FriendFormAnswer::NotCarried | FriendFormAnswer::None => None,
        };
        let qualifiers = [
            row.and_then(|r| r.qualifier),
            ast.decl_qualifier(fd),
            target.and_then(|t| ast.decl_qualifier(t)),
        ];
        let written = qualifiers.into_iter().flatten().next();
        let bound = match Self::friend_repeats(ast, fd, written) {
            Binding::Nothing => return,
            Binding::Bound(bound) => bound,
            Binding::Unknown => {
                out.unit.get_or_insert((fd, OpenWhy::NoRegion));
                return;
            }
        };
        let mut classes = Vec::new();
        for qualifier in qualifiers {
            classes.extend(qualifier_classes(ast, qualifier));
            if row.is_some_and(|r| r.flags.contains(FriendFormFlags::EVERY_SPEC)) {
                for class in named_with_arguments(ast, qualifier) {
                    out.open_args.entry(class).or_insert((fd, OpenWhy::NoRegion));
                }
            }
        }
        let member = class_entity(ast, bound);
        let source = class_entity(ast, Self::subst_written_decl(ast, bound));
        // A friend written among the entity's declarations is paired with
        // them, or leaves their group open, as any other of them.
        let listed = target
            .map(|t| ast.described_template(t).unwrap_or(t))
            .is_some_and(|t| t != member && Self::writing_decls(ast, member).any(|r| r == t));
        for d in [member, source].into_iter().filter(|_| !listed) {
            out.open_members.entry(d).or_insert((fd, OpenWhy::NoRegion));
        }
        // `friend void A<int>::g(U);` selects the instance's member, which
        // does not say which of the written ones of that name. The members of
        // that name in the specializations of the class are left either way.
        if written.is_some()
            && let Some(class) = parent_class(ast, member)
        {
            let of = Self::subst_written_decl(ast, class);
            let named = template_or_class(ast, of);
            let name = NameKey::of(ast.decls.get(member).name());
            let f = Befriended {
                fd,
                selects: of == class,
                direct: true,
                template: is_template(ast, source),
            };
            befriended.entry((named, name)).or_default().push(f);
            // `A<T>::N::g` is also a member of the specializations of `A`.
            let outer = classes.iter().map(|&c| class_entity(ast, c)).filter(|&c| c != named);
            for class in outer {
                let f = Befriended { direct: false, ..f };
                befriended.entry((class, name)).or_default().push(f);
            }
        }
        if let Some(t) = target {
            classes.extend(enclosing_heads(ast, t).into_iter().map(|(class, _)| class));
        }
        for class in classes {
            let class = class_entity(ast, Self::subst_written_decl(ast, class));
            out.open.entry(class).or_insert((fd, OpenWhy::NoRegion));
        }
    }

    /// Opens the members of written classes that a declaration of an
    /// instance's member repeats (`specialized`, by the written class). The
    /// instance's member has the name and the position of the written one; if
    /// no position agrees, every member of that name is open.
    fn open_specialized_members(
        &self,
        ast: &Ast,
        specialized: &FxHashMap<DeclId, Vec<DeclId>>,
        out: &mut EnclosingIndex,
    ) {
        // By the class, the name and the position, so that one pass over the
        // members is enough for any number of specializations.
        let mut at: FxHashMap<(DeclId, NameKey, Loc), (DeclId, bool)> = FxHashMap::default();
        for (&class, list) in specialized {
            for &by in list {
                let first = ast.decls.get(ast.first(by));
                at.entry((class, NameKey::of(first.name()), first.loc())).or_insert((by, false));
            }
        }
        if at.is_empty() {
            return;
        }
        let members = || {
            self.subst_regions().filter_map(|(d, _)| {
                let member = class_entity(ast, d);
                let class = class_entity(ast, parent_class(ast, member)?);
                Some((member, class, NameKey::of(ast.decls.get(member).name())))
            })
        };
        for (member, class, name) in members() {
            if let Some((by, found)) = at.get_mut(&(class, name, ast.decls.get(member).loc())) {
                *found = true;
                out.open_members.entry(member).or_insert((*by, OpenWhy::NoRegion));
            }
        }
        // The first declaration of a name is the one reported, whatever the
        // order of the map.
        let mut by_name: FxHashMap<(DeclId, NameKey), DeclId> = FxHashMap::default();
        for (&(class, name, _), &(by, _)) in at.iter().filter(|(_, (_, found))| !found) {
            by_name.entry((class, name)).and_modify(|d| *d = by.min(*d)).or_insert(by);
        }
        if by_name.is_empty() {
            return;
        }
        for (member, class, name) in members() {
            if let Some(&by) = by_name.get(&(class, name)) {
                out.open_members.entry(member).or_insert((by, OpenWhy::NoRegion));
            }
        }
    }

    /// Opens the members that `befriended` declares again besides the one that
    /// each friend is bound to: the members of that name in the
    /// specializations of the class, and all of that name where the friend is
    /// bound to a member of an instance.
    fn open_befriended_members(
        &self,
        ast: &Ast,
        befriended: &BefriendedMembers,
        out: &mut EnclosingIndex,
    ) {
        if befriended.is_empty() {
            return;
        }
        for (d, _) in self.subst_regions() {
            let member = class_entity(ast, d);
            let name = NameKey::of(ast.decls.get(member).name());
            let template = is_template(ast, member);
            let mut specialized = false;
            let mut direct = true;
            let mut class = parent_class(ast, member);
            while let Some(c) = class {
                specialized |= specialized_template(ast, c).is_some();
                let list = befriended.get(&(template_or_class(ast, c), name)).into_iter().flatten();
                for f in list {
                    if f.direct == direct && f.template == template && (specialized || !f.selects) {
                        out.open_members.entry(member).or_insert((f.fd, OpenWhy::NoRegion));
                    }
                }
                direct = false;
                class = parent_class(ast, c);
            }
        }
    }

    /// Opens the arguments of a partial specialization that the declared type
    /// of a member spells again, or a name in it that stands for a type with
    /// them:
    ///
    /// ```cpp
    /// template <class T> typename A<T, P<T>>::type A<T, P<T>>::f() {}
    /// ```
    ///
    /// Kiln has no pair for that place. A declaration names the template once
    /// in its qualifier, if it has one, and by the injected name otherwise, so
    /// any further name of the template is such a place.
    ///
    /// What a definition outside the class writes once, such as a body, is a
    /// place too if it names the template:
    ///
    /// ```cpp
    /// template <class T> void A<T, P<T>>::f() { A<T, P<T>>::type x; }
    /// ```
    ///
    /// The name means the specialization only while its arguments are the same.
    /// Any name of the template counts, whatever its arguments are.
    fn open_spelled_arguments(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        out: &mut EnclosingIndex,
    ) {
        let mut templates: FxHashSet<DeclId> = FxHashSet::default();
        for (&d, parts) in &ix.parts {
            if let Some((_, partial)) = ast.partial_spec_info(d)
                && parts.iter().any(|p| p.span.part == RegionPart::Args)
            {
                templates.insert(ast.first(partial.template));
            }
        }
        if templates.is_empty() {
            return;
        }
        // The templates and type names that a type name's declaration, or the
        // default arguments of a template, write.
        let mut stands_for: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
        // The same for each declaration of a member of a partial
        // specialization, with that specialization.
        let mut members: FxHashMap<(DeclId, DeclId), Vec<DeclId>> = FxHashMap::default();
        // The same for what is written once in a definition outside the class.
        let mut once: FxHashMap<(DeclId, DeclId), FxHashSet<DeclId>> = FxHashMap::default();
        let mut outside: FxHashMap<DeclId, Vec<(DeclId, DeclId)>> = FxHashMap::default();
        for (id, entry) in self.iter() {
            let Some(owner) = self.site_owner(ast, id) else { continue };
            let part = self.pattern_part_of(ix, id).map(|p| p.span.part);
            let named = entry
                .entity
                .filter(|_| entry.how != RefLookup::Injected)
                .map(|e| template_or_class(ast, e))
                .filter(|&e| names_a_type(ast, e));
            if is_type_name(ast, owner) || part == Some(RegionPart::DefaultArg) {
                stands_for.entry(class_entity(ast, owner)).or_default().extend(named);
            }
            let Some(named) = named else { continue };
            if part.is_some_and(|p| p == RegionPart::Args || p.is_enclosing()) {
                continue;
            }
            // A definition that is the only declaration still has a qualifier.
            let qualified =
                ast.decl_qualifier(class_pattern(ast, owner)).or(ast.decl_qualifier(owner));
            if part.is_some_and(unique_part) || qualified.is_none() && !Self::redeclared(ast, owner)
            {
                for &mut by in outside.entry(owner).or_insert_with(|| defined_outside(ast, owner)) {
                    once.entry(by).or_default().insert(named);
                }
                continue;
            }
            if is_friend(ast, owner) {
                continue;
            }
            let mut class = parent_class(ast, class_pattern(ast, owner));
            while let Some(c) = class {
                if ast.partial_spec_info(c).is_some() {
                    members.entry((owner, class_entity(ast, c))).or_default().push(named);
                }
                class = parent_class(ast, c);
            }
        }
        let mut open = |d: DeclId, partial| {
            let open = out.open_args.entry(partial).or_insert((d, OpenWhy::NoRegion));
            *open = if d < open.0 { (d, OpenWhy::NoRegion) } else { *open };
        };
        for (&(d, partial), names) in &once {
            if let Some(template) = specialized_template(ast, partial)
                && templates.contains(&template)
                && names.iter().any(|&n| reaches(ast, &stands_for, n, template))
            {
                open(d, partial);
            }
        }
        for (&(d, partial), names) in &members {
            let Some(template) = specialized_template(ast, partial) else { continue };
            if !templates.contains(&template) {
                continue;
            }
            let qualified = ast.decl_qualifier(class_pattern(ast, d)).or(ast.decl_qualifier(d));
            let spelled = names.iter().filter(|&&n| n == template).count();
            let other =
                || names.iter().any(|&n| n != template && reaches(ast, &stands_for, n, template));
            if spelled != usize::from(qualified.is_some()) || other() {
                open(d, partial);
            }
        }
    }

    /// Every written copy of pattern site `id`, `id` included: its group,
    /// and for a site in a repeated class head the group of the class's
    /// site, which alone names all copies. A client that changes the name
    /// changes it at each of them.
    ///
    /// # Errors
    /// The gap that leaves the copies unknown.
    pub fn selection_copies(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        id: WrittenRefId,
    ) -> Result<Vec<WrittenRefId>, CoverageGap> {
        let mut site = id;
        let mut group = self.selection_group(ast, ix, id)?;
        if let Some(part) = group.part.filter(|p| p.span.part.is_enclosing()) {
            let gap = CoverageGap::OpenGroup { decl: part.decl, why: OpenWhy::NoRegion };
            site = *group.twins.first().ok_or(gap)?;
            group = self.selection_group(ast, ix, site)?;
            if !group.twins.contains(&id) {
                return Err(gap);
            }
        }
        Ok(std::iter::once(site).chain(group.twins).collect())
    }
}
