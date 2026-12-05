//! Friends in the declaration image (spec/modules.md §11.11, "Friends";
//! WP-1292).
//!
//! A friend declaration ([class.friend]) of a class that is not a
//! template is carried as three things:
//!
//! - the befriended function, or the class an elaborated
//!   `friend struct H;` declares, as an ordinary record whose context is
//!   its namespace and whose lexical context is the class, with its
//!   [`FriendKind`] in bits 2–3 of the owner byte. A hidden friend
//!   (`FriendKind::Undeclared`) is entered by the reader's builder as
//!   sema's is, found only by argument-dependent lookup
//!   ([namespace.memdef]/3, [basic.lookup.argdep]/4);
//! - the `Friend` record in the class, after it, naming that record or
//!   the befriended type;
//! - the class's friend list (the first declarations access checks
//!   consult, spec/sema-class.md §2.4), written at `}`, as record
//!   indices in the class's definition.
//!
//! Dependent special members and friends befriended by a dependent
//! qualified name still fall back.

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, FriendTarget};
use kiln_ast::friend_form::{
    FriendBindingRule, FriendDeclSpecBits, FriendDeclSpecLocs, FriendForm, FriendFormFlags,
    FriendFormKind,
};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;
use kiln_ast::{DeclHead, DeclId, TemplateParamListId};

use super::{
    DEP, DeclRec, FriendBindingRec, FriendClassRec, FriendFunctionLookupRec, FriendHeadRec, Image,
    NONE, Payload, Res, W, Writer, bad,
};

impl FriendBindingRec {
    const DEFERRED_TO_INSTANTIATION: u8 = 0x40;
    const INTRODUCES: u8 = 0x80;

    fn flags(binding: kiln_ast::FriendBinding) -> u8 {
        use FriendBindingRule as R;
        let tag = match binding.rule {
            R::InnermostNamespace => 0,
            R::Ordinary => 1,
            R::Qualified => 2,
            R::EnclosingClass => 3,
            R::Implicit => 4,
            R::InnermostNamespaceSubtree => 5,
        };
        tag | if binding.introduces { Self::INTRODUCES } else { 0 }
            | if binding.deferred_to_instantiation { Self::DEFERRED_TO_INSTANTIATION } else { 0 }
    }

    pub(super) fn rule(self) -> Option<FriendBindingRule> {
        use FriendBindingRule as R;
        match self.flags & !(Self::INTRODUCES | Self::DEFERRED_TO_INSTANTIATION) {
            0 => Some(R::InnermostNamespace),
            1 => Some(R::Ordinary),
            2 => Some(R::Qualified),
            3 => Some(R::EnclosingClass),
            4 => Some(R::Implicit),
            5 => Some(R::InnermostNamespaceSubtree),
            _ => None,
        }
    }

    pub(super) fn introduces(self) -> bool {
        self.flags & Self::INTRODUCES != 0
    }

    pub(super) fn deferred_to_instantiation(self) -> bool {
        self.flags & Self::DEFERRED_TO_INSTANTIATION != 0
    }

    fn validate(self, img: &Image, i: usize) -> Res<()> {
        let Some(rule) = self.rule() else { return bad("bad friend binding rule") };
        let valid_via = self.via == NONE
            || ((self.via as usize) < i
                && matches!(
                    img.decls[self.via as usize].payload,
                    Payload::Using { .. } | Payload::UsingEnum { .. }
                ));
        if (self.bound != NONE && self.bound as usize >= i)
            || !valid_via
            || self.deferred_to_instantiation() && (self.introduces() || self.bound != NONE)
            || (self.introduces()
                && (rule != FriendBindingRule::InnermostNamespace
                    || self.bound == NONE
                    || self.via != NONE))
        {
            return bad("bad friend binding");
        }
        Ok(())
    }
}

/// The friend kind of record `d` (bits 2–3 of its owner byte).
pub(super) fn kind_bits(d: &DeclRec) -> u8 {
    d.owner >> 2
}

