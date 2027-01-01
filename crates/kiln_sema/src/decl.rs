//! Declarations ([dcl], [basic.def], spec/sema.md §4): decl-specifiers and
//! declarators to types, variables, functions, fields, typedefs, tags,
//! enumerators, namespaces, linkage specifications, `static_assert` and
//! attributes.

use crate::class::SpecialKind;
use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
use kiln_ast::decl::{
    Access, ConstexprKind, DeclFlags, DeclKind, DeclMisc, Defaulted, DefinitionBits, EnumData,
    FieldData, FnSpec, FnStorage, FriendKind, LinkageLang, TagKind, TlsKind, VarSpec, VarStorage,
};
use kiln_ast::expr::{CastKind, ExprKind};
use kiln_ast::ids::RawId;
use kiln_ast::lookup::LookupFlags;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::types::{
    AutoKeyword, BuiltinType, ExcSpec, FuncInfo, ParamAbi, Quals, RefQual, TagKeyword, TypeFlags,
    TypeView,
};
use kiln_ast::{AttrId, DeclHead, DeclId, ExprId, QualType, StmtId, StringLitId};
use kiln_diag::{DiagId, FixIt};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use crate::class::ClassBuild;
use crate::constfold;
use crate::conv::{self, ConvCtx};
use crate::declspec::{
    Chunk, DeclSite, DeclSpec, Declarator, DeclaratorContext, DefaultArg, ParamInfo, Sign,
    SpecialName, StorageSpec, TypeSpecKind, Width,
};
use crate::init::Initializer;
use crate::kind_conflict::{NewForm, NewKind};
use crate::local_friend::LocalFriend;
use crate::lookup::{LookupKind, is_tag_kind, is_type_kind};
use crate::overload::redecl::NewFn;
use crate::qualified_decl::QualifiedDecl;
use crate::scope::{Ns, Scope, ScopeKind};
use crate::templ::written::WrittenKey;
use crate::type_diff::DiffArgs as _;
use crate::vector::VectorAttrPos;
use crate::{Sema, target};
use kiln_ast::templates::is_template_kind;
use kiln_ast::written_refs::{ElaboratedOutcome, ElaboratedUse, REF_DEPENDENT, RefUdirPath};
use kiln_oven::{EvalContext, EvalKind};

/// Result of rebuilding a nested-name-specifier in the current instantiation
/// ([`Sema::rebuild_ci_nns_info`]).
#[derive(Clone, Copy, Debug)]
pub(crate) enum CiNns {
    /// The qualifier names an entered current instantiation or a concrete
    /// (non-dependent) class or enumeration whose members can be looked up now,
    /// paired with the rebuilt specifier to keep on the resulting node.
    Lookup(DeclId, kiln_ast::ids::NnsId),
    /// The qualifier was rebuilt to a still-dependent specifier (for example a
    /// member alias of a dependent type, an unentered dependent member class,
    /// or a dependent member template-id).
    Dependent(kiln_ast::ids::NnsId),
    /// Rebuilding a component failed with a diagnostic (for example an
    /// ambiguous dependent `using typename` member of the current
    /// instantiation).
    Error,
}

impl CiNns {
    pub(crate) const fn nns(self) -> Option<kiln_ast::ids::NnsId> {
        match self {
            Self::Lookup(_, n) | Self::Dependent(n) => Some(n),
            Self::Error => None,
        }
    }
}

/// Result of rebuilding `Q::template M<A...>` in the current instantiation
/// ([`Sema::rebuild_ci_member_template_id`]).
#[derive(Clone, Copy, Debug)]
enum CiMemberTemplate {
    /// `Q` resolved and `M` named a member class or alias template; holds the
    /// rebuilt specialization type and rebuilt qualifier `Q`.
    Resolved(QualType, kiln_ast::ids::NnsId),
    /// `Q::template M<A...>` stayed dependent, with rebuilt `Q` and/or `A...`.
    Dependent(QualType, kiln_ast::ids::NnsId),
    /// Rebuilding `Q`, `M`, or `A...` failed with a diagnostic.
    Error,
}

/// A function parameter's default after merging its redeclarations.
#[derive(Clone, Copy, Debug)]
pub(crate) enum MergedDefault {
    None,
    Parsed(ExprId),
    /// The pattern function and its parameter used for lazy substitution.
    Deferred(DeclId, DeclId),
}

impl MergedDefault {
    fn exists(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// The rule a class or enumeration definition breaks
/// ([`Sema::diag_type_defined_in`]; spec/sema.md §4.4.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TagDefinedIn {
    /// A type-specifier-seq ([dcl.type.general]/3).
    TypeSpecifier,
    /// An enumerator's initializer (clang's `err_type_defined_in_enum`).
    Enum,
    /// A parameter type ([dcl.fct]/17).
    ParamType,
    /// A function's result type ([dcl.fct]/17).
    ResultType,
    /// A condition ([stmt.pre]/5).
    Condition,
    /// The type-id of an alias template ([dcl.type.general]/3).
    AliasTemplate,
}

/// How a class or enumeration name is used ([dcl.type.elab],
/// [class.pre], [dcl.enum]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TagUse {
    /// `struct S *p;`: refers to (or forward-declares) `S`.
    Reference,
    /// `struct S;` or `enum E : int;`: declares `S` in the current scope.
    Declaration,
    /// `struct S { ... }`: defines `S`.
    Definition,
    /// `friend class S;` ([dcl.type.elab]/4, [class.friend]/11): refers to
    /// `S`, else declares it in the innermost enclosing namespace without
    /// making it visible (WP-066b; until then reported unsupported and
    /// treated as [`TagUse::Reference`]).
    Friend,
}

/// Caller context when [`Sema::act_on_tag_impl`] performs a `TagUse::Reference`
/// lookup: a normal elaborated-type-specifier, a qualified friend tag
/// (`TUK_Friend`, carrying the out-slot for any using-shadow), or an explicit
/// instantiation's tag lookup (`[extern] template struct N::S;`, which emits no
/// deprecation warning).
enum TagRefMode<'a> {
    Normal,
    Friend(&'a mut Option<DeclId>),
    ExplicitInst,
}

/// Outcome of matching a namespace-qualified friend function (template)
/// against declarations in its qualifier namespace ([dcl.meaning.general]/2,
/// [namespace.udecl]/10; WP-3825).
enum QualifiedFriendMatch {
    /// Matched a unique corresponding declaration in one target scope.
    Matched(DeclId),
    /// Found no matching declaration (caller reports `sema_friend_def_no_match`).
    None,
    /// Already diagnosed (using-declaration target or target-scope ambiguity).
    Diagnosed,
}

/// What a qualified friend function is matched against in a namespace when
/// it may name a function template specialization
/// ([`Sema::qualified_ns_friend_templates`]).
pub(crate) enum NsFriendTemplates {
    /// It redeclares this non-template function ([temp.friend]/1.2).
    Function(DeclId),
    /// It would redeclare the second declaration, which the first, a
    /// using-declaration's shadow, names ([namespace.udecl]/10).
    Using(DeclId, DeclId),
    /// The function templates to deduce from, none at all included.
    Templates(Vec<DeclId>),
}

/// The bound on [`ClassifyMemo`]'s entries: the table is cleared when
/// full, so it never holds more than this many results.
const CLASSIFY_MEMO_MAX: usize = 4096;

/// Normalized type key for O(1) lookup of an existing class template
/// specialization during read-only parser lookahead (WP-4150).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LookaheadTypeKey {
    /// Canonical non-pointer, non-reference type (carrying top-level cv-quals).
    Exact(QualType),
    /// Canonical `pointee * quals`.
    Pointer { pointee: Box<Self>, quals: u8 },
    /// Canonical `pointee &`.
    LValueRef(Box<Self>),
    /// Canonical `pointee &&`.
    RValueRef(Box<Self>),
}

/// Normalized template argument key for [`SpecLookaheadEntry`] (WP-4150).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LookaheadArgKey {
    Int(i128),
    Type(LookaheadTypeKey),
}

/// Incremental per-template index of existing specializations keyed by
/// normalized lookahead arguments (including prefixes whose omitted trailing
/// arguments equal their defaults via `SpecInfo::defaulted`, WP-4150).
#[derive(Debug, Default)]
pub(crate) struct SpecLookaheadEntry {
    /// Number of entries in `ast.templates.specs_of(tmpl_first)` already scanned.
    scanned: usize,
    /// Map from normalized argument tuple to the specialization's first `DeclId`.
    by_args: kiln_source::fx::FxHashMap<Box<[LookaheadArgKey]>, DeclId>,
}

/// Aggregated classification of a member `name` across specialized definitions
/// of a pattern member class `q` (WP-4150).
#[derive(Clone, Copy, Debug)]
pub(crate) enum PatternMemberSpecClass {
    /// All specialized member classes declaring `name` agree on this kind.
    Unique { class: NameClass, owner_ctx: DeclId },
    /// Two specialized member classes disagree on `name`'s [`NameClass`] kind.
    Conflict,
}

/// Maximum direct + folded-ancestor members in a [`SmallBaseSummary`] before a
/// base record becomes a shared checkpoint (WP-4133, WP-4197).
const SMALL_BASE_MEMBER_LIMIT: usize = 8;

/// Maximum large-base checkpoints referenced by a [`SmallBaseSummary`].
const SMALL_BASE_CHECKPOINT_LIMIT: usize = 2;

/// Hard entry cap on [`SharedSpecBaseIndex::memo`] so pathological distinct-name
/// queries across deep base chains remain strictly bounded in memory.
const MAX_SHARED_BASE_MEMO: usize = 32_768;

/// Compact folded summary for a base class with few reachable members
/// (WP-4133, WP-4197).
#[derive(Debug, Clone)]
struct SmallBaseSummary {
    /// Direct + small-ancestor members folded with their owning record `DeclId`.
    members: Vec<(Symbol, PatternMemberSpecClass)>,
    /// Deduplicated large-base checkpoints reachable from this base.
    large_bases: Vec<DeclId>,
}

/// Shared, immutable-once-built member index for one completed non-dependent
/// base `CXXRecord` definition (WP-4133, WP-4197).
#[derive(Debug)]
struct SharedSpecBaseRecord {
    /// Direct members of this base (including unscoped enumerators, excluding friends).
    own_members: kiln_source::fx::FxHashMap<Symbol, NameClass>,
    /// Direct non-dependent base class definitions of this base.
    direct_bases: Vec<DeclId>,
    /// Folded summary when this base is small; `None` when it is a shared
    /// checkpoint queried lazily via [`SharedSpecBaseIndex::memo`].
    small_summary: Option<SmallBaseSummary>,
    /// True if this record or any transitive base still had an undefined or
    /// still-being-defined opaque unscoped member enum when scanned (so
    /// out-of-class enumerators might be added later; callers conservatively
    /// fall back to real scope annotation).
    has_undefined_opaque_enum: bool,
}

/// Shared per-base-record index reused across all class templates and pattern
/// member classes, keeping memory and lookup time O(total decls + queries) even
/// when N templates inherit from one M-member base or from levels of an N-deep
/// base chain (WP-4133, WP-4197).
#[derive(Debug, Default)]
pub(crate) struct SharedSpecBaseIndex {
    records: kiln_source::fx::FxHashMap<DeclId, SharedSpecBaseRecord>,
    /// Union of every member name declared in any indexed base record; lets
    /// queries for absent names return `None` in O(1) without walking chains.
    all_names: kiln_source::fx::FxHashSet<Symbol>,
    /// Names that have walked at least one base hop in a large-base lookup.
    /// Intermediate `(bdef, name)` entries are only persisted into `memo` once
    /// the same name has walked a second time (2-hit filter), preventing O(N^2)
    /// cache blowup when N templates query N distinct names on an N-deep chain.
    walked_names: kiln_source::fx::FxHashSet<Symbol>,
    /// Bounded lazy memo of transitive `(bdef, name)` lookups across large
    /// checkpoints (capped at [`MAX_SHARED_BASE_MEMO`]).
    memo: kiln_source::fx::FxHashMap<(DeclId, Symbol), Option<PatternMemberSpecClass>>,
}

/// Incremental per-template index of members defined inside explicit
/// specializations, partial specializations, and explicit member class
/// specializations (WP-4150).
#[derive(Debug, Default)]
pub(crate) struct PatternMemberTemplateState {
    /// Number of entries in `ast.templates.specs_of(tmpl_first)` already scanned.
    specs_scanned: usize,
    /// Number of entries in `ast.templates.partials_of(tmpl_first)` already scanned.
    partials_scanned: usize,
    /// Specialized member class definitions already indexed (idempotency guard).
    indexed_defs: kiln_source::fx::FxHashSet<DeclId>,
    /// `(pattern_member_first, member_name) -> aggregated classification`
    /// across specialized defs and folded small bases.
    members: kiln_source::fx::FxHashMap<(DeclId, Symbol), PatternMemberSpecClass>,
    /// Direct non-dependent base definitions already attached for `pattern_member_first`.
    seen_bases: kiln_source::fx::FxHashMap<DeclId, kiln_source::fx::FxHashSet<DeclId>>,
    /// Deduplicated large-base checkpoints attached for `pattern_member_first`.
    large_bases: kiln_source::fx::FxHashMap<DeclId, Vec<DeclId>>,
    /// Membership set for `large_bases`.
    large_bases_set: kiln_source::fx::FxHashMap<DeclId, kiln_source::fx::FxHashSet<DeclId>>,
    /// Incremental per-`(pattern_member_first, name)` query cache over `large_bases`:
    /// `(bases_checked, aggregated_result)`.
    large_query_cache:
        kiln_source::fx::FxHashMap<(DeclId, Symbol), (usize, Option<PatternMemberSpecClass>)>,
    /// Pattern member classes whose explicit/partial specialization has a
    /// dependent base class.
    has_dep_base: kiln_source::fx::FxHashSet<DeclId>,
}

/// Incremental index of specialized pattern-member classes, keyed by enclosing
/// primary `ClassTemplate`'s first `DeclId` (WP-4150).
#[derive(Debug, Default)]
pub(crate) struct PatternMemberIndex {
    pub(crate) by_template: kiln_source::fx::FxHashMap<DeclId, PatternMemberTemplateState>,
}

/// Incremental per-template index of members defined inside explicit and
/// partial specializations of a `ClassTemplate` (including specializations of
/// a member class template reached through specializations of its enclosing
/// class template; WP-4133, WP-4197).
#[derive(Debug, Default)]
pub(crate) struct TemplateSpecState {
    /// Number of entries in `ast.templates.specs_of(tmpl_first)` already scanned.
    specs_scanned: usize,
    /// Number of entries in `ast.templates.partials_of(tmpl_first)` already scanned.
    partials_scanned: usize,
    /// When `tmpl_first` is a member class template of an enclosing primary
    /// class template, how many specs/partials of that enclosing template have
    /// been scanned for member-template specializations.
    outer_specs_scanned: usize,
    outer_partials_scanned: usize,
    /// Specialized class definitions already indexed (idempotency guard).
    indexed_defs: kiln_source::fx::FxHashSet<DeclId>,
    /// `member_name -> aggregated classification` across specialized defs and
    /// folded small bases.
    members: kiln_source::fx::FxHashMap<Symbol, PatternMemberSpecClass>,
    /// Direct non-dependent base definitions already attached to this template.
    seen_bases: kiln_source::fx::FxHashSet<DeclId>,
    /// Deduplicated large-base checkpoints attached to this template.
    large_bases: Vec<DeclId>,
    /// Membership set for `large_bases`.
    large_bases_set: kiln_source::fx::FxHashSet<DeclId>,
    /// Incremental per-`name` query cache over `large_bases`:
    /// `(bases_checked, aggregated_result)`.
    large_query_cache: kiln_source::fx::FxHashMap<Symbol, (usize, Option<PatternMemberSpecClass>)>,
    /// Whether any specialized def has a dependent base class.
    has_dep_base: bool,
}

/// Incremental index of specialized class-template members, keyed by the
/// `ClassTemplate`'s first `DeclId` (WP-4133, WP-4197).
#[derive(Debug, Default)]
pub(crate) struct TemplateSpecMemberIndex {
    pub(crate) by_template: kiln_source::fx::FxHashMap<DeclId, TemplateSpecState>,
}

/// [`Sema::classify_name`]'s memo: (name, qualifier, nested-name lookup)
/// to the class, valid while [`Sema::lookup_stamp`] is `stamp`.
#[derive(Debug, Default)]
pub(crate) struct ClassifyMemo {
    stamp: u64,
    map: kiln_source::fx::FxHashMap<(Symbol, Option<DeclId>, bool), NameClass>,
    /// Namespace declarations are indexed as the AST grows, independent of
    /// the stamp for the currently visible bindings.
    pub(crate) namespaces: crate::lookup::NamespaceNameIndex,
    /// Memo for [`Sema::subobjects_have_constexpr_dtor`] in C++20 (WP-3948),
    /// keyed by completed class definition `DeclId`, so deep multi-field
    /// class DAGs stay linear instead of exponential. Kept inside this
    /// already-rebuilt memo so the PCH snapshot schema is unchanged.
    pub(crate) subobjects_constexpr_dtor: kiln_source::fx::FxHashMap<DeclId, bool>,
    /// Incremental O(1) index for [`Sema::existing_spec_for_lookahead_args`]
    /// (WP-4150), kept inside this already-rebuilt memo so PCH/BMI schemas
    /// stay unchanged.
    pub(crate) spec_lookahead: kiln_source::fx::FxHashMap<DeclId, SpecLookaheadEntry>,
    /// Incremental O(1) index for [`Sema::classify_pattern_member_in_specs`]
    /// (WP-4150), kept inside this already-rebuilt memo so PCH/BMI schemas
    /// stay unchanged.
    pub(crate) pattern_members: PatternMemberIndex,
    /// Incremental O(1) index for [`Sema::query_template_spec_members`]
    /// (WP-4133, WP-4197), kept inside this already-rebuilt memo so PCH/BMI
    /// schemas stay unchanged.
    pub(crate) template_spec_members: TemplateSpecMemberIndex,
    /// Shared per-base-record index reused by `pattern_members` and
    /// `template_spec_members` (WP-4133, WP-4197).
    pub(crate) shared_spec_bases: SharedSpecBaseIndex,
}

/// What a name denotes, for the parser's decisions
/// ([basic.lookup], clang's `Sema::ClassifyName`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NameClass {
    /// A type-name (typedef, class or enumeration) with its type.
    Type(QualType, DeclId),
    /// A namespace.
    Namespace(DeclId),
    /// A variable, function, enumerator, ...
    Value(DeclId),
    /// Nothing was found.
    Undeclared,
    /// A class template, alias template or template template parameter
    /// ([temp.names]/3): `<` starts its template arguments.
    TypeTemplate(DeclId),
    /// A variable template.
    VarTemplate(DeclId),
    /// A function template (one of the declarations found is one).
    FunctionTemplate(DeclId),
    /// A concept ([temp.concept]).
    Concept(DeclId),
    /// An undeclared name the parser treats as a template name
    /// ([temp.names]/3.3: followed by `<` in a function call). Produced
    /// by the parser, never by [`Sema::classify_name`].
    UndeclaredTemplate,
    /// A name after a dependent qualifier ([temp.dep.type]/6): its
    /// meaning is known only at instantiation.
    Dependent,
}

/// A simple type parsed read-only during parser lookahead to match an
/// already-defined class template specialization without instantiating.
#[derive(Clone, Debug)]
pub enum LookaheadType {
    /// An existing type (`QualType`: builtin, record, enum, typedef/alias).
    Exact(QualType),
    /// `pointee * [const] [volatile]`.
    Pointer {
        /// Pointee type.
        pointee: Box<Self>,
        /// CV-qualifiers on the pointer itself.
        quals: Quals,
    },
    /// `pointee &`.
    LValueRef(Box<Self>),
    /// `pointee &&`.
    RValueRef(Box<Self>),
    /// CV-qualified inner type.
    Qualified {
        /// Underlying type.
        inner: Box<Self>,
        /// CV-qualifiers applied to `inner`.
        quals: Quals,
    },
}

/// A simple template argument parsed read-only during parser lookahead.
#[derive(Clone, Debug)]
pub enum LookaheadArg {
    /// An integer or boolean non-type template argument value.
    Int(i128),
    /// A type template argument.
    Type(LookaheadType),
}

/// An attribute argument.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AttrArg {
    /// An expression (or string literal).
    Expr(ExprId),
    /// A type-id (`alignas(T)`).
    Type(QualType),
    /// The leading identifier of an attribute whose first parameter is
    /// one (`enum_extensibility(open)`; clang `attributeHasIdentifierArg`).
    Ident(Symbol, Loc),
    /// `availability`'s parsed clause (WP-4306): the canonical platform,
    /// its location, and the list of its `kiln_ast::availability` words.
    Availability(Symbol, Loc, kiln_ast::ListId),
}

/// The state of an enumeration whose body is being processed.
#[derive(Clone, Debug)]
pub struct EnumBuild {
    pub(crate) decl: DeclId,
    /// The context current where the definition began, restored at `}` (WP-3874).
    outer: DeclId,
    /// The fixed underlying type, if any.
    fixed: Option<QualType>,
    /// The value of the previous enumerator.
    last: Option<i128>,
    enumerators: Vec<(DeclId, i128)>,
    /// The type of each enumerator before the closing brace
    /// ([dcl.enum]/5): a reference to an enumerator inside the body has
    /// it.
    pre_types: Vec<(DeclId, QualType)>,
}

/// The parameters declared so far in a parameter-declaration-clause
/// being parsed ([`Sema::act_on_start_prototype`]).
#[derive(Clone, Debug, Default)]
pub struct PrototypeFrame {
    /// The scope depth when the clause opened: its parameters are found
    /// before the scopes below it ([basic.scope.param]).
    pub(crate) depth: usize,
    /// The named parameters, in order.
    pub(crate) params: Vec<(Symbol, DeclId)>,
    /// The number of parameters declared so far.
    pub(crate) index: usize,
    /// C: the named tags declared in the clause (C23 6.2.1p4,
    /// [`Sema::c_declare_proto_tag`]).
    pub(crate) tags: Vec<(Symbol, DeclId)>,
    /// C: the enumerations defined in the clause, named or not, and the
    /// enumerators they declare: like their tags these have prototype
    /// scope (C23 6.2.1p4, [`Sema::c_declare_proto_enumerator`]).
    pub(crate) enums: Vec<DeclId>,
    pub(crate) enumerators: Vec<(Symbol, DeclId)>,
}

/// An active qualified declarator scope entered by
/// [`Sema::act_on_enter_declarator_scope`].
#[derive(Clone, Debug)]
pub(crate) struct DeclaratorScope {
    /// The qualifier context entered (`self.ctx` while active).
    pub(crate) ctx: DeclId,
    /// `self.scopes.len()` when this scope was pushed.
    pub(crate) depth: usize,
    /// The `self.ctx` saved on entry and restored on exit.
    pub(crate) saved_ctx: DeclId,
    /// Prototype `ParmVar`s created while this scope was active (WP-4018).
    pub(crate) params: Vec<DeclId>,
    /// True when entered for a qualified friend declarator
    /// (`[basic.lookup.unqual]/6`), where lookup searches the qualifier
    /// without moving the declaration's target scope (WP-3868, WP-4055).
    pub(crate) friend: bool,
}

pub(crate) fn sym_str(s: &Sema<'_, '_>, sym: Symbol) -> String {
    s.ast.symbols().as_str(sym).to_string()
}

impl Sema<'_, '_> {
    /// True if `ds` names no type and that makes the declaration
    /// invalid: always, except under C89/C99/C11/C17 implicit `int`
    /// (C89 3.5.2), where the declaration is a valid `int` one.
    pub(crate) fn untyped_invalid(&self, ds: &DeclSpec) -> bool {
        !ds.has_type_specifier() && (!self.is_c() || self.c_at_least(kiln_lex::CStd::C23))
    }

    // -- types ----------------------------------------------------------------

    /// The type named by the type-specifiers of `ds` ([dcl.type.simple]),
    /// cv-qualified.
    pub fn type_from_declspec(&mut self, ds: &DeclSpec) -> QualType {
        self.type_from_declspec_at(ds, ds.loc)
    }

    /// [`Self::type_from_declspec`], reporting a missing type specifier
    /// at `loc` (clang uses the first declarator's name).
    /// `[unsigned] short|long|long long [int]` ([dcl.type.simple]).
    fn int_declspec_type(width: Width, unsigned: bool) -> QualType {
        match (width, unsigned) {
            (Width::Short, false) => QualType::SHORT,
            (Width::Short, true) => QualType::USHORT,
            (Width::Long, false) => QualType::LONG,
            (Width::Long, true) => QualType::ULONG,
            (Width::LongLong, false) => QualType::LONGLONG,
            (Width::LongLong, true) => QualType::ULONGLONG,
            (Width::None, false) => QualType::INT,
            (Width::None, true) => QualType::UINT,
        }
    }

    /// A declaration without a type specifier: C89 3.5.2 implicit `int`
    /// (a constraint violation from C99, clang 19: an error by default;
    /// gone in C23), otherwise "a type specifier is required".
    fn missing_type_specifier(&mut self, loc: Loc) {
        let id = if !self.is_c() || self.c_at_least(kiln_lex::CStd::C23) {
            DiagId::parse_missing_type_specifier
        } else if self.c_at_least(kiln_lex::CStd::C99) {
            DiagId::sema_c_implicit_int_c99
        } else {
            DiagId::sema_c_implicit_int
        };
        self.error(id, loc);
    }

    /// `_Decimal32`/`64`/`128` (clang `ConvertDeclSpecToType`):
    /// `err_decimal_unsupported` at the keyword, and the declarator is
    /// invalid.
    fn decimal_unsupported(&mut self, ds: &DeclSpec, loc: Loc) -> QualType {
        // `DeclSpec::Finish` rejects the `_Complex` first.
        if let Some(cloc) = ds.complex
            && !ds.invalid
        {
            let msg = self.diag(DiagId::sema_invalid_complex_spec, cloc).arg(ds.base.spelling());
            self.emit(msg);
        }
        self.error(DiagId::sema_decimal_unsupported, ds.base_loc.unwrap_or(loc));
        QualType::ERROR
    }

    /// C99 6.2.5p11 `_Imaginary`: clang checks it as `_Complex` (an
    /// invalid one is dropped silently), then reports it at the keyword
    /// and goes on with the real type.
    fn imaginary_of_declspec(&mut self, ds: &DeclSpec, base: QualType, cloc: Loc) -> QualType {
        if self.complex_of_declspec(ds, base, cloc) != base {
            self.error(DiagId::sema_imaginary_not_supported, cloc);
        }
        base
    }

    /// C++11 added `long long` ([basic.fundamental]/2); before it clang's
    /// `ext_cxx11_longlong`, once per declarator, at the first `long`.
    /// Returns the integer type of `ds`.
    fn cxx98_long_long(&mut self, ds: &DeclSpec, loc: Loc, unsigned: bool) -> QualType {
        if ds.width == Width::LongLong && self.std < kiln_lex::Std::Cxx11 && !self.is_c() {
            self.error(DiagId::pp_long_long_ext, ds.width_loc.unwrap_or(loc));
        }
        Self::int_declspec_type(ds.width, unsigned)
    }

    pub fn type_from_declspec_at(&mut self, ds: &DeclSpec, loc: Loc) -> QualType {
        let unsigned = ds.sign == Sign::Unsigned;
        let base = match ds.base {
            TypeSpecKind::None
                if ds.complex.is_some() && ds.width == Width::None && ds.sign == Sign::None =>
            {
                // clang `DeclSpec::Finish`: `ext_plain_complex`.
                self.error(DiagId::sema_plain_complex, ds.complex.unwrap_or(loc));
                QualType::DOUBLE
            }
            TypeSpecKind::None if !ds.has_type_specifier() => {
                if !ds.invalid {
                    self.missing_type_specifier(loc);
                }
                QualType::INT
            }
            TypeSpecKind::None | TypeSpecKind::Int => self.cxx98_long_long(ds, loc, unsigned),
            TypeSpecKind::Void => QualType::VOID,
            TypeSpecKind::Bool => QualType::BOOL,
            TypeSpecKind::Char => match ds.sign {
                Sign::None => QualType::CHAR,
                Sign::Signed => QualType::SCHAR,
                Sign::Unsigned => QualType::UCHAR,
            },
            TypeSpecKind::WChar => QualType::WCHAR,
            TypeSpecKind::Char8 => QualType::CHAR8,
            TypeSpecKind::Char16 => QualType::CHAR16,
            TypeSpecKind::Char32 => QualType::CHAR32,
            TypeSpecKind::Int128 => {
                if unsigned {
                    QualType::UINT128
                } else {
                    QualType::INT128
                }
            }
            TypeSpecKind::Float => QualType::FLOAT,
            TypeSpecKind::Double => {
                if ds.width == Width::Long {
                    QualType::LONGDOUBLE
                } else {
                    QualType::DOUBLE
                }
            }
            TypeSpecKind::Float128 => QualType::FLOAT128,
            TypeSpecKind::Float16 => QualType::FLOAT16,
            TypeSpecKind::Float32 => QualType::FLOAT32,
            TypeSpecKind::Float64 => QualType::FLOAT64,
            TypeSpecKind::StdFloat128 => QualType::STD_FLOAT128,
            TypeSpecKind::Float32x => QualType::FLOAT32X,
            TypeSpecKind::Float64x => QualType::FLOAT64X,
            TypeSpecKind::BFloat16 => QualType::BFLOAT16,
            TypeSpecKind::Fp16 => QualType::HALF,
            TypeSpecKind::Decimal32 | TypeSpecKind::Decimal64 | TypeSpecKind::Decimal128 => {
                return self.decimal_unsupported(ds, loc);
            }
            // [dcl.type.auto.deduct]/4 (clang
            // `err_decltype_auto_cannot_be_combined`).
            TypeSpecKind::DecltypeAuto if !ds.cv.is_empty() => {
                self.error(
                    DiagId::sema_decltype_auto_cannot_be_combined,
                    ds.type_loc.unwrap_or(loc),
                );
                return QualType::ERROR;
            }
            TypeSpecKind::Auto | TypeSpecKind::DecltypeAuto | TypeSpecKind::GnuAutoType => {
                let kw = match ds.base {
                    TypeSpecKind::Auto => AutoKeyword::Auto,
                    TypeSpecKind::DecltypeAuto => AutoKeyword::DecltypeAuto,
                    _ => AutoKeyword::GnuAutoType,
                };
                let (c, args) = match &ds.auto_constraint {
                    Some((c, a)) if a.is_empty() => (Some(*c), None),
                    Some((c, a)) => (Some(*c), Some(self.ast.types.arg_list(a))),
                    None => (None, None),
                };
                self.ast.types.auto_type(kw, None, c, args, false)
            }
            TypeSpecKind::Named => ds.named.unwrap_or(QualType::ERROR),
            // [dcl.type.simple] (C23 6.7.2, a clang extension in C++).
            TypeSpecKind::BitInt => match ds.bit_int_width {
                Some((w, _)) => self.build_bit_int_type(unsigned, w, ds.loc),
                None => QualType::ERROR,
            },
        };
        let base = match ds.complex {
            Some(cloc) if ds.imaginary => self.imaginary_of_declspec(ds, base, cloc),
            Some(cloc) => self.complex_of_declspec(ds, base, cloc),
            None => base,
        };
        // clang `BuildQualifiedType`: the `_Atomic` qualifier makes the
        // unqualified type atomic and keeps its qualifiers outside.
        let base = match ds.atomic_qual {
            Some(aloc) if self.ast.types.as_atomic(base).is_none() => {
                let q = self.ast.types.effective_quals(base);
                let un = if q.is_empty() { base } else { self.ast.types.unqualified(base) };
                match self.act_on_atomic_type(un, aloc) {
                    Some(t) if q.is_empty() => t,
                    Some(t) => self.ast.types.qualify(t, q),
                    None => QualType::ERROR,
                }
            }
            _ => base,
        };
        let cv = self.declspec_quals(ds, base);
        let ty = if cv.is_empty() { base } else { self.ast.types.qualify(base, cv) };
        if ds.nullability.is_empty() { ty } else { self.declspec_nullability(ds, ty) }
    }

    /// The cv-qualifiers of `ds` for the type `base`. C99 6.7.3p2 (clang
    /// `BuildQualifiedType`, `err_typecheck_invalid_restrict_not_pointer`):
    /// only a pointer or reference may be restrict-qualified; the
    /// qualifier is dropped (`__restrict int h();`, WP-371).
    fn declspec_quals(&mut self, ds: &DeclSpec, base: QualType) -> Quals {
        let cv = ds.cv;
        self.declspec_restrict_error = None;
        if let Some(rloc) = ds.cv_locs[2]
            && cv.contains(Quals::RESTRICT)
            && !self.restrict_ok(base)
        {
            let msg = self.diag(DiagId::sema_typecheck_invalid_restrict_not_pointer, rloc);
            let msg = msg.arg(self.ty_arg(base));
            self.emit(msg);
            self.declspec_restrict_error = Some((rloc, base));
            return cv - Quals::RESTRICT;
        }
        cv
    }

    /// A decl-specifier `__restrict` on the `auto` (or `C auto`) of a
    /// parameter, before it becomes an invented template parameter
    /// ([dcl.fct]/22): as for a variable's placeholder, "restrict requires
    /// a pointer or reference ('auto' is invalid)" at the qualifier, which
    /// is dropped (clang checks the decl-specifier before inventing the
    /// parameter; WP-1091).
    pub fn reject_placeholder_restrict(&mut self, ds: &mut DeclSpec) {
        let Some(rloc) = ds.cv_locs[2] else { return };
        if !ds.cv.contains(Quals::RESTRICT) || ds.base != TypeSpecKind::Auto {
            return;
        }
        let (c, args) = match &ds.auto_constraint {
            Some((c, a)) if a.is_empty() => (Some(*c), None),
            Some((c, a)) => (Some(*c), Some(self.ast.types.arg_list(a))),
            None => (None, None),
        };
        let t = self.ast.types.auto_type(AutoKeyword::Auto, None, c, args, false);
        let msg = self.diag(DiagId::sema_typecheck_invalid_restrict_not_pointer, rloc);
        let msg = msg.arg(self.ty_arg(t));
        self.emit(msg);
        ds.cv = ds.cv - Quals::RESTRICT;
    }

    /// The `__restrict` error the decl-specifier-seq whose type was formed
    /// last reported, if any: the parser repeats it
    /// ([`Sema::report_restrict_not_pointer`]) for each later declarator
    /// of the group (`__restrict int a, b;` is reported twice, as clang
    /// does; WP-379).
    pub fn take_declspec_restrict_error(&mut self) -> Option<(Loc, QualType)> {
        self.declspec_restrict_error.take()
    }

    /// "restrict requires a pointer or reference ('T' is invalid)" again
    /// at the `__restrict` of a decl-specifier-seq of type `T`, for a later
    /// declarator of its group (not deduplicated).
    pub fn report_restrict_not_pointer(&mut self, (rloc, base): (Loc, QualType)) {
        let msg = self.diag(DiagId::sema_typecheck_invalid_restrict_not_pointer, rloc);
        let msg = msg.arg(self.ty_arg(base)).allow_duplicate();
        self.emit(msg);
    }

    /// True if `restrict` may qualify `ty`: a pointer, reference or
    /// member pointer, or a type not known yet (dependent, a placeholder,
    /// an error).
    /// Whether `p` (or the template it describes) is in `(ctx, name)`'s
    /// lookup entry as an ordinary, non-ADL-only declaration: a friend
    /// redeclaring it is then visible too, otherwise it stays hidden
    /// ([namespace.memdef]/3; clang `Redeclarable::setPreviousDecl`
    /// carries `IDNS_Ordinary` over from the previous declaration).
    pub(crate) fn visible_to_ordinary(&self, ctx: DeclId, name: DeclName, p: DeclId) -> bool {
        let fp = self.ast.first(p);
        let ft = self.ast.described_template(p).map(|t| self.ast.first(t));
        self.ast.lookup_local(ctx, name).iter_with_flags().any(|(x, fl)| {
            !fl.contains(LookupFlags::ADL_ONLY) && {
                let fx = self.ast.first(x);
                fx == fp || Some(fx) == ft
            }
        })
    }

    /// Whether a parameter of function `f` has a default argument.
    pub(crate) fn has_own_default_arg(&self, f: DeclId) -> bool {
        self.ast.decls.function(f).is_some_and(|x| {
            self.ast.lists.iter::<DeclId>(x.params).any(|p| {
                self.ast.decls.param(p).is_some_and(|q| {
                    q.default_arg.is_some()
                        || q.flags & kiln_ast::decl::ParamData::DEFAULT_ARG_PENDING != 0
                })
            })
        })
    }

    /// A placeholder (`auto`, `C auto`) is no pointer: clang checks the
    /// decl-specifier before deduction, so `auto __restrict p = &i;` and
    /// `this auto __restrict self` are rejected (WP-1091).
    fn restrict_ok(&self, ty: QualType) -> bool {
        self.is_error_type(ty)
            || (self.is_dependent_type(ty) && !self.is_undeduced_auto(ty))
            || self.ast.types.is_pointer(ty)
            || self.ast.types.is_reference(ty)
            || self.ast.types.canonical_kind(ty) == kiln_ast::types::TypeKind::MemberPointer
    }

    /// `_Complex T` for the type `base` named by the other specifiers of
    /// `ds` (clang `DeclSpec::Finish`: a real floating or integer type).
    fn complex_of_declspec(&mut self, ds: &DeclSpec, base: QualType, cloc: Loc) -> QualType {
        let ok = matches!(
            ds.base,
            TypeSpecKind::None
                | TypeSpecKind::Int
                | TypeSpecKind::Char
                | TypeSpecKind::Float
                | TypeSpecKind::Double
                | TypeSpecKind::Float128
                | TypeSpecKind::Float16
                | TypeSpecKind::Float32
                | TypeSpecKind::Float64
                | TypeSpecKind::StdFloat128
                | TypeSpecKind::Float32x
                | TypeSpecKind::Float64x
        );
        // WP-365: GCC's `_Complex __bf16`, spelled directly or through a
        // type-name (libstdc++ `<complex>`'s `__complex__ decltype(0.0bf16)`
        // under `__STDCPP_BFLOAT16_T__`, which kiln predefines as GCC
        // does); clang 19 rejects both.
        let ok = ok
            || (matches!(ds.base, TypeSpecKind::BFloat16 | TypeSpecKind::Named)
                && self.ast.types.builtin(self.ast.types.canonical(base))
                    == Some(BuiltinType::BFloat16));
        if !ok {
            if !ds.invalid && !self.is_error_type(base) {
                // clang `DeclSpec::getSpecifierName(TST_typename)`.
                let name = match ds.base {
                    TypeSpecKind::Named => "type-name",
                    TypeSpecKind::Fp16 => "half",
                    // clang's printing policy: `bool` is a keyword in C23.
                    TypeSpecKind::Bool if self.is_c() && !self.c_at_least(kiln_lex::CStd::C23) => {
                        "_Bool"
                    }
                    b => b.spelling(),
                };
                let msg = self.diag(DiagId::sema_invalid_complex_spec, cloc).arg(name);
                self.emit(msg);
            }
            // clang drops the `_Complex` (`TSC_unspecified`) and goes on
            // with the base type.
            return base;
        }
        // clang `DeclSpec::Finish`: `ext_integer_complex` in C, at the
        // type specifier (none for an implied `int`).
        let int_like = matches!(ds.base, TypeSpecKind::Int | TypeSpecKind::Char)
            || (ds.base == TypeSpecKind::None
                && (ds.sign != Sign::None || ds.width != Width::None));
        if int_like && self.is_c() {
            let at = if ds.base == TypeSpecKind::None { None } else { ds.base_loc };
            self.error(DiagId::sema_integer_complex, at.unwrap_or(Loc::INVALID));
        }
        self.ast.types.complex(base)
    }

    /// True if `q` is the error type.
    pub fn is_error_type(&self, q: QualType) -> bool {
        self.ast.types.is_error(q)
    }

    /// True if `q` is an undeduced `auto`.
    pub fn is_undeduced_auto(&self, q: QualType) -> bool {
        matches!(self.ast.types.view(self.ast.types.canonical(q).ty()), TypeView::Auto { .. })
    }

    /// The base element type of `q` if it is an array of known bound,
    /// else `q` (clang's `getBaseElementType` in the variable and field
    /// completeness checks).
    pub(crate) fn bounded_array_element(&self, q: QualType) -> QualType {
        if matches!(self.ast.types.canonical_view(q), TypeView::ConstantArray(_)) {
            self.base_element(q)
        } else {
            q
        }
    }

    /// The type a non-static data member of type `q` requires complete
    /// (clang `CheckFieldDecl`): the element type of a bounded array, and
    /// of an array of unknown bound, which is a flexible array member
    /// (spec/sema.md §5.8, checked when the class is complete).
    pub(crate) fn field_complete_type(&self, q: QualType) -> QualType {
        match self.ast.types.canonical_view(q) {
            TypeView::IncompleteArray(e) => self.bounded_array_element(e),
            _ => self.bounded_array_element(q),
        }
    }

    /// True if `q` is a complete object type here (a class is incomplete
    /// until its closing brace).
    pub fn is_complete(&self, q: QualType) -> bool {
        // A dependent type is checked when instantiated ([temp.res.general]/6).
        if self.is_dependent_type(q) {
            return true;
        }
        if let Some(r) = self.ast.types.as_record(q) {
            let f = self.ast.first(r);
            if self.defining.iter().chain(&self.suspended_defining).any(|&d| self.ast.first(d) == f)
            {
                return false;
            }
        }
        if let Some(elem) = self.ast.types.element(q) {
            // A variable length array is complete (GNU extension).
            let vla = matches!(self.ast.types.canonical_view(q), TypeView::VariableArray { .. });
            if self.ast.types.is_array(q) && self.ast.types.array_size(q).is_none() && !vla {
                return false;
            }
            return self.is_complete(elem);
        }
        // One view for both: every use of a type comes through here.
        match self.ast.types.canonical_view(q) {
            TypeView::Atomic(v) => self.is_complete(v),
            view => target::is_complete_view(&self.ast, view),
        }
    }

    /// Whether `q` is an enumeration without a fixed underlying type whose
    /// enumerator list is being instantiated: incomplete until its closing
    /// brace ([dcl.enum]/6), so an object of it cannot be made.
    pub(crate) fn is_open_enum_instance(&self, q: QualType) -> bool {
        self.ast.types.as_enum(q).and_then(|e| self.ast.definition(e)).is_some_and(|def| {
            let data = self.ast.decls.enumeration(def);
            data.is_some_and(|x| x.flags & EnumData::OPEN_INSTANCE != 0)
        })
    }

    /// clang `GatherArgumentsForCall`: a parameter's type is complete when
    /// argument `a` initializes it, here for an enumeration in its own
    /// list ([`Sema::is_open_enum_instance`]). An overloaded operator in
    /// operator notation does not ask it, as in clang. False after a
    /// diagnostic.
    pub(crate) fn require_param_not_open_enum(&mut self, param: QualType, a: ExprId) -> bool {
        if !self.is_open_enum_instance(param) {
            return true;
        }
        let at = self.begin_loc(a);
        let msg = self.diag(DiagId::sema_init_incomplete_type, at).arg(self.ty_arg(param));
        self.emit(msg);
        false
    }

    /// An operator-function-id (literal-operator-id) declarator written
    /// with the `SpecialName::Operator` (`LiteralOperator`) form,
    /// rewritten into the `op_name` (`lit_suffix`) form every operator
    /// function other than a member `operator=` uses (`name` holds
    /// `operator`). `None` for any other declarator.
    pub(crate) fn operator_declarator(&self, d: &Declarator) -> Option<Declarator> {
        let mut c = d.clone();
        match d.special {
            Some((SpecialName::Operator(op), loc)) => {
                c.op_name = Some(op);
                c.name = Some((self.intern("operator"), loc));
            }
            Some((SpecialName::LiteralOperator(s), loc)) => {
                c.lit_suffix = Some(s);
                c.name = Some((self.intern("operator"), loc));
            }
            _ => return None,
        }
        c.special = None;
        Some(c)
    }

    pub(crate) fn declarator_name(&self, d: &Declarator) -> String {
        if let Some((sp, _)) = d.special {
            return match sp {
                SpecialName::Constructor(n) => sym_str(self, n),
                SpecialName::Destructor(n) => format!("~{}", sym_str(self, n)),
                SpecialName::Operator(op) => self.decl_name_str(DeclName::operator(op)),
                SpecialName::LiteralOperator(x) => format!("operator\"\"{}", sym_str(self, x)),
                SpecialName::Conversion(t) => format!("operator {}", self.ty_arg(t)),
                SpecialName::DeductionGuide(t) => self.decl_name_str(self.ast.decls.get(t).name()),
            };
        }
        d.name.map_or_else(|| "type name".to_owned(), |(n, _)| sym_str(self, n))
    }

    /// The `(` of a parameter-declaration-clause. Until the matching
    /// [`Sema::act_on_end_prototype`] (after the trailing return type),
    /// each parameter declared ([`Sema::act_on_prototype_param`]) is in
    /// scope ([basic.scope.param]): unqualified lookup finds it before
    /// the scope the declarator appears in ([`Sema::lookup_name`]).
    pub fn act_on_start_prototype(&mut self) {
        self.prototype_params.push(PrototypeFrame {
            depth: self.scopes.len(),
            params: Vec::new(),
            index: 0,
            tags: Vec::new(),
            enums: Vec::new(),
            enumerators: Vec::new(),
        });
    }

    /// Parameter `p` of the innermost parameter-declaration-clause, at its
    /// point of declaration (before its default argument,
    /// [basic.scope.pdecl]/1): creates its declaration (`p.decl`), which
    /// the function adopts ([`Sema::create_params`]).
    pub fn act_on_prototype_param(&mut self, p: &mut ParamInfo) {
        let Some(frame) = self.prototype_params.last() else { return };
        let idx = u16::try_from(frame.index).unwrap_or(u16::MAX);
        let name = p.name.map_or(DeclName::EMPTY, |(n, _)| DeclName::ident(n));
        let pack = matches!(self.ast.types.view(p.ty.ty()), TypeView::PackExpansion { .. });
        let mut flags = if pack { kiln_ast::decl::ParamData::PACK } else { 0 };
        if p.explicit_object.is_some() {
            flags |= kiln_ast::decl::ParamData::EXPLICIT_OBJECT;
        }
        // The prototype scopes enclosing this one (`ParamData::scope_depth`).
        let depth = self.prototype_params.len().saturating_sub(1) + self.requires_param_scopes;
        flags |= kiln_ast::decl::ParamData::scope_depth_flags(depth);
        let ctx = self.ctx;
        let pd = self.builder().prototype_param(ctx, name, p.loc, p.ty, idx, flags);
        if p.invalid {
            self.invalidate(pd);
        }
        self.unowned_params.insert(pd);
        if let Some(scope) = self.declarator_records.last_mut()
            && scope.ctx == ctx
        {
            scope.params.push(pd);
        }
        p.decl = Some(pd);
        if let Some(frame) = self.prototype_params.last_mut() {
            frame.index += 1;
            if let Some((n, _)) = p.name {
                frame.params.push((n, pd));
            }
        }
    }

    /// The innermost parameter named `name` of the
    /// parameter-declaration-clauses opened at scope depth `depth`
    /// ([basic.scope.param]).
    pub(crate) fn prototype_param_named(&self, depth: usize, name: Symbol) -> Option<DeclId> {
        self.prototype_params.iter().rev().filter(|f| f.depth == depth).find_map(|f| {
            let found = f.params.iter().rev().find(|e| e.0 == name);
            found.or_else(|| f.enumerators.iter().rev().find(|e| e.0 == name)).map(|e| e.1)
        })
    }

    /// The exception specification or trailing return type of a function
    /// declarator with cv-qualifiers `quals`, in a member-declaration
    /// when `member`: there `this` may appear, with type "pointer to cv
    /// `C`" ([expr.prim.this]/2; clang's `CXXThisScopeRAII`). Returns
    /// whether a `this` scope was entered, for
    /// [`Sema::act_on_end_this_scope`].
    pub fn act_on_start_this_scope(&mut self, member: bool, quals: Quals) -> bool {
        let class = if member && self.kind_of(self.ctx) == DeclKind::CXXRecord {
            self.ctx
        } else if let Some(s) = self.declarator_records.last()
            && s.depth == self.scopes.len()
            && self.kind_of(s.ctx) == DeclKind::CXXRecord
        {
            // After the declarator-id of an out-of-line member
            // (`auto S::f() -> decltype(this->v)`).
            s.ctx
        } else {
            return false;
        };
        if let Some(id) = self.ast.closure_lambda(class) {
            // A generic lambda's call operator declarator (`-> decltype(...)`,
            // `noexcept(...)`) sees the enclosing class's `this`, never the
            // closure's own ([expr.prim.this]/2, [expr.prim.lambda.closure]/12;
            // WP-4814).
            let Some(p) = self.closure_enclosing_this(class, id, false) else {
                return false;
            };
            self.nsdmi_this.push((class, p));
            return true;
        }
        let t = self.this_class_type(class);
        let p = self.this_pointer_type(t, quals);
        self.nsdmi_this.push((class, p));
        true
    }

    /// Leaves the scope [`Sema::act_on_start_this_scope`] entered.
    pub fn act_on_end_this_scope(&mut self, entered: bool) {
        if entered {
            self.nsdmi_this.pop();
        }
    }

    /// The end of the declarator part a parameter-declaration-clause
    /// scopes (see [`Sema::act_on_start_prototype`]).
    pub fn act_on_end_prototype(&mut self) {
        if let Some(mut f) = self.prototype_params.pop() {
            f.tags.append(&mut f.enumerators);
            self.c_end_proto_tags(f.tags);
        }
    }

    /// After a qualified declarator-id `N::name` (clang's
    /// `ActOnCXXEnterDeclaratorScope`): the rest of the declarator, its
    /// parameters, array bounds and trailing return type, is looked up in
    /// the scope of `N` and the contexts between it and the current one
    /// ([basic.lookup.unqual]/1, [dcl.meaning]). Returns what
    /// [`Sema::act_on_exit_declarator_scope`] leaves.
    pub fn act_on_enter_declarator_scope(&mut self, qual: DeclId) -> usize {
        self.enter_declarator_scope(qual, false)
    }

    fn enter_declarator_scope(&mut self, qual: DeclId, friend: bool) -> usize {
        let kind = self.kind_of(qual);
        if !matches!(kind, DeclKind::CXXRecord | DeclKind::Namespace) {
            return 0;
        }
        let n = if friend && kind == DeclKind::Namespace {
            if self.encloses(qual, self.ctx) {
                return 0;
            }
            self.scopes.push(Scope::new(ScopeKind::Namespace, Some(qual)));
            1
        } else {
            self.push_scopes_between(qual, self.ctx)
        };
        if n > 0 {
            // The current context is the qualifier's
            // (clang's `EnterDeclaratorContext`): `X<P...>::` names the
            // current instantiation there ([temp.dep.type]/1).
            let c = self.ast.definition(qual).unwrap_or(qual);
            self.declarator_records.push(DeclaratorScope {
                ctx: c,
                depth: self.scopes.len(),
                saved_ctx: self.ctx,
                params: Vec::new(),
                friend,
            });
            self.ctx = c;
        }
        n
    }

    /// The lookup scope for the part of `d` after its declarator-id.
    /// For a namespace-qualified friend, enter the nominated namespace
    /// without also entering its enclosing scopes ([basic.lookup.unqual]/6).
    /// A qualified block declaration is ill-formed ([dcl.meaning.general]/3)
    /// and its parameters are parsed in the lexical context for recovery.
    pub fn act_on_enter_declarator_suffix_scope(&mut self, d: &Declarator) -> usize {
        let Some(qual) = d.qualifier else { return 0 };
        if matches!(
            d.ctx,
            DeclaratorContext::Block | DeclaratorContext::Condition | DeclaratorContext::ForInit
        ) {
            return 0;
        }
        self.enter_declarator_scope(qual, d.friend)
    }

    /// The type of the decl-specifiers `base` of a declaration whose
    /// declarator-id is qualified by `d.qualifier` (clang's
    /// `RebuildDeclaratorInCurrentInstantiation`): a `typename X<P...>::m`
    /// written before the declarator-id of a member of the class template
    /// `X` names the member of the current instantiation
    /// ([temp.dep.type]/6), as it does inside the class.
    pub fn rebuild_in_current_instantiation(
        &mut self,
        base: QualType,
        d: &Declarator,
        specifier_refs: std::ops::Range<usize>,
    ) -> QualType {
        let Some(qual) = d.qualifier else { return base };
        if self.kind_of(qual) != DeclKind::CXXRecord {
            return base;
        }
        // A pack-index-specifier that is the decl-specifier itself is kept
        // as written (clang rebuilds no `TST_typename_pack_indexing`;
        // [temp.over.link]/5, WP-1169): `Ts...[C<Ts...>::M]` there does
        // not match `Ts...[M]` in the class, while nested in a
        // template-id (`W<Ts...[C<Ts...>::M]>`) it is rebuilt.
        if matches!(self.ast.types.view(base.ty()), TypeView::PackIndexing { .. }) {
            return base;
        }
        let leading_return =
            matches!(d.chunks.first(), Some(Chunk::Function { trailing: None, .. }));
        self.with_written_current_instantiation_rebuild(qual, specifier_refs, leading_return, |s| {
            s.rebuild_ci_type(base, qual, d.loc, 0)
        })
    }

    /// [`Sema::rebuild_ci_type`] through an elaborated type and through
    /// `*`, `&` and `&&` (`pair<typename X<T>::ptr&, bool>`); `None` when
    /// `view` is none of those.
    fn rebuild_ci_derived(
        &mut self,
        base: QualType,
        view: TypeView,
        qual: DeclId,
        loc: Loc,
        depth: u32,
    ) -> Option<QualType> {
        if let TypeView::Elaborated { keyword, nns, named } = view {
            let r = self.rebuild_ci_type(named, qual, loc, depth + 1);
            if self.is_error_type(r) {
                return Some(QualType::ERROR);
            }
            if r == named {
                return Some(base);
            }
            let t = self.ast.types.elaborated(keyword, nns, r);
            return Some(self.ast.types.qualify(t, base.quals()));
        }
        if let Some(t) = self.rebuild_ci_compound(base, view, qual, loc, depth) {
            return Some(t);
        }
        let (TypeView::Pointer(p) | TypeView::LValueRef(p) | TypeView::RValueRef(p)) = view else {
            return None;
        };
        let r = self.rebuild_ci_type(p, qual, loc, depth + 1);
        if self.is_error_type(r) {
            return Some(QualType::ERROR);
        }
        if r == p {
            return Some(base);
        }
        let t = match view {
            TypeView::Pointer(_) => self.ast.types.pointer_to(r),
            TypeView::LValueRef(_) => self.ast.types.lvalue_ref_to(r),
            _ => self.ast.types.rvalue_ref_to(r),
        };
        Some(self.ast.types.qualify(t, base.quals()))
    }

    /// [`Sema::rebuild_ci_type`] through a function type (return and
    /// parameter types), a member pointer, an array and declarator
    /// parentheses (`W<void(typename X<T>::m)>`, `W<typename X<T>::m[2]>`,
    /// `W<typename X<T>::m X<T>::*>` before the declarator-id of a member
    /// of `X`, [temp.dep.type]/6); `None` when `view` is none of those.
    fn rebuild_ci_compound(
        &mut self,
        base: QualType,
        view: TypeView,
        qual: DeclId,
        loc: Loc,
        depth: u32,
    ) -> Option<QualType> {
        let t = match view {
            TypeView::Function(f) => {
                let ret = self.rebuild_ci_type(f.ret(), qual, loc, depth + 1);
                let params = self.ast.types.params(&f).to_vec();
                let out: Vec<QualType> =
                    params.iter().map(|&p| self.rebuild_ci_type(p, qual, loc, depth + 1)).collect();
                if self.is_error_type(ret) || out.iter().any(|&p| self.is_error_type(p)) {
                    return Some(QualType::ERROR);
                }
                // `void() noexcept(C<X>::B)`: the operand rebuilt
                // ([except.spec]/3, [temp.over.link]/5; WP-1154).
                let exc = self.ast.types.exc_spec(&f);
                let new_exc = match exc {
                    ExcSpec::NoexceptExpr { expr, value }
                        if matches!(value, kiln_ast::types::NoexceptValue::Dependent(_))
                            || self.expr_needs_subst(expr) =>
                    {
                        match self.rebuild_ci_expr(expr, qual) {
                            r if r == expr => exc,
                            r => self.act_on_noexcept_spec(r, loc, loc),
                        }
                    }
                    _ => exc,
                };
                if ret == f.ret() && out == params && new_exc == exc {
                    return Some(base);
                }
                self.fn_type(ret, &out, f.info(), new_exc)
            }
            TypeView::MemberPointer { pointee, class } => {
                let r = self.rebuild_ci_type(pointee, qual, loc, depth + 1);
                if self.is_error_type(r) {
                    return Some(QualType::ERROR);
                }
                if r == pointee {
                    return Some(base);
                }
                self.ast.types.member_pointer(r, class)
            }
            TypeView::ConstantArray(a) => {
                let r = self.rebuild_ci_type(a.elem, qual, loc, depth + 1);
                if self.is_error_type(r) {
                    return Some(QualType::ERROR);
                }
                if r == a.elem {
                    return Some(base);
                }
                self.ast.types.constant_array(r, a.size, a.size_expr)
            }
            TypeView::IncompleteArray(e) => {
                let r = self.rebuild_ci_type(e, qual, loc, depth + 1);
                if self.is_error_type(r) {
                    return Some(QualType::ERROR);
                }
                if r == e {
                    return Some(base);
                }
                self.ast.types.incomplete_array(r)
            }
            TypeView::Paren(i) => {
                let r = self.rebuild_ci_type(i, qual, loc, depth + 1);
                if self.is_error_type(r) {
                    return Some(QualType::ERROR);
                }
                if r == i {
                    return Some(base);
                }
                self.ast.types.paren_type(r)
            }
            _ => return None,
        };
        Some(self.ast.types.qualify(t, base.quals()))
    }

    /// [`Sema::rebuild_in_current_instantiation`] of `base`, also through
    /// the type arguments of a template-id (libc++'s
    /// `pair<typename __hash_table<...>::iterator, bool>
    /// __hash_table<...>::__node_insert_unique(...)`).
    #[allow(
        clippy::too_many_lines,
        reason = "one branch per dependent type form: template-id, dependent template-id, dependent name"
    )]
    pub(crate) fn rebuild_ci_type(
        &mut self,
        base: QualType,
        qual: DeclId,
        loc: Loc,
        depth: u32,
    ) -> QualType {
        if depth > 32 || !self.is_dependent_type(base) {
            return base;
        }
        let view = self.ast.types.view(base.ty());
        if let Some(t) = self.rebuild_ci_derived(base, view, qual, loc, depth) {
            return t;
        }
        if let Some(t) = self.rebuild_ci_expr_type(base, view, qual, loc, depth) {
            return t;
        }
        if let TypeView::TemplateSpecialization { name, args, alias, .. } = view {
            let (out, changed) = self.rebuild_ci_template_args(args, qual, loc, depth + 1);
            if out.iter().any(
                |a| matches!(a.view(), kiln_ast::types::ArgView::Type(t) if self.is_error_type(t)),
            ) {
                return QualType::ERROR;
            }
            if !changed {
                // `DequeIterator<V, 1>` before the declarator-id
                // `DequeIterator<V, 1>::operator+` of a member of that partial
                // specialization: its current instantiation.
                if !alias && let Some(tmpl) = self.ast.types.template_decl(name) {
                    let entered = self.act_on_enter_declarator_scope(qual);
                    let c = self.partial_current_instantiation_canon(tmpl, base, loc);
                    self.act_on_exit_declarator_scope(entered);
                    if let Some(c) = c {
                        let t = self.ast.types.template_specialization(name, args, Some(c), false);
                        return self.ast.types.qualify(t, base.quals());
                    }
                }
                return base;
            }
            let Some(t) = self.rebuild_ci_template_id(name, &out, alias, loc) else {
                return base;
            };
            return self.ast.types.qualify(t, base.quals());
        }
        if let TypeView::DependentTemplateSpecialization { keyword, .. } = view {
            // `typename X<P...>::template M<A...>` itself.
            return match self.rebuild_ci_member_template_id(base, qual, loc, false, depth) {
                Some(CiMemberTemplate::Resolved(t, rebuilt_nns)) => {
                    let t = self.ast.types.elaborated(keyword, Some(rebuilt_nns), t);
                    self.ast.types.qualify(t, base.quals())
                }
                Some(CiMemberTemplate::Dependent(t, _)) => t,
                Some(CiMemberTemplate::Error) => QualType::ERROR,
                None => base,
            };
        }
        let TypeView::DependentName { keyword, nns, name } = view else {
            return base;
        };
        let Some(ci) = self.rebuild_ci_nns_info(nns, qual, loc, false, depth) else {
            return base;
        };
        let (pat, elab_nns) = match ci {
            CiNns::Lookup(pat, elab_nns) => (pat, elab_nns),
            CiNns::Dependent(n) => {
                let t = self.ast.types.dependent_name(keyword, n, name);
                let _ = self.relink_ci_type(base, t);
                return self.ast.types.qualify(t, base.quals());
            }
            CiNns::Error => return QualType::ERROR,
        };
        let found = self.lookup_qualified(pat, name, LookupKind::Ordinary);
        if self.is_ambiguous_lookup(&found) {
            let at = self
                .templ
                .written_locs
                .get(&WrittenKey::Type(base.without_quals()))
                .and_then(|v| v.last())
                .copied()
                .unwrap_or(loc);
            if !self.diagnose_member_ambiguity(&found, DeclName::ident(name), at) {
                self.diagnose_ambiguous_reference(DeclName::ident(name), &found.decls, false, at);
            }
            return QualType::ERROR;
        }
        let Some(&m) = found.decls.first() else { return base };
        if self.kind_of(m) == DeclKind::UnresolvedUsingTypename
            && matches!(keyword, TagKeyword::None | TagKeyword::Typename)
        {
            // [temp.dep.type]/1-2, [temp.res.general]: `typename Box<T>::In`
            // naming an `UnresolvedUsingTypename` member of the current
            // instantiation denotes the same dependent type as unqualified `In`
            // inside `Box<T>`.
            let inner = QualType::unqual(self.ast.types.unresolved_using_type(m));
            if !self.relink_ci_type(base, inner)
                && let Some(&at) = self
                    .templ
                    .written_locs
                    .get(&WrittenKey::Type(base.without_quals()))
                    .and_then(|v| v.last())
            {
                self.note_unresolved_using_loc(m, at);
            }
            let t = self.ast.types.elaborated(keyword, Some(elab_nns), inner);
            return self.ast.types.qualify(t, base.quals());
        }
        if !matches!(
            self.kind_of(m),
            DeclKind::Typedef | DeclKind::TypeAlias | DeclKind::CXXRecord | DeclKind::Enum
        ) {
            return base;
        }
        let t = match self.kind_of(m) {
            DeclKind::Typedef | DeclKind::TypeAlias => {
                self.ast.decls.get(m).ty().unwrap_or(QualType::ERROR)
            }
            _ => self.tag_type(m),
        };
        self.note_ci_type(base, &found);
        let t = self.ast.types.elaborated(keyword, Some(elab_nns), t);
        self.ast.types.qualify(t, base.quals())
    }

    /// Rebuilds the template argument list `args` in the current instantiation
    /// `qual` (`W<typename C<T>::type>`, `W<C<X>::N + 1>`).
    fn rebuild_ci_template_args(
        &mut self,
        args: kiln_ast::ids::ArgListId,
        qual: DeclId,
        loc: Loc,
        depth: u32,
    ) -> (Vec<kiln_ast::types::TemplateArg>, bool) {
        let list = self.ast.types.args(args).to_vec();
        let mut out = Vec::with_capacity(list.len());
        let mut changed = false;
        for a in list {
            match a.view() {
                kiln_ast::types::ArgView::Type(t) => {
                    let r = self.rebuild_ci_type(t, qual, loc, depth);
                    changed |= r != t;
                    out.push(kiln_ast::types::TemplateArg::ty(r));
                }
                // `W<C<X>::N + 1>`: the expression rebuilt
                // ([temp.over.link]/5, WP-1154).
                kiln_ast::types::ArgView::Expr { expr: e, .. } => {
                    let r = self.rebuild_ci_expr(e, qual);
                    changed |= r != e;
                    out.push(if r == e { a } else { self.ast.builder().template_arg_expr(r) });
                }
                _ => out.push(a),
            }
        }
        (out, changed)
    }

    /// Forms the template-id `name<out...>` from arguments already rebuilt in
    /// the current instantiation. When the rebuilt arguments are no longer
    /// dependent (`W<typename C<T>::type>` with `using type = int;`), builds
    /// the concrete specialization from canonical arguments and keeps `out` as
    /// written sugar over it ([temp.over.link]/5).
    fn rebuild_ci_template_id(
        &mut self,
        name: kiln_ast::ids::TemplateNameId,
        out: &[kiln_ast::types::TemplateArg],
        alias: bool,
        loc: Loc,
    ) -> Option<QualType> {
        if alias {
            // An alias template specialization is substituted again with the
            // rebuilt arguments (`remove_extent_t<typename X<T>::elem>`,
            // [temp.alias]/2).
            let Ok(crate::templ::actions::TemplateIdRef::Type(t)) =
                self.act_template_id(name, out, loc, loc)
            else {
                return None;
            };
            return Some(t);
        }
        let l = self.ast.types.arg_list(out);
        let canon: Vec<_> = out
            .iter()
            .map(|&a| match a.view() {
                kiln_ast::types::ArgView::Type(t) => {
                    kiln_ast::types::TemplateArg::ty(self.ast.types.canonical(t))
                }
                _ => a,
            })
            .collect();
        let cl = self.ast.types.arg_list(&canon);
        let still_dependent =
            self.ast.types.arg_list_flags(cl).intersects(TypeFlags::DEPENDENT_INSTANTIATION);
        let args = if still_dependent { out } else { &canon };
        let Ok(crate::templ::actions::TemplateIdRef::Type(t)) =
            self.act_template_id(name, args, loc, loc)
        else {
            return None;
        };
        if still_dependent || self.is_dependent_type(t) {
            Some(t)
        } else {
            let under = self.ast.types.canonical(t);
            Some(self.ast.types.template_specialization(name, l, Some(under), false))
        }
    }

    /// The concrete (non-dependent) class or enumeration named by rebuilt
    /// specifier `nns`, completing a class template specialization if needed
    /// (`W<typename C<T>::type>::it`, `C<T>::In2::type`, `C<T>::E::e1`,
    /// `C<T>::template Tm<int>::type`). `None` when `nns` is still dependent
    /// or names no tag.
    fn ci_nondependent_nns_ctx(
        &mut self,
        nns: kiln_ast::ids::NnsId,
        loc: Loc,
        allow_enum: bool,
    ) -> Option<DeclId> {
        let kiln_ast::types::Nns::Type { ty, .. } = self.ast.types.nns_view(nns) else {
            return None;
        };
        if self.is_dependent_type(ty) {
            return None;
        }
        if let Some(r) = self.ast.types.as_record(ty) {
            if !self.require_complete_nns(ty, loc) {
                return None;
            }
            return Some(self.ast.definition(r).unwrap_or(r));
        }
        if allow_enum && let Some(e) = self.ast.types.as_enum(ty) {
            return Some(self.ast.definition(e).unwrap_or(e));
        }
        None
    }

    /// Rebuilds nested-name-specifier `nns`, written before the declarator-id
    /// of an out-of-line member of class `qual`, in the current instantiation
    /// ([temp.dep.type]/1, /6): recognizes current instantiations (including
    /// nested class templates `O<T>::template C<U>::`), non-dependent base
    /// members, member aliases, member enumerations (`allow_enum`), member
    /// templates (`C<T>::template Tm<int>::`), and template-ids whose rebuilt
    /// arguments become concrete (`W<typename C<T>::type>::`). Unentered
    /// dependent member classes (`C<T>::In` when `qual` is `C`) and dependent
    /// member enumerations stay [`CiNns::Dependent`] so their own members wait
    /// for instantiation. `None` when `nns` neither names a lookup context nor
    /// changes.
    pub(crate) fn rebuild_ci_nns_info(
        &mut self,
        nns: kiln_ast::ids::NnsId,
        qual: DeclId,
        loc: Loc,
        allow_enum: bool,
        depth: u32,
    ) -> Option<CiNns> {
        if depth > 32 {
            return None;
        }
        match self.ast.types.nns_view(nns) {
            kiln_ast::types::Nns::Type { prefix, ty, template_kw } => {
                self.rebuild_ci_nns_type(nns, prefix, ty, template_kw, qual, loc, allow_enum, depth)
            }
            kiln_ast::types::Nns::Identifier { prefix: Some(prefix), name } => {
                self.rebuild_ci_nns_ident(nns, prefix, name, qual, loc, allow_enum, depth)
            }
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments, reason = "Nns::Type fields plus CI rebuild context")]
    fn rebuild_ci_nns_type(
        &mut self,
        nns: kiln_ast::ids::NnsId,
        prefix: Option<kiln_ast::ids::NnsId>,
        ty: QualType,
        template_kw: bool,
        qual: DeclId,
        loc: Loc,
        allow_enum: bool,
        depth: u32,
    ) -> Option<CiNns> {
        match self.ast.types.view(ty.ty()) {
            TypeView::TemplateSpecialization { name: tn, .. } => {
                if let Some(tmpl) = self.ast.types.template_decl(tn) {
                    let entered = self.act_on_enter_declarator_scope(qual);
                    let pat = self.current_instantiation_at(tmpl, ty, loc);
                    self.act_on_exit_declarator_scope(entered);
                    if let Some(pat) = pat {
                        return Some(CiNns::Lookup(pat, nns));
                    }
                }
            }
            TypeView::DependentTemplateSpecialization { .. } => {
                return match self.rebuild_ci_member_template_id(ty, qual, loc, true, depth + 1)? {
                    CiMemberTemplate::Resolved(r, inner_nns) => {
                        let n = self.ast.types.nns(kiln_ast::types::Nns::Type {
                            prefix: Some(inner_nns),
                            ty: r,
                            template_kw,
                        });
                        if let TypeView::TemplateSpecialization { name: tn, .. } =
                            self.ast.types.view(r.ty())
                            && let Some(tmpl) = self.ast.types.template_decl(tn)
                        {
                            let entered = self.act_on_enter_declarator_scope(qual);
                            let pat = self.current_instantiation_at(tmpl, r, loc);
                            self.act_on_exit_declarator_scope(entered);
                            if let Some(pat) = pat {
                                return Some(CiNns::Lookup(pat, n));
                            }
                        }
                        Some(match self.ci_nondependent_nns_ctx(n, loc, allow_enum) {
                            Some(ctx) => CiNns::Lookup(ctx, n),
                            None => CiNns::Dependent(n),
                        })
                    }
                    CiMemberTemplate::Dependent(r, inner_nns) => {
                        let n = self.ast.types.nns(kiln_ast::types::Nns::Type {
                            prefix: Some(inner_nns),
                            ty: r,
                            template_kw,
                        });
                        if let Some(&at) = self
                            .templ
                            .written_locs
                            .get(&WrittenKey::Nns(nns))
                            .and_then(|v| v.last())
                        {
                            self.note_written_loc(WrittenKey::Nns(n), at);
                        }
                        Some(CiNns::Dependent(n))
                    }
                    CiMemberTemplate::Error => Some(CiNns::Error),
                };
            }
            _ => {}
        }
        let rp = match prefix {
            None => None,
            Some(p) => match self.rebuild_ci_nns_info(p, qual, loc, false, depth + 1) {
                Some(CiNns::Lookup(_, n) | CiNns::Dependent(n)) => Some(n),
                Some(CiNns::Error) => return Some(CiNns::Error),
                None => Some(p),
            },
        };
        let r = self.rebuild_ci_type(ty, qual, loc, depth + 1);
        if self.is_error_type(r) {
            return Some(CiNns::Error);
        }
        if r == ty && rp == prefix {
            return None;
        }
        let n = self.ast.types.nns(kiln_ast::types::Nns::Type { prefix: rp, ty: r, template_kw });
        Some(match self.ci_nondependent_nns_ctx(n, loc, allow_enum) {
            Some(ctx) => CiNns::Lookup(ctx, n),
            None => CiNns::Dependent(n),
        })
    }

    #[allow(clippy::too_many_arguments, reason = "Nns::Identifier fields plus CI rebuild context")]
    fn rebuild_ci_nns_ident(
        &mut self,
        nns: kiln_ast::ids::NnsId,
        prefix: kiln_ast::ids::NnsId,
        name: Symbol,
        qual: DeclId,
        loc: Loc,
        allow_enum: bool,
        depth: u32,
    ) -> Option<CiNns> {
        let (outer, rebuilt_prefix) =
            match self.rebuild_ci_nns_info(prefix, qual, loc, false, depth + 1)? {
                CiNns::Lookup(outer, rebuilt_prefix) => (outer, rebuilt_prefix),
                CiNns::Dependent(p) => {
                    return Some(CiNns::Dependent(
                        self.ast
                            .types
                            .nns(kiln_ast::types::Nns::Identifier { prefix: Some(p), name }),
                    ));
                }
                CiNns::Error => return Some(CiNns::Error),
            };
        let found = self.lookup_qualified(outer, name, LookupKind::Nested);
        let at = self
            .templ
            .written_locs
            .get(&WrittenKey::Nns(nns))
            .and_then(|v| v.last())
            .copied()
            .unwrap_or(loc);
        if self.diagnose_nested_name_ambiguity(&found, name, false, at) {
            return Some(CiNns::Error);
        }
        let &[m] = found.decls.as_slice() else { return None };
        match self.kind_of(m) {
            DeclKind::CXXRecord => {
                self.note_ci_qualifier(WrittenKey::Nns(nns), &found);
                let ty = self.tag_type(m);
                let n = self.ast.types.nns(kiln_ast::types::Nns::Type {
                    prefix: Some(rebuilt_prefix),
                    ty,
                    template_kw: false,
                });
                if !self.ast.decls.get(m).has(DeclFlags::DEPENDENT_CTX) || self.encloses(m, qual) {
                    Some(CiNns::Lookup(self.ast.definition(m).unwrap_or(m), n))
                } else {
                    Some(CiNns::Dependent(n))
                }
            }
            DeclKind::Enum => {
                self.note_ci_qualifier(WrittenKey::Nns(nns), &found);
                let ty = self.tag_type(m);
                let n = self.ast.types.nns(kiln_ast::types::Nns::Type {
                    prefix: Some(rebuilt_prefix),
                    ty,
                    template_kw: false,
                });
                if allow_enum
                    && (!self.ast.decls.get(m).has(DeclFlags::DEPENDENT_CTX)
                        || self.encloses(m, qual))
                {
                    Some(CiNns::Lookup(self.ast.definition(m).unwrap_or(m), n))
                } else {
                    Some(CiNns::Dependent(n))
                }
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let ty = self.ast.decls.get(m).ty()?;
                self.note_ci_qualifier(WrittenKey::Nns(nns), &found);
                let n = self.ast.types.nns(kiln_ast::types::Nns::Type {
                    prefix: Some(rebuilt_prefix),
                    ty,
                    template_kw: false,
                });
                if let Some(ctx) = self.ci_nondependent_nns_ctx(n, loc, allow_enum) {
                    return Some(CiNns::Lookup(ctx, n));
                }
                let entered = self.act_on_enter_declarator_scope(qual);
                let td_ci = self.typedef_current_instantiation(m);
                self.act_on_exit_declarator_scope(entered);
                if let Some(pat) = td_ci {
                    return Some(CiNns::Lookup(pat, n));
                }
                if let Some(r) = self.ast.types.as_record(ty)
                    && self.encloses(r, qual)
                {
                    return Some(CiNns::Lookup(self.ast.definition(r).unwrap_or(r), n));
                }
                Some(CiNns::Dependent(n))
            }
            DeclKind::UnresolvedUsingTypename => {
                // `Box<T>::In::` where `In` is a dependent `using typename`
                // member of the current instantiation: rebuilds to the same
                // canonical dependent qualifier as `In::` inside `Box<T>`.
                let ty = QualType::unqual(self.ast.types.unresolved_using_type(m));
                let n = self.ast.types.nns(kiln_ast::types::Nns::Type {
                    prefix: Some(rebuilt_prefix),
                    ty,
                    template_kw: false,
                });
                if let Some(&at) =
                    self.templ.written_locs.get(&WrittenKey::Nns(nns)).and_then(|v| v.last())
                {
                    self.note_written_loc(WrittenKey::Nns(n), at);
                }
                Some(CiNns::Dependent(n))
            }
            _ => None,
        }
    }

    /// `Q::template M<A...>` written before the declarator-id of a member of
    /// class template `qual`, rebuilt in the current instantiation
    /// ([temp.dep.type]/6): resolves `M` when `Q` names the current
    /// instantiation (or a concrete class), or preserves the dependent
    /// template-id with rebuilt `Q` and/or `A...`. Returns `None` when `ty`
    /// is not that form or neither `Q` nor `A...` resolves or changes.
    fn rebuild_ci_member_template_id(
        &mut self,
        ty: QualType,
        qual: DeclId,
        loc: Loc,
        qualifier: bool,
        depth: u32,
    ) -> Option<CiMemberTemplate> {
        let TypeView::DependentTemplateSpecialization { keyword, nns, name, args } =
            self.ast.types.view(ty.ty())
        else {
            return None;
        };
        let ci = self.rebuild_ci_nns_info(nns, qual, loc, false, depth + 1);
        if matches!(ci, Some(CiNns::Error)) {
            return Some(CiMemberTemplate::Error);
        }
        let (list, args_changed) = self.rebuild_ci_template_args(args, qual, loc, depth + 1);
        if list
            .iter()
            .any(|a| matches!(a.view(), kiln_ast::types::ArgView::Type(t) if self.is_error_type(t)))
        {
            return Some(CiMemberTemplate::Error);
        }
        if let Some(CiNns::Lookup(pat, rebuilt_nns)) = ci {
            let found = self.lookup_qualified(pat, name, LookupKind::Ordinary);
            if self.is_ambiguous_lookup(&found) {
                let at = self
                    .templ
                    .written_locs
                    .get(&WrittenKey::Type(ty.without_quals()))
                    .and_then(|v| v.last())
                    .copied()
                    .unwrap_or(loc);
                if !self.diagnose_member_ambiguity(&found, DeclName::ident(name), at) {
                    self.diagnose_ambiguous_reference(
                        DeclName::ident(name),
                        &found.decls,
                        false,
                        at,
                    );
                }
                return Some(CiMemberTemplate::Error);
            }
            if let &[m] = found.decls.as_slice()
                && let Some(alias) = match self.kind_of(m) {
                    DeclKind::ClassTemplate => Some(false),
                    DeclKind::TypeAliasTemplate => Some(true),
                    _ => None,
                }
            {
                let tn = self.template_name_for(m);
                if let Some(t) = self.rebuild_ci_template_id(tn, &list, alias, loc) {
                    if qualifier {
                        self.note_ci_qualifier(WrittenKey::Type(ty.without_quals()), &found);
                    } else {
                        self.note_ci_type(ty, &found);
                    }
                    return Some(CiMemberTemplate::Resolved(
                        self.ast.types.qualify(t, ty.quals()),
                        rebuilt_nns,
                    ));
                }
            }
        }
        let rebuilt_nns = ci.and_then(CiNns::nns).unwrap_or(nns);
        if rebuilt_nns == nns && !args_changed {
            return None;
        }
        let new_args = if args_changed { self.ast.types.arg_list(&list) } else { args };
        let t =
            self.ast.types.dependent_template_specialization(keyword, rebuilt_nns, name, new_args);
        if !qualifier {
            let _ = self.relink_ci_type(ty, t);
        }
        Some(CiMemberTemplate::Dependent(self.ast.types.qualify(t, ty.quals()), rebuilt_nns))
    }

    /// [`Sema::rebuild_ci_type`] through the types that carry an
    /// expression: `decltype(e)` and an array bound that depends on a
    /// value (`decltype(typename C<X>::T())`, `W<char[C<X>::N]>`), whose
    /// operands are rebuilt by [`Sema::rebuild_ci_expr`] (clang's
    /// `RebuildExprInCurrentInstantiation` under
    /// `RebuildTypeInCurrentInstantiation`; WP-1154), and GNU `typeof` and
    /// a pack-index-specifier through
    /// [`crate::templ::subst::Substituter::ci_expr_operand_ty`] (WP-1169).
    /// `None` when `view` is none of those.
    fn rebuild_ci_expr_type(
        &mut self,
        base: QualType,
        view: TypeView,
        qual: DeclId,
        loc: Loc,
        depth: u32,
    ) -> Option<QualType> {
        let t = match view {
            TypeView::Decltype { expr, .. } => {
                let levels = crate::templ::args::MultiLevelArgs::new();
                let entered = self.act_on_enter_declarator_scope(qual);
                let r = {
                    let mut s = crate::templ::subst::Substituter::new(self, &levels);
                    s.ci_rebuild = Some(qual);
                    s.decltype_ty(expr, loc)
                };
                self.act_on_exit_declarator_scope(entered);
                r.ok()?
            }
            // `__typeof__(C<X>::N + 1)`, `__typeof__(typename C<X>::T)`,
            // `Ts...[C<Ts...>::N]` (WP-1169).
            TypeView::TypeOf { .. }
            | TypeView::PackIndexing { selected: None, .. }
            | TypeView::DependentBitInt { .. } => {
                let levels = crate::templ::args::MultiLevelArgs::new();
                let entered = self.act_on_enter_declarator_scope(qual);
                let r = {
                    let mut s = crate::templ::subst::Substituter::new(self, &levels);
                    s.ci_rebuild = Some(qual);
                    s.ci_expr_operand_ty(base, loc)
                };
                self.act_on_exit_declarator_scope(entered);
                match r? {
                    Ok(t) if !self.is_error_type(t) => t,
                    _ => return Some(base),
                }
            }
            TypeView::DependentSizedArray { elem, size } => {
                // A bound kept only as its profile (the canonical array
                // type) stands for its first expression (WP-1169).
                let e = match size {
                    kiln_ast::types::ExprOperand::Expr(e) => e,
                    kiln_ast::types::ExprOperand::Profile(p) => {
                        let Some(e) = self.ast.types.profile_expr(p) else { return Some(base) };
                        e
                    }
                };
                let r = self.rebuild_ci_type(elem, qual, loc, depth + 1);
                let n = self.rebuild_ci_expr(e, qual);
                if r == elem && n == e {
                    return Some(base);
                }
                let mut d = Declarator::new(DeclaratorContext::TypeName, loc);
                d.site = DeclSite::Subst;
                d.chunks.push(Chunk::Array { size: Some(n), loc });
                let t = self.type_for_declarator_at(r, loc, &d);
                if self.is_error_type(t) {
                    return Some(base);
                }
                t
            }
            _ => return None,
        };
        Some(self.ast.types.qualify(t, base.quals()))
    }

    /// Expression `e`, written in a type before the declarator-id of an
    /// out-of-line member of the class template whose pattern is `qual`,
    /// rebuilt in the current instantiation (clang's
    /// `RebuildExprInCurrentInstantiation`, [temp.dep.type]/1, /6): the
    /// types it names through [`Sema::rebuild_ci_type`] and a
    /// `C<X>::m` naming a member of the current instantiation as that
    /// member, as the class's own declaration names it, so the two
    /// declarations' expressions are equivalent ([temp.over.link]/5).
    /// `e` itself when nothing depends or the rebuild fails.
    pub(crate) fn rebuild_ci_expr(&mut self, e: ExprId, qual: DeclId) -> ExprId {
        if !self.ast.exprs.get(e).deps().intersects(kiln_ast::expr::ExprDeps::TYPE_VALUE_INST) {
            return e;
        }
        let levels = crate::templ::args::MultiLevelArgs::new();
        let entered = self.act_on_enter_declarator_scope(qual);
        let r = {
            let mut s = crate::templ::subst::Substituter::new(self, &levels);
            s.ci_rebuild = Some(qual);
            s.expr(e)
        };
        self.act_on_exit_declarator_scope(entered);
        r.unwrap_or(e)
    }

    /// Before the initializer of `v`, declared with a qualified
    /// declarator-id (clang's `ActOnCXXEnterDeclInitializer`): the scopes
    /// of its context, as for the rest of its declarator. Returns what
    /// [`Sema::act_on_exit_declarator_scope`] leaves.
    pub fn act_on_enter_decl_initializer(&mut self, v: DeclId) -> usize {
        match self.ast.decls.get(v).ctx() {
            Some(c) if c != self.ctx => self.act_on_enter_declarator_scope(c),
            _ => 0,
        }
    }

    /// Leaves the scopes [`Sema::act_on_enter_declarator_scope`] entered.
    pub fn act_on_exit_declarator_scope(&mut self, entered: usize) {
        let _ = self.exit_declarator_scope(entered);
    }

    /// Leaves the scopes [`Sema::act_on_enter_declarator_scope`] entered for
    /// declarator `d`, recording any prototype parameters created while the
    /// declarator scope was active so a friend declaration can adopt them
    /// (WP-4018).
    pub fn act_on_exit_declarator_scope_for(&mut self, entered: usize, d: &mut Declarator) {
        let params = self.exit_declarator_scope(entered);
        if !params.is_empty() {
            d.scope_params.extend(params);
        }
    }

    fn exit_declarator_scope(&mut self, entered: usize) -> Vec<DeclId> {
        if entered == 0 {
            return Vec::new();
        }
        let mut params = Vec::new();
        if let Some(s) = self.declarator_records.last()
            && s.depth == self.scopes.len()
        {
            let scope = self.declarator_records.pop().expect("checked last");
            self.ctx = scope.saved_ctx;
            // Inside a class body (a qualified friend or ill-formed qualified
            // member), provisionally re-home unowned prototype parameters to
            // the enclosing class so even syntax-error recovery or a trailing
            // requires-clause never leaves them owned by a non-enclosing
            // qualifier scope (WP-4018).
            if kiln_ast::assoc::is_class_kind(self.kind_of(scope.saved_ctx)) {
                for &pd in &scope.params {
                    if self.unowned_params.contains(&pd) {
                        self.ast.decls.set_param_owner(pd, scope.saved_ctx);
                    }
                }
            }
            params = scope.params;
        }
        for _ in 0..entered {
            self.scopes.pop();
        }
        params
    }

    /// The trailing requires-clause of function declarator `d`: its
    /// parameters are in scope again ([basic.scope.param]/1), and in a
    /// member-declaration so is `this` ([expr.prim.this]/2); after a
    /// qualified declarator-id, so is the scope of its qualifier. Returns
    /// what [`Sema::act_on_end_trailing_requires`] leaves.
    pub fn act_on_start_trailing_requires(&mut self, d: &Declarator) -> (usize, bool) {
        let Some(Chunk::Function { params, quals, .. }) = d.chunks.first() else {
            return (0, false);
        };
        let quals = *quals;
        let scopes = self.act_on_enter_declarator_suffix_scope(d);
        let mut frame = PrototypeFrame {
            depth: self.scopes.len(),
            params: Vec::new(),
            index: params.len(),
            tags: Vec::new(),
            enums: Vec::new(),
            enumerators: Vec::new(),
        };
        for p in params {
            if let (Some((n, _)), Some(pd)) = (p.name, p.decl) {
                frame.params.push((n, pd));
            }
        }
        self.prototype_params.push(frame);
        // A friend is no member: no `this` (clang's
        // `InitCXXThisScopeForDeclaratorIfRelevant`).
        (
            scopes,
            !d.friend && self.act_on_start_this_scope(d.ctx == DeclaratorContext::Member, quals),
        )
    }

    /// Leaves the scopes [`Sema::act_on_start_trailing_requires`] entered.
    pub fn act_on_end_trailing_requires(&mut self, (scopes, this): (usize, bool)) {
        self.act_on_end_this_scope(this);
        self.prototype_params.pop();
        self.act_on_exit_declarator_scope(scopes);
    }

    /// Normalizes a parameter list ([dcl.fct]/2,4): a lone unnamed `void`
    /// parameter, not followed by `...`, means "no parameters"; any other
    /// `void` parameter is an error (clang `GetFullTypeForDeclarator`):
    /// "'void' must be the first and only parameter if specified" when
    /// there are others or a `...` (`(void, ...)`, `(void x, int)`), at
    /// the parameter's name; "argument may not have 'void' type" for a
    /// lone named one; a lone cv-qualified one (`(const void)`) is "'void'
    /// as parameter must not have type qualifiers" at the `(` (`open`).
    pub fn act_on_param_list(
        &mut self,
        params: Vec<ParamInfo>,
        variadic: bool,
        open: Loc,
    ) -> Vec<ParamInfo> {
        let is_void = |s: &Self, p: &ParamInfo| s.ast.types.is_void(p.ty);
        let lone = params.len() == 1 && !variadic;
        if lone && params[0].name.is_none() && is_void(self, &params[0]) {
            if !self.ast.types.effective_quals(params[0].ty).is_empty() {
                let at = if open == Loc::INVALID { params[0].loc } else { open };
                self.error(DiagId::sema_void_param_qualified, at);
            }
            // [dcl.attr.annotation]/1: not on a `void` parameter.
            self.reject_annotations_in(&params[0].attrs, Some("a parameter of type 'void'"));
            // No parameter: no extents (spec/ast.md §19.1).
            if let Some(d) = params[0].decl {
                self.ast.decl_extents.forget(d);
            }
            return Vec::new();
        }
        let mut out = Vec::with_capacity(params.len());
        for mut p in params {
            if is_void(self, &p) {
                let at = p.name.map_or(p.loc, |n| n.1);
                if lone {
                    self.error(DiagId::sema_param_with_void_type, at);
                } else {
                    self.error(DiagId::sema_void_only_param, at);
                }
                p.ty = QualType::ERROR;
                p.invalid = true;
            }
            out.push(p);
        }
        out
    }

    /// `ty` wrapped in `ParenType` sugar for each pair of grouping
    /// parentheses of `d` around exactly `inside` chunks (clang's
    /// `DeclaratorChunk::Paren`, WP-191). Parentheses around no chunk (the
    /// outermost type, `int (x)`) and around an array type (`int (*p)[3]`)
    /// get no node; parentheses around a function type (`void (*f)(int)`,
    /// `void (S::*f)()`) keep `ParenType` sugar as in clang (WP-4238: affects
    /// non-canonical instantiation-dependent alias/member-pointer mangling).
    fn declarator_parens(&mut self, mut ty: QualType, d: &Declarator, inside: usize) -> QualType {
        if inside == 0 {
            return ty;
        }
        for &(n, _, _) in &d.parens {
            if n != inside {
                continue;
            }
            let k = self.ast.types.kind(ty.ty());
            if k.is_array()
                || k == kiln_ast::types::TypeKind::QualifiedArray
                || self.is_error_type(ty)
            {
                return ty;
            }
            ty = self.ast.types.paren_type(ty);
        }
        ty
    }

    /// `ty` qualified with the address space written after each grouping
    /// `(` of `d` around exactly `inside` chunks (clang processes a paren
    /// chunk's attributes on the type there): on a function type, "function
    /// type may not be qualified with an address space" (WP-1812).
    fn declarator_paren_spaces(
        &mut self,
        mut ty: QualType,
        d: &Declarator,
        inside: usize,
    ) -> QualType {
        for &(n, a) in &d.paren_spaces {
            if n == inside && !self.is_error_type(ty) {
                let node = *self.ast.attrs.get(a);
                ty = self.build_addr_space_type(ty, node);
            }
        }
        ty
    }

    /// [dcl.fct]/6 (CWG1417): a function type with a cv-qualifier-seq or
    /// ref-qualifier that `d` (whose decl-specifiers are `ds`) declares
    /// through a typedef-name or `decltype` (no function declarator) is
    /// only the type of a non-static member function, of a typedef or
    /// alias-declaration, of a template type argument or of a type
    /// parameter's default; the operand of `^^` declares nothing, so it
    /// may name one ([expr.reflect]; GCC 16.1). Anything else (a non-member function at
    /// namespace or block scope, a static member function, a friend, a
    /// parameter, a type-id) is clang's `err_invalid_qualified_function_type`
    /// in its "of type" form, at the start of the declaration, and the
    /// qualifiers are dropped (clang `GetFullTypeForDeclarator`). A
    /// function declarator's own qualifiers are `act_on_function`'s; a
    /// pointer or reference to such a type is `check_qualified_function`'s.
    pub fn check_qualified_fn_type(
        &mut self,
        ty: QualType,
        ds: &DeclSpec,
        d: &Declarator,
    ) -> QualType {
        if ds.is_typedef()
            || matches!(
                d.site,
                DeclSite::Alias
                    | DeclSite::TemplateArg
                    | DeclSite::TypeParamDefault
                    | DeclSite::Subst
                    | DeclSite::Reflect
            )
            || d.chunks.iter().any(|c| matches!(c, Chunk::Function { .. }))
        {
            return ty;
        }
        let Some(p) = self.ast.types.proto(ty).copied() else { return ty };
        let info = p.info();
        let (q, r) = (info.this_quals(), info.ref_qual());
        if q.is_empty() && r == RefQual::None {
            return ty;
        }
        let member = ds.friend.is_none()
            && match d.qualifier {
                None => d.ctx == DeclaratorContext::Member,
                Some(c) => self.ast.decls.record(c).is_some(),
            };
        if member && !ds.storage.is_some_and(|(s, _)| s == StorageSpec::Static) {
            return ty;
        }
        self.reject_qualified_fn_type(ty, ds.loc, member)
    }

    /// Reports `ty`, a function type with a cv-qualifier-seq or
    /// ref-qualifier, as clang's `err_invalid_qualified_function_type`
    /// "of type" form at `loc` ("static member function of type" when
    /// `static_member`, else "non-member function of type") and returns it
    /// without the qualifiers. Any other type is returned unchanged.
    pub(crate) fn reject_qualified_fn_type(
        &mut self,
        ty: QualType,
        loc: Loc,
        static_member: bool,
    ) -> QualType {
        let Some(p) = self.ast.types.proto(ty).copied() else { return ty };
        let info = p.info();
        let (q, r) = (info.this_quals(), info.ref_qual());
        if q.is_empty() && r == RefQual::None {
            return ty;
        }
        let spelled = crate::class::members::method_quals_spelling(q, r);
        let m = self
            .diag(DiagId::sema_qualified_fn_type, loc)
            .arg(u8::from(static_member))
            .arg(self.ty_arg(ty))
            .arg(spelled);
        self.emit(m);
        let params = self.ast.types.params(&p).to_vec();
        let exc = self.ast.types.exc_spec(&p);
        let info = info.with_this_quals(Quals::NONE).with_ref_qual(RefQual::None);
        self.ast.types.function(p.ret(), &params, info, exc)
    }

    /// C17 6.7.6/1: a parameter-type-list names a parameter before its
    /// `...`; C23 allows `(...)`, and clang allows it on an
    /// `overloadable` function in every C dialect (`<tgmath.h>`'s
    /// `__tg_promote(...)`): the attribute anywhere on the declaration,
    /// decl-specifiers or declarator (clang `GetFullTypeForDeclarator`,
    /// `err_ellipsis_first_param`; WP-1331).
    fn c_check_ellipsis_first(&mut self, ds: &DeclSpec, d: &Declarator) {
        if d.c_ellipsis_first.is_empty() {
            return;
        }
        let overloadable = ds
            .attrs
            .iter()
            .chain(&d.attrs)
            .any(|&a| self.ast.attrs.get(a).kind == AttrKind::OVERLOADABLE);
        if overloadable {
            return;
        }
        for &l in &d.c_ellipsis_first {
            self.emit(self.diag(DiagId::parse_ellipsis_first_param, l));
        }
    }

    /// C before C23 (clang `GetFullTypeForDeclarator`,
    /// `warn_strict_prototypes`, -Wstrict-prototypes): every function
    /// declarator `()` without a prototype, at its `(`. A K&R identifier
    /// list gets -Wdeprecated-non-prototype instead. WP-1312.
    fn c_warn_strict_prototypes(&mut self, d: &Declarator) {
        if !self.is_c() {
            return;
        }
        let knr = d.knr_idents.as_ref().is_some_and(|i| !i.is_empty());
        for (i, chunk) in d.chunks.iter().enumerate() {
            if let Chunk::Function { params, variadic: false, loc, no_proto: true, .. } = chunk
                && params.is_empty()
                && !(knr && i == 0)
            {
                self.emit(self.diag(DiagId::sema_c_strict_prototypes, *loc));
            }
        }
    }

    /// The type of `d` given the decl-specifier type `base`
    /// ([dcl.meaning], [dcl.ptr], [dcl.ref], [dcl.array], [dcl.fct]).
    pub fn type_for_declarator(&mut self, base: QualType, d: &Declarator) -> QualType {
        self.type_for_declarator_at(base, d.loc, d)
    }

    /// [`Sema::type_for_declarator`] with the location of the
    /// decl-specifier-seq's type-specifier (where a trailing return type
    /// without `auto` is diagnosed).
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per declarator chunk, as clang's GetFullTypeForDeclarator"
    )]
    pub fn type_for_declarator_at(
        &mut self,
        base: QualType,
        spec_loc: Loc,
        d: &Declarator,
    ) -> QualType {
        // A type-id's redundant parentheses (a new-type-id's are checked
        // by `act_on_new`, before its bounds are split off).
        if d.ctx == DeclaratorContext::TypeName && d.site != DeclSite::New {
            self.warn_redundant_parens(None, d);
        }
        self.c_warn_strict_prototypes(d);
        // An earlier declarator's function types no attribute reached
        // (`swift_abi.rs`).
        self.flush_pending_param_abis();
        // Decl-specifier nullability qualifiers that belong to a chunk.
        let (base, moved) = self.declarator_nullability(base, spec_loc, d);
        // [dcl.type.class.deduct]/2.
        let ty = self.ctad_declarator_check(base, spec_loc, d);
        // [dcl.spec.auto.general]/2-5.
        let mut ty = self.auto_declarator_check(ty, spec_loc, d);
        if matches!(d.site, DeclSite::TypeParamDefault | DeclSite::Alias) {
            self.pending_chunk_loc = Self::inner_chunk_loc(d);
        }
        let mut prev_ref = false;
        let recover = std::mem::take(&mut self.declarator_int_recovery);
        let declares_fn = std::mem::take(&mut self.declarator_declares_fn)
            && matches!(
                d.ctx,
                DeclaratorContext::File | DeclaratorContext::Member | DeclaratorContext::Block
            );
        self.declarator_distant_exc = false;
        // A failed chunk: the declarator's type is the error type, or
        // `int` under recovery (checked at the next chunk and the end).
        macro_rules! fail {
            () => {{
                ty = QualType::ERROR;
                continue;
            }};
        }
        for (i, chunk) in d.chunks.iter().enumerate().rev() {
            if self.is_error_type(ty) {
                if !recover {
                    return ty;
                }
                ty = QualType::INT;
            }
            ty = self.declarator_parens(ty, d, i + 1);
            ty = self.declarator_paren_spaces(ty, d, i + 1);
            if let Some(which) = self.decltype_auto_compound(ty, chunk) {
                let loc = Self::chunk_loc(chunk);
                let msg = self.diag(DiagId::sema_decltype_auto_compound, loc).arg(which);
                self.emit(msg);
                fail!();
            }
            // [dcl.spec.auto.general]/5 (clang
            // `err_decltype_auto_function_declarator_not_declaration`): a
            // `decltype(auto)` return type belongs only to the function
            // declarator next to the declarator-id, not to a nested one
            // (`decltype(auto) (Q::*p)(int)`, `decltype(auto) (*f())(int)`).
            // A non-static data member is "not allowed" instead, reported
            // by the field (`act_on_field`), as clang checks it first.
            if i != 0
                && (!self.declarator_field
                    || matches!(d.chunks.first(), Some(Chunk::Function { .. })))
                && matches!(chunk, Chunk::Function { trailing: None, .. })
                && self.is_written_decltype_auto(ty)
            {
                self.error(DiagId::sema_decltype_auto_function_declarator, Self::chunk_loc(chunk));
                fail!();
            }
            // C++14 [except.spec]/2 (clang `CheckDistantExceptionSpec`, at
            // the identifier): the type is built anyway, the declaration
            // is invalid; a pointer to member is not formed.
            if !matches!(chunk, Chunk::Function { .. }) && self.is_distant_exception_spec(ty) {
                let at = match chunk {
                    Chunk::MemberPointer { loc, .. } => *loc,
                    _ if d.name.is_none() && d.special.is_none() && d.decomp.is_none() => {
                        d.abstract_at.unwrap_or(d.loc)
                    }
                    _ => d.name_loc(),
                };
                self.error(DiagId::sema_distant_exception_spec, at);
                self.declarator_distant_exc = true;
                if matches!(chunk, Chunk::MemberPointer { .. }) {
                    fail!();
                }
            }
            let t = &self.ast.types;
            match chunk {
                Chunk::Pointer { quals, loc, space } => {
                    if t.is_reference(ty) {
                        let msg = self
                            .diag(DiagId::sema_pointer_to_reference, *loc)
                            .arg(self.declarator_name(d))
                            .arg(self.ty_arg(ty));
                        self.emit(msg);
                        fail!();
                    }
                    if self.check_qualified_function(ty, false, *loc) {
                        fail!();
                    }
                    let p = self.ast.types.pointer_to(ty);
                    ty = if quals.is_empty() { p } else { self.ast.types.qualify(p, *quals) };
                    if let Some(a) = *space {
                        let node = *self.ast.attrs.get(a);
                        ty = self.build_addr_space_type(ty, node);
                    }
                    prev_ref = false;
                }
                Chunk::MemberPointer { qual, class_loc, class_ref, quals, loc, .. } => {
                    prev_ref = false;
                    let Some(qual) = qual else { fail!() };
                    let Some(class) = self.member_pointer_class(qual) else {
                        // clang 22 says "member pointer" for an abstract declarator
                        // (clang 19 "'type name'"; no identifier has a space).
                        let msg =
                            if self.clang_compat >= 22 && self.declarator_name(d) == "type name" {
                                self.diag(DiagId::sema_mptr_in_nonclass_22, *loc)
                            } else {
                                self.diag(DiagId::sema_mptr_in_nonclass, *loc)
                                    .arg(self.declarator_name(d))
                            };
                        self.emit(msg);
                        fail!();
                    };
                    let t = &self.ast.types;
                    if t.is_reference(ty) {
                        let msg = self
                            .diag(DiagId::sema_mptr_to_reference, *loc)
                            .arg(self.declarator_name(d))
                            .arg(self.ty_arg(ty));
                        self.emit(msg);
                        fail!();
                    }
                    if t.is_void(ty) {
                        let msg =
                            self.diag(DiagId::sema_mptr_to_void, *loc).arg(self.declarator_name(d));
                        self.emit(msg);
                        fail!();
                    }
                    // A member pointer uses its terminal qualifier as a type.
                    // Substitution records its lookup on that written component.
                    if self.is_instantiation_dependent_type(class) {
                        self.note_written_loc(WrittenKey::Type(class.without_quals()), *class_loc);
                        if let Some(entry) = *class_ref
                            && self.ast.written_refs.get(entry).flags & REF_DEPENDENT != 0
                        {
                            self.note_written_type_node(entry, class, *class_loc);
                        }
                    }
                    let p = self.ast.types.member_pointer(ty, class.ty());
                    ty = if quals.is_empty() { p } else { self.ast.types.qualify(p, *quals) };
                }
                Chunk::LRef { loc } | Chunk::RRef { loc } => {
                    if t.is_reference(ty) && prev_ref {
                        let msg = self
                            .diag(DiagId::sema_reference_to_reference, *loc)
                            .arg(self.declarator_name(d));
                        self.emit(msg);
                        if !recover {
                            fail!();
                        }
                    }
                    let t = &self.ast.types;
                    if t.is_void(ty) {
                        self.error(DiagId::sema_reference_to_void, *loc);
                        fail!();
                    }
                    if self.check_qualified_function(ty, true, *loc) {
                        fail!();
                    }
                    let t = &self.ast.types;
                    let lref = matches!(chunk, Chunk::LRef { .. });
                    // Reference collapsing through typedefs ([dcl.ref]/7).
                    ty = if let TypeView::LValueRef(inner) = t.canonical_view(ty) {
                        self.ast.types.lvalue_ref_to(inner)
                    } else if let TypeView::RValueRef(inner) = t.canonical_view(ty) {
                        if lref {
                            self.ast.types.lvalue_ref_to(inner)
                        } else {
                            self.ast.types.rvalue_ref_to(inner)
                        }
                    } else if lref {
                        self.ast.types.lvalue_ref_to(ty)
                    } else {
                        self.ast.types.rvalue_ref_to(ty)
                    };
                    prev_ref = true;
                }
                Chunk::Array { size, loc } => {
                    prev_ref = false;
                    // clang `BuildArrayType`: in C++ an array of `void`
                    // has an incomplete element type ([dcl.array]/1).
                    if t.is_void(ty) {
                        let msg = self
                            .diag(DiagId::sema_array_incomplete_type, *loc)
                            .arg(self.ty_arg(ty));
                        self.emit(msg);
                        fail!();
                    }
                    if t.is_function(ty) {
                        let msg = self
                            .diag(DiagId::sema_array_of_functions, *loc)
                            .arg(self.declarator_name(d))
                            .arg(self.ty_arg(ty));
                        self.emit(msg);
                        fail!();
                    }
                    if t.is_reference(ty) {
                        let msg = self
                            .diag(DiagId::sema_array_of_references, *loc)
                            .arg(self.declarator_name(d))
                            .arg(self.ty_arg(ty));
                        self.emit(msg);
                        fail!();
                    }
                    // [dcl.array]/1, /3 (clang `BuildArrayType`): in C++
                    // only an array of unknown bound is rejected here; an
                    // incomplete class element is checked where the array
                    // type must be complete ([basic.types.general]/6).
                    if matches!(t.canonical_view(ty), TypeView::IncompleteArray(_)) {
                        let msg = self
                            .diag(DiagId::sema_array_incomplete_type, *loc)
                            .arg(self.ty_arg(ty));
                        self.emit(self.incomplete_note(msg, ty));
                        fail!();
                    }
                    if self.ast.types.is_sizeless(ty) {
                        let msg = self
                            .diag(DiagId::sema_array_sizeless_element, *loc)
                            .arg(self.ty_arg(ty));
                        self.emit(msg);
                        fail!();
                    }
                    if self.require_non_abstract_element(*loc, ty) {
                        fail!();
                    }
                    // §5.8 (clang `BuildArrayType`): an element class with a
                    // flexible array member is a GNU extension.
                    if self.has_flexible_array_member(ty) {
                        let msg = self
                            .diag(DiagId::sema_flexible_array_in_array, *loc)
                            .arg(self.ty_arg(ty));
                        self.emit(msg);
                    }
                    // [dcl.array]/1 (clang `BuildArrayType`): the elements
                    // are contiguous, so an over-aligned typedef element
                    // whose size is not a multiple of its alignment is an
                    // error (WP-1595), and the declarator is invalid.
                    if self.check_array_element_alignment(ty, *loc) {
                        fail!();
                    }
                    ty = match size {
                        // C17 6.7.6.2p4: `[*]`, a variable length array of
                        // unspecified size (only in a prototype).
                        None if let Some(&(_, star)) =
                            d.array_stars.iter().find(|&&(j, _)| j == i) =>
                        {
                            self.emit(self.diag(self.vla_ext_id(), star));
                            let b = self.vla_star_bound();
                            self.ast.types.variable_array(ty, b)
                        }
                        None => self.ast.types.incomplete_array(ty),
                        Some(e) if self.expr_is_value_dependent(*e) => {
                            // [temp.dep.constexpr]: checked at instantiation.
                            let p = self.dependent_profile(*e);
                            self.ast.types.dependent_sized_array(ty, *e, p)
                        }
                        Some(e) => match self.array_bound(*e, d) {
                            // clang `BuildArrayType`: a zero-length array is
                            // a GNU extension, but an error in a SFINAE
                            // context (`err_typecheck_zero_array_size`), so
                            // `int[0]` never matches `T[N]`.
                            Some(Ok((0, _))) if self.inst.stack.is_sfinae() => {
                                let l = self.begin_loc(*e);
                                self.error(DiagId::sema_zero_array_size_sfinae, l);
                                fail!();
                            }
                            // clang `BuildArrayType`: an array of variable
                            // length arrays is one too.
                            Some(Ok(_))
                                if matches!(
                                    self.ast.types.canonical_view(ty),
                                    TypeView::VariableArray { .. }
                                ) =>
                            {
                                self.error(self.vla_ext_id(), *loc);
                                self.note_vla_type(*loc);
                                self.ast.types.variable_array(ty, *e)
                            }
                            Some(Ok((0, ce))) => {
                                let l = self.begin_loc(*e);
                                let msg = self.diag(DiagId::sema_zero_length_array, l);
                                self.emit(msg.per_instantiation());
                                let kept = Some(self.written_array_bound(ce));
                                self.ast.types.constant_array(ty, 0, kept)
                            }
                            // clang `BuildArrayType`: more than the
                            // maximum object size, before anything is laid
                            // out ([dcl.array]/1, [intro.memory]; WP-1456).
                            Some(Ok((n, _))) if self.array_too_large(n, ty) => {
                                let l = self.begin_loc(*e);
                                let msg = self
                                    .diag(DiagId::sema_array_too_large, l)
                                    .arg(self.element_count_text(n));
                                self.emit(msg);
                                fail!();
                            }
                            Some(Ok((n, ce))) => {
                                let kept = Some(self.written_array_bound(ce));
                                self.ast.types.constant_array(ty, n, kept)
                            }
                            Some(Err(size)) => {
                                self.note_vla_type(*loc);
                                self.ast.types.variable_array(ty, size)
                            }
                            None => fail!(),
                        },
                    };
                }
                Chunk::Function {
                    params,
                    variadic,
                    loc,
                    exc,
                    quals,
                    ref_qual,
                    trailing,
                    no_proto,
                    ..
                } => {
                    prev_ref = false;
                    let mut info = FuncInfo::new()
                        .with_variadic(*variadic)
                        .with_this_quals(*quals)
                        .with_ref_qual(*ref_qual)
                        .with_no_proto(*no_proto);
                    if let Some((ret, _)) = *trailing {
                        // [dcl.fct]/2: the declared return type is `auto`.
                        if !self.is_plain_auto(ty) {
                            if !self.is_error_type(ty) {
                                let at = spec_loc;
                                let msg = self
                                    .diag(DiagId::sema_trailing_return_without_auto, at)
                                    .arg(self.ty_arg(ty));
                                self.emit(msg);
                            }
                            fail!();
                        }
                        ty = ret;
                        info = info.with_trailing_return(true);
                    } else if self.gnu_auto_type_return_check(ty, spec_loc) {
                        fail!();
                    } else if i == 0
                        && !d.lambda
                        && self.std < kiln_lex::Std::Cxx14
                        && let Some(id) = self.cxx11_deduced_return(base)
                    {
                        // [dcl.spec.auto] in C++11: the declarator of a
                        // function with a placeholder decl-specifier has a
                        // trailing return type (clang
                        // `GetFullTypeForDeclarator`, the innermost chunk;
                        // recovers as `int`; a lambda's implicit `auto` is
                        // exempt). WP-1123, WP-1134.
                        self.error(id, spec_loc);
                        ty = QualType::INT;
                    }
                    let t = &self.ast.types;
                    if t.is_array(ty) || t.is_function(ty) {
                        let which = if t.is_array(ty) { "0" } else { "1" };
                        // clang: a trailing return type is checked where
                        // the `auto` placeholder is written, otherwise at
                        // the function declarator's '('.
                        let at = if trailing.is_some() { spec_loc } else { *loc };
                        let msg = self
                            .diag(DiagId::sema_func_returning_array_function, at)
                            .arg(which)
                            .arg(self.ty_arg(ty));
                        self.emit(msg);
                        if !recover {
                            fail!();
                        }
                        ty = QualType::INT;
                    }
                    // [basic.extended.fp] (clang): `__fp16` is a storage-only
                    // type where the target passes no half values, checked
                    // as clang's `GetFullTypeForDeclarator` (no fix-it).
                    let mut fp16_bad = false;
                    if self.is_fp16_arg_disallowed(ty) {
                        let at = d.name.map_or(d.loc, |n| n.1);
                        let msg = self.diag(DiagId::sema_parameters_retval_fp16, at).arg("1");
                        self.emit(msg);
                        fp16_bad = true;
                    }
                    for p in params {
                        if self.is_fp16_arg_disallowed(p.ty) {
                            let at = p.decl.map_or_else(
                                || p.name.map_or(p.loc, |n| n.1),
                                |pd| self.ast.decls.get(pd).loc(),
                            );
                            let msg = self.diag(DiagId::sema_parameters_retval_fp16, at).arg("0");
                            self.emit(msg);
                            fp16_bad = true;
                        }
                    }
                    if fp16_bad {
                        fail!();
                    }
                    // [depr.volatile.type]/2 (C++20 [dcl.fct]/12): a
                    // volatile-qualified return type is deprecated, at the
                    // function declarator's '(' or a trailing return
                    // type's `auto` (clang's `warn_deprecated_volatile_return`;
                    // not before C++20). A substituted declarator was
                    // checked when its type was rebuilt, at the return
                    // type (clang's `BuildFunctionType`; spec/sema-templates.md
                    // §6.4).
                    if self.std >= kiln_lex::Std::Cxx20
                        && self.inst.stack.is_empty()
                        && self.ast.types.effective_quals(ty).contains(Quals::VOLATILE)
                    {
                        let at = if trailing.is_some() { spec_loc } else { *loc };
                        let msg = self
                            .diag(DiagId::sema_deprecated_volatile_return, at)
                            .arg(self.ty_arg(ty));
                        self.emit(msg);
                    }
                    // [depr.volatile.type]/2: and a volatile-qualified
                    // parameter type, at the parameter.
                    if self.std >= kiln_lex::Std::Cxx20 && self.inst.stack.is_empty() {
                        self.check_volatile_params(params);
                    }
                    // clang `getCanonicalParamType`: in C a variably
                    // modified parameter type has its bounds replaced by
                    // `[*]` in the function type (C17 6.7.6.3p15). In C++
                    // (the GNU extension) it keeps its own variable length
                    // array type, never the same as another one
                    // (spec/sema.md §4.2): two such declarations declare
                    // two functions, and an out-of-line member definition
                    // matches no declaration (clang 19 and 22).
                    let mut ptys: Vec<QualType> = if self.is_c() {
                        params.iter().map(|p| self.vla_star_decayed(p.ty)).collect()
                    } else {
                        params.iter().map(|p| p.ty).collect()
                    };
                    // C17 6.9.1p10 (clang `ActOnFunctionDeclarator`): a K&R
                    // definition's type has the default-promoted parameter
                    // types, without a prototype.
                    if *no_proto {
                        for t in &mut ptys {
                            *t = self.va_arg_promotion(*t).unwrap_or(*t);
                        }
                    }
                    // clang `ExtParameterInfo`: the Swift parameter ABIs
                    // are part of the type (WP-1745).
                    let abis = self.declarator_param_abis(params);
                    if !abis.is_empty() {
                        info = info.with_param_abis(self.ast.types.intern_param_abis(&abis));
                    }
                    ty = self.fn_type(ty, &ptys, info, *exc);
                    // The parameters of a function type inside another
                    // declarator, or of a typedef's or type-id's, are
                    // checked again when it is substituted (clang
                    // `SubstParmVarDecl` for each `ParmVarDecl` of the
                    // `FunctionProtoTypeLoc`; WP-1823).
                    if (i != 0 || !(declares_fn || d.lambda)) && self.inst.stack.is_empty() {
                        self.note_declarator_nested_params(params, &ptys);
                    }
                    // Their attributes, on their own declarations
                    // (spec/sema.md §4.5 "Parameter attributes").
                    if i != 0 || !(declares_fn || d.lambda) {
                        self.nested_param_attrs(params);
                    }
                    if !abis.is_empty() {
                        // The declaration's attributes go to the
                        // function chunk nearest the name (clang
                        // `distributeFunctionTypeAttr`), through any
                        // pointer, reference, member pointer or array.
                        let deferred =
                            !d.chunks[..i].iter().any(|c| matches!(c, Chunk::Function { .. }));
                        self.param_abis_built(ty, params, deferred);
                    }
                }
            }
            if !d.nullability.is_empty() || !moved.is_empty() {
                ty = self.chunk_nullability(ty, i, d, &moved);
            }
        }
        if !self.is_error_type(ty) {
            ty = self.declarator_paren_spaces(ty, d, 0);
        }
        // [temp.variadic]/5: only a parameter declares a pack (clang
        // `GetFullTypeForDeclarator` drops the `...`).
        if let Some(e) = d.ellipsis
            && !matches!(d.ctx, DeclaratorContext::Prototype | DeclaratorContext::TypeName)
        {
            self.error(DiagId::sema_ellipsis_in_declarator_not_parameter, e);
        }
        if recover && self.is_error_type(ty) {
            return QualType::INT;
        }
        ty
    }

    /// The class a member-pointer declarator's nested-name-specifier
    /// names ([dcl.mptr]/1, clang's `GetFullTypeForDeclarator`): the type
    /// of its last component as written when that is a class or a
    /// dependent type, a dependent name for a dependent `T::X::`; `None`
    /// for a namespace, `::` or a non-class type.
    fn member_pointer_class(&mut self, qual: &crate::using::Qualifier) -> Option<QualType> {
        match self.ast.types.nns_view(qual.nns) {
            kiln_ast::types::Nns::Type { prefix, ty, .. } => {
                (self.is_dependent_type(ty) || self.ast.types.as_record(ty).is_some()).then(|| {
                    if self.clang_compat >= 22
                        && self.ast.types.kind(ty.ty()) == kiln_ast::types::TypeKind::Record
                    {
                        // Clang 22 keeps the written qualifier sugar on a
                        // member-pointer's class type, making `T S::*`
                        // non-canonical for instantiation-dependent alias
                        // mangling (WP-4238).
                        self.ast.types.elaborated(TagKeyword::None, prefix, ty)
                    } else {
                        ty
                    }
                })
            }
            kiln_ast::types::Nns::Identifier { prefix: Some(prefix), name } => {
                Some(self.act_dependent_name(prefix, name, None, TagKeyword::None))
            }
            _ => None,
        }
    }

    /// Evaluates an array bound ([dcl.array]/1): a converted constant
    /// expression of type `std::size_t` (C++14+) or contextual implicit
    /// conversion to an integral or unscoped enumeration type (C++11);
    /// `Ok((n, bound_expr))` for a constant array, `Err(size)` for a
    /// variable length array (GNU extension) with converted bound `size`.
    fn array_bound(&mut self, e: ExprId, d: &Declarator) -> Option<Result<(u64, ExprId), ExprId>> {
        let mut e = e;
        let ety = self.ast.exprs.get(e).ty();
        let loc = self.begin_loc(e);
        if self.is_error_type(ety) {
            return None;
        }
        let t = &self.ast.types;
        // The lvalue conversion of an `_Atomic(T)` bound is a `T` (clang
        // `DefaultLvalueConversion`).
        let vty = t.as_atomic(ety).unwrap_or(ety);
        let integral =
            t.is_integral(vty) || t.as_enum(vty).is_some_and(|en| !self.is_scoped_enum(en));
        if !integral {
            if self.is_c() || self.std < kiln_lex::Std::Cxx11 {
                let msg = self.diag(DiagId::sema_array_size_non_int, loc).arg(self.ty_arg(ety));
                self.emit(msg);
                return None;
            }
            if self.std < kiln_lex::Std::Cxx14 {
                if self.ast.types.as_record(ety).is_some() {
                    match self.contextual_class_conversion(
                        crate::switch_conv::ContextualConv::IntegralConstant,
                        e,
                        loc,
                    ) {
                        Some(c) if self.is_err_expr(c) => return None,
                        Some(c) => e = c,
                        None => {
                            let msg = self
                                .diag(DiagId::sema_array_size_non_int, loc)
                                .arg(self.ty_arg(ety));
                            self.emit(msg);
                            return None;
                        }
                    }
                } else {
                    let msg = self.diag(DiagId::sema_array_size_non_int, loc).arg(self.ty_arg(ety));
                    self.emit(msg);
                    return None;
                }
            } else {
                // C++14 [dcl.array]/1: converted constant expression of type `std::size_t`.
                let size_t = self.size_type();
                let (conv, pre) = self.convert_cce_integral(e, size_t)?;
                let full = self.act_on_constant_full_expr(conv);
                return match self.eval_int(full, EvalContext::converted(loc)) {
                    Ok(v) => {
                        let raw = if pre == conv {
                            v
                        } else {
                            self.eval_int(pre, EvalContext::converted(loc)).unwrap_or(v)
                        };
                        if raw < 0 {
                            self.emit_negative_array_size(d, loc);
                            return None;
                        }
                        if raw > i128::from(u64::MAX >> 3) {
                            let msg = self
                                .diag(DiagId::sema_array_too_large, loc)
                                .arg(self.element_count_text(raw));
                            self.emit(msg);
                            return None;
                        }
                        u64::try_from(raw).ok().map(|n| Ok((n, conv)))
                    }
                    Err(mut f) => {
                        let at = Self::fold_lone_invalid(&mut f, loc);
                        let msg = self.diag(DiagId::sema_expr_not_cce, at).arg("array size");
                        self.emit(Self::with_failure_notes(msg, f));
                        None
                    }
                };
            }
        }
        let c = conv::decay(self, e);
        let c = self.act_on_constant_full_expr(c);
        match self.eval_int(c, EvalContext::new(EvalKind::Other, loc)) {
            Ok(v) if v < 0 => {
                self.emit_negative_array_size(d, loc);
                None
            }
            Ok(v) => {
                // clang `getNumAddressingBits` of the count alone (the
                // element's size is checked with the type, where known):
                // more than 61 bits.
                if v > i128::from(u64::MAX >> 3) {
                    let msg = self
                        .diag(DiagId::sema_array_too_large, loc)
                        .arg(self.element_count_text(v));
                    self.emit(msg);
                    return None;
                }
                // C17 6.6p6: a bound that reads an object (a `const int`)
                // is no integer constant expression, so the array is a
                // variable length one, folded back to a constant array
                // where one is needed (`-Wgnu-folding-constant`, clang
                // `VerifyIntegerConstantExpression` in C). A type-name is
                // one at file scope too (WP-1512: `sizeof(int[m])` is then
                // no constant, as in clang).
                if self.is_c() && conv::c_assign::c_not_ice_operand(self, c).is_some() {
                    let f = kiln_oven::EvalFailure::silent(kiln_oven::FailKind::NotConstant);
                    return self.folded_array_bound(c, e, d, loc, f);
                }
                u64::try_from(v).ok().map(|n| Ok((n, e)))
            }
            Err(f) => self.folded_array_bound(c, e, d, loc, f),
        }
    }

    fn emit_negative_array_size(&mut self, d: &Declarator, loc: Loc) {
        match d.name {
            Some((n, _)) => {
                let msg =
                    self.diag(DiagId::sema_decl_negative_array_size, loc).arg(sym_str(self, n));
                self.emit(msg);
            }
            None => self.error(DiagId::sema_typecheck_negative_array_size, loc),
        }
    }

    /// A bound that is not a constant expression makes a variable length
    /// array; at namespace or class scope, where one is not allowed,
    /// clang folds the bound if it can (`EvaluateAsInt`: a `const double`
    /// or `const _Atomic(int)` variable reads as its value) and makes a
    /// constant array as an extension (`TryToFixInvalidVariablyModifiedType`,
    /// after `-Wvla-cxx-extension` with the failure's notes). In a
    /// function a bound that is not a constant expression makes a
    /// variable length array (clang `BuildArrayType`, after the same
    /// warning) even when it would fold; [`Self::check_vla_var`] rejects or
    /// folds one with static storage duration. So does a type-name or a
    /// parameter anywhere.
    fn folded_array_bound(
        &mut self,
        c: ExprId,
        written: ExprId,
        d: &Declarator,
        loc: Loc,
        f: kiln_oven::EvalFailure,
    ) -> Option<Result<(u64, ExprId), ExprId>> {
        let at = d.name.map_or(d.loc, |(_, l)| l);
        // An alias-declaration's type-id is a typedef's declarator
        // (diagnosed at the alias name, by `act_on_alias_decl`).
        let alias = d.site == DeclSite::Alias;
        let file_like =
            alias || matches!(d.ctx, DeclaratorContext::File | DeclaratorContext::Member);
        // Everything else is variably modified, as clang's `BuildArrayType`
        // makes it (WP-1745): a block-scope declarator, a type-name
        // anywhere (C17 6.7.6.2p2 restricts declarations, not types:
        // `sizeof(int[m])` at namespace scope is evaluated by the dynamic
        // initializer, and a C compound literal folds its bound,
        // `Sema::act_on_compound_literal`, WP-1512), and a parameter (C17
        // 6.7.6.2p2; clang accepts one in C++ too, in a template's too,
        // whose substitution then fails).
        let local = !file_like
            || matches!(
                d.ctx,
                DeclaratorContext::Block
                    | DeclaratorContext::ForInit
                    | DeclaratorContext::Condition
                    | DeclaratorContext::TypeName
            ) && self.in_local_scope();
        if local {
            if self.is_c() {
                // C has no constant-expression notes for a bound.
                self.emit(self.diag(self.vla_ext_id(), loc));
                return Some(Err(c));
            }
            // clang `BuildArrayType`: in C++ no variable length array is
            // formed in a SFINAE context (`err_vla_in_sfinae`), so the
            // substitution fails ([temp.deduct.general]/8): a requirement
            // `static_cast<char(*)[n]>(nullptr)` tests that `n` is a
            // constant expression.
            if self.inst.stack.is_sfinae() {
                self.error(DiagId::sema_vla_in_sfinae, loc);
                return None;
            }
            let w = self.vla_ext_warning(f, loc);
            self.emit(w);
            return Some(Err(c));
        }
        let folded =
            self.fold_rvalue_int(c).filter(|&v| (0..=i128::from(u64::MAX >> 4)).contains(&v));
        let Some(v) = folded else {
            self.vla_at_file_scope(d, loc, at, f);
            return None;
        };
        let w = self.vla_ext_warning(f, loc);
        self.emit(w);
        if alias {
            self.pending_alias_vla = Some(DiagId::sema_vla_folded_to_constant);
        } else {
            self.error(DiagId::sema_vla_folded_to_constant, at);
        }
        u64::try_from(v).ok().map(|n| Ok((n, written)))
    }

    /// A bound that neither is a constant expression nor folds, in a
    /// namespace-scope or member declarator: clang builds the variable
    /// length array (after `-Wvla-cxx-extension` with the failure's
    /// notes, at the bound) and the declaration rejects it at its name
    /// (`CheckVariableDeclarationType`, `CheckTypedefForVariablyModifiedType`,
    /// `CheckFieldDecl`, `CheckFunctionDeclaration`): a function's type is
    /// variably modified, a non-static data member's size is not
    /// constant, and anything else is a variable length array when every
    /// declarator chunk outside the bound is an array (an array of one is
    /// one too) or a variably modified type otherwise ([dcl.array]/1: the
    /// bound is a converted constant expression).
    fn vla_at_file_scope(&mut self, d: &Declarator, loc: Loc, at: Loc, f: kiln_oven::EvalFailure) {
        let w = self.vla_ext_warning(f, loc);
        self.emit(w);
        let pos = d
            .chunks
            .iter()
            .position(
                |ch| matches!(ch, Chunk::Array { size: Some(s), .. } if self.begin_loc(*s) == loc),
            )
            .unwrap_or(0);
        let outer = &d.chunks[..pos];
        // clang `BuildArrayType`: the arrays around it are variable length
        // arrays too, each warned at its `[` (at its bound, with the
        // failure's notes, when that is not a constant expression either).
        for ch in outer.iter().rev() {
            let Chunk::Array { size: Some(s), loc: l, .. } = ch else { break };
            if self.expr_is_value_dependent(*s) {
                break;
            }
            let bl = self.begin_loc(*s);
            let c = conv::decay(self, *s);
            let c = self.act_on_constant_full_expr(c);
            let w = match self.eval_int(c, EvalContext::new(EvalKind::Other, bl)) {
                Ok(_) => self.diag(self.vla_ext_id(), *l),
                Err(f) => self.vla_ext_warning(f, bl),
            };
            self.emit(w);
        }
        let id = if matches!(outer.first(), Some(Chunk::Function { .. })) {
            DiagId::sema_vm_func_decl
        } else if self.declarator_field {
            DiagId::sema_field_variable_size
        } else if outer.iter().all(|ch| matches!(ch, Chunk::Array { .. })) {
            DiagId::sema_vla_decl_in_file_scope
        } else {
            DiagId::sema_vm_decl_in_file_scope
        };
        if d.site == DeclSite::Alias {
            self.pending_alias_vla = Some(id);
        } else {
            self.error(id, at);
        }
    }

    /// clang `ext_vla_cxx` / `ext_vla_cxx_in_gnu_mode` (off by default in
    /// a GNU dialect).
    /// The warning for a variable length array: C99 `-Wvla` (off by
    /// default), C89 `-Wvla-extension`, C++ `-Wvla-cxx-extension`.
    fn vla_ext_id(&self) -> DiagId {
        if self.is_c() {
            return if self.c_at_least(kiln_lex::CStd::C99) {
                DiagId::sema_vla_used
            } else {
                DiagId::sema_vla_c99_extension
            };
        }
        if self.gnu { DiagId::sema_vla_cxx_extension_gnu } else { DiagId::sema_vla_cxx_extension }
    }

    /// The variable length array warning for a bound that failed with
    /// `f` (diagnosed at `loc`), with the evaluation's notes. Before
    /// C++11 clang's integral-constant-expression check (`CheckICE`)
    /// has no notes and reports at the offending subexpression, which
    /// is where the first note points (WP-1512).
    fn vla_ext_warning(&self, mut f: kiln_oven::EvalFailure, loc: Loc) -> kiln_diag::Diag {
        if !self.is_c() && self.std < kiln_lex::Std::Cxx11 {
            let at = f.notes.first().map_or(loc, |n| n.loc);
            return self.diag(self.vla_ext_id(), at);
        }
        let wloc = Self::fold_lone_invalid(&mut f, loc);
        Self::with_failure_notes(self.diag(self.vla_ext_id(), wloc), f)
    }

    /// clang `CheckVariableDeclarationType` for a variable length array:
    /// one with static or thread storage duration has its bound folded
    /// (`TryToFixInvalidVariablyModifiedType`, after the warning
    /// [`Self::folded_array_bound`] gave) or is an error, and so does one
    /// with `extern` linkage. An automatic one with an initializer has its
    /// bound folded the same way when it folds (clang and GCC accept
    /// `const R a = {12}; char c[a.r] = "...";`); one that does not fold
    /// is rejected with its initializer ([`Self::reject_vla_init`]).
    /// Returns the variable's type.
    fn check_vla_var(&mut self, ty: QualType, spec: VarSpec, d: &Declarator) -> QualType {
        let automatic = spec.storage() != VarStorage::Static && spec.tls() == TlsKind::None;
        if automatic
            && d.init_style.is_some()
            && spec.storage() != VarStorage::Extern
            && self.ast.types.qflags(ty).contains(TypeFlags::VARIABLY_MODIFIED)
            && self.ast.types.is_array(ty)
        {
            let at = d.name.map_or(d.loc, |(_, l)| l);
            return match self.fold_vla_dims(ty, 0) {
                Some(t) => {
                    self.error(DiagId::sema_vla_folded_to_constant, at);
                    t
                }
                None => ty,
            };
        }
        let TypeView::VariableArray { elem, size } = self.ast.types.canonical_view(ty) else {
            return ty;
        };
        let at = d.name.map_or(d.loc, |(_, l)| l);
        let extern_ = spec.storage() == VarStorage::Extern;
        if automatic && !extern_ {
            return ty;
        }
        // An `extern` one folds as a static one does (clang tries the fix
        // for any variable with linkage, WP-1499).
        let folded = self
            .fold_rvalue_int(size)
            .filter(|&v| (0..=i128::from(u64::MAX >> 4)).contains(&v))
            .and_then(|v| u64::try_from(v).ok());
        let Some(n) = folded else {
            let id = if extern_ {
                DiagId::sema_vla_extern_linkage
            } else {
                DiagId::sema_vla_static_storage
            };
            self.error(id, at);
            return QualType::ERROR;
        };
        self.error(DiagId::sema_vla_folded_to_constant, at);
        // The folded bound keeps its written expression (WP-3580).
        self.ast.types.constant_array(elem, n, Some(size))
    }

    /// The array type `q` with each variable length dimension folded to a
    /// constant one (clang `TryToFixInvalidVariablyModifiedType` over
    /// arrays), or `None` when one does not fold.
    pub(crate) fn fold_vla_dims(&mut self, q: QualType, depth: u32) -> Option<QualType> {
        if depth > 64 || !self.ast.types.qflags(q).contains(TypeFlags::VARIABLY_MODIFIED) {
            return (depth <= 64).then_some(q);
        }
        match self.ast.types.canonical_view(q) {
            TypeView::VariableArray { elem, size } => {
                let n = self
                    .fold_rvalue_int(size)
                    .filter(|&v| (0..=i128::from(u64::MAX >> 4)).contains(&v))
                    .and_then(|v| u64::try_from(v).ok())?;
                let e = self.fold_vla_dims(elem, depth + 1)?;
                // A folded bound keeps its written expression, as a
                // constant one does (spec/types.md §7.2; WP-3580).
                Some(self.ast.types.constant_array(e, n, Some(size)))
            }
            TypeView::ConstantArray(a) => {
                let e = self.fold_vla_dims(a.elem, depth + 1)?;
                Some(self.ast.types.constant_array(e, a.size, a.size_expr))
            }
            _ => None,
        }
    }

    /// clang `FK_VariableLengthArrayHasInitializer`: a variable length
    /// array cannot be initialized ("variable-sized object may not be
    /// initialized"): a braced-init-list at the bound (`CheckInitList`),
    /// a single expression (`= e`, `(e)`) at the declarator's name (the
    /// initialization kind's location; WP-1512). A parenthesized list
    /// of another length is a parenthesized aggregate initialization
    /// from C++20, at the bound like a braced one; before, it is no
    /// single initializer and goes on to the array checks ("array
    /// initializer must be an initializer list"). True (and `v`
    /// invalid) if rejected; true also for C's empty initializer, which
    /// it attaches.
    fn reject_vla_init(&mut self, v: DeclId, ty: QualType, init: &Initializer) -> bool {
        let TypeView::VariableArray { size, .. } = self.ast.types.canonical_view(ty) else {
            return false;
        };
        let at = match init {
            // C23 6.7.11/4: the empty initializer `{}` may initialize a
            // variable length array (to zero); clang accepts it in every
            // C mode, before C23 as an extension. The variable keeps its
            // type, initialized by an empty list of it (codegen: a
            // `memset` of the run-time size; WP-1739).
            Initializer::List(l) if l.items.is_empty() && self.is_c() => {
                let e = self.builder().init_list(ty, &[], None, None, l.lbrace, l.rbrace);
                let _ = self.builder().set_var_init(v, e);
                return true;
            }
            Initializer::List(_) => self.begin_loc(size),
            Initializer::Paren(es, ..) if es.len() != 1 => {
                if self.std < kiln_lex::Std::Cxx20 {
                    return false;
                }
                self.begin_loc(size)
            }
            Initializer::Expr(_) | Initializer::Paren(..) => self.ast.decls.get(v).loc(),
        };
        self.error(DiagId::sema_vla_no_init, at);
        self.invalidate(v);
        self.discard_initializer(init);
        true
    }

    pub(crate) fn is_scoped_enum(&self, en: DeclId) -> bool {
        self.ast.is_scoped_enum(en)
    }

    /// [dcl.fct]/5: a parameter of array type "array of T" becomes
    /// "pointer to T"; of function type, "pointer to" that type.
    /// A nullability qualifier on the array (`int a[_Nonnull]`, or a
    /// decl-specifier one) moves to the pointer (clang keeps
    /// `int * _Nonnull`).
    ///
    /// An array with a written outermost bound keeps its declared type as
    /// `Decayed` sugar (clang's `DecayedType`): one that is
    /// instantiation-dependent because the pointer lost the bound, which
    /// substitution must still check ([temp.deduct.general]/7; WP-2720);
    /// any other (`int a[f(2)]`, `int a[3]`) so that the parameter's
    /// written type holds the expression (spec/types.md §7.2 "Written
    /// bounds", WP-3101). The canonical type is the pointer's.
    pub(crate) fn adjust_param_type(&mut self, ty: QualType) -> QualType {
        if let TypeView::Attributed { kind, modified, .. } = self.ast.types.view(ty.ty())
            && crate::nullability::is_nullability(kind)
            && self.ast.types.is_array(modified)
        {
            let p = self.adjust_param_type(modified);
            return self.ast.types.attributed(kind, p, p);
        }
        if self.ast.types.is_array(ty) {
            let elem = self.ast.types.element(ty).unwrap_or(QualType::ERROR);
            let p = self.ast.types.pointer_to(elem);
            if self.has_written_outer_bound(ty) {
                return self.ast.types.decayed(ty, p);
            }
            p
        } else if self.ast.types.is_function(ty) {
            self.ast.types.pointer_to(ty)
        } else {
            ty
        }
    }

    /// True if the outermost bound of the array type `ty` was written:
    /// a value-dependent one, or a constant one (`size_expr`, kept on
    /// every written constant bound; WP-2720, WP-3015). Adjusting `ty` to
    /// a pointer would lose it. A variable length array's bound is not
    /// kept (WP-3101: the parameter's original type has it).
    fn has_written_outer_bound(&self, ty: QualType) -> bool {
        let t = &self.ast.types;
        let mut q = ty;
        for _ in 0..256 {
            match t.view(q.ty()) {
                TypeView::DependentSizedArray { .. } => return true,
                TypeView::ConstantArray(a) => return a.size_expr.is_some(),
                TypeView::IncompleteArray(_) | TypeView::VariableArray { .. } => return false,
                _ => {
                    let n = t.desugar_once(q);
                    if n == q {
                        return false;
                    }
                    q = n;
                }
            }
        }
        false
    }

    /// The bound expression `e` a constant array type keeps as an
    /// instantiation-dependent bound (WP-2720): `e` when it is
    /// instantiation-dependent though its value is known
    /// (`char[sizeof(sizeof(f(T())))]`), as clang's `getConstantArrayType`
    /// keeps it, recorded so that the type is instantiation-dependent
    /// and substitution checks it; else `None`.
    pub(crate) fn kept_array_bound(&mut self, e: ExprId) -> Option<ExprId> {
        let deps = self.ast.exprs.get(e).deps();
        if !deps.contains(kiln_ast::expr::ExprDeps::INSTANTIATION) {
            return None;
        }
        self.ast.types.note_inst_bound(e);
        if deps.contains(kiln_ast::expr::ExprDeps::UNEXPANDED_PACK) {
            self.ast.types.note_pack_bound(e);
        }
        Some(e)
    }

    /// The bound expression a constant array type built from bound `e`
    /// keeps (spec/types.md §7.2 "Written bounds", WP-3015): a kept
    /// instantiation-dependent one ([`Self::kept_array_bound`]), or else
    /// `e` itself, as sugar, so that a walk from the declaration reaches
    /// the expression (clang's `ArrayTypeLoc`). A bound substitution made
    /// is the substituted form of a written one, and is kept too (the
    /// instance's `ArrayTypeLoc`; WP-3580).
    pub(crate) fn written_array_bound(&mut self, e: ExprId) -> ExprId {
        self.kept_array_bound(e).unwrap_or(e)
    }

    /// The decl-specifiers and declarator-id a function parameter cannot
    /// have, in clang's order (`ActOnParamDeclarator`).
    fn param_specifier_errors(&mut self, ds: &DeclSpec, d: &Declarator) {
        // [dcl.inline]/1: `inline` only on a function or variable (clang
        // `err_inline_non_function`, before the constexpr check).
        if let Some(l) = ds.inline {
            self.inline_non_function(l);
        }
        // [dcl.constexpr]/1, [dcl.constinit]/1: clang `err_invalid_constexpr`.
        let specs = [ds.constexpr, ds.consteval, ds.constinit];
        if let Some((which, l)) =
            specs.iter().enumerate().find_map(|(i, l)| l.map(|l| (i as u8, l)))
        {
            let m = self.diag(DiagId::sema_param_constexpr_spec, l).arg(which);
            self.emit(m);
        }
        // [dcl.fct.spec]/2-4 (clang `DiagnoseFunctionSpecifiers`), then
        // [dcl.meaning.general]/1: a parameter's declarator-id is not
        // qualified (clang `err_qualified_param_declarator`, at the
        // name).
        if let Some(l) = ds.virtual_ {
            self.error(DiagId::sema_virtual_not_member_fn, l);
        }
        if let Some(l) = ds.explicit {
            self.error(DiagId::sema_explicit_non_function, l);
        }
        if let Some(l) = ds.noreturn {
            self.error(DiagId::sema_noreturn_non_function, l);
        }
        if d.qualifier.is_some() && d.name.is_some() {
            self.error(DiagId::sema_qualified_param_declarator, d.name_loc());
        }
    }

    /// A parameter-declaration ([dcl.fct]/3): its type, adjusted
    /// ([dcl.fct]/5: arrays and functions become pointers).
    #[allow(clippy::too_many_lines, reason = "parameter declaration checks and ParamInfo assembly")]
    pub fn act_on_param_declarator(&mut self, ds: &DeclSpec, d: &Declarator) -> ParamInfo {
        // [dcl.stc]/2: no storage class but `register`, which C++17
        // removed and clang accepts as an extension (an error by default,
        // `-Wregister`). Both before the type, in clang's order.
        // A non-type template parameter ([temp.param]/2: no storage
        // class; [dcl.inline]/1, [dcl.constexpr]/1, [dcl.fct.spec]/1):
        // clang's `CheckValidDeclSpecifiers`, one error per specifier in
        // its order, instead of the function parameter's.
        let nttp = d.site == DeclSite::TemplateParam;
        if nttp {
            let locs = [
                ds.storage.map(|(_, l)| l),
                ds.thread_local,
                ds.inline,
                ds.constexpr.or(ds.consteval).or(ds.constinit),
                ds.virtual_,
                ds.explicit,
                ds.noreturn,
            ];
            for l in locs.into_iter().flatten() {
                self.error(DiagId::sema_invalid_decl_spec_in_nontype_parm, l);
            }
        } else {
            match ds.storage {
                Some((StorageSpec::Register, loc)) => self.register_storage_diag(loc),
                Some((_, loc)) => self.error(DiagId::sema_invalid_storage_class_in_func_decl, loc),
                None => {}
            }
        }
        // C implicit `int` is reported at the parameter's name (clang).
        let at = if self.is_c() && d.name.is_some() { d.name_loc() } else { ds.loc };
        let base = self.type_from_declspec_at(ds, at);
        let base = self.apply_declspec_vector_attrs(base, ds);
        self.warn_redundant_parens(None, d);
        // A pack's erroneous type recovers as `int` (clang's recovery
        // type), so "type 'int' of function parameter pack does not
        // contain any unexpanded parameter packs" follows the type error.
        let errs = self.diags.error_count();
        self.declarator_int_recovery = d.ellipsis.is_some();
        let mut ty = self.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), d);
        let distant_invalid = std::mem::take(&mut self.declarator_distant_exc);
        self.declarator_int_recovery = false;
        ty = self.check_qualified_fn_type(ty, ds, d);
        let recovered = d.ellipsis.is_some() && self.diags.error_count() != errs;
        if !nttp {
            self.param_specifier_errors(ds, d);
        }
        // [temp.local]/6 (a template parameter's own list is checked at
        // its end; WP-1042).
        if !nttp
            && self.inst.stack.is_empty()
            && let Some((n, l)) = d.name
        {
            self.check_template_param_shadow(n, l);
        }
        let mut attrs = self.non_vector_attrs(&ds.attrs);
        attrs.extend(d.attrs.iter().copied());
        // [dcl.align]/1: not on a function parameter.
        self.reject_alignas(&mut attrs, 0);
        if !nttp {
            self.add_pragma_param_attrs(ty, &mut attrs);
        }
        ty = self.apply_vector_attrs(ty, &mut attrs, false, VectorAttrPos::Decl);
        self.note_space_type_loc(ty, ds.type_loc.unwrap_or(ds.loc));
        // A `mode` left in `attrs` is on a dependent type: kept on the
        // parameter, applied when it is substituted (clang
        // `instantiateDependentModeAttr`; `Subst::param_infos`).
        ty = self.apply_noreturn_attrs(ty, &attrs);
        ty = self.apply_cc_attrs(ty, &mut attrs, true);
        let declared = ty;
        ty = self.adjust_param_type(ty);
        // The type as declared: an array of elements in an address space
        // is not adjusted out of it (clang `CheckParameter`; WP-1823).
        let space_invalid = !nttp && self.check_addr_space_param(declared, d.name_loc());
        // C17 6.7.6.3p7: the qualifiers in the outermost `[ ]` qualify the
        // adjusted pointer.
        if !d.array_param_quals.is_empty() && self.ast.types.is_array(declared) {
            ty = self.ast.types.qualify(ty, d.array_param_quals);
        }
        let mut original_ty = (ty != declared).then_some(declared);
        if let Some(l) = d.ellipsis {
            // [dcl.fct]/16, [temp.variadic]/5: a function parameter pack
            // `T... x` names a pack; else clang's
            // `err_function_parameter_pack_without_parameter_packs`, which
            // prints the declared (unadjusted) type and drops the `...`.
            if self.ast.types.flags(declared.ty()).contains(TypeFlags::UNEXPANDED_PACK) {
                // An array whose bound alone names the pack (`int
                // ...a[Ns]`) expands unadjusted; each element decays when
                // the pack is substituted, as in clang. So does a function
                // type (`T... x(int)`, mangled `DpFT_iE`).
                // A `Decayed` adjustment carries the bound's pack in its
                // original; only the pointer counts here (WP-2720).
                let adjusted = match self.ast.types.view(ty.ty()) {
                    TypeView::Decayed { adjusted, .. } => adjusted,
                    _ => ty,
                };
                let base = if self.has_unexpanded_pack(adjusted)
                    && !self.ast.types.is_function(declared)
                {
                    ty
                } else {
                    original_ty = None;
                    declared
                };
                ty = self.act_pack_expansion_type(base, l);
            } else if !self.is_error_type(declared) {
                let m =
                    self.diag(DiagId::sema_param_pack_without_packs, l).arg(self.ty_arg(declared));
                self.emit(m);
            }
        }
        // clang `SemaSwift::AddParameterABIAttr` (WP-1745).
        self.check_param_abi_attrs(ty, &mut attrs);
        ParamInfo {
            name: d.name,
            ty,
            original_ty,
            loc: d.name_loc(),
            attrs,
            invalid: ds.invalid || d.invalid || recovered || distant_invalid || space_invalid,
            default_arg: DefaultArg::None,
            default_loc: Loc::INVALID,
            range: (ds.loc, d.name_loc()),
            // A constrained placeholder of a non-type template parameter:
            // its concept name, where the immediately-declared constraint
            // is reported ([temp.param]/5).
            type_loc: match Self::placeholder_constraint_loc(ds, d) {
                Some(l) if nttp => l,
                _ => ds.type_loc.unwrap_or(ds.loc),
            },
            type_after: d.after,
            ref_loc: if d.ellipsis.is_none() { Self::outer_ref_loc(d) } else { Loc::INVALID },
            chunk_loc: if d.ellipsis.is_none() { Self::inner_chunk_loc(d) } else { Loc::INVALID },
            decl: None,
            explicit_object: d.explicit_object,
            array_static: d.array_param_static.is_some() && self.ast.types.is_array(declared),
        }
    }

    /// Whether the function declared by `d` with parameters `params` is an
    /// explicit object member function ([dcl.fct]/6, P0847): its first
    /// parameter is an explicit object parameter. Diagnoses one anywhere
    /// else, in a static (`implicit_static`: an allocation function,
    /// [class.free]/1), virtual or non-member function (`Some(false)`:
    /// the declaration is invalid, as clang's `setInvalidType`), with a
    /// default argument or as a pack. (Its cv- and ref-qualifiers are
    /// [`Sema::drop_invalid_fn_quals`]'.) `None`: no explicit object
    /// parameter.
    pub(crate) fn explicit_object_member(
        &mut self,
        ds: &DeclSpec,
        params: &[ParamInfo],
        method: bool,
        implicit_static: bool,
    ) -> Option<bool> {
        for p in params.iter().skip(1) {
            if p.explicit_object.is_some() {
                let m = self.diag(DiagId::sema_explicit_object_param_not_first, p.loc).arg(0u8);
                self.emit(m);
            }
        }
        let first = params.first()?;
        let this_loc = first.explicit_object?;
        let which = if !method {
            Some(2u8)
        } else if implicit_static || ds.storage.is_some_and(|(s, _)| s == StorageSpec::Static) {
            Some(0)
        } else if ds.virtual_.is_some() {
            Some(1)
        } else {
            None
        };
        if let Some(w) = which {
            let m =
                self.diag(DiagId::sema_explicit_object_param_nonmember, this_loc).arg(w).arg(0u8);
            self.emit(m);
            return Some(false);
        }
        match first.default_arg {
            DefaultArg::None => {}
            DefaultArg::Unparsed(l, _) => self.error(DiagId::sema_explicit_object_param_default, l),
            DefaultArg::Parsed(e) => {
                let l = if first.default_loc.is_valid() { first.default_loc } else { self.eloc(e) };
                self.error(DiagId::sema_explicit_object_param_default, l);
            }
        }
        if matches!(self.ast.types.view(first.ty.ty()), TypeView::PackExpansion { .. }) {
            self.error(DiagId::sema_explicit_object_param_pack, this_loc);
        }
        Some(true)
    }

    /// [dcl.fct]/6: a cv-qualifier-seq or ref-qualifier is only on the
    /// function type of a non-static member function without an explicit
    /// object parameter (static ones are
    /// [`Sema::check_static_method_quals`]'). clang
    /// (`err_invalid_qualified_function_type`, or
    /// `err_explicit_object_parameter_qualifiers` for an explicit object
    /// member function `explicit_object`) quotes them (cv first) at the
    /// first one written and drops them from the type, so an
    /// instantiation does not report them again.
    /// A function declarator whose only method qualifier is a
    /// nullability keyword (`void f() _Nonnull;`, [`Declarator::
    /// fn_nullability`]): clang's qualifier checks still see a qualifier
    /// list and report it with an empty spelling at the start of the
    /// declaration (`begin`): "non-member function cannot have ''
    /// qualifier" (`id`).
    ///
    /// [`Declarator::fn_nullability`]: crate::declspec::Declarator::fn_nullability
    pub(crate) fn diag_nullability_only_fn_quals(
        &mut self,
        id: DiagId,
        d: &Declarator,
        begin: Loc,
    ) {
        if d.fn_nullability.is_none() {
            return;
        }
        let at = if begin.is_valid() { begin } else { d.loc };
        let msg = self.diag(id, at).arg("");
        self.emit(msg);
    }

    /// C++11 [dcl.constexpr]/8: "A constexpr specifier for a non-static
    /// member function that is not a constructor declares that member
    /// function to be const" (removed by C++14, N3652). `ty` gains the
    /// `const`, with clang's `-Wconstexpr-not-const` at the name and a
    /// fix-it inserting ` const` after the `)`; an out-of-line definition
    /// of a static member function keeps its type (clang
    /// `CheckFunctionDeclaration`, which looks at the redeclared function):
    /// `out_of_line` names it for that lookup.
    pub(crate) fn cxx11_constexpr_const(
        &mut self,
        ty: QualType,
        d: &Declarator,
        out_of_line: Option<DeclName>,
    ) -> QualType {
        if matches!(d.special, Some((SpecialName::Constructor(_) | SpecialName::Destructor(_), _)))
        {
            return ty;
        }
        let Some(Chunk::Function { rparen, .. }) = d.chunks.first() else { return ty };
        let rparen = *rparen;
        // The written prototype: the canonical one drops the trailing
        // return flag, which `this` in a trailing `decltype` needs.
        let Some(p) =
            self.ast.types.proto_of(ty.ty()).or_else(|| self.ast.types.proto(ty)).copied()
        else {
            return ty;
        };
        let info = p.info();
        if info.this_quals().is_const() {
            return ty;
        }
        let params = self.ast.types.params(&p).to_vec();
        if let Some(dname) = out_of_line {
            let cands = self.prev_candidates_dn(dname, d.qualifier);
            // A member function template's pattern too (`template <class>
            // constexpr bool A::g() {...}` for a static `g`).
            let static_prev = cands.into_iter().map(|x| self.templated_or_self(x)).any(|x| {
                self.kind_of(x) == DeclKind::CXXMethod
                    && self.fn_spec(x).storage() == FnStorage::Static
                    && self.fn_params(x).is_some_and(|(qs, _)| {
                        qs.len() == params.len()
                            && qs.iter().zip(&params).all(|(&a, &b)| self.ast.types.same_type(a, b))
                    })
            });
            if static_prev {
                return ty;
            }
        }
        if self.inst.stack.is_empty() {
            let at = self.token_end(rparen).unwrap_or(rparen);
            let w = self
                .diag(DiagId::sema_constexpr_not_const, d.name_loc())
                .fixit(FixIt::insert(at, " const"));
            self.emit(w);
        }
        let exc = self.ast.types.exc_spec(&p);
        let info = info.with_this_quals(info.this_quals() | Quals::CONST);
        self.ast.types.function(p.ret(), &params, info, exc)
    }

    pub(crate) fn drop_invalid_fn_quals(
        &mut self,
        ty: QualType,
        d: &Declarator,
        explicit_object: bool,
        begin: Loc,
    ) -> QualType {
        let Some(p) = self.ast.types.proto(ty).copied() else { return ty };
        let info = p.info();
        let (q, r) = (info.this_quals(), info.ref_qual());
        let id = if explicit_object {
            DiagId::sema_explicit_object_param_qualifier
        } else {
            DiagId::sema_nonmember_fn_quals
        };
        if q.is_empty() && r == RefQual::None {
            self.diag_nullability_only_fn_quals(id, d, begin);
            return ty;
        }
        let spelled = crate::class::members::method_quals_spelling(q, r);
        let at = first_fn_qual_loc(d).unwrap_or(d.loc);
        let msg = self.diag(id, at).arg(spelled);
        self.emit(msg);
        let params = self.ast.types.params(&p).to_vec();
        let exc = self.ast.types.exc_spec(&p);
        let info = info.with_this_quals(Quals::NONE).with_ref_qual(RefQual::None);
        self.ast.types.function(p.ret(), &params, info, exc)
    }

    /// The default argument `= init` of parameter `p` ([dcl.fct.default]),
    /// parsed in place: copy-initialization of the parameter's type
    /// ([dcl.fct.default]/5), stored as [`DefaultArg::Parsed`]. (A default
    /// argument replayed in a complete-class context goes through
    /// [`Sema::act_on_param_default_arg`] instead.)
    /// [dcl.fct.default]/3: "A default argument shall not be specified
    /// for a function parameter pack": clang's "parameter pack cannot
    /// have a default argument" at the `=` `eq`, the argument discarded.
    /// True (and diagnosed) if `ty`, a parameter's type, is a pack.
    pub fn reject_param_pack_default(&mut self, ty: QualType, eq: Loc) -> bool {
        if !matches!(self.ast.types.view(ty.ty()), TypeView::PackExpansion { .. }) {
            return false;
        }
        self.error(DiagId::sema_param_default_argument_on_parameter_pack, eq);
        true
    }

    /// [dcl.fct.default]/3: a default argument on parameter `p` of a
    /// function declarator that is not a function declaration's (a
    /// function pointer, a `typedef`, a type-id, a parameter's own
    /// declarator): clang's `err_param_default_argument_nonfunc` at the
    /// parameter's name (or where it would be); the argument is dropped.
    pub fn act_on_nonfunc_default_arg(&mut self, p: &mut ParamInfo, at: Loc) {
        if p.default_arg == DefaultArg::None {
            return;
        }
        self.error(DiagId::sema_param_default_argument_nonfunc, at);
        p.default_arg = DefaultArg::None;
    }

    #[allow(
        clippy::too_many_lines,
        reason = "checks default-argument conversion, pack/placeholder diagnostics, and selection places"
    )]
    pub fn act_on_param_default_init(&mut self, p: &mut ParamInfo, init: Initializer) {
        let roots: Vec<ExprId> = match &init {
            Initializer::Expr(e) => vec![*e],
            Initializer::Paren(v, _, _) => v.clone(),
            Initializer::List(_) => Vec::new(),
        };
        // [dcl.fct.default]/8-9: a braced default argument's clauses are
        // searched for `this` and parameters too (clang visits the
        // `InitListExpr`).
        let list_refs_ok = match &init {
            Initializer::List(l) if !p.invalid => {
                let mut leaves = Vec::new();
                Self::init_list_leaves(l, &mut leaves);
                // Every clause is checked, so no short-circuiting `all`.
                let mut ok = true;
                for e in leaves {
                    ok &= self.check_default_arg_refs(e);
                }
                ok
            }
            _ => true,
        };
        // [temp.variadic]/12: `void f(int = sizeof(Ts));` (clang
        // reports at the argument's begin).
        let unexpanded = !p.invalid
            && roots.iter().any(|&e| {
                let at = self.begin_loc(e);
                self.diagnose_unexpanded_default_arg(e, at)
            });
        // [dcl.fct.default]/3, after the unexpanded-pack check (clang's
        // `ActOnParamDefaultArgument`); an invalid argument says nothing.
        if !unexpanded
            && !p.invalid
            && !roots.iter().any(|&e| self.has_errors_in(e))
            && self.reject_param_pack_default(p.ty, p.default_loc)
        {
            return;
        }
        let param_place = p.decl.map(|d| self.decl_type_performer(d)).filter(|p| p.is_placed());
        let def_collecting = self.push_attempt_collector();
        // [dcl.fct.default]/1, after the argument's checks (clang
        // `ConvertParamDefaultArgument`): the argument initializes the
        // parameter, whose class type must be complete.
        let incomplete_bad = !p.invalid
            && self.with_selection_place(param_place, |s| s.incomplete_class_rejected(p.ty, p.loc));
        if unexpanded
            || !list_refs_ok
            || !roots.into_iter().all(|e| self.check_default_arg_refs(e))
            || incomplete_bad
        {
            p.invalid = true;
            if let Some(d) = p.decl {
                self.invalidate(d);
            }
        }
        if p.invalid || self.is_error_type(p.ty) {
            if def_collecting {
                let attempts = self.pop_attempt_collector();
                self.finish_param_default_attempts(p.decl, p.loc, param_place, None, attempts);
            }
            if let Initializer::Expr(e) = init {
                p.default_arg = DefaultArg::Parsed(e);
            }
            return;
        }
        let orig_expr = match &init {
            Initializer::Expr(e) => Some(*e),
            _ => None,
        };
        let pi: &ParamInfo = p;
        let e = self.with_selection_place(param_place, |s| {
            s.defer_default_arg_uses(|s| {
                let e = match init {
                    // Initialized at instantiation ([temp.dep.expr]), the
                    // list kept as written (WP-192: a designated list needs
                    // it).
                    Initializer::List(l)
                        if s.ast.types.is_dependent(pi.ty) || s.init_list_type_dependent(&l) =>
                    {
                        s.dependent_init_list(&l)
                    }
                    Initializer::List(mut l) => {
                        let scalar = !s.ast.types.is_array(pi.ty)
                            && s.ast.types.as_record(pi.ty).is_none()
                            && !s.ast.types.is_reference(pi.ty);
                        if scalar && l.items.len() > 1 {
                            let d = s.diag(DiagId::sema_excess_initializers, pi.loc).arg("2");
                            let d = s.with_param_note(d, pi);
                            s.emit(d);
                            l.items.truncate(1);
                            s.init_from_list_at(pi.ty, &l, Some(pi.loc))
                        } else {
                            let note = Some(s.with_param_note_only(pi));
                            s.init_list_entity(pi.ty, &l, pi.loc, ConvCtx::Argument, note)
                        }
                    }
                    Initializer::Expr(e) => {
                        let note = s.with_param_note_only(pi);
                        s.convert_default_arg(e, pi.ty, pi.loc, note)
                    }
                    Initializer::Paren(v, l, _) => s.recover(pi.ty, &v, l),
                };
                s.note_default_init_full_expr();
                s.act_on_full_expr(e)
            })
        });
        if def_collecting {
            let attempts = self.pop_attempt_collector();
            let udc = match orig_expr {
                Some(orig) => self.udc_performer_of_expr(e, orig),
                None => self.udc_performer_of_new_expr(e),
            };
            self.finish_param_default_attempts(p.decl, p.loc, param_place, udc, attempts);
        }
        if !self.check_default_arg_locals(e) {
            p.invalid = true;
            if let Some(d) = p.decl {
                self.invalidate(d);
            }
        }
        self.store_param_default(p, e);
    }

    /// The expressions of `l`'s clauses, nested lists flattened, in order.
    fn init_list_leaves(l: &crate::init::InitList, out: &mut Vec<ExprId>) {
        for i in &l.items {
            match &i.value {
                crate::init::InitValue::Expr(e) => out.push(*e),
                crate::init::InitValue::List(n) => Self::init_list_leaves(n, out),
            }
        }
    }

    /// Stores converted default argument `e` in `p`.
    fn store_param_default(&mut self, p: &mut ParamInfo, e: ExprId) {
        // An erroneous default argument makes the parameter, and so its
        // function, invalid (clang's `ActOnParamDefaultArgumentError`).
        if self.has_errors_in(e) {
            p.invalid = true;
            if let Some(d) = p.decl {
                self.invalidate(d);
            }
        }
        p.default_arg = DefaultArg::Parsed(e);
    }

    /// [dcl.fct.default]/9: a parameter shall not appear as a
    /// potentially-evaluated expression in a default argument (clang's
    /// `CheckDefaultArgumentVisitor`: "default argument references
    /// parameter"). False after a diagnostic, for the first such use.
    /// Lambda bodies are not searched (their captures are checked with
    /// the lambda).
    pub fn check_default_arg_refs(&mut self, e: ExprId) -> bool {
        use kiln_ast::expr::NonOdrUse;
        let mut ok = true;
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            let n = self.ast.exprs.get(x);
            match n.kind() {
                ExprKind::LambdaExpr => {
                    // [expr.prim.lambda.capture]/9: a lambda in a default
                    // argument captures nothing; an init-capture's
                    // initializer is checked; the body is not.
                    let caps = self.ast.exprs.lambda(x).captures.clone();
                    for c in &caps {
                        if c.init {
                            if let Some(i) = c.var.and_then(|v| self.ast.decls.var(v)?.init) {
                                stack.push(i);
                            }
                            continue;
                        }
                        let m = self.diag(DiagId::sema_lambda_capture_default_arg, c.loc);
                        self.emit(m);
                        ok = false;
                        break;
                    }
                    continue;
                }
                ExprKind::CXXThisExpr => {
                    // [dcl.fct.default]/8.
                    self.error(DiagId::sema_param_default_argument_references_this, n.loc());
                    ok = false;
                }
                ExprKind::DeclRefExpr => {
                    let d = self.ast.exprs.decl(x);
                    let nou = self.ast.exprs.non_odr_use(x);
                    let kind = self.kind_of(d);
                    if kind == DeclKind::ParmVar && nou != NonOdrUse::Unevaluated {
                        let name = self.ast.decls.get(d).name();
                        let text = self.decl_name_str(name);
                        let msg = self
                            .diag(DiagId::sema_param_default_argument_references_param, n.loc())
                            .arg(text);
                        self.emit(msg);
                        ok = false;
                    }
                }
                _ => {}
            }
            let mut kids = self.ast.exprs.children(x, &self.ast.lists);
            kids.reverse();
            stack.extend(kids);
        }
        ok
    }

    /// [dcl.fct.default]/7: a local variable is not odr-used in a default
    /// argument (clang's `CheckDefaultArgumentVisitor`, "default argument
    /// references local variable"). Run on the converted full-expression
    /// `e`, so a use the lvalue-to-rvalue conversion makes a constant
    /// non-odr-use is accepted. Every use is reported; false then. Lambda
    /// bodies are not searched, init-captures are; not re-run when
    /// instantiating.
    pub(crate) fn check_default_arg_locals(&mut self, e: ExprId) -> bool {
        use kiln_ast::expr::NonOdrUse;
        if !self.inst.stack.is_empty() {
            return true;
        }
        let mut ok = true;
        // Inside a template definition uses are not marked; the
        // lvalue-to-rvalue operands are the constant candidates
        // ([basic.def.odr]/5), as `act_on_full_expr` computes them.
        let mut constant = Vec::new();
        let templ = self.in_template();
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            let n = self.ast.exprs.get(x);
            match n.kind() {
                ExprKind::ImplicitCastExpr
                    if templ && self.ast.exprs.cast_kind(x) == CastKind::LValueToRValue =>
                {
                    self.l2r_potential_results(self.ast.exprs.operand(x), &mut constant);
                }
                ExprKind::LambdaExpr => {
                    let caps = self.ast.exprs.lambda(x).captures.clone();
                    for c in caps.iter().rev().filter(|c| c.init) {
                        if let Some(i) = c.var.and_then(|v| self.ast.decls.var(v)?.init) {
                            stack.push(i);
                        }
                    }
                    continue;
                }
                ExprKind::DeclRefExpr => {
                    let d = self.ast.exprs.decl(x);
                    if self.ast.exprs.non_odr_use(x) == NonOdrUse::None
                        && self.is_local_var_entity(d)
                        && !(templ && self.constant_in_template(d, x, &constant))
                    {
                        let name = self.ast.decls.get(d).name();
                        let text = self.decl_name_str(name);
                        let at = self.begin_loc(x);
                        let msg = self
                            .diag(DiagId::sema_param_default_argument_references_local, at)
                            .arg(text);
                        self.emit(msg);
                        ok = false;
                    }
                }
                _ => {}
            }
            let mut kids = self.ast.exprs.children(x, &self.ast.lists);
            kids.reverse();
            stack.extend(kids);
        }
        ok
    }

    /// Whether reference `x` to `d` in a template definition would not be
    /// an odr-use (`constant`: the lvalue-to-rvalue operands).
    fn constant_in_template(&mut self, d: DeclId, x: ExprId, constant: &[ExprId]) -> bool {
        let is_ref =
            self.ast.types.is_reference(self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR));
        (is_ref || constant.contains(&x)) && self.usable_in_constant_expressions(d)
    }

    /// A variable declared at block scope (clang `VarDecl::isLocalVarDecl`,
    /// including `static`, `extern` and `thread_local` ones), or a
    /// structured binding of one.
    fn is_local_var_entity(&self, d: DeclId) -> bool {
        let v = match self.kind_of(d) {
            DeclKind::Var => d,
            DeclKind::Binding => match self.ast.decls.binding_decomp(d) {
                Some(v) => v,
                None => return false,
            },
            _ => return false,
        };
        self.ast.decls.lexical_ctx(v).is_some_and(|c| self.kind_of(c).is_function())
    }

    /// Attaches clang's "passing argument to parameter 'p' here" note.
    pub(crate) fn with_param_note(&self, d: kiln_diag::Diag, p: &ParamInfo) -> kiln_diag::Diag {
        d.with_note(self.with_param_note_only(p))
    }

    /// clang's "passing argument to parameter 'p' here" note for the
    /// parameter being declared.
    fn with_param_note_only(&self, p: &ParamInfo) -> kiln_diag::Diag {
        match p.name {
            None => self.diag(DiagId::note_parameter_here, p.loc),
            Some((n, _)) => self
                .diag(DiagId::note_parameter_named_here, p.loc)
                .arg(self.ast.symbols().as_str(n).to_string()),
        }
    }

    /// Copy-initializes a parameter of type `pty` declared at `ploc` from
    /// its default argument `e` ([dcl.fct.default]/5). As clang does
    /// (`InitializationKind::CreateCopy(Param->getLocation(), ..)`), a
    /// failure is reported at the parameter with the "passing argument to
    /// parameter here" note `note`.
    pub(crate) fn convert_default_arg(
        &mut self,
        e: ExprId,
        pty: QualType,
        ploc: Loc,
        note: kiln_diag::Diag,
    ) -> ExprId {
        if self.is_err_expr(e) {
            return e;
        }
        let to = if self.ast.types.is_reference(pty) { pty } else { conv::strip_cv(self, pty) };
        if self.ast.types.as_record(to).is_some()
            && !self.ast.types.is_dependent(to)
            && !self.expr_is_type_dependent(e)
        {
            let why = crate::class::DeletedAs::Param(note.clone());
            let built = if self.ast.types.as_record(self.ety(e)).is_some() {
                self.construct_from_class(e, to, ConvCtx::Argument, ploc, why)
            } else {
                self.convert_to_class(e, to, ConvCtx::Argument, ploc, why)
            };
            if let Some(x) = built {
                return x;
            }
        }
        // [over.over] against the parameter: a failure keeps clang's
        // "passing argument to parameter" note after the candidates.
        // A class parameter type is no target: its converting constructor
        // takes the set. Mirror `conv::convert_overload_set` so default
        // arguments perform the same check + perform resolutions as other
        // copy-initializations (spec/sema-lambda.md §3.5, WP-4899).
        let mut ref_temp_overload = None;
        let e = if self.ety(e) == QualType::OVERLOAD
            && self.overload_operand(e).is_some()
            && !self.overload_set_converts_to_class(e, pty, crate::overload::ics::IcsOptions::NONE)
        {
            let is_ref = self.ast.types.is_reference(pty);
            let has_tmpl = self.overload_has_template_candidate(e);
            if !is_ref && has_tmpl {
                self.holding_pending_uses(|s| {
                    let _ = s.address_match(e, pty);
                });
            }
            let at = self.begin_loc(e);
            let ctx = crate::overload::address::AddrCtx::Convert;
            let noted = Some(note.clone());
            let Some(x) = self.resolve_address_of_overloaded_noted(e, pty, true, ctx, at, noted)
            else {
                let loc = self.ast.exprs.get(e).loc();
                return self.recover(pty, &[e], loc);
            };
            if is_ref || has_tmpl {
                self.forget_template_id(x);
            }
            if is_ref && has_tmpl {
                let referee = self.non_reference(pty);
                let r_un = self.ast.types.unqualified(self.ast.types.canonical(referee));
                if !self.ast.types.is_function(r_un) {
                    ref_temp_overload = Some((e, r_un));
                }
            }
            x
        } else {
            e
        };
        match conv::implicit_convert(self, e, pty, ConvCtx::Argument) {
            Ok(x) => {
                if let Some((orig, r_un)) = ref_temp_overload {
                    self.holding_pending_uses(|s| {
                        let _ = s.address_match(orig, r_un);
                    });
                }
                x
            }
            Err(err) => {
                let d = err.diag_at(self, ploc).with_note(note);
                self.emit(d);
                let loc = self.ast.exprs.get(e).loc();
                self.recover(pty, &[e], loc)
            }
        }
    }

    /// Attaches selection attempts raised during parameter default-argument
    /// completion or copy-initialization to an emitted UDC row, else to the
    /// parameter's declared type place (`decl_type_place`), else to an
    /// on-demand `TokenLessRole::DeclInit` row at `ploc`.
    pub(crate) fn finish_param_default_attempts(
        &mut self,
        decl: Option<DeclId>,
        ploc: Loc,
        param_place: Option<crate::performer::Performer>,
        udc: Option<crate::performer::Performer>,
        attempts: crate::written_keys::AttemptBuf,
    ) {
        if attempts.is_empty() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        if let Some(place) = udc.or(param_place) {
            self.attach_selection_attempts_held(place, attempts);
        } else {
            self.finish_decl_init_attempts(decl, ploc, attempts);
        }
    }

    /// clang's "passing argument to parameter 'p' here" note (the name is
    /// optional) for the parameter declaration `p`.
    pub(crate) fn param_decl_note(&self, p: DeclId) -> kiln_diag::Diag {
        let n = self.ast.decls.get(p);
        if n.name().is_empty() {
            return self.diag(DiagId::note_parameter_here, n.loc());
        }
        self.diag(DiagId::note_parameter_named_here, n.loc())
            .arg(self.decl_arg(p).trim_matches('\'').to_string())
    }

    /// True if `q` is an undeduced plain `auto` (not `decltype(auto)`,
    /// nor a constrained `C auto`: clang's `isConstrained` check for a
    /// trailing return type, [dcl.fct]/2).
    fn is_plain_auto(&self, q: QualType) -> bool {
        q.quals().is_empty()
            && matches!(
                self.ast.types.view(q.ty()),
                TypeView::Auto { keyword: AutoKeyword::Auto, deduced: None, concept: None, .. }
            )
    }

    /// Whether `ty` is the undeduced `decltype(auto)` placeholder itself
    /// (the decl-specifier's type before a declarator chunk applies).
    fn is_written_decltype_auto(&self, ty: QualType) -> bool {
        matches!(
            self.ast.types.view(ty.ty()),
            TypeView::Auto { keyword: AutoKeyword::DecltypeAuto, deduced: None, .. }
        )
    }

    /// The C++11 error for a function declarator without a trailing
    /// return type whose decl-specifier type `base` is a placeholder
    /// (clang `err_auto_missing_trailing_retty` for `auto`,
    /// `err_deduced_return_type` for `decltype(auto)`); `None` otherwise.
    fn cxx11_deduced_return(&self, base: QualType) -> Option<DiagId> {
        match self.ast.types.view(base.ty()) {
            TypeView::Auto { keyword: AutoKeyword::Auto, deduced: None, .. } => {
                Some(DiagId::sema_auto_missing_trailing_return)
            }
            TypeView::Auto { keyword: AutoKeyword::DecltypeAuto, deduced: None, .. } => {
                Some(DiagId::sema_deduced_return_type_cxx14)
            }
            _ => None,
        }
    }

    /// `decltype(auto)` under a pointer, reference or array declarator
    /// ([dcl.type.auto.deduct]/5): clang's selector (`pointer to`,
    /// `reference to`, `array of`).
    fn decltype_auto_compound(&self, ty: QualType, chunk: &Chunk) -> Option<u8> {
        if !self.is_written_decltype_auto(ty) {
            return None;
        }
        match chunk {
            Chunk::Pointer { .. } | Chunk::MemberPointer { .. } => Some(0),
            Chunk::LRef { .. } | Chunk::RRef { .. } => Some(1),
            Chunk::Array { .. } => Some(2),
            Chunk::Function { .. } => None,
        }
    }

    /// [dcl.fct]/6: a pointer or reference to an abominable function type
    /// (one with a cv-qualifier-seq or ref-qualifier) is ill-formed
    /// (clang's `checkQualifiedFunction`, also run when substitution
    /// rebuilds `T*` / `T&` / `T&&`, a SFINAE error there).
    pub(crate) fn check_qualified_function(
        &mut self,
        ty: QualType,
        reference: bool,
        loc: Loc,
    ) -> bool {
        let Some(p) = self.ast.types.proto(ty).copied() else { return false };
        let info = p.info();
        let (q, r) = (info.this_quals(), info.ref_qual());
        if q.is_empty() && r == RefQual::None {
            return false;
        }
        // The type is named only when written through sugar (a typedef or
        // a substituted parameter), not declarator grouping parens
        // (clang's `isa<FunctionType>` on the paren-stripped type).
        let mut inner = ty;
        while let TypeView::Paren(p) = self.ast.types.view(inner.ty()) {
            inner = p;
        }
        let direct = matches!(self.ast.types.view(inner.ty()), TypeView::Function(_));
        let msg = self
            .diag(DiagId::sema_compound_qualified_function_type, loc)
            .arg(u8::from(reference))
            .arg(u8::from(!direct))
            .arg(self.ty_arg(ty))
            .arg(crate::class::members::method_quals_spelling(q, r));
        self.emit(msg);
        true
    }

    fn chunk_loc(chunk: &Chunk) -> Loc {
        match chunk {
            Chunk::Pointer { loc, .. }
            | Chunk::MemberPointer { loc, .. }
            | Chunk::LRef { loc }
            | Chunk::RRef { loc }
            | Chunk::Array { loc, .. }
            | Chunk::Function { loc, .. } => *loc,
        }
    }

    // -- declarations ------------------------------------------------------------

    /// Records the namespace definition the declaration `x` of a
    /// declarator qualified by `q` belongs to: a namespace qualifier names
    /// the latest opening, the one its lookup found (clang
    /// `computeDeclContext` of the nested-name-specifier), where `q` and
    /// `x`'s `ctx` are the first (spec/ast.md §4.2 `written_ns`, WP-2725).
    pub(crate) fn note_written_ns(&mut self, x: DeclId, q: Option<DeclId>) {
        if let Some(q) = q
            && self.kind_of(q) == DeclKind::Namespace
        {
            let ns = self.ast.latest(q);
            self.ast.decls.set_written_ns(x, ns);
        }
    }

    /// Records the namespace opening a template specialization or explicit
    /// instantiation `x` is written in (or that namespace qualifier `q`
    /// names) in `DeclArena::written_ns` (spec/ast.md §4.1; WP-2626,
    /// WP-4738).
    pub(crate) fn note_spec_written_ns(&mut self, x: DeclId, q: Option<DeclId>, lexical: DeclId) {
        if let Some(q) = q
            && self.kind_of(q) == DeclKind::Namespace
        {
            self.note_written_ns(x, Some(q));
        } else {
            let ns = self.ast.redecl_context(lexical);
            if self.kind_of(ns) == DeclKind::Namespace {
                self.ast.decls.set_written_ns(x, ns);
            }
        }
    }

    /// The context a declarator declares into, and its lexical context.
    pub(crate) fn decl_contexts(&self, d: &Declarator) -> (DeclId, DeclId) {
        if let Some(q) = d.qualifier {
            (q, self.ctx)
        } else {
            let c = self.block_decl_ctx();
            (c, c)
        }
    }

    /// When a qualified function, function template, variable, or variable
    /// template declaration (`L::x`) redeclares an entity inside an inline
    /// namespace of `L` (`L::v1::x`), its semantic context is that inline
    /// namespace (matching clang), while `note_written_ns` /
    /// `set_decl_qualifier` still records the written qualifier `L` (WP-4235).
    /// Tag declarations (`struct L::C`, `enum L::E`, class templates) keep the
    /// written outer namespace `L` as `Decl::ctx()` to match clang's ABI.
    /// The namespace of an entity first declared at block scope is the
    /// innermost one around the block ([dcl.meaning.general]/3.5, WP-5751).
    fn redecl_inline_ns_ctx(&self, ctx: DeclId, qualified: bool, prev: Option<DeclId>) -> DeclId {
        let home = |p: DeclId| {
            if self.ast.is_block_scope_extern(p) {
                return Some(self.ast.enclosing_namespace_by_ctx(p));
            }
            self.ast.decls.get(p).ctx().map(|c| self.ast.redecl_context(c))
        };
        match prev.and_then(home) {
            Some(pctx)
                if qualified
                    && matches!(
                        self.kind_of(ctx),
                        DeclKind::Namespace | DeclKind::TranslationUnit
                    )
                    && self.kind_of(pctx) == DeclKind::Namespace
                    && self.ast.primary_context(pctx) != self.ast.primary_context(ctx) =>
            {
                pctx
            }
            _ => ctx,
        }
    }

    /// The context an unqualified declaration in the current scope
    /// belongs to: [`Sema::ctx`], except in a block scope whose context
    /// is still a class, the compound statement of a GNU statement
    /// expression in a default member initializer or a member function's
    /// default argument (`struct L { int m = ({ int t = 2; t; }); };` in
    /// a function body; spec/sema.md §5.8). Such a declaration is a
    /// local of the function enclosing the class, as in clang (whose
    /// `CurContext` there is that function: a `static` local mangles as
    /// one of it), not a member of the class (WP-2474).
    pub(crate) fn block_decl_ctx(&self) -> DeclId {
        let in_block = self
            .scopes
            .iter()
            .rev()
            .find(|s| !s.is_transparent())
            .is_some_and(|s| matches!(s.kind, ScopeKind::Block | ScopeKind::Control));
        if in_block
            && self.kind_of(self.ctx).payload() == kiln_ast::decl::PayloadClass::Record
            && let Some(f) = self.enclosing_function(self.ctx)
        {
            return f;
        }
        self.ctx
    }

    /// The declarations of `name` a declaration may redeclare (redeclaration
    /// lookup, declaration order).
    pub(crate) fn prev_candidates(&self, name: Symbol, qualifier: Option<DeclId>) -> Vec<DeclId> {
        self.prev_candidates_dn(DeclName::ident(name), qualifier)
    }

    /// [`Sema::prev_candidates`] for any declaration name.
    pub(crate) fn prev_candidates_dn(
        &self,
        name: DeclName,
        qualifier: Option<DeclId>,
    ) -> Vec<DeclId> {
        match qualifier {
            // [class.mfct]/3, [class.static.data]/3: an out-of-line
            // definition redeclares a member of that class itself, never
            // one inherited from a base or introduced only by a class-scope
            // using-declaration (WP-5521).
            Some(q) if self.kind_of(q) == DeclKind::CXXRecord => {
                let def = self.ast.definition(q).unwrap_or(q);
                let mut v = self.lookup_in_dn(def, name, LookupKind::Ordinary).found;
                v.retain(|&d| {
                    !matches!(
                        self.kind_of(d),
                        DeclKind::UsingShadow
                            // Defensive: current constructor callers use their own
                            // `.found` / friend / specialization paths, so
                            // `ConstructorUsingShadow` is unreachable here today; kept
                            // so any future `prev_candidates_dn` caller cannot chain
                            // through an inherited-constructor using-declaration.
                            | DeclKind::ConstructorUsingShadow
                            | DeclKind::UnresolvedUsingValue
                            | DeclKind::UnresolvedUsingTypename
                    )
                });
                v
            }
            // [dcl.meaning]/1, [namespace.memdef]: redeclaration lookup in a
            // nominated namespace searches only that namespace and its inline
            // namespace set, never namespaces nominated by using-directives.
            Some(q) => self.lookup_in_dn(q, name, LookupKind::Ordinary).decls,
            None => {
                let mut v = self.current_scope_raw_dn(name);
                v.retain(|&d| self.kind_of(d) != DeclKind::UsingShadow);
                v
            }
        }
    }

    /// The member among `found` (an out-of-line member function
    /// declaration's redeclaration lookup) that is neither a function, a
    /// function template nor a class or enumeration, when no function is
    /// found: a variable, data member, type alias or enumerator, which the
    /// declaration redefines as a different kind of symbol (clang
    /// `MergeFunctionDecl`; a tag name is hidden and matches nothing).
    pub(crate) fn non_function_member(&self, found: &[DeclId]) -> Option<DeclId> {
        let is_fn = |d: DeclId| {
            let k = self.kind_of(self.ast.strip_shadow(d));
            k.payload() == kiln_ast::decl::PayloadClass::Function || k == DeclKind::FunctionTemplate
        };
        if found.iter().any(|&d| is_fn(d)) {
            return None;
        }
        found.iter().copied().find(|&d| {
            !is_tag_kind(self.kind_of(d))
                && !self.ast.decls.get(d).has(DeclFlags::INVALID)
                && !matches!(
                    self.kind_of(d),
                    DeclKind::UsingShadow
                        | DeclKind::UnresolvedUsingValue
                        | DeclKind::UnresolvedUsingTypename
                )
        })
    }

    /// Previous declarations of `name` that `d` may redeclare.
    pub(crate) fn find_prev(&self, name: Symbol, qualifier: Option<DeclId>) -> Option<DeclId> {
        let found = self.prev_candidates(name, qualifier);
        // A template declaration redeclares a template (its latest
        // pattern); any other declaration skips templates.
        let templ = self.templ.cur.is_some();
        found.into_iter().rev().find_map(|d| {
            let k = self.ast.decls.get(d).kind();
            if is_tag_kind(k) {
                None
            } else if is_template_kind(k) {
                if templ { self.pattern_of(d).map(|p| self.ast.latest(p)) } else { None }
            } else if templ {
                None
            } else {
                Some(d)
            }
        })
    }

    /// The previous declaration an `extern` variable declaration
    /// redeclares: an ordinary previous declaration, else, at block scope,
    /// one in the innermost enclosing namespace ([basic.link]/6), else a
    /// block-scope declaration of the same entity ([`Sema::local_externs`]).
    fn find_prev_linkage(&self, name: Symbol, qualifier: Option<DeclId>) -> Option<DeclId> {
        if let Some(p) = self.find_prev(name, qualifier) {
            return Some(p);
        }
        if let Some(q) = qualifier {
            // A block-scope declaration ([basic.link]/8, WP-5751). Those of
            // two entities, in two namespaces of the inline namespace set,
            // are no previous declaration (clang, GCC), nor is one that an
            // instantiation of another module's template made here.
            if self.primary_template_head() {
                return None;
            }
            let mut local = self.local_extern_redecl_set_qualified(q, DeclName::ident(name));
            local.retain(|&d| {
                let written = self.local_extern_written(d);
                !self.is_invalid_decl(d)
                    && self.ast.module_attachment(d) == self.ast.module_attachment(written)
            });
            let last = local.pop()?;
            let entity = self.ast.first(last);
            return local.iter().all(|&d| self.ast.first(d) == entity).then_some(last);
        }
        let ns = self.enclosing_namespace()?;
        if self.in_local_scope()
            && let Some(p) =
                self.lookup_in(ns, name, LookupKind::Ordinary).decls.into_iter().rev().find(|&d| {
                    matches!(self.ast.decls.get(d).kind(), DeclKind::Var | DeclKind::Function)
                        && !self.is_block_entity_of_inline_ns(ns, d)
                })
        {
            return Some(p);
        }
        // A variable template redeclares no block-scope variable; it
        // conflicts with one (`form_kind_conflict`, WP-3856).
        if self.primary_template_head() {
            return None;
        }
        self.local_externs_named(ns, name).rev().find(|&d| !self.is_invalid_decl(d))
    }

    /// The previous declaration a function declaration `new` redeclares
    /// ([basic.scope.scope]/4): a corresponding ordinary previous
    /// declaration, else, at block scope, one in the innermost enclosing
    /// namespace ([basic.link]/6), else a block-scope declaration of the
    /// same entity ([`Sema::local_externs`]).
    #[inline(never)]
    fn find_prev_function(
        &mut self,
        dname: DeclName,
        qualifier: Option<DeclId>,
        new: NewFn,
        loc: Loc,
    ) -> Result<Option<DeclId>, ()> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("find_prev_function");
        let (mut found, raw) = if let Some(q) = qualifier
            && matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit)
        {
            let lookup = self.lookup_in_dn(q, dname, LookupKind::Ordinary);
            (lookup.decls, lookup.found)
        } else {
            (self.prev_candidates_dn(dname, qualifier), Vec::new())
        };
        let visible = if qualifier.is_some() { found.clone() } else { Vec::new() };
        // A friend of a templated class is not visible to redeclaration
        // lookup until instantiated: a later namespace-scope declaration
        // declares a new function, matched by the friend's
        // instantiations ([temp.friend]/9, [temp.inst]/3; clang leaves a
        // friend of a dependent context out of its namespace's lookup).
        // One that redeclared an earlier function (a qualified friend)
        // stands for it (`is_undeclared_pattern_friend_fn`); one keying an
        // entity, or linked to a friend that keys one, never does: the
        // declaration outside a pattern keyed by it is found instead.
        found.retain(|&x| !self.is_undeclared_pattern_friend_fn(x));
        if qualifier.is_some() {
            // A declaration whose parameter needed the missing-`typename`
            // recovery is invalid: a qualified redeclaration does not
            // match it (clang 19; clang 22 keeps the recovered
            // declaration valid, spec/sema.md §1.1).
            found.retain(|&x| {
                self.clang_compat >= 22
                    || !self.missing_typename_fns.contains(&x)
                        && !self
                            .pattern_of(x)
                            .is_some_and(|p| self.missing_typename_fns.contains(&p))
            });
        }
        let prev = if qualifier.is_some() {
            self.pick_prev_function_first(&found, new)
        } else {
            self.pick_prev_function(&found, new)
        };
        if let Some(p) = prev {
            if let Some(q) = qualifier
                && self.diagnose_qualified_fn_using_conflict(q, p, &raw, loc)
            {
                return Err(());
            }
            return Ok(Some(p));
        }
        if let Some(q) = qualifier {
            // A function first declared by a friend declaration is a member
            // of the namespace, invisible to qualified lookup but nominable
            // there, so `void N::f(C &) {}` redeclares the friend
            // ([dcl.meaning.general]/2.3, [namespace.memdef]/3; clang's
            // redeclaration lookup sees hidden friends, inline namespaces
            // included for qualified lookup).
            if !matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit) {
                return Ok(None);
            }
            // Only the hidden ones: a declaration qualified lookup found
            // was already considered (and filtered) above.
            let mut hidden: Vec<DeclId> = self
                .redecl_candidates(q, dname, &new)
                .into_iter()
                .filter(|&(d, _)| {
                    self.kind_of(d) != DeclKind::UsingShadow && !self.is_dependent_friend_fn(d)
                })
                .map(|(d, _)| d)
                .collect();
            hidden.retain(|x| !visible.contains(x));
            if let Some(p) = self.pick_prev_function_first(&hidden, new) {
                return Ok(Some(p));
            }
            // Last, a block-scope declaration ([basic.link]/8, WP-5751).
            let local = self.local_extern_redecl_set_qualified(q, dname);
            return Ok(self.pick_prev_function_first(&local, new));
        }
        let Some(ns) = self.enclosing_namespace() else { return Ok(None) };
        let mut cands: Vec<DeclId> = Vec::new();
        if self.in_local_scope() {
            // A dependent block-scope function declaration in a template
            // pattern (e.g. `T foo(int);`) is matched when instantiated, not
            // against a namespace-scope declaration in the pattern (clang
            // `CheckFunctionDeclaration`; WP-3927).
            if self.in_template() && self.ast.types.is_dependent(new.ty) {
                return Ok(None);
            }
            // [basic.link]/6, [dcl.meaning.general]/3.5: a block-scope
            // function declaration's target scope is the innermost enclosing
            // namespace scope (including inline namespaces, operators,
            // literal operators, and hidden friends, excluding dependent
            // friends of uninstantiated class templates; a using-shadow of a
            // variable still conflicts per [namespace.udecl]/11, WP-3856,
            // while a using-shadow of a function is not redeclared; WP-3927).
            cands.extend(self.redecl_candidates(ns, dname, &new).into_iter().filter_map(
                |(d, _)| {
                    let t = self.ast.strip_shadow(d);
                    let k = self.kind_of(t);
                    let ok = if t == d {
                        matches!(k, DeclKind::Var | DeclKind::Function)
                            && !self.is_dependent_friend_fn(t)
                            && !self.is_block_entity_of_inline_ns(ns, t)
                    } else {
                        k == DeclKind::Var
                    };
                    ok.then_some(t)
                },
            ));
        }
        cands.extend(self.local_extern_redecl_set(ns, dname));
        cands.sort_unstable();
        cands.dedup();
        Ok(self.pick_prev_function(&cands, new))
    }

    /// Whether `decl` (or any declaration on its redeclaration chain, such as
    /// an `extern "C"` redeclaration in the namespace alongside a `using`)
    /// belongs to `qualifier` or its inline namespace set
    /// ([dcl.meaning.general]/3, [basic.scope.scope]/7, [temp.expl.spec]/3).
    pub(crate) fn decl_in_namespace_or_inline_set(&self, qualifier: DeclId, decl: DeclId) -> bool {
        let qualifier = self.ast.primary_context(self.ast.redecl_context(qualifier));
        let mut cur = Some(self.ast.latest(decl));
        while let Some(d) = cur {
            let mut owner = self
                .ast
                .decls
                .get(d)
                .ctx()
                .map(|c| self.ast.primary_context(self.ast.redecl_context(c)));
            while let Some(ns) = owner {
                if ns == qualifier {
                    return true;
                }
                if !self
                    .ast
                    .decls
                    .namespace(ns)
                    .is_some_and(kiln_ast::decl::NamespaceData::is_inline)
                {
                    break;
                }
                owner = self
                    .ast
                    .decls
                    .get(ns)
                    .ctx()
                    .map(|p| self.ast.primary_context(self.ast.redecl_context(p)));
            }
            cur = self.ast.prev(d);
        }
        false
    }

    /// [dcl.meaning.general]/3 and [basic.scope.scope]/7: a qualified function
    /// or function-template declarator-id must nominate a declaration of the
    /// qualifier namespace or its inline namespace set, not a target brought
    /// in only by a using-declaration (WP-4597).
    fn diagnose_qualified_fn_using_conflict(
        &self,
        qualifier: DeclId,
        prev: DeclId,
        raw: &[DeclId],
        loc: Loc,
    ) -> bool {
        let first = self.ast.first(prev);
        let shadow = raw.iter().copied().find(|&candidate| {
            if self.kind_of(candidate) != DeclKind::UsingShadow {
                return false;
            }
            let target = self.ast.strip_shadow(candidate);
            let target = self.pattern_of(target).unwrap_or(target);
            self.ast.first(target) == first
        });
        let Some(shadow) = shadow else { return false };
        if self.decl_in_namespace_or_inline_set(qualifier, prev) {
            return false;
        }
        let target = self.ast.strip_shadow(shadow);
        let msg = self
            .diag(DiagId::sema_using_decl_conflict_reverse, loc)
            .with_note(self.diag(DiagId::note_using_decl_target, self.decl_loc(target)))
            .with_note(self.diag(DiagId::note_using_decl, self.decl_loc(shadow)));
        self.emit(msg);
        true
    }

    /// Whether the friend `d` naming a member function of class `ctx`
    /// from templated class `lexical` waits for instantiation to be
    /// matched (WP-1110): its declarator depends on the enclosing
    /// templates (its own template head, its type, or its
    /// nested-name-specifier), it names no member of the current
    /// instantiation, and no member found now matches it. The class's
    /// functions are then matched with the substituted signature
    /// ([temp.friend]/1, [class.friend]/10, [temp.res.general]/3). A name
    /// that finds nothing, or something other than functions, is still
    /// diagnosed now (clang). A local class of a function template (or of
    /// a generic lambda) is templated as well ([temp.pre]/8).
    fn defers_method_friend(
        &mut self,
        method_friend: bool,
        d: &Declarator,
        dname: DeclName,
        (ctx, lexical): (DeclId, DeclId),
        new_fn: NewFn,
    ) -> bool {
        if !method_friend
            || d.qualifier.is_none()
            || !(self.in_templated_class(Some(lexical))
                || self.ast.decls.get(lexical).flags().contains(DeclFlags::DEPENDENT_CTX))
        {
            return false;
        }
        let dep_nns = d
            .qualifier_nns
            .filter(|&n| self.ast.types.nns_flags(n).intersects(TypeFlags::DEPENDENT));
        if new_fn.head.is_none() && !self.ast.types.is_dependent(new_fn.ty) && dep_nns.is_none() {
            return false;
        }
        // A member of the current instantiation is declared in the class
        // itself (or an enclosing one): matched now.
        if self.encloses(ctx, lexical) {
            return false;
        }
        if self.kind_of(ctx) != DeclKind::CXXRecord {
            return dep_nns.is_some();
        }
        self.declare_implicit_named(ctx, dname);
        // Keep `.decls` (unwrapping non-dependent base `UsingShadow`s) here,
        // unlike `prev_candidates_dn`: deferral holds when every entry in
        // `found` is a function or `FunctionTemplate` (so e.g. `friend void
        // FnDer::f(U);` or a dependent qualifier with only a non-dependent
        // base `using A::f;` defers). An `UnresolvedUsingValue` in `found`
        // makes `functions` false and falls through to definition-time
        // matching/rejection (known gap tracked as WP-5528).
        let def = self.ast.definition(ctx).unwrap_or(ctx);
        let found = self.lookup_in_dn(def, dname, LookupKind::Ordinary).decls;
        let functions = found.iter().all(|&x| {
            let k = self.kind_of(self.ast.strip_shadow(x));
            k.payload() == kiln_ast::decl::PayloadClass::Function || k == DeclKind::FunctionTemplate
        });
        if !functions {
            return false;
        }
        // A dependent qualifier (`B<T>::`) names another specialization
        // at each instantiation: the primary pattern's members are not
        // what it names (an explicit specialization may differ), and the
        // pattern's parameters alias the enclosing template's (`W<T>&` in
        // `B<T>` vs in `W<T>`), so a match now would be spurious.
        if dep_nns.is_some() {
            return true;
        }
        if found.is_empty() {
            return false;
        }
        let matched = self.pick_prev_function(&found, new_fn).is_some_and(|p| {
            self.kind_of(p) == DeclKind::CXXMethod
                && self
                    .declared_fn_type(p)
                    .is_some_and(|pty| self.same_ignoring_exc_spec(pty, new_fn.ty))
        });
        !matched
    }

    /// The previous declaration member function declaration `new`
    /// redeclares among the members of its class named `dname`
    /// (`qualifier`: the class of an out-of-line declaration), and, when
    /// `other_kind` (an out-of-line definition, not a friend), the member
    /// of another kind it would redefine ([`Sema::non_function_member`]).
    #[inline(never)]
    fn member_redecl_prev(
        &mut self,
        dname: DeclName,
        qualifier: Option<DeclId>,
        new: NewFn,
        other_kind: bool,
    ) -> (Option<DeclId>, Option<DeclId>) {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("member_redecl_prev");
        // Redeclaration lookup in the class declares the implicit members
        // it can find (`friend F &F::operator=(const F &);`, clang
        // `DeclareImplicitMemberFunctionsWithName`).
        if let Some(q) = qualifier {
            self.declare_implicit_named(q, dname);
        }
        let found = match qualifier {
            Some(q) if self.kind_of(q) == DeclKind::CXXRecord => {
                let def = self.ast.definition(q).unwrap_or(q);
                // `.found` leaves `UsingShadow` / `ConstructorUsingShadow` unstripped
                // (`PayloadClass::None`): `pick_prev_function` never matches one as a
                // function (its `other` fallback may still return a shadow when no
                // function matches, kept inert by `matches_member`, `differs_in_return`,
                // and `non_function_member`), and `non_function_member` skips
                // `UsingShadow`, `UnresolvedUsingValue`, and `UnresolvedUsingTypename`.
                self.lookup_in_dn(def, dname, LookupKind::Ordinary).found
            }
            _ => self.prev_candidates_dn(dname, qualifier),
        };
        let p = self.pick_prev_function(&found, new).map(|p| self.skip_friend_redecls(p));
        let other = if other_kind { self.non_function_member(&found) } else { None };
        (p, other)
    }

    /// Whether `d` is a friend declaration, or was declared in a class it is
    /// no member of.
    pub(crate) fn is_friend_redecl(&self, d: DeclId) -> bool {
        let n = self.ast.decls.get(d);
        n.misc().friend() != FriendKind::None
            || self
                .ast
                .decls
                .lexical_ctx(d)
                .is_some_and(|l| Some(l) != n.ctx() && is_tag_kind(self.kind_of(l)))
    }

    /// The latest declaration of member function `p`'s entity that is not
    /// a friend declaration of another class: what redeclaration lookup in
    /// the member's class finds (clang `LookupQualifiedName`, friends not
    /// visible there, [class.friend]/7), so the declaration a later friend
    /// or out-of-line declaration is compared to and whose location and
    /// exception specification its diagnostics name. The new declaration
    /// still joins the chain after the latest one.
    pub(crate) fn skip_friend_redecls(&self, p: DeclId) -> DeclId {
        let mut x = p;
        for _ in 0..100_000 {
            if !self.is_friend_redecl(x) {
                return x;
            }
            match self.ast.prev(x) {
                Some(q) => x = q,
                None => return p,
            }
        }
        p
    }

    /// The latest declaration in `d`'s redeclaration chain that is not an
    /// explicit-instantiation directive-only redeclaration (WP-4738, WP-4753).
    pub(crate) fn latest_non_directive(&self, d: DeclId) -> DeclId {
        self.ast.latest_non_directive(d)
    }

    /// Whether `d`, a member of namespace `ns` or of its inline namespace
    /// set, is first declared at block scope in one of those inline
    /// namespaces: a later friend or definition qualified by `ns` enters it
    /// in that namespace's table, and a declaration of `ns` itself declares
    /// another entity ([basic.scope.scope]/4, WP-5751).
    fn is_block_entity_of_inline_ns(&self, ns: DeclId, d: DeclId) -> bool {
        let first = self.ast.first(d);
        self.ast.is_block_scope_extern(first)
            && self.ast.enclosing_namespace_by_ctx(first)
                != self.ast.primary_context(self.ast.redecl_context(ns))
    }

    /// The block-scope function and `extern` variable declarations of
    /// `dname` whose target scope is namespace `ns`, in declaration order
    /// ([basic.link]/8, [dcl.meaning.general]/3.5): a redeclaration outside
    /// their block finds them, name lookup does not (clang's
    /// `IDNS_LocalExtern`). Those of a template pattern are not among them
    /// ([`Sema::note_local_extern`]).
    fn local_extern_redecl_set(&self, ns: DeclId, dname: DeclName) -> Vec<DeclId> {
        let ns = self.ast.first(ns);
        let ident = dname.as_ident();
        self.local_externs
            .iter()
            .filter(|&&(n, s, x)| {
                n == ns
                    && ident.is_none_or(|name| s == name)
                    && self.ast.decls.get(x).name() == dname
                    && self.module_local_extern_candidate(x)
            })
            .map(|x| x.2)
            .collect()
    }

    /// [`Sema::local_extern_redecl_set`] of namespace `ns` and the members
    /// of its inline namespace set, as a name qualified by `ns` sees them.
    fn local_extern_redecl_set_qualified(&self, ns: DeclId, dname: DeclName) -> Vec<DeclId> {
        let ns = self.ast.first(ns);
        let in_set = |mut n: DeclId| {
            for _ in 0..10_000 {
                if n == ns {
                    return true;
                }
                if !self.ast.is_inline_namespace(n) {
                    return false;
                }
                let Some(c) = self.ast.decls.get(n).ctx() else { return false };
                n = self.ast.first(self.ast.redecl_context(c));
            }
            false
        };
        self.local_externs
            .iter()
            .filter(|&&(n, _, x)| {
                self.ast.decls.get(x).name() == dname
                    && in_set(n)
                    && self.module_local_extern_candidate(x)
            })
            .map(|x| x.2)
            .collect()
    }

    /// The declarations of `dname` in namespace `ctx` an unqualified friend
    /// declaration may redeclare (redeclaration lookup, declaration order):
    /// hidden friends included, members of its inline namespaces and
    /// friends of templated classes not (see [`Sema::is_dependent_friend_fn`]).
    /// Of a large namespace, only those that can take part in `new`'s
    /// redeclaration search (`Sema::redecl_candidates`, WP-658).
    #[inline(never)]
    fn hidden_friend_redecl_set(
        &mut self,
        ctx: DeclId,
        dname: DeclName,
        new: &NewFn,
    ) -> Vec<DeclId> {
        self.redecl_candidates(ctx, dname, new)
            .into_iter()
            .filter(|&(d, f)| {
                !f.contains(LookupFlags::VIA_INLINE) && !self.is_dependent_friend_fn(d)
            })
            .map(|(d, _)| d)
            .collect()
    }

    /// The innermost namespace (or the translation unit) enclosing the
    /// current context.
    pub(crate) fn enclosing_namespace(&self) -> Option<DeclId> {
        self.namespace_around(self.ctx)
    }

    /// The innermost namespace that is or encloses context `ns`, past a
    /// linkage specification or an `export` block.
    pub(crate) fn namespace_around(&self, mut ns: DeclId) -> Option<DeclId> {
        for _ in 0..10_000 {
            if matches!(
                self.ast.decls.get(ns).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) {
                return Some(ns);
            }
            ns = self.ast.decls.get(ns).ctx()?;
        }
        None
    }

    /// Records a block-scope function or `extern` variable declaration
    /// for later namespace-scope redeclarations. A declaration in a
    /// template pattern is not recorded: only its instantiations
    /// redeclare the entity ([temp.spec.general]/2; clang does not chain
    /// a dependent-context local extern, WP-330).
    pub(crate) fn note_local_extern(&mut self, name: Symbol, d: DeclId) {
        if self.in_local_scope()
            && !self.in_template()
            && let Some(ns) = self.enclosing_namespace()
        {
            let ns = self.ast.first(ns);
            self.local_externs.push((ns, name, d));
        }
    }

    /// The declarator checks shared by `act_on_declarator` and
    /// `act_on_friend` for a declarator neither handled as a special
    /// member: reports a friend deduction guide and the specifiers that
    /// do not belong, returning true when the declaration is dropped.
    pub(crate) fn unsupported_declarator(&mut self, ds: &DeclSpec, d: &Declarator) -> bool {
        if let Some((sp, loc)) = d.special {
            // Both callers handle the other special names first:
            // constructors, destructors and conversion functions
            // (`handles_special_declarator`; a friend one in
            // `act_on_friend`, qualified or not), operators and literal
            // operators (`operator_declarator` clears `special`), and a
            // deduction guide that is no friend (`act_on_deduction_guide`;
            // the parser drops `friend` outside a class).
            let SpecialName::DeductionGuide(_) = sp else {
                unreachable!(
                    "special declarator {sp:?} reached unsupported_declarator: its callers \
                     declare constructors, destructors, conversion functions and operators"
                );
            };
            // [temp.deduct.guide]/3: a deduction guide is declared in the
            // scope of its template, never as a friend (clang's wording,
            // at the template name; nothing is declared).
            self.error(DiagId::sema_deduction_guide_friend, loc);
            return true;
        }
        // `explicit` outside a constructor or conversion function is
        // ill-formed ([dcl.fct.spec]/3). A friend never carries it: the
        // parser reports and drops it (`reject_friend_storage`), and an
        // instantiated friend takes it from its pattern, which is a friend
        // too.
        if ds.explicit.is_some() {
            assert!(
                ds.friend.is_none(),
                "a friend's `explicit` is dropped by the parser (reject_friend_storage)"
            );
            let function = d.is_function_declarator() && !ds.is_typedef();
            self.check_explicit_spec(ds, d, function, false);
        }
        // [dcl.constexpr]/2: `consteval` declares an immediate function.
        // A non-static data member reports it in `act_on_field`.
        let function = d.is_function_declarator() && !ds.is_typedef();
        let field = d.ctx == DeclaratorContext::Member
            && !ds.is_typedef()
            && !matches!(ds.storage, Some((StorageSpec::Static, _)));
        if let Some(l) = ds.consteval
            && !function
            && !field
        {
            self.error(DiagId::sema_consteval_wrong_decl_kind, l);
        }
        // A friend function goes through `act_on_friend`; elsewhere
        // `friend` is not in a class.
        if d.ctx != DeclaratorContext::Member
            && let Some(l) = ds.friend
        {
            self.error(DiagId::sema_friend_invalid_in_context, l);
        }
        // Member functions take cv/ref-qualifiers (WP-066b); a non-member
        // function's are `act_on_function`'s (`drop_invalid_fn_quals`).
        false
    }
    /// [temp.explicit]/1, [dcl.stc]/1 (clang `ActOnExplicitInstantiation`):
    /// an explicit instantiation cannot have a storage class, cannot be
    /// `inline`, and that of a function cannot be `constexpr` or `consteval`.
    /// Diagnosed; the instantiation proceeds.
    fn check_explicit_inst_specifiers(&mut self, ds: &DeclSpec, d: &Declarator, ty: QualType) {
        if let Some((storage, at)) = ds.storage
            && storage != StorageSpec::Typedef
        {
            let len = u32::try_from(storage.spelling().len()).unwrap_or(0);
            let msg = self
                .diag(DiagId::sema_explicit_inst_storage_class, d.name_loc())
                .range(Span::new(at, at.with_offset(len)));
            self.emit(msg);
        }
        if let Some(l) = ds.inline {
            let msg = self
                .diag(DiagId::sema_explicit_inst_inline, l)
                .range(Span::new(l, l.with_offset(6)));
            self.emit(msg);
        }
        if let Some(l) = ds.constexpr.or(ds.consteval)
            && self.ast.types.is_function(ty)
        {
            self.error(DiagId::sema_explicit_inst_constexpr, l);
        }
    }

    /// `-Wvexing-parse` ([dcl.ambig.res]/1, clang's
    /// `warnAboutAmbiguousFunction`): a block-scope function declaration
    /// whose parentheses could have been a direct initializer, with a
    /// note suggesting how to declare a variable instead.
    fn warn_ambiguous_function(&mut self, ds: &DeclSpec, d: &Declarator, ty: QualType) {
        let Some(Chunk::Function { params, loc, rparen, ambiguous: true, .. }) = d.chunks.first()
        else {
            return;
        };
        let Some(ret) = self.ast.types.proto(ty).map(kiln_ast::types::FuncProto::ret) else {
            return;
        };
        let t = &self.ast.types;
        let record = t.as_record(ret);
        // No ambiguity for `void`; a non-class initializer takes at most
        // one expression, a reference exactly one.
        if t.is_void(ret)
            || (record.is_none() && params.len() > 1)
            || (t.is_reference(ret) && params.len() != 1)
        {
            return;
        }
        // clang warns only in C++ (`warnAboutAmbiguousFunction`).
        if !self.in_local_scope()
            || ds.storage.is_some()
            || d.ctx == DeclaratorContext::Condition
            || self.is_c()
        {
            return;
        }
        let parens = Span::new(*loc, rparen.with_offset(1));
        let (id, note) = if let Some(first) = params.first() {
            let (b, e) = first.range;
            let note = self
                .diag(DiagId::note_additional_parens_for_variable_declaration, b)
                .fixit(FixIt::insert(b, "("))
                .fixit(FixIt::insert(e, ")"));
            (DiagId::parse_vexing_parse, Some(note))
        } else {
            // Empty parentheses value-initialize; without them the object
            // is default-initialized. These agree for an empty class (or
            // one with a user-provided default constructor, M3+).
            let defn = record.and_then(|r| self.ast.decls.record(r)).map(|r| r.defn);
            let note = if defn.is_some_and(|b| {
                b.contains(DefinitionBits::COMPLETE) && b.contains(DefinitionBits::EMPTY)
            }) {
                Some(
                    self.diag(DiagId::note_empty_parens_default_ctor, *loc)
                        .fixit(FixIt::remove(parens)),
                )
            } else {
                let init = self.zero_initializer_fixit(ret, defn);
                let init = if init.is_empty() { "{}".to_owned() } else { init };
                Some(
                    self.diag(DiagId::note_empty_parens_zero_initialize, *loc)
                        .fixit(FixIt::replace(parens, init)),
                )
            };
            (DiagId::parse_empty_parens_vexing, note)
        };
        let mut w = self.diag(id, *loc).range(parens);
        if let Some(n) = note {
            w = w.with_note(n);
        }
        self.emit(w);
    }

    /// clang's `getFixItZeroInitializerForType`: ` = 0`, ` = nullptr`,
    /// `{}`, ... ("" when there is none).
    pub(crate) fn zero_initializer_fixit(
        &self,
        t: QualType,
        defn: Option<DefinitionBits>,
    ) -> String {
        let types = &self.ast.types;
        if let Some(bits) = defn {
            if !bits.contains(DefinitionBits::COMPLETE) {
                return String::new();
            }
            // No user-provided default constructor in M3: `T x{}`.
            return "{}".to_owned();
        }
        if types.as_record(t).is_some() {
            return String::new();
        }
        if types.as_enum(t).is_some() {
            return String::new();
        }
        let zero = if types.is_floating(t) {
            "0.0"
        } else if types.is_pointer(t) {
            "nullptr"
        } else {
            match types.builtin(types.canonical(t).without_quals()) {
                Some(BuiltinType::Bool) => "false",
                Some(BuiltinType::Char) => "'\\0'",
                Some(BuiltinType::WChar) => "L'\\0'",
                Some(BuiltinType::Char16) => "u'\\0'",
                Some(BuiltinType::Char32) => "U'\\0'",
                _ => "0",
            }
        };
        format!(" = {zero}")
    }

    /// Before C++11 a function template has no default template argument
    /// (C++03 [temp.param]/9) and before C++14 there is no variable
    /// template: clang's `ext_templ_default_in_function_templ` at each
    /// defaulted parameter and `ext_variable_template` at the name (not
    /// for a specialization, whose name is a template-id). Only before
    /// C++11: clang also warns for a variable template at C++11.
    fn check_cxx98_template_declarator(
        &mut self,
        head: Option<kiln_ast::ids::TemplateParamListId>,
        d: &Declarator,
        ty: QualType,
    ) {
        let Some(list) = head else { return };
        if self.is_c() || self.std >= kiln_lex::Std::Cxx11 {
            return;
        }
        if !self.ast.types.is_function(ty) {
            if d.spec_id.is_none() {
                self.error(DiagId::sema_ext_variable_template, d.name_loc());
            }
            return;
        }
        let l = *self.ast.templates.param_list(list);
        for p in self.ast.lists.iter::<DeclId>(l.params) {
            if self.templ.default_locs.contains_key(&p) {
                let at = self.ast.decls.get(p).loc();
                self.error(DiagId::sema_ext_templ_default_in_function_templ, at);
            }
        }
    }

    /// A declarator in a simple-declaration or member-declaration: creates
    /// the variable, function, typedef or field (spec/sema.md §4.2). The
    /// caller then supplies the initializer ([`Sema::act_on_init`] /
    /// [`Sema::act_on_uninit`]) or the function body.
    pub fn act_on_declarator(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: &Declarator,
    ) -> Option<DeclId> {
        let made = self.act_on_declarator_inner(ds, base, d);
        if d.noexcept_read_missed
            && let Some(f) = made
        {
            // Its exception specification read a missed class (WP-5078).
            self.note_exc_spec_read_miss(f);
        }
        made
    }

    fn act_on_declarator_inner(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: &Declarator,
    ) -> Option<DeclId> {
        // Read before the declaration consumes them.
        let def = self.templ.fn_def_next;
        let explicit = self.has_explicit_spec_head()
            || self.has_explicit_inst_head()
            || self.templ.member_spec.is_some()
            || !self.templ.spec_headers.is_empty();
        // A declarator-id that gets an entry (qualified, a friend's, an
        // explicit specialization's or instantiation's): its
        // redeclaration lookup runs now (spec/ast.md §18.17.1).
        if self.lmarks.on
            && (d.id_link != kiln_ast::written_refs::RefQualifier::NONE || d.friend || explicit)
        {
            self.note_lookup_mark_at(d.name_loc(), true);
        }
        if !d.id_recorded
            && d.id_link != kiln_ast::written_refs::RefQualifier::NONE
            && ds.friend.is_none()
            && let Some(q) = d.qualifier
        {
            // Operator and literal-operator names still use the parser's
            // SpecialName form here. Capture their lookup before the
            // declaration is normalized and inserted, just like identifiers.
            let name = match d.special {
                Some((SpecialName::Operator(op), _)) => Some(DeclName::operator(op)),
                Some((SpecialName::LiteralOperator(suffix), _)) => {
                    Some(DeclName::literal_operator(suffix))
                }
                _ => d.name.map(|(name, _)| d.fn_decl_name(name)),
            };
            if let Some(name) = name {
                self.note_qualified_redecl_walk(q, name, LookupKind::Ordinary, d.name_loc());
            }
        }
        let r = self.act_on_declarator_impl(ds, base, d);
        self.after_def_prev = None;
        self.release_after_def_held();
        // [basic.link]/15: its declared type may make it an exposure.
        if let Some(x) = r {
            if self.ast.clause_extents.is_on() {
                if ds.attr_mark.0 < ds.attr_mark.1 {
                    self.ast.clause_extents.bind_attrs_range(
                        ds.attr_mark.0,
                        ds.attr_mark.1,
                        kiln_ast::clause_extents::AttrTarget::Decl(x),
                    );
                }
                if d.attr_mark.0 < d.attr_mark.1 {
                    self.ast.clause_extents.bind_attrs_range(
                        d.attr_mark.0,
                        d.attr_mark.1,
                        kiln_ast::clause_extents::AttrTarget::Decl(x),
                    );
                    self.ast.clause_extents.bind_declarator_part_decl(
                        d.attr_mark.0,
                        d.attr_mark.1,
                        x,
                    );
                }
                self.ast.clause_extents.bind_decl_template_args(x, d.spec_langle);
            }
            self.module_check_decl_exposure(x, ds.friend.is_some());
            if !def && !explicit && ds.friend.is_none() && d.qualifier.is_some() {
                self.check_out_of_line_member_decl(x, d.name_loc());
            }
        }
        r
    }

    /// [class.mfct]/1: outside its class, a member function is redeclared
    /// only by a definition. clang reports a redeclaration that is not
    /// one as the default-error extension -Wout-of-line-declaration
    /// (`ext_out_of_line_declaration`), after the redeclaration checks and
    /// the attributes (WP-1835). Explicit specializations and explicit
    /// instantiations (excluded by the caller, [temp.expl.spec]/2),
    /// friends and invalid declarations are not reported. Static data
    /// members, nested classes and enumerations have errors of their own.
    fn check_out_of_line_member_decl(&mut self, f: DeclId, at: Loc) {
        let n = *self.ast.decls.get(f);
        if !matches!(
            n.kind(),
            DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
        ) || n.has(DeclFlags::INVALID)
            || self.ast.prev(f).is_none()
        {
            return;
        }
        // Declared at namespace scope: in a class or a block, the
        // qualified name is an error of its own.
        let (Some(ctx), Some(lexical)) = (n.ctx(), self.ast.decls.lexical_ctx(f)) else { return };
        let lk = self.kind_of(lexical);
        if self.ast.first(ctx) == self.ast.first(lexical)
            || lk.payload() == kiln_ast::decl::PayloadClass::Record
            || lk.is_function()
            || self.in_local_scope()
        {
            return;
        }
        self.emit(self.diag(DiagId::sema_out_of_line_declaration, at));
    }

    #[allow(clippy::too_many_lines, reason = "one flat dispatch over declarator kinds")]
    fn act_on_declarator_impl(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: &Declarator,
    ) -> Option<DeclId> {
        self.finish_invented_head();
        self.c_check_ellipsis_first(ds, d);
        if !d.dropped
            && ds.friend.is_none()
            && let Some(nloc) = d.name.map(|n| n.1).or(d.special.map(|s| s.1))
        {
            self.check_member_spec_header(d.qualifier, nloc, ds.loc);
        }
        if !d.dropped
            && self.templ.explicit_spec.is_some()
            && self.at_explicit_head()
            && self.spec_of_member_of_unspecialized(d.name_loc())
        {
            return None;
        }
        let head = self.take_declarator_template_head(d);
        if self.check_template_in_local_class(false, ds.lead_cxx11.unwrap_or(ds.loc)) {
            return None;
        }
        if self.templ.head_mismatch {
            // `template<class T> void A<int>::f()`: diagnosed; clang
            // drops the declaration.
            return None;
        }
        if !d.dropped && self.diagnose_undefined_qualifier(ds, d) {
            self.templ.cur = None;
            return None;
        }
        let unqualified;
        let mut dropped_local = false;
        let d = match if d.dropped {
            QualifiedDecl::Keep
        } else {
            self.diagnose_qualified_declaration(ds, d)
        } {
            QualifiedDecl::Keep => d,
            QualifiedDecl::Unqualify => {
                unqualified = Declarator { qualifier: None, qualifier_nns: None, ..d.clone() };
                &unqualified
            }
            QualifiedDecl::Drop => {
                self.templ.cur = None;
                return None;
            }
            QualifiedDecl::DropLocal => {
                dropped_local = true;
                unqualified =
                    Declarator { qualifier: None, qualifier_nns: None, invalid: true, ..d.clone() };
                &unqualified
            }
        };
        let decl = self.act_on_declarator_checked(ds, base, d, head, dropped_local);
        if let (Some(x), Some(nns)) = (decl, d.qualifier_nns) {
            self.builder().set_decl_qualifier(x, nns);
        }
        decl
    }

    #[allow(clippy::too_many_lines, reason = "one flat dispatch over declarator kinds")]
    fn act_on_declarator_checked(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: &Declarator,
        head: Option<kiln_ast::ids::TemplateParamListId>,
        dropped_local: bool,
    ) -> Option<DeclId> {
        if !d.dropped
            && ds.friend.is_none()
            && let Some((SpecialName::DeductionGuide(t), _)) = d.special
        {
            return self.act_on_deduction_guide(ds, base, d, t);
        }
        let special = !d.dropped && self.handles_special_declarator(ds, d);
        let op_d = if special { None } else { self.operator_declarator(d) };
        let d = op_d.as_ref().unwrap_or(d);
        if !d.dropped && d.decomp.is_some() {
            let ty = self.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), d);
            return self.act_on_decomposition_declarator(ds, ty, d, head);
        }
        if d.dropped || !special && self.unsupported_declarator(ds, d) {
            self.templ.cur = None;
            return None;
        }
        // GNU vector attributes among the decl-specifiers apply to the
        // decl-specifier type (clang `processTypeAttrs(TAL_DeclSpec)`),
        // so `__attribute__((vector_size(8))) short f();` returns a vector.
        let base = self.apply_declspec_vector_attrs(base, ds);
        let base = self.ctad_decl_spec_check(ds, base, d);
        self.warn_redundant_parens(Some((ds, base)), d);
        self.declarator_field = d.ctx == DeclaratorContext::Member
            && !ds.is_typedef()
            && ds.friend.is_none()
            && !matches!(ds.storage, Some((StorageSpec::Static, _)));
        self.declarator_declares_fn = !ds.is_typedef();
        let ty = self.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), d);
        // Left set for `act_on_function`, which takes it.
        let distant_invalid = self.declarator_distant_exc;
        // clang's `Declarator::InvalidType` sticks for the rest of the group.
        self.declarator_type_invalid |= distant_invalid;
        self.declarator_field = false;
        let ty = self.check_qualified_fn_type(ty, ds, d);
        if head.is_some() {
            if ds.is_typedef() {
                self.error(DiagId::sema_typedef_template, d.loc);
                self.templ.cur = None;
            } else if d.ctx == DeclaratorContext::Member
                && !self.ast.types.is_function(ty)
                && !matches!(ds.storage, Some((StorageSpec::Static, _)))
            {
                if d.op_name.is_none() && d.lit_suffix.is_none() {
                    let n = d.name.map_or(String::new(), |n| format!("'{}'", sym_str(self, n.0)));
                    let msg = self.diag(DiagId::sema_member_template_field, d.name_loc()).arg(n);
                    self.emit(msg);
                }
                self.templ.cur = None;
            } else {
                self.check_cxx98_template_declarator(head, d, ty);
            }
        }
        let mut invalid = ds.invalid || d.invalid || distant_invalid || self.is_error_type(ty);
        // [temp.mem]/2: a member function template of a local class is
        // diagnosed and invalid, so no call selects it (clang's "no
        // matching member function", without candidates).
        invalid |= self.templ.local_template && self.ast.types.is_function(ty);
        // [class.dtor]/1: a destructor is not a template; a head that is
        // not matched to the qualifier's classes makes it one (clang
        // `err_destructor_template`). clang keeps an invalid declaration
        // that matches nothing; kiln drops it.
        if head.is_some()
            && let Some((SpecialName::Destructor(_), sloc)) = d.special
        {
            self.error(DiagId::sema_destructor_template, sloc);
            self.templ.cur = None;
            return None;
        }
        let ds_inst;
        let ds = if head.is_none() && self.templ.explicit_inst.is_some() && self.at_explicit_head()
        {
            self.check_explicit_inst_specifiers(ds, d, ty);
            if ds.storage.is_some_and(|(s, _)| s != StorageSpec::Typedef) {
                let mut c = ds.clone();
                c.storage = None;
                ds_inst = c;
                &ds_inst
            } else {
                ds
            }
        } else {
            ds
        };
        // WP-810: a non-default `target_version` version is hidden, as
        // clang hides it without the `fmv` target feature (src/fmv.rs).
        if !ds.is_typedef() && self.ast.types.is_function(ty) {
            let attrs: Vec<AttrId> = ds.attrs.iter().chain(&d.attrs).copied().collect();
            if let Some(at) = self.fmv_hidden_version(&attrs) {
                if d.ctx == DeclaratorContext::Member {
                    // A hidden member cannot be: clang 22 crashes on its
                    // definition (a friend: `act_on_friend`;
                    // docs/status/deviations.md).
                    // It is not declared either.
                    let msg = self.diag(DiagId::sema_fmv_hidden_member, at).arg(0u8);
                    self.emit(msg);
                } else {
                    self.fmv_attached(true, &attrs, true);
                }
                self.templ.cur = None;
                return None;
            }
        }
        if special {
            // [temp.variadic]/12: `S(Ts);`, `operator Ts();`.
            if !invalid && ds.friend.is_none() {
                let ty = match d.special {
                    Some((SpecialName::Conversion(t), _)) if self.has_unexpanded_pack(t) => t,
                    _ => ty,
                };
                invalid = self.diagnose_unexpanded_declarator(ty, "declaration type", d.name_loc());
            }
            // A parameter of an unknown type (`U(a);`) makes the
            // declaration invalid: clang checks no redeclaration for it
            // (WP-1448).
            invalid |= d.function_params().is_some_and(|ps| ps.iter().any(|p| p.invalid));
            return self.act_on_special_member_declarator(ds, ty, d, invalid);
        }
        // [over.oper.general]/6, [over.literal]/1, [dcl.meaning]: an operator
        // or literal-operator name cannot name a typedef, variable, or data
        // member. Check before `d.spec_id` so non-function template-id
        // declarators such as `template <> int operator""_g<'4'>;` emit the
        // variable-name error instead of routing into variable-template
        // specialization; explicit instantiations still route to
        // `act_on_explicit_var_inst` for the explicit-instantiation diagnostic.
        let op_or_lit_name = d
            .op_name
            .map(|op| self.decl_name_str(DeclName::operator(op)))
            .or_else(|| d.lit_suffix.map(|s| format!("operator\"\"{}", sym_str(self, s))));
        let explicit_inst = self.templ.explicit_inst.is_some() && self.at_explicit_head();
        if let Some(ref op_name) = op_or_lit_name
            && (ds.is_typedef() || !(self.ast.types.is_function(ty) || explicit_inst))
        {
            self.templ.cur = None;
            if self.at_explicit_head() {
                self.templ.explicit_spec = None;
            }
            if let Some(sid) = &d.spec_id {
                self.discard_resolved_nttp_exprs(&sid.args);
            }
            if !invalid {
                if ds.is_typedef() {
                    self.error(DiagId::sema_typedef_not_identifier, d.name_loc());
                } else {
                    let m = self
                        .diag(DiagId::sema_operator_overload_variable, d.name_loc())
                        .arg(op_name);
                    self.emit(m);
                }
            }
            return None;
        }
        // [temp.expl.spec], [over.literal]: a literal-operator function
        // declarator with both a template parameter list and template
        // arguments is a function template partial specialization.
        if head.is_some()
            && d.lit_suffix.is_some()
            && d.spec_langle.is_valid()
            && self.ast.types.is_function(ty)
        {
            self.templ.cur = None;
            self.error(DiagId::sema_function_partial_spec, d.name_loc());
            return None;
        }
        if head.is_none() && !ds.is_typedef() && self.is_function_spec_declarator(d, ty) {
            // The function type attributes (`template void f<1>()
            // __arm_streaming;`, `template<> __attribute__((preserve_most))
            // void g<2>()`) are part of the type matched against the
            // template's (`Sema::apply_cc_attrs`; clang
            // `GetFullTypeForDeclarator`; WP-1843).
            let mut fn_attrs: Vec<AttrId> = ds.attrs.iter().chain(&d.attrs).copied().collect();
            fn_attrs.retain(|&a| self.ast.attrs.get(a).kind.is_fn_type_attr());
            let ty = self.apply_cc_attrs(ty, &mut fn_attrs, true);
            if let Ok(r) = self.act_on_function_spec_declarator(ds, ty, d, invalid) {
                return r;
            }
            // No template to specialize: a plain, invalid function.
            invalid = true;
        }
        if let Some(op) = d.op_name
            && (ds.is_typedef() || !self.ast.types.is_function(ty))
        {
            // [over.oper.general]/6: an operator function is a function.
            self.templ.cur = None;
            if self.at_explicit_head() {
                self.templ.explicit_spec = None;
                self.templ.explicit_inst = None;
            }
            if !invalid {
                if ds.is_typedef() {
                    self.error(DiagId::sema_typedef_not_identifier, d.name_loc());
                } else {
                    let m = self
                        .diag(DiagId::sema_operator_overload_variable, d.name_loc())
                        .arg(self.decl_name_str(DeclName::operator(op)));
                    self.emit(m);
                }
            }
            return None;
        }
        if let Some((ext, template_loc)) =
            self.templ.explicit_inst.filter(|_| self.at_explicit_head())
        {
            let inst_loc = ext.unwrap_or(template_loc);
            self.templ.explicit_inst = None;
            // [temp.explicit]/3: of a variable template or static data
            // member.
            let type_loc = ds.type_loc.unwrap_or(ds.loc);
            // [dcl.constexpr]/9: `constexpr` makes the declared type const.
            let ty =
                if ds.constexpr.is_some() { self.ast.types.qualify(ty, Quals::CONST) } else { ty };
            // clang merges the decl-specifier's attributes only (WP-2541).
            self.act_on_explicit_var_inst(
                d,
                (ty, type_loc),
                &ds.attrs,
                ext.is_some(),
                inst_loc,
                invalid,
            );
            return None;
        }
        if let Some(sid) = &d.spec_id {
            return self.act_on_var_spec_declarator(ds, ty, d, sid, head);
        }
        if head.is_none()
            && (self.templ.spec_own_header == Some(true)
                || d.qualifier.is_none() && !d.global_qualifier)
            && !ds.is_typedef()
            && !self.ast.types.is_function(ty)
            && self.at_explicit_head()
            && let (Some(t), Some((n, _))) = (self.templ.explicit_spec, d.name)
        {
            // `template<> int v;` or an empty head left over after a
            // qualifier: an ordinary variable has no head of its own
            // (Clang's `err_template_variable_noparams`).
            self.templ.explicit_spec = None;
            let msg = self.diag(DiagId::sema_template_variable_noparams, t).arg(sym_str(self, n));
            self.emit(msg);
        }
        if !invalid {
            self.warn_ambiguous_function(ds, d, ty);
        }
        // [temp.variadic]/12: `Ts x;`, `Ts f();`, `void g(Ts);` (after
        // the vexing-parse warning, which clang's parser emits; a
        // friend's is checked by `act_on_friend`).
        if !invalid && ds.friend.is_none() {
            let what = if d.ctx == DeclaratorContext::Member
                && !ds.is_typedef()
                && !self.ast.types.is_function(ty)
                && !matches!(ds.storage, Some((StorageSpec::Static, _)))
            {
                "data member type"
            } else {
                "declaration type"
            };
            invalid = self.diagnose_unexpanded_declarator(ty, what, d.name_loc());
        }
        let Some((name, name_loc)) = d.name else {
            self.templ.cur = None;
            if d.ctx == DeclaratorContext::Member && d.bit_width.is_some() {
                // [dcl.attr.annotation]/1, [class.bit]/2: an unnamed
                // bit-field is not a member, so no annotation appertains
                // to it.
                self.reject_annotations_in(&ds.attrs, Some("an unnamed bit-field"));
                self.reject_annotations_in(&d.attrs, Some("an unnamed bit-field"));
                let mut attrs = self.non_vector_attrs(&ds.attrs);
                attrs.extend(d.attrs.iter().copied());
                let f = self.act_on_field(ds, ty, d, invalid);
                self.set_member_access(f);
                if !attrs.is_empty() {
                    self.check_alignas_subject(f, &mut attrs);
                }
                return Some(f);
            }
            self.error(DiagId::parse_expected_unqualified_id, d.loc);
            return None;
        };
        if d.qualifier.is_none() {
            self.check_template_param_shadow(name, name_loc);
        }
        // [class.mem.general]/22: a static data member, member typedef or
        // member variable template named as its class (a member function
        // so named is a constructor declarator, diagnosed as one). clang
        // drops such a typedef.
        if d.qualifier.is_none()
            && ds.friend.is_none()
            && d.ctx == DeclaratorContext::Member
            && (ds.is_typedef() || !self.ast.types.is_function(ty))
            && (ds.is_typedef() || matches!(ds.storage, Some((StorageSpec::Static, _))))
            && self.diagnose_class_name_shadow(self.ctx, name, name_loc)
            && ds.is_typedef()
        {
            self.templ.cur = None;
            return None;
        }
        let mut attrs = self.non_vector_attrs(&ds.attrs);
        attrs.extend(d.attrs.iter().copied());
        if let Some(l) = ds.noreturn
            && !ds.is_typedef()
            && self.ast.types.is_function(ty)
        {
            // C11 `_Noreturn` (a clang extension in C++): the function's
            // `[[noreturn]]` ([dcl.attr.noreturn]).
            let node = AttrNode {
                kind: AttrKind::NORETURN,
                syntax: AttrSyntax::Keyword,
                flags: 0,
                loc: l,
                a: 0,
                b: 0,
            };
            attrs.push(self.ast.attrs.push(node));
        }
        if ds.is_typedef() || !self.ast.types.is_function(ty) {
            // `explicit` was reported by `unsupported_declarator`.
            self.function_specifiers_on_object(ds, d, false);
            // [dcl.inline]/1: not on a typedef or a non-static data
            // member (clang `ActOnTypedefDeclarator`, `HandleField`).
            let field = d.ctx == DeclaratorContext::Member
                && !matches!(ds.storage, Some((StorageSpec::Static, _)));
            if let Some(l) = ds.inline
                && (ds.is_typedef() || field)
            {
                self.inline_non_function(l);
            }
        }
        let pos = if ds.is_typedef() { VectorAttrPos::Typedef } else { VectorAttrPos::Decl };
        let ty = self.apply_vector_attrs(ty, &mut attrs, ds.is_typedef(), pos);
        self.note_space_type_loc(ty, ds.type_loc.unwrap_or(ds.loc));
        let ty = self.apply_nothrow_attrs(ty, &mut attrs);
        let ty = self.apply_noreturn_attrs(ty, &attrs);
        let ty = self.apply_cc_attrs(ty, &mut attrs, !ds.is_typedef());
        // [dcl.spec.general]/3: a function or member declared with no
        // type (`y();`, `struct S { y; };`) is an invalid `int` one, as
        // clang's `ConvertDeclSpecToType`: later uses name it silently.
        invalid |= self.untyped_invalid(ds);
        let decl = if ds.is_typedef() {
            self.act_on_typedef(ds, ty, d, name, false)
        } else if self.ast.types.is_function(ty) {
            self.act_on_function(ds, ty, d, name, false, invalid)
        } else if d.ctx == DeclaratorContext::Member
            && !matches!(ds.storage, Some((StorageSpec::Static, _)))
        {
            self.act_on_field(ds, ty, d, invalid)
        } else {
            // [dcl.spec.general]/3, [dcl.type.general]/2: a variable whose
            // decl-specifier-seq names no type (`const u7;`, the name is
            // the declarator-id) is invalid after "a type specifier is
            // required", as clang's `ConvertDeclSpecToType`, so it is not
            // checked further (no default-initialization error, WP-330).
            // [dcl.constexpr]/6: a constexpr object is const.
            let ty = if ds.constexpr.is_some() && !self.ast.types.is_reference(ty) {
                self.ast.types.qualify(ty, Quals::CONST)
            } else {
                ty
            };
            let v = self.act_on_var(ds, ty, d, name);
            self.note_templated_var_region(v, ds, d);
            if let Some(tl) = ds.type_loc
                && (self.is_ctad_placeholder(ty) || self.template_param_placeholder(ty).is_some())
            {
                let _ = self.templ.ctad_var_type_locs.insert(v, tl);
            }
            v
        };
        if invalid {
            self.invalidate(decl);
        } else if d.ctx == DeclaratorContext::Member
            && let Some(w) = d.bit_width
            && self.ast.decls.field(decl).is_none()
        {
            self.non_field_bit_width(ds, ty, name, d.name_loc(), w);
            self.invalidate(decl);
        }
        if dropped_local {
            self.dropped_qualified_locals.insert(decl);
        }
        self.act_on_written_trailing_requires(decl, d);
        if !invalid && self.kind_of(decl) == DeclKind::CXXMethod {
            self.check_this_in_static_declarator(decl, d.this_use, d.trailing_requires);
        }
        self.set_member_access(decl);
        let templ = self.finish_template_pattern(decl);
        if templ.is_none() {
            self.note_templated_function_region(decl, Some(ds), d);
        }
        if let Some(t) = templ {
            self.note_function_template_region(t, Some(ds), d);
            self.set_member_access(t);
            if d.qualifier.is_some() && self.templ.member_spec.is_some() {
                self.specialize_member_template(t);
            }
        }
        if d.qualifier.is_none() && !invalid && !self.in_local_scope() {
            self.link_after_pattern_friend_fn(templ.unwrap_or(decl));
        }
        self.act_on_asm_label(ds, d, decl, &mut attrs);
        if d.qualifier.is_none() {
            // Operator and conversion function names too: a member
            // `operator[]` hides a using-declared base one; a member
            // template hides a base member template, so the template
            // (not its pattern) is compared ([namespace.udecl]/14).
            let dn = self.ast.decls.get(decl).name();
            self.check_using_shadow_conflict(templ.unwrap_or(decl), dn);
        }
        self.add_pragma_attrs(decl, &mut attrs);
        if !attrs.is_empty() {
            self.check_decl_attrs(decl, &mut attrs);
        } else if self.kind_of(decl).is_function() {
            // A redeclaration with no attributes still inherits an
            // `error` / `warning` attribute (WP-4308).
            self.check_error_attrs(decl, &mut attrs);
        }
        // The redeclaration errors held for the attributes (WP-1848).
        self.release_after_def_held();
        if self.kind_of(decl).is_function() {
            self.check_carries_dependency_redecl(decl, &attrs);
        }
        self.check_optnone_conflicts(decl, &mut attrs);
        self.check_naked_conflicts(decl, &mut attrs);
        self.finish_visibility_attrs(decl, &mut attrs, false, true);
        self.apply_pragma_weak(decl, &mut attrs);
        self.finish_decl_alignment(decl, &mut attrs);
        // WP-803: an `overloadable` function is never the C library
        // function of its name (clang `FunctionDecl::getBuiltinID`).
        if !attrs.iter().any(|&a| self.ast.attrs.get(a).kind == AttrKind::OVERLOADABLE) {
            self.add_known_function_attrs(decl, &mut attrs);
            self.recognize_builtin_decl(decl, &mut attrs);
            self.record_gnu_lib_twin(decl);
        }
        if !attrs.is_empty() {
            let _ = self.builder().attach_attrs(decl, &attrs);
        }
        self.note_lost_attrs(decl, ds, d);
        if d.qualifier.is_none() && d.op_name.is_none() && d.lit_suffix.is_none() {
            self.record_extern_c(name, decl);
        }
        Some(decl)
    }

    /// [`Sema::act_on_declarator`] for a constructor, destructor,
    /// conversion function or member `operator=` (WP-067a,
    /// spec/sema-class.md §4.7).
    fn act_on_special_member_declarator(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        invalid: bool,
    ) -> Option<DeclId> {
        // [dcl.constexpr]/2: a destructor is not an immediate function
        // (clang `err_constexpr_dtor`, consteval).
        if let Some(l) = ds.consteval
            && matches!(d.special, Some((SpecialName::Destructor(_), _)))
        {
            self.error(DiagId::sema_consteval_dtor, l);
        }
        // Before C++20 a destructor is not constexpr either ([dcl.constexpr]
        // /3 in C++17: a constexpr function returns a literal type); clang
        // keeps the specifier, so a C++11 definition also gets the `void`
        // return type error (WP-1123).
        if let Some(l) = ds.constexpr
            && self.std < kiln_lex::Std::Cxx20
            && matches!(d.special, Some((SpecialName::Destructor(_), _)))
        {
            self.error(DiagId::sema_constexpr_dtor, l);
        }
        let mut invalid = invalid;
        // The calling convention of a constructor, destructor or
        // conversion function (WP-808).
        let ty = {
            let mut written = ds.attrs.clone();
            written.extend(d.attrs.iter().copied());
            self.apply_cc_attrs(ty, &mut written, true)
        };
        let Some(decl) = self.act_on_special_declarator(ds, ty, d, &mut invalid) else {
            self.templ.cur = None;
            return None;
        };
        self.act_on_written_trailing_requires(decl, d);
        self.set_member_access(decl);
        let templ = self.finish_template_pattern(decl);
        if let Some(t) = templ {
            self.note_function_template_region(t, Some(ds), d);
        } else {
            self.note_templated_function_region(decl, Some(ds), d);
        }
        if templ.is_some()
            && let Some((SpecialName::Conversion(ct), _)) = d.special
            && let Some(kw) = self.placeholder_keyword(ct)
        {
            // [class.conv.fct]/9 (CWG1878): a conversion function template
            // has no deduced return type (clang `ActOnConversionDeclarator`).
            let m = self
                .diag(DiagId::sema_auto_not_allowed, d.conv_type_loc)
                .arg(kw as u8)
                .arg(crate::templ::ctad_site::site::CONVERSION_TEMPLATE);
            self.emit(m);
        }
        if let Some(t) = templ {
            self.set_member_access(t);
            if d.qualifier.is_some() && self.templ.member_spec.is_some() {
                self.specialize_member_template(t);
            }
        }
        if d.qualifier.is_none()
            && matches!(self.kind_of(decl), DeclKind::CXXConversion | DeclKind::CXXMethod)
        {
            // A conversion function hides a using-declared base one with
            // the same target type, a member `operator=` (template) one
            // with the same signature ([namespace.udecl]/14).
            let dn = self.ast.decls.get(decl).name();
            self.check_using_shadow_conflict(templ.unwrap_or(decl), dn);
        }
        let mut attrs = ds.attrs.clone();
        attrs.extend(d.attrs.iter().copied());
        attrs.retain(|&a| !self.ast.attrs.get(a).kind.is_fn_type_attr());
        self.add_pragma_attrs(decl, &mut attrs);
        if attrs.is_empty() {
            // An `error` / `warning` attribute is inherited (WP-4308).
            self.check_error_attrs(decl, &mut attrs);
        } else {
            self.check_decl_attrs(decl, &mut attrs);
        }
        // The redeclaration errors held for the attributes (WP-1848).
        self.release_after_def_held();
        self.check_carries_dependency_redecl(decl, &attrs);
        self.check_optnone_conflicts(decl, &mut attrs);
        self.check_naked_conflicts(decl, &mut attrs);
        self.finish_visibility_attrs(decl, &mut attrs, false, true);
        self.act_on_asm_label(ds, d, decl, &mut attrs);
        if !attrs.is_empty() {
            let _ = self.builder().attach_attrs(decl, &attrs);
        }
        self.note_lost_attrs(decl, ds, d);
        Some(decl)
    }

    /// The GNU asm label of declarator `d` declaring `decl`, and the one
    /// `decl` inherits from its previous declaration (clang's
    /// `ActOn{Function,Variable}Declarator` and `mergeDeclAttributes`):
    /// prepends the `AsmLabel` attribute to `attrs` (an inherited one
    /// precedes the declaration's own attributes, as clang orders them)
    /// and records the entity's label on its first declaration for the
    /// mangler. Only functions and variables take one; a typedef's is
    /// ignored, as clang ignores it.
    fn act_on_asm_label(
        &mut self,
        ds: &DeclSpec,
        d: &Declarator,
        decl: DeclId,
        attrs: &mut Vec<AttrId>,
    ) {
        let kind = self.ast.decls.get(decl).kind();
        // A member function takes one as a namespace-scope function does
        // (clang `ActOnFunctionDeclarator`), constructors, destructors
        // and conversion functions included (every structor variant
        // takes the label, spec/abi.md §1).
        if !matches!(
            kind,
            DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
                | DeclKind::Var
        ) {
            return;
        }
        let prev_attr = self.ast.prev(decl).and_then(|p| {
            self.ast
                .lists
                .iter::<AttrId>(self.ast.attrs.of_decl(p))
                .find(|&a| self.ast.attrs.get(a).kind == AttrKind::ASM_LABEL)
        });
        let Some((e, span)) = d.asm_label else {
            if let Some(a) = prev_attr {
                let mut node = *self.ast.attrs.get(a);
                node.flags |= 2;
                let id = self.ast.attrs.push(node);
                attrs.insert(0, id);
            } else {
                self.apply_pragma_extname(decl, attrs);
            }
            return;
        };
        let lit = self.ast.exprs.string_lit(e);
        let loc = self.ast.exprs.get(e).loc();
        if let Some(a) = prev_attr {
            let old = *self.ast.attrs.get(a);
            if old.a != lit.raw() {
                let note = self.diag(DiagId::note_previous_declaration, old.loc);
                let msg = self.diag(DiagId::sema_different_asm_label, d.name_loc());
                self.emit(msg.with_note(note));
            }
        } else if self.ast.prev(decl).is_some()
            && self.ast.decls.get(self.ast.first(decl)).flags().contains(DeclFlags::USED)
        {
            let what = if kind == DeclKind::Var { "0" } else { "1" };
            let msg = self.diag(DiagId::sema_late_asm_label, d.name_loc()).arg(what).range(span);
            self.emit(msg);
        }
        // [dcl.asm] GNU: a label on an automatic variable is ignored.
        if kind == DeclKind::Var
            && self.in_local_scope()
            && ds.storage.is_none()
            && ds.thread_local.is_none()
        {
            let text = String::from_utf8_lossy(self.ast.strings.bytes(lit)).into_owned();
            let msg = self.diag(DiagId::sema_asm_label_on_auto_decl, loc).arg(text);
            self.emit(msg);
        }
        if kind == DeclKind::Var && matches!(ds.storage, Some((StorageSpec::Register, _))) {
            self.check_register_variable(ds, decl, lit, loc);
        }
        // Checked above (the label's own checks).
        let node = AttrNode {
            kind: AttrKind::ASM_LABEL,
            syntax: AttrSyntax::Keyword,
            flags: AttrNode::CHECKED,
            loc,
            a: lit.raw(),
            b: 0,
        };
        let id = self.ast.attrs.push(node);
        attrs.insert(0, id);
        let first = self.ast.first(decl);
        let _ = self.ast.decls.cold.asm_label.insert(first, lit);
    }

    /// A GNU register variable `register T v asm("reg")` ([dcl.asm]; clang
    /// `ActOnVariableDeclarator`). At block scope the register name must be
    /// one the target knows; at file scope also one the target can hold a
    /// global variable in, of the variable's size, and the type must be
    /// integral or a pointer (else the variable is invalid). A dependent
    /// type's size is not checked.
    fn check_register_variable(&mut self, ds: &DeclSpec, v: DeclId, lit: StringLitId, loc: Loc) {
        let arch = self.abi.triple.arch;
        let name = String::from_utf8_lossy(self.ast.strings.bytes(lit)).into_owned();
        let ty = self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR);
        if !kiln_abi::asm::is_valid_register_name(arch, &name) {
            self.emit(self.diag(DiagId::sema_asm_unknown_register_name, loc).arg(name));
        } else if !self.in_local_scope() && !self.is_dependent_type(ty) {
            let bits = self.query_type_size_align_ref(ty).map(|(s, _)| s * 8);
            let size = bits.map(|b| kiln_abi::asm::global_register_size_mismatch(arch, &name, b));
            let unreserved =
                self.clang_compat >= 22 && !kiln_abi::asm::global_register_reserved_22(arch, &name);
            match size {
                Some(Some(_)) if unreserved => {
                    let msg = self.diag(DiagId::sema_asm_invalid_global_var_reg, loc).arg(name);
                    self.emit(msg);
                }
                Some(None) => {
                    let msg = self.diag(DiagId::sema_asm_invalid_global_var_reg, loc).arg(name);
                    self.emit(msg);
                }
                Some(Some(true)) => {
                    let msg = self.diag(DiagId::sema_asm_register_size_mismatch, loc).arg(name);
                    self.emit(msg);
                }
                _ => {}
            }
        }
        // A dependent type is neither integral nor a pointer (clang 19
        // diagnoses it on x86_64 and crashes on AArch64).
        if self.in_local_scope() || self.is_error_type(ty) {
            return;
        }
        let t = &self.ast.types;
        if !t.is_integral(ty) && !t.is_pointer(ty) {
            // clang 22 reports at the type specifier, clang 19 at the
            // decl-specifier-seq.
            let at = if self.clang_compat >= 22 { ds.type_loc.unwrap_or(ds.loc) } else { ds.loc };
            self.error(DiagId::sema_asm_bad_register_type, at);
            self.invalidate(v);
        }
    }

    /// Reports an unsupported construct (`{what} is not supported yet`).
    pub fn unsupported(&self, what: &str, loc: Loc) {
        // kiln-gap: forward
        let d = self.diag(DiagId::parse_unsupported, loc).arg(what);
        self.emit(d);
    }

    /// Whether function types `a` and `b` are the same apart from their
    /// exception specifications, GNU `noreturn` and calling convention
    /// (which declarations of one function merge, clang
    /// `MergeFunctionDecl`).
    pub(crate) fn same_ignoring_exc_spec(&mut self, a: QualType, b: QualType) -> bool {
        let t = &self.ast.types;
        let (Some(pa), Some(pb)) = (t.proto(a).copied(), t.proto(b).copied()) else {
            return false;
        };
        let (ra, rb) = (t.params(&pa).to_vec(), t.params(&pb).to_vec());
        // The calling convention and `no_caller_saved_registers` do not
        // decide correspondence either: a redeclaration naming another is
        // diagnosed by `Sema::merge_cc` (clang `IsOverload` /
        // `MergeFunctionDecl`, WP-808); nor do the SME attributes
        // (`Sema::check_sme_redecl`, WP-1426).
        let plain = |i: FuncInfo| {
            i.with_noreturn(false)
                .with_cc(kiln_ast::types::CallConv::Default)
                .with_no_caller_saved_regs(false)
                .with_sme(0)
        };
        let (ia, ib) = (plain(pa.info()), plain(pb.info()));
        let a = self.ast.types.function(pa.ret(), &ra, ia, ExcSpec::None);
        let b = self.ast.types.function(pb.ret(), &rb, ib, ExcSpec::None);
        self.ast.types.same_type(a, b)
    }

    /// Type identity of function types `a` and `b`, their exception
    /// specifications included: before C++17 the specification is not
    /// part of the type, but the declarations of a function must still
    /// agree on it ([except.spec]/5; spec/types.md §5.4).
    pub(crate) fn same_type_and_exc(&self, a: QualType, b: QualType) -> bool {
        let t = &self.ast.types;
        if !t.same_type(a, b) {
            return false;
        }
        t.options().noexcept_in_type || {
            let id = kiln_ast::types::TypeContext::exc_identity;
            id(self.written_exc_spec(a)) == id(self.written_exc_spec(b))
        }
    }

    /// The exception specification of function type `q` as written (the
    /// canonical one when `q` is sugar over the function type).
    pub(crate) fn written_exc_spec(&self, q: QualType) -> ExcSpec {
        let t = &self.ast.types;
        t.proto_of(q.ty()).or_else(|| t.proto(q)).map_or(ExcSpec::None, |p| t.exc_spec(p))
    }

    /// `exc` spelled as in a function type (`noexcept`, `throw()`,
    /// `throw(T, U)`, `noexcept(expr)`), without the leading space.
    pub(crate) fn exc_spec_spelling(&self, exc: ExcSpec) -> String {
        match exc {
            ExcSpec::DynamicNone => "throw()".to_owned(),
            ExcSpec::Dynamic(l) => {
                let tys: Vec<String> =
                    self.ast.types.type_list_types(l).iter().map(|&t| self.ty_str(t)).collect();
                format!("throw({})", tys.join(", "))
            }
            ExcSpec::NothrowAttr => "__attribute__((nothrow))".to_owned(),
            ExcSpec::NoexceptExpr { expr, .. } => {
                let mut s = String::from("noexcept(");
                kiln_ast::types::TypeNames::write_expr(&self.ast, expr, &mut s);
                s.push(')');
                s
            }
            _ => "noexcept".to_owned(),
        }
    }

    /// clang's `err_use_with_wrong_tag` at the class-key or `enum` at
    /// `kw` naming `name`, which found tag `prev` of another kind
    /// ([dcl.type.elab]/3), with its "previous use is here" note.
    pub(crate) fn diag_wrong_tag(&self, name: impl Into<String>, kw: Loc, prev: DeclId) {
        let note = self.diag(DiagId::note_previous_use, self.ast.decls.get(prev).loc());
        let msg = self.diag(DiagId::sema_use_with_wrong_tag, kw).arg(name.into()).with_note(note);
        self.emit(msg);
    }

    /// [dcl.fct.def.general]/1: a previous member's body, delete or
    /// explicit default counts as a definition for redeclaration notes.
    pub(crate) fn is_previous_member_definition(&self, f: DeclId) -> bool {
        let spec = self.fn_spec(f);
        self.ast.definition(f) == Some(f)
            || self.delayed_bodies.contains(&f)
            || spec.is_deleted()
            || spec.defaulted() == Defaulted::Explicit
    }

    pub(crate) fn note_prev(
        &self,
        msg: kiln_diag::Diag,
        prev: DeclId,
        definition: bool,
    ) -> kiln_diag::Diag {
        self.note_prev_at(msg, prev, definition, self.ast.decls.get(prev).loc())
    }

    fn note_prev_at(
        &self,
        msg: kiln_diag::Diag,
        prev: DeclId,
        definition: bool,
        loc: Loc,
    ) -> kiln_diag::Diag {
        let id = if definition {
            DiagId::note_previous_definition
        } else {
            DiagId::note_previous_declaration
        };
        let msg = msg.with_note(self.diag(id, loc));
        // A member `define_aggregate` injected (spec/reflection.md §6.2).
        match self.ast.decls.cold.injection_point.get(prev) {
            Some(&at) => msg.with_note(self.diag(DiagId::note_kiln_injected_here, at)),
            None => msg,
        }
    }

    /// The qualified name of member `p` as clang's
    /// `getQualifiedNameAsString` prints it: a partial specialization
    /// context with its canonical arguments (`'P<type-parameter-0-0,
    /// int>::g'`), a class template's pattern without any (`'D::g'`).
    fn member_qualified_name(&self, p: DeclId) -> String {
        let q = self.qualified_decl_name(p);
        let Some(pc) = self.ast.decls.get(p).ctx() else { return q };
        let Some((_, info)) = self.ast.partial_spec_info(self.ast.first(pc)) else { return q };
        // Both clangs print the partial specialization's canonical
        // arguments here (its qualified name, not a type).
        let mut desc = self.decl_name(pc);
        let names = crate::names::sema_names(self);
        let args = self.ast.types.canonical_args(info.args);
        kiln_ast::types::write_arg_list(&self.ast.types, &names, args, &mut desc);
        let outer = self.qualified_decl_name(pc);
        let outer = outer.rsplit_once("::").map_or(String::new(), |(o, _)| format!("{o}::"));
        format!("{outer}{desc}::{}", self.decl_name(p))
    }

    /// True if member function `p` and the function type `ty` differ in
    /// their return types only ([over.load]/2).
    fn differs_in_return(&mut self, p: DeclId, ty: QualType) -> bool {
        if self.kind_of(p) != DeclKind::CXXMethod {
            return false;
        }
        let Some(pty) = self.declared_fn_type(p) else { return false };
        match (self.ast.types.proto(pty), self.ast.types.proto(ty)) {
            (Some(a), Some(b)) => !self.ast.types.same_type(a.ret(), b.ret()),
            _ => false,
        }
    }

    /// Adds clang's "forward declaration of 'X'" note to an
    /// incomplete-type error when `ty` (or its array element) is a
    /// declared but undefined class ([basic.types.general]/5).
    pub(crate) fn incomplete_note(&self, msg: kiln_diag::Diag, ty: QualType) -> kiln_diag::Diag {
        let mut t = ty;
        while self.ast.types.is_array(t) {
            match self.ast.types.element(t) {
                Some(e) => t = e,
                None => break,
            }
        }
        let Some(rec) = self.ast.types.as_record(t) else { return msg };
        if let Some(def) = self.ast.definition(rec) {
            // Still being defined (clang `RequireCompleteType` on a tag
            // that `isBeingDefined`).
            if self.defining.contains(&def) || self.suspended_defining.contains(&def) {
                // An invalid class (a member of incomplete type) is not
                // reported again (clang).
                if self.invalid_defining.contains(&def) {
                    self.inst.suppress_next_error.set(true);
                    return msg;
                }
                // A specialization being instantiated prints its arguments.
                let at = self.ast.decls.get(def).loc();
                let note = self.diag(DiagId::note_definition_not_complete, at);
                let note = if self.ast.spec_info(def).is_some() {
                    note.arg(format!("'{}'", self.name_for_diagnostic(def)))
                } else {
                    note.arg(format!("'{}'", self.qualified_decl_name(def)))
                };
                return msg.with_note(note);
            }
            return msg;
        }
        // A class declared invalid by an elaborated-type-specifier that
        // named a typedef or template ("typedef 'X' cannot be referenced
        // with the 'struct' specifier"): clang's declarator, and so every
        // use of the type, is invalid, and nothing more is reported.
        if self.ast.decls.get(rec).has(DeclFlags::INVALID)
            && self.ast.decls.get(rec).misc().friend() == FriendKind::Undeclared
        {
            self.inst.suppress_next_error.set(true);
            return msg;
        }
        if self.inst.undefined_diagnosed.get() == Some(rec) {
            self.inst.undefined_diagnosed.set(None);
            self.inst.suppress_next_error.set(true);
            return msg;
        }
        // A member class of an implicit specialization declared
        // explicitly specialized: clang moves the instantiation's
        // location to that declaration ([temp.expl.spec]/1).
        let explicit_member = self
            .ast
            .member_spec_info(self.ast.first(rec))
            .is_some_and(|(_, m)| m.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization);
        let at = if explicit_member { self.ast.latest(rec) } else { rec };
        let loc = self.ast.decls.get(at).loc();
        // A specialization prints with its arguments (`'A<char>'`).
        // In C the type prints with its tag keyword (`'struct S'`).
        let name = if self.ast.spec_info(rec).is_some() || self.is_c() {
            self.decl_ty_str(self.tag_type(rec))
        } else {
            self.qualified_decl_name(rec)
        };
        msg.with_note(self.diag(DiagId::note_forward_declaration, loc).arg(format!("'{name}'")))
    }

    /// P2169: `name` is the placeholder `_` ([basic.scope.scope]/5).
    pub(crate) fn is_placeholder_name(&self, name: Symbol) -> bool {
        self.ast.symbols().as_str(name) == "_"
    }

    /// A name-independent declaration ([basic.scope.scope]/5) at `loc`
    /// that redeclares `_` in its scope: valid, and before C++26 clang's
    /// `-Wc++26-extensions` warning.
    pub(crate) fn diagnose_placeholder_redecl(&self, loc: Loc) {
        if self.std < kiln_lex::Std::Cxx26 {
            self.error(DiagId::sema_ext_placeholder_var, loc);
        }
    }

    pub(crate) fn register_local(&mut self, name: Symbol, d: DeclId) {
        if self.in_local_scope() {
            self.push_local(name, d);
        }
    }

    /// A typedef-name redeclared by a typedef or alias-declaration of
    /// `name` at `loc` with type `underlying`, the previous one being `p`
    /// (`alias_template`: both are alias template patterns). The previous
    /// declaration to chain to, `None` after a diagnostic.
    pub(crate) fn check_typedef_redefinition(
        &mut self,
        p: DeclId,
        underlying: QualType,
        alias_template: bool,
        name: Symbol,
        loc: Loc,
    ) -> Option<DeclId> {
        let pk = self.ast.decls.get(p).kind();
        let pty = self.ast.decls.typedef(p).map_or(QualType::ERROR, |t| t.underlying);
        // [dcl.typedef]/4 with [temp.over.link]/5: dependent types compare
        // by their canonical profiles. A redefinition that is not an alias
        // template's is checked only when neither type is dependent
        // (clang's `isIncompatibleTypedef`); a mismatch is then diagnosed
        // at instantiation.
        let t = &self.ast.types;
        let deferred = !alias_template && (t.is_dependent(pty) || t.is_dependent(underlying));
        if !deferred && !t.same_type(pty, underlying) {
            // The kind is the previous declaration's (clang).
            let msg = self
                .diag(DiagId::sema_redefinition_different_typedef, loc)
                .arg(match (pk, alias_template) {
                    (_, true) => "2",
                    (DeclKind::TypeAlias, false) => "1",
                    (_, false) => "0",
                })
                .diff_args(self, underlying, pty);
            let msg = self.note_prev(msg, p, true);
            self.emit(msg);
            return None;
        }
        if self.kind_of(self.ctx) == DeclKind::CXXRecord {
            // [dcl.typedef]/4, CWG56/424: a typedef-name is not redeclared
            // in class scope.
            let msg = self.diag(DiagId::sema_redefinition, loc).arg(sym_str(self, name));
            let msg = self.note_prev(msg, p, true);
            self.emit(msg);
            return None;
        }
        Some(p)
    }

    /// A typedef or alias-declaration of `name` at `loc` (`using_loc`: an
    /// alias template's `using`, where clang reports it) whose scope
    /// declares `p`, not a typedef-name it may redeclare: clang's
    /// "redefinition of 'X' as different kind of symbol" ([basic.scope.scope]/4).
    fn diag_typedef_different_kind(
        &mut self,
        p: DeclId,
        name: Symbol,
        using_loc: Option<Loc>,
        loc: Loc,
    ) {
        let msg = self
            .diag(DiagId::sema_redefinition_different_kind, using_loc.unwrap_or(loc))
            .arg(sym_str(self, name));
        let msg = if self.kind_of(p) == DeclKind::TypeAliasTemplate {
            msg.with_note(self.diag(DiagId::note_previous_definition, self.conflict_loc(p)))
        } else {
            self.note_prev(msg, p, true)
        };
        self.emit(msg);
    }

    /// A typedef or alias-declaration at `loc` of type `underlying` naming
    /// `tag`, a class or enumeration of the same name and scope
    /// ([dcl.typedef]/5-6, [class.name]/2: the typedef-name may only
    /// denote that class again, as in `typedef struct S S;`). A dependent
    /// type on either side is not checked, nor at instantiation (clang
    /// `isIncompatibleTypedef` at the definition only; a member of a
    /// template is dependent there).
    /// False after "typedef redefinition with different types", whose
    /// kind is always "typedef" since the previous declaration is the tag.
    fn check_typedef_of_tag(&mut self, tag: DeclId, underlying: QualType, loc: Loc) -> bool {
        // The class's own type, printed qualified (clang
        // `getTypeDeclType`).
        let tag_ty = self.ast.types.canonical(self.tag_type(tag));
        let t = &self.ast.types;
        if t.is_dependent(tag_ty)
            || t.is_dependent(underlying)
            || t.same_type(tag_ty, underlying)
            || self.inst.stack.in_instantiation_record()
        {
            return true;
        }
        let msg = self
            .diag(DiagId::sema_redefinition_different_typedef, loc)
            .arg("0")
            .arg(self.ty_arg(underlying))
            .arg(format!("'{}'", self.decl_ty_str(tag_ty)));
        let msg = self.note_prev(msg, tag, true);
        self.emit(msg);
        false
    }

    /// `typedef T name;` or `using name = T;` ([dcl.typedef]).
    #[allow(clippy::too_many_lines, reason = "one declaration's semantic checks in clang's order")]
    fn act_on_typedef(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        name: Symbol,
        alias: bool,
    ) -> DeclId {
        if let Some((s, loc)) = ds.storage.filter(|(s, _)| *s != StorageSpec::Typedef) {
            let _ = s;
            self.error(DiagId::sema_storage_class_on_typedef, loc);
        }
        // [dcl.meaning.general]/2: a qualified declarator-id declares a
        // member or a namespace member already declared, never a
        // typedef-name (clang `err_qualified_typedef_declarator`).
        if !alias && d.qualifier.is_some() {
            self.error(DiagId::sema_qualified_typedef_declarator, d.name_loc());
        }
        let (ctx, lexical) = self.decl_contexts(d);
        // An earlier redefinition that was diagnosed is not the previous
        // declaration (as in clang, which does not chain invalid
        // redeclarations): the later one is compared with the valid one.
        let found: Vec<DeclId> = match d.qualifier {
            Some(q) => self.lookup_qualified(q, name, LookupKind::Ordinary).decls,
            None => self.lookup_current_scope(name),
        };
        let prev = found.iter().rev().copied().find(|&p| {
            let n = self.ast.decls.get(p);
            let invalid_typedef = matches!(n.kind(), DeclKind::Typedef | DeclKind::TypeAlias)
                && n.has(DeclFlags::INVALID);
            !is_tag_kind(n.kind()) && !invalid_typedef
        });
        // C++ [basic.scope.scope]/4, [dcl.typedef]/5-6: a class or
        // enumeration of the scope, with no other declaration of the name
        // there, is the previous declaration (clang's ordinary redeclaration
        // lookup finds tags in C++, a friend's class not yet declared in the
        // namespace too; C17 6.2.3 keeps them apart).
        // A using-declaration of the scope that names a class counts as
        // that class ([namespace.udecl]/1: clang's lookup sees its target).
        let prev_tag = if prev.is_none() && !self.is_c() {
            found.iter().rev().copied().find(|&p| is_tag_kind(self.kind_of(p))).or_else(|| {
                let shadows =
                    if d.qualifier.is_none() { self.current_scope_shadows(name) } else { vec![] };
                shadows
                    .into_iter()
                    .rev()
                    .map(|s| self.ast.strip_shadow(s))
                    .find(|&t| is_tag_kind(self.kind_of(t)))
            })
        } else {
            None
        };
        // `typedef struct { } T;` / `using T = struct { };`: T names the
        // class or enumeration for linkage purposes ([dcl.typedef]/9).
        let anon_tag = ds.tag.filter(|&t| {
            ds.tag_declares
                && d.chunks.is_empty()
                && ds.cv.is_empty()
                && ds.atomic_qual.is_none()
                && !(alias && self.templ.cur.is_some())
                && self.ast.decls.get(t).name().is_empty()
                && self.ast.decls.typedef_for_anon(t).is_none()
        });
        if let Some(t) = anon_tag {
            self.check_non_c_typedef_for_linkage(t, name, d.name_loc(), alias);
        }
        let underlying = match anon_tag {
            Some(t) => {
                let tag_ty = self.ast.decls.get(self.ast.first(t)).ty().unwrap_or(QualType::ERROR);
                self.ast.types.elaborated(ds.keyword, None, tag_ty)
            }
            None => ty,
        };
        let mut prev_ok = None;
        // An alias template redeclared ([temp.alias], clang's
        // `ActOnAliasDeclaration`): the same type through equivalent
        // parameters (canonical types compare by depth and index) chains
        // to the earlier pattern.
        let alias_template_prev = prev.and_then(|p| {
            (alias && self.templ.cur.is_some() && self.kind_of(p) == DeclKind::TypeAliasTemplate)
                .then(|| self.pattern_of(p))
                .flatten()
        });
        // [temp.over.link]/6: the heads must be equivalent first (clang
        // drops a redeclaration whose head differs).
        let heads_differ = match (alias_template_prev, self.templ.cur, prev) {
            (Some(_), Some(new), Some(t)) => {
                let old = self.ast.template_info(t).map(|i| i.params);
                old.is_some_and(|old| !self.check_template_heads_match(new, old))
            }
            _ => false,
        };
        let mut invalid = heads_differ;
        let prev = if heads_differ { None } else { alias_template_prev.or(prev) };
        // An alias template's `using` keyword (the declaration spec's
        // location, [`Sema::act_on_alias_decl`]), where clang reports its
        // conflicts.
        let alias_using =
            (alias && self.templ.cur.is_some() && ds.loc.is_valid()).then_some(ds.loc);
        if let Some(p) = prev {
            let pk = self.ast.decls.get(p).kind();
            if matches!(pk, DeclKind::Typedef | DeclKind::TypeAlias)
                && (alias_template_prev.is_some() == self.templ.cur.is_some())
            {
                match self.check_typedef_redefinition(
                    p,
                    underlying,
                    alias_template_prev.is_some(),
                    name,
                    d.name_loc(),
                ) {
                    Some(p) => prev_ok = Some(p),
                    None => invalid = true,
                }
            } else {
                // clang `MergeTypedefNameDecl` makes the typedef-name
                // invalid, so a member lookup that also finds the earlier
                // entity denotes that entity (`LookupResult::resolveKind`).
                self.diag_typedef_different_kind(p, name, alias_using, d.name_loc());
                invalid = true;
            }
        } else if let Some(tag) = prev_tag {
            if alias_using.is_some() {
                // An alias template is not a type (clang
                // `ActOnAliasDeclaration`).
                self.diag_typedef_different_kind(tag, name, alias_using, d.name_loc());
                invalid = true;
            } else {
                invalid = !self.check_typedef_of_tag(tag, underlying, d.name_loc());
            }
        } else if d.qualifier.is_none()
            && let Some(crate::kind_conflict::KindHit::Decl(p)) =
                self.form_kind_conflict(name, NewForm::Typedef)
        {
            // A block-scope `extern` of the namespace (WP-3856).
            self.diag_typedef_different_kind(p, name, alias_using, d.name_loc());
            invalid = true;
        }
        let kind = if alias { DeclKind::TypeAlias } else { DeclKind::Typedef };
        let mut h = DeclHead::new(ctx, DeclName::ident(name), d.name_loc());
        h.lexical = Some(lexical);
        self.mark_pattern_next();
        let td = self.builder().typedef(h, kind, underlying, prev_ok);
        // gsl Pointer inference (spec/sema-class.md §5.6).
        self.infer_gsl_declared_typedef(td, prev_ok.is_none());
        if underlying.quals().is_empty()
            && matches!(
                self.ast.types.view(underlying.ty()),
                TypeView::Vector { kind: kiln_ast::types::VectorKind::Ext, .. }
            )
        {
            self.ext_vector_typedefs.push(td);
        }
        // The decl-specifiers' start: an instantiation finds the type's
        // dependent names from there (§5.8), as in `typedef int
        // (*f)(typename T::type);`.
        if !alias
            && ds.loc.is_valid()
            && ds.loc != d.name_loc()
            && self.is_instantiation_dependent_type(underlying)
        {
            let _ = self.ast.decls.cold.begin_loc.insert(td, ds.loc);
            self.note_decl_type_span(td, ds.loc, ds.after, d.loc, d.after);
            self.note_type_spec_loc(td, ds, d.name_loc());
        } else if ds.loc.is_valid() && ds.loc != d.name_loc() && self.in_unnamed_class() {
            let _ = self.ast.decls.cold.begin_loc.insert(td, ds.loc);
        }
        self.note_ref_loc(td, d, underlying);
        if invalid {
            self.invalidate(td);
        }
        if let Some(t) = anon_tag {
            let _ = self.ast.decls.set_typedef_for_anon(t, td);
        }
        if prev.is_none() {
            self.check_shadow(td, name);
        }
        self.register_local(name, td);
        td
    }

    /// Whether `self.ctx` or any enclosing class currently being defined is
    /// unnamed (`typedef struct { ... } S;` / `using S = struct { ... };`).
    pub(crate) fn in_unnamed_class(&self) -> bool {
        let mut c = Some(self.ctx);
        while let Some(d) = c {
            let n = self.ast.decls.get(d);
            if n.kind() != DeclKind::CXXRecord {
                return false;
            }
            if n.name().is_empty() {
                return true;
            }
            c = n.ctx();
        }
        false
    }

    /// Walks `rec` (and recursively any nested class definitions) looking for
    /// the first non-C-compatible feature for `[dcl.typedef]/9`
    /// (`-Wnon-c-typedef-for-linkage`, P1766R1; clang
    /// `findNonCCompatibleMember`).
    ///
    /// Returns `(reason, loc)` where `reason` selects:
    /// - `0`: base class
    /// - `1`: default member initializer
    /// - `2`: member declaration
    /// - `3`: friend declaration
    /// - `4`: lambda expression
    fn find_non_c_compatible_member(&self, rec: DeclId) -> Option<(u8, Loc)> {
        let r = self.ast.decls.record(rec)?;
        if let Some(&first_base) = self.ast.lists.get(r.bases).first() {
            return Some((0, self.ast.decls.base_spec(first_base).loc));
        }
        for m in self.ast.decls.members(rec) {
            let n = *self.ast.decls.get(m);
            if n.has(DeclFlags::INVALID) {
                continue;
            }
            if n.kind() == DeclKind::CXXRecord && self.ast.closure_lambda(m).is_some() {
                // Clang 22's scan cannot see a lambda declared in an enum
                // body. Use the written owner when mangling places its
                // closure in the enum's enclosing class.
                if self.clang_compat >= 22
                    && self
                        .ast
                        .closure_owner(m)
                        .is_some_and(|owner| self.kind_of(owner) == DeclKind::Enum)
                {
                    continue;
                }
                return Some((4, n.loc()));
            }
            if n.has(DeclFlags::IMPLICIT) {
                continue;
            }
            let begin = self
                .ast
                .decls
                .cold
                .begin_loc
                .get(m)
                .copied()
                .or_else(|| {
                    self.ast
                        .template_info(m)
                        .map(|i| self.ast.templates.param_list(i.params).template_loc)
                        .filter(|l| l.is_valid())
                })
                .unwrap_or(n.loc());
            match n.kind() {
                DeclKind::Friend | DeclKind::FriendTemplate => {
                    return Some((3, begin));
                }
                _ if n.ctx() != Some(rec) => {}
                DeclKind::Field => {
                    if let Some(f) = self.ast.decls.field(m)
                        && (f.flags & FieldData::HAS_DEFAULT_INIT != 0 || f.init.is_some())
                    {
                        let loc = f
                            .init
                            .map(|e| self.begin_loc(e))
                            .filter(|l| l.is_valid())
                            .unwrap_or(begin);
                        return Some((1, loc));
                    }
                }
                DeclKind::CXXRecord => {
                    if self.ast.definition(m) == Some(m)
                        && let Some(hit) = self.find_non_c_compatible_member(m)
                    {
                        return Some(hit);
                    }
                }
                DeclKind::Enum => {
                    // Clang 19 puts a lambda in a member enum's enumerator
                    // initializer in the enclosing class's DeclContext, so
                    // `findNonCCompatibleMember` sees it; clang 22 puts it in
                    // the `EnumDecl` and does not descend into enums.
                    if self.clang_compat < 22 && self.ast.definition(m) == Some(m) {
                        for em in self.ast.decls.members(m) {
                            let en = *self.ast.decls.get(em);
                            if !en.has(DeclFlags::INVALID)
                                && en.kind() == DeclKind::CXXRecord
                                && self.ast.closure_lambda(em).is_some()
                            {
                                return Some((4, en.loc()));
                            }
                        }
                    }
                }
                DeclKind::StaticAssert | DeclKind::Empty | DeclKind::IndirectField => {}
                _ => return Some((2, begin)),
            }
        }
        None
    }

    /// Diagnoses `[dcl.typedef]/9` (`-Wnon-c-typedef-for-linkage`, P1766R1):
    /// an unnamed class given a name for linkage purposes by a typedef or
    /// alias declaration that is not C-compatible (clang
    /// `checkForNonCTypedefForLinkage`).
    fn check_non_c_typedef_for_linkage(
        &mut self,
        tag: DeclId,
        name: Symbol,
        td_loc: Loc,
        alias: bool,
    ) {
        if self.is_c()
            || self.in_typedef_instantiation
            || self.kind_of(tag) != DeclKind::CXXRecord
            || self.ast.definition(tag) != Some(tag)
        {
            return;
        }
        let Some((reason, reason_loc)) = self.find_non_c_compatible_member(tag) else {
            return;
        };
        let rec_loc = self.ast.decls.get(tag).loc();
        let kw_len = match self.ast.decls.record(tag).map(|r| r.tag) {
            Some(TagKind::Struct) => 6,
            Some(TagKind::Class | TagKind::Union) => 5,
            None => 0,
        };
        let warn_loc = if rec_loc.is_file() { rec_loc.with_offset(kw_len) } else { rec_loc };
        let kind_arg = if alias { "1" } else { "0" };
        let name_str = sym_str(self, name);
        let mut msg = self.diag(DiagId::sema_non_c_typedef_for_linkage, warn_loc).arg(kind_arg);
        if rec_loc.is_file() {
            msg = msg.fixit(FixIt::insert(warn_loc, format!(" {name_str}")));
        }
        let msg = msg
            .with_note(
                self.diag(DiagId::note_non_c_typedef_for_linkage_reason, reason_loc)
                    .arg(reason.to_string()),
            )
            .with_note(
                self.diag(DiagId::note_non_c_typedef_for_linkage_name, td_loc)
                    .arg(name_str)
                    .arg(kind_arg),
            );
        self.emit(msg);
    }

    /// Where the type-constraint of the constrained placeholder in the
    /// type `ds d` declares is written: the decl-specifier's, else one in
    /// a trailing return type (`auto (*v)() -> C auto`).
    pub(crate) fn placeholder_constraint_loc(ds: &DeclSpec, d: &Declarator) -> Option<Loc> {
        if ds.auto_constraint.is_some() && ds.constraint_loc.is_valid() {
            Some(ds.constraint_loc)
        } else {
            d.trailing_constraint.is_valid().then_some(d.trailing_constraint)
        }
    }

    /// The `auto` of the decl-specifier's constrained placeholder (its
    /// type-specifier), else `l` (a trailing return type's).
    pub(crate) fn placeholder_auto_loc(ds: &DeclSpec, l: Loc) -> Loc {
        match ds.type_loc {
            Some(t) if ds.auto_constraint.is_some() && t.is_valid() => t,
            _ => l,
        }
    }

    /// The outermost `&`/`&&` of `d` when its declared type is a
    /// reference (its first chunk), else invalid.
    pub(crate) fn outer_ref_loc(d: &Declarator) -> Loc {
        match d.chunks.first() {
            Some(Chunk::LRef { loc } | Chunk::RRef { loc }) => *loc,
            _ => Loc::INVALID,
        }
    }

    /// The innermost `*`, `C::*` or `[` of `d`, when that chunk applies to the
    /// decl-specifiers ([`Sema::inner_chunk_locs`]); invalid otherwise.
    pub(crate) fn inner_chunk_loc(d: &Declarator) -> Loc {
        match d.chunks.last() {
            Some(
                Chunk::Pointer { loc, .. }
                | Chunk::Array { loc, .. }
                | Chunk::MemberPointer { star: loc, .. },
            ) => *loc,
            _ => Loc::INVALID,
        }
    }

    /// Records the outermost `&`/`&&` ([`Sema::ref_locs`]) and the
    /// innermost `*`/`[` ([`Sema::inner_chunk_locs`]) of declaration `id`
    /// of dependent type `ty` declared by `d`.
    pub(crate) fn note_ref_loc(&mut self, id: DeclId, d: &Declarator, ty: QualType) {
        let (l, c) = (Self::outer_ref_loc(d), Self::inner_chunk_loc(d));
        if (l.is_valid() || c.is_valid()) && self.is_instantiation_dependent_type(ty) {
            if l.is_valid() {
                self.ref_locs.insert(id, l);
            }
            if c.is_valid() {
                self.inner_chunk_locs.insert(id, c);
            }
        }
    }

    /// Whether return type `ret` is const-qualified after its reference
    /// (`const T &`): an assignment to the call names it
    /// ([`Sema::type_spec_locs`]).
    fn returns_const(&self, ret: QualType) -> bool {
        let t = &self.ast.types;
        let p = match t.canonical_view(ret) {
            TypeView::LValueRef(p) | TypeView::RValueRef(p) => p,
            _ => ret,
        };
        t.effective_quals(p).is_const()
    }

    /// `using name = type-id;` ([dcl.typedef]/2).
    /// Records where `d`'s first type-specifier was written (when not at
    /// its name `name`) for a substituted declarator's function type
    /// ([`Sema::type_spec_locs`]); the caller checks the type is dependent.
    pub(crate) fn note_type_spec_loc(&mut self, d: DeclId, ds: &DeclSpec, name: Loc) {
        if let Some(tl) = ds.type_loc
            && tl.is_valid()
            && tl != name
        {
            self.type_spec_locs.insert(d, tl);
        }
    }

    /// `using name = type-id;` whose type-id `ty` is invalid: it declares
    /// nothing ([dcl.typedef]/2; clang's `ActOnAliasDeclaration` returns no
    /// declaration for an invalid type), and what its type-id left pending
    /// for the alias is dropped; returns whether so. A variable length
    /// array type-id is not invalid in that sense (clang declares the
    /// alias and rejects it at its name, the pending diagnostic
    /// [`Sema::act_on_alias_decl`] reports). A template head around it
    /// stays untaken, as after a type-id that did not parse.
    pub fn alias_declares_nothing(&mut self, ty: QualType) -> bool {
        if !self.is_error_type(ty) || self.pending_alias_vla.is_some() {
            return false;
        }
        self.pending_chunk_loc = Loc::INVALID;
        true
    }

    /// `using name = type-id;` ([dcl.typedef]/2); `type_loc` is where
    /// the type-id starts and `using_loc` the `using` keyword (each
    /// invalid when not written). The first `own` of `attrs` follow the
    /// name; the rest are the type-id's. When the type-id directly defines
    /// an unqualified anonymous class or enumeration with no declarator
    /// chunks, `anon_tag` carries `(tag, keyword)` for `[dcl.typedef]/9`.
    #[allow(clippy::too_many_arguments, reason = "the parsed alias-declaration's parts")]
    pub fn act_on_alias_decl(
        &mut self,
        name: Symbol,
        name_loc: Loc,
        ty: QualType,
        attrs: &[AttrId],
        own: usize,
        type_loc: Loc,
        using_loc: Loc,
        anon_tag: Option<(DeclId, TagKeyword)>,
    ) -> DeclId {
        if let Some(id) = self.pending_alias_vla.take() {
            self.error(id, name_loc);
        }
        // [temp.local]/6, as for a typedef (WP-1042).
        self.check_template_param_shadow(name, name_loc);
        let mut d = Declarator::new(DeclaratorContext::File, name_loc);
        d.name = Some((name, name_loc));
        // The spec's location is the `using` keyword: an alias template's
        // conflicts are reported there ([`Sema::act_on_typedef`]).
        let mut ds = DeclSpec::new(if using_loc.is_valid() { using_loc } else { name_loc });
        let _ = self.take_template_head(None);
        let _ = self.check_template_in_local_class(false, Loc::INVALID);
        // The type-id's attributes modify its type; then those after the
        // name, which appertain to the alias.
        let (own, of_type) = attrs.split_at(own.min(attrs.len()));
        // A `mode` in the type-id is dropped silently (clang's
        // `ActOnTypeName` skips the unused-attribute check for an alias).
        let mut type_attrs = of_type.to_vec();
        type_attrs.retain(|&a| self.ast.attrs.get(a).kind != AttrKind::MODE);
        let ty = self.apply_vector_attrs(ty, &mut type_attrs, true, VectorAttrPos::Type(None));
        let mut attrs = own.to_vec();
        let ty = self.apply_vector_attrs(ty, &mut attrs, true, VectorAttrPos::Decl);
        attrs.extend(type_attrs);
        let ty = self.apply_cc_attrs(ty, &mut attrs, false);
        // [class.mem.general]/22: a member alias (template) named as its
        // class.
        let shadow = self.diagnose_class_name_shadow(self.ctx, name, name_loc);
        if !shadow && let Some((tag, kw)) = anon_tag {
            ds.tag = Some(tag);
            ds.tag_declares = true;
            ds.keyword = kw;
        }
        let td = self.act_on_typedef(&ds, ty, &d, name, true);
        if shadow {
            self.invalidate(td);
        }
        // [temp.variadic]/12: `using U = Ts;`.
        if self.diagnose_unexpanded_declarator(ty, "declaration type", name_loc) {
            self.declarator_type_invalid = false;
            self.invalidate(td);
        }
        if type_loc.is_valid() && self.is_instantiation_dependent_type(ty) {
            self.type_spec_locs.insert(td, type_loc);
        }
        let chunk = std::mem::replace(&mut self.pending_chunk_loc, Loc::INVALID);
        if chunk.is_valid() && self.is_instantiation_dependent_type(ty) {
            self.inner_chunk_locs.insert(td, chunk);
        }
        // [class.access.spec]/1: a member alias-declaration has the
        // current access, as a member typedef does.
        self.set_member_access(td);
        if let Some(t) = self.finish_template_pattern(td) {
            self.set_member_access(t);
        }
        // An alias template's conflicts are reported at its `using`.
        let at = (self.ast.described_template(td).is_some() && using_loc.is_valid())
            .then_some(using_loc);
        self.check_using_shadow_conflict_at(td, DeclName::ident(name), at);
        self.add_pragma_attrs(td, &mut attrs);
        if !attrs.is_empty() {
            // The declarator's subject table ([dcl.attr], spec/sema.md
            // §4.5): an alias-declaration declares a typedef-name.
            self.check_decl_attrs(td, &mut attrs);
            let _ = self.builder().attach_attrs(td, &attrs);
        }
        td
    }

    #[allow(
        clippy::too_many_lines,
        reason = "[dcl.fct.spec], [dcl.link] and redeclaration checks in order"
    )]
    /// A function declarator; `friend` for the declarator of a friend
    /// declaration ([class.friend]/6-7): an unqualified one declares a
    /// function of the innermost enclosing namespace, lexically in the
    /// class, hidden from ordinary lookup unless declared there before
    /// ([namespace.memdef]/3).
    pub(crate) fn act_on_function(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        name: Symbol,
        friend: bool,
        invalid: bool,
    ) -> DeclId {
        let (ctx, lexical) = self.decl_contexts(d);
        let ctx = if friend && d.qualifier.is_none() {
            self.enclosing_namespace().unwrap_or(self.ast.tu)
        } else {
            ctx
        };
        // A member function ([class.mfct]): declared in its class, or
        // defined out of line with the class as qualifier.
        let method = self.kind_of(ctx) == DeclKind::CXXRecord;
        let ctx = if method { self.ast.definition(ctx).unwrap_or(ctx) } else { ctx };
        let in_class = method && d.qualifier.is_none() && !friend;
        // `friend bool T::operator==(const T&) const;`, `friend int
        // B<T>::f() const;`: a member of a dependent class, matched (and
        // its qualifiers and operator arity checked) at instantiation.
        let dep_member_friend = friend && d.qualifier.is_some() && self.is_dependent_ctx(ctx);
        let mut spec = FnSpec::new()
            .with_written_attrs(d.written_attrs(ds))
            .with_other_written_attrs(d.other_written_attrs(ds, &self.ast.attrs));
        let block = self.in_local_scope();
        let mut invalid_decl = invalid;
        match ds.storage {
            Some((StorageSpec::Static, loc)) if method && !in_class => {
                self.error(DiagId::sema_static_out_of_class, loc);
            }
            Some((StorageSpec::Static, loc)) => {
                if block {
                    self.error(DiagId::sema_static_block_func, loc);
                } else {
                    spec = spec.with_storage(FnStorage::Static);
                }
            }
            Some((StorageSpec::Extern, loc)) if method => {
                self.error(DiagId::sema_storage_class_for_member, loc);
            }
            Some((StorageSpec::Extern, _)) => spec = spec.with_storage(FnStorage::Extern),
            // In a member declaration clang diagnoses the specifier and
            // keeps the declaration valid; elsewhere (namespace or block
            // scope, out-of-class member definitions) the declaration is
            // invalid (clang's `getFunctionStorageClass`, "illegal storage
            // class on function").
            Some((StorageSpec::Mutable, loc)) if in_class => {
                self.error(DiagId::sema_mutable_function, loc);
            }
            Some((StorageSpec::Register, loc)) if in_class => {
                self.error(DiagId::sema_storage_class_for_member, loc);
            }
            Some((StorageSpec::Register | StorageSpec::Mutable | StorageSpec::Auto, loc)) => {
                self.error(DiagId::sema_illegal_storage_class_on_function, loc);
                invalid_decl = true;
            }
            _ => {}
        }
        // [class.free]/1: class-specific allocation and deallocation
        // functions are static members.
        if method
            && d.op_name.is_some_and(|op| {
                matches!(
                    op,
                    OverloadedOperator::New
                        | OverloadedOperator::ArrayNew
                        | OverloadedOperator::Delete
                        | OverloadedOperator::ArrayDelete
                )
            })
        {
            spec = spec.with_storage(FnStorage::Static);
        }
        let explicit_object = d
            .function_params()
            .and_then(<[ParamInfo]>::first)
            .is_some_and(|p| p.explicit_object.is_some());
        // clang diagnoses an explicit object parameter of a namespace- or
        // block-scope function as it parses the parameter, before its
        // qualifiers (a friend's, in its class, after them).
        let early_explicit_object = (!method && !friend && explicit_object).then(|| {
            let params = d.function_params().unwrap_or_default();
            self.explicit_object_member(ds, params, false, false)
        });
        let fn_chunk = matches!(d.chunks.first(), Some(Chunk::Function { .. }));
        let ty = if (!method && !dep_member_friend || explicit_object) && fn_chunk {
            self.drop_invalid_fn_quals(ty, d, method, ds.loc)
        } else if in_class && spec.storage() == FnStorage::Static {
            self.check_static_method_quals(ty, d, ds.loc)
        } else {
            ty
        };
        // [except.spec]/9: a deallocation function without an exception
        // specification is non-throwing (C++11 on: C++03 has no such rule,
        // clang gates it on C++11 as well).
        let ty = match d.op_name {
            Some(OverloadedOperator::Delete | OverloadedOperator::ArrayDelete)
                if (method
                    || self.kind_of(self.ast.redecl_context(ctx)) != DeclKind::Namespace)
                    && self.std >= kiln_lex::Std::Cxx11
                    && self.written_exc_spec(ty) == ExcSpec::None =>
            {
                self.with_basic_noexcept(ty)
            }
            _ => ty,
        };
        let ty = if self.std < kiln_lex::Std::Cxx14
            && method
            && ds.constexpr.is_some()
            && !explicit_object
            && spec.storage() != FnStorage::Static
        {
            self.cxx11_constexpr_const(ty, d, (!in_class).then(|| d.fn_decl_name(name)))
        } else {
            ty
        };
        if let Some(l) = ds.inline {
            // [dcl.inline]/5: not on a block-scope function declaration
            // (clang `err_inline_declaration_block_scope`, at `inline`).
            if block && !method {
                self.inline_block_scope(d, l);
            } else {
                spec = spec.with_inline(true);
            }
        }
        if ds.constexpr.is_some() {
            spec = spec.with_constexpr_kind(ConstexprKind::Constexpr).with_implicit_inline(true);
        } else if ds.consteval.is_some() {
            spec = spec.with_constexpr_kind(ConstexprKind::Consteval).with_implicit_inline(true);
        } else if let Some(at) = ds.constinit {
            // [dcl.constinit]/1: only on variables (clang
            // `err_constinit_non_variable`; WP-3732).
            self.error(DiagId::sema_constinit_non_var, at);
        }
        let variadic = self.ast.types.proto(ty).is_some_and(|p| p.info().variadic());
        spec = spec.with_variadic(variadic);
        // [basic.start.main]/2: `main` returns `int`. clang's `CheckMain`
        // makes a `main` with a wrong return type or parameter list
        // invalid: it redeclares nothing and is not reported as a
        // template.
        let mut main_invalid = false;
        let fn_static = matches!(ds.storage, Some((StorageSpec::Static, _)));
        let c_linkage_main =
            !method && !friend && self.is_c_linkage_main_name(lexical, name, fn_static);
        if (self.is_global_main_name(ctx, name) || c_linkage_main)
            && let Some(p) = self.ast.types.proto(ty).copied()
        {
            self.warn_main_decl(&p, c_linkage_main, d.name_loc());
            // [basic.start.main]/3: `main` is not static or inline (clang's
            // `CheckMain` diagnoses and keeps the declaration).
            if let Some((StorageSpec::Static, l)) = ds.storage {
                self.error(DiagId::sema_static_main, l);
            }
            if let Some(l) = ds.inline {
                self.error(DiagId::sema_inline_main, l);
            }
            let ret = p.ret();
            if !self.ast.types.same_type(ret, QualType::INT) && !self.is_error_type(ret) {
                let at = ds.type_loc.unwrap_or(ds.loc);
                if self.is_c() && self.gnu {
                    // GNU C accepts it with a warning (clang
                    // `ext_main_returns_nonint`, WP-1286).
                    let ret_span = Span::new(at, at);
                    let note = self
                        .diag(DiagId::note_main_change_return_type, at)
                        .range(ret_span)
                        .fixit(FixIt::replace(ret_span, "int"));
                    let d = self.diag(DiagId::sema_main_returns_nonint_gnu_c, at).with_note(note);
                    self.emit(d);
                } else {
                    self.error(DiagId::sema_main_returns_nonint, at);
                    main_invalid = true;
                }
            }
            main_invalid |= self.check_main_params(&p, d.name_loc());
            // P3618R0 ([basic.start.main]/3): `main` is attached to the
            // global module; clang 22 warns in a named module's purview
            // outside a linkage specification (clang 19 is silent).
            if self.clang_compat >= 22 && !friend && self.attaches_to_named_module(lexical) {
                let w = self.diag(
                    DiagId::sema_main_attached_to_named_module,
                    ds.type_loc.unwrap_or(ds.loc),
                );
                self.emit(w);
            }
            // [basic.start.main]/3: `main` is not constexpr or consteval;
            // clang drops the specifier.
            if let Some((l, which)) =
                ds.constexpr.map(|l| (l, 0u8)).or(ds.consteval.map(|l| (l, 1u8)))
            {
                let m = self.diag(DiagId::sema_constexpr_main, l).arg(which);
                self.emit(m);
                spec = spec.with_constexpr_kind(ConstexprKind::None).with_implicit_inline(false);
            }
            if !main_invalid {
                self.warn_main_one_arg(&p, d.name_loc());
            }
            if !main_invalid && self.templ.cur.is_some() {
                self.diagnose_main_template(d.name_loc());
                main_invalid = true;
            }
        }
        let mut prev_ok = None;
        // A function with an invalid parameter (a `void` parameter, an
        // erroneous default argument) is invalid (clang's
        // `ActOnFunctionDeclarator`).
        invalid_decl |= d.function_params().is_some_and(|ps| ps.iter().any(|p| p.invalid));
        // So is one whose decl-specifiers name no type (`f(int);`,
        // `R::h(int);` after "a type specifier is required", or after an
        // unknown type name; WP-411).
        invalid_decl |= d.special.is_none() && (ds.type_error || self.untyped_invalid(ds));
        // So is one whose type has an exception specification beyond one
        // level of indirection (`void (**(*h())())() throw(int);`; clang
        // `D.isInvalidType()`, WP-1102).
        invalid_decl |= std::mem::take(&mut self.declarator_distant_exc);
        let mut invalid_redecl = invalid_decl;
        // A redeclaration of an invalid declaration (below).
        let mut prev_invalid = false;
        let late_exc =
            d.late_noexcept.is_some() || matches!(self.written_exc_spec(ty), ExcSpec::Deferred(_));
        let mut delayed_prev = false;
        // A non-dependent friend of a templated class: the function it
        // would redeclare once instantiated, whose exception
        // specification it is checked against now (`pattern_friend_prev`).
        let mut pattern_prev = None;
        // The non-function member an out-of-line member function
        // declaration names (`X S::x();` for `static X x;`).
        let mut other_kind_member = None;
        // The declaration this one's attributes are checked against after
        // a definition when it differs from `prev_ok` (`after_def_prev`).
        let mut attr_prev = None;
        let fkind = if method { DeclKind::CXXMethod } else { DeclKind::Function };
        let new_fn = NewFn {
            ty,
            is_static: spec.storage() == FnStorage::Static,
            head: self.templ.cur,
            requires: d.trailing_requires,
            enable_if: self.new_fn_enable_if(&d.attrs),
            member_using: false,
            pass_object_size: d.function_params().is_some_and(|ps| {
                ps.iter()
                    .flat_map(|p| &p.attrs)
                    .any(|&a| self.ast.attrs.get(a).kind == AttrKind::PASS_OBJECT_SIZE)
            }),
            explicit_object,
        };
        let dname = d.fn_decl_name(name);
        let fname = match d.op_name {
            // clang's `DeclarationName` printing: `operator new`.
            Some(op) if op.spelling().starts_with(char::is_alphabetic) => {
                format!("operator {}", op.spelling())
            }
            Some(op) => format!("operator{}", op.spelling()),
            None => self.decl_name_str(dname),
        };
        // A replaceable global allocation or deallocation function
        // redeclares the implicit one ([new.delete]/2). A function template
        // never redeclares an implicit non-template one and matches prior
        // template declarations through `find_prev_function` (WP-4813).
        let global_new_delete = !method
            && !friend
            && self.templ.cur.is_none()
            && self.kind_of(self.ast.redecl_context(ctx)) != DeclKind::Namespace
            && is_global_alloc_op(d.op_name);
        // A friend or template naming a global `operator new`/`delete`
        // declares the implicit ones first ([basic.stc.dynamic.general]/2),
        // as clang does (WP-2540; a friend in a templated class still
        // redeclares nothing until instantiated).
        if (friend || self.templ.cur.is_some())
            && !method
            && is_global_alloc_op(d.op_name)
            && self.kind_of(self.ast.redecl_context(ctx)) == DeclKind::TranslationUnit
        {
            self.declare_global_new_delete();
        }
        // A qualified friend of a namespace function in a templated class
        // whose own head or type is dependent is matched only when the class
        // is instantiated: its template parameters are a level deeper than
        // the namespace template's, and the match may depend on the class's
        // arguments ([temp.friend]/1, [temp.over.link]/6). A name that finds
        // nothing is diagnosed now (clang `ActOnFunctionDeclarator`).
        let templated_friend =
            friend && d.qualifier.is_some() && !method && self.in_templated_class(Some(lexical));
        let deferred_friend =
            templated_friend && (self.templ.cur.is_some() || self.ast.types.is_dependent(ty)) && {
                let mut found = self.prev_candidates_dn(dname, d.qualifier);
                // Redeclaration lookup in a namespace also sees hidden friends
                // declared by earlier classes ([namespace.memdef]/3; WP-3806).
                if let Some(q) = d.qualifier
                    && matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit)
                {
                    for (x, _) in self.redecl_candidates(q, dname, &new_fn) {
                        if !self.is_dependent_friend_fn(x) && !found.contains(&x) {
                            found.push(x);
                        }
                    }
                }
                if found.is_empty()
                    && let Some(q) = d.qualifier
                {
                    found = self.local_extern_redecl_set_qualified(q, dname);
                }
                !found.is_empty()
                    && found.iter().all(|&x| {
                        let k = self.kind_of(self.ast.strip_shadow(x));
                        k.payload() == kiln_ast::decl::PayloadClass::Function
                            || k == DeclKind::FunctionTemplate
                    })
            };
        // A qualified friend naming a member function of a class
        // (`friend int B::f(W<T>&);`, `template<class U> friend int
        // B<T>::g(U, W<T>&);`) in a templated class, whose declarator
        // depends on the enclosing templates: matched against the
        // member when the class is instantiated, with the substituted
        // signature ([temp.friend]/1, [class.friend]/10, [temp.res.general]/3;
        // WP-1110). A member of the dependent class matched now
        // keeps that match (`friend_member_class`).
        // A specifier that is neither the current instantiation nor one
        // of its partial specializations (`C<T>::` inside `V<X, T>`)
        // resolves to the class template itself: deferred the same way.
        // So is a template parameter or a dependent typedef (`friend int
        // T::f();`, [temp.friend]/1): the member is found, and becomes the
        // friend, at instantiation.
        let template_qualifier = self.kind_of(ctx) == DeclKind::ClassTemplate
            || friend && d.qualifier.is_some() && self.is_dependent_ctx(ctx);
        let deferred_method_friend = !deferred_friend
            && self.defers_method_friend(
                friend && (method || template_qualifier),
                d,
                dname,
                (ctx, lexical),
                new_fn,
            );
        // An invalid local-class friend redeclares nothing (clang returns
        // after `DiagnoseInvalidRedeclaration`).
        let local_friend = if friend && d.qualifier.is_none() {
            self.check_local_friend(dname, new_fn, d.name_loc())
        } else {
            LocalFriend::NotLocal
        };
        let bad_local_friend = local_friend == LocalFriend::Invalid;
        invalid_redecl |= bad_local_friend;
        let mut friend_diag_emitted = false;
        let mut using_conflict = false;
        // An invalid declaration (an illegal storage class, an invalid
        // parameter) redeclares nothing either: clang checks it against no
        // previous declaration (`ActOnFunctionDeclarator`).
        let prev = if global_new_delete
            || deferred_friend
            || deferred_method_friend
            || invalid_decl
            || bad_local_friend
            || main_invalid
        {
            None
        } else if let LocalFriend::Redeclares(p) = local_friend
            && !self.in_templated_class(Some(lexical))
        {
            // The block-scope declaration it redeclares ([class.friend]/11).
            Some(p)
        } else if friend && d.qualifier.is_none() && self.in_templated_class(Some(lexical)) {
            // A friend of a templated class redeclares nothing until
            // instantiated (see `is_dependent_friend_fn`), but a kind conflict
            // against a non-function, non-tag entity (e.g. a class template,
            // hidden friend class template of a non-template class, variable,
            // typedef, or namespace) in the enclosing namespace is diagnosed
            // at definition time ([temp.pre]/7; WP-3806, WP-3825).
            if let Some(other) = self
                .ast
                .lookup_local(ctx, dname)
                .iter_with_inline()
                .filter(|&(x, via_inline)| {
                    let dep_friend = self.ast.decls.get(x).misc().friend() != FriendKind::None
                        && self.in_templated_class(self.ast.decls.lexical_ctx(x));
                    !via_inline
                        && !dep_friend
                        && !self.ast.decls.get(x).has(DeclFlags::INVALID)
                        && self.kind_of(x) != DeclKind::UsingShadow
                })
                .map(|(x, _)| x)
                .find(|&x| {
                    let k = self.kind_of(x);
                    !is_tag_kind(k)
                        && k.payload() != kiln_ast::decl::PayloadClass::Function
                        && k != DeclKind::FunctionTemplate
                })
            {
                let msg = self
                    .diag(DiagId::sema_redefinition_different_kind, d.name_loc())
                    .arg(fname.clone());
                let msg = self.note_prev(msg, other, true);
                self.emit(msg);
                invalid_redecl = true;
            }
            // Using-declarators of the enclosing namespace: a non-function,
            // non-tag target (e.g. class template) conflicts now even for a
            // template or dependent friend; a non-template, non-dependent
            // friend is also checked against function/function-template
            // targets now (clang; WP-3825).
            if !invalid_redecl {
                let non_dep = new_fn.head.is_none() && !self.ast.types.is_dependent(ty);
                let shadows: Vec<DeclId> = self
                    .ast
                    .lookup_local(ctx, dname)
                    .iter_with_inline()
                    .filter(|&(x, via_inline)| {
                        !via_inline && self.kind_of(x) == DeclKind::UsingShadow
                    })
                    .map(|(x, _)| x)
                    .collect();
                invalid_redecl |= self.friend_befriends_using_target_opt(
                    &shadows,
                    non_dep.then_some(new_fn),
                    d.name_loc(),
                );
                if non_dep && !invalid_redecl {
                    pattern_prev = self.pattern_friend_prev(ctx, dname, new_fn);
                    if pattern_prev.is_none() {
                        let mut local = self.local_extern_redecl_set(ctx, dname);
                        local.retain(|&x| self.friend_attached_as(lexical, x));
                        pattern_prev = self.pick_pattern_friend_prev(&local, new_fn);
                    }
                }
                // [dcl.inline]/6 holds now too (clang `MergeFunctionDecl`),
                // after the attributes are merged (WP-1850).
                if let Some(p) = pattern_prev {
                    let (after_def, stash) = self.capturing(|s| {
                        ds.inline.is_some() && s.inline_after_definition(p, &fname, d.name_loc())
                    });
                    self.hold_after_def(stash, after_def);
                    if after_def {
                        invalid_redecl = true;
                        pattern_prev = None;
                        attr_prev = Some(Some(p));
                    }
                }
            }
            None
        } else if friend && d.qualifier.is_none() && self.friend_template_apart {
            // Constrained on an enclosing template's parameters: its own
            // template, not one of another scope ([temp.friend]/9).
            None
        } else if friend && d.qualifier.is_none() {
            // Redeclaration lookup in the namespace sees hidden friends,
            // but not the members of its inline namespaces: those are in
            // other scopes ([dcl.meaning.general]/2.3, [namespace.memdef]/3;
            // clang's `FilterLookupForScope` without `AllowInlineNamespace`).
            let mut found = self.hidden_friend_redecl_set(ctx, dname, &new_fn);
            // A using-declarator of the namespace is not redeclared: the
            // friend overloads its target, or, corresponding to it, cannot
            // befriend it ([namespace.udecl]/10, [basic.scope.scope]/4;
            // clang `err_using_decl_friend`).
            let shadows: Vec<DeclId> = found
                .iter()
                .copied()
                .filter(|&x| self.kind_of(x) == DeclKind::UsingShadow)
                .collect();
            found.retain(|&x| self.kind_of(x) != DeclKind::UsingShadow);
            let prev = self.pick_prev_function(&found, new_fn);
            if prev.is_none() {
                invalid_redecl |=
                    self.friend_befriends_using_target(&shadows, new_fn, d.name_loc());
            }
            // Else the entity's block-scope declaration, which only this
            // lookup sees ([basic.link]/8, WP-5751).
            if prev.is_none() && !invalid_redecl {
                let (own, other): (Vec<DeclId>, Vec<DeclId>) = self
                    .local_extern_redecl_set(ctx, dname)
                    .into_iter()
                    .partition(|&x| self.friend_attached_as(lexical, x));
                // One attached to another module declares another function,
                // unless the friend conflicts with it (clang).
                self.pick_prev_function(&own, new_fn).or_else(|| {
                    let p = self.pick_prev_function(&other, new_fn)?;
                    let pty = self.declared_fn_type(p)?;
                    (!self.same_ignoring_exc_spec(pty, ty) && !self.local_extern_unseen(lexical, p))
                        .then_some(p)
                })
            } else {
                prev
            }
        } else if friend
            && !method
            && let Some(q) = d.qualifier
            && matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit)
        {
            match self.match_qualified_ns_friend(q, dname, new_fn, lexical, d.name_loc()) {
                QualifiedFriendMatch::Matched(p) => Some(p),
                QualifiedFriendMatch::None => None,
                QualifiedFriendMatch::Diagnosed => {
                    invalid_redecl = true;
                    friend_diag_emitted = true;
                    None
                }
            }
        } else if friend
            && method
            && let Some(q) = d.qualifier
            && self.kind_of(q) == DeclKind::CXXRecord
        {
            // [namespace.udecl]/10, [class.friend]: a class-qualified friend
            // matches direct members of `q`; if none matches and a
            // using-declaration in `q` introduces a corresponding base member
            // (or non-function, non-tag entity), diagnose it (WP-3825).
            self.declare_implicit_named(q, dname);
            let def = self.ast.definition(q).unwrap_or(q);
            let raw = self.lookup_in_dn(def, dname, LookupKind::Ordinary).found;
            let mut shadows: Vec<DeclId> = Vec::new();
            let mut direct: Vec<DeclId> = Vec::new();
            for x in raw {
                if self.kind_of(x) == DeclKind::UsingShadow {
                    shadows.push(x);
                } else {
                    direct.push(x);
                }
            }
            let p = self.pick_prev_function(&direct, new_fn).map(|p| self.skip_friend_redecls(p));
            if p.is_none() && self.friend_befriends_using_target(&shadows, new_fn, d.name_loc()) {
                invalid_redecl = true;
                friend_diag_emitted = true;
            }
            p
        } else if method {
            let (p, other) =
                self.member_redecl_prev(dname, d.qualifier, new_fn, !in_class && !friend);
            other_kind_member = other;
            p
        } else {
            let prev = self.find_prev_function(dname, d.qualifier, new_fn, d.name_loc());
            using_conflict = prev.is_err();
            invalid_redecl |= using_conflict;
            prev.ok().flatten()
        };
        // [dcl.link]/6: a C-linkage function of another scope (namespace-scope,
        // unqualified friend in `extern "C"`, or block-scope function
        // declaration; WP-3921, WP-3922, WP-3923).
        let mut extern_c_redecl = false;
        let prev = match prev {
            None if !method
                && !invalid_decl
                && !invalid_redecl
                && !main_invalid
                && !bad_local_friend
                && !(friend
                    && (self.in_templated_class(Some(lexical))
                        || d.trailing_requires.is_some()))
                && d.qualifier.is_none()
                && self.templ.cur.is_none()
                && dname.as_ident().is_some() =>
            {
                // WP-803 / WP-3921: a `static`, `internal_linkage`, or
                // `pass_object_size` function is never the C entity of its name.
                let own = new_fn.is_static
                    || new_fn.pass_object_size
                    || self.has_written_internal_linkage(
                        ds,
                        d,
                        DeclKind::Function,
                        ty,
                        false,
                        false,
                    );
                // `main` is not overloaded: another signature conflicts
                // ([basic.start.main]/3).
                let main = !friend && self.is_global_main_name(ctx, name);
                let p = match self.main_overload_prev(name).filter(|_| main) {
                    Some(p) => Some(p),
                    None => self.extern_c_prev(
                        name,
                        false,
                        own,
                        self.ast.types.is_dependent(ty),
                        d.name_loc(),
                    ),
                };
                // Two `overloadable` C-linkage functions of different
                // types overload (clang `IsOverload`); one of the same
                // type in the scope was found as a redeclaration above.
                let overloadable = ds
                    .attrs
                    .iter()
                    .chain(&d.attrs)
                    .any(|&a| self.ast.attrs.get(a).kind == AttrKind::OVERLOADABLE);
                let p = p.filter(|&x| !(overloadable && self.ast.is_overloadable(x)));
                extern_c_redecl = p.is_some();
                p
            }
            p => p,
        };
        // C ([6.7]/4, [6.2.7]/2): no overloading; a function of the name in
        // the scope is redeclared, and an incompatible type conflicts
        // (clang `MergeFunctionDecl`), unless both are `overloadable`.
        let prev = match prev {
            None if self.is_c() && !method && dname.as_ident().is_some() => {
                // A block-scope declaration has linkage ([6.2.2]/4): the
                // visible function is redeclared.
                let cands = if self.in_local_scope() {
                    self.lookup_name(name, LookupKind::Ordinary).decls
                } else {
                    self.prev_candidates_dn(dname, None)
                };
                let c_fn = |x: DeclId| {
                    self.kind_of(x) == DeclKind::Function && !self.ast.is_overloadable(x)
                };
                // Else one declared in another block, or implicitly ([6.2.7]/2;
                // clang `findLocallyScopedExternCDecl`).
                let ns = self.enclosing_namespace();
                let p = cands.into_iter().rev().find(|&x| c_fn(x)).or_else(|| {
                    let mut l = self.local_externs.iter().rev();
                    l.find(|&&(n, s, x)| Some(n) == ns && s == name && c_fn(x)).map(|x| x.2)
                });
                extern_c_redecl |= p.is_some();
                p
            }
            p => p,
        };
        // C: a library function's first declaration redeclares its
        // implicit one (WP-1311, `c_lib_function_redecl_prev`); not a
        // `static` or `overloadable` one, which is a function of its own.
        let prev = match prev {
            None if self.is_c()
                && !invalid_decl
                && !new_fn.is_static
                && dname.as_ident().is_some()
                && !d
                    .attrs
                    .iter()
                    .any(|&a| self.ast.attrs.get(a).kind == AttrKind::OVERLOADABLE) =>
            {
                self.c_lib_function_redecl_prev(name, d.name_loc())
            }
            p => p,
        };
        // [over.load]/2.3 (C++20), [basic.scope.scope]/3 (C++23).
        let prev = match prev {
            None if method && in_class && !friend && !invalid_decl && !explicit_object => {
                self.ref_qualifier_mix(dname, new_fn, d.name_loc())
            }
            p => p,
        };
        // WP-1745: x86-64 function multiversioning (clang
        // `CheckMultiVersionFunction`): a new version is a function of its
        // own (src/fmv_x86.rs).
        let prev = if self.is_x86_mv() && !invalid_decl && !friend {
            let attrs: Vec<AttrId> = ds.attrs.iter().chain(&d.attrs).copied().collect();
            let fnew = crate::fmv_x86::FmvNew {
                ty,
                loc: d.name_loc(),
                spec: spec.with_virtual(ds.virtual_.is_some()),
                is_main: !method && self.is_global_main_name(ctx, name),
                member: method,
                template: self.templ.cur.is_some(),
                structor: match d.special {
                    Some((SpecialName::Constructor(_), _)) => Some(3),
                    Some((SpecialName::Destructor(_), _)) => Some(4),
                    _ => None,
                },
            };
            match self.fmv_x86_redecl(prev, &attrs, &fnew) {
                crate::fmv_x86::FmvRedecl::Prev(p) => p,
                crate::fmv_x86::FmvRedecl::Invalid => {
                    invalid_redecl = true;
                    None
                }
            }
        } else {
            prev
        };
        // `template<class T> struct X; void X();` (clang's IDNS
        // redeclaration lookup; `kind_conflict`).
        if prev.is_none()
            && !method
            && !friend
            && d.qualifier.is_none()
            && self.templ.cur.is_none()
            && dname.as_ident().is_some()
        {
            invalid_redecl |=
                self.diagnose_template_kind_conflict(name, NewKind::Function, d.name_loc());
        }
        // A primary function template against a namespace, variable,
        // enumerator, typedef-name or concept of the scope, or a
        // block-scope `extern` variable of the namespace (WP-3856).
        if prev.is_none()
            && !invalid_redecl
            && !method
            && !friend
            && d.qualifier.is_none()
            && self.primary_template_head()
            && dname.as_ident().is_some()
        {
            invalid_redecl |=
                self.diagnose_form_kind_conflict(name, NewForm::FunctionTemplate, d.name_loc());
        }
        // A block-scope function declaration against a namespace,
        // enumerator, class or variable template or concept of the
        // innermost enclosing namespace, its target scope (WP-3856).
        if prev.is_none()
            && !invalid_redecl
            && !method
            && !friend
            && d.qualifier.is_none()
            && self.templ.cur.is_none()
            && self.in_local_scope()
            && dname.as_ident().is_some()
        {
            invalid_redecl |=
                self.diagnose_form_kind_conflict(name, NewForm::BlockFunction, d.name_loc());
        }
        let matches_member = prev.is_some_and(|p| {
            self.kind_of(p) == DeclKind::CXXMethod
                && self.ast.decls.get(p).ty().is_some()
                && self.declared_fn_type(p).is_some_and(|pty| self.same_ignoring_exc_spec(pty, ty))
        });
        // An instantiated qualified friend template that matches no
        // template declares nothing visible, without a diagnostic (clang).
        let quiet_friend = deferred_friend
            || deferred_method_friend
            || friend
                && d.qualifier.is_some()
                && !method
                && prev.is_none()
                && new_fn.head.is_some()
                && self.instantiating_friend_template;
        let mut ty = ty;
        if let Some(op) = d.op_name
            && global_new_delete
        {
            let (t, p) = self.act_on_global_new_delete_decl(op, ty);
            ty = t;
            prev_ok = p;
            // A static redeclaration of a global allocation function
            // (clang `MergeFunctionDecl`, ahead of the scope check).
            if let Some(p) = p
                && spec.storage() == FnStorage::Static
                && self.ast.decls.function(p).is_some_and(|x| x.spec.storage() != FnStorage::Static)
            {
                let msg =
                    self.diag(DiagId::sema_static_non_static, d.name_loc()).arg(fname.clone());
                let msg = if self.ast.decls.get(p).has(DeclFlags::IMPLICIT) {
                    msg.with_note(
                        self.diag(DiagId::note_previous_implicit_declaration, d.name_loc()),
                    )
                } else {
                    self.note_prev(msg, p, false)
                };
                self.emit(msg);
                prev_ok = None;
                invalid_redecl = true;
            }
            if let Some(p) = p {
                let pty = self.declared_fn_type(p).unwrap_or(QualType::ERROR);
                if !self.same_type_and_exc(pty, ty)
                    && self.written_exc_spec(ty) == ExcSpec::None
                    && !self.ast.decls.get(p).has(DeclFlags::INVALID)
                {
                    let delete =
                        matches!(op, OverloadedOperator::Delete | OverloadedOperator::ArrayDelete);
                    let replaceable = self.is_replaceable_global_alloc(p, delete);
                    let (t, err) = self.merge_missing_exc_spec(
                        p,
                        pty,
                        ty,
                        (d.name_loc(), &fname, crate::except::missing_exc_spec_fixit_loc(d)),
                        replaceable,
                    );
                    ty = t;
                    if err {
                        prev_ok = None;
                        invalid_redecl = true;
                    }
                }
            }
        } else if invalid_decl || using_conflict {
            // Already diagnosed and invalid; matched against nothing.
        } else if prev.is_some_and(|p| {
            self.ast.decls.get(p).has(DeclFlags::INVALID)
                && self.kind_of(p).payload() == kiln_ast::decl::PayloadClass::Function
        }) {
            // A redeclaration of an invalid declaration is itself invalid,
            // without a diagnostic (clang's `MergeFunctionDecl` gives up on
            // an invalid old declaration); `pick_prev_function` prefers a
            // valid corresponding declaration.
            invalid_redecl = true;
            prev_invalid = true;
        } else if friend
            && d.qualifier.is_some()
            && !quiet_friend
            && !friend_diag_emitted
            && (prev.is_none() || method && !matches_member)
        {
            let msg = self
                .diag(DiagId::sema_friend_def_no_match, d.name_loc())
                .arg(fname.clone())
                .arg(self.qualifier_desc(ctx));
            // A friend template matches by equivalence, not deduction:
            // no candidates are noted (clang).
            let found: Vec<DeclId> = if new_fn.head.is_some() {
                Vec::new()
            } else if self.kind_of(ctx) == DeclKind::CXXRecord {
                self.ast.lookup_local(ctx, dname).iter().collect()
            } else {
                self.lookup_in_dn(ctx, dname, LookupKind::Ordinary).found
            };
            let msg = self.with_friend_candidate_notes(msg, &found, ty);
            self.emit(msg);
            invalid_redecl = true;
        } else if let Some(o) = other_kind_member {
            // clang `MergeFunctionDecl`: the member found is not a function
            // (`template<> X C<int>::x();` for a static data member `x`
            // declares a function, [dcl.ambig.res]/1, [temp.expl.spec]/14).
            let msg = self.diag(DiagId::sema_redefinition_different_kind, d.name_loc());
            let msg = self.note_prev(msg.arg(fname.clone()), o, true);
            self.emit(msg);
            invalid_redecl = true;
        } else if !friend_diag_emitted
            && (method && !in_class && !matches_member && !deferred_method_friend
                || !method && !friend && d.qualifier.is_some() && prev.is_none())
        {
            // [dcl.meaning.general]/2: a qualified declarator-id names a
            // previously declared member of the nominated class or
            // namespace.
            let scope = if method
                && self.clang_compat < 22
                && self.ast.partial_spec_info(self.ast.first(ctx)).is_some()
            {
                // clang 19 prints a partial specialization with its
                // canonical arguments (`'P<type-parameter-0-0, int>'`).
                self.qualifier_desc(ctx)
            } else if method {
                // clang prints a class context as its type (`A<T>`,
                // `N::A<long>::C`).
                self.class_context_str(ctx)
            } else {
                self.qualifier_desc(ctx)
            };
            // clang selects "declaration" or "definition" by whether a
            // body follows.
            let id = if self.templ.fn_def_next {
                DiagId::sema_member_def_no_match
            } else {
                DiagId::sema_member_decl_no_match
            };
            let ret_differs = method && prev.is_some_and(|p| self.differs_in_return(p, ty));
            let msg = if let Some(p) = prev.filter(|_| ret_differs) {
                // The member it corresponds to except in the return type
                // (clang's `MergeFunctionDecl`).
                let m = self
                    .diag(DiagId::sema_member_def_ret_type_mismatch, d.name_loc())
                    .arg(self.member_qualified_name(p));
                self.note_prev(m, p, false)
            } else {
                let m = self.diag(id, d.name_loc()).arg(fname.clone()).arg(scope);
                if method { self.with_class_defined_note(m, ctx) } else { m }
            };
            self.emit(msg);
            invalid_redecl = true;
        } else if let Some(p) = prev
            && in_class
            && self.kind_of(p) == DeclKind::CXXMethod
        {
            // [class.mem.general]/5: a member function is declared once
            // in its class; corresponding declarations that differ only in
            // the return type or in `static` cannot be overloaded
            // ([over.load]/2; clang's `MergeFunctionDecl` order).
            let pty = self.declared_fn_type(p).unwrap_or(QualType::ERROR);
            let same_ret = match (self.ast.types.proto(pty), self.ast.types.proto(ty)) {
                (Some(a), Some(b)) => self.ast.types.same_type(a.ret(), b.ret()),
                _ => true,
            };
            let old_static =
                self.ast.decls.function(p).is_some_and(|f| f.spec.storage() == FnStorage::Static);
            let id = if !same_ret {
                DiagId::sema_ovl_diff_return_type
            } else if old_static != (spec.storage() == FnStorage::Static) {
                DiagId::sema_ovl_static_nonstatic_member
            } else {
                DiagId::sema_member_redeclared
            };
            let msg = self.diag(id, d.name_loc());
            let msg = self.note_prev(msg, p, self.is_previous_member_definition(p));
            self.emit(msg);
            invalid_redecl = true;
        } else if let Some(p) = prev
            && method
            && !friend
            && !in_class
            && !(self.at_explicit_head() && self.templ.explicit_inst.is_some())
            && self.kind_of(p) == fkind
            && let Some((id, sel)) = self.defaulted_member_definition(p)
        {
            // [class.compare.default]/4, [dcl.fct.def.default]/5: an
            // implicit or explicitly defaulted member is not defined
            // again out of its class.
            self.emit(self.diag(id, d.name_loc()).arg(sel));
            invalid_redecl = true;
        } else if let Some(p) = prev {
            let pn = *self.ast.decls.get(p);
            if pn.kind() == fkind {
                // WP-1301: `p` is the implicit declaration of a C library
                // function (clang `LazilyCreateBuiltin`).
                let implicit_lib = self.is_c()
                    && pn.flags().contains(DeclFlags::IMPLICIT)
                    && self.lib_builtin_info(p).is_some();
                let mut pty = self.declared_fn_type(p).unwrap_or(QualType::ERROR);
                // [except.spec]/13: a previous declaration's specification
                // still uninstantiated is needed now (clang resolves the
                // old one in `CheckEquivalentExceptionSpec`). So is that of
                // a friend template of a class template specialization
                // redeclared by a function template ([temp.friend]/1): its
                // operand names the template's own parameters, compared
                // as written ([temp.over.link]/5).
                let friend_template = self.ast.described_template(p).is_some()
                    && pn.misc().friend() != FriendKind::None
                    && !self.is_dependent_friend_fn(p);
                if (!self.in_template() || friend_template)
                    && d.late_noexcept.is_none()
                    && matches!(self.written_exc_spec(pty), ExcSpec::Deferred(_))
                    && self.uninstantiated_exc.contains_key(&self.ast.first(p))
                    && !self.exc_unparsed(p)
                {
                    self.resolve_exception_spec(p, d.name_loc());
                    pty = self.declared_fn_type(p).unwrap_or(QualType::ERROR);
                }
                // So is a defaulted comparison's implicit one, unevaluated
                // from the end of its class ([except.spec]/9, clang
                // `ResolveExceptionSpec` of `EST_Unevaluated`): a
                // redeclaration after the class must match it.
                if !self.in_template()
                    && matches!(self.written_exc_spec(pty), ExcSpec::Deferred(_))
                    && self.special.cmp.default_loc.contains_key(&self.ast.first(p))
                {
                    let _ = self.resolve_cmp_exc(self.ast.first(p), true);
                    pty = self.declared_fn_type(p).unwrap_or(QualType::ERROR);
                }
                // A GNU `noreturn` function type (spec/types.md §5.4) is
                // inherited by a redeclaration and does not take part in
                // matching (clang `MergeFunctionDecl`).
                let nr = |s: &Self, t: QualType| {
                    s.ast.types.proto(t).is_some_and(|p| p.info().noreturn())
                };
                if nr(self, pty) && !nr(self, ty) {
                    ty = self.with_fn_noreturn(ty, true, false).unwrap_or(ty);
                } else if nr(self, ty) && !nr(self, pty) {
                    pty = self.with_fn_noreturn(pty, true, false).unwrap_or(pty);
                }
                // The calling convention likewise, when the redeclaration
                // names none; a different one is an error (WP-808).
                ty = self.merge_cc(ty, pty, p, d.name_loc());
                // A friend whose noexcept-specifier waits for the end of
                // its class (or, instantiated, until needed), or one
                // redeclaring such a friend before its class is complete,
                // matches whatever the other declaration has; the
                // specifications are compared once both are known (clang's
                // `DelayedEquivalentExceptionSpecChecks`), never as a
                // missing specification.
                let delayed = late_exc
                    || matches!(self.written_exc_spec(pty), ExcSpec::Deferred(_))
                        && self.same_ignoring_exc_spec(pty, ty);
                // [except.spec]/5 beyond non-throwing or not: dynamic
                // lists name the same types, and a list is not matched by
                // an unlisted potentially-throwing specification (clang
                // `CheckEquivalentExceptionSpecImpl`; ignored under
                // `-fno-exceptions` before C++17).
                let list_equiv = if !delayed
                    && !self.is_c()
                    && (self.exceptions || self.std >= kiln_lex::Std::Cxx17)
                    && self.same_ignoring_exc_spec(pty, ty)
                {
                    let op_new = d.op_name.is_some_and(|op| {
                        matches!(op, OverloadedOperator::New | OverloadedOperator::ArrayNew)
                    });
                    self.redecl_exc_equiv(
                        self.written_exc_spec(pty),
                        self.written_exc_spec(ty),
                        op_new,
                    )
                } else {
                    crate::except::ExcEquiv::Unknown
                };
                // [except.spec]/5: a redeclaration without a specification.
                let mut missing_err = false;
                if !delayed
                    && (!self.same_type_and_exc(pty, ty)
                        || list_equiv == crate::except::ExcEquiv::Missing)
                    && self.written_exc_spec(ty) == ExcSpec::None
                    && self.same_ignoring_exc_spec(pty, ty)
                    && self.is_c()
                {
                    // C (WP-1311): a GNU `nothrow` is inherited, silently.
                    let pexc = self.written_exc_spec(pty);
                    ty = self.with_exc_spec(ty, pexc);
                } else if !delayed
                    && (!self.same_type_and_exc(pty, ty)
                        || list_equiv == crate::except::ExcEquiv::Missing)
                    && self.written_exc_spec(ty) == ExcSpec::None
                    && self.same_ignoring_exc_spec(pty, ty)
                {
                    let (t, err) = self.merge_missing_exc_spec(
                        p,
                        pty,
                        ty,
                        (d.name_loc(), &fname, crate::except::missing_exc_spec_fixit_loc(d)),
                        false,
                    );
                    ty = t;
                    missing_err = err;
                }
                if delayed {
                    delayed_prev = true;
                }
                let cmp = if delayed {
                    let pexc = self.written_exc_spec(pty);
                    self.with_exc_spec(ty, pexc)
                } else {
                    ty
                };
                // C17 6.2.7p3: without a prototype, the composite type.
                let c_comp = if self.is_c() {
                    self.c_no_proto_composite(p, pty, ty, d.name_loc(), implicit_lib)
                        .or_else(|| self.c_proto_composite(pty, ty))
                        // C has no exception specifications: a GNU
                        // `nothrow` on one declaration only (WP-1311).
                        .or_else(|| self.same_ignoring_exc_spec(pty, ty).then_some(ty))
                } else {
                    None
                };
                let c_compat = c_comp.is_some();
                if let Some(t) = c_comp {
                    ty = t;
                }
                if missing_err {
                    invalid_redecl = true;
                } else if (c_compat || self.same_type_and_exc(pty, cmp))
                    && list_equiv != crate::except::ExcEquiv::Mismatch
                {
                    prev_ok = Some(p);
                    // [dcl.spec.auto.general]/13: the redeclaration has
                    // the deduced return type.
                    ty = self.adopt_deduced_return(p, ty);
                    let pspec = self.ast.decls.function(p).map(|f| f.spec).unwrap_or_default();
                    if spec.storage() == FnStorage::Static
                        && pspec.storage() != FnStorage::Static
                        && !self.c_can_redefine_function(p)
                    {
                        let msg = self
                            .diag(DiagId::sema_static_non_static, d.name_loc())
                            .arg(fname.clone());
                        // WP-1312: clang `getNoteDiagForInvalidRedeclaration`.
                        let def = self.ast.decls.function(p).is_some_and(|f| f.body.is_some());
                        let msg = self.note_prev(msg, p, def);
                        self.emit(msg);
                        // C (clang `MergeFunctionDecl` fails): the
                        // declaration is invalid, so no redefinition error
                        // follows. C++ keeps the old path (follow-up).
                        if self.is_c() {
                            prev_ok = None;
                            invalid_redecl = true;
                        }
                        // clang returns before merging attributes.
                        attr_prev = Some(None);
                    }
                    // [dcl.link]/6: the language linkage is the first
                    // declaration's (clang `err_different_language_linkage`).
                    let def = self.ast.decls.function(p).is_some_and(|f| f.body.is_some());
                    if !method
                        && !friend
                        && self.diagnose_language_linkage_redecl(p, &fname, d.name_loc(), def)
                    {
                        prev_ok = None;
                        invalid_redecl = true;
                    }
                    if pspec.storage() == FnStorage::Static && spec.storage() == FnStorage::None {
                        spec = spec.with_storage(FnStorage::Static).with_storage_inherited(true);
                    }
                    if pspec.is_inline() {
                        spec = spec.with_implicit_inline(true);
                    }
                    // [dcl.constexpr]/1: if any declaration of a function
                    // is `constexpr` or `consteval`, every declaration is
                    // (clang `err_constexpr_redecl_mismatch`).
                    // An invalid previous declaration is not checked.
                    let (ok, nk) = (pspec.constexpr_kind(), spec.constexpr_kind());
                    let (after_def, stash) = self.capturing(|s| {
                        ds.inline.is_some() && s.inline_after_definition(p, &fname, d.name_loc())
                    });
                    if after_def {
                        prev_ok = None;
                        invalid_redecl = true;
                        // clang merges the attributes first (WP-1840), so
                        // the error follows their warnings (WP-1848).
                        attr_prev = Some(Some(p));
                        self.hold_after_def(stash, true);
                    } else if ok != nk
                        && !self.ast.decls.get(p).flags().contains(DeclFlags::INVALID)
                    {
                        let msg = self
                            .diag(DiagId::sema_constexpr_redecl_mismatch, d.name_loc())
                            .arg(nk as u8)
                            .arg(fname.clone())
                            .arg(ok as u8);
                        let msg = self.note_prev(msg, p, false);
                        self.hold_after_def(vec![msg], true);
                        prev_ok = None;
                        invalid_redecl = true;
                        attr_prev = Some(Some(p));
                    }
                } else if self.same_ignoring_exc_spec(pty, ty) {
                    // [except.spec]/5: every declaration of a function with
                    // a non-throwing specification has one, and only those.
                    let msg = self.diag(DiagId::sema_exception_spec_mismatch, d.name_loc());
                    let msg = self.note_prev(msg, p, false);
                    let ne = self.written_exc_spec(ty);
                    self.emit(crate::except::per_instantiation_exc(msg, ne));
                    invalid_redecl = true;
                } else if implicit_lib {
                    // clang `MergeFunctionDecl`: a predefined library
                    // function's implicit declaration is only warned
                    // about; the redeclaration is a new, valid one.
                    let msg = self
                        .diag(DiagId::sema_incompatible_library_redecl, d.name_loc())
                        .arg(fname.clone());
                    let lib = self.lib_builtin_info(p);
                    let msg = match (lib, self.ast.decls.get(p).ty()) {
                        (Some(info), Some(t)) => {
                            let note = self
                                .diag(DiagId::note_previous_builtin_declaration, pn.loc())
                                .arg(info.name)
                                .arg(self.ty_arg(t));
                            msg.with_note(note)
                        }
                        _ => msg,
                    };
                    self.emit(msg);
                    // The new declaration replaces the implicit one in
                    // scope: a later call is no library call (WP-1311).
                    self.builder().unregister_name(p);
                } else {
                    let (same_params, abis_differ) =
                        match (self.ast.types.proto(pty), self.ast.types.proto(ty)) {
                            (Some(a), Some(b)) => {
                                let (a, b) = (*a, *b);
                                let (pa, pb) = (
                                    self.ast.types.params(&a).to_vec(),
                                    self.ast.types.params(&b).to_vec(),
                                );
                                let same = pa.len() == pb.len()
                                    && pa
                                        .iter()
                                        .zip(&pb)
                                        .all(|(x, y)| self.ast.types.same_type(*x, *y))
                                    && a.info().variadic() == b.info().variadic();
                                // Only the Swift parameter ABIs differ: clang
                                // `MergeFunctionDecl`'s conflicting types
                                // (WP-1745).
                                let abis = same
                                    && a.info().param_abis() != b.info().param_abis()
                                    && self.ast.types.same_type(a.ret(), b.ret());
                                (same, abis)
                            }
                            _ => (false, false),
                        };
                    // clang 22 reports two `extern "C"` declarations
                    // differing in return type as conflicting types
                    // (spec/sema.md §1.1; WP-3936: through classes/functions).
                    let both_c = self.clang_compat >= 22
                        && kiln_abi::mangle::is_extern_c(&self.ast, p)
                        && !method
                        && !(friend && d.trailing_requires.is_some())
                        && self.enclosing_linkage_lang(self.context()) == Some(LinkageLang::C);
                    let msg = if same_params && !both_c && !self.is_c() && !abis_differ {
                        invalid_redecl = true;
                        self.diag(DiagId::sema_ovl_diff_return_type, d.name_loc())
                    } else if extern_c_redecl || both_c || self.is_c() || abis_differ {
                        invalid_redecl = true;
                        self.diag(DiagId::sema_conflicting_types, d.name_loc()).arg(fname.clone())
                    } else {
                        self.diag(DiagId::sema_ovl_static_nonstatic_member, d.name_loc())
                    };
                    // clang's `getNoteDiagForInvalidRedeclaration`: the
                    // builtin-type note for a builtin.
                    let def = self.ast.decls.function(p).is_some_and(|f| f.body.is_some());
                    let builtin =
                        self.ast.decls.builtin_id(p).and_then(kiln_ast::decl::builtin::info);
                    let msg = match builtin {
                        Some(info) => {
                            let loc = self.ast.decls.get(p).loc();
                            self.builtin_type_note(msg, &info, loc)
                        }
                        // clang `getNoteDiagForInvalidRedeclaration`.
                        None if self.ast.decls.get(p).has(DeclFlags::IMPLICIT) && self.is_c() => {
                            // The first of an implicit chain (clang's
                            // locally scoped extern-C lookup).
                            let f = self.ast.first(p);
                            let f =
                                if self.ast.decls.get(f).has(DeclFlags::IMPLICIT) { f } else { p };
                            let l = self.ast.decls.get(f).loc();
                            msg.with_note(self.diag(DiagId::note_previous_implicit_declaration, l))
                        }
                        None => self.note_prev(msg, p, def),
                    };
                    self.emit(msg);
                }
            } else {
                let msg = self
                    .diag(DiagId::sema_redefinition_different_kind, d.name_loc())
                    .arg(fname.clone());
                let msg = self.note_prev(msg, p, true);
                self.emit(msg);
                // clang `MergeFunctionDecl`: the function is invalid, so
                // a lookup that also finds the earlier entity denotes that
                // entity (`LookupResult::resolveKind`).
                invalid_redecl = true;
            }
        }
        let params: Vec<ParamInfo> = match d.function_params() {
            Some(p) => p.to_vec(),
            None => self.typedef_fn_params(ty, d.name_loc()),
        };
        let eo = match early_explicit_object {
            Some(r) => r,
            // [class.free]/1: a class-specific allocation or
            // deallocation function is implicitly static.
            None => self.explicit_object_member(
                ds,
                &params,
                method,
                method && spec.storage() == FnStorage::Static,
            ),
        };
        match eo {
            Some(true) => spec = spec.with_explicit_object(true),
            Some(false) => invalid_redecl = true,
            None => {}
        }
        // The entity's own namespace: `int q::f(int, int) {...}` defining
        // `f` of `q`'s inline namespace adds to the default arguments
        // written there (WP-5941).
        let own_ns = self.redecl_inline_ns_ctx(ctx, d.qualifier.is_some(), prev_ok);
        let (defaults, redefined) =
            self.merge_default_args_in(prev_ok, block, &params, !prev_invalid, Some(own_ns));
        if let Some(p) = prev_ok
            && !redefined
            && !friend
            && !block
        {
            self.check_added_default_args(p, ctx, method && !in_class, &params, &defaults);
        }
        // [dcl.fct.default]/4: a friend declaration with a default
        // argument is the only declaration of its function; clang
        // `MergeCXXFunctionDecl` reports any redeclaration of a hidden
        // friend that has one (the friend side is
        // `check_friend_default_args`).
        let mut friend_dflt_redecl = false;
        if let Some(p) = prev_ok
            && self.ast.decls.get(p).misc().friend() == FriendKind::Undeclared
            && self.has_own_default_arg(p)
        {
            let msg = self.diag(DiagId::sema_friend_decl_with_def_arg_redeclared, d.name_loc());
            let msg = self.note_prev(msg, p, false);
            self.emit(msg);
            friend_dflt_redecl = true;
        }
        if let Some(p) = prev_ok {
            self.check_param_nullability(p, &params);
            self.check_array_param_form(p, &params);
            self.check_param_indeterminate(p, &params);
        }
        // clang marks the redeclaration invalid and leaves it out of the
        // redeclaration chain; calls ignore it.
        if redefined || friend_dflt_redecl {
            prev_ok = None;
            invalid_redecl = true;
        }
        // A `noescape` mismatch: the C++ function types differ (clang's
        // `ExtParameterInfo`; spec/sema.md §4.5 "Parameter attributes").
        if let Some(p) = prev_ok
            && self.noescape_conflicts(p, &params)
        {
            let msg = self.diag(DiagId::sema_conflicting_types, d.name_loc()).arg(fname.clone());
            let msg = self.note_prev(msg, p, false);
            self.emit(msg);
            prev_ok = None;
            invalid_redecl = true;
        }
        let decl_ctx = self.redecl_inline_ns_ctx(ctx, d.qualifier.is_some(), prev_ok);
        let mut h = DeclHead::new(decl_ctx, dname, d.name_loc());
        h.lexical = Some(lexical);
        if friend {
            // [namespace.memdef]/3: visible to ordinary lookup only if
            // declared outside the class (before or after).
            // A qualified friend redeclares a declaration that the namespace
            // already has, except one at block scope, which no lookup sees:
            // the friend is then what argument-dependent lookup finds.
            let visible = prev_ok.is_some_and(|p| self.visible_to_ordinary(decl_ctx, dname, p));
            let only_local = || {
                prev_ok.is_some_and(|p| {
                    self.ast.redecls_of(p).all(|r| {
                        self.ast.is_block_scope_extern(r) || self.is_dependent_friend_fn(r)
                    })
                })
            };
            let k = if visible || d.qualifier.is_some() && !quiet_friend && !only_local() {
                FriendKind::Declared
            } else {
                FriendKind::Undeclared
            };
            h.misc = h.misc.with_friend(k);
        }
        self.mark_pattern_next();
        let site = crate::class::VirtualSite {
            class: ctx,
            method,
            in_class,
            friend,
            prev: prev_ok,
            name: dname,
        };
        let virt = self.virtual_decl(ds, d, ty, site, &mut spec);
        // [dcl.spec.auto.general]/12 (clang's `err_auto_fn_virtual`).
        if let Some(vloc) = ds.virtual_
            && in_class
            && self.ast.types.proto(ty).is_some_and(|p| self.contains_undeduced_auto(p.ret()))
        {
            self.error(DiagId::sema_auto_fn_virtual, vloc);
        }
        let f = self.builder().function(h, fkind, ty, spec, prev_ok);
        self.note_written_ns(f, d.qualifier);
        if matches!(d.chunks.first(), Some(Chunk::Function { trailing: None, .. })) {
            self.note_leading_type_locs(f, ds.type_specifier_refs.clone(), &d.returned_type_refs);
        }
        if let Some(p) = attr_prev {
            self.after_def_prev = Some((f, p));
        }
        self.finish_virtual_decl(f, &virt);
        if let Some(Chunk::Function { trailing: Some((t, arrow)), .. }) = d.chunks.first()
            && self.is_instantiation_dependent_type(*t)
        {
            let _ = self.templ.trailing_arrow.insert(f, *arrow);
        }
        // Where a substituted signature's return and parameter types are
        // diagnosed (clang `BuildFunctionType` at the declaration's
        // begin, §5.6).
        // A const-qualified return type is also noted there when the call
        // is assigned to ([expr.assign]/1, `ret_type_loc`).
        if let Some(tl) = ds.type_loc
            && tl != d.name_loc()
            && self.ast.types.proto(ty).is_some_and(|p| {
                self.ast.types.is_dependent(p.ret())
                    || self.ast.types.params(p).iter().any(|&q| self.ast.types.is_dependent(q))
                    || self.returns_const(p.ret())
            })
        {
            self.type_spec_locs.insert(f, tl);
        }
        if d.attrs.iter().chain(&ds.attrs).any(|&a| {
            matches!(
                self.ast.attrs.get(a).kind,
                AttrKind::NOINLINE | AttrKind::ALWAYS_INLINE | AttrKind::FLATTEN
            )
        }) {
            self.inline_fn_begin_locs.insert(f, ds.lead_cxx11.unwrap_or(ds.loc));
        }
        self.check_x86_interrupt_signature(f, ds, d);
        // The return type's innermost `*`/`[` ([`Sema::inner_chunk_locs`]).
        let chunk = Self::inner_chunk_loc(d);
        if chunk.is_valid()
            && self
                .ast
                .types
                .proto(ty)
                .is_some_and(|p| self.is_instantiation_dependent_type(p.ret()))
        {
            self.inner_chunk_locs.insert(f, chunk);
        }
        // A pure virtual function's notes point at its decl-specifiers
        // (clang `getBeginLoc`, §4.11), as does the `->` note on an
        // `operator->` result ([over.ref]) and a C inline function's
        // "use 'static'" note (`Sema::c_suggest_static`).
        if (self
            .ast
            .decls
            .function(f)
            .is_some_and(|x| x.spec.is_pure() || (self.is_c() && x.spec.is_inline()))
            || self.ast.decls.get(f).name().as_operator() == Some(OverloadedOperator::Arrow)
            || (in_class && self.in_unnamed_class()))
            && ds.loc.is_valid()
            && ds.loc != self.ast.decls.get(f).loc()
        {
            let _ = self.ast.decls.cold.begin_loc.insert(f, ds.loc);
        }
        if let Some(l) = Self::placeholder_constraint_loc(ds, d) {
            self.inst.concepts.placeholder_locs.insert(f, (l, Self::placeholder_auto_loc(ds, l)));
        }
        if d.missing_typename {
            self.missing_typename_fns.insert(f);
        }
        if invalid_redecl {
            self.invalidate(f);
        } else if templated_friend || deferred_method_friend {
            // Its row keeps the qualifier for the instantiation
            // (`declare_friend`, spec/ast.md §23).
            self.pending_qualified_friend = Some((f, deferred_friend || deferred_method_friend));
        }
        // Operators and literal operators have no identifier `Symbol`; use
        // `u32::MAX` (guaranteed never interned, `kiln_source::symbol`) as
        // sentinel so `Sema::local_externs` keeps its PCH snapshot schema.
        let local_sym = dname.as_ident().unwrap_or(Symbol::from_index(u32::MAX));
        self.note_local_extern(local_sym, f);
        // Where a constexpr or consteval defaulted assignment or comparison
        // that cannot be one is diagnosed (`check_defaulted_impl`).
        if (method || friend)
            && ds.constexpr.or(ds.consteval).is_some()
            && ds.loc != d.name_loc()
            && self.std < kiln_lex::Std::Cxx26
        {
            self.constexpr_begin_locs.insert(f, ds.loc);
        }
        self.create_params(f, &params, &defaults);
        if let Some(p) = prev_ok {
            self.merge_param_attrs(f, p);
        }
        self.defer_late_noexcept(f, d);
        if delayed_prev && let Some(p) = prev_ok {
            self.delayed_exc_equiv.push((f, p));
        }
        if let Some(p) = pattern_prev {
            self.friend_pattern_prev.insert(f, p);
            // Compared now, or once its replayed specification is known.
            self.delayed_exc_equiv.push((f, p));
            if !late_exc {
                self.check_delayed_exc_equiv(f);
            }
        }
        if d.lit_suffix.is_some() {
            if !self.ast.decls.get(f).flags().contains(DeclFlags::INVALID)
                && !self.check_literal_operator_decl(f)
            {
                self.invalidate(f);
            }
            if !method && !friend && self.in_local_scope() {
                self.push_local_name(dname, f);
            }
        } else if let Some(op) = d.op_name {
            if matches!(
                op,
                OverloadedOperator::New
                    | OverloadedOperator::ArrayNew
                    | OverloadedOperator::Delete
                    | OverloadedOperator::ArrayDelete
            ) {
                // [basic.stc.dynamic.allocation]/1,
                // [basic.stc.dynamic.deallocation]/1-2 (`alloc_decl`).
                if !friend
                    && !self.ast.decls.get(f).flags().contains(DeclFlags::INVALID)
                    && (self.check_new_delete_scope(f, &fname, false)
                        || !self.check_new_delete_signature(f, op, new_fn.head.is_some(), &fname))
                {
                    self.invalidate(f);
                }
            } else if !global_new_delete
                && !dep_member_friend
                && !self.ast.decls.get(f).flags().contains(DeclFlags::INVALID)
                && !self.check_operator_decl(f)
            {
                self.invalidate(f);
            }
            // A block-scope operator declaration: a local class's friend
            // may redeclare it ([class.friend]/11), and unqualified lookup
            // in the block finds it ([basic.scope.block], WP-3927).
            if !method && !friend && self.in_local_scope() {
                self.push_local_operator(op, f);
                self.push_local_name(dname, f);
            }
        } else {
            self.register_local(name, f);
        }
        f
    }

    /// The [over.oper] rules for operator function `f` (spec/sema-overload.md
    /// §6.1, clang `CheckOverloadedOperatorDeclaration`): reports the first
    /// violation and returns false. Allocation and deallocation functions
    /// are checked elsewhere.
    /// Before C++23: a static `operator()`/`operator[]` is an extension
    /// (P1169, P2589), and `operator[]` takes exactly one parameter with no
    /// default argument ([over.sub]/1 before P2128). False when invalid.
    fn check_operator_pre_cxx23(
        &mut self,
        op: OverloadedOperator,
        is_static: bool,
        params: &[DeclId],
        explicit_obj: bool,
        loc: Loc,
        spelled: &str,
    ) -> bool {
        if self.std >= kiln_lex::Std::Cxx23 {
            return true;
        }
        if is_static {
            let m = self.diag(DiagId::sema_operator_overload_static_cxx23, loc).arg(spelled);
            self.emit(m);
        }
        if op != OverloadedOperator::Subscript {
            return true;
        }
        let own = params.len() - usize::from(explicit_obj);
        let defaulted = own == 1 && params.last().is_some_and(|&p| self.param_has_default(p));
        if own == 1 && !defaulted {
            return true;
        }
        let which = match own {
            0 => "0",
            1 => "1",
            _ => "2",
        };
        let m =
            self.diag(DiagId::sema_operator_overload_subscript_params, loc).arg(spelled).arg(which);
        self.emit(m);
        false
    }

    pub(crate) fn check_operator_decl(&mut self, f: DeclId) -> bool {
        use OverloadedOperator as O;
        let Some(op) = self.ast.decls.get(f).name().as_operator() else { return true };
        if matches!(op, O::New | O::ArrayNew | O::Delete | O::ArrayDelete) {
            return true;
        }
        let loc = self.ast.decls.get(f).loc();
        let spelled = format!("operator{}", op.spelling());
        let method = self.kind_of(f) == DeclKind::CXXMethod;
        let is_static = method && self.is_static_method(f);
        let params: Vec<DeclId> = self
            .ast
            .decls
            .function(f)
            .map(|fd| self.ast.lists.iter::<DeclId>(fd.params).collect())
            .unwrap_or_default();
        let ptys: Vec<QualType> =
            params.iter().map(|&p| self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR)).collect();
        if is_static {
            if !matches!(op, O::Call | O::Subscript) {
                let m = self.diag(DiagId::sema_operator_overload_static, loc).arg(spelled);
                self.emit(m);
                return false;
            }
        } else if !method {
            // [over.oper.general]/7: a non-member operator function has a
            // parameter of class or enumeration type (or reference to one).
            let ok = ptys.iter().any(|&t| {
                let t = self.non_reference(t);
                self.ast.types.is_dependent(t)
                    || self.ast.types.as_record(t).is_some()
                    || self.ast.types.as_enum(t).is_some()
                    || self.is_error_type(t)
            });
            if !ok {
                let m =
                    self.diag(DiagId::sema_operator_overload_needs_class_or_enum, loc).arg(spelled);
                self.emit(m);
                return false;
            }
        }
        // [over.oper.general]/10: no default arguments, except for `()`
        // and (C++23) `[]`.
        if !matches!(op, O::Call | O::Subscript)
            && let Some(&p) = params.iter().find(|&&p| self.param_has_default(p))
        {
            let ploc = self.ast.decls.get(p).loc();
            let m = self.diag(DiagId::sema_operator_overload_default_arg, ploc).arg(spelled);
            self.emit(m);
            return false;
        }
        let (unary, binary, member) = operator_uses(op);
        let explicit_obj = self.has_explicit_object(f);
        if !self.check_operator_pre_cxx23(op, is_static, &params, explicit_obj, loc, &spelled) {
            return false;
        }
        let n = params.len() + usize::from(method && !is_static && !explicit_obj);
        if !matches!(op, O::Call | O::Subscript)
            && (n == 1 && !unary || n == 2 && !binary || !(1..=2).contains(&n))
        {
            let which = match (unary, binary) {
                (true, true) => "2",
                (true, false) => "0",
                _ => "1",
            };
            let m = self
                .diag(DiagId::sema_operator_overload_must_be, loc)
                .arg(spelled)
                .arg(which)
                .arg(n.to_string())
                .arg(if n == 1 { "0" } else { "1" });
            self.emit(m);
            return false;
        }
        let variadic = self.ast.decls.function(f).is_some_and(|x| x.spec.is_variadic());
        if op != O::Call && variadic {
            let m = self.diag(DiagId::sema_operator_overload_variadic, loc).arg(spelled);
            self.emit(m);
            return false;
        }
        if member && !method {
            let m = self.diag(DiagId::sema_operator_overload_must_be_member, loc).arg(spelled);
            self.emit(m);
            return false;
        }
        // [over.inc]/1: the parameter of a postfix `++`/`--` is `int`.
        if matches!(op, O::PlusPlus | O::MinusMinus)
            && n == 2
            && let (Some(&p), Some(&t)) = (params.last(), ptys.last())
        {
            let t = self.ast.types.canonical(t);
            if !self.ast.types.is_dependent(t)
                && !self.ast.types.same_unqualified(t, QualType::INT)
                && !self.is_error_type(t)
            {
                let ploc = self.ast.decls.get(p).loc();
                let m = self
                    .diag(DiagId::sema_operator_overload_post_incdec_must_be_int, ploc)
                    .arg(self.ty_arg(ptys[ptys.len() - 1]))
                    .arg(if op == O::PlusPlus { "0" } else { "1" });
                self.emit(m);
                return false;
            }
        }
        true
    }

    /// The parameters of a function declared without a function
    /// declarator (`F f;` with `typedef void F(int)`, or through
    /// `decltype`, [dcl.fct]/13): one unnamed parameter per parameter
    /// type of `ty`, at the declarator's name (clang
    /// `BuildParmVarDeclForTypedef`).
    fn typedef_fn_params(&self, ty: QualType, loc: Loc) -> Vec<ParamInfo> {
        let Some(p) = self.sugared_proto(ty) else { return Vec::new() };
        self.ast
            .types
            .params(&p)
            .iter()
            .map(|&t| ParamInfo {
                name: None,
                ty: t,
                original_ty: None,
                loc,
                attrs: Vec::new(),
                invalid: false,
                default_arg: DefaultArg::None,
                default_loc: Loc::INVALID,
                range: (loc, loc),
                type_loc: loc,
                type_after: Loc::INVALID,
                ref_loc: Loc::INVALID,
                chunk_loc: Loc::INVALID,
                decl: None,
                explicit_object: None,
                array_static: false,
            })
            .collect()
    }

    /// Checks the attributes of parameter-declaration `p` and attaches
    /// those it keeps to its declaration `pd` (clang
    /// `ProcessDeclAttributes` on the `ParmVarDecl`): a function's own
    /// parameter ([`Sema::create_params`]) or one of a function type
    /// inside a declarator (`Sema::nested_param_attrs`).
    pub(crate) fn attach_param_attrs(&mut self, pd: DeclId, p: &ParamInfo) {
        if p.attrs.is_empty() {
            return;
        }
        let mut attrs = p.attrs.clone();
        self.take_annotations(pd, &mut attrs);
        let range = Span::new(p.range.0, p.range.1);
        self.check_param_nonnull_attrs(p.ty, range, &mut attrs);
        // `cleanup` / `internal_linkage` / `returns_twice` on a
        // parameter: ignored with a warning; `tls_model`: an error.
        self.check_cleanup_attrs(pd, &mut attrs);
        self.check_internal_linkage_attrs(pd, &mut attrs);
        self.check_tls_model_attrs(pd, &mut attrs);
        self.check_code_model_attrs(pd, &mut attrs);
        self.check_error_attrs(pd, &mut attrs);
        self.check_triaged_attrs(pd, &mut attrs);
        attrs.retain(|&a| self.keep_param_attr(pd, a));
        self.check_param_pass_object_size(p.ty, p.range.0, &mut attrs);
        self.ast.attrs.mark_checked(&attrs);
        let _ = self.builder().attach_attrs(pd, &attrs);
    }

    /// Whether a parameter keeps attribute `a` ([`Sema::create_params`]):
    /// the subject rules of the attributes valid on other declarations.
    fn keep_param_attr(&mut self, pd: DeclId, a: AttrId) -> bool {
        let node = *self.ast.attrs.get(a);
        if node.kind.is_class_b() {
            return self.check_class_b_attr(pd, DeclKind::ParmVar, a, node);
        }
        // GCC ignores `nocommon` on a parameter (WP-1675).
        if node.kind == AttrKind::NOCOMMON {
            return false;
        }
        if node.kind == AttrKind::NONSTRING {
            return self.nonstring_subject(pd, DeclKind::ParmVar);
        }
        if node.kind == AttrKind::WEAK_IMPORT {
            // A parameter is a definition (WP-1745).
            return self.check_weak_import(pd, node);
        }
        if node.kind == AttrKind::REQUIRE_CONSTANT_INIT {
            // Not a global variable (WP-954).
            return self.check_require_constant_init_attr(pd, DeclKind::ParmVar, node);
        }
        if node.kind != AttrKind::RETURNS_TWICE {
            return true;
        }
        let shown = format!("'{}'", self.attr_shown(&node, "returns_twice"));
        let msg = self.diag(DiagId::sema_attribute_wrong_decl_type, node.loc);
        self.emit(msg.arg(shown).arg("functions"));
        false
    }

    /// Creates the parameter declarations of function `f` from the
    /// declarator's `params` (adopting those created at their point of
    /// declaration, [`Sema::act_on_prototype_param`]), with the merged `defaults`
    /// ([`Sema::merge_default_args`]), and attaches them.
    pub(crate) fn create_params(
        &mut self,
        f: DeclId,
        params: &[ParamInfo],
        defaults: &[MergedDefault],
    ) {
        let mut ids = Vec::with_capacity(params.len());
        let mut seen: Vec<Symbol> = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let pname = match p.name {
                Some((n, loc)) => {
                    if seen.contains(&n) {
                        let msg =
                            self.diag(DiagId::sema_param_redefinition, loc).arg(sym_str(self, n));
                        self.emit(msg);
                    }
                    seen.push(n);
                    DeclName::ident(n)
                }
                None => DeclName::EMPTY,
            };
            let idx = u16::try_from(i).unwrap_or(u16::MAX);
            // A function parameter pack ([temp.variadic]/3) has a pack
            // expansion type.
            let pack = matches!(self.ast.types.view(p.ty.ty()), TypeView::PackExpansion { .. });
            let mut flags = if pack { kiln_ast::decl::ParamData::PACK } else { 0 };
            if p.explicit_object.is_some() {
                flags |= kiln_ast::decl::ParamData::EXPLICIT_OBJECT;
            }
            let pd = match p.decl.filter(|d| self.unowned_params.remove(d)) {
                Some(pd) => {
                    // [basic.scope.param]: the parameter named in the rest
                    // of the declarator is the function's.
                    self.ast.decls.set_param_owner(pd, f);
                    self.ast.decls.set_ty(pd, p.ty);
                    pd
                }
                None => self.builder().param(f, pname, p.loc, p.ty, idx, flags),
            };
            if let Some(o) = p.original_ty {
                self.ast.decls.set_param_original_ty(pd, o);
            }
            self.ast.decls.set_param_static_array(pd, p.array_static);
            if p.range.0.is_valid() {
                if p.range.0 != p.loc {
                    let _ = self.ast.decls.cold.begin_loc.insert(pd, p.range.0);
                    if p.type_loc.is_valid()
                        && p.type_loc != p.loc
                        && self.is_instantiation_dependent_type(p.ty)
                    {
                        self.type_spec_locs.insert(pd, p.type_loc);
                    }
                }
                if self.is_instantiation_dependent_type(p.ty) {
                    self.note_decl_type_span(pd, p.range.0, p.range.0, p.range.0, p.type_after);
                }
            }
            // A block-scope function's, where the local-friend notes
            // point (`check_local_friend`).
            if p.type_loc.is_valid()
                && p.type_loc != p.range.0
                && self.kind_of(f) == DeclKind::Function
                && self.in_local_scope()
            {
                self.type_spec_locs.insert(pd, p.type_loc);
            }
            if p.ref_loc.is_valid() && self.is_instantiation_dependent_type(p.ty) {
                self.ref_locs.insert(pd, p.ref_loc);
            }
            if p.chunk_loc.is_valid() && self.is_instantiation_dependent_type(p.ty) {
                self.inner_chunk_locs.insert(pd, p.chunk_loc);
            }
            if p.invalid {
                self.invalidate(pd);
            }
            // A substituted parameter already carries its pattern's
            // attributes, checked there (`Substituter::param_attrs`).
            if !self.ast.decls.get(pd).has(DeclFlags::HAS_ATTRS) {
                self.attach_param_attrs(pd, p);
            }
            match p.default_arg {
                // Replayed in the complete-class context through
                // `act_on_param_default_arg` (spec/sema-class.md §2.7).
                DefaultArg::Unparsed(_, at) => {
                    self.ast.decls.mark_default_arg_pending(pd);
                    self.unparsed_default_args.insert(pd, at);
                }
                // A default parsed in place was converted by
                // `act_on_param_default_init`, under the FP pragma state
                // now in effect (WP-1919); `defaults` also holds the
                // inherited ones ([dcl.fct.default]/4, whose state
                // `Ast::default_arg_fp` finds on the earlier declaration).
                DefaultArg::None | DefaultArg::Parsed(_) => {
                    if matches!(p.default_arg, DefaultArg::Parsed(_)) {
                        self.note_init_fp(pd);
                    }
                    match defaults[i] {
                        MergedDefault::None => {}
                        MergedDefault::Parsed(e) => {
                            let _ = self.ast.decls.set_default_arg(pd, e);
                        }
                        MergedDefault::Deferred(pattern, param) => {
                            self.ast.decls.mark_default_arg_pending(pd);
                            self.inst.lazy_defaults.insert(pd, (pattern, param));
                        }
                    }
                }
            }
            ids.push(pd);
        }
        let _ = self.builder().set_params(f, &ids);
    }

    /// The default arguments of a function declaration's parameters
    /// after merging with the previous declaration `prev` in the same
    /// scope ([dcl.fct.default]/4): a default given again is an error
    /// ("redefinition of default argument"; the redeclaration is then
    /// invalid, the second result), one given earlier is inherited.
    /// Declarations in different scopes (a block-scope redeclaration of
    /// a namespace-scope function, or of one declared in another block of
    /// the same function) have distinct sets. Then, with
    /// `trailing`, every parameter after one with a default argument
    /// needs one (clang checks no redeclaration of an invalid function:
    /// `void f(int, int = (int)"s"); void f(int = 1, int);` reports only
    /// the cast).
    pub(crate) fn merge_default_args(
        &mut self,
        prev: Option<DeclId>,
        block: bool,
        params: &[ParamInfo],
        trailing: bool,
    ) -> (Vec<MergedDefault>, bool) {
        self.merge_default_args_in(prev, block, params, trailing, None)
    }

    /// [`Sema::merge_default_args`] of a declaration whose target scope
    /// is `target`: a previous namespace-scope declaration counts only
    /// in that namespace (an `extern "C"` function redeclared in another
    /// namespace has its own defaults, [dcl.fct.default]/4).
    pub(crate) fn merge_default_args_in(
        &mut self,
        prev: Option<DeclId>,
        block: bool,
        params: &[ParamInfo],
        trailing: bool,
        target: Option<DeclId>,
    ) -> (Vec<MergedDefault>, bool) {
        let mut out: Vec<_> = params
            .iter()
            .map(|p| match p.default_arg {
                DefaultArg::Parsed(e) => MergedDefault::Parsed(e),
                DefaultArg::None | DefaultArg::Unparsed(..) => MergedDefault::None,
            })
            .collect();
        let mut redefined = false;
        let old = prev.and_then(|p| {
            if block {
                return self.redecl_in_block(p);
            }
            self.ast.redecls_of(p).find(|&r| {
                !self.lexically_local(r)
                    && target.is_none_or(|t| {
                        let home = |c: DeclId| self.ast.primary_context(self.ast.redecl_context(c));
                        let t = home(t);
                        !matches!(self.kind_of(t), DeclKind::Namespace | DeclKind::TranslationUnit)
                            || self.ast.decls.get(r).ctx().is_some_and(|c| home(c) == t)
                    })
            })
        });
        if let Some(o) = old {
            let olds: Vec<DeclId> = self
                .ast
                .decls
                .function(o)
                .map(|x| self.ast.lists.iter::<DeclId>(x.params).collect())
                .unwrap_or_default();
            for (i, p) in params.iter().enumerate() {
                let Some(&op) = olds.get(i) else { break };
                let inherited =
                    if let Some(e) = self.ast.decls.param(op).and_then(|x| x.default_arg) {
                        MergedDefault::Parsed(e)
                    } else if let Some(&(pattern, param)) = self.inst.lazy_defaults.get(&op) {
                        MergedDefault::Deferred(pattern, param)
                    } else {
                        continue;
                    };
                if p.default_arg == DefaultArg::None {
                    out[i] = inherited;
                } else {
                    // The note names the declaration that wrote it.
                    let origin = match inherited {
                        MergedDefault::Parsed(e) => self
                            .ast
                            .redecls_of(o)
                            .filter_map(|r| {
                                let f = self.ast.decls.function(r)?;
                                let rp = self.ast.lists.at::<DeclId>(f.params, i)?;
                                (self.ast.decls.param(rp)?.default_arg == Some(e)).then_some(rp)
                            })
                            .last()
                            .unwrap_or(op),
                        MergedDefault::Deferred(_, param) => param,
                        MergedDefault::None => unreachable!("the inherited default is present"),
                    };
                    let note = self
                        .diag(DiagId::note_previous_definition, self.ast.decls.get(origin).loc());
                    let msg = self.diag(DiagId::sema_default_arg_redefinition, p.loc);
                    self.emit(msg.with_note(note));
                    redefined = true;
                }
            }
        }
        // clang skips the trailing check once a parameter is invalid
        // (`void f(int = 1, u8, int);` with undeclared `u8` reports only
        // the unknown type name).
        if let Some(first) = out.iter().position(|d| d.exists())
            && trailing
            && !params.iter().any(|p| p.invalid)
        {
            for (i, p) in params.iter().enumerate().skip(first + 1) {
                // A function parameter pack needs none ([dcl.fct.default]/4).
                if out[i].exists()
                    || p.default_arg != DefaultArg::None
                    || p.invalid
                    || self.ast.types.kind(p.ty.ty()) == kiln_ast::types::TypeKind::PackExpansion
                {
                    continue;
                }
                let msg = match p.name {
                    Some((n, _)) => self
                        .diag(DiagId::sema_missing_default_arg, p.loc)
                        .arg(self.ast.symbols().as_str(n).to_string()),
                    None => self.diag(DiagId::sema_missing_default_arg_unnamed, p.loc),
                };
                self.emit(msg);
            }
        }
        (out, redefined)
    }

    /// [dcl.fct.default]/4, /6: a redeclaration of `prev` (in scope
    /// `ctx`; `out_of_line` for a member declared outside its class) that
    /// adds a default argument (`defaults`: after merging) is ill-formed
    /// for a function template, for a member of a templated class
    /// declared outside the class, and when it makes a constructor a
    /// default, copy or move constructor.
    pub(crate) fn check_added_default_args(
        &mut self,
        prev: DeclId,
        ctx: DeclId,
        out_of_line: bool,
        params: &[ParamInfo],
        defaults: &[MergedDefault],
    ) {
        let Some(first) = params.iter().position(|p| p.default_arg != DefaultArg::None) else {
            return;
        };
        let olds: Vec<DeclId> = self
            .ast
            .decls
            .function(prev)
            .map(|x| self.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        let had = |s: &Self, i: usize| olds.get(i).is_some_and(|&p| s.param_has_default(p));
        let Some(i) = (first..params.len())
            .find(|&i| params[i].default_arg != DefaultArg::None && !had(self, i))
        else {
            return;
        };
        let at = match params[i].default_arg {
            DefaultArg::Unparsed(l, _) => l,
            _ if params[i].default_loc.is_valid() => params[i].default_loc,
            _ => params[i].loc,
        };
        if self.ast.described_template(prev).is_some() {
            let note = self
                .diag(DiagId::note_template_prev_declaration, self.ast.decls.get(prev).loc())
                .arg(0u8);
            let msg = self.diag(DiagId::sema_default_arg_added_template, at).with_note(note);
            self.emit(msg);
            return;
        }
        if out_of_line && self.in_templated_class(Some(ctx)) {
            self.error(DiagId::sema_default_arg_added_member_of_template, at);
            return;
        }
        if self.kind_of(prev) != DeclKind::CXXConstructor {
            return;
        }
        // The number of leading parameters without a default argument,
        // before and after this declaration.
        let required =
            |has: &dyn Fn(usize) -> bool| (0..params.len()).take_while(|&k| !has(k)).count();
        let after = required(&|k| defaults.get(k).is_some_and(|d| d.exists()));
        let before = required(&|k| had(self, k));
        let kind = match after {
            0 if before > 0 => 0u8,
            1 if before > 1 => {
                let t = params[0].ty;
                let cls = self.ast.types.pointee(t).and_then(|x| self.ast.types.as_record(x));
                let own = cls.is_some_and(|c| self.ast.first(c) == self.ast.first(ctx));
                match self.ast.types.canonical_kind(t) {
                    kiln_ast::types::TypeKind::LValueRef if own => 1,
                    kiln_ast::types::TypeKind::RValueRef if own => 2,
                    _ => return,
                }
            }
            _ => return,
        };
        let note = self.diag(DiagId::note_previous_declaration, self.ast.decls.get(prev).loc());
        let msg =
            self.diag(DiagId::sema_default_arg_makes_ctor_special, at).arg(kind).with_note(note);
        self.emit(msg);
    }

    /// The latest declaration of the entity of `p` in the innermost open
    /// block. The block is the scope, not the declaration context: every
    /// block of a function has the function as its context. An
    /// instantiated body opens the same scopes as a parsed one.
    fn redecl_in_block(&self, p: DeclId) -> Option<DeclId> {
        let block = self.scopes.iter().rev().find(|s| s.is_local())?;
        let entity = self.ast.first(p);
        let named = block.locals.iter().rev().map(|&(_, d, _)| d);
        // Operators and literal operators.
        let other = block.local_names.iter().rev().map(|&(_, d)| d);
        named.chain(other).find(|&d| self.ast.first(d) == entity)
    }

    /// True if `d` was declared inside a function body.
    fn lexically_local(&self, d: DeclId) -> bool {
        let mut c = self.ast.decls.lexical_ctx(d);
        while let Some(x) = c {
            if self.ast.decls.get(x).kind() == DeclKind::Function {
                return true;
            }
            c = self.ast.decls.get(x).ctx();
        }
        false
    }

    /// The decl-specifiers of a non-static data member: `mutable`
    /// ([dcl.stc]/9) gives `FieldData::MUTABLE`; the others are errors.
    /// The second value says the field is invalid (clang
    /// `CheckFieldDecl`: a `mutable` reference or const member).
    fn field_spec_flags(&mut self, ds: &DeclSpec, ty: QualType) -> (u32, bool) {
        let mut flags = 0;
        let mut invalid = false;
        if let Some((s, loc)) = ds.storage {
            match s {
                StorageSpec::Mutable => {
                    // [dcl.stc]/9: not on a const object or a reference.
                    if self.ast.types.is_reference(ty) {
                        self.error(DiagId::sema_mutable_reference, loc);
                        invalid = true;
                    } else if self.ast.types.effective_quals(ty).is_const() {
                        self.error(DiagId::sema_mutable_const, loc);
                        invalid = true;
                    } else {
                        flags |= FieldData::MUTABLE;
                    }
                }
                StorageSpec::Extern
                | StorageSpec::Register
                | StorageSpec::Static
                | StorageSpec::Auto => {
                    self.error(DiagId::sema_storage_class_for_member, loc);
                }
                StorageSpec::Typedef => {
                    self.error(DiagId::sema_invalid_storage_class_in_func_decl, loc);
                }
            }
        }
        if let Some(loc) = ds.constexpr.or(ds.consteval) {
            self.error(DiagId::sema_constexpr_nonstatic_member, loc);
        }
        if let Some(loc) = ds.consteval {
            self.error(DiagId::sema_consteval_wrong_decl_kind, loc);
        }
        (flags, invalid)
    }

    #[allow(clippy::too_many_lines, reason = "one declaration's semantic checks in clang's order")]
    fn act_on_field(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        invalid: bool,
    ) -> DeclId {
        let ctx = self.ctx;
        let name = d.name.map(|n| n.0);
        let nm = name.map(|n| sym_str(self, n));
        let (mut flags, spec_invalid) = self.field_spec_flags(ds, ty);
        let mut field_invalid = spec_invalid;
        if let Some(style) = d.init_style {
            // A default member initializer ([class.mem.general]/11),
            // replayed after the class is complete.
            flags |= (style as u32) << 2 | FieldData::HAS_DEFAULT_INIT;
            if let Some(c) = self.classes.last_mut()
                && c.record == ctx
            {
                c.bits = c.bits.with(DefinitionBits::HAS_IN_CLASS_INIT);
                c.pending_nsdmi += 1;
            }
        }
        // [basic.scope.scope]/5 (P2169): a non-static data member `_` is
        // name-independent and conflicts with no earlier declaration of
        // the class (/6: a member function or a static data member `_`
        // too; clang 22 still reports those as duplicates). A member of
        // an anonymous union is not: the bit is cleared when the union
        // turns out anonymous (`act_on_anonymous_record`).
        let independent = name.is_some_and(|n| self.is_placeholder_name(n));
        // A class or enumeration of the same name is hidden, not
        // redeclared ([basic.scope.hiding]/2; clang `CheckFieldDecl`):
        // `struct generic_request {...} generic_request;`.
        if let Some(n) = name
            && let Some(&prev) = self.lookup_in(ctx, n, LookupKind::Ordinary).decls.first()
            && !is_tag_kind(self.kind_of(prev))
            && !self.found_through_using_shadow(DeclName::ident(n), prev)
        {
            if independent {
                self.diagnose_placeholder_redecl(d.name_loc());
            } else {
                let note =
                    self.diag(DiagId::note_previous_declaration, self.ast.decls.get(prev).loc());
                let msg =
                    self.diag(DiagId::sema_duplicate_member, d.name_loc()).arg(sym_str(self, n));
                self.emit(msg.with_note(note));
                field_invalid = true;
            }
        }
        // [dcl.spec.auto.general]/5: a placeholder is not allowed in a
        // non-static data member (clang's `err_auto_not_allowed`).
        let invalid = invalid || {
            let kw = self.placeholder_keyword(ty);
            if let Some(kw) = kw {
                use crate::templ::ctad_site::site;
                let s = match self.ast.decls.record(ctx).map_or(TagKind::Struct, |r| r.tag) {
                    TagKind::Struct => site::STRUCT_MEMBER,
                    TagKind::Union => site::UNION_MEMBER,
                    TagKind::Class => site::CLASS_MEMBER,
                };
                let msg = self
                    .diag(DiagId::sema_auto_not_allowed, ds.type_loc.unwrap_or(ds.loc))
                    .arg(kw as u8)
                    .arg(s);
                // Once per declarator of a group (as clang).
                self.emit(msg.allow_duplicate());
            }
            kw.is_some()
        };
        // clang `CheckFieldDecl`'s `RequireCompleteType`: a field of a
        // class template specialization whose instantiation fails is
        // invalid, quietly (and so is its class, §4.3 of
        // sema-templates.md).
        let failed_spec = !invalid
            && !self.ast.types.is_reference(ty)
            && self.instantiation_fails(self.bounded_array_element(ty), d.name_loc());
        let invalid = invalid || failed_spec;
        let ty = if failed_spec || (invalid && self.placeholder_keyword(ty).is_some()) {
            QualType::ERROR
        } else if !invalid && self.ast.types.is_sizeless(ty) {
            let msg = self.diag(DiagId::sema_field_sizeless, d.name_loc()).arg(self.ty_arg(ty));
            self.emit(msg);
            QualType::ERROR
        } else if !invalid
            && (self.ast.types.addr_space(ty) != kiln_ast::types::AddrSpace::DEFAULT
                || self.ast.types.is_dependent_addr_space(ty))
        {
            // clang `CheckFieldDecl` (WP-1803), a dependent space too
            // (WP-1811).
            self.error(DiagId::sema_address_space_field, d.name_loc());
            QualType::ERROR
        } else if !invalid
            && !self.ast.types.is_reference(ty)
            && !self.require_complete(self.field_complete_type(ty), d.name_loc())
        {
            // clang checks (and names) the element type of a bounded array
            // (and of a flexible array member, §5.8).
            let elem = self.field_complete_type(ty);
            let msg = self.diag(DiagId::sema_field_incomplete, d.name_loc()).arg(self.ty_arg(elem));
            self.emit(self.incomplete_note(msg, elem));
            // The class becomes invalid: later uses that need it complete
            // before its `}` are quiet (clang `CheckFieldDecl`).
            if let Some(&c) = self.defining.last() {
                let _ = self.invalid_defining.insert(c);
            }
            // clang marks the field invalid: initialization never
            // descends into it (a field of the class's own type would
            // recurse forever).
            QualType::ERROR
        } else if !invalid
            && (self.require_non_abstract(d.name_loc(), ty, crate::class::AbstractUse::Field)
                || self.union_reference_member(ctx, ty, nm.as_deref(), d.name_loc())
                || (self.is_union(ctx)
                    && self.cxx03_nontrivial_member(ty, nm.as_deref(), d.name_loc(), true)))
        {
            QualType::ERROR
        } else {
            ty
        };
        let width = d.bit_width.and_then(|w| self.bit_width(w, ty, nm.as_deref(), d.name_loc()));
        // clang `CheckFieldDecl`: a width that fails `VerifyBitField`
        // (every such path has diagnosed) leaves the field invalid.
        field_invalid |= d.bit_width.is_some() && width.is_none();
        field_invalid |= invalid || failed_spec || self.is_error_type(ty);
        // [class.bit]/1 (CWG2229): an unnamed bit-field is not
        // cv-qualified (clang `err_anon_bitfield_qualifiers`, at the
        // field's location; the field is invalid). C allows it (clang
        // checks C++ only; WP-1286).
        if !field_invalid
            && !self.is_c()
            && name.is_none()
            && d.bit_width.is_some()
            && self.ast.types.canonical(ty).quals().bits() != 0
        {
            self.error(DiagId::sema_anon_bitfield_qualifiers, d.name_loc());
            field_invalid = true;
        }
        if d.init_style.is_some() {
            self.check_union_default_inits(ctx, d.name_loc());
        }
        let h = DeclHead::new(ctx, name.map_or(DeclName::EMPTY, DeclName::ident), d.name_loc())
            .misc(DeclMisc::new().with_name_independent(independent));
        let f = self.builder().field(h, ty, width, flags);
        if let Some(n) = name {
            self.check_shadow_inherited_fields(d.name_loc(), n, ctx, true);
        }
        if field_invalid {
            // [class.mem]: an invalid field makes its class invalid
            // (clang `ActOnFields`; spec/sema-class.md §2.3).
            self.invalidate(f);
            self.invalidate_defining(ctx);
        }
        // The decl-specifiers' start (clang's `FieldDecl::getBeginLoc`;
        // the Oven's `__builtin_bit_cast` notes point there).
        if ds.loc.is_valid() && ds.loc != d.name_loc() {
            let _ = self.ast.decls.cold.begin_loc.insert(f, ds.loc);
        }
        if self.is_instantiation_dependent_type(ty) {
            self.note_decl_type_span(f, ds.loc, ds.after, d.loc, d.after);
            self.note_type_spec_loc(f, ds, d.name_loc());
            self.note_ref_loc(f, d, ty);
        }
        if let Some(l) = Self::placeholder_constraint_loc(ds, d) {
            self.inst.concepts.placeholder_locs.insert(f, (l, Self::placeholder_auto_loc(ds, l)));
        }
        if d.init_style.is_some() {
            self.special.nsdmi.insert(f);
        }
        f
    }

    /// [class.union.general]/2: a union has no non-static data member of
    /// reference type (clang `err_union_member_of_reference_type`, at the
    /// name; the field is invalid). True when diagnosed.
    fn union_reference_member(
        &mut self,
        ctx: DeclId,
        ty: QualType,
        name: Option<&str>,
        loc: Loc,
    ) -> bool {
        if !self.ast.types.is_reference(ty)
            || !self.ast.decls.record(ctx).is_some_and(|r| r.tag == TagKind::Union)
        {
            return false;
        }
        let msg = self
            .diag(DiagId::sema_union_member_reference, loc)
            .arg(name.unwrap_or_default().to_owned())
            .arg(self.ty_arg(ty));
        self.emit(msg);
        true
    }

    /// C++03 [class.union]/1: a member of a union, or of an anonymous
    /// struct, may not be of (an array of) a class with a non-trivial
    /// default constructor, copy constructor, copy assignment operator
    /// or destructor (clang `CheckNontrivialField`, at the name, naming
    /// the first of those, copy constructor first). C++11 lifted this
    /// (unrestricted unions; clang only has a C++98-compat warning,
    /// off by default). True when diagnosed.
    pub(crate) fn cxx03_nontrivial_member(
        &mut self,
        ty: QualType,
        name: Option<&str>,
        loc: Loc,
        union: bool,
    ) -> bool {
        if self.std >= kiln_lex::Std::Cxx11 || ty == QualType::ERROR {
            return false;
        }
        let elem = self.base_element(ty);
        if self.is_dependent_type(elem) {
            return false;
        }
        let Some(r) = self.ast.types.as_record(elem) else {
            return false;
        };
        if self.ast.definition(r).is_none() {
            return false;
        }
        let k = if !self.has_trivial(r, SpecialKind::CopyCtor) {
            SpecialKind::CopyCtor
        } else if !(self.has_special(r, SpecialKind::DefaultCtor)
            && self.has_trivial(r, SpecialKind::DefaultCtor))
        {
            SpecialKind::DefaultCtor
        } else if !self.has_trivial(r, SpecialKind::CopyAssign) {
            SpecialKind::CopyAssign
        } else if !self.has_trivial(r, SpecialKind::Dtor) {
            SpecialKind::Dtor
        } else {
            return false;
        };
        let msg = self
            .diag(DiagId::sema_illegal_union_or_anon_struct_member, loc)
            .arg(u8::from(union))
            .arg(name.unwrap_or_default().to_owned())
            .arg(k as u8);
        self.emit(msg);
        true
    }

    /// A member declarator with a bit-field width that declared no
    /// field ([class.bit]/3, clang `ActOnCXXMemberDeclarator`): a static
    /// data member, a typedef or a function, each diagnosed at its name
    /// with the width's range. The width is dropped.
    fn non_field_bit_width(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        name: Symbol,
        loc: Loc,
        w: ExprId,
    ) {
        let n = sym_str(self, name);
        let msg = if ds.is_typedef() {
            self.diag(DiagId::sema_typedef_not_bitfield, loc).arg(n)
        } else if self.ast.types.is_function(ty) {
            self.diag(DiagId::sema_bitfield_non_integral, loc).arg(n).arg(self.ty_arg(ty))
        } else {
            self.diag(DiagId::sema_static_not_bitfield, loc).arg(n)
        };
        let msg = msg.range(self.expr_range(w));
        self.emit(msg);
    }

    /// Checks a bit-field width ([class.bit]/1): an integral constant
    /// expression, wrapped in a `ConstantExpr` (clang `VerifyBitField`).
    /// Diagnostics point at the field's location `loc`, as clang's do,
    /// with the width's range where clang gives one (non-integral field
    /// type, zero width), or at the width for a non-integral width.
    fn bit_width(
        &mut self,
        w: ExprId,
        ty: QualType,
        name: Option<&str>,
        loc: Loc,
    ) -> Option<ExprId> {
        if self.is_err_expr(w) {
            return None;
        }
        // [temp.variadic]/12 (clang's `UPPC_BitFieldWidth`, at the width).
        let at = self.begin_loc(w);
        if self.diagnose_unexpanded_operand_written(
            crate::templ::pack::PackOperand::Expr(w),
            "bit-field size",
            at,
        ) {
            return None;
        }
        let t = &self.ast.types;
        if !(self.is_dependent_type(ty)
            || t.is_integral(ty)
            || t.as_enum(ty).is_some()
            || self.is_error_type(ty))
        {
            let msg = match name {
                Some(n) => {
                    self.diag(DiagId::sema_bitfield_non_integral, loc).arg(n).arg(self.ty_arg(ty))
                }
                None => {
                    self.diag(DiagId::sema_anon_bitfield_non_integral, loc).arg(self.ty_arg(ty))
                }
            };
            let msg = msg.range(self.expr_range(w));
            self.emit(msg);
            return None;
        }
        if self.expr_is_value_dependent(w) || self.is_dependent_type(ty) {
            return Some(w);
        }
        // clang `VerifyIntegerConstantExpression`: the width has integral
        // or unscoped enumeration type (a class type converts contextually).
        let w = self.convert_ice_class(w)?;
        let wt = self.ast.exprs.get(w).ty();
        let t = &self.ast.types;
        if !(t.is_integral(wt)
            || t.as_enum(wt).is_some_and(|en| !self.is_scoped_enum(en))
            || self.is_error_type(wt))
        {
            let msg = self
                .diag(DiagId::sema_ice_not_integral, self.begin_loc(w))
                .arg(self.ty_arg(wt))
                .range(self.expr_range(w));
            self.emit(msg);
            return None;
        }
        let c = conv::decay(self, w);
        let errors = self.diags.error_count();
        let c = self.act_on_ice_full_expr(c);
        if self.diags.error_count() > errors {
            // A member named without an object (clang returns an
            // invalid expression and drops the width).
            return None;
        }
        let v = match self.eval_int(c, EvalContext::new(EvalKind::Other, self.begin_loc(w))) {
            Ok(v) => v,
            // clang `VerifyBitField`: `AllowFold`.
            Err(f) => self.fold_not_ice(c, f, self.begin_loc(w))?,
        };
        if v < 0 {
            let msg = match name {
                Some(n) => {
                    self.diag(DiagId::sema_bitfield_negative_width, loc).arg(n).arg(v.to_string())
                }
                None => {
                    self.diag(DiagId::sema_anon_bitfield_negative_width, loc).arg(v.to_string())
                }
            };
            self.emit(msg);
            return None;
        }
        if v == 0
            && let Some(n) = name
        {
            let msg =
                self.diag(DiagId::sema_bitfield_zero_width, loc).arg(n).range(self.expr_range(w));
            self.emit(msg);
            return None;
        }
        if self.ms_bitfield_too_wide(ty, v, name, loc) {
            return None;
        }
        if let Some((bits, _)) = constfold::int_info(&self.ast, ty) {
            // clang warns for every integral type but `bool`.
            if v > i128::from(bits)
                && self.ast.types.builtin(ty) != Some(BuiltinType::Bool)
                && let Some(n) = name
            {
                let msg = self
                    .diag(DiagId::sema_bitfield_width_exceeds, loc)
                    .arg(n)
                    .arg(v.to_string())
                    .arg(bits.to_string())
                    .arg(if bits == 1 { "" } else { "s" });
                self.emit(msg);
            }
        }
        let cv = self.int_const(QualType::INT, v);
        Some(self.builder().constant_expr(c, Some(cv)))
    }

    /// clang `err_typecheck_sclass_fscope`: `register` (without a GNU
    /// `asm` register) on an unqualified variable outside a function (a
    /// member is a field, a static member cannot be `register`); the
    /// variable is invalid.
    pub(crate) fn register_at_file_scope(&self, ds: &DeclSpec, d: &Declarator) -> bool {
        matches!(ds.storage, Some((StorageSpec::Register | StorageSpec::Auto, _)))
            && d.asm_label.is_none()
            && d.qualifier.is_none()
            && !self.in_local_scope()
    }

    /// The variable's storage class makes it invalid: `register` at file
    /// scope ([`Sema::register_at_file_scope`]) or `mutable` on anything
    /// but a non-static data member ([dcl.stc]/9, clang
    /// `err_mutable_nonmember`, which `var_spec` reports).
    pub(crate) fn storage_invalidates_var(&self, ds: &DeclSpec, d: &Declarator) -> bool {
        matches!(ds.storage, Some((StorageSpec::Mutable, _))) || self.register_at_file_scope(ds, d)
    }

    pub(crate) fn var_spec(&mut self, ds: &DeclSpec, d: &Declarator) -> VarSpec {
        let mut spec = VarSpec::new();
        if let Some(style) = d.init_style {
            spec = spec.with_init_style(style);
        }
        match ds.storage {
            Some((StorageSpec::Static, _)) => spec = spec.with_storage(VarStorage::Static),
            Some((StorageSpec::Extern, _)) => spec = spec.with_storage(VarStorage::Extern),
            Some((StorageSpec::Register, loc)) => {
                spec = spec.with_storage(VarStorage::Register);
                // [dcl.stc]: removed in C++17; clang accepts it as an
                // extension (an error by default, `-Wregister`), silently
                // for a GNU register variable (`asm("reg")`).
                if d.asm_label.is_none() {
                    self.register_storage_diag(loc);
                    if self.register_at_file_scope(ds, d) {
                        self.error(DiagId::sema_illegal_storage_class_on_var, d.name_loc());
                    }
                }
            }
            // C `auto`: automatic storage, an error at file scope.
            Some((StorageSpec::Auto, _)) => {
                if self.register_at_file_scope(ds, d) {
                    self.error(DiagId::sema_illegal_storage_class_on_var, d.name_loc());
                }
            }
            Some((StorageSpec::Mutable, _)) => {
                // [dcl.stc]/9: only a non-static data member (a field never
                // gets here); at the name, and the variable is invalid
                // (`storage_invalidates_var`).
                self.error(DiagId::sema_mutable_nonmember, d.name_loc());
            }
            _ => {}
        }
        if ds.thread_local.is_some() {
            // clang `VarDecl::getTLSKind`: `__thread` and `_Thread_local`
            // are static TLS (checked by `check_static_tls`), `thread_local`
            // may be dynamically initialized ([basic.stc.thread]).
            let kind =
                if ds.thread_kind == TlsKind::Static { TlsKind::Static } else { TlsKind::Dynamic };
            spec = spec.with_tls(kind);
        }
        if ds.constexpr.is_some() {
            spec = spec.with_constexpr(true);
        }
        if let Some(at) = ds.constinit {
            // [dcl.constinit]/1: only a variable with static or thread
            // storage duration (clang `err_constinit_local_variable`).
            let local = self.in_local_scope()
                && ds.thread_local.is_none()
                && !matches!(spec.storage(), VarStorage::Static | VarStorage::Extern);
            if local {
                self.error(DiagId::sema_constinit_local, at);
            } else {
                spec = spec.with_constinit(true);
            }
        }
        if let Some(l) = ds.inline {
            if self.in_local_scope() {
                self.inline_block_scope(d, l);
            } else {
                // [dcl.inline]/1: an inline variable is C++17 (clang
                // `ext_inline_variable` before it).
                if self.std < kiln_lex::Std::Cxx17 && !self.is_c() {
                    self.emit(self.diag(DiagId::sema_ext_inline_variable, l));
                }
                spec = spec.with_inline(true);
            }
        }
        spec
    }

    /// [dcl.inline]/1: `inline` on a declaration that declares neither a
    /// function nor a variable (a parameter, a non-static data member, a
    /// typedef, a class with no declarator): clang
    /// `err_inline_non_function`, "... and non-local variables" from
    /// C++17.
    pub(crate) fn inline_non_function(&mut self, l: Loc) {
        let m = self
            .diag(DiagId::sema_inline_non_function, l)
            .arg(u8::from(self.std >= kiln_lex::Std::Cxx17));
        self.emit(m);
    }

    /// [dcl.inline]: `inline` shall not appear on a block scope
    /// declaration (clang `err_inline_declaration_block_scope`, at
    /// `inline`, naming the variable or a structured binding
    /// declaration's first binding); the variable is not inline.
    fn inline_block_scope(&mut self, d: &Declarator, l: Loc) {
        let name = match &d.decomp {
            Some(dc) => dc.ids.first().map(|b| b.name),
            None => d.name.map(|(n, _)| n),
        };
        let Some(name) = name else { return };
        let msg = self
            .diag(DiagId::sema_inline_declaration_block_scope, l)
            .range(Span::new(l, l.with_offset(6)))
            .arg(sym_str(self, name));
        self.emit(msg);
    }

    /// C17 6.7.6.3p15: a function type without a prototype (`int f()`)
    /// and a prototype are compatible when the return types are and no
    /// parameter type changes under the default argument promotions (and
    /// the prototype has no `...`). False unless exactly one of `pty` (the
    /// type of the previous declaration `p`) and `ty` (the new one, named
    /// at `loc`) lacks a prototype. clang `warn_non_prototype_changes_behavior`:
    /// the one without a prototype means `(void)` in C23, which conflicts
    /// with a prototype that has parameters; that is warned either way.
    /// C17 6.2.7p3: the composite of the types `pty` of `p` and `ty` of
    /// its redeclaration at `loc` when either has no prototype (`f()` or
    /// a K&R definition's), with clang's `-Wdeprecated-non-prototype`
    /// diagnostics (`MergeFunctionDecl`, `ActOnFinishFunctionBody`);
    /// `None` when both have a prototype or the types conflict.
    pub(crate) fn c_no_proto_composite(
        &mut self,
        p: DeclId,
        pty: QualType,
        ty: QualType,
        loc: Loc,
        quiet: bool,
    ) -> Option<QualType> {
        let a = self.ast.types.proto(pty).copied()?;
        let b = self.ast.types.proto(ty).copied()?;
        let (an, bn) = (a.info().no_proto(), b.info().no_proto());
        if !an && !bn {
            return None;
        }
        let ap = self.ast.types.params(&a).to_vec();
        let bp = self.ast.types.params(&b).to_vec();
        let ploc = self.ast.decls.get(p).loc();
        let def = self.templ.fn_def_next;
        if an && bn {
            // A K&R definition after `f()`: at the declaration, no note.
            if ap.is_empty() && !bp.is_empty() && def && !quiet {
                let msg = self.diag(DiagId::sema_c_non_prototype_conflict, ploc).arg(1u8).arg(1u8);
                self.emit(msg);
            }
            let same_ret = self.ast.types.same_type(a.ret(), b.ret());
            return match (ap.is_empty(), bp.is_empty()) {
                _ if !same_ret => None,
                (true, _) => Some(ty),
                // clang `MergeFunctionDecl`: `f()` after a K&R definition
                // inherits its parameters as a prototype.
                (_, true) => {
                    let info = a.info().with_no_proto(false).with_variadic(false);
                    let exc = self.ast.types.exc_spec(&a);
                    Some(self.ast.types.function(a.ret(), &ap, info, exc))
                }
                _ => self.ast.types.same_type(pty, ty).then_some(pty),
            };
        }
        let (proto, params, knr) = if an { (b, bp, ap) } else { (a, ap, bp) };
        let proto_ty = if an { ty } else { pty };
        // clang `MergeFunctionDecl`: not for an implicit declaration
        // (`quiet`: the implicit declaration of a library function).
        let implicit = quiet || an && self.ast.decls.get(p).has(DeclFlags::IMPLICIT);
        if knr.is_empty() && (!params.is_empty() || proto.info().variadic()) && !implicit {
            let pdef = self.ast.decls.function(p).is_some_and(|f| f.body.is_some());
            let (at, other, later, other_def) =
                if an { (ploc, loc, 1, def) } else { (loc, ploc, 0, pdef) };
            let msg = self
                .diag(DiagId::sema_c_non_prototype_conflict, at)
                .arg(later)
                .arg(u8::from(other_def))
                .with_note(self.diag(DiagId::sema_c_conflicting_prototype_note, other));
            self.emit(msg);
        } else if !quiet && an && !knr.is_empty() {
            // A prototype after a K&R definition.
            let msg = self
                .diag(DiagId::sema_c_non_prototype_unsupported, ploc)
                .with_note(self.diag(DiagId::sema_c_conflicting_prototype_note, loc));
            self.emit(msg);
        }
        let ok = self.ast.types.same_type(a.ret(), b.ret())
            && !proto.info().variadic()
            && if knr.is_empty() {
                params.iter().all(|&t| self.va_arg_promotion(t).is_none())
            } else {
                knr.len() == params.len()
                    && knr.iter().zip(&params).all(|(&k, &t)| self.ast.types.same_type(k, t))
            };
        ok.then_some(proto_ty)
    }

    /// C ([6.9.2]/2): a file-scope object declaration without an
    /// initializer and without `extern` is a tentative definition.
    pub(crate) fn c_tentative(&self, v: DeclId) -> bool {
        self.is_c()
            && self.ast.decls.var(v).is_some_and(|x| {
                x.init.is_none()
                    && matches!(x.spec.storage(), VarStorage::None | VarStorage::Static)
            })
            && self
                .ast
                .decls
                .get(v)
                .ctx()
                .is_some_and(|c| self.kind_of(c) == DeclKind::TranslationUnit)
    }

    /// True while declaring the declaration directly contained in a
    /// linkage specification without braces ([dcl.link]/8).
    fn in_single_line_linkage(&self) -> bool {
        self.kind_of(self.ctx) == DeclKind::LinkageSpec
            && self
                .ast
                .decls
                .scope(self.ctx)
                .is_some_and(|s| s.aux & kiln_ast::decl::ScopeData::LINKAGE_BRACELESS != 0)
    }

    /// The first declaration in an ambiguous namespace-qualified variable
    /// redeclaration lookup ([namespace.def.general]/7, [dcl.meaning]/3).
    /// A primary variable template uses the ordinary ambiguity test across
    /// kinds. An ordinary variable retains the variable/function test
    /// (WP-235, WP-4543).
    fn ambiguous_qualified_prev(&self, name: Symbol, qualifier: Option<DeclId>) -> Option<DeclId> {
        let q = qualifier?;
        if !matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return None;
        }
        let mut found = self.prev_candidates(name, Some(q));
        // Invalid declarations such as an untyped `R::v;` do not
        // contribute to the ambiguity (WP-411).
        found.retain(|&d| !self.is_invalid_decl(d));
        if self.primary_template_head() {
            if !self.ast.is_ambiguous_ordinary_lookup(&found) {
                return None;
            }
        } else {
            found.retain(|&d| matches!(self.kind_of(d), DeclKind::Var | DeclKind::Function));
            if found.len() < 2 {
                return None;
            }
        }
        // Namespace lookup already returns one result per redeclaration chain.
        found.into_iter().map(|d| self.ast.first(d)).min()
    }

    /// clang's `MergeVarDecl` for a block-scope variable `name` of type
    /// `ty` and storage `storage` at `loc` whose name is already declared
    /// in the block (a variable or a parameter `p`), in clang's order: the
    /// types (unless `p` is invalid), `static` after a declaration with
    /// external linkage, non-`static` after `static`, `extern` after a
    /// declaration without linkage and the reverse, then the redefinition
    /// (spec/sema.md §4.2; WP-235); an `extern` that also finds a
    /// declaration with linkage outside the block is a different kind of
    /// symbol. Only an `extern` redeclaring an `extern` is accepted.
    /// True when the types conflict.
    fn merge_local_var(
        &mut self,
        p: DeclId,
        ty: QualType,
        storage: VarStorage,
        loc: Loc,
        name: Symbol,
    ) -> bool {
        let pn = *self.ast.decls.get(p);
        let pty = pn.ty().unwrap_or(QualType::ERROR);
        let old_storage = self.ast.decls.var(p).map(|x| x.spec.storage());
        let old_extern = old_storage == Some(VarStorage::Extern);
        let old_static = old_storage == Some(VarStorage::Static);
        let old_linkage = old_extern || self.dropped_qualified_locals.contains(&p);
        let old_invalid = pn.has(DeclFlags::INVALID) || self.is_error_type(pty);
        let old_def = !old_extern;
        let new_extern = storage == VarStorage::Extern;
        let new_static = storage == VarStorage::Static;
        // A dependent type is checked at instantiation (clang
        // `MergeVarDeclTypes` for a local variable; WP-330).
        let compatible = self.redecl_var_types_compatible(pty, ty)
            || self.is_dependent_type(pty)
            || self.is_dependent_type(ty);
        let n = sym_str(self, name);
        // An `extern` that also finds a declaration with linkage in the
        // enclosing namespace (or an earlier block-scope `extern`) sees an
        // ambiguous set: clang reports a different kind of symbol.
        let outer_linkage = new_extern && !old_linkage && {
            let ns = self.enclosing_namespace();
            ns.is_some_and(|ns| {
                self.lookup_in(ns, name, LookupKind::Ordinary)
                    .decls
                    .iter()
                    .any(|&d| matches!(self.kind_of(d), DeclKind::Var | DeclKind::Function))
                    || self.local_externs_named(ns, name).next().is_some()
            })
        };
        let msg = if outer_linkage {
            self.diag(DiagId::sema_redefinition_different_kind, loc).arg(&n)
        } else if !old_invalid && !compatible {
            let id = if new_extern {
                DiagId::sema_redeclaration_different_type
            } else {
                DiagId::sema_redefinition_different_type
            };
            self.diag(id, loc).arg(&n).diff_args(self, ty, pty)
        } else if new_static && old_extern {
            self.diag(DiagId::sema_static_non_static, loc).arg(&n)
        } else if (!new_extern || !old_linkage) && !new_static && old_static {
            self.diag(DiagId::sema_non_static_static, loc).arg(&n)
        } else if new_extern && !old_linkage {
            self.diag(DiagId::sema_extern_non_extern, loc).arg(&n)
        } else if old_linkage && !new_extern {
            self.diag(DiagId::sema_non_extern_extern, loc).arg(&n)
        } else if !new_extern {
            self.diag(DiagId::sema_redefinition, loc).arg(&n)
        } else {
            return false;
        };
        let msg = self.note_prev(msg, p, old_def);
        self.emit(msg);
        !outer_linkage && !old_invalid && !compatible
    }

    /// `diagnose_ambiguous_qualified_var`, or, for an unqualified
    /// variable with no earlier declaration (`no_prev`) outside a
    /// template, `template<class T> int V; int V;` (`kind_conflict`).
    /// True when diagnosed.
    fn diagnose_var_kind_conflict(&mut self, name: Symbol, d: &Declarator, no_prev: bool) -> bool {
        if self.diagnose_ambiguous_qualified_var(name, d) {
            return true;
        }
        if !no_prev || d.qualifier.is_some() {
            return false;
        }
        if self.templ.cur.is_none() {
            return self.diagnose_template_kind_conflict(name, NewKind::Var, d.name_loc());
        }
        // A primary variable template against any other kind of the
        // scope but a variable template (WP-3856).
        self.primary_template_head()
            && self.diagnose_form_kind_conflict(name, NewForm::VarTemplate, d.name_loc())
    }

    /// Whether the template head being declared has template parameters
    /// (a primary template's, not `template<>`).
    pub(crate) fn primary_template_head(&self) -> bool {
        self.templ.cur.is_some_and(|c| {
            let l = self.ast.templates.param_list(c);
            self.ast.lists.iter::<DeclId>(l.params).next().is_some()
        })
    }

    /// `int Q::t;` naming members of several inline namespaces of `Q`:
    /// clang's "redefinition of 't' as different kind of symbol", noted
    /// at one of them (WP-235). True when diagnosed.
    fn diagnose_ambiguous_qualified_var(&mut self, name: Symbol, d: &Declarator) -> bool {
        let Some(rep) = self.ambiguous_qualified_prev(name, d.qualifier) else {
            return false;
        };
        let msg = self
            .diag(DiagId::sema_redefinition_different_kind, d.name_loc())
            .arg(sym_str(self, name));
        let msg = self.note_prev_at(msg, rep, true, self.conflict_loc(rep));
        self.emit(msg);
        true
    }

    /// Whether variable `name` declared by `d` with `spec` is
    /// name-independent, and its earlier declaration in its scope: a
    /// block-scope variable `_` of automatic storage duration
    /// ([basic.scope.scope]/5, P2169) conflicts with no earlier
    /// declaration of its scope ([basic.scope.scope]/6: "unless B is
    /// name-independent"), a variable, a binding or a function alike.
    fn var_prev_local(
        &mut self,
        spec: VarSpec,
        d: &Declarator,
        name: Symbol,
    ) -> (bool, Option<DeclId>) {
        let independent = d.qualifier.is_none()
            && self.in_local_scope()
            && matches!(spec.storage(), VarStorage::None | VarStorage::Register)
            && spec.tls() == TlsKind::None
            && self.is_placeholder_name(name);
        let local =
            self.find_prev(name, d.qualifier).map(|p| self.valid_prev_var(p, name, d.qualifier));
        if independent && local.is_some() {
            self.diagnose_placeholder_redecl(d.name_loc());
            return (true, None);
        }
        (independent, local)
    }

    /// [dcl.inline]/6: a function declared `inline` (at `at`) after a
    /// non-inline definition `p`'s entity has (clang
    /// `err_inline_decl_follows_def`, with a note at the definition).
    /// Whether it was reported.
    pub(crate) fn inline_after_definition(&mut self, p: DeclId, n: &str, at: Loc) -> bool {
        let Some(def) = self.ast.definition(p) else { return false };
        let Some(f) = self.ast.decls.function(def) else { return false };
        if f.body.is_none()
            || f.spec.is_inline()
            || f.spec.implicit_inline()
            || f.spec.is_deleted()
            || f.spec.defaulted() != Defaulted::No
        {
            return false;
        }
        let msg = self.diag(DiagId::sema_inline_decl_follows_def, at).arg(n);
        let msg = self.note_prev(msg, def, true);
        self.emit(msg);
        true
    }

    /// [dcl.inline]/6: diagnoses the first inline declaration of a variable
    /// when it follows the definition. Clang checks this during merging
    /// and continues checking the redeclaration.
    pub(crate) fn diagnose_inline_var_after_definition(&self, p: DeclId, n: &str, at: Loc) -> bool {
        if self.is_c() {
            return false;
        }
        let mut definition = None;
        for r in self.ast.redecls_of(p) {
            if self.ast.decls.var(r).is_some_and(|v| v.spec.is_inline()) {
                return false;
            }
            if definition.is_none()
                && (self.ast.is_var_definition(r) || self.own_alias_attr(r).is_some())
            {
                definition = Some(r);
            }
        }
        let Some(def) = definition else { return false };
        let msg = self.diag(DiagId::sema_inline_decl_follows_def, at).arg(n);
        self.emit(self.note_prev(msg, def, true));
        true
    }

    /// The previous declaration a variable redeclares when lookup finds
    /// `p`: an invalid variable declaration (a redefinition, another
    /// type, no type at all: `R::v;`) is not linked to the entity
    /// (clang's `MergeVarDecl` stops at it), so the latest valid one
    /// lookup finds, if any, is (WP-421).
    fn valid_prev_var(&self, p: DeclId, name: Symbol, qualifier: Option<DeclId>) -> DeclId {
        if self.kind_of(p) != DeclKind::Var || !self.is_invalid_decl(p) {
            return p;
        }
        let found = self.prev_candidates(name, qualifier);
        found
            .into_iter()
            .rev()
            .find(|&d| self.kind_of(d) == DeclKind::Var && !self.is_invalid_decl(d))
            .unwrap_or(p)
    }

    /// A namespace-scope variable `n` declared at `at` with `storage`
    /// over `p` of a compatible type, ahead of the redefinition check
    /// (clang `MergeVarDecl`): `static` after a declaration with external
    /// linkage ([dcl.stc]/4, `extern int v; static int v;`, also when `p`
    /// is a block-scope `extern`, [basic.link]/6), or neither `static`
    /// nor `extern` after a first declaration that is `static`
    /// ([basic.link]/3). Whether one was reported (the declaration is
    /// invalid and not merged).
    fn diagnose_var_storage_redecl(
        &mut self,
        p: DeclId,
        storage: VarStorage,
        n: &str,
        at: Loc,
    ) -> bool {
        let first_static = || {
            self.ast
                .decls
                .var(self.ast.first(p))
                .is_some_and(|v| v.spec.storage() == VarStorage::Static)
        };
        // A block-scope `extern` that redeclares nothing has external
        // linkage ([basic.link]/6).
        let first = self.ast.first(p);
        let local_first =
            self.ast.decls.get(first).ctx().is_some_and(|c| self.kind_of(c).is_function());
        let external = || local_first || self.has_external_linkage(p);
        let id = if storage == VarStorage::Static && external() {
            DiagId::sema_static_non_static
        } else if !matches!(storage, VarStorage::Extern | VarStorage::Static) && first_static() {
            DiagId::sema_non_static_static
        } else {
            return false;
        };
        let msg = self.diag(id, at).arg(n);
        let note_d = if self.ast.decls.get(p).ctx().is_some_and(|c| self.kind_of(c).is_function()) {
            first
        } else {
            p
        };
        let msg = self.note_prev(msg, note_d, self.ast.is_var_definition(note_d));
        self.emit(msg);
        true
    }

    /// A variable `n` redeclared at `at` over `p` of a compatible type:
    /// a second definition (`ext`: the new declaration is `extern`,
    /// `prev_def`: `p` is a definition; [basic.def.odr]/1) or a different
    /// language linkage ([dcl.link]/6, clang
    /// `err_different_language_linkage`). Whether one was reported.
    fn diagnose_var_redecl_conflict(
        &mut self,
        p: DeclId,
        n: &str,
        at: Loc,
        ext: bool,
        prev_def: bool,
    ) -> bool {
        // The same entity defined in another unit's global module
        // fragment: merged, not redefined (spec/modules.md §6).
        if !ext && prev_def && !self.module_merge_hidden_definition(p) {
            let msg = self.diag(DiagId::sema_redefinition, at).arg(n);
            let msg = self.note_prev(msg, p, true);
            self.emit(msg);
            return true;
        }
        self.diagnose_language_linkage_redecl(p, n, at, prev_def)
    }

    /// [namespace.udecl]/11: a qualified variable or variable template
    /// declaration in a namespace (`int N::x = 1;`, `template<class T> int
    /// N::v = 2;`) cannot conflict with the target of a using-declaration in
    /// that namespace or its inline namespaces (clang
    /// `err_using_decl_conflict_reverse`; WP-3825).
    fn diagnose_qualified_var_using_conflict(
        &mut self,
        ctx: DeclId,
        d: &Declarator,
        name: Symbol,
    ) -> bool {
        if d.qualifier.is_none()
            || !matches!(self.kind_of(ctx), DeclKind::Namespace | DeclKind::TranslationUnit)
        {
            return false;
        }
        let raw = self.lookup_in(ctx, name, LookupKind::Ordinary).found;
        for x in raw {
            if self.kind_of(x) == DeclKind::UsingShadow {
                let t = self.ast.strip_shadow(x);
                if !self.ast.decls.get(t).has(DeclFlags::INVALID) && !is_tag_kind(self.kind_of(t)) {
                    let msg = self
                        .diag(DiagId::sema_using_decl_conflict_reverse, d.name_loc())
                        .with_note(self.diag(DiagId::note_using_decl_target, self.decl_loc(t)))
                        .with_note(self.diag(DiagId::note_using_decl, self.decl_loc(x)));
                    self.emit(msg);
                    return true;
                }
            } else if matches!(self.kind_of(x), DeclKind::Var | DeclKind::VarTemplate) {
                return false;
            }
        }
        false
    }

    /// [dcl.meaning.general]/2.2: a qualified declarator-id names a
    /// member of its namespace; when lookup finds none, clang's
    /// `ActOnVariableDeclarator` reports "no member named" at the name
    /// and the variable is invalid (`int R::h;`, `R::h;`; WP-411).
    fn diagnose_no_member_var(&mut self, ctx: DeclId, d: &Declarator, name: Symbol) -> bool {
        let no_member = d.qualifier.is_some()
            && matches!(self.kind_of(ctx), DeclKind::Namespace | DeclKind::TranslationUnit)
            && self.lookup_in(ctx, name, LookupKind::Ordinary).decls.is_empty();
        if no_member {
            let msg = self
                .diag(DiagId::sema_no_member, d.name_loc())
                .arg(sym_str(self, name))
                .arg(self.qualifier_desc(ctx));
            self.emit(msg);
        }
        no_member
    }

    #[allow(clippy::too_many_lines, reason = "one declaration's semantic checks in clang's order")]
    fn act_on_var(&mut self, ds: &DeclSpec, ty: QualType, d: &Declarator, name: Symbol) -> DeclId {
        let (ctx, lexical) = self.decl_contexts(d);
        let spec = self.var_spec(ds, d);
        let ty = self.check_vla_var(ty, spec, d);
        // A variably modified local in a lambda uses the bounds of its
        // type, which the lambda captures (WP-1499).
        self.note_vla_type_use(ty);
        if self.kind_of(ctx) == DeclKind::CXXRecord {
            return self.act_on_static_member(ds, ty, d, name, spec);
        }
        self.check_main_variable(ctx, name, spec.storage(), ds.loc);
        let mut prev_ok = None;
        // A redefinition (or a redeclaration with another type) is invalid
        // (clang `setInvalidDecl`), so a later lookup that also finds the
        // earlier declaration names that one, not an ambiguous set.
        let mut redefined = false;
        // The variable an invalid redeclaration's attributes are still
        // checked against (`after_def_prev`; clang `MergeVarDecl` merges
        // them before its type and redefinition checks, WP-1840).
        let mut attr_prev = None;
        let mut c_hidden = false;
        let ext = spec.storage() == VarStorage::Extern || self.in_single_line_linkage();
        let (independent, local) = self.var_prev_local(spec, d, name);
        let mut prev = match local {
            None if ext || !self.in_local_scope() => self.find_prev_linkage(name, d.qualifier),
            p => p,
        };
        let using_conflict = self.diagnose_qualified_var_using_conflict(ctx, d, name);
        let ambiguous = !using_conflict && self.diagnose_var_kind_conflict(name, d, prev.is_none());
        // A block-scope `extern` against a namespace, enumerator, class,
        // variable or function template or concept of the innermost
        // enclosing namespace, its target scope (WP-3856).
        let ambiguous = ambiguous
            || !using_conflict
                && prev.is_none()
                && local.is_none()
                && spec.storage() == VarStorage::Extern
                && d.qualifier.is_none()
                && self.in_local_scope()
                && self.diagnose_form_kind_conflict(name, NewForm::BlockVar, d.name_loc());
        let no_member = !using_conflict
            && prev.is_none()
            && !ambiguous
            && self.diagnose_no_member_var(ctx, d, name);
        // A variable declared with no type is invalid and not merged
        // (clang's `MergeVarDecl` returns at an invalid new declaration):
        // `y; y;` reports the missing type twice, no redefinition; so
        // does one whose type named no type (`zz v;`, `R::f(v);`; WP-411).
        let unmerged = using_conflict || ambiguous || self.untyped_invalid(ds) || ds.type_error;
        prev = prev.filter(|_| !unmerged);
        // [dcl.link]/6-7: a C-linkage variable of another scope (namespace-scope
        // or block-scope `extern`; WP-3921, WP-3923).
        let prev = match prev {
            None if d.qualifier.is_none()
                && self.templ.cur.is_none()
                && (!self.in_local_scope() || spec.storage() == VarStorage::Extern) =>
            {
                let internal = self.var_decl_is_internal(ds, d, ty, spec, ext, lexical);
                self.extern_c_prev(
                    name,
                    true,
                    internal,
                    self.ast.types.is_dependent(ty),
                    d.name_loc(),
                )
            }
            p => p,
        };
        // An invalid decl-specifier (`typename Q b;`) was reported: the
        // declaration is not merged (clang's invalid `DeclSpec`).
        if let Some(p) = prev.filter(|_| !self.is_error_type(ty)) {
            let pn = *self.ast.decls.get(p);
            let old_extern =
                self.ast.decls.var(p).is_some_and(|v| v.spec.storage() == VarStorage::Extern);
            // [basic.link]/6, C23 6.2.2/4: two `extern` declarations of the
            // same variable in one block redeclare the same entity, so they
            // chain and check compatibility/TLS/array bounds just like
            // namespace-scope and cross-block `extern` redeclarations (WP-4390).
            let same_block_extern = local.is_some()
                && self.in_local_scope()
                && pn.kind() == DeclKind::Var
                && old_extern
                && ext;
            let block = local.is_some() && self.in_local_scope() && !same_block_extern;
            if pn.kind() == DeclKind::Var && !block {
                let p = if same_block_extern { self.ast.latest(p) } else { p };
                let pn = *self.ast.decls.get(p);
                let pty = pn.ty().unwrap_or(QualType::ERROR);
                let skip_invalid = same_block_extern
                    && (ds.invalid
                        || d.invalid
                        || pn.has(DeclFlags::INVALID)
                        || self.is_error_type(pty));
                // A block-scope `extern` of dependent type is checked at
                // instantiation (clang `MergeVarDeclTypes`; WP-330).
                let compatible = skip_invalid
                    || self.redecl_var_types_compatible(pty, ty)
                    || self.in_local_scope()
                        && (self.is_dependent_type(pty) || self.is_dependent_type(ty));
                if skip_invalid {
                    if !ds.invalid && !d.invalid {
                        prev_ok = Some(p);
                    }
                } else if compatible {
                    // clang `VarDecl::isThisDeclarationADefinition`: an
                    // `alias` declaration is a definition (`hasDefiningAttr`),
                    // so `int v;` after one redefines `v`. Only walk the chain
                    // for a defining redeclaration (so `def -> block extern ->
                    // def` diagnoses redefinition without turning long `extern`
                    // redeclaration chains quadratic).
                    let tentative = self.is_c() && !self.in_local_scope();
                    let prev_def_decl = if (self.ast.is_var_definition(p) && !self.c_tentative(p))
                        || self.own_alias_attr(p).is_some()
                    {
                        Some(p)
                    } else if !(ext || tentative) {
                        self.ast.redecls_of(p).find(|&r| {
                            (self.ast.is_var_definition(r) && !self.c_tentative(r))
                                || self.own_alias_attr(r).is_some()
                        })
                    } else {
                        None
                    };
                    let prev_def = prev_def_decl.is_some();
                    let n = sym_str(self, name);
                    let (conflict, stash) = self.capturing(|s| {
                        s.diagnose_var_storage_redecl(p, spec.storage(), &n, d.name_loc()) || {
                            if spec.is_inline() {
                                s.diagnose_inline_var_after_definition(p, &n, d.name_loc());
                            }
                            s.check_tls_redecl(p, spec.tls(), prev_def, d.name_loc(), &n);
                            s.diagnose_var_redecl_conflict(
                                prev_def_decl.unwrap_or(p),
                                &n,
                                d.name_loc(),
                                ext || tentative,
                                prev_def,
                            )
                        }
                    });
                    // After the attributes' warnings (WP-1848).
                    self.hold_after_def(stash, conflict);
                    if conflict {
                        redefined = true;
                        attr_prev = Some(p);
                    } else {
                        prev_ok = Some(p);
                    }
                } else {
                    // clang's `diagnoseVarDeclTypeMismatch`: "redefinition" if
                    // the new declaration is a definition (judged before its
                    // initializer is seen), and the note says whether the
                    // old one was.
                    let id = if ext {
                        DiagId::sema_redeclaration_different_type
                    } else {
                        DiagId::sema_redefinition_different_type
                    };
                    let msg = self
                        .diag(id, d.name_loc())
                        .arg(sym_str(self, name))
                        .diff_args(self, ty, pty);
                    let msg = self.note_prev(msg, p, self.ast.is_var_definition(p));
                    self.hold_after_def(vec![msg], true);
                    redefined = true;
                    attr_prev = Some(p);
                }
            } else if block && matches!(pn.kind(), DeclKind::Var | DeclKind::ParmVar) {
                let new_invalid = ds.invalid || d.invalid || self.is_error_type(ty);
                // C (clang): a redefinition with another type is invalid
                // and leaves the earlier declaration the one in scope.
                if !new_invalid
                    && self.merge_local_var(p, ty, spec.storage(), d.name_loc(), name)
                    && self.is_c()
                {
                    redefined = true;
                    c_hidden = true;
                }
            } else {
                let msg = self
                    .diag(DiagId::sema_redefinition_different_kind, d.name_loc())
                    .arg(sym_str(self, name));
                let msg = self.note_prev(msg, p, true);
                self.emit(msg);
            }
        }
        let ty = prev_ok.map_or(ty, |p| self.redecl_var_type(p, ty));
        let mut spec = spec;
        if let Some(p) = prev_ok
            && self.constinit_added_too_late(p, ds)
        {
            spec = spec.with_constinit(false);
        }
        let decl_ctx = self.redecl_inline_ns_ctx(ctx, d.qualifier.is_some(), prev_ok);
        let mut h = DeclHead::new(decl_ctx, DeclName::ident(name), d.name_loc())
            .misc(DeclMisc::new().with_name_independent(independent));
        h.lexical = Some(lexical);
        self.mark_pattern_next();
        let v = self.builder().var(h, ty, spec, prev_ok);
        if !ext && prev_ok.is_none() {
            self.assign_local_index(v, ds);
        }
        if prev_ok.is_some_and(|p| {
            self.ast.member_spec_info(self.ast.first(p)).is_some_and(|(_, i)| {
                i.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
            })
        }) {
            self.note_spec_written_ns(v, d.qualifier, lexical);
        } else {
            self.note_written_ns(v, d.qualifier);
        }
        if let Some(p) = attr_prev {
            self.after_def_prev = Some((v, Some(p)));
        }
        if ambiguous || no_member || redefined || unmerged || self.storage_invalidates_var(ds, d) {
            self.invalidate(v);
        }
        if let Some((StorageSpec::Static, l)) = ds.storage
            && self.in_local_scope()
        {
            self.c_check_static_local_in_inline(ty, l);
        }
        // As for a typedef (§5.8): `static int (*s)(typename T::type);`.
        if ds.loc.is_valid() && ds.loc != d.name_loc() && self.is_instantiation_dependent_type(ty) {
            let _ = self.ast.decls.cold.begin_loc.insert(v, ds.loc);
            self.note_decl_type_span(v, ds.loc, ds.after, d.loc, d.after);
            self.note_type_spec_loc(v, ds, d.name_loc());
        } else if ds.loc.is_valid()
            && ds.loc != d.name_loc()
            && !self.is_c()
            && ds.constexpr.is_none()
            && !self.in_local_scope()
        {
            // A variable that may be dynamically initialized: its
            // initialization function's exception exit is here (clang
            // `CurEHLocation = D->getBeginLoc()`; WP-1445).
            let _ = self.ast.decls.cold.begin_loc.insert(v, ds.loc);
        }
        self.note_ref_loc(v, d, ty);
        self.lambda_mangle.var = Some(v);
        if let Some(l) = Self::placeholder_constraint_loc(ds, d) {
            // The constrained placeholder's diagnostics point here.
            self.inst.concepts.placeholder_locs.insert(v, (l, Self::placeholder_auto_loc(ds, l)));
            if !ds.constraint_arg_locs.is_empty() {
                self.inst.concepts.placeholder_arg_locs.insert(v, ds.constraint_arg_locs.clone());
            }
        }
        self.check_abstract_var(v);
        self.check_void_init_var(v, d);
        self.check_sizeless_var(v, self.in_local_scope());
        self.check_addr_space_var(v, self.in_local_scope());
        self.record_constinit(v, ds);
        self.check_constexpr_var_literal(v);
        // clang: not a redeclaration, a placeholder or a block-scope
        // `extern` (which has global storage).
        if prev_ok.is_none() && !independent && spec.storage() != VarStorage::Extern {
            self.check_shadow(v, name);
        }
        if !c_hidden {
            self.register_local(name, v);
        }
        if spec.storage() == VarStorage::Extern && !self.is_invalid_decl(v) {
            self.note_local_extern(name, v);
        }
        v
    }

    /// [basic.link]/11: two declarations of one variable may name array
    /// types that differ only in the presence of a major bound.
    pub(crate) fn redecl_var_types_compatible(&self, pty: QualType, ty: QualType) -> bool {
        let t = &self.ast.types;
        t.same_type(pty, ty)
            || t.is_array(pty)
                && t.is_array(ty)
                && (t.array_size(pty).is_none() || t.array_size(ty).is_none())
                && t.element(pty).zip(t.element(ty)).is_some_and(|(a, b)| t.same_type(a, b))
    }

    /// [dcl.array]/8: an array bound omitted by a redeclaration (or by the
    /// definition of a static data member) is the bound of the earlier
    /// declaration of `prev`: `extern int a[4]; int a[] = {1};` declares
    /// `int[4]` (clang `MergeVarDeclTypes`). Otherwise `ty`.
    pub(crate) fn redecl_var_type(&self, prev: DeclId, ty: QualType) -> QualType {
        let t = &self.ast.types;
        if !matches!(t.canonical_view(ty), TypeView::IncompleteArray(_)) {
            return ty;
        }
        let pty = self.ast.decls.get(self.ast.latest(prev)).ty().unwrap_or(QualType::ERROR);
        // A value-dependent bound counts too: `template<int N> constexpr
        // int C<N>::a[];` declares `const int[N]` (WP-1468).
        let bounded = t.array_size(pty).is_some()
            || matches!(t.canonical_view(pty), TypeView::DependentSizedArray { .. });
        if bounded && self.redecl_var_types_compatible(pty, ty) { pty } else { ty }
    }

    /// [basic.def]/5, [dcl.init.general]/7: a variable with an initializer
    /// has a complete object type. `void x(1);`, `void v(T::m);` (a
    /// parenthesized dependent name is an initializer, [dcl.ambig.res]/1)
    /// are reported when declared, before the initializer is parsed (clang
    /// `err_typecheck_decl_incomplete_type`); `v` becomes invalid.
    fn check_void_init_var(&mut self, v: DeclId, d: &Declarator) {
        let ty = self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR);
        if d.init_style.is_none() || !self.ast.types.is_void(ty) {
            return;
        }
        let msg = self.diag(DiagId::sema_void_var, d.name_loc()).arg(self.ty_arg(ty));
        self.emit(msg);
        self.invalidate(v);
    }

    // -- initializers ---------------------------------------------------------

    /// The initializer of variable `v` ([dcl.init]). Its syntax
    /// ([`Declarator::init_style`]) was recorded when `v` was declared.
    pub fn act_on_init(&mut self, v: DeclId, init: Initializer) {
        let (es, at) = match &init {
            Initializer::Expr(e) => (vec![*e], None),
            Initializer::Paren(es, l, _) => (es.clone(), Some(*l)),
            Initializer::List(l) => (Self::list_exprs(l), Some(l.lbrace)),
        };
        // [temp.variadic]/12: "initializer contains unexpanded parameter
        // pack", at the `(`/`{` of a parenthesized or braced initializer
        // (clang's ParenListExpr/InitListExpr); the variable becomes
        // invalid (its initializer dropped).
        if es.iter().any(|&e| self.diagnose_unexpanded_written(e, "initializer", at)) {
            self.invalidate(v);
        }
        let paren = match &init {
            Initializer::Paren(es, l, _) if es.len() == 1 => Some(*l),
            _ => None,
        };
        // clang `AddInitializerToDecl`: a `loader_uninitialized`
        // variable cannot have an initializer (WP-813).
        if self.has_loader_uninitialized(v) {
            let at = self.ast.decls.get(v).loc();
            self.error(DiagId::sema_loader_uninitialized_init, at);
            self.invalidate(v);
        }
        if self.check_alias_definition(v) {
            // clang `AddInitializerToDecl` returns at the redefinition: the
            // variable is invalid and its initializer unchecked (no
            // `'extern' variable has an initializer`).
            self.invalidate(v);
        }
        // clang `AddInitializerToDecl`: [module.import]/6 (WP-1800), after
        // a placeholder's deduction (a variable deduced from an invalid
        // one is invalid and not diagnosed).
        let deduce_first = self.has_undeduced_type(v);
        let header_unit_def = !deduce_first && self.check_header_unit_var_def(v);
        let mut init = self.reject_objectless_method_init(init);
        // A reference bound to, or a placeholder deduced from, a variable
        // template specialization or static data member of unknown bound
        // sees the bound its definition gives (clang `getCompletedType`
        // in `TryReferenceInitialization` and deduction; WP-907).
        if let Initializer::Expr(e) = init
            && self
                .ast
                .decls
                .get(v)
                .ty()
                .is_some_and(|t| self.ast.types.is_reference(t) || self.contains_undeduced_auto(t))
        {
            init = Initializer::Expr(self.complete_expr_array_bound(e));
        }
        let decl_perf = self.decl_type_performer(v);
        let fallback_place = decl_perf.is_placed().then_some(decl_perf);
        let pushed_place = self.push_selection_place(fallback_place);
        let collecting_decl_init = fallback_place.is_none()
            && !self.has_local_attempt_sink()
            && !self.has_open_declared_performer()
            && self.push_attempt_collector();
        let deduces = self.ast.modules.active
            && self.ast.decls.get(v).ty().is_some_and(|t| self.contains_undeduced_auto(t));
        self.act_on_init_inner(v, init);
        if header_unit_def
            || (deduce_first && !self.deduced_from_error(v) && self.check_header_unit_var_def(v))
        {
            self.invalidate(v);
        }
        if deduces {
            // [basic.link]/15.2: not the variable's type (WP-1856).
            self.module_check_deduced_exposure(v);
        }
        self.check_cleanup_deduced(v);
        self.check_static_tls(v, paren);
        self.check_c_static_init(v);
        let constinit_ok = self.check_constinit(v);
        self.settle_static_init(v);
        self.report_deferred_immediates(v, constinit_ok);
        self.clang_section_var(v);
        self.unify_var_section(v);
        self.check_consteval_only_var(v);
        self.initializing = None;
        self.lambda_mangle.var = None;
        if self.ast.decls.decomp_bindings(v).is_some() {
            self.complete_decomposition(v);
        }
        if collecting_decl_init {
            let attempts = self.pop_attempt_collector();
            let loc = self.ast.decls.get(v).loc();
            self.finish_decl_init_attempts(Some(v), loc, attempts);
        }
        self.pop_selection_place(pushed_place);
    }

    /// Checks the expressions of an initializer that will not initialize
    /// anything (the variable is invalid).
    fn discard_initializer(&mut self, init: &Initializer) {
        let es = match init {
            Initializer::Expr(e) => vec![*e],
            Initializer::Paren(es, ..) => es.clone(),
            Initializer::List(l) => Self::list_exprs(l),
        };
        let outer = std::mem::replace(&mut self.discarding_init, true);
        for e in es {
            self.act_on_full_expr(e);
        }
        self.discarding_init = outer;
    }

    /// Diagnoses initializing `extern` variable `v` (clang
    /// `AddInitializerToDecl`): an error at block scope (false: the
    /// variable becomes invalid and the initializer is dropped); otherwise
    /// a warning, but not for a const
    /// object or an `extern "C"` variable in C++, nor an instantiation.
    fn check_extern_init(&mut self, v: DeclId, loc: Loc) -> bool {
        use kiln_ast::templates::SpecKind;
        if self.in_local_scope() {
            self.error(DiagId::sema_block_extern_init, loc);
            self.invalidate(v);
            return false;
        }
        let t = self.base_element(self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR));
        // C warns for every one (clang `warn_extern_init`).
        if (self.is_c()
            || !self.ast.types.effective_quals(t).is_const()
                && !kiln_abi::mangle::is_extern_c(&self.ast, v))
            && !self.ast.spec_info(v).is_some_and(|(_, i)| {
                !matches!(i.kind, SpecKind::Undeclared | SpecKind::ExplicitSpecialization)
            })
        {
            self.error(DiagId::sema_extern_init, loc);
        }
        true
    }

    /// clang `AddInitializerToDecl`: a bounded array of an incomplete
    /// element (now formable, [dcl.array]/1) is diagnosed under the full
    /// variable type at the variable's name; the variable becomes invalid.
    fn reject_incomplete_array_init(
        &mut self,
        v: DeclId,
        ty: QualType,
        loc: Loc,
        init: &Initializer,
    ) -> bool {
        if !matches!(self.ast.types.canonical_view(ty), TypeView::ConstantArray(_))
            || self.ast.types.is_dependent(ty)
            || self.require_complete(self.bounded_array_element(ty), loc)
        {
            return false;
        }
        let msg = self.diag(DiagId::sema_typecheck_decl_incomplete_type, loc).arg(self.ty_arg(ty));
        self.emit(self.incomplete_note(msg, self.bounded_array_element(ty)));
        self.invalidate(v);
        self.discard_initializer(init);
        true
    }

    /// clang `AddInitializerToDecl`'s `RequireCompleteType(VDecl->getLocation(),
    /// ..., err_typecheck_decl_incomplete_type)`: an initialized variable
    /// of class type has a complete type ([basic.def]/5,
    /// [dcl.init.general]/7), whatever the form of its initializer
    /// (`I i(1, 2);`, `I i = 1;`, `I i{1};`). An undefined class template
    /// specialization is reported by its instantiation only ("implicit
    /// instantiation of undefined template"); any other class as
    /// "variable has incomplete type" at the name, with the declaration's
    /// note. True (and `v` invalid) if rejected; the caller drops the
    /// initializer.
    fn reject_incomplete_class_init(&mut self, v: DeclId, ty: QualType, loc: Loc) -> bool {
        if !self.incomplete_class_rejected(ty, loc) {
            return false;
        }
        self.invalidate(v);
        true
    }

    /// The check behind [`Sema::reject_incomplete_class_init`], shared
    /// with a default argument ([dcl.fct.default]/1: it initializes the
    /// parameter, clang `ActOnParamDefaultArgument`): true when the
    /// non-dependent class `ty` is incomplete, reported at `loc` unless
    /// its instantiation already was.
    pub(crate) fn incomplete_class_rejected(&mut self, ty: QualType, loc: Loc) -> bool {
        if self.ast.types.as_record(ty).is_none() || self.ast.types.is_dependent(ty) {
            return false;
        }
        let reported = self.undefined_spec(ty).is_some_and(|r| {
            !self.ast.spec_info(r).is_some_and(|(_, s)| {
                s.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
            })
        });
        if self.require_complete(ty, loc) {
            return false;
        }
        if !reported {
            let msg =
                self.diag(DiagId::sema_typecheck_decl_incomplete_type, loc).arg(self.ty_arg(ty));
            self.emit(self.incomplete_note(msg, ty));
        }
        true
    }

    /// A dependent initializer, kept as written until instantiation.
    fn set_dependent_var_init(&mut self, v: DeclId, e: ExprId) {
        let e = self.act_on_full_expr(e);
        let _ = self.builder().set_var_init(v, e);
    }

    /// clang `AddInitializerToDecl`: a declaration that was not a
    /// definition before its initializer (`extern int a = 2;`) still
    /// redefines an earlier definition. Diagnoses it and marks `v`
    /// invalid; true when it did.
    fn extern_init_redefines(&mut self, v: DeclId, spec: VarSpec, loc: Loc) -> bool {
        let ext = spec.storage() == VarStorage::Extern || self.ast.decls.is_single_line_linkage(v);
        // C: every file-scope declaration is checked here, a tentative
        // definition redefining nothing ([6.9.2]/2).
        if !(ext || self.is_c()) || self.in_local_scope() || self.ast.is_in_class_static(v) {
            return false;
        }
        let def = self
            .ast
            .redecls_of(v)
            .find(|&x| x != v && self.ast.is_var_definition(x) && !self.c_tentative(x));
        let Some(def) = def else { return false };
        let name = self.ast.decls.get(v).name();
        let msg = self.diag(DiagId::sema_redefinition, loc).arg(self.decl_name_str(name));
        let msg = self.note_prev(msg, def, true);
        self.emit(msg);
        self.invalidate(v);
        true
    }

    /// A list or parenthesized initializer that depends on a template
    /// parameter, or any initializer of a dependent class type: kept for
    /// instantiation; returns whether it was.
    fn defer_dependent_init(&mut self, v: DeclId, ty: QualType, init: &Initializer) -> bool {
        match self.dependent_init_form(ty, init) {
            Some(e) => {
                self.set_dependent_var_init(v, e);
                true
            }
            None => false,
        }
    }

    /// The form kept for instantiation of initializer `init` of an
    /// object of type `ty` (a variable or an init-capture) when it
    /// depends on a template parameter as [`Sema::defer_dependent_init`]
    /// describes; `None` when it is initialized now.
    pub(crate) fn dependent_init_form(
        &mut self,
        ty: QualType,
        init: &Initializer,
    ) -> Option<ExprId> {
        if let Initializer::List(l) = init
            && (self.ast.types.is_dependent(ty) || self.init_list_type_dependent(l))
        {
            // Initialized at instantiation ([temp.dep.expr]); clang keeps
            // the list as written with type `void` (and `int[]` unbounded).
            return Some(self.dependent_init_list(l));
        }
        // A class that is (a member of) the current instantiation is a
        // dependent type ([temp.dep.type]/7): its constructors are chosen
        // at instantiation, as clang's `AddInitializerToDecl` does, since a
        // parameter of that type gives no ranking in the template.
        let dependent_class =
            self.ast.types.is_dependent(ty) && self.ast.types.as_record(ty).is_some();
        if let Initializer::Expr(e) = init
            && dependent_class
        {
            return Some(*e);
        }
        // `T x({a, b})`: a braced-init-list argument is kept for
        // instantiation with a dependent `T` too (it has no type of its
        // own), and with a dependent element it is a type-dependent
        // argument ([temp.dep.expr]/3).
        let (braced, braced_dep) = match init {
            Initializer::Paren(es, ..) => (
                es.iter().any(|&a| self.is_braced_arg(a)),
                es.iter().any(|&a| self.braced_arg_type_dependent(a)),
            ),
            _ => (false, false),
        };
        if let Initializer::Paren(es, l, r) = init
            && (es.len() > 1 || (dependent_class && !es.is_empty()) || braced)
            && (self.ast.types.is_dependent(ty)
                || braced_dep
                || es.iter().any(|&a| self.expr_is_type_dependent(a)))
        {
            // `T x(a, b)` with a dependent `T` or argument: initialized at
            // instantiation, kept as a `ParenListExpr` (clang
            // `ActOnParenListExpr` / `AddInitializerToDecl`). A braced
            // argument keeps its nested lists (`T m({{1, 2}, {3, 4}})`):
            // the placeholder holds only the top-level expressions.
            let es = self.dependent_args(es);
            return Some(self.builder().paren_list(&es, *l, *r));
        }
        None
    }

    /// Initializes variable `v` of type `ty` from `init`. A variable
    /// names itself, even when declared inside the initializer of another
    /// entity (a lambda body); `init_var` is the variable being
    /// initialized (WP-271 `diag_capture`).
    fn perform_var_init(
        &mut self,
        v: DeclId,
        ty: QualType,
        init: Initializer,
        loc: Loc,
        direct: bool,
    ) -> ExprId {
        let entity = self.init_entity.take();
        let var = self.init_var.replace(v);
        let e = self.perform_init(ty, init, loc, direct);
        self.init_entity = entity;
        self.init_var = var;
        e
    }

    /// The `void` half of [`Sema::act_on_init_inner`]: reports a `void`
    /// variable unless `reported` at its declaration, invalidates it and
    /// drops the initializer.
    fn reject_void_init(
        &mut self,
        v: DeclId,
        ty: QualType,
        reported: bool,
        init: &Initializer,
    ) -> bool {
        if !self.ast.types.is_void(ty) {
            return false;
        }
        if !reported {
            let loc = self.ast.decls.get(v).loc();
            let msg = self.diag(DiagId::sema_void_var, loc).arg(self.ty_arg(ty));
            self.emit(msg);
        }
        self.invalidate(v);
        self.discard_initializer(init);
        true
    }

    #[allow(clippy::too_many_lines, reason = "one linear pass over the initializer's checks")]
    fn act_on_init_inner(&mut self, v: DeclId, init: Initializer) {
        let vn = *self.ast.decls.get(v);
        if vn.kind() != DeclKind::Var {
            // clang's `AddInitializerToDecl`: only variables have an
            // initializer ([dcl.init]/1).
            if matches!(vn.kind(), DeclKind::Function | DeclKind::Typedef) {
                self.error(DiagId::sema_illegal_initializer, vn.loc());
                self.invalidate(v);
            }
            if let Initializer::Expr(e) = init {
                self.act_on_full_expr(e);
            }
            return;
        }
        // clang `AddInitializerToDecl`: the initializer of an invalid
        // variable is not checked against its type (`S::name &r = 1;`
        // with no `S::name`: the type recovered to `int`, WP-308).
        if vn.has(DeclFlags::INVALID) {
            self.discard_initializer(&init);
            return;
        }
        let spec = self.ast.decls.var(v).map(|x| x.spec).unwrap_or_default();
        let loc = vn.loc();
        if self.extern_init_redefines(v, spec, loc) || self.static_member_reinit(v, &init) {
            self.discard_initializer(&init);
            return;
        }
        if spec.storage() == VarStorage::Extern && !self.check_extern_init(v, loc) {
            return;
        }
        let mut ty = vn.ty().unwrap_or(QualType::ERROR);
        if self.reject_vla_init(v, ty, &init) {
            return;
        }
        let direct = spec.init_style() == kiln_ast::decl::InitStyle::List;
        if self.ast.decls.decomp_bindings(v).is_some()
            && let Some(t) = self.decomp_array_type(ty, &init, direct)
        {
            self.note_var_placeholder(v, ty);
            self.init_decomposition_array(v, t, &init);
            return;
        }
        if self.undeduced_ctad(ty).is_some() {
            // [dcl.type.class.deduct]/1 (WP-071b).
            ty = self.ctad_for_var(v, ty, &init, direct, loc);
            self.ast.decls.set_ty(v, ty);
            if self.is_error_type(ty) {
                self.invalidate(v);
                self.discard_initializer(&init);
                return;
            }
        } else if let Some(t) = self.dependent_ttp_placeholder(ty) {
            // `TT x(i);` for a template template parameter `TT` (WP-3880).
            ty = t;
            self.ast.decls.set_ty(v, ty);
        }
        let deduced = self.contains_undeduced_auto(ty);
        if deduced {
            self.note_var_placeholder(v, ty);
            ty = self.deduce_var_auto(v, ty, &init, loc, direct).unwrap_or(QualType::ERROR);
            self.ast.decls.set_ty(v, ty);
            // A deduced sizeless type is checked as a written one (clang
            // `CheckVariableDeclarationType` after deduction).
            self.check_sizeless_var(v, self.in_local_scope());
            self.check_addr_space_var(v, self.in_local_scope());
            // `auto x = {...};` deduced `std::initializer_list<U>`; the
            // list initializes it below ([dcl.init.list]/3.6, WP-106).
        }
        // [basic.def]/5, [dcl.init.general]/7: an initialized variable has
        // a complete object type. A written `void` was reported when the
        // variable was declared ([`Sema::check_void_init_var`]); `auto x =
        // f();` with a `void` f is reported here (clang
        // `err_typecheck_decl_incomplete_type`). `x` gets no initializer.
        let reported = vn.flags().contains(DeclFlags::INVALID) && !deduced;
        if self.reject_void_init(v, ty, reported, &init) {
            return;
        }
        if self.constexpr_var_non_literal(v) {
            // Reported at the declarator, or here for a deduced type
            // (clang `CheckVariableDeclarationType`); the invalid
            // variable is not initialized (`AddInitializerToDecl`).
            self.check_constexpr_var_literal(v);
            self.discard_initializer(&init);
            return;
        }
        if self.defer_dependent_init(v, ty, &init) {
            return;
        }
        if self.reject_incomplete_array_init(v, ty, loc, &init) {
            return;
        }
        // clang `AddInitializerToDecl`'s `RequireCompleteType`: a class
        // template specialization failing to instantiate here leaves the
        // variable invalid, quietly.
        if self.invalid_by_failed_spec(v, ty, loc) || self.reject_incomplete_class_init(v, ty, loc)
        {
            self.discard_initializer(&init);
            return;
        }
        // [class.abstract]/3 for a type the declarator could not yet tell
        // to be abstract: a deduced one, or a class template
        // specialization instantiated just now (clang
        // `AddInitializerToDecl`'s `RequireNonAbstractType`; of the base
        // element type, as in `act_on_uninit`).
        let abs = if self.ast.types.is_array(ty) { self.base_element(ty) } else { ty };
        if self.require_non_abstract(loc, abs, crate::class::AbstractUse::Variable) {
            self.invalidate(v);
            self.discard_initializer(&init);
            return;
        }
        let braced = matches!(init, Initializer::List(_));
        let e = self.perform_var_init(v, ty, init, loc, direct);
        if self.ast.exprs.get(e).kind() == ExprKind::CXXParenListInitExpr {
            // P0960 (clang's `parenlistinit`).
            let style = VarSpec::new().with_init_style(kiln_ast::decl::InitStyle::ParenList);
            self.ast.decls.mark_var(v, style);
        }
        self.check_self_reference(v, e, direct);
        // [class.temporary]/6: the temporaries the variable binds live as
        // long as it does (spec/sema-class.md §5.4). Extend before finishing
        // the full-expression so constant-initialization folding inside
        // `finish_immediate_invocations` sees each extended temporary's
        // storage duration and `LifetimeExtendedTemporary` decl.
        if !self.is_err_expr(e)
            && !self.ast.exprs.get(e).deps().contains(kiln_ast::expr::ExprDeps::UNEXPANDED_PACK)
        {
            self.extend_temporaries(v, e);
        }
        self.note_checked_var_init_full_expr(v);
        let name_loc = self.ast.decls.get(v).loc();
        let e = self.act_on_full_expr_at(e, name_loc);
        let _ = self.builder().set_var_init(v, e);
        if !self.is_err_expr(e) {
            self.check_var_lifetime(v, e);
            // [class.dtor]/15 (spec/sema-class.md §4.8).
            let vty = self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR);
            self.check_var_destructor(v, vty, loc);
        }
        // An incomplete array takes its bound from the initializer.
        let ety = self.ast.exprs.get(e).ty();
        if self.ast.types.is_array(ty)
            && self.ast.types.array_size(ty).is_none()
            && self.ast.types.array_size(ety).is_some()
        {
            self.ast.decls.set_ty(v, ety);
        }
        // So does a reference to one bound to a braced list's temporary
        // (P0388R4; clang `InitializationSequence::Perform` updates the
        // declared type: `const int (&h)[] = {1, 2}` is a `const int
        // (&)[2]`, while `const int (&r)[] = arr` keeps its type).
        if braced && let Some(t) = self.ref_to_bound_array(ty, ety) {
            self.ast.decls.set_ty(v, t);
        }
        if spec.is_constexpr() {
            self.check_constexpr_init(v, e);
        } else if !spec.is_inline() && self.ast.is_in_class_static(self.init_written_in(v)) {
            self.check_in_class_static_init(v, e);
        } else {
            self.fix_const_int_init(v, e);
        }
        self.warn_constant_evaluated_init(v, e);
        self.check_contract_init(v, e);
    }

    /// `ty` with its referenced array of unknown bound replaced by `ety`,
    /// the bound array type of the temporary the reference binds, if `ty`
    /// is such a reference.
    fn ref_to_bound_array(&mut self, ty: QualType, ety: QualType) -> Option<QualType> {
        let t = &self.ast.types;
        let (rvalue, p) = match t.canonical_view(ty) {
            TypeView::LValueRef(p) => (false, p),
            TypeView::RValueRef(p) => (true, p),
            _ => return None,
        };
        if !matches!(t.canonical_view(p), TypeView::IncompleteArray(_))
            || !t.is_array(ety)
            || t.array_size(ety).is_none()
        {
            return None;
        }
        let t = &mut self.ast.types;
        Some(if rvalue { t.rvalue_ref_to(ety) } else { t.lvalue_ref_to(ety) })
    }

    /// An initializer naming a non-static member function without an
    /// object ([expr.prim.id.general]/4, `auto p = C::f;` in a static
    /// member function): clang's `BuildDeclarationNameExpr` reports it at
    /// the name and the initializer is erroneous, so no conversion of it
    /// is diagnosed. The pending reference
    /// ([`Self::flush_member_refs`]) is reported now, since an
    /// initializer is neither of the uses that could still make it valid.
    fn reject_objectless_method_init(&mut self, init: Initializer) -> Initializer {
        let reject = |s: &mut Self, e: ExprId| {
            let x = s.ignore_parens(e);
            match s.member_refs.get(&x).copied() {
                Some(r) if r.error && s.kind_of(r.decl) == DeclKind::CXXMethod => {
                    s.member_refs.remove(&x);
                    let loc = s.eloc(x);
                    s.error(DiagId::sema_member_call_without_object, loc);
                    s.recover_err(&[e], loc)
                }
                _ => e,
            }
        };
        match init {
            Initializer::Expr(e) => Initializer::Expr(reject(self, e)),
            Initializer::Paren(es, l, r) => {
                Initializer::Paren(es.into_iter().map(|e| reject(self, e)).collect(), l, r)
            }
            list @ Initializer::List(_) => list,
        }
    }

    /// The declaration whose initializer `v` carries: an instantiated
    /// variable template specialization's pattern (a member variable
    /// template defined out of line is not initialized in its class, as
    /// clang's `BuildVariableInstantiation` keeps the pattern's lexical
    /// context), else `v` itself.
    fn init_written_in(&self, v: DeclId) -> DeclId {
        match self.ast.spec_info(v) {
            Some((_, s)) if s.kind != kiln_ast::templates::SpecKind::ExplicitSpecialization => {
                s.from
            }
            _ => v,
        }
    }

    /// Records on variable `v` the placeholder its declared type
    /// `declared` deduces from (`VarSpec::placeholder`, spec/ast.md §4;
    /// WP-3583): its type is then deduced, not written, and
    /// `Ast::decl_written_exprs` stops at it (spec/types.md §8.4).
    pub(crate) fn note_var_placeholder(&mut self, v: DeclId, declared: QualType) {
        use kiln_ast::decl::{VarPlaceholder, VarSpec};
        if self.ast.decls.var(v).is_none() {
            return;
        }
        let kind = match self.placeholder_keyword(declared) {
            Some(AutoKeyword::Auto) => VarPlaceholder::Auto,
            Some(AutoKeyword::DecltypeAuto) => VarPlaceholder::DecltypeAuto,
            Some(AutoKeyword::GnuAutoType) => VarPlaceholder::GnuAutoType,
            None => return,
        };
        self.ast.decls.mark_var(v, VarSpec::new().with_placeholder(kind));
        if self.ast.types.has_written_exprs(declared) {
            self.builder().set_written_decl_type(v, declared);
        }
    }

    /// `auto x = e;` ([dcl.type.auto.deduct]): deduces through the
    /// `deduce_auto` seam (`templ/auto.rs`) and reports a failure as
    /// clang's `DeduceVariableDeclarationType` does.
    pub(crate) fn deduce_var_auto(
        &mut self,
        v: DeclId,
        declared: QualType,
        init: &Initializer,
        loc: Loc,
        direct: bool,
    ) -> Option<QualType> {
        use crate::templ::auto::AutoFail;
        let (mut items, kind, lbrace) = auto_init_items(init, direct);
        self.resolve_single_overloads(&mut items);
        // [expr.ref]/7.3.2: clang's `DeduceAutoType` deduces from a bound
        // member function's recovered call, which leaves the initializer
        // itself as written (so its initialization reports it again, as
        // clang does for `auto a = g.f;`).
        for it in items.iter_mut().flatten() {
            if self.ety(*it) == QualType::BOUND_MEMBER {
                *it = self.recover_not_called_as(*it, true);
                if self.is_err_expr(*it) {
                    return Some(QualType::ERROR);
                }
            }
        }
        // A member overload set deduces in `deduce_auto` (a member
        // template-id naming one static specialization, WP-788), and so
        // does a set of named functions (CWG2918).
        let overload = items.iter().flatten().copied().find(|&e| {
            self.ast.exprs.get(e).ty() == QualType::OVERLOAD
                && self.member_overload(e).is_none()
                && self.overload_operand(e).is_none()
        });
        let paren_braces = self.auto_paren_braces(init, direct);
        let fail = match (overload, paren_braces) {
            _ if !self.placeholder_list_ok_at_def(v, declared, &items, loc) => AutoFail::Error,
            (_, Some(nested)) => AutoFail::ParenBraces(nested),
            (Some(e), None) => AutoFail::Incompatible(e),
            (None, None) => match self.deduce_auto(declared, &items, kind) {
                // clang 19's placeholder-typed specialization
                // (`undeduced_var_spec_use_19`) deduces only itself; any
                // other variable "deduced" from it is rejected (clang 19
                // accepts it and crashes generating code).
                Ok(t) if self.contains_undeduced_auto(t) => {
                    if self.undeduced_var_spec_use_19(v) {
                        self.templ.self_typed_var_specs.push(v);
                        return Some(t);
                    }
                    match items.iter().flatten().next() {
                        Some(&e) => AutoFail::Incompatible(e),
                        None => AutoFail::Error,
                    }
                }
                Ok(t) => {
                    let at =
                        self.inst.concepts.placeholder_locs.get(&v).copied().unwrap_or((loc, loc));
                    // `constexpr C decltype(auto) x = e;`: the constraint
                    // is checked against `decltype(e)`, before `constexpr`
                    // adds its `const` ([dcl.type.auto.deduct]/2,/5).
                    let (checked, ct) = match self.ast.types.canonical_view(declared) {
                        TypeView::Auto { keyword: AutoKeyword::DecltypeAuto, .. }
                            if !self.ast.types.canonical(declared).quals().is_empty() =>
                        {
                            let unq = self.ast.types.unqualified(declared);
                            match self.deduce_auto(unq, &items, kind) {
                                Ok(t0) => (unq, t0),
                                Err(_) => (declared, t),
                            }
                        }
                        _ => (declared, t),
                    };
                    return Some(if self.check_placeholder_constraint(checked, ct, at) {
                        t
                    } else {
                        QualType::ERROR
                    });
                }
                Err(f) => f,
            },
        };
        // A parenthesized initializer's errors point at its `(`.
        let lbrace = match init {
            Initializer::Paren(_, lp, _) => *lp,
            _ => lbrace.unwrap_or(loc),
        };
        let name = self.decl_name(v);
        // An init-capture ([expr.prim.lambda.capture]/6) is reported as
        // clang's `err_init_capture_*` (the capture is named, not its type).
        if self.init_entity == Some(crate::init::entity::CAPTURE)
            && self.report_init_capture_auto_fail(fail, &name, loc, lbrace)
        {
            return None;
        }
        let msg = match fail {
            AutoFail::Error => return Some(QualType::ERROR),
            AutoFail::ParenBraces(nested) => self
                .diag(DiagId::sema_auto_var_init_paren_braces, lbrace)
                .arg(name)
                .arg(self.ty_arg(declared))
                .arg(nested),
            AutoFail::Incompatible(e) => self
                .diag(DiagId::sema_auto_var_deduction_failure, loc)
                .arg(name)
                .arg(self.ty_arg(declared))
                .arg(self.ty_arg(self.ast.exprs.get(e).ty())),
            AutoFail::Multiple(at) => self
                .diag(DiagId::sema_auto_var_init_multiple_expressions, at)
                .arg(name)
                .arg(self.ty_arg(declared)),
            AutoFail::Empty => self
                .diag(DiagId::sema_auto_var_init_no_expression, lbrace)
                .arg(name)
                .arg(self.ty_arg(declared)),
            AutoFail::NoInitializerList => self.diag(DiagId::sema_auto_init_list_deduction, lbrace),
            AutoFail::Conflict(a, b, _) => {
                self.diag(DiagId::sema_auto_inconsistent_deduction, lbrace).diff_args(self, a, b)
            }
            AutoFail::FromInitList => self
                .diag(DiagId::sema_auto_var_deduction_failure_from_init_list, loc)
                .arg(name)
                .arg(self.ty_arg(declared)),
            AutoFail::DecltypeAutoList => {
                self.diag(DiagId::sema_decltype_auto_initializer_list, lbrace)
            }
        };
        self.emit(msg);
        None
    }

    /// [temp.deduct.call]/6 for a placeholder's initializer items: every
    /// member of an overload set deduces `auto`, so nothing is deduced (a
    /// placeholder in a function declarator selecting one member is not
    /// implemented) -- except that a set of one non-template function
    /// deduces from it, explicit template arguments ignored (clang's
    /// `ResolveOverloadForDeduction`; only typo correction builds one, and
    /// the initialization then fails against the deduced type).
    fn resolve_single_overloads(&mut self, items: &mut [Option<ExprId>]) {
        for it in items.iter_mut().flatten() {
            if let Some((_, d, _)) = self.single_overload_candidate(*it) {
                let ty = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
                let at = self.ast.exprs.get(*it).loc();
                *it = self.builder().decl_ref(
                    d,
                    ty,
                    at,
                    None,
                    kiln_ast::expr::NonOdrUse::None,
                    kiln_ast::expr::ExprFlags::NONE,
                );
            }
        }
    }

    /// clang's `err_auto_var_init_paren_braces`: a direct initializer
    /// whose only element is itself braced, `auto x({1});` (0) or
    /// `auto x{{1}};` (1), a type-dependent one included.
    fn auto_paren_braces(&self, init: &Initializer, direct: bool) -> Option<usize> {
        match init {
            Initializer::Paren(es, ..) if es.len() == 1 => {
                (self.ast.exprs.get(es[0]).kind() == ExprKind::InitListExpr).then_some(0usize)
            }
            Initializer::List(l) if direct && l.items.len() == 1 => {
                let it = &l.items[0];
                (it.designator.is_empty() && matches!(it.value, crate::init::InitValue::List(_)))
                    .then_some(1usize)
            }
            _ => None,
        }
    }

    /// Reports placeholder-deduction failure `fail` of init-capture `name`
    /// in clang's `err_init_capture_*` wording; false for a failure with
    /// no capture form (reported as for a variable).
    fn report_init_capture_auto_fail(
        &mut self,
        fail: crate::templ::auto::AutoFail,
        name: &str,
        loc: Loc,
        lbrace: Loc,
    ) -> bool {
        use crate::templ::auto::AutoFail;
        let msg = match fail {
            AutoFail::Incompatible(e) => self
                .diag(DiagId::sema_init_capture_deduction_failure, loc)
                .arg(name)
                .arg(self.ty_arg(self.ast.exprs.get(e).ty())),
            AutoFail::Multiple(at) => {
                self.diag(DiagId::sema_init_capture_multiple_expressions, at).arg(name)
            }
            AutoFail::Empty => self.diag(DiagId::sema_init_capture_no_expression, lbrace).arg(name),
            AutoFail::FromInitList => {
                self.diag(DiagId::sema_init_capture_deduction_failure_from_init_list, loc).arg(name)
            }
            AutoFail::ParenBraces(nested) => {
                self.diag(DiagId::sema_init_capture_paren_braces, lbrace).arg(name).arg(nested)
            }
            _ => return false,
        };
        self.emit(msg);
        true
    }

    /// A `constexpr` variable's initializer must be a constant expression
    /// ([dcl.constexpr]/10); its value is recorded.
    pub(crate) fn check_constexpr_init(&mut self, v: DeclId, e: ExprId) {
        if self.ast.decls.begin_eval(v).is_err() {
            return;
        }
        // clang reports at the variable (`CheckCompleteVariableDeclaration`).
        let loc = self.ast.decls.get(v).loc();
        if self.ast.decls.get(v).has(DeclFlags::INVALID) {
            self.ast.decls.finish_eval(v, None);
            return;
        }
        if self.has_errors_in(e)
            || self.expr_is_value_dependent(e)
            || self.ast.decls.get(v).ty().is_some_and(|t| self.is_dependent_type(t))
        {
            // A dependent initializer is checked at instantiation.
            self.ast.decls.finish_eval(v, None);
            return;
        }
        match self.eval_const(e, EvalContext::init(v, loc)) {
            Ok(cv) => {
                let rej = self.last_eval_rejected();
                self.ast.decls.finish_eval(v, Some(cv));
                self.note_var_eval_rejected(v, rej);
                self.report_early_odr_uses(v);
                self.module_check_constexpr_exposure(v, cv);
            }
            Err(_) if self.refers_to_invalid_var(e) => self.ast.decls.finish_eval(v, None),
            Err(mut f) => {
                self.ast.decls.finish_eval(v, None);
                let name = self.name_for_diagnostic(v);
                let at = Self::fold_lone_invalid(&mut f, loc);
                let id = if f.kind == kiln_oven::FailKind::Destruction {
                    DiagId::sema_constexpr_var_requires_const_destruction
                } else {
                    DiagId::sema_constexpr_var_non_constant
                };
                let msg = self.diag(id, at).arg(name);
                let msg = Self::with_failure_notes(msg, f);
                // The variable's declarator-id (spec/diag.md §10.6).
                let msg = self.about_decl(msg, v);
                self.emit(msg);
            }
        }
    }

    /// [expr.const]/2: a potentially-constant variable is usable in
    /// constant expressions only from its initializing declaration on, so
    /// the value of a namespace-scope `const` integral or enumeration
    /// variable is fixed where its initializer is: one that reads a
    /// variable whose initializer is not yet seen (`extern const int a;
    /// const int b = a; const int a = 1;`) stays not constant, rather than
    /// being folded from a later definition at the point of use. Silent
    /// (the variable may never be used in a constant expression); clang's
    /// `CheckCompleteVariableDeclaration` caches the same evaluation.
    fn fix_const_int_init(&mut self, v: DeclId, e: ExprId) {
        let vn = *self.ast.decls.get(v);
        let Some(ty) = vn.ty() else { return };
        let q = self.ast.types.effective_quals(ty);
        let c = self.ast.types.canonical(ty);
        if !q.is_const()
            || q.is_volatile()
            || !(self.ast.types.is_integral(c) || self.ast.types.as_enum(c).is_some())
            || vn.has(DeclFlags::INVALID)
            || !self.has_static_storage(v)
            || self.is_dependent_type(ty)
            || self.has_errors_in(e)
            || self.expr_is_value_dependent(e)
            || self.ast.decls.begin_eval(v).is_err()
        {
            return;
        }
        match self.fold_constant_init(e, v) {
            Some(cv) => {
                let rej = self.last_eval_rejected();
                if rej == 0 {
                    self.ast.decls.finish_eval(v, Some(cv));
                } else if self.clang_compat >= 22 {
                    // At compat >= 22, an initializer that relied on rejected
                    // behaviour (e.g. out-of-range unscoped enum conversion) is
                    // NOT a constant initializer (clang 22
                    // `CheckCompleteVariableDeclaration`, WP-3787): record
                    // `NotConstant` so `static_assert` rejects it.
                    self.ast.decls.finish_eval(v, None);
                } else {
                    // At compat < 22, keep the constant value (matching clang 19)
                    // and record its reliance bits on the AST for checked silent
                    // folds.
                    self.ast.decls.finish_eval(v, Some(cv));
                    self.note_var_eval_rejected(v, rej);
                }
            }
            None => self.ast.decls.finish_eval(v, None),
        }
    }

    /// Remembers where `constinit` was written on `v`.
    pub(crate) fn record_constinit(&mut self, v: DeclId, ds: &DeclSpec) {
        if let Some(at) = ds.constinit
            && self.ast.decls.var(v).is_some_and(|x| x.spec.is_constinit())
        {
            self.constinit_locs.insert(v, at);
        }
    }

    /// [dcl.constinit]/1: `constinit` on a redeclaration of `prev`'s
    /// variable is too late once an earlier declaration initialized it
    /// (clang `mergeDeclAttributes` with `diagnoseMissingConstinit`, the
    /// specifier form of `err_constinit_added_too_late`; WP-1834). Not when
    /// an earlier declaration already has `constinit` or the
    /// `require_constant_initialization` attribute (clang compares only
    /// whether the two have a `ConstInitAttr`). The initializing
    /// declaration is the one with an initializer, else the definition
    /// (clang `VarDecl::getInitializingDeclaration`). Whether it was
    /// reported: the specifier is then dropped.
    pub(crate) fn constinit_added_too_late(&mut self, prev: DeclId, ds: &DeclSpec) -> bool {
        let Some(at) = ds.constinit else { return false };
        let earlier: Vec<DeclId> = self.ast.redecls_of(prev).take(4096).collect();
        if earlier.iter().any(|&r| {
            self.constinit_locs.contains_key(&r)
                || self.find_attr(r, AttrKind::REQUIRE_CONSTANT_INIT).is_some()
        }) {
            return false;
        }
        let with_init = |s: &Self, r: DeclId| s.ast.decls.var(r).is_some_and(|x| x.init.is_some());
        let Some(init) = earlier
            .iter()
            .copied()
            .find(|&r| with_init(self, r))
            .or_else(|| earlier.iter().copied().find(|&r| self.ast.is_var_definition(r)))
        else {
            return false;
        };
        let here =
            self.diag(DiagId::note_constinit_add_specifier_here, self.ast.decls.get(init).loc());
        let msg = self.diag(DiagId::sema_constinit_added_too_late, at).with_note(here);
        self.emit(msg);
        true
    }

    /// The declaration of `v`'s entity that has `constinit`, and where
    /// (in its pattern, for an instantiated one).
    pub(crate) fn constinit_of(&self, v: DeclId) -> Option<(DeclId, Loc)> {
        let (d, mut at) = if let Some(&at) = self.constinit_locs.get(&v) {
            (v, at)
        } else {
            self.ast.decls.redecl(v)?;
            self.ast.redecls_of(v).find_map(|d| self.constinit_locs.get(&d).map(|&at| (d, at)))?
        };
        let mut x = d;
        while let Some(p) = self.ast.instantiated_from(x) {
            if let Some(&pat) = self.constinit_locs.get(&p) {
                at = pat;
            }
            x = p;
        }
        Some((d, at))
    }

    /// [dcl.constinit]/2: the initializing declaration of a `constinit`
    /// variable has a constant initializer (clang
    /// `CheckCompleteVariableDeclaration`). Only the initialization is
    /// evaluated, and its value is not made usable in constant
    /// expressions; destruction is not checked. Whether `v` is `constinit`
    /// and its initializer was found to be a constant initializer.
    pub(crate) fn check_constinit(&mut self, v: DeclId) -> bool {
        let vn = *self.ast.decls.get(v);
        if vn.kind() != DeclKind::Var || vn.has(DeclFlags::INVALID) {
            return false;
        }
        let Some((c, at)) = self.constinit_of(v) else {
            // clang's attribute form (WP-954).
            return self.check_require_constant_init(v);
        };
        let loc = vn.loc();
        if c != v {
            let name = self.decl_name(v);
            let note = self.diag(DiagId::note_constinit_missing_here, at);
            let msg = self.diag(DiagId::sema_missing_constinit, loc).arg(name).with_note(note);
            self.emit(msg);
        }
        let Some(e) = self.ast.decls.var(v).and_then(|x| x.init) else { return false };
        if self.has_errors_in(e)
            || self.expr_is_value_dependent(e)
            || vn.ty().is_some_and(|t| self.is_dependent_type(t))
        {
            return false;
        }
        if let Err(mut f) = self.eval_const(e, EvalContext::init(v, loc)) {
            if f.kind == kiln_oven::FailKind::Destruction {
                return true;
            }
            let err_at = Self::fold_lone_invalid(&mut f, loc);
            let note = self.diag(DiagId::note_constinit_specified_here, at);
            let msg = self.diag(DiagId::sema_constinit_non_constant, err_at).with_note(note);
            let msg = Self::with_failure_notes(msg, f);
            // The variable's declarator-id (spec/diag.md §10.6).
            let msg = self.about_decl(msg, v);
            self.emit(msg);
            return false;
        }
        true
    }

    /// [dcl.constexpr]/6: a `constexpr` variable has a literal type
    /// ([basic.types.general]/10). clang checks it as soon as the type is
    /// known (`CheckVariableDeclarationType`: at the declarator, or after
    /// deducing a placeholder), reports `RequireLiteralType`'s notes and
    /// marks the variable invalid, so its initializer initializes nothing.
    /// False after a diagnostic.
    pub(crate) fn check_constexpr_var_literal(&mut self, v: DeclId) -> bool {
        let vn = *self.ast.decls.get(v);
        if vn.has(DeclFlags::INVALID) {
            return true;
        }
        // `RequireLiteralType` first requires a complete type, which
        // instantiates a class template specialization ([temp.inst]/2).
        if self.ast.decls.var(v).is_some_and(|x| x.spec.is_constexpr())
            && let Some(q) = vn.ty()
            && !self.is_error_type(q)
            && !self.is_dependent_type(q)
        {
            let _ = self.require_complete_silent(self.base_element(q), vn.loc());
        }
        if !self.constexpr_var_non_literal(v) {
            return true;
        }
        let q = vn.ty().unwrap_or(QualType::ERROR);
        let msg = self.diag(DiagId::sema_constexpr_var_non_literal, vn.loc()).arg(self.ty_arg(q));
        let msg = self.with_non_literal_notes(msg, q);
        self.emit(msg);
        self.invalidate(v);
        false
    }

    /// [dcl.constexpr]/4 (clang `CheckConstexprFunctionDefinition`, which
    /// applies it to every non-static member function): a `constexpr`
    /// member function defined outside an instantiation, in a class with
    /// virtual bases, is an error with a note per virtual base; the
    /// function is invalid. Before C++26 only (P3533R2).
    pub(crate) fn check_constexpr_virtual_base(&mut self, f: DeclId) {
        let kind = self.kind_of(f);
        let member = matches!(
            kind,
            DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
        );
        // P3533R2 lifts the restriction in C++26.
        if !member
            || self.std >= kiln_lex::Std::Cxx26
            || self.is_static_method(f)
            || !self.inst.stack.frames.is_empty()
            || self.ast.decls.get(f).has(DeclFlags::INVALID)
            || !self
                .ast
                .decls
                .function(f)
                .is_some_and(|x| x.spec.constexpr_kind() != ConstexprKind::None)
        {
            return;
        }
        let Some(class) = self.ast.decls.get(f).ctx() else { return };
        let Some(def) = self.ast.definition(class) else { return };
        if !self.defn_bits(def).contains(DefinitionBits::HAS_VIRTUAL_BASES) {
            return;
        }
        let vbases = self.virtual_bases(def);
        if vbases.is_empty() {
            return;
        }
        let tag = self.ast.decls.record(def).map_or(0, |r| 2 * u8::from(r.tag == TagKind::Class));
        let mut msg = self
            .diag(DiagId::sema_constexpr_virtual_base, self.ast.decls.get(f).loc())
            .arg(u8::from(kind == DeclKind::CXXConstructor))
            .arg(tag)
            .arg(u8::from(vbases.len() != 1));
        for (_, b) in vbases {
            msg = msg.with_note(self.diag(DiagId::note_constexpr_virtual_base_here, b.loc));
        }
        self.emit(msg);
        self.invalidate(f);
    }

    /// Whether `v` is a `constexpr` variable of a known, complete
    /// non-literal type ([`Sema::check_constexpr_var_literal`]).
    fn constexpr_var_non_literal(&self, v: DeclId) -> bool {
        if !self.ast.decls.var(v).is_some_and(|x| x.spec.is_constexpr()) {
            return false;
        }
        let Some(q) = self.ast.decls.get(v).ty() else { return false };
        if self.is_error_type(q) || self.is_dependent_type(q) || self.contains_undeduced_auto(q) {
            return false;
        }
        if let Some(r) = self.ast.types.as_record(self.base_element(q)) {
            // An incomplete class is diagnosed as such.
            let complete = self
                .ast
                .definition(r)
                .and_then(|d| self.ast.decls.record(d))
                .is_some_and(|x| x.defn.contains(DefinitionBits::COMPLETE));
            if !complete {
                return false;
            }
        }
        !self.is_literal_type(q)
    }

    pub(crate) fn has_errors_in(&self, e: ExprId) -> bool {
        self.ast.exprs.get(e).kind() == ExprKind::RecoveryExpr
            || self.is_error_type(self.ast.exprs.get(e).ty())
    }

    /// Whether `e` names a variable whose declaration is invalid (a
    /// variable template specialization whose initializer failed to
    /// instantiate), directly or through the initializer of a variable
    /// it names: clang's `DeclRefExpr` error dependence, which silences
    /// the "not a constant expression" diagnostics that would follow the
    /// error already reported. Asked only after an evaluation failed; the
    /// walk is bounded.
    pub(crate) fn refers_to_invalid_var(&self, e: ExprId) -> bool {
        let mut stack = vec![e];
        let mut seen = kiln_source::fx::FxHashSet::default();
        let mut budget = 1usize << 14;
        while let Some(x) = stack.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            if self.ast.exprs.get(x).kind() == ExprKind::DeclRefExpr {
                let d = self.ast.exprs.decl(x);
                let n = self.ast.decls.get(d);
                if n.kind() == DeclKind::Var && seen.insert(d) {
                    if n.has(DeclFlags::INVALID) {
                        return true;
                    }
                    // A failed default initialization's recovery
                    // initializer ([`Sema::check_class_default_init`]).
                    if self
                        .ast
                        .decls
                        .var(d)
                        .and_then(|v| v.init)
                        .is_some_and(|i| self.ast.exprs.get(i).kind() == ExprKind::RecoveryExpr)
                    {
                        return true;
                    }
                    if let Some(init) = self.ast.decls.var(d).and_then(|v| v.init) {
                        stack.push(init);
                    }
                }
                continue;
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        false
    }

    /// A variable declared without an initializer ([dcl.init]/7).
    pub fn act_on_uninit(&mut self, v: DeclId) {
        let var_place = self.decl_type_performer(v);
        let pushed = if var_place.is_placed() || !self.has_open_declared_performer() {
            self.push_selection_place(Some(var_place))
        } else {
            false
        };
        self.act_on_uninit_checked(v);
        self.pop_selection_place(pushed);
    }

    fn act_on_uninit_checked(&mut self, v: DeclId) {
        // A non-defining redeclaration of an already-initialized explicit
        // specialization reuses the existing `DeclId` (WP-3892): do not
        // default-initialize or re-check it.
        if self.ast.decls.var(v).is_some_and(|x| x.init.is_some()) {
            self.lambda_mangle.var = None;
            self.initializing = None;
            return;
        }
        self.check_cleanup_deduced(v);
        // clang `ActOnUninitializedDecl`: a `loader_uninitialized`
        // variable is not default-initialized (WP-813).
        if self.has_loader_uninitialized(v) {
            self.check_loader_uninitialized_ctor(v);
            self.lambda_mangle.var = None;
            self.initializing = None;
            self.clang_section_var(v);
            self.check_consteval_only_var(v);
            return;
        }
        self.act_on_uninit_inner(v);
        self.note_uninit_var(v);
        let constinit_ok = if self.ast.is_var_definition(v) {
            self.check_static_tls(v, None);
            let ok = self.check_constinit(v);
            self.settle_static_init(v);
            self.clang_section_var(v);
            self.unify_var_section(v);
            ok
        } else {
            false
        };
        self.report_deferred_immediates(v, constinit_ok);
        self.check_consteval_only_var(v);
    }

    fn act_on_uninit_inner(&mut self, v: DeclId) {
        self.lambda_mangle.var = None;
        // [class.static.data]/3: the default-initialization of an
        // out-of-line static data member definition is in the scope of
        // its class too, so its constructor's access is checked as from
        // a member (`F<int> F<int>::inst;` with a private default
        // constructor, as in real code).
        self.default_init_var(v);
        self.initializing = None;
    }

    /// [dcl.constexpr]/1: a constexpr variable declaration shall be a
    /// definition (`extern constexpr int m;`); clang
    /// `ActOnUninitializedDecl` reports it first and stops. An in-class
    /// static data member is inline, so a definition (C++17). Before
    /// C++17 an in-class `constexpr` static data member is not a
    /// definition, and C++11 [class.static.data]/3 requires its
    /// brace-or-equal-initializer instead (clang
    /// `err_constexpr_static_mem_var_requires_init`). Whether `v` was
    /// diagnosed (and marked invalid).
    fn constexpr_decl_not_definition(&mut self, v: DeclId) -> bool {
        let vn = *self.ast.decls.get(v);
        if vn.kind() == DeclKind::Var
            && !vn.has(DeclFlags::INVALID)
            && self.std < kiln_lex::Std::Cxx17
            && !self.inst.deferring_init
            && self.ast.decls.var(v).is_some_and(|x| x.spec.is_constexpr() && x.init.is_none())
            && !self.ast.is_var_definition(v)
            && (self.ast.is_in_class_static(v) || self.ast.is_member_spec_declaration(v))
        {
            // clang words it "declaration of constexpr static data member
            // requires an initializer"; a new id would change the PCH schema.
            let msg = self.diag(DiagId::sema_constexpr_var_decl_not_definition, vn.loc());
            self.emit(msg);
            self.invalidate(v);
            return true;
        }
        let bad = vn.kind() == DeclKind::Var
            && !vn.has(DeclFlags::INVALID)
            && self.ast.decls.var(v).is_some_and(|x| x.spec.is_constexpr())
            && !self.ast.is_in_class_static(v)
            && !self.ast.is_member_spec_declaration(v)
            && !self.ast.redundant_constexpr_member_redecl(v)
            && !self.ast.is_var_definition(v);
        if bad {
            self.error(DiagId::sema_constexpr_var_decl_not_definition, vn.loc());
            self.invalidate(v);
        }
        bad
    }

    /// Whether `v`, outside its class, redeclares a static data member
    /// whose in-class declaration has the initializer (nothing to
    /// default-initialize). [depr.static.constexpr]: a redundant
    /// out-of-class redeclaration of an inline static data member
    /// initialized in its class is reported when it is `constexpr`.
    fn out_of_class_static_redecl(&mut self, v: DeclId) -> bool {
        if self.ast.is_in_class_static(v) {
            return false;
        }
        // Only a redeclaration of a static data member (semantically in
        // its class) can find its in-class declaration; a namespace-scope
        // variable's previous declarations are not walked for it
        // (WP-1076).
        let member = self.ast.decls.get(v).ctx().is_some_and(|c| {
            matches!(
                self.kind_of(c),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            )
        });
        let in_class = member
            .then(|| {
                self.ast.redecls_of(v).find(|&x| {
                    x != v && self.ast.is_in_class_static(x) && self.ast.is_var_definition(x)
                })
            })
            .flatten();
        if let Some(x) = in_class {
            if self.ast.decls.var(x).is_some_and(|y| y.spec.is_constexpr()) {
                let loc = self.ast.decls.get(v).loc();
                self.error(DiagId::sema_redundant_constexpr_static_def, loc);
            }
            return true;
        }
        // [class.static.data]/4: the definition of a `const` static data
        // member initialized in its class has no initializer.
        member
            && self
                .ast
                .redecls_of(v)
                .any(|x| x != v && self.ast.decls.var(x).is_some_and(|y| y.init.is_some()))
    }

    /// [dcl.init.general]/6.3: default-initializing a `std::meta::info`
    /// (or, /6.2, each element of an array of them) zero-initializes it,
    /// /5.1: the null reflection; /7.1: the type is
    /// const-default-constructible, so a `const` or `constexpr` one needs
    /// no initializer and is a constant. The variable gets an implicit
    /// value-initialization, which the Oven, codegen and the snapshot
    /// paths already carry (WP-1462).
    fn default_init_info_var(&mut self, v: DeclId, ty: QualType, constexpr: bool) {
        let init = self.builder().implicit_value_init(ty);
        let _ = self.builder().set_var_init(v, init);
        if constexpr {
            self.check_constexpr_init(v, init);
        }
    }

    /// Where the default-initialization of variable `v` is: at `v`; for an
    /// implicit variable template specialization at the definition it is
    /// instantiated from, which follows `v`'s own location when `v` was used
    /// before it (clang makes a second declaration there, WP-5674).
    fn uninit_var_loc(&self, v: DeclId) -> Loc {
        let at = if self.is_implicit_var_spec(v) {
            self.ast.spec_info(v).map(|(_, i)| i.from).filter(|&f| self.ast.decls.var(f).is_some())
        } else {
            None
        };
        self.ast.decls.get(at.unwrap_or(v)).loc()
    }

    fn default_init_var(&mut self, v: DeclId) {
        if self.ast.decls.decomp_bindings(v).is_some() {
            self.decomposition_requires_init(v);
            return;
        }
        if self.c_tentative_uninit(v) {
            return;
        }
        let vn = *self.ast.decls.get(v);
        if self.constexpr_decl_not_definition(v)
            || vn.kind() != DeclKind::Var
            || self.uninit_array_or_reference(v)
            || vn.has(DeclFlags::INVALID)
            || self.is_member_spec_declaration(v)
        {
            return;
        }
        // An in-class static data member declaration is not a definition
        // ([class.static.data]/3): its type may be incomplete.
        if self.ast.is_in_class_static(v)
            && !self.ast.is_var_definition(v)
            && !self.is_spec_of_out_of_line_def(v)
        {
            // But it cannot deduce a class type without an initializer.
            if let Some(ty) = vn.ty()
                && self.is_ctad_placeholder(ty)
            {
                let _ = self.ctad_uninit(v, ty, vn.loc());
            }
            return;
        }
        if self.out_of_class_static_redecl(v) {
            return;
        }
        let spec = self.ast.decls.var(v).map(|x| x.spec).unwrap_or_default();
        let ty = vn.ty().unwrap_or(QualType::ERROR);
        let loc = self.uninit_var_loc(v);
        let name = self.name_for_diagnostic(v);
        let Some(ty) = self.ctad_uninit(v, ty, loc) else { return };
        // [temp.res.general]/6: checked when instantiated.
        if self.is_error_type(ty) || self.ast.types.is_dependent(ty) {
            return;
        }
        if self.contains_undeduced_auto(ty) {
            // [dcl.spec.auto.general]/4 (clang `err_auto_var_requires_init`).
            // During instantiation the pattern had an initializer whose
            // substitution failed (already reported).
            self.invalidate(v);
            if !self.inst.stack.is_empty() {
                return;
            }
            // clang passes the declaration's name here, not the
            // declaration: a specialization prints without its arguments.
            let name = self.decl_name(v);
            let msg =
                self.diag(DiagId::sema_auto_var_requires_init, loc).arg(name).arg(self.ty_arg(ty));
            self.emit(msg);
            return;
        }
        // [dcl.link]/8: the declaration directly contained in a braceless
        // linkage specification (`extern "C" int x[];`) is one, as `extern`.
        let declaration_only = (spec.storage() == VarStorage::Extern
            || self.ast.decls.is_single_line_linkage(v))
            && !self.ast.has_own_selectany(v);
        if self.ast.types.is_reference(ty) {
            if !declaration_only {
                // Repeats the template definition's report (WP-318).
                let msg = self.diag(DiagId::sema_reference_var_requires_init, loc).arg(name);
                self.emit(msg.per_instantiation());
            }
            return;
        }
        if declaration_only {
            return;
        }
        if self.uninit_incomplete(v, ty, loc) {
            return;
        }
        // [class.abstract]/3 for a class template specialization the
        // declarator could not yet tell to be abstract: now instantiated
        // (clang `ActOnUninitializedDecl`'s `RequireNonAbstractType`, of
        // the base element type).
        let abs = if self.ast.types.is_array(ty) { self.base_element(ty) } else { ty };
        if self.require_non_abstract(loc, abs, crate::class::AbstractUse::Variable) {
            self.invalidate(v);
            return;
        }
        let quals = self.ast.types.effective_quals(ty);
        let elem = self.base_element(ty);
        if !self.is_c() && self.is_meta_info(elem) {
            self.default_init_info_var(v, ty, spec.is_constexpr());
            return;
        }
        if spec.is_constexpr() {
            // [dcl.constexpr]/6: a default-initialized `constexpr` object
            // of class type is initialized by its default constructor,
            // which must be a constant expression; anything else has no
            // initializer at all.
            if self.element_class(elem).is_some() {
                let errors = self.diags.error_count();
                self.check_class_default_init(v, ty, loc);
                if self.diags.error_count() > errors {
                    return;
                }
                if let Some(init) = self.ast.decls.var(v).and_then(|x| x.init) {
                    self.check_constexpr_init(v, init);
                }
                return;
            }
            let msg = self.diag(DiagId::sema_constexpr_var_non_constant, loc).arg(name);
            let msg = self.about_decl(msg, v);
            self.emit(msg);
            return;
        }
        if self.is_c() {
            // C: an object without an initializer is valid, const or not
            // ([6.7.9]/10).
        } else if self.element_class(elem).is_some() {
            // [dcl.init.general]/7–8, [class.dtor]/15 (WP-067a).
            self.check_class_default_init(v, ty, loc);
        } else if quals.is_const() {
            let msg = self.diag(DiagId::sema_default_init_const, loc).arg(self.ty_arg(ty));
            self.emit(msg);
        }
    }

    /// clang's `ActOnUninitializedDecl` checks before it stops at an
    /// invalid declaration or a dependent type, for a variable definition
    /// without an initializer: an array of unknown bound ([dcl.array]/5,
    /// "definition of variable with array type needs an explicit size or
    /// an initializer"; a `constexpr` one is "must be initialized by a
    /// constant expression"), which makes it invalid; and, for an invalid
    /// variable, a reference type, so `S::name &r;` with no `S::name`
    /// (whose type recovers to `int`, [dcl.type.simple]) reports
    /// "declaration of reference variable 'r' requires an initializer"
    /// after "no type named 'name' in 'S'" (WP-308); and, for a dependent
    /// reference type, `T &r;` in a template pattern reports at the
    /// definition (clang checks the reference before it stops at a
    /// dependent type) and again, with the instantiation note, for each
    /// instantiation (WP-318). True if it reported.
    fn uninit_array_or_reference(&mut self, v: DeclId) -> bool {
        let vn = *self.ast.decls.get(v);
        let Some(ty) = vn.ty() else { return false };
        let loc = self.uninit_var_loc(v);
        let spec = self.ast.decls.var(v).map(|x| x.spec).unwrap_or_default();
        if spec.storage() == VarStorage::Extern
            || !self.ast.is_var_definition(v)
            || self.is_error_type(ty)
            || self.contains_undeduced_auto(ty)
        {
            return false;
        }
        if matches!(self.ast.types.canonical_view(ty), TypeView::IncompleteArray(_)) {
            let msg = if spec.is_constexpr() {
                let name = self.name_for_diagnostic(v);
                let msg = self.diag(DiagId::sema_constexpr_var_non_constant, loc).arg(name);
                self.about_decl(msg, v)
            } else {
                self.diag(DiagId::sema_typecheck_incomplete_array_needs_initializer, loc)
            };
            self.emit(msg);
            self.invalidate(v);
            return true;
        }
        if !self.ast.types.is_reference(ty)
            || !(vn.has(DeclFlags::INVALID) || self.ast.types.is_dependent(ty))
        {
            return false;
        }
        let name = self.decl_name(v);
        let msg = self.diag(DiagId::sema_reference_var_requires_init, loc).arg(name);
        self.emit(msg);
        true
    }

    // -- function definitions ----------------------------------------------------

    /// [except.spec]/5 at the definition of a templated class
    /// (clang `CheckEquivalentExceptionSpec` from `MergeFunctionDecl`,
    /// which runs for a friend of a dependent context too): the function
    /// of namespace `ns` that non-dependent unqualified friend `new`
    /// redeclares, found as for a friend of a non-templated class. The
    /// friend stays out of its redeclaration chain until instantiated.
    /// The instantiation's own check repeats what was reported here,
    /// which deduplication drops (spec/diag.md §7.4) unless a
    /// `noexcept(expr)` was compared again (`per_instantiation_exc`).
    fn pattern_friend_prev(&mut self, ns: DeclId, dname: DeclName, new: NewFn) -> Option<DeclId> {
        let found: Vec<DeclId> = self
            .redecl_candidates(ns, dname, &new)
            .into_iter()
            .filter(|&(x, f)| {
                !f.contains(LookupFlags::VIA_INLINE)
                    && !self.is_dependent_friend_fn(x)
                    && self.kind_of(x) != DeclKind::UsingShadow
            })
            .map(|(x, _)| x)
            .collect();
        self.pick_pattern_friend_prev(&found, new)
    }

    /// The declaration of `found` that a friend of a templated class's
    /// pattern, `new`, redeclares: the one `pick_prev_function` picks, if
    /// its type is `new`'s up to the exception specification.
    fn pick_pattern_friend_prev(&mut self, found: &[DeclId], new: NewFn) -> Option<DeclId> {
        let p = self.pick_prev_function(found, new)?;
        let pty = self.ast.decls.get(p).ty()?;
        self.same_ignoring_exc_spec(pty, new.ty).then_some(p)
    }

    /// A namespace friend template may depend only on its own parameters.
    /// Compare it to the namespace candidates with read-only depth shifting,
    /// leaving the semantic redeclaration for instantiation (WP-5193).
    pub(crate) fn pattern_friend_template_candidate(
        &mut self,
        f: DeclId,
        t: DeclId,
    ) -> Option<DeclId> {
        let d = self.ast.decls.get(f);
        let ns = d.ctx()?;
        if d.has(DeclFlags::INVALID)
            || !matches!(self.kind_of(ns), DeclKind::Namespace | DeclKind::TranslationUnit)
        {
            return None;
        }
        let name = d.name();
        let cands: Vec<DeclId> = self
            .ast
            .lookup_local(ns, name)
            .iter_with_inline()
            .filter(|&(x, via_inline)| {
                !via_inline
                    && self.kind_of(x) == DeclKind::FunctionTemplate
                    && !self.is_dependent_friend_fn(x)
            })
            .map(|(x, _)| x)
            .collect();
        if cands.is_empty() {
            return None;
        }
        let head = self.ast.template_info(t)?.params;
        let requires = self.ast.templates.trailing_requires.get(f).copied();
        let lexical = self.ast.decls.lexical_ctx(f);
        if self.constraints_name_enclosing(head, requires, lexical) {
            return None;
        }
        let source_depth = self.ast.templates.param_list(head).depth;
        let ty = d.ty()?;
        let new = NewFn {
            ty,
            head: Some(head),
            requires,
            enable_if: self.enable_if_list_of(f),
            is_static: false,
            member_using: false,
            pass_object_size: !self.ast.pass_object_size_params(f).is_empty(),
            explicit_object: self.has_explicit_object(f),
        };
        let mut invalid = None;
        for &cand in cands.iter().rev() {
            let Some(p) = self.pattern_of(cand).map(|p| self.ast.latest(p)) else { continue };
            let Some(old_head) = self.ast.template_info(cand).map(|i| i.params) else { continue };
            let target_depth = self.ast.templates.param_list(old_head).depth;
            let shift = kiln_ast::types::DepthShift::new(target_depth, source_depth);
            if self.fn_corresponds_shifted(p, Some(old_head), new, shift) {
                if self.ast.decls.get(p).has(DeclFlags::INVALID) {
                    invalid = invalid.or(Some((p, shift)));
                    continue;
                }
                let pty = self.ast.decls.get(p).ty()?;
                return self
                    .same_ignoring_exc_spec_shifted(pty, ty, shift)
                    .then(|| self.ast.described_template(p))
                    .flatten();
            }
        }
        let (p, shift) = invalid?;
        let pty = self.ast.decls.get(p).ty()?;
        self.same_ignoring_exc_spec_shifted(pty, ty, shift)
            .then(|| self.ast.described_template(p))
            .flatten()
    }

    /// Whether function (template) `f` is a friend declared in a
    /// templated class: it is a pattern that only declares the function
    /// when the class is instantiated ([temp.inst]/4, [temp.friend]), so
    /// another friend declaration does not redeclare it and two such
    /// definitions are not a redefinition before then (libc++ `expected` and its `void` partial
    /// specialization both define `operator==(const expected&, const
    /// unexpected<_E2>&)`; clang's `CheckForFunctionRedefinition`).
    pub(crate) fn is_dependent_friend_fn(&self, f: DeclId) -> bool {
        let f = if self.kind_of(f) == DeclKind::FunctionTemplate {
            self.pattern_of(f).unwrap_or(f)
        } else {
            f
        };
        self.ast.decls.get(f).misc().friend() != FriendKind::None
            && self.in_templated_class(self.ast.decls.lexical_ctx(f))
    }

    /// Whether function (template) `f` is a friend declared in a templated
    /// class that redeclaration lookup does not see: the first declaration
    /// of its entity (keying it or not), or one linked off the group of
    /// such a friend of another templated class whose chain is that friend
    /// alone: a declaration outside a pattern keyed by the friend heads its
    /// own chain (`Ast::link_after_pattern_friend`) and is found instead
    /// (WP-5134). A friend that redeclares an earlier function stands for
    /// that function.
    pub(crate) fn is_undeclared_pattern_friend_fn(&self, f: DeclId) -> bool {
        if !self.is_dependent_friend_fn(f) {
            return false;
        }
        let first = self.ast.first(f);
        first == f || (self.is_dependent_friend_fn(first) && self.ast.latest(first) == first)
    }

    /// Result of matching a namespace-qualified friend function (template)
    /// against declarations in its qualifier namespace and inline namespaces.
    fn match_qualified_ns_friend(
        &mut self,
        q: DeclId,
        dname: DeclName,
        new_fn: NewFn,
        class: DeclId,
        loc: Loc,
    ) -> QualifiedFriendMatch {
        // [namespace.udecl]/10, [dcl.meaning.general]/2: a qualified friend
        // in a namespace searches direct/inline-namespace declarations and
        // hidden friends, never namespaces nominated by using-directives;
        // cannot befriend the target of a using-declaration; and all
        // corresponding declarations must have the same target scope
        // (WP-3806, WP-3825).
        let raw = self.lookup_in_dn(q, dname, LookupKind::Ordinary).found;
        let mut visible: Vec<DeclId> = Vec::new();
        let mut direct: Vec<DeclId> = Vec::new();
        let mut direct_matches: Vec<(DeclId, DeclId)> = Vec::new();
        let mut seen_firsts: Vec<DeclId> = Vec::new();
        for &x in &raw {
            if self.kind_of(x) == DeclKind::UsingShadow {
                if direct_matches.is_empty()
                    && let Some(t) = self.friend_shadow_matches(x, Some(new_fn))
                {
                    self.emit_friend_using_target(x, t, loc);
                    return QualifiedFriendMatch::Diagnosed;
                }
                continue;
            }
            visible.push(x);
            if self.is_undeclared_pattern_friend_fn(x) {
                continue;
            }
            if self.clang_compat < 22
                && (self.missing_typename_fns.contains(&x)
                    || self.pattern_of(x).is_some_and(|p| self.missing_typename_fns.contains(&p)))
            {
                continue;
            }
            direct.push(x);
            if let Some(m) = self.corresponding_valid_fn(x, new_fn) {
                let first = self.ast.first(m);
                if !seen_firsts.contains(&first) {
                    seen_firsts.push(first);
                    direct_matches.push((x, m));
                }
            }
        }
        let mut hidden: Vec<DeclId> = self
            .redecl_candidates(q, dname, &new_fn)
            .into_iter()
            .filter(|&(x, _)| {
                self.kind_of(x) != DeclKind::UsingShadow && !self.is_dependent_friend_fn(x)
            })
            .map(|(x, _)| x)
            .collect();
        hidden.retain(|x| !visible.contains(x));
        let mut hidden_matches: Vec<(DeclId, DeclId)> = Vec::new();
        for &x in &hidden {
            if let Some(m) = self.corresponding_valid_fn(x, new_fn) {
                let first = self.ast.first(m);
                if !seen_firsts.contains(&first) {
                    seen_firsts.push(first);
                    hidden_matches.push((x, m));
                }
            }
        }
        let mut scopes: Vec<Option<DeclId>> = Vec::new();
        let mut reps: Vec<DeclId> = Vec::new();
        for &(cand, matched) in direct_matches.iter().chain(&hidden_matches) {
            let scope = self
                .ast
                .decls
                .get(self.ast.first(matched))
                .ctx()
                .map(|c| self.ast.primary_context(c));
            if !scopes.contains(&scope) {
                scopes.push(scope);
                reps.push(cand);
            }
        }
        // [dcl.meaning.general]/2: matching declarations in sibling inline
        // namespaces (neither target scope encloses the other) have distinct
        // target scopes and are ambiguous (WP-3825). Enclosing-plus-inline
        // (one scope enclosing the other) preserves WP-3799's first-declaration
        // binding.
        let sibling_reps: Vec<DeclId> = reps
            .iter()
            .copied()
            .enumerate()
            .filter(|&(i, _)| {
                let Some(a) = scopes[i] else { return false };
                scopes.iter().enumerate().any(|(j, b)| {
                    j != i && b.is_some_and(|b| !self.ns_encloses(a, b) && !self.ns_encloses(b, a))
                })
            })
            .map(|(_, c)| c)
            .collect();
        if sibling_reps.len() >= 2 {
            self.diagnose_ambiguous_reference(dname, &sibling_reps, false, loc);
            return QualifiedFriendMatch::Diagnosed;
        }
        if let Some(&(_, m)) = direct_matches.first() {
            return QualifiedFriendMatch::Matched(m);
        }
        if raw.is_empty() || !hidden.is_empty() {
            // The row's routes come from a second lookup of the entity's
            // name, which finds neither a miss nor a hidden friend: keep
            // this one (WP-6391).
            self.note_qualified_redecl_walk(q, dname, LookupKind::Ordinary, loc);
        }
        if let Some(&(_, m)) = hidden_matches.first() {
            return QualifiedFriendMatch::Matched(m);
        }
        // Last, a block-scope declaration of the entity, which only this
        // lookup sees ([basic.link]/8, WP-5751): one attached to the
        // friend's module before others, and of two in sibling namespaces
        // the first, as clang (GCC: ambiguous).
        let mut local = self.local_extern_redecl_set_qualified(q, dname);
        local.sort_by_key(|&x| !self.friend_attached_as(class, x));
        self.pick_prev_function_first(&direct, new_fn)
            .or_else(|| self.pick_prev_function_first(&hidden, new_fn))
            .or_else(|| self.pick_prev_function_first(&local, new_fn))
            .map_or(QualifiedFriendMatch::None, QualifiedFriendMatch::Matched)
    }

    /// What a qualified friend `name` of the non-template function type
    /// `new.ty` is matched against in namespace `q` ([temp.friend]/1): a
    /// non-template function it redeclares, else the function templates a
    /// specialization is deduced from ([`Self::match_qualified_ns_friend`]
    /// has the lookup rules; hidden friends are found by both).
    pub(crate) fn qualified_ns_friend_templates(
        &mut self,
        q: DeclId,
        name: DeclName,
        new: NewFn,
    ) -> NsFriendTemplates {
        if name.as_operator().is_some_and(|o| is_global_alloc_op(Some(o)))
            && self.kind_of(self.ast.redecl_context(q)) == DeclKind::TranslationUnit
        {
            self.declare_global_new_delete();
        }
        let mut found = self.lookup_in_dn(q, name, LookupKind::Ordinary).found;
        for x in self.ast.lookup_local(q, name).iter().collect::<Vec<_>>() {
            if !found.contains(&x)
                && self.kind_of(x) != DeclKind::UsingShadow
                && !self.is_dependent_friend_fn(x)
            {
                found.push(x);
            }
        }
        let mut templates = Vec::new();
        for x in found {
            if self.kind_of(x) == DeclKind::UsingShadow {
                if let Some(t) = self.friend_shadow_matches(x, Some(new)) {
                    return NsFriendTemplates::Using(x, t);
                }
            } else if self.is_undeclared_pattern_friend_fn(x)
                || self.clang_compat < 22
                    && (self.missing_typename_fns.contains(&x)
                        || self
                            .pattern_of(x)
                            .is_some_and(|p| self.missing_typename_fns.contains(&p)))
            {
            } else if self.kind_of(x) == DeclKind::FunctionTemplate {
                templates.push(x);
            } else if let Some(f) = self.corresponding_valid_fn(x, new) {
                return NsFriendTemplates::Function(f);
            }
        }
        NsFriendTemplates::Templates(self.function_templates_in(&templates))
    }

    /// The function a friend declarator `d` of type `ty` declares, for
    /// [`Self::qualified_ns_friend_templates`].
    pub(crate) fn friend_new_fn(&mut self, ty: QualType, d: &Declarator) -> NewFn {
        NewFn {
            requires: d.trailing_requires,
            enable_if: self.new_fn_enable_if(&d.attrs),
            ..NewFn::plain(ty)
        }
    }

    /// True if namespace `outer` encloses `inner` (or is the same primary
    /// namespace).
    pub(crate) fn ns_encloses(&self, outer: DeclId, inner: DeclId) -> bool {
        let outer = self.ast.primary_context(outer);
        let mut cur = Some(self.ast.primary_context(inner));
        for _ in 0..10_000 {
            let Some(c) = cur else { return false };
            if c == outer {
                return true;
            }
            cur = self.ast.decls.get(c).ctx().map(|p| self.ast.primary_context(p));
        }
        false
    }

    /// If `cand` is a valid `Function` or `FunctionTemplate` corresponding to
    /// `new_fn`, returns that function (or the template's latest pattern).
    fn corresponding_valid_fn(&mut self, cand: DeclId, new_fn: NewFn) -> Option<DeclId> {
        let k = self.kind_of(cand);
        if k == DeclKind::FunctionTemplate {
            new_fn.head?;
            let p = self.pattern_of(cand).map(|p| self.ast.latest(p))?;
            let head = self.ast.template_info(cand).map(|i| i.params);
            if !self.ast.decls.get(p).has(DeclFlags::INVALID)
                && self.fn_corresponds(p, head, new_fn)
            {
                return Some(p);
            }
        } else if k.payload() == kiln_ast::decl::PayloadClass::Function
            && new_fn.head.is_none()
            && !self.ast.decls.get(cand).has(DeclFlags::INVALID)
            && self.fn_corresponds(cand, None, new_fn)
        {
            return Some(cand);
        }
        None
    }

    /// Returns the target `t` of using-shadow `s` if a friend function
    /// (template) conflicts with `t`: a non-function, non-tag entity (e.g.
    /// class template, variable, typedef, field) always conflicts; a function
    /// or function template conflicts when `new` is provided and corresponds.
    fn friend_shadow_matches(&mut self, s: DeclId, new: Option<NewFn>) -> Option<DeclId> {
        let t = self.ast.strip_shadow(s);
        if self.ast.decls.get(t).has(DeclFlags::INVALID) {
            return None;
        }
        let matches = match self.kind_of(t) {
            DeclKind::FunctionTemplate => new.is_some_and(|n| {
                let head = self.ast.template_info(t).map(|i| i.params);
                self.pattern_of(t).is_some_and(|p| self.fn_corresponds(p, head, n))
            }),
            k if k.payload() == kiln_ast::decl::PayloadClass::Function => {
                new.is_some_and(|n| self.fn_corresponds(t, None, n))
            }
            k if is_tag_kind(k) => false,
            _ => true,
        };
        matches.then_some(t)
    }

    /// Emits "cannot befriend target of using declaration" at `loc` with notes
    /// on target `t` and using-shadow `s`.
    pub(crate) fn emit_friend_using_target(&self, s: DeclId, t: DeclId, loc: Loc) {
        let msg = self
            .diag(DiagId::sema_using_decl_friend, loc)
            .with_note(self.diag(DiagId::note_using_decl_target, self.ast.decls.get(t).loc()))
            .with_note(self.diag(DiagId::note_using_decl, self.ast.decls.get(s).loc()));
        self.emit(msg);
    }

    /// [namespace.udecl]/10: a friend function (template) `new` that
    /// corresponds to the target of one of the scope's using-declarators
    /// `shadows` (or conflicts with a non-function, non-tag target) would
    /// redeclare it: "cannot befriend target of using declaration" at `loc`
    /// (clang). Returns whether it was reported.
    fn friend_befriends_using_target(&mut self, shadows: &[DeclId], new: NewFn, loc: Loc) -> bool {
        self.friend_befriends_using_target_opt(shadows, Some(new), loc)
    }

    /// [`Self::friend_befriends_using_target`], checking only non-function,
    /// non-tag targets when `new` is `None` (template or dependent friend
    /// inside a class template, whose function-target check is deferred to
    /// instantiation).
    fn friend_befriends_using_target_opt(
        &mut self,
        shadows: &[DeclId],
        new: Option<NewFn>,
        loc: Loc,
    ) -> bool {
        for &s in shadows.iter().rev() {
            if let Some(t) = self.friend_shadow_matches(s, new) {
                self.emit_friend_using_target(s, t, loc);
                return true;
            }
        }
        false
    }

    /// True if lexical context `cur` is, or is nested in, a class template
    /// or partial specialization before any namespace scope. (A partial
    /// specialization is a `CXXRecord` with partial-specialization info:
    /// libstdc++'s `_Node_handle<_Value, _Value, _NodeAlloc>` befriends
    /// `_Rb_tree` before its definition, and that friend must not spell
    /// the injected-class-name, WP-366.)
    pub(crate) fn in_templated_class(&self, mut cur: Option<DeclId>) -> bool {
        while let Some(c) = cur {
            match self.kind_of(c) {
                DeclKind::ClassTemplatePartialSpecialization => return true,
                DeclKind::CXXRecord
                    if self.ast.described_template(c).is_some()
                        || self.ast.partial_spec_info(c).is_some() =>
                {
                    return true;
                }
                DeclKind::TranslationUnit | DeclKind::Namespace => return false,
                _ => {}
            }
            cur = if self.ast.decls.get(c).misc().friend() == FriendKind::None {
                self.ast.decls.get(c).ctx()
            } else {
                self.ast.decls.lexical_ctx(c)
            };
        }
        false
    }

    /// An instantiated friend function declaration in `f`'s redeclaration
    /// chain (other than `f` itself) whose pattern carries a definition
    /// ([temp.inst]/4, [basic.def.odr]/1; clang
    /// `isThisDeclarationInstantiatedFromAFriendDefinition`): instantiating
    /// the befriending class defined the function even before its body is
    /// instantiated on use (WP-3819).
    pub(crate) fn instantiated_friend_definition(&self, f: DeclId) -> Option<DeclId> {
        self.ast.redecls_of(f).filter(|&y| y != f).find(|&y| {
            !self.ast.decls.get(y).misc().expl_inst_directive()
                && self.ast.decls.get(y).misc().friend() != FriendKind::None
                && !self.is_dependent_friend_fn(y)
                && self.ast.instantiated_from(y).is_some_and(|p| {
                    self.ast.decls.function(p).is_some_and(|x| x.body.is_some())
                        || self.delayed_bodies.contains(&p)
                })
        })
    }

    /// Starts the definition of function `f` at `{`: checks for a
    /// redefinition, opens the function scope with the parameters.
    #[allow(clippy::too_many_lines, reason = "one declaration's semantic checks in clang's order")]
    pub fn act_on_start_function_def(&mut self, f: DeclId) {
        self.check_alias_definition(f);
        self.check_sme_definition(f);
        self.no_builtin_defined(f, false);
        // A deleted function is defined by its first declaration.
        // The latest deleted declaration is noted: an explicit
        // specialization's first declaration is kiln's own (WP-1471).
        let deleted = Some(self.ast.first(f))
            .filter(|&p| p != f && self.is_deleted_fn(p))
            .map(|p| self.ast.prev(f).filter(|&q| self.is_deleted_fn(q)).unwrap_or(p));
        if let Some(prev) = deleted
            .or_else(|| self.ast.definition(f))
            .or_else(|| self.instantiated_friend_definition(f))
            && prev != f
            && !self.is_dependent_friend_fn(f)
            && !self.is_dependent_friend_fn(prev)
            // The same function defined in another unit's global module
            // fragment: merged, its body kept (spec/modules.md §6).
            && (deleted.is_some() || !self.module_merge_hidden_definition(prev))
            && !self.c_can_redefine_function(prev)
        {
            // clang `CheckForFunctionRedefinition`: in a GNU dialect, an
            // `extern inline` definition followed by another (GNU89
            // semantics, which C99 inline and C++ do not have; GCC
            // accepts it in C++ with `gnu_inline`, WP-1550).
            let extern_inline =
                self.gnu
                    && self.ast.decls.function(prev).is_some_and(|x| {
                        x.spec.is_inline() && x.spec.storage() == FnStorage::Extern
                    });
            let loc = self.ast.decls.get(f).loc();
            let name = self.name_for_diagnostic(self.ast.first(f));
            let msg = if extern_inline {
                self.diag(DiagId::sema_redefinition_extern_inline, loc)
                    .arg(name)
                    .arg(if self.is_c() { "0" } else { "1" })
            } else {
                self.diag(DiagId::sema_redefinition, loc).arg(name)
            };
            let msg = self.note_prev(msg, prev, true);
            self.emit(msg);
            // clang `CheckForFunctionRedefinition` invalidates the
            // redefinition (a later redeclaration is not checked against it).
            self.invalidate(f);
        }
        // clang `ActOnStartOfFunctionDef`: a non-library builtin cannot be
        // defined (spec/sema.md §5.4).
        if let Some(id) = self.ast.decls.builtin_id(f)
            && let Some(info) = kiln_ast::decl::builtin::info(id)
        {
            let loc = self.ast.decls.get(f).loc();
            self.emit(self.diag(DiagId::sema_builtin_definition, loc).arg(info.name));
            self.invalidate(f);
        } else if self.ast.builtin_alias(f).is_some() {
            // clang `ActOnStartOfFunctionDef`: an alias of a builtin
            // (`__clang_arm_builtin_alias`, WP-810) is itself a builtin.
            let loc = self.ast.decls.get(f).loc();
            let name = self.decl_name_str(self.ast.decls.get(f).name());
            self.emit(self.diag(DiagId::sema_builtin_definition, loc).arg(name));
            self.invalidate(f);
        }
        // clang `ActOnStartOfFunctionDef` resolves the exception
        // specification of every definition: a destructor or defaulted
        // special member nothing uses still needs its implicit `noexcept`
        // for codegen's terminate scope ([except.spec]/8, spec/sema.md §4.7).
        if !self.in_template() {
            self.resolve_exception_spec(f, self.ast.decls.get(f).loc());
        }
        let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        // The return type as written: diagnostics name its typedef.
        let ret = self.sugared_proto(fty).map_or(QualType::ERROR, |p| p.ret());
        let pushed = self.enter_definition_scopes(f);
        // clang `ActOnStartOfFunctionDef`: [module.import]/6 (WP-1800),
        // once the implicit `inline` of a definition in its class is known.
        self.check_header_unit_function_def(f);
        self.fn_saved.push(crate::class::SavedFn {
            func: self.func.take(),
            pushed,
            nsdmi_this: std::mem::take(&mut self.nsdmi_this),
            this_watch: std::mem::take(&mut self.this_watch),
            contract_ctx: std::mem::take(&mut self.contract_ctx),
        });
        let mut fs = Scope::new(ScopeKind::Function, Some(f));
        fs.errors = self.diags.unrecoverable_error_count();
        self.scopes.push(fs);
        self.c_inject_param_tags();
        self.ctx = f;
        let params: Vec<DeclId> = self
            .ast
            .decls
            .function(f)
            .map(|x| self.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        // clang `CheckParmsForFunctionDef`: `-Wshadow-field` for every
        // parameter, then `-Wshadow` for each as it enters scope.
        if let Some(rd) = self.ast.decls.get(f).ctx()
            && self.diags.is_enabled(DiagId::sema_shadow_field)
        {
            for &p in &params {
                if let Some(sym) = self.ast.decls.get(p).name().as_ident()
                    && !self.ast.decls.get(p).flags().contains(DeclFlags::INVALID)
                {
                    self.check_shadow_inherited_fields(self.ast.decls.get(p).loc(), sym, rd, false);
                }
            }
        }
        // clang `ActOnStartOfFunctionDef`: the return type of a definition
        // is complete ([dcl.fct.def.general]/2), checked before the
        // parameters. `auto f() -> struct S {}` names `S` without defining
        // it, so its body meets an incomplete type.
        let ret_place = self.decl_type_performer(f);
        if !self.ast.decls.get(f).has(DeclFlags::INVALID)
            && !self.ast.types.is_dependent(ret)
            && !self.ast.types.is_void(ret)
            && !self.ast.types.is_reference(ret)
            && !self.is_error_type(ret)
            && !self.is_undeduced_auto(ret)
            && !self.with_selection_place(Some(ret_place), |s| {
                s.require_complete(ret, s.ast.decls.get(f).loc())
            })
        {
            let loc = self.ast.decls.get(f).loc();
            let msg = self.diag(DiagId::sema_func_def_incomplete_result, loc).arg(self.ty_arg(ret));
            self.emit(self.incomplete_note(msg, ret));
            self.invalidate(f);
        }
        for p in params {
            let n = self.ast.decls.get(p).name();
            if let Some(sym) = n.as_ident() {
                self.check_shadow(p, sym);
                self.push_local(sym, p);
            }
            let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
            // C17 6.7.6.2p4: `[*]` only in a prototype that is not part
            // of a definition (clang `diagnoseArrayStarInParamType`).
            let written = self.ast.decls.param(p).and_then(|x| x.original_ty).unwrap_or(pty);
            if self.has_vla_star(written) {
                let loc = self.ast.decls.get(p).loc();
                self.emit(self.diag(DiagId::sema_array_star_in_function_definition, loc));
            }
            // clang `CheckParmsForFunctionDef`: a definition's
            // `pass_object_size` parameter must be `const` (reported at
            // the parameter's name, the attribute unquoted, as clang).
            if !pty.quals().is_const()
                && !self.ast.types.is_dependent(pty)
                && let Some(a) = self
                    .ast
                    .lists
                    .iter::<AttrId>(self.ast.attrs.of_decl(p))
                    .find(|&a| self.ast.attrs.get(a).kind == AttrKind::PASS_OBJECT_SIZE)
            {
                let node = *self.ast.attrs.get(a);
                let shown = self.attr_shown(&node, "pass_object_size");
                let msg = self
                    .diag(
                        DiagId::sema_attribute_const_pointer_args_only,
                        self.ast.decls.get(p).loc(),
                    )
                    .arg(shown);
                self.emit(msg);
            }
            // clang `CheckParmsForFunctionDef`: a parameter whose class
            // template specialization fails to instantiate is invalid.
            let param_place = self.decl_type_performer(p);
            if self.with_selection_place(Some(param_place), |s| {
                s.invalid_by_failed_spec(p, pty, s.ast.decls.get(p).loc())
            }) {
                continue;
            }
            if !self.with_selection_place(Some(param_place), |s| {
                s.require_complete(pty, s.ast.decls.get(p).loc())
            }) && !self.ast.types.is_reference(pty)
                && !self.is_error_type(pty)
            {
                let msg = self
                    .diag(DiagId::sema_typecheck_decl_incomplete_type, self.ast.decls.get(p).loc())
                    .arg(self.ty_arg(pty));
                self.emit(self.incomplete_note(msg, pty));
            }
            self.with_selection_place(Some(param_place), |s| s.mark_callee_destroyed_param(p, pty));
        }
        self.check_abstract_signature(f);
        self.begin_nested_body(f, ret);
        // A member function's body written in a local class.
        let discarded = self
            .fn_saved
            .last()
            .and_then(|s| s.func.as_ref())
            .is_some_and(|f| f.discarded > 0 || f.in_discarded_class);
        if let Some(f) = &mut self.func {
            f.in_discarded_class = discarded;
        }
        // A generic lambda's call operator instantiated later: `this` is
        // the enclosing one, not the closure's ([expr.prim.this]/2).
        let this_ty = if self.is_lambda_call_op(f) {
            self.instantiated_lambda_this(f)
        } else {
            self.method_this_type(f)
        };
        if let Some(t) = this_ty
            && let Some(state) = self.func.as_mut()
        {
            state.this_ty = Some(t);
        }
    }

    /// Finishes the definition of `f` with `body`.
    pub fn act_on_finish_function_def(&mut self, f: DeclId, body: StmtId, rbrace: Loc) {
        self.check_function_try_block(f, body);
        self.check_naked_body(f, body);
        self.check_dispatch_body(f, body);
        let body = self.end_function_body(body, rbrace);
        // clang `ActOnFinishFunctionBody` -> `checkTypeSupport`, against
        // `f`'s own features.
        if let Some(fty) = self.ast.decls.get(f).ty() {
            self.check_sve_support_in(Some(f), fty, self.ast.decls.get(f).loc());
            self.check_long_double(fty, self.ast.decls.get(f).loc(), Some(f));
        }
        self.finish_source_locs(f);
        match self.ast.definition(f) {
            None => {
                let _ = self.builder().set_body(f, body);
            }
            // A C GNU89 `extern inline` definition is inline-only: the
            // later definition is the entity's (clang `canRedefineFunction`).
            Some(prev)
                if prev != f
                    && self.c_can_redefine_function(prev)
                    && !self.ast.decls.get(f).has(DeclFlags::INVALID) =>
            {
                if self.ast.decls.set_body(f, body).is_ok() {
                    self.ast.replace_definition(f);
                }
            }
            Some(_) => {}
        }
        self.check_constexpr_body_vars(f, body);
        self.module_flush_exposures(f);
        self.module_resolve_escapes(f);
        if self.ast.modules.active && !self.in_template() && self.fn_spec(f).return_deduced() {
            // [basic.link]/15.1: not the deduced return type (WP-1856).
            self.module_check_deduced_exposure(f);
        }
        if self.kind_of(f) == DeclKind::CXXDestructor
            && let Some(class) = self.ast.decls.get(f).ctx()
            && !self.in_template()
        {
            // [class.dtor]/13: the subobject destructors are odr-used by a
            // destructor definition (clang `ActOnFinishFunctionBody`).
            let loc = self.ast.decls.get(f).loc();
            // The destructor's definition holds these uses (spec/ast.md
            // §29.6.3).
            let outer = self.odr_holder_fn.replace(f);
            self.mark_base_and_member_dtors_referenced(loc, class);
            self.check_destructor_delete(f, class);
            self.odr_holder_fn = outer;
            // [basic.def.odr]/8: and uses the vtable.
            self.mark_vtable_used(class, loc);
        }
        if !self.in_template() {
            self.mark_key_function_vtable_used(f);
        }
        if self.kind_of(f) == DeclKind::CXXConstructor {
            self.diagnose_ctor_param_shadows(f);
        }
        self.pop_scope();
        if let Some(saved) = self.fn_saved.pop() {
            for _ in 0..saved.pushed {
                self.pop_scope();
            }
            self.func = saved.func;
            self.nsdmi_this = saved.nsdmi_this;
            self.this_watch = saved.this_watch;
            self.contract_ctx = saved.contract_ctx;
        }
        self.ctx = self
            .ast
            .decls
            .lexical_ctx(f)
            .or_else(|| self.ast.decls.get(f).ctx())
            .unwrap_or(self.ast.tu);
        self.clear_local_expr_places_if_idle();
        self.check_escalated_used_before_defined(f);
    }
}

// -- tags, enumerations, namespaces, attributes ---------------------------------

impl Sema<'_, '_> {
    /// The type of tag `d` (shared by all its redeclarations).
    pub fn tag_type(&self, d: DeclId) -> QualType {
        self.ast.tag_type(d)
    }

    /// The type an elaborated-type-specifier or class-specifier names:
    /// `struct S` is `'struct S':'S'` ([dcl.type.elab]).
    /// Inside the pattern (or a partial specialization) of a class
    /// template, `class X` naming its injected-class-name is `X<P...>`
    /// ([temp.local]/1), substituted with the class.
    /// C ([6.2.3]): an undeclared ordinary identifier `S` naming a tag
    /// in scope is "must use 'struct' tag to refer to type 'S'" (clang's
    /// `Sema::isTagName` fallback, with the keyword fix-it); the result
    /// is the tag type so the declaration still proceeds.
    pub fn c_tag_without_keyword(&mut self, name: Symbol, loc: Loc) -> Option<QualType> {
        if !self.is_c() {
            return None;
        }
        let d = self.lookup_name(name, LookupKind::Tag).single()?;
        let kw = match self.ast.decls.get(d).kind() {
            DeclKind::Enum => "enum",
            k if is_tag_kind(k) => {
                self.ast.decls.record(d).map_or(TagKind::Struct, |r| r.tag).keyword()
            }
            _ => return None,
        };
        let text = self.ast.symbols().as_str(name).to_owned();
        let diag = self
            .diag(DiagId::sema_c_tag_without_keyword, loc)
            .arg(kw)
            .arg(text)
            .fixit(FixIt::insert(loc, format!("{kw} ")));
        self.emit(diag);
        self.mark_type_referenced(d);
        Some(self.elaborated_tag_type(d, TagKeyword::None))
    }

    pub fn elaborated_tag_type(&mut self, d: DeclId, keyword: TagKeyword) -> QualType {
        let t = self.injected_tag_type(d).unwrap_or_else(|| self.tag_type(d));
        self.ast.types.elaborated(keyword, None, t)
    }

    /// The injected-class-name type `X<P...>` when tag `d` is the pattern
    /// or a partial specialization of class template `X` and the current
    /// context is inside it ([temp.local]/1); `None` otherwise (a
    /// `template<class U> friend class X;` names the template itself).
    pub fn injected_tag_type(&mut self, d: DeclId) -> Option<QualType> {
        if self.kind_of(d) != DeclKind::CXXRecord || self.friend_class_template.is_some() {
            return None;
        }
        let first = self.ast.first(d);
        if self.ast.described_template(first).is_none()
            && self.ast.partial_spec_info(first).is_none()
        {
            return None;
        }
        let tmpl = self.injected_template_of(d)?;
        let c = self.injected_class_decl(tmpl)?;
        if self.ast.first(c) != first {
            return None;
        }
        self.injected_class_type(tmpl)
    }

    /// Marks a type-name's declaration referenced ([basic.def.odr]: clang's
    /// `isReferenced` for types): the declaration lookup found, not the
    /// rest of its chain (clang `isThisDeclarationReferenced`).
    pub fn mark_type_referenced(&mut self, d: DeclId) {
        self.ast.decls.set_flags(d, DeclFlags::REFERENCED);
    }

    pub(crate) fn tag_kind_of(keyword: TagKeyword) -> TagKind {
        match keyword {
            TagKeyword::Class => TagKind::Class,
            TagKeyword::Union => TagKind::Union,
            _ => TagKind::Struct,
        }
    }

    pub(crate) fn tag_matches(&self, d: DeclId, keyword: TagKeyword) -> bool {
        let n = self.ast.decls.get(d);
        match keyword {
            TagKeyword::Enum => n.kind() == DeclKind::Enum,
            TagKeyword::Union => self.ast.decls.record(d).is_some_and(|r| r.tag == TagKind::Union),
            _ => self.ast.decls.record(d).is_some_and(|r| r.tag != TagKind::Union),
        }
    }

    /// True if `ctx`, the home of a tag hoisted out of a C member list
    /// ([`Self::tag_decl_context`]), is a function: the tag (or an
    /// enumerator of it) is then a block-scope name.
    fn c_hoisted_to_block(&self, ctx: DeclId) -> bool {
        self.is_c() && self.kind_of(ctx).is_function()
    }

    /// True if an unscoped enumerator of enumeration `e` is a block-scope
    /// name: declared in a block, or (C) in a member list in a block.
    fn enumerator_is_local(&self, e: DeclId) -> bool {
        self.in_local_scope()
            || self.ast.decls.get(e).ctx().is_some_and(|c| self.c_hoisted_to_block(c))
    }

    /// The scope a new tag declared by `struct S;`-style uses goes into
    /// ([basic.scope.pdecl]/7): the nearest enclosing namespace or block
    /// scope, skipping classes, prototypes, and any active qualified friend
    /// declarator qualifier scopes ([dcl.type.elab]/4, WP-3868, WP-4055) for
    /// a mere reference.
    /// C17 6.2.1p4 (clang `getNonFieldDeclScope`): in C a named tag, or
    /// any enumeration (whose enumerators then reach file or block scope),
    /// declared in a member list is declared in the enclosing scope.
    fn tag_decl_context(&self, use_: TagUse, hoist: bool) -> DeclId {
        if use_ != TagUse::Reference && !(self.is_c() && hoist) {
            return self.ctx;
        }
        let mut ctx = self.ctx;
        let mut decl_rec = self.declarator_records.len();
        for _ in 0..256 {
            // An active qualified friend declarator scope
            // (`enter_declarator_scope(..., friend = true)`) is entered for
            // unqualified name lookup ([basic.lookup.unqual]/6), not because
            // the declaration inhabits the qualifier: per
            // [basic.scope.pdecl]/7.2 and [dcl.type.elab]/4, a new tag from
            // an elaborated-type-specifier is declared in the smallest
            // namespace or block scope enclosing the friend declaration
            // itself (WP-3868). A non-friend qualified out-of-line definition
            // or declarator *does* inhabit the qualifier's scope, so its tag
            // lands in the qualifier's enclosing namespace (WP-4055).
            if use_ == TagUse::Reference
                && decl_rec > 0
                && self.declarator_records[decl_rec - 1].ctx == ctx
            {
                decl_rec -= 1;
                if self.declarator_records[decl_rec].friend {
                    ctx = self.declarator_records[decl_rec].saved_ctx;
                    continue;
                }
            }
            let k = self.ast.decls.get(ctx).kind();
            // The parameter scope of a requires-expression is neither a
            // namespace nor a block scope: `t.template f<struct S>()` in
            // a concept declares `S` in the enclosing namespace, not
            // dependent (clang 22 and GCC 16.1 accept the concept).
            if matches!(k, DeclKind::CXXRecord | DeclKind::Enum)
                || (k == DeclKind::RequiresExprBody && use_ == TagUse::Reference)
            {
                match self.ast.decls.get(ctx).ctx() {
                    Some(c) => ctx = c,
                    None => break,
                }
            } else {
                break;
            }
        }
        ctx
    }

    /// A class first declared by an elaborated-type-specifier (`struct S*`
    /// in a parameter or template argument, `friend class S;`) into
    /// namespace `h.ctx` ([basic.scope.pdecl]/7, [class.friend]/11): even
    /// when written inside a template, it is a member of the namespace,
    /// neither dependent nor a templated entity (clang gives it the
    /// namespace as its `DeclContext`), so its type is not dependent and
    /// a later definition at namespace scope completes the same
    /// non-dependent type. A class declared in a block or class scope
    /// keeps the enclosing template's dependence.
    fn namespace_tag_record(&mut self, h: DeclHead, tag: TagKind, prev: Option<DeclId>) -> DeclId {
        let ns = self.ast.redecl_context(h.ctx);
        if !matches!(self.kind_of(ns), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return self.builder().record(h, tag, prev);
        }
        let saved = std::mem::take(&mut self.ast.templates.dependent_depth);
        let d = self.builder().record(h, tag, prev);
        self.ast.templates.dependent_depth = saved;
        d
    }

    /// The class `friend class n;` declared in namespace `ns`, still
    /// hidden from ordinary lookup ([namespace.memdef]/3), that an
    /// elaborated-type-specifier `class n` naming no visible class
    /// redeclares ([basic.scope.pdecl]/7: it declares `n` in that same
    /// namespace). clang `ActOnTag` finds it by a redeclaration lookup in
    /// the namespace; the new declaration joins its chain and is visible,
    /// so a member `class n *p;` after `friend class n;` and the later
    /// definition are one class (z3's `smt::context` befriending
    /// `smt::parallel`; WP-799).
    fn hidden_friend_tag(&self, ns: DeclId, n: Symbol, keyword: TagKeyword) -> Option<DeclId> {
        let found = self.ast.lookup_local(ns, DeclName::ident(n)).iter().collect::<Vec<_>>();
        found.into_iter().rev().find(|&d| {
            self.kind_of(d) == DeclKind::CXXRecord
                && self.ast.decls.get(d).misc().friend() == FriendKind::Undeclared
                && self.tag_matches(d, keyword)
        })
    }

    /// The promotion type of an enumeration with underlying type `t`
    /// ([conv.prom]/4).
    fn enum_promotion(&self, t: QualType) -> QualType {
        match constfold::int_info(&self.ast, t) {
            Some((bits, signed)) if bits < 32 || (bits == 32 && signed) => QualType::INT,
            Some((32, false)) => QualType::UINT,
            _ => self.ast.types.canonical(t).without_quals(),
        }
    }

    /// The declarations a tag named `n` may refer to or redeclare
    /// ([dcl.type.elab]/2-3); `templ` when it has a template head
    /// ([temp.class]: it redeclares the template's latest pattern).
    fn tag_redecl_lookup(
        &mut self,
        (keyword, n): (TagKeyword, Symbol),
        qualifier: Option<DeclId>,
        use_: TagUse,
        templ: bool,
        opaque_enum: bool,
        (nloc, friend_via): (Loc, Option<&mut Option<DeclId>>),
    ) -> Vec<DeclId> {
        // C23 6.2.1p4: in a parameter list, a declaration redeclares only
        // a tag of that list; a reference finds it first.
        if qualifier.is_none() && self.c_in_proto_tag_scope() {
            if let Some(d) = self.c_proto_tag(n) {
                return vec![d];
            }
            if use_ != TagUse::Reference {
                return Vec::new();
            }
        }
        if use_ != TagUse::Reference
            && let Some(q) = qualifier
        {
            let kind = if templ { LookupKind::All } else { LookupKind::Tag };
            self.note_qualified_redecl_walk(q, DeclName::ident(n), kind, nloc);
        }
        match (qualifier, use_) {
            (None, _) if templ => self
                .lookup_current_scope(n)
                .into_iter()
                .filter(|&d| self.kind_of(d) == DeclKind::ClassTemplate)
                .filter_map(|d| self.pattern_of(d).map(|p| self.ast.latest(p)))
                .collect(),
            // `template<class T> template<class U> struct A<T>::B { ... }`:
            // the member template's latest pattern ([temp.mem.class]).
            (Some(q), _) if templ => self
                .lookup_qualified(q, n, LookupKind::All)
                .decls
                .into_iter()
                .filter(|&d| self.kind_of(d) == DeclKind::ClassTemplate)
                .filter_map(|d| self.pattern_of(d).map(|p| self.ast.latest(p)))
                .collect(),
            // `struct AB::x *p;` finding two tags through two
            // using-directives ([namespace.udir]/6): ambiguous, recovering
            // with the last tag found (clang `err_ambiguous_reference`).
            (Some(q), TagUse::Reference) => {
                let found =
                    self.lookup_qualified_written(q, DeclName::ident(n), LookupKind::Tag, nloc);
                if self.is_ambiguous_lookup(&found) {
                    self.diagnose_ambiguous_tag_reference(
                        keyword,
                        (n, nloc),
                        Some(q),
                        &found.decls,
                    );
                }
                if let Some(via) = friend_via {
                    *via = found.found.last().and_then(|&d| self.ast.shadow_using(d));
                }
                found.decls
            }
            (Some(q), _)
                if matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit) =>
            {
                self.lookup_in(q, n, LookupKind::Tag).decls
            }
            (Some(q), _) => self.lookup_qualified(q, n, LookupKind::Tag).decls,
            // `struct X *p;` naming tags of two namespaces, e.g. an inline
            // namespace's and its parent's ([namespace.def.general]/7,
            // [basic.lookup.general]/1): clang's `err_ambiguous_reference`,
            // recovering with the last tag found.
            (None, TagUse::Reference) if !opaque_enum => {
                let found = if self.records_elaborated_use() {
                    let name = DeclName::ident(n);
                    let (result, walk) = self.lookup_name_provenance(name, LookupKind::Tag);
                    if let (Some(&entity), Some(&found)) =
                        (result.decls.last(), result.found.last())
                    {
                        let route = if walk.udirs.is_empty() {
                            RefUdirPath::Absent
                        } else {
                            self.written_udir_from_walk(entity, found, name, &walk).path
                        };
                        self.note_elaborated_use(
                            n,
                            nloc,
                            ElaboratedOutcome::Found { found, route },
                        );
                    }
                    result
                } else {
                    self.lookup_name(n, LookupKind::Tag)
                };
                if self.is_ambiguous_lookup(&found) {
                    self.diagnose_ambiguous_tag_reference(keyword, (n, nloc), None, &found.decls);
                }
                found.decls
            }
            (None, _) => self
                .lookup_current_scope(n)
                .into_iter()
                .filter(|&d| is_tag_kind(self.ast.decls.get(d).kind()))
                .collect(),
        }
    }

    fn records_elaborated_use(&self) -> bool {
        self.ast.written_refs.records_ns_layout() && self.inst.stack.is_empty() && !self.is_c()
    }

    /// Records lookup's decision, even when it has no written-reference
    /// entry (e.g. a tag declared in a parameter type).
    fn note_elaborated_use(&mut self, n: Symbol, token: Loc, outcome: ElaboratedOutcome) {
        let ctx = self.tag_home(self.tag_decl_context(TagUse::Reference, true));
        let ns = self.ast.redecl_context(ctx);
        if matches!(self.kind_of(ns), DeclKind::Namespace | DeclKind::TranslationUnit) {
            let row = ElaboratedUse {
                token,
                site: self.diags.sm().expansion_loc(token),
                name: DeclName::ident(n),
                context: self.ctx,
                namespace: self.ast.first(ns),
                before: self.ast.decls.len() as u32,
                outcome,
            };
            self.ast.written_refs.note_elaborated_use(row);
        }
    }

    /// [`Sema::act_on_tag`]'s elaborated-type-specifier `struct n` whose
    /// unqualified lookup finds a type or template template parameter:
    /// "declaration of 'n' shadows template parameter" (clang
    /// `DiagnoseTemplateParameterShadow` from `ActOnTag`). True if so.
    fn diagnose_tag_ref_template_param(&mut self, n: Symbol, nloc: Loc) -> bool {
        if !self.in_template() {
            return false;
        }
        let found = self.lookup_name(n, LookupKind::Ordinary);
        let [p] = found.decls[..] else { return false };
        if !matches!(self.kind_of(p), DeclKind::TemplateTypeParm | DeclKind::TemplateTemplateParm) {
            return false;
        }
        self.diag_template_param_shadow(n, nloc, p);
        true
    }

    /// A qualified tag name `A::X` that names no tag of `A`: another kind
    /// of member redefined (`struct A<T>::D` for a member template `D`),
    /// else clang's `err_not_tag_in_scope`.
    fn diag_qualified_tag_not_found(
        &mut self,
        keyword: TagKeyword,
        n: Symbol,
        nloc: Loc,
        q: DeclId,
        use_: TagUse,
        templated: bool,
    ) {
        if use_ == TagUse::Definition {
            let found = if !templated
                && matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit)
            {
                self.lookup_in(q, n, LookupKind::All)
            } else {
                self.lookup_qualified(q, n, LookupKind::All)
            };
            if let Some(&other) = found.decls.first() {
                let other = self.ast.first(self.pattern_of(other).unwrap_or(other));
                let msg =
                    self.diag(DiagId::sema_redefinition_different_kind, nloc).arg(sym_str(self, n));
                let msg = self.note_prev(msg, other, true);
                self.emit(msg);
                return;
            }
        }
        if templated {
            // A qualified class template declaration names a member
            // template of the nominated scope (clang's `CheckClassTemplate`
            // reports `err_member_decl_does_not_match` as a definition,
            // with or without a body).
            let scope = if self.kind_of(q) == DeclKind::CXXRecord {
                self.class_context_str(q)
            } else {
                self.qualifier_desc(q)
            };
            let msg =
                self.diag(DiagId::sema_member_def_no_match, nloc).arg(sym_str(self, n)).arg(scope);
            self.emit(msg);
            return;
        }
        let kind = match keyword {
            TagKeyword::Union => 2u8,
            TagKeyword::Class => 3,
            TagKeyword::Enum => 4,
            _ => 0,
        };
        let scope = match self.kind_of(q) {
            DeclKind::CXXRecord => self.class_context_str(q),
            DeclKind::Namespace | DeclKind::TranslationUnit => self.qualifier_desc(q),
            _ => format!("'{}'", self.decl_name(q)),
        };
        let msg = self
            .diag(DiagId::sema_not_tag_in_scope, nloc)
            .arg(kind)
            .arg(sym_str(self, n))
            .arg(scope);
        self.emit(msg);
    }

    /// `enum E : T`: the underlying type must be integral ([dcl.enum]/2);
    /// clang (`CheckEnumUnderlyingType`) takes only the standard integer
    /// types, so a bit-precise one is rejected too (spec/types.md §21).
    /// An invalid one, or one whose type is invalid, recovers to `int`, as
    /// clang's `ActOnTag` does. The
    /// parser checks the enum-base at its type (`loc`, as clang); an
    /// instantiated dependent one is checked again in [`Self::act_on_tag`].
    pub fn check_enum_fixed_type(&mut self, fixed: Option<QualType>, loc: Loc) -> Option<QualType> {
        if let Some(f) = fixed {
            // [temp.variadic]/12: clang's `ActOnTag` reports
            // `UPPC_FixedUnderlyingType` and goes on with `int`.
            if self.diagnose_unexpanded_operand_written(
                crate::templ::pack::PackOperand::Type(f),
                "fixed underlying type",
                loc,
            ) {
                return Some(QualType::INT);
            }
            // An enum-base whose type is invalid (its error already
            // reported) is `int` too: clang's `ActOnTag` ("we failed to
            // parse the type, default to int"), so the enumeration has an
            // integral underlying type the constant evaluator can convert
            // to (WP-2173).
            if self.is_error_type(f) {
                return Some(QualType::INT);
            }
            let bit_int = matches!(self.ast.types.canonical_view(f), TypeView::BitInt { .. });
            let ok = (self.ast.types.is_integral(f) && !bit_int) || self.ast.types.is_dependent(f);
            if !ok {
                let id = if bit_int {
                    DiagId::sema_enum_bit_int_underlying
                } else {
                    DiagId::sema_enum_invalid_underlying
                };
                let msg = self.diag(id, loc).arg(self.ty_arg(f));
                self.emit(msg);
                return Some(QualType::INT);
            }
        }
        fixed
    }

    /// Checks a definition's member specialization header, then returns
    /// whether a qualified class head is `template<> struct O<long>::I`
    /// ([temp.expl.spec]/1, a member class of an implicit
    /// specialization). The header then belongs to the qualifier, and the
    /// class's own members are ordinary declarations, not explicit
    /// specializations, so the pending explicit specialization is taken.
    fn begin_member_class_spec(
        &mut self,
        name: Option<(Symbol, Loc)>,
        qualifier: Option<DeclId>,
        use_: TagUse,
        loc: Loc,
    ) -> bool {
        if use_ == TagUse::Definition
            && let Some((_, nloc)) = name
        {
            self.check_member_spec_header(qualifier, nloc, loc);
        }
        let spec = qualifier.is_some()
            && matches!(use_, TagUse::Definition | TagUse::Declaration)
            && self.templ.explicit_spec.is_some()
            && self.at_explicit_head();
        if spec {
            self.templ.explicit_spec = None;
        }
        spec
    }

    /// Marks member class `d` explicitly specialized when `spec` (clang
    /// `CheckMemberSpecialization`): its out-of-line members are then
    /// defined without `template<>` ([temp.expl.spec]/5).
    fn finish_member_class_spec(&mut self, spec: bool, d: DeclId) {
        if spec && let Some((i, _)) = self.ast.member_spec_info(self.ast.first(d)) {
            self.ast.templates.update_member_spec(i, |m| {
                m.kind = kiln_ast::templates::SpecKind::ExplicitSpecialization;
            });
            self.note_spec_written_ns(d, None, self.ctx);
        }
    }

    /// The template head a tag declaration consumes: a class's own head,
    /// or none for an enumeration, whose heads (`template<class T> enum
    /// class A<T>::E { ... }`) belong to the qualifier's class templates
    /// ([temp.mem.enum]). A head left over after the qualifier's
    /// (`template<class T> enum class N::E : int {}`, `N` a namespace)
    /// would make the enumeration a template: "enumeration cannot be a
    /// template" at `kw` ([temp.pre]/2; clang `ActOnTag`'s
    /// `err_enum_template`). An enumeration never keeps
    /// [`TemplState::cur`] set.
    fn tag_template_head(
        &mut self,
        is_enum: bool,
        qualifier: Option<DeclId>,
        use_: TagUse,
        nested: bool,
        (kw, name): (Loc, Loc),
    ) -> Option<kiln_ast::ids::TemplateParamListId> {
        if nested {
            return None;
        }
        if !is_enum && matches!(use_, TagUse::Definition | TagUse::Declaration) {
            let head = self.take_member_template_head(qualifier, name);
            let _ = self.check_template_in_local_class(false, Loc::INVALID);
            return head;
        }
        if is_enum
            && qualifier.is_some()
            && matches!(use_, TagUse::Definition | TagUse::Declaration)
        {
            if self.take_member_template_head(qualifier, name).is_some() {
                self.error(DiagId::sema_enum_template, kw);
            }
            self.templ.cur = None;
        }
        None
    }

    /// An uninitialized definition of `v` whose type `ty` (for a bounded
    /// array, its element type, which clang checks and names) is
    /// incomplete or fails to instantiate: reported, and `v` is invalid.
    fn uninit_incomplete(&mut self, v: DeclId, ty: QualType, loc: Loc) -> bool {
        let elem = self.bounded_array_element(ty);
        let vloc = self.ast.decls.get(v).loc();
        if self.invalid_by_failed_spec(v, elem, vloc) {
            return true;
        }
        // The recovery enumeration of a diagnosed reference (`enum TE e;`
        // for a typedef `TE`) is invalid: no second error (WP-1471).
        if self
            .ast
            .types
            .as_enum(elem)
            .is_some_and(|e| self.ast.decls.get(e).has(DeclFlags::INVALID))
        {
            self.invalidate(v);
            return true;
        }
        if self.require_complete(elem, vloc) {
            return false;
        }
        let msg = if self.ast.types.is_void(elem) {
            self.diag(DiagId::sema_void_var, loc).arg(self.ty_arg(elem))
        } else {
            self.diag(DiagId::sema_typecheck_decl_incomplete_type, loc).arg(self.ty_arg(elem))
        };
        self.emit(self.incomplete_note(msg, elem));
        self.invalidate(v);
        true
    }

    /// A variable or parameter `d` of (non-reference) type `ty` whose class
    /// template specialization fails to instantiate at `loc` is marked
    /// invalid, quietly (clang's `RequireCompleteType` recovery).
    fn invalid_by_failed_spec(&mut self, d: DeclId, ty: QualType, loc: Loc) -> bool {
        if self.ast.types.is_reference(ty) || !self.instantiation_fails(ty, loc) {
            return false;
        }
        self.invalidate(d);
        true
    }

    /// `struct N::X;` outside an explicit specialization or instantiation
    /// ([dcl.type.elab]/1, [dcl.enum]/1: a standalone class or opaque enum
    /// declaration cannot be qualified); clang's
    /// `err_standalone_class_nested_name_specifier` at the qualifier.
    /// Returns true when diagnosed.
    pub fn check_standalone_tag_qualifier(&mut self, keyword: TagKeyword, qual_loc: Loc) -> bool {
        if self.at_explicit_head() || self.templ.member_spec.is_some() {
            return false;
        }
        let kind = match keyword {
            TagKeyword::Class => 0u8,
            TagKeyword::Union => 2,
            TagKeyword::Enum => 3,
            _ => 1,
        };
        self.emit(self.diag(DiagId::sema_standalone_tag_qualifier, qual_loc).arg(kind));
        true
    }

    /// After an elaborated reference `struct n` in a block diagnosed as
    /// naming a typedef-name, type alias or template ([dcl.type.elab]/2),
    /// whether the invalid recovery tag is pushed on the block scope, as
    /// clang pushes it on the current scope: a second `struct n` (or
    /// `(struct n *)0`) in the block then finds it and is not diagnosed
    /// again (WP-1448). Only elaborated-type-specifiers find it
    /// ([`Sema::is_elab_only_local`]). Not when the conflicting name is
    /// declared in the same block (clang's lookup still finds that).
    fn conflict_tag_visible(&self, n: Symbol) -> bool {
        self.in_local_scope()
            && !self.lookup_current_scope(n).iter().any(|&d| !is_tag_kind(self.kind_of(d)))
    }

    /// An unqualified tag `n` that redeclares nothing, naming an entity
    /// of another kind (`kind_conflict`): an elaborated reference to a
    /// non-tag, a class template over a non-template, or a class over a
    /// template or typedef. True when diagnosed.
    fn diagnose_tag_kind_conflict(
        &mut self,
        keyword: TagKeyword,
        n: Symbol,
        use_: TagUse,
        template: bool,
        opaque_enum: bool,
        nloc: Loc,
    ) -> bool {
        // C17 6.2.3p1: tags and ordinary identifiers (typedef names
        // included) are separate name spaces, and C has no templates or
        // namespaces, so a tag conflicts with no other kind of name.
        if self.is_c() {
            return false;
        }
        match use_ {
            TagUse::Reference if !opaque_enum => {
                let o = self.lookup_name(n, LookupKind::Elaborated).decls;
                self.diagnose_tag_reference_non_tag(keyword, n, &o, nloc)
            }
            TagUse::Reference => false,
            _ if template => self.diagnose_template_kind_conflict(n, NewKind::ClassTemplate, nloc),
            _ => {
                self.diagnose_template_kind_conflict(n, NewKind::Tag, nloc)
                    || self.diagnose_tag_typedef_conflict(n, nloc)
            }
        }
    }

    /// A class-key or `enum` followed by a name ([dcl.type.elab],
    /// [class.pre], [dcl.enum]). `scoped` is `EnumData::SCOPED[_STRUCT]`
    /// bits; `fixed` the enum-base. Returns the tag declaration.
    ///
    /// For a tag no text at the parser's place declares (what a substitution
    /// makes): it joins no open class or statement (spec/ast.md §6.1
    /// "Lexical lists"). The parser calls [`Sema::act_on_tag_qual`].
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "one lookup-and-redeclaration sequence shared by every tag use"
    )]
    pub fn act_on_tag(
        &mut self,
        keyword: TagKeyword,
        name: Option<(Symbol, Loc)>,
        qualifier: Option<DeclId>,
        use_: TagUse,
        scoped: u32,
        fixed: Option<QualType>,
        loc: Loc,
    ) -> DeclId {
        let mark = self.open_lexical_none();
        let d = self.act_on_tag_impl(
            keyword,
            name,
            qualifier,
            None,
            use_,
            scoped,
            fixed,
            loc,
            TagRefMode::Normal,
        );
        self.close_lexical_class(mark);
        d
    }

    /// [`Sema::act_on_tag`] with the tag's written nested-name-specifier
    /// (`qual`, WP-3690), recorded in `ColdDeclData::decl_qualifier` for
    /// qualified tag declarations, definitions, and member class explicit
    /// instantiations. An ambiguous namespace-qualified redeclaration
    /// is diagnosed and discarded without declaring a tag.
    #[allow(clippy::too_many_arguments, reason = "mirrors act_on_tag")]
    pub fn act_on_tag_qual(
        &mut self,
        keyword: TagKeyword,
        name: Option<(Symbol, Loc)>,
        qual: Option<crate::using::Qualifier>,
        use_: TagUse,
        scoped: u32,
        fixed: Option<QualType>,
        loc: Loc,
    ) -> Option<DeclId> {
        if let Some(q) = qual
            && matches!(use_, TagUse::Declaration | TagUse::Definition)
        {
            let standalone =
                use_ == TagUse::Declaration && self.check_standalone_tag_qualifier(keyword, q.loc);
            let is_explicit_inst = use_ == TagUse::Declaration
                && self.at_explicit_head()
                && self.has_explicit_inst_head();
            if !is_explicit_inst
                && let Some((_, at)) = name
                && self.nns_starts_with_decltype(q.nns)
            {
                self.error(DiagId::sema_decltype_in_declarator, at);
            }
            let template =
                (keyword != TagKeyword::Enum && !self.nested_tag && self.has_open_template_head())
                    .then_some(DeclKind::ClassTemplate);
            if !is_explicit_inst
                && let Some((n, at)) = name
                && let Some(found) = self.ambiguous_namespace_redecl(q.ctx, n, template)
            {
                if !standalone {
                    self.diagnose_ambiguous_reference(DeclName::ident(n), &found, false, at);
                }
                self.nested_tag = false;
                self.extraneous_tag_head = None;
                self.discard_spec_headers();
                return None;
            }
        }
        // The tag's lookup runs now, past what the parser read after the
        // name (`: T` of an enum); its entry takes this mark
        // (spec/ast.md §18.17.1).
        if let Some((_, at)) = name {
            self.note_lookup_mark_at(at, true);
        }
        Some(self.act_on_tag_impl(
            keyword,
            name,
            qual.map(|q| q.ctx),
            qual.map(|q| q.nns),
            use_,
            scoped,
            fixed,
            loc,
            TagRefMode::Normal,
        ))
    }

    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "one lookup-and-redeclaration sequence shared by every tag use"
    )]
    fn act_on_tag_impl(
        &mut self,
        keyword: TagKeyword,
        name: Option<(Symbol, Loc)>,
        qualifier: Option<DeclId>,
        qual_nns: Option<kiln_ast::NnsId>,
        use_: TagUse,
        scoped: u32,
        fixed: Option<QualType>,
        loc: Loc,
        ref_mode: TagRefMode<'_>,
    ) -> DeclId {
        if use_ == TagUse::Declaration
            && let Some((_, nloc)) = name
            && let Some((_, template_loc)) = self.templ.explicit_inst
            && self.at_explicit_head()
        {
            // `[extern] template struct N::S;` names a class by an
            // elaborated-type-specifier ([temp.explicit]/3); it must be a
            // member class of a class template specialization (clang's
            // `ActOnExplicitInstantiation` for a tag, through `ActOnTag` as
            // a reference, without deprecation diagnostics).
            let p = self.act_on_tag_impl(
                keyword,
                name,
                qualifier,
                None,
                TagUse::Reference,
                scoped,
                fixed,
                loc,
                TagRefMode::ExplicitInst,
            );
            if let Some(inst) = self.act_on_explicit_member_class_inst(p, keyword, qual_nns, nloc) {
                return inst;
            }
            if self.templ.explicit_inst.take().is_some() && !self.is_invalid_decl(p) {
                let t = self.qualified_decl_name(p);
                let n = self.diag(
                    DiagId::note_nontemplate_decl_here,
                    self.ast.decls.get(self.ast.latest(p)).loc(),
                );
                let d = self.diag(DiagId::sema_explicit_inst_nontemplate_type, template_loc).arg(t);
                self.emit(d.with_note(n));
            }
            return p;
        }
        let extraneous_head = self.extraneous_tag_head.take().map(|d| self.emit(d)).is_some();
        let nested = std::mem::take(&mut self.nested_tag);
        let is_friend_ref = matches!(ref_mode, TagRefMode::Friend(_));
        let is_explicit_inst_ref = matches!(ref_mode, TagRefMode::ExplicitInst);
        let friend_via = match ref_mode {
            TagRefMode::Friend(via) => Some(via),
            TagRefMode::Normal | TagRefMode::ExplicitInst => None,
        };
        if use_ == TagUse::Friend {
            return self.act_on_friend_tag(keyword, name, qualifier, scoped, fixed, loc);
        }
        let is_enum = keyword == TagKeyword::Enum;
        let fixed = fixed.or(if is_enum && scoped != 0 { Some(QualType::INT) } else { None });
        let fixed = self.check_enum_fixed_type(fixed, loc);
        let member_class_spec = self.begin_member_class_spec(name, qualifier, use_, loc);
        let name_loc = name.map_or(loc, |(_, at)| at);
        let head = self.tag_template_head(is_enum, qualifier, use_, nested, (loc, name_loc));
        // [temp.pre]/5, [dcl.pre]/5: a class template is declared with no
        // declarator, so its class-specifier must introduce its name
        // (clang `CheckClassTemplate`'s `err_template_unnamed_class` at the
        // class-key). The class and its template are declared invalid:
        // no anonymous struct or union, no member of the enclosing class.
        let unnamed_template = head.is_some() && name.is_none();
        if unnamed_template {
            self.error(DiagId::sema_template_unnamed_class, loc);
        }
        // The class-key of a mismatched redeclaration becomes the previous
        // declaration's (below).
        let mut keyword = keyword;
        let mut prev = None;
        let mut redefined = false;
        let mut merged_dup = false;
        // A name of another kind (`kind_conflict`): the tag is declared
        // anyway, invalid and hidden from lookup (clang's recovery as an
        // anonymous tag).
        let mut conflict = false;
        // The conflict's recovery tag is visible to later lookups
        // (`conflict_tag_visible`).
        let mut conflict_visible = false;
        let mut respecialized = false;
        let mut param_shadow = false;
        if let Some((n, nloc)) = name {
            // [class.mem.general]/22: a member class, enumeration or
            // class template named as its class is diagnosed and declared
            // as a new member (it redeclares nothing).
            let class_shadow = qualifier.is_none()
                && use_ != TagUse::Reference
                && self.diagnose_class_name_shadow(self.ctx, n, nloc);
            if qualifier.is_none() && use_ != TagUse::Reference {
                self.check_template_param_shadow(n, nloc);
            }
            let opaque_enum = is_enum && fixed.is_some();
            self.opaque_enum_uses.declared |= opaque_enum && use_ != TagUse::Definition;
            // [temp.local]/6, [dcl.type.elab]/2: `struct T *p;` whose
            // name finds a type or template template parameter redeclares
            // it (clang `ActOnTag`: diagnosed, then the lookup result is
            // dropped and a new tag declared). Tag lookup does not find a
            // non-type parameter.
            param_shadow = use_ == TagUse::Reference
                && qualifier.is_none()
                && !class_shadow
                && self.diagnose_tag_ref_template_param(n, nloc);
            let found = if class_shadow || param_shadow {
                Vec::new()
            } else {
                self.tag_redecl_lookup(
                    (keyword, n),
                    qualifier,
                    use_,
                    head.is_some(),
                    opaque_enum,
                    (nloc, friend_via),
                )
            };
            if found.is_empty() && qualifier.is_none() && !self.c_in_proto_tag_scope() {
                conflict = self.diagnose_tag_kind_conflict(
                    keyword,
                    n,
                    use_,
                    head.is_some(),
                    opaque_enum,
                    nloc,
                );
                // A using-shadow of the scope, or a block-scope `extern` of
                // the namespace (WP-3856); against a shadow clang reports
                // at the class-key.
                if !conflict
                    && head.is_some()
                    && use_ != TagUse::Reference
                    && let Some(hit) = self.form_kind_conflict(n, NewForm::ClassTemplate)
                {
                    let at = if matches!(hit, crate::kind_conflict::KindHit::Shadow(_)) {
                        loc
                    } else {
                        nloc
                    };
                    self.report_form_kind_conflict(n, NewForm::ClassTemplate, hit, at);
                    conflict = true;
                }
                conflict_visible =
                    conflict && use_ == TagUse::Reference && self.conflict_tag_visible(n);
            }
            if let Some(&p) = found.last()
                && use_ == TagUse::Reference
                && (qualifier.is_some() || !self.is_elab_only_local(p))
                && !self.ast.is_ambiguous_ordinary_lookup(&found)
                && self.diagnose_tag_hidden_by_type_name(keyword, (n, nloc), qualifier, p)
            {
                // clang's recovery: the elaborated name still denotes the tag.
                return p;
            }
            if let Some(&p) = found.last() {
                if self.tag_matches(p, keyword) {
                    prev = Some(p);
                    if extraneous_head && use_ != TagUse::Reference {
                        // Diagnosed as the specialization: no further
                        // redefinition error (clang's recovery).
                        self.diag_spec_member_not_instantiated(p, nloc);
                        respecialized = true;
                    }
                } else {
                    self.diag_wrong_tag(sym_str(self, n), loc, p);
                    if use_ == TagUse::Reference {
                        // clang's recovery: the tag found is the one named.
                        self.mark_type_referenced(p);
                        let injected = (self.clang_compat < 22 || is_friend_ref)
                            && self.is_injected_class_name_use_as(n, qualifier, p, LookupKind::Tag);
                        self.diagnose_type_name_use(p, nloc, injected);
                        return p;
                    }
                    // clang's recovery (`ActOnTag`): a declaration with the
                    // class-key of another class kind redeclares the class
                    // as declared (`struct w; union w;` is one entity, not
                    // two; WP-2547).
                    if let Some(r) = self.ast.decls.record(p)
                        && !is_enum
                    {
                        prev = Some(p);
                        keyword = match r.tag {
                            TagKind::Union => TagKeyword::Union,
                            TagKind::Class => TagKeyword::Class,
                            TagKind::Struct => TagKeyword::Struct,
                        };
                    }
                }
            }
            if let (Some(p), true) = (prev, is_enum) {
                self.check_enum_redecl(p, scoped, fixed, nloc, use_);
            }
            let is_explicit_inst =
                self.templ.explicit_inst.is_some() && use_ == TagUse::Declaration;
            let qualified_member = prev.is_some()
                && !member_class_spec
                && !extraneous_head
                && matches!(use_, TagUse::Definition | TagUse::Declaration);
            if let Some(p) = prev {
                if member_class_spec
                    && let Some(q) = qualifier
                    && matches!(use_, TagUse::Definition | TagUse::Declaration)
                    && !is_explicit_inst
                {
                    let s = self.ast.symbols().as_str(n).to_owned();
                    self.diagnose_qualified_tag(q, &s, nloc, qual_nns, None, true);
                }
                if member_class_spec && !self.check_member_tag_spec(p, nloc) {
                    // [temp.expl.spec]/7, diagnosed: a definition is
                    // still parsed, as an unrelated class.
                    if use_ == TagUse::Declaration {
                        return p;
                    }
                    prev = None;
                    // In another class ([temp.expl.spec]/3): clang's tag
                    // is invalid, so later lookups do not find it.
                    conflict |= self.kind_of(self.ctx) == DeclKind::CXXRecord;
                } else if use_ == TagUse::Reference {
                    // (Not marked referenced: clang `ActOnTag` marks no
                    // declaration an elaborated-type-specifier names.)
                    self.check_name_access_as(n, qualifier, p, nloc, LookupKind::Tag);
                    // In clang < 22 (and for `TUK_Friend` in all versions),
                    // elaborated-type-specifier tag lookup resolves
                    // injected-class-names (own, enclosing, inherited, or
                    // class-qualified) to the attribute-less implicit record
                    // and emits no availability diagnostic; clang 22 diagnoses
                    // the class itself for non-friend references, while
                    // qualified friend tags (`friend struct C::C;`) keep the
                    // injected-class-name suppression in both clang 19 and 22.
                    // Explicit instantiation tag lookup emits no availability
                    // warning.
                    if !is_explicit_inst_ref {
                        let injected = (self.clang_compat < 22 || is_friend_ref)
                            && self.is_injected_class_name_use_as(n, qualifier, p, LookupKind::Tag);
                        self.diagnose_type_name_use(p, nloc, injected);
                    }
                    return p;
                } else if use_ == TagUse::Definition {
                    if self.ast.definition(p).is_some() {
                        // Diagnosed as the specialization already
                        // (`respecialized`): no further redefinition error.
                        if self
                            .ast
                            .definition(p)
                            .is_some_and(|d| self.module_merge_hidden_definition(d))
                        {
                            // Silent (spec/modules.md §6): the body is
                            // skipped like a redefinition's.
                            redefined = true;
                            merged_dup = true;
                        } else if !respecialized {
                            redefined = self.diag_tag_redefinition(p, n, nloc);
                        }
                        prev = None;
                    }
                } else if use_ == TagUse::Declaration
                    && self.ast.decls.get(p).misc().friend() != FriendKind::Undeclared
                    // `template<> template<class U> struct A<int>::B;`
                    // declares the member template specialized
                    // ([temp.expl.spec]/16): a new decl (below).
                    && self.templ.member_spec.is_none()
                    // `template<> struct A<int>::B;` declares the member
                    // explicitly specialized ([temp.expl.spec]/1): a new
                    // decl (below), which an incomplete-type note names.
                    && !member_class_spec
                {
                    // `[extern] template struct C<args>::I;` explicitly
                    // instantiates a member class ([temp.explicit]/3).
                    let inst = if qualifier.is_some() {
                        self.act_on_explicit_member_class_inst(p, keyword, qual_nns, nloc)
                    } else {
                        None
                    };
                    if head.is_none() {
                        self.check_member_tag_redeclared(p, nloc);
                    }
                    // A class template redeclaration is a new decl with a
                    // `ClassTemplateDecl` of its own (clang
                    // `CheckClassTemplate`; `finish_template_pattern`
                    // checks its head, [temp.param]/12, /14), and so are a
                    // class redeclaration `struct N; struct N;` and an
                    // enumeration redeclaration `enum class E : int;` (clang
                    // `ActOnTag`, WP-3874): all join `p`'s chain (below).
                    if let Some(inst) = inst {
                        self.module_merge_hidden_redecl(p);
                        return inst;
                    }
                    if head.is_none() && is_enum {
                        self.module_merge_hidden_redecl(p);
                    }
                }
            } else if let Some(q) = qualifier {
                let o = match use_ {
                    TagUse::Reference => self.lookup_qualified(q, n, LookupKind::Nested).decls,
                    _ => Vec::new(),
                };
                if !self.diagnose_tag_reference_non_tag(keyword, n, &o, nloc) {
                    self.diag_qualified_tag_not_found(keyword, n, nloc, q, use_, head.is_some());
                }
                if matches!(use_, TagUse::Definition | TagUse::Declaration)
                    && !extraneous_head
                    && !is_explicit_inst
                {
                    let cur = self.qualified_decl_scope();
                    if !matches!(
                        self.kind_of(cur),
                        DeclKind::CXXRecord
                            | DeclKind::ClassTemplateSpecialization
                            | DeclKind::ClassTemplatePartialSpecialization
                    ) && self.ast.first(cur) != self.ast.first(q)
                        && self.encloses(cur, q)
                    {
                        self.diagnose_template_in_declaration_name(qual_nns, None, nloc);
                    }
                }
                // The recovery tag of a reference is invalid and hidden, so
                // a later `struct A::X` is not found (clang's recovery).
                conflict |= use_ == TagUse::Reference;
            }
            if qualified_member && let Some(q) = qualifier {
                self.check_qualified_member_tag(q, n, nloc);
                let s = self.ast.symbols().as_str(n).to_owned();
                let nns = (!is_explicit_inst).then_some(qual_nns).flatten();
                self.diagnose_qualified_tag(q, &s, nloc, nns, None, false);
                // `export struct S::N {}` ([module.interface]/1; WP-1159).
                self.module_check_export_member(q, &s, nloc);
            }
        }
        let ctx = qualifier.unwrap_or_else(|| {
            self.tag_home(self.tag_decl_context(use_, name.is_some() || is_enum))
        });
        // The parameter hid the lookup: the tag the reference declares is
        // the home context's own, if it has one (clang's redeclaration
        // lookup in the injection scope).
        if param_shadow
            && let Some((n, _)) = name
            && let Some(p) = self
                .ast
                .lookup_local(ctx, DeclName::ident(n))
                .iter()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .find(|&d| is_tag_kind(self.kind_of(d)))
        {
            if !self.tag_matches(p, keyword) {
                self.diag_wrong_tag(sym_str(self, n), loc, p);
            }
            return p;
        }
        let plain_ref = use_ == TagUse::Reference && qualifier.is_none() && prev.is_none();
        if plain_ref
            && !conflict
            && keyword != TagKeyword::Enum
            && let Some((n, _)) = name
        {
            prev = self
                .hidden_friend_tag(ctx, n, keyword)
                .or_else(|| self.hidden_local_friend_tag(ctx, n, keyword));
        }
        let dname = name.map_or(DeclName::EMPTY, |n| DeclName::ident(n.0));
        let mut h = DeclHead::new(ctx, dname, name.map_or(loc, |n| n.1));
        if redefined || unnamed_template {
            h = h.flags(DeclFlags::INVALID); // ledger: born invalid
        }
        h.lexical = Some(if self.is_c() {
            self.c_written_context()
        } else if qualifier.is_some() {
            self.ctx
        } else {
            ctx
        });
        if conflict {
            h.misc = h.misc.with_friend(FriendKind::Undeclared);
            h.flags = h.flags.with(DeclFlags::INVALID); // ledger: born invalid
        }
        if is_enum
            && fixed.is_none()
            && use_ != TagUse::Definition
            && !conflict
            && !redefined
            && let Some((_, nloc)) = name
        {
            self.check_forward_ref_enum(prev, nloc);
        }
        let d = self.new_tag_decl(h, keyword, (scoped, fixed), prev, plain_ref);
        // C's lists hold a tag where it is written, but at block scope.
        if self.is_c() {
            self.collect_stmt_tag(d, self.c_written_context());
        } else {
            self.place_written_tag(d);
        }
        if plain_ref
            && !conflict
            && fixed.is_none()
            && self.records_elaborated_use()
            && let Some((n, at)) = name
        {
            self.note_elaborated_use(n, at, ElaboratedOutcome::Declared(d));
        }
        if use_ == TagUse::Definition
            && !is_enum
            && !self.is_c()
            && loc.is_valid()
            && loc != h.loc
            && self.enclosing_linkage_lang(d) == Some(LinkageLang::C)
        {
            let _ = self.ast.decls.cold.begin_loc.insert(d, loc);
        }
        if let Some(nns) = qual_nns
            && matches!(use_, TagUse::Definition | TagUse::Declaration)
            && !conflict
            && !redefined
        {
            self.builder().set_decl_qualifier(d, nns);
        }
        self.note_born_invalid(d);
        if merged_dup {
            self.note_merged_duplicate(d);
        }
        let proto_tag = self.c_in_proto_tag_scope() && qualifier.is_none() && !conflict;
        if proto_tag && prev.is_none() && (name.is_some() || is_enum) {
            self.c_warn_tag_in_param_list(d);
        }
        if proto_tag
            && prev.is_none()
            && let Some((n, _)) = name
        {
            self.c_declare_proto_tag(n, d);
        }
        if proto_tag
            && is_enum
            && use_ == TagUse::Definition
            && let Some(f) = self.prototype_params.last_mut()
        {
            f.enums.push(d);
        }
        self.finish_member_class_spec(member_class_spec, d);
        // An out-of-line definition (`enum C::E : int { e };`) takes the
        // access of its first declaration, as its enumerators do
        // ([class.access.spec]/1, [class.access]/4).
        self.set_tag_member_access(d);
        let t = self.finish_template_pattern(d);
        if let Some(t) = t {
            if unnamed_template {
                self.invalidate(t);
            }
            if qualifier.is_none() {
                self.set_tag_member_access(t);
            } else if self.templ.member_spec.is_some() {
                self.specialize_member_template(t);
            }
            if qualifier.is_none() && !conflict && !redefined && !self.in_local_scope() {
                self.link_after_pattern_friend_class(t, keyword);
            }
        }
        if redefined {
            // Not visible to later lookups (`diag_tag_redefinition`).
            self.builder().unregister_name(t.unwrap_or(d));
            return d;
        }
        // [basic.scope.pdecl]/7: an elaborated-type-specifier in a local
        // class's member declaration (`void g(struct Q *);`) declares
        // `Q` in the smallest enclosing block scope, that of the class
        // (WP-2506): a later `struct Q { ... };` there redeclares it.
        let block_home = !self.is_c() && self.kind_of(ctx).is_function();
        if let Some((n, _)) = name
            && (self.in_local_scope() || self.c_hoisted_to_block(ctx) || block_home)
            && qualifier.is_none()
            && (!conflict || conflict_visible)
            && !proto_tag
        {
            if self.in_local_scope() {
                self.push_local(n, d);
            } else {
                self.push_local_block(n, d);
            }
        }
        if let Some((n, _)) = name
            && qualifier.is_none()
            && prev.is_none()
            && !conflict
            && use_ != TagUse::Reference
        {
            self.check_using_shadow_conflict_at(d, DeclName::ident(n), Some(loc));
        }
        d
    }

    /// [dcl.enum]/2, [dcl.type.elab]/3: an `enum` declaration or
    /// elaborated-type-specifier with no enum-base that declares an
    /// unscoped enumeration not yet defined (`prev`, if any, is its
    /// earlier declaration) is a forward reference, clang's
    /// `err_forward_ref_enum` at the name. Naming an enumeration declared
    /// earlier with a fixed underlying type is no forward reference (a
    /// plain redeclaration of one was already diagnosed as a mismatch);
    /// redeclaring a defined enumeration is clang's pedantic
    /// `-Wgnu-redeclared-enum`, not reported.
    fn check_forward_ref_enum(&mut self, prev: Option<DeclId>, at: Loc) {
        if let Some(p) = prev
            && (self.ast.definition(p).is_some()
                || self.ast.decls.enumeration(p).is_some_and(EnumData::is_fixed))
        {
            return;
        }
        // C: a GNU extension clang accepts, pedantic only (C17 6.7.2.3p3
        // requires the content before an incomplete enumeration is named).
        let id = if self.is_c() {
            DiagId::sema_c_forward_ref_enum
        } else {
            DiagId::sema_forward_ref_enum
        };
        self.emit(self.diag(id, at));
    }

    /// The declaration `act_on_tag` creates: an enumeration (`scoped`,
    /// `fixed` underlying type), a class a plain elaborated reference
    /// declares in the enclosing namespace, or a class (a template
    /// pattern when a template head is pending).
    fn new_tag_decl(
        &mut self,
        h: DeclHead,
        keyword: TagKeyword,
        (scoped, fixed): (u32, Option<QualType>),
        prev: Option<DeclId>,
        plain_ref: bool,
    ) -> DeclId {
        if keyword == TagKeyword::Enum {
            let fx = fixed.map(|f| (f, self.enum_promotion(f)));
            self.builder().enumeration(h, scoped, fx, prev)
        } else if plain_ref && self.templ.cur.is_none() {
            self.namespace_tag_record(h, Self::tag_kind_of(keyword), prev)
        } else {
            self.mark_pattern_next();
            self.builder().record(h, Self::tag_kind_of(keyword), prev)
        }
    }

    /// [basic.def.odr]/1: diagnoses defining the tag `p` again and
    /// returns true if it has a definition. The new definition is created
    /// invalid and kept out of lookup, so later uses find the first one
    /// (clang's `ActOnTag` makes it anonymous and invalid), and the parser
    /// skips its body ([`Sema::tag_body_skipped`]; spec/sema.md §4.4).
    /// Reports the class or enumeration `d`, just defined, as defined
    /// where `rule` forbids it, at the tag's location (its name, else its
    /// class-key; clang's `err_type_defined_in_*`). `by_name` streams the
    /// tag's identifier, as clang's `ActOnTag` prototype-scope check does
    /// (an unnamed enumeration prints as `(null)`); otherwise its type
    /// (`'(unnamed struct at f.cpp:1:8)'`, `'X::S'`).
    pub fn diag_type_defined_in(&mut self, d: DeclId, rule: TagDefinedIn, by_name: bool) {
        let loc = self.ast.decls.get(d).loc();
        let name = self.ast.decls.get(d).name();
        // clang prints the tag's own type (`getTagDeclType`), fully scoped
        // (`'C::S'`). A tag inside an enumeration is scoped by it at 19
        // (`'E::S'`); clang 22 leaves an unscoped enumeration out (`'S'`),
        // since its scope is transparent, but keeps a scoped one.
        let in_enum = self.tag_in_enum(d);
        let what = if by_name {
            if name.is_empty() {
                "(null)".to_string()
            } else {
                format!("'{}'", self.decl_name_str(name))
            }
        } else if in_enum
            && self.clang_compat >= 22
            && let Some(e) = self.ast.decls.get(d).ctx()
            && !self.is_scoped_enum(e)
        {
            let full = self.decl_ty_str(self.tag_type(d));
            let en = self.decl_ty_str(self.tag_type(e));
            let parent = en.rfind("::").map_or("", |i| &en[..i + 2]);
            match full.strip_prefix(&format!("{en}::")) {
                Some(own) => format!("'{parent}{own}'"),
                None => format!("'{full}'"),
            }
        } else {
            format!("'{}'", self.decl_ty_str(self.tag_type(d)))
        };
        let id = match rule {
            TagDefinedIn::TypeSpecifier => DiagId::sema_type_defined_in_type_specifier,
            TagDefinedIn::Enum => DiagId::sema_type_defined_in_enum,
            TagDefinedIn::ParamType => DiagId::sema_type_defined_in_param_type,
            TagDefinedIn::ResultType => DiagId::sema_type_defined_in_result_type,
            TagDefinedIn::Condition => DiagId::sema_type_defined_in_condition,
            TagDefinedIn::AliasTemplate => DiagId::sema_type_defined_in_alias_template,
        };
        let mut msg = self.diag(id, loc).arg(what);
        if rule == TagDefinedIn::ResultType {
            // Once per function declarator: `struct S {} f(), g();`
            // reports `S` twice at the same location.
            msg = msg.allow_duplicate();
        }
        self.emit(msg);
    }

    /// True if a declaration here is in a function parameter scope
    /// (clang's `getNonFieldDeclScope(S)->isFunctionPrototypeScope()`):
    /// a parameter-declaration-clause up to the end of its declarator,
    /// including default arguments, the exception specification and the
    /// trailing return type, but not a lambda body within them.
    /// C11 6.2.1/4: a tag first declared in a parameter list has
    /// function prototype scope (or the function's block scope, for a
    /// definition), so no other declaration can name it: clang's
    /// `warn_decl_in_param_list` `-Wvisibility`.
    fn c_warn_tag_in_param_list(&mut self, d: DeclId) {
        let t = format!("'{}'", self.decl_ty_str(self.tag_type(d)));
        let msg = self.diag(DiagId::sema_decl_in_param_list, self.ast.decls.get(d).loc());
        self.emit(msg.arg(t));
    }

    pub fn in_prototype_scope(&self) -> bool {
        self.prototype_params.last().is_some_and(|f| f.depth == self.scopes.len())
            || self.scopes.last().is_some_and(|s| s.kind == ScopeKind::Prototype)
    }

    /// True if the tag `d` was declared in an enumeration (an
    /// enumerator's initializer; clang's `err_type_defined_in_enum`).
    pub fn tag_in_enum(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).ctx().is_some_and(|c| self.kind_of(c) == DeclKind::Enum)
    }

    /// Where a tag defined while `ctx` is the current context goes: `ctx`
    /// itself, unless it is a complete class, whose member list is frozen
    /// (spec/ast.md §2.4). That happens only for an ill-formed tag (one
    /// defined in the parameter clause of an out-of-line member function,
    /// [dcl.fct]/17, diagnosed by the caller): it is declared in the
    /// nearest enclosing context that is not a class instead (clang adds it
    /// to the class, WP-962).
    fn tag_home(&self, mut ctx: DeclId) -> DeclId {
        for _ in 0..256 {
            let complete = self
                .ast
                .decls
                .record(ctx)
                .is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE));
            if !complete {
                break;
            }
            match self.ast.decls.get(ctx).ctx() {
                Some(c) => ctx = c,
                None => break,
            }
        }
        ctx
    }

    fn diag_tag_redefinition(&mut self, p: DeclId, n: Symbol, nloc: Loc) -> bool {
        let Some(def) = self.ast.definition(p) else {
            return false;
        };
        let msg = self.diag(DiagId::sema_redefinition, nloc).arg(sym_str(self, n));
        let msg = self.note_prev(msg, def, true);
        self.emit(msg);
        true
    }

    /// True if `d`, just returned by [`Sema::act_on_tag`] for a
    /// definition, is a redefinition whose body the parser skips
    /// (spec/sema.md §4.4; clang neither checks its members nor declares
    /// its enumerators).
    pub fn tag_body_skipped(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).has(DeclFlags::INVALID)
    }

    /// The elaborated-type-specifier of `friend class X;`
    /// ([dcl.type.elab]/4, [class.friend]/11): an unqualified name finds
    /// a class in the innermost enclosing namespace or its subtree.
    /// If no eligible class is found, it declares one in that namespace,
    /// hidden from ordinary lookup.
    fn act_on_friend_tag(
        &mut self,
        keyword: TagKeyword,
        name: Option<(Symbol, Loc)>,
        qualifier: Option<DeclId>,
        scoped: u32,
        fixed: Option<QualType>,
        loc: Loc,
    ) -> DeclId {
        use kiln_ast::FriendBindingRule::{InnermostNamespace, Qualified};
        self.pending_friend_class_head = None;
        self.pending_friend_class_qual = None;
        self.pending_friend_tag_binding = None;
        let ns = self.enclosing_namespace().unwrap_or(self.ast.tu);
        if let (Some((n, nloc)), Some(q)) = (name, qualifier)
            && keyword != TagKeyword::Enum
            && self.has_pending_head()
            && let Some(d) = self.act_on_qualified_friend_class_template(keyword, n, (loc, nloc), q)
        {
            return d;
        }
        let (Some((n, nloc)), None, false) = (name, qualifier, keyword == TagKeyword::Enum) else {
            let mut via = None;
            let d = self.act_on_tag_impl(
                keyword,
                name,
                qualifier,
                None,
                TagUse::Reference,
                scoped,
                fixed,
                loc,
                TagRefMode::Friend(&mut via),
            );
            if qualifier.is_some() && !self.is_invalid_decl(d) {
                self.prepare_friend_tag_binding(Qualified, Some(d), via, false);
            }
            return d;
        };
        if self.has_pending_head() {
            return self.act_on_friend_class_template(keyword, n, (loc, nloc), ns);
        }
        // [temp.local]/6: `friend class T;` naming a template parameter
        // redeclares it (clang's `DiagnoseTemplateParameterShadow` in
        // `ActOnTag`); the friend then declares a new class `T`, so
        // `friend class Ts...;` expands no pack. Tag lookup does not find
        // a non-type parameter: `friend struct T;` then declares `::T`.
        self.check_template_param_shadow_in(n, nloc, true);
        if let Some(d) = self.act_on_local_friend_tag(keyword, n, loc, nloc, false) {
            return d;
        }
        let (selected, ambiguous) = self.lookup_friend_tag(ns, n, nloc);
        let prev = selected.map(|(d, _, _)| d);
        // The class-key cannot name a typedef or template in the same
        // search. Recovery keeps a tag that was also found.
        let types = self.lookup_friend_class_name(ns, n, LookupKind::Elaborated);
        let ty = self.friend_tag_candidates(ns, n, &types).next_back();
        let ty = ty.map(|(d, raw, _)| self.friend_using_typedef_name(ns, n, raw).unwrap_or(d));
        let non_tag = !ambiguous && self.diagnose_friend_tag_non_tag(keyword, n, prev, ty, nloc);
        if let Some((p, raw, rule)) = selected {
            if non_tag || self.tag_matches(p, keyword) {
                self.mark_type_referenced(p);
                if !ambiguous && !non_tag {
                    let injected = self.is_injected_class_name_use_as(n, None, p, LookupKind::Tag);
                    self.diagnose_type_name_use(p, nloc, injected);
                }
                let via = self.ast.shadow_using(raw);
                self.prepare_friend_tag_binding(
                    rule,
                    (!ambiguous).then_some(p),
                    via.filter(|_| !ambiguous),
                    false,
                );
                return p;
            }
            self.diag_wrong_tag(sym_str(self, n), loc, p);
            if !ambiguous {
                let injected = self.is_injected_class_name_use_as(n, None, p, LookupKind::Tag);
                self.diagnose_type_name_use(p, nloc, injected);
            }
        }
        let mut h = DeclHead::new(ns, DeclName::ident(n), nloc);
        h.lexical = Some(self.ctx);
        h.misc = h.misc.with_friend(FriendKind::Undeclared);
        let d = self.namespace_tag_record(h, Self::tag_kind_of(keyword), None);
        self.friend_tag = Some(d);
        self.prepare_friend_tag_binding(InnermostNamespace, Some(d), None, prev.is_none());
        d
    }

    /// The ordinary result through a class scope or at the nearest enclosing
    /// namespace. A directive contributes names at its effective appearance
    /// scope ([namespace.udir]/2), even when its target is declared closer.
    fn lookup_friend_class_name(
        &self,
        ns: DeclId,
        name: Symbol,
        kind: LookupKind,
    ) -> crate::lookup::Found {
        if self.ast.lookup.has_no_using_directives()
            && !self.scopes.walk().any(|(_, s)| s.is_local() && !s.using_dirs.is_empty())
        {
            return self.lookup_name(name, kind);
        }
        let (found, walk) = self.lookup_name_provenance(DeclName::ident(name), kind);
        let in_namespace =
            !walk.in_block && walk.scope.is_some_and(|s| self.ast.first(s) == self.ast.first(ns));
        if found.naming.is_some() || in_namespace { found } else { crate::lookup::Found::default() }
    }

    /// The typedef-name that `friend class-key name;` finds instead of the
    /// class `raw` of namespace `ns`: the latest one, when each
    /// using-declaration through which `ns` has the class names a
    /// typedef-name for it ([`kiln_ast::Ast::using_result`]).
    fn friend_using_typedef_name(&self, ns: DeclId, ident: Symbol, raw: DeclId) -> Option<DeclId> {
        if self.ast.using_result(raw) == raw {
            return None;
        }
        let names = |d: DeclId| self.ast.using_result(d) == d;
        let first = self.ast.first(self.ast.strip_shadow(raw));
        let name = DeclName::ident(ident);
        // A later using-declaration of the class replaces the shadow of an
        // earlier one in the lookup table, so this reads the declarations.
        let usings = self
            .ast
            .redecls_of(ns)
            .flat_map(|opening| self.ast.members(opening))
            .filter(|&d| self.kind_of(d) == DeclKind::Using)
            .flat_map(|using| self.ast.using_shadows(using));
        let mut classes = self.ast.lookup_local(ns, name).iter_ordinary().chain(usings);
        if classes.any(|d| {
            self.ast.first(self.ast.strip_shadow(d)) == first
                && self.ast.decls.get(d).name() == name
                && names(d)
        }) {
            return None;
        }
        let types = self.lookup_friend_class_name(ns, ident, LookupKind::Type);
        self.friend_tag_candidates(ns, ident, &types)
            .rfind(|&(d, raw, _)| self.is_typedef_name(d) && names(raw))
            .map(|(d, _, _)| d)
    }

    /// The closest namespace's own spelling of `target`. Ordinary lookup
    /// merges duplicate results, keeping the nominated spelling in place
    /// of the same target found directly.
    fn exact_friend_class_hit(&self, ns: DeclId, name: Symbol, target: DeclId) -> Option<DeclId> {
        use kiln_ast::FriendBindingRule::InnermostNamespace;
        let first = self.ast.first(target);
        self.ast
            .lookup_local(ns, DeclName::ident(name))
            .iter_ordinary()
            .filter(|&raw| self.ast.decls.hidden_shadow(raw).is_none())
            .filter_map(|raw| self.module_visible_redecl(raw))
            .filter(|&raw| {
                self.ast.first(self.ast.strip_shadow(raw)) == first
                    && self.friend_namespace_binding_rule(ns, raw) == Some(InnermostNamespace)
            })
            .last()
    }

    /// Restricts ordinary lookup of a class-key friend to the closest enclosing
    /// namespace and its descendants, including the declaration scope of a
    /// using-shadow. Class member lookup already supplies the naming class.
    fn friend_tag_candidates<'a>(
        &'a self,
        ns: DeclId,
        name: Symbol,
        lookup: &'a crate::lookup::Found,
    ) -> impl DoubleEndedIterator<Item = (DeclId, DeclId, kiln_ast::FriendBindingRule)> + 'a {
        use kiln_ast::FriendBindingRule::{
            EnclosingClass, InnermostNamespace, InnermostNamespaceSubtree,
        };
        lookup.decls.iter().enumerate().filter_map(move |(i, &d)| {
            let raw = lookup.found.get(i).copied().unwrap_or(d);
            let rule = if lookup.naming.is_some() {
                EnclosingClass
            } else {
                self.friend_namespace_binding_rule(ns, raw)?
            };
            if rule == InnermostNamespaceSubtree
                && let Some(exact) = self.exact_friend_class_hit(ns, name, d)
            {
                return Some((d, exact, InnermostNamespace));
            }
            Some((d, raw, rule))
        })
    }

    /// Includes prior hidden friends in the namespace and its inline set.
    /// A nominated non-inline namespace contributes only visible declarations.
    fn lookup_friend_tag(
        &self,
        ns: DeclId,
        n: Symbol,
        nloc: Loc,
    ) -> (Option<(DeclId, DeclId, kiln_ast::FriendBindingRule)>, bool) {
        let lookup = self.lookup_friend_class_name(ns, n, LookupKind::Tag);
        let mut candidates = self.friend_tag_candidates(ns, n, &lookup);
        let selected = candidates.next_back();
        let ambiguous = lookup.naming.is_none() && candidates.next().is_some();
        if ambiguous {
            let decls: Vec<_> =
                self.friend_tag_candidates(ns, n, &lookup).map(|(d, _, _)| d).collect();
            self.diagnose_ambiguous_reference(DeclName::ident(n), &decls, true, nloc);
        }
        let selected = selected.or_else(|| {
            let local = self.ast.lookup_local(ns, DeclName::ident(n));
            let (d, raw) = local
                .iter()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|raw| (self.ast.using_target(raw).unwrap_or(raw), raw))
                .find(|&(d, _)| is_tag_kind(self.kind_of(d)))?;
            let rule = self.friend_namespace_binding_rule(ns, raw)?;
            Some((d, raw, rule))
        });
        (selected, ambiguous)
    }

    /// In a templated class, a friend class template `d` (its pattern)
    /// redeclares `prev`'s template once instantiated, so it stays off that
    /// template's chain, but its entity is `prev`'s from now on
    /// (`Ast::link_pattern_friend`, spec/ast.md §4.4; WP-5134). Without
    /// one, it is the first declaration of a class template `n` of `ns`
    /// (`list_pattern_friend_class_first`).
    fn link_pattern_friend_class_template(
        &mut self,
        d: DeclId,
        prev: Option<DeclId>,
        keyword: TagKeyword,
        (ns, n): (DeclId, Symbol),
    ) {
        if let Some(p) = prev
            && self.ast.described_template(p).is_some()
            && self.tag_matches(p, keyword)
        {
            self.ast.link_pattern_friend(d, p);
        }
        self.list_pattern_friend_class_first(ns, n, keyword);
    }

    /// WP-5134: the friend class template just declared in a templated
    /// class (`friend_class_template`), if it is the first declaration of
    /// its entity and its head is not matched only per specialization
    /// (WP-3781), redeclares the entity an earlier such friend declared
    /// first, attached to the same module, off the chain
    /// (`Ast::link_pattern_friend`, [temp.friend]/1); else it is listed for
    /// a later declaration of `ns` to be keyed by (`pattern_friend_class_firsts`).
    fn list_pattern_friend_class_first(&mut self, ns: DeclId, n: Symbol, keyword: TagKeyword) {
        let Some(t) = self.friend_class_template else { return };
        if self.ast.first(t) != t || self.friend_head_names_enclosing(t) {
            return;
        }
        let key = self.pattern_friend_class_key(ns, n);
        let earlier = self.pattern_friend_class_firsts.get(&key).and_then(|v| {
            v.iter().copied().find(|&x| {
                self.joins_pattern_friend_class(x, keyword)
                    && self.same_pattern_friend_attachment(t, x)
            })
        });
        if let Some(x) = earlier
            && self.ast.link_pattern_friend(t, x)
        {
            return;
        }
        self.pattern_friend_class_firsts.entry(key).or_default().push(t);
    }

    /// The key of [`Sema::pattern_friend_class_firsts`] for a class template
    /// named `n` declared in context `ctx`: the context whose lookup table
    /// holds the namespace's names (`Ast::lookup_local`'s), through `export`
    /// and linkage-specification blocks to the namespace's first
    /// declaration, so that every block of a reopened namespace, an
    /// importing unit and the unit after a precompiled prefix have one key.
    fn pattern_friend_class_key(&self, ctx: DeclId, n: Symbol) -> (DeclId, Symbol) {
        (self.ast.primary_context(self.ast.redecl_context(ctx)), n)
    }

    /// Whether `x`, a friend class template listed in
    /// [`Sema::pattern_friend_class_firsts`], is still the first declaration
    /// of a valid entity that a class template declared with `keyword`
    /// redeclares (the same class-key kind).
    fn joins_pattern_friend_class(&self, x: DeclId, keyword: TagKeyword) -> bool {
        !self.ast.decls.get(x).has(DeclFlags::INVALID)
            && self.ast.first(x) == x
            && self.pattern_of(x).is_some_and(|p| self.tag_matches(p, keyword))
    }

    /// Whether `a` and `b` are attached to the same module ([module.unit]/7;
    /// a declaration an instantiation made like the declaration it was
    /// instantiated from, WP-1314): only then does one redeclare the entity
    /// a friend of a templated class's pattern declared first as the other
    /// ([basic.link]/11; WP-5134).
    pub(crate) fn same_pattern_friend_attachment(&self, a: DeclId, b: DeclId) -> bool {
        let from = |d: DeclId| {
            let p = self.pattern_of(d).unwrap_or(d);
            self.ast.instantiated_from(p).unwrap_or(p)
        };
        self.ast.module_attachment(from(a)) == self.ast.module_attachment(from(b))
    }

    /// WP-5134: `d`, a first declaration of a function of a namespace
    /// outside any templated class (at namespace scope, a friend of a
    /// non-templated class, or an instantiated friend), declares the entity
    /// a non-template friend function of a templated class's pattern
    /// declared first, if the friend, declared now, would redeclare `d`
    /// (`pattern_friend_prev`): `d` is keyed by that friend
    /// ([namespace.memdef]/3, [temp.friend]/1;
    /// `Ast::link_after_pattern_friend`, spec/ast.md §4.4), a side relation:
    /// `d` stays the first declaration of its own chain, so lookup and every
    /// property read from it do not change. A function template is not
    /// linked: the joining rule covers non-template functions and class
    /// templates only (WP-5145).
    pub(crate) fn link_after_pattern_friend_fn(&mut self, d: DeclId) {
        if self.ast.decls.get(d).has(DeclFlags::INVALID)
            || self.ast.prev(d).is_some()
            || self.ast.first(d) != d
        {
            return;
        }
        let Some((ns, new)) = self.pattern_friend_fn_query(d) else { return };
        // Through the redeclaration index, as the search for `d`'s own
        // previous declaration: a friend that would redeclare `d` has its
        // type, so a large overload set is not scanned.
        let name = self.ast.decls.get(d).name();
        let mut friends: Vec<DeclId> = self
            .redecl_candidates(ns, name, &new)
            .into_iter()
            .filter(|&(x, fl)| {
                !fl.contains(LookupFlags::VIA_INLINE) && x != d && self.keys_pattern_friend_fn(x)
            })
            .map(|(x, _)| x)
            .collect();
        friends.sort_unstable();
        let mut matched = Vec::new();
        for x in friends {
            if self.pattern_friend_fn_redeclares(x).is_some_and(|p| self.ast.first(p) == d) {
                matched.push(x);
            }
        }
        self.link_after_pattern_friends(d, &matched);
    }

    /// `x`, a function of a namespace (through `export` and linkage
    /// specifications) whose type depends on no template parameter and that
    /// has no trailing requires-clause, as the new declaration of a search
    /// for its previous declaration there: the namespace and the query.
    fn pattern_friend_fn_query(&mut self, x: DeclId) -> Option<(DeclId, NewFn)> {
        let n = *self.ast.decls.get(x);
        let (ns, ty) = (self.ast.redecl_context(n.ctx()?), n.ty()?);
        if n.kind() != DeclKind::Function
            || self.ast.types.is_dependent(ty)
            || self.ast.templates.trailing_requires.contains(x)
            || !matches!(self.kind_of(ns), DeclKind::Namespace | DeclKind::TranslationUnit)
        {
            return None;
        }
        let new = NewFn {
            ty,
            head: None,
            requires: None,
            enable_if: self.enable_if_list_of(x),
            is_static: false,
            member_using: false,
            pass_object_size: !self.ast.pass_object_size_params(x).is_empty(),
            explicit_object: self.has_explicit_object(x),
        };
        Some((ns, new))
    }

    /// The function of its namespace that `x`, a non-template friend
    /// function of a templated class's pattern whose type does not depend on
    /// the class's parameters, would redeclare if declared now
    /// (`pattern_friend_prev`; WP-5134).
    pub(crate) fn pattern_friend_fn_redeclares(&mut self, x: DeclId) -> Option<DeclId> {
        let (ns, new) = self.pattern_friend_fn_query(x)?;
        let name = self.ast.decls.get(x).name();
        self.pattern_friend_prev(ns, name, new)
    }

    /// Whether `x` is a non-template friend function of a templated class's
    /// pattern that keys its entity: the entity's first declaration, valid,
    /// not a definition, with a type that depends on none of the class's
    /// parameters and no trailing requires-clause (spec/ast.md §4.4;
    /// WP-5134). A later declaration of its namespace that the friend would
    /// redeclare is keyed by it.
    fn keys_pattern_friend_fn(&self, x: DeclId) -> bool {
        self.kind_of(x) == DeclKind::Function
            && self.is_dependent_friend_fn(x)
            && self.ast.first(x) == x
            && !self.ast.decls.get(x).has(DeclFlags::INVALID)
            && !self.is_pattern_friend_fn_definition(x)
            && !self.ast.templates.trailing_requires.contains(x)
            && self.ast.decls.get(x).ty().is_some_and(|t| !self.ast.types.is_dependent(t))
    }

    /// Whether friend function `x` of a templated class's pattern is a
    /// definition, which keeps a first declaration of its own: it has a
    /// body, or is deleted or explicitly defaulted ([dcl.fct.def.general]/1;
    /// neither of those is the redeclaration group's definition), from its
    /// declaration on (`TemplState::pattern_friend_fn_defs`: the body of a
    /// friend defined in its class is attached at the end of the class).
    pub(crate) fn is_pattern_friend_fn_definition(&self, x: DeclId) -> bool {
        self.kind_of(x) == DeclKind::Function
            && (self.ast.definition(x) == Some(x)
                || self.templ.pattern_friend_fn_defs.contains(&x)
                || self.ast.decls.function(x).is_some_and(|f| {
                    f.spec.is_deleted() || f.spec.defaulted() == Defaulted::Explicit
                }))
    }

    /// WP-5134: the earlier non-template friend function of a templated
    /// class's pattern, attached to the same module, that keys the entity
    /// `f`, another such friend bound to no declaration, declares too: the
    /// one `f`, declared in its namespace now, would redeclare had that
    /// friend been declared there.
    pub(crate) fn earlier_pattern_friend_fn(&mut self, f: DeclId) -> Option<DeclId> {
        let (ns, new) = self.pattern_friend_fn_query(f)?;
        let name = self.ast.decls.get(f).name();
        let found: Vec<DeclId> = self
            .redecl_candidates(ns, name, &new)
            .into_iter()
            .filter(|&(x, fl)| {
                !fl.contains(LookupFlags::VIA_INLINE)
                    && x != f
                    && self.keys_pattern_friend_fn(x)
                    && self.same_pattern_friend_attachment(f, x)
            })
            .map(|(x, _)| x)
            .collect();
        self.pick_pattern_friend_prev(&found, new)
    }

    /// Links `d` after `friends`, friends of templated classes that are each
    /// the first declaration of an entity `d` declares, in declaration
    /// order: the first one keys the entity (`Ast::link_after_pattern_friend`,
    /// which changes no redeclaration group) and the others are linked off
    /// its group (`Ast::link_pattern_friend`). A friend function
    /// definition keeps a first declaration of its own, and a friend
    /// attached to another module than `d` declares another entity
    /// ([basic.link]/11): both are left alone. Returns the friends linked.
    fn link_after_pattern_friends(&mut self, d: DeclId, friends: &[DeclId]) -> Vec<DeclId> {
        let friends: Vec<DeclId> = friends
            .iter()
            .copied()
            .filter(|&x| {
                !self.is_pattern_friend_fn_definition(x)
                    && self.same_pattern_friend_attachment(d, x)
            })
            .collect();
        let Some((&first, rest)) = friends.split_first() else { return Vec::new() };
        let mut linked = vec![first];
        let mut joined = Vec::new();
        for &x in rest {
            if self.ast.link_pattern_friend(x, first) {
                joined.push(x);
            }
        }
        if self.ast.link_after_pattern_friend(d, first) {
            linked.extend(joined);
            return linked;
        }
        debug_assert!(joined.is_empty(), "friends linked to a friend `d` did not key it");
        Vec::new()
    }

    /// WP-5134: `t`, a first declaration of a class template of a
    /// namespace outside any templated class (at namespace scope, or a
    /// friend of a non-templated class), declares the class template a
    /// friend of a templated class's pattern declared first (`template
    /// <class U> friend class X;`, `pattern_friend_class_firsts`): `t` is
    /// keyed by that friend, as the friend, declared now, would redeclare `t`
    /// (`link_pattern_friend_class_template`, `Ast::link_after_pattern_friend`,
    /// spec/ast.md §4.4); `t` stays the first declaration of its own chain.
    fn link_after_pattern_friend_class(&mut self, t: DeclId, keyword: TagKeyword) {
        let n = *self.ast.decls.get(t);
        let (Some(ctx), Some(sym)) = (n.ctx(), n.name().as_ident()) else { return };
        let key = self.pattern_friend_class_key(ctx, sym);
        if n.has(DeclFlags::INVALID)
            || n.kind() != DeclKind::ClassTemplate
            || !matches!(self.kind_of(key.0), DeclKind::Namespace | DeclKind::TranslationUnit)
            || self.ast.prev(t).is_some()
            || self.ast.first(t) != t
        {
            return;
        }
        let Some(friends) = self.pattern_friend_class_firsts.get(&key) else { return };
        let matched: Vec<DeclId> = friends
            .iter()
            .copied()
            .filter(|&x| self.joins_pattern_friend_class(x, keyword))
            .collect();
        let linked = self.link_after_pattern_friends(t, &matched);
        self.unlist_pattern_friend_classes(key, &linked);
    }

    /// WP-5134: `inst`, a friend class template a specialization of a
    /// templated class instantiated from `x`, its pattern's friend that is
    /// the first declaration of its entity (or one linked off such a
    /// friend's group), declares that class template first in its namespace:
    /// it is keyed by the friend that keys the entity, as a later class
    /// template declaration of the namespace is
    /// (`link_after_pattern_friend_class`).
    pub(crate) fn link_instantiated_pattern_friend_class(&mut self, inst: DeclId, x: DeclId) {
        let n = *self.ast.decls.get(x);
        let (Some(ctx), Some(sym)) = (n.ctx(), n.name().as_ident()) else { return };
        let key = self.pattern_friend_class_key(ctx, sym);
        let x = self.ast.first(x);
        if self.ast.decls.get(inst).ctx().map(|c| self.pattern_friend_class_key(c, sym))
            != Some(key)
            || self.ast.prev(inst).is_some()
            || self.ast.first(inst) != inst
            || !self.pattern_friend_class_firsts.get(&key).is_some_and(|v| v.contains(&x))
        {
            return;
        }
        let linked = self.link_after_pattern_friends(inst, &[x]);
        self.unlist_pattern_friend_classes(key, &linked);
    }

    /// WP-5134: `p`, the imported pattern of a friend class template of a
    /// templated class that its module unit listed as the first declaration
    /// of its entity (`list_pattern_friend_class_first`), is listed again
    /// to key a later class template of its namespace in this unit.
    pub(crate) fn list_imported_pattern_friend_class(&mut self, p: DeclId) {
        let t = self.ast.described_template(p).unwrap_or(p);
        let n = *self.ast.decls.get(t);
        let (Some(ctx), Some(sym)) = (n.ctx(), n.name().as_ident()) else { return };
        if n.kind() != DeclKind::ClassTemplate || self.ast.first(t) != t {
            return;
        }
        let key = self.pattern_friend_class_key(ctx, sym);
        let v = self.pattern_friend_class_firsts.entry(key).or_default();
        if !v.contains(&t) {
            v.push(t);
        }
    }

    /// Drops `linked` from [`Sema::pattern_friend_class_firsts`]`[key]`.
    fn unlist_pattern_friend_classes(&mut self, key: (DeclId, Symbol), linked: &[DeclId]) {
        if let Some(v) = self.pattern_friend_class_firsts.get_mut(&key) {
            v.retain(|y| !linked.contains(y));
            if v.is_empty() {
                self.pattern_friend_class_firsts.remove(&key);
            }
        }
    }

    /// WP-5134: links `d`, a friend class template just declared in its own
    /// record, with its entity: in a templated class (`dependent`), as a
    /// pattern friend (`link_pattern_friend_class_template`); in a
    /// non-templated class, when it redeclares nothing, it declares the
    /// template in its namespace now, as a declaration outside the class
    /// does, so it is keyed by a pattern friend that declared it first
    /// (`link_after_pattern_friend_class`, spec/ast.md §4.4).
    fn link_new_friend_class_template(
        &mut self,
        d: DeclId,
        prev: Option<DeclId>,
        keyword: TagKeyword,
        (ns, n): (DeclId, Symbol),
        dependent: bool,
    ) {
        if dependent {
            self.link_pattern_friend_class_template(d, prev, keyword, (ns, n));
        } else if prev.is_none()
            && let Some(t) = self.friend_class_template
        {
            self.link_after_pattern_friend_class(t, keyword);
        }
    }

    /// `template<class U> friend class X;` ([temp.friend]/1): `X` names
    /// a class template of the innermost enclosing namespace (its
    /// injected-class-name is not considered), else declares one there,
    /// hidden from ordinary lookup ([namespace.memdef]/3). The template is
    /// left in [`Sema::friend_class_template`] for `act_on_friend`.
    fn act_on_friend_class_template(
        &mut self,
        keyword: TagKeyword,
        n: Symbol,
        (kw, nloc): (Loc, Loc),
        ns: DeclId,
    ) -> DeclId {
        use kiln_ast::friend_form::FriendBindingRule::EnclosingClass;
        let enclosing_ns = ns;
        let head = self.take_template_head(None);
        // [temp.mem]/2: no member templates in a local class, friend
        // class templates included (clang `CheckClassTemplate`'s
        // `CheckTemplateDeclScope`); the friend is still declared.
        let _ = self.check_template_in_local_class(false, Loc::INVALID);
        // [temp.local]/6 (clang `CheckClassTemplate`; WP-1042).
        self.check_template_param_shadow(n, nloc);
        self.check_friend_class_template_defaults(head);
        // [namespace.memdef]/3 stops the search at the innermost enclosing
        // namespace, so a member class template of an enclosing class
        // (or its injected-class-name) is found by ordinary lookup and
        // befriended as `friend class C::X;` would be (clang
        // `CheckClassTemplate`; libc++ `elements_view::__iterator`'s
        // `template <bool> friend class __sentinel;`).
        let lookup = self.lookup_friend_class_name(ns, n, LookupKind::All);
        let member = lookup.decls.last().and_then(|&d| {
            let t = if self.kind_of(d) == DeclKind::ClassTemplate {
                d
            } else {
                self.injected_template_of(d)?
            };
            let c = self.ast.decls.get(t).ctx()?;
            (self.kind_of(c) == DeclKind::CXXRecord).then_some(t)
        });
        if let Some((t, p)) = member.and_then(|t| self.pattern_of(t).map(|p| (t, p))) {
            self.templ.cur = None;
            if !self.tag_matches(p, keyword) {
                self.diag_wrong_tag(sym_str(self, n), kw, p);
            }
            self.mark_type_referenced(p);
            self.friend_class_template = Some(t);
            self.pending_friend_class_head = Some((head, nloc));
            let via = lookup.found.last().and_then(|&raw| self.ast.shadow_using(raw));
            self.prepare_friend_tag_binding(EnclosingClass, Some(t), via, false);
            return p;
        }
        let local_raw: Vec<DeclId> = self.ast.lookup_local(ns, DeclName::ident(n)).iter().collect();
        let (prev, ns, raw) =
            self.find_friend_class_template_in_namespace(ns, n, &local_raw, &lookup);
        let rule = self.class_template_friend_namespace_rule(enclosing_ns, raw);
        let via = raw.and_then(|d| self.ast.shadow_using(d));
        let dependent = head.is_some_and(|l| self.ast.templates.param_list(l).depth > 0);
        let prev = prev.map(|d| self.pattern_of(d).unwrap_or(d));
        if let Some(p) = prev {
            if self.ast.described_template(p).is_some() {
                if self.tag_matches(p, keyword) {
                    // Inside a templated class (`dependent`), the friend is
                    // only a pattern and is instantiated into `ns` when the
                    // enclosing class is instantiated ([temp.friend]/1,
                    // WP-3781): do not link it into `p`'s redeclaration chain
                    // here (clang `CheckClassTemplate`).
                    if !dependent {
                        // A redeclaration of the template, lexically in the
                        // class (clang's friend `ClassTemplateDecl`); the
                        // befriended entity is its first declaration. It is
                        // visible to ordinary lookup only if `p` is: a
                        // redeclaration of a hidden friend template stays
                        // hidden ([namespace.memdef]/3).
                        let name = DeclName::ident(n);
                        let k = if self.visible_to_ordinary(ns, name, p) {
                            FriendKind::Declared
                        } else {
                            FriendKind::Undeclared
                        };
                        let mut h = DeclHead::new(ns, name, nloc);
                        h.lexical = Some(self.ctx);
                        h.misc = h.misc.with_friend(k);
                        self.mark_pattern_next();
                        let latest = self.ast.latest(p);
                        let d = self.builder().record(h, Self::tag_kind_of(keyword), Some(latest));
                        self.friend_class_template = self.finish_template_pattern(d);
                        self.prepare_friend_tag_binding(
                            rule,
                            self.friend_class_template,
                            via,
                            false,
                        );
                        return d;
                    }
                } else {
                    self.diag_wrong_tag(sym_str(self, n), kw, p);
                }
            } else if head.is_some() {
                // clang: "redefinition of 'X' as different kind of symbol".
                let msg =
                    self.diag(DiagId::sema_redefinition_different_kind, nloc).arg(sym_str(self, n));
                let msg = self.note_prev(msg, p, false);
                self.emit(msg);
                self.templ.cur = None;
                return p;
            }
        }
        if prev.is_none()
            && let Some(d) =
                self.friend_class_template_using_conflict(keyword, &local_raw, (kw, nloc), ns)
        {
            return d;
        }
        let mut h = DeclHead::new(ns, DeclName::ident(n), nloc);
        h.lexical = Some(self.ctx);
        h.misc = h.misc.with_friend(FriendKind::Undeclared);
        self.mark_pattern_next();
        let d = self.builder().record(h, Self::tag_kind_of(keyword), None);
        self.friend_class_template = self.finish_template_pattern(d);
        self.link_new_friend_class_template(d, prev, keyword, (ns, n), dependent);
        let candidate = if dependent {
            prev.and_then(|p| self.ast.described_template(p))
        } else {
            self.friend_class_template
        };
        self.pending_friend_tag_binding = Some(kiln_ast::FriendBinding {
            rule,
            bound: candidate,
            via,
            introduces: prev.is_none() && !dependent,
            deferred_to_instantiation: dependent && candidate.is_none(),
        });
        d
    }

    /// Matches a class-template friend in the namespace and its descendants.
    fn find_friend_class_template_in_namespace(
        &self,
        ns: DeclId,
        name: Symbol,
        local_raw: &[DeclId],
        lookup: &crate::lookup::Found,
    ) -> (Option<DeclId>, DeclId, Option<DeclId>) {
        let prev =
            local_raw.iter().copied().rev().find(|&d| {
                is_tag_kind(self.kind_of(d)) || self.kind_of(d) == DeclKind::ClassTemplate
            });
        // Else a class template that ordinary lookup finds in a namespace
        // nested in `ns` (an unnamed namespace's, through its implicit
        // using-directive, or a nested namespace's through a using-declarator
        // in `ns`) is the one redeclared, in its own namespace
        // (clang `CheckClassTemplate`: `OutermostContext->Encloses`).
        if let Some(d) = prev {
            (Some(d), ns, Some(d))
        } else {
            let nested_in_ns = |d: DeclId| {
                let c = self.ast.decls.get(d).ctx()?;
                (self.kind_of(d) == DeclKind::ClassTemplate
                    && self.kind_of(c) == DeclKind::Namespace
                    && self.ast.first(c) != self.ast.first(ns)
                    && self.encloses(ns, c))
                .then_some((d, c))
            };
            let nested = lookup
                .decls
                .last()
                .copied()
                .and_then(nested_in_ns)
                .map(|(d, c)| {
                    let raw = self
                        .exact_friend_class_hit(ns, name, d)
                        .or_else(|| lookup.found.last().copied())
                        .unwrap_or(d);
                    (d, c, raw)
                })
                .or_else(|| {
                    local_raw
                        .iter()
                        .copied()
                        .filter(|&d| self.kind_of(d) == DeclKind::UsingShadow)
                        .find_map(|s| {
                            nested_in_ns(self.ast.strip_shadow(s)).map(|(d, c)| (d, c, s))
                        })
                });
            nested.map_or((None, ns, None), |(d, c, raw)| (Some(d), c, Some(raw)))
        }
    }

    /// [temp.friend]/1, [dcl.meaning.general]/3.5, [namespace.udecl]/11,
    /// [basic.scope.scope]/4, /6: an unqualified friend class template that
    /// matches no prior declaration in `ns` (nor a class template of a
    /// namespace `ns` encloses) declares a new class template in `ns`, which
    /// conflicts with any using-declarator of the same name in `ns` (clang
    /// `CheckClassTemplate` / `CheckUsingShadowDecl`). Recovers with an invalid
    /// anonymous record neither registered in `ns`'s lookup nor recorded as a
    /// friend.
    fn friend_class_template_using_conflict(
        &mut self,
        keyword: TagKeyword,
        local_raw: &[DeclId],
        (kw, nloc): (Loc, Loc),
        ns: DeclId,
    ) -> Option<DeclId> {
        let s = local_raw.iter().copied().find(|&d| self.kind_of(d) == DeclKind::UsingShadow)?;
        let t = self.ast.strip_shadow(s);
        let msg = self
            .diag(DiagId::sema_using_decl_conflict_reverse, kw)
            .with_note(self.diag(DiagId::note_using_decl_target, self.decl_loc(t)))
            .with_note(self.diag(DiagId::note_using_decl, self.decl_loc(s)));
        self.emit(msg);
        self.templ.cur = None;
        let mut h = DeclHead::new(ns, DeclName::EMPTY, nloc);
        h.lexical = Some(self.ctx);
        h.misc = h.misc.with_friend(FriendKind::Undeclared);
        let d = self.namespace_tag_record(h, Self::tag_kind_of(keyword), None);
        self.invalidate(d);
        Some(d)
    }

    /// `template<class U> friend class N::X;` ([temp.friend]/1,
    /// [dcl.type.elab]/4): a qualified name befriends the class template
    /// `N::X` that qualified lookup finds (a member template of the
    /// current instantiation too: `template<bool> friend class A<T>::B;`);
    /// no declaration is introduced. The template is left in
    /// [`Sema::friend_class_template`] for `act_on_friend`. Another kind
    /// of entity is clang's "redefinition as different kind of symbol";
    /// nothing found in a namespace is its "friend declaration does not
    /// match". `None` when nothing is found in a class (the caller
    /// reports it).
    fn act_on_qualified_friend_class_template(
        &mut self,
        keyword: TagKeyword,
        n: Symbol,
        (kw, nloc): (Loc, Loc),
        q: DeclId,
    ) -> Option<DeclId> {
        // [dcl.meaning]/1, [namespace.memdef]: a qualified friend in a
        // namespace searches that namespace and its inline namespace set,
        // never namespaces nominated by using-directives; a class qualifier
        // searches only that class itself, never base classes (WP-3806).
        let found = if matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit) {
            self.lookup_in_written_namespace(q, DeclName::ident(n), LookupKind::All, nloc)
        } else if self.kind_of(q) == DeclKind::CXXRecord {
            let def = self.ast.definition(q).unwrap_or(q);
            self.lookup_in(def, n, LookupKind::All)
        } else {
            self.lookup_qualified(q, n, LookupKind::All)
        };
        let t = found.decls.iter().copied().find(|&d| self.kind_of(d) == DeclKind::ClassTemplate);
        if t.is_none()
            && found.is_empty()
            && !matches!(
                self.kind_of(q),
                DeclKind::Namespace | DeclKind::TranslationUnit | DeclKind::CXXRecord
            )
        {
            return None;
        }
        if t.is_none()
            && found.is_empty()
            && self.kind_of(q) == DeclKind::CXXRecord
            && self.is_dependent_ctx(q)
        {
            return None;
        }
        // The friend's own template head declares nothing; its equivalence
        // against the target's head is checked at the declaration outside a
        // template and at instantiation inside one (`declare_friend_type` /
        // `Substituter::check_friend_class_head`). It is matched
        // to the qualifier first: an implicitly instantiated class there
        // takes `template<>` only (`template<int M> friend struct
        // Bq<8>::Z;`: clang's `err_template_param_list_matches_nontemplate`
        // at `template`, from `MatchTemplateParametersToScopeSpecifier`;
        // nothing is befriended, WP-3140). A qualifier naming a class
        // template (the current instantiation, `template<bool> friend
        // class take<V>::sentinel;` in a member defined out of its class)
        // has its parameters matched by the enclosing heads already: the
        // head is the friend's own, as before.
        let head = if self.qualifier_names_class_template(q) {
            self.take_template_head(None)
        } else {
            self.take_template_head_of(Some(q), true)
        };
        let mismatch = std::mem::take(&mut self.templ.head_mismatch);
        if !mismatch {
            self.check_friend_class_template_defaults(head);
        }
        self.templ.cur = None;
        let pattern = t.and_then(|t| self.pattern_of(t).map(|p| (t, p))).filter(|_| !mismatch);
        let Some((t, p)) = pattern else {
            if mismatch {
                let mut h = DeclHead::new(q, DeclName::ident(n), nloc);
                h.lexical = Some(self.ctx);
                h.misc = h.misc.with_friend(FriendKind::Undeclared);
                let d = self.builder().record(h, Self::tag_kind_of(keyword), None);
                self.invalidate(d);
                return Some(d);
            }
            let msg = if let Some(&other) = found.decls.first() {
                let msg =
                    self.diag(DiagId::sema_redefinition_different_kind, nloc).arg(sym_str(self, n));
                self.note_prev(msg, other, true)
            } else {
                self.diag(DiagId::sema_friend_def_no_match, nloc)
                    .arg(sym_str(self, n))
                    .arg(self.qualifier_desc(q))
            };
            self.emit(msg);
            // Recovery: an invalid class, hidden from lookup.
            let mut h = DeclHead::new(q, DeclName::ident(n), nloc);
            h.lexical = Some(self.ctx);
            h.misc = h.misc.with_friend(FriendKind::Undeclared);
            let d = self.builder().record(h, Self::tag_kind_of(keyword), None);
            self.invalidate(d);
            return Some(d);
        };
        if !self.tag_matches(p, keyword) {
            self.diag_wrong_tag(sym_str(self, n), kw, p);
        }
        self.mark_type_referenced(p);
        self.friend_class_template = Some(t);
        self.pending_friend_class_head = Some((head, nloc));
        let via = found
            .decls
            .iter()
            .position(|&d| d == t)
            .and_then(|i| found.shadow(i))
            .and_then(|shadow| self.ast.shadow_using(shadow));
        self.prepare_friend_tag_binding(
            kiln_ast::FriendBindingRule::Qualified,
            Some(t),
            via,
            false,
        );
        Some(p)
    }

    fn check_enum_redecl(
        &mut self,
        p: DeclId,
        scoped: u32,
        fixed: Option<QualType>,
        loc: Loc,
        use_: TagUse,
    ) {
        if use_ == TagUse::Reference && fixed.is_none() && scoped == 0 {
            return;
        }
        let base = self.ast.definition(p).unwrap_or_else(|| self.ast.first(p));
        let Some(pe) = self.ast.decls.enumeration(base).copied() else { return };
        let prev_scoped = pe.flags & EnumData::SCOPED != 0;
        let msg = if prev_scoped != (scoped != 0) {
            Some(self.diag(DiagId::sema_enum_scoped_mismatch, loc).arg(if prev_scoped {
                "1"
            } else {
                "0"
            }))
        } else if pe.is_fixed() && fixed.is_none() {
            Some(self.diag(DiagId::sema_enum_fixed_redecl_unfixed, loc))
        } else if !pe.is_fixed() && fixed.is_some() {
            Some(self.diag(DiagId::sema_enum_unfixed_redecl_fixed, loc))
        } else {
            match (pe.int_type, fixed) {
                (Some(a), Some(b)) if !self.ast.types.same_type(a, b) => Some(
                    self.diag(DiagId::sema_enum_redeclare_type_mismatch, loc)
                        .arg(self.ty_arg(b))
                        .arg(self.ty_arg(a)),
                ),
                _ => None,
            }
        };
        if let Some(m) = msg {
            let m = self.note_prev(m, p, false);
            self.emit(m);
        }
    }

    /// The head of a class definition (before its base clause): the class
    /// becomes the current context, and its declaration extent opens
    /// (spec/ast.md §18.14.11, WP-5055 addendum A1).
    pub fn act_on_start_record_definition(&mut self, r: DeclId) {
        self.start_record_definition(r);
        let extent = self.begin_class_extent(r);
        if let Some(b) = self.classes.last_mut() {
            b.decl_extent = extent;
        }
    }

    /// The start of a synthesized or reflection-defined class (no head is
    /// parsed): its extent opens at its `}`, as for a closure type.
    pub(crate) fn start_synthesized_record_definition(&mut self, r: DeclId) {
        self.start_record_definition(r);
    }

    fn start_record_definition(&mut self, r: DeclId) {
        // clang's `AddAlignmentAttributesForRecord`: the `#pragma pack`
        // value in effect where the definition begins.
        let pack = self.ambient().pack.current.max_field_align();
        if pack != 0 {
            let _ = self.ast.decls.cold.record_pack.insert(r, pack);
        }
        // `AddMsStructLayoutForRecord`: `#pragma ms_struct on`.
        self.ms_struct_from_pragma(r);
        let _ = self.builder().begin_record_definition(r);
        let tag = self.ast.decls.record(r).map_or(TagKind::Struct, |x| x.tag);
        let mut build = ClassBuild::new(r, tag, self.ctx);
        build.heads = self.templ.heads.len();
        self.classes.push(build);
        self.defining.push(r);
        self.scopes.push(Scope::new(ScopeKind::Record, Some(r)));
        self.ctx = r;
    }

    /// `}` of a class definition ([class.mem]/8: complete from here).
    /// `then_semi` says the `}` is followed by `;`: an unnamed class so
    /// followed is an anonymous struct/union ([class.union.anon]), which
    /// must be known before the definition's bits freeze.
    /// A `[[no_unique_address]]` field of empty class type, a subobject
    /// of zero size ([intro.object]/9) that leaves its class empty
    /// ([meta.unary.prop] `is_empty`; clang `FieldDecl::isZeroSize`).
    pub(crate) fn is_zero_size_field(&self, f: DeclId) -> bool {
        let nua =
            self.ast.decls.field(f).is_some_and(FieldData::no_unique_address) || self.has_nua(f);
        nua && self
            .ast
            .decls
            .get(f)
            .ty()
            .and_then(|t| self.ast.types.as_record(t))
            .and_then(|d| self.ast.definition(d))
            .and_then(|d| self.ast.decls.record(d))
            .is_some_and(|x| x.defn.contains(DefinitionBits::EMPTY))
    }

    /// Class `r`, being defined, is invalid (clang `setInvalidDecl` on
    /// the record): an invalid field, base or member class subobject
    /// ([class.mem]; spec/sema-class.md §2.3). Uses that need it
    /// complete before its `}` are quiet, and at its `}` it is flagged
    /// [`DeclFlags::INVALID`], so its layout is clang's size and
    /// alignment 1 (spec/abi.md §1).
    pub(crate) fn invalidate_defining(&mut self, r: DeclId) {
        if self.defining.contains(&r) {
            let _ = self.invalid_defining.insert(r);
        }
    }

    /// A field type that makes its class invalid: a (possibly multi-
    /// dimensional array of) class whose definition is invalid (clang
    /// marks the field invalid; an anonymous struct or union counts).
    fn has_invalid_class_type(&self, f: DeclId) -> bool {
        let Some(t) = self.ast.decls.get(f).ty() else { return false };
        let t = self.field_complete_type(t);
        self.ast
            .types
            .as_record(t)
            .and_then(|d| self.ast.definition(d))
            .is_some_and(|d| self.ast.decls.get(d).has(DeclFlags::INVALID))
    }

    /// The definition bits read off `r`'s fields at its `}`
    /// (`HAS_MUTABLE_FIELDS`, `HAS_VARIANT_MEMBERS`, `EMPTY`), and whether
    /// a field of an invalid class type makes `r` invalid (spec/sema-class.md
    /// §2.3).
    fn record_field_bits(&mut self, r: DeclId, mut bits: DefinitionBits) -> (DefinitionBits, bool) {
        let mut invalid = false;
        let fields: Vec<DeclId> = self.ast.decls.members(r).collect();
        let mut any_storage = false;
        for f in fields {
            if self.ast.decls.get(f).kind() != DeclKind::Field {
                continue;
            }
            if self.has_invalid_class_type(f) {
                self.invalidate(f);
                invalid = true;
            }
            let fd = self.ast.decls.field(f).copied();
            if fd.is_some_and(|x| x.flags & FieldData::MUTABLE != 0) {
                bits = bits.with(DefinitionBits::HAS_MUTABLE_FIELDS);
            }
            let anon_union = self
                .ast
                .decls
                .get(f)
                .ty()
                .and_then(|t| self.ast.types.as_record(t))
                .and_then(|d| self.ast.decls.record(d))
                .is_some_and(|x| {
                    x.tag == TagKind::Union && x.defn.contains(DefinitionBits::ANONYMOUS)
                });
            if anon_union {
                bits = bits.with(DefinitionBits::HAS_VARIANT_MEMBERS);
            }
            // Only a zero-width bit-field and a zero-size subobject leave
            // the class empty: an unnamed bit-field of non-zero width is
            // storage (Itanium C++ ABI §1.1 "empty class"; clang
            // `FieldDecl::isZeroSize`).
            let zero_width_unnamed = self.ast.decls.get(f).name().is_empty()
                && fd
                    .and_then(|x| x.bit_width)
                    .is_some_and(|w| conv::eval_width(self, w) == Some(0));
            if !zero_width_unnamed && !self.is_zero_size_field(f) {
                any_storage = true;
            }
        }
        if !any_storage {
            bits = bits.with(DefinitionBits::EMPTY);
        }
        (bits, invalid)
    }

    pub fn act_on_finish_record_definition(&mut self, r: DeclId, then_semi: bool) {
        self.check_field_named_as_class(r);
        self.module_check_class_exposure(r);
        self.scopes.pop();
        let mut build = self.classes.pop_if(|c| c.record == r);
        self.defining.retain(|&d| d != r);
        let mut invalid = self.invalid_defining.remove(&r);
        self.ctx = build.as_ref().map_or_else(
            || {
                self.ast
                    .decls
                    .lexical_ctx(r)
                    .or_else(|| self.ast.decls.get(r).ctx())
                    .unwrap_or(self.ast.tu)
            },
            |b| b.outer,
        );
        let mut bits = DefinitionBits::COMPLETE
            .with(DefinitionBits::AGGREGATE)
            .with(DefinitionBits::STANDARD_LAYOUT)
            .with(DefinitionBits::TRIVIALLY_COPYABLE)
            .with(DefinitionBits::TRIVIAL_DEFAULT_CTOR)
            .with(DefinitionBits::TRIVIAL_COPY_CTOR)
            .with(DefinitionBits::TRIVIAL_MOVE_CTOR)
            .with(DefinitionBits::TRIVIAL_COPY_ASSIGN)
            .with(DefinitionBits::TRIVIAL_MOVE_ASSIGN)
            .with(DefinitionBits::TRIVIAL_DTOR)
            .with(DefinitionBits::LITERAL)
            .with(DefinitionBits::STRUCTURAL);
        if self.ast.decls.record(r).is_some_and(|x| x.lambda.is_some()) {
            // [expr.prim.lambda.closure]/2: a closure type is not an
            // aggregate. The rules that read the bits of a class being
            // finished, such as the deleted copy assignment operator of a
            // closure with a capture (/13), see that it is a closure type.
            bits = bits.without(DefinitionBits::AGGREGATE).with(DefinitionBits::LAMBDA);
            let captures = self
                .ast
                .decls
                .record(r)
                .is_some_and(|x| x.defn.contains(DefinitionBits::LAMBDA_CAPTURES));
            if captures {
                // A closure with a capture has no default constructor
                // ([expr.prim.lambda.closure]/13), so it is not trivial
                // (clang `hasTrivialDefaultConstructor` needs
                // `hasDefaultConstructor`), and not POD.
                bits = bits
                    .with(DefinitionBits::LAMBDA_CAPTURES)
                    .without(DefinitionBits::TRIVIAL_DEFAULT_CTOR);
            } else if self.std < kiln_lex::Std::Cxx20 {
                // Before C++20 no closure type has a default constructor
                // (C++17 [expr.prim.lambda.closure]), so a captureless
                // closure is not trivial and not POD either: `__is_trivial`
                // is false and a local closure variable is not initialized
                // by a copy from a constant (clang `IsConstantAggregate`;
                // WP-1520).
                bits = bits.without(DefinitionBits::TRIVIAL_DEFAULT_CTOR);
            }
        }
        let (mut bits, invalid_field) = self.record_field_bits(r, bits);
        invalid |= invalid_field;
        // §5.8: flexible array members.
        if self.check_flexible_array_members(r) {
            bits = bits.with(DefinitionBits::HAS_FLEXIBLE_ARRAY_MEMBER);
        }
        // A union's members are variant members; one with none has none
        // (clang `hasVariantMembers`; P2002 lets such a union default
        // `operator==`, [class.compare.default]/2).
        if self.ast.decls.record(r).is_some_and(|x| x.tag == TagKind::Union)
            && self.ast.decls.members(r).any(|f| self.ast.decls.get(f).kind() == DeclKind::Field)
        {
            bits = bits.with(DefinitionBits::HAS_VARIANT_MEMBERS);
        }
        if then_semi && self.ast.decls.get(r).name() == DeclName::EMPTY {
            bits = bits.with(DefinitionBits::ANONYMOUS);
        }
        let bits = self.class_bits(r, build.as_ref(), bits);
        let bits = self.virtual_class_bits(r, bits);
        // Special members (spec/sema-class.md §4.1, §4.2, §4.4), after
        // selecting the destructor among prospective ones (sema-class.md §4.7.1)
        // and the eligible other special members (§4.7.2). A class no
        // instantiation extent is open for reads them in its declaration
        // extent, open from its head, or from here for a class with no
        // start hook (spec/ast.md §18.14.11, WP-5033 r2, WP-5055 A1).
        let completion = match build.as_mut().and_then(|b| b.decl_extent.take()) {
            Some(me) => Some(me),
            None => self.begin_class_extent(r),
        };
        self.select_destructor(r);
        self.select_eligible_special_members(r);
        let bits = self.special_member_bits(r, bits);
        let bits = self.finish_special_members(r, bits);
        let bits = self.trivial_abi_bits(r, bits);
        self.check_transparent_union(r);
        self.check_ms_struct_class(r, bits);
        // P2719: type-aware `operator new`/`delete` come in pairs (`alloc_decl`).
        self.check_type_aware_allocator_pairs(r);
        // [class.compare.default]/4: the implicit `operator==`s.
        let mut friends =
            build.as_mut().map(|b| std::mem::take(&mut b.friends)).unwrap_or_default();
        self.declare_implicit_equality(r, &mut friends);
        if let Some(b) = &mut build {
            b.friends = friends;
        }
        if let Some(b) = &build {
            let _ = self.builder().set_friends(r, &b.friends);
        }
        self.builder().complete_record_definition(r, bits);
        if invalid {
            self.invalidate(r);
        } else {
            self.check_extern_c_compat(r);
        }
        let own = self.own_aligned(r);
        self.check_alignas_underalignment(r, &own);
        self.hide_inherited_ctors(r);
        self.check_pending_defaulted(r);
        self.end_class_extent(completion, r);
        self.act_on_complete_virtual(r);
        self.note_pattern_member_spec_defined(r);
        self.note_template_spec_defined(r);
    }

    /// `{` of an enumeration definition.
    pub fn act_on_start_enum_definition(&mut self, e: DeclId) {
        let _ = self.builder().begin_enum_definition(e);
        let fixed = self
            .ast
            .decls
            .enumeration(e)
            .and_then(|x| if x.is_fixed() { x.int_type } else { None });
        self.enums.push(EnumBuild {
            decl: e,
            outer: self.ctx,
            fixed,
            last: None,
            enumerators: Vec::new(),
            pre_types: Vec::new(),
        });
        self.scopes.push(Scope::new(ScopeKind::Enum, Some(e)));
        self.ctx = e;
    }

    /// The type of enumerator `d` while its enumeration is being defined
    /// ([dcl.enum]/5), if it is.
    pub(crate) fn enumerator_pre_brace_type(&self, d: DeclId) -> Option<QualType> {
        self.enums.iter().rev().find_map(|b| b.pre_types.iter().find(|x| x.0 == d).map(|x| x.1))
    }

    /// The type of a use of enumerator `d` (of enumeration type `en`)
    /// whose C++ type is `t`. C17 6.7.2.2p3: an enumeration constant is
    /// an `int`; clang's `ActOnEnumBody` keeps that for a value `int`
    /// represents in an enumeration without a fixed underlying type, and
    /// otherwise gives the constant the underlying type. C23 6.7.2.2p15
    /// (clang 22's `ActOnEnumBody`, in every C mode, and GCC): once the
    /// enumeration is complete, its constants are all `int` only if every
    /// value is representable as an `int`; otherwise every constant has
    /// the enumerated type, which a use sees as its underlying type.
    pub(crate) fn c_enumerator_type(&self, d: DeclId, en: QualType, t: QualType) -> QualType {
        if !self.is_c() {
            return t;
        }
        let data = conv::rank::enum_data(self, en);
        let fixed = data.is_some_and(|x| x.flags & EnumData::FIXED != 0);
        let value = self.ast.decls.enumerator(d).and_then(|x| x.value);
        let value = value.and_then(|v| self.const_int(v));
        let all_int = match data.and_then(|x| x.int_type) {
            Some(it) if self.clang_compat >= 22 => self.c_enum_values_fit_int(en, it),
            _ => true,
        };
        if !fixed && all_int && value.is_some_and(|v| i32::try_from(v).is_ok()) {
            return QualType::INT;
        }
        match data.and_then(|x| x.int_type) {
            Some(it) if self.ast.types.as_enum(t).is_some() => it,
            _ => t,
        }
    }

    /// Whether every value of the complete C enumeration `en`, whose
    /// underlying type is `it`, is representable as an `int` (C23
    /// 6.7.2.2p15). The underlying type is the narrowest that fits, so
    /// only an `unsigned int` one needs its values scanned.
    fn c_enum_values_fit_int(&self, en: QualType, it: QualType) -> bool {
        let width = conv::rank::int_width(self, it).unwrap_or(32);
        if width < 32 || self.ast.types.canonical(it) == QualType::INT {
            return true;
        }
        if width > 32 || self.ast.types.canonical(it) != QualType::UINT {
            return false;
        }
        let Some(e) = self.ast.types.as_enum(en) else { return true };
        let e = self.ast.definition(e).unwrap_or(e);
        self.ast.decls.members(e).all(|m| {
            let v = self.ast.decls.enumerator(m).and_then(|x| x.value);
            v.and_then(|v| self.const_int(v)).is_none_or(|v| i32::try_from(v).is_ok())
        })
    }

    /// Applies class-type conversion to a non-C enumerator initializer:
    /// converted constant expression for a fixed underlying type, contextual
    /// integral constant expression otherwise. Returns `None` after an error.
    fn convert_enumerator_init(
        &mut self,
        build: &EnumBuild,
        ie: ExprId,
    ) -> Option<(ExprId, Option<ExprId>)> {
        let ity = self.ast.exprs.get(ie).ty();
        if self.is_error_type(ity) || self.is_c() {
            return Some((ie, None));
        }
        if let Some(f) = build.fixed {
            let e = build.decl;
            let ok_direct = self.ast.types.is_integral(ity)
                || self
                    .ast
                    .types
                    .as_enum(ity)
                    .is_some_and(|en| !self.is_scoped_enum(en) || en == e);
            if !ok_direct {
                let (conv, pre) = self.convert_cce_integral(ie, f)?;
                return Some((conv, Some(pre)));
            }
        } else if self.ast.types.as_record(ity).is_some() {
            let c = self.convert_ice_class(ie)?;
            if c == ie {
                let d = self
                    .diag(DiagId::sema_ice_not_integral, self.begin_loc(ie))
                    .arg(self.ty_arg(ity))
                    .range(self.expr_range(ie));
                self.emit(d);
                return None;
            }
            return Some((c, None));
        }
        Some((ie, None))
    }

    /// The value and the converted initializer of an enumerator whose
    /// initializer is `ie` ([dcl.enum]/5).
    fn enumerator_init(&mut self, build: &EnumBuild, ie: ExprId) -> (Option<i128>, Option<ExprId>) {
        let e = build.decl;
        let mut value: Option<i128> = None;
        let mut init_e = None;
        if self.expr_is_value_dependent(ie) {
            return (None, Some(ie));
        }
        let Some((ie, pre_fixed)) = self.convert_enumerator_init(build, ie) else {
            return (None, None);
        };
        let ity = self.ast.exprs.get(ie).ty();
        let t = &self.ast.types;
        let ok_ty = t.is_integral(ity)
            || t.as_enum(ity).is_some_and(|en| !self.is_scoped_enum(en) || en == e);
        if !ok_ty && !self.is_error_type(ity) && self.is_c() {
            // C: clang `VerifyIntegerConstantExpression`'s
            // `err_ice_not_integral`, at the value's first token (WP-1312).
            let d = self
                .diag(DiagId::sema_ice_not_integral_c, self.begin_loc(ie))
                .arg(self.ty_arg(ity));
            self.emit(d);
        } else if !ok_ty && !self.is_error_type(ity) {
            let d = self.not_ice_diag(DiagId::sema_expr_not_ice, self.ast.exprs.get(ie).loc());
            self.emit(d);
        } else if !self.is_error_type(ity) {
            let mut c = conv::lvalue_to_rvalue(self, ie);
            let mut narrowed = None;
            let cty = if let Some(f) = build.fixed {
                // [dcl.enum]/5: a converted constant expression, so a
                // narrowing value is ill-formed ([expr.const]/12).
                let check_e = pre_fixed.unwrap_or(c);
                narrowed = self.fold_int(check_e).filter(|&raw| !self.fits(f, raw));
                if pre_fixed.is_none() {
                    c = conv::implicit_convert(self, c, f, ConvCtx::Initialization).unwrap_or(c);
                }
                f
            } else {
                let cty = self.ast.exprs.get(c).ty();
                if self.ast.types.as_enum(cty).is_some() { QualType::INT } else { cty }
            };
            let c = if build.fixed.is_some() {
                self.act_on_constant_full_expr(c)
            } else {
                self.act_on_ice_full_expr(c)
            };
            // After the full-expression's conversion warnings, as in clang
            // (`BuildConvertedConstantExpression`).
            if let Some(raw) = narrowed {
                let msg = self
                    .diag(DiagId::sema_cce_narrowing_value, self.begin_loc(ie))
                    .arg("enumerator value")
                    .arg(raw.to_string())
                    .arg(self.ty_arg(cty));
                self.emit(msg);
            }
            // A converted constant expression for a fixed underlying
            // type ([dcl.enum]/5), else an integral constant expression.
            let at = self.begin_loc(ie);
            let ctx = if build.fixed.is_some() {
                EvalContext::converted(at)
            } else {
                EvalContext::new(EvalKind::Other, at)
            };
            let v = match self.eval_int(c, ctx) {
                Ok(v) => {
                    if narrowed.is_none()
                        && let Some(f) = build.fixed
                        && let Some(pre) = pre_fixed
                        && let Ok(raw) = self.eval_int(pre, EvalContext::converted(at))
                        && !self.fits(f, raw)
                    {
                        let msg = self
                            .diag(DiagId::sema_cce_narrowing_value, at)
                            .arg("enumerator value")
                            .arg(raw.to_string())
                            .arg(self.ty_arg(cty));
                        self.emit(msg);
                    }
                    Some(v)
                }
                // clang `CheckEnumConstant`: a converted constant
                // expression `enumerator value is not a constant
                // expression`; otherwise an integral constant expression
                // that may be folded (`AllowFold`).
                Err(mut f) if build.fixed.is_some() => {
                    let at = Self::fold_lone_invalid(&mut f, at);
                    let msg = self.diag(DiagId::sema_expr_not_cce, at).arg("enumerator value");
                    let msg = Self::with_failure_notes(msg, f);
                    self.emit(msg);
                    None
                }
                Err(f) => self.fold_not_ice(c, f, at),
            };
            if let Some(v) = v {
                let v = self.check_enumerator_range(v, build.fixed, ie);
                value = Some(v);
                let cv = self.int_const(cty, v);
                init_e = Some(self.builder().constant_expr(c, Some(cv)));
            }
        }
        (value, init_e)
    }

    /// An enumerator-definition ([dcl.enum]/2,5).
    #[allow(clippy::too_many_lines, reason = "one declaration's semantic checks in clang's order")]
    pub fn act_on_enumerator(
        &mut self,
        name: Symbol,
        loc: Loc,
        init: Option<ExprId>,
        attrs: &[AttrId],
    ) -> DeclId {
        let Some(build) = self.enums.last().cloned() else {
            return self.ast.tu;
        };
        // [temp.variadic]/12: a value naming a pack is diagnosed and
        // dropped (clang's `CheckEnumConstant`, `UPPC_EnumeratorValue`).
        let init = init.filter(|&v| {
            let at = self.begin_loc(v);
            !self.diagnose_unexpanded_operand_written(
                crate::templ::pack::PackOperand::Expr(v),
                "enumerator value",
                at,
            )
        });
        let e = build.decl;
        let scoped = self.is_scoped_enum(e);
        // Redeclaration ([basic.scope.scope]).
        let clash = if scoped {
            self.lookup_in(e, name, LookupKind::Ordinary).decls.first().copied()
        } else if let Some(f) = self.c_proto_enum_frame(e) {
            // C23 6.2.1p4: only the parameter list's own identifiers.
            self.prototype_param_named(f.depth, name)
        } else {
            self.lookup_current_scope_outside_enum(name)
        };
        // A block-scope `extern` or function declaration whose target
        // scope is the enumeration's namespace (WP-3856,
        // [dcl.meaning.general]/3; clang's redeclaration lookup finds it).
        let clash = clash.or_else(|| {
            if scoped || self.is_c() || self.enumerator_is_local(e) {
                return None;
            }
            let ns = self.ast.redecl_context(self.ast.decls.get(e).ctx()?);
            matches!(self.kind_of(ns), DeclKind::Namespace | DeclKind::TranslationUnit)
                .then(|| self.local_externs_named(ns, name).next())
                .flatten()
        });
        // clang `ActOnEnumConstant`: a template parameter, then any other
        // entity, hidden.
        self.check_template_param_shadow(name, loc);
        if !scoped {
            self.check_enumerator_shadow(e, name, loc);
        }
        if let Some(p) = clash {
            let id = if self.ast.decls.get(p).kind() == DeclKind::EnumConstant {
                DiagId::sema_redefinition_of_enumerator
            } else {
                DiagId::sema_redefinition
            };
            let msg = self.diag(id, loc).arg(sym_str(self, name));
            let msg = self.note_prev(msg, p, true);
            self.emit(msg);
        }
        // [class.mem.general]/22: an enumerator of an unscoped member
        // enumeration named as the class.
        if !scoped && let Some(parent) = self.ast.decls.get(e).ctx() {
            let _ = self.diagnose_class_name_shadow(parent, name, loc);
        }
        // An enumerator of a dependent enumeration (a member of a template)
        // keeps its initializer as written and has no value until
        // instantiated (clang's `CheckEnumConstant`).
        let dependent = self.ast.types.is_dependent(self.tag_type(e));
        if dependent {
            let h = DeclHead::new(e, DeclName::ident(name), loc);
            let d = self.builder().enumerator(h, init);
            let access = self.ast.decls.get(e).misc().access();
            if access != Access::None {
                self.ast.decls.set_access(d, access);
            }
            self.act_on_enumerator_attrs(d, attrs);
            if !scoped && self.enumerator_is_local(e) {
                self.push_local(name, d);
            }
            return d;
        }
        let (value, init_e) = match init {
            Some(ie) => self.enumerator_init(&build, ie),
            None => (None, None),
        };
        let v = value.unwrap_or_else(|| match build.last {
            Some(l) => {
                let next = l + 1;
                if let Some(f) = build.fixed
                    && !self.fits(f, next)
                {
                    let msg = self
                        .diag(DiagId::sema_enumerator_too_large, loc)
                        .arg(next.to_string())
                        .arg(self.ty_arg(f));
                    self.emit(msg);
                }
                next
            }
            None => 0,
        });
        let h = DeclHead::new(e, DeclName::ident(name), loc);
        let d = self.builder().enumerator(h, init_e);
        // An enumerator of a member enumeration has the enumeration's
        // access (clang `ActOnEnumConstant`; [class.access]/1).
        let access = self.ast.decls.get(e).misc().access();
        if access != Access::None {
            self.ast.decls.set_access(d, access);
        }
        let vty = build.fixed.unwrap_or(if self.fits(QualType::INT, v) {
            QualType::INT
        } else {
            QualType::LONG
        });
        let cv = self.int_const(vty, v);
        let _ = self.ast.decls.set_enumerator_value(d, cv);
        // [dcl.enum]/5 (clang `CheckEnumConstant`): until the closing
        // brace an enumerator has the fixed underlying type, if there is
        // one (`enum class E { a = 1, b = a | 2 }` uses the built-in `|`
        // of `int`); otherwise the type of its initializing value, or
        // without an initializer that of the previous enumerator if the
        // incremented value fits, else `int` for the first one or a type
        // wide enough.
        let pre = if let Some(f) = build.fixed {
            Some(self.ast.types.unqualified(f))
        } else if let Some(ie) = init_e {
            Some(self.ast.types.unqualified(self.ast.exprs.get(ie).ty()))
        } else {
            match build.pre_types.last() {
                Some(&(_, t)) if self.fits(t, v) => Some(t),
                _ => Some(vty),
            }
        };
        self.act_on_enumerator_attrs(d, attrs);
        let proto = self.c_declare_proto_enumerator(e, name, d);
        if !proto && !scoped && self.enumerator_is_local(e) {
            self.push_local(name, d);
        }
        if let Some(b) = self.enums.last_mut() {
            b.last = Some(v);
            b.enumerators.push((d, v));
            if let Some(t) = pre {
                b.pre_types.push((d, t));
            }
        }
        d
    }

    /// The underlying and promotion types of an enumeration without a
    /// fixed underlying type ([dcl.enum]/7, [conv.prom]/3), after clang's
    /// `ActOnEnumBody`: the narrowest of `int`, `long`, `long long` when
    /// some value is negative, else of `unsigned int`, `unsigned long`,
    /// `unsigned long long`, promoting to the signed type of the same
    /// width unless the values need every bit (in C++; C keeps the
    /// unsigned type). A `packed` enumeration
    /// also considers `signed char` / `short` (`unsigned char` /
    /// `unsigned short`), promoting to `int` (clang
    /// `ASTContext::computeBestEnumTypes`).
    fn best_enum_types(&self, values: &[(DeclId, i128)], packed: bool) -> (QualType, QualType) {
        let mut neg_bits = 0u32;
        let mut pos_bits = 0u32;
        for &(_, v) in values {
            if v < 0 {
                // Minimum signed bits.
                neg_bits = neg_bits.max(129 - (!v).leading_zeros().min(128));
            } else {
                pos_bits = pos_bits.max((128 - v.leading_zeros()).max(1));
            }
        }
        let width = |t: QualType| constfold::int_info(&self.ast, t).map_or(64, |x| x.0);
        if packed {
            let small = if neg_bits > 0 {
                [QualType::SCHAR, QualType::SHORT]
                    .into_iter()
                    .find(|&t| neg_bits <= width(t) && pos_bits < width(t))
            } else {
                [QualType::UCHAR, QualType::USHORT].into_iter().find(|&t| pos_bits <= width(t))
            };
            if let Some(t) = small {
                return (t, QualType::INT);
            }
        }
        let signed = [QualType::INT, QualType::LONG, QualType::LONGLONG];
        let unsigned = [QualType::UINT, QualType::ULONG, QualType::ULONGLONG];
        if neg_bits > 0 {
            let t = signed
                .into_iter()
                .find(|&t| neg_bits <= width(t) && pos_bits < width(t))
                .unwrap_or(QualType::LONGLONG);
            (t, t)
        } else {
            let i = unsigned.iter().position(|&t| pos_bits <= width(t)).unwrap_or(2);
            let t = unsigned[i];
            // C has no [conv.prom]/3: an enumeration's promotion is that of
            // its compatible type (C23 6.3.1.1/2), which for an unsigned
            // type of `int` rank or above is itself (clang: `|| !CPlusPlus`).
            (t, if pos_bits == width(t) || self.is_c() { t } else { signed[i] })
        }
    }

    /// The declaration an unscoped enumerator named `name` would redeclare
    /// in the scope enclosing its enumeration ([basic.scope.scope]/4).
    ///
    /// clang `ActOnEnumConstant` asks `LookupSingleName`, whose
    /// `getAsSingle` is null for an overload set: two or more functions or
    /// function templates, or a single function template (`resolveKind`
    /// marks those `FoundOverloaded`), and for an ambiguous result (those
    /// functions and an enumerator declared after them). Such an enumerator is then declared
    /// alongside the functions and every later lookup that finds both is
    /// ambiguous ([basic.lookup.general]/4); only a qualified name into the
    /// enumeration (`E::f`) names it (WP-929).
    fn lookup_current_scope_outside_enum(&self, name: Symbol) -> Option<DeclId> {
        let s =
            self.scopes.iter().rev().find(|s| !s.is_transparent() && s.kind != ScopeKind::Enum)?;
        let found: Vec<DeclId> = if s.is_local() {
            s.locals
                .iter()
                .rev()
                .filter(|e| {
                    e.0 == name && e.2 == Ns::Ordinary && self.kind_of(e.1) != DeclKind::UsingShadow
                })
                .map(|e| e.1)
                .collect()
        } else {
            let ent = s.entity?;
            self.ast
                .lookup_local(ent, DeclName::ident(name))
                .iter()
                .filter(|&d| {
                    let k = self.ast.decls.get(d).kind();
                    !is_tag_kind(k)
                        && k != DeclKind::UsingShadow
                        && !self.is_block_entity_of_inline_ns(ent, d)
                })
                .collect()
        };
        let first = *found.first()?;
        // Redeclarations of one function are one entity (`void f(); void
        // f();` is not a set). More than one entity is an overload set or,
        // after an earlier such enumerator, an ambiguous result: neither
        // is single.
        let mut entities: Vec<DeclId> = found.iter().map(|&d| self.ast.first(d)).collect();
        entities.sort_unstable();
        entities.dedup();
        (entities.len() == 1 && self.kind_of(first) != DeclKind::FunctionTemplate).then_some(first)
    }

    fn fits(&self, ty: QualType, v: i128) -> bool {
        constfold::int_info(&self.ast, ty)
            .is_none_or(|(bits, signed)| constfold::fits(v, bits, signed))
    }

    /// The attributes of enumerator `d` ([dcl.enum]/2: its
    /// attribute-specifier-seq appertains to it) and the pushed
    /// `#pragma clang attribute` ones: checked against it as any other
    /// declaration's ([`Sema::check_decl_attrs`]; clang `ActOnEnumConstant`
    /// -> `ProcessDeclAttributeList`), then attached.
    fn act_on_enumerator_attrs(&mut self, d: DeclId, attrs: &[AttrId]) {
        let mut attrs = attrs.to_vec();
        self.add_pragma_attrs(d, &mut attrs);
        if !attrs.is_empty() {
            self.check_decl_attrs(d, &mut attrs);
        }
        if !attrs.is_empty() {
            let _ = self.builder().attach_attrs(d, &attrs);
        }
    }

    fn check_enumerator_range(&self, v: i128, fixed: Option<QualType>, e: ExprId) -> i128 {
        if let Some(f) = fixed
            && !self.fits(f, v)
        {
            let msg = self
                .diag(DiagId::sema_enumerator_too_large, self.ast.exprs.get(e).loc())
                .arg(v.to_string())
                .arg(self.ty_arg(f));
            self.emit(msg);
        }
        v
    }

    /// `}` of an enumeration: the underlying type of an enumeration
    /// without a fixed one ([dcl.enum]/7).
    pub fn act_on_finish_enum_definition(&mut self, e: DeclId) {
        self.scopes.pop();
        let Some(build) = self.enums.pop() else { return };
        self.ctx = build.outer;
        let dependent = self.ast.types.is_dependent(self.tag_type(e));
        // A GNU `mode` on the enumeration sets its underlying type (clang
        // `AddModeAttr` on an `EnumDecl`, from `int` when not fixed).
        let mode = self.find_attr(e, AttrKind::MODE).filter(|_| !dependent);
        let mode = mode.map(|a| *self.ast.attrs.get(a));
        let mode = mode.and_then(|m| self.enum_mode_type(build.fixed.unwrap_or(QualType::INT), m));
        let computed = if build.fixed.is_some() {
            None
        } else if dependent {
            // clang's `ActOnEnumBody` stops here for a dependent
            // enumeration; `int` stands in until it is instantiated.
            Some((QualType::INT, QualType::INT))
        } else {
            // `-fshort-enums` lays every such enumeration out as a
            // `packed` one (clang `ActOnEnumBody`: "equivalent to
            // specifying the packed attribute on all enum definitions").
            let packed = self.short_enums || self.find_attr(e, AttrKind::PACKED).is_some();
            let (best, promotion) = match mode {
                Some(t) => (t, conv::rank::promoted_type(self, t, None).unwrap_or(t)),
                None => self.best_enum_types(&build.enumerators, packed),
            };
            // [dcl.enum]/5 (clang's `ActOnEnumBody`): each initializer is
            // converted to the underlying type.
            for &(d, _) in &build.enumerators {
                let Some(init) = self.ast.decls.enumerator(d).and_then(|x| x.init) else {
                    continue;
                };
                let c = conv::cast_to(self, CastKind::IntegralCast, init, best, None);
                if c != init {
                    self.ast.decls.replace_enumerator_init(d, c);
                }
            }
            Some((best, promotion))
        };
        if let (Some(_), Some(t)) = (build.fixed, mode) {
            self.ast.decls.replace_fixed_enum_int_type(e, t);
        }
        let _ = self.builder().complete_enum_definition(e, computed);
        self.check_enum_alignment_change(e);
    }

    // -- namespaces and linkage --------------------------------------------------

    /// `namespace N {` ([namespace.def]); `None` for an unnamed namespace.
    /// `loc` is the `namespace` keyword (where an inline mismatch is
    /// diagnosed for an unnamed namespace) and `lbrace` the `{`, an
    /// unnamed namespace's own location (clang's `NamespaceDecl` location,
    /// which notes point at).
    pub fn act_on_start_namespace(
        &mut self,
        name: Option<(Symbol, Loc)>,
        inline: bool,
        loc: Loc,
        lbrace: Loc,
    ) -> DeclId {
        self.open_emission_block();
        let mut prev = None;
        if let Some((n, nloc)) = name {
            let mut conflict = false;
            for p in self.lookup_current_scope(n) {
                if self.ast.decls.get(p).kind() == DeclKind::Namespace {
                    prev = Some(p);
                } else {
                    let msg = self
                        .diag(DiagId::sema_redefinition_different_kind, nloc)
                        .arg(sym_str(self, n));
                    let msg = self.note_prev(msg, p, true);
                    self.emit(msg);
                    conflict = true;
                }
            }
            // A using-shadow of the scope or a block-scope `extern` of the
            // namespace named `n` (WP-3856).
            if prev.is_none() && !conflict {
                self.diagnose_form_kind_conflict(n, NewForm::Namespace, nloc);
            }
            if prev.is_none() {
                // [namespace.def.general]/3: the name is also searched for
                // in the inline namespace set of the enclosing namespace;
                // a namespace found there is extended (its scope becomes
                // the target scope; libc++'s `namespace std::ranges {`
                // reopens `std::__1::ranges`).
                prev = self
                    .current_scope_with_inline_dn(DeclName::ident(n))
                    .into_iter()
                    .find(|&p| self.ast.decls.get(p).kind() == DeclKind::Namespace);
            }
            if prev.is_none()
                && self.ast.primary_context(self.ast.redecl_context(self.ctx)) == self.ast.tu
                && sym_str(self, n) == "std"
            {
                // The implicit `namespace std` around an implicit
                // `std::align_val_t` is hidden from lookup but extended by
                // the program's first `namespace std {`.
                prev = self.global_ops.implicit_std;
            }
        } else {
            // [namespace.unnamed]/1: every unnamed namespace of a scope is
            // the same namespace, across the scope's redeclarations and
            // transparent `extern "C++"` blocks.
            let key = self.ast.primary_context(self.ast.redecl_context(self.ctx));
            prev = self.anon_namespaces.get(&key).copied().or_else(|| {
                self.ast.decls.members(self.ctx).find(|&m| {
                    let n = self.ast.decls.get(m);
                    n.kind() == DeclKind::Namespace && n.name() == DeclName::EMPTY
                })
            });
        }
        let inline = match prev {
            Some(p) => self.check_namespace_inline_mismatch(p, inline, name.map_or(loc, |n| n.1)),
            None => inline,
        };
        // The semantic context is the extended namespace's (an inline
        // namespace of `self.ctx`, above); the lexical one is `self.ctx`.
        let sem = prev.and_then(|p| self.ast.decls.get(p).ctx()).unwrap_or(self.ctx);
        let mut h = DeclHead::new(
            sem,
            name.map_or(DeclName::EMPTY, |n| DeclName::ident(n.0)),
            name.map_or(lbrace, |n| n.1),
        );
        if sem != self.ctx {
            h = h.lexical(self.ctx);
        }
        let ns = self.builder().namespace(h, inline, prev);
        if name.is_none() {
            let key = self.ast.primary_context(self.ast.redecl_context(self.ctx));
            self.anon_namespaces.entry(key).or_insert(ns);
        }
        if name.is_none() && prev.is_none() {
            // ... followed by an implicit `using namespace unique;`.
            let _ = self.using_directive(ns, loc, DeclFlags::IMPLICIT);
        }
        let mut scope = Scope::new(ScopeKind::Namespace, Some(ns));
        scope.first_decl = ns.index() + 1;
        self.scopes.push(scope);
        self.ctx = ns;
        self.open_lexical_block(ns);
        ns
    }

    /// [namespace.def.general]/3: `inline` shall appear on the original
    /// definition of an inline namespace and not on an extension of a
    /// non-inline one (clang `DiagnoseNamespaceInlineMismatch`). Omitting
    /// it on an extension of an inline namespace is allowed, but clang
    /// warns (`-Winline-namespace-reopened-noninline`); adding it to an
    /// extension of a non-inline one is an error. Both note the original
    /// definition; the extension takes the original's inlineness, which
    /// is returned.
    fn check_namespace_inline_mismatch(&mut self, prev: DeclId, inline: bool, loc: Loc) -> bool {
        let first = self.ast.first(prev);
        let orig =
            self.ast.decls.namespace(first).is_some_and(kiln_ast::decl::NamespaceData::is_inline);
        if orig != inline {
            let id = if orig {
                DiagId::sema_inline_namespace_reopened_noninline
            } else {
                DiagId::sema_inline_namespace_mismatch
            };
            let msg = self.diag(id, loc);
            let msg = self.note_prev(msg, first, true);
            self.emit(msg);
        }
        orig
    }

    /// `}` of a namespace.
    pub fn act_on_finish_namespace(&mut self, ns: DeclId) {
        self.pop_namespace_visibility(ns, Loc::INVALID);
        self.close_lexical_block();
        self.scopes.pop();
        self.ctx = self.ast.decls.lexical_ctx(ns).unwrap_or(self.ast.tu);
        self.close_emission_block();
    }

    /// `extern "C"` / `extern "C++"` ([dcl.link]); `lang` is the string
    /// literal's contents. Any other string is implementation-defined
    /// ([dcl.link]/3) and kiln, like clang, knows only these two: clang's
    /// `err_language_linkage_spec_unknown` at the string, and no linkage
    /// specification (`None`: the declarations belong to the enclosing
    /// context, as in clang's `ActOnStartLinkageSpecification`).
    pub fn act_on_start_linkage_spec(
        &mut self,
        lang: &str,
        loc: Loc,
        lang_loc: Loc,
    ) -> Option<DeclId> {
        let l = match lang {
            "C" => LinkageLang::C,
            "C++" => LinkageLang::Cxx,
            _ => {
                self.error(DiagId::sema_language_linkage_spec_unknown, lang_loc);
                return None;
            }
        };
        let ctx = self.ctx;
        let ls = self.builder().linkage_spec(ctx, l, loc);
        self.scopes.push(Scope::new(ScopeKind::LinkageSpec, Some(ls)));
        self.ctx = ls;
        self.open_emission_block();
        self.open_lexical_block(ls);
        Some(ls)
    }

    /// The linkage specification `ls` has no braces: it directly
    /// contains one declaration ([dcl.link]/8).
    pub fn act_on_linkage_spec_braceless(&mut self, ls: DeclId) {
        self.ast.decls.set_linkage_braceless(ls);
    }

    /// The end of a linkage specification.
    pub fn act_on_finish_linkage_spec(&mut self, ls: DeclId) {
        self.close_lexical_block();
        self.scopes.pop();
        self.ctx = self.ast.decls.get(ls).ctx().unwrap_or(self.ast.tu);
        self.close_emission_block();
    }

    /// `using namespace N;` ([namespace.udir]). The nominated namespace is
    /// stored in the payload word.
    pub fn act_on_using_directive(&mut self, ns: DeclId, loc: Loc) -> DeclId {
        self.using_directive(ns, loc, DeclFlags::empty())
    }

    pub(crate) fn using_directive(&mut self, ns: DeclId, loc: Loc, flags: DeclFlags) -> DeclId {
        let nominated = self.ast.first(ns);
        let d = self.ast.decls.push(
            kiln_ast::decl::NewDecl {
                kind: DeclKind::UsingDirective,
                flags,
                misc: DeclMisc::default(),
                name: DeclName::EMPTY,
                ctx: Some(self.ctx),
                loc,
                ty: None,
            },
            kiln_ast::decl::Payload::None(nominated.raw()),
        );
        if self.ast.decls.member_list(self.ctx).is_some() {
            self.ast.decls.append_member(self.ctx, d);
        }
        if let Some(s) = self.scopes.iter_mut().rev().find(|s| !s.is_transparent()) {
            s.using_dirs.push(d);
            // A namespace-scope directive outlives the scope instance: it
            // is seen from every later reopening of the namespace, from
            // instantiations, and through qualified lookup and other
            // directives ([namespace.udir]/4, [namespace.qual]/2).
            if matches!(s.kind, ScopeKind::Namespace | ScopeKind::TranslationUnit)
                && let Some(e) = s.entity
            {
                self.ast.add_using_directive(e, nominated);
                self.note_udir_decl(e, nominated, d);
            }
        }
        d
    }

    // -- static_assert and empty declarations ------------------------------------

    /// `static_assert(cond, msg);` ([dcl.pre]/10).
    pub fn act_on_static_assert(&mut self, cond: ExprId, msg: Option<ExprId>, loc: Loc) -> DeclId {
        self.static_assert_checked(cond, msg, loc).0
    }

    /// [`Sema::act_on_static_assert`], with whether the declaration failed
    /// (clang `StaticAssertDecl::isFailed`: the condition does not convert,
    /// is not a constant expression, or is `false`).
    pub(crate) fn static_assert_checked(
        &mut self,
        cond: ExprId,
        msg: Option<ExprId>,
        loc: Loc,
    ) -> (DeclId, bool) {
        let mut failed = false;
        // [temp.variadic]/5: an unexpanded pack is ill-formed here
        // (clang's `UPPC_StaticAssertExpression`).
        let cond = if self.diagnose_unexpanded_written(cond, "static assertion", None) {
            failed = true;
            let at = self.begin_loc(cond);
            self.recover_err(&[], at)
        } else {
            cond
        };
        let c = match conv::contextually_convert_to_bool(self, cond) {
            Ok(c) => c,
            Err(err) => {
                self.emit_conv_error(err, self.ast.exprs.get(cond).loc());
                failed = true;
                cond
            }
        };
        let c = self.act_on_constant_full_expr(c);
        let cloc = self.begin_loc(cond);
        // [dcl.pre]/11-12 (P2741): a message that is not a string literal
        // is type-checked now (`size()`, `data()`), and is an unevaluated
        // operand unless the assertion fails: only then is it evaluated.
        let parts = msg.and_then(|m| self.static_assert_message_parts(m));
        // [dcl.pre]/10: a value-dependent condition waits for instantiation,
        // and so does any condition in a template definition (P2593R1,
        // a DR: `else static_assert(false);` in a discarded branch;
        // clang's `CurContext->isDependentContext()`).
        let in_definition =
            self.in_template() || self.ast.decls.get(self.ctx).has(DeclFlags::DEPENDENT_CTX);
        if !self.has_errors_in(c) && !self.expr_is_value_dependent(c) && !in_definition {
            match self.eval_const(c, EvalContext::new(EvalKind::StaticAssert, loc)) {
                Ok(v) if self.const_truth(v) != Some(false) => {
                    if let (Some(m), Some(Some((size, data)))) = (msg, parts) {
                        self.check_static_assert_message(m, size, data, loc);
                    }
                }
                Ok(_) => {
                    failed = true;
                    let text = match (msg, parts) {
                        (Some(m), None) => self.string_literal_text(m),
                        (Some(m), Some(Some((size, data)))) => {
                            self.static_assert_message_text(m, size, data, loc)
                        }
                        _ => None,
                    };
                    // clang's `findFailedBooleanCondition`: the failing
                    // conjunct, printed unless it is a literal.
                    let inner = self.failed_condition(c);
                    let lit = matches!(
                        self.ast.exprs.get(inner).kind(),
                        ExprKind::CXXBoolLiteralExpr | ExprKind::IntegerLiteral
                    );
                    let ik = self.ast.exprs.get(inner).kind();
                    if ik == ExprKind::ConceptSpecializationExpr {
                        // [temp.constr]: the unsatisfied constraint's chain
                        // (clang's `DiagnoseUnsatisfiedConstraint`).
                        let d = match text {
                            Some(t) => {
                                self.diag(DiagId::sema_static_assert_failed_msg, cloc).arg(t)
                            }
                            None => self.diag(DiagId::sema_static_assert_failed, cloc),
                        };
                        let d = d.range(self.expr_range(c));
                        let recs = self.false_atom_records(inner);
                        let mut notes = Vec::new();
                        self.render_records(&recs, &mut notes, 0);
                        let d = notes.into_iter().fold(d, kiln_diag::Diag::with_note);
                        self.emit(d);
                        let ctx = self.ctx;
                        return (self.builder().static_assert(ctx, loc, c, msg), true);
                    }
                    let d = if lit {
                        match text {
                            Some(t) => {
                                self.diag(DiagId::sema_static_assert_failed_msg, cloc).arg(t)
                            }
                            None => self.diag(DiagId::sema_static_assert_failed, cloc),
                        }
                    } else {
                        let req = self.requirement_text(inner);
                        let at = self.begin_loc(inner);
                        match text {
                            Some(t) => self
                                .diag(DiagId::sema_static_assert_requirement_failed_msg, at)
                                .arg(req)
                                .arg(t),
                            None => self
                                .diag(DiagId::sema_static_assert_requirement_failed, at)
                                .arg(req),
                        }
                    };
                    // clang `<< InnerCond->getSourceRange()` (the whole
                    // condition's for a literal).
                    let d = d.range(self.expr_range(if lit { c } else { inner }));
                    let d = self.explain_failed_comparison(d, inner);
                    let d = self.with_trait_explanation(d, inner);
                    self.emit(d);
                }
                // clang does not evaluate a condition that contains
                // errors (a variable whose initializer failed).
                Err(_) if self.refers_to_invalid_var(c) => failed = true,
                Err(mut f) => {
                    failed = true;
                    let at = Self::fold_lone_invalid(&mut f, cloc);
                    let at = self.c_not_ice_at(c, at);
                    let d = self.diag(DiagId::sema_static_assert_not_ice, at);
                    // C: an integer constant expression, without
                    // evaluation notes (clang `CheckICE`, WP-1435).
                    let d = if self.is_c() { d } else { Self::with_failure_notes(d, f) };
                    self.emit(d);
                }
            }
        }
        let ctx = self.ctx;
        (self.builder().static_assert(ctx, loc, c, msg), failed)
    }

    /// The `size()` and `data()` calls of `static_assert` message `m`
    /// that is not a string literal ([dcl.pre]/11, P2741; clang
    /// `Sema::EvaluateAsString`): `None` for a string literal or a
    /// dependent or invalid message (nothing to check), `Some(None)` if
    /// it is ill-formed (diagnosed at `m`).
    #[allow(clippy::option_option, reason = "not checked / ill-formed / the calls")]
    fn static_assert_message_parts(&mut self, m: ExprId) -> Option<Option<(ExprId, ExprId)>> {
        if self.ast.exprs.get(m).kind() == ExprKind::StringLiteral
            || self.has_errors_in(m)
            || self.expr_is_value_dependent(m)
        {
            return None;
        }
        let at = self.begin_loc(m);
        let class = self
            .ast
            .types
            .as_record(self.ety(m))
            .filter(|&r| self.kind_of(r) == DeclKind::CXXRecord)
            .map(|r| self.ast.definition(r).unwrap_or(r));
        let Some(class) = class else {
            self.error(DiagId::sema_static_assert_invalid_message, at);
            return Some(None);
        };
        let size_sym = self.intern("size");
        let data_sym = self.intern("data");
        let no_size = self.lookup_in_class(class, size_sym, LookupKind::Ordinary).decls.is_empty();
        let no_data = self.lookup_in_class(class, data_sym, LookupKind::Ordinary).decls.is_empty();
        if no_size || no_data {
            let sel = match (no_size, no_data) {
                (true, true) => "2",
                (true, false) => "0",
                _ => "1",
            };
            let d = self.diag(DiagId::sema_static_assert_missing_member_function, at).arg(sel);
            self.emit(d);
            return Some(None);
        }
        // clang's `BuildExpr`: `m.size()`, `m.data()`. Synthesize and convert
        // these probe calls in a constant-evaluated context ([dcl.pre]/12) so
        // `consteval` `size()`/`data()` members never enqueue immediate
        // invocations when the assertion holds.
        let context = self.enter_constant_expression();
        let res = (|| {
            let call = |s: &mut Self, sym: Symbol| {
                let f = s.act_on_member(m, sym, at, at, false);
                if s.is_err_expr(f) {
                    return None;
                }
                let c = s.act_on_call(f, &[], at, at);
                (!s.is_err_expr(c) && !s.expr_is_value_dependent(c)).then_some(c)
            };
            let size = call(self, size_sym);
            let data = call(self, data_sym);
            let size_t = self.size_type();
            let ccp = self.const_char_ptr(QualType::CHAR);
            let Some(size) = self.static_assert_message_conv(size, size_t, "0", "std::size_t", at)
            else {
                return Some(None);
            };
            let Some(data) = self.static_assert_message_conv(data, ccp, "1", "const char *", at)
            else {
                return Some(None);
            };
            Some(Some((size, data)))
        })();
        self.exit_constant_expression(None, context);
        res
    }

    /// The `size()` or `data()` call `e` of a `static_assert` message
    /// converted to `to` (clang `BuildConvertedConstantExpression`);
    /// `None` after diagnosing a call that is invalid or does not convert.
    fn static_assert_message_conv(
        &mut self,
        e: Option<ExprId>,
        to: QualType,
        sel: &str,
        to_text: &str,
        at: Loc,
    ) -> Option<ExprId> {
        let converted = e.and_then(|e| {
            if let Ok(c) = conv::implicit_convert(self, e, to, ConvCtx::Initialization) {
                return Some(c);
            }
            let d = self
                .diag(DiagId::sema_cce_not_implicitly_convertible, at)
                .arg(self.ty_arg(self.ety(e)))
                .arg(self.ty_arg(to));
            self.emit(d);
            None
        });
        if converted.is_none() {
            let d = self
                .diag(DiagId::sema_static_assert_invalid_mem_fn_ret_ty, at)
                .arg(sel)
                .arg(to_text);
            self.emit(d);
        }
        converted
    }

    /// The text of the failed `static_assert`'s message `m` from its
    /// `size()` and `data()` calls, evaluated in the Oven
    /// ([dcl.pre]/12); `None` after diagnosing a message that is not a
    /// constant expression (clang 22's wording, at `m`).
    fn static_assert_message_text(
        &mut self,
        m: ExprId,
        size: ExprId,
        data: ExprId,
        loc: Loc,
    ) -> Option<String> {
        let (bytes, r) = self.eval_chars(size, data, EvalContext::new(EvalKind::StaticAssert, loc));
        let ok = r.is_ok();
        if let Err(f) = r {
            let at = self.begin_loc(m);
            let d = self.diag(DiagId::sema_static_assert_message_constexpr, at);
            let d = Self::with_failure_notes(d, f);
            self.emit(d);
        }
        // clang prints what was read before a failing read.
        (ok || !bytes.is_empty()).then(|| kiln_diag::escape_diag_text(&bytes))
    }

    /// clang's check of the message of a `static_assert` that holds
    /// (`-Winvalid-static-assert-message`). [dcl.pre]/12 (P2741R3) makes
    /// that message an unevaluated operand, so kiln evaluates it only when
    /// the warning is enabled: it is off by default (clang 19 and 22 make
    /// it an error by default and reject a valid program; spec/sema.md
    /// §4.6, WP-570).
    fn check_static_assert_message(&mut self, m: ExprId, size: ExprId, data: ExprId, loc: Loc) {
        let at = self.begin_loc(m);
        if !self.diags.is_enabled_at(DiagId::sema_static_assert_message_not_constant, at) {
            return;
        }
        let (_, r) = self.eval_chars(size, data, EvalContext::new(EvalKind::StaticAssert, loc));
        if let Err(f) = r {
            let d = self.diag(DiagId::sema_static_assert_message_not_constant, at);
            let d = Self::with_failure_notes(d, f);
            self.emit(d);
        }
    }

    /// The conjunct of the failed condition `c` that evaluates to false
    /// (clang's `findFailedBooleanCondition`), without parentheses and
    /// implicit conversions. Literal conjuncts are skipped.
    pub(crate) fn failed_condition(&mut self, c: ExprId) -> ExprId {
        let mut terms = Vec::new();
        self.conjunction_terms(c, &mut terms);
        for &t in &terms {
            if matches!(
                self.ast.exprs.get(t).kind(),
                ExprKind::CXXBoolLiteralExpr | ExprKind::IntegerLiteral
            ) {
                continue;
            }
            if self.try_fold(t).is_some_and(|v| self.const_truth(v) == Some(false)) {
                return t;
            }
        }
        self.ignore_paren_full_imp_casts(c)
    }

    /// A failed condition as clang's `findFailedBooleanCondition`
    /// describes it (`is_ptr<int>::value`).
    pub(crate) fn requirement_text(&self, c: ExprId) -> String {
        let mut req = String::new();
        kiln_ast::types::TypeNames::write_expr(
            &kiln_ast::dump::AstNames {
                // Unnamed classes and closures with their location
                // (`sizeof((lambda at a.cpp:3:12))`), as clang prints them.
                sources: Some(self.diags.sm()),
                scoped_nns: self.clang_compat >= 22,
                local_scopes: self.clang_compat >= 22,
                closure_as_lambda: self.clang_compat >= 22,
                ..kiln_ast::dump::AstNames::new(&self.ast).canonical_expr_types()
            },
            c,
            &mut req,
        );
        req
    }

    fn conjunction_terms(&self, e: ExprId, out: &mut Vec<ExprId>) {
        let x = self.ignore_paren_full_imp_casts(e);
        if self.ast.exprs.get(x).kind() == ExprKind::BinaryOperator
            && self.ast.exprs.binary_op(x) == kiln_ast::expr::BinaryOp::LAnd
            && out.len() < 1024
        {
            let [l, r] = self.ast.exprs.operands(x);
            self.conjunction_terms(l, out);
            self.conjunction_terms(r, out);
        } else {
            out.push(x);
        }
    }

    /// The contents of a narrow string literal, for messages.
    fn string_literal_text(&self, e: ExprId) -> Option<String> {
        self.string_msg(e)
    }

    /// clang's "expression evaluates to 'L op R'" note for a failed
    /// `static_assert` of a comparison.
    fn explain_failed_comparison(&mut self, d: kiln_diag::Diag, c: ExprId) -> kiln_diag::Diag {
        let Some((op, l, r)) = self.comparison_parts(c) else { return d };
        if Self::is_literal_expr(&self.ast, l) && Self::is_literal_expr(&self.ast, r) {
            return d;
        }
        // clang `DiagnoseStaticAssertDetails`: each operand is evaluated
        // again, manifestly constant-evaluated as the condition was
        // ([expr.const]/22; `if consteval`, `is_constant_evaluated()`;
        // WP-1943). The failing conjunct was found by a plain fold, as
        // clang's `findFailedBooleanCondition` finds it.
        let (Some(lv), Some(rv)) = (self.fold_manifest(l), self.fold_manifest(r)) else {
            return d;
        };
        // clang's `ConvertAPValueToString` prints no lvalue or member
        // pointer: a pointer comparison gets no note (`&a == &b`, `&&l ==
        // &&m`).
        let pointer = |v| {
            matches!(
                self.ast.consts.scalar(v),
                Some(
                    kiln_ast::consts::Scalar::Null { .. }
                        | kiln_ast::consts::Scalar::Pointer { .. }
                        | kiln_ast::consts::Scalar::MemberPtr { .. }
                )
            )
        };
        if pointer(lv) || pointer(rv) {
            return d;
        }
        let note = self
            .diag(DiagId::note_expr_evaluates_to, self.ast.exprs.get(c).loc())
            .arg(self.comparison_value_text(lv))
            .arg(op)
            .arg(self.comparison_value_text(rv))
            // clang `DiagnoseStaticAssertDetails`: the operator's range.
            .range(self.expr_range(c));
        d.with_note(note)
    }

    /// An operand's value in the "expression evaluates to" note (clang
    /// `ConvertAPValueToString`): a float as `APFloat::toString` prints
    /// it (`1`, `2.5E+10`, `+Inf`).
    fn comparison_value_text(&self, v: kiln_ast::ids::ConstValueId) -> String {
        match self.ast.consts.scalar(v) {
            Some(kiln_ast::consts::Scalar::Float { kind, bits, .. }) => {
                kiln_ast::consts::fltstr::to_string(kind, bits, 0)
            }
            _ => self.const_display(v),
        }
    }

    /// `;` or a declaration with no declarators (`struct S;`, `int;`).
    /// An unnamed class definition is an anonymous union or struct
    /// ([class.union.anon]); the implicit object it declares (a `Field` in
    /// a class, else a `Var`) is returned so that a block's `DeclStmt`
    /// can own it.
    pub fn act_on_decl_spec_only(&mut self, ds: &DeclSpec) -> Option<DeclId> {
        self.unknown_attrs_reported = false;
        let d = self.decl_spec_only(ds);
        // Not a declaration of the tag alone after all (an anonymous
        // class): clang processes them, and so does not know them.
        if !std::mem::take(&mut self.unknown_attrs_reported) {
            self.release_held_attr_diags(ds.held_attr_diags.clone());
        }
        d
    }

    /// [`Sema::act_on_decl_spec_only`].
    fn decl_spec_only(&mut self, ds: &DeclSpec) -> Option<DeclId> {
        if self.c_decl_spec_only(ds) {
            return None;
        }
        if let Some(t) = ds.tag {
            if !self.is_c() && !self.free_standing_tag_specifiers(ds, t) {
                return None;
            }
            let n = *self.ast.decls.get(t);
            if ds.tag_declares
                && n.kind() == DeclKind::CXXRecord
                && self
                    .ast
                    .decls
                    .record(t)
                    .is_some_and(|r| r.defn.contains(DefinitionBits::ANONYMOUS))
                && !ds.invalid
            {
                // An invalid anonymous struct or union (an invalid
                // member) declares nothing: no unnamed object, no
                // injected names, and its class stays valid (clang).
                if n.has(DeclFlags::INVALID) {
                    return None;
                }
                return Some(self.act_on_anonymous_record(ds, t));
            }
            if !self.is_c() {
                self.standalone_specifiers(ds);
            }
            self.warn_free_standing_tag_attrs(ds, t, &ds.attrs, &ds.held_attr_diags);
            self.unknown_attrs_reported = true;
            return None;
        }
        if ds.is_empty() && !ds.attrs.is_empty() && self.member_spec_class().is_none() {
            // An attribute-declaration (`[[nodiscard]];`, `alignas(8);`,
            // [dcl.pre]/10): its attributes appertain to nothing (clang
            // checks them against the enclosing namespace); in a class
            // it is a declaration without declarators.
            let ctx = self.ctx;
            self.act_on_decl_attrs(ctx, &ds.attrs);
            return None;
        }
        if !ds.invalid {
            // clang 22's declaration range starts at a leading C++11
            // attribute-specifier-seq (`[[x]] int;`, `alignas(4);`).
            let at = match ds.lead_cxx11 {
                Some(a) if self.clang_compat >= 22 => a,
                _ => ds.loc,
            };
            self.error(DiagId::sema_no_declarators, at);
        }
        None
    }

    /// The decl-specifiers of a C++ declaration of tag `t` with no
    /// declarator that clang's `ParsedFreeStandingDeclSpec` checks before
    /// the declaration itself, in its order: `inline` ([dcl.inline]/1),
    /// `constexpr`, `consteval`, `constinit` ([dcl.constexpr]/1,
    /// [dcl.constinit]/1: an error that ends the checks), `virtual`,
    /// `explicit`, `_Noreturn` ([dcl.fct.spec]), then `typedef`
    /// ([dcl.typedef]/1: "typedef requires a name", an extension warning,
    /// which ends them too). False if the declaration is done with.
    pub(crate) fn free_standing_tag_specifiers(&mut self, ds: &DeclSpec, t: DeclId) -> bool {
        if ds.invalid {
            return true;
        }
        if let Some(l) = ds.inline {
            self.inline_non_function(l);
        }
        let ce = [(ds.constexpr, 0u8), (ds.consteval, 1), (ds.constinit, 2)];
        if let Some((l, which)) = ce.into_iter().find_map(|(l, w)| l.map(|l| (l, w))) {
            let key = match ds.keyword {
                TagKeyword::Class => 0u8,
                TagKeyword::Union => 3,
                TagKeyword::Enum => match self.ast.decls.enumeration(t).map(|e| e.flags) {
                    Some(f) if f & EnumData::SCOPED_STRUCT != 0 => 6,
                    Some(f) if f & EnumData::SCOPED != 0 => 5,
                    _ => 4,
                },
                _ => 1,
            };
            let m = self.diag(DiagId::sema_constexpr_tag, l).arg(key).arg(which);
            self.emit(m);
            return false;
        }
        if let Some(l) = ds.virtual_ {
            self.error(DiagId::sema_virtual_not_member_fn, l);
        }
        if let Some(l) = ds.explicit {
            self.error(DiagId::sema_explicit_non_function, l);
        }
        if let Some(l) = ds.noreturn {
            self.error(DiagId::sema_noreturn_non_function, l);
        }
        if matches!(ds.storage, Some((StorageSpec::Typedef, _))) {
            self.emit(self.diag(DiagId::sema_typedef_without_a_name, ds.loc));
            return false;
        }
        true
    }

    /// clang `ParsedFreeStandingDeclSpec`'s last checks of a declaration
    /// of a class or enumeration with no declarator ([dcl.stc]/1,
    /// [dcl.type.cv]/1 and [dcl.pre]/5 give the specifiers nothing to
    /// apply to): `mutable` is an error ([dcl.stc]/10), another storage
    /// class (not a linkage-specification's `extern`), `thread_local`,
    /// `const`, `volatile` and `_Atomic` are "'const' is not permitted on
    /// a declaration of a type" (an extension warning, as clang).
    fn standalone_specifiers(&mut self, ds: &DeclSpec) {
        if ds.invalid {
            return;
        }
        match ds.storage {
            Some((StorageSpec::Mutable, l)) => self.error(DiagId::sema_mutable_nonmember, l),
            Some((s, l)) => {
                let m = self.diag(DiagId::sema_standalone_specifier, l).arg(s.spelling());
                self.emit(m);
            }
            None => {}
        }
        if let Some(l) = ds.thread_local {
            // `_Thread_local` in C++ is a clang extension; shown as `__thread`.
            let kw = match ds.thread_kind {
                TlsKind::Dynamic => "thread_local",
                _ => "__thread",
            };
            let m = self.diag(DiagId::sema_standalone_specifier, l).arg(kw);
            self.emit(m);
        }
        // clang reports `volatile` at the `const` (no location when there
        // is none: kiln uses the `volatile`'s, so it stays in a system
        // header's scope).
        let vol = ds.cv_locs[1].map(|v| ds.cv_locs[0].unwrap_or(v));
        let quals = [(ds.cv_locs[0], "const"), (vol, "volatile"), (ds.atomic_qual, "_Atomic")];
        for (l, kw) in quals {
            if let Some(l) = l {
                let m = self.diag(DiagId::sema_standalone_specifier, l).arg(kw);
                self.emit(m.allow_duplicate());
            }
        }
    }

    /// C++03 [class.union]/1 for the members of anonymous struct `rec`.
    fn cxx03_anon_struct_members(&mut self, rec: DeclId) {
        let fields: Vec<DeclId> =
            self.ast.decls.members(rec).filter(|&m| self.kind_of(m) == DeclKind::Field).collect();
        for f in fields {
            let n = *self.ast.decls.get(f);
            if n.flags().contains(DeclFlags::INVALID) {
                continue;
            }
            let nm = n.name().as_ident().map(|x| sym_str(self, x));
            let fty = n.ty().unwrap_or(QualType::ERROR);
            self.cxx03_nontrivial_member(fty, nm.as_deref(), n.loc(), false);
        }
    }

    /// The storage class of an anonymous record `rec`: an anonymous union
    /// at namespace scope is `static` ([class.union.anon]/2), one at
    /// class scope has none, and `mutable` needs a class. True if the
    /// unnamed object is invalid.
    fn anon_record_storage_invalid(
        &mut self,
        ds: &DeclSpec,
        rec: DeclId,
        in_class: bool,
        local: bool,
    ) -> bool {
        let ctx = self.ctx;
        let union = ds.keyword == TagKeyword::Union;
        let mut invalid = false;
        if union && !in_class && !local {
            let anon_ns = self.ast.decls.get(ctx).kind() == DeclKind::Namespace
                && self.ast.decls.get(ctx).name() == DeclName::EMPTY;
            let is_static = matches!(ds.storage, Some((StorageSpec::Static, _)));
            if !is_static && !anon_ns {
                self.error(DiagId::sema_anon_union_not_static, ds.loc);
                invalid = true;
            }
        } else if union && in_class && !self.is_c() {
            // [class.union.anon]/2: no storage class at class scope (clang
            // `err_anonymous_union_with_storage_spec`, at the specifier;
            // the member is kept without it).
            if let Some((_, l)) = ds.storage {
                self.error(DiagId::sema_anon_union_with_storage_spec, l);
            }
        }
        // [dcl.stc]/9: `mutable` outside a class (clang
        // `err_mutable_nonmember`, at the record; the object is invalid).
        if !in_class && matches!(ds.storage, Some((StorageSpec::Mutable, _))) {
            let l = self.ast.decls.get(rec).loc();
            self.error(DiagId::sema_mutable_nonmember, l);
            invalid = true;
        }
        invalid
    }

    /// An anonymous union (or, in a class, an anonymous struct)
    /// ([class.union.anon]): declares an unnamed object of the record's
    /// type and injects each member's name into the enclosing scope as an
    /// `IndirectField` (spec/sema.md §4.4).
    fn act_on_anonymous_record(&mut self, ds: &DeclSpec, rec: DeclId) -> DeclId {
        self.act_on_anonymous_record_inner(ds, rec, false)
    }

    /// Like [`Self::act_on_decl_spec_only`] for an anonymous record loaded
    /// from a BMI declaration image: skips [`Self::act_on_uninit`] on a
    /// namespace-scope unnamed object so the importer can run it once field
    /// default member initializers and bodies are restored.
    pub(crate) fn act_on_image_anonymous_record(
        &mut self,
        ds: &DeclSpec,
        rec: DeclId,
    ) -> Option<DeclId> {
        let n = *self.ast.decls.get(rec);
        if n.kind() != DeclKind::CXXRecord
            || !self
                .ast
                .decls
                .record(rec)
                .is_some_and(|r| r.defn.contains(DefinitionBits::ANONYMOUS))
            || ds.invalid
            || n.has(DeclFlags::INVALID)
        {
            return None;
        }
        Some(self.act_on_anonymous_record_inner(ds, rec, true))
    }

    fn act_on_anonymous_record_inner(
        &mut self,
        ds: &DeclSpec,
        rec: DeclId,
        defer_uninit: bool,
    ) -> DeclId {
        let ctx = self.ctx;
        let union = ds.keyword == TagKeyword::Union;
        let in_class = self.ast.decls.get(ctx).kind() == DeclKind::CXXRecord;
        let local = self.in_local_scope();
        let mut invalid = self.anon_record_storage_invalid(ds, rec, in_class, local);
        // [class.union.anon]/1, after the storage check as in clang
        // (`BuildAnonymousStructOrUnion`), once for a template's pattern.
        if !self.is_c() && self.inst.stack.is_empty() {
            self.check_anonymous_record_members(rec, union);
        }
        if !in_class && !union {
            self.error(DiagId::sema_anon_struct_not_member, ds.loc);
            invalid = true;
        }
        // [dcl.pre]/5, [class.mem.general]/3: a member-declaration or
        // declaration without declarators declares at least one name; an
        // anonymous union or struct with no member declares none (clang
        // `BuildAnonymousStructOrUnion`, once, for the template's
        // pattern: an instantiation is not diagnosed again).
        if self.inst.stack.is_empty()
            && !self.ast.decls.members(rec).any(|m| self.kind_of(m) == DeclKind::Field)
        {
            let d = self.diag(DiagId::sema_no_declarators, ds.loc);
            let d = match self.specifiers_before_type(ds) {
                Some(end) => d.range(Span::new(ds.loc, end)),
                None => d,
            };
            self.emit(d);
        }
        // C++03 [class.union]/1 for the members of an anonymous struct
        // (a union's were checked as they were declared; clang
        // `BuildAnonymousStructOrUnion`).
        if !union && self.std < kiln_lex::Std::Cxx11 {
            self.cxx03_anon_struct_members(rec);
        }
        if in_class && let Some(x) = self.first_default_init(rec) {
            let loc = self.ast.decls.get(x).loc();
            self.check_union_default_inits(ctx, loc);
        }
        let ty = self.tag_type(rec);
        // The unnamed member (or object) is a field like any other: clang
        // `ActOnFields`' `RequireCompleteSizedType` covers it.
        self.note_complete_required(ty);
        let h = DeclHead::new(ctx, DeclName::EMPTY, ds.loc).flags(DeclFlags::IMPLICIT);
        let obj = if in_class {
            // The unnamed member has the access in effect
            // ([class.access.spec]/1; standard-layout compares it).
            let f = self.builder().field(h, ty, None, 0);
            self.set_member_access(f);
            f
        } else {
            let storage = match ds.storage {
                Some((StorageSpec::Static, _)) => VarStorage::Static,
                _ => VarStorage::None,
            };
            let h = if invalid { h.flags(DeclFlags::IMPLICIT.with(DeclFlags::INVALID)) } else { h }; // ledger: born invalid
            let v = self.builder().var(h, ty, VarSpec::new().with_storage(storage), None);
            self.assign_local_index(v, ds);
            self.note_born_invalid(v);
            // The unnamed object is default-initialized ([dcl.init.general]/7;
            // clang `ActOnUninitializedDecl` from
            // `BuildAnonymousStructOrUnion`): a default member initializer
            // of one of its members, at any level of nesting, initializes
            // it (WP-1593).
            if !invalid && !defer_uninit {
                self.act_on_uninit(v);
            }
            v
        };
        let members: Vec<DeclId> = self.ast.decls.members(rec).collect();
        for m in members {
            let mn = *self.ast.decls.get(m);
            let Some(name) = mn.name().as_ident() else { continue };
            // [basic.scope.scope]/5: a non-static data member `_` is
            // name-independent unless it is a member of an anonymous
            // union, which is known only now (`union { int _; } u;` names
            // its union); an anonymous struct's (an extension) likewise.
            // So it conflicts with an earlier `_` of the scope it is
            // injected into, below (clang 22 and GCC 16.1 accept).
            if mn.kind() == DeclKind::Field && mn.misc().name_independent() {
                self.ast.decls.set_name_independent(m, false);
            }
            let chain: Vec<DeclId> = match mn.kind() {
                DeclKind::Field => vec![obj, m],
                DeclKind::IndirectField => {
                    let inner = self.ast.indirect_field_chain(m);
                    std::iter::once(obj).chain(self.ast.lists.iter::<DeclId>(inner)).collect()
                }
                _ => continue,
            };
            let prev = if in_class || !local {
                self.ast.lookup_local(ctx, DeclName::ident(name)).iter().collect()
            } else {
                self.lookup_current_scope(name)
            }
            .into_iter()
            .find(|&d| !is_tag_kind(self.kind_of(d)))
            // [class.mem.general]/22: the injected-class-name is a member
            // of the class too (clang `CheckAnonMemberRedeclaration`).
            .or_else(|| (in_class && self.is_class_named(ctx, name)).then_some(ctx));
            if let Some(p) = prev {
                let msg = self
                    .diag(DiagId::sema_anon_record_member_redecl, mn.loc())
                    .arg(if union { "union" } else { "struct" })
                    .arg(sym_str(self, name))
                    .with_note(
                        self.diag(DiagId::note_previous_declaration, self.ast.decls.get(p).loc()),
                    );
                self.emit(msg);
                continue;
            }
            let fty = mn.ty().unwrap_or(QualType::ERROR);
            let ih = DeclHead::new(ctx, DeclName::ident(name), mn.loc());
            let ind = self.builder().indirect_field(ih, fty, &chain);
            if in_class {
                // [class.union.anon]/1: a member of an anonymous union is
                // accessed as the unnamed member is (clang's
                // `IndirectFieldDecl` takes the anonymous object's access).
                let access = self.ast.decls.get(obj).misc().access();
                self.ast.decls.set_access(ind, access);
            }
            self.register_local(name, ind);
        }
        obj
    }

    /// [class.union.anon]/1: the member-specification of an anonymous
    /// union (and of an anonymous struct, the GNU extension) only defines
    /// non-static data members, all public (clang
    /// `BuildAnonymousStructOrUnion`, C++ only: a C11 anonymous union may
    /// declare a tag, visible in the enclosing scope). Each other member
    /// is an error at its name: a type (a class with a name, an
    /// enumeration, a typedef or alias), a function, a static data member
    /// (unless already rejected as declared), anything else (a template,
    /// a friend, a using-declaration). An unnamed class (an anonymous
    /// struct or union, or one with a declarator) is the extension
    /// `-Wnested-anon-types`. A tag only named by an
    /// elaborated-type-specifier belongs to the enclosing scope; an
    /// access specifier, `static_assert`, a consteval block, an empty
    /// declaration and the implicit members are fine.
    fn check_anonymous_record_members(&mut self, rec: DeclId, union: bool) {
        let what = if union { "union" } else { "struct" };
        let members: Vec<DeclId> = self.ast.decls.members(rec).collect();
        for m in members {
            let n = *self.ast.decls.get(m);
            // A friend's function (its `Friend` declaration is the
            // member) and a tag an elaborated-type-specifier declares
            // belong to another scope.
            if n.has(DeclFlags::INVALID)
                || n.has(DeclFlags::IMPLICIT)
                || (n.kind() != DeclKind::Friend && n.ctx() != Some(rec))
            {
                continue;
            }
            let id = match n.kind() {
                DeclKind::Field => {
                    let access = n.misc().access();
                    if matches!(access, Access::Private | Access::Protected) {
                        let which = if access == Access::Private { "private" } else { "protected" };
                        let d = self
                            .diag(DiagId::sema_anon_record_nonpublic_member, n.loc())
                            .arg(what)
                            .arg(which);
                        self.emit(d);
                    }
                    continue;
                }
                DeclKind::AccessSpec
                | DeclKind::StaticAssert
                | DeclKind::ConstevalBlock
                | DeclKind::Empty
                | DeclKind::IndirectField => continue,
                DeclKind::CXXRecord if n.name() == DeclName::EMPTY => {
                    DiagId::sema_anon_record_with_anonymous_type
                }
                DeclKind::CXXRecord
                | DeclKind::Enum
                | DeclKind::Typedef
                | DeclKind::TypeAlias
                | DeclKind::UnresolvedUsingTypename => DiagId::sema_anon_record_with_type,
                k if k.is_function() => DiagId::sema_anon_record_with_function,
                DeclKind::Var => DiagId::sema_anon_record_with_static,
                _ => DiagId::sema_anon_record_bad_member,
            };
            let d = self.diag(id, n.loc()).arg(what);
            self.emit(d);
        }
    }

    /// The end of the decl-specifiers written before the type-specifier
    /// of `ds` (`static const` in `static const union { };`), clang's
    /// `DeclSpec` source range: `None` when the type-specifier comes
    /// first. Read from the source text before the type-specifier.
    fn specifiers_before_type(&self, ds: &DeclSpec) -> Option<Loc> {
        let t = ds.type_loc?;
        let sm = self.diags.sm();
        let (file, pos) = sm.offset_of(t)?;
        let (_, start) = sm.offset_of(ds.loc)?;
        if pos <= start {
            return None;
        }
        let text = sm.text(file).as_bytes();
        let mut i = pos as usize;
        while i > start as usize && text.get(i - 1).is_some_and(u8::is_ascii_whitespace) {
            i -= 1;
        }
        u32::try_from(i).ok().filter(|&o| o > start).and_then(|o| sm.loc_in_range_of(t, o))
    }

    // -- name classification -----------------------------------------------------

    /// What `name` names in `X<...>::name` when the parser's lookahead
    /// skipped the template-id `X<...>` without forming the
    /// specialization: classified by the primary template's pattern (a
    /// partial or explicit specialization may differ; the parse proper
    /// looks up in the specialization). A name the pattern lacks is
    /// looked up in the explicit, then the partial specializations
    /// ([temp.expl.spec], [temp.spec.partial]): `template<> struct
    /// O<int> { template<class I> using c = I; }; O<int>::c<long> x;`.
    /// So is every name when the primary template is only declared: the
    /// template-id then names an explicit or partial specialization, and
    /// lookup in it finds the member (boost.mpl's `template<class Tag>
    /// struct at_impl;` with `template<> struct at_impl<map_tag> {
    /// template<class M, class K> struct apply ...; }`, named as
    /// `at_impl<map_tag>::apply<M, K>` inside another template).
    ///
    /// A name not found in the primary pattern is classified in the
    /// primary patterns of its dependent bases (`H<int>::type` with
    /// `template<class S> struct H : B<S> {}`): clang annotates `H<int>::`
    /// by instantiating `H<int>`, whose base `B<int>` declares `type`;
    /// the lookahead cannot instantiate (WP-802).
    pub(crate) fn classify_template_member(&self, tmpl: DeclId, name: Symbol) -> NameClass {
        self.classify_template_member_in(tmpl, name, 0)
    }

    fn classify_template_member_in(&self, tmpl: DeclId, name: Symbol, depth: u32) -> NameClass {
        let Some(p) = self.ast.template_info(tmpl).and_then(|i| i.pattern) else {
            return NameClass::Dependent;
        };
        // An instantiated member class template (e.g. `W<0>::X` after `W<0>` is
        // instantiated) has an un-defined pattern `p`; walk `instantiated_from`
        // to its primary pattern so primary members are still checked against
        // both `tmpl`'s own specializations and its origin template's
        // specializations (WP-4197, WP-4240).
        let mut primary_p = p;
        let mut origin_tmpl = tmpl;
        if self.ast.definition(primary_p).is_none() {
            let mut cur = tmpl;
            for _ in 0..8 {
                let Some(from) = self.ast.instantiated_from(cur) else { break };
                if from == cur || self.kind_of(from) != DeclKind::ClassTemplate {
                    break;
                }
                cur = from;
                if let Some(fp) = self.ast.template_info(from).and_then(|i| i.pattern)
                    && self.ast.definition(fp).is_some()
                {
                    primary_p = fp;
                    origin_tmpl = from;
                    break;
                }
            }
        }
        let noncurrent = !self.may_name_current_instantiation(tmpl);
        let in_primary = self.ast.definition(primary_p).and_then(|def| {
            self.lookup_qualified(def, name, LookupKind::Ordinary).decls.first().copied()
        });
        if let Some(d) = in_primary {
            let primary_class = self.spec_member_decl_class(d);
            if noncurrent
                && (self.template_member_conflicts_with_specs(tmpl, name, primary_class)
                    || (origin_tmpl != tmpl
                        && self.template_member_conflicts_with_specs(
                            origin_tmpl,
                            name,
                            primary_class,
                        )))
            {
                return NameClass::Dependent;
            }
            return primary_class;
        }
        if let Some(c) = self.classify_in_dependent_bases(primary_p, name, depth) {
            if noncurrent
                && (self.template_member_conflicts_with_specs(tmpl, name, c)
                    || (origin_tmpl != tmpl
                        && self.template_member_conflicts_with_specs(origin_tmpl, name, c)))
            {
                return NameClass::Dependent;
            }
            return c;
        }
        if noncurrent {
            match self.query_template_spec_members(tmpl, name) {
                Some(PatternMemberSpecClass::Unique { class, .. }) => return class,
                Some(PatternMemberSpecClass::Conflict) => return NameClass::Dependent,
                None => {}
            }
        } else if let Some(d) = self.specialization_member(tmpl, name) {
            return self.spec_member_decl_class(d);
        }
        // A member template of a class template specialization
        // whose definition is not instantiated yet (`TO<int>::FSS`
        // named by an alias template's pattern, LLVM's
        // `TrailingObjects::FixedSizeStorage`): classified in the
        // member template it was instantiated from, as for
        // `TO<int>::FSS<T>::name` (WP-730).
        match self.ast.instantiated_from(tmpl) {
            Some(from)
                if from != tmpl
                    && self.ast.definition(p).is_none()
                    && self.kind_of(from) == DeclKind::ClassTemplate =>
            {
                self.classify_template_member_in(from, name, depth)
            }
            _ => NameClass::Dependent,
        }
    }

    /// [`Sema::classify_template_member`] of `name` in the class
    /// templates named by the dependent bases of pattern `p` (`B<S>` of
    /// `H<S> : B<S>`), in declaration order; the first base whose pattern
    /// declares `name` decides. `None` when none does (or past a depth of
    /// 16, for a base chain such as `A<T> : A<T*>`).
    fn classify_in_dependent_bases(
        &self,
        p: DeclId,
        name: Symbol,
        depth: u32,
    ) -> Option<NameClass> {
        if depth >= 16 {
            return None;
        }
        let def = self.ast.definition(p)?;
        let bases: Vec<QualType> =
            self.ast.decls.bases(def, &self.ast.lists).map(|b| b.ty).collect();
        bases.into_iter().filter(|&t| self.is_dependent_type(t)).find_map(|ty| {
            let t = self.base_class_template(ty, depth)?;
            match self.classify_template_member_in(t, name, depth + 1) {
                NameClass::Dependent | NameClass::Undeclared => None,
                c => Some(c),
            }
        })
    }

    /// The class template whose primary pattern the lookahead classifies
    /// a member of dependent base `ty` in: `B<S>` names `B`; the
    /// injected-class-name of `B` names `B`; `Q<A>::template apply<S, K>`
    /// names the member template `apply` of `Q` (boost.mpl's `has_key<S,
    /// K> : has_key_impl<typename sequence_tag<S>::type>::template
    /// apply<S, K>`); `typename Q<A>::type` names what the member typedef
    /// `type` of `Q` names (boost.fusion's `has_key_impl<Tag>::apply :
    /// mpl::not_<...>::type`). `None` past a depth of 16.
    fn base_class_template(&self, ty: QualType, depth: u32) -> Option<DeclId> {
        if depth >= 16 {
            return None;
        }
        let t = match self.ast.types.view(self.strip_sugar_for_classify(ty).ty()) {
            TypeView::TemplateSpecialization { name: tn, .. } => {
                self.ast.types.template_decl(tn)?
            }
            TypeView::InjectedClassName { pattern, .. } => self.ast.described_template(pattern)?,
            TypeView::DependentTemplateSpecialization { nns, name: m, .. } => {
                let kiln_ast::types::Nns::Type { ty: q, .. } = self.ast.types.nns_view(nns) else {
                    return None;
                };
                let q = self.base_class_template(q, depth + 1)?;
                self.member_of_class_template(q, m, true)?
            }
            TypeView::DependentName { nns, name: m, .. } => {
                let kiln_ast::types::Nns::Type { ty: q, .. } = self.ast.types.nns_view(nns) else {
                    return None;
                };
                let q = self.base_class_template(q, depth + 1)?;
                let td = self
                    .member_of_class_template(q, m, false)
                    .or_else(|| self.typedef_in_dependent_bases(q, m, depth + 1))?;
                let under = self.ast.decls.get(td).ty()?;
                return self.base_class_template(under, depth + 1);
            }
            _ => return None,
        };
        (self.kind_of(t) == DeclKind::ClassTemplate).then_some(t)
    }

    /// `ty` without typedef and elaborated sugar (bounded).
    fn strip_sugar_for_classify(&self, mut ty: QualType) -> QualType {
        for _ in 0..64 {
            ty = match self.ast.types.view(ty.ty()) {
                TypeView::Typedef { underlying, .. } => underlying,
                TypeView::Elaborated { named, .. } => named,
                _ => break,
            };
        }
        ty
    }

    /// The typedef `m` that class template `q` inherits through the
    /// dependent bases of its primary pattern (boost.mpl's `not_<T>` gets
    /// `type` from `bool_<!C>` through `not_impl<C>`). `None` past a
    /// depth of 16.
    fn typedef_in_dependent_bases(&self, q: DeclId, m: Symbol, depth: u32) -> Option<DeclId> {
        if depth >= 16 {
            return None;
        }
        let pattern = self.ast.template_info(q).and_then(|i| i.pattern)?;
        let def = self.ast.definition(pattern)?;
        let bases: Vec<QualType> =
            self.ast.decls.bases(def, &self.ast.lists).map(|b| b.ty).collect();
        bases.into_iter().filter(|&t| self.is_dependent_type(t)).find_map(|ty| {
            let b = self.base_class_template(ty, depth + 1)?;
            self.member_of_class_template(b, m, false)
                .or_else(|| self.typedef_in_dependent_bases(b, m, depth + 1))
        })
    }

    /// The member `m` of class template `q` the lookahead follows, from
    /// `q`'s primary pattern, then its explicit, then its partial
    /// specializations (as [`Sema::specialization_member`]): a class
    /// template whose pattern is defined when `template_member` (the
    /// primary of boost.mpl's `has_key_impl<Tag>` only declares `apply`,
    /// which `has_key_impl<map_tag>` defines), else a typedef or alias.
    fn member_of_class_template(
        &self,
        q: DeclId,
        m: Symbol,
        template_member: bool,
    ) -> Option<DeclId> {
        use kiln_ast::templates::SpecKind;
        let first = self.ast.first(q);
        let t = &self.ast.templates;
        let primary = self.ast.template_info(q).and_then(|i| i.pattern);
        let explicit = t.specs_of(first).iter().copied().filter(|&s| {
            self.ast.spec_info(s).is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
        });
        let partial = t.partials_of(first).iter().filter_map(|&i| t.partial(i).map(|p| p.partial));
        primary.into_iter().chain(explicit).chain(partial).find_map(|s| {
            let def = self.ast.definition(s)?;
            let found = self.lookup_qualified(def, m, LookupKind::Ordinary);
            found.decls.iter().copied().map(|d| self.ast.strip_shadow(d)).find(|&d| {
                match self.kind_of(d) {
                    DeclKind::ClassTemplate if template_member => self
                        .ast
                        .template_info(d)
                        .and_then(|i| i.pattern)
                        .is_some_and(|p| self.ast.definition(p).is_some()),
                    DeclKind::Typedef | DeclKind::TypeAlias => !template_member,
                    _ => false,
                }
            })
        })
    }

    /// [`Sema::classify_name`] of `name` in `q`, a member class of a class
    /// template specialization named through a typedef
    /// (`typedef L<int>::P Q; Q::I`, `typedef L<int> D; D::P::I`) whose
    /// definition is not instantiated yet: lookahead cannot instantiate
    /// ([temp.inst]/2 happens when the nested-name-specifier is parsed),
    /// so the name is classified in the member's pattern, as a
    /// template-id qualifier is (`L<int>::P::I`). The specialization
    /// itself (`D::P`) is the WP-276 case above. A member enumeration
    /// (`N::US::Lazy`, `US` of a base `G<N>`) is classified in its pattern
    /// too, so `N c(N::US::Lazy);` declares a variable (WP-782). `None`
    /// when `q` is not such a class or enumeration.
    fn classify_uninstantiated_member(&self, q: DeclId, name: Symbol) -> Option<NameClass> {
        if !matches!(self.kind_of(q), DeclKind::CXXRecord | DeclKind::Enum)
            || self.ast.definition(q).is_some()
            || self.ast.spec_info(q).is_some()
        {
            return None;
        }
        let p = self.ast.instantiated_from(q)?;
        let def = self.ast.definition(p)?;
        let found = self.lookup_qualified(def, name, LookupKind::Ordinary);
        let Some(&d) = found.decls.first() else { return Some(NameClass::Dependent) };
        let k = self.kind_of(self.ast.strip_shadow(d));
        Some(match k {
            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate => NameClass::TypeTemplate(d),
            DeclKind::VarTemplate => NameClass::VarTemplate(d),
            DeclKind::FunctionTemplate => NameClass::FunctionTemplate(d),
            _ if is_type_kind(k) => NameClass::Type(QualType::DEPENDENT, d),
            _ => NameClass::Value(d),
        })
    }

    /// `A<args>::name` with `A` an alias template, for the lookahead: the
    /// alias's pattern names a class (template) specialization, whose
    /// primary pattern's member is classified as for `X<args>::name`
    /// (WP-278; libc++ `ElementsIter<R>::iterator_concept` as a template
    /// argument). `None` when the pattern names no class template.
    fn classify_alias_template_member(&self, tmpl: DeclId, name: Symbol) -> Option<NameClass> {
        let mut tmpl = tmpl;
        for _ in 0..64 {
            let p = self.ast.template_info(tmpl).and_then(|i| i.pattern)?;
            let mut ty = self.ast.decls.get(p).ty()?;
            // The pattern's type is its own typedef sugar over what it names.
            for _ in 0..64 {
                ty = match self.ast.types.view(ty.ty()) {
                    TypeView::Typedef { underlying, .. } => underlying,
                    TypeView::Elaborated { named, .. } => named,
                    _ => break,
                };
            }
            let TypeView::TemplateSpecialization { name: tn, .. } = self.ast.types.view(ty.ty())
            else {
                return None;
            };
            let t = self.ast.types.template_decl(tn)?;
            match self.kind_of(t) {
                DeclKind::ClassTemplate => return Some(self.classify_template_member(t, name)),
                DeclKind::TypeAliasTemplate => tmpl = t,
                _ => return None,
            }
        }
        None
    }

    /// For the lookahead of `X<args>::m::name` (WP-668): when member `m`
    /// of class template `X`'s pattern is a typedef or alias naming a
    /// class template specialization (`using jp = ptr<S>;`), that class
    /// template, in which `name` is then classified as for
    /// `ptr<args>::name` (clang annotates `X<args>::m::` by instantiating
    /// `X<args>`; the lookahead cannot). `None` for any other member.
    pub fn member_typedef_class_template(&self, m: DeclId) -> Option<DeclId> {
        if !matches!(self.kind_of(m), DeclKind::Typedef | DeclKind::TypeAlias) {
            return None;
        }
        let mut ty = self.ast.decls.get(m).ty()?;
        for _ in 0..64 {
            ty = match self.ast.types.view(ty.ty()) {
                TypeView::Typedef { underlying, .. } => underlying,
                TypeView::Elaborated { named, .. } => named,
                _ => break,
            };
        }
        let TypeView::TemplateSpecialization { name: tn, .. } = self.ast.types.view(ty.ty()) else {
            return None;
        };
        let t = self.ast.types.template_decl(tn)?;
        (self.kind_of(t) == DeclKind::ClassTemplate).then_some(t)
    }

    /// The first member named `name` of an explicit or partial
    /// specialization of `tmpl` (the lookahead fallback of
    /// [`Sema::classify_template_member`]).
    fn specialization_member(&self, tmpl: DeclId, name: Symbol) -> Option<DeclId> {
        use kiln_ast::templates::SpecKind;
        let first = self.ast.first(tmpl);
        let t = &self.ast.templates;
        let explicit = t.specs_of(first).iter().copied().filter(|&s| {
            self.ast.spec_info(s).is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
        });
        let partial = t.partials_of(first).iter().filter_map(|&i| t.partial(i).map(|p| p.partial));
        explicit.chain(partial).find_map(|s| {
            let def = self.ast.definition(s)?;
            self.lookup_qualified(def, name, LookupKind::Ordinary).decls.first().copied()
        })
    }

    /// Whether class template `tmpl` has any recorded specializations yet
    /// (fast O(1) guard for the parser's lookahead).
    pub fn has_class_specs(&self, tmpl: DeclId) -> bool {
        !self.ast.templates.specs_of(self.ast.first(tmpl)).is_empty()
    }

    /// The definition of an already-defined specialization of class template
    /// `tmpl` whose canonical arguments match `lookahead_args`, for the
    /// parser's read-only lookahead (`Parser::lookahead_existing_spec`,
    /// WP-4103, WP-4150). Indexed incrementally per template in
    /// [`ClassifyMemo::spec_lookahead`] so lookups are O(1) amortized, and
    /// also matches omitted trailing default template arguments via
    /// `SpecInfo::defaulted`.
    pub fn existing_spec_for_lookahead_args(
        &self,
        tmpl: DeclId,
        lookahead_args: &[LookaheadArg],
    ) -> Option<DeclId> {
        let key: Vec<LookaheadArgKey> = lookahead_args
            .iter()
            .map(|a| self.lookahead_arg_to_key(a))
            .collect::<Option<Vec<_>>>()?;
        let first = self.ast.first(tmpl);
        let specs = self.ast.templates.specs_of(first);
        let scanned = {
            let memo = self.classify_memo.borrow();
            memo.spec_lookahead.get(&first).map_or(0, |e| e.scanned)
        };
        let reset = scanned > specs.len();
        let start = if reset { 0 } else { scanned };
        if reset || start < specs.len() {
            let mut delta: Vec<(Box<[LookaheadArgKey]>, DeclId)> = Vec::new();
            for &s in &specs[start..] {
                kiln_ast::expr::note_search_steps(1);
                let Some((_, info)) = self.ast.spec_info(s) else { continue };
                let args = self.ast.types.args(self.ast.types.canonical_args(info.args));
                let Some(full_key) = args
                    .iter()
                    .map(|&a| self.template_arg_to_lookahead_key(a))
                    .collect::<Option<Vec<_>>>()
                else {
                    continue;
                };
                delta.push((full_key.clone().into_boxed_slice(), s));
                // Also index any prefix whose omitted trailing arguments equal
                // their parameter defaults (`SpecInfo::defaulted`), so e.g.
                // `Def<int>::Regular::name` matches `Def<int, void>` in O(1).
                let mut len = full_key.len();
                while len > 0 && len <= 64 && (info.defaulted & (1u64 << (len - 1))) != 0 {
                    len -= 1;
                    delta.push((full_key[..len].to_vec().into_boxed_slice(), s));
                }
            }
            let mut memo = self.classify_memo.borrow_mut();
            let entry = memo.spec_lookahead.entry(first).or_default();
            if reset {
                entry.by_args.clear();
            }
            for (k, s) in delta {
                entry.by_args.insert(k, s);
            }
            entry.scanned = specs.len();
        }
        let spec = {
            let memo = self.classify_memo.borrow();
            memo.spec_lookahead.get(&first)?.by_args.get(key.as_slice()).copied()?
        };
        self.ast.definition(spec)
    }

    fn template_arg_to_lookahead_key(
        &self,
        actual: kiln_ast::types::TemplateArg,
    ) -> Option<LookaheadArgKey> {
        use kiln_ast::types::ArgView;
        match actual.view() {
            ArgView::Value { value, .. } => Some(LookaheadArgKey::Int(self.const_int(value)?)),
            ArgView::Type(ty) => {
                Some(LookaheadArgKey::Type(self.canonical_type_to_lookahead_key(ty)?))
            }
            _ => None,
        }
    }

    fn canonical_type_to_lookahead_key(&self, ty: QualType) -> Option<LookaheadTypeKey> {
        let ty = self.ast.types.canonical(ty);
        match self.ast.types.view(ty.ty()) {
            TypeView::Pointer(p) => Some(LookaheadTypeKey::Pointer {
                pointee: Box::new(self.canonical_type_to_lookahead_key(p)?),
                quals: ty.quals_bits(),
            }),
            TypeView::LValueRef(p) if ty.quals().is_empty() => Some(LookaheadTypeKey::LValueRef(
                Box::new(self.canonical_type_to_lookahead_key(p)?),
            )),
            TypeView::RValueRef(p) if ty.quals().is_empty() => Some(LookaheadTypeKey::RValueRef(
                Box::new(self.canonical_type_to_lookahead_key(p)?),
            )),
            _ => Some(LookaheadTypeKey::Exact(ty)),
        }
    }

    fn lookahead_arg_to_key(&self, expected: &LookaheadArg) -> Option<LookaheadArgKey> {
        match expected {
            LookaheadArg::Int(v) => Some(LookaheadArgKey::Int(*v)),
            LookaheadArg::Type(lt) => {
                Some(LookaheadArgKey::Type(self.lookahead_type_to_key(lt, Quals::NONE)?))
            }
        }
    }

    fn lookahead_type_to_key(
        &self,
        expected: &LookaheadType,
        extra_quals: Quals,
    ) -> Option<LookaheadTypeKey> {
        match expected {
            LookaheadType::Qualified { inner, quals } => {
                self.lookahead_type_to_key(inner, extra_quals | *quals)
            }
            LookaheadType::Exact(ty) => {
                let mut exp = self.ast.types.canonical(*ty);
                if !extra_quals.is_empty() {
                    if self.ast.types.is_array(exp) {
                        return None;
                    }
                    if !self.ast.types.is_reference(exp) {
                        let q = exp.quals() | extra_quals;
                        exp = QualType::new(exp.ty(), q.bits());
                    }
                }
                self.canonical_type_to_lookahead_key(exp)
            }
            LookaheadType::Pointer { pointee, quals } => Some(LookaheadTypeKey::Pointer {
                pointee: Box::new(self.lookahead_type_to_key(pointee, Quals::NONE)?),
                quals: (*quals | extra_quals).bits(),
            }),
            LookaheadType::LValueRef(pointee) => {
                if !extra_quals.is_empty() {
                    return None;
                }
                Some(LookaheadTypeKey::LValueRef(Box::new(
                    self.lookahead_type_to_key(pointee, Quals::NONE)?,
                )))
            }
            LookaheadType::RValueRef(pointee) => {
                if !extra_quals.is_empty() {
                    return None;
                }
                Some(LookaheadTypeKey::RValueRef(Box::new(
                    self.lookahead_type_to_key(pointee, Quals::NONE)?,
                )))
            }
        }
    }

    /// Read-only integer constant value of a named enumerator or integral
    /// `constexpr`/`const` variable for parser template-argument lookahead
    /// (`O<kN>::Regular::name`, WP-4150). Never mutates or evaluates.
    pub fn lookahead_const_int(&self, d: DeclId) -> Option<i128> {
        let d = self.ast.strip_shadow(d);
        match self.kind_of(d) {
            DeclKind::EnumConstant => {
                let cv = self.ast.decls.enumerator(d)?.value?;
                self.const_int(cv)
            }
            DeclKind::Var => {
                let ty = self.ast.decls.get(d).ty()?;
                if self.is_dependent_type(ty) {
                    return None;
                }
                constfold::int_info(&self.ast, ty)?;
                let quals = self.ast.types.effective_quals(ty);
                let constexpr = self
                    .ast
                    .redecls_of(d)
                    .any(|x| self.ast.decls.var(x).is_some_and(|y| y.spec.is_constexpr()));
                if !(constexpr || (quals.is_const() && !quals.is_volatile())) {
                    return None;
                }
                let holder = self
                    .ast
                    .redecls_of(d)
                    .find(|&x| self.ast.decls.var(x).is_some_and(|y| y.init.is_some()))?;
                match self.ast.decls.var(holder)?.eval.state() {
                    kiln_ast::decl::VarEvalState::Value(cv) => self.const_int(cv),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Walks up from a pattern member class `q` to its enclosing non-current
    /// primary `ClassTemplate`'s first `DeclId` (and `ast.first(q)`).
    fn enclosing_noncurrent_pattern_template(&self, q: DeclId) -> Option<(DeclId, DeclId)> {
        if self.kind_of(q) != DeclKind::CXXRecord {
            return None;
        }
        let mut cur = q;
        for _ in 0..64 {
            let parent = self.ast.decls.get(cur).ctx()?;
            if self.kind_of(parent) != DeclKind::CXXRecord {
                return None;
            }
            if let Some(t) = self.ast.described_template(self.ast.first(parent))
                && self.kind_of(t) == DeclKind::ClassTemplate
            {
                if self.may_name_current_instantiation(t) {
                    return None;
                }
                return Some((self.ast.first(t), self.ast.first(q)));
            }
            cur = parent;
        }
        None
    }

    /// Classifies a single declaration `d` found in a specialized member class
    /// into its [`NameClass`] kind.
    fn spec_member_decl_class(&self, d: DeclId) -> NameClass {
        let k = self.kind_of(self.ast.strip_shadow(d));
        match k {
            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate => NameClass::TypeTemplate(d),
            DeclKind::VarTemplate => NameClass::VarTemplate(d),
            DeclKind::FunctionTemplate => NameClass::FunctionTemplate(d),
            _ if is_type_kind(k) => NameClass::Type(QualType::DEPENDENT, d),
            _ => NameClass::Value(d),
        }
    }

    /// Collects `(pattern_member_first, spec_member_def)` pairs for every
    /// specialized member class definition inside `spec_rec_def` corresponding
    /// to member classes of `pattern_rec_def`.
    fn collect_specialized_member_defs(
        &self,
        pattern_rec_def: DeclId,
        spec_rec_def: DeclId,
        is_spec_explicit_or_partial: bool,
        out: &mut Vec<(DeclId, DeclId)>,
    ) {
        use kiln_ast::templates::SpecKind;
        for pm in self.ast.members(pattern_rec_def) {
            if self.kind_of(pm) != DeclKind::CXXRecord {
                continue;
            }
            let Some(seg) = self.ast.decls.get(pm).name().as_ident() else { continue };
            let pm_first = self.ast.first(pm);
            let Some(sm) = self
                .lookup_qualified(spec_rec_def, seg, LookupKind::Ordinary)
                .decls
                .into_iter()
                .map(|d| self.ast.strip_shadow(d))
                .find(|&d| self.kind_of(d) == DeclKind::CXXRecord)
            else {
                continue;
            };
            let sm_first = self.ast.first(sm);
            let sm_specialized = is_spec_explicit_or_partial
                || self
                    .ast
                    .member_spec_info(sm_first)
                    .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization);
            let Some(sm_def) = self.ast.definition(sm_first) else { continue };
            if sm_specialized {
                out.push((pm_first, sm_def));
            }
            if let Some(pm_def) = self.ast.definition(pm_first) {
                self.collect_specialized_member_defs(pm_def, sm_def, sm_specialized, out);
            }
        }
    }

    /// Collects direct member classifications of a single record definition
    /// `def` (including unscoped enum enumerators, skipping friends; without
    /// borrowing `classify_memo`). Also returns whether `def` still has an
    /// undefined or still-being-defined opaque unscoped member enum whose
    /// enumerators may appear later.
    fn scan_record_direct_members(&self, def: DeclId) -> (Vec<(Symbol, NameClass)>, bool) {
        let mut entries = Vec::new();
        let mut seen = kiln_source::fx::FxHashSet::default();
        let mut has_undefined_opaque_enum = false;
        let mut record_name = |name: Symbol| {
            if !seen.insert(name) {
                return;
            }
            if let Some(d) =
                self.lookup_qualified(def, name, LookupKind::Ordinary).decls.first().copied()
            {
                entries.push((name, self.spec_member_decl_class(d)));
            }
        };
        for m in self.ast.members(def) {
            kiln_ast::expr::note_search_steps(1);
            if self.ast.decls.get(m).misc().friend() != FriendKind::None {
                continue;
            }
            if self.kind_of(m) == DeclKind::Enum && !self.is_scoped_enum(m) {
                if let Some(edef) = self.ast.definition(m)
                    && self
                        .ast
                        .decls
                        .enumeration(edef)
                        .is_some_and(|x| x.flags & EnumData::COMPLETE != 0)
                {
                    for e in self.ast.members(edef) {
                        if let Some(ename) = self.ast.decls.get(e).name().as_ident() {
                            record_name(ename);
                        }
                    }
                } else {
                    has_undefined_opaque_enum = true;
                }
            }
            if let Some(mname) = self.ast.decls.get(m).name().as_ident() {
                record_name(mname);
            }
        }
        (entries, has_undefined_opaque_enum)
    }

    /// Collects direct member classifications and direct non-dependent base
    /// class definitions of a single specialized class definition `def`
    /// (without borrowing `classify_memo`).
    fn scan_spec_member_def(&self, def: DeclId) -> (Vec<(Symbol, NameClass)>, Vec<DeclId>, bool) {
        let (entries, has_undef_enum) = self.scan_record_direct_members(def);
        let has_dep = self.has_dependent_bases(def) || has_undef_enum;
        let mut bases = Vec::new();
        if !has_dep {
            for b in self.ast.decls.bases(def, &self.ast.lists) {
                if let Some(br) = self.ast.types.as_record(b.ty)
                    && let Some(bdef) = self.ast.definition(br)
                {
                    bases.push(bdef);
                }
            }
        }
        (entries, bases, has_dep)
    }

    /// Combines two [`PatternMemberSpecClass`] observations into `agg`.
    fn merge_spec_class(agg: &mut Option<PatternMemberSpecClass>, next: PatternMemberSpecClass) {
        match (*agg, next) {
            (None, n) => *agg = Some(n),
            (Some(PatternMemberSpecClass::Conflict), _) => {}
            (_, PatternMemberSpecClass::Conflict) => *agg = Some(PatternMemberSpecClass::Conflict),
            (
                Some(PatternMemberSpecClass::Unique { class: prev, owner_ctx: prev_owner }),
                PatternMemberSpecClass::Unique { class, owner_ctx },
            ) => {
                if prev_owner == owner_ctx {
                    *agg = Some(PatternMemberSpecClass::Unique { class, owner_ctx });
                } else if !same_name_class_kind(prev, class) {
                    *agg = Some(PatternMemberSpecClass::Conflict);
                }
            }
        }
    }

    /// Direct non-dependent record base definitions of completed class `def`.
    fn direct_nondep_base_defs(&self, def: DeclId) -> Vec<DeclId> {
        let mut bases = Vec::new();
        for b in self.ast.decls.bases(def, &self.ast.lists) {
            if let Some(br) = self.ast.types.as_record(b.ty)
                && let Some(bdef) = self.ast.definition(br)
                && !self.defining.contains(&bdef)
            {
                bases.push(bdef);
            }
        }
        bases
    }

    /// Ensures every base class definition reachable from `roots` is indexed
    /// once in [`ClassifyMemo::shared_spec_bases`] (iterative post-order so
    /// arbitrarily deep base chains never overflow the stack; WP-4133, WP-4197).
    fn ensure_shared_spec_bases(&self, roots: &[DeclId]) {
        if roots.is_empty() {
            return;
        }
        // Phase 1: iterative post-order discovery of unindexed base records.
        let mut post_order: Vec<(DeclId, Vec<DeclId>)> = Vec::new();
        let mut visited = kiln_source::fx::FxHashSet::default();
        let mut stack: Vec<(DeclId, bool)> = Vec::new();
        {
            let memo = self.classify_memo.borrow();
            for &r in roots {
                if !memo.shared_spec_bases.records.contains_key(&r)
                    && !self.defining.contains(&r)
                    && visited.insert(r)
                {
                    stack.push((r, false));
                }
            }
        }
        if stack.is_empty() {
            return;
        }
        let mut direct_map: kiln_source::fx::FxHashMap<DeclId, Vec<DeclId>> =
            kiln_source::fx::FxHashMap::default();
        while let Some((bdef, expanded)) = stack.pop() {
            if expanded {
                let db = direct_map.remove(&bdef).unwrap_or_default();
                post_order.push((bdef, db));
                continue;
            }
            let db = self.direct_nondep_base_defs(bdef);
            stack.push((bdef, true));
            {
                let memo = self.classify_memo.borrow();
                for &child in &db {
                    if !memo.shared_spec_bases.records.contains_key(&child) && visited.insert(child)
                    {
                        stack.push((child, false));
                    }
                }
            }
            let _ = direct_map.insert(bdef, db);
        }
        // Phase 2: scan direct members of each newly discovered base once.
        let scanned: Vec<_> = post_order
            .into_iter()
            .map(|(bdef, db)| {
                let (entries, has_undef) = self.scan_record_direct_members(bdef);
                (bdef, entries, has_undef, db)
            })
            .collect();
        // Phase 3: insert into shared index in post-order and build small summaries.
        let mut memo = self.classify_memo.borrow_mut();
        let shared = &mut memo.shared_spec_bases;
        for (bdef, entries, own_has_undef, direct_bases) in scanned {
            if shared.records.contains_key(&bdef) {
                continue;
            }
            let has_undefined_opaque_enum = own_has_undef
                || direct_bases
                    .iter()
                    .any(|cb| shared.records.get(cb).is_some_and(|r| r.has_undefined_opaque_enum));
            let mut own_members = kiln_source::fx::FxHashMap::default();
            for (name, class) in entries {
                let _ = shared.all_names.insert(name);
                let _ = own_members.insert(name, class);
            }
            let small_summary = if has_undefined_opaque_enum {
                None
            } else {
                Self::build_small_base_summary(bdef, &own_members, &direct_bases, &shared.records)
            };
            let _ = shared.records.insert(
                bdef,
                SharedSpecBaseRecord {
                    own_members,
                    direct_bases,
                    small_summary,
                    has_undefined_opaque_enum,
                },
            );
        }
    }

    /// Computes a [`SmallBaseSummary`] for `bdef` if its direct + small-ancestor
    /// members and reachable large-base checkpoints stay within small constant
    /// bounds; returns `None` otherwise so `bdef` acts as a shared checkpoint.
    fn build_small_base_summary(
        bdef: DeclId,
        own_members: &kiln_source::fx::FxHashMap<Symbol, NameClass>,
        direct_bases: &[DeclId],
        records: &kiln_source::fx::FxHashMap<DeclId, SharedSpecBaseRecord>,
    ) -> Option<SmallBaseSummary> {
        if own_members.len() > SMALL_BASE_MEMBER_LIMIT {
            return None;
        }
        let mut folded: kiln_source::fx::FxHashMap<Symbol, PatternMemberSpecClass> =
            kiln_source::fx::FxHashMap::default();
        for (&name, &class) in own_members {
            let _ = folded.insert(name, PatternMemberSpecClass::Unique { class, owner_ctx: bdef });
        }
        let mut large_bases: Vec<DeclId> = Vec::new();
        for &cb in direct_bases {
            let Some(child) = records.get(&cb) else {
                // Cycle or currently-open base: stop folding here.
                return None;
            };
            match &child.small_summary {
                None => {
                    if !large_bases.contains(&cb) {
                        large_bases.push(cb);
                        if large_bases.len() > SMALL_BASE_CHECKPOINT_LIMIT {
                            return None;
                        }
                    }
                }
                Some(cs) => {
                    for &(name, psc) in &cs.members {
                        if own_members.contains_key(&name) {
                            continue;
                        }
                        let mut cur = folded.get(&name).copied();
                        Self::merge_spec_class(&mut cur, psc);
                        if let Some(v) = cur {
                            let _ = folded.insert(name, v);
                        }
                        if folded.len() > SMALL_BASE_MEMBER_LIMIT {
                            return None;
                        }
                    }
                    for &lb in &cs.large_bases {
                        if !large_bases.contains(&lb) {
                            large_bases.push(lb);
                            if large_bases.len() > SMALL_BASE_CHECKPOINT_LIMIT {
                                return None;
                            }
                        }
                    }
                }
            }
        }
        // Keep `bdef` as a checkpoint if it declares own members above a large
        // base so its own declarations hide any identically-named members in
        // those large bases.
        if !own_members.is_empty() && !large_bases.is_empty() {
            return None;
        }
        Some(SmallBaseSummary { members: folded.into_iter().collect(), large_bases })
    }

    /// Lazily looks up `name` across shared base record `root` and its
    /// transitive non-dependent bases, stopping at declaring classes (C++
    /// hiding rules) with a 2-hit filter and bounded persistent memo
    /// (iterative post-order; WP-4133, WP-4197).
    fn lookup_shared_spec_base(
        shared: &mut SharedSpecBaseIndex,
        root: DeclId,
        name: Symbol,
    ) -> Option<PatternMemberSpecClass> {
        if !shared.all_names.contains(&name) {
            return None;
        }
        // Direct own declaration hides all bases: O(1), zero walk, zero memo.
        let rec = shared.records.get(&root)?;
        if let Some(&class) = rec.own_members.get(&name) {
            return Some(PatternMemberSpecClass::Unique { class, owner_ctx: root });
        }
        if rec.direct_bases.is_empty() {
            return None;
        }
        if let Some(&cached) = shared.memo.get(&(root, name)) {
            return cached;
        }
        let persist_intermediate =
            !shared.walked_names.insert(name) && shared.memo.len() < MAX_SHARED_BASE_MEMO;
        let mut local: kiln_source::fx::FxHashMap<DeclId, Option<PatternMemberSpecClass>> =
            kiln_source::fx::FxHashMap::default();
        let mut stack: Vec<(DeclId, bool)> = vec![(root, false)];
        let mut active = kiln_source::fx::FxHashSet::default();
        while let Some((cur, expanded)) = stack.pop() {
            if local.contains_key(&cur) || shared.memo.contains_key(&(cur, name)) {
                let _ = active.remove(&cur);
                continue;
            }
            let Some(rec) = shared.records.get(&cur) else {
                let _ = active.remove(&cur);
                continue;
            };
            if let Some(&class) = rec.own_members.get(&name) {
                let _ = active.remove(&cur);
                let _ = local
                    .insert(cur, Some(PatternMemberSpecClass::Unique { class, owner_ctx: cur }));
                continue;
            }
            if expanded {
                let _ = active.remove(&cur);
                let agg = Self::aggregate_shared_base_node(shared, &local, rec, name);
                if persist_intermediate && shared.memo.len() < MAX_SHARED_BASE_MEMO {
                    let _ = shared.memo.insert((cur, name), agg);
                }
                let _ = local.insert(cur, agg);
                continue;
            }
            if !active.insert(cur) {
                continue;
            }
            kiln_ast::expr::note_search_steps(1);
            stack.push((cur, true));
            let children: &[DeclId] = match &rec.small_summary {
                Some(sum) => &sum.large_bases,
                None => &rec.direct_bases,
            };
            for &ch in children {
                if !local.contains_key(&ch)
                    && !shared.memo.contains_key(&(ch, name))
                    && let Some(crec) = shared.records.get(&ch)
                    && !crec.own_members.contains_key(&name)
                    && !crec.direct_bases.is_empty()
                    && !active.contains(&ch)
                {
                    stack.push((ch, false));
                }
            }
        }
        let result = local
            .get(&root)
            .copied()
            .flatten()
            .or_else(|| shared.memo.get(&(root, name)).copied().flatten());
        if shared.memo.len() < MAX_SHARED_BASE_MEMO {
            let _ = shared.memo.insert((root, name), result);
        }
        result
    }

    /// Combines a non-declaring base record's folded small summary or direct
    /// bases during [`Sema::lookup_shared_spec_base`].
    fn aggregate_shared_base_node(
        shared: &SharedSpecBaseIndex,
        local: &kiln_source::fx::FxHashMap<DeclId, Option<PatternMemberSpecClass>>,
        rec: &SharedSpecBaseRecord,
        name: Symbol,
    ) -> Option<PatternMemberSpecClass> {
        let mut agg: Option<PatternMemberSpecClass> = None;
        if let Some(sum) = &rec.small_summary {
            for &(mname, psc) in &sum.members {
                if mname == name {
                    Self::merge_spec_class(&mut agg, psc);
                }
            }
            for &lb in &sum.large_bases {
                if let Some(r) = Self::lookup_resolved_base(shared, local, lb, name) {
                    Self::merge_spec_class(&mut agg, r);
                }
            }
        } else {
            for &cb in &rec.direct_bases {
                if let Some(r) = Self::lookup_resolved_base(shared, local, cb, name) {
                    Self::merge_spec_class(&mut agg, r);
                }
            }
        }
        agg
    }

    /// Reads an already-computed base lookup from `local`, `shared.memo`, or
    /// directly from a declaring/leaf base's `own_members`.
    fn lookup_resolved_base(
        shared: &SharedSpecBaseIndex,
        local: &kiln_source::fx::FxHashMap<DeclId, Option<PatternMemberSpecClass>>,
        bdef: DeclId,
        name: Symbol,
    ) -> Option<PatternMemberSpecClass> {
        if let Some(&v) = local.get(&bdef) {
            return v;
        }
        if let Some(&cached) = shared.memo.get(&(bdef, name)) {
            return cached;
        }
        shared.records.get(&bdef).and_then(|rec| {
            rec.own_members
                .get(&name)
                .copied()
                .map(|class| PatternMemberSpecClass::Unique { class, owner_ctx: bdef })
        })
    }

    /// Attaches direct base `bdef` (already ensured in `shared`) to
    /// `PatternMemberTemplateState` for `pm_first`.
    fn attach_shared_base_to_pattern_member(
        state: &mut PatternMemberTemplateState,
        shared: &SharedSpecBaseIndex,
        pm_first: DeclId,
        bdef: DeclId,
    ) {
        if !state.seen_bases.entry(pm_first).or_default().insert(bdef) {
            return;
        }
        let Some(rec) = shared.records.get(&bdef) else {
            return;
        };
        if rec.has_undefined_opaque_enum {
            let _ = state.has_dep_base.insert(pm_first);
            return;
        }
        if let Some(sum) = &rec.small_summary {
            for &(name, psc) in &sum.members {
                kiln_ast::expr::note_search_steps(1);
                let mut cur = state.members.get(&(pm_first, name)).copied();
                Self::merge_spec_class(&mut cur, psc);
                if let Some(v) = cur {
                    let _ = state.members.insert((pm_first, name), v);
                }
            }
            for &lb in &sum.large_bases {
                kiln_ast::expr::note_search_steps(1);
                if state.large_bases_set.entry(pm_first).or_default().insert(lb) {
                    state.large_bases.entry(pm_first).or_default().push(lb);
                }
            }
        } else {
            kiln_ast::expr::note_search_steps(1);
            if state.large_bases_set.entry(pm_first).or_default().insert(bdef) {
                state.large_bases.entry(pm_first).or_default().push(bdef);
            }
        }
    }

    /// Attaches direct base `bdef` (already ensured in `shared`) to
    /// `TemplateSpecState`.
    fn attach_shared_base_to_template_spec(
        state: &mut TemplateSpecState,
        shared: &SharedSpecBaseIndex,
        bdef: DeclId,
    ) {
        if !state.seen_bases.insert(bdef) {
            return;
        }
        let Some(rec) = shared.records.get(&bdef) else {
            return;
        };
        if rec.has_undefined_opaque_enum {
            state.has_dep_base = true;
            return;
        }
        if let Some(sum) = &rec.small_summary {
            for &(name, psc) in &sum.members {
                kiln_ast::expr::note_search_steps(1);
                let mut cur = state.members.get(&name).copied();
                Self::merge_spec_class(&mut cur, psc);
                if let Some(v) = cur {
                    let _ = state.members.insert(name, v);
                }
            }
            for &lb in &sum.large_bases {
                kiln_ast::expr::note_search_steps(1);
                if state.large_bases_set.insert(lb) {
                    state.large_bases.push(lb);
                }
            }
        } else {
            kiln_ast::expr::note_search_steps(1);
            if state.large_bases_set.insert(bdef) {
                state.large_bases.push(bdef);
            }
        }
    }

    /// Merges scanned member entries from `owner` into `state.members` for
    /// `pm_first`.
    fn merge_spec_member_entries(
        state: &mut PatternMemberTemplateState,
        pm_first: DeclId,
        owner: DeclId,
        entries: &[(Symbol, NameClass)],
    ) {
        for &(name, class) in entries {
            let entry = state.members.entry((pm_first, name));
            match entry {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(PatternMemberSpecClass::Unique { class, owner_ctx: owner });
                }
                std::collections::hash_map::Entry::Occupied(mut o) => match *o.get() {
                    PatternMemberSpecClass::Unique { class: prev, owner_ctx } => {
                        if owner_ctx == owner {
                            *o.get_mut() =
                                PatternMemberSpecClass::Unique { class, owner_ctx: owner };
                        } else if !same_name_class_kind(prev, class) {
                            *o.get_mut() = PatternMemberSpecClass::Conflict;
                        }
                    }
                    PatternMemberSpecClass::Conflict => {}
                },
            }
        }
    }

    /// Merges one specialized member class definition's scanned data into
    /// `state`.
    fn merge_spec_member_def(
        state: &mut PatternMemberTemplateState,
        pm_first: DeclId,
        def: DeclId,
        entries: &[(Symbol, NameClass)],
        has_dep: bool,
    ) {
        if !state.indexed_defs.insert(def) {
            return;
        }
        if has_dep {
            let _ = state.has_dep_base.insert(pm_first);
        }
        Self::merge_spec_member_entries(state, pm_first, def, entries);
    }

    /// Ensures the incremental [`PatternMemberIndex`] for `tmpl_first` has
    /// scanned all specializations and partial specializations recorded so far.
    #[allow(clippy::too_many_lines, reason = "incremental pattern-member index and base folding")]
    fn ensure_pattern_member_index(&self, tmpl_first: DeclId) {
        use kiln_ast::templates::SpecKind;
        let t = &self.ast.templates;
        let specs = t.specs_of(tmpl_first);
        let partials = t.partials_of(tmpl_first);
        let (already_tracked, specs_scanned, partials_scanned) = {
            let memo = self.classify_memo.borrow();
            match memo.pattern_members.by_template.get(&tmpl_first) {
                Some(st) => (true, st.specs_scanned, st.partials_scanned),
                None => (false, 0, 0),
            }
        };
        let reset = specs_scanned > specs.len() || partials_scanned > partials.len();
        let spec_start = if reset { 0 } else { specs_scanned };
        let partial_start = if reset { 0 } else { partials_scanned };
        if !reset && spec_start == specs.len() && partial_start == partials.len() {
            if !already_tracked {
                // Ensure an entry exists so future `act_on_finish_record_definition`
                // hooks know this template is being tracked.
                let mut memo = self.classify_memo.borrow_mut();
                let _ = memo.pattern_members.by_template.entry(tmpl_first).or_default();
            }
            return;
        }
        let Some(pattern) = self.ast.template_info(tmpl_first).and_then(|i| i.pattern) else {
            return;
        };
        let Some(pattern_def) = self.ast.definition(pattern) else {
            return;
        };
        let mut to_index: Vec<(DeclId, DeclId)> = Vec::new();
        for &s in &specs[spec_start..] {
            kiln_ast::expr::note_search_steps(1);
            let Some(def) = self.ast.definition(s) else { continue };
            let is_explicit = self
                .ast
                .spec_info(s)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization);
            self.collect_specialized_member_defs(pattern_def, def, is_explicit, &mut to_index);
        }
        for &pi in &partials[partial_start..] {
            kiln_ast::expr::note_search_steps(1);
            let Some(p) = t.partial(pi).map(|x| x.partial) else { continue };
            let Some(def) = self.ast.definition(p) else { continue };
            self.collect_specialized_member_defs(pattern_def, def, true, &mut to_index);
        }
        // Filter out already-indexed defs before scanning their members.
        let unindexed: Vec<(DeclId, DeclId)> = if reset {
            to_index
        } else {
            let memo = self.classify_memo.borrow();
            match memo.pattern_members.by_template.get(&tmpl_first) {
                Some(st) => {
                    to_index.into_iter().filter(|&(_, d)| !st.indexed_defs.contains(&d)).collect()
                }
                None => to_index,
            }
        };
        let scanned_defs: Vec<_> = unindexed
            .into_iter()
            .map(|(pm, def)| {
                let (entries, bases, has_dep) = self.scan_spec_member_def(def);
                (pm, def, entries, bases, has_dep)
            })
            .collect();
        let mut root_bases: Vec<DeclId> = Vec::new();
        for (_, _, _, bases, has_dep) in &scanned_defs {
            if !*has_dep {
                root_bases.extend_from_slice(bases);
            }
        }
        self.ensure_shared_spec_bases(&root_bases);
        let mut memo = self.classify_memo.borrow_mut();
        let memo = &mut *memo;
        let state = memo.pattern_members.by_template.entry(tmpl_first).or_default();
        if reset {
            *state = PatternMemberTemplateState::default();
        }
        for (pm, def, entries, bases, has_dep) in &scanned_defs {
            Self::merge_spec_member_def(state, *pm, *def, entries, *has_dep);
            if !*has_dep {
                for &bdef in bases {
                    Self::attach_shared_base_to_pattern_member(
                        state,
                        &memo.shared_spec_bases,
                        *pm,
                        bdef,
                    );
                }
            }
        }
        state.specs_scanned = specs.len();
        state.partials_scanned = partials.len();
    }

    /// Maps a specialized member class definition `r` (explicit member class
    /// specialization, or member class inside an explicit/partial class
    /// template specialization) to `(enclosing_tmpl_first, pattern_member_first)`.
    fn specialized_record_pattern_member(&self, r: DeclId) -> Option<(DeclId, DeclId)> {
        use kiln_ast::templates::SpecKind;
        let first = self.ast.first(r);
        if let Some((_, m)) = self.ast.member_spec_info(first)
            && m.kind == SpecKind::ExplicitSpecialization
        {
            return self.enclosing_noncurrent_pattern_template(m.instantiated_from);
        }
        // Member class inside an explicit specialization, partial
        // specialization, or an explicitly specialized enclosing member class.
        let mut path = Vec::new();
        let mut cur = r;
        let mut base_pattern: Option<DeclId> = None;
        let mut tmpl_first: Option<DeclId> = None;
        for _ in 0..64 {
            let seg = self.ast.decls.get(cur).name().as_ident()?;
            path.push(seg);
            let parent = self.ast.decls.get(cur).ctx()?;
            if self.kind_of(parent) != DeclKind::CXXRecord {
                return None;
            }
            let pfirst = self.ast.first(parent);
            if let Some((_, m)) = self.ast.member_spec_info(pfirst)
                && m.kind == SpecKind::ExplicitSpecialization
            {
                let (t, pm) = self.enclosing_noncurrent_pattern_template(m.instantiated_from)?;
                tmpl_first = Some(t);
                base_pattern = self.ast.definition(pm);
                break;
            }
            if let Some((_, s)) = self.ast.spec_info(pfirst)
                && s.kind == SpecKind::ExplicitSpecialization
            {
                let t = self.ast.first(s.template);
                tmpl_first = Some(t);
                base_pattern = self
                    .ast
                    .template_info(t)
                    .and_then(|i| i.pattern)
                    .and_then(|p| self.ast.definition(p));
                break;
            }
            if let Some((_, p)) = self.ast.partial_spec_info(pfirst) {
                let t = self.ast.first(p.template);
                tmpl_first = Some(t);
                base_pattern = self
                    .ast
                    .template_info(t)
                    .and_then(|i| i.pattern)
                    .and_then(|p| self.ast.definition(p));
                break;
            }
            cur = parent;
        }
        let (tmpl_first, mut ctx) = (tmpl_first?, base_pattern?);
        path.reverse();
        let mut last = None;
        for &seg in &path {
            let found = self
                .lookup_qualified(ctx, seg, LookupKind::Ordinary)
                .decls
                .into_iter()
                .map(|d| self.ast.strip_shadow(d))
                .find(|&d| self.kind_of(d) == DeclKind::CXXRecord)?;
            last = Some(self.ast.first(found));
            ctx = if let Some(d) = self.ast.definition(found) {
                d
            } else {
                // Only valid if this was the last segment.
                if Some(seg) != path.last().copied() {
                    return None;
                }
                found
            };
        }
        Some((tmpl_first, last?))
    }

    /// Incrementally updates [`ClassifyMemo::pattern_members`] when a
    /// specialized member class definition completes (WP-4150).
    fn note_pattern_member_spec_defined(&mut self, r: DeclId) {
        if self.classify_memo.borrow().pattern_members.by_template.is_empty() {
            return;
        }
        let Some((tmpl_first, pm_first)) = self.specialized_record_pattern_member(r) else {
            return;
        };
        let tracked = {
            let memo = self.classify_memo.borrow();
            memo.pattern_members
                .by_template
                .get(&tmpl_first)
                .is_some_and(|st| !st.indexed_defs.contains(&r))
        };
        if !tracked {
            return;
        }
        let (entries, bases, has_dep) = self.scan_spec_member_def(r);
        if !has_dep {
            self.ensure_shared_spec_bases(&bases);
        }
        let mut memo = self.classify_memo.borrow_mut();
        let memo = &mut *memo;
        if let Some(state) = memo.pattern_members.by_template.get_mut(&tmpl_first) {
            Self::merge_spec_member_def(state, pm_first, r, &entries, has_dep);
            if !has_dep {
                for &bdef in &bases {
                    Self::attach_shared_base_to_pattern_member(
                        state,
                        &memo.shared_spec_bases,
                        pm_first,
                        bdef,
                    );
                }
            }
        }
    }

    /// Queries the aggregated specialized classification of `(q, name)` from
    /// [`ClassifyMemo::pattern_members`] (plus any currently-open specialized
    /// record in `self.defining`), in O(1) amortized time (WP-4150).
    /// Returns `Some(spec_class)` when at least one specialized member
    /// class defines `name` (or has a dependent base -> `Conflict`), or `None`
    /// when no specialized member class defines `name`.
    fn query_pattern_member_specs(
        &self,
        q: DeclId,
        name: Symbol,
    ) -> Option<PatternMemberSpecClass> {
        let (tmpl_first, q_first) = self.enclosing_noncurrent_pattern_template(q)?;
        let t = &self.ast.templates;
        if t.specs_of(tmpl_first).is_empty() && t.partials_of(tmpl_first).is_empty() {
            return None;
        }
        self.ensure_pattern_member_index(tmpl_first);
        let (mut agg, has_dep) = {
            let mut memo = self.classify_memo.borrow_mut();
            let memo = &mut *memo;
            let st = memo.pattern_members.by_template.get_mut(&tmpl_first)?;
            let mut agg = st.members.get(&(q_first, name)).copied();
            let has_dep = st.has_dep_base.contains(&q_first);
            if !has_dep
                && !matches!(agg, Some(PatternMemberSpecClass::Conflict))
                && let Some(lbs) = st.large_bases.get(&q_first)
                && !lbs.is_empty()
            {
                let (checked, mut cached) =
                    st.large_query_cache.get(&(q_first, name)).copied().unwrap_or((0, None));
                if checked < lbs.len() && !matches!(cached, Some(PatternMemberSpecClass::Conflict))
                {
                    for &lb in &lbs[checked..] {
                        if let Some(r) =
                            Self::lookup_shared_spec_base(&mut memo.shared_spec_bases, lb, name)
                        {
                            Self::merge_spec_class(&mut cached, r);
                            if matches!(cached, Some(PatternMemberSpecClass::Conflict)) {
                                break;
                            }
                        }
                    }
                    let _ = st.large_query_cache.insert((q_first, name), (lbs.len(), cached));
                }
                if let Some(r) = cached {
                    Self::merge_spec_class(&mut agg, r);
                }
            }
            (agg, has_dep)
        };
        if has_dep {
            return Some(PatternMemberSpecClass::Conflict);
        }
        let mut merge = |c: NameClass, owner: DeclId| -> bool {
            match agg {
                None => {
                    agg = Some(PatternMemberSpecClass::Unique { class: c, owner_ctx: owner });
                }
                Some(PatternMemberSpecClass::Unique { class: prev, owner_ctx }) => {
                    if owner_ctx != owner && !same_name_class_kind(prev, c) {
                        agg = Some(PatternMemberSpecClass::Conflict);
                    }
                }
                Some(PatternMemberSpecClass::Conflict) => {}
            }
            matches!(agg, Some(PatternMemberSpecClass::Conflict))
        };
        // Also check any currently-open specialized member class definition
        // (self-referential lookup inside a member spec body before `}`).
        for &open_r in &self.defining {
            if let Some((ot, opm)) = self.specialized_record_pattern_member(open_r)
                && ot == tmpl_first
                && opm == q_first
                && let Some(d) =
                    self.lookup_qualified(open_r, name, LookupKind::Ordinary).decls.first().copied()
            {
                let _ = merge(self.spec_member_decl_class(d), open_r);
            }
        }
        agg
    }

    /// When `q` is a member class of a non-current class template's primary
    /// pattern (e.g. `D<N>::Regular` or `B<T>::Mid::Regular`) and `name` was
    /// not found in `q` itself (for example `q` is only forward-declared),
    /// returns the agreed [`NameClass`] across specialized definitions of `q`
    /// in O(1) amortized time (WP-4103, WP-4150). Returns `None` if no
    /// specialization defines `name` or if two specializations disagree on its
    /// [`NameClass`] kind, so the parser resolves the real specialization.
    fn classify_pattern_member_in_specs(&self, q: DeclId, name: Symbol) -> Option<NameClass> {
        match self.query_pattern_member_specs(q, name)? {
            PatternMemberSpecClass::Unique { class, .. } => Some(class),
            PatternMemberSpecClass::Conflict => None,
        }
    }

    /// Whether any explicit/partial specialization of pattern member class `q`
    /// defines `name` with a different [`NameClass`] kind than `primary_class`
    /// (WP-4149, WP-4150): when so, lookahead that fell back to the primary
    /// pattern must not commit to `primary_class` and should let
    /// `annotate_template_scope` / `annotate_scope_at` resolve the actual
    /// specialization.
    fn pattern_member_conflicts_with_specs(
        &self,
        q: DeclId,
        name: Symbol,
        primary_class: NameClass,
    ) -> bool {
        match self.query_pattern_member_specs(q, name) {
            None => false,
            Some(PatternMemberSpecClass::Conflict) => true,
            Some(PatternMemberSpecClass::Unique { class, .. }) => {
                !same_name_class_kind(primary_class, class)
            }
        }
    }

    /// Walks up from a member `ClassTemplate` `tmpl_first` to its enclosing
    /// primary `ClassTemplate` (if `tmpl_first` is declared inside a class
    /// template's pattern, at any member-class nesting depth) and the member
    /// path leading down to `tmpl_first` (e.g. `[X]` for `W<N>::X`, or
    /// `[Mid, X]` for `W<N>::Mid::X`; WP-4197).
    fn enclosing_pattern_template_for_member_template(
        &self,
        tmpl_first: DeclId,
    ) -> Option<(DeclId, Vec<Symbol>)> {
        if self.kind_of(tmpl_first) != DeclKind::ClassTemplate {
            return None;
        }
        let mut path = vec![self.ast.decls.get(tmpl_first).name().as_ident()?];
        let mut cur = tmpl_first;
        for _ in 0..64 {
            let parent = self.ast.decls.get(cur).ctx()?;
            if self.kind_of(parent) != DeclKind::CXXRecord {
                return None;
            }
            if let Some(t) = self.ast.described_template(self.ast.first(parent))
                && self.kind_of(t) == DeclKind::ClassTemplate
            {
                path.reverse();
                return Some((self.ast.first(t), path));
            }
            path.push(self.ast.decls.get(parent).name().as_ident()?);
            cur = parent;
        }
        None
    }

    /// Collects specialized definitions of the member `ClassTemplate` reached
    /// along `path` from an outer specialization record `spec_rec_def` (WP-4197).
    fn collect_member_template_spec_defs(
        &self,
        spec_rec_def: DeclId,
        path: &[Symbol],
        is_outer_explicit_or_partial: bool,
        out: &mut Vec<DeclId>,
    ) {
        use kiln_ast::templates::SpecKind;
        let Some((&last_seg, parents)) = path.split_last() else { return };
        let mut cur = spec_rec_def;
        let mut outer_spec = is_outer_explicit_or_partial;
        for &seg in parents {
            let Some(m) = self
                .lookup_qualified(cur, seg, LookupKind::Ordinary)
                .decls
                .into_iter()
                .map(|d| self.ast.strip_shadow(d))
                .find(|&d| self.kind_of(d) == DeclKind::CXXRecord)
            else {
                return;
            };
            let m_first = self.ast.first(m);
            outer_spec |= self
                .ast
                .member_spec_info(m_first)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization);
            let Some(m_def) = self.ast.definition(m_first) else { return };
            cur = m_def;
        }
        let Some(sm) = self
            .lookup_qualified(cur, last_seg, LookupKind::Ordinary)
            .decls
            .into_iter()
            .map(|d| self.ast.strip_shadow(d))
            .find(|&d| self.kind_of(d) == DeclKind::ClassTemplate)
        else {
            return;
        };
        let sm_first = self.ast.first(sm);
        if outer_spec
            && let Some(pdef) = self
                .ast
                .template_info(sm_first)
                .and_then(|i| i.pattern)
                .and_then(|p| self.ast.definition(p))
        {
            out.push(pdef);
        }
        let t = &self.ast.templates;
        for &s in t.specs_of(sm_first) {
            kiln_ast::expr::note_search_steps(1);
            if self
                .ast
                .spec_info(s)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
                && let Some(def) = self.ast.definition(s)
            {
                out.push(def);
            }
        }
        for &pi in t.partials_of(sm_first) {
            kiln_ast::expr::note_search_steps(1);
            if let Some(p) = t.partial(pi).map(|x| x.partial)
                && let Some(def) = self.ast.definition(p)
            {
                out.push(def);
            }
        }
    }

    /// Merges scanned member entries from `owner` into `state.members`.
    fn merge_template_spec_entries(
        state: &mut TemplateSpecState,
        owner: DeclId,
        entries: &[(Symbol, NameClass)],
    ) {
        for &(name, class) in entries {
            match state.members.entry(name) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(PatternMemberSpecClass::Unique { class, owner_ctx: owner });
                }
                std::collections::hash_map::Entry::Occupied(mut o) => match *o.get() {
                    PatternMemberSpecClass::Unique { class: prev, owner_ctx } => {
                        if owner_ctx == owner {
                            *o.get_mut() =
                                PatternMemberSpecClass::Unique { class, owner_ctx: owner };
                        } else if !same_name_class_kind(prev, class) {
                            *o.get_mut() = PatternMemberSpecClass::Conflict;
                        }
                    }
                    PatternMemberSpecClass::Conflict => {}
                },
            }
        }
    }

    /// Merges one specialized class definition's scanned members into
    /// `TemplateSpecState` (WP-4133, WP-4197).
    fn merge_template_spec_def(
        state: &mut TemplateSpecState,
        def: DeclId,
        entries: &[(Symbol, NameClass)],
        has_dep: bool,
    ) {
        if !state.indexed_defs.insert(def) {
            return;
        }
        if has_dep {
            state.has_dep_base = true;
        }
        Self::merge_template_spec_entries(state, def, entries);
    }

    /// Collects newly-added explicit and partial specialization definitions for
    /// `tmpl_first` (and, when `outer` is `Some`, through its enclosing class
    /// template) starting from the recorded scan cursors.
    fn collect_new_template_spec_defs(
        &self,
        tmpl_first: DeclId,
        outer: Option<&(DeclId, Vec<Symbol>)>,
        (spec_start, partial_start, outer_spec_start, outer_partial_start): (
            usize,
            usize,
            usize,
            usize,
        ),
    ) -> Vec<DeclId> {
        use kiln_ast::templates::SpecKind;
        let t = &self.ast.templates;
        let mut to_index = Vec::new();
        for &s in &t.specs_of(tmpl_first)[spec_start..] {
            kiln_ast::expr::note_search_steps(1);
            if self
                .ast
                .spec_info(s)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
                && let Some(def) = self.ast.definition(s)
            {
                to_index.push(def);
            }
        }
        for &pi in &t.partials_of(tmpl_first)[partial_start..] {
            kiln_ast::expr::note_search_steps(1);
            if let Some(p) = t.partial(pi).map(|x| x.partial)
                && let Some(def) = self.ast.definition(p)
            {
                to_index.push(def);
            }
        }
        if let Some((outer_first, path)) = outer {
            for &s in &t.specs_of(*outer_first)[outer_spec_start..] {
                kiln_ast::expr::note_search_steps(1);
                let Some(def) = self.ast.definition(s) else { continue };
                let is_explicit = self
                    .ast
                    .spec_info(s)
                    .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization);
                self.collect_member_template_spec_defs(def, path, is_explicit, &mut to_index);
            }
            for &pi in &t.partials_of(*outer_first)[outer_partial_start..] {
                kiln_ast::expr::note_search_steps(1);
                let Some(p) = t.partial(pi).map(|x| x.partial) else { continue };
                let Some(def) = self.ast.definition(p) else { continue };
                self.collect_member_template_spec_defs(def, path, true, &mut to_index);
            }
        }
        to_index
    }

    /// Ensures the incremental [`TemplateSpecMemberIndex`] for `tmpl_first` has
    /// scanned all explicit and partial specializations recorded so far (both
    /// direct and, for a member class template, through specializations of its
    /// enclosing class template; WP-4133, WP-4197).
    fn ensure_template_spec_index(&self, tmpl_first: DeclId) {
        let t = &self.ast.templates;
        let specs_len = t.specs_of(tmpl_first).len();
        let partials_len = t.partials_of(tmpl_first).len();
        let outer = self.enclosing_pattern_template_for_member_template(tmpl_first);
        let (outer_specs_len, outer_partials_len) = match &outer {
            Some((ot, _)) => (t.specs_of(*ot).len(), t.partials_of(*ot).len()),
            None => (0, 0),
        };
        let (
            already_tracked,
            specs_scanned,
            partials_scanned,
            outer_specs_scanned,
            outer_partials_scanned,
        ) = {
            let memo = self.classify_memo.borrow();
            match memo.template_spec_members.by_template.get(&tmpl_first) {
                Some(st) => (
                    true,
                    st.specs_scanned,
                    st.partials_scanned,
                    st.outer_specs_scanned,
                    st.outer_partials_scanned,
                ),
                None => (false, 0, 0, 0, 0),
            }
        };
        let reset = specs_scanned > specs_len
            || partials_scanned > partials_len
            || outer_specs_scanned > outer_specs_len
            || outer_partials_scanned > outer_partials_len;
        let starts = if reset {
            (0, 0, 0, 0)
        } else {
            (specs_scanned, partials_scanned, outer_specs_scanned, outer_partials_scanned)
        };
        if !reset && starts == (specs_len, partials_len, outer_specs_len, outer_partials_len) {
            if !already_tracked {
                let mut memo = self.classify_memo.borrow_mut();
                let _ = memo.template_spec_members.by_template.entry(tmpl_first).or_default();
            }
            return;
        }
        let to_index = self.collect_new_template_spec_defs(tmpl_first, outer.as_ref(), starts);
        let unindexed: Vec<DeclId> = if reset {
            to_index
        } else {
            let memo = self.classify_memo.borrow();
            match memo.template_spec_members.by_template.get(&tmpl_first) {
                Some(st) => to_index.into_iter().filter(|d| !st.indexed_defs.contains(d)).collect(),
                None => to_index,
            }
        };
        let scanned_defs: Vec<_> = unindexed
            .into_iter()
            .map(|def| {
                let (entries, bases, has_dep) = self.scan_spec_member_def(def);
                (def, entries, bases, has_dep)
            })
            .collect();
        let mut root_bases: Vec<DeclId> = Vec::new();
        for (_, _, bases, has_dep) in &scanned_defs {
            if !*has_dep {
                root_bases.extend_from_slice(bases);
            }
        }
        self.ensure_shared_spec_bases(&root_bases);
        let mut memo = self.classify_memo.borrow_mut();
        let memo = &mut *memo;
        let state = memo.template_spec_members.by_template.entry(tmpl_first).or_default();
        if reset {
            *state = TemplateSpecState::default();
        }
        for (def, entries, bases, has_dep) in &scanned_defs {
            Self::merge_template_spec_def(state, *def, entries, *has_dep);
            if !*has_dep {
                for &bdef in bases {
                    Self::attach_shared_base_to_template_spec(state, &memo.shared_spec_bases, bdef);
                }
            }
        }
        state.specs_scanned = specs_len;
        state.partials_scanned = partials_len;
        state.outer_specs_scanned = outer_specs_len;
        state.outer_partials_scanned = outer_partials_len;
    }

    /// Maps a completed specialized `CXXRecord` definition `r` to every
    /// `ClassTemplate` whose [`TemplateSpecMemberIndex`] should record `r`
    /// (both its own template and, for a member-template specialization, the
    /// pattern member template it was instantiated from; WP-4133, WP-4197).
    fn template_spec_targets_for_record(&self, r: DeclId) -> Vec<DeclId> {
        use kiln_ast::templates::SpecKind;
        let first = self.ast.first(r);
        let mut targets = Vec::new();
        let mut push_chain = |mut t: DeclId| {
            for _ in 0..8 {
                let tf = self.ast.first(t);
                if self.kind_of(tf) != DeclKind::ClassTemplate {
                    break;
                }
                if !targets.contains(&tf) {
                    targets.push(tf);
                }
                match self.ast.instantiated_from(tf) {
                    Some(from) if from != tf => t = from,
                    _ => break,
                }
            }
        };
        if let Some((_, info)) = self.ast.spec_info(first)
            && info.kind == SpecKind::ExplicitSpecialization
        {
            push_chain(info.template);
        } else if let Some((_, info)) = self.ast.partial_spec_info(first) {
            push_chain(info.template);
        } else if let Some(t) = self.ast.described_template(first)
            && self.kind_of(t) == DeclKind::ClassTemplate
        {
            // Member class template defined inside an explicit/partial
            // specialization of an enclosing class template.
            let mut path = Vec::new();
            if let Some(seg) = self.ast.decls.get(t).name().as_ident() {
                path.push(seg);
                let mut cur = t;
                let mut base_pattern: Option<DeclId> = None;
                for _ in 0..64 {
                    let Some(parent) = self.ast.decls.get(cur).ctx() else { break };
                    if self.kind_of(parent) != DeclKind::CXXRecord {
                        break;
                    }
                    let pfirst = self.ast.first(parent);
                    if let Some((_, s)) = self.ast.spec_info(pfirst)
                        && s.kind == SpecKind::ExplicitSpecialization
                    {
                        base_pattern = self
                            .ast
                            .template_info(self.ast.first(s.template))
                            .and_then(|i| i.pattern)
                            .and_then(|p| self.ast.definition(p));
                        break;
                    }
                    if let Some((_, p)) = self.ast.partial_spec_info(pfirst) {
                        base_pattern = self
                            .ast
                            .template_info(self.ast.first(p.template))
                            .and_then(|i| i.pattern)
                            .and_then(|pat| self.ast.definition(pat));
                        break;
                    }
                    if let Some((_, m)) = self.ast.member_spec_info(pfirst)
                        && m.kind == SpecKind::ExplicitSpecialization
                    {
                        base_pattern = self.ast.definition(self.ast.first(m.instantiated_from));
                        break;
                    }
                    let Some(pseg) = self.ast.decls.get(parent).name().as_ident() else { break };
                    path.push(pseg);
                    cur = parent;
                }
                if let Some(mut ctx) = base_pattern {
                    path.reverse();
                    if let Some((&last_seg, parents)) = path.split_last() {
                        let mut ok = true;
                        for &seg in parents {
                            let Some(next) = self
                                .lookup_qualified(ctx, seg, LookupKind::Ordinary)
                                .decls
                                .into_iter()
                                .map(|d| self.ast.strip_shadow(d))
                                .find(|&d| self.kind_of(d) == DeclKind::CXXRecord)
                                .and_then(|d| self.ast.definition(d))
                            else {
                                ok = false;
                                break;
                            };
                            ctx = next;
                        }
                        if ok
                            && let Some(pt) = self
                                .lookup_qualified(ctx, last_seg, LookupKind::Ordinary)
                                .decls
                                .into_iter()
                                .map(|d| self.ast.strip_shadow(d))
                                .find(|&d| self.kind_of(d) == DeclKind::ClassTemplate)
                        {
                            push_chain(pt);
                        }
                    }
                }
            }
        }
        targets
    }

    /// Incrementally updates [`ClassifyMemo::template_spec_members`] when a
    /// specialized class definition completes (WP-4133, WP-4197).
    fn note_template_spec_defined(&mut self, r: DeclId) {
        if self.classify_memo.borrow().template_spec_members.by_template.is_empty() {
            return;
        }
        let targets = self.template_spec_targets_for_record(r);
        if targets.is_empty() {
            return;
        }
        let tracked: Vec<DeclId> = {
            let memo = self.classify_memo.borrow();
            targets
                .into_iter()
                .filter(|t| {
                    memo.template_spec_members
                        .by_template
                        .get(t)
                        .is_some_and(|st| !st.indexed_defs.contains(&r))
                })
                .collect()
        };
        if tracked.is_empty() {
            return;
        }
        let (entries, bases, has_dep) = self.scan_spec_member_def(r);
        if !has_dep {
            self.ensure_shared_spec_bases(&bases);
        }
        let mut memo = self.classify_memo.borrow_mut();
        let memo = &mut *memo;
        for t in tracked {
            if let Some(state) = memo.template_spec_members.by_template.get_mut(&t) {
                Self::merge_template_spec_def(state, r, &entries, has_dep);
                if !has_dep {
                    for &bdef in &bases {
                        Self::attach_shared_base_to_template_spec(
                            state,
                            &memo.shared_spec_bases,
                            bdef,
                        );
                    }
                }
            }
        }
    }

    /// Queries the aggregated specialized classification of `(tmpl, name)` from
    /// [`ClassifyMemo::template_spec_members`] in O(1) amortized time
    /// (WP-4133, WP-4197).
    fn query_template_spec_members(
        &self,
        tmpl: DeclId,
        name: Symbol,
    ) -> Option<PatternMemberSpecClass> {
        let tmpl_first = self.ast.first(tmpl);
        if self.kind_of(tmpl_first) != DeclKind::ClassTemplate {
            return None;
        }
        let t = &self.ast.templates;
        let has_own = !t.specs_of(tmpl_first).is_empty() || !t.partials_of(tmpl_first).is_empty();
        let has_outer = self
            .enclosing_pattern_template_for_member_template(tmpl_first)
            .is_some_and(|(ot, _)| !t.specs_of(ot).is_empty() || !t.partials_of(ot).is_empty());
        if !has_own && !has_outer && self.defining.is_empty() {
            return None;
        }
        self.ensure_template_spec_index(tmpl_first);
        let (mut agg, has_dep) = {
            let mut memo = self.classify_memo.borrow_mut();
            let memo = &mut *memo;
            let st = memo.template_spec_members.by_template.get_mut(&tmpl_first)?;
            let mut agg = st.members.get(&name).copied();
            let has_dep = st.has_dep_base;
            if !has_dep
                && !matches!(agg, Some(PatternMemberSpecClass::Conflict))
                && !st.large_bases.is_empty()
            {
                let (checked, mut cached) =
                    st.large_query_cache.get(&name).copied().unwrap_or((0, None));
                if checked < st.large_bases.len()
                    && !matches!(cached, Some(PatternMemberSpecClass::Conflict))
                {
                    for &lb in &st.large_bases[checked..] {
                        if let Some(r) =
                            Self::lookup_shared_spec_base(&mut memo.shared_spec_bases, lb, name)
                        {
                            Self::merge_spec_class(&mut cached, r);
                            if matches!(cached, Some(PatternMemberSpecClass::Conflict)) {
                                break;
                            }
                        }
                    }
                    let _ = st.large_query_cache.insert(name, (st.large_bases.len(), cached));
                }
                if let Some(r) = cached {
                    Self::merge_spec_class(&mut agg, r);
                }
            }
            (agg, has_dep)
        };
        if has_dep {
            return Some(PatternMemberSpecClass::Conflict);
        }
        let mut merge = |c: NameClass, owner: DeclId| -> bool {
            match agg {
                None => {
                    agg = Some(PatternMemberSpecClass::Unique { class: c, owner_ctx: owner });
                }
                Some(PatternMemberSpecClass::Unique { class: prev, owner_ctx }) => {
                    if owner_ctx != owner && !same_name_class_kind(prev, c) {
                        agg = Some(PatternMemberSpecClass::Conflict);
                    }
                }
                Some(PatternMemberSpecClass::Conflict) => {}
            }
            matches!(agg, Some(PatternMemberSpecClass::Conflict))
        };
        for &open_r in &self.defining {
            if self.template_spec_targets_for_record(open_r).contains(&tmpl_first)
                && let Some(d) =
                    self.lookup_qualified(open_r, name, LookupKind::Ordinary).decls.first().copied()
            {
                let _ = merge(self.spec_member_decl_class(d), open_r);
            }
        }
        agg
    }

    /// Whether any explicit or partial specialization of `tmpl` (including
    /// specializations of a member class template reached through enclosing
    /// template specializations) defines `name` with a different [`NameClass`]
    /// kind than `primary_class` (WP-4133, WP-4197).
    fn template_member_conflicts_with_specs(
        &self,
        tmpl: DeclId,
        name: Symbol,
        primary_class: NameClass,
    ) -> bool {
        match self.query_template_spec_members(tmpl, name) {
            None => false,
            Some(PatternMemberSpecClass::Conflict) => true,
            Some(PatternMemberSpecClass::Unique { class, .. }) => {
                !same_name_class_kind(primary_class, class)
            }
        }
    }

    /// True if `tmpl` is a non-current `ClassTemplate` whose explicit or
    /// partial specializations declare a member named `name` (e.g. overriding
    /// a member template, alias template, typedef, or nested class; WP-4197).
    pub fn template_spec_declares(&self, tmpl: DeclId, name: Symbol) -> bool {
        self.kind_of(tmpl) == DeclKind::ClassTemplate
            && !self.may_name_current_instantiation(tmpl)
            && self.query_template_spec_members(tmpl, name).is_some()
    }

    /// `sizeof(name)` for the parser's lookahead: `name` names a variable
    /// or a type that is complete and not dependent.
    pub fn lookahead_sizeof_name(&self, name: Symbol) -> Option<i128> {
        let ty = match self.classify_name(name, None) {
            NameClass::Value(d) if matches!(self.kind_of(d), DeclKind::Var | DeclKind::ParmVar) => {
                self.ast.decls.get(d).ty()?
            }
            NameClass::Type(_, d) => self.ast.decls.get(d).ty()?,
            _ => return None,
        };
        if self.is_dependent_type(ty) || self.ast.types.is_reference(ty) {
            return None;
        }
        let (size, _) = self.query_type_size_align_ref(ty)?;
        Some(i128::from(size))
    }

    /// The context a qualifier `q` given to [`Sema::classify_name`] is
    /// looked up in: a typedef qualifier names its class or enumeration,
    /// as in `nested_name_from_found` ([basic.lookup.qual.general]/1).
    pub(crate) fn type_name_qualifier(&self, q: DeclId) -> DeclId {
        match self.kind_of(q) {
            // A typedef naming the current instantiation names its class.
            DeclKind::Typedef | DeclKind::TypeAlias if self.is_dependent_ctx(q) => {
                self.typedef_current_instantiation(q).unwrap_or(q)
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let ty = self.ast.decls.get(q).ty().unwrap_or(QualType::ERROR);
                let r = self.ast.types.as_record(ty).or_else(|| self.ast.types.as_enum(ty));
                r.map_or(q, |r| self.ast.definition(r).unwrap_or(r))
            }
            _ => q,
        }
    }

    /// The class template of `q` (after [`Self::type_name_qualifier`])
    /// when `q` is a specialization that is not instantiated yet, so a
    /// lookahead classifies its members by the template's pattern
    /// (WP-276); `None` otherwise.
    pub fn uninstantiated_spec_template(&self, q: DeclId) -> Option<DeclId> {
        let q = self.type_name_qualifier(q);
        if self.kind_of(q) != DeclKind::CXXRecord || self.ast.definition(q).is_some() {
            return None;
        }
        let (_, spec) = self.ast.spec_info(q)?;
        (spec.kind != kiln_ast::templates::SpecKind::ExplicitSpecialization)
            .then_some(spec.template)
    }

    /// What an identifier names here (for parser decisions,
    /// [basic.lookup.unqual]); `qualifier` is the context named by a
    /// preceding nested-name-specifier.
    ///
    /// Memoized under [`Sema::lookup_stamp`] (spec/parse.md §2.5): the
    /// parser's lookahead classifies each name of a nested template-id
    /// several times before parsing it.
    pub fn classify_name(&self, name: Symbol, qualifier: Option<DeclId>) -> NameClass {
        self.classify_memoized(name, qualifier, false, || {
            self.classify_name_uncached(name, qualifier)
        })
    }

    /// [`Sema::classify_name`] through the memo; `nested` keys
    /// [`Sema::classify_nested_name`]'s results apart.
    fn classify_memoized(
        &self,
        name: Symbol,
        qualifier: Option<DeclId>,
        nested: bool,
        f: impl FnOnce() -> NameClass,
    ) -> NameClass {
        // A classification is a lookup, also when the memo answers it,
        // except in a dependent scope, where none runs (spec/ast.md
        // §18.17.1, [temp.dep.type]/6).
        if self.records_ref_marks() && qualifier.is_none_or(|q| !self.is_dependent_ctx(q)) {
            self.note_lookup_mark();
        }
        let stamp = self.lookup_stamp();
        let key = (name, qualifier, nested);
        {
            let mut m = self.classify_memo.borrow_mut();
            if m.stamp != stamp {
                m.stamp = stamp;
                m.map.clear();
            }
            if let Some(&c) = m.map.get(&key) {
                return c;
            }
        }
        let c = f();
        let mut m = self.classify_memo.borrow_mut();
        // A nested classification may have refreshed the memo; keep only
        // results computed under the current stamp, and bound the table.
        if m.stamp == stamp {
            if m.map.len() >= CLASSIFY_MEMO_MAX {
                m.map.clear();
            }
            let _ = m.map.insert(key, c);
        }
        c
    }

    fn classify_name_uncached(&self, name: Symbol, qualifier: Option<DeclId>) -> NameClass {
        let qualifier = qualifier.map(|q| self.type_name_qualifier(q));
        if let Some(q) = qualifier
            && self.kind_of(q) == DeclKind::ClassTemplate
        {
            return self.classify_template_member(q, name);
        }
        // A typedef naming a class template specialization that is not
        // instantiated yet (`typedef X<int> T; T::name<...>`): the
        // lookahead cannot instantiate, so classify by the template as
        // for `X<int>::name` (WP-276).
        if let Some(q) = qualifier
            && let Some(t) = self.uninstantiated_spec_template(q)
        {
            return self.classify_template_member(t, name);
        }
        if let Some(q) = qualifier
            && self.kind_of(q) == DeclKind::TypeAliasTemplate
            && let Some(c) = self.classify_alias_template_member(q, name)
        {
            return c;
        }
        if let Some(q) = qualifier
            && let Some(c) = self.classify_uninstantiated_member(q, name)
        {
            return c;
        }
        if let Some(q) = qualifier
            && self.is_dependent_ctx(q)
        {
            return NameClass::Dependent;
        }
        let found = match qualifier {
            Some(q) => self.lookup_qualified(q, name, LookupKind::Ordinary),
            None => self.lookup_name(name, LookupKind::Ordinary),
        };
        // Not found in the current instantiation, which has a dependent
        // base: a member of an unknown specialization
        // ([temp.dep.type]/6; `X::B::type` in `X<T> : B<T>`, clang's
        // `NotFoundInCurrentInstantiation`).
        if let Some(q) = qualifier
            && self.kind_of(q) == DeclKind::CXXRecord
        {
            if found.decls.is_empty() {
                if self.has_dependent_bases(q) {
                    return NameClass::Dependent;
                }
                if let Some(c) = self.classify_pattern_member_in_specs(q, name) {
                    return c;
                }
            } else {
                let c = self.classify_found(&found);
                if self.pattern_member_conflicts_with_specs(q, name, c) {
                    return NameClass::Undeclared;
                }
                return c;
            }
        }
        self.classify_found(&found)
    }

    /// [class.qual]/2 for a template-id `C::C<args>` (or `C::template
    /// C<args>`) not followed by `::`: the qualifier `ctx` is a class
    /// named `name`, so the name is its injected-class-name and names the
    /// constructors, not the template (clang `ActOnTemplateIdType` /
    /// `ActOnTypenameType` compare the identifiers; WP-1903).
    pub fn qualifier_names_template(&self, ctx: DeclId, name: Symbol) -> bool {
        let ctx = self.type_name_qualifier(ctx);
        self.kind_of(ctx) == DeclKind::CXXRecord
            && self.ast.decls.get(ctx).name().as_ident() == Some(name)
    }

    /// Whether `d`, found as `name` in qualifier context `ctx`, is the
    /// injected-class-name of `ctx` itself (so `ctx::name` names the
    /// constructors, [class.qual]/2).
    pub fn names_own_class(&self, ctx: DeclId, name: Symbol, d: DeclId) -> bool {
        let ctx = self.type_name_qualifier(ctx);
        self.kind_of(d) == DeclKind::CXXRecord
            && self.kind_of(ctx) == DeclKind::CXXRecord
            && self.ast.decls.get(d).name().as_ident() == Some(name)
            && self.ast.first(d) == self.ast.first(ctx)
    }

    /// The injected-class-name of a class template specialization that
    /// `name` (in `qualifier`, or unqualified) finds outside that
    /// specialization's own scope, e.g. a base class's through a derived
    /// class (`B::V` or `V` in `struct B : V<long>`): not followed by `<`
    /// it names the specialization's class type ([temp.local]/1,
    /// [class.qual]/2), while [`Sema::classify_name`] gives the class
    /// template (for `V<int>`). `None` for any other name, and for the
    /// injected-class-name of the class whose scope we are in, which
    /// [`Sema::injected_class_type`] spells.
    pub fn injected_specialization_name(
        &self,
        name: Symbol,
        qualifier: Option<DeclId>,
    ) -> Option<NameClass> {
        let found = match qualifier.map(|q| self.type_name_qualifier(q)) {
            Some(q) if matches!(self.kind_of(q), DeclKind::CXXRecord) => {
                if self.is_dependent_ctx(q) {
                    return None;
                }
                self.lookup_qualified(q, name, LookupKind::Ordinary)
            }
            Some(_) => return None,
            None => self.lookup_name(name, LookupKind::Ordinary),
        };
        if found.ambiguity.is_some() {
            return None;
        }
        let &[d] = found.decls.as_slice() else { return None };
        if self.kind_of(d) != DeclKind::CXXRecord
            || self.ast.decls.get(d).name().as_ident() != Some(name)
        {
            return None;
        }
        let (_, spec) = self.ast.spec_info(self.ast.first(d))?;
        if self
            .injected_class_decl(spec.template)
            .is_some_and(|c| self.ast.first(c) == self.ast.first(d))
        {
            return None;
        }
        Some(NameClass::Type(self.tag_type(d), d))
    }

    /// [`Sema::classify_name`] of a name followed by `::`: lookup of a
    /// name before `::` considers only namespaces, types and templates
    /// whose specializations are types ([basic.lookup.qual]/1), so a
    /// variable `fs` does not hide the namespace alias in `fs::path(..)`.
    pub fn classify_nested_name(&self, name: Symbol, qualifier: Option<DeclId>) -> NameClass {
        self.classify_memoized(name, qualifier, true, || {
            self.classify_nested_name_uncached(name, qualifier)
        })
    }

    fn classify_nested_name_uncached(&self, name: Symbol, qualifier: Option<DeclId>) -> NameClass {
        if let Some(q) = qualifier.map(|q| self.type_name_qualifier(q)) {
            if self.kind_of(q) == DeclKind::CXXRecord
                && self.enclosing_noncurrent_pattern_template(q).is_some()
            {
                // When lookahead walks through a member class of a non-current
                // class template's pattern (`O<0+1>::Regular::Inner::val`) and
                // `Inner` is not declared in the primary pattern (or is also
                // declared in a specialized definition of `Regular`), do not
                // arbitrarily commit to one specialization's `Inner`; leave it
                // `Dependent` so `template_scope_end` / `annotate_scope_at`
                // resolves the real specialization (WP-4149).
                let in_pattern =
                    !self.lookup_qualified(q, name, LookupKind::Ordinary).decls.is_empty();
                if !in_pattern || self.query_pattern_member_specs(q, name).is_some() {
                    return NameClass::Dependent;
                }
            } else if self.template_spec_declares(q, name) {
                // Similarly, when lookahead walks through a non-current class
                // template (`W<0+1>::template X<1+1>::Inner::name` or
                // `O<0+1>::Inner::name`) whose explicit/partial specializations
                // declare `name`, defer to real scope annotation (WP-4197).
                return NameClass::Dependent;
            }
        }
        let class = self.classify_name(name, qualifier);
        if !matches!(class, NameClass::Value(_) | NameClass::FunctionTemplate(_)) {
            return class;
        }
        let q = qualifier.map(|q| self.type_name_qualifier(q));
        let found = match q {
            Some(q) => self.lookup_qualified(q, name, LookupKind::Nested),
            None => self.lookup_name(name, LookupKind::Nested),
        };
        if found.decls.is_empty() {
            return class;
        }
        self.classify_found(&found)
    }

    /// The [`NameClass`] of the class-name of a base-specifier: a
    /// type-only lookup ([class.derived.general]/2), so a namespace of an
    /// inner scope does not hide a class of an outer one (clang 22; clang
    /// 19 looks it up as a nested-name-specifier name).
    pub fn classify_base_class_name(&self, name: Symbol, qualifier: Option<DeclId>) -> NameClass {
        let class = self.classify_nested_name(name, qualifier);
        if self.clang_compat < 22 || !matches!(class, NameClass::Namespace(_)) {
            return class;
        }
        let q = qualifier.map(|q| self.type_name_qualifier(q));
        let found = match q {
            Some(q) => self.lookup_qualified(q, name, LookupKind::Type),
            None => self.lookup_name(name, LookupKind::Type),
        };
        if found.decls.is_empty() { class } else { self.classify_found(&found) }
    }

    /// The [`NameClass`] of a non-empty ordinary (or nested-name) lookup
    /// result.
    pub(crate) fn classify_found(&self, found: &crate::lookup::Found) -> NameClass {
        let Some(&d) = found.decls.first() else { return NameClass::Undeclared };
        // An ambiguous lookup that found a type recovers with the
        // earliest type found ([basic.lookup.general]/1; clang's
        // `getTypeName`): the parser commits to a type-name and
        // [`Sema::diagnose_ambiguous_name`] reports the ambiguity once.
        let d = self.ambiguous_type_recovery(found).unwrap_or(d);
        let k = self.ast.decls.get(d).kind();
        if k == DeclKind::Namespace {
            return NameClass::Namespace(d);
        }
        if k == DeclKind::TemplateTemplateParm && self.templ.keyless_ttps.contains(&d) {
            // Names no template (clang 22): "no template named 'T'".
            return NameClass::Undeclared;
        }
        if k == DeclKind::NamespaceAlias {
            // [namespace.alias]/2: an alias names its namespace.
            return NameClass::Namespace(self.ast.resolve_alias(d));
        }
        // The injected-class-name of a class template's pattern names the
        // template ([temp.local]/1): `X` alone is `X<P...>`, `X<A>` a
        // template-id.
        if k == DeclKind::CXXRecord
            && let Some(t) = self.injected_template_of(d)
        {
            return NameClass::TypeTemplate(t);
        }
        if is_type_kind(k) {
            let ty = if matches!(
                k,
                DeclKind::Typedef
                    | DeclKind::TypeAlias
                    | DeclKind::TemplateTypeParm
                    | DeclKind::UnresolvedUsingTypename
            ) {
                self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR)
            } else {
                self.tag_type(d)
            };
            return NameClass::Type(ty, d);
        }
        match k {
            // A concept or variable template template parameter's name is
            // a concept-name or template-name of that kind (P2841R7
            // [temp.param]/8).
            DeclKind::TemplateTemplateParm
                if self.ttp_kind(d) == kiln_ast::templates::TtpKind::Concept =>
            {
                return NameClass::Concept(d);
            }
            DeclKind::TemplateTemplateParm
                if self.ttp_kind(d) == kiln_ast::templates::TtpKind::Variable =>
            {
                return NameClass::VarTemplate(d);
            }
            DeclKind::ClassTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::TemplateTemplateParm
            | DeclKind::BuiltinTemplate => {
                return NameClass::TypeTemplate(d);
            }
            DeclKind::VarTemplate => return NameClass::VarTemplate(d),
            DeclKind::Concept => return NameClass::Concept(d),
            _ => {}
        }
        if let Some(&f) = found
            .decls
            .iter()
            .find(|&&x| self.kind_of(self.ast.strip_shadow(x)) == DeclKind::FunctionTemplate)
        {
            return NameClass::FunctionTemplate(self.ast.strip_shadow(f));
        }
        NameClass::Value(d)
    }

    /// True if `found`, the result of an ordinary lookup, is ambiguous
    /// ([basic.lookup.general]/1, [namespace.udir]/6, [namespace.udecl],
    /// [class.member.lookup]/6): distinct entities that are not one overload
    /// set (`UnresolvedUsingValue` is overloadable with functions and other
    /// `UnresolvedUsingValue` declarations, whereas `UnresolvedUsingTypename`
    /// is not).
    pub(crate) fn is_ambiguous_lookup(&self, found: &crate::lookup::Found) -> bool {
        found.ambiguity.is_some() || self.ast.is_ambiguous_ordinary_lookup(&found.decls)
    }

    /// Whether `found`, a lookup for a nested-name-specifier, a
    /// namespace-name or a template-name, holds distinct entities that
    /// are all members of namespaces ([basic.lookup.general]/1): two
    /// namespaces (an alias counting as the namespace it names), two
    /// types (a typedef-name counting as its type) or two templates.
    /// Class-scope results are [`Sema::diagnose_member_ambiguity`]'s.
    pub(crate) fn is_ambiguous_namespace_scope_lookup(&self, found: &crate::lookup::Found) -> bool {
        found.ambiguity.is_none() && self.ast.is_ambiguous_namespace_scope_lookup(&found.decls)
    }

    /// The canonical type a type declaration `d` designates (a typedef's
    /// underlying type, a class's type), the identity of a type name for
    /// lookup ([class.member.lookup]/3, [dcl.typedef]/3); `None` for a
    /// non-type or a dependent using-declaration.
    pub(crate) fn designated_type(&self, d: DeclId) -> Option<QualType> {
        self.ast.designated_type(d)
    }

    /// The declaration an ambiguous lookup `found` recovers with when one
    /// of the candidates is a type: the earliest such declaration, as
    /// clang's `getTypeName` picks it (`None` if `found` is not ambiguous
    /// or holds no type).
    fn ambiguous_type_recovery(&self, found: &crate::lookup::Found) -> Option<DeclId> {
        if found.decls.len() < 2 || !self.is_ambiguous_lookup(found) {
            return None;
        }
        found
            .decls
            .iter()
            .copied()
            .filter(|&x| is_type_kind(self.kind_of(self.ast.strip_shadow(x))))
            .min_by_key(|x| x.index())
    }

    /// Reports an ambiguous ordinary lookup of `name` (after `qualifier`)
    /// where the parser commits to it: a type-name in a decl-specifier,
    /// or an identifier that starts a statement (clang's `ClassifyName`).
    /// Distinct entities are clang's `err_ambiguous_reference` with a
    /// "candidate found by name lookup" note each; an ambiguous class
    /// member lookup is [`Sema::diagnose_member_ambiguity`]'s. True if the
    /// lookup was ambiguous ([basic.lookup.general]/1).
    pub fn diagnose_ambiguous_name(
        &mut self,
        name: Symbol,
        qualifier: Option<DeclId>,
        loc: Loc,
    ) -> bool {
        self.diagnose_name_lookup(name, qualifier, loc).is_some_and(|(_, ambiguous)| ambiguous)
    }

    /// Diagnoses an ambiguous base-specifier class-name ([class.derived.general]/2,
    /// [namespace.udecl], [class.member.lookup]): a type-only lookup (`LookupKind::Type`
    /// in clang 22, `LookupKind::Nested` in clang 19), matching
    /// [`Sema::classify_base_class_name`], so non-type declarations such as
    /// `UnresolvedUsingValue` do not conflict with a type.
    pub fn diagnose_base_class_ambiguity(
        &mut self,
        name: Symbol,
        qualifier: Option<DeclId>,
        loc: Loc,
    ) -> bool {
        let qualifier = qualifier.map(|q| self.type_name_qualifier(q));
        if qualifier
            .is_some_and(|q| self.kind_of(q) == DeclKind::ClassTemplate || self.is_dependent_ctx(q))
        {
            return false;
        }
        let kind = if self.clang_compat >= 22 { LookupKind::Type } else { LookupKind::Nested };
        let found = match qualifier {
            Some(q) => self.lookup_qualified(q, name, kind),
            None => self.lookup_name(name, kind),
        };
        if self.diagnose_member_ambiguity(&found, DeclName::ident(name), loc) {
            return true;
        }
        if !self.is_ambiguous_lookup(&found) {
            return false;
        }
        self.diagnose_ambiguous_reference(
            DeclName::ident(name),
            &found.decls,
            qualifier.is_none(),
            loc,
        );
        true
    }

    /// Diagnoses an ambiguous unqualified type template name:
    /// [`Sema::diagnose_base_class_ambiguity`] without a qualifier and with
    /// `LookupKind::Type` at every compatibility level. True if it reported.
    pub fn diagnose_class_template_name_ambiguity(&mut self, name: Symbol, loc: Loc) -> bool {
        let found = self.lookup_name(name, LookupKind::Type);
        if self.diagnose_member_ambiguity(&found, DeclName::ident(name), loc) {
            return true;
        }
        if !self.is_ambiguous_lookup(&found) {
            return false;
        }
        self.diagnose_ambiguous_reference(DeclName::ident(name), &found.decls, true, loc);
        true
    }

    /// The using-declaration selected by the ordinary lookup used to
    /// diagnose the committed type-name of a friend declaration.
    pub fn diagnose_friend_type_name(
        &mut self,
        name: Symbol,
        qualifier: Option<DeclId>,
        selected: DeclId,
        loc: Loc,
    ) -> Option<DeclId> {
        let (found, ambiguous) = self.diagnose_name_lookup(name, qualifier, loc)?;
        (!ambiguous).then(|| self.friend_type_found_via(&found, selected)).flatten()
    }

    /// The using-declaration selected by type-name lookup immediately at
    /// a friend template-id, before parsing its arguments.
    pub fn friend_type_name_via(
        &self,
        name: Symbol,
        qualifier: Option<DeclId>,
        selected: DeclId,
    ) -> Option<DeclId> {
        let found = match qualifier.map(|q| self.type_name_qualifier(q)) {
            Some(q) => self.lookup_qualified(q, name, LookupKind::Ordinary),
            None => self.lookup_name(name, LookupKind::Ordinary),
        };
        (!self.is_ambiguous_lookup(&found))
            .then(|| self.friend_type_found_via(&found, selected))
            .flatten()
    }

    fn friend_type_found_via(
        &self,
        found: &crate::lookup::Found,
        selected: DeclId,
    ) -> Option<DeclId> {
        let first = self.ast.first(selected);
        let i = found.decls.iter().position(|&d| self.ast.first(d) == first)?;
        self.ast.shadow_using(found.shadow(i)?)
    }

    fn diagnose_name_lookup(
        &mut self,
        name: Symbol,
        qualifier: Option<DeclId>,
        loc: Loc,
    ) -> Option<(crate::lookup::Found, bool)> {
        let qualifier = qualifier.map(|q| self.type_name_qualifier(q));
        if qualifier
            .is_some_and(|q| self.kind_of(q) == DeclKind::ClassTemplate || self.is_dependent_ctx(q))
        {
            return None;
        }
        let found = match qualifier {
            Some(q) => self.lookup_qualified(q, name, LookupKind::Ordinary),
            None => self.lookup_name(name, LookupKind::Ordinary),
        };
        let ambiguous = self.is_ambiguous_lookup(&found);
        if ambiguous && !self.diagnose_member_ambiguity(&found, DeclName::ident(name), loc) {
            if let Some(q) = qualifier
                && self.records_namespace_lookup(q, loc)
            {
                // A recovered type's normal re-walk filters out non-types,
                // which can hide the candidates that caused this ambiguity.
                self.lmarks.suspend(true);
                self.lookup_qualified_written(q, DeclName::ident(name), LookupKind::Ordinary, loc);
                self.lmarks.suspend(false);
            }
            self.diagnose_ambiguous_reference(
                DeclName::ident(name),
                &found.decls,
                qualifier.is_none(),
                loc,
            );
        }
        Some((found, ambiguous))
    }

    /// The first of the injected-class-names of specializations of one
    /// class template that an ambiguous unqualified lookup of `name` finds
    /// in several base classes ([temp.local]/4); `None` for any other
    /// result.
    pub fn ambiguous_injected_class(&self, name: Symbol) -> Option<DeclId> {
        self.ambiguous_injected_class_in(name, None)
    }

    /// [`Sema::ambiguous_injected_class`] for `name` looked up in the
    /// class `qualifier` names (`D::B`), or unqualified.
    pub fn ambiguous_injected_class_in(
        &self,
        name: Symbol,
        qualifier: Option<DeclId>,
    ) -> Option<DeclId> {
        let found = match qualifier.map(|q| self.type_name_qualifier(q)) {
            Some(q) if self.kind_of(q) == DeclKind::CXXRecord && !self.is_dependent_ctx(q) => {
                self.lookup_qualified(q, name, LookupKind::Ordinary)
            }
            Some(_) => return None,
            None => self.lookup_name(name, LookupKind::Ordinary),
        };
        if found.decls.len() < 2 {
            return None;
        }
        let mut tmpls = found.decls.iter().map(|&d| {
            (self.kind_of(d) == DeclKind::CXXRecord
                && self.ast.decls.get(d).name() == DeclName::ident(name))
            .then(|| self.injected_template_of(d))
            .flatten()
            .map(|t| self.ast.first(t))
        });
        let first = tmpls.next().flatten();
        (first.is_some() && tmpls.all(|t| t == first)).then(|| found.decls[0])
    }

    /// [`Sema::diagnose_ambiguous_name`] for an unqualified `name` followed
    /// by `<` as a template-name: a lookup that finds only
    /// injected-class-names of specializations of one class template (in
    /// several base classes) names that template and is not ambiguous
    /// ([temp.local]/4).
    pub fn diagnose_ambiguous_template_name(&mut self, name: Symbol, loc: Loc) -> bool {
        self.ambiguous_injected_class(name).is_none()
            && self.diagnose_ambiguous_name(name, None, loc)
    }

    /// An ambiguous lookup `decls` of `_` ([basic.scope.scope]/5, P2169)
    /// that clang words as a placeholder ambiguity: the first declaration
    /// (in source order) is a placeholder by clang's `isPlaceholderVar`.
    pub(crate) fn placeholder_ambiguity(&self, decls: &[DeclId]) -> bool {
        decls.len() > 1
            && decls
                .iter()
                .min_by_key(|&&d| self.ast.decls.get(d).loc())
                .is_some_and(|&d| self.clang_placeholder(d))
    }

    /// Whether clang's `isPlaceholderVar` holds for `d`, a declaration of
    /// `_`: a name-independent declaration, and also every non-static
    /// data member and a member of an anonymous union of automatic
    /// storage duration, which [basic.scope.scope]/5 does not make
    /// name-independent (a member of an anonymous union) but clang counts.
    fn clang_placeholder(&self, d: DeclId) -> bool {
        let n = self.ast.decls.get(d);
        match n.kind() {
            _ if n.misc().name_independent() => true,
            DeclKind::Field => true,
            DeclKind::IndirectField => {
                let chain = self.ast.indirect_field_chain(d);
                self.ast.lists.iter::<DeclId>(chain).next().is_some_and(|o| {
                    self.ast.decls.get(o).kind() == DeclKind::Field || self.has_automatic_storage(o)
                })
            }
            _ => false,
        }
    }

    /// clang's `err_reference_to_placeholder_ambiguous` for `decls` at
    /// `loc`, with a "placeholder declared here" note each, in source
    /// order when `ascending` (member access) else latest first.
    pub(crate) fn diagnose_placeholder_ambiguity(
        &self,
        name: String,
        decls: &[DeclId],
        ascending: bool,
        loc: Loc,
    ) {
        let mut locs: Vec<Loc> = decls.iter().map(|&d| self.ast.decls.get(d).loc()).collect();
        locs.sort_unstable();
        if !ascending {
            locs.reverse();
        }
        let mut msg = self.diag(DiagId::sema_placeholder_ambiguous, loc).arg(name);
        for l in locs {
            msg = msg.with_note(self.diag(DiagId::note_placeholder_declared, l));
        }
        self.emit(msg);
    }

    /// A qualified redeclaration must identify a target in the namespace or
    /// its inline namespace set ([basic.scope.scope]/7, [class.pre]/3,
    /// [dcl.enum]/4). `template` narrows lookup to class or variable
    /// templates. Otherwise this is tag lookup.
    pub(crate) fn diagnose_ambiguous_namespace_redecl(
        &self,
        qualifier: DeclId,
        name: Symbol,
        template: Option<DeclKind>,
        loc: Loc,
    ) -> bool {
        let Some(found) = self.ambiguous_namespace_redecl(qualifier, name, template) else {
            return false;
        };
        self.diagnose_ambiguous_reference(DeclName::ident(name), &found, false, loc);
        true
    }

    fn ambiguous_namespace_redecl(
        &self,
        qualifier: DeclId,
        name: Symbol,
        template: Option<DeclKind>,
    ) -> Option<Vec<DeclId>> {
        if !matches!(self.kind_of(qualifier), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return None;
        }
        let lookup = if template.is_some() { LookupKind::All } else { LookupKind::Tag };
        let mut found = self.lookup_in(qualifier, name, lookup).decls;
        found
            .retain(|&d| !self.is_invalid_decl(d) && template.is_none_or(|k| self.kind_of(d) == k));
        self.ast.is_ambiguous_ordinary_lookup(&found).then_some(found)
    }

    /// clang's `err_ambiguous_reference` for distinct entities `decls`
    /// found by one lookup of `name` ([namespace.udir]/6), with a note
    /// per candidate in clang's order.
    pub(crate) fn diagnose_ambiguous_reference(
        &self,
        name: DeclName,
        decls: &[DeclId],
        unqualified: bool,
        loc: Loc,
    ) {
        let text = self.decl_name_str(name);
        if self.placeholder_ambiguity(decls) {
            // [basic.scope.scope]/5 (P2169), latest first (clang).
            self.diagnose_placeholder_ambiguity(text, decls, false, loc);
            return;
        }
        let mut msg = self.diag(DiagId::sema_ambiguous_reference, loc).arg(text);
        // The ambiguous name as written (spec/diag.md §10.6).
        msg = self.about_name(msg, kiln_diag::SubjectRole::Name, loc, None, name);
        for c in self.ambiguity_order(decls, unqualified) {
            let n = self
                .diag(DiagId::note_ambiguous_candidate, self.conflict_loc(c))
                .arg(self.qualified_decl_name(c));
            msg = msg.with_note(n);
        }
        self.emit(msg);
    }

    /// The context a nested-name-specifier component `name::` names
    /// ([basic.lookup.qual]), diagnosing failure.
    pub fn act_on_nested_name(
        &mut self,
        prefix: Option<DeclId>,
        name: Symbol,
        loc: Loc,
    ) -> Option<DeclId> {
        self.act_on_nested_name_spelled(prefix, name, loc).map(|r| r.0)
    }

    /// [`Sema::act_on_nested_name`], also returning the declaration the
    /// name found (a namespace alias or typedef as written), for building
    /// the nested-name-specifier ([`Sema::nns_component`]).
    pub fn act_on_nested_name_spelled(
        &mut self,
        prefix: Option<DeclId>,
        name: Symbol,
        loc: Loc,
    ) -> Option<(DeclId, DeclId)> {
        self.act_on_nested_name_written(prefix.map(|q| (q, None)), name, loc, true)
    }

    /// [`Sema::act_on_nested_name_spelled`] after a prefix given with its
    /// specifier as written, if known (for the diagnostics that print it).
    /// `require_complete` is false when `::` is followed by `*` (a
    /// pointer-to-member declarator; [dcl.mptr]/1, [temp.inst]/2, WP-3931).
    pub(crate) fn act_on_nested_name_written(
        &mut self,
        prefix: Option<(DeclId, Option<kiln_ast::ids::NnsId>)>,
        name: Symbol,
        loc: Loc,
        require_complete: bool,
    ) -> Option<(DeclId, DeclId)> {
        let found = match prefix {
            Some((q, _)) => self.lookup_qualified(q, name, LookupKind::Nested),
            None => self.lookup_name(name, LookupKind::Nested),
        };
        let resolved =
            self.nested_name_from_found_written(prefix, name, &found, loc, require_complete);
        // A typedef or type found through a using-declaration (`found` holds the
        // shadow beside the target, clang's `FoundDecl`).
        let found_shadow = resolved.and_then(|(_, d)| {
            found.decls.iter().zip(&found.found).find_map(|(&x, &f)| {
                (self.ast.first(x) == self.ast.first(d)
                    && f != x
                    && self.kind_of(f) == DeclKind::UsingShadow)
                    .then_some(f)
            })
        });
        self.nns_shadowed_typedef = resolved.map(|(_, d)| d).filter(|_| found_shadow.is_some());
        self.written_walk_prov.nns_found_shadow = found_shadow;
        if prefix.is_none()
            && let Some((_, d)) = resolved
            && matches!(self.kind_of(d), DeclKind::Namespace | DeclKind::NamespaceAlias)
        {
            self.remember_written_namespace_walk(name, LookupKind::Nested, loc, Some(&found));
        }
        resolved
    }

    /// [`Sema::act_on_nested_name_spelled`] once lookup of `name` (after
    /// `prefix`) found `found`.
    pub(crate) fn nested_name_from_found(
        &mut self,
        prefix: Option<DeclId>,
        name: Symbol,
        found: &crate::lookup::Found,
        loc: Loc,
    ) -> Option<(DeclId, DeclId)> {
        self.nested_name_from_found_inner(
            prefix.map(|q| (q, None)),
            name,
            found,
            prefix.is_none(),
            loc,
            true,
        )
    }

    /// [`Sema::nested_name_from_found`] for the first component of a member
    /// access's qualifier found by class member lookup in the object's class:
    /// ambiguity notes use qualified declaration order.
    pub(crate) fn nested_name_from_member_found(
        &mut self,
        name: Symbol,
        found: &crate::lookup::Found,
        loc: Loc,
    ) -> Option<(DeclId, DeclId)> {
        self.nested_name_from_found_inner(None, name, found, false, loc, true)
    }

    /// Reports an ambiguous nested-name-specifier lookup: `In` found in
    /// two bases names no class ([class.member.lookup]/6), `N::` whose
    /// lookup finds two namespaces or types of namespace scope (`::N` and
    /// `::I::N` with `I` inline, or two using-directives';
    /// [basic.lookup.general]/1, [namespace.def.general]/7, WP-3856), and
    /// ambiguous dependent `using typename` members of the same class
    /// ([namespace.udecl], [class.member.lookup]), as clang's
    /// `BuildCXXNestedNameSpecifier` does.
    fn diagnose_nested_name_ambiguity(
        &mut self,
        found: &crate::lookup::Found,
        name: Symbol,
        unqualified: bool,
        loc: Loc,
    ) -> bool {
        if self.diagnose_member_ambiguity(found, DeclName::ident(name), loc) {
            return true;
        }
        if !self.is_ambiguous_nested_lookup(found) {
            return false;
        }
        self.diagnose_ambiguous_reference(DeclName::ident(name), &found.decls, unqualified, loc);
        true
    }

    pub(crate) fn is_ambiguous_nested_lookup(&self, found: &crate::lookup::Found) -> bool {
        if found.decls.len() < 2 || found.ambiguity.is_some() {
            return false;
        }
        if self.is_ambiguous_namespace_scope_lookup(found) {
            return true;
        }
        let all_ns = found.decls.iter().all(|&x| {
            let d = self.ast.strip_shadow(x);
            self.ast.decls.get(d).ctx().is_some_and(|c| {
                matches!(
                    self.kind_of(self.ast.redecl_context(c)),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                )
            })
        });
        !all_ns && self.ast.is_ambiguous_ordinary_lookup(&found.decls)
    }

    /// [`Sema::nested_name_from_found`] after a prefix given with its
    /// specifier as written, if known.
    fn nested_name_from_found_written(
        &mut self,
        written: Option<(DeclId, Option<kiln_ast::ids::NnsId>)>,
        name: Symbol,
        found: &crate::lookup::Found,
        loc: Loc,
        require_complete: bool,
    ) -> Option<(DeclId, DeclId)> {
        self.nested_name_from_found_inner(
            written,
            name,
            found,
            written.is_none(),
            loc,
            require_complete,
        )
    }

    fn nested_name_from_found_inner(
        &mut self,
        written: Option<(DeclId, Option<kiln_ast::ids::NnsId>)>,
        name: Symbol,
        found: &crate::lookup::Found,
        unqualified: bool,
        loc: Loc,
        require_complete: bool,
    ) -> Option<(DeclId, DeclId)> {
        let prefix = written.map(|w| w.0);
        if self.diagnose_nested_name_ambiguity(found, name, unqualified, loc) {
            return None;
        }
        let Some(&d) = found.decls.first() else {
            // [basic.lookup.qual]/1 ignores names that are not types,
            // templates or namespaces; one that ordinary lookup finds is
            // "not a class, namespace, or enumeration" (clang's
            // `BuildCXXNestedNameSpecifier` second lookup).
            let ordinary = match prefix {
                Some(q) => self.lookup_qualified(q, name, LookupKind::Ordinary),
                None => self.lookup_name(name, LookupKind::Ordinary),
            };
            if !ordinary.decls.is_empty() {
                if self.ast.written_refs.subst_keys_on() && self.in_failed_attempt_scope() {
                    let f = ordinary.found.first().or(ordinary.decls.first()).copied();
                    self.key_scopes.last_failed_nns_found = f;
                }
                self.not_a_nested_name(name, &ordinary.decls, loc);
                return None;
            }
            let msg = match prefix {
                Some(q) => self
                    .diag(DiagId::sema_no_member, loc)
                    .arg(sym_str(self, name))
                    .arg(self.qualifier_desc(q)),
                None => self.diag(DiagId::sema_undeclared_var_use, loc).arg(sym_str(self, name)),
            };
            self.emit(msg);
            return None;
        };
        // A typedef naming the current instantiation (boost's
        // `typedef basic_pointerbuf<charT, BufferT> this_type;` and then
        // `typename this_type::pos_type`) nests as the class itself
        // ([temp.dep.type]/1), as `X<P...>::` does.
        let typedef_ci = if matches!(self.kind_of(d), DeclKind::Typedef | DeclKind::TypeAlias) {
            self.typedef_current_instantiation(d)
        } else {
            None
        };
        let ctx = match self.ast.decls.get(d).kind() {
            DeclKind::Namespace => Some(self.ast.first(d)),
            DeclKind::NamespaceAlias => Some(self.ast.resolve_alias(d)),
            DeclKind::Typedef | DeclKind::TypeAlias if typedef_ci.is_some() => {
                self.mark_type_referenced(d);
                typedef_ci
            }
            // A class named only as a qualifier is not marked referenced
            // (clang's `isReferenced`).
            DeclKind::CXXRecord | DeclKind::Enum => {
                // [expr.prim.id.qual]/1, [temp.inst]/3: a member class of
                // a class template specialization named before `::` is
                // instantiated (`O<int>::M::N`).
                if require_complete
                    && self.ast.definition(d).is_none()
                    && self.ast.instantiated_from(d).is_some()
                {
                    let poi = self.nns_poi(loc);
                    let _ = self.instantiate_class(d, poi, true);
                } else if require_complete && self.eval_replay.is_some() {
                    let poi = self.nns_poi_peek(loc);
                    self.sess_reach_class_decl(d, poi);
                }
                Some(self.ast.definition(d).unwrap_or(d))
            }
            // A dependent `using typename B<T>::x;` member nests like a
            // template parameter (`x::value`, WP-179).
            DeclKind::TemplateTypeParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::UnresolvedUsingTypename => Some(d),
            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate => {
                let what = if self.kind_of(d) == DeclKind::ClassTemplate {
                    "class template"
                } else {
                    "alias template"
                };
                // Printed with the specifier as written (`'::N::Y'`; the
                // prefix's qualified name when that is not known), with
                // the "template is declared here" note ([temp.names]/1;
                // clang's `diagnoseMissingTemplateArguments`).
                let q = match written {
                    Some((_, Some(n))) => self.nns_str(n),
                    Some((q, None)) if self.kind_of(q) != DeclKind::TranslationUnit => {
                        format!("{}::", self.qualified_decl_name(q))
                    }
                    _ => String::new(),
                };
                let note = self.diag(DiagId::note_template_decl_here, self.conflict_loc(d));
                let msg = self
                    .diag(DiagId::sema_template_requires_args, loc)
                    .arg(what)
                    .arg(format!("'{q}{}'", sym_str(self, name)))
                    .with_note(note);
                self.emit(msg);
                None
            }
            DeclKind::Typedef | DeclKind::TypeAlias if self.is_dependent_ctx(d) => Some(d),
            DeclKind::Typedef | DeclKind::TypeAlias => {
                self.nested_name_typedef_ctx(d, loc, require_complete)
            }
            _ => {
                self.not_a_nested_name(name, &found.decls, loc);
                None
            }
        };
        // [class.access]/4: a class member named before `::` is
        // access-checked like any other name.
        if ctx.is_some() {
            self.check_found_access(found, loc);
        } else if self.ast.written_refs.subst_keys_on() && self.in_failed_attempt_scope() {
            self.key_scopes.last_failed_nns_found = found.found.first().copied().or(Some(d));
        }
        ctx.map(|c| (c, d))
    }

    /// The class or enumeration context named by non-dependent typedef/alias
    /// `d` in a nested-name-specifier component (`A::`).
    fn nested_name_typedef_ctx(
        &mut self,
        d: DeclId,
        loc: Loc,
        require_complete: bool,
    ) -> Option<DeclId> {
        self.mark_type_referenced(d);
        let ty = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
        // [temp.inst]/2: a specialization named through an alias is
        // instantiated like one named by its template-id, except when `::`
        // precedes `*` (a pointer-to-member declarator; WP-3931).
        if require_complete
            && (self.undefined_spec_at(ty, self.nns_poi_peek(loc)).is_some()
                || self.undefined_member_enum(ty).is_some())
            && !self.require_complete_nns(ty, loc)
        {
            return None;
        }
        let r = self.ast.types.as_record(ty).or_else(|| self.ast.types.as_enum(ty));
        if r.is_none() {
            let msg = self.diag(DiagId::sema_expected_class_or_namespace, loc).arg(self.ty_arg(ty));
            self.emit(msg);
        }
        r.map(|r| self.ast.definition(r).unwrap_or(r))
    }

    /// The class of the current instantiation that typedef `d` names
    /// (`X<P...>` for the class template `X` being defined), if any.
    pub(crate) fn typedef_current_instantiation(&self, d: DeclId) -> Option<DeclId> {
        let ty = self.ast.decls.get(d).ty()?;
        if !self.is_dependent_type(ty) {
            return None;
        }
        let canon = self.ast.types.canonical(ty);
        let TypeView::TemplateSpecialization { name, .. } = self.ast.types.view(canon.ty()) else {
            return None;
        };
        let tmpl = self.ast.types.template_decl(name)?;
        self.current_instantiation(tmpl, canon)
    }

    /// `'x' is not a class, namespace, or enumeration` for a
    /// nested-name-specifier component `x::` that names something else,
    /// with clang's `declared here` note when lookup found one declaration
    /// that is not a function template (clang's `LookupResult` treats a
    /// function template, like several functions, as an overload set).
    fn not_a_nested_name(&mut self, name: Symbol, decls: &[DeclId], loc: Loc) {
        let mut msg = self
            .diag(DiagId::sema_expected_class_or_namespace, loc)
            .arg(format!("'{}'", sym_str(self, name)));
        if let [d] = decls
            && self.kind_of(*d) != DeclKind::FunctionTemplate
        {
            msg = msg.with_note(
                self.diag(DiagId::note_entity_declared_at, self.ast.decls.get(*d).loc())
                    .arg(format!("'{}'", sym_str(self, name))),
            );
        }
        self.emit(msg);
    }

    /// Class `q` printed as its injected-class-name type when it is a
    /// class template's pattern or a partial specialization (see
    /// [`Sema::qualifier_desc`]); `None` for any other class.
    fn current_instantiation_desc(&self, q: DeclId) -> Option<String> {
        let first = self.ast.first(q);
        // clang 22 prints the injected-class-name fully scoped (`'N::V<T>'`,
        // `'H::O<U>'`), a partial specialization with its arguments as
        // written (`'N::V<T *>'`).
        let c22 = self.clang_compat >= 22;
        let name = |s: &Self| {
            if c22 {
                let mut n = String::new();
                kiln_ast::types::TypeNames::write_decl_name(
                    &crate::names::sema_names(s),
                    q,
                    true,
                    &mut n,
                );
                n
            } else {
                s.decl_name(q)
            }
        };
        if let Some((_, info)) = self.ast.partial_spec_info(first) {
            let mut s = name(self);
            let names = crate::names::sema_names(self);
            let args = if c22 { info.args } else { self.ast.types.canonical_args(info.args) };
            kiln_ast::types::write_arg_list(&self.ast.types, &names, args, &mut s);
            return Some(s);
        }
        let t = self.ast.described_template(first)?;
        let params: Vec<String> = self
            .template_params(t)
            .iter()
            .map(|&p| {
                let mut n = self.decl_name(p);
                if self.ast.template_parm(p).is_some_and(|x| x.pack) {
                    n.push_str("...");
                }
                n
            })
            .collect();
        Some(format!("{}<{}>", name(self), params.join(", ")))
    }

    /// How a qualifier context is named in "no member named 'x' in ...".
    pub fn qualifier_desc(&self, q: DeclId) -> String {
        match self.ast.decls.get(q).kind() {
            DeclKind::Namespace => format!("namespace '{}'", self.qualified_decl_name(q)),
            DeclKind::TranslationUnit => "the global namespace".to_owned(),
            // A class template's pattern or a partial specialization is
            // printed as its injected-class-name type (clang's
            // `getTypeDeclType`, an `InjectedClassNameType`): unqualified,
            // the pattern with its parameters (`'V<T>'`, a pack `'P<T...>'`),
            // a partial specialization with its canonical arguments
            // (`'V<type-parameter-0-0 *>'`) ([temp.dep.type]/1).
            DeclKind::CXXRecord if self.current_instantiation_desc(q).is_some() => {
                format!("'{}'", self.current_instantiation_desc(q).unwrap_or_default())
            }
            // An explicit specialization prints its arguments as written.
            DeclKind::CXXRecord
                if let Some(s) = crate::names::sema_names(self).explicit_spec_context(q) =>
            {
                format!("'{s}'")
            }
            // clang prints the context's qualified name (the canonical
            // type: `'N::B'`, not `'B' (aka 'N::B')`).
            _ => {
                let t = self.tag_type(q);
                format!("'{}'", self.ty_canonical_str(t))
            }
        }
    }

    // -- attributes ----------------------------------------------------------------

    /// One attribute ([dcl.attr]); `scope` is `gnu` for `gnu::x`, and
    /// `GNU` syntax is `__attribute__((x))`. Returns `None` for ignored
    /// attributes. Encoding of arguments: spec/abi.md §9 Q1, spec/sema.md
    /// §4.5.
    pub fn act_on_attribute(
        &mut self,
        syntax: AttrSyntax,
        scope: Option<Symbol>,
        name: Symbol,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let raw = sym_str(self, name);
        if scope.is_some() || raw.starts_with("__") {
            self.attr_spellings.insert(loc, (scope, name));
        }
        let Some(a) = self.attribute_node(syntax, scope, name, args, loc) else {
            return self.dropped_attr(syntax, name, loc);
        };
        if scope.is_some_and(|s| norm_attr_scope(&sym_str(self, s)) == "gnu") {
            self.ast.attrs.set_flags(a, AttrNode::GNU_SCOPED);
        }
        Some(a)
    }

    /// Starts holding the "unknown attribute ignored" warnings of an
    /// attribute-specifier-seq (WP-1854): clang issues them when the
    /// declaration's attributes are processed, so after the syntax errors
    /// later in the list. False when one is already being held (a nested
    /// specifier); the parser passes the result to
    /// [`Sema::release_unknown_attrs`] at the end of the sequence.
    pub fn hold_unknown_attrs(&mut self) -> bool {
        if self.unknown_attr_held.is_some() {
            return false;
        }
        self.unknown_attr_held = Some(Vec::new());
        true
    }

    /// Emits the warnings [`Sema::hold_unknown_attrs`] held when `started`.
    pub fn release_unknown_attrs(&mut self, started: bool) {
        if !started {
            return;
        }
        if let Some(held) = self.unknown_attr_held.take() {
            self.release(held.into_iter().map(|h| h.diag).collect::<Vec<_>>(), Vec::new());
        }
    }

    /// The warnings [`Sema::hold_unknown_attrs`] held when `started`, for
    /// [`DeclSpec::held_attr_diags`], instead of emitting them.
    pub fn take_held_attr_diags(&mut self, started: bool) -> Vec<crate::declspec::HeldAttrDiag> {
        if !started {
            return Vec::new();
        }
        self.unknown_attr_held.take().unwrap_or_default()
    }

    /// The offset before a nested sequence's attribute diagnostics.
    pub fn held_attr_diag_mark(&self) -> usize {
        self.unknown_attr_held.as_ref().map_or(0, Vec::len)
    }

    /// Discard a rejected sequence's held diagnostics, keeping any earlier
    /// ones from the outer sequence. Returns whether any were discarded.
    pub fn discard_held_attr_diags_from(&mut self, mark: usize) -> bool {
        let Some(held) = &mut self.unknown_attr_held else { return false };
        let discarded = held.len() > mark;
        held.truncate(mark);
        discarded
    }

    /// Emits diagnostic `d` of the attribute at `loc` shown as `shown`
    /// (quoted), or holds it while [`Sema::hold_unknown_attrs`] does.
    pub(crate) fn emit_attr_diag(&mut self, d: kiln_diag::Diag, loc: Loc, shown: String) {
        match &mut self.unknown_attr_held {
            Some(held) => held.push(crate::declspec::HeldAttrDiag { diag: d, loc, shown }),
            None => self.emit(d),
        }
    }

    /// Emits held attribute diagnostics (WP-1882).
    pub fn release_held_attr_diags(&self, held: Vec<crate::declspec::HeldAttrDiag>) {
        for h in held {
            self.emit(h.diag);
        }
    }

    /// True when clang does not know attribute `scope::name` written with
    /// `syntax` (WP-1836): clang `hasAttribute` is 0 for a `[[...]]`
    /// attribute, whose argument clause the parser then skips as balanced
    /// tokens (`ParseCXX11AttributeArgs`), and `ParsedAttr::UnknownAttribute`
    /// for an `__attribute__` one, whose arguments are parsed as clang's
    /// unknown attributes' (`ParseAttributeArgsCommon`). The same triage
    /// as [`Sema::act_on_attribute`], which then warns `unknown attribute
    /// 'x' ignored` (spec/sema.md §4.5).
    pub fn attribute_is_unknown(
        &self,
        syntax: AttrSyntax,
        scope: Option<Symbol>,
        name: Symbol,
    ) -> bool {
        let raw = sym_str(self, name);
        let scope_s = scope.map(|s| norm_attr_scope(&sym_str(self, s)).to_owned());
        let n = if kiln_ast::attr::attr_name_normalizes(syntax, scope_s.as_deref()) {
            kiln_ast::attr::normalize_attr_name(&raw).to_owned()
        } else {
            raw
        };
        let gnu = syntax == AttrSyntax::Gnu || scope_s.as_deref() == Some("gnu");
        if crate::class_b_attrs::is_c_only(&n, syntax, scope_s.as_deref()) || gnu && n == "format" {
            return false;
        }
        self.attr_support(syntax, scope_s.as_deref(), &n) == crate::attr_triage::Support::Unknown
    }

    /// True when clang's parser does not know `__attribute__((name))`
    /// (`ParsedAttr::UnknownAttribute`, WP-1853): its arguments are then
    /// parsed as clang's unknown attributes' (`ParseAttributeArgsCommon`,
    /// a lone identifier kept as an identifier). Unlike
    /// [`Sema::attribute_is_unknown`] this does not depend on the target:
    /// clang's parser knows an attribute of any target, so the name must
    /// be unknown to kiln on both of its targets and not one of
    /// [`crate::attr_triage::OTHER_TARGET_GNU`]; it depends on the clang
    /// release (`gcc_struct` is new in clang 22).
    pub fn gnu_attribute_is_unknown_to_parser(&self, name: Symbol) -> bool {
        let raw = sym_str(self, name);
        let n = kiln_ast::attr::normalize_attr_name(&raw);
        if crate::class_b_attrs::is_c_only(n, AttrSyntax::Gnu, None) || n == "format" {
            return false;
        }
        let compat = self.clang_compat;
        if crate::attr_triage::OTHER_TARGET_GNU
            .iter()
            .any(|&(o, from, until)| o == n && (from..until).contains(&compat))
        {
            return false;
        }
        [false, true].into_iter().all(|x86| {
            crate::attr_triage::attribute_support(
                n,
                AttrSyntax::Gnu,
                None,
                compat,
                self.std >= kiln_lex::Std::Cxx26,
                x86,
            ) == crate::attr_triage::Support::Unknown
        })
    }

    /// [`crate::attr_triage::attribute_support`] for normalized `scope`
    /// and `n` under this unit's language, release and target. In C, a
    /// clang attribute spelled only `CXX11<"clang", ...>` (no C23
    /// spelling: `[[clang::warn_unused_result]]`) is unknown.
    fn attr_support(
        &self,
        syntax: AttrSyntax,
        scope: Option<&str>,
        n: &str,
    ) -> crate::attr_triage::Support {
        if self.is_c()
            && syntax == AttrSyntax::Cxx11
            && scope == Some("clang")
            && crate::attr_triage::CXX_ONLY_CLANG_SCOPED.contains(&n)
        {
            return crate::attr_triage::Support::Unknown;
        }
        crate::attr_triage::attribute_support(
            n,
            syntax,
            scope,
            self.clang_compat,
            self.std >= kiln_lex::Std::Cxx26,
            self.abi.triple.arch == kiln_abi::target::Arch::X86_64,
        )
    }

    /// [`Sema::act_on_attribute`] without the scope flag.
    #[allow(clippy::too_many_lines)]
    fn attribute_node(
        &mut self,
        syntax: AttrSyntax,
        scope: Option<Symbol>,
        name: Symbol,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let raw = sym_str(self, name);
        let scope_s = scope.map(|s| norm_attr_scope(&sym_str(self, s)).to_owned());
        // clang `normalizeAttrName` (WP-678): `__x__` is `x` for a GNU,
        // unscoped, `gnu::` or `clang::` attribute.
        let n = if kiln_ast::attr::attr_name_normalizes(syntax, scope_s.as_deref()) {
            kiln_ast::attr::normalize_attr_name(&raw).to_owned()
        } else {
            raw.clone()
        };
        let shown = self.attr_shown_parts(syntax, scope, name);
        let gnu = syntax == AttrSyntax::Gnu || scope_s.as_deref() == Some("gnu");
        let x86 = self.abi.triple.arch == kiln_abi::target::Arch::X86_64;
        // WP-813: clang's class B attributes (`class_b_attrs.rs`).
        if crate::class_b_attrs::is_c_only(&n, syntax, scope_s.as_deref()) {
            let msg = self.diag(DiagId::parse_attribute_ignored, loc).arg(shown);
            self.emit(msg);
            return None;
        }
        if let Some((kind, preset)) =
            crate::class_b_attrs::kind_of(&n, syntax, scope_s.as_deref(), x86, self.clang_compat)
        {
            let arg_name =
                if syntax == AttrSyntax::Cxx11 && scope.is_some() && self.clang_compat >= 22 {
                    shown.clone()
                } else {
                    n.clone()
                };
            return self.class_b_attribute(kind, preset, syntax, &arg_name, &shown, args, loc);
        }
        // WP-810: clang `Clang<"__clang_arm_builtin_alias">` (no `__`
        // affixes are removed: `clang_arm_builtin_alias` is unknown) and
        // `BuiltinAlias` (`GNU<"clang_builtin_alias">`,
        // `CXX11<"clang", "builtin_alias">`).
        let alias = match (n.as_str(), scope_s.as_deref()) {
            ("__clang_arm_builtin_alias", None) if syntax == AttrSyntax::Gnu => Some(true),
            ("__clang_arm_builtin_alias", Some("clang")) => Some(true),
            ("clang_builtin_alias", None) if syntax == AttrSyntax::Gnu => Some(false),
            ("builtin_alias", Some("clang")) => Some(false),
            _ => None,
        };
        if let Some(arm) = alias {
            return self.builtin_alias_attribute(arm, syntax, &shown, args, loc);
        }
        if let Some(r) = self.fmv_attribute(&n, scope_s.as_deref(), syntax, args, loc) {
            return r;
        }
        // The triage (spec/sema.md §4.5, WP-805): an implemented
        // spelling, a clang attribute kiln ignores (class B/C: no
        // diagnostic, nothing attached), one it rejects (class A), or one
        // clang does not know either.
        let support = self.attr_support(syntax, scope_s.as_deref(), &n);
        let kind = match support {
            crate::attr_triage::Support::Implemented(k) => k,
            crate::attr_triage::Support::Ignored(_) => {
                // Kept only for `__builtin_has_attribute`, which answers
                // what GCC answers for an attribute kiln accepts silently
                // (WP-1675); its subject is checked in `check_decl_attr`.
                let kind = match n.as_str() {
                    "nonstring" => AttrKind::NONSTRING,
                    "nocommon" => AttrKind::NOCOMMON,
                    // Class C: kept until its subject is known, to give
                    // clang's subject diagnostics (WP-4307).
                    _ => {
                        let sp = crate::attr_triage::spelling_of(syntax, scope_s.as_deref());
                        let row = crate::attr_subjects::row_of(&n, sp, self.clang_compat, x86)
                            .filter(|_| {
                                !self.is_c() || crate::attr_args::retains_index_operands(&n)
                            })?;
                        let a = u32::try_from(row + 1).ok()?;
                        let b = self.retain_triaged_index_operands(&n, args);
                        let node =
                            AttrNode { kind: AttrKind::TRIAGED, syntax, flags: 0, loc, a, b };
                        return Some(self.ast.attrs.push(node));
                    }
                };
                if !args.is_empty() {
                    return None;
                }
                let node = AttrNode { kind, syntax, flags: 0, loc, a: 0, b: 0 };
                return Some(self.ast.attrs.push(node));
            }
            // Class A: clang's own error where the attribute cannot apply
            // to any unit kiln compiles (kiln has no `-fenable-matrix`, and
            // neither target has the RISC-V vector extension; WP-1745).
            crate::attr_triage::Support::Unsupported(id) => {
                self.error(id, loc);
                return None;
            }
            crate::attr_triage::Support::Unknown => {
                let id = if gnu && n == "format" {
                    DiagId::parse_attribute_ignored
                } else {
                    DiagId::parse_unknown_attribute
                };
                let quoted = format!("'{shown}'");
                let msg = self.diag(id, loc).arg(shown);
                self.emit_attr_diag(msg, loc, quoted);
                return None;
            }
        };
        if kind == AttrKind::ADDRESS_SPACE {
            return self.address_space_attribute(&n, syntax, &shown, args, loc);
        }
        // The calling conventions, function type attributes (WP-808).
        if kind.is_fn_type_attr() {
            return self.cc_attribute(syntax, scope_s.as_deref(), &n, args, loc).flatten();
        }
        if let std::ops::ControlFlow::Break(r) =
            self.attribute_with_args(kind, syntax, &raw, args, loc)
        {
            return r;
        }
        if kind == AttrKind::ABI_TAG {
            return self.abi_tag_attribute(syntax, &n, args, loc);
        }
        if kind == AttrKind::NO_BUILTIN {
            // clang 22 names `[[clang::no_builtin]]` with its scope.
            let scoped = syntax == AttrSyntax::Cxx11 && scope.is_some() && self.clang_compat >= 22;
            return self.no_builtin_attribute(syntax, scoped, args, loc);
        }
        if kind == AttrKind::DIAGNOSE_IF {
            return self.diagnose_if_attribute(syntax, args, loc);
        }
        if kind == AttrKind::TARGET {
            return self.target_attribute(syntax, &n, args, loc);
        }
        if matches!(kind, AttrKind::WEAKREF | AttrKind::ALIAS | AttrKind::IFUNC | AttrKind::SECTION)
        {
            return self.weakref_alias_attribute(kind, syntax, &n, args, loc);
        }
        if kind == AttrKind::MIN_VECTOR_WIDTH {
            return self.min_vector_width_attribute(syntax, args, loc);
        }
        if kind == AttrKind::PASS_OBJECT_SIZE {
            return self.pass_object_size_attribute(syntax, &n, args, loc);
        }
        if kind == AttrKind::ENABLE_IF {
            return self.enable_if_attribute(syntax, args, loc);
        }
        if kind == AttrKind::ENUM_EXTENSIBILITY {
            return self.enum_extensibility_attribute(syntax, args, loc);
        }
        if kind == AttrKind::TLS_MODEL {
            return self.tls_model_attribute(syntax, &n, args, loc);
        }
        if kind == AttrKind::ERROR {
            return self.error_attribute(&n, syntax, &n, args, loc);
        }
        if kind == AttrKind::CODE_MODEL {
            return self.code_model_attribute(syntax, args, loc);
        }
        if kind == AttrKind::INIT_PRIORITY {
            return self.init_priority_attribute(syntax, &shown, args, loc);
        }
        if kind == AttrKind::VISIBILITY || kind == AttrKind::TYPE_VISIBILITY {
            return self.visibility_attribute(kind, syntax, &shown, args, loc);
        }
        // `preferred_name(typedef-name)`: the type in `b`, checked
        // against its class template in `check_decl_attrs`.
        if kind == AttrKind::PREFERRED_NAME {
            let [AttrArg::Type(t)] = args else {
                let msg = self
                    .diag(DiagId::parse_attribute_wrong_arg_count, loc)
                    .arg("preferred_name")
                    .arg("1");
                self.emit(msg);
                return None;
            };
            let node = AttrNode { kind, syntax, flags: 0, loc, a: 0, b: t.to_raw() };
            return Some(self.ast.attrs.push(node));
        }
        // WP-954: clang's `unavailable(message)` and `annotate("str", ...)`.
        if kind == AttrKind::UNAVAILABLE {
            return self.unavailable_attribute(syntax, &shown, args, loc);
        }
        if kind == AttrKind::AVAILABILITY {
            return self.availability_attribute(syntax, args, loc);
        }
        if kind == AttrKind::ANNOTATE {
            return self.annotate_attribute(syntax, &shown, args, loc);
        }
        // clang `handleDeprecatedAttr`: `deprecated(message, replacement)`
        // takes an optional second string, the replacement a fix-it
        // offers, but only in the GNU spelling (LLVM's `LLVM_DEPRECATED`);
        // `[[deprecated]]` and `__declspec` take at most a message (an
        // error that still applies the attribute with its message).
        let mut args = args;
        if kind == AttrKind::DEPRECATED && args.len() > 2 {
            let msg = self
                .diag(DiagId::sema_attribute_too_many_arguments, loc)
                .arg(format!("'{shown}'"))
                .arg("2");
            self.emit(msg);
            return None;
        }
        if kind == AttrKind::DEPRECATED && args.len() == 2 {
            let lit = |s: &Self, a: &AttrArg| match a {
                AttrArg::Expr(e) => s.string_lit_of(*e).is_some(),
                _ => false,
            };
            if syntax == AttrSyntax::Gnu && lit(self, &args[0]) && !lit(self, &args[1]) {
                let at = match args[1] {
                    AttrArg::Expr(e) => self.ast.exprs.get(e).loc(),
                    _ => loc,
                };
                let msg = self.diag(DiagId::parse_attribute_requires_string, at).arg(n.clone());
                self.emit(msg);
                return None;
            }
            if syntax != AttrSyntax::Gnu && lit(self, &args[0]) {
                let msg = self
                    .diag(DiagId::sema_attribute_too_many_arguments_one, loc)
                    .arg(format!("'{shown}'"));
                self.emit(msg);
            }
            args = &args[..1];
        }
        let takes = match kind {
            AttrKind::NODISCARD | AttrKind::DEPRECATED | AttrKind::ASSUME => 1,
            // clang's `AnyX86Interrupt` parses its own arguments and
            // ignores them (`HasCustomParsing`).
            AttrKind::X86_INTERRUPT => usize::MAX,
            AttrKind::ALIGNED => {
                usize::from(syntax != AttrSyntax::Keyword)
                    + usize::from(syntax == AttrSyntax::Keyword)
            }
            _ => 0,
        };
        // [dcl.attr.assume]/1: exactly one argument (clang's
        // `ActOnCXXAssumeAttr`).
        if args.len() > takes || (kind == AttrKind::ASSUME && args.is_empty()) {
            // clang 22 names a `[[scope::x]]` attribute with its scope.
            let name = if syntax == AttrSyntax::Cxx11 && scope.is_some() && self.clang_compat >= 22
            {
                shown.clone()
            } else {
                n.clone()
            };
            // clang `WarnUnusedResult` has an optional `Message`.
            if kind == AttrKind::NODISCARD {
                let msg = self
                    .diag(DiagId::sema_attribute_too_many_arguments_one, loc)
                    .arg(format!("'{name}'"));
                self.emit(msg);
                return None;
            }
            let quoted = format!("'{name}'");
            let msg = self
                .diag(DiagId::parse_attribute_wrong_arg_count, loc)
                .arg(name)
                .arg(if takes == 0 { "0" } else { "1" });
            // Held with the attribute-specifier-seq's other attribute
            // diagnostics: a free-standing tag declaration ignores the
            // attribute instead (WP-1882).
            self.emit_attr_diag(msg, loc, quoted);
            return None;
        }
        let (mut a, mut b) = (0u32, 0u32);
        match (kind, args.first()) {
            (AttrKind::ALIGNED, Some(AttrArg::Expr(e))) => {
                let e = self.check_alignment_expr(*e, loc, syntax)?;
                a = e.raw();
            }
            (AttrKind::ALIGNED, Some(AttrArg::Type(t))) => {
                match self.opaque_enum_alignas(*t, loc, syntax) {
                    Some(e) => a = e.raw(),
                    None => b = t.to_raw(),
                }
            }
            // The assumption as written; converted by
            // `act_on_attributed_stmt` once its statement is known.
            (AttrKind::ASSUME, Some(AttrArg::Expr(e))) => a = e.raw(),
            (AttrKind::NODISCARD | AttrKind::DEPRECATED, Some(AttrArg::Expr(e))) => {
                if self.string_lit_of(*e).is_none() {
                    let msg = self
                        .diag(DiagId::parse_attribute_requires_string, self.ast.exprs.get(*e).loc())
                        .arg(n);
                    self.emit(msg);
                    return None;
                }
                a = e.raw();
                // clang keeps the message of `[[nodiscard]]` only, and
                // since clang 22 of `[[clang::warn_unused_result]]`; the
                // GNU spellings check it and drop it (WP-1837).
                let standard = syntax == AttrSyntax::Cxx11 && scope.is_none();
                let clang = scope_s.as_deref() == Some("clang") && self.clang_compat >= 22;
                if kind == AttrKind::NODISCARD && !standard && !clang {
                    a = 0;
                }
            }
            // Its arguments are ignored, an identifier too (clang 19
            // parses one there, WP-1853).
            (AttrKind::X86_INTERRUPT, _) => {}
            (_, Some(AttrArg::Type(_) | AttrArg::Ident(..) | AttrArg::Availability(..))) => {
                self.error(DiagId::parse_expected_expression, loc);
                return None;
            }
            _ => {}
        }
        if kind == AttrKind::ALIGNED && args.is_empty() && syntax == AttrSyntax::Keyword {
            self.error(DiagId::parse_expected_expression, loc);
            return None;
        }
        if kind == AttrKind::SWIFT_PARAM_ABI {
            a = match n.as_str() {
                "swift_context" => ParamAbi::SwiftContext,
                "swift_async_context" => ParamAbi::SwiftAsyncContext,
                "swift_error_result" => ParamAbi::SwiftErrorResult,
                _ => ParamAbi::SwiftIndirectResult,
            } as u32;
        }
        let flags = if kind == AttrKind::FALLTHROUGH && scope.is_some() {
            AttrNode::FALLTHROUGH_SCOPED
        } else if kind == AttrKind::NODISCARD && scope_s.as_deref() == Some("clang") {
            AttrNode::CLANG_SCOPED
        } else if kind == AttrKind::ALIGNED && syntax == AttrSyntax::Keyword && n == "_Alignas" {
            AttrNode::ALIGNAS_C11
        } else {
            0
        };
        let node = AttrNode { kind, syntax, flags, loc, a, b };
        Some(self.ast.attrs.push(node))
    }

    /// `enum_extensibility(open|closed)` (clang
    /// `handleEnumExtensibilityAttr`): exactly one argument, an identifier
    /// naming a supported kind; `a` is 1 for `open`.
    fn enum_extensibility_attribute(
        &mut self,
        syntax: AttrSyntax,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let name = "'enum_extensibility'";
        // An argument already diagnosed (`(open, closed)`: undeclared
        // `closed`) drops the attribute silently.
        if args.iter().any(|a| {
            matches!(a, AttrArg::Expr(e) if self.ast.exprs.get(*e).deps().contains(kiln_ast::expr::ExprDeps::ERROR))
        }) {
            return None;
        }
        let id = match args {
            [AttrArg::Ident(id, _)] => *id,
            [AttrArg::Expr(_) | AttrArg::Type(_)] => {
                let msg = self.diag(DiagId::sema_attribute_param_not_ident, loc).arg(name).arg("0");
                self.emit(msg);
                return None;
            }
            _ => {
                let msg = self
                    .diag(DiagId::parse_attribute_wrong_arg_count, loc)
                    .arg("enum_extensibility")
                    .arg("1");
                self.emit(msg);
                return None;
            }
        };
        let a = match sym_str(self, id).as_str() {
            "open" => 1,
            "closed" => 0,
            other => {
                let msg = self
                    .diag(DiagId::sema_attribute_arg_not_supported, loc)
                    .arg(name)
                    .arg(format!("'{other}'"));
                self.emit(msg);
                return None;
            }
        };
        let node = AttrNode { kind: AttrKind::ENUM_EXTENSIBILITY, syntax, flags: 0, loc, a, b: 0 };
        Some(self.ast.attrs.push(node))
    }

    /// GNU `target("features")` (clang `handleTargetAttr`): exactly one
    /// string literal, kept as its `StringLitId` in `a`. Its `fpmath=`,
    /// and on `AArch64` its `cpu=`/`tune=` CPUs and repeated items, are
    /// checked first ([`Sema::target_attr_ignored`]); the feature names
    /// are not (clang accepts any on `AArch64`); codegen reads them. A non-empty
    /// `branch-protection=<spec>` (clang `checkTargetAttr`, WP-846) must
    /// parse on `AArch64` ("invalid or misplaced branch protection
    /// specification"); off it the attribute is ignored with a warning.
    fn target_attribute(
        &mut self,
        syntax: AttrSyntax,
        n: &str,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let [arg] = args else {
            let msg =
                self.diag(DiagId::parse_attribute_wrong_arg_count, loc).arg(n.to_owned()).arg("1");
            self.emit(msg);
            return None;
        };
        let (lit, at) = match arg {
            AttrArg::Expr(e) => (self.string_lit_of(*e), self.ast.exprs.get(*e).loc()),
            AttrArg::Ident(_, at) | AttrArg::Availability(_, at, _) => (None, *at),
            AttrArg::Type(_) => (None, loc),
        };
        let Some(lit) = lit else {
            let msg = self.diag(DiagId::parse_attribute_requires_string, at).arg(n.to_owned());
            self.emit(msg);
            return None;
        };
        let id = self.ast.exprs.string_lit(lit);
        let text = String::from_utf8_lossy(self.ast.strings.bytes(id)).into_owned();
        if let Some(msg) = self.target_attr_ignored(&text, at) {
            self.emit(msg);
            return None;
        }
        if let Some(spec) = kiln_abi::BranchProtection::of_target_attr(&text)
            && !spec.is_empty()
        {
            let msg = if self.abi.triple.arch != kiln_abi::Arch::AArch64 {
                self.diag(DiagId::sema_unsupported_target_attribute, at).arg("branch-protection")
            } else if let Err(e) = kiln_abi::BranchProtection::parse(spec, false) {
                self.diag(DiagId::sema_invalid_branch_protection_spec, at).arg(e)
            } else {
                let a = id.raw();
                let node = AttrNode { kind: AttrKind::TARGET, syntax, flags: 0, loc, a, b: 0 };
                return Some(self.ast.attrs.push(node));
            };
            self.emit(msg);
            return None;
        }
        let a = id.raw();
        let node = AttrNode { kind: AttrKind::TARGET, syntax, flags: 0, loc, a, b: 0 };
        Some(self.ast.attrs.push(node))
    }

    /// clang `Sema::checkTargetAttr`'s value checks before the branch
    /// protection's (WP-1187; `warn_unsupported_target_attribute`, the
    /// attribute is then ignored): an `fpmath=` anywhere in the string,
    /// then on `AArch64` (`AArch64TargetInfo::parseTargetAttr`) the first
    /// `cpu=` CPU and the first `tune=` CPU must be known, case-sensitive
    /// ([`Sema::aarch64_cpu_valid`]), and no `arch=`, `cpu=` or `tune=`
    /// may repeat (the last repeated one is named).
    fn target_attr_ignored(&self, text: &str, at: Loc) -> Option<kiln_diag::Diag> {
        if text.contains("fpmath=") {
            return Some(self.diag(DiagId::sema_unsupported_target_attribute, at).arg("fpmath="));
        }
        if self.abi.triple.arch != kiln_abi::Arch::AArch64 {
            return None;
        }
        let (mut cpu, mut tune, mut arch) = (None, None, false);
        let mut duplicate = None;
        for item in text.split(',').map(str::trim) {
            if item.starts_with("arch=") {
                if arch {
                    duplicate = Some("arch=");
                }
                arch = true;
            } else if let Some(v) = item.strip_prefix("cpu=") {
                if cpu.is_some() {
                    duplicate = Some("cpu=");
                } else {
                    cpu = v.trim().split('+').next().filter(|n| !n.is_empty());
                }
            } else if let Some(v) = item.strip_prefix("tune=") {
                if tune.is_some() {
                    duplicate = Some("tune=");
                } else {
                    tune = Some(v.trim()).filter(|n| !n.is_empty());
                }
            }
        }
        let v22 = self.clang_compat >= 22;
        if let Some(c) = cpu.filter(|c| !(self.aarch64_cpu_valid)(c, v22)) {
            return Some(self.diag(DiagId::sema_unknown_target_cpu, at).arg(c.to_owned()));
        }
        if let Some(t) = tune.filter(|t| !(self.aarch64_cpu_valid)(t, v22)) {
            return Some(self.diag(DiagId::sema_unknown_target_tune_cpu, at).arg(t.to_owned()));
        }
        duplicate.map(|d| self.diag(DiagId::sema_duplicate_target_attribute, at).arg(d))
    }

    /// GNU `weakref` / `weakref("target")`, `alias("target")`,
    /// `ifunc("resolver")` and `section("name")` (clang
    /// `handleWeakRefAttr`, `handleAliasAttr`, `handleIFuncAttr`,
    /// `handleSectionAttr`): `weakref` takes at most one argument, the
    /// others exactly one, a string literal (`expected
    /// string literal` at the argument otherwise; an identifier is not
    /// looked up). `a` is the literal's `StringLitId` (0 for a bare
    /// `weakref`); the declaration's checks do the rest
    /// ([`Sema::check_weak_attrs`]).
    fn weakref_alias_attribute(
        &mut self,
        kind: AttrKind,
        syntax: AttrSyntax,
        n: &str,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let weakref = kind == AttrKind::WEAKREF;
        if weakref && args.len() > 1 {
            let msg =
                self.diag(DiagId::sema_attribute_too_many_arguments_one, loc).arg("'weakref'");
            self.emit(msg);
            return None;
        }
        if !weakref && args.len() != 1 {
            let msg =
                self.diag(DiagId::parse_attribute_wrong_arg_count, loc).arg(n.to_owned()).arg("1");
            self.emit(msg);
            return None;
        }
        let a = match args.first() {
            None => 0,
            Some(arg) => {
                let (lit, at) = match arg {
                    AttrArg::Expr(e) => (self.string_lit_of(*e), self.begin_loc(*e)),
                    AttrArg::Ident(_, at) | AttrArg::Availability(_, at, _) => (None, *at),
                    AttrArg::Type(_) => (None, loc),
                };
                let Some(lit) = lit else {
                    let msg =
                        self.diag(DiagId::parse_attribute_requires_string, at).arg(n.to_owned());
                    self.emit(msg);
                    return None;
                };
                self.ast.exprs.string_lit(lit).raw()
            }
        };
        // `alias` / `ifunc`: `b` is one past the attribute's closing `)`,
        // the end of the range codegen's mangled-name fix-it replaces
        // (clang `AA->getRange()`).
        let b = match (kind, args.first()) {
            (AttrKind::ALIAS | AttrKind::IFUNC, Some(AttrArg::Expr(e))) => {
                self.close_paren_after(self.begin_loc(*e)).to_raw()
            }
            _ => 0,
        };
        let node = AttrNode { kind, syntax, flags: 0, loc, a, b };
        Some(self.ast.attrs.push(node))
    }

    /// One past the `)` that closes an attribute whose string-literal
    /// argument starts at `at` (the literal's pieces and whitespace
    /// skipped), or `at` when that cannot be measured (a macro, a raw
    /// string).
    fn close_paren_after(&self, at: Loc) -> Loc {
        let sm = self.diags.sm();
        if at.is_macro() {
            return at;
        }
        let Some((file, pos)) = sm.offset_of(at) else { return at };
        let text = sm.text(file).as_bytes();
        let start = pos as usize;
        let mut i = start;
        loop {
            while text.get(i).is_some_and(u8::is_ascii_whitespace) {
                i += 1;
            }
            // An encoding prefix, then `"..."` with escapes.
            while text.get(i).is_some_and(|c| matches!(c, b'u' | b'U' | b'L' | b'8')) {
                i += 1;
            }
            if text.get(i) != Some(&b'"') {
                break;
            }
            i += 1;
            while let Some(&c) = text.get(i) {
                i += if c == b'\\' { 2 } else { 1 };
                if c == b'"' || c == b'\n' {
                    break;
                }
            }
        }
        match text.get(i) {
            Some(b')') => u32::try_from(i + 1 - start).map_or(at, |n| at.with_offset(n)),
            _ => at,
        }
    }

    /// clang `min_vector_width(N)` (`handleMinVectorWidthAttr`): exactly
    /// one integer constant, kept in `a` (saturated at `u32::MAX`).
    fn min_vector_width_attribute(
        &mut self,
        syntax: AttrSyntax,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let [arg] = args else {
            let msg = self
                .diag(DiagId::parse_attribute_wrong_arg_count, loc)
                .arg("min_vector_width")
                .arg("1");
            self.emit(msg);
            return None;
        };
        let v = match arg {
            AttrArg::Expr(e) => self.fold_int(*e),
            AttrArg::Type(_) | AttrArg::Ident(..) | AttrArg::Availability(..) => None,
        };
        let Some(v) = v else {
            let msg = self
                .diag(DiagId::sema_attribute_requires_integer_constant, loc)
                .arg("'min_vector_width'");
            self.emit(msg);
            return None;
        };
        let a = u32::try_from(v.max(0)).unwrap_or(u32::MAX);
        let node = AttrNode { kind: AttrKind::MIN_VECTOR_WIDTH, syntax, flags: 0, loc, a, b: 0 };
        Some(self.ast.attrs.push(node))
    }

    /// clang `handlePassObjectSizeAttr`: exactly one integer constant in
    /// [0, 3], kept in `a`; `b` = 1 for `pass_dynamic_object_size`.
    fn pass_object_size_attribute(
        &mut self,
        syntax: AttrSyntax,
        n: &str,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let shown = format!("'{n}'");
        let [arg] = args else {
            let msg =
                self.diag(DiagId::parse_attribute_wrong_arg_count, loc).arg(n.to_owned()).arg("1");
            self.emit(msg);
            return None;
        };
        // clang reports at the argument.
        let (v, at) = match arg {
            AttrArg::Expr(e) => (self.fold_int(*e), self.begin_loc(*e)),
            AttrArg::Type(_) | AttrArg::Ident(..) | AttrArg::Availability(..) => (None, loc),
        };
        let Some(v) = v else {
            let msg = self.diag(DiagId::sema_attribute_requires_integer_constant, at).arg(shown);
            self.emit(msg);
            return None;
        };
        let Ok(a @ 0..=3) = u32::try_from(v) else {
            let msg = self
                .diag(DiagId::sema_attribute_argument_out_of_range, at)
                .arg(shown)
                .arg("0")
                .arg("3");
            self.emit(msg);
            return None;
        };
        let b = u32::from(n.contains("dynamic"));
        let node = AttrNode { kind: AttrKind::PASS_OBJECT_SIZE, syntax, flags: 0, loc, a, b };
        Some(self.ast.attrs.push(node))
    }

    /// GNU `abi_tag("t", ...)`: string literals, kept sorted and unique
    /// (clang `handleAbiTagAttr`) as one interned symbol in `a`, the tags
    /// separated by `,` (spec/abi.md §8.15). A tag-less `abi_tag` is kept
    /// with `b` = 1: clang counts its arguments only after the
    /// subject is known (`handleAbiTagAttr`): on an inline namespace it
    /// tags with the namespace's name (`Sema::act_on_namespace_attrs`),
    /// on another declaration it is "takes at least 1 argument"
    /// (`check_decl_attrs`).
    fn abi_tag_attribute(
        &mut self,
        syntax: AttrSyntax,
        n: &str,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let mut tags: Vec<String> = Vec::new();
        for arg in args {
            let lit = match arg {
                AttrArg::Expr(e) => self.string_lit_of(*e),
                AttrArg::Type(_) | AttrArg::Ident(..) | AttrArg::Availability(..) => None,
            };
            let Some(lit) = lit else {
                let msg = self.diag(DiagId::parse_attribute_requires_string, loc).arg(n.to_owned());
                self.emit(msg);
                return None;
            };
            let id = self.ast.exprs.string_lit(lit);
            tags.push(String::from_utf8_lossy(self.ast.strings.bytes(id)).into_owned());
        }
        tags.sort();
        tags.dedup();
        let a = self.intern(&tags.join(",")).index();
        let b = u32::from(args.is_empty());
        let node = AttrNode { kind: AttrKind::ABI_TAG, syntax, flags: 0, loc, a, b };
        Some(self.ast.attrs.push(node))
    }

    /// clang `no_builtin` / `no_builtin("name", ...)` as written (clang
    /// `handleNoBuiltinAttr`; WP-808): no argument is the wildcard `*`;
    /// each argument a string literal (else "expected string literal",
    /// dropping the attribute) naming a library builtin, `std-<name>` for
    /// a `std` one (clang `Builtin::Context::isBuiltinFunc`; another name
    /// warns and is left out). Encoded as for [`AttrKind::NO_BUILTIN`];
    /// [`Sema::check_no_builtin_attrs`] composes the ones on a declaration.
    fn no_builtin_attribute(
        &mut self,
        syntax: AttrSyntax,
        scoped: bool,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        const STD: [&str; 7] = [
            "__addressof",
            "addressof",
            "as_const",
            "forward",
            "forward_like",
            "move",
            "move_if_noexcept",
        ];
        let mut names: Vec<String> = Vec::new();
        if args.is_empty() {
            names.push("*".to_owned());
        }
        for arg in args {
            let (lit, at) = match arg {
                AttrArg::Expr(e) => (self.string_lit_of(*e), self.ast.exprs.get(*e).loc()),
                AttrArg::Type(_) => (None, loc),
                AttrArg::Ident(_, l) | AttrArg::Availability(_, l, _) => (None, *l),
            };
            let Some(lit) = lit else {
                let msg = self.diag(DiagId::parse_attribute_requires_string, at).arg("no_builtin");
                self.emit(msg);
                return None;
            };
            let id = self.ast.exprs.string_lit(lit);
            let name = String::from_utf8_lossy(self.ast.strings.bytes(id)).into_owned();
            let valid = match name.strip_prefix("std-") {
                Some(s) => STD.contains(&s),
                None => {
                    !STD.contains(&name.as_str())
                        && (self.lib_builtin_name)(&name, self.clang_compat >= 22)
                }
            };
            if valid {
                names.push(name);
            } else {
                let msg = self
                    .diag(DiagId::sema_no_builtin_invalid_name, at)
                    .arg(name)
                    .arg(if scoped { "'clang::no_builtin'" } else { "'no_builtin'" });
                self.emit(msg);
            }
        }
        names.sort();
        names.dedup();
        let a = self.intern(&names.join(",")).index();
        let node = AttrNode { kind: AttrKind::NO_BUILTIN, syntax, flags: 0, loc, a, b: 0 };
        Some(self.ast.attrs.push(node))
    }

    /// The operand `arg` of `alignas`, written at `begin` and followed by
    /// `...` at `ellipsis` ([dcl.align]/1, [temp.variadic]/5): a pack
    /// expansion, expanded into one alignment per element when the
    /// attribute is instantiated; without `...` the operand may not name
    /// a pack ([temp.variadic]/12, clang's "expression contains
    /// unexpanded parameter pack", a type-id being an `alignof` operand).
    /// `None` drops the attribute.
    pub fn act_on_alignas_operand(
        &mut self,
        arg: AttrArg,
        ellipsis: Option<Loc>,
        begin: Loc,
    ) -> Option<AttrArg> {
        match (arg, ellipsis) {
            (AttrArg::Type(t), Some(l)) => Some(AttrArg::Type(self.act_pack_expansion_type(t, l))),
            (AttrArg::Expr(e), Some(l)) => Some(AttrArg::Expr(self.act_pack_expansion(e, l))),
            (AttrArg::Type(t), None) => {
                use crate::templ::pack::PackOperand;
                if self.diagnose_unexpanded_pack(PackOperand::Type(t), "expression", begin) {
                    return None;
                }
                // [dcl.align]/3: as `alignas(alignof(type-id))`, so the
                // type is complete (clang `CheckAlignasTypeArgument`), and
                // its layout is read as `alignof`'s is (a tag head's read
                // scope, WP-5078).
                self.note_var_init_type_read(t);
                self.with_selection_place(
                    Some(crate::performer::Performer::unswept(
                        crate::performer::SiteKind::TypeHead,
                    )),
                    |s| s.check_alignas_type_operand(t, begin),
                )
                .then_some(arg)
            }
            (AttrArg::Expr(e), None) => {
                use crate::templ::pack::PackOperand;
                (!self.diagnose_unexpanded_pack(PackOperand::Expr(e), "expression", begin))
                    .then_some(arg)
            }
            (AttrArg::Ident(..) | AttrArg::Availability(..), _) => Some(arg),
        }
    }

    /// An alignment argument ([dcl.align]/2): an integral constant
    /// expression whose value is a power of two (0 is ignored).
    pub(crate) fn check_alignment_expr(
        &mut self,
        e: ExprId,
        at: Loc,
        syntax: AttrSyntax,
    ) -> Option<ExprId> {
        if self.expr_is_value_dependent(e) {
            return Some(e);
        }
        let e = self.convert_ice_class(e)?;
        let loc = self.ast.exprs.get(e).loc();
        let c = conv::lvalue_to_rvalue(self, e);
        // `alignas(*&i)` in a `[=]` body reads `i`, as a non-type template
        // argument does, where clang 22 and GCC 16.1 both accept: the
        // keyword form outside any enclosing template other than a generic
        // lambda's call operator (GCC rejects GNU `aligned` and every
        // templated case, as the text does; WP-1640,
        // docs/status/deviations.md).
        let reads = syntax == AttrSyntax::Keyword && !self.lambda_in_enclosing_template();
        let next = self.capture_reads_variable || reads;
        let outer = std::mem::replace(&mut self.capture_reads_variable, next);
        let c = self.act_on_constant_full_expr(c);
        self.capture_reads_variable = outer;
        let r = self.eval_int(c, EvalContext::new(EvalKind::Other, self.begin_loc(e)));
        if let Ok(v) = r {
            // Reported at the attribute (clang's `AddAlignedAttr`).
            if v != 0 && (v < 0 || (v & (v - 1)) != 0) {
                self.error(DiagId::sema_alignment_not_power_of_two, at);
                return None;
            }
            if v > 1 << 32 {
                let msg =
                    self.diag(DiagId::sema_alignment_too_big, at).arg((1u64 << 32).to_string());
                self.emit(msg);
                return None;
            }
            let cv = self.int_const(self.ast.exprs.get(c).ty(), v);
            Some(self.builder().constant_expr(c, Some(cv)))
        } else if let Err(mut f) = r {
            let at = Self::fold_lone_invalid(&mut f, loc);
            let d = self.not_ice_diag(DiagId::sema_expr_not_ice, at);
            let d = Self::with_failure_notes(d, f);
            self.emit(d);
            None
        } else {
            None
        }
    }

    /// The attributes of a class-head or enum-head (`struct alignas(8)
    /// [[nodiscard]] S`, [class.pre]/1, [dcl.enum]/1).
    /// `use_` is the head's use: a declaration or definition merges its
    /// alignment attributes with the previous declaration's
    /// ([dcl.align]/6, [`Sema::merge_aligned_redecl`]).
    pub fn act_on_tag_attrs(
        &mut self,
        d: DeclId,
        attrs: &[AttrId],
        use_: TagUse,
        explicit_inst: bool,
    ) {
        let mut attrs = attrs.to_vec();
        let transparent = self.transparent_union_head(d, &mut attrs, use_);
        if matches!(use_, TagUse::Declaration | TagUse::Definition) {
            self.add_pragma_attrs(d, &mut attrs);
        }
        if !attrs.is_empty() {
            self.check_decl_attrs(d, &mut attrs);
            // `enum E;` after its definition names it (no declaration of
            // its own): clang's check after the definition all the same.
            // A class template specialization merges no attributes.
            if use_ == TagUse::Declaration
                && matches!(self.kind_of(d), DeclKind::CXXRecord | DeclKind::Enum)
                && self.ast.spec_info(d).is_none()
                && self.ast.definition(d) == Some(d)
            {
                self.check_new_attrs_after_def(d, &mut attrs, true);
            }
        }
        attrs.extend(transparent);
        match use_ {
            TagUse::Friend => self.merge_friend_attrs(d, &mut attrs),
            TagUse::Declaration | TagUse::Definition => self.take_held_friend_attrs(d, &mut attrs),
            TagUse::Reference => {}
        }
        if matches!(use_, TagUse::Declaration | TagUse::Definition) {
            self.finish_visibility_attrs(d, &mut attrs, true, !explicit_inst);
        }
        if self.ast.decls.get(d).kind() == DeclKind::Enum {
            // `alignas` on an enumeration is rejected ([dcl.align]/1).
        } else if use_ == TagUse::Declaration
            && (self.ast.decls.record(d).is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE))
                || !self.ast.lists.is_empty(self.ast.attrs.of_decl(d)))
        {
            // `struct S;` names the existing declaration.
            self.merge_aligned_folded_redecl(d, &mut attrs);
        } else if matches!(use_, TagUse::Declaration | TagUse::Definition) {
            self.merge_aligned_redecl(d, &mut attrs, use_ == TagUse::Definition);
        }
        if use_ == TagUse::Declaration && self.folds_into_complete_def(d) {
            // `struct __attribute__((aligned(16))) C;` after C's definition
            // (which has an `aligned` of its own, so the attribute is kept
            // above): clang keeps it on the redeclaration, which layout
            // never reads (`getTypeInfo` and `ASTRecordLayout` read the
            // definition). kiln folds the redeclaration into the definition
            // itself, so attaching it would change the layout from then on
            // and make the answer depend on whether the class was laid out
            // before (WP-2830).
            attrs.retain(|&a| self.ast.attrs.get(a).kind != AttrKind::ALIGNED);
        }
        if !attrs.is_empty()
            && self.builder().attach_attrs(d, &attrs).is_err()
            && self.ast.attrs.of_decl(d) == kiln_ast::ids::ListId::EMPTY
        {
            self.builder().append_attrs(d, &attrs);
        }
    }

    /// Whether a class-head or enum-head declaration naming `d` is a
    /// redeclaration kiln folds into `d`, `d` being its entity's complete
    /// definition (a class's member specification is finished).
    fn folds_into_complete_def(&self, d: DeclId) -> bool {
        matches!(self.kind_of(d), DeclKind::CXXRecord | DeclKind::Enum)
            && self.ast.spec_info(d).is_none()
            && self.ast.definition(d) == Some(d)
            && self.ast.decls.record(d).is_none_or(|r| r.defn.contains(DefinitionBits::COMPLETE))
    }

    /// The GNU attributes after the closing brace of class `r`'s
    /// definition (`struct S { ... } __attribute__((packed));`): clang
    /// `ParseCXXMemberSpecification` parses them there and
    /// `ActOnFinishCXXMemberSpecification` applies them to the class
    /// itself, before it is complete, so `packed` / `aligned` shape its
    /// layout as when written after the class-key. Likewise an
    /// enumeration's (clang `ParseEnumBody` -> `ActOnEnumBody`, ahead of
    /// its underlying type).
    pub fn act_on_record_trailing_attrs(&mut self, r: DeclId, attrs: &[AttrId]) {
        let mut attrs = attrs.to_vec();
        self.check_decl_attrs(r, &mut attrs);
        self.builder().append_attrs(r, &attrs);
    }

    /// clang `handlePreferredName`: `preferred_name` applies to a class
    /// template (else it is ignored with a warning) and names a typedef
    /// for one of its specializations (else an error); kept when valid.
    /// Type names print it ([`kiln_ast::types::TypeNames::preferred_name`]).
    pub(crate) fn check_preferred_name(&mut self, d: DeclId, node: AttrNode) -> bool {
        let tmpl = (self.ast.decls.get(d).kind() == DeclKind::CXXRecord)
            .then(|| self.ast.described_template(d))
            .flatten();
        let Some(tmpl) = tmpl else {
            let shown = self.attr_shown(&node, "preferred_name");
            let msg = self
                .diag(DiagId::sema_attribute_wrong_decl_type, node.loc)
                .arg(format!("'{shown}'"))
                .arg("class templates");
            self.emit(msg);
            return false;
        };
        let Some(t) = QualType::from_raw(node.b) else { return false };
        if self.is_error_type(t) {
            return false;
        }
        let ts = &self.ast.types;
        let mut named = t;
        while let TypeView::Elaborated { named: n, .. } = ts.view(named.ty()) {
            named = n;
        }
        let typedef = match ts.view(named.ty()) {
            TypeView::Typedef { decl, .. } if t.quals().is_empty() => Some(decl),
            _ => None,
        };
        let of_tmpl = ts
            .as_record(t)
            .and_then(|r| self.ast.spec_info(r))
            .is_some_and(|(_, i)| self.ast.first(i.template) == self.ast.first(tmpl));
        if typedef.is_some() && of_tmpl {
            return true;
        }
        let mut msg = self
            .diag(DiagId::sema_attribute_preferred_name_arg_invalid, node.loc)
            .arg(self.ty_arg(t))
            .arg(format!("'{}'", self.decl_name(tmpl)));
        if let Some(td) = typedef {
            let td_note = self
                .diag(DiagId::note_entity_declared_at, self.ast.decls.get(td).loc())
                .arg(format!("'{}'", self.decl_name(td)));
            msg = msg.with_note(td_note);
        }
        self.emit(msg);
        false
    }

    /// [dcl.align]/1: an `alignas` specifier applies to a variable that
    /// is not a function parameter, a `catch` variable or declared
    /// `register`, to a non-bit-field data member, or to a class; clang
    /// rejects it (an error, and the specifier is dropped) elsewhere: on
    /// any other kind of declaration "only applies to variables, data
    /// members and tag types" (`diagAppertainsToDecl` for the keyword),
    /// on the excluded variables, bit-fields and enumerations "cannot be
    /// applied to ..." (`validateAlignasAppliedType`).
    pub fn check_alignas_subject(&mut self, d: DeclId, attrs: &mut Vec<AttrId>) {
        let kind = self.ast.decls.get(d).kind();
        let which = match kind {
            DeclKind::Var
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization => self.ast.decls.var(d).and_then(|v| {
                if v.spec.is_exception_var() {
                    Some(2u8)
                } else if v.spec.storage() == VarStorage::Register {
                    Some(1)
                } else {
                    None
                }
            }),
            DeclKind::ParmVar => Some(0),
            DeclKind::Field => {
                self.ast.decls.field(d).is_some_and(|f| f.bit_width.is_some()).then_some(3)
            }
            DeclKind::Enum => Some(4),
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => None,
            _ => Some(u8::MAX),
        };
        if let Some(which) = which {
            self.reject_alignas(attrs, which);
        }
    }

    /// Drops (and reports) every `alignas` / `_Alignas` specifier in `attrs`
    /// where it applies to no declaration (concepts, trailing attributes on
    /// using-declarators, etc.; `[dcl.align]/1`).
    pub fn reject_alignas_attrs(&mut self, attrs: &mut Vec<AttrId>) {
        self.reject_alignas_inner(attrs, u8::MAX, false);
    }

    /// Reports every `alignas` / `_Alignas` specifier in `attrs` for an outer
    /// namespace of a nested namespace definition (`namespace alignas(8) A::B {}`),
    /// allowing duplicate diagnostics at the same location to match clang.
    pub fn reject_alignas_nested_ns(&mut self, attrs: &[AttrId]) {
        let mut copy = attrs.to_vec();
        self.reject_alignas_inner(&mut copy, u8::MAX, true);
    }

    /// Drops (and reports) the `alignas` specifiers in `attrs`: `which`
    /// selects the "cannot be applied to" subject of
    /// `sema_alignas_wrong_decl_type`, `u8::MAX` the "only applies to"
    /// error.
    fn reject_alignas(&mut self, attrs: &mut Vec<AttrId>, which: u8) {
        self.reject_alignas_inner(attrs, which, false);
    }

    fn reject_alignas_inner(&mut self, attrs: &mut Vec<AttrId>, which: u8, allow_dup: bool) {
        attrs.retain(|&a| {
            let node = *self.ast.attrs.get(a);
            if node.kind != AttrKind::ALIGNED || node.syntax != AttrSyntax::Keyword {
                return true;
            }
            let c11 = node.flags & AttrNode::ALIGNAS_C11 != 0;
            let spell = if c11 { "'_Alignas'" } else { "'alignas'" };
            let mut msg = if which == u8::MAX {
                let target = if c11 {
                    "variables and fields"
                } else {
                    "variables, data members and tag types"
                };
                self.diag(DiagId::sema_attribute_wrong_decl_type_error, node.loc)
                    .arg(spell)
                    .arg(target)
            } else {
                self.diag(DiagId::sema_alignas_wrong_decl_type, node.loc).arg(spell).arg(which)
            };
            if allow_dup {
                msg = msg.allow_duplicate();
            }
            self.emit(msg);
            false
        });
    }

    /// GNU `malloc` / `alloc_size` / `alloc_align` on function `d`: the
    /// return type must be a pointer (`alloc_align`: or a reference), and
    /// the indices (one-based; index 1 of an implicit object member
    /// function is `this`) must name integer parameters (clang
    /// `handleRestrictAttr` / `handleAllocSizeAttr` / `AddAllocAlignAttr`).
    /// False drops the attribute (after a warning or an error).
    pub(crate) fn check_alloc_attr(&mut self, d: DeclId, attr: AttrId, node: AttrNode) -> bool {
        use crate::attr_index::ParamIndexUse;

        if node.is_checked() {
            return true;
        }
        let Some(proto) = self.ast.decls.get(d).ty().and_then(|t| self.ast.types.proto(t)).copied()
        else {
            return true;
        };
        let canonical = match node.kind {
            AttrKind::MALLOC => "malloc",
            AttrKind::ALLOC_SIZE => "alloc_size",
            _ => "alloc_align",
        };
        let name = format!("'{}'", self.attr_shown(&node, canonical));
        if !self.attr_has_param_types(d, proto) && node.kind != AttrKind::MALLOC {
            let msg = self
                .diag(DiagId::sema_attribute_wrong_decl_type, node.loc)
                .arg(name)
                .arg("non-K&R-style functions");
            self.emit(msg);
            return false;
        }
        let t = &self.ast.types;
        let ret = proto.ret();
        let refs = node.kind == AttrKind::ALLOC_ALIGN;
        if !(t.is_pointer(ret) || t.is_dependent(ret) || (refs && t.is_reference(ret))) {
            let id = if refs {
                DiagId::sema_attribute_pointers_refs_only
            } else {
                DiagId::sema_attribute_pointers_only
            };
            let msg = self.diag(id, node.loc).arg(name);
            self.emit(msg);
            return false;
        }
        if node.kind == AttrKind::MALLOC {
            return node.flags & AttrNode::WRITTEN_PARAMETER_INDICES == 0
                || self.check_malloc_deallocator(attr, node, &name);
        }
        let slots = self.attr_param_slots(d, proto);
        let written = node.flags & AttrNode::WRITTEN_PARAMETER_INDICES != 0;
        let mut indices = [0; 2];
        for (i, raw) in [node.a, node.b].into_iter().enumerate() {
            if i == 1 && raw == 0 {
                continue;
            }
            let (operand, expr) = self.attr_index_operand(&name, node.loc, i + 1, raw);
            let n = if written {
                let Some(n) = self.alloc_index_value(node, operand, expr) else { return false };
                n
            } else {
                expr.and_then(|e| self.ast.exprs.int_value(e))
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0)
            };
            let Some(slot) = self.check_attr_param_index(
                slots,
                operand,
                u64::from(n),
                ParamIndexUse::TypeChecked,
            ) else {
                return false;
            };
            let at = expr.map_or(node.loc, |e| self.ast.exprs.get(e).loc());
            // clang AddAllocAlignAttr also accepts a dependent parameter
            // or std::align_val_t; checkParamIsIntegerType does not.
            let valid = slot.parameter().is_some_and(|index| {
                let p = self.ast.types.params(&proto)[index];
                self.ast.types.is_integral(p)
                    || refs && (self.ast.types.is_dependent(p) || self.is_align_val_t(p))
            });
            if !valid {
                let msg = self.diag(DiagId::sema_attribute_param_integers_only, at).arg(name);
                self.emit(msg);
                return false;
            }
            indices[i] = if written { self.attr_index_literal(n, at).raw() } else { raw };
        }
        if written {
            self.ast.attrs.set_args(attr, indices[0], indices[1]);
            self.ast.attrs.clear_flags(attr, AttrNode::WRITTEN_PARAMETER_INDICES);
        }
        true
    }

    /// Clang instantiates `alloc_align` from its source index against
    /// the new declaration. The synthesized operand is at the attribute.
    pub(crate) fn check_instantiated_alloc_align(
        &mut self,
        d: DeclId,
        attr: AttrId,
        node: AttrNode,
    ) -> bool {
        let Some(index) = ExprId::from_raw(node.a)
            .and_then(|e| self.ast.exprs.int_value(e))
            .and_then(|index| u32::try_from(index).ok())
        else {
            return false;
        };
        let a = self.attr_index_literal(index, node.loc).raw();
        // Recheck the normalized index against the instantiated signature.
        // The copied operand only changes the diagnostic location.
        let operand = AttrNode {
            a,
            flags: node.flags & !(AttrNode::CHECKED | AttrNode::WRITTEN_PARAMETER_INDICES),
            ..node
        };
        self.check_alloc_attr(d, attr, operand)
    }

    /// clang `Type::isAlignValT`: `q` is (sugar for) an enumeration
    /// named `align_val_t` in namespace `std`.
    pub(crate) fn is_align_val_t(&self, q: QualType) -> bool {
        self.ast.types.as_enum(q).is_some_and(|d| {
            self.ast.decls.get(d).name().as_ident() == Some(self.intern("align_val_t"))
                && self.is_in_std_namespace(d)
        })
    }

    /// GNU `format(archetype, F, A)` on function `d` (WP-186; clang
    /// `handleFormatAttr`): `F` names a parameter (one-based, index 1 of
    /// an implicit object member function being `this`, which cannot be
    /// the format string) of pointer-to-character type; `A` is 0 or the
    /// position of the `...` (a non-variadic function gets
    /// `-Wgcc-compat`'s warning and `A` must then exceed `F`);
    /// `strftime` requires `A` = 0. False drops the
    /// attribute (after an error).
    pub(crate) fn check_format_decl_attr(
        &mut self,
        d: DeclId,
        kind: DeclKind,
        attr: AttrId,
        node: AttrNode,
    ) -> bool {
        use crate::attr_index::ParamIndexUse;

        if node.is_checked() {
            return true;
        }
        let name = format!("'{}'", self.attr_shown(&node, "format"));
        let Some(proto) = self
            .decl_function_type(d, kind)
            .and_then(|ty| self.ast.types.proto(ty))
            .copied()
            .filter(|proto| self.attr_has_param_types(d, *proto))
        else {
            let what = "Objective-C methods, blocks, and non-K&R-style functions";
            let msg = self.diag(DiagId::sema_attribute_wrong_decl_type, node.loc).arg(name);
            self.emit(msg.arg(what.to_owned()));
            return false;
        };
        if node.flags & 1 != 0 {
            return true;
        }
        let slots = self.attr_param_slots(d, proto);
        let written = node.flags & AttrNode::WRITTEN_PARAMETER_INDICES != 0;
        let words = if written {
            kiln_ast::ListId::from_raw(node.b)
                .map_or([0; 2], |list| self.ast.lists.get(list).try_into().unwrap_or([0; 2]))
        } else {
            [0; 2]
        };
        let (operand, expr) = self.attr_index_operand(&name, node.loc, 2, words[0]);
        let f = if written {
            let Some(f) = self.written_index_u32(operand, expr) else { return false };
            f
        } else {
            node.b & 0xffff
        };
        let Some(index) = self
            .check_attr_param_index(slots, operand, u64::from(f), ParamIndexUse::FormatString)
            .and_then(crate::attr_index::ParamSlot::parameter)
        else {
            return false;
        };
        if !self.format_string_type(self.ast.types.params(&proto)[index]) {
            let msg = self.diag(DiagId::sema_format_attribute_not_string, node.loc);
            self.emit(msg);
            return false;
        }
        let (operand, expr) = self.attr_index_operand(&name, node.loc, 3, words[1]);
        let first = if written {
            let Some(first) = self.written_index_u32(operand, expr) else { return false };
            first
        } else {
            node.b >> 16
        };
        if first != 0 {
            if node.a == crate::vector::FORMAT_STRFTIME {
                let mut msg = self.diag(DiagId::sema_format_strftime_third_param, node.loc);
                if let Some(range) = operand.range {
                    msg = msg.range(range);
                }
                self.emit(msg);
                return false;
            }
            if !proto.variadic() {
                let at = self.ast.decls.get(d).loc();
                let msg = self.diag(DiagId::sema_gcc_requires_variadic, at).arg(operand.name);
                self.emit(msg);
            }
            let out_of_bounds =
                if proto.variadic() { first as usize != slots.total() + 1 } else { first <= f };
            if out_of_bounds {
                operand.out_of_bounds(self);
                return false;
            }
        }
        if written {
            self.ast.attrs.set_args(attr, node.a, f.min(0xffff) | first.min(0xffff) << 16);
            self.ast.attrs.clear_flags(attr, AttrNode::WRITTEN_PARAMETER_INDICES);
        }
        true
    }
}

/// Whether operator `op` can be unary, can be binary, and must be a
/// member ([over.oper], clang `OperatorKinds.def`).
pub(crate) const fn operator_uses(op: OverloadedOperator) -> (bool, bool, bool) {
    use OverloadedOperator as O;
    match op {
        O::Plus
        | O::Minus
        | O::Star
        | O::Amp
        | O::PlusPlus
        | O::MinusMinus
        | O::New
        | O::Delete
        | O::ArrayNew
        | O::ArrayDelete => (true, true, false),
        O::Tilde | O::Exclaim | O::Coawait => (true, false, false),
        O::Equal | O::Subscript | O::Call => (false, true, true),
        O::Arrow => (true, false, true),
        _ => (false, true, false),
    }
}

impl Sema<'_, '_> {
    /// Class `c` as clang prints a class declaration context in a
    /// diagnostic (`ak_declcontext`: the class's type): the
    /// injected-class-name `A<T>` of a pattern, else the class with its
    /// scope (`N::A<long>::C`).
    /// clang 22 follows `err_member_decl_does_not_match` naming a class
    /// with `note_defined_here` at the class (spec/sema.md §1.1); clang 19
    /// gives no note.
    pub(crate) fn with_class_defined_note(
        &self,
        d: kiln_diag::Diag,
        ctx: DeclId,
    ) -> kiln_diag::Diag {
        if self.clang_compat < 22
            || !matches!(self.kind_of(ctx).payload(), kiln_ast::decl::PayloadClass::Record)
        {
            return d;
        }
        let decl = self.ast.decls.get(ctx);
        let note = self
            .diag(DiagId::note_entity_defined_here, decl.loc())
            .arg(self.decl_name_str(decl.name()));
        d.with_note(note)
    }

    pub(crate) fn class_context_str(&mut self, c: DeclId) -> String {
        let t = self.this_class_type(c);
        let injected = t != self.tag_type(c);
        let names = crate::names::sema_names(self);
        let opts = kiln_ast::types::PrintOptions {
            // clang 22 scopes the injected class name too (`'N::A<T>'`).
            full_scope: !injected || self.clang_compat >= 22,
            ..kiln_ast::types::PrintOptions::SUGARED
        };
        format!("'{}'", kiln_ast::types::print_type(&self.ast.types, &names, t, opts))
    }
}

/// The attribute `n` (its `__` affixes removed) names, given whether it
/// was written as a standard (`std`), GNU (`gnu`) or `clang::` attribute;
/// `None` for an unknown or ignored one.
/// An attribute scope as clang normalizes it (`normalizeAttrScopeName`):
/// the reserved spellings `__gnu__` and `_Clang` name `gnu` and `clang`
/// (`[[__gnu__::__always_inline__]]` is `[[gnu::always_inline]]`).
pub(crate) fn norm_attr_scope(s: &str) -> &str {
    match s {
        "__gnu__" => "gnu",
        "_Clang" => "clang",
        _ => s,
    }
}

#[allow(clippy::too_many_lines, reason = "one arm per attribute spelling")]
pub(crate) fn attr_kind_of(
    n: &str,
    std: bool,
    gnu: bool,
    clang_scope: bool,
    syntax: AttrSyntax,
) -> Option<AttrKind> {
    let gnu_syntax = syntax == AttrSyntax::Gnu;
    Some(match (n, std, gnu) {
        // clang `WarnUnusedResult`: `[[nodiscard]]`, GNU
        // `warn_unused_result` and `[[clang::warn_unused_result]]` (WP-1837).
        ("nodiscard", true, _) | ("warn_unused_result", _, true) => AttrKind::NODISCARD,
        ("warn_unused_result", _, _) if clang_scope => AttrKind::NODISCARD,
        ("maybe_unused", true, _) => AttrKind::MAYBE_UNUSED,
        ("unused", _, true) => AttrKind::UNUSED,
        ("deprecated", _, _) => AttrKind::DEPRECATED,
        // WP-954: clang `Clang<"unavailable">`,
        // `Clang<"require_constant_initialization", 0>`, `Clang<"annotate">`.
        ("unavailable", _, _) if gnu_syntax || clang_scope => AttrKind::UNAVAILABLE,
        // WP-4306: clang `Clang<"availability">`.
        ("availability", _, _) if gnu_syntax || clang_scope => AttrKind::AVAILABILITY,
        ("require_constant_initialization", _, _) if gnu_syntax || clang_scope => {
            AttrKind::REQUIRE_CONSTANT_INIT
        }
        ("annotate", _, _) if gnu_syntax || clang_scope => AttrKind::ANNOTATE,
        ("noreturn", _, _) => AttrKind::NORETURN,
        ("fallthrough", _, _) => AttrKind::FALLTHROUGH,
        // clang `CXXAssume`: `CXX11<"", "assume">, Clang<"assume">`.
        ("assume", _, _) if std || gnu_syntax || clang_scope => AttrKind::ASSUME,
        ("likely", true, _) => AttrKind::LIKELY,
        ("unlikely", true, _) => AttrKind::UNLIKELY,
        ("no_unique_address", true, _) => AttrKind::NO_UNIQUE_ADDRESS,
        ("carries_dependency", true, _) => AttrKind::CARRIES_DEPENDENCY,
        ("indeterminate", true, _) => AttrKind::INDETERMINATE,
        ("aligned", _, true) => AttrKind::ALIGNED,
        ("alignas" | "_Alignas", _, _) if syntax == AttrSyntax::Keyword => AttrKind::ALIGNED, // not `[[alignas]]`
        ("packed", _, true) => AttrKind::PACKED,
        ("used", _, true) => AttrKind::USED,
        // `GCC<"noinline">, CXX11<"clang", "noinline">` (the clang
        // spelling is also a statement attribute, WP-813).
        ("noinline", _, _) if gnu || clang_scope => AttrKind::NOINLINE,
        ("always_inline", _, _) if gnu || clang_scope => AttrKind::ALWAYS_INLINE,
        ("gnu_inline", _, true) => AttrKind::GNU_INLINE,
        ("weak", _, true) => AttrKind::WEAK,
        // clang `Clang<"weak_import">` (WP-1745).
        ("weak_import", _, _) if gnu_syntax || clang_scope => AttrKind::WEAK_IMPORT,
        // clang `ParameterABIAttr`s: `Clang<"swift_context">` and its kin
        // (WP-1745).
        (
            "swift_context"
            | "swift_async_context"
            | "swift_error_result"
            | "swift_indirect_result",
            _,
            _,
        ) if gnu_syntax || clang_scope => AttrKind::SWIFT_PARAM_ABI,
        // clang `GCC<"weakref">`, `GCC<"alias">`, `GCC<"ifunc">` (an
        // ELF-only target attribute; every kiln target is ELF).
        ("weakref", _, true) => AttrKind::WEAKREF,
        ("alias", _, true) => AttrKind::ALIAS,
        ("ifunc", _, true) => AttrKind::IFUNC,
        // WP-803: clang `pass_object_size` / `pass_dynamic_object_size`
        // and `overloadable` (GNU and `clang::`).
        ("pass_object_size" | "pass_dynamic_object_size", _, _) if gnu_syntax || clang_scope => {
            AttrKind::PASS_OBJECT_SIZE
        }
        ("overloadable", _, _) if gnu_syntax || clang_scope => AttrKind::OVERLOADABLE,
        // clang `GCC<"section">`.
        ("section", _, true) => AttrKind::SECTION,
        // clang `GCC<"error">`, `GCC<"warning">` (`ErrorAttr`; WP-4308).
        ("error" | "warning", _, true) => AttrKind::ERROR,
        // clang `GNU<"analyzer_noreturn">`: no `[[...]]` spelling.
        ("analyzer_noreturn", _, _) if gnu_syntax => AttrKind::ANALYZER_NORETURN,
        // clang `GCC<"const">, GCC<"__const">`.
        ("const" | "__const", _, true) => AttrKind::CONST,
        ("pure", _, true) => AttrKind::PURE,
        ("cold", _, true) => AttrKind::COLD,
        ("hot", _, true) => AttrKind::HOT,
        ("naked", _, true) => AttrKind::NAKED,
        ("may_alias", _, true) => AttrKind::MAY_ALIAS,
        ("init_priority", _, true) => AttrKind::INIT_PRIORITY,
        // clang `GCC<"constructor">` / `GCC<"destructor">` (WP-807).
        ("constructor", _, true) => AttrKind::CONSTRUCTOR,
        ("destructor", _, true) => AttrKind::DESTRUCTOR,
        // clang `GCC<"cleanup">` (WP-807).
        ("cleanup", _, true) => AttrKind::CLEANUP,
        ("tls_model", _, true) => AttrKind::TLS_MODEL,
        ("returns_twice", _, true) => AttrKind::RETURNS_TWICE,
        // clang `Clang<"musttail">` on a return statement (WP-809).
        ("musttail", _, _) if gnu_syntax || clang_scope => AttrKind::MUSTTAIL,
        // clang `GCC<"transparent_union">`, C-only (WP-809).
        ("transparent_union", _, true) => AttrKind::TRANSPARENT_UNION,
        ("selectany", _, true) => AttrKind::SELECTANY,
        ("ms_struct", _, true) => AttrKind::MS_STRUCT,
        ("gcc_struct", _, true) => AttrKind::GCC_STRUCT,
        // clang `GCC<"common">`, rejected in C++ (WP-807).
        ("common", _, true) => AttrKind::COMMON,
        // clang `Clang<"internal_linkage">` (WP-807).
        ("internal_linkage", _, _) if gnu_syntax || clang_scope => AttrKind::INTERNAL_LINKAGE,
        ("visibility", _, true) => AttrKind::VISIBILITY,
        // clang `Clang<"type_visibility">`.
        ("type_visibility", _, _) if gnu_syntax || clang_scope => AttrKind::TYPE_VISIBILITY,
        ("nonnull", _, true) => AttrKind::NONNULL,
        ("returns_nonnull", _, true) => AttrKind::RETURNS_NONNULL,
        // clang `Clang<"optnone">` / `Clang<"minsize">` spellings:
        // `__attribute__((x))` and `[[clang::x]]`, not `[[gnu::x]]`.
        ("optnone", _, _) if gnu_syntax || clang_scope => AttrKind::OPTNONE,
        ("minsize", _, _) if gnu_syntax || clang_scope => AttrKind::MINSIZE,
        // clang `Clang<"disable_tail_calls">` (WP-682).
        ("disable_tail_calls", _, _) if gnu_syntax || clang_scope => AttrKind::DISABLE_TAIL_CALLS,
        // clang `Clang<"no_builtin">` (WP-808).
        ("no_builtin", _, _) if gnu_syntax || clang_scope => AttrKind::NO_BUILTIN,
        ("uninitialized", _, _) if gnu_syntax || clang_scope => AttrKind::UNINITIALIZED,
        // clang `Clang<"trivial_abi">`.
        ("trivial_abi", _, _) if gnu_syntax || clang_scope => AttrKind::TRIVIAL_ABI,
        ("flag_enum", _, gnu) if gnu || clang_scope => AttrKind::FLAG_ENUM,
        ("enum_extensibility", _, gnu) if gnu || clang_scope => AttrKind::ENUM_EXTENSIBILITY,
        ("preferred_name", _, gnu) if gnu || clang_scope => AttrKind::PREFERRED_NAME,
        ("coro_only_destroy_when_complete", _, gnu) if gnu || clang_scope => {
            AttrKind::CORO_ONLY_DESTROY_WHEN_COMPLETE
        }
        ("malloc", _, true) => AttrKind::MALLOC,
        ("alloc_size", _, true) => AttrKind::ALLOC_SIZE,
        ("alloc_align", _, true) => AttrKind::ALLOC_ALIGN,
        // clang `Clang<"ext_vector_type">` from clang 22 (the caller
        // filters the `clang::` spelling below it); `GNU` before.
        ("ext_vector_type", _, _) if gnu_syntax || clang_scope => AttrKind::EXT_VECTOR_TYPE,
        ("vector_size", _, true) => AttrKind::VECTOR_SIZE,
        ("mode", _, true) => AttrKind::MODE,
        // clang `Clang<"neon_vector_type">` / `Clang<"neon_polyvector_type">`.
        ("neon_vector_type", _, _) if gnu_syntax || clang_scope => AttrKind::NEON_VECTOR_TYPE,
        ("neon_polyvector_type", _, _) if gnu_syntax || clang_scope => {
            AttrKind::NEON_POLYVECTOR_TYPE
        }
        // clang `GNU<"arm_sve_vector_bits">` (WP-810).
        ("arm_sve_vector_bits", _, _) if gnu_syntax => AttrKind::ARM_SVE_VECTOR_BITS,
        ("using_if_exists", _, true) => AttrKind::USING_IF_EXISTS,
        ("abi_tag", _, true) => AttrKind::ABI_TAG,
        // clang `GNU<"enable_if">`: no `[[...]]` spelling.
        ("enable_if", _, _) if gnu_syntax => AttrKind::ENABLE_IF,
        // clang `GNU<"diagnose_if">`: likewise.
        ("diagnose_if", _, _) if gnu_syntax => AttrKind::DIAGNOSE_IF,
        ("using_if_exists", _, _) if clang_scope => AttrKind::USING_IF_EXISTS,
        ("exclude_from_explicit_instantiation", _, gnu) if gnu || clang_scope => {
            AttrKind::EXCLUDE_FROM_EXPLICIT_INSTANTIATION
        }
        ("format", _, true) => AttrKind::FORMAT,
        ("nothrow", _, true) => AttrKind::NOTHROW,
        // clang `GCC<"target">`.
        ("target", _, true) => AttrKind::TARGET,
        // WP-630: clang `GCC<"nodebug">` and `Clang<"min_vector_width">`.
        ("nodebug", _, true) => AttrKind::NODEBUG,
        // clang `GCC<"artificial">` (WP-789).
        ("artificial", _, true) => AttrKind::ARTIFICIAL,
        // clang `GCC<"retain">` (WP-805).
        ("retain", _, true) => AttrKind::RETAIN,
        // clang `Clang<"no_destroy">` / `Clang<"always_destroy">` (WP-805).
        ("no_destroy", _, _) if gnu_syntax || clang_scope => AttrKind::NO_DESTROY,
        ("always_destroy", _, _) if gnu_syntax || clang_scope => AttrKind::ALWAYS_DESTROY,
        ("min_vector_width", _, _) if gnu_syntax || clang_scope => AttrKind::MIN_VECTOR_WIDTH,
        _ => return None,
    })
}

impl Sema<'_, '_> {
    /// Whether `ty` is `__fp16` and the target passes no half values in
    /// parameters or return values (clang `allowHalfArgsAndReturns`:
    /// true on `AArch64`, false on x86-64).
    pub(crate) fn is_fp16_arg_disallowed(&self, ty: QualType) -> bool {
        self.abi.triple.arch == kiln_abi::target::Arch::X86_64
            && self.ast.types.canonical(ty).ty() == QualType::HALF.ty()
    }
}

/// The deduction form of a variable's initializer `init`: its items (a
/// braced list's elements), the form, and a braced list's `{`.
fn auto_init_items(
    init: &Initializer,
    direct: bool,
) -> (Vec<Option<ExprId>>, crate::templ::auto::AutoInit, Option<Loc>) {
    use crate::templ::auto::{AutoInit, auto_list_items};
    match init {
        Initializer::Expr(e) => (vec![Some(*e)], AutoInit::Expr, None),
        Initializer::Paren(es, ..) => {
            (es.iter().copied().map(Some).collect(), AutoInit::Paren, None)
        }
        Initializer::List(l) if direct => {
            (auto_list_items(l, false), AutoInit::DirectList, Some(l.lbrace))
        }
        Initializer::List(l) => (auto_list_items(l, true), AutoInit::CopyList, Some(l.lbrace)),
    }
}

/// The first of the cv-qualifiers and ref-qualifier written on function
/// declarator `d` (clang points its qualifier errors there).
pub(crate) fn first_fn_qual_loc(d: &Declarator) -> Option<Loc> {
    d.fn_qual_locs.iter().flatten().min().copied()
}

impl Sema<'_, '_> {
    /// The `register` storage class specifier at `loc` in C++ ([dcl.stc];
    /// clang `ActOnVariableDeclarator`): removed in C++17, accepted as an
    /// extension that is an error by default (`-Wregister`); deprecated in
    /// C++11 and C++14 (`-Wdeprecated-register`, a warning); valid before.
    fn register_storage_diag(&mut self, loc: Loc) {
        if self.is_c() || self.std < kiln_lex::Std::Cxx11 {
            return;
        }
        let id = if self.std >= kiln_lex::Std::Cxx17 {
            DiagId::sema_register_storage_class
        } else {
            DiagId::sema_deprecated_register
        };
        self.emit(self.diag(id, loc));
    }
}

/// Whether `op` names an allocation or deallocation function
/// ([basic.stc.dynamic.general]/2): `operator new`, `new[]`, `delete` or
/// `delete[]`.
fn is_global_alloc_op(op: Option<OverloadedOperator>) -> bool {
    matches!(
        op,
        Some(
            OverloadedOperator::New
                | OverloadedOperator::ArrayNew
                | OverloadedOperator::Delete
                | OverloadedOperator::ArrayDelete
        )
    )
}

/// Whether two [`NameClass`] results agree on their syntactic kind for
/// lookahead disambiguation across multiple specializations of a member class.
fn same_name_class_kind(a: NameClass, b: NameClass) -> bool {
    matches!(
        (a, b),
        (NameClass::Type(..), NameClass::Type(..))
            | (NameClass::TypeTemplate(_), NameClass::TypeTemplate(_))
            | (NameClass::VarTemplate(_), NameClass::VarTemplate(_))
            | (NameClass::FunctionTemplate(_), NameClass::FunctionTemplate(_))
            | (NameClass::Value(_), NameClass::Value(_))
    )
}
