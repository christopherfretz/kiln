//! The first declaration of a staying member of a namespace in one
//! translation unit (spec/ast.md §18.16.8).

use std::cmp::Ordering;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind};
use kiln_ast::decl_order::token_cmp;
use kiln_ast::linkage::Linkage;
use kiln_ast::{Ast, DeclId};
use kiln_pp::{IncOutcome, PpRecord, RecordFlags};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use crate::front_end::FrontEnd;
use crate::placement::instance_key_at;
use crate::{InstanceKey, NamespaceRename, decl_identity_key};

/// Bounds the walk up the contexts of a malformed parse.
const MAX_DEPTH: usize = 4096;

/// The namespace whose staying members a query looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StayNominee<'a> {
    /// A declaration of the namespace in this parse (any opening).
    Decl(DeclId),
    /// The namespace's identity key ([`decl_identity_key`]) under the
    /// rule of [`StaySet::rename`].
    Key(&'a [u8]),
}

/// The entities that stay in a namespace or in a namespace nested in it.
#[derive(Clone, Copy, Debug, Default)]
pub struct StaySet<'a> {
    /// Declarations of this parse, matched by their entity: any
    /// declaration whose first declaration or entity key ([`Ast::first`],
    /// [`Ast::entity_key`]) is that of a listed one.
    pub decls: &'a [DeclId],
    /// Identity keys, compared with [`decl_identity_key`] of this parse's
    /// declarations under `rename`.
    pub keys: &'a [Box<[u8]>],
    /// The namespace rule applied when this parse's keys are made, for
    /// `keys` and for [`StayNominee::Key`].
    pub rename: Option<NamespaceRename<'a>>,
}

/// Where a declaration is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StayPosition {
    /// The name of the file that holds the declaration's location, or the
    /// outermost macro invocation that produced it.
    pub file: String,
    /// The byte offset of that location in `file`.
    pub offset: u32,
    /// The entered instance of `file` that holds it. `None` when the walk
    /// to the main file breaks.
    pub instance: Option<InstanceKey>,
}

/// The first declaration, in translation-unit order, of a staying member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StayDeclaration {
    /// The declaration, which may be a redeclaration.
    pub decl: DeclId,
    /// The first declaration of the member that `decl` declares.
    pub member: DeclId,
    /// The identity key of `member` under [`StaySet::rename`], or `None`
    /// when it has none.
    pub key: Option<Box<[u8]>>,
    /// Where `decl` is. `None` for a declaration without a source
    /// location, such as one the compiler declares implicitly.
    pub position: Option<StayPosition>,
}

/// Why the query cannot prove its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StayUnknown {
    /// The nominee is not a namespace.
    NotNamespace,
    /// The run kept no preprocessing record.
    NoRecord,
    /// Preprocessing stopped early at a fatal error
    /// ([`PpRecord::stopped_early`]).
    StoppedEarly,
    /// Preprocessing reported an error
    /// ([`PpRecord::has_preprocessing_error`]).
    PreprocessingError,
    /// The unit read a precompiled header.
    Precompiled,
    /// The unit imports a module or a header unit, or is a module unit.
    Module,
    /// The preprocessing record ran out of locations or was truncated.
    IncompleteRecord,
    /// The unit has an error, so error recovery may have dropped a
    /// declaration.
    Errors,
    /// This declaration may be a staying member, and it has no identity key
    /// to compare with [`StaySet::keys`].
    Unkeyable(DeclId),
}

/// The answer for one nominee and stay set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FirstStayDeclaration {
    /// A staying member is declared in or below the nominee. The first
    /// such declaration in translation-unit order.
    Yes(StayDeclaration),
    /// No declaration of the unit declares a staying member in or below
    /// the nominee.
    No,
    /// The unit cannot prove either answer.
    Unknown(StayUnknown),
}

