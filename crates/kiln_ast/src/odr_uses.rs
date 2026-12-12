//! Per-entity odr-use records and the odr-use query (spec/ast.md §29.6,
//! spec/sema.md §5.2 "Odr-use records"; WP-5133).
//!
//! Sema's single writer of `DeclFlags::USED` (`Sema::mark_used_as`)
//! records, while recording is on, one row per first declaration of a
//! function or variable: the first witness of an odr-use, the first
//! pattern witness and the union of the kinds of every mark. The query
//! [`Ast::odr_use`] reads the rows on the finished unit and adds the
//! derived clauses (D1 virtual functions, D2 class allocation functions,
//! D3 names kept by templates).
//!
//! `NotUsed` is sound: it is answered only when recording covered the
//! whole unit, the entity has no record with an odr kind, no derived
//! clause applies, the entity is in no `Unknown` class and the unit has
//! no errors (the fail-closed rule, spec/ast.md §29.6.6). `Used` may
//! over-approximate; spec/ast.md §29.6.7 lists every case.

use std::sync::OnceLock;

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{FileId, Loc, SourceManager};

use crate::decl::{DeclFlags, DeclKind, PayloadClass};
use crate::names::OverloadedOperator;
use crate::{Ast, DeclId};

/// Why a record was made. The discriminant is the bit index in
/// [`OdrUseKinds`]. The spellings ([`OdrUseKind::name`]) are stable: they
/// are printed by `-fkiln-dump-odr-uses` and listed in spec/ast.md
/// §29.6.4, and a test pins them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
#[repr(u8)]
pub enum OdrUseKind {
    /// An id-expression, qualified name or class member access names
    /// the entity in a potentially-evaluated context.
    Named = 0,
    /// Selected with no name of its own: an operator function, a
    /// conversion, a constructor or destructor, an allocation or
    /// deallocation function, a protocol function.
    Implicit = 1,
    /// Named in a default argument that a call uses.
    DefaultArg = 2,
    /// Named in a default member initializer that an initialization
    /// uses.
    DefaultMemberInit = 3,
    /// A reflection operation took the address or the value.
    Reflection = 4,
    /// Named by the entity's own definition.
    Recursive = 5,
    /// Replayed from the use marks of a module or header-unit image.
    Imported = 6,
    /// A specialization or member of a specialization instantiated from
    /// this templated entity has an odr kind.
    ViaSpecialization = 7,
    /// D1: a virtual member function that is not pure.
    Virtual = 8,
    /// D2: a class allocation or deallocation function, used by a
    /// constructor or destructor definition.
    ClassAllocation = 9,
    /// D3: named in a template definition whose instantiation unit was
    /// instantiated in this unit.
    PatternInstantiated = 10,
    /// D3: named in a template definition at a position whose
    /// instantiation unit is not tracked (fail-closed).
    PatternUnheld = 11,
    /// Not an odr-use: named in a template definition that this unit
    /// never instantiated.
    Pattern = 12,
    /// Not an odr-use: named in a default member initializer that no
    /// initialization uses.
    UnconsumedDefault = 13,
    /// Not an odr-use: a constexpr special member defined because
    /// constant evaluation may need it, in a template definition or a
    /// discarded statement.
    ConstEvalDefinition = 14,
    /// Not an odr-use: `USED` set by a definition, not by a use (an
    /// explicit instantiation definition, a synthesized defaulted
    /// comparison, a deduction guide that deduced).
    DefinitionOnly = 15,
}

impl OdrUseKind {
    /// Every kind, in bit order.
    pub const ALL: [OdrUseKind; 16] = [
        OdrUseKind::Named,
        OdrUseKind::Implicit,
        OdrUseKind::DefaultArg,
        OdrUseKind::DefaultMemberInit,
        OdrUseKind::Reflection,
        OdrUseKind::Recursive,
        OdrUseKind::Imported,
        OdrUseKind::ViaSpecialization,
        OdrUseKind::Virtual,
        OdrUseKind::ClassAllocation,
        OdrUseKind::PatternInstantiated,
        OdrUseKind::PatternUnheld,
        OdrUseKind::Pattern,
        OdrUseKind::UnconsumedDefault,
        OdrUseKind::ConstEvalDefinition,
        OdrUseKind::DefinitionOnly,
    ];

