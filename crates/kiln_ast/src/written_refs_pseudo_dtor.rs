//! The written qualifier of a pseudo-destructor-name (spec/ast.md
//! §18.11.1, WP-5579).
//!
//! `p->B::~B()` in a template builds a `CXXPseudoDestructorExpr`, which
//! has no entry of its own: `B` and `~B` are two rows of the table, and
//! nothing in the expression says which. This table is the link from the
//! expression to them. It is the one map of the written references keyed
//! by an expression that is not a pattern node.
//!
//! Layout: a vector sorted by expression, with an element per
//! pseudo-destructor written with a qualifier and per copy of one that an
//! instantiation made. Recording off, and a unit without one, allocate
//! nothing.

use super::{QualLink, RefQualifier, RefRole, WrittenRef, WrittenRefId, WrittenRefs};
use crate::ids::ExprId;
use crate::mem::MemRow;

/// What was written around the last `::` of a `CXXPseudoDestructorExpr`'s
/// name `p->S::F::~Q()` ([`WrittenRefs::pseudo_dtor_link`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct PseudoDtorLink {
    /// The last component before `::~`: `F`'s entry, whose role is
    /// `type`, `nns` or `template` as it was parsed
    /// ([`QualLink::Entry`]), or [`QualLink::Specifier`] for a
    /// `decltype(...)::` or a splice, which has no entry. The other
    /// components are reached leftwards, each by the
    /// [`qualifier`](WrittenRef::qualifier) link of the one after it.
    pub qualifier: RefQualifier,
    /// The entry of `Q`, the type name after the `~`. `None` for
    /// `~decltype(e)`, which has no entry.
    pub name: Option<WrittenRefId>,
}

impl RefRole {
    /// Whether an entry of this role can be the last component before the
    /// `::~` of a pseudo-destructor-name.
    #[must_use]
    pub const fn supports_pseudo_dtor_qualifier(self) -> bool {
        matches!(self, Self::Nns | Self::Type | Self::Template)
    }
}

/// The links, strictly sorted by expression.
pub(super) type PseudoDtorTable = Vec<(ExprId, PseudoDtorLink)>;

impl WrittenRefs {
    /// The written qualifier and the destroyed type's name of the
    /// `CXXPseudoDestructorExpr` `e` (spec/ast.md §18.11.1, WP-5579).
    ///
    /// Answers for a pseudo-destructor written with a qualifier, in a
    /// template pattern or outside one, and for its copy in an
    /// instantiation, which has the pattern's entries. `None`:
    ///
    /// - recording is off;
    /// - `e` was written without a qualifier (`p->~T()`);
    /// - `e` is not a `CXXPseudoDestructorExpr`. The instantiation of one
    ///   on a class is a `MemberExpr`, whose own qualifier
    ///   ([`crate::expr::ExprArena::decl_ref_extra`]) says what it names.
    #[must_use]
    pub fn pseudo_dtor_link(&self, e: ExprId) -> Option<PseudoDtorLink> {
        let i = self.pseudo_dtors.binary_search_by_key(&e, |&(x, _)| x).ok()?;
        Some(self.pseudo_dtors[i].1)
    }

    /// Every link, sorted by expression.
    #[must_use]
    pub fn pseudo_dtor_links(&self) -> &[(ExprId, PseudoDtorLink)] {
        &self.pseudo_dtors
    }

    /// Records the link of the pseudo-destructor `e`, whose last
    /// qualifier component is `qualifier` and whose destroyed type's name
    /// is `name`. Nothing when off, or for no qualifier.
    pub fn note_pseudo_dtor_link(
        &mut self,
        e: ExprId,
        qualifier: RefQualifier,
        name: Option<WrittenRefId>,
    ) {
        // A link of the parse numbers its token; no name follows this one
        // to take it, so only its kind is kept.
        let qualifier = match qualifier.link() {
            QualLink::Entry(_) => qualifier,
            QualLink::Specifier => RefQualifier::SPECIFIER,
            QualLink::None | QualLink::Global => return,
        };
        if self.on {
            self.insert_pseudo_dtor_link(e, PseudoDtorLink { qualifier, name });
        }
    }

    /// `to` is the copy of the pseudo-destructor `from` an instantiation
    /// made: the same names were written.
    pub fn copy_pseudo_dtor_link(&mut self, from: ExprId, to: ExprId) {
        if from != to
            && let Some(l) = self.pseudo_dtor_link(from)
        {
            self.insert_pseudo_dtor_link(to, l);
        }
    }

