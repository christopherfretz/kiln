//! Operator name searches (spec/ast.md §18.13.10, WP-3849): for each
//! `operator` row of the main and the per-specialization tables, the
//! operator names overload resolution searched for the expression
//! ([over.match.oper]/3-4), which searches ran for each name (member
//! candidates in the first operand's class, in the second operand's class
//! for the reversed candidates, unqualified non-member lookup,
//! argument-dependent lookup), and per name the declarations
//! argument-dependent lookup found.
//!
//! The names are implied by the operator as written and the language
//! mode (a fixed table, [`search_names`]), so a record is the operator, a
//! bitmask of the searches and two found-set ids (the table's existing
//! pool, §18.12). Records are interned (one copy per distinct record) and
//! attached to rows by two sorted side vectors; off, nothing here
//! allocates.

use std::collections::HashMap;
use std::num::NonZeroU32;

use super::{FoundSetId, SpecRefId, WrittenRefId, WrittenRefs};
use crate::names::OverloadedOperator as OO;

/// [`OperSearch::bits`]: member candidates were looked up in the class of
/// the first operand ([over.match.oper]/3.1).
pub const SEARCH_MEMBER: u8 = 1;
/// [`OperSearch::bits`]: member candidates of the reversed form `y @ x`
/// were looked up in the class of the second operand ([over.match.oper]/3.4.2,
/// /3.4.4 applying /3.1 to the reversed expression).
pub const SEARCH_MEMBER_REVERSED: u8 = 2;
/// [`OperSearch::bits`]: non-member candidates by unqualified lookup
/// ([over.match.oper]/3.2), at the template definition for a dependent
/// operator ([temp.dep.candidate]/1).
pub const SEARCH_UNQUALIFIED: u8 = 4;
/// [`OperSearch::bits`]: non-member candidates by argument-dependent
/// lookup ([over.match.oper]/3.2, [basic.lookup.argdep]); the found
/// declarations are [`OperSearch::adl_found`].
pub const SEARCH_ADL: u8 = 8;
/// Every search bit of one name.
pub const SEARCH_ALL: u8 = 15;

/// The operator names an operator expression written with `op` searches
/// ([over.match.oper]/3.4): `op` itself, then with `rewrites` (C++20 and
/// later, a binary comparison) the operator whose functions are its
/// rewrite targets: `operator==` for `!=` (/3.4.3), `operator<=>` for
/// `<`, `>`, `<=` and `>=` (/3.4.1). `==` and `<=>` have reversed
/// candidates of their own name only (/3.4.2, /3.4.4).
pub fn search_names(op: OO, rewrites: bool) -> [Option<OO>; 2] {
    let second = match op {
        OO::ExclaimEqual if rewrites => Some(OO::EqualEqual),
        OO::Less | OO::Greater | OO::LessEqual | OO::GreaterEqual if rewrites => {
            Some(OO::Spaceship)
        }
        _ => None,
    };
    [Some(op), second]
}

/// Whether candidates named `name` have synthesized reversed forms
/// ([over.match.oper]/3.4.2, /3.4.4: `operator==` and `operator<=>`).
pub fn search_reversible(name: OO) -> bool {
    matches!(name, OO::EqualEqual | OO::Spaceship)
}

/// What overload resolution of one operator expression searched
/// (spec/ast.md §18.13.10; 12 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct OperSearch {
    /// The operator as written (`!=` for a `!=` rewritten to `==`; the
    /// comparison with zero of a rewritten relational operator is an
    /// operator expression of its own, with the written operator).
    pub op: OO,
    /// The search bits ([`SEARCH_MEMBER`], [`SEARCH_MEMBER_REVERSED`],
    /// [`SEARCH_UNQUALIFIED`], [`SEARCH_ADL`]) of the first name in the
    /// low nibble and of the second in the high nibble. A name with no
    /// bit was not searched (before C++20 there is no second name).
    pub mask: u8,
    /// Per name, the declarations argument-dependent lookup found (an
    /// interned found set, `how` [`RefLookup::Adl`](super::RefLookup::Adl),
    /// no flags), when it ran.
    pub adl: [Option<FoundSetId>; 2],
}

