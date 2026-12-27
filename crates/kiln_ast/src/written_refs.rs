//! The written-reference table (spec/ast.md §18, WP-1930): an opt-in side
//! table of the names written in the source, each with the declaration
//! it denotes, for tooling clients.
//!
//! Off by default; when off every recording site is one branch on
//! [`WrittenRefs::is_on`] and nothing is allocated. Entries are appended
//! by the parser (through sema's `note_written_*` helpers) in parse
//! order; the overload-resolution funnels patch the entity of an
//! overloaded name once, and declarations narrow `enclosing` by claims
//! (§18.3).

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::num::NonZeroU32;

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{FileId, Loc, SourceManager, Span};

use crate::ids::{
    ArgListId, DeclId, ExprId, QualType, RawId, StmtId, TemplateNameId, TemplateParamListId,
};
use crate::mem::MemRow;
use crate::names::{DeclName, DeclNameView};
use crate::types::TypeNames;

#[path = "written_refs_attempts.rs"]
mod attempts;
#[path = "written_refs_candidates.rs"]
mod candidates;
#[path = "written_refs_carry.rs"]
mod carry;
#[path = "written_refs_def_only.rs"]
mod def_only;
#[path = "written_refs_entities.rs"]
mod entities;
#[path = "written_refs_formed.rs"]
mod formed;
#[path = "written_refs_made_by.rs"]
mod made_by;
#[path = "written_refs_marks.rs"]
mod marks;
#[path = "written_refs_ns_layout.rs"]
mod ns_layout;
#[path = "written_refs_outcome.rs"]
mod outcome;
#[path = "written_refs_pseudo_dtor.rs"]
mod pseudo_dtor;
#[path = "written_refs_search.rs"]
mod search;
#[path = "written_refs_selcov.rs"]
mod selcov;
pub use selcov::instantiation::{InstantiationStatus, InstantiationUnknown, InstantiationVerdict};
pub use selcov::{
    CoverageGap, OpenWhy, PatternPart, PatternRoot, SelectionCoverage, SelectionCoverageIndex,
    SelectionGroup, Uncovered, unique_part,
};
#[path = "written_refs_named.rs"]
mod named;
#[path = "written_refs_skips.rs"]
mod skips;
#[path = "written_refs_spelling.rs"]
mod spelling;
#[path = "written_refs_subst.rs"]
mod subst;
#[path = "written_refs_template_id.rs"]
mod template_id;
pub use candidates::{CallCandidates, FOUND_INCOMPLETE_CAUSES};
pub use carry::{CARRY_SCHEMA_HASH, WrittenRefsSection};
pub use def_only::{
    DefOnlyObject, DefOnlyRoute, DefOnlyRoutes, DefOnlySite, DependentBaseAnswer, RoutePathMark,
};
pub use entities::KeyEntities;
pub use formed::FormedType;
pub use made_by::{NestedPlaceEnd, OperandRowCensus};
pub use marks::{
    LookupMark, MARK_BLOCK_DIRECTIVE_VISIBLE, MARK_IMPORTED, MARK_MAX, MARK_NO_CONTEXT,
    RefDirective,
};
pub use ns_layout::{ElaboratedOutcome, ElaboratedUse};
pub(crate) use ns_layout::{MacroDestination, NsLayout};
pub use outcome::{
    KeyOutcomeMembership, OutcomeDecl, OutcomeFail, OutcomeFailHandles, OutcomeFailReason,
    OutcomePos, OutcomeResolution, OutcomeRootSlot, OutcomeRoute, OutcomeRouteKind,
    OutcomeRouteStep, OutcomeRoutes, OutcomeRow, OutcomeRowRef, SubstKeyIdentity, SubstKeyOutcome,
    SubstKeyOutcomeHandles, SubstKeyOwner, SubstOutcomeContext, SubstOutcomeIndex,
};
pub use pseudo_dtor::PseudoDtorLink;
pub use search::{
    OperSearch, OperSearchId, SEARCH_ADL, SEARCH_ALL, SEARCH_CONVERSIONS, SEARCH_FLAGS,
    SEARCH_MEMBER, SEARCH_MEMBER_REVERSED, SEARCH_PER_INSTANTIATION, SEARCH_UNQUALIFIED,
    search_names, search_reversible,
};
pub use skips::{
    ExemptReach, ExemptReason, KeySkips, SkipCommit, SkipReason, SkipStop, SkippedName, stops_ok,
};
pub use spelling::{
    CanonicalOnly, KeySpelling, Spelling, SpellingForm, SpellingRest, SpellingSite,
};
pub use template_id::{
    AssumedTemplateLookup, TID_FLAGS_MASK, TID_FOLLOWED_BY_LPAREN, TID_IN_TEMPLATE_ARG,
    TID_OPERATOR_NAME, TID_QUALIFIED, TemplateDeclKind, TemplateIdContext, TemplateIdRecognition,
    TemplateIdRecognitionBasis, TemplateIdRecognitionId,
};

/// The id of a table entry (index + 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct WrittenRefId(NonZeroU32);

impl WrittenRefId {
    /// The entry's index in [`WrittenRefs::iter`] order.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub fn from_index(i: usize) -> Self {
        // Below the qualifier's global bit (`RefQualifier`).
        let n = u32::try_from(i + 1)
            .ok()
            .filter(|&n| n & GLOBAL_BIT == 0)
            .expect("written-reference table exhausted");
        WrittenRefId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// The tokens of an entry's written name outside its `range`
/// (spec/ast.md §18.11.2, WP-2326): the leading `::` of a name whose
/// qualifier is [`RefQualifier::GLOBAL`], the `~` of a destructor name,
/// the first token of the specifier before a name whose qualifier is
/// [`RefQualifier::SPECIFIER`] (WP-2828), the closing `]` or `)` of a
/// subscript or call operator entry (§18.13, WP-2820) and the `<` and `>`
/// of a friend function template specialization's template argument list
/// (WP-3008), each `Loc::INVALID` when absent. Kept only for the entries
/// that have one, sorted by entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct RefLead {
    /// The entry.
    pub entry: WrittenRefId,
    /// Its leading `::` (the global qualifier's token).
    pub colon: Loc,
    /// The `~` before a destructor's class name.
    pub tilde: Loc,
    /// The first token of the `decltype(...)::` or splice
    /// (`[: r :]::`, `template [: r :]<...>::`) specifier the name
    /// follows: the `decltype` keyword, the `[:`, the `template`.
    pub spec: Loc,
    /// The `]` or `)` closing the `[` or `(` of an `operator` entry.
    pub close: Loc,
    /// The `<` and `>` of the template argument list after a friend
    /// function template specialization's name (`friend void f<>(T);`).
    pub langle: Loc,
    pub rangle: Loc,
    /// Where the name's expression begins (the location of the
    /// `DeclRefExpr` or `MemberExpr`) when `range` was mapped into one
    /// location space and no longer starts there: an operator-function-id
    /// whose `operator` a macro spells while its next token is written in
    /// the file (spec/ast.md §18.2.1, §18.11.1).
    pub expr: Loc,
    /// The namespace nominated by a resolved splice specifier.
    pub spec_namespace: Option<DeclId>,
}

/// The syntactic role of a written name (spec/ast.md §18.4). The full
/// set; stage 1 fills `Expr`, `Member` and `Nns`, stage 2 `Type`,
/// `Template`, `Base` and `MemInit`, stage 3 the declarative roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
pub enum RefRole {
    /// An id-expression, enumerator, `&f`, `case E:`, lambda capture.
    Expr,
    /// A class member access name: `a.m`, `p->m()`, `p->~T()`.
    Member,
    /// A type name in a type-specifier context (stage 2).
    Type,
    /// The template name of a template-id in a type context, a class
    /// template named for argument deduction, a template template
    /// argument (stage 2).
    Template,
    /// A nested-name-specifier component.
    Nns,
    /// The class name of a base-specifier (stage 2).
    Base,
    /// A mem-initializer-id, naming a base, a member or (delegating) the
    /// class itself (stage 2).
    MemInit,
    /// The name of a using-declaration (stage 3).
    UsingDecl,
    /// The namespace of a using-directive (stage 3).
    UsingDirective,
    /// The target of a namespace alias (stage 3).
    NamespaceAlias,
    /// An elaborated or friend reference to an existing entity (stage 3).
    Elaborated,
    /// The target of an explicit specialization or instantiation (stage 3).
    SpecTarget,
    /// A concept name (stage 3).
    Concept,
    /// A designator (stage 3).
    Designator,
    /// The declarator-id or class-head-name of a declaration that
    /// redeclares an entity declared before it, written qualified
    /// (`void A::f() {}`, `int C::x = 0;`, `struct C::In {}`; stage 3).
    Redecl,
    /// An operator token whose overload resolution selected a function:
    /// `s [+] s`, `m[[]1]`, `f[(]x)` calling `operator()`, `p[->]m`
    /// through `operator->` (spec/ast.md §18.13, stage 6, WP-2820).
    Operator,
    /// The ud-suffix of a user-defined literal, naming its literal
    /// operator: `12[_k]`, `"ab"[_s]` (§18.13, stage 6).
    UdSuffix,
    /// A written use of a label: `goto [l]`, `&&[l]`, an `asm goto` label
    /// operand (§18.4, WP-3688).
    Label,
}

impl RefRole {
    /// Every role, in declaration order (`r as u8` is its index).
    pub const ALL: [RefRole; 18] = [
        RefRole::Expr,
        RefRole::Member,
        RefRole::Type,
        RefRole::Template,
        RefRole::Nns,
        RefRole::Base,
        RefRole::MemInit,
        RefRole::UsingDecl,
        RefRole::UsingDirective,
        RefRole::NamespaceAlias,
        RefRole::Elaborated,
        RefRole::SpecTarget,
        RefRole::Concept,
        RefRole::Designator,
        RefRole::Redecl,
        RefRole::Operator,
        RefRole::UdSuffix,
        RefRole::Label,
    ];

    /// The role whose `as u8` is `b` (a module image's byte).
    pub fn from_u8(b: u8) -> Option<RefRole> {
        Self::ALL.get(usize::from(b)).copied()
    }

    /// Whether this role can carry a link to the declaration it writes.
    pub const fn supports_declared(self) -> bool {
        matches!(self, Self::Redecl | Self::SpecTarget | Self::Elaborated)
    }

    /// Whether this role can be the primary destructor entry linked from a
    /// companion destructor `Type` row (`p->~T()`, `p->N::T::~T()`, `T::~T()`,
    /// spec/ast.md §18.4, WP-4721).
    pub const fn supports_dtor_primary(self) -> bool {
        matches!(self, Self::Member | Self::Expr)
    }

    /// Whether this role can name the operand of a `^^` (spec/ast.md
    /// §18.4.1, WP-5560).
    pub const fn names_reflect_operand(self) -> bool {
        matches!(
            self,
            Self::Expr | Self::Type | Self::Template | Self::Nns | Self::Concept | Self::Elaborated
        )
    }

    /// The role as the dump spells it.
    pub const fn spelling(self) -> &'static str {
        match self {
            RefRole::Expr => "expr",
            RefRole::Member => "member",
            RefRole::Type => "type",
            RefRole::Template => "template",
            RefRole::Nns => "nns",
            RefRole::Base => "base",
            RefRole::MemInit => "mem-init",
            RefRole::UsingDecl => "using-decl",
            RefRole::UsingDirective => "using-directive",
            RefRole::NamespaceAlias => "ns-alias",
            RefRole::Elaborated => "elaborated",
            RefRole::SpecTarget => "spec-target",
            RefRole::Concept => "concept",
            RefRole::Designator => "designator",
            RefRole::Redecl => "redecl",
            RefRole::Operator => "operator",
            RefRole::UdSuffix => "ud-suffix",
            RefRole::Label => "label",
        }
    }
}

/// The `qualifier` link of an entry: none, the global scope (a leading
/// `::`), a specifier with no entry (`decltype(e)::`, a splice), or the
/// entry of the component to the name's left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, kiln_snap::Snap)]
pub struct RefQualifier(u32);

/// [`RefQualifier`] decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QualLink {
    /// An unqualified name.
    None,
    /// A name after a leading `::`.
    Global,
    /// A name after a `decltype(...)::` or splice-specifier `[: r :]::`
    /// (`template [: r :]<...>::`), which has no entry of its own (its
    /// operand's names have theirs); [`WrittenRefs::specifier_lo`] is
    /// its first token (spec/ast.md §18.11.2, WP-2828).
    Specifier,
    /// A name after the component recorded as this entry.
    Entry(WrittenRefId),
}

/// The bit of a [`RefQualifier`] for a link with no component entry: set
/// in [`RefQualifier::GLOBAL`], [`RefQualifier::SPECIFIER`] and in the
/// links [`WrittenRefs::global_link`] and
/// [`WrittenRefs::specifier_link`] hand the parser, whose low bits
/// number the token (an entry id is below it).
const GLOBAL_BIT: u32 = 1 << 31;
/// With [`GLOBAL_BIT`]: the link of a specifier, not of a `::`.
const SPEC_BIT: u32 = 1 << 30;

/// How far back [`WrittenRefs::repoint`] looks for its entry.
pub const REPOINT_WINDOW: usize = 4096;

impl RefQualifier {
    /// An unqualified name.
    pub const NONE: RefQualifier = RefQualifier(0);
    /// A name after a leading `::`.
    pub const GLOBAL: RefQualifier = RefQualifier(u32::MAX);
    /// A name after a `decltype(...)::` or splice specifier (no entry).
    pub const SPECIFIER: RefQualifier = RefQualifier(u32::MAX - 1);

    /// A name after the component recorded as `id`.
    pub const fn entry(id: WrittenRefId) -> RefQualifier {
        RefQualifier(id.0.get())
    }

    /// The link decoded.
    pub fn link(self) -> QualLink {
        match self.0 {
            0 => QualLink::None,
            u32::MAX => QualLink::Global,
            n if n & (GLOBAL_BIT | SPEC_BIT) == GLOBAL_BIT | SPEC_BIT => QualLink::Specifier,
            n if n & GLOBAL_BIT != 0 => QualLink::Global,
            n => QualLink::Entry(WrittenRefId(NonZeroU32::new(n).expect("n is not 0"))),
        }
    }

    /// The token a link from [`WrittenRefs::global_link`] or
    /// [`WrittenRefs::specifier_link`] stands for (its index in the
    /// table's list of them).
    fn colon(self) -> Option<usize> {
        (self.0 & GLOBAL_BIT != 0
            && self != RefQualifier::GLOBAL
            && self != RefQualifier::SPECIFIER)
            .then_some((self.0 & !(GLOBAL_BIT | SPEC_BIT)) as usize)
    }
}

#[cfg(debug_assertions)]
thread_local! {
    static DROP_NEW_ROUTES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` while [`WrittenRefs::set_routes`] stores nothing on this thread, as
/// if the recorder made no route set (for the verifier's sabotage tests). A
/// build without debug assertions has no such switch and only runs `f`.
#[doc(hidden)]
pub fn without_new_routes<R>(f: impl FnOnce() -> R) -> R {
    #[cfg(debug_assertions)]
    DROP_NEW_ROUTES.set(true);
    let r = f();
    #[cfg(debug_assertions)]
    DROP_NEW_ROUTES.set(false);
    r
}

/// [`WrittenRef::flags`]: a dependent name in a template pattern.
pub const REF_DEPENDENT: u8 = 1;
/// [`WrittenRef::flags`]: lookup or overload resolution failed.
pub const REF_UNRESOLVED: u8 = 2;
/// [`WrittenRef::flags`]: a member or member template name written after
/// `.` or `->` (spec/ast.md §18.7.2).
pub const REF_MEMBER: u8 = 4;
/// [`WrittenRef::flags`]: an `operator` entry whose overload resolution
/// selected a rewritten comparison candidate ([over.match.oper]/3.4):
/// `a != b` selecting `operator==`, `a < b` selecting `operator<=>` (and
/// the comparison of its result with zero), any reversed candidate
/// (spec/ast.md §18.13.3).
pub const REF_REWRITTEN: u8 = 8;
/// [`WrittenRef::flags`]: the selected candidate is the reversed
/// synthesized form ([over.match.oper]/3.4.4); always with
/// [`REF_REWRITTEN`].
pub const REF_REVERSED: u8 = 16;
/// [`WrittenRef::flags`]: a name in the decl-specifier-seq (or the leading
/// attributes) shared by a declarator group of two or more declarators
/// (`S a, b;`): `enclosing` is the group's first declaration, and every
/// declaration of the group holds the name
/// ([`WrittenRefs::group`], [`WrittenRefs::holders`]; spec/ast.md §18.3.1).
pub const REF_GROUP: u8 = 32;
/// [`WrittenRef::flags`]: an `operator` entry whose overload resolution ran
/// (an operand had class or enumeration type, [over.match.oper]/1-2) and
/// selected a built-in candidate ([over.built]; spec/ast.md §18.13, WP-3701).
/// `entity` and `found` are `None`, `how` is [`RefLookup::Builtin`]; dumped
/// `(builtin)`. Distinguishes a selected built-in candidate from
/// [`REF_UNRESOLVED`].
pub const REF_BUILTIN: u8 = 64;
/// [`WrittenRef::flags`]: the name's tokens are not one run of source
/// text in one location space (an operator-function-id split by an
/// `#include`, or whose `operator` comes from a macro argument after
/// other tokens of the invocation, or whose tokens `__VA_OPT__` emits
/// apart), so no range covers exactly the name; `range` is its first
/// token (spec/ast.md §18.2.1, WP-3866). Dumped `inexact`.
pub const REF_INEXACT: u8 = 128;

/// [`WrittenRef::extra_flags`]: a template-pattern expression entry resolved at
/// definition time that would have been dependent had the enclosing template's
/// arguments been unknown (a member of the current instantiation
/// `[temp.dep.type]/1`, `[temp.dep.expr]/5` such as `this->m`, `R::m`,
/// `C<T>::m`, or an expression in a member template or generic lambda
/// referencing an enclosing template-dependent name; spec/ast.md §18.9.1,
/// WP-3933). Dumped `would-be-dep`.
pub const REF_WOULD_BE_DEPENDENT: u8 = 1;
/// [`WrittenRef::extra_flags`]: an `nns` entry for the pack in a
/// pack-index-specifier used as a qualifier, e.g. `Ts...[0]::member`.
pub const REF_PACK_INDEX_QUALIFIER: u8 = 2;
/// [`WrittenRef::extra_flags`]: member lookup through a dependent type qualifier.
pub const REF_DEPENDENT_TYPE_MEMBER: u8 = 4;
/// [`WrittenRef::extra_flags`]: the callee name of a dependent call (an
/// unresolved name, with or without argument-dependent lookup, or a
/// dependent member or qualified name) whose position was recorded:
/// [`WrittenRef::held_by_mangled_type`] answers (spec/ast.md §18.12.8,
/// WP-5114).
pub const REF_DEPENDENT_CALL: u8 = 8;
/// [`WrittenRef::extra_flags`]: with [`REF_DEPENDENT_CALL`], a type that can
/// be mangled may hold the call (a `decltype`, template argument,
/// noexcept-specifier or declarator type), or its position is not known to
/// be unmangled (fail closed; spec/ast.md §18.12.8). Dumped `held`.
pub const REF_CALL_HELD: u8 = 16;
/// [`WrittenRef::extra_flags`]: the reach of argument-dependent lookup on a
/// dependent pattern entry, encoded by [`WrittenRef::adl_reach`].
pub const REF_ADL_REACH_MASK: u8 = 0b0110_0000;
const ADL_REACH_SHIFT: u32 = 5;
/// [`WrittenRef::extra_flags`]: a dependent name inside a template argument
/// list kept only as spelling on a resolved reference (§18.19, WP-5244).
pub const REF_FOLDED_OPERAND: u8 = 128;
/// All valid bits of [`WrittenRef::extra_flags`].
pub const REF_EXTRA_MASK: u8 = REF_WOULD_BE_DEPENDENT
    | REF_PACK_INDEX_QUALIFIER
    | REF_DEPENDENT_TYPE_MEMBER
    | REF_DEPENDENT_CALL
    | REF_CALL_HELD
    | REF_ADL_REACH_MASK
    | REF_FOLDED_OPERAND;

/// How argument-dependent lookup can reach associated namespaces for a
/// dependent callee or operator (spec/ast.md §18.12.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AdlReach {
    /// No ADL, either because the name is not called, the written syntax or
    /// ordinary lookup suppresses ADL, or the call has no written arguments.
    None = 1,
    /// The associated namespace set does not change per specialization.
    /// A nondependent class type can be incomplete at the definition and
    /// still give fixed reach.
    Fixed = 2,
    /// The fail-closed result for a type-dependent written argument or an
    /// argument pack expansion, including one that can expand to zero
    /// arguments. It can over-report when the argument form contributes no
    /// associated namespace, as with a braced-init-list with a type-dependent
    /// initializer or `pack(sizeof(Args)...)`.
    Dependent = 3,
}

impl AdlReach {
    const fn decode(flags: u8) -> Option<Self> {
        match (flags & REF_ADL_REACH_MASK) >> ADL_REACH_SHIFT {
            1 => Some(Self::None),
            2 => Some(Self::Fixed),
            3 => Some(Self::Dependent),
            _ => None,
        }
    }

    /// Checks the ADL reach encoding against the surrounding entry for the
    /// PCH and module image readers.
    pub const fn valid_entry(role: RefRole, flags: u8, extra_flags: u8, has_entity: bool) -> bool {
        if let Some(reach) = Self::decode(extra_flags) {
            flags & REF_DEPENDENT != 0
                && !has_entity
                && (matches!(role, RefRole::Operator)
                    || match reach {
                        Self::None => {
                            matches!(role, RefRole::Expr) || extra_flags & REF_DEPENDENT_CALL != 0
                        }
                        Self::Fixed | Self::Dependent => {
                            matches!(role, RefRole::Expr) && extra_flags & REF_DEPENDENT_CALL != 0
                        }
                    })
        } else {
            true
        }
    }
}

mod pattern_extra_flags {
    use kiln_snap::{Reader, SnapError, Writer};

    #[allow(clippy::trivially_copy_pass_by_ref, reason = "the field codec signature")]
    pub fn put(flags: &u8, w: &mut Writer) {
        w.u8(*flags);
    }

    #[allow(
        clippy::bad_bit_mask,
        reason = "all extra-flag bits are assigned; still rejects a bit freed later"
    )]
    pub fn get(r: &mut Reader<'_>) -> Result<u8, SnapError> {
        let flags = r.u8()?;
        if flags & !super::REF_EXTRA_MASK != 0 {
            return Err(r.invalid::<u8>("unknown written-reference extra flags"));
        }
        Ok(flags)
    }
}

/// A lookup deferred until instantiation of a written template pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DependentLookupKind {
    /// Member lookup in the scope denoted by a dependent type qualifier.
    TypeMember,
}

/// A declarator group of two or more declarators (spec/ast.md §18.3.1):
/// a run of [`WrittenRefs`]' group declarations, the first of which an
/// entry with [`REF_GROUP`] has as its `enclosing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct DeclGroupRec {
    /// The run's start in the group declarations.
    pub start: u32,
    /// The number of declarations (2 or more).
    pub len: u32,
}

/// How lookup found a written name (spec/ast.md §18.7.2, WP-2130).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, kiln_snap::Snap)]
#[repr(u8)]
pub enum RefLookup {
    /// No entity: a dependent name or a failed resolution.
    #[default]
    None,
    /// The scope walk ([basic.lookup.unqual]).
    Unqualified,
    /// Lookup in the scope a nested-name-specifier names.
    Qualified,
    /// Class member access (`.`, `->`).
    Member,
    /// The selected function was found only by argument-dependent lookup.
    Adl,
    /// Ordinary and argument-dependent lookup both found it.
    Both,
    /// An implicit builtin function declaration.
    Builtin,
    /// An injected-class-name ([class.pre]/2, [temp.local]/1).
    Injected,
}

impl RefLookup {
    /// Every kind, in declaration order (`k as u8` is its index).
    pub const ALL: [RefLookup; 8] = [
        RefLookup::None,
        RefLookup::Unqualified,
        RefLookup::Qualified,
        RefLookup::Member,
        RefLookup::Adl,
        RefLookup::Both,
        RefLookup::Builtin,
        RefLookup::Injected,
    ];

    /// The kind whose `as u8` is `b` (a module image's byte).
    pub fn from_u8(b: u8) -> Option<RefLookup> {
        Self::ALL.get(usize::from(b)).copied()
    }

    /// The kind as the dump spells it.
    pub const fn spelling(self) -> &'static str {
        match self {
            RefLookup::None => "none",
            RefLookup::Unqualified => "unqualified",
            RefLookup::Qualified => "qualified",
            RefLookup::Member => "member",
            RefLookup::Adl => "adl",
            RefLookup::Both => "both",
            RefLookup::Builtin => "builtin",
            RefLookup::Injected => "injected",
        }
    }
}

/// The id of an interned argument-dependent set (index + 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct AdlSetId(NonZeroU32);

impl AdlSetId {
    /// The set's index in interning order.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }
}

/// The associated namespaces, classes and enumerations of an
/// argument-dependent lookup ([basic.lookup.argdep]/3) in discovery order
/// (spec/ast.md §18.7.4), interned as one list, together with the associated
/// entities (classes, enumerations, and templates of template template
/// arguments) that brought each associated namespace (WP-3885).
#[derive(Clone, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct AdlSet {
    list: Box<[DeclId]>,
    namespaces: u32,
    classes: u32,
    /// Cumulative end offsets into `bringers`, parallel to `namespaces()`
    /// (length == `namespaces` when bringers were recorded, or 0 for an empty
    /// / bringer-less set).
    bringer_ends: Box<[u32]>,
    /// Flat list of bringer `DeclId`s per associated namespace (first
    /// declarations).
    bringers: Box<[DeclId]>,
    /// The candidates the lookup found in the set, for every name it looked
    /// up (spec/ast.md §18.13.11, WP-5763); part of the interned content.
    found: Option<FoundSetId>,
}

impl AdlSet {
    /// The set of `namespaces` (primary contexts), `classes` and `enums`
    /// (first declarations), without per-namespace bringers.
    pub fn new(namespaces: &[DeclId], classes: &[DeclId], enums: &[DeclId]) -> AdlSet {
        let list: Vec<DeclId> = namespaces.iter().chain(classes).chain(enums).copied().collect();
        AdlSet {
            list: list.into_boxed_slice(),
            namespaces: namespaces.len() as u32,
            classes: classes.len() as u32,
            bringer_ends: Box::new([]),
            bringers: Box::new([]),
            found: None,
        }
    }

    /// The set of `namespaces` (primary contexts), `classes` and `enums`
    /// (first declarations), with `bringers[i]` listing the associated
    /// entities that brought `namespaces[i]` ([basic.lookup.argdep]/3;
    /// spec/ast.md §18.7.4, WP-3885).
    pub fn with_bringers(
        namespaces: &[DeclId],
        classes: &[DeclId],
        enums: &[DeclId],
        bringers_per_ns: &[&[DeclId]],
    ) -> AdlSet {
        debug_assert_eq!(namespaces.len(), bringers_per_ns.len());
        let list: Vec<DeclId> = namespaces.iter().chain(classes).chain(enums).copied().collect();
        let mut bringer_ends = Vec::with_capacity(namespaces.len());
        let mut bringers = Vec::new();
        for b in bringers_per_ns {
            bringers.extend_from_slice(b);
            bringer_ends.push(bringers.len() as u32);
        }
        AdlSet {
            list: list.into_boxed_slice(),
            namespaces: namespaces.len() as u32,
            classes: classes.len() as u32,
            bringer_ends: bringer_ends.into_boxed_slice(),
            bringers: bringers.into_boxed_slice(),
            found: None,
        }
    }

    /// Constructs an `AdlSet` from a raw flat bringer table (used by module
    /// image decoding).
    pub fn from_raw_parts(
        namespaces: &[DeclId],
        classes: &[DeclId],
        enums: &[DeclId],
        bringer_ends: Vec<u32>,
        bringers: Vec<DeclId>,
    ) -> AdlSet {
        let list: Vec<DeclId> = namespaces.iter().chain(classes).chain(enums).copied().collect();
        AdlSet {
            list: list.into_boxed_slice(),
            namespaces: namespaces.len() as u32,
            classes: classes.len() as u32,
            bringer_ends: bringer_ends.into_boxed_slice(),
            bringers: bringers.into_boxed_slice(),
            found: None,
        }
    }

    /// Builds an `AdlSet` from `assoc`, preserving per-namespace bringers when
    /// `assoc.tracks_bringers()`.
    pub fn from_assoc(assoc: &crate::assoc::AssocSet) -> AdlSet {
        if !assoc.tracks_bringers() {
            return AdlSet::new(&assoc.namespaces, &assoc.classes, &assoc.enums);
        }
        let by_ns = assoc.bringers_by_namespace();
        let slices: Vec<&[DeclId]> = by_ns.iter().map(Vec::as_slice).collect();
        AdlSet::with_bringers(&assoc.namespaces, &assoc.classes, &assoc.enums, &slices)
    }

    /// The set with the candidates its lookup found (an interned found set,
    /// `how` [`RefLookup::Adl`]).
    #[must_use]
    pub fn with_found(mut self, found: Option<FoundSetId>) -> AdlSet {
        self.found = found;
        self
    }

    /// The candidates argument-dependent lookup found in this set; `None`
    /// when it is a scope set of another lookup, or no site recorded them
    /// (spec/ast.md §18.13.11).
    pub fn found(&self) -> Option<FoundSetId> {
        self.found
    }

    /// The associated namespaces (the translation unit for the global
    /// namespace).
    pub fn namespaces(&self) -> &[DeclId] {
        &self.list[..self.namespaces as usize]
    }

    /// The associated classes.
    pub fn classes(&self) -> &[DeclId] {
        let n = self.namespaces as usize;
        &self.list[n..n + self.classes as usize]
    }

    /// The associated enumerations.
    pub fn enums(&self) -> &[DeclId] {
        &self.list[(self.namespaces + self.classes) as usize..]
    }

    /// The associated entities (classes, enumerations, or templates of
    /// template template arguments) that brought the `index`-th namespace in
    /// [`Self::namespaces`] (empty if out of bounds or bringers were not
    /// recorded).
    pub fn namespace_bringers(&self, index: usize) -> &[DeclId] {
        let Some(&end) = self.bringer_ends.get(index) else { return &[] };
        let start = if index == 0 { 0 } else { self.bringer_ends[index - 1] };
        self.bringers.get(start as usize..end as usize).unwrap_or(&[])
    }

    /// The associated entities that brought namespace `ns` (empty if `ns` is
    /// not in [`Self::namespaces`] or bringers were not recorded).
    pub fn bringers(&self, ns: DeclId) -> &[DeclId] {
        let Some(index) = self.namespaces().iter().position(|&n| n == ns) else { return &[] };
        self.namespace_bringers(index)
    }

    /// Iterates `(ns, bringers)` for each namespace in [`Self::namespaces`].
    pub fn namespaces_with_bringers(&self) -> impl Iterator<Item = (DeclId, &[DeclId])> + '_ {
        self.namespaces().iter().enumerate().map(|(i, &ns)| (ns, self.namespace_bringers(i)))
    }

    /// Raw bringer end offsets (for carriage).
    pub fn bringer_ends_raw(&self) -> &[u32] {
        &self.bringer_ends
    }

    /// Raw flat bringer list (for carriage).
    pub fn bringers_raw(&self) -> &[DeclId] {
        &self.bringers
    }

    /// True when nothing is associated.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

/// Flag on a route set: the routes required by spec/ast.md §18.16 were
/// computed exactly. Never set when a required route is unknown.
pub const ROUTES_COMPLETE: u8 = 1;

/// Lookup reported an ambiguity. A recovery declaration cannot select a route.
pub const ROUTES_AMBIGUOUS: u8 = 2;

/// One lookup route by which a written name was found (spec/ast.md §18.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct Route {
    /// The visible declaration as lookup returned it. When lookup found a
    /// `UsingShadow`, this is the shadow, including when the selected entity
    /// is a specialization.
    pub found: DeclId,
    /// Which lookup mechanism found `found`.
    pub kind: RouteKind,
}

/// How a [`Route`] found its declaration (spec/ast.md §18.16, WP-3885).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum RouteKind {
    /// Ordinary unqualified lookup ([basic.lookup.unqual],
    /// [over.match.oper]/3.2, [over.literal]/2): `scope` is the declaration
    /// of the scope where `found` appears to lookup (a namespace, the
    /// translation unit, or a function for block scope), and `udir` is the
    /// path of using-directives that made `found` visible there, if any
    /// (spec/ast.md §18.16.4, WP-3961).
    Ordinary {
        /// The scope where `found` appears to ordinary lookup.
        scope: DeclId,
        /// The using-directive path that made `found` visible, if any.
        udir: Option<UdirPath>,
        /// The ordered namespace steps, including all directives in `udir`.
        path: QualPath,
    },
    /// Argument-dependent lookup in an associated namespace
    /// ([basic.lookup.argdep]/4.1): `ns` is in `adl_set.namespaces()` and is
    /// the exact namespace (primary context) that declares `found` (for a
    /// `UsingShadow`, the namespace of the using-declaration).
    AdlNamespace {
        /// The associated namespace declaring `found`.
        ns: DeclId,
    },
    /// Argument-dependent lookup of a hidden friend declared in an associated
    /// class ([basic.lookup.argdep]/4.2): `class` is in `adl_set.classes()`.
    AdlFriend {
        /// The associated class declaring the hidden friend.
        class: DeclId,
    },
    /// Qualified namespace lookup ([namespace.qual]/2), or, in the set of a
    /// qualified declarator, the hidden friend it redeclares, which lookup
    /// itself does not find ([namespace.memdef]/3, WP-6391).
    Qualified {
        /// The namespace where lookup started, with aliases resolved.
        /// The translation unit represents the global namespace.
        ns: DeclId,
        /// The steps to the namespace whose lookup table held `found`.
        path: QualPath,
    },
    /// Class member lookup ([class.member.lookup]): through a type-valued
    /// qualifier, a replayed enclosing-class qualified member lookup, or an
    /// unqualified lookup through an enclosing class's dependent
    /// `using`-declaration replayed onto a member `Alias` or `DefaultArg` key
    /// (where `class` is the enclosing specialization owning the instantiated
    /// `UsingShadow`, even when the lookup began inside a nested class;
    /// WP-4537, WP-4657, WP-4659, WP-4767).
    Member {
        /// The class searched, by its first declaration.
        class: DeclId,
    },
}

/// An edge in a namespace lookup path (spec/ast.md §18.16.4, WP-4142, WP-4290).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum QualStep {
    /// Follow this using-directive to its nominated namespace. An unnamed
    /// namespace uses a directive with `DeclFlags::IMPLICIT`.
    Udir(DeclId),
    /// Enter this inline namespace from its enclosing namespace.
    Inline(DeclId),
    /// Enter this transparent anonymous union or nested anonymous record
    /// ([class.union.anon]/1, WP-4290).
    AnonRecord(DeclId),
}

/// A path interned in [`WrittenRefs`]. Resolve it with [`WrittenRefs::qual_steps`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct QualPath(Option<NonZeroU32>);

impl QualPath {
    /// The empty path. A qualified lookup found the name in its own table.
    pub const EMPTY: Self = Self(None);

    fn index(self) -> Option<usize> {
        self.0.map(|n| (n.get() - 1) as usize)
    }

    fn from_index(index: usize) -> Self {
        let n = u32::try_from(index + 1).expect("namespace lookup paths exhausted");
        Self(NonZeroU32::new(n))
    }
}

/// The using-directives through which an [`RouteKind::Ordinary`] route
/// found its declaration, in path order (spec/ast.md §18.16.4, WP-3961):
/// the first directive is active in the scope of the lookup, each later
/// one inhabits the namespace the one before it nominates, and the last
/// nominates the namespace whose lookup table holds `found`.
/// [`WrittenRefs::udir_path`] gives the directives as a slice either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum UdirPath {
    /// One directive nominating the namespace that holds `found` (dumped
    /// `udir=X`).
    One(DeclId),
    /// Two or more directives, interned in the table (dumped
    /// `udir=X>Y>...`).
    Chain(UdirChainId),
}

/// Provenance of the first using-directive path for a written reference
/// (spec/ast.md §18.16.4, WP-4004).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub enum RefUdirPath {
    /// The row has no selected path through a using-directive.
    #[default]
    Absent,
    /// One complete path, in lookup discovery order.
    Complete(UdirPath),
    /// Lookup reached the declaration through a directive, but its full
    /// path could not be verified. No partial path is exposed.
    FailClosed,
}

impl crate::Ast {
    /// The namespace steps by which `route` reached its found declaration.
    pub fn qual_steps(&self, route: &Route) -> &[QualStep] {
        self.written_refs.qual_steps(route)
    }

    /// Indexes declaration identities for route selection in a finished
    /// unit. The same declarations serve after a PCH or image restore.
    pub fn build_route_selection_keys(&mut self) {
        let refs = &self.written_refs;
        if refs.route_items.is_empty() {
            return;
        }
        let recorded =
            refs.extra.iter().filter(|(_, extra)| extra.routes.is_some()).filter_map(|(&id, _)| {
                let r = refs.get(id);
                r.found.or(r.entity)
            });
        let specs =
            refs.specs.iter().filter(|r| r.routes.is_some()).filter_map(|r| r.found.or(r.entity));
        let substs = refs
            .subst
            .rows
            .iter()
            .filter(|r| r.routes.is_some())
            .filter_map(|r| r.found.or(r.entity));
        let mut keys = FxHashMap::default();
        for raw in
            refs.route_items.iter().map(|r| r.found).chain(recorded).chain(specs).chain(substs)
        {
            let d = self.strip_shadow(raw);
            let d = self.indirect_field_leaf(d).unwrap_or(d);
            let template = self
                .described_template(d)
                .or_else(|| self.spec_info(d).map(|(_, info)| info.template));
            let key = self.entity_key(template.unwrap_or(d));
            if raw != key {
                keys.insert(raw, key);
            }
        }
        self.written_refs.route_selection_keys = keys;
    }

    /// The inhabiting scope and nominated namespace of a `QualStep::Udir`.
    /// Transparent contexts are skipped and namespace reopenings use
    /// their primary contexts.
    pub fn using_directive_scopes(&self, dir: DeclId) -> Option<(DeclId, DeclId)> {
        let d = self.decls.get(dir);
        if d.kind() != crate::decl::DeclKind::UsingDirective {
            return None;
        }
        let holder = self.redecl_context(d.ctx()?);
        Some((self.primary_context(holder), self.primary_context(self.using_target(dir)?)))
    }

    /// The first verified using-directive path of a written reference
    /// (WP-4004), starting with the directive active at the lookup site.
    /// An empty slice represents an absent or fail-closed path.
    pub fn udir_path(&self, id: WrittenRefId) -> &[DeclId] {
        self.written_refs.ref_udir_path(id)
    }

    /// The written reference's directive path status. Exhaustive route
    /// enumeration and the first verified path have separate statuses.
    pub fn udir_path_status(&self, id: WrittenRefId) -> RefUdirPath {
        self.written_refs.ref_udir_path_status(id)
    }

    /// The definition-time path of the candidate this specialization selected.
    pub fn spec_udir_path(&self, row: &SpecRef) -> &[DeclId] {
        self.udir_candidate(row.how, row.entity, row.found)
            .map_or(&[], |d| self.written_refs.pattern_udir_path(row.entry, d))
    }

    /// The directive path status of a per-specialization row.
    pub fn spec_udir_path_status(&self, row: &SpecRef) -> RefUdirPath {
        self.udir_candidate(row.how, row.entity, row.found).map_or(RefUdirPath::Absent, |d| {
            self.written_refs.pattern_udir_path_status(row.entry, d)
        })
    }

    /// The definition-time path of the candidate this substitution selected.
    pub fn subst_udir_path(&self, row: &SubstRef) -> &[DeclId] {
        self.udir_candidate(row.how, row.entity, row.found)
            .map_or(&[], |d| self.written_refs.pattern_udir_path(row.entry, d))
    }

    /// The directive path status of a substitution-key row.
    pub fn subst_udir_path_status(&self, row: &SubstRef) -> RefUdirPath {
        self.udir_candidate(row.how, row.entity, row.found).map_or(RefUdirPath::Absent, |d| {
            self.written_refs.pattern_udir_path_status(row.entry, d)
        })
    }

    fn udir_candidate(
        &self,
        how: RefLookup,
        entity: Option<DeclId>,
        found: Option<DeclId>,
    ) -> Option<DeclId> {
        if matches!(how, RefLookup::Unqualified | RefLookup::Both | RefLookup::Qualified) {
            entity.map(|d| self.first(self.strip_shadow(found.unwrap_or(d))))
        } else {
            None
        }
    }
}

/// The id of an interned chain of two or more using-directives (index + 1;
/// spec/ast.md §18.16.4, WP-3961): equal ids hold identical chains.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct UdirChainId(NonZeroU32);

impl UdirChainId {
    /// The chain's index in interning order.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("directive chains exhausted");
        UdirChainId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// An interned directive chain: a span of `udir_chain_items`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) struct UdirChainRec {
    pub(crate) start: u32,
    pub(crate) len: u32,
}

/// Whether a row carries a lookup-route record (spec/ast.md §18.16.1,
/// WP-3959). A route set is present on every row §18.16.1 puts in scope
/// and absent on every other row, so `NotInScope` means "not a lookup of
/// this kind" and never "unknown".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RouteState {
    /// No route set: the row's lookup is not one §18.16.1 covers (a
    /// name qualified by an ordinary class name or a non-call member access).
    NotInScope,
    /// The route set lists every route required for this lookup
    /// ([`ROUTES_COMPLETE`]; empty for a member or built-in winner).
    Complete,
    /// The route set is present but a route could not be computed exactly
    /// (fail-closed, §18.16.4 C5): treat the routes as unknown.
    Incomplete,
}

impl RouteState {
    /// The state of a row whose route-set id is `set`, with `flags` its
    /// record's flags.
    #[inline]
    fn of(set: Option<RouteSetId>, flags: impl FnOnce(RouteSetId) -> u8) -> Self {
        match set {
            None => RouteState::NotInScope,
            Some(s) if flags(s) & ROUTES_COMPLETE != 0 => RouteState::Complete,
            Some(_) => RouteState::Incomplete,
        }
    }
}

/// The id of an interned lookup-route record (index + 1): equal ids hold
/// identical looked-up names, routes, and flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct RouteSetId(NonZeroU32);

impl RouteSetId {
    /// The record's index in interning order.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("route sets exhausted");
        RouteSetId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// An interned lookup-route record: spans into `route_names` and `route_items`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
struct RouteSetRec {
    names_start: u32,
    names_len: u32,
    routes_start: u32,
    routes_len: u32,
    flags: u8,
}

/// The interning key of a lookup-route record.
type RouteSetKey = (u8, Box<[DeclName]>, Box<[Route]>);

/// One element of a dependent entry's found set (spec/ast.md §18.12;
/// 8 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct FoundDecl {
    /// The entity's first declaration: what a using-declaration names,
    /// or a dependent using-declarator's `UnresolvedUsingValue` member.
    pub decl: DeclId,
    /// The declaration lookup actually saw at that point: the
    /// using-shadow when found through a using-declaration, else the
    /// visible redeclaration, matching [`Route::found`] (spec/ast.md
    /// §18.12.3, §18.16.4).
    pub found: DeclId,
}

/// The id of an interned found set (index + 1): equal ids are equal sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct FoundSetId(NonZeroU32);

impl FoundSetId {
    /// The set's index in interning order.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("found sets exhausted");
        FoundSetId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// [`FoundSet::flags`]: argument-dependent lookup at each instantiation
/// adds to the set ([temp.dep.candidate]/1).
pub const FOUND_ADL: u8 = 1;
/// [`FoundSet::flags`]: the class searched has a dependent base and does
/// not declare the name itself, so the instantiation's lookup can find
/// more ([temp.dep.type], [class.member.lookup]/2); or the first name of the
/// member's qualifier is looked up again in the object's class
/// ([basic.lookup.qual.general]/3).
pub const FOUND_DEPENDENT_BASE: u8 = 2;
/// [`FoundSet::flags`]: an element is a dependent using-declarator,
/// whose target exists per specialization only.
pub const FOUND_UNRESOLVED_USING: u8 = 4;
/// [`FoundSet::flags`]: a candidate has no declaration in this translation
/// unit's table and is not listed (an imported set, spec/ast.md §18.13.11).
pub const FOUND_INCOMPLETE_UNMAPPED: u8 = 8;
/// [`FoundSet::flags`]: the resolution's own lookup result did not reach
/// the row; the elements are those of a lookup made for the record, which
/// can miss a candidate or list one the resolution did not have
/// (spec/ast.md §18.13.11).
pub const FOUND_INCOMPLETE_UNRECORDED: u8 = 16;
/// [`FoundSet::flags`]: an argument is a template-id naming functions whose
/// explicit template arguments have associated entities the lookup did not
/// search ([basic.lookup.argdep]/3): kiln and clang leave them out, g++
/// searches them (spec/ast.md §18.13.11).
pub const FOUND_INCOMPLETE_TEMPLATE_ID: u8 = 32;
/// [`FoundSet::flags`]: the walk over the types of the arguments stopped at
/// its depth limit ([`crate::assoc::MAX_ASSOC_DEPTH`]; 32 nested template
/// arguments are whole), so an associated entity can be missing
/// (spec/ast.md §18.13.11).
pub const FOUND_INCOMPLETE_DEPTH: u8 = 64;
/// [`FoundSet::flags`]: the lookup did not search a namespace or class that
/// [basic.lookup.argdep] or another compiler searches for these arguments
/// (the list is spec/ast.md §18.13.11's), as
/// [`FOUND_INCOMPLETE_TEMPLATE_ID`] for a cause other than a template-id.
/// The byte has no free bit after it.
pub const FOUND_INCOMPLETE_UNSEARCHED: u8 = 128;
/// Every cause of an incomplete candidate set.
pub const FOUND_INCOMPLETE: u8 = FOUND_INCOMPLETE_UNMAPPED
    | FOUND_INCOMPLETE_UNRECORDED
    | FOUND_INCOMPLETE_TEMPLATE_ID
    | FOUND_INCOMPLETE_DEPTH
    | FOUND_INCOMPLETE_UNSEARCHED;

/// The found set of a dependent entry (spec/ast.md §18.12): what the
/// lookup at the template definition found, and how an instantiation can
/// leave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundSet<'a> {
    /// The elements, in the order overload resolution enumerates them
    /// (innermost scope first, newest first); clients treat them as a set.
    pub decls: &'a [FoundDecl],
    /// The definition lookup's kind: `Unqualified`, `Qualified` or
    /// `Member` (§18.7.2).
    pub how: RefLookup,
    /// [`FOUND_ADL`], [`FOUND_DEPENDENT_BASE`], [`FOUND_UNRESOLVED_USING`].
    pub flags: u8,
}

impl FoundSet<'_> {
    /// True when every instantiation selects from the set (no flag).
    pub fn is_closed(&self) -> bool {
        self.flags == 0
    }

    /// The definition lookup admits argument-dependent lookup. For a
    /// written call's associated namespace reach, see [`WrittenRef::adl_reach`].
    pub fn adl(&self) -> bool {
        self.flags & FOUND_ADL != 0
    }

    /// True when the class searched has a dependent base that could
    /// supply the name: the class does not declare it itself; or when the
    /// instantiation can search another class (spec/ast.md §18.12.2).
    pub fn dependent_base(&self) -> bool {
        self.flags & FOUND_DEPENDENT_BASE != 0
    }

    /// True when an element is a dependent using-declarator.
    pub fn unresolved_using(&self) -> bool {
        self.flags & FOUND_UNRESOLVED_USING != 0
    }

    /// True when lookup found nothing.
    pub fn is_empty(&self) -> bool {
        self.decls.is_empty()
    }

    /// True when `d` is an element's `decl` or `found`.
    pub fn contains(&self, d: DeclId) -> bool {
        self.decls.iter().any(|e| e.decl == d || e.found == d)
    }
}

/// An interned found set: its run of `found_decls`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
struct FoundSetRec {
    start: u32,
    len: u32,
    how: RefLookup,
    flags: u8,
}

/// The interning key of a found set.
type FoundKey = (RefLookup, u8, Box<[FoundDecl]>);

/// The side row of an entry with more provenance than its `how`
/// (spec/ast.md §18.7.1, §18.16).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
struct RefExtra {
    udir: Option<DeclId>,
    path: RefUdirPath,
    adl: Option<AdlSetId>,
    routes: Option<RouteSetId>,
}

/// One written name (spec/ast.md §18.2; 28 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct WrittenRef {
    /// The name as written: start of its first token to the end of its
    /// last token, in kiln token locations.
    pub range: Span,
    /// The declaration the name denotes after resolution.
    pub entity: Option<DeclId>,
    /// What lookup found, when it differs from `entity`.
    pub found: Option<DeclId>,
    /// The innermost declaration containing the name (§18.3).
    pub enclosing: Option<DeclId>,
    /// The component to the name's left.
    pub qualifier: RefQualifier,
    /// The syntactic role.
    pub role: RefRole,
    /// [`REF_DEPENDENT`], [`REF_UNRESOLVED`], [`REF_MEMBER`],
    /// [`REF_REWRITTEN`], [`REF_REVERSED`], [`REF_GROUP`], [`REF_BUILTIN`],
    /// [`REF_INEXACT`].
    pub flags: u8,
    /// Extra entry flags ([`REF_WOULD_BE_DEPENDENT`], [`REF_PACK_INDEX_QUALIFIER`],
    /// [`REF_DEPENDENT_TYPE_MEMBER`], [`REF_DEPENDENT_CALL`],
    /// [`REF_CALL_HELD`], [`REF_ADL_REACH_MASK`], [`REF_FOLDED_OPERAND`];
    /// spec/ast.md §§18.4, 18.9.1, 18.12.8, 18.19).
    /// Uses the entry's padding byte so `WrittenRef` stays 28 bytes.
    #[snap(with = "pattern_extra_flags")]
    pub extra_flags: u8,
    /// How lookup found the name (§18.7.2).
    pub how: RefLookup,
}

/// How an entry's range breaks the range contract (spec/ast.md §18.2.1,
/// WP-3866), from [`range_fault`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeFault {
    /// An end is the invalid location or a location no buffer or
    /// expansion entry holds.
    Invalid,
    /// `lo` and `hi` are not in one location space (one file range, one
    /// expansion entry), or `hi` is before `lo`.
    NotOrdered,
    /// The range is empty: it covers no character of the name.
    Empty,
    /// The spelling of the range (`spelling_loc` of each end) is not an
    /// ordered range of one file range.
    SpellingNotOrdered,
    /// `editable_file_range` of the spelling gave nothing, an inverted
    /// range, or one that splits a character.
    NotEditable,
}

impl RangeFault {
    /// A short description, for the self-check's error.
    pub fn describe(self) -> &'static str {
        match self {
            RangeFault::Invalid => "an end is an invalid or unknown location",
            RangeFault::NotOrdered => "lo and hi are not ordered in one location space",
            RangeFault::Empty => "the range is empty",
            RangeFault::SpellingNotOrdered => "the spelling of the range is not ordered",
            RangeFault::NotEditable => "the spelling has no editable file range",
        }
    }
}

/// Checks one entry's `range` against the range contract (spec/ast.md
/// §18.2.1): both ends valid, `lo <= hi` in one location space, not
/// empty; and a tooling client's mapping of it, `editable_file_range(
/// Span::new(spelling_loc(lo), spelling_loc(hi)))`, is a non-empty range
/// of one file whose ends are character boundaries. `None` when it
/// holds. O(1) apart from the searches of the location tables.
pub fn range_fault(sm: &SourceManager, range: Span) -> Option<RangeFault> {
    if !range.lo.is_valid() || !range.hi.is_valid() || sm.entry_bounds(range.lo).is_none() {
        return Some(RangeFault::Invalid);
    }
    if sm.same_entry_distance(range.lo, range.hi).is_none() {
        return Some(RangeFault::NotOrdered);
    }
    if range.lo == range.hi {
        return Some(RangeFault::Empty);
    }
    let sp = Span::new(sm.spelling_loc(range.lo), sm.spelling_loc(range.hi));
    if !sp.lo.is_file() || sm.same_entry_distance(sp.lo, sp.hi).is_none() {
        return Some(RangeFault::SpellingNotOrdered);
    }
    let Some((file, b, e)) = sm.editable_file_range(sp) else {
        return Some(RangeFault::NotEditable);
    };
    let text = sm.text(file);
    let whole = b < e && text.is_char_boundary(b as usize) && text.is_char_boundary(e as usize);
    (!whole).then_some(RangeFault::NotEditable)
}

impl WrittenRef {
    /// True when this entry is a template-pattern expression resolved at
    /// definition that would have been dependent had the enclosing template's
    /// arguments been unknown (`[temp.dep.type]/1`, `[temp.dep.expr]/5`;
    /// spec/ast.md §18.9.1, WP-3933).
    #[inline]
    pub const fn would_be_dependent(&self) -> bool {
        self.extra_flags & REF_WOULD_BE_DEPENDENT != 0
    }

    /// Whether this component names the pack in a pack-index qualifier.
    pub const fn is_pack_index_qualifier(&self) -> bool {
        self.extra_flags & REF_PACK_INDEX_QUALIFIER != 0
    }

    /// The kind of deferred lookup known from the pattern. `None` means
    /// this entry carries no such classification.
    pub const fn dependent_lookup_kind(&self) -> Option<DependentLookupKind> {
        if self.extra_flags & REF_DEPENDENT_TYPE_MEMBER != 0 {
            Some(DependentLookupKind::TypeMember)
        } else {
            None
        }
    }

    /// Whether a type that can be mangled holds this dependent call
    /// (spec/ast.md §18.12.8, WP-5114): `None` when the entry is not the
    /// callee name of a dependent call; `Some(false)` when the call is in a
    /// position no mangled type holds (a function body, a default member
    /// initializer); `Some(true)` when it is inside a `decltype`, a template
    /// argument, a noexcept-specifier, a declarator or template head, or a
    /// position not known to be unmangled. A client respells the operands
    /// of the call only on `Some(false)`.
    #[inline]
    pub const fn held_by_mangled_type(&self) -> Option<bool> {
        if self.extra_flags & REF_DEPENDENT_CALL == 0 {
            None
        } else {
            Some(self.extra_flags & REF_CALL_HELD != 0)
        }
    }

    /// The reach of argument-dependent lookup recorded on this dependent
    /// pattern entry. `None` is an unrecorded value (including keys-off);
    /// `Some(AdlReach::None)` records that ADL has no reach.
    pub const fn adl_reach(&self) -> Option<AdlReach> {
        AdlReach::decode(self.extra_flags)
    }

    /// The `how` the entry's other fields imply (spec/ast.md §18.7.5):
    /// `None` without an entity, `Member` after `.`/`->`, `Qualified`
    /// after a qualifier, else `Unqualified`.
    pub fn default_how(&self) -> RefLookup {
        if self.entity.is_none() {
            RefLookup::None
        } else if self.flags & REF_MEMBER != 0 {
            RefLookup::Member
        } else if self.qualifier != RefQualifier::NONE {
            RefLookup::Qualified
        } else {
            RefLookup::Unqualified
        }
    }
}

/// What [`WrittenRefs::begin_unattached`] returns: where the region began.
#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct UnattachedRegion {
    was: Option<u32>,
    entries: u32,
    token_less: u32,
    specs: u32,
    decls: u32,
    lo: Loc,
}

/// The rows and declarations one unattached region made
/// ([`WrittenRefs::unattached`]), as half-open ranges of raw indices.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UnattachedRows {
    /// Of the main table's entries.
    pub entries: (u32, u32),
    /// Of the token-less selections.
    pub token_less: (u32, u32),
    /// Of the per-specialization rows. Dropped text leaves dead rows, so
    /// this range is never cut.
    pub specs: (u32, u32),
    /// Of the declarations made meanwhile. Never cut either: a
    /// specialization stays when the text that made it is parsed again.
    pub decls: (u32, u32),
    /// Where the region's text begins and ends.
    pub text: (Loc, Loc),
}

impl UnattachedRows {
    fn is_empty(&self) -> bool {
        let none = |(lo, hi): (u32, u32)| lo >= hi;
        none(self.entries) && none(self.token_less) && none(self.decls)
    }

    /// Cuts the ranges to what is left at `m`; whether any row is.
    fn truncate(&mut self, m: RefMark) -> bool {
        self.entries.1 = self.entries.1.min(m.entries);
        self.token_less.1 = self.token_less.1.min(m.token_less);
        !self.is_empty()
    }
}

/// A position in the table and the decl arena, for claims and rollback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefMark {
    /// Entries before the mark.
    pub entries: u32,
    /// The number of declarations when the mark was taken: a decl with a
    /// larger index was created after it.
    pub decls: u32,
    /// Token-less selection rows before the mark (§18.15).
    pub token_less: u32,
    /// Judged checks noted before the mark
    /// ([`WrittenRefs::note_judged_check`]).
    pub judged_checks: u32,
}

/// The AST node that causes a token-less selection (spec/ast.md §18.15, WP-3706).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub enum TokenLessCause {
    /// An expression (`ImplicitCastExpr`, `CXXConstructExpr`, `CXXNewExpr`,
    /// `CXXDeleteExpr`, `CoawaitExpr`, `CoyieldExpr`).
    Expr(ExprId),
    /// A statement (`CXXForRangeStmt`, `CoreturnStmt`, `CoroutineBodyStmt`).
    Stmt(StmtId),
    /// A declaration (a structured binding's `DecompositionDecl` `Var`, or a
    /// defaulted comparison function).
    Decl(DeclId),
    /// Imported from a module image whose non-inline function body was not
    /// carried; `loc` still identifies the site.
    None,
}

/// The semantic role of a token-less selection (spec/ast.md §18.15, WP-3706).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
pub enum TokenLessRole {
    /// Range-for `begin` (`v.begin()`, ADL `begin(v)`, or built-in array).
    RangeBegin = 0,
    /// Range-for `end` (`v.end()`, ADL `end(v)`, or built-in array).
    RangeEnd = 1,
    /// Range-for iterator inequality (`__begin != __end`).
    RangeNe = 2,
    /// Range-for iterator advance (`++__begin`).
    RangeInc = 3,
    /// Range-for iterator dereference (`*__begin`).
    RangeDeref = 4,
    /// Structured-binding `std::tuple_size<E>` specialization.
    TupleSize = 5,
    /// Structured-binding `std::tuple_element<I, E>` specialization (`index = I`).
    TupleElement = 6,
    /// Structured-binding `get<I>` (member, ADL, or built-in for array/aggregate; `index = I`).
    Get = 7,
    /// Implicit user-defined conversion function (`operator T`).
    ConversionFunction = 8,
    /// Implicit converting constructor (`S(x)`).
    ConvertingCtor = 9,
    /// Built-in implicit standard conversion (non-trivial value/type conversion).
    BuiltinConversion = 10,
    /// Allocation function (`operator new` / `operator new[]`) for `new` or coroutine frame.
    OperatorNew = 11,
    /// Deallocation function (`operator delete` / `operator delete[]`) for `delete`, placement `new`, or coroutine frame.
    OperatorDelete = 12,
    /// Destructor invoked by `delete` / `delete[]` (or built-in for non-class).
    Destructor = 13,
    /// Coroutine promise `await_transform(e)` on `co_await`.
    AwaitTransform = 14,
    /// Coroutine `operator co_await` (or built-in when none applies).
    OperatorCoAwait = 15,
    /// Coroutine awaiter `await_ready()`.
    AwaitReady = 16,
    /// Coroutine awaiter `await_suspend(h)`.
    AwaitSuspend = 17,
    /// Coroutine awaiter `await_resume()`.
    AwaitResume = 18,
    /// Coroutine promise `get_return_object()`.
    PromiseGetReturnObject = 19,
    /// Coroutine promise `initial_suspend()`.
    PromiseInitialSuspend = 20,
    /// Coroutine promise `final_suspend()`.
    PromiseFinalSuspend = 21,
    /// Coroutine promise `yield_value(e)` on `co_yield`.
    PromiseYieldValue = 22,
    /// Coroutine promise `return_value(e)` on `co_return e`.
    PromiseReturnValue = 23,
    /// Coroutine promise `return_void()` on `co_return;` or fallthrough.
    PromiseReturnVoid = 24,
    /// Coroutine promise `unhandled_exception()`.
    PromiseUnhandledException = 25,
    /// Coroutine promise `get_return_object_on_allocation_failure()`.
    PromiseGetReturnObjectOnAllocFailure = 26,
    /// Defaulted comparison subobject (base or member) or secondary comparison (`index` = subobject index).
    DefaultedCmpMember = 27,
    /// Conditional-operator arm copy/unification conversion (`[expr.cond]/4`, `[expr.cond]/7`; `index` = 0 for true arm, 1 for false arm).
    ConditionalArm = 28,
    /// Declaration initialization, deduction, or completion without a written type specifier (at the declarator-id, `[` of a structured binding, or `:` of a range-for/expansion head).
    DeclInit = 29,
    /// Lambda capture initialization, completion, or closure-field special-member selection (at the capture name or capture-default; `index` = 0-based capture ordinal).
    LambdaCapture = 30,
    /// `decltype(e)::` or splice nested-name-specifier completion (at the `decltype`/`template` keyword).
    DecltypeScope = 31,
    /// `return e;` / `return {...};` copy-initialization, return-type deduction, or completion (at `return`), or GNU statement-expression result copy-initialization.
    ReturnInit = 32,
    /// `sizeof(e)`, `alignof(e)`, `typeid(e)`, or type-query / type-trait operand without a written type ref (at the keyword), or a token that completes a class no type names (`++p`, `p[i]`, `?:`, `switch`; at that token, WP-5819).
    TypeQuery = 33,
    /// `throw e;` exception-object copy-initialization, completion, or destructor check (at `throw`).
    ThrowInit = 34,
    /// Placeholder or type-less `new` (`new auto(e)`, `new decltype(auto)(e)`, `new C auto(e)`, `new decltype(...)(...)`) deduction, completion, or object initialization (at the allocated type specifier).
    NewInit = 35,
    /// Constructor selected at a direct-initialization, direct-list-initialization, mem-initializer, default/value-initialization, or same-class copy-initialization site (at the construct's head; emitted on demand when `-fkiln-written-ref-keys` is enabled and an attempt occurs; WP-5013).
    SelectedCtor = 36,
}

impl TokenLessRole {
    /// Every role, in discriminant order.
    pub const ALL: [TokenLessRole; 37] = [
        TokenLessRole::RangeBegin,
        TokenLessRole::RangeEnd,
        TokenLessRole::RangeNe,
        TokenLessRole::RangeInc,
        TokenLessRole::RangeDeref,
        TokenLessRole::TupleSize,
        TokenLessRole::TupleElement,
        TokenLessRole::Get,
        TokenLessRole::ConversionFunction,
        TokenLessRole::ConvertingCtor,
        TokenLessRole::BuiltinConversion,
        TokenLessRole::OperatorNew,
        TokenLessRole::OperatorDelete,
        TokenLessRole::Destructor,
        TokenLessRole::AwaitTransform,
        TokenLessRole::OperatorCoAwait,
        TokenLessRole::AwaitReady,
        TokenLessRole::AwaitSuspend,
        TokenLessRole::AwaitResume,
        TokenLessRole::PromiseGetReturnObject,
        TokenLessRole::PromiseInitialSuspend,
        TokenLessRole::PromiseFinalSuspend,
        TokenLessRole::PromiseYieldValue,
        TokenLessRole::PromiseReturnValue,
        TokenLessRole::PromiseReturnVoid,
        TokenLessRole::PromiseUnhandledException,
        TokenLessRole::PromiseGetReturnObjectOnAllocFailure,
        TokenLessRole::DefaultedCmpMember,
        TokenLessRole::ConditionalArm,
        TokenLessRole::DeclInit,
        TokenLessRole::LambdaCapture,
        TokenLessRole::DecltypeScope,
        TokenLessRole::ReturnInit,
        TokenLessRole::TypeQuery,
        TokenLessRole::ThrowInit,
        TokenLessRole::NewInit,
        TokenLessRole::SelectedCtor,
    ];

    /// The role whose `as u8` is `b`.
    pub fn from_u8(b: u8) -> Option<TokenLessRole> {
        Self::ALL.get(usize::from(b)).copied()
    }

    /// The role as the dump spells it.
    pub const fn spelling(self) -> &'static str {
        match self {
            TokenLessRole::RangeBegin => "range-begin",
            TokenLessRole::RangeEnd => "range-end",
            TokenLessRole::RangeNe => "range-ne",
            TokenLessRole::RangeInc => "range-inc",
            TokenLessRole::RangeDeref => "range-deref",
            TokenLessRole::TupleSize => "tuple-size",
            TokenLessRole::TupleElement => "tuple-element",
            TokenLessRole::Get => "get",
            TokenLessRole::ConversionFunction => "conversion-function",
            TokenLessRole::ConvertingCtor => "converting-ctor",
            TokenLessRole::BuiltinConversion => "builtin-conversion",
            TokenLessRole::OperatorNew => "operator-new",
            TokenLessRole::OperatorDelete => "operator-delete",
            TokenLessRole::Destructor => "destructor",
            TokenLessRole::AwaitTransform => "await-transform",
            TokenLessRole::OperatorCoAwait => "operator-co-await",
            TokenLessRole::AwaitReady => "await-ready",
            TokenLessRole::AwaitSuspend => "await-suspend",
            TokenLessRole::AwaitResume => "await-resume",
            TokenLessRole::PromiseGetReturnObject => "promise-get-return-object",
            TokenLessRole::PromiseInitialSuspend => "promise-initial-suspend",
            TokenLessRole::PromiseFinalSuspend => "promise-final-suspend",
            TokenLessRole::PromiseYieldValue => "promise-yield-value",
            TokenLessRole::PromiseReturnValue => "promise-return-value",
            TokenLessRole::PromiseReturnVoid => "promise-return-void",
            TokenLessRole::PromiseUnhandledException => "promise-unhandled-exception",
            TokenLessRole::PromiseGetReturnObjectOnAllocFailure => {
                "promise-get-return-object-on-alloc-failure"
            }
            TokenLessRole::DefaultedCmpMember => "defaulted-cmp-member",
            TokenLessRole::ConditionalArm => "conditional-arm",
            TokenLessRole::DeclInit => "decl-init",
            TokenLessRole::LambdaCapture => "lambda-capture",
            TokenLessRole::DecltypeScope => "decltype-scope",
            TokenLessRole::ReturnInit => "return-init",
            TokenLessRole::TypeQuery => "type-query",
            TokenLessRole::ThrowInit => "throw-init",
            TokenLessRole::NewInit => "new-init",
            TokenLessRole::SelectedCtor => "selected-ctor",
        }
    }

    /// True for roles that carry a meaningful 0-based ordinal in `index`.
    pub const fn is_indexed(self) -> bool {
        matches!(
            self,
            TokenLessRole::TupleElement
                | TokenLessRole::Get
                | TokenLessRole::DefaultedCmpMember
                | TokenLessRole::ConditionalArm
                | TokenLessRole::LambdaCapture
        )
    }
}

/// The id of a token-less selection row (index + 1; spec/ast.md §18.15).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct TokenLessId(NonZeroU32);

impl TokenLessId {
    /// The entry's index in recording order.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("token-less selection table exhausted");
        TokenLessId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// [`TokenLessSelection::flags`]: a pattern-level row for a dependent
/// construct (e.g., a dependent `CXXForRangeStmt`'s five implicit calls),
/// recording definition-context lookup routes prior to instantiation
/// (spec/ast.md §18.15.2, WP-4786).
pub const TOKEN_LESS_DEPENDENT: u8 = 0x04;

/// [`TokenLessSelection::flags`]: a dropped entry (SFINAE rollback); never
/// seen through the read API.
pub const TOKEN_LESS_DEAD: u8 = 0x80;

/// Known deliberate divergence between Kiln and Clang on a construct in the
/// translation unit (spec/ast.md §18.15.6, WP-3824 / WP-4786).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
pub enum KnownDivergenceKind {
    /// A dependent range-for statement resolved `!=`, `++`, or `*` via
    /// definition-context ordinary lookup (`[stmt.ranged]/1`,
    /// `[over.match.oper]/3.2`, `[temp.dep.candidate]`) to a declaration that
    /// Clang 19/22's instantiation-scope lookup cannot see (matching GCC).
    RangeForDefinitionLookup = 0,
}

impl KnownDivergenceKind {
    /// Human-readable spelling for dumps and diagnostics.
    pub const fn spelling(self) -> &'static str {
        match self {
            KnownDivergenceKind::RangeForDefinitionLookup => "range-for-definition-lookup",
        }
    }

    /// Decodes a `u8` tag carried in a module image.
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(KnownDivergenceKind::RangeForDefinitionLookup),
            _ => None,
        }
    }
}

/// One recorded unit-level known Clang divergence (spec/ast.md §18.15.6,
/// WP-3824 / WP-4786).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct KnownDivergence {
    /// Which deliberate divergence occurred.
    pub kind: KnownDivergenceKind,
    /// Source location of the pattern construct.
    pub loc: Loc,
    /// The pattern declaration selected by Kiln's lookup, if any.
    pub entity: Option<DeclId>,
}

/// One token-less selection (spec/ast.md §18.15, WP-3706; 48 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct TokenLessSelection {
    /// The AST node that caused the selection.
    pub cause: TokenLessCause,
    /// Source location of the causing construct.
    pub loc: Loc,
    /// The declaration that holds the implicit use, by the rule of an
    /// entry's `enclosing` (§18.3, WP-3957): the defaulted comparison, the
    /// decomposition declaration, else the innermost function, variable,
    /// class or namespace whose text holds the causing construct (narrowed
    /// by the same claims). `None` only where an entry would have none
    /// either (§18.15.1).
    pub holder: Option<DeclId>,
    /// The specialization whose instantiation made this selection, or `None`
    /// for non-dependent code (including non-dependent selections inside a
    /// template definition).
    pub spec: Option<DeclId>,
    /// The selected declaration (a specialization where one is selected), or
    /// `None` when a built-in operation was selected.
    pub entity: Option<DeclId>,
    /// What lookup found when it differs from `entity` (the template of a
    /// specialization, or a using-shadow).
    pub found: Option<DeclId>,
    /// The using-directive ordinary lookup found `entity` (or `found`)
    /// through, if any (§18.7.3).
    pub udir: Option<DeclId>,
    /// The associated ADL set when argument-dependent lookup ran (§18.7.4).
    pub adl: Option<AdlSetId>,
    /// The interned lookup names and routes of the selected function (§18.16).
    pub routes: Option<RouteSetId>,
    /// 0-based ordinal for repeated roles (`I` of `TupleElement`/`Get`,
    /// subobject ordinal of `DefaultedCmpMember`), else 0.
    pub index: u32,
    /// The semantic role.
    pub role: TokenLessRole,
    /// How lookup found `entity` (§18.7.2).
    pub how: RefLookup,
    /// [`REF_REWRITTEN`], [`REF_REVERSED`], [`TOKEN_LESS_DEPENDENT`],
    /// [`TOKEN_LESS_DEAD`].
    pub flags: u8,
}

impl TokenLessSelection {
    /// True when this row is a pattern-level row for a dependent construct
    /// ([`TOKEN_LESS_DEPENDENT`]).
    #[inline]
    pub const fn is_dependent(&self) -> bool {
        self.flags & TOKEN_LESS_DEPENDENT != 0
    }

    /// The `index` of the `type-query` row a failed deduction keeps for
    /// the non-member operator lookups of trait `t` (`None`:
    /// `__builtin_invoke`) that it ran (spec/ast.md §18.16.7, WP-5437):
    /// one more than the trait's code, or 256. A trait row that cannot be
    /// made at its keyword has it too. Every other `type-query` row has
    /// index 0 and its keyword at its position.
    #[must_use]
    pub const fn kept_type_query_index(t: Option<crate::expr::TypeTrait>) -> u32 {
        match t {
            Some(t) => 1 + t as u32,
            None => 256,
        }
    }

    /// The keyword of a `type-query` row a failed deduction kept, whose
    /// position is the call that ran the deduction, else the place that
    /// holds it, else none ([`Self::kept_type_query_index`]); `None` for
    /// any other row.
    #[must_use]
    pub fn kept_type_query_keyword(&self) -> Option<&'static str> {
        if self.role != TokenLessRole::TypeQuery || self.index == 0 {
            return None;
        }
        if self.index == 256 {
            return Some("__builtin_invoke");
        }
        let code = u8::try_from(self.index - 1).ok()?;
        crate::expr::TypeTrait::from_u8(code).map(crate::expr::TypeTrait::spelling)
    }
}

/// A rebuilt overload set whose resolution's rows are collected after
/// nested work ([`WrittenRefs::watch_spec_last`], WP-3959).
#[derive(Clone, Copy, Debug)]
struct SpecWatch {
    set: ExprId,
    spec: Option<SpecRefId>,
    key: Option<(ScopeRef, u32)>,
}

type SpecOccurrenceIndex = FxHashMap<(WrittenRefId, DeclId), Vec<SpecRefId>>;

/// What [`WrittenRefs::leave_quiet`] restores (§18.19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "a quiet window is closed with `leave_quiet`"]
pub struct QuietWindow {
    on: bool,
    nodes: bool,
    counted: bool,
}

/// Recording state used by selection coverage (§18.19).
#[derive(Clone, Debug, Default)]
struct SelectionCoverageState {
    /// Depth of the quiet windows that switched a recording table off for
    /// a comparison, probe or replay (§18.19): see
    /// [`WrittenRefs::enter_quiet`].
    quiet_depth: u32,
    /// The instantiations and cache fills made inside a quiet window of a
    /// recording table (§18.19 `SuspendedInstantiation`). Carried by
    /// snapshots and module images and added.
    suspended_instantiations: u32,
    /// The unit had an error (§18.19 `UnitErrors`): set when it is
    /// finished. Never carried: a prefix or image is made without errors.
    unit_errors: bool,
    /// Entry index runs `[lo, hi)` imported from module declaration images
    /// (§18.19 `ModuleImagePattern`). Carried by PCH snapshots.
    image_entries: Vec<(u32, u32)>,
    /// Parsed template argument lists `(head token, lo, hi)` with `lo < hi`
    /// (§18.19 "Argument-list spans"). Carried by snapshots and module images.
    arg_lists: Vec<(Loc, u32, u32)>,
    /// Verifier-only angle-bracket bounds `(l, r, lo, hi)` for
    /// `KILN_VERIFY_WRITTEN_REFS` (§18.19 "Verify"). Never carried.
    arg_list_angles: Option<Vec<(Loc, Loc, u32, u32)>>,
}

/// The table (spec/ast.md §18). Transient in snapshots (§17).
/// Whether a unit's parse asked for its namespace layout (WP-5457).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NsLayoutChoice {
    /// Asked for, or never decided (the default).
    #[default]
    Asked,
    /// Declined: `ParseOptions::ns_layout` off.
    Declined,
}

#[derive(Clone, Debug, Default)]
pub struct WrittenRefs {
    on: bool,
    /// Pattern nodes are not remembered: names parsed for the table
    /// alone, in no body and never instantiated (thread-safety attribute
    /// arguments, spec/ast.md §18.8).
    no_nodes: bool,
    /// The first entry of an argument whose names no instantiation
    /// rebuilds (`preferred_type`, spec/ast.md §18.8): it and later ones
    /// get no pattern node, while an instantiation the argument starts
    /// records as usual ([`Self::begin_unattached`]).
    unattached_from: Option<u32>,
    /// The rows of the ended regions ([`Self::unattached`]): never stored,
    /// as only the writer of the unit's own image reads them.
    unattached: Vec<UnattachedRows>,
    selection: SelectionCoverageState,
    instantiation: selcov::instantiation::InstantiationRecord,
    /// The dump prefixes each line with the raw location of the name's
    /// start (`#<raw> `): the developer switch `KILN_WREF_RAW`, which the
    /// driver reads from the run's environment (spec/driver.md
    /// "Front-end library entry"). Never carried.
    raw_dump: bool,
    entries: Vec<WrittenRef>,
    /// Monotone generation bumped whenever `truncate` drops entries from
    /// `entries` (transient, never serialized). Lets external incremental
    /// indices detect truncate-then-grow rollbacks even when `entries.len()`
    /// grows back past their cursor.
    entries_truncation_gen: u64,
    /// Declarative names' written declarations, or the specialization an
    /// explicit instantiation targets. Independent of lexical claims.
    declared: HashMap<WrittenRefId, DeclId>,
    /// Upper bound for the linked declaration indices. A rollback can drop
    /// an owner without dropping the entry whose link was patched.
    declared_max_owner: u32,
    /// Entries of overloaded names awaiting overload resolution, by the
    /// overload set's expression.
    pending: HashMap<ExprId, WrittenRefId>,
    /// The side rows (§18.7.1): the using-directive and the
    /// argument-dependent set of the entries that have one.
    extra: HashMap<WrittenRefId, RefExtra>,
    /// The interned argument-dependent sets, by `AdlSetId` index.
    adl_sets: Vec<AdlSet>,
    adl_index: HashMap<AdlSet, AdlSetId>,
    /// The interned lookup-route records (§18.16, WP-3885), by `RouteSetId`
    /// index: runs of `route_names` and `route_items`.
    route_sets: Vec<RouteSetRec>,
    route_names: Vec<DeclName>,
    route_items: Vec<Route>,
    /// Fast-path intern tables for the common single-name route sets (1 route
    /// or 0 routes), avoiding `Box<[_]>` key allocations on lookup and insert
    /// (transient, rebuilt on restore).
    single_route_index: FxHashMap<(u8, DeclName, Route), RouteSetId>,
    empty_route_index: FxHashMap<(u8, DeclName), RouteSetId>,
    route_index: HashMap<RouteSetKey, RouteSetId>,
    /// Selection keys that differ from their raw declaration. Rebuilt from
    /// the declaration arena when the translation unit is finished.
    route_selection_keys: FxHashMap<DeclId, DeclId>,
    /// The interned using-directive chains of `Ordinary` routes (§18.16.4,
    /// WP-3961), by `UdirChainId` index: runs of `udir_chain_items`.
    udir_chains: Vec<UdirChainRec>,
    udir_chain_items: Vec<DeclId>,
    udir_chain_index: HashMap<Box<[DeclId]>, UdirChainId>,
    /// Interned namespace paths, in route order (WP-4142).
    qual_paths: Vec<Box<[QualStep]>>,
    qual_path_index: FxHashMap<Box<[QualStep]>, QualPath>,
    /// Definition-time ordinary lookup routes of dependent pattern entries,
    /// keyed by `(entry, candidate_first_decl)` (§18.16, WP-3885).
    spec_ord_routes: HashMap<(WrittenRefId, DeclId), RouteSetId>,
    /// The candidate routes through using-directives of the ordinary lookup
    /// of a non-dependent call, operator or literal operator entry
    /// (§18.16.7, WP-5417).
    udir_candidates: HashMap<WrittenRefId, RouteSetId>,
    /// The same for a token-less operator selection (§18.16.7, WP-5417).
    token_less_udir_candidates: HashMap<TokenLessId, RouteSetId>,
    /// The definition-only routes of member-access qualifier components
    /// (§18.16.9, WP-5764), apart from every proven route.
    def_only: def_only::DefOnlyTable,
    /// The using-directive in namespace `.0` that nominates `.1`, once
    /// looked up (§18.7.3).
    udir_cache: HashMap<(DeclId, DeclId), Option<DeclId>>,
    /// The entries of field designators, by the name's location: sema
    /// patches them when it finds the member (§18.4, stage 3).
    designators: HashMap<Loc, WrittenRefId>,
    /// What the explicit instantiation whose declarator-id is at the
    /// location names (a template or a member of a class template
    /// specialization): sema finds it, the parser records the name
    /// after (§18.4, stage 3).
    inst_target: Option<(Loc, DeclId)>,
    /// Stage 4 (§18.9): the per-specialization entries, in recording
    /// order (a dropped one is marked [`SPEC_DEAD`]).
    specs: Vec<SpecRef>,
    /// The pattern node of each dependent entry, for the substituter to
    /// find the entry from the node it rebuilds (§18.9.4).
    spec_nodes: FxHashMap<PatternNode, WrittenRefId>,
    /// The using-directive through which ordinary lookup at a dependent
    /// entry's definition found a declaration (the entry, the
    /// declaration's first declaration), for the rows of the
    /// specializations that select it (§18.9.1).
    spec_udirs: HashMap<(WrittenRefId, DeclId), DeclId>,
    /// The first complete path, or fail-closed state, for each nominated
    /// dependent candidate. Specialization and substitution rows select it
    /// with the same key as `spec_udirs` (WP-4004).
    pattern_udir_paths: HashMap<(WrittenRefId, DeclId), RefUdirPath>,
    /// The found set of each dependent entry whose definition lookup ran
    /// (§18.12), by entry: sorted by construction (the row is made with
    /// its entry).
    found_rows: Vec<(WrittenRefId, FoundSetId)>,
    /// The interned found sets, by `FoundSetId` index: runs of
    /// `found_decls`.
    found_sets: Vec<FoundSetRec>,
    found_decls: Vec<FoundDecl>,
    /// The found sets by content (rebuilt after a restore).
    found_index: HashMap<FoundKey, FoundSetId>,
    /// Rebuilt overload sets awaiting overload resolution in an
    /// instantiation: their pattern entry and specialization.
    spec_pending: HashMap<ExprId, (WrittenRefId, PendingSpec)>,
    /// The live per-specialization entries by content, so one resolution
    /// is kept once (§18.9.1).
    spec_seen: HashMap<SpecRef, u32>,
    /// Rows by written occurrence and specialization, built on the first
    /// lookup. This index is not carried in snapshots or declaration images.
    spec_occurrences: Option<SpecOccurrenceIndex>,
    /// The per-specialization entry the last overload-resolution patch
    /// made, with the overload set it resolved.
    spec_last: Option<(ExprId, SpecRefId)>,
    /// The rebuilt overload sets of instantiated calls whose rows are
    /// collected only after the call is built (innermost last), each with
    /// the per-specialization and keyed rows its resolution made: building
    /// the winner's reference can instantiate a constexpr definition whose
    /// own resolutions overwrite `spec_last` and the keyed `last` (§18.9.4,
    /// WP-3959). Transient, as `spec_last`.
    spec_watch: Vec<SpecWatch>,
    /// The specialization the frames below depth `.0` stand for while a
    /// function template specialization's signature is substituted
    /// (§18.9.2): its declaration exists before its frame's entity says.
    spec_key: Option<(u32, DeclId)>,
    /// The naming class ([class.access.base]/5) of the most recent
    /// non-overloaded member or qualified-member expression built while
    /// pattern nodes are recorded, keyed by the built expression
    /// (transient, never carried). Overwriting an unconsumed entry is
    /// expected because non-dependent and sema-synthesized member accesses
    /// have no `PatternNode::Expr`; [`take_last_naming`](Self::take_last_naming)
    /// matches `ExprId` and clears the slot so a stale value never attaches
    /// to another expression.
    last_naming: Option<(ExprId, DeclId)>,
    /// The unusable declaration lookup found for the most recent failed
    /// member expression built while pattern nodes are recorded, keyed by
    /// the recovery expression (transient, never carried; WP-4704).
    last_found: Option<(ExprId, DeclId)>,
    /// Stage 5 (§18.10): the sources whose names this table has no
    /// entries for although it is on.
    unrecorded: Vec<Unrecorded>,
    /// The per-specialization rows a recording site could not place
    /// (spec/ast.md §18.9.4 "Misses"), each kept once, in recording order.
    spec_misses: Vec<SpecMiss>,
    /// The index of [`Self::spec_misses`], mapping `(spec, at)` to its slot so
    /// duplicate misses at the same `(spec, at)` merge to the strongest
    /// [`SpecMissFrame`] (never downgrading `Instantiation`; WP-4788).
    spec_miss_seen: HashMap<(DeclId, Loc), usize>,
    /// Owners in [`Self::spec_misses`], indexed for cached substitutions.
    spec_miss_owners: HashSet<DeclId>,
    /// The leading `::` and `~` tokens of the entries that have one, by
    /// entry (§18.11.2).
    leads: Vec<RefLead>,
    /// Companion destructor `Type` rows linked to their primary destructor
    /// `Member`/`Expr` rows: `(companion, primary)` pairs, strictly sorted by
    /// `companion` with `primary < companion` and strictly ascending `primary`
    /// (spec/ast.md §18.4, WP-4721). Empty (0 bytes) when recording is off or
    /// no class destructor call has a companion type row.
    dtor_companions: Vec<(WrittenRefId, WrittenRefId)>,
    /// The `Type` rows without a route set that name the tag of an
    /// elaborated-type-specifier, ascending (§18.16.1, WP-5689).
    elaborated_tags: Vec<WrittenRefId>,
    /// The written qualifier and destroyed type's name of each qualified
    /// `CXXPseudoDestructorExpr`, strictly sorted by expression (§18.11.1,
    /// WP-5579): empty, and never allocated, when off.
    pseudo_dtors: pseudo_dtor::PseudoDtorTable,
    /// The entries that name the operand of a `^^` ([`Self::is_reflect_operand`],
    /// spec/ast.md §18.4.1, WP-5560), strictly ascending. Empty (0 bytes)
    /// when recording is off or the unit has no `^^`.
    reflect_operands: Vec<WrittenRefId>,
    /// The location of every leading `::` handed out as a link
    /// ([`global_link`](Self::global_link)): scratch of the parse, never
    /// carried (no link outlives the name it qualifies).
    colons: Vec<Loc>,
    /// Namespace splice targets keyed by their parse-time specifier link.
    specifier_namespaces: FxHashMap<usize, DeclId>,
    /// Class scopes of type-valued specifiers, keyed by parse-time links.
    /// The finished route carries the class.
    specifier_classes: FxHashMap<usize, DeclId>,
    /// The parse-time links proven to denote dependent types. A generic
    /// dependent splice may denote a namespace and does not establish this.
    dependent_type_qualifiers: FxHashSet<RefQualifier>,
    /// The declarator groups whose shared names have entries with
    /// [`REF_GROUP`] (§18.3.1), sorted by their first declaration: runs
    /// of `group_decls`.
    groups: Vec<DeclGroupRec>,
    group_decls: Vec<DeclId>,
    /// The substitution keys and their rows (§18.14): empty, and never
    /// allocated, unless `-fkiln-written-ref-keys` is on.
    subst: SubstTable,
    /// Per-written template-id recognition records (§18.18): empty, and never
    /// allocated, unless `-fkiln-written-ref-keys` is on.
    template_ids: template_id::TemplateIdTable,
    /// What each class or alias template-id row formed (§18.12.10 (b),
    /// WP-5450): empty, and never allocated, when off.
    formed: formed::FormedTable,
    /// The ordinary candidates of resolved calls and operators
    /// (§18.13.11, WP-5763).
    candidates: candidates::CandidateTable,
    /// Token-less selections (§18.15, WP-3706): compiler-initiated lookups
    /// and calls with no written token of their own. Empty when off.
    token_less: Vec<TokenLessSelection>,
    /// Live token-less selections by content, so duplicates are kept once.
    token_less_seen: HashMap<TokenLessSelection, u32>,
    /// Live token-less selections indexed by `(spec, loc, role, index, entity)`
    /// with live-row reference counts for O(1) incremental maintenance on
    /// push, rollback, truncate, and rekey, and O(1) pattern/enclosing-spec
    /// deduplication without colliding on distinct entities at the same source
    /// location. Rebuilt on restore.
    token_less_pattern: FxHashMap<TokenLessKey, u32>,
    /// Live token-less row indices indexed by non-`None` cause, in ascending
    /// index order, for O(1) `replace_token_less_cause` without scanning dead
    /// or unrelated rows. Rebuilt on restore.
    token_less_by_cause: FxHashMap<TokenLessCause, CauseIndices>,
    /// The token-less rows whose holder was fixed when recorded
    /// ([`Self::pin_token_less_since`]), ascending: claims skip them.
    /// Parse-time only (no claim crosses a snapshot), so not carried.
    token_less_pinned: Vec<u32>,
    /// Definition-context ordinary lookup routes of dependent range-for
    /// statements, keyed by `(pattern_stmt, candidate_first_decl)`
    /// (§18.15.2, WP-4786). Empty when recording is off.
    stmt_ord_routes: HashMap<(StmtId, DeclId), RouteSetId>,
    /// Using-directive through which definition-context ordinary lookup found
    /// a candidate for a dependent range-for statement, keyed by
    /// `(pattern_stmt, candidate_first_decl)` (§18.15.2, WP-4786).
    stmt_udirs: HashMap<(StmtId, DeclId), DeclId>,
    /// Maps a still-dependent rebuilt `CXXForRangeStmt` (e.g., inside a
    /// nested template or generic lambda) back to its root pattern
    /// `CXXForRangeStmt` (§18.15.2, WP-4786).
    stmt_pattern_origins: HashMap<StmtId, StmtId>,
    /// Opt-in unit-level list of known deliberate divergences from Clang
    /// (§18.15.6, WP-3824 / WP-4786), deduplicated in recording order.
    known_divergences: Vec<KnownDivergence>,
    /// Deduplication index for [`Self::known_divergences`]. Rebuilt on restore.
    known_divergence_seen: FxHashSet<KnownDivergence>,
    /// Contiguous ranges of `entries` belonging to friend template-heads
    /// (`(head, start, len)`, sorted by `TemplateParamListId`; spec/ast.md
    /// §23.4, §18; WP-3782). Empty (0 bytes) when recording is off or no
    /// friend template-head was recorded.
    friend_head_refs: Vec<(TemplateParamListId, u32, u32)>,
    /// Canonical text-owning declarations for function-prototype `ParmVar`s
    /// (`(param, owner)`, strictly sorted by `param`; spec/ast.md §18.3.2,
    /// WP-4702). Every key is a function-prototype `ParmVar` and every value
    /// is a non-`ParmVar`, non-scope declaration whose source text holds the
    /// prototype. Empty (0 bytes) when recording is off or no claimed
    /// prototype parameter was recorded.
    proto_param_owners: Vec<(DeclId, DeclId)>,
    /// Specialization row owners (`(param, owner)`, strictly sorted by `param`)
    /// recorded when instantiating a member template's dependent NTTP default
    /// expression (`spec/ast.md` §18.11.1, §18.16, WP-5037). Each key is an
    /// instantiated `NonTypeTemplateParm` whose default was deferred under
    /// `owner` (`written_spec_row()` at instantiation time). Carried in PCH
    /// snapshots (and recorded live when BMI `image_complete_spec` instantiates
    /// a specialization) so re-arming uses the exact same owner as textual
    /// instantiation without a second structural walk.
    member_default_spec_owners: Vec<(DeclId, DeclId)>,
    /// Unclaimed function-prototype `ParmVar`s recorded while inside a
    /// non-owning lexical scope (`TranslationUnit`, `Namespace`,
    /// `LinkageSpec`, `Export`), strictly sorted by `DeclId`. Parse-time
    /// only; never published or carried until claimed by a real declaration.
    pending_proto_params: Vec<DeclId>,
    /// The operator name searches of the `operator` rows (§18.13.10,
    /// WP-3849): interned records and the rows that have one. Empty when
    /// off.
    search: search::SearchTable,
    /// The using-directive and namespace-alias entries a namespace-lookup
    /// view reads written names from (spec/ast.md §4.3.1), built on the
    /// first view's first use and shared by every later query; a view
    /// checks each entry it takes from it, and builds its own when the
    /// table has grown since. Never carried.
    pub(crate) ns_index: std::sync::OnceLock<crate::ns_lookup::RefIndex>,
    /// The `UsingDirective` entries in table order, with the table's length
    /// when they were collected: collected on the first use by a split
    /// projection's directive check (WP-5136). Never carried.
    udir_rows: std::sync::OnceLock<(usize, Vec<WrittenRefId>)>,
    /// The `NamespaceAlias` entries in table order, with the table's length
    /// when they were collected: collected on the first use by a split
    /// projection's alias check. Never carried.
    ns_alias_rows: std::sync::OnceLock<(usize, Vec<WrittenRefId>)>,
    /// Source evidence for namespace views. Never carried.
    pub(crate) ns_layout: Option<Box<NsLayout>>,
    /// The unit's parse declined the namespace layout
    /// (`ParseOptions::ns_layout` off, WP-5457): every namespace view
    /// refuses with `NsViewError::LayoutNotRecorded`. Never carried: a
    /// consumer of a snapshot or an image sets it from its own options.
    ns_layout_choice: NsLayoutChoice,
    /// The lookup-time marks and the directive index (§18.17, WP-3918):
    /// empty, and never allocated, unless `-fkiln-written-ref-marks` is on.
    marks: marks::MarkTable,
    /// Entries (or template-pattern entries) whose unqualified implicit-`this`
    /// overloaded member call failed overload resolution (spec/ast.md §18.16.1,
    /// WP-4730). Parse-time / verify-only; never carried in snapshots or
    /// module images.
    failed_unqual_member_calls: FxHashSet<WrittenRefId>,
}

/// Dedup index key `(spec, loc, role, index, entity)` for live token-less
/// selections (§18.15.3).
pub(crate) type TokenLessKey = (Option<DeclId>, Loc, TokenLessRole, u32, Option<DeclId>);

/// Live row index(es) for one non-`None` [`TokenLessCause`], stored inline
/// for the common single-row case (no per-cause `Vec` allocation).
#[derive(Clone, Debug)]
pub(crate) enum CauseIndices {
    One(u32),
    Many(Vec<u32>),
}

/// Inline single-item or heap-backed list of unique ids, avoiding per-entry
/// `Vec` allocations for the common single-link case while returning `&[T]`
/// in O(1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SmallIds<T> {
    One(T),
    Many(Vec<T>),
}

impl<T: Copy + Eq> SmallIds<T> {
    #[inline]
    pub(crate) fn as_slice(&self) -> &[T] {
        match self {
            Self::One(x) => std::slice::from_ref(x),
            Self::Many(v) => v.as_slice(),
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::One(_) => 1,
            Self::Many(v) => v.len(),
        }
    }

    #[inline]
    pub(crate) fn push_unchecked(&mut self, item: T) {
        match self {
            Self::One(x) => {
                let prev = *x;
                *self = Self::Many(vec![prev, item]);
            }
            Self::Many(v) => v.push(item),
        }
    }

    /// Removes `item`. Returns `true` when the container becomes empty.
    #[inline]
    pub(crate) fn remove_item(&mut self, item: T) -> bool {
        match self {
            Self::One(x) => *x == item,
            Self::Many(v) => {
                if let Some(pos) = v.iter().position(|&x| x == item) {
                    v.remove(pos);
                }
                match v.len() {
                    0 => true,
                    1 => {
                        let only = v[0];
                        *self = Self::One(only);
                        false
                    }
                    _ => false,
                }
            }
        }
    }
}

/// The keyed table of spec/ast.md §18.14, part of [`WrittenRefs`].
#[derive(Clone, Debug, Default)]
struct SubstTable {
    /// The named roots of the discarded-only marks (§18.14.14, WP-5127),
    /// set once at the end of the unit; empty before.
    discard_trials: Vec<DiscardTrial>,
    /// `(key, root)` for every named root of a marked key, sorted.
    discard_marks: Vec<(SubstKeyId, DiscardTrialId)>,
    /// `(key, n)` for a marked key with `n` roots beyond the named ones,
    /// sorted by key.
    discard_more: Vec<(SubstKeyId, u32)>,
    /// Roots dropped, with the marks of every key they root, because
    /// their place never resolved (fail closed).
    discard_unplaced: u32,
    /// The lowest key index and the table position a rollback dropped
    /// since the use graph last read it (§18.14.14: the graph forgets by
    /// going live).
    discard_rollback: Option<(u32, RefMark)>,
    /// The sub-switch (`-fkiln-written-ref-keys`); effective only while
    /// the table is on.
    on: bool,
    /// The dump prints each key's spelling lines (§18.14.13,
    /// `-fkiln-dump-written-ref-spellings`). Never carried.
    spelling_dump: bool,
    /// Print each skipping key's files and namespaces.
    entity_dump: bool,
    /// Bumped whenever a committed key's account grows or a key gains an
    /// attempt edge: a memo of certification verdicts
    /// ([`WrittenRefs::subst_certified`]) taken at another epoch is stale.
    account_epoch: u32,
    /// The committed keys, in commit order; each names a run of `rows`.
    keys: Vec<SubstKey>,
    /// The keyed rows, one contiguous run per key.
    rows: Vec<SubstRef>,
    /// Per key (parallel to `keys`), its root: start and length in
    /// `root_slots` (§18.14.10).
    root_spans: Vec<(u32, u32)>,
    /// The roots' slots, one contiguous run per key.
    root_slots: Vec<RootSlot>,
    /// Per key (parallel to `keys`), its explicit delegations: start and
    /// length in `delegations` (§18.14, WP-4245 D1a).
    delegation_spans: Vec<(u32, u32)>,
    /// Explicit delegation records naming sub-substitutions run by keys.
    delegations: Vec<SubstDelegation>,
    /// Per-delegation role (parallel to `delegations`; §18.14.12, WP-5479).
    delegation_roles: Vec<DelegationRole>,
    /// Per written declaration (first declaration or redeclaration; for
    /// `DefaultArg`, the template parameter), its run of [`RegionSpan`]s
    /// in `region_spans`. Presence in this map means the declaration's
    /// region was recorded (even if its spans hold zero dependent entries).
    regions: HashMap<DeclId, (u32, u16)>,
    /// Contiguous runs of parse-time entry-id spans for template patterns.
    region_spans: Vec<RegionSpan>,
    /// Per instantiated member partial specialization `M`, its run of
    /// [`OuterBoundEntry`] records in `outer_bound_entries` naming each
    /// region entry bound by an enclosing class specialization and that
    /// specialization's `DeclId` (§18.14, WP-4245 D7).
    outer_bound: HashMap<DeclId, (u32, u32)>,
    /// Sorted, deduplicated `(entry, enclosing_spec)` pairs for member
    /// partial specializations.
    outer_bound_entries: Vec<OuterBoundEntry>,
    /// Sparse map for keys whose matched written/member declaration differs
    /// from `key.template` (e.g. a redeclaration of a partial specialization).
    key_region_decl: HashMap<SubstKeyId, DeclId>,
    /// The completed constraint checks that were found to select nothing
    /// without a token, and whose answer no key of this table has (§18.14.4,
    /// WP-6214): those that gave no key because they were trivial, and those
    /// whose key an imported image could not carry. The entity's first
    /// declaration and the canonical arguments, with the check's place in
    /// the order they were noted in. Later declarations do not change the
    /// answer. Being here does not make a check trivial: its region decides
    /// that first. Carried in snapshots and declaration images; never dumped.
    judged_checks: FxHashMap<(DeclId, ArgListId), u32>,
    /// Sparse spelling records of the keys whose opening site converted a
    /// template-id (§18.14.13, WP-5118). Empty when keys are off.
    key_spelling: FxHashMap<SubstKeyId, KeySpelling>,
    /// Sparse count of foreign rows (outside region spans, not `expanded`)
    /// per key, stored only when non-zero.
    key_foreign: HashMap<SubstKeyId, u16>,
    /// Sparse count of key-scoped misses per key, stored only when non-zero.
    key_misses: HashMap<SubstKeyId, u16>,
    /// Failure points, present only on failed keys.
    key_failures: HashMap<SubstKeyId, SubstFail>,
    /// Keys for which runs of the same identity disagreed.
    key_diverged: HashSet<SubstKeyId>,
    /// Number of entries skipped after failure at the end of a not-reached run.
    key_after_failure: HashMap<SubstKeyId, u32>,
    /// Sparse runs of region entries positively marked not-reached (e.g. via
    /// `EmptySweep`) on a key, stored only when non-empty.
    key_not_reached_spans: HashMap<SubstKeyId, (u32, u32)>,
    /// Entry pool for `key_not_reached_spans`.
    key_not_reached: Vec<WrittenRefId>,
    /// Sparse runs of multi-reach region entries whose qualifying row count
    /// fell short of their reach count (WP-4245 D8), stored only when non-empty.
    key_reach_short_spans: HashMap<SubstKeyId, (u32, u32)>,
    /// Entry pool for `key_reach_short_spans`.
    key_reach_short: Vec<WrittenRefId>,
    /// What each key skipped or could not record (§18.14.15, WP-5745), stored
    /// only when there is something to say.
    key_skips: FxHashMap<SubstKeyId, skips::KeySkipRec>,
    /// The skipped places, one contiguous run per key of `key_skips`.
    skipped_names: Vec<SkippedName>,
    /// The failed requirements some of them stand behind, one contiguous run
    /// per key that has any (WP-6249).
    skip_stops: Vec<SkipStop>,
    /// The keys each key reached at a place its certificate leaves out
    /// (§18.14.11, WP-5745), stored only when there are any.
    key_exempt: FxHashMap<SubstKeyId, Box<[ExemptReach]>>,
    /// Per kind (`SubstKind as usize - 1`), the recording runs that
    /// closed without committing (this parse's own, never carried).
    not_completed: [u32; SubstKind::ALL.len()],
    withheld_defaults: u32,
    /// Completed dependent runs withheld by the coverage policy across all
    /// dependent-capable kinds (`DefaultArg`, `Alias`, `NttpType`; parse-local).
    withheld_runs: u32,
    /// Dependent runs that committed with no qualifying rows, delegations, or
    /// misses (parse-local census counter, WP-4666 / WP-4787).
    inert_key_commits: u32,
    /// Dependent runs that committed with `SUBST_NO_ACCOUNT` (parse-local
    /// census counter, WP-4666 / WP-4787).
    dependent_no_account_commits: u32,
    /// Non-committing failed/aborted runs that skipped re-marking at least one
    /// ordinary `Twin` row as unkeyed (parse-local census counter, WP-4666 / WP-4787).
    failed_run_no_remark: u32,
    /// Per-event-letter extent charge counts `(a)`..`(j)` (parse-local census
    /// counter, WP-5026).
    extent_charges: [u64; ExtentChargeEvent::ALL.len()],
    /// Dropped `note_extent_miss` events by holder kind (`none`, `blocked`,
    /// `repeat`; parse-local census counter, WP-5093).
    extent_drop_holders: [u64; ExtentDropHolder::ALL.len()],
    /// Dropped `note_extent_miss` events by declaration kind (parse-local
    /// census counter, WP-5093).
    extent_drop_decls: [u64; ExtentDropDeclKind::ALL.len()],
    /// Debug-only row-funnel naming audit misses (parse-local census counter,
    /// always 0 in release builds, WP-5093).
    naming_audit_misses: u64,
    /// The identities of the keys some extent conserved as certified (rule
    /// K, §18.14.11; parse-local, never carried), and how many of them were
    /// marked `diverged` afterwards: a late charge the extent's settled bit
    /// does not see (census counter, WP-5107).
    conserved_certified: FxHashSet<SubstIdentity>,
    late_charges: u64,
    /// The late-charge graph's work: edges recorded and settlement steps
    /// (parse-local, never carried; a linear work counter, WP-5121).
    late_work: u64,
    /// Number of committed attempt (`Failed` or `Rejected`) keys.
    attempt_keys: u32,
    /// Attempts withheld after reaching the attempt-key table limit (parse-local).
    attempt_limit_hits: u32,
    /// Optional test override for [`ATTEMPT_KEY_LIMIT`].
    attempt_limit_override: Option<u32>,
    /// The keys by identity (rebuilt after a restore).
    index: HashMap<SubstIdentity, SubstKeyId>,
    /// Keys with a numeric account currently charged `+1` per waiting edge for
    /// an unlinked delegation target (transient, rebuilt after a restore). When
    /// the target identity is later committed with a numeric account, each
    /// waiting caller key's `unaccounted` decrements by 1.
    unlinked_waiters: FxHashMap<SubstIdentity, Vec<SubstKeyId>>,
    /// The `Deduction` step identities some attempt substituted without
    /// failure (§18.14.12, WP-5001), as delegation records. A committed
    /// attempt key one of them contradicts is `diverged`, whichever ran
    /// first. Carried in snapshots and declaration images; never dumped.
    /// A `Deduce`-step pass carries the [`DeduceRegions`] it substituted,
    /// any other step [`DeduceRegions::NONE`].
    deduction_passed: FxHashSet<SubstDelegation>,
    /// The [`DeduceRegion`]s a committed `Failed` `Deduction` key at the
    /// `Deduce` step failed in, its identity tagged with each (§18.14.12,
    /// WP-5001): a pass contradicts the key when its regions contain one
    /// of them. Carried with the passes.
    deduction_failed_regions: FxHashSet<SubstDelegation>,
    /// The closures a repeated failed deduction made and those of the first
    /// attempt they stand for (§18.14.3, WP-5613; transient, read again
    /// from the closures' owners after a restore).
    attempts: attempts::AttemptClosures,
    /// The pattern nodes reached through an alias template-id kept only
    /// as its expansion (§18.14.2, [`SUBST_EXPANDED`]).
    expanded_nodes: HashSet<PatternNode>,
    /// Rebuilt overload sets awaiting overload resolution inside a key
    /// scope: their pattern entry and scope (transient, as
    /// `spec_pending`).
    pending: HashMap<ExprId, (WrittenRefId, ScopeRef)>,
    /// The keyed row the last overload-resolution patch made: the
    /// overload set, the scope, the row's index in the scope's buffer
    /// (transient, as `spec_last`).
    last: Option<(ExprId, ScopeRef, u32)>,
    /// Compact keys-only `PatternNode::DeclType` storage (`DeclId -> WrittenRefId`,
    /// 8 bytes/entry instead of 16 bytes in `spec_nodes`; 0 bytes when keys are off).
    decl_type_nodes: FxHashMap<DeclId, WrittenRefId>,
    /// Compact keys-only `PatternNode::ExprType` storage (`ExprId -> WrittenRefId`,
    /// 8 bytes/entry instead of 16 bytes in `spec_nodes`; 0 bytes when keys are off).
    expr_type_nodes: FxHashMap<ExprId, WrittenRefId>,
    /// Compact keys-only `PatternNode::ExprRow` storage (`ExprId -> WrittenRefId`,
    /// 8 bytes/entry instead of 16 bytes in `spec_nodes`; 0 bytes when keys are off).
    expr_row_nodes: FxHashMap<ExprId, WrittenRefId>,
    /// Forward O(1) index from each selection place to the keys tried,
    /// substituted or reused there (§18.14.12, WP-4790, WP-4981).
    /// Empty (0 bytes allocated) when `-fkiln-written-ref-keys` is off.
    attempts_by_place: FxHashMap<SelectionPlace, SmallIds<SubstKeyId>>,
    /// Reverse O(1) index from each key to every selection place that
    /// tried, substituted or reused it (§18.14.12, WP-4790, WP-4981).
    /// Empty (0 bytes allocated) when `-fkiln-written-ref-keys` is off.
    places_by_attempt: FxHashMap<SubstKeyId, SmallIds<SelectionPlace>>,
    /// Sparse set of `(place, key)` links whose edge role is
    /// [`DelegationRole::Produced`] (§18.14.12, WP-5479). Links present in
    /// `attempts_by_place` and absent here have [`DelegationRole::Attempt`].
    /// Empty (0 bytes allocated) when `-fkiln-written-ref-keys` is off.
    produced_place_links: FxHashSet<(SelectionPlace, SubstKeyId)>,
    /// Recorded function-template deduction-input provenance entries
    /// (§18.14.12, WP-5232). Empty (0 bytes allocated) when
    /// `-fkiln-written-ref-keys` is off.
    deduction_inputs: Vec<DeductionInput>,
    /// Per-parameter provenance pool referenced by `deduction_inputs`.
    deduction_input_params: Vec<DeductionParamInput>,
    /// Operand `ExprId` pool referenced by `deduction_input_params`.
    deduction_input_operands: Vec<ExprId>,
    /// O(1) index from each selection place to its live deduction-input
    /// provenance records (§18.14.12, WP-5232).
    deduction_inputs_by_place: FxHashMap<SelectionPlace, SmallIds<DeductionInputId>>,
    /// O(1) index from each committed `Deduction` key to its live
    /// deduction-input provenance records (§18.14.12, WP-5232).
    deduction_inputs_by_key: FxHashMap<SubstKeyId, SmallIds<DeductionInputId>>,
    /// The makers of each template-keyed ordinary row: the committed keys
    /// whose run recorded it (§18.14.12, WP-5087). Empty when keys are off.
    spec_made_by: FxHashMap<SpecRefId, made_by::MadeBy>,
    /// The makers of each token-less row held by a template (§18.15,
    /// WP-5087). Empty when keys are off.
    token_less_made_by: FxHashMap<TokenLessId, made_by::MadeBy>,
    /// The attempt events an instantiation keeps as an insertion-ordered set,
    /// by instantiated entity (first declaration) and the point a reuse
    /// reaches them (§18.9.3, WP-4987, WP-4999). Empty when keys are off.
    inst_caller_events: FxHashMap<(DeclId, InstReach), Vec<CallerEvent>>,
    /// Per-instantiation dedup index populated once an event list exceeds
    /// [`INST_CALLER_HASH_THRESHOLD`] (transient, rebuilt on restore; WP-4999).
    inst_caller_seen: FxHashMap<(DeclId, InstReach), FxHashSet<CallerEvent>>,
    /// Carried `PLACE_INCOMPLETE` flags per key (§18.14.12, WP-4790,
    /// WP-4981). Sparse: empty when all keys are placed.
    key_place_incomplete: FxHashMap<SubstKeyId, PlaceIncomplete>,
    /// Produced substitution keys handed on by each function template
    /// specialization's signature substitution, keyed by first declaration so
    /// specialization memo hits replay them into the caller's home (§18.14.12,
    /// WP-5479). Sparse: empty when keys are off or no signature handed on keys.
    fn_sig_keys: FxHashMap<DeclId, Vec<SubstKeyId>>,
    /// Carried AST/token head locations for pattern-place nodes
    /// (`PatternNode::{DeclType, Base, MemInit, ExprType, ExprRow}`), written
    /// only from the performer's token/node head location (§18.14.12, WP-4790).
    pattern_heads: FxHashMap<PatternNode, Loc>,
    /// Links rejected by [`WrittenRefs::link_attempt`] due to home-owner
    /// mismatch or stale/invalid attempt home (transient, never carried;
    /// verified under `KILN_VERIFY_WRITTEN_REFS=1`).
    rejected_attempt_links: Vec<(Option<SelectionPlace>, SubstKeyId, AttemptOwner)>,
    /// Links rejected by the sink because the linked row's location disagreed
    /// with the performer's head location (transient, never carried;
    /// verified under `KILN_VERIFY_WRITTEN_REFS=1`).
    misheaded_attempt_links: Vec<(SelectionPlace, SubstKeyId, Loc, Loc)>,
    /// Unconsumed hand-over attempt keys left when a home ended (transient,
    /// never carried; verified under `KILN_VERIFY_WRITTEN_REFS=1`).
    dangling_handovers: Vec<(Loc, SubstKeyId)>,
    /// Count of written rows created while a declared performer was open in
    /// the same home (transient measurement; reported in census output).
    written_rows_under_declared_performer: u64,
}

/// A key scope of the substituter (spec/ast.md §18.14.3) as the
/// deferred-overload scratch holds it: the scope's position on the
/// scope stack, a serial that tells it from a later scope at the same
/// position, and the flags its row gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScopeRef {
    /// The scope's index on the scope stack.
    pub index: u32,
    /// The scope's serial number.
    pub serial: u32,
    /// [`SUBST_EXPANDED`] when the row gets it.
    pub flags: u8,
}

/// Source the table has no entries for although it is on (spec/ast.md
/// §18.10.3): parsed by a compilation that did not record, and brought
/// in from its snapshot or module image.
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub enum Unrecorded {
    /// The prefix of a precompiled header whose snapshot was made with
    /// recording off: no name parsed before the snapshot has an entry,
    /// and no dependent name of its templates has a per-specialization
    /// row. `files` is the snapshot's [`SourceManager::file_count`] at
    /// restore time: every file loaded by the prefix has `FileId::index`
    /// below `files` (and newly allocated consumer files follow). Note
    /// that an identify-only entry allocated by the prefix (e.g. via
    /// `#embed` or `-fkiln-pp-record-resolve-skipped` in a record-on PCH
    /// built without written refs) also has `index < files` and promotes
    /// in place if the consumer later `#include`s it, so its consumer-side
    /// references ARE recorded even though its `FileId` is below `files`.
    Prefix {
        /// The number of files the snapshot's source manager held.
        files: u32,
    },
    /// A module unit built from a declaration image written with
    /// recording off: no name written in its files has an entry, and no
    /// dependent name of its templates has a per-specialization row.
    Module {
        /// The module's name (`M`, `M:P`).
        module: String,
        /// The unit's files (the image's file table, the main file first).
        files: Box<[FileId]>,
    },
    /// The snapshot was made with the table but without substitution keys
    /// (§18.14), and the consumer records keys: nothing the prefix
    /// substituted has a key. Files as [`Unrecorded::Prefix`].
    PrefixKeys {
        /// The number of files the snapshot's source manager held.
        files: u32,
    },
    /// A module unit built from a declaration image made with the table
    /// but without substitution keys.
    ModuleKeys {
        /// The module's name (`M`, `M:P`).
        module: String,
        /// The unit's files (the image's file table, the main file first).
        files: Box<[FileId]>,
    },
    /// A module unit whose image was made with keys left some out: it
    /// could not carry a key's template, parameter or argument list, or a
    /// row's entry, entity or set member. A key is carried whole or not
    /// at all.
    ModuleKeysLeftOut {
        /// The module's name (`M`, `M:P`).
        module: String,
        /// The whole keys left out.
        keys: u32,
        /// The rows those keys held.
        rows: u32,
    },
}

impl Unrecorded {
    /// True for a gap in the keyed table only (§18.14.5): the main table
    /// and its per-specialization rows are whole.
    pub fn keys_only(&self) -> bool {
        matches!(
            self,
            Unrecorded::PrefixKeys { .. }
                | Unrecorded::ModuleKeys { .. }
                | Unrecorded::ModuleKeysLeftOut { .. }
        )
    }
}

/// A pattern node a dependent entry was made from (spec/ast.md §18.9.4):
/// an expression, or a dependent type at the location of its name (kiln's
/// types are interned and carry no location).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub enum PatternNode {
    /// A dependent name expression (`DependentScopeDeclRefExpr`,
    /// `CXXDependentScopeMemberExpr`, a dependent overload set).
    Expr(ExprId),
    /// A dependent type (`typename T::type`, `T::template X<U>`) written
    /// with its name at the location.
    Type(QualType, Loc),
    /// A using-declarator with a dependent qualifier in a class template
    /// (`using T::size;`, `using typename T::type;`): its
    /// `UnresolvedUsingValue` or `UnresolvedUsingTypename` member.
    Decl(DeclId),
    /// The operator token of a dependent operator expression (spec/ast.md
    /// §18.13.6): the expression (a dependent operator, subscript, call or
    /// member access through `->`, a fold-expression) and the token's
    /// index in it (1 for a binary fold's second operator, else 0). Kept
    /// apart from [`PatternNode::Expr`]: a dependent `t->m` is the node of
    /// both the `->` and the member name.
    Oper(ExprId, u8),
    /// A dependent template name `nns::template name` written as a
    /// template template argument (or a template template parameter's
    /// default) with its name at the location (spec/ast.md §18.9.4,
    /// WP-3919).
    Template(TemplateNameId, Loc),
    /// The declarator type entry of a declaration (`Var`, `Field`, `ParmVar`,
    /// `Function`, etc.; §18.14.12, WP-4790).
    DeclType(DeclId),
    /// The written type entry of an expression construct that names a type
    /// (`T(...)`, `T{...}`, cast, `new`, `sizeof`/`alignof`, `typeid`;
    /// §18.14.12, WP-4790).
    ExprType(ExprId),
    /// The written operand/operator/callee row of an expression (`PatternNode::ExprRow`;
    /// §18.14.12, WP-4790). Kept apart from [`PatternNode::ExprType`] so a
    /// type-naming construct such as `new T(x)` carries its type entry in
    /// `ExprType` and its operator row in `ExprRow`.
    ExprRow(ExprId),
    /// The base-specifier entry of class (or class template pattern) `DeclId`
    /// at its base-specifier location (§18.14.12, WP-4790).
    Base(DeclId, Loc),
    /// The mem-initializer entry of constructor `DeclId` at its
    /// mem-initializer location (§18.14.12, WP-4790).
    MemInit(DeclId, Loc),
}

/// The id of a per-specialization entry (index + 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct SpecRefId(NonZeroU32);

impl SpecRefId {
    /// The entry's index in recording order.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("per-specialization table exhausted");
        SpecRefId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// [`SpecRef::flags`]: a dropped entry (a SFINAE substitution's, or a
/// duplicate); never seen through the read API.
pub const SPEC_DEAD: u8 = 0x80;

/// [`SpecRef::flags`]: the dependent operator token of the row's entry
/// selected no function in this specialization: overload resolution chose
/// a built-in candidate ([over.built]), the operand was a pointer or a
/// function pointer (`->`, a call), or a fold-expression's expansion
/// applied no operator (spec/ast.md §18.13.6). No entity, no `found`,
/// `how` [`RefLookup::Builtin`]; dumped `(builtin)`. Distinguishes a
/// specialization that reached the token from one that never did (a
/// discarded `if constexpr` branch has no row).
pub const SPEC_BUILTIN: u8 = 32;

/// Where a rebuilt overload set's concrete resolution belongs once chosen.
#[derive(Clone, Copy, Debug)]
pub enum PendingSpec {
    /// Record a row for this specialization.
    Row(DeclId, Option<SpecUnkeyedKind>),
    /// Record a miss with this key and frame class if no substitution row covers it.
    Miss(DeclId, SpecMissFrame),
}

/// The substitution frame class that produced a [`SpecMiss`]
/// (spec/ast.md §18.9.4 "Misses", WP-4788).
///
/// Ordered from strongest to weakest severity (`Instantiation < Unknown <
/// KeylessFrame < CommittedRepeat < DiscardedNoKey`): when two misses share
/// `(spec, at)`, [`WrittenRefs::note_spec_miss`] merges them and keeps the
/// minimum (strongest) frame class so a weaker path can never overwrite or
/// hide an `Instantiation` (or fail-closed `Unknown`) gap.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub enum SpecMissFrame {
    /// A real instantiation of a specialization (or a live non-repeat keyed
    /// substitution that lost a pattern node).
    Instantiation = 0,
    /// Only where the recording site truly cannot determine its frame class
    /// (fail-closed).
    Unknown = 1,
    /// A live frame that records no substitution key at all (e.g., implicit
    /// deduction guide synthesis or a keyless non-instantiation frame).
    KeylessFrame = 2,
    /// A repeat of an already-committed substitution key (WP-4665).
    CommittedRepeat = 3,
    /// A discarded or failed substitution attempt that had no covering key.
    DiscardedNoKey = 4,
}

impl SpecMissFrame {
    /// All frame classes in canonical severity order.
    pub const ALL: [Self; 5] = [
        Self::Instantiation,
        Self::Unknown,
        Self::KeylessFrame,
        Self::CommittedRepeat,
        Self::DiscardedNoKey,
    ];

    /// Machine-readable dump and census spelling.
    #[must_use]
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::Instantiation => "instantiation",
            Self::Unknown => "unknown",
            Self::KeylessFrame => "keyless-frame",
            Self::CommittedRepeat => "committed-repeat",
            Self::DiscardedNoKey => "discarded-no-key",
        }
    }

    /// Decodes a wire discriminant from a module image.
    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Instantiation),
            1 => Some(Self::Unknown),
            2 => Some(Self::KeylessFrame),
            3 => Some(Self::CommittedRepeat),
            4 => Some(Self::DiscardedNoKey),
            _ => None,
        }
    }
}

/// A gap in substitution lookup evidence
/// (spec/ast.md §18.9.4 "Misses"): a substitution keyed by `spec`
/// reached a dependent name at `at` without retaining a row for it.
/// Rejected partial matches and function deductions use the written owner.
/// An entry with no rows remains inconclusive when a miss applies to its
/// owner or occurrence.
///
/// Layout: 12 bytes (`DeclId` 4B + `Loc` 4B + `SpecMissFrame` 1B + 3B
/// alignment padding; `DeclId` and `Loc` use all 32 bits each).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct SpecMiss {
    /// The row's specialization key (§18.9.2), or the nearest written
    /// template when no specialization key exists. The translation unit
    /// is the key when the recording site cannot identify a written owner.
    pub spec: DeclId,
    /// Where the name was substituted: its written occurrence, or the
    /// substitution's anchor when it has none.
    pub at: Loc,
    /// The substitution frame class that produced this miss (WP-4788).
    pub frame: SpecMissFrame,
}

/// What one dependent name of a template pattern resolved to in one
/// specialization (spec/ast.md §18.9; 36 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct SpecRef {
    /// The pattern's entry (in the main table, `DEPENDENT`).
    pub entry: WrittenRefId,
    /// The specialization whose instantiation ran the lookup (§18.9.2).
    pub spec: DeclId,
    /// The declaration the name denotes in `spec`.
    pub entity: Option<DeclId>,
    /// What lookup found, when it differs from `entity`.
    pub found: Option<DeclId>,
    /// The argument-dependent set of a call's lookup (§18.7.4).
    pub adl: Option<AdlSetId>,
    /// The using-directive ordinary lookup found the selected declaration
    /// through at the pattern's definition (§18.7.3, §18.9.1).
    pub udir: Option<DeclId>,
    /// The lookup-context (naming) class ([class.access.base]/5, canonical
    /// first declaration) for a resolved `Member` or `Qualified` lookup in
    /// a class, else `None` (§18.9.1).
    pub naming_class: Option<DeclId>,
    /// The interned lookup names and routes (§18.16).
    pub routes: Option<RouteSetId>,
    /// [`REF_UNRESOLVED`], [`REF_MEMBER`] (the entry's),
    /// [`REF_REWRITTEN`], [`REF_REVERSED`], [`SPEC_BUILTIN`] (this
    /// specialization's resolution of an operator, §18.13.6).
    pub flags: u8,
    /// How lookup found the name (§18.7.2).
    pub how: RefLookup,
    /// Template-keyed substitutions that recorded this row without a key
    /// scope. See [`SpecUnkeyedKind`]. Deduplication preserves the union.
    pub unkeyed: u8,
}

/// What template-keyed substitution can leave a closing mark on a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SpecUnkeyedKind {
    /// An alias template's type-id with concrete arguments.
    Alias = 1 << (SubstKind::Alias as u8),
    /// A default template argument.
    DefaultArg = 1 << (SubstKind::DefaultArg as u8),
    /// An associated constraint.
    Satisfaction = 1 << (SubstKind::Satisfaction as u8),
    /// A non-type template parameter's type.
    NttpType = 1 << (SubstKind::NttpType as u8),
}

impl SpecUnkeyedKind {
    /// All the closing marks reported by the census, in [`Self::index`] order.
    pub const ALL: [Self; 4] = [Self::Alias, Self::DefaultArg, Self::Satisfaction, Self::NttpType];

    /// The single bit this kind occupies in [`SpecRef::unkeyed`].
    #[inline]
    pub const fn bit(self) -> u8 {
        self as u8
    }

    /// Dense `0..Self::ALL.len()` index of this kind in [`Self::ALL`].
    pub const fn index(self) -> usize {
        // Each arm emits a non-generic `const` item asserting both that
        // `$slot` is in bounds of `Self::ALL` and that `Self::ALL[$slot]` is
        // this exact variant. Because the `const` item is non-generic, rustc
        // checks it unconditionally (including under `cargo check`, `clippy`,
        // and optimized profiles), so adding a variant without updating `ALL`
        // fails to compile whether the new arm reuses an existing slot or
        // picks a new one.
        macro_rules! index_match {
            ($($variant:ident => $slot:literal,)+) => {
                match self {
                    $(
                        Self::$variant => {
                            const _: () = assert!(
                                $slot < SpecUnkeyedKind::ALL.len()
                                    && SpecUnkeyedKind::ALL[$slot].bit()
                                        == SpecUnkeyedKind::$variant.bit(),
                                "SpecUnkeyedKind::ALL must list every variant at its SpecUnkeyedKind::index slot",
                            );
                            $slot
                        }
                    )+
                }
            };
        }
        index_match! {
            Alias => 0,
            DefaultArg => 1,
            Satisfaction => 2,
            NttpType => 3,
        }
    }

    /// The census spelling of the kind.
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::Alias => "alias",
            Self::DefaultArg => "default",
            Self::Satisfaction => "sat",
            Self::NttpType => "nttp-type",
        }
    }
}

/// Bits used by [`SpecRef::unkeyed`], folded from [`SpecUnkeyedKind::ALL`].
pub const SPEC_UNKEYED_MASK: u8 = {
    let mut mask = 0u8;
    let mut i = 0;
    while i < SpecUnkeyedKind::ALL.len() {
        mask |= SpecUnkeyedKind::ALL[i].bit();
        i += 1;
    }
    mask
};

const _: () = {
    let mut i = 0;
    let mut seen_bits = 0u8;
    while i < SpecUnkeyedKind::ALL.len() {
        let kind = SpecUnkeyedKind::ALL[i];
        assert!(kind.index() == i, "SpecUnkeyedKind::ALL must match SpecUnkeyedKind::index");
        let bit = kind.bit();
        assert!(bit.is_power_of_two(), "SpecUnkeyedKind bit must be a single power of two");
        assert!(seen_bits & bit == 0, "SpecUnkeyedKind bits must be distinct");
        seen_bits |= bit;
        i += 1;
    }
    assert!(seen_bits == SPEC_UNKEYED_MASK);
};

impl SpecRef {
    pub(super) const fn identity(self) -> Self {
        Self { flags: self.flags & !SPEC_DEAD, unkeyed: 0, ..self }
    }

    /// Whether the row was recorded outside a key of this kind.
    pub const fn was_unkeyed(&self, kind: SpecUnkeyedKind) -> bool {
        self.unkeyed & kind.bit() != 0
    }

    /// The `how` the dump leaves out (spec/ast.md §18.7.5), with the
    /// qualifier of the pattern entry `r`.
    pub fn default_how(&self, r: &WrittenRef) -> RefLookup {
        WrittenRef { entity: self.entity, flags: self.flags, ..*r }.default_how()
    }
}

/// The id of a substitution key (spec/ast.md §18.14; index + 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct SubstKeyId(NonZeroU32);

impl SubstKeyId {
    /// The key's index in commit order.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("substitution key table exhausted");
        SubstKeyId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// Handle to one recorded [`SubstRef`] row inside a committed substitution key
/// (`WrittenRefs::subst_row`, spec/ast.md §18.14.12, WP-5479).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, kiln_snap::Snap)]
pub struct SubstRefId(NonZeroU32);

impl SubstRefId {
    /// The row's index in the keyed row pool.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("keyed row table exhausted");
        SubstRefId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// A selection place that tried one or more `Deduction` or `PartialMatch`
/// candidate keys, or substituted or reused another key (spec/ast.md
/// §18.14.12, WP-4790, WP-4981).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub enum SelectionPlace {
    /// A written-reference entry in the main table (`WrittenRefs::get`).
    Written(WrittenRefId),
    /// A per-specialization resolution row (`WrittenRefs::spec`).
    Spec(SpecRefId),
    /// A token-less selection row (`WrittenRefs::token_less`).
    TokenLess(TokenLessId),
    /// A committed substitution key whose own substitution tried the
    /// candidate without a surviving outer selection place (for example,
    /// inside an alias expansion, satisfaction check, default template
    /// argument, or nested deduction/partial match).
    Subst(SubstKeyId),
    /// A dependent construct with no per-specialization row of its own in
    /// specialization `spec` (direct-init `T x(42)`, `T(43)`, mem-initializer,
    /// field, base; §18.14.12, WP-4790 D1): pairs canonical first declaration
    /// `spec` with the pattern's written entry `entry`.
    SpecEntry {
        /// The specialization (canonical first declaration).
        spec: DeclId,
        /// The pattern's written-reference entry.
        entry: WrittenRefId,
    },
}

/// Why a key carries `PLACE_INCOMPLETE` (spec/ast.md §18.14.12, WP-4790;
/// every kind since WP-4981).
///
/// Any key with `PLACE_INCOMPLETE` (or with no linked place) proves nothing,
/// and a difference in it is a real change. Ordered from strongest to weakest
/// severity (`Unplaced < Unswept* < UnrecordedSelection < ConstEval < DeductionGuide`)
/// so an exemption never masks a non-exempt placement failure, an unswept site,
/// or an unrecorded-selection key.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub enum PlaceIncomplete {
    /// Non-exempt: a link was rejected by the sink owner check, was misheaded,
    /// or reached no selection place. Fails `KILN_VERIFY_WRITTEN_REFS=1`.
    Unplaced = 0,
    /// Unswept: a type-headed construct whose type specifier did not hand over its row.
    UnsweptTypeHead = 1,
    /// Unswept: an instantiation replay whose pattern head is not keyed.
    UnsweptSpecReplay = 2,
    /// Unswept: a compiler-initiated hook whose row id is not handed over.
    UnsweptHook = 3,
    /// Unswept: a selection that would have borrowed the currently declared place.
    UnsweptAmbient = 4,
    /// All linked places of this key are rows that record no selected function
    /// (type rows, `SpecEntry` places, or on-demand site rows with `entity=(none)`).
    UnrecordedSelection = 5,
    /// D3 exemption: attempt made during constant evaluation outside any
    /// instantiation or synthesis frame.
    ConstEval = 6,
    /// D4 exemption: attempt made while synthesizing deduction guides
    /// (`BuildingDeductionGuides`).
    DeductionGuide = 7,
    /// A key of another kind than an attempt (`Alias`, `DefaultArg`,
    /// `Satisfaction`, `NttpType`) substituted while a class template's
    /// definition is replayed (a base clause or a member declaration), where
    /// no row owns it (WP-4981).
    ClassDefinition = 8,
    /// A carried key whose enclosing attempt (`SelectionPlace::Subst`) was
    /// left out of a module image or did not import: its chain of places
    /// is cut, so it proves nothing (§18.14.12, WP-5087).
    ParentOmitted = 9,
}

impl PlaceIncomplete {
    /// All variants in severity order.
    pub const ALL: [Self; 10] = [
        Self::Unplaced,
        Self::UnsweptTypeHead,
        Self::UnsweptSpecReplay,
        Self::UnsweptHook,
        Self::UnsweptAmbient,
        Self::UnrecordedSelection,
        Self::ConstEval,
        Self::DeductionGuide,
        Self::ClassDefinition,
        Self::ParentOmitted,
    ];

    /// Decodes a wire discriminant from an image (`None` for unknown bytes).
    #[must_use]
    pub const fn from_u8(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Unplaced),
            1 => Some(Self::UnsweptTypeHead),
            2 => Some(Self::UnsweptSpecReplay),
            3 => Some(Self::UnsweptHook),
            4 => Some(Self::UnsweptAmbient),
            5 => Some(Self::UnrecordedSelection),
            6 => Some(Self::ConstEval),
            7 => Some(Self::DeductionGuide),
            8 => Some(Self::ClassDefinition),
            9 => Some(Self::ParentOmitted),
            _ => None,
        }
    }

    /// Decodes a wire discriminant from a PCH or BMI image, failing closed to
    /// [`Self::Unplaced`] for any unknown byte (§18.14.12).
    #[inline]
    #[must_use]
    pub const fn from_u8_fail_closed(b: u8) -> Self {
        match Self::from_u8(b) {
            Some(r) => r,
            None => Self::Unplaced,
        }
    }

    /// True when this reason is accepted by `KILN_VERIFY_WRITTEN_REFS=1`
    /// (everything except non-exempt [`Self::Unplaced`]).
    #[inline]
    #[must_use]
    pub const fn is_exempt(self) -> bool {
        !matches!(self, Self::Unplaced)
    }

    /// True when this reason is one of the four `unswept:*` site kinds.
    #[inline]
    #[must_use]
    pub const fn is_unswept(self) -> bool {
        matches!(
            self,
            Self::UnsweptTypeHead
                | Self::UnsweptSpecReplay
                | Self::UnsweptHook
                | Self::UnsweptAmbient
        )
    }

    /// Optional dump `reason=<...>` suffix (`None` for non-exempt `Unplaced`).
    #[must_use]
    pub const fn reason_spelling(self) -> Option<&'static str> {
        match self {
            Self::Unplaced => None,
            Self::UnsweptTypeHead => Some("unswept:type-head"),
            Self::UnsweptSpecReplay => Some("unswept:spec-replay"),
            Self::UnsweptHook => Some("unswept:hook"),
            Self::UnsweptAmbient => Some("unswept:ambient"),
            Self::UnrecordedSelection => Some("unrecorded-selection"),
            Self::ConstEval => Some("const-eval"),
            Self::DeductionGuide => Some("deduction-guide"),
            Self::ClassDefinition => Some("class-definition"),
            Self::ParentOmitted => Some("parent-omitted"),
        }
    }
}

/// The id of a recorded function-template deduction-input provenance entry
/// (spec/ast.md §18.14.12, WP-5232; index + 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct DeductionInputId(NonZeroU32);

impl DeductionInputId {
    /// Zero-based index in the deduction-input table.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("deduction-input table exhausted");
        DeductionInputId(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// How one template parameter's argument was obtained during a function
/// template deduction attempt (spec/ast.md §18.14.12, WP-5232).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub enum DeductionParamKind {
    /// Deduced cleanly from one or more call-operand expressions
    /// (`[temp.deduct.call]`); its operand list is always non-empty.
    Deduced = 0,
    /// Fixed by an explicit template argument (no call operand).
    Explicit = 1,
    /// Obtained from a default template argument (`template<class U = int>`).
    Default = 2,
    /// A template parameter pack (explicit, deduced across operands, or
    /// empty-deduced).
    Pack = 3,
    /// Deduced from a non-operand source (`[temp.deduct.funcaddr]`,
    /// `[temp.deduct.decl]`, `[temp.deduct.conv]`, an overload-set argument,
    /// a synthetic expression-less argument, a bound value type, or an
    /// operand whose expression was not carried by a module declaration image).
    Other = 4,
    /// Left undeduced (a non-deduced context, or deduction stopped before
    /// this parameter was deduced).
    Undeduced = 5,
}

impl DeductionParamKind {
    /// Decodes a wire discriminant (`None` for unknown bytes).
    #[must_use]
    pub const fn from_u8(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Deduced),
            1 => Some(Self::Explicit),
            2 => Some(Self::Default),
            3 => Some(Self::Pack),
            4 => Some(Self::Other),
            5 => Some(Self::Undeduced),
            _ => None,
        }
    }

    /// Short human-readable label for dumps and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deduced => "deduced",
            Self::Explicit => "explicit",
            Self::Default => "default",
            Self::Pack => "pack",
            Self::Other => "other",
            Self::Undeduced => "undeduced",
        }
    }
}

/// Per-parameter deduction-input provenance in a [`DeductionInput`] record
/// (spec/ast.md §18.14.12, WP-5232).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct DeductionParamInput {
    /// How this template parameter's value was obtained.
    pub kind: DeductionParamKind,
    /// Contiguous `(start, len)` span in `SubstTable::deduction_input_operands`.
    pub(crate) operands: (u32, u32),
}

/// Deduction-input provenance for one function template deduction attempt
/// (failed or successful) at a [`SelectionPlace`] (spec/ast.md §18.14.12,
/// WP-5232).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct DeductionInput {
    /// The selection place where this deduction attempt ran.
    pub place: SelectionPlace,
    /// The function template's canonical first declaration.
    pub template: DeclId,
    /// The committed `SubstKind::Deduction` attempt key if this attempt
    /// committed or matched one (`None` on success or on a failure that
    /// opened no key scope).
    pub key: Option<SubstKeyId>,
    /// The formed specialization's canonical first declaration if deduction
    /// succeeded (`None` on failure).
    pub spec: Option<DeclId>,
    /// True iff every template parameter's value came strictly from
    /// attributed call-operand expression(s) (`Deduced`) or an explicit
    /// template argument (`Explicit`), with no non-deduced context, default
    /// template argument, parameter pack, function-type / overload-set
    /// deduction, synthetic operand, or mid-deduction attribution failure.
    pub complete: bool,
    /// False once its place or referenced entity was dropped/rolled back.
    pub(crate) live: bool,
    /// Contiguous `(start, len)` span in `SubstTable::deduction_input_params`,
    /// one entry per template parameter of `template` in parameter order.
    pub(crate) params: (u32, u32),
}

/// The id of a named root of a discarded-only mark (spec/ast.md §18.14.14,
/// WP-5127): an index into [`WrittenRefs::discard_trial`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DiscardTrialId(u32);

impl DiscardTrialId {
    /// The root's index.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// The id of index `i`.
    #[inline]
    #[must_use]
    pub fn from_index(i: usize) -> Self {
        DiscardTrialId(u32::try_from(i).expect("discard trial table exhausted"))
    }
}

/// A root of a discarded-only mark (spec/ast.md §18.14.14, WP-5127): one
/// trial of a candidate that overload resolution removed from the viable
/// set, with no live context above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscardTrial {
    /// The candidate's first declaration: a function or a function
    /// template. A consumer compares it across images by the designator a
    /// function key prints ([`WrittenRefs::discard_candidate_designator`]).
    pub candidate: DeclId,
    /// The selection place of the candidate set, the same record the set's
    /// attempts are linked at (§18.14.12).
    pub place: SelectionPlace,
    /// The candidate set's location (the call, the operator, the
    /// initializer).
    pub at: Loc,
}

/// The discarded-only marks of a unit as the use graph decides them at the
/// end of the unit (spec/ast.md §18.14.14), for
/// [`WrittenRefs::set_discard_marks`].
#[derive(Clone, Debug, Default)]
pub struct DiscardMarks {
    /// The named roots.
    pub trials: Vec<DiscardTrial>,
    /// `(key, root)` per named root of a marked key.
    pub marks: Vec<(SubstKeyId, DiscardTrialId)>,
    /// `(key, n)` per marked key with `n` roots beyond the named ones.
    pub more: Vec<(SubstKeyId, u32)>,
    /// Roots dropped for a place that never resolved.
    pub unplaced: u32,
}

/// The home owner checked by [`WrittenRefs::link_attempt`] (§18.14.12, WP-4790).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptOwner {
    /// Top-level / non-instantiation unit scope: accepts `Written(w)` and
    /// `TokenLess(t)` with `t.spec == None`.
    Unit,
    /// Cached entity `entity` (canonical first declaration): accepts
    /// `Spec(sid)` with `first(specs[sid].spec) == entity`, `TokenLess(t)`
    /// with `t.spec.map(first) == Some(entity)`, `SpecEntry { spec, .. }` with
    /// `first(spec) == entity`, and (when `synth_class == Some(cls)` for a
    /// synthesized member of a non-template class) `Written(w)` whose
    /// `enclosing` chain reaches `cls`.
    Entity {
        /// Canonical first declaration of the cached entity being produced.
        entity: DeclId,
        /// For a synthesized special/comparison/inheriting member of a
        /// non-template class, that class's canonical first declaration.
        synth_class: Option<DeclId>,
    },
    /// Active recording key scope: accepts `Subst(k)` matching `key`, or a
    /// `Spec` / `TokenLess` row created at or after `spec_mark` / `tl_mark`.
    Key {
        /// The committed key id when closing the scope (`None` while open).
        key: Option<SubstKeyId>,
        /// `WrittenRefs::spec_len_raw()` captured when the key scope opened.
        spec_mark: usize,
        /// `WrittenRefs::token_less_len_raw()` captured when the key scope opened.
        tl_mark: usize,
    },
}

/// The kind of substitution a key names (spec/ast.md §18.14.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
pub enum SubstKind {
    /// A class or variable template partial specialization matched a
    /// specialization's arguments ([temp.spec.partial.match]).
    PartialMatch = 1,
    /// The associated constraints of a declaration, or a concept-id, were
    /// checked for satisfaction ([temp.constr.constr]).
    Satisfaction = 2,
    /// A default template argument was substituted ([temp.param]/10).
    DefaultArg = 3,
    /// An alias template's type-id was substituted ([temp.alias]/2).
    Alias = 4,
    /// An attempt to deduce and substitute a function template.
    Deduction = 5,
    /// A non-type template parameter's type was substituted from prior arguments
    /// ([temp.param]/6, [temp.arg.nontype]/1).
    NttpType = 6,
    /// A class template specialization's or member class's base-clause was
    /// substituted ([class.derived], [temp.inst]/3; WP-4986).
    BaseClause = 7,
    /// A static data member's or variable template specialization's dependent
    /// initializer was substituted ([temp.inst]/4, WP-4996).
    VarInit = 8,
    /// A dependent `constexpr`/`consteval` function body was instantiated for
    /// constant evaluation (WP-4996).
    ConstexprBody = 9,
}

impl SubstKind {
    /// Every kind, in discriminant order.
    pub const ALL: [SubstKind; 9] = [
        SubstKind::PartialMatch,
        SubstKind::Satisfaction,
        SubstKind::DefaultArg,
        SubstKind::Alias,
        SubstKind::Deduction,
        SubstKind::NttpType,
        SubstKind::BaseClause,
        SubstKind::VarInit,
        SubstKind::ConstexprBody,
    ];

    /// The kind of discriminant `b`.
    pub fn from_u8(b: u8) -> Option<SubstKind> {
        Self::ALL.into_iter().find(|k| *k as u8 == b)
    }

    /// The dump's spelling (§18.14.6).
    pub const fn spelling(self) -> &'static str {
        match self {
            SubstKind::PartialMatch => "partial",
            SubstKind::Satisfaction => "sat",
            SubstKind::DefaultArg => "default",
            SubstKind::Alias => "alias",
            SubstKind::Deduction => "deduce",
            SubstKind::NttpType => "nttp-type",
            SubstKind::BaseClause => "base-clause",
            SubstKind::VarInit => "var-init",
            SubstKind::ConstexprBody => "constexpr-body",
        }
    }

    /// Whether a key of this kind is a candidate a selection tries
    /// (`Deduction`, `PartialMatch`; spec/ast.md §18.14.12). Every kind has
    /// a place list (WP-4981); only an attempt kind's derives
    /// `UnrecordedSelection` and is counted by `census-place-incomplete`.
    #[inline]
    #[must_use]
    pub const fn is_selection_attempt(self) -> bool {
        matches!(self, SubstKind::Deduction | SubstKind::PartialMatch)
    }
}

/// How a keyed substitution completed (spec/ast.md §18.14.1): not part
/// of a key's identity (one identity has one outcome).
/// Closed list of extent-accounting charge events (§18.14.11, WP-5026),
/// matching design §4 letters `(a)`..`(h)`, and `(i)`, `(j)` (WP-5068).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum ExtentChargeEvent {
    /// `(a)` value-producing unevaluated form without proof.
    Unevaluated = 0,
    /// `(b)` read of a variable, static data member, or enumerator with unproved initializer.
    VarInit = 1,
    /// `(c)` function named in an evaluated root whose definition is unproved (or polymorphic templated object).
    FunctionBody = 2,
    /// `(d)` default argument, default member initializer, or exception specification that is unproved.
    MemberPart = 3,
    /// `(e)` return type or variable type deduced from an unproved body or initializer.
    DeducedType = 4,
    /// `(f)` expression node kind outside the transparent whitelist.
    NodeKind = 5,
    /// `(g)` entity extent summary bit propagated on end or reuse (X3).
    ExtentSummary = 6,
    /// `(h)` charging child key scope closed without a committed key after a charge (X4).
    UncommittedScope = 7,
    /// `(i)` child key committed or reused under an extent, not certified (rule K).
    ChildKey = 8,
    /// `(j)` class member lookup that found a member whose own bit is set (rule M).
    MemberBit = 9,
}

impl ExtentChargeEvent {
    /// All events in letter order `a`..`j`.
    pub const ALL: [Self; 10] = [
        Self::Unevaluated,
        Self::VarInit,
        Self::FunctionBody,
        Self::MemberPart,
        Self::DeducedType,
        Self::NodeKind,
        Self::ExtentSummary,
        Self::UncommittedScope,
        Self::ChildKey,
        Self::MemberBit,
    ];

    /// Single-letter census label (`a`..`j`).
    #[must_use]
    pub const fn letter(self) -> char {
        match self {
            Self::Unevaluated => 'a',
            Self::VarInit => 'b',
            Self::FunctionBody => 'c',
            Self::MemberPart => 'd',
            Self::DeducedType => 'e',
            Self::NodeKind => 'f',
            Self::ExtentSummary => 'g',
            Self::UncommittedScope => 'h',
            Self::ChildKey => 'i',
            Self::MemberBit => 'j',
        }
    }
}

/// Holder kind for which `note_extent_miss` dropped an extent-accounting event
/// (spec/ast.md §18.14.11, WP-5093).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum ExtentDropHolder {
    /// No holder was open (`ExtentHolder::None`).
    None = 0,
    /// An active constant-evaluation or on-demand instantiation boundary
    /// blocked the holder walk (`ExtentHolder::Blocked`).
    Blocked = 1,
    /// The innermost charging key scope was a non-recording repeat
    /// (`ExtentHolder::Repeat`).
    Repeat = 2,
}

impl ExtentDropHolder {
    /// All dropped holder kinds in census order.
    pub const ALL: [Self; 3] = [Self::None, Self::Blocked, Self::Repeat];

    /// Census label for this dropped holder kind.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Blocked => "blocked",
            Self::Repeat => "repeat",
        }
    }
}

/// Declaration kind active when `note_extent_miss` dropped an
/// extent-accounting event (spec/ast.md §18.14.11, WP-5093).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum ExtentDropDeclKind {
    /// Translation unit, namespace, linkage specification, or export block.
    Namespace = 0,
    /// Non-template class or class template specialization.
    Class = 1,
    /// Class template pattern, class template, or partial specialization.
    ClassTemplate = 2,
    /// Non-template function, member function, or function specialization.
    Function = 3,
    /// Function template or templated function pattern.
    FunctionTemplate = 4,
    /// Variable, static data member, structured binding, or variable
    /// specialization.
    Var = 5,
    /// Variable template or variable template partial specialization.
    VarTemplate = 6,
    /// Typedef, type alias, or alias template.
    Alias = 7,
    /// Enumeration or enumerator.
    Enum = 8,
    /// Non-static data member (field or indirect field).
    Field = 9,
    /// Function parameter or template parameter.
    Param = 10,
    /// Concept definition.
    Concept = 11,
    /// Any other declaration kind.
    Other = 12,
}

impl ExtentDropDeclKind {
    /// All declaration kinds in census order.
    pub const ALL: [Self; 13] = [
        Self::Namespace,
        Self::Class,
        Self::ClassTemplate,
        Self::Function,
        Self::FunctionTemplate,
        Self::Var,
        Self::VarTemplate,
        Self::Alias,
        Self::Enum,
        Self::Field,
        Self::Param,
        Self::Concept,
        Self::Other,
    ];

    /// Census label for this declaration kind.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Namespace => "ns",
            Self::Class => "class",
            Self::ClassTemplate => "class-tmpl",
            Self::Function => "fn",
            Self::FunctionTemplate => "fn-tmpl",
            Self::Var => "var",
            Self::VarTemplate => "var-tmpl",
            Self::Alias => "alias",
            Self::Enum => "enum",
            Self::Field => "field",
            Self::Param => "param",
            Self::Concept => "concept",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, kiln_snap::Snap)]
#[repr(u8)]
pub enum SubstOutcome {
    /// Matched (`PartialMatch`), satisfied (`Satisfaction`), substituted
    /// (`DefaultArg`, `Alias`).
    #[default]
    Substituted = 1,
    /// A satisfaction check that completed with the answer "not
    /// satisfied" (`Satisfaction` only).
    Unsatisfied = 2,
    /// Substitution failed without diagnosing an error.
    Failed = 3,
    /// Substitution completed and deduction or conversion rejected the candidate.
    Rejected = 4,
}

impl SubstOutcome {
    /// The outcome of discriminant `b`.
    pub fn from_u8(b: u8) -> Option<SubstOutcome> {
        match b {
            1 => Some(SubstOutcome::Substituted),
            2 => Some(SubstOutcome::Unsatisfied),
            3 => Some(SubstOutcome::Failed),
            4 => Some(SubstOutcome::Rejected),
            _ => None,
        }
    }

    /// Whether this outcome can be written on a key of this kind.
    pub const fn allows(self, kind: SubstKind) -> bool {
        match self {
            Self::Substituted => true,
            Self::Unsatisfied => matches!(kind, SubstKind::Satisfaction),
            Self::Failed => !matches!(
                kind,
                SubstKind::Satisfaction
                    | SubstKind::BaseClause
                    | SubstKind::VarInit
                    | SubstKind::ConstexprBody
            ),
            Self::Rejected => matches!(kind, SubstKind::Deduction),
        }
    }

    /// The outcome suffix shared by a key's rows and summary.
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Substituted => "",
            Self::Unsatisfied => " unsatisfied",
            Self::Failed => " failed",
            Self::Rejected => " rejected",
        }
    }
}

/// The step where a function-template deduction attempt ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DeductionStep {
    /// Substitution of an explicit argument.
    Explicit = 1,
    /// Deduction against the call arguments.
    Deduce = 2,
    /// Substitution of a default argument.
    Default = 3,
    /// Substitution of the function signature.
    Signature = 4,
    /// Checks after signature substitution.
    Post = 5,
}

impl DeductionStep {
    /// The header's spelling of the step.
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::Deduce => "deduce",
            Self::Default => "default",
            Self::Signature => "signature",
            Self::Post => "post",
        }
    }

    /// Whether the step carries a zero-based template parameter index.
    pub const fn has_index(self) -> bool {
        matches!(self, Self::Explicit | Self::Default)
    }
}

/// Saturating upper bound on committed attempt (`Failed` or `Rejected`) keys
/// per translation unit (spec/ast.md §18.14.12). Past this limit, attempts
/// fall back to ordinary misses.
pub const ATTEMPT_KEY_LIMIT: u32 = 1 << 20;

/// The identity payload of a [`SubstKind::Deduction`] key or delegation:
/// `step << 24 | explicit_count << 16 | index`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeductionExtra {
    /// The step where the attempt ended.
    pub step: DeductionStep,
    /// The number of explicitly specified arguments, saturated at 255.
    pub explicit_count: u8,
    /// The zero-based template parameter index for `Explicit` or `Default`.
    /// Zero for every other step.
    pub index: u16,
}

impl DeductionExtra {
    /// Construct a deduction payload from the argument count and step.
    pub fn new(step: DeductionStep, explicit_count: usize, index: u16) -> Self {
        let explicit_count = u8::try_from(explicit_count).unwrap_or(u8::MAX);
        let index = if step.has_index() { index } else { 0 };
        Self { step, explicit_count, index }
    }

    /// Construct a deduction payload from a `usize` parameter index, returning
    /// `None` if an indexed step's parameter index overflows `u16`.
    pub fn try_new(step: DeductionStep, explicit_count: usize, index: usize) -> Option<Self> {
        let index = if step.has_index() { u16::try_from(index).ok()? } else { 0 };
        Some(Self::new(step, explicit_count, index))
    }

    /// The raw value stored in `extra`.
    pub const fn encode(self) -> u32 {
        (self.step as u32) << 24 | (self.explicit_count as u32) << 16 | self.index as u32
    }

    /// Decode an `extra` value. The caller validates the index against the template.
    pub const fn decode(extra: u32) -> Option<Self> {
        let step = match extra >> 24 {
            1 => DeductionStep::Explicit,
            2 => DeductionStep::Deduce,
            3 => DeductionStep::Default,
            4 => DeductionStep::Signature,
            5 => DeductionStep::Post,
            _ => return None,
        };
        let index = extra as u16;
        if index != 0 && !step.has_index() {
            return None;
        }
        Some(Self { step, explicit_count: (extra >> 16) as u8, index })
    }
}

/// Where a function template deduction's `Deduce`-step substitution of
/// the explicit arguments into P failed (§18.14.12, WP-5001), found from
/// the failing point itself (the part of the function type the
/// substitution was in, and the region span of the failure's entry), not
/// from what the attempt substituted. Tagged onto a failed key's identity
/// in `extra`'s top four bits ([`Self::tag`]). A pass contradicts the
/// failure when its [`DeduceRegions`] contain the region.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DeduceRegion {
    /// Not inside the function type (the associated constraints), or not
    /// known: every `Deduce`-step pass contradicts it.
    Neutral = 0,
    /// A parameter type.
    Params = 1,
    /// A return type written before the declarator-id.
    LeadingReturn = 2,
    /// A trailing return type.
    TrailingReturn = 3,
    /// The exception specification.
    ExceptionSpec = 4,
}

/// The `extra` bits a [`DeduceRegion`] or [`DeduceRegions`] tag uses.
const DEDUCE_TAG_SHIFT: u32 = 28;

impl DeduceRegion {
    /// Every region, `Neutral` first.
    pub const ALL: [Self; 5] = [
        Self::Neutral,
        Self::Params,
        Self::LeadingReturn,
        Self::TrailingReturn,
        Self::ExceptionSpec,
    ];

    /// `extra` (a [`DeductionExtra`] encoding) tagged with this region.
    pub const fn tag(self, extra: u32) -> u32 {
        extra & !(0xF << DEDUCE_TAG_SHIFT) | (self as u32) << DEDUCE_TAG_SHIFT
    }

    /// A tagged `extra` split into the [`DeductionExtra`] encoding and the
    /// region (`None` for a tag that names none).
    pub const fn split(extra: u32) -> (u32, Option<Self>) {
        let region = match extra >> DEDUCE_TAG_SHIFT {
            0 => Some(Self::Neutral),
            1 => Some(Self::Params),
            2 => Some(Self::LeadingReturn),
            3 => Some(Self::TrailingReturn),
            4 => Some(Self::ExceptionSpec),
            _ => None,
        };
        (extra & !(0xF << DEDUCE_TAG_SHIFT), region)
    }

    /// The valid [`DeductionExtra`] of a failed key's region record: a
    /// `Deduce`-step identity tagged with a region.
    pub fn tagged_ok(extra: u32) -> Option<DeductionExtra> {
        let (raw, region) = Self::split(extra);
        let d = DeductionExtra::decode(raw)?;
        (region.is_some() && d.step == DeductionStep::Deduce).then_some(d)
    }

    const fn bit(self) -> u8 {
        match self {
            Self::Neutral => 0,
            Self::Params => 1,
            Self::LeadingReturn => 2,
            Self::TrailingReturn => 4,
            Self::ExceptionSpec => 8,
        }
    }
}

/// The regions of the function type a `Deduce`-step substitution of the
/// explicit arguments into P covered (§18.14.12, WP-5001), tagged onto a
/// passed step's identity in `extra`'s top four bits ([`Self::tag`]): a
/// call or a conversion substitutes the parameter types and a leading
/// return type ([`Self::CALL`]), and the trailing return type when it
/// checks it, a declaration the whole type but its exception
/// specification ([`Self::WHOLE_NO_EXC`]), a target type or a template-id
/// without a call the whole type ([`Self::WHOLE`]). Every other step's
/// pass carries [`Self::NONE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeduceRegions(u8);

impl DeduceRegions {
    /// Not a `Deduce`-step pass.
    pub const NONE: Self = Self(0);
    /// The parameter types and a leading return type.
    pub const CALL: Self = Self(1 | 2);
    /// The whole function type but its exception specification.
    pub const WHOLE_NO_EXC: Self = Self(1 | 2 | 4);
    /// The whole function type.
    pub const WHOLE: Self = Self(1 | 2 | 4 | 8);
    /// The sets a `Deduce`-step pass carries.
    pub const PASSES: [Self; 3] = [Self::CALL, Self::WHOLE_NO_EXC, Self::WHOLE];

    /// This set with `region` added.
    #[must_use]
    pub const fn with(self, region: DeduceRegion) -> Self {
        Self(self.0 | region.bit())
    }

    /// Whether a pass that substituted these regions contradicts a failure
    /// in `region`: `Neutral` by any `Deduce`-step pass.
    pub const fn contains(self, region: DeduceRegion) -> bool {
        match region {
            DeduceRegion::Neutral => self.0 != 0,
            r => self.0 & r.bit() != 0,
        }
    }

    /// `extra` (a [`DeductionExtra`] encoding) tagged with this set.
    pub const fn tag(self, extra: u32) -> u32 {
        extra & !(0xF << DEDUCE_TAG_SHIFT) | (self.0 as u32) << DEDUCE_TAG_SHIFT
    }

    /// A tagged `extra` split into the [`DeductionExtra`] encoding and the
    /// set.
    pub const fn split(extra: u32) -> (u32, Self) {
        ((extra & !(0xF << DEDUCE_TAG_SHIFT)), Self((extra >> DEDUCE_TAG_SHIFT) as u8))
    }

    /// The valid [`DeductionExtra`] of a pass record: a `Deduce`-step
    /// identity tagged with one of [`Self::PASSES`], any other step's
    /// with [`Self::NONE`].
    pub fn tagged_ok(extra: u32) -> Option<DeductionExtra> {
        let (raw, set) = Self::split(extra);
        let d = DeductionExtra::decode(raw)?;
        let ok = if d.step == DeductionStep::Deduce {
            Self::PASSES.contains(&set)
        } else {
            set == Self::NONE
        };
        ok.then_some(d)
    }
}

/// A failed attempt's diagnostic id or a reason for failure without a diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
#[repr(transparent)]
pub struct FailReason(u16);

impl FailReason {
    /// The substituted arguments of a partial specialization differ.
    pub const MISMATCH: Self = Self(u16::MAX - 3);
    /// A constraint was not satisfied.
    pub const CONSTRAINT: Self = Self(u16::MAX - 2);
    /// A child substitution failed.
    pub const CHILD: Self = Self(u16::MAX - 1);
    /// A cached failure was replayed without its original diagnostic.
    pub const MEMO: Self = Self(u16::MAX);

    /// The first diagnostic trapped by this substitution.
    pub const fn diagnostic(diag: kiln_diag::DiagId) -> Self {
        const { assert!(kiln_diag::DiagId::ALL.len() <= FailReason::MISMATCH.0 as usize) };
        Self(diag as u16)
    }

    /// The diagnostic id when the reason records one.
    pub fn diag(self) -> Option<kiln_diag::DiagId> {
        kiln_diag::DiagId::ALL.get(usize::from(self.0)).copied()
    }

    /// Decode a carried diagnostic or reason.
    pub fn from_raw(raw: u16) -> Option<Self> {
        let reason = Self(raw);
        (raw >= Self::MISMATCH.0 || reason.diag().is_some()).then_some(reason)
    }

    /// The value stored in a carried failure point.
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// The stable diagnostic name or reason as the dump prints it.
    pub fn spelling(self) -> &'static str {
        match self {
            Self::MISMATCH => "mismatch",
            Self::CONSTRAINT => "constraint",
            Self::CHILD => "child",
            Self::MEMO => "memo",
            _ => self.diag().expect("valid substitution failure reason").name(),
        }
    }
}

/// The point at which a [`SubstOutcome::Failed`] key's attempt failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct SubstFail {
    /// The pattern entry of the failing name, when there is one.
    pub entry: Option<WrittenRefId>,
    /// A zero-based index into the key's delegations, or [`Self::NO_CHILD`].
    pub child: u16,
    /// The diagnostic or reason that ended the attempt.
    pub reason: FailReason,
}

impl SubstFail {
    /// Sentinel for a failure without a failed child.
    pub const NO_CHILD: u16 = u16::MAX;
}

/// Sentinel value for [`SubstKey::unaccounted_raw`]: no completeness account
/// is available for this key (e.g. its partial specialization was imported
/// without parse-time region spans; spec/ast.md §18.14, WP-4245).
pub const SUBST_NO_ACCOUNT: u16 = u16::MAX;

/// Maximum saturating value for [`SubstKey::unaccounted`] (`0xFFFE`;
/// `0xFFFF` is reserved for [`SUBST_NO_ACCOUNT`]).
pub const SUBST_UNACCOUNTED_MAX: u16 = u16::MAX - 1;

/// The keys one closure walk ([`WrittenRefs::subst_closures_charged`]) visits
/// before it reports every start charged.
pub const SUBST_CLOSURE_LIMIT: usize = 1024;

/// Which syntactic part of a template pattern a [`RegionSpan`] covers
/// (spec/ast.md §18.14, WP-4245).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
#[non_exhaustive]
pub enum RegionPart {
    /// A partial specialization's template argument list.
    Args = 0,
    /// A non-type template parameter's type in the innermost template-head.
    NttpType = 1,
    /// A template template parameter's own template-parameter-list.
    TtpParams = 2,
    /// An alias template's defining-type-id.
    AliasType = 3,
    /// A template parameter's default template argument.
    DefaultArg = 4,
    /// A concept's constraint-expression, or a declaration's head/trailing
    /// requires-clause or type-constraint.
    Constraint = 5,
    /// A function template's return type (leading, declarator-wrapped,
    /// conversion-type-id, or trailing return type; WP-4742).
    ReturnType = 6,
    /// A function template's parameter type (`index` = zero-based parameter
    /// position; WP-4742).
    ParamType = 7,
    /// A function template's exception specification (`noexcept(...)` or
    /// dynamic `throw(...)`; WP-4742).
    Noexcept = 8,
    /// A function template's conditional `explicit(...)` specifier (WP-4742).
    Explicit = 9,
    /// A class template pattern's base-clause (`: B1, B2`; WP-4986).
    BaseClause = 10,
    /// A dependent static data member's or variable template's initializer (WP-4996).
    VarInit = 11,
    /// A dependent `constexpr`/`consteval` function's body (WP-4996).
    ConstexprBody = 12,
    /// The declared type of a templated variable, static data member or
    /// variable template (selection coverage, §18.19; no key reads it).
    DeclType = 13,
    /// The written underlying type of a member enumeration of a class
    /// template (§18.19; no key reads it).
    EnumBase = 14,
    /// A function contract specifier's predicate (`index` = its position
    /// among the declaration's contract specifiers; §18.19; no key reads
    /// it).
    Contract = 15,
    /// A templated function definition's body, mem-initializers included
    /// (§18.19; no key reads it).
    Body = 16,
    /// The member-specification of a templated class definition (§18.19).
    Members = 17,
    /// A function parameter's written default argument (§18.19; no key reads it).
    FunctionDefault = 18,
    /// The type of a non-type template parameter in a class's template head
    /// that an out-of-class member declaration repeats (`index` = the head's
    /// template depth; §18.19; no key reads it).
    EnclosingNttpType = 19,
    /// A template template parameter's own list in a repeated class head
    /// (`index` as [`RegionPart::EnclosingNttpType`]).
    EnclosingTtpParams = 20,
    /// The requires-clause or a type-constraint of a repeated class head
    /// (`index` as [`RegionPart::EnclosingNttpType`]). After the two others:
    /// a placeholder type-constraint has the extent of its parameter's type,
    /// and the later part classifies the entry, as in the class's own head.
    EnclosingConstraint = 21,
    /// A requires-clause or a type-constraint of a function template one of
    /// whose constraints has no span (`index` as [`RegionPart::Constraint`]).
    /// Its satisfaction keys keep no account and no key reads this part. A
    /// guard that no known form reaches (§18.19).
    AbbreviatedConstraint = 22,
    /// The template arguments of a class template's partial specialization
    /// that the qualifier of an out-of-class declaration repeats
    /// (`template <class T> struct A<T, P<T>>::N {};`; `index` as
    /// [`RegionPart::EnclosingNttpType`]). A function or variable that is a
    /// member of the partial specialization itself has them as its own
    /// [`RegionPart::Args`].
    EnclosingArgs = 23,
}

impl RegionPart {
    /// The part of discriminant `b`.
    pub const fn from_u8(b: u8) -> Option<RegionPart> {
        match b {
            0 => Some(RegionPart::Args),
            1 => Some(RegionPart::NttpType),
            2 => Some(RegionPart::TtpParams),
            3 => Some(RegionPart::AliasType),
            4 => Some(RegionPart::DefaultArg),
            5 => Some(RegionPart::Constraint),
            6 => Some(RegionPart::ReturnType),
            7 => Some(RegionPart::ParamType),
            8 => Some(RegionPart::Noexcept),
            9 => Some(RegionPart::Explicit),
            10 => Some(RegionPart::BaseClause),
            11 => Some(RegionPart::VarInit),
            12 => Some(RegionPart::ConstexprBody),
            13 => Some(RegionPart::DeclType),
            14 => Some(RegionPart::EnumBase),
            15 => Some(RegionPart::Contract),
            16 => Some(RegionPart::Body),
            17 => Some(RegionPart::Members),
            18 => Some(RegionPart::FunctionDefault),
            19 => Some(RegionPart::EnclosingNttpType),
            20 => Some(RegionPart::EnclosingTtpParams),
            21 => Some(RegionPart::EnclosingConstraint),
            22 => Some(RegionPart::AbbreviatedConstraint),
            23 => Some(RegionPart::EnclosingArgs),
            _ => None,
        }
    }

    /// The part of an out-of-class member declaration that repeats this part
    /// of its class's template head ([temp.mem]/1) or a partial
    /// specialization's arguments (§18.19 "Copies of a class's head").
    pub const fn repeated(self) -> Option<RegionPart> {
        match self {
            RegionPart::NttpType => Some(RegionPart::EnclosingNttpType),
            RegionPart::TtpParams => Some(RegionPart::EnclosingTtpParams),
            RegionPart::Constraint => Some(RegionPart::EnclosingConstraint),
            RegionPart::Args => Some(RegionPart::EnclosingArgs),
            _ => None,
        }
    }

    /// Whether the part is a declaration's own requires-clause or
    /// type-constraint, with an account ([`RegionPart::Constraint`]) or
    /// without ([`RegionPart::AbbreviatedConstraint`]).
    pub const fn is_constraint(self) -> bool {
        matches!(self, RegionPart::Constraint | RegionPart::AbbreviatedConstraint)
    }

    /// Whether the part lies in a repeated class head or in the qualifier
    /// after it. Such a span says
    /// nothing about the declaration's own parts.
    pub const fn is_enclosing(self) -> bool {
        matches!(
            self,
            RegionPart::EnclosingNttpType
                | RegionPart::EnclosingTtpParams
                | RegionPart::EnclosingConstraint
                | RegionPart::EnclosingArgs
        )
    }

    /// Whether this part belongs to a substitution key of `kind`. The
    /// selection-coverage parts (`DeclType`, `EnumBase`, `Contract`, `Body`,
    /// `Members`, `FunctionDefault`, the `Enclosing` parts and
    /// `AbbreviatedConstraint`, §18.19) belong to none.
    pub const fn belongs_to(self, kind: SubstKind) -> bool {
        match kind {
            SubstKind::PartialMatch => {
                matches!(self, RegionPart::Args | RegionPart::NttpType | RegionPart::TtpParams)
            }
            SubstKind::Alias => matches!(self, RegionPart::AliasType | RegionPart::TtpParams),
            SubstKind::DefaultArg => matches!(self, RegionPart::DefaultArg),
            SubstKind::Satisfaction => matches!(self, RegionPart::Constraint),
            SubstKind::Deduction => matches!(
                self,
                RegionPart::NttpType
                    | RegionPart::TtpParams
                    | RegionPart::DefaultArg
                    | RegionPart::Constraint
                    | RegionPart::ReturnType
                    | RegionPart::ParamType
                    | RegionPart::Noexcept
                    | RegionPart::Explicit
            ),
            SubstKind::NttpType => matches!(self, RegionPart::NttpType),
            SubstKind::BaseClause => matches!(self, RegionPart::BaseClause),
            SubstKind::VarInit => matches!(self, RegionPart::VarInit),
            SubstKind::ConstexprBody => matches!(self, RegionPart::ConstexprBody),
        }
    }
}

/// One contiguous entry-id span `[lo, hi)` of a template pattern's
/// substitution region (spec/ast.md §18.14, WP-4245; 12 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct RegionSpan {
    /// Inclusive lower bound (raw `WrittenRefId::index()`).
    pub lo: u32,
    /// Exclusive upper bound (raw `WrittenRefId::index()`).
    pub hi: u32,
    /// Which syntactic part of the pattern this span covers.
    pub part: RegionPart,
    /// Parameter position for `NttpType`/`TtpParams`/`DefaultArg`/`ParamType`,
    /// or 0 for `Args`/others.
    pub index: u16,
}

impl RegionSpan {
    /// Whether `entry` is in the span.
    pub fn contains(&self, entry: WrittenRefId) -> bool {
        (self.lo as usize..self.hi as usize).contains(&entry.index())
    }
}

/// Whether a delegation edge on a substitution key was produced directly by
/// the key's own pattern substitution or recorded only because an attempt /
/// candidate bookkeeping path ran under it (spec/ast.md §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
pub enum DelegationRole {
    /// Direct sub-substitution produced by the key's own pattern evaluation
    /// (alias expansion, default template argument, NTTP type, satisfaction
    /// check, selected partial specialization, dependent value or base-clause
    /// read used by the key's bindings, or failed-child replay target).
    Produced = 0,
    /// Candidate attempt or bookkeeping edge (discarded `Deduction` or
    /// `PartialMatch` attempt, unselected partial, instantiation-propagated
    /// attempt event, charged placed child, or succeeded-deduction handoff).
    Attempt = 1,
}

impl DelegationRole {
    /// The role with discriminant `b`.
    pub const fn from_u8(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Produced),
            1 => Some(Self::Attempt),
            _ => None,
        }
    }

    /// Stable textual spelling of the role.
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::Produced => "produced",
            Self::Attempt => "attempt",
        }
    }

    /// Lattice join of two roles (`Produced | Attempt = Produced`).
    #[must_use]
    pub const fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Produced, _) | (_, Self::Produced) => Self::Produced,
            (Self::Attempt, Self::Attempt) => Self::Attempt,
        }
    }
}

/// Explicit delegation record persisted on a substitution key naming a
/// sub-substitution (alias expansion, default template argument, or
/// satisfaction check) that the key's substitution ran (spec/ast.md §18.14,
/// WP-4245 D1a).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct SubstDelegation {
    /// Kind of the target substitution or attempt.
    pub kind: SubstKind,
    /// Target template (first declaration): alias template, template owning
    /// the default parameter, or concept/constrained declaration.
    pub template: DeclId,
    /// Canonical arguments of the sub-substitution.
    pub args: ArgListId,
    /// `DefaultArg`'s parameter (`DeclId` raw), a `Deduction`'s [`DeductionExtra`], or 0.
    pub extra: u32,
}

impl SubstDelegation {
    /// The key identity of the target sub-substitution.
    pub fn identity(&self) -> SubstIdentity {
        SubstIdentity::new(self.kind, self.template, self.args, self.extra)
    }

    /// A `Deduction` delegation's identity payload.
    pub fn deduction(&self) -> Option<DeductionExtra> {
        if self.kind == SubstKind::Deduction { DeductionExtra::decode(self.extra) } else { None }
    }

    /// A `DefaultArg` or `NttpType` delegation's template parameter.
    pub fn parameter(&self) -> Option<DeclId> {
        if matches!(self.kind, SubstKind::DefaultArg | SubstKind::NttpType) {
            DeclId::try_new(self.extra)
        } else {
            None
        }
    }
}

/// Where a reuse of an instantiated entity reaches the caller events of its
/// instantiation (spec/ast.md §18.9.3, §18.14.12, WP-4987).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub enum InstReach {
    /// A class (or member class) or variable template specialization's
    /// definition or declaration: reached by completion linking.
    Definition,
    /// A variable template specialization's or static data member's
    /// initializer: reached when its definition is required again.
    Initializer,
    /// A function template specialization's or member function's
    /// definition: reached when it is required again.
    Body,
}

impl InstReach {
    /// The reach with byte `b` (`reach as u8`), as an image carries it.
    pub fn from_u8(b: u8) -> Option<Self> {
        [Self::Definition, Self::Initializer, Self::Body].get(usize::from(b)).copied()
    }
}

/// Event count above which an instantiation's caller-event list maintains a
/// hash set in `SubstTable::inst_caller_seen` for O(1) dedup (WP-4999).
pub(super) const INST_CALLER_HASH_THRESHOLD: usize = 16;

/// An attempt event recorded in an instantiation's caller-event set
/// (spec/ast.md §18.9.3, WP-4987, WP-4999).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub enum CallerEvent {
    /// A delegation to a committed attempt key.
    Edge(SubstDelegation),
    /// At least one attempt homed at this instantiation reached a lookup
    /// without committing a key (at most one per instantiation).
    Miss,
    /// A link to a nested or reused instantiation whose caller-event set is
    /// non-empty.
    Inst(DeclId, InstReach),
}

/// Explicit record naming a region entry of a member partial specialization
/// bound during instantiation of an enclosing class specialization, together
/// with that enclosing specialization's `DeclId` (spec/ast.md §18.14,
/// WP-4245 D7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct OuterBoundEntry {
    /// The pattern entry in the written partial's region.
    pub entry: WrittenRefId,
    /// The enclosing class specialization whose `specs()` row bound `entry`.
    pub spec: DeclId,
}

/// Completeness-account payload committed alongside a [`SubstKey`]
/// (spec/ast.md §18.14, WP-4245).
#[derive(Clone, Copy, Debug)]
pub struct SubstAccountCommit<'a> {
    /// Stored saturating unaccounted count (`0..=0xFFFE`), or
    /// [`SUBST_NO_ACCOUNT`] (`0xFFFF`) when no account is available.
    pub unaccounted: u16,
    /// Non-zero foreign row count (outside region spans, not `expanded`).
    pub foreign: u16,
    /// Non-zero key-scoped miss count.
    pub misses: u16,
    /// The matched declaration when it differs from `key.template` (e.g. a
    /// redeclaration of a partial specialization).
    pub region_decl: Option<DeclId>,
    /// Explicit delegation records for sub-substitutions run by this key.
    pub delegations: &'a [SubstDelegation],
    /// Role tag parallel to `delegations` (empty slice defaults every edge to
    /// [`DelegationRole::Produced`]; §18.14.12, WP-5479).
    pub delegation_roles: &'a [DelegationRole],
    /// Region entries positively marked not-reached on this key.
    pub not_reached: &'a [WrittenRefId],
    /// Region entries skipped after the failure point.
    pub after_failure: &'a [WrittenRefId],
    /// Failure point for a `Failed` key.
    pub failure: Option<SubstFail>,
    /// A carried divergence already included in the stored account.
    pub diverged: bool,
    /// Multi-reach region entries whose qualifying rows fell short of reaches.
    pub reach_short: &'a [WrittenRefId],
    /// What the substitution skipped; its `charged` count is already part of
    /// `unaccounted`.
    pub skips: SkipCommit<'a>,
}

impl Default for SubstAccountCommit<'_> {
    fn default() -> Self {
        Self {
            unaccounted: SUBST_NO_ACCOUNT,
            foreign: 0,
            misses: 0,
            region_decl: None,
            delegations: &[],
            delegation_roles: &[],
            not_reached: &[],
            after_failure: &[],
            failure: None,
            diverged: false,
            reach_short: &[],
            skips: SkipCommit::default(),
        }
    }
}

/// One completed substitution of a template pattern with concrete
/// arguments (spec/ast.md §18.14.1; 24 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct SubstKey {
    /// What was substituted.
    pub kind: SubstKind,
    /// How it completed.
    pub outcome: SubstOutcome,
    /// Saturating unaccounted count (`0..=0xFFFE`), or [`SUBST_NO_ACCOUNT`]
    /// (`0xFFFF`) when no account is available (occupies the 2 padding bytes
    /// after `outcome`, keeping `SubstKey` at 24 bytes).
    pub(crate) unaccounted: u16,
    /// The template (first declaration): the partial specialization, the
    /// constrained declaration or concept, the template whose parameter
    /// has the default, the alias template.
    pub template: DeclId,
    /// The canonical arguments (`Types::canonical_args`).
    pub args: ArgListId,
    /// The payload (0 = none): a `PartialMatch`'s deduced argument list
    /// (an [`ArgListId`]'s raw value), a `DefaultArg`'s parameter (a
    /// [`DeclId`]'s raw value), or a `Deduction`'s [`DeductionExtra`].
    pub extra: u32,
    /// The key's rows: start and length in the row table (the length
    /// may be 0).
    rows: (u32, u32),
}

impl SubstKey {
    /// The identity the key is interned by, including the parameter of
    /// a `DefaultArg` or the step of a `Deduction`.
    pub fn identity(&self) -> SubstIdentity {
        SubstIdentity::new(self.kind, self.template, self.args, self.extra)
    }

    /// The delegation that names this key ([`Self::identity`] as a
    /// [`SubstDelegation`]).
    pub fn delegation(&self) -> SubstDelegation {
        let extra = if matches!(
            self.kind,
            SubstKind::DefaultArg | SubstKind::Deduction | SubstKind::NttpType
        ) {
            self.extra
        } else {
            0
        };
        SubstDelegation { kind: self.kind, template: self.template, args: self.args, extra }
    }

    /// The number of the key's rows.
    #[inline]
    pub fn row_len(&self) -> u32 {
        self.rows.1
    }

    /// The saturating count of unaccounted items for this key (`0..=0xFFFE`),
    /// or `None` when no account is available (`0xFFFF`, `unaccounted=?`).
    #[inline]
    pub const fn unaccounted(&self) -> Option<u16> {
        if self.unaccounted == SUBST_NO_ACCOUNT { None } else { Some(self.unaccounted) }
    }

    /// The raw stored unaccounted field (`0xFFFF` = no account).
    #[inline]
    pub const fn unaccounted_raw(&self) -> u16 {
        self.unaccounted
    }

    /// A `PartialMatch`'s deduced argument list.
    pub fn deduced(&self) -> Option<ArgListId> {
        if self.kind == SubstKind::PartialMatch { ArgListId::try_new(self.extra) } else { None }
    }

    /// A `Deduction` key's identity payload.
    pub fn deduction(&self) -> Option<DeductionExtra> {
        if self.kind == SubstKind::Deduction { DeductionExtra::decode(self.extra) } else { None }
    }

    /// A `DefaultArg` or `NttpType` key's template parameter.
    pub fn parameter(&self) -> Option<DeclId> {
        if matches!(self.kind, SubstKind::DefaultArg | SubstKind::NttpType) {
            DeclId::try_new(self.extra)
        } else {
            None
        }
    }
}

/// The identity of a substitution key: (kind, template, canonical
/// arguments, the `DefaultArg`/`NttpType` parameter, `Deduction` payload, or 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubstIdentity(u8, DeclId, ArgListId, u32);

impl SubstIdentity {
    /// The identity of a key of `kind` with these fields (`extra` kept
    /// for a `DefaultArg`, `NttpType`, or `Deduction`).
    pub fn new(kind: SubstKind, template: DeclId, args: ArgListId, extra: u32) -> Self {
        let extra =
            if matches!(kind, SubstKind::DefaultArg | SubstKind::Deduction | SubstKind::NttpType) {
                extra
            } else {
                0
            };
        SubstIdentity(kind as u8, template, args, extra)
    }
}

/// What one dependent entry of a key's pattern bound to under the key
/// (spec/ast.md §18.14.2): a [`SpecRef`] without `spec` (32 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct SubstRef {
    /// The pattern's entry (in the main table, `DEPENDENT`).
    pub entry: WrittenRefId,
    /// The declaration the name denotes under the key.
    pub entity: Option<DeclId>,
    /// What lookup found, when it differs from `entity`.
    pub found: Option<DeclId>,
    /// The argument-dependent set of a call's lookup (§18.7.4).
    pub adl: Option<AdlSetId>,
    /// The using-directive ordinary lookup found the selected declaration
    /// through at the pattern's definition (§18.7.3).
    pub udir: Option<DeclId>,
    /// The lookup-context (naming) class ([class.access.base]/5, canonical
    /// first declaration) for a resolved `Member` or `Qualified` lookup in
    /// a class, else `None` (§18.9.1, §18.14.2).
    pub naming_class: Option<DeclId>,
    /// The interned lookup names and routes (§18.16).
    pub routes: Option<RouteSetId>,
    /// [`SpecRef::flags`]'s bits, with [`SUBST_DEPENDENT`] and
    /// [`SUBST_EXPANDED`].
    pub flags: u8,
    /// How lookup found the name (§18.7.2).
    pub how: RefLookup,
}

impl SubstRef {
    /// The row of `r` without its specialization.
    pub fn of_spec(r: &SpecRef) -> SubstRef {
        SubstRef {
            entry: r.entry,
            entity: r.entity,
            found: r.found,
            adl: r.adl,
            udir: r.udir,
            naming_class: r.naming_class,
            routes: r.routes,
            flags: r.flags,
            how: r.how,
        }
    }

    /// The `how` the dump leaves out (spec/ast.md §18.7.5), with the
    /// qualifier of the pattern entry `r`.
    pub fn default_how(&self, r: &WrittenRef) -> RefLookup {
        WrittenRef { entity: self.entity, flags: self.flags, ..*r }.default_how()
    }
}

/// [`SubstRef::flags`]: the entry was substituted under the key and is
/// still dependent (its name is resolved by a later substitution); no
/// entity, `how` `None`.
pub const SUBST_DEPENDENT: u8 = 1;

/// [`SubstRef::flags`]: the row's entry is not written in the key's own
/// template. It was reached through an alias template-id that the key's
/// pattern keeps only as its expansion ([temp.alias]/2).
pub const SUBST_EXPANDED: u8 = 64;

/// What one slot of a key's root holds (spec/ast.md §18.14.10).
/// A partial match's argument slots precede its non-type template parameter
/// type slots. More tags may be added for other kinds of keys.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
pub enum RootTag {
    /// The substitution never reached the slot.
    NotReached = 0,
    /// The slot's substitution failed.
    Failed = 1,
    /// An expression ([`ExprId`]).
    Expr = 2,
    /// A type ([`QualType`]).
    Type = 3,
    /// A template argument list ([`ArgListId`], interned, not
    /// canonical).
    Args = 4,
}

impl RootTag {
    /// The tag of discriminant `b`.
    pub fn from_u8(b: u8) -> Option<RootTag> {
        match b {
            0 => Some(RootTag::NotReached),
            1 => Some(RootTag::Failed),
            2 => Some(RootTag::Expr),
            3 => Some(RootTag::Type),
            4 => Some(RootTag::Args),
            _ => None,
        }
    }
}

/// One slot of a key's root (spec/ast.md §18.14.10; 12 bytes): a handle
/// on what the key's substitution built for one place of its pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct RootSlot {
    /// What the slot holds.
    pub tag: RootTag,
    /// The handle's raw id (0 for `NotReached` and `Failed`).
    a: u32,
    /// For `NotReached`, a count of dependent lookups in a short-circuited
    /// constraint atom. Zero in the other slots.
    b: u32,
}

impl RootSlot {
    /// A slot the substitution never reached.
    pub const NOT_REACHED: RootSlot = RootSlot { tag: RootTag::NotReached, a: 0, b: 0 };
    /// A slot whose substitution failed.
    pub const FAILED: RootSlot = RootSlot { tag: RootTag::Failed, a: 0, b: 0 };

    /// An atom skipped by constraint short-circuiting, with the number of
    /// its dependent written lookups whose source ranges can be identified.
    pub fn short_circuited(lookup_count: u32) -> RootSlot {
        RootSlot { tag: RootTag::NotReached, a: 0, b: lookup_count }
    }

    /// A census count for a skipped constraint atom, not a completeness exemption.
    pub fn short_circuited_lookups(&self) -> u32 {
        if self.tag == RootTag::NotReached { self.b } else { 0 }
    }

    /// A slot holding argument list `l`.
    pub fn args(l: ArgListId) -> RootSlot {
        RootSlot { tag: RootTag::Args, a: l.raw(), b: 0 }
    }

    /// A slot holding expression `e`.
    pub fn expr(e: ExprId) -> RootSlot {
        RootSlot { tag: RootTag::Expr, a: e.raw(), b: 0 }
    }

    /// A slot holding type `q`.
    pub fn ty(q: QualType) -> RootSlot {
        RootSlot { tag: RootTag::Type, a: q.raw(), b: 0 }
    }

    /// The argument list of an `Args` slot.
    pub fn as_args(&self) -> Option<ArgListId> {
        (self.tag == RootTag::Args).then(|| ArgListId::try_new(self.a)).flatten()
    }

    /// The expression of an `Expr` slot.
    pub fn as_expr(&self) -> Option<ExprId> {
        (self.tag == RootTag::Expr).then(|| ExprId::try_new(self.a)).flatten()
    }

    /// The type of a `Type` slot.
    pub fn as_type(&self) -> Option<QualType> {
        (self.tag == RootTag::Type).then(|| QualType::from_raw(self.a)).flatten()
    }

    /// The handle's raw id (0 for `NotReached` and `Failed`).
    pub fn raw(&self) -> u32 {
        self.a
    }

    /// The slot with tag `tag` and raw handle `a` (an image's or a
    /// snapshot's), unchecked: the reader validates the handle.
    pub fn from_raw(tag: RootTag, a: u32) -> RootSlot {
        RootSlot { tag, a, b: 0 }
    }

    /// The raw auxiliary word, zero except for short-circuit census counts.
    pub fn reserved(&self) -> u32 {
        self.b
    }
}

fn dump_names<'a>(ast: &'a crate::Ast, sm: &'a SourceManager) -> crate::diag_names::DiagNames<'a> {
    crate::diag_names::DiagNames::new(ast, Some(sm), 22)
        .closures_as_lambda()
        .exact_floats()
        .basename_locations()
}

#[expect(clippy::disallowed_methods, reason = "position: written-refs dump output")]
pub(crate) fn dump_position(
    sm: &SourceManager,
    main: Option<FileId>,
    loc: Loc,
) -> (String, String) {
    match sm.line_col(sm.spelling_loc(loc)) {
        Some(lc) if Some(lc.file) == main => (String::new(), format!("{}:{}", lc.line, lc.col)),
        Some(lc) => {
            let name = sm.file_name(lc.file);
            let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
            (format!("{base}:"), format!("{}:{}", lc.line, lc.col))
        }
        None => (String::new(), "?".to_owned()),
    }
}

impl WrittenRefs {
    /// True when names are recorded.
    #[inline]
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Turns recording on or off (entries already made stay).
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// Makes [`dump`](Self::dump) prefix each line with the raw location
    /// of the name's start (`KILN_WREF_RAW`, a developer switch).
    pub fn set_raw_dump(&mut self, raw: bool) {
        self.raw_dump = raw;
    }

    /// Makes [`dump`](Self::dump) print each key's spelling lines
    /// (§18.14.13, `-fkiln-dump-written-ref-spellings`).
    pub fn set_spelling_dump(&mut self, on: bool) {
        self.subst.spelling_dump = on;
    }

    /// Makes [`Self::dump`] print the files and namespaces of each key with
    /// skipped places (`-fkiln-dump-key-entities`, spec/ast.md §18.14.15).
    pub fn set_entity_dump(&mut self, on: bool) {
        self.subst.entity_dump = on;
    }

    /// The sources this table has no entries for although it is on
    /// (§18.10.3): empty when every name the compilation saw was recorded.
    pub fn unrecorded(&self) -> &[Unrecorded] {
        &self.unrecorded
    }

    /// Notes that the names of `u` were not recorded (nothing when off:
    /// an unrecorded table exposes nothing).
    pub fn note_unrecorded(&mut self, u: Unrecorded) {
        if self.on {
            self.unrecorded.push(u);
        }
    }

    /// Narrows the last [`Unrecorded::Prefix`] row to the `files` the
    /// snapshot's source manager held, once the restoring compilation
    /// knows it (it enters its own files around the restore).
    pub fn set_prefix_files(&mut self, files: u32) {
        if let Some(Unrecorded::Prefix { files: f } | Unrecorded::PrefixKeys { files: f }) = self
            .unrecorded
            .iter_mut()
            .rev()
            .find(|u| matches!(u, Unrecorded::Prefix { .. } | Unrecorded::PrefixKeys { .. }))
        {
            *f = files;
        }
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry `id`.
    pub fn get(&self, id: WrittenRefId) -> &WrittenRef {
        &self.entries[id.index()]
    }

    /// The `(WrittenRefId, &WrittenRef)` at raw index `index`, if in bounds.
    #[inline]
    pub fn entry_id_at(&self, index: usize) -> Option<(WrittenRefId, &WrittenRef)> {
        self.entries.get(index).map(|r| (WrittenRefId::from_index(index), r))
    }

    /// The contiguous slice of entries in `range`, clamped to the table.
    pub fn slice(&self, range: std::ops::Range<usize>) -> &[WrittenRef] {
        let hi = range.end.min(self.entries.len());
        let lo = range.start.min(hi);
        &self.entries[lo..hi]
    }

    /// Iterates `(WrittenRefId, &WrittenRef)` for entries from `start` to the
    /// end of the table in O(1) setup time (direct slice indexing, no
    /// `Iterator::skip` walk).
    pub fn iter_from(&self, start: usize) -> impl Iterator<Item = (WrittenRefId, &WrittenRef)> {
        let lo = start.min(self.entries.len());
        self.entries[lo..]
            .iter()
            .enumerate()
            .map(move |(offset, r)| (WrittenRefId::from_index(lo + offset), r))
    }

    /// Monotone counter incremented whenever [`Self::truncate`] drops entries
    /// from the main table (transient).
    pub fn entries_truncation_gen(&self) -> u64 {
        self.entries_truncation_gen
    }

    /// Records the half-open range `start..end` of `entries` belonging to
    /// friend template-head `head` (spec/ast.md §23.4, §18; WP-3782).
    /// No-op when recording is off.
    pub fn record_friend_head_refs(&mut self, head: TemplateParamListId, start: u32, end: u32) {
        if !self.on {
            return;
        }
        let hi = (end as usize).min(self.entries.len()) as u32;
        let lo = start.min(hi);
        let len = hi - lo;
        let at = match self.friend_head_refs.last() {
            Some(&(h, _, _)) if h < head => self.friend_head_refs.len(),
            _ => self.friend_head_refs.partition_point(|&(h, _, _)| h < head),
        };
        if let Some(slot) = self.friend_head_refs.get_mut(at)
            && slot.0 == head
        {
            *slot = (head, lo, len);
        } else {
            self.friend_head_refs.insert(at, (head, lo, len));
        }
    }

    /// Associates instantiated friend template-head `to` with the same
    /// written-reference range as pattern head `from` (spec/ast.md §23.4;
    /// WP-3782). No-op when recording is off or `from` has no range.
    pub fn alias_friend_head_refs(&mut self, from: TemplateParamListId, to: TemplateParamListId) {
        if !self.on || from == to {
            return;
        }
        if let Some((start, len)) = self.friend_head_range(from) {
            self.record_friend_head_refs(to, start, start + len);
        }
    }

    /// The `(start, len)` range in `entries` recorded for friend template-head
    /// `head`, if any (spec/ast.md §23.4; WP-3782).
    pub fn friend_head_range(&self, head: TemplateParamListId) -> Option<(u32, u32)> {
        let at = self.friend_head_refs.binary_search_by_key(&head, |&(h, _, _)| h).ok()?;
        let (_, start, len) = self.friend_head_refs[at];
        Some((start, len))
    }

    /// All recorded friend template-head ranges, sorted by
    /// `TemplateParamListId`.
    pub fn friend_head_refs_rows(&self) -> &[(TemplateParamListId, u32, u32)] {
        &self.friend_head_refs
    }

    /// Every entry with its id, in recording order.
    pub fn iter(&self) -> impl Iterator<Item = (WrittenRefId, &WrittenRef)> + '_ {
        self.entries.iter().enumerate().map(|(i, r)| (WrittenRefId::from_index(i), r))
    }

    /// The `UsingDirective` entries, in table order (WP-5136). Collected by
    /// one pass on first use and shared by later calls; collected again,
    /// uncached, when the table has grown since.
    pub(crate) fn using_directive_rows(&self) -> std::borrow::Cow<'_, [WrittenRefId]> {
        let collect = || {
            self.iter()
                .filter(|(_, r)| r.role == RefRole::UsingDirective)
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        let (len, rows) = self.udir_rows.get_or_init(|| (self.len(), collect()));
        if *len == self.len() {
            std::borrow::Cow::Borrowed(rows)
        } else {
            std::borrow::Cow::Owned(collect())
        }
    }

    /// The `NamespaceAlias` entries, in table order. Collected by one pass on
    /// first use and shared by later calls; collected again, uncached, when
    /// the table has grown since.
    pub(crate) fn namespace_alias_rows(&self) -> std::borrow::Cow<'_, [WrittenRefId]> {
        let collect = || {
            self.iter()
                .filter(|(_, r)| r.role == RefRole::NamespaceAlias)
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        let (len, rows) = self.ns_alias_rows.get_or_init(|| (self.len(), collect()));
        if *len == self.len() {
            std::borrow::Cow::Borrowed(rows)
        } else {
            std::borrow::Cow::Owned(collect())
        }
    }

    /// The redeclaration, specialization, explicit-instantiation directive, or
    /// `Friend` declaration written at `id`. For an explicit instantiation,
    /// this names the directive's own written declaration or redeclaration
    /// (carrying its enclosing `lexical_ctx`, `written_ns`, and extent;
    /// `ast.first(d)` gives the canonical specialization or member that keys
    /// `explicit_inst_qualifiers`). No link is inferred from the referenced
    /// entity or lexical holder.
    pub fn declared(&self, id: WrittenRefId) -> Option<DeclId> {
        self.declared.get(&id).copied()
    }

    /// Associates a declarative entry with its written declaration.
    pub fn set_declared(&mut self, id: WrittenRefId, declared: DeclId) {
        if self.on && self.entries.get(id.index()).is_some_and(|r| r.role.supports_declared()) {
            self.declared.insert(id, declared);
            self.declared_max_owner = self.declared_max_owner.max(declared.index());
        }
    }

    /// The primary destructor `Member` (or `Expr` for `X::~X()`) entry that
    /// companion destructor `Type` row `companion` belongs to (spec/ast.md
    /// §18.4, WP-4721). Returns `None` for genuine pseudo-destructor `Type`
    /// terminals (`p->~T()`, `p->N::T::~T()` on a scalar or dependent type)
    /// and every other entry.
    pub fn dtor_primary(&self, companion: WrittenRefId) -> Option<WrittenRefId> {
        let at = self.dtor_companions.binary_search_by_key(&companion, |&(c, _)| c).ok()?;
        Some(self.dtor_companions[at].1)
    }

    /// The companion destructor `Type` entry of primary destructor `Member`
    /// (or `Expr`) row `primary`, if one was recorded (spec/ast.md §18.4,
    /// WP-4721).
    pub fn dtor_companion(&self, primary: WrittenRefId) -> Option<WrittenRefId> {
        let at = self.dtor_companions.binary_search_by_key(&primary, |&(_, p)| p).ok()?;
        Some(self.dtor_companions[at].0)
    }

    /// True when `id` is a companion destructor `Type` row linked to a primary
    /// class destructor row ([`Self::dtor_primary`]).
    #[inline]
    pub fn is_dtor_companion(&self, id: WrittenRefId) -> bool {
        self.dtor_primary(id).is_some()
    }

    /// All `(companion, primary)` destructor-companion links, strictly sorted
    /// by `companion` (and by `primary`, with `primary < companion`).
    pub fn dtor_companions(&self) -> &[(WrittenRefId, WrittenRefId)] {
        &self.dtor_companions
    }

    /// Links companion destructor `Type` row `companion` to its primary
    /// destructor `Member`/`Expr` row `primary` (spec/ast.md §18.4, WP-4721).
    /// No-op when recording is off or roles/ordering do not satisfy the
    /// companion invariant.
    pub fn set_dtor_companion(&mut self, companion: WrittenRefId, primary: WrittenRefId) {
        if !self.on || primary >= companion {
            return;
        }
        let valid = self.entries.get(companion.index()).is_some_and(|r| r.role == RefRole::Type)
            && self.entries.get(primary.index()).is_some_and(|r| r.role.supports_dtor_primary());
        if !valid {
            return;
        }
        if self.dtor_companions.last().is_none_or(|&(c, p)| c < companion && p < primary) {
            self.dtor_companions.push((companion, primary));
        } else if let Err(at) = self.dtor_companions.binary_search_by_key(&companion, |&(c, _)| c) {
            let prev_ok = at == 0 || self.dtor_companions[at - 1].1 < primary;
            let next_ok = at == self.dtor_companions.len() || primary < self.dtor_companions[at].1;
            if prev_ok && next_ok {
                self.dtor_companions.insert(at, (companion, primary));
            }
        }
    }

    /// True when entry `id` names the operand of a `^^`: its last name, or
    /// the name of its type-specifier when the operand is a type-id
    /// (spec/ast.md §18.4.1, WP-5560). The role, entity and routes of the
    /// entry are those of the name without the `^^`; its lookup is that of
    /// [expr.reflect]: a function or variable hides a namespace, and a
    /// using-declaration is not reflected. An entry per specialization has
    /// the mark of its pattern's entry ([`SpecRef::entry`]).
    #[inline]
    pub fn is_reflect_operand(&self, id: WrittenRefId) -> bool {
        self.reflect_operands.binary_search(&id).is_ok()
    }

    /// Every entry that names the operand of a `^^`, ascending.
    pub fn reflect_operands(&self) -> &[WrittenRefId] {
        &self.reflect_operands
    }

    /// Marks `id` as the name of a `^^` operand. No-op when recording is off
    /// or the entry's role names no operand ([`RefRole::names_reflect_operand`]).
    pub fn set_reflect_operand(&mut self, id: WrittenRefId) {
        let valid = self.entries.get(id.index()).is_some_and(|r| r.role.names_reflect_operand());
        if !self.on || !valid {
            return;
        }
        if self.reflect_operands.last().is_none_or(|&l| l < id) {
            self.reflect_operands.push(id);
        } else if let Err(at) = self.reflect_operands.binary_search(&id) {
            self.reflect_operands.insert(at, id);
        }
    }

    /// Notes that entry `id`, newer than every entry noted before, names the
    /// tag of an elaborated-type-specifier (`struct S *p;`) and therefore has
    /// no route set (spec/ast.md §18.16.1, WP-5689).
    pub fn note_elaborated_tag(&mut self, id: WrittenRefId) {
        debug_assert!(self.elaborated_tags.last().is_none_or(|&last| last < id));
        self.elaborated_tags.push(id);
    }

    /// Whether entry `id` was noted by [`Self::note_elaborated_tag`], in this
    /// unit or in the one that a PCH or module image comes from.
    pub fn is_elaborated_tag(&self, id: WrittenRefId) -> bool {
        self.elaborated_tags.binary_search(&id).is_ok()
    }

    /// The entries of [`Self::is_elaborated_tag`], ascending.
    pub fn elaborated_tags(&self) -> &[WrittenRefId] {
        &self.elaborated_tags
    }

    /// Whether `kind` can be a canonical text owner of a function-prototype
    /// `ParmVar` (spec/ast.md §18.3.2, WP-4702): a real declaration, never a
    /// `ParmVar` and never a non-owning lexical scope (`TranslationUnit`,
    /// `Namespace`, `LinkageSpec`, `Export`, `RequiresExprBody`).
    #[inline]
    pub const fn is_valid_prototype_param_owner_kind(kind: crate::decl::DeclKind) -> bool {
        use crate::decl::DeclKind as K;
        !matches!(
            kind,
            K::ParmVar
                | K::TranslationUnit
                | K::Namespace
                | K::LinkageSpec
                | K::Export
                | K::RequiresExprBody
        )
    }

    /// Inserts or updates `(param, owner)` in `proto_param_owners`, keeping
    /// the table strictly sorted by `param`.
    fn insert_prototype_param_owner(&mut self, param: DeclId, owner: DeclId) {
        if self.proto_param_owners.last().is_none_or(|&(last, _)| last < param) {
            self.proto_param_owners.push((param, owner));
        } else {
            match self.proto_param_owners.binary_search_by_key(&param, |&(p, _)| p) {
                Ok(i) => self.proto_param_owners[i].1 = owner,
                Err(i) => self.proto_param_owners.insert(i, (param, owner)),
            }
        }
    }

    /// Records a newly created function-prototype `ParmVar` (spec/ast.md
    /// §18.3.2, WP-4702). When `owner` is `Some(d)`, `d` is an active
    /// non-scope, non-`ParmVar` declaration; when `owner` is `None`, the
    /// parameter is held pending until a real declaration claims it (and
    /// never published if unclaimed). No-op when recording is off.
    pub fn note_prototype_param(&mut self, param: DeclId, owner: Option<DeclId>) {
        if !self.on {
            return;
        }
        if let Some(owner) = owner {
            if let Ok(i) = self.pending_proto_params.binary_search(&param) {
                self.pending_proto_params.remove(i);
            }
            self.insert_prototype_param_owner(param, owner);
        } else if self.pending_proto_params.last().is_none_or(|&last| last < param) {
            self.pending_proto_params.push(param);
        } else if let Err(i) = self.pending_proto_params.binary_search(&param) {
            self.pending_proto_params.insert(i, param);
        }
    }

    /// Non-`ParmVar`, non-scope declaration `owner`, whose text started when
    /// the declaration count was `decls`, claims every function-prototype
    /// `ParmVar` created after `decls` that is either pending or whose
    /// current owner existed at or before `decls` (spec/ast.md §18.3.2,
    /// WP-4702).
    pub fn claim_prototype_params(&mut self, decls: u32, owner: DeclId) {
        if !self.on {
            return;
        }
        for &mut (param, ref mut cur) in self.proto_param_owners.iter_mut().rev() {
            if param.index() <= decls {
                break;
            }
            if cur.index() <= decls {
                *cur = owner;
            }
        }
        let split = self.pending_proto_params.partition_point(|&p| p.index() <= decls);
        if split < self.pending_proto_params.len() {
            let mut claimed = self.pending_proto_params.split_off(split);
            for param in claimed.drain(..) {
                self.insert_prototype_param_owner(param, owner);
            }
        }
    }

    /// The canonical text-owning declaration of a function-prototype
    /// `ParmVar` `param` (spec/ast.md §18.3.2, WP-4702).
    ///
    /// A parameter of a function type that does not declare a function or
    /// lambda (default template arguments, template parameter types, alias
    /// targets, typedefs, callback fields, nested function-pointer
    /// parameters, partial specialization patterns, etc.) claims the written
    /// references inside its own parameter-declaration, while its AST `ctx`
    /// remains the surrounding lexical scope. This link names the canonical
    /// non-`ParmVar` declaration whose source text holds the prototype (for a
    /// template, its templated pattern declaration, matching `enclosing`).
    /// Returns `None` for non-prototype declarations (including real function
    /// and lambda parameters, whose `ctx` is already their function) or when
    /// recording is off.
    pub fn prototype_param_owner(&self, param: DeclId) -> Option<DeclId> {
        let at = self.proto_param_owners.binary_search_by_key(&param, |&(p, _)| p).ok()?;
        Some(self.proto_param_owners[at].1)
    }

    /// All recorded `(prototype_param, text_owner)` links, sorted by `param`.
    pub fn prototype_param_owners(&self) -> &[(DeclId, DeclId)] {
        &self.proto_param_owners
    }

    /// Records the specialization row owner `owner` returned by
    /// `written_spec_row()` when instantiating member template non-type
    /// parameter `param`'s dependent default expression (WP-5037).
    pub fn note_member_default_spec_owner(&mut self, param: DeclId, owner: DeclId) {
        if !self.on || param == owner {
            return;
        }
        if self.member_default_spec_owners.last().is_none_or(|&(last, _)| last < param) {
            self.member_default_spec_owners.push((param, owner));
        } else {
            match self.member_default_spec_owners.binary_search_by_key(&param, |&(p, _)| p) {
                Ok(i) => self.member_default_spec_owners[i].1 = owner,
                Err(i) => self.member_default_spec_owners.insert(i, (param, owner)),
            }
        }
    }

    /// The specialization row owner recorded for instantiated member template
    /// non-type parameter `param`, if any (WP-5037).
    pub fn member_default_spec_owner(&self, param: DeclId) -> Option<DeclId> {
        let at = self.member_default_spec_owners.binary_search_by_key(&param, |&(p, _)| p).ok()?;
        Some(self.member_default_spec_owners[at].1)
    }

    /// All recorded `(member_nttp, spec_owner)` links, sorted by `param`.
    pub fn member_default_spec_owners(&self) -> &[(DeclId, DeclId)] {
        &self.member_default_spec_owners
    }

    /// The canonical text-owning declaration for `decl`: its
    /// [`prototype_param_owner`](Self::prototype_param_owner) when `decl` is
    /// a recorded function-prototype `ParmVar`, else `decl` itself.
    pub fn text_owner(&self, decl: DeclId) -> DeclId {
        self.prototype_param_owner(decl).unwrap_or(decl)
    }

    /// The entries in `range` with their ids, in recording order.
    pub fn iter_range(
        &self,
        range: std::ops::Range<usize>,
    ) -> impl Iterator<Item = (WrittenRefId, &WrittenRef)> + '_ {
        let start = range.start;
        self.slice(range)
            .iter()
            .enumerate()
            .map(move |(i, r)| (WrittenRefId::from_index(start + i), r))
    }

    /// The entries whose `enclosing` is `d` (an entry a declarator group
    /// shares is enclosed by the group's first declaration only; see
    /// [`holders`](Self::holders)).
    pub fn enclosed_by(&self, d: DeclId) -> impl Iterator<Item = (WrittenRefId, &WrittenRef)> + '_ {
        self.iter().filter(move |(_, r)| r.enclosing == Some(d))
    }

    /// Appends `r`; `None` (and nothing recorded) when off. A qualifier
    /// from [`global_link`](Self::global_link) is stored as
    /// [`RefQualifier::GLOBAL`], with its `::` as the entry's lead, one
    /// from [`specifier_link`](Self::specifier_link) as
    /// [`RefQualifier::SPECIFIER`], with the specifier's first token.
    pub fn push(&mut self, r: WrittenRef) -> Option<WrittenRefId> {
        self.push_marked(r, MARK_NO_CONTEXT)
    }

    /// [`push`](Self::push) with the entry's stored lookup-time mark `w`
    /// (§18.17; kept only while marks are on).
    pub fn push_marked(&mut self, mut r: WrittenRef, w: u32) -> Option<WrittenRefId> {
        if !self.on {
            return None;
        }
        let link = r.qualifier;
        let key = link.colon();
        let qualifier = link.link();
        let tok = key.and_then(|k| self.colons.get(k).copied());
        match qualifier {
            QualLink::Global => r.qualifier = RefQualifier::GLOBAL,
            QualLink::Specifier => r.qualifier = RefQualifier::SPECIFIER,
            QualLink::None | QualLink::Entry(_) => {}
        }
        self.entries.push(r);
        self.push_mark(w);
        let id = WrittenRefId::from_index(self.entries.len() - 1);
        if let Some(c) = tok {
            let (colon, spec, spec_namespace) = if qualifier == QualLink::Specifier {
                let ns = key.and_then(|k| self.specifier_namespaces.get(&k).copied());
                (Loc::INVALID, c, ns)
            } else {
                (c, Loc::INVALID, None)
            };
            let none = Loc::INVALID;
            let l = RefLead {
                entry: id,
                colon,
                tilde: none,
                spec,
                close: none,
                langle: none,
                rangle: none,
                expr: none,
                spec_namespace,
            };
            self.leads.push(l);
        }
        Some(id)
    }

    /// The qualifier link of a leading `::` at `colon` (spec/ast.md
    /// §18.11.2): an entry made with it has [`RefQualifier::GLOBAL`] and
    /// [`global_colon`](Self::global_colon) `colon`. Off, plain
    /// [`RefQualifier::GLOBAL`].
    pub fn global_link(&mut self, colon: Loc) -> RefQualifier {
        let k = self.colons.len() as u32;
        if !self.on || k >= SPEC_BIT {
            return RefQualifier::GLOBAL;
        }
        self.colons.push(colon);
        RefQualifier(GLOBAL_BIT | k)
    }

    /// The qualifier link of a `decltype(...)::` or splice specifier
    /// whose first token is `first` (spec/ast.md §18.11.2, WP-2828): an
    /// entry made with it (the component after the specifier) has
    /// [`RefQualifier::SPECIFIER`] and [`specifier_lo`](Self::specifier_lo)
    /// `first`. Off, plain [`RefQualifier::SPECIFIER`].
    pub fn specifier_link(&mut self, first: Loc) -> RefQualifier {
        let k = self.colons.len() as u32;
        if !self.on || k >= SPEC_BIT - 2 {
            return RefQualifier::SPECIFIER;
        }
        self.colons.push(first);
        RefQualifier(GLOBAL_BIT | SPEC_BIT | k)
    }

    /// The qualifier link of a resolved namespace splice at `first`.
    /// Entries following the specifier record the namespace `ns`.
    pub fn specifier_link_in_namespace(&mut self, first: Loc, ns: DeclId) -> RefQualifier {
        let link = self.specifier_link(first);
        if let Some(key) = link.colon() {
            self.specifier_namespaces.insert(key, ns);
        }
        link
    }

    /// Associates a resolved class with a type-valued specifier link
    /// while the parser still holds its location.
    pub fn note_specifier_class(&mut self, link: RefQualifier, class: DeclId) {
        if link.link() == QualLink::Specifier
            && let Some(key) = link.colon()
        {
            self.specifier_classes.insert(key, class);
        }
    }

    /// The class reached by a parse-time type-valued specifier link.
    pub fn specifier_class(&self, link: RefQualifier) -> Option<DeclId> {
        if link.link() != QualLink::Specifier {
            return None;
        }
        link.colon().and_then(|key| self.specifier_classes.get(&key).copied())
    }

    /// Records that a parse-time qualifier link denotes a dependent type.
    pub fn note_dependent_type_qualifier(&mut self, link: RefQualifier) {
        if self.on && (matches!(link.link(), QualLink::Entry(_)) || link.colon().is_some()) {
            self.dependent_type_qualifiers.insert(link);
        }
    }

    /// Whether the parse-time qualifier link denotes a dependent type.
    pub fn is_dependent_type_qualifier(&self, link: RefQualifier) -> bool {
        self.dependent_type_qualifiers.contains(&link)
    }

    /// Notes that entry `id` names a destructor whose `~` is at `tilde`
    /// (its `range` is the class name's, §18.11.2).
    pub fn set_tilde(&mut self, id: WrittenRefId, tilde: Loc) {
        self.set_lead(id, None, Some(tilde), None);
    }

    /// Notes that the `operator` entry `id` (a `[` or `(`) is closed by
    /// the `]` or `)` at `close` (spec/ast.md §18.13).
    pub fn set_close(&mut self, id: WrittenRefId, close: Loc) {
        self.set_lead(id, None, None, Some(close));
    }

    /// Sets the leading `::` (an entry whose qualifier is
    /// [`RefQualifier::GLOBAL`]), the `~` and the closing token of entry
    /// `id`, each when given (a carried table's, §18.10).
    pub fn set_lead(
        &mut self,
        id: WrittenRefId,
        colon: Option<Loc>,
        tilde: Option<Loc>,
        close: Option<Loc>,
    ) {
        let l = self.lead_mut(id);
        if let Some(c) = colon {
            l.colon = c;
        }
        if let Some(t) = tilde {
            l.tilde = t;
        }
        if let Some(c) = close {
            l.close = c;
        }
    }

    /// Sets the specifier's first token of entry `id`, whose qualifier
    /// is [`RefQualifier::SPECIFIER`] (a carried table's, §18.10).
    pub fn set_specifier_lo(&mut self, id: WrittenRefId, first: Loc) {
        self.lead_mut(id).spec = first;
    }

    /// Sets a carried entry's resolved namespace splice target (§18.10).
    pub fn set_specifier_namespace(&mut self, id: WrittenRefId, ns: DeclId) {
        self.lead_mut(id).spec_namespace = Some(ns);
    }

    /// Sets the `<` and `>` of the template argument list after entry
    /// `id`, a friend function template specialization's name.
    pub fn set_args(&mut self, id: WrittenRefId, langle: Loc, rangle: Loc) {
        let l = self.lead_mut(id);
        l.langle = langle;
        l.rangle = rangle;
    }

    /// Sets where the expression of entry `id` begins, when `range` was
    /// mapped into one location space and starts elsewhere (§18.2.1).
    pub fn set_expr_lo(&mut self, id: WrittenRefId, at: Loc) {
        self.lead_mut(id).expr = at;
    }

    /// Records that entry `id` (or template pattern entry `id`) reached failed
    /// member overload resolution as an unqualified implicit-`this` call
    /// (spec/ast.md §18.16.1, WP-4730).
    #[inline]
    pub fn note_failed_unqual_member_call(&mut self, id: WrittenRefId) {
        self.failed_unqual_member_calls.insert(id);
    }

    /// True if entry `id` (or template pattern entry `id`) reached failed
    /// unqualified implicit-`this` member overload resolution.
    #[inline]
    pub fn is_failed_unqual_member_call(&self, id: WrittenRefId) -> bool {
        self.failed_unqual_member_calls.contains(&id)
    }

    /// The entries recorded as failed unqualified implicit-`this` member
    /// calls.
    #[inline]
    pub fn failed_unqual_member_calls(&self) -> &FxHashSet<WrittenRefId> {
        &self.failed_unqual_member_calls
    }

    /// The row of entry `id`, inserted in order when it has none.
    fn lead_mut(&mut self, id: WrittenRefId) -> &mut RefLead {
        let at = match self.leads.last() {
            Some(l) if l.entry < id => self.leads.len(),
            _ => self.leads.partition_point(|l| l.entry < id),
        };
        if self.leads.get(at).is_none_or(|l| l.entry != id) {
            let none = Loc::INVALID;
            let l = RefLead {
                entry: id,
                colon: none,
                tilde: none,
                spec: none,
                close: none,
                langle: none,
                rangle: none,
                expr: none,
                spec_namespace: None,
            };
            self.leads.insert(at, l);
        }
        &mut self.leads[at]
    }

    /// The leading tokens of entry `id` outside its range, when it has
    /// any.
    pub fn lead(&self, id: WrittenRefId) -> Option<&RefLead> {
        let at = self.leads.binary_search_by_key(&id, |l| l.entry).ok()?;
        self.leads.get(at)
    }

    /// Every entry's leading tokens, by entry.
    pub fn leads(&self) -> &[RefLead] {
        &self.leads
    }

    /// The location of the leading `::` of entry `id`, whose qualifier
    /// is [`RefQualifier::GLOBAL`] (`None` for any other entry, and for
    /// one whose `::` was not recorded).
    pub fn global_colon(&self, id: WrittenRefId) -> Option<Loc> {
        self.lead(id).map(|l| l.colon).filter(|l| l.is_valid())
    }

    /// The location of the `~` of entry `id`, a destructor name `~T`
    /// (its `range` is `T`'s).
    pub fn tilde(&self, id: WrittenRefId) -> Option<Loc> {
        self.lead(id).map(|l| l.tilde).filter(|l| l.is_valid())
    }

    /// Where the expression of entry `id` begins when its `range` was
    /// mapped into one location space and starts elsewhere (`None` for
    /// every other entry, spec/ast.md §18.2.1).
    pub fn expr_lo(&self, id: WrittenRefId) -> Option<Loc> {
        self.lead(id).map(|l| l.expr).filter(|l| l.is_valid())
    }

    /// The location of the `]` or `)` that closes the `[` or `(` of the
    /// `operator` entry `id` (a subscript or a call of `operator()` or of
    /// a surrogate call function, spec/ast.md §18.13).
    pub fn close(&self, id: WrittenRefId) -> Option<Loc> {
        self.lead(id).map(|l| l.close).filter(|l| l.is_valid())
    }

    /// The first token of the `decltype(...)::` or splice specifier
    /// before entry `id`, whose qualifier is [`RefQualifier::SPECIFIER`]:
    /// the `decltype` keyword, the `[:` or the `template` of
    /// `template [: r :]<...>::` (`None` for any other entry, and for
    /// one whose token was not recorded).
    pub fn specifier_lo(&self, id: WrittenRefId) -> Option<Loc> {
        self.lead(id).map(|l| l.spec).filter(|l| l.is_valid())
    }

    /// The namespace nominated by a resolved splice specifier before
    /// `id`, or `None` if the specifier has no recorded namespace.
    pub fn specifier_namespace(&self, id: WrittenRefId) -> Option<DeclId> {
        self.lead(id)?.spec_namespace
    }

    /// The `<` and `>` of the template argument list written after entry
    /// `id`, a friend function template specialization's name (`None` for
    /// any other entry, §18.11.2).
    pub fn template_args(&self, id: WrittenRefId) -> Option<(Loc, Loc)> {
        let l = self.lead(id)?;
        (l.langle.is_valid() && l.rangle.is_valid()).then_some((l.langle, l.rangle))
    }

    /// Where the name of entry `id` begins as an expression stores it:
    /// the `~` of a destructor name, else the expression's location when
    /// `range` was mapped into one location space
    /// ([`expr_lo`](Self::expr_lo)), else `range.lo`. The location of a
    /// `DeclRefExpr` or `MemberExpr` built from an id-expression or a
    /// member name equals it (the join, spec/ast.md §18.11.1).
    pub fn name_lo(&self, id: WrittenRefId) -> Loc {
        self.tilde(id).or_else(|| self.expr_lo(id)).unwrap_or(self.get(id).range.lo)
    }

    /// Where the qualified name ending in entry `id` begins: the leading
    /// `::`, the first token of a `decltype(...)::` or splice specifier
    /// ([`specifier_lo`](Self::specifier_lo)), else the first component's
    /// `range.lo` (the start of `id`'s own name, [`name_lo`](Self::name_lo),
    /// when it is unqualified).
    pub fn qualified_lo(&self, id: WrittenRefId) -> Loc {
        let mut cur = id;
        // Each qualifier precedes its entry: the walk ends.
        while let QualLink::Entry(q) = self.get(cur).qualifier.link() {
            cur = q;
        }
        match self.get(cur).qualifier.link() {
            QualLink::Global => self.global_colon(cur).unwrap_or(self.get(cur).range.lo),
            QualLink::Specifier => self.specifier_lo(cur).unwrap_or(self.get(cur).range.lo),
            _ if cur == id => self.name_lo(id),
            _ => self.get(cur).range.lo,
        }
    }

    /// Remembers that entry `id` names the overload set `e`, for
    /// [`resolve`](Self::resolve).
    pub fn defer(&mut self, id: WrittenRefId, e: ExprId) {
        self.pending.insert(e, id);
    }

    /// True when an overloaded name awaits resolution.
    #[inline]
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The overload set `from` is resolved as the set `to` (an implicit
    /// member call of a template-id, or `&C::f` converting an implicit
    /// member overload set to an `UnresolvedLookupExpr`): the entry naming
    /// `from` and any pattern-node link follow.
    pub fn retarget(&mut self, from: ExprId, to: ExprId) {
        if let Some(id) = self.pending.remove(&from) {
            self.pending.insert(to, id);
        }
        if let Some(id) = self.spec_nodes.remove(&PatternNode::Expr(from)) {
            self.spec_nodes.insert(PatternNode::Expr(to), id);
        }
    }

    /// Changes the role of entry `id` once its enclosing syntax gives
    /// the type name a more specific role (§18.4).
    pub fn set_role(&mut self, id: WrittenRefId, role: RefRole) {
        let entry = &mut self.entries[id.index()];
        if entry.role.supports_declared() && !role.supports_declared() {
            self.declared.remove(&id);
        }
        entry.role = role;
        if !role.supports_formed() {
            self.forget_formed(id);
        }
        // The friend `friend struct S;`: its role says that it is one.
        if role != RefRole::Type
            && let Ok(at) = self.elaborated_tags.binary_search(&id)
        {
            self.elaborated_tags.remove(at);
        }
    }

    /// Sets what entry `id` names (a name recorded before it was
    /// resolved: a mem-initializer-id).
    pub fn set_target(
        &mut self,
        id: WrittenRefId,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        flags: u8,
    ) {
        self.drop_formed(id);
        let r = &mut self.entries[id.index()];
        r.entity = entity;
        r.found = found;
        r.flags = flags;
        if flags & REF_DEPENDENT == 0 || entity.is_some() {
            r.extra_flags &= !(REF_DEPENDENT_TYPE_MEMBER
                | REF_DEPENDENT_CALL
                | REF_CALL_HELD
                | REF_ADL_REACH_MASK);
        }
        if flags & REF_DEPENDENT == 0 {
            r.extra_flags &= !REF_FOLDED_OPERAND;
            self.drop_found(id);
        }
    }

    /// Overload resolution selected `entity` (found as `found`) for the
    /// overload set `e`: patches the entry naming `e`, once, and returns
    /// it.
    pub fn resolve(
        &mut self,
        e: ExprId,
        entity: DeclId,
        found: Option<DeclId>,
    ) -> Option<WrittenRefId> {
        let id = self.pending.remove(&e)?;
        self.drop_formed(id);
        let r = &mut self.entries[id.index()];
        r.entity = Some(entity);
        r.found = found.filter(|&f| f != entity);
        r.flags &= !(REF_DEPENDENT | REF_UNRESOLVED);
        r.extra_flags &= !(REF_DEPENDENT_TYPE_MEMBER
            | REF_DEPENDENT_CALL
            | REF_CALL_HELD
            | REF_ADL_REACH_MASK
            | REF_FOLDED_OPERAND);
        // A callee recorded before its arguments, resolved at the
        // definition: no longer dependent, so no found set (§18.12).
        self.drop_found(id);
        Some(id)
    }

    /// Re-points the newest entry whose name begins at `lo` and names
    /// `old` to `entity` (`found` when it differs), for a name sema
    /// resolved once more after it was recorded (a function template-id
    /// re-resolved against its target, spec/ast.md §18.11.1). The entry
    /// is among the last [`REPOINT_WINDOW`] (the full-expression's);
    /// `None` when it is not.
    pub fn repoint(
        &mut self,
        lo: Loc,
        old: DeclId,
        entity: DeclId,
        found: Option<DeclId>,
    ) -> Option<WrittenRefId> {
        let from = self.entries.len().saturating_sub(REPOINT_WINDOW);
        let i = (from..self.entries.len())
            .rev()
            .find(|&i| self.entries[i].range.lo == lo && self.entries[i].entity == Some(old))?;
        self.drop_formed(WrittenRefId::from_index(i));
        let r = &mut self.entries[i];
        r.entity = Some(entity);
        r.found = found.filter(|&f| f != entity);
        Some(WrittenRefId::from_index(i))
    }

    /// Re-points known entry `id` when its current entity is `old`.
    pub fn repoint_id(
        &mut self,
        id: WrittenRefId,
        old: DeclId,
        entity: DeclId,
        found: Option<DeclId>,
    ) -> Option<WrittenRefId> {
        if self.entries.get(id.index())?.entity != Some(old) {
            return None;
        }
        self.drop_formed(id);
        let r = &mut self.entries[id.index()];
        r.entity = Some(entity);
        r.found = found.filter(|&f| f != entity);
        Some(id)
    }

    /// Records that entry `id`, a `DEPENDENT` name without an entity, is the
    /// callee name of a dependent call, and whether a type that can be
    /// mangled holds the call (`held`, fail closed; spec/ast.md §18.12.8,
    /// WP-5114). The first record stands: a node rebuilt later is the same
    /// call.
    pub fn note_dependent_call(&mut self, id: WrittenRefId, held: bool, reach: Option<AdlReach>) {
        let Some(r) = self.entries.get_mut(id.index()) else { return };
        if r.flags & REF_DEPENDENT == 0
            || r.entity.is_some()
            || r.extra_flags & REF_DEPENDENT_CALL != 0
        {
            return;
        }
        r.extra_flags |= REF_DEPENDENT_CALL;
        if held {
            r.extra_flags |= REF_CALL_HELD;
        }
        if let Some(reach) = reach {
            self.note_adl_reach(id, reach);
        }
    }

    /// Records ADL reach for a dependent pattern name or operator, when
    /// substitution keys are enabled.
    pub fn note_adl_reach(&mut self, id: WrittenRefId, reach: AdlReach) {
        if self.subst_keys_on() {
            let r = &mut self.entries[id.index()];
            let flags = (r.extra_flags & !REF_ADL_REACH_MASK) | ((reach as u8) << ADL_REACH_SHIFT);
            if AdlReach::valid_entry(r.role, r.flags, flags, r.entity.is_some()) {
                r.extra_flags = flags;
            }
        }
    }

    /// Marks an existing entry as `REF_DEPENDENT` (clearing `REF_WOULD_BE_DEPENDENT`),
    /// used when an early-resolved function template-id becomes the default of a
    /// dependent-typed non-type template parameter and may retarget per instantiation
    /// (WP-5027).
    pub fn mark_entry_dependent(&mut self, id: WrittenRefId) {
        if let Some(r) = self.entries.get_mut(id.index()) {
            r.flags |= REF_DEPENDENT;
            r.extra_flags &= !REF_WOULD_BE_DEPENDENT;
        }
    }

    /// Finds the newest entry whose name begins at `lo` and names `entity`,
    /// searching the trailing [`REPOINT_WINDOW`] first and falling back to
    /// earlier entries (e.g. a template default argument declared far earlier
    /// or carried in a PCH prefix).
    pub fn find_entry_with_entity(&self, lo: Loc, entity: DeclId) -> Option<WrittenRefId> {
        let from = self.entries.len().saturating_sub(REPOINT_WINDOW);
        let matches = |i: usize| {
            self.entries[i].entity == Some(entity)
                && (self.entries[i].range.lo == lo
                    || self.name_lo(WrittenRefId::from_index(i)) == lo)
        };
        (from..self.entries.len())
            .rev()
            .find(|&i| matches(i))
            .or_else(|| (0..from).rev().find(|&i| matches(i)))
            .map(WrittenRefId::from_index)
    }

    /// The most recent entry whose range starts at `lo` within the trailing
    /// window (`REPOINT_WINDOW`), used for direct unqualified calls (WP-3885).
    pub fn last_entry_at(&self, lo: Loc) -> Option<WrittenRefId> {
        let from = self.entries.len().saturating_sub(REPOINT_WINDOW);
        (from..self.entries.len())
            .rev()
            .find(|&i| self.entries[i].range.lo == lo)
            .map(WrittenRefId::from_index)
    }

    /// Remembers that entry `id` is the field designator at `loc`, for
    /// [`designator_at`](Self::designator_at).
    pub fn defer_designator(&mut self, loc: Loc, id: WrittenRefId) {
        self.designators.insert(loc, id);
    }

    /// The entry of the field designator whose name is at `loc` (one
    /// branch when there is none).
    #[inline]
    pub fn designator_at(&self, loc: Loc) -> Option<WrittenRefId> {
        if self.designators.is_empty() { None } else { self.designators.get(&loc).copied() }
    }

    /// Remembers that the explicit instantiation whose declarator-id is
    /// at `loc` names `target`, for [`take_inst_target`](Self::take_inst_target).
    pub fn set_inst_target(&mut self, loc: Loc, target: DeclId) {
        self.inst_target = Some((loc, target));
    }

    /// What the explicit instantiation whose declarator-id is at `loc`
    /// names, once (`None` when sema matched nothing there).
    pub fn take_inst_target(&mut self, loc: Loc) -> Option<DeclId> {
        match self.inst_target.take() {
            Some((l, t)) if l == loc => Some(t),
            _ => None,
        }
    }

    /// The entry naming the overload set `e`, while it awaits resolution.
    pub fn pending_for(&self, e: ExprId) -> Option<WrittenRefId> {
        self.pending.get(&e).copied()
    }

    /// Sets how entry `id` was found (§18.7.2).
    pub fn set_how(&mut self, id: WrittenRefId, how: RefLookup) {
        self.entries[id.index()].how = how;
    }

    /// Records that lookup found entry `id`'s name as the injected-class-name
    /// of base class `base` (§18.2 `found`, WP-5069): kiln has no
    /// declaration for an injected-class-name apart from its class, so
    /// `found` is the class, also when it is the entity.
    pub fn set_injected_found(&mut self, id: WrittenRefId, base: DeclId) {
        self.entries[id.index()].found = Some(base);
    }

    /// Sets (or clears) the using-directive entry `id` was found through
    /// (§18.7.3).
    pub fn set_using_directive(&mut self, id: WrittenRefId, udir: Option<DeclId>) {
        match udir {
            Some(d) => self.extra.entry(id).or_default().udir = Some(d),
            None => {
                if let Some(x) = self.extra.get_mut(&id) {
                    x.udir = None;
                    x.path = RefUdirPath::Absent;
                    if *x == RefExtra::default() {
                        self.extra.remove(&id);
                    }
                }
            }
        }
    }

    /// Sets the argument-dependent set of entry `id` (§18.7.4), interned.
    pub fn set_adl(&mut self, id: WrittenRefId, set: AdlSet) {
        let sid = self.intern_adl(set);
        self.extra.entry(id).or_default().adl = Some(sid);
    }

    /// The interned id of `set` (one copy per distinct set, §18.7.1).
    pub fn intern_adl(&mut self, set: AdlSet) -> AdlSetId {
        if let Some(&s) = self.adl_index.get(&set) {
            return s;
        }
        let n = u32::try_from(self.adl_sets.len() + 1).expect("ADL sets exhausted");
        let s = AdlSetId(NonZeroU32::new(n).expect("index + 1 is never 0"));
        self.adl_sets.push(set.clone());
        self.adl_index.insert(set, s);
        s
    }

    /// The interned set `s`.
    pub fn adl_set_of(&self, s: AdlSetId) -> &AdlSet {
        &self.adl_sets[(s.0.get() - 1) as usize]
    }

    /// Interns `(names, routes, flags)` (spec/ast.md §18.16, WP-3885): one
    /// copy per distinct lookup-route record.
    pub fn intern_routes(&mut self, names: &[DeclName], routes: &[Route], flags: u8) -> RouteSetId {
        if let ([name], [route]) = (names, routes) {
            let key = (flags, *name, *route);
            if let Some(&id) = self.single_route_index.get(&key) {
                return id;
            }
            let id = self.push_route_set(names, routes, flags);
            self.single_route_index.insert(key, id);
            return id;
        }
        if let ([name], []) = (names, routes) {
            let key = (flags, *name);
            if let Some(&id) = self.empty_route_index.get(&key) {
                return id;
            }
            let id = self.push_route_set(names, routes, flags);
            self.empty_route_index.insert(key, id);
            return id;
        }
        let key: RouteSetKey = (flags, names.into(), routes.into());
        if let Some(&id) = self.route_index.get(&key) {
            return id;
        }
        let id = self.push_route_set(names, routes, flags);
        self.route_index.insert(key, id);
        id
    }

    fn push_route_set(&mut self, names: &[DeclName], routes: &[Route], flags: u8) -> RouteSetId {
        let id = RouteSetId::from_index(self.route_sets.len());
        let names_start = u32::try_from(self.route_names.len()).expect("route names exhausted");
        self.route_names.extend_from_slice(names);
        let routes_start = u32::try_from(self.route_items.len()).expect("routes exhausted");
        self.route_items.extend_from_slice(routes);
        self.route_sets.push(RouteSetRec {
            names_start,
            names_len: names.len() as u32,
            routes_start,
            routes_len: routes.len() as u32,
            flags,
        });
        id
    }

    /// The using-directive path `dirs` as a route's `udir` (§18.16.4,
    /// WP-3961): `None` when empty, [`UdirPath::One`] for one directive,
    /// else an interned [`UdirPath::Chain`].
    pub fn intern_udir_path(&mut self, dirs: &[DeclId]) -> Option<UdirPath> {
        match dirs {
            [] => None,
            [d] => Some(UdirPath::One(*d)),
            _ => {
                if let Some(&id) = self.udir_chain_index.get(dirs) {
                    return Some(UdirPath::Chain(id));
                }
                let id = UdirChainId::from_index(self.udir_chains.len());
                let start =
                    u32::try_from(self.udir_chain_items.len()).expect("directive chains exhausted");
                self.udir_chain_items.extend_from_slice(dirs);
                let len = u32::try_from(dirs.len()).expect("directive chain too long");
                self.udir_chains.push(UdirChainRec { start, len });
                self.udir_chain_index.insert(dirs.into(), id);
                Some(UdirPath::Chain(id))
            }
        }
    }

    /// The directives of interned chain `c`, in path order (two or more).
    pub fn udir_chain(&self, c: UdirChainId) -> &[DeclId] {
        let r = self.udir_chains[c.index()];
        let lo = r.start as usize;
        &self.udir_chain_items[lo..lo + r.len as usize]
    }

    /// Interns the recorded namespace steps, in lookup discovery order.
    pub fn intern_qual_steps(&mut self, steps: &[QualStep]) -> QualPath {
        if steps.is_empty() {
            return QualPath::EMPTY;
        }
        if let Some(&p) = self.qual_path_index.get(steps) {
            return p;
        }
        let path = QualPath::from_index(self.qual_paths.len());
        self.qual_paths.push(steps.into());
        self.qual_path_index.insert(steps.into(), path);
        path
    }

    /// Resolves an interned namespace path in this table.
    pub fn qual_path_steps(&self, path: QualPath) -> &[QualStep] {
        path.index().map_or(&[], |i| self.qual_paths[i].as_ref())
    }

    /// The namespace steps of a route. ADL has no namespace path.
    pub fn qual_steps(&self, route: &Route) -> &[QualStep] {
        match route.kind {
            RouteKind::Ordinary { path, .. } | RouteKind::Qualified { path, .. } => {
                self.qual_path_steps(path)
            }
            RouteKind::AdlNamespace { .. }
            | RouteKind::AdlFriend { .. }
            | RouteKind::Member { .. } => &[],
        }
    }

    /// The directives of path `p`, in path order (§18.16.4): one for
    /// [`UdirPath::One`], two or more for [`UdirPath::Chain`].
    pub fn udir_path<'a>(&'a self, p: &'a UdirPath) -> &'a [DeclId] {
        match p {
            UdirPath::One(d) => std::slice::from_ref(d),
            UdirPath::Chain(c) => self.udir_chain(*c),
        }
    }

    /// The first verified using-directive path of entry `id`.
    pub fn ref_udir_path(&self, id: WrittenRefId) -> &[DeclId] {
        self.extra.get(&id).map_or(&[], |extra| self.resolve_ref_udir_path(&extra.path))
    }

    /// Entry `id`'s path status, independent of the status of all its routes.
    pub fn ref_udir_path_status(&self, id: WrittenRefId) -> RefUdirPath {
        self.extra.get(&id).map_or(RefUdirPath::Absent, |extra| extra.path)
    }

    /// Records the path status for an entry with a selected declaration.
    pub fn set_ref_udir_path(&mut self, id: WrittenRefId, path: RefUdirPath) {
        if path != RefUdirPath::Absent {
            self.extra.entry(id).or_default().path = path;
        } else if let Some(extra) = self.extra.get_mut(&id) {
            extra.path = path;
            if *extra == RefExtra::default() {
                self.extra.remove(&id);
            }
        }
    }

    fn resolve_ref_udir_path<'a>(&'a self, status: &'a RefUdirPath) -> &'a [DeclId] {
        match status {
            RefUdirPath::Complete(path) => self.udir_path(path),
            RefUdirPath::Absent | RefUdirPath::FailClosed => &[],
        }
    }

    /// The using-directives of route `r`, in path order (§18.16.4): empty
    /// for an `Ordinary` route without directives and for ADL routes.
    pub fn route_udirs<'a>(&'a self, r: &'a Route) -> &'a [DeclId] {
        match &r.kind {
            RouteKind::Ordinary { udir: Some(p), .. } => self.udir_path(p),
            _ => &[],
        }
    }

    /// The number of distinct interned directive chains.
    pub fn udir_chain_count(&self) -> usize {
        self.udir_chains.len()
    }

    /// Attaches interned lookup-route record `set` to entry `id` (§18.16).
    pub fn set_routes(&mut self, id: WrittenRefId, set: RouteSetId) {
        #[cfg(debug_assertions)]
        if DROP_NEW_ROUTES.get() {
            return;
        }
        // No recorder of proven routes writes a definition-only entry
        // (§18.16.9, WP-5764); if one did, the proven routes would stand.
        if !self.def_only.is_empty() {
            let had = self.def_only.remove(&id);
            debug_assert!(had.is_none(), "routes on a definition-only entry {id:?}");
        }
        debug_assert!(!self.is_elaborated_tag(id), "routes on an elaborated tag name {id:?}");
        self.extra.entry(id).or_default().routes = Some(set);
    }

    /// Removes the lookup-route record attached to entry `id`, if any (used by
    /// verifier sabotage tests).
    pub fn clear_routes(&mut self, id: WrittenRefId) {
        if let Some(x) = self.extra.get_mut(&id) {
            x.routes = None;
        }
    }

    /// The interned lookup-route record id of entry `id`, if recorded.
    pub fn route_set_id(&self, id: WrittenRefId) -> Option<RouteSetId> {
        self.extra.get(&id).and_then(|x| x.routes)
    }

    /// The looked-up names of interned record `s` (§18.16): the written name,
    /// then each rewritten name whose candidates were considered.
    pub fn lookup_names_of(&self, s: RouteSetId) -> &[DeclName] {
        let r = self.route_sets[s.index()];
        let lo = r.names_start as usize;
        &self.route_names[lo..lo + r.names_len as usize]
    }

    /// The routes of interned record `s` (§18.16).
    pub fn routes_of(&self, s: RouteSetId) -> &[Route] {
        let r = self.route_sets[s.index()];
        let lo = r.routes_start as usize;
        &self.route_items[lo..lo + r.routes_len as usize]
    }

    /// The flags of interned record `s` ([`ROUTES_COMPLETE`]).
    pub fn route_flags_of(&self, s: RouteSetId) -> u8 {
        self.route_sets[s.index()].flags
    }

    /// The number of distinct interned lookup-route records.
    pub fn route_set_count(&self) -> usize {
        self.route_sets.len()
    }

    /// The looked-up names of entry `id` (§18.16): empty when not recorded.
    pub fn lookup_names(&self, id: WrittenRefId) -> &[DeclName] {
        self.route_set_id(id).map_or(&[], |s| self.lookup_names_of(s))
    }

    /// The lookup routes of entry `id` (§18.16), including all retained
    /// candidates for qualified namespace lookup, class lookup through a
    /// type-valued qualifier, and unqualified lookup of a namespace name
    /// or namespace alias.
    pub fn routes(&self, id: WrittenRefId) -> &[Route] {
        self.route_set_id(id).map_or(&[], |s| self.routes_of(s))
    }

    /// Whether `route` from [`Self::routes`] reaches a declaration selected by
    /// `id` in the finished unit. Ambiguity and unresolved names select
    /// no route. A `using-decl` row selects every found declaration in its
    /// complete, unambiguous route set (`[namespace.udecl]/1`, WP-4236).
    /// Otherwise an exact raw declaration takes precedence when available.
    pub fn route_selected(&self, id: WrittenRefId, route: &Route) -> bool {
        let r = self.get(id);
        self.selects_route(r.role, self.route_set_id(id), r.entity, r.found, route)
    }

    fn selects_route(
        &self,
        role: RefRole,
        set: Option<RouteSetId>,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        route: &Route,
    ) -> bool {
        let (Some(set), Some(entity)) = (set, entity) else { return false };
        if self.route_flags_of(set) & (ROUTES_COMPLETE | ROUTES_AMBIGUOUS) != ROUTES_COMPLETE {
            return false;
        }
        if role == RefRole::UsingDecl {
            return self.routes_of(set).contains(route);
        }
        let selected = found.unwrap_or(entity);
        if route.found == selected {
            return true;
        }
        let key = |d| self.route_selection_keys.get(&d).copied().unwrap_or(d);
        key(route.found) == key(selected)
            && !self.routes_of(set).iter().any(|r| r.found == selected)
    }

    /// The route flags of entry `id` ([`ROUTES_COMPLETE`], [`ROUTES_AMBIGUOUS`]).
    pub fn route_flags(&self, id: WrittenRefId) -> u8 {
        self.route_set_id(id).map_or(0, |s| self.route_flags_of(s))
    }

    /// True when entry `id` has [`ROUTES_COMPLETE`] set (§18.16).
    pub fn routes_complete(&self, id: WrittenRefId) -> bool {
        self.route_flags(id) & ROUTES_COMPLETE != 0
    }

    /// Whether entry `id` has a route set, and whether it is complete
    /// (§18.16.1, WP-3959).
    pub fn route_state(&self, id: WrittenRefId) -> RouteState {
        self.route_state_of(self.route_set_id(id))
    }

    /// The [`RouteState`] of a row whose route-set id is `set`.
    #[inline]
    pub fn route_state_of(&self, set: Option<RouteSetId>) -> RouteState {
        RouteState::of(set, |s| self.route_flags_of(s))
    }

    /// Remembers the definition-time ordinary lookup routes of dependent
    /// pattern entry `id` for candidate `decl` (first declaration; §18.16).
    pub fn note_pattern_ord_routes(&mut self, id: WrittenRefId, decl: DeclId, set: RouteSetId) {
        if self.attaches(id) {
            self.spec_ord_routes.insert((id, decl), set);
        }
    }

    /// The definition-time ordinary lookup routes of dependent pattern entry
    /// `id` for candidate `decl` (first declaration), if recorded (§18.16).
    #[inline]
    pub fn pattern_ord_routes(&self, id: WrittenRefId, decl: DeclId) -> Option<&[Route]> {
        self.pattern_ord_route_set_id(id, decl).map(|s| self.routes_of(s))
    }

    /// The stored route set for a definition-time ordinary candidate,
    /// including its completeness flags.
    #[inline]
    pub fn pattern_ord_route_set_id(&self, id: WrittenRefId, decl: DeclId) -> Option<RouteSetId> {
        if self.spec_ord_routes.is_empty() {
            return None;
        }
        self.spec_ord_routes.get(&(id, decl)).copied()
    }

    /// Every `(entry, candidate_first_decl)` with its definition-time ordinary
    /// route set id, in no particular order (for carriage).
    pub fn pattern_ord_routes_iter(
        &self,
    ) -> impl Iterator<Item = ((WrittenRefId, DeclId), RouteSetId)> + '_ {
        self.spec_ord_routes.iter().map(|(&k, &v)| (k, v))
    }

    /// Records the candidate routes through using-directives of the
    /// ordinary lookup of non-dependent entry `id`: a call, operator or
    /// literal operator (§18.16.7, WP-5417). `set` lists each route through
    /// a directive to a declaration that the lookup found, selected or not,
    /// and carries [`ROUTES_COMPLETE`] when the lookup proved every such
    /// route. Nothing when off.
    pub fn set_udir_candidates(&mut self, id: WrittenRefId, set: RouteSetId) {
        if self.on {
            self.udir_candidates.insert(id, set);
        }
    }

    /// The candidate routes through using-directives of entry `id`'s
    /// ordinary lookup, if recorded (§18.16.7, WP-5417).
    #[inline]
    pub fn udir_candidates(&self, id: WrittenRefId) -> Option<RouteSetId> {
        if self.udir_candidates.is_empty() {
            return None;
        }
        self.udir_candidates.get(&id).copied()
    }

    /// Records the candidate routes through using-directives of token-less
    /// operator selection `id` ([`Self::set_udir_candidates`]).
    pub fn set_token_less_udir_candidates(&mut self, id: TokenLessId, set: RouteSetId) {
        if self.on {
            self.token_less_udir_candidates.insert(id, set);
        }
    }

    /// The candidate routes through using-directives of token-less
    /// selection `id`'s ordinary lookup, if recorded (§18.16.7, WP-5417).
    #[inline]
    pub fn token_less_udir_candidates(&self, id: TokenLessId) -> Option<RouteSetId> {
        if self.token_less_udir_candidates.is_empty() {
            return None;
        }
        self.token_less_udir_candidates.get(&id).copied()
    }

    // Stage 4: per-specialization entries (spec/ast.md §18.9).

    /// Remembers that the dependent entry `id` was made from the pattern
    /// node `n` (§18.9.4); nothing when off.
    pub fn note_pattern_node(&mut self, n: PatternNode, id: WrittenRefId) {
        if self.attaches(id) {
            match n {
                PatternNode::DeclType(d) => {
                    self.subst.decl_type_nodes.insert(d, id);
                }
                PatternNode::ExprType(e) => {
                    self.subst.expr_type_nodes.insert(e, id);
                }
                PatternNode::ExprRow(e) => {
                    self.subst.expr_row_nodes.insert(e, id);
                }
                other => {
                    self.spec_nodes.insert(other, id);
                }
            }
        }
    }

    /// The node `n` noted for entry `id` resolved after all (a rebuilt
    /// overload set whose call turned out not to be dependent): it no
    /// longer stands for the entry (§18.9.4).
    pub fn forget_pattern_node(&mut self, n: PatternNode, id: WrittenRefId) {
        match n {
            PatternNode::DeclType(d) => {
                if self.subst.decl_type_nodes.get(&d) == Some(&id) {
                    self.subst.decl_type_nodes.remove(&d);
                }
            }
            PatternNode::ExprType(e) => {
                if self.subst.expr_type_nodes.get(&e) == Some(&id) {
                    self.subst.expr_type_nodes.remove(&e);
                }
            }
            PatternNode::ExprRow(e) => {
                if self.subst.expr_row_nodes.get(&e) == Some(&id) {
                    self.subst.expr_row_nodes.remove(&e);
                }
            }
            other => {
                if self.spec_nodes.get(&other) == Some(&id) {
                    self.spec_nodes.remove(&other);
                }
            }
        }
    }

    /// Sets [`REF_WOULD_BE_DEPENDENT`] on entry `id` (spec/ast.md §18.9.1,
    /// WP-3933).
    pub fn set_would_be_dependent(&mut self, id: WrittenRefId) {
        let e = &mut self.entries[id.index()];
        debug_assert!(
            e.flags & REF_DEPENDENT == 0 && e.entity.is_some(),
            "REF_WOULD_BE_DEPENDENT requires a resolved non-dependent entry",
        );
        e.extra_flags |= REF_WOULD_BE_DEPENDENT;
    }

    /// Marks the pack component of a pack-index qualifier.
    pub fn mark_pack_index_qualifier(&mut self, id: WrittenRefId) {
        let row = &mut self.entries[id.index()];
        debug_assert_eq!(row.role, RefRole::Nns);
        debug_assert!(row.entity.is_some());
        row.extra_flags |= REF_PACK_INDEX_QUALIFIER;
    }

    /// Stops (`false`) or resumes remembering pattern nodes and their
    /// using-directives, for names parsed for the table alone that no
    /// instantiation rebuilds (§18.8); returns the previous setting.
    pub fn set_pattern_nodes(&mut self, on: bool) -> bool {
        !std::mem::replace(&mut self.no_nodes, !on)
    }

    /// From here on the entries made get no pattern node, found set or
    /// using-directive: names of an attribute argument that is parsed in
    /// place and that no instantiation rebuilds (`preferred_type`, §18.8).
    /// Unlike [`Self::set_pattern_nodes`], this is no quiet window: a
    /// specialization the argument instantiates has its rows and misses.
    /// Returns what [`Self::end_unattached`] takes.
    /// `decls` is the decl arena's length now, `lo` where the region's text
    /// begins.
    pub fn begin_unattached(&mut self, decls: usize, lo: Loc) -> UnattachedRegion {
        let was = self.unattached_from;
        let entries = self.entries.len() as u32;
        if was.is_none() {
            self.unattached_from = Some(entries);
        }
        let (token_less, specs) = (self.token_less.len() as u32, self.specs.len() as u32);
        UnattachedRegion { was, entries, token_less, specs, decls: decls as u32, lo }
    }

    /// Ends the region [`Self::begin_unattached`] opened, at `hi`, with
    /// `decls` declarations now.
    pub fn end_unattached(&mut self, region: UnattachedRegion, decls: usize, hi: Loc) {
        self.unattached_from = region.was;
        let rows = UnattachedRows {
            entries: (region.entries, self.entries.len() as u32),
            token_less: (region.token_less, self.token_less.len() as u32),
            specs: (region.specs, self.specs.len() as u32),
            decls: (region.decls, decls as u32),
            text: (region.lo, hi),
        };
        if region.was.is_none() && !rows.is_empty() {
            self.unattached.push(rows);
        }
    }

    /// What was made in each region between [`Self::begin_unattached`] and
    /// [`Self::end_unattached`], in order. No type or expression of the
    /// unit holds what they name, so the writer of a declaration image has
    /// to look here (§18.8, WP-6602).
    pub fn unattached(&self) -> &[UnattachedRows] {
        &self.unattached
    }

    /// Whether entry `id` may have a pattern node (§18.8).
    #[inline]
    fn attaches(&self, id: WrittenRefId) -> bool {
        self.on
            && !self.no_nodes
            && self.unattached_from.is_none_or(|from| id.index() < from as usize)
    }

    /// Opens a quiet window (§18.19): recording and pattern nodes are
    /// switched off for a comparison, a probe or a replay whose own
    /// selections another row holds. Returns what
    /// [`Self::leave_quiet`] restores. Inside the window an instantiation
    /// that defines a specialization, or a cache fill, is counted
    /// ([`Self::note_quiet_fill`]) when the table records.
    pub fn enter_quiet(&mut self) -> QuietWindow {
        let w = QuietWindow {
            on: self.on,
            nodes: !self.no_nodes,
            counted: self.on && self.subst_keys_on(),
        };
        if w.counted {
            self.selection.quiet_depth += 1;
        }
        self.on = false;
        self.no_nodes = true;
        w
    }

    /// Closes the quiet window `w` opened.
    pub fn leave_quiet(&mut self, w: QuietWindow) {
        if w.counted {
            self.selection.quiet_depth = self.selection.quiet_depth.saturating_sub(1);
        }
        self.on = w.on;
        self.no_nodes = !w.nodes;
    }

    /// True inside a quiet window of a recording table, or while the
    /// table records without pattern nodes (§18.8, §18.19): an
    /// instantiation started now records no rows or no misses.
    #[inline]
    pub fn in_quiet_window(&self) -> bool {
        self.selection.quiet_depth != 0 || (self.on && self.no_nodes && self.subst_keys_on())
    }

    /// Counts an instantiation that defines a specialization, or a
    /// semantic cache fill, made inside a quiet window (§18.19); nothing
    /// outside one.
    #[inline]
    pub fn note_quiet_fill(&mut self) {
        if self.in_quiet_window() {
            self.selection.suspended_instantiations =
                self.selection.suspended_instantiations.saturating_add(1);
        }
    }

    /// The instantiations and cache fills made inside quiet windows, this
    /// unit's and its carried prefixes' and images' (§18.19).
    #[inline]
    pub fn suspended_instantiations(&self) -> u32 {
        self.selection.suspended_instantiations
    }

    /// Marks the finished unit as having had an error (§18.19).
    pub fn note_unit_errors(&mut self) {
        self.selection.unit_errors = true;
    }

    /// Whether the finished unit had an error (§18.19 `UnitErrors`).
    #[inline]
    pub fn unit_errors(&self) -> bool {
        self.selection.unit_errors
    }

    /// Adds a carried count of quiet instantiations (a module image's;
    /// §18.19). Nothing when the table does not record.
    pub fn add_suspended_instantiations(&mut self, n: u32) {
        if self.on || self.selection.quiet_depth != 0 {
            self.selection.suspended_instantiations =
                self.selection.suspended_instantiations.saturating_add(n);
        }
    }

    /// Marks the entry run `[lo, hi)` as imported from a module declaration
    /// image (§18.19 `ModuleImagePattern`).
    pub fn note_image_entries(&mut self, lo: u32, hi: u32) {
        if lo >= hi {
            return;
        }
        if let Some(last) = self.selection.image_entries.last_mut()
            && last.1 == lo
        {
            last.1 = hi;
            return;
        }
        self.selection.image_entries.push((lo, hi));
    }

    /// Entry index runs `[lo, hi)` imported from module declaration images.
    pub fn image_entry_ranges(&self) -> &[(u32, u32)] {
        &self.selection.image_entries
    }

    /// Enables or disables verifier-only recording of template argument list
    /// angle-bracket locations (`KILN_VERIFY_WRITTEN_REFS`, §18.19).
    pub fn enable_arg_list_verify(&mut self, verify: bool) {
        self.selection.arg_list_angles = verify.then(Vec::new);
    }

    /// Records a non-empty parsed template argument list `(head, lo, hi)`
    /// (§18.19 "Argument-list spans"). `l` and `r` are the `<` and `>` token
    /// locations, kept only when verification is enabled.
    pub fn note_arg_list(&mut self, head: Loc, lo: u32, hi: u32, l: Loc, r: Loc) {
        if self.on && lo < hi {
            self.selection.arg_lists.push((head, lo, hi));
            if let Some(angles) = &mut self.selection.arg_list_angles
                && l.is_valid()
                && r.is_valid()
            {
                angles.push((l, r, lo, hi));
            }
        }
    }

    /// The recorded non-empty template argument lists `(head, lo, hi)` (§18.19).
    pub fn arg_lists(&self) -> &[(Loc, u32, u32)] {
        &self.selection.arg_lists
    }

    /// Marks dependent names in the written argument list at `head` when
    /// resolving its template-id takes the operands out of substitution.
    pub fn note_folded_template_args(&mut self, head: Loc) {
        if let Some(&(_, lo, hi)) = self.selection.arg_lists.iter().rfind(|&&(h, _, _)| h == head) {
            for entry in &mut self.entries[lo as usize..hi as usize] {
                if entry.flags & REF_DEPENDENT != 0 {
                    entry.extra_flags |= REF_FOLDED_OPERAND;
                }
            }
        }
    }

    /// Verifier-only angle-bracket bounds `(l, r, lo, hi)` of recorded lists.
    pub fn arg_list_angles(&self) -> &[(Loc, Loc, u32, u32)] {
        self.selection.arg_list_angles.as_deref().unwrap_or(&[])
    }

    /// True when recording is on and pattern nodes are not suspended (§18.8).
    #[inline]
    pub fn records_pattern_nodes(&self) -> bool {
        self.on && !self.no_nodes
    }

    /// True when recording is on and some dependent entry has a pattern node:
    /// the substituter's one branch (§18.9.4).
    #[inline]
    pub fn has_pattern_nodes(&self) -> bool {
        self.on
            && (!self.spec_nodes.is_empty()
                || !self.subst.decl_type_nodes.is_empty()
                || !self.subst.expr_type_nodes.is_empty()
                || !self.subst.expr_row_nodes.is_empty())
    }

    /// Every pattern node and its entry, in no particular order.
    pub fn pattern_nodes(&self) -> impl Iterator<Item = (PatternNode, WrittenRefId)> + '_ {
        self.spec_nodes
            .iter()
            .map(|(&n, &id)| (n, id))
            .chain(
                self.subst.decl_type_nodes.iter().map(|(&d, &id)| (PatternNode::DeclType(d), id)),
            )
            .chain(
                self.subst.expr_type_nodes.iter().map(|(&e, &id)| (PatternNode::ExprType(e), id)),
            )
            .chain(self.subst.expr_row_nodes.iter().map(|(&e, &id)| (PatternNode::ExprRow(e), id)))
    }

    /// Remembers that ordinary lookup of dependent entry `id` at its
    /// definition found `decl` (a first declaration) through the
    /// using-directive `udir` (§18.9.1); nothing when off.
    pub fn note_pattern_udir(&mut self, id: WrittenRefId, decl: DeclId, udir: DeclId) {
        if self.attaches(id) {
            self.spec_udirs.insert((id, decl), udir);
        }
    }

    /// The using-directive ordinary lookup of dependent entry `id` found
    /// `decl` (a first declaration) through at the definition.
    #[inline]
    pub fn pattern_udir(&self, id: WrittenRefId, decl: DeclId) -> Option<DeclId> {
        if self.spec_udirs.is_empty() { None } else { self.spec_udirs.get(&(id, decl)).copied() }
    }

    /// Every (entry, declaration) with its using-directive, in no
    /// particular order.
    pub fn pattern_udirs(&self) -> impl Iterator<Item = ((WrittenRefId, DeclId), DeclId)> + '_ {
        self.spec_udirs.iter().map(|(&k, &v)| (k, v))
    }

    /// Remembers the path for a nominated candidate from a pattern's
    /// definition-time lookup. `decl` is its canonical first declaration.
    pub fn note_pattern_udir_path(&mut self, id: WrittenRefId, decl: DeclId, path: RefUdirPath) {
        if self.attaches(id) && path != RefUdirPath::Absent {
            self.pattern_udir_paths.insert((id, decl), path);
        }
    }

    /// The first verified path of a definition-time candidate `decl`.
    pub fn pattern_udir_path(&self, id: WrittenRefId, decl: DeclId) -> &[DeclId] {
        self.pattern_udir_paths.get(&(id, decl)).map_or(&[], |p| self.resolve_ref_udir_path(p))
    }

    /// The status of a definition-time candidate's path.
    pub fn pattern_udir_path_status(&self, id: WrittenRefId, decl: DeclId) -> RefUdirPath {
        self.pattern_udir_paths.get(&(id, decl)).copied().unwrap_or_default()
    }

    /// All recorded candidate paths for the image writers, in unspecified order.
    pub fn pattern_udir_paths(
        &self,
    ) -> impl Iterator<Item = ((WrittenRefId, DeclId), RefUdirPath)> + '_ {
        self.pattern_udir_paths.iter().map(|(&k, &v)| (k, v))
    }

    /// The dependent entry made from the pattern node `n`.
    #[inline]
    pub fn pattern_entry(&self, n: PatternNode) -> Option<WrittenRefId> {
        match n {
            PatternNode::DeclType(d) => {
                if self.subst.decl_type_nodes.is_empty() {
                    None
                } else {
                    self.subst.decl_type_nodes.get(&d).copied()
                }
            }
            PatternNode::ExprType(e) => {
                if self.subst.expr_type_nodes.is_empty() {
                    None
                } else {
                    self.subst.expr_type_nodes.get(&e).copied()
                }
            }
            PatternNode::ExprRow(e) => {
                if self.subst.expr_row_nodes.is_empty() {
                    None
                } else {
                    self.subst.expr_row_nodes.get(&e).copied()
                }
            }
            other => {
                if self.spec_nodes.is_empty() {
                    None
                } else {
                    self.spec_nodes.get(&other).copied()
                }
            }
        }
    }

    /// Notes that a site could not place a specialization row of `m.spec`
    /// (§18.9.4 "Misses"). Kept once per `(spec, at)`, merging duplicates by
    /// retaining the strongest [`SpecMissFrame`] (`m.frame < existing.frame`),
    /// with no record when written references are off or pattern nodes are
    /// suspended.
    pub fn note_spec_miss(&mut self, m: SpecMiss) {
        if !self.on || self.no_nodes {
            return;
        }
        match self.spec_miss_seen.entry((m.spec, m.at)) {
            std::collections::hash_map::Entry::Vacant(e) => {
                let idx = self.spec_misses.len();
                e.insert(idx);
                self.spec_misses.push(m);
                self.spec_miss_owners.insert(m.spec);
            }
            std::collections::hash_map::Entry::Occupied(e) => {
                let slot = &mut self.spec_misses[*e.get()];
                if m.frame < slot.frame {
                    slot.frame = m.frame;
                }
            }
        }
    }

    /// Lookup evidence missing from specialization rows (§18.9.4 "Misses"),
    /// in recording order. Each miss has an owner and an anchor. A miss
    /// owned by the translation unit can affect the whole table.
    /// `subst_misses` separately counts misses that affect a substitution key.
    pub fn spec_misses(&self) -> &[SpecMiss] {
        &self.spec_misses
    }

    /// Whether `spec` has any ordinary miss, regardless of anchor.
    pub fn has_spec_miss_for(&self, spec: DeclId) -> bool {
        self.spec_miss_owners.contains(&spec)
    }

    // The found set of a dependent entry (spec/ast.md §18.12).

    /// The interned id of the found set `decls` with `how` and `flags`
    /// (one copy per distinct set).
    pub fn intern_found(&mut self, decls: &[FoundDecl], how: RefLookup, flags: u8) -> FoundSetId {
        let key: FoundKey = (how, flags, decls.into());
        if let Some(&s) = self.found_index.get(&key) {
            return s;
        }
        let s = FoundSetId::from_index(self.found_sets.len());
        let start = u32::try_from(self.found_decls.len()).expect("found-set elements exhausted");
        self.found_decls.extend_from_slice(decls);
        let len = decls.len() as u32;
        self.found_sets.push(FoundSetRec { start, len, how, flags });
        self.found_index.insert(key, s);
        s
    }

    /// Gives the dependent entry `id` the found set `s` when pattern
    /// nodes are recorded (§18.8). A final lookup also clears the entry's
    /// deferred member lookup classification.
    pub fn set_found(&mut self, id: WrittenRefId, s: FoundSetId) {
        if !self.on {
            return;
        }
        let set = self.found_sets[s.index()];
        if set.len != 0 && set.flags & (FOUND_DEPENDENT_BASE | FOUND_UNRESOLVED_USING) == 0 {
            // The template arguments or overload resolution can be
            // dependent even after member name lookup is finished.
            self.entries[id.index()].extra_flags &= !REF_DEPENDENT_TYPE_MEMBER;
        }
        if !self.attaches(id) {
            return;
        }
        let at = match self.found_rows.last() {
            Some(&(last, _)) if last < id => self.found_rows.len(),
            None => 0,
            _ => self.found_rows.partition_point(|&(e, _)| e < id),
        };
        match self.found_rows.get_mut(at) {
            Some(r) if r.0 == id => r.1 = s,
            _ => self.found_rows.insert(at, (id, s)),
        }
    }

    /// Removes the found set of entry `id`, which is no longer dependent
    /// (one branch when no entry has one; the newest row is the usual
    /// one: calls nest).
    #[inline]
    pub fn drop_found(&mut self, id: WrittenRefId) {
        if self.found_rows.is_empty() {
            return;
        }
        if self.found_rows.last().is_some_and(|&(e, _)| e == id) {
            self.found_rows.pop();
        } else if let Ok(i) = self.found_rows.binary_search_by_key(&id, |&(e, _)| e) {
            self.found_rows.remove(i);
        }
    }

    /// The interned id of the found set of entry `id` (equal ids are
    /// equal sets); `None` when it is not `DEPENDENT` or no lookup ran at
    /// its definition.
    pub fn found_set_id(&self, id: WrittenRefId) -> Option<FoundSetId> {
        if self.found_rows.is_empty() {
            return None;
        }
        let i = self.found_rows.binary_search_by_key(&id, |&(e, _)| e).ok()?;
        (self.entries.get(id.index())?.flags & REF_DEPENDENT != 0).then_some(self.found_rows[i].1)
    }

    /// The found set of entry `id` (§18.12): what the name's lookup at
    /// the template definition found. `None` when the entry is not
    /// `DEPENDENT`, or no lookup ran at its definition (a member of an
    /// unknown specialization, a dependent qualifier, a dependent type);
    /// `Some` with no element when lookup ran and found nothing.
    pub fn found_at_definition(&self, id: WrittenRefId) -> Option<FoundSet<'_>> {
        self.found_set_id(id).map(|s| self.found_set(s))
    }

    /// The interned found set `s`.
    pub fn found_set(&self, s: FoundSetId) -> FoundSet<'_> {
        let r = self.found_sets[s.index()];
        let lo = r.start as usize;
        FoundSet { decls: &self.found_decls[lo..lo + r.len as usize], how: r.how, flags: r.flags }
    }

    /// The number of distinct found sets.
    pub fn found_set_count(&self) -> usize {
        self.found_sets.len()
    }

    /// Every entry with a found set and its set's id, by entry (rows of
    /// entries no longer `DEPENDENT` included; [`found_set_id`](Self::found_set_id)
    /// leaves those out).
    pub fn found_rows(&self) -> &[(WrittenRefId, FoundSetId)] {
        &self.found_rows
    }

    /// The using-directive through which the definition lookup of
    /// dependent entry `id` found `decl` (an element's `decl`, §18.9.1).
    #[inline]
    pub fn found_udir(&self, id: WrittenRefId, decl: DeclId) -> Option<DeclId> {
        self.pattern_udir(id, decl)
    }

    /// The dependent entries whose found set has `d` as an element's
    /// `decl` (a first declaration) or `found` (the visible redeclaration
    /// or using-shadow lookup saw), in entry order: with the entries
    /// naming `d` and the pattern entries of
    /// [`specs_naming`](Self::specs_naming)`(d)`, what a rename of `d`
    /// edits (§18.12).
    pub fn entries_finding(&self, d: DeclId) -> impl Iterator<Item = WrittenRefId> + '_ {
        let hit: Vec<bool> = (0..self.found_sets.len())
            .map(|i| self.found_set(FoundSetId::from_index(i)).contains(d))
            .collect();
        self.found_rows
            .iter()
            .filter(move |&&(id, s)| {
                hit[s.index()] && self.entries[id.index()].flags & REF_DEPENDENT != 0
            })
            .map(|&(id, _)| id)
    }

    /// The bytes (live, reserved) of the found sets (§18.12): the rows,
    /// the sets, their elements and the content index (a hash map slot
    /// counted twice its pair, each key's list once more).
    pub fn found_mem(&self) -> (u64, u64) {
        let row = size_of::<(WrittenRefId, FoundSetId)>() as u64;
        let set = size_of::<FoundSetRec>() as u64;
        let el = size_of::<FoundDecl>() as u64;
        let key = (size_of::<(FoundKey, FoundSetId)>() as u64) * 2;
        let lists = self.found_decls.len() as u64 * el;
        let live = self.found_rows.len() as u64 * row
            + self.found_sets.len() as u64 * set
            + lists
            + self.found_index.len() as u64 * key
            + lists;
        let reserved = self.found_rows.capacity() as u64 * row
            + self.found_sets.capacity() as u64 * set
            + self.found_decls.capacity() as u64 * el
            + self.found_index.capacity() as u64 * key
            + lists;
        (live, reserved)
    }

    /// Records `r`, or returns the live entry with the same content
    /// (one resolution is kept once, §18.9.1).
    pub fn push_spec(&mut self, r: SpecRef) -> SpecRefId {
        debug_assert_eq!(
            r.unkeyed & !SPEC_UNKEYED_MASK,
            0,
            "SpecRef::unkeyed bit outside SPEC_UNKEYED_MASK: {:#x}",
            r.unkeyed,
        );
        let r = SpecRef { flags: r.flags & !SPEC_DEAD, ..r };
        let identity = r.identity();
        if let Some(&i) = self.spec_seen.get(&identity) {
            self.specs[i as usize].unkeyed |= r.unkeyed;
            return SpecRefId::from_index(i as usize);
        }
        let i = self.specs.len();
        self.specs.push(r);
        self.push_spec_mark();
        self.spec_seen.insert(identity, i as u32);
        let id = SpecRefId::from_index(i);
        if let Some(index) = &mut self.spec_occurrences {
            index.entry((r.entry, r.spec)).or_default().push(id);
        }
        id
    }

    /// Changes entry `id` by `f`; when another live entry then has the
    /// same content, `id` is dropped and that one returned.
    pub fn update_spec(&mut self, id: SpecRefId, f: impl FnOnce(&mut SpecRef)) -> SpecRefId {
        let i = id.index();
        let old = self.specs[i];
        if old.flags & SPEC_DEAD != 0 {
            return id;
        }
        let mut new = old;
        f(&mut new);
        debug_assert_eq!(
            new.unkeyed & !SPEC_UNKEYED_MASK,
            0,
            "SpecRef::unkeyed bit outside SPEC_UNKEYED_MASK: {:#x}",
            new.unkeyed,
        );
        new.flags &= !SPEC_DEAD;
        if new == old {
            return id;
        }
        let old_identity = old.identity();
        let new_identity = new.identity();
        if old_identity == new_identity {
            self.specs[i] = new;
            return id;
        }
        if self.spec_seen.get(&old_identity) == Some(&(i as u32)) {
            self.spec_seen.remove(&old_identity);
        }
        if let Some(&j) = self.spec_seen.get(&new_identity) {
            self.specs[j as usize].unkeyed |= new.unkeyed;
            self.specs[i].flags |= SPEC_DEAD;
            let merged = SpecRefId::from_index(j as usize);
            self.rekey_selection_place(SelectionPlace::Spec(id), SelectionPlace::Spec(merged));
            self.merge_spec_made_by(id, merged);
            return merged;
        }
        self.specs[i] = new;
        self.spec_seen.insert(new_identity, i as u32);
        if (old.entry, old.spec) != (new.entry, new.spec)
            && let Some(index) = &mut self.spec_occurrences
        {
            let ids = index.entry((new.entry, new.spec)).or_default();
            if let Err(at) = ids.binary_search(&id) {
                ids.insert(at, id);
            }
        }
        id
    }

    /// The rebuilt overload set `x` of pattern entry `entry` awaits
    /// overload resolution in specialization `spec`.
    pub fn defer_spec(&mut self, x: ExprId, entry: WrittenRefId, spec: DeclId) {
        self.defer_spec_outcome(x, entry, PendingSpec::Row(spec, None));
    }

    /// As [`Self::defer_spec`], for a set with no specialization key yet.
    pub fn defer_spec_outcome(&mut self, x: ExprId, entry: WrittenRefId, target: PendingSpec) {
        self.spec_pending.insert(x, (entry, target));
    }

    /// True when a rebuilt overload set awaits resolution.
    #[inline]
    pub fn has_spec_pending(&self) -> bool {
        !self.spec_pending.is_empty() || !self.subst.pending.is_empty()
    }

    /// The pattern entry and specialization of the rebuilt overload set
    /// `x` while it awaits resolution.
    pub fn spec_pending_for(&self, x: ExprId) -> Option<(WrittenRefId, DeclId)> {
        let &(entry, PendingSpec::Row(spec, _)) = self.spec_pending.get(&x)? else { return None };
        Some((entry, spec))
    }

    /// Whether the rebuilt overload set `x` awaits resolution, for a
    /// specialization's row, a key scope's row (§18.14.3) or both.
    pub fn is_spec_pending(&self, x: ExprId) -> bool {
        self.spec_pending.contains_key(&x) || self.subst.pending.contains_key(&x)
    }

    /// The pattern entry the rebuilt overload set `x` stands for while it
    /// awaits resolution, for a specialization or for a key scope alone.
    pub fn pending_entry(&self, x: ExprId) -> Option<WrittenRefId> {
        let spec = self.spec_pending.get(&x).map(|&(entry, _)| entry);
        spec.or_else(|| self.subst.pending.get(&x).map(|&(entry, _)| entry))
    }

    /// Takes the pending specialization row of `x` (it is being resolved).
    pub fn take_spec_pending(&mut self, x: ExprId) -> Option<(WrittenRefId, DeclId)> {
        let pair = self.spec_pending_for(x)?;
        self.spec_pending.remove(&x);
        Some(pair)
    }

    /// Takes the pending resolution of `x`, including unresolved row ownership.
    pub fn take_spec_outcome(&mut self, x: ExprId) -> Option<(WrittenRefId, PendingSpec)> {
        if self.spec_pending.is_empty() { None } else { self.spec_pending.remove(&x) }
    }

    /// The rebuilt overload set `x` of pattern entry `entry` awaits
    /// overload resolution inside key scope `scope` (§18.14.3).
    pub fn defer_subst(&mut self, x: ExprId, entry: WrittenRefId, scope: ScopeRef) {
        self.subst.pending.insert(x, (entry, scope));
    }

    /// The keyed half of the pending resolution of `x`, left pending.
    pub fn subst_pending_of(&self, x: ExprId) -> Option<(WrittenRefId, ScopeRef)> {
        if self.subst.pending.is_empty() { None } else { self.subst.pending.get(&x).copied() }
    }

    /// Takes the keyed half of the pending resolution of `x`.
    pub fn take_subst_pending(&mut self, x: ExprId) -> Option<(WrittenRefId, ScopeRef)> {
        if self.subst.pending.is_empty() { None } else { self.subst.pending.remove(&x) }
    }

    /// Some expressions still await overload resolution in this key scope.
    pub fn has_pending_subst_for(&self, exprs: &[ExprId], scope: ScopeRef) -> bool {
        !self.subst.pending.is_empty()
            && exprs.iter().any(|x| {
                self.subst
                    .pending
                    .get(x)
                    .is_some_and(|&(_, s)| s.index == scope.index && s.serial == scope.serial)
            })
    }

    /// Removes pending overload-set entries `exprs` belonging to `scope`
    /// (used when a discarded pack probe is truncated).
    pub fn prune_subst_pending(&mut self, exprs: &[ExprId], scope: ScopeRef) {
        if self.subst.pending.is_empty() {
            return;
        }
        for &x in exprs {
            if self
                .subst
                .pending
                .get(&x)
                .is_some_and(|&(_, s)| s.index == scope.index && s.serial == scope.serial)
            {
                self.subst.pending.remove(&x);
            }
        }
    }

    /// Counts pending overload-set entries still awaiting resolution for
    /// `scope` (and removes them when the scope closes).
    pub fn drain_subst_pending_for(&mut self, scope: ScopeRef) -> usize {
        if self.subst.pending.is_empty() {
            return 0;
        }
        let before = self.subst.pending.len();
        self.subst
            .pending
            .retain(|_, &mut (_, s)| !(s.index == scope.index && s.serial == scope.serial));
        before - self.subst.pending.len()
    }

    /// Remembers that resolving the overload set `x` made the keyed row
    /// `index` of scope `scope`.
    pub fn set_subst_last(&mut self, x: ExprId, scope: ScopeRef, index: u32) {
        self.subst.last = Some((x, scope, index));
        if let Some(w) = self.watch_of(x) {
            w.key = Some((scope, index));
        }
    }

    /// The keyed row resolving the overload set `x` made, once (kept by
    /// [`watch_spec_last`](Self::watch_spec_last) as for
    /// [`take_spec_last`](Self::take_spec_last)).
    pub fn take_subst_last(&mut self, x: ExprId) -> Option<(ScopeRef, u32)> {
        let watched = self.watch_of(x).and_then(|w| w.key.take());
        match self.subst.last.take() {
            Some((e, s, i)) if e == x => Some((s, i)),
            other => {
                self.subst.last = other;
                watched
            }
        }
    }

    /// The rebuilt overload set `from` goes on as `to`.
    pub fn retarget_spec(&mut self, from: ExprId, to: ExprId) {
        if let Some(p) = self.spec_pending.remove(&from) {
            self.spec_pending.insert(to, p);
        }
        if let Some(p) = self.subst.pending.remove(&from) {
            self.subst.pending.insert(to, p);
        }
        if let Some(id) = self.spec_nodes.remove(&PatternNode::Expr(from)) {
            self.spec_nodes.insert(PatternNode::Expr(to), id);
        }
    }

    /// Remembers that resolving the overload set `x` made entry `id`.
    pub fn set_spec_last(&mut self, x: ExprId, id: SpecRefId) {
        self.spec_last = Some((x, id));
        if let Some(w) = self.watch_of(x) {
            w.spec = Some(id);
        }
    }

    /// The entry resolving the overload set `x` made, once: from the
    /// last-resolution slot, or kept by [`watch_spec_last`](Self::watch_spec_last)
    /// when a nested resolution overwrote the slot meanwhile.
    pub fn take_spec_last(&mut self, x: ExprId) -> Option<SpecRefId> {
        let watched = self.watch_of(x).and_then(|w| w.spec.take());
        match self.spec_last.take() {
            Some((e, id)) if e == x => Some(id),
            other => {
                self.spec_last = other;
                watched
            }
        }
    }

    /// The rows resolving the rebuilt overload set `x` makes are kept for
    /// [`take_spec_last`](Self::take_spec_last) and
    /// [`take_subst_last`](Self::take_subst_last) until
    /// [`unwatch_spec_last`](Self::unwatch_spec_last), whatever nested
    /// resolutions happen in between (§18.9.4, WP-3959).
    pub fn watch_spec_last(&mut self, x: ExprId) {
        self.spec_watch.push(SpecWatch { set: x, spec: None, key: None });
    }

    /// Ends [`watch_spec_last`](Self::watch_spec_last) for `x`.
    pub fn unwatch_spec_last(&mut self, x: ExprId) {
        if let Some(i) = self.spec_watch.iter().rposition(|w| w.set == x) {
            self.spec_watch.remove(i);
        }
    }

    /// Preserves any entry already recorded for `x` in `spec_last` or
    /// `subst.last` on the watch stack until
    /// [`unwatch_spec_last`](Self::unwatch_spec_last), so nested resolutions
    /// (call arguments or lazy instantiations before `act_on_call`) cannot
    /// overwrite them.
    pub fn preserve_spec_last(&mut self, x: ExprId) -> bool {
        let spec = self.spec_last.filter(|&(e, _)| e == x).map(|(_, id)| id);
        let key = self.subst.last.filter(|&(e, _, _)| e == x).map(|(_, s, i)| (s, i));
        if spec.is_none() && key.is_none() {
            return false;
        }
        self.spec_watch.push(SpecWatch { set: x, spec, key });
        true
    }

    /// The innermost watch of the overload set `x`.
    #[inline]
    fn watch_of(&mut self, x: ExprId) -> Option<&mut SpecWatch> {
        if self.spec_watch.is_empty() {
            return None;
        }
        self.spec_watch.iter_mut().rev().find(|w| w.set == x)
    }

    /// Sets (or clears, returning the previous one) the specialization
    /// the instantiation frames below depth `depth` stand for (§18.9.2).
    pub fn set_spec_key(&mut self, k: Option<(u32, DeclId)>) -> Option<(u32, DeclId)> {
        std::mem::replace(&mut self.spec_key, k)
    }

    /// The specialization set by [`set_spec_key`](Self::set_spec_key).
    #[inline]
    pub fn spec_key(&self) -> Option<(u32, DeclId)> {
        self.spec_key
    }

    /// Remembers the lookup-context (naming) class `naming` of the
    /// non-overloaded member or qualified-member expression `e` just built.
    /// Overwriting an unconsumed entry is expected because non-dependent and
    /// sema-synthesized accesses have no `PatternNode::Expr`.
    #[inline]
    pub fn set_last_naming(&mut self, e: ExprId, naming: DeclId) {
        self.last_naming = Some((e, naming));
    }

    /// Consumes the remembered naming class if it belongs to `e` or
    /// `peeled`, clearing the slot unconditionally so a stale value never
    /// attaches to a later expression.
    #[inline]
    pub fn take_last_naming(&mut self, e: ExprId, peeled: ExprId) -> Option<DeclId> {
        self.last_naming.take().and_then(|(id, naming)| (id == e || id == peeled).then_some(naming))
    }

    /// Reads the remembered naming class for `e` or `peeled` without clearing it.
    #[inline]
    pub fn peek_last_naming(&self, e: ExprId, peeled: ExprId) -> Option<DeclId> {
        self.last_naming.and_then(|(id, naming)| (id == e || id == peeled).then_some(naming))
    }

    /// Remembers the declaration found-but-unusable for recovery expression `e`.
    #[inline]
    pub fn set_last_found(&mut self, e: ExprId, found: DeclId) {
        self.last_found = Some((e, found));
    }

    /// Consumes the remembered found declaration if it belongs to `e` or
    /// `peeled`, clearing the slot unconditionally so a stale value never
    /// attaches to a later expression.
    #[inline]
    pub fn take_last_found(&mut self, e: ExprId, peeled: ExprId) -> Option<DeclId> {
        self.last_found.take().and_then(|(id, found)| (id == e || id == peeled).then_some(found))
    }

    /// Reads the remembered found declaration for `e` or `peeled` without clearing it.
    #[inline]
    pub fn peek_last_found(&self, e: ExprId, peeled: ExprId) -> Option<DeclId> {
        self.last_found.and_then(|(id, found)| (id == e || id == peeled).then_some(found))
    }

    /// The specializations of the live entries recorded since `mark`.
    pub fn spec_keys_since(&self, mark: u32) -> Vec<DeclId> {
        let mut v: Vec<DeclId> = self.specs[(mark as usize).min(self.specs.len())..]
            .iter()
            .filter(|r| r.flags & SPEC_DEAD == 0)
            .map(|r| r.spec)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The position of the per-specialization table, for
    /// [`drop_specs_since`](Self::drop_specs_since).
    #[inline]
    pub fn spec_mark(&self) -> u32 {
        self.specs.len() as u32
    }

    /// Raw length of `specs` (including dropped rows), for capturing
    /// member-partial `outer_bound` slices.
    #[inline]
    pub fn spec_len_raw(&self) -> usize {
        self.specs.len()
    }

    /// Slice of raw `specs` rows added since `before` (caller checks
    /// `flags & SPEC_DEAD == 0`).
    #[inline]
    pub fn specs_raw_since(&self, before: usize) -> &[SpecRef] {
        self.specs.get(before..).unwrap_or(&[])
    }

    /// Drops the entries recorded since `mark` whose specialization
    /// `drop` selects (a SFINAE substitution's, §18.9.3).
    pub fn drop_specs_since(&mut self, mark: u32, drop: impl Fn(DeclId) -> bool) {
        for i in mark as usize..self.specs.len() {
            let r = self.specs[i];
            if r.flags & SPEC_DEAD == 0 && drop(r.spec) {
                let identity = r.identity();
                if self.spec_seen.get(&identity) == Some(&(i as u32)) {
                    self.spec_seen.remove(&identity);
                }
                self.specs[i].flags |= SPEC_DEAD;
                self.drop_selection_place(SelectionPlace::Spec(SpecRefId::from_index(i)));
            }
        }
    }

    /// Moves the live entries recorded since `mark` under specialization
    /// `from` to specialization `to` (a function template's default
    /// template argument, substituted before the specialization it is
    /// part of was formed, §18.9.3). One that `to` already has is
    /// dropped (one resolution is kept once, §18.9.1).
    pub fn rekey_specs_since(&mut self, mark: u32, from: DeclId, to: DeclId) {
        for i in mark as usize..self.specs.len() {
            let r = self.specs[i];
            if r.flags & SPEC_DEAD == 0 && r.spec == from {
                // A row of the specialization is not template-keyed.
                self.forget_spec_made_by(SpecRefId::from_index(i));
                let _ = self.update_spec(SpecRefId::from_index(i), |r| {
                    r.spec = to;
                    r.unkeyed = 0;
                });
            }
        }
    }

    /// Every live per-specialization entry, in recording order.
    pub fn specs(&self) -> impl Iterator<Item = (SpecRefId, &SpecRef)> + '_ {
        self.specs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.flags & SPEC_DEAD == 0)
            .map(|(i, r)| (SpecRefId::from_index(i), r))
    }

    /// The live per-specialization entries of `range`, a range of raw
    /// indices ([`UnattachedRows::specs`]).
    pub fn specs_in(&self, range: (u32, u32)) -> impl Iterator<Item = (SpecRefId, &SpecRef)> + '_ {
        let n = range.1.saturating_sub(range.0) as usize;
        let rows = self.specs.iter().enumerate().skip(range.0 as usize).take(n);
        rows.filter(|(_, r)| r.flags & SPEC_DEAD == 0).map(|(i, r)| (SpecRefId::from_index(i), r))
    }

    /// The per-specialization entry `id`.
    pub fn spec(&self, id: SpecRefId) -> &SpecRef {
        &self.specs[id.index()]
    }

    /// The `(SpecRefId, &SpecRef)` at raw index `index`, if in bounds and live.
    #[inline]
    pub fn spec_id_at(&self, index: usize) -> Option<(SpecRefId, &SpecRef)> {
        let r = self.specs.get(index)?;
        (r.flags & SPEC_DEAD == 0).then(|| (SpecRefId::from_index(index), r))
    }

    /// The number of live per-specialization entries.
    pub fn spec_len(&self) -> usize {
        self.spec_seen.len()
    }

    /// The per-specialization entries of pattern entry `id`.
    pub fn specs_of(&self, id: WrittenRefId) -> impl Iterator<Item = (SpecRefId, &SpecRef)> + '_ {
        self.specs().filter(move |(_, r)| r.entry == id)
    }

    /// The per-specialization entries of specialization `d`.
    pub fn specs_for(&self, d: DeclId) -> impl Iterator<Item = (SpecRefId, &SpecRef)> + '_ {
        self.specs().filter(move |(_, r)| r.spec == d)
    }

    /// Live rows for one written occurrence and one exact specialization,
    /// in recording order. A rekeyed or dropped row can leave an older
    /// index entry, so the lookup checks its current owner and liveness.
    pub fn specs_at(
        &mut self,
        entry: WrittenRefId,
        spec: DeclId,
    ) -> impl Iterator<Item = (SpecRefId, &SpecRef)> + '_ {
        let specs = &self.specs;
        let index = self.spec_occurrences.get_or_insert_with(|| {
            crate::expr::note_search_steps(specs.len() as u64);
            let mut index = SpecOccurrenceIndex::default();
            for (i, r) in specs.iter().enumerate().filter(|(_, r)| r.flags & SPEC_DEAD == 0) {
                index.entry((r.entry, r.spec)).or_default().push(SpecRefId::from_index(i));
            }
            index
        });
        let ids = index.get(&(entry, spec)).map_or(&[][..], Vec::as_slice);
        crate::expr::note_search_steps(1 + ids.len() as u64);
        ids.iter().filter_map(move |&id| {
            let r = &specs[id.index()];
            (r.flags & SPEC_DEAD == 0 && r.entry == entry && r.spec == spec).then_some((id, r))
        })
    }

    /// The per-specialization entries that name `d`, as their entity or
    /// as the declaration lookup found: with the main table's entries
    /// naming `d`, every written occurrence a rename of `d` changes
    /// (§18.9.1).
    pub fn specs_naming(&self, d: DeclId) -> impl Iterator<Item = (SpecRefId, &SpecRef)> + '_ {
        self.specs().filter(move |(_, r)| r.entity == Some(d) || r.found == Some(d))
    }

    /// The live per-specialization entries grouped by pattern entry, for
    /// clients that query many entries (one pass).
    pub fn specs_by_entry(&self) -> HashMap<WrittenRefId, Vec<SpecRefId>> {
        let mut m: HashMap<WrittenRefId, Vec<SpecRefId>> = HashMap::new();
        for (id, r) in self.specs() {
            m.entry(r.entry).or_default().push(id);
        }
        m
    }

    /// A per-specialization entry's argument-dependent set (§18.7.4).
    pub fn spec_adl_set(&self, r: &SpecRef) -> Option<&AdlSet> {
        r.adl.map(|s| self.adl_set_of(s))
    }

    /// A per-specialization entry's looked-up names (§18.16).
    pub fn spec_lookup_names(&self, r: &SpecRef) -> &[DeclName] {
        r.routes.map_or(&[], |s| self.lookup_names_of(s))
    }

    /// A per-specialization entry's lookup routes (§18.16).
    pub fn spec_routes(&self, r: &SpecRef) -> &[Route] {
        r.routes.map_or(&[], |s| self.routes_of(s))
    }

    /// [`Self::route_selected`] for a route of a per-specialization entry.
    pub fn spec_route_selected(&self, r: &SpecRef, route: &Route) -> bool {
        self.selects_route(self.get(r.entry).role, r.routes, r.entity, r.found, route)
    }

    /// True when per-specialization entry `r` has [`ROUTES_COMPLETE`] set.
    pub fn spec_routes_complete(&self, r: &SpecRef) -> bool {
        r.routes.is_some_and(|s| self.route_flags_of(s) & ROUTES_COMPLETE != 0)
    }

    /// [`route_state`](Self::route_state) of per-specialization entry `r`.
    pub fn spec_route_state(&self, r: &SpecRef) -> RouteState {
        self.route_state_of(r.routes)
    }

    /// The using-directive entry `id` was found through (§18.7.3).
    pub fn using_directive(&self, id: WrittenRefId) -> Option<DeclId> {
        self.extra.get(&id).and_then(|x| x.udir)
    }

    /// The interned id of entry `id`'s argument-dependent set: equal ids
    /// are equal sets.
    pub fn adl_set_id(&self, id: WrittenRefId) -> Option<AdlSetId> {
        self.extra.get(&id).and_then(|x| x.adl)
    }

    /// Entry `id`'s argument-dependent set (§18.7.4).
    pub fn adl_set(&self, id: WrittenRefId) -> Option<&AdlSet> {
        self.adl_set_id(id).map(|s| &self.adl_sets[(s.0.get() - 1) as usize])
    }

    /// The number of distinct argument-dependent sets.
    pub fn adl_set_count(&self) -> usize {
        self.adl_sets.len()
    }

    /// The cached using-directive of namespace `holder` nominating
    /// `nominated` (§18.7.3): `None` when not looked up yet.
    pub fn cached_directive(&self, holder: DeclId, nominated: DeclId) -> Option<Option<DeclId>> {
        self.udir_cache.get(&(holder, nominated)).copied()
    }

    /// Caches the answer of [`cached_directive`](Self::cached_directive).
    pub fn cache_directive(&mut self, holder: DeclId, nominated: DeclId, d: Option<DeclId>) {
        self.udir_cache.insert((holder, nominated), d);
    }

    /// The position of the token-less table, for
    /// [`drop_token_less_since`](Self::drop_token_less_since).
    #[inline]
    pub fn token_less_mark(&self) -> u32 {
        self.token_less.len() as u32
    }

    /// The live non-dependent (`spec: None`) token-less rows recorded
    /// since `mark` are held by `holder`, whatever context recorded them,
    /// and no later claim moves them (spec/ast.md §18.15.1: a coroutine's
    /// implicit initial and final suspend points, built at its first
    /// `co_await` or `co_yield`, possibly inside a variable's
    /// initializer). A row the change makes a duplicate of a live one is
    /// dropped.
    pub fn pin_token_less_since(&mut self, mark: u32, holder: DeclId) {
        for i in mark as usize..self.token_less.len() {
            let r = self.token_less[i];
            if r.flags & TOKEN_LESS_DEAD != 0 || r.spec.is_some() {
                continue;
            }
            let idx = i as u32;
            if self.token_less_pinned.last().is_none_or(|&l| l < idx) {
                self.token_less_pinned.push(idx);
            }
            if r.holder == Some(holder) {
                continue;
            }
            if self.token_less_seen.get(&r) == Some(&idx) {
                self.token_less_seen.remove(&r);
            }
            let updated = TokenLessSelection { holder: Some(holder), ..r };
            if let Some(&existing) = self.token_less_seen.get(&updated) {
                self.token_less[i].flags |= TOKEN_LESS_DEAD;
                self.dec_token_less_pattern(&r);
                self.unindex_token_less_cause(r.cause, idx);
                self.rekey_selection_place(
                    SelectionPlace::TokenLess(TokenLessId::from_index(i)),
                    SelectionPlace::TokenLess(TokenLessId::from_index(existing as usize)),
                );
            } else {
                self.token_less[i] = updated;
                self.token_less_seen.insert(updated, idx);
            }
        }
    }

    #[inline]
    fn token_less_key(r: &TokenLessSelection) -> TokenLessKey {
        (r.spec, r.loc, r.role, r.index, r.entity)
    }

    #[inline]
    fn inc_token_less_pattern(&mut self, r: &TokenLessSelection) {
        if r.flags & TOKEN_LESS_DEPENDENT != 0 {
            return;
        }
        *self.token_less_pattern.entry(Self::token_less_key(r)).or_insert(0) += 1;
    }

    #[inline]
    fn dec_token_less_pattern(&mut self, r: &TokenLessSelection) {
        if r.flags & TOKEN_LESS_DEPENDENT != 0 {
            return;
        }
        if let std::collections::hash_map::Entry::Occupied(mut e) =
            self.token_less_pattern.entry(Self::token_less_key(r))
        {
            let count = e.get_mut();
            if *count <= 1 {
                e.remove();
            } else {
                *count -= 1;
            }
        }
    }

    #[inline]
    fn index_token_less_cause(&mut self, cause: TokenLessCause, idx: u32) {
        if cause == TokenLessCause::None {
            return;
        }
        match self.token_less_by_cause.entry(cause) {
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(CauseIndices::One(idx));
            }
            std::collections::hash_map::Entry::Occupied(mut e) => match e.get_mut() {
                CauseIndices::One(prev) => {
                    let a = *prev;
                    let v = if a <= idx { vec![a, idx] } else { vec![idx, a] };
                    *e.get_mut() = CauseIndices::Many(v);
                }
                CauseIndices::Many(v) => {
                    if v.last().is_none_or(|&last| last <= idx) {
                        v.push(idx);
                    } else {
                        let pos = v.partition_point(|&x| x < idx);
                        v.insert(pos, idx);
                    }
                }
            },
        }
    }

    #[inline]
    fn unindex_token_less_cause(&mut self, cause: TokenLessCause, idx: u32) {
        if cause == TokenLessCause::None {
            return;
        }
        if let std::collections::hash_map::Entry::Occupied(mut e) =
            self.token_less_by_cause.entry(cause)
        {
            let remove_entry = match e.get_mut() {
                CauseIndices::One(a) => *a == idx,
                CauseIndices::Many(v) => {
                    if v.last() == Some(&idx) {
                        v.pop();
                    } else if let Some(pos) = v.iter().rposition(|&x| x == idx) {
                        v.remove(pos);
                    }
                    if v.is_empty() {
                        true
                    } else {
                        if v.len() == 1 {
                            let only = v[0];
                            *e.get_mut() = CauseIndices::One(only);
                        }
                        false
                    }
                }
            };
            if remove_entry {
                e.remove();
            }
        }
    }

    /// Records a token-less selection row (§18.15, WP-3706) and returns its
    /// live [`TokenLessId`], or `None` when recording is off. An identical
    /// live row is deduplicated and its existing id is returned.
    pub fn push_token_less(&mut self, mut row: TokenLessSelection) -> Option<TokenLessId> {
        if !self.on {
            return None;
        }
        row.flags &= !TOKEN_LESS_DEAD;
        if let Some(&existing) = self.token_less_seen.get(&row) {
            return Some(TokenLessId::from_index(existing as usize));
        }
        let idx = self.token_less.len() as u32;
        self.inc_token_less_pattern(&row);
        self.index_token_less_cause(row.cause, idx);
        self.token_less.push(row);
        self.token_less_seen.insert(row, idx);
        Some(TokenLessId::from_index(idx as usize))
    }

    /// Replaces the cause of the most recent live token-less row matching `old`
    /// with `new` (used when `qualify_prvalue` or `cast_to` replaces a freshly
    /// built `ImplicitCastExpr`).
    pub fn replace_token_less_cause(&mut self, old: TokenLessCause, new: TokenLessCause) {
        self.replace_token_less_cause_since(0, old, new);
    }

    /// Like [`replace_token_less_cause`](Self::replace_token_less_cause), but
    /// ignores rows recorded before `min_mark` (for example, before an
    /// enclosing speculative capture opened).
    pub fn replace_token_less_cause_since(
        &mut self,
        min_mark: u32,
        old: TokenLessCause,
        new: TokenLessCause,
    ) {
        if !self.on || old == new || old == TokenLessCause::None {
            return;
        }
        crate::expr::note_search_steps(1);
        let Some(idx) = self.token_less_by_cause.get(&old).and_then(|slot| match slot {
            CauseIndices::One(i) => Some(*i),
            CauseIndices::Many(v) => v.last().copied(),
        }) else {
            return;
        };
        if idx < min_mark {
            return;
        }
        let i = idx as usize;
        let r = self.token_less[i];
        debug_assert!(r.flags & TOKEN_LESS_DEAD == 0 && r.cause == old);
        if self.token_less_seen.get(&r) == Some(&idx) {
            self.token_less_seen.remove(&r);
        }
        self.unindex_token_less_cause(old, idx);
        let mut updated = r;
        updated.cause = new;
        if let Some(&existing) = self.token_less_seen.get(&updated) {
            self.token_less[i].flags |= TOKEN_LESS_DEAD;
            self.dec_token_less_pattern(&r);
            self.rekey_selection_place(
                SelectionPlace::TokenLess(TokenLessId::from_index(i)),
                SelectionPlace::TokenLess(TokenLessId::from_index(existing as usize)),
            );
        } else {
            self.token_less[i] = updated;
            self.token_less_seen.insert(updated, idx);
            self.index_token_less_cause(new, idx);
        }
    }

    /// Replaces the cause of live token-less row `id` with `new`, rekeying any
    /// selection-place attempt links if the updated row deduplicates against an
    /// existing live row. Returns the surviving live [`TokenLessId`].
    pub fn replace_token_less_cause_by_id(
        &mut self,
        id: TokenLessId,
        new: TokenLessCause,
    ) -> TokenLessId {
        if !self.on {
            return id;
        }
        let i = id.index();
        let Some(&r) = self.token_less.get(i) else { return id };
        if r.flags & TOKEN_LESS_DEAD != 0 || r.cause == new {
            return id;
        }
        let idx = i as u32;
        if self.token_less_seen.get(&r) == Some(&idx) {
            self.token_less_seen.remove(&r);
        }
        self.unindex_token_less_cause(r.cause, idx);
        let mut updated = r;
        updated.cause = new;
        if let Some(&existing) = self.token_less_seen.get(&updated) {
            self.token_less[i].flags |= TOKEN_LESS_DEAD;
            self.dec_token_less_pattern(&r);
            let target = TokenLessId::from_index(existing as usize);
            self.rekey_selection_place(
                SelectionPlace::TokenLess(id),
                SelectionPlace::TokenLess(target),
            );
            target
        } else {
            self.token_less[i] = updated;
            self.token_less_seen.insert(updated, idx);
            self.index_token_less_cause(new, idx);
            id
        }
    }

    /// Live `(TokenLessId, &TokenLessSelection)` rows indexed under `cause` in
    /// recording order (O(1) via `token_less_by_cause`).
    pub fn token_less_ids_for_cause(
        &self,
        cause: TokenLessCause,
    ) -> impl Iterator<Item = (TokenLessId, &TokenLessSelection)> + '_ {
        let indices: &[u32] = match self.token_less_by_cause.get(&cause) {
            Some(CauseIndices::One(i)) => std::slice::from_ref(i),
            Some(CauseIndices::Many(v)) => v.as_slice(),
            None => &[],
        };
        indices.iter().filter_map(|&idx| {
            let i = idx as usize;
            let r = self.token_less.get(i)?;
            (r.flags & TOKEN_LESS_DEAD == 0).then_some((TokenLessId::from_index(i), r))
        })
    }

    /// True if a live token-less selection has already been recorded for
    /// `(spec, loc, role, index, entity)`.
    #[inline]
    pub fn has_token_less_key(
        &self,
        spec: Option<DeclId>,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
        entity: Option<DeclId>,
    ) -> bool {
        self.token_less_pattern.contains_key(&(spec, loc, role, index, entity))
    }

    /// The distinct specialization keys of live token-less rows recorded
    /// since `mark`.
    pub fn token_less_keys_since(&self, mark: u32) -> Vec<DeclId> {
        let mut keys = Vec::new();
        for r in self.token_less.iter().skip(mark as usize) {
            crate::expr::note_search_steps(1);
            if r.flags & TOKEN_LESS_DEAD == 0
                && let Some(s) = r.spec
                && !keys.contains(&s)
            {
                keys.push(s);
            }
        }
        keys
    }

    /// Drops live token-less rows recorded since `mark` whose `spec` satisfies
    /// `drop` (discarded speculative captures, §18.15.1).
    pub fn drop_token_less_matching(&mut self, mark: u32, drop: impl Fn(Option<DeclId>) -> bool) {
        for i in mark as usize..self.token_less.len() {
            crate::expr::note_search_steps(1);
            let r = self.token_less[i];
            if r.flags & TOKEN_LESS_DEAD == 0 && drop(r.spec) {
                self.drop_token_less_row(TokenLessId::from_index(i));
            }
        }
    }

    /// Drops live token-less row `id` (and the attempt links of its place);
    /// a dead or unknown row is left alone.
    pub fn drop_token_less_row(&mut self, id: TokenLessId) {
        let i = id.index();
        let Some(&r) = self.token_less.get(i) else { return };
        if r.flags & TOKEN_LESS_DEAD != 0 {
            return;
        }
        if self.token_less_seen.get(&r) == Some(&(i as u32)) {
            self.token_less_seen.remove(&r);
        }
        self.token_less[i].flags |= TOKEN_LESS_DEAD;
        self.dec_token_less_pattern(&r);
        self.unindex_token_less_cause(r.cause, i as u32);
        self.drop_selection_place(SelectionPlace::TokenLess(id));
    }

    /// Drops the token-less rows recorded since `mark` whose specialization
    /// `drop` selects (SFINAE rollback, §18.9.3 / §18.15.1).
    pub fn drop_token_less_since(&mut self, mark: u32, drop: impl Fn(DeclId) -> bool) {
        self.drop_token_less_matching(mark, |s| s.is_some_and(&drop));
    }

    /// Moves live token-less rows recorded since `mark` under specialization
    /// `from` to `to` (default template argument deduction, §18.9.3).
    pub fn rekey_token_less_since(&mut self, mark: u32, from: DeclId, to: DeclId) {
        for i in mark as usize..self.token_less.len() {
            crate::expr::note_search_steps(1);
            let r = self.token_less[i];
            if r.flags & TOKEN_LESS_DEAD == 0 && r.spec == Some(from) {
                self.forget_token_less_made_by(TokenLessId::from_index(i));
                if self.token_less_seen.get(&r) == Some(&(i as u32)) {
                    self.token_less_seen.remove(&r);
                }
                self.dec_token_less_pattern(&r);
                let mut updated = r;
                updated.spec = Some(to);
                if let Some(&existing) = self.token_less_seen.get(&updated) {
                    self.token_less[i].flags |= TOKEN_LESS_DEAD;
                    self.unindex_token_less_cause(r.cause, i as u32);
                    self.rekey_selection_place(
                        SelectionPlace::TokenLess(TokenLessId::from_index(i)),
                        SelectionPlace::TokenLess(TokenLessId::from_index(existing as usize)),
                    );
                } else {
                    self.token_less[i] = updated;
                    self.token_less_seen.insert(updated, i as u32);
                    self.inc_token_less_pattern(&updated);
                }
            }
        }
    }

    /// Every live token-less selection, in recording order (§18.15.4).
    pub fn token_less_selections(&self) -> impl Iterator<Item = &TokenLessSelection> + '_ {
        self.token_less.iter().filter(|r| r.flags & TOKEN_LESS_DEAD == 0)
    }

    /// Every live token-less selection with its [`TokenLessId`], in recording
    /// order (§18.15.4, WP-4790).
    pub fn token_less_entries(
        &self,
    ) -> impl Iterator<Item = (TokenLessId, &TokenLessSelection)> + '_ {
        self.token_less
            .iter()
            .enumerate()
            .filter(|(_, r)| r.flags & TOKEN_LESS_DEAD == 0)
            .map(|(i, r)| (TokenLessId::from_index(i), r))
    }

    /// The token-less selection row `id` (§18.15.4, WP-4790).
    pub fn token_less(&self, id: TokenLessId) -> &TokenLessSelection {
        &self.token_less[id.index()]
    }

    /// The number of live token-less selections.
    pub fn token_less_len(&self) -> usize {
        self.token_less_seen.len()
    }

    /// The total number of token-less rows pushed so far (including dropped
    /// rows), for mark-bounded lookups and `AttemptOwner::Key` marks.
    #[inline]
    pub fn token_less_len_raw(&self) -> usize {
        self.token_less.len()
    }

    /// Returns the live token-less row at raw `index`, if in bounds and not dead.
    #[inline]
    pub fn token_less_id_at(&self, index: usize) -> Option<(TokenLessId, &TokenLessSelection)> {
        let r = self.token_less.get(index)?;
        (r.flags & TOKEN_LESS_DEAD == 0).then_some((TokenLessId::from_index(index), r))
    }

    /// Live token-less selections caused by `cause`, in recording order.
    pub fn token_less_for(
        &self,
        cause: TokenLessCause,
    ) -> impl Iterator<Item = &TokenLessSelection> + '_ {
        self.token_less_selections().filter(move |r| r.cause == cause)
    }

    /// Live token-less selections naming `decl` as `entity` or `found`.
    pub fn token_less_naming(
        &self,
        decl: DeclId,
    ) -> impl Iterator<Item = &TokenLessSelection> + '_ {
        self.token_less_selections()
            .filter(move |r| r.entity == Some(decl) || r.found == Some(decl))
    }

    /// The argument-dependent set of a token-less selection (§18.7.4).
    pub fn token_less_adl_set(&self, r: &TokenLessSelection) -> Option<&AdlSet> {
        r.adl.map(|s| self.adl_set_of(s))
    }

    /// The looked-up names of a token-less selection (§18.16).
    pub fn token_less_lookup_names(&self, r: &TokenLessSelection) -> &[DeclName] {
        r.routes.map_or(&[], |s| self.lookup_names_of(s))
    }

    /// The lookup routes of a token-less selection (§18.16).
    pub fn token_less_routes(&self, r: &TokenLessSelection) -> &[Route] {
        r.routes.map_or(&[], |s| self.routes_of(s))
    }

    /// True when token-less selection `r` has [`ROUTES_COMPLETE`] set.
    pub fn token_less_routes_complete(&self, r: &TokenLessSelection) -> bool {
        r.routes.is_some_and(|s| self.route_flags_of(s) & ROUTES_COMPLETE != 0)
    }

    /// [`route_state`](Self::route_state) of token-less selection `r`.
    pub fn token_less_route_state(&self, r: &TokenLessSelection) -> RouteState {
        self.route_state_of(r.routes)
    }

    /// Records the definition-context ordinary lookup routes of candidate
    /// `cand` (its first declaration) for dependent range-for statement `stmt`
    /// (§18.15.2, WP-4786).
    pub fn note_stmt_ord_routes(&mut self, stmt: StmtId, cand: DeclId, rs: RouteSetId) {
        if self.on {
            self.stmt_ord_routes.entry((stmt, cand)).or_insert(rs);
        }
    }

    /// The definition-context ordinary lookup routes of candidate `cand` (its
    /// first declaration) for dependent range-for statement `stmt`, if stored.
    pub fn stmt_ord_routes(&self, stmt: StmtId, cand: DeclId) -> Option<RouteSetId> {
        self.stmt_ord_routes.get(&(stmt, cand)).copied()
    }

    /// Records the using-directive through which definition-context ordinary
    /// lookup found candidate `cand` (its first declaration) for dependent
    /// range-for statement `stmt` (§18.15.2, WP-4786).
    pub fn note_stmt_udir(&mut self, stmt: StmtId, cand: DeclId, udir: DeclId) {
        if self.on {
            self.stmt_udirs.entry((stmt, cand)).or_insert(udir);
        }
    }

    /// The using-directive through which definition-context ordinary lookup
    /// found candidate `cand` for dependent range-for statement `stmt`, if any.
    pub fn stmt_udir(&self, stmt: StmtId, cand: DeclId) -> Option<DeclId> {
        self.stmt_udirs.get(&(stmt, cand)).copied()
    }

    /// Maps a still-dependent rebuilt `CXXForRangeStmt` `rebuilt` back to its
    /// root pattern `CXXForRangeStmt` `root` (§18.15.2, WP-4786).
    pub fn note_stmt_pattern_origin(&mut self, rebuilt: StmtId, root: StmtId) {
        if self.on && rebuilt != root {
            self.stmt_pattern_origins.insert(rebuilt, root);
        }
    }

    /// The root pattern `CXXForRangeStmt` of still-dependent rebuilt statement
    /// `stmt`, if any.
    pub fn stmt_pattern_origin(&self, stmt: StmtId) -> Option<StmtId> {
        self.stmt_pattern_origins.get(&stmt).copied()
    }

    /// All stored `(pattern_stmt, candidate_first_decl) -> RouteSetId` entries
    /// (for module-image carriage).
    pub fn stmt_ord_routes_iter(
        &self,
    ) -> impl Iterator<Item = ((StmtId, DeclId), RouteSetId)> + '_ {
        self.stmt_ord_routes.iter().map(|(&k, &v)| (k, v))
    }

    /// All stored `(pattern_stmt, candidate_first_decl) -> udir` entries (for
    /// module-image carriage).
    pub fn stmt_udirs_iter(&self) -> impl Iterator<Item = ((StmtId, DeclId), DeclId)> + '_ {
        self.stmt_udirs.iter().map(|(&k, &v)| (k, v))
    }

    /// All stored `(rebuilt_stmt, root_pattern_stmt)` origin pairs (for
    /// module-image carriage).
    pub fn stmt_pattern_origins_iter(&self) -> impl Iterator<Item = (StmtId, StmtId)> + '_ {
        self.stmt_pattern_origins.iter().map(|(&k, &v)| (k, v))
    }

    /// True when dependent range-for statement `stmt` (resolved through any
    /// nested still-dependent rebuild) has all five dependent pattern rows
    /// (`RangeBegin`, `RangeEnd`, `RangeNe`, `RangeInc`, `RangeDeref`), every
    /// specialization recorded on it has all five roles, and every token-less
    /// row caused by it has [`ROUTES_COMPLETE`] set.
    pub fn stmt_oper_routes_complete(&self, stmt: StmtId) -> bool {
        const ALL_FIVE: u8 = 0b1_1111;
        let role_bit = |role: TokenLessRole| -> u8 {
            match role {
                TokenLessRole::RangeBegin => 1 << 0,
                TokenLessRole::RangeEnd => 1 << 1,
                TokenLessRole::RangeNe => 1 << 2,
                TokenLessRole::RangeInc => 1 << 3,
                TokenLessRole::RangeDeref => 1 << 4,
                _ => 0,
            }
        };
        let root = self.stmt_pattern_origin(stmt).unwrap_or(stmt);
        let mut pat_mask = 0u8;
        let mut spec_masks: Vec<(Option<DeclId>, u8)> = Vec::new();
        for r in self.token_less_for(TokenLessCause::Stmt(root)) {
            if !self.token_less_routes_complete(r) {
                return false;
            }
            let bit = role_bit(r.role);
            if r.is_dependent() {
                pat_mask |= bit;
            } else if let Some((_, mask)) = spec_masks.iter_mut().find(|(s, _)| *s == r.spec) {
                *mask |= bit;
            } else {
                spec_masks.push((r.spec, bit));
            }
        }
        pat_mask == ALL_FIVE && spec_masks.iter().all(|&(_, m)| m == ALL_FIVE)
    }

    /// Records a unit-level known deliberate divergence from Clang
    /// (§18.15.6, WP-3824 / WP-4786). No-op when recording is off or already
    /// recorded.
    pub fn push_known_divergence(&mut self, d: KnownDivergence) -> bool {
        if !self.on || !self.known_divergence_seen.insert(d) {
            return false;
        }
        self.known_divergences.push(d);
        true
    }

    /// The unit-level list of known deliberate divergences from Clang, in
    /// recording order (§18.15.6, WP-3824 / WP-4786). Empty when recording is
    /// off.
    pub fn known_divergences(&self) -> &[KnownDivergence] {
        &self.known_divergences
    }

    /// The bytes (live, reserved) of the token-less table (§18.15.5).
    pub fn token_less_mem(&self) -> (u64, u64) {
        let row = size_of::<TokenLessSelection>() as u64;
        let seen = (size_of::<(TokenLessSelection, u32)>() as u64) * 2;
        let pat = (size_of::<(TokenLessKey, u32)>() as u64) * 2;
        let by_cause = (size_of::<(TokenLessCause, CauseIndices)>() as u64) * 2;
        let (many_live, many_res) =
            self.token_less_by_cause.values().fold((0u64, 0u64), |(l, r), slot| match slot {
                CauseIndices::One(_) => (l, r),
                CauseIndices::Many(v) => (
                    l + v.len() as u64 * size_of::<u32>() as u64,
                    r + v.capacity() as u64 * size_of::<u32>() as u64,
                ),
            });
        let live = self.token_less.len() as u64 * row
            + self.token_less_seen.len() as u64 * seen
            + self.token_less_pattern.len() as u64 * pat
            + self.token_less_by_cause.len() as u64 * by_cause
            + many_live;
        let reserved = self.token_less.capacity() as u64 * row
            + self.token_less_seen.capacity() as u64 * seen
            + self.token_less_pattern.capacity() as u64 * pat
            + self.token_less_by_cause.capacity() as u64 * by_cause
            + many_res;
        (live, reserved)
    }

    /// The table position, with `decls` the decl arena's length now.
    pub fn mark(&self, decls: usize) -> RefMark {
        RefMark {
            entries: self.entries.len() as u32,
            decls: decls as u32,
            token_less: self.token_less.len() as u32,
            judged_checks: self.subst.judged_checks.len() as u32,
        }
    }

    /// Drops the entries recorded after `m` (and their pending patches).
    #[allow(clippy::too_many_lines, reason = "rolls back every subtable to the saved mark")]
    pub fn truncate(&mut self, m: RefMark) {
        let tl = m.token_less as usize;
        let tl_truncated = tl < self.token_less.len();
        if tl_truncated {
            for i in tl..self.token_less.len() {
                crate::expr::note_search_steps(1);
                let r = self.token_less[i];
                if r.flags & TOKEN_LESS_DEAD == 0 {
                    if self.token_less_seen.get(&r) == Some(&(i as u32)) {
                        self.token_less_seen.remove(&r);
                    }
                    self.dec_token_less_pattern(&r);
                    self.unindex_token_less_cause(r.cause, i as u32);
                }
            }
            self.token_less.truncate(tl);
            self.token_less_udir_candidates.retain(|id, _| id.index() < tl);
            self.truncate_token_less_candidates(tl);
            let k = self.token_less_pinned.partition_point(|&i| (i as usize) < tl);
            self.token_less_pinned.truncate(k);
        }
        let n = m.entries as usize;
        self.unattached.retain_mut(|rows| rows.truncate(m));
        self.truncate_subst(m, tl_truncated);
        self.truncate_template_ids(m, self.entries.len());
        self.truncate_formed(m);
        if self.declared_max_owner > m.decls {
            let mut max_owner = 0;
            self.declared.retain(|id, d| {
                let owner = d.index();
                if id.index() >= n || owner > m.decls {
                    return false;
                }
                max_owner = max_owner.max(owner);
                true
            });
            self.declared_max_owner = max_owner;
        } else if !self.declared.is_empty() {
            for i in n..self.entries.len() {
                self.declared.remove(&WrittenRefId::from_index(i));
            }
        }
        for owners in [&mut self.proto_param_owners, &mut self.member_default_spec_owners] {
            if !owners.is_empty() {
                let k = owners.partition_point(|&(p, _)| p.index() <= m.decls);
                owners.truncate(k);
            }
        }
        if !self.pending_proto_params.is_empty() {
            let k = self.pending_proto_params.partition_point(|&p| p.index() <= m.decls);
            self.pending_proto_params.truncate(k);
        }
        if n >= self.entries.len() {
            return;
        }
        if !self.dependent_type_qualifiers.is_empty() {
            for i in n..self.entries.len() {
                let link = RefQualifier::entry(WrittenRefId::from_index(i));
                self.dependent_type_qualifiers.remove(&link);
            }
        }
        self.entries.truncate(n);
        self.entries_truncation_gen = self.entries_truncation_gen.wrapping_add(1);
        self.truncate_marks(n);
        self.truncate_search(n);
        self.truncate_candidates(n);
        self.leads.retain(|l| l.entry.index() < n);
        if !self.dtor_companions.is_empty() {
            let k = self.dtor_companions.partition_point(|&(c, p)| c.index() < n && p.index() < n);
            self.dtor_companions.truncate(k);
        }
        let k = self.elaborated_tags.partition_point(|id| id.index() < n);
        self.elaborated_tags.truncate(k);
        self.truncate_pseudo_dtors(n);
        let k = self.reflect_operands.partition_point(|id| id.index() < n);
        self.reflect_operands.truncate(k);
        self.pending.retain(|_, id| id.index() < n);
        self.extra.retain(|id, _| id.index() < n);
        self.failed_unqual_member_calls.retain(|id| id.index() < n);
        self.designators.retain(|_, id| id.index() < n);
        self.spec_nodes.retain(|_, id| id.index() < n);
        self.subst.decl_type_nodes.retain(|_, id| id.index() < n);
        self.subst.expr_type_nodes.retain(|_, id| id.index() < n);
        self.subst.expr_row_nodes.retain(|_, id| id.index() < n);
        self.spec_udirs.retain(|(id, _), _| id.index() < n);
        self.pattern_udir_paths.retain(|(id, _), _| id.index() < n);
        self.spec_ord_routes.retain(|(id, _), _| id.index() < n);
        self.udir_candidates.retain(|id, _| id.index() < n);
        self.def_only.retain(|id, _| id.index() < n);
        let k = self.found_rows.partition_point(|&(id, _)| id.index() < n);
        self.found_rows.truncate(k);
        self.spec_pending.retain(|_, (id, _)| id.index() < n);
        self.subst.pending.retain(|_, (id, _)| id.index() < n);
        for r in &mut self.specs {
            if r.entry.index() >= n {
                r.flags |= SPEC_DEAD;
            }
        }
        self.spec_seen.retain(|r, _| r.entry.index() < n);
        if let Some(index) = &mut self.spec_occurrences {
            index.retain(|(entry, _), _| entry.index() < n);
        }
        // A group whose first declaration the dropped text made.
        if !self.groups.is_empty() {
            let decls = &self.group_decls;
            self.groups.retain(|g| decls[g.start as usize].index() <= m.decls);
            let end = self.groups.iter().map(|g| (g.start + g.len) as usize).max().unwrap_or(0);
            self.group_decls.truncate(end);
        }
        if !self.friend_head_refs.is_empty() {
            self.friend_head_refs.retain(|&(_, start, len)| {
                start <= m.entries && start.saturating_add(len) <= m.entries
            });
        }
        if !self.selection.arg_lists.is_empty() {
            self.selection.arg_lists.retain(|&(_, _, hi)| hi <= m.entries);
        }
        if let Some(angles) = &mut self.selection.arg_list_angles {
            angles.retain(|&(_, _, _, hi)| hi <= m.entries);
        }
        if !self.selection.image_entries.is_empty() {
            self.selection.image_entries.retain_mut(|(lo, hi)| {
                if *lo >= m.entries {
                    return false;
                }
                if *hi > m.entries {
                    *hi = m.entries;
                }
                *lo < *hi
            });
        }
    }

    /// Declaration `d`, whose names were parsed after `m`, claims them:
    /// every entry after `m` whose `enclosing` existed at `m` gets
    /// `enclosing = d` (an entry of a declaration nested inside keeps
    /// its own; spec/ast.md §18.3).
    ///
    /// The live non-dependent token-less rows recorded after `m` are
    /// claimed by the same test on their `holder` (§18.15.1, WP-3957); a
    /// per-specialization row (`spec: Some`) was recorded inside an
    /// instantiation, whose holder is the pattern's, and keeps it, as does
    /// a row pinned by [`Self::pin_token_less_since`].
    pub fn claim(&mut self, m: RefMark, d: DeclId) {
        let entries_end = self.entries.len();
        let tl_end = self.token_less.len();
        self.claim_range(
            m.entries as usize..entries_end,
            m.token_less as usize..tl_end,
            m.decls,
            d,
        );
    }

    /// Declaration `d` claims entries in `entries` and token-less rows in
    /// `token_less` whose enclosing/holder declaration existed at `decls`
    /// (used by [`Self::claim`] and for pre-annotated lookahead scopes,
    /// WP-4149).
    pub fn claim_range(
        &mut self,
        entries: std::ops::Range<usize>,
        token_less: std::ops::Range<usize>,
        decls: u32,
        d: DeclId,
    ) {
        let entry_end = entries.end.min(self.entries.len());
        if entries.start < entry_end {
            for r in &mut self.entries[entries.start..entry_end] {
                if r.enclosing.is_none_or(|e| e.index() <= decls) {
                    r.enclosing = Some(d);
                }
            }
        }
        self.claim_template_ids(entries.start..entry_end, decls, d);
        let tl_end = token_less.end.min(self.token_less.len());
        for i in token_less.start..tl_end {
            let r = self.token_less[i];
            if r.flags & TOKEN_LESS_DEAD != 0
                || r.spec.is_some()
                || r.holder.is_some_and(|e| e.index() > decls)
                || r.holder == Some(d)
                || self.token_less_pinned.binary_search(&(i as u32)).is_ok()
            {
                continue;
            }
            let idx = i as u32;
            if self.token_less_seen.get(&r) == Some(&idx) {
                self.token_less_seen.remove(&r);
            }
            let updated = TokenLessSelection { holder: Some(d), ..r };
            if let Some(&existing) = self.token_less_seen.get(&updated) {
                // The claim made it an exact duplicate of a live row.
                self.token_less[i].flags |= TOKEN_LESS_DEAD;
                self.dec_token_less_pattern(&r);
                self.unindex_token_less_cause(r.cause, idx);
                self.rekey_selection_place(
                    SelectionPlace::TokenLess(TokenLessId::from_index(i)),
                    SelectionPlace::TokenLess(TokenLessId::from_index(existing as usize)),
                );
            } else {
                self.token_less[i] = updated;
                self.token_less_seen.insert(updated, idx);
            }
        }
    }

    /// The declarator group whose first declaration is `first`, in
    /// declaration order, when an entry is shared by it (spec/ast.md
    /// §18.3.1).
    pub fn group(&self, first: DeclId) -> Option<&[DeclId]> {
        let i = self.group_at(first).ok()?;
        Some(self.group_run(self.groups[i]))
    }

    /// The declarations that hold entry `id`: the declarator group of its
    /// `enclosing` for an entry with [`REF_GROUP`], else its `enclosing`
    /// alone (empty when it has none; spec/ast.md §18.3.1).
    pub fn holders(&self, id: WrittenRefId) -> &[DeclId] {
        let Some(r) = self.entries.get(id.index()) else { return &[] };
        match r.enclosing {
            Some(d) if r.flags & REF_GROUP != 0 => {
                self.group(d).unwrap_or_else(|| self.group_decls_one(id))
            }
            _ => self.group_decls_one(id),
        }
    }

    fn group_decls_one(&self, id: WrittenRefId) -> &[DeclId] {
        self.entries.get(id.index()).map_or(&[], |r| r.enclosing.as_slice())
    }

    /// Every declarator group with a shared entry, by first declaration.
    pub fn groups(&self) -> impl Iterator<Item = &[DeclId]> + '_ {
        self.groups.iter().map(|&g| self.group_run(g))
    }

    fn group_run(&self, g: DeclGroupRec) -> &[DeclId] {
        let lo = g.start as usize;
        self.group_decls.get(lo..lo + g.len as usize).unwrap_or(&[])
    }

    fn group_at(&self, first: DeclId) -> Result<usize, usize> {
        self.groups.binary_search_by_key(&first, |&g| self.group_decls[g.start as usize])
    }

    /// The declarator group `decls` (in declaration order) shares the
    /// decl-specifier-seq whose names are the entries `specs` (indices,
    /// half-open): those its first declaration holds get [`REF_GROUP`],
    /// and the group its row when one does (spec/ast.md §18.3.1). A group
    /// of one has neither.
    pub fn share_group(&mut self, specs: (u32, u32), decls: &[DeclId]) {
        let &[first, _, ..] = decls else { return };
        if !self.on {
            return;
        }
        let hi = (specs.1 as usize).min(self.entries.len());
        let lo = (specs.0 as usize).min(hi);
        let mut any = false;
        for r in &mut self.entries[lo..hi] {
            if r.enclosing == Some(first) {
                r.flags |= REF_GROUP;
                any = true;
            }
        }
        if !any {
            return;
        }
        if let Err(at) = self.group_at(first) {
            self.push_group_at(at, decls);
        }
    }

    /// Adds the group `decls` (its first declaration not yet a group's):
    /// a module image's group, after its entries (spec/ast.md §18.10.2).
    pub fn push_group(&mut self, decls: &[DeclId]) -> bool {
        let &[first, _, ..] = decls else { return false };
        let Err(at) = self.group_at(first) else { return false };
        self.push_group_at(at, decls);
        true
    }

    fn push_group_at(&mut self, at: usize, decls: &[DeclId]) {
        let start = self.group_decls.len() as u32;
        self.group_decls.extend_from_slice(decls);
        self.groups.insert(at, DeclGroupRec { start, len: decls.len() as u32 });
    }

    /// Whether an entry after `m` is still enclosed by a declaration that
    /// existed at `m` (a claim would change it).
    pub fn has_unclaimed(&self, m: RefMark) -> bool {
        self.entries
            .iter()
            .skip(m.entries as usize)
            .any(|r| r.enclosing.is_none_or(|e| e.index() <= m.decls))
            || self.token_less.iter().skip(m.token_less as usize).any(|r| {
                r.flags & TOKEN_LESS_DEAD == 0
                    && r.spec.is_none()
                    && r.holder.is_none_or(|e| e.index() <= m.decls)
            })
            || self.pending_proto_params.last().is_some_and(|&p| p.index() > m.decls)
            || self
                .proto_param_owners
                .iter()
                .rev()
                .take_while(|&&(p, _)| p.index() > m.decls)
                .any(|&(_, o)| o.index() <= m.decls)
    }

    /// The memory row (`written_refs`), only when recording is on.
    pub fn mem_row(&self) -> Option<MemRow> {
        if !self.on {
            return None;
        }
        let sz = size_of::<WrittenRef>() as u64;
        let declared = (size_of::<(WrittenRefId, DeclId)>() as u64) * 2;
        let pend = (size_of::<(ExprId, WrittenRefId)>() as u64) * 2;
        let desig = (size_of::<(Loc, WrittenRefId)>() as u64) * 2;
        let lead = size_of::<RefLead>() as u64;
        let dtor_comp = size_of::<(WrittenRefId, WrittenRefId)>() as u64;
        let elab = size_of::<WrittenRefId>() as u64;
        let colon = size_of::<Loc>() as u64;
        let spec_ns = (size_of::<(usize, DeclId)>() as u64) * 2;
        let type_qual = (size_of::<RefQualifier>() as u64) * 2;
        let (prov_live, prov_reserved) = self.provenance_mem();
        let (spec_live, spec_reserved) = self.spec_mem();
        let (found_live, found_reserved) = self.found_mem();
        let (tl_live, tl_reserved) = self.token_less_mem();
        let (search_live, search_reserved) = self.search.mem();
        let grow = size_of::<DeclGroupRec>() as u64;
        let gdecl = size_of::<DeclId>() as u64;
        let fhr = size_of::<(TemplateParamListId, u32, u32)>() as u64;
        let ppo = size_of::<(DeclId, DeclId)>() as u64;
        let ppp = size_of::<DeclId>() as u64;
        Some(MemRow::new(
            "written_refs",
            self.entries.len() as u64,
            self.entries.len() as u64 * sz
                + self.declared.len() as u64 * declared
                + self.pending.len() as u64 * pend
                + self.designators.len() as u64 * desig
                + self.leads.len() as u64 * lead
                + self.dtor_companions.len() as u64 * dtor_comp
                + self.reflect_operands.len() as u64 * size_of::<WrittenRefId>() as u64
                + self.elaborated_tags.len() as u64 * elab
                + self.colons.len() as u64 * colon
                + (self.specifier_namespaces.len() + self.specifier_classes.len()) as u64 * spec_ns
                + self.dependent_type_qualifiers.len() as u64 * type_qual
                + prov_live
                + spec_live
                + found_live
                + tl_live
                + search_live
                + self.groups.len() as u64 * grow
                + self.group_decls.len() as u64 * gdecl
                + self.friend_head_refs.len() as u64 * fhr
                + (self.proto_param_owners.len() + self.member_default_spec_owners.len()) as u64
                    * ppo
                + self.pending_proto_params.len() as u64 * ppp,
            self.entries.capacity() as u64 * sz
                + self.declared.capacity() as u64 * declared
                + self.pending.capacity() as u64 * pend
                + self.designators.capacity() as u64 * desig
                + self.leads.capacity() as u64 * lead
                + self.dtor_companions.capacity() as u64 * dtor_comp
                + self.reflect_operands.capacity() as u64 * size_of::<WrittenRefId>() as u64
                + self.elaborated_tags.capacity() as u64 * elab
                + self.colons.capacity() as u64 * colon
                + (self.specifier_namespaces.capacity() + self.specifier_classes.capacity()) as u64
                    * spec_ns
                + self.dependent_type_qualifiers.capacity() as u64 * type_qual
                + prov_reserved
                + spec_reserved
                + found_reserved
                + tl_reserved
                + search_reserved
                + self.groups.capacity() as u64 * grow
                + self.group_decls.capacity() as u64 * gdecl
                + self.friend_head_refs.capacity() as u64 * fhr
                + (self.proto_param_owners.capacity() + self.member_default_spec_owners.capacity())
                    as u64
                    * ppo
                + self.pending_proto_params.capacity() as u64 * ppp,
        ))
    }

    /// The bytes (live, reserved) of stage 4 (§18.9.6): the entries, the
    /// pattern-node map, the pending overload sets and the indexes
    /// (a hash map slot counted twice its pair, as in
    /// [`provenance_mem`](Self::provenance_mem)).
    pub fn spec_mem(&self) -> (u64, u64) {
        let row = size_of::<SpecRef>() as u64;
        let node = (size_of::<(PatternNode, WrittenRefId)>() as u64) * 2;
        let pend = (size_of::<(ExprId, (WrittenRefId, PendingSpec))>() as u64) * 2;
        let seen = (size_of::<(SpecRef, u32)>() as u64) * 2;
        let udir = (size_of::<((WrittenRefId, DeclId), DeclId)>() as u64) * 2;
        let path = (size_of::<((WrittenRefId, DeclId), RefUdirPath)>() as u64) * 2;
        // A miss in the list and in its index.
        let miss = size_of::<SpecMiss>() as u64 + (size_of::<((DeclId, Loc), usize)>() as u64) * 2;
        let miss_owner = (size_of::<DeclId>() as u64) * 2;
        let ord = (size_of::<((WrittenRefId, DeclId), RouteSetId)>() as u64) * 2;
        let (index_live, index_reserved) = self.spec_occurrences.as_ref().map_or((0, 0), |index| {
            let slot = (size_of::<((WrittenRefId, DeclId), Vec<SpecRefId>)>() * 2) as u64;
            let id = size_of::<SpecRefId>() as u64;
            let lengths = index.values().map(Vec::len).sum::<usize>() as u64;
            let capacities = index.values().map(Vec::capacity).sum::<usize>() as u64;
            (
                index.len() as u64 * slot + lengths * id,
                index.capacity() as u64 * slot + capacities * id,
            )
        });
        let live = index_live
            + self.specs.len() as u64 * row
            + self.spec_udirs.len() as u64 * udir
            + self.pattern_udir_paths.len() as u64 * path
            + self.spec_ord_routes.len() as u64 * ord
            + self.spec_nodes.len() as u64 * node
            + self.spec_pending.len() as u64 * pend
            + self.spec_seen.len() as u64 * seen
            + self.spec_misses.len() as u64 * miss
            + self.spec_miss_owners.len() as u64 * miss_owner;
        let reserved = index_reserved
            + self.specs.capacity() as u64 * row
            + self.spec_udirs.capacity() as u64 * udir
            + self.pattern_udir_paths.capacity() as u64 * path
            + self.spec_ord_routes.capacity() as u64 * ord
            + self.spec_nodes.capacity() as u64 * node
            + self.spec_pending.capacity() as u64 * pend
            + self.spec_seen.capacity() as u64 * seen
            + self.spec_misses.capacity() as u64 * miss
            + self.spec_miss_owners.capacity() as u64 * miss_owner;
        (live, reserved)
    }

    /// The bytes (live, reserved) of the provenance side tables
    /// (§18.7.6, §18.16): side rows, interned sets (each list kept in the set
    /// vector and as the interning key), interned route records, the
    /// directive cache. A hash map slot counts twice its pair (control bytes
    /// and load factor).
    pub fn provenance_mem(&self) -> (u64, u64) {
        let ext = (size_of::<(WrittenRefId, RefExtra)>() as u64) * 2;
        let cache = (size_of::<((DeclId, DeclId), Option<DeclId>)>() as u64) * 2;
        let set = size_of::<AdlSet>() as u64;
        let key = (size_of::<(AdlSet, AdlSetId)>() as u64) * 2;
        let lists: u64 = self
            .adl_sets
            .iter()
            .map(|s| 2 * 4 * (s.list.len() + s.bringer_ends.len() + s.bringers.len()) as u64)
            .sum();
        let rset = size_of::<RouteSetRec>() as u64;
        let rname = size_of::<DeclName>() as u64;
        let ritem = size_of::<Route>() as u64;
        let rkey = (size_of::<(RouteSetKey, RouteSetId)>() as u64) * 2;
        let selection = (size_of::<(DeclId, DeclId)>() as u64) * 2;
        let rlists = self.route_names.len() as u64 * rname
            + self.route_items.len() as u64 * ritem
            + self.udir_chain_items.len() as u64 * 4;
        let rchain = size_of::<UdirChainRec>() as u64;
        let chain_key_bytes = (size_of::<(Box<[DeclId]>, UdirChainId)>() as u64) * 2;
        let qpath = size_of::<Box<[QualStep]>>() as u64;
        let qkey = (size_of::<(Box<[QualStep]>, QualPath)>() as u64) * 2;
        let qsteps = 2
            * size_of::<QualStep>() as u64
            * self.qual_paths.iter().map(|path| path.len() as u64).sum::<u64>();
        let cand = (size_of::<(WrittenRefId, RouteSetId)>() as u64) * 2;
        let cands = (self.udir_candidates.len() + self.token_less_udir_candidates.len()) as u64;
        let cands_cap =
            (self.udir_candidates.capacity() + self.token_less_udir_candidates.capacity()) as u64;
        let single_rkey = (size_of::<((u8, DeclName, Route), RouteSetId)>() as u64) * 2;
        let empty_rkey = (size_of::<((u8, DeclName), RouteSetId)>() as u64) * 2;
        let def_only = (size_of::<(WrittenRefId, DefOnlyRoutes)>() as u64) * 2;
        let def_only_lists: u64 = self
            .def_only
            .values()
            .flat_map(|set| set.routes.iter())
            .map(|r| (size_of::<DefOnlyRoute>() + size_of_val(&*r.steps)) as u64)
            .sum();
        let live = cands * cand
            + self.def_only.len() as u64 * def_only
            + def_only_lists
            + self.extra.len() as u64 * ext
            + self.udir_cache.len() as u64 * cache
            + self.adl_sets.len() as u64 * (set + key)
            + lists
            + self.route_sets.len() as u64 * rset
            + self.single_route_index.len() as u64 * single_rkey
            + self.empty_route_index.len() as u64 * empty_rkey
            + self.route_index.len() as u64 * rkey
            + self.route_selection_keys.len() as u64 * selection
            + self.udir_chains.len() as u64 * rchain
            + self.udir_chain_index.len() as u64 * chain_key_bytes
            + self.qual_paths.len() as u64 * qpath
            + self.qual_path_index.len() as u64 * qkey
            + qsteps
            + 2 * rlists;
        let reserved = cands_cap * cand
            + self.def_only.capacity() as u64 * def_only
            + def_only_lists
            + self.extra.capacity() as u64 * ext
            + self.udir_cache.capacity() as u64 * cache
            + self.adl_sets.capacity() as u64 * set
            + self.adl_index.capacity() as u64 * key
            + lists
            + self.route_sets.capacity() as u64 * rset
            + self.route_names.capacity() as u64 * rname
            + self.route_items.capacity() as u64 * ritem
            + self.single_route_index.capacity() as u64 * single_rkey
            + self.empty_route_index.capacity() as u64 * empty_rkey
            + self.route_index.capacity() as u64 * rkey
            + self.route_selection_keys.capacity() as u64 * selection
            + self.udir_chains.capacity() as u64 * rchain
            + self.udir_chain_items.capacity() as u64 * 4
            + self.udir_chain_index.capacity() as u64 * chain_key_bytes
            + self.qual_paths.capacity() as u64 * qpath
            + self.qual_path_index.capacity() as u64 * qkey
            + qsteps
            + rlists;
        (live, reserved)
    }

    /// The dump's first lines: the sources whose names were not recorded
    /// (§18.10.3).
    #[expect(clippy::disallowed_methods, reason = "position: written-refs dump output")]
    fn dump_unrecorded(&self, sm: &SourceManager, out: &mut String) {
        for u in &self.unrecorded {
            match u {
                Unrecorded::Prefix { files } => {
                    let _ = writeln!(out, "unrecorded  precompiled prefix ({files} files)");
                }
                Unrecorded::Module { module, files } => {
                    let main = files.first().map_or("?", |&f| {
                        let n = sm.file_name(f);
                        n.rsplit(['/', '\\']).next().unwrap_or(n)
                    });
                    let _ = writeln!(
                        out,
                        "unrecorded  module {module} ({main}, {} files)",
                        files.len()
                    );
                }
                Unrecorded::PrefixKeys { files } => {
                    let _ = writeln!(out, "unrecorded  precompiled prefix keys ({files} files)");
                }
                Unrecorded::ModuleKeys { module, files } => {
                    let main = files.first().map_or("?", |&f| {
                        let n = sm.file_name(f);
                        n.rsplit(['/', '\\']).next().unwrap_or(n)
                    });
                    let _ = writeln!(
                        out,
                        "unrecorded  module {module} keys ({main}, {} files)",
                        files.len()
                    );
                }
                Unrecorded::ModuleKeysLeftOut { module, keys, rows } => {
                    let _ = writeln!(
                        out,
                        "unrecorded  module {module} keys left out ({keys} keys, {rows} rows)"
                    );
                }
            }
        }
    }

    /// The dump's `q=`, `tilde=` and `close=` fields of entry `id` (§18.6).
    /// ` in=` and the entry's `enclosing` (`(tu)` for the translation
    /// unit `tu`), then ` shared=` and the rest of the declarator group
    /// that holds a shared entry (§18.3.1).
    fn dump_holders(
        &self,
        id: WrittenRefId,
        tu: DeclId,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        let r = self.get(id);
        match r.enclosing {
            Some(d) if d == tu => out.push_str(" in=(tu)"),
            Some(d) => {
                out.push_str(" in=");
                decl(d, out);
            }
            None => {}
        }
        if r.flags & REF_GROUP == 0 {
            return;
        }
        out.push_str(" shared=");
        for (k, &g) in self.holders(id).iter().skip(1).enumerate() {
            if k > 0 {
                out.push(',');
            }
            decl(g, out);
        }
    }

    fn dump_lead(&self, id: WrittenRefId, out: &mut String, pos: &dyn Fn(Loc) -> String) {
        match self.get(id).qualifier.link() {
            QualLink::None => {}
            QualLink::Global => {
                out.push_str(" q=::");
                if let Some(c) = self.global_colon(id) {
                    out.push_str(&pos(c));
                }
            }
            QualLink::Specifier => {
                out.push_str(" q=specifier");
                if let Some(c) = self.specifier_lo(id) {
                    out.push(':');
                    out.push_str(&pos(c));
                }
            }
            QualLink::Entry(q) => {
                out.push_str(" q=");
                out.push_str(&pos(self.get(q).range.lo));
            }
        }
        if let Some(t) = self.tilde(id) {
            out.push_str(" tilde=");
            out.push_str(&pos(t));
        }
        if let Some(primary) = self.dtor_primary(id) {
            let p = self.get(primary);
            out.push_str(" dtor-of=");
            out.push_str(p.role.spelling());
            out.push('@');
            out.push_str(&pos(p.range.lo));
        }
        if self.is_reflect_operand(id) {
            out.push_str(" op=^^");
        }
        if let Some(e) = self.expr_lo(id) {
            out.push_str(" expr=");
            out.push_str(&pos(e));
        }
        if let Some(c) = self.close(id) {
            out.push_str(" close=");
            out.push_str(&pos(c));
        }
        if let Some((l, r)) = self.template_args(id) {
            out.push_str(" args=");
            out.push_str(&pos(l));
            out.push('-');
            out.push_str(&pos(r));
        }
    }

    /// The dump (spec/ast.md §18.6): one line per entry.
    #[allow(clippy::too_many_lines, reason = "one block per kind of line, in the dump's order")]
    pub fn dump(&self, ast: &crate::Ast, sm: &SourceManager, main: Option<FileId>) -> String {
        let names = dump_names(ast, sm);
        let pos2 = |loc| dump_position(sm, main, loc);
        let pos = |loc: Loc| -> String {
            let (f, lc) = pos2(loc);
            f + &lc
        };
        let decl_in = |names: &crate::diag_names::DiagNames<'_>, d: DeclId, out: &mut String| {
            let mut s = String::new();
            // A `static_assert` has no name: its keyword's location names
            // it (§18.3).
            if ast.decls.get(d).kind() == crate::decl::DeclKind::StaticAssert {
                out.push_str("static_assert@");
                out.push_str(&pos(ast.decls.get(d).loc()));
                return;
            }
            // Nor has a using-directive: its `using` names it (§18.3).
            if ast.decls.get(d).kind() == crate::decl::DeclKind::UsingDirective {
                out.push_str("using-directive@");
                out.push_str(&pos(ast.decls.get(d).loc()));
                return;
            }
            // A function or template parameter prints unqualified, as a
            // local variable does.
            let scoped = !matches!(
                ast.decls.get(d).kind(),
                crate::decl::DeclKind::ParmVar
                    | crate::decl::DeclKind::TemplateTypeParm
                    | crate::decl::DeclKind::NonTypeTemplateParm
                    | crate::decl::DeclKind::TemplateTemplateParm
            );
            names.write_decl_name(d, scoped, &mut s);
            if s.is_empty() {
                s.push_str("(anonymous)");
            }
            out.push_str(&s);
            out.push('@');
            out.push_str(&pos(ast.decls.get(d).loc()));
        };
        let decl = |d: DeclId, out: &mut String| decl_in(&names, d, out);
        // A per-specialization line prints its specializations with their
        // canonical arguments, whichever spelling instantiated them
        // first (§18.9.5).
        let subst_names =
            (self.subst_key_len() != 0).then(|| crate::diag_names::SubstKeyNames::new(ast, main));
        let canon = names.canonical_args().with_subst_names(subst_names.as_ref());
        let key_headers = self.subst_headers(ast, &canon, &pos);
        let keys = (&canon, key_headers.as_slice());
        let canon_decl = |d: DeclId, out: &mut String| decl_in(&canon, d, out);
        let mut out = String::new();
        let marks = marks::MarkPrinter::new(self, ast, sm);
        self.dump_unrecorded(sm, &mut out);
        // The rows no recording site could place (§18.9.4 "Misses"),
        // sorted.
        let mut misses: Vec<String> = self
            .spec_misses
            .iter()
            .map(|m| {
                let mut l = format!("spec-miss  {} spec=", pos(m.at));
                if m.spec == ast.tu {
                    l.push_str("(translation unit)");
                } else {
                    Self::write_spec_decl(m.spec, ast, &canon, &pos, &mut l);
                }
                l.push_str(" frame=");
                l.push_str(m.frame.spelling());
                l.push('\n');
                l
            })
            .collect();
        misses.sort();
        misses.dedup();
        out.extend(misses);
        // The per-specialization entries of each pattern entry (§18.9.5).
        let mut by_entry: HashMap<WrittenRefId, Vec<(SpecRefId, &SpecRef)>> = HashMap::new();
        for (sid, r) in self.specs() {
            by_entry.entry(r.entry).or_default().push((sid, r));
        }
        let keyed = self.keyed_by_entry();
        for (i, r) in self.entries.iter().enumerate() {
            let id = WrittenRefId::from_index(i);
            let (lf, lo) = pos2(r.range.lo);
            let (hf, hi) = pos2(r.range.hi);
            let hi = if hf == lf { hi } else { hf + &hi };
            let lo = lf + &lo;
            let text = sm.span_text(r.range).unwrap_or("?");
            if self.raw_dump {
                let _ = write!(out, "#{} ", r.range.lo.to_raw());
            }
            let _ = write!(out, "{lo}-{hi}  {}  '{text}' -> ", r.role.spelling());
            match r.entity {
                Some(d) => decl(d, &mut out),
                None if r.flags & REF_DEPENDENT != 0 => out.push_str("(dependent)"),
                None if r.flags & REF_BUILTIN != 0 => out.push_str("(builtin)"),
                None => out.push_str("(unresolved)"),
            }
            if let Some(f) = r.found {
                out.push_str(" found=");
                decl(f, &mut out);
            }
            self.dump_lead(id, &mut out, &pos);
            self.dump_holders(id, ast.tu, &decl, &mut out);
            if r.entity.is_some() && r.flags & REF_DEPENDENT != 0 {
                out.push_str(" dep");
            }
            if r.would_be_dependent() {
                out.push_str(" would-be-dep");
            }
            if r.dependent_lookup_kind() == Some(DependentLookupKind::TypeMember) {
                out.push_str(" dep-lookup=type-member");
            }
            // A dependent call a mangled type may hold (§18.12.8).
            if r.held_by_mangled_type() == Some(true) {
                out.push_str(" held");
            }
            dump_rewrite_flags(r.flags, &mut out);
            if r.flags & REF_INEXACT != 0 {
                out.push_str(" inexact");
            }
            if sm.is_macro_loc(r.range.lo) {
                out.push_str(" exp=");
                out.push_str(&pos(sm.expansion_loc(r.range.lo)));
            }
            // The lookup provenance (§18.7.5).
            self.dump_provenance(id, ast, &names, &pos, &decl, &mut out);
            // The operator name searches (§18.13.10).
            if let Some(s) = self.search(id) {
                self.dump_search(s, ast, &pos, &decl, &mut out);
            }
            // The other candidates (§18.13.11).
            self.dump_candidates(
                self.call_candidates(id),
                (r.entity, r.found),
                (self.route_set_id(id), self.search(id).is_some(), r.flags & REF_UNRESOLVED != 0),
                ast,
                &decl,
                &mut out,
            );
            // The lookup-time mark (§18.17.4).
            if let Some(m) = &marks {
                m.write("mark", self.marks.rows[i], ast, &pos, &mut out);
                m.write_found(r.found.or(r.entity), &mut out);
            }
            // The found set (§18.12): its size and flags, then one line
            // per element.
            let found = self.found_at_definition(id);
            if let Some(set) = found {
                dump_found_suffix(&set, &mut out);
            }
            out.push('\n');
            if let Some(set) = found {
                let head = format!("{lo}-{hi}  {}  '{text}'", r.role.spelling());
                self.dump_found(id, &set, &head, ast, sm, main, &names, &pos, &decl, &mut out);
            }
            // Its per-specialization lines, sorted: the order of
            // instantiation does not show (§18.9.5).
            if let Some(v) = by_entry.get(&id) {
                let head = format!("{lo}-{hi}  {}  '{text}' -> ", r.role.spelling());
                let sp = (&canon, marks.as_ref());
                self.dump_specs(r, v, &head, ast, sp, &pos, &canon_decl, &mut out);
            }
            // Its keyed rows (§18.14.6), sorted.
            if let Some(v) = keyed.get(&id) {
                let head = format!("{lo}-{hi}  {}  '{text}' -> ", r.role.spelling());
                self.dump_keyed(r, v, &head, ast, keys, &pos, &canon_decl, &mut out);
            }
        }
        let made = self.made_by_lines(ast, sm, &canon, &pos, &canon_decl);
        self.dump_key_blocks(ast, sm, keys, &names, (&pos, &made), &mut out);
        self.dump_token_less(ast, sm, main, &names, &canon, &pos, &decl, &canon_decl, &mut out);
        self.dump_divergences(sm, main, &pos, &decl, &mut out);
        self.dump_directives(ast, &pos, &decl, &mut out);
        out
    }

    #[expect(clippy::disallowed_methods, reason = "position: written-refs dump output")]
    fn dump_loc_key(sm: &SourceManager, main: Option<FileId>, l: Loc) -> (String, u32, u32) {
        match sm.line_col(sm.spelling_loc(l)) {
            Some(lc) if Some(lc.file) == main => (String::new(), lc.line, lc.col),
            Some(lc) => {
                let n = sm.file_name(lc.file);
                (n.rsplit(['/', '\\']).next().unwrap_or(n).to_owned(), lc.line, lc.col)
            }
            None => ("?".to_owned(), 0, 0),
        }
    }

    /// The text of token-less row `r` after `token-less  ` (§18.15.4):
    /// position, role, binding, holder, `spec=` and lookup fields. Returns
    /// the binding's and the specialization's spellings (sort keys).
    #[allow(clippy::type_complexity, reason = "the dump's paired printers")]
    fn write_token_less_row(
        &self,
        (id, r): (TokenLessId, &TokenLessSelection),
        ast: &crate::Ast,
        (names, canon): (&crate::diag_names::DiagNames<'_>, &crate::diag_names::DiagNames<'_>),
        pos: &dyn Fn(Loc) -> String,
        (decl, canon_decl): (&dyn Fn(DeclId, &mut String), &dyn Fn(DeclId, &mut String)),
        l: &mut String,
    ) -> (String, String) {
        l.push_str(&pos(r.loc));
        l.push_str("  ");
        l.push_str(r.role.spelling());
        if r.role.is_indexed() {
            let _ = write!(l, "[{}]", r.index);
        }
        if let Some(k) = r.kept_type_query_keyword() {
            let _ = write!(l, "({k})");
        }
        l.push_str(" -> ");
        let use_canon = r.spec.is_some();
        let fmt_names = if use_canon { canon } else { names };
        let fmt_decl: &dyn Fn(DeclId, &mut String) = if use_canon { canon_decl } else { decl };
        let entity_start = l.len();
        match r.entity {
            Some(d) => {
                if !ast.decls.get(d).kind().is_function() && ast.spec_info(d).is_some() {
                    Self::write_spec_decl(d, ast, fmt_names, pos, l);
                } else {
                    fmt_decl(d, l);
                }
            }
            None if r.flags & TOKEN_LESS_DEPENDENT != 0 => l.push_str("(dependent)"),
            None if r.how == RefLookup::Builtin => l.push_str("(builtin)"),
            None => l.push_str("(none)"),
        }
        let entity_str = l[entity_start..].to_owned();
        if let Some(f) = r.found {
            l.push_str(" found=");
            fmt_decl(f, l);
        }
        // The holder, as an entry's `in=` (§18.6, §18.15.4).
        match r.holder {
            Some(h) if h == ast.tu => l.push_str(" in=(tu)"),
            Some(h) => {
                l.push_str(" in=");
                if !ast.decls.get(h).kind().is_function() && ast.spec_info(h).is_some() {
                    Self::write_spec_decl(h, ast, fmt_names, pos, l);
                } else {
                    fmt_decl(h, l);
                }
            }
            None => {}
        }
        let spec_str = if let Some(s) = r.spec {
            l.push_str(" spec=");
            let spec_start = l.len();
            Self::write_spec_decl(s, ast, canon, pos, l);
            l[spec_start..].to_owned()
        } else {
            String::new()
        };
        dump_rewrite_flags(r.flags, l);
        if r.how != RefLookup::None {
            l.push_str(" how=");
            l.push_str(r.how.spelling());
        }
        if let Some(u) = r.udir {
            dump_udir(u, ast, fmt_names, pos, l);
        }
        if let Some(set) = self.token_less_adl_set(r) {
            dump_adl(set, ast, pos, fmt_decl, l);
        }
        if let Some(rs) = r.routes {
            self.dump_routes(rs, ast, fmt_names, pos, fmt_decl, l);
        }
        self.dump_candidates(
            self.token_less_call_candidates(id),
            (r.entity, r.found),
            (r.routes, false, false),
            ast,
            fmt_decl,
            l,
        );
        (entity_str, spec_str)
    }

    /// The token-less selections section (§18.15.4), sorted so instantiation
    /// order does not affect output.
    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    fn dump_token_less(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        main: Option<FileId>,
        names: &crate::diag_names::DiagNames<'_>,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        canon_decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        type TokenLessSortKey = (String, u32, u32, u8, u32, String, String);
        let loc_key = |l: Loc| Self::dump_loc_key(sm, main, l);
        let mut lines: Vec<(TokenLessSortKey, String)> = Vec::new();
        for (id, r) in self.token_less_entries() {
            let mut l = String::from("token-less  ");
            let (entity_str, spec_str) = self.write_token_less_row(
                (id, r),
                ast,
                (names, canon),
                pos,
                (decl, canon_decl),
                &mut l,
            );
            l.push('\n');
            let (f, ln, col) = loc_key(r.loc);
            lines.push(((f, ln, col, r.role as u8, r.index, spec_str, entity_str), l));
        }
        lines.sort();
        lines.dedup();
        for (_, l) in lines {
            out.push_str(&l);
        }
    }

    /// The unit-level known-divergences section (§18.15.6), sorted so
    /// instantiation order does not affect output. Empty when none occurred.
    fn dump_divergences(
        &self,
        sm: &SourceManager,
        main: Option<FileId>,
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        type DivergenceSortKey = (String, u32, u32, u8, String);
        if self.known_divergences.is_empty() {
            return;
        }
        let loc_key = |l: Loc| Self::dump_loc_key(sm, main, l);
        let mut lines: Vec<(DivergenceSortKey, String)> = Vec::new();
        for d in &self.known_divergences {
            let mut l = String::from("divergence  ");
            l.push_str(&pos(d.loc));
            l.push_str("  ");
            l.push_str(d.kind.spelling());
            l.push_str(" -> ");
            let entity_start = l.len();
            match d.entity {
                Some(e) => decl(e, &mut l),
                None => l.push_str("(none)"),
            }
            let entity_str = l[entity_start..].to_owned();
            l.push('\n');
            let (f, ln, col) = loc_key(d.loc);
            lines.push(((f, ln, col, d.kind as u8, entity_str), l));
        }
        lines.sort();
        lines.dedup();
        for (_, l) in lines {
            out.push_str(&l);
        }
    }

    /// The element lines of entry `id`'s found set, each starting with
    /// `head` (the entry's positions, role and spelling), sorted by the
    /// position of the element's `decl` (§18.12).
    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    fn dump_found(
        &self,
        id: WrittenRefId,
        set: &FoundSet<'_>,
        head: &str,
        ast: &crate::Ast,
        sm: &SourceManager,
        main: Option<FileId>,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        // (another file's name, line, column): the main file first.
        #[expect(clippy::disallowed_methods, reason = "position: written-refs dump output")]
        let key = |d: DeclId| match sm.line_col(sm.spelling_loc(ast.decls.get(d).loc())) {
            Some(lc) if Some(lc.file) == main => (String::new(), lc.line, lc.col),
            Some(lc) => {
                let n = sm.file_name(lc.file);
                (n.rsplit(['/', '\\']).next().unwrap_or(n).to_owned(), lc.line, lc.col)
            }
            None => ("?".to_owned(), 0, 0),
        };
        let mut lines: Vec<((String, u32, u32), String)> = set
            .decls
            .iter()
            .map(|e| {
                let mut l = head.to_owned();
                l.push_str(" def=");
                decl(e.decl, &mut l);
                if e.found != e.decl {
                    l.push_str(" found=");
                    decl(e.found, &mut l);
                }
                if let Some(u) = self.found_udir(id, e.decl) {
                    dump_udir(u, ast, names, pos, &mut l);
                }
                l.push('\n');
                (key(e.decl), l)
            })
            .collect();
        lines.sort();
        for (_, l) in lines {
            out.push_str(&l);
        }
    }

    /// A declaration formatted with its template arguments (for a
    /// non-function specialization such as `Table<Cfg>` or
    /// `Der<n::S<int>>`) and its source position, used for `spec=` and
    /// `naming=`.
    pub(super) fn write_spec_decl(
        d: DeclId,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        let mut s = String::new();
        names.write_decl_name(d, true, &mut s);
        if !ast.decls.get(d).kind().is_function()
            && let Some((_, info)) = ast.spec_info(d)
        {
            names.write_spec_args(names, d, info.print_args, &mut s);
        }
        if s.is_empty() {
            s.push_str("(anonymous)");
        }
        out.push_str(&s);
        out.push('@');
        out.push_str(&pos(ast.decls.get(d).loc()));
    }

    /// Prints ` naming=<class>` when `naming_class` is present and differs
    /// from the semantic parent of `entity` (spec/ast.md §18.9.5).
    pub(super) fn dump_naming_class(
        entity: Option<DeclId>,
        naming_class: Option<DeclId>,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        if let Some(nc) = naming_class
            && entity.and_then(|e| ast.decls.get(e).ctx()).map(|c| ast.first(c)) != Some(nc)
        {
            out.push_str(" naming=");
            Self::write_spec_decl(nc, ast, names, pos, out);
        }
    }

    /// The text of `specs()` row `sid` of entry `r` after its head: the
    /// binding, `found=`, `spec=` and the lookup fields that tell two rows
    /// apart (§18.9.5).
    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    fn write_spec_row_tail(
        &self,
        r: &WrittenRef,
        sid: SpecRefId,
        sr: &SpecRef,
        ast: &crate::Ast,
        (names, marks): (&crate::diag_names::DiagNames<'_>, Option<&marks::MarkPrinter>),
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        l: &mut String,
    ) {
        match sr.entity {
            Some(d) => decl(d, l),
            None if sr.flags & SPEC_BUILTIN != 0 => l.push_str("(builtin)"),
            None => l.push_str("(unresolved)"),
        }
        if let Some(f) = sr.found {
            l.push_str(" found=");
            decl(f, l);
        }
        l.push_str(" spec=");
        Self::write_spec_decl(sr.spec, ast, names, pos, l);
        Self::dump_naming_class(sr.entity, sr.naming_class, ast, names, pos, l);
        dump_rewrite_flags(sr.flags, l);
        if sr.how != sr.default_how(r) {
            l.push_str(" how=");
            l.push_str(sr.how.spelling());
        }
        if let Some(u) = sr.udir {
            dump_udir(u, ast, names, pos, l);
        }
        if let Some(set) = self.spec_adl_set(sr) {
            dump_adl(set, ast, pos, decl, l);
        }
        if let Some(rs) = sr.routes {
            self.dump_routes(rs, ast, names, pos, decl, l);
        }
        if let Some(s) = self.spec_search(sid) {
            self.dump_search(s, ast, pos, decl, l);
        }
        self.dump_candidates(
            // The entry's `def=` lines list the ordinary part.
            self.spec_call_candidates(sr).map(|c| CallCandidates { ordinary: None, ..c }),
            (sr.entity, sr.found),
            (
                sr.routes,
                self.spec_search(sid).is_some_and(|s| !s.per_instantiation()),
                sr.entity.is_none() && sr.flags & SPEC_BUILTIN == 0,
            ),
            ast,
            decl,
            l,
        );
        // The instantiation's argument-dependent lookup mark
        // (§18.17.4).
        if let Some(m) = marks
            && let Some(&w) = self.marks.spec_rows.get(sid.index())
            && w != MARK_NO_CONTEXT
        {
            m.write("adl-mark", w, ast, pos, l);
        }
    }

    /// The per-specialization lines of entry `r` (`rows`), each starting
    /// with `head` (the entry's positions, role and spelling), sorted and
    /// without duplicates (§18.9.5).
    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    fn dump_specs(
        &self,
        r: &WrittenRef,
        rows: &[(SpecRefId, &SpecRef)],
        head: &str,
        ast: &crate::Ast,
        (names, marks): (&crate::diag_names::DiagNames<'_>, Option<&marks::MarkPrinter>),
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        let mut lines: Vec<String> = rows
            .iter()
            .map(|&(sid, sr)| {
                let mut l = head.to_owned();
                self.write_spec_row_tail(r, sid, sr, ast, (names, marks), pos, decl, &mut l);
                l.push('\n');
                l
            })
            .collect();
        lines.sort();
        lines.dedup();
        for l in lines {
            out.push_str(&l);
        }
    }

    /// The lookup-provenance fields of entry `id`'s dump line (§18.7.5, §18.16).
    fn dump_provenance(
        &self,
        id: WrittenRefId,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        let r = self.get(id);
        if r.how != r.default_how() {
            out.push_str(" how=");
            out.push_str(r.how.spelling());
        }
        if let Some(u) = self.using_directive(id) {
            dump_udir(u, ast, names, pos, out);
        }
        if let Some(set) = self.adl_set(id) {
            dump_adl(set, ast, pos, decl, out);
        }
        if let Some(rs) = self.route_set_id(id) {
            self.dump_routes(rs, ast, names, pos, decl, out);
        }
        if let Some(set) = self.def_only_routes(id) {
            Self::dump_def_only(set, r.qualifier, ast, names, pos, decl, out);
        }
    }

    /// The `names=` and `routes=` fields of a dump line (§18.16, WP-3885).
    pub(super) fn dump_routes(
        &self,
        rs: RouteSetId,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        let looked = self.lookup_names_of(rs);
        if looked.len() > 1 {
            out.push_str(" names=");
            for (k, &dn) in looked.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                dump_decl_name(dn, ast, out);
            }
        }
        let complete = self.route_flags_of(rs) & ROUTES_COMPLETE != 0;
        let routes = self.routes_of(rs);
        out.push_str(" routes=");
        if !complete {
            out.push_str("incomplete");
            return;
        }
        if routes.is_empty() {
            out.push_str("none");
            return;
        }
        for (k, r) in routes.iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            match r.kind {
                RouteKind::Ordinary { scope, udir, path } => {
                    let dirs = udir.as_ref().map_or(&[][..], |p| self.udir_path(p));
                    let steps = self.qual_path_steps(path);
                    Self::dump_ord_route(scope, dirs, steps, r.found, ast, names, pos, decl, out);
                }
                RouteKind::Qualified { ns, path } => {
                    let steps = self.qual_path_steps(path);
                    Self::dump_qual_route(ns, steps, r.found, ast, names, pos, decl, out);
                }
                RouteKind::Member { class } => {
                    out.push_str("member(");
                    Self::write_spec_decl(class, ast, names, pos, out);
                    out.push_str("->");
                    dump_adl_decl(r.found, ast, pos, decl, out);
                    out.push(')');
                }
                RouteKind::AdlNamespace { ns } => {
                    out.push_str("adl-ns(");
                    dump_adl_decl(ns, ast, pos, decl, out);
                    out.push_str("->");
                    dump_adl_decl(r.found, ast, pos, decl, out);
                    out.push(')');
                }
                RouteKind::AdlFriend { class } => {
                    out.push_str("adl-friend(");
                    dump_adl_decl(class, ast, pos, decl, out);
                    out.push_str("->");
                    dump_adl_decl(r.found, ast, pos, decl, out);
                    out.push(')');
                }
            }
        }
    }

    /// One `ord(...)` route of a dump field.
    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    fn dump_ord_route(
        scope: DeclId,
        dirs: &[DeclId],
        steps: &[QualStep],
        found: DeclId,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        out.push_str("ord(");
        dump_adl_decl(scope, ast, pos, decl, out);
        if !dirs.is_empty() {
            out.push_str(",udir=");
            for (j, &u) in dirs.iter().enumerate() {
                if j > 0 {
                    out.push('>');
                }
                if let Some(n) = ast.using_target(u) {
                    names.write_decl_name(n, true, out);
                }
                out.push('@');
                out.push_str(&pos(ast.decls.get(u).loc()));
            }
        }
        if steps.iter().any(|step| !matches!(step, QualStep::Udir(_))) {
            Self::dump_qual_path(steps, ast, names, pos, out);
        }
        out.push_str("->");
        dump_adl_decl(found, ast, pos, decl, out);
        out.push(')');
    }

    /// One `qual(...)` route of a dump field.
    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    fn dump_qual_route(
        ns: DeclId,
        steps: &[QualStep],
        found: DeclId,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        out.push_str("qual(");
        dump_adl_decl(ns, ast, pos, decl, out);
        Self::dump_qual_path(steps, ast, names, pos, out);
        out.push_str("->");
        dump_adl_decl(found, ast, pos, decl, out);
        out.push(')');
    }

    fn dump_qual_path(
        steps: &[QualStep],
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        for (i, &step) in steps.iter().enumerate() {
            out.push_str(if i == 0 { ",steps=" } else { ">" });
            match step {
                QualStep::Udir(dir) => {
                    out.push_str("udir:");
                    if let Some(target) = ast.using_target(dir) {
                        names.write_decl_name(target, true, out);
                    }
                    out.push('@');
                    out.push_str(&pos(ast.decls.get(dir).loc()));
                }
                QualStep::Inline(ns) => {
                    out.push_str("inline:");
                    names.write_decl_name(ns, true, out);
                    out.push('@');
                    out.push_str(&pos(ast.decls.get(ns).loc()));
                }
                QualStep::AnonRecord(rec) => {
                    let tag = match ast.decls.record(rec).map(|r| r.tag) {
                        Some(crate::decl::TagKind::Union) => "union",
                        Some(crate::decl::TagKind::Class) => "class",
                        _ => "struct",
                    };
                    out.push_str("anon:");
                    out.push_str(tag);
                    out.push('@');
                    out.push_str(&pos(ast.decls.get(rec).loc()));
                }
            }
        }
    }
}

impl crate::Ast {
    /// All live token-less selections recorded for this AST (spec/ast.md §18.15).
    pub fn token_less_selections(&self) -> impl Iterator<Item = &TokenLessSelection> + '_ {
        self.written_refs.token_less_selections()
    }

    /// All live token-less selections with their [`TokenLessId`] (spec/ast.md
    /// §18.15, WP-4790).
    pub fn token_less_entries(
        &self,
    ) -> impl Iterator<Item = (TokenLessId, &TokenLessSelection)> + '_ {
        self.written_refs.token_less_entries()
    }

    /// The token-less selection row `id` (spec/ast.md §18.15, WP-4790).
    pub fn token_less(&self, id: TokenLessId) -> &TokenLessSelection {
        self.written_refs.token_less(id)
    }

    /// The keys tried, substituted or reused at `place`, in O(1)
    /// (spec/ast.md §18.14.12, WP-4790, WP-4981).
    pub fn subst_attempts_at(&self, place: SelectionPlace) -> &[SubstKeyId] {
        self.written_refs.subst_attempts_at(place)
    }

    /// Every selection place that tried, substituted or reused key `key`,
    /// in O(1) (spec/ast.md §18.14.12, WP-4790, WP-4981).
    pub fn subst_attempt_places(&self, key: SubstKeyId) -> &[SelectionPlace] {
        self.written_refs.subst_attempt_places(key)
    }

    /// The [`DelegationRole`] of the `(place, key)` link, or `None` if `key`
    /// is not linked to `place` (spec/ast.md §18.14.12, WP-5479).
    #[must_use]
    pub fn subst_place_attempt_role(
        &self,
        place: SelectionPlace,
        key: SubstKeyId,
    ) -> Option<DelegationRole> {
        self.written_refs.subst_place_attempt_role(place, key)
    }

    /// The `(key, role)` attachments recorded at `place` (spec/ast.md
    /// §18.14.12, WP-5479).
    pub fn subst_attempts_at_with_roles(
        &self,
        place: SelectionPlace,
    ) -> impl Iterator<Item = (SubstKeyId, DelegationRole)> + '_ {
        self.written_refs.subst_attempts_at_with_roles(place)
    }

    /// The `(place, role)` attachments recorded for `key` (spec/ast.md
    /// §18.14.12, WP-5479).
    pub fn subst_attempt_places_with_roles(
        &self,
        key: SubstKeyId,
    ) -> impl Iterator<Item = (SelectionPlace, DelegationRole)> + '_ {
        self.written_refs.subst_attempt_places_with_roles(key)
    }

    /// Builds an on-demand [`SubstOutcomeIndex`] computing each committed
    /// key's owners, local role, and recursive [`KeyOutcomeMembership`]
    /// (spec/ast.md §18.14.12, WP-5479).
    #[must_use]
    pub fn subst_outcome_index(&self) -> SubstOutcomeIndex {
        self.written_refs.subst_outcome_index()
    }

    /// The keyed substitution row at handle `id` (spec/ast.md §18.14.12,
    /// WP-5479).
    #[inline]
    pub fn subst_row(&self, id: SubstRefId) -> &SubstRef {
        self.written_refs.subst_row(id)
    }

    /// Handles to the recorded [`SubstRef`] rows of committed key `id`, in
    /// recorded push order (spec/ast.md §18.14.12, WP-5479).
    pub fn subst_row_ids(
        &self,
        id: SubstKeyId,
    ) -> impl ExactSizeIterator<Item = SubstRefId> + DoubleEndedIterator + '_ {
        self.written_refs.subst_row_ids(id)
    }

    /// Handle-level outcome selection view of committed key `id` (spec/ast.md
    /// §18.14.12, WP-5479).
    #[must_use]
    pub fn subst_key_outcome_handles(
        &self,
        id: SubstKeyId,
        sm: &SourceManager,
    ) -> SubstKeyOutcomeHandles {
        self.written_refs.subst_key_outcome_handles(id, self, sm)
    }

    /// The `PLACE_INCOMPLETE` reason recorded for `key`, if any
    /// (spec/ast.md §18.14.12, WP-4790 D2–D4).
    pub fn subst_place_incomplete(&self, key: SubstKeyId) -> Option<PlaceIncomplete> {
        self.written_refs.subst_place_incomplete(key)
    }

    /// True when `key` carries `PLACE_INCOMPLETE` (§18.14.12, WP-4790 D2–D4).
    pub fn is_subst_place_incomplete(&self, key: SubstKeyId) -> bool {
        self.written_refs.is_subst_place_incomplete(key)
    }

    /// Every `(SelectionPlace, SubstKeyId)` candidate-attempt link in the
    /// table (spec/ast.md §18.14.12, WP-4790).
    pub fn selection_attempt_links(
        &self,
    ) -> impl Iterator<Item = (SelectionPlace, SubstKeyId)> + '_ {
        self.written_refs.selection_attempt_links()
    }

    /// Deduction-input provenance records for every function template deduction
    /// attempt (failed or successful) at `place`, in O(1) (spec/ast.md
    /// §18.14.12, WP-5232).
    pub fn subst_deduction_inputs_at(&self, place: SelectionPlace) -> &[DeductionInputId] {
        self.written_refs.subst_deduction_inputs_at(place)
    }

    /// Deduction-input provenance records linked to committed `Deduction` key
    /// `key` across all places that tried it, in O(1) (spec/ast.md §18.14.12,
    /// WP-5232).
    pub fn subst_deduction_inputs_for_key(&self, key: SubstKeyId) -> &[DeductionInputId] {
        self.written_refs.subst_deduction_inputs_for_key(key)
    }

    /// The deduction-input provenance record for committed `Deduction` key
    /// `key` at `place`, if any (spec/ast.md §18.14.12, WP-5232).
    pub fn subst_deduction_input_at_key(
        &self,
        place: SelectionPlace,
        key: SubstKeyId,
    ) -> Option<&DeductionInput> {
        self.written_refs.subst_deduction_input_at_key(place, key)
    }

    /// The deduction-input provenance record `id` (spec/ast.md §18.14.12,
    /// WP-5232).
    pub fn subst_deduction_input(&self, id: DeductionInputId) -> &DeductionInput {
        self.written_refs.subst_deduction_input(id)
    }

    /// Per-parameter provenance entries of `input`, in template parameter
    /// order (spec/ast.md §18.14.12, WP-5232).
    pub fn subst_deduction_input_params(&self, input: &DeductionInput) -> &[DeductionParamInput] {
        self.written_refs.subst_deduction_input_params(input)
    }

    /// Operand expressions (`ExprId`s, deduplicated in argument order) from
    /// which `param` was deduced (spec/ast.md §18.14.12, WP-5232).
    pub fn subst_deduction_param_operands(&self, param: &DeductionParamInput) -> &[ExprId] {
        self.written_refs.subst_deduction_param_operands(param)
    }

    /// All live deduction-input provenance records in the table (spec/ast.md
    /// §18.14.12, WP-5232).
    pub fn subst_deduction_inputs(
        &self,
    ) -> impl Iterator<Item = (DeductionInputId, &DeductionInput)> + '_ {
        self.written_refs.subst_deduction_inputs()
    }

    /// Live token-less selections caused by `cause`, in recording order
    /// (spec/ast.md §18.15.4).
    pub fn token_less_for(
        &self,
        cause: TokenLessCause,
    ) -> impl Iterator<Item = &TokenLessSelection> + '_ {
        self.written_refs.token_less_for(cause)
    }

    /// Live token-less selections naming `decl` as `entity` or `found`.
    pub fn token_less_naming(
        &self,
        decl: DeclId,
    ) -> impl Iterator<Item = &TokenLessSelection> + '_ {
        let first = self.first(decl);
        self.written_refs.token_less_naming(first)
    }

    /// The associated ADL set of a token-less selection, if ADL ran.
    pub fn token_less_adl_set(&self, row: &TokenLessSelection) -> Option<&AdlSet> {
        self.written_refs.token_less_adl_set(row)
    }

    /// The looked-up names of a token-less selection (§18.16).
    pub fn token_less_lookup_names(&self, row: &TokenLessSelection) -> &[DeclName] {
        self.written_refs.token_less_lookup_names(row)
    }

    /// The lookup routes of a token-less selection (§18.16).
    pub fn token_less_routes(&self, row: &TokenLessSelection) -> &[Route] {
        self.written_refs.token_less_routes(row)
    }

    /// True when token-less selection `row` has [`ROUTES_COMPLETE`] set (§18.16).
    pub fn token_less_routes_complete(&self, row: &TokenLessSelection) -> bool {
        self.written_refs.token_less_routes_complete(row)
    }

    /// Whether token-less selection `row` has a route set, and whether it
    /// is complete (§18.16.1, WP-3959).
    pub fn token_less_route_state(&self, row: &TokenLessSelection) -> RouteState {
        self.written_refs.token_less_route_state(row)
    }

    /// Definition-context ordinary lookup routes of candidate `cand` for
    /// dependent range-for statement `stmt` (§18.15.2, WP-4786).
    pub fn stmt_pattern_ord_routes(&self, stmt: StmtId, cand: DeclId) -> Option<&[Route]> {
        let root = self.written_refs.stmt_pattern_origin(stmt).unwrap_or(stmt);
        let rs = self.written_refs.stmt_ord_routes(root, self.first(cand))?;
        Some(self.written_refs.routes_of(rs))
    }

    /// True when dependent range-for statement `stmt` has complete lookup
    /// routes across its pattern rows and every instantiated specialization
    /// row (§18.15.2, WP-4786).
    pub fn stmt_oper_routes_complete(&self, stmt: StmtId) -> bool {
        self.written_refs.stmt_oper_routes_complete(stmt)
    }

    /// Unit-level list of known deliberate divergences from Clang recorded
    /// when written references are enabled (§18.15.6, WP-3824 / WP-4786).
    pub fn known_divergences(&self) -> &[KnownDivergence] {
        self.written_refs.known_divergences()
    }

    /// The declaration of a dependent entry's found set that the
    /// per-specialization row `r` selected (spec/ast.md §18.12, the join
    /// of the two): the first declaration of what lookup found (`found`,
    /// else `entity`, a using-shadow looked through), a member of a class
    /// template specialization mapped to the pattern's member it was
    /// instantiated from, a variable template's specialization to its
    /// template. `None` for a row without an entity.
    pub fn spec_origin(&self, r: &SpecRef) -> Option<DeclId> {
        let raw = self.strip_shadow(r.found.or(r.entity)?);
        // Step through `instantiated_from` on `raw` before canonicalizing to
        // `first` only for block-scope declarations (whose pattern's semantic
        // context is a function): an instantiated block-scope function
        // declaration may have chained onto an earlier namespace-scope
        // declaration (`first(raw)` is the namespace-scope one), while the
        // pattern's dependent block-scope declaration was unchained (WP-3927).
        let mut d = self
            .instantiated_from(raw)
            .filter(|&p| {
                self.decls.get(p).ctx().is_some_and(|c| self.decls.get(c).kind().is_function())
            })
            .map_or_else(|| self.first(raw), |p| self.first(p));
        // A member of a member class is instantiated from the member of
        // the pattern's member class: one step per enclosing
        // instantiation. A variable template's specialization (a row
        // with no `found`) and a template's pattern step to the
        // template, which lookup found.
        for _ in 0..8 {
            let up = self.instantiated_from(d).or_else(|| {
                self.spec_info(d)
                    .map(|(_, i)| i.from)
                    .filter(|&f| self.decls.get(f).kind() == crate::decl::DeclKind::VarTemplate)
                    .or_else(|| self.described_template(d))
            });
            match up.map(|p| self.first(p)) {
                Some(p) if p != d => d = p,
                _ => break,
            }
        }
        Some(d)
    }
}

/// The ` def=<n>[+adl][+base][+using]` suffix of a dependent entry's
/// dump line (spec/ast.md §18.12.5).
/// The dump's `rewritten` and `reversed` words of an entry's or a
/// per-specialization row's `flags` (spec/ast.md §18.13.7).
fn dump_rewrite_flags(flags: u8, out: &mut String) {
    if flags & REF_REWRITTEN != 0 {
        out.push_str(" rewritten");
    }
    if flags & REF_REVERSED != 0 {
        out.push_str(" reversed");
    }
}

fn dump_found_suffix(set: &FoundSet<'_>, out: &mut String) {
    let _ = write!(out, " def={}", set.decls.len());
    let flags =
        [(FOUND_ADL, "+adl"), (FOUND_DEPENDENT_BASE, "+base"), (FOUND_UNRESOLVED_USING, "+using")];
    for (f, s) in flags {
        if set.flags & f != 0 {
            out.push_str(s);
        }
    }
}

/// The `udir=` field of a dump line (spec/ast.md §18.7.5): the
/// nominated namespace at the directive's location.
fn dump_udir(
    u: DeclId,
    ast: &crate::Ast,
    names: &crate::diag_names::DiagNames<'_>,
    pos: &dyn Fn(Loc) -> String,
    out: &mut String,
) {
    out.push_str(" udir=");
    if let Some(n) = ast.using_target(u) {
        names.write_decl_name(n, true, out);
    }
    out.push('@');
    out.push_str(&pos(ast.decls.get(u).loc()));
}

/// Formats one declaration in `adl-*` / `routes=` fields: `::` for the
/// translation unit, `(anonymous)@pos` for an unnamed entity, else `decl`.
fn dump_adl_decl(
    d: DeclId,
    ast: &crate::Ast,
    pos: &dyn Fn(Loc) -> String,
    decl: &dyn Fn(DeclId, &mut String),
    out: &mut String,
) {
    if d == ast.tu {
        out.push_str("::");
    } else if ast.decls.get(d).name() == DeclName::EMPTY {
        out.push_str("(anonymous)@");
        out.push_str(&pos(ast.decls.get(d).loc()));
    } else {
        decl(d, out);
    }
}

/// Formats one looked-up [`DeclName`] in `names=` (§18.16).
fn dump_decl_name(dn: DeclName, ast: &crate::Ast, out: &mut String) {
    match ast.names.view(dn) {
        DeclNameView::Empty => out.push_str("(empty)"),
        DeclNameView::Identifier(sym) => out.push_str(ast.symbols().as_str(sym)),
        DeclNameView::Operator(op) => {
            out.push_str("operator");
            out.push_str(op.spelling());
        }
        DeclNameView::LiteralOperator(sym) => {
            out.push_str("operator\"\"");
            out.push_str(ast.symbols().as_str(sym));
        }
        _ => out.push_str("(special)"),
    }
}

/// The `adl-ns=`, `adl-cls=`, `adl-enum=` and `adl-bring=` fields of a dump
/// line (spec/ast.md §18.7.5).
fn dump_adl(
    set: &AdlSet,
    ast: &crate::Ast,
    pos: &dyn Fn(Loc) -> String,
    decl: &dyn Fn(DeclId, &mut String),
    out: &mut String,
) {
    let list = |label: &str, v: &[DeclId], always: bool, out: &mut String| {
        if v.is_empty() && !always {
            return;
        }
        out.push(' ');
        out.push_str(label);
        for (k, &d) in v.iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            dump_adl_decl(d, ast, pos, decl, out);
        }
    };
    list("adl-ns=", set.namespaces(), set.is_empty(), out);
    list("adl-cls=", set.classes(), false, out);
    list("adl-enum=", set.enums(), false, out);
    if !set.namespaces().is_empty() && !set.bringer_ends_raw().is_empty() {
        out.push_str(" adl-bring=");
        for (i, (ns, bringers)) in set.namespaces_with_bringers().enumerate() {
            if i > 0 {
                out.push(';');
            }
            dump_adl_decl(ns, ast, pos, decl, out);
            out.push_str("<-");
            for (k, &b) in bringers.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                dump_adl_decl(b, ast, pos, decl, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// spec/ast.md §18.2.1 (WP-3866): `range_fault` over a name in an
    /// included header, in order, inverted (its end mapped into the
    /// buffer's own range, the defect), empty and invalid; and a name
    /// from a macro body, whose spelling is in the `#define`.
    #[test]
    fn range_fault_reads_the_range_contract() {
        use kiln_source::ExpansionKind;
        let sm = SourceManager::new();
        let main = sm.add_virtual("m.cpp", "#include \"h\"\n".into()).unwrap();
        let h = sm.add_virtual("h", "template <> struct fp<int> {};\n".into()).unwrap();
        let inc = sm.add_inclusion(h, sm.loc(main, 9)).unwrap();
        let (lo, hi) = (inc.with_offset(19), inc.with_offset(21));
        assert_eq!(range_fault(&sm, Span::new(lo, hi)), None);
        assert_eq!(range_fault(&sm, Span::new(lo, sm.loc(h, 21))), Some(RangeFault::NotOrdered));
        assert_eq!(range_fault(&sm, Span::new(hi, lo)), Some(RangeFault::NotOrdered));
        assert_eq!(range_fault(&sm, Span::new(lo, lo)), Some(RangeFault::Empty));
        assert_eq!(range_fault(&sm, Span::new(Loc::INVALID, hi)), Some(RangeFault::Invalid));
        let tok = Span::new(lo, hi);
        let m = sm.add_expansion(lo, 2, tok, ExpansionKind::Macro { name: tok }).unwrap();
        assert_eq!(range_fault(&sm, Span::new(m, m.with_offset(2))), None);
        assert_eq!(range_fault(&sm, Span::new(m, lo)), Some(RangeFault::NotOrdered));
    }

    fn entry(enclosing: Option<DeclId>) -> WrittenRef {
        WrittenRef {
            range: Span::new(Loc::from_raw(1), Loc::from_raw(2)),
            entity: None,
            found: None,
            enclosing,
            qualifier: RefQualifier::NONE,
            role: RefRole::Expr,
            flags: 0,
            extra_flags: 0,
            how: RefLookup::None,
        }
    }

    #[test]
    fn entry_is_28_bytes() {
        assert_eq!(size_of::<WrittenRef>(), 28);
        assert_eq!(size_of::<Option<WrittenRefId>>(), 4);
    }

    #[test]
    fn off_records_nothing() {
        let mut t = WrittenRefs::default();
        assert!(!t.is_on());
        assert_eq!(t.push(entry(None)), None);
        assert!(t.is_empty());
        assert!(t.mem_row().is_none());
        assert_eq!(t.entries.capacity(), 0);
    }

    #[test]
    fn qualifier_links_round_trip() {
        let id = WrittenRefId::from_index(4);
        assert_eq!(RefQualifier::entry(id).link(), QualLink::Entry(id));
        assert_eq!(RefQualifier::GLOBAL.link(), QualLink::Global);
        assert_eq!(RefQualifier::NONE.link(), QualLink::None);
    }

    fn at(lo: u32, q: RefQualifier) -> WrittenRef {
        let lo = Loc::from_raw(lo);
        WrittenRef { range: Span::new(lo, lo), qualifier: q, ..entry(None) }
    }

    #[test]
    fn leading_colons_and_tildes_are_kept_beside_the_entry() {
        let mut t = WrittenRefs::default();
        // Off: the plain global link, nothing kept.
        assert_eq!(t.global_link(Loc::from_raw(3)), RefQualifier::GLOBAL);
        assert!(t.colons.is_empty());
        t.set_on(true);
        // `::a::b`: the link `a` is made with is stored as GLOBAL.
        let link = t.global_link(Loc::from_raw(10));
        assert_eq!(link.link(), QualLink::Global);
        let ea = t.push(at(12, link)).unwrap();
        let eb = t.push(at(15, RefQualifier::entry(ea))).unwrap();
        assert_eq!(t.get(ea).qualifier, RefQualifier::GLOBAL);
        assert_eq!(t.global_colon(ea), Some(Loc::from_raw(10)));
        assert_eq!(t.global_colon(eb), None);
        assert_eq!(t.qualified_lo(eb), Loc::from_raw(10));
        assert_eq!(t.name_lo(eb), Loc::from_raw(15));
        // A GLOBAL link of no recorded `::` (a carried table's) has none.
        let ec = t.push(at(20, RefQualifier::GLOBAL)).unwrap();
        assert_eq!(t.global_colon(ec), None);
        assert_eq!(t.qualified_lo(ec), Loc::from_raw(20));
        // `x.~T()`: the join location is the `~`.
        let mark = t.mark(0);
        let dtor = t.push(at(31, RefQualifier::NONE)).unwrap();
        t.set_tilde(dtor, Loc::from_raw(30));
        assert_eq!(t.tilde(dtor), Some(Loc::from_raw(30)));
        assert_eq!(t.name_lo(dtor), Loc::from_raw(30));
        assert_eq!(t.qualified_lo(dtor), Loc::from_raw(30));
        // Out-of-order lead rows (a carried table's) stay sorted.
        t.set_lead(ec, None, Some(Loc::from_raw(19)), None);
        let entries: Vec<_> = t.leads().iter().map(|l| l.entry).collect();
        assert_eq!(entries, [ea, ec, dtor]);
        assert_eq!(t.tilde(ec), Some(Loc::from_raw(19)));
        t.truncate(mark);
        assert_eq!(t.leads().len(), 2);
        assert_eq!(t.tilde(dtor), None);
        assert_eq!(size_of::<WrittenRef>(), 28);
    }

    /// Stage 6 (spec/ast.md §18.13, WP-2820): the two roles round trip by
    /// byte. The lead row keeps the closing token of a `[`/`(` entry,
    /// and the rewritten and reversed flags print on the entry's line.
    #[test]
    fn operator_entries_keep_their_close_and_flags() {
        for r in RefRole::ALL {
            assert_eq!(RefRole::from_u8(r as u8), Some(r));
        }
        assert_eq!(RefRole::Operator.spelling(), "operator");
        assert_eq!(RefRole::UdSuffix.spelling(), "ud-suffix");
        assert_eq!(RefRole::Label.spelling(), "label");
        assert_eq!(RefRole::from_u8(RefRole::ALL.len() as u8), None);
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let sub = t.push(WrittenRef { role: RefRole::Operator, ..at(5, RefQualifier::NONE) });
        let sub = sub.unwrap();
        t.set_close(sub, Loc::from_raw(9));
        assert_eq!(t.close(sub), Some(Loc::from_raw(9)));
        assert_eq!(t.tilde(sub), None);
        assert_eq!(t.global_colon(sub), None);
        // The join location of an operator entry is its own token.
        assert_eq!(t.name_lo(sub), Loc::from_raw(5));
        let mut out = String::new();
        dump_rewrite_flags(REF_REWRITTEN | REF_REVERSED, &mut out);
        assert_eq!(out, " rewritten reversed");
        assert_eq!(size_of::<RefLead>(), 36);
        assert_eq!(size_of::<WrittenRef>(), 28);
    }

    /// WP-3866 (spec/ast.md §18.2.1, §18.11.1): an entry whose range was
    /// mapped into one location space keeps its expression's location
    /// for the join.
    #[test]
    fn a_mapped_range_keeps_its_expression_location() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let e = t.push(at(5, RefQualifier::NONE)).unwrap();
        assert_eq!((t.expr_lo(e), t.name_lo(e)), (None, Loc::from_raw(5)));
        t.set_expr_lo(e, Loc::from_raw(40));
        assert_eq!((t.expr_lo(e), t.name_lo(e)), (Some(Loc::from_raw(40)), Loc::from_raw(40)));
        assert_eq!(t.tilde(e), None);
    }

    /// WP-2828 (spec/ast.md §18.11.2): `decltype(s)::N::k`, the entry
    /// after the specifier is qualified by it and keeps its first token.
    #[test]
    fn a_specifier_qualifier_keeps_its_first_token() {
        let mut t = WrittenRefs::default();
        // Off: the plain specifier link, nothing kept.
        assert_eq!(t.specifier_link(Loc::from_raw(3)), RefQualifier::SPECIFIER);
        assert!(t.colons.is_empty());
        t.set_on(true);
        let link = t.specifier_link(Loc::from_raw(10));
        assert_eq!(link.link(), QualLink::Specifier);
        // A `::` link handed out after it keeps its own kind.
        assert_eq!(t.global_link(Loc::from_raw(40)).link(), QualLink::Global);
        let en = t.push(at(22, link)).unwrap();
        let ek = t.push(at(25, RefQualifier::entry(en))).unwrap();
        assert_eq!(t.get(en).qualifier, RefQualifier::SPECIFIER);
        let named = WrittenRef { entity: Some(DeclId::new(1)), ..*t.get(en) };
        assert_eq!(named.default_how(), RefLookup::Qualified);
        assert_eq!(t.specifier_lo(en), Some(Loc::from_raw(10)));
        assert_eq!(t.global_colon(en), None);
        assert_eq!(t.specifier_lo(ek), None);
        assert_eq!(t.qualified_lo(ek), Loc::from_raw(10));
        assert_eq!(t.qualified_lo(en), Loc::from_raw(10));
        assert_eq!(t.name_lo(en), Loc::from_raw(22));
        // A SPECIFIER link of no recorded token (a carried table's), then
        // the token set from the carriage.
        let ec = t.push(at(30, RefQualifier::SPECIFIER)).unwrap();
        assert_eq!(t.qualified_lo(ec), Loc::from_raw(30));
        t.set_specifier_lo(ec, Loc::from_raw(28));
        assert_eq!(t.qualified_lo(ec), Loc::from_raw(28));
        let entries: Vec<_> = t.leads().iter().map(|l| l.entry).collect();
        assert_eq!(entries, [en, ec]);
        assert_eq!(RefQualifier::GLOBAL.link(), QualLink::Global);
        assert_eq!(RefQualifier::SPECIFIER.link(), QualLink::Specifier);
    }

    #[test]
    fn innermost_claim_wins() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let ns = DeclId::new(1);
        let outer_mark = t.mark(1);
        t.push(entry(Some(ns)));
        let inner_mark = t.mark(1);
        t.push(entry(Some(ns)));
        let inner = DeclId::new(2);
        t.claim(inner_mark, inner);
        let outer = DeclId::new(3);
        t.claim(outer_mark, outer);
        let encl: Vec<_> = t.iter().map(|(_, r)| r.enclosing).collect();
        assert_eq!(encl, [Some(outer), Some(inner)]);
        // A claim is idempotent.
        t.claim(outer_mark, outer);
        assert_eq!(t.get(WrittenRefId::from_index(1)).enclosing, Some(inner));
    }

    /// spec/ast.md §18.3.1 (WP-3144): the entries of a shared
    /// decl-specifier-seq that the first declaration holds get
    /// `REF_GROUP` and every declaration of the group holds them; a name
    /// nested in the specifier, a declarator's own name and a group of one
    /// are unchanged; a truncation drops a group made after its mark.
    #[test]
    fn a_declarator_group_shares_its_specifier() {
        let (ctx, first, second, third, lam) =
            (DeclId::new(1), DeclId::new(3), DeclId::new(4), DeclId::new(5), DeclId::new(2));
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let shared = t.push(entry(Some(first))).unwrap();
        let nested = t.push(entry(Some(lam))).unwrap();
        let own = t.push(entry(Some(second))).unwrap();
        t.share_group((0, 2), &[first]);
        assert_eq!(t.get(shared).flags, 0, "a group of one");
        assert!(t.groups().next().is_none());
        t.share_group((0, 2), &[first, second, third]);
        assert_eq!(t.get(shared).flags, REF_GROUP);
        assert_eq!(t.get(nested).flags, 0);
        assert_eq!(t.get(own).flags, 0);
        assert_eq!(t.holders(shared), &[first, second, third]);
        assert_eq!(t.holders(nested), &[lam]);
        assert_eq!(t.group(first), Some(&[first, second, third][..]));
        assert_eq!(t.group(second), None);
        // Declarations 1..=5 exist at the mark; 6 is made after it.
        let m = t.mark(5);
        let _ = t.push(entry(Some(ctx))).unwrap();
        let inner = t.push(entry(Some(DeclId::new(6)))).unwrap();
        t.share_group((inner.index() as u32, inner.index() as u32 + 1), &[DeclId::new(6), third]);
        assert_eq!(t.groups().count(), 2);
        // Sorted by first declaration.
        assert_eq!(t.groups().map(|g| g[0]).collect::<Vec<_>>(), [first, DeclId::new(6)]);
        t.truncate(m);
        assert_eq!(t.groups().count(), 1);
        assert_eq!(t.holders(shared), &[first, second, third]);
    }

    #[test]
    fn resolve_patches_once_and_truncate_drops_pending() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let id = t.push(entry(None)).unwrap();
        let e = ExprId::new(7);
        t.defer(id, e);
        let f = DeclId::new(5);
        assert_eq!(t.pending_for(e), Some(id));
        assert_eq!(t.resolve(e, f, Some(f)), Some(id));
        assert_eq!(t.pending_for(e), None);
        assert_eq!(t.get(id).entity, Some(f));
        assert_eq!(t.get(id).found, None);
        assert_eq!(t.resolve(e, DeclId::new(6), None), None);
        assert_eq!(t.get(id).entity, Some(f));
        let m = t.mark(0);
        let id2 = t.push(entry(None)).unwrap();
        t.defer(id2, ExprId::new(8));
        t.truncate(m);
        assert_eq!(t.len(), 1);
        assert!(!t.has_pending());
    }

    #[test]
    fn designators_and_inst_targets_are_found_by_location() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let (l1, l2) = (Loc::from_raw(10), Loc::from_raw(20));
        assert_eq!(t.designator_at(l1), None);
        let id = t.push(entry(None)).unwrap();
        t.defer_designator(l1, id);
        assert_eq!(t.designator_at(l1), Some(id));
        assert_eq!(t.designator_at(l2), None);
        let m = t.mark(0);
        let id2 = t.push(entry(None)).unwrap();
        t.defer_designator(l2, id2);
        t.truncate(m);
        assert_eq!(t.designator_at(l2), None, "truncate drops a dropped entry's designator");
        assert_eq!(t.designator_at(l1), Some(id));
        let f = DeclId::new(4);
        t.set_inst_target(l1, f);
        assert_eq!(t.take_inst_target(l2), None, "another location takes nothing");
        t.set_inst_target(l1, f);
        assert_eq!(t.take_inst_target(l1), Some(f));
        assert_eq!(t.take_inst_target(l1), None, "taken once");
    }

    #[test]
    fn default_how_follows_the_syntax() {
        let mut r = entry(None);
        assert_eq!(r.default_how(), RefLookup::None);
        r.entity = Some(DeclId::new(3));
        assert_eq!(r.default_how(), RefLookup::Unqualified);
        r.qualifier = RefQualifier::GLOBAL;
        assert_eq!(r.default_how(), RefLookup::Qualified);
        r.flags |= REF_MEMBER;
        assert_eq!(r.default_how(), RefLookup::Member);
    }

    #[test]
    fn adl_sets_are_interned_and_truncate_drops_side_rows() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let (ns, cls, en) = (DeclId::new(2), DeclId::new(3), DeclId::new(4));
        let first = t.push(entry(None)).unwrap();
        let second = t.push(entry(None)).unwrap();
        t.set_adl(first, AdlSet::new(&[ns], &[cls], &[en]));
        t.set_adl(second, AdlSet::new(&[ns], &[cls], &[en]));
        assert_eq!(t.adl_set_count(), 1);
        assert_eq!(t.adl_set_id(first), t.adl_set_id(second));
        let set = t.adl_set(first).unwrap();
        assert_eq!(
            (set.namespaces(), set.classes(), set.enums()),
            (&[ns][..], &[cls][..], &[en][..])
        );
        // A set differing only in where the lists split is another set.
        t.set_adl(second, AdlSet::new(&[ns, cls], &[], &[en]));
        assert_eq!(t.adl_set_count(), 2);
        assert_ne!(t.adl_set_id(first), t.adl_set_id(second));
        t.set_using_directive(second, Some(DeclId::new(9)));
        assert_eq!(t.using_directive(second), Some(DeclId::new(9)));
        assert_eq!(t.using_directive(first), None);
        t.set_how(second, RefLookup::Adl);
        assert_eq!(t.get(second).how, RefLookup::Adl);
        t.truncate(RefMark { entries: 1, decls: 0, token_less: 0, judged_checks: 0 });
        assert_eq!(t.using_directive(second), None);
        assert!(t.adl_set(first).is_some());
        assert!(t.provenance_mem().0 > 0);
    }

    #[test]
    fn off_has_no_provenance() {
        let t = WrittenRefs::default();
        assert_eq!(t.provenance_mem(), (0, 0));
        assert_eq!(t.adl_set_count(), 0);
    }

    #[test]
    fn namespace_steps_intern_in_order() {
        let mut table = WrittenRefs::default();
        let ns = DeclId::new(2);
        let steps = [
            QualStep::Udir(DeclId::new(3)),
            QualStep::Inline(DeclId::new(4)),
            QualStep::AnonRecord(DeclId::new(6)),
        ];
        let path = table.intern_qual_steps(&steps);
        assert_eq!(table.intern_qual_steps(&steps), path);
        assert_ne!(table.intern_qual_steps(&[steps[1], steps[0], steps[2]]), path);
        assert_eq!(table.intern_qual_steps(&[]), QualPath::EMPTY);
        let route = Route { found: DeclId::new(5), kind: RouteKind::Qualified { ns, path } };
        assert_eq!(table.qual_steps(&route), &steps);
    }

    #[test]
    fn route_selection_prefers_raw_declarations_and_ignores_ambiguity() {
        let mut refs = WrittenRefs::default();
        refs.set_on(true);
        let first = DeclId::new(2);
        let later = DeclId::new(3);
        let ns = DeclId::new(4);
        let id = refs.push(WrittenRef { entity: Some(first), ..entry(None) }).unwrap();
        refs.route_selection_keys.insert(later, first);
        let earlier_route =
            Route { found: first, kind: RouteKind::Qualified { ns, path: QualPath::EMPTY } };
        let later_route = Route { found: later, ..earlier_route };
        let routes = [earlier_route, later_route];

        let redeclared = refs.intern_routes(&[], &[later_route], ROUTES_COMPLETE);
        refs.set_routes(id, redeclared);
        assert!(refs.route_selected(id, &later_route));
        assert_eq!(refs.get(id).found, None);

        let selected = refs.intern_routes(&[], &routes, ROUTES_COMPLETE);
        refs.set_routes(id, selected);
        assert!(refs.route_selected(id, &earlier_route));
        assert!(!refs.route_selected(id, &later_route));

        let ambiguous = refs.intern_routes(&[], &routes, ROUTES_COMPLETE | ROUTES_AMBIGUOUS);
        refs.set_routes(id, ambiguous);
        assert!(refs.routes_complete(id));
        assert!(refs.routes(id).iter().all(|r| !refs.route_selected(id, r)));
    }

    fn spec_row(entry: WrittenRefId, spec: u32, entity: u32) -> SpecRef {
        SpecRef {
            entry,
            spec: DeclId::new(spec),
            entity: Some(DeclId::new(entity)),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Member,
            unkeyed: 0,
        }
    }

    /// The accessor of every kind of row returns the causes of either part
    /// of its set (spec/ast.md §18.13.11, WP-5763), and nothing at all for a
    /// row without a record.
    #[test]
    fn every_cause_is_answered() {
        for cause in [
            FOUND_INCOMPLETE_UNMAPPED,
            FOUND_INCOMPLETE_UNRECORDED,
            FOUND_INCOMPLETE_TEMPLATE_ID,
            FOUND_INCOMPLETE_DEPTH,
            FOUND_INCOMPLETE_UNSEARCHED,
            FOUND_DEPENDENT_BASE,
            FOUND_UNRESOLVED_USING,
        ] {
            let mut t = WrittenRefs::default();
            t.set_on(true);
            let set = |t: &mut WrittenRefs, how, flags| t.intern_found(&[], how, flags);
            let ordinary = set(&mut t, RefLookup::Unqualified, cause);
            let complete = set(&mut t, RefLookup::Unqualified, 0);
            let open = set(&mut t, RefLookup::Adl, cause);
            let closed = set(&mut t, RefLookup::Adl, 0);
            let open = AdlSet::new(&[], &[], &[]).with_found(Some(open));
            let closed = AdlSet::new(&[], &[], &[]).with_found(Some(closed));

            let main =
                [(ordinary, &closed), (complete, &open), (complete, &closed)].map(|(o, a)| {
                    let w = t.push(entry(None)).unwrap();
                    t.set_ordinary_candidates(w, o);
                    t.set_adl(w, a.clone());
                    w
                });
            let bare = t.push(entry(None)).unwrap();
            assert_eq!(main.map(|w| t.call_candidates(w).unwrap().incomplete()), [cause, cause, 0]);
            assert_eq!(t.call_candidates(bare), None);

            let dependent = WrittenRef { flags: REF_DEPENDENT, ..entry(None) };
            let w = t.push(dependent).unwrap();
            t.set_found(w, ordinary);
            assert_eq!(t.call_candidates(w), None, "its rows answer");
            let r = SpecRef { adl: Some(t.intern_adl(closed.clone())), ..spec_row(w, 10, 20) };
            let bare = SpecRef { adl: None, ..r };
            assert_eq!(t.spec_call_candidates(&r).unwrap().incomplete(), cause);
            assert_eq!(t.spec_call_candidates(&bare), None);
            let keyed = |r| SubstRef::of_spec(r);
            assert_eq!(t.subst_call_candidates(&keyed(&r)).unwrap().incomplete(), cause);
            assert_eq!(t.subst_call_candidates(&keyed(&bare)), None);

            let row = TokenLessSelection {
                cause: TokenLessCause::Decl(DeclId::new(10)),
                loc: Loc::INVALID,
                holder: None,
                spec: None,
                entity: None,
                found: None,
                udir: None,
                adl: Some(t.intern_adl(open)),
                routes: None,
                index: 0,
                role: TokenLessRole::RangeNe,
                how: RefLookup::Adl,
                flags: 0,
            };
            let tl = t.push_token_less(row).unwrap();
            let bare = TokenLessSelection { adl: None, index: 1, ..row };
            let bare = t.push_token_less(bare).unwrap();
            assert_eq!(t.token_less_call_candidates(tl).unwrap().incomplete(), cause);
            assert_eq!(t.token_less_call_candidates(bare), None);
        }
    }

    /// `route_state` and its row variants tell a row without a route set
    /// (`NotInScope`) from a complete and an incomplete one (spec/ast.md
    /// §18.16.1, WP-3959).
    #[test]
    fn route_state_is_three_valued() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let w = t.push(entry(None)).unwrap();
        let name = [DeclName::EMPTY];
        let route =
            Route { found: DeclId::new(7), kind: RouteKind::AdlNamespace { ns: DeclId::new(3) } };
        let complete = t.intern_routes(&name, &[route], ROUTES_COMPLETE);
        let incomplete = t.intern_routes(&name, &[], 0);
        assert_eq!(t.route_state(w), RouteState::NotInScope);
        assert!(!t.routes_complete(w));
        t.set_routes(w, incomplete);
        assert_eq!(t.route_state(w), RouteState::Incomplete);
        assert!(!t.routes_complete(w));
        t.set_routes(w, complete);
        assert_eq!(t.route_state(w), RouteState::Complete);
        assert!(t.routes_complete(w));
        // An empty complete set (a member or built-in winner) is in scope.
        let member = t.intern_routes(&name, &[], ROUTES_COMPLETE);
        assert_eq!(t.route_state_of(Some(member)), RouteState::Complete);
        for (set, want) in [
            (None, RouteState::NotInScope),
            (Some(incomplete), RouteState::Incomplete),
            (Some(complete), RouteState::Complete),
        ] {
            let spec = SpecRef { routes: set, ..spec_row(w, 10, 20) };
            assert_eq!(t.spec_route_state(&spec), want);
            assert_eq!(t.spec_routes_complete(&spec), want == RouteState::Complete);
            let subst = SubstRef::of_spec(&spec);
            assert_eq!(t.subst_route_state(&subst), want);
            assert_eq!(t.subst_routes_complete(&subst), want == RouteState::Complete);
        }
    }

    /// A watched overload set keeps the rows its resolution made while a
    /// nested resolution overwrites the last-resolution slots (§18.9.4,
    /// WP-3959); an unwatched one still reads only the slot.
    #[test]
    fn a_watched_set_keeps_its_rows_across_nested_resolutions() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let w = t.push(entry(None)).unwrap();
        let (outer, inner) = (ExprId::new(5), ExprId::new(9));
        let a = t.push_spec(spec_row(w, 10, 20));
        let b = t.push_spec(spec_row(w, 11, 21));
        let scope = ScopeRef { index: 0, serial: 1, flags: 0 };
        t.watch_spec_last(outer);
        t.set_spec_last(outer, a);
        t.set_subst_last(outer, scope, 3);
        // The winner's constexpr definition resolves its own call.
        t.set_spec_last(inner, b);
        t.set_subst_last(inner, scope, 4);
        assert_eq!(t.take_spec_last(outer), Some(a));
        assert_eq!(t.take_subst_last(outer), Some((scope, 3)));
        assert_eq!(t.take_spec_last(outer), None, "taken once");
        // The slot still holds the inner set's rows.
        assert_eq!(t.take_spec_last(inner), Some(b));
        assert_eq!(t.take_subst_last(inner), Some((scope, 4)));
        t.unwatch_spec_last(outer);
        assert!(t.spec_watch.is_empty());
        // Unwatched: a nested resolution overwrites the slot.
        t.set_spec_last(outer, a);
        t.set_spec_last(inner, b);
        assert_eq!(t.take_spec_last(outer), None);
    }

    #[test]
    fn spec_row_is_36_bytes() {
        assert_eq!(size_of::<SpecRef>(), 36);
        assert_eq!(size_of::<Option<SpecRefId>>(), 4);
    }

    #[test]
    fn off_records_no_pattern_nodes() {
        let mut t = WrittenRefs::default();
        t.note_pattern_node(PatternNode::Expr(ExprId::new(3)), WrittenRefId::from_index(0));
        t.note_pattern_udir(WrittenRefId::from_index(0), DeclId::new(3), DeclId::new(4));
        assert!(!t.has_pattern_nodes());
        assert_eq!(t.pattern_udir(WrittenRefId::from_index(0), DeclId::new(3)), None);
        assert_eq!(t.pattern_entry(PatternNode::Expr(ExprId::new(3))), None);
        assert_eq!(t.spec_mem(), (0, 0));
    }

    /// §18.8 (WP-6602): entries made since `begin_unattached` get no node,
    /// found set or using-directive; earlier entries still do, and an
    /// instantiation started meanwhile is not in a quiet window.
    #[test]
    fn unattached_entries_have_no_pattern_nodes() {
        let node = |n| PatternNode::Expr(ExprId::new(n));
        let mut t = WrittenRefs::default();
        t.set_on(true);
        t.set_keys_on(true);
        let before = t.push(entry(None)).expect("on");
        let at = Loc::from_raw(1);
        let was = t.begin_unattached(0, at);
        let inside = t.push(entry(None)).expect("on");
        let nested = t.begin_unattached(0, at);
        t.end_unattached(nested, 0, at);
        for (n, id) in [(1, before), (2, inside)] {
            t.note_pattern_node(node(n), id);
            t.note_pattern_udir(id, DeclId::new(3), DeclId::new(4));
        }
        assert!(!t.in_quiet_window());
        t.note_quiet_fill();
        assert_eq!(t.suspended_instantiations(), 0);
        assert!(t.unattached().is_empty(), "a nested region is its outer one's");
        t.end_unattached(was, 0, at);
        let empty = (0, 0);
        let rows = |hi| UnattachedRows {
            entries: (1, hi),
            token_less: empty,
            specs: empty,
            decls: empty,
            text: (at, at),
        };
        assert_eq!(t.unattached(), &[rows(2)]);
        let after = t.push(entry(None)).expect("on");
        t.note_pattern_node(node(5), after);
        assert_eq!(t.pattern_entry(node(1)), Some(before));
        assert_eq!(t.pattern_entry(node(2)), None);
        assert_eq!(t.pattern_entry(node(5)), Some(after));
        assert!(t.pattern_udir(before, DeclId::new(3)).is_some());
        assert_eq!(t.pattern_udir(inside, DeclId::new(3)), None);
        let mark = |entries| RefMark { entries, decls: 9, token_less: 0, judged_checks: 0 };
        t.truncate(mark(2));
        assert_eq!(t.unattached(), &[rows(2)]);
        t.truncate(mark(1));
        assert!(t.unattached().is_empty(), "the region's text was dropped");
    }

    #[test]
    fn has_pattern_nodes_respects_on_flag() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let w = t.push(entry(None)).expect("on");
        t.note_pattern_node(PatternNode::Expr(ExprId::new(5)), w);
        assert!(t.has_pattern_nodes());
        t.set_on(false);
        assert!(!t.has_pattern_nodes());
        t.set_on(true);
        assert!(t.has_pattern_nodes());
    }

    #[test]
    fn spec_misses_are_kept_once_and_not_when_off_or_suspended() {
        assert_eq!(size_of::<SpecMiss>(), 12);
        let m = SpecMiss {
            spec: DeclId::new(5),
            at: Loc::from_raw(40),
            frame: SpecMissFrame::DiscardedNoKey,
        };
        let mut t = WrittenRefs::default();
        t.note_spec_miss(m);
        assert!(t.spec_misses().is_empty());
        t.set_on(true);
        let was = t.set_pattern_nodes(false);
        t.note_spec_miss(m);
        assert!(t.spec_misses().is_empty());
        t.set_pattern_nodes(was);
        t.note_spec_miss(m);
        t.note_spec_miss(m);
        let n = SpecMiss {
            spec: DeclId::new(6),
            at: Loc::from_raw(40),
            frame: SpecMissFrame::KeylessFrame,
        };
        t.note_spec_miss(n);
        assert_eq!(t.spec_misses(), &[m, n]);
        // Stronger frame merges in place; weaker frame never downgrades.
        t.note_spec_miss(SpecMiss {
            spec: m.spec,
            at: m.at,
            frame: SpecMissFrame::CommittedRepeat,
        });
        assert_eq!(t.spec_misses()[0].frame, SpecMissFrame::CommittedRepeat);
        t.note_spec_miss(SpecMiss { spec: m.spec, at: m.at, frame: SpecMissFrame::Unknown });
        assert_eq!(t.spec_misses()[0].frame, SpecMissFrame::Unknown);
        t.note_spec_miss(SpecMiss { spec: m.spec, at: m.at, frame: SpecMissFrame::KeylessFrame });
        assert_eq!(t.spec_misses()[0].frame, SpecMissFrame::Unknown);
        let strong = SpecMiss { spec: m.spec, at: m.at, frame: SpecMissFrame::Instantiation };
        t.note_spec_miss(strong);
        t.note_spec_miss(SpecMiss { spec: m.spec, at: m.at, frame: SpecMissFrame::DiscardedNoKey });
        t.note_spec_miss(SpecMiss { spec: m.spec, at: m.at, frame: SpecMissFrame::Unknown });
        assert_eq!(t.spec_misses(), &[strong, n]);
        assert!(t.spec_mem().0 > 0);
    }

    #[test]
    fn forgotten_pattern_node_is_only_its_entrys() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let w = t.push(entry(None)).expect("on");
        let v = t.push(entry(None)).expect("on");
        let x = PatternNode::Expr(ExprId::new(7));
        t.note_pattern_node(x, w);
        // Another entry's forgetting leaves the node alone.
        t.forget_pattern_node(x, v);
        assert_eq!(t.pattern_entry(x), Some(w));
        t.forget_pattern_node(x, w);
        assert_eq!(t.pattern_entry(x), None);
        assert!(!t.has_pattern_nodes());
    }

    #[test]
    fn spec_rows_are_kept_once() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let w = t.push(entry(None)).expect("on");
        let a = t.push_spec(spec_row(w, 10, 20));
        let b = t.push_spec(spec_row(w, 11, 21));
        // The same resolution again (a second instantiation path).
        assert_eq!(t.push_spec(spec_row(w, 10, 20)), a);
        assert_eq!(t.spec_len(), 2);
        // Updated to equal another row: merged into it.
        assert_eq!(t.update_spec(b, |r| *r = spec_row(w, 10, 20)), a);
        assert_eq!(t.spec_len(), 1);
        assert_eq!(t.specs().count(), 1);
        assert_eq!(t.specs_naming(DeclId::new(20)).count(), 1);
        assert_eq!(t.specs_of(w).count(), 1);
        // Distinct naming classes stay distinct rows (spec/ast.md §18.9.1).
        let n1 =
            t.push_spec(SpecRef { naming_class: Some(DeclId::new(30)), ..spec_row(w, 10, 20) });
        let n2 =
            t.push_spec(SpecRef { naming_class: Some(DeclId::new(31)), ..spec_row(w, 10, 20) });
        assert_ne!(a, n1);
        assert_ne!(n1, n2);
        assert_eq!(
            t.push_spec(SpecRef { naming_class: Some(DeclId::new(30)), ..spec_row(w, 10, 20) }),
            n1
        );
        assert_eq!(t.spec_len(), 3);
    }

    #[test]
    fn spec_occurrences_follow_rekeys_and_drops() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let w = t.push(entry(None)).expect("on");
        let from = DeclId::new(10);
        let to = DeclId::new(11);
        let a = t.push_spec(spec_row(w, 10, 20));
        assert_eq!(t.specs_at(w, from).map(|(id, _)| id).collect::<Vec<_>>(), [a]);
        let b = t.push_spec(spec_row(w, 11, 21));
        t.rekey_specs_since(0, from, to);
        assert_eq!(t.specs_at(w, from).count(), 0);
        assert_eq!(t.specs_at(w, to).map(|(id, _)| id).collect::<Vec<_>>(), [a, b]);
        t.drop_specs_since(1, |spec| spec == to);
        assert_eq!(t.specs_at(w, to).map(|(id, _)| id).collect::<Vec<_>>(), [a]);
    }

    /// spec/ast.md §18.13.6: an operator token is its own pattern node,
    /// apart from the expression's (a dependent `t->m` is the node of both
    /// `->` and `m`), one per slot of a binary fold; a built-in row names
    /// nothing and is kept once, apart from an unresolved one.
    #[test]
    fn operator_nodes_and_builtin_rows() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let m = t.push(dependent()).unwrap();
        let arrow = t.push(WrittenRef { role: RefRole::Operator, ..dependent() }).unwrap();
        let second = t.push(WrittenRef { role: RefRole::Operator, ..dependent() }).unwrap();
        let x = ExprId::new(7);
        t.note_pattern_node(PatternNode::Expr(x), m);
        t.note_pattern_node(PatternNode::Oper(x, 0), arrow);
        t.note_pattern_node(PatternNode::Oper(x, 1), second);
        assert_eq!(t.pattern_entry(PatternNode::Expr(x)), Some(m));
        assert_eq!(t.pattern_entry(PatternNode::Oper(x, 0)), Some(arrow));
        assert_eq!(t.pattern_entry(PatternNode::Oper(x, 1)), Some(second));
        let builtin = SpecRef {
            entity: None,
            flags: SPEC_BUILTIN,
            how: RefLookup::Builtin,
            unkeyed: 0,
            ..spec_row(arrow, 10, 1)
        };
        let unresolved = SpecRef { flags: REF_UNRESOLVED, how: RefLookup::Unqualified, ..builtin };
        let a = t.push_spec(builtin);
        assert_eq!(t.push_spec(builtin), a);
        assert_ne!(t.push_spec(unresolved), a);
        assert_eq!(t.specs_of(arrow).count(), 2);
        assert_eq!(t.specs_of(arrow).filter(|(_, r)| r.flags & SPEC_BUILTIN != 0).count(), 1);
        // Non-dependent built-in operator entry (WP-3701): distinct flag bit
        // from `REF_UNRESOLVED` and `REF_GROUP`.
        assert_eq!(
            REF_BUILTIN
                & (REF_DEPENDENT
                    | REF_UNRESOLVED
                    | REF_MEMBER
                    | REF_REWRITTEN
                    | REF_REVERSED
                    | REF_GROUP),
            0
        );
        let bi = t
            .push(WrittenRef {
                role: RefRole::Operator,
                flags: REF_BUILTIN,
                how: RefLookup::Builtin,
                ..entry(None)
            })
            .unwrap();
        assert_eq!(t.get(bi).flags & REF_BUILTIN, REF_BUILTIN);
        assert_eq!(t.get(bi).flags & REF_UNRESOLVED, 0);
        assert_eq!(t.get(bi).how, RefLookup::Builtin);
    }

    fn el(decl: u32, found: u32) -> FoundDecl {
        FoundDecl { decl: DeclId::new(decl), found: DeclId::new(found) }
    }

    fn dependent() -> WrittenRef {
        WrittenRef { flags: REF_DEPENDENT, ..entry(None) }
    }

    /// spec/ast.md §18.12: sets are interned by content (elements, how,
    /// flags); an entry's set is read back; the entry stays 28 bytes.
    #[test]
    fn found_sets_are_interned() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let a = t.push(dependent()).unwrap();
        let b = t.push(dependent()).unwrap();
        let third = t.push(dependent()).unwrap();
        let s1 = t.intern_found(&[el(2, 2), el(3, 9)], RefLookup::Unqualified, FOUND_ADL);
        let s2 = t.intern_found(&[el(2, 2), el(3, 9)], RefLookup::Unqualified, FOUND_ADL);
        assert_eq!(s1, s2);
        let closed = t.intern_found(&[el(2, 2), el(3, 9)], RefLookup::Unqualified, 0);
        assert_ne!(s1, closed, "flags are part of the set");
        let empty = t.intern_found(&[], RefLookup::Unqualified, FOUND_ADL);
        assert_eq!(t.found_set_count(), 3);
        t.set_found(a, s1);
        t.set_found(b, empty);
        t.set_found(third, closed);
        assert_eq!(t.found_set_id(a), t.found_set_id(a));
        let set = t.found_at_definition(a).unwrap();
        assert_eq!(set.decls, &[el(2, 2), el(3, 9)]);
        assert!(set.adl() && !set.is_closed() && set.contains(DeclId::new(9)));
        // Lookup ran and found nothing: `Some(empty)`, not `None`.
        let none = t.found_at_definition(b).unwrap();
        assert!(none.is_empty() && none.adl());
        assert!(t.found_at_definition(third).unwrap().is_closed());
        let finding: Vec<_> = t.entries_finding(DeclId::new(3)).collect();
        assert_eq!(finding, [a, third]);
        assert_eq!(t.entries_finding(DeclId::new(9)).count(), 2, "the using-shadow finds too");
        assert_eq!(t.entries_finding(DeclId::new(4)).count(), 0);
        assert!(t.found_mem().0 > 0);
        assert_eq!(size_of::<WrittenRef>(), 28);
        assert_eq!(size_of::<FoundDecl>(), 8);
        assert_eq!(size_of::<FoundSetRec>(), 12);
    }

    /// A callee recorded dependent and resolved at the definition loses
    /// its set; a row set out of order stays sorted; truncation drops the
    /// rows of the entries it drops.
    #[test]
    fn found_rows_follow_their_entries() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let s = t.intern_found(&[el(2, 2)], RefLookup::Unqualified, FOUND_ADL);
        let outer = t.push(dependent()).unwrap();
        t.set_found(outer, s);
        let inner = t.push(dependent()).unwrap();
        t.set_found(inner, s);
        let x = ExprId::new(4);
        t.defer(inner, x);
        assert_eq!(t.resolve(x, DeclId::new(2), None), Some(inner));
        assert_eq!(t.found_at_definition(inner), None, "popped by resolve");
        assert_eq!(t.found_rows().len(), 1);
        // Not the last row: removed all the same.
        let later = t.push(dependent()).unwrap();
        t.set_found(later, s);
        t.set_target(outer, None, None, REF_UNRESOLVED);
        assert_eq!(t.found_at_definition(outer), None);
        assert_eq!(t.found_rows(), &[(later, s)]);
        // Out of order (a carried table's): kept sorted, replaced once.
        t.set_found(outer, s);
        t.set_found(outer, s);
        t.set_target(outer, None, None, REF_DEPENDENT);
        let ids: Vec<_> = t.found_rows().iter().map(|r| r.0).collect();
        assert_eq!(ids, [outer, later]);
        t.truncate(RefMark { entries: 2, decls: 0, token_less: 0, judged_checks: 0 });
        assert_eq!(t.found_rows(), &[(outer, s)]);
        assert_eq!(t.found_set_count(), 1, "the sets stay interned");
    }

    #[test]
    fn off_records_no_found_set() {
        let mut t = WrittenRefs::default();
        let s = t.intern_found(&[el(2, 2)], RefLookup::Unqualified, 0);
        t.set_found(WrittenRefId::from_index(0), s);
        assert!(t.found_rows().is_empty());
        let mut t = WrittenRefs::default();
        assert_eq!(t.found_mem(), (0, 0));
        // Names parsed for the table alone (§18.8) get none either.
        t.set_on(true);
        let id = t.push(dependent()).unwrap();
        let was = t.set_pattern_nodes(false);
        let s = t.intern_found(&[el(2, 2)], RefLookup::Unqualified, 0);
        t.set_found(id, s);
        t.set_pattern_nodes(was);
        assert_eq!(t.found_at_definition(id), None);
    }

    #[test]
    fn sfinae_drop_and_truncate() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let w0 = t.push(entry(None)).expect("on");
        let w1 = t.push(entry(None)).expect("on");
        t.push_spec(spec_row(w0, 10, 20));
        let mark = t.spec_mark();
        t.push_spec(spec_row(w0, 11, 21));
        t.push_spec(spec_row(w1, 12, 22));
        assert_eq!(t.spec_keys_since(mark), [DeclId::new(11), DeclId::new(12)]);
        // A failed substitution for 11 drops its rows only.
        t.drop_specs_since(mark, |k| k == DeclId::new(11));
        let left: Vec<_> = t.specs().map(|(_, r)| r.spec).collect();
        assert_eq!(left, [DeclId::new(10), DeclId::new(12)]);
        // Recorded again after the drop: a new live row.
        t.push_spec(spec_row(w0, 11, 21));
        assert_eq!(t.spec_len(), 3);
        // Rolling the main table back drops the rows of its entries.
        t.note_pattern_node(PatternNode::Expr(ExprId::new(7)), w1);
        t.note_pattern_udir(w0, DeclId::new(30), DeclId::new(31));
        t.note_pattern_udir(w1, DeclId::new(30), DeclId::new(32));
        assert_eq!(t.pattern_udir(w1, DeclId::new(30)), Some(DeclId::new(32)));
        t.truncate(RefMark { entries: 1, decls: 0, token_less: 0, judged_checks: 0 });
        assert_eq!(t.pattern_entry(PatternNode::Expr(ExprId::new(7))), None);
        assert_eq!(t.pattern_udir(w1, DeclId::new(30)), None);
        assert_eq!(t.pattern_udir(w0, DeclId::new(30)), Some(DeclId::new(31)));
        assert!(t.specs().all(|(_, r)| r.entry == w0));
        assert_eq!(t.spec_len(), 2);
    }

    #[test]
    fn token_less_selection_size_and_ops() {
        assert_eq!(size_of::<TokenLessSelection>(), 48);
        for r in TokenLessRole::ALL {
            assert_eq!(TokenLessRole::from_u8(r as u8), Some(r));
        }
        assert_eq!(TokenLessRole::from_u8(TokenLessRole::ALL.len() as u8), None);
        // Off records nothing and allocates nothing.
        let mut off = WrittenRefs::default();
        let row = TokenLessSelection {
            cause: TokenLessCause::Expr(ExprId::new(1)),
            loc: Loc::from_raw(10),
            holder: None,
            spec: None,
            entity: Some(DeclId::new(2)),
            found: None,
            udir: None,
            adl: None,
            routes: None,
            index: 0,
            role: TokenLessRole::ConvertingCtor,
            how: RefLookup::Member,
            flags: 0,
        };
        assert!(off.push_token_less(row).is_none());
        assert_eq!(off.token_less_len(), 0);
        assert_eq!(off.token_less_mem(), (0, 0));

        // On records, deduplicates, replaces cause, rolls back on truncate & SFINAE.
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let first_id = t.push_token_less(row).expect("first row");
        assert_eq!(t.push_token_less(row), Some(first_id));
        assert_eq!(t.token_less_len(), 1);
        assert!(t.has_token_less_key(
            None,
            Loc::from_raw(10),
            TokenLessRole::ConvertingCtor,
            0,
            Some(DeclId::new(2)),
        ));
        assert!(!t.has_token_less_key(
            None,
            Loc::from_raw(10),
            TokenLessRole::ConvertingCtor,
            0,
            Some(DeclId::new(99)),
        ));
        t.replace_token_less_cause(
            TokenLessCause::Expr(ExprId::new(1)),
            TokenLessCause::Expr(ExprId::new(9)),
        );
        assert_eq!(t.token_less_for(TokenLessCause::Expr(ExprId::new(1))).count(), 0);
        assert_eq!(t.token_less_for(TokenLessCause::Expr(ExprId::new(9))).count(), 1);
        let m = t.mark(0);
        let tmark = t.token_less_mark();
        let spec_row = TokenLessSelection {
            cause: TokenLessCause::Stmt(StmtId::new(3)),
            loc: Loc::from_raw(20),
            holder: None,
            spec: Some(DeclId::new(11)),
            entity: Some(DeclId::new(4)),
            found: Some(DeclId::new(5)),
            udir: None,
            adl: None,
            routes: None,
            index: 0,
            role: TokenLessRole::RangeBegin,
            how: RefLookup::Adl,
            flags: 0,
        };
        assert!(t.push_token_less(spec_row).is_some());
        assert_eq!(t.token_less_naming(DeclId::new(5)).count(), 1);
        assert_eq!(t.token_less_keys_since(tmark), vec![DeclId::new(11)]);
        t.drop_token_less_since(tmark, |d| d == DeclId::new(11));
        assert_eq!(t.token_less_len(), 1);
        assert!(t.push_token_less(spec_row).is_some());
        t.rekey_token_less_since(tmark, DeclId::new(11), DeclId::new(12));
        assert_eq!(
            t.token_less_for(TokenLessCause::Stmt(StmtId::new(3))).next().unwrap().spec,
            Some(DeclId::new(12))
        );
        t.truncate(m);
        assert_eq!(t.token_less_len(), 1);
    }

    #[test]
    fn token_less_pattern_refcounts_and_cause_index() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let base = TokenLessSelection {
            cause: TokenLessCause::Expr(ExprId::new(1)),
            loc: Loc::from_raw(10),
            holder: None,
            spec: Some(DeclId::new(5)),
            entity: Some(DeclId::new(2)),
            found: None,
            udir: None,
            adl: None,
            routes: None,
            index: 0,
            role: TokenLessRole::BuiltinConversion,
            how: RefLookup::Builtin,
            flags: 0,
        };
        let row2 = TokenLessSelection { cause: TokenLessCause::Expr(ExprId::new(2)), ..base };
        assert!(t.push_token_less(base).is_some());
        let mark_after_first = t.token_less_mark();
        assert!(t.push_token_less(row2).is_some());
        // Two live rows share the same pattern key (refcount = 2).
        assert!(t.has_token_less_key(
            Some(DeclId::new(5)),
            Loc::from_raw(10),
            TokenLessRole::BuiltinConversion,
            0,
            Some(DeclId::new(2)),
        ));
        // Replacing a cause recorded before `min_mark` is a no-op (capture floor).
        t.replace_token_less_cause_since(
            mark_after_first,
            TokenLessCause::Expr(ExprId::new(1)),
            TokenLessCause::Expr(ExprId::new(99)),
        );
        assert_eq!(t.token_less_for(TokenLessCause::Expr(ExprId::new(1))).count(), 1);
        assert_eq!(t.token_less_for(TokenLessCause::Expr(ExprId::new(99))).count(), 0);
        // Replacing row2's cause to collide with row1 marks row2 dead and decrements refcount 2->1.
        t.replace_token_less_cause_since(
            mark_after_first,
            TokenLessCause::Expr(ExprId::new(2)),
            TokenLessCause::Expr(ExprId::new(1)),
        );
        assert_eq!(t.token_less_len(), 1);
        assert!(t.has_token_less_key(
            Some(DeclId::new(5)),
            Loc::from_raw(10),
            TokenLessRole::BuiltinConversion,
            0,
            Some(DeclId::new(2)),
        ));
        // Rekeying row1 from spec 5 to spec 6 removes key(5) and adds key(6).
        t.rekey_token_less_since(0, DeclId::new(5), DeclId::new(6));
        assert!(!t.has_token_less_key(
            Some(DeclId::new(5)),
            Loc::from_raw(10),
            TokenLessRole::BuiltinConversion,
            0,
            Some(DeclId::new(2)),
        ));
        assert!(t.has_token_less_key(
            Some(DeclId::new(6)),
            Loc::from_raw(10),
            TokenLessRole::BuiltinConversion,
            0,
            Some(DeclId::new(2)),
        ));
        // Dropping row1 decrements refcount 1->0 and removes key(6) + cause index.
        t.drop_token_less_since(0, |d| d == DeclId::new(6));
        assert_eq!(t.token_less_len(), 0);
        assert!(!t.has_token_less_key(
            Some(DeclId::new(6)),
            Loc::from_raw(10),
            TokenLessRole::BuiltinConversion,
            0,
            Some(DeclId::new(2)),
        ));
        // Unrecorded cause lookup is O(1) even with many live rows in the table.
        for i in 10..210u32 {
            assert!(
                t.push_token_less(TokenLessSelection {
                    cause: TokenLessCause::Expr(ExprId::new(i)),
                    loc: Loc::from_raw(i),
                    holder: None,
                    spec: None,
                    ..base
                })
                .is_some()
            );
        }
        let before = crate::expr::search_steps().unwrap_or(0);
        for k in 0..50u32 {
            t.replace_token_less_cause(
                TokenLessCause::Expr(ExprId::new(9000 + k)),
                TokenLessCause::Expr(ExprId::new(9500 + k)),
            );
        }
        if let Some(after) = crate::expr::search_steps() {
            assert_eq!(after - before, 50, "missed replace_token_less_cause must be O(1)");
        }
    }

    #[test]
    fn reflect_operand_marks_and_truncate() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let mk = |role: RefRole| WrittenRef { role, ..entry(None) };
        let roles = [RefRole::Nns, RefRole::Member, RefRole::Type, RefRole::Expr];
        let [nns, member, ty, expr] = roles.map(|r| t.push(mk(r)).unwrap());
        // A type-id's name is marked after the names of its arguments.
        for id in [nns, expr, ty, member, ty] {
            t.set_reflect_operand(id);
        }
        t.set_reflect_operand(WrittenRefId::from_index(99));
        assert_eq!(t.reflect_operands(), &[nns, ty, expr]);
        assert!(t.is_reflect_operand(ty) && !t.is_reflect_operand(member));
        let m = t.mark(0);
        let last = t.push(mk(RefRole::Concept)).unwrap();
        t.set_reflect_operand(last);
        assert_eq!(t.reflect_operands(), &[nns, ty, expr, last]);
        t.truncate(m);
        assert_eq!(t.reflect_operands(), &[nns, ty, expr]);
    }

    #[test]
    fn dtor_companion_links_and_truncate() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let mk = |role: RefRole| WrittenRef { role, ..entry(None) };
        let nns = t.push(mk(RefRole::Nns)).unwrap();
        let mem = t.push(mk(RefRole::Member)).unwrap();
        let comp = t.push(mk(RefRole::Type)).unwrap();
        let mark_mid = t.mark(0);
        let expr_dtor = t.push(mk(RefRole::Expr)).unwrap();
        let expr_comp = t.push(mk(RefRole::Type)).unwrap();
        let pseudo = t.push(mk(RefRole::Type)).unwrap();

        t.set_dtor_companion(comp, mem);
        t.set_dtor_companion(expr_comp, expr_dtor);
        // Invalid links are ignored: wrong roles or primary >= companion.
        t.set_dtor_companion(pseudo, nns);
        t.set_dtor_companion(mem, comp);
        t.set_dtor_companion(nns, mem);

        assert_eq!(t.dtor_primary(comp), Some(mem));
        assert_eq!(t.dtor_companion(mem), Some(comp));
        assert!(t.is_dtor_companion(comp));
        assert!(!t.is_dtor_companion(mem));
        assert_eq!(t.dtor_primary(expr_comp), Some(expr_dtor));
        assert_eq!(t.dtor_companion(expr_dtor), Some(expr_comp));
        assert_eq!(t.dtor_primary(pseudo), None);
        assert!(!t.is_dtor_companion(pseudo));
        assert_eq!(t.dtor_companions(), &[(comp, mem), (expr_comp, expr_dtor)]);

        t.truncate(mark_mid);
        assert_eq!(t.dtor_primary(comp), Some(mem));
        assert_eq!(t.dtor_primary(expr_comp), None);
        assert_eq!(t.dtor_companions(), &[(comp, mem)]);
    }

    /// WP-5689: a dropped row takes its note along, so the row that gets the id
    /// next starts without one; so does a row that gets another role.
    #[test]
    fn elaborated_tag_notes_go_with_their_rows() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let name = WrittenRef { role: RefRole::Type, ..entry(None) };
        let first = t.push(name).unwrap();
        let friend = t.push(name).unwrap();
        let plain = t.push(name).unwrap();
        let kept = t.push(name).unwrap();
        for id in [first, friend, kept] {
            t.note_elaborated_tag(id);
        }
        let mark = t.mark(0);
        let dropped = t.push(name).unwrap();
        t.note_elaborated_tag(dropped);
        assert_eq!(t.elaborated_tags(), [first, friend, kept, dropped]);
        assert!(t.is_elaborated_tag(kept) && !t.is_elaborated_tag(plain));

        t.truncate(mark);
        assert_eq!(t.elaborated_tags(), [first, friend, kept]);
        assert_eq!(t.push(name), Some(dropped), "the id is given again");
        assert!(!t.is_elaborated_tag(dropped));

        t.set_role(first, RefRole::Type);
        t.set_role(friend, RefRole::Elaborated);
        assert_eq!(t.elaborated_tags(), [first, kept]);
    }

    #[test]
    fn spec_unkeyed_kind_mask_and_table_operations() {
        let mut folded = 0u8;
        for (i, &kind) in SpecUnkeyedKind::ALL.iter().enumerate() {
            assert_eq!(kind.index(), i);
            let bit = kind.bit();
            assert_eq!(bit, kind as u8);
            assert!(bit.is_power_of_two());
            assert_eq!(folded & bit, 0, "duplicate bit for {kind:?}");
            assert_eq!(bit & SPEC_UNKEYED_MASK, bit);
            folded |= bit;
        }
        assert_eq!(folded, SPEC_UNKEYED_MASK);
        assert_eq!(SPEC_UNKEYED_MASK.count_ones() as usize, SpecUnkeyedKind::ALL.len());

        let mut t = WrittenRefs::default();
        t.set_on(true);
        let w = t.push(entry(None)).expect("on");

        // Pushing each SpecUnkeyedKind onto the same row identity unions into
        // the exact SPEC_UNKEYED_MASK without leaking any outside bits.
        let mut first = None;
        for kind in SpecUnkeyedKind::ALL {
            let row = SpecRef { unkeyed: kind.bit(), ..spec_row(w, 10, 20) };
            for other in SpecUnkeyedKind::ALL {
                assert_eq!(row.was_unkeyed(other), other == kind);
            }
            let id = t.push_spec(row);
            if let Some(prev) = first {
                assert_eq!(id, prev);
            } else {
                first = Some(id);
            }
        }
        let merged = first.unwrap();
        assert_eq!(t.spec(merged).unkeyed, SPEC_UNKEYED_MASK);
        assert_eq!(t.spec(merged).unkeyed & !SPEC_UNKEYED_MASK, 0);
        for kind in SpecUnkeyedKind::ALL {
            assert!(t.spec(merged).was_unkeyed(kind));
        }

        // Merging two distinct rows via `update_spec` unions their unkeyed bits.
        let a =
            t.push_spec(SpecRef { unkeyed: SpecUnkeyedKind::Alias.bit(), ..spec_row(w, 11, 21) });
        let b = t
            .push_spec(SpecRef { unkeyed: SpecUnkeyedKind::NttpType.bit(), ..spec_row(w, 11, 22) });
        let kept = t.update_spec(b, |r| r.entity = Some(DeclId::new(21)));
        assert_eq!(kept, a);
        assert_eq!(
            t.spec(kept).unkeyed,
            SpecUnkeyedKind::Alias.bit() | SpecUnkeyedKind::NttpType.bit()
        );
        assert_eq!(t.spec(kept).unkeyed & !SPEC_UNKEYED_MASK, 0);

        // Rekeying clears unkeyed bits.
        t.rekey_specs_since(0, DeclId::new(11), DeclId::new(12));
        assert_eq!(t.spec(kept).unkeyed, 0);
        for kind in SpecUnkeyedKind::ALL {
            assert!(!t.spec(kept).was_unkeyed(kind));
        }
    }
}
