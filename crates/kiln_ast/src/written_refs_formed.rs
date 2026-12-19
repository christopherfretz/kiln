//! What the class or alias template-id of a row formed (spec/ast.md
//! §18.12.10 (b), WP-5450).
//!
//! A row whose written form is a simple-template-id naming a class
//! template, an alias template, a builtin type template or a template
//! template parameter (roles `Template`, `Nns`, `Base`, `MemInit`,
//! `Elaborated`, `SpecTarget`, and `Type` for a destructor name) records
//! the class or enumeration its canonical type denotes, or why there is
//! none. The record is written right after the row, from the type the
//! recording site already holds: it forms, completes and instantiates
//! nothing.
//!
//! Layout: one bit per row (`rows`) says "a template-id row"; a row with
//! the bit and no entry formed a dependent type. `classes` holds the
//! formed class or enumeration, `reasons` the rows that formed no class
//! or failed, each sorted by row. Recording off allocates nothing.

use super::{RefMark, RefRole, WrittenRefId, WrittenRefs};
use crate::ids::DeclId;
use crate::mem::MemRow;

/// What a class or alias template-id formed at a row's site (spec/ast.md
/// §18.12.10 (b), WP-5450): the class or enumeration its canonical type
/// denotes, or why there is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormedType {
    /// The canonical type's class (a class template specialization, found
    /// or declared, never defined or instantiated by the record) or
    /// enumeration.
    Class(DeclId),
    /// The canonical type depends on template parameters, or the record no
    /// longer vouches for the row (an in-place patch dropped it).
    Dependent,
    /// The canonical type is no class or enumeration (`template <class T>
    /// using P = T*;`).
    NoClass,
    /// Forming the type failed (diagnosed).
    Failed,
}

/// A `reasons` value: the canonical type is no class or enumeration.
pub(super) const FORMED_NO_CLASS: u8 = 0;
/// A `reasons` value: forming the type failed.
pub(super) const FORMED_FAILED: u8 = 1;

/// The per-row record (see the module documentation).
#[derive(Clone, Debug, Default)]
pub(super) struct FormedTable {
    /// Bit `i` of word `i / 64`: row `i` is a class or alias template-id
    /// row. No word past the last set bit's.
    pub(super) rows: Vec<u64>,
    /// The formed class or enumeration per row, strictly sorted by row.
    pub(super) classes: Vec<(WrittenRefId, DeclId)>,
    /// `FORMED_NO_CLASS` or `FORMED_FAILED` per row, strictly sorted by
    /// row.
    pub(super) reasons: Vec<(WrittenRefId, u8)>,
    /// The largest `classes` declaration index (rollback drops entries
    /// naming declarations made after the mark).
    pub(super) max_decl: u32,
}

impl FormedTable {
    fn has_bit(&self, i: usize) -> bool {
        self.rows.get(i / 64).is_some_and(|w| w >> (i % 64) & 1 != 0)
    }

    /// Drops the entry of row `id` from `v` (sorted by row).
    fn remove<T>(v: &mut Vec<(WrittenRefId, T)>, id: WrittenRefId) {
        if let Ok(k) = v.binary_search_by_key(&id, |e| e.0) {
            v.remove(k);
        }
    }

    /// Sets row `id`'s entry in `v` (sorted by row; an append when `id`
    /// is the newest).
    fn put<T>(v: &mut Vec<(WrittenRefId, T)>, id: WrittenRefId, x: T) {
        match v.last() {
            None => v.push((id, x)),
            Some(&(last, _)) if last < id => v.push((id, x)),
            _ => match v.binary_search_by_key(&id, |e| e.0) {
                Ok(k) => v[k].1 = x,
                Err(k) => v.insert(k, (id, x)),
            },
        }
    }
}

impl RefRole {
    /// Whether a row of this role can be the template-name of a class or
    /// alias template-id whose formed type is recorded (spec/ast.md
    /// §18.12.10 (b), WP-5450).
    #[must_use]
    pub const fn supports_formed(self) -> bool {
        matches!(
            self,
            Self::Template
                | Self::Nns
                | Self::Base
                | Self::MemInit
                | Self::Elaborated
                | Self::SpecTarget
                | Self::Type
        )
    }
}

