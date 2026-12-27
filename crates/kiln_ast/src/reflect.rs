//! Reflections (spec/reflection.md §2).
//!
//! WP-267 spike (`-freflection`): the table interns the entity a
//! `std::meta::info` value designates. A [`ReflectionId`] is a dense index
//! into it, so a value the Oven hands back (a scalar of shadow kind
//! `Reflection`, frozen as `Scalar::Reflection`) is looked up again with
//! [`ReflectionTable::get`]. Ids are 1-based like every arena id; the
//! Oven's 8-byte value keeps `index - 1` in its low word
//! ([`ReflectionId::bits`]) and an optional typedef alignment in the high
//! word. Id 1 is the null reflection and an all-zero (value-initialized)
//! `std::meta::info` is null.
//!
//! Mapping (spec/reflection.md §2, spec/reflection-repr.md; P2996R13 [expr.reflect],
//! [meta.reflection]): the id *is* the identity — two reflections are
//! equal iff their ids are. Every variant is keyed so that equal entities
//! intern equal:
//! - a type keeps a top-level alias (`Typedef` of the alias's first
//!   declaration, or an alias template specialization with canonical
//!   arguments); everything else is canonical ([`Ast::reflection_type`]);
//! - a declaration, namespace or namespace alias is its first declaration;
//! - a template is the canonical `TemplateName` of its first declaration;
//! - a value or object is a content-interned `ConstValueId`.

use crate::ast::Ast;
use crate::ids::{
    AnnId, ConstValueId, DeclId, DmsId, QualType, RawId, ReflectionId, TemplateNameId,
};
use crate::mem::{HeapSize, MemReport, MemRow};
use crate::types::TypeView;
use kiln_source::fx::FxHashMap;

/// The entity a reflection designates (spec/reflection.md §2.2,
/// spec/reflection-repr.md §1).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub enum Reflectee {
    /// The null reflection (a value-initialized `std::meta::info`).
    Null,
    /// A type: canonical, except that a top-level alias is kept
    /// ([`Ast::reflection_type`]).
    Type(QualType),
    /// A declaration that is not a namespace, namespace alias or template:
    /// variable, function, data member, enumerator, structured binding,
    /// parameter (first declaration).
    Decl(DeclId),
    /// A namespace, including the global namespace (first declaration).
    Namespace(DeclId),
    /// A namespace alias itself (`dealias` unwraps it).
    NamespaceAlias(DeclId),
    /// A class, variable, function, alias or concept template (canonical
    /// name of the first declaration).
    Template(TemplateNameId),
    /// A value of structural type (`reflect_constant`; the store value
    /// carries its type).
    Value(ConstValueId),
    /// An object of static storage duration (`reflect_object`): the
    /// interned pointer to it.
    Object(ConstValueId),
    /// The `index`-th direct base-specifier of class `derived` (first
    /// declaration).
    BaseSpec(DeclId, u32),
    /// A data member description (reserved: M6-08).
    DataMemberSpec(DmsId),
    /// An annotation (reserved).
    Annotation(AnnId),
    /// The `index`-th parameter of function `function` (first
    /// declaration) as P3096 `parameters_of` designates it: the function
    /// parameter, not the variable a definition introduces for it
    /// (`variable_of` maps one to the other; spec/reflection-queries.md).
    /// WP-478's `parameters_of` builds these.
    FnParam(DeclId, u32),
}

const _: () = assert!(size_of::<Reflectee>() <= 12);

impl Reflectee {
    /// The declaration a `Decl`/`Namespace`/`NamespaceAlias` reflection
    /// keys on (the dense index's slot).
    fn decl_key(self) -> Option<DeclId> {
        match self {
            Reflectee::Decl(d) | Reflectee::Namespace(d) | Reflectee::NamespaceAlias(d) => Some(d),
            _ => None,
        }
    }

    /// The `aux` tag of a `CXXReflectExpr` whose operand is a dependent
    /// qualified name (`^^T::x`, spec/reflection-repr.md §2): `a` is the
    /// `DependentScopeDeclRefExpr` it is resolved from at instantiation.
    /// No reflectee kind uses it.
    pub const DEPENDENT_NAME_TAG: u8 = 12;

    /// The kind tag stored in a `CXXReflectExpr`'s `aux` (and printed by
    /// the dump).
    pub fn tag(self) -> u8 {
        match self {
            Reflectee::Type(_) => 0,
            Reflectee::Decl(_) => 1,
            Reflectee::Null => 2,
            Reflectee::Namespace(_) => 3,
            Reflectee::NamespaceAlias(_) => 4,
            Reflectee::Template(_) => 5,
            Reflectee::Value(_) => 6,
            Reflectee::Object(_) => 7,
            Reflectee::BaseSpec(..) => 8,
            Reflectee::DataMemberSpec(_) => 9,
            Reflectee::Annotation(_) => 10,
            Reflectee::FnParam(..) => 11,
        }
    }

