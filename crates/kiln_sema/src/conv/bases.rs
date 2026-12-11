//! Base-class paths for derived-to-base conversions ([class.derived],
//! [conv.ptr]/3, [conv.mem]/2, [dcl.init.ref]).
//!
//! A cast path is the list of base-specifiers walked from the derived
//! class to the base, each named by its raw index into the record's
//! base list (the `ListId` entries of `RecordData::bases`): the same
//! numbering `DeclArena::bases` iterates in.

use kiln_ast::decl::{DeclFlags, DefinitionBits};
use kiln_ast::{DeclId, ListId, QualType};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use crate::Sema;

/// One way from a derived class to a base class subobject.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BasePath {
    /// The base-specifier indices walked, derived first.
    pub specs: Vec<u32>,
    /// The classes visited after the derived class, ending with the base.
    pub classes: Vec<DeclId>,
    /// The base-specifier types as written, parallel to `classes`.
    pub written: Vec<QualType>,
    /// The last class reached through a `virtual` base-specifier, if any.
    pub last_virtual: Option<DeclId>,
    /// The first class reached through a `virtual` base-specifier, if
    /// any (clang's "detected virtual" base, named in diagnostics).
    pub first_virtual: Option<DeclId>,
}

/// What a search for a base class found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum BaseSearch {
    /// The class is not derived from the base (or either is incomplete).
    NotDerived,
    /// Exactly one base subobject: its path.
    Unique(BasePath),
    /// More than one distinct base subobject ([class.member.lookup]):
    /// every path found.
    Ambiguous(Vec<BasePath>),
}

impl BaseSearch {
    /// True unless [`BaseSearch::NotDerived`].
    pub fn is_derived(&self) -> bool {
        !matches!(self, BaseSearch::NotDerived)
    }
}

/// The complete definition of class `d`, if any.
pub(crate) fn complete_class(s: &Sema<'_, '_>, d: DeclId) -> Option<DeclId> {
    // G5 (spec/ast.md §18.14.11, WP-5055): every base-relation query reads
    // the class through this or [`defined_class`].
    s.note_class_read(d);
    let def = s.ast.definition(d)?;
    let r = s.ast.decls.record(def)?;
    r.defn.contains(DefinitionBits::COMPLETE).then_some(def)
}

/// The definition of class `d` once its base-clause is known: complete,
/// or being defined (clang's `IsDerivedFrom` needs only
/// `hasDefinition`: the bases of a class are known from its `{`).
fn defined_class(s: &Sema<'_, '_>, d: DeclId) -> Option<DeclId> {
    // G5 (WP-5055).
    s.note_class_read(d);
    let def = s.ast.definition(d)?;
    let r = s.ast.decls.record(def)?;
    (r.defn.contains(DefinitionBits::COMPLETE) || r.defn.contains(DefinitionBits::BEING_DEFINED))
        .then_some(def)
}

pub(crate) fn same_class(s: &Sema<'_, '_>, a: DeclId, b: DeclId) -> bool {
    a == b || s.ast.first(a) == s.ast.first(b)
}

pub(crate) const MAX_DEPTH: usize = 1024;

/// Every path from `cur` to `base`, appended to `out`. `barren` holds the
/// classes with no path to `base` (each is walked once, not once per path
/// through a virtual lattice; WP-400); its flag records that a limit cut
/// the walk, after which nothing more is recorded.
fn walk(
    s: &Sema<'_, '_>,
    cur: DeclId,
    base: DeclId,
    path: &mut BasePath,
    out: &mut Vec<BasePath>,
    barren: &mut (FxHashSet<DeclId>, bool),
) {
    if path.specs.len() > MAX_DEPTH || out.len() > 64 {
        barren.1 = true;
        return;
    }
    let Some(def) = defined_class(s, cur) else { return };
    if barren.0.contains(&def) {
        return;
    }
    let Some(rec) = s.ast.decls.record(def) else { return };
    let found = out.len();
    let idx = s.ast.lists.get(rec.bases);
    let specs: Vec<_> = s.ast.decls.bases(def, &s.ast.lists).copied().collect();
    for (&i, spec) in idx.iter().zip(specs) {
        let Some(c) = s.ast.types.as_record(spec.ty) else { continue };
        let saved_virtual = (path.last_virtual, path.first_virtual);
        path.specs.push(i);
        path.classes.push(c);
        path.written.push(spec.ty);
        if spec.is_virtual {
            path.last_virtual = Some(c);
            path.first_virtual = path.first_virtual.or(Some(c));
        }
        if same_class(s, c, base) {
            out.push(path.clone());
        } else {
            walk(s, c, base, path, out, barren);
        }
        path.specs.pop();
        path.classes.pop();
        path.written.pop();
        (path.last_virtual, path.first_virtual) = saved_virtual;
    }
    if out.len() == found && !barren.1 {
        barren.0.insert(def);
    }
}

