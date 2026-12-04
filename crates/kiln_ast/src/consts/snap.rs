//! The snapshot encoding of the [`ConstStore`] (spec/ast.md "Snapshots",
//! spec/snap.md "Hand-written roots").
//!
//! | field | class | how |
//! |---|---|---|
//! | `pools` | state | as data (value headers, words, paths, aggregate records with their stored hashes, image bytes, relocations, padding, union tables) |
//! | `table` | rebuilt | every value is interned: re-inserted in id order with the hash [`Pools::hash_of`] gives (an aggregate's stored hash, a scalar's recomputed one), so a later intern of an existing value returns the old id |
//! | `upath_ix` | rebuilt | every union path re-inserted in id order, so a later intern of an existing path returns the old id |
//!
//! Validation on read: every value decodes without a panic (its kind
//! known, its pool indices and aggregate ranges in range, its integer
//! normalized, its float kind, pointer base, member and reflection ids
//! valid) and passes the checks interning applies
//! ([`Pools::check_scalar`], [`Pools::check_image`]).

use hashbrown::HashTable;
use kiln_snap::{Desc, Reader, Schema, SchemaHash, Snap, SnapError, Writer};

use super::{
    ConstStore, ConstValue, F_AUX, F_DESIG, F_WIDE, FloatKind, IntBits, Pools, PtrBase, X_CODE,
    X_UPATH, hash_path, kind,
};
use crate::ids::{ConstValueId, DeclId, QualType, ReflectionId};
use crate::reflect::{Reflectee, ReflectionTable};

impl ConstStore {
    /// Check cross-arena references stored as raw words in reflection scalars.
    pub(crate) fn check_reflections(
        &self,
        reflections: &ReflectionTable,
        type_count: usize,
    ) -> Result<(), &'static str> {
        for n in self.pools.nodes.iter().filter(|n| n.kind() == kind::REFL) {
            if n.a as usize > reflections.len() {
                return Err("constant reflection id out of range");
            }
            if n.b != 0 {
                if QualType::from_raw(n.b).is_none_or(|q| q.ty().index() as usize > type_count) {
                    return Err("constant reflection type spelling out of range");
                }
                let id = ReflectionId::new(n.a);
                match reflections.get(id) {
                    Reflectee::Type(_) => {}
                    Reflectee::Value(c)
                        if c.index() as usize <= self.len()
                            && self.node(c).kind() == kind::REFL => {}
                    _ => return Err("invalid type spelling on constant reflection"),
                }
            }
        }
        Ok(())
    }
}

impl Pools {
    /// Whether value `id` (in range) decodes without a panic.
    fn decodable(&self, id: ConstValueId) -> bool {
        let n = self.node(id);
        let words = |start: u32, len: usize| {
            (start as usize).checked_add(len).is_some_and(|e| e <= self.words.len())
        };
        match n.kind() {
            kind::INT => {
                let width = n.extra();
                if (1..=64).contains(&width) {
                    true
                } else {
                    let len = IntBits::words_for(width);
                    words(n.a, len)
                        && IntBits::from_words(width, &self.words[n.a as usize..n.a as usize + len])
                            .is_some()
                }
            }
            kind::BOOL | kind::NULL => true,
            kind::FLOAT => match u8::try_from(n.extra()).ok().and_then(FloatKind::from_u8) {
                Some(k) => k.bits() <= 64 || words(n.a, 2),
                None => false,
            },
            kind::PTR => {
                let f = n.flags();
                let up = n.extra() & X_UPATH != 0;
                if n.extra() & !(X_CODE | X_UPATH) != 0 {
                    return false;
                }
                let wide = f & (F_AUX | F_WIDE | F_DESIG) != 0;
                if up && !wide {
                    return false;
                }
                let need = 1
                    + usize::from(f & F_AUX != 0)
                    + usize::from(f & F_DESIG != 0)
                    + usize::from(up);
                if wide && !words(n.b, need) {
                    return false;
                }
                if up && self.words[n.b as usize + need - 1] > u64::from(u32::MAX) {
                    return false;
                }
                let code = n.extra() & X_CODE;
                if f & F_AUX != 0 {
                    let aux = self.words[n.b as usize + 1] as u32;
                    PtrBase::from_parts_aux(code, n.a, aux).is_some()
                } else {
                    PtrBase::from_parts(code, n.a).is_some()
                }
            }
            kind::MEMPTR => {
                DeclId::try_new(n.a).is_some()
                    && (n.b as usize)
                        .checked_add(n.extra() as usize)
                        .is_some_and(|e| e <= self.paths.len())
            }
            kind::REFL => ReflectionId::try_new(n.a).is_some_and(|id| {
                n.b == 0 || (id != ReflectionId::NULL && QualType::from_raw(n.b).is_some())
            }),
            kind::AGG => (n.a as usize) + 1 < self.aggs.len(),
            _ => false,
        }
    }