impl OperSearch {
    /// The searched names with their bits and their argument-dependent
    /// found sets, in table order (the operator, then its rewrite target).
    pub fn names(&self) -> impl Iterator<Item = (OO, u8, Option<FoundSetId>)> + '_ {
        let names = search_names(self.op, true);
        (0..2).filter_map(move |i| {
            let bits = (self.mask >> (4 * i)) & SEARCH_ALL;
            let name = names[i]?;
            (bits != 0).then_some((name, bits, self.adl[i]))
        })
    }

    /// The bits of the name in slot `i` (0: the operator, 1: its rewrite
    /// target).
    pub fn bits(&self, i: usize) -> u8 {
        if i < 2 { (self.mask >> (4 * i)) & SEARCH_ALL } else { 0 }
    }

    /// The found set of the declarations argument-dependent lookup found
    /// for the name in slot `i`.
    pub fn adl_found(&self, i: usize) -> Option<FoundSetId> {
        self.adl.get(i).copied().flatten()
    }

    /// Whether the record is well formed: a known second name only where
    /// the table has one, a found set only with [`SEARCH_ADL`].
    pub fn is_valid(&self, nsets: usize) -> bool {
        let names = search_names(self.op, true);
        (0..2).all(|i| {
            let bits = self.bits(i);
            (bits == 0 || names[i].is_some())
                && (bits & SEARCH_ADL != 0 || self.adl[i].is_none())
                && self.adl[i].is_none_or(|s| s.index() < nsets)
        })
    }
}

/// The id of an interned search record (index + 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct OperSearchId(pub(super) NonZeroU32);

impl OperSearchId {
    /// The record's index in interning order.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(super) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("search records exhausted");
        OperSearchId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// The search records and the rows that have one.
#[derive(Clone, Debug, Default)]
pub(super) struct SearchTable {
    /// The interned records, by `OperSearchId` index.
    pub(super) pool: Vec<OperSearch>,
    /// The records by content (rebuilt after a restore).
    pub(super) index: HashMap<OperSearch, OperSearchId>,
    /// The main table's rows, sorted by entry.
    pub(super) rows: Vec<(WrittenRefId, OperSearchId)>,
    /// The per-specialization rows, sorted by row.
    pub(super) spec_rows: Vec<(SpecRefId, OperSearchId)>,
}

/// Inserts `(k, v)` into the sorted `rows` (replacing `k`'s value when
/// `replace`): the newest key is the usual one.
fn insert_sorted<K: Ord + Copy>(
    rows: &mut Vec<(K, OperSearchId)>,
    k: K,
    v: OperSearchId,
    replace: bool,
) {
    let at = match rows.last() {
        Some(&(last, _)) if last < k => rows.len(),
        None => 0,
        _ => rows.partition_point(|&(e, _)| e < k),
    };
    match rows.get_mut(at) {
        Some(r) if r.0 == k => {
            if replace {
                r.1 = v;
            }
        }
        _ => rows.insert(at, (k, v)),
    }
}

impl SearchTable {
    pub(super) fn intern(&mut self, s: OperSearch) -> OperSearchId {
        if let Some(&id) = self.index.get(&s) {
            return id;
        }
        let id = OperSearchId::from_index(self.pool.len());
        self.pool.push(s);
        self.index.insert(s, id);
        id
    }

    /// The bytes (live, reserved): the records (each kept in the pool and
    /// as the interning key, a hash map slot counting twice its pair) and
    /// the rows.
    pub(super) fn mem(&self) -> (u64, u64) {
        let rec = size_of::<OperSearch>() as u64;
        let key = (size_of::<(OperSearch, OperSearchId)>() as u64) * 2;
        let row = size_of::<(WrittenRefId, OperSearchId)>() as u64;
        let srow = size_of::<(SpecRefId, OperSearchId)>() as u64;
        let live = self.pool.len() as u64 * rec
            + self.index.len() as u64 * key
            + self.rows.len() as u64 * row
            + self.spec_rows.len() as u64 * srow;
        let reserved = self.pool.capacity() as u64 * rec
            + self.index.capacity() as u64 * key
            + self.rows.capacity() as u64 * row
            + self.spec_rows.capacity() as u64 * srow;
        (live, reserved)
    }
}

impl WrittenRefs {
    /// Gives the `operator` entry `id` its search record `s` (spec/ast.md
    /// §18.13.10), replacing one it has; nothing when off.
    pub fn set_search(&mut self, id: WrittenRefId, s: OperSearch) {
        if !self.on {
            return;
        }
        let v = self.search.intern(s);
        insert_sorted(&mut self.search.rows, id, v, true);
    }

