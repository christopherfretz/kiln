//! Cross-parse identity keys for the rows of the written-reference table
//! (spec/ast.md §18.12.10, WP-5445): per row, the key of the declaration
//! `entity` denotes and of what lookup `found`, or why there is none.

use kiln_ast::written_refs::{
    REF_BUILTIN, REF_DEPENDENT, REF_UNRESOLVED, WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_sema::{NamespaceRename, UnkeyableReason, decl_identity_key_or_reason};
use kiln_source::SourceManager;
use kiln_source::fx::FxHashMap;

/// Why a row's `entity` or `found` has no key in [`WrittenRefKeys`]. The
/// first five describe the row; the others, the declaration it records
/// ([`UnkeyableReason`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoKeyReason {
    /// The row is [`REF_UNRESOLVED`]: lookup or overload resolution failed,
    /// so it records no declaration.
    Unresolved,
    /// The row is [`REF_DEPENDENT`]: a dependent name in a template
    /// pattern. Its per-specialization rows (§18.9) record what each
    /// specialization's name denotes, and its found set (§18.12) what
    /// lookup found at the definition.
    Dependent,
    /// The row is [`REF_BUILTIN`]: an operator whose overload resolution
    /// selected a built-in candidate, which is no declaration.
    Builtin,
    /// The row records no declaration and none of the flags above.
    NoEntity,
    /// For `found` only: the row records no `found` because lookup found
    /// the declaration `entity` denotes itself (§18.2); `entity`'s key is
    /// the key of what lookup found.
    NoFound,
    /// [`UnkeyableReason::Local`].
    Local,
    /// [`UnkeyableReason::InternalLinkage`].
    InternalLinkage,
    /// [`UnkeyableReason::UnnamedNamespace`].
    UnnamedNamespace,
    /// [`UnkeyableReason::UnnumberedLambda`].
    UnnumberedLambda,
    /// [`UnkeyableReason::UnnamedClass`].
    UnnamedClass,
    /// [`UnkeyableReason::TemplateParameter`].
    TemplateParameter,
    /// [`UnkeyableReason::Splice`].
    Splice,
    /// [`UnkeyableReason::OverBudget`].
    OverBudget,
    /// [`UnkeyableReason::RenameCollision`].
    RenameCollision,
    /// [`UnkeyableReason::InvalidRename`].
    InvalidRename,
    /// [`UnkeyableReason::Unsupported`].
    Unsupported,
}

impl From<UnkeyableReason> for NoKeyReason {
    fn from(why: UnkeyableReason) -> Self {
        match why {
            UnkeyableReason::Local => NoKeyReason::Local,
            UnkeyableReason::InternalLinkage => NoKeyReason::InternalLinkage,
            UnkeyableReason::UnnamedNamespace => NoKeyReason::UnnamedNamespace,
            UnkeyableReason::UnnumberedLambda => NoKeyReason::UnnumberedLambda,
            UnkeyableReason::UnnamedClass => NoKeyReason::UnnamedClass,
            UnkeyableReason::TemplateParameter => NoKeyReason::TemplateParameter,
            UnkeyableReason::Splice => NoKeyReason::Splice,
            UnkeyableReason::OverBudget => NoKeyReason::OverBudget,
            UnkeyableReason::RenameCollision => NoKeyReason::RenameCollision,
            UnkeyableReason::InvalidRename => NoKeyReason::InvalidRename,
            UnkeyableReason::Unsupported => NoKeyReason::Unsupported,
        }
    }
}

/// One field's answer: an index into [`WrittenRefKeys::pool`], or why
/// there is no key.
pub type RefKey = Result<u32, NoKeyReason>;

/// The keys of one row's `entity` and `found`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowKeys {
    /// The key of the declaration the name denotes.
    pub entity: RefKey,
    /// The key of what lookup found, when the row records it.
    pub found: RefKey,
}

