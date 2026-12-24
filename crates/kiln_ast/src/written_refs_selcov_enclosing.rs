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
use kiln_source::fx::FxHashMap;

use super::{
    CoverageGap, OpenWhy, PatternPart, SelectionCoverageIndex, alias, head_of, is_template_parm,
    template_name_decl,
};
use crate::Ast;
use crate::decl::{DeclKind, FriendKind, FriendTarget};
use crate::friend_form::{FriendFormAnswer, FriendFormFlags};
use crate::ids::{DeclId, NnsId};
use crate::names::{DeclName, DeclNameKind};
use crate::types::{Nns, TypeView};
use crate::written_refs::{RegionPart, WrittenRefId, WrittenRefs};

/// The parts of a class head that a member's declaration repeats.
const HEAD_PARTS: [RegionPart; 3] =
    [RegionPart::NttpType, RegionPart::TtpParams, RegionPart::Constraint];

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
    /// Out-of-class declarations without a record of a head they repeat.
    unrecorded: Vec<DeclId>,
    /// Members that a qualified friend or the explicit specialization of a
    /// member template declares again.
    open_members: FxHashMap<DeclId, Open>,
}

/// A qualified friend of a class template's member that repeats the
/// member's declaration.
struct Befriended {
    fd: DeclId,
    /// The friend's name and type select a member of the primary template.
    selects: bool,
    /// The qualifier's last component is the class template itself, and not
    /// a class inside it (`A<T>::N::`).
    direct: bool,
}

/// The befriended members of a class template by name: `None` if a module
/// image did not carry the friend's written form.
type BefriendedMembers = FxHashMap<(DeclId, Option<NameKey>), Vec<Befriended>>;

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
        if !HEAD_PARTS.contains(&part.span.part) {
            return Ok(&[]);
        }
        let class = class_entity(ast, part.decl);
        if let Some(open) = self.class_open(ast, class) {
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
        match self.class_open(ast, class).or(part.open) {
            // The copy itself is the one that has no pair.
            Some((decl, why)) if decl == copy.decl => Err((part.base.decl, why)),
            Some(open) => Err(open),
            None => Ok(part.base),
        }
    }

    /// Why the whole class is open. A qualifier names a partial
    /// specialization by its primary.
    fn class_open(&self, ast: &Ast, class: DeclId) -> Option<Open> {
        if self.open.is_empty() {
            return None;
        }
        self.open.get(&class).copied().or_else(|| {
            let (_, partial) = ast.partial_spec_info(class)?;
            self.open.get(&ast.first(partial.template)).copied()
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

    /// Pairs the head of `class` that `d` repeats at template depth `depth`.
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
            .find(|&r| HEAD_PARTS.iter().any(|&kind| !head_of_kind(r, kind).is_empty()));
        for kind in HEAD_PARTS {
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
                let lost = !self.subst_region_spans(d).iter().any(|s| s.part.is_enclosing());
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
    /// (`FriendTemplateDecl`): the groups of both are open.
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
            let (form, repeats) = match ast.friend_form(fd) {
                FriendFormAnswer::Row(v) => {
                    let row = v.form();
                    let every = row.flags.contains(FriendFormFlags::EVERY_SPEC);
                    (row.qualifier, every || !ast.lists.is_empty(row.heads))
                }
                FriendFormAnswer::NotCarried => (None, true),
                FriendFormAnswer::None => (None, !ast.friend_own_heads(fd).is_empty()),
            };
            if !repeats {
                continue;
            }
            let target = match ast.decls.friend_target(fd) {
                FriendTarget::Decl(t) => Some(t),
                FriendTarget::Type { .. } => None,
            };
            let mut classes = Vec::new();
            let written = form
                .or_else(|| ast.decl_qualifier(fd))
                .or_else(|| target.and_then(|t| ast.decl_qualifier(t)));
            for qualifier in
                [form, ast.decl_qualifier(fd), target.and_then(|t| ast.decl_qualifier(t))]
            {
                classes.extend(qualifier_classes(ast, qualifier));
            }
            if let Some(&class) = classes.first() {
                let name = match ast.friend_form(fd) {
                    FriendFormAnswer::Row(v) => Some(v.form().name),
                    FriendFormAnswer::NotCarried => None,
                    FriendFormAnswer::None => target.map(|t| ast.decls.get(t).name()),
                };
                let bound = ast.decls.cold.friend_bindings.get(fd).and_then(|b| b.bound);
                if let Some(member) = bound {
                    let member = class_entity(ast, member);
                    out.open_members.entry(member).or_insert((fd, OpenWhy::NoRegion));
                }
                let f = Befriended {
                    fd,
                    selects: bound.is_some(),
                    direct: names_class_template(ast, written),
                };
                // Friends that differ in nothing else open the same members.
                let same = befriended
                    .entry((class_entity(ast, class), name.map(NameKey::of)))
                    .or_default();
                if !same.iter().any(|g| (g.selects, g.direct) == (f.selects, f.direct)) {
                    same.push(f);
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
        self.open_befriended_members(ast, &befriended, out);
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

    /// Opens the members that `befriended`, by the class template that their
    /// qualifier names, declare again: the one that the name and the type
    /// select, or without it every member of that name, and each member of
    /// that name in a partial or explicit specialization.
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
            let mut specialized = false;
            let mut direct = true;
            let mut class = parent_class(ast, member);
            while let Some(c) = class {
                let template = specialized_template(ast, c);
                specialized |= template.is_some();
                let template = template.unwrap_or_else(|| class_entity(ast, c));
                let named = [Some(name), None].map(|n| befriended.get(&(template, n)));
                for f in named.into_iter().flatten().flatten() {
                    if (direct || !f.direct) && (specialized || !f.selects) {
                        out.open_members.entry(member).or_insert((f.fd, OpenWhy::NoRegion));
                    }
                }
                direct = false;
                class = parent_class(ast, c);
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
