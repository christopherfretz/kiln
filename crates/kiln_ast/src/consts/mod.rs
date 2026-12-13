//! Interned constant values: the [`ConstStore`] (spec/ast.md §9).
//!
//! Every result of constant evaluation that the AST retains is a
//! [`ConstValueId`] into the store. Values are **interned**: structurally
//! equal values (same type, same bits, same relocations) get the same id,
//! so template-argument equivalence ([temp.type]) and `ConstantExpr`
//! comparisons are id equality.
//!
//! # Value model (matches the Oven's memory, spec/oven.md)
//! - **Scalars** are inline in a 16-byte node: integers up to 64 bits,
//!   `bool`, floats up to 64 bits (exact IEEE bits), null pointers,
//!   pointers `(base, offset)`, pointers to member, reflections. Wider
//!   integers (`__int128`, `_BitInt(N)`) and floats (x87, binary128) put
//!   their bits in a word pool.
//! - **Aggregates** are a [`ByteImage`]: the object's bytes in target
//!   layout, a relocation table (byte offset → interned pointer-like
//!   value), a padding list (the "shadow summary": which bytes are not
//!   part of any value) and the active members of unions. The Oven freezes
//!   an allocation by copying its bytes and turning its shadow into these
//!   tables, and thaws one by `memcpy` plus one pass over [`ConstStore::shadow`].
//!
//! # Freeze / thaw (the Oven's use)
//! Freeze bottom-up: intern each pointer-like subobject with
//! [`ConstStore::push_scalar`] (a pointer into another frozen object uses
//! [`PtrBase::Const`]), then the aggregate with
//! [`ConstStore::push_aggregate`]. Thaw: [`ConstStore::get`] (or
//! [`ConstStore::bytes`] / [`ConstStore::relocs`] / [`ConstStore::shadow`]
//! / [`ConstStore::unions`]) — copy the bytes into a fresh allocation,
//! mark `Value` runs initialized, `Padding` runs uninitialized, and write
//! the provenance of each `Pointer` run; set each union's active member.
//! No layout is re-derived. The store contains no Oven logic.
//!
//! # Storage
//! A value is a 16-byte node (`ty`, a tag word, two payload words) plus,
//! for wide scalars, member-pointer paths and aggregates, slices of
//! append-only pools. The intern table stores only ids (hashbrown
//! `HashTable`, ~5 bytes per entry); keys are re-read from the pools.
//! Aggregates keep their 64-bit hash so growing the table never rehashes
//! images. All pools are addressed by `u32`: an image, and the sum of all
//! images, is limited to 4 GiB ([`ConstError::Capacity`]).

mod designate;
mod float;
pub mod fltstr;
mod print;
mod snap;
mod upath;
mod value;

pub use designate::{Designator, Step, Walk, walk as designate};
pub use float::{
    canonicalize_float_bits, format_float, format_float_clang, format_float_exact,
    format_float_gcc, to_f64,
};
pub use print::{IntStyle, Member, NoEnv, PrintEnv, PrintOptions, PrintStyle, Shape};
pub use upath::{
    canonical_union_path, canonical_union_pointer, union_default_member, union_members_entered,
    union_path_member,
};
pub use value::{
    ByteImage, ByteRange, ConstError, ConstValue, FloatKind, IntBits, MemberKind, NullKind,
    PtrBase, Reloc, Scalar, ShadowKind, ShadowRun, UnionMember, UnionPath, ValueKind,
};

use std::fmt;
use std::hash::Hasher;
use std::mem::size_of;

use hashbrown::HashTable;
use kiln_source::fx::FxHasher;

use crate::ids::{ConstValueId, DeclId, QualType, ReflectionId};
use crate::mem::{HeapSize, MemReport, MemRow};

/// A stored value's fixed-size header. (Like [`AggRec`] and [`Pools`],
/// public for tooling clients that name every type an AST holds,
/// WP-2120; the fields are private.)
#[doc(hidden)]
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub struct Node {
    ty: QualType,
    /// Bits 0..4: kind; 4..8: flags; 8..32: `extra` (24 bits).
    tag: u32,
    a: u32,
    b: u32,
}

// Compile-time layout check (never a runtime panic).
const _: () = assert!(size_of::<Node>() == 16);

mod kind {
    pub const INT: u32 = 1;
    pub const BOOL: u32 = 2;
    pub const FLOAT: u32 = 3;
    pub const NULL: u32 = 4;
    pub const PTR: u32 = 5;
    pub const MEMPTR: u32 = 6;
    pub const REFL: u32 = 7;
    pub const AGG: u32 = 8;
}
/// `INT`: the bits are signed.
const F_SIGNED: u32 = 1;
/// `PTR`: `b` is a word-pool index holding the 64-bit offset.
const F_WIDE: u32 = 1;
/// `PTR`: `b` is a word-pool index holding the 64-bit offset followed by
/// the base's second id ([`PtrBase::aux`]: a string literal's origin).
const F_AUX: u32 = 2;
/// `PTR`: `b` is a word-pool index holding the 64-bit offset, then the
/// base's second id when `F_AUX` is set, then the designated type
/// ([`Scalar::Pointer`] `designated`).
const F_DESIG: u32 = 4;
/// `PTR`: one past the end of its object ([`Scalar::Pointer`] `past`).
const F_PAST: u32 = 8;
/// `PTR`, in the `extra` field above the base code (bits 0..4): `b` is a
/// word-pool index holding the 64-bit offset, then the base's second id
/// (`F_AUX`), then the designated type (`F_DESIG`), then the union path
/// ([`Scalar::Pointer`] `unions`, WP-2200).
const X_UPATH: u32 = 16;
/// `PTR`: the bits of `extra` holding the base code.
const X_CODE: u32 = 0xf;
/// `MEMPTR`: member function.
const F_FUNCTION: u32 = 1;
/// `MEMPTR`: `derived` path.
const F_DERIVED: u32 = 2;