    /// Gives the per-specialization row `id` its search record `s`, unless
    /// it has one (a row kept once by content keeps the first record);
    /// nothing when off.
    pub fn set_spec_search(&mut self, id: SpecRefId, s: OperSearch) {
        if !self.on {
            return;
        }
        let v = self.search.intern(s);
        insert_sorted(&mut self.search.spec_rows, id, v, false);
    }

    /// The search record of entry `id`: what overload resolution of its
    /// operator searched (at the template definition for a `DEPENDENT`
    /// entry); `None` for every other entry.
    pub fn search(&self, id: WrittenRefId) -> Option<&OperSearch> {
        let rows = &self.search.rows;
        if rows.is_empty() {
            return None;
        }
        let i = rows.binary_search_by_key(&id, |&(e, _)| e).ok()?;
        Some(&self.search.pool[rows[i].1.index()])
    }

    /// The search record of the per-specialization row `id`.
    pub fn spec_search(&self, id: SpecRefId) -> Option<&OperSearch> {
        let rows = &self.search.spec_rows;
        if rows.is_empty() {
            return None;
        }
        let i = rows.binary_search_by_key(&id, |&(e, _)| e).ok()?;
        Some(&self.search.pool[rows[i].1.index()])
    }

    /// The interned search records, by `OperSearchId` index.
    pub fn search_pool(&self) -> &[OperSearch] {
        &self.search.pool
    }

    /// The main table's entries with a search record, by entry.
    pub fn search_rows(&self) -> &[(WrittenRefId, OperSearchId)] {
        &self.search.rows
    }

    /// The per-specialization rows with a search record, by row (dropped
    /// rows included).
    pub fn spec_search_rows(&self) -> &[(SpecRefId, OperSearchId)] {
        &self.search.spec_rows
    }

    /// Drops the search rows of entries at or after `n` and of the
    /// per-specialization rows of those entries.
    pub(super) fn truncate_search(&mut self, n: usize) {
        let k = self.search.rows.partition_point(|&(id, _)| id.index() < n);
        self.search.rows.truncate(k);
        let specs = &self.specs;
        self.search.spec_rows.retain(|&(sid, _)| specs[sid.index()].entry.index() < n);
    }

