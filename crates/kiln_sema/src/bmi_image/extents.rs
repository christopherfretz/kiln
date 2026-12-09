//! The declaration extents of the image's records (spec/ast.md §19.6,
//! spec/modules.md §11.11; WP-2090).
//!
//! When the module unit was parsed with the declaration-extent table on,
//! each record whose declaration has a row carries it, and so does each
//! parameter of a function record (by its position): its eleven locations
//! in the image's location space ([`NONE`] for an invalid one) and how
//! it ends. A declaration inside a body (a local, a lambda's parameter, a
//! block-scope class and its members, a structured binding, a condition
//! or init-statement's variable) has a record of its own once a carried
//! body names it, and so its row; a requires-expression's parameter,
//! which has no record, is carried by its index in the image's
//! requires-expression parameters ([`REQ`]; WP-2091). The importer gives
//! the declaration it builds for the record the same row, mapped back to
//! its own locations, when its own table is on. A template whose
//! pattern's row is the same shares it again.
//!
//! The unit's module declaration has a row of its own kind
//! ([`ModuleDeclExtent`]). An importer that replays the image's preamble
//! (a partition, a unit with imports) records it, and the rows of the
//! preamble's import declarations, by preprocessing; an image without a
//! preamble carries it, and the importer gives it to the module
//! declaration it enters.
//!
//! A row's written attributes ([`WrittenAttr`], an explicit
//! instantiation's; WP-2541) follow the rows: each names its row by the
//! row's index in the section, with its kind, syntax and two locations.
//! Then the header of each namespace opening record ([`NamespaceHead`],
//! WP-3850): the record, its `namespace` and `inline` keywords' locations
//! and its flags.

use super::{Image, NONE, Rd, Res, W, Wr, Writer, bad};
use crate::Sema;
use kiln_ast::DeclId;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl_extents::{
    DeclEnd, DeclExtent, FileRange, FileRangeError, ModuleDeclExtent, ModuleDeclKind,
    NamespaceHead, WrittenAttr,
};
use kiln_source::{FileId, Loc, Span};

/// The locations of one row, in [`DeclExtent`] field order.
const LOCS: usize = 11;

/// The parameter position of a record's own row.
const OWN: u32 = NONE;

/// The record word of a requires-expression parameter's row, whose
/// position is the parameter's index in the requires section (WP-2091);
/// after every record's row.
const REQ: u32 = NONE - 1;

/// Pre-computed `decl_row_file_range` verdict carried per extent row
/// (spec/ast.md §19.10, spec/modules.md §11.11; WP-3875).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum RangeVerdict {
    /// `Ok(FileRange { file, start, end })` with `file` an index into
    /// `Image::files`.
    Ok { file: u32, start: u32, end: u32 },
    /// `Err(FileRangeError::NoExtent)`.
    NoExtent,
    /// `Err(FileRangeError::SpansFiles)`.
    SpansFiles,
    /// `Err(FileRangeError::MacroSpansFiles)`.
    MacroSpansFiles,
    /// `Err(FileRangeError::Synthetic)`.
    Synthetic,
    /// 1-byte compact `Ok`: the verdict equals the row's carried raw `full`
    /// span (both ends are non-macro locations in the same `SlocRec::File`
    /// record).
    OkSameAsFull,
    /// `Err(FileRangeError::Imported)`.
    Imported,
    /// `Err(FileRangeError::StaleFile)`.
    StaleFile,
}

/// One row: (record, parameter position or [`OWN`], locations, end,
/// file-range verdict).
type Entry = (u32, u32, [u32; LOCS], u8, RangeVerdict);

/// The bit of an entry's end byte that makes it a later row of the
/// declaration the entry before it is a row of (a declaration written more
/// than once under one id, spec/ast.md §19.1; WP-2470).
const LATER: u8 = 0x80;

/// The locations of a module declaration's row, in
/// [`ModuleDeclExtent`] field order (seven spans).
const MLOCS: usize = 14;

/// A row's written attribute: (the row's entry index, kind, syntax,
/// first location, last location).
type AttrEntry = (u32, u16, u8, u32, u32);

/// The section, ascending by record and position.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Extents {
    pub(super) entries: Vec<Entry>,
    /// The module declaration's row, in an image without a preamble.
    module: Option<[u32; MLOCS]>,
    /// The rows' written attributes, ascending by entry, a row's in
    /// source order.
    attrs: Vec<AttrEntry>,
    /// The namespace opening records' headers: (record, `namespace`,
    /// `inline` or [`NONE`], `rbrace` or [`NONE`], flags), ascending by
    /// record (WP-3850, WP-3875).
    heads: Vec<(u32, u32, u32, u32, u8)>,
}