const fn tag(kind: u32, flags: u32, extra: u32) -> u32 {
    kind | (flags << 4) | (extra << 8)
}

impl Node {
    fn kind(self) -> u32 {
        self.tag & 0xf
    }
    fn flags(self) -> u32 {
        (self.tag >> 4) & 0xf
    }
    fn extra(self) -> u32 {
        self.tag >> 8
    }
}

/// A union path's span of the `paths` pool ([`UnionPath`] `i + 1` is
/// `upaths[i]`).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, kiln_snap::Snap)]
pub struct UpathRec {
    start: u32,
    len: u32,
}

/// Per-aggregate pool starts. `aggs[i + 1]` (always present: the vector
/// ends with a sentinel) gives the ends.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, kiln_snap::Snap)]
pub struct AggRec {
    bytes: u32,
    relocs: u32,
    padding: u32,
    unions: u32,
    hash: u64,
}

/// The pools (everything but the intern table, so the table's rehash
/// closure can borrow them while the table is borrowed mutably).
#[doc(hidden)]
#[derive(Debug, kiln_snap::Snap)]
pub struct Pools {
    pointer_bytes: u8,
    nodes: Vec<Node>,
    words: Vec<u64>,
    paths: Vec<DeclId>,
    aggs: Vec<AggRec>,
    bytes: Vec<u8>,
    relocs: Vec<Reloc>,
    padding: Vec<ByteRange>,
    unions: Vec<UnionMember>,
    /// Union paths ([`UnionPath`]), spans of `paths`.
    upaths: Vec<UpathRec>,
}

/// The extent of a [`ConstStore`] at some point ([`ConstStore::mark`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ConstMark {
    nodes: usize,
    words: usize,
    paths: usize,
    aggs: usize,
    bytes: usize,
    relocs: usize,
    padding: usize,
    unions: usize,
}

/// The interned, append-only store of constant values (spec/ast.md §9.1).
///
/// `Default` assumes 8-byte pointers; `Ast::new` uses
/// [`ConstStore::with_pointer_bytes`] with `TargetTypes::pointer_bytes`.
pub struct ConstStore {
    pools: Pools,
    table: HashTable<ConstValueId>,
    /// The union paths' index (raw [`UnionPath`] ids), keyed by
    /// [`hash_path`]; rebuilt from the pools after a snapshot restore.
    upath_ix: HashTable<u32>,
}

impl Default for ConstStore {
    fn default() -> Self {
        Self::with_pointer_bytes(8)
    }
}

impl fmt::Debug for ConstStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConstStore")
            .field("values", &self.pools.nodes.len())
            .field("aggregates", &(self.pools.aggs.len() - 1))
            .field("image_bytes", &self.pools.bytes.len())
            .finish_non_exhaustive()
    }
}

fn fx_finish(h: FxHasher) -> u64 {
    // FxHash's low bits are its weakest; hashbrown indexes buckets by them.
    h.finish().rotate_left(26)
}

fn to_u32(n: usize, what: &'static str) -> Result<u32, ConstError> {
    u32::try_from(n).map_err(|_| ConstError::Capacity(what))
}

impl ConstStore {
    /// Bytes of the fixed per-value header (the node); every value costs
    /// this plus its pool slices plus ~5 bytes of intern table.
    pub const NODE_BYTES: usize = size_of::<Node>();

    /// An empty store for a target with `pointer_bytes`-byte pointers (the
    /// width of pointer-like subobjects in images).
    pub fn with_pointer_bytes(pointer_bytes: u8) -> Self {
        ConstStore {
            pools: Pools {
                pointer_bytes,
                nodes: Vec::new(),
                words: Vec::new(),
                paths: Vec::new(),
                aggs: vec![AggRec::default()],
                bytes: Vec::new(),
                relocs: Vec::new(),
                padding: Vec::new(),
                unions: Vec::new(),
                upaths: Vec::new(),
            },
            table: HashTable::new(),
            upath_ix: HashTable::new(),
        }
    }

    /// The target pointer width this store was created with.
    pub fn pointer_bytes(&self) -> u8 {
        self.pools.pointer_bytes
    }

    /// Number of distinct values.
    pub fn len(&self) -> usize {
        self.pools.nodes.len()
    }

    /// True if no value has been interned.
    pub fn is_empty(&self) -> bool {
        self.pools.nodes.is_empty()
    }

