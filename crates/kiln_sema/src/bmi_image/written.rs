//! Where the image's dependent names were written (spec/modules.md
//! §11.11, "Dependent types", WP-1284; spec/sema-templates.md §5.8).
//!
//! Types carry no locations, so the parser records each occurrence of a
//! dependent type or qualifier component (`T::inner::`) in a side table
//! the substituter reports at. The image carries the entries whose key it
//! carries (a type already in the type section, a qualifier whose
//! components are), so an error substituting an imported pattern sits at
//! the same name, with the same caret, as after a replay.
//!
//! WP-4231 carries the ordered locations of dependent names in a
//! function's leading return type (`templ.leading_type_locs`). Unlike
//! the per-key lists, these lists keep parser order through macros.
//!
//! The same holds for the written parameters of function types inside
//! other declarators (`templ.nested_params`, spec/sema-templates.md
//! §5.8.1; WP-1859): substituting an imported pattern checks them again
//! (an address space on the parameter, a Swift-ABI parameter's type).

use kiln_ast::types::Nns;
use kiln_ast::{ArgListId, DeclId, NnsId, QualType};

use super::{ArgRec, Image, NnsRec, Payload, QRef, Rd, Res, W, Wr, Writer, bad};
use crate::Sema;
use crate::templ::written::{NestedParam, WrittenKey};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

/// One entry: its key and its locations.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct WrittenRec {
    key: Key,
    locs: Vec<u32>,
}

/// The written parameters `i` of the function types whose parameter
/// type is `ty` (`templ.nested_params`): per parameter its location, its
/// Swift parameter ABI attribute's (`NONE` when absent) and whether it
/// was declared as an array.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct NestedRec {
    ty: QRef,
    index: u16,
    params: Vec<(u32, u32, bool)>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Key {
    Ty(QRef),
    Nns(Vec<NnsRec>),
    /// A dependent template name, by its carrier type `nns::template
    /// name<>` (WP-1342, WP-3919).
    Tmpl(u32),
    /// The function record of an ordered leading return type list.
    Leading(u32),
    /// Component-head locations `(at, head)` for a dependent NNS whose
    /// `WrittenKey::Nns` was shifted to `nns_start` under clang 22 compat.
    NnsHead(Vec<NnsRec>),
}

