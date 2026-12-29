//! The keys of entities and types under the name map: the only place that
//! calls the identity encoder. A key is the 128-bit hash of the encoder's
//! bytes, kept per first declaration and per canonical type for one run.

use kiln_ast::types::TypeView;
use kiln_ast::{Ast, DeclId, QualType};
use kiln_source::fx::FxHashMap;

use super::expr::Defaults;
use super::masks::Sites;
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
    /// The records of the masked sites, and the unit's symbols.
    pub(super) sites: Sites<'a>,
    /// The default arguments and default member initializers written.
    pub(super) defaults: Defaults,
    written: WrittenTypes<'a>,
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
            decls: FxHashMap::default(),
            types: FxHashMap::default(),
            sites,
            written: WrittenTypes::new(ast, target),
            defaults: Defaults::default(),
            rejected: None,
        }
    }

    /// What `q` says as written and its canonical type does not.
    pub(super) fn written_facts(&mut self, q: QualType) -> Result<Option<u128>, UnknownReason> {
        self.written.facts(q)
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