    /// Every id, in interning order.
    pub fn ids(&self) -> impl Iterator<Item = ConstValueId> + '_ {
        (1..=self.pools.nodes.len() as u32).map(ConstValueId::new)
    }

    /// Bytes of interned content: the length of every pool times its
    /// element size (value headers, words, paths, aggregate records, image
    /// bytes, relocations, padding and union tables), not capacities or the
    /// intern table. Deterministic on every 64-bit host and unchanged by
    /// pushing a value that is already present, so the difference across a
    /// push is what interning it added (the Oven's `frozen_bytes`).
    pub fn content_bytes(&self) -> u64 {
        fn n<T>(v: &[T]) -> u64 {
            size_of_val(v) as u64
        }
        let p = &self.pools;
        n(&p.nodes)
            + n(&p.words)
            + n(&p.paths)
            + n(&p.aggs)
            + n(&p.bytes)
            + n(&p.relocs)
            + n(&p.padding)
            + n(&p.unions)
            + n(&p.upaths)
    }

    /// Interns a union path (spec/ast.md §9.1 "Union paths"): the
    /// `FieldDecl`s of the union members a pointer's designator enters
    /// off their union's default member, outermost first. The empty list
    /// is [`UnionPath::NONE`]; equal lists get equal ids.
    ///
    /// # Errors
    /// [`ConstError::Capacity`] on id or pool exhaustion.
    pub fn push_union_path(&mut self, path: &[DeclId]) -> Result<UnionPath, ConstError> {
        if path.is_empty() {
            return Ok(UnionPath::NONE);
        }
        let h = hash_path(path);
        if let Some(&i) = self.upath_ix.find(h, |&i| self.pools.upath(i) == path) {
            return Ok(UnionPath(i));
        }
        let p = &mut self.pools;
        let start = to_u32(p.paths.len(), "union path pool")?;
        to_u32(p.paths.len() + path.len(), "union path pool")?;
        let id = to_u32(p.upaths.len() + 1, "union path count")?;
        p.paths.extend_from_slice(path);
        p.upaths.push(UpathRec { start, len: path.len() as u32 });
        let pools = &self.pools;
        self.upath_ix.insert_unique(h, id, |&i| hash_path(pools.upath(i)));
        Ok(UnionPath(id))
    }

    /// The members union path `p` lists (empty for [`UnionPath::NONE`]
    /// and for an id not from this store).
    pub fn union_path(&self, p: UnionPath) -> &[DeclId] {
        self.pools.upath(p.0)
    }

    /// The store's extent now, for [`ConstStore::truncate`].
    pub fn mark(&self) -> ConstMark {
        let p = &self.pools;
        ConstMark {
            nodes: p.nodes.len(),
            words: p.words.len(),
            paths: p.paths.len(),
            aggs: p.aggs.len(),
            bytes: p.bytes.len(),
            relocs: p.relocs.len(),
            padding: p.padding.len(),
            unions: p.unions.len(),
        }
    }

    /// True if any constant interned since `mark` references an [`ExprId`]
    /// with index `>` `expr_limit` (WP-5207).
    pub(crate) fn has_expr_after(&self, mark: &ConstMark, expr_limit: u32) -> bool {
        let hit = |e: crate::ids::ExprId| e.index() > expr_limit;
        for i in mark.nodes..self.pools.nodes.len() {
            let id = ConstValueId::new(i as u32 + 1);
            if let ConstValue::Scalar(Scalar::Pointer { base, .. }) = self.get(id) {
                let bad = match base {
                    PtrBase::StringLit { origin, .. } | PtrBase::Label { origin, .. } => {
                        hit(origin)
                    }
                    PtrBase::LabelDiff { plus, minus, .. } => hit(plus) || hit(minus),
                    PtrBase::Const(_)
                    | PtrBase::TypeInfo(_)
                    | PtrBase::Decl(_)
                    | PtrBase::Function(_)
                    | PtrBase::Temporary(_)
                    | PtrBase::Absolute => false,
                };
                if bad {
                    return true;
                }
            }
        }
        false
    }

    /// Drops every value interned since `mark` was taken, with its intern
    /// table entry: the store is as it was at the mark (an evaluation
    /// session's result is frozen, read and dropped this way,
    /// spec/eval-session.md §4.1). The caller guarantees that no id
    /// above the mark is held anywhere. A mark from a larger store (taken
    /// before an earlier truncation to a smaller one) leaves the store
    /// unchanged.
    pub fn truncate(&mut self, mark: ConstMark) {
        let n = self.pools.nodes.len();
        if mark.nodes >= n {
            return;
        }
        for i in mark.nodes..n {
            let id = ConstValueId::new(i as u32 + 1);
            let h = self.pools.hash_of(id);
            if let Ok(e) = self.table.find_entry(h, |&x| x == id) {
                e.remove();
            }
        }
        let p = &mut self.pools;
        p.nodes.truncate(mark.nodes);
        p.words.truncate(mark.words);
        p.paths.truncate(mark.paths);
        p.aggs.truncate(mark.aggs);
        p.bytes.truncate(mark.bytes);
        p.relocs.truncate(mark.relocs);
        p.padding.truncate(mark.padding);
        p.unions.truncate(mark.unions);
        // The sentinel's hash slot is written when the next aggregate is
        // appended after it.
        if let Some(last) = p.aggs.last_mut() {
            last.hash = 0;
        }
    }

    /// Interns a scalar.
    ///
    /// # Errors
    /// [`ConstError::Malformed`] if `s` breaks the contract of its variant
    /// (float bits wider than the format, a function pointer with a
    /// non-zero offset, a [`PtrBase::Const`] id not in this store);
    /// [`ConstError::Capacity`] on id or pool exhaustion.
    pub fn push_scalar(&mut self, s: Scalar<'_>) -> Result<ConstValueId, ConstError> {
        self.pools.check_scalar(&s)?;
        let h = hash_scalar(&s);
        if let Some(&id) = self.table.find(h, |&id| self.pools.scalar_eq(id, &s)) {
            return Ok(id);
        }
        let id = self.pools.append_scalar(&s)?;
        let pools = &self.pools;
        self.table.insert_unique(h, id, |&id| pools.hash_of(id));
        Ok(id)
    }

    /// Interns an aggregate image (see [`ByteImage`] for the canonical form
    /// it must be in).
    ///
    /// # Errors
    /// [`ConstError::Malformed`] if the image is not canonical (unsorted or
    /// overlapping tables, non-zero bytes under a relocation or padding, a
    /// relocation to a value that is not pointer-like);
    /// [`ConstError::Capacity`] on id or pool exhaustion.
    pub fn push_aggregate(&mut self, img: ByteImage<'_>) -> Result<ConstValueId, ConstError> {
        self.pools.check_image(&img)?;
        let h = hash_image(&img);
        if let Some(&id) = self.table.find(h, |&id| self.pools.image_eq(id, &img)) {
            return Ok(id);
        }
        let id = self.pools.append_image(&img, h)?;
        let pools = &self.pools;
        self.table.insert_unique(h, id, |&id| pools.hash_of(id));
        Ok(id)
    }

    /// Interns a value of either shape.
    ///
    /// # Errors
    /// As [`ConstStore::push_scalar`] / [`ConstStore::push_aggregate`].
    pub fn push(&mut self, v: ConstValue<'_>) -> Result<ConstValueId, ConstError> {
        match v {
            ConstValue::Scalar(s) => self.push_scalar(s),
            ConstValue::Aggregate(a) => self.push_aggregate(a),
        }
    }

    /// The id of `v` if it is already interned (no insertion; a malformed
    /// value is never found).
    pub fn lookup(&self, v: &ConstValue<'_>) -> Option<ConstValueId> {
        match v {
            ConstValue::Scalar(s) => {
                self.pools.check_scalar(s).ok()?;
                self.table.find(hash_scalar(s), |&id| self.pools.scalar_eq(id, s)).copied()
            }
            ConstValue::Aggregate(a) => {
                self.pools.check_image(a).ok()?;
                self.table.find(hash_image(a), |&id| self.pools.image_eq(id, a)).copied()
            }
        }
    }

    /// The template-argument key of `v`. A reflection's typedef alignment
    /// is carried by its value but does not participate in entity identity.
    /// Aggregate images keep their layout and canonicalize such relocations.
    ///
    /// # Errors
    /// The constant store cannot intern the normalized value.
    pub fn reflection_arg_key(&mut self, v: ConstValueId) -> Result<ConstValueId, ConstError> {
        let n = self.node(v);
        if n.kind() == kind::REFL && n.b != 0 {
            return self.push_scalar(Scalar::Reflection {
                ty: n.ty,
                id: ReflectionId::new(n.a),
                alignment: 0,
            });
        }
        if n.kind() != kind::AGG {
            return Ok(v);
        }
        let Some(img) = self.aggregate(v) else { return Ok(v) };
        if !img.relocs.iter().any(|r| {
            let n = self.node(r.value);
            n.kind() == kind::REFL && n.b != 0
        }) {
            return Ok(v);
        }

        let (ty, bytes, mut relocs, padding, unions) = (
            img.ty,
            img.bytes.to_vec(),
            img.relocs.to_vec(),
            img.padding.to_vec(),
            img.unions.to_vec(),
        );
        for r in &mut relocs {
            r.value = self.reflection_arg_key(r.value)?;
        }
        self.push_aggregate(ByteImage {
            ty,
            bytes: &bytes,
            relocs: &relocs,
            padding: &padding,
            unions: &unions,
        })
    }

    fn node(&self, id: ConstValueId) -> Node {
        self.pools.node(id)
    }

    /// The value.
    ///
    /// # Panics
    /// If `id` is not from this store.
    pub fn get(&self, id: ConstValueId) -> ConstValue<'_> {
        self.pools.get(id)
    }

    /// The value's type.
    pub fn ty(&self, id: ConstValueId) -> QualType {
        self.node(id).ty
    }

    /// The value's kind.
    pub fn kind(&self, id: ConstValueId) -> ValueKind {
        match self.node(id).kind() {
            kind::INT => ValueKind::Int,
            kind::BOOL => ValueKind::Bool,
            kind::FLOAT => ValueKind::Float,
            kind::NULL => ValueKind::Null,
            kind::PTR => ValueKind::Pointer,
            kind::MEMPTR => ValueKind::MemberPtr,
            kind::REFL => ValueKind::Reflection,
            _ => ValueKind::Aggregate,
        }
    }

    /// The value if it is a scalar.
    pub fn scalar(&self, id: ConstValueId) -> Option<Scalar<'_>> {
        match self.get(id) {
            ConstValue::Scalar(s) => Some(s),
            ConstValue::Aggregate(_) => None,
        }
    }

    /// The image if the value is an aggregate.
    pub fn aggregate(&self, id: ConstValueId) -> Option<ByteImage<'_>> {
        match self.get(id) {
            ConstValue::Aggregate(a) => Some(a),
            ConstValue::Scalar(_) => None,
        }
    }

    /// The aggregate's object bytes (empty for a scalar).
    pub fn bytes(&self, id: ConstValueId) -> &[u8] {
        self.aggregate(id).map_or(&[], |a| a.bytes)
    }

    /// The aggregate's relocations (empty for a scalar).
    pub fn relocs(&self, id: ConstValueId) -> &[Reloc] {
        self.aggregate(id).map_or(&[], |a| a.relocs)
    }

    /// The aggregate's padding ranges (empty for a scalar).
    pub fn padding(&self, id: ConstValueId) -> &[ByteRange] {
        self.aggregate(id).map_or(&[], |a| a.padding)
    }

    /// The aggregate's active union members (empty for a scalar).
    pub fn unions(&self, id: ConstValueId) -> &[UnionMember] {
        self.aggregate(id).map_or(&[], |a| a.unions)
    }

    /// The aggregate's shadow summary: its bytes as maximal runs of
    /// [`ShadowKind::Value`] and [`ShadowKind::Padding`], with each
    /// relocation as its own [`ShadowKind::Pointer`] run, in order and
    /// covering the image exactly. Empty for a scalar.
    pub fn shadow(&self, id: ConstValueId) -> Shadow<'_> {
        let img = self.aggregate(id);
        Shadow {
            pools: &self.pools,
            len: img.map_or(0, |a| a.bytes.len() as u64),
            relocs: img.map_or(&[], |a| a.relocs),
            padding: img.map_or(&[], |a| a.padding),
            pos: 0,
        }
    }

    /// The number of image bytes a value occupies as a relocation inside an
    /// aggregate, or `None` if it is not pointer-like: a pointer, null
    /// pointer, null data-member pointer or data-member pointer is one
    /// pointer; a member-function pointer (null or not) is two (Itanium); a
    /// reflection is 8 bytes (spec/reflection.md §2.1).
    pub fn reloc_width(&self, id: ConstValueId) -> Option<u32> {
        self.pools.reloc_width(id)
    }
}