impl FrontEnd<'_, '_> {
    /// Finds the first declaration, in translation-unit order, of a member
    /// of `stay` that inhabits namespace `nominee` or a namespace nested in
    /// it (spec/ast.md §18.16.8).
    ///
    /// Every declaration of the unit is read; nothing is sampled. The answer
    /// is [`FirstStayDeclaration::No`] only when the unit's declarations are
    /// complete and none of them declares a member of `stay` there.
    /// Requires the preprocessing record (`FrontEndOptions::pp_record`).
    #[must_use]
    pub fn first_stay_declaration(
        &self,
        nominee: StayNominee<'_>,
        stay: &StaySet<'_>,
    ) -> FirstStayDeclaration {
        let Some(pp) = self.pp.record() else {
            return FirstStayDeclaration::Unknown(StayUnknown::NoRecord);
        };
        if let Some(reason) = incomplete(self.ast, self.sm, pp) {
            return FirstStayDeclaration::Unknown(reason);
        }
        if self.diags.uncompilable_error_count() != 0 {
            return FirstStayDeclaration::Unknown(StayUnknown::Errors);
        }
        Walk::new(self.ast, self.sm, stay).run(pp, nominee)
    }
}

/// Whether the unit's declarations may be incomplete.
fn incomplete(ast: &Ast, sm: &SourceManager, pp: &PpRecord) -> Option<StayUnknown> {
    let gaps = pp.gaps();
    if pp.stopped_early() {
        Some(StayUnknown::StoppedEarly)
    } else if pp.has_preprocessing_error() {
        Some(StayUnknown::PreprocessingError)
    } else if gaps.contains(RecordFlags::RESTORED) || sm.has_snapshot_prefix() {
        Some(StayUnknown::Precompiled)
    } else if gaps.contains(RecordFlags::IMPORTED)
        || pp.incs().iter().any(|inc| inc.outcome == IncOutcome::Imported)
        || !pp.images().is_empty()
        || ast.modules.active
        || ast.modules.units.len() > 1
        || ast.modules.units.first().is_some_and(|unit| !unit.imports.is_empty())
    {
        Some(StayUnknown::Module)
    } else if gaps.contains(RecordFlags::LOC_SPACE_EXHAUSTED)
        || gaps.contains(RecordFlags::TRUNCATED)
    {
        Some(StayUnknown::IncompleteRecord)
    } else {
        None
    }
}

/// One declaration of a staying member.
struct Hit {
    decl: DeclId,
    member: DeclId,
    /// The location the order is taken from; `None` without a file
    /// location.
    at: Option<Loc>,
}

struct Walk<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    rename: Option<NamespaceRename<'a>>,
    /// The entities of [`StaySet::decls`]: first declarations and entity keys.
    decls: FxHashSet<DeclId>,
    keys: FxHashSet<&'a [u8]>,
    /// Identity keys by entity.
    cache: FxHashMap<DeclId, Option<Box<[u8]>>>,
    /// Whether each namespace (primary) is the nominee or nested in it.
    below: FxHashMap<DeclId, bool>,
}

impl<'a> Walk<'a> {
    fn new(ast: &'a Ast, sm: &'a SourceManager, stay: &StaySet<'a>) -> Self {
        let len = ast.decls.len();
        let decls = stay
            .decls
            .iter()
            .filter(|d| (d.index() as usize) < len)
            .flat_map(|&d| [ast.first(d), ast.entity_key(d)])
            .collect();
        Self {
            ast,
            sm,
            rename: stay.rename,
            decls,
            keys: stay.keys.iter().map(|k| &**k).collect(),
            cache: FxHashMap::default(),
            below: FxHashMap::default(),
        }
    }