/// The owner-byte bits of friend kind `k`.
pub(super) fn owner_bits(k: FriendKind) -> u8 {
    (k as u8) << 2
}

/// The [`FriendKind`] of owner bits `b` (validated).
pub(super) fn kind_of_bits(b: u8) -> FriendKind {
    match b {
        1 => FriendKind::Declared,
        2 => FriendKind::Undeclared,
        _ => FriendKind::None,
    }
}

impl Writer<'_, '_, '_> {
    /// A declaration a friend declaration declared (`misc.friend()`
    /// set): a function or a class, a friend function or class template
    /// (its pattern and its template record; WP-1307), in a class that
    /// is not a template.
    pub(super) fn friend_gate(&self, d: DeclId) -> W<()> {
        let ast = &self.s.ast;
        let n = ast.decls.get(d);
        if !matches!(
            n.kind(),
            DeclKind::Function
                | DeclKind::CXXRecord
                | DeclKind::FunctionTemplate
                | DeclKind::ClassTemplate
        ) {
            return Err("a friend member function");
        }
        if n.ctx().is_some_and(|c| ast.decls.get(c).kind() == DeclKind::CXXRecord) {
            return Err("a friend member function");
        }
        if self.in_class_template(d) && self.dep_friend_class(d).is_none() {
            return Err("a friend declaration in a class template");
        }
        let s = self.s;
        if s.friend_fn_decls.contains_key(&d) {
            return Err("a friend declared by a qualified name");
        }
        Ok(())
    }

    /// Whether befriended declaration `d` was declared in a class
    /// template (its lexical context, a dependent class).
    fn in_class_template(&self, d: DeclId) -> bool {
        let ast = &self.s.ast;
        let lex = ast.decls.lexical_ctx(d).unwrap_or(ast.tu);
        ast.decls.get(lex).has(DeclFlags::DEPENDENT_CTX)
    }

    /// The record of the carried class template pattern (a dependent
    /// class) befriended declaration `d` was declared in, its lexical
    /// context (WP-1307): `d` is then a member of that pattern as its
    /// members are, instantiated with it ([temp.friend]).
    pub(super) fn dep_friend_class(&self, d: DeclId) -> Option<u32> {
        let ast = &self.s.ast;
        let n = ast.decls.get(d);
        if n.misc().friend() == FriendKind::None || !n.has(DeclFlags::HAS_LEXICAL_CTX) {
            return None;
        }
        let lex = ast.decls.lexical_ctx(d)?;
        let r = *self.recs.get(&lex)?;
        let c = &self.img.decls[r as usize];
        (c.flags & DEP != 0 && matches!(c.payload, Payload::Record { .. })).then_some(r)
    }

    /// Whether `d` is the `FriendDecl` of a friend template: sema makes
    /// it inside the template's head, so it is dependent even in a class
    /// that is not a template (WP-1307).
    pub(super) fn template_friend_decl(&self, d: DeclId) -> bool {
        let ast = &self.s.ast;
        ast.decls.get(d).kind() == DeclKind::Friend
            && matches!(ast.decls.friend_target(d), FriendTarget::Decl(t)
                if matches!(ast.decls.get(t).kind(), DeclKind::FunctionTemplate | DeclKind::ClassTemplate))
    }

    /// The payload of friend declaration `d`.
    pub(super) fn friend_record(&mut self, d: DeclId) -> W<Payload> {
        let ast = &self.s.ast;
        let class = ast.decls.get(d).ctx().unwrap_or(ast.tu);
        if ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
            && !self.template_friend_decl(d)
            && !ast.decls.get(class).has(DeclFlags::DEPENDENT_CTX)
        {
            return Err("a friend declaration in a template");
        }
        // A friend still matched per specialization (its row, spec/ast.md
        // §23): a specialization kept with its type, a dependent special
        // member, or a [temp.friend]/5 member.
        let row = ast.decls.friend_form_row(d).copied();
        let dep_fn = row.filter(|r| {
            r.kind == FriendFormKind::Function
                && r.flags.contains(FriendFormFlags::DEPENDENT)
                && r.qualifier.is_none()
                && r.args.is_none()
        });
        let per_spec = row.is_some_and(|r| {
            (r.flags.contains(FriendFormFlags::DEPENDENT) && dep_fn.is_none())
                || (r.kind == FriendFormKind::Specialization && self.s.friend_fn_ty(d).is_some())
        });
        if per_spec || self.s.member_friends.by_friend.contains_key(&d) {
            return Err("a friend specialization or member of a class template");
        }
        let b = ast.friend_binding(d);
        let flags = FriendBindingRec::flags(b);
        let bound = match b.bound {
            Some(d) => self.recs.get(&d).copied().ok_or("a friend binding outside the image")?,
            None => NONE,
        };
        let via = match b.via {
            Some(d) => self
                .recs
                .get(&d)
                .copied()
                .ok_or("a friend binding using-declaration outside the image")?,
            None => NONE,
        };
        let binding = FriendBindingRec { flags, bound, via };
        Ok(match ast.decls.friend_target(d) {
            FriendTarget::Decl(t) => {
                if !matches!(
                    ast.decls.get(t).kind(),
                    DeclKind::Function | DeclKind::FunctionTemplate | DeclKind::ClassTemplate
                ) {
                    return Err("a friend member function");
                }
                if let Some(r) = row
                    && r.kind == FriendFormKind::Class
                {
                    return self.friend_class_row(t, r, binding);
                }
                let specs = row.map_or(0, |r| r.specs.bits());
                if specs != 0
                    && let Some(r) = row
                    && (r.qualifier.is_some()
                        || r.args.is_some()
                        || r.kind != FriendFormKind::Function)
                {
                    return Err("a qualified or template-id friend with decl-specifiers");
                }
                if ast.decls.get(t).misc().friend() == FriendKind::None
                    || ast.decls.lexical_ctx(t) != Some(class)
                {
                    return Err("a friend targeting a declaration outside the class");
                }
                let target = self.recs.get(&t).copied().ok_or("a friend outside the image")?;
                let fn_found = dep_fn.map(|r| self.friend_found(r));
                Payload::Friend {
                    target,
                    ty: None,
                    owned: NONE,
                    specs,
                    spec_locs: self.friend_spec_locations(d, specs)?,
                    class_row: None,
                    fn_found,
                    binding,
                }
            }
            FriendTarget::Type { ty, owned_tag } => {
                let owned = match owned_tag {
                    None => NONE,
                    Some(o) => self.recs.get(&o).copied().ok_or("a friend outside the image")?,
                };
                Payload::Friend {
                    target: NONE,
                    ty: Some(self.qref(ty)?),
                    owned,
                    specs: 0,
                    spec_locs: [NONE; 3],
                    class_row: None,
                    fn_found: None,
                    binding,
                }
            }
        })
    }

    fn friend_spec_locations(&mut self, d: DeclId, specs: u8) -> W<[u32; 3]> {
        if specs == 0 {
            return Ok([NONE; 3]);
        }
        let locs = self.s.ast.decls.friend_spec_locs(d).unwrap_or(FriendDeclSpecLocs::NONE);
        let enc = |bit: FriendDeclSpecBits, l: Loc| -> W<u32> {
            if specs & bit.bits() != 0 && l.is_valid() { self.loc(l) } else { Ok(NONE) }
        };
        Ok([
            enc(FriendDeclSpecBits::CONSTEXPR, locs.constexpr_loc)?,
            enc(FriendDeclSpecBits::CONSTEVAL, locs.consteval_loc)?,
            enc(FriendDeclSpecBits::INLINE, locs.inline_loc)?,
        ])
    }

    /// Retains the earlier image records in the definition lookup.
    /// A lookup entry is metadata; an unavailable record does not make
    /// the friend declaration or the image itself unavailable.
    fn friend_found(&self, row: FriendForm) -> FriendFunctionLookupRec {
        let mut complete = row.flags.contains(FriendFormFlags::FOUND_COMPLETE);
        let mut found = Vec::new();
        for d in self.s.ast.lists.iter::<DeclId>(row.found) {
            if let Some(&record) = self.recs.get(&d) {
                found.push(record);
            } else {
                complete = false;
            }
        }
        FriendFunctionLookupRec { found, complete }
    }

    /// Encodes a `FriendFormKind::Class` friend targeting class template `t`
    /// with its written qualifier and own template-head (WP-3782).
    fn friend_class_row(
        &mut self,
        t: DeclId,
        r: FriendForm,
        binding: FriendBindingRec,
    ) -> W<Payload> {
        let ast = &self.s.ast;
        if ast.decls.get(t).kind() != DeclKind::ClassTemplate
            || !r.specs.is_empty()
            || r.args.is_some()
        {
            return Err("a friend class template with an unsupported form");
        }
        let target = self.recs.get(&t).copied().ok_or("a friend outside the image")?;
        let heads: Vec<TemplateParamListId> =
            ast.lists.iter::<TemplateParamListId>(r.heads).collect();
        if heads.len() > 1 {
            return Err("a friend class template with multiple own heads");
        }
        let head = if let Some(&hid) = heads.first() {
            let list = *ast.templates.param_list(hid);
            let params = self.template_params(&list)?;
            Some(FriendHeadRec {
                tloc: self.loc(list.template_loc)?,
                langle: self.loc(list.l_angle)?,
                rangle: self.loc(list.r_angle)?,
                depth: list.depth,
                params,
            })
        } else {
            None
        };
        let qual = match r.qualifier {
            Some(q) => self.nns_steps(q)?,
            None => Vec::new(),
        };
        let qual_loc = if r.qualifier.is_some() && r.qualifier_loc.is_valid() {
            self.loc(r.qualifier_loc)?
        } else {
            NONE
        };
        let name_loc = if r.name_loc.is_valid() { self.loc(r.name_loc)? } else { NONE };
        Ok(Payload::Friend {
            target,
            ty: None,
            owned: NONE,
            specs: 0,
            spec_locs: [NONE; 3],
            class_row: Some(Box::new(FriendClassRec { name_loc, qual, qual_loc, head })),
            fn_found: None,
            binding,
        })
    }

    /// The friend lists of the carried classes (after the walk: a
    /// hidden friend follows its class's record).
    pub(super) fn friend_lists(&mut self) -> W<()> {
        let ast = &self.s.ast;
        let mut lists: Vec<(u32, Vec<DeclId>)> = self
            .recs
            .iter()
            .filter_map(|(&d, &i)| {
                let l = ast.decls.cold.friends.get(d)?;
                Some((i, ast.lists.iter::<DeclId>(*l).collect()))
            })
            .collect();
        lists.sort_unstable_by_key(|(i, _)| *i);
        for (i, list) in lists {
            if !matches!(self.img.decls[i as usize].payload, Payload::Record { def: Some(_), .. }) {
                continue;
            }
            let mut out = Vec::with_capacity(list.len());
            for f in list {
                match self.recs.get(&f) {
                    Some(&r) => out.push(r),
                    None => self.miss(i, "a friend outside the image")?,
                }
            }
            if let Payload::Record { def: Some(df), .. } = &mut self.img.decls[i as usize].payload {
                df.friends = out;
            }
        }
        Ok(())
    }
}