impl Pools {
    fn node(&self, id: ConstValueId) -> Node {
        self.nodes[id.index() as usize - 1]
    }

    /// The members of raw union path `i` (empty for 0 or an unknown id).
    fn upath(&self, i: u32) -> &[DeclId] {
        let Some(r) = (i as usize).checked_sub(1).and_then(|i| self.upaths.get(i)) else {
            return &[];
        };
        self.paths.get(r.start as usize..(r.start + r.len) as usize).unwrap_or(&[])
    }

    fn contains(&self, id: ConstValueId) -> bool {
        id.index() as usize <= self.nodes.len()
    }

    fn reloc_width(&self, id: ConstValueId) -> Option<u32> {
        if !self.contains(id) {
            return None;
        }
        let p = u32::from(self.pointer_bytes);
        let n = self.node(id);
        match n.kind() {
            kind::NULL if n.extra() == NullKind::MemberFunction as u32 => Some(2 * p),
            kind::MEMPTR if n.flags() & F_FUNCTION != 0 => Some(2 * p),
            // A label address difference is as wide as its integer
            // (`PtrBase::LabelDiff`'s code is 8 + log2 of its size).
            kind::PTR if (8..=11).contains(&(n.extra() & X_CODE)) => {
                Some(1 << ((n.extra() & X_CODE) - 8))
            }
            kind::PTR | kind::NULL | kind::MEMPTR => Some(p),
            kind::REFL => Some(8),
            _ => None,
        }
    }

