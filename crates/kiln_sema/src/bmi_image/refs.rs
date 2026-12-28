//! The written-reference table of a module unit (spec/ast.md §18.10.2,
//! spec/modules.md §11.11 "Written references"; WP-1934).
//!
//! When the unit was compiled with the table on, the last section carries
//! the entries of the names written in the unit's own sources after its
//! preamble (the importer replays the preamble, and records its names by
//! parsing them), their provenance, the per-specialization rows of the
//! unit's carried specializations and the pattern nodes of its dependent
//! entries. A declaration is a word as in a body (a record, [`LEX_TU`],
//! or `PARAM | g`). An importer that records appends the entries to its
//! own table when it builds the unit, as a replay of the unit records
//! them; its later instantiations of the unit's templates then give their
//! rows, as they do after a replay. An entry whose declaration, location,
//! qualifier or pattern node the image cannot carry fails the image (the
//! importer replays). A per-specialization row whose specialization (or
//! entity) is not a record is left out: the importer makes it again when
//! it instantiates that specialization. With the table off the section
//! is `len = 0`, and an importer that does not record skips the section
//! without decoding it. The found sets of the unit's dependent entries
//! (spec/ast.md §18.12) follow, with their elements as declaration
//! words: an element the image cannot carry fails the image. Last, the
//! declarator groups the carried shared entries name (§18.3.1, WP-3144),
//! each a list of declaration words. Then the substitution keys
//! (spec/ast.md §18.14, WP-3540): whether the unit recorded them, each
//! key with its template, arguments, parameter or deduced list, outcome,
//! rows and root (§18.14.10, WP-3541: a slot's argument list as written,
//! an expression argument as its expression), and the keys left out. A
//! key is carried whole or left out and counted: the importer then lists
//! it as a gap, since it does not make the key again.

use super::body::{PARAM, PSEUDO_DTOR_LEFT_OUT};
use super::{ArgRec, Image, LEX_TU, Locs, NONE, QRef, Rd, Res, W, Wr, Writer, bad};
use crate::Sema;
use crate::written_keys::{LateEdge, LateNode};
use kiln_ast::expr::ExprKind;
use kiln_ast::names::{DeclName, DeclNameView, OverloadedOperator};
use kiln_ast::types::{ArgView, TemplateArg, TemplateName};
use kiln_ast::written_refs::{
    AdlReach, AdlSet, AdlSetId, AssumedTemplateLookup, DeduceRegion, DeduceRegions, DeductionExtra,
    DeductionParamKind, DelegationRole, ExemptReach, ExemptReason, FOUND_INCOMPLETE_UNMAPPED,
    FOUND_INCOMPLETE_UNSEARCHED, FailReason, FoundDecl, FoundSetId, KnownDivergence,
    KnownDivergenceKind, OperSearch, OuterBoundEntry, PatternNode, PlaceIncomplete, QualLink,
    QualPath, QualStep, REF_ADL_REACH_MASK, REF_CALL_HELD, REF_DEPENDENT, REF_DEPENDENT_CALL,
    REF_DEPENDENT_TYPE_MEMBER, REF_EXTRA_MASK, REF_FOLDED_OPERAND, REF_GROUP,
    REF_PACK_INDEX_QUALIFIER, REF_REVERSED, REF_REWRITTEN, REF_WOULD_BE_DEPENDENT,
    ROUTES_AMBIGUOUS, ROUTES_COMPLETE, RefLookup, RefQualifier, RefRole, RefUdirPath, RegionPart,
    RegionSpan, RootSlot, RootTag, Route, RouteKind, RouteSetId, SEARCH_ADL, SEARCH_CONVERSIONS,
    SEARCH_FLAGS, SEARCH_MEMBER, SEARCH_MEMBER_REVERSED, SEARCH_PER_INSTANTIATION,
    SUBST_NO_ACCOUNT, SelectionPlace, SkipCommit, SkipReason, SkipStop, SkippedName, SpecMissFrame,
    SpecRef, SpecRefId, SubstAccountCommit, SubstDelegation, SubstFail, SubstKeyId, SubstKind,
    SubstOutcome, SubstRef, TID_FLAGS_MASK, TOKEN_LESS_DEPENDENT, TemplateDeclKind,
    TemplateIdContext, TemplateIdRecognition, TemplateIdRecognitionBasis, TokenLessCause,
    TokenLessId, TokenLessRole, TokenLessSelection, UdirChainId, UdirPath, Unrecorded, WrittenRef,
    WrittenRefId, search_names, search_reversible, stops_ok,
};
use kiln_ast::written_refs::{
    CallerEvent, DefOnlyObject, DefOnlyRoute, DefOnlyRoutes, DefOnlySite, DependentBaseAnswer,
    FormedType, InstReach, LookupMark, MARK_IMPORTED, ObjectClass, ObjectLookup, ObjectLookupGaps,
    ObjectLookupOutcome, ObjectSite, ObjectSiteForm,
};
use kiln_ast::{ArgListId, DeclId, ExprId, QualType, RawId as _};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, Span};

/// A qualifier word: a leading `::`.
const Q_GLOBAL: u32 = NONE - 1;
/// A qualifier word: a `decltype(...)::` or splice specifier (WP-2828).
const Q_SPEC: u32 = NONE - 2;
/// A declaration word in `refs` naming an entry in [`RefsRec::proto_params`]
/// (WP-4702). Disjoint from [`PARAM`], [`LEX_TU`] and [`NONE`].
const PROTO_PARAM: u32 = 0x1000_0000;

/// The fixed size of an entry, a row and a node (for `count`).
const ADL_SET_BYTES: usize = 7 * 4;
const ROUTE_SET_BYTES: usize = 1 + 2 * 4;
const ROUTE_NAME_BYTES: usize = 1 + 4;
const ROUTE_ITEM_BYTES: usize = 1 + 4 * 4;
const QUAL_STEP_BYTES: usize = 1 + 4;
const ENTRY_BYTES: usize = 9 * 4 + 4;
const SPEC_BYTES: usize = 8 * 4 + 3;
const UDIR_BYTES: usize = 3 * 4;
const NODE_BYTES: usize = 1 + 2 * 4;
const LEAD_BYTES: usize = 9 * 4;
const FOUND_SET_BYTES: usize = 2 + 4;
const FOUND_ROW_BYTES: usize = 2 * 4;
/// The smallest group: its count and two declarations.
const GROUP_BYTES: usize = 1 + 2 * 4;
/// The smallest key (no arguments, no deduced list, no root slot) and a
/// keyed row.
const KEY_BYTES: usize = 3 + 2 + 2 + 2 + 4 + 4 + 4 + 4 + 1 + 4 + 4 + 4 + 4 + 4;
const KEY_DIVERGED: u8 = 1;
const KEY_FAILED: u8 = 2;
/// The key carries its spelling record (spec/ast.md §18.14.13).
const KEY_SPELLING: u8 = 4;
/// The key carries what it skipped (§18.14.15).
const KEY_SKIPS: u8 = 8;
/// The key carries what its certificate leaves out (§18.14.11).
const KEY_EXEMPT: u8 = 16;
const SKIP_NAME_BYTES: usize = 4 + 4 + 1 + 2;
/// The bytes of one stop of a key.
const SKIP_STOP_BYTES: usize = 4 + 4;
const KEYS_ON: u8 = 1;
const KEYS_DIAG_SCHEMA: u8 = 2;
const DELEG_LINKED: u8 = 0x80;
const DELEG_ATTEMPT: u8 = 0x40;
const DIAG_SCHEMA_HASH: u64 = <kiln_diag::DiagId as kiln_snap::Snap>::SCHEMA_HASH;
const KEY_ROW_BYTES: usize = 7 * 4 + 2;
const REGION_SPAN_BYTES: usize = 4 + 4 + 1 + 2;
const DELEG_BYTES: usize = 1 + 4 + 4 + 4;
/// The kind byte of a miss among an instantiation's caller events
/// (WP-4987); an edge's is its delegation's kind.
const INST_EVENT_MISS: u8 = 0xFF;
/// The kind byte of a link to a nested or reused instantiation among an
/// instantiation's caller events (WP-4999).
const INST_EVENT_INST: u8 = 0xFE;
const TOKEN_LESS_BYTES: usize = 1 + 10 * 4 + 3;
const FRIEND_HEAD_REF_BYTES: usize = 4 * 4;
const SEARCH_BYTES: usize = 5 * 4;
const SEARCH_ROW_BYTES: usize = 2 * 4;
const SPEC_MISS_BYTES: usize = 2 * 4 + 1;
/// Entry or candidate key, then the smallest path (the fail-closed tag).
const REF_PATH_BYTES: usize = 4 + 1;
const PATTERN_PATH_BYTES: usize = 8 + 1;
const DECLARED_BYTES: usize = 2 * 4;
const FORMED_BYTES: usize = 2 * 4 + 1;
/// The smallest definition-only record and one of its routes.
const DEF_ONLY_BYTES: usize = 4 + 3 + 4;
const DEF_ONLY_ROUTE_BYTES: usize = 3 * 4;
/// The smallest object-class lookup site and one of its rows.
const OBJECT_SITE_BYTES: usize = 4 + 5 + 4;
const OBJECT_LOOKUP_BYTES: usize = 3 * 4 + 1;
/// `formed` kinds (spec/ast.md §18.12.10 (b), WP-5450).
const FORMED_CLASS: u8 = 0;
const FORMED_DEPENDENT: u8 = 1;
const FORMED_NO_CLASS: u8 = 2;
const FORMED_FAILED: u8 = 3;
const PROTO_PARAM_BYTES: usize = 4 * 4 + 5 + 2 + 2;
const DTOR_COMPANION_BYTES: usize = 2 * 4;
const ELABORATED_TAG_BYTES: usize = 4;
const PSEUDO_DTOR_BYTES: usize = 3 * 4;
const STMT_ORD_ROUTE_BYTES: usize = 3 * 4;
const STMT_UDIR_BYTES: usize = 3 * 4;
const STMT_ORIGIN_BYTES: usize = 2 * 4;
const KNOWN_DIVERGENCE_BYTES: usize = 1 + 2 * 4;

/// A function-prototype `ParmVar` carried for written references together with
/// its canonical text-owning declaration (spec/ast.md §18.3.2, WP-4702).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct ProtoParamRec {
    /// Lexical `ctx` (a non-prototype declaration word: record or `LEX_TU`).
    ctx: u32,
    /// Canonical text-owning declaration (a non-prototype declaration word).
    owner: u32,
    /// Parameter location offset (`NONE` when invalid).
    loc: u32,
    /// Parameter name index in `route_strings`, or `NONE` when unnamed.
    name: u32,
    /// Parameter type.
    ty: QRef,
    /// Parameter index (`ParamData::index`).
    index: u16,
    /// Parameter flags (`ParamData::flags`).
    flags: u16,
}

/// One argument-dependent set: namespace count, class count, the
/// concatenated declaration words (`namespaces || classes || enums`),
/// and per-namespace bringer end offsets and bringer declaration words
/// (WP-3885).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct AdlSetRec {
    ns: u32,
    cls: u32,
    list: Vec<u32>,
    bringer_ends: Vec<u32>,
    bringers: Vec<u32>,
    /// What the lookup found (an index into `found_sets`), or [`NONE`]
    /// (spec/ast.md §18.13.11, WP-5763).
    found: u32,
    /// The places the lookup left unsearched, declaration words (WP-6865).
    unsearched: Vec<u32>,
}

impl AdlSetRec {
    // A partial list would rule out places that were never searched.
    // Keep the mark alone if either side cannot map every place.
    fn encode_places(places: &[DeclId], word: impl FnMut(DeclId) -> Option<u32>) -> Vec<u32> {
        places.iter().copied().map(word).collect::<Option<Vec<_>>>().unwrap_or_default()
    }

    fn decode_places(&self, dec: impl FnMut(u32) -> Option<DeclId>) -> Vec<DeclId> {
        self.unsearched.iter().copied().map(dec).collect::<Option<Vec<_>>>().unwrap_or_default()
    }
}

/// The definition-only routes of one entry (spec/ast.md §18.16.9,
/// WP-5764). The namespace steps are written out: nothing here refers to
/// the pools of the proven routes.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct DefOnlyRec {
    entry: u32,
    /// Index in [`DefOnlySite::ALL`].
    site: u8,
    /// Index in [`DependentBaseAnswer::ALL`].
    base: u8,
    /// `ROUTES_COMPLETE`, `ROUTES_AMBIGUOUS`.
    flags: u8,
    /// `(found, scope, steps)` declaration words.
    routes: Vec<(u32, u32, Vec<QualStepRec>)>,
}

/// The class of an [`ObjectSiteRec`] row is one the image does not carry.
const CLASS_NOT_CARRIED: u8 = 0x80;

/// What instantiations found in the object's class for the first name of a
/// member-access qualifier (spec/ast.md §18.16.10, WP-5770).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct ObjectSiteRec {
    entry: u32,
    /// Index in [`DefOnlySite::ALL`].
    site: u8,
    /// Index in [`DependentBaseAnswer::ALL`].
    base: u8,
    replaceable: bool,
    /// Index in [`ObjectSiteForm::ALL`].
    form: u8,
    /// [`ObjectLookupGaps::bits`].
    gaps: u8,
    /// `(spec, class, entity, outcome)`: declaration words, `NONE` for no
    /// class or entity, and the index in [`ObjectLookupOutcome::ALL`], with
    /// [`CLASS_NOT_CARRIED`] for a class the image does not carry (then
    /// `NONE`).
    rows: Vec<(u32, u32, u32, u8)>,
}

/// One lookup route in a route set: `tag` (`0 = Ordinary`, `1 = AdlNamespace`,
/// `2 = AdlFriend`, `3 = Ordinary` through a directive chain, `4 = Qualified`,
/// `5 = Member`), `found` declaration word, `a` (`scope`/`ns`/`class`),
/// `b` (`udir` or `NONE`;
/// for tag 3 an index into `route_chains`, WP-3961), and the optional
/// `path` index (WP-4142).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct RouteImgRec {
    tag: u8,
    found: u32,
    a: u32,
    b: u32,
    path: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum QualStepRec {
    Udir(u32),
    Inline(u32),
    AnonRecord(u32),
}

/// One interned route set (spec/ast.md §18.16, WP-3885): `flags`
/// (`ROUTES_COMPLETE`, `ROUTES_AMBIGUOUS`), names `(kind, val)` where `kind` 0 is an
/// identifier index in `route_strings`, 1 is an `OverloadedOperator as u8`,
/// 2 is a literal-operator ud-suffix index in `route_strings`, and `routes`.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct RouteSetImgRec {
    flags: u8,
    names: Vec<(u8, u32)>,
    routes: Vec<RouteImgRec>,
}

/// A present independent using-directive path (WP-4004). Complete paths
/// carry a declaration word or an index into the shared route-chain pool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UdirPathRec {
    FailClosed,
    One(u32),
    Chain(u32),
}

impl UdirPathRec {
    fn encode(self, w: &mut Wr) {
        match self {
            Self::FailClosed => w.u8(0),
            Self::One(d) => {
                w.u8(1);
                w.u32(d);
            }
            Self::Chain(c) => {
                w.u8(2);
                w.u32(c);
            }
        }
    }

    fn decode(r: &mut Rd<'_>) -> Res<Self> {
        Ok(match r.u8()? {
            0 => Self::FailClosed,
            1 => Self::One(r.u32()?),
            2 => Self::Chain(r.u32()?),
            _ => return bad("bad written-reference directive path"),
        })
    }
}

/// One entry: `lo, hi, entity, found, enclosing, qualifier, udir, adl,
/// routes` (declaration words, the qualifier an earlier entry's index,
/// [`Q_GLOBAL`] or [`Q_SPEC`], the set an index into `sets`, the route
/// set an index into `route_sets`; [`NONE`] for none), then role, flags,
/// `extra_flags` and `how`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct EntryRec {
    words: [u32; 9],
    role: u8,
    flags: u8,
    extra_flags: u8,
    how: u8,
}

/// One per-specialization row: `entry, spec, entity, found, adl, udir,
/// naming_class, routes`, flags, `how`, unkeyed substitution kinds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct SpecRec {
    words: [u32; 8],
    flags: u8,
    how: u8,
    unkeyed: u8,
}

/// A pattern node: its entry, and a body expression or a dependent type
/// written at a location.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum NodeRec {
    Expr {
        entry: u32,
        expr: u32,
    },
    Type {
        entry: u32,
        ty: QRef,
        loc: u32,
    },
    /// A dependent using-declarator's member (`PatternNode::Decl`).
    Decl {
        entry: u32,
        decl: u32,
    },
    /// A dependent template name written as a template template
    /// argument (`PatternNode::Template`, WP-3919): its carrier type
    /// `nns::template name<>` (WP-1342) and its name's location.
    Template {
        entry: u32,
        ty: u32,
        loc: u32,
    },
    /// A dependent operator's token in a body expression
    /// (`PatternNode::Oper`, spec/ast.md §18.13.6; `head` since WP-5123).
    Oper {
        entry: u32,
        expr: u32,
        slot: u8,
        head: u32,
    },
    /// Declarator type entry of a declaration (`PatternNode::DeclType`, WP-4790).
    DeclType {
        entry: u32,
        decl: u32,
        head: u32,
    },
    /// Written type entry of an expression construct (`PatternNode::ExprType`, WP-4790).
    ExprType {
        entry: u32,
        expr: u32,
        head: u32,
    },
    /// Written operand/operator/callee row of an expression (`PatternNode::ExprRow`, WP-4790).
    ExprRow {
        entry: u32,
        expr: u32,
        head: u32,
    },
    /// Base-specifier entry of a class pattern (`PatternNode::Base`, WP-4790).
    Base {
        entry: u32,
        decl: u32,
        loc: u32,
        head: u32,
    },
    /// Mem-initializer entry of a constructor (`PatternNode::MemInit`, WP-4790).
    MemInit {
        entry: u32,
        decl: u32,
        loc: u32,
        head: u32,
    },
}

/// A recorded table: argument-dependent sets (namespace and class
/// counts, then the declaration words), entries, rows, nodes, and the
/// using-directives of the dependent entries' ordinary lookups (`entry,
/// declaration, directive`), the entries' leading `::`, `~`, specifier
/// and closing tokens and a friend specialization's `<` and `>` (`entry,
/// colon, tilde, spec, close, langle, rangle`, locations or [`NONE`];
/// WP-2326, WP-2828, WP-2820, WP-3008), the
/// found sets (`how`, flags, `decl, found` word pairs) and the dependent
/// entries' rows (`entry, set`; WP-2472), and the declarator groups of
/// the shared entries (declaration words, the first the entries'
/// `enclosing`; WP-3144).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct RefsRec {
    sets: Vec<AdlSetRec>,
    route_strings: Vec<String>,
    /// Shared directive chains for tag-3 routes and independent paths:
    /// declaration words, two or more each (spec/ast.md §18.16.4).
    route_chains: Vec<Vec<u32>>,
    route_qual_paths: Vec<Vec<QualStepRec>>,
    route_sets: Vec<RouteSetImgRec>,
    entries: Vec<EntryRec>,
    specs: Vec<SpecRec>,
    nodes: Vec<NodeRec>,
    udirs: Vec<[u32; 3]>,
    spec_ord_routes: Vec<[u32; 3]>,
    /// Entry, seven source offsets, and an optional splice namespace word.
    leads: Vec<[u32; 9]>,
    found_sets: Vec<FoundRec>,
    found_rows: Vec<[u32; 2]>,
    /// The ordinary candidates of the resolved calls and operators (`entry,
    /// found set`), then of the token-less selections (`selection, found
    /// set`), each strictly sorted (spec/ast.md §18.13.11, WP-5763).
    cand_rows: Vec<[u32; 2]>,
    token_less_cand_rows: Vec<[u32; 2]>,
    groups: Vec<Vec<u32>>,
    /// Whether the unit recorded its substitution keys completely.
    keys_on: bool,
    keys: Vec<KeyRec>,
    key_rows: Vec<KeyRowRec>,
    /// The keys left out and their rows.
    keys_left_out: [u32; 2],
    /// The unit's instantiations and cache fills in quiet windows
    /// (spec/ast.md §18.19), which the importer adds to its own.
    suspended: u32,
    /// Parsed template argument list spans `[head_loc, lo, hi]` (spec/ast.md
    /// §18.19 "Argument-list spans").
    arg_lists: Vec<[u32; 3]>,
    /// Carried parse-time region spans per written declaration (WP-4245).
    key_regions: Vec<RegionRec>,
    /// Carried explicit outer-bound records per member partial (WP-4245 D7).
    key_outer_bounds: Vec<OuterBoundRec>,
    /// The `Deduction` step identities the unit passed (§18.14.12, WP-5001),
    /// as delegation records of kind `Deduction`; one the image cannot carry
    /// is counted in `keys_left_out`.
    key_passes: Vec<DelegRec>,
    /// The regions the unit's `Deduce`-step `Failed` keys failed in, as
    /// tagged delegation records of kind `Deduction` (§18.14.12, WP-5001);
    /// one the image cannot carry is counted in `keys_left_out`.
    key_fail_regions: Vec<DelegRec>,
    /// The completed constraint checks found to select nothing without a
    /// token, and not carried as a key (spec/ast.md §18.14.4, WP-6214):
    /// those that were trivial, and those whose key is left out. Template
    /// word and arguments. The importer judges one the image cannot carry
    /// anew.
    judged_checks: Vec<(u32, Vec<ArgRec>)>,
    /// Token-less selections (spec/ast.md §18.15, WP-3706).
    token_less: Vec<TokenLessRec>,
    /// Friend template-head written-reference ranges (`[friend_rec, head_idx,
    /// start, len]`, sorted by `(friend_rec, head_idx)`; spec/ast.md §23.4,
    /// §18.10.2; WP-3782).
    friend_head_refs: Vec<[u32; 4]>,
    /// Operator search records (`op | mask << 8 | flags << 16, adl0, adl1,
    /// ne_scopes, ne_found`: `adl0`, `adl1` and `ne_found` indexes into
    /// `found_sets`, `ne_scopes` into `sets`, or [`NONE`]), then the `operator` entries'
    /// rows (`entry, record`) and the per-specialization rows' (`spec,
    /// record`, `spec` an index into `specs`), each sorted (spec/ast.md
    /// §18.13.10; WP-3849).
    search_pool: Vec<[u32; 5]>,
    search_rows: Vec<[u32; 2]>,
    spec_search_rows: Vec<[u32; 2]>,
    /// The per-specialization rows the unit could not place (`spec,
    /// loc, frame`: a declaration word, a location, and a `SpecMissFrame`
    /// discriminant; spec/ast.md §18.9.4 "Misses", WP-3919, WP-4788), in
    /// recording order.
    spec_misses: Vec<(u32, u32, u8)>,
    /// The independent paths of written entries and dependent candidates
    /// (WP-4004), by entry index or (entry, declaration word).
    ref_paths: Vec<(u32, UdirPathRec)>,
    pattern_paths: Vec<(u32, u32, UdirPathRec)>,
    /// A written declaration's entry and exact declaration record (WP-4215), by entry.
    declared: Vec<[u32; 2]>,
    /// What each class or alias template-id entry formed (`(entry, kind,
    /// decl)`: a `FORMED_*` kind and, for `FORMED_CLASS`, the class's
    /// declaration record, else `NONE`), strictly sorted by entry
    /// (spec/ast.md §18.12.10 (b), WP-5450). A class the image does not
    /// carry is written `FORMED_DEPENDENT` (fail closed).
    formed: Vec<(u32, u8, u32)>,
    /// The definition-only routes of member-access qualifier components,
    /// strictly sorted by entry (spec/ast.md §18.16.9, WP-5764).
    def_only: Vec<DefOnlyRec>,
    /// The object-class lookup sites, strictly sorted by entry
    /// (spec/ast.md §18.16.10, WP-5770).
    object_sites: Vec<ObjectSiteRec>,
    /// Carried function-prototype `ParmVar`s and their canonical text-owning
    /// declarations (spec/ast.md §18.3.2, WP-4702).
    proto_params: Vec<ProtoParamRec>,
    /// Companion destructor `Type` rows linked to their primary destructor
    /// `Member`/`Expr` rows (`[companion, primary]`, strictly sorted in both
    /// columns with `primary < companion`; spec/ast.md §18.4, WP-4721).
    dtor_companions: Vec<[u32; 2]>,
    /// The `Type` entries without a route set that name the tag of an
    /// elaborated-type-specifier, strictly sorted (spec/ast.md §18.16.1,
    /// WP-5689).
    elaborated_tags: Vec<u32>,
    /// The written qualifier and the destroyed type's name of each carried
    /// pseudo-destructor written with a qualifier (`[expr, component, name]`,
    /// strictly sorted by `expr`): `component` is an entry or [`Q_SPEC`],
    /// `name` an entry or [`NONE`] (spec/ast.md §18.11.1, WP-5579).
    pseudo_dtors: Vec<[u32; 3]>,
    /// The entries that name the operand of a `^^`, strictly ascending
    /// (spec/ast.md §18.4.1, WP-5560).
    reflect_operands: Vec<u32>,
    /// Dependent range-for ordinary lookup routes (`[stmt_word, cand_word, route_set_idx]`,
    /// sorted; spec/ast.md §18.15.2, WP-4786).
    stmt_ord_routes: Vec<[u32; 3]>,
    /// Dependent range-for definition-context candidate using-directives
    /// (`[stmt_word, cand_word, udir_word]`, sorted; spec/ast.md §18.15.2, WP-4786).
    stmt_udirs: Vec<[u32; 3]>,
    /// Still-dependent rebuilt range-for statement origins (`[rebuilt_stmt, root_stmt]`,
    /// sorted; spec/ast.md §18.15.2, WP-4786).
    stmt_pattern_origins: Vec<[u32; 2]>,
    /// Unit-level known deliberate divergences from Clang (`(kind, loc, entity)`,
    /// in recording order; spec/ast.md §18.15.6, WP-3824 / WP-4786).
    known_divergences: Vec<(u8, u32, u32)>,
    /// Selection-place to `Deduction`/`PartialMatch` key links: `(place_tag,
    /// place_idx, extra, key_idx)` with `place_tag` in `0=Written, 1=Spec,
    /// 2=TokenLess, 3=Subst, 4=SpecEntry` (`extra` is `spec` word for tag 4,
    /// 0 otherwise), strictly sorted (§18.14.12, WP-4790).
    place_attempts: Vec<(u8, u32, u32, u32)>,
    /// Carried function-template deduction-input provenance records
    /// (§18.14.12, WP-5232).
    deduction_inputs: Vec<DeductionInputRec>,
    /// Carried `PLACE_INCOMPLETE` flags: `(key_idx, reason_u8)`, strictly
    /// sorted by `key_idx` (§18.14.12, WP-4790 D2–D4).
    place_incomplete: Vec<(u32, u8)>,
    /// Carried `TemplState::extent_miss` entities (declaration words, strictly
    /// sorted; spec/ast.md §18.14.11, WP-5026).
    extent_miss: Vec<u32>,
    /// Carried `TemplState::exc_spec_miss` functions (declaration words,
    /// strictly sorted; spec/ast.md §18.14.11, WP-5033).
    exc_spec_miss: Vec<u32>,
    /// Carried `TemplState::body_miss` functions (declaration words,
    /// strictly sorted; spec/ast.md §18.14.11).
    body_miss: Vec<u32>,
    /// Carried `TemplState::selection_miss` selection bits and marks
    /// (declaration words, strictly sorted; spec/ast.md §18.14.11 rule S,
    /// WP-5142).
    selection_miss: Vec<u32>,
    /// Carried `TemplState::extent_miss` members of instantiated classes
    /// that have no declaration word of their own (a member alias template
    /// of a class instantiated in the module): `(class, pattern member)`
    /// words, strictly sorted. The importer marks the class's member
    /// instantiated from the pattern member (spec/ast.md §18.14.11).
    member_extent_miss: Vec<(u32, u32)>,
    /// The caller events of the carried instantiations (§18.9.3, WP-4987),
    /// strictly sorted by `(entity, reach)`.
    inst_caller_events: Vec<InstCallerRec>,
    /// Produced substitution keys handed on by each carried function template
    /// specialization's signature substitution (`(spec_word, key_indices)`),
    /// strictly sorted by `spec_word`, each key list non-empty and
    /// duplicate-free (§18.14.12, WP-5479).
    fn_sig_keys: Vec<(u32, Vec<u32>)>,
    /// The made-by links of template-keyed rows (§18.14.12, WP-5087):
    /// `(row_tag, row_idx, kind, unkeyed, keys)` with `row_tag` `1=Spec,
    /// 2=TokenLess`, `kind` and `unkeyed` `SpecUnkeyedKind` bits (a maker
    /// left out of the image sets `unkeyed`), `keys` strictly sorted key
    /// indices; strictly sorted by `(row_tag, row_idx)`.
    made_by: Vec<MadeByRec>,
    /// The late-charge graph's vertices the pending bits and the waiting
    /// keys reach (`TemplState::late`, spec/ast.md §18.14.11, WP-5121), in
    /// the producer's order: each has at least one edge, and a vertex edge
    /// names an earlier vertex.
    late_vertices: Vec<Vec<LateEdgeRec>>,
    /// The pending extent bits: `(tag, decl, vertex)` with `tag`
    /// `0=Extent, 1=ExcSpec, 2=Body`, strictly sorted by `(tag, decl)`.
    late_nodes: Vec<LateNodeRec>,
    /// The keys that wait on a late charge, each with its edges (at least
    /// one), in the producer's identity order.
    late_keys: Vec<LateKeyRec>,
    /// Per-written template-id recognition records (spec/ast.md §18.18), with
    /// `keys_on`.
    template_ids: Vec<TemplateIdImgRec>,
}

/// One written template-id recognition record carried in a module image
/// (spec/ast.md §18.18).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct TemplateIdImgRec {
    entry: u32,
    name_kind: u8,
    name_val: u32,
    name_lo: u32,
    name_hi: u32,
    langle: u32,
    rangle: u32,
    context: u8,
    flags: u8,
    enclosing: u32,
    basis_tag: u8,
    basis_sub: u8,
    basis_a: u32,
    basis_decls: Vec<u32>,
}

/// One edge of the late-charge graph in an image (spec/ast.md §18.14.11,
/// WP-5121): a key, or an index into `late_vertices`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum LateEdgeRec {
    Key(DelegRec),
    Vertex(u32),
}

/// One pending extent bit or selection fact in an image (spec/ast.md
/// §18.14.11, WP-5121; tag 3 is a selection fact, rule S).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct LateNodeRec {
    tag: u8,
    decl: u32,
    vertex: u32,
}

/// One key waiting on a late charge in an image (WP-5121).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct LateKeyRec {
    key: DelegRec,
    edges: Vec<LateEdgeRec>,
}

/// One template-keyed row's made-by links in an image (§18.14.12).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct MadeByRec {
    tag: u8,
    row: u32,
    kind: u8,
    unkeyed: u8,
    keys: Vec<u32>,
}

/// One event inside a carried instantiation's caller-event set
/// (spec/ast.md §18.9.3, WP-4987, WP-4999).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum InstCallerEvent {
    Miss,
    Edge(DelegRec),
    Inst { entity: u32, reach: u8 },
}

/// One carried instantiation's caller-event set (spec/ast.md §18.9.3,
/// WP-4987, WP-4999): its record word, its [`InstReach`] and its events in
/// insertion order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct InstCallerRec {
    entity: u32,
    reach: u8,
    events: Vec<InstCallerEvent>,
}

/// One carried function-template deduction-input provenance record
/// (§18.14.12, WP-5232).
#[derive(Clone, Debug, PartialEq, Eq)]
struct DeductionInputRec {
    /// Place tag: `0=Written, 1=Spec, 2=TokenLess, 3=Subst, 4=SpecEntry`.
    place_tag: u8,
    /// Place index in the corresponding table.
    place: u32,
    /// Specialization decl word for `place_tag == 4`, else `0`.
    place_extra: u32,
    /// Function template's canonical first declaration word.
    template: u32,
    /// Key index in `RefsRec::keys`, or `NONE`.
    key: u32,
    /// Formed specialization declaration word, or `NONE`.
    spec: u32,
    /// Completeness flag (`0` or `1`).
    complete: u8,
    /// Per-parameter provenance: `(DeductionParamKind as u8, operand expr words)`.
    params: Vec<(u8, Vec<u32>)>,
}

/// One token-less selection: `cause_kind` (0 = None, 1 = Expr, 2 = Stmt,
/// 3 = Decl), `words = [cause, loc, spec, entity, found, udir, adl, index, routes,
/// holder]`, `role`, `how`, `flags`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct TokenLessRec {
    cause_kind: u8,
    words: [u32; 10],
    role: u8,
    how: u8,
    flags: u8,
}

/// One substitution key (spec/ast.md §18.14.1, WP-4245): kind, outcome,
/// unaccounted count (`0xFFFF` = no account), foreign/miss counts, template
/// word, optional region declaration word (`NONE` when equal to `template`),
/// canonical arguments, the `DefaultArg` parameter word or `Deduction`
/// payload, the `PartialMatch` deduced list, row count, root slots,
/// explicit delegations, and not-reached and reach-short entry indices.
/// A failed key carries a failure point. One flag marks divergence. What the
/// key skipped and what its certificate leaves out follow (§18.14.15,
/// §18.14.11, WP-5745), each only when there is something.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct KeyRec {
    kind: u8,
    outcome: u8,
    diverged: bool,
    unaccounted: u16,
    foreign: u16,
    misses: u16,
    template: u32,
    region_decl: u32,
    args: Vec<ArgRec>,
    extra: u32,
    deduced: Option<Vec<ArgRec>>,
    rows: u32,
    root: Vec<SlotRec>,
    delegations: Vec<DelegRec>,
    not_reached: Vec<u32>,
    reach_short: Vec<u32>,
    failure: Option<FailureRec>,
    spelling: Option<SpellRec>,
    skips: Option<SkipsRec>,
    exempt: Vec<(DelegRec, u8)>,
}

/// What a key skipped (spec/ast.md §18.14.15): the names it looked up and
/// has no row for, the part of its account that stands for `names`, the
/// skipped places, and the failed requirements some stand behind (first
/// token or `NONE`, and the number).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct SkipsRec {
    unrecorded: u32,
    charged: u16,
    names: Vec<SkipNameRec>,
    stops: Vec<(u32, u32)>,
}

/// One skipped place: its entry, or `NONE` and where the operand starts
/// (`NONE` too for a place the image has no offset of), the reason, and the
/// number of its stop from 1 (0: none).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct SkipNameRec {
    entry: u32,
    at: u32,
    reason: u8,
    stop: u16,
}

/// A key's spelling record (spec/ast.md §18.14.13, WP-5118): written
/// positions, formed flag, where the rest came from, the sugared
/// converted arguments (as a root slot's, an expression argument as its
/// expression) and the root type as built. A spelling the producer cannot
/// encode is left out alone; the key is carried without it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct SpellRec {
    written: u16,
    formed: bool,
    rest: u8,
    args: Vec<ArgRec>,
    root: Option<QRef>,
    /// The image index of the first key the key's run committed (the
    /// image keys from here up to the key itself are its run's).
    run_start: u32,
    order_dependent: bool,
}

/// Failure point with image entry index, child delegation index and the
/// number of trailing not-reached entries skipped after the failure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct FailureRec {
    entry: u32,
    child: u16,
    reason: u16,
    after_failure: u32,
}

/// One explicit delegation record on a carried key (WP-4245 D1a).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct DelegRec {
    kind: u8,
    /// Whether the delegation was linked in the producer
    /// (`WrittenRefs::is_delegation_linked`), meaning the producer's stored
    /// `unaccounted` count did not charge `+1` for this edge.
    linked: bool,
    /// Whether this delegation edge has [`DelegationRole::Attempt`]
    /// (else [`DelegationRole::Produced`]; §18.14.12, WP-5479).
    attempt: bool,
    template: u32,
    args: Vec<ArgRec>,
    extra: u32,
}

/// One carried region table entry: declaration word and its spans (empty span
/// encoded as `lo = NONE, hi = NONE`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct RegionRec {
    decl: u32,
    spans: Vec<RegionSpanRec>,
}

/// One carried region span (`lo == NONE && hi == NONE` means empty span).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct RegionSpanRec {
    lo: u32,
    hi: u32,
    part: u8,
    index: u16,
}

/// One carried member partial's explicit outer-bound records (`[entry, spec]`;
/// WP-4245 D7).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct OuterBoundRec {
    decl: u32,
    entries: Vec<[u32; 2]>,
}

/// One root slot (spec/ast.md §18.14.10) by its tag: an argument list as
/// written (an expression argument as its expression, [`ArgRec::Expr`]),
/// an expression's section, a type.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum SlotRec {
    NotReached(u32),
    Failed,
    Expr(u32),
    Type(QRef),
    Args(Vec<ArgRec>),
}

/// One keyed row: `entry, entity, found, adl, udir, naming_class, routes`,
/// flags, `how`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct KeyRowRec {
    words: [u32; 7],
    flags: u8,
    how: u8,
}

/// One found set: its lookup kind, flags and `decl, found` words.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct FoundRec {
    how: u8,
    flags: u8,
    decls: Vec<[u32; 2]>,
}

/// The section as decoded.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) enum Refs {
    /// The unit was compiled with the table off (`len = 0`).
    #[default]
    Off,
    /// The importer does not record: the section was skipped.
    Skipped,
    Table(Box<RefsRec>),
}

#[derive(Default)]
struct RefMemos {
    adl: FxHashMap<AdlSetId, u32>,
    routes: FxHashMap<RouteSetId, u32>,
    strs: FxHashMap<Symbol, u32>,
    chains: FxHashMap<UdirChainId, u32>,
    qual_paths: FxHashMap<QualPath, u32>,
    found: FxHashMap<FoundSetId, u32>,
    candidates: FxHashMap<FoundSetId, u32>,
}

impl Writer<'_, '_, '_> {
    /// The word of non-parameter declaration `d`: its record or `LEX_TU`.
    fn ref_word_non_proto(&self, d: DeclId) -> Option<u32> {
        if let Some(&r) = self.recs.get(&d) {
            Some(r)
        } else if d == self.s.ast.tu {
            Some(LEX_TU)
        } else {
            None
        }
    }

    /// The word of `d`: its record, the translation unit, a parameter
    /// of a function record, or a carried prototype parameter.
    fn ref_word(&self, d: DeclId) -> Option<u32> {
        if let Some(w) = self.ref_word_non_proto(d) {
            Some(w)
        } else if let Some(&g) = self.bs.params.get(&d) {
            Some(PARAM | g)
        } else {
            self.proto_params.get(&d).map(|&i| PROTO_PARAM | i)
        }
    }

    /// Collects function-prototype `ParmVar`s belonging to this unit whose
    /// lexical context, canonical text owner, location, and type are carried,
    /// recording them in `out.proto_params` and `self.proto_params` (WP-4702).
    fn ref_proto_params(&mut self, memos: &mut RefMemos, out: &mut RefsRec) {
        let pairs: Vec<(DeclId, DeclId)> =
            self.s.ast.written_refs.prototype_param_owners().to_vec();
        for (param, owner) in pairs {
            let n = *self.s.ast.decls.get(param);
            let loc_raw = n.loc();
            if loc_raw.is_valid() && self.ref_in_preamble(loc_raw) {
                continue;
            }
            let Some(ctx_id) = n.ctx() else { continue };
            let Some(ctx) = self.ref_word_non_proto(ctx_id) else { continue };
            let Some(owner_w) = self.ref_word_non_proto(owner) else { continue };
            let Ok(loc) = self.ref_loc(loc_raw) else { continue };
            let Some(pd) = self.s.ast.decls.param(param).copied() else { continue };
            let Ok(ty) = self.qref(n.ty().unwrap_or(QualType::ERROR)) else { continue };
            let name = match n.name().as_ident() {
                Some(sym) => self.ref_route_str(sym, memos, out),
                None => NONE,
            };
            let idx = out.proto_params.len() as u32;
            out.proto_params.push(ProtoParamRec {
                ctx,
                owner: owner_w,
                loc,
                name,
                ty,
                index: pd.index,
                flags: pd.flags,
            });
            self.proto_params.insert(param, idx);
        }
    }

    fn ref_opt(&self, d: Option<DeclId>) -> Option<u32> {
        d.map_or(Some(NONE), |d| self.ref_word(d))
    }

    /// The word of `d` for a substitution key or a per-specialization row:
    /// already carried, or a carryable implicit specialization /
    /// specialization member emitted on demand (WP-5006). A declaration
    /// refused once is not tried again.
    fn ref_key_word(&mut self, d: DeclId) -> Option<u32> {
        if let Some(w) = self.ref_word(d) {
            return Some(w);
        }
        if self.key_word_fails.contains(&d) {
            return None;
        }
        if let Ok(Some(r)) = self.spec_rec(d) {
            return Some(r);
        }
        if let Ok(Some(r)) = self.member_rec(d) {
            return Some(r);
        }
        let _ = self.key_word_fails.insert(d);
        None
    }

    /// Whether the importer builds specialization `spec` while it reads the
    /// records and so takes its per-specialization rows from the image: a
    /// complete class specialization. It makes the rows of the others again
    /// itself, as it instantiates a function's body or a variable's
    /// initializer after the unit's written references are in.
    fn rows_from_image(&self, spec: DeclId) -> bool {
        self.recs.get(&spec).is_some_and(|&r| {
            matches!(
                self.img.decls.get(r as usize).map(|d| &d.payload),
                Some(super::Payload::Spec { complete: true, .. })
            )
        })
    }

    fn ref_key_opt(&mut self, d: Option<DeclId>) -> Option<u32> {
        d.map_or(Some(NONE), |d| self.ref_key_word(d))
    }

    /// The word of set `s`, interned in `out`.
    fn ref_set(&self, s: AdlSetId, memos: &mut RefMemos, out: &mut RefsRec) -> Option<u32> {
        if let Some(&i) = memos.adl.get(&s) {
            return Some(i);
        }
        let set = self.s.ast.written_refs.adl_set_of(s);
        let all = set.namespaces().iter().chain(set.classes()).chain(set.enums());
        let list = all.map(|&d| self.ref_word(d)).collect::<Option<Vec<u32>>>()?;
        let bringer_ends = set.bringer_ends_raw().to_vec();
        let bringers =
            set.bringers_raw().iter().map(|&d| self.ref_word(d)).collect::<Option<Vec<u32>>>()?;
        let found = set.found().map_or(NONE, |f| self.ref_candidates(f, memos, out));
        let unsearched = AdlSetRec::encode_places(set.unsearched(), |d| self.ref_word(d));
        let i = out.sets.len() as u32;
        out.sets.push(AdlSetRec {
            ns: set.namespaces().len() as u32,
            cls: set.classes().len() as u32,
            list,
            bringer_ends,
            bringers,
            found,
            unsearched,
        });
        memos.adl.insert(s, i);
        Some(i)
    }

    /// The index of the candidate set `s` in `out` (spec/ast.md §18.13.11).
    /// A candidate the image does not carry is left out, and the set then
    /// says so ([`FOUND_INCOMPLETE_UNMAPPED`]).
    fn ref_candidates(&self, s: FoundSetId, memos: &mut RefMemos, out: &mut RefsRec) -> u32 {
        if let Some(i) = self.ref_found_set(s, memos, out) {
            return i;
        }
        if let Some(&i) = memos.candidates.get(&s) {
            return i;
        }
        let f = self.s.ast.written_refs.found_set(s);
        let word = |e: &FoundDecl| {
            let d = self.ref_word(e.decl)?;
            // A using-shadow the image does not carry: its target is the
            // candidate.
            Some([d, if e.found == e.decl { d } else { self.ref_word(e.found).unwrap_or(d) }])
        };
        let decls: Vec<[u32; 2]> = f.decls.iter().filter_map(word).collect();
        let lost = decls.len() != f.decls.len();
        let flags = f.flags | if lost { FOUND_INCOMPLETE_UNMAPPED } else { 0 };
        let i = out.found_sets.len() as u32;
        out.found_sets.push(FoundRec { how: f.how as u8, flags, decls });
        memos.candidates.insert(s, i);
        i
    }

    /// The ordinary candidates of the section's calls, operators and
    /// token-less selections, by `map` and `tl_map`.
    fn ref_ordinary_candidates(
        &self,
        map: &[u32],
        tl_map: &FxHashMap<TokenLessId, u32>,
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) {
        let t = &self.s.ast.written_refs;
        for &(id, s) in t.ordinary_candidate_rows() {
            if map[id.index()] != NONE {
                let set = self.ref_candidates(s, memos, out);
                out.cand_rows.push([map[id.index()], set]);
            }
        }
        for &(id, s) in t.token_less_ordinary_candidate_rows() {
            if let Some(&row) = tl_map.get(&id) {
                let set = self.ref_candidates(s, memos, out);
                out.token_less_cand_rows.push([row, set]);
            }
        }
        // In the order of the rows a reader appends each; in another it
        // would insert it at its place, which gives the same table.
        out.token_less_cand_rows.sort_unstable();
    }

    /// Like [`Self::ref_set`], emitting carryable specialization/member records
    /// on demand for substitution-key rows.
    fn ref_key_set(&mut self, s: AdlSetId, memos: &mut RefMemos, out: &mut RefsRec) -> Option<u32> {
        if let Some(&i) = memos.adl.get(&s) {
            return Some(i);
        }
        let set = self.s.ast.written_refs.adl_set_of(s);
        let ns = set.namespaces().len() as u32;
        let cls = set.classes().len() as u32;
        let all: Vec<DeclId> =
            set.namespaces().iter().chain(set.classes()).chain(set.enums()).copied().collect();
        let bringer_ends = set.bringer_ends_raw().to_vec();
        let bringer_ids: Vec<DeclId> = set.bringers_raw().to_vec();
        let found = set.found();
        let places = set.unsearched().to_vec();
        let list = all.into_iter().map(|d| self.ref_key_word(d)).collect::<Option<Vec<u32>>>()?;
        let bringers =
            bringer_ids.into_iter().map(|d| self.ref_key_word(d)).collect::<Option<Vec<u32>>>()?;
        let found = found.map_or(NONE, |f| self.ref_candidates(f, memos, out));
        let unsearched = AdlSetRec::encode_places(&places, |d| self.ref_key_word(d));
        let i = out.sets.len() as u32;
        out.sets.push(AdlSetRec { ns, cls, list, bringer_ends, bringers, found, unsearched });
        memos.adl.insert(s, i);
        Some(i)
    }

    fn ref_route_str(&self, sym: Symbol, memos: &mut RefMemos, out: &mut RefsRec) -> u32 {
        if let Some(&i) = memos.strs.get(&sym) {
            return i;
        }
        let i = out.route_strings.len() as u32;
        out.route_strings.push(self.s.ast.symbols().as_str(sym).to_owned());
        memos.strs.insert(sym, i);
        i
    }

    fn ref_udir_chain(
        &self,
        c: UdirChainId,
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) -> Option<u32> {
        if let Some(&i) = memos.chains.get(&c) {
            return Some(i);
        }
        let words = self
            .s
            .ast
            .written_refs
            .udir_chain(c)
            .iter()
            .map(|&d| self.ref_word(d))
            .collect::<Option<Vec<_>>>()?;
        let i = out.route_chains.len() as u32;
        out.route_chains.push(words);
        memos.chains.insert(c, i);
        Some(i)
    }

    fn ref_udir_path(
        &self,
        path: RefUdirPath,
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) -> Option<UdirPathRec> {
        Some(match path {
            RefUdirPath::Absent => return None,
            RefUdirPath::FailClosed => UdirPathRec::FailClosed,
            RefUdirPath::Complete(UdirPath::One(d)) => UdirPathRec::One(self.ref_word(d)?),
            RefUdirPath::Complete(UdirPath::Chain(c)) => {
                UdirPathRec::Chain(self.ref_udir_chain(c, memos, out)?)
            }
        })
    }

    fn ref_qual_step(&self, step: QualStep) -> Option<QualStepRec> {
        match step {
            QualStep::Udir(d) => self.ref_word(d).map(QualStepRec::Udir),
            QualStep::Inline(d) => self.ref_word(d).map(QualStepRec::Inline),
            QualStep::AnonRecord(d) => self.ref_word(d).map(QualStepRec::AnonRecord),
        }
    }

    /// The definition-only routes of `entry`, incomplete when the image
    /// does not carry a declaration they name: they are no evidence that
    /// would be worth refusing the image for.
    fn ref_def_only(&self, entry: u32, set: &DefOnlyRoutes) -> DefOnlyRec {
        let routes: Option<Vec<_>> = set
            .routes
            .iter()
            .map(|r| {
                let steps = r.steps.iter().map(|&step| self.ref_qual_step(step));
                Some((
                    self.ref_word(r.found)?,
                    self.ref_word(r.scope)?,
                    steps.collect::<Option<_>>()?,
                ))
            })
            .collect();
        let (site, base) = (set.site as u8, set.object_dependent_base as u8);
        match routes {
            Some(routes) if set.complete => {
                let flags = ROUTES_COMPLETE | if set.ambiguous { ROUTES_AMBIGUOUS } else { 0 };
                DefOnlyRec { entry, site, base, flags, routes }
            }
            _ => DefOnlyRec { entry, site, base, flags: 0, routes: Vec::new() },
        }
    }

    /// The object-class lookup sites of the carried entries. A row that
    /// names a declaration the image does not carry becomes a gap of its
    /// site.
    fn ref_object_sites(&self, map: &[u32], out: &mut RefsRec) {
        for (id, site) in self.s.ast.written_refs.object_sites() {
            let entry = map[id.index()];
            if entry == NONE {
                continue;
            }
            let mut gaps = site.gaps().bits();
            let mut rows = Vec::with_capacity(site.rows().len());
            for r in site.rows() {
                let (class, lost) = match r.class {
                    ObjectClass::Known(d) => match self.ref_word(d) {
                        Some(class) => (class, 0),
                        None => (NONE, CLASS_NOT_CARRIED),
                    },
                    ObjectClass::NoClass => (NONE, 0),
                    ObjectClass::NotCarried => (NONE, CLASS_NOT_CARRIED),
                };
                let entity = r.entity.map_or(Some(NONE), |d| self.ref_word(d));
                match (self.ref_word(r.spec), entity) {
                    (Some(spec), Some(entity)) => {
                        rows.push((spec, class, entity, r.outcome as u8 | lost));
                    }
                    _ => gaps |= ObjectLookupGaps::NOT_CARRIED.bits(),
                }
            }
            out.object_sites.push(ObjectSiteRec {
                entry,
                site: site.site as u8,
                base: site.object_dependent_base as u8,
                replaceable: site.replaceable,
                form: site.form as u8,
                gaps,
                rows,
            });
        }
        out.object_sites.sort_unstable_by_key(|s| s.entry);
    }

    fn ref_qual_path(
        &self,
        path: QualPath,
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) -> Option<u32> {
        if path == QualPath::EMPTY {
            return Some(NONE);
        }
        if let Some(&i) = memos.qual_paths.get(&path) {
            return Some(i);
        }
        let steps = self
            .s
            .ast
            .written_refs
            .qual_path_steps(path)
            .iter()
            .map(|&step| self.ref_qual_step(step))
            .collect::<Option<Vec<_>>>()?;
        let i = out.route_qual_paths.len() as u32;
        out.route_qual_paths.push(steps);
        memos.qual_paths.insert(path, i);
        Some(i)
    }

    /// The word of route set `s`, interned in `out`.
    fn ref_route_set(&self, s: RouteSetId, memos: &mut RefMemos, out: &mut RefsRec) -> Option<u32> {
        if let Some(&i) = memos.routes.get(&s) {
            return Some(i);
        }
        let t = &self.s.ast.written_refs;
        let flags = t.route_flags_of(s);
        let mut names = Vec::with_capacity(t.lookup_names_of(s).len());
        for &dn in t.lookup_names_of(s) {
            let pair = match self.s.ast.names.view(dn) {
                DeclNameView::Identifier(sym) => (0u8, self.ref_route_str(sym, memos, out)),
                DeclNameView::Operator(op) => (1u8, u32::from(op as u8)),
                DeclNameView::LiteralOperator(sym) => (2u8, self.ref_route_str(sym, memos, out)),
                _ => return None,
            };
            names.push(pair);
        }
        let mut routes = Vec::with_capacity(t.routes_of(s).len());
        for r in t.routes_of(s) {
            let found = self.ref_word(r.found)?;
            let item = match r.kind {
                RouteKind::Ordinary { scope, udir, path } => {
                    let (tag, b) = match udir {
                        None => (0, NONE),
                        Some(UdirPath::One(d)) => (0, self.ref_word(d)?),
                        Some(UdirPath::Chain(c)) => (3, self.ref_udir_chain(c, memos, out)?),
                    };
                    RouteImgRec {
                        tag,
                        found,
                        a: self.ref_word(scope)?,
                        b,
                        path: self.ref_qual_path(path, memos, out)?,
                    }
                }
                RouteKind::Qualified { ns, path } => RouteImgRec {
                    tag: 4,
                    found,
                    a: self.ref_word(ns)?,
                    b: NONE,
                    path: self.ref_qual_path(path, memos, out)?,
                },
                RouteKind::AdlNamespace { ns } => {
                    RouteImgRec { tag: 1, found, a: self.ref_word(ns)?, b: NONE, path: NONE }
                }
                RouteKind::AdlFriend { class } => {
                    RouteImgRec { tag: 2, found, a: self.ref_word(class)?, b: NONE, path: NONE }
                }
                RouteKind::Member { class } => {
                    RouteImgRec { tag: 5, found, a: self.ref_word(class)?, b: NONE, path: NONE }
                }
            };
            routes.push(item);
        }
        let i = out.route_sets.len() as u32;
        out.route_sets.push(RouteSetImgRec { flags, names, routes });
        memos.routes.insert(s, i);
        Some(i)
    }

    /// Like [`Self::ref_route_set`], emitting carryable specialization/member
    /// records on demand for substitution-key rows.
    fn ref_key_route_set(
        &mut self,
        s: RouteSetId,
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) -> Option<u32> {
        if let Some(&i) = memos.routes.get(&s) {
            return Some(i);
        }
        let sema = self.s;
        let t = &sema.ast.written_refs;
        let flags = t.route_flags_of(s);
        let mut names = Vec::with_capacity(t.lookup_names_of(s).len());
        for &dn in t.lookup_names_of(s) {
            let pair = match sema.ast.names.view(dn) {
                DeclNameView::Identifier(sym) => (0u8, self.ref_route_str(sym, memos, out)),
                DeclNameView::Operator(op) => (1u8, u32::from(op as u8)),
                DeclNameView::LiteralOperator(sym) => (2u8, self.ref_route_str(sym, memos, out)),
                _ => return None,
            };
            names.push(pair);
        }
        let raw_routes: Vec<Route> = t.routes_of(s).to_vec();
        let mut routes = Vec::with_capacity(raw_routes.len());
        for r in raw_routes {
            let found = self.ref_key_word(r.found)?;
            let item = match r.kind {
                RouteKind::Ordinary { scope, udir, path } => {
                    let (tag, b) = match udir {
                        None => (0, NONE),
                        Some(UdirPath::One(d)) => (0, self.ref_word(d)?),
                        Some(UdirPath::Chain(c)) => (3, self.ref_udir_chain(c, memos, out)?),
                    };
                    RouteImgRec {
                        tag,
                        found,
                        a: self.ref_key_word(scope)?,
                        b,
                        path: self.ref_qual_path(path, memos, out)?,
                    }
                }
                RouteKind::Qualified { ns, path } => RouteImgRec {
                    tag: 4,
                    found,
                    a: self.ref_word(ns)?,
                    b: NONE,
                    path: self.ref_qual_path(path, memos, out)?,
                },
                RouteKind::AdlNamespace { ns } => {
                    RouteImgRec { tag: 1, found, a: self.ref_word(ns)?, b: NONE, path: NONE }
                }
                RouteKind::AdlFriend { class } => {
                    RouteImgRec { tag: 2, found, a: self.ref_key_word(class)?, b: NONE, path: NONE }
                }
                RouteKind::Member { class } => {
                    RouteImgRec { tag: 5, found, a: self.ref_key_word(class)?, b: NONE, path: NONE }
                }
            };
            routes.push(item);
        }
        let i = out.route_sets.len() as u32;
        out.route_sets.push(RouteSetImgRec { flags, names, routes });
        memos.routes.insert(s, i);
        Some(i)
    }

    /// Whether the importer records the name at `l` itself, replaying the
    /// preamble (entered before its end, or from an import's buffers).
    fn ref_in_preamble(&self, l: Loc) -> bool {
        self.img.preamble != NONE
            && super::locs::main_pos(self.s.diags.sm(), self.main, l)
                .is_none_or(|p| p < self.img.preamble)
    }

    fn ref_loc(&self, l: Loc) -> W<u32> {
        if l.is_valid() { self.loc(l) } else { Ok(NONE) }
    }

    /// The `formed` row of `entry`: a class the image does not carry as a
    /// record is written dependent (fail closed).
    fn formed_rec(&self, entry: u32, f: FormedType) -> (u32, u8, u32) {
        match f {
            FormedType::Class(d) => match self.recs.get(&d) {
                Some(&decl) => (entry, FORMED_CLASS, decl),
                None => (entry, FORMED_DEPENDENT, NONE),
            },
            FormedType::Dependent => (entry, FORMED_DEPENDENT, NONE),
            FormedType::NoClass => (entry, FORMED_NO_CLASS, NONE),
            FormedType::Failed => (entry, FORMED_FAILED, NONE),
        }
    }

    /// The template argument lists, cut to the entries the section has.
    fn ref_arg_lists(&self, map: &[u32], out: &mut RefsRec) {
        for &(head, lo, hi) in self.s.ast.written_refs.arg_lists() {
            let mut img_lo = NONE;
            let mut img_hi = 0u32;
            for &mapped in &map[lo as usize..hi as usize] {
                if mapped != NONE {
                    if img_lo == NONE {
                        img_lo = mapped;
                    }
                    img_hi = mapped + 1;
                }
            }
            if img_lo != NONE && img_lo < img_hi {
                let h = self.ref_loc(head).unwrap_or(NONE);
                out.arg_lists.push([h, img_lo, img_hi]);
            }
        }
    }

    /// The section (after every other: its declarations are records
    /// already written, its expressions those of bodies already walked).
    #[allow(clippy::too_many_lines, reason = "one step per list of the section, in order")]
    pub(super) fn refs_section(&mut self) -> W<()> {
        const UNCARRIED: &str = "a written name of a declaration the image does not carry";
        if !self.s.ast.written_refs.is_on() {
            return Ok(());
        }
        if self.s.ast.written_refs.unrecorded().iter().any(|u| !u.keys_only()) {
            return Err("a written-reference table with unrecorded sources");
        }
        let mut out = RefsRec::default();
        let mut memos = RefMemos::default();
        self.proto_params.clear();
        self.ref_proto_params(&mut memos, &mut out);
        let t = &self.s.ast.written_refs;
        // Per entry of the unit's table, its index in the section, or
        // `NONE` for one the importer records replaying the preamble.
        let mut map = vec![NONE; t.len()];
        for (id, r) in t.iter() {
            if self.ref_in_preamble(r.range.lo) {
                continue;
            }
            let qual = match r.qualifier.link() {
                QualLink::None => NONE,
                QualLink::Global => Q_GLOBAL,
                QualLink::Specifier => Q_SPEC,
                QualLink::Entry(q) => match map[q.index()] {
                    NONE => return Err("a written name qualified by a name of the preamble"),
                    w => w,
                },
            };
            let adl = match t.adl_set_id(id) {
                Some(s) => self.ref_set(s, &mut memos, &mut out).ok_or(UNCARRIED)?,
                None => NONE,
            };
            let routes = match t.route_set_id(id) {
                Some(s) => self.ref_route_set(s, &mut memos, &mut out).ok_or(UNCARRIED)?,
                None => NONE,
            };
            let words = [
                self.ref_loc(r.range.lo)?,
                self.ref_loc(r.range.hi)?,
                self.ref_opt(r.entity).ok_or(UNCARRIED)?,
                self.ref_opt(r.found).ok_or(UNCARRIED)?,
                self.ref_opt(r.enclosing).ok_or(UNCARRIED)?,
                qual,
                self.ref_opt(t.using_directive(id)).ok_or(UNCARRIED)?,
                adl,
                routes,
            ];
            let entry = out.entries.len() as u32;
            map[id.index()] = entry;
            if let Some(d) = t.declared(id) {
                let decl = self.recs.get(&d).copied().ok_or(UNCARRIED)?;
                out.declared.push([entry, decl]);
            }
            out.formed.extend(t.formed(id).map(|f| self.formed_rec(entry, f)));
            out.def_only.extend(t.def_only_routes(id).map(|set| self.ref_def_only(entry, set)));
            out.entries.push(EntryRec {
                words,
                role: r.role as u8,
                flags: r.flags,
                extra_flags: r.extra_flags,
                how: r.how as u8,
            });
        }
        // Carry substitution keys before `ref_specs` so specialization and
        // member records emitted on demand for carried keys (e.g. a member
        // typedef of an implicitly instantiated class used by an alias NTTP
        // type, WP-5006) are already in `self.recs` when `ref_specs` runs.
        let key_map = self.ref_keys(&map, &mut memos, &mut out);
        let spec_map = self.ref_specs(&map, &mut memos, &mut out)?;
        self.ref_object_sites(&map, &mut out);
        self.ref_nodes(&map, &mut memos, &mut out)?;
        self.ref_paths(&map, &mut memos, &mut out)?;
        self.ref_found(&map, &mut memos, &mut out)?;
        self.ref_groups(&mut out)?;
        self.ref_leads(&map, &mut out)?;
        self.ref_dtor_companions(&map, &mut out)?;
        let elaborated = t.elaborated_tags().iter().map(|id| map[id.index()]);
        out.elaborated_tags = elaborated.filter(|&entry| entry != NONE).collect();
        self.ref_pseudo_dtors(&map, &mut out)?;
        out.reflect_operands
            .extend(t.reflect_operands().iter().map(|id| map[id.index()]).filter(|&id| id != NONE));
        self.ref_arg_lists(&map, &mut out);
        self.ref_inst_caller_events(&mut out);
        let tl_map = self.ref_token_less(&mut memos, &mut out)?;
        self.ref_ordinary_candidates(&map, &tl_map, &mut memos, &mut out);
        self.ref_place_attempts(&map, &spec_map, &tl_map, &key_map, &mut out);
        self.ref_fn_sig_keys(&key_map, &mut out);
        self.ref_late(&mut out);
        self.ref_friend_heads(&map, &mut out)?;
        self.ref_search(&map, &spec_map, &mut memos, &mut out)?;
        self.img.refs = Refs::Table(Box::new(out));
        Ok(())
    }

    /// The companion destructor `Type` rows and their primary rows
    /// (spec/ast.md §18.4).
    fn ref_dtor_companions(&self, map: &[u32], out: &mut RefsRec) -> W<()> {
        for &(companion, primary) in self.s.ast.written_refs.dtor_companions() {
            match (map[companion.index()], map[primary.index()]) {
                (NONE, NONE) => {}
                (c, p) if c != NONE && p != NONE => out.dtor_companions.push([c, p]),
                _ => return Err("a written destructor companion crossing the preamble boundary"),
            }
        }
        Ok(())
    }

    /// The written qualifiers of the pseudo-destructors of the image's
    /// bodies (spec/ast.md §18.11.1). One the image does not have, outside
    /// the preamble the importer replays, fails the image, wherever it is
    /// written: a type or another written form the image goes on without
    /// (an array bound, a specialization's arguments), or a body it leaves
    /// out. No place is excused, because what a body holds can reach the
    /// importer another way: in a deduced return type, or in the arguments
    /// of a specialization first named there. One in a type's expression
    /// has failed the image already if the walk came to it
    /// ([`super::body::BodyState::pseudo_dtor_refused`]).
    fn ref_pseudo_dtors(&self, map: &[u32], out: &mut RefsRec) -> W<()> {
        const PREAMBLE: &str = "a pseudo-destructor qualified by a name of the preamble";
        let entry = |id: WrittenRefId| match map[id.index()] {
            NONE => Err(PREAMBLE),
            w => Ok(w),
        };
        // The expression as written is the first at its location: one an
        // instantiation made from it comes later, and shares its fate.
        let mut written: FxHashSet<Loc> = FxHashSet::default();
        for &(e, l) in self.s.ast.written_refs.pseudo_dtor_links() {
            let at = self.s.ast.exprs.get(e).loc();
            let first = written.insert(at);
            let Ok(expr) = self.expr_word(e) else {
                if first && !self.ref_in_preamble(at) {
                    return Err(PSEUDO_DTOR_LEFT_OUT);
                }
                continue;
            };
            let component = match l.qualifier.link() {
                QualLink::Entry(q) => entry(q)?,
                _ => Q_SPEC,
            };
            let name = l.name.map_or(Ok(NONE), entry)?;
            out.pseudo_dtors.push([expr, component, name]);
        }
        out.pseudo_dtors.sort_unstable();
        Ok(())
    }

    /// The per-specialization rows of the carried specializations.
    ///
    /// The importer takes the rows of a specialization it builds from the
    /// records from the image ([`Self::rows_from_image`]), so such a row is
    /// not dropped for a declaration it names that no record names yet (a
    /// member of another implicit specialization): those are emitted on
    /// demand, as for substitution keys. A worklist visits each such
    /// specialization once, and one emitted for a row joins it, so its own
    /// rows are carried in turn. A row the image still cannot carry becomes a
    /// miss of the specialization.
    fn ref_specs(
        &mut self,
        map: &[u32],
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) -> W<FxHashMap<SpecRefId, u32>> {
        let s = self.s;
        let t = &s.ast.written_refs;
        let rows: Vec<(SpecRefId, SpecRef)> =
            t.specs().filter(|(_, r)| map[r.entry.index()] != NONE).map(|(i, r)| (i, *r)).collect();
        let mut by_spec: FxHashMap<DeclId, Vec<usize>> = FxHashMap::default();
        let mut queue: Vec<DeclId> = Vec::new();
        for (i, (_, r)) in rows.iter().enumerate() {
            by_spec
                .entry(r.spec)
                .or_insert_with(|| {
                    queue.push(r.spec);
                    Vec::new()
                })
                .push(i);
        }
        queue.retain(|&d| self.rows_from_image(d));
        let mut emitted = self.complete_specs.len();
        let mut visited: FxHashSet<DeclId> = FxHashSet::default();
        let mut next = 0;
        while next < queue.len() {
            let d = queue[next];
            next += 1;
            if !visited.insert(d) {
                continue;
            }
            for &i in by_spec.get(&d).map_or(&[][..], Vec::as_slice) {
                let r = rows[i].1;
                let _ = self.ref_key_opt(r.entity);
                let _ = self.ref_key_opt(r.found);
                let _ = self.ref_key_opt(r.naming_class);
                if let Some(a) = r.adl {
                    let _ = self.ref_key_set(a, memos, out);
                }
                if let Some(rs) = r.routes {
                    let _ = self.ref_key_route_set(rs, memos, out);
                }
            }
            // The complete specializations those emitted (`spec_rec`).
            while let Some(&(e, _)) = self.complete_specs.get(emitted) {
                emitted += 1;
                if by_spec.contains_key(&e) && !visited.contains(&e) {
                    queue.push(e);
                }
            }
        }
        let mut spec_map: FxHashMap<SpecRefId, u32> = FxHashMap::default();
        for (sid, r) in rows {
            // A specialization the image does not carry: the importer
            // makes its rows again when it instantiates it.
            let Some(spec) = self.ref_word(r.spec) else { continue };
            let words = (|| {
                let adl = match r.adl {
                    Some(a) => self.ref_set(a, memos, out)?,
                    None => NONE,
                };
                let routes = match r.routes {
                    Some(rs) => self.ref_route_set(rs, memos, out)?,
                    None => NONE,
                };
                Some([
                    map[r.entry.index()],
                    spec,
                    self.ref_opt(r.entity)?,
                    self.ref_opt(r.found)?,
                    adl,
                    self.ref_opt(r.udir)?,
                    self.ref_opt(r.naming_class)?,
                    routes,
                ])
            })();
            if let Some(words) = words {
                spec_map.insert(sid, out.specs.len() as u32);
                out.specs.push(SpecRec {
                    words,
                    flags: r.flags,
                    how: r.how as u8,
                    unkeyed: r.unkeyed,
                });
            } else if self.rows_from_image(r.spec) {
                // The importer will not make this row again: a miss
                // accounts for the name (spec/ast.md §18.9.4).
                let at = self.ref_loc(t.get(r.entry).range.lo)?;
                out.spec_misses.push((spec, at, SpecMissFrame::Instantiation as u8));
            }
            // Otherwise the importer makes the row again when it
            // instantiates the function's body or the variable's
            // initializer.
        }
        // A miss of a specialization the image does not carry is left
        // out: the importer makes its rows again when it instantiates it.
        for m in t.spec_misses() {
            if let Some(spec) = self.ref_word(m.spec) {
                out.spec_misses.push((spec, self.ref_loc(m.at)?, m.frame as u8));
            }
        }
        Ok(spec_map)
    }

    fn ref_paths(&self, map: &[u32], memos: &mut RefMemos, out: &mut RefsRec) -> W<()> {
        const UNCARRIED: &str = "a written-reference directive path the image does not carry";
        let refs = &self.s.ast.written_refs;
        for (id, _) in refs.iter() {
            let entry = map[id.index()];
            let path = refs.ref_udir_path_status(id);
            if entry != NONE && path != RefUdirPath::Absent {
                let path = self.ref_udir_path(path, memos, out).ok_or(UNCARRIED)?;
                out.ref_paths.push((entry, path));
            }
        }
        let mut candidates = Vec::new();
        for ((id, d), path) in refs.pattern_udir_paths() {
            let entry = map[id.index()];
            if entry != NONE {
                candidates.push((entry, self.ref_word(d).ok_or(UNCARRIED)?, path));
            }
        }
        candidates.sort_unstable_by_key(|&(entry, d, _)| (entry, d));
        for (entry, d, path) in candidates {
            let path = self.ref_udir_path(path, memos, out).ok_or(UNCARRIED)?;
            out.pattern_paths.push((entry, d, path));
        }
        Ok(())
    }

    fn ref_leads(&self, map: &[u32], out: &mut RefsRec) -> W<()> {
        const UNCARRIED: &str = "a splice specifier namespace the image does not carry";
        for l in self.s.ast.written_refs.leads() {
            let entry = map[l.entry.index()];
            if entry != NONE {
                let (colon, tilde) = (self.ref_loc(l.colon)?, self.ref_loc(l.tilde)?);
                let (spec, close) = (self.ref_loc(l.spec)?, self.ref_loc(l.close)?);
                let (langle, rangle) = (self.ref_loc(l.langle)?, self.ref_loc(l.rangle)?);
                let expr = self.ref_loc(l.expr)?;
                let ns = match l.spec_namespace {
                    Some(d) => self.ref_word(d).ok_or(UNCARRIED)?,
                    None => NONE,
                };
                out.leads.push([entry, colon, tilde, spec, close, langle, rangle, expr, ns]);
            }
        }
        Ok(())
    }

    /// Friend template-head written-reference ranges (`[friend_rec, head_idx,
    /// start, len]`, spec/ast.md §23.4, §18.10.2; WP-3782).
    fn ref_friend_heads(&self, map: &[u32], out: &mut RefsRec) -> W<()> {
        let ast = &self.s.ast;
        if ast.written_refs.friend_head_refs_rows().is_empty() {
            return Ok(());
        }
        let mut rows: Vec<[u32; 4]> = Vec::new();
        for (&d, &rec) in &self.recs {
            if ast.decls.get(d).kind() != kiln_ast::decl::DeclKind::Friend {
                continue;
            }
            for (idx, h) in ast.friend_own_heads(d).into_iter().enumerate() {
                let Some((start, len)) = ast.written_refs.friend_head_range(h) else { continue };
                if len == 0 {
                    continue;
                }
                let first = map.get(start as usize).copied().unwrap_or(NONE);
                if first == NONE {
                    continue;
                }
                for k in 0..len {
                    if map.get((start + k) as usize).copied() != Some(first + k) {
                        return Err("a friend head reference split across the preamble");
                    }
                }
                rows.push([rec, idx as u32, first, len]);
            }
        }
        rows.sort_unstable();
        out.friend_head_refs = rows;
        Ok(())
    }

    /// The token-less selections (spec/ast.md §18.15): entries in the
    /// preamble are skipped (replayed by the importer); a non-inline body's
    /// uncarried cause maps to `cause_kind = 0` (`None`) while keeping `loc`.
    fn ref_token_less(
        &self,
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) -> W<FxHashMap<TokenLessId, u32>> {
        const UNCARRIED: &str = "a token-less selection of a declaration the image does not carry";
        let t = &self.s.ast.written_refs;
        let mut tl_map = FxHashMap::default();
        for (tid, r) in t.token_less_entries() {
            if self.ref_in_preamble(r.loc) {
                continue;
            }
            let spec = match r.spec {
                Some(s) => match self.ref_word(s) {
                    Some(w) => w,
                    None => continue,
                },
                None => NONE,
            };
            let entity = match self.ref_opt(r.entity) {
                Some(w) => w,
                None if r.spec.is_some() => continue,
                None => return Err(UNCARRIED),
            };
            let found = match self.ref_opt(r.found) {
                Some(w) => w,
                None if r.spec.is_some() => continue,
                None => return Err(UNCARRIED),
            };
            let udir = match self.ref_opt(r.udir) {
                Some(w) => w,
                None if r.spec.is_some() => continue,
                None => return Err(UNCARRIED),
            };
            let adl = match r.adl {
                Some(s) => match self.ref_set(s, memos, out) {
                    Some(w) => w,
                    None if r.spec.is_some() => continue,
                    None => return Err(UNCARRIED),
                },
                None => NONE,
            };
            let routes = match r.routes {
                Some(rs) => match self.ref_route_set(rs, memos, out) {
                    Some(w) => w,
                    None if r.spec.is_some() => continue,
                    None => return Err(UNCARRIED),
                },
                None => NONE,
            };
            let (cause_kind, cause_word) = match r.cause {
                TokenLessCause::None => (0u8, NONE),
                TokenLessCause::Expr(e) => match self.expr_word(e) {
                    Ok(w) => (1u8, w),
                    Err(_) => (0u8, NONE),
                },
                TokenLessCause::Stmt(s) => match self.stmt_word(s) {
                    Ok(w) => (2u8, w),
                    Err(_) => (0u8, NONE),
                },
                TokenLessCause::Decl(d) => match self.ref_word(d) {
                    Some(w) => (3u8, w),
                    None => (0u8, NONE),
                },
            };
            // A holder the image does not carry (a declaration of a body it
            // leaves out) is dropped, as such a cause is (§18.15.5).
            let holder = self.ref_opt(r.holder).unwrap_or(NONE);
            let loc = self.ref_loc(r.loc)?;
            let idx = out.token_less.len() as u32;
            tl_map.insert(tid, idx);
            out.token_less.push(TokenLessRec {
                cause_kind,
                words: [cause_word, loc, spec, entity, found, udir, adl, r.index, routes, holder],
                role: r.role as u8,
                how: r.how as u8,
                flags: r.flags,
            });
        }
        self.ref_stmt_range_for_and_divergences(memos, out)?;
        Ok(tl_map)
    }

    /// The made-by links of the carried template-keyed rows (§18.14.12):
    /// a maker left out of the image gives the row its `unkeyed` mark.
    fn ref_made_by(
        t: &kiln_ast::written_refs::WrittenRefs,
        spec_map: &FxHashMap<SpecRefId, u32>,
        tl_map: &FxHashMap<TokenLessId, u32>,
        key_map: &FxHashMap<SubstKeyId, u32>,
    ) -> Vec<MadeByRec> {
        let rec = |tag: u8, row: u32, kind: u8, unkeyed: u8, keys: &[SubstKeyId]| {
            let mut mapped: Vec<u32> =
                keys.iter().filter_map(|k| key_map.get(k).copied()).collect();
            mapped.sort_unstable();
            mapped.dedup();
            let lost = mapped.len() != keys.len();
            MadeByRec {
                tag,
                row,
                kind,
                unkeyed: unkeyed | if lost { kind } else { 0 },
                keys: mapped,
            }
        };
        let mut out: Vec<MadeByRec> = Vec::new();
        for (row, kind, keys) in t.spec_made_by_rows() {
            if let Some(&idx) = spec_map.get(&row) {
                out.push(rec(1, idx, kind, 0, keys));
            }
        }
        for (id, kind, unkeyed, keys) in t.token_less_made_by_rows() {
            if let Some(&idx) = tl_map.get(&id) {
                out.push(rec(2, idx, kind, unkeyed, keys));
            }
        }
        out.sort_unstable_by_key(|m| (m.tag, m.row));
        // Rows the image merged (equal after mapping) keep the union.
        let mut merged: Vec<MadeByRec> = Vec::with_capacity(out.len());
        for m in out {
            match merged.last_mut() {
                Some(last) if (last.tag, last.row) == (m.tag, m.row) => {
                    last.kind |= m.kind;
                    last.unkeyed |= m.unkeyed;
                    last.keys.extend(m.keys);
                    last.keys.sort_unstable();
                    last.keys.dedup();
                }
                _ => merged.push(m),
            }
        }
        merged
    }

    /// Encodes live deduction-input provenance records whose selection place,
    /// template, and (if present) key are carried by the image (§18.14.12,
    /// WP-5232). Operands from uncarried bodies fail closed: the parameter
    /// degrades from `Deduced` to `Other` and `complete` becomes `0`.
    fn ref_deduction_inputs(
        &self,
        map: &[u32],
        spec_map: &FxHashMap<SpecRefId, u32>,
        tl_map: &FxHashMap<TokenLessId, u32>,
        key_map: &FxHashMap<SubstKeyId, u32>,
        out: &mut RefsRec,
    ) {
        if !out.keys_on {
            return;
        }
        let t = &self.s.ast.written_refs;
        let mut recs: Vec<DeductionInputRec> = Vec::new();
        for (_, d) in t.subst_deduction_inputs() {
            let mapped_place = match d.place {
                SelectionPlace::Written(id) => {
                    let e = map.get(id.index()).copied().unwrap_or(NONE);
                    (e != NONE).then_some((0u8, e, 0u32))
                }
                SelectionPlace::Spec(id) => spec_map.get(&id).copied().map(|s| (1u8, s, 0u32)),
                SelectionPlace::TokenLess(id) => tl_map.get(&id).copied().map(|tl| (2u8, tl, 0u32)),
                SelectionPlace::Subst(parent) => {
                    key_map.get(&parent).copied().map(|p| (3u8, p, 0u32))
                }
                SelectionPlace::SpecEntry { spec, entry } => {
                    let e = map.get(entry.index()).copied().unwrap_or(NONE);
                    if e != NONE
                        && let Some(sw) = self.ref_word(spec).filter(|&w| w != LEX_TU)
                    {
                        Some((4u8, e, sw))
                    } else {
                        None
                    }
                }
            };
            let Some((place_tag, place, place_extra)) = mapped_place else { continue };
            let Some(template) = self.ref_word(d.template).filter(|&w| w != LEX_TU) else {
                continue;
            };
            let key = match d.key {
                None => NONE,
                Some(k) => match key_map.get(&k).copied() {
                    Some(kidx) => kidx,
                    None => continue,
                },
            };
            if place_tag == 3 && key != NONE && place == key {
                continue;
            }
            let spec =
                d.spec.and_then(|s| self.ref_word(s).filter(|&w| w != LEX_TU)).unwrap_or(NONE);
            let mut complete = d.complete;
            let mut params = Vec::new();
            for p in t.subst_deduction_input_params(d) {
                let src_ops = t.subst_deduction_param_operands(p);
                let mut ops = Vec::with_capacity(src_ops.len());
                let mut lost_operand = false;
                for &e in src_ops {
                    if let Ok(w) = self.expr_word(e) {
                        ops.push(w);
                    } else {
                        lost_operand = true;
                    }
                }
                let mut kind = p.kind;
                if lost_operand {
                    complete = false;
                    if kind == DeductionParamKind::Deduced {
                        kind = DeductionParamKind::Other;
                    }
                }
                if kind == DeductionParamKind::Deduced && ops.is_empty() {
                    complete = false;
                    kind = DeductionParamKind::Other;
                }
                params.push((kind as u8, ops));
            }
            let rec = DeductionInputRec {
                place_tag,
                place,
                place_extra,
                template,
                key,
                spec,
                complete: u8::from(complete),
                params,
            };
            if !recs.contains(&rec) {
                recs.push(rec);
            }
        }
        out.deduction_inputs = recs;
    }

    /// Bit 7 of `place_attempts`'s tag byte: link carries
    /// [`DelegationRole::Produced`] (bit clear = `Attempt`; §18.14.12, WP-5479).
    const PLACE_PRODUCED: u8 = 0x80;

    fn ref_place_attempts(
        &self,
        map: &[u32],
        spec_map: &FxHashMap<SpecRefId, u32>,
        tl_map: &FxHashMap<TokenLessId, u32>,
        key_map: &FxHashMap<SubstKeyId, u32>,
        out: &mut RefsRec,
    ) {
        if !out.keys_on {
            return;
        }
        let t = &self.s.ast.written_refs;
        let mut links: Vec<(u8, u32, u32, u32)> = Vec::new();
        let mut parent_omitted = Vec::new();
        for (place, key, role) in t.sorted_selection_attempt_links_with_roles() {
            let Some(&kidx) = key_map.get(&key) else { continue };
            let mapped = match place {
                SelectionPlace::Written(id) => {
                    let e = map.get(id.index()).copied().unwrap_or(NONE);
                    (e != NONE).then_some((0u8, e, 0u32))
                }
                SelectionPlace::Spec(id) => spec_map.get(&id).copied().map(|s| (1u8, s, 0u32)),
                SelectionPlace::TokenLess(id) => tl_map.get(&id).copied().map(|tl| (2u8, tl, 0u32)),
                SelectionPlace::Subst(parent) => {
                    key_map.get(&parent).copied().map(|p| (3u8, p, 0u32))
                }
                SelectionPlace::SpecEntry { spec, entry } => {
                    let e = map.get(entry.index()).copied().unwrap_or(NONE);
                    if e != NONE
                        && let Some(sw) = self.ref_word(spec)
                    {
                        Some((4u8, e, sw))
                    } else {
                        None
                    }
                }
            };
            if let Some((tag, pidx, extra)) = mapped
                && !(tag == 3 && pidx == kidx)
            {
                let tag_bits =
                    if role == DelegationRole::Produced { tag | Self::PLACE_PRODUCED } else { tag };
                links.push((tag_bits, pidx, extra, kidx));
            } else if mapped.is_none() && matches!(place, SelectionPlace::Subst(_)) {
                // The enclosing attempt is left out of the image: the key
                // fails closed (§18.14.12).
                parent_omitted.push(kidx);
            }
        }
        links.sort_unstable_by_key(|&(tag, p, e, k)| (tag & !Self::PLACE_PRODUCED, p, e, k));
        let mut deduped: Vec<(u8, u32, u32, u32)> = Vec::with_capacity(links.len());
        for (tag, p, e, k) in links {
            if let Some(last) = deduped.last_mut()
                && (last.0 & !Self::PLACE_PRODUCED, last.1, last.2, last.3)
                    == (tag & !Self::PLACE_PRODUCED, p, e, k)
            {
                last.0 |= tag & Self::PLACE_PRODUCED;
            } else {
                deduped.push((tag, p, e, k));
            }
        }
        out.place_attempts = deduped;
        self.ref_deduction_inputs(map, spec_map, tl_map, key_map, out);
        let mut incomplete: FxHashMap<u32, u8> = FxHashMap::default();
        for (key, reason) in t.sorted_place_incomplete() {
            if let Some(&kidx) = key_map.get(&key) {
                incomplete.insert(kidx, reason as u8);
            }
        }
        for kidx in parent_omitted {
            let r = incomplete.entry(kidx).or_insert(PlaceIncomplete::ParentOmitted as u8);
            *r = (*r).min(PlaceIncomplete::ParentOmitted as u8);
        }
        let mut incomplete: Vec<(u32, u8)> = incomplete.into_iter().collect();
        incomplete.sort_unstable_by_key(|&(k, _)| k);
        out.place_incomplete = incomplete;
        out.made_by = Self::ref_made_by(t, spec_map, tl_map, key_map);
        out.extent_miss = self.decl_set_words(&self.s.templ.extent_miss);
        let mut member_extent_miss: Vec<(u32, u32)> = self
            .s
            .templ
            .extent_miss
            .iter()
            .filter(|&&d| self.ref_word(d).is_none())
            .filter_map(|&d| {
                let class = self.s.ast.decls.get(d).ctx()?;
                let pattern = self.s.ast.instantiated_from(d)?;
                let c = self.ref_word(class).filter(|&w| w != LEX_TU)?;
                let p = self.ref_word(self.s.ast.first(pattern)).filter(|&w| w != LEX_TU)?;
                Some((c, p))
            })
            .collect();
        member_extent_miss.sort_unstable();
        member_extent_miss.dedup();
        out.member_extent_miss = member_extent_miss;
        out.exc_spec_miss = self.decl_set_words(&self.s.templ.exc_spec_miss);
        out.body_miss = self.decl_set_words(&self.s.templ.body_miss);
        out.selection_miss = self.decl_set_words(&self.s.templ.selection_miss);
    }

    /// The image words of a set of first declarations, sorted, with
    /// `LEX_TU` and the declarations the image does not carry left out.
    fn decl_set_words(&self, set: &FxHashSet<DeclId>) -> Vec<u32> {
        let mut words: Vec<u32> =
            set.iter().filter_map(|&d| self.ref_word(d).filter(|&w| w != LEX_TU)).collect();
        words.sort_unstable();
        words.dedup();
        words
    }

    /// Carries dependent range-for ordinary routes/udirs/pattern origins and
    /// unit-level known divergences (§18.15.2, §18.15.6; WP-4786).
    fn ref_stmt_range_for_and_divergences(&self, memos: &mut RefMemos, out: &mut RefsRec) -> W<()> {
        const UNCARRIED: &str = "a token-less selection of a declaration the image does not carry";
        let t = &self.s.ast.written_refs;
        let mut s_routes: Vec<[u32; 3]> = Vec::new();
        for ((stmt, cand), rs) in t.stmt_ord_routes_iter() {
            let Ok(sw) = self.stmt_word(stmt) else { continue };
            let cw = self.ref_word(cand).ok_or(UNCARRIED)?;
            let rsw = self.ref_route_set(rs, memos, out).ok_or(UNCARRIED)?;
            s_routes.push([sw, cw, rsw]);
        }
        s_routes.sort_unstable();
        out.stmt_ord_routes = s_routes;

        let mut s_udirs: Vec<[u32; 3]> = Vec::new();
        for ((stmt, cand), udir) in t.stmt_udirs_iter() {
            let Ok(sw) = self.stmt_word(stmt) else { continue };
            let cw = self.ref_word(cand).ok_or(UNCARRIED)?;
            let uw = self.ref_word(udir).ok_or(UNCARRIED)?;
            s_udirs.push([sw, cw, uw]);
        }
        s_udirs.sort_unstable();
        out.stmt_udirs = s_udirs;

        let mut s_origins: Vec<[u32; 2]> = Vec::new();
        for (rebuilt, root) in t.stmt_pattern_origins_iter() {
            let (Ok(aw), Ok(bw)) = (self.stmt_word(rebuilt), self.stmt_word(root)) else {
                continue;
            };
            if aw != bw {
                s_origins.push([aw, bw]);
            }
        }
        s_origins.sort_unstable();
        out.stmt_pattern_origins = s_origins;

        for d in t.known_divergences() {
            if self.ref_in_preamble(d.loc) {
                continue;
            }
            let Some(ew) = self.ref_opt(d.entity) else {
                continue;
            };
            let loc = self.ref_loc(d.loc)?;
            out.known_divergences.push((d.kind as u8, loc, ew));
        }
        Ok(())
    }

    /// The substitution keys (spec/ast.md §18.14): carried when the unit
    /// recorded them without a gap; a key whose template, arguments or
    /// rows the image cannot carry is left out whole and counted.
    /// The caller events of the instantiations the image carries as
    /// records (§18.9.3, WP-4987, WP-4999). An instantiation with an event
    /// the image cannot carry, or with a link to an instantiation that is
    /// left out, is left out whole (cascading to a fixed point).
    fn ref_inst_caller_events(&mut self, out: &mut RefsRec) {
        if !out.keys_on {
            return;
        }
        let all = self.s.ast.written_refs.sorted_inst_caller_events();
        for ((entity, reach), events) in all {
            let rec = (|| {
                let entity = self.ref_word_non_proto(entity).filter(|&w| w != LEX_TU)?;
                let reach = reach as u8;
                let mut recs = Vec::with_capacity(events.len());
                for e in events {
                    let ev = match e {
                        CallerEvent::Miss => InstCallerEvent::Miss,
                        CallerEvent::Edge(d) => InstCallerEvent::Edge(self.deleg_rec(d, false)?),
                        CallerEvent::Inst(target, target_reach) => {
                            let target =
                                self.ref_word_non_proto(target).filter(|&w| w != LEX_TU)?;
                            let target_reach = target_reach as u8;
                            if (target, target_reach) == (entity, reach) {
                                return None;
                            }
                            InstCallerEvent::Inst { entity: target, reach: target_reach }
                        }
                    };
                    if !recs.contains(&ev) {
                        recs.push(ev);
                    }
                }
                (!recs.is_empty()).then_some(InstCallerRec { entity, reach, events: recs })
            })();
            out.inst_caller_events.extend(rec);
        }
        out.inst_caller_events.sort_unstable_by_key(|r| (r.entity, r.reach));
        out.inst_caller_events.dedup_by_key(|r| (r.entity, r.reach));
        drop_dangling_inst_caller_recs(&mut out.inst_caller_events);
    }

    /// Carries produced signature substitution key lists for carried function
    /// template specializations (§18.14.12, WP-5479).
    fn ref_fn_sig_keys(&self, key_map: &FxHashMap<SubstKeyId, u32>, out: &mut RefsRec) {
        if !out.keys_on {
            return;
        }
        let mut recs: Vec<(u32, Vec<u32>)> = Vec::new();
        for (spec, keys) in self.s.ast.written_refs.sorted_fn_sig_keys() {
            let Some(entity) = self.ref_word_non_proto(spec).filter(|&w| w != LEX_TU) else {
                continue;
            };
            let mut mapped: Vec<u32> = Vec::with_capacity(keys.len());
            for k in keys {
                if let Some(&kidx) = key_map.get(&k)
                    && !mapped.contains(&kidx)
                {
                    mapped.push(kidx);
                }
            }
            if !mapped.is_empty() {
                recs.push((entity, mapped));
            }
        }
        recs.sort_unstable_by_key(|&(w, _)| w);
        let mut deduped: Vec<(u32, Vec<u32>)> = Vec::with_capacity(recs.len());
        for (w, ks) in recs {
            if let Some(last) = deduped.last_mut()
                && last.0 == w
            {
                for k in ks {
                    if !last.1.contains(&k) {
                        last.1.push(k);
                    }
                }
            } else {
                deduped.push((w, ks));
            }
        }
        out.fn_sig_keys = deduped;
    }

    /// Carries the late-charge graph (spec/ast.md §18.14.11, WP-5121):
    /// the pending extent bits, the keys waiting on a late charge, and the
    /// vertices they reach, renumbered in order. A key the image cannot
    /// name is left out, and so is a vertex, bit or key left with no
    /// edge. The satisfaction bits stay out, as the satisfaction cache
    /// does.
    fn ref_late(&mut self, out: &mut RefsRec) {
        if !out.keys_on || self.s.templ.late.nodes.is_empty() && self.s.templ.late.keys.is_empty() {
            return;
        }
        let late = self.s.templ.late.clone();
        let mut nodes = Vec::new();
        for (n, &v) in &late.nodes {
            let (tag, d) = match *n {
                LateNode::Extent(d) => (0, d),
                LateNode::ExcSpec(d) => (1, d),
                LateNode::Body(d) => (2, d),
                LateNode::Selection(d) => (3, d),
                LateNode::Sat(..) => continue,
            };
            if let Some(decl) = self.ref_word(d).filter(|&w| w != LEX_TU) {
                nodes.push((tag, decl, v));
            }
        }
        nodes.sort_unstable();
        let mut keys = Vec::new();
        let mut sorted: Vec<_> = late.keys.iter().collect();
        sorted.sort_unstable_by_key(|(k, _)| **k);
        for (&k, edges) in sorted {
            if let Some(key) = self.deleg_rec(k, false) {
                let mut edges = edges.clone();
                edges.sort_unstable();
                edges.dedup();
                keys.push((key, edges));
            }
        }
        // The vertices the bits and the keys reach.
        let mut reached = vec![false; late.vertex_len()];
        let mut stack: Vec<u32> = nodes.iter().map(|&(_, _, v)| v).collect();
        for (_, edges) in &keys {
            stack.extend(edges.iter().filter_map(|e| match *e {
                LateEdge::Vertex(v) => Some(v),
                LateEdge::Key(_) => None,
            }));
        }
        while let Some(v) = stack.pop() {
            if std::mem::replace(&mut reached[v as usize], true) {
                continue;
            }
            for e in late.vertex(v) {
                if let LateEdge::Vertex(w) = *e
                    && !reached[w as usize]
                {
                    stack.push(w);
                }
            }
        }
        // Edges name older vertices only: one pass in order renumbers them.
        let mut renumber = vec![NONE; late.vertex_len()];
        for (v, _) in reached.iter().enumerate().filter(|(_, r)| **r) {
            let edges = self.late_edge_recs(late.vertex(v as u32), &renumber);
            if !edges.is_empty() {
                renumber[v] = out.late_vertices.len() as u32;
                out.late_vertices.push(edges);
            }
        }
        for (tag, decl, v) in nodes {
            let vertex = renumber[v as usize];
            if vertex != NONE {
                out.late_nodes.push(LateNodeRec { tag, decl, vertex });
            }
        }
        out.late_nodes.dedup_by_key(|n| (n.tag, n.decl));
        for (key, edges) in keys {
            let edges = self.late_edge_recs(&edges, &renumber);
            if !edges.is_empty() {
                out.late_keys.push(LateKeyRec { key, edges });
            }
        }
    }

    /// The image form of late-charge edges `edges`, a vertex by its new
    /// number (`renumber`); an edge the image cannot name is left out.
    fn late_edge_recs(&mut self, edges: &[LateEdge], renumber: &[u32]) -> Vec<LateEdgeRec> {
        edges
            .iter()
            .filter_map(|e| match *e {
                LateEdge::Key(d) => self.deleg_rec(d, false).map(LateEdgeRec::Key),
                LateEdge::Vertex(w) => {
                    Some(renumber[w as usize]).filter(|&w| w != NONE).map(LateEdgeRec::Vertex)
                }
            })
            .collect()
    }

    /// [`Self::deleg_rec`] of a key another key names: its template's word
    /// is a key's.
    fn key_deleg_rec(&mut self, d: SubstDelegation) -> Option<DelegRec> {
        let template = self.ref_key_word(d.template)?;
        let holes = matches!(d.kind, SubstKind::Satisfaction | SubstKind::NttpType);
        Some(DelegRec {
            kind: d.kind as u8,
            linked: false,
            attempt: false,
            template,
            args: self.spec_arg_recs_with_holes(d.args, holes).ok()?,
            extra: match d.kind {
                SubstKind::Deduction => d.deduction()?.encode(),
                SubstKind::DefaultArg | SubstKind::NttpType => self.ref_word(d.parameter()?)?,
                _ => 0,
            },
        })
    }

    /// The image form of delegation `d` (WP-4245 D1a).
    fn deleg_rec(&mut self, d: SubstDelegation, linked: bool) -> Option<DelegRec> {
        let extra = match d.kind {
            SubstKind::Deduction => d.deduction()?.encode(),
            SubstKind::DefaultArg | SubstKind::NttpType => self.ref_word(d.parameter()?)?,
            _ => 0,
        };
        Some(DelegRec {
            kind: d.kind as u8,
            linked,
            attempt: false,
            template: self.ref_word(d.template)?,
            args: self
                .spec_arg_recs_with_holes(
                    d.args,
                    matches!(d.kind, SubstKind::Satisfaction | SubstKind::NttpType),
                )
                .ok()?,
            extra,
        })
    }

    #[allow(clippy::too_many_lines, reason = "carries keys, delegations, regions and outer_bounds")]
    fn ref_keys(
        &mut self,
        map: &[u32],
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) -> FxHashMap<SubstKeyId, u32> {
        let s = self.s;
        let t = &s.ast.written_refs;
        let mut key_map = FxHashMap::default();
        out.keys_on = t.subst_keys_on() && t.unrecorded().is_empty();
        out.suspended = t.suspended_instantiations();
        if !out.keys_on {
            return key_map;
        }
        // Per producer key, the image index the next carried key takes: a
        // spelling's run start in image indices.
        let mut image_index_at: Vec<u32> = Vec::with_capacity(t.subst_key_len());
        let mut kept_checks = t.judged_checks_sorted();
        let mut certified = None;
        for (id, k) in t.subst_keys() {
            image_index_at.push(out.keys.len() as u32);
            let rows = t.subst_rows(id);
            let rec = (|| {
                let mut recs = Vec::with_capacity(rows.len());
                for r in rows {
                    let entry = map[r.entry.index()];
                    if entry == NONE {
                        return None;
                    }
                    let entity = self.ref_key_opt(r.entity)?;
                    let found = self.ref_key_opt(r.found)?;
                    let adl = match r.adl {
                        Some(a) => self.ref_key_set(a, memos, out)?,
                        None => NONE,
                    };
                    let udir = self.ref_opt(r.udir)?;
                    let naming = self.ref_key_opt(r.naming_class)?;
                    let routes = match r.routes {
                        Some(rs) => self.ref_key_route_set(rs, memos, out)?,
                        None => NONE,
                    };
                    let words = [entry, entity, found, adl, udir, naming, routes];
                    recs.push(KeyRowRec { words, flags: r.flags, how: r.how as u8 });
                }
                let extra = match k.kind {
                    SubstKind::Deduction => k.deduction()?.encode(),
                    SubstKind::DefaultArg | SubstKind::NttpType => self.ref_word(k.parameter()?)?,
                    _ => 0,
                };
                let deduced = match k.deduced() {
                    Some(l) => Some(self.spec_arg_recs(l).ok()?),
                    None => None,
                };
                let mut root = Vec::with_capacity(t.subst_root(id).len());
                for slot in t.subst_root(id) {
                    if k.kind != SubstKind::Satisfaction && slot.short_circuited_lookups() != 0 {
                        return None;
                    }
                    root.push(self.slot_rec(slot)?);
                }
                let mut delegations = Vec::with_capacity(t.subst_delegations(id).len());
                for (d, role) in t.subst_delegations_with_roles(id) {
                    let dextra = match d.kind {
                        SubstKind::Deduction => d.deduction()?.encode(),
                        SubstKind::DefaultArg | SubstKind::NttpType => {
                            self.ref_word(d.parameter()?)?
                        }
                        _ => 0,
                    };
                    delegations.push(DelegRec {
                        kind: d.kind as u8,
                        linked: t.is_delegation_linked(&s.ast, d),
                        attempt: role == DelegationRole::Attempt,
                        template: self.ref_key_word(d.template)?,
                        args: self
                            .spec_arg_recs_with_holes(
                                d.args,
                                matches!(d.kind, SubstKind::Satisfaction | SubstKind::NttpType),
                            )
                            .ok()?,
                        extra: dextra,
                    });
                }
                let mut not_reached = Vec::with_capacity(t.subst_not_reached(id).len());
                for &w in t.subst_not_reached(id) {
                    let e = map[w.index()];
                    if e == NONE {
                        return None;
                    }
                    not_reached.push(e);
                }
                let mut reach_short = Vec::with_capacity(t.subst_reach_short(id).len());
                for &w in t.subst_reach_short(id) {
                    let e = map[w.index()];
                    if e == NONE {
                        return None;
                    }
                    reach_short.push(e);
                }
                let region_decl = match t.subst_region_decl_raw(id) {
                    Some(d) => self.ref_key_word(d)?,
                    None => NONE,
                };
                let failure = match t.subst_fail(id) {
                    Some(failure) => {
                        let entry = match failure.entry {
                            Some(entry) => {
                                let image_entry = *map.get(entry.index())?;
                                if image_entry == NONE {
                                    return None;
                                }
                                image_entry
                            }
                            None => NONE,
                        };
                        Some(FailureRec {
                            entry,
                            child: failure.child,
                            reason: failure.reason.raw(),
                            after_failure: u32::try_from(t.subst_after_failure(id).len()).ok()?,
                        })
                    }
                    None => None,
                };
                let spelling = t.subst_spelling(id).and_then(|sp| {
                    Some(SpellRec {
                        written: sp.written,
                        formed: sp.formed,
                        rest: sp.rest as u8,
                        args: self
                            .spelling_arg_recs(
                                sp.args,
                                matches!(k.kind, SubstKind::Satisfaction | SubstKind::NttpType),
                            )
                            .ok()?,
                        root: match sp.root {
                            Some(q) => Some(self.qref(q).ok()?),
                            None => None,
                        },
                        run_start: *image_index_at.get(sp.run_start as usize)?,
                        order_dependent: sp.order_dependent,
                    })
                });
                let mut names = Vec::with_capacity(t.subst_key_places(id).len());
                for n in t.subst_key_places(id) {
                    let (entry, at) = match n.entry {
                        Some(w) => (map[w.index()], NONE),
                        None => (NONE, self.ref_loc(n.at).unwrap_or(NONE)),
                    };
                    if n.entry.is_some() && entry == NONE {
                        return None;
                    }
                    names.push(SkipNameRec { entry, at, reason: n.reason as u8, stop: n.stop });
                }
                let mut stops = Vec::with_capacity(t.subst_skip_stops(id).len());
                for s in t.subst_skip_stops(id) {
                    stops.push((self.ref_loc(s.at).unwrap_or(NONE), s.ordinal));
                }
                let (unrecorded, charged) = (t.subst_unrecorded(id), t.subst_skip_charge(id));
                let skips = (!names.is_empty() || unrecorded != 0).then_some(SkipsRec {
                    unrecorded,
                    charged,
                    names,
                    stops,
                });
                let mut exempt = Vec::with_capacity(t.subst_exempt_reaches(id).len());
                for x in t.subst_exempt_reaches(id) {
                    exempt.push((self.key_deleg_rec(x.target)?, x.reason as u8));
                }
                let key = KeyRec {
                    kind: k.kind as u8,
                    outcome: k.outcome as u8,
                    diverged: t.subst_diverged(id),
                    unaccounted: k.unaccounted_raw(),
                    foreign: t.subst_foreign(id),
                    misses: t.subst_misses(id),
                    template: self.ref_key_word(k.template)?,
                    region_decl,
                    args: self
                        .spec_arg_recs_with_holes(
                            k.args,
                            matches!(k.kind, SubstKind::Satisfaction | SubstKind::NttpType),
                        )
                        .ok()?,
                    extra,
                    deduced,
                    rows: u32::try_from(recs.len()).ok()?,
                    root,
                    delegations,
                    not_reached,
                    reach_short,
                    failure,
                    spelling,
                    skips,
                    exempt,
                };
                Some((key, recs))
            })();
            if let Some((key, recs)) = rec {
                let kidx = out.keys.len() as u32;
                key_map.insert(id, kidx);
                out.keys.push(key);
                out.key_rows.extend(recs);
            } else {
                out.keys_left_out[0] += 1;
                out.keys_left_out[1] += k.row_len();
                if k.kind == SubstKind::Satisfaction
                    && certified.get_or_insert_with(|| t.subst_certified(&s.ast))[id.index()]
                    && t.check_names_something(&s.ast, k.delegation())
                {
                    kept_checks.push((k.template, k.args));
                }
            }
        }
        // Carry regions whose declaration word and contiguous entry runs are
        // carried in this image (non-contiguous spans drop the region -> `?`).
        let mut regs: Vec<(DeclId, &[RegionSpan])> = t.subst_regions().collect();
        regs.sort_unstable_by_key(|&(d, _)| d);
        for (decl, spans) in regs {
            let Some(dw) = self.ref_word(decl) else { continue };
            let mut out_spans = Vec::with_capacity(spans.len());
            let mut ok = true;
            for sp in spans {
                // A repeated class head whose run is not carried keeps an
                // empty span: it leaves the class's group open and says
                // nothing about the declaration's own parts.
                let run = sp.lo as usize..sp.hi as usize;
                let lost = sp.part.is_enclosing() && {
                    let first = map.get(run.start).copied().unwrap_or(NONE);
                    first == NONE
                        || !run.clone().all(|i| {
                            let at = first.wrapping_add((i - run.start) as u32);
                            map.get(i).copied() == Some(at)
                        })
                };
                if sp.lo == sp.hi || lost {
                    out_spans.push(RegionSpanRec {
                        lo: NONE,
                        hi: NONE,
                        part: sp.part as u8,
                        index: sp.index,
                    });
                } else {
                    let lo = sp.lo as usize;
                    let hi = sp.hi as usize;
                    let Some(&first) = map.get(lo) else {
                        ok = false;
                        break;
                    };
                    if first == NONE {
                        ok = false;
                        break;
                    }
                    let contiguous = (lo..hi)
                        .all(|i| map.get(i).copied() == Some(first.wrapping_add((i - lo) as u32)));
                    if !contiguous {
                        ok = false;
                        break;
                    }
                    out_spans.push(RegionSpanRec {
                        lo: first,
                        hi: first + (hi - lo) as u32,
                        part: sp.part as u8,
                        index: sp.index,
                    });
                }
            }
            if ok {
                out.key_regions.push(RegionRec { decl: dw, spans: out_spans });
            }
        }
        // Carry explicit outer-bound records for carried member partials (D7).
        let mut obs: Vec<(DeclId, &[OuterBoundEntry])> = t.subst_outer_bounds().collect();
        obs.sort_unstable_by_key(|&(d, _)| d);
        for (decl, entries) in obs {
            let Some(dw) = self.ref_word(decl) else { continue };
            let mut out_entries = Vec::with_capacity(entries.len());
            let mut ok = true;
            for o in entries {
                let e = map[o.entry.index()];
                let Some(sw) = self.ref_word(o.spec) else {
                    ok = false;
                    break;
                };
                if e == NONE {
                    ok = false;
                    break;
                }
                out_entries.push([e, sw]);
            }
            if ok && !out_entries.is_empty() {
                out.key_outer_bounds.push(OuterBoundRec { decl: dw, entries: out_entries });
            }
        }
        // Carry the passed `Deduction` steps and the regions failed keys
        // failed in (WP-5001): one the image cannot name leaves the
        // importer's keys incomplete, like a key left out.
        for (fail, list) in
            [(false, t.deduction_passed_sorted()), (true, t.deduction_failed_regions_sorted())]
        {
            for d in list {
                let rec = (|| {
                    if fail {
                        DeduceRegion::tagged_ok(d.extra)?;
                    } else {
                        DeduceRegions::tagged_ok(d.extra)?;
                    }
                    Some(DelegRec {
                        kind: SubstKind::Deduction as u8,
                        linked: false,
                        attempt: false,
                        template: self.ref_word(d.template)?,
                        args: self.spec_arg_recs_with_holes(d.args, false).ok()?,
                        extra: d.extra,
                    })
                })();
                match (rec, fail) {
                    (Some(rec), false) => out.key_passes.push(rec),
                    (Some(rec), true) => out.key_fail_regions.push(rec),
                    (None, _) => out.keys_left_out[0] += 1,
                }
            }
        }
        kept_checks.sort_unstable();
        kept_checks.dedup();
        for (template, args) in kept_checks {
            if let Some(word) = self.ref_word(template)
                && let Ok(args) = self.spec_arg_recs_with_holes(args, true)
            {
                out.judged_checks.push((word, args));
            }
        }
        self.ref_template_ids(map, memos, out);
        key_map
    }

    /// Carries keys-only written template-id recognition records (§18.18).
    fn ref_template_ids(&mut self, map: &[u32], memos: &mut RefMemos, out: &mut RefsRec) {
        let count = self.s.ast.written_refs.template_id_recognitions().len();
        for i in 0..count {
            let rec = self.s.ast.written_refs.template_id_recognitions()[i];
            let Some(img_rec) = self.encode_template_id_rec(&rec, map, memos, out) else {
                continue;
            };
            out.template_ids.push(img_rec);
        }
    }

    fn encode_template_id_rec(
        &mut self,
        rec: &TemplateIdRecognition,
        map: &[u32],
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) -> Option<TemplateIdImgRec> {
        let entry = match rec.entry {
            Some(id) => {
                let mapped = map.get(id.index()).copied().unwrap_or(NONE);
                if mapped == NONE {
                    return None;
                }
                mapped
            }
            None => NONE,
        };
        let (name_kind, name_val) = match rec.name {
            None => (0xFFu8, 0u32),
            Some(dn) => match self.s.ast.names.view(dn) {
                DeclNameView::Identifier(sym) => (0u8, self.ref_route_str(sym, memos, out)),
                DeclNameView::Operator(op) => (1u8, op as u32),
                DeclNameView::LiteralOperator(sym) => (2u8, self.ref_route_str(sym, memos, out)),
                _ => (0xFFu8, 0u32),
            },
        };
        let name_lo = self.ref_loc(rec.name_span.lo).ok()?;
        let name_hi = self.ref_loc(rec.name_span.hi).ok()?;
        let langle = self.ref_loc(rec.langle).ok()?;
        let rangle = self.ref_loc(rec.rangle).ok()?;
        let enclosing = match rec.enclosing {
            Some(d) => self.ref_word(d)?,
            None => NONE,
        };
        let found_decls: Vec<DeclId> =
            self.s.ast.written_refs.template_id_found_templates(rec).to_vec();
        let (basis_tag, basis_sub, basis_a, basis_decls) = match rec.basis {
            TemplateIdRecognitionBasis::ExplicitTemplateKeyword { keyword_loc } => {
                (0u8, 0u8, self.ref_loc(keyword_loc).ok()?, Vec::new())
            }
            TemplateIdRecognitionBasis::AssumedTemplate { lookup } => {
                (1u8, lookup as u8, 0, Vec::new())
            }
            TemplateIdRecognitionBasis::LookupFoundTemplate { kind, .. } => {
                let decls =
                    found_decls.iter().map(|&d| self.ref_word(d)).collect::<Option<Vec<u32>>>()?;
                (2u8, kind as u8, 0, decls)
            }
            TemplateIdRecognitionBasis::ClassMemberTemplate { class, kind, .. } => {
                let decls =
                    found_decls.iter().map(|&d| self.ref_word(d)).collect::<Option<Vec<u32>>>()?;
                let class_w = self.ref_word(class)?;
                (3u8, kind as u8, class_w, decls)
            }
            TemplateIdRecognitionBasis::InjectedClassName { class_template } => {
                (4u8, 0u8, self.ref_word(class_template)?, Vec::new())
            }
            TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate { owner_template, kind } => {
                (5u8, kind as u8, self.ref_word(owner_template)?, Vec::new())
            }
            TemplateIdRecognitionBasis::DependentMember => (6u8, 0u8, 0, Vec::new()),
            TemplateIdRecognitionBasis::SpliceTemplate => (7u8, 0u8, 0, Vec::new()),
            TemplateIdRecognitionBasis::ErrorRecovery => (8u8, 0u8, 0, Vec::new()),
        };
        Some(TemplateIdImgRec {
            entry,
            name_kind,
            name_val,
            name_lo,
            name_hi,
            langle,
            rangle,
            context: rec.context as u8,
            flags: rec.flags,
            enclosing,
            basis_tag,
            basis_sub,
            basis_a,
            basis_decls,
        })
    }

    /// The record of root slot `x` (spec/ast.md §18.14.10); `None` when
    /// the image cannot carry what it holds (its key is then left out).
    fn slot_rec(&mut self, x: &RootSlot) -> Option<SlotRec> {
        Some(match x.tag {
            RootTag::NotReached => SlotRec::NotReached(x.short_circuited_lookups()),
            RootTag::Failed => SlotRec::Failed,
            RootTag::Expr => SlotRec::Expr(self.texpr(x.as_expr()?).ok()?),
            RootTag::Type => SlotRec::Type(self.qref(x.as_type()?).ok()?),
            RootTag::Args => SlotRec::Args(self.written_arg_recs(x.as_args()?).ok()?),
            _ => return None,
        })
    }

    /// The declarator groups the section's shared entries name
    /// (spec/ast.md §18.3.1); a declaration the image does not carry
    /// fails it.
    fn ref_groups(&self, out: &mut RefsRec) -> W<()> {
        let mut firsts: Vec<u32> =
            out.entries.iter().filter(|e| e.flags & REF_GROUP != 0).map(|e| e.words[4]).collect();
        if firsts.is_empty() {
            return Ok(());
        }
        firsts.sort_unstable();
        firsts.dedup();
        for g in self.s.ast.written_refs.groups() {
            // A group none of the section's entries names: the importer's
            // replay of the preamble makes it.
            let first = g.first().and_then(|&d| self.ref_word(d));
            if first.is_none_or(|f| firsts.binary_search(&f).is_err()) {
                continue;
            }
            let words = g.iter().map(|&d| self.ref_word(d)).collect::<Option<Vec<u32>>>();
            out.groups
                .push(words.ok_or("a declarator group of a declaration the image does not carry")?);
        }
        Ok(())
    }

    /// The found sets of the section's dependent entries (spec/ast.md
    /// §18.12), by `map`; an element the image does not carry fails it.
    fn ref_found(&self, map: &[u32], memos: &mut RefMemos, out: &mut RefsRec) -> W<()> {
        const UNCARRIED: &str = "a found declaration the image does not carry";
        let t = &self.s.ast.written_refs;
        for &(id, _) in t.found_rows() {
            let entry = map[id.index()];
            let Some(s) = t.found_set_id(id) else { continue };
            if entry == NONE {
                continue;
            }
            let set = self.ref_found_set(s, memos, out).ok_or(UNCARRIED)?;
            out.found_rows.push([entry, set]);
        }
        Ok(())
    }

    /// The index of found set `s` in `out`, interned through `memos`;
    /// `None` when the image does not carry one of its declarations.
    fn ref_found_set(&self, s: FoundSetId, memos: &mut RefMemos, out: &mut RefsRec) -> Option<u32> {
        if let Some(&i) = memos.found.get(&s) {
            return Some(i);
        }
        let f = self.s.ast.written_refs.found_set(s);
        let mut decls = Vec::with_capacity(f.decls.len());
        for e in f.decls {
            let d = self.ref_word(e.decl)?;
            let g = if e.found == e.decl { d } else { self.ref_word(e.found)? };
            decls.push([d, g]);
        }
        let i = out.found_sets.len() as u32;
        out.found_sets.push(FoundRec { how: f.how as u8, flags: f.flags, decls });
        memos.found.insert(s, i);
        Some(i)
    }

    /// The operator search records of the section's `operator` entries
    /// and per-specialization rows (spec/ast.md §18.13.10): an entry's
    /// record with a found declaration the image does not carry fails
    /// the section, a row's is left out (as the row is).
    fn ref_search(
        &self,
        map: &[u32],
        spec_map: &FxHashMap<SpecRefId, u32>,
        memos: &mut RefMemos,
        out: &mut RefsRec,
    ) -> W<()> {
        let t = &self.s.ast.written_refs;
        if t.search_rows().is_empty() && t.spec_search_rows().is_empty() {
            return Ok(());
        }
        let mut memo: FxHashMap<[u32; 5], u32> = FxHashMap::default();
        let mut rec = |s: &OperSearch, out: &mut RefsRec| -> Option<u32> {
            let head =
                u32::from(s.op as u8) | (u32::from(s.mask) << 8) | (u32::from(s.flags) << 16);
            let mut words = [head, NONE, NONE, NONE, NONE];
            for (w, a) in words[1..3].iter_mut().zip(s.adl) {
                if let Some(a) = a {
                    *w = self.ref_found_set(a, memos, out)?;
                }
            }
            if let Some(n) = s.ne_scopes {
                words[3] = self.ref_set(n, memos, out)?;
            }
            if let Some(f) = s.ne_found {
                words[4] = self.ref_found_set(f, memos, out)?;
            }
            Some(*memo.entry(words).or_insert_with(|| {
                out.search_pool.push(words);
                out.search_pool.len() as u32 - 1
            }))
        };
        for &(id, v) in t.search_rows() {
            let entry = map[id.index()];
            if entry == NONE {
                continue;
            }
            let s = &t.search_pool()[v.index()];
            let r = rec(s, out)
                .ok_or("an operator search of a declaration the image does not carry")?;
            out.search_rows.push([entry, r]);
        }
        let mut rows = Vec::new();
        for &(sid, v) in t.spec_search_rows() {
            let Some(&spec) = spec_map.get(&sid) else { continue };
            if let Some(r) = rec(&t.search_pool()[v.index()], out) {
                rows.push([spec, r]);
            }
        }
        rows.sort_unstable();
        out.spec_search_rows = rows;
        Ok(())
    }

    /// The pattern nodes of the section's dependent entries and the
    /// using-directives their candidates were found through (§18.9.1),
    /// by `map` (the unit's entry to its index in the section).
    fn ref_nodes(&mut self, map: &[u32], memos: &mut RefMemos, out: &mut RefsRec) -> W<()> {
        const UNCARRIED: &str = "a written name of a declaration the image does not carry";
        let t = &self.s.ast.written_refs;
        let mut nodes: Vec<(PatternNode, WrittenRefId)> = t.pattern_nodes().collect();
        nodes.sort_unstable();
        for (n, id) in nodes {
            let entry = map[id.index()];
            if entry == NONE {
                continue;
            }
            out.nodes.push(match n {
                PatternNode::Expr(e) => match self.expr_word(e) {
                    Ok(expr) => NodeRec::Expr { entry, expr },
                    Err(_) => {
                        if let Some(&decl) = self.bs.nttp_sect_defaults.get(&e) {
                            NodeRec::Decl { entry, decl }
                        } else {
                            return Err("a dependent written name outside the image's bodies");
                        }
                    }
                },
                PatternNode::Type(q, l) => {
                    let loc = self.ref_loc(l)?;
                    NodeRec::Type { entry, ty: self.qref(q)?, loc }
                }
                PatternNode::Decl(d) => {
                    NodeRec::Decl { entry, decl: self.ref_word(d).ok_or(UNCARRIED)? }
                }
                PatternNode::Oper(e, slot) => {
                    let expr = self
                        .expr_word(e)
                        .map_err(|_| "a dependent written operator outside the image's bodies")?;
                    let head = t.pattern_head(n).and_then(|h| self.ref_loc(h).ok()).unwrap_or(NONE);
                    NodeRec::Oper { entry, expr, slot, head }
                }
                PatternNode::Template(n, l) => {
                    let TemplateName::DependentIdentifier { nns, name } =
                        self.s.ast.types.template_name_view(n)
                    else {
                        continue;
                    };
                    let loc = self.ref_loc(l)?;
                    NodeRec::Template { entry, ty: self.dep_tname_carrier(nns, name)?, loc }
                }
                PatternNode::DeclType(d) => {
                    let Some(decl) = self.ref_word(d) else { continue };
                    let head = t.pattern_head(n).and_then(|h| self.ref_loc(h).ok()).unwrap_or(NONE);
                    NodeRec::DeclType { entry, decl, head }
                }
                PatternNode::ExprType(e) => {
                    let Ok(expr) = self.expr_word(e) else { continue };
                    let head = t.pattern_head(n).and_then(|h| self.ref_loc(h).ok()).unwrap_or(NONE);
                    NodeRec::ExprType { entry, expr, head }
                }
                PatternNode::ExprRow(e) => {
                    let Ok(expr) = self.expr_word(e) else { continue };
                    let head = t.pattern_head(n).and_then(|h| self.ref_loc(h).ok()).unwrap_or(NONE);
                    NodeRec::ExprRow { entry, expr, head }
                }
                PatternNode::Base(d, l) => {
                    let Some(decl) = self.ref_word(d) else { continue };
                    let Ok(loc) = self.ref_loc(l) else { continue };
                    let head = t.pattern_head(n).and_then(|h| self.ref_loc(h).ok()).unwrap_or(NONE);
                    NodeRec::Base { entry, decl, loc, head }
                }
                PatternNode::MemInit(d, l) => {
                    let Some(decl) = self.ref_word(d) else { continue };
                    let Ok(loc) = self.ref_loc(l) else { continue };
                    let head = t.pattern_head(n).and_then(|h| self.ref_loc(h).ok()).unwrap_or(NONE);
                    NodeRec::MemInit { entry, decl, loc, head }
                }
            });
        }
        let mut udirs: Vec<((WrittenRefId, DeclId), DeclId)> = t.pattern_udirs().collect();
        udirs.sort_unstable();
        for ((id, d), u) in udirs {
            let entry = map[id.index()];
            if entry == NONE {
                continue;
            }
            let words =
                [entry, self.ref_word(d).ok_or(UNCARRIED)?, self.ref_word(u).ok_or(UNCARRIED)?];
            out.udirs.push(words);
        }
        let mut ord_routes: Vec<((WrittenRefId, DeclId), RouteSetId)> =
            t.pattern_ord_routes_iter().collect();
        ord_routes.sort_unstable();
        for ((id, d), rs) in ord_routes {
            let entry = map[id.index()];
            if entry == NONE {
                continue;
            }
            let words = [
                entry,
                self.ref_word(d).ok_or(UNCARRIED)?,
                self.ref_route_set(rs, memos, out).ok_or(UNCARRIED)?,
            ];
            out.spec_ord_routes.push(words);
        }
        Ok(())
    }
}

/// One pattern node record: its tag, then its words.
fn encode_node(b: &mut Wr, n: &NodeRec) {
    match *n {
        NodeRec::Expr { entry, expr } => {
            b.u8(0);
            b.u32(entry);
            b.u32(expr);
        }
        NodeRec::Type { entry, ty, loc } => {
            b.u8(1);
            b.u32(entry);
            b.q(ty);
            b.u32(loc);
        }
        NodeRec::Decl { entry, decl } => {
            b.u8(2);
            b.u32(entry);
            b.u32(decl);
        }
        NodeRec::Oper { entry, expr, slot, head } => {
            b.u8(3);
            b.u32(entry);
            b.u32(expr);
            b.u8(slot);
            b.u32(head);
        }
        NodeRec::Template { entry, ty, loc } => {
            b.u8(4);
            b.u32(entry);
            b.u32(ty);
            b.u32(loc);
        }
        NodeRec::DeclType { entry, decl, head } => {
            b.u8(5);
            b.u32(entry);
            b.u32(decl);
            b.u32(head);
        }
        NodeRec::ExprType { entry, expr, head } => {
            b.u8(6);
            b.u32(entry);
            b.u32(expr);
            b.u32(head);
        }
        NodeRec::Base { entry, decl, loc, head } => {
            b.u8(7);
            b.u32(entry);
            b.u32(decl);
            b.u32(loc);
            b.u32(head);
        }
        NodeRec::MemInit { entry, decl, loc, head } => {
            b.u8(8);
            b.u32(entry);
            b.u32(decl);
            b.u32(loc);
            b.u32(head);
        }
        NodeRec::ExprRow { entry, expr, head } => {
            b.u8(9);
            b.u32(entry);
            b.u32(expr);
            b.u32(head);
        }
    }
}

fn encode_sets_and_routes(b: &mut Wr, t: &RefsRec) {
    b.len(t.sets.len());
    for set in &t.sets {
        b.u32(set.ns);
        b.u32(set.cls);
        b.len(set.list.len());
        for &d in &set.list {
            b.u32(d);
        }
        b.len(set.bringer_ends.len());
        for &e in &set.bringer_ends {
            b.u32(e);
        }
        b.len(set.bringers.len());
        for &d in &set.bringers {
            b.u32(d);
        }
        b.u32(set.found);
        b.len(set.unsearched.len());
        for &d in &set.unsearched {
            b.u32(d);
        }
    }
    b.len(t.route_strings.len());
    for s in &t.route_strings {
        b.str(s);
    }
    b.len(t.route_chains.len());
    for c in &t.route_chains {
        b.len(c.len());
        for &w in c {
            b.u32(w);
        }
    }
    b.len(t.route_qual_paths.len());
    for path in &t.route_qual_paths {
        encode_qual_steps(b, path);
    }
    b.len(t.route_sets.len());
    for rs in &t.route_sets {
        b.u8(rs.flags);
        b.len(rs.names.len());
        for &(kind, val) in &rs.names {
            b.u8(kind);
            b.u32(val);
        }
        b.len(rs.routes.len());
        for rt in &rs.routes {
            b.u8(rt.tag);
            b.u32(rt.found);
            b.u32(rt.a);
            b.u32(rt.b);
            b.u32(rt.path);
        }
    }
}

#[allow(clippy::too_many_lines, reason = "encodes all written-reference table sections")]
pub(super) fn encode_refs(w: &mut Wr, s: &Refs) {
    let Refs::Table(t) = s else {
        w.len(0);
        return;
    };
    let mut b = Wr(Vec::new());
    encode_sets_and_routes(&mut b, t);
    b.len(t.entries.len());
    for e in &t.entries {
        for &x in &e.words {
            b.u32(x);
        }
        b.u8(e.role);
        b.u8(e.flags);
        b.u8(e.extra_flags);
        b.u8(e.how);
    }
    b.len(t.specs.len());
    for s in &t.specs {
        for &x in &s.words {
            b.u32(x);
        }
        b.u8(s.flags);
        b.u8(s.how);
        b.u8(s.unkeyed);
    }
    b.len(t.nodes.len());
    for n in &t.nodes {
        encode_node(&mut b, n);
    }
    b.len(t.udirs.len());
    for u in &t.udirs {
        for &x in u {
            b.u32(x);
        }
    }
    b.len(t.spec_ord_routes.len());
    for u in &t.spec_ord_routes {
        for &x in u {
            b.u32(x);
        }
    }
    b.len(t.leads.len());
    for l in &t.leads {
        for &x in l {
            b.u32(x);
        }
    }
    b.len(t.found_sets.len());
    for f in &t.found_sets {
        b.u8(f.how);
        b.u8(f.flags);
        b.len(f.decls.len());
        for &[d, g] in &f.decls {
            b.u32(d);
            b.u32(g);
        }
    }
    for rows in [&t.found_rows, &t.cand_rows, &t.token_less_cand_rows] {
        b.len(rows.len());
        for &[row, set] in rows {
            b.u32(row);
            b.u32(set);
        }
    }
    b.len(t.groups.len());
    for g in &t.groups {
        b.len(g.len());
        for &d in g {
            b.u32(d);
        }
    }
    encode_keys(&mut b, t);
    encode_token_less(&mut b, &t.token_less);
    encode_friend_head_refs(&mut b, &t.friend_head_refs);
    encode_search(&mut b, t);
    encode_refs_tail(&mut b, t);
    // A recorded table always includes its list counts: the length
    // tells it from the table off.
    w.len(b.0.len());
    w.0.extend_from_slice(&b.0);
}

#[allow(clippy::too_many_lines, reason = "encodes refs tail subtables in fixed wire order")]
fn encode_refs_tail(b: &mut Wr, t: &RefsRec) {
    b.len(t.ref_paths.len());
    for &(entry, path) in &t.ref_paths {
        b.u32(entry);
        path.encode(b);
    }
    b.len(t.pattern_paths.len());
    for &(entry, decl, path) in &t.pattern_paths {
        b.u32(entry);
        b.u32(decl);
        path.encode(b);
    }
    b.len(t.declared.len());
    for &[entry, decl] in &t.declared {
        b.u32(entry);
        b.u32(decl);
    }
    b.len(t.formed.len());
    for &(entry, kind, decl) in &t.formed {
        b.u32(entry);
        b.u8(kind);
        b.u32(decl);
    }
    b.len(t.def_only.len());
    for set in &t.def_only {
        b.u32(set.entry);
        b.u8(set.site);
        b.u8(set.base);
        b.u8(set.flags);
        b.len(set.routes.len());
        for (found, scope, steps) in &set.routes {
            b.u32(*found);
            b.u32(*scope);
            encode_qual_steps(b, steps);
        }
    }
    b.len(t.object_sites.len());
    for s in &t.object_sites {
        b.u32(s.entry);
        b.u8(s.site);
        b.u8(s.base);
        b.u8(u8::from(s.replaceable));
        b.u8(s.form);
        b.u8(s.gaps);
        b.len(s.rows.len());
        for &(spec, class, entity, outcome) in &s.rows {
            b.u32(spec);
            b.u32(class);
            b.u32(entity);
            b.u8(outcome);
        }
    }
    encode_proto_params(b, &t.proto_params);
    b.len(t.dtor_companions.len());
    for &[companion, primary] in &t.dtor_companions {
        b.u32(companion);
        b.u32(primary);
    }
    b.len(t.elaborated_tags.len());
    for &entry in &t.elaborated_tags {
        b.u32(entry);
    }
    b.len(t.pseudo_dtors.len());
    for &[expr, component, name] in &t.pseudo_dtors {
        b.u32(expr);
        b.u32(component);
        b.u32(name);
    }
    b.len(t.reflect_operands.len());
    for &id in &t.reflect_operands {
        b.u32(id);
    }
    b.len(t.stmt_ord_routes.len());
    for &[stmt, cand, rs] in &t.stmt_ord_routes {
        b.u32(stmt);
        b.u32(cand);
        b.u32(rs);
    }
    b.len(t.stmt_udirs.len());
    for &[stmt, cand, udir] in &t.stmt_udirs {
        b.u32(stmt);
        b.u32(cand);
        b.u32(udir);
    }
    b.len(t.stmt_pattern_origins.len());
    for &[rebuilt, root] in &t.stmt_pattern_origins {
        b.u32(rebuilt);
        b.u32(root);
    }
    b.len(t.known_divergences.len());
    for &(kind, loc, entity) in &t.known_divergences {
        b.u8(kind);
        b.u32(loc);
        b.u32(entity);
    }
    b.len(t.place_attempts.len());
    for &(tag, place, extra, key) in &t.place_attempts {
        b.u8(tag);
        b.u32(place);
        if tag == 4 {
            b.u32(extra);
        }
        b.u32(key);
    }
    encode_deduction_inputs(b, &t.deduction_inputs);
    b.len(t.place_incomplete.len());
    for &(key, reason) in &t.place_incomplete {
        b.u32(key);
        b.u8(reason);
    }
    b.len(t.inst_caller_events.len());
    for rec in &t.inst_caller_events {
        b.u32(rec.entity);
        b.u8(rec.reach);
        b.len(rec.events.len());
        for e in &rec.events {
            match e {
                InstCallerEvent::Miss => b.u8(INST_EVENT_MISS),
                InstCallerEvent::Inst { entity, reach } => {
                    b.u8(INST_EVENT_INST);
                    b.u32(*entity);
                    b.u8(*reach);
                }
                InstCallerEvent::Edge(d) => {
                    b.u8(d.kind);
                    b.u32(d.template);
                    b.args(&d.args);
                    b.u32(d.extra);
                }
            }
        }
    }
    b.len(t.fn_sig_keys.len());
    for (entity, keys) in &t.fn_sig_keys {
        b.u32(*entity);
        b.len(keys.len());
        for &k in keys {
            b.u32(k);
        }
    }
    encode_words(b, &t.extent_miss);
    encode_words(b, &t.exc_spec_miss);
    encode_made_by(b, &t.made_by);
    b.len(t.member_extent_miss.len());
    for &(c, m) in &t.member_extent_miss {
        b.u32(c);
        b.u32(m);
    }
    encode_words(b, &t.body_miss);
    encode_late(b, t);
    encode_words(b, &t.selection_miss);
    encode_template_ids(b, &t.template_ids);
}

/// Carried deduction-input provenance records (WP-5232).
fn encode_deduction_inputs(b: &mut Wr, recs: &[DeductionInputRec]) {
    b.len(recs.len());
    for rec in recs {
        b.u8(rec.place_tag);
        b.u32(rec.place);
        if rec.place_tag == 4 {
            b.u32(rec.place_extra);
        }
        b.u32(rec.template);
        b.u32(rec.key);
        b.u32(rec.spec);
        b.u8(rec.complete);
        b.len(rec.params.len());
        for (kind, ops) in &rec.params {
            b.u8(*kind);
            b.len(ops.len());
            for &op in ops {
                b.u32(op);
            }
        }
    }
}

/// Carried written template-id recognition records (§18.18).
fn encode_template_ids(b: &mut Wr, recs: &[TemplateIdImgRec]) {
    b.len(recs.len());
    for rec in recs {
        b.u32(rec.entry);
        b.u8(rec.name_kind);
        b.u32(rec.name_val);
        b.u32(rec.name_lo);
        b.u32(rec.name_hi);
        b.u32(rec.langle);
        b.u32(rec.rangle);
        b.u8(rec.context);
        b.u8(rec.flags);
        b.u32(rec.enclosing);
        b.u8(rec.basis_tag);
        b.u8(rec.basis_sub);
        b.u32(rec.basis_a);
        encode_words(b, &rec.basis_decls);
    }
}

/// A carried declaration-word set: its length, then each word.
fn encode_words(b: &mut Wr, words: &[u32]) {
    b.len(words.len());
    for &w in words {
        b.u32(w);
    }
}

/// The late-charge graph: vertices, pending bits, waiting keys (WP-5121).
fn encode_late(b: &mut Wr, t: &RefsRec) {
    b.len(t.late_vertices.len());
    for edges in &t.late_vertices {
        encode_late_edges(b, edges);
    }
    b.len(t.late_nodes.len());
    for n in &t.late_nodes {
        b.u8(n.tag);
        b.u32(n.decl);
        b.u32(n.vertex);
    }
    b.len(t.late_keys.len());
    for k in &t.late_keys {
        encode_late_deleg(b, &k.key);
        encode_late_edges(b, &k.edges);
    }
}

fn encode_late_deleg(b: &mut Wr, d: &DelegRec) {
    b.u8(d.kind);
    b.u32(d.template);
    b.args(&d.args);
    b.u32(d.extra);
}

fn encode_late_edges(b: &mut Wr, edges: &[LateEdgeRec]) {
    b.len(edges.len());
    for e in edges {
        match e {
            LateEdgeRec::Key(d) => {
                b.u8(0);
                encode_late_deleg(b, d);
            }
            LateEdgeRec::Vertex(v) => {
                b.u8(1);
                b.u32(*v);
            }
        }
    }
}

fn decode_late_deleg(r: &mut Rd) -> Res<DelegRec> {
    let kind = r.u8()?;
    Ok(DelegRec {
        kind,
        linked: false,
        attempt: false,
        template: r.u32()?,
        args: r.args_with_holes(matches!(
            SubstKind::from_u8(kind),
            Some(SubstKind::Satisfaction | SubstKind::NttpType)
        ))?,
        extra: r.u32()?,
    })
}

/// The importer's form of carried late-charge edges `recs`: a key mapped
/// by `key`, a vertex by its number here (`renumber`); sorted, and an edge
/// that does not map is left out.
fn image_late_edges(
    recs: &[LateEdgeRec],
    renumber: &[Option<u32>],
    mut key: impl FnMut(&DelegRec) -> Option<SubstDelegation>,
) -> Vec<LateEdge> {
    let mut edges: Vec<LateEdge> = recs
        .iter()
        .filter_map(|e| match e {
            LateEdgeRec::Key(d) => key(d).map(LateEdge::Key),
            LateEdgeRec::Vertex(w) => renumber[*w as usize].map(LateEdge::Vertex),
        })
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges
}

fn decode_late_edges(r: &mut Rd) -> Res<Vec<LateEdgeRec>> {
    let mut edges = Vec::new();
    for _ in 0..r.count(1 + 4)? {
        edges.push(match r.u8()? {
            0 => LateEdgeRec::Key(decode_late_deleg(r)?),
            1 => LateEdgeRec::Vertex(r.u32()?),
            _ => return bad("late-charge edge tag"),
        });
    }
    Ok(edges)
}

fn encode_made_by(b: &mut Wr, rows: &[MadeByRec]) {
    b.len(rows.len());
    for m in rows {
        b.u8(m.tag);
        b.u32(m.row);
        b.u8(m.kind);
        b.u8(m.unkeyed);
        b.len(m.keys.len());
        for &k in &m.keys {
            b.u32(k);
        }
    }
}

fn encode_proto_params(b: &mut Wr, rows: &[ProtoParamRec]) {
    b.len(rows.len());
    for p in rows {
        b.u32(p.ctx);
        b.u32(p.owner);
        b.u32(p.loc);
        b.u32(p.name);
        b.q(p.ty);
        b.u16(p.index);
        b.u16(p.flags);
    }
}

/// The section's friend template-head written-reference ranges
/// (spec/ast.md §23.4, §18.10.2; WP-3782).
fn encode_friend_head_refs(b: &mut Wr, rows: &[[u32; 4]]) {
    b.len(rows.len());
    for &[friend, idx, start, len] in rows {
        b.u32(friend);
        b.u32(idx);
        b.u32(start);
        b.u32(len);
    }
}

/// The section's operator search records and rows (spec/ast.md
/// §18.13.10; WP-3849), then the per-specialization misses (two words
/// each like a row; §18.9.4, WP-3919).
fn encode_search(b: &mut Wr, t: &RefsRec) {
    b.len(t.search_pool.len());
    for w in &t.search_pool {
        for &x in w {
            b.u32(x);
        }
    }
    for rows in [&t.search_rows, &t.spec_search_rows] {
        b.len(rows.len());
        for &[row, rec] in rows {
            b.u32(row);
            b.u32(rec);
        }
    }
    b.len(t.spec_misses.len());
    for &(spec, at, frame) in &t.spec_misses {
        b.u32(spec);
        b.u32(at);
        b.u8(frame);
    }
}

/// The section's token-less selection rows (spec/ast.md §18.15).
fn encode_token_less(b: &mut Wr, rows: &[TokenLessRec]) {
    b.len(rows.len());
    for r in rows {
        b.u8(r.cause_kind);
        for &x in &r.words {
            b.u32(x);
        }
        b.u8(r.role);
        b.u8(r.how);
        b.u8(r.flags);
    }
}

/// The section's substitution keys and their rows (spec/ast.md §18.14).
#[allow(clippy::too_many_lines, reason = "encodes keys, delegations, regions and outer_bounds")]
fn encode_keys(b: &mut Wr, t: &RefsRec) {
    // Diagnostic failure reasons store ordinals in the diagnostic table.
    let diag_schema = t.keys.iter().any(|key| key.failure.is_some());
    let flags = if t.keys_on { KEYS_ON } else { 0 };
    b.u8(flags | if diag_schema { KEYS_DIAG_SCHEMA } else { 0 });
    if diag_schema {
        b.u64(DIAG_SCHEMA_HASH);
    }
    b.len(t.keys.len());
    for k in &t.keys {
        b.u8(k.kind);
        b.u8(k.outcome);
        let diverged = if k.diverged { KEY_DIVERGED } else { 0 };
        let failed = if k.failure.is_some() { KEY_FAILED } else { 0 };
        let spelled = if k.spelling.is_some() { KEY_SPELLING } else { 0 };
        let skips = if k.skips.is_some() { KEY_SKIPS } else { 0 };
        let exempt = if k.exempt.is_empty() { 0 } else { KEY_EXEMPT };
        b.u8(diverged | failed | spelled | skips | exempt);
        b.u16(k.unaccounted);
        b.u16(k.foreign);
        b.u16(k.misses);
        b.u32(k.template);
        b.u32(k.region_decl);
        b.args(&k.args);
        b.u32(k.extra);
        match &k.deduced {
            None => b.u8(0),
            Some(l) => {
                b.u8(1);
                b.args(l);
            }
        }
        b.u32(k.rows);
        b.len(k.root.len());
        for x in &k.root {
            match x {
                SlotRec::NotReached(lookups) => {
                    b.u8(0);
                    b.u32(*lookups);
                }
                SlotRec::Failed => b.u8(1),
                SlotRec::Expr(e) => {
                    b.u8(2);
                    b.u32(*e);
                }
                SlotRec::Type(q) => {
                    b.u8(3);
                    b.q(*q);
                }
                SlotRec::Args(l) => {
                    b.u8(4);
                    b.args(l);
                }
            }
        }
        b.len(k.delegations.len());
        for d in &k.delegations {
            let linked = if d.linked { DELEG_LINKED } else { 0 };
            let attempt = if d.attempt { DELEG_ATTEMPT } else { 0 };
            b.u8(d.kind | linked | attempt);
            b.u32(d.template);
            b.args(&d.args);
            b.u32(d.extra);
        }
        b.len(k.not_reached.len());
        for &e in &k.not_reached {
            b.u32(e);
        }
        b.len(k.reach_short.len());
        for &e in &k.reach_short {
            b.u32(e);
        }
        if let Some(failure) = k.failure {
            b.u32(failure.entry);
            b.u16(failure.child);
            b.u16(failure.reason);
            b.u32(failure.after_failure);
        }
        if let Some(sp) = &k.spelling {
            b.u16(sp.written);
            b.u8(u8::from(sp.formed) | u8::from(sp.order_dependent) << 1 | sp.rest << 2);
            b.u32(sp.run_start);
            b.args(&sp.args);
            match sp.root {
                None => b.u8(0),
                Some(q) => {
                    b.u8(1);
                    b.q(q);
                }
            }
        }
        if let Some(s) = &k.skips {
            b.u32(s.unrecorded);
            b.u16(s.charged);
            b.len(s.names.len());
            for n in &s.names {
                b.u32(n.entry);
                b.u32(n.at);
                b.u8(n.reason);
                b.u16(n.stop);
            }
            b.len(s.stops.len());
            for &(at, ordinal) in &s.stops {
                b.u32(at);
                b.u32(ordinal);
            }
        }
        if !k.exempt.is_empty() {
            b.len(k.exempt.len());
            for (d, reason) in &k.exempt {
                encode_late_deleg(b, d);
                b.u8(*reason);
            }
        }
    }
    b.len(t.key_rows.len());
    for r in &t.key_rows {
        for &x in &r.words {
            b.u32(x);
        }
        b.u8(r.flags);
        b.u8(r.how);
    }
    b.u32(t.keys_left_out[0]);
    b.u32(t.keys_left_out[1]);
    b.u32(t.suspended);
    b.len(t.arg_lists.len());
    for &[h, lo, hi] in &t.arg_lists {
        b.u32(h);
        b.u32(lo);
        b.u32(hi);
    }
    b.len(t.key_regions.len());
    for reg in &t.key_regions {
        b.u32(reg.decl);
        b.len(reg.spans.len());
        for sp in &reg.spans {
            b.u32(sp.lo);
            b.u32(sp.hi);
            b.u8(sp.part);
            b.u16(sp.index);
        }
    }
    b.len(t.key_outer_bounds.len());
    for ob in &t.key_outer_bounds {
        b.u32(ob.decl);
        b.len(ob.entries.len());
        for &[e, spec] in &ob.entries {
            b.u32(e);
            b.u32(spec);
        }
    }
    for list in [&t.key_passes, &t.key_fail_regions] {
        b.len(list.len());
        for d in list {
            b.u32(d.template);
            b.args(&d.args);
            b.u32(d.extra);
        }
    }
    b.len(t.judged_checks.len());
    for (template, args) in &t.judged_checks {
        b.u32(*template);
        b.args(args);
    }
}

/// The `N` words of a fixed-size record, in order.
fn u32_words<const N: usize>(r: &mut Rd) -> Res<[u32; N]> {
    let mut words = [0; N];
    for x in &mut words {
        *x = r.u32()?;
    }
    Ok(words)
}

fn decode_sets_and_routes(r: &mut Rd<'_>, t: &mut RefsRec) -> Res<()> {
    for _ in 0..r.count(ADL_SET_BYTES)? {
        let (ns, cls) = (r.u32()?, r.u32()?);
        let m = r.count(4)?;
        let mut list = Vec::with_capacity(m);
        for _ in 0..m {
            list.push(r.u32()?);
        }
        let me = r.count(4)?;
        let mut bringer_ends = Vec::with_capacity(me);
        for _ in 0..me {
            bringer_ends.push(r.u32()?);
        }
        let mb = r.count(4)?;
        let mut bringers = Vec::with_capacity(mb);
        for _ in 0..mb {
            bringers.push(r.u32()?);
        }
        let found = r.u32()?;
        let mu = r.count(4)?;
        let mut unsearched = Vec::with_capacity(mu);
        for _ in 0..mu {
            unsearched.push(r.u32()?);
        }
        t.sets.push(AdlSetRec { ns, cls, list, bringer_ends, bringers, found, unsearched });
    }
    for _ in 0..r.count(4)? {
        t.route_strings.push(r.str()?);
    }
    for _ in 0..r.count(4)? {
        let n = r.count(4)?;
        let mut words = Vec::with_capacity(n);
        for _ in 0..n {
            words.push(r.u32()?);
        }
        t.route_chains.push(words);
    }
    for _ in 0..r.count(4)? {
        t.route_qual_paths.push(decode_qual_steps(r)?);
    }
    for _ in 0..r.count(ROUTE_SET_BYTES)? {
        let flags = r.u8()?;
        let mn = r.count(ROUTE_NAME_BYTES)?;
        let mut names = Vec::with_capacity(mn);
        for _ in 0..mn {
            names.push((r.u8()?, r.u32()?));
        }
        let mr = r.count(ROUTE_ITEM_BYTES)?;
        let mut routes = Vec::with_capacity(mr);
        for _ in 0..mr {
            routes.push(RouteImgRec {
                tag: r.u8()?,
                found: r.u32()?,
                a: r.u32()?,
                b: r.u32()?,
                path: r.u32()?,
            });
        }
        t.route_sets.push(RouteSetImgRec { flags, names, routes });
    }
    Ok(())
}

/// Reads the section; `want`: the importer records (otherwise the
/// section is skipped undecoded).
#[allow(clippy::too_many_lines, reason = "decodes all written-ref sub-tables in sequence")]
pub(super) fn decode_refs(r: &mut Rd, want: bool) -> Res<Refs> {
    let n = r.count(1)?;
    if n == 0 {
        return Ok(Refs::Off);
    }
    let bytes = r.take(n)?;
    if !want {
        return Ok(Refs::Skipped);
    }
    let mut r = Rd(bytes);
    let mut t = RefsRec::default();
    decode_sets_and_routes(&mut r, &mut t)?;
    for _ in 0..r.count(ENTRY_BYTES)? {
        let words = u32_words(&mut r)?;
        t.entries.push(EntryRec {
            words,
            role: r.u8()?,
            flags: r.u8()?,
            extra_flags: r.u8()?,
            how: r.u8()?,
        });
    }
    for _ in 0..r.count(SPEC_BYTES)? {
        let words = u32_words(&mut r)?;
        t.specs.push(SpecRec { words, flags: r.u8()?, how: r.u8()?, unkeyed: r.u8()? });
    }
    for _ in 0..r.count(NODE_BYTES)? {
        t.nodes.push(match r.u8()? {
            0 => NodeRec::Expr { entry: r.u32()?, expr: r.u32()? },
            1 => NodeRec::Type { entry: r.u32()?, ty: r.q()?, loc: r.u32()? },
            2 => NodeRec::Decl { entry: r.u32()?, decl: r.u32()? },
            3 => NodeRec::Oper { entry: r.u32()?, expr: r.u32()?, slot: r.u8()?, head: r.u32()? },
            4 => NodeRec::Template { entry: r.u32()?, ty: r.u32()?, loc: r.u32()? },
            5 => NodeRec::DeclType { entry: r.u32()?, decl: r.u32()?, head: r.u32()? },
            6 => NodeRec::ExprType { entry: r.u32()?, expr: r.u32()?, head: r.u32()? },
            7 => NodeRec::Base { entry: r.u32()?, decl: r.u32()?, loc: r.u32()?, head: r.u32()? },
            8 => {
                NodeRec::MemInit { entry: r.u32()?, decl: r.u32()?, loc: r.u32()?, head: r.u32()? }
            }
            9 => NodeRec::ExprRow { entry: r.u32()?, expr: r.u32()?, head: r.u32()? },
            _ => return bad("bad written-reference pattern node"),
        });
    }
    for _ in 0..r.count(UDIR_BYTES)? {
        t.udirs.push([r.u32()?, r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(UDIR_BYTES)? {
        t.spec_ord_routes.push([r.u32()?, r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(LEAD_BYTES)? {
        t.leads.push(u32_words(&mut r)?);
    }
    for _ in 0..r.count(FOUND_SET_BYTES)? {
        let (how, flags) = (r.u8()?, r.u8()?);
        let m = r.count(8)?;
        let mut decls = Vec::with_capacity(m);
        for _ in 0..m {
            decls.push([r.u32()?, r.u32()?]);
        }
        t.found_sets.push(FoundRec { how, flags, decls });
    }
    for rows in [&mut t.found_rows, &mut t.cand_rows, &mut t.token_less_cand_rows] {
        for _ in 0..r.count(FOUND_ROW_BYTES)? {
            rows.push([r.u32()?, r.u32()?]);
        }
    }
    for _ in 0..r.count(GROUP_BYTES)? {
        let m = r.count(4)?;
        let mut g = Vec::with_capacity(m);
        for _ in 0..m {
            g.push(r.u32()?);
        }
        t.groups.push(g);
    }
    decode_keys(&mut r, &mut t)?;
    for _ in 0..r.count(TOKEN_LESS_BYTES)? {
        let cause_kind = r.u8()?;
        let words = u32_words(&mut r)?;
        t.token_less.push(TokenLessRec {
            cause_kind,
            words,
            role: r.u8()?,
            how: r.u8()?,
            flags: r.u8()?,
        });
    }
    for _ in 0..r.count(FRIEND_HEAD_REF_BYTES)? {
        t.friend_head_refs.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(SEARCH_BYTES)? {
        t.search_pool.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
    }
    // The search rows (two words each), then the misses (two words + frame byte).
    for rows in [&mut t.search_rows, &mut t.spec_search_rows] {
        for _ in 0..r.count(SEARCH_ROW_BYTES)? {
            rows.push([r.u32()?, r.u32()?]);
        }
    }
    for _ in 0..r.count(SPEC_MISS_BYTES)? {
        t.spec_misses.push((r.u32()?, r.u32()?, r.u8()?));
    }
    decode_refs_tail(&mut r, &mut t)?;
    if !r.0.is_empty() {
        return bad("trailing bytes in the written references");
    }
    Ok(Refs::Table(Box::new(t)))
}

fn encode_qual_steps(b: &mut Wr, steps: &[QualStepRec]) {
    b.len(steps.len());
    for &step in steps {
        let (tag, word) = match step {
            QualStepRec::Udir(w) => (0, w),
            QualStepRec::Inline(w) => (1, w),
            QualStepRec::AnonRecord(w) => (2, w),
        };
        b.u8(tag);
        b.u32(word);
    }
}

fn decode_qual_steps(r: &mut Rd<'_>) -> Res<Vec<QualStepRec>> {
    let n = r.count(QUAL_STEP_BYTES)?;
    let mut steps = Vec::with_capacity(n);
    for _ in 0..n {
        steps.push(match r.u8()? {
            0 => QualStepRec::Udir(r.u32()?),
            1 => QualStepRec::Inline(r.u32()?),
            2 => QualStepRec::AnonRecord(r.u32()?),
            _ => return bad("bad namespace lookup path step"),
        });
    }
    Ok(steps)
}

#[allow(clippy::too_many_lines, reason = "decodes refs tail subtables in fixed wire order")]
fn decode_refs_tail(r: &mut Rd<'_>, t: &mut RefsRec) -> Res<()> {
    for _ in 0..r.count(REF_PATH_BYTES)? {
        t.ref_paths.push((r.u32()?, UdirPathRec::decode(r)?));
    }
    for _ in 0..r.count(PATTERN_PATH_BYTES)? {
        t.pattern_paths.push((r.u32()?, r.u32()?, UdirPathRec::decode(r)?));
    }
    for _ in 0..r.count(DECLARED_BYTES)? {
        t.declared.push([r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(FORMED_BYTES)? {
        t.formed.push((r.u32()?, r.u8()?, r.u32()?));
    }
    for _ in 0..r.count(DEF_ONLY_BYTES)? {
        let (entry, site, base, flags) = (r.u32()?, r.u8()?, r.u8()?, r.u8()?);
        let n = r.count(DEF_ONLY_ROUTE_BYTES)?;
        let mut routes = Vec::with_capacity(n);
        for _ in 0..n {
            routes.push((r.u32()?, r.u32()?, decode_qual_steps(r)?));
        }
        t.def_only.push(DefOnlyRec { entry, site, base, flags, routes });
    }
    for _ in 0..r.count(OBJECT_SITE_BYTES)? {
        let entry = r.u32()?;
        let (site, base) = (r.u8()?, r.u8()?);
        let replaceable = match r.u8()? {
            0 => false,
            1 => true,
            _ => return bad("bad object-class lookup site"),
        };
        let (form, gaps) = (r.u8()?, r.u8()?);
        let n = r.count(OBJECT_LOOKUP_BYTES)?;
        let mut rows = Vec::with_capacity(n);
        for _ in 0..n {
            rows.push((r.u32()?, r.u32()?, r.u32()?, r.u8()?));
        }
        t.object_sites.push(ObjectSiteRec { entry, site, base, replaceable, form, gaps, rows });
    }
    for _ in 0..r.count(PROTO_PARAM_BYTES)? {
        t.proto_params.push(ProtoParamRec {
            ctx: r.u32()?,
            owner: r.u32()?,
            loc: r.u32()?,
            name: r.u32()?,
            ty: r.q()?,
            index: r.u16()?,
            flags: r.u16()?,
        });
    }
    for _ in 0..r.count(DTOR_COMPANION_BYTES)? {
        t.dtor_companions.push([r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(ELABORATED_TAG_BYTES)? {
        t.elaborated_tags.push(r.u32()?);
    }
    for _ in 0..r.count(PSEUDO_DTOR_BYTES)? {
        t.pseudo_dtors.push([r.u32()?, r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(size_of::<u32>())? {
        t.reflect_operands.push(r.u32()?);
    }
    for _ in 0..r.count(STMT_ORD_ROUTE_BYTES)? {
        t.stmt_ord_routes.push([r.u32()?, r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(STMT_UDIR_BYTES)? {
        t.stmt_udirs.push([r.u32()?, r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(STMT_ORIGIN_BYTES)? {
        t.stmt_pattern_origins.push([r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(KNOWN_DIVERGENCE_BYTES)? {
        t.known_divergences.push((r.u8()?, r.u32()?, r.u32()?));
    }
    for _ in 0..r.count(9)? {
        let tag = r.u8()?;
        let place = r.u32()?;
        let extra = if tag == 4 { r.u32()? } else { 0 };
        let key = r.u32()?;
        t.place_attempts.push((tag, place, extra, key));
    }
    decode_deduction_inputs(r, &mut t.deduction_inputs)?;
    for _ in 0..r.count(5)? {
        t.place_incomplete.push((r.u32()?, r.u8()?));
    }
    for _ in 0..r.count(4 + 1 + 1)? {
        let entity = r.u32()?;
        let reach = r.u8()?;
        let mut events = Vec::new();
        for _ in 0..r.count(1)? {
            let kind = r.u8()?;
            events.push(if kind == INST_EVENT_MISS {
                InstCallerEvent::Miss
            } else if kind == INST_EVENT_INST {
                InstCallerEvent::Inst { entity: r.u32()?, reach: r.u8()? }
            } else {
                InstCallerEvent::Edge(DelegRec {
                    kind,
                    linked: false,
                    attempt: false,
                    template: r.u32()?,
                    args: r.args_with_holes(matches!(
                        SubstKind::from_u8(kind),
                        Some(SubstKind::Satisfaction | SubstKind::NttpType)
                    ))?,
                    extra: r.u32()?,
                })
            });
        }
        t.inst_caller_events.push(InstCallerRec { entity, reach, events });
    }
    for _ in 0..r.count(4 + 1)? {
        let entity = r.u32()?;
        let mut keys = Vec::new();
        for _ in 0..r.count(4)? {
            keys.push(r.u32()?);
        }
        t.fn_sig_keys.push((entity, keys));
    }
    for _ in 0..r.count(4)? {
        t.extent_miss.push(r.u32()?);
    }
    for _ in 0..r.count(4)? {
        t.exc_spec_miss.push(r.u32()?);
    }
    for _ in 0..r.count(1 + 4 + 1 + 1 + 1)? {
        let (tag, row, kind, unkeyed) = (r.u8()?, r.u32()?, r.u8()?, r.u8()?);
        let mut keys = Vec::new();
        for _ in 0..r.count(4)? {
            keys.push(r.u32()?);
        }
        t.made_by.push(MadeByRec { tag, row, kind, unkeyed, keys });
    }
    for _ in 0..r.count(8)? {
        t.member_extent_miss.push((r.u32()?, r.u32()?));
    }
    for _ in 0..r.count(4)? {
        t.body_miss.push(r.u32()?);
    }
    decode_late(r, t)?;
    for _ in 0..r.count(4)? {
        t.selection_miss.push(r.u32()?);
    }
    decode_template_ids(r, &mut t.template_ids)
}

/// Inverse of [`encode_deduction_inputs`].
fn decode_deduction_inputs(r: &mut Rd<'_>, out: &mut Vec<DeductionInputRec>) -> Res<()> {
    for _ in 0..r.count(19)? {
        let place_tag = r.u8()?;
        let place = r.u32()?;
        let place_extra = if place_tag == 4 { r.u32()? } else { 0 };
        let template = r.u32()?;
        let key = r.u32()?;
        let spec = r.u32()?;
        let complete = r.u8()?;
        let mut params = Vec::new();
        for _ in 0..r.count(2)? {
            let kind = r.u8()?;
            let mut ops = Vec::new();
            for _ in 0..r.count(4)? {
                ops.push(r.u32()?);
            }
            params.push((kind, ops));
        }
        out.push(DeductionInputRec {
            place_tag,
            place,
            place_extra,
            template,
            key,
            spec,
            complete,
            params,
        });
    }
    Ok(())
}

/// Inverse of [`encode_template_ids`].
fn decode_template_ids(r: &mut Rd<'_>, out: &mut Vec<TemplateIdImgRec>) -> Res<()> {
    for _ in 0..r.count(9 * 4 + 5)? {
        let entry = r.u32()?;
        let name_kind = r.u8()?;
        let name_val = r.u32()?;
        let name_lo = r.u32()?;
        let name_hi = r.u32()?;
        let langle = r.u32()?;
        let rangle = r.u32()?;
        let context = r.u8()?;
        let flags = r.u8()?;
        let enclosing = r.u32()?;
        let basis_tag = r.u8()?;
        let basis_sub = r.u8()?;
        let basis_a = r.u32()?;
        let mut basis_decls = Vec::new();
        for _ in 0..r.count(4)? {
            basis_decls.push(r.u32()?);
        }
        out.push(TemplateIdImgRec {
            entry,
            name_kind,
            name_val,
            name_lo,
            name_hi,
            langle,
            rangle,
            context,
            flags,
            enclosing,
            basis_tag,
            basis_sub,
            basis_a,
            basis_decls,
        });
    }
    Ok(())
}

/// Inverse of [`encode_late`].
fn decode_late(r: &mut Rd<'_>, t: &mut RefsRec) -> Res<()> {
    for _ in 0..r.count(4)? {
        let edges = decode_late_edges(r)?;
        t.late_vertices.push(edges);
    }
    for _ in 0..r.count(1 + 4 + 4)? {
        let (tag, decl, vertex) = (r.u8()?, r.u32()?, r.u32()?);
        t.late_nodes.push(LateNodeRec { tag, decl, vertex });
    }
    for _ in 0..r.count(1 + 4 + 1 + 4 + 4)? {
        let key = decode_late_deleg(r)?;
        let edges = decode_late_edges(r)?;
        t.late_keys.push(LateKeyRec { key, edges });
    }
    Ok(())
}

/// The substitution keys at the end of the section (spec/ast.md
/// §18.14.5): `keys_on`, the keys with their roots, their rows and the
/// counts of the keys left out.
#[allow(clippy::too_many_lines, reason = "decodes keys, delegations, regions and outer_bounds")]
fn decode_keys(r: &mut Rd<'_>, t: &mut RefsRec) -> Res<()> {
    let flags = r.u8()?;
    if flags & !(KEYS_ON | KEYS_DIAG_SCHEMA) != 0 {
        return bad("bad written-reference keys");
    }
    t.keys_on = flags & KEYS_ON != 0;
    let diag_schema = flags & KEYS_DIAG_SCHEMA != 0;
    if diag_schema && r.u64()? != DIAG_SCHEMA_HASH {
        return bad("unsupported diagnostic ids in written-reference keys");
    }
    for _ in 0..r.count(KEY_BYTES)? {
        let (kind, outcome) = (r.u8()?, r.u8()?);
        let flags = r.u8()?;
        if flags & !(KEY_DIVERGED | KEY_FAILED | KEY_SPELLING | KEY_SKIPS | KEY_EXEMPT) != 0 {
            return bad("bad written-reference key flags");
        }
        let (unaccounted, foreign, misses) = (r.u16()?, r.u16()?, r.u16()?);
        let (template, region_decl) = (r.u32()?, r.u32()?);
        let args = r.args_with_holes(matches!(
            SubstKind::from_u8(kind),
            Some(SubstKind::Satisfaction | SubstKind::NttpType)
        ))?;
        let extra = r.u32()?;
        let deduced = match r.u8()? {
            0 => None,
            1 => Some(r.args()?),
            _ => return bad("bad written-reference key"),
        };
        let rows = r.u32()?;
        let mut root = Vec::new();
        for _ in 0..r.count(1)? {
            root.push(match r.u8()? {
                0 => SlotRec::NotReached(r.u32()?),
                1 => SlotRec::Failed,
                2 => SlotRec::Expr(r.u32()?),
                3 => SlotRec::Type(r.q()?),
                4 => SlotRec::Args(r.args()?),
                _ => return bad("bad written-reference root slot"),
            });
        }
        let mut delegations = Vec::new();
        for _ in 0..r.count(DELEG_BYTES)? {
            let word = r.u8()?;
            let kind = word & !(DELEG_LINKED | DELEG_ATTEMPT);
            delegations.push(DelegRec {
                kind,
                linked: word & DELEG_LINKED != 0,
                attempt: word & DELEG_ATTEMPT != 0,
                template: r.u32()?,
                args: r.args_with_holes(matches!(
                    SubstKind::from_u8(kind),
                    Some(SubstKind::Satisfaction | SubstKind::NttpType)
                ))?,
                extra: r.u32()?,
            });
        }
        let mut not_reached = Vec::new();
        for _ in 0..r.count(4)? {
            not_reached.push(r.u32()?);
        }
        let mut reach_short = Vec::new();
        for _ in 0..r.count(4)? {
            reach_short.push(r.u32()?);
        }
        let failure = if flags & KEY_FAILED != 0 {
            if !diag_schema {
                return bad("missing diagnostic schema for a written-reference failure");
            }
            Some(FailureRec {
                entry: r.u32()?,
                child: r.u16()?,
                reason: r.u16()?,
                after_failure: r.u32()?,
            })
        } else {
            None
        };
        let spelling = if flags & KEY_SPELLING != 0 {
            let written = r.u16()?;
            let bits = r.u8()?;
            let run_start = r.u32()?;
            let args = r.args_with_holes(matches!(
                SubstKind::from_u8(kind),
                Some(SubstKind::Satisfaction | SubstKind::NttpType)
            ))?;
            let root = match r.u8()? {
                0 => None,
                1 => Some(r.q()?),
                _ => return bad("bad written-reference key spelling"),
            };
            Some(SpellRec {
                written,
                formed: bits & 1 != 0,
                order_dependent: bits & 2 != 0,
                rest: bits >> 2,
                args,
                root,
                run_start,
            })
        } else {
            None
        };
        let skips = if flags & KEY_SKIPS != 0 {
            let (unrecorded, charged) = (r.u32()?, r.u16()?);
            let mut names = Vec::new();
            for _ in 0..r.count(SKIP_NAME_BYTES)? {
                let (entry, at, reason, stop) = (r.u32()?, r.u32()?, r.u8()?, r.u16()?);
                names.push(SkipNameRec { entry, at, reason, stop });
            }
            let mut stops = Vec::new();
            for _ in 0..r.count(SKIP_STOP_BYTES)? {
                stops.push((r.u32()?, r.u32()?));
            }
            Some(SkipsRec { unrecorded, charged, names, stops })
        } else {
            None
        };
        let mut exempt = Vec::new();
        if flags & KEY_EXEMPT != 0 {
            for _ in 0..r.count(DELEG_BYTES + 1)? {
                exempt.push((decode_late_deleg(r)?, r.u8()?));
            }
        }
        t.keys.push(KeyRec {
            kind,
            outcome,
            diverged: flags & KEY_DIVERGED != 0,
            unaccounted,
            foreign,
            misses,
            template,
            region_decl,
            args,
            extra,
            deduced,
            rows,
            root,
            delegations,
            not_reached,
            reach_short,
            failure,
            spelling,
            skips,
            exempt,
        });
    }
    for _ in 0..r.count(KEY_ROW_BYTES)? {
        let mut words = [0; 7];
        for x in &mut words {
            *x = r.u32()?;
        }
        t.key_rows.push(KeyRowRec { words, flags: r.u8()?, how: r.u8()? });
    }
    t.keys_left_out = [r.u32()?, r.u32()?];
    t.suspended = r.u32()?;
    for _ in 0..r.count(12)? {
        t.arg_lists.push([r.u32()?, r.u32()?, r.u32()?]);
    }
    for _ in 0..r.count(8)? {
        let decl = r.u32()?;
        let mut spans = Vec::new();
        for _ in 0..r.count(REGION_SPAN_BYTES)? {
            spans.push(RegionSpanRec {
                lo: r.u32()?,
                hi: r.u32()?,
                part: r.u8()?,
                index: r.u16()?,
            });
        }
        t.key_regions.push(RegionRec { decl, spans });
    }
    for _ in 0..r.count(8)? {
        let decl = r.u32()?;
        let mut entries = Vec::new();
        for _ in 0..r.count(8)? {
            entries.push([r.u32()?, r.u32()?]);
        }
        t.key_outer_bounds.push(OuterBoundRec { decl, entries });
    }
    for fail in [false, true] {
        for _ in 0..r.count(4 + 4 + 4)? {
            let d = DelegRec {
                kind: SubstKind::Deduction as u8,
                linked: false,
                attempt: false,
                template: r.u32()?,
                args: r.args_with_holes(false)?,
                extra: r.u32()?,
            };
            if fail { t.key_fail_regions.push(d) } else { t.key_passes.push(d) }
        }
    }
    for _ in 0..r.count(4 + 4)? {
        t.judged_checks.push((r.u32()?, r.args_with_holes(true)?));
    }
    Ok(())
}

/// The definition-only records name entries without routes, once each, and
/// only a complete record lists routes or is ambiguous (spec/ast.md
/// §18.16.9, WP-5764).
fn def_only_ok(img: &Image, t: &RefsRec, word_ok: &dyn Fn(u32) -> bool) -> bool {
    t.def_only.windows(2).all(|w| w[0].entry < w[1].entry)
        && t.def_only.iter().all(|set| {
            t.entries.get(set.entry as usize).is_some_and(|e| e.words[8] == NONE)
                && usize::from(set.site) < DefOnlySite::ALL.len()
                && usize::from(set.base) < DependentBaseAnswer::ALL.len()
                && set.flags & !(ROUTES_COMPLETE | ROUTES_AMBIGUOUS) == 0
                && (set.flags & ROUTES_COMPLETE != 0 || (set.flags == 0 && set.routes.is_empty()))
                && set.routes.iter().all(|(found, scope, steps)| {
                    let mut seen = FxHashSet::default();
                    word_ok(*found)
                        && word_ok(*scope)
                        && steps.iter().all(|&s| seen.insert(s) && qual_step_ok(img, s))
                })
        })
}

/// The object-class lookup sites are unrooted first components, once each,
/// and their rows are distinct and well formed (spec/ast.md §18.16.10,
/// WP-5770).
fn object_sites_ok(t: &RefsRec, word_ok: &dyn Fn(u32) -> bool) -> bool {
    use ObjectLookupOutcome as O;
    t.object_sites.windows(2).all(|w| w[0].entry < w[1].entry)
        && t.object_sites.iter().all(|s| {
            let mut seen = FxHashSet::default();
            let rooted = s.form == ObjectSiteForm::Rooted as u8;
            let root = if rooted { Q_GLOBAL } else { NONE };
            t.entries
                .get(s.entry as usize)
                .is_some_and(|e| e.role == RefRole::Nns as u8 && e.words[5] == root)
                && usize::from(s.site) < DefOnlySite::ALL.len()
                && usize::from(s.base) < DependentBaseAnswer::ALL.len()
                && usize::from(s.form) < ObjectSiteForm::ALL.len()
                && ObjectLookupGaps::from_bits(s.gaps).is_some()
                && s.rows.iter().all(|&row| {
                    let (spec, class, entity, outcome) = row;
                    let lost = outcome & CLASS_NOT_CARRIED != 0;
                    let Some(&o) = O::ALL.get(usize::from(outcome & !CLASS_NOT_CARRIED)) else {
                        return false;
                    };
                    seen.insert(row)
                        && (o == O::NotLookedUp) == rooted
                        && word_ok(spec)
                        && match class {
                            NONE => lost || matches!(o, O::NotFound | O::NotLookedUp),
                            class => !lost && word_ok(class),
                        }
                        && if matches!(o, O::NotFound | O::Ambiguous | O::NotLookedUp) {
                            entity == NONE
                        } else {
                            entity != NONE && word_ok(entity)
                        }
                })
        })
}

fn sets_and_routes_ok(t: &RefsRec, word_ok: &dyn Fn(u32) -> bool) -> bool {
    let d_ok = |w: u32| w == NONE || word_ok(w);
    let path_ok = |w: u32| w == NONE || (w as usize) < t.route_qual_paths.len();
    let nstr = t.route_strings.len() as u32;
    let ok_sets = t.sets.iter().all(|s| {
        let base_ok = u64::from(s.ns) + u64::from(s.cls) <= s.list.len() as u64
            && s.list.iter().all(|&w| word_ok(w));
        let bringers_ok = if s.bringer_ends.is_empty() {
            s.bringers.is_empty()
        } else {
            s.bringer_ends.len() == s.ns as usize && {
                let mut prev = 0u32;
                let mut mono = true;
                for &end in &s.bringer_ends {
                    if end <= prev {
                        mono = false;
                        break;
                    }
                    prev = end;
                }
                mono && prev as usize == s.bringers.len() && s.bringers.iter().all(|&w| word_ok(w))
            }
        };
        // Places belong to a candidate set that has the mark.
        let marked = |f: &FoundRec| f.flags & FOUND_INCOMPLETE_UNSEARCHED != 0;
        let unsearched_ok = s.unsearched.is_empty()
            || t.found_sets.get(s.found as usize).is_some_and(marked)
                && s.unsearched.iter().all(|&w| word_ok(w));
        base_ok && bringers_ok && unsearched_ok
    });
    let ok_route_sets = t.route_sets.iter().all(|rs| {
        rs.flags & !(ROUTES_COMPLETE | ROUTES_AMBIGUOUS) == 0
            && rs.names.iter().all(|&(kind, val)| match kind {
                0 | 2 => val < nstr,
                1 => u8::try_from(val).ok().and_then(OverloadedOperator::from_u8).is_some(),
                _ => false,
            })
            && rs.routes.iter().all(|rt| match rt.tag {
                0 => word_ok(rt.found) && word_ok(rt.a) && d_ok(rt.b) && path_ok(rt.path),
                1 | 2 | 5 => word_ok(rt.found) && word_ok(rt.a) && rt.b == NONE && rt.path == NONE,
                3 => {
                    word_ok(rt.found)
                        && word_ok(rt.a)
                        && (rt.b as usize) < t.route_chains.len()
                        && path_ok(rt.path)
                }
                4 => word_ok(rt.found) && word_ok(rt.a) && rt.b == NONE && path_ok(rt.path),
                _ => false,
            })
    });
    let ok_chains = t.route_chains.iter().all(|c| c.len() >= 2 && c.iter().all(|&w| word_ok(w)));
    ok_sets && ok_route_sets && ok_chains
}

fn is_namespace(img: &Image, w: u32) -> bool {
    img.decls.get(w as usize).is_some_and(|d| matches!(d.payload, super::Payload::Namespace))
}

fn qual_step_ok(img: &Image, step: QualStepRec) -> bool {
    match step {
        QualStepRec::Udir(w) => img
            .decls
            .get(w as usize)
            .is_some_and(|d| matches!(d.payload, super::Payload::UsingDir { .. })),
        QualStepRec::Inline(w) => is_namespace(img, w) && img.scopes.is_inline_namespace(w),
        QualStepRec::AnonRecord(w) => super::anon::anon_class(img, w),
    }
}

fn qual_paths_ok(img: &Image, t: &RefsRec) -> bool {
    let mut unique_paths = FxHashSet::default();
    t.route_qual_paths.iter().all(|path| {
        !path.is_empty() && unique_paths.insert(path.as_slice()) && {
            let mut seen = FxHashSet::default();
            path.iter().all(|&step| seen.insert(step) && qual_step_ok(img, step))
        }
    }) && t.route_sets.iter().flat_map(|set| &set.routes).all(|r| match r.tag {
        4 => r.a == LEX_TU || is_namespace(img, r.a),
        5 => member_route_class_ok(img, r.a),
        _ => true,
    })
}

/// A class carried directly, by a class-template specialization record,
/// or by a reference to an instantiated member class.
fn member_route_class_ok(img: &Image, class: u32) -> bool {
    use super::Payload;

    img.decls.get(class as usize).is_some_and(|d| match d.payload {
        Payload::Record { .. } => true,
        Payload::Spec { template, .. } => img
            .decls
            .get(template as usize)
            .is_some_and(|d| matches!(d.payload, Payload::Template { kind: 1, .. })),
        Payload::Member { pattern, .. } => img
            .decls
            .get(pattern as usize)
            .is_some_and(|d| matches!(d.payload, Payload::Record { .. })),
        _ => false,
    })
}

/// Check the independent paths against declaration records and the shared
/// chain pool (WP-4004). Each referenced chain is checked only once.
fn ref_paths_ok(img: &Image, t: &RefsRec, word_ok: &dyn Fn(u32) -> bool, ne: u32) -> bool {
    let directive_ok = |w: u32| {
        img.decls
            .get(w as usize)
            .is_some_and(|d| matches!(d.payload, super::Payload::UsingDir { .. }))
    };
    let mut checked = FxHashSet::default();
    let mut path_ok = |path| match path {
        UdirPathRec::FailClosed => true,
        UdirPathRec::One(d) => directive_ok(d),
        UdirPathRec::Chain(c) => {
            !checked.insert(c)
                || t.route_chains.get(c as usize).is_some_and(|dirs| {
                    let mut seen = FxHashSet::default();
                    dirs.len() >= 2 && dirs.iter().all(|&d| directive_ok(d) && seen.insert(d))
                })
        }
    };
    t.ref_paths.windows(2).all(|w| w[0].0 < w[1].0)
        && t.ref_paths.iter().all(|&(entry, path)| entry < ne && path_ok(path))
        && t.pattern_paths.windows(2).all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1))
        && t.pattern_paths.iter().all(|&(entry, d, path)| entry < ne && word_ok(d) && path_ok(path))
}

/// Every word of the section is in range: declarations are records, the
/// translation unit or parameters, entries and sets the section's, a
/// qualifier precedes its entry, roles and lookups are known, pattern
/// nodes name body expressions and types.
#[allow(clippy::too_many_lines, reason = "one check per list of the section, in format order")]
#[allow(
    clippy::bad_bit_mask,
    reason = "all extra-flag bits are assigned; still rejects a bit freed later"
)]
pub(super) fn validate_refs(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    let Refs::Table(t) = &img.refs else { return Ok(()) };
    let nparams = super::body::param_count(img) as u32;
    let nproto = t.proto_params.len() as u32;
    let word_ok_non_proto =
        |w: u32| w == LEX_TU || (w & (PARAM | PROTO_PARAM) == 0 && (w as usize) < img.decls.len());
    let word_ok = |w: u32| {
        word_ok_non_proto(w)
            || (w != LEX_TU
                && w != NONE
                && ((w & PARAM != 0 && w & PROTO_PARAM == 0 && (w & !PARAM) < nparams)
                    || (w & PROTO_PARAM != 0 && w & PARAM == 0 && (w & !PROTO_PARAM) < nproto)))
    };
    let proto_owner_ok = |w: u32| {
        w != LEX_TU
            && w & (PARAM | PROTO_PARAM) == 0
            && img.decls.get(w as usize).is_some_and(|r| {
                !matches!(r.payload, super::Payload::Namespace | super::Payload::Export)
            })
    };
    let d_ok = |w: u32| w == NONE || word_ok(w);
    let ok_proto_params = t.proto_params.iter().all(|p| {
        word_ok_non_proto(p.ctx)
            && proto_owner_ok(p.owner)
            && (p.name == NONE || (p.name as usize) < t.route_strings.len())
            && qref_ok(p.ty)
    });
    let ns = t.sets.len() as u32;
    let nrs = t.route_sets.len() as u32;
    let ok_sets_routes = sets_and_routes_ok(t, &word_ok) && qual_paths_ok(img, t);
    let ok_entries = t.entries.iter().enumerate().all(|(i, e)| {
        let [_, _, entity, found, enclosing, qual, udir, adl, routes] = e.words;
        d_ok(entity)
            && d_ok(found)
            && d_ok(enclosing)
            && d_ok(udir)
            && (adl == NONE || adl < ns)
            && (routes == NONE || routes < nrs)
            && (qual == NONE || qual == Q_GLOBAL || qual == Q_SPEC || (qual as usize) < i)
            && RefRole::from_u8(e.role).is_some_and(|role| {
                AdlReach::valid_entry(role, e.flags, e.extra_flags, entity != NONE)
            })
            && (e.extra_flags & !REF_EXTRA_MASK == 0)
            && (e.extra_flags & REF_FOLDED_OPERAND == 0 || e.flags & REF_DEPENDENT != 0)
            && (e.extra_flags & REF_PACK_INDEX_QUALIFIER == 0
                || e.role == RefRole::Nns as u8 && entity != NONE)
            && (e.extra_flags & REF_DEPENDENT_TYPE_MEMBER == 0
                || e.flags & REF_DEPENDENT != 0
                    && entity == NONE
                    && qual != NONE
                    && qual != Q_GLOBAL)
            && (e.extra_flags & REF_WOULD_BE_DEPENDENT == 0
                || (e.flags & REF_DEPENDENT == 0 && entity != NONE))
            && (e.extra_flags & REF_CALL_HELD == 0 || e.extra_flags & REF_DEPENDENT_CALL != 0)
            && (e.extra_flags & REF_DEPENDENT_CALL == 0
                || (e.flags & REF_DEPENDENT != 0 && entity == NONE))
            && RefLookup::from_u8(e.how).is_some()
    });
    let ne = t.entries.len() as u32;
    let ok_specs = t.specs.iter().all(|s| {
        let [entry, spec, entity, found, adl, udir, naming, routes] = s.words;
        entry < ne
            && word_ok(spec)
            && d_ok(entity)
            && d_ok(found)
            && d_ok(udir)
            && d_ok(naming)
            && (adl == NONE || adl < ns)
            && (routes == NONE || routes < nrs)
            && RefLookup::from_u8(s.how).is_some()
            && s.unkeyed & !kiln_ast::written_refs::SPEC_UNKEYED_MASK == 0
    });
    let nx = img.bodies.exprs.len() as u32;
    let ok_nodes = t.nodes.iter().all(|n| match *n {
        NodeRec::Expr { entry, expr }
        | NodeRec::ExprType { entry, expr, .. }
        | NodeRec::ExprRow { entry, expr, .. } => entry < ne && expr < nx,
        NodeRec::Type { entry, ty, .. } => entry < ne && qref_ok(ty),
        NodeRec::Decl { entry, decl }
        | NodeRec::DeclType { entry, decl, .. }
        | NodeRec::Base { entry, decl, .. }
        | NodeRec::MemInit { entry, decl, .. } => entry < ne && word_ok(decl),
        NodeRec::Oper { entry, expr, slot, .. } => entry < ne && expr < nx && slot < 2,
        NodeRec::Template { entry, ty, .. } => {
            entry < ne && qref_ok(QRef { ty, quals: 0 }) && super::tttp::dep_tname_ty(img, ty)
        }
    });
    let ok_udirs = t.udirs.iter().all(|&[entry, d, u]| entry < ne && word_ok(d) && word_ok(u));
    let ok_spec_ord_routes =
        t.spec_ord_routes.iter().all(|&[entry, d, rs]| entry < ne && word_ok(d) && rs < nrs);
    // By entry, once each; a `::` only on an entry after a leading `::`,
    // a specifier's token only on an entry after a specifier, a closing
    // token only on an `operator` entry. A splice target must be a namespace.
    let namespace = |word: u32| {
        word == LEX_TU
            || img
                .decls
                .get(word as usize)
                .is_some_and(|d| matches!(d.payload, super::Payload::Namespace))
    };
    let ok_leads = t.leads.windows(2).all(|w| w[0][0] < w[1][0])
        && t.leads.iter().all(|&[entry, colon, _, spec, close, langle, rangle, _, ns]| {
            entry < ne && {
                let e = &t.entries[entry as usize];
                let qual = e.words[5];
                (colon == NONE || qual == Q_GLOBAL)
                    && (spec == NONE || qual == Q_SPEC)
                    && (ns == NONE || (spec != NONE && namespace(ns)))
                    && (close == NONE || e.role == RefRole::Operator as u8)
                    && (langle == NONE) == (rangle == NONE)
            }
        });
    // Found sets of known kinds over records; rows by entry, once each.
    let nf = t.found_sets.len() as u32;
    let ok_found = t.found_sets.iter().all(|f| {
        RefLookup::from_u8(f.how).is_some()
            && f.decls.iter().all(|&[d, g]| word_ok(d) && word_ok(g))
    }) && t.found_rows.windows(2).all(|w| w[0][0] < w[1][0])
        && t.found_rows.iter().all(|&[entry, set]| entry < ne && set < nf);
    // The candidates of a set or row: an argument-dependent lookup's in a
    // set, an ordinary one's on a row, once each.
    let found_by_adl = |i: u32| t.found_sets[i as usize].how == RefLookup::Adl as u8;
    let nt = t.token_less.len() as u32;
    let ok_candidates =
        t.sets.iter().all(|s| s.found == NONE || s.found < nf && found_by_adl(s.found))
            && [(&t.cand_rows, ne), (&t.token_less_cand_rows, nt)].iter().all(|&(rows, n)| {
                rows.windows(2).all(|w| w[0][0] < w[1][0])
                    && rows.iter().all(|&[row, set]| row < n && set < nf && !found_by_adl(set))
            });
    // Groups of two or more records; every shared entry's `enclosing`
    // the first of one.
    let ok_groups = t.groups.iter().all(|g| g.len() >= 2 && g.iter().all(|&w| word_ok(w)))
        && t.entries
            .iter()
            .filter(|e| e.flags & REF_GROUP != 0)
            .all(|e| t.groups.iter().any(|g| g[0] == e.words[4]));
    let ok_keys = keys_ok(img, t, qref_ok, &word_ok);
    let nstmts = img.bodies.stmts.len() as u32;
    let ok_token_less = t.token_less.iter().all(|r| {
        let [cause, _, spec, entity, found, udir, adl, _, routes, holder] = r.words;
        let cause_ok = match r.cause_kind {
            0 => cause == NONE,
            1 => cause < nx,
            2 => cause < nstmts,
            3 => word_ok(cause),
            _ => false,
        };
        cause_ok
            && d_ok(spec)
            && d_ok(entity)
            && d_ok(found)
            && d_ok(udir)
            && d_ok(holder)
            && (adl == NONE || adl < ns)
            && (routes == NONE || routes < nrs)
            && TokenLessRole::from_u8(r.role).is_some()
            && RefLookup::from_u8(r.how).is_some()
            && r.flags & !(REF_REWRITTEN | REF_REVERSED | TOKEN_LESS_DEPENDENT) == 0
    });
    let ok_stmt_ord_routes = t
        .stmt_ord_routes
        .iter()
        .all(|&[stmt, cand, rs]| stmt < nstmts && word_ok(cand) && rs < nrs);
    let ok_stmt_udirs = t
        .stmt_udirs
        .iter()
        .all(|&[stmt, cand, udir]| stmt < nstmts && word_ok(cand) && word_ok(udir));
    let ok_stmt_origins =
        t.stmt_pattern_origins.iter().all(|&[a, b]| a < nstmts && b < nstmts && a != b);
    let ok_divergences = t
        .known_divergences
        .iter()
        .all(|&(kind, _, entity)| KnownDivergenceKind::from_u8(kind).is_some() && d_ok(entity));
    let ok_declared = t.declared.windows(2).all(|w| w[0][0] < w[1][0])
        && t.declared.iter().all(|&[entry, decl]| {
            (decl as usize) < img.decls.len()
                && t.entries
                    .get(entry as usize)
                    .and_then(|e| RefRole::from_u8(e.role))
                    .is_some_and(RefRole::supports_declared)
        });
    let ok_formed = t.formed.windows(2).all(|w| w[0].0 < w[1].0)
        && t.formed.iter().all(|&(entry, kind, decl)| {
            let decl_ok = match kind {
                FORMED_CLASS => (decl as usize) < img.decls.len(),
                FORMED_DEPENDENT | FORMED_NO_CLASS | FORMED_FAILED => decl == NONE,
                _ => false,
            };
            decl_ok
                && t.entries
                    .get(entry as usize)
                    .and_then(|e| RefRole::from_u8(e.role))
                    .is_some_and(RefRole::supports_formed)
        });
    let has_tilde = |entry: u32| {
        t.leads.binary_search_by_key(&entry, |l| l[0]).ok().is_some_and(|i| t.leads[i][2] != NONE)
    };
    let ok_dtor_companions =
        t.dtor_companions.windows(2).all(|w| w[0][0] < w[1][0] && w[0][1] < w[1][1])
            && t.dtor_companions.iter().all(|&[companion, primary]| {
                primary < companion
                    && companion < ne
                    && t.entries[companion as usize].role == RefRole::Type as u8
                    && RefRole::from_u8(t.entries[primary as usize].role)
                        .is_some_and(RefRole::supports_dtor_primary)
                    && has_tilde(companion)
                    && has_tilde(primary)
            });
    let ok_elaborated_tags = t.elaborated_tags.is_sorted_by(|a, b| a < b)
        && t.elaborated_tags.iter().all(|&entry| {
            t.entries
                .get(entry as usize)
                .is_some_and(|e| e.role == RefRole::Type as u8 && e.words[8] == NONE)
        });
    let ok_pseudo_dtors = pseudo_dtors_ok(img, t, has_tilde);
    let ok_reflect_operands = t.reflect_operands.windows(2).all(|w| w[0] < w[1])
        && t.reflect_operands.iter().all(|&id| {
            t.entries
                .get(id as usize)
                .and_then(|e| RefRole::from_u8(e.role))
                .is_some_and(RefRole::names_reflect_operand)
        });
    let place_produced: u8 = 0x80;
    let ok_place_attempts = (t.keys_on || t.place_attempts.is_empty())
        && t.place_attempts.windows(2).all(|w| {
            (w[0].0 & !place_produced, w[0].1, w[0].2, w[0].3)
                < (w[1].0 & !place_produced, w[1].1, w[1].2, w[1].3)
        })
        && t.place_attempts.iter().all(|&(raw_tag, place, extra, key)| {
            let tag = raw_tag & !place_produced;
            let kind_ok = (key as usize) < t.keys.len();
            let place_ok = match tag {
                0 => place < ne && extra == 0,
                1 => (place as usize) < t.specs.len() && extra == 0,
                2 => (place as usize) < t.token_less.len() && extra == 0,
                3 => (place as usize) < t.keys.len() && place != key && extra == 0,
                4 => place < ne && extra != LEX_TU && word_ok(extra),
                _ => false,
            };
            kind_ok && place_ok
        });
    let ok_deduction_inputs = (t.keys_on || t.deduction_inputs.is_empty())
        && t.deduction_inputs.iter().all(|rec| {
            let place_ok = match rec.place_tag {
                0 => rec.place < ne && rec.place_extra == 0,
                1 => (rec.place as usize) < t.specs.len() && rec.place_extra == 0,
                2 => (rec.place as usize) < t.token_less.len() && rec.place_extra == 0,
                3 => {
                    (rec.place as usize) < t.keys.len()
                        && rec.place_extra == 0
                        && (rec.key == NONE || rec.place != rec.key)
                }
                4 => rec.place < ne && rec.place_extra != LEX_TU && word_ok(rec.place_extra),
                _ => false,
            };
            let key_ok = rec.key == NONE || (rec.key as usize) < t.keys.len();
            let tmpl_ok = rec.template != LEX_TU && word_ok(rec.template);
            let spec_ok = rec.spec == NONE || (rec.spec != LEX_TU && word_ok(rec.spec));
            let complete_ok = rec.complete <= 1;
            let params_ok = rec.params.iter().all(|(kind, ops)| {
                DeductionParamKind::from_u8(*kind).is_some_and(|k| {
                    ops.iter().all(|&op| op < nx)
                        && (k != DeductionParamKind::Deduced || !ops.is_empty())
                        && (rec.complete == 0
                            || matches!(
                                k,
                                DeductionParamKind::Deduced | DeductionParamKind::Explicit
                            ))
                })
            });
            place_ok && key_ok && tmpl_ok && spec_ok && complete_ok && params_ok
        });
    let mask = kiln_ast::written_refs::SPEC_UNKEYED_MASK;
    let ok_made_by = (t.keys_on || t.made_by.is_empty())
        && t.made_by.windows(2).all(|w| (w[0].tag, w[0].row) < (w[1].tag, w[1].row))
        && t.made_by.iter().all(|m| {
            let row_ok = match m.tag {
                1 => (m.row as usize) < t.specs.len(),
                2 => (m.row as usize) < t.token_less.len(),
                _ => false,
            };
            row_ok
                && m.kind != 0
                && m.kind & !mask == 0
                && m.unkeyed & !mask == 0
                && m.keys.windows(2).all(|w| w[0] < w[1])
                && m.keys.iter().all(|&k| (k as usize) < t.keys.len())
        });
    let ok_place_incomplete = (t.keys_on || t.place_incomplete.is_empty())
        && t.place_incomplete.windows(2).all(|w| w[0].0 < w[1].0)
        && t.place_incomplete.iter().all(|&(key, reason)| {
            // A bare missing place is in the key's account (WP-5838), beside
            // the charge of its skipped places (WP-5745).
            t.keys.get(key as usize).is_some_and(|k| {
                k.unaccounted != k.skips.as_ref().map_or(0, |s| s.charged)
                    || PlaceIncomplete::from_u8(reason).is_none_or(PlaceIncomplete::is_exempt)
            })
        });
    let ok_extent_miss = (t.keys_on || t.extent_miss.is_empty())
        && t.extent_miss.windows(2).all(|w| w[0] < w[1])
        && t.extent_miss.iter().all(|&w| w != LEX_TU && word_ok(w));
    let ok_exc_spec_miss = (t.keys_on || t.exc_spec_miss.is_empty())
        && t.exc_spec_miss.windows(2).all(|w| w[0] < w[1])
        && t.exc_spec_miss.iter().all(|&w| w != LEX_TU && word_ok(w));
    let ok_body_miss = (t.keys_on || t.body_miss.is_empty())
        && t.body_miss.windows(2).all(|w| w[0] < w[1])
        && t.body_miss.iter().all(|&w| w != LEX_TU && word_ok(w));
    let ok_selection_miss = (t.keys_on || t.selection_miss.is_empty())
        && t.selection_miss.windows(2).all(|w| w[0] < w[1])
        && t.selection_miss.iter().all(|&w| w != LEX_TU && word_ok(w));
    let ok_member_extent_miss = (t.keys_on || t.member_extent_miss.is_empty())
        && t.member_extent_miss.windows(2).all(|w| w[0] < w[1])
        && t.member_extent_miss
            .iter()
            .all(|&(c, m)| c != LEX_TU && m != LEX_TU && word_ok(c) && word_ok(m));
    let mut seen_tid_entries = FxHashSet::default();
    let ok_template_ids = (t.keys_on || t.template_ids.is_empty())
        && t.template_ids.iter().all(|rec| {
            let entry_ok =
                rec.entry == NONE || (rec.entry < ne && seen_tid_entries.insert(rec.entry));
            let name_ok = match rec.name_kind {
                0 | 2 => (rec.name_val as usize) < t.route_strings.len(),
                1 => {
                    u8::try_from(rec.name_val).ok().and_then(OverloadedOperator::from_u8).is_some()
                }
                0xFF => rec.name_val == 0,
                _ => false,
            };
            let ctx_ok = TemplateIdContext::from_u8(rec.context).is_some();
            let flags_ok = rec.flags & !TID_FLAGS_MASK == 0;
            let enc_ok = rec.enclosing == NONE || word_ok(rec.enclosing);
            let decls_ok = rec.basis_decls.iter().all(|&w| word_ok(w));
            let basis_ok = match rec.basis_tag {
                0 => rec.basis_sub == 0 && rec.basis_decls.is_empty(),
                1 => {
                    AssumedTemplateLookup::from_u8(rec.basis_sub).is_some()
                        && rec.basis_a == 0
                        && rec.basis_decls.is_empty()
                }
                2 => {
                    TemplateDeclKind::from_u8(rec.basis_sub).is_some()
                        && rec.basis_a == 0
                        && decls_ok
                }
                3 => {
                    TemplateDeclKind::from_u8(rec.basis_sub).is_some()
                        && word_ok(rec.basis_a)
                        && decls_ok
                }
                4 => rec.basis_sub == 0 && word_ok(rec.basis_a) && rec.basis_decls.is_empty(),
                5 => {
                    TemplateDeclKind::from_u8(rec.basis_sub).is_some()
                        && word_ok(rec.basis_a)
                        && rec.basis_decls.is_empty()
                }
                6..=8 => rec.basis_sub == 0 && rec.basis_a == 0 && rec.basis_decls.is_empty(),
                _ => false,
            };
            entry_ok && name_ok && ctx_ok && flags_ok && enc_ok && basis_ok
        });
    if ok_sets_routes
        && ok_entries
        && ok_specs
        && ok_nodes
        && ok_udirs
        && ok_spec_ord_routes
        && ok_leads
        && ok_found
        && ok_candidates
        && ok_groups
        && ok_keys
        && ok_token_less
        && ok_stmt_ord_routes
        && ok_stmt_udirs
        && ok_stmt_origins
        && ok_divergences
        && friend_head_refs_ok(img, t, ne)
        && search_ok(t, nf, ns)
        && t.spec_misses.iter().all(|&(spec, _, frame)| {
            spec != NONE && d_ok(spec) && SpecMissFrame::from_u8(frame).is_some()
        })
        && ref_paths_ok(img, t, &word_ok, ne)
        && ok_declared
        && ok_formed
        && def_only_ok(img, t, &word_ok)
        && object_sites_ok(t, &word_ok)
        && ok_dtor_companions
        && ok_elaborated_tags
        && ok_pseudo_dtors
        && ok_reflect_operands
        && ok_place_attempts
        && ok_deduction_inputs
        && ok_place_incomplete
        && ok_made_by
        && ok_extent_miss
        && ok_exc_spec_miss
        && ok_body_miss
        && ok_selection_miss
        && ok_member_extent_miss
        && ok_template_ids
        && ok_proto_params
    {
        Ok(())
    } else {
        bad("bad written references")
    }
}

/// The pseudo-destructor links: each of its own carried pseudo-destructor,
/// a component before the `~` of a role a qualifier has, and the destroyed
/// type's name after it, with its `~`.
fn pseudo_dtors_ok(img: &Image, t: &RefsRec, has_tilde: impl Fn(u32) -> bool) -> bool {
    let role = |entry: u32| t.entries.get(entry as usize).and_then(|e| RefRole::from_u8(e.role));
    t.pseudo_dtors.windows(2).all(|w| w[0][0] < w[1][0])
        && t.pseudo_dtors.iter().all(|&[expr, component, name]| {
            img.bodies.exprs.get(expr as usize).is_some_and(|e| {
                super::body::EXPR_KINDS.get(usize::from(e.kind))
                    == Some(&ExprKind::CXXPseudoDestructorExpr)
            }) && (component == Q_SPEC
                || role(component).is_some_and(RefRole::supports_pseudo_dtor_qualifier))
                && (name == NONE
                    || role(name) == Some(RefRole::Type)
                        && has_tilde(name)
                        && (component == Q_SPEC || component < name))
        })
}

/// The operator search records: a known operator and known flags; bits
/// only for the names its row searches, `member-rev` only on a name with
/// reversed candidates; a found set exactly with an argument-dependent
/// search (none per instantiation); conversion functions only on `()`
/// with `member`; the `operator!=` searches (a scope set, a found set)
/// together, only with `operator==` searched and not per instantiation;
/// sets in range (`nf` found sets, `ns` scope sets); rows strictly
/// ordered, of `operator` entries (spec/ast.md §18.13.10; WP-3849).
fn search_ok(t: &RefsRec, nf: u32, ns: u32) -> bool {
    let np = t.search_pool.len() as u32;
    let is_oper = |entry: u32| {
        t.entries.get(entry as usize).is_some_and(|e| e.role == RefRole::Operator as u8)
    };
    t.search_pool.iter().all(|&[head, a0, a1, scopes, ne_found]| {
        let op = u8::try_from(head & 0xff).ok().and_then(OverloadedOperator::from_u8);
        let mask = (head >> 8) & 0xff;
        let flags = head >> 16;
        let deferred = flags & u32::from(SEARCH_PER_INSTANTIATION) != 0;
        op.is_some_and(|op| {
            let names = search_names(op, true);
            let bits = |i: usize| (mask >> (4 * i)) & 0xf;
            let eq_searched =
                (0..2).any(|i| names[i] == Some(OverloadedOperator::EqualEqual) && bits(i) != 0);
            let ne_ok = match (scopes, ne_found) {
                (NONE, NONE) => true,
                (NONE, _) | (_, NONE) => false,
                (s, f) => !deferred && eq_searched && s < ns && f < nf,
            };
            let conv_ok = flags & u32::from(SEARCH_CONVERSIONS) == 0
                || (op == OverloadedOperator::Call && bits(0) & u32::from(SEARCH_MEMBER) != 0);
            flags & !u32::from(SEARCH_FLAGS) == 0
                && ne_ok
                && conv_ok
                && [a0, a1].iter().enumerate().all(|(i, &a)| {
                    let adl = bits(i) & u32::from(SEARCH_ADL) != 0 && !deferred;
                    (bits(i) == 0 || names[i].is_some())
                        && (bits(i) & u32::from(SEARCH_MEMBER_REVERSED) == 0
                            || names[i].is_some_and(search_reversible))
                        && (a != NONE) == adl
                        && (a == NONE || a < nf)
                })
        })
    }) && t.search_rows.windows(2).all(|w| w[0][0] < w[1][0])
        && t.search_rows.iter().all(|&[entry, rec]| rec < np && is_oper(entry))
        && t.spec_search_rows.windows(2).all(|w| w[0][0] < w[1][0])
        && t.spec_search_rows.iter().all(|&[spec, rec]| {
            rec < np && t.specs.get(spec as usize).is_some_and(|s| is_oper(s.words[0]))
        })
}

/// Friend template-head written-reference ranges: strictly ordered by
/// `(friend, head_idx)`, pointing at `Payload::Friend` records that carry a
/// template-head, with non-empty in-range slices (spec/ast.md §23.4, §18.10.2;
/// WP-3782).
fn friend_head_refs_ok(img: &Image, t: &RefsRec, ne: u32) -> bool {
    t.friend_head_refs.windows(2).all(|w| (w[0][0], w[0][1]) < (w[1][0], w[1][1]))
        && t.friend_head_refs.iter().all(|&[friend, head_idx, start, len]| {
            let has_head = img.decls.get(friend as usize).is_some_and(|d| match &d.payload {
                super::Payload::Friend { class_row: Some(cr), .. } => {
                    head_idx == 0 && cr.head.is_some()
                }
                super::Payload::Friend { target, class_row: None, .. } => {
                    head_idx == 0
                        && *target != NONE
                        && img.decls.get(*target as usize).is_some_and(|r| {
                            matches!(r.payload, super::Payload::Template { kind: 0 | 1, .. })
                        })
                }
                _ => false,
            });
            has_head && len > 0 && u64::from(start) + u64::from(len) <= u64::from(ne)
        })
}

/// Validates that `pushed[start..start + len]` is a non-empty, strictly
/// contiguous run of [`WrittenRefId`]s (`lo, lo + 1, ..., lo + len - 1`),
/// returning `(lo, lo + len)`.
fn contiguous_friend_head_range(pushed: &[WrittenRefId], start: u32, len: u32) -> Res<(u32, u32)> {
    let s = start as usize;
    let l = len as usize;
    let Some(end) = s.checked_add(l) else {
        return bad("friend head reference range overflow");
    };
    let Some(slice) = pushed.get(s..end) else {
        return bad("friend head reference range out of bounds");
    };
    let Some(&first) = slice.first() else {
        return bad("empty friend head reference range");
    };
    let lo = first.index() as u32;
    for (k, &id) in slice.iter().enumerate() {
        let Some(want) = lo.checked_add(k as u32) else {
            return bad("friend head reference id overflow");
        };
        if id.index() as u32 != want {
            return bad("non-contiguous friend head reference ids");
        }
    }
    let Some(hi) = lo.checked_add(len) else {
        return bad("friend head reference range overflow");
    };
    Ok((lo, hi))
}

fn key_extra_ok(
    img: &Image,
    kind: SubstKind,
    template: u32,
    extra: u32,
    word_ok: &dyn Fn(u32) -> bool,
) -> bool {
    match kind {
        SubstKind::DefaultArg | SubstKind::NttpType => word_ok(extra),
        SubstKind::Deduction => {
            let Some(extra) = DeductionExtra::decode(extra) else { return false };
            let params = match img.decls.get(template as usize).map(|d| &d.payload) {
                Some(super::Payload::Template { kind: 0, params, .. }) => Some(params.as_slice()),
                Some(super::Payload::Member { .. }) => super::mtspec::params(img, template),
                _ => None,
            };
            params.is_some_and(|params| {
                !extra.step.has_index() || usize::from(extra.index) < params.len()
            })
        }
        SubstKind::Alias
        | SubstKind::PartialMatch
        | SubstKind::Satisfaction
        | SubstKind::BaseClause
        | SubstKind::VarInit
        | SubstKind::ConstexprBody => extra == 0,
    }
}

fn key_failure_ok(key: &KeyRec, outcome: SubstOutcome, entries: &[EntryRec]) -> bool {
    let Some(failure) = key.failure else { return outcome != SubstOutcome::Failed };
    let Some(first_skipped) = key.not_reached.len().checked_sub(failure.after_failure as usize)
    else {
        return false;
    };
    let dependent =
        |entry: u32| entries.get(entry as usize).is_some_and(|r| r.flags & REF_DEPENDENT != 0);
    outcome == SubstOutcome::Failed
        && FailReason::from_raw(failure.reason).is_some()
        && (failure.entry == NONE || dependent(failure.entry))
        && (failure.child == SubstFail::NO_CHILD
            || usize::from(failure.child) < key.delegations.len())
        && key.not_reached[first_skipped..].iter().all(|&entry| dependent(entry))
}

/// A skip record that holds something, of a key with an account: places of
/// known reasons, each an entry once or an operand, no more of them in the
/// account than count, stops that fit them, and the places of counted misses last.
fn skips_ok(s: &SkipsRec, unaccounted: u16, entries: u32) -> bool {
    let reason = |n: &SkipNameRec| SkipReason::from_u8(n.reason);
    let counted = s.names.iter().filter(|n| reason(n).is_some_and(SkipReason::counts)).count();
    let mut seen = FxHashSet::default();
    (!s.names.is_empty() || s.unrecorded != 0)
        && unaccounted != SUBST_NO_ACCOUNT
        && s.charged <= unaccounted
        && usize::from(s.charged) <= counted
        && s.names.is_sorted_by_key(|n| reason(n).is_some_and(SkipReason::is_miss))
        && stops_ok(s.names.iter().map(|n| n.stop), s.stops.len())
        && s.names.iter().all(|n| {
            reason(n).is_some()
                && (n.entry == NONE || n.entry < entries && n.at == NONE && seen.insert(n.entry))
        })
}

/// Keys of known kinds and outcomes over records and argument lists
/// the image carries; their rows tile `key_rows`, each of a dependent
/// entry; nothing when the unit did not record keys.
#[allow(
    clippy::too_many_lines,
    reason = "validates keys, rows, roots, delegations, regions and outer_bounds"
)]
fn keys_ok(
    img: &Image,
    t: &RefsRec,
    qref_ok: &dyn Fn(QRef) -> bool,
    word_ok: &dyn Fn(u32) -> bool,
) -> bool {
    let d_ok = |w: u32| w == NONE || word_ok(w);
    let (ns, nrs, ne) = (t.sets.len() as u32, t.route_sets.len() as u32, t.entries.len() as u32);
    let one_ok = |a: &ArgRec| match *a {
        ArgRec::Type(q) => qref_ok(q),
        ArgRec::Value(q, _) => super::spec::value_ty_ok(img, q),
        ArgRec::Template(d, 0) => (d as usize) < img.decls.len() && super::tttp::tname_rec(img, d),
        _ => false,
    };
    let list_ok = |l: &[ArgRec], allow_holes: bool| {
        let mut k = 0;
        while k < l.len() {
            match l[k] {
                ArgRec::Pack(n) => {
                    let Some(elems) = l[k + 1..].get(..n as usize) else { return false };
                    if !elems.iter().all(one_ok) {
                        return false;
                    }
                    k += 1 + n as usize;
                }
                ArgRec::Hole if allow_holes => k += 1,
                ref a if one_ok(a) => k += 1,
                _ => return false,
            }
        }
        true
    };
    // A root slot's argument list may hold an expression argument as
    // written (§18.14.10). Partial match roots end with NTTP type slots.
    let nt = img.texprs.len() as u32;
    let slot_arg_ok = |a: &ArgRec| match *a {
        ArgRec::Expr(e, _) => e < nt,
        ref a => one_ok(a),
    };
    let root_ok = |k: &KeyRec, kind: SubstKind, outcome: SubstOutcome| {
        if kind == SubstKind::Deduction {
            return k.root.is_empty() && k.unaccounted != SUBST_NO_ACCOUNT;
        }
        if kind == SubstKind::PartialMatch {
            // The slots after one that trapped an error but returned a result
            // are substituted, so `Failed` can stand before or between the
            // argument slots of a failed match (WP-5603).
            let failed = outcome == SubstOutcome::Failed;
            let failed_ok = |x: &SlotRec| failed && matches!(x, SlotRec::Failed);
            let arg = |x: &SlotRec| matches!(x, SlotRec::Args(_)) || failed_ok(x);
            let ty = |x: &SlotRec| matches!(x, SlotRec::Type(_) | SlotRec::NotReached(0));
            let mut types = k.root.iter().skip_while(|x| arg(x));
            if types.any(|x| !ty(x) && !failed_ok(x)) {
                return false;
            }
        }
        k.root.iter().all(|x| match x {
            SlotRec::Args(l) => l.iter().all(slot_arg_ok),
            SlotRec::NotReached(lookups) => *lookups == 0 || kind == SubstKind::Satisfaction,
            SlotRec::Failed => true,
            SlotRec::Expr(e) => *e < nt,
            SlotRec::Type(q) => qref_ok(*q),
        })
    };
    t.keys.iter().all(|k| {
        let (Some(kind), Some(outcome)) =
            (SubstKind::from_u8(k.kind), SubstOutcome::from_u8(k.outcome))
        else {
            return false;
        };
        outcome.allows(kind)
            && (!k.diverged || k.unaccounted != 0)
            && key_failure_ok(k, outcome, &t.entries)
            && root_ok(k, kind, outcome)
            && word_ok(k.template)
            && (k.region_decl == NONE || word_ok(k.region_decl))
            && list_ok(&k.args, matches!(kind, SubstKind::Satisfaction | SubstKind::NttpType))
            && key_extra_ok(img, kind, k.template, k.extra, word_ok)
            && match &k.deduced {
                Some(l) => kind == SubstKind::PartialMatch && list_ok(l, false),
                None => true,
            }
            && k.delegations.iter().all(|d| {
                let Some(dk) = SubstKind::from_u8(d.kind) else { return false };
                word_ok(d.template)
                    && list_ok(&d.args, matches!(dk, SubstKind::Satisfaction | SubstKind::NttpType))
                    && key_extra_ok(img, dk, d.template, d.extra, word_ok)
            })
            && k.not_reached.iter().all(|&e| e < ne)
            && k.reach_short.iter().all(|&e| e < ne)
            && k.skips.as_ref().is_none_or(|s| skips_ok(s, k.unaccounted, ne))
            && k.exempt.iter().all(|(d, reason)| {
                let Some(dk) = SubstKind::from_u8(d.kind) else { return false };
                usize::from(*reason) < ExemptReason::ALL.len()
                    && !d.linked
                    && word_ok(d.template)
                    && list_ok(&d.args, matches!(dk, SubstKind::Satisfaction | SubstKind::NttpType))
                    && key_extra_ok(img, dk, d.template, d.extra, word_ok)
            })
            && k.spelling.as_ref().is_none_or(|sp| {
                // The sugared arguments line up with the key's: a pack of
                // as many elements, a hole, where the key has one.
                sp.args.len() == k.args.len()
                    && usize::from(sp.written) <= sp.args.len()
                    && kiln_ast::written_refs::SpellingRest::from_u8(sp.rest).is_some()
                    && sp.args.iter().zip(&k.args).all(|(a, b)| match (a, b) {
                        (ArgRec::Pack(x), ArgRec::Pack(y)) => x == y,
                        (ArgRec::Hole, ArgRec::Hole) => true,
                        (ArgRec::Pack(_) | ArgRec::Hole, _)
                        | (_, ArgRec::Pack(_) | ArgRec::Hole) => false,
                        (a, _) => slot_arg_ok(a),
                    })
                    && sp.root.is_none_or(|q| {
                        qref_ok(q) && matches!(k.root.as_slice(), [SlotRec::Type(_)])
                    })
            })
    }) && t.keys.iter().map(|k| u64::from(k.rows)).sum::<u64>() == t.key_rows.len() as u64
        && t.key_rows.iter().all(|r| {
            let [entry, entity, found, adl, udir, naming, routes] = r.words;
            entry < ne
                && t.entries[entry as usize].flags & REF_DEPENDENT != 0
                && d_ok(entity)
                && d_ok(found)
                && d_ok(udir)
                && d_ok(naming)
                && (adl == NONE || adl < ns)
                && (routes == NONE || routes < nrs)
                && RefLookup::from_u8(r.how).is_some()
        })
        && t.key_regions.iter().all(|reg| {
            word_ok(reg.decl)
                && reg.spans.iter().all(|sp| {
                    RegionPart::from_u8(sp.part).is_some()
                        && ((sp.lo == NONE && sp.hi == NONE) || (sp.lo < sp.hi && sp.hi <= ne))
                })
        })
        && t.key_outer_bounds.iter().all(|ob| {
            word_ok(ob.decl)
                && !ob.entries.is_empty()
                && ob.entries.iter().all(|&[e, spec]| e < ne && word_ok(spec))
        })
        && [(false, &t.key_passes), (true, &t.key_fail_regions)].into_iter().all(|(fail, list)| {
            // A pass carries a region set exactly on the `Deduce` step; a
            // failed key's region is only recorded on that step.
            list.iter().all(|d| {
                let (raw, tagged) = if fail {
                    (DeduceRegion::split(d.extra).0, DeduceRegion::tagged_ok(d.extra))
                } else {
                    (DeduceRegions::split(d.extra).0, DeduceRegions::tagged_ok(d.extra))
                };
                d.kind == SubstKind::Deduction as u8
                    && !d.linked
                    && word_ok(d.template)
                    && list_ok(&d.args, false)
                    && tagged.is_some()
                    && key_extra_ok(img, SubstKind::Deduction, d.template, raw, word_ok)
            })
        })
        && t.judged_checks
            .iter()
            .all(|(w, args)| *w != LEX_TU && word_ok(*w) && list_ok(args, true))
        && t.inst_caller_events
            .windows(2)
            .all(|w| (w[0].entity, w[0].reach) < (w[1].entity, w[1].reach))
        && t.inst_caller_events.iter().all(|rec| {
            rec.entity != LEX_TU
                && word_ok(rec.entity)
                && InstReach::from_u8(rec.reach).is_some()
                && !rec.events.is_empty()
                && rec.events.iter().enumerate().all(|(i, e)| !rec.events[..i].contains(e))
                && rec.events.iter().all(|e| match e {
                    InstCallerEvent::Miss => true,
                    InstCallerEvent::Inst { entity, reach } => {
                        *entity != LEX_TU
                            && word_ok(*entity)
                            && InstReach::from_u8(*reach).is_some()
                            && (*entity, *reach) != (rec.entity, rec.reach)
                            && t.inst_caller_events
                                .binary_search_by_key(&(*entity, *reach), |r| (r.entity, r.reach))
                                .is_ok()
                    }
                    InstCallerEvent::Edge(d) => {
                        let Some(dk) = SubstKind::from_u8(d.kind) else { return false };
                        !d.linked
                            && word_ok(d.template)
                            && list_ok(
                                &d.args,
                                matches!(dk, SubstKind::Satisfaction | SubstKind::NttpType),
                            )
                            && key_extra_ok(img, dk, d.template, d.extra, word_ok)
                    }
                })
        })
        && {
            // The pending extent bits and the waiting keys (WP-5121).
            let deleg_ok = |d: &DelegRec| {
                let Some(dk) = SubstKind::from_u8(d.kind) else { return false };
                !d.linked
                    && word_ok(d.template)
                    && list_ok(&d.args, matches!(dk, SubstKind::Satisfaction | SubstKind::NttpType))
                    && key_extra_ok(img, dk, d.template, d.extra, word_ok)
            };
            // Each vertex edge names an earlier vertex.
            let edges_ok = |edges: &[LateEdgeRec], below: usize| {
                !edges.is_empty()
                    && edges.iter().all(|e| match e {
                        LateEdgeRec::Key(d) => deleg_ok(d),
                        LateEdgeRec::Vertex(v) => (*v as usize) < below,
                    })
            };
            let vertices = t.late_vertices.len();
            t.late_vertices.iter().enumerate().all(|(i, edges)| edges_ok(edges, i))
                && t.late_nodes.windows(2).all(|w| (w[0].tag, w[0].decl) < (w[1].tag, w[1].decl))
                && t.late_nodes.iter().all(|n| {
                    n.tag <= 3
                        && n.decl != LEX_TU
                        && word_ok(n.decl)
                        && (n.vertex as usize) < vertices
                })
                && t.late_keys.iter().all(|k| deleg_ok(&k.key) && edges_ok(&k.edges, vertices))
        }
        && t.fn_sig_keys.windows(2).all(|w| w[0].0 < w[1].0)
        && t.fn_sig_keys.iter().all(|(entity, keys)| {
            *entity != LEX_TU
                && word_ok(*entity)
                && !keys.is_empty()
                && keys
                    .iter()
                    .enumerate()
                    .all(|(i, &k)| (k as usize) < t.keys.len() && !keys[..i].contains(&k))
        })
        && (t.keys_on
            || (t.keys.is_empty()
                && t.keys_left_out == [0, 0]
                && t.key_regions.is_empty()
                && t.key_outer_bounds.is_empty()
                && t.key_passes.is_empty()
                && t.key_fail_regions.is_empty()
                && t.judged_checks.is_empty()
                && t.inst_caller_events.is_empty()
                && t.fn_sig_keys.is_empty()
                && t.late_vertices.is_empty()
                && t.late_nodes.is_empty()
                && t.late_keys.is_empty()))
}

/// The section's locations, for the decoder's offset check.
pub(super) fn refs_offsets(img: &Image, offs: &mut Vec<u32>) {
    let Refs::Table(t) = &img.refs else { return };
    for e in &t.entries {
        offs.extend([e.words[0], e.words[1]].into_iter().filter(|&o| o != NONE));
    }
    for n in &t.nodes {
        if let NodeRec::Type { loc, .. }
        | NodeRec::Template { loc, .. }
        | NodeRec::Base { loc, .. }
        | NodeRec::MemInit { loc, .. } = *n
            && loc != NONE
        {
            offs.push(loc);
        }
    }
    for l in &t.leads {
        offs.extend(l[1..8].iter().copied().filter(|&o| o != NONE));
    }
    for r in &t.token_less {
        if r.words[1] != NONE {
            offs.push(r.words[1]);
        }
    }
    for &(_, l, _) in &t.known_divergences {
        if l != NONE {
            offs.push(l);
        }
    }
    offs.extend(t.spec_misses.iter().map(|m| m.1).filter(|&o| o != NONE));
    let skips = t.keys.iter().filter_map(|k| k.skips.as_ref());
    offs.extend(
        skips
            .flat_map(|s| s.names.iter().map(|n| n.at).chain(s.stops.iter().map(|x| x.0)))
            .filter(|&o| o != NONE),
    );
}

/// The section's declaration words, argument-dependent sets and route sets,
/// mapped to the importer's.
type RefMaps<'a> = (
    &'a dyn Fn(u32) -> Option<DeclId>,
    &'a dyn Fn(u32) -> Option<AdlSet>,
    &'a [Option<RouteSetId>],
);

/// A record word's declaration and a location word's location.
type NodeMaps<'a> = (&'a dyn Fn(u32) -> Option<DeclId>, &'a dyn Fn(u32) -> Loc);

/// What [`Sema::image_refs`] maps the section's words with.
pub(super) struct RefsCtx<'x> {
    pub(super) ids: &'x [DeclId],
    pub(super) params: &'x [DeclId],
    pub(super) built: &'x super::body::Built,
    pub(super) main: &'x Locs,
    pub(super) files: &'x [FileId],
}

/// Drops any carried instantiation record whose event set links to a
/// `(entity, reach)` not present in `recs` (which must be sorted by
/// `(entity, reach)`), repeating to a fixed point (§18.9.3, WP-4999).
fn drop_dangling_inst_caller_recs(recs: &mut Vec<InstCallerRec>) {
    loop {
        let before = recs.len();
        let present: FxHashSet<(u32, u8)> = recs.iter().map(|r| (r.entity, r.reach)).collect();
        recs.retain(|r| {
            r.events.iter().all(|e| match *e {
                InstCallerEvent::Inst { entity, reach } => present.contains(&(entity, reach)),
                InstCallerEvent::Miss | InstCallerEvent::Edge(_) => true,
            })
        });
        if recs.len() == before {
            break;
        }
    }
}

/// Drops any mapped instantiation record whose event set links to an
/// instantiation with no list in `mapped` or `already_present`, repeating to
/// a fixed point (§18.9.3, WP-4999).
fn drop_dangling_imported_inst_events(
    mapped: &mut Vec<((DeclId, InstReach), Vec<CallerEvent>)>,
    already_present: impl Fn(DeclId, InstReach) -> bool,
) {
    loop {
        let before = mapped.len();
        let present: FxHashSet<(DeclId, InstReach)> = mapped.iter().map(|&(k, _)| k).collect();
        mapped.retain(|(_, events)| {
            events.iter().all(|e| match *e {
                CallerEvent::Inst(te, tr) => present.contains(&(te, tr)) || already_present(te, tr),
                CallerEvent::Miss | CallerEvent::Edge(_) => true,
            })
        });
        if mapped.len() == before {
            break;
        }
    }
}

impl Sema<'_, '_> {
    /// Appends the unit's entries to the table when it records (after
    /// every record, body and type is built): the names a replay of the
    /// unit would record parsing it. A unit compiled without the table
    /// is listed as unrecorded (spec/ast.md §18.10.3).
    #[allow(
        clippy::too_many_lines,
        reason = "imports every subtable of the written-references section"
    )]
    pub(super) fn image_refs(&mut self, img: &Image, tys: &mut Vec<QualType>, cx: &RefsCtx<'_>) {
        if !self.ast.written_refs.is_on() {
            return;
        }
        let t = match &img.refs {
            Refs::Table(t) => t,
            Refs::Skipped => return,
            Refs::Off => {
                let u = Unrecorded::Module { module: img.module.clone(), files: cx.files.into() };
                self.ast.written_refs.note_unrecorded(u);
                return;
            }
        };
        let tu = self.ast.tu;
        let loc = |o: u32| if o == NONE { Loc::INVALID } else { cx.main.get(o) };
        let dec_non_proto = |w: u32| -> Option<DeclId> {
            match w {
                NONE => None,
                LEX_TU => Some(tu),
                w if w & (PARAM | PROTO_PARAM) == 0 => cx.ids.get(w as usize).copied(),
                _ => None,
            }
        };
        let mut proto_decls: Vec<DeclId> = Vec::with_capacity(t.proto_params.len());
        for pp in &t.proto_params {
            let ctx = dec_non_proto(pp.ctx).unwrap_or(tu);
            let owner = dec_non_proto(pp.owner);
            let name = if pp.name == NONE {
                DeclName::EMPTY
            } else {
                DeclName::ident(self.intern(&t.route_strings[pp.name as usize]))
            };
            let ty = self.image_ty(img, tys, cx.ids, pp.ty);
            let pd = self.builder().prototype_param(ctx, name, loc(pp.loc), ty, pp.index, pp.flags);
            if let Some(owner) = owner {
                self.ast.written_refs.note_prototype_param(pd, Some(owner));
            }
            proto_decls.push(pd);
        }
        let dec = |w: u32| -> Option<DeclId> {
            match w {
                NONE => None,
                LEX_TU => Some(tu),
                w if w & PARAM != 0 => cx.params.get((w & !PARAM) as usize).copied(),
                w if w & PROTO_PARAM != 0 => proto_decls.get((w & !PROTO_PARAM) as usize).copied(),
                w => cx.ids.get(w as usize).copied(),
            }
        };
        let mut found_ids = vec![None; t.found_sets.len()];
        let candidates: Vec<Option<FoundSetId>> = t
            .sets
            .iter()
            .map(|s| {
                (s.found != NONE).then(|| self.image_candidates(t, s.found, &dec, &mut found_ids))
            })
            .collect();
        let set = |w: u32| -> Option<AdlSet> {
            let s = t.sets.get(w as usize)?;
            let list = s.list.iter().map(|&x| dec(x)).collect::<Option<Vec<DeclId>>>()?;
            let bringers = s.bringers.iter().map(|&x| dec(x)).collect::<Option<Vec<DeclId>>>()?;
            let (ns, cls) = (s.ns as usize, s.cls as usize);
            let set = AdlSet::from_raw_parts(
                &list[..ns],
                &list[ns..ns + cls],
                &list[ns + cls..],
                s.bringer_ends.clone(),
                bringers,
            );
            let places = s.decode_places(dec);
            Some(set.with_found(candidates[w as usize]).with_unsearched(places))
        };
        let chains = self.image_udir_chains(t, &dec);
        let qual_paths = self.image_qual_paths(t, &dec);
        let route_ids = self.image_route_sets(t, &dec, &chains, &qual_paths);
        let mut pushed: Vec<WrittenRefId> = Vec::with_capacity(t.entries.len());
        let keys = self.ast.written_refs.subst_keys_on();
        for e in &t.entries {
            let [lo, hi, entity, found, enclosing, qual, udir, adl, routes] = e.words;
            let qualifier = match qual {
                NONE => RefQualifier::NONE,
                Q_GLOBAL => RefQualifier::GLOBAL,
                Q_SPEC => RefQualifier::SPECIFIER,
                q => RefQualifier::entry(pushed[q as usize]),
            };
            let r = WrittenRef {
                range: Span::new(loc(lo), loc(hi)),
                entity: dec(entity),
                found: dec(found),
                enclosing: dec(enclosing),
                qualifier,
                role: RefRole::from_u8(e.role).unwrap_or(RefRole::Expr),
                flags: e.flags,
                extra_flags: if keys { e.extra_flags } else { e.extra_flags & !REF_ADL_REACH_MASK },
                how: RefLookup::from_u8(e.how).unwrap_or_default(),
            };
            // An imported entry's mark is `Imported` (spec/ast.md §18.17.5).
            let Some(id) = self.ast.written_refs.push_marked(r, MARK_IMPORTED) else { return };
            pushed.push(id);
            if r.role == RefRole::Designator
                && r.flags & REF_DEPENDENT != 0
                && r.range.lo.is_valid()
            {
                self.ast.written_refs.defer_designator(r.range.lo, id);
            }
            if let Some(u) = dec(udir) {
                self.ast.written_refs.set_using_directive(id, Some(u));
            }
            if adl != NONE
                && let Some(s) = set(adl)
            {
                self.ast.written_refs.set_adl(id, s);
            }
            if routes != NONE
                && let Some(Some(rs)) = route_ids.get(routes as usize)
            {
                self.ast.written_refs.set_routes(id, *rs);
            }
        }
        if let (Some(&first), Some(&last)) = (pushed.first(), pushed.last()) {
            self.ast.written_refs.note_image_entries(first.index() as u32, last.index() as u32 + 1);
        }
        for &[h, lo, hi] in &t.arg_lists {
            let (lo, hi) = (lo as usize, hi as usize);
            if lo < hi && hi <= pushed.len() {
                let base = pushed[lo].index();
                if (lo..hi).all(|i| pushed[i].index() == base + (i - lo)) {
                    self.ast.written_refs.note_arg_list(
                        loc(h),
                        base as u32,
                        (base + (hi - lo)) as u32,
                        Loc::INVALID,
                        Loc::INVALID,
                    );
                }
            }
        }
        for &[entry, decl] in &t.declared {
            self.ast.written_refs.set_declared(pushed[entry as usize], cx.ids[decl as usize]);
        }
        for &(entry, kind, decl) in &t.formed {
            let f = match kind {
                FORMED_CLASS => FormedType::Class(cx.ids[decl as usize]),
                FORMED_NO_CLASS => FormedType::NoClass,
                FORMED_FAILED => FormedType::Failed,
                _ => FormedType::Dependent,
            };
            self.ast.written_refs.note_formed(pushed[entry as usize], f);
        }
        self.image_def_only(t, &pushed, &dec);
        let spec_ids = self.image_specs(t, &pushed, (&dec, &set, &route_ids));
        self.image_spec_misses(t, &dec, &loc);
        self.mark_imported_specs(&spec_ids);
        for n in &t.nodes {
            if let Some((entry, node, head)) = self.image_node(img, tys, cx, *n, (&dec, &loc)) {
                self.ast.written_refs.note_pattern_node(node, pushed[entry as usize]);
                if let Some(h) = head {
                    self.ast.written_refs.note_pattern_head(node, h);
                }
            }
        }
        for &[entry, d, u] in &t.udirs {
            if let (Some(d), Some(u)) = (dec(d), dec(u)) {
                let d = self.ast.first(d);
                self.ast.written_refs.note_pattern_udir(pushed[entry as usize], d, u);
            }
        }
        self.image_ref_paths(t, &pushed, &dec, &chains);
        for &[entry, d, rs] in &t.spec_ord_routes {
            if let (Some(d), Some(Some(rs))) = (dec(d), route_ids.get(rs as usize)) {
                let d = self.ast.first(d);
                self.ast.written_refs.note_pattern_ord_routes(pushed[entry as usize], d, *rs);
            }
        }
        self.image_leads(t, &pushed, &loc, &dec);
        self.image_object_sites(t, &pushed, &dec);
        for &[companion, primary] in &t.dtor_companions {
            self.ast
                .written_refs
                .set_dtor_companion(pushed[companion as usize], pushed[primary as usize]);
        }
        for &entry in &t.elaborated_tags {
            self.ast.written_refs.note_elaborated_tag(pushed[entry as usize]);
        }
        for &[expr, component, name] in &t.pseudo_dtors {
            let qualifier = match component {
                Q_SPEC => RefQualifier::SPECIFIER,
                q => RefQualifier::entry(pushed[q as usize]),
            };
            let name = (name != NONE).then(|| pushed[name as usize]);
            self.ast.written_refs.note_pseudo_dtor_link(cx.built.expr(expr), qualifier, name);
        }
        for &id in &t.reflect_operands {
            self.ast.written_refs.set_reflect_operand(pushed[id as usize]);
        }
        self.image_found(t, &pushed, &dec, &mut found_ids);
        self.image_search(t, &pushed, &spec_ids, (&dec, &set, &route_ids), &mut found_ids);
        self.image_groups(t, &dec);
        let keys_before = self.ast.written_refs.subst_key_len();
        let key_ids = self.image_keys(img, tys, cx, t, &pushed, (&dec, &set, &route_ids));
        let tl_ids = self.image_token_less(cx, t, &loc, (&dec, &set, &route_ids));
        for &[entry, set] in &t.cand_rows {
            let s = self.image_candidates(t, set, &dec, &mut found_ids);
            self.ast.written_refs.set_ordinary_candidates(pushed[entry as usize], s);
        }
        for &[row, set] in &t.token_less_cand_rows {
            if let Some(id) = tl_ids[row as usize] {
                let s = self.image_candidates(t, set, &dec, &mut found_ids);
                self.ast.written_refs.set_token_less_ordinary_candidates(id, s);
            }
        }
        for &(raw_tag, place, extra, key) in &t.place_attempts {
            let Some(kid) = key_ids.get(key as usize).copied().flatten() else {
                continue;
            };
            let tag = raw_tag & !0x80;
            let role = if raw_tag & 0x80 != 0 {
                DelegationRole::Produced
            } else {
                DelegationRole::Attempt
            };
            let mapped = match tag {
                0 => pushed.get(place as usize).copied().map(SelectionPlace::Written),
                1 => spec_ids.get(place as usize).copied().flatten().map(SelectionPlace::Spec),
                2 => tl_ids.get(place as usize).copied().flatten().map(SelectionPlace::TokenLess),
                3 => key_ids.get(place as usize).copied().flatten().map(SelectionPlace::Subst),
                4 => pushed.get(place as usize).copied().zip(dec(extra)).map(|(entry, spec)| {
                    SelectionPlace::SpecEntry { spec: self.ast.first(spec), entry }
                }),
                _ => None,
            };
            if let Some(p) = mapped {
                self.ast.written_refs.restore_selection_attempt_link_as(p, kid, role);
            } else if tag == 3 {
                // The enclosing attempt did not import (§18.14.12).
                self.ast.written_refs.note_place_incomplete(kid, PlaceIncomplete::ParentOmitted);
            }
        }
        for rec in &t.deduction_inputs {
            let key = if rec.key == NONE {
                None
            } else {
                match key_ids.get(rec.key as usize).copied().flatten() {
                    Some(kid) => Some(kid),
                    None => continue,
                }
            };
            let mapped = match rec.place_tag {
                0 => pushed.get(rec.place as usize).copied().map(SelectionPlace::Written),
                1 => spec_ids.get(rec.place as usize).copied().flatten().map(SelectionPlace::Spec),
                2 => {
                    tl_ids.get(rec.place as usize).copied().flatten().map(SelectionPlace::TokenLess)
                }
                3 => key_ids.get(rec.place as usize).copied().flatten().map(SelectionPlace::Subst),
                4 => pushed.get(rec.place as usize).copied().zip(dec(rec.place_extra)).map(
                    |(entry, spec)| SelectionPlace::SpecEntry { spec: self.ast.first(spec), entry },
                ),
                _ => None,
            };
            let Some(place) = mapped else { continue };
            let Some(template) = dec(rec.template).map(|d| self.ast.first(d)) else { continue };
            if key.is_some_and(|k| place == SelectionPlace::Subst(k)) {
                continue;
            }
            let spec =
                if rec.spec == NONE { None } else { dec(rec.spec).map(|d| self.ast.first(d)) };
            let owned: Vec<(DeductionParamKind, Vec<ExprId>)> = rec
                .params
                .iter()
                .map(|(k, ops)| {
                    let kind = DeductionParamKind::from_u8(*k).unwrap_or(DeductionParamKind::Other);
                    let exprs = ops.iter().map(|&w| cx.built.expr(w)).collect();
                    (kind, exprs)
                })
                .collect();
            let borrowed: Vec<(DeductionParamKind, &[ExprId])> =
                owned.iter().map(|(k, ops)| (*k, ops.as_slice())).collect();
            self.ast.written_refs.record_deduction_input(
                place,
                template,
                key,
                spec,
                rec.complete != 0,
                &borrowed,
            );
        }
        for &(key, reason) in &t.place_incomplete {
            if let Some(kid) = key_ids.get(key as usize).copied().flatten() {
                let r = PlaceIncomplete::from_u8_fail_closed(reason);
                // The account of a key this image committed holds the charge
                // of a missing place already (WP-5838). The other branch is a
                // safe default that no import takes: the template of an
                // image's key is a record of that image, an image that
                // declares a name the importer has is not merged (its source
                // is replayed), and building an image commits no key.
                if kid.index() >= keys_before {
                    self.ast.written_refs.restore_place_incomplete(kid, r);
                } else {
                    self.ast.written_refs.note_place_incomplete(kid, r);
                }
            }
        }
        for m in &t.made_by {
            let keys: Vec<SubstKeyId> =
                m.keys.iter().filter_map(|&k| key_ids.get(k as usize).copied().flatten()).collect();
            let lost = keys.len() != m.keys.len();
            match m.tag {
                1 => {
                    if let Some(row) = spec_ids.get(m.row as usize).copied().flatten() {
                        self.ast
                            .written_refs
                            .import_spec_made_by(row, m.kind, m.unkeyed, &keys, lost);
                    }
                }
                2 => {
                    if let Some(id) = tl_ids.get(m.row as usize).copied().flatten() {
                        self.ast
                            .written_refs
                            .import_token_less_made_by(id, m.kind, m.unkeyed, &keys, lost);
                    }
                }
                _ => {}
            }
        }
        if t.keys_on {
            self.image_inst_caller_events(img, tys, cx, t, &dec);
            for (entity_w, key_idxs) in &t.fn_sig_keys {
                let Some(spec) = dec(*entity_w) else { continue };
                let spec = self.ast.first(spec);
                let mapped: Vec<SubstKeyId> = key_idxs
                    .iter()
                    .filter_map(|&k| key_ids.get(k as usize).copied().flatten())
                    .collect();
                if !mapped.is_empty() {
                    self.ast.written_refs.restore_fn_sig_keys(spec, mapped);
                }
            }
        }
        for &w in &t.extent_miss {
            if let Some(d) = dec(w) {
                let _ = self.insert_extent_miss(self.ast.first(d));
            }
        }
        for &w in &t.exc_spec_miss {
            if let Some(d) = dec(w) {
                let _ = self.insert_exc_spec_miss(self.ast.first(d));
            }
        }
        for &w in &t.body_miss {
            if let Some(d) = dec(w) {
                self.insert_body_miss(self.ast.first(d));
            }
        }
        for &w in &t.selection_miss {
            if let Some(d) = dec(w) {
                let _ = self.templ.selection_miss.insert(self.ast.first(d));
            }
        }
        if t.keys_on {
            self.image_late(img, tys, cx, t, &dec);
            self.image_template_ids(cx, t, &pushed, &dec);
        }
        // The class was built again with its members: mark the one
        // instantiated from the pattern member.
        for &(c, m) in &t.member_extent_miss {
            if let (Some(class), Some(pattern)) = (dec(c), dec(m)) {
                let pattern = self.ast.first(pattern);
                let made: Vec<DeclId> = self
                    .ast
                    .members(class)
                    .filter(|&x| {
                        self.ast.instantiated_from(x).map(|p| self.ast.first(p)) == Some(pattern)
                    })
                    .collect();
                for x in made {
                    let _ = self.insert_extent_miss(self.ast.first(x));
                }
            }
        }
        for &[friend_rec, head_idx, start, len] in &t.friend_head_refs {
            if let Some(&fd) = cx.ids.get(friend_rec as usize)
                && let Some(&head) = self.ast.friend_own_heads(fd).get(head_idx as usize)
                && let Ok((lo, hi)) = contiguous_friend_head_range(&pushed, start, len)
            {
                self.ast.written_refs.record_friend_head_refs(head, lo, hi);
            }
        }
    }

    /// The pattern node `n` names and the index of its entry (`None`:
    /// its declaration or template name is not the importer's).
    fn image_node(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        cx: &RefsCtx<'_>,
        n: NodeRec,
        (dec, loc): NodeMaps<'_>,
    ) -> Option<(u32, PatternNode, Option<Loc>)> {
        let opt_head = |h: u32| (h != NONE).then(|| loc(h));
        Some(match n {
            NodeRec::Expr { entry, expr } => (entry, PatternNode::Expr(cx.built.expr(expr)), None),
            NodeRec::Type { entry, ty, loc: l } => {
                (entry, PatternNode::Type(self.image_ty(img, tys, cx.ids, ty), loc(l)), None)
            }
            NodeRec::Decl { entry, decl } => {
                let d = dec(decl)?;
                if self.kind_of(d) == kiln_ast::decl::DeclKind::NonTypeTemplateParm
                    && let Some(ArgView::Expr { expr, .. }) =
                        self.ast.templates.defaults.get(d).map(TemplateArg::view)
                {
                    (entry, PatternNode::Expr(self.addr_operand(expr)), None)
                } else {
                    (entry, PatternNode::Decl(d), None)
                }
            }
            NodeRec::Oper { entry, expr, slot, head } => {
                (entry, PatternNode::Oper(cx.built.expr(expr), slot), opt_head(head))
            }
            NodeRec::Template { entry, ty, loc: l } => {
                let q = self.image_ty(img, tys, cx.ids, QRef { ty, quals: 0 });
                (entry, PatternNode::Template(self.image_dep_tname(q)?, loc(l)), None)
            }
            NodeRec::DeclType { entry, decl, head } => {
                (entry, PatternNode::DeclType(dec(decl)?), opt_head(head))
            }
            NodeRec::ExprType { entry, expr, head } => {
                (entry, PatternNode::ExprType(cx.built.expr(expr)), opt_head(head))
            }
            NodeRec::ExprRow { entry, expr, head } => {
                (entry, PatternNode::ExprRow(cx.built.expr(expr)), opt_head(head))
            }
            NodeRec::Base { entry, decl, loc: l, head } => {
                (entry, PatternNode::Base(dec(decl)?, loc(l)), opt_head(head))
            }
            NodeRec::MemInit { entry, decl, loc: l, head } => {
                (entry, PatternNode::MemInit(dec(decl)?, loc(l)), opt_head(head))
            }
        })
    }

    fn image_udir_chains(
        &mut self,
        t: &RefsRec,
        dec: &dyn Fn(u32) -> Option<DeclId>,
    ) -> Vec<Option<UdirPath>> {
        t.route_chains
            .iter()
            .map(|words| {
                let dirs = words.iter().map(|&w| dec(w)).collect::<Option<Vec<_>>>()?;
                self.ast.written_refs.intern_udir_path(&dirs)
            })
            .collect()
    }

    fn image_ref_paths(
        &mut self,
        t: &RefsRec,
        pushed: &[WrittenRefId],
        dec: &dyn Fn(u32) -> Option<DeclId>,
        chains: &[Option<UdirPath>],
    ) {
        let map_path = |path| {
            let result = match path {
                UdirPathRec::FailClosed => None,
                UdirPathRec::One(d) => dec(d).map(UdirPath::One),
                UdirPathRec::Chain(c) => chains.get(c as usize).copied().flatten(),
            };
            result.map_or(RefUdirPath::FailClosed, RefUdirPath::Complete)
        };
        for &(entry, path) in &t.ref_paths {
            self.ast.written_refs.set_ref_udir_path(pushed[entry as usize], map_path(path));
        }
        for &(entry, d, path) in &t.pattern_paths {
            if let Some(d) = dec(d) {
                let entry = pushed[entry as usize];
                let d = self.ast.first(d);
                let refs = &mut self.ast.written_refs;
                let path = map_path(path);
                let prior = refs.pattern_udir_path_status(entry, d);
                // Two image words can identify the same entity after import.
                let status = if prior == RefUdirPath::Absent || prior == path {
                    path
                } else {
                    RefUdirPath::FailClosed
                };
                refs.note_pattern_udir_path(entry, d, status);
            }
        }
    }

    fn image_qual_step(
        &self,
        step: QualStepRec,
        dec: &dyn Fn(u32) -> Option<DeclId>,
    ) -> Option<QualStep> {
        Some(match step {
            QualStepRec::Udir(w) => QualStep::Udir(dec(w)?),
            QualStepRec::Inline(w) => QualStep::Inline(self.ast.first(dec(w)?)),
            QualStepRec::AnonRecord(w) => QualStep::AnonRecord(self.ast.primary_context(dec(w)?)),
        })
    }

    /// The definition-only routes of the image's entries (spec/ast.md
    /// §18.16.9, WP-5764), incomplete where a declaration is not in the
    /// importing unit.
    fn image_def_only(
        &mut self,
        t: &RefsRec,
        pushed: &[WrittenRefId],
        dec: &dyn Fn(u32) -> Option<DeclId>,
    ) {
        for rec in &t.def_only {
            let object = DefOnlyObject {
                site: DefOnlySite::ALL[usize::from(rec.site)],
                dependent_base: DependentBaseAnswer::ALL[usize::from(rec.base)],
            };
            let route = |(found, scope, steps): &(u32, u32, Vec<QualStepRec>)| {
                Some(DefOnlyRoute {
                    found: dec(*found)?,
                    scope: self.ast.first(dec(*scope)?),
                    steps: steps
                        .iter()
                        .map(|&step| self.image_qual_step(step, dec))
                        .collect::<Option<_>>()?,
                })
            };
            let set = match rec.routes.iter().map(route).collect::<Option<_>>() {
                Some(routes) if rec.flags & ROUTES_COMPLETE != 0 => DefOnlyRoutes {
                    site: object.site,
                    object_dependent_base: object.dependent_base,
                    complete: true,
                    ambiguous: rec.flags & ROUTES_AMBIGUOUS != 0,
                    routes,
                },
                _ => DefOnlyRoutes::incomplete(object),
            };
            self.ast.written_refs.set_def_only_routes(pushed[rec.entry as usize], set);
        }
    }

    /// The object-class lookup sites of the image's entries (spec/ast.md
    /// §18.16.10, WP-5770), after their qualifiers and leads: the
    /// specializations this unit makes find a site through them. A row
    /// that names a declaration not in the importing unit becomes a gap.
    fn image_object_sites(
        &mut self,
        t: &RefsRec,
        pushed: &[WrittenRefId],
        dec: &dyn Fn(u32) -> Option<DeclId>,
    ) {
        if t.object_sites.is_empty() {
            return;
        }
        let refs = &mut self.ast.written_refs;
        for rec in &t.object_sites {
            let id = pushed[rec.entry as usize];
            let object = DefOnlyObject {
                site: DefOnlySite::ALL[usize::from(rec.site)],
                dependent_base: DependentBaseAnswer::ALL[usize::from(rec.base)],
            };
            let form = ObjectSiteForm::ALL[usize::from(rec.form)];
            refs.note_object_site(id, ObjectSite::new(object, rec.replaceable, form));
            if let Some(gaps) = ObjectLookupGaps::from_bits(rec.gaps) {
                refs.note_object_lookup_gap(id, gaps);
            }
            for &(spec, class, entity, outcome) in &rec.rows {
                let lost = outcome & CLASS_NOT_CARRIED != 0;
                let class = match dec(class) {
                    Some(class) => ObjectClass::Known(class),
                    None if class == NONE && !lost => ObjectClass::NoClass,
                    None => ObjectClass::NotCarried,
                };
                match (dec(spec), entity == NONE, dec(entity)) {
                    (Some(spec), no_entity, entity) if no_entity == entity.is_none() => {
                        let outcome = usize::from(outcome & !CLASS_NOT_CARRIED);
                        let outcome = ObjectLookupOutcome::ALL[outcome];
                        refs.note_object_lookup(id, ObjectLookup { spec, class, outcome, entity });
                    }
                    _ => refs.note_object_lookup_gap(id, ObjectLookupGaps::NOT_CARRIED),
                }
            }
        }
        refs.relink_object_sites(pushed.iter().copied());
    }

    fn image_qual_paths(
        &mut self,
        t: &RefsRec,
        dec: &dyn Fn(u32) -> Option<DeclId>,
    ) -> Vec<Option<QualPath>> {
        t.route_qual_paths
            .iter()
            .map(|path| {
                let steps = path
                    .iter()
                    .map(|&step| self.image_qual_step(step, dec))
                    .collect::<Option<Vec<_>>>()?;
                Some(self.ast.written_refs.intern_qual_steps(&steps))
            })
            .collect()
    }

    fn image_route_sets(
        &mut self,
        t: &RefsRec,
        dec: &dyn Fn(u32) -> Option<DeclId>,
        chains: &[Option<UdirPath>],
        qual_paths: &[Option<QualPath>],
    ) -> Vec<Option<RouteSetId>> {
        t.route_sets
            .iter()
            .map(|rs| {
                let mut names = Vec::with_capacity(rs.names.len());
                for &(kind, val) in &rs.names {
                    let dn = match kind {
                        0 => {
                            let s = t.route_strings.get(val as usize)?;
                            DeclName::ident(self.ast.symbols().intern(s))
                        }
                        1 => DeclName::operator(OverloadedOperator::from_u8(val as u8)?),
                        2 => {
                            let s = t.route_strings.get(val as usize)?;
                            DeclName::literal_operator(self.ast.symbols().intern(s))
                        }
                        _ => return None,
                    };
                    names.push(dn);
                }
                let mut routes = Vec::with_capacity(rs.routes.len());
                for rt in &rs.routes {
                    let found = dec(rt.found)?;
                    let path = if rt.path == NONE {
                        QualPath::EMPTY
                    } else {
                        qual_paths.get(rt.path as usize).copied().flatten()?
                    };
                    let kind = match rt.tag {
                        0 => RouteKind::Ordinary {
                            scope: self.ast.first(dec(rt.a)?),
                            udir: dec(rt.b).map(UdirPath::One),
                            path,
                        },
                        3 => RouteKind::Ordinary {
                            scope: self.ast.first(dec(rt.a)?),
                            udir: Some(chains.get(rt.b as usize).copied().flatten()?),
                            path,
                        },
                        1 => RouteKind::AdlNamespace { ns: self.ast.first(dec(rt.a)?) },
                        2 => RouteKind::AdlFriend { class: self.ast.first(dec(rt.a)?) },
                        4 => RouteKind::Qualified { ns: self.ast.first(dec(rt.a)?), path },
                        5 => RouteKind::Member { class: self.ast.first(dec(rt.a)?) },
                        _ => return None,
                    };
                    routes.push(Route { found, kind });
                }
                Some(self.ast.written_refs.intern_routes(&names, &routes, rs.flags))
            })
            .collect()
    }

    /// The unit's token-less selections (spec/ast.md §18.15).
    fn image_token_less(
        &mut self,
        cx: &RefsCtx<'_>,
        t: &RefsRec,
        loc: &dyn Fn(u32) -> Loc,
        (dec, set, route_ids): RefMaps<'_>,
    ) -> Vec<Option<TokenLessId>> {
        let mut ids = Vec::with_capacity(t.token_less.len());
        for r in &t.token_less {
            let [cause_word, l, spec, entity, found, udir, adl, index, routes, holder] = r.words;
            let cause = match r.cause_kind {
                1 => TokenLessCause::Expr(cx.built.expr(cause_word)),
                2 => TokenLessCause::Stmt(cx.built.stmt(cause_word)),
                3 => match dec(cause_word) {
                    Some(d) => TokenLessCause::Decl(d),
                    None => TokenLessCause::None,
                },
                _ => TokenLessCause::None,
            };
            let adl = if adl == NONE { None } else { set(adl) };
            let adl = adl.map(|a| self.ast.written_refs.intern_adl(a));
            let routes = if routes == NONE {
                None
            } else {
                route_ids.get(routes as usize).copied().flatten()
            };
            let Some(role) = TokenLessRole::from_u8(r.role) else {
                ids.push(None);
                continue;
            };
            let id = self.ast.written_refs.push_token_less(TokenLessSelection {
                cause,
                loc: loc(l),
                holder: dec(holder),
                spec: dec(spec).map(|d| self.ast.first(d)),
                entity: dec(entity).map(|d| self.ast.first(d)),
                found: dec(found).map(|d| self.ast.first(d)),
                udir: dec(udir),
                adl,
                routes,
                index,
                role,
                how: RefLookup::from_u8(r.how).unwrap_or_default(),
                flags: r.flags,
            });
            ids.push(id);
        }
        for &[stmt, cand, rs] in &t.stmt_ord_routes {
            if let (Some(c), Some(Some(rs))) = (dec(cand), route_ids.get(rs as usize).copied()) {
                self.ast.written_refs.note_stmt_ord_routes(
                    cx.built.stmt(stmt),
                    self.ast.first(c),
                    rs,
                );
            }
        }
        for &[stmt, cand, udir] in &t.stmt_udirs {
            if let (Some(c), Some(u)) = (dec(cand), dec(udir)) {
                self.ast.written_refs.note_stmt_udir(cx.built.stmt(stmt), self.ast.first(c), u);
            }
        }
        for &[rebuilt, root] in &t.stmt_pattern_origins {
            self.ast
                .written_refs
                .note_stmt_pattern_origin(cx.built.stmt(rebuilt), cx.built.stmt(root));
        }
        for &(kind, l, entity) in &t.known_divergences {
            if let Some(kind) = KnownDivergenceKind::from_u8(kind) {
                let _ = self.ast.written_refs.push_known_divergence(KnownDivergence {
                    kind,
                    loc: loc(l),
                    entity: dec(entity).map(|d| self.ast.first(d)),
                });
            }
        }
        ids
    }

    /// The section's per-specialization misses (spec/ast.md §18.9.4
    /// "Misses", WP-3919), noted again. The exporter's attempts are not in
    /// the image, so the verifier takes each miss as justified (WP-6033).
    fn image_spec_misses(
        &mut self,
        t: &RefsRec,
        dec: &dyn Fn(u32) -> Option<DeclId>,
        loc: &dyn Fn(u32) -> Loc,
    ) {
        for &(spec, at, frame) in &t.spec_misses {
            if let Some(spec) = dec(spec)
                && let Some(frame) = SpecMissFrame::from_u8(frame)
            {
                let m = kiln_ast::written_refs::SpecMiss { spec, at: loc(at), frame };
                self.note_verifier_non_attempt_spec_miss(m.spec, m.at);
                self.ast.written_refs.note_spec_miss(m);
            }
        }
    }

    /// The unit's per-specialization rows (spec/ast.md §18.9).
    /// Returns each row's id in the importer's table (`None` for one of a
    /// specialization it cannot map).
    /// The exporter's marks count its own declarations: imported
    /// per-specialization rows without an ADL mark read `Imported`
    /// (spec/ast.md §18.17.5).
    fn mark_imported_specs(&mut self, ids: &[Option<SpecRefId>]) {
        if !self.records_ref_marks() {
            return;
        }
        for &id in ids.iter().flatten() {
            if self.ast.written_refs.spec_mark_of(id) == LookupMark::NoContext {
                self.ast.written_refs.set_spec_mark(id, MARK_IMPORTED);
            }
        }
    }

    fn image_specs(
        &mut self,
        t: &RefsRec,
        pushed: &[WrittenRefId],
        (dec, set, route_ids): RefMaps<'_>,
    ) -> Vec<Option<SpecRefId>> {
        let mut ids = Vec::with_capacity(t.specs.len());
        for s in &t.specs {
            let [entry, spec, entity, found, adl, udir, naming, routes] = s.words;
            let Some(spec) = dec(spec) else {
                ids.push(None);
                continue;
            };
            let adl = if adl == NONE { None } else { set(adl) };
            let adl = adl.map(|a| self.ast.written_refs.intern_adl(a));
            let routes = if routes == NONE {
                None
            } else {
                route_ids.get(routes as usize).copied().flatten()
            };
            let id = self.ast.written_refs.push_spec(SpecRef {
                entry: pushed[entry as usize],
                spec,
                entity: dec(entity),
                found: dec(found),
                adl,
                routes,
                udir: dec(udir),
                naming_class: dec(naming),
                flags: s.flags,
                how: RefLookup::from_u8(s.how).unwrap_or_default(),
                unkeyed: s.unkeyed,
            });
            ids.push(Some(id));
        }
        ids
    }

    /// The importer's form of the key a [`DelegRec`] names.
    fn image_deleg(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        dec: &dyn Fn(u32) -> Option<DeclId>,
        d: &DelegRec,
    ) -> Option<SubstDelegation> {
        let kind = SubstKind::from_u8(d.kind)?;
        let holes = matches!(kind, SubstKind::Satisfaction | SubstKind::NttpType);
        let args = self.image_key_args(img, tys, ids, &d.args, holes)?;
        let extra = match kind {
            SubstKind::DefaultArg | SubstKind::NttpType => dec(d.extra)?.raw(),
            SubstKind::Deduction => d.extra,
            _ => 0,
        };
        let template = self.ast.first(dec(d.template)?);
        Some(SubstDelegation { kind, template, args, extra })
    }

    /// Gives this unit the carried late-charge graph (spec/ast.md
    /// §18.14.11, WP-5121): its vertices, after this unit's own, the
    /// pending extent bits and the keys waiting on a late charge, so a late
    /// charge in the importer reaches them as it would in one unit. A key
    /// the importer cannot map is dropped, and so is a vertex, bit or key
    /// left with no edge. A bit already pending here waits on both
    /// vertices.
    fn image_late(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        cx: &RefsCtx<'_>,
        t: &RefsRec,
        dec: &dyn Fn(u32) -> Option<DeclId>,
    ) {
        let mut map = |this: &mut Self, d: &DelegRec| this.image_deleg(img, tys, cx.ids, dec, d);
        let mut renumber: Vec<Option<u32>> = Vec::with_capacity(t.late_vertices.len());
        for recs in &t.late_vertices {
            let edges = image_late_edges(recs, &renumber, |d| map(self, d));
            let v = (!edges.is_empty()).then(|| self.templ.late.add_vertex(&edges));
            renumber.push(v);
        }
        for n in &t.late_nodes {
            let (Some(d), Some(v)) = (dec(n.decl), renumber[n.vertex as usize]) else { continue };
            let d = self.ast.first(d);
            let node = match n.tag {
                0 => LateNode::Extent(d),
                1 => LateNode::ExcSpec(d),
                2 => LateNode::Body(d),
                _ => LateNode::Selection(d),
            };
            let v = match self.templ.late.nodes.get(&node) {
                Some(&old) if old != v => {
                    let mut both = [LateEdge::Vertex(old), LateEdge::Vertex(v)];
                    both.sort_unstable();
                    self.templ.late.add_vertex(&both)
                }
                _ => v,
            };
            let _ = self.templ.late.nodes.insert(node, v);
            self.note_late_node(node);
        }
        for k in &t.late_keys {
            let Some(key) = map(self, &k.key) else { continue };
            let edges = image_late_edges(&k.edges, &renumber, |d| map(self, d));
            if !edges.is_empty() {
                let entry = self.templ.late.keys.entry(key).or_default();
                for e in edges {
                    crate::written_keys::push_late_edge(entry, e);
                }
            }
        }
    }

    /// Gives this table the caller events of the unit's carried
    /// instantiations (§18.9.3, WP-4987, WP-4999), so a reuse of one gives its
    /// caller what the unit's own reuse would. An instantiation with an
    /// event this importer cannot map, or linking to an instantiation that has
    /// no list in the importer, is left out whole (cascading to a fixed point).
    fn image_inst_caller_events(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        cx: &RefsCtx<'_>,
        t: &RefsRec,
        dec: &dyn Fn(u32) -> Option<DeclId>,
    ) {
        let mut mapped: Vec<((DeclId, InstReach), Vec<CallerEvent>)> =
            Vec::with_capacity(t.inst_caller_events.len());
        for rec in &t.inst_caller_events {
            let entry = (|| {
                let entity = self.ast.first(dec(rec.entity)?);
                let reach = InstReach::from_u8(rec.reach)?;
                let mut events = Vec::with_capacity(rec.events.len());
                for e in &rec.events {
                    match e {
                        InstCallerEvent::Miss => events.push(CallerEvent::Miss),
                        InstCallerEvent::Inst { entity: te, reach: tr } => {
                            let te = self.ast.first(dec(*te)?);
                            let tr = InstReach::from_u8(*tr)?;
                            if (te, tr) == (entity, reach) {
                                return None;
                            }
                            events.push(CallerEvent::Inst(te, tr));
                        }
                        InstCallerEvent::Edge(d) => {
                            let kind = SubstKind::from_u8(d.kind)?;
                            let args = self.image_key_args(
                                img,
                                tys,
                                cx.ids,
                                &d.args,
                                matches!(kind, SubstKind::Satisfaction | SubstKind::NttpType),
                            )?;
                            let extra = match kind {
                                SubstKind::DefaultArg | SubstKind::NttpType => dec(d.extra)?.raw(),
                                SubstKind::Deduction => d.extra,
                                _ => 0,
                            };
                            let template = self.ast.first(dec(d.template)?);
                            events.push(CallerEvent::Edge(SubstDelegation {
                                kind,
                                template,
                                args,
                                extra,
                            }));
                        }
                    }
                }
                (!events.is_empty()).then_some(((entity, reach), events))
            })();
            mapped.extend(entry);
        }
        drop_dangling_imported_inst_events(&mut mapped, |e, r| {
            !self.ast.written_refs.inst_caller_events(e, r).is_empty()
        });
        for ((entity, reach), events) in mapped {
            for e in events {
                let _ = self.ast.written_refs.note_inst_caller_event(entity, reach, e);
            }
        }
    }

    /// Restores carried written template-id recognition records (§18.18) when
    /// keys are enabled in the importing unit.
    #[allow(clippy::too_many_lines, reason = "decodes all TemplateIdRecognitionBasis variants")]
    fn image_template_ids(
        &mut self,
        cx: &RefsCtx<'_>,
        t: &RefsRec,
        pushed: &[WrittenRefId],
        dec: &dyn Fn(u32) -> Option<DeclId>,
    ) {
        if !self.ast.written_refs.subst_keys_on() || t.template_ids.is_empty() {
            return;
        }
        let loc = |o: u32| if o == NONE { Loc::INVALID } else { cx.main.get(o) };
        for rec in &t.template_ids {
            let entry = if rec.entry == NONE {
                None
            } else {
                let Some(&id) = pushed.get(rec.entry as usize) else { continue };
                Some(id)
            };
            let name = match rec.name_kind {
                0 => {
                    let Some(s) = t.route_strings.get(rec.name_val as usize) else { continue };
                    Some(DeclName::ident(self.ast.symbols().intern(s)))
                }
                1 => {
                    let Some(op) =
                        u8::try_from(rec.name_val).ok().and_then(OverloadedOperator::from_u8)
                    else {
                        continue;
                    };
                    Some(DeclName::operator(op))
                }
                2 => {
                    let Some(s) = t.route_strings.get(rec.name_val as usize) else { continue };
                    Some(DeclName::literal_operator(self.ast.symbols().intern(s)))
                }
                0xFF => None,
                _ => continue,
            };
            let Some(context) = TemplateIdContext::from_u8(rec.context) else { continue };
            let enclosing = if rec.enclosing == NONE {
                None
            } else {
                let Some(d) = dec(rec.enclosing) else { continue };
                Some(d)
            };
            let map_decls =
                |ws: &[u32]| -> Option<Vec<DeclId>> { ws.iter().map(|&w| dec(w)).collect() };
            let (basis, found_decls) = match rec.basis_tag {
                0 => (
                    TemplateIdRecognitionBasis::ExplicitTemplateKeyword {
                        keyword_loc: loc(rec.basis_a),
                    },
                    Vec::new(),
                ),
                1 => {
                    let Some(lookup) = AssumedTemplateLookup::from_u8(rec.basis_sub) else {
                        continue;
                    };
                    (TemplateIdRecognitionBasis::AssumedTemplate { lookup }, Vec::new())
                }
                2 => {
                    let Some(kind) = TemplateDeclKind::from_u8(rec.basis_sub) else { continue };
                    let Some(decls) = map_decls(&rec.basis_decls) else { continue };
                    (
                        TemplateIdRecognitionBasis::LookupFoundTemplate {
                            kind,
                            templates_start: 0,
                            templates_len: 0,
                        },
                        decls,
                    )
                }
                3 => {
                    let Some(kind) = TemplateDeclKind::from_u8(rec.basis_sub) else { continue };
                    let Some(class) = dec(rec.basis_a) else { continue };
                    let Some(decls) = map_decls(&rec.basis_decls) else { continue };
                    (
                        TemplateIdRecognitionBasis::ClassMemberTemplate {
                            class,
                            kind,
                            templates_start: 0,
                            templates_len: 0,
                        },
                        decls,
                    )
                }
                4 => {
                    let Some(class_template) = dec(rec.basis_a) else { continue };
                    (TemplateIdRecognitionBasis::InjectedClassName { class_template }, Vec::new())
                }
                5 => {
                    let Some(kind) = TemplateDeclKind::from_u8(rec.basis_sub) else { continue };
                    let Some(owner_template) = dec(rec.basis_a) else { continue };
                    (
                        TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate {
                            owner_template,
                            kind,
                        },
                        Vec::new(),
                    )
                }
                6 => (TemplateIdRecognitionBasis::DependentMember, Vec::new()),
                7 => (TemplateIdRecognitionBasis::SpliceTemplate, Vec::new()),
                8 => (TemplateIdRecognitionBasis::ErrorRecovery, Vec::new()),
                _ => continue,
            };
            let _ = self.ast.written_refs.record_template_id(
                TemplateIdRecognition {
                    entry,
                    name,
                    name_span: Span::new(loc(rec.name_lo), loc(rec.name_hi)),
                    langle: loc(rec.langle),
                    rangle: loc(rec.rangle),
                    context,
                    flags: rec.flags,
                    enclosing,
                    basis,
                },
                &found_decls,
            );
        }
    }

    /// The unit's substitution keys (spec/ast.md §18.14), when the
    /// importer records them: each committed as the unit committed it
    /// (an identity the importer has already is kept as it is). A unit
    /// that did not record keys, and keys the image left out or the
    /// importer cannot map, are listed as gaps.
    #[allow(
        clippy::too_many_lines,
        reason = "restores regions, outer_bounds, keys, rows and delegations"
    )]
    fn image_keys(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        cx: &RefsCtx<'_>,
        t: &RefsRec,
        pushed: &[WrittenRefId],
        (dec, set, route_ids): RefMaps<'_>,
    ) -> Vec<Option<SubstKeyId>> {
        if !self.ast.written_refs.subst_keys_on() {
            return Vec::new();
        }
        if !t.keys_on {
            let u = Unrecorded::ModuleKeys { module: img.module.clone(), files: cx.files.into() };
            self.ast.written_refs.note_unrecorded_keys(u);
            return Vec::new();
        }
        // A quiet instantiation of the unit leaves rows out of the image
        // too (spec/ast.md §18.19).
        self.ast.written_refs.add_suspended_instantiations(t.suspended);
        // Restore regions with contiguity validation (WP-4245 §5.6): if the
        // importer's merge did not preserve a contiguous entry run, drop the
        // region so importer-side matches of that partial fail closed (`?`).
        for reg in &t.key_regions {
            let Some(decl) = dec(reg.decl) else { continue };
            let mut spans = Vec::with_capacity(reg.spans.len());
            let mut ok = true;
            for sp in &reg.spans {
                let Some(part) = RegionPart::from_u8(sp.part) else {
                    ok = false;
                    break;
                };
                if sp.lo == NONE && sp.hi == NONE {
                    spans.push(RegionSpan { lo: 0, hi: 0, part, index: sp.index });
                } else {
                    let lo = sp.lo as usize;
                    let hi = sp.hi as usize;
                    if lo >= hi || hi > pushed.len() {
                        ok = false;
                        break;
                    }
                    let base = pushed[lo].index();
                    let contiguous = (lo..hi).all(|i| pushed[i].index() == base + (i - lo));
                    if !contiguous {
                        ok = false;
                        break;
                    }
                    spans.push(RegionSpan {
                        lo: base as u32,
                        hi: (base + (hi - lo)) as u32,
                        part,
                        index: sp.index,
                    });
                }
            }
            if ok {
                self.ast.written_refs.set_subst_region(decl, &spans);
            }
        }
        // Restore explicit outer-bound records for carried member partials (D7).
        for ob in &t.key_outer_bounds {
            let Some(decl) = dec(ob.decl) else { continue };
            let mut entries = Vec::with_capacity(ob.entries.len());
            let mut ok = true;
            for &[e, sw] in &ob.entries {
                let Some(spec) = dec(sw) else {
                    ok = false;
                    break;
                };
                let Some(&wid) = pushed.get(e as usize) else {
                    ok = false;
                    break;
                };
                entries.push(OuterBoundEntry { entry: wid, spec });
            }
            if ok && !entries.is_empty() {
                self.ast.written_refs.set_outer_bound(decl, &entries);
            }
        }
        let [mut left_keys, mut left_rows] = t.keys_left_out;
        let mut at = 0usize;
        let mut rows = Vec::new();
        let mut imported_delegations = Vec::new();
        let mut unmapped_checks = Vec::new();
        let mut key_ids: Vec<Option<SubstKeyId>> = Vec::with_capacity(t.keys.len());
        let keys_before = self.ast.written_refs.subst_key_len();
        for (at_key, k) in t.keys.iter().enumerate() {
            let recs = &t.key_rows[at..at + k.rows as usize];
            at += k.rows as usize;
            rows.clear();
            let ok = (|| {
                let kind = SubstKind::from_u8(k.kind)?;
                let outcome = SubstOutcome::from_u8(k.outcome)?;
                let template = self.ast.first(dec(k.template)?);
                let region_decl =
                    if k.region_decl == NONE { None } else { Some(dec(k.region_decl)?) };
                let args = self.image_key_args(
                    img,
                    tys,
                    cx.ids,
                    &k.args,
                    matches!(kind, SubstKind::Satisfaction | SubstKind::NttpType),
                )?;
                let extra = match (kind, &k.deduced) {
                    (SubstKind::DefaultArg | SubstKind::NttpType, _) => dec(k.extra)?.raw(),
                    (SubstKind::Deduction, _) => k.extra,
                    (SubstKind::PartialMatch, Some(l)) => {
                        self.image_key_args(img, tys, cx.ids, l, false)?.raw()
                    }
                    _ => 0,
                };
                let mut root = Vec::with_capacity(k.root.len());
                for x in &k.root {
                    root.push(self.image_root_slot(img, tys, cx.ids, x)?);
                }
                let mut delegations = Vec::with_capacity(k.delegations.len());
                let mut delegation_roles = Vec::with_capacity(k.delegations.len());
                for d in &k.delegations {
                    delegations.push(self.image_deleg(img, tys, cx.ids, dec, d)?);
                    delegation_roles.push(if d.attempt {
                        DelegationRole::Attempt
                    } else {
                        DelegationRole::Produced
                    });
                }
                let mut not_reached = Vec::with_capacity(k.not_reached.len());
                for &e in &k.not_reached {
                    not_reached.push(*pushed.get(e as usize)?);
                }
                let (failure, skipped) = match k.failure {
                    Some(failure) => {
                        let entry = if failure.entry == NONE {
                            None
                        } else {
                            Some(*pushed.get(failure.entry as usize)?)
                        };
                        (
                            Some(SubstFail {
                                entry,
                                child: failure.child,
                                reason: FailReason::from_raw(failure.reason)?,
                            }),
                            failure.after_failure as usize,
                        )
                    }
                    None => (None, 0),
                };
                let (not_reached, after_failure) =
                    not_reached.split_at(not_reached.len().checked_sub(skipped)?);
                let mut reach_short = Vec::with_capacity(k.reach_short.len());
                for &e in &k.reach_short {
                    reach_short.push(*pushed.get(e as usize)?);
                }
                for r in recs {
                    let [entry, entity, found, adl, udir, naming, routes] = r.words;
                    let adl = if adl == NONE { None } else { Some(set(adl)?) };
                    let routes = if routes == NONE {
                        None
                    } else {
                        Some((*route_ids.get(routes as usize)?)?)
                    };
                    rows.push(SubstRef {
                        entry: pushed[entry as usize],
                        entity: dec(entity),
                        found: dec(found),
                        adl: adl.map(|a| self.ast.written_refs.intern_adl(a)),
                        routes,
                        udir: dec(udir),
                        naming_class: dec(naming),
                        flags: r.flags,
                        how: RefLookup::from_u8(r.how).unwrap_or_default(),
                    });
                }
                let (mut skipped_names, mut stops) = (Vec::new(), Vec::new());
                let mut skips = SkipCommit::default();
                let loc_or_none = |at| if at == NONE { Loc::INVALID } else { cx.main.get(at) };
                if let Some(s) = &k.skips {
                    for n in &s.names {
                        let reason = SkipReason::from_u8(n.reason)?;
                        let place = if n.entry == NONE {
                            SkippedName::operand(loc_or_none(n.at), reason)
                        } else {
                            SkippedName::entry(*pushed.get(n.entry as usize)?, reason)
                        };
                        skipped_names.push(SkippedName { stop: n.stop, ..place });
                    }
                    stops.extend(
                        s.stops
                            .iter()
                            .map(|&(at, ordinal)| SkipStop { at: loc_or_none(at), ordinal }),
                    );
                    (skips.unrecorded, skips.charged) = (s.unrecorded, s.charged);
                }
                (skips.names, skips.stops) = (&skipped_names, &stops);
                let mut exempt = Vec::with_capacity(k.exempt.len());
                for (d, reason) in &k.exempt {
                    let reason = *ExemptReason::ALL.get(usize::from(*reason))?;
                    exempt.push(ExemptReach {
                        target: self.image_deleg(img, tys, cx.ids, dec, d)?,
                        reason,
                    });
                }
                let id = self.ast.written_refs.commit_subst_with_account(
                    kind,
                    outcome,
                    template,
                    args,
                    extra,
                    &rows,
                    &root,
                    SubstAccountCommit {
                        unaccounted: k.unaccounted,
                        foreign: k.foreign,
                        misses: k.misses,
                        region_decl,
                        delegations: &delegations,
                        delegation_roles: &delegation_roles,
                        not_reached,
                        after_failure,
                        failure,
                        diverged: k.diverged,
                        reach_short: &reach_short,
                        skips,
                    },
                );
                if let Some(id) = id {
                    self.ast.written_refs.set_subst_exempt(id, &exempt);
                }
                if let (Some(id), Some(sp)) = (id, &k.spelling) {
                    // The run's first key the importer committed from
                    // this image: its own keys, and the image's keys it
                    // had already, are no record this run made.
                    let first = (sp.run_start as usize..key_ids.len())
                        .find_map(|i| key_ids[i].filter(|&k| k.index() >= keys_before));
                    let run_start = first.map_or(id.index(), SubstKeyId::index);
                    self.image_key_spelling(img, tys, cx.ids, id, sp, run_start);
                }
                if let Some(id) = id
                    && k.unaccounted != SUBST_NO_ACCOUNT
                    && !k.delegations.is_empty()
                {
                    imported_delegations.push((id, &k.delegations));
                }
                let mapped =
                    id.or_else(|| self.ast.written_refs.subst_key_of(kind, template, args, extra));
                if let (None, Some(had), Some(sp)) = (id, mapped, &k.spelling) {
                    // A key the importer had: the image's run is a later
                    // run of it (§18.14.13).
                    self.image_key_spelling(img, tys, cx.ids, had, sp, had.index());
                }
                Some(mapped)
            })();
            if let Some(mapped) = ok {
                key_ids.push(mapped);
            } else {
                key_ids.push(None);
                left_keys += 1;
                left_rows += k.rows;
                let relies = !k.delegations.is_empty()
                    || t.place_attempts.iter().any(|&(tag, place, _, key)| {
                        tag & 0x7F == 3 && place as usize == at_key && key != place
                    });
                if k.kind == SubstKind::Satisfaction as u8
                    && k.unaccounted == 0
                    && !k.diverged
                    && !relies
                {
                    unmapped_checks.push((k.template, &k.args));
                }
            }
        }
        // Before the accounts below are settled: a check that the exporter
        // judged keeps its answer, although the importer, which has the
        // unit's later declarations too, may judge it otherwise (WP-6214).
        // So does one whose key is in the image but could not be mapped, if
        // that key is certified by itself.
        let judged = t.judged_checks.iter().map(|(template, args)| (*template, args, false));
        let unmapped = unmapped_checks.into_iter().map(|(template, args)| (template, args, true));
        for (template, args, had_key) in judged.chain(unmapped) {
            if let Some(template) = dec(template)
                && let Some(args) = self.image_key_args(img, tys, cx.ids, args, true)
            {
                let template = self.ast.first(template);
                let kind = SubstKind::Satisfaction;
                let d = SubstDelegation { kind, template, args, extra: 0 };
                if !had_key || self.ast.written_refs.check_names_something(&self.ast, d) {
                    self.ast.written_refs.note_judged_check(template, args);
                }
            }
        }
        // Reconcile delegation accounts after all keys in the image have been
        // imported (covering forward references within the image, targets left
        // out of the image, and targets already committed in the importer).
        // Any edge still unlinked is registered so a later commit of that
        // target reverses the charge.
        let mut unlinked_edges = Vec::new();
        for (id, records) in imported_delegations {
            unlinked_edges.clear();
            let mut delta = 0i32;
            {
                let refs = &self.ast.written_refs;
                for (&d, record) in refs.subst_delegations(id).iter().zip(records) {
                    let now_linked = refs.is_delegation_linked(&self.ast, d);
                    match (record.linked, now_linked) {
                        (true, false) => {
                            delta += 1;
                            unlinked_edges.push(d);
                        }
                        (false, false) => {
                            unlinked_edges.push(d);
                        }
                        (false, true) => {
                            delta -= 1;
                        }
                        (true, true) => {}
                    }
                }
            }
            let refs = &mut self.ast.written_refs;
            if delta != 0 {
                refs.adjust_subst_unaccounted(id, delta);
            }
            for &d in &unlinked_edges {
                refs.note_subst_unlinked_delegation(id, d);
            }
        }
        // The exporter's passed `Deduction` steps and the regions its
        // failed keys failed in (§18.14.12, WP-5001): an imported failed key
        // a pass contradicts, or the importer's own, is `diverged`.
        for (fail, list) in [(false, &t.key_passes), (true, &t.key_fail_regions)] {
            for d in list {
                let pass = (|| {
                    let template = self.ast.first(dec(d.template)?);
                    let args = self.image_key_args(img, tys, cx.ids, &d.args, false)?;
                    Some((template, args))
                })();
                let refs = &mut self.ast.written_refs;
                match pass {
                    Some((template, args)) if fail => {
                        if let (extra, Some(region)) = DeduceRegion::split(d.extra) {
                            refs.note_deduction_failed_region(template, args, extra, region);
                        }
                    }
                    Some((template, args)) => refs.note_deduction_passed(template, args, d.extra),
                    None => left_keys += 1,
                }
            }
        }
        if left_keys != 0 {
            let u = Unrecorded::ModuleKeysLeftOut {
                module: img.module.clone(),
                keys: left_keys,
                rows: left_rows,
            };
            self.ast.written_refs.note_unrecorded_keys(u);
        }
        key_ids
    }

    /// The canonical argument list of image arguments `recs` (a pack's
    /// elements one pack); `None` for an argument the importer cannot
    /// build. An explicit hole in a Satisfaction identity is preserved.
    fn image_key_args(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        recs: &[ArgRec],
        allow_holes: bool,
    ) -> Option<ArgListId> {
        let args = self.image_args_with_packs(img, tys, ids, recs, allow_holes)?;
        Some(self.ast.types.canonical_args(args))
    }

    /// Key `id`'s spelling from its record (spec/ast.md §18.14.13), its
    /// run starting at key `run_start`: nothing when an argument or the
    /// root does not rebuild, or the arguments are not the key's. A key
    /// that has a record keeps it; the image's is another run of the key,
    /// which marks the record order-dependent when the sugar differs or
    /// the image's record was.
    fn image_key_spelling(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        id: SubstKeyId,
        sp: &SpellRec,
        run_start: usize,
    ) {
        let error = TemplateArg::ty(QualType::ERROR);
        let holes = sp.args.contains(&ArgRec::Hole);
        let Some(args) = self.image_args_with_packs(img, tys, ids, &sp.args, holes) else {
            return;
        };
        let has_error = |l: ArgListId| self.ast.types.args(l).contains(&error);
        if has_error(args)
            || self.ast.types.args(args).iter().any(|a| match a.view() {
                ArgView::Pack(l) => has_error(l),
                _ => false,
            })
        {
            return;
        }
        let root = match sp.root {
            Some(q) => {
                let q = self.image_ty(img, tys, ids, q);
                if q == QualType::ERROR {
                    return;
                }
                Some(q)
            }
            None => None,
        };
        let Some(rest) = kiln_ast::written_refs::SpellingRest::from_u8(sp.rest) else { return };
        if self.ast.types.canonical_args(args) != self.ast.written_refs.subst_key(id).args {
            return;
        }
        let rec = kiln_ast::written_refs::KeySpelling {
            args,
            written: sp.written,
            rest,
            formed: sp.formed,
            root,
            run_start: u32::try_from(run_start).unwrap_or(u32::MAX),
            order_dependent: sp.order_dependent,
        };
        if self.ast.written_refs.subst_spelling(id).is_none() {
            self.ast.written_refs.set_subst_spelling(id, rec);
        } else if self.ast.written_refs.subst_spelling_differs(&self.ast, id, &rec) {
            self.ast.written_refs.mark_subst_spelling_order_dependent(id);
        }
    }

    /// Root slot `x` of a carried key (spec/ast.md §18.14.10): an
    /// argument list as written (not canonical); `None` for a slot the
    /// importer cannot build (the key is then counted as left out).
    fn image_root_slot(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        x: &SlotRec,
    ) -> Option<RootSlot> {
        let error = TemplateArg::ty(QualType::ERROR);
        Some(match x {
            SlotRec::NotReached(lookups) => RootSlot::short_circuited(*lookups),
            SlotRec::Failed => RootSlot::FAILED,
            SlotRec::Expr(e) => RootSlot::expr(self.image_texpr(*e)?),
            SlotRec::Type(q) => {
                let q = self.image_ty(img, tys, ids, *q);
                if q == QualType::ERROR {
                    return None;
                }
                RootSlot::ty(q)
            }
            SlotRec::Args(recs) => {
                let mut v = Vec::with_capacity(recs.len());
                for a in recs {
                    let ty = self.image_ty(img, tys, ids, a.q());
                    let arg = self.image_targ(ids, ty, a);
                    if arg == TemplateArg::NULL || arg == error {
                        return None;
                    }
                    v.push(arg);
                }
                RootSlot::args(self.ast.types.arg_list(&v))
            }
        })
    }

    /// The declarator groups of the unit's shared entries (spec/ast.md
    /// §18.3.1): one the importer cannot map is left out, its entries
    /// then held by their first declaration.
    fn image_groups(&mut self, t: &RefsRec, dec: &dyn Fn(u32) -> Option<DeclId>) {
        for g in &t.groups {
            if let Some(decls) = g.iter().map(|&w| dec(w)).collect::<Option<Vec<DeclId>>>() {
                self.ast.written_refs.push_group(&decls);
            }
        }
    }

    /// The tokens of the unit's entries outside their ranges (spec/ast.md
    /// §18.11.2): a leading `::`, a destructor's `~`, a specifier's first
    /// token, the `]` or `)` closing an `operator` entry (§18.13), and
    /// the expression's location of an entry whose range was mapped into
    /// one location space (§18.2.1).
    fn image_leads(
        &mut self,
        t: &RefsRec,
        pushed: &[WrittenRefId],
        loc: &dyn Fn(u32) -> Loc,
        dec: &dyn Fn(u32) -> Option<DeclId>,
    ) {
        for &[entry, colon, tilde, spec, close, langle, rangle, expr, ns] in &t.leads {
            let some = |o: u32| (o != NONE).then(|| loc(o));
            let id = pushed[entry as usize];
            self.ast.written_refs.set_lead(id, some(colon), some(tilde), some(close));
            if let Some(s) = some(spec) {
                self.ast.written_refs.set_specifier_lo(id, s);
            }
            if let Some(ns) = dec(ns) {
                let ns = self.ast.first(ns);
                self.ast.written_refs.set_specifier_namespace(id, ns);
            }
            if let (Some(l), Some(r)) = (some(langle), some(rangle)) {
                self.ast.written_refs.set_args(id, l, r);
            }
            if let Some(e) = some(expr) {
                self.ast.written_refs.set_expr_lo(id, e);
            }
        }
    }

    /// The found sets of the unit's dependent entries (spec/ast.md
    /// §18.12): `decl` a first declaration, `found` the visible
    /// redeclaration (or using-shadow) lookup saw; a set with an element
    /// the importer cannot map is left out.
    fn image_found(
        &mut self,
        t: &RefsRec,
        pushed: &[WrittenRefId],
        dec: &dyn Fn(u32) -> Option<DeclId>,
        sets: &mut [Option<FoundSetId>],
    ) {
        for &[entry, set] in &t.found_rows {
            let Some(s) = self.image_found_set(t, set, dec, sets) else { continue };
            self.ast.written_refs.set_found(pushed[entry as usize], s);
        }
    }

    /// The importer's found set of the section's set `set`, interned once
    /// through `sets`; `None` when it cannot map an element.
    fn image_found_set(
        &mut self,
        t: &RefsRec,
        set: u32,
        dec: &dyn Fn(u32) -> Option<DeclId>,
        sets: &mut [Option<FoundSetId>],
    ) -> Option<FoundSetId> {
        if let Some(s) = sets[set as usize] {
            return Some(s);
        }
        let f = &t.found_sets[set as usize];
        let decls = f.decls.iter().map(|&[d, g]| {
            let raw_d = dec(d)?;
            let decl = self.ast.first(raw_d);
            let found = if g == d { raw_d } else { dec(g)? };
            Some(FoundDecl { decl, found })
        });
        let decls = decls.collect::<Option<Vec<FoundDecl>>>()?;
        let how = RefLookup::from_u8(f.how).unwrap_or_default();
        let s = self.ast.written_refs.intern_found(&decls, how, f.flags);
        sets[set as usize] = Some(s);
        Some(s)
    }

    /// The importer's candidate set of the section's found set `set`
    /// (spec/ast.md §18.13.11): one with an element the importer cannot map
    /// is kept without it and says so ([`FOUND_INCOMPLETE_UNMAPPED`]).
    fn image_candidates(
        &mut self,
        t: &RefsRec,
        set: u32,
        dec: &dyn Fn(u32) -> Option<DeclId>,
        sets: &mut [Option<FoundSetId>],
    ) -> FoundSetId {
        if let Some(s) = self.image_found_set(t, set, dec, sets) {
            return s;
        }
        let f = &t.found_sets[set as usize];
        let decls: Vec<FoundDecl> = f
            .decls
            .iter()
            .filter_map(|&[d, g]| Some(FoundDecl { decl: self.ast.first(dec(d)?), found: dec(g)? }))
            .collect();
        let lost = decls.len() != f.decls.len();
        let flags = f.flags | if lost { FOUND_INCOMPLETE_UNMAPPED } else { 0 };
        let how = RefLookup::from_u8(f.how).unwrap_or_default();
        self.ast.written_refs.intern_found(&decls, how, flags)
    }

    /// The unit's operator search records (spec/ast.md §18.13.10): one
    /// with a found set the importer cannot map is left out.
    fn image_search(
        &mut self,
        t: &RefsRec,
        pushed: &[WrittenRefId],
        spec_ids: &[Option<SpecRefId>],
        (dec, scope_set, _): RefMaps<'_>,
        sets: &mut [Option<FoundSetId>],
    ) {
        let mut recs: Vec<Option<Option<OperSearch>>> = vec![None; t.search_pool.len()];
        let mut rec = |this: &mut Self, i: u32| -> Option<OperSearch> {
            if let Some(r) = recs[i as usize] {
                return r;
            }
            let [head, a0, a1, scopes, ne_found] = t.search_pool[i as usize];
            let r = (|| {
                let op = OverloadedOperator::from_u8((head & 0xff) as u8)?;
                let mut adl = [None; 2];
                for (s, a) in adl.iter_mut().zip([a0, a1]) {
                    if a != NONE {
                        *s = Some(this.image_found_set(t, a, dec, sets)?);
                    }
                }
                let ne_scopes = match scopes {
                    NONE => None,
                    w => Some(this.ast.written_refs.intern_adl(scope_set(w)?)),
                };
                let ne_found = match ne_found {
                    NONE => None,
                    w => Some(this.image_found_set(t, w, dec, sets)?),
                };
                Some(OperSearch {
                    op,
                    mask: (head >> 8) as u8,
                    flags: (head >> 16) as u8,
                    adl,
                    ne_scopes,
                    ne_found,
                })
            })();
            recs[i as usize] = Some(r);
            r
        };
        for &[entry, i] in &t.search_rows {
            if let Some(s) = rec(self, i) {
                self.ast.written_refs.set_search(pushed[entry as usize], s);
            }
        }
        for &[spec, i] in &t.spec_search_rows {
            if let Some(id) = spec_ids[spec as usize]
                && let Some(s) = rec(self, i)
            {
                self.ast.written_refs.set_spec_search(id, s);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{sample, template_sample};
    use super::super::{decode, decode_with, encode};
    use super::*;
    use kiln_ast::types::BuiltinType;
    use kiln_ast::written_refs::{DeductionStep, REF_UNRESOLVED};

    #[test]
    fn image_writer_never_keeps_a_partial_place_list() {
        let places = [DeclId::new(1), DeclId::new(2), DeclId::new(3)];
        let words = AdlSetRec::encode_places(&places, |d| (d != places[1]).then_some(0));
        assert!(words.is_empty());
    }

    #[test]
    fn image_reader_never_keeps_a_partial_place_list() {
        let set = AdlSetRec { unsearched: vec![1, 2, 3], ..AdlSetRec::default() };
        let places = set.decode_places(|w| (w != 2).then(|| DeclId::new(w)));
        assert!(places.is_empty());
    }

    /// `sample` with a table: entry 0 names record 1 (with a type pattern
    /// node), entry 1 the first parameter, qualified by entry 0, with a
    /// set naming record 0, a row for record 7, a using-declarator node
    /// (record 1), an operator token node and a using-directive (record 0)
    /// for record 1; entry 1 is dependent, with substitution keys of
    /// record 7: an alias key with two rows, a default-argument key
    /// (parameter record 1) without rows and a partial-match key with a
    /// deduced list; the alias key's root has a type, a not-reached and a
    /// failed slot, the default-argument key's none, the partial-match
    /// key's one argument list (spec/ast.md §18.14.10).
    fn sample_keys(int: QRef) -> Vec<KeyRec> {
        vec![
            KeyRec {
                kind: SubstKind::Alias as u8,
                outcome: 1,
                diverged: false,
                unaccounted: 0,
                foreign: 0,
                misses: 0,
                template: 7,
                region_decl: NONE,
                args: vec![ArgRec::Type(int)],
                extra: 0,
                deduced: None,
                rows: 2,
                root: vec![SlotRec::Type(int), SlotRec::NotReached(0), SlotRec::Failed],
                delegations: Vec::new(),
                not_reached: Vec::new(),
                reach_short: Vec::new(),
                failure: None,
                spelling: None,
                skips: None,
                exempt: Vec::new(),
            },
            KeyRec {
                kind: SubstKind::DefaultArg as u8,
                outcome: 1,
                diverged: false,
                unaccounted: 1,
                foreign: 0,
                misses: 1,
                template: 7,
                region_decl: NONE,
                args: vec![ArgRec::Pack(2), ArgRec::Type(int), ArgRec::Type(int)],
                extra: 1,
                deduced: None,
                rows: 0,
                root: Vec::new(),
                delegations: Vec::new(),
                not_reached: Vec::new(),
                reach_short: Vec::new(),
                failure: None,
                spelling: None,
                skips: None,
                exempt: Vec::new(),
            },
            KeyRec {
                kind: SubstKind::PartialMatch as u8,
                outcome: 1,
                diverged: false,
                unaccounted: 2,
                foreign: 1,
                misses: 0,
                template: 7,
                region_decl: NONE,
                args: vec![ArgRec::Type(int)],
                extra: 0,
                deduced: Some(vec![ArgRec::Type(int)]),
                rows: 0,
                root: vec![
                    SlotRec::Args(vec![ArgRec::Type(int)]),
                    SlotRec::Type(int),
                    SlotRec::NotReached(0),
                ],
                delegations: vec![DelegRec {
                    kind: SubstKind::Alias as u8,
                    linked: false,
                    attempt: false,
                    template: 7,
                    args: vec![ArgRec::Type(int)],
                    extra: 0,
                }],
                not_reached: vec![1],
                reach_short: Vec::new(),
                failure: None,
                spelling: None,
                skips: None,
                exempt: Vec::new(),
            },
        ]
    }

    fn with_table() -> Image {
        let mut img = sample();
        let int = QRef { ty: BuiltinType::Int as u32, quals: 0 };
        let entry = |words, role: RefRole, flags| EntryRec {
            words,
            role: role as u8,
            flags,
            extra_flags: 0,
            how: 1,
        };
        img.refs = Refs::Table(Box::new(RefsRec {
            sets: vec![AdlSetRec {
                ns: 1,
                cls: 0,
                list: vec![0],
                bringer_ends: vec![1],
                bringers: vec![1],
                found: 1,
                unsearched: Vec::new(),
            }],
            route_strings: vec!["f".into()],
            route_chains: vec![vec![1, 7]],
            route_sets: vec![RouteSetImgRec {
                flags: ROUTES_COMPLETE,
                names: vec![(0, 0), (1, u32::from(OverloadedOperator::EqualEqual as u8))],
                routes: vec![
                    RouteImgRec { tag: 0, found: 1, a: LEX_TU, b: NONE, path: NONE },
                    RouteImgRec { tag: 1, found: 1, a: 0, b: NONE, path: NONE },
                    RouteImgRec { tag: 3, found: 1, a: LEX_TU, b: 0, path: NONE },
                ],
            }],
            entries: vec![
                entry([0, 1, 1, NONE, LEX_TU, NONE, NONE, NONE, NONE], RefRole::Nns, 0),
                entry([2, 3, PARAM, NONE, 7, 0, NONE, 0, 0], RefRole::Expr, REF_DEPENDENT),
                // `decltype(e)::m` (WP-2828): its specifier's first token.
                entry([2, 3, 1, NONE, LEX_TU, Q_SPEC, NONE, NONE, NONE], RefRole::Expr, 0),
                // A name the declarator group of records 7 and 1 shares
                // (WP-3144).
                entry([0, 1, 1, NONE, 7, NONE, NONE, NONE, NONE], RefRole::Type, REF_GROUP),
            ],
            specs: vec![SpecRec {
                words: [1, 7, 1, NONE, NONE, NONE, 7, 0],
                flags: 0,
                how: 1,
                unkeyed: 0,
            }],
            nodes: vec![
                NodeRec::Expr { entry: 1, expr: 0 },
                NodeRec::Type { entry: 0, ty: int, loc: 5 },
                NodeRec::Decl { entry: 1, decl: 1 },
                // A binary fold's second operator token (WP-2910; head WP-5123).
                NodeRec::Oper { entry: 1, expr: 0, slot: 1, head: 7 },
            ],
            udirs: vec![[1, 1, 0]],
            spec_ord_routes: vec![[1, 1, 0]],
            leads: vec![
                [1, NONE, 4, NONE, NONE, NONE, NONE, NONE, NONE],
                [2, NONE, NONE, 0, NONE, NONE, NONE, NONE, 0],
            ],
            found_sets: vec![
                FoundRec { how: 1, flags: 1, decls: vec![[1, 1], [0, 1]] },
                FoundRec {
                    how: RefLookup::Adl as u8,
                    flags: FOUND_INCOMPLETE_UNMAPPED,
                    decls: vec![[1, 1]],
                },
            ],
            found_rows: vec![[1, 0]],
            cand_rows: vec![[0, 0], [2, 0]],
            groups: vec![vec![7, 1]],
            keys_on: true,
            keys: sample_keys(int),
            key_rows: vec![
                KeyRowRec { words: [1, 1, NONE, 0, NONE, 7, 0], flags: 0, how: 1 },
                KeyRowRec { words: [1, NONE, NONE, NONE, NONE, NONE, NONE], flags: 1, how: 0 },
            ],
            keys_left_out: [1, 3],
            key_regions: vec![RegionRec {
                decl: 7,
                spans: vec![
                    RegionSpanRec { lo: 1, hi: 2, part: RegionPart::Args as u8, index: 0 },
                    RegionSpanRec {
                        lo: NONE,
                        hi: NONE,
                        part: RegionPart::AliasType as u8,
                        index: 0,
                    },
                ],
            }],
            key_outer_bounds: vec![OuterBoundRec { decl: 7, entries: vec![[1, 7]] }],
            proto_params: vec![ProtoParamRec {
                ctx: LEX_TU,
                owner: 7,
                loc: 1,
                name: 0,
                ty: int,
                index: 0,
                flags: 0,
            }],
            ..RefsRec::default()
        }));
        img
    }

    fn table(img: &mut Image) -> &mut RefsRec {
        match &mut img.refs {
            Refs::Table(t) => t,
            _ => unreachable!("with_table has a table"),
        }
    }

    /// spec/modules.md §11.11 "Written references": the section round
    /// trips; off, it is one empty-length word after the image a
    /// compiler without it writes; an importer that does not record skips
    /// it undecoded.
    #[test]
    fn written_refs_section() {
        let img = with_table();
        let on = encode(&img);
        assert_eq!(decode(&on).as_ref(), Ok(&img));
        let off = encode(&sample());
        let head = off.len() - 4;
        assert_eq!(off[head..], [0, 0, 0, 0]);
        assert_eq!(on[..head], off[..head]);
        assert!(on.len() > off.len());
        let skipped = decode_with(&on, false).expect("skipped");
        assert_eq!(skipped.refs, Refs::Skipped);
        assert_eq!(Image { refs: Refs::Off, ..skipped }, decode(&off).expect("off"));
    }

    #[test]
    fn partial_satisfaction_keys_and_delegations_round_trip() {
        let mut img = with_table();
        let table = table(&mut img);
        let int = table.keys[0].args[0];
        let kind = SubstKind::Satisfaction as u8;
        let args = vec![int, ArgRec::Hole, ArgRec::Pack(1), int, ArgRec::Hole];
        table.keys[0].kind = kind;
        table.keys[0].args = args.clone();
        table.keys[0].root[1] = SlotRec::NotReached(3);
        let mut second = table.keys[0].clone();
        second.args.swap(0, 1);
        second.outcome = SubstOutcome::Unsatisfied as u8;
        second.rows = 0;
        table.keys.push(second);
        table.keys[2].delegations[0] =
            DelegRec { kind, linked: true, attempt: false, template: 7, args, extra: 0 };
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
    }

    /// The passed steps and the failed region of the deduction `t.keys[3]`.
    fn add_deduction_passes(t: &mut RefsRec) {
        // A passed `Deduction` step (WP-5001).
        let pass = &t.keys[3];
        t.key_passes.push(DelegRec {
            kind: SubstKind::Deduction as u8,
            linked: false,
            attempt: false,
            template: pass.template,
            args: pass.args.clone(),
            extra: DeductionExtra::new(DeductionStep::Signature, 1, 0).encode(),
        });
        let deduce = DeductionExtra::new(DeductionStep::Deduce, 1, 0).encode();
        let rec = |extra| DelegRec {
            kind: SubstKind::Deduction as u8,
            linked: false,
            attempt: false,
            template: pass.template,
            args: pass.args.clone(),
            extra,
        };
        let (passed, failed) =
            (rec(DeduceRegions::CALL.tag(deduce)), rec(DeduceRegion::TrailingReturn.tag(deduce)));
        t.key_passes.push(passed);
        t.key_fail_regions.push(failed);
    }

    fn with_attempt_keys() -> Image {
        let mut img = template_sample();
        let deduction_template = u32::try_from(img.decls.len() - 1).unwrap();
        img.refs = with_table().refs;
        let t = table(&mut img);
        t.entries[2].flags |= REF_DEPENDENT;
        let alias = &mut t.keys[0];
        alias.outcome = SubstOutcome::Failed as u8;
        alias.diverged = true;
        alias.unaccounted = 1;
        alias.not_reached = vec![2];
        alias.failure = Some(FailureRec {
            entry: 1,
            child: SubstFail::NO_CHILD,
            reason: FailReason::diagnostic(kiln_diag::DiagId::sema_no_member).raw(),
            after_failure: 1,
        });
        // What it skipped: an entry, an operand and one without an offset;
        // and a key its certificate leaves out (WP-5745).
        alias.skips = Some(SkipsRec {
            unrecorded: 1,
            charged: 1,
            names: vec![
                SkipNameRec { entry: 1, at: NONE, reason: SkipReason::Conjunct as u8, stop: 2 },
                SkipNameRec {
                    entry: NONE,
                    at: 3,
                    reason: SkipReason::ParameterOnly as u8,
                    stop: 0,
                },
                SkipNameRec { entry: NONE, at: NONE, reason: SkipReason::Unknown as u8, stop: 1 },
            ],
            // One with an offset and one without.
            stops: vec![(2, 1), (NONE, 3)],
        });
        alias.exempt = vec![(
            DelegRec {
                kind: SubstKind::Alias as u8,
                linked: false,
                attempt: false,
                template: 7,
                args: alias.args.clone(),
                extra: 0,
            },
            ExemptReason::UnreadMember as u8,
        )];
        t.key_rows[1].flags = REF_UNRESOLVED;
        t.key_rows[1].words[2] = 1;
        t.key_rows[1].words[5] = 7;

        let partial = &mut t.keys[2];
        partial.outcome = SubstOutcome::Failed as u8;
        partial.failure = Some(FailureRec {
            entry: NONE,
            child: 0,
            reason: FailReason::CHILD.raw(),
            after_failure: 0,
        });
        // An argument slot after a failed one, then a failed slot after a
        // parameter type slot and after a not-reached one (WP-5603).
        let (arg, ty) = (partial.root[0].clone(), partial.root[1].clone());
        assert!(matches!((&arg, &ty), (SlotRec::Args(_), SlotRec::Type(_))));
        partial.root = vec![
            arg.clone(),
            SlotRec::Failed,
            arg,
            ty,
            SlotRec::Failed,
            SlotRec::NotReached(0),
            SlotRec::Failed,
        ];
        partial.delegations[0].linked = true;

        let mut deduction = t.keys[1].clone();
        deduction.kind = SubstKind::Deduction as u8;
        deduction.outcome = SubstOutcome::Failed as u8;
        deduction.template = deduction_template;
        deduction.extra = DeductionExtra::new(DeductionStep::Default, 1, 1).encode();
        deduction.failure = Some(FailureRec {
            entry: NONE,
            child: SubstFail::NO_CHILD,
            reason: FailReason::MISMATCH.raw(),
            after_failure: 0,
        });
        t.keys[1].delegations.push(DelegRec {
            kind: deduction.kind,
            linked: true,
            attempt: true,
            template: deduction.template,
            args: deduction.args.clone(),
            extra: deduction.extra,
        });
        t.keys.push(deduction.clone());
        deduction.outcome = SubstOutcome::Rejected as u8;
        deduction.extra = DeductionExtra::new(DeductionStep::Post, 1, 0).encode();
        deduction.failure = None;
        t.keys.push(deduction);
        let partial_args = t.keys[2].args.clone();
        t.keys[1].delegations.push(DelegRec {
            kind: SubstKind::PartialMatch as u8,
            linked: true,
            attempt: false,
            template: 7,
            args: partial_args,
            extra: 0,
        });
        add_deduction_passes(t);
        img
    }

    #[test]
    fn failed_attempt_keys_and_delegations_round_trip() {
        let img = with_attempt_keys();
        assert_eq!(decode(&encode(&img)), Ok(img));
    }

    #[test]
    fn failed_keys_require_the_producers_diagnostic_schema() {
        let mut img = with_attempt_keys();
        let mut wire = Wr(Vec::new());
        encode_keys(&mut wire, table(&mut img));
        assert_ne!(wire.0[0] & KEYS_DIAG_SCHEMA, 0);
        wire.0[1] ^= 1;
        assert!(decode_keys(&mut Rd(&wire.0), &mut RefsRec::default()).is_err());
        wire.0[0] &= !KEYS_DIAG_SCHEMA;
        wire.0.drain(1..9);
        assert!(decode_keys(&mut Rd(&wire.0), &mut RefsRec::default()).is_err());
    }

    #[test]
    fn rejects_invalid_attempt_key_records() {
        type Corrupt = (&'static str, fn(&mut RefsRec));
        fn skips(t: &mut RefsRec) -> &mut SkipsRec {
            t.keys[0].skips.as_mut().unwrap()
        }
        let corrupt: &[Corrupt] = &[
            ("missing failure point", |t| t.keys[0].failure = None),
            ("failure on substituted key", |t| t.keys[0].outcome = SubstOutcome::Substituted as u8),
            ("failure on satisfaction", |t| t.keys[0].kind = SubstKind::Satisfaction as u8),
            ("rejected alias", |t| {
                t.keys[0].outcome = SubstOutcome::Rejected as u8;
                t.keys[0].failure = None;
            }),
            ("failure entry out of range", |t| t.keys[0].failure.as_mut().unwrap().entry = 99),
            ("failure entry independent", |t| t.keys[0].failure.as_mut().unwrap().entry = 0),
            ("failure child out of range", |t| t.keys[2].failure.as_mut().unwrap().child = 1),
            ("unknown failure reason", |t| t.keys[0].failure.as_mut().unwrap().reason = 50_000),
            ("divergence with zero count", |t| t.keys[0].unaccounted = 0),
            ("after-failure count past suffix", |t| {
                t.keys[0].failure.as_mut().unwrap().after_failure = 2;
            }),
            ("after-failure entry independent", |t| t.keys[0].not_reached[0] = 0),
            ("skipped entry out of range", |t| skips(t).names[0].entry = 99),
            ("skipped entry twice", |t| {
                let n = skips(t).names[0];
                skips(t).names.push(n);
            }),
            ("a skipped entry with an offset", |t| skips(t).names[0].at = 3),
            ("unknown skip reason", |t| skips(t).names[0].reason = 99),
            ("a skip charge past the account", |t| skips(t).charged = 2),
            ("a skip charge past the counted places", |t| skips(t).names.truncate(0)),
            ("a skipped place behind no stop of its key", |t| skips(t).names[0].stop = 3),
            ("a stop with no place behind it", |t| skips(t).names[0].stop = 0),
            ("a skip record of nothing", |t| {
                *skips(t) =
                    SkipsRec { unrecorded: 0, charged: 0, names: Vec::new(), stops: Vec::new() };
            }),
            ("unknown exempt reason", |t| t.keys[0].exempt[0].1 = 2),
            ("an exempt key of a non-template word", |t| t.keys[0].exempt[0].0.template = 1000),
            ("unknown deduction step", |t| t.keys[3].extra = 0),
            ("deduction index out of range", |t| t.keys[3].extra += 1),
            ("index on a post check", |t| t.keys[4].extra += 1),
            ("deduction of a non-template", |t| t.keys[3].template = LEX_TU),
            ("deduction without a numeric account", |t| t.keys[3].unaccounted = SUBST_NO_ACCOUNT),
            ("root on a deduction", |t| t.keys[3].root.push(SlotRec::Failed)),
            ("a failed match's argument slot after a not-reached slot", |t| {
                t.keys[2].root.swap(2, 3);
            }),
            ("unknown delegated deduction step", |t| t.keys[1].delegations[0].extra = 0),
            ("delegated deduction index out of range", |t| t.keys[1].delegations[0].extra += 1),
            ("nonzero partial-match delegation payload", |t| t.keys[1].delegations[1].extra = 1),
            ("unknown passed deduction step", |t| t.key_passes[0].extra = 0),
            ("passed step of a non-template", |t| t.key_passes[0].template = LEX_TU),
            ("regions on a passed step but Deduce", |t| {
                t.key_passes[0].extra = DeduceRegions::CALL.tag(t.key_passes[0].extra);
            }),
            ("passed Deduce step without regions", |t| {
                t.key_passes[1].extra = DeduceRegions::split(t.key_passes[1].extra).0;
            }),
            ("failed region on a step but Deduce", |t| {
                t.key_fail_regions[0].extra = t.key_passes[0].extra;
            }),
            ("failed region of a non-template", |t| t.key_fail_regions[0].template = LEX_TU),
            ("judged check of the unit", |t| t.judged_checks.push((LEX_TU, Vec::new()))),
            ("judged check of a template out of range", |t| {
                t.judged_checks.push((9999, Vec::new()));
            }),
            ("unknown failed region", |t| t.key_fail_regions[0].extra |= 0xF << 28),
            ("passed step with keys off", |t| {
                t.keys.clear();
                t.key_rows.clear();
                t.key_regions.clear();
                t.key_outer_bounds.clear();
                t.keys_on = false;
            }),
            ("failed region with keys off", |t| {
                t.keys.clear();
                t.key_rows.clear();
                t.key_regions.clear();
                t.key_outer_bounds.clear();
                t.key_passes.clear();
                t.keys_on = false;
            }),
        ];
        for (what, corrupt) in corrupt {
            let mut img = with_attempt_keys();
            corrupt(table(&mut img));
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
    }

    fn failed_attempt_keys(
        ast: &mut kiln_ast::Ast,
        sm: &kiln_source::SourceManager,
        main: FileId,
        child_account: Option<u16>,
    ) -> (SubstFail, SubstFail, [RootSlot; 2]) {
        let tu = ast.tu;
        let int = TemplateArg::ty(QualType::INT);
        let args = ast.types.arg_list(&[int]);
        let t = &mut ast.written_refs;
        let entries = [0, 2, 4, 6].map(|offset| {
            t.push(WrittenRef {
                range: Span::new(sm.loc(main, offset), sm.loc(main, offset + 1)),
                entity: None,
                found: None,
                enclosing: Some(tu),
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .unwrap()
        });
        // The first name is the failure point, with no keyed row. It
        // can be left out even when all the keyed rows are carried.
        let failure = SubstFail {
            entry: Some(entries[0]),
            child: SubstFail::NO_CHILD,
            reason: FailReason::diagnostic(kiln_diag::DiagId::sema_no_member),
        };
        let row = SubstRef {
            entry: entries[1],
            entity: None,
            found: Some(tu),
            adl: None,
            routes: None,
            udir: None,
            naming_class: Some(tu),
            flags: REF_UNRESOLVED,
            how: RefLookup::Qualified,
        };
        let edge = SubstDelegation { kind: SubstKind::Alias, template: tu, args, extra: 0 };
        let root = [RootSlot::FAILED, RootSlot::NOT_REACHED];
        let parent_failure = SubstFail { entry: None, child: 0, reason: FailReason::CHILD };
        t.commit_subst_with_account(
            SubstKind::PartialMatch,
            SubstOutcome::Failed,
            tu,
            args,
            0,
            &[],
            &root,
            SubstAccountCommit {
                unaccounted: u16::from(child_account.is_none_or(|n| n == SUBST_NO_ACCOUNT)),
                delegations: &[edge],
                not_reached: &[entries[2]],
                after_failure: &[entries[3]],
                failure: Some(parent_failure),
                ..Default::default()
            },
        )
        .unwrap();
        // Place the target after its caller to exercise a forward reference in the image.
        if let Some(unaccounted) = child_account {
            let child = t
                .commit_subst_with_account(
                    SubstKind::Alias,
                    SubstOutcome::Failed,
                    tu,
                    args,
                    0,
                    &[row],
                    &[],
                    SubstAccountCommit {
                        unaccounted,
                        failure: Some(failure),
                        ..Default::default()
                    },
                )
                .unwrap();
            t.mark_subst_diverged(child);
        }
        (failure, parent_failure, root)
    }

    #[test]
    fn failed_keys_survive_ast_import_and_unmappable_failure_keeps_child_edge() {
        use kiln_abi::Target;
        use kiln_ast::{Ast, types::TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("attempt.cppm", "a b c d\n".into()).unwrap();
        let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let sema = || {
            let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
            let mut ast =
                Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
            ast.written_refs.set_on(true);
            ast.written_refs.set_keys_on(true);
            Sema::for_target(ast, &diag, target)
        };
        let int = TemplateArg::ty(QualType::INT);
        for (child_account, preamble) in [
            (Some(0), NONE),
            (Some(0), 2),
            (Some(SUBST_NO_ACCOUNT), NONE),
            (Some(SUBST_NO_ACCOUNT), 2),
            (None, NONE),
        ] {
            let mut producer = sema();
            let (failure, parent_failure, root) =
                failed_attempt_keys(&mut producer.ast, &sm, main, child_account);
            let mut writer = Writer::new(&producer, main, false).unwrap();
            writer.img.preamble = preamble;
            writer.refs_section().unwrap();
            let expected_left_out = u32::from(child_account.is_some() && preamble != NONE);
            assert_eq!(table(&mut writer.img).keys_left_out, [expected_left_out; 2]);
            (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();
            let mut consumer = sema();
            consumer.load_module_image(
                "attempt.pcm",
                &encode(&writer.img),
                &[main],
                sm.loc(main, 0),
                preamble != NONE,
            );
            assert_eq!(diag.error_count(), 0);
            let tu = consumer.ast.tu;
            let args = consumer.ast.types.arg_list(&[int]);
            let t = &consumer.ast.written_refs;
            let caller = t.subst_key_of(SubstKind::PartialMatch, tu, args, 0).unwrap();
            let child_has_account = child_account == Some(0);
            assert_eq!(
                t.subst_key(caller).unaccounted(),
                Some(u16::from(!child_has_account || preamble != NONE))
            );
            assert_eq!(t.subst_fail(caller), Some(parent_failure));
            assert_eq!(t.subst_root(caller), &root);
            let offset = |entry| sm.offset_of(t.get(entry).range.lo).unwrap().1;
            assert_eq!(
                t.subst_not_reached(caller).iter().copied().map(offset).collect::<Vec<_>>(),
                [4, 6]
            );
            assert_eq!(
                t.subst_after_failure(caller).iter().copied().map(offset).collect::<Vec<_>>(),
                [6]
            );
            let edge = t.subst_delegations(caller)[0];
            assert_eq!(edge, SubstDelegation { template: tu, args, ..edge });
            if child_account.is_some() && preamble == NONE {
                let child = t.subst_delegation_key(edge).unwrap();
                assert_eq!(t.is_delegation_linked(&consumer.ast, edge), child_has_account);
                assert!(t.subst_diverged(child));
                assert_eq!(t.subst_key(child).unaccounted(), child_has_account.then_some(1));
                let restored = t.subst_fail(child).unwrap();
                assert_eq!(restored.reason, failure.reason);
                assert_eq!(offset(restored.entry.unwrap()), 0);
                assert_eq!(t.subst_rows(child)[0].found, Some(tu));
                assert_eq!(t.subst_rows(child)[0].naming_class, Some(tu));
                assert_eq!(t.subst_rows(child)[0].flags, REF_UNRESOLVED);
            } else {
                assert!(t.subst_delegation_key(edge).is_none());
                assert!(!t.is_delegation_linked(&consumer.ast, edge));
            }
            assert_eq!(
                t.unrecorded().iter().any(|gap| matches!(
                    gap,
                    Unrecorded::ModuleKeysLeftOut { keys: 1, rows: 1, .. }
                )),
                expected_left_out != 0
            );
        }
    }

    #[test]
    fn partial_satisfaction_identities_survive_ast_import() {
        use kiln_abi::Target;
        use kiln_ast::{Ast, types::TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("satisfaction.cppm", " ".into()).unwrap();
        let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let sema = || {
            let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
            let mut ast =
                Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
            ast.written_refs.set_on(true);
            ast.written_refs.set_keys_on(true);
            Sema::for_target(ast, &diag, target)
        };
        let mut producer = sema();
        let tu = producer.ast.tu;
        let kind = SubstKind::Satisfaction;
        let int = TemplateArg::ty(QualType::INT);
        let hole = TemplateArg::NULL;
        let partial = producer.ast.types.arg_list(&[int, hole, int]);
        let full = producer.ast.types.arg_list(&[int, int, int]);
        let delegation = SubstDelegation { kind, template: tu, args: partial, extra: 0 };
        let t = &mut producer.ast.written_refs;
        let root = [RootSlot::short_circuited(3), RootSlot::NOT_REACHED];
        assert!(
            t.commit_subst(kind, SubstOutcome::Unsatisfied, tu, partial, 0, &[], &root).is_some()
        );
        assert!(
            t.commit_subst_with_account(
                kind,
                SubstOutcome::Substituted,
                tu,
                full,
                0,
                &[],
                &[],
                SubstAccountCommit { delegations: &[delegation], ..SubstAccountCommit::default() }
            )
            .is_some()
        );

        let mut writer = Writer::new(&producer, main, false).unwrap();
        assert_eq!(writer.spec_arg_recs(partial), Err(super::super::spec::ARG));
        let mut refs = RefsRec::default();
        writer.ref_keys(&[], &mut RefMemos::default(), &mut refs);
        assert_eq!(refs.keys_left_out, [0, 0]);
        writer.img.refs = Refs::Table(Box::new(refs));
        (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();

        let mut consumer = sema();
        consumer.load_module_image(
            "satisfaction.pcm",
            &encode(&writer.img),
            &[main],
            sm.loc(main, 0),
            false,
        );
        assert_eq!(diag.error_count(), 0);
        let tu = consumer.ast.tu;
        let partial = consumer.ast.types.arg_list(&[int, hole, int]);
        let full = consumer.ast.types.arg_list(&[int, int, int]);
        let t = &consumer.ast.written_refs;
        assert_eq!(t.subst_key_len(), 2);
        let partial_id = t.subst_key_of(kind, tu, partial, 0).unwrap();
        let full_id = t.subst_key_of(kind, tu, full, 0).unwrap();
        assert_ne!(partial_id, full_id);
        assert_eq!(t.subst_root(partial_id), &root);
        assert_eq!(
            t.subst_delegations(full_id),
            &[SubstDelegation { args: partial, ..delegation }]
        );
        assert_eq!(t.subst_delegation_key(t.subst_delegations(full_id)[0]), Some(partial_id));
    }

    #[test]
    fn nttp_type_keys_and_delegations_round_trip() {
        use kiln_abi::Target;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            FailReason, RootSlot, SubstAccountCommit, SubstDelegation, SubstFail, SubstKind,
            SubstOutcome,
        };
        use kiln_ast::{Ast, types::TypeContext};
        use kiln_diag::{DiagEngine, DiagId, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("nttp_type.cppm", " ".into()).unwrap();
        let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let sema = || {
            let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
            let mut ast =
                Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
            ast.written_refs.set_on(true);
            ast.written_refs.set_keys_on(true);
            Sema::for_target(ast, &diag, target)
        };
        let mut producer = sema();
        let tu = producer.ast.tu;
        let kind = SubstKind::NttpType;
        let int = TemplateArg::ty(QualType::INT);
        let hole = TemplateArg::NULL;
        let holed = producer.ast.types.arg_list(&[int, hole]);
        let full = producer.ast.types.arg_list(&[int]);
        let extra = tu.raw();
        let deleg = SubstDelegation { kind, template: tu, args: holed, extra };
        let t = &mut producer.ast.written_refs;
        let root = [RootSlot::ty(QualType::INT)];
        assert!(
            t.commit_subst(kind, SubstOutcome::Substituted, tu, holed, extra, &[], &root).is_some()
        );
        assert!(
            t.commit_subst_with_account(
                kind,
                SubstOutcome::Failed,
                tu,
                full,
                extra,
                &[],
                &[],
                SubstAccountCommit {
                    delegations: &[deleg],
                    failure: Some(SubstFail {
                        entry: None,
                        child: 0,
                        reason: FailReason::diagnostic(DiagId::sema_undeclared_var_use),
                    }),
                    ..SubstAccountCommit::default()
                },
            )
            .is_some()
        );

        let mut writer = Writer::new(&producer, main, false).unwrap();
        let mut refs = RefsRec::default();
        writer.ref_keys(&[], &mut RefMemos::default(), &mut refs);
        assert_eq!(refs.keys_left_out, [0, 0]);
        writer.img.refs = Refs::Table(Box::new(refs));
        (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();

        let bytes = encode(&writer.img);
        let mut consumer = sema();
        consumer.load_module_image("nttp_type.pcm", &bytes, &[main], sm.loc(main, 0), false);
        assert_eq!(diag.error_count(), 0);
        let tu = consumer.ast.tu;
        let holed = consumer.ast.types.arg_list(&[int, hole]);
        let full = consumer.ast.types.arg_list(&[int]);
        let t = &consumer.ast.written_refs;
        assert_eq!(t.subst_key_len(), 2);
        let holed_id = t.subst_key_of(kind, tu, holed, tu.raw()).unwrap();
        let full_id = t.subst_key_of(kind, tu, full, tu.raw()).unwrap();
        assert_eq!(t.subst_key(holed_id).outcome, SubstOutcome::Substituted);
        assert_eq!(t.subst_key(full_id).outcome, SubstOutcome::Failed);
        assert_eq!(t.subst_root(holed_id), &root);
        assert_eq!(t.subst_delegation_key(t.subst_delegations(full_id)[0]), Some(holed_id));
    }

    /// spec/ast.md §18.14.13: a key's spelling record survives the image
    /// with a pack among its sugared arguments (a `decltype` element, kept
    /// as written) and a root type as built, and the importer classifies
    /// the pack's elements as written.
    #[test]
    fn key_spellings_with_packs_round_trip() {
        use kiln_abi::Target;
        use kiln_ast::types::{ArgView, TemplateArg, TypeView};
        use kiln_ast::written_refs::{
            KeySpelling, RootSlot, Spelling, SpellingForm, SpellingRest, SpellingSite, SubstKind,
            SubstOutcome,
        };
        use kiln_ast::{Ast, types::TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("spelling.cppm", "  true  ".into()).unwrap();
        let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let sema = || {
            let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
            let mut ast =
                Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
            ast.written_refs.set_on(true);
            ast.written_refs.set_keys_on(true);
            Sema::for_target(ast, &diag, target)
        };
        let mut producer = sema();
        let tu = producer.ast.tu;
        let kind = SubstKind::Alias;
        let e = producer.builder().bool_literal(QualType::BOOL, true, sm.loc(main, 2));
        let dt = producer.ast.types.decltype_type(e, QualType::BOOL, None);
        let int = TemplateArg::ty(QualType::INT);
        let canon_pack = producer.ast.types.arg_list(&[TemplateArg::ty(QualType::BOOL), int]);
        let canon = producer.ast.types.arg_list(&[int, TemplateArg::pack(canon_pack)]);
        let sugar_pack = producer.ast.types.arg_list(&[TemplateArg::ty(dt), int]);
        let sugared = producer.ast.types.arg_list(&[int, TemplateArg::pack(sugar_pack)]);
        let built = producer.ast.types.pointer_to(dt);
        let root = [RootSlot::ty(producer.ast.types.pointer_to(QualType::BOOL))];
        let one = producer.ast.types.arg_list(&[int]);
        let t = &mut producer.ast.written_refs;
        // A key the next key's run committed, whose record a later run
        // found order-dependent.
        let d = t.commit_subst(kind, SubstOutcome::Substituted, tu, one, 0, &[], &root).unwrap();
        let inner = KeySpelling {
            args: one,
            written: 1,
            rest: SpellingRest::Default,
            formed: true,
            root: None,
            run_start: 0,
            order_dependent: true,
        };
        t.set_subst_spelling(d, inner);
        let id = t.commit_subst(kind, SubstOutcome::Substituted, tu, canon, 0, &[], &root).unwrap();
        let spelling = KeySpelling {
            args: sugared,
            written: 2,
            rest: SpellingRest::Default,
            formed: false,
            root: Some(built),
            run_start: 0,
            order_dependent: false,
        };
        t.set_subst_spelling(id, spelling);

        let mut writer = Writer::new(&producer, main, false).unwrap();
        let mut refs = RefsRec::default();
        writer.ref_keys(&[], &mut RefMemos::default(), &mut refs);
        assert_eq!(refs.keys_left_out, [0, 0]);
        let sp = refs.keys[1].spelling.as_ref().expect("the pack's spelling is carried");
        assert!(matches!(sp.args.as_slice(), [ArgRec::Type(_), ArgRec::Pack(2), _, _]));
        assert_eq!((sp.run_start, sp.order_dependent), (0, false));
        writer.img.refs = Refs::Table(Box::new(refs));
        (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();

        let bytes = encode(&writer.img);
        let mut consumer = sema();
        consumer.load_module_image("spelling.pcm", &bytes, &[main], sm.loc(main, 0), false);
        assert_eq!(diag.error_count(), 0);
        let types = &consumer.ast.types;
        let t = &consumer.ast.written_refs;
        assert_eq!(t.subst_key_len(), 2);
        let (d, _) = t.subst_keys().next().unwrap();
        let (id, _) = t.subst_keys().nth(1).unwrap();
        let inner = *t.subst_spelling(d).expect("the inner key's spelling");
        assert_eq!((inner.formed, inner.order_dependent, inner.run_start), (true, true, 0));
        let sp = *t.subst_spelling(id).expect("the importer rebuilds the spelling");
        assert_eq!((sp.written, sp.rest, sp.formed), (2, SpellingRest::Default, false));
        // The run that made the inner key's record is the outer key's.
        assert_eq!((sp.run_start, sp.order_dependent), (d.index() as u32, false));
        let [_, pack] = types.args(sp.args) else { panic!("two arguments") };
        let ArgView::Pack(elems) = pack.view() else { panic!("a pack") };
        let ArgView::Type(first) = types.args(elems)[0].view() else { panic!("a type") };
        assert!(matches!(types.view(first.ty()), TypeView::Decltype { .. }));
        let root = sp.root.expect("the root as built");
        assert!(matches!(types.view(root.ty()), TypeView::Pointer(_)));
        assert_eq!(Some(types.canonical(root)), t.subst_root(id)[0].as_type());
        let items = t.subst_spellings(&consumer.ast, id);
        let site = SpellingSite::Arg { index: 1, elem: Some(0) };
        assert!(
            items.contains(&(site, Spelling::Written(SpellingForm::Arg(TemplateArg::ty(first))))),
            "{items:?}"
        );
    }

    #[test]
    fn satisfaction_hole_tag_is_reserved_to_its_argument_lists() {
        let bytes = [1, 0, 0, 0, 6, 0, 0, 0, 0];
        assert_eq!(Rd(&bytes).args_with_holes(true), Ok(vec![ArgRec::Hole]));
        assert!(Rd(&bytes).args().is_err());
        let mut malformed = bytes;
        malformed[5] = 1;
        assert!(Rd(&malformed).args_with_holes(true).is_err());
    }

    #[test]
    fn declared_links_round_trip_and_validate() {
        let mut img = with_table();
        let t = table(&mut img);
        t.entries[3].role = RefRole::Redecl as u8;
        t.declared = vec![[3, 1]];
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        for rows in [vec![[3, 1], [3, 1]], vec![[4, 1]], vec![[3, LEX_TU]], vec![[0, 1]]] {
            table(&mut img).declared = rows;
            let bytes = encode(&img);
            assert!(decode(&bytes).is_err());
            assert!(decode_with(&bytes, false).is_ok());
        }
    }

    #[test]
    fn formed_records_round_trip_and_validate() {
        let mut img = with_table();
        // Entry 0 is an `Nns` row, entry 3 a `Type` row, entry 1 an `Expr` row.
        table(&mut img).formed = vec![(0, FORMED_CLASS, 1), (3, FORMED_FAILED, NONE)];
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        let bad: [Vec<(u32, u8, u32)>; 7] = [
            vec![(3, FORMED_DEPENDENT, NONE), (0, FORMED_CLASS, 1)],
            vec![(0, FORMED_CLASS, 1), (0, FORMED_CLASS, 1)],
            vec![(0, FORMED_CLASS, LEX_TU)],
            vec![(0, FORMED_NO_CLASS, 1)],
            vec![(0, 9, NONE)],
            vec![(1, FORMED_DEPENDENT, NONE)],
            vec![(4, FORMED_DEPENDENT, NONE)],
        ];
        for rows in bad {
            table(&mut img).formed = rows;
            let bytes = encode(&img);
            assert!(decode(&bytes).is_err());
            assert!(decode_with(&bytes, false).is_ok());
        }
    }

    /// WP-5770: object-class lookup sites round-trip, and one that no
    /// recorder makes is refused.
    #[test]
    fn object_lookups_round_trip_and_validate() {
        type Corrupt = (&'static str, fn(&mut RefsRec));
        let mut img = with_ref_paths();
        let t = table(&mut img);
        for e in [0, 3] {
            t.entries[e].role = RefRole::Nns as u8;
            t.entries[e].words[5] = NONE;
        }
        t.entries[3].words[5] = Q_GLOBAL;
        let rows = vec![
            (1, 1, 1, 2),
            (1, 1, NONE, 0),
            (1, NONE, NONE, 0),
            (1, 1, NONE, 4),
            (1, NONE, 1, 2 | CLASS_NOT_CARRIED),
        ];
        t.object_sites = vec![
            ObjectSiteRec {
                site: 1,
                base: 1,
                replaceable: true,
                form: 2,
                rows,
                ..Default::default()
            },
            ObjectSiteRec {
                entry: 3,
                form: 3,
                gaps: 9,
                rows: vec![(1, 1, NONE, 5)],
                ..Default::default()
            },
        ];
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        let corrupt: [Corrupt; 18] = [
            ("unsorted", |t| t.object_sites.swap(0, 1)),
            ("twice", |t| t.object_sites[1].entry = 0),
            ("past the entries", |t| t.object_sites[1].entry = 4),
            ("no qualifier component", |t| t.entries[0].role = RefRole::Expr as u8),
            ("rooted", |t| t.entries[0].words[5] = Q_GLOBAL),
            ("unknown site", |t| t.object_sites[0].site = 3),
            ("unknown answer", |t| t.object_sites[0].base = 3),
            ("unknown form", |t| t.object_sites[0].form = 4),
            ("unknown gap", |t| t.object_sites[0].gaps = 16),
            ("unknown outcome", |t| t.object_sites[0].rows[0].3 = 6),
            ("no entity", |t| t.object_sites[0].rows[0].2 = NONE),
            ("entity of nothing", |t| t.object_sites[0].rows[1].2 = 1),
            ("repeated row", |t| t.object_sites[0].rows[1] = (1, NONE, NONE, 0)),
            ("ambiguous in no class", |t| t.object_sites[0].rows[3].1 = NONE),
            ("a rooted form without the `::`", |t| t.entries[3].words[5] = NONE),
            ("a name behind the `::`", |t| t.object_sites[1].form = 0),
            ("looked up behind the `::`", |t| t.object_sites[0].rows[1].3 = 5),
            ("a class not carried", |t| t.object_sites[0].rows[4].1 = 1),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(table(&mut bad));
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "{what}");
            assert!(decode_with(&bytes, false).is_ok(), "{what}: skipped when recording off");
        }
    }

    /// WP-5764: definition-only routes keep their own steps and are refused
    /// beside routes, with an unknown site form, answer or flag, and when an
    /// incomplete record lists routes.
    #[test]
    fn def_only_routes_round_trip_and_validate() {
        type Corrupt = (&'static str, fn(&mut RefsRec));
        let mut img = with_ref_paths();
        let dir = img.decls.len() as u32 - 1;
        let t = table(&mut img);
        assert_eq!(t.entries[0].words[8], NONE);
        let route = (1, LEX_TU, vec![QualStepRec::Udir(dir)]);
        t.def_only = vec![
            DefOnlyRec { entry: 0, site: 2, base: 1, flags: ROUTES_COMPLETE, routes: vec![route] },
            DefOnlyRec { entry: 3, site: 0, base: 0, flags: 0, routes: Vec::new() },
        ];
        t.entries[3].words[8] = NONE;
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        table(&mut img).def_only[0].flags |= ROUTES_AMBIGUOUS;
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        let corrupt: [Corrupt; 12] = [
            ("unsorted", |t| t.def_only.swap(0, 1)),
            ("twice", |t| t.def_only[1].entry = 0),
            ("past the entries", |t| t.def_only[1].entry = 4),
            ("beside routes", |t| t.entries[0].words[8] = 0),
            ("unknown site form", |t| t.def_only[0].site = 3),
            ("unknown dependent-base answer", |t| t.def_only[1].base = 3),
            ("unknown flag", |t| t.def_only[0].flags |= 4),
            ("incomplete with routes", |t| t.def_only[0].flags = 0),
            ("incomplete and ambiguous", |t| t.def_only[1].flags = ROUTES_AMBIGUOUS),
            ("found past the records", |t| t.def_only[0].routes[0].0 = 1000),
            ("non-directive step", |t| t.def_only[0].routes[0].2[0] = QualStepRec::Udir(0)),
            ("repeated step", |t| {
                let step = t.def_only[0].routes[0].2[0];
                t.def_only[0].routes[0].2.push(step);
            }),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(table(&mut bad));
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "{what}");
            assert!(decode_with(&bytes, false).is_ok(), "{what}: skipped when recording off");
        }
    }

    /// WP-5770: a row whose class the image does not carry is not one of an
    /// object without a class. No program is known that has one, so the
    /// writer and the importer are called directly.
    #[test]
    fn object_site_classes_survive_writer_and_importer() {
        use kiln_ast::Ast;
        use kiln_ast::types::{TagKeyword, TargetTypes, TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("m.cppm", "struct L;".to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let target = TargetTypes::default();
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(target.clone()));
        let mut s = Sema::new(ast, &engine, target);
        let tu = s.ast.tu;
        s.ast.written_refs.set_on(true);
        let (name, at) = (s.ast.symbols().intern("L"), sm.loc(main, 7));
        let class = s.act_on_tag(
            TagKeyword::Struct,
            Some((name, at)),
            None,
            crate::decl::TagUse::Declaration,
            0,
            None,
            at,
        );
        let entry = WrittenRef {
            range: Span::new(Loc::INVALID, Loc::INVALID),
            entity: None,
            found: None,
            enclosing: None,
            role: RefRole::Nns,
            flags: 0,
            extra_flags: 0,
            how: RefLookup::default(),
            qualifier: RefQualifier::NONE,
        };
        let object = DefOnlyObject {
            site: DefOnlySite::TemplatedClass,
            dependent_base: DependentBaseAnswer::No,
        };
        for (class, carried, want) in [
            (ObjectClass::Known(class), true, ObjectClass::Known(class)),
            (ObjectClass::Known(class), false, ObjectClass::NotCarried),
            (ObjectClass::NotCarried, true, ObjectClass::NotCarried),
            (ObjectClass::NoClass, true, ObjectClass::NoClass),
        ] {
            let [from, to] = [(); 2].map(|()| s.ast.written_refs.push(entry).unwrap());
            let outcome = ObjectLookupOutcome::NotFound;
            let row = ObjectLookup { spec: tu, class, outcome, entity: None };
            let site = ObjectSite::new(object, false, ObjectSiteForm::Name);
            s.ast.written_refs.note_object_site(from, site);
            s.ast.written_refs.note_object_lookup(from, row);
            let Ok(mut writer) = Writer::new(&s, main, false) else { panic!("no writer") };
            let known = match class {
                ObjectClass::Known(class) => Some(class),
                _ => None,
            };
            writer.recs.extend(known.filter(|_| carried).map(|class| (class, 0)));
            let mut map = vec![NONE; to.index() + 1];
            map[from.index()] = 0;
            let mut t = RefsRec::default();
            writer.ref_object_sites(&map, &mut t);
            s.image_object_sites(&t, &[to], &|w| match w {
                LEX_TU => Some(tu),
                0 => known,
                _ => None,
            });
            let [made, read] = [from, to].map(|id| s.ast.written_refs.object_site(id).unwrap());
            assert_eq!(read.rows(), [ObjectLookup { class: want, ..row }], "{class:?} {carried}");
            assert_eq!(read.gaps(), made.gaps());
        }
    }

    /// WP-5764: the writer and the importer keep `complete` and `ambiguous`.
    /// No module file is written for the ill-formed unit an ambiguous record
    /// needs, so the two are called directly.
    #[test]
    fn def_only_flags_survive_writer_and_importer() {
        use kiln_ast::Ast;
        use kiln_ast::types::{TargetTypes, TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("m.cppm", String::new()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let target = TargetTypes::default();
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(target.clone()));
        let mut s = Sema::new(ast, &engine, target);
        let tu = s.ast.tu;
        s.ast.written_refs.set_on(true);
        let entry = WrittenRef {
            range: Span::new(Loc::INVALID, Loc::INVALID),
            entity: None,
            found: None,
            enclosing: None,
            role: RefRole::Nns,
            flags: 0,
            extra_flags: 0,
            how: RefLookup::default(),
            qualifier: RefQualifier::NONE,
        };
        let id = s.ast.written_refs.push(entry).unwrap();
        for (complete, ambiguous) in [(true, true), (true, false), (false, false)] {
            let route = DefOnlyRoute { found: tu, scope: tu, steps: Box::default() };
            let set = DefOnlyRoutes {
                site: DefOnlySite::TemplatedClass,
                object_dependent_base: DependentBaseAnswer::No,
                complete,
                ambiguous,
                routes: if complete { [route].into() } else { Box::default() },
            };
            let Ok(writer) = Writer::new(&s, main, false) else { panic!("no writer") };
            let rec = writer.ref_def_only(0, &set);
            let t = RefsRec { def_only: vec![rec], ..RefsRec::default() };
            s.image_def_only(&t, &[id], &|w| (w == LEX_TU).then_some(tu));
            assert_eq!(s.ast.written_refs.def_only_routes(id), Some(&set));
        }
    }

    #[test]
    fn reflect_operands_round_trip_and_validate() {
        let mut img = with_table();
        let t = table(&mut img);
        t.entries[1].role = RefRole::Nns as u8;
        t.entries[2].role = RefRole::Type as u8;
        t.entries[3].role = RefRole::Member as u8;
        t.reflect_operands = vec![1, 2];
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        for (why, marks) in [
            ("out of order", vec![2, 1]),
            ("twice", vec![1, 1]),
            ("out of range", vec![1, 4]),
            ("role", vec![3]),
        ] {
            let mut bad = img.clone();
            table(&mut bad).reflect_operands = marks;
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "expected BMI rejection for: {why}");
            assert!(decode_with(&bytes, false).is_ok());
        }
    }

    #[test]
    fn dtor_companions_round_trip_and_validate() {
        type Corrupt = fn(&mut RefsRec);
        let mut img = with_table();
        let t = table(&mut img);
        t.entries[1].role = RefRole::Member as u8;
        t.entries[2].role = RefRole::Type as u8;
        t.entries[3].role = RefRole::Type as u8;
        t.leads = vec![
            [1, NONE, 4, NONE, NONE, NONE, NONE, NONE, NONE],
            [2, NONE, 4, NONE, NONE, NONE, NONE, NONE, NONE],
            [3, NONE, 4, NONE, NONE, NONE, NONE, NONE, NONE],
        ];
        t.dtor_companions = vec![[2, 1]];
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));

        let bad_cases: &[(&str, Corrupt)] = &[
            ("duplicate companion", |t| t.dtor_companions = vec![[2, 1], [2, 1]]),
            ("duplicate primary", |t| t.dtor_companions = vec![[2, 1], [3, 1]]),
            ("primary >= companion", |t| t.dtor_companions = vec![[1, 2]]),
            ("companion out of range", |t| t.dtor_companions = vec![[4, 1]]),
            ("wrong companion role", |t| {
                t.entries[2].role = RefRole::Member as u8;
            }),
            ("wrong primary role", |t| {
                t.entries[1].role = RefRole::Type as u8;
            }),
            ("missing tilde on companion", |t| {
                t.leads[1][2] = NONE;
            }),
            ("missing tilde on primary", |t| {
                t.leads[0][2] = NONE;
            }),
        ];
        for &(why, corrupt) in bad_cases {
            let mut bad = img.clone();
            corrupt(table(&mut bad));
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "expected BMI rejection for: {why}");
            assert!(decode_with(&bytes, false).is_ok());
        }
    }

    #[test]
    fn elaborated_tags_round_trip_and_validate() {
        let mut img = with_table();
        let t = table(&mut img);
        t.entries[1].role = RefRole::Type as u8;
        t.entries[2].role = RefRole::Type as u8;
        assert_eq!(t.entries[1].words[8], 0, "an entry with a route set");
        t.elaborated_tags = vec![2, 3];
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));

        for (why, tags) in [
            ("out of order", vec![3, 2]),
            ("noted twice", vec![2, 2]),
            ("out of range", vec![2, 4]),
            ("another role", vec![0, 2]),
            ("a route set", vec![1, 2]),
        ] {
            let mut bad = img.clone();
            table(&mut bad).elaborated_tags = tags;
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "expected BMI rejection for: {why}");
            assert!(decode_with(&bytes, false).is_ok());
        }
    }

    #[test]
    fn pseudo_dtors_round_trip_and_validate() {
        type Corrupt = fn(&mut RefsRec);
        let mut img = with_table();
        // `p->S::~Q()`, with `p` the sample's parameter.
        let kind = super::super::body::EXPR_KINDS
            .iter()
            .position(|&k| k == ExprKind::CXXPseudoDestructorExpr)
            .unwrap() as u8;
        let p = 1;
        let void = QRef { ty: BuiltinType::Void as u32, quals: 0 };
        let mut dtor = img.bodies.exprs[p as usize].clone();
        dtor.kind = kind;
        dtor.cold = 0;
        dtor.bits = 0;
        dtor.ty = void;
        dtor.words = vec![p, BuiltinType::Int as u32, 0];
        // The two below the bodies' own: no body names them.
        let first = img.bodies.exprs.len() as u32;
        img.bodies.exprs.extend([dtor.clone(), dtor]);
        let t = table(&mut img);
        t.entries[1].role = RefRole::Template as u8;
        t.entries[2].role = RefRole::Type as u8;
        t.leads = vec![[2, NONE, 4, NONE, NONE, NONE, NONE, NONE, NONE]];
        t.pseudo_dtors = vec![[first, 1, 2], [first + 1, Q_SPEC, NONE]];
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));

        let bad_cases: &[(&str, Corrupt)] = &[
            ("an expression twice", |t| t.pseudo_dtors[1][0] = t.pseudo_dtors[0][0]),
            ("out of order", |t| t.pseudo_dtors.swap(0, 1)),
            ("another expression", |t| t.pseudo_dtors[0][0] = 1),
            ("an expression out of range", |t| t.pseudo_dtors[1][0] += 1),
            ("a component out of range", |t| t.pseudo_dtors[0][1] = 4),
            ("no component", |t| t.pseudo_dtors[0][1] = NONE),
            ("a `::` before the `~`", |t| t.pseudo_dtors[0][1] = Q_GLOBAL),
            ("a name out of range", |t| t.pseudo_dtors[0][2] = 4),
            ("a name before its component", |t| t.pseudo_dtors[0][1] = 3),
            ("a component of another role", |t| t.entries[1].role = RefRole::Expr as u8),
            ("a name of another role", |t| t.entries[2].role = RefRole::Nns as u8),
            ("a name without its `~`", |t| t.leads[0][2] = NONE),
        ];
        for &(why, corrupt) in bad_cases {
            let mut bad = img.clone();
            corrupt(table(&mut bad));
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "expected BMI rejection for: {why}");
            assert!(decode_with(&bytes, false).is_ok(), "{why}");
        }
    }

    fn with_ref_paths() -> Image {
        use super::super::{DeclRec, Payload};

        let mut img = with_table();
        let first = img.decls.len() as u32;
        img.decls.extend([350, 360].map(|loc| DeclRec {
            flags: 0,
            owner: 1,
            access: 0,
            name: NONE,
            ctx: NONE,
            lexical: NONE,
            loc,
            prev: NONE,
            payload: Payload::UsingDir { ns: 0 },
        }));
        let t = table(&mut img);
        let chain = t.route_chains.len() as u32;
        t.route_chains.push(vec![first, first + 1]);
        t.ref_paths = vec![(0, UdirPathRec::Chain(chain)), (1, UdirPathRec::FailClosed)];
        t.pattern_paths =
            vec![(1, 7, UdirPathRec::Chain(chain)), (1, PARAM, UdirPathRec::One(first))];
        img
    }

    #[test]
    fn independent_directive_paths_round_trip_and_validate() {
        type Corrupt = (&'static str, fn(&mut RefsRec));
        let img = with_ref_paths();
        assert_eq!(decode(&encode(&img)), Ok(img));
        let corrupt: [Corrupt; 8] = [
            ("entry out of bounds", |t| t.ref_paths[0].0 = 999_999),
            ("duplicate entry", |t| t.ref_paths.push(t.ref_paths[1])),
            ("duplicate candidate", |t| t.pattern_paths.push(t.pattern_paths[1])),
            ("non-directive single hop", |t| t.ref_paths[0].1 = UdirPathRec::One(LEX_TU)),
            ("missing chain", |t| t.ref_paths[0].1 = UdirPathRec::Chain(999_999)),
            ("non-directive chain item", |t| t.route_chains.last_mut().unwrap()[1] = 0),
            ("repeated chain item", |t| {
                let chain = t.route_chains.last_mut().unwrap();
                chain[1] = chain[0];
            }),
            ("shortened chain", |t| {
                t.route_chains.last_mut().unwrap().pop();
            }),
        ];
        for (what, mutate) in corrupt {
            let mut bad = with_ref_paths();
            mutate(table(&mut bad));
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "{what}");
            assert!(decode_with(&bytes, false).is_ok(), "{what}: skipped when recording off");
        }
    }

    #[test]
    fn namespace_lookup_paths_round_trip_and_validate() {
        type Corrupt = (&'static str, fn(&mut RefsRec));
        let mut img = with_ref_paths();
        let dir = img.decls.len() as u32 - 1;
        let t = table(&mut img);
        t.route_qual_paths.push(vec![QualStepRec::Udir(dir)]);
        t.route_sets[0].routes.push(RouteImgRec { tag: 4, found: 1, a: 0, b: NONE, path: 0 });
        t.route_sets[0].routes[0].path = 0;
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));

        let corrupt: [Corrupt; 9] = [
            ("path index out of range", |t| t.route_sets[0].routes[0].path = 1),
            ("path on ADL", |t| t.route_sets[0].routes[1].path = 0),
            ("qualified with old directive", |t| t.route_sets[0].routes[3].b = 0),
            ("qualified non-namespace start", |t| t.route_sets[0].routes[3].a = 1),
            ("empty interned path", |t| t.route_qual_paths[0].clear()),
            ("repeated step", |t| {
                let step = t.route_qual_paths[0][0];
                t.route_qual_paths[0].push(step);
            }),
            ("non-directive step", |t| t.route_qual_paths[0][0] = QualStepRec::Udir(0)),
            ("non-inline namespace step", |t| t.route_qual_paths[0][0] = QualStepRec::Inline(0)),
            ("non-anonymous record step", |t| {
                t.route_qual_paths[0][0] = QualStepRec::AnonRecord(0);
            }),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(table(&mut bad));
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "{what}");
            assert!(decode_with(&bytes, false).is_ok(), "{what}: skipped when recording off");
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "table of 65 corruption cases")]
    fn written_refs_section_is_validated() {
        type Corrupt = (&'static str, fn(&mut RefsRec));
        let corrupt: &[Corrupt] = &[
            ("qualifier after its entry", |t| t.entries[0].words[5] = 0),
            ("unknown role", |t| t.entries[0].role = 99),
            ("unknown lookup", |t| t.entries[1].how = 99),
            ("entity past the records", |t| t.entries[0].words[2] = 1000),
            ("parameter past the parameters", |t| t.entries[1].words[2] = PARAM | 0x3e8),
            ("set past the sets", |t| t.entries[1].words[7] = 1),
            ("route set past route sets", |t| t.entries[1].words[8] = 1),
            ("set counts past its list", |t| t.sets[0].ns = 2),
            ("set bringer ends empty span", |t| t.sets[0].bringer_ends = vec![0]),
            ("set bringer past records", |t| t.sets[0].bringers[0] = 1000),
            ("unsearched place without the mark", |t| t.sets[0].unsearched = vec![0]),
            ("unsearched place past records", |t| {
                t.found_sets[1].flags |= FOUND_INCOMPLETE_UNSEARCHED;
                t.sets[0].unsearched = vec![1000];
            }),
            ("route set unknown flag", |t| t.route_sets[0].flags = 0x80),
            ("route set bad name string", |t| t.route_sets[0].names[0] = (0, 9)),
            ("route set bad route tag", |t| t.route_sets[0].routes[0].tag = 9),
            ("route chain past the chains", |t| t.route_sets[0].routes[2].b = 1),
            ("route chain of one directive", |t| t.route_chains[0] = vec![1]),
            ("route chain past the records", |t| t.route_chains[0][1] = 1000),
            ("spec ord route past route sets", |t| t.spec_ord_routes[0][2] = 9),
            ("row of no entry", |t| t.specs[0].words[0] = 4),
            ("row of no specialization", |t| t.specs[0].words[1] = NONE),
            ("node past the expressions", |t| t.nodes[0] = NodeRec::Expr { entry: 1, expr: 9999 }),
            ("row directive past the records", |t| t.specs[0].words[5] = 1000),
            ("row naming class past the records", |t| t.specs[0].words[6] = 1000),
            ("directive of no entry", |t| t.udirs[0][0] = 4),
            ("operator node past the expressions", |t| {
                t.nodes[3] = NodeRec::Oper { entry: 1, expr: 9999, slot: 0, head: NONE }
            }),
            ("operator node slot past a fold's two", |t| {
                t.nodes[3] = NodeRec::Oper { entry: 1, expr: 0, slot: 2, head: NONE }
            }),
            ("using node past the records", |t| {
                t.nodes[2] = NodeRec::Decl { entry: 1, decl: 1000 }
            }),
            ("lead of no entry", |t| t.leads[1][0] = 4),
            ("a `::` on an entry without one", |t| t.leads[0][1] = 4),
            ("a specifier on an entry without one", |t| t.leads[0][3] = 4),
            ("a namespace off a specifier", |t| t.leads[0][8] = LEX_TU),
            ("a specifier target that is not a namespace", |t| t.leads[1][8] = 1),
            ("a namespace with no specifier token", |t| t.leads[1][3] = NONE),
            ("leads out of order", |t| {
                t.leads.insert(0, [1, NONE, 4, NONE, NONE, NONE, NONE, NONE, NONE]);
            }),
            ("a closing token on an entry that is no operator", |t| t.leads[0][4] = 4),
            ("a `<` without its `>`", |t| t.leads[0][5] = 4),
            ("found set of an unknown lookup", |t| t.found_sets[0].how = 99),
            ("found declaration past the records", |t| t.found_sets[0].decls[0][1] = 1000),
            ("found row of no set", |t| t.found_rows[0][1] = 2),
            ("candidates of no set", |t| t.sets[0].found = 2),
            ("argument-dependent candidates of another lookup", |t| t.sets[0].found = 0),
            ("ordinary candidates of argument-dependent lookup", |t| t.cand_rows[0][1] = 1),
            ("ordinary candidates of no set", |t| t.cand_rows[0][1] = 2),
            ("ordinary candidates of no entry", |t| t.cand_rows[1][0] = 1000),
            ("ordinary candidates out of order", |t| t.cand_rows.swap(0, 1)),
            ("candidates of no token-less selection", |t| t.token_less_cand_rows.push([1000, 0])),
            ("found rows out of order", |t| t.found_rows.insert(0, [1, 0])),
            ("a group of one", |t| t.groups[0].truncate(1)),
            ("group declaration past the records", |t| t.groups[0][1] = 1000),
            ("a shared entry without its group", |t| t.groups[0][0] = 1),
            // Substitution keys (spec/ast.md §18.14, WP-3540).
            ("unknown key kind", |t| t.keys[0].kind = 99),
            ("unknown key outcome", |t| t.keys[0].outcome = 99),
            ("unsatisfied outside a satisfaction key", |t| t.keys[0].outcome = 2),
            ("key template past the records", |t| t.keys[0].template = 1000),
            ("key argument of no type", |t| {
                t.keys[0].args[0] = ArgRec::Type(QRef { ty: 999_999, quals: 0 });
            }),
            ("key pack past its elements", |t| t.keys[1].args.truncate(2)),
            ("a hole on an alias key", |t| t.keys[0].args[0] = ArgRec::Hole),
            ("a hole inside a satisfaction key pack", |t| {
                t.keys[1].kind = SubstKind::Satisfaction as u8;
                t.keys[1].extra = 0;
                t.keys[1].args[1] = ArgRec::Hole;
            }),
            ("a hole in the deduced arguments", |t| {
                t.keys[2].deduced = Some(vec![ArgRec::Hole]);
            }),
            ("default-argument parameter past the records", |t| t.keys[1].extra = 1000),
            ("parameter on an alias key", |t| t.keys[0].extra = 1),
            ("deduced list on an alias key", |t| t.keys[0].deduced = Some(Vec::new())),
            ("key rows past the keyed rows", |t| t.keys[0].rows = 3),
            ("keyed row of no entry", |t| t.key_rows[0].words[0] = 4),
            ("keyed row of an entry that is not dependent", |t| t.key_rows[0].words[0] = 0),
            ("keyed row set past the sets", |t| t.key_rows[0].words[3] = 1),
            ("keyed row naming class past the records", |t| t.key_rows[0].words[5] = 1000),
            ("keyed row of an unknown lookup", |t| t.key_rows[1].how = 99),
            ("keys from a unit that did not record them", |t| t.keys_on = false),
            // Roots (spec/ast.md §18.14.10, WP-3541).
            ("a failed slot on a partial-match root", |t| {
                t.keys[2].root[1] = SlotRec::Failed;
            }),
            ("a partial-match argument slot after a parameter type slot", |t| {
                t.keys[2].root.swap(0, 1);
            }),
            ("a short-circuit lookup count on an alias key", |t| {
                t.keys[0].root[1] = SlotRec::NotReached(3);
            }),
            ("root type of no type", |t| {
                t.keys[0].root[0] = SlotRec::Type(QRef { ty: 999_999, quals: 0 });
            }),
            ("root expression past the sections", |t| t.keys[0].root[1] = SlotRec::Expr(0)),
            ("root argument of no type", |t| {
                t.keys[2].root[0] =
                    SlotRec::Args(vec![ArgRec::Type(QRef { ty: 999_999, quals: 0 })]);
            }),
            ("root expression argument past the sections", |t| {
                t.keys[2].root[0] = SlotRec::Args(vec![ArgRec::Expr(0, false)]);
            }),
            ("a hole in the root of a satisfaction key", |t| {
                t.keys[0].kind = SubstKind::Satisfaction as u8;
                t.keys[0].root[0] = SlotRec::Args(vec![ArgRec::Hole]);
            }),
            // Account, regions, outer_bound and delegations (WP-4245).
            ("delegation of unknown kind", |t| {
                t.keys[2].delegations[0].kind = 99;
            }),
            ("delegation template past records", |t| {
                t.keys[2].delegations[0].template = 1000;
            }),
            ("delegation extra on alias", |t| {
                t.keys[2].delegations[0].extra = 1;
            }),
            ("a hole in an alias delegation", |t| {
                t.keys[2].delegations[0].args[0] = ArgRec::Hole;
            }),
            ("a parameter on a satisfaction key with a hole", |t| {
                t.keys[0].kind = SubstKind::Satisfaction as u8;
                t.keys[0].args = vec![ArgRec::Hole];
                t.keys[0].extra = 1;
            }),
            ("a hole inside a satisfaction delegation pack", |t| {
                let d = &mut t.keys[2].delegations[0];
                d.kind = SubstKind::Satisfaction as u8;
                d.args = vec![ArgRec::Pack(1), ArgRec::Hole];
            }),
            ("not_reached entry out of range", |t| {
                t.keys[2].not_reached[0] = 99;
            }),
            ("region span part invalid", |t| {
                t.key_regions[0].spans[0].part = 99;
            }),
            ("region span hi out of range", |t| {
                t.key_regions[0].spans[0].hi = 99;
            }),
            ("region span lo >= hi", |t| {
                t.key_regions[0].spans[0].lo = 2;
            }),
            ("outer_bound entry out of range", |t| {
                t.key_outer_bounds[0].entries[0][0] = 99;
            }),
            ("outer_bound spec past records", |t| {
                t.key_outer_bounds[0].entries[0][1] = 1000;
            }),
            ("outer_bound empty entries", |t| {
                t.key_outer_bounds[0].entries.clear();
            }),
            // Function-prototype parameter owners (WP-4702).
            ("proto_param ctx past records", |t| t.proto_params[0].ctx = 1000),
            ("proto_param ctx is PARAM", |t| t.proto_params[0].ctx = PARAM),
            ("proto_param ctx is PROTO_PARAM", |t| t.proto_params[0].ctx = PROTO_PARAM),
            ("proto_param owner past records", |t| t.proto_params[0].owner = 1000),
            ("proto_param owner is LEX_TU", |t| t.proto_params[0].owner = LEX_TU),
            ("proto_param owner is Namespace", |t| t.proto_params[0].owner = 0),
            ("proto_param owner is Export", |t| t.proto_params[0].owner = 1),
            ("proto_param owner is PARAM", |t| t.proto_params[0].owner = PARAM),
            ("proto_param owner is PROTO_PARAM", |t| t.proto_params[0].owner = PROTO_PARAM),
            ("proto_param name past route strings", |t| t.proto_params[0].name = 9),
            ("proto_param type out of range", |t| {
                t.proto_params[0].ty = QRef { ty: 999_999, quals: 0 };
            }),
            ("entry enclosing PROTO_PARAM past proto_params", |t| {
                t.entries[0].words[4] = PROTO_PARAM | 1;
            }),
            ("entry enclosing with both PARAM and PROTO_PARAM bits", |t| {
                t.entries[0].words[4] = PARAM | PROTO_PARAM;
            }),
        ];
        for (what, f) in corrupt {
            let mut img = with_table();
            f(table(&mut img));
            assert!(decode(&encode(&img)).is_err(), "{what}");
            // Skipped, the section is not looked at.
            assert!(decode_with(&encode(&img), false).is_ok(), "{what}");
        }
        // A unit without keys: nothing of them but the counts.
        let mut img = with_table();
        let t = table(&mut img);
        (t.keys_on, t.keys_left_out) = (false, [0, 0]);
        t.keys.clear();
        t.key_rows.clear();
        t.key_regions.clear();
        t.key_outer_bounds.clear();
        let off = encode(&img);
        assert_eq!(decode(&off).as_ref(), Ok(&img));
        assert!(off.len() < encode(&with_table()).len());
        // An unknown root slot tag. A not-reached slot and an expression
        // slot have the same width and can differ in only the tag byte.
        let mut expr_slot = with_table();
        table(&mut expr_slot).keys[0].root[1] = SlotRec::Expr(0);
        let (mut bytes, other) = (encode(&with_table()), encode(&expr_slot));
        assert_eq!(bytes.len(), other.len());
        let at: Vec<usize> = (0..bytes.len()).filter(|&i| bytes[i] != other[i]).collect();
        assert_eq!((at.len(), bytes[at[0]], other[at[0]]), (1, 0, 2));
        bytes[at[0]] = 9;
        assert!(decode(&bytes).is_err());
        assert!(decode_with(&bytes, false).is_ok());
        // A section whose length runs past the image.
        let mut bytes = encode(&with_table());
        bytes.truncate(bytes.len() - 1);
        assert!(decode_with(&bytes, false).is_err());
    }

    /// A dependent template name's node (WP-3919) names its carrier type
    /// `nns::template name<>`: another type, or none, is an error.
    #[test]
    fn template_name_nodes_are_validated() {
        for ty in [BuiltinType::Int as u32, 999_999] {
            let mut img = with_table();
            table(&mut img).nodes[1] = NodeRec::Template { entry: 0, ty, loc: 5 };
            assert!(decode(&encode(&img)).is_err(), "{ty}");
            assert!(decode_with(&encode(&img), false).is_ok(), "{ty}");
        }
    }

    #[test]
    fn token_less_round_trip_and_validation() {
        type Mutator = fn(&mut TokenLessRec);
        let mut img = sample();
        img.refs = Refs::Table(Box::new(RefsRec {
            sets: vec![AdlSetRec {
                ns: 1,
                cls: 0,
                list: vec![LEX_TU],
                bringer_ends: Vec::new(),
                bringers: Vec::new(),
                found: NONE,
                unsearched: Vec::new(),
            }],
            found_sets: vec![FoundRec { how: 1, flags: 0, decls: vec![[1, 1]] }],
            token_less_cand_rows: vec![[0, 0]],
            token_less: vec![
                TokenLessRec {
                    cause_kind: 3,
                    words: [0, 0, NONE, 1, NONE, NONE, 0, 2, NONE, 0],
                    role: TokenLessRole::Get as u8,
                    how: RefLookup::Adl as u8,
                    flags: 0,
                },
                TokenLessRec {
                    cause_kind: 0,
                    words: [NONE, 0, NONE, NONE, NONE, NONE, NONE, 0, NONE, LEX_TU],
                    role: TokenLessRole::BuiltinConversion as u8,
                    how: RefLookup::Builtin as u8,
                    flags: 0,
                },
            ],
            ..RefsRec::default()
        }));
        let bytes = encode(&img);
        assert_eq!(decode(&bytes).as_ref(), Ok(&img));
        assert!(decode_with(&bytes, false).is_ok());

        // Validation catches bad cause_kind, bad expr/stmt/decl cause, bad role, bad adl.
        let bad_cases: [(&str, Mutator); 7] = [
            ("unknown cause kind", |r| r.cause_kind = 9),
            ("none cause with non-NONE word", |r| {
                r.cause_kind = 0;
                r.words[0] = 0;
            }),
            ("expr cause past bodies", |r| {
                r.cause_kind = 1;
                r.words[0] = 9999;
            }),
            ("stmt cause past bodies", |r| {
                r.cause_kind = 2;
                r.words[0] = 9999;
            }),
            ("unknown role", |r| r.role = 250),
            ("adl set past sets", |r| r.words[6] = 5),
            ("holder past records", |r| r.words[9] = 9999),
        ];
        for (what, mutate) in bad_cases {
            let mut bad = img.clone();
            if let Refs::Table(t) = &mut bad.refs {
                mutate(&mut t.token_less[0]);
            }
            assert!(decode(&encode(&bad)).is_err(), "{what}");
            assert!(decode_with(&encode(&bad), false).is_ok(), "{what}");
        }
    }

    #[test]
    fn dependent_range_for_and_divergences_round_trip_and_validate() {
        type Mut = fn(&mut RefsRec);
        let mut img = sample();
        img.refs = Refs::Table(Box::new(RefsRec {
            route_sets: vec![RouteSetImgRec {
                flags: ROUTES_COMPLETE,
                names: Vec::new(),
                routes: Vec::new(),
            }],
            token_less: vec![TokenLessRec {
                cause_kind: 2,
                words: [0, 0, NONE, NONE, NONE, NONE, NONE, 0, 0, 0],
                role: TokenLessRole::RangeNe as u8,
                how: RefLookup::None as u8,
                flags: TOKEN_LESS_DEPENDENT,
            }],
            stmt_ord_routes: vec![[0, 1, 0]],
            stmt_udirs: vec![[0, 1, 0]],
            stmt_pattern_origins: vec![[1, 0]],
            known_divergences: vec![(KnownDivergenceKind::RangeForDefinitionLookup as u8, 0, 1)],
            ..RefsRec::default()
        }));
        let bytes = encode(&img);
        assert_eq!(decode(&bytes).as_ref(), Ok(&img));
        assert!(decode_with(&bytes, false).is_ok());

        let bad_cases: [(&str, Mut); 6] = [
            ("unknown token_less flag", |t| t.token_less[0].flags = 0x40),
            ("stmt_ord_routes stmt oob", |t| t.stmt_ord_routes[0][0] = 99),
            ("stmt_ord_routes route_set oob", |t| t.stmt_ord_routes[0][2] = 9),
            ("stmt_udirs udir oob", |t| t.stmt_udirs[0][2] = 9999),
            ("stmt_pattern_origins self cycle", |t| t.stmt_pattern_origins[0] = [0, 0]),
            ("unknown divergence kind", |t| t.known_divergences[0].0 = 7),
        ];
        for (what, mutate) in bad_cases {
            let mut bad = img.clone();
            if let Refs::Table(t) = &mut bad.refs {
                mutate(t);
            }
            assert!(decode(&encode(&bad)).is_err(), "{what}");
            assert!(decode_with(&encode(&bad), false).is_ok(), "{what}");
        }
    }

    /// spec/ast.md §18.13.10, [over.match.oper]/3: `with_table` plus an
    /// `operator` entry (4) with its row: the `!=` record searching
    /// `operator!=` (member, unqualified, ADL finding nothing) and
    /// `operator==` (with the reversed member search and ADL finding the
    /// found set 0); the row's record searching `operator<` by member only.
    fn with_search() -> Image {
        let mut img = with_table();
        let t = table(&mut img);
        t.entries.push(EntryRec {
            words: [0, 1, 1, NONE, LEX_TU, NONE, NONE, NONE, NONE],
            role: RefRole::Operator as u8,
            flags: 0,
            extra_flags: 0,
            how: 1,
        });
        t.specs.push(SpecRec {
            words: [4, 7, 1, NONE, NONE, NONE, NONE, NONE],
            flags: 0,
            how: 1,
            unkeyed: 0,
        });
        let ne = OverloadedOperator::ExclaimEqual as u32;
        let call = OverloadedOperator::Call as u32;
        t.search_pool = vec![
            [ne | (0xfd << 8), 0, 0, 0, 0],
            [OverloadedOperator::Less as u32 | (1 << 8), NONE, NONE, NONE, NONE],
            [call | (1 << 8) | (u32::from(SEARCH_CONVERSIONS) << 16), NONE, NONE, NONE, NONE],
            [
                ne | (0xf5 << 8) | (u32::from(SEARCH_PER_INSTANTIATION) << 16),
                NONE,
                NONE,
                NONE,
                NONE,
            ],
        ];
        t.search_rows = vec![[4, 0]];
        t.spec_search_rows = vec![[1, 1]];
        img
    }

    #[test]
    fn operator_search_round_trip_and_validation() {
        type Corrupt = (&'static str, fn(&mut RefsRec));
        let img = with_search();
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        let corrupt: [Corrupt; 21] = [
            ("unknown operator", |t| t.search_pool[0][0] = 0xfd00),
            ("bits of a name `+` lacks", |t| {
                t.search_pool[1][0] = OverloadedOperator::Plus as u32 | (0x11 << 8);
            }),
            ("unknown flag", |t| t.search_pool[1][0] |= 4 << 16),
            ("flags past a byte", |t| t.search_pool[1][0] |= 0x100 << 16),
            ("found set past the sets", |t| t.search_pool[0][2] = 99),
            ("found set without an ADL search", |t| t.search_pool[1][1] = 0),
            ("ADL search without its found set", |t| t.search_pool[0][1] = NONE),
            ("member-rev on `!=`", |t| t.search_pool[0][0] |= 2 << 8),
            ("member-rev on `<`", |t| t.search_pool[1][0] |= 2 << 8),
            ("conversions off `()`", |t| {
                t.search_pool[1][0] |= u32::from(SEARCH_CONVERSIONS) << 16;
            }),
            ("conversions without member", |t| t.search_pool[2][0] &= !(1 << 8)),
            ("found set per instantiation", |t| t.search_pool[3][1] = 0),
            ("operator!= searches per instantiation", |t| {
                t.search_pool[3][3] = 0;
                t.search_pool[3][4] = 0;
            }),
            ("operator!= scopes without found", |t| t.search_pool[0][4] = NONE),
            ("operator!= found without scopes", |t| t.search_pool[0][3] = NONE),
            ("operator!= scopes past the sets", |t| t.search_pool[0][3] = 1),
            ("operator!= searches without operator==", |t| t.search_pool[0][0] &= !(0xf0 << 8)),
            ("row of an entry that is no operator", |t| t.search_rows[0][0] = 1),
            ("row of no record", |t| t.search_rows[0][1] = 9),
            ("rows out of order", |t| t.search_rows.push([4, 1])),
            ("row of a specialization row that is no operator's", |t| t.spec_search_rows[0][0] = 0),
        ];
        for (what, mutate) in corrupt {
            let mut bad = img.clone();
            mutate(table(&mut bad));
            assert!(decode(&encode(&bad)).is_err(), "{what}");
            assert!(decode_with(&encode(&bad), false).is_ok(), "{what}");
        }
    }

    /// spec/ast.md §18.9.4 "Misses" (WP-3919): the misses round trip; a
    /// miss without a specialization, or of a declaration past the
    /// records, is rejected.
    #[test]
    fn spec_misses_round_trip_and_validation() {
        use kiln_ast::written_refs::SpecMissFrame;

        let mut img = with_table();
        table(&mut img).spec_misses = vec![
            (7, 1, SpecMissFrame::Instantiation as u8),
            (LEX_TU, NONE, SpecMissFrame::Unknown as u8),
            (7, 2, SpecMissFrame::KeylessFrame as u8),
            (7, 3, SpecMissFrame::CommittedRepeat as u8),
            (7, 4, SpecMissFrame::DiscardedNoKey as u8),
        ];
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        // A miss without a specialization, then one of no record.
        for spec in [NONE, 9999] {
            let mut bad = img.clone();
            table(&mut bad).spec_misses[0].0 = spec;
            assert!(decode(&encode(&bad)).is_err(), "{spec}");
            assert!(decode_with(&encode(&bad), false).is_ok(), "{spec}");
        }
        // An unknown frame discriminant is rejected.
        let mut bad_frame = img.clone();
        table(&mut bad_frame).spec_misses[0].2 = 5;
        assert!(decode(&encode(&bad_frame)).is_err(), "invalid SpecMissFrame");
        assert!(decode_with(&encode(&bad_frame), false).is_ok());
    }

    #[test]
    fn extra_flags_round_trip_and_validation() {
        let mut img = with_table();
        table(&mut img).entries[0].extra_flags = REF_WOULD_BE_DEPENDENT;
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));

        // Every `extra_flags` bit is assigned; the top one (`REF_FOLDED_OPERAND`)
        // on an entry that is not dependent is rejected.
        let mut unknown = img.clone();
        table(&mut unknown).entries[0].extra_flags = 0x80;
        assert!(decode(&encode(&unknown)).is_err(), "folded-operand bit on a non-dependent entry");
        assert!(decode_with(&encode(&unknown), false).is_ok());

        let mut dep_combo = img.clone();
        table(&mut dep_combo).entries[0].flags |= REF_DEPENDENT;
        assert!(
            decode(&encode(&dep_combo)).is_err(),
            "would-be-dependent combined with REF_DEPENDENT",
        );
        assert!(decode_with(&encode(&dep_combo), false).is_ok());

        let mut no_entity = img.clone();
        table(&mut no_entity).entries[0].words[2] = NONE;
        assert!(decode(&encode(&no_entity)).is_err(), "would-be-dependent without an entity");
        assert!(decode_with(&encode(&no_entity), false).is_ok());
    }

    #[test]
    fn dependent_type_member_pattern_round_trips() {
        let mut img = with_table();
        let r = &mut table(&mut img).entries[2];
        r.extra_flags = REF_DEPENDENT_TYPE_MEMBER;
        r.flags = REF_DEPENDENT;
        r.words[2] = NONE;
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));

        for (flags, entity, qualifier) in [
            (0, NONE, Q_SPEC),
            (REF_DEPENDENT, 1, Q_SPEC),
            (REF_DEPENDENT, NONE, NONE),
            (REF_DEPENDENT, NONE, Q_GLOBAL),
        ] {
            let mut bad = img.clone();
            let r = &mut table(&mut bad).entries[2];
            r.flags = flags;
            r.words[2] = entity;
            r.words[5] = qualifier;
            assert!(decode(&encode(&bad)).is_err(), "{flags} {entity} {qualifier}");
        }
    }

    #[test]
    fn friend_head_refs_contiguity_is_validated() {
        let mut table = kiln_ast::written_refs::WrittenRefs::default();
        table.set_on(true);
        let dummy = || WrittenRef {
            range: Span::new(Loc::INVALID, Loc::INVALID),
            entity: None,
            found: None,
            enclosing: None,
            qualifier: RefQualifier::NONE,
            role: RefRole::Expr,
            flags: 0,
            extra_flags: 0,
            how: RefLookup::Unqualified,
        };
        let ids: Vec<WrittenRefId> = (0..5).map(|_| table.push(dummy()).unwrap()).collect();

        // Contiguous slice succeeds.
        assert_eq!(contiguous_friend_head_range(&ids, 1, 3), Ok((1, 4)));
        assert_eq!(contiguous_friend_head_range(&ids, 0, 1), Ok((0, 1)));

        // Non-contiguous gap, reversed order, empty, and out-of-bounds slices fail.
        let with_gap = vec![ids[0], ids[1], ids[3]];
        assert!(contiguous_friend_head_range(&with_gap, 0, 3).is_err());
        assert_eq!(contiguous_friend_head_range(&with_gap, 0, 2), Ok((0, 2)));

        let reversed = vec![ids[2], ids[1]];
        assert!(contiguous_friend_head_range(&reversed, 0, 2).is_err());

        assert!(contiguous_friend_head_range(&ids, 0, 0).is_err());
        assert!(contiguous_friend_head_range(&ids, 3, 5).is_err());
    }

    #[test]
    fn spec_unkeyed_mask_round_trip_and_validation() {
        use kiln_ast::written_refs::{SPEC_UNKEYED_MASK, SpecUnkeyedKind};

        let mut img = with_table();
        // Full SPEC_UNKEYED_MASK round-trips losslessly.
        table(&mut img).specs[0].unkeyed = SPEC_UNKEYED_MASK;
        let decoded = decode(&encode(&img)).expect("SPEC_UNKEYED_MASK round trip");
        assert_eq!(decoded, img);
        if let Refs::Table(t) = &decoded.refs {
            assert_eq!(t.specs[0].unkeyed, SPEC_UNKEYED_MASK);
        } else {
            panic!("expected Refs::Table");
        }

        // Every SpecUnkeyedKind bit individually round-trips losslessly.
        for kind in SpecUnkeyedKind::ALL {
            let mut one = img.clone();
            table(&mut one).specs[0].unkeyed = kind.bit();
            assert_eq!(decode(&encode(&one)).as_ref(), Ok(&one));
        }

        // Exact bitset check: BMI validation accepts and preserves a single
        // bit if and only if it belongs to SPEC_UNKEYED_MASK.
        let mut accepted_mask = 0u8;
        for shift in 0..8u8 {
            let bit = 1u8 << shift;
            let mut probe = img.clone();
            table(&mut probe).specs[0].unkeyed = bit;
            let bytes = encode(&probe);
            if let Ok(restored) = decode(&bytes) {
                assert_eq!(restored, probe);
                accepted_mask |= bit;
            } else {
                assert_eq!(bit & SPEC_UNKEYED_MASK, 0, "valid bit {bit:#x} rejected");
                assert!(decode_with(&bytes, false).is_ok());
            }
            if bit & SPEC_UNKEYED_MASK == 0 {
                let mut combined = img.clone();
                table(&mut combined).specs[0].unkeyed = SPEC_UNKEYED_MASK | bit;
                let bytes = encode(&combined);
                assert!(
                    decode(&bytes).is_err(),
                    "out-of-mask bit {bit:#x} combined with SPEC_UNKEYED_MASK must fail"
                );
                assert!(decode_with(&bytes, false).is_ok());
            }
        }
        assert_eq!(accepted_mask, SPEC_UNKEYED_MASK);
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one validation case per carried set, extent_miss and exc_spec_miss included"
    )]
    fn place_attempts_round_trip_and_validation() {
        let mut img = with_attempt_keys();
        table(&mut img).token_less.push(TokenLessRec {
            cause_kind: 0,
            words: [NONE, 0, NONE, NONE, NONE, NONE, NONE, 0, NONE, LEX_TU],
            role: TokenLessRole::BuiltinConversion as u8,
            how: RefLookup::Builtin as u8,
            flags: 0,
        });
        // keys[0] = Alias, keys[1] = DefaultArg,
        // keys[2] = PartialMatch, keys[3] = Deduction (Failed), keys[4] = Deduction (Rejected).
        table(&mut img).place_attempts = vec![
            (0, 0, 0, 2), // Written(0) -> PartialMatch(2)
            (0, 0, 0, 3), // Written(0) -> Deduction(3)
            (0, 1, 0, 3), // Written(1) -> Deduction(3) (repeated committed key)
            (1, 0, 0, 4), // Spec(0) -> Deduction(4)
            (2, 0, 0, 3), // TokenLess(0) -> Deduction(3)
            (3, 1, 0, 2), // Subst(1) -> PartialMatch(2)
            (4, 0, 0, 3), // SpecEntry(spec=0, entry=0) -> Deduction(3)
        ];
        table(&mut img).place_incomplete =
            vec![(2, PlaceIncomplete::DeductionGuide as u8), (3, PlaceIncomplete::ConstEval as u8)];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));

        let check_bad = |why: &str, bad: Image| {
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "expected rejection for: {why}");
            assert!(decode_with(&bytes, false).is_ok(), "skip must still pass for: {why}");
        };

        let mut bad = img.clone();
        table(&mut bad).place_attempts.swap(0, 1);
        check_bad("unsorted links", bad);

        let mut bad = img.clone();
        let dup = table(&mut bad).place_attempts[0];
        table(&mut bad).place_attempts.insert(0, dup);
        check_bad("duplicate link", bad);

        let mut bad = img.clone();
        table(&mut bad).place_attempts = vec![(5, 0, 0, 2)];
        check_bad("unknown place kind", bad);

        let mut bad = img.clone();
        table(&mut bad).place_attempts = vec![(0, 99, 0, 2)];
        check_bad("written place out of range", bad);

        let mut bad = img.clone();
        table(&mut bad).place_attempts = vec![(4, 99, 0, 2)];
        check_bad("spec-entry entry out of range", bad);

        let mut bad = img.clone();
        table(&mut bad).place_attempts = vec![(4, 0, 9999, 2)];
        check_bad("spec-entry spec out of range", bad);

        let mut bad = img.clone();
        table(&mut bad).place_attempts = vec![(2, 99, 0, 2)];
        check_bad("token_less place out of range", bad);

        // A `Spec` place indexes the `specs()` rows (the reader maps it
        // through them), not the ADL sets: with more rows than sets, the
        // last row is a place and the one past it is not.
        let mut rows = img.clone();
        let t = table(&mut rows);
        let row = t.specs[0];
        t.specs.push(row);
        let (nspecs, nsets) =
            (u32::try_from(t.specs.len()).unwrap(), u32::try_from(t.sets.len()).unwrap());
        assert!(nspecs > nsets, "the sample must tell the two bounds apart");
        let mut last = rows.clone();
        table(&mut last).place_attempts = vec![(1, nspecs - 1, 0, 4)];
        assert_eq!(decode(&encode(&last)), Ok(last.clone()), "the last spec row is a place");
        let mut bad = rows.clone();
        table(&mut bad).place_attempts = vec![(1, nspecs, 0, 4)];
        check_bad("spec place out of range", bad);

        let mut bad = img.clone();
        table(&mut bad).place_attempts = vec![(0, 0, 0, 99)];
        check_bad("key out of range", bad);

        // Every key kind has a place list (WP-4981): a link to the
        // `DefaultArg` key (with `Produced` role bit 0x80) and a flag on the
        // `Alias` key round-trip; a duplicate `(place, key)` differing only in
        // role bit is rejected.
        let mut other = img.clone();
        table(&mut other).place_attempts.insert(0, (0x80, 0, 0, 1));
        table(&mut other).place_incomplete.insert(0, (0, PlaceIncomplete::UnsweptSpecReplay as u8));
        assert_eq!(decode(&encode(&other)), Ok(other.clone()));

        let mut bad_role_dup = other.clone();
        table(&mut bad_role_dup).place_attempts.insert(1, (0, 0, 0, 1));
        check_bad("duplicate link with differing role bit", bad_role_dup);

        let mut bad = img.clone();
        table(&mut bad).place_attempts = vec![(3, 3, 0, 3)];
        check_bad("self-link Subst(k) -> k", bad);

        let mut bad = img.clone();
        table(&mut bad).place_incomplete.swap(0, 1);
        check_bad("unsorted place_incomplete", bad);

        let mut bad = img.clone();
        table(&mut bad).place_incomplete = vec![(99, PlaceIncomplete::Unplaced as u8)];
        check_bad("place_incomplete key out of range", bad);

        // Unknown reason byte is accepted by decode and fails closed to `Unplaced` at load time.
        let mut unknown = img.clone();
        table(&mut unknown).place_incomplete = vec![(2, 250)];
        let mut decoded = decode(&encode(&unknown)).expect("unknown reason byte must decode");
        assert_eq!(
            PlaceIncomplete::from_u8_fail_closed(table(&mut decoded).place_incomplete[0].1),
            PlaceIncomplete::Unplaced
        );

        // WP-5838: the account holds the charge of a bare missing place, so
        // a known `Unplaced` on an account of zero is malformed.
        let mut charged = img.clone();
        table(&mut charged).place_incomplete = vec![(2, PlaceIncomplete::Unplaced as u8)];
        table(&mut charged).keys[2].unaccounted = 1;
        assert_eq!(decode(&encode(&charged)), Ok(charged.clone()));
        table(&mut charged).keys[2].unaccounted = 0;
        check_bad("a key without a place has a zero account", charged);

        // WP-5026: extent_miss round-trip and validation.
        let mut with_extent = img.clone();
        table(&mut with_extent).extent_miss = vec![0];
        assert_eq!(decode(&encode(&with_extent)), Ok(with_extent.clone()));

        let mut bad = with_extent.clone();
        table(&mut bad).extent_miss = vec![0, 0];
        check_bad("duplicate extent_miss", bad);

        let mut bad = with_extent.clone();
        table(&mut bad).extent_miss = vec![LEX_TU];
        check_bad("LEX_TU in extent_miss", bad);

        let mut bad = with_extent.clone();
        table(&mut bad).extent_miss = vec![9999];
        check_bad("out-of-range extent_miss", bad);

        let mut bad = with_extent;
        table(&mut bad).keys_on = false;
        table(&mut bad).place_attempts.clear();
        table(&mut bad).place_incomplete.clear();
        table(&mut bad).keys.clear();
        check_bad("non-empty extent_miss with keys_on=false", bad);

        // WP-5033: exc_spec_miss round-trip and validation.
        let mut with_exc = img.clone();
        table(&mut with_exc).exc_spec_miss = vec![0];
        assert_eq!(decode(&encode(&with_exc)), Ok(with_exc.clone()));

        let mut bad = with_exc.clone();
        table(&mut bad).exc_spec_miss = vec![0, 0];
        check_bad("duplicate exc_spec_miss", bad);

        let mut bad = with_exc.clone();
        table(&mut bad).exc_spec_miss = vec![LEX_TU];
        check_bad("LEX_TU in exc_spec_miss", bad);

        let mut bad = with_exc.clone();
        table(&mut bad).exc_spec_miss = vec![9999];
        check_bad("out-of-range exc_spec_miss", bad);

        let mut bad = with_exc;
        table(&mut bad).keys_on = false;
        table(&mut bad).place_attempts.clear();
        table(&mut bad).place_incomplete.clear();
        table(&mut bad).keys.clear();
        check_bad("non-empty exc_spec_miss with keys_on=false", bad);

        // WP-5087: the parent-omitted reason and the made-by links
        // round-trip; a malformed made-by section is refused.
        let alias = kiln_ast::written_refs::SpecUnkeyedKind::Alias.bit();
        let mut with_made = img.clone();
        table(&mut with_made).place_incomplete.push((4, PlaceIncomplete::ParentOmitted as u8));
        table(&mut with_made).made_by = vec![
            MadeByRec { tag: 1, row: 0, kind: alias, unkeyed: 0, keys: vec![0, 3] },
            MadeByRec { tag: 2, row: 0, kind: alias, unkeyed: alias, keys: vec![] },
        ];
        assert_eq!(decode(&encode(&with_made)), Ok(with_made.clone()));
        assert_eq!(
            PlaceIncomplete::from_u8_fail_closed(PlaceIncomplete::ParentOmitted as u8),
            PlaceIncomplete::ParentOmitted
        );
        let made_bad = |why: &str, f: &dyn Fn(&mut Vec<MadeByRec>)| {
            let mut bad = with_made.clone();
            f(&mut table(&mut bad).made_by);
            check_bad(why, bad);
        };
        made_bad("made-by rows out of order", &|m| m.swap(0, 1));
        made_bad("unknown made-by row tag", &|m| m[0].tag = 3);
        made_bad("made-by spec row out of range", &|m| m[0].row = 9999);
        made_bad("made-by token-less row out of range", &|m| m[1].row = 99);
        made_bad("made-by without a kind", &|m| m[0].kind = 0);
        made_bad("made-by mark outside the mask", &|m| m[1].unkeyed = 0x80);
        made_bad("made-by makers out of order", &|m| m[0].keys = vec![3, 0]);
        made_bad("made-by maker out of range", &|m| m[0].keys = vec![99]);
        let mut bad = with_made;
        table(&mut bad).keys_on = false;
        table(&mut bad).place_attempts.clear();
        table(&mut bad).place_incomplete.clear();
        table(&mut bad).keys.clear();
        table(&mut bad).made_by[0].keys.clear();
        check_bad("made-by links with keys_on=false", bad);

        // member_extent_miss round-trip and validation.
        let mut with_member = img.clone();
        table(&mut with_member).member_extent_miss = vec![(0, 0)];
        assert_eq!(decode(&encode(&with_member)), Ok(with_member.clone()));

        let mut bad = with_member.clone();
        table(&mut bad).member_extent_miss = vec![(0, 0), (0, 0)];
        check_bad("duplicate member_extent_miss", bad);

        let mut bad = with_member.clone();
        table(&mut bad).member_extent_miss = vec![(LEX_TU, 0)];
        check_bad("LEX_TU in member_extent_miss", bad);

        let mut bad = with_member.clone();
        table(&mut bad).member_extent_miss = vec![(0, 9999)];
        check_bad("out-of-range member_extent_miss", bad);

        let mut bad = with_member;
        table(&mut bad).keys_on = false;
        table(&mut bad).place_attempts.clear();
        table(&mut bad).place_incomplete.clear();
        table(&mut bad).keys.clear();
        check_bad("non-empty member_extent_miss with keys_on=false", bad);

        // body_miss round-trip and validation.
        let mut with_body = img.clone();
        table(&mut with_body).body_miss = vec![0];
        assert_eq!(decode(&encode(&with_body)), Ok(with_body.clone()));

        let mut bad = with_body.clone();
        table(&mut bad).body_miss = vec![0, 0];
        check_bad("duplicate body_miss", bad);

        let mut bad = with_body.clone();
        table(&mut bad).body_miss = vec![LEX_TU];
        check_bad("LEX_TU in body_miss", bad);

        let mut bad = with_body.clone();
        table(&mut bad).body_miss = vec![9999];
        check_bad("out-of-range body_miss", bad);

        let mut bad = with_body;
        table(&mut bad).keys_on = false;
        table(&mut bad).place_attempts.clear();
        table(&mut bad).place_incomplete.clear();
        table(&mut bad).keys.clear();
        check_bad("non-empty body_miss with keys_on=false", bad);

        // WP-5142: selection_miss round-trip and validation.
        let mut with_sel = img.clone();
        table(&mut with_sel).selection_miss = vec![0];
        assert_eq!(decode(&encode(&with_sel)), Ok(with_sel.clone()));

        let mut bad = with_sel.clone();
        table(&mut bad).selection_miss = vec![0, 0];
        check_bad("duplicate selection_miss", bad);

        let mut bad = with_sel.clone();
        table(&mut bad).selection_miss = vec![LEX_TU];
        check_bad("LEX_TU in selection_miss", bad);

        let mut bad = with_sel.clone();
        table(&mut bad).selection_miss = vec![9999];
        check_bad("out-of-range selection_miss", bad);

        let mut bad = with_sel;
        table(&mut bad).keys_on = false;
        table(&mut bad).place_attempts.clear();
        table(&mut bad).place_incomplete.clear();
        table(&mut bad).keys.clear();
        check_bad("non-empty selection_miss with keys_on=false", bad);
    }

    /// WP-5142: a pending selection fact (tag 3) round-trips with the
    /// late-charge graph, and a tag past it fails the image.
    #[test]
    fn late_selection_nodes_round_trip_and_validation() {
        let mut img = with_attempt_keys();
        let t = table(&mut img);
        let key = DelegRec { linked: false, attempt: false, ..t.keys[1].delegations[0].clone() };
        t.late_vertices = vec![vec![LateEdgeRec::Key(key)]];
        t.late_nodes = vec![
            LateNodeRec { tag: 0, decl: 0, vertex: 0 },
            LateNodeRec { tag: 3, decl: 0, vertex: 0 },
        ];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));

        let mut bad = img.clone();
        table(&mut bad).late_nodes[1].tag = 4;
        let bytes = encode(&bad);
        assert!(decode(&bytes).is_err(), "expected rejection for an unknown late tag");
        assert!(decode_with(&bytes, false).is_ok(), "skip must still pass");

        let mut bad = img;
        table(&mut bad).late_nodes.swap(0, 1);
        assert!(decode(&encode(&bad)).is_err(), "expected rejection for unsorted late nodes");
    }

    /// WP-4987 / WP-4999: the caller-event sets of carried instantiations
    /// (including `Inst` links) round-trip, malformed lists fail the image,
    /// writer and importer cascades drop dangling links to a fixed point, and
    /// double-importing an entity is idempotent.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "round-trip, corruption matrix, cascades, and idempotence"
    )]
    fn inst_caller_events_round_trip_and_validation() {
        let mut img = with_attempt_keys();
        let edge = |t: &RefsRec, i: usize| {
            InstCallerEvent::Edge(DelegRec {
                linked: false,
                attempt: false,
                ..t.keys[1].delegations[i].clone()
            })
        };
        let t = table(&mut img);
        let (deduce, partial) = (edge(t, 0), edge(t, 1));
        let link = InstCallerEvent::Inst { entity: 7, reach: InstReach::Body as u8 };
        t.inst_caller_events = vec![
            InstCallerRec {
                entity: 7,
                reach: InstReach::Definition as u8,
                events: vec![deduce.clone(), InstCallerEvent::Miss, link],
            },
            InstCallerRec { entity: 7, reach: InstReach::Body as u8, events: vec![partial] },
        ];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));

        let check_bad = |why: &str, bad: Image| {
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "expected rejection for: {why}");
            assert!(decode_with(&bytes, false).is_ok(), "skip must still pass for: {why}");
        };
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events.swap(0, 1);
        check_bad("unsorted instantiations", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[1].reach = InstReach::Definition as u8;
        check_bad("duplicate instantiation", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[1].reach = 3;
        check_bad("unknown reach", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0].entity = 9999;
        check_bad("entity out of range", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0].entity = LEX_TU;
        check_bad("the translation unit as an entity", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0].events.clear();
        check_bad("no events", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0].events.push(InstCallerEvent::Miss);
        check_bad("repeated miss", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0].events.push(deduce.clone());
        check_bad("repeated edge", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0]
            .events
            .push(InstCallerEvent::Inst { entity: 7, reach: InstReach::Definition as u8 });
        check_bad("self link", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0]
            .events
            .push(InstCallerEvent::Inst { entity: 7, reach: InstReach::Initializer as u8 });
        check_bad("dangling link", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0]
            .events
            .push(InstCallerEvent::Inst { entity: 9999, reach: InstReach::Body as u8 });
        check_bad("link entity out of range", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0]
            .events
            .push(InstCallerEvent::Inst { entity: LEX_TU, reach: InstReach::Body as u8 });
        check_bad("link entity LEX_TU", bad);
        let mut bad = img.clone();
        table(&mut bad).inst_caller_events[0]
            .events
            .push(InstCallerEvent::Inst { entity: 7, reach: 3 });
        check_bad("link unknown reach", bad);
        let mut bad = img.clone();
        if let InstCallerEvent::Edge(d) = &mut table(&mut bad).inst_caller_events[0].events[0] {
            d.template = 9999;
        }
        check_bad("edge template out of range", bad);
        let mut bad = img.clone();
        if let InstCallerEvent::Edge(d) = &mut table(&mut bad).inst_caller_events[0].events[0] {
            d.extra = 0;
        }
        check_bad("edge deduction payload", bad);
        let mut bad = img.clone();
        if let InstCallerEvent::Edge(d) = &mut table(&mut bad).inst_caller_events[0].events[0] {
            d.kind = 99;
        }
        check_bad("edge kind", bad);
        let mut bad = img.clone();
        let t = table(&mut bad);
        t.keys_on = false;
        t.keys.clear();
        t.key_rows.clear();
        t.place_attempts.clear();
        t.place_incomplete.clear();
        t.keys_left_out = [0, 0];
        t.key_regions.clear();
        t.key_outer_bounds.clear();
        t.key_passes.clear();
        t.key_fail_regions.clear();
        let mut off = bad.clone();
        table(&mut off).inst_caller_events.clear();
        let off = decode(&encode(&off));
        assert!(off.is_ok(), "keys off without events: {off:?}");
        check_bad("events while keys are off", bad);

        // Writer cascade: 1 -> 2 -> 3 (3 missing) cascades to drop 2 and 1, keeping 4.
        let def = InstReach::Definition as u8;
        let mut recs = vec![
            InstCallerRec {
                entity: 1,
                reach: def,
                events: vec![InstCallerEvent::Inst { entity: 2, reach: def }],
            },
            InstCallerRec {
                entity: 2,
                reach: def,
                events: vec![InstCallerEvent::Inst { entity: 3, reach: def }],
            },
            InstCallerRec { entity: 4, reach: def, events: vec![InstCallerEvent::Miss] },
        ];
        drop_dangling_inst_caller_recs(&mut recs);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].entity, 4);

        // Importer cascade + double-import idempotence (D5).
        let mut wr = kiln_ast::written_refs::WrittenRefs::default();
        wr.set_on(true);
        wr.set_keys_on(true);
        let r = InstReach::Definition;
        // Pre-existing entity 5 in the importer satisfies links to 5; missing 6 cascades.
        assert!(wr.note_inst_caller_event(DeclId::new(5), r, CallerEvent::Miss));
        let mut mapped = vec![
            ((DeclId::new(1), r), vec![CallerEvent::Inst(DeclId::new(2), r)]),
            ((DeclId::new(2), r), vec![CallerEvent::Inst(DeclId::new(6), r)]),
            ((DeclId::new(3), r), vec![CallerEvent::Inst(DeclId::new(5), r), CallerEvent::Miss]),
        ];
        drop_dangling_imported_inst_events(&mut mapped, |e, reach| {
            !wr.inst_caller_events(e, reach).is_empty()
        });
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].0, (DeclId::new(3), r));
        for _ in 0..2 {
            for &((entity, reach), ref events) in &mapped {
                for &ev in events {
                    let _ = wr.note_inst_caller_event(entity, reach, ev);
                }
            }
        }
        assert_eq!(
            wr.inst_caller_events(DeclId::new(3), r),
            &[CallerEvent::Inst(DeclId::new(5), r), CallerEvent::Miss]
        );
    }

    /// WP-4999 (`spec/ast.md` §18.9.3): exercises the BMI declaration-image
    /// writer (`ref_inst_caller_events`) and importer (`image_inst_caller_events`)
    /// end-to-end on a `WrittenRefs` table holding `CallerEvent::Inst` links,
    /// verifying that surviving links round-trip through encode/decode/import
    /// and that an uncarried target cascades leave-out through callers.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "producer/writer/encode/decode/importer round-trip and leave-out cascade"
    )]
    fn inst_caller_event_links_writer_and_reader_round_trip() {
        use kiln_abi::Target;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{CallerEvent, InstReach, SubstDelegation, SubstKind};
        use kiln_ast::{Ast, types::TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm
            .add_virtual("inst_links.cppm", "struct A; struct B; struct C; struct D;\n".into())
            .unwrap();
        let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let sema = || {
            let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
            let mut ast =
                Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
            ast.written_refs.set_on(true);
            ast.written_refs.set_keys_on(true);
            Sema::for_target(ast, &diag, target)
        };
        let mut producer = sema();
        producer.act_on_module_directive(
            sm.loc(main, 0),
            true,
            crate::modules::Directive::Module {
                name: "inst_links",
                partition: None,
                kw_loc: sm.loc(main, 0),
            },
        );
        let mk_struct = |s: &mut Sema<'_, '_>, name: &str, off: u32| {
            let sym = s.ast.symbols().intern(name);
            let loc = sm.loc(main, off);
            s.act_on_tag(
                kiln_ast::types::TagKeyword::Struct,
                Some((sym, loc)),
                None,
                crate::decl::TagUse::Declaration,
                0,
                None,
                loc,
            )
        };
        let a = mk_struct(&mut producer, "A", 7);
        let b = mk_struct(&mut producer, "B", 17);
        let c = mk_struct(&mut producer, "C", 27);
        let d = mk_struct(&mut producer, "D", 37);
        let uncarried = mk_struct(&mut producer, "U", 39);

        let int = TemplateArg::ty(QualType::INT);
        let args = producer.ast.types.arg_list(&[int]);
        let edge = SubstDelegation { kind: SubstKind::Alias, template: d, args, extra: 0 };
        let def = InstReach::Definition;
        let t = &mut producer.ast.written_refs;
        // Surviving chain: A -> B (which carries Miss + Edge).
        assert!(t.note_inst_caller_event(a, def, CallerEvent::Inst(b, def)));
        assert!(t.note_inst_caller_event(b, def, CallerEvent::Miss));
        assert!(t.note_inst_caller_event(b, def, CallerEvent::Edge(edge)));
        // Cascading leave-out: C -> D -> uncarried (uncarried is omitted from
        // the image, so D is left out and cascades to leave C out too).
        assert!(t.note_inst_caller_event(c, def, CallerEvent::Inst(d, def)));
        assert!(t.note_inst_caller_event(d, def, CallerEvent::Inst(uncarried, def)));

        let mut writer = Writer::new(&producer, main, false).unwrap();
        let mut st = super::super::Pass::default();
        for decl in [a, b, c, d] {
            writer.one(decl, &mut st).unwrap();
        }
        writer.refs_section().unwrap();
        let rec_a = writer.recs[&a];
        let rec_b = writer.recs[&b];
        let rec_c = writer.recs[&c];
        let rec_d = writer.recs[&d];
        let written = &table(&mut writer.img).inst_caller_events;
        assert_eq!(written.len(), 2, "expected only A and B after C->D->U cascade: {written:?}");
        assert!(
            written.iter().any(|r| {
                r.entity == rec_a
                    && r.reach == def as u8
                    && r.events == [InstCallerEvent::Inst { entity: rec_b, reach: def as u8 }]
            }),
            "writer dropped A -> B Inst link: {written:?}"
        );
        assert!(
            written
                .iter()
                .any(|r| r.entity == rec_b && r.reach == def as u8 && r.events.len() == 2),
            "writer dropped B events: {written:?}"
        );
        assert!(
            written.iter().all(|r| r.entity != rec_c && r.entity != rec_d),
            "C and D must cascade out: {written:?}"
        );
        (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();

        let bytes = encode(&writer.img);
        assert!(decode(&bytes).is_ok(), "encoded image with Inst links must validate");

        let mut consumer = sema();
        consumer.load_module_image("inst_links.pcm", &bytes, &[main], sm.loc(main, 0), false);
        assert_eq!(diag.error_count(), 0);
        let find_struct = |s: &Sema<'_, '_>, name: &str| {
            let sym = s.ast.symbols().intern(name);
            s.ast
                .decls
                .members(s.ast.tu)
                .find(|&id| s.ast.decls.get(id).name().as_ident() == Some(sym))
                .expect(name)
        };
        let ca = find_struct(&consumer, "A");
        let cb = find_struct(&consumer, "B");
        let cc = find_struct(&consumer, "C");
        let cd = find_struct(&consumer, "D");
        let cargs = consumer.ast.types.arg_list(&[int]);
        let cedge = SubstDelegation { kind: SubstKind::Alias, template: cd, args: cargs, extra: 0 };
        let ct = &consumer.ast.written_refs;
        assert_eq!(ct.inst_caller_events(ca, def), &[CallerEvent::Inst(cb, def)]);
        assert_eq!(ct.inst_caller_events(cb, def), &[CallerEvent::Miss, CallerEvent::Edge(cedge)]);
        assert!(ct.inst_caller_events(cc, def).is_empty());
        assert!(ct.inst_caller_events(cd, def).is_empty());
    }

    /// WP-5087: a key whose `Subst` parent is left out of the image (here
    /// the parent's row names a declaration the image does not carry)
    /// imports with `ParentOmitted`, never silently unplaced; a child whose
    /// parent is carried keeps its place.
    #[test]
    #[allow(clippy::too_many_lines, reason = "producer, writer, encode and importer round trip")]
    fn a_key_whose_parent_is_left_out_imports_with_parent_omitted() {
        use kiln_abi::Target;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{SelectionPlace, SubstKind, SubstOutcome};
        use kiln_ast::{Ast, types::TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("nested.cppm", "struct A; struct U; x\n".into()).unwrap();
        let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let sema = || {
            let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
            let mut ast =
                Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
            ast.written_refs.set_on(true);
            ast.written_refs.set_keys_on(true);
            Sema::for_target(ast, &diag, target)
        };
        let mut producer = sema();
        producer.act_on_module_directive(
            sm.loc(main, 0),
            true,
            crate::modules::Directive::Module {
                name: "nested",
                partition: None,
                kw_loc: sm.loc(main, 0),
            },
        );
        let mk_struct = |s: &mut Sema<'_, '_>, name: &str, off: u32| {
            let sym = s.ast.symbols().intern(name);
            let loc = sm.loc(main, off);
            s.act_on_tag(
                kiln_ast::types::TagKeyword::Struct,
                Some((sym, loc)),
                None,
                crate::decl::TagUse::Declaration,
                0,
                None,
                loc,
            )
        };
        let a = mk_struct(&mut producer, "A", 7);
        let uncarried = mk_struct(&mut producer, "U", 17);
        let tu = producer.ast.tu;
        let args_of = |s: &mut Sema<'_, '_>, ty| s.ast.types.arg_list(&[TemplateArg::ty(ty)]);
        let (int, long, short) = (
            args_of(&mut producer, QualType::INT),
            args_of(&mut producer, QualType::LONG),
            args_of(&mut producer, QualType::SHORT),
        );
        let t = &mut producer.ast.written_refs;
        let entry = t
            .push(WrittenRef {
                range: Span::new(sm.loc(main, 20), sm.loc(main, 21)),
                entity: None,
                found: None,
                enclosing: Some(tu),
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .unwrap();
        let lost_row = SubstRef {
            entry,
            entity: Some(uncarried),
            found: Some(uncarried),
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::Unqualified,
        };
        let ok = SubstOutcome::Substituted;
        let lost = t.commit_subst(SubstKind::Alias, ok, a, int, 0, &[lost_row], &[]).unwrap();
        let kept = t.commit_subst(SubstKind::Alias, ok, a, short, 0, &[], &[]).unwrap();
        let orphan = t.commit_subst(SubstKind::Alias, ok, a, long, 0, &[], &[]).unwrap();
        let sibling = t.commit_subst(SubstKind::PartialMatch, ok, a, long, 0, &[], &[]);
        let sibling = sibling.unwrap();
        t.restore_selection_attempt_link(SelectionPlace::Subst(lost), orphan);
        t.restore_selection_attempt_link(SelectionPlace::Subst(kept), sibling);

        let mut writer = Writer::new(&producer, main, false).unwrap();
        let mut st = super::super::Pass::default();
        writer.one(a, &mut st).unwrap();
        writer.refs_section().unwrap();
        let written = table(&mut writer.img);
        assert_eq!(written.keys.len(), 3, "the parent with an uncarried row is left out");
        assert!(written.place_incomplete.contains(&(1, PlaceIncomplete::ParentOmitted as u8)));
        (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();
        let bytes = encode(&writer.img);
        assert!(decode(&bytes).is_ok());

        let mut consumer = sema();
        consumer.load_module_image("nested.pcm", &bytes, &[main], sm.loc(main, 0), false);
        assert_eq!(diag.error_count(), 0);
        let sym = consumer.ast.symbols().intern("A");
        let ca = consumer
            .ast
            .decls
            .members(consumer.ast.tu)
            .find(|&id| consumer.ast.decls.get(id).name().as_ident() == Some(sym))
            .expect("A");
        let (int, long, short) = (
            args_of(&mut consumer, QualType::INT),
            args_of(&mut consumer, QualType::LONG),
            args_of(&mut consumer, QualType::SHORT),
        );
        let ct = &consumer.ast.written_refs;
        assert!(ct.subst_key_of(SubstKind::Alias, ca, int, 0).is_none());
        let orphan = ct.subst_key_of(SubstKind::Alias, ca, long, 0).expect("child imports");
        assert!(ct.subst_attempt_places(orphan).is_empty());
        assert_eq!(ct.subst_place_incomplete(orphan), Some(PlaceIncomplete::ParentOmitted));
        let kept = ct.subst_key_of(SubstKind::Alias, ca, short, 0).unwrap();
        let sibling = ct.subst_key_of(SubstKind::PartialMatch, ca, long, 0).unwrap();
        assert_eq!(ct.subst_attempt_places(sibling), &[SelectionPlace::Subst(kept)]);
        assert_eq!(ct.subst_place_incomplete(sibling), None);
    }

    fn call_with_two_classes(
        producer: &mut Sema<'_, '_>,
        main: FileId,
    ) -> (DeclId, DeclId, WrittenRefId) {
        let sm = producer.diags.sm();
        let kw_loc = sm.loc(main, 0);
        producer.act_on_module_directive(
            kw_loc,
            true,
            crate::modules::Directive::Module { name: "lost", partition: None, kw_loc },
        );
        let [a, uncarried] = [("A", 7), ("U", 17)].map(|(name, off)| {
            let sym = producer.ast.symbols().intern(name);
            let loc = sm.loc(main, off);
            producer.act_on_tag(
                kiln_ast::types::TagKeyword::Struct,
                Some((sym, loc)),
                None,
                crate::decl::TagUse::Declaration,
                0,
                None,
                loc,
            )
        });
        let tu = producer.ast.tu;
        let t = &mut producer.ast.written_refs;
        let entry = t
            .push(WrittenRef {
                range: Span::new(sm.loc(main, 20), sm.loc(main, 21)),
                entity: Some(a),
                found: None,
                enclosing: Some(tu),
                qualifier: RefQualifier::NONE,
                role: RefRole::Expr,
                flags: 0,
                extra_flags: 0,
                how: RefLookup::Unqualified,
            })
            .unwrap();
        (a, uncarried, entry)
    }

    /// Lose the second place either when writing the image or when
    /// mapping its declarations on import. A surviving first place
    /// would make the answer look exhaustive (WP-6876).
    #[test]
    fn a_place_without_a_counterpart_withholds_the_entire_list() {
        crate::written_keys::tests::with_sema(|producer| {
            let sm = producer.diags.sm();
            let main = sm.add_virtual("lost.cppm", "struct A; struct U; x\n".into()).unwrap();
            let (a, u, entry) = call_with_two_classes(producer, main);
            let t = &mut producer.ast.written_refs;
            let found = t.intern_found(&[], RefLookup::Adl, FOUND_INCOMPLETE_UNSEARCHED);
            let set = AdlSet::new(&[], &[], &[]).with_found(Some(found));
            t.set_adl(entry, set.with_unsearched(vec![a, u]));

            for carry_both in [false, true] {
                let mut writer = Writer::new(producer, main, false).unwrap();
                let mut pass = super::super::Pass::default();
                writer.one(a, &mut pass).unwrap();
                if carry_both {
                    writer.one(u, &mut pass).unwrap();
                }
                writer.refs_section().unwrap();
                (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();
                let mut img = decode(&encode(&writer.img)).unwrap();
                let places = &table(&mut img).sets[0].unsearched;
                assert_eq!(places.len(), if carry_both { 2 } else { 0 });

                // A validated image normally has a complete declaration
                // map. Give the reference reader only A in both cases.
                let bases = super::super::locs::validate(&img.files, &img.slocs).unwrap();
                let locs = Locs::build(sm, &img.files, &img.slocs, &bases, &[main]).unwrap();
                let mut consumer = Sema::for_target(
                    kiln_ast::Ast::new(
                        std::sync::Arc::new(kiln_source::symbol::Interner::new()),
                        kiln_ast::types::TypeContext::new(producer.target.clone()),
                    ),
                    producer.diags,
                    producer.abi.clone(),
                );
                consumer.ast.written_refs.set_on(true);
                let name = DeclName::ident(consumer.intern("A"));
                let head = kiln_ast::DeclHead::new(consumer.ast.tu, name, sm.loc(main, 7));
                let ids = [consumer.builder().record(head, kiln_ast::decl::TagKind::Struct, None)];
                let mut tys = Vec::new();
                let requirements = super::super::requires::ReqsBuilt::default();
                let built = consumer.image_bodies(&img, &mut tys, &ids, &[], requirements, &locs);
                let cx =
                    RefsCtx { ids: &ids, params: &[], built: &built, main: &locs, files: &[main] };
                consumer.image_refs(&img, &mut tys, &cx);
                let refs = &consumer.ast.written_refs;
                let (id, _) = refs.iter().find(|(_, r)| r.role == RefRole::Expr).unwrap();
                let call = refs.call_candidates(id).unwrap();
                assert_eq!(call.incomplete(), FOUND_INCOMPLETE_UNSEARCHED);
                assert!(call.unsearched.is_empty(), "{carry_both}: {:?}", call.unsearched);
            }
        });
    }

    /// spec/ast.md §18.13.11 (WP-5763): a candidate the image does not
    /// carry, or the importer cannot map, is left out and the set says so;
    /// the others stay. In the ordinary and the argument-dependent part.
    #[test]
    fn a_candidate_without_a_counterpart_marks_its_set() {
        use kiln_abi::Target;
        use kiln_ast::written_refs::AdlSet;
        use kiln_ast::{Ast, types::TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("lost.cppm", "struct A; struct U; x\n".into()).unwrap();
        let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let sema = || {
            let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
            let mut ast =
                Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
            ast.written_refs.set_on(true);
            Sema::for_target(ast, &diag, target)
        };
        let mut producer = sema();
        let (a, uncarried, entry) = call_with_two_classes(&mut producer, main);
        let t = &mut producer.ast.written_refs;
        let both = [a, uncarried].map(|decl| FoundDecl { decl, found: decl });
        let ordinary = t.intern_found(&both, RefLookup::Unqualified, 0);
        t.set_ordinary_candidates(entry, ordinary);
        let adl = t.intern_found(&both, RefLookup::Adl, 0);
        t.set_adl(entry, AdlSet::new(&[], &[], &[]).with_found(Some(adl)));

        let mut writer = Writer::new(&producer, main, false).unwrap();
        writer.one(a, &mut super::super::Pass::default()).unwrap();
        writer.refs_section().unwrap();
        for f in &table(&mut writer.img).found_sets {
            assert_eq!((f.decls.len(), f.flags), (1, FOUND_INCOMPLETE_UNMAPPED));
        }
        (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();
        let bytes = encode(&writer.img);
        assert!(decode(&bytes).is_ok());

        let mut consumer = sema();
        consumer.load_module_image("lost.pcm", &bytes, &[main], sm.loc(main, 0), false);
        assert_eq!(diag.error_count(), 0);
        let refs = &consumer.ast.written_refs;
        let (id, r) = refs.iter().find(|(_, r)| r.role == RefRole::Expr).expect("the call");
        let c = refs.call_candidates(id).expect("recorded");
        assert_eq!(c.incomplete(), FOUND_INCOMPLETE_UNMAPPED);
        assert_eq!(c.ordinary.unwrap().decls.len(), 1);
        assert_eq!(c.argument_dependent.unwrap().decls.len(), 1);
        let kept = r.entity.unwrap();

        // The same for a record of the image without a counterpart here.
        let t = RefsRec {
            found_sets: vec![FoundRec {
                how: RefLookup::Unqualified as u8,
                flags: 0,
                decls: vec![[1, 1], [2, 2]],
            }],
            ..RefsRec::default()
        };
        let set = consumer.image_candidates(&t, 0, &|w| (w == 1).then_some(kept), &mut [None]);
        let set = consumer.ast.written_refs.found_set(set);
        assert_eq!((set.decls.len(), set.flags), (1, FOUND_INCOMPLETE_UNMAPPED));
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "exercises lost-delegation import reconciliation and commit-time reversal"
    )]
    fn lost_substituted_delegation_reconciles_on_import_and_reverses_on_commit() {
        use kiln_abi::Target;
        use kiln_ast::{Ast, types::TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("deleg_reconcile.cppm", "a b\n".into()).unwrap();
        let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let sema = || {
            let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
            let mut ast =
                Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
            ast.written_refs.set_on(true);
            ast.written_refs.set_keys_on(true);
            Sema::for_target(ast, &diag, target)
        };
        let int = TemplateArg::ty(QualType::INT);

        // Producer has a `DefaultArg` key delegating to a `Substituted` `Alias`
        // key and an `Unsatisfied` `Satisfaction` key; the `Alias` key's row is
        // in the preamble so `ref_keys` leaves `Alias` out of the image while
        // carrying `DefaultArg` and `Satisfaction`.
        let mut producer = sema();
        let tu = producer.ast.tu;
        let args = producer.ast.types.arg_list(&[int]);
        let t = &mut producer.ast.written_refs;
        let e_preamble = t
            .push(WrittenRef {
                range: Span::new(sm.loc(main, 0), sm.loc(main, 1)),
                entity: None,
                found: None,
                enclosing: Some(tu),
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .unwrap();
        let alias_row = SubstRef {
            entry: e_preamble,
            entity: Some(tu),
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::Unqualified,
        };
        let alias_edge = SubstDelegation { kind: SubstKind::Alias, template: tu, args, extra: 0 };
        let sat_edge =
            SubstDelegation { kind: SubstKind::Satisfaction, template: tu, args, extra: 0 };
        t.commit_subst_with_account(
            SubstKind::Alias,
            SubstOutcome::Substituted,
            tu,
            args,
            0,
            &[alias_row],
            &[],
            SubstAccountCommit { unaccounted: 0, ..Default::default() },
        )
        .unwrap();
        t.commit_subst_with_account(
            SubstKind::Satisfaction,
            SubstOutcome::Unsatisfied,
            tu,
            args,
            0,
            &[],
            &[],
            SubstAccountCommit { unaccounted: 0, ..Default::default() },
        )
        .unwrap();
        t.commit_subst_with_account(
            SubstKind::DefaultArg,
            SubstOutcome::Substituted,
            tu,
            args,
            tu.raw(),
            &[],
            &[],
            SubstAccountCommit {
                unaccounted: 0,
                delegations: &[alias_edge, sat_edge],
                ..Default::default()
            },
        )
        .unwrap();

        let mut writer = Writer::new(&producer, main, false).unwrap();
        writer.img.preamble = 2;
        writer.refs_section().unwrap();
        let tbl = table(&mut writer.img);
        assert_eq!(tbl.keys_left_out, [1, 1]);
        // Both delegations (Alias and Satisfaction) carry `linked: true` and validate cleanly.
        let def_rec = tbl.keys.iter().find(|k| k.kind == SubstKind::DefaultArg as u8).unwrap();
        assert_eq!(def_rec.delegations.len(), 2);
        assert!(def_rec.delegations.iter().all(|d| d.linked));
        (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();
        let bytes = encode(&writer.img);
        assert!(decode(&bytes).is_ok(), "Satisfaction DELEG_LINKED must pass keys_ok");

        // Consumer 1: imports image, never commits `alias_edge` -> unaccounted=1.
        // Then commits `alias_edge` with a numeric account -> reverses back to 0.
        let mut consumer = sema();
        consumer.load_module_image("deleg_reconcile.pcm", &bytes, &[main], sm.loc(main, 0), true);
        assert_eq!(diag.error_count(), 0);
        let ctu = consumer.ast.tu;
        let cargs = consumer.ast.types.arg_list(&[int]);
        let caller = consumer
            .ast
            .written_refs
            .subst_key_of(SubstKind::DefaultArg, ctu, cargs, ctu.raw())
            .unwrap();
        assert_eq!(consumer.ast.written_refs.subst_key(caller).unaccounted(), Some(1));
        consumer
            .ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                ctu,
                cargs,
                0,
                &[],
                &[],
                SubstAccountCommit { unaccounted: 0, ..Default::default() },
            )
            .unwrap();
        assert_eq!(consumer.ast.written_refs.subst_key(caller).unaccounted(), Some(0));

        // Consumer 2: commits `alias_edge` with `SUBST_NO_ACCOUNT` -> stays at 1.
        let mut consumer_noacc = sema();
        consumer_noacc.load_module_image(
            "deleg_reconcile.pcm",
            &bytes,
            &[main],
            sm.loc(main, 0),
            true,
        );
        let ntu = consumer_noacc.ast.tu;
        let nargs = consumer_noacc.ast.types.arg_list(&[int]);
        let ncaller = consumer_noacc
            .ast
            .written_refs
            .subst_key_of(SubstKind::DefaultArg, ntu, nargs, ntu.raw())
            .unwrap();
        assert_eq!(consumer_noacc.ast.written_refs.subst_key(ncaller).unaccounted(), Some(1));
        consumer_noacc
            .ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                ntu,
                nargs,
                0,
                &[],
                &[],
                SubstAccountCommit::default(),
            )
            .unwrap();
        assert_eq!(consumer_noacc.ast.written_refs.subst_key(ncaller).unaccounted(), Some(1));

        // Consumer 3: producer had `linked: false` (unaccounted=1), consumer already
        // has the target committed with a numeric account -> decrements 1 -> 0 on import.
        let mut img_unlinked = decode(&bytes).unwrap();
        for k in &mut table(&mut img_unlinked).keys {
            if k.kind == SubstKind::DefaultArg as u8 {
                k.unaccounted = 1;
                k.delegations[0].linked = false;
            }
        }
        let bytes_unlinked = encode(&img_unlinked);
        let mut consumer_pre = sema();
        let ptu = consumer_pre.ast.tu;
        let pargs = consumer_pre.ast.types.arg_list(&[int]);
        consumer_pre
            .ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                ptu,
                pargs,
                0,
                &[],
                &[],
                SubstAccountCommit { unaccounted: 0, ..Default::default() },
            )
            .unwrap();
        consumer_pre.load_module_image(
            "deleg_reconcile.pcm",
            &bytes_unlinked,
            &[main],
            sm.loc(main, 0),
            true,
        );
        let pcaller = consumer_pre
            .ast
            .written_refs
            .subst_key_of(SubstKind::DefaultArg, ptu, pargs, ptu.raw())
            .unwrap();
        assert_eq!(consumer_pre.ast.written_refs.subst_key(pcaller).unaccounted(), Some(0));
    }

    #[test]
    fn deduction_inputs_round_trip_and_validation() {
        let mut img = with_attempt_keys();
        let tmpl = u32::try_from(img.decls.len() - 1).unwrap();
        let valid_expr = 0u32;
        assert!(
            !img.bodies.exprs.is_empty(),
            "with_attempt_keys must include at least one body expression"
        );
        table(&mut img).deduction_inputs = vec![
            DeductionInputRec {
                place_tag: 0,
                place: 0,
                place_extra: 0,
                template: tmpl,
                key: 3,
                spec: NONE,
                complete: 1,
                params: vec![
                    (DeductionParamKind::Explicit as u8, vec![]),
                    (DeductionParamKind::Deduced as u8, vec![valid_expr]),
                ],
            },
            DeductionInputRec {
                place_tag: 4,
                place: 0,
                place_extra: 0,
                template: tmpl,
                key: NONE,
                spec: 0,
                complete: 0,
                params: vec![
                    (DeductionParamKind::Default as u8, vec![]),
                    (DeductionParamKind::Pack as u8, vec![valid_expr]),
                ],
            },
        ];
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));

        let check_bad = |why: &str, bad: Image| {
            let bytes = encode(&bad);
            assert!(decode(&bytes).is_err(), "expected rejection for: {why}");
            assert!(decode_with(&bytes, false).is_ok(), "skip must still pass for: {why}");
        };

        let mut bad = img.clone();
        table(&mut bad).keys_on = false;
        table(&mut bad).keys.clear();
        table(&mut bad).place_attempts.clear();
        table(&mut bad).place_incomplete.clear();
        check_bad("deduction_inputs present with keys_on=false", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].place_tag = 9;
        check_bad("bad place tag", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].place = 999;
        check_bad("place out of range", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].place_tag = 3;
        table(&mut bad).deduction_inputs[0].place = 3;
        table(&mut bad).deduction_inputs[0].key = 3;
        check_bad("self-link Subst(3) -> key 3", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].key = 999;
        check_bad("key out of range", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].template = LEX_TU;
        check_bad("template is LEX_TU", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].complete = 2;
        check_bad("complete > 1", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].params[1].0 = 99;
        check_bad("unknown DeductionParamKind", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].params[1].1 = vec![9999];
        check_bad("operand expr out of range", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].params[1].1.clear();
        check_bad("Deduced with empty operands", bad);

        let mut bad = img.clone();
        table(&mut bad).deduction_inputs[0].params[0].0 = DeductionParamKind::Default as u8;
        check_bad("complete=1 with Default param", bad);
    }

    #[test]
    fn quiet_selection_gaps_survive_bmi_import() {
        use kiln_abi::Target;
        use kiln_ast::{Ast, types::TypeContext};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let main = sm.add_virtual("quiet_gap.cppm", "\n".into()).unwrap();
        let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let sema = || {
            let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
            let mut ast =
                Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
            ast.written_refs.set_on(true);
            ast.written_refs.set_keys_on(true);
            Sema::for_target(ast, &diag, target)
        };

        let mut producer = sema();
        producer.ast.written_refs.add_suspended_instantiations(2);
        let mut writer = Writer::new(&producer, main, false).unwrap();
        writer.refs_section().unwrap();
        (writer.img.files, writer.img.slocs) = writer.lt.into_inner().finish();
        let bytes = encode(&writer.img);
        assert!(decode(&bytes).is_ok());

        let mut consumer = sema();
        consumer.ast.written_refs.add_suspended_instantiations(1);
        consumer.load_module_image("quiet_gap.pcm", &bytes, &[main], sm.loc(main, 0), false);
        assert_eq!(diag.error_count(), 0);
        assert_eq!(consumer.ast.written_refs.suspended_instantiations(), 3);
    }
}