impl Writer<'_, '_, '_> {
    /// Adds the written locations of the carried dependent names.
    pub(super) fn written_section(&mut self) -> W<()> {
        let mut out: Vec<(u32, WrittenRec)> = Vec::new();
        let table: Vec<(WrittenKey, Vec<Loc>)> =
            self.s.templ.written_locs.iter().map(|(k, v)| (*k, v.clone())).collect();
        for (k, v) in table {
            let key = match k {
                WrittenKey::Type(q) if self.tmemo.contains_key(&q.ty()) => match self.qref(q) {
                    Ok(q) => Key::Ty(q),
                    Err(_) => continue,
                },
                WrittenKey::Nns(n) if self.nns_carried(n) => match self.nns_steps(n) {
                    Ok(s) => Key::Nns(s),
                    Err(_) => continue,
                },
                WrittenKey::Template(n) => match self.s.ast.types.template_name_view(n) {
                    kiln_ast::types::TemplateName::DependentIdentifier { nns, name }
                        if self.nns_carried(nns) =>
                    {
                        match self.dep_tname_carrier(nns, name) {
                            Ok(t) => Key::Tmpl(t),
                            Err(_) => continue,
                        }
                    }
                    _ => continue,
                },
                _ => continue,
            };
            let locs: Vec<u32> = v.iter().filter_map(|&l| self.loc(l).ok()).collect();
            if let Some(&first) = locs.first() {
                out.push((first, WrittenRec { key, locs }));
            }
        }
        let mut nns_heads: kiln_source::fx::FxHashMap<NnsId, Vec<(u32, u32)>> =
            kiln_source::fx::FxHashMap::default();
        for (&(n, at), &head) in &self.s.templ.nns_component_locs {
            if self.nns_carried(n)
                && let (Ok(a), Ok(h)) = (self.loc(at), self.loc(head))
            {
                nns_heads.entry(n).or_default().push((a, h));
            }
        }
        for (n, mut pairs) in nns_heads {
            if let Ok(steps) = self.nns_steps(n) {
                pairs.sort_unstable();
                pairs.dedup();
                if let Some(&(first, _)) = pairs.first() {
                    let mut locs = Vec::with_capacity(pairs.len() * 2);
                    for (a, h) in pairs {
                        locs.push(a);
                        locs.push(h);
                    }
                    out.push((first, WrittenRec { key: Key::NnsHead(steps), locs }));
                }
            }
        }
        let mut leading: Vec<(u32, &[Loc])> = self
            .s
            .templ
            .leading_type_locs
            .iter()
            .filter_map(|(d, locs)| self.recs.get(d).map(|&r| (r, locs.as_slice())))
            .collect();
        leading.sort_unstable_by_key(|&(rec, _)| rec);
        for (rec, locs) in leading {
            let mapped = locs.iter().map(|&loc| self.loc(loc)).collect::<W<Vec<u32>>>();
            if let Ok(locs) = mapped
                && let Some(&first) = locs.first()
                && !locs.contains(&super::NONE)
                && matches!(self.img.decls[rec as usize].payload, Payload::Function { .. })
            {
                out.push((first, WrittenRec { key: Key::Leading(rec), locs }));
            } else {
                // A shortened list would advance to the wrong occurrence.
                self.miss(
                    rec,
                    "a leading return type's written occurrence list the image does not carry",
                )?;
            }
        }
        // Deterministic: by first location, then key.
        out.sort_by(|a, b| {
            a.0.cmp(&b.0).then_with(|| format!("{:?}", a.1).cmp(&format!("{:?}", b.1)))
        });
        self.img.written = out.into_iter().map(|(_, r)| r).collect();
        self.nested_section();
        Ok(())
    }

    /// Adds the written nested parameters whose type is carried.
    fn nested_section(&mut self) {
        let table: Vec<((QualType, u16), Vec<NestedParam>)> =
            self.s.templ.nested_params.iter().map(|(k, v)| (*k, v.clone())).collect();
        let mut out: Vec<(u32, NestedRec)> = Vec::new();
        for ((q, index), v) in table {
            if !self.tmemo.contains_key(&q.ty()) {
                continue;
            }
            let Ok(ty) = self.qref(q) else { continue };
            let params: Vec<(u32, u32, bool)> = v
                .iter()
                .filter_map(|p| {
                    let loc = self.loc(p.loc).ok().filter(|&l| l != super::NONE)?;
                    Some((loc, self.loc(p.abi_loc).unwrap_or(super::NONE), p.array))
                })
                .collect();
            if let Some(&(first, ..)) = params.first() {
                out.push((first, NestedRec { ty, index, params }));
            }
        }
        // Deterministic: by first location, then key.
        out.sort_by(|a, b| {
            a.0.cmp(&b.0).then_with(|| format!("{:?}", a.1).cmp(&format!("{:?}", b.1)))
        });
        self.img.nested = out.into_iter().map(|(_, r)| r).collect();
    }

    /// Whether every component of qualifier `n` is already carried.
    fn nns_carried(&self, n: NnsId) -> bool {
        let mut cur = Some(n);
        for _ in 0..1024 {
            let Some(id) = cur else { return true };
            cur = match self.s.ast.types.nns_view(id) {
                Nns::Global => None,
                Nns::Type { prefix, ty, .. } if self.tmemo.contains_key(&ty.ty()) => prefix,
                Nns::Namespace { prefix, ns } if self.recs.contains_key(&ns) => prefix,
                Nns::NamespaceAlias { prefix, alias, .. } if self.recs.contains_key(&alias) => {
                    prefix
                }
                Nns::Identifier { prefix, .. } => prefix,
                _ => return false,
            };
        }
        false
    }

    /// Carries `ColdDeclData::written_decl_type` for every carried
    /// declaration that has one (spec/types.md §8.4, spec/modules.md
    /// §11.11, WP-3640), in ascending record order.
    pub(super) fn written_decl_types(&mut self) -> W<()> {
        let mut pairs: Vec<(u32, QualType)> = self
            .s
            .ast
            .decls
            .cold
            .written_decl_type
            .iter()
            .filter_map(|(d, &ty)| self.recs.get(&d).map(|&r| (r, ty)))
            .collect();
        pairs.sort_unstable_by_key(|&(r, _)| r);
        let mut rows = Vec::with_capacity(pairs.len());
        for (r, ty) in pairs {
            rows.push((r, self.qref(ty)?));
        }
        self.img.written_decls = rows;
        Ok(())
    }

    /// Carries `TemplState::conv_written_ret` for every carried
    /// out-of-line conversion function definition that has one
    /// (spec/ast.md §18.9.1, WP-3919), in ascending record order.
    pub(super) fn conv_written_rets(&mut self) -> W<()> {
        let mut pairs: Vec<(u32, QualType)> = self
            .s
            .templ
            .conv_written_ret
            .iter()
            .filter_map(|(d, &ty)| self.recs.get(d).map(|&r| (r, ty)))
            .collect();
        pairs.sort_unstable_by_key(|&(r, _)| r);
        let mut rows = Vec::with_capacity(pairs.len());
        for (r, ty) in pairs {
            rows.push((r, self.qref(ty)?));
        }
        self.img.conv_written = rows;
        Ok(())
    }

    /// Carries `ColdDeclData::decl_qualifier` for every carried
    /// declaration that has one (spec/ast.md §4.2, spec/modules.md §11.11,
    /// WP-3690), in ascending record order.
    pub(super) fn decl_qualifiers(&mut self) -> W<()> {
        let mut pairs: Vec<(u32, NnsId)> = self
            .s
            .ast
            .decls
            .cold
            .decl_qualifier
            .iter()
            .filter_map(|(d, &n)| self.recs.get(&d).map(|&r| (r, n)))
            .collect();
        pairs.sort_unstable_by_key(|&(r, _)| r);
        let mut rows = Vec::with_capacity(pairs.len());
        for (r, n) in pairs {
            rows.push((r, self.nns_steps(n)?));
        }
        self.img.decl_qualifiers = rows;
        Ok(())
    }

    /// Carries `TemplateTables::explicit_inst_qualifiers` for every carried
    /// declaration that has one, excluding explicit class template
    /// instantiations (which carry their own list in `ExplInst::qualifiers`;
    /// spec/ast.md §4.2, spec/modules.md §11.11, WP-3721), in ascending
    /// record order.
    pub(super) fn explicit_inst_qualifiers(&mut self) -> W<()> {
        let mut pairs: Vec<_> = self
            .s
            .ast
            .templates
            .explicit_inst_qualifiers_iter()
            .filter(|&(d, list)| !list.is_empty() && !self.is_explicit_class_inst(d))
            .filter_map(|(d, list)| self.recs.get(&d).map(|&r| (r, list.to_vec())))
            .collect();
        pairs.sort_unstable_by_key(|&(r, _)| r);
        let mut rows = Vec::with_capacity(pairs.len());
        for (r, list) in pairs {
            let mut entries = Vec::with_capacity(list.len());
            for (loc, nns) in list {
                let loc = self.loc(loc)?;
                let steps = match nns {
                    Some(n) => self.nns_steps(n)?,
                    None => Vec::new(),
                };
                entries.push((loc, steps));
            }
            rows.push((r, entries));
        }
        self.img.explicit_inst_qualifiers = rows;
        Ok(())
    }

    /// Carries `TemplateTables::spec_written_args` for every carried
    /// declaration that has an overflow row, excluding explicit class
    /// template instantiations (which carry their own list in
    /// `ExplInst::written_args`; spec/ast.md §8.3, spec/modules.md §11.11,
    /// WP-3766), in ascending record order.
    pub(super) fn spec_written_args(&mut self) -> W<()> {
        let mut pairs: Vec<_> = self
            .s
            .ast
            .templates
            .spec_written_args_extra_iter()
            .filter(|&(d, list)| !list.is_empty() && !self.is_explicit_class_inst(d))
            .filter_map(|(d, list)| self.recs.get(&d).map(|&r| (r, list.to_vec())))
            .collect();
        pairs.sort_unstable_by_key(|&(r, _)| r);
        let mut rows = Vec::with_capacity(pairs.len());
        for (r, list) in pairs {
            let mut entries = Vec::with_capacity(list.len());
            for (loc, args) in list {
                let loc = self.loc(loc)?;
                let recs = self.written_arg_recs(args)?;
                entries.push((loc, recs));
            }
            rows.push((r, entries));
        }
        self.img.spec_written_args = rows;
        Ok(())
    }

    /// Carries `TemplateTables::explicit_inst_types` for every carried
    /// declaration that has one (spec/ast.md §8.3, spec/modules.md §11.11,
    /// WP-3784), in ascending record order.
    pub(super) fn explicit_inst_types(&mut self) -> W<()> {
        let mut pairs: Vec<_> = self
            .s
            .ast
            .templates
            .explicit_inst_types_iter()
            .filter(|&(_, list)| !list.is_empty())
            .filter_map(|(d, list)| self.recs.get(&d).map(|&r| (r, list.to_vec())))
            .collect();
        pairs.sort_unstable_by_key(|&(r, _)| r);
        let mut rows = Vec::with_capacity(pairs.len());
        for (r, list) in pairs {
            let mut entries = Vec::with_capacity(list.len());
            for (loc, ty) in list {
                let loc = self.loc(loc)?;
                let ty = self.qref(ty)?;
                entries.push((loc, ty));
            }
            rows.push((r, entries));
        }
        self.img.explicit_inst_types = rows;
        Ok(())
    }
}