    fn get(&self, id: ConstValueId) -> ConstValue<'_> {
        let n = self.node(id);
        let ty = n.ty;
        let s = match n.kind() {
            kind::INT => {
                let width = n.extra();
                let bits = if width <= 64 {
                    IntBits::from_u128(width, u128::from(n.a) | (u128::from(n.b) << 32))
                } else {
                    let start = n.a as usize;
                    let words = &self.words[start..start + IntBits::words_for(width)];
                    IntBits::from_words(width, words)
                        .expect("ConstStore: stored int not normalized")
                };
                Scalar::Int { ty, signed: n.flags() & F_SIGNED != 0, bits }
            }
            kind::BOOL => Scalar::Bool { ty, value: n.a != 0 },
            kind::FLOAT => {
                let kind = FloatKind::from_u8(n.extra() as u8).expect("ConstStore: float kind");
                let bits = if kind.bits() <= 64 {
                    u128::from(n.a) | (u128::from(n.b) << 32)
                } else {
                    let w = &self.words[n.a as usize..n.a as usize + 2];
                    u128::from(w[0]) | (u128::from(w[1]) << 64)
                };
                Scalar::Float { ty, kind, bits }
            }
            kind::NULL => Scalar::Null {
                ty,
                kind: match n.extra() {
                    0 => NullKind::Pointer,
                    1 => NullKind::MemberData,
                    _ => NullKind::MemberFunction,
                },
            },
            kind::PTR => {
                let (f, w) = (n.flags(), n.b as usize);
                let code = n.extra() & X_CODE;
                let aux = usize::from(f & F_AUX != 0);
                let desig = usize::from(f & F_DESIG != 0);
                let (base, offset) = if f & F_AUX != 0 {
                    let aux = self.words[w + 1] as u32;
                    (PtrBase::from_parts_aux(code, n.a, aux), self.words[w])
                } else if f & (F_WIDE | F_DESIG) != 0 {
                    (PtrBase::from_parts(code, n.a), self.words[w])
                } else {
                    (PtrBase::from_parts(code, n.a), u64::from(n.b))
                };
                let designated = if f & F_DESIG != 0 {
                    QualType::from_raw(self.words[w + 1 + aux] as u32)
                } else {
                    None
                };
                let unions = if n.extra() & X_UPATH != 0 {
                    UnionPath(self.words[w + 1 + aux + desig] as u32)
                } else {
                    UnionPath::NONE
                };
                let base = base.expect("ConstStore: pointer base");
                Scalar::Pointer { ty, base, offset, designated, past: f & F_PAST != 0, unions }
            }
            kind::MEMPTR => {
                let start = n.b as usize;
                Scalar::MemberPtr {
                    ty,
                    member: DeclId::new(n.a),
                    kind: if n.flags() & F_FUNCTION != 0 {
                        MemberKind::Function
                    } else {
                        MemberKind::Data
                    },
                    derived: n.flags() & F_DERIVED != 0,
                    path: &self.paths[start..start + n.extra() as usize],
                }
            }
            kind::REFL => Scalar::Reflection { ty, id: ReflectionId::new(n.a), alignment: n.b },
            _ => {
                let (r, e) = (self.aggs[n.a as usize], self.aggs[n.a as usize + 1]);
                return ConstValue::Aggregate(ByteImage {
                    ty,
                    bytes: &self.bytes[r.bytes as usize..e.bytes as usize],
                    relocs: &self.relocs[r.relocs as usize..e.relocs as usize],
                    padding: &self.padding[r.padding as usize..e.padding as usize],
                    unions: &self.unions[r.unions as usize..e.unions as usize],
                });
            }
        };
        ConstValue::Scalar(s)
    }

    fn hash_of(&self, id: ConstValueId) -> u64 {
        let n = self.node(id);
        if n.kind() == kind::AGG {
            return self.aggs[n.a as usize].hash;
        }
        match self.get(id) {
            ConstValue::Scalar(s) => hash_scalar(&s),
            ConstValue::Aggregate(_) => unreachable!("ConstStore: aggregate node without AGG kind"),
        }
    }

    fn scalar_eq(&self, id: ConstValueId, s: &Scalar<'_>) -> bool {
        matches!(self.get(id), ConstValue::Scalar(t) if t == *s)
    }

    fn image_eq(&self, id: ConstValueId, img: &ByteImage<'_>) -> bool {
        matches!(self.get(id), ConstValue::Aggregate(a) if a == *img)
    }

    fn check_scalar(&self, s: &Scalar<'_>) -> Result<(), ConstError> {
        match *s {
            Scalar::Float { kind, bits, .. } => {
                if kind.bits() < 128 && bits >> kind.bits() != 0 {
                    return Err(ConstError::Malformed("float bits wider than the format"));
                }
            }
            // A `Function` base may carry an offset: a C address constant
            // `(char *)f + 1` (C23 6.6p9, WP-1304).
            Scalar::Pointer { base, unions, .. } => {
                if unions.0 as usize > self.upaths.len() {
                    return Err(ConstError::Malformed("union path id not in this store"));
                }
                match base {
                    PtrBase::Const(c) if !self.contains(c) => {
                        return Err(ConstError::Malformed("PtrBase::Const id not in this store"));
                    }
                    _ => {}
                }
            }
            Scalar::MemberPtr { path, .. } => {
                if path.len() >= 1 << 24 {
                    return Err(ConstError::Capacity("member pointer path longer than 2^24"));
                }
            }
            Scalar::Int { .. } | Scalar::Bool { .. } | Scalar::Null { .. } => {}
            Scalar::Reflection { id, alignment, .. } => {
                if alignment != 0
                    && (id == ReflectionId::NULL
                        || !crate::reflect::ReflAlign::is_valid_nonzero(alignment))
                {
                    return Err(ConstError::Malformed("invalid reflection alignment"));
                }
            }
        }
        Ok(())
    }

    fn new_id(&self) -> Result<ConstValueId, ConstError> {
        let next = to_u32(self.nodes.len() + 1, "ConstValueId")?;
        ConstValueId::try_new(next).ok_or(ConstError::Capacity("ConstValueId"))
    }

    fn push_words(&mut self, w: &[u64]) -> Result<u32, ConstError> {
        let start = to_u32(self.words.len(), "constant word pool")?;
        to_u32(self.words.len() + w.len(), "constant word pool")?;
        self.words.extend_from_slice(w);
        Ok(start)
    }

    fn append_scalar(&mut self, s: &Scalar<'_>) -> Result<ConstValueId, ConstError> {
        let id = self.new_id()?;
        let lo_hi = |v: u64| (v as u32, (v >> 32) as u32);
        let node = match *s {
            Scalar::Int { ty, signed, bits } => {
                let flags = if signed { F_SIGNED } else { 0 };
                let (a, b) = if bits.width() <= 64 {
                    lo_hi(bits.words()[0])
                } else {
                    (self.push_words(bits.words())?, 0)
                };
                Node { ty, tag: tag(kind::INT, flags, bits.width()), a, b }
            }
            Scalar::Bool { ty, value } => {
                Node { ty, tag: tag(kind::BOOL, 0, 0), a: u32::from(value), b: 0 }
            }
            Scalar::Float { ty, kind: k, bits } => {
                let (a, b) = if k.bits() <= 64 {
                    lo_hi(bits as u64)
                } else {
                    (self.push_words(&[bits as u64, (bits >> 64) as u64])?, 0)
                };
                Node { ty, tag: tag(kind::FLOAT, 0, k as u32), a, b }
            }
            Scalar::Null { ty, kind: k } => {
                Node { ty, tag: tag(kind::NULL, 0, k as u32), a: 0, b: 0 }
            }
            Scalar::Pointer { ty, base, offset, designated, past, unions } => {
                let d = designated.map(|q| u64::from(q.to_raw()));
                let up = !unions.is_none();
                let (flags, b) = if !up && base.aux().is_none() && d.is_none() {
                    match u32::try_from(offset) {
                        Ok(b) => (0, b),
                        Err(_) => (F_WIDE, self.push_words(&[offset])?),
                    }
                } else {
                    // The offset, then each of the base's second id, the
                    // designated type and the union path that is present.
                    let mut w = [offset, 0, 0, 0];
                    let mut n = 1;
                    let mut flags = 0;
                    if let Some(aux) = base.aux() {
                        (w[n], n, flags) = (u64::from(aux), n + 1, flags | F_AUX);
                    }
                    if let Some(d) = d {
                        (w[n], n, flags) = (d, n + 1, flags | F_DESIG);
                    }
                    if up {
                        (w[n], n) = (u64::from(unions.0), n + 1);
                    }
                    if flags & (F_AUX | F_DESIG) == 0 {
                        flags |= F_WIDE;
                    }
                    (flags, self.push_words(&w[..n])?)
                };
                let flags = flags | if past { F_PAST } else { 0 };
                let extra = base.code() | if up { X_UPATH } else { 0 };
                Node { ty, tag: tag(kind::PTR, flags, extra), a: base.raw(), b }
            }
            Scalar::MemberPtr { ty, member, kind: k, derived, path } => {
                let mut flags = if derived { F_DERIVED } else { 0 };
                if k == MemberKind::Function {
                    flags |= F_FUNCTION;
                }
                let b = to_u32(self.paths.len(), "member pointer path pool")?;
                to_u32(self.paths.len() + path.len(), "member pointer path pool")?;
                self.paths.extend_from_slice(path);
                Node { ty, tag: tag(kind::MEMPTR, flags, path.len() as u32), a: member.index(), b }
            }
            Scalar::Reflection { ty, id, alignment } => {
                Node { ty, tag: tag(kind::REFL, 0, 0), a: id.index(), b: alignment }
            }
        };
        self.nodes.push(node);
        Ok(id)
    }

    fn check_image(&self, img: &ByteImage<'_>) -> Result<(), ConstError> {
        use ConstError::Malformed;
        let len = img.bytes.len() as u64;
        if len > u64::from(u32::MAX) {
            return Err(ConstError::Capacity("aggregate image larger than 4 GiB"));
        }
        let zero =
            |start: u64, end: u64| img.bytes[start as usize..end as usize].iter().all(|&b| b == 0);
        let mut prev_end = 0u64;
        for (i, r) in img.relocs.iter().enumerate() {
            let w =
                self.reloc_width(r.value).ok_or(Malformed("relocation to a non-pointer value"))?;
            let (s, e) = (u64::from(r.at), u64::from(r.at) + u64::from(w));
            if i > 0 && s < prev_end {
                return Err(Malformed("relocations unsorted or overlapping"));
            }
            if e > len {
                return Err(Malformed("relocation outside the image"));
            }
            if !zero(s, e) {
                return Err(Malformed("non-zero bytes under a relocation"));
            }
            prev_end = e;
        }
        let mut relocs = img.relocs.iter().peekable();
        let mut prev: Option<ByteRange> = None;
        for p in img.padding {
            if p.len == 0 {
                return Err(Malformed("empty padding range"));
            }
            if prev.is_some_and(|q| u64::from(p.start) <= q.end()) {
                return Err(Malformed("padding ranges unsorted, overlapping or not coalesced"));
            }
            if p.end() > len {
                return Err(Malformed("padding outside the image"));
            }
            if !zero(u64::from(p.start), p.end()) {
                return Err(Malformed("non-zero padding byte"));
            }
            // Relocations ending at or before this range cannot overlap it
            // or any later one.
            while let Some(r) = relocs.peek() {
                let w = u64::from(self.reloc_width(r.value).unwrap_or(0));
                let (rs, re) = (u64::from(r.at), u64::from(r.at) + w);
                if re <= u64::from(p.start) {
                    relocs.next();
                } else if rs < p.end() {
                    return Err(Malformed("padding overlaps a relocation"));
                } else {
                    break;
                }
            }
            prev = Some(*p);
        }
        for w in img.unions.windows(2) {
            if (w[0].at, w[0].field) >= (w[1].at, w[1].field) {
                return Err(Malformed("union members unsorted or duplicated"));
            }
        }
        if img.unions.last().is_some_and(|u| u64::from(u.at) >= len) {
            return Err(Malformed("union member outside the image"));
        }
        Ok(())
    }

    fn append_image(&mut self, img: &ByteImage<'_>, hash: u64) -> Result<ConstValueId, ConstError> {
        let id = self.new_id()?;
        let agg = to_u32(self.aggs.len() - 1, "aggregate count")?;
        let end = AggRec {
            bytes: to_u32(self.bytes.len() + img.bytes.len(), "constant byte pool")?,
            relocs: to_u32(self.relocs.len() + img.relocs.len(), "relocation pool")?,
            padding: to_u32(self.padding.len() + img.padding.len(), "padding pool")?,
            unions: to_u32(self.unions.len() + img.unions.len(), "union pool")?,
            hash: 0,
        };
        self.aggs.last_mut().expect("ConstStore: aggregate sentinel").hash = hash;
        self.aggs.push(end);
        self.bytes.extend_from_slice(img.bytes);
        self.relocs.extend_from_slice(img.relocs);
        self.padding.extend_from_slice(img.padding);
        self.unions.extend_from_slice(img.unions);
        self.nodes.push(Node { ty: img.ty, tag: tag(kind::AGG, 0, 0), a: agg, b: 0 });
        Ok(id)
    }
}

