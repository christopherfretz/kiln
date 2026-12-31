//! The keys of entities and types under the name map: the only place that
//! calls the identity encoder. A key is the 128-bit hash of the encoder's
//! bytes, kept per first declaration and per canonical type for one run,
//! with what its row depends on besides ([`Keyed`]).

use kiln_abi::emission::Emit;
use kiln_ast::types::TypeView;
use kiln_ast::{Ast, DeclId, QualType, TypeId};
use kiln_source::fx::FxHashMap;

use super::expr::Defaults;
use super::masks::Sites;
use super::queries::Queries;
use super::stream::digest;
use super::written::WrittenTypes;
use super::{Ordinals, OutcomeMap, UnknownReason};
use crate::UnkeyableReason;
use crate::bmi_ast::{encode_args_mapped, encode_decl_mapped, encode_type_mapped};

type Key = Result<u128, UnkeyableReason>;

/// A key, the local types it names, and the entities whose rows say what the
/// symbol name of a value in it spells and the key does not.
#[derive(Debug)]
struct Keyed {
    key: Key,
    named: Box<[DeclId]>,
}

/// Each declaration once, by index.
pub(super) fn sorted(mut decls: Vec<DeclId>) -> Box<[DeclId]> {
    decls.sort_unstable_by_key(|d| d.index());
    decls.dedup();
    decls.into()
}

/// The key tables of one run.
#[derive(Debug)]
pub(super) struct Names<'a> {
    ast: &'a Ast,
    emit: Emit<'a>,
    map: OutcomeMap<'a>,
    pub(super) ordinals: Ordinals,
    decls: FxHashMap<DeclId, Keyed>,
    types: FxHashMap<QualType, Keyed>,
    /// [`Keyed::named`] of the keys of the current row.
    pub(super) named: Vec<DeclId>,
    written: WrittenTypes<'a>,
    /// The records of the masked sites, and the unit's symbols.
    pub(super) sites: Sites<'a>,
    /// The default arguments and default member initializers written.
    pub(super) defaults: Defaults,
    /// The answers of [`Self::named_tag`], by canonical type.
    tags: FxHashMap<TypeId, Option<DeclId>>,
    /// The types that [`Self::named_tag`] visited.
    tag_steps: u64,
    /// A symbol spelled as text, or assembly, can observe first-mangling order.
    pub(super) numbering_observable: bool,
    /// The encoder refused the map itself.
    pub(super) rejected: Option<UnkeyableReason>,
}

impl OutcomeMap<'_> {
    /// A move can lose the old symbol or supply a new one. In an Itanium
    /// name the first spelling of each namespace component includes its
    /// byte length. Check the whole text, without parsing assembly or
    /// resolving names that could belong to another unit.
    ///
    /// # Errors
    ///
    /// Returns [`UnknownReason::SymbolNameString`] when the text can
    /// contain a mangled name affected by this map.
    pub fn check_symbol_text(self, bytes: &[u8]) -> Result<(), UnknownReason> {
        let rename = match self {
            OutcomeMap::Identity => return Ok(()),
            OutcomeMap::Namespace(r) => r,
            OutcomeMap::Move(m) => m.rename(),
        };
        if !bytes.windows(2).any(|part| part == b"_Z") {
            return Ok(());
        }
        for path in [rename.from, rename.to] {
            // `std` can be abbreviated as `St`. Assume no particular
            // spelling for non-ASCII identifiers or the global namespace.
            if path.is_empty()
                || path.iter().any(|&name| name == "std" || !name.is_ascii())
                || path.iter().all(|name| {
                    let encoded = format!("{}{name}", name.len());
                    bytes.windows(encoded.len()).any(|part| part == encoded.as_bytes())
                })
            {
                return Err(UnknownReason::SymbolNameString);
            }
        }
        Ok(())
    }
}

impl<'a> Names<'a> {
    /// Even with no asm label, a C-linkage identifier can spell the
    /// symbol of another declaration. Apply the same check at every
    /// function and variable definition or declaration we write.
    pub(super) fn check_identifier(&mut self, d: DeclId) -> Result<(), UnknownReason> {
        if let Some(name) = self.ast.decls.get(d).name().as_ident() {
            self.check_asm_text(self.ast.symbols().as_str(name).as_bytes())?;
        }
        Ok(())
    }