/// The checks of a friend declaration record `i` (`d`): in a class, naming a
/// befriended record declared by it or (when `class_row` is `Some`) an earlier
/// class template with its own carried template-head.
pub(super) fn validate_friend(
    img: &Image,
    i: usize,
    d: &DeclRec,
    pats: &FxHashMap<u32, u32>,
    cowners: &FxHashMap<u32, u32>,
    claimed: &mut [bool],
) -> Res<()> {
    let Payload::Friend { target, ty, owned, specs, spec_locs, class_row, fn_found, binding } =
        &d.payload
    else {
        return Ok(());
    };
    binding.validate(img, i)?;
    let (target, ty, owned, specs, spec_locs) = (*target, *ty, *owned, *specs, *spec_locs);
    let specs_ok = specs & !FriendDeclSpecBits::ALL.bits() == 0
        && (ty.is_none() || specs == 0)
        && (specs & FriendDeclSpecBits::CONSTEXPR.bits() != 0 || spec_locs[0] == NONE)
        && (specs & FriendDeclSpecBits::CONSTEVAL.bits() != 0 || spec_locs[1] == NONE)
        && (specs & FriendDeclSpecBits::INLINE.bits() != 0 || spec_locs[2] == NONE);
    let class = img.decls.get(d.ctx as usize);
    // In a class, or in a class template's pattern (WP-1307), whose
    // `Friend` records are dependent.
    let dep_class = class.is_some_and(|c| c.flags & DEP != 0);
    let in_class = class.is_some_and(|c| matches!(c.payload, Payload::Record { def: Some(_), .. }));
    if let Some(cr) = class_row {
        let target_ok = (target as usize) < i
            && img
                .decls
                .get(target as usize)
                .is_some_and(|r| matches!(r.payload, Payload::Template { kind: 1, .. }));
        let qual_ok =
            super::steps_ok(img, &cr.qual, i) && (!cr.qual.is_empty() || cr.qual_loc == NONE);
        let ok = in_class
            && specs == 0
            && spec_locs == [NONE; 3]
            && ty.is_none()
            && owned == NONE
            && target_ok
            && qual_ok
            && d.name == NONE
            && d.prev == NONE
            && d.lexical == NONE
            && (d.flags & DEP != 0) == (dep_class || cr.head.is_some());
        if !ok {
            return bad("bad friend declaration");
        }
        if let Some(h) = &cr.head {
            let lvl = super::membertempl::level(img, pats, cowners, d.ctx);
            if lvl != Some(usize::from(h.depth)) || h.params.len() > usize::from(u16::MAX) {
                return bad("bad friend declaration");
            }
            for (k, &x) in h.params.iter().enumerate() {
                let parm_ok = (x as usize) < i
                    && img.decls.get(x as usize).is_some_and(|r| {
                        r.ctx == d.ctx
                            && match &r.payload {
                                Payload::Ttp { depth: pd, index, .. }
                                | Payload::Nttp { depth: pd, index, .. } => {
                                    *pd == h.depth && usize::from(*index) == k
                                }
                                Payload::Tttp(t) => t.depth == h.depth && usize::from(t.index) == k,
                                _ => false,
                            }
                    });
                if !parm_ok || claimed[x as usize] {
                    return bad("bad friend template parameter list");
                }
                claimed[x as usize] = true;
            }
        }
        return Ok(());
    }
    if let Some(lookup) = fn_found
        && (!dep_class || ty.is_some() || !friend_found_ok(img, i, target, *binding, &lookup.found))
    {
        return bad("bad friend lookup set");
    }
    let declared_here = |x: u32, fn_ok: bool| {
        (x as usize) < i
            && img.decls.get(x as usize).is_some_and(|r| {
                kind_bits(r) != 0
                    && r.lexical == d.ctx
                    && if fn_ok {
                        matches!(
                            r.payload,
                            Payload::Function { .. } | Payload::Template { kind: 0 | 1, .. }
                        )
                    } else {
                        matches!(r.payload, Payload::Record { def: None, .. })
                    }
            })
    };
    let ok = in_class
        && specs_ok
        && d.name == NONE
        && d.prev == NONE
        && d.lexical == NONE
        && (d.flags & DEP != 0) == (dep_class || names_template(img, d))
        && match (target, ty) {
            (t, None) => declared_here(t, true) && owned == NONE,
            (NONE, Some(_)) => owned == NONE || declared_here(owned, false),
            _ => false,
        };
    if !ok {
        return bad("bad friend declaration");
    }
    Ok(())
}