    /// The kind's name (`-ast-dump`, notes).
    pub fn kind_name(self) -> &'static str {
        match self {
            Reflectee::Null => "null",
            Reflectee::Type(_) => "type",
            Reflectee::Decl(_) => "decl",
            Reflectee::Namespace(_) => "namespace",
            Reflectee::NamespaceAlias(_) => "namespace-alias",
            Reflectee::Template(_) => "template",
            Reflectee::Value(_) => "value",
            Reflectee::Object(_) => "object",
            Reflectee::BaseSpec(..) => "base",
            Reflectee::DataMemberSpec(_) => "data-member-spec",
            Reflectee::Annotation(_) => "annotation",
            Reflectee::FnParam(..) => "parameter",
        }
    }

    /// The one-word payload stored in a `CXXReflectExpr`'s `a` (a
    /// `BaseSpec` or `FnParam` stores its class or function; the index
    /// lives in the table).
    pub fn payload(self) -> u32 {
        match self {
            Reflectee::Null => 0,
            Reflectee::Type(t) => t.raw(),
            Reflectee::Decl(d)
            | Reflectee::Namespace(d)
            | Reflectee::NamespaceAlias(d)
            | Reflectee::BaseSpec(d, _)
            | Reflectee::FnParam(d, _) => d.raw(),
            Reflectee::Template(n) => n.raw(),
            Reflectee::Value(v) | Reflectee::Object(v) => v.raw(),
            Reflectee::DataMemberSpec(m) => m.raw(),
            Reflectee::Annotation(a) => a.raw(),
        }
    }

    /// The reflectee a `(tag, payload)` pair encodes, for the one-word
    /// kinds (`None` for `BaseSpec`, `FnParam` and unknown tags: those are
    /// read from the table).
    pub fn decode(tag: u8, a: u32) -> Option<Reflectee> {
        Some(match tag {
            0 => Reflectee::Type(QualType::from_raw(a).unwrap_or(QualType::ERROR)),
            1 => Reflectee::Decl(DeclId::try_new(a)?),
            2 => Reflectee::Null,
            3 => Reflectee::Namespace(DeclId::try_new(a)?),
            4 => Reflectee::NamespaceAlias(DeclId::try_new(a)?),
            5 => Reflectee::Template(TemplateNameId::try_new(a)?),
            6 => Reflectee::Value(ConstValueId::try_new(a)?),
            7 => Reflectee::Object(ConstValueId::try_new(a)?),
            9 => Reflectee::DataMemberSpec(DmsId::try_new(a)?),
            10 => Reflectee::Annotation(AnnId::try_new(a)?),
            _ => return None,
        })
    }
}

/// Interned reflections (spec/reflection.md §2.2).
#[derive(Debug, kiln_snap::Snap)]
pub struct ReflectionTable {
    items: Vec<Reflectee>,
    /// Reflections not found through `by_decl`.
    map: FxHashMap<Reflectee, ReflectionId>,
    /// Dense `DeclId index -> ReflectionId index` (0 = none) for the
    /// declaration kinds, the common case (append-only; 4 B per declaration
    /// up to the highest one reflected; spec/reflection-repr.md §3).
    by_decl: Vec<u32>,
    /// The most reflections (null included) the table holds.
    limit: usize,
    /// The data member descriptions by `DmsId` index − 1
    /// ([`ReflectionTable::set_dms`]).
    dms: Vec<DmsDesc>,
}

/// A data member description (the evaluator's `Dms`, which lives in the
/// Oven) as AST queries and the mangler read it (spec/reflection.md §8.3:
/// `ds`). The end of every parse copies the Oven's table in, with
/// `-fsyntax-only` and after errors too; codegen does so again.
#[derive(Clone, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub struct DmsDesc {
    /// The member type.
    pub ty: QualType,
    /// The identifier; `None` for an unnamed bit-field.
    pub name: Option<kiln_source::symbol::Symbol>,
    /// `alignas(A)`, if given.
    pub alignment: Option<u32>,
    /// The bit-field width, if given.
    pub bit_width: Option<u32>,
    /// `[[no_unique_address]]`.
    pub nua: bool,
    /// The annotations (constant reflections).
    pub annotations: Vec<ReflectionId>,
}