    /// The kind's bit in [`OdrUseKinds`].
    #[inline]
    pub const fn bit(self) -> u16 {
        1 << self as u8
    }

    /// The stable spelling (spec/ast.md §29.6.4).
    pub const fn name(self) -> &'static str {
        match self {
            OdrUseKind::Named => "named",
            OdrUseKind::Implicit => "implicit",
            OdrUseKind::DefaultArg => "default-arg",
            OdrUseKind::DefaultMemberInit => "default-member-init",
            OdrUseKind::Reflection => "reflection",
            OdrUseKind::Recursive => "recursive",
            OdrUseKind::Imported => "imported",
            OdrUseKind::ViaSpecialization => "via-specialization",
            OdrUseKind::Virtual => "virtual",
            OdrUseKind::ClassAllocation => "class-allocation",
            OdrUseKind::PatternInstantiated => "pattern-instantiated",
            OdrUseKind::PatternUnheld => "pattern-unheld",
            OdrUseKind::Pattern => "pattern",
            OdrUseKind::UnconsumedDefault => "unconsumed-default",
            OdrUseKind::ConstEvalDefinition => "const-eval-definition",
            OdrUseKind::DefinitionOnly => "definition-only",
        }
    }

    /// The kind spelled `s` ([`OdrUseKind::name`]).
    pub fn from_name(s: &str) -> Option<OdrUseKind> {
        OdrUseKind::ALL.into_iter().find(|k| k.name() == s)
    }

    /// Whether a record of this kind makes the entity used.
    #[inline]
    pub const fn is_odr(self) -> bool {
        self.bit() & ODR_KINDS != 0
    }
}

/// The kinds that make an entity used.
const ODR_KINDS: u16 = (1 << OdrUseKind::Pattern as u8) - 1;

/// A set of [`OdrUseKind`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct OdrUseKinds(u16);

impl OdrUseKinds {
    /// No kind.
    pub const EMPTY: OdrUseKinds = OdrUseKinds(0);

    /// The set holding `k` alone.
    #[inline]
    pub const fn of(k: OdrUseKind) -> OdrUseKinds {
        OdrUseKinds(k.bit())
    }

    /// The raw bits, bit `k as u8` for kind `k`.
    #[inline]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Whether `k` is in the set.
    #[inline]
    pub const fn contains(self, k: OdrUseKind) -> bool {
        self.0 & k.bit() != 0
    }

    /// Adds `k`.
    #[inline]
    pub fn insert(&mut self, k: OdrUseKind) {
        self.0 |= k.bit();
    }

    /// Whether the set is empty.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether some kind in the set makes the entity used.
    #[inline]
    pub const fn any_odr(self) -> bool {
        self.0 & ODR_KINDS != 0
    }

    /// The kinds in the set, in bit order.
    pub fn iter(self) -> impl Iterator<Item = OdrUseKind> {
        OdrUseKind::ALL.into_iter().filter(move |k| self.contains(*k))
    }
}

/// Why the answer is `Unknown`. A closed enumeration: the spellings
/// ([`OdrUnknown::name`]) are stable across versions, printed by
/// `-fkiln-dump-odr-uses` and listed in spec/ast.md §29.6.2, so a
/// consumer can count by them. A test pins the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OdrUnknown {
    /// Recording was off, or part of the unit (a PCH prefix, a module or
    /// header-unit image) was made without records.
    NotRecorded,
    /// Uses of a trivial destructor are not recorded.
    TrivialDestructor,
    /// The unit has errors and the entity has no record: error recovery
    /// may have dropped the expression that held a use.
    InvalidUnit,
}

impl OdrUnknown {
    /// Every reason, in a fixed order.
    pub const ALL: [OdrUnknown; 3] =
        [OdrUnknown::NotRecorded, OdrUnknown::TrivialDestructor, OdrUnknown::InvalidUnit];