fn friend_found_ok(img: &Image, i: usize, target: u32, b: FriendBindingRec, found: &[u32]) -> bool {
    let function = |r: &DeclRec| {
        matches!(r.payload, Payload::Function { .. } | Payload::Template { kind: 0, .. })
    };
    let Some(target_name) = img.decls.get(target as usize).filter(|r| function(r)).map(|r| r.name)
    else {
        return false;
    };
    let mut seen = FxHashSet::default();
    b.rule() == Some(FriendBindingRule::InnermostNamespace)
        && !b.introduces()
        && found.iter().all(|&f| {
            (f as usize) < i
                && f != target
                && seen.insert(f)
                && img
                    .decls
                    .get(f as usize)
                    .is_some_and(|r| r.prev == NONE && r.name == target_name && function(r))
        })
}

/// Whether `Friend` record `d` names a friend template (it is then
/// dependent: sema declares it inside the template's head).
pub(super) fn names_template(img: &Image, d: &DeclRec) -> bool {
    matches!(d.payload, Payload::Friend { target, ty: None, .. }
        if img.decls.get(target as usize).is_some_and(|r| matches!(r.payload, Payload::Template { .. })))
}

/// The checks of a befriended record `d` (friend bits set): a function
/// or an undefined class, or a friend template's pattern or template
/// record (WP-1307; dependent, claimed as any pattern), declared in an
/// open class `top`, in a namespace.
pub(super) fn friend_context_ok(d: &DeclRec, top: Option<u32>, scope: bool) -> bool {
    kind_bits(d) <= 2
        && scope
        && top.is_some_and(|t| d.lexical == t)
        && match d.payload {
            Payload::Function { .. } | Payload::Record { def: None, .. } => true,
            Payload::Template { kind, .. } => kind <= 1,
            _ => false,
        }
}