/// [`ReflectionTable::intern`] of a new reflection into a full table: the
/// caller diagnoses it (`sema_too_many_reflections`), never a panic.
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct ReflectionTableFull {
    /// The table's capacity (null included).
    pub limit: usize,
}

impl Default for ReflectionTable {
    fn default() -> Self {
        // Every id fits a `u32`, and its Oven value `index - 1` too.
        Self::with_limit(u32::MAX as usize)
    }
}

impl ReflectionTable {
    /// An empty table (just the null reflection) that holds at most
    /// `limit` reflections, null included (at least 1, at most
    /// `u32::MAX`, the id space).
    pub fn with_limit(limit: usize) -> Self {
        let mut map = FxHashMap::default();
        map.insert(Reflectee::Null, ReflectionId::NULL);
        let limit = limit.clamp(1, u32::MAX as usize);
        ReflectionTable {
            items: vec![Reflectee::Null],
            map,
            by_decl: Vec::new(),
            limit,
            dms: Vec::new(),
        }
    }

    /// Records the data member descriptions, `DmsId` index − 1 each (the
    /// end of the parse and codegen, from the Oven; replaces any set
    /// before).
    pub fn set_dms(&mut self, dms: Vec<DmsDesc>) {
        self.dms = dms;
    }

    /// The data member description `id`: `None` while the parse runs,
    /// until [`Self::set_dms`] has recorded it.
    pub fn dms(&self, id: DmsId) -> Option<&DmsDesc> {
        (id.index() as usize).checked_sub(1).and_then(|i| self.dms.get(i))
    }

    /// The id of `r`, interning it; an error when `r` is new and the
    /// table already holds its limit (a reflection interned before still
    /// answers).
    pub fn intern(&mut self, r: Reflectee) -> Result<ReflectionId, ReflectionTableFull> {
        if let Some(id) = self.find(r) {
            return Ok(id);
        }
        let full = ReflectionTableFull { limit: self.limit };
        if self.items.len() >= self.limit {
            return Err(full);
        }
        let id =
            u32::try_from(self.items.len() + 1).ok().and_then(ReflectionId::try_new).ok_or(full)?;
        self.items.push(r);
        let slot = r.decl_key().map(|d| d.index() as usize);
        match slot {
            Some(i) if self.by_decl.get(i).is_none_or(|&v| v == 0) => {
                if self.by_decl.len() <= i {
                    self.by_decl.resize(i + 1, 0);
                }
                self.by_decl[i] = id.index();
            }
            _ => {
                self.map.insert(r, id);
            }
        }
        Ok(id)
    }

    /// The id of `r` if it is interned.
    pub fn find(&self, r: Reflectee) -> Option<ReflectionId> {
        if let Some(d) = r.decl_key() {
            let hit = self.by_decl.get(d.index() as usize).and_then(|&v| ReflectionId::try_new(v));
            if let Some(id) = hit.filter(|&id| self.get(id) == r) {
                return Some(id);
            }
        }
        self.map.get(&r).copied()
    }

    /// The entity `id` designates (`Null` for an id this table did not
    /// hand out, e.g. a raw value forged by a bit cast).
    pub fn get(&self, id: ReflectionId) -> Reflectee {
        self.items.get(id.index() as usize - 1).copied().unwrap_or(Reflectee::Null)
    }

    /// The most reflections (null included) the table holds.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// The number of interned reflections (including null).
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Always false: the null reflection is always present.
    pub fn is_empty(&self) -> bool {
        false
    }
}

impl HeapSize for ReflectionTable {
    fn heap_bytes(&self) -> MemReport {
        let mut r = MemReport::new();
        r.push(MemRow::of_vec("items", &self.items));
        r.push(MemRow::of_map("map", &self.map));
        r.push(MemRow::of_vec("by_decl", &self.by_decl));
        r.push(MemRow::of_vec("dms", &self.dms));
        r
    }
}

/// Encoded reflection-carried alignment (WP-4171, WP-4401, WP-4402).
///
/// A `std::meta::info` value's upper 32 bits carry zero, a plain power-of-two
/// byte alignment (top-level only, bit 31 clear), or a tagged shift register
/// (bit 31 set, bit 30 clear) holding six 5-bit alignment exponents
/// (`0` = default, `1..=31` = `1 << (e - 1)` bytes) for indirection levels
/// `0..6` (peeling pointer/reference layers). A single top-level alignment
/// always normalizes to the untagged power-of-two form.
#[derive(Debug)]
pub struct ReflAlign;

impl ReflAlign {
    /// Maximum indirection depth tracked by the packed 32-bit encoding.
    pub const MAX_LEVELS: usize = 6;
    const TAG: u32 = 1 << 31;
    const RESERVED_BIT: u32 = 1 << 30;
    const PAYLOAD_MASK: u32 = 0x3fff_ffff;
    const LANE_MASK: u32 = 0x1f;