pub(super) type ExplInstQualRow = (u32, Vec<(u32, Vec<NnsRec>)>);
pub(super) type SpecWrittenArgsRow = (u32, Vec<(u32, Vec<ArgRec>)>);
pub(super) type ExplInstTypeRow = (u32, Vec<(u32, QRef)>);

pub(super) fn encode_spec_written_args(w: &mut Wr, rows: &[SpecWrittenArgsRow]) {
    w.len(rows.len());
    for (r, list) in rows {
        w.u32(*r);
        w.len(list.len());
        for (loc, args) in list {
            w.u32(*loc);
            w.args(args);
        }
    }
}

pub(super) fn decode_spec_written_args(r: &mut Rd<'_>) -> Res<Vec<SpecWrittenArgsRow>> {
    let n = r.count(8)?;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let rec = r.u32()?;
        let m = r.count(4)?;
        let mut list = Vec::with_capacity(m);
        for _ in 0..m {
            let loc = r.u32()?;
            let args = r.args()?;
            list.push((loc, args));
        }
        v.push((rec, list));
    }
    Ok(v)
}

/// The section's template-name locations, for the decoder's offset check.
pub(super) fn spec_written_args_locs(img: &Image, offs: &mut Vec<u32>) {
    for (_, list) in &img.spec_written_args {
        offs.extend(list.iter().map(|(l, _)| *l));
    }
}

/// Checks one written template argument record against `img` and `qref_ok`.
pub(super) fn written_arg_rec_ok(img: &Image, a: &ArgRec, qref_ok: &dyn Fn(QRef) -> bool) -> bool {
    match *a {
        ArgRec::Type(q) => qref_ok(q),
        ArgRec::Value(q, _) => super::spec::value_ty_ok(img, q),
        ArgRec::Expr(e, _) => img
            .texprs
            .get(e as usize)
            .is_some_and(|b| super::body::validate_section(img, b, 0, qref_ok, true).is_ok()),
        ArgRec::Template(d, _) => super::tttp::tname_rec(img, d),
        ArgRec::DepTemplate(t, _) => {
            qref_ok(QRef { ty: t, quals: 0 }) && super::tttp::dep_tname_ty(img, t)
        }
        ArgRec::Pack(_) | ArgRec::Hole => false,
    }
}

/// Checks each `spec_written_args` entry: ascending distinct declaration
/// records, non-empty list, each written argument list valid.
pub(super) fn validate_spec_written_args(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    let mut last = None;
    for (r, list) in &img.spec_written_args {
        let entries_ok = !list.is_empty()
            && list
                .iter()
                .all(|(_, args)| args.iter().all(|a| written_arg_rec_ok(img, a, qref_ok)));
        if last.is_some_and(|l| l >= *r) || (*r as usize) >= img.decls.len() || !entries_ok {
            return bad("bad specialization written arguments row");
        }
        last = Some(*r);
    }
    Ok(())
}

