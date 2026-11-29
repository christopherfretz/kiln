//! Written extents of clauses in the declaration image (spec/ast.md §27,
//! WP-3703).
//!
//! When the module unit was parsed with `clause_extents` on, carries the
//! mem-initializer lists, base-specifier lists, template argument lists (and
//! declaration bindings), lambda capture lists, and attribute specifiers of
//! the image's records, using the image's location space (`NONE` for invalid
//! locations). When `clause_extents` is off, writes five zero counts.

use super::{Image, NONE, Rd, Res, Wr, Writer, bad};
use crate::Sema;
use kiln_ast::DeclId;
use kiln_ast::clause_extents::{
    AttrItemExtent, AttrSpecifierSyntax, AttrTarget, BaseItemExtent, LambdaCaptureItemExtent,
    MemInitItemExtent, TemplateArgItemExtent,
};
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

/// One mem-initializer or base-specifier list: `(decl_rec, colon_off, items)`.
type DeclListRec = (u32, u32, Vec<[u32; 3]>);

/// One template argument list: `(name_off, langle_off, rangle_off, items)`.
type TargListRec = (u32, u32, u32, Vec<[u32; 3]>);

/// One lambda capture list: `(closure_rec, lbracket, rbracket, default_loc, default_comma, items)`.
type LambdaListRec = (u32, u32, u32, u32, u32, Vec<[u32; 3]>);

/// One attribute specifier: `(syntax, first, last, target_tag, target_a, target_b, items)`.
/// `target_tag`:
/// - `0`: `Unknown`
/// - `1`: `Decl(rec = target_a)`
/// - `2`: `Base(rec = target_a, index = target_b)`
/// - `3`: `Type(loc = target_a)`
/// - `4`: `DeclaratorPart { decl = (target_a != NONE).then(rec), at = target_b }`
type AttrSpecRec = (u8, u32, u32, u8, u32, u32, Vec<[u32; 3]>);

/// The clause-extents section of a module image.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Clauses {
    mem_inits: Vec<DeclListRec>,
    bases: Vec<DeclListRec>,
    targs: Vec<TargListRec>,
    targ_decls: Vec<(u32, u32)>,
    lambdas: Vec<LambdaListRec>,
    attrs: Vec<AttrSpecRec>,
}

fn syntax_code(s: AttrSpecifierSyntax) -> u8 {
    match s {
        AttrSpecifierSyntax::Cxx11 => 0,
        AttrSpecifierSyntax::Gnu => 1,
        AttrSpecifierSyntax::Declspec => 2,
        AttrSpecifierSyntax::Alignas => 3,
    }
}

fn syntax_from(code: u8) -> Option<AttrSpecifierSyntax> {
    match code {
        0 => Some(AttrSpecifierSyntax::Cxx11),
        1 => Some(AttrSpecifierSyntax::Gnu),
        2 => Some(AttrSpecifierSyntax::Declspec),
        3 => Some(AttrSpecifierSyntax::Alignas),
        _ => None,
    }
}

