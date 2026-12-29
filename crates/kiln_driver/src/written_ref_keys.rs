//! Cross-parse identity keys for the rows of the written-reference table
//! (spec/ast.md §18.12.10, WP-5445): per row, the key of the declaration
//! `entity` denotes and of what lookup `found`, or why there is none, for
//! an alias-like `entity` the key of what it denotes, and for a class or
//! alias template-id the key of the class it formed (WP-5450).

use kiln_ast::names::DeclName;
use kiln_ast::written_refs::{
    FormedType, REF_BUILTIN, REF_DEPENDENT, REF_UNRESOLVED, WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_sema::{
    IdentityTarget, NamespaceRename, NoIdentityTarget, UnkeyableReason,
    decl_identity_key_or_reason, decl_identity_target,
};
use kiln_source::SourceManager;
use kiln_source::fx::FxHashMap;

/// Why a row's `entity`, `found`, alias target or formed type has no key
/// in [`WrittenRefKeys`]. The first five describe the row, the next three
/// an alias without a target ([`NoIdentityTarget`]), the next four a
/// template-id row without a formed class ([`FormedType`]); the others,
/// the declaration whose key is asked for ([`UnkeyableReason`]).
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
    /// For a target only: [`NoIdentityTarget::NoClass`].
    TargetNoClass,
    /// For a target only: [`NoIdentityTarget::Dependent`].
    TargetDependent,
    /// For a target only: [`NoIdentityTarget::NotOne`].
    TargetNotOne,
    /// For a formed type only: the row's name is not the template-name of
    /// a class or alias template-id (spec/ast.md §18.12.10 (b)).
    NotTemplateId,
    /// For a formed type only: [`FormedType::Dependent`]. The template-id's
    /// type depends on template parameters (a partial specialization's
    /// head, a template-id in a template body naming them); the
    /// per-specialization rows (§18.9) say what each specialization formed.
    FormedDependent,
    /// For a formed type only: [`FormedType::NoClass`], the canonical type
    /// is no class or enumeration (`template <class T> using P = T*;`).
    FormedNoClass,
    /// For a formed type only: [`FormedType::Failed`], forming the type
    /// failed (diagnosed).
    FormedFailed,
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
    /// [`UnkeyableReason::UndecidedQualifier`].
    UndecidedQualifier {
        /// The namespace the qualifier names.
        ns: DeclId,
        /// The name looked up in it.
        name: DeclName,
    },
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
            UnkeyableReason::UndecidedQualifier { ns, name } => {
                NoKeyReason::UndecidedQualifier { ns, name }
            }
        }
    }
}

