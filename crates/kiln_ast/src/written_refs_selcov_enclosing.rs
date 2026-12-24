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
    template_name_decl, written_partial,
};
use crate::Ast;
use crate::decl::{DeclKind, FriendKind, FriendTarget};
use crate::expr::ExprKind;
use crate::friend_form::{FriendFormAnswer, FriendFormFlags};
use crate::ids::{ArgListId, DeclId, NnsId};
use crate::names::{DeclName, DeclNameKind};
use crate::types::{ArgView, Nns, TemplateArg, TemplateName, TypeView};
use crate::written_refs::{RegionPart, WrittenRefId, WrittenRefs};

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
    /// The class templates that a friend class is bound to. It cannot declare
    /// a partial specialization ([temp.friend]/8), so none of theirs is open.
    open_bound: FxHashMap<DeclId, Open>,
    /// Out-of-class declarations without a record of a head they repeat.
    unrecorded: Vec<DeclId>,
    /// Members that a qualified friend or the explicit specialization of a
    /// member template declares again.
    open_members: FxHashMap<DeclId, Open>,
}

/// A friend that repeats the declaration of a member it names.
#[derive(Clone, Copy)]
struct Befriended {
    fd: DeclId,
    /// The friend's name and type select a member written in the class that
    /// the qualifier names, so that only the members of that name in its
    /// specializations are left.
    selects: bool,
    /// The qualifier's last component is the class itself, and not a class
    /// inside it (`A<T>::N::`).
    direct: bool,
    /// The friend declares a member template (its template head is not one
    /// of an enclosing class).
    template: bool,
}

/// The befriended members by the class that the qualifier names and by
/// name. No class: the qualifier names a class only once its arguments are
/// known (`friend void Z::g(U);`). No name: a module image did not carry the
/// friend's written form.
type BefriendedMembers = FxHashMap<(Option<DeclId>, Option<NameKey>), Vec<Befriended>>;