    /// The stable spelling (spec/ast.md §29.6.2).
    pub const fn name(self) -> &'static str {
        match self {
            OdrUnknown::NotRecorded => "not-recorded",
            OdrUnknown::TrivialDestructor => "trivial-destructor",
            OdrUnknown::InvalidUnit => "invalid-unit",
        }
    }

    /// The reason spelled `s` ([`OdrUnknown::name`]).
    pub fn from_name(s: &str) -> Option<OdrUnknown> {
        OdrUnknown::ALL.into_iter().find(|k| k.name() == s)
    }
}

/// The answer of [`Ast::odr_use`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OdrUseState {
    /// No odr-use in this unit. Sound.
    NotUsed,
    /// An odr-use, or one of the over-approximations of spec/ast.md
    /// §29.6.7.
    Used,
    /// kiln cannot say. The consumer treats it as used.
    Unknown(OdrUnknown),
}

impl std::fmt::Display for OdrUseState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OdrUseState::NotUsed => f.write_str("not-used"),
            OdrUseState::Used => f.write_str("used"),
            OdrUseState::Unknown(r) => write!(f, "unknown({})", r.name()),
        }
    }
}

/// Where a record was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct OdrWitness {
    pub loc: Loc,
    /// The function or variable whose definition holds the use (the
    /// holder rule of spec/ast.md §29.6.3); `None` at class or namespace
    /// scope outside an initializer, in a template-head, and for an
    /// imported mark.
    pub holder: Option<DeclId>,
    pub kind: OdrUseKind,
}

/// The answer for one entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OdrUse {
    pub state: OdrUseState,
    /// The union of the kinds of every record of the entity, derived
    /// clauses included.
    pub kinds: OdrUseKinds,
    /// The first record that makes the entity used; `None` unless
    /// `state` is `Used`.
    pub witness: Option<OdrWitness>,
    /// The first naming in a template definition, with either state.
    pub pattern: Option<OdrWitness>,
}

/// The record of one entity (its first declaration).
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
struct Row {
    kinds: OdrUseKinds,
    witness: Option<OdrWitness>,
    pattern: Option<OdrWitness>,
}

/// A pattern witness: `entity` named at `loc` in the definition of the
/// instantiation unit `unit` (spec/sema.md §5.2 "Pattern witnesses").
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
struct PatternRec {
    entity: DeclId,
    unit: Option<DeclId>,
    loc: Loc,
}

/// A mark made directly in the default member initializer of `field`
/// (spec/sema.md §5.2 "Default member initializers"): it counts only
/// when an initialization consumes the initializer.
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
struct DmiMark {
    field: DeclId,
    entity: DeclId,
    loc: Loc,
    kind: OdrUseKind,
}

/// What the derived clauses add, computed once on the first query.
#[derive(Debug, Default)]
struct Derived {
    /// First declaration -> the kind of the derived clause that makes it
    /// used and its witness location.
    used: FxHashMap<DeclId, (OdrUseKind, Loc)>,
    /// The entities named by a default member initializer that no
    /// initialization consumed (`UnconsumedDefault`).
    unconsumed: FxHashSet<DeclId>,
}

/// The odr-use records of a unit (`Ast::odr_uses`). Off by default; one
/// branch per mark site when off. Written into PCH snapshots with the
/// AST (spec/ast.md §29.6.11): a consumer that records continues the
/// prefix's records.
#[derive(Debug, Default, kiln_snap::Snap)]
pub struct OdrUses {
    on: bool,
    /// The unit continues a PCH prefix that was not recorded.
    prefix_unrecorded: bool,
    /// The unit has errors.
    invalid_unit: bool,
    rows: FxHashMap<DeclId, Row>,
    patterns: Vec<PatternRec>,
    pattern_seen: FxHashSet<(DeclId, Option<DeclId>)>,
    /// The instantiation units (pattern functions, as first
    /// declarations at the end of their `instantiated_from` chain) whose
    /// body was instantiated in this unit.
    instantiated: FxHashSet<DeclId>,
    /// Marks made directly in a default member initializer.
    dmi: Vec<DmiMark>,
    /// The fields (first declarations) whose default member initializer
    /// an initialization consumed (`Builder::default_init`).
    dmi_consumed: FxHashSet<DeclId>,
    /// The call operator of a closure type rebuilt by an instantiation
    /// (first declaration) -> the pattern closure's call operator: the
    /// link `instantiated_from` does not make, followed by the roll-up.
    closure_patterns: FxHashMap<DeclId, DeclId>,
    /// Records made, a measurement.
    marks: u64,
    /// A cache of the records above, recomputed after a restore.
    #[snap(skip)]
    derived: OnceLock<Derived>,
}

