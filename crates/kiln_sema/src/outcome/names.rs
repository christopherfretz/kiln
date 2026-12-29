//! The keys of entities and types under the name map: the only place that
//! calls the identity encoder. A key is the 128-bit hash of the encoder's
//! bytes, kept per first declaration and per canonical type for one run.

use kiln_ast::types::TypeView;
use kiln_ast::{Ast, DeclId, QualType};
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::expr::Defaults;
use super::masks::Sites;
use super::stream::digest;
use super::written::WrittenTypes;
use super::{Ordinals, OutcomeMap, UnknownReason};
use crate::UnkeyableReason;
use crate::bmi_ast::{encode_args_mapped, encode_decl_mapped, encode_type_mapped};
use crate::target::Target;

type Key = Result<u128, UnkeyableReason>;

/// A cache hit must report the same parameter-owned types as encoding
/// the key again. The list is empty for ordinary keys.
#[derive(Debug)]
struct Cached {
    key: Key,
    defaults: Box<[DeclId]>,
}

/// The key tables of one run.
#[derive(Debug)]
pub(super) struct Names<'a> {
    ast: &'a Ast,
    map: OutcomeMap<'a>,
    pub(super) ordinals: Ordinals,
    decls: FxHashMap<DeclId, Cached>,
    types: FxHashMap<QualType, Cached>,
    pub(super) named_defaults: FxHashSet<DeclId>,
    pub(super) unheld: FxHashSet<DeclId>,
    written: WrittenTypes<'a>,
    /// The records of the masked sites, and the unit's symbols.
    pub(super) sites: Sites<'a>,
    /// The default arguments and default member initializers written.
    pub(super) defaults: Defaults,
    /// The encoder refused the map itself.
    pub(super) rejected: Option<UnkeyableReason>,
}

impl<'a> Names<'a> {
    pub(super) fn new(
        ast: &'a Ast,
        target: &'a Target,
        map: OutcomeMap<'a>,
        sites: Sites<'a>,
    ) -> Self {
        Self {
            ast,
            map,
            ordinals: Ordinals::default(),
            decls: FxHashMap::default(),
            types: FxHashMap::default(),
            named_defaults: FxHashSet::default(),
            unheld: FxHashSet::default(),
            written: WrittenTypes::new(ast, target),
            sites,
            defaults: Defaults::default(),
            rejected: None,
        }
    }

    /// What `q` says as written and its canonical type does not.
    pub(super) fn written_facts(&mut self, q: QualType) -> Result<Option<u128>, UnknownReason> {
        self.written.facts(q)
    }

    /// Count the row's own key as well as the keys written in its stream.
    pub(super) fn begin_row(&mut self, d: DeclId) {
        self.named_defaults.clear();
        let _ = self.decl_key(d);
    }

    /// The key of `d`'s entity.
    pub(super) fn decl_key(&mut self, d: DeclId) -> Key {
        let first = self.ast.first(d);
        if let Some(hit) = self.decls.get(&first) {
            self.named_defaults.extend(hit.defaults.iter().copied());
            return hit.key;
        }
        let k = encode_decl_mapped(self.ast, first, self.map, &self.ordinals);
        let entry = self.note(k);
        let key = entry.key;
        self.decls.insert(first, entry);
        key
    }

    /// The key of the canonical type of `q`.
    pub(super) fn type_key(&mut self, q: QualType) -> Key {
        let canonical = self.ast.types.canonical(q);
        if let Some(hit) = self.types.get(&canonical) {
            self.named_defaults.extend(hit.defaults.iter().copied());
            return hit.key;
        }
        let k = encode_type_mapped(self.ast, canonical, self.map, &self.ordinals);
        let entry = self.note(k);
        let key = entry.key;
        self.types.insert(canonical, entry);
        key
    }

    /// Argument order of the call-operator specializations of one closure.
    pub(super) fn args_key(&mut self, args: kiln_ast::ids::ArgListId) -> Key {
        self.note(encode_args_mapped(self.ast, args, self.map, &self.ordinals)).key
    }

    fn note(&mut self, k: Result<Box<[u8]>, UnkeyableReason>) -> Cached {
        let defaults = self.ordinals.take_defaults();
        self.named_defaults.extend(defaults.iter().copied());
        let key = match k {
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
                    | UnkeyableReason::Unsupported
                    | UnkeyableReason::UndecidedQualifier { .. } => {}
                }
                Err(r)
            }
        };
        Cached { key, defaults }
    }

    /// The first class or enumeration `q` names through pointers,
    /// references, arrays and function types, for a report.
    pub(super) fn named_tag(&self, q: QualType) -> Option<DeclId> {
        let types = &self.ast.types;
        let mut stack = vec![types.canonical(q)];
        while let Some(q) = stack.pop() {
            let view = types.canonical_view(q);
            if let TypeView::Record(d) | TypeView::Enum(d) = view {
                return Some(self.ast.first(d));
            }
            if let Some(p) = types.proto(q) {
                stack.extend(types.params(p).iter().rev());
                stack.push(p.ret());
            } else if let TypeView::MemberPointer { pointee, class } = view {
                stack.extend([pointee, QualType::unqual(class)]);
            } else if let Some(inner) = types.pointee(q).or_else(|| types.element(q)) {
                stack.push(inner);
            }
        }
        None
    }
}