fn module_locs_of(e: &ModuleDeclExtent) -> [Loc; MLOCS] {
    let mut out = [Loc::INVALID; MLOCS];
    let spans = [e.full, e.export, e.keyword, e.name, e.partition, e.attrs, e.semi];
    for (k, s) in spans.into_iter().enumerate() {
        out[2 * k] = s.lo;
        out[2 * k + 1] = s.hi;
    }
    out
}

fn locs_of(e: &DeclExtent) -> [Loc; LOCS] {
    [
        e.full.lo,
        e.full.hi,
        e.own.lo,
        e.own.hi,
        e.name.lo,
        e.name.hi,
        e.qual,
        e.body.lo,
        e.body.hi,
        e.specs_end,
        e.locus,
    ]
}

fn end_code(e: DeclEnd) -> u8 {
    match e {
        DeclEnd::Other => 0,
        DeclEnd::Semi => 1,
        DeclEnd::Brace => 2,
    }
}

impl Writer<'_, '_, '_> {
    /// Lists the extents of every record written (after the last record
    /// is). A location the image cannot carry fails the record, as any
    /// other of its locations does.
    pub(super) fn extents_section(&mut self) -> W<()> {
        let table = &self.s.ast.decl_extents;
        if !table.is_on() {
            return Ok(());
        }
        // The module declaration, which an importer of an image without
        // a preamble does not preprocess.
        if self.img.preamble == NONE
            && let Some(m) =
                table.module_decls().iter().find(|m| m.kind == ModuleDeclKind::Module).copied()
        {
            let mut locs = [NONE; MLOCS];
            for (slot, l) in locs.iter_mut().zip(module_locs_of(&m)) {
                if l.is_valid() {
                    *slot = self
                        .loc(l)
                        .map_err(|_| "a module declaration extent the image does not carry")?;
                }
            }
            self.img.extents.module = Some(locs);
        }
        let mut recs: Vec<(u32, DeclId)> = self.recs.iter().map(|(&d, &i)| (i, d)).collect();
        recs.sort_unstable();
        let mut out = Vec::new();
        let mut attrs = Vec::new();
        let mut heads = Vec::new();
        for (i, d) in recs {
            if let Some(h) = self.s.ast.decl_extents.namespace_head(d) {
                let kw = self.loc(h.namespace_kw);
                let inl = h.inline().map_or(Ok(NONE), |l| self.loc(l));
                let rb = h.rbrace().map_or(Ok(NONE), |l| self.loc(l));
                match (kw, inl, rb) {
                    (Ok(kw), Ok(inl), Ok(rb)) => heads.push((i, kw, inl, rb, h.flags)),
                    _ => self.miss(i, "a namespace header the image does not carry")?,
                }
            }
            let ast = &self.s.ast;
            let params: Vec<DeclId> = match ast.decls.function(d) {
                Some(fd) => ast.lists.iter::<DeclId>(fd.params).collect(),
                None => Vec::new(),
            };
            let rows = params.into_iter().zip(0u32..).chain(std::iter::once((d, OWN)));
            for (x, k) in rows {
                let table = &self.s.ast.decl_extents;
                let es: Vec<DeclExtent> = table.rows_of(x).copied().collect();
                for (n, e) in es.iter().enumerate() {
                    let later = if n == 0 { 0 } else { LATER };
                    let locs = self.extent_locs(e);
                    let verdict = self
                        .extent_verdict(
                            e,
                            self.s.ast.decl_extents.decl_row_file_range(x, n, self.s.diags.sm()),
                        )
                        .ok();
                    match (locs, verdict) {
                        (Some(locs), Some(v)) => out.push((i, k, locs, end_code(e.end) | later, v)),
                        _ => self.miss(i, "a declaration extent the image does not carry")?,
                    }
                    let at = u32::try_from(out.len() - 1).unwrap_or(NONE);
                    let was: Vec<WrittenAttr> = self.s.ast.decl_extents.row_attrs(x, n).collect();
                    for a in was {
                        match (self.loc(a.span.lo), self.loc(a.span.hi)) {
                            (Ok(lo), Ok(hi)) => {
                                attrs.push((at, a.kind.0, a.syntax as u8, lo, hi));
                            }
                            _ => self.miss(i, "a written attribute the image does not carry")?,
                        }
                    }
                }
            }
        }
        // The requires-expression parameters, by section index.
        let mut params: Vec<(u32, DeclId)> =
            self.bs.req.params.iter().map(|(&d, &k)| (k, d)).collect();
        params.sort_unstable();
        for (k, x) in params {
            let Some(e) = self.s.ast.decl_extents.get(x).copied() else { continue };
            let locs = self.extent_locs(&e);
            let verdict = self
                .extent_verdict(&e, self.s.ast.decl_extents.decl_file_range(x, self.s.diags.sm()))
                .ok();
            match (locs, verdict) {
                (Some(locs), Some(v)) => out.push((REQ, k, locs, end_code(e.end), v)),
                _ => self.miss(NONE, "a declaration extent the image does not carry")?,
            }
        }
        self.img.extents.entries = out;
        self.img.extents.attrs = attrs;
        self.img.extents.heads = heads;
        Ok(())
    }

    /// Encodes a row's file-range verdict into the image's file table, using
    /// the 1-byte [`RangeVerdict::OkSameAsFull`] tag when an `Ok` verdict
    /// equals `e.full`'s raw file range.
    fn extent_verdict(
        &self,
        e: &DeclExtent,
        v: Result<FileRange, FileRangeError>,
    ) -> W<RangeVerdict> {
        match v {
            Ok(r) => {
                let sm = self.s.diags.sm();
                if e.full.lo.is_file()
                    && e.full.hi.is_file()
                    && sm.offset_of(e.full.lo) == Some((r.file, r.start))
                    && sm.offset_of(e.full.hi) == Some((r.file, r.end))
                    && sm.same_entry_distance(e.full.lo, e.full.hi) == Some(r.end - r.start)
                {
                    Ok(RangeVerdict::OkSameAsFull)
                } else {
                    let file = self.file_ix(r.file)?;
                    Ok(RangeVerdict::Ok { file, start: r.start, end: r.end })
                }
            }
            Err(FileRangeError::NoExtent) => Ok(RangeVerdict::NoExtent),
            Err(FileRangeError::SpansFiles) => Ok(RangeVerdict::SpansFiles),
            Err(FileRangeError::MacroSpansFiles) => Ok(RangeVerdict::MacroSpansFiles),
            Err(FileRangeError::Synthetic) => Ok(RangeVerdict::Synthetic),
            Err(FileRangeError::Imported) => Ok(RangeVerdict::Imported),
            Err(FileRangeError::StaleFile) => Ok(RangeVerdict::StaleFile),
        }
    }

    /// The image offsets of `e`'s locations; `None` when one cannot be
    /// carried.
    fn extent_locs(&self, e: &DeclExtent) -> Option<[u32; LOCS]> {
        let mut locs = [NONE; LOCS];
        for (slot, l) in locs.iter_mut().zip(locs_of(e)) {
            if l.is_valid() {
                *slot = self.loc(l).ok()?;
            }
        }
        Some(locs)
    }
}