fn hash_scalar(s: &Scalar<'_>) -> u64 {
    let mut h = FxHasher::default();
    h.write_u32(s.ty().to_raw());
    match *s {
        Scalar::Int { signed, bits, .. } => {
            h.write_u32(tag(kind::INT, u32::from(signed), bits.width()));
            for &w in bits.words() {
                h.write_u64(w);
            }
        }
        Scalar::Bool { value, .. } => h.write_u32(tag(kind::BOOL, 0, u32::from(value))),
        Scalar::Float { kind: k, bits, .. } => {
            h.write_u32(tag(kind::FLOAT, 0, k as u32));
            h.write_u64(bits as u64);
            h.write_u64((bits >> 64) as u64);
        }
        Scalar::Null { kind: k, .. } => h.write_u32(tag(kind::NULL, 0, k as u32)),
        Scalar::Pointer { base, offset, designated, past, unions, .. } => {
            h.write_u32(tag(kind::PTR, if past { F_PAST } else { 0 }, base.code()));
            h.write_u32(base.raw());
            if let Some(aux) = base.aux() {
                h.write_u32(aux);
            }
            h.write_u64(offset);
            if let Some(d) = designated {
                h.write_u32(d.to_raw());
            }
            if !unions.is_none() {
                h.write_u32(unions.0);
            }
        }
        Scalar::MemberPtr { member, kind: k, derived, path, .. } => {
            h.write_u32(tag(kind::MEMPTR, u32::from(derived), k as u32));
            h.write_u32(member.index());
            for d in path {
                h.write_u32(d.index());
            }
        }
        Scalar::Reflection { id, alignment, .. } => {
            h.write_u32(tag(kind::REFL, 0, 0));
            h.write_u32(id.index());
            h.write_u32(alignment);
        }
    }
    fx_finish(h)
}