/// The subobject a path designates: paths through the same virtual base
/// share their prefix up to it.
pub(crate) fn subobject_key(s: &Sema<'_, '_>, p: &BasePath) -> (Option<DeclId>, Vec<u32>) {
    match p.last_virtual {
        Some(v) => {
            let at = p.classes.iter().rposition(|&c| same_class(s, c, v)).unwrap_or(0);
            (Some(s.ast.first(v)), p.specs[at + 1..].to_vec())
        }
        None => (None, p.specs.clone()),
    }
}

/// Searches for `base` among the (direct and indirect) bases of
/// `derived` ([class.derived.general]/2). A class is not its own base.
pub fn find_base(s: &Sema<'_, '_>, derived: DeclId, base: DeclId) -> BaseSearch {
    if same_class(s, derived, base) {
        return BaseSearch::NotDerived;
    }
    let mut out = Vec::new();
    let mut path = BasePath {
        specs: Vec::new(),
        classes: Vec::new(),
        written: Vec::new(),
        last_virtual: None,
        first_virtual: None,
    };
    walk(s, derived, base, &mut path, &mut out, &mut (FxHashSet::default(), false));
    if out.is_empty() {
        return BaseSearch::NotDerived;
    }
    let first = subobject_key(s, &out[0]);
    if out.iter().skip(1).all(|p| subobject_key(s, p) == first) {
        BaseSearch::Unique(out.swap_remove(0))
    } else {
        BaseSearch::Ambiguous(out)
    }
}

/// Every path from `derived` to its base class `base` (empty if `derived`
/// is `base` or not derived from it), for access checking's best-path
/// search (clang `FindBestPath`).
pub(crate) fn base_paths(s: &Sema<'_, '_>, derived: DeclId, base: DeclId) -> Vec<BasePath> {
    let mut out = Vec::new();
    if same_class(s, derived, base) {
        return out;
    }
    let mut path = BasePath {
        specs: Vec::new(),
        classes: Vec::new(),
        written: Vec::new(),
        last_virtual: None,
        first_virtual: None,
    };
    walk(s, derived, base, &mut path, &mut out, &mut (FxHashSet::default(), false));
    out
}

/// The base-specifiers of class `c` as `(spec id, base-specifier)`, in
/// declaration order; `None` for a class not (being) defined, which has
/// no bases yet.
pub(crate) fn class_bases(
    s: &Sema<'_, '_>,
    c: DeclId,
) -> Option<Vec<(u32, kiln_ast::decl::BaseSpec)>> {
    let def = defined_class(s, c)?;
    let rec = s.ast.decls.record(def)?;
    let idx = s.ast.lists.get(rec.bases);
    Some(idx.iter().copied().zip(s.ast.decls.bases(def, &s.ast.lists).copied()).collect())
}

/// The path from `derived` that takes, at each class, the base-specifier
/// at the given position of its base-clause (positions as
/// [`class_bases`] lists them).
pub(crate) fn path_at(s: &Sema<'_, '_>, derived: DeclId, positions: &[usize]) -> BasePath {
    let mut path = BasePath {
        specs: Vec::with_capacity(positions.len()),
        classes: Vec::with_capacity(positions.len()),
        written: Vec::with_capacity(positions.len()),
        last_virtual: None,
        first_virtual: None,
    };
    let mut cur = derived;
    for &k in positions {
        let Some((i, spec)) = class_bases(s, cur).and_then(|b| b.get(k).copied()) else { break };
        let Some(c) = s.ast.types.as_record(spec.ty) else { break };
        path.specs.push(i);
        path.classes.push(c);
        path.written.push(spec.ty);
        if spec.is_virtual {
            path.last_virtual = Some(c);
            path.first_virtual = path.first_virtual.or(Some(c));
        }
        cur = c;
    }
    path
}

/// Every (direct or indirect) base class of `derived`, each once (by
/// first declaration), in the order a depth-first walk meets them.
pub(crate) fn all_bases(s: &Sema<'_, '_>, derived: DeclId) -> Vec<DeclId> {
    let mut seen: FxHashSet<DeclId> = FxHashSet::default();
    let mut out = Vec::new();
    let mut work = vec![derived];
    while let Some(c) = work.pop() {
        let Some(bases) = class_bases(s, c) else { continue };
        for (_, spec) in bases.into_iter().rev() {
            let Some(b) = s.ast.types.as_record(spec.ty) else { continue };
            if seen.insert(s.ast.first(b)) {
                out.push(b);
                work.push(b);
            }
        }
    }
    out
}

/// True if `derived` is derived (unambiguously or not) from `base`.
pub fn is_derived_from(s: &Sema<'_, '_>, derived: DeclId, base: DeclId) -> bool {
    find_base(s, derived, base).is_derived()
}