    pub(super) fn note_symbol(&mut self, bytes: &[u8]) {
        if !self.numbering_observable {
            self.numbering_observable = kiln_abi::mangle::may_name_numbered_local(bytes);
        }
    }

    pub(super) fn check_asm_text(&mut self, bytes: &[u8]) -> Result<(), UnknownReason> {
        self.note_symbol(bytes);
        self.map.check_symbol_text(bytes)
    }

    pub(super) fn new(
        ast: &'a Ast,
        queries: &'a Queries<'a>,
        map: OutcomeMap<'a>,
        sites: Sites<'a>,
    ) -> Self {
        Self {
            ast,
            map,
            emit: queries.emit,
            ordinals: Ordinals::default(),
            decls: FxHashMap::default(),
            types: FxHashMap::default(),
            named: Vec::new(),
            written: WrittenTypes::new(ast, &queries.target),
            sites,
            defaults: Defaults::default(),
            tags: FxHashMap::default(),
            tag_steps: 0,
            numbering_observable: false,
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
        if let Some(Keyed { key, named }) = self.decls.get(&first) {
            self.named.extend(named);
            return *key;
        }
        let k = encode_decl_mapped(self.ast, first, self.map, &self.ordinals);
        let k = self.note(k);
        let key = k.key;
        self.decls.insert(first, k);
        key
    }

    /// The key of the canonical type of `q`.
    pub(super) fn type_key(&mut self, q: QualType) -> Key {
        let canonical = self.ast.types.canonical(q);
        if let Some(Keyed { key, named }) = self.types.get(&canonical) {
            self.named.extend(named);
            return *key;
        }
        let k = encode_type_mapped(self.ast, canonical, self.map, &self.ordinals);
        let k = self.note(k);
        let key = k.key;
        self.types.insert(canonical, k);
        key
    }

    /// Argument order of the call-operator specializations of one closure.
    pub(super) fn args_key(&mut self, args: kiln_ast::ids::ArgListId) -> Key {
        self.note(encode_args_mapped(self.ast, args, self.map, &self.ordinals)).key
    }

    /// How much the keys asked for so far name, cached or not.
    /// [`Self::named_since`] takes what this is as the start.
    pub(super) const fn named_mark(&self) -> usize {
        self.named.len()
    }

    /// What the keys asked for since `mark` name, each once.
    pub(super) fn named_since(&mut self, mark: usize) -> Box<[DeclId]> {
        let named = sorted(self.named.split_off(mark));
        self.named.extend(&named);
        named
    }

    /// What the keys of one row name. The next row starts empty.
    pub(super) fn take_named(&mut self) -> Box<[DeclId]> {
        sorted(std::mem::take(&mut self.named))
    }

    /// The hash of the bytes the encoder just made, with what it told the
    /// ordinals. A refused key has named some too.
    fn note(&mut self, k: Result<Box<[u8]>, UnkeyableReason>) -> Keyed {
        let named = sorted(self.ordinals.take_asked(self.emit));
        self.named.extend(&named);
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
                    | UnkeyableReason::UndecidedQualifier { .. } => {} // outcome: open ok: what it holds is for a report
                }
                Err(r)
            }
        };
        Keyed { key, named }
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

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                sources(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }

    /// What a row names is recorded here. A key made elsewhere would name a
    /// local type unseen.
    #[test]
    fn only_the_key_tables_call_the_encoder() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&src, &mut files);
        let mut callers = Vec::new();
        for p in files {
            let text = std::fs::read_to_string(&p).unwrap();
            let code = |l: &&str| !l.trim_start().starts_with("//");
            let calls = |l: &str| {
                ["encode_decl_mapped", "encode_type_mapped", "encode_args_mapped"].iter().any(|f| {
                    let mut at = l.match_indices(f);
                    at.any(|(i, _)| !l[..i].ends_with("fn ") && !l.trim_start().starts_with("pub"))
                })
            };
            if text.lines().filter(code).any(calls) {
                callers.push(p.strip_prefix(&src).unwrap().to_str().unwrap().replace('\\', "/"));
            }
        }
        callers.sort();
        // The first is the encoder with its own tests.
        assert_eq!(callers, ["bmi_ast/inst/identity/unit.rs", "outcome/names.rs"]);
    }
}