impl From<NoIdentityTarget> for NoKeyReason {
    fn from(why: NoIdentityTarget) -> Self {
        match why {
            NoIdentityTarget::NoClass => NoKeyReason::TargetNoClass,
            NoIdentityTarget::Dependent => NoKeyReason::TargetDependent,
            NoIdentityTarget::NotOne => NoKeyReason::TargetNotOne,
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

/// The target of a row whose `entity` is alias-like
/// ([`kiln_sema::decl_identity_target`]): a typedef, alias-declaration,
/// alias template or namespace alias.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AliasTarget {
    /// The row.
    pub row: WrittenRefId,
    /// The key of the class, enumeration, class template or namespace the
    /// entity denotes, or why there is none.
    pub key: RefKey,
    /// The target is the class template of a dependent specialization
    /// ([`IdentityTarget::Template`]): the key names the template, not its
    /// arguments.
    pub template_only: bool,
}

/// The class or enumeration a class or alias template-id row formed
/// (spec/ast.md §18.12.10 (b), WP-5450).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormedKey {
    /// The row: the template-name of a class or alias template-id (roles
    /// `Template`, `Nns`, `Base`, `MemInit`, `Elaborated`, `SpecTarget`, and
    /// `Type` for a destructor name).
    pub row: WrittenRefId,
    /// The key of the class or enumeration the template-id's canonical
    /// type denotes, byte for byte [`kiln_sema::decl_identity_key`] of that
    /// specialization, or why there is none.
    pub key: RefKey,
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
    /// One entry per row whose `entity` is alias-like, sorted by row. A row
    /// without an entry has an `entity` that is no alias, or none.
    pub targets: Vec<AliasTarget>,
    /// One entry per class or alias template-id row, sorted by row. A row
    /// without an entry is no such row ([`NoKeyReason::NotTemplateId`]).
    pub formed: Vec<FormedKey>,
    /// The encoder runs the query made: one per distinct declaration
    /// identity among the rows' `entity`, `found`, alias targets and
    /// formed classes.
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

    /// The target of row `id`, when its `entity` is alias-like.
    pub fn target(&self, id: WrittenRefId) -> Option<AliasTarget> {
        let at = self.targets.binary_search_by_key(&id, |t| t.row).ok()?;
        Some(self.targets[at])
    }

    /// The key of the class or enumeration the template-id of row `id`
    /// formed, or why there is none ([`NoKeyReason::NotTemplateId`] for a
    /// row that is no class or alias template-id).
    pub fn formed(&self, id: WrittenRefId) -> RefKey {
        match self.formed.binary_search_by_key(&id, |f| f.row) {
            Ok(at) => self.formed[at].key,
            Err(_) => Err(NoKeyReason::NotTemplateId),
        }
    }

    /// The bytes an answer names.
    pub fn bytes(&self, key: RefKey) -> Result<&[u8], NoKeyReason> {
        key.map(|i| &*self.pool[i as usize])
    }
}

/// The identity key of each row's `entity` and `found` in a parse with
/// written references enabled (spec/ast.md §18.12.10): for each, the key
/// [`kiln_sema::decl_identity_key`] gives the declaration under `rename`,
/// as an index into a pool of distinct keys, or the reason it has none;
/// for each row whose `entity` is alias-like, the key of what it denotes;
/// and for each class or alias template-id row, the key of the class its
/// type formed (read from the parse-time record, §18.12.10 (b)). One
/// encoder run per distinct declaration identity; no lookup, no
/// instantiation.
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
    let mut targets = Vec::new();
    for (id, row) in refs.iter() {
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
        let Some(d) = row.entity else { continue };
        let (key, template_only) = match decl_identity_target(ast, d) {
            Ok(IdentityTarget::Direct(_)) => continue,
            Ok(IdentityTarget::Aliased(t)) => (keys.key(t), false),
            Ok(IdentityTarget::Template(t)) => (keys.key(t), true),
            Err(why) => (Err(why.into()), false),
        };
        targets.push(AliasTarget { row: id, key, template_only });
    }
    let formed = refs
        .formed_rows()
        .map(|(row, f)| FormedKey {
            row,
            key: match f {
                FormedType::Class(d) => keys.key(d),
                FormedType::Dependent => Err(NoKeyReason::FormedDependent),
                FormedType::NoClass => Err(NoKeyReason::FormedNoClass),
                FormedType::Failed => Err(NoKeyReason::FormedFailed),
            },
        })
        .collect();
    let mut pool: Vec<(u32, Box<[u8]>)> = keys.by_bytes.into_iter().map(|(k, i)| (i, k)).collect();
    pool.sort_unstable_by_key(|&(i, _)| i);
    WrittenRefKeys {
        pool: pool.into_iter().map(|(_, k)| k).collect(),
        rows,
        targets,
        formed,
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

/// `-fkiln-dump-written-ref-census`: the census of `ast`, and before it the
/// number of shadow-comparison mismatches, if there are any. The census ends
/// with its `census-naming-audit-misses` line: `cargo xtask written-refs
/// census` takes an output without that end for one that was cut off
/// (WP-6312).
pub(crate) fn written_ref_census(ast: &Ast, shadow_repeat_mismatches: usize) -> String {
    let census = ast.written_refs.dump_census(ast);
    if shadow_repeat_mismatches == 0 {
        return census;
    }
    format!("census-shadow-repeat-mismatches {shadow_repeat_mismatches}\n{census}")
}

#[cfg(test)]
mod tests {
    use kiln_ast::written_refs::{
        REF_BUILTIN, REF_DEPENDENT, REF_INEXACT, REF_MEMBER, REF_UNRESOLVED, RefLookup,
        RefQualifier, RefRole, WrittenRef,
    };
    use kiln_source::{Loc, Span};

    use super::{NoKeyReason, no_entity, written_ref_census};

    fn row(flags: u8) -> WrittenRef {
        WrittenRef {
            range: Span::new(Loc::INVALID, Loc::INVALID),
            entity: None,
            found: None,
            enclosing: None,
            qualifier: RefQualifier::NONE,
            role: RefRole::Expr,
            flags,
            extra_flags: 0,
            how: RefLookup::None,
        }
    }

    /// Each flag of a row without a declaration has its own reason, and a
    /// row with none of them is `NoEntity`, never one of the others.
    #[test]
    fn rows_without_a_declaration_say_why() {
        assert_eq!(no_entity(&row(REF_UNRESOLVED)), NoKeyReason::Unresolved);
        assert_eq!(no_entity(&row(REF_DEPENDENT)), NoKeyReason::Dependent);
        assert_eq!(no_entity(&row(REF_DEPENDENT | REF_MEMBER)), NoKeyReason::Dependent);
        assert_eq!(no_entity(&row(REF_BUILTIN)), NoKeyReason::Builtin);
        assert_eq!(no_entity(&row(0)), NoKeyReason::NoEntity);
        assert_eq!(no_entity(&row(REF_INEXACT | REF_MEMBER)), NoKeyReason::NoEntity);
    }

    /// WP-6312: the naming line ends the census, with and without mismatches.
    #[test]
    fn the_naming_line_ends_the_census() {
        let ast = kiln_ast::Ast::new(
            std::sync::Arc::new(kiln_source::symbol::Interner::new()),
            kiln_ast::types::TypeContext::default(),
        );
        for mismatches in [0, 2] {
            let census = written_ref_census(&ast, mismatches);
            assert!(census.ends_with("\ncensus-naming-audit-misses 0\n"), "{census}");
            let line = census.contains("census-shadow-repeat-mismatches 2\n");
            assert_eq!(line, mismatches == 2, "{census}");
        }
    }
}
