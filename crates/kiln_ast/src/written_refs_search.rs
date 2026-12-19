//! Operator name searches (spec/ast.md §18.13.10, WP-3849): for each
//! `operator` row of the main and the per-specialization tables, the
//! operator names overload resolution searched for the expression
//! ([over.match.oper]/3-4), which searches ran for each name (member
//! candidates in the first operand's class, in the second operand's class
//! for the reversed candidates, unqualified non-member lookup,
//! argument-dependent lookup), per name the declarations
//! argument-dependent lookup found, the conversion functions of a call's
//! object class ([over.call.object]/2), and the searches for
//! `operator!=` that decide which `operator==` functions are rewrite
//! targets ([over.match.oper]/4). A dependent entry's record says which
//! searches run per instantiation.
//!
//! The names are implied by the operator as written and the language
//! mode (a fixed table, [`search_names`]), so a record is the operator, a
//! bitmask of the searches, flags and four set ids (the table's existing
//! found-set and scope-set pools, §18.12, §18.7.4). Records are interned
//! (one copy per distinct record) and attached to rows by two sorted side
//! vectors; off, nothing here allocates.

use std::collections::HashMap;
use std::num::NonZeroU32;

use super::{AdlSetId, FoundSetId, SpecRefId, WrittenRefId, WrittenRefs};
use crate::ids::DeclId;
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

/// [`OperSearch::flags`]: a `DEPENDENT` entry's record. Its `member`,
/// `member-rev` and `adl` bits are searches every instantiation runs with
/// its own operand types (the classes and namespaces searched, the
/// declarations found and the [over.match.oper]/4 `operator!=` searches
/// are per specialization: on the rows of the instantiations that
/// resolved; an instantiation that failed or was substituted out, in a
/// SFINAE context or a constraint check, leaves no row), so no
/// declaration of a searched name can be assumed not to matter to it.
/// Only `unqualified` ran at the definition ([temp.dep.candidate]/1).
pub const SEARCH_PER_INSTANTIATION: u8 = 1;
/// [`OperSearch::flags`]: for a call `o(args)` on an object of class type,
/// the conversion functions of the object's class (declared in it or a
/// base, not hidden) were searched for surrogate call functions
/// ([over.call.object]/2), besides the member `operator()`.
pub const SEARCH_CONVERSIONS: u8 = 2;
/// Every flag.
pub const SEARCH_FLAGS: u8 = 3;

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
/// (spec/ast.md §18.13.10; 20 bytes).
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
    /// [`SEARCH_PER_INSTANTIATION`], [`SEARCH_CONVERSIONS`].
    pub flags: u8,
    /// Per name, the declarations argument-dependent lookup found (an
    /// interned found set, `how` [`RefLookup::Adl`](super::RefLookup::Adl),
    /// no flags), present exactly when it ran (never on a
    /// [`SEARCH_PER_INSTANTIATION`] record).
    pub adl: [Option<FoundSetId>; 2],
    /// [over.match.oper]/4 (P2468): the scopes searched for `operator!=`
    /// to decide whether each `operator==` candidate of a rewritten
    /// (`x != y` as `x == y`) or reversed (`y == x`) form is a rewrite
    /// target: the class of the first operand `o` of that form for a
    /// member candidate, the innermost namespace of a non-member one (an
    /// interned scope set: namespaces and classes, no enumerations). None
    /// when no such candidate exists or the form has no rewrites.
    pub ne_scopes: Option<AdlSetId>,
    /// The `operator!=` declarations those searches found (a found set,
    /// `how` [`RefLookup::Qualified`](super::RefLookup::Qualified), no
    /// flags), present exactly with `ne_scopes`.
    pub ne_found: Option<FoundSetId>,
}

impl OperSearch {
    /// A record of `op` with `mask` and nothing else.
    pub const fn new(op: OO, mask: u8) -> OperSearch {
        OperSearch { op, mask, flags: 0, adl: [None, None], ne_scopes: None, ne_found: None }
    }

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

    /// Whether this is a dependent entry's record whose member and
    /// argument-dependent searches run per instantiation.
    pub fn per_instantiation(&self) -> bool {
        self.flags & SEARCH_PER_INSTANTIATION != 0
    }