pub(super) fn encode_explicit_inst_qualifiers(w: &mut Wr, rows: &[ExplInstQualRow]) {
    w.len(rows.len());
    for (r, list) in rows {
        w.u32(*r);
        w.len(list.len());
        for (loc, steps) in list {
            w.u32(*loc);
            w.u8(u8::from(!steps.is_empty()));
            if !steps.is_empty() {
                w.steps(steps);
            }
        }
    }
}

pub(super) fn decode_explicit_inst_qualifiers(r: &mut Rd<'_>) -> Res<Vec<ExplInstQualRow>> {
    let n = r.count(9)?;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let rec = r.u32()?;
        let m = r.count(5)?;
        let mut list = Vec::with_capacity(m);
        for _ in 0..m {
            let loc = r.u32()?;
            let has = r.u8()?;
            if has > 1 {
                return bad("bad explicit instantiation qualifier row");
            }
            let steps = if has != 0 { r.steps()? } else { Vec::new() };
            list.push((loc, steps));
        }
        v.push((rec, list));
    }
    Ok(v)
}

/// The section's directive locations, for the decoder's offset check.
pub(super) fn explicit_inst_qualifier_locs(img: &Image, offs: &mut Vec<u32>) {
    for (_, list) in &img.explicit_inst_qualifiers {
        offs.extend(list.iter().map(|(l, _)| *l));
    }
}

/// Checks each `explicit_inst_qualifiers` entry: ascending distinct
/// declaration records, non-empty list, each qualifier empty (`None`) or
/// valid steps and type refs.
pub(super) fn validate_explicit_inst_qualifiers(
    img: &Image,
    qref_ok: &dyn Fn(QRef) -> bool,
) -> Res<()> {
    let mut last = None;
    for (r, list) in &img.explicit_inst_qualifiers {
        let entries_ok = !list.is_empty()
            && list.iter().all(|(_, s)| {
                s.is_empty()
                    || (super::steps_ok(img, s, img.decls.len())
                        && s.iter().all(|st| !matches!(st, NnsRec::Ty(q, _) if !qref_ok(*q))))
            });
        if last.is_some_and(|l| l >= *r) || (*r as usize) >= img.decls.len() || !entries_ok {
            return bad("bad explicit instantiation qualifier row");
        }
        last = Some(*r);
    }
    Ok(())
}

pub(super) fn encode_explicit_inst_types(w: &mut Wr, rows: &[ExplInstTypeRow]) {
    w.len(rows.len());
    for (r, list) in rows {
        w.u32(*r);
        w.len(list.len());
        for (loc, ty) in list {
            w.u32(*loc);
            w.q(*ty);
        }
    }
}

pub(super) fn decode_explicit_inst_types(r: &mut Rd<'_>) -> Res<Vec<ExplInstTypeRow>> {
    let n = r.count(8)?;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let rec = r.u32()?;
        let m = r.count(9)?;
        let mut list = Vec::with_capacity(m);
        for _ in 0..m {
            let loc = r.u32()?;
            let ty = r.q()?;
            list.push((loc, ty));
        }
        v.push((rec, list));
    }
    Ok(v)
}

/// The section's directive locations, for the decoder's offset check.
pub(super) fn explicit_inst_type_locs(img: &Image, offs: &mut Vec<u32>) {
    for (_, list) in &img.explicit_inst_types {
        offs.extend(list.iter().map(|(l, _)| *l));
    }
}

/// Checks each `explicit_inst_types` entry: ascending distinct declaration
/// records, non-empty list, each type ref in range.
pub(super) fn validate_explicit_inst_types(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    let mut last = None;
    for (r, list) in &img.explicit_inst_types {
        let entries_ok = !list.is_empty() && list.iter().all(|(_, q)| qref_ok(*q));
        if last.is_some_and(|l| l >= *r) || (*r as usize) >= img.decls.len() || !entries_ok {
            return bad("bad explicit instantiation type row");
        }
        last = Some(*r);
    }
    Ok(())
}

pub(super) fn encode_decl_qualifiers(w: &mut Wr, rows: &[(u32, Vec<NnsRec>)]) {
    w.len(rows.len());
    for (r, steps) in rows {
        w.u32(*r);
        w.steps(steps);
    }
}

pub(super) fn decode_decl_qualifiers(r: &mut Rd<'_>) -> Res<Vec<(u32, Vec<NnsRec>)>> {
    let n = r.count(5)?;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push((r.u32()?, r.steps()?));
    }
    Ok(v)
}

/// Checks each `decl_qualifiers` entry: ascending distinct declaration
/// records, each qualifier non-empty with valid steps and type refs.
pub(super) fn validate_decl_qualifiers(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    let mut last = None;
    for (r, s) in &img.decl_qualifiers {
        let ok = last.is_none_or(|l| l < *r)
            && (*r as usize) < img.decls.len()
            && super::steps_ok(img, s, img.decls.len())
            && s.iter().all(|st| !matches!(st, NnsRec::Ty(q, _) if !qref_ok(*q)));
        if !ok {
            return bad("bad declaration qualifier row");
        }
        last = Some(*r);
    }
    Ok(())
}

pub(super) fn encode_written_decls(w: &mut Wr, rows: &[(u32, QRef)]) {
    w.len(rows.len());
    for &(r, q) in rows {
        w.u32(r);
        w.q(q);
    }
}

pub(super) fn decode_written_decls(r: &mut Rd<'_>) -> Res<Vec<(u32, QRef)>> {
    let n = r.count(9)?;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push((r.u32()?, r.q()?));
    }
    Ok(v)
}