impl Sema<'_, '_> {
    /// `c` and every (direct or indirect) base class of `c`, each once, read
    /// from the AST without auditing (bookkeeping for the base-choice reads
    /// of a derivation query, whose classes [`complete_class`] or
    /// [`defined_class`] has read).
    fn base_set_unaudited(&self, c: DeclId) -> Vec<DeclId> {
        let ast = &self.ast;
        let mut seen: FxHashSet<DeclId> = FxHashSet::default();
        let mut out = vec![c];
        let _ = seen.insert(ast.first(c));
        let mut i = 0;
        while i < out.len() && out.len() <= MAX_DEPTH {
            if let Some(def) = ast.definition_unaudited(out[i]) {
                for spec in ast.decls.bases(def, &ast.lists) {
                    if let Some(b) = ast.types.as_record(spec.ty)
                        && seen.insert(ast.first(b))
                    {
                        out.push(b);
                    }
                }
            }
            i += 1;
        }
        out
    }

    /// clang `IsDerivedFrom(Loc, Derived, Base)`: whether class type
    /// `derived` is strictly derived from class type `base` where the
    /// answer decides a conversion. The same class, or a class whose
    /// definition is already invalid, is derived from nothing and nothing
    /// is instantiated. Otherwise derivation depends on completeness, so
    /// an undefined class template specialization `derived` (never
    /// `base`) is instantiated at `loc` first ([temp.inst]/2), silently:
    /// the answer does not depend on what was instantiated before, and an
    /// incomplete class is not diagnosed. A class still being defined
    /// answers by its base-clause (clang's `isBeingDefined`); one whose
    /// instantiation has just failed is derived from nothing (recovery:
    /// clang's first test still answers by its bases). Ambiguous and
    /// inaccessible bases count. Ranking and diagnostics, whose classes a
    /// conversion has already completed, use the pure
    /// [`is_derived_from`].
    pub(crate) fn derived_from_at(&mut self, derived: QualType, base: QualType, loc: Loc) -> bool {
        let (Some(d), Some(b)) =
            (self.ast.types.as_record(derived), self.ast.types.as_record(base))
        else {
            return false;
        };
        if same_class(self, d, b) {
            return false;
        }
        // G5 (spec/ast.md §18.14.11, WP-5055): `d`'s definition is read,
        // and with it, through the subobject walk of the read set, the
        // definitions of all its bases. `b` is read only where the answer
        // can depend on its own state: when it is invalid (derived from
        // nothing) or not complete at the query. Otherwise only its
        // identity is compared: if `b` is not among `d`'s bases the answer
        // is false whatever `b`'s definition, and if it is, `d`'s walk
        // already reads `b`'s definition (r3 F3). Probing that state is not
        // a read of its own, so it is not audited.
        self.note_class_read(d);
        let b_def = self.ast.definition_unaudited(b);
        let b_invalid = b_def.is_some_and(|x| self.ast.decls.get(x).has(DeclFlags::INVALID));
        let b_complete = b_def
            .and_then(|x| self.ast.decls.record(x))
            .is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE));
        if b_invalid || !b_complete {
            self.note_class_read(b);
        }
        if self.is_invalid_class(derived) || b_invalid {
            return false;
        }
        let _ = self.require_complete_silent(derived, loc);
        if defined_class(self, d).is_none() || self.is_invalid_class(derived) {
            return false;
        }
        // The answer reads the base-specifier choices of `d` and of every
        // class in its base set (spec/ast.md §18.14.11, WP-5074).
        self.note_base_choice_reads(&self.base_set_unaudited(d), false);
        is_derived_from(self, d, b)
    }

    /// Whether `t2` is reference-related to `t1` through derivation
    /// ([dcl.init.ref]/4; clang `CompareReferenceRelationship`:
    /// `isCompleteType(T2) && IsDerivedFrom(T2, T1)`): unlike
    /// [`Sema::derived_from_at`], a class still being defined is not.
    pub(crate) fn complete_derived(&mut self, t2: QualType, t1: QualType, loc: Loc) -> bool {
        let (Some(d), Some(b)) = (self.ast.types.as_record(t2), self.ast.types.as_record(t1))
        else {
            return false;
        };
        !same_class(self, d, b)
            && self.require_complete_silent(t2, loc)
            && self.derived_from_at(t2, t1, loc)
    }
}

/// Interns `path` as a cast path list.
pub fn path_list(s: &mut Sema<'_, '_>, path: &BasePath) -> ListId {
    s.ast.lists.push_raw(&path.specs)
}

/// clang's display of ambiguous paths: one line per path,
/// `\n    struct D -> B -> A` (the derived class with its class-key, then
/// the base-specifiers as written).
pub(crate) fn ambiguous_paths_string(
    s: &Sema<'_, '_>,
    derived_ty: QualType,
    paths: &[BasePath],
) -> String {
    let derived_ty = s.ast.types.canonical(derived_ty).without_quals();
    let Some(derived) = s.ast.types.as_record(derived_ty) else { return String::new() };
    let def = s.ast.definition(derived).unwrap_or(derived);
    let key = s.ast.decls.record(def).map_or("struct", |r| r.tag.keyword());
    let dname = s.ty_str(derived_ty);
    let mut out = String::new();
    for p in paths {
        out.push_str("\n    ");
        out.push_str(key);
        out.push(' ');
        out.push_str(&dname);
        for &w in &p.written {
            out.push_str(" -> ");
            out.push_str(&s.ty_str(w));
        }
    }
    out
}