    /// The ` search=` fields of a dump line (spec/ast.md §18.13.10): per
    /// searched name `search=operator<op>:<kind>[+<kind>...]`, the `adl`
    /// kind followed by the found declarations in parentheses, sorted.
    pub(super) fn dump_search(
        &self,
        s: &OperSearch,
        decl: &dyn Fn(crate::ids::DeclId, &mut String),
        out: &mut String,
    ) {
        for (name, bits, adl) in s.names() {
            out.push_str(" search=operator");
            // `operator co_await` (and the allocation functions) are
            // spelled with a space, as declared.
            if name.spelling().starts_with(|c: char| c.is_ascii_alphabetic()) {
                out.push(' ');
            }
            out.push_str(name.spelling());
            let mut sep = ':';
            for (b, word) in [
                (SEARCH_MEMBER, "member"),
                (SEARCH_MEMBER_REVERSED, "member-rev"),
                (SEARCH_UNQUALIFIED, "unqualified"),
                (SEARCH_ADL, "adl"),
            ] {
                if bits & b != 0 {
                    out.push(sep);
                    out.push_str(word);
                    sep = '+';
                }
            }
            if bits & SEARCH_ADL != 0 {
                let mut found: Vec<String> = adl
                    .map(|a| {
                        self.found_set(a)
                            .decls
                            .iter()
                            .map(|e| {
                                let mut l = String::new();
                                decl(e.decl, &mut l);
                                if e.found != e.decl {
                                    l.push('~');
                                    decl(e.found, &mut l);
                                }
                                l
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                found.sort();
                out.push('(');
                out.push_str(&found.join(","));
                out.push(')');
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DeclId;
    use crate::written_refs::{
        FoundDecl, RefLookup, RefMark, RefQualifier, RefRole, SpecRef, WrittenRef,
    };
    use kiln_source::{Loc, Span};

    fn oper() -> WrittenRef {
        WrittenRef {
            range: Span::new(Loc::from_raw(5), Loc::from_raw(6)),
            entity: None,
            found: None,
            enclosing: None,
            qualifier: RefQualifier::NONE,
            role: RefRole::Operator,
            flags: 0,
            how: RefLookup::None,
        }
    }

    /// [over.match.oper]/3.4: the names each operator searches.
    #[test]
    fn names_per_operator() {
        assert_eq!(
            search_names(OO::ExclaimEqual, true),
            [Some(OO::ExclaimEqual), Some(OO::EqualEqual)]
        );
        for op in [OO::Less, OO::Greater, OO::LessEqual, OO::GreaterEqual] {
            assert_eq!(search_names(op, true), [Some(op), Some(OO::Spaceship)]);
            assert_eq!(search_names(op, false), [Some(op), None], "no rewrites before C++20");
        }
        for op in [OO::EqualEqual, OO::Spaceship, OO::Plus, OO::Subscript, OO::Equal] {
            assert_eq!(search_names(op, true), [Some(op), None]);
        }
        assert_eq!(search_names(OO::ExclaimEqual, false), [Some(OO::ExclaimEqual), None]);
        assert!(search_reversible(OO::EqualEqual) && search_reversible(OO::Spaceship));
        assert!(!search_reversible(OO::ExclaimEqual) && !search_reversible(OO::Less));
        assert_eq!(size_of::<OperSearch>(), 12);
    }

    /// spec/ast.md §18.13.10: records are interned; an entry's record is
    /// replaced, a row's first kept; nothing is recorded off; a truncation
    /// drops the rows of the dropped entries.
    #[test]
    fn records_rows_and_truncation() {
        let mut t = WrittenRefs::default();
        let off = OperSearch { op: OO::Plus, mask: SEARCH_MEMBER, adl: [None; 2] };
        let a = t.push(oper());
        assert!(a.is_none(), "off records no entry");
        t.set_on(true);
        let a = t.push(oper()).unwrap();
        let b = t.push(oper()).unwrap();
        let tu = DeclId::new(1);
        let found = t.intern_found(&[FoundDecl { decl: tu, found: tu }], RefLookup::Adl, 0);
        let ne = OperSearch {
            op: OO::ExclaimEqual,
            mask: SEARCH_ALL & !SEARCH_MEMBER_REVERSED | (SEARCH_ALL << 4),
            adl: [None, Some(found)],
        };
        assert!(ne.is_valid(1) && !ne.is_valid(0));
        assert!(!OperSearch { mask: SEARCH_MEMBER << 4, ..off }.is_valid(0), "`+` has one name");
        let names: Vec<_> = ne.names().map(|(n, bits, _)| (n, bits)).collect();
        assert_eq!(names, [(OO::ExclaimEqual, 13), (OO::EqualEqual, SEARCH_ALL)]);
        t.set_search(b, ne);
        t.set_search(a, off);
        t.set_search(a, ne);
        assert_eq!(t.search(a), Some(&ne), "replaced");
        assert_eq!(t.search_pool().len(), 2, "interned");
        assert_eq!(t.search_rows().iter().map(|r| r.0).collect::<Vec<_>>(), [a, b]);
        let spec = SpecRef {
            entry: b,
            spec: tu,
            entity: None,
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::None,
        };
        let sid = t.push_spec(spec);
        t.set_spec_search(sid, off);
        t.set_spec_search(sid, ne);
        assert_eq!(t.spec_search(sid), Some(&off), "a row keeps its first");
        t.truncate(RefMark { entries: 1, decls: 0, token_less: 0 });
        assert_eq!(t.search(a), Some(&ne));
        assert!(t.search_rows().len() == 1 && t.spec_search_rows().is_empty());
        let mut off_table = WrittenRefs::default();
        off_table.set_search(a, ne);
        assert!(off_table.search_rows().is_empty());
    }
}