    /// Whether the record is well formed (spec/ast.md §18.13.10): known
    /// flags; bits only on a name the operator has, `member-rev` only on
    /// a name with reversed candidates; a found set exactly with `adl`
    /// (none on a per-instantiation record); conversion functions only on
    /// `()` with `member`; the `operator!=` searches only with an
    /// `operator==` name searched, as a scope set and a found set
    /// together, never per instantiation; ids in range (`nsets` found
    /// sets, `nscopes` scope sets).
    pub fn is_valid(&self, nsets: usize, nscopes: usize) -> bool {
        let names = search_names(self.op, true);
        let deferred = self.per_instantiation();
        let set_ok = |s: Option<FoundSetId>| s.is_none_or(|s| s.index() < nsets);
        let names_ok = (0..2).all(|i| {
            let bits = self.bits(i);
            let adl = bits & SEARCH_ADL != 0 && !deferred;
            (bits == 0 || names[i].is_some())
                && (bits & SEARCH_MEMBER_REVERSED == 0 || names[i].is_some_and(search_reversible))
                && adl == self.adl[i].is_some()
                && set_ok(self.adl[i])
        });
        let eq_searched = (0..2).any(|i| names[i] == Some(OO::EqualEqual) && self.bits(i) != 0);
        let ne_ok = match (self.ne_scopes, self.ne_found) {
            (None, None) => true,
            (Some(s), Some(f)) => {
                !deferred && eq_searched && s.index() < nscopes && set_ok(Some(f))
            }
            _ => false,
        };
        let conv_ok = self.flags & SEARCH_CONVERSIONS == 0
            || (self.op == OO::Call && self.bits(0) & SEARCH_MEMBER != 0);
        self.flags & !SEARCH_FLAGS == 0 && names_ok && ne_ok && conv_ok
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
        self.wrote(id);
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
        self.wrote_spec(id.index());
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
    /// kind followed by the found declarations in parentheses, sorted;
    /// `+conversions` on `()` with the conversion functions searched; on a
    /// per-instantiation record the kinds run at the definition, then
    /// `per-instantiation(<kind>,...)`; then the [over.match.oper]/4
    /// searches as `ne-search=<scope>,...:(<decl>,...)`.
    pub(super) fn dump_search(
        &self,
        s: &OperSearch,
        ast: &crate::Ast,
        pos: &dyn Fn(kiln_source::Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        let found_list = |f: FoundSetId| -> String {
            let mut found: Vec<String> = self
                .found_set(f)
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
                .collect();
            found.sort();
            found.join(",")
        };
        let deferred = s.per_instantiation();
        for (name, bits, adl) in s.names() {
            out.push_str(" search=operator");
            // `operator co_await` (and the allocation functions) are
            // spelled with a space, as declared.
            if name.spelling().starts_with(|c: char| c.is_ascii_alphabetic()) {
                out.push(' ');
            }
            out.push_str(name.spelling());
            let mut sep = ':';
            let mut later = Vec::new();
            for (b, word) in [
                (SEARCH_MEMBER, "member"),
                (SEARCH_MEMBER_REVERSED, "member-rev"),
                (SEARCH_UNQUALIFIED, "unqualified"),
                (SEARCH_ADL, "adl"),
            ] {
                if bits & b == 0 {
                    continue;
                }
                if deferred && b != SEARCH_UNQUALIFIED {
                    later.push(word);
                    continue;
                }
                out.push(sep);
                out.push_str(word);
                sep = '+';
                if b == SEARCH_ADL {
                    out.push('(');
                    out.push_str(&adl.map(found_list).unwrap_or_default());
                    out.push(')');
                }
            }
            if s.flags & SEARCH_CONVERSIONS != 0 && name == OO::Call {
                if deferred {
                    later.push("conversions");
                } else {
                    out.push(sep);
                    out.push_str("conversions");
                    sep = '+';
                }
            }
            if deferred && name == OO::EqualEqual && bits & SEARCH_MEMBER_REVERSED != 0 {
                later.push("ne-search");
            }
            if !later.is_empty() {
                out.push(sep);
                out.push_str("per-instantiation(");
                out.push_str(&later.join(","));
                out.push(')');
            }
        }
        if let (Some(scopes), Some(found)) = (s.ne_scopes, s.ne_found) {
            let set = self.adl_set_of(scopes);
            let mut names: Vec<String> = set
                .namespaces()
                .iter()
                .chain(set.classes())
                .map(|&d| {
                    let mut l = String::new();
                    if d == ast.tu {
                        l.push_str("::");
                    } else if ast.decls.get(d).name() == crate::names::DeclName::EMPTY {
                        l.push_str("(anonymous)@");
                        l.push_str(&pos(ast.decls.get(d).loc()));
                    } else {
                        decl(d, &mut l);
                    }
                    l
                })
                .collect();
            names.sort();
            out.push_str(" ne-search=");
            out.push_str(&names.join(","));
            out.push_str(":(");
            out.push_str(&found_list(found));
            out.push(')');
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
            extra_flags: 0,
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
        assert_eq!(size_of::<OperSearch>(), 20);
    }

    /// spec/ast.md §18.13.10: `is_valid` rejects an `adl` bit without its
    /// found set (and a set without the bit), `member-rev` on a name with
    /// no reversed candidates ([over.match.oper]/3.4.2, /3.4.4), unknown
    /// flags, conversion functions off `()` ([over.call.object]/2), found
    /// sets on a per-instantiation record, and [over.match.oper]/4
    /// searches that are half present, on a record with no `operator==`,
    /// per instantiation or out of range.
    fn validity(found: FoundSetId) {
        let plus = OperSearch::new(OO::Plus, SEARCH_ADL);
        assert!(!plus.is_valid(1, 0), "adl without its found set");
        assert!(OperSearch { adl: [Some(found), None], ..plus }.is_valid(1, 0));
        let set_only = OperSearch { adl: [Some(found), None], ..OperSearch::new(OO::Plus, 4) };
        assert!(!set_only.is_valid(1, 0), "a found set without adl");
        assert!(
            !OperSearch::new(OO::Plus, SEARCH_MEMBER_REVERSED).is_valid(0, 0),
            "`+` has no reversed form"
        );
        assert!(
            !OperSearch::new(OO::ExclaimEqual, SEARCH_MEMBER_REVERSED).is_valid(0, 0),
            "`operator!=` has no reversed form"
        );
        assert!(OperSearch::new(OO::ExclaimEqual, SEARCH_MEMBER_REVERSED << 4).is_valid(0, 0));
        assert!(
            !OperSearch { flags: 4, ..OperSearch::new(OO::Plus, 1) }.is_valid(0, 0),
            "unknown flag"
        );
        let call =
            OperSearch { flags: SEARCH_CONVERSIONS, ..OperSearch::new(OO::Call, SEARCH_MEMBER) };
        assert!(call.is_valid(0, 0));
        assert!(!OperSearch { op: OO::Subscript, ..call }.is_valid(0, 0), "conversions off `()`");
        assert!(!OperSearch { mask: 0, ..call }.is_valid(0, 0), "conversions without member");
        let dep = OperSearch {
            flags: SEARCH_PER_INSTANTIATION,
            ..OperSearch::new(
                OO::ExclaimEqual,
                SEARCH_ALL & !SEARCH_MEMBER_REVERSED | SEARCH_ALL << 4,
            )
        };
        assert!(dep.is_valid(0, 0), "per instantiation: no found sets");
        assert!(!OperSearch { adl: [Some(found), None], ..dep }.is_valid(1, 0));
        let scopes = AdlSetId(NonZeroU32::new(1).unwrap());
        let eq = OperSearch {
            ne_scopes: Some(scopes),
            ne_found: Some(found),
            ..OperSearch::new(OO::EqualEqual, SEARCH_MEMBER | SEARCH_MEMBER_REVERSED)
        };
        assert!(eq.is_valid(1, 1));
        assert!(!eq.is_valid(1, 0), "scope set out of range");
        assert!(!OperSearch { ne_found: None, ..eq }.is_valid(1, 1), "half present");
        assert!(!OperSearch { ne_scopes: None, ..eq }.is_valid(1, 1), "half present");
        assert!(!OperSearch { op: OO::Spaceship, ..eq }.is_valid(1, 1), "no `operator==` searched");
        assert!(
            !OperSearch { flags: SEARCH_PER_INSTANTIATION, ..eq }.is_valid(1, 1),
            "per instantiation"
        );
        let ne = OperSearch { op: OO::ExclaimEqual, mask: SEARCH_MEMBER_REVERSED << 4, ..eq };
        assert!(ne.is_valid(1, 1));
        assert!(!OperSearch { mask: SEARCH_MEMBER, ..ne }.is_valid(1, 1), "`==` not searched");
    }

    /// spec/ast.md §18.13.10: records are interned; an entry's record is
    /// replaced, a row's first kept; nothing is recorded off; a truncation
    /// drops the rows of the dropped entries.
    #[test]
    fn records_rows_and_truncation() {
        let mut t = WrittenRefs::default();
        let off = OperSearch::new(OO::Plus, SEARCH_MEMBER);
        let a = t.push(oper());
        assert!(a.is_none(), "off records no entry");
        t.set_on(true);
        let a = t.push(oper()).unwrap();
        let b = t.push(oper()).unwrap();
        let tu = DeclId::new(1);
        let found = t.intern_found(&[FoundDecl { decl: tu, found: tu }], RefLookup::Adl, 0);
        let ne = OperSearch {
            adl: [Some(found), Some(found)],
            ..OperSearch::new(
                OO::ExclaimEqual,
                SEARCH_ALL & !SEARCH_MEMBER_REVERSED | (SEARCH_ALL << 4),
            )
        };
        assert!(ne.is_valid(1, 0) && !ne.is_valid(0, 0));
        assert!(!OperSearch { mask: SEARCH_MEMBER << 4, ..off }.is_valid(0, 0), "`+` has one name");
        let names: Vec<_> = ne.names().map(|(n, bits, _)| (n, bits)).collect();
        assert_eq!(names, [(OO::ExclaimEqual, 13), (OO::EqualEqual, SEARCH_ALL)]);
        validity(found);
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
            routes: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::None,
            unkeyed: 0,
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