/// The bit of the row count that says a module declaration's row
/// follows the rows (so an image without one keeps the bytes it had).
const HAS_MODULE: u32 = 0x8000_0000;

pub(super) fn encode_extents(w: &mut Wr, s: &Extents) {
    let n = u32::try_from(s.entries.len()).unwrap_or(HAS_MODULE - 1).min(HAS_MODULE - 1);
    w.u32(n | if s.module.is_some() { HAS_MODULE } else { 0 });
    for (i, k, locs, end, verdict) in &s.entries {
        w.u32(*i);
        w.u32(*k);
        for &o in locs {
            w.u32(o);
        }
        w.u8(*end);
        match *verdict {
            RangeVerdict::Ok { file, start, end } => {
                w.u8(0);
                w.u32(file);
                w.u32(start);
                w.u32(end);
            }
            RangeVerdict::NoExtent => w.u8(1),
            RangeVerdict::SpansFiles => w.u8(2),
            RangeVerdict::MacroSpansFiles => w.u8(3),
            RangeVerdict::Synthetic => w.u8(4),
            RangeVerdict::OkSameAsFull => w.u8(5),
            RangeVerdict::Imported => w.u8(6),
            RangeVerdict::StaleFile => w.u8(7),
        }
    }
    for &o in s.module.iter().flatten() {
        w.u32(o);
    }
    w.u32(u32::try_from(s.attrs.len()).unwrap_or(u32::MAX));
    for &(r, kind, syntax, lo, hi) in &s.attrs {
        w.u32(r);
        w.u32(u32::from(kind) | u32::from(syntax) << 16);
        w.u32(lo);
        w.u32(hi);
    }
    w.u32(u32::try_from(s.heads.len()).unwrap_or(u32::MAX));
    for &(i, kw, inl, rb, flags) in &s.heads {
        w.u32(i);
        w.u32(kw);
        w.u32(inl);
        w.u32(rb);
        w.u8(flags);
    }
}