/// The context whose template-heads enclose a template-head declared by
/// record `d` in context `ctx`: a friend template's is the class that
/// declared it, its lexical context ([temp.friend]/1; WP-1307).
pub(super) fn head_ctx(d: &DeclRec) -> u32 {
    if kind_bits(d) != 0 && d.lexical != NONE && d.lexical != super::LEX_TU {
        d.lexical
    } else {
        d.ctx
    }
}

/// The checks of class record `c`'s friend list: befriended records
/// before the class's end.
pub(super) fn validate_friend_list(img: &Image, end: u32, friends: &[u32]) -> Res<()> {
    let ok = friends.iter().all(|&f| {
        f < end
            && img.decls.get(f as usize).is_some_and(|r| {
                matches!(
                    r.payload,
                    Payload::Function { .. }
                        | Payload::Record { .. }
                        | Payload::Template { kind: 0 | 1, .. }
                )
            })
    });
    if !ok || friends.windows(2).any(|w| w[0] == w[1]) {
        return bad("bad friend list");
    }
    Ok(())
}

impl Sema<'_, '_> {
    /// The friend list of class `c` (image record `ri`), before its `}`.
    pub(super) fn image_friends(&mut self, img: &Image, ids: &[DeclId], c: DeclId, ri: usize) {
        let Some(Payload::Record { def: Some(df), .. }) = img.decls.get(ri).map(|r| &r.payload)
        else {
            return;
        };
        let list: Vec<DeclId> =
            df.friends.iter().filter_map(|&f| ids.get(f as usize).copied()).collect();
        let _ = self.builder().set_friends(c, &list);
    }
}

/// The reader's half of a befriended record: its head's friend kind.
pub(super) fn friend_head(h: &mut DeclHead, r: &DeclRec) {
    let k = kind_of_bits(kind_bits(r));
    if k != FriendKind::None {
        h.misc = h.misc.with_friend(k);
    }
}