    fn insert_pseudo_dtor_link(&mut self, e: ExprId, l: PseudoDtorLink) {
        let t = &mut self.pseudo_dtors;
        // An expression is noted once it is built, so nearly always last.
        if t.last().is_none_or(|&(x, _)| x < e) {
            t.push((e, l));
            return;
        }
        match t.binary_search_by_key(&e, |&(x, _)| x) {
            Ok(i) => t[i].1 = l,
            Err(i) => t.insert(i, (e, l)),
        }
    }

    /// Drops the links that name an entry at or after `n` (a rollback).
    pub(super) fn truncate_pseudo_dtors(&mut self, n: usize) {
        self.pseudo_dtors.retain(|(_, l)| {
            let q = match l.qualifier.link() {
                QualLink::Entry(q) => q.index() < n,
                _ => true,
            };
            q && l.name.is_none_or(|id| id.index() < n)
        });
    }

    /// Memory report row for the links (`None` when there is none).
    #[must_use]
    pub fn pseudo_dtor_mem_row(&self) -> Option<MemRow> {
        if self.pseudo_dtors.is_empty() {
            return None;
        }
        let sz = size_of::<(ExprId, PseudoDtorLink)>() as u64;
        let n = self.pseudo_dtors.len() as u64;
        let reserved = self.pseudo_dtors.capacity() as u64 * sz;
        Some(MemRow::new("written_refs.pseudo_dtors", n, n * sz, reserved))
    }
}

/// Whether the snapshot links `t` are well formed over `entries`: sorted
/// by expression, a component before the `~` of a role a qualifier has,
/// and a destroyed type's name after it with its `~` (`has_tilde`).
pub(super) fn links_ok(
    t: &[(ExprId, PseudoDtorLink)],
    entries: &[WrittenRef],
    has_tilde: impl Fn(WrittenRefId) -> bool,
) -> bool {
    let role = |id: WrittenRefId| entries.get(id.index()).map(|r| r.role);
    t.windows(2).all(|w| w[0].0 < w[1].0)
        && t.iter().all(|(_, l)| {
            let before = match l.qualifier.link() {
                QualLink::Entry(q) => {
                    if !role(q).is_some_and(RefRole::supports_pseudo_dtor_qualifier) {
                        return false;
                    }
                    Some(q)
                }
                QualLink::Specifier => None,
                QualLink::None | QualLink::Global => return false,
            };
            l.name.is_none_or(|id| {
                role(id) == Some(RefRole::Type) && has_tilde(id) && before.is_none_or(|q| q < id)
            })
        })
}

#[cfg(test)]
mod tests {
    use kiln_source::{Loc, Span};

    use super::*;
    use crate::ids::RawId as _;
    use crate::written_refs::{RefLookup, RefMark, WrittenRefsSection};

    fn row(role: RefRole, qualifier: RefQualifier) -> WrittenRef {
        let l = Loc::from_raw(1);
        WrittenRef {
            range: Span::new(l, l),
            entity: None,
            found: None,
            enclosing: None,
            qualifier,
            role,
            flags: 0,
            extra_flags: 0,
            how: RefLookup::None,
        }
    }

    fn ex(n: u32) -> ExprId {
        ExprId::from_raw(n).unwrap()
    }

    /// `p->S::F::~Q()`: the table, and the rows of `S`, `F` and `Q`.
    fn table() -> (WrittenRefs, [WrittenRefId; 3]) {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let s = t.push(row(RefRole::Nns, RefQualifier::NONE)).unwrap();
        let f = t.push(row(RefRole::Type, RefQualifier::entry(s))).unwrap();
        let q = t.push(row(RefRole::Type, RefQualifier::entry(s))).unwrap();
        t.set_tilde(q, Loc::from_raw(10));
        t.note_pseudo_dtor_link(ex(7), RefQualifier::entry(f), Some(q));
        (t, [s, f, q])
    }

    #[test]
    fn off_and_unqualified_record_nothing() {
        let mut t = WrittenRefs::default();
        t.note_pseudo_dtor_link(ex(1), RefQualifier::SPECIFIER, None);
        t.set_on(true);
        t.note_pseudo_dtor_link(ex(1), RefQualifier::NONE, None);
        t.copy_pseudo_dtor_link(ex(1), ex(2));
        assert_eq!(t.pseudo_dtor_links(), &[]);
        assert_eq!(t.pseudo_dtors.capacity(), 0, "nothing allocated");
        assert!(t.pseudo_dtor_mem_row().is_none());
    }