impl Writer<'_, '_, '_> {
    fn opt_loc(&mut self, l: Loc) -> Option<u32> {
        if !l.is_valid() {
            return Some(NONE);
        }
        self.loc(l).ok()
    }

    /// Serializes the unit's clause extents into `self.img.clauses`.
    #[allow(clippy::too_many_lines, reason = "five clause kinds serialized in one pass")]
    pub(super) fn clauses_section(&mut self) {
        if !self.s.ast.clause_extents.is_on() {
            return;
        }
        let mem_entries: Vec<_> = self
            .s
            .ast
            .clause_extents
            .mem_init_entries()
            .iter()
            .filter_map(|(d, list)| self.recs.get(d).copied().map(|rec| (rec, list.clone())))
            .collect();
        let mut mem_inits = Vec::new();
        for (rec, list) in mem_entries {
            let Some(colon) = self.opt_loc(list.colon) else { continue };
            let mut items = Vec::with_capacity(list.items.len());
            let mut ok = true;
            for it in &list.items {
                let (Some(a), Some(b), Some(c)) =
                    (self.opt_loc(it.first), self.opt_loc(it.last), self.opt_loc(it.comma))
                else {
                    ok = false;
                    break;
                };
                items.push([a, b, c]);
            }
            if ok {
                mem_inits.push((rec, colon, items));
            }
        }
        mem_inits.sort_unstable_by_key(|x| x.0);

        let base_entries: Vec<_> = self
            .s
            .ast
            .clause_extents
            .base_entries()
            .iter()
            .filter_map(|(d, list)| self.recs.get(d).copied().map(|rec| (rec, list.clone())))
            .collect();
        let mut bases = Vec::new();
        for (rec, list) in base_entries {
            let Some(colon) = self.opt_loc(list.colon) else { continue };
            let mut items = Vec::with_capacity(list.items.len());
            let mut ok = true;
            for it in &list.items {
                let (Some(a), Some(b), Some(c)) =
                    (self.opt_loc(it.first), self.opt_loc(it.last), self.opt_loc(it.comma))
                else {
                    ok = false;
                    break;
                };
                items.push([a, b, c]);
            }
            if ok {
                bases.push((rec, colon, items));
            }
        }
        bases.sort_unstable_by_key(|x| x.0);

        let targ_lists: Vec<_> = self.s.ast.clause_extents.template_arg_lists().to_vec();
        let mut targs = Vec::new();
        let mut targ_map: FxHashMap<u32, u32> = FxHashMap::default();
        for (old_i, list) in targ_lists.into_iter().enumerate() {
            let (Some(name), Some(la), Some(ra)) =
                (self.opt_loc(list.name_loc), self.opt_loc(list.langle), self.opt_loc(list.rangle))
            else {
                continue;
            };
            let mut items = Vec::with_capacity(list.items.len());
            let mut ok = true;
            for it in &list.items {
                let (Some(a), Some(b), Some(c)) =
                    (self.opt_loc(it.first), self.opt_loc(it.last), self.opt_loc(it.comma))
                else {
                    ok = false;
                    break;
                };
                items.push([a, b, c]);
            }
            if ok {
                let new_i = u32::try_from(targs.len()).unwrap_or(u32::MAX);
                targ_map.insert(u32::try_from(old_i).unwrap_or(u32::MAX), new_i);
                targs.push((name, la, ra, items));
            }
        }
        let mut targ_decls: Vec<(u32, u32)> = self
            .s
            .ast
            .clause_extents
            .decl_template_arg_entries()
            .filter_map(|(d, tid)| {
                let rec = *self.recs.get(&d)?;
                let new_tid = *targ_map.get(&tid.0)?;
                Some((rec, new_tid))
            })
            .collect();
        targ_decls.sort_unstable();

        let lambda_entries: Vec<_> = self
            .s
            .ast
            .clause_extents
            .lambda_entries()
            .iter()
            .filter_map(|(l, list)| {
                let closure = self.s.ast.exprs.lambdas.get(*l).closure;
                self.recs.get(&closure).copied().map(|rec| (rec, list.clone()))
            })
            .collect();
        let mut lambdas = Vec::new();
        for (rec, list) in lambda_entries {
            let (Some(lb), Some(rb), Some(dl), Some(dc)) = (
                self.opt_loc(list.lbracket),
                self.opt_loc(list.rbracket),
                self.opt_loc(list.default_loc),
                self.opt_loc(list.default_comma),
            ) else {
                continue;
            };
            let mut items = Vec::with_capacity(list.items.len());
            let mut ok = true;
            for it in &list.items {
                let (Some(a), Some(b), Some(c)) =
                    (self.opt_loc(it.first), self.opt_loc(it.last), self.opt_loc(it.comma))
                else {
                    ok = false;
                    break;
                };
                items.push([a, b, c]);
            }
            if ok {
                lambdas.push((rec, lb, rb, dl, dc, items));
            }
        }
        lambdas.sort_unstable_by_key(|x| x.0);

        let attr_specs: Vec<_> = self.s.ast.clause_extents.attr_specifiers().to_vec();
        let mut attrs = Vec::new();
        for sp in attr_specs {
            let (Some(first), Some(last)) = (self.opt_loc(sp.first), self.opt_loc(sp.last)) else {
                continue;
            };
            let (tag, ta, tb) = match sp.target {
                AttrTarget::Unknown | AttrTarget::Stmt(_) => (0u8, NONE, NONE),
                AttrTarget::Decl(d) => match self.recs.get(&d).copied() {
                    Some(rec) => (1, rec, NONE),
                    None => continue,
                },
                AttrTarget::Base(d, bi) => match self.recs.get(&d).copied() {
                    Some(rec) => (2, rec, bi),
                    None => continue,
                },
                AttrTarget::Type(loc) => match self.opt_loc(loc) {
                    Some(o) => (3, o, NONE),
                    None => continue,
                },
                AttrTarget::DeclaratorPart { decl, at } => {
                    let Some(at_off) = self.opt_loc(at) else { continue };
                    let d_rec = match decl {
                        Some(d) => match self.recs.get(&d).copied() {
                            Some(rec) => rec,
                            None => continue,
                        },
                        None => NONE,
                    };
                    (4, d_rec, at_off)
                }
            };
            let mut items = Vec::with_capacity(sp.items.len());
            let mut ok = true;
            for it in &sp.items {
                let (Some(a), Some(b), Some(c)) =
                    (self.opt_loc(it.first), self.opt_loc(it.last), self.opt_loc(it.comma))
                else {
                    ok = false;
                    break;
                };
                items.push([a, b, c]);
            }
            if ok {
                attrs.push((syntax_code(sp.syntax), first, last, tag, ta, tb, items));
            }
        }

        self.img.clauses = Clauses { mem_inits, bases, targs, targ_decls, lambdas, attrs };
    }
}

