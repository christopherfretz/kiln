//! The keys of entities and types under the name map: the only place that
//! calls the identity encoder. A key is the 128-bit hash of the encoder's
//! bytes, kept per first declaration and per canonical type for one run.

use kiln_ast::types::TypeView;
use kiln_ast::{Ast, DeclId, QualType, TypeId};
use kiln_source::fx::FxHashMap;

use super::stream::digest;
use super::written::WrittenTypes;
use super::{OutcomeMap, UnknownReason};
use crate::UnkeyableReason;
use crate::bmi_ast::{encode_decl_mapped, encode_type_mapped};
use crate::target::Target;

type Key = Result<u128, UnkeyableReason>;

/// The key tables of one run.
#[derive(Debug)]
pub(super) struct Names<'a> {
    ast: &'a Ast,
    map: OutcomeMap<'a>,
    decls: FxHashMap<DeclId, Key>,
    types: FxHashMap<QualType, Key>,
    written: WrittenTypes<'a>,
    /// The answers of [`Self::named_tag`], by canonical type.
    tags: FxHashMap<TypeId, Option<DeclId>>,
    /// The types that [`Self::named_tag`] visited.
    tag_steps: u64,
    /// The encoder refused the map itself.
    pub(super) rejected: Option<UnkeyableReason>,
}

impl<'a> Names<'a> {
    pub(super) fn new(ast: &'a Ast, target: &'a Target, map: OutcomeMap<'a>) -> Self {
        Self {
            ast,
            map,
            decls: FxHashMap::default(),
            types: FxHashMap::default(),
            written: WrittenTypes::new(ast, target),
            tags: FxHashMap::default(),
            tag_steps: 0,
            rejected: None,
        }
    }

    /// What `q` says as written and its canonical type does not.
    pub(super) fn written_facts(&mut self, q: QualType) -> Result<Option<u128>, UnknownReason> {
        self.written.facts(q)
    }

    /// How many types the walks of this table have visited. The key encoder
    /// is not counted: it has a budget of its own for each key.
    pub(super) const fn type_steps(&self) -> u64 {
        self.tag_steps + self.written.steps
    }

    /// The key of `d`'s entity.
    pub(super) fn decl_key(&mut self, d: DeclId) -> Key {
        let first = self.ast.first(d);
        if let Some(&k) = self.decls.get(&first) {
            return k;
        }
        let k = match self.map {
            OutcomeMap::Identity => encode_decl_mapped(self.ast, first, None, None),
            OutcomeMap::Namespace(r) => encode_decl_mapped(self.ast, first, Some(r), None),
            OutcomeMap::Move(m) => encode_decl_mapped(self.ast, first, None, Some(m)),
        };
        let k = self.note(k);
        self.decls.insert(first, k);
        k
    }

    /// The key of the canonical type of `q`.
    pub(super) fn type_key(&mut self, q: QualType) -> Key {
        let canonical = self.ast.types.canonical(q);
        if let Some(&k) = self.types.get(&canonical) {
            return k;
        }
        let k = match self.map {
            OutcomeMap::Identity => encode_type_mapped(self.ast, canonical, None, None),
            OutcomeMap::Namespace(r) => encode_type_mapped(self.ast, canonical, Some(r), None),
            OutcomeMap::Move(m) => encode_type_mapped(self.ast, canonical, None, Some(m)),
        };
        let k = self.note(k);
        self.types.insert(canonical, k);
        k
    }

    fn note(&mut self, k: Result<Box<[u8]>, UnkeyableReason>) -> Key {
        match k {
            Ok(bytes) => Ok(digest(&bytes)),
            Err(r) => {
                match r {
                    UnkeyableReason::InvalidRename | UnkeyableReason::RenameCollision => {
                        self.rejected.get_or_insert(r);
                    }
                    UnkeyableReason::Local
                    | UnkeyableReason::InternalLinkage
                    | UnkeyableReason::UnnamedNamespace
                    | UnkeyableReason::UnnumberedLambda
                    | UnkeyableReason::UnnamedClass
                    | UnkeyableReason::TemplateParameter
                    | UnkeyableReason::Splice
                    | UnkeyableReason::OverBudget
                    | UnkeyableReason::Unsupported => {}
                }
                Err(r)
            }
        }
    }

    /// The first class or enumeration `q` names through pointers,
    /// references, arrays and function types, for a report. The answer for
    /// each type is kept: this is asked of types whose key is over the
    /// encoder's budget, which can have any number of paths, and by every
    /// row that names one.
    pub(super) fn named_tag(&mut self, q: QualType) -> Option<DeclId> {
        let root = self.ast.types.canonical(q).ty();
        // A type with its parts, and how many of them have no answer.
        let mut stack = vec![(root, self.tag_parts(q), 0)];
        while let Some((t, parts, next)) = stack.last_mut() {
            let mut found = None;
            if !self.tags.contains_key(t) {
                match parts {
                    TagParts::Tag(d) => found = Some(*d),
                    TagParts::Types(parts) => {
                        if let Some(&part) = parts.get(*next) {
                            match self.tags.get(&part.ty()) {
                                Some(None) => {
                                    *next += 1;
                                    continue;
                                }
                                Some(&Some(d)) => found = Some(d),
                                None => {
                                    let of = self.tag_parts(part);
                                    stack.push((part.ty(), of, 0));
                                    continue;
                                }
                            }
                        }
                    }
                }
                self.tag_steps += 1;
                self.tags.insert(*t, found);
            }
            stack.pop();
        }
        self.tags.get(&root).copied().flatten()
    }

    /// The canonical types that [`Self::named_tag`] asks after `q`, in order.
    fn tag_parts(&self, q: QualType) -> TagParts {
        let types = &self.ast.types;
        let q = types.canonical(q);
        let view = types.canonical_view(q);
        let parts: Vec<QualType> = if let TypeView::Record(d) | TypeView::Enum(d) = view {
            return TagParts::Tag(self.ast.first(d));
        } else if let Some(p) = types.proto(q) {
            [p.ret()].into_iter().chain(types.params(p).iter().copied()).collect()
        } else if let TypeView::MemberPointer { pointee, class } = view {
            vec![QualType::unqual(class), pointee]
        } else {
            types.pointee(q).or_else(|| types.element(q)).into_iter().collect()
        };
        TagParts::Types(parts.into_iter().map(|p| types.canonical(p)).collect())
    }
}

/// What [`Names::tag_parts`] says of a type.
enum TagParts {
    /// It is a class or enumeration, with this first declaration.
    Tag(DeclId),
    /// It is made of these types.
    Types(Vec<QualType>),
}