/// The identity keys of every row of a parse's written-reference table
/// ([`written_ref_keys`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WrittenRefKeys {
    /// The distinct keys, each once, in the order rows first needed them.
    /// The bytes are those of [`kiln_sema::decl_identity_key`]; the
    /// indices mean nothing outside this value.
    pub pool: Vec<Box<[u8]>>,
    /// One per row, at the row's [`WrittenRefId::index`].
    pub rows: Vec<RowKeys>,
    /// The encoder runs the query made: one per distinct declaration
    /// identity among the rows' `entity` and `found`.
    pub encoder_runs: u32,
}

impl WrittenRefKeys {
    /// The keys of row `id`.
    ///
    /// # Panics
    /// If `id` is not a row of the table the keys were made from.
    pub fn row(&self, id: WrittenRefId) -> RowKeys {
        self.rows[id.index()]
    }

    /// The bytes an answer names.
    pub fn bytes(&self, key: RefKey) -> Result<&[u8], NoKeyReason> {
        key.map(|i| &*self.pool[i as usize])
    }
}

/// The identity key of each row's `entity` and `found` in a parse with
/// written references enabled (spec/ast.md §18.12.10): for each, the key
/// [`kiln_sema::decl_identity_key`] gives the declaration under `rename`,
/// as an index into a pool of distinct keys, or the reason it has none.
/// One encoder run per distinct declaration identity; no lookup, no
/// instantiation, nothing recorded at parse time.
pub fn written_ref_keys(
    ast: &Ast,
    sm: &SourceManager,
    rename: Option<NamespaceRename<'_>>,
) -> WrittenRefKeys {
    let mut keys = Keys {
        ast,
        sm,
        rename,
        by_anchor: FxHashMap::default(),
        by_bytes: FxHashMap::default(),
        runs: 0,
    };
    let refs = &ast.written_refs;
    let mut rows = Vec::with_capacity(refs.len());
    for (_, row) in refs.iter() {
        let entity = match row.entity {
            Some(d) => keys.key(d),
            None => Err(no_entity(row)),
        };
        let found = match (row.found, row.entity) {
            (Some(d), _) => keys.key(d),
            (None, Some(_)) => Err(NoKeyReason::NoFound),
            (None, None) => Err(no_entity(row)),
        };
        rows.push(RowKeys { entity, found });
    }
    let mut pool: Vec<(u32, Box<[u8]>)> = keys.by_bytes.into_iter().map(|(k, i)| (i, k)).collect();
    pool.sort_unstable_by_key(|&(i, _)| i);
    WrittenRefKeys {
        pool: pool.into_iter().map(|(_, k)| k).collect(),
        rows,
        encoder_runs: keys.runs,
    }
}

/// Why a row without a declaration has none.
fn no_entity(row: &WrittenRef) -> NoKeyReason {
    if row.flags & REF_DEPENDENT != 0 {
        NoKeyReason::Dependent
    } else if row.flags & REF_UNRESOLVED != 0 {
        NoKeyReason::Unresolved
    } else if row.flags & REF_BUILTIN != 0 {
        NoKeyReason::Builtin
    } else {
        NoKeyReason::NoEntity
    }
}

struct Keys<'a, 's> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    rename: Option<NamespaceRename<'s>>,
    /// Answers by the declaration the encoder anchors the key at.
    by_anchor: FxHashMap<DeclId, RefKey>,
    by_bytes: FxHashMap<Box<[u8]>, u32>,
    runs: u32,
}

impl Keys<'_, '_> {
    fn key(&mut self, d: DeclId) -> RefKey {
        let ast = self.ast;
        // The encoder keys a using-shadow as itself and every other
        // declaration as its entity's (`Ast::entity_key`), so declarations
        // with one anchor have one key.
        let anchor = if ast.shadow_using(d).is_some() { d } else { ast.entity_key(d) };
        if let Some(&known) = self.by_anchor.get(&anchor) {
            return known;
        }
        self.runs += 1;
        let answer = match decl_identity_key_or_reason(ast, self.sm, d, self.rename) {
            Ok(bytes) => {
                let next = u32::try_from(self.by_bytes.len()).expect("key pool exhausted");
                Ok(*self.by_bytes.entry(bytes).or_insert(next))
            }
            Err(why) => Err(why.into()),
        };
        self.by_anchor.insert(anchor, answer);
        answer
    }
}