    fn run(mut self, pp: &PpRecord, nominee: StayNominee<'_>) -> FirstStayDeclaration {
        let ast = self.ast;
        let nominee = match nominee {
            StayNominee::Decl(d) => {
                if d.index() as usize >= ast.decls.len()
                    || ast.decls.get(d).kind() != DeclKind::Namespace
                {
                    return FirstStayDeclaration::Unknown(StayUnknown::NotNamespace);
                }
                ast.first(d)
            }
            StayNominee::Key(key) => match self.namespace_with_key(key) {
                Some(ns) => ns,
                // No opening of the namespace: nothing inhabits it.
                None => return FirstStayDeclaration::No,
            },
        };
        self.below.insert(nominee, true);
        self.below.insert(ast.tu, false);
        let mut first: Option<Hit> = None;
        let mut unkeyable = None;
        for d in ast.decls.ids() {
            let Some((homes, direct)) = self.home(d) else { continue };
            // The nominee's own openings are not its members.
            let own = ast.decls.get(d).kind() == DeclKind::Namespace && ast.first(d) == nominee;
            if own || !homes.into_iter().any(|ns| self.is_below(ns)) {
                continue;
            }
            match self.matches(d) {
                Some(true) => {
                    let hit = self.hit(d);
                    if first.as_ref().is_none_or(|f| self.before(&hit, f)) {
                        first = Some(hit);
                    }
                }
                Some(false) => {}
                None => {
                    if unkeyable.is_none() && direct && self.must_key(d) {
                        unkeyable = Some(d);
                    }
                }
            }
        }
        match (first, unkeyable) {
            (Some(hit), _) => FirstStayDeclaration::Yes(self.declaration(pp, &hit)),
            (None, Some(d)) => FirstStayDeclaration::Unknown(StayUnknown::Unkeyable(d)),
            (None, None) => FirstStayDeclaration::No,
        }
    }