pub(super) fn decode_extents(r: &mut Rd) -> Res<Extents> {
    let word = r.u32()?;
    let n = (word & !HAS_MODULE) as usize;
    if n.saturating_mul(4 * (LOCS + 2) + 2) > r.0.len() {
        return bad("length exceeds the section");
    }
    let mut entries = Vec::with_capacity(n);
    for _ in 0..n {
        let (i, k) = (r.u32()?, r.u32()?);
        let mut locs = [NONE; LOCS];
        for slot in &mut locs {
            *slot = r.u32()?;
        }
        let end = r.u8()?;
        let verdict = match r.u8()? {
            0 => RangeVerdict::Ok { file: r.u32()?, start: r.u32()?, end: r.u32()? },
            1 => RangeVerdict::NoExtent,
            2 => RangeVerdict::SpansFiles,
            3 => RangeVerdict::MacroSpansFiles,
            4 => RangeVerdict::Synthetic,
            5 => RangeVerdict::OkSameAsFull,
            6 => RangeVerdict::Imported,
            7 => RangeVerdict::StaleFile,
            _ => return bad("bad declaration extent file-range verdict"),
        };
        entries.push((i, k, locs, end, verdict));
    }
    let module = if word & HAS_MODULE == 0 {
        None
    } else {
        let mut locs = [NONE; MLOCS];
        for slot in &mut locs {
            *slot = r.u32()?;
        }
        Some(locs)
    };
    let na = r.u32()? as usize;
    if na.saturating_mul(16) > r.0.len() {
        return bad("length exceeds the section");
    }
    let mut attrs = Vec::with_capacity(na);
    for _ in 0..na {
        let row = r.u32()?;
        let ks = r.u32()?;
        let syntax = u8::try_from(ks >> 16).or_else(|_| bad("bad written attribute"))?;
        attrs.push((row, (ks & 0xffff) as u16, syntax, r.u32()?, r.u32()?));
    }
    let nh = r.u32()? as usize;
    if nh.saturating_mul(17) > r.0.len() {
        return bad("length exceeds the section");
    }
    let mut heads = Vec::with_capacity(nh);
    for _ in 0..nh {
        heads.push((r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u8()?));
    }
    Ok(Extents { entries, module, attrs, heads })
}

/// Checks that image locations `(lo, hi)` are a valid non-macro span within
/// a single `SlocRec::File` record (`start <= end <= f.len`).
fn full_file_range_ok(
    bases: &[u32],
    files: &[kiln_source::image_locs::FileRec],
    slocs: &[kiln_source::image_locs::SlocRec],
    lo: u32,
    hi: u32,
) -> bool {
    if lo == NONE || hi == NONE || lo > hi {
        return false;
    }
    let Some(idx) = bases.partition_point(|&b| b <= lo).checked_sub(1) else { return false };
    let Some(kiln_source::image_locs::SlocRec::File { file, .. }) = slocs.get(idx) else {
        return false;
    };
    let Some(f) = files.get(*file as usize) else { return false };
    let base = bases[idx];
    let (Some(start), Some(end)) = (lo.checked_sub(base), hi.checked_sub(base)) else {
        return false;
    };
    start <= end && end <= f.len
}