fn encode_items(w: &mut Wr, items: &[[u32; 3]]) {
    w.u32(u32::try_from(items.len()).unwrap_or(u32::MAX));
    for &[a, b, c] in items {
        w.u32(a);
        w.u32(b);
        w.u32(c);
    }
}

fn decode_items(r: &mut Rd) -> Res<Vec<[u32; 3]>> {
    let n = r.u32()? as usize;
    if n.saturating_mul(12) > r.0.len() {
        return bad("clause extent items exceed section");
    }
    let mut items = Vec::with_capacity(n);
    for _ in 0..n {
        items.push([r.u32()?, r.u32()?, r.u32()?]);
    }
    Ok(items)
}

pub(super) fn encode_clauses(w: &mut Wr, c: &Clauses) {
    w.u32(u32::try_from(c.mem_inits.len()).unwrap_or(u32::MAX));
    for (rec, colon, items) in &c.mem_inits {
        w.u32(*rec);
        w.u32(*colon);
        encode_items(w, items);
    }
    w.u32(u32::try_from(c.bases.len()).unwrap_or(u32::MAX));
    for (rec, colon, items) in &c.bases {
        w.u32(*rec);
        w.u32(*colon);
        encode_items(w, items);
    }
    w.u32(u32::try_from(c.targs.len()).unwrap_or(u32::MAX));
    for (name, la, ra, items) in &c.targs {
        w.u32(*name);
        w.u32(*la);
        w.u32(*ra);
        encode_items(w, items);
    }
    w.u32(u32::try_from(c.targ_decls.len()).unwrap_or(u32::MAX));
    for &(rec, tid) in &c.targ_decls {
        w.u32(rec);
        w.u32(tid);
    }
    w.u32(u32::try_from(c.lambdas.len()).unwrap_or(u32::MAX));
    for (rec, lb, rb, dl, dc, items) in &c.lambdas {
        w.u32(*rec);
        w.u32(*lb);
        w.u32(*rb);
        w.u32(*dl);
        w.u32(*dc);
        encode_items(w, items);
    }
    w.u32(u32::try_from(c.attrs.len()).unwrap_or(u32::MAX));
    for (syn, first, last, tag, ta, tb, items) in &c.attrs {
        w.u8(*syn);
        w.u8(*tag);
        w.u32(*first);
        w.u32(*last);
        w.u32(*ta);
        w.u32(*tb);
        encode_items(w, items);
    }
}

