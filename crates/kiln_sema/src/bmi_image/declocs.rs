//! Selected written declarator locations in the
//! declaration image (spec/modules.md §11.11, "Templates as patterns",
//! WP-1283).
//!
//! Sema keeps, beside a declaration of dependent type, where its first
//! type-specifier, its outermost `&`/`&&` and its innermost `*`/`[` were
//! written ([`Sema::type_spec_locs`], [`Sema::ref_locs`],
//! [`Sema::inner_chunk_locs`]): an instantiation that forms an invalid
//! type is diagnosed there (`T arr[2]` with `T = void`, at the `[`). The
//! image lists them per record, so an imported pattern's instantiation
//! reports what replay reports.
//! Explicitly defaulted functions carry their declarator end for the
//! synthesized special-member body's extent (WP-4548).

use super::{Image, Payload, Rd, Res, W, Wr, Writer, bad, fn_spec};
use crate::Sema;
use kiln_ast::DeclId;
use kiln_ast::decl::{DeclKind, Defaulted};
use kiln_source::Loc;

const TYPE_SPEC: u8 = 0;
const REF: u8 = 1;
const CHUNK: u8 = 2;
const DEFAULTED_END: u8 = 3;
const USING_BEGIN: u8 = 4;

/// The section: (record, kind, location), ascending by record and kind.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct DeclLocs {
    entries: Vec<(u32, u8, u32)>,
}

impl Writer<'_, '_, '_> {
    /// Lists the side locations of every record written (after the
    /// records, before the roots).
    pub(super) fn decl_locs(&mut self) -> W<()> {
        let mut recs: Vec<(u32, DeclId)> = self.recs.iter().map(|(&d, &i)| (i, d)).collect();
        recs.sort_unstable();
        let mut out = Vec::new();
        for (i, d) in recs {
            self.collect_decl_locs(i, d, &mut out)?;
        }
        self.img.declocs.entries = out;
        Ok(())
    }

    /// Adds the side locations of records `recs`, written after
    /// [`Writer::decl_locs`] ran (WP-1350: closure types and local
    /// classes, written when a body names them).
    pub(super) fn more_decl_locs(&mut self, recs: &[(u32, DeclId)]) -> W<()> {
        let mut out = std::mem::take(&mut self.img.declocs.entries);
        for &(i, d) in recs {
            self.collect_decl_locs(i, d, &mut out)?;
        }
        // A tag written while `collect` ran is listed already.
        out.sort_by_key(|&(i, k, _)| (i, k));
        out.dedup_by_key(|e| (e.0, e.1));
        self.img.declocs.entries = out;
        Ok(())
    }

    fn collect_decl_locs(&mut self, i: u32, d: DeclId, out: &mut Vec<(u32, u8, u32)>) -> W<()> {
        let s = self.s;
        let end = s.ast.decls.cold.declarator_end.get(d).filter(|_| {
            s.ast.decls.function(d).is_some_and(|f| f.spec.defaulted() == Defaulted::Explicit)
        });
        let using_begin = s.ast.decls.cold.begin_loc.get(d).filter(|_| {
            matches!(
                s.ast.decls.get(d).kind(),
                DeclKind::Using
                    | DeclKind::UnresolvedUsingValue
                    | DeclKind::UnresolvedUsingTypename
                    | DeclKind::UsingEnum
            )
        });
        for (kind, loc) in [
            (TYPE_SPEC, s.type_spec_locs.get(&d)),
            (REF, s.ref_locs.get(&d)),
            (CHUNK, s.inner_chunk_locs.get(&d)),
            (DEFAULTED_END, end),
            (USING_BEGIN, using_begin),
        ] {
            let Some(&loc) = loc else { continue };
            match self.loc(loc) {
                Ok(offset) => out.push((i, kind, offset)),
                Err(_) => self.miss(i, "a declarator location the image does not carry")?,
            }
        }
        Ok(())
    }
}

pub(super) fn encode_decl_locs(w: &mut Wr, s: &DeclLocs) {
    w.len(s.entries.len());
    for &(i, k, o) in &s.entries {
        w.u32(i);
        w.u8(k);
        w.u32(o);
    }
}

pub(super) fn decode_decl_locs(r: &mut Rd) -> Res<DeclLocs> {
    let n = r.count(9)?;
    let mut entries = Vec::with_capacity(n);
    for _ in 0..n {
        entries.push((r.u32()?, r.u8()?, r.u32()?));
    }
    Ok(DeclLocs { entries })
}

/// The section's records and kinds are in range and ascending.
pub(super) fn validate_decl_locs(img: &Image) -> Res<()> {
    let e = &img.declocs.entries;
    let ok = e.iter().all(|&(i, k, _)| {
        img.decls.get(i as usize).is_some_and(|decl| match k {
            TYPE_SPEC | REF | CHUNK => true,
            DEFAULTED_END => matches!(
                decl.payload,
                Payload::Function { spec, .. }
                    if fn_spec(spec).is_some_and(|s| s.defaulted() == Defaulted::Explicit)
            ),
            USING_BEGIN => matches!(
                decl.payload,
                Payload::Using { .. } | Payload::DepUsing { .. } | Payload::UsingEnum { .. }
            ),
            _ => false,
        })
    }) && e.windows(2).all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1));
    if ok { Ok(()) } else { bad("bad declarator locations") }
}

/// The section's locations, for the decoder's offset check.
pub(super) fn decl_loc_offsets(img: &Image, offs: &mut Vec<u32>) {
    offs.extend(img.declocs.entries.iter().map(|e| e.2));
}

impl Sema<'_, '_> {
    /// Records the side locations of the built records `ids`.
    pub(super) fn image_decl_locs(&mut self, img: &Image, ids: &[DeclId], at: impl Fn(u32) -> Loc) {
        for &(i, k, o) in &img.declocs.entries {
            let Some(&d) = ids.get(i as usize) else { continue };
            if k == DEFAULTED_END {
                let _ = self.ast.decls.cold.declarator_end.insert(d, at(o));
                continue;
            }
            if k == USING_BEGIN {
                let _ = self.ast.decls.cold.begin_loc.insert(d, at(o));
                continue;
            }
            let m = match k {
                TYPE_SPEC => &mut self.type_spec_locs,
                REF => &mut self.ref_locs,
                _ => &mut self.inner_chunk_locs,
            };
            m.insert(d, at(o));
        }
    }
}