/// The section's records are in range and ascending, a parameter's
/// position is its function record's, and its ends known.
pub(super) fn validate_extents(img: &Image) -> Res<()> {
    let e = &img.extents.entries;
    let bases = if e.iter().any(|x| matches!(x.4, RangeVerdict::OkSameAsFull)) {
        match super::locs::validate(&img.files, &img.slocs) {
            Ok(b) => Some(b),
            Err(why) => return bad(why),
        }
    } else {
        None
    };
    let in_range = |i: u32, k: u32| match img.decls.get(i as usize) {
        None => i == REQ && (k as usize) < img.reqs.nparams,
        Some(_) if k == OWN => true,
        Some(d) => matches!(&d.payload, super::Payload::Function { params, .. }
            if (k as usize) < params.len()),
    };
    // A later row follows a row of the same declaration.
    let ascends = |a: &Entry, b: &Entry| {
        (a.0, a.1) < (b.0, b.1) && b.3 & LATER == 0 || (a.0, a.1) == (b.0, b.1) && b.3 & LATER != 0
    };
    let verdict_ok = |locs: &[u32; LOCS], v: RangeVerdict| match v {
        RangeVerdict::Ok { file, start, end } => {
            img.files.get(file as usize).is_some_and(|f| start <= end && end <= f.len)
        }
        RangeVerdict::OkSameAsFull => bases
            .as_deref()
            .is_some_and(|b| full_file_range_ok(b, &img.files, &img.slocs, locs[0], locs[1])),
        RangeVerdict::NoExtent
        | RangeVerdict::SpansFiles
        | RangeVerdict::MacroSpansFiles
        | RangeVerdict::Synthetic
        | RangeVerdict::Imported
        | RangeVerdict::StaleFile => true,
    };
    let ok = e
        .iter()
        .all(|&(i, k, ref locs, end, v)| in_range(i, k) && end & !LATER <= 2 && verdict_ok(locs, v))
        && e.first().is_none_or(|f| f.3 & LATER == 0)
        && e.windows(2).all(|w| ascends(&w[0], &w[1]))
        && (img.extents.module.is_none() || img.preamble == NONE)
        // A written attribute names a row (not a requires-expression
        // parameter's), in order, and a syntax.
        && img.extents.attrs.iter().all(|&(r, _, syntax, lo, hi)| {
            e.get(r as usize).is_some_and(|x| x.0 != REQ)
                && super::attrs::syntax_of(syntax).is_some()
                && lo != NONE
                && hi != NONE
        })
        && img.extents.attrs.windows(2).all(|w| w[0].0 <= w[1].0)
        // A namespace header names a namespace record, at most once, in
        // order, with its keyword and known flags (WP-3850, WP-3875).
        && img.extents.heads.iter().all(|&(i, kw, _, _, flags)| {
            img.decls.get(i as usize).is_some_and(|d| matches!(d.payload, super::Payload::Namespace))
                && kw != NONE
                && NamespaceHead::valid_flags(flags)
        })
        && img.extents.heads.windows(2).all(|w| w[0].0 < w[1].0);
    if ok { Ok(()) } else { bad("bad declaration extents") }
}

/// The section's locations, for the decoder's offset check.
pub(super) fn extent_offsets(img: &Image, offs: &mut Vec<u32>) {
    for (_, _, locs, _, _) in &img.extents.entries {
        offs.extend(locs.iter().copied().filter(|&o| o != NONE));
    }
    offs.extend(img.extents.module.iter().flatten().copied().filter(|&o| o != NONE));
    offs.extend(img.extents.attrs.iter().flat_map(|&(_, _, _, lo, hi)| [lo, hi]));
    offs.extend(
        img.extents
            .heads
            .iter()
            .flat_map(|&(_, kw, inl, rb, _)| [kw, inl, rb])
            .filter(|&o| o != NONE),
    );
}

impl Sema<'_, '_> {
    /// The row of the module declaration an image without a preamble
    /// enters, when the table is on.
    pub(super) fn image_module_extent(&mut self, img: &Image, at: impl Fn(u32) -> Loc) {
        let Some(locs) = &img.extents.module else { return };
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let l = |k: usize| if locs[k] == NONE { Loc::INVALID } else { at(locs[k]) };
        let sp = |k: usize| Span::new(l(2 * k), l(2 * k + 1));
        self.ast.decl_extents.push_module_decl(ModuleDeclExtent {
            full: sp(0),
            export: sp(1),
            keyword: sp(2),
            name: sp(3),
            partition: sp(4),
            attrs: sp(5),
            semi: sp(6),
            before: self.ast.decls.next_id().index(),
            kind: ModuleDeclKind::Module,
        });
    }