impl OdrUses {
    /// Turns recording on (`ParseOptions::odr_uses`).
    pub fn enable(&mut self) {
        self.on = true;
    }

    /// Whether recording is on.
    #[inline]
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The unit continues a prefix whose marks were not recorded (a PCH
    /// snapshot made without records): no entity is `NotUsed`.
    pub fn set_prefix_unrecorded(&mut self) {
        self.prefix_unrecorded = true;
    }

    /// Whether the unit continues a prefix without records.
    pub fn prefix_unrecorded(&self) -> bool {
        self.prefix_unrecorded
    }

    /// The unit has errors: an entity with no record is
    /// `Unknown(InvalidUnit)`.
    pub fn set_invalid_unit(&mut self) {
        self.invalid_unit = true;
    }

    /// The number of entities with a record.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no entity has a record.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The number of records made.
    pub fn marks(&self) -> u64 {
        self.marks
    }

    /// The number of distinct (entity, unit) pattern witnesses.
    pub fn pattern_len(&self) -> usize {
        self.patterns.len()
    }

    /// Records a mark of `first` (a first declaration) of kind `kind` at
    /// `loc`, held by `holder`. A [`OdrUseKind::Pattern`] record also
    /// takes the instantiation unit `unit` of the template definition
    /// that holds it.
    pub fn note(
        &mut self,
        first: DeclId,
        loc: Loc,
        holder: Option<DeclId>,
        unit: Option<DeclId>,
        kind: OdrUseKind,
    ) {
        if self.derived.get().is_some() {
            self.derived = OnceLock::new();
        }
        self.marks += 1;
        let row = self.rows.entry(first).or_insert(Row {
            kinds: OdrUseKinds::EMPTY,
            witness: None,
            pattern: None,
        });
        let w = OdrWitness { loc, holder, kind };
        if kind.is_odr() && row.witness.is_none() {
            row.witness = Some(w);
        }
        if kind == OdrUseKind::Pattern {
            if row.pattern.is_none() {
                row.pattern = Some(w);
            }
            if self.pattern_seen.insert((first, unit)) {
                self.patterns.push(PatternRec { entity: first, unit, loc });
            }
        }
        row.kinds.insert(kind);
    }

    /// Records that the body of `unit` (a pattern function, as the
    /// first declaration at the end of its `instantiated_from` chain) was
    /// instantiated: its pattern witnesses are held (D3).
    pub fn note_instantiated(&mut self, unit: DeclId) {
        if self.instantiated.insert(unit) && self.derived.get().is_some() {
            self.derived = OnceLock::new();
        }
    }

    /// Records a mark of `first` made directly in the default member
    /// initializer of `field` (a first declaration): it counts as a
    /// `DefaultMemberInit` use once the initializer is consumed.
    pub fn note_dmi(&mut self, field: DeclId, first: DeclId, loc: Loc, kind: OdrUseKind) {
        if self.derived.get().is_some() {
            self.derived = OnceLock::new();
        }
        self.marks += 1;
        self.dmi.push(DmiMark { field, entity: first, loc, kind });
    }

    /// Records that an initialization consumed the default member
    /// initializer of `field` (a first declaration).
    pub fn note_dmi_consumed(&mut self, field: DeclId) {
        if self.dmi_consumed.insert(field) && self.derived.get().is_some() {
            self.derived = OnceLock::new();
        }
    }

    /// Links the call operator `inst` of a closure type an instantiation
    /// rebuilt to the pattern closure's call operator `pattern` (both
    /// first declarations), for the roll-up ([`pattern_end`]).
    pub fn note_closure_pattern(&mut self, inst: DeclId, pattern: DeclId) {
        if self.on && inst != pattern {
            self.closure_patterns.insert(inst, pattern);
            if self.derived.get().is_some() {
                self.derived = OnceLock::new();
            }
        }
    }

    fn derived(&self, ast: &Ast) -> &Derived {
        self.derived.get_or_init(|| Derived::compute(ast, self))
    }
}

impl Derived {
    fn compute(ast: &Ast, rec: &OdrUses) -> Derived {
        let mut used: FxHashMap<DeclId, (OdrUseKind, Loc)> = FxHashMap::default();
        // Default member initializers (spec/ast.md §29.6.5): a mark made
        // in one counts when an initialization consumed it.
        let mut unconsumed: FxHashSet<DeclId> = FxHashSet::default();
        for m in &rec.dmi {
            if rec.dmi_consumed.contains(&m.field) {
                put_derived(ast, &mut used, m.entity, OdrUseKind::DefaultMemberInit, m.loc);
            } else if m.kind.is_odr() {
                unconsumed.insert(m.entity);
            }
        }
        // D3 (spec/ast.md §29.6.5): a pattern witness makes its entity
        // used when its instantiation unit was instantiated in this unit
        // (`PatternInstantiated`), or when it has no tracked unit
        // (`PatternUnheld`, fail-closed). A unit that is not itself
        // templated (a generic lambda in an ordinary function) counts as
        // instantiated. The end of the entity's `instantiated_from` chain
        // is used too (`ViaSpecialization`), as for D1 and D2.
        for p in &rec.patterns {
            let kind = match p.unit {
                None => OdrUseKind::PatternUnheld,
                Some(u) => {
                    let pe = pattern_end(ast, u);
                    if rec.instantiated.contains(&pe) || !templated_unit(ast, pe) {
                        OdrUseKind::PatternInstantiated
                    } else {
                        continue;
                    }
                }
            };
            put_derived(ast, &mut used, p.entity, kind, p.loc);
        }
        // D2: the classes a constructor (destructor) definition of this
        // unit uses the allocation (deallocation) functions of: its own
        // class and, closed over the bases, every base. Each class keeps
        // the first such definition of itself or of a class derived from
        // it as its witness; a replaceable global function takes the
        // first of the unit.
        let mut ctor_classes: FxHashMap<DeclId, Loc> = FxHashMap::default();
        let mut dtor_classes: FxHashMap<DeclId, Loc> = FxHashMap::default();
        let mut ctor_witness = None;
        let mut dtor_witness = None;
        let mut d1: Vec<DeclId> = Vec::new();
        let mut alloc: Vec<DeclId> = Vec::new();
        for d in ast.decls.ids() {
            let n = ast.decls.get(d);
            let kind = n.kind();
            if !kind.is_function() || ast.first(d) != d {
                continue;
            }
            let Some(spec) = ast.decls.function(d).map(|f| f.spec) else { continue };
            if spec.is_virtual() && !spec.is_pure() {
                d1.push(d);
            }
            if n.name().as_operator().is_some_and(|op| {
                matches!(
                    op,
                    OverloadedOperator::New
                        | OverloadedOperator::ArrayNew
                        | OverloadedOperator::Delete
                        | OverloadedOperator::ArrayDelete
                )
            }) {
                alloc.push(d);
            }
            if !matches!(kind, DeclKind::CXXConstructor | DeclKind::CXXDestructor)
                || templated(ast, d)
            {
                continue;
            }
            let Some(def) = ast.definition(d) else { continue };
            let Some(class) = n.ctx() else { continue };
            let at = ast.decls.get(def).loc();
            let (set, any) = if kind == DeclKind::CXXConstructor {
                (&mut ctor_classes, &mut ctor_witness)
            } else {
                (&mut dtor_classes, &mut dtor_witness)
            };
            any.get_or_insert(at);
            close_over_bases(ast, ast.first(class), at, set);
        }
        for f in d1 {
            if templated(ast, f) {
                continue;
            }
            put_derived(ast, &mut used, f, OdrUseKind::Virtual, ast.decls.get(f).loc());
        }
        for f in alloc {
            if templated(ast, f) {
                continue;
            }
            let n = ast.decls.get(f);
            let dealloc = n.name().as_operator().is_some_and(|op| {
                matches!(op, OverloadedOperator::Delete | OverloadedOperator::ArrayDelete)
            });
            let ctx = n.ctx().map(|c| ast.first(c));
            let member = ctx.is_some_and(|c| crate::assoc::is_class_kind(ast.decls.get(c).kind()));
            let hit = if member {
                let c = ctx.expect("checked");
                ctor_classes
                    .get(&c)
                    .copied()
                    .or_else(|| if dealloc { dtor_classes.get(&c).copied() } else { None })
            } else if replaceable_global(ast, f) {
                ctor_witness.or(if dealloc { dtor_witness } else { None })
            } else {
                None
            };
            if let Some(at) = hit {
                put_derived(ast, &mut used, f, OdrUseKind::ClassAllocation, at);
            }
        }
        Derived { used, unconsumed }
    }
}

/// Records derived kind `kind` on `f` and, as `ViaSpecialization`, on
/// the end of its `instantiated_from` chain.
fn put_derived(
    ast: &Ast,
    used: &mut FxHashMap<DeclId, (OdrUseKind, Loc)>,
    f: DeclId,
    kind: OdrUseKind,
    at: Loc,
) {
    used.entry(f).or_insert((kind, at));
    let p = pattern_end(ast, f);
    if p != f {
        used.entry(p).or_insert((OdrUseKind::ViaSpecialization, at));
    }
}

/// The end of the `instantiated_from` chain of first declaration `f`, as
/// first declarations (`f` itself when it was not instantiated). The call
/// operator of a closure type an instantiation rebuilt continues to the
/// pattern closure's ([`OdrUses::note_closure_pattern`]).
pub fn pattern_end(ast: &Ast, f: DeclId) -> DeclId {
    let mut p = f;
    for _ in 0..64 {
        let Some(q) = ast
            .instantiated_from(p)
            .map(|q| ast.first(q))
            .or_else(|| ast.odr_uses.closure_patterns.get(&p).copied())
        else {
            break;
        };
        if q == p {
            break;
        }
        p = q;
    }
    p
}

/// Whether `d` is declared in a dependent context: a member of a class
/// template's pattern or of a local class of a function template. Such a
/// declaration is answered through its instantiations.
fn templated(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
}

/// Whether instantiation unit `u` (a pattern function, at the end of its
/// `instantiated_from` chain) is templated: a function template's pattern
/// or a function declared in a dependent context. Only such a unit's
/// body can be left uninstantiated.
fn templated_unit(ast: &Ast, u: DeclId) -> bool {
    templated(ast, u)
        || ast.redecls_of(u).any(|r| ast.described_template(r).is_some() || templated(ast, r))
}

/// Adds class `c` and every base of it, transitively, to `set` with
/// witness `at`, keeping the witness of a class already there.
fn close_over_bases(ast: &Ast, c: DeclId, at: Loc, set: &mut FxHashMap<DeclId, Loc>) {
    let mut stack = vec![c];
    while let Some(c) = stack.pop() {
        if set.contains_key(&c) {
            continue;
        }
        set.insert(c, at);
        let Some(def) = ast.definition(c) else { continue };
        for b in ast.decls.bases(def, &ast.lists) {
            if let Some(r) = ast.types.as_record(b.ty) {
                stack.push(ast.first(r));
            }
        }
    }
}

/// Whether `f` is a global `operator new`, `new[]`, `delete` or `delete[]`
/// that a new- or delete-expression can select with no placement
/// arguments: its second parameter, if any, is not a pointer (the
/// reserved placement forms take `void*`). The others are used only where
/// a new-expression names them, which records the mark.
fn replaceable_global(ast: &Ast, f: DeclId) -> bool {
    let n = ast.decls.get(f);
    let Some(ctx) = n.ctx() else { return false };
    if ast.decls.get(ctx).kind() != DeclKind::TranslationUnit {
        return false;
    }
    let Some(ty) = n.ty() else { return true };
    match ast.types.proto(ty) {
        Some(proto) => ast.types.params(proto).get(1).is_none_or(|&p| !ast.types.is_pointer(p)),
        None => true,
    }
}

/// Whether `d` declares a function or variable entity the query answers
/// (spec/ast.md §29.6.1).
pub fn is_entity(ast: &Ast, d: DeclId) -> bool {
    let kind = ast.decls.get(d).kind();
    kind.payload() == PayloadClass::Var || kind.is_function() && kind != DeclKind::CXXDeductionGuide
}

impl Ast {
    /// Whether this unit odr-uses the entity `d` declares (spec/ast.md
    /// §29.6): `None` for a declaration that is not a function or
    /// variable. Read on the finished unit, after end-of-unit
    /// instantiation. The derived clauses are computed on the first
    /// query, linear in the declarations.
    pub fn odr_use(&self, d: DeclId) -> Option<OdrUse> {
        if !is_entity(self, d) {
            return None;
        }
        let first = self.first(d);
        let rec = &self.odr_uses;
        let row = rec.rows.get(&first).copied();
        let mut kinds = row.map_or(OdrUseKinds::EMPTY, |r| r.kinds);
        let pattern = row.and_then(|r| r.pattern);
        if !rec.on {
            return Some(OdrUse {
                state: OdrUseState::Unknown(OdrUnknown::NotRecorded),
                kinds,
                witness: None,
                pattern,
            });
        }
        if let Some(w) = row.and_then(|r| r.witness) {
            if let Some(&(k, _)) = rec.derived(self).used.get(&first) {
                kinds.insert(k);
            }
            return Some(OdrUse { state: OdrUseState::Used, kinds, witness: Some(w), pattern });
        }
        if let Some(&(kind, loc)) = rec.derived(self).used.get(&first) {
            kinds.insert(kind);
            let w = OdrWitness { loc, holder: None, kind };
            return Some(OdrUse { state: OdrUseState::Used, kinds, witness: Some(w), pattern });
        }
        if rec.derived(self).unconsumed.contains(&first) {
            kinds.insert(OdrUseKind::UnconsumedDefault);
        }
        let state = if self.decls.get(first).kind() == DeclKind::CXXDestructor
            && self.decls.function(first).is_some_and(|f| f.spec.is_trivial())
        {
            OdrUseState::Unknown(OdrUnknown::TrivialDestructor)
        } else if rec.prefix_unrecorded || self.modules.owner(first).unit != 0 {
            OdrUseState::Unknown(OdrUnknown::NotRecorded)
        } else if rec.invalid_unit {
            OdrUseState::Unknown(OdrUnknown::InvalidUnit)
        } else {
            OdrUseState::NotUsed
        };
        Some(OdrUse { state, kinds, witness: None, pattern })
    }
}

/// The `-fkiln-dump-odr-uses` dump (spec/ast.md §29.6.8): one line per
/// function and variable entity whose first declaration is in `main`, in
/// declaration order,
/// `odr-use <state> <kinds> "<entity key>" [witness <pos> in "<holder
/// key>"] [pattern <pos>]`. A position is `line:col` in the main file
/// and `file:line:col` elsewhere. Builtins and implicit variables are
/// left out.
#[expect(clippy::disallowed_methods, reason = "position: odr-use dump output")]
pub fn dump(ast: &Ast, sm: &SourceManager, main: Option<FileId>) -> String {
    use std::fmt::Write as _;
    let pos = |loc: Loc| -> String {
        match sm.line_col(sm.expansion_loc(loc)) {
            Some(lc) if Some(lc.file) == main => format!("{}:{}", lc.line, lc.col),
            Some(lc) => {
                let n = sm.file_name(lc.file);
                let base = n.rsplit(['/', '\\']).next().unwrap_or(n);
                format!("{base}:{}:{}", lc.line, lc.col)
            }
            None => "?".to_owned(),
        }
    };
    let in_main = |loc: Loc| {
        main.is_some() && sm.line_col(sm.expansion_loc(loc)).is_some_and(|lc| Some(lc.file) == main)
    };
    // Closure and unnamed-tag locations print the file's base name, so a
    // golden does not depend on the directory the compile ran from.
    let names = crate::dump::AstNames::for_keys(ast, sm).with_basename_locations();
    let mut out = String::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if !is_entity(ast, d)
            || ast.first(d) != d
            || ast.decls.builtin_id(d).is_some()
            || ast.decls.lib_builtin(d).is_some()
            || n.kind().payload() == PayloadClass::Var && n.has(DeclFlags::IMPLICIT)
            || !in_main(n.loc())
        {
            continue;
        }
        let Some(a) = ast.odr_use(d) else { continue };
        let _ = write!(out, "odr-use {} ", a.state);
        if a.kinds.is_empty() {
            out.push('-');
        } else {
            for (i, k) in a.kinds.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(k.name());
            }
        }
        let _ = write!(out, " {:?}", names.decl_key(d));
        if let Some(w) = a.witness {
            let _ = write!(out, " witness {}", pos(w.loc));
            if let Some(h) = w.holder {
                let _ = write!(out, " in {:?}", names.decl_key(h));
            }
        }
        if let Some(p) = a.pattern {
            let _ = write!(out, " pattern {}", pos(p.loc));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reasons of `Unknown` are a stable, closed list (spec/ast.md
    /// §29.6.2): a consumer counts by these names. Renaming, removing or
    /// adding one is a contract change and must update this test and the
    /// spec table together.
    #[test]
    fn unknown_reasons_are_stable() {
        let names: Vec<&str> = OdrUnknown::ALL.iter().map(|r| r.name()).collect();
        assert_eq!(names, ["not-recorded", "trivial-destructor", "invalid-unit"]);
        for r in OdrUnknown::ALL {
            assert_eq!(OdrUnknown::from_name(r.name()), Some(r));
            // `ALL` is the closed list: every variant is in it.
            match r {
                OdrUnknown::NotRecorded
                | OdrUnknown::TrivialDestructor
                | OdrUnknown::InvalidUnit => {}
            }
        }
        assert_eq!(
            OdrUseState::Unknown(OdrUnknown::TrivialDestructor).to_string(),
            "unknown(trivial-destructor)"
        );
        assert_eq!(OdrUseState::NotUsed.to_string(), "not-used");
        assert_eq!(OdrUseState::Used.to_string(), "used");
    }

    /// The kind spellings are stable too (spec/ast.md §29.6.4), and the
    /// odr kinds are exactly the first twelve.
    #[test]
    fn kinds_are_stable() {
        let names: Vec<&str> = OdrUseKind::ALL.iter().map(|k| k.name()).collect();
        assert_eq!(
            names,
            [
                "named",
                "implicit",
                "default-arg",
                "default-member-init",
                "reflection",
                "recursive",
                "imported",
                "via-specialization",
                "virtual",
                "class-allocation",
                "pattern-instantiated",
                "pattern-unheld",
                "pattern",
                "unconsumed-default",
                "const-eval-definition",
                "definition-only",
            ]
        );
        for (i, k) in OdrUseKind::ALL.into_iter().enumerate() {
            assert_eq!(k as usize, i);
            assert_eq!(OdrUseKind::from_name(k.name()), Some(k));
            assert_eq!(k.is_odr(), i < 12, "{k:?}");
        }
    }

    #[test]
    fn first_odr_record_is_the_witness() {
        let mut t = OdrUses::default();
        t.enable();
        let e = DeclId::new(7);
        let h = DeclId::new(3);
        let l1 = Loc::from_raw(10);
        let l2 = Loc::from_raw(20);
        t.note(e, l1, None, None, OdrUseKind::DefinitionOnly);
        t.note(e, l2, Some(h), None, OdrUseKind::Implicit);
        t.note(e, l1, None, None, OdrUseKind::Named);
        let r = t.rows[&e];
        assert_eq!(
            r.witness,
            Some(OdrWitness { loc: l2, holder: Some(h), kind: OdrUseKind::Implicit })
        );
        assert!(
            r.kinds.contains(OdrUseKind::Named) && r.kinds.contains(OdrUseKind::DefinitionOnly)
        );
        assert_eq!(t.marks(), 3);
    }
}