    #[inline]
    const fn align_to_exp(a: u32) -> u32 {
        if a == 0 || (a & Self::TAG) != 0 || !a.is_power_of_two() {
            0
        } else {
            a.trailing_zeros() + 1
        }
    }

    #[inline]
    const fn exp_to_align(e: u32) -> u32 {
        if e == 0 { 0 } else { 1u32 << (e - 1) }
    }

    /// Whether `raw` is a valid non-zero encoded reflection alignment.
    #[inline]
    pub const fn is_valid_nonzero(raw: u32) -> bool {
        if raw == 0 {
            false
        } else if (raw & Self::TAG) == 0 {
            raw.is_power_of_two()
        } else {
            (raw & Self::RESERVED_BIT) == 0 && ((raw & Self::PAYLOAD_MASK) >> 5) != 0
        }
    }

    /// Encodes up to [`Self::MAX_LEVELS`] indirection-level alignments
    /// (in bytes, power of two or `0`) into the canonical 32-bit word.
    #[must_use]
    pub fn encode_levels(levels: &[u32; Self::MAX_LEVELS]) -> u32 {
        let mut payload = 0u32;
        for (i, &a) in levels.iter().enumerate() {
            payload |= Self::align_to_exp(a) << (i * 5);
        }
        if (payload >> 5) == 0 {
            Self::exp_to_align(payload & Self::LANE_MASK)
        } else {
            Self::TAG | payload
        }
    }

    /// The top-level (level 0) alignment in bytes, or `0` when natural.
    #[inline]
    #[must_use]
    pub const fn outer(raw: u32) -> u32 {
        if raw == 0 {
            0
        } else if (raw & Self::TAG) == 0 {
            raw
        } else {
            Self::exp_to_align(raw & Self::LANE_MASK)
        }
    }

    /// Shifts all levels down by one pointer/reference indirection
    /// (`T` -> `T*` / `T&`).
    #[inline]
    #[must_use]
    pub const fn push_indirection(raw: u32) -> u32 {
        if raw == 0 {
            return 0;
        }
        if (raw & Self::TAG) == 0 {
            let e0 = Self::align_to_exp(raw);
            if e0 == 0 { 0 } else { Self::TAG | (e0 << 5) }
        } else {
            let shifted = ((raw & Self::PAYLOAD_MASK) << 5) & Self::PAYLOAD_MASK;
            if shifted == 0 { 0 } else { Self::TAG | shifted }
        }
    }

    /// Strips one pointer/reference indirection (`T*` / `T&` -> `T`).
    #[inline]
    #[must_use]
    pub const fn pop_indirection(raw: u32) -> u32 {
        if raw == 0 || (raw & Self::TAG) == 0 {
            return 0;
        }
        let shifted = (raw & Self::PAYLOAD_MASK) >> 5;
        if (shifted >> 5) == 0 {
            Self::exp_to_align(shifted & Self::LANE_MASK)
        } else {
            Self::TAG | shifted
        }
    }

    /// Clears only the top-level (level 0) alignment, preserving inner levels.
    #[inline]
    #[must_use]
    pub const fn without_outer(raw: u32) -> u32 {
        if raw == 0 || (raw & Self::TAG) == 0 { 0 } else { raw & !Self::LANE_MASK }
    }
}

impl ReflectionId {
    /// The null reflection (a value-initialized `std::meta::info`).
    pub const NULL: ReflectionId = ReflectionId::new(1);

    /// The identity word of the Oven's reflection value (`index - 1`,
    /// so null is all zeros).
    pub fn bits(self) -> u64 {
        u64::from(self.index() - 1)
    }

    /// The evaluator's eight-byte representation, with optional encoded
    /// typedef alignment in its upper word. The lower word remains the
    /// identity.
    pub fn bits_with_alignment(self, alignment: u32) -> u64 {
        (u64::from(alignment) << 32) | self.bits()
    }

    /// Decodes the identity and optional encoded alignment of an evaluator
    /// value.
    pub fn decode_value(v: u128) -> Option<(Self, u32)> {
        let v = u64::try_from(v).ok()?;
        let id = Self::from_bits(u128::from(v as u32))?;
        let alignment = (v >> 32) as u32;
        (alignment == 0 || (id != Self::NULL && ReflAlign::is_valid_nonzero(alignment)))
            .then_some((id, alignment))
    }