/// Checks each `written_decls` entry: ascending distinct variable, function,
/// or friend records, each type in range.
pub(super) fn validate_written_decls(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    let mut last = None;
    for &(r, q) in &img.written_decls {
        let ok = last.is_none_or(|l| l < r)
            && qref_ok(q)
            && img.decls.get(r as usize).is_some_and(|d| {
                matches!(
                    d.payload,
                    Payload::Var { .. } | Payload::Function { .. } | Payload::Friend { .. }
                )
            });
        if !ok {
            return bad("bad written declaration type row");
        }
        last = Some(r);
    }
    Ok(())
}

/// Checks each `conv_written` entry: ascending distinct function records,
/// each type in range.
pub(super) fn validate_conv_written(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    let mut last = None;
    for &(r, q) in &img.conv_written {
        let ok = last.is_none_or(|l| l < r)
            && qref_ok(q)
            && img
                .decls
                .get(r as usize)
                .is_some_and(|d| matches!(d.payload, Payload::Function { .. }));
        if !ok {
            return bad("bad conversion target row");
        }
        last = Some(r);
    }
    Ok(())
}

pub(super) fn encode_written(w: &mut Wr, v: &[WrittenRec]) {
    w.len(v.len());
    for r in v {
        match &r.key {
            Key::Ty(q) => {
                w.u8(0);
                w.q(*q);
            }
            Key::Nns(s) => {
                w.u8(1);
                w.steps(s);
            }
            Key::Tmpl(t) => {
                w.u8(2);
                w.u32(*t);
            }
            Key::Leading(rec) => {
                w.u8(3);
                w.u32(*rec);
            }
            Key::NnsHead(s) => {
                w.u8(4);
                w.steps(s);
            }
        }
        w.len(r.locs.len());
        for &l in &r.locs {
            w.u32(l);
        }
    }
}

pub(super) fn decode_written(r: &mut Rd<'_>) -> Res<Vec<WrittenRec>> {
    let n = r.count(6)?;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let key = match r.u8()? {
            0 => Key::Ty(r.q()?),
            1 => Key::Nns(r.steps()?),
            2 => Key::Tmpl(r.u32()?),
            3 => Key::Leading(r.u32()?),
            4 => Key::NnsHead(r.steps()?),
            _ => return bad("bad written-location key"),
        };
        let k = r.count(4)?;
        let mut locs = Vec::with_capacity(k);
        for _ in 0..k {
            locs.push(r.u32()?);
        }
        v.push(WrittenRec { key, locs });
    }
    Ok(v)
}

pub(super) fn encode_nested(w: &mut Wr, v: &[NestedRec]) {
    w.len(v.len());
    for r in v {
        w.q(r.ty);
        w.u16(r.index);
        w.len(r.params.len());
        for &(loc, abi, array) in &r.params {
            w.u32(loc);
            w.u32(abi);
            w.u8(u8::from(array));
        }
    }
}

pub(super) fn decode_nested(r: &mut Rd<'_>) -> Res<Vec<NestedRec>> {
    let n = r.count(10)?;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let ty = r.q()?;
        let index = r.u16()?;
        let k = r.count(9)?;
        let mut params = Vec::with_capacity(k);
        for _ in 0..k {
            let loc = r.u32()?;
            let abi = r.u32()?;
            let array = match r.u8()? {
                0 => false,
                1 => true,
                _ => return bad("bad nested parameter"),
            };
            params.push((loc, abi, array));
        }
        v.push(NestedRec { ty, index, params });
    }
    Ok(v)
}

/// Checks each nested parameter record's type.
pub(super) fn validate_nested(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    if img.nested.iter().all(|r| qref_ok(r.ty)) { Ok(()) } else { bad("bad nested parameter type") }
}

/// Checks each key's type, qualifier steps, or function record.
pub(super) fn validate_written(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    let mut leading = FxHashSet::default();
    for r in &img.written {
        let ok = match &r.key {
            Key::Ty(q) => qref_ok(*q),
            Key::Tmpl(t) => {
                qref_ok(QRef { ty: *t, quals: 0 }) && super::tttp::dep_tname_ty(img, *t)
            }
            Key::Nns(s) => {
                super::steps_ok(img, s, img.decls.len())
                    && s.iter().all(|st| !matches!(st, NnsRec::Ty(q, _) if !qref_ok(*q)))
            }
            Key::NnsHead(s) => {
                super::steps_ok(img, s, img.decls.len())
                    && s.iter().all(|st| !matches!(st, NnsRec::Ty(q, _) if !qref_ok(*q)))
                    && r.locs.len() % 2 == 0
            }
            Key::Leading(rec) => {
                img.decls
                    .get(*rec as usize)
                    .is_some_and(|d| matches!(d.payload, Payload::Function { .. }))
                    && leading.insert(*rec)
                    && !r.locs.is_empty()
            }
        };
        if !ok {
            return bad("bad written-location key");
        }
    }
    Ok(())
}

/// The leading return type lists must map in full to source locations.
pub(super) fn validate_leading_type_offsets(img: &Image, bases: &[u32]) -> Res<()> {
    for r in &img.written {
        if matches!(r.key, Key::Leading(_))
            && !r.locs.iter().all(|&l| {
                l != super::NONE && super::Locs::in_space(bases, &img.files, &img.slocs, l)
            })
        {
            return bad("bad leading return type location");
        }
    }
    Ok(())
}