impl WrittenRefs {
    /// Records what the template-id of row `id` formed (spec/ast.md
    /// §18.12.10 (b), WP-5450): nothing when recording is off or `id`'s
    /// role carries no template-id. A second record for the row replaces
    /// the first.
    pub fn note_formed(&mut self, id: WrittenRefId, formed: FormedType) {
        if !self.on || !self.entries.get(id.index()).is_some_and(|r| r.role.supports_formed()) {
            return;
        }
        let t = &mut self.formed;
        let i = id.index();
        if t.rows.len() <= i / 64 {
            t.rows.resize(i / 64 + 1, 0);
        }
        t.rows[i / 64] |= 1 << (i % 64);
        FormedTable::remove(&mut t.classes, id);
        FormedTable::remove(&mut t.reasons, id);
        match formed {
            FormedType::Class(d) => {
                t.max_decl = t.max_decl.max(d.index());
                FormedTable::put(&mut t.classes, id, d);
            }
            FormedType::Dependent => {}
            FormedType::NoClass => FormedTable::put(&mut t.reasons, id, FORMED_NO_CLASS),
            FormedType::Failed => FormedTable::put(&mut t.reasons, id, FORMED_FAILED),
        }
    }

    /// What the template-id of row `id` formed; `None` when the row is no
    /// class or alias template-id row (spec/ast.md §18.12.10 (b)).
    #[must_use]
    pub fn formed(&self, id: WrittenRefId) -> Option<FormedType> {
        let t = &self.formed;
        if !t.has_bit(id.index()) {
            return None;
        }
        if let Ok(k) = t.classes.binary_search_by_key(&id, |e| e.0) {
            return Some(FormedType::Class(t.classes[k].1));
        }
        Some(match t.reasons.binary_search_by_key(&id, |e| e.0) {
            Ok(k) if t.reasons[k].1 == FORMED_NO_CLASS => FormedType::NoClass,
            Ok(_) => FormedType::Failed,
            Err(_) => FormedType::Dependent,
        })
    }