/// What the last component of a qualifier names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Qualified {
    /// No class: there is no qualifier, or it names a namespace.
    Namespace,
    /// This class; a class template or its written specialization by the
    /// template.
    Class(DeclId),
    /// A class that is known only at instantiation.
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
            + self.open_bound.capacity() * size_of::<(DeclId, Open)>()
            + self.unrecorded.capacity() * size_of::<DeclId>()
            + self.open_members.capacity() * size_of::<(DeclId, Open)>()
    }

    /// The declarations that repeat a class head without a record of it.
    pub(super) fn unrecorded(&self) -> &[DeclId] {
        &self.unrecorded
    }

    /// The declaration that repeats the one of `decl`'s entity without a
    /// pair: a qualified friend (`template <class T> friend auto A<T>::g(T)
    /// -> decltype(f(T()));`) or the explicit specialization of a member
    /// template (`template <> template <class U> auto A<int>::g(U) ->
    /// decltype(f(U()));`).
    pub(super) fn member_open(&self, ast: &Ast, decl: DeclId) -> Option<Open> {
        if self.open_members.is_empty() {
            return None;
        }
        self.open_members.get(&class_entity(ast, decl)).copied()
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
        if self.open.is_empty() && self.open_bound.is_empty() && by_primary.is_empty() {
            return None;
        }
        let of_class = [&self.open, by_primary, &self.open_bound];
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

/// Whether the arguments `args` are template parameters or their
/// expansions, each another one.
fn distinct_parameters(ast: &Ast, args: ArgListId) -> bool {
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
    let mut seen = Vec::new();
    ast.types.args(args).iter().all(|&arg| {
        let Some(at) = parameter(ast, arg).filter(|at| !seen.contains(at)) else { return false };
        seen.push(at);
        true
    })
}

/// Whether the last component of `qualifier` names a class template.
fn names_class_template(ast: &Ast, qualifier: Option<NnsId>) -> bool {
    let Some(id) = qualifier else { return false };
    let Nns::Type { ty, .. } = ast.types.nns_view(id) else { return false };
    let mut view = ast.types.view(ty.ty());
    if let TypeView::Elaborated { named, .. } = view {
        view = ast.types.view(named.ty());
    }
    matches!(view, TypeView::TemplateSpecialization { name, .. }
        if template_name_decl(ast, name).is_some())
}

/// The template of class `c` if it has one, else the class.
fn template_or_class(ast: &Ast, c: DeclId) -> DeclId {
    specialized_template(ast, c).unwrap_or_else(|| class_entity(ast, c))
}

/// The class that the last component of `qualifier` names, through aliases,
/// type names and `decltype`.
fn qualified_class(ast: &Ast, qualifier: Option<NnsId>) -> Qualified {
    let Some(id) = qualifier else { return Qualified::Namespace };
    let ty = match ast.types.nns_view(id) {
        Nns::Type { ty, .. } => ty,
        Nns::Namespace { .. } | Nns::NamespaceAlias { .. } | Nns::Global => {
            return Qualified::Namespace;
        }
        Nns::Identifier { .. } | Nns::Splice(_) => return Qualified::Unknown,
    };
    let class = |d| {
        let written = WrittenRefs::subst_written_decl(ast, d);
        Qualified::Class(template_or_class(ast, written))
    };
    if let Some(d) = ast.types.as_record(ty) {
        return class(d);
    }
    match ast.types.canonical_view(ty) {
        TypeView::TemplateSpecialization { name, .. } => template_name_decl(ast, name)
            .filter(|&t| ast.decls.get(t).kind() == DeclKind::ClassTemplate)
            .map_or(Qualified::Unknown, |t| {
                Qualified::Class(class_entity(ast, WrittenRefs::subst_written_decl(ast, t)))
            }),
        _ => Qualified::Unknown,
    }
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

    /// Opens what friend `fd` is bound to, and adds to `befriended` the
    /// members that only its qualifier and its name tell.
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
        let target_name = target.map(|t| ast.decls.get(t).name());
        // Whether it repeats a declaration, whether its head can be one of an
        // enclosing class, its qualifier and its name.
        let (repeats, every, form, name) = match ast.friend_form(fd) {
            FriendFormAnswer::Row(v) => {
                let row = v.form();
                let every = row.flags.contains(FriendFormFlags::EVERY_SPEC);
                (every || !ast.lists.is_empty(row.heads), every, row.qualifier, Some(row.name))
            }
            FriendFormAnswer::NotCarried => (true, true, None, None),
            FriendFormAnswer::None => {
                (!ast.friend_own_heads(fd).is_empty(), false, None, target_name)
            }
        };
        if !repeats {
            return;
        }
        let binding = ast.decls.cold.friend_bindings.get(fd);
        // A friend that introduces its entity repeats nothing.
        let introduces = binding.is_some_and(|b| b.introduces);
        let bound = binding.filter(|_| !introduces).and_then(|b| b.bound);
        let qualifiers = [form, ast.decl_qualifier(fd), target.and_then(|t| ast.decl_qualifier(t))];
        let mut classes = Vec::new();
        for qualifier in qualifiers {
            classes.extend(qualifier_classes(ast, qualifier));
            if every {
                for class in named_with_arguments(ast, qualifier) {
                    out.open_args.entry(class).or_insert((fd, OpenWhy::NoRegion));
                }
            }
        }
        let written = qualifiers.into_iter().flatten().next();
        let mut selects = false;
        let mut add = |class: Option<DeclId>, name: Option<NameKey>, f: Befriended| {
            // Friends that differ in nothing else open the same members.
            let same = befriended.entry((class, name)).or_default();
            let kind = |g: &Befriended| (g.selects, g.direct, g.template);
            if !same.iter().any(|g| kind(g) == kind(&f)) {
                same.push(f);
            }
        };
        let name = name.map(NameKey::of);
        if let Some(bound) = bound {
            let member = class_entity(ast, bound);
            let source = class_entity(ast, Self::subst_written_decl(ast, bound));
            // A friend written among the entity's declarations is paired with
            // them, or leaves their group open, as any other of them.
            let listed = target
                .map(|t| ast.described_template(t).unwrap_or(t))
                .is_some_and(|t| t != member && Self::writing_decls(ast, member).any(|r| r == t));
            for d in [member, source].into_iter().filter(|_| !listed) {
                out.open_members.entry(d).or_insert((fd, OpenWhy::NoRegion));
                if ast.decls.get(d).kind() == DeclKind::ClassTemplate {
                    out.open_bound.entry(d).or_insert((fd, OpenWhy::NoRegion));
                }
            }
            // `friend void A<int>::g(U);` selects the instance's member,
            // which does not say which of the written ones of that name.
            if let Some(class) = parent_class(ast, member) {
                let of = Self::subst_written_decl(ast, class);
                selects = of == class;
                if !selects {
                    let of = template_or_class(ast, of);
                    let f = Befriended { fd, selects: false, direct: true, template: !every };
                    add(Some(of), Some(NameKey::of(ast.decls.get(member).name())), f);
                }
            }
        }
        let place = qualified_class(ast, written);
        if let Some(&class) = classes.first() {
            let direct = names_class_template(ast, written);
            let f = Befriended { fd, selects, direct, template: false };
            add(Some(class_entity(ast, class)), name, f);
        }
        if let Qualified::Class(class) = place {
            if every {
                classes.push(class);
            }
            add(Some(class), name, Befriended { fd, selects, direct: true, template: false });
        }
        let lost = form.is_none() && written.is_none() && name.is_none();
        if bound.is_none() && !introduces && (place == Qualified::Unknown || lost) {
            let name = name.or(target_name.map(NameKey::of));
            add(None, name, Befriended { fd, selects: false, direct: true, template: !every });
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

    /// Opens the members that `befriended` declares again: the one that the
    /// name and the type select, or without it every member of that name in
    /// the class that the qualifier names, and each member of that name in
    /// its specializations. A qualifier that names no known class, or a class
    /// without a member of that name (it may inherit one), opens the members
    /// of that name in every class.
    fn open_befriended_members(
        &self,
        ast: &Ast,
        befriended: &BefriendedMembers,
        out: &mut EnclosingIndex,
    ) {
        if befriended.is_empty() {
            return;
        }
        let mut anywhere: FxHashMap<Option<NameKey>, Vec<Befriended>> = FxHashMap::default();
        for (&(class, name), list) in befriended {
            if class.is_none() {
                anywhere.insert(name, list.clone());
            }
        }
        let mut reached = FxHashSet::default();
        for (d, _) in self.subst_regions() {
            let member = class_entity(ast, d);
            let name = NameKey::of(ast.decls.get(member).name());
            let mut specialized = false;
            let mut direct = true;
            let mut class = parent_class(ast, member);
            while let Some(c) = class {
                specialized |= specialized_template(ast, c).is_some();
                for key in [Some(name), None].map(|n| (Some(template_or_class(ast, c)), n)) {
                    for f in befriended.get(&key).into_iter().flatten() {
                        if (!direct && f.direct) || (f.template && !is_template(ast, member)) {
                            continue;
                        }
                        reached.insert(key);
                        if specialized || !f.selects {
                            out.open_members.entry(member).or_insert((f.fd, OpenWhy::NoRegion));
                        }
                    }
                }
                direct = false;
                class = parent_class(ast, c);
            }
        }
        for (key, list) in befriended {
            if key.0.is_some() && !reached.contains(key) {
                let left = list.iter().filter(|f| !f.selects);
                anywhere.entry(key.1).or_default().extend(left);
            }
        }
        // The first friend is the one reported, whatever the order of the map.
        for list in anywhere.values_mut() {
            list.sort_unstable_by_key(|f| f.fd);
        }
        anywhere.retain(|_, list| !list.is_empty());
        if anywhere.is_empty() {
            return;
        }
        for (d, _) in self.subst_regions() {
            let member = class_entity(ast, d);
            if parent_class(ast, member).is_none() {
                continue;
            }
            let name = NameKey::of(ast.decls.get(member).name());
            for f in [Some(name), None].into_iter().filter_map(|n| anywhere.get(&n)).flatten() {
                if f.template && !is_template(ast, member) {
                    continue;
                }
                out.open_members.entry(member).or_insert((f.fd, OpenWhy::NoRegion));
                // Without a head of its own the friend repeats the class's.
                if !f.template {
                    for (class, _) in enclosing_heads(ast, member) {
                        out.open.entry(class).or_insert((f.fd, OpenWhy::NoRegion));
                    }
                }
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