/// The importer's side.
impl Sema<'_, '_> {
    /// Records the written locations of the image's dependent names.
    pub(super) fn image_written(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        main: &super::Locs,
    ) {
        for r in &img.written {
            let key = match &r.key {
                Key::Ty(q) => WrittenKey::Type(self.image_ty(img, tys, ids, *q)),
                Key::Tmpl(t) => {
                    let q = self.image_ty(img, tys, ids, QRef { ty: *t, quals: 0 });
                    match self.image_dep_tname(q) {
                        Some(n) => WrittenKey::Template(n),
                        None => continue,
                    }
                }
                Key::Nns(s) => {
                    let mut qt = |me: &mut Self, q: QRef| me.image_ty(img, tys, ids, q);
                    match self.image_nns(img, s, ids, &mut qt) {
                        Some(n) => WrittenKey::Nns(n),
                        None => continue,
                    }
                }
                Key::Leading(rec) => {
                    let d = ids[*rec as usize];
                    let locs = r.locs.iter().map(|&l| main.get(l)).collect();
                    self.templ.leading_type_locs.insert(d, locs);
                    continue;
                }
                Key::NnsHead(s) => {
                    let mut qt = |me: &mut Self, q: QRef| me.image_ty(img, tys, ids, q);
                    if let Some(n) = self.image_nns(img, s, ids, &mut qt) {
                        for pair in r.locs.chunks_exact(2) {
                            let at = main.get(pair[0]);
                            let head = main.get(pair[1]);
                            if at.is_valid() && head.is_valid() {
                                self.templ.nns_component_locs.insert((n, at), head);
                            }
                        }
                    }
                    continue;
                }
            };
            let v = self.templ.written_locs.entry(key).or_default();
            v.extend(r.locs.iter().map(|&l| main.get(l)).filter(|l| l.is_valid()));
            v.sort_unstable();
            v.dedup();
        }
        for r in &img.nested {
            let ty = self.image_ty(img, tys, ids, r.ty);
            let v = self.templ.nested_params.entry((ty, r.index)).or_default();
            for &(loc, abi, array) in &r.params {
                let loc = main.get(loc);
                if !loc.is_valid() {
                    continue;
                }
                let np = NestedParam { loc, abi_loc: main.get(abi), array };
                let at = v.partition_point(|p| p.loc < np.loc);
                if v.get(at).is_none_or(|p| p.loc != np.loc) {
                    v.insert(at, np);
                }
            }
        }
    }

    /// Enters `img`'s `written_decls` rows into
    /// `ColdDeclData::written_decl_type` (WP-3640).
    pub(super) fn image_written_decls(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
    ) {
        for &(rec, q) in &img.written_decls {
            let Some(&d) = ids.get(rec as usize) else { continue };
            let ty = self.image_ty(img, tys, ids, q);
            self.builder().set_written_decl_type(d, ty);
        }
    }

    /// Enters `img`'s `conv_written` rows into
    /// `TemplState::conv_written_ret` (WP-3919).
    pub(super) fn image_conv_written(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
    ) {
        for &(rec, q) in &img.conv_written {
            let Some(&d) = ids.get(rec as usize) else { continue };
            let ty = self.image_ty(img, tys, ids, q);
            let _ = self.templ.conv_written_ret.insert(d, ty);
        }
    }

    /// Enters `img`'s `decl_qualifiers` rows into
    /// `ColdDeclData::decl_qualifier` (WP-3690).
    pub(super) fn image_decl_qualifiers(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
    ) {
        for (rec, steps) in &img.decl_qualifiers {
            let Some(&d) = ids.get(*rec as usize) else { continue };
            let mut qt = |me: &mut Self, q: QRef| me.image_ty(img, tys, ids, q);
            if let Some(nns) = self.image_nns(img, steps, ids, &mut qt) {
                self.builder().set_decl_qualifier(d, nns);
            }
        }
    }

    /// Enters `img`'s `explicit_inst_qualifiers` rows into
    /// `TemplateTables::explicit_inst_qualifiers` (WP-3721).
    pub(super) fn image_explicit_inst_qualifiers(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        main: &super::Locs,
    ) {
        for (rec, list) in &img.explicit_inst_qualifiers {
            let Some(&d) = ids.get(*rec as usize) else { continue };
            for (loc, steps) in list {
                let nns = if steps.is_empty() {
                    None
                } else {
                    let mut qt = |me: &mut Self, q: QRef| me.image_ty(img, tys, ids, q);
                    self.image_nns(img, steps, ids, &mut qt)
                };
                self.builder().push_explicit_inst_qualifier(d, main.get(*loc), nns);
            }
        }
    }