/// The hash of a union path's members ([`ConstStore::push_union_path`]).
fn hash_path(path: &[DeclId]) -> u64 {
    let mut h = FxHasher::default();
    for d in path {
        h.write_u32(d.index());
    }
    fx_finish(h)
}

fn hash_image(img: &ByteImage<'_>) -> u64 {
    let mut h = FxHasher::default();
    h.write_u32(img.ty.to_raw());
    h.write_u32(tag(kind::AGG, 0, 0));
    h.write_usize(img.bytes.len());
    h.write(img.bytes);
    for r in img.relocs {
        h.write_u64(u64::from(r.at) | (u64::from(r.value.index()) << 32));
    }
    h.write_usize(img.padding.len());
    for p in img.padding {
        h.write_u64(u64::from(p.start) | (u64::from(p.len) << 32));
    }
    for u in img.unions {
        h.write_u64(u64::from(u.at) | (u64::from(u.field.index()) << 32));
    }
    fx_finish(h)
}

/// Iterator over an aggregate's shadow runs ([`ConstStore::shadow`]).
#[derive(Clone, Debug)]
pub struct Shadow<'a> {
    pools: &'a Pools,
    len: u64,
    relocs: &'a [Reloc],
    padding: &'a [ByteRange],
    pos: u64,
}