    /// Every template-id row and what it formed, in row order.
    pub fn formed_rows(&self) -> impl Iterator<Item = (WrittenRefId, FormedType)> + '_ {
        let t = &self.formed;
        t.rows.iter().enumerate().flat_map(move |(w, &bits)| {
            (0..64).filter(move |b| bits >> b & 1 != 0).map(move |b| {
                let id = WrittenRefId::from_index(w * 64 + b);
                (id, self.formed(id).unwrap_or(FormedType::Dependent))
            })
        })
    }

    /// The one drop path for an in-place write to what row `id` names
    /// (`set_target`, `resolve`, `repoint`, `repoint_id`): the record no
    /// longer vouches for the formed type, so the row keeps its bit and
    /// loses its entry, and answers `Dependent` (fail closed: no key, and
    /// still a template-id row; spec/ast.md §18.12.10 (b)).
    pub(super) fn drop_formed(&mut self, id: WrittenRefId) {
        let t = &mut self.formed;
        if t.has_bit(id.index()) {
            FormedTable::remove(&mut t.classes, id);
            FormedTable::remove(&mut t.reasons, id);
        }
    }

    /// `set_role` to a role that carries no template-id: the row is no
    /// template-id row any more, so it loses its bit as well (no caller
    /// does this today; the roles given later, `Base`, `MemInit` and
    /// `Elaborated`, keep the record).
    pub(super) fn forget_formed(&mut self, id: WrittenRefId) {
        self.drop_formed(id);
        let t = &mut self.formed;
        let i = id.index();
        if let Some(w) = t.rows.get_mut(i / 64) {
            *w &= !(1u64 << (i % 64));
        }
        while t.rows.last() == Some(&0) {
            t.rows.pop();
        }
    }

    /// Drops the records of the rows after rollback mark `m`, and the
    /// class entries naming declarations made after it (their rows then
    /// answer `Dependent`).
    pub(super) fn truncate_formed(&mut self, m: RefMark) {
        let t = &mut self.formed;
        if t.rows.is_empty() {
            return;
        }
        let n = m.entries as usize;
        let k = t.classes.partition_point(|e| e.0.index() < n);
        t.classes.truncate(k);
        let k = t.reasons.partition_point(|e| e.0.index() < n);
        t.reasons.truncate(k);
        if t.max_decl > m.decls {
            t.classes.retain(|e| e.1.index() <= m.decls);
            t.max_decl = t.classes.iter().map(|e| e.1.index()).max().unwrap_or(0);
        }
        let words = n.div_ceil(64);
        if t.rows.len() > words {
            t.rows.truncate(words);
        }
        if !n.is_multiple_of(64)
            && let Some(w) = t.rows.get_mut(n / 64)
        {
            *w &= (1u64 << (n % 64)) - 1;
        }
        while t.rows.last() == Some(&0) {
            t.rows.pop();
        }
    }

    /// Memory report row for the formed-type record (`None` when there is
    /// none).
    #[must_use]
    pub fn formed_mem_row(&self) -> Option<MemRow> {
        let t = &self.formed;
        if t.rows.is_empty() {
            return None;
        }
        let w = size_of::<u64>() as u64;
        let c = size_of::<(WrittenRefId, DeclId)>() as u64;
        let r = size_of::<(WrittenRefId, u8)>() as u64;
        let count = t.rows.iter().map(|w| u64::from(w.count_ones())).sum();
        let live =
            t.rows.len() as u64 * w + t.classes.len() as u64 * c + t.reasons.len() as u64 * r;
        let reserved = t.rows.capacity() as u64 * w
            + t.classes.capacity() as u64 * c
            + t.reasons.capacity() as u64 * r;
        Some(MemRow::new("written_refs.formed", count, live, reserved))
    }
}

impl FormedTable {
    /// Rebuilds the record from a snapshot's fields (spec/ast.md §18.10.1),
    /// checking it against the carried `entries`: every word within the
    /// table and the last non-zero, every marked row of a role that
    /// carries a template-id, each entry list strictly sorted, on a
    /// marked row, and in one list only.
    pub(super) fn from_section(
        rows: Vec<u64>,
        classes: Vec<(WrittenRefId, DeclId)>,
        reasons: Vec<(WrittenRefId, u8)>,
        entries: &[super::WrittenRef],
    ) -> Result<Self, &'static str> {
        const BAD: &str =
            "a formed-type record out of order, out of range, or on an invalid written reference";
        let n = entries.len();
        let t = Self {
            max_decl: classes.iter().map(|e| e.1.index()).max().unwrap_or(0),
            rows,
            classes,
            reasons,
        };
        if t.rows.len() > n.div_ceil(64) || t.rows.last() == Some(&0) {
            return Err(BAD);
        }
        if !n.is_multiple_of(64)
            && t.rows.len() == n.div_ceil(64)
            && t.rows[n / 64] >> (n % 64) != 0
        {
            return Err(BAD);
        }
        let marked_ok = t.rows.iter().enumerate().all(|(w, &bits)| {
            (0..64)
                .filter(|b| bits >> b & 1 != 0)
                .all(|b| entries.get(w * 64 + b).is_some_and(|r| r.role.supports_formed()))
        });
        let ok = marked_ok
            && t.classes.windows(2).all(|w| w[0].0 < w[1].0)
            && t.reasons.windows(2).all(|w| w[0].0 < w[1].0)
            && t.classes.iter().all(|e| t.has_bit(e.0.index()))
            && t.reasons.iter().all(|e| {
                t.has_bit(e.0.index())
                    && (e.1 == FORMED_NO_CLASS || e.1 == FORMED_FAILED)
                    && t.classes.binary_search_by_key(&e.0, |c| c.0).is_err()
            });
        if !ok {
            return Err(BAD);
        }
        Ok(t)
    }
}