    #[test]
    fn a_link_names_the_last_component_and_a_copy_shares_it() {
        let (mut t, [_, f, q]) = table();
        let want = PseudoDtorLink { qualifier: RefQualifier::entry(f), name: Some(q) };
        assert_eq!(t.pseudo_dtor_link(ex(7)), Some(want));
        assert_eq!(t.pseudo_dtor_link(ex(6)), None);
        t.copy_pseudo_dtor_link(ex(7), ex(9));
        t.copy_pseudo_dtor_link(ex(7), ex(3));
        t.copy_pseudo_dtor_link(ex(8), ex(10));
        assert_eq!(t.pseudo_dtor_links(), &[(ex(3), want), (ex(7), want), (ex(9), want)]);
        assert_eq!(t.pseudo_dtor_mem_row().unwrap().count, 3);
        // The link of a specifier numbers its token during the parse.
        let spec = t.specifier_link(Loc::from_raw(5));
        assert_ne!(spec, RefQualifier::SPECIFIER);
        t.note_pseudo_dtor_link(ex(11), spec, None);
        let got = t.pseudo_dtor_link(ex(11)).unwrap();
        assert_eq!(got.qualifier, RefQualifier::SPECIFIER);
    }

    #[test]
    fn a_rollback_drops_the_links_of_the_dropped_rows() {
        let (full, [_, f, q]) = table();
        let at = |entries: WrittenRefId| RefMark {
            entries: entries.index() as u32,
            decls: 0,
            token_less: 0,
            judged_checks: 0,
        };
        let mut t = full.clone();
        t.truncate(RefMark {
            entries: full.len() as u32,
            decls: 0,
            token_less: 0,
            judged_checks: 0,
        });
        assert_eq!(t.pseudo_dtor_links().len(), 1, "no row was dropped");
        // Without the destroyed type's name, and without either.
        for m in [q, f] {
            let mut t = full.clone();
            t.truncate(at(m));
            assert_eq!(t.pseudo_dtor_links(), &[]);
        }
        // A link without a destroyed type's name goes with its component.
        let mut t = full;
        t.note_pseudo_dtor_link(ex(8), RefQualifier::entry(f), None);
        let mut u = t.clone();
        u.truncate(at(q));
        assert_eq!(u.pseudo_dtor_links().len(), 1);
        t.truncate(at(f));
        assert_eq!(t.pseudo_dtor_links(), &[]);
    }

    #[test]
    fn links_round_trip_and_validate() {
        let (mut t, [scope, f, q]) = table();
        t.note_pseudo_dtor_link(ex(8), RefQualifier::SPECIFIER, None);
        t.note_pseudo_dtor_link(ex(9), RefQualifier::entry(scope), Some(q));
        let section = t.section();
        let restored = WrittenRefs::from_section(section.clone(), true).unwrap();
        assert_eq!(restored.pseudo_dtor_links(), t.pseudo_dtor_links());

        let mem = t.push(row(RefRole::Member, RefQualifier::NONE)).unwrap();
        t.set_tilde(mem, Loc::from_raw(20));
        let section = t.section();
        let oob = WrittenRefId::from_index(99);
        let bad = |why: &str, corrupt: &dyn Fn(&mut WrittenRefsSection)| {
            let mut s = section.clone();
            corrupt(&mut s);
            assert!(WrittenRefs::from_section(s, true).is_err(), "accepted: {why}");
        };
        let link = |qualifier, name| vec![(ex(7), PseudoDtorLink { qualifier, name })];
        let entry = RefQualifier::entry;
        bad("out of order", &|s| s.pseudo_dtors.swap(0, 1));
        bad("an expression twice", &|s| s.pseudo_dtors[1].0 = ex(7));
        bad("a name out of range", &|s| s.pseudo_dtors = link(entry(f), Some(oob)));
        bad("a component out of range", &|s| s.pseudo_dtors = link(entry(oob), None));
        bad("no qualifier", &|s| s.pseudo_dtors = link(RefQualifier::NONE, Some(q)));
        bad("a `::` before a `~`", &|s| s.pseudo_dtors = link(RefQualifier::GLOBAL, Some(q)));
        bad("a member as the component", &|s| s.pseudo_dtors = link(entry(mem), None));
        bad("a member as the name", &|s| s.pseudo_dtors = link(entry(f), Some(mem)));
        bad("a name without its `~`", &|s| s.pseudo_dtors = link(entry(scope), Some(f)));
        bad("a name before its qualifier", &|s| s.pseudo_dtors = link(entry(q), Some(q)));
    }
}