    /// The checks of decoded pools (see the module docs).
    fn check_restored(&self) -> Result<(), &'static str> {
        if self.nodes.len() > ConstValueId::MAX_INDEX as usize {
            return Err("too many constant values");
        }
        let Some(last) = self.aggs.last() else {
            return Err("aggregate table without its sentinel");
        };
        let ordered = self.aggs.windows(2).all(|p| {
            p[0].bytes <= p[1].bytes
                && p[0].relocs <= p[1].relocs
                && p[0].padding <= p[1].padding
                && p[0].unions <= p[1].unions
        });
        if !ordered
            || last.bytes as usize > self.bytes.len()
            || last.relocs as usize > self.relocs.len()
            || last.padding as usize > self.padding.len()
            || last.unions as usize > self.unions.len()
        {
            return Err("aggregate ranges out of order or range");
        }
        if self.upaths.iter().any(|r| {
            r.len == 0
                || (r.start as usize)
                    .checked_add(r.len as usize)
                    .is_none_or(|e| e > self.paths.len())
        }) || self.upaths.len() >= u32::MAX as usize
        {
            return Err("union path out of range");
        }
        for i in 1..=self.nodes.len() as u32 {
            let id = ConstValueId::new(i);
            if !self.decodable(id) {
                return Err("constant value out of range");
            }
            let ok = match self.get(id) {
                ConstValue::Scalar(s) => self.check_scalar(&s).is_ok(),
                ConstValue::Aggregate(a) => self.check_image(&a).is_ok(),
            };
            if !ok {
                return Err("malformed constant value");
            }
        }
        Ok(())
    }
}

/// The constant store as a snapshot root; see the module docs.
impl Snap for ConstStore {
    fn put(&self, w: &mut Writer) {
        let ConstStore { pools, table: _, upath_ix: _ } = self;
        pools.put(w);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self, SnapError> {
        let pools: Pools = r.get().map_err(|e| e.within("ConstStore.pools"))?;
        if let Err(why) = pools.check_restored() {
            return Err(r.invalid::<Self>(why));
        }
        let table = crate::types::intern::timed_rebuild(|| {
            let mut table = HashTable::with_capacity(pools.nodes.len());
            for i in 1..=pools.nodes.len() as u32 {
                let id = ConstValueId::new(i);
                table.insert_unique(pools.hash_of(id), id, |&id| pools.hash_of(id));
            }
            table
        });
        let mut upath_ix = HashTable::with_capacity(pools.upaths.len());
        for i in 1..=pools.upaths.len() as u32 {
            upath_ix.insert_unique(hash_path(pools.upath(i)), i, |&i| hash_path(pools.upath(i)));
        }
        Ok(ConstStore { pools, table, upath_ix })
    }

    const SCHEMA_HASH: u64 = SchemaHash::new("root", "ConstStore")
        .field::<Pools>("pools")
        // The tagged reflection node's second payload is a type ID.
        .skip("reflection_payload_b", "Option<QualType>")
        .skip("table", "HashTable<ConstValueId>")
        .skip("upath_ix", "HashTable<u32>")
        .finish();
    fn schema(s: &mut Schema) {
        let d = Desc::new("root")
            .hash(Self::SCHEMA_HASH)
            .field::<Pools>("pools")
            .skip::<Option<QualType>>("reflection_payload_b")
            .skip::<HashTable<ConstValueId>>("table")
            .skip::<HashTable<u32>>("upath_ix");
        if s.register::<Self>(d) {
            Pools::schema(s);
        }
    }
}