    /// Gives the built records `ids` their extents, when the table is on;
    /// then the requires-expression parameters `reqs` (built later, so
    /// a second call gives them theirs).
    pub(super) fn image_extents(
        &mut self,
        img: &Image,
        ids: &[DeclId],
        reqs: Option<&[DeclId]>,
        files: &[FileId],
        at: impl Fn(u32) -> Loc,
    ) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        // The namespace openings' headers (WP-3850, WP-3875), with the records.
        for &(i, kw, inl, rb, flags) in img.extents.heads.iter().filter(|_| reqs.is_none()) {
            let Some(&d) = ids.get(i as usize) else { continue };
            let inline_kw = if inl == NONE { Loc::INVALID } else { at(inl) };
            let rbrace = if rb == NONE { Loc::INVALID } else { at(rb) };
            let h = NamespaceHead { namespace_kw: at(kw), inline_kw, rbrace, flags };
            self.ast.decl_extents.set_namespace_head(d, h);
        }
        for (row, (i, k, locs, end, range_verdict)) in img.extents.entries.iter().enumerate() {
            if (*i == REQ) != reqs.is_some() {
                continue;
            }
            let d = if let Some(r) = reqs {
                match r.get(*k as usize) {
                    Some(&p) => p,
                    None => continue,
                }
            } else if *k == OWN {
                let Some(&f) = ids.get(*i as usize) else { continue };
                f
            } else {
                let Some(&f) = ids.get(*i as usize) else { continue };
                let p = self.ast.decls.function(f).map(|fd| fd.params);
                match p.and_then(|l| self.ast.lists.iter::<DeclId>(l).nth(*k as usize)) {
                    Some(p) => p,
                    None => continue,
                }
            };
            let l = |k: usize| if locs[k] == NONE { Loc::INVALID } else { at(locs[k]) };
            let e = DeclExtent {
                full: Span::new(l(0), l(1)),
                own: Span::new(l(2), l(3)),
                name: Span::new(l(4), l(5)),
                qual: l(6),
                body: Span::new(l(7), l(8)),
                specs_end: l(9),
                locus: l(10),
                end: match end & !LATER {
                    1 => DeclEnd::Semi,
                    2 => DeclEnd::Brace,
                    _ => DeclEnd::Other,
                },
                order_exempt: false,
            };
            let verdict = match *range_verdict {
                RangeVerdict::Ok { file, start, end } => {
                    let Some(&file) = files.get(file as usize) else { continue };
                    Ok(FileRange { file, start, end })
                }
                RangeVerdict::OkSameAsFull => {
                    let sm = self.diags.sm();
                    let (Some((f1, start)), Some((f2, end))) =
                        (sm.offset_of(e.full.lo), sm.offset_of(e.full.hi))
                    else {
                        continue;
                    };
                    if f1 != f2 || start > end {
                        continue;
                    }
                    Ok(FileRange { file: f1, start, end })
                }
                RangeVerdict::NoExtent => Err(FileRangeError::NoExtent),
                RangeVerdict::SpansFiles => Err(FileRangeError::SpansFiles),
                RangeVerdict::MacroSpansFiles => Err(FileRangeError::MacroSpansFiles),
                RangeVerdict::Synthetic => Err(FileRangeError::Synthetic),
                RangeVerdict::Imported => Err(FileRangeError::Imported),
                RangeVerdict::StaleFile => Err(FileRangeError::StaleFile),
            };
            let later = end & LATER != 0;
            let pattern = self.ast.template_info(d).and_then(|t| t.pattern);
            let table = &mut self.ast.decl_extents;
            match pattern {
                // A template shares its pattern's rows, the later ones too.
                Some(p)
                    if !later
                        && table.rows_of(p).next() == Some(&e)
                        && table.imported_file_range_at(p, 0) == Some(verdict) =>
                {
                    table.share(d, p);
                }
                Some(p) if later && table.shares(d, p) => {}
                _ => {
                    if later {
                        table.redeclare(d);
                    }
                    table.set(d, e);
                    // The row's written attributes (WP-2541); set the imported
                    // verdict afterward because `add_attr` clears any stale
                    // verdict on a mutated row.
                    let row = u32::try_from(row).unwrap_or(NONE);
                    let lo = img.extents.attrs.partition_point(|a| a.0 < row);
                    for &(_, kind, syntax, a, b) in
                        img.extents.attrs[lo..].iter().take_while(|a| a.0 == row)
                    {
                        let Some(syntax) = super::attrs::syntax_of(syntax) else { continue };
                        let span = Span::new(at(a), at(b));
                        table.add_attr(d, WrittenAttr { kind: AttrKind(kind), syntax, span });
                    }
                    table.set_imported_file_range(d, verdict);
                }
            }
        }
    }
}