    /// Rebuilds one written template argument list from image [`ArgRec`]s
    /// (WP-3766).
    pub(super) fn image_written_arg_list(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        args: &[ArgRec],
    ) -> ArgListId {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            let ta = if let ArgRec::Expr(i, p) = *a {
                let _ = self.image_record_section(img, tys, ids, i);
                self.image_expr_arg(i, p)
            } else {
                let ty = self.image_ty(img, tys, ids, a.q());
                self.image_targ(ids, ty, a)
            };
            out.push(ta);
        }
        self.ast.types.arg_list(&out)
    }

    /// Enters `img`'s `spec_written_args` rows into
    /// `TemplateTables::spec_written_args` (WP-3766).
    pub(super) fn image_spec_written_args(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        main: &super::Locs,
    ) {
        for (rec, list) in &img.spec_written_args {
            let Some(&d) = ids.get(*rec as usize) else { continue };
            for (loc, args) in list {
                let al = self.image_written_arg_list(img, tys, ids, args);
                self.builder().push_spec_written_args(d, main.get(*loc), al);
            }
        }
    }

    /// Enters `img`'s `explicit_inst_types` rows into
    /// `TemplateTables::explicit_inst_types` (WP-3784).
    pub(super) fn image_explicit_inst_types(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        main: &super::Locs,
    ) {
        for (rec, list) in &img.explicit_inst_types {
            let Some(&d) = ids.get(*rec as usize) else { continue };
            for (loc, ty) in list {
                let ty = self.image_ty(img, tys, ids, *ty);
                self.builder().push_explicit_inst_type(d, main.get(*loc), ty);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::template_sample;
    use super::super::{BUILTINS, NONE, decode, encode};
    use super::*;

    /// `template_sample` (its parameter `T` is type `t`) with the written
    /// locations of `T` and of `T::x::`.
    fn written_sample() -> Image {
        let t = QRef { ty: BUILTINS + 1 + 3, quals: 0 };
        let mut img = template_sample();
        img.written = vec![
            WrittenRec { key: Key::Ty(t), locs: vec![318] },
            WrittenRec {
                key: Key::Nns(vec![NnsRec::Ty(t, false), NnsRec::Ident(0)]),
                locs: vec![320, 330],
            },
        ];
        // `T::template x` (WP-3919): the carrier type of the name.
        let carrier = BUILTINS + 1 + img.types.len() as u32;
        img.types.push(super::super::TyRec::Dep(super::super::deptypes::DepTy::Tmpl {
            kw: kiln_ast::types::TagKeyword::Typename as u8,
            steps: vec![NnsRec::Ty(t, false)],
            name: 0,
            args: Vec::new(),
        }));
        img.written.push(WrittenRec { key: Key::Tmpl(carrier), locs: vec![340] });
        img
    }

    /// spec/modules.md §11.11 "Dependent types" (WP-1284;
    /// spec/sema-templates.md §5.8): written locations round-trip (a
    /// dependent template name's too, WP-3919); a key naming a type or a
    /// parameter name the image does not have, or a template name key whose
    /// type is no carrier, is an error.
    #[test]
    fn written_locations() {
        type Corrupt = (&'static str, fn(&mut Image));
        let img = written_sample();
        assert_eq!(decode(&encode(&img)), Ok(img));
        let corrupt: [Corrupt; 5] = [
            ("type out of range", |i| i.written[0].key = Key::Ty(QRef { ty: 9999, quals: 0 })),
            ("template name carrier out of range", |i| i.written[2].key = Key::Tmpl(9999)),
            ("template name key of no carrier", |i| {
                i.written[2].key = Key::Tmpl(BUILTINS + 1 + 3);
            }),
            ("identifier out of range", |i| i.written[1].key = Key::Nns(vec![NnsRec::Ident(99)])),
            ("type step out of range", |i| {
                i.written[1].key = Key::Nns(vec![NnsRec::Ty(QRef { ty: 9999, quals: 0 }, false)]);
            }),
        ];
        for (what, f) in corrupt {
            let mut img = written_sample();
            f(&mut img);
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
    }

    #[test]
    fn leading_type_locations_round_trip() {
        type Corrupt = (&'static str, fn(&mut Image));
        let mut img = template_sample();
        let f = img
            .decls
            .iter()
            .rposition(|d| matches!(d.payload, Payload::Function { .. }))
            .expect("a function record") as u32;
        // A macro token precedes a file token in the parser even though
        // its location is in a later image record.
        let macro_loc = img.files[0].len + 1;
        img.slocs.push(super::super::SlocRec::Macro {
            spelling: 259,
            len: 5,
            exp: [310, 312],
            name: [250, 253],
        });
        img.written = vec![WrittenRec { key: Key::Leading(f), locs: vec![macro_loc, 313] }];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));
        let corrupt: [Corrupt; 6] = [
            ("duplicate function", |i| i.written.push(i.written[0].clone())),
            ("non-function record", |i| i.written[0].key = Key::Leading(0)),
            ("record out of range", |i| i.written[0].key = Key::Leading(9999)),
            ("empty locations", |i| i.written[0].locs.clear()),
            ("absent location", |i| i.written[0].locs[0] = NONE),
            ("location out of range", |i| i.written[0].locs[0] = 9999),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(&mut bad);
            assert!(decode(&encode(&bad)).is_err(), "{what}");
        }
    }

    /// spec/modules.md §11.11 "Dependent types" (WP-1859; spec/sema-templates.md
    /// §5.8.1): the written parameters of nested function types round-trip
    /// (with and without a Swift ABI attribute); a record naming a type the
    /// image does not have is an error.
    #[test]
    fn nested_params() {
        let t = QRef { ty: BUILTINS + 1 + 3, quals: 0 };
        let mut img = template_sample();
        img.nested =
            vec![NestedRec { ty: t, index: 1, params: vec![(318, NONE, true), (330, 332, false)] }];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));
        img.nested[0].ty = QRef { ty: 9999, quals: 0 };
        assert!(decode(&encode(&img)).is_err(), "type out of range");
    }

    /// spec/types.md §8.4, spec/modules.md §11.11 (WP-3640):
    /// `written_decls` round-trips; a row naming a non-var/non-function
    /// record, a duplicate record, or an out-of-range type is rejected.
    #[test]
    fn written_decl_types_round_trip() {
        type Corrupt = (&'static str, fn(&mut Image));
        let mut img = template_sample();
        let f = img
            .decls
            .iter()
            .position(|d| matches!(d.payload, Payload::Function { .. }))
            .expect("a function record") as u32;
        let int = QRef { ty: kiln_ast::types::BuiltinType::Int as u32, quals: 0 };
        img.written_decls = vec![(f, int)];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));
        let corrupt: [Corrupt; 3] = [
            ("duplicate", |i| i.written_decls.push(i.written_decls[0])),
            ("not var or fn", |i| i.written_decls[0].0 = 0),
            ("type out of range", |i| i.written_decls[0].1.ty = 9999),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(&mut bad);
            assert!(decode(&encode(&bad)).is_err(), "{what}");
        }
    }

    /// spec/ast.md §4.2, spec/modules.md §11.11 (WP-3690):
    /// `decl_qualifiers` round-trips; a duplicate record, out-of-range
    /// record, empty step list, or out-of-range type step is rejected.
    #[test]
    fn decl_qualifiers_round_trip() {
        type Corrupt = (&'static str, fn(&mut Image));
        let mut img = template_sample();
        let t = QRef { ty: BUILTINS + 1 + 3, quals: 0 };
        let f = img
            .decls
            .iter()
            .position(|d| matches!(d.payload, Payload::Function { .. }))
            .expect("a function record") as u32;
        img.decl_qualifiers = vec![(f, vec![NnsRec::Ty(t, false)])];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));
        let corrupt: [Corrupt; 4] = [
            ("duplicate", |i| {
                let row = i.decl_qualifiers[0].clone();
                i.decl_qualifiers.push(row);
            }),
            ("record out of range", |i| i.decl_qualifiers[0].0 = 9999),
            ("empty steps", |i| i.decl_qualifiers[0].1.clear()),
            ("type step out of range", |i| {
                i.decl_qualifiers[0].1 = vec![NnsRec::Ty(QRef { ty: 9999, quals: 0 }, false)];
            }),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(&mut bad);
            assert!(decode(&encode(&bad)).is_err(), "{what}");
        }
    }

    /// spec/ast.md §4.2, spec/modules.md §11.11 (WP-3721):
    /// `explicit_inst_qualifiers` round-trips (both qualified and unqualified
    /// `Vec::new()` entries); a duplicate record, out-of-range record, empty
    /// list, or out-of-range type step is rejected.
    #[test]
    fn explicit_inst_qualifiers_round_trip() {
        type Corrupt = (&'static str, fn(&mut Image));
        let mut img = template_sample();
        let t = QRef { ty: BUILTINS + 1 + 3, quals: 0 };
        let f = img
            .decls
            .iter()
            .position(|d| matches!(d.payload, Payload::Function { .. }))
            .expect("a function record") as u32;
        img.explicit_inst_qualifiers =
            vec![(f, vec![(10, vec![NnsRec::Ty(t, false)]), (20, vec![])])];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));
        let corrupt: [Corrupt; 4] = [
            ("duplicate", |i| {
                let row = i.explicit_inst_qualifiers[0].clone();
                i.explicit_inst_qualifiers.push(row);
            }),
            ("record out of range", |i| i.explicit_inst_qualifiers[0].0 = 9999),
            ("empty list", |i| i.explicit_inst_qualifiers[0].1.clear()),
            ("type step out of range", |i| {
                i.explicit_inst_qualifiers[0].1[0].1 =
                    vec![NnsRec::Ty(QRef { ty: 9999, quals: 0 }, false)];
            }),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(&mut bad);
            assert!(decode(&encode(&bad)).is_err(), "{what}");
        }
    }

    /// spec/ast.md §8.3, spec/modules.md §11.11 (WP-3766):
    /// `spec_written_args` round-trips; a duplicate record, out-of-range
    /// record, empty list, out-of-range type argument, or out-of-range
    /// expression section is rejected.
    #[test]
    fn spec_written_args_round_trip() {
        type Corrupt = (&'static str, fn(&mut Image));
        let mut img = template_sample();
        let t = QRef { ty: BUILTINS + 1 + 3, quals: 0 };
        let f = img
            .decls
            .iter()
            .position(|d| matches!(d.payload, Payload::Function { .. }))
            .expect("a function record") as u32;
        img.spec_written_args =
            vec![(f, vec![(10, vec![ArgRec::Type(t)]), (20, vec![ArgRec::Type(t)])])];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));
        let corrupt: [Corrupt; 5] = [
            ("duplicate", |i| {
                let row = i.spec_written_args[0].clone();
                i.spec_written_args.push(row);
            }),
            ("record out of range", |i| i.spec_written_args[0].0 = 9999),
            ("empty list", |i| i.spec_written_args[0].1.clear()),
            ("type arg out of range", |i| {
                i.spec_written_args[0].1[0].1 = vec![ArgRec::Type(QRef { ty: 9999, quals: 0 })];
            }),
            ("expr section out of range", |i| {
                i.spec_written_args[0].1[0].1 = vec![ArgRec::Expr(9999, false)];
            }),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(&mut bad);
            assert!(decode(&encode(&bad)).is_err(), "{what}");
        }
    }

    /// spec/ast.md §8.3, spec/modules.md §11.11 (WP-3784):
    /// `explicit_inst_types` round-trips; a duplicate record, out-of-range
    /// record, empty list, or out-of-range type ref is rejected.
    #[test]
    fn explicit_inst_types_round_trip() {
        type Corrupt = (&'static str, fn(&mut Image));
        let mut img = template_sample();
        let t = QRef { ty: BUILTINS + 1 + 3, quals: 0 };
        let f = img
            .decls
            .iter()
            .position(|d| matches!(d.payload, Payload::Function { .. }))
            .expect("a function record") as u32;
        img.explicit_inst_types = vec![(f, vec![(10, t), (20, t)])];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));
        let corrupt: [Corrupt; 4] = [
            ("duplicate", |i| {
                let row = i.explicit_inst_types[0].clone();
                i.explicit_inst_types.push(row);
            }),
            ("record out of range", |i| i.explicit_inst_types[0].0 = 9999),
            ("empty list", |i| i.explicit_inst_types[0].1.clear()),
            ("type ref out of range", |i| {
                i.explicit_inst_types[0].1[0].1 = QRef { ty: 9999, quals: 0 };
            }),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(&mut bad);
            assert!(decode(&encode(&bad)).is_err(), "{what}");
        }
    }
}