    /// The reflection whose Oven value is `v` (`None` past the id space:
    /// a value no table handed out).
    pub fn from_bits(v: u128) -> Option<ReflectionId> {
        u32::try_from(v).ok().and_then(|v| v.checked_add(1)).and_then(ReflectionId::try_new)
    }
}

impl Ast {
    /// The type `^^t` reflects ([expr.reflect]/6, [meta.reflection]
    /// `dealias`): a top-level alias is kept — a typedef or alias
    /// declaration (keyed on its first declaration, over the canonical
    /// underlying type) or an alias template specialization (canonical
    /// name and converted arguments,
    /// [`crate::types::TypeContext::alias_converted`], so
    /// `^^A<1 + 2> == ^^A<3>`) — when it carries no qualifiers of its own;
    /// `Elaborated`, `Using` and paren sugar above it are looked through.
    /// Everything else is canonical, so `^^const I == ^^const int` and
    /// `^^decltype(1) == ^^int`, but `^^I != ^^int`.
    pub fn reflection_type(&mut self, t: QualType) -> QualType {
        let mut cur = t;
        while cur.quals_bits() == 0 && !self.types.is_dependent(cur) {
            match self.types.view(cur.ty()) {
                TypeView::Elaborated { named, .. } => cur = named,
                TypeView::Using { underlying, .. } => cur = underlying,
                TypeView::Paren(inner) => cur = inner,
                TypeView::Typedef { decl, underlying } => {
                    let first = self.first(decl);
                    let u = self.types.canonical(underlying);
                    return self.types.typedef_type(first, u).into();
                }
                TypeView::TemplateSpecialization {
                    name,
                    args,
                    underlying: Some(u),
                    alias: true,
                } => {
                    let n = self.types.canonical_template_name(name);
                    let a = self.types.alias_converted(cur.ty(), args);
                    let u = self.types.canonical(u);
                    return self.types.template_specialization(n, a, Some(u), true);
                }
                _ => break,
            }
        }
        self.types.canonical(t)
    }
}

impl Ast {
    /// The entity a `CXXReflectExpr` designates: the interned reflectee
    /// once it is not dependent, else the operand as written.
    pub fn reflect_operand(&self, e: crate::ids::ExprId) -> Reflectee {
        match self.exprs.reflect_value(e) {
            Some(id) => self.reflections.get(id),
            None => self.exprs.reflect_operand(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_source::Loc;
    use kiln_source::symbol::Interner;

    use super::*;
    use crate::types::{BuiltinType, TypeContext};

    /// A full table refuses a new reflection with an error (diagnosed by
    /// sema), and still answers for every reflection it holds.
    #[test]
    fn full_table_refuses_new_reflections() {
        let mut t = ReflectionTable::with_limit(3);
        let a = Reflectee::Decl(DeclId::new(7));
        let b = Reflectee::Type(BuiltinType::Int.qual_type());
        let c = Reflectee::Decl(DeclId::new(9));
        assert_eq!(t.intern(Reflectee::Null), Ok(ReflectionId::NULL));
        let ia = t.intern(a).expect("room for a");
        let ib = t.intern(b).expect("room for b");
        assert_eq!(t.len(), 3);
        assert_eq!(t.intern(c), Err(ReflectionTableFull { limit: 3 }));
        assert_eq!(t.len(), 3, "nothing interned");
        assert_eq!(t.intern(a), Ok(ia), "an interned reflection still answers");
        assert_eq!(t.intern(Reflectee::Null), Ok(ReflectionId::NULL));
        assert_eq!((t.get(ia), t.get(ib)), (a, b));
        let mut one = ReflectionTable::with_limit(0);
        assert_eq!(one.intern(a), Err(ReflectionTableFull { limit: 1 }));
    }

    /// `^^x` past the limit: the builder records no value (`b` = 0) on a
    /// non-dependent expression, which sema diagnoses
    /// (`Sema::build_reflect_expr`).
    #[test]
    fn reflect_expr_past_the_limit_has_no_value() {
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        ast.reflections = ReflectionTable::with_limit(2);
        let info = BuiltinType::MetaInfo.qual_type();
        let int = Reflectee::Type(BuiltinType::Int.qual_type());
        let tu = Reflectee::Decl(ast.tu);
        let ok = ast.builder().reflect_expr(int, info, Loc::INVALID, Loc::INVALID);
        let full = ast.builder().reflect_expr(tu, info, Loc::INVALID, Loc::INVALID);
        assert!(ast.exprs.reflect_value(ok).is_some());
        assert_eq!(ast.exprs.reflect_value(full), None);
        assert!(!ast.exprs.get(full).is_value_dependent());
        assert_eq!(ast.reflections.len(), 2);
    }
}