pub(super) fn decode_clauses(r: &mut Rd) -> Res<Clauses> {
    let nm = r.u32()? as usize;
    if nm.saturating_mul(12) > r.0.len() {
        return bad("clause mem_inits exceed section");
    }
    let mut mem_inits = Vec::with_capacity(nm);
    for _ in 0..nm {
        mem_inits.push((r.u32()?, r.u32()?, decode_items(r)?));
    }
    let nb = r.u32()? as usize;
    if nb.saturating_mul(12) > r.0.len() {
        return bad("clause bases exceed section");
    }
    let mut bases = Vec::with_capacity(nb);
    for _ in 0..nb {
        bases.push((r.u32()?, r.u32()?, decode_items(r)?));
    }
    let nt = r.u32()? as usize;
    if nt.saturating_mul(16) > r.0.len() {
        return bad("clause targs exceed section");
    }
    let mut targs = Vec::with_capacity(nt);
    for _ in 0..nt {
        targs.push((r.u32()?, r.u32()?, r.u32()?, decode_items(r)?));
    }
    let ntd = r.u32()? as usize;
    if ntd.saturating_mul(8) > r.0.len() {
        return bad("clause targ_decls exceed section");
    }
    let mut targ_decls = Vec::with_capacity(ntd);
    for _ in 0..ntd {
        targ_decls.push((r.u32()?, r.u32()?));
    }
    let nl = r.u32()? as usize;
    if nl.saturating_mul(24) > r.0.len() {
        return bad("clause lambdas exceed section");
    }
    let mut lambdas = Vec::with_capacity(nl);
    for _ in 0..nl {
        lambdas.push((r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?, decode_items(r)?));
    }
    let na = r.u32()? as usize;
    if na.saturating_mul(22) > r.0.len() {
        return bad("clause attrs exceed section");
    }
    let mut attrs = Vec::with_capacity(na);
    for _ in 0..na {
        let syn = r.u8()?;
        let tag = r.u8()?;
        let first = r.u32()?;
        let last = r.u32()?;
        let ta = r.u32()?;
        let tb = r.u32()?;
        let items = decode_items(r)?;
        attrs.push((syn, first, last, tag, ta, tb, items));
    }
    Ok(Clauses { mem_inits, bases, targs, targ_decls, lambdas, attrs })
}

pub(super) fn validate_clauses(img: &Image) -> Res<()> {
    let nd = img.decls.len();
    let c = &img.clauses;
    let ok = c.mem_inits.iter().all(|(r, _, _)| (*r as usize) < nd)
        && c.bases.iter().all(|(r, _, _)| (*r as usize) < nd)
        && c.targ_decls.iter().all(|&(r, t)| (r as usize) < nd && (t as usize) < c.targs.len())
        && c.lambdas.iter().all(|(r, _, _, _, _, _)| (*r as usize) < nd)
        && c.attrs.iter().all(|&(syn, _, _, tag, ta, _, _)| {
            syntax_from(syn).is_some()
                && match tag {
                    0 | 3 => true,
                    1 | 2 => (ta as usize) < nd,
                    4 => ta == NONE || (ta as usize) < nd,
                    _ => false,
                }
        });
    if ok { Ok(()) } else { bad("bad clause extents") }
}

pub(super) fn clause_offsets(img: &Image, offs: &mut Vec<u32>) {
    let push_opt = |offs: &mut Vec<u32>, o: u32| {
        if o != NONE {
            offs.push(o);
        }
    };
    let push_items = |offs: &mut Vec<u32>, items: &[[u32; 3]]| {
        for &[a, b, c] in items {
            push_opt(offs, a);
            push_opt(offs, b);
            push_opt(offs, c);
        }
    };
    for (_, colon, items) in &img.clauses.mem_inits {
        push_opt(offs, *colon);
        push_items(offs, items);
    }
    for (_, colon, items) in &img.clauses.bases {
        push_opt(offs, *colon);
        push_items(offs, items);
    }
    for (name, la, ra, items) in &img.clauses.targs {
        push_opt(offs, *name);
        push_opt(offs, *la);
        push_opt(offs, *ra);
        push_items(offs, items);
    }
    for (_, lb, rb, dl, dc, items) in &img.clauses.lambdas {
        push_opt(offs, *lb);
        push_opt(offs, *rb);
        push_opt(offs, *dl);
        push_opt(offs, *dc);
        push_items(offs, items);
    }
    for &(_, first, last, tag, ta, tb, ref items) in &img.clauses.attrs {
        push_opt(offs, first);
        push_opt(offs, last);
        if tag == 3 {
            push_opt(offs, ta);
        } else if tag == 4 {
            push_opt(offs, tb);
        }
        push_items(offs, items);
    }
}