impl Iterator for Shadow<'_> {
    type Item = ShadowRun;

    fn next(&mut self) -> Option<ShadowRun> {
        if self.pos >= self.len {
            return None;
        }
        let run = |start: u64, end: u64, kind| ShadowRun {
            range: ByteRange { start: start as u32, len: (end - start) as u32 },
            kind,
        };
        let pos = self.pos;
        if let Some(r) = self.relocs.first().filter(|r| u64::from(r.at) == pos) {
            let w = u64::from(self.pools.reloc_width(r.value).unwrap_or(0));
            self.relocs = &self.relocs[1..];
            self.pos = pos + w;
            return Some(run(pos, pos + w, ShadowKind::Pointer(r.value)));
        }
        if let Some(p) = self.padding.first().filter(|p| u64::from(p.start) == pos) {
            self.padding = &self.padding[1..];
            self.pos = p.end();
            return Some(run(pos, p.end(), ShadowKind::Padding));
        }
        let next_reloc = self.relocs.first().map_or(self.len, |r| u64::from(r.at));
        let next_pad = self.padding.first().map_or(self.len, |p| u64::from(p.start));
        let end = next_reloc.min(next_pad);
        self.pos = end;
        Some(run(pos, end, ShadowKind::Value))
    }
}

impl HeapSize for ConstStore {
    fn heap_bytes(&self) -> MemReport {
        let p = &self.pools;
        let mut r = MemReport::new();
        r.push(MemRow::of_vec("nodes", &p.nodes));
        r.push(MemRow::of_vec("words", &p.words));
        r.push(MemRow::of_vec("paths", &p.paths));
        // `aggs` ends with a sentinel; count aggregates, account all bytes.
        let mut aggs = MemRow::of_vec("aggs", &p.aggs);
        aggs.count -= 1;
        r.push(aggs);
        r.push(MemRow::of_vec("bytes", &p.bytes));
        r.push(MemRow::of_vec("relocs", &p.relocs));
        r.push(MemRow::of_vec("padding", &p.padding));
        r.push(MemRow::of_vec("unions", &p.unions));
        r.push(MemRow::of_vec("upaths", &p.upaths));
        let slot = size_of::<ConstValueId>() as u64 + 1;
        r.push(MemRow::new(
            "intern",
            self.table.len() as u64,
            self.table.len() as u64 * slot,
            self.table.allocation_size() as u64,
        ));
        r.push(MemRow::new(
            "upath_ix",
            self.upath_ix.len() as u64,
            self.upath_ix.len() as u64 * 5,
            self.upath_ix.allocation_size() as u64,
        ));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_and_side_record_sizes() {
        assert_eq!(size_of::<Node>(), 16);
        assert_eq!(size_of::<AggRec>(), 24);
        assert_eq!(size_of::<Reloc>(), 8);
        assert_eq!(size_of::<ByteRange>(), 8);
        assert_eq!(size_of::<UnionMember>(), 8);
    }

    /// Union paths (WP-2200): interned once per distinct list, part of a
    /// pointer's identity, and kept by a snapshot with the index rebuilt.
    #[test]
    fn union_paths_intern_and_snapshot() {
        use crate::ids::TypeId;
        let mut st = ConstStore::default();
        let (a, b, c) = (DeclId::new(3), DeclId::new(4), DeclId::new(5));
        assert_eq!(st.push_union_path(&[]), Ok(UnionPath::NONE));
        assert!(st.union_path(UnionPath::NONE).is_empty());
        let ab = st.push_union_path(&[a, b]).unwrap();
        let ba = st.push_union_path(&[b, a]).unwrap();
        let c1 = st.push_union_path(&[c]).unwrap();
        assert_eq!(st.push_union_path(&[a, b]), Ok(ab));
        assert!(ab != ba && ab != c1 && !ab.is_none());
        assert_eq!(st.union_path(ab), &[a, b]);
        let ty = QualType::unqual(TypeId::new(40));
        let ptr = |offset, unions| Scalar::Pointer {
            ty,
            base: PtrBase::Decl(DeclId::new(1)),
            offset,
            designated: None,
            past: false,
            unions,
        };
        let mut ids = Vec::new();
        for off in [0, 12, 1 << 40] {
            for u in [UnionPath::NONE, ab, c1] {
                let id = st.push_scalar(ptr(off, u)).unwrap();
                assert_eq!(st.scalar(id), Some(ptr(off, u)));
                assert_eq!(st.push_scalar(ptr(off, u)), Ok(id));
                assert!(!ids.contains(&id));
                ids.push(id);
            }
        }
        assert!(st.push_scalar(ptr(0, UnionPath(99))).is_err());
        let bytes = kiln_snap::to_bytes(&st);
        let back: ConstStore = kiln_snap::from_bytes(&bytes).unwrap();
        assert_eq!(back.union_path(ab), &[a, b]);
        let mut back = back;
        assert_eq!(back.push_union_path(&[b, a]), Ok(ba));
        for (i, off) in [0, 12, 1 << 40].into_iter().enumerate() {
            for (j, u) in [UnionPath::NONE, ab, c1].into_iter().enumerate() {
                assert_eq!(back.push_scalar(ptr(off, u)), Ok(ids[i * 3 + j]));
            }
        }
    }
}