    /// The namespace whose key under the rule is `key`.
    fn namespace_with_key(&mut self, key: &[u8]) -> Option<DeclId> {
        let ast = self.ast;
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Namespace && ast.first(d) == d)
            .find(|&d| self.key(d).as_deref() == Some(key))
    }

    /// The namespace (primary) that `d` inhabits or is a member of a class
    /// of, once by its entity and once by its written context, and whether
    /// `d` inhabits it directly. `None` for a declaration
    /// in a block or function parameter scope, other than a block-scope
    /// function or `extern` variable, which inhabits the innermost
    /// enclosing namespace ([basic.scope.block], [dcl.meaning.general]/3).
    fn home(&self, d: DeclId) -> Option<([DeclId; 2], bool)> {
        let ast = self.ast;
        let node = ast.decls.get(d);
        if matches!(node.kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            let parent = ast.primary_context(ast.semantic_parent(d)?);
            return Some(([parent; 2], true));
        }
        if let Some(ns) = kiln_abi::mangle::local_extern_ns(ast, d) {
            let ns = ast.primary_context(ns);
            return Some(([ns; 2], true));
        }
        let mut c = node.ctx()?;
        let mut direct = true;
        for _ in 0..MAX_DEPTH {
            let kind = ast.decls.get(c).kind();
            match kind {
                DeclKind::Namespace | DeclKind::TranslationUnit => {
                    // A tag redeclared out of line keeps the written
                    // namespace as its context; its entity is where its
                    // first declaration is ([dcl.meaning.general]).
                    let written = ast.primary_context(c);
                    return Some(([ast.enclosing_namespace(d), written], direct));
                }
                DeclKind::LinkageSpec | DeclKind::Export => {}
                // A structured binding inhabits the scope of its
                // decomposition declaration ([dcl.struct.bind]).
                DeclKind::Var if node.kind() == DeclKind::Binding => {}
                // An unscoped enumerator inhabits the enumeration's scope
                // ([dcl.enum]/11).
                DeclKind::Enum if !ast.is_scoped_enum(c) && direct => {
                    direct = node.kind() == DeclKind::EnumConstant;
                }
                DeclKind::Enum
                | DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
                | DeclKind::ClassTemplate
                | DeclKind::FunctionTemplate
                | DeclKind::VarTemplate
                | DeclKind::TypeAliasTemplate
                | DeclKind::Concept
                | DeclKind::Friend
                | DeclKind::FriendTemplate => direct = false,
                _ => return None,
            }
            c = ast.decls.get(c).ctx()?;
        }
        None
    }

    /// Whether namespace `ns` (primary) is the nominee or nested in it.
    fn is_below(&mut self, ns: DeclId) -> bool {
        let ast = self.ast;
        let mut path = Vec::new();
        let mut cur = ns;
        let found = loop {
            if let Some(&b) = self.below.get(&cur) {
                break b;
            }
            path.push(cur);
            match ast.semantic_parent(cur) {
                Some(p) if path.len() < MAX_DEPTH => cur = ast.primary_context(p),
                _ => break false,
            }
        };
        for p in path {
            self.below.insert(p, found);
        }
        found
    }

    /// Whether `d` declares a staying member: `None` when that is unknown
    /// because it has no key to compare.
    fn matches(&mut self, d: DeclId) -> Option<bool> {
        let ast = self.ast;
        if self.decls.contains(&ast.first(d)) || self.decls.contains(&ast.entity_key(d)) {
            return Some(true);
        }
        if self.keys.is_empty() {
            return Some(false);
        }
        let key = self.key(d)?;
        Some(self.keys.contains(&*key))
    }

    /// The identity key of `d`'s entity, computed once per entity.
    fn key(&mut self, d: DeclId) -> Option<Box<[u8]>> {
        let entity = self.ast.entity_key(d);
        self.cache
            .entry(entity)
            .or_insert_with(|| decl_identity_key(self.ast, self.sm, d, self.rename))
            .clone()
    }

    /// Whether a declaration without a key may still be a staying member
    /// that only a key could name. Exempt are a declaration that declares
    /// no entity found by name lookup through a namespace, an entity that
    /// has no key in any parse (internal linkage, an unnamed class), an
    /// implicit declaration, a friend, and a template specialization or
    /// instantiated member, whose template is declared before it.
    fn must_key(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let node = ast.decls.get(d);
        let kind = node.kind();
        if !matches!(
            kind,
            DeclKind::Namespace
                | DeclKind::NamespaceAlias
                | DeclKind::Using
                | DeclKind::Typedef
                | DeclKind::TypeAlias
                | DeclKind::Enum
                | DeclKind::EnumConstant
                | DeclKind::CXXRecord
                | DeclKind::Function
                | DeclKind::Var
                | DeclKind::Binding
                | DeclKind::ClassTemplate
                | DeclKind::FunctionTemplate
                | DeclKind::VarTemplate
                | DeclKind::TypeAliasTemplate
                | DeclKind::Concept
        ) {
            return false;
        }
        let first = ast.first(d);
        if node.has(DeclFlags::IMPLICIT)
            || node.misc().friend() != FriendKind::None
            || ast.formal_linkage(d) == Linkage::Internal
            || ast.in_anonymous_namespace(d)
            || [d, first].into_iter().any(|x| {
                ast.spec_info(x).is_some()
                    || ast.partial_spec_info(x).is_some()
                    || ast.member_spec_info(x).is_some()
                    || ast.templates.instantiated_from_map(x).is_some()
            })
        {
            return false;
        }
        // An unnamed class or enumeration without a typedef name for linkage
        // has no name to find. An unnamed unscoped enumeration with an
        // enumerator is named for linkage by it, and its enumerators are
        // found by lookup.
        if node.name().is_empty() && ast.decls.typedef_for_anon(d).is_none() {
            return kind == DeclKind::Enum
                && ast.decls.members(d).any(|m| ast.decls.get(m).kind() == DeclKind::EnumConstant);
        }
        true
    }

    fn hit(&self, d: DeclId) -> Hit {
        let at = self.sm.expansion_loc(self.ast.decls.get(d).loc());
        Hit { decl: d, member: self.ast.first(d), at: at.is_file().then_some(at) }
    }

    /// Whether `a` comes before `b` in translation-unit order. A declaration
    /// without a location comes first; two in one macro expansion are in the
    /// order of their tokens, then in creation order.
    fn before(&self, a: &Hit, b: &Hit) -> bool {
        let order = match (a.at, b.at) {
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (None, None) => Ordering::Equal,
            (Some(_), Some(_)) => {
                let (la, lb) = (self.ast.decls.get(a.decl).loc(), self.ast.decls.get(b.decl).loc());
                token_cmp(self.sm, la, lb)
            }
        };
        order.then(a.decl.cmp(&b.decl)) == Ordering::Less
    }

    fn declaration(&mut self, pp: &PpRecord, hit: &Hit) -> StayDeclaration {
        let position = hit.at.and_then(|at| {
            let (file, offset) = self.sm.offset_of(at)?;
            Some(StayPosition {
                file: self.sm.file_name(file).to_owned(),
                offset,
                instance: instance_key_at(self.ast, self.sm, pp, at),
            })
        });
        StayDeclaration { decl: hit.decl, member: hit.member, key: self.key(hit.member), position }
    }
}