impl Sema<'_, '_> {
    /// Restores the image's clause extents onto `self.ast.clause_extents`,
    /// when the importer has clause-extent recording enabled.
    #[allow(clippy::too_many_lines, reason = "five clause kinds restored in one pass")]
    pub(super) fn image_clauses(&mut self, img: &Image, ids: &[DeclId], at: impl Fn(u32) -> Loc) {
        if !self.ast.clause_extents.is_on() {
            return;
        }
        let loc = |o: u32| if o == NONE { Loc::INVALID } else { at(o) };
        for (rec, colon, items) in &img.clauses.mem_inits {
            let Some(&d) = ids.get(*rec as usize) else { continue };
            let items = items
                .iter()
                .map(|&[a, b, c]| MemInitItemExtent { first: loc(a), last: loc(b), comma: loc(c) })
                .collect();
            self.ast.clause_extents.record_mem_inits(d, loc(*colon), items);
        }
        for (rec, colon, items) in &img.clauses.bases {
            let Some(&d) = ids.get(*rec as usize) else { continue };
            let items = items
                .iter()
                .map(|&[a, b, c]| BaseItemExtent { first: loc(a), last: loc(b), comma: loc(c) })
                .collect();
            self.ast.clause_extents.record_bases(d, loc(*colon), items);
        }
        let mut langles = Vec::with_capacity(img.clauses.targs.len());
        for (name, la, ra, items) in &img.clauses.targs {
            let la_loc = loc(*la);
            let items = items
                .iter()
                .map(|&[a, b, c]| TemplateArgItemExtent {
                    first: loc(a),
                    last: loc(b),
                    comma: loc(c),
                })
                .collect();
            self.ast.clause_extents.record_template_args(loc(*name), la_loc, loc(*ra), items);
            langles.push(la_loc);
        }
        for &(rec, tid) in &img.clauses.targ_decls {
            let (Some(&d), Some(&la)) = (ids.get(rec as usize), langles.get(tid as usize)) else {
                continue;
            };
            self.ast.clause_extents.bind_decl_template_args(d, la);
        }
        for (rec, lb, rb, dl, dc, items) in &img.clauses.lambdas {
            let Some(&closure) = ids.get(*rec as usize) else { continue };
            let Some(l) = self.ast.decls.record(closure).and_then(|rd| rd.lambda) else { continue };
            let items = items
                .iter()
                .map(|&[a, b, c]| LambdaCaptureItemExtent {
                    first: loc(a),
                    last: loc(b),
                    comma: loc(c),
                })
                .collect();
            self.ast.clause_extents.record_lambda_captures(
                l,
                loc(*lb),
                loc(*rb),
                loc(*dl),
                loc(*dc),
                items,
            );
        }
        for (syn, first, last, tag, ta, tb, items) in &img.clauses.attrs {
            let Some(syntax) = syntax_from(*syn) else { continue };
            let target = match *tag {
                0 => AttrTarget::Unknown,
                1 => match ids.get(*ta as usize).copied() {
                    Some(d) => AttrTarget::Decl(d),
                    None => continue,
                },
                2 => match ids.get(*ta as usize).copied() {
                    Some(d) => AttrTarget::Base(d, *tb),
                    None => continue,
                },
                3 => AttrTarget::Type(loc(*ta)),
                4 => {
                    let decl = if *ta == NONE { None } else { ids.get(*ta as usize).copied() };
                    AttrTarget::DeclaratorPart { decl, at: loc(*tb) }
                }
                _ => continue,
            };
            let decl_attrs: Vec<kiln_ast::AttrId> = match target {
                AttrTarget::Decl(d) => {
                    self.ast.lists.iter::<kiln_ast::AttrId>(self.ast.attrs.of_decl(d)).collect()
                }
                _ => Vec::new(),
            };
            let items = items
                .iter()
                .map(|&[a, b, c]| {
                    let fl = loc(a);
                    let attr =
                        decl_attrs.iter().copied().find(|&id| self.ast.attrs.get(id).loc == fl);
                    AttrItemExtent { first: fl, last: loc(b), comma: loc(c), attr }
                })
                .collect();
            self.ast.clause_extents.record_attr_specifier(
                syntax,
                loc(*first),
                loc(*last),
                target,
                items,
            );
        }
    }
}
