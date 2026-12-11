//! Key scopes of the written-reference table's substitution keys
//! (spec/ast.md §18.14.3, WP-3540).
//!
//! A key scope is the transient record of one substitution of a template
//! pattern in progress (a partial specialization match, a satisfaction
//! check, a default template argument, an alias template) with concrete
//! arguments. It is opened where the substitution's frame gets its
//! arguments and closed where its outcome is known. While it is the
//! innermost row target ([`Sema::written_row_keys`]) the rows of the
//! dependent names its substitution resolves go to its private buffer;
//! at a completed close the buffer is committed as the key's rows, once
//! per identity, and on failure it is dropped. A scope opened for an
//! identity already committed, or already open further out, records
//! nothing (`Skip`): the first completed run's rows are the key's.
//!
//! With `-fkiln-written-ref-keys` off every entry point returns after one
//! bool test, and the scope stack, its pool and the table stay empty.
//!
//! The substitution sites open their scopes kind by kind (§18.14.3):
//! partial specialization matching (`templ/order.rs`) is the first. A
//! scope also holds its key's root (§18.14.10), set once by the site and
//! committed with the rows.

use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, Defaulted, DefinitionBits, EnumData};
use kiln_ast::expr::{BinaryOp, CastKind, ExprKind, TraitKind, TypeTrait, UnaryOp};
use kiln_ast::ids::ListId;
use kiln_ast::names::DeclName;
use kiln_ast::templates::{PatternMemInitArgs, PatternMemInitId, SpecKind};
use kiln_ast::types::{ArgView, ExcSpec, Nns, NoexceptValue, TemplateArg, TypeFlags, TypeView};
use kiln_ast::written_refs::{
    AttemptOwner, CallerEvent, DeduceRegion, DeduceRegions, DeductionExtra, DeductionStep,
    DependentLookupKind, ExtentChargeEvent, FailReason, InstReach, OuterBoundEntry, PatternNode,
    PlaceIncomplete, QualLink, REF_DEPENDENT, REF_UNRESOLVED, ROUTES_COMPLETE, RegionPart,
    RootSlot, RouteSetId, SPEC_BUILTIN, SPEC_DEAD, SUBST_DEPENDENT, SUBST_EXPANDED,
    SUBST_NO_ACCOUNT, SUBST_UNACCOUNTED_MAX, ScopeRef, SelectionPlace, SpecMiss, SpecMissFrame,
    SpecRefId, SpecUnkeyedKind, SubstAccountCommit, SubstDelegation, SubstFail, SubstKeyId,
    SubstKind, SubstOutcome, SubstRef, TokenLessId, WrittenRefId, WrittenRefs,
};
use kiln_ast::{ArgListId, Ast, DeclId, ExprId, NnsId, QualType, RawId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::performer::{Performer, SiteKind};
use crate::templ::concepts::AtomKey;
use crate::templ::stack::FrameKind;

fn accounts_for_dependent_values(kind: SubstKind) -> bool {
    matches!(
        kind,
        SubstKind::Satisfaction
            | SubstKind::PartialMatch
            | SubstKind::DefaultArg
            | SubstKind::NttpType
            | SubstKind::BaseClause
            | SubstKind::VarInit
            | SubstKind::ConstexprBody
    )
}

/// Kinds whose constant evaluations the evaluation hook accounts
/// (`note_key_constexpr_eval`). An Alias key counts these misses but not
/// the row-based value accounting of the other kinds (WP-4649).
fn charges_constant_evaluation(kind: SubstKind) -> bool {
    accounts_for_dependent_values(kind) || kind == SubstKind::Alias
}

/// The closed transparent whitelist of the constant-evaluation root walk
/// (H5, spec/ast.md §18.14.11, WP-5026): node kinds descended without a
/// charge. Every other kind is listed with its own rule or charges.
fn is_transparent_eval_kind(kind: ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::IntegerLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::StringLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::ImaginaryLiteral
            | ExprKind::EmbedExpr
            | ExprKind::GNUNullExpr
            | ExprKind::ParenExpr
            | ExprKind::ParenListExpr
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::CXXRewrittenBinaryOperator
            | ExprKind::ImplicitCastExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::InitListExpr
            | ExprKind::ImplicitValueInitExpr
            | ExprKind::DesignatedInitExpr
            | ExprKind::DesignatedInitUpdateExpr
            | ExprKind::NoInitExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::CXXParenListInitExpr
            | ExprKind::ArrayInitLoopExpr
            | ExprKind::ArrayInitIndexExpr
            | ExprKind::CXXStdInitializerListExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::OpaqueValueExpr
            | ExprKind::ConstantExpr
            | ExprKind::SubstNonTypeTemplateParmExpr
            | ExprKind::SizeOfPackExpr
            | ExprKind::ConceptSpecializationExpr
            | ExprKind::CXXThisExpr
            | ExprKind::ChooseExpr
            | ExprKind::GenericSelectionExpr
    )
}

/// How a key accounts for an evaluated read of a variable template
/// specialization's initializer.
enum VarInitAccount {
    /// No account needed: not a variable template specialization, an
    /// explicit specialization, a non-dependent initializer, or a pure own
    /// expression of the key's arguments.
    Complete,
    /// Link this delegation: the Satisfaction key of a concept-id
    /// initializer, or the variable's own `VarInit` key (WP-4996).
    Delegate(SubstDelegation),
    /// Charge one miss.
    Charge,
}

fn is_pure_type_trait(trait_kind: TypeTrait) -> bool {
    matches!(
        trait_kind,
        TypeTrait::IsSame
            | TypeTrait::IsVoid
            | TypeTrait::IsNullptr
            | TypeTrait::IsIntegral
            | TypeTrait::IsFloatingPoint
            | TypeTrait::IsArithmetic
            | TypeTrait::IsArray
            | TypeTrait::IsBoundedArray
            | TypeTrait::IsUnboundedArray
            | TypeTrait::IsPointer
            | TypeTrait::IsLvalueReference
            | TypeTrait::IsRvalueReference
            | TypeTrait::IsReference
            | TypeTrait::IsMemberPointer
            | TypeTrait::IsMemberFunctionPointer
            | TypeTrait::IsMemberObjectPointer
            | TypeTrait::IsEnum
            | TypeTrait::IsUnion
            | TypeTrait::IsClass
            | TypeTrait::IsFunction
            | TypeTrait::IsFundamental
            | TypeTrait::IsCompound
            | TypeTrait::IsObject
            | TypeTrait::IsScalar
            | TypeTrait::IsConst
            | TypeTrait::IsVolatile
            | TypeTrait::IsSigned
            | TypeTrait::IsUnsigned
    )
}

/// The builtin type-trait families of spec/ast.md §18.14.11 (WP-5033;
/// `docs/design/wp-5033-trait-extents.md` §1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TraitFamily {
    /// Structural and qualifier traits: proved outright
    /// ([`is_pure_type_trait`]).
    Pure,
    /// T1: reads the operand classes' completions (bits, bases, fields,
    /// layout) and, for some, their selected special members or `==`.
    ClassProperty,
    /// T2: builds an operation on `declval` operands and runs overload
    /// resolution, access and deletedness on it.
    Operation,
    /// T3: charged as an unproved unevaluated form.
    Charged,
}

/// The family of builtin trait `t` (a closed list: a trait not named here
/// charges).
pub(crate) fn trait_family(t: TypeTrait) -> TraitFamily {
    use TypeTrait as T;
    if is_pure_type_trait(t) {
        return TraitFamily::Pure;
    }
    match t {
        T::HasTrivialAssign
        | T::HasTrivialDefaultConstructor
        | T::HasTrivialCopy
        | T::HasTrivialDestructor
        | T::HasTrivialMoveAssign
        | T::HasTrivialMoveConstructor
        | T::HasUniqueObjectRepresentations
        | T::HasVirtualDestructor
        | T::IsAbstract
        | T::IsAggregate
        | T::IsDestructible
        | T::IsEmpty
        | T::IsFinal
        | T::IsLiteral
        | T::IsLiteralType
        | T::IsNothrowDestructible
        | T::IsPod
        | T::IsPolymorphic
        | T::IsReferenceable
        | T::IsScopedEnum
        | T::IsStandardLayout
        | T::IsTrivial
        | T::IsTriviallyCopyable
        | T::IsTriviallyDestructible
        | T::IsTriviallyEqualityComparable
        | T::IsTriviallyRelocatable
        | T::CanPassInRegs
        | T::IsBitwiseCloneable
        | T::IsImplicitLifetime
        | T::IsCppTriviallyRelocatable
        | T::IsBaseOf
        | T::IsVirtualBaseOf => TraitFamily::ClassProperty,
        T::IsConstructible
        | T::IsNothrowConstructible
        | T::IsTriviallyConstructible
        | T::IsAssignable
        | T::IsNothrowAssignable
        | T::IsTriviallyAssignable
        | T::IsConvertible
        | T::IsConvertibleTo
        | T::IsNothrowConvertible
        | T::IsInvocable
        | T::IsNothrowInvocable
        | T::ReferenceBindsToTemporary
        | T::ReferenceConstructsFromTemporary
        | T::ReferenceConvertsFromTemporary
        | T::HasNothrowAssign
        | T::HasNothrowConstructor
        | T::HasNothrowCopy
        | T::HasNothrowMoveAssign
        | T::LtSynthesizesFromSpaceship
        | T::LeSynthesizesFromSpaceship
        | T::GtSynthesizesFromSpaceship
        | T::GeSynthesizesFromSpaceship => TraitFamily::Operation,
        // `IsCompleteType` (order-dependent), `StructuredBindingSize`
        // (reads `tuple_size`), `IsLayoutCompatible`,
        // `IsPointerInterconvertibleBaseOf`, `IsStructural`, and every
        // trait not listed.
        _ => TraitFamily::Charged,
    }
}

/// Whether trait `t` is accounted through the extents it reads (T1 / T2;
/// spec/ast.md §18.14.11, WP-5033).
pub(crate) fn trait_reads_extents(t: TypeTrait) -> bool {
    matches!(trait_family(t), TraitFamily::ClassProperty | TraitFamily::Operation)
}

/// How a builtin trait evaluated inside a variable's initialization read
/// scope is accounted (spec/ast.md §18.14.11, WP-5058).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum VarInitTraitRead {
    /// A structural or qualifier trait ([`is_pure_type_trait`]): reads no
    /// class definition; the gates are suspended while it is evaluated.
    Pure,
    /// Reads its operands' definitions (completion bits, bases, fields,
    /// layout, selected members) and what it forms on them: every operand
    /// is noted, so its subobject walk decides, and the gates note the
    /// rest.
    Operands,
    /// Reads what no read set stands for (`__is_complete_type`: where the
    /// unit completes a class): the variable is charged.
    Charge,
}

/// The [`VarInitTraitRead`] of trait `t`. The pure list and the operand
/// readers are explicit; any other trait, including one added later and
/// not yet classified, charges, so none can read complete by default.
pub(crate) fn var_init_trait_read(t: TypeTrait) -> VarInitTraitRead {
    use TypeTrait as T;
    match trait_family(t) {
        TraitFamily::Pure => VarInitTraitRead::Pure,
        TraitFamily::ClassProperty | TraitFamily::Operation => VarInitTraitRead::Operands,
        TraitFamily::Charged => match t {
            T::IsPointerInterconvertibleBaseOf
            | T::IsLayoutCompatible
            | T::IsStructural
            | T::StructuredBindingSize => VarInitTraitRead::Operands,
            _ => VarInitTraitRead::Charge,
        },
    }
}

/// The holder a non-dependent T1 / T2 trait was evaluated under (WP-5033
/// M1): a recording key scope (index, serial), an entity extent (serial) or
/// a deduction attempt (serial, default-argument part).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum HolderStamp {
    Key(u32, u32),
    Extent(u32),
    Attempt(u32, bool),
}

/// The subobject height past which the M2 operand walk charges (WP-5033
/// r2 F1, made a property of the class in r3).
const OPERAND_WALK_CAP: u32 = 16;

/// The node budget of one evaluation's body closure walk (spec/ast.md
/// §18.14.11, [`Sema::body_closure`]): the statements and expressions of
/// the bodies it reaches, each body once. Past it the evaluation charges.
const BODY_CLOSURE_BUDGET: usize = 4096;

/// A memoized M2 operand walk of a class (spec/ast.md §18.14.11, WP-5033
/// r3 F5), keyed by first declaration in `KeyScopes::operand_walks`. Both
/// are pure functions of the class's (fixed) subobject structure and of
/// `TemplState::extent_miss`, so a memo hit answers as a fresh walk would.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OperandWalk {
    /// A class of its subobject closure is in `extent_miss`, or its
    /// subobject height exceeds [`OPERAND_WALK_CAP`]. Permanent: classes
    /// only enter `extent_miss` (a removal of a memoized class clears the
    /// memo).
    Missed,
    /// No class of its subobject closure is in `extent_miss`; its
    /// subobject height. Every class of that closure has a `Clean` entry
    /// too, so a class with a `Clean` entry entering `extent_miss` drops
    /// every `Clean` entry ([`Sema::insert_extent_miss`]).
    Clean(u8),
}

/// One step of the M2 operand walk: whether the class reads a missed
/// completion, whether that answer is independent of the open extents
/// (memoizable), and its subobject height.
#[derive(Clone, Copy)]
struct WalkStep {
    missed: bool,
    cacheable: bool,
    height: u32,
}

/// An open trait read scope (spec/ast.md §18.14.11, WP-5055 §3.2): where
/// its reads start in `KeyScopes::class_reads`, the holder it drains to,
/// and whether the debug-only audit is armed for it.
#[derive(Clone, Copy)]
pub(crate) struct TraitReads {
    mark: usize,
    holder: HolderStamp,
    #[cfg(debug_assertions)]
    audited: bool,
}

/// An open read scope of a variable's initialization (spec/ast.md
/// §18.14.11, WP-5058): where its reads start in `KeyScopes::class_reads`.
/// Its drain is the variable's bit in `extent_miss`.
#[derive(Debug)]
pub struct VarInitReads {
    mark: usize,
}

/// Which set a lazily computed member fact records its miss in (WP-5033
/// M3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MemberFact {
    /// The member's declaration (an implicit special member, an inheriting
    /// constructor, an out-of-line defaulted comparison's deletedness):
    /// `TemplState::extent_miss`, probed where the member is a candidate.
    Declaration,
    /// A computed implicit or defaulted exception specification:
    /// `TemplState::exc_spec_miss`, read by the exception-specification
    /// proof.
    ExceptionSpec,
}

/// An open namespace-scope declaration extent
/// ([`Sema::act_on_start_namespace_decl`], spec/ast.md §18.14.11, WP-5062).
#[derive(Debug)]
struct NsDecl {
    me: MemberExtent,
    /// `extents.len()` with this extent open: it is the innermost one iff
    /// the length is this and it is not suspended.
    depth: u32,
    /// The lexical context the declaration adds its members to, and its
    /// last member before the declaration.
    ctx: DeclId,
    last: Option<DeclId>,
    /// Whether the extent had missed at the end of the decl-specifiers
    /// (a simple-declaration's): each declarator starts from it.
    head_missed: Option<bool>,
    /// At the current declarator's initializer: whether the extent had
    /// missed by then, and whether a use of the declarator's entity reads
    /// its initializer.
    at_init: Option<(bool, bool)>,
    /// Whether a declarator's own part missed.
    declarator_missed: bool,
    /// The declarators' entities, accounted at their ends.
    declarators: Vec<DeclId>,
    /// The extent while a function body that is not part of the
    /// declaration is parsed.
    suspended: Option<Extent>,
    /// The lambda-expressions in the current declarator's initializer
    /// whose bodies, under a written return type, missed while the
    /// extent had not: read by the declarator unless the lambda-expression
    /// is its whole initializer ([`Sema::ns_decl_release_lambda_body`]).
    lambda_bodies: Vec<ExprId>,
}

/// A memoized computation's account in progress
/// ([`Sema::begin_memo_account`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MemoAccount {
    seq: u64,
    probe: bool,
}

/// An open lazy member extent ([`Sema::begin_member_extent`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MemberExtent {
    active: bool,
    /// The unobservable exception-specification depth at the begin.
    saved_unobservable: u32,
    /// Whether the result is observed by the holder below.
    observed: bool,
}

impl MemberExtent {
    /// Whether the extent is open (substitution keys are on).
    pub(crate) const fn is_active(self) -> bool {
        self.active
    }
}

fn is_safe_builtin_cast(kind: CastKind, allow_dependent: bool) -> bool {
    matches!(
        kind,
        CastKind::NoOp
            | CastKind::LValueToRValue
            | CastKind::IntegralCast
            | CastKind::IntegralToBoolean
            | CastKind::BooleanToSignedIntegral
            | CastKind::IntegralToFloating
            | CastKind::FloatingToIntegral
            | CastKind::FloatingToBoolean
            | CastKind::FloatingCast
            | CastKind::NullToPointer
            | CastKind::NullToMemberPointer
            | CastKind::PointerToBoolean
            | CastKind::ToVoid
    ) || (allow_dependent && kind == CastKind::Dependent)
}

/// Per-check step budget for dependent base-chain purity walks.
const PURITY_STEP_LIMIT: u32 = 4096;

/// Depth and step limits of one WP-5061 R3 recorded-typedef walk; a walk
/// that reaches either fails closed.
const R3_DEPTH_LIMIT: u32 = 32;
const R3_STEP_LIMIT: u32 = 1024;

/// One step of an R3 walk at `depth`: `false` once a limit is reached.
fn r3_tick(steps: &std::cell::Cell<u32>, depth: u32) -> bool {
    let n = steps.get();
    steps.set(n.saturating_add(1));
    depth <= R3_DEPTH_LIMIT && n < R3_STEP_LIMIT
}

/// Transient per-TU memoization for dependent base-chain purity checks
/// (not serialized; zero allocation while keys are off).
#[derive(Debug, Default)]
struct PurityCache {
    partials_count: usize,
    pattern_base_impure: FxHashMap<DeclId, bool>,
    dep_type: FxHashMap<QualType, bool>,
    class_template: FxHashMap<DeclId, bool>,
    template_member: FxHashMap<(DeclId, Symbol), bool>,
}

impl PurityCache {
    fn sync(&mut self, partials_count: usize) {
        if self.partials_count != partials_count {
            self.partials_count = partials_count;
            self.pattern_base_impure.clear();
            self.dep_type.clear();
            self.class_template.clear();
            self.template_member.clear();
        }
    }
}

/// Active recursion state and step budget for one top-level purity walk.
#[derive(Default)]
struct PurityWalk {
    steps: u32,
    tainted: bool,
    active_dep_types: FxHashSet<QualType>,
    active_class_templates: FxHashSet<DeclId>,
    active_template_members: FxHashSet<(DeclId, Symbol)>,
    active_records: FxHashSet<(DeclId, Symbol)>,
}

impl PurityWalk {
    fn tick(&mut self) -> bool {
        if self.steps >= PURITY_STEP_LIMIT {
            self.tainted = true;
            return false;
        }
        self.steps += 1;
        true
    }
}

/// An open key scope: its index on the scope stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeyScopeId(pub(crate) u32);

/// Whether a scope records rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyMode {
    /// The first run of its identity: rows go to its buffer.
    Record,
    /// The identity is committed, or open further out: nothing recorded.
    Skip,
}

/// Why key scopes are suspended (WP-4245 §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SuspendKind {
    /// Partial ordering or other speculative trial: silences recording and
    /// marks nothing.
    Trial,
    /// Empty pack expansion sweep (`Substituter::sweep_empty`): silences row
    /// recording and positively marks visited entries as not-reached.
    EmptySweep,
}

/// Append-only per-scope accounting events (truncatable on pack-probe discard;
/// WP-4245 §3.1, D8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScopeEvent {
    /// `written_row_keys` was invoked for this entry on the active recording scope.
    Reach(WrittenRefId),
    /// A qualifying keyed row was pushed for this entry (counted before dedup).
    Credit(WrittenRefId),
    /// Ordinary twin of a bound row whose mark depends on key commit.
    Twin(SpecRefId, SpecUnkeyedKind),
    /// A token-less row held by the template whose mark or maker depends
    /// on key commit (§18.14.12).
    TokenLessTwin(TokenLessId, SpecUnkeyedKind),
    /// An overload set for this entry was deferred to `subst.pending`.
    Defer(WrittenRefId),
    /// Positively marked not-reached (e.g. `EmptySweep`).
    NotReached(WrittenRefId),
    /// Multi-element pack expansion saw this entry in some element(s) and
    /// missed it in at least one other element (WP-4245 D8).
    ReachShort(WrittenRefId),
    /// Constant evaluation can read a dependent body or initializer here.
    ConstexprLookup(ExprId),
    /// The name whose lookup failed in a discarded substitution.
    FailedLookup(WrittenRefId),
    /// A dependent entry whose lookup succeeded, then failed access, call
    /// arity, or single-candidate overload checks in a discarded substitution.
    FailedSite(WrittenRefId),
    /// A child substitution at this delegation index failed and committed or
    /// matched a failed attempt key.
    FailedChild(u32),
}

/// How an attempt-capable key scope ended.
#[derive(Clone, Copy, Debug)]
pub(crate) enum CloseKind<'a> {
    /// The substitution completed with `Substituted` or `Unsatisfied`.
    Completed(SubstOutcome),
    /// The substitution failed in SFINAE and may commit a `Failed` attempt key.
    Failed { reason: FailReason, reached: &'a [WrittenRefId], stable: bool },
    /// The scope was aborted for a non-semantic reason (canonical-root replay
    /// failure, hard error, depth limit, or unwinding): never commits and never
    /// marks an existing key diverged.
    Aborted,
}

/// How a function template `Deduction` key scope ended (spec/ast.md §18.14.12).
#[derive(Clone, Copy, Debug)]
pub(crate) enum DeductionClose<'a> {
    /// Specialization formed: commit nothing (the specialization keeps its rows).
    Succeeded,
    /// Aborted (depth limit, invalid body, unwinding): commit nothing.
    Aborted,
    /// Substitution failed in SFINAE.
    Failed {
        args: ArgListId,
        step: DeductionStep,
        explicit_count: usize,
        index: usize,
        reason: FailReason,
        reached: &'a [WrittenRefId],
        stable: bool,
        memo_spec: Option<DeclId>,
    },
    /// Recorded steps substituted without failure, then rejected by deduction,
    /// arity, or conversion against the call.
    Rejected {
        args: ArgListId,
        step: DeductionStep,
        explicit_count: usize,
        index: usize,
        reached: &'a [WrittenRefId],
        stable: bool,
        memo_spec: Option<DeclId>,
    },
}

#[derive(Clone, Copy, Debug)]
enum AccountPrefix {
    Full,
    UpToFailure(Option<WrittenRefId>),
}

/// Snapshot of an open recording key scope before a pack probe, allowing O(1)
/// truncation when the probe finds a pack and is discarded (WP-4245 §3.1).
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyScopeMark {
    index: u32,
    serial: u32,
    rows_len: usize,
    concrete_dedup_hits: u32,
    events_len: usize,
    delegations_len: usize,
    pending_len: usize,
    call_args_len: usize,
    misses: u16,
    undelivered_misses: u32,
    given_len: usize,
}

/// The reach of an instantiation frame whose caller events a reuse replays
/// (§18.9.3, WP-4987): a class (or member class) or variable template
/// specialization's definition, an initializer, or a function definition.
fn inst_reach_of(kind: FrameKind) -> Option<InstReach> {
    match kind {
        FrameKind::ClassInstantiation
        | FrameKind::MemberClass
        | FrameKind::VarTemplateInstantiation => Some(InstReach::Definition),
        FrameKind::VarTemplateInit | FrameKind::StaticDataMember => Some(InstReach::Initializer),
        FrameKind::FunctionSpec | FrameKind::MemberFunction => Some(InstReach::Body),
        _ => None,
    }
}

/// Evidence from a deduction for a call in a key's region that has no key
/// of its own: an omitted function-template default (committed to the
/// caller only when the deduction is accepted) and the callee's
/// substituted signature (committed either way, WP-5018).
#[derive(Debug)]
struct DeducedDefaultAttempt {
    caller: KeyScopeMark,
    depth: usize,
    missed: bool,
    /// The callee's substituted signature evaluated an operand no
    /// written proof covers (WP-5018): charged to the caller whether the
    /// deduction is accepted or rejected.
    signature_missed: bool,
    delegations: Vec<SubstDelegation>,
    /// The holder serial of this attempt (WP-5033 M1).
    serial: u32,
}

/// An open entity extent (class specialization completion, member class
/// completion, function specialization signature/explicit-specifier
/// declaration, or variable specialization declaration; spec/ast.md
/// §18.14.11, WP-5026).
#[derive(Debug)]
struct Extent {
    depth: u32,
    const_eval_depth: u32,
    entity: DeclId,
    missed: bool,
    /// The holder serial of this extent (WP-5033 M1).
    serial: u32,
    /// A `constexpr` function's body extent (spec/ast.md §18.14.11): it
    /// records what the body reads, not what its evaluations' walks deny.
    body: bool,
    /// Keyed substitutions the extent relied on whose verdict was not
    /// final yet (a target not committed, a cycle): resolved when the
    /// extent ends, an uncertified one charging it (rule K).
    pending: Vec<SubstDelegation>,
}

/// The innermost holder of an extent-accounting event as taken at the
/// event (H1, §18.14.11): applied then, or later by a deferred base-choice
/// read ([`BaseChoiceRead`]) while it is still open.
#[derive(Clone, Copy, Debug)]
struct ChargeTarget {
    holder: ExtentHolder,
    /// The holder's index in its stack (key scopes, extents or attempts).
    index: usize,
    /// The holder's serial (key scope, extent or attempt); `u32::MAX` for
    /// a holder that takes no charge.
    serial: u32,
    /// An `Attempt` holder charges the deduced default (else the
    /// signature).
    in_default: bool,
    /// A non-value `static_assert` suppresses the charge.
    suppressed: bool,
}

/// A class member search that went through `class`'s base-specifiers
/// (spec/ast.md §18.14.11), queued by [`Sema::note_base_choice_reads`]
/// (class member lookup takes `&self`) and applied by
/// [`Sema::drain_base_choice_reads`] before any holder it names closes.
#[derive(Clone, Copy, Debug)]
struct BaseChoiceRead {
    /// The class whose base-specifier choice was read, or (`member`) the
    /// member whose own bit was read.
    class: DeclId,
    /// A class member lookup found `class`, a member whose own bit is set
    /// (rule M): the read charges, decided at the lookup.
    member: bool,
    /// The innermost holder at the lookup.
    target: ChargeTarget,
    /// The charge counts in the unit's statistics.
    counted: bool,
    /// The key scope that owns the rows recorded now, with its serial: when
    /// it records the delegation to `class`'s `BaseClause` key by the time
    /// the read is applied, the read is accounted through that edge.
    owner: Option<(KeyScopeId, u32)>,
}

/// On-demand instantiation parts governed by Rule X2 (§18.14.11, WP-5026).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum OnDemandPart {
    /// Function body reached by constant evaluation or on-demand instantiation.
    Body,
    /// Function body reached to deduce a placeholder return type.
    ReturnTypeDeduction,
    /// Variable or static data member initializer reached by evaluation or instantiation.
    Initializer,
    /// Variable or static data member initializer reached to deduce a placeholder/unknown-bound type.
    VarTypeDeduction,
    /// Function default argument expression.
    DefaultArg,
    /// Default member initializer (NSDMI).
    DefaultMemberInit,
    /// Exception specification.
    ExceptionSpec,
    /// Member enumeration definition / enumerator value.
    Enum,
    /// Annotation instantiation.
    Annotation,
}

/// Innermost holder of an extent-accounting event (§18.14.11, H1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExtentHolder {
    Key(KeyScopeId),
    Extent,
    Attempt,
    Repeat,
    Blocked,
    None,
}

/// On-demand instantiation frame kinds governed by Rule X2 (H1 step 3).
#[inline]
pub(crate) fn is_on_demand_frame_kind(k: FrameKind) -> bool {
    matches!(
        k,
        FrameKind::MemberFunction
            | FrameKind::FunctionSpec
            | FrameKind::ExceptionSpec
            | FrameKind::StaticDataMember
            | FrameKind::VarTemplateInit
            | FrameKind::Nsdmi
            | FrameKind::DefaultFunctionArg
            | FrameKind::Enum
            | FrameKind::Annotation
    )
}

/// Evidence carried with a cached atomic constraint answer.
#[derive(Debug)]
pub(crate) struct KeyedAtom {
    pub(crate) root: RootSlot,
    rows: Vec<SubstRef>,
    events: Vec<ScopeEvent>,
    delegations: Vec<SubstDelegation>,
    misses: u16,
}

#[derive(Default)]
struct KeyAccount {
    unaccounted: u16,
    foreign: u16,
    not_reached: Vec<WrittenRefId>,
    reach_short: Vec<WrittenRefId>,
    silent: bool,
    after_failure: Vec<WrittenRefId>,
}

/// A `Skip` repeat of a previously committed failed attempt whose shadow-recorded
/// rows or delegations disagreed with the committed key without tripping the
/// production `Skip` divergence check (WP-4670 PR 5; reported under
/// `KILN_VERIFY_WRITTEN_REFS=1` without failing valid code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowFailedRepeat {
    /// The committed failed key whose identity was repeated.
    pub key: SubstKeyId,
    /// The substitution kind (`PartialMatch`, `Alias`, or `DefaultArg`).
    pub kind: SubstKind,
    /// The key's template declaration (first declaration).
    pub template: DeclId,
    /// True when the shadow repeat's buffered rows differed from the committed key.
    pub rows_differ: bool,
    /// True when the shadow repeat's buffered delegations differed from the committed key.
    pub delegations_differ: bool,
}

/// Verifier-only record of a discarded attempt's reached occurrences so
/// `report_written_ref_faults` can verify full coverage and absence of spurious
/// `SpecMiss` rows (WP-4670 PR 5).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CarriedLookupCheck {
    pub(crate) entry: WrittenRefId,
    /// Pre-order node id of the `attempt_carry_mark` call: sibling carries on
    /// one AST node share `node_id`, while strictly nested child nodes carry a
    /// strictly greater `node_id` and appear earlier in post-order
    /// `carried_lookups`.
    pub(crate) node_id: u32,
    pub(crate) bound: u32,
    pub(crate) recorded: u32,
}

/// A failed deduction or partial specialization match that is neither
/// committed as a key nor charged to an enclosing key (verifier-only,
/// WP-4979).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DroppedAttempt {
    /// `Deduction` or `PartialMatch`.
    pub(crate) kind: SubstKind,
    /// The function template or partial specialization (first declaration).
    pub(crate) template: DeclId,
    /// Where the attempt was made.
    pub(crate) loc: Loc,
}

#[derive(Debug)]
pub(crate) struct FailedAttemptCheck {
    pub(crate) owner: DeclId,
    pub(crate) key: Option<SubstKeyId>,
    pub(crate) occurrences: Vec<WrittenRefId>,
    pub(crate) covered: Vec<(SubstKeyId, WrittenRefId)>,
    pub(crate) missed_locs: Vec<Loc>,
    pub(crate) carried_bound_quals: Vec<WrittenRefId>,
    pub(crate) carried_lookups: Vec<CarriedLookupCheck>,
}

/// One substitution in progress (§18.14.3).
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent per-scope repeat flags")]
pub(crate) struct KeyScope {
    pub(crate) kind: SubstKind,
    /// The template (first declaration) the key names.
    pub(crate) template: DeclId,
    /// The exact matched declaration (equals `template` except for a
    /// redeclaration of a partial specialization).
    pub(crate) region_decl: DeclId,
    /// The canonical arguments.
    pub(crate) args: ArgListId,
    /// A `DefaultArg`'s parameter (raw), else 0: part of the identity.
    pub(crate) extra: u32,
    /// A `PartialMatch`'s deduced argument list (the key's payload).
    pub(crate) payload: Option<ArgListId>,
    /// The instantiation frame that owns the scope (its index), or
    /// `u32::MAX` when none was on the stack.
    pub(crate) frame: u32,
    /// The declaration context at the open: a context built inside the
    /// substitution other than this one is a pattern of its own
    /// ([`Sema::written_ctx_dependent`]).
    pub(crate) home_ctx: DeclId,
    pub(crate) mode: KeyMode,
    /// A definition-time default substitution with dependent prior arguments.
    dependent_args: bool,
    /// Verifier-only shadow recording of a `Skip` repeat of a committed
    /// dependent-argument identity (WP-4815): checks repeated rows/root
    /// without bumping parse-local census counters.
    shadow_dependent: bool,
    /// Verifier-only shadow recording of a `Skip` repeat of a committed failed
    /// identity (WP-4670 PR 5): buffers rows/delegations to compare against the
    /// committed key at close without altering production `WrittenRefs` state.
    shadow_failed: bool,
    deferred_parent: Option<KeyScopeId>,
    /// A name of the pattern failed to resolve: the substitution fails.
    pub(crate) poisoned: bool,
    /// The error count at the open: an error diagnosed inside the scope
    /// keeps the key from being committed.
    pub(crate) errors: u32,
    /// Tells the scope from a later one at the same index.
    pub(crate) serial: u32,
    /// Key-scoped concrete resolution misses while this scope recorded (§2.4).
    pub(crate) misses: u16,
    /// Deduplicated concrete qualifying row writes absorbed by `rows` so Check 5
    /// can count concrete keyed rows directly from the row store (WP-4761 F1).
    pub(crate) concrete_dedup_hits: u32,
    /// The rows, in the order the substitution reached the names.
    pub(crate) rows: Vec<SubstRef>,
    /// The key's root (§18.14.10), set once by the opening site.
    pub(crate) root: Vec<RootSlot>,
    /// Append-only accounting events (reaches, credits, not-reached, reach-short).
    pub(crate) events: Vec<ScopeEvent>,
    /// Explicit sub-substitution delegations run by this scope (WP-4245 D1a).
    pub(crate) delegations: Vec<SubstDelegation>,
    /// Lazy O(1) dedup index for `delegations`, populated once
    /// `delegations.len() >= 16` (WP-4999).
    delegation_set: FxHashSet<SubstDelegation>,
    /// Overload-set expressions deferred under this scope (for probe rollback).
    pub(crate) pending_exprs: Vec<ExprId>,
    /// The argument count of each unqualified call resolved under this scope
    /// whose callee is a keyed row's entry, as `(entry, count)` (WP-4997):
    /// what [`Sema::repeat_rows_equal`] reads to discard a newly visible
    /// candidate by arity. A discarded pack probe truncates it with the rows.
    call_args: Vec<(WrittenRefId, u32)>,
    /// In `Skip` mode, the first failed child substitution observed during this
    /// run so repeat checks can match `FailReason::CHILD` and its target edge.
    skip_failed_child: Option<SubstDelegation>,
    /// In `Skip` mode, the first failed lookup entry observed during this run
    /// so repeat checks can match `SubstFail::entry`.
    skip_failed_entry: Option<WrittenRefId>,
    /// In `Skip` mode, set when a concrete lookup binding, requirement failure,
    /// or canonical root observed during this repeat disagrees with the
    /// committed key (WP-4665).
    skip_binding_diverged: bool,
    /// `Deduction`/`PartialMatch` keys tried directly inside this scope without
    /// a concrete outer selection place, carrying their note-time home (WP-4790 D6).
    attempt_keys: AttemptBuf,
    /// `Deduction`/`PartialMatch` keys linked to a `Spec`/`TokenLess` place
    /// inside this scope, kept as fallback in case SFINAE drops that place.
    pub(crate) sfinae_attempt_keys: AttemptBuf,
    /// `WrittenRefs::spec_len_raw()` when this scope opened (for `AttemptOwner::Key`).
    spec_mark: usize,
    /// `WrittenRefs::token_less_len_raw()` when this scope opened (for `AttemptOwner::Key`).
    tl_mark: usize,
    /// Innermost collector in the opener's home when this scope opened (R2).
    open_collector: Option<usize>,
    /// For `Skip` scopes of an already-committed key, that committed key id.
    existing_key: Option<SubstKeyId>,
    /// The instantiated entities whose caller events
    /// ([`WrittenRefs::inst_caller_events`]) this scope already visited or
    /// queued for lazy materialization (§18.9.3, WP-4987, WP-4999, WP-5039).
    /// Kept as a `Vec` for `key_scope_truncate` plus a parallel `FxHashSet`
    /// for O(1) membership checks. Entries in `inst_given[..inst_materialized]`
    /// have already been expanded into `delegations` and `misses`.
    inst_given: Vec<(DeclId, InstReach)>,
    inst_given_set: FxHashSet<(DeclId, InstReach)>,
    inst_materialized: usize,
    /// Parallel to `inst_given`: `delegations.len()` when the entry was
    /// given, the slot a lazily queued root's delegations take among the
    /// scope's direct delegations when it is materialized (WP-5039 r2), so a
    /// nested key's delegation order is its source order whichever order the
    /// reached instantiations were instantiated in (§18.9.3).
    inst_given_pos: Vec<u32>,
    /// Parallel to `inst_given`: `Some(start..end)` for a frame range, an
    /// entry that stands for the caller events `start..end` of its
    /// instantiation's list only (an inner nested scope's share of its
    /// attached frame, flushed at that scope's close; WP-5039). A range entry
    /// is not in `inst_given_set`, so the instantiation itself can still be
    /// given when it completes.
    inst_given_range: Vec<Option<(u32, u32)>>,
    /// The number of entries queued lazily in `inst_given` whose expansion
    /// reaches a `Miss` not yet counted in `misses` (WP-5039). Main's eager
    /// visit counted those misses at the reach, so a rule that charges a miss
    /// only to a scope without one (`misses == 0`) reads
    /// [`KeyScope::has_miss`], not `misses` alone.
    undelivered_misses: u32,
    /// For a nested key scope attached to a reach frame, the length of that
    /// frame's caller-event list when the scope opened: the events from here
    /// to the scope's close are the scope's share, which its close flushes
    /// to the enclosing caller (WP-5039).
    frame_events_start: u32,
    /// Parallel to a prefix of `inst_given`: the misses each queued entry's
    /// expansion first counts, in queue order with one visited set, as
    /// [`Sema::materialize_scope_inst_events`] counts them (WP-5039). Walked
    /// on demand by [`Sema::queued_misses_since`] only.
    miss_walk: Vec<u32>,
    /// The instantiations `miss_walk` reached, each with the index of the
    /// entry that reached it first, so a probe's truncation drops its share.
    miss_walk_seen: FxHashMap<(DeclId, InstReach), u32>,
}

/// Snapshot of the home-determining stacks when a collector or declared
/// selection place opened (WP-4790 §2.2 R1–R3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HomeStamp {
    frames: usize,
    synth: usize,
    const_eval: usize,
    top_frame_key_scope: u32,
    spec_key: Option<(u32, DeclId)>,
    rebuild: bool,
}

/// The derived home of a selection attempt (WP-4790 §2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectionHome {
    Unit,
    Entity { entity: DeclId, synth_class: Option<DeclId> },
    Key(KeyScopeId),
    Exempt(PlaceIncomplete),
}

/// The non-exempt home carried by a noted selection attempt (WP-4790 D6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotedHome {
    Unit,
    Entity { entity: DeclId, synth_class: Option<DeclId> },
    Key { scope: KeyScopeId, serial: u32 },
}

/// A selection-attempt key carrying the home in which it was noted (WP-4790 D6).
/// Fields are private so stamps originate only from `stamp_attempt` or a
/// keyless key-scope close (`rehome`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotedAttempt {
    key: SubstKeyId,
    home: NotedHome,
}

impl NotedAttempt {
    /// The attempt's substitution key.
    #[inline]
    pub(crate) fn key(self) -> SubstKeyId {
        self.key
    }
}

/// Buffer of stamped selection attempts (WP-4790 D6).
pub type AttemptBuf = Vec<NotedAttempt>;

#[inline]
fn push_attempt(dst: &mut AttemptBuf, a: NotedAttempt) {
    if !dst.contains(&a) {
        dst.push(a);
    }
}

/// One active selection-place attempt collector frame (WP-4790 §2.2 R1–R2, D6).
#[derive(Debug)]
pub(crate) struct AttemptCollector {
    stamp: HomeStamp,
    home: Option<NotedHome>,
    buf: AttemptBuf,
}

/// One active declared selection performer pushed by `with_selection_place`
/// (WP-4790 §2.2 R3, R5), stamped so it never leaks across a home boundary.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DeclaredPlace {
    stamp: HomeStamp,
    performer: Performer,
}

impl KeyScope {
    /// Whether the scope has a miss, counted or still queued lazily: the
    /// `misses != 0` the eager propagation (before WP-5039) read at this point.
    fn has_miss(&self) -> bool {
        self.misses != 0 || self.undelivered_misses != 0
    }

    /// Pushes `deleg` onto `self.delegations` if not already present,
    /// switching to `self.delegation_set` above 16 entries for O(1) dedup
    /// (WP-4999).
    pub(crate) fn push_delegation(&mut self, deleg: SubstDelegation) {
        if self.delegation_set.is_empty() {
            if self.delegations.contains(&deleg) {
                return;
            }
            if self.delegations.len() >= 16 {
                self.delegation_set = self.delegations.iter().copied().collect();
                let _ = self.delegation_set.insert(deleg);
            }
        } else if !self.delegation_set.insert(deleg) {
            return;
        }
        self.delegations.push(deleg);
    }

    /// Whether the scope records delegation `deleg`.
    pub(crate) fn has_delegation(&self, deleg: SubstDelegation) -> bool {
        if self.delegation_set.is_empty() {
            self.delegations.contains(&deleg)
        } else {
            self.delegation_set.contains(&deleg)
        }
    }

    /// Count of concrete (non-`SUBST_DEPENDENT`) qualifying rows currently
    /// stored in this scope's buffer (including identical-row dedup hits) when
    /// it is a committing non-satisfaction scope (WP-4761 F1).
    pub(crate) fn concrete_row_count(&self) -> u32 {
        if self.mode != KeyMode::Record
            || self.shadow_failed
            || self.dependent_args
            || self.kind == SubstKind::Satisfaction
        {
            return 0;
        }
        let buffered = self
            .rows
            .iter()
            .filter(|r| r.flags & SUBST_DEPENDENT == 0 && is_qualifying_subst_row(r))
            .count() as u32;
        buffered.saturating_add(self.concrete_dedup_hits)
    }
}

/// A per-member extent of a member-declaration of a class in a dependent
/// context ([`Sema::act_on_start_member_declaration`]).
#[derive(Clone, Copy, Debug)]
struct PatternMemberExtent {
    me: MemberExtent,
    /// The class.
    class: DeclId,
    /// Its last member before the declaration.
    last: Option<DeclId>,
    /// The written-name table's length then.
    names: usize,
}

/// A variable template specialization's initializer that is one builtin
/// type trait over the template's own type parameters (WP-5059): the
/// trait, its concrete operands, the initializer's location and its value.
struct TraitInitializer {
    trait_kind: TypeTrait,
    args: Vec<(QualType, Loc)>,
    loc: Loc,
    value: bool,
}

/// The nesting depth a trait-form initializer re-evaluation may not reach
/// (WP-5059): an outermost one whose chain of nested ones would read a
/// variable this deep is exhausted (r3).
const TRAIT_INIT_REEVAL_CAP: u32 = 16;

/// The work budget of one outermost trait-form initializer re-evaluation
/// (WP-5059 r3): the number of distinct nested re-evaluations its read
/// graph may hold. Past it the outermost one is exhausted.
const TRAIT_INIT_BUDGET: usize = 64;

// Per-thread count of trait-form initializer evaluations (WP-5059 r4):
// every trait a re-evaluation runs, outermost or nested; a read reused from
// the memo or cut by an exhaustion runs none. A measurement aid for the
// bounded-work test, like the instantiation work counter: it exists in this
// crate's unit tests and under the `inst-work-counter` feature, which
// `kiln_parse` enables from its dev-dependencies; production builds compile
// `bump_trait_init_work` to nothing.
#[cfg(any(test, feature = "inst-work-counter"))]
thread_local! {
    static TRAIT_INIT_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Resets the current thread's trait-form initializer evaluation counter.
#[cfg(any(test, feature = "inst-work-counter"))]
#[doc(hidden)]
pub fn reset_trait_init_work() {
    TRAIT_INIT_WORK.with(|c| c.set(0));
}

/// Returns the current thread's trait-form initializer evaluation counter.
#[cfg(any(test, feature = "inst-work-counter"))]
#[doc(hidden)]
pub fn trait_init_work() -> u64 {
    TRAIT_INIT_WORK.with(std::cell::Cell::get)
}

#[inline]
fn bump_trait_init_work() {
    #[cfg(any(test, feature = "inst-work-counter"))]
    TRAIT_INIT_WORK.with(|c| c.set(c.get().wrapping_add(1)));
}

/// The kind of holder a trait-form initializer read charges (WP-5059 r3):
/// what a read decides differently by holder kind (a delegation needs a key
/// or an attempt; an alias key takes partial-match delegations; an attempt
/// charges its default-argument or its signature part).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum ReaderKind {
    Key(SubstKind),
    Extent,
    Attempt(bool),
}

/// The selection home of a trait-form initializer read, up to what its
/// evaluation decides by it (WP-5059 r3): exempt or not, and the entity of
/// an entity home (a completion link skips the home's own enclosing
/// classes). Key and unit homes only stamp the attempts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum HomeClass {
    Exempt,
    Unit,
    Key,
    Entity { entity: DeclId, synth_class: Option<DeclId> },
}

/// Which charges reach a reader's holder (WP-5059 r2): whether written
/// references are recorded at all, and whether a non-value `static_assert`
/// or an unobservable exception specification drops some of them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct ReaderCharges {
    recording: bool,
    no_value: bool,
    unobservable_exc: bool,
}

/// A read of a trait-form variable, apart from its holder instance (WP-5059
/// r3): the variable and everything about the reader its evaluation decides
/// by, so two reads with the same `TraitInitRead` under one generation of
/// the miss sets evaluate the same way.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct TraitInitRead {
    var: DeclId,
    kind: ReaderKind,
    charges: ReaderCharges,
    home: HomeClass,
}

/// What a trait-form re-evaluation is memoized by (WP-5059 r2, r3): the
/// read, and the holder instance its charges, links and delegations went to
/// (`None` for an entry any holder may take: a charged one, or a lower
/// bound).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct TraitInitKey {
    read: TraitInitRead,
    holder: Option<HolderStamp>,
}

/// How a memoized charged read charges its reader again (WP-5059 r3): as
/// the event that first charged the reader, or without counting an event
/// (the reader's flag was set by a nested attempt's close).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ReaderCharge {
    Event(ExtentChargeEvent),
    Silent,
}

/// One memoized trait-form re-evaluation (WP-5059 r2, r3), valid while the
/// miss sets keep the generation it ran under.
#[derive(Debug)]
struct TraitInitMemo {
    /// The serial of the one outermost evaluation the entry is valid in, or
    /// `None` for the whole holder nest.
    outer: Option<u32>,
    /// The evaluation ran to its end. Otherwise it was cut by an exhaustion
    /// and the entry only bounds its read graph from below.
    complete: bool,
    value: bool,
    /// The deepest nesting of the reads below it, and the reads its graph
    /// holds under the same holder (sorted; at most one past the budget).
    height: u32,
    closure: Vec<TraitInitRead>,
    /// A holder-free entry: the charge and delegations it gave its reader.
    charge: Option<ReaderCharge>,
    delegations: Vec<SubstDelegation>,
    /// The selection home the evaluation ran in, and the attempts it
    /// propagated there.
    home: Option<NotedHome>,
    attempts: AttemptBuf,
}

/// An open trait-form re-evaluation (WP-5059 r3).
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent facts of one evaluation")]
struct TraitInitFrame {
    var: DeclId,
    key: Option<TraitInitKey>,
    depth: u32,
    /// The deepest nesting a read below it reached or is known to reach.
    deepest: u32,
    /// The reads below it under its own holder instance.
    closure: Vec<TraitInitRead>,
    /// A read below it ran under another holder instance.
    inner: bool,
    /// An exhaustion cut it; a cycle did.
    truncated: bool,
    cycle: bool,
    /// The first charge its evaluation raised on its reader's holder.
    charge: Option<ReaderCharge>,
    /// The reader's charge flag and delegation count when it began.
    flag: bool,
    delegations: usize,
    /// `KeyScopes::trait_init_ctx` when it began.
    ctx: u32,
}

/// The state of the open outermost trait-form re-evaluation (WP-5059 r3).
#[derive(Debug, Default)]
struct TraitInitOuter {
    serial: u32,
    /// The reads its graph holds so far; `true` while being evaluated.
    visited: FxHashMap<TraitInitKey, bool>,
    /// Reads under no recording holder (never memoized).
    unkeyed: usize,
    exhausted: bool,
}

/// Removes repeated reads from a trait-form evaluation's closure (WP-5059 r3).
fn dedup_trait_init_reads(reads: &mut Vec<TraitInitRead>) {
    let mut seen = FxHashSet::default();
    reads.retain(|r| seen.insert(*r));
}

// Per-thread work counter for instantiation caller-event propagation and
// visit/materialization loops (WP-5039): a measurement aid for the linear
// scaling tests only. It exists in this crate's unit tests and under the
// `inst-work-counter` feature, which `kiln_parse` enables from its
// dev-dependencies for `tests/written_refs.rs`; production builds compile
// `bump_inst_event_work` to nothing.
#[cfg(any(test, feature = "inst-work-counter"))]
thread_local! {
    static INST_EVENT_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Resets the current thread's instantiation caller-event work counter.
#[cfg(any(test, feature = "inst-work-counter"))]
#[doc(hidden)]
pub fn reset_inst_event_work() {
    INST_EVENT_WORK.with(|c| c.set(0));
}

/// Returns the current thread's instantiation caller-event work counter.
#[cfg(any(test, feature = "inst-work-counter"))]
#[doc(hidden)]
pub fn inst_event_work() -> u64 {
    INST_EVENT_WORK.with(std::cell::Cell::get)
}

#[inline]
fn bump_inst_event_work() {
    #[cfg(any(test, feature = "inst-work-counter"))]
    INST_EVENT_WORK.with(|c| c.set(c.get().wrapping_add(1)));
}

/// The scope stack and its buffer pool (a field of [`Sema`], transient).
#[derive(Debug, Default)]
pub(crate) struct KeyScopes {
    pub(crate) scopes: Vec<KeyScope>,
    /// Whether a completed instantiation's caller events reach a `Miss`,
    /// directly or through its `Inst` links (WP-5039): memoized, since a
    /// completed instantiation's caller events no longer change.
    inst_miss_memo: FxHashMap<(DeclId, InstReach), bool>,
    /// The open suspensions, innermost last: each the number of scopes
    /// it silences (those open when it began, and those an outer
    /// suspension silences), its instantiation depth, and its kind
    /// (`Trial` vs `EmptySweep`). A scope opened during a suspension records.
    pub(crate) suspend: Vec<(u32, usize, SuspendKind)>,
    /// One provisional occurrence miss per active partial match. All names
    /// missing their written occurrences in a match use its template-id.
    pub(crate) partial_misses: Vec<(usize, Option<SpecMiss>)>,
    deduced_default_attempts: Vec<DeducedDefaultAttempt>,
    /// Open entity extents, innermost last (spec/ast.md §18.14.11, WP-5026).
    extents: Vec<Extent>,
    /// Active `extents.len()` markers for non-value-producing contexts
    /// (`static_assert` inside a class body) where charges to that class
    /// extent are suppressed without suppressing nested keys or classes
    /// (WP-5026).
    no_value_extents: Vec<u32>,
    /// Depth of unobservable implicit constructor/destructor exception-spec
    /// resolutions (`resolve_exception_spec` on a ctor/dtor with no written
    /// `noexcept(expr)`), suppressing only `OnDemandPart::ExceptionSpec`
    /// charges while keeping `resolve_nothrow` and written specs charged.
    pub(crate) unobservable_exc_depth: u32,
    /// Written partial matches and function deductions in progress. Each
    /// can leave an occurrence miss if the attempt fails after lookup.
    pub(crate) substitution_attempts: Vec<crate::written_specs::WrittenLookupAttempt>,
    /// The written decl-specifiers being rebuilt in the current instantiation.
    pub(crate) current_instantiation_rebuild:
        Option<crate::written_specs::CurrentInstantiationRefs>,
    /// The declaration images being built (§18.14.5): a match their
    /// records re-run is the unit's own, whose key the image carries, so
    /// a scope opened meanwhile commits nothing.
    pub(crate) image_builds: u32,
    /// `alias_cache` entries inserted while `image_builds != 0` with
    /// `-fkiln-written-ref-keys` on, paired with their `Alias` delegation
    /// identity. Once the outermost image finishes importing its carried keys,
    /// entries whose key was neither carried nor trivial are evicted so a
    /// later use in the importer runs once in `Record` mode to create it
    /// (WP-5006).
    pub(crate) image_alias_cache: Vec<((DeclId, ArgListId), SubstDelegation)>,
    /// Active on-demand `constexpr` function body instantiations triggered by
    /// constant evaluation (`oven_bridge.rs`, WP-4996).
    pub(crate) constexpr_eval_instantiations: u32,
    /// Building an alias root for tooling. Nested aliases can read their
    /// ordinary cache entries but skip writes without lookup records.
    pub(crate) replaying_alias_root: bool,
    /// Active verifier-only shadow re-substitutions of cached dependent alias
    /// expansions (`templ/class.rs`, WP-4815): nested scopes running only for
    /// verification must not commit new keys or bump parse-local census
    /// counters.
    pub(crate) shadow_alias_replays: u32,
    /// Successful concrete alias and default substitutions observed by the verifier.
    /// Absent unless written-reference verification was requested.
    pub(crate) completed_substitutions: Option<FxHashSet<SubstDelegation>>,
    /// Verifier-only set of substitution identities whose run diagnosed a hard
    /// error with recovery (so `finish_recorded_key` withheld the key per
    /// §18.14.3, even if a later alias cache hit replays the recovered type).
    pub(crate) errored_substitutions: Option<FxHashSet<SubstDelegation>>,
    /// Verifier-only ledger of discarded attempts (WP-4670 PR 5).
    pub(crate) failed_attempts: Option<Vec<FailedAttemptCheck>>,
    /// Verifier-only set of `(first(spec), at)` `SpecMiss` entries emitted outside
    /// discarded attempts (WP-4670 PR 5).
    pub(crate) non_attempt_spec_misses: Option<FxHashSet<(DeclId, Loc)>>,
    /// Verifier-only ledger of failed function template deductions and
    /// partial specialization matches that buffered evidence but lost their
    /// key to a recording gap and had no enclosing key to charge (WP-4979):
    /// the attempt is lost.
    pub(crate) dropped_attempts: Option<Vec<DroppedAttempt>>,
    /// Verifier-only shadow mismatches on `Skip` repeats of committed failed keys
    /// (WP-4670 PR 5; reported without failing valid code).
    pub(crate) shadow_failed_repeats: Vec<ShadowFailedRepeat>,
    /// Verifier-only map from an instantiated declaration without an AST
    /// `instantiated_from` link (e.g. local `Var`, `static` local, `for`-init,
    /// range-`for` loop variable, `catch` handler, local `Typedef`/`TypeAlias`,
    /// local `extern` `Function`, or `ParmVar`) to `(pattern_decl, spec_owner)`
    /// observed at instantiation time (WP-4755, WP-4805). Absent unless
    /// `KILN_VERIFY_WRITTEN_REFS=1` is active.
    pub(crate) verified_inst_patterns: Option<FxHashMap<DeclId, (DeclId, Option<DeclId>)>>,
    /// Only concrete, recording satisfaction runs populate these facts.
    pub(crate) atoms: FxHashMap<AtomKey, std::sync::Arc<KeyedAtom>>,
    /// The next scope's serial.
    serial: u32,
    /// The next entity extent's or deduction attempt's holder serial
    /// (WP-5033 M1).
    holder_serial: u32,
    /// The holder each non-dependent T1 / T2 builtin trait node was
    /// evaluated under (spec/ast.md §18.14.11, WP-5033 M1): the node is
    /// proved only under that same holder, which received every event its
    /// evaluation raised. Transient: cleared when no holder is open.
    trait_holders: FxHashMap<ExprId, HolderStamp>,
    /// The trait nodes of [`Self::trait_holders`] that are not T1 / T2 but
    /// were evaluated inside a variable initialization read scope as
    /// operand readers ([`VarInitTraitRead::Operands`], WP-5058): the scope
    /// accounted them through the variable's bit, so they are proved for
    /// the entity extent they were evaluated under. Transient, as above.
    var_scope_traits: FxHashSet<ExprId>,
    /// The memoized M2 operand walks (spec/ast.md §18.14.11, WP-5033 r3):
    /// a pure cache of a function of the class structure and
    /// `TemplState::extent_miss`, kept sound by [`Sema::insert_extent_miss`]
    /// and [`Sema::remove_extent_miss`]. Transient: a fresh `Sema` (a PCH
    /// or module consumer) recomputes the same answers.
    operand_walks: FxHashMap<DeclId, OperandWalk>,
    /// The classes the open builtin trait evaluations read (spec/ast.md
    /// §18.14.11, WP-5055 §3.1), as noted by the gates; each evaluation
    /// drains its own suffix. A `RefCell` because several gates only have
    /// `&Sema`. Transient: never carried in a PCH or BMI.
    class_reads: std::cell::RefCell<Vec<DeclId>>,
    /// The number of open read scopes (trait evaluations and variable
    /// initializations): the gates' one test.
    class_read_depth: std::cell::Cell<u32>,
    /// The open variable initialization read scopes (WP-5058), innermost
    /// last: whether each was charged outright ([`VarInitTraitRead::Charge`]).
    /// A trait scope closing inside one hands its reads on to it.
    var_read_scopes: Vec<std::cell::Cell<bool>>,
    /// The open trait-form initializer re-evaluations (WP-5059), outermost
    /// first. Transient.
    trait_init_frames: Vec<TraitInitFrame>,
    /// The open outermost one's read graph and budget (WP-5059 r3).
    /// Transient.
    trait_init_outer: TraitInitOuter,
    /// The memoized re-evaluations of the open holder nest (WP-5059 r2,
    /// r3), all of generation `trait_init_memo_gen`; cleared when no holder
    /// is open, so never carried. Transient.
    trait_init_memo: FxHashMap<TraitInitKey, TraitInitMemo>,
    trait_init_memo_gen: u32,
    /// Counts the reads whose answer depends on the reader's context (an
    /// open extent, a class being defined or completed, the holder's own
    /// arguments; WP-5059 r3): an evaluation that made one is memoized for
    /// its own holder in its own outermost evaluation only. Transient.
    trait_init_ctx: u32,
    /// Bumped whenever `TemplState::extent_miss` or `exc_spec_miss`
    /// changes, or an open extent records its first miss: the generation
    /// [`TraitInitMemo`] entries are valid for. Every mutation of the miss
    /// sets goes through [`Sema::insert_extent_miss`],
    /// [`Sema::remove_extent_miss`], [`Sema::insert_exc_spec_miss`] or
    /// [`Sema::miss_sets_replaced`] (module image restore included); an
    /// extent's `missed` is set only in [`Sema::note_extent_miss`].
    /// Transient.
    miss_gen: u32,
    /// The class extents re-opened for late-parsed member declaration
    /// parts (WP-5055 addendum A2), innermost last. Transient.
    late_part_extents: Vec<Option<MemberExtent>>,
    /// The open namespace-scope declaration extents, innermost last
    /// (spec/ast.md §18.14.11, WP-5062). Transient.
    ns_decls: Vec<NsDecl>,
    /// The body extents open for the parsed definitions of `constexpr` and
    /// `consteval` functions (spec/ast.md §18.14.11), innermost last.
    /// Transient.
    body_extents: Vec<Option<MemberExtent>>,
    /// The per-member extents open for the member-declarations of a class
    /// in a dependent context (spec/ast.md §18.14.11), innermost last.
    /// Transient.
    pattern_member_extents: Vec<Option<PatternMemberExtent>>,
    /// `extents.len()` at the open of each per-member extent, innermost
    /// last: a sibling named while one is innermost is read by that
    /// member ([`Sema::note_sibling_named`]). Transient.
    member_extent_marks: Vec<u32>,
    /// The members of instantiated classes whose own declaration extent
    /// missed, other than member alias templates, member typedefs and
    /// members of a dependent context (which are in `extent_miss`,
    /// carried): static data members, functions, enumerators, fields and
    /// member classes. Read by [`Sema::note_sibling_named`] whenever a
    /// member being instantiated in this unit names one: a later sibling,
    /// or a member of a nested class instantiated later. Not carried: a
    /// member's miss is observed by its class's instantiation extent, so
    /// the class itself is in `extent_miss`, which is. Transient.
    member_miss: FxHashSet<DeclId>,
    /// `extents.len()` at the start of each audited trait read scope
    /// (WP-5055 §3.5; verifier-only, debug builds).
    #[cfg(debug_assertions)]
    audit_bases: Vec<u32>,
    /// Classes a trait evaluation read outside its read set, with the
    /// trait's location (WP-5055 §3.5; reported at the end of the unit).
    #[cfg(debug_assertions)]
    stray_trait_reads: Vec<(Loc, DeclId)>,
    /// Cleared buffers for the next scopes.
    pool: Vec<Vec<SubstRef>>,
    /// Cleared root buffers for the next scopes.
    root_pool: Vec<Vec<RootSlot>>,
    /// Cleared event buffers for the next scopes.
    event_pool: Vec<Vec<ScopeEvent>>,
    /// Cleared delegation buffers for the next scopes.
    deleg_pool: Vec<Vec<SubstDelegation>>,
    /// Cleared pending-expr buffers for the next scopes.
    pending_pool: Vec<Vec<ExprId>>,
    /// Cleared attempt-key buffers for `KeyScope` and `attempt_collectors`
    /// (zero allocation when `-fkiln-written-ref-keys` is off; WP-4790).
    attempt_pool: Vec<AttemptBuf>,
    /// Active selection-place attempt collectors, boundary-stamped (WP-4790 R1–R2).
    pub(crate) attempt_collectors: Vec<AttemptCollector>,
    /// Boundary-stamped declared selection places pushed by `with_selection_place`
    /// (WP-4790 R3, R5). Never leaks across an entity, synth, lambda, key-scope,
    /// deduction-guide, or const-eval boundary.
    declared_places: Vec<DeclaredPlace>,
    /// `(frames.len(), synth.len())` stamps pushed by `lend_oven` for D3
    /// constant-evaluation-outside-frame exemption.
    const_eval_stamps: Vec<(usize, usize)>,
    /// Transient non-template expression-row places (`!self.in_template()`),
    /// cleared once the enclosing non-template function or instantiation finishes
    /// so concrete expressions never bloat carried `WrittenRefs::spec_nodes`.
    pub(crate) local_expr_rows: FxHashMap<ExprId, (WrittenRefId, Loc)>,
    /// Transient non-template expression-type places (`!self.in_template()`),
    /// cleared once the enclosing non-template function or instantiation finishes.
    pub(crate) local_expr_types: FxHashMap<ExprId, (WrittenRefId, Loc)>,
    /// Attempt keys collected while building an expression before its caller
    /// attaches them inside the same full-expression (hand-over only, verified
    /// empty when its home ends; WP-4790 R4, §2.3 check 4).
    pub(crate) expr_attempts: FxHashMap<ExprId, (HomeStamp, Loc, AttemptBuf)>,
    /// Hidden mutation test hook: when true, `has_boundary_since` returns
    /// `false` and I5 is not asserted, verifying that the sink rejects
    /// cross-home leaks on its own (WP-4790 D7).
    pub(crate) fault_no_boundary: bool,
    /// Committed/reused `PartialMatch` keys tried for a class or variable
    /// template specialization, for R3 completion linking (WP-4790).
    pub(crate) spec_partial_keys: FxHashMap<DeclId, Vec<SubstKeyId>>,
    /// Node-keyed map from a conversion expression (`ConstructorConversion`,
    /// `CXXConstructExpr`, `UserDefinedConversion`, or `BuiltinConversion`) to
    /// the `(TokenLessId, is_udc)` handle returned when that row was created.
    pub(crate) expr_token_less: FxHashMap<ExprId, (TokenLessId, bool)>,
    /// Keyed map from `(canonical_spec, pattern_entry)` to the live `SpecRefId`
    /// returned when that per-specialization row was created.
    pub(crate) spec_row_by_entry: FxHashMap<(DeclId, WrittenRefId), SpecRefId>,
    /// Lazily memoized sorted dependent region entries per `(written_decl, kind)`.
    region_cache: FxHashMap<(DeclId, SubstKind), Vec<WrittenRefId>>,
    /// Number of `WrittenRefs` entries already indexed into `dep_entry_by_loc`.
    dep_loc_indexed: usize,
    /// `WrittenRefs::entries_truncation_gen` observed when `dep_loc_indexed`
    /// was populated, so truncate-then-grow rollbacks invalidate the cache.
    dep_loc_truncation_gen: u64,
    /// Total entries visited by `dependent_entry_at_loc`'s catch-up loop (test
    /// step-budget hook to guard against O(N^2) regressions).
    #[cfg(test)]
    dep_loc_scan_steps: usize,
    /// Incremental index of dependent `WrittenRefs` entries keyed by `range.lo`
    /// (first entry per location), populated lazily on demand so `Deduction`
    /// failure-site lookups run in amortized O(1).
    dep_entry_by_loc: FxHashMap<Loc, WrittenRefId>,
    /// Additional dependent `WrittenRefs` entries sharing a `range.lo` already
    /// present in `dep_entry_by_loc`.
    dep_entry_by_loc_extra: FxHashMap<Loc, Vec<WrittenRefId>>,
    /// Unusable declaration found by the most recent failed nested-name lookup
    /// in a failed-attempt scope (transient scratch, cleared by its consumer).
    pub(crate) last_failed_nns_found: Option<DeclId>,
    /// Nonzero while `written_refs` metadata/route helpers re-run lookups so
    /// those internal walks do not increment `WrittenLookupAttempt::bound_lookups`.
    pub(crate) lookup_count_suspended: std::cell::Cell<u32>,
    /// Lazily memoized base-chain purity answers (transient, not serialized).
    purity_cache: PurityCache,
    /// Base-choice reads of class member searches not yet applied
    /// ([`Sema::note_base_choice_reads`]). Transient.
    base_choice_reads: std::cell::RefCell<Vec<BaseChoiceRead>>,
    /// Nonzero while a lookup runs whose answer only decides a diagnostic
    /// (the template-parameter shadow check): its base-choice and member
    /// bit reads are not reads of the unit (rules L and M). Transient.
    reads_muted: std::cell::Cell<u32>,
    /// The base-choice and member-bit reads (rules L and M) made while a
    /// template head is open outside instantiation, with the written-refs
    /// position of each: a partial specialization's template-argument list
    /// is read before its class extent opens, which takes them over
    /// ([`Sema::begin_class_extent`]). Cleared when no head is open.
    /// Transient.
    head_reads: std::cell::RefCell<Vec<(u32, DeclId, bool)>>,
    /// The variable templates whose head is open, with the number of heads
    /// open when each took its head: its head's, declaration's and
    /// initializer's reads are taken over when that head ends
    /// ([`Sema::note_template_head_reads`]). Transient.
    pub(crate) head_vars: Vec<(usize, DeclId, DeclId)>,
    /// Memoized [`Sema::base_choice_missed`] answers of complete classes,
    /// valid for `base_choice_partials` partial specializations (purity
    /// depends on them). Transient.
    base_choice_memo: FxHashMap<DeclId, bool>,
    base_choice_partials: usize,
    /// [`Sema::base_choice_missed`]'s own purity answers, kept apart from
    /// `purity_cache` so that a lookup's question never changes what a key
    /// delegation computes later. Transient.
    base_choice_purity: PurityCache,
    /// Memoized [`Sema::key_certified`] verdicts, valid at `cert_epoch`
    /// ([`kiln_ast::written_refs::WrittenRefs::subst_account_epoch`]).
    /// Transient.
    cert_memo: FxHashMap<SubstKeyId, bool>,
    cert_epoch: u32,
    /// Bumped by every charge a holder takes ([`Self::begin_memo_account`]).
    charge_seq: u64,
    /// Classes a member typedef, alias or alias template of which missed
    /// (rule M): read with the class's bit by a reader that enumerates
    /// members. Transient.
    member_missed_classes: FxHashSet<DeclId>,
}

impl KeyScopes {
    /// No scope open and none suspended (the pool is scratch).
    pub(crate) fn at_rest(&self) -> bool {
        self.scopes.is_empty()
            && self.suspend.is_empty()
            && self.partial_misses.is_empty()
            && self.substitution_attempts.is_empty()
            && self.deduced_default_attempts.is_empty()
            && self.extents.is_empty()
            && self.no_value_extents.is_empty()
            && self.unobservable_exc_depth == 0
            && self.trait_init_frames.is_empty()
            && self.trait_init_memo.is_empty()
            && self.trait_init_outer.visited.is_empty()
            && self.current_instantiation_rebuild.is_none()
            && self.image_builds == 0
            && !self.replaying_alias_root
    }

    /// The scopes below this index are silenced by a suspension.
    fn silenced(&self) -> u32 {
        self.suspend.last().map_or(0, |&(scope, _, _)| scope)
    }

    /// True when scope `id` is in `Record` mode, is silenced by a suspension,
    /// and every suspension silencing `id` is an `EmptySweep` (no outer `Trial`).
    fn is_empty_sweep_silenced(&self, id: KeyScopeId) -> bool {
        let Some(s) = self.scopes.get(id.0 as usize) else { return false };
        if s.mode != KeyMode::Record || id.0 >= self.silenced() {
            return false;
        }
        let mut any = false;
        for &(below, _, kind) in &self.suspend {
            if id.0 < below {
                any = true;
                if kind != SuspendKind::EmptySweep {
                    return false;
                }
            }
        }
        any
    }

    /// The scope `r` names, while it is open and records.
    fn recording(&self, r: ScopeRef) -> Option<&KeyScope> {
        let s = self.scopes.get(r.index as usize)?;
        (s.serial == r.serial && s.mode == KeyMode::Record && r.index >= self.silenced())
            .then_some(s)
    }

    /// Whether the scope `r` names is open and records.
    pub(crate) fn records(&self, r: ScopeRef) -> bool {
        self.recording(r).is_some()
    }

    /// Row `index` of the buffer of the scope `r` names, while it records.
    pub(crate) fn row(&self, r: ScopeRef, index: u32) -> Option<SubstRef> {
        self.recording(r)?.rows.get(index as usize).copied()
    }

    /// A scope can resolve names in the context where it opened, even
    /// when it is dependent. An alias or NTTP type also records its ordinary rows.
    pub(crate) fn records_in_home_ctx(&self, r: ScopeRef, ctx: DeclId, has_spec: bool) -> bool {
        self.recording(r).is_some_and(|s| {
            s.home_ctx == ctx
                && (!has_spec
                    || matches!(
                        s.kind,
                        SubstKind::Alias | SubstKind::Satisfaction | SubstKind::NttpType
                    ))
        })
    }
}

/// Whether a keyed row qualifies to bind its pattern entry (§6.1): entity
/// present, `SPEC_BUILTIN`, `SUBST_DEPENDENT`, or `REF_UNRESOLVED` (a failing
/// name inside a requirement of a `requires`-expression, WP-4254).
#[inline]
pub(crate) fn is_qualifying_subst_row(row: &SubstRef) -> bool {
    row.entity.is_some() || row.flags & (SPEC_BUILTIN | SUBST_DEPENDENT | REF_UNRESOLVED) != 0
}

/// A reached occurrence can lose its ordinary miss only when the attempt
/// records a concrete binding or negative lookup for it (rows carrying
/// `SUBST_DEPENDENT` do not cover). For `Failed` or `Rejected`
/// `SubstKind::Deduction` keys, [`deduction_key_covers_occurrence`] extends
/// this rule so a `SUBST_DEPENDENT` row from an explicit-argument step is
/// also covered when a same-`(template, args)` memo-delegated `Failed` or
/// `Rejected` `Deduction` key (followed transitively through at most 4
/// delegation hops) covers `entry` concretely.
pub(crate) fn attempt_rows_cover(rows: &[SubstRef], entry: WrittenRefId) -> bool {
    rows.iter().any(|row| {
        row.entry == entry && row.flags & SUBST_DEPENDENT == 0 && is_qualifying_subst_row(row)
    })
}

/// Whether a `Failed` or `Rejected` `Deduction` key covers a reached
/// occurrence `entry`: either its own rows cover `entry` concretely via
/// [`attempt_rows_cover`], or its explicit-argument step recorded a
/// `SUBST_DEPENDENT` row for `entry` and a delegated `Failed` or `Rejected`
/// `Deduction` key with the exact same `(template, canonical args)` — followed
/// transitively through at most 4 delegation hops — covers `entry` concretely
/// (spec/ast.md §18.14.12).
pub(crate) fn deduction_key_covers_occurrence(
    refs: &WrittenRefs,
    template: DeclId,
    args: ArgListId,
    rows: &[SubstRef],
    delegations: &[SubstDelegation],
    entry: WrittenRefId,
) -> bool {
    if attempt_rows_cover(rows, entry) {
        return true;
    }
    if !rows.iter().any(|row| row.entry == entry && row.flags & SUBST_DEPENDENT != 0) {
        return false;
    }
    deduction_delegations_cover(refs, template, args, delegations, entry, 4)
}

fn deduction_delegations_cover(
    refs: &WrittenRefs,
    template: DeclId,
    args: ArgListId,
    delegations: &[SubstDelegation],
    entry: WrittenRefId,
    depth: u8,
) -> bool {
    if depth == 0 {
        return false;
    }
    delegations.iter().any(|&d| {
        if d.kind != SubstKind::Deduction || d.template != template || d.args != args {
            return false;
        }
        let Some(target) = refs.subst_delegation_key(d) else { return false };
        if !matches!(refs.subst_key(target).outcome, SubstOutcome::Failed | SubstOutcome::Rejected)
        {
            return false;
        }
        attempt_rows_cover(refs.subst_rows(target), entry)
            || deduction_delegations_cover(
                refs,
                template,
                args,
                refs.subst_delegations(target),
                entry,
                depth - 1,
            )
    })
}

fn rows_cover_written_binding(
    ast: &Ast,
    rows: &[SubstRef],
    entry: WrittenRefId,
    entity: Option<DeclId>,
    found: Option<DeclId>,
    builtin: bool,
) -> bool {
    rows.iter().any(|row| {
        row.entry == entry
            && same_opt_fn_modulo_redecl(ast, row.entity, entity)
            && same_opt_fn_modulo_redecl(ast, row.found, found)
            && (row.flags & SPEC_BUILTIN != 0) == builtin
    })
}

/// Whether `a` and `b` name the same function or function template and
/// differ at most in which of its redeclarations lookup or overload
/// resolution reached, with nothing between the two that can change a
/// substitution (spec/ast.md §18.14.12, WP-4985). A repeat of a committed
/// identity made after a redeclaration names the declaration visible at
/// that point; the two compare equal only when [`redecl_states_agree`]:
/// what the earlier and the later declaration each carry, merged along the
/// chain up to it, is the same. A using-shadow and every other kind of
/// declaration compare by identity.
fn same_fn_modulo_redecl(ast: &Ast, a: DeclId, b: DeclId) -> bool {
    if a == b {
        return true;
    }
    let is_fn = |d: DeclId| {
        let kind = ast.decls.get(d).kind();
        kind.is_function() || kind == DeclKind::FunctionTemplate
    };
    if !is_fn(a) || !is_fn(b) || ast.first(a) != ast.first(b) {
        return false;
    }
    let (early, late) = if ast.self_and_prev(b).any(|r| r == a) {
        (a, b)
    } else if ast.self_and_prev(a).any(|r| r == b) {
        (b, a)
    } else {
        return false;
    };
    redecl_states_agree(ast, early, late)
}

/// Whether the later redeclaration `late` of a function or function
/// template carries the same substitution-relevant state as the earlier
/// `early`. The recorded failure reason cannot vouch for it (one reason can
/// be recorded for runs that failed for different causes), so the
/// declarations must. What a redeclaration can add, and how each is
/// compared:
/// - default arguments ([dcl.fct.default]/4, merged into each
///   redeclaration): compared parameter by parameter, as the default each
///   declaration's parameter carries (or awaits), so a default that
///   changes arity or viability is a difference;
/// - default template arguments ([temp.param]/12, inherited): compared by
///   the parameter that owns each visible default;
/// - a definition, when a call needs it: a deduced return type
///   ([dcl.spec.auto.general]/11), a `constexpr` or `consteval` function
///   ([expr.const]/5.3), an explicitly defaulted function (its
///   `constexpr`ness and exception specification come from the
///   definition); compared by whether each declaration sees one;
/// - attributes (an added `unavailable`, `enable_if`, `diagnose_if` or
///   `deprecated` can change a use): any attribute on a redeclaration
///   after `early` up to `late` is a difference;
/// - `noexcept`, `= delete`, `constexpr`, `consteval`, `explicit`, a
///   requires-clause and the return type (other than a placeholder) cannot
///   change: a redeclaration must repeat them or may not give them
///   ([except.spec]/4, [dcl.fct.def.delete]/4, [dcl.constexpr]/1,
///   [temp.over.link], [dcl.fct]/1); a redeclaration that differs is
///   ill-formed, not a repeat to compare.
///
/// A plain declaration, or a definition of any other function, agrees.
fn redecl_states_agree(ast: &Ast, early: DeclId, late: DeclId) -> bool {
    let function_of = |d: DeclId| {
        if ast.decls.get(d).kind() == DeclKind::FunctionTemplate {
            ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d)
        } else {
            d
        }
    };
    let (fe, fl) = (function_of(early), function_of(late));
    let params = |f: DeclId| -> Vec<DeclId> {
        ast.decls
            .function(f)
            .map(|x| ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default()
    };
    let default_of = |p: DeclId| {
        ast.decls
            .param(p)
            .map(|x| (x.default_arg, x.flags & kiln_ast::decl::ParamData::DEFAULT_ARG_PENDING != 0))
    };
    let (pe, pl) = (params(fe), params(fl));
    if pe.len() != pl.len() || pe.iter().zip(&pl).any(|(&x, &y)| default_of(x) != default_of(y)) {
        return false;
    }
    let template_params = |t: DeclId| -> Vec<DeclId> {
        ast.template_info(t)
            .map(|i| ast.lists.iter::<DeclId>(ast.templates.param_list(i.params).params).collect())
            .unwrap_or_default()
    };
    let default_owner = |p: DeclId| {
        if ast.templates.defaults.contains(p) {
            Some(p)
        } else {
            ast.templates.inherited_defaults.get(p).copied()
        }
    };
    let (te, tl) = (template_params(early), template_params(late));
    if te.len() != tl.len()
        || te.iter().zip(&tl).any(|(&x, &y)| default_owner(x) != default_owner(y))
    {
        return false;
    }
    let between = || ast.self_and_prev(late).take_while(|&r| r != early);
    if between().any(|r| {
        ast.attrs.of_decl(r) != ListId::EMPTY || ast.attrs.of_decl(function_of(r)) != ListId::EMPTY
    }) {
        return false;
    }
    let needs_definition = ast.self_and_prev(fl).any(|r| {
        let ty_undeduced = ast
            .decls
            .get(r)
            .ty()
            .is_some_and(|t| ast.types.flags(t.ty()).intersects(TypeFlags::UNDEDUCED));
        ast.decls.function(r).is_some_and(|x| {
            ty_undeduced
                || x.spec.return_deduced()
                || x.spec.constexpr_kind() != ConstexprKind::None
                || x.spec.defaulted() != Defaulted::No
        })
    });
    if needs_definition {
        let definition = ast.definition(fl);
        let sees_definition = |f: DeclId| ast.self_and_prev(f).any(|r| Some(r) == definition);
        if sees_definition(fe) != sees_definition(fl) {
            return false;
        }
    }
    true
}

fn same_opt_fn_modulo_redecl(ast: &Ast, a: Option<DeclId>, b: Option<DeclId>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_fn_modulo_redecl(ast, a, b),
        _ => a == b,
    }
}

/// Whether two interned route records hold the same looked-up names, flags
/// and routes, a route's `found` compared by [`same_fn_modulo_redecl`] and
/// its kind exactly. The routes are a set (§18.12.3: a redeclaration can
/// move a candidate in the newest-first order), so they match as multisets.
fn routes_equal_modulo_fn_redecl(ast: &Ast, a: Option<RouteSetId>, b: Option<RouteSetId>) -> bool {
    let (Some(x), Some(y)) = (a, b) else { return a == b };
    if x == y {
        return true;
    }
    let refs = &ast.written_refs;
    let (rx, ry) = (refs.routes_of(x), refs.routes_of(y));
    if refs.route_flags_of(x) != refs.route_flags_of(y)
        || refs.lookup_names_of(x) != refs.lookup_names_of(y)
        || rx.len() != ry.len()
    {
        return false;
    }
    let mut used = vec![false; ry.len()];
    rx.iter().all(|r| {
        let hit = ry.iter().enumerate().position(|(i, s)| {
            !used[i] && r.kind == s.kind && same_fn_modulo_redecl(ast, r.found, s.found)
        });
        hit.inspect(|&i| used[i] = true).is_some()
    })
}

/// Whether the complete route record `repeat` is the complete route record
/// `committed` plus routes whose `found` each satisfy `discarded` (WP-4997,
/// spec/ast.md §18.14.12): the same looked-up names and flags, and every
/// committed route matched by a distinct repeat route of the same kind
/// whose `found` is the same function modulo redeclaration identity. That
/// match is an equivalence, so matching greedily finds a full one whenever
/// one exists. A record without [`ROUTES_COMPLETE`] does not list every
/// candidate and never matches here.
fn routes_extend_by_discarded(
    ast: &Ast,
    committed: Option<RouteSetId>,
    repeat: Option<RouteSetId>,
    discarded: impl Fn(DeclId) -> bool,
) -> bool {
    let (Some(x), Some(y)) = (committed, repeat) else { return false };
    let refs = &ast.written_refs;
    let (rx, ry) = (refs.routes_of(x), refs.routes_of(y));
    if refs.route_flags_of(x) != refs.route_flags_of(y)
        || refs.route_flags_of(x) & ROUTES_COMPLETE == 0
        || refs.lookup_names_of(x) != refs.lookup_names_of(y)
        || rx.len() >= ry.len()
    {
        return false;
    }
    let mut used = vec![false; ry.len()];
    let all_matched = rx.iter().all(|r| {
        let hit = ry.iter().enumerate().position(|(i, s)| {
            !used[i] && r.kind == s.kind && same_fn_modulo_redecl(ast, r.found, s.found)
        });
        hit.inspect(|&i| used[i] = true).is_some()
    });
    all_matched && ry.iter().zip(&used).all(|(s, &u)| u || discarded(s.found))
}

/// Whether keyed rows `a` and `b` agree on every field but `routes`, naming
/// a found function or function template modulo redeclaration identity
/// ([`same_fn_modulo_redecl`]).
fn subst_row_equal_but_routes(ast: &Ast, a: &SubstRef, b: &SubstRef) -> bool {
    let SubstRef { entry, entity, found, adl, udir, naming_class, routes: _, flags, how } = *a;
    entry == b.entry
        && adl == b.adl
        && udir == b.udir
        && naming_class == b.naming_class
        && flags == b.flags
        && how == b.how
        && same_opt_fn_modulo_redecl(ast, entity, b.entity)
        && same_opt_fn_modulo_redecl(ast, found, b.found)
}

/// Whether keyed rows `a` and `b` agree on every field, naming a found
/// function or function template modulo redeclaration identity
/// ([`same_fn_modulo_redecl`], [`routes_equal_modulo_fn_redecl`]).
fn subst_row_equal_modulo_fn_redecl(ast: &Ast, a: &SubstRef, b: &SubstRef) -> bool {
    a == b
        || (subst_row_equal_but_routes(ast, a, b)
            && routes_equal_modulo_fn_redecl(ast, a.routes, b.routes))
}

/// The argument count of every call recorded in `call_args` whose callee is
/// `entry`, when there is at least one and they agree (WP-4997).
fn call_arg_count(call_args: &[(WrittenRefId, u32)], entry: WrittenRefId) -> Option<u32> {
    let mut counts = call_args.iter().filter(|&&(w, _)| w == entry).map(|&(_, n)| n);
    let n = counts.next()?;
    counts.all(|m| m == n).then_some(n)
}

/// Whether a shadow `Skip` repeat's buffered delegations are consistent with
/// the committed failed key's delegations: `repeat` must be an ordered
/// subsequence of `committed`, and any omitted committed delegation must be a
/// `SubstKind::Deduction` or `SubstKind::PartialMatch` attempt delegation
/// (the two kinds `deduction_caller_mark` attaches across nested class/variable
/// instantiations, which a repeat omits when reusing a cached specialization
/// without re-instantiating its body).
fn shadow_repeat_delegations_consistent(
    committed: &[SubstDelegation],
    repeat: &[SubstDelegation],
) -> bool {
    let mut ri = 0;
    for &c in committed {
        if repeat.get(ri) == Some(&c) {
            ri += 1;
        } else if !matches!(c.kind, SubstKind::Deduction | SubstKind::PartialMatch) {
            return false;
        }
    }
    ri == repeat.len()
}

/// Where the rows of a dependent name resolved now go (§18.14.3): the
/// per-specialization table's key (§18.9.2) and the key scope that
/// records, either or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowKeys {
    pub(crate) spec: Option<DeclId>,
    pub(crate) key: Option<ScopeRef>,
    pub(crate) miss: Option<(DeclId, SpecMissFrame)>,
    pub(crate) template_kind: Option<SpecUnkeyedKind>,
}

/// Written address-probe parameter specification: `(S_first, sites)` where each
/// site is `(arg_j, own_param_idx, member_name)` (WP-4996 design §5).
type AddrProbeSpec = (DeclId, Vec<(usize, usize, DeclName)>);

impl Sema<'_, '_> {
    fn written_key_pattern_region(&self, decl: DeclId, kind: SubstKind) -> Option<DeclId> {
        let written = WrittenRefs::subst_written_decl(&self.ast, decl);
        let refs = &self.ast.written_refs;
        if refs.has_subst_region_for(written, kind) {
            Some(written)
        } else {
            let first = self.ast.first(written);
            refs.has_subst_region_for(first, kind).then_some(first)
        }
    }

    /// Counts dependent written lookups in a skipped atom for the census.
    /// Count only a direct, single-buffer range, so an expansion's source
    /// spelling cannot turn an unrelated entry into a short-circuited one.
    pub(crate) fn short_circuited_constraint_lookups(&self, range: Span) -> u32 {
        let Some(owner) = self.written_key_scope() else { return 0 };
        let s = &self.key_scopes.scopes[owner.0 as usize];
        let Some(region) = self.written_key_pattern_region(s.region_decl, SubstKind::Satisfaction)
        else {
            return 0;
        };
        if !range.lo.is_file() || !range.hi.is_file() || self.diags.sm().span_text(range).is_none()
        {
            return 0;
        }
        let refs = &self.ast.written_refs;
        let count = refs
            .subst_region_for(region, SubstKind::Satisfaction)
            .filter(|(entry, _, _)| {
                let r = refs.get(*entry).range;
                range.lo <= r.lo && r.lo <= r.hi && r.hi <= range.hi
            })
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// Collect the semantic outcomes for the independent key verifier.
    pub fn set_verify_written_substitutions(&mut self, verify: bool) {
        self.key_scopes.completed_substitutions = verify.then(Default::default);
        self.key_scopes.errored_substitutions = verify.then(Default::default);
        self.key_scopes.failed_attempts = verify.then(Vec::new);
        self.key_scopes.non_attempt_spec_misses = verify.then(FxHashSet::default);
        self.key_scopes.dropped_attempts = verify.then(Vec::new);
        if !verify {
            self.key_scopes.shadow_failed_repeats.clear();
        }
    }

    /// Hidden mutation test hook: disables home-boundary detection in
    /// selection-attempt routing (WP-4790 D7).
    #[doc(hidden)]
    pub fn set_fault_no_boundary(&mut self, on: bool) {
        self.key_scopes.fault_no_boundary = on;
    }

    /// Enables verifier-only tracking of instantiated declarations whose
    /// pattern link is not stored in `Ast::instantiated_from`
    /// (`KILN_VERIFY_WRITTEN_REFS=1`, WP-4755).
    pub fn set_verify_written_refs(&mut self, verify: bool) {
        self.key_scopes.verified_inst_patterns = verify.then(FxHashMap::default);
    }

    /// Records `(inst -> (pattern, written_spec_key()))` for the written-refs
    /// instantiation verifier when `KILN_VERIFY_WRITTEN_REFS=1` is active.
    pub(crate) fn note_verified_inst_pattern(&mut self, inst: DeclId, pattern: DeclId) {
        if inst == pattern || self.key_scopes.verified_inst_patterns.is_none() {
            return;
        }
        let spec = self.written_spec_key().map(|s| self.ast.first(s));
        if let Some(map) = &mut self.key_scopes.verified_inst_patterns {
            map.insert(inst, (pattern, spec));
        }
    }

    /// Completed substitution identities recorded for the independent key
    /// verifier (`None` when verification is off; for integration tests).
    #[doc(hidden)]
    pub fn completed_written_substitutions(&self) -> Option<&FxHashSet<SubstDelegation>> {
        self.key_scopes.completed_substitutions.as_ref()
    }

    /// Shadow-comparison mismatches observed on `Skip` repeats of committed failed
    /// identities under `KILN_VERIFY_WRITTEN_REFS=1` (WP-4670 PR 5).
    pub fn shadow_failed_repeat_mismatches(&self) -> &[ShadowFailedRepeat] {
        &self.key_scopes.shadow_failed_repeats
    }

    /// Takes the recorded shadow-comparison mismatches for the finished TU.
    pub fn take_shadow_failed_repeat_mismatches(&mut self) -> Vec<ShadowFailedRepeat> {
        std::mem::take(&mut self.key_scopes.shadow_failed_repeats)
    }

    /// Records a verifier-only non-attempt `SpecMiss` location so Check 3 does not
    /// flag legitimate non-attempt misses at locations also covered by a failed key.
    pub(crate) fn note_verifier_non_attempt_spec_miss(&mut self, spec: DeclId, at: Loc) {
        if let Some(set) = &mut self.key_scopes.non_attempt_spec_misses {
            set.insert((self.ast.first(spec), at));
        }
    }

    /// Record a completed substitution independently of its key scope.
    pub(crate) fn note_completed_written_substitution(&mut self, d: Option<SubstDelegation>) {
        if self.key_scopes.image_builds == 0
            && let (Some(completed), Some(d)) = (&mut self.key_scopes.completed_substitutions, d)
        {
            completed.insert(d);
        }
    }

    /// Record a substitution identity whose run diagnosed a hard error with
    /// recovery so no key was committed (§18.14.3).
    pub(crate) fn note_errored_written_substitution(&mut self, d: Option<SubstDelegation>) {
        if self.key_scopes.image_builds == 0
            && let (Some(errored), Some(d)) = (&mut self.key_scopes.errored_substitutions, d)
        {
            errored.insert(d);
        }
    }

    /// True if `d` previously diagnosed a hard error with recovery in this TU.
    pub(crate) fn is_errored_written_substitution(&self, d: Option<SubstDelegation>) -> bool {
        let (Some(errored), Some(d)) = (&self.key_scopes.errored_substitutions, d) else {
            return false;
        };
        errored.contains(&d)
    }

    /// Opens a key scope for the substitution of `template`'s pattern with
    /// the canonical arguments `args` (§18.14.3), owned by the innermost
    /// instantiation frame. `extra` is a `DefaultArg`'s parameter (0 for
    /// the other kinds), `payload` a `PartialMatch`'s deduced list. `None`
    /// when keys are off.
    #[cfg(test)]
    pub(crate) fn key_scope_open(
        &mut self,
        kind: SubstKind,
        template: DeclId,
        args: ArgListId,
        extra: u32,
        payload: Option<ArgListId>,
    ) -> Option<KeyScopeId> {
        self.key_scope_open_with_region(kind, template, template, args, extra, payload)
    }

    /// [`Self::key_scope_open`] when the matched declaration `region_decl`
    /// may be a redeclaration different from `template = ast.first(region_decl)`.
    #[allow(
        clippy::too_many_lines,
        reason = "opens and stamps a key scope with its region and reuse checks"
    )]
    pub(crate) fn key_scope_open_with_region(
        &mut self,
        kind: SubstKind,
        template: DeclId,
        region_decl: DeclId,
        args: ArgListId,
        extra: u32,
        payload: Option<ArgListId>,
    ) -> Option<KeyScopeId> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let extra =
            if matches!(kind, SubstKind::DefaultArg | SubstKind::Deduction | SubstKind::NttpType) {
                extra
            } else {
                0
            };
        let dependent_args =
            matches!(kind, SubstKind::DefaultArg | SubstKind::Alias | SubstKind::NttpType)
                && self
                    .ast
                    .types
                    .arg_list_flags(args)
                    .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK);
        let existing_key = self.ast.written_refs.subst_key_of(kind, template, args, extra);
        let committed = existing_key.is_some();
        let verifier_on = self.key_scopes.completed_substitutions.is_some();
        let open = self.key_scopes.scopes.iter().any(|s| {
            s.kind == kind && s.template == template && s.args == args && s.extra == extra
        });
        let image = self.key_scopes.image_builds != 0;
        let shadow_dependent = committed && dependent_args && verifier_on && !open && !image;
        let shadow_failed = !shadow_dependent
            && verifier_on
            && !open
            && !image
            && matches!(
                kind,
                SubstKind::PartialMatch
                    | SubstKind::Alias
                    | SubstKind::DefaultArg
                    | SubstKind::NttpType
            )
            && existing_key.is_some_and(|k| {
                matches!(
                    self.ast.written_refs.subst_key(k).outcome,
                    SubstOutcome::Failed | SubstOutcome::Rejected
                )
            });
        let mode = if (committed && !shadow_dependent && !shadow_failed) || open || image {
            KeyMode::Skip
        } else {
            KeyMode::Record
        };
        let open_collector = self.innermost_collector_index();
        let spec_mark = self.ast.written_refs.spec_len_raw();
        let tl_mark = self.ast.written_refs.token_less_len_raw();
        let index = self.key_scopes.scopes.len();
        let id = u32::try_from(index).expect("key scope stack exhausted");
        let frame = match self.inst.stack.frames.last_mut() {
            Some(f) => {
                f.key_scope = id + 1;
                u32::try_from(self.inst.stack.frames.len() - 1).unwrap_or(u32::MAX)
            }
            None => u32::MAX,
        };
        let frame_events_start = self.frame_events_len(frame);
        let serial = self.key_scopes.serial;
        self.key_scopes.serial = serial.wrapping_add(1);
        let rows = self.key_scopes.pool.pop().unwrap_or_default();
        let root = self.key_scopes.root_pool.pop().unwrap_or_default();
        let events = self.key_scopes.event_pool.pop().unwrap_or_default();
        let delegations = self.key_scopes.deleg_pool.pop().unwrap_or_default();
        let pending_exprs = self.key_scopes.pending_pool.pop().unwrap_or_default();
        let attempt_keys = self.key_scopes.attempt_pool.pop().unwrap_or_default();
        let sfinae_attempt_keys = self.key_scopes.attempt_pool.pop().unwrap_or_default();
        self.key_scopes.scopes.push(KeyScope {
            kind,
            template,
            region_decl,
            args,
            extra,
            payload,
            frame,
            home_ctx: self.ctx,
            mode,
            dependent_args,
            shadow_dependent,
            shadow_failed,
            deferred_parent: None,
            poisoned: false,
            errors: self.diags.error_count(),
            serial,
            misses: 0,
            concrete_dedup_hits: 0,
            rows,
            root,
            events,
            delegations,
            delegation_set: FxHashSet::default(),
            pending_exprs,
            call_args: Vec::new(),
            skip_failed_child: None,
            skip_failed_entry: None,
            skip_binding_diverged: false,
            attempt_keys,
            sfinae_attempt_keys,
            spec_mark,
            tl_mark,
            open_collector,
            existing_key,
            inst_given: Vec::new(),
            inst_given_set: FxHashSet::default(),
            inst_materialized: 0,
            inst_given_pos: Vec::new(),
            inst_given_range: Vec::new(),
            undelivered_misses: 0,
            frame_events_start,
            miss_walk: Vec::new(),
            miss_walk_seen: FxHashMap::default(),
        });
        self.charge_key_for_template_extent(KeyScopeId(id), template);
        if mode == KeyMode::Record && kind != SubstKind::BaseClause {
            self.link_pattern_bit(template, region_decl);
        }
        Some(KeyScopeId(id))
    }

    /// Records the parent's edge at close unless the child is withheld with a complete account.
    pub(crate) fn key_scope_defer_parent(&mut self, id: KeyScopeId, parent: Option<KeyScopeId>) {
        debug_assert!(parent.is_none_or(|p| p.0 < id.0));
        self.key_scopes.scopes[id.0 as usize].deferred_parent = parent;
    }

    /// Opens a `Deduction` key scope lazily on a function template deduction's
    /// first SFINAE frame (§18.14.12). Its identity `(args, extra)` is set at
    /// close from the step reached, so it always records while open.
    pub(crate) fn key_scope_open_deduction(&mut self, template: DeclId) -> Option<KeyScopeId> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let template = self.ast.first(template);
        let region_decl = self.inst_template(template);
        let open_collector = self.innermost_collector_index();
        let spec_mark = self.ast.written_refs.spec_len_raw();
        let tl_mark = self.ast.written_refs.token_less_len_raw();
        let index = self.key_scopes.scopes.len();
        let id = u32::try_from(index).expect("key scope stack exhausted");
        let frame = match self.inst.stack.frames.last_mut() {
            Some(f) => {
                f.key_scope = id + 1;
                u32::try_from(self.inst.stack.frames.len() - 1).unwrap_or(u32::MAX)
            }
            None => u32::MAX,
        };
        let frame_events_start = 0;
        let serial = self.key_scopes.serial;
        self.key_scopes.serial = serial.wrapping_add(1);
        let rows = self.key_scopes.pool.pop().unwrap_or_default();
        let root = self.key_scopes.root_pool.pop().unwrap_or_default();
        let events = self.key_scopes.event_pool.pop().unwrap_or_default();
        let delegations = self.key_scopes.deleg_pool.pop().unwrap_or_default();
        let pending_exprs = self.key_scopes.pending_pool.pop().unwrap_or_default();
        let attempt_keys = self.key_scopes.attempt_pool.pop().unwrap_or_default();
        let sfinae_attempt_keys = self.key_scopes.attempt_pool.pop().unwrap_or_default();
        self.key_scopes.scopes.push(KeyScope {
            kind: SubstKind::Deduction,
            template,
            region_decl,
            args: ArgListId::EMPTY,
            extra: 0,
            payload: None,
            frame,
            home_ctx: self.ctx,
            mode: KeyMode::Record,
            dependent_args: false,
            shadow_dependent: false,
            shadow_failed: false,
            deferred_parent: None,
            poisoned: false,
            errors: self.diags.error_count(),
            serial,
            misses: 0,
            concrete_dedup_hits: 0,
            rows,
            root,
            events,
            delegations,
            delegation_set: FxHashSet::default(),
            pending_exprs,
            call_args: Vec::new(),
            skip_failed_child: None,
            skip_failed_entry: None,
            skip_binding_diverged: false,
            attempt_keys,
            sfinae_attempt_keys,
            spec_mark,
            tl_mark,
            open_collector,
            existing_key: None,
            inst_given: Vec::new(),
            inst_given_set: FxHashSet::default(),
            inst_materialized: 0,
            inst_given_pos: Vec::new(),
            inst_given_range: Vec::new(),
            undelivered_misses: 0,
            frame_events_start,
            miss_walk: Vec::new(),
            miss_walk_seen: FxHashMap::default(),
        });
        self.link_pattern_bit(template, region_decl);
        Some(KeyScopeId(id))
    }

    /// Attaches an open `Deduction` key scope to the innermost instantiation frame.
    pub(crate) fn key_scope_attach_frame(&mut self, id: KeyScopeId) {
        let len = self.inst.stack.frames.len();
        if let Some(frame) = self.inst.stack.frames.last_mut() {
            frame.key_scope = id.0 + 1;
            self.key_scopes.scopes[id.0 as usize].frame =
                u32::try_from(len - 1).unwrap_or(u32::MAX);
        }
    }

    /// Detaches an open `Deduction` key scope from its current frame before
    /// the frame pops, keeping the scope open for later steps of the deduction.
    pub(crate) fn key_scope_detach_frame(&mut self, id: KeyScopeId) {
        let scope = &mut self.key_scopes.scopes[id.0 as usize];
        if let Some(f) = self.inst.stack.frames.get_mut(scope.frame as usize)
            && f.key_scope == id.0 + 1
        {
            f.key_scope = 0;
        }
        scope.frame = u32::MAX;
    }

    /// Whether scope `id` has recorded any row, delegation, or miss so far.
    pub(crate) fn key_scope_has_evidence(&self, id: KeyScopeId) -> bool {
        self.key_scopes.scopes.get(id.0 as usize).is_some_and(|s| {
            !s.rows.is_empty()
                || !s.delegations.is_empty()
                || s.misses != 0
                || !s.inst_given.is_empty()
        })
    }

    /// Whether open scope `id` can lose its key only to a recording gap
    /// (WP-4979): it buffered evidence, and none of the reasons that make an
    /// attempt's result unfit for a key applies — a new closure (`!stable`),
    /// a diagnosed error, the instantiation depth limit, dependent `args`, a
    /// shadow replay, or the attempt-key table limit (§18.14.12). Such an
    /// attempt that still commits no key must charge its caller.
    pub(crate) fn key_scope_droppable(
        &self,
        id: KeyScopeId,
        stable: bool,
        args: Option<ArgListId>,
    ) -> bool {
        let Some(s) = self.key_scopes.scopes.get(id.0 as usize) else { return false };
        let has_evidence = !s.rows.is_empty()
            || !s.delegations.is_empty()
            || s.misses != 0
            || !s.inst_given.is_empty();
        let dependent = args.is_some_and(|a| {
            self.ast
                .types
                .arg_list_flags(a)
                .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK)
        });
        has_evidence
            && stable
            && !dependent
            && !s.shadow_dependent
            && !self.inst.fatal
            && self.diags.error_count() == s.errors
            && self.key_scopes.shadow_alias_replays == 0
            && !self.ast.written_refs.subst_attempt_limit_reached()
    }

    /// Reattaches an open default-argument key to the checking frame after
    /// its substitution frame has ended.
    pub(crate) fn key_scope_transfer_to_frame(&mut self, id: KeyScopeId) {
        let frame = self.inst.stack.frames.len() - 1;
        self.inst.stack.frames[frame].key_scope = id.0 + 1;
        self.key_scopes.scopes[id.0 as usize].frame = frame as u32;
    }

    /// Whether scope `id` records (its site builds a root only then):
    /// open in `Record` mode and not silenced by a suspension.
    pub(crate) fn key_scope_records(&self, id: KeyScopeId) -> bool {
        self.key_scopes
            .scopes
            .get(id.0 as usize)
            .is_some_and(|s| s.mode == KeyMode::Record && id.0 >= self.key_scopes.silenced())
    }

    /// Sets the root of scope `id` (§18.14.10): all its slots, once, by
    /// the site that opened it. Nothing for a scope that does not record.
    pub(crate) fn key_scope_set_root(&mut self, id: KeyScopeId, slots: &[RootSlot]) {
        if !self.key_scope_records(id) {
            return;
        }
        let root = &mut self.key_scopes.scopes[id.0 as usize].root;
        root.clear();
        root.extend_from_slice(slots);
    }

    /// Adds the non-type parameter type slots after a partial match's arguments.
    pub(crate) fn key_scope_append_root(&mut self, id: KeyScopeId, slots: &[RootSlot]) {
        if self.key_scope_records(id) {
            self.key_scopes.scopes[id.0 as usize].root.extend_from_slice(slots);
        }
    }

    /// A substitution completed, but its canonical root could not be replayed.
    pub(crate) fn key_scope_poison_missing_root(&mut self, id: KeyScopeId) {
        debug_assert!(self.key_scope_records(id));
        self.key_scopes.scopes[id.0 as usize].poisoned = true;
    }

    /// Closes scope `id` (scopes close in stack order), the substitution
    /// having completed (`ok`) or failed (§18.14.3). It commits the key
    /// with its rows (possibly none) when it completed, recorded, was not
    /// poisoned and no error was diagnosed since the open; otherwise the
    /// rows are dropped. Whether a substitution gets a key at all is the
    /// opening site's judgement. Returns the key committed.
    #[cfg(test)]
    pub(crate) fn key_scope_close(&mut self, id: KeyScopeId, ok: bool) -> Option<SubstKeyId> {
        self.key_scope_close_as(id, ok, SubstOutcome::Substituted)
    }

    /// [`Self::key_scope_close`] with the outcome of a completed run
    /// (`Unsatisfied` for a satisfaction check that completed unsatisfied).
    pub(crate) fn key_scope_close_as(
        &mut self,
        id: KeyScopeId,
        ok: bool,
        outcome: SubstOutcome,
    ) -> Option<SubstKeyId> {
        let close = if ok { CloseKind::Completed(outcome) } else { CloseKind::Aborted };
        self.close_attempt_key(id, close)
    }

    /// Close a partial match, with the occurrences seen by a discarded run.
    /// Attempts that create closures can keep their ordinary misses: their
    /// transient types cannot reliably identify the result of a replay.
    pub(crate) fn close_partial_match_key(
        &mut self,
        id: KeyScopeId,
        failure: Option<(FailReason, &[WrittenRefId])>,
        stable: bool,
    ) -> Option<SubstKeyId> {
        let close = match failure {
            None => CloseKind::Completed(SubstOutcome::Substituted),
            Some((reason, reached)) => CloseKind::Failed { reason, reached, stable },
        };
        self.close_attempt_key(id, close)
    }

    /// Closes an attempt-capable key scope (`PartialMatch`, `Alias`,
    /// `DefaultArg`) with an explicit outcome classification.
    pub(crate) fn close_attempt_key(
        &mut self,
        id: KeyScopeId,
        close: CloseKind<'_>,
    ) -> Option<SubstKeyId> {
        self.close_attempt_key_with_omission(id, close).0
    }

    /// Closes an attempt-capable key scope and also reports whether a complete
    /// account justifies omitting a withheld key from its caller's delegations.
    #[allow(
        clippy::too_many_lines,
        reason = "closes attempt-capable key scopes, forwards withheld VarInit/ConstexprBody attempt edges, and finishes attempt links"
    )]
    pub(crate) fn close_attempt_key_with_omission(
        &mut self,
        id: KeyScopeId,
        close: CloseKind<'_>,
    ) -> (Option<SubstKeyId>, bool) {
        let index = id.0 as usize;
        debug_assert_eq!(
            index + 1,
            self.key_scopes.scopes.len(),
            "key scopes close in stack order"
        );
        // An inner scope left open fails with this one.
        while self.key_scopes.scopes.len() > index + 1 {
            let inner = KeyScopeId((self.key_scopes.scopes.len() - 1) as u32);
            let _ = self.close_attempt_key(inner, CloseKind::Aborted);
        }
        self.record_binding_edges_before_drain(&close);
        self.drain_base_choice_reads();
        // Capture before popping `s` whether this closing nested scope is
        // attached to an active reach frame that received its caller events
        // (§18.9.3, WP-5039): its share is flushed to the caller below.
        let attached_reach_frame = self.nested_scope_frame_home(id);
        let Some(mut s) = self.key_scopes.scopes.pop() else { return (None, false) };
        if let Some(f) = self.inst.stack.frames.get_mut(s.frame as usize)
            && f.key_scope == id.0 + 1
        {
            f.key_scope = 0;
        }
        let scope_ref = ScopeRef { index: id.0, serial: s.serial, flags: 0 };
        let pending_left = self.ast.written_refs.drain_subst_pending_for(scope_ref);
        let (key, omit_parent_edge) = if s.shadow_failed {
            // A shadow repeat stands in for a production `Skip` repeat, whose
            // binding and canonical-root probes (WP-4665) only run in `Skip`
            // mode: apply the same coverage check to the shadow's recorded
            // rows and root so the verifier leaves `WrittenRefs` unchanged.
            if let Some(existing) =
                self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra)
                && self.repeat_binding_or_root_differs(&s, existing)
            {
                s.skip_binding_diverged = true;
            }
            let existing = self.repeated_attempt_key(&s, close);
            if let Some(existing) = existing {
                self.compare_shadow_failed_repeat(&s, close, existing);
            }
            (existing, false)
        } else {
            match (s.mode, close) {
                (KeyMode::Record, CloseKind::Failed { reason, reached, stable }) => {
                    let shadow_replay =
                        self.key_scopes.shadow_alias_replays != 0 || s.shadow_dependent;
                    let committed = if stable {
                        self.finish_failed_key(&mut s, reason, reached, pending_left)
                    } else {
                        if !shadow_replay {
                            self.ast.written_refs.note_subst_not_completed(s.kind);
                        }
                        None
                    };
                    if !shadow_replay
                        && committed.is_none()
                        && s.events.iter().any(|e| matches!(e, ScopeEvent::Twin(..)))
                    {
                        self.ast.written_refs.note_subst_failed_run_no_remark();
                    }
                    (committed, false)
                }
                (KeyMode::Record, CloseKind::Completed(outcome)) => {
                    self.finish_recorded_key(&mut s, true, outcome, pending_left)
                }
                (KeyMode::Record, CloseKind::Aborted) => {
                    self.finish_recorded_key(&mut s, false, SubstOutcome::Substituted, pending_left)
                }
                (KeyMode::Skip, _) => (self.repeated_attempt_key(&s, close), false),
            }
        };
        if let Some(frame_home) = attached_reach_frame {
            self.flush_nested_frame_share(&s, frame_home);
        }
        if let Some(parent) = s.deferred_parent
            && !omit_parent_edge
        {
            self.key_scope_delegate_to(parent, s.kind, s.template, s.args, s.extra);
        }
        if key.is_none()
            && matches!(s.kind, SubstKind::VarInit | SubstKind::ConstexprBody)
            && !s.delegations.is_empty()
            && let Some(caller) = self.deduction_caller_mark()
        {
            let enclosing = KeyScopeId(caller.index);
            let delegs = std::mem::take(&mut s.delegations);
            for d in delegs {
                bump_inst_event_work();
                if matches!(d.kind, SubstKind::Deduction | SubstKind::PartialMatch) {
                    self.key_scope_delegate_to(enclosing, d.kind, d.template, d.args, d.extra);
                }
            }
        }
        let owner_key = key.or(s.existing_key).or_else(|| {
            matches!(close, CloseKind::Completed(_) | CloseKind::Failed { .. })
                .then(|| self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra))
                .flatten()
        });
        let shadow =
            s.shadow_failed || s.shadow_dependent || self.key_scopes.shadow_alias_replays != 0;
        self.settle_made_by(&s.events, owner_key, shadow);
        let attempt_keys = std::mem::take(&mut s.attempt_keys);
        let sfinae_attempt_keys = std::mem::take(&mut s.sfinae_attempt_keys);
        let open_collector = s.open_collector;
        let spec_mark = s.spec_mark;
        let tl_mark = s.tl_mark;
        let closing_serial = s.serial;
        self.finish_scope_attempt_keys(
            id,
            closing_serial,
            owner_key,
            open_collector,
            spec_mark,
            tl_mark,
            attempt_keys,
            sfinae_attempt_keys,
        );
        let shadow =
            s.shadow_failed || s.shadow_dependent || self.key_scopes.shadow_alias_replays != 0;
        let x4_charge = s.mode == KeyMode::Record
            && !s.shadow_failed
            && !s.shadow_dependent
            && owner_key.is_none()
            && charges_constant_evaluation(s.kind)
            && (s.has_miss()
                || s.events.iter().any(|e| matches!(e, ScopeEvent::ConstexprLookup(_))));
        // WP-4981: a key of another kind than an attempt is placed where it
        // was substituted, from the home the closed scope leaves.
        if !s.kind.is_selection_attempt()
            && let Some(k) = owner_key
        {
            self.note_selection_attempt_key(k);
        }
        let identity =
            SubstDelegation { kind: s.kind, template: s.template, args: s.args, extra: s.extra };
        self.recycle_key_scope(s);
        if x4_charge {
            self.note_extent_miss(None, ExtentChargeEvent::UncommittedScope);
        }
        if let Some(k) = owner_key
            && !shadow
        {
            self.conserve_child_key(Some(k), identity);
        }
        (key, omit_parent_edge)
    }

    /// Rule K (key conservation, spec/ast.md §18.14.11): key `key` (with
    /// `identity`; `None` when not committed yet) was committed, reused or
    /// answered by a cache while the innermost holder is an extent. A key
    /// holder records the edge itself; an extent publishes one bit and no
    /// edges, so it is charged now unless the key is certified, or keeps
    /// the edge pending when the verdict is not final yet. The one
    /// exemption is the `BaseClause` key of the extent's own class (D2:
    /// that key holds the charge).
    fn conserve_child_key(&mut self, key: Option<SubstKeyId>, identity: SubstDelegation) {
        if !self.records_written_refs() || !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let target = self.charge_target();
        if target.holder != ExtentHolder::Extent || target.suppressed {
            return;
        }
        let Some(ext) = self.key_scopes.extents.get(target.index) else { return };
        if ext.missed {
            return;
        }
        if identity.kind == SubstKind::BaseClause
            && self.base_clause_key_identity(ext.entity) == Some((identity.template, identity.args))
        {
            return;
        }
        let (certified, settled) = match key {
            Some(k) => self.key_certified_settled(k),
            None => (false, false),
        };
        if certified {
            return;
        }
        if !settled {
            let ext = &mut self.key_scopes.extents[target.index];
            if !ext.pending.contains(&identity) {
                ext.pending.push(identity);
            }
            return;
        }
        let counted =
            self.key_scopes.shadow_alias_replays == 0 && self.key_scopes.image_builds == 0;
        self.apply_extent_charge(target, counted, None, ExtentChargeEvent::ChildKey);
    }

    /// Resolves the innermost extent's pending edges (rule K) before it
    /// ends: one whose key is not certified by now (or was never
    /// committed, unless its target is provably trivial) charges it.
    fn resolve_extent_pending(&mut self) {
        let Some(ext) = self.key_scopes.extents.last_mut() else { return };
        if ext.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut ext.pending);
        if ext.missed {
            return;
        }
        let certified =
            pending.iter().all(|&d| match self.ast.written_refs.subst_delegation_key(d) {
                Some(k) => self.key_certified(k),
                None => self.delegation_trivial(d),
            });
        if !certified {
            let index = self.key_scopes.extents.len() - 1;
            let target = ChargeTarget {
                holder: ExtentHolder::Extent,
                index,
                serial: self.key_scopes.extents[index].serial,
                in_default: false,
                suppressed: false,
            };
            let counted =
                self.key_scopes.shadow_alias_replays == 0 && self.key_scopes.image_builds == 0;
            self.apply_extent_charge(target, counted, None, ExtentChargeEvent::ChildKey);
        }
    }

    fn recycle_key_scope(&mut self, mut s: KeyScope) {
        s.rows.clear();
        s.root.clear();
        s.events.clear();
        s.delegations.clear();
        s.delegation_set.clear();
        s.pending_exprs.clear();
        s.attempt_keys.clear();
        s.sfinae_attempt_keys.clear();
        self.key_scopes.pool.push(std::mem::take(&mut s.rows));
        self.key_scopes.root_pool.push(std::mem::take(&mut s.root));
        self.key_scopes.event_pool.push(std::mem::take(&mut s.events));
        self.key_scopes.deleg_pool.push(std::mem::take(&mut s.delegations));
        self.key_scopes.pending_pool.push(std::mem::take(&mut s.pending_exprs));
        self.key_scopes.attempt_pool.push(std::mem::take(&mut s.attempt_keys));
        self.key_scopes.attempt_pool.push(std::mem::take(&mut s.sfinae_attempt_keys));
        self.maybe_clear_trait_holders();
    }

    /// True for instantiation frame kinds that define a cached entity home
    /// (WP-4790 §2.1).
    #[inline]
    fn is_entity_frame_kind(k: FrameKind) -> bool {
        matches!(
            k,
            FrameKind::ClassInstantiation
                | FrameKind::MemberClass
                | FrameKind::Enum
                | FrameKind::MemberFunction
                | FrameKind::FunctionSpec
                | FrameKind::StaticDataMember
                | FrameKind::VarTemplateInstantiation
                | FrameKind::VarTemplateInit
                | FrameKind::Nsdmi
                | FrameKind::DefaultFunctionArg
                | FrameKind::ExceptionSpec
                | FrameKind::Annotation
        )
    }

    /// True when `raw_key_scope` (`frame.key_scope`, 1-based) owns a
    /// `SelectionHome::Key`. `VarInit` and `ConstexprBody` run inside an
    /// entity frame whose expressions and declarations already attach their
    /// selection attempts to `SelectionHome::Entity`, so they do not intercept
    /// selection places or create home boundaries (WP-4996).
    #[inline]
    fn selection_home_key_scope(&self, raw_key_scope: u32) -> u32 {
        if raw_key_scope != 0
            && self
                .key_scopes
                .scopes
                .get((raw_key_scope - 1) as usize)
                .is_some_and(|s| !matches!(s.kind, SubstKind::VarInit | SubstKind::ConstexprBody))
        {
            raw_key_scope
        } else {
            0
        }
    }

    /// Snapshot of the home-determining stacks (R1–R3, I5).
    #[inline]
    pub(crate) fn home_stamp(&self) -> HomeStamp {
        HomeStamp {
            frames: self.inst.stack.frames.len(),
            synth: self.synth.len(),
            const_eval: self.key_scopes.const_eval_stamps.len(),
            top_frame_key_scope: self
                .inst
                .stack
                .frames
                .last()
                .map_or(0, |f| self.selection_home_key_scope(f.key_scope)),
            spec_key: self.ast.written_refs.spec_key(),
            rebuild: self.in_written_current_instantiation_rebuild(),
        }
    }

    /// True if any home boundary opened or closed since `stamp` (R1–R3): an
    /// entity frame, a synth entry, a `LambdaSubstitution` frame, a
    /// `BuildingDeductionGuides` frame, a recording key scope, a spec-key
    /// override, a current-instantiation rebuild, or a constant-evaluation
    /// entry. When the hidden `fault_no_boundary` test hook is set, returns
    /// `false` so the sink's owner check is exercised in isolation (D7).
    pub(crate) fn has_boundary_since(&self, stamp: HomeStamp) -> bool {
        if self.key_scopes.fault_no_boundary {
            return false;
        }
        if self.synth.len() != stamp.synth
            || self.key_scopes.const_eval_stamps.len() != stamp.const_eval
            || self.inst.stack.frames.len() < stamp.frames
            || (stamp.frames > 0
                && self
                    .selection_home_key_scope(self.inst.stack.frames[stamp.frames - 1].key_scope)
                    != stamp.top_frame_key_scope)
            || self.ast.written_refs.spec_key() != stamp.spec_key
            || self.in_written_current_instantiation_rebuild() != stamp.rebuild
        {
            return true;
        }
        for f in &self.inst.stack.frames[stamp.frames..] {
            let ks = self.selection_home_key_scope(f.key_scope);
            if ks != 0 {
                let id = KeyScopeId(ks - 1);
                if self.key_scope_records(id)
                    || self
                        .key_scopes
                        .scopes
                        .get(id.0 as usize)
                        .and_then(|s| s.existing_key)
                        .is_some()
                {
                    return true;
                }
            }
            if Self::is_entity_frame_kind(f.kind)
                || matches!(
                    f.kind,
                    FrameKind::LambdaSubstitution | FrameKind::BuildingDeductionGuides
                )
            {
                return true;
            }
        }
        false
    }

    /// If `member` is a synthesized member of a non-template class, returns
    /// that class's canonical first declaration; otherwise `None`.
    fn synth_non_template_class(&self, member: DeclId) -> Option<DeclId> {
        let cls = self.ast.decls.get(member).ctx()?;
        let cls = self.ast.first(cls);
        if self.kind_of(cls) != DeclKind::CXXRecord {
            return None;
        }
        if self.ast.spec_info(cls).is_some() || self.ast.instantiated_from(cls).is_some() {
            return None;
        }
        Some(cls)
    }

    /// Pure function deriving the current selection-attempt home from
    /// `inst.stack.frames`, `synth`, and constant-evaluation stamps (§2.1).
    #[allow(
        clippy::too_many_lines,
        reason = "derives selection home across frame, synth, and const-eval stacks"
    )]
    pub(crate) fn selection_home(&self) -> SelectionHome {
        if self.in_written_current_instantiation_rebuild() {
            return SelectionHome::Unit;
        }
        let frames = &self.inst.stack.frames;
        let synth = &self.synth;
        let const_eval = &self.key_scopes.const_eval_stamps;
        let over = self.ast.written_refs.spec_key();
        let mut fi = frames.len();
        let si = synth.len();
        let ci = const_eval.len();
        let mut sat_of: Option<DeclId> = None;
        let mut fn_default_of: Option<DeclId> = None;
        loop {
            if si > 0 && synth[si - 1].inst_depth == fi {
                let member = self.ast.first(synth[si - 1].member);
                let synth_class = self.synth_non_template_class(member);
                // An implicitly declared special member or inheriting
                // constructor of an instantiated class has no template pattern
                // and is not serialized as a separate BMI member record;
                // attribute its home to the enclosing instantiated class
                // (WP-5031).
                let entity = if synth_class.is_none()
                    && self.ast.decls.get(member).has(DeclFlags::IMPLICIT)
                    && self.ast.instantiated_from(member).is_none()
                    && let Some(cls) = self.ast.decls.get(member).ctx()
                    && self.kind_of(self.ast.first(cls)) == DeclKind::CXXRecord
                {
                    self.ast.first(cls)
                } else {
                    member
                };
                return SelectionHome::Entity { entity, synth_class };
            }
            if ci > 0 && const_eval[ci - 1] == (fi, si) {
                return SelectionHome::Exempt(PlaceIncomplete::ConstEval);
            }
            if fi == 0 {
                break;
            }
            fi -= 1;
            let f = &frames[fi];
            let over_blocks = over.is_some_and(|(d, spec)| {
                fi < d as usize
                    && !(fi + 1 == d as usize
                        && f.kind == FrameKind::DeducedArgSubstitution
                        && f.key_scope != 0
                        && sat_of.is_none()
                        && fn_default_of.is_none()
                        && self.key_scopes.scopes.get((f.key_scope - 1) as usize).is_some_and(
                            |s| {
                                s.kind == SubstKind::Deduction
                                    && self.ast.spec_info(spec).is_some_and(|(_, info)| {
                                        self.ast.first(info.template) == s.template
                                    })
                            },
                        ))
            });
            if over_blocks {
                let (_, s) = over.expect("checked");
                return SelectionHome::Entity { entity: self.ast.first(s), synth_class: None };
            }
            let ks = self.selection_home_key_scope(f.key_scope);
            if ks != 0 {
                let id = KeyScopeId(ks - 1);
                let matches_sat =
                    sat_of.is_none_or(|e| f.kind.is_satisfaction_check() && f.entity == e);
                let def_ok = fn_default_of.is_none_or(|ft| {
                    self.key_scopes
                        .scopes
                        .get(id.0 as usize)
                        .is_some_and(|s| s.kind == SubstKind::Deduction && s.template == ft)
                });
                if matches_sat && def_ok {
                    let records = self.key_scope_records(id);
                    let existing =
                        self.key_scopes.scopes.get(id.0 as usize).and_then(|s| s.existing_key);
                    if records || existing.is_some() {
                        return SelectionHome::Key(id);
                    }
                }
            }
            match f.kind {
                FrameKind::BuildingDeductionGuides => {
                    return SelectionHome::Exempt(PlaceIncomplete::DeductionGuide);
                }
                FrameKind::ClassInstantiation
                | FrameKind::MemberClass
                | FrameKind::Enum
                | FrameKind::MemberFunction
                | FrameKind::FunctionSpec
                | FrameKind::StaticDataMember
                | FrameKind::VarTemplateInstantiation
                | FrameKind::VarTemplateInit
                | FrameKind::Nsdmi
                | FrameKind::DefaultFunctionArg
                | FrameKind::ExceptionSpec
                | FrameKind::Annotation => {
                    return SelectionHome::Entity {
                        entity: self.ast.first(f.entity),
                        synth_class: None,
                    };
                }
                FrameKind::ConstraintSubstitution => {
                    if sat_of.is_none()
                        && !matches!(
                            self.kind_of(f.entity),
                            DeclKind::RequiresExprBody | DeclKind::TranslationUnit
                        )
                    {
                        sat_of = Some(f.entity);
                    }
                }
                FrameKind::DefaultTemplateArg => {
                    if fn_default_of.is_none()
                        && self.kind_of(f.template) == DeclKind::FunctionTemplate
                    {
                        fn_default_of = Some(self.ast.first(f.template));
                    }
                }
                FrameKind::LambdaSubstitution
                | FrameKind::BindingInit
                | FrameKind::RequirementInstantiation
                | FrameKind::AliasTemplate
                | FrameKind::PriorArgSubstitution
                | FrameKind::PartialSpecDeduction
                | FrameKind::DeducedArgSubstitution
                | FrameKind::ExplicitArgSubstitution
                | FrameKind::ConstraintsCheck
                | FrameKind::ConceptCheck
                | FrameKind::DefaultArgChecking
                | FrameKind::PartialOrderingTtp
                | FrameKind::MetaSubstitution => {}
            }
        }
        if let Some((_, s)) = over {
            return SelectionHome::Entity { entity: self.ast.first(s), synth_class: None };
        }
        SelectionHome::Unit
    }

    /// Whether the current selection home is inside a template substitution
    /// (spec/ast.md §18.14.12 backstop): an instantiation or substitution
    /// frame (`inst.stack`) is open above the innermost synthesized-member
    /// boundary, and the frame is not a structured-binding initializer
    /// (`BindingInit`, built outside templates too). A synthesized special
    /// member defined inside an instantiation is its own home and is not a
    /// substitution, nor is a current-instantiation rebuild.
    pub(crate) fn in_template_substitution(&self) -> bool {
        if self.in_written_current_instantiation_rebuild() {
            return false;
        }
        let frames = &self.inst.stack.frames;
        let floor = self.synth.last().map_or(0, |s| s.inst_depth);
        frames
            .get(floor..)
            .is_some_and(|open| open.iter().any(|f| f.kind != FrameKind::BindingInit))
    }

    /// Whether the innermost instantiation frame replays a class template's
    /// definition (`ClassInstantiation` or `MemberClass`): its base clause or
    /// a member declaration, not a function body or an initializer
    /// (spec/ast.md §18.14.12, WP-4981).
    fn in_class_definition_replay(&self) -> bool {
        let floor = self.synth.last().map_or(0, |s| s.inst_depth);
        let frames = self.inst.stack.frames.get(floor..).unwrap_or_default();
        frames.last().is_some_and(|f| {
            matches!(f.kind, FrameKind::ClassInstantiation | FrameKind::MemberClass)
        })
    }

    /// Pushes a D3 constant-evaluation boundary stamp when `lend_oven` re-enters
    /// sema from the Oven.
    #[inline]
    pub(crate) fn push_const_eval_stamp(&mut self) -> bool {
        if !self.ast.written_refs.subst_keys_on() {
            return false;
        }
        self.key_scopes.const_eval_stamps.push((self.inst.stack.frames.len(), self.synth.len()));
        true
    }

    /// Pops the D3 constant-evaluation boundary stamp pushed by
    /// [`Self::push_const_eval_stamp`].
    #[inline]
    pub(crate) fn pop_const_eval_stamp(&mut self, pushed: bool) {
        if pushed {
            self.key_scopes.const_eval_stamps.pop();
        }
    }

    /// The current non-exempt [`NotedHome`], or `None` in an exempt home.
    fn current_noted_home(&self) -> Option<NotedHome> {
        match self.selection_home() {
            SelectionHome::Unit => Some(NotedHome::Unit),
            SelectionHome::Entity { entity, synth_class } => {
                Some(NotedHome::Entity { entity, synth_class })
            }
            SelectionHome::Key(scope) => {
                let serial = self.key_scopes.scopes[scope.0 as usize].serial;
                Some(NotedHome::Key { scope, serial })
            }
            SelectionHome::Exempt(_) => None,
        }
    }

    /// Constructor 1 of [`NotedAttempt`] (WP-4790 D6): stamps `key` with the
    /// current `selection_home()`, or flags `PLACE_INCOMPLETE(reason)` and
    /// returns `None` in an exempt home.
    fn stamp_attempt(&mut self, key: SubstKeyId) -> Option<NotedAttempt> {
        match self.selection_home() {
            SelectionHome::Exempt(reason) => {
                self.ast.written_refs.note_place_incomplete(key, reason);
                None
            }
            SelectionHome::Unit => Some(NotedAttempt { key, home: NotedHome::Unit }),
            SelectionHome::Entity { entity, synth_class } => {
                Some(NotedAttempt { key, home: NotedHome::Entity { entity, synth_class } })
            }
            SelectionHome::Key(scope) => {
                let serial = self.key_scopes.scopes[scope.0 as usize].serial;
                Some(NotedAttempt { key, home: NotedHome::Key { scope, serial } })
            }
        }
    }

    /// Constructor 2 of [`NotedAttempt`] (WP-4790 D6): called ONLY when a key
    /// scope closes without committing a key. Requires `a.home` to match the
    /// closing scope `(closing_scope, closing_serial)` and restamps to the now-
    /// current enclosing home; on mismatch, rejects and marks `PLACE_INCOMPLETE`.
    fn rehome(
        &mut self,
        a: NotedAttempt,
        closing_scope: KeyScopeId,
        closing_serial: u32,
    ) -> Option<NotedAttempt> {
        if a.home != (NotedHome::Key { scope: closing_scope, serial: closing_serial }) {
            let owner = self.attempt_owner_for_noted(a.home);
            self.ast.written_refs.note_rejected_attempt(None, a.key, owner);
            return None;
        }
        self.stamp_attempt(a.key)
    }

    #[inline]
    fn attempt_owner_for_noted(&self, home: NotedHome) -> AttemptOwner {
        match home {
            NotedHome::Unit => AttemptOwner::Unit,
            NotedHome::Entity { entity, synth_class } => {
                AttemptOwner::Entity { entity, synth_class }
            }
            NotedHome::Key { scope, serial } => self
                .key_scopes
                .scopes
                .get(scope.0 as usize)
                .filter(|s| s.serial == serial)
                .map_or(AttemptOwner::Key { key: None, spec_mark: 0, tl_mark: 0 }, |s| {
                    AttemptOwner::Key { key: None, spec_mark: s.spec_mark, tl_mark: s.tl_mark }
                }),
        }
    }

    /// The single `Ast::link_attempt` call in `kiln_sema` outside tests
    /// (WP-4790 D6).
    #[inline]
    fn sink_link(&mut self, place: SelectionPlace, key: SubstKeyId, owner: AttemptOwner) {
        let _ = self.ast.link_attempt(place, key, owner);
    }

    /// The checked sink in `kiln_sema` (WP-4790): routes solely by `a.home`,
    /// never reads `selection_home()`, checks the performer's head location
    /// against the linked row under `KILN_VERIFY_WRITTEN_REFS=1`, and flags
    /// keys with `performer.unswept_reason()` when `performer` carries no row.
    fn sink_attempt(&mut self, performer: Performer, a: NotedAttempt) {
        let place = performer.place();
        let owner = match a.home {
            NotedHome::Unit => AttemptOwner::Unit,
            NotedHome::Entity { entity, synth_class } => {
                AttemptOwner::Entity { entity, synth_class }
            }
            NotedHome::Key { scope, serial } => {
                let Some(s) = self.key_scopes.scopes.get(scope.0 as usize) else {
                    self.ast.written_refs.note_rejected_attempt(
                        place,
                        a.key,
                        AttemptOwner::Key { key: None, spec_mark: 0, tl_mark: 0 },
                    );
                    return;
                };
                if s.serial != serial {
                    self.ast.written_refs.note_rejected_attempt(
                        place,
                        a.key,
                        AttemptOwner::Key { key: None, spec_mark: 0, tl_mark: 0 },
                    );
                    return;
                }
                let (spec_mark, tl_mark) = (s.spec_mark, s.tl_mark);
                let is_fresh_row = match place {
                    Some(p @ SelectionPlace::Spec(sid)) => {
                        sid.index() >= spec_mark && self.ast.written_refs.is_selection_place_live(p)
                    }
                    Some(p @ SelectionPlace::TokenLess(tl)) => {
                        tl.index() >= tl_mark && self.ast.written_refs.is_selection_place_live(p)
                    }
                    _ => false,
                };
                if is_fresh_row {
                    push_attempt(
                        &mut self.key_scopes.scopes[scope.0 as usize].sfinae_attempt_keys,
                        a,
                    );
                    AttemptOwner::Key { key: None, spec_mark, tl_mark }
                } else {
                    push_attempt(&mut self.key_scopes.scopes[scope.0 as usize].attempt_keys, a);
                    return;
                }
            }
        };
        let Some(place) = place else {
            self.ast.written_refs.note_place_incomplete(a.key, performer.unswept_reason());
            return;
        };
        if self.key_scopes.verified_inst_patterns.is_some()
            && self.is_attempt_key(a.key)
            && let Some(row_loc) =
                self.ast.written_refs.selection_place_head_mismatch(place, performer.head())
        {
            self.ast.written_refs.note_misheaded_attempt(place, a.key, performer.head(), row_loc);
            return;
        }
        // WP-4981: a key of another kind than an attempt is checked in every
        // mode (its dump must not depend on the verifier) and, misheaded, is
        // refused as unswept by the performer's kind ("head or refuse").
        if !self.is_attempt_key(a.key)
            && self
                .ast
                .written_refs
                .selection_place_head_mismatch(place, performer.head())
                .is_some()
        {
            self.ast.written_refs.note_place_incomplete(a.key, performer.unswept_reason());
            return;
        }
        self.sink_link(place, a.key, owner);
    }

    /// Index of the innermost open collector in the current home (if any).
    fn innermost_collector_index(&self) -> Option<usize> {
        let last_idx = self.key_scopes.attempt_collectors.len().checked_sub(1)?;
        let c = &self.key_scopes.attempt_collectors[last_idx];
        let cur_home = self.current_noted_home()?;
        (c.home == Some(cur_home) && !self.has_boundary_since(c.stamp)).then_some(last_idx)
    }

    /// True if the current home has a local attempt sink (`Key(s)` or an
    /// innermost collector opened without crossing a home boundary).
    #[inline]
    pub(crate) fn has_local_attempt_sink(&self) -> bool {
        matches!(self.selection_home(), SelectionHome::Key(_))
            || self.innermost_collector_index().is_some()
    }

    /// Pushes a selection-place attempt collector frame (R1–R2, D6). Returns
    /// `false` without allocating when `-fkiln-written-ref-keys` is off.
    #[inline]
    pub fn push_attempt_collector(&mut self) -> bool {
        if !self.ast.written_refs.subst_keys_on() {
            return false;
        }
        let buf = self.key_scopes.attempt_pool.pop().unwrap_or_default();
        let stamp = self.home_stamp();
        let home = self.current_noted_home();
        self.key_scopes.attempt_collectors.push(AttemptCollector { stamp, home, buf });
        true
    }

    /// Pops the innermost selection-place attempt collector frame (R2).
    #[inline]
    pub fn pop_attempt_collector(&mut self) -> AttemptBuf {
        self.key_scopes.attempt_collectors.pop().map_or_else(Vec::new, |c| c.buf)
    }

    /// Returns a cleared attempt buffer to the pool (bounded so an outlier
    /// burst cannot pin large scratch capacity across the whole TU).
    #[inline]
    pub(crate) fn recycle_attempt_vec(&mut self, mut v: AttemptBuf) {
        if v.capacity() != 0 && v.capacity() <= 64 && self.key_scopes.attempt_pool.len() < 32 {
            v.clear();
            self.key_scopes.attempt_pool.push(v);
        }
    }

    /// Merges stamped attempts from `src` into `dst` (preserving note-time
    /// stamps) and recycles `src` (WP-4790 D6).
    #[inline]
    pub(crate) fn merge_attempts(&mut self, dst: &mut AttemptBuf, src: AttemptBuf) {
        for &a in &src {
            push_attempt(dst, a);
        }
        self.recycle_attempt_vec(src);
    }

    /// Routes an already-stamped attempt `a` within the current home (R1, I5),
    /// preserving `a`'s note-time stamp.
    fn route_attempt(&mut self, a: NotedAttempt) {
        match self.selection_home() {
            SelectionHome::Exempt(_) => {
                let owner = self.attempt_owner_for_noted(a.home);
                self.ast.written_refs.note_rejected_attempt(None, a.key, owner);
            }
            SelectionHome::Key(scope_id) => {
                let serial = self.key_scopes.scopes[scope_id.0 as usize].serial;
                let cur_home = NotedHome::Key { scope: scope_id, serial };
                if let Some(c) = self.key_scopes.attempt_collectors.last()
                    && !self.has_boundary_since(c.stamp)
                    // WP-4981: a key of another kind than an attempt that
                    // closes beside a collector of another home is placed
                    // at the enclosing key instead.
                    && (c.home == Some(cur_home) || self.is_attempt_key(a.key))
                {
                    if !self.key_scopes.fault_no_boundary {
                        debug_assert_eq!(
                            c.home,
                            Some(cur_home),
                            "I5: collector home changed without a home boundary"
                        );
                    }
                    push_attempt(
                        &mut self.key_scopes.attempt_collectors.last_mut().unwrap().buf,
                        a,
                    );
                    return;
                }
                push_attempt(&mut self.key_scopes.scopes[scope_id.0 as usize].attempt_keys, a);
            }
            home @ (SelectionHome::Unit | SelectionHome::Entity { .. }) => {
                let cur_home = match home {
                    SelectionHome::Unit => NotedHome::Unit,
                    SelectionHome::Entity { entity, synth_class } => {
                        NotedHome::Entity { entity, synth_class }
                    }
                    _ => unreachable!(),
                };
                if let Some(c) = self.key_scopes.attempt_collectors.last()
                    && !self.has_boundary_since(c.stamp)
                {
                    // WP-4981: a key of another kind than an attempt can
                    // close in a home entered without a boundary (a
                    // constraint checked in its template's context); the
                    // collector open there belongs to another home.
                    if c.home != Some(cur_home) && !self.is_attempt_key(a.key) {
                        self.ast
                            .written_refs
                            .note_place_incomplete(a.key, PlaceIncomplete::UnsweptAmbient);
                        return;
                    }
                    if !self.key_scopes.fault_no_boundary {
                        debug_assert_eq!(
                            c.home,
                            Some(cur_home),
                            "I5: collector home changed without a home boundary"
                        );
                    }
                    push_attempt(
                        &mut self.key_scopes.attempt_collectors.last_mut().unwrap().buf,
                        a,
                    );
                    return;
                }
                if let Some(performer) = self.current_declared_performer() {
                    // A token-less conversion row declared with
                    // `with_selection_place` is held like one attached
                    // after the fact (`attach_selection_attempts_held`).
                    let held = self.held_conversion_place(performer);
                    let to = if self.refuses_held(held, a) {
                        Performer::unswept(SiteKind::SpecReplay)
                    } else {
                        performer
                    };
                    self.sink_attempt(to, a);
                    return;
                }
                // Fail-closed backstop (spec/ast.md §18.14.12): inside a
                // template substitution, a selection no site wrapped with a
                // performer is a pattern construct's replay whose head was
                // not threaded through. It is refused as
                // `unswept:spec-replay`, never guessed from rows. Outside a
                // substitution there is no replay to blame: `Unplaced`.
                if self.in_template_substitution() {
                    // WP-4981: a key of another kind than an attempt
                    // substituted while a class template's definition (a
                    // base clause or a member declaration) is replayed has
                    // no row to own it: `class-definition`.
                    if !self.is_attempt_key(a.key) && self.in_class_definition_replay() {
                        self.ast
                            .written_refs
                            .note_place_incomplete(a.key, PlaceIncomplete::ClassDefinition);
                        return;
                    }
                    self.sink_attempt(Performer::unswept(SiteKind::SpecReplay), a);
                    return;
                }
                // WP-4981: no site sweeps a key of another kind than an
                // attempt there (an explicit specialization or instantiation
                // head, a compiler-initiated check): `unswept:hook`.
                let reason = if self.is_attempt_key(a.key) {
                    PlaceIncomplete::Unplaced
                } else {
                    PlaceIncomplete::UnsweptHook
                };
                self.ast.written_refs.note_place_incomplete(a.key, reason);
            }
        }
    }

    /// Whether `key` is a `Deduction` or `PartialMatch` key, a candidate a
    /// selection tries (WP-4981: every other kind is placed too, but never
    /// makes a site create an on-demand row).
    #[inline]
    fn is_attempt_key(&self, key: SubstKeyId) -> bool {
        self.ast.written_refs.subst_key(key).kind.is_selection_attempt()
    }

    /// Before a site creates an on-demand token-less row for `attempts`
    /// (spec/ast.md §18.15.2): when they hold no `Deduction` or
    /// `PartialMatch` key, only keys of other kinds, no row is created for
    /// them; they are marked `unswept:hook` and `attempts` is emptied
    /// (WP-4981). Returns whether it was.
    pub(crate) fn shed_non_attempt_keys(&mut self, attempts: &mut AttemptBuf) -> bool {
        if attempts.is_empty() || attempts.iter().any(|a| self.is_attempt_key(a.key)) {
            return false;
        }
        for a in attempts.drain(..) {
            self.ast.written_refs.note_place_incomplete(a.key, PlaceIncomplete::UnsweptHook);
        }
        true
    }

    /// Records a `Deduction` or `PartialMatch` key stamped with the current
    /// home (R1, D6):
    /// 1. In `Exempt(r)`, marks `PLACE_INCOMPLETE(r)`.
    /// 2. In `Key(s)`, appends to the innermost collector opened inside `s`,
    ///    else to `s.attempt_keys`.
    /// 3. In `Unit`/`Entity`, appends to the innermost collector with no
    ///    boundary since open, else sends to `sink_attempt` with the innermost
    ///    declared performer (`with_selection_place`) with no boundary since
    ///    open, else marks `PLACE_INCOMPLETE(Unplaced)`. Never falls through to
    ///    an outer home.
    ///
    /// A key of another kind (WP-4981) is placed by the same rule, except
    /// that it skips a collector of another home, is `class-definition` or
    /// `unswept:hook` where an attempt would be `unswept:spec-replay` or
    /// `Unplaced` (see `route_attempt`), and never makes a site create an
    /// on-demand row (`shed_non_attempt_keys`).
    pub(crate) fn note_selection_attempt_key(&mut self, key: SubstKeyId) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let Some(a) = self.stamp_attempt(key) else {
            return;
        };
        self.route_attempt(a);
    }

    /// Places a key of another kind than an attempt (`Alias`, `DefaultArg`,
    /// `Satisfaction`, `NttpType`) where it was substituted or reused
    /// (spec/ast.md §18.14.12, WP-4981): the committed key of identity `d`,
    /// if any, is routed like an attempt from the current home, to the
    /// enclosing key (`Subst`), the site's collector or declared performer,
    /// or a fail-closed `PLACE_INCOMPLETE` reason. A substitution that ran
    /// under a key scope is placed when that scope closes; this is for a
    /// reuse that opened none (a cached result).
    pub(crate) fn note_subst_key_use(&mut self, d: SubstDelegation) {
        if !self.ast.written_refs.subst_keys_on() || d.kind.is_selection_attempt() {
            return;
        }
        if let Some(k) = self.ast.written_refs.subst_delegation_key(d) {
            self.note_selection_attempt_key(k);
        }
    }

    /// Test hook: stamps `key` in the current home and sends it directly to
    /// [`Self::sink_attempt`] with `performer` (used by verifier negative tests
    /// to assert `"misheaded link"` detection).
    #[doc(hidden)]
    pub fn test_sink_attempt_key(&mut self, performer: Performer, key: SubstKeyId) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        if let Some(a) = self.stamp_attempt(key) {
            self.sink_attempt(performer, a);
        }
    }

    /// Links collected stamped attempts to `performer` through
    /// [`Self::sink_attempt`] and recycles the buffer (R2, D6).
    pub fn attach_selection_attempts(&mut self, performer: Performer, attempts: AttemptBuf) {
        for &a in &attempts {
            self.sink_attempt(performer, a);
        }
        self.recycle_attempt_vec(attempts);
    }

    /// [`Self::attach_selection_attempts`] for a `performer` that may be a
    /// token-less conversion row (`ConvertingCtor`, `ConversionFunction`,
    /// `BuiltinConversion` or `ConditionalArm`) held apart from the
    /// attempts' home (spec/ast.md §18.14.12): such a row built while
    /// substituting an alias template, a default template argument or a
    /// constraint whose delegation opened no key scope is held by that
    /// template (`spec`), while the attempts are stamped with the enclosing
    /// `Unit` or `Entity` home, which cannot own it. Each such attempt is
    /// refused as `unswept:spec-replay` (the replay is not keyed) instead of
    /// being rejected by the sink and left `Unplaced`; every other attempt is
    /// linked at `performer` exactly as by `attach_selection_attempts`.
    pub(crate) fn attach_selection_attempts_held(
        &mut self,
        performer: Performer,
        attempts: AttemptBuf,
    ) {
        let held = self.held_conversion_place(performer);
        for &a in &attempts {
            let to = if self.refuses_held(held, a) {
                Performer::unswept(SiteKind::SpecReplay)
            } else {
                performer
            };
            self.sink_attempt(to, a);
        }
        self.recycle_attempt_vec(attempts);
    }

    /// The place of `performer` when it is a live token-less conversion row
    /// held by a specialization (`spec`) and a substitution is open: the
    /// only rows [`Self::refuses_held`] refuses attempts at.
    fn held_conversion_place(&self, performer: Performer) -> Option<SelectionPlace> {
        use kiln_ast::written_refs::TokenLessRole as R;
        let p @ SelectionPlace::TokenLess(tl) = performer.place()? else {
            return None;
        };
        if !self.ast.written_refs.is_selection_place_live(p) {
            return None;
        }
        let row = self.ast.written_refs.token_less(tl);
        let conversion = matches!(
            row.role,
            R::ConvertingCtor | R::ConversionFunction | R::BuiltinConversion | R::ConditionalArm
        );
        (conversion && row.spec.is_some() && self.in_template_substitution()).then_some(p)
    }

    /// True when the sink would reject `a` at the `held` conversion row
    /// because `a`'s `Unit`/`Entity` home cannot own it (the sink's own owner
    /// check). Key-homed attempts are never refused here.
    fn refuses_held(&self, held: Option<SelectionPlace>, a: NotedAttempt) -> bool {
        let Some(p) = held else {
            return false;
        };
        let owner = match a.home {
            NotedHome::Unit => AttemptOwner::Unit,
            NotedHome::Entity { entity, synth_class } => {
                AttemptOwner::Entity { entity, synth_class }
            }
            NotedHome::Key { .. } => return false,
        };
        !self.ast.attempt_place_matches_owner(p, owner)
    }

    /// Runs `f` inside an attempt collector when `performer` is `Some`,
    /// attaching collected attempts directly to `performer` so a nested
    /// selection claims its own place even inside an enclosing construct's
    /// collector (R2).
    pub(crate) fn with_collected_selection_place<R>(
        &mut self,
        performer: Option<Performer>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let collecting = performer.is_some() && self.push_attempt_collector();
        let r = f(self);
        if collecting {
            let attempts = self.pop_attempt_collector();
            if !attempts.is_empty() {
                self.attach_selection_attempts(performer.unwrap(), attempts);
            }
        }
        r
    }

    /// Links collected stamped attempts to every performer in `performers`
    /// through [`Self::sink_attempt`], or propagates if `performers` is empty.
    pub(crate) fn attach_selection_attempts_to_places(
        &mut self,
        performers: &[Performer],
        attempts: AttemptBuf,
    ) {
        if attempts.is_empty() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        if performers.is_empty() {
            self.propagate_selection_attempts(attempts);
            return;
        }
        for &performer in performers {
            for &a in &attempts {
                self.sink_attempt(performer, a);
            }
        }
        self.recycle_attempt_vec(attempts);
    }

    /// Propagates unclaimed stamped attempts within the current home (R1, D6)
    /// without re-stamping, and recycles the buffer. Never crosses a home
    /// boundary.
    pub fn propagate_selection_attempts(&mut self, attempts: AttemptBuf) {
        for &a in &attempts {
            self.route_attempt(a);
        }
        self.recycle_attempt_vec(attempts);
    }

    /// Marks unattributed attempts as `PLACE_INCOMPLETE(Unplaced)` without
    /// linking them to a wrong arm or enclosing place, and recycles the buffer.
    pub(crate) fn mark_attempts_unplaced(&mut self, attempts: AttemptBuf) {
        for &a in &attempts {
            self.ast.written_refs.note_place_incomplete(a.key, PlaceIncomplete::Unplaced);
        }
        self.recycle_attempt_vec(attempts);
    }

    /// Stashes collected stamped attempts for expression `expr` as a hand-over
    /// within the same full-expression (R4; verified empty when its home ends).
    pub fn stash_expr_attempts(&mut self, expr: ExprId, attempts: AttemptBuf) {
        if attempts.is_empty() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        let stamp = self.home_stamp();
        let loc = self.ast.exprs.get(expr).loc();
        match self.key_scopes.expr_attempts.entry(expr) {
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert((stamp, loc, attempts));
            }
            std::collections::hash_map::Entry::Occupied(mut e) => {
                let dst = &mut e.get_mut().2;
                for &a in &attempts {
                    push_attempt(dst, a);
                }
                self.recycle_attempt_vec(attempts);
            }
        }
    }

    /// Takes stashed stamped attempts for `expr`, if any (R4 hand-over).
    #[inline]
    pub(crate) fn take_expr_attempts(&mut self, expr: ExprId) -> AttemptBuf {
        if self.key_scopes.expr_attempts.is_empty() {
            return Vec::new();
        }
        self.key_scopes.expr_attempts.remove(&expr).map_or_else(Vec::new, |(_, _, v)| v)
    }

    /// Drains any stashed expression attempts for synthetic expressions built
    /// since `expr_mark` (for example inside type-trait evaluation) into `out`,
    /// preserving their note-time home stamps.
    pub(crate) fn drain_expr_attempts_since(&mut self, expr_mark: usize, out: &mut AttemptBuf) {
        if self.key_scopes.expr_attempts.is_empty() {
            return;
        }
        let matching: Vec<ExprId> = self
            .key_scopes
            .expr_attempts
            .keys()
            .copied()
            .filter(|e| e.index() as usize >= expr_mark)
            .collect();
        for e in matching {
            if let Some((_, _, v)) = self.key_scopes.expr_attempts.remove(&e) {
                self.merge_attempts(out, v);
            }
        }
    }

    /// Drains any `expr_attempts` stashed since `expr_mark` and propagates them
    /// in the current home (used inside `in_sfinae` trait probes before the
    /// SFINAE frame pops and checks for dangling hand-overs).
    #[inline]
    pub(crate) fn drain_and_propagate_expr_attempts_since(&mut self, expr_mark: usize) {
        if !self.ast.written_refs.subst_keys_on() || self.key_scopes.expr_attempts.is_empty() {
            return;
        }
        let mut drained = self.key_scopes.attempt_pool.pop().unwrap_or_default();
        self.drain_expr_attempts_since(expr_mark, &mut drained);
        if drained.is_empty() {
            self.recycle_attempt_vec(drained);
        } else {
            self.propagate_selection_attempts(drained);
        }
    }

    /// Clears transient non-template expression-place maps once no function,
    /// template pattern, instantiation, synthesis, collector, or declared place
    /// is open.
    pub(crate) fn clear_local_expr_places_if_idle(&mut self) {
        if (self.key_scopes.local_expr_rows.is_empty()
            && self.key_scopes.local_expr_types.is_empty())
            || self.in_template()
            || self.func.is_some()
            || !self.fn_saved.is_empty()
            || !self.inst.stack.frames.is_empty()
            || !self.synth.is_empty()
            || !self.key_scopes.attempt_collectors.is_empty()
            || !self.key_scopes.declared_places.is_empty()
        {
            return;
        }
        self.key_scopes.local_expr_rows.clear();
        if self.key_scopes.local_expr_rows.capacity() > 4096 {
            self.key_scopes.local_expr_rows.shrink_to(256);
        }
        self.key_scopes.local_expr_types.clear();
        if self.key_scopes.local_expr_types.capacity() > 4096 {
            self.key_scopes.local_expr_types.shrink_to(256);
        }
    }

    /// Checks whether any `expr_attempts` hand-over stash outlived the frame or
    /// synth context that created it (§2.3 check 4).
    pub(crate) fn check_dangling_expr_attempts_on_home_exit(&mut self) {
        self.clear_local_expr_places_if_idle();
        if self.key_scopes.expr_attempts.is_empty() {
            return;
        }
        let cur_frames = self.inst.stack.frames.len();
        let cur_synth = self.synth.len();
        let stale: Vec<ExprId> = self
            .key_scopes
            .expr_attempts
            .iter()
            .filter_map(|(&e, (st, _, _))| {
                (st.frames > cur_frames || st.synth > cur_synth).then_some(e)
            })
            .collect();
        for e in stale {
            if let Some((_, loc, keys)) = self.key_scopes.expr_attempts.remove(&e) {
                for &a in &keys {
                    self.ast.written_refs.note_dangling_handover(loc, a.key());
                }
                self.recycle_attempt_vec(keys);
            }
        }
    }

    /// Drains any remaining `expr_attempts` hand-over stashes at end of TU as
    /// dangling hand-overs for verification (§2.3 check 4).
    pub(crate) fn flush_dangling_expr_attempts_at_eof(&mut self) {
        self.key_scopes.local_expr_rows.clear();
        self.key_scopes.local_expr_types.clear();
        if self.key_scopes.expr_attempts.is_empty() {
            return;
        }
        let entries: Vec<_> = self.key_scopes.expr_attempts.drain().collect();
        for (_, (_, loc, keys)) in entries {
            for &a in &keys {
                self.ast.written_refs.note_dangling_handover(loc, a.key());
            }
            self.recycle_attempt_vec(keys);
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "carries the popped key scope's closing stamp, marks, and attempt buffers"
    )]
    fn finish_scope_attempt_keys(
        &mut self,
        closing_scope: KeyScopeId,
        closing_serial: u32,
        owner_key: Option<SubstKeyId>,
        open_collector: Option<usize>,
        spec_mark: usize,
        tl_mark: usize,
        attempt_keys: AttemptBuf,
        sfinae_attempt_keys: AttemptBuf,
    ) {
        let expected_home = NotedHome::Key { scope: closing_scope, serial: closing_serial };
        if let Some(owner) = owner_key {
            let place = SelectionPlace::Subst(owner);
            let owner_info = AttemptOwner::Key { key: Some(owner), spec_mark, tl_mark };
            for &a in &attempt_keys {
                if a.home == expected_home {
                    self.sink_link(place, a.key, owner_info);
                } else {
                    let bad_owner = self.attempt_owner_for_noted(a.home);
                    self.ast.written_refs.note_rejected_attempt(Some(place), a.key, bad_owner);
                }
            }
            for &a in &sfinae_attempt_keys {
                if a.home != expected_home {
                    let bad_owner = self.attempt_owner_for_noted(a.home);
                    self.ast.written_refs.note_rejected_attempt(Some(place), a.key, bad_owner);
                } else if self.ast.written_refs.subst_attempt_places(a.key).is_empty() {
                    self.sink_link(place, a.key, owner_info);
                }
            }
            self.recycle_attempt_vec(attempt_keys);
            self.recycle_attempt_vec(sfinae_attempt_keys);
        } else {
            // R2 + D6: a key scope closing without a key restamps its attempts
            // to the enclosing home (requiring every attempt to carry the
            // closing scope's stamp) and hands them to the collector that was
            // innermost when the scope opened, else routes them in the
            // enclosing home.
            let target_collector = open_collector.filter(|&idx| {
                self.key_scopes
                    .attempt_collectors
                    .get(idx)
                    .is_some_and(|c| !self.has_boundary_since(c.stamp))
            });
            for &a in &attempt_keys {
                if let Some(restamped) = self.rehome(a, closing_scope, closing_serial) {
                    if let Some(idx) = target_collector {
                        push_attempt(&mut self.key_scopes.attempt_collectors[idx].buf, restamped);
                    } else {
                        self.route_attempt(restamped);
                    }
                }
            }
            for &a in &sfinae_attempt_keys {
                if a.home != expected_home {
                    let bad_owner = self.attempt_owner_for_noted(a.home);
                    self.ast.written_refs.note_rejected_attempt(None, a.key, bad_owner);
                } else if self.ast.written_refs.subst_attempt_places(a.key).is_empty()
                    && let Some(restamped) = self.rehome(a, closing_scope, closing_serial)
                {
                    if let Some(idx) = target_collector {
                        push_attempt(&mut self.key_scopes.attempt_collectors[idx].buf, restamped);
                    } else {
                        self.route_attempt(restamped);
                    }
                }
            }
            self.recycle_attempt_vec(attempt_keys);
            self.recycle_attempt_vec(sfinae_attempt_keys);
        }
    }

    /// Collects committed `PartialMatch` keys for class/variable specialization
    /// `spec` from `ast.written_refs` if not already cached in `spec_partial_keys`
    /// (covers specializations restored from PCH or BMI).
    fn ensure_spec_partial_keys_cached(&mut self, spec: DeclId) {
        if self.key_scopes.spec_partial_keys.contains_key(&spec) {
            return;
        }
        let Some((_, info)) = self.ast.spec_info(spec) else { return };
        if info.kind == SpecKind::ExplicitSpecialization {
            return;
        }
        let tmpl = info.template;
        let canonical = self.ast.types.canonical_args(info.args);
        let mut found = Vec::new();
        for &pid in self.ast.templates.partials_of(tmpl) {
            let Some(p) = self.ast.templates.partial(pid) else { continue };
            let partial = self.ast.first(p.partial);
            if let Some(k) =
                self.ast.written_refs.subst_key_of(SubstKind::PartialMatch, partial, canonical, 0)
                && !found.contains(&k)
            {
                found.push(k);
            }
        }
        if !found.is_empty() {
            self.key_scopes.spec_partial_keys.insert(spec, found);
        }
    }

    /// Pushes `performer` as a boundary-stamped declared selection performer
    /// (R3, R5). Returns `true` if pushed so the caller pairs with
    /// [`Self::pop_selection_place`].
    #[inline]
    pub fn push_selection_place(&mut self, performer: Option<Performer>) -> bool {
        if let Some(p) = performer
            && self.ast.written_refs.subst_keys_on()
        {
            let stamp = self.home_stamp();
            self.key_scopes.declared_places.push(DeclaredPlace { stamp, performer: p });
            true
        } else {
            false
        }
    }

    /// Pops the declared selection performer pushed by
    /// [`Self::push_selection_place`].
    #[inline]
    pub fn pop_selection_place(&mut self, pushed: bool) {
        if pushed {
            self.key_scopes.declared_places.pop();
        }
    }

    /// Runs `f` with `performer` pushed as a boundary-stamped declared
    /// selection performer (R3, R5: wraps semantic actions only, never operand
    /// substitution).
    #[inline]
    pub fn with_selection_place<R>(
        &mut self,
        performer: Option<Performer>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let pushed = self.push_selection_place(performer);
        let out = f(self);
        self.pop_selection_place(pushed);
        out
    }

    /// Returns the innermost live declared selection performer in the current
    /// home — private to the routing module, never crossing a home boundary.
    #[inline]
    fn current_declared_performer(&self) -> Option<Performer> {
        let p = self.key_scopes.declared_places.last()?;
        if self.has_boundary_since(p.stamp) {
            return None;
        }
        if let Some(place) = p.performer.place()
            && !self.ast.written_refs.is_selection_place_live(place)
        {
            return None;
        }
        Some(p.performer)
    }

    /// True when a live declared selection performer is open in the current
    /// home (used only by the written-row measurement counter).
    #[inline]
    pub(crate) fn has_open_declared_performer(&self) -> bool {
        self.current_declared_performer().is_some()
    }

    /// Records the carried `PatternNode::DeclType` entry and head location for
    /// declaration `decl` (carried in PCH snapshots and BMI images).
    #[inline]
    pub fn note_decl_type_place(&mut self, decl: DeclId, performer: Option<Performer>) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let Some(p) = performer else { return };
        if let Some(entry) = p.written_pattern_entry(&self.ast.written_refs) {
            let decl = self.ast.first(decl);
            let node = PatternNode::DeclType(decl);
            self.ast.written_refs.note_pattern_node(node, entry);
            self.ast.written_refs.note_pattern_head(node, p.head());
        }
    }

    /// Records the carried `PatternNode::Base` entry and head location for
    /// `(owner, loc)`.
    #[inline]
    pub fn note_base_place(&mut self, owner: DeclId, loc: Loc, performer: Option<Performer>) {
        if let Some(p) = performer
            && let Some(entry) = p.direct_written_entry()
            && loc.is_valid()
            && self.ast.written_refs.subst_keys_on()
        {
            let owner = self.ast.first(owner);
            let node = PatternNode::Base(owner, loc);
            self.ast.written_refs.note_pattern_node(node, entry);
            self.ast.written_refs.note_pattern_head(node, p.head());
        }
    }

    /// Records the carried `PatternNode::MemInit` entry and head location for
    /// `(ctor, loc)`.
    #[inline]
    pub fn note_mem_init_place(&mut self, ctor: DeclId, loc: Loc, performer: Option<Performer>) {
        if let Some(p) = performer
            && let Some(entry) = p.direct_written_entry()
            && loc.is_valid()
            && self.ast.written_refs.subst_keys_on()
        {
            let ctor = self.ast.first(ctor);
            let node = PatternNode::MemInit(ctor, loc);
            self.ast.written_refs.note_pattern_node(node, entry);
            self.ast.written_refs.note_pattern_head(node, p.head());
        }
    }

    /// Records the `ExprType` entry and head location for type-naming
    /// expression `expr` (casts, `new`, `sizeof`/`alignof`, `typeid`;
    /// WP-4790 D9, I4). Carried in `WrittenRefs::subst` inside template
    /// patterns (`self.in_template()`); kept in transient `local_expr_types`
    /// for non-template / already-instantiated expressions.
    #[inline]
    pub fn note_expr_type_place(&mut self, expr: ExprId, performer: Option<Performer>) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let Some(p) = performer else { return };
        if let Some(entry) = p.written_pattern_entry(&self.ast.written_refs) {
            let head = p.head();
            let in_template = self.in_template();
            let mut cur = expr;
            loop {
                if in_template {
                    let cnode = PatternNode::ExprType(cur);
                    self.ast.written_refs.note_pattern_node(cnode, entry);
                    self.ast.written_refs.note_pattern_head(cnode, head);
                } else {
                    self.key_scopes.local_expr_types.insert(cur, (entry, head));
                }
                if self.ast.exprs.get(cur).kind() != ExprKind::CXXBindTemporaryExpr {
                    break;
                }
                cur = self.ast.exprs.operand(cur);
            }
        }
    }

    /// Records the operand/operator/callee `ExprRow` entry and head location
    /// for expression `expr` (WP-4790 D9, I4). Carried in `WrittenRefs::subst`
    /// inside template patterns (`self.in_template()`, omitting redundant
    /// entries already present under `PatternNode::Expr` or `PatternNode::Oper`
    /// with the same head); kept in transient `local_expr_rows` for
    /// non-template / already-instantiated expressions.
    #[inline]
    pub fn note_expr_row_place(&mut self, expr: ExprId, performer: Option<Performer>) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let Some(p) = performer else { return };
        if let Some(entry) = p.written_pattern_entry(&self.ast.written_refs) {
            let head = p.head();
            let in_template = self.in_template();
            let mut cur = expr;
            loop {
                if in_template {
                    let expr_loc = self.ast.exprs.get(cur).loc();
                    let covered_by_expr =
                        self.ast.written_refs.pattern_entry(PatternNode::Expr(cur)) == Some(entry)
                            && self
                                .ast
                                .written_refs
                                .pattern_head(PatternNode::Expr(cur))
                                .unwrap_or(expr_loc)
                                == head;
                    let covered_by_oper =
                        self.ast.written_refs.pattern_entry(PatternNode::Oper(cur, 0))
                            == Some(entry)
                            && self
                                .ast
                                .written_refs
                                .pattern_head(PatternNode::Oper(cur, 0))
                                .unwrap_or(expr_loc)
                                == head;
                    if !covered_by_expr && !covered_by_oper {
                        let cnode = PatternNode::ExprRow(cur);
                        self.ast.written_refs.note_pattern_node(cnode, entry);
                        self.ast.written_refs.note_pattern_head(cnode, head);
                    }
                } else {
                    self.key_scopes.local_expr_rows.insert(cur, (entry, head));
                }
                if self.ast.exprs.get(cur).kind() != ExprKind::CXXBindTemporaryExpr {
                    break;
                }
                cur = self.ast.exprs.operand(cur);
            }
        }
    }

    /// Runs `f` with the selection performer of field `field`: its carried
    /// `DeclType` / `LambdaCapture` performer if one exists, or—for a lambda
    /// capture field with no row yet—a collector that emits
    /// `TokenLessRole::LambdaCapture` on demand only when attempts occur.
    pub(crate) fn with_field_selection_place<R>(
        &mut self,
        field: DeclId,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if !self.ast.written_refs.subst_keys_on() {
            return f(self);
        }
        let performer = self.decl_type_performer(field);
        if performer.is_placed() {
            return self.with_selection_place(Some(performer), f);
        }
        if let Some((closure, at, cap_idx)) = self.lambda_capture_field_loc_index(field)
            && !self.has_local_attempt_sink()
            && self.push_attempt_collector()
        {
            let r = f(self);
            let mut attempts = self.pop_attempt_collector();
            if !attempts.is_empty() && !self.shed_non_attempt_keys(&mut attempts) {
                let enclosing_spec = self.lambda_enclosing_spec(closure);
                if let Some(tl) = self.note_token_less_lambda_capture_in_special(
                    kiln_ast::written_refs::TokenLessCause::Decl(self.ast.first(field)),
                    at,
                    cap_idx,
                    enclosing_spec,
                ) {
                    self.attach_selection_attempts(Performer::hook(tl, at), attempts);
                } else {
                    self.propagate_selection_attempts(attempts);
                }
            }
            return r;
        }
        self.with_selection_place(Some(performer), f)
    }

    /// If `field` is an implicit capture field of a lambda closure class,
    /// returns `(closure, capture_loc, capture_index)` from the carried
    /// `LambdaData`.
    pub(crate) fn lambda_capture_field_loc_index(
        &self,
        field: DeclId,
    ) -> Option<(DeclId, Loc, u32)> {
        let first_field = self.ast.first(field);
        let closure = self.ast.decls.get(first_field).ctx()?;
        let lam_id = self.ast.closure_lambda(closure)?;
        let data = self.ast.exprs.lambdas.get(lam_id);
        for (i, c) in data.captures.iter().enumerate() {
            if c.field.is_some_and(|f| self.ast.first(f) == first_field) {
                let at = if c.implicit { data.default_loc } else { c.loc };
                return at.is_valid().then_some((closure, at, i as u32));
            }
        }
        None
    }

    /// Enclosing template specialization owning `closure`, if any.
    fn lambda_enclosing_spec(&self, closure: DeclId) -> Option<DeclId> {
        let mut cur = self
            .ast
            .decls
            .cold
            .closure_owner
            .get(closure)
            .copied()
            .or_else(|| self.ast.decls.get(closure).ctx());
        for _ in 0..32 {
            let d = cur?;
            let first = self.ast.first(d);
            if self.ast.spec_info(first).is_some() || self.ast.instantiated_from(first).is_some() {
                return Some(first);
            }
            cur = self
                .ast
                .decls
                .cold
                .closure_owner
                .get(d)
                .copied()
                .or_else(|| self.ast.decls.get(d).ctx());
        }
        None
    }

    /// Records that `PartialMatch` key `key` was tried/reused while selecting
    /// a partial specialization for `spec` (R3: ONLY populates
    /// `spec_partial_keys`; never notes into collectors or scopes directly).
    pub(crate) fn record_spec_partial_attempt(&mut self, spec: DeclId, key: SubstKeyId) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let spec = self.ast.first(spec);
        if self.ast.spec_info(spec).is_none() {
            self.note_selection_attempt_key(key);
            return;
        }
        let entry = self.key_scopes.spec_partial_keys.entry(spec).or_default();
        if !entry.contains(&key) {
            entry.push(key);
        }
    }

    /// R3 completion linker: links `PartialMatch` keys of specialization `spec`
    /// into the requester's current home at explicit `site`, else via R1
    /// (innermost collector / key scope / boundary-stamped declared performer /
    /// unplaced). First completion and cached reuse take one identical path.
    pub(crate) fn link_completion(&mut self, spec: DeclId, site: Option<Performer>) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        // G4 (spec/ast.md §18.14.11, WP-5055): a requested completion is
        // read.
        self.note_class_read(spec);
        self.replay_inst_caller_events(spec, InstReach::Definition);
        let spec = self.ast.first(spec);
        // An open extent of a variable `spec` takes its misses (A4). A
        // class already in `extent_miss` with an open extent of its own is
        // under a re-opened extent (A2, F6): the earlier miss precedes the
        // read, so it charges (r4 F9).
        let excuses = |e: &Extent| {
            self.ast.first(e.entity) == spec
                && !matches!(
                    self.kind_of(spec),
                    DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
                )
        };
        let being_defined = self
            .defining
            .iter()
            .chain(&self.suspended_defining)
            .any(|&x| self.ast.first(x) == spec);
        if self.templ.extent_miss.contains(&spec) {
            if !being_defined && !self.key_scopes.extents.iter().any(excuses) {
                self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
            } else {
                // Excused by the reader's context (WP-5059 r3).
                self.key_scopes.trait_init_ctx = self.key_scopes.trait_init_ctx.wrapping_add(1);
            }
        }
        if !matches!(self.kind_of(spec), DeclKind::CXXRecord | DeclKind::Var)
            || self.ast.spec_info(spec).is_none()
        {
            return;
        }
        if being_defined {
            self.key_scopes.trait_init_ctx = self.key_scopes.trait_init_ctx.wrapping_add(1);
            return;
        }
        if let SelectionHome::Entity { entity, .. } = self.selection_home() {
            let mut cur = Some(entity);
            for _ in 0..16 {
                let Some(d) = cur else { break };
                if self.ast.first(d) == spec {
                    return;
                }
                cur = self.ast.decls.get(d).ctx();
            }
        }
        self.ensure_spec_partial_keys_cached(spec);
        let Some(keys) = self.key_scopes.spec_partial_keys.get(&spec).cloned() else {
            return;
        };
        if keys.is_empty() {
            return;
        }
        let mut stamped = self.key_scopes.attempt_pool.pop().unwrap_or_default();
        for k in keys {
            if let Some(a) = self.stamp_attempt(k) {
                push_attempt(&mut stamped, a);
            }
        }
        if stamped.is_empty() {
            self.recycle_attempt_vec(stamped);
            return;
        }
        if let Some(place) = site {
            self.attach_selection_attempts(place, stamped);
        } else {
            self.propagate_selection_attempts(stamped);
        }
    }

    /// Closes a function template `Deduction` key scope (§18.14.12).
    pub(crate) fn close_deduction_key(
        &mut self,
        id: KeyScopeId,
        close: DeductionClose<'_>,
    ) -> Option<SubstKeyId> {
        let index = id.0 as usize;
        debug_assert_eq!(
            index + 1,
            self.key_scopes.scopes.len(),
            "key scopes close in stack order"
        );
        while self.key_scopes.scopes.len() > index + 1 {
            let inner = KeyScopeId((self.key_scopes.scopes.len() - 1) as u32);
            let _ = self.close_attempt_key(inner, CloseKind::Aborted);
        }
        self.drain_base_choice_reads();
        let mut s = self.key_scopes.scopes.pop()?;
        debug_assert_eq!(s.kind, SubstKind::Deduction);
        if let Some(f) = self.inst.stack.frames.get_mut(s.frame as usize)
            && f.key_scope == id.0 + 1
        {
            f.key_scope = 0;
        }
        let scope_ref = ScopeRef { index: id.0, serial: s.serial, flags: 0 };
        let pending_left = self.ast.written_refs.drain_subst_pending_for(scope_ref);
        // Rule K: a deduction that succeeded commits no key; what it relied
        // on (its delegations, its own misses) is relied on by the holder
        // that ran it.
        let handed = matches!(close, DeductionClose::Succeeded)
            && self.key_scopes.shadow_alias_replays == 0
            && s.mode == KeyMode::Record;
        let handed_delegations = if handed { s.delegations.clone() } else { Vec::new() };
        let handed_misses = handed && s.misses != 0;
        let key = match close {
            DeductionClose::Succeeded => None,
            DeductionClose::Aborted => {
                if self.key_scopes.shadow_alias_replays == 0
                    && (!s.rows.is_empty() || !s.delegations.is_empty() || s.misses != 0)
                {
                    self.ast.written_refs.note_subst_not_completed(SubstKind::Deduction);
                }
                None
            }
            DeductionClose::Failed {
                args,
                step,
                explicit_count,
                index,
                reason,
                reached,
                stable,
                memo_spec,
            } => self.finish_deduction_key(
                &mut s,
                SubstOutcome::Failed,
                args,
                step,
                explicit_count,
                index,
                Some(reason),
                reached,
                stable,
                memo_spec,
                pending_left,
            ),
            DeductionClose::Rejected {
                args,
                step,
                explicit_count,
                index,
                reached,
                stable,
                memo_spec,
            } => self.finish_deduction_key(
                &mut s,
                SubstOutcome::Rejected,
                args,
                step,
                explicit_count,
                index,
                None,
                reached,
                stable,
                memo_spec,
                pending_left,
            ),
        };
        let shadow =
            s.shadow_failed || s.shadow_dependent || self.key_scopes.shadow_alias_replays != 0;
        self.settle_made_by(&s.events, key, shadow);
        self.finish_scope_attempt_keys(
            id,
            s.serial,
            key,
            s.open_collector,
            s.spec_mark,
            s.tl_mark,
            std::mem::take(&mut s.attempt_keys),
            std::mem::take(&mut s.sfinae_attempt_keys),
        );
        self.recycle_key_scope(s);
        self.hand_off_deduction(handed_delegations, handed_misses, key);
        key
    }

    /// Rule K after a `Deduction` scope closed: a succeeded deduction's
    /// delegations and misses go to the holder that ran it, and a committed
    /// key is a child key of that holder.
    fn hand_off_deduction(
        &mut self,
        delegations: Vec<SubstDelegation>,
        misses: bool,
        key: Option<SubstKeyId>,
    ) {
        for d in delegations {
            self.key_scope_delegate(d.kind, d.template, d.args, d.extra);
        }
        if misses {
            self.note_extent_miss(None, ExtentChargeEvent::ChildKey);
        }
        if let Some(k) = key
            && self.key_scopes.shadow_alias_replays == 0
        {
            let c = self.ast.written_refs.subst_key(k);
            let identity = SubstDelegation {
                kind: c.kind,
                template: c.template,
                args: c.args,
                extra: c.extra,
            };
            self.conserve_child_key(Some(k), identity);
        }
    }

    /// Records the steps a function template deduction of `template` (its
    /// first declaration) substituted without failure (§18.14.12, WP-5001):
    /// each is the `(args, step, index)` a failure there would have closed
    /// its `Deduction` key with. A committed `Failed` key with one of those
    /// identities (or a `Rejected` one at a `Default` step) is marked
    /// `diverged` now, and one committed later is marked when it commits
    /// ([`WrittenRefs::note_deduction_passed`]), so a failed attempt and a
    /// passing one disagree in either order. `end` is the identity the
    /// attempt itself failed or was rejected at: its own repeat comparison
    /// covers it, so a pass with that identity is not recorded. A pass at
    /// the `Deduce` step carries `regions`, the parts of the function type
    /// the attempt's explicit arguments substituted into P: it contradicts
    /// a failure there only in one of them. A shadow replay or an image
    /// build records nothing.
    pub(crate) fn note_deduction_passes(
        &mut self,
        template: DeclId,
        explicit_count: usize,
        regions: DeduceRegions,
        passes: &[(ArgListId, DeductionStep, usize)],
        end: Option<(ArgListId, DeductionStep, usize)>,
    ) {
        if !self.ast.written_refs.subst_keys_on()
            || self.key_scopes.shadow_alias_replays != 0
            || self.key_scopes.image_builds != 0
        {
            return;
        }
        let identity = |s: &mut Self, (args, step, index): (ArgListId, DeductionStep, usize)| {
            let extra = DeductionExtra::try_new(step, explicit_count, index)?.encode();
            let canonical = s.ast.types.canonical_args(args);
            let dependent = s
                .ast
                .types
                .arg_list_flags(canonical)
                .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK);
            (!dependent).then_some((canonical, extra))
        };
        let end = end.and_then(|e| identity(self, e));
        for &pass in passes {
            let Some(id) = identity(self, pass) else { continue };
            if Some(id) != end {
                let set =
                    if pass.1 == DeductionStep::Deduce { regions } else { DeduceRegions::NONE };
                self.ast.written_refs.note_deduction_passed(template, id.0, set.tag(id.1));
            }
        }
    }

    /// Records the regions `Failed` `Deduce`-step key `key` failed in
    /// (§18.14.12, WP-5001), from its failing point: `at`, the part of the
    /// function type the substitution failed in (`Neutral` for the
    /// associated constraints), and the function-type region span
    /// (§18.14, WP-4742) holding the key's failing entry, a return type
    /// leading or trailing as the template declares it. Both are recorded
    /// when they differ, so a pass that substituted either contradicts the
    /// key; `Neutral`, which every pass of the step contradicts, when
    /// neither is known (no known part and no failing entry in a
    /// function-type span).
    pub(crate) fn note_deduce_fail_regions(&mut self, key: SubstKeyId, at: Option<DeduceRegion>) {
        let refs = &self.ast.written_refs;
        if !refs.subst_keys_on() {
            return;
        }
        let template = refs.subst_key(key).template;
        let entry = refs.subst_fail(key).and_then(|f| f.entry);
        let mut regions: Vec<DeduceRegion> = at.into_iter().collect();
        if let Some(i) = entry.and_then(|e| u32::try_from(e.index()).ok()) {
            let trailing = || {
                self.templated_function(template)
                    .and_then(|f| self.ast.decls.get(f).ty())
                    .and_then(|t| self.ast.types.proto_of(t.ty()))
                    .is_some_and(|p| p.info().trailing_return())
            };
            for sp in refs.subst_region_spans(template) {
                let r = match sp.part {
                    _ if !(sp.lo..sp.hi).contains(&i) => continue,
                    RegionPart::ParamType => DeduceRegion::Params,
                    RegionPart::Noexcept => DeduceRegion::ExceptionSpec,
                    RegionPart::ReturnType if trailing() => DeduceRegion::TrailingReturn,
                    RegionPart::ReturnType => DeduceRegion::LeadingReturn,
                    _ => continue,
                };
                if !regions.contains(&r) {
                    regions.push(r);
                }
            }
        }
        if regions.is_empty() {
            regions.push(DeduceRegion::Neutral);
        }
        for r in regions {
            self.ast.written_refs.note_deduction_key_region(key, r);
        }
    }

    fn flattened_arg_count(&self, args: ArgListId) -> usize {
        let mut count = 0usize;
        for arg in self.ast.types.args(args) {
            match arg.view() {
                ArgView::Pack(pack) => count = count.saturating_add(self.flattened_arg_count(pack)),
                _ => count = count.saturating_add(1),
            }
        }
        count
    }

    fn find_memo_deduction_key(
        &self,
        template: DeclId,
        args: ArgListId,
        step: DeductionStep,
        extra: DeductionExtra,
        outcome: SubstOutcome,
    ) -> Option<SubstKeyId> {
        let refs = &self.ast.written_refs;
        let extra_raw = extra.encode();
        if let Some(k) = refs.subst_key_of(SubstKind::Deduction, template, args, extra_raw) {
            // If the exact identity already exists with a different outcome,
            // do not fall back to another explicit-argument count: let the
            // exact-identity repeat check mark it diverged.
            return (refs.subst_key(k).outcome == outcome).then_some(k);
        }
        let matching = |raw: u32| -> Option<SubstKeyId> {
            let k = refs.subst_key_of(SubstKind::Deduction, template, args, raw)?;
            (refs.subst_key(k).outcome == outcome).then_some(k)
        };
        if step == DeductionStep::Signature {
            let post =
                DeductionExtra::new(DeductionStep::Post, usize::from(extra.explicit_count), 0)
                    .encode();
            if let Some(k) = matching(post) {
                return Some(k);
            }
        }
        // Check other explicit-argument counts that may have formed the same
        // cached specialization (`0 -> 1`, `1 -> 0`, `1 -> 2`, packs, etc.).
        let max_ec = self.flattened_arg_count(args).min(usize::from(u8::MAX)) as u8;
        for other_ec in 0..=max_ec {
            if other_ec == extra.explicit_count {
                continue;
            }
            let same_step = DeductionExtra::new(step, usize::from(other_ec), 0).encode();
            if let Some(k) = matching(same_step) {
                return Some(k);
            }
            if step == DeductionStep::Signature {
                let post =
                    DeductionExtra::new(DeductionStep::Post, usize::from(other_ec), 0).encode();
                if let Some(k) = matching(post) {
                    return Some(k);
                }
            }
        }
        None
    }

    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "deduction close handles identity, memo replay, repeat comparison, and accounting"
    )]
    fn finish_deduction_key(
        &mut self,
        s: &mut KeyScope,
        outcome: SubstOutcome,
        args: ArgListId,
        step: DeductionStep,
        explicit_count: usize,
        index: usize,
        reason: Option<FailReason>,
        reached: &[WrittenRefId],
        stable: bool,
        memo_spec: Option<DeclId>,
        pending_left: usize,
    ) -> Option<SubstKeyId> {
        enum FirstFailure {
            Lookup(WrittenRefId),
            Child(u32),
        }
        let shadow_replay = self.key_scopes.shadow_alias_replays != 0;
        let has_evidence = !s.rows.is_empty() || !s.delegations.is_empty() || s.misses != 0;
        let canonical = self.ast.types.canonical_args(args);
        let Some(extra) = DeductionExtra::try_new(step, explicit_count, index) else {
            if !shadow_replay && has_evidence {
                self.ast.written_refs.note_subst_not_completed(SubstKind::Deduction);
            }
            return None;
        };
        if extra.step.has_index() {
            let param_count = self
                .ast
                .template_info(s.template)
                .map_or(0, |t| self.ast.lists.len(self.ast.templates.param_list(t.params).params));
            if usize::from(extra.index) >= param_count {
                if !shadow_replay && has_evidence {
                    self.ast.written_refs.note_subst_not_completed(SubstKind::Deduction);
                }
                return None;
            }
        }
        if self.kind_of(s.template) != DeclKind::FunctionTemplate {
            if !shadow_replay && has_evidence {
                self.ast.written_refs.note_subst_not_completed(SubstKind::Deduction);
            }
            return None;
        }
        s.args = canonical;
        s.extra = extra.encode();
        s.root.clear();

        let dependent = self
            .ast
            .types
            .arg_list_flags(s.args)
            .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK);
        let scope_invalid = !stable
            || dependent
            || s.poisoned
            || self.inst.fatal
            || self.diags.error_count() != s.errors;

        // Cached specialization or memoised signature failure replayed without
        // re-substituting: delegate to the already committed matching key.
        // Only a repeat with the same explicit-argument count re-runs the same
        // explicit/default prefix as `existing`, so only then must buffered
        // rows and delegations already appear in `existing`. A repeat with a
        // different explicit-argument count is a distinct key identity whose
        // explicit-argument substitution may produce rows/delegations not in
        // `existing`; it delegates to `existing` and commits its own key.
        if memo_spec.is_some()
            && let Some(existing) =
                self.find_memo_deduction_key(s.template, s.args, step, extra, outcome)
        {
            let ek = *self.ast.written_refs.subst_key(existing);
            let same_explicit =
                ek.deduction().is_some_and(|d| d.explicit_count == extra.explicit_count);
            if same_explicit {
                let committed = self.ast.written_refs.subst_rows(existing);
                let rows_covered = s
                    .rows
                    .iter()
                    .all(|r| committed.iter().any(|c| self.repeat_row_equal(c, r, &s.call_args)));
                let delegs_covered = s
                    .delegations
                    .iter()
                    .all(|d| self.ast.written_refs.subst_delegations(existing).contains(d));
                let miss_added = s.misses > self.ast.written_refs.subst_misses(existing);
                if !rows_covered || !delegs_covered || miss_added || scope_invalid {
                    self.ast.written_refs.mark_subst_diverged(existing);
                }
            }
            if ek.extra == s.extra {
                return Some(existing);
            }
            if !has_evidence {
                return (!scope_invalid).then_some(existing);
            }
            let child_deleg = SubstDelegation {
                kind: SubstKind::Deduction,
                template: ek.template,
                args: ek.args,
                extra: ek.extra,
            };
            let pos = if let Some(i) = s.delegations.iter().position(|&d| d == child_deleg) {
                i
            } else {
                s.push_delegation(child_deleg);
                s.delegations.len() - 1
            };
            s.events.push(ScopeEvent::FailedChild(u32::try_from(pos).unwrap_or(u32::MAX)));
        }

        let failure = if outcome == SubstOutcome::Failed {
            let first_failure = s.events.iter().find_map(|event| match *event {
                ScopeEvent::FailedLookup(w) | ScopeEvent::FailedSite(w) => {
                    Some(FirstFailure::Lookup(w))
                }
                ScopeEvent::FailedChild(i) => Some(FirstFailure::Child(i)),
                _ => None,
            });
            let base_reason = reason.unwrap_or(FailReason::MISMATCH);
            let (entry, child, effective_reason) = match first_failure {
                Some(FirstFailure::Child(i)) => {
                    let Some(child) = u16::try_from(i).ok().filter(|&c| c != SubstFail::NO_CHILD)
                    else {
                        if !shadow_replay {
                            self.ast.written_refs.note_subst_not_completed(SubstKind::Deduction);
                        }
                        return None;
                    };
                    (None, child, FailReason::CHILD)
                }
                Some(FirstFailure::Lookup(w)) => (Some(w), SubstFail::NO_CHILD, base_reason),
                None => (None, SubstFail::NO_CHILD, base_reason),
            };
            Some(SubstFail { entry, child, reason: effective_reason })
        } else {
            None
        };

        // Repeat of an already committed Deduction identity: compare buffered
        // rows, delegations, outcome and failure point; mark diverged on diff.
        if let Some(existing) =
            self.ast.written_refs.subst_key_of(SubstKind::Deduction, s.template, s.args, s.extra)
        {
            // A row naming another redeclaration of the same found function
            // or function template is the same row (WP-4985), and so is one
            // whose routes add only candidates its call discards by arity
            // (WP-4997).
            let rows_differ = !self.repeat_rows_equal(
                self.ast.written_refs.subst_rows(existing),
                &s.rows,
                &s.call_args,
            );
            let refs = &mut self.ast.written_refs;
            let prev = *refs.subst_key(existing);
            let same_failure = match (failure, refs.subst_fail(existing)) {
                (None, None) => true,
                (Some(new_f), Some(old_f)) => {
                    new_f.entry == old_f.entry
                        && new_f.reason == old_f.reason
                        && match (
                            new_f.child == SubstFail::NO_CHILD,
                            old_f.child == SubstFail::NO_CHILD,
                        ) {
                            (true, true) => true,
                            (false, false) => {
                                s.delegations.get(usize::from(new_f.child))
                                    == refs
                                        .subst_delegations(existing)
                                        .get(usize::from(old_f.child))
                            }
                            _ => false,
                        }
                }
                _ => false,
            };
            let differs = prev.outcome != outcome
                || !stable
                || dependent
                || s.poisoned
                || self.inst.fatal
                || self.diags.error_count() != s.errors
                || rows_differ
                || refs.subst_delegations(existing) != s.delegations.as_slice()
                || !same_failure;
            if differs {
                refs.mark_subst_diverged(existing);
            }
            return Some(existing);
        }

        if !has_evidence || shadow_replay {
            return None;
        }
        if s.poisoned
            || !stable
            || dependent
            || self.inst.fatal
            || self.diags.error_count() != s.errors
        {
            self.ast.written_refs.note_subst_not_completed(SubstKind::Deduction);
            return None;
        }
        if self.ast.written_refs.subst_attempt_limit_reached() {
            self.ast.written_refs.note_subst_attempt_limit();
            self.ast.written_refs.note_subst_not_completed(SubstKind::Deduction);
            return None;
        }

        self.add_default_arg_delegation_miss(s);
        let account = self.compute_deduction_account(s, reached, pending_left);
        self.commit_recorded_key(s, outcome, &account, failure)
    }

    fn compute_deduction_account(
        &self,
        s: &mut KeyScope,
        reached: &[WrittenRefId],
        pending_left: usize,
    ) -> KeyAccount {
        let mut bound: FxHashSet<WrittenRefId> = FxHashSet::default();
        for row in &s.rows {
            if row.flags & SUBST_EXPANDED == 0 && is_qualifying_subst_row(row) {
                bound.insert(row.entry);
            }
        }
        let mut entry_stats: FxHashMap<WrittenRefId, (u16, u16, bool, bool)> = FxHashMap::default();
        for &ev in &s.events {
            match ev {
                ScopeEvent::Reach(w) => {
                    let e = entry_stats.entry(w).or_default();
                    e.0 = e.0.saturating_add(1);
                }
                ScopeEvent::Credit(w) => {
                    let e = entry_stats.entry(w).or_default();
                    e.1 = e.1.saturating_add(1);
                }
                ScopeEvent::NotReached(w) => {
                    entry_stats.entry(w).or_default().2 = true;
                }
                ScopeEvent::ReachShort(w) => {
                    entry_stats.entry(w).or_default().3 = true;
                }
                ScopeEvent::Defer(_)
                | ScopeEvent::ConstexprLookup(_)
                | ScopeEvent::FailedLookup(_)
                | ScopeEvent::FailedSite(_)
                | ScopeEvent::FailedChild(_)
                | ScopeEvent::Twin(_, _)
                | ScopeEvent::TokenLessTwin(_, _) => {}
            }
        }
        let mut reach_short = Vec::new();
        for (w, (reaches, credits, not_reached, short_flag)) in entry_stats {
            let short = short_flag
                || (reaches > 1 && credits < reaches)
                || (reaches == 1 && !bound.contains(&w) && !not_reached && credits == 0);
            if short {
                reach_short.push(w);
            }
        }
        reach_short.sort_unstable();
        reach_short.dedup();
        let uncovered: FxHashSet<_> = reached
            .iter()
            .copied()
            .filter(|&w| {
                !deduction_key_covers_occurrence(
                    &self.ast.written_refs,
                    s.template,
                    s.args,
                    &s.rows,
                    &s.delegations,
                    w,
                ) && reach_short.binary_search(&w).is_err()
            })
            .collect();
        s.misses = s.misses.saturating_add(u16::try_from(uncovered.len()).unwrap_or(u16::MAX));
        if reach_short.is_empty() && pending_left != 0 {
            s.misses = s.misses.saturating_add(u16::try_from(pending_left).unwrap_or(u16::MAX));
        }
        let unlinked = s
            .delegations
            .iter()
            .filter(|&&d| !self.ast.written_refs.is_delegation_linked(&self.ast, d))
            .count();
        let total =
            reach_short.len().saturating_add(usize::from(s.misses)).saturating_add(unlinked);
        let unaccounted =
            u16::try_from(total).unwrap_or(SUBST_UNACCOUNTED_MAX).min(SUBST_UNACCOUNTED_MAX);
        KeyAccount {
            unaccounted,
            foreign: 0,
            not_reached: Vec::new(),
            reach_short,
            silent: false,
            after_failure: Vec::new(),
        }
    }

    /// Resolving a name records its binding. Getting the result used by
    /// this constraint can still require a separate substitution. Pure
    /// base-specifier chains need no extra evidence; non-pure dependent
    /// base-clauses delegate to their committed `BaseClause` key(s) in `delegs`,
    /// failing closed (`true` = charge miss) when any non-pure base lacks a
    /// committed account or when the entity has an impure dependent initializer
    /// (WP-4696, WP-4986).
    fn binding_needs_miss_or_base_delegations(
        &self,
        entity: DeclId,
        naming_class: Option<DeclId>,
        cache: &mut PurityCache,
        delegs: &mut Vec<SubstDelegation>,
    ) -> bool {
        if self.collect_binding_partial_delegations(entity, naming_class, delegs).is_err() {
            return true;
        }
        if self.has_dependent_initializer(entity) {
            let Some(deleg) = self.collect_var_init_delegation(entity) else {
                return true;
            };
            delegs.push(deleg);
        }
        naming_class.is_some_and(|class| {
            self.collect_base_clause_delegations(class, entity, cache, delegs).is_err()
        })
    }

    fn collect_binding_partial_delegations(
        &self,
        entity: DeclId,
        naming_class: Option<DeclId>,
        out: &mut Vec<SubstDelegation>,
    ) -> Result<(), ()> {
        self.collect_accepted_partial_delegation(entity, out)?;
        if let Some(owner) = self.decl_class_owner(entity) {
            self.collect_accepted_partial_delegation(owner, out)?;
        }
        if let Some(class) = naming_class {
            self.collect_accepted_partial_delegation(class, out)?;
        }
        Ok(())
    }

    /// Reads the account of every `PartialMatch` attempt key (accepted or
    /// failed) of `spec` (H7, §18.14.11, WP-5026), including after PCH/BMI
    /// restore. Fails closed (`Err(())`) when any attempt key is uncounted or
    /// has misses, or when a selected partial lacks a cached key; delegates to
    /// every attempt key carrying lookup rows or delegations so warm callers
    /// preserve the dependency chain.
    fn collect_accepted_partial_delegation(
        &self,
        spec: DeclId,
        out: &mut Vec<SubstDelegation>,
    ) -> Result<(), ()> {
        let ast = &self.ast;
        let spec_first = ast.first(spec);
        let Some((_, info)) = ast.spec_info(spec_first) else { return Ok(()) };
        if info.kind == SpecKind::ExplicitSpecialization {
            return Ok(());
        }
        let template = ast.first(info.template);
        let partials = ast.templates.partials_of(template);
        if partials.is_empty() {
            return Ok(());
        }
        let args = ast.types.canonical_args(info.args);
        let refs = &ast.written_refs;

        let check_key = |key: SubstKeyId| -> Result<(), ()> {
            let k = refs.subst_key(key);
            if k.unaccounted().is_none() || refs.subst_misses(key) != 0 {
                return Err(());
            }
            Ok(())
        };

        let mut checked_any = false;
        if let Some(keys) = self.key_scopes.spec_partial_keys.get(&spec_first) {
            for &key in keys {
                checked_any = true;
                check_key(key)?;
            }
        }
        if !checked_any {
            for &pid in partials {
                let Some(p) = ast.templates.partial(pid) else { continue };
                let partial = ast.first(p.partial);
                if let Some(key) = refs.subst_key_of(SubstKind::PartialMatch, partial, args, 0) {
                    check_key(key)?;
                }
            }
        }

        if info.from_args.is_some() {
            let from = ast.first(info.from);
            let matched = if ast
                .partial_spec_info(from)
                .is_some_and(|(_, partial)| ast.first(partial.template) == template)
            {
                Some(from)
            } else {
                // Class instantiation stores the written pattern's definition
                // for its body substitution. Partial matching opens its key on
                // the partial belonging to the instantiated member template.
                partials.iter().find_map(|&candidate| {
                    let partial = ast.first(ast.templates.partial(candidate)?.partial);
                    let pattern = ast.templates.instantiated_from_map(partial)?;
                    (ast.first(pattern) == from).then_some(partial)
                })
            };
            let Some(partial) = matched else {
                return Err(());
            };
            let Some(key) = refs.subst_key_of(SubstKind::PartialMatch, partial, args, 0) else {
                return Err(());
            };
            check_key(key)?;
            let k = refs.subst_key(key);
            if !refs.subst_rows(key).is_empty() || !refs.subst_delegations(key).is_empty() {
                let deleg = SubstDelegation {
                    kind: SubstKind::PartialMatch,
                    template: k.template,
                    args: k.args,
                    extra: 0,
                };
                if !out.contains(&deleg) {
                    out.push(deleg);
                }
            }
        }
        Ok(())
    }

    /// H7 for a variable template specialization `var` read by `holder`
    /// (WP-5026 r2): the class-template accounting of partial selection.
    /// A clean selection gives the holder the accepted partial's delegation
    /// (when its key has rows or delegations). A missed selection
    /// ([`Self::partial_selection_missed`]) charges, except that an Alias
    /// key carries attempt edges to every attempt key (WP-4649), as it does
    /// for a class specialization through its rows. True = charge.
    fn var_partial_selection_charges(&mut self, var: DeclId, holder: ExtentHolder) -> bool {
        let Some((_, info)) = self.ast.spec_info(var) else { return false };
        if self.kind_of(var) != DeclKind::Var
            || info.kind == SpecKind::ExplicitSpecialization
            || self.ast.templates.partials_of(self.ast.first(info.template)).is_empty()
        {
            return false;
        }
        let mut delegs = Vec::new();
        if self.collect_accepted_partial_delegation(var, &mut delegs).is_ok() {
            for d in delegs {
                self.record_delegation_on_holder(holder, d);
            }
            return false;
        }
        let ExtentHolder::Key(id) = holder else { return true };
        if self.key_scopes.scopes[id.0 as usize].kind != SubstKind::Alias {
            return true;
        }
        let spec = self.ast.first(var);
        self.ensure_spec_partial_keys_cached(spec);
        let Some(keys) = self.key_scopes.spec_partial_keys.get(&spec).cloned() else {
            return true;
        };
        if keys.is_empty() {
            return true;
        }
        for key in keys {
            let k = *self.ast.written_refs.subst_key(key);
            let d = SubstDelegation {
                kind: SubstKind::PartialMatch,
                template: k.template,
                args: k.args,
                extra: 0,
            };
            self.record_delegation_on_holder(holder, d);
        }
        false
    }

    fn partial_selection_missed(&self, spec: DeclId) -> bool {
        self.collect_accepted_partial_delegation(spec, &mut Vec::new()).is_err()
    }

    /// Whether any partial specialization of `spec`'s template has a
    /// committed `PartialMatch` key for `spec`'s arguments that is uncounted
    /// or has a miss (WP-5061): which pattern `spec` instantiated (primary or
    /// partial) then rests on an unproved match, accepted or rejected.
    fn any_partial_match_has_miss(&self, spec: DeclId) -> bool {
        let ast = &self.ast;
        let Some((_, info)) = ast.spec_info(spec) else { return false };
        let args = ast.types.canonical_args(info.args);
        let refs = &ast.written_refs;
        ast.templates.partials_of(ast.first(info.template)).iter().any(|&i| {
            ast.templates.partial(i).is_some_and(|p| {
                refs.subst_key_of(SubstKind::PartialMatch, ast.first(p.partial), args, 0)
                    .is_some_and(|key| {
                        refs.subst_key(key).unaccounted().is_none() || refs.subst_misses(key) != 0
                    })
            })
        })
    }

    pub(crate) fn begin_deduced_default_attempt(&mut self) -> bool {
        let Some(caller) = self.key_scope_mark() else { return false };
        if caller.misses != 0
            || caller.undelivered_misses != 0
            || !charges_constant_evaluation(self.key_scopes.scopes[caller.index as usize].kind)
        {
            return false;
        }
        let serial = self.next_holder_serial();
        self.key_scopes.deduced_default_attempts.push(DeducedDefaultAttempt {
            caller,
            depth: self.inst.stack.len(),
            missed: false,
            signature_missed: false,
            delegations: Vec::new(),
            serial,
        });
        true
    }

    /// Ends the deduction attempt begun by
    /// [`Self::begin_deduced_default_attempt`]. `signature_missed`: the
    /// specialization the deduction formed or found (accepted or not)
    /// has a signature that evaluated an unproven operand
    /// ([`Self::deduced_signature_missed`]).
    pub(crate) fn end_deduced_default_attempt(
        &mut self,
        active: bool,
        accepted: bool,
        signature_missed: bool,
    ) {
        if !active {
            if signature_missed {
                // A deduction in an enclosing attempt's or extent's region.
                self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
            }
            return;
        }
        self.drain_base_choice_reads();
        if let Some(attempt) = self.key_scopes.deduced_default_attempts.pop()
            && self.key_scope_records(KeyScopeId(attempt.caller.index))
        {
            let caller = &mut self.key_scopes.scopes[attempt.caller.index as usize];
            if caller.serial == attempt.caller.serial {
                let already_missed = (accepted && attempt.missed) || attempt.signature_missed;
                if already_missed || signature_missed {
                    if !caller.has_miss() {
                        caller.misses = 1;
                    }
                    if signature_missed
                        && !already_missed
                        && !caller.shadow_failed
                        && !caller.shadow_dependent
                        && self.key_scopes.shadow_alias_replays == 0
                        && self.key_scopes.image_builds == 0
                    {
                        self.ast.written_refs.note_extent_charge(ExtentChargeEvent::ExtentSummary);
                    }
                } else if accepted {
                    for d in attempt.delegations {
                        caller.push_delegation(d);
                    }
                }
            }
        }
    }

    fn in_deduced_default_attempt(&self) -> bool {
        if !self.records_written_refs() {
            return false;
        }
        let Some(attempt) = self.key_scopes.deduced_default_attempts.last() else { return false };
        self.key_scope_records(KeyScopeId(attempt.caller.index))
            && matches!(
                self.inst.stack.frames.get(attempt.depth..),
                Some([arg, default, ..])
                    if arg.kind == FrameKind::DeducedArgSubstitution
                        && default.kind == FrameKind::DefaultTemplateArg
            )
    }

    pub(crate) fn note_deduced_default_miss(&mut self) {
        if self.in_deduced_default_attempt()
            && let Some(attempt) = self.key_scopes.deduced_default_attempts.last_mut()
        {
            attempt.missed = true;
        }
    }

    fn has_active_deduced_attempt_at(&self, i: usize) -> bool {
        self.key_scopes.deduced_default_attempts.last().is_some_and(|a| {
            a.depth == i
                && self.key_scope_records(KeyScopeId(a.caller.index))
                && self.inst.stack.frames.get(i).is_some_and(|f| {
                    matches!(
                        f.kind,
                        FrameKind::DeducedArgSubstitution | FrameKind::ExplicitArgSubstitution
                    )
                })
        })
    }

    /// Innermost holder of an extent-accounting event (H1, spec/ast.md
    /// §18.14.11, WP-5026): walks `inst.stack.frames` from the top, stopping
    /// at an active `lend_oven` boundary, an open entity extent, an on-demand
    /// frame without its own key scope, a charging/account-zero key scope
    /// (recording or repeat), or a `Deduction` attempt frame.
    fn extent_holder(&self) -> ExtentHolder {
        let frames = &self.inst.stack.frames;
        let cur_ce = self.key_scopes.const_eval_stamps.len() as u32;
        let lend_depth = self.key_scopes.const_eval_stamps.last().map(|&(fi, _)| fi);
        let active_ext_depth = self
            .key_scopes
            .extents
            .last()
            .filter(|e| e.const_eval_depth == cur_ce)
            .map(|e| e.depth as usize);
        for i in (0..frames.len()).rev() {
            if active_ext_depth.is_some_and(|ed| i < ed) {
                return ExtentHolder::Extent;
            }
            if lend_depth.is_some_and(|ld| i < ld) {
                return ExtentHolder::Blocked;
            }
            let f = &frames[i];
            if f.key_scope != 0 {
                let id = KeyScopeId(f.key_scope - 1);
                if let Some(scope) = self.key_scopes.scopes.get(id.0 as usize) {
                    if charges_constant_evaluation(scope.kind) {
                        return if self.key_scope_records(id) {
                            ExtentHolder::Key(id)
                        } else {
                            ExtentHolder::Repeat
                        };
                    }
                    if scope.kind == SubstKind::Deduction && self.has_active_deduced_attempt_at(i) {
                        return ExtentHolder::Attempt;
                    }
                }
            } else if self.has_active_deduced_attempt_at(i) {
                return ExtentHolder::Attempt;
            }
            if is_on_demand_frame_kind(f.kind) {
                return ExtentHolder::Blocked;
            }
        }
        if active_ext_depth.is_some() {
            ExtentHolder::Extent
        } else if cur_ce != 0 {
            ExtentHolder::Blocked
        } else {
            ExtentHolder::None
        }
    }

    /// Enters a non-value-producing `static_assert` inside an open class
    /// extent (WP-5026): charges to that class extent are suppressed while
    /// nested key scopes and nested classes remain accounted.
    pub(crate) fn begin_no_value_assert(&mut self) -> bool {
        if self.extent_holder() == ExtentHolder::Extent
            && let Some(ext) = self.key_scopes.extents.last()
            && matches!(
                self.kind_of(ext.entity),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
            )
        {
            self.key_scopes.no_value_extents.push(self.key_scopes.extents.len() as u32);
            true
        } else {
            false
        }
    }

    /// Leaves a non-value-producing `static_assert` entered by
    /// [`Self::begin_no_value_assert`].
    pub(crate) fn end_no_value_assert(&mut self, active: bool) {
        if active {
            let _ = self.key_scopes.no_value_extents.pop();
        }
    }

    #[inline]
    fn is_no_value_suppressed(&self, holder: ExtentHolder) -> bool {
        holder == ExtentHolder::Extent
            && self
                .key_scopes
                .no_value_extents
                .last()
                .is_some_and(|&len| len as usize == self.key_scopes.extents.len())
    }

    /// Applies an extent-accounting charge to the innermost open holder (H1,
    /// §18.14.11, WP-5026). Suppressed for the class extent owning an active
    /// `static_assert`.
    pub(crate) fn note_extent_miss(&mut self, expr: Option<ExprId>, event: ExtentChargeEvent) {
        if !self.records_written_refs() || !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let target = self.charge_target();
        let counted =
            self.key_scopes.shadow_alias_replays == 0 && self.key_scopes.image_builds == 0;
        self.apply_extent_charge(target, counted, expr, event);
    }

    /// The innermost holder [`Self::note_extent_miss`] charges now, with
    /// what its charge depends on (H1, §18.14.11).
    fn charge_target(&self) -> ChargeTarget {
        let holder = self.extent_holder();
        let ks = &self.key_scopes;
        let (index, serial) = match holder {
            ExtentHolder::Key(id) => {
                (id.0 as usize, ks.scopes.get(id.0 as usize).map_or(u32::MAX, |s| s.serial))
            }
            ExtentHolder::Extent => {
                (ks.extents.len().wrapping_sub(1), ks.extents.last().map_or(u32::MAX, |e| e.serial))
            }
            ExtentHolder::Attempt => (
                ks.deduced_default_attempts.len().wrapping_sub(1),
                ks.deduced_default_attempts.last().map_or(u32::MAX, |a| a.serial),
            ),
            _ => (usize::MAX, u32::MAX),
        };
        ChargeTarget {
            holder,
            index,
            serial,
            in_default: holder == ExtentHolder::Attempt && self.in_deduced_default_attempt(),
            suppressed: self.is_no_value_suppressed(holder),
        }
    }

    /// Charges `target` (taken by [`Self::charge_target`] while it was the
    /// innermost holder, and still open): the body of
    /// [`Self::note_extent_miss`]. `counted`: the charge counts in the
    /// unit's extent-charge statistics.
    fn apply_extent_charge(
        &mut self,
        target: ChargeTarget,
        counted: bool,
        expr: Option<ExprId>,
        event: ExtentChargeEvent,
    ) {
        if target.suppressed {
            return;
        }
        if !self.key_scopes.trait_init_frames.is_empty()
            && (expr.is_none() || !matches!(target.holder, ExtentHolder::Key(_)))
        {
            self.watch_trait_init_target(target, ReaderCharge::Event(event));
        }
        let charged = match target.holder {
            ExtentHolder::Key(id) => {
                let s = &mut self.key_scopes.scopes[id.0 as usize];
                let newly = !s.has_miss()
                    && !s.events.iter().any(|ev| matches!(ev, ScopeEvent::ConstexprLookup(_)));
                if let Some(e) = expr {
                    s.events.push(ScopeEvent::ConstexprLookup(e));
                } else if !s.has_miss() {
                    s.misses = 1;
                }
                newly && !s.shadow_failed && !s.shadow_dependent
            }
            ExtentHolder::Extent => {
                if let Some(ext) = self.key_scopes.extents.get_mut(target.index) {
                    let newly = !ext.missed;
                    ext.missed = true;
                    if newly {
                        // An open extent's miss is read like `extent_miss`
                        // (a class under its own open extent, WP-5055 r4):
                        // it advances the trait-form memo's generation.
                        self.key_scopes.miss_gen = self.key_scopes.miss_gen.wrapping_add(1);
                    }
                    newly
                } else {
                    false
                }
            }
            ExtentHolder::Attempt => {
                let in_default = target.in_default;
                if let Some(attempt) =
                    self.key_scopes.deduced_default_attempts.get_mut(target.index)
                {
                    if in_default {
                        let n = !attempt.missed;
                        attempt.missed = true;
                        n
                    } else {
                        let n = !attempt.signature_missed;
                        attempt.signature_missed = true;
                        n
                    }
                } else {
                    false
                }
            }
            ExtentHolder::Repeat | ExtentHolder::Blocked | ExtentHolder::None => false,
        };
        if charged {
            self.key_scopes.charge_seq = self.key_scopes.charge_seq.wrapping_add(1);
        }
        if charged && counted {
            self.ast.written_refs.note_extent_charge(event);
        }
    }

    /// Opens the accounting of a memoized result about to be computed
    /// (rule O, spec/ast.md §18.14.11): the memo carries whether computing
    /// it charged, so every later consumer reads the same answer as the
    /// first. With no holder open (namespace scope), an extent of
    /// `entity` holds the computation's charges; under a holder they land
    /// there, counted. Paired with [`Self::end_memo_account`].
    pub(crate) fn begin_memo_account(&mut self, entity: DeclId) -> Option<MemoAccount> {
        if !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
            || self.key_scopes.image_builds != 0
        {
            return None;
        }
        let held = !matches!(self.extent_holder(), ExtentHolder::None);
        let probe = !held && self.begin_extent(entity);
        Some(MemoAccount { seq: self.key_scopes.charge_seq, probe })
    }

    /// Ends [`Self::begin_memo_account`]: whether the computation charged.
    pub(crate) fn end_memo_account(&mut self, m: Option<MemoAccount>) -> bool {
        let Some(m) = m else { return false };
        if m.probe {
            self.drain_base_choice_reads();
            self.resolve_extent_pending();
            let missed = self.key_scopes.extents.pop().is_some_and(|e| e.missed);
            self.maybe_clear_trait_holders();
            #[cfg(debug_assertions)]
            self.sync_read_audit();
            return missed;
        }
        self.key_scopes.charge_seq != m.seq
    }

    /// Begins an entity extent for `entity` (H2, §18.14.11, WP-5026).
    /// Returns `false` when substitution keys are off.
    pub(crate) fn begin_extent(&mut self, entity: DeclId) -> bool {
        if !self.records_written_refs() || !self.ast.written_refs.subst_keys_on() {
            return false;
        }
        let serial = self.next_holder_serial();
        self.key_scopes.extents.push(Extent {
            depth: self.inst.stack.len() as u32,
            const_eval_depth: self.key_scopes.const_eval_stamps.len() as u32,
            entity: self.ast.first(entity),
            missed: false,
            serial,
            body: false,
            pending: Vec::new(),
        });
        #[cfg(debug_assertions)]
        self.sync_read_audit();
        true
    }

    /// Tells the read-set audit whether an extent opened inside the
    /// innermost audited trait evaluation is open (WP-5055 §3.5): what
    /// that extent reads, it accounts for.
    #[cfg(debug_assertions)]
    fn sync_read_audit(&self) {
        if let Some(&base) = self.key_scopes.audit_bases.last() {
            kiln_ast::trait_read_audit::set_suppressed(self.key_scopes.extents.len() as u32 > base);
        }
    }

    /// Updates the entity of the innermost open extent once its declaration is
    /// created (used by `instantiate_var_spec_decl` after `var_spec`).
    pub(crate) fn set_extent_entity(&mut self, active: bool, entity: DeclId) {
        if active && let Some(ext) = self.key_scopes.extents.last_mut() {
            ext.entity = self.ast.first(entity);
        }
    }

    /// Maps an on-demand instantiation `FrameKind` to its [`OnDemandPart`]
    /// for the `pop_inst_frame` backstop (H4, WP-5026).
    pub(crate) const fn on_demand_part_for_frame(kind: FrameKind) -> Option<OnDemandPart> {
        match kind {
            FrameKind::FunctionSpec | FrameKind::MemberFunction => Some(OnDemandPart::Body),
            FrameKind::VarTemplateInit | FrameKind::StaticDataMember => {
                Some(OnDemandPart::Initializer)
            }
            FrameKind::DefaultFunctionArg => Some(OnDemandPart::DefaultArg),
            FrameKind::Nsdmi => Some(OnDemandPart::DefaultMemberInit),
            FrameKind::ExceptionSpec => Some(OnDemandPart::ExceptionSpec),
            FrameKind::Enum => Some(OnDemandPart::Enum),
            FrameKind::Annotation => Some(OnDemandPart::Annotation),
            _ => None,
        }
    }

    /// Whether variable `v`'s template pattern has a placeholder or array of
    /// unknown bound whose concrete type is deduced from its initializer (H4).
    pub(crate) fn var_pattern_deduces_type(&self, v: DeclId) -> bool {
        let pattern =
            self.ast.spec_info(v).map(|(_, i)| i.from).or_else(|| self.ast.instantiated_from(v));
        let Some(pat) = pattern else { return false };
        if self
            .ast
            .decls
            .var(pat)
            .is_some_and(|x| x.spec.placeholder() != kiln_ast::decl::VarPlaceholder::None)
        {
            return true;
        }
        let Some(pty) = self.ast.decls.get(pat).ty() else { return false };
        self.contains_placeholder(pty)
            || self.is_ctad_placeholder(pty)
            || matches!(self.ast.types.canonical_view(pty), TypeView::IncompleteArray(_))
    }

    /// Ends an entity extent begun by [`Self::begin_extent`] (H2, X3): if
    /// `missed`, records `entity` (if formed) in `TemplState::extent_miss` and
    /// propagates one charge to the holder below.
    pub(crate) fn end_extent(&mut self, active: bool, entity: Option<DeclId>) {
        if active {
            self.drain_base_choice_reads();
            self.resolve_extent_pending();
        }
        if active
            && let Some(e) = self.key_scopes.extents.pop()
            && e.missed
        {
            let target = entity.map_or(e.entity, |d| self.ast.first(d));
            let _ = self.insert_extent_miss(target);
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
        if active {
            self.maybe_clear_trait_holders();
            #[cfg(debug_assertions)]
            self.sync_read_audit();
        }
    }

    /// Records `target` (a first declaration) in `TemplState::extent_miss`,
    /// the one way in (extent ends, lazy member extents, module images).
    /// Keeps the M2 operand walk memo sound (WP-5033 r3): a `Clean` entry
    /// stays valid unless a class of its closure, which then has a `Clean`
    /// entry of its own, enters the set; that drops every `Clean` entry
    /// (`Missed` entries stay true, the set only grows).
    pub(crate) fn insert_extent_miss(&mut self, target: DeclId) -> bool {
        let new = self.templ.extent_miss.insert(target);
        if new {
            self.key_scopes.miss_gen = self.key_scopes.miss_gen.wrapping_add(1);
        }
        if new && matches!(self.key_scopes.operand_walks.get(&target), Some(OperandWalk::Clean(_)))
        {
            self.key_scopes.operand_walks.retain(|_, w| *w == OperandWalk::Missed);
        }
        new
    }

    /// Records variable `var` (a first declaration) in
    /// `TemplState::extent_miss` as its initialization's read scope ends
    /// (WP-5058). Unlike [`Self::insert_extent_miss`] it leaves the
    /// miss-set generation alone: the bit is set before anything reads the
    /// variable's value (its readers instantiate it first), so no answer
    /// memoized earlier (a trait-form re-evaluation, WP-5059) relied on its
    /// absence, and advancing the generation would discard every
    /// re-evaluation in flight whenever one instantiates a charged
    /// variable. No operand walk is kept for a variable.
    pub(crate) fn insert_var_init_miss(&mut self, var: DeclId) -> bool {
        self.templ.extent_miss.insert(var)
    }

    /// Records `target` (a first declaration) in `TemplState::exc_spec_miss`,
    /// the one way in (lazy exception-specification extents, module
    /// images): advances the miss-set generation the trait-form memo is
    /// valid for (WP-5059 r2).
    pub(crate) fn insert_exc_spec_miss(&mut self, target: DeclId) -> bool {
        let new = self.templ.exc_spec_miss.insert(target);
        if new {
            self.key_scopes.miss_gen = self.key_scopes.miss_gen.wrapping_add(1);
        }
        new
    }

    /// Advances the miss-set generation (WP-5059 r2) after `TemplState` was
    /// replaced as a whole (a PCH snapshot restore, which also requires the
    /// transient memo to be empty).
    pub(crate) fn miss_sets_replaced(&mut self) {
        self.key_scopes.miss_gen = self.key_scopes.miss_gen.wrapping_add(1);
    }

    /// Removes `target` from `TemplState::extent_miss` (a retired function
    /// specialization). A memoized class leaving the set clears the M2
    /// memo (WP-5033 r3); only functions leave it today.
    pub(crate) fn remove_extent_miss(&mut self, target: DeclId) {
        if !self.templ.extent_miss.remove(&target) {
            return;
        }
        self.key_scopes.miss_gen = self.key_scopes.miss_gen.wrapping_add(1);
        if self.key_scopes.operand_walks.contains_key(&target) {
            self.key_scopes.operand_walks.clear();
        }
    }

    fn next_holder_serial(&mut self) -> u32 {
        let s = self.key_scopes.holder_serial;
        self.key_scopes.holder_serial = s.wrapping_add(1);
        s
    }

    fn no_extent_holder_open(&self) -> bool {
        self.key_scopes.scopes.is_empty()
            && self.key_scopes.extents.is_empty()
            && self.key_scopes.deduced_default_attempts.is_empty()
    }

    /// Clears the transient trait stamps once no holder is open (WP-5033 M1).
    /// Also ends the trait-form memo's holder nest (WP-5059 r3).
    fn maybe_clear_trait_holders(&mut self) {
        if (!self.key_scopes.trait_holders.is_empty()
            || !self.key_scopes.trait_init_memo.is_empty())
            && self.no_extent_holder_open()
        {
            self.key_scopes.trait_holders.clear();
            self.key_scopes.var_scope_traits.clear();
            self.key_scopes.trait_init_memo.clear();
        }
    }

    /// The identity of a recording holder (WP-5033 M1); `None` for a
    /// repeat, a blocked context, or no holder.
    fn holder_stamp(&self, holder: ExtentHolder) -> Option<HolderStamp> {
        match holder {
            ExtentHolder::Key(id) => {
                self.key_scopes.scopes.get(id.0 as usize).map(|s| HolderStamp::Key(id.0, s.serial))
            }
            ExtentHolder::Extent => {
                self.key_scopes.extents.last().map(|e| HolderStamp::Extent(e.serial))
            }
            ExtentHolder::Attempt => self
                .key_scopes
                .deduced_default_attempts
                .last()
                .map(|a| HolderStamp::Attempt(a.serial, self.in_deduced_default_attempt())),
            ExtentHolder::Repeat | ExtentHolder::Blocked | ExtentHolder::None => None,
        }
    }

    /// Stamps the non-dependent T1 / T2 trait node `e` with the holder its
    /// evaluation (and so every event the evaluation raised) went to
    /// (spec/ast.md §18.14.11, WP-5033 M1). Called once the node is built.
    pub(crate) fn stamp_trait_holder(&mut self, e: ExprId) {
        if !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
            || self.no_extent_holder_open()
            || self.ast.exprs.get(e).kind() != ExprKind::TypeTraitExpr
        {
            return;
        }
        let t = self.ast.exprs.type_trait(e);
        // A trait a variable initialization read scope accounted by its
        // operands (WP-5058) is proved for the entity extent it ran under,
        // as a T1 / T2 trait is: the scope puts the variable in
        // `extent_miss` when an operand misses.
        let var_scope = !trait_reads_extents(t)
            && !self.key_scopes.var_read_scopes.is_empty()
            && var_init_trait_read(t) == VarInitTraitRead::Operands;
        if !trait_reads_extents(t) && !var_scope {
            return;
        }
        let holder = self.extent_holder();
        if self.is_no_value_suppressed(holder) || (var_scope && holder != ExtentHolder::Extent) {
            return;
        }
        if let Some(stamp) = self.holder_stamp(holder) {
            let _ = self.key_scopes.trait_holders.insert(e, stamp);
            if var_scope {
                let _ = self.key_scopes.var_scope_traits.insert(e);
            }
        }
    }

    /// Whether T1 / T2 trait node `e` was evaluated under `holder` (WP-5033
    /// M1): its reads were then accounted to that holder.
    fn trait_evaluated_under(&self, e: ExprId, holder: ExtentHolder) -> bool {
        (trait_reads_extents(self.ast.exprs.type_trait(e))
            || (holder == ExtentHolder::Extent && self.key_scopes.var_scope_traits.contains(&e)))
            && self
                .holder_stamp(holder)
                .is_some_and(|h| self.key_scopes.trait_holders.get(&e) == Some(&h))
    }

    /// Whether the open holder reached by an event would record it: keys
    /// are on, a holder is open, and it is not a repeat or blocked.
    fn extent_events_recorded(&self) -> bool {
        self.records_written_refs()
            && self.ast.written_refs.subst_keys_on()
            && !self.no_extent_holder_open()
    }

    /// M3 reuse probe (spec/ast.md §18.14.11, WP-5033): a lazily formed
    /// member (implicit special member, inheriting constructor, defaulted
    /// comparison) whose declaration extent missed charges the reader.
    pub(crate) fn probe_member_extent(&mut self, f: DeclId) {
        if self.templ.extent_miss.is_empty() || !self.extent_events_recorded() {
            return;
        }
        let first = self.ast.first(f);
        if self.templ.extent_miss.contains(&first) {
            if self.key_scopes.extents.iter().any(|e| e.entity == first) {
                self.key_scopes.trait_init_ctx = self.key_scopes.trait_init_ctx.wrapping_add(1);
            } else {
                self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
            }
        }
    }

    /// Opens the read scope of a T1 / T2 trait evaluation (spec/ast.md
    /// §18.14.11, WP-5055 §3.2) when it runs under a recording holder:
    /// from here to [`Self::end_trait_reads`] the gates note every class
    /// the evaluation reads. Scopes nest; an inner trait drains to its own
    /// holder.
    pub(crate) fn begin_trait_reads(&mut self) -> Option<TraitReads> {
        if !self.extent_events_recorded() {
            return None;
        }
        let holder = self.holder_stamp(self.extent_holder())?;
        let mark = self.key_scopes.class_reads.borrow().len();
        let depth = self.key_scopes.class_read_depth.get();
        self.key_scopes.class_read_depth.set(depth + 1);
        #[cfg(debug_assertions)]
        let audited = self.key_scopes.verified_inst_patterns.is_some();
        #[cfg(debug_assertions)]
        if audited {
            self.key_scopes.audit_bases.push(self.key_scopes.extents.len() as u32);
            kiln_ast::trait_read_audit::arm();
        }
        Some(TraitReads {
            mark,
            holder,
            #[cfg(debug_assertions)]
            audited,
        })
    }

    /// Closes a trait read scope (WP-5055 §3.3): each class read (as a
    /// first declaration, once) that has a definition is linked as a
    /// completion of the holder (X3 on its own bit; R3 links its partial
    /// match keys) and summarized by the memoized subobject walk; any
    /// miss charges the holder once. A class without a definition read no
    /// completion (reading one needs an instantiation, which G4 notes).
    /// Runs before the node is stamped, under the holder of the begin.
    pub(crate) fn end_trait_reads(&mut self, r: TraitReads, loc: Loc) {
        let depth = self.key_scopes.class_read_depth.get();
        self.key_scopes.class_read_depth.set(depth.saturating_sub(1));
        let mut reads = self.key_scopes.class_reads.borrow_mut().split_off(r.mark);
        #[cfg(debug_assertions)]
        let audit_log = if r.audited {
            let _ = self.key_scopes.audit_bases.pop();
            kiln_ast::trait_read_audit::disarm()
        } else {
            Vec::new()
        };
        debug_assert_eq!(
            self.holder_stamp(self.extent_holder()),
            Some(r.holder),
            "a trait read scope drains under the holder it began under"
        );
        // A class being defined answers from its open extent's state: the
        // reads queued so far (rules L and M) are applied first, or a miss
        // read earlier in the same class would be seen only at its end.
        self.drain_base_choice_reads();
        let missed = self.drain_class_reads(&mut reads, true);
        if missed {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
        if !self.key_scopes.var_read_scopes.is_empty() {
            // A variable initialization this evaluation is part of read
            // the same classes (WP-5058).
            self.key_scopes.class_reads.borrow_mut().extend_from_slice(&reads);
        }
        #[cfg(debug_assertions)]
        if !audit_log.is_empty() {
            self.audit_trait_reads(&reads, audit_log, loc);
        }
        #[cfg(not(debug_assertions))]
        let _ = loc;
    }

    /// The drain of a read scope (WP-5055 §3.3): maps `reads` to first
    /// declarations, once each, and walks every class with a definition
    /// (a pattern's specializations are what complete); `link` also links
    /// each as a completion of the holder. Whether a walk missed.
    fn drain_class_reads(&mut self, reads: &mut Vec<DeclId>, link: bool) -> bool {
        for d in reads.iter_mut() {
            *d = self.ast.first(*d);
        }
        reads.sort_unstable();
        reads.dedup();
        let mut missed = false;
        for &c in reads.iter() {
            let Some(def) = self.ast.definition(c) else { continue };
            if self.ast.decls.get(def).has(DeclFlags::DEPENDENT_CTX) {
                continue;
            }
            if link {
                self.link_completion(c, None);
            } else if missed {
                break;
            }
            if !missed {
                let walk = self.operand_walk(c, 0);
                if link && !walk.cacheable {
                    // A trait read an open extent or a class not yet
                    // complete (WP-5059 r3). A variable scope's drain
                    // re-reads its traits' classes and is not one.
                    self.key_scopes.trait_init_ctx = self.key_scopes.trait_init_ctx.wrapping_add(1);
                }
                missed = walk.missed || (!link && self.base_clause_charged_in_closure(c));
            }
        }
        missed
    }

    /// Whether a class of the subobject closure of class `c` (its bases and
    /// class-typed fields, transitively) has a `BaseClause` key that is not
    /// complete (WP-5058): its bases were selected by a substitution the
    /// key did not prove, so a read of the class's layout or bases can
    /// change with it. A variable initialization's drain consults it beside
    /// the subobject walk; a key reading the class delegates instead.
    fn base_clause_charged_in_closure(&self, c: DeclId) -> bool {
        let ast = &self.ast;
        let mut seen: FxHashSet<DeclId> = FxHashSet::default();
        let mut work = vec![ast.first(c)];
        while let Some(cur) = work.pop() {
            if !seen.insert(cur) {
                continue;
            }
            if seen.len() > 256 {
                return true;
            }
            if let Some((template, args)) = self.base_clause_key_identity(cur)
                && let Some(k) =
                    ast.written_refs.subst_key_of(SubstKind::BaseClause, template, args, 0)
                && ast.written_refs.subst_key(k).unaccounted() != Some(0)
            {
                return true;
            }
            let Some(def) = ast.definition(cur) else { continue };
            for b in ast.decls.bases(def, &ast.lists) {
                if let Some(r) = self.subobject_class(b.ty) {
                    work.push(r);
                }
            }
            for m in ast.members(def) {
                if self.kind_of(m) == DeclKind::Field
                    && let Some(r) = ast.decls.get(m).ty().and_then(|t| self.subobject_class(t))
                {
                    work.push(r);
                }
            }
        }
        false
    }

    /// Opens a variable initialization read scope (WP-5058): from here to
    /// [`Self::end_var_init_reads`] the gates note every class the
    /// initialization reads, through overload resolution and conversions
    /// as well as through its operands. Under any holder or none: the
    /// drain is the variable's own bit.
    fn begin_var_init_reads(&mut self) -> Option<VarInitReads> {
        if !self.records_written_refs() || !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let mark = self.key_scopes.class_reads.borrow().len();
        let depth = self.key_scopes.class_read_depth.get();
        self.key_scopes.class_read_depth.set(depth + 1);
        self.key_scopes.var_read_scopes.push(std::cell::Cell::new(false));
        Some(VarInitReads { mark })
    }

    /// Opens the read scope of the initialization of variable `v`, as
    /// written (the parser) or instantiated (a variable template
    /// specialization, a static data member of a class specialization),
    /// unless `v` is local to a function (WP-5058). A written initializer's
    /// non-dependent parts are resolved once, at the pattern, for every
    /// specialization: the pattern's bit stands for them
    /// ([`Self::var_init_read_missed`]).
    pub fn begin_written_var_init_reads(&mut self, v: Option<DeclId>) -> Option<VarInitReads> {
        let v = v?;
        if self.kind_of(v) != DeclKind::Var
            || self.ast.decls.get(v).ctx().is_some_and(|c| self.kind_of(c).is_function())
        {
            return None;
        }
        self.begin_var_init_reads()
    }

    /// Closes a variable initialization read scope (WP-5058): when the
    /// subobject walk of a class it read misses, `var` enters
    /// `extent_miss` (its value is not proved by the expression alone,
    /// [`Self::dependent_object_init_unproved`]) and a key holding the
    /// initialization (its `VarInit` key) is charged; an extent is not:
    /// every read of the value consults the bit. The reads stay noted
    /// for an enclosing scope.
    pub fn end_var_init_reads(&mut self, r: Option<VarInitReads>, var: DeclId) {
        let Some(r) = r else { return };
        let depth = self.key_scopes.class_read_depth.get();
        self.key_scopes.class_read_depth.set(depth.saturating_sub(1));
        let charged = self.key_scopes.var_read_scopes.pop().is_some_and(|c| c.get());
        if charged {
            // The enclosing initialization reads this variable's value.
            self.charge_var_init_reads();
        }
        let mut reads = self.key_scopes.class_reads.borrow_mut().split_off(r.mark);
        let init = self.ast.redecls_of(var).find_map(|d| self.ast.decls.var(d)?.init);
        let dependent = self.var_pattern_type_dependent(var);
        if self.drain_class_reads(&mut reads, false)
            || charged
            || ((dependent || !self.templ.extent_miss.is_empty())
                && init.is_some_and(|init| self.var_init_expr_charges(var, init, dependent)))
        {
            let _ = self.insert_var_init_miss(self.ast.first(var));
            if matches!(self.extent_holder(), ExtentHolder::Key(_)) {
                self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
            } else if let Some(id) = self.innermost_var_init_key() {
                // A member declaration extent (WP-5068) opened inside the
                // variable's `VarInit` key holds the events; the key that
                // holds the initialization is charged as well.
                let s = &mut self.key_scopes.scopes[id.0 as usize];
                s.misses = s.misses.saturating_add(1);
            }
        }
        if depth > 1 {
            self.key_scopes.class_reads.borrow_mut().extend_from_slice(&reads);
        }
    }

    /// The recording `VarInit` key scope of the innermost instantiation
    /// frame that opened a key scope, if it is one.
    fn innermost_var_init_key(&self) -> Option<KeyScopeId> {
        let f = self.inst.stack.frames.iter().rev().find(|f| f.key_scope != 0)?;
        let id = KeyScopeId(f.key_scope - 1);
        (self.key_scopes.scopes.get(id.0 as usize)?.kind == SubstKind::VarInit
            && self.key_scope_records(id))
        .then_some(id)
    }

    /// Whether the concrete initializer `init` of variable `var` reads a
    /// value whose own read scope was charged (WP-5058 r4, spec/ast.md
    /// §18.14.11), by a walk of the expression: a variable that carries a
    /// bit ([`Self::var_init_read_missed`]: its own, its pattern's or that
    /// of what it was instantiated from), or an enumerator whose
    /// enumeration does. The default arguments and default member
    /// initializers it uses are walked as part of it; unevaluated
    /// operands read no value. A function-local variable is part of a
    /// body, not of this rule (its declaration has no extent).
    ///
    /// For a variable instantiated from a pattern of dependent type
    /// (`dependent`, [`Self::var_pattern_type_dependent`]), whose value
    /// the static proof stands for, it also charges, failing closed (WP-5058
    /// r5): a `noexcept` operator that is not value-dependent (it reads an
    /// exception specification, which the read scope does not note), and a
    /// call of or reference to a function instantiated from a template
    /// whose constexpr body no complete `ConstexprBody` key accounts for
    /// ([`Self::var_init_body_charges`]: the body was instantiated once,
    /// here or earlier, so its reads are not this initialization's to
    /// note). The namespace-scope declaration extent (WP-5062) holds both
    /// in a variable of non-dependent type.
    fn var_init_expr_charges(&self, var: DeclId, init: ExprId, dependent: bool) -> bool {
        let ast = &self.ast;
        let ex = &ast.exprs;
        let missed = |d: DeclId| self.templ.extent_miss.contains(&ast.first(d));
        let mut pending = vec![init];
        while let Some(e) = pending.pop() {
            match ex.get(e).kind() {
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let d = ex.decl(e);
                    let k = self.kind_of(d);
                    if dependent && k.is_function() && self.var_init_body_charges(d) {
                        return true;
                    }
                    if k == DeclKind::EnumConstant {
                        if ast.decls.get(d).ctx().is_some_and(missed) {
                            return true;
                        }
                    } else if d != var
                        && ast.decls.var(d).is_some()
                        && !ast.decls.get(d).ctx().is_some_and(|c| self.kind_of(c).is_function())
                        && self.var_init_read_missed(d)
                    {
                        return true;
                    }
                }
                ExprKind::CXXNoexceptExpr if dependent && !self.expr_is_value_dependent(e) => {
                    return true;
                }
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::UserDefinedLiteral
                    if dependent
                        && self.callee_decl(e).is_some_and(|f| self.var_init_body_charges(f)) =>
                {
                    return true;
                }
                ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXInheritedCtorInitExpr
                    if dependent && self.var_init_body_charges(ex.constructor(e)) =>
                {
                    return true;
                }
                ExprKind::CXXDefaultArgExpr => {
                    pending.extend(
                        ast.decls.param(ex.default_arg_param(e)).and_then(|p| p.default_arg),
                    );
                    continue;
                }
                ExprKind::CXXDefaultInitExpr => {
                    pending.extend(ast.decls.field(ex.default_init_field(e)).and_then(|f| f.init));
                    continue;
                }
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::TypeTraitExpr
                | ExprKind::ArrayTypeTraitExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::OffsetOfExpr
                | ExprKind::ConceptSpecializationExpr => continue,
                _ => {}
            }
            ex.children_into(e, &ast.lists, &mut pending);
        }
        false
    }

    /// Whether a variable initializer's call of, or reference to, function
    /// `f` charges a variable of dependent type (WP-5058 r5), as a key's
    /// closed walk charges it: `f` has a constexpr definition instantiated
    /// from a pattern (a function template specialization, a member of a
    /// class template specialization) and no complete `ConstexprBody` key
    /// accounts for it.
    fn var_init_body_charges(&self, f: DeclId) -> bool {
        self.has_dependent_constexpr_definition(f)
            && self.collect_constexpr_body_delegation(f).is_none_or(|d| {
                let refs = &self.ast.written_refs;
                refs.subst_delegation_key(d)
                    .is_none_or(|k| refs.subst_key(k).unaccounted() != Some(0))
            })
    }

    /// Accounts the evaluation of builtin trait `t` on `operands` inside a
    /// variable's initialization read scope (WP-5058), by
    /// [`var_init_trait_read`]: a pure trait suspends the gates (a key
    /// over it is proved outright, so the variable records nothing
    /// either); an operand reader notes every operand, so each operand's
    /// subobject walk decides, and keeps the gates for what the
    /// evaluation forms; anything else charges the variable. Returns the
    /// depth to hand back to [`Self::resume_class_reads`].
    pub(crate) fn var_init_trait_reads(&self, t: TypeTrait, operands: &[QualType]) -> Option<u32> {
        if self.key_scopes.var_read_scopes.is_empty() {
            return None;
        }
        match var_init_trait_read(t) {
            VarInitTraitRead::Pure => Some(self.key_scopes.class_read_depth.replace(0)),
            VarInitTraitRead::Operands => {
                for &q in operands {
                    self.note_type_read(q);
                }
                None
            }
            VarInitTraitRead::Charge => {
                self.charge_var_init_reads();
                None
            }
        }
    }

    /// Notes type `q`, the operand of a builtin that reads its layout
    /// (`sizeof`, `alignof`, `__datasizeof`, `__builtin_offsetof`,
    /// `typeid`, `__builtin_bit_cast`), for an open variable
    /// initialization read scope (WP-5058): the class's subobject walk
    /// decides, as for a trait operand.
    pub(crate) fn note_var_init_type_read(&self, q: QualType) {
        if !self.key_scopes.var_read_scopes.is_empty() {
            self.note_type_read(q);
        }
    }

    /// Charges the innermost open variable initialization read scope
    /// outright (WP-5058): its variable enters `extent_miss` when it ends.
    fn charge_var_init_reads(&self) {
        if let Some(innermost) = self.key_scopes.var_read_scopes.last() {
            innermost.set(true);
        }
    }

    /// Ends a [`Self::suspend_class_reads_for_trait`] suspension.
    pub(crate) fn resume_class_reads(&self, saved: Option<u32>) {
        if let Some(depth) = saved {
            self.key_scopes.class_read_depth.set(depth);
        }
    }

    /// Notes that the open trait evaluations read class `d` (WP-5055 §3.4):
    /// one `Cell` load when none is open.
    #[inline]
    pub(crate) fn note_class_read(&self, d: DeclId) {
        if self.key_scopes.class_read_depth.get() != 0 {
            self.push_class_read(d);
        }
    }

    fn push_class_read(&self, d: DeclId) {
        if matches!(self.kind_of(d), DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization) {
            self.key_scopes.class_reads.borrow_mut().push(d);
        }
    }

    /// Notes the class type `q` names for the open trait evaluations
    /// (WP-5055 §3.4, addendum N1): cv, references and arrays are peeled;
    /// a pointer, member pointer or function type names no class read (a
    /// pointee or signature class is read by a base query, a completion
    /// request or a formed call, each a gate of its own); template
    /// arguments are not entered; dependent types are skipped.
    pub(crate) fn note_type_read(&self, q: QualType) {
        if self.key_scopes.class_read_depth.get() == 0 {
            return;
        }
        let t = &self.ast.types;
        let mut q = q;
        for _ in 0..256 {
            if q == QualType::ERROR {
                return;
            }
            let c = t.canonical(q);
            if t.flags(c.ty()).intersects(TypeFlags::DEPENDENT) {
                return;
            }
            q = match t.view(c.ty()) {
                TypeView::LValueRef(x)
                | TypeView::RValueRef(x)
                | TypeView::IncompleteArray(x)
                | TypeView::Paren(x)
                | TypeView::Atomic(x)
                | TypeView::ExtQual { base: x, .. } => x,
                TypeView::ConstantArray(a) => a.elem,
                TypeView::VariableArray { elem, .. } => elem,
                TypeView::Pointer(_) | TypeView::MemberPointer { .. } | TypeView::Function(_) => {
                    return;
                }
                TypeView::Record(r) => {
                    self.push_class_read(r);
                    return;
                }
                _ => {
                    if let Some(r) = t.as_record(c) {
                        self.push_class_read(r);
                    }
                    return;
                }
            };
        }
    }

    /// Notes the classes function `f` makes a trait evaluation read as a
    /// candidate (WP-5055 G2, addendum N3): its semantic class and its
    /// lexical class (a friend). Its return class is read where the result
    /// is completed (G4), bound (G6) or tested for a base (G5).
    pub(crate) fn note_function_read(&self, f: DeclId) {
        if self.key_scopes.class_read_depth.get() == 0 {
            return;
        }
        let d = self.ast.decls.get(f);
        for c in [d.ctx(), self.ast.decls.lexical_ctx(f)].into_iter().flatten() {
            self.push_class_read(c);
        }
    }

    /// The read-set audit of one trait evaluation (WP-5055 §3.5, debug
    /// builds under written-reference verification): every class whose
    /// definition the evaluation looked up outside an extent it opened
    /// must be in the subobject closure of its read set or being defined;
    /// otherwise the read is recorded for the end-of-unit report and the
    /// holder is charged.
    #[cfg(debug_assertions)]
    fn audit_trait_reads(&mut self, reads: &[DeclId], log: Vec<DeclId>, loc: Loc) {
        let mut closure: FxHashSet<DeclId> = FxHashSet::default();
        let mut work: Vec<DeclId> = reads.to_vec();
        while let Some(c) = work.pop() {
            if !closure.insert(c) {
                continue;
            }
            let Some(def) = self.ast.definition(c) else { continue };
            let ast = &self.ast;
            let mut subs: Vec<QualType> =
                ast.decls.bases(def, &ast.lists).map(|b| ast.types.canonical(b.ty)).collect();
            subs.extend(
                ast.members(def)
                    .filter(|&m| self.kind_of(m) == DeclKind::Field)
                    .filter_map(|m| ast.decls.get(m).ty()),
            );
            for sub in subs {
                if let Some(s) = self.subobject_class(self.ast.types.canonical(sub)) {
                    work.push(s);
                }
            }
        }
        let mut stray = None;
        for d in log {
            let f = self.ast.first(d);
            if closure.contains(&f)
                || self.ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
                || self
                    .defining
                    .iter()
                    .chain(&self.suspended_defining)
                    .any(|&x| self.ast.first(x) == f)
            {
                continue;
            }
            stray = Some(f);
            break;
        }
        if let Some(c) = stray {
            self.key_scopes.stray_trait_reads.push((loc, c));
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
    }

    /// Reports the classes trait evaluations read outside their read sets
    /// (WP-5055 §3.5) as `drv_verify_written_refs` errors.
    #[cfg(debug_assertions)]
    pub(crate) fn report_stray_trait_reads(&self) {
        let sm = self.diags.sm();
        for &(at, c) in &self.key_scopes.stray_trait_reads {
            let msg = format!("trait read outside its read set: '{}'", self.decl_name(c));
            self.diag(kiln_diag::DiagId::drv_verify_written_refs, sm.spelling_loc(at))
                .arg(msg)
                .emit(self.diags);
        }
    }

    /// M3 for a T1 trait (WP-5033 r2): the implicit special member `k` of
    /// class `r` is read by the trait, which declares it when it is not yet
    /// declared (its lazy member extent then charges); one declared before
    /// passes the M3 probe, so the account does not depend on who declared
    /// it first.
    pub(crate) fn probe_implicit_special(&mut self, r: DeclId, k: crate::class::SpecialKind) {
        if self.templ.extent_miss.is_empty() || !self.extent_events_recorded() {
            return;
        }
        let d = self.class_def(r);
        let found = match k {
            crate::class::SpecialKind::Dtor => self.ast.destructor(d),
            _ => self.ast.constructors(d).iter().find(|&m| {
                self.ast.decls.get(m).has(DeclFlags::IMPLICIT) && self.special_kind_of(m) == Some(k)
            }),
        };
        if let Some(m) = found.filter(|&m| self.ast.decls.get(m).has(DeclFlags::IMPLICIT)) {
            self.probe_member_extent(m);
        }
    }

    /// A T1 trait reads a lazily formed member fact it does not form
    /// (WP-5033 r2: the deletedness of a trivial implicit default
    /// constructor read by `__builtin_is_implicit_lifetime`): whether it is
    /// already formed depends on unrelated uses, so the read charges
    /// whatever the order (fail-closed).
    pub(crate) fn note_unformed_member_read(&mut self) {
        if self.extent_events_recorded() {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
    }

    /// Begins the declaration extent of class `r` (WP-5033 r2, WP-5055
    /// addendum A1): a class no extent of its own is open for (a
    /// non-template class, an explicit or member specialization, a local
    /// class) is accounted like a specialization with no arguments. The
    /// extent opens at the class's head, before its base clause
    /// (`act_on_start_record_definition`; a class with no start hook opens
    /// it at its `}`), and is kept through the completion at `}` (destructor
    /// and eligible member selection, the implicit members declared there,
    /// the defaulted members' deletedness). It is re-opened for the replay
    /// of the class's default arguments, exception specifications and
    /// default member initializers (A2), not for its member bodies. A miss
    /// puts the class in `extent_miss` (`MemberFact::Declaration`), where
    /// X3 at every completion link and the M2 walk of every trait over it,
    /// or over a class built on it, find it; the holder below is charged
    /// (observed).
    ///
    /// A class in a dependent context (a class template's or partial
    /// specialization's pattern, a member class of one) gets the same
    /// extent for the reads its definition makes non-dependently: a miss
    /// puts the pattern in `extent_miss`, and every class instantiated
    /// from it inherits the miss ([`Self::note_pattern_extent_miss`]).
    pub(crate) fn begin_class_extent(&mut self, r: DeclId) -> Option<MemberExtent> {
        if !self.extent_events_possible() {
            return None;
        }
        let first = self.ast.first(r);
        if self.key_scopes.extents.iter().any(|e| e.entity == first) {
            return None;
        }
        let me = self.begin_member_extent(r, true);
        // A class template's head (its default template arguments) and a
        // partial specialization's template-argument list were read before
        // this extent opened (rules L and M): those reads are the
        // pattern's too, read by every instantiation (F12).
        if me.active
            && (self.kind_of(r) == DeclKind::ClassTemplatePartialSpecialization
                || self.ast.partial_spec_info(r).is_some()
                || self.ast.described_template(r).is_some())
        {
            self.replay_head_reads();
        }
        Some(me)
    }

    /// Queues the reads (rules L and M) made since the innermost template
    /// head began ([`KeyScopes::head_reads`]) on the innermost holder,
    /// the extent of the entity that head declares.
    fn replay_head_reads(&mut self) {
        let Some(start) = self.head_refs_start() else { return };
        let target = self.charge_target();
        let counted =
            self.key_scopes.shadow_alias_replays == 0 && self.key_scopes.image_builds == 0;
        // Logged in written-refs order: the head's reads are the tail.
        let reads = self.key_scopes.head_reads.get_mut();
        let from = reads.iter().rposition(|&(pos, ..)| pos < start).map_or(0, |i| i + 1);
        let replay: Vec<(DeclId, bool)> = reads[from..].iter().map(|&(_, c, m)| (c, m)).collect();
        let q = self.key_scopes.base_choice_reads.get_mut();
        for (class, member) in replay {
            q.push(BaseChoiceRead { class, member, target, counted, owner: None });
        }
    }

    /// The reads (rules L and M) a function, variable or alias template's
    /// head made, and, for a variable template, its declaration and
    /// initializer, are its pattern's (spec/ast.md §18.14.11, F12): read
    /// under an extent of `pattern`, a miss puts `pattern` and its
    /// template declaration `template` in `extent_miss`, the bit its keys
    /// (rule P) and the lookups that find it (rule M) read. Not observed:
    /// the holder the reads were made under was charged by them.
    pub(crate) fn note_template_head_reads(&mut self, pattern: DeclId, template: DeclId) {
        if !self.extent_events_possible()
            || !self.inst.stack.is_empty()
            || self.key_scopes.head_reads.get_mut().is_empty()
        {
            return;
        }
        let me = self.begin_member_extent(pattern, false);
        if !me.active {
            return;
        }
        self.replay_head_reads();
        if self.end_member_extent_as(me, Some((Some(pattern), MemberFact::Declaration))) {
            let _ = self.insert_extent_miss(template);
        }
    }

    /// Ends an extent begun by [`Self::begin_class_extent`]. The extent is
    /// the innermost open one: every exit of the class's definition ends
    /// it (`ClassBuild` teardown, spec/ast.md §18.14.11).
    pub(crate) fn end_class_extent(&mut self, me: Option<MemberExtent>, r: DeclId) {
        if let Some(me) = me {
            debug_assert!(
                !me.active
                    || self.key_scopes.extents.last().map(|e| e.entity) == Some(self.ast.first(r)),
                "a class extent ends as the innermost open extent"
            );
            self.end_member_extent(me, Some(r), MemberFact::Declaration);
        }
    }

    /// Re-opens the extent of class `r` for the replay of its late-parsed
    /// default arguments, exception specifications and default member
    /// initializers (WP-5055 addendum A2); paired with
    /// [`Self::act_on_finish_late_member_parts`]. Member bodies are not
    /// declarations and replay outside it.
    pub fn act_on_start_late_member_parts(&mut self, r: DeclId) {
        let me = self.begin_class_extent(r);
        self.key_scopes.late_part_extents.push(me);
    }

    /// Re-opens the extent of class `r` for the replay of the inline body
    /// of member or hidden friend `f` when `f` is declared with a
    /// placeholder return type (`auto`, `decltype(auto)`, `operator auto`;
    /// spec/ast.md §18.14.11, WP-5055 r3 F6): the body's deduction decides
    /// the member's declared type, so a miss in it is a miss of the class's
    /// declarations. A body of a member with a written return type stays
    /// outside the extent. Paired with
    /// [`Self::act_on_finish_late_member_parts`].
    pub fn act_on_start_late_member_body(&mut self, r: DeclId, f: DeclId) {
        let me = if self.declared_with_placeholder_return(f) {
            self.begin_class_extent(r)
        } else {
            None
        };
        self.key_scopes.late_part_extents.push(me);
    }

    /// X3 for a member alias template (spec/ast.md §18.14.11, WP-5055 r3
    /// F7): the alias `tmpl`'s aliased type is one of its class's
    /// declarations, read by every substitution of the alias, so the alias
    /// key consults the bit of a class accounted through its declaration
    /// extent (a non-template class, an explicit specialization). A class
    /// still under an open extent of its own reads as missed iff that
    /// extent has already missed (A4). A member alias template of an
    /// instantiated class is not linked (a known gap: its class's bit is
    /// class-wide), nor is a non-dependent read of a class template's
    /// definition, which is in no extent.
    pub(crate) fn link_member_alias_class(&mut self, tmpl: DeclId) {
        if !self.extent_events_recorded() {
            return;
        }
        // The member's own bit is read at the key's open (rule P).
        if self.pattern_bit_set(tmpl) {
            return;
        }
        let Some(ctx) = self.ast.decls.get(tmpl).ctx() else { return };
        if !matches!(self.kind_of(ctx), DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization)
            || self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX)
        {
            return;
        }
        let declared = match self.ast.spec_info(ctx) {
            Some((_, i)) => i.kind == SpecKind::ExplicitSpecialization,
            None => self.ast.instantiated_from(ctx).is_none(),
        };
        if !declared {
            return;
        }
        let c = self.ast.first(ctx);
        self.drain_base_choice_reads();
        // Under the class's own open extent (A4), or a re-opened one that
        // keeps an earlier miss (r4 F9). Several extents of the class can be
        // open at once (a member's extent inside the class's): any that
        // missed counts.
        let missed = self.templ.extent_miss.contains(&c)
            || self.key_scopes.extents.iter().any(|e| e.entity == c && e.missed);
        if missed {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
    }

    /// Rule P (spec/ast.md §18.14.11): a key that substitutes pattern
    /// `template` (its region `region_decl`) reads the pattern's
    /// definition-time bit when it opens: a set bit charges the key just
    /// opened. A member alias template of an instantiated class has its
    /// own bit (set by its instantiation's extent, which inherits its
    /// pattern's). Not for a `BaseClause` key: its class's pattern bit is
    /// read by the class's extent (D2).
    fn link_pattern_bit(&mut self, template: DeclId, region_decl: DeclId) {
        if self.extent_events_recorded()
            && (self.pattern_bit_set(template) || self.pattern_bit_set(region_decl))
        {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
    }

    /// A variable template's specialization reads the definition-time bit
    /// of its template (rule P; its head's, declaration's and initializer's
    /// reads, [`Self::note_template_head_reads`]): called under the
    /// specialization's extent, as a class instantiation reads its
    /// pattern's ([`Self::note_pattern_extent_miss`]).
    pub(crate) fn note_var_template_bit(&mut self, tmpl: DeclId) {
        if self.extent_events_recorded() && self.pattern_bit_set(tmpl) {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
    }

    /// Whether pattern `d`'s own declaration extent missed.
    fn pattern_bit_set(&self, d: DeclId) -> bool {
        !self.templ.extent_miss.is_empty() && self.templ.extent_miss.contains(&self.ast.first(d))
    }

    /// Whether a substitution delegated to with no key is provably
    /// trivial ([`WrittenRefs::is_delegation_trivial`]) and reads no
    /// pattern whose bit is set (rule P): a set bit makes the key open.
    pub(crate) fn delegation_trivial(&self, d: SubstDelegation) -> bool {
        !self.pattern_bit_set(d.template)
            && self.ast.written_refs.is_delegation_trivial(&self.ast, d)
    }

    /// Opens the per-member extent of pattern member `m` while class
    /// `class` is instantiated (spec/ast.md §18.14.11): what the
    /// substitution of the class's arguments into the member's declaration
    /// reads, the member reads, and so does its pattern's declaration (a
    /// pattern member in `extent_miss` charges the extent at once) and
    /// every sibling member it names whose own extent missed
    /// ([`Self::note_sibling_named`]). The miss is observed: the class's
    /// own extent misses too, as for any member declaration. Paired with
    /// [`Self::end_inst_member_extent`].
    pub(crate) fn begin_inst_member_extent(
        &mut self,
        m: DeclId,
        class: DeclId,
    ) -> Option<MemberExtent> {
        if !self.extent_events_recorded() {
            return None;
        }
        let me = self.begin_member_extent(class, true);
        if !me.active {
            return None;
        }
        self.key_scopes.member_extent_marks.push(self.key_scopes.extents.len() as u32);
        if self.templ.extent_miss.contains(&self.ast.first(m)) {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
        Some(me)
    }

    /// Ends [`Self::begin_inst_member_extent`]'s extent: a miss records the
    /// instantiated member `made` ([`Self::note_member_miss`]).
    pub(crate) fn end_inst_member_extent(
        &mut self,
        me: Option<MemberExtent>,
        made: Option<DeclId>,
    ) {
        let Some(mut me) = me else { return };
        self.drain_base_choice_reads();
        let _ = self.key_scopes.member_extent_marks.pop();
        // A member typedef, alias or alias template is read only by name
        // (rule M) or by enumeration: its miss sets its own bit and the
        // class's member flag, not the class's bit (rule M).
        let by_name = made.is_some_and(|d| {
            matches!(
                self.kind_of(d),
                DeclKind::TypeAliasTemplate | DeclKind::TypeAlias | DeclKind::Typedef
            ) && !self.ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
        });
        if by_name {
            me.observed = false;
        }
        if self.end_member_extent_as(me, None)
            && let Some(d) = made
        {
            self.note_member_miss(d);
            if by_name && let Some(class) = self.ast.decls.get(d).ctx() {
                let class = self.ast.first(class);
                if self.key_scopes.member_missed_classes.insert(class) {
                    // Read by member enumeration: the trait-form memo's
                    // generation advances (WP-5059).
                    self.key_scopes.miss_gen = self.key_scopes.miss_gen.wrapping_add(1);
                }
            }
        }
    }

    /// A reader enumerates the members of `class` (reflection's
    /// `members_of`): it reads the class's bit and every member's, so a
    /// class one of whose by-name members missed (rule M) charges it.
    pub(crate) fn note_members_enumerated(&mut self, class: DeclId) {
        let class = self.ast.first(class);
        if self.key_scopes.member_missed_classes.contains(&class) {
            self.note_extent_miss(None, ExtentChargeEvent::MemberBit);
        }
    }

    /// Records that member `d`'s own declaration extent missed: a member
    /// alias template (read by its alias keys, at any later point), a
    /// member typedef (read by every member that names it, a nested
    /// class's included, whenever that is instantiated) and a member of a
    /// dependent context (read by the instantiations of its class) in
    /// `extent_miss`, which is carried; any other member in the transient
    /// `member_miss` (`KeyScopes::member_miss`).
    fn note_member_miss(&mut self, d: DeclId) {
        let d = self.ast.first(d);
        if matches!(
            self.kind_of(d),
            DeclKind::TypeAliasTemplate | DeclKind::TypeAlias | DeclKind::Typedef
        ) || self.ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
        {
            let _ = self.insert_extent_miss(d);
        } else if self.key_scopes.member_miss.insert(d) {
            // Read by a lookup that finds `d` (rule M): the trait-form memo's
            // generation advances (WP-5059).
            self.key_scopes.miss_gen = self.key_scopes.miss_gen.wrapping_add(1);
        }
    }

    /// A member being instantiated names sibling `x` (the instantiation of
    /// a pattern member its declaration names, spec/ast.md §18.14.11):
    /// when `x`'s own declaration extent missed, the namer reads the miss:
    /// the innermost holder is charged, whatever it is (rule M).
    pub(crate) fn note_sibling_named(&mut self, x: DeclId) {
        if self.member_bit_set(x) {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
    }

    /// Whether member `d`'s own bit is set (rule M): its declaration
    /// extent missed. A using-shadow carries the bit of the
    /// using-declaration that introduced it (the declaration whose
    /// extent read the named member's lookup).
    fn member_bit_set(&self, d: DeclId) -> bool {
        let ks = &self.key_scopes;
        if ks.member_miss.is_empty() && self.templ.extent_miss.is_empty() {
            return false;
        }
        let set = |d: DeclId| {
            let d = self.ast.first(d);
            ks.member_miss.contains(&d) || self.templ.extent_miss.contains(&d)
        };
        set(d) || self.ast.shadow_using(d).is_some_and(set)
    }

    /// A class member search went through the base-specifiers of each
    /// class in `through` (its own scope did not declare the name;
    /// spec/ast.md §18.14.11): the lookup reads each one's base-specifier
    /// choice, whatever it finds. Every lookup into a class ends here
    /// (qualified, member access, unqualified in class scope, the lookups of
    /// a substitution). Class member lookup takes `&self`, so the read is
    /// queued with what it charges now, the innermost holder (the member
    /// extents around a key are charged by rule K when that key closes).
    /// Applied by [`Self::drain_base_choice_reads`].
    pub(crate) fn note_base_choice_reads(&self, through: &[DeclId]) {
        if through.is_empty()
            || self.key_scopes.reads_muted.get() != 0
            || !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
            || !through.iter().any(|&c| self.base_choice_candidate(c))
        {
            return;
        }
        // A read in a template head is its template's whatever holds it
        // now (F12): logged for the pattern's extent to take over.
        for &class in through {
            if self.base_choice_candidate(class) {
                self.log_head_read(class, false);
            }
        }
        let target = self.charge_target();
        let ks = &self.key_scopes;
        if !matches!(
            target.holder,
            ExtentHolder::Key(_) | ExtentHolder::Extent | ExtentHolder::Attempt
        ) {
            return;
        }
        let counted = ks.shadow_alias_replays == 0 && ks.image_builds == 0;
        let owner = self
            .written_key_scope()
            .and_then(|id| ks.scopes.get(id.0 as usize).map(|s| (id, s.serial)));
        let mut q = ks.base_choice_reads.borrow_mut();
        for &class in through {
            if self.base_choice_candidate(class) {
                q.push(BaseChoiceRead { class, member: false, target, counted, owner });
            }
        }
    }

    /// Logs a rule L or M read made in a template head
    /// ([`KeyScopes::head_reads`]).
    fn log_head_read(&self, class: DeclId, member: bool) {
        if !self.templ.heads.is_empty() && self.inst.stack.is_empty() {
            let pos = u32::try_from(self.ast.written_refs.len()).unwrap_or(u32::MAX);
            self.key_scopes.head_reads.borrow_mut().push((pos, class, member));
        }
    }

    /// Forgets the head reads ([`KeyScopes::head_reads`]) once no
    /// template head is open.
    pub(crate) fn clear_head_reads(&mut self) {
        if self.templ.heads.is_empty() {
            self.key_scopes.head_reads.get_mut().clear();
        }
    }

    /// Whether the read `r` is accounted through an edge its row owner
    /// recorded: the owner, still open, holds the delegation to `r.class`'s
    /// `BaseClause` key (WP-4986). Decided by the recorded edge, never by
    /// the owner's kind: a deduction whose rows carry no such edge is not.
    fn base_choice_read_delegated(&self, r: &BaseChoiceRead) -> bool {
        let Some((id, serial)) = r.owner else { return false };
        let Some(s) = self.key_scopes.scopes.get(id.0 as usize).filter(|s| s.serial == serial)
        else {
            return false;
        };
        let Some((template, args)) = self.base_clause_key_identity(r.class) else {
            return false;
        };
        s.has_delegation(SubstDelegation { kind: SubstKind::BaseClause, template, args, extra: 0 })
    }

    /// Whether class `c` can have a base-specifier choice that a
    /// substitution made: an instantiation (not one in a dependent
    /// context). A declared class's bases are its own declaration, read
    /// through its extent bit.
    fn base_choice_candidate(&self, c: DeclId) -> bool {
        let ast = &self.ast;
        !ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX)
            && (ast.spec_info(c).is_some_and(|(_, i)| i.kind != SpecKind::ExplicitSpecialization)
                || ast.instantiated_from(c).is_some_and(|p| p != c))
    }

    /// Applies the queued base-choice reads ([`Self::note_base_choice_reads`])
    /// whose class's choice missed ([`Self::base_choice_missed`]): each
    /// charges its holder. Called before any key scope, extent, attempt or
    /// member-extent mark is popped, so every target is still open at the
    /// same place; a stale entry (a pop that did not drain) is dropped.
    pub(crate) fn drain_base_choice_reads(&mut self) {
        if self.key_scopes.base_choice_reads.get_mut().is_empty() {
            return;
        }
        let mut reads = std::mem::take(self.key_scopes.base_choice_reads.get_mut());
        let mut last: Option<(DeclId, u32)> = None;
        for r in reads.drain(..) {
            // One class read again under the same holder charges once.
            if last == Some((r.class, r.target.serial)) {
                continue;
            }
            last = Some((r.class, r.target.serial));
            if r.member || self.base_choice_missed(r.class) {
                self.apply_base_choice_read(r);
            }
        }
        let q = self.key_scopes.base_choice_reads.get_mut();
        if q.is_empty() {
            *q = reads;
        }
    }

    fn apply_base_choice_read(&mut self, r: BaseChoiceRead) {
        let ks = &self.key_scopes;
        let fresh = match r.target.holder {
            ExtentHolder::Key(id) => {
                ks.scopes.get(id.0 as usize).is_some_and(|s| s.serial == r.target.serial)
            }
            ExtentHolder::Extent => {
                ks.extents.get(r.target.index).is_some_and(|e| e.serial == r.target.serial)
            }
            ExtentHolder::Attempt => ks
                .deduced_default_attempts
                .get(r.target.index)
                .is_some_and(|a| a.serial == r.target.serial),
            _ => true,
        };
        debug_assert!(fresh, "a base-choice read outlived its holder");
        if !fresh {
            return;
        }
        if r.member {
            self.apply_extent_charge(r.target, r.counted, None, ExtentChargeEvent::MemberBit);
            return;
        }
        if self.base_choice_read_delegated(&r) {
            return;
        }
        self.apply_extent_charge(r.target, r.counted, None, ExtentChargeEvent::ExtentSummary);
    }

    /// Rule M (spec/ast.md §18.14.11): a class member lookup found the
    /// declarations `decls` (and, parallel, what it actually found: a
    /// using-declaration's shadow). A member whose own declaration extent
    /// missed charges the innermost holder, whatever the state of its
    /// class (complete, being defined). Queued as the base-choice reads
    /// are.
    /// Runs `f`, a lookup whose answer only decides whether a diagnostic
    /// is emitted, without recording its base-choice and member-bit reads:
    /// a world where the answer differs is diagnosed, so a clean unit's
    /// accounts do not depend on it.
    pub(crate) fn with_reads_muted<R>(&self, f: impl FnOnce() -> R) -> R {
        let c = &self.key_scopes.reads_muted;
        c.set(c.get() + 1);
        let r = f();
        c.set(c.get() - 1);
        r
    }

    pub(crate) fn note_member_bits_read(&self, decls: &[DeclId], found: &[DeclId]) {
        let ks = &self.key_scopes;
        if (ks.member_miss.is_empty() && self.templ.extent_miss.is_empty())
            || ks.reads_muted.get() != 0
            || !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
        {
            return;
        }
        let missed = |d: DeclId| self.member_bit_set(d);
        let Some(&hit) =
            decls.iter().chain(found).find(|&&d| self.member_bit_reader(d) && missed(d))
        else {
            return;
        };
        let hit = self.ast.first(hit);
        self.log_head_read(hit, true);
        let target = self.charge_target();
        if !matches!(
            target.holder,
            ExtentHolder::Key(_) | ExtentHolder::Extent | ExtentHolder::Attempt
        ) {
            return;
        }
        let counted = ks.shadow_alias_replays == 0 && ks.image_builds == 0;
        ks.base_choice_reads.borrow_mut().push(BaseChoiceRead {
            class: hit,
            member: true,
            target,
            counted,
            owner: None,
        });
    }

    /// Whether `d` is a member whose own bit a lookup that finds it reads
    /// (rule M): a member of a class (a template's pattern members are
    /// read through the pattern bit, rule P).
    fn member_bit_reader(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).ctx().is_some_and(|ctx| {
            matches!(self.kind_of(ctx), DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization)
        })
    }

    /// Whether `class`'s dependent base-specifier choice is not fully keyed
    /// ([`Self::note_base_choice_reads`]). Its committed `BaseClause` key
    /// answers when there is one: missed iff it has an unaccounted miss.
    /// Without a key, missed iff its pattern (or a pattern it was
    /// instantiated from) has an impure base-clause
    /// ([`Self::pattern_has_non_pure_base`]; an incomplete one counts as
    /// impure). The purity walk uses its own cache, so that asking here
    /// never changes what the key delegations compute. Memoized per
    /// complete class. Bookkeeping: a trait evaluation it runs inside does
    /// not read these classes (the read-set audit is quiet).
    fn base_choice_missed(&mut self, class: DeclId) -> bool {
        let _quiet = kiln_ast::ast::audit_quiet();
        let first = self.ast.first(class);
        let partials = self.ast.templates.partial_count();
        if self.key_scopes.base_choice_partials != partials {
            self.key_scopes.base_choice_memo.clear();
            self.key_scopes.base_choice_partials = partials;
        }
        self.sync_cert_memo();
        if let Some(&m) = self.key_scopes.base_choice_memo.get(&first) {
            return m;
        }
        let ast = &self.ast;
        let key = self.base_clause_key_identity(class).and_then(|(template, args)| {
            ast.written_refs.subst_key_of(SubstKind::BaseClause, template, args, 0)
        });
        let (missed, settled) = match key {
            Some(key) => {
                let (certified, settled) = self.key_certified_settled(key);
                (!certified, settled)
            }
            None => (self.base_choice_pattern_impure(class, partials), true),
        };
        let ast = &self.ast;
        let complete = ast
            .definition(class)
            .and_then(|d| ast.decls.record(d))
            .is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE));
        if complete && settled {
            let _ = self.key_scopes.base_choice_memo.insert(first, missed);
        }
        missed
    }

    /// Clears the certification memos when a committed key's account or
    /// attempt edges changed since they were taken.
    fn sync_cert_memo(&mut self) {
        let epoch = self.ast.written_refs.subst_account_epoch();
        let ks = &mut self.key_scopes;
        if ks.cert_epoch != epoch {
            ks.cert_epoch = epoch;
            ks.cert_memo.clear();
            ks.base_choice_memo.clear();
        }
    }

    /// The consumer's verdict on committed key `id` (spec/ast.md §18.14.11
    /// "Certified"): its own account is zero, every delegation it records
    /// is certified (with no committed target, only a trivial one), and
    /// every key attempted at its own selection place is certified.
    /// Memoized per key while accounts do not change.
    pub(crate) fn key_certified(&mut self, id: SubstKeyId) -> bool {
        self.key_certified_settled(id).0
    }

    /// [`Self::key_certified`], and whether the verdict is final: a
    /// delegation whose target is not committed yet, or a cycle still being
    /// decided, leaves it open (and unmemoized).
    fn key_certified_settled(&mut self, id: SubstKeyId) -> (bool, bool) {
        self.sync_cert_memo();
        let mut stack = Vec::new();
        let (ok, settled) = self.key_certified_walk(id, &mut stack);
        (ok, settled)
    }

    fn key_certified_walk(&mut self, id: SubstKeyId, stack: &mut Vec<SubstKeyId>) -> (bool, bool) {
        if let Some(&m) = self.key_scopes.cert_memo.get(&id) {
            return (m, true);
        }
        if stack.contains(&id) {
            // Coinductive: a cycle adds no uncertainty of its own.
            return (true, false);
        }
        if stack.len() >= 64 {
            return (false, false);
        }
        let refs = &self.ast.written_refs;
        if refs.subst_key(id).unaccounted() != Some(0) {
            let _ = self.key_scopes.cert_memo.insert(id, false);
            return (false, true);
        }
        let mut next: Vec<SubstKeyId> = Vec::new();
        let mut settled = true;
        for &d in refs.subst_delegations(id) {
            match refs.subst_delegation_key(d) {
                Some(t) => next.push(t),
                None => {
                    if !self.delegation_trivial(d) {
                        // The target may still commit: not final.
                        return (false, false);
                    }
                }
            }
        }
        next.extend(
            refs.subst_attempts_at(SelectionPlace::Subst(id)).iter().copied().filter(|&t| t != id),
        );
        stack.push(id);
        let mut ok = true;
        for t in next {
            let (c, s) = self.key_certified_walk(t, stack);
            if !c {
                // Final only when the child's own failure is.
                ok = false;
                settled = s;
                break;
            }
            settled &= s;
        }
        stack.pop();
        // A certified answer is open only through a cycle; at the walk's
        // root every cycle has closed.
        let settled = settled || ok && stack.is_empty();
        if settled {
            let _ = self.key_scopes.cert_memo.insert(id, ok);
        }
        (ok, settled)
    }

    /// [`Self::base_choice_missed`] with no committed key: whether `class`'s
    /// pattern, or a pattern it was instantiated from, has an impure
    /// base-clause (an incomplete one counts as impure), over the private
    /// `base_choice_purity` cache.
    fn base_choice_pattern_impure(&mut self, class: DeclId, partials: usize) -> bool {
        let ast = &self.ast;
        let mut cache = std::mem::take(&mut self.key_scopes.base_choice_purity);
        cache.sync(partials);
        let mut walk = PurityWalk::default();
        let mut impure = false;
        let mut cur = class;
        for _ in 0..32 {
            if let Some(pat_def) = ast.definition(cur)
                && ast.decls.get(pat_def).has(DeclFlags::DEPENDENT_CTX)
            {
                walk.tainted = false;
                if self.pattern_has_non_pure_base(pat_def, &mut cache, &mut walk) || walk.tainted {
                    impure = true;
                    break;
                }
            }
            let Some(pattern) = ast.instantiated_from(cur).filter(|&p| p != cur) else {
                break;
            };
            cur = pattern;
        }
        self.key_scopes.base_choice_purity = cache;
        impure
    }

    /// Opens the per-member extent of a member-declaration of a class in a
    /// dependent context (a class template's definition, spec/ast.md
    /// §18.14.11): what it reads non-dependently is read at the template's
    /// definition, in no instantiation. A miss puts each member it declares
    /// in `extent_miss`, inherited by that member's instantiation in every
    /// instantiation of the class ([`Self::begin_inst_member_extent`]),
    /// and, observed, the class's pattern. Every call is paired with
    /// [`Self::act_on_finish_member_declaration`].
    pub fn act_on_start_member_declaration(&mut self) {
        let c = self.ctx;
        let open = matches!(self.kind_of(c), DeclKind::CXXRecord)
            && self.ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX)
            && self.key_scopes.extents.last().is_some_and(|e| e.entity == self.ast.first(c))
            && self.extent_events_possible();
        let entry = open.then(|| {
            let last = self.ast.decls.member_list(c).and_then(|m| m.last);
            let names = self.ast.written_refs.len();
            let me = self.begin_member_extent(c, true);
            self.key_scopes.member_extent_marks.push(self.key_scopes.extents.len() as u32);
            PatternMemberExtent { me, class: c, last, names }
        });
        self.key_scopes.pattern_member_extents.push(entry);
    }

    /// Ends [`Self::act_on_start_member_declaration`]'s extent.
    pub fn act_on_finish_member_declaration(&mut self) {
        let Some(Some(PatternMemberExtent { me, class: c, last, names })) =
            self.key_scopes.pattern_member_extents.pop()
        else {
            return;
        };
        self.drain_base_choice_reads();
        // A member of a dependent context the declaration names (a
        // sibling, or a member of an enclosing class template) whose own
        // declaration missed is read by it: its type or value is fixed by
        // the template's definition, so no instantiation substitutes it.
        // A class is read only through its completion (X3).
        if self.key_scopes.extents.last().is_some_and(|e| !e.missed) {
            let reads_miss = self.ast.written_refs.iter_from(names).any(|(_, r)| {
                r.entity.is_some_and(|d| {
                    let d = self.ast.first(d);
                    self.templ.extent_miss.contains(&d)
                        && self.ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
                        && !matches!(self.kind_of(d), DeclKind::CXXRecord | DeclKind::ClassTemplate)
                })
            });
            if reads_miss {
                self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
            }
        }
        let _ = self.key_scopes.member_extent_marks.pop();
        if self.end_member_extent_as(me, None) {
            // Rare (a miss): the members it declared follow `last`.
            let declared: Vec<DeclId> = match last {
                Some(l) => self.ast.decls.members(c).skip_while(|&d| d != l).skip(1).collect(),
                None => self.ast.decls.members(c).collect(),
            };
            for d in declared {
                self.note_member_miss(d);
            }
        }
    }

    /// A class instantiated from pattern definition `def` inherits the
    /// misses of the pattern's own declaration extent (spec/ast.md
    /// §18.14.11): the reads its definition made non-dependently are
    /// read by every instantiation. Called under the instantiation's
    /// extent.
    pub(crate) fn note_pattern_extent_miss(&mut self, def: DeclId) {
        if self.extent_events_recorded() && self.templ.extent_miss.contains(&self.ast.first(def)) {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
    }

    /// Ends the extent [`Self::act_on_start_late_member_parts`] or
    /// [`Self::act_on_start_late_member_body`] opened.
    pub fn act_on_finish_late_member_parts(&mut self, r: DeclId) {
        if let Some(me) = self.key_scopes.late_part_extents.pop() {
            self.end_class_extent(me, r);
        }
    }

    /// Opens the body extent of the parsed definition of function `f`
    /// when `f` is `constexpr` or `consteval` (spec/ast.md §18.14.11): a
    /// constant evaluation that calls `f` reads its body, which is no
    /// declaration of a class and stays outside every class extent, so
    /// what the body reads (a specialization whose extent missed, an
    /// unproved exception specification) is recorded on the function, in
    /// `TemplState::body_miss`, and charged by every evaluation that calls
    /// it ([`Self::body_closure`]). A templated function's body
    /// records what its definition reads non-dependently, for every
    /// specialization; a specialization's instantiated body records what it
    /// reads. Only reads are recorded: an evaluation in the body charges the
    /// holder below ([`Self::with_body_extents_hidden`]). The miss is also
    /// observed by the holder below (a class extent re-opened for a
    /// placeholder member's body, an enclosing body). Paired with
    /// [`Self::act_on_finish_body_extent`].
    pub fn act_on_start_body_extent(&mut self, f: DeclId) {
        let me = (self.extent_events_possible()
            && self
                .ast
                .decls
                .function(f)
                .is_some_and(|x| x.spec.constexpr_kind() != ConstexprKind::None))
        .then(|| {
            let me = self.begin_member_extent(f, true);
            if me.active
                && let Some(ext) = self.key_scopes.extents.last_mut()
            {
                ext.body = true;
            }
            me
        });
        self.key_scopes.body_extents.push(me);
    }

    /// Runs `walk`, the default-deny account of a constant evaluation's root
    /// (spec/ast.md §18.14.11), with the body extents of `constexpr`
    /// functions out of the way: a body extent records only what the body
    /// reads (a specialization whose extent missed, an exception
    /// specification), never what an evaluation in the body (a speculative
    /// fold, a local constant) cannot prove, which every key that evaluates
    /// the function proves again through its body closure. The walk
    /// charges the holder below the body extents, as before they existed
    /// (none for a body parsed outside every extent, so no callee closure
    /// is walked while such a body is parsed).
    pub(crate) fn with_body_extents_hidden(&mut self, walk: impl FnOnce(&mut Self)) {
        let exts = &self.key_scopes.extents;
        if !exts.last().is_some_and(|e| e.body) || self.extent_holder() != ExtentHolder::Extent {
            walk(self);
            return;
        }
        let keep = exts.iter().rposition(|e| !e.body).map_or(0, |i| i + 1);
        let hidden = self.key_scopes.extents.split_off(keep);
        walk(self);
        self.key_scopes.extents.extend(hidden);
    }

    /// Ends the extent [`Self::act_on_start_body_extent`] opened: a miss
    /// puts `f` in `TemplState::body_miss`.
    pub fn act_on_finish_body_extent(&mut self, f: DeclId) {
        if let Some(Some(me)) = self.key_scopes.body_extents.pop()
            && self.end_member_extent_as(me, None)
        {
            let _ = self.templ.body_miss.insert(self.ast.first(f));
        }
    }

    /// The number of entity extents open at the end of the unit: zero
    /// unless an exit of an extent's region was missed (verified under
    /// `KILN_VERIFY_WRITTEN_REFS`).
    pub(crate) fn open_extent_count(&self) -> usize {
        self.key_scopes.extents.len()
            + self.key_scopes.late_part_extents.len()
            + self.key_scopes.body_extents.len()
            + self.key_scopes.pattern_member_extents.len()
    }

    /// Whether substitution keys are recorded at all (an extent can open).
    fn extent_events_possible(&self) -> bool {
        self.records_written_refs() && self.ast.written_refs.subst_keys_on()
    }

    /// The class a subobject of type `ty` (canonical) is or is an array
    /// of, as a first declaration; `None` for a non-class (a reference or
    /// pointer member is no subobject of its referent).
    fn subobject_class(&self, mut ty: QualType) -> Option<DeclId> {
        let ast = &self.ast;
        while let Some(e) = ast.types.element(ty) {
            ty = ast.types.canonical(e);
        }
        ast.types.as_record(ty).map(|r| ast.first(r))
    }

    /// The memoized M2 walk of class `first` reached at `depth` below the
    /// trait operand (spec/ast.md §18.14.11, WP-5033 r3 F5). The answer is
    /// a function of the class alone: missed iff a class of its subobject
    /// closure is in `extent_miss` or its subobject height exceeds
    /// [`OPERAND_WALK_CAP`] (a class reached deeper than the cap proves the
    /// operand's height does). Only answers that read no open extent and no
    /// unwalkable subobject are memoized; the subobject graph of complete
    /// classes is acyclic, so the recursion ends, and it is at most
    /// `OPERAND_WALK_CAP + 1` deep.
    fn operand_walk(&mut self, first: DeclId, depth: u32) -> WalkStep {
        match self.key_scopes.operand_walks.get(&first) {
            Some(OperandWalk::Missed) => {
                return WalkStep { missed: true, cacheable: true, height: 0 };
            }
            Some(&OperandWalk::Clean(h)) => {
                return WalkStep { missed: false, cacheable: true, height: u32::from(h) };
            }
            None => {}
        }
        if depth > OPERAND_WALK_CAP {
            // The operand's height is past the cap: unproved, as for
            // `type_has_fixed_layout` (r2 F1). This class's own answer is
            // not known here.
            return WalkStep { missed: true, cacheable: false, height: 0 };
        }
        if self.key_scopes.extents.iter().any(|e| e.entity == first) {
            // Being declared or completed under an open extent of its own,
            // which takes its misses: missed iff that extent (or a member's
            // extent open inside it) already missed (WP-5055 addendum A4; a
            // read before the miss cannot depend on it), or, for a re-opened
            // class extent (A2, F6), iff an earlier extent of the class
            // missed (r4 F9). Not memoized: the extent may still miss.
            let missed = self.key_scopes.extents.iter().any(|e| e.entity == first && e.missed)
                || self.templ.extent_miss.contains(&first);
            return WalkStep { missed, cacheable: false, height: 0 };
        }
        if self.templ.extent_miss.contains(&first) {
            let _ = self.key_scopes.operand_walks.insert(first, OperandWalk::Missed);
            return WalkStep { missed: true, cacheable: true, height: 0 };
        }
        let ast = &self.ast;
        let Some(def) = ast.definition(first) else {
            // An incomplete or otherwise unwalkable subobject: unproved.
            return WalkStep { missed: true, cacheable: false, height: 0 };
        };
        if ast.decls.get(def).has(DeclFlags::DEPENDENT_CTX)
            || ast.decls.get(def).has(DeclFlags::INVALID)
            || ast.decls.get(first).has(DeclFlags::INVALID)
        {
            // A pattern class, or an invalid class whose subobjects may
            // have been dropped: unproved.
            return WalkStep { missed: true, cacheable: false, height: 0 };
        }
        if !ast.decls.record(def).is_some_and(|x| x.defn.contains(DefinitionBits::COMPLETE)) {
            // A definition still being completed with no open extent of
            // its own (WP-5055 §3.3): what it reads so far is accounted
            // nowhere. Unproved, and not memoized (it completes later).
            return WalkStep { missed: true, cacheable: false, height: 0 };
        }
        let mut subs: Vec<QualType> =
            ast.decls.bases(def, &ast.lists).map(|b| ast.types.canonical(b.ty)).collect();
        for m in ast.members(def) {
            if self.kind_of(m) == DeclKind::Field {
                match ast.decls.get(m).ty() {
                    Some(fty) => subs.push(ast.types.canonical(fty)),
                    None => return WalkStep { missed: true, cacheable: false, height: 0 },
                }
            }
        }
        let mut height = 0u32;
        let mut cacheable = true;
        for sub in subs {
            if self.ast.types.flags(sub.ty()).intersects(TypeFlags::DEPENDENT) {
                return WalkStep { missed: true, cacheable: false, height: 0 };
            }
            let Some(c) = self.subobject_class(sub) else { continue };
            let w = self.operand_walk(c, depth + 1);
            if w.missed {
                if w.cacheable {
                    // A permanent miss of a subobject is one of the class.
                    let _ = self.key_scopes.operand_walks.insert(first, OperandWalk::Missed);
                }
                return WalkStep { missed: true, cacheable: w.cacheable, height: 0 };
            }
            cacheable &= w.cacheable;
            height = height.max(w.height + 1);
        }
        if height > OPERAND_WALK_CAP {
            let _ = self.key_scopes.operand_walks.insert(first, OperandWalk::Missed);
            return WalkStep { missed: true, cacheable: true, height: 0 };
        }
        if cacheable {
            let h = u8::try_from(height).unwrap_or(u8::MAX);
            let _ = self.key_scopes.operand_walks.insert(first, OperandWalk::Clean(h));
        }
        WalkStep { missed: false, cacheable, height }
    }

    /// Begins a lazy member extent (spec/ast.md §18.14.11, WP-5033 M3)
    /// for `entity` (a placeholder until the member is formed; see
    /// [`Self::set_extent_entity`]). Inside it every exception-specification
    /// read is observed: the extent records what the member's fact read.
    /// `observed`: the holder below reads the fact now.
    pub(crate) fn begin_member_extent(&mut self, entity: DeclId, observed: bool) -> MemberExtent {
        let active = self.begin_extent(entity);
        let saved_unobservable =
            if active { std::mem::take(&mut self.key_scopes.unobservable_exc_depth) } else { 0 };
        MemberExtent { active, saved_unobservable, observed: observed && saved_unobservable == 0 }
    }

    /// Ends a lazy member extent: a miss records `entity` (or the extent's
    /// entity) in the set of `fact` and, when observed, charges the holder
    /// below.
    pub(crate) fn end_member_extent(
        &mut self,
        me: MemberExtent,
        entity: Option<DeclId>,
        fact: MemberFact,
    ) {
        let _ = self.end_member_extent_as(me, Some((entity, fact)));
    }

    /// [`Self::end_member_extent`]; with `record` `None`, the miss is only
    /// observed (charged to the holder below), not recorded in a set.
    /// Returns whether the extent missed.
    fn end_member_extent_as(
        &mut self,
        me: MemberExtent,
        record: Option<(Option<DeclId>, MemberFact)>,
    ) -> bool {
        if !me.active {
            return false;
        }
        self.drain_base_choice_reads();
        self.resolve_extent_pending();
        self.key_scopes.unobservable_exc_depth = me.saved_unobservable;
        let mut missed = false;
        if let Some(e) = self.key_scopes.extents.pop()
            && e.missed
        {
            missed = true;
            if let Some((entity, fact)) = record {
                let target = entity.map_or(e.entity, |d| self.ast.first(d));
                let _ = match fact {
                    MemberFact::Declaration => self.insert_extent_miss(target),
                    MemberFact::ExceptionSpec => self.insert_exc_spec_miss(target),
                };
            }
            if me.observed {
                self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
            }
        }
        self.maybe_clear_trait_holders();
        #[cfg(debug_assertions)]
        self.sync_read_audit();
        missed
    }

    /// M4 (spec/ast.md §18.14.11, WP-5033): the operation a T2 trait built
    /// (`e`, an unevaluated operand of its SFINAE frame) reads the default
    /// arguments and default member initializers it uses, the lazily formed
    /// members it names and, for a `nothrow` trait, the exception
    /// specifications `can_throw` reads.
    pub(crate) fn trait_operation_walk(&mut self, e: ExprId, nothrow: bool) {
        if !self.extent_events_recorded() {
            return;
        }
        let mut stack = vec![e];
        let mut steps = 0usize;
        while let Some(x) = stack.pop() {
            steps += 1;
            if steps > 4096 {
                // Too large to walk: fail closed.
                self.note_extent_miss(None, ExtentChargeEvent::NodeKind);
                return;
            }
            let ex = &self.ast.exprs;
            let mut named: [Option<DeclId>; 2] = [None, None];
            match ex.get(x).kind() {
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::TypeTraitExpr
                | ExprKind::ArrayTypeTraitExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::CXXTypeidExpr
                | ExprKind::RequiresExpr => continue,
                ExprKind::CXXDefaultArgExpr => {
                    let param = ex.default_arg_param(x);
                    let def = self.ast.default_arg_expr(x);
                    self.reach_part(OnDemandPart::DefaultArg, param);
                    if nothrow && let Some(def) = def {
                        stack.push(def);
                    }
                    continue;
                }
                ExprKind::CXXDefaultInitExpr => {
                    let field = ex.default_init_field(x);
                    let init = self.ast.default_init_expr(x);
                    self.reach_part(OnDemandPart::DefaultMemberInit, field);
                    if nothrow && let Some(init) = init {
                        stack.push(init);
                    }
                    continue;
                }
                ExprKind::CallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::UserDefinedLiteral => named[0] = self.callee_decl(x),
                ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                    named[0] = Some(ex.constructor(x));
                }
                ExprKind::CXXBindTemporaryExpr => {
                    // G10 (WP-5055 addendum §3): the temporary's class,
                    // whose destructor is looked up, is read.
                    self.note_type_read(ex.get(x).ty());
                    named[0] = self
                        .ast
                        .types
                        .as_record(ex.get(x).ty())
                        .and_then(|r| self.ast.definition(r))
                        .and_then(|r| self.ast.destructor(r));
                }
                ExprKind::CXXNewExpr => {
                    named[0] = ex.new_extra(x).operator_new;
                    named[1] = ex.new_extra(x).operator_delete;
                }
                ExprKind::CXXDeleteExpr => {
                    named[0] = ex.operator_delete(x);
                    let t = &self.ast.types;
                    let mut dt = t.pointee(ex.get(ex.delete_operand(x)).ty());
                    while let Some(el) = dt.and_then(|d| t.element(d)) {
                        dt = Some(el);
                    }
                    if let Some(d) = dt {
                        // G10: the deleted object's class is read.
                        self.note_type_read(d);
                    }
                    named[1] = dt
                        .and_then(|d| t.as_record(d))
                        .and_then(|r| self.ast.definition(r))
                        .and_then(|r| self.ast.destructor(r));
                }
                _ => {}
            }
            for f in named.into_iter().flatten() {
                if !self.kind_of(f).is_function() {
                    continue;
                }
                self.probe_member_extent(f);
                if nothrow {
                    self.reach_part(OnDemandPart::ExceptionSpec, f);
                }
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
    }

    /// Whether the specialization a deduction of `ft` formed or found
    /// (`r`; a rejected one by its failure's arguments) has an entity extent
    /// summary bit set ([`Self::end_extent`]).
    pub(crate) fn deduced_signature_missed(
        &self,
        ft: DeclId,
        r: &Result<DeclId, Box<crate::templ::deduce_call::DeductionFailure>>,
    ) -> bool {
        if self.templ.extent_miss.is_empty() {
            return false;
        }
        let spec = match r {
            Ok(spec) => Some(*spec),
            Err(f) => f.args.and_then(|args| {
                self.ast
                    .templates
                    .find_spec(self.ast.first(ft), self.ast.types.canonical_args(args))
            }),
        };
        spec.is_some_and(|spec| self.templ.extent_miss.contains(&self.ast.first(spec)))
    }

    /// Function deduction keeps an accepted default's rows under the
    /// template until it forms the specialization (spec/ast.md §18.9.3).
    /// Project the missing value evidence to its caller before rekeying.
    pub(crate) fn note_accepted_default_miss(&mut self, template: DeclId, mark: u32) {
        let Some(owner) = self.written_key_scope() else { return };
        let index = owner.0 as usize;
        if !accounts_for_dependent_values(self.key_scopes.scopes[index].kind)
            || self.key_scopes.scopes[index].has_miss()
        {
            return;
        }
        let mut cache = std::mem::take(&mut self.key_scopes.purity_cache);
        cache.sync(self.ast.templates.partial_count());
        let mut delegs = Vec::new();
        let missed = self.ast.written_refs.specs_raw_since(mark as usize).iter().any(|row| {
            row.flags & SPEC_DEAD == 0
                && self.ast.first(row.spec) == template
                && row.entity.is_some_and(|d| {
                    self.binding_needs_miss_or_base_delegations(
                        d,
                        row.naming_class,
                        &mut cache,
                        &mut delegs,
                    )
                })
        });
        self.key_scopes.purity_cache = cache;
        if missed {
            self.key_scopes.scopes[index].misses = 1;
        } else {
            let scope = &mut self.key_scopes.scopes[index];
            for d in delegs {
                scope.push_delegation(d);
            }
        }
    }

    /// Whether [`Self::reach_part`] can charge at all: keys on, recording,
    /// and a key scope, extent or deduction attempt open. Call sites test it
    /// before computing whether a part is reached (keys-off hygiene).
    pub(crate) fn reach_part_active(&self) -> bool {
        self.ast.written_refs.subst_keys_on()
            && self.records_written_refs()
            && !(self.key_scopes.scopes.is_empty()
                && self.key_scopes.extents.is_empty()
                && self.key_scopes.deduced_default_attempts.is_empty())
    }

    /// Reaches an on-demand part `kind` of `entity` (H4, X2, §18.14.11,
    /// WP-5026): charges the innermost open holder unless a closed static
    /// proof covers the part or a committed key of the part is delegated to.
    pub(crate) fn reach_part(&mut self, kind: OnDemandPart, entity: DeclId) {
        if (kind == OnDemandPart::ExceptionSpec && self.key_scopes.unobservable_exc_depth != 0)
            || !self.reach_part_active()
        {
            return;
        }
        let holder = self.extent_holder();
        if matches!(holder, ExtentHolder::Blocked | ExtentHolder::Repeat | ExtentHolder::None)
            || self.is_no_value_suppressed(holder)
        {
            return;
        }
        if self.part_proved_for_holder(kind, entity, holder) {
            return;
        }
        let ev = match kind {
            OnDemandPart::Body => ExtentChargeEvent::FunctionBody,
            OnDemandPart::ReturnTypeDeduction | OnDemandPart::VarTypeDeduction => {
                ExtentChargeEvent::DeducedType
            }
            OnDemandPart::Initializer | OnDemandPart::Enum => ExtentChargeEvent::VarInit,
            OnDemandPart::DefaultArg
            | OnDemandPart::DefaultMemberInit
            | OnDemandPart::ExceptionSpec => ExtentChargeEvent::MemberPart,
            OnDemandPart::Annotation => ExtentChargeEvent::NodeKind,
        };
        self.note_extent_miss(None, ev);
    }

    fn record_delegation_on_holder(&mut self, holder: ExtentHolder, d: SubstDelegation) -> bool {
        match holder {
            ExtentHolder::Key(id) => {
                self.key_scope_delegate_to(id, d.kind, d.template, d.args, d.extra);
                true
            }
            ExtentHolder::Attempt => {
                if let Some(attempt) = self.key_scopes.deduced_default_attempts.last_mut() {
                    if !attempt.delegations.contains(&d) {
                        attempt.delegations.push(d);
                    }
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn part_proved_for_holder(
        &mut self,
        kind: OnDemandPart,
        entity: DeclId,
        holder: ExtentHolder,
    ) -> bool {
        match kind {
            OnDemandPart::Body | OnDemandPart::ReturnTypeDeduction => {
                if self.function_body_is_proved(entity) {
                    return true;
                }
                if let Some(d) = self.collect_constexpr_body_delegation(entity)
                    && self.record_delegation_on_holder(holder, d)
                {
                    return true;
                }
                false
            }
            OnDemandPart::Initializer | OnDemandPart::VarTypeDeduction => {
                if self.var_partial_selection_charges(entity, holder) {
                    return false;
                }
                if !self.has_dependent_initializer(entity) {
                    return true;
                }
                if let Some((_, info)) = self.ast.spec_info(entity)
                    && self.kind_of(entity) == DeclKind::Var
                    && !self.dependent_object_init_unproved(entity, 0)
                    && info.kind != SpecKind::ExplicitSpecialization
                    && info.from_args.is_none()
                    && self.ast.templates.partials_of(self.ast.first(info.template)).is_empty()
                {
                    let key_args = match holder {
                        ExtentHolder::Key(id) => Some(self.key_scopes.scopes[id.0 as usize].args),
                        ExtentHolder::Extent => self.extent_own_canonical_args(),
                        _ => None,
                    };
                    let pattern = self.var_pattern_def(entity).unwrap_or(info.from);
                    if let Some(key_args) = key_args
                        && let Some((source, concrete)) = self
                            .written_var_initializer(pattern)
                            .zip(self.written_var_initializer(entity))
                        && self.initializer_is_pure_own_expr(
                            info.template,
                            key_args,
                            source,
                            concrete,
                        )
                    {
                        return true;
                    }
                    if self.trait_form_initializer(entity).is_none() {
                        // The proof by the holder's own arguments failed; a
                        // holder with other arguments may prove the part
                        // (WP-5059 r3). A trait-form initializer is never
                        // pure: no holder proves it this way.
                        self.key_scopes.trait_init_ctx =
                            self.key_scopes.trait_init_ctx.wrapping_add(1);
                    }
                }
                if let Some(d) = self.collect_var_init_delegation(entity)
                    && self.record_delegation_on_holder(holder, d)
                {
                    return true;
                }
                if let Some(d) = self.var_concept_delegation(entity)
                    && self.record_delegation_on_holder(holder, d)
                {
                    return true;
                }
                kind == OnDemandPart::Initializer && self.reevaluate_trait_initializer(entity)
            }
            OnDemandPart::DefaultArg => self.default_arg_is_proved(entity),
            OnDemandPart::DefaultMemberInit => self.field_nsdmi_is_proved(entity),
            OnDemandPart::ExceptionSpec => self.exception_spec_is_proved(entity),
            OnDemandPart::Enum => self.enum_part_is_proved(entity),
            OnDemandPart::Annotation => {
                self.ast.instantiated_from(entity).is_none() && self.ast.spec_info(entity).is_none()
            }
        }
    }

    /// X2 / H5 for a variable template specialization whose initializer is
    /// a T1 / T2 trait of the template's own type parameters (spec/ast.md
    /// §18.14.11, WP-5059), when its reader cannot delegate to the
    /// variable's `VarInit` key (an entity extent records no delegation):
    /// the value is the trait's answer on the specialization's arguments,
    /// so the reader evaluates the trait again under its own holder, which
    /// receives every charge of that evaluation's read set (WP-5055) as if
    /// the trait were written in the reader. True when the evaluation gives
    /// the variable's value; false (the read charges) otherwise: it fails,
    /// gives another answer, or its outermost evaluation is exhausted.
    ///
    /// The bound (WP-5059 r2, r3). The reads of trait-form variables an
    /// outermost evaluation makes, directly or through nested ones, form
    /// its read graph: a read is a [`TraitInitRead`] under a holder
    /// instance, and its edges are the reads its own evaluation makes. The
    /// outermost one is exhausted when its graph has a cycle (a variable
    /// read inside its own evaluation), a read [`TRAIT_INIT_REEVAL_CAP`]
    /// deep, or more than [`TRAIT_INIT_BUDGET`] reads besides its own: it
    /// stops evaluating (every later nested read charges at once) and its
    /// own read charges. The three are properties of the graph, which is a
    /// function of the program and the miss sets, not of the order the
    /// reads are made in or of what the memo holds: each read is either
    /// evaluated, adding its own edges, or reused from the memo, adding the
    /// height and the reads the memoized evaluation recorded; so the same
    /// outermost read is exhausted in every build, order, PCH or module
    /// consumer.
    ///
    /// The memo lives while a holder is open (one holder nest, which a PCH
    /// or module boundary never splits) and holds one generation of the
    /// miss sets; an evaluation during which they changed is not memoized.
    /// A complete evaluation is memoized for its holder instance, and is
    /// reused as round 2 argued: the same trait on the same operands, the
    /// same miss sets and open extents, so the same reads, charges, links
    /// and delegations, which the same holder already has; only its
    /// selection attempts are replayed. An evaluation that read through its
    /// context (an open extent, a class being defined or completed, its
    /// holder's own arguments, or another holder instance) is reused only
    /// in its own outermost evaluation. One that read through none and
    /// charged its reader is also memoized for any holder with the same
    /// [`TraitInitRead`]: under it the evaluation decides every read the
    /// same way and charges that holder too, so a reuse charges it (as the
    /// event that first charged it), records the delegations and replays
    /// the attempts it gave. What else the evaluation would add to that
    /// holder cannot make its account complete: a charged holder stays
    /// unaccounted. An evaluation cut by an exhaustion is memoized, for any
    /// holder, only as a lower bound of its graph, which may prove a later
    /// outermost one exhausted and is otherwise evaluated again.
    fn reevaluate_trait_initializer(&mut self, var: DeclId) -> bool {
        let Some(init) = self.trait_form_initializer(var) else {
            return false;
        };
        let first = self.ast.first(var);
        let outermost = self.key_scopes.trait_init_frames.is_empty();
        if outermost {
            let outer = &mut self.key_scopes.trait_init_outer;
            outer.serial = outer.serial.wrapping_add(1);
            outer.exhausted = false;
        } else if self.key_scopes.trait_init_outer.exhausted {
            return false;
        }
        if !outermost {
            return self.read_trait_initializer(first, &init);
        }
        let collecting = self.push_attempt_collector();
        let answer = self.read_trait_initializer(first, &init);
        if collecting {
            let attempts = self.pop_attempt_collector();
            self.place_trait_init_attempts(attempts);
        }
        let outer = &mut self.key_scopes.trait_init_outer;
        outer.visited.clear();
        outer.unkeyed = 0;
        answer && !std::mem::take(&mut outer.exhausted)
    }

    /// Places the selection attempts an outermost trait-form re-evaluation
    /// propagated (WP-5059 r3). It runs for a constant evaluation, in the
    /// reader's home: where a site there sweeps them (a collector or a
    /// declared performer) they go to it; where none does (a member
    /// `static_assert` of a class), the `Deduction` and `PartialMatch` keys
    /// are the D3 exemption, attempts made during a constant evaluation
    /// outside any instantiation frame, rather than unplaced.
    fn place_trait_init_attempts(&mut self, attempts: AttemptBuf) {
        let placed = match self.selection_home() {
            SelectionHome::Exempt(_) | SelectionHome::Key(_) => true,
            SelectionHome::Unit | SelectionHome::Entity { .. } => {
                self.key_scopes
                    .attempt_collectors
                    .last()
                    .is_some_and(|c| !self.has_boundary_since(c.stamp))
                    || self.current_declared_performer().is_some()
                    || self.in_template_substitution()
            }
        };
        if placed {
            self.propagate_selection_attempts(attempts);
            return;
        }
        let mut rest = self.key_scopes.attempt_pool.pop().unwrap_or_default();
        for &a in &attempts {
            if self.is_attempt_key(a.key) {
                self.ast.written_refs.note_place_incomplete(a.key, PlaceIncomplete::ConstEval);
            } else {
                push_attempt(&mut rest, a);
            }
        }
        self.recycle_attempt_vec(attempts);
        self.propagate_selection_attempts(rest);
    }

    /// One read of trait-form variable `first` in an open outermost
    /// re-evaluation (WP-5059 r3): reused from the memo, or evaluated.
    fn read_trait_initializer(&mut self, first: DeclId, init: &TraitInitializer) -> bool {
        let depth = self.key_scopes.trait_init_frames.len() as u32;
        if self.key_scopes.trait_init_frames.iter().any(|f| f.var == first) {
            self.exhaust_trait_init(true);
            return false;
        }
        if self.key_scopes.trait_init_memo_gen != self.key_scopes.miss_gen {
            self.key_scopes.trait_init_memo.clear();
            self.key_scopes.trait_init_memo_gen = self.key_scopes.miss_gen;
        }
        let key = self.trait_init_key(first);
        if let Some(key) = key
            && let Some(answer) = self.reuse_trait_init(key, depth)
        {
            return answer;
        }
        self.account_trait_init_read(key, depth, 0, &[]);
        if self.key_scopes.trait_init_outer.exhausted {
            return false;
        }
        if let Some(k) = key {
            let _ = self.key_scopes.trait_init_outer.visited.insert(k, true);
        }
        let generation = self.key_scopes.miss_gen;
        let (flag, delegations) = self.trait_init_reader_state();
        self.key_scopes.trait_init_frames.push(TraitInitFrame {
            var: first,
            key,
            depth,
            deepest: depth,
            closure: Vec::new(),
            inner: false,
            truncated: false,
            cycle: false,
            charge: None,
            flag,
            delegations,
            ctx: self.key_scopes.trait_init_ctx,
        });
        let mut attempts = AttemptBuf::new();
        bump_trait_init_work();
        let (res, failure) = self.quiet_trait(|s| {
            s.eval_type_trait_reads_keeping(
                init.trait_kind,
                &init.args,
                init.loc,
                init.loc,
                Some(&mut attempts),
            )
        });
        let Some(frame) = self.key_scopes.trait_init_frames.pop() else {
            return false;
        };
        if let Some(k) = key
            && let Some(open) = self.key_scopes.trait_init_outer.visited.get_mut(&k)
        {
            *open = false;
        }
        let answer = failure.is_none() && res == Some(init.value);
        if let Some(parent) = self.key_scopes.trait_init_frames.last_mut() {
            parent.deepest = parent.deepest.max(frame.deepest);
            parent.inner |= frame.inner;
            if key.is_some() && parent.key.map(|p| p.holder) == key.map(|k| k.holder) {
                parent.closure.extend_from_slice(&frame.closure);
            }
        }
        let truncated = frame.truncated;
        if self.key_scopes.miss_gen == generation
            && let Some(key) = key
        {
            self.memoize_trait_init(key, frame, answer, attempts);
        }
        answer && !truncated
    }

    /// Reuses the memoized evaluation of `key` read at `depth` (WP-5059 r3),
    /// taking its graph into the open outermost one's: the answer, or
    /// `None` when there is no entry or only a lower bound that does not
    /// prove the outermost one exhausted.
    fn reuse_trait_init(&mut self, key: TraitInitKey, depth: u32) -> Option<bool> {
        let serial = self.key_scopes.trait_init_outer.serial;
        let free = TraitInitKey { holder: None, ..key };
        let memo = &self.key_scopes.trait_init_memo;
        let found = [key, free]
            .into_iter()
            .find(|k| memo.get(k).is_some_and(|m| m.outer.is_none_or(|o| o == serial)))?;
        let m = &memo[&found];
        let (complete, value, height, charge) = (m.complete, m.value, m.height, m.charge);
        let closure = m.closure.clone();
        if closure.iter().any(|r| self.key_scopes.trait_init_frames.iter().any(|f| f.var == r.var))
        {
            // Its graph reaches a variable being evaluated: a cycle.
            self.exhaust_trait_init(true);
            return Some(false);
        }
        self.account_trait_init_read(Some(key), depth, height, &closure);
        if self.key_scopes.trait_init_outer.exhausted {
            return Some(false);
        }
        if !complete {
            return None;
        }
        let m = &self.key_scopes.trait_init_memo[&found];
        let (delegations, home, attempts) = (m.delegations.clone(), m.home, m.attempts.clone());
        if let Some(c) = charge {
            self.replay_reader_charge(c);
        }
        if !delegations.is_empty() {
            let holder = self.extent_holder();
            for d in delegations {
                let _ = self.record_delegation_on_holder(holder, d);
            }
        }
        if !attempts.is_empty() {
            self.replay_trait_init_attempts(home, attempts);
        }
        Some(value)
    }

    /// Takes a read at `depth` whose evaluation reaches `height` levels
    /// below it and holds `closure` (under the read's holder instance) into
    /// the open outermost evaluation's graph (WP-5059 r3), exhausting it
    /// past the cap or the budget.
    fn account_trait_init_read(
        &mut self,
        key: Option<TraitInitKey>,
        depth: u32,
        height: u32,
        closure: &[TraitInitRead],
    ) {
        let ks = &mut self.key_scopes;
        if let Some(parent) = ks.trait_init_frames.last_mut() {
            parent.deepest = parent.deepest.max(depth + height);
            match key {
                Some(k) if parent.key.is_some_and(|p| p.holder == k.holder) => {
                    parent.closure.push(k.read);
                    parent.closure.extend_from_slice(closure);
                    if parent.closure.len() > 4 * TRAIT_INIT_BUDGET {
                        dedup_trait_init_reads(&mut parent.closure);
                    }
                }
                _ => parent.inner = true,
            }
        }
        let outer = &mut ks.trait_init_outer;
        match key {
            Some(k) => {
                let _ = outer.visited.entry(k).or_insert(false);
                for &read in closure {
                    let _ = outer
                        .visited
                        .entry(TraitInitKey { read, holder: k.holder })
                        .or_insert(false);
                }
            }
            None => outer.unkeyed += 1,
        }
        let reads = (outer.visited.len() + outer.unkeyed).saturating_sub(1);
        if depth + height >= TRAIT_INIT_REEVAL_CAP || reads > TRAIT_INIT_BUDGET {
            self.exhaust_trait_init(false);
        }
    }

    /// Exhausts the open outermost trait-form re-evaluation (WP-5059 r3):
    /// every open one is cut; `cycle`: by a cycle, so none is memoized.
    fn exhaust_trait_init(&mut self, cycle: bool) {
        self.key_scopes.trait_init_outer.exhausted = true;
        for f in &mut self.key_scopes.trait_init_frames {
            f.truncated = true;
            f.cycle |= cycle;
        }
    }

    /// Memoizes the evaluation `frame` of read `key` (WP-5059 r3), which
    /// kept one generation of the miss sets.
    fn memoize_trait_init(
        &mut self,
        key: TraitInitKey,
        frame: TraitInitFrame,
        answer: bool,
        attempts: AttemptBuf,
    ) {
        if frame.cycle {
            return;
        }
        let local = frame.inner || !answer || self.key_scopes.trait_init_ctx != frame.ctx;
        let mut closure = frame.closure;
        dedup_trait_init_reads(&mut closure);
        closure.truncate(TRAIT_INIT_BUDGET + 1);
        let height = frame.deepest - frame.depth;
        let home = self.current_noted_home();
        let free = TraitInitKey { holder: None, ..key };
        if frame.truncated {
            if !local {
                let bound = TraitInitMemo {
                    outer: None,
                    complete: false,
                    value: false,
                    height,
                    closure,
                    charge: None,
                    delegations: Vec::new(),
                    home: None,
                    attempts: AttemptBuf::new(),
                };
                let _ = self.key_scopes.trait_init_memo.insert(free, bound);
            }
            return;
        }
        let charge = frame.charge.or_else(|| {
            (!frame.flag && self.trait_init_reader_state().0).then_some(ReaderCharge::Silent)
        });
        if !local && charge.is_some() && attempts.iter().all(|a| Some(a.home) == home) {
            let delegations = self.trait_init_reader_delegations(frame.delegations);
            let charged = TraitInitMemo {
                outer: None,
                complete: true,
                value: answer,
                height,
                closure: closure.clone(),
                charge,
                delegations,
                home,
                attempts: attempts.clone(),
            };
            let _ = self.key_scopes.trait_init_memo.insert(free, charged);
        }
        let serial = self.key_scopes.trait_init_outer.serial;
        let own = TraitInitMemo {
            outer: local.then_some(serial),
            complete: true,
            value: answer,
            height,
            closure,
            charge: None,
            delegations: Vec::new(),
            home,
            attempts,
        };
        let _ = self.key_scopes.trait_init_memo.insert(key, own);
    }

    /// Notes a charge an open trait-form re-evaluation's evaluation raised
    /// on `holder` (WP-5059 r3): the first one each evaluation read under
    /// it raised.
    fn watch_trait_init_charge(&mut self, holder: ExtentHolder, charge: ReaderCharge) {
        let Some(stamp) = self.holder_stamp(holder) else { return };
        self.watch_trait_init_stamp(stamp, charge);
    }

    /// [`Self::watch_trait_init_charge`] for a charge applied to `target`,
    /// which may no longer be the innermost holder (a pending rule K or
    /// rule M charge settled later).
    fn watch_trait_init_target(&mut self, target: ChargeTarget, charge: ReaderCharge) {
        let stamp = match target.holder {
            ExtentHolder::Key(id) => HolderStamp::Key(id.0, target.serial),
            ExtentHolder::Extent => HolderStamp::Extent(target.serial),
            ExtentHolder::Attempt => HolderStamp::Attempt(target.serial, target.in_default),
            ExtentHolder::Repeat | ExtentHolder::Blocked | ExtentHolder::None => return,
        };
        self.watch_trait_init_stamp(stamp, charge);
    }

    fn watch_trait_init_stamp(&mut self, stamp: HolderStamp, charge: ReaderCharge) {
        for f in &mut self.key_scopes.trait_init_frames {
            if f.charge.is_none() && f.key.is_some_and(|k| k.holder == Some(stamp)) {
                f.charge = Some(charge);
            }
        }
    }

    /// Charges the innermost holder again as a memoized charged read did
    /// (WP-5059 r3).
    fn replay_reader_charge(&mut self, charge: ReaderCharge) {
        match charge {
            ReaderCharge::Event(event) => self.note_extent_miss(None, event),
            ReaderCharge::Silent => {
                if !self.records_written_refs() || !self.ast.written_refs.subst_keys_on() {
                    return;
                }
                let holder = self.extent_holder();
                if self.is_no_value_suppressed(holder) {
                    return;
                }
                if !self.key_scopes.trait_init_frames.is_empty() {
                    self.watch_trait_init_charge(holder, charge);
                }
                match holder {
                    ExtentHolder::Key(id) => {
                        let s = &mut self.key_scopes.scopes[id.0 as usize];
                        if s.misses == 0 {
                            s.misses = 1;
                        }
                    }
                    ExtentHolder::Extent => {
                        self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
                    }
                    ExtentHolder::Attempt => {
                        let in_default = self.in_deduced_default_attempt();
                        if let Some(a) = self.key_scopes.deduced_default_attempts.last_mut() {
                            if in_default {
                                a.missed = true;
                            } else {
                                a.signature_missed = true;
                            }
                        }
                    }
                    ExtentHolder::Repeat | ExtentHolder::Blocked | ExtentHolder::None => {}
                }
            }
        }
    }

    /// The innermost holder's charge flag (the one a charge now would set)
    /// and its delegation count (WP-5059 r3).
    fn trait_init_reader_state(&self) -> (bool, usize) {
        match self.extent_holder() {
            ExtentHolder::Key(id) => {
                let s = &self.key_scopes.scopes[id.0 as usize];
                (s.misses != 0, s.delegations.len())
            }
            ExtentHolder::Extent => (self.key_scopes.extents.last().is_some_and(|e| e.missed), 0),
            ExtentHolder::Attempt => {
                let in_default = self.in_deduced_default_attempt();
                self.key_scopes.deduced_default_attempts.last().map_or((false, 0), |a| {
                    (if in_default { a.missed } else { a.signature_missed }, a.delegations.len())
                })
            }
            ExtentHolder::Repeat | ExtentHolder::Blocked | ExtentHolder::None => (false, 0),
        }
    }

    /// The delegations the innermost holder recorded since it had `since`
    /// (WP-5059 r3).
    fn trait_init_reader_delegations(&self, since: usize) -> Vec<SubstDelegation> {
        let list = match self.extent_holder() {
            ExtentHolder::Key(id) => &self.key_scopes.scopes[id.0 as usize].delegations,
            ExtentHolder::Attempt => match self.key_scopes.deduced_default_attempts.last() {
                Some(a) => &a.delegations,
                None => return Vec::new(),
            },
            _ => return Vec::new(),
        };
        list.get(since..).map(<[_]>::to_vec).unwrap_or_default()
    }

    /// Replays the selection attempts a memoized trait-form re-evaluation
    /// propagated in selection home `home` (WP-5059 r2): those it stamped
    /// there are stamped in the current home, as the evaluation would stamp
    /// them now; the others (attempt keys of other homes) are routed as
    /// they are.
    fn replay_trait_init_attempts(&mut self, home: Option<NotedHome>, attempts: AttemptBuf) {
        let mut out = self.key_scopes.attempt_pool.pop().unwrap_or_default();
        for &a in &attempts {
            if Some(a.home) == home {
                if let Some(restamped) = self.stamp_attempt(a.key) {
                    push_attempt(&mut out, restamped);
                }
            } else {
                push_attempt(&mut out, a);
            }
        }
        self.recycle_attempt_vec(attempts);
        self.propagate_selection_attempts(out);
    }

    /// The read a trait-form re-evaluation of `var` would be memoized for
    /// (WP-5059 r2, r3); `None` when no recording holder is open.
    fn trait_init_key(&self, var: DeclId) -> Option<TraitInitKey> {
        let holder = self.extent_holder();
        let stamp = self.holder_stamp(holder)?;
        let kind = match holder {
            ExtentHolder::Key(id) => ReaderKind::Key(self.key_scopes.scopes[id.0 as usize].kind),
            ExtentHolder::Extent => ReaderKind::Extent,
            ExtentHolder::Attempt => ReaderKind::Attempt(self.in_deduced_default_attempt()),
            ExtentHolder::Repeat | ExtentHolder::Blocked | ExtentHolder::None => return None,
        };
        let home = match self.current_noted_home() {
            None => HomeClass::Exempt,
            Some(NotedHome::Unit) => HomeClass::Unit,
            Some(NotedHome::Key { .. }) => HomeClass::Key,
            Some(NotedHome::Entity { entity, synth_class }) => {
                HomeClass::Entity { entity, synth_class }
            }
        };
        let charges = ReaderCharges {
            recording: self.extent_events_recorded(),
            no_value: self.is_no_value_suppressed(holder),
            unobservable_exc: self.key_scopes.unobservable_exc_depth != 0,
        };
        Some(TraitInitKey { read: TraitInitRead { var, kind, charges, home }, holder: Some(stamp) })
    }

    /// The trait, concrete operands, location and value of variable
    /// template specialization `var`'s initializer when it is exactly a
    /// T1 / T2 trait whose operands are the template's own type
    /// parameters, each as written (a parameter, or a pack expansion of a
    /// parameter pack): no lookup or other substitution produced them, so
    /// the trait on the specialization's arguments is the whole value. The
    /// variable is an implicit instantiation of the primary template (no
    /// explicit or partial specialization) whose declared type is not
    /// dependent (amended X2).
    fn trait_form_initializer(&self, var: DeclId) -> Option<TraitInitializer> {
        let ast = &self.ast;
        let (_, info) = ast.spec_info(var)?;
        if self.kind_of(var) != DeclKind::Var
            || info.kind == SpecKind::ExplicitSpecialization
            || info.from_args.is_some()
            || !ast.templates.partials_of(ast.first(info.template)).is_empty()
        {
            return None;
        }
        let pattern = self.var_pattern_def(var).unwrap_or(info.from);
        if ast.decls.get(pattern).ty().is_none_or(|t| self.is_instantiation_dependent_type(t)) {
            return None;
        }
        let params = ast.templates.param_list(ast.template_info(ast.first(info.template))?.params);
        let own = |d: DeclId| ast.lists.iter::<DeclId>(params.params).any(|p| p == d);
        let source = self.written_var_initializer(pattern)?;
        let concrete = self.written_var_initializer(var)?;
        let ex = &ast.exprs;
        if ex.get(source).kind() != ExprKind::TypeTraitExpr
            || ex.get(concrete).kind() != ExprKind::TypeTraitExpr
            || ex.type_trait(source) != ex.type_trait(concrete)
            || !trait_reads_extents(ex.type_trait(concrete))
            || self.expr_is_value_dependent(concrete)
        {
            return None;
        }
        let own_param = |q: QualType, pack: bool| {
            q.quals_bits() == 0
                && matches!(ast.types.view(q.ty()), TypeView::TemplateTypeParm(d)
                    if self.is_pack_decl(d) == pack && own(d))
        };
        let plain = ast.lists.iter::<QualType>(ex.type_trait_args(source)).all(|q| {
            match ast.types.view(q.ty()) {
                TypeView::PackExpansion { pattern, .. } => {
                    q.quals_bits() == 0 && own_param(pattern, true)
                }
                _ => own_param(q, false),
            }
        });
        if !plain {
            return None;
        }
        let loc = ex.get(concrete).loc();
        let args: Vec<(QualType, Loc)> =
            ast.lists.iter::<QualType>(ex.type_trait_args(concrete)).map(|q| (q, loc)).collect();
        if args.iter().any(|&(q, _)| self.is_instantiation_dependent_type(q)) {
            return None;
        }
        Some(TraitInitializer {
            trait_kind: ex.type_trait(concrete),
            args,
            loc,
            value: ex.type_trait_value(concrete),
        })
    }

    /// Whether constructor/destructor `f` has a written `noexcept(expr)` or
    /// dynamic exception specification on its pattern (as opposed to an
    /// implicit/defaulted/inherited exception specification).
    pub(crate) fn ctor_dtor_has_written_exc_spec(&self, f: DeclId) -> bool {
        let first = self.ast.first(f);
        if self.ast.decls.get(first).has(DeclFlags::IMPLICIT)
            || self.inherited_ctor_base(first).is_some()
        {
            return false;
        }
        let mut pattern = self.ast.function_pattern(first);
        while let Some(&outer) = self.written_tl_patterns.get(&pattern) {
            pattern = outer;
        }
        let pat_first = self.ast.first(pattern);
        if self.ast.decls.function(pat_first).is_some_and(|fd| fd.spec.exc_spec_computed()) {
            return false;
        }
        let Some(pat_ty) = self.ast.decls.get(pat_first).ty() else {
            return false;
        };
        matches!(
            self.written_exc_spec(pat_ty),
            ExcSpec::NoexceptExpr { .. } | ExcSpec::DependentNoexcept(_) | ExcSpec::Dynamic(_)
        )
    }

    fn var_concept_delegation(&self, var: DeclId) -> Option<SubstDelegation> {
        let pattern = self
            .ast
            .spec_info(var)
            .map(|(_, info)| self.var_pattern_def(var).unwrap_or(info.from))
            .or_else(|| self.ast.instantiated_from(var))?;
        let source = self.written_var_initializer(pattern)?;
        let concrete = self.written_var_initializer(var)?;
        self.initializer_concept_account(source, concrete)
    }

    /// Closed pattern-body proof for on-demand function bodies and return-type
    /// deduction (H4): true when `function` is not instantiated from a
    /// template, or its pattern body and ctor initializers pass
    /// `!body_may_need_dependent_lookup` / `!ctor_pattern_has_dependent_init`.
    fn function_body_is_proved(&self, function: DeclId) -> bool {
        let mut pattern = self.ast.function_pattern(function);
        while let Some(&outer) = self.written_tl_patterns.get(&pattern) {
            pattern = outer;
        }
        let definition = self.ast.definition(function).unwrap_or(function);
        if self.kind_of(function) == DeclKind::CXXConstructor
            && self.ctor_init_may_need_dependent_lookup(definition)
        {
            return false;
        }
        if self.ast.first(pattern) == self.ast.first(function) {
            // Check friend redeclarations instantiated from a template.
            for r in self.ast.redecls_of(function) {
                if let Some(rp) = self.ast.instantiated_from(r).filter(|&p| p != r) {
                    let pdef = self.ast.definition(rp).unwrap_or(rp);
                    if let Some(body) = self.ast.decls.function(pdef).and_then(|f| f.body)
                        && self.body_may_need_dependent_lookup(body)
                    {
                        return false;
                    }
                }
            }
            return true;
        }
        let pdef = self.ast.definition(pattern).unwrap_or(pattern);
        if self.ctor_pattern_has_dependent_init(pdef) {
            return false;
        }
        if let Some(body) = self.ast.decls.function(pdef).and_then(|f| f.body) {
            return !self.body_may_need_dependent_lookup(body);
        }
        // Check other redecls of the pattern (e.g. friend definitions).
        for r in self.ast.redecls_of(function) {
            if let Some(rp) = self.ast.instantiated_from(r).filter(|&p| p != r) {
                let rpdef = self.ast.definition(rp).unwrap_or(rp);
                if let Some(body) = self.ast.decls.function(rpdef).and_then(|f| f.body) {
                    return !self.body_may_need_dependent_lookup(body);
                }
            }
        }
        // No pattern body found: if concrete has a body (e.g. defaulted/synthesized
        // member of a templated class) or an undeduced/deduced placeholder return
        // type, fail closed.
        self.ast.decls.function(definition).is_none_or(|f| f.body.is_none())
    }

    fn default_arg_is_proved(&self, entity: DeclId) -> bool {
        let param_default_proved = |pat_param: DeclId| -> bool {
            self.ast.decls.param(pat_param).and_then(|pd| pd.default_arg).is_none_or(|init| {
                !self.expr_is_value_dependent(init)
                    && !self.initializer_may_need_dependent_lookup(init)
            })
        };
        if self.kind_of(entity) == DeclKind::ParmVar {
            let Some(func) = self.ast.decls.get(entity).ctx() else { return true };
            if !self.kind_of(func).is_function() {
                return true;
            }
            let mut pattern = self.ast.function_pattern(func);
            while let Some(&outer) = self.written_tl_patterns.get(&pattern) {
                pattern = outer;
            }
            if self.ast.first(pattern) == self.ast.first(func) {
                return true;
            }
            let Some(f_params) = self
                .ast
                .decls
                .function(func)
                .map(|fd| self.ast.lists.iter::<DeclId>(fd.params).collect::<Vec<_>>())
            else {
                return false;
            };
            let idx = f_params.iter().position(|&p| p == entity);
            let mut saw_default = false;
            for predecl in self.ast.redecls_of(pattern) {
                let Some(p_params) = self
                    .ast
                    .decls
                    .function(predecl)
                    .map(|fd| self.ast.lists.iter::<DeclId>(fd.params).collect::<Vec<_>>())
                else {
                    continue;
                };
                if let Some(i) = idx
                    && p_params.len() == f_params.len()
                {
                    let pp = p_params[i];
                    if self.ast.decls.param(pp).and_then(|pd| pd.default_arg).is_some() {
                        saw_default = true;
                        if !param_default_proved(pp) {
                            return false;
                        }
                    }
                } else {
                    // Parameter pack expanded: conservatively check all defaulted pattern params.
                    for pp in p_params {
                        if self.ast.decls.param(pp).and_then(|pd| pd.default_arg).is_some() {
                            saw_default = true;
                            if !param_default_proved(pp) {
                                return false;
                            }
                        }
                    }
                }
            }
            return saw_default;
        }
        // Function entity (from `pop_inst_frame` of `DefaultFunctionArg`).
        let mut pattern = self.ast.function_pattern(entity);
        while let Some(&outer) = self.written_tl_patterns.get(&pattern) {
            pattern = outer;
        }
        if self.ast.first(pattern) == self.ast.first(entity) {
            return true;
        }
        for predecl in self.ast.redecls_of(pattern) {
            if let Some(fd) = self.ast.decls.function(predecl) {
                for pp in self.ast.lists.iter::<DeclId>(fd.params) {
                    if !param_default_proved(pp) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn field_nsdmi_is_proved(&self, mut field: DeclId) -> bool {
        while let Some(pattern) = self.ast.instantiated_from(field).filter(|&p| p != field) {
            if self
                .ast
                .decls
                .field(pattern)
                .and_then(|f| f.init)
                .is_some_and(|init| self.initializer_may_need_dependent_lookup(init))
            {
                return false;
            }
            field = pattern;
        }
        true
    }

    fn exception_spec_is_proved(&self, func: DeclId) -> bool {
        let first = self.ast.first(func);
        if self.templ.exc_spec_miss.contains(&first) {
            // Computed from an unproved part (WP-5033 M3).
            return false;
        }
        let mut pattern = self.ast.function_pattern(first);
        while let Some(&outer) = self.written_tl_patterns.get(&pattern) {
            pattern = outer;
        }
        let parent_is_templated = self.ast.decls.get(first).ctx().is_some_and(|c| {
            self.kind_of(c) == DeclKind::CXXRecord
                && (self.ast.spec_info(c).is_some() || self.ast.instantiated_from(c).is_some())
        });
        let from_template = self.ast.first(pattern) != first || parent_is_templated;
        if !from_template {
            return true;
        }
        if self.ast.decls.function(first).is_some_and(|fd| fd.spec.exc_spec_computed()) {
            // Computed (implicit, defaulted, inheriting, or a destructor
            // without a noexcept-specifier) in a lazy member extent that
            // did not miss (WP-5033 M3).
            return self
                .ast
                .decls
                .get(first)
                .ty()
                .is_some_and(|ty| !matches!(self.written_exc_spec(ty), ExcSpec::Deferred(_)));
        }
        if self.ast.decls.get(first).has(DeclFlags::IMPLICIT)
            || self.inherited_ctor_base(first).is_some()
            || self.ast.decls.function(first).is_some_and(|fd| fd.spec.defaulted() != Defaulted::No)
            || self
                .ast
                .decls
                .function(pattern)
                .is_some_and(|fd| fd.spec.defaulted() != Defaulted::No)
        {
            return false;
        }
        let pat_first = self.ast.first(pattern);
        let Some(pat_ty) = self.ast.decls.get(pat_first).ty() else {
            return false;
        };
        match self.written_exc_spec(pat_ty) {
            ExcSpec::None
            | ExcSpec::Nothrow
            | ExcSpec::DynamicNone
            | ExcSpec::NothrowAttr
            | ExcSpec::BasicNoexcept => true,
            ExcSpec::NoexceptExpr { expr, value } => {
                !matches!(value, NoexceptValue::Dependent(_)) && !self.expr_is_value_dependent(expr)
            }
            ExcSpec::Dynamic(_) | ExcSpec::DependentNoexcept(_) | ExcSpec::Deferred(_) => false,
        }
    }

    fn enum_part_is_proved(&self, entity: DeclId) -> bool {
        if self.kind_of(entity) == DeclKind::EnumConstant {
            return !self.has_dependent_initializer(entity);
        }
        if self.kind_of(entity) != DeclKind::Enum {
            return true;
        }
        let mut cur = entity;
        while let Some(pattern) = self.ast.instantiated_from(cur).filter(|&p| p != cur) {
            let pdef = self.ast.definition(pattern).unwrap_or(pattern);
            for member in self.ast.decls.members(pdef) {
                if self.has_dependent_enumerator_value(member) {
                    return false;
                }
            }
            cur = pattern;
        }
        true
    }

    fn is_polymorphic_template_spec_type(&self, ty: QualType) -> bool {
        let Some(r) = self.ast.types.as_record(self.base_element(ty)) else { return false };
        let first = self.ast.first(r);
        let is_tmpl =
            self.ast.spec_info(first).is_some() || self.ast.instantiated_from(first).is_some();
        is_tmpl
            && self
                .ast
                .definition(first)
                .and_then(|d| self.ast.decls.record(d))
                .is_some_and(|rec| rec.defn.contains(DefinitionBits::POLYMORPHIC))
    }

    fn extent_own_canonical_args(&self) -> Option<ArgListId> {
        let ext = self.key_scopes.extents.last()?;
        let (_, info) = self.ast.spec_info(ext.entity)?;
        Some(self.ast.types.canonical_args(info.args))
    }

    /// Charges one miss for expression `e` to the innermost open holder (H1,
    /// §18.14.11, WP-5018, WP-5026). For operands whose value no written proof
    /// covers.
    pub(crate) fn note_key_unproven_operand(&mut self, e: ExprId) {
        self.note_extent_miss(Some(e), ExtentChargeEvent::Unevaluated);
    }

    /// Whether the value of the unevaluated operand form `e` (in a
    /// constant evaluation owned by a key of kind `kind`) is covered by a
    /// written proof (spec/ast.md §18.14.11, WP-5018). Default-deny: a
    /// `sizeof` / `alignof` of a type with a fixed layout and one of the
    /// pure type traits are covered. In a Satisfaction key, the
    /// requires-expression is the key's own constraint, whose
    /// requirements its Constraint region accounts for (a `noexcept`
    /// requirement charges where it is checked). Every other form,
    /// including every `noexcept`, `typeid`, `__offsetof` and expression
    /// trait, is not.
    fn unevaluated_operand_is_proven(&self, e: ExprId, kind: Option<SubstKind>) -> bool {
        let ex = &self.ast.exprs;
        match ex.get(e).kind() {
            ExprKind::UnaryExprOrTypeTraitExpr => {
                matches!(
                    ex.trait_kind(e),
                    TraitKind::SizeOf
                        | TraitKind::AlignOf
                        | TraitKind::PreferredAlignOf
                        | TraitKind::DataSizeOf
                ) && ex
                    .trait_type_arg(e)
                    // An expression operand was formed in the key's own
                    // region, as a `decltype` operand would be: only its
                    // type's layout is read.
                    .or_else(|| ex.children(e, &self.ast.lists).first().map(|&c| ex.get(c).ty()))
                    .is_some_and(|ty| self.size_operand_has_fixed_layout(ty))
            }
            ExprKind::TypeTraitExpr => is_pure_type_trait(ex.type_trait(e)),
            ExprKind::RequiresExpr => kind == Some(SubstKind::Satisfaction),
            _ => false,
        }
    }

    /// [`Self::note_key_constexpr_eval_walk`] with the body extents of
    /// `constexpr` functions out of the way ([`Self::with_body_extents_hidden`]).
    pub(crate) fn note_key_constexpr_eval(&mut self, root: ExprId) {
        self.with_body_extents_hidden(|this| this.note_key_constexpr_eval_walk(root));
    }

    /// Closed root walk for constant evaluations (H5, spec/ast.md §18.14.11,
    /// WP-5026): checks every node against the closed transparent whitelist,
    /// charging the innermost open holder (`Key`, `Extent`, or `Attempt`) for
    /// any unproved unevaluated form, variable/static-member/enumerator read,
    /// function reference/call/ctor/dtor, default arg/member init, polymorphic
    /// templated construction/temporary, or unlisted node kind.
    #[allow(clippy::too_many_lines, reason = "closed constant-evaluation root walk over ExprKind")]
    fn note_key_constexpr_eval_walk(&mut self, root: ExprId) {
        if !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
            || (self.key_scopes.scopes.is_empty()
                && self.key_scopes.extents.is_empty()
                && self.key_scopes.deduced_default_attempts.is_empty())
            || self
                .inst
                .stack
                .frames
                .last()
                .is_some_and(|f| f.key_scope == 0 && is_on_demand_frame_kind(f.kind))
        {
            return;
        }
        let holder = self.extent_holder();
        if matches!(holder, ExtentHolder::Blocked | ExtentHolder::Repeat | ExtentHolder::None)
            || self.is_no_value_suppressed(holder)
        {
            return;
        }
        let owner_scope = match holder {
            ExtentHolder::Key(id) => Some(id),
            _ => None,
        };
        let owner_kind = owner_scope.map(|id| self.key_scopes.scopes[id.0 as usize].kind);
        let key_args = match holder {
            ExtentHolder::Key(id) => Some(self.key_scopes.scopes[id.0 as usize].args),
            ExtentHolder::Extent => self.extent_own_canonical_args(),
            _ => None,
        };
        let mut pending = self.take_walk_stack(root);
        // The functions with a definition that is not dependent the root
        // names: their bodies are walked after the root (`body_closure`).
        let mut closure: Vec<DeclId> = Vec::new();
        // The proved default arguments and default member initializers the
        // root uses: their expressions are walked with the closure.
        let mut closure_exprs: Vec<ExprId> = Vec::new();
        let mut broke = false;
        while let Some(e) = pending.pop() {
            let mut descend = true;
            let mut charge: Option<ExtentChargeEvent> = None;
            // A charge no committed key of the callee can take (a body
            // extent's miss): counted, never linked at the key's close.
            let mut hard = false;
            match self.ast.exprs.get(e).kind() {
                // (a) Unevaluated operand forms: not descended; charge unless proved.
                ExprKind::RequiresExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::TypeTraitExpr
                | ExprKind::ArrayTypeTraitExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::OffsetOfExpr
                | ExprKind::CXXTypeidExpr => {
                    descend = false;
                    let deferred_to_closing_proof = matches!(holder, ExtentHolder::Key(_))
                        && matches!(
                            owner_kind,
                            Some(SubstKind::VarInit | SubstKind::ConstexprBody)
                        );
                    // WP-5033 M1: a T1 / T2 trait evaluated under this
                    // holder already charged it what it read.
                    let trait_proved = self.ast.exprs.get(e).kind() == ExprKind::TypeTraitExpr
                        && self.trait_evaluated_under(e, holder);
                    if !deferred_to_closing_proof
                        && !trait_proved
                        && !self.unevaluated_operand_is_proven(e, owner_kind)
                    {
                        charge = Some(ExtentChargeEvent::Unevaluated);
                    }
                }
                // (b)/(c) DeclRefExpr / MemberExpr: function reference or var/static-member/enumerator read.
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let decl = self.ast.exprs.decl(e);
                    if self.kind_of(decl).is_function() {
                        if self.body_missed(decl) {
                            charge = Some(ExtentChargeEvent::FunctionBody);
                            hard = true;
                        } else if self.has_dependent_constexpr_definition(decl) {
                            if let Some(d) = self.collect_constexpr_body_delegation(decl)
                                && self.record_delegation_on_holder(holder, d)
                            {
                                // Delegated.
                            } else {
                                charge = Some(ExtentChargeEvent::FunctionBody);
                            }
                        } else {
                            closure.push(decl);
                        }
                    } else if self.var_partial_selection_charges(decl, holder) {
                        charge = Some(ExtentChargeEvent::VarInit);
                    } else {
                        match self.var_template_init_account(e, key_args) {
                            VarInitAccount::Complete => {}
                            VarInitAccount::Delegate(deleg) => {
                                if !self.record_delegation_on_holder(holder, deleg)
                                    && !self.reevaluate_trait_initializer(decl)
                                {
                                    charge = Some(ExtentChargeEvent::VarInit);
                                }
                            }
                            VarInitAccount::Charge => {
                                if !self.reevaluate_trait_initializer(decl) {
                                    charge = Some(ExtentChargeEvent::VarInit);
                                }
                            }
                        }
                    }
                }
                // (c) Call arm (including UserDefinedLiteral).
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::UserDefinedLiteral => {
                    if let Some(f) = self.callee_decl(e) {
                        if self.body_missed(f) {
                            charge = Some(ExtentChargeEvent::FunctionBody);
                            hard = true;
                        } else if self.has_dependent_constexpr_definition(f) {
                            if let Some(d) = self.collect_constexpr_body_delegation(f)
                                && self.record_delegation_on_holder(holder, d)
                            {
                                // Delegated.
                            } else {
                                charge = Some(ExtentChargeEvent::FunctionBody);
                            }
                        } else {
                            closure.push(f);
                        }
                    }
                }
                // (c) Constructions (constructor body or polymorphic templated class).
                ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXInheritedCtorInitExpr => {
                    let ctor = self.ast.exprs.constructor(e);
                    let ty = self.ast.exprs.get(e).ty();
                    if self.has_dependent_constexpr_definition(ctor)
                        || self.is_polymorphic_template_spec_type(ty)
                    {
                        charge = Some(ExtentChargeEvent::FunctionBody);
                    } else {
                        closure.push(ctor);
                        self.push_virtual_members(ty, &mut closure);
                    }
                }
                // (c) Temporary binding (destructor body or polymorphic templated class).
                ExprKind::CXXBindTemporaryExpr => {
                    let dtor = self.ast.exprs.bound_destructor(e);
                    let ty = self.ast.exprs.get(e).ty();
                    if self.has_dependent_constexpr_definition(dtor)
                        || self.is_polymorphic_template_spec_type(ty)
                    {
                        if !self.is_polymorphic_template_spec_type(ty)
                            && let Some(d) = self.collect_constexpr_body_delegation(dtor)
                            && self.record_delegation_on_holder(holder, d)
                        {
                            // Delegated.
                        } else {
                            charge = Some(ExtentChargeEvent::FunctionBody);
                        }
                    } else {
                        closure.push(dtor);
                    }
                }
                // (d) Default argument: check parameter proof, do not descend.
                ExprKind::CXXDefaultArgExpr => {
                    descend = false;
                    let param = self.ast.exprs.default_arg_param(e);
                    if self.default_arg_is_proved(param) {
                        closure_exprs.extend(self.ast.default_arg_expr(e));
                    } else {
                        charge = Some(ExtentChargeEvent::MemberPart);
                    }
                }
                // (d) Default member initializer.
                ExprKind::CXXDefaultInitExpr => {
                    if self.has_dependent_default_member_init(e) {
                        charge = Some(ExtentChargeEvent::MemberPart);
                    } else {
                        closure_exprs.extend(self.ast.default_init_expr(e));
                    }
                }
                // Closed transparent whitelist (descended without charge, H5).
                k if is_transparent_eval_kind(k) => {}
                // (f) Everything else charges (default-deny).
                _ => {
                    charge = Some(ExtentChargeEvent::NodeKind);
                }
            }
            if let Some(ev) = charge {
                self.note_extent_miss((!hard).then_some(e), ev);
                if matches!(holder, ExtentHolder::Extent | ExtentHolder::Attempt) {
                    broke = true;
                    break;
                }
            }
            if descend {
                self.ast.exprs.children_into(e, &self.ast.lists, &mut pending);
            }
        }
        self.put_walk_stack(pending);
        if !(broke || closure.is_empty() && closure_exprs.is_empty())
            && let Some(ev) = self.body_closure(closure, closure_exprs, holder)
        {
            self.note_extent_miss(None, ev);
        }
    }

    /// Whether the parsed body of function `f`, or of the pattern it was
    /// instantiated from, missed in its body extent (spec/ast.md §18.14.11,
    /// [`Self::act_on_start_body_extent`]).
    fn body_missed(&self, f: DeclId) -> bool {
        let miss = &self.templ.body_miss;
        if miss.is_empty() || !self.kind_of(f).is_function() {
            return false;
        }
        if miss.contains(&self.ast.first(f)) {
            return true;
        }
        let mut pattern = self.ast.function_pattern(f);
        for _ in 0..8 {
            if miss.contains(&self.ast.first(pattern)) {
                return true;
            }
            match self.written_tl_patterns.get(&pattern) {
                Some(&outer) if outer != pattern => pattern = outer,
                _ => break,
            }
        }
        false
    }

    /// Pushes the virtual member functions of the class of type `ty` (an
    /// array's element class) and of its bases: a virtual call on the
    /// constructed object can dispatch to any of them (spec/ast.md
    /// §18.14.11).
    fn push_virtual_members(&self, ty: QualType, out: &mut Vec<DeclId>) {
        let ast = &self.ast;
        let Some(r) = self.subobject_class(ast.types.canonical(ty)) else { return };
        let mut classes = vec![r];
        let mut seen = FxHashSet::default();
        while let Some(c) = classes.pop() {
            let Some(def) = ast.definition(c) else { continue };
            if !seen.insert(ast.first(def))
                || !ast
                    .decls
                    .record(def)
                    .is_some_and(|rec| rec.defn.contains(DefinitionBits::POLYMORPHIC))
            {
                continue;
            }
            out.extend(ast.members(def).filter(|&m| crate::class::is_virtual(ast, m)));
            for b in ast.decls.bases(def, &ast.lists) {
                if let Some(bc) = ast.types.as_record(ast.types.canonical(b.ty)) {
                    classes.push(bc);
                }
            }
        }
    }

    /// The bodies a constant evaluation reaches through the functions
    /// `seeds` its root names whose definitions are not dependent
    /// (spec/ast.md §18.14.11, WP-4641): such a body is the same code for
    /// every argument, but what it reads is the program's. Each function's
    /// body is walked once per evaluation (its first declaration is
    /// memoized for the walk, so a call graph costs its size, cycles
    /// included). A function whose body extent missed charges; so does a
    /// body read the root walk would charge: an unproved unevaluated form
    /// (a builtin trait was evaluated under the body's own extent), a
    /// variable read with an unproved initializer, a call of a function
    /// whose definition is dependent (unless its committed key is
    /// delegated to), an unproved default argument or default member
    /// initializer, and a polymorphic class template specialization's
    /// object. A function it names (called, constructed, destroyed, its
    /// address taken, a constructed polymorphic class's virtual members)
    /// is walked in turn. The walk is bounded by
    /// [`BODY_CLOSURE_BUDGET`] nodes over the whole closure, a property of
    /// the call graph: past it the evaluation charges. Returns the charge.
    #[allow(clippy::too_many_lines, reason = "closed body walk over ExprKind")]
    fn body_closure(
        &mut self,
        seeds: Vec<DeclId>,
        seed_exprs: Vec<ExprId>,
        holder: ExtentHolder,
    ) -> Option<ExtentChargeEvent> {
        let mut seen: FxHashSet<DeclId> = FxHashSet::default();
        let mut work: Vec<DeclId> = Vec::new();
        let mut nodes = 0usize;
        let enqueue =
            |this: &Self, f: DeclId, seen: &mut FxHashSet<DeclId>, work: &mut Vec<DeclId>| {
                if this
                    .ast
                    .decls
                    .function(f)
                    .is_some_and(|x| x.spec.constexpr_kind() != ConstexprKind::None)
                    && seen.insert(this.ast.first(f))
                {
                    work.push(f);
                }
            };
        for f in seeds {
            enqueue(self, f, &mut seen, &mut work);
        }
        let mut exprs: Vec<ExprId> = seed_exprs;
        let mut stmts: Vec<kiln_ast::StmtId> = Vec::new();
        // The seed expressions are walked first, as a body without a
        // function.
        loop {
            while let Some(e) = exprs.pop() {
                nodes += 1;
                if nodes > BODY_CLOSURE_BUDGET {
                    return Some(ExtentChargeEvent::NodeKind);
                }
                let ex = &self.ast.exprs;
                let mut descend = true;
                let mut named: [Option<DeclId>; 2] = [None, None];
                match ex.get(e).kind() {
                    ExprKind::RequiresExpr
                    | ExprKind::CXXNoexceptExpr
                    | ExprKind::UnaryExprOrTypeTraitExpr
                    | ExprKind::ArrayTypeTraitExpr
                    | ExprKind::ExpressionTraitExpr
                    | ExprKind::OffsetOfExpr
                    | ExprKind::CXXTypeidExpr => {
                        descend = false;
                        if !self.unevaluated_operand_is_proven(e, None) {
                            return Some(ExtentChargeEvent::Unevaluated);
                        }
                    }
                    ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                        let decl = ex.decl(e);
                        if self.kind_of(decl).is_function() {
                            named[0] = Some(decl);
                        } else if self.var_partial_selection_charges(decl, holder) {
                            return Some(ExtentChargeEvent::VarInit);
                        } else {
                            match self.var_template_init_account(e, None) {
                                VarInitAccount::Complete => {}
                                VarInitAccount::Delegate(deleg) => {
                                    if !self.record_delegation_on_holder(holder, deleg) {
                                        return Some(ExtentChargeEvent::VarInit);
                                    }
                                }
                                VarInitAccount::Charge => {
                                    return Some(ExtentChargeEvent::VarInit);
                                }
                            }
                        }
                    }
                    ExprKind::CallExpr
                    | ExprKind::CXXMemberCallExpr
                    | ExprKind::CXXOperatorCallExpr
                    | ExprKind::UserDefinedLiteral => named[0] = self.callee_decl(e),
                    ExprKind::CXXConstructExpr
                    | ExprKind::CXXTemporaryObjectExpr
                    | ExprKind::CXXInheritedCtorInitExpr => {
                        let ty = ex.get(e).ty();
                        if self.is_polymorphic_template_spec_type(ty) {
                            return Some(ExtentChargeEvent::FunctionBody);
                        }
                        named[0] = Some(ex.constructor(e));
                        let mut virtuals = Vec::new();
                        self.push_virtual_members(ty, &mut virtuals);
                        for v in virtuals {
                            enqueue(self, v, &mut seen, &mut work);
                        }
                    }
                    ExprKind::CXXBindTemporaryExpr => {
                        if self.is_polymorphic_template_spec_type(ex.get(e).ty()) {
                            return Some(ExtentChargeEvent::FunctionBody);
                        }
                        named[0] = Some(ex.bound_destructor(e));
                    }
                    ExprKind::CXXNewExpr => {
                        named[0] = ex.new_extra(e).operator_new;
                        named[1] = ex.new_extra(e).operator_delete;
                    }
                    ExprKind::CXXDeleteExpr => {
                        named[0] = ex.operator_delete(e);
                        let t = &self.ast.types;
                        named[1] = t
                            .pointee(ex.get(ex.delete_operand(e)).ty())
                            .and_then(|d| self.class_destructor(d));
                    }
                    ExprKind::CXXDefaultArgExpr => {
                        descend = false;
                        if !self.default_arg_is_proved(ex.default_arg_param(e)) {
                            return Some(ExtentChargeEvent::MemberPart);
                        }
                        exprs.extend(self.ast.default_arg_expr(e));
                    }
                    ExprKind::CXXDefaultInitExpr => {
                        descend = false;
                        if self.has_dependent_default_member_init(e) {
                            return Some(ExtentChargeEvent::MemberPart);
                        }
                        exprs.extend(self.ast.default_init_expr(e));
                    }
                    // A class-property or operation trait was evaluated when
                    // the body was formed, under its extent: its read set
                    // charged that extent (WP-5055). Any other trait is an
                    // unevaluated form like those above.
                    ExprKind::TypeTraitExpr => {
                        descend = false;
                        if !trait_reads_extents(ex.type_trait(e))
                            && !self.unevaluated_operand_is_proven(e, None)
                        {
                            return Some(ExtentChargeEvent::Unevaluated);
                        }
                    }
                    // A closure's call operator is walked where it is called.
                    ExprKind::LambdaExpr => descend = false,
                    _ => {}
                }
                for g in named.into_iter().flatten() {
                    if !self.kind_of(g).is_function() {
                        continue;
                    }
                    if self.body_missed(g) {
                        return Some(ExtentChargeEvent::FunctionBody);
                    }
                    if self.has_dependent_constexpr_definition(g) {
                        if let Some(d) = self.collect_constexpr_body_delegation(g)
                            && self.record_delegation_on_holder(holder, d)
                        {
                            continue;
                        }
                        // An instantiated body is concrete: walked like
                        // any other, its instantiation's reads in
                        // `body_miss`. One not instantiated yet is reached
                        // (and charged) by the evaluation.
                        if !self.has_instantiated_body(g) {
                            return Some(ExtentChargeEvent::FunctionBody);
                        }
                    }
                    enqueue(self, g, &mut seen, &mut work);
                }
                if descend {
                    self.ast.exprs.children_into(e, &self.ast.lists, &mut exprs);
                }
            }
            let Some(f) = work.pop() else { break };
            if self.body_missed(f) {
                return Some(ExtentChargeEvent::FunctionBody);
            }
            // A body not instantiated yet (the walk runs before the
            // evaluation does) is its pattern's: not dependent, it names the
            // same functions.
            let def = Some(self.ast.definition(f).unwrap_or(f))
                .filter(|&d| self.ast.decls.function(d).is_some_and(|x| x.body.is_some()))
                .unwrap_or_else(|| {
                    let p = self.ast.function_pattern(f);
                    self.ast.definition(p).unwrap_or(p)
                });
            // An implicitly destroyed subobject's destructor runs too.
            if self.kind_of(def) == DeclKind::CXXDestructor
                && let Some(class) = self.ast.decls.get(def).ctx()
                && let Some(cdef) = self.ast.definition(class)
            {
                let mut dtors = Vec::new();
                for b in self.ast.decls.bases(cdef, &self.ast.lists) {
                    dtors.extend(self.class_destructor(b.ty));
                }
                for m in self.ast.members(cdef) {
                    if self.kind_of(m) == DeclKind::Field
                        && let Some(t) = self.ast.decls.get(m).ty()
                    {
                        dtors.extend(self.class_destructor(t));
                    }
                }
                for d in dtors {
                    enqueue(self, d, &mut seen, &mut work);
                }
            }
            exprs.extend(self.ast.ctor_inits(def).map(|i| i.init));
            stmts.extend(self.ast.decls.function(def).and_then(|x| x.body));
            while let Some(s) = stmts.pop() {
                nodes += 1;
                if nodes > BODY_CLOSURE_BUDGET {
                    return Some(ExtentChargeEvent::NodeKind);
                }
                if !self.body_stmt_parts(s, &mut stmts, &mut exprs, &mut work, &mut seen) {
                    return Some(ExtentChargeEvent::NodeKind);
                }
            }
        }
        None
    }

    /// Whether function `f`, a specialization, has an instantiated body.
    fn has_instantiated_body(&self, f: DeclId) -> bool {
        let def = self.ast.definition(f).unwrap_or(f);
        self.ast.first(self.ast.function_pattern(f)) != self.ast.first(f)
            && self.ast.decls.function(def).is_some_and(|x| x.body.is_some())
    }

    /// The destructor of the class of type `ty` (an array's element class).
    fn class_destructor(&self, ty: QualType) -> Option<DeclId> {
        let r = self.subobject_class(self.ast.types.canonical(ty))?;
        self.ast.definition(r).and_then(|d| self.ast.destructor(d))
    }

    /// The parts of statement `s` of a body [`Self::body_closure`] walks:
    /// its sub-statements, its expressions, a local variable's initializer
    /// and the destructor of its class. `false` for a statement form the
    /// walk does not list (a coroutine, `asm`): the evaluation charges.
    #[allow(clippy::too_many_lines, reason = "closed walk over StmtKind")]
    fn body_stmt_parts(
        &self,
        s: kiln_ast::StmtId,
        stmts: &mut Vec<kiln_ast::StmtId>,
        exprs: &mut Vec<ExprId>,
        work: &mut Vec<DeclId>,
        seen: &mut FxHashSet<DeclId>,
    ) -> bool {
        use kiln_ast::stmt::StmtKind;
        let st = &self.ast.stmts;
        let lists = &self.ast.lists;
        let mut local = |d: Option<DeclId>, exprs: &mut Vec<ExprId>| {
            let Some(d) = d else { return };
            match self.kind_of(d) {
                DeclKind::Var => {
                    exprs.extend(self.ast.decls.var(d).and_then(|v| v.init));
                    if let Some(t) = self.ast.decls.get(d).ty()
                        && let Some(dtor) = self.class_destructor(t)
                        && self
                            .ast
                            .decls
                            .function(dtor)
                            .is_some_and(|x| x.spec.constexpr_kind() != ConstexprKind::None)
                        && seen.insert(self.ast.first(dtor))
                    {
                        work.push(dtor);
                    }
                }
                DeclKind::Binding => exprs.extend(self.ast.decls.binding_expr(d)),
                // A local type, alias, `static_assert` or enumeration was
                // formed (and evaluated) under the body's extent.
                _ => {}
            }
        };
        match st.get(s).kind() {
            StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt => {}
            StmtKind::CompoundStmt => {
                stmts.extend(lists.iter::<kiln_ast::StmtId>(st.compound_body(s)));
            }
            StmtKind::DeclStmt => {
                for d in lists.iter::<DeclId>(st.decl_stmt_decls(s)) {
                    local(Some(d), exprs);
                }
            }
            StmtKind::ExprStmt => exprs.push(st.expr_stmt_expr(s)),
            StmtKind::IfStmt => {
                let i = *st.if_data(s);
                stmts.extend(i.init);
                local(i.cond_var, exprs);
                exprs.extend(i.cond);
                stmts.extend(i.then);
                stmts.extend(i.els);
            }
            StmtKind::SwitchStmt => {
                let w = *st.switch_data(s);
                stmts.extend(w.init);
                local(w.cond_var, exprs);
                exprs.push(w.cond);
                stmts.push(w.body);
            }
            StmtKind::CaseStmt => {
                let c = *st.case_data(s);
                exprs.push(c.lhs);
                exprs.extend(c.rhs);
                stmts.push(c.sub);
            }
            StmtKind::DefaultStmt => stmts.push(st.default_sub(s)),
            StmtKind::LabelStmt | StmtKind::AttributedStmt => stmts.push(st.sub_stmt(s)),
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                let l = *st.loop_data(s);
                stmts.extend(l.init);
                local(l.cond_var, exprs);
                exprs.extend(l.cond);
                exprs.extend(l.inc);
                stmts.extend(l.body);
            }
            StmtKind::CXXForRangeStmt => {
                let r = *st.range_for_data(s);
                stmts.extend(r.init);
                for v in [Some(r.range), r.begin, r.end, Some(r.loop_var)] {
                    local(v, exprs);
                }
                exprs.extend(r.cond);
                exprs.extend(r.inc);
                stmts.push(r.body);
            }
            StmtKind::CXXExpansionStmt => {
                let x = *st.expansion_data(s);
                if !st.expansion_expanded(s) {
                    return false;
                }
                stmts.extend(x.init);
                stmts.extend(
                    lists
                        .iter::<kiln_ast::StmtId>(x.prelude)
                        .chain(lists.iter::<kiln_ast::StmtId>(x.expansions)),
                );
            }
            StmtKind::ReturnStmt => exprs.extend(st.return_value(s)),
            StmtKind::ContractAssertStmt => exprs.push(st.contract_cond(s)),
            StmtKind::CXXTryStmt => {
                stmts.push(st.try_block(s));
                stmts.extend(lists.iter::<kiln_ast::StmtId>(st.try_handlers(s)));
            }
            StmtKind::CXXCatchStmt => stmts.push(st.catch_block(s)),
            StmtKind::IndirectGotoStmt
            | StmtKind::CoreturnStmt
            | StmtKind::CoroutineBodyStmt
            | StmtKind::GCCAsmStmt => return false,
        }
        true
    }

    /// How a key or extent accounts for the read of variable/enumerator `e`
    /// (H5, §18.14.11, WP-5026).
    fn var_template_init_account(&self, e: ExprId, key_args: Option<ArgListId>) -> VarInitAccount {
        let var = self.ast.exprs.decl(e);
        if let Some((_, info)) = self.ast.spec_info(var) {
            if self.kind_of(var) != DeclKind::Var || info.kind == SpecKind::ExplicitSpecialization {
                return VarInitAccount::Complete;
            }
            let pattern = self.var_pattern_def(var).unwrap_or(info.from);
            let source = self.written_var_initializer(pattern);
            let concrete = self.written_var_initializer(var);
            // Amended H4 (WP-5026 r2): the initializer proves the value only
            // when the initialized object's type is not dependent either.
            let object_unproved = self.dependent_object_init_unproved(var, 0);
            if !object_unproved
                && source.map_or(concrete.is_none(), |init| !self.expr_is_value_dependent(init))
            {
                return VarInitAccount::Complete;
            }
            if !object_unproved
                && let Some(key_args) = key_args
                && let Some((source, concrete)) = source.zip(concrete)
            {
                if let Some(delegation) = self.initializer_concept_account(source, concrete) {
                    return VarInitAccount::Delegate(delegation);
                }
                if info.from_args.is_none()
                    && self.ast.templates.partials_of(self.ast.first(info.template)).is_empty()
                    && self.initializer_is_pure_own_expr(info.template, key_args, source, concrete)
                {
                    return VarInitAccount::Complete;
                }
            }
            if let Some(delegation) = self.collect_var_init_delegation(var) {
                return VarInitAccount::Delegate(delegation);
            }
            return VarInitAccount::Charge;
        }
        // Static data member or enumerator of a class specialization (or plain variable).
        if !self.has_dependent_initializer(var) {
            return VarInitAccount::Complete;
        }
        if let Some(pattern) = self.ast.instantiated_from(var)
            && let Some((source, concrete)) =
                self.written_var_initializer(pattern).zip(self.written_var_initializer(var))
            && let Some(delegation) = self.initializer_concept_account(source, concrete)
            && self
                .ast
                .written_refs
                .subst_key_of(
                    delegation.kind,
                    delegation.template,
                    delegation.args,
                    delegation.extra,
                )
                .is_some()
        {
            return VarInitAccount::Delegate(delegation);
        }
        if let Some(delegation) = self.collect_var_init_delegation(var) {
            return VarInitAccount::Delegate(delegation);
        }
        VarInitAccount::Charge
    }

    fn written_var_initializer(&self, var: DeclId) -> Option<ExprId> {
        self.ast
            .redecls_of(var)
            .find_map(|d| self.ast.decls.var(d)?.init.map(|e| self.ignore_paren_full_imp_casts(e)))
    }

    /// Follow direct forwarding expressions only as far as they establish
    /// a link to an existing Satisfaction identity. More general evaluation
    /// can need lookup outside both keys.
    fn initializer_concept_account(
        &self,
        mut source: ExprId,
        mut concrete: ExprId,
    ) -> Option<SubstDelegation> {
        let mut seen = FxHashSet::default();
        loop {
            if self.ast.exprs.get(source).kind() == ExprKind::ConceptSpecializationExpr {
                return self.direct_initializer_concept_account(source, concrete);
            }
            let var = self.forwarded_initializer_var(source, concrete)?;
            if !seen.insert(self.ast.first(var)) {
                return None;
            }
            let pattern = self.var_pattern_def(var).or_else(|| self.ast.instantiated_from(var))?;
            source = self.written_var_initializer(pattern)?;
            concrete = self.written_var_initializer(var)?;
        }
    }

    /// A forwarded id names a variable template by its definition-time
    /// binding, or a static member of a directly named class template's
    /// own specialization. Prove the forwarding template-id has no
    /// dependent selection or argument conversion outside the linked key.
    fn forwarded_initializer_var(&self, source: ExprId, concrete: ExprId) -> Option<DeclId> {
        let ast = &self.ast;
        if ast.exprs.get(concrete).kind() != ExprKind::DeclRefExpr {
            return None;
        }
        let var = ast.exprs.decl(concrete);
        if self.kind_of(var) != DeclKind::Var {
            return None;
        }
        let written = ast.exprs.get(source);
        let (info, args) = match written.kind() {
            ExprKind::UnresolvedLookupExpr
                if written.aux() == 0
                    && !ast.templates.expr_nns.get(source).is_some_and(|&q| {
                        ast.types.nns_flags(q).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                    }) =>
            {
                let (_, info) = ast.spec_info(var)?;
                let mut candidates = ast.lists.iter::<DeclId>(ListId::new(written.b()));
                if ast.first(ast.strip_shadow(candidates.next()?)) != ast.first(info.template)
                    || candidates
                        .any(|d| ast.first(ast.strip_shadow(d)) != ast.first(info.template))
                {
                    return None;
                }
                (info, *ast.templates.expr_targs.get(source)?)
            }
            ExprKind::DependentScopeDeclRefExpr => {
                let nns = NnsId::from_raw(written.a())?;
                let Nns::Type { ty, prefix, .. } = ast.types.nns_view(nns) else { return None };
                if prefix.is_some_and(|q| {
                    ast.types.nns_flags(q).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                }) || ast.templates.expr_targs.get(source).is_some()
                {
                    return None;
                }
                let TypeView::TemplateSpecialization { name, args, alias: false, .. } =
                    ast.types.view(ty.ty())
                else {
                    return None;
                };
                let (_, info) = ast.spec_info(ast.first(ast.decls.get(var).ctx()?))?;
                if ast.types.template_decl(name).map(|d| ast.first(d))
                    != Some(ast.first(info.template))
                {
                    return None;
                }
                (info, args)
            }
            _ => return None,
        };
        let template = ast.first(info.template);
        let t = ast.template_info(template)?;
        let params = ast.templates.param_list(t.params).params;
        if info.kind == SpecKind::ExplicitSpecialization
            || info.from_args.is_some()
            || !ast.templates.partials_of(template).is_empty()
            || t.constraint.is_some()
            || ast
                .lists
                .iter::<DeclId>(params)
                .any(|p| ast.template_parm(p).is_some_and(|p| p.constraint.is_some()))
            || !self.initializer_has_plain_type_args(params, args)
        {
            return None;
        }
        Some(var)
    }

    /// Pure constant expressions built from the variable template's own
    /// parameters (identity/category type traits, fixed-layout `sizeof`/
    /// `alignof`, literals, and builtin operators) cannot perform dependent
    /// lookup outside the Satisfaction key.
    fn initializer_is_pure_own_expr(
        &self,
        template: DeclId,
        key_args: ArgListId,
        source: ExprId,
        concrete: ExprId,
    ) -> bool {
        let Some(info) = self.ast.template_info(template) else { return false };
        let params = self.ast.templates.param_list(info.params).params;
        self.is_pure_dependent_value_expr(source, Some(concrete), Some((params, key_args)), 0, None)
    }

    fn strip_pure_value_wrappers(&self, mut e: ExprId, allow_dependent: bool) -> ExprId {
        let ex = &self.ast.exprs;
        for _ in 0..64 {
            match ex.get(e).kind() {
                ExprKind::ParenExpr | ExprKind::ExprWithCleanups | ExprKind::ConstantExpr => {
                    e = ex.operand(e);
                }
                ExprKind::ImplicitCastExpr
                    if is_safe_builtin_cast(ex.cast_kind(e), allow_dependent) =>
                {
                    e = ex.operand(e);
                }
                _ => break,
            }
        }
        e
    }

    /// Whether `ty` is a non-dependent type that cannot trigger overloaded
    /// operator lookup (`[over.match.oper]/1`: neither a class nor an
    /// enumeration).
    fn type_cannot_use_overloaded_operator(&self, ty: QualType) -> bool {
        if self.is_dependent_type(ty) {
            return false;
        }
        let ast = &self.ast;
        let canon = ast.types.canonical(ty);
        let inner = match ast.types.view(canon.ty()) {
            TypeView::LValueRef(t) | TypeView::RValueRef(t) => ast.types.canonical(t),
            _ => canon,
        };
        !matches!(
            ast.types.view(inner.ty()),
            TypeView::Record(_) | TypeView::Enum(_) | TypeView::Invalid
        )
    }

    /// Whether a concrete operator operand cannot trigger overloaded operator
    /// lookup (`[over.match.oper]/1`) or a user-defined conversion, checking `e`
    /// and every inner operand reached through safe builtin implicit
    /// conversions and transparent wrappers.
    fn operator_operand_cannot_use_overload(&self, mut e: ExprId) -> bool {
        let ex = &self.ast.exprs;
        for _ in 0..64 {
            if !self.type_cannot_use_overloaded_operator(ex.get(e).ty()) {
                return false;
            }
            match ex.get(e).kind() {
                ExprKind::ParenExpr | ExprKind::ExprWithCleanups | ExprKind::ConstantExpr => {
                    e = ex.operand(e);
                }
                ExprKind::ImplicitCastExpr => {
                    if !is_safe_builtin_cast(ex.cast_kind(e), false) {
                        return false;
                    }
                    e = ex.operand(e);
                }
                _ => return true,
            }
        }
        false
    }

    /// Whether the value of `sizeof` / `alignof` / `__datasizeof` applied
    /// to `ty` is fixed without instantiating a template record. Both read
    /// the referenced type of a reference ([expr.sizeof]/2,
    /// [expr.alignof]/3), so a top-level reference is stripped; an
    /// `_Atomic` type's layout is its value type's ([`Self::type_has_fixed_layout`]).
    fn size_operand_has_fixed_layout(&self, ty: QualType) -> bool {
        let ast = &self.ast;
        let canon = ast.types.canonical(ty);
        let referenced = match ast.types.view(canon.ty()) {
            TypeView::LValueRef(t) | TypeView::RValueRef(t) => t,
            _ => canon,
        };
        self.type_has_fixed_layout(referenced, &mut FxHashSet::default(), 0)
    }

    /// Whether `ty` has a layout fixed without instantiating a template
    /// record. A reference member is pointer-sized; an `_Atomic` type has
    /// its value type's layout.
    fn type_has_fixed_layout(
        &self,
        ty: QualType,
        seen: &mut FxHashSet<DeclId>,
        depth: u32,
    ) -> bool {
        if depth > 16 {
            return false;
        }
        let ast = &self.ast;
        let canon = ast.types.canonical(ty);
        match ast.types.view(canon.ty()) {
            TypeView::Builtin(_)
            | TypeView::BitInt { .. }
            | TypeView::Pointer(_)
            | TypeView::LValueRef(_)
            | TypeView::RValueRef(_)
            | TypeView::MemberPointer { .. }
            | TypeView::Complex(_)
            | TypeView::Vector { .. } => true,
            TypeView::Atomic(t) => self.type_has_fixed_layout(t, seen, depth + 1),
            TypeView::ConstantArray(a) => self.type_has_fixed_layout(a.elem, seen, depth + 1),
            TypeView::Enum(d) => ast.instantiated_from(d).is_none(),
            TypeView::Record(d) => {
                if ast.spec_info(d).is_some() || ast.instantiated_from(d).is_some() {
                    return false;
                }
                let Some(def) = ast.definition(d) else { return false };
                if !seen.insert(def) {
                    return true;
                }
                let bases_ok = ast
                    .decls
                    .bases(def, &ast.lists)
                    .all(|b| self.type_has_fixed_layout(b.ty, seen, depth + 1));
                bases_ok
                    && ast.members(def).all(|m| {
                        self.kind_of(m) != DeclKind::Field
                            || ast
                                .decls
                                .get(m)
                                .ty()
                                .is_some_and(|fty| self.type_has_fixed_layout(fty, seen, depth + 1))
                    })
            }
            _ => false,
        }
    }

    fn pure_type_param_matches(
        &self,
        src_ty: QualType,
        conc_ty: QualType,
        own_params: Option<(ListId, ArgListId)>,
    ) -> bool {
        let ast = &self.ast;
        if let Some((params, key_args)) = own_params {
            let src_ok = src_ty.quals_bits() == 0
                && matches!(ast.types.view(src_ty.ty()), TypeView::TemplateTypeParm(d)
                    if !self.is_pack_decl(d) && ast.lists.iter::<DeclId>(params).any(|p| p == d));
            if !src_ok {
                return false;
            }
            let conc_canon = ast.types.canonical(conc_ty);
            ast.types.args(key_args).iter().any(
                |a| matches!(a.view(), ArgView::Type(t) if ast.types.canonical(t) == conc_canon),
            )
        } else {
            !self.is_instantiation_dependent_type(src_ty)
                || matches!(
                    ast.types.view(src_ty.ty()),
                    TypeView::TemplateTypeParm(d) if !self.is_pack_decl(d)
                )
                || matches!(
                    ast.types.view(src_ty.ty()),
                    TypeView::CanonTemplateTypeParm { pack: false, .. }
                )
        }
    }

    /// Whether evaluating `source` (substituted to `concrete`) cannot perform
    /// dependent lookup, call a dependent constexpr function, or instantiate a
    /// template record to determine layout.
    #[allow(
        clippy::too_many_lines,
        reason = "dispatches all pure dependent value expression kinds plus closed R1/R2 proof rules"
    )]
    fn is_pure_dependent_value_expr(
        &self,
        source: ExprId,
        concrete: Option<ExprId>,
        own_params: Option<(ListId, ArgListId)>,
        depth: u32,
        closed: Option<usize>,
    ) -> bool {
        if depth > 32 {
            return false;
        }
        let ast = &self.ast;
        let ex = &ast.exprs;
        let source = self.strip_pure_value_wrappers(source, true);
        let concrete = concrete.map(|c| self.strip_pure_value_wrappers(c, false));
        let sk = ex.get(source).kind();
        match sk {
            ExprKind::IntegerLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CharacterLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::StringLiteral => concrete.is_none_or(|c| ex.get(c).kind() == sk),
            ExprKind::DeclRefExpr => self.is_pure_decl_ref_value(source, concrete, own_params),
            ExprKind::SizeOfPackExpr => {
                own_params.is_none()
                    && concrete.is_some_and(|c| {
                        matches!(
                            ex.get(c).kind(),
                            ExprKind::SizeOfPackExpr | ExprKind::IntegerLiteral
                        )
                    })
            }
            ExprKind::UnaryExprOrTypeTraitExpr => concrete.is_some_and(|c| {
                self.is_pure_size_or_align_trait(source, c, own_params)
                    || closed.is_some_and(|ks| self.is_closed_r1_sizeof_probe(source, c, ks))
            }),
            ExprKind::CXXNoexceptExpr => concrete
                .zip(closed)
                .is_some_and(|(c, ks)| self.is_closed_r2_noexcept_functor_call(source, c, ks)),
            ExprKind::TypeTraitExpr => concrete.is_some_and(|c| {
                self.is_pure_builtin_type_trait(source, c, own_params)
                    || closed.is_some_and(|ks| self.is_closed_trait_under_scope(source, c, ks))
            }),
            ExprKind::UnaryOperator => {
                let Some(c) = concrete else { return false };
                if ex.get(c).kind() != ExprKind::UnaryOperator {
                    return false;
                }
                let op = ex.unary_op(c);
                let c_op = ex.operand(c);
                ex.unary_op(source) == op
                    && op != UnaryOp::Coawait
                    && self.operator_operand_cannot_use_overload(c_op)
                    && self.is_pure_dependent_value_expr(
                        ex.operand(source),
                        Some(c_op),
                        own_params,
                        depth + 1,
                        closed,
                    )
            }
            ExprKind::BinaryOperator => {
                let Some(c) = concrete else { return false };
                if ex.get(c).kind() != ExprKind::BinaryOperator {
                    return false;
                }
                let op = ex.binary_op(c);
                if ex.binary_op(source) != op || op == BinaryOp::Cmp {
                    return false;
                }
                let [sl, sr] = ex.operands(source);
                let [cl, cr] = ex.operands(c);
                self.operator_operand_cannot_use_overload(cl)
                    && self.operator_operand_cannot_use_overload(cr)
                    && self.is_pure_dependent_value_expr(
                        sl,
                        Some(cl),
                        own_params,
                        depth + 1,
                        closed,
                    )
                    && self.is_pure_dependent_value_expr(
                        sr,
                        Some(cr),
                        own_params,
                        depth + 1,
                        closed,
                    )
            }
            ExprKind::ConditionalOperator => {
                let Some(c) = concrete else { return false };
                if ex.get(c).kind() != ExprKind::ConditionalOperator {
                    return false;
                }
                let s_children = ex.children(source, &self.ast.lists);
                let c_children = ex.children(c, &self.ast.lists);
                s_children.len() == 3
                    && c_children.len() == 3
                    && s_children.into_iter().zip(c_children).all(|(se, ce)| {
                        self.operator_operand_cannot_use_overload(ce)
                            && self.is_pure_dependent_value_expr(
                                se,
                                Some(ce),
                                own_params,
                                depth + 1,
                                closed,
                            )
                    })
            }
            ExprKind::CStyleCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXFunctionalCastExpr => concrete.is_some_and(|c| {
                self.is_pure_explicit_cast_expr(source, c, sk, own_params, depth, closed)
            }),
            _ => false,
        }
    }

    fn is_pure_explicit_cast_expr(
        &self,
        source: ExprId,
        concrete: ExprId,
        kind: ExprKind,
        own_params: Option<(ListId, ArgListId)>,
        depth: u32,
        closed: Option<usize>,
    ) -> bool {
        let ex = &self.ast.exprs;
        if ex.get(concrete).kind() != kind || !is_safe_builtin_cast(ex.cast_kind(concrete), false) {
            return false;
        }
        let src_ty = ex.cast_written_type(source).unwrap_or_else(|| ex.get(source).ty());
        let conc_ty = ex.get(concrete).ty();
        (self.pure_type_param_matches(src_ty, conc_ty, own_params)
            || (own_params.is_none() && self.is_owner_typedef_cast_target(src_ty, conc_ty)))
            && self.is_pure_dependent_value_expr(
                ex.operand(source),
                Some(ex.operand(concrete)),
                own_params,
                depth + 1,
                closed,
            )
    }

    /// Rule R3 (WP-5061, spec/ast.md §18.14.11): an explicit cast whose
    /// written type is a member typedef `M` of a class template pattern and
    /// whose concrete type is `M'`, the member typedef of a concrete class
    /// instantiated from `M`, with an arithmetic canonical type. The cast is
    /// a builtin conversion to a type the class specialization fixed when it
    /// instantiated `M'` (P2), provided that substitution is recorded
    /// ([`Self::owner_typedef_recorded`]).
    fn is_owner_typedef_cast_target(&self, src_ty: QualType, conc_ty: QualType) -> bool {
        let ast = &self.ast;
        if src_ty.quals_bits() != 0 || conc_ty.quals_bits() != 0 {
            return false;
        }
        let TypeView::Typedef { decl: m, .. } = ast.types.view(src_ty.ty()) else { return false };
        let TypeView::Typedef { decl: mc, .. } = ast.types.view(conc_ty.ty()) else {
            return false;
        };
        ast.types.is_arithmetic(ast.types.canonical(conc_ty))
            && self.owner_typedef_recorded(&std::cell::Cell::new(0), m, mc, 0)
    }

    /// Whether concrete member typedef `mc` is the instantiation of pattern
    /// member typedef `m` and that substitution is recorded (WP-5061 R3):
    /// a closed grammar over `m`'s written type ([`Self::typedef_type_recorded`]).
    /// A typedef that is not a direct member of a class, a member of a
    /// dependent context, or a walk past [`R3_DEPTH_LIMIT`] or [`R3_STEP_LIMIT`]
    /// is `false`.
    fn owner_typedef_recorded(
        &self,
        b: &std::cell::Cell<u32>,
        m: DeclId,
        mc: DeclId,
        depth: u32,
    ) -> bool {
        let ast = &self.ast;
        if !r3_tick(b, depth)
            || !matches!(self.kind_of(m), DeclKind::Typedef | DeclKind::TypeAlias)
            || self.kind_of(mc) != self.kind_of(m)
            || ast.described_template(m).is_some()
            || ast.instantiated_from(mc) != Some(m)
            || ast.decls.get(mc).has(DeclFlags::DEPENDENT_CTX)
        {
            return false;
        }
        let (Some(p), Some(c)) = (ast.decls.get(m).ctx(), ast.decls.get(mc).ctx()) else {
            return false;
        };
        if !matches!(
            self.kind_of(p),
            DeclKind::CXXRecord | DeclKind::ClassTemplatePartialSpecialization
        ) || self.kind_of(c) != DeclKind::CXXRecord
        {
            return false;
        }
        let (Some(w), Some(x)) = (ast.decls.typedef(m), ast.decls.typedef(mc)) else {
            return false;
        };
        self.typedef_type_recorded(b, w.underlying, Some(x.underlying), (p, c), depth + 1)
    }

    /// Closed grammar of WP-5061 R3 over written type `w` of a member
    /// typedef of pattern class `pc.0`, paired with its substituted type `x`
    /// in concrete class `pc.1` where the concrete counterpart sits at a
    /// fixed position (`None` where it does not). Accepted: a non-dependent
    /// type; a non-pack template type parameter; another member typedef of
    /// `pc.0` or an enclosing class, recursively, with its instantiation in
    /// the paired concrete class ([`Self::owner_member_instance`]); a class
    /// template-id whose arguments pass; an alias template-id only where
    /// paired, with a complete Alias key for the concrete arguments
    /// ([`Self::alias_key_complete`]); a dependent member name `typename Q::n`
    /// only where paired, read back as a member typedef of the class `Q`
    /// names ([`Self::dependent_member_recorded`]); `typename Q::template
    /// t<A...>` only where paired, as a member alias template with a
    /// complete Alias key ([`Self::dependent_member_alias_recorded`]); and
    /// `Elaborated` with at most a namespace qualifier, `Paren`, pointers and
    /// references around those. Every other form is `false`.
    #[allow(clippy::too_many_lines, reason = "one arm per form of the closed grammar")]
    fn typedef_type_recorded(
        &self,
        b: &std::cell::Cell<u32>,
        w: QualType,
        x: Option<QualType>,
        pc: (DeclId, DeclId),
        depth: u32,
    ) -> bool {
        let ast = &self.ast;
        if !r3_tick(b, depth) {
            return false;
        }
        if !self.is_instantiation_dependent_type(w) {
            return true;
        }
        let xv = x.map(|x| ast.types.view(x.ty()));
        match ast.types.view(w.ty()) {
            TypeView::TemplateTypeParm(d) => !self.is_pack_decl(d),
            TypeView::Typedef { decl: m2, .. } => {
                let mc2 = match xv {
                    Some(TypeView::Typedef { decl, .. }) => Some(decl),
                    _ => self.owner_member_instance(m2, pc),
                };
                mc2.is_some_and(|mc2| self.owner_typedef_recorded(b, m2, mc2, depth + 1))
            }
            TypeView::TemplateSpecialization { name, args, alias, .. } => {
                let Some(tmpl) = ast.types.template_decl(name).map(|d| ast.first(d)) else {
                    return false;
                };
                let paired = match xv {
                    Some(TypeView::TemplateSpecialization {
                        name: xn,
                        args: xa,
                        alias: xal,
                        ..
                    }) if xal == alias
                        && ast.types.template_decl(xn).map(|d| ast.first(d)) == Some(tmpl) =>
                    {
                        Some(xa)
                    }
                    _ => None,
                };
                if alias {
                    let (Some(xa), Some(x)) = (paired, x) else { return false };
                    // The alias type keeps its arguments as written; its
                    // identity is the converted list, defaults filled in.
                    let full = ast.types.alias_converted(x.ty(), xa);
                    self.kind_of(tmpl) == DeclKind::TypeAliasTemplate
                        && self.alias_key_complete(tmpl, full)
                        && self.template_args_recorded(
                            b,
                            tmpl,
                            args,
                            Some(xa),
                            Some(full),
                            pc,
                            depth + 1,
                        )
                } else {
                    // The class type may keep its arguments as written;
                    // the specialization it denotes has them all.
                    let full = x.and_then(|x| self.r3_specialization_args(x, tmpl));
                    self.kind_of(tmpl) == DeclKind::ClassTemplate
                        && self.template_args_recorded(b, tmpl, args, paired, full, pc, depth + 1)
                }
            }
            TypeView::DependentName { nns, name, .. } => {
                x.is_some_and(|x| self.dependent_member_recorded(b, nns, name, x, pc, depth + 1))
            }
            TypeView::DependentTemplateSpecialization { nns, name, args, .. } => {
                x.is_some_and(|x| {
                    self.dependent_member_alias_recorded(b, nns, name, args, x, pc, depth + 1)
                })
            }
            TypeView::Elaborated { nns, named, .. }
                if nns.is_none_or(|n| self.is_namespace_only_nns(n, 0)) =>
            {
                let xn = match xv {
                    Some(TypeView::Elaborated { named, .. }) => Some(named),
                    _ => x,
                };
                self.typedef_type_recorded(b, named, xn, pc, depth + 1)
            }
            TypeView::Paren(inner) => {
                let xi = match xv {
                    Some(TypeView::Paren(i)) => Some(i),
                    _ => None,
                };
                self.typedef_type_recorded(b, inner, xi, pc, depth + 1)
            }
            TypeView::Pointer(inner) => {
                let xi = match xv {
                    Some(TypeView::Pointer(i)) => Some(i),
                    _ => None,
                };
                self.typedef_type_recorded(b, inner, xi, pc, depth + 1)
            }
            TypeView::LValueRef(inner) => {
                let xi = match xv {
                    Some(TypeView::LValueRef(i)) => Some(i),
                    _ => None,
                };
                self.typedef_type_recorded(b, inner, xi, pc, depth + 1)
            }
            TypeView::RValueRef(inner) => {
                let xi = match xv {
                    Some(TypeView::RValueRef(i)) => Some(i),
                    _ => None,
                };
                self.typedef_type_recorded(b, inner, xi, pc, depth + 1)
            }
            _ => false,
        }
    }

    /// The pattern/concrete class pairs of R3 from `pc` outwards: `pc`
    /// itself, then each enclosing pair `(ctx(p), ctx(c))` while `c`'s
    /// enclosing class is a concrete class instantiated from `p`'s enclosing
    /// class (a member class of a class template). At most 8 levels.
    fn enclosing_pairs(&self, pc: (DeclId, DeclId)) -> Vec<(DeclId, DeclId)> {
        let ast = &self.ast;
        let mut out = vec![pc];
        let (mut p, mut c) = pc;
        for _ in 0..8 {
            let (Some(p2), Some(c2)) = (ast.decls.get(p).ctx(), ast.decls.get(c).ctx()) else {
                break;
            };
            if self.kind_of(p2) != DeclKind::CXXRecord
                || self.kind_of(c2) != DeclKind::CXXRecord
                || ast.decls.get(c2).has(DeclFlags::DEPENDENT_CTX)
                || ast.instantiated_from(c2) != Some(p2)
            {
                break;
            }
            (p, c) = (p2, c2);
            out.push((p, c));
        }
        out
    }

    /// The member of concrete class `c` instantiated from member `m` of
    /// pattern class `p`, for the pair `(p, c)` of `pc` or an enclosing pair
    /// ([`Self::enclosing_pairs`]) whose pattern class declares `m` (`None`
    /// otherwise).
    fn owner_member_instance(&self, m: DeclId, pc: (DeclId, DeclId)) -> Option<DeclId> {
        let ast = &self.ast;
        let owner = ast.decls.get(m).ctx()?;
        let (_, c) = self.enclosing_pairs(pc).into_iter().find(|&(p, _)| p == owner)?;
        ast.members(c).find(|&d| ast.instantiated_from(d) == Some(m))
    }

    /// WP-5061 R3 for a dependent member name `typename Q::n` (qualifier
    /// `nns`) whose substituted type `x` sits at a fixed position: `x`,
    /// through `Elaborated` sugar, is a member typedef `f` named `n` of a class `K`
    /// (not a dependent context) and `Q` names `K` itself
    /// ([`Self::qualifier_names_class`]), so `n` was found directly in the
    /// class the qualifier names, not through a base clause or an alias; and
    /// `f`'s own substitution passes ([`Self::member_typedef_recorded`]).
    fn dependent_member_recorded(
        &self,
        b: &std::cell::Cell<u32>,
        nns: NnsId,
        name: Symbol,
        x: QualType,
        pc: (DeclId, DeclId),
        depth: u32,
    ) -> bool {
        let ast = &self.ast;
        let mut x = x;
        for _ in 0..8 {
            match ast.types.view(x.ty()) {
                TypeView::Elaborated { named, .. } => x = named,
                _ => break,
            }
        }
        let TypeView::Typedef { decl: f, .. } = ast.types.view(x.ty()) else { return false };
        if !matches!(self.kind_of(f), DeclKind::Typedef | DeclKind::TypeAlias)
            || ast.described_template(f).is_some()
            || ast.decls.get(f).has(DeclFlags::DEPENDENT_CTX)
        {
            return false;
        }
        if ast.decls.get(f).name() != DeclName::ident(name) {
            return false;
        }
        let Some(k) = ast.decls.get(f).ctx() else { return false };
        self.kind_of(k) == DeclKind::CXXRecord
            && self.nns_names_class(b, nns, k, pc, depth + 1)
            && self.member_typedef_recorded(b, f, depth + 1)
    }

    /// WP-5061 R3 for `typename Q::template t<A...>` used as a type, whose
    /// substituted type `x` sits at a fixed position: `x`, through
    /// `Elaborated` sugar, is the alias template-id of a member alias
    /// template named `t` of a class `K` that `Q` names itself
    /// ([`Self::nns_names_class`]), with a complete Alias key for the
    /// concrete arguments ([`Self::alias_key_complete`]) and arguments that
    /// pass ([`Self::template_args_recorded`]).
    #[allow(clippy::too_many_arguments, reason = "R3 walk state plus the written template-id")]
    fn dependent_member_alias_recorded(
        &self,
        b: &std::cell::Cell<u32>,
        nns: NnsId,
        name: Symbol,
        args: ArgListId,
        x: QualType,
        pc: (DeclId, DeclId),
        depth: u32,
    ) -> bool {
        let ast = &self.ast;
        let mut x = x;
        for _ in 0..8 {
            match ast.types.view(x.ty()) {
                TypeView::Elaborated { named, .. } => x = named,
                _ => break,
            }
        }
        let TypeView::TemplateSpecialization { name: xn, args: xa, alias: true, .. } =
            ast.types.view(x.ty())
        else {
            return false;
        };
        let Some(t) = ast.types.template_decl(xn) else { return false };
        let Some(k) = ast.decls.get(t).ctx() else { return false };
        self.kind_of(t) == DeclKind::TypeAliasTemplate
            && ast.decls.get(t).name() == DeclName::ident(name)
            && self.kind_of(k) == DeclKind::CXXRecord
            && !ast.decls.get(k).has(DeclFlags::DEPENDENT_CTX)
            && self.nns_names_class(b, nns, k, pc, depth + 1)
            && self.alias_key_complete(ast.first(t), ast.types.alias_converted(x.ty(), xa))
            && self.template_args_recorded(
                b,
                ast.first(t),
                args,
                Some(xa),
                Some(ast.types.alias_converted(x.ty(), xa)),
                pc,
                depth + 1,
            )
    }

    /// The member typedef `f` of another class specialization, reached by
    /// R3, has its own substitution recorded by the same grammar: written
    /// directly (no pattern) it substituted nothing; instantiated from
    /// pattern member `m`, `m`'s written type must pass
    /// [`Self::owner_typedef_recorded`] against `f`'s class.
    fn member_typedef_recorded(&self, b: &std::cell::Cell<u32>, f: DeclId, depth: u32) -> bool {
        match self.ast.instantiated_from(f).filter(|&m| m != f) {
            None => true,
            Some(m) => self.owner_typedef_recorded(b, m, f, depth),
        }
    }

    /// A dependent qualifier `nns` that is one type component (after a
    /// non-dependent namespace prefix at most) naming class `k`.
    fn nns_names_class(
        &self,
        b: &std::cell::Cell<u32>,
        nns: NnsId,
        k: DeclId,
        pc: (DeclId, DeclId),
        depth: u32,
    ) -> bool {
        let ast = &self.ast;
        let Nns::Type { prefix, ty, .. } = ast.types.nns_view(nns) else { return false };
        // A dependent prefix is accepted only as the qualifier's own
        // `Q2::` of `Q2::template t<...>` / `typename Q2::t`, which
        // `qualifier_names_class` checks names `k`'s enclosing class.
        let own_nns = match ast.types.view(ty.ty()) {
            TypeView::DependentTemplateSpecialization { nns, .. }
            | TypeView::DependentName { nns, .. } => Some(nns),
            _ => None,
        };
        prefix.is_none_or(|p| {
            own_nns == Some(p)
                || !ast.types.nns_flags(p).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
        }) && self.qualifier_names_class(b, ty, k, pc, depth + 1)
    }

    /// Whether written qualifier type `q` (in a member typedef of pattern
    /// class `pc.0`) names concrete class `k` in `pc.1`, read back from `k`
    /// at a fixed position for each form (WP-5061 R3): a template type
    /// parameter whose concrete argument is `k` itself (lookup found `n`
    /// directly in the argument's class, not in one of its bases); another member typedef of
    /// `pc.0` whose instantiation is recorded and is canonically `k`; a class
    /// template-id whose template is `k`'s; `Q2::template t<...>` or
    /// `typename Q2::t` where `k` is named `t` and `Q2` names `k`'s enclosing
    /// class. `k` must not rest on a partial match with a miss: neither
    /// the accepted partial's key nor any rejected partial's committed key
    /// ([`Self::any_partial_match_has_miss`]). Anything else
    /// (including an alias template-id) is `false`.
    fn qualifier_names_class(
        &self,
        b: &std::cell::Cell<u32>,
        q: QualType,
        k: DeclId,
        pc: (DeclId, DeclId),
        depth: u32,
    ) -> bool {
        let ast = &self.ast;
        if !r3_tick(b, depth)
            || ast.decls.get(k).has(DeclFlags::DEPENDENT_CTX)
            || self.collect_accepted_partial_delegation(k, &mut Vec::new()).is_err()
            || self.any_partial_match_has_miss(k)
        {
            return false;
        }
        let k_template = || ast.spec_info(k).map(|(_, info)| ast.first(info.template));
        let spec_args = || ast.spec_info(k).map(|(_, info)| info.args);
        if !self.is_instantiation_dependent_type(q) {
            return ast.types.as_record(ast.types.canonical(q)).map(|r| ast.first(r))
                == Some(ast.first(k));
        }
        match ast.types.view(q.ty()) {
            TypeView::TemplateTypeParm(d) => self.own_type_param_arg(d, pc).is_some_and(|t| {
                ast.types.as_record(ast.types.canonical(t)).map(|r| ast.first(r))
                    == Some(ast.first(k))
            }),
            TypeView::Typedef { decl: m2, .. } => {
                self.owner_member_instance(m2, pc).is_some_and(|mc2| {
                    self.owner_typedef_recorded(b, m2, mc2, depth + 1)
                        && ast
                            .decls
                            .typedef(mc2)
                            .and_then(|t| ast.types.as_record(ast.types.canonical(t.underlying)))
                            .map(|r| ast.first(r))
                            == Some(ast.first(k))
                })
            }
            TypeView::TemplateSpecialization { name, args, alias: false, .. } => {
                let Some(tmpl) = ast.types.template_decl(name).map(|d| ast.first(d)) else {
                    return false;
                };
                self.kind_of(tmpl) == DeclKind::ClassTemplate
                    && k_template() == Some(tmpl)
                    && self.template_args_recorded(
                        b,
                        tmpl,
                        args,
                        spec_args(),
                        spec_args(),
                        pc,
                        depth + 1,
                    )
            }
            TypeView::DependentTemplateSpecialization { nns, name, args, .. } => {
                let Some(t) = k_template() else { return false };
                ast.decls.get(t).name() == DeclName::ident(name)
                    && ast.decls.get(k).ctx().is_some_and(|k2| {
                        self.kind_of(k2) == DeclKind::CXXRecord
                            && self.nns_names_class(b, nns, k2, pc, depth + 1)
                    })
                    && self.template_args_recorded(
                        b,
                        t,
                        args,
                        spec_args(),
                        spec_args(),
                        pc,
                        depth + 1,
                    )
            }
            TypeView::DependentName { nns, name, .. } => {
                ast.decls.get(k).name() == DeclName::ident(name)
                    && ast.decls.get(k).ctx().is_some_and(|k2| {
                        self.kind_of(k2) == DeclKind::CXXRecord
                            && self.nns_names_class(b, nns, k2, pc, depth + 1)
                    })
            }
            _ => false,
        }
    }

    /// The concrete type argument of `c` for non-pack type parameter `d` of
    /// the primary class template whose pattern is `p`, for the pair `pc` or
    /// an enclosing pair ([`Self::enclosing_pairs`]); `None` for a partial
    /// specialization's pattern, a non-type argument, or no matching level.
    fn own_type_param_arg(&self, d: DeclId, pc: (DeclId, DeclId)) -> Option<QualType> {
        let ast = &self.ast;
        let parm = ast.template_parm(d)?;
        if parm.pack || self.kind_of(d) != DeclKind::TemplateTypeParm {
            return None;
        }
        self.enclosing_pairs(pc).into_iter().find_map(|(p, c)| {
            let (_, info) = ast.spec_info(c)?;
            let t = ast.template_info(info.template)?;
            if t.pattern.map(|q| ast.first(q)) != Some(ast.first(p))
                || ast.templates.param_list(t.params).depth != parm.depth
            {
                return None;
            }
            match ast.types.args(info.args).get(usize::from(parm.index))?.view() {
                ArgView::Type(t) => Some(t),
                _ => None,
            }
        })
    }

    /// The arguments of a template-id of `tmpl` in WP-5061 R3. Written
    /// argument `i` is paired with concrete argument `i` of `xargs` where
    /// that is a type (the written arguments precede any default and are
    /// not pack expansions, so positions agree up to a pack parameter,
    /// whose concrete argument is a pack): a type passes
    /// [`Self::typedef_type_recorded`]; an expression or a converted value
    /// passes [`Self::r3_value_arg_recorded`]. Every parameter past the
    /// written arguments took its default, which must be recorded against
    /// the full concrete list `full` ([`Self::r3_defaults_recorded`]).
    /// Anything else is `false`.
    #[allow(clippy::too_many_arguments, reason = "R3 walk state plus the template-id")]
    fn template_args_recorded(
        &self,
        b: &std::cell::Cell<u32>,
        tmpl: DeclId,
        args: ArgListId,
        xargs: Option<ArgListId>,
        full: Option<ArgListId>,
        pc: (DeclId, DeclId),
        depth: u32,
    ) -> bool {
        let ast = &self.ast;
        let wa = ast.types.args(args);
        let xa = xargs.map(|a| ast.types.args(a));
        wa.iter().enumerate().all(|(i, a)| match a.view() {
            ArgView::Type(t) => {
                let xt = xa.and_then(|xa| match xa.get(i)?.view() {
                    ArgView::Type(xt) => Some(xt),
                    _ => None,
                });
                self.typedef_type_recorded(b, t, xt, pc, depth + 1)
            }
            _ => self.r3_value_arg_recorded(*a),
        }) && self.r3_defaults_recorded(b, tmpl, wa.len(), full, depth + 1)
    }

    /// The arguments of the class template specialization of `tmpl` that
    /// concrete type `x` denotes (canonically), one per parameter with the
    /// defaults filled in.
    fn r3_specialization_args(&self, x: QualType, tmpl: DeclId) -> Option<ArgListId> {
        let ast = &self.ast;
        let r = ast.types.as_record(ast.types.canonical(x))?;
        let (_, info) = ast.spec_info(r)?;
        (ast.first(info.template) == tmpl).then_some(info.args)
    }

    /// A non-type template argument in WP-5061 R3: an expression that is
    /// not value-dependent or names a non-pack non-type template parameter,
    /// or a converted value of non-dependent type.
    fn r3_value_arg_recorded(&self, a: TemplateArg) -> bool {
        let ast = &self.ast;
        match a.view() {
            ArgView::Expr { expr, .. } => {
                let e = self.strip_pure_value_wrappers(expr, true);
                !self.expr_is_value_dependent(e)
                    || (ast.exprs.get(e).kind() == ExprKind::DeclRefExpr
                        && self.kind_of(ast.exprs.decl(e)) == DeclKind::NonTypeTemplateParm
                        && !self.is_pack_decl(ast.exprs.decl(e)))
            }
            ArgView::Value { ty, .. } => {
                !self.is_dependent_type(ty) && !self.is_instantiation_dependent_type(ty)
            }
            _ => false,
        }
    }

    /// WP-5061 R3 for the parameters of `tmpl` from position `n` on, which
    /// took their defaults: the concrete argument at such a position was
    /// substituted from the default, so it is fixed only when that
    /// substitution is recorded. Per parameter: a trailing pack is empty;
    /// a default used as written (not dependent, not retargetable) is the
    /// same in every specialization; otherwise, with the full concrete
    /// list `full` (one argument per parameter), the `DefaultArg` key for
    /// the canonical arguments before it must have outcome `Substituted`,
    /// account 0 and complete delegations ([`Self::delegation_complete`]).
    /// With no key, the default's written form, paired with its concrete
    /// argument, must pass this closed grammar itself
    /// ([`Self::r3_default_written_recorded`]). No `full`, a list of
    /// another length, or a parameter without a default is `false`.
    fn r3_defaults_recorded(
        &self,
        b: &std::cell::Cell<u32>,
        tmpl: DeclId,
        n: usize,
        full: Option<ArgListId>,
        depth: u32,
    ) -> bool {
        let ast = &self.ast;
        let params = self.template_params(tmpl);
        if n >= params.len() {
            return true;
        }
        let xs = full.map(|f| ast.types.args(f));
        let canon = full.map(|f| ast.types.args(ast.types.canonical_args(f)));
        params.iter().enumerate().skip(n).all(|(i, &p)| {
            let Some(parm) = ast.template_parm(p) else { return false };
            if parm.pack {
                return i + 1 == params.len();
            }
            let Some(def) = self.template_default(p) else { return false };
            let (dependent, retargetable) = self.default_arg_substitution(tmpl, p, def);
            if !dependent && !retargetable {
                return true;
            }
            let (Some(xs), Some(canon)) = (xs, canon) else { return false };
            if xs.len() != params.len() || canon.len() != params.len() {
                return false;
            }
            let Some(prior) = ast.types.find_arg_list(&canon[..i]) else { return false };
            let d = SubstDelegation {
                kind: SubstKind::DefaultArg,
                template: ast.first(tmpl),
                args: prior,
                extra: self.written_default_param(tmpl, p).raw(),
            };
            let refs = &ast.written_refs;
            match refs.subst_delegation_key(d) {
                Some(id) => {
                    refs.subst_key(id).outcome == SubstOutcome::Substituted
                        && self.delegation_complete(d, 0)
                }
                None => {
                    !retargetable && self.r3_default_written_recorded(b, tmpl, def, xs[i], depth)
                }
            }
        })
    }

    /// A default of `tmpl` with no `DefaultArg` key (a pattern the key
    /// system calls trivial) is still held to the R3 grammar: a type passes
    /// [`Self::typedef_type_recorded`] paired with concrete argument `x`, an
    /// expression [`Self::r3_value_arg_recorded`]. Template parameters in it
    /// are `tmpl`'s (or an enclosing class's), fixed by the arguments; the
    /// class pair `(tmpl, tmpl)` names no class specialization, so no
    /// member typedef or type parameter is read back through it (those
    /// forms fail closed).
    fn r3_default_written_recorded(
        &self,
        b: &std::cell::Cell<u32>,
        tmpl: DeclId,
        def: TemplateArg,
        x: TemplateArg,
        depth: u32,
    ) -> bool {
        match def.view() {
            ArgView::Type(t) => {
                let xt = match x.view() {
                    ArgView::Type(xt) => Some(xt),
                    _ => None,
                };
                self.typedef_type_recorded(b, t, xt, (tmpl, tmpl), depth + 1)
            }
            _ => self.r3_value_arg_recorded(def),
        }
    }

    /// Whether the substitution of alias template `tmpl` with canonical
    /// arguments `args` is recorded completely (WP-5061 R3): its committed
    /// Alias key has outcome `Substituted`, account 0 and every delegation
    /// it carries complete in turn ([`Self::delegation_complete`]); with no
    /// key, the alias pattern is provably trivial
    /// ([`WrittenRefs::is_delegation_trivial`]).
    fn alias_key_complete(&self, tmpl: DeclId, args: ArgListId) -> bool {
        let d = SubstDelegation { kind: SubstKind::Alias, template: tmpl, args, extra: 0 };
        let refs = &self.ast.written_refs;
        refs.subst_delegation_key(d)
            .is_none_or(|id| refs.subst_key(id).outcome == SubstOutcome::Substituted)
            && self.delegation_complete(d, 0)
    }

    /// A delegation target with account 0 whose own delegations are complete
    /// (at most 8 levels), or no key and a provably trivial pattern.
    fn delegation_complete(&self, d: SubstDelegation, depth: u32) -> bool {
        let refs = &self.ast.written_refs;
        match refs.subst_delegation_key(d) {
            Some(id) => {
                depth <= 8
                    && refs.subst_key(id).unaccounted() == Some(0)
                    && refs
                        .subst_delegations(id)
                        .iter()
                        .all(|&n| self.delegation_complete(n, depth + 1))
            }
            None => self.delegation_trivial(d),
        }
    }

    fn is_pure_decl_ref_value(
        &self,
        source: ExprId,
        concrete: Option<ExprId>,
        own_params: Option<(ListId, ArgListId)>,
    ) -> bool {
        let ast = &self.ast;
        let ex = &ast.exprs;
        let d = ex.decl(source);
        if self.kind_of(d) == DeclKind::ParmVar {
            return false;
        }
        if self.kind_of(d) == DeclKind::NonTypeTemplateParm {
            if self.is_pack_decl(d) {
                return false;
            }
            if let Some((params, _)) = own_params
                && !ast.lists.iter::<DeclId>(params).any(|p| p == d)
            {
                return false;
            }
            return concrete
                .is_none_or(|c| ex.get(c).kind() == ExprKind::SubstNonTypeTemplateParmExpr);
        }
        !self.expr_is_value_dependent(source)
            && (ast.decls.var(d).is_some() || ast.decls.enumerator(d).is_some())
            && !self.has_dependent_initializer(d)
            && concrete.is_none_or(|c| ex.get(c).kind() == ExprKind::DeclRefExpr)
    }

    fn is_pure_size_or_align_trait(
        &self,
        source: ExprId,
        concrete: ExprId,
        own_params: Option<(ListId, ArgListId)>,
    ) -> bool {
        let ex = &self.ast.exprs;
        if !matches!(
            ex.trait_kind(source),
            TraitKind::SizeOf
                | TraitKind::AlignOf
                | TraitKind::PreferredAlignOf
                | TraitKind::DataSizeOf
        ) || ex.get(concrete).kind() != ExprKind::UnaryExprOrTypeTraitExpr
            || ex.trait_kind(concrete) != ex.trait_kind(source)
        {
            return false;
        }
        let (Some(src_ty), Some(conc_ty)) =
            (ex.trait_type_arg(source), ex.trait_type_arg(concrete))
        else {
            return false;
        };
        self.pure_type_param_matches(src_ty, conc_ty, own_params)
            && self.size_operand_has_fixed_layout(conc_ty)
    }

    /// M1 for the closing proofs (spec/ast.md §18.14.11, WP-5033): a T1 /
    /// T2 trait of the pattern whose concrete node was evaluated under the
    /// closing key scope `ks` itself, which received every event its
    /// evaluation raised.
    fn is_closed_trait_under_scope(&self, source: ExprId, concrete: ExprId, ks: usize) -> bool {
        let ex = &self.ast.exprs;
        ex.get(concrete).kind() == ExprKind::TypeTraitExpr
            && ex.type_trait(source) == ex.type_trait(concrete)
            && trait_reads_extents(ex.type_trait(concrete))
            && self.key_scopes.scopes.get(ks).is_some_and(|scope| {
                self.key_scopes.trait_holders.get(&concrete)
                    == Some(&HolderStamp::Key(ks as u32, scope.serial))
            })
    }

    fn is_pure_builtin_type_trait(
        &self,
        source: ExprId,
        concrete: ExprId,
        own_params: Option<(ListId, ArgListId)>,
    ) -> bool {
        let ast = &self.ast;
        let ex = &ast.exprs;
        if ex.get(concrete).kind() != ExprKind::TypeTraitExpr
            || !is_pure_type_trait(ex.type_trait(source))
            || ex.type_trait(source) != ex.type_trait(concrete)
        {
            return false;
        }
        let src_args = ast.lists.iter::<QualType>(ex.type_trait_args(source));
        let conc_args = ast.lists.iter::<QualType>(ex.type_trait_args(concrete));
        src_args.len() == conc_args.len()
            && src_args.zip(conc_args).all(|(s, t)| self.pure_type_param_matches(s, t, own_params))
    }

    /// A full list of ordinary type parameters has the same canonical
    /// arguments as the concrete concept-id. Other argument conversions
    /// or lookups may have happened outside either Satisfaction key.
    fn direct_initializer_concept_account(
        &self,
        source: ExprId,
        concrete: ExprId,
    ) -> Option<SubstDelegation> {
        let expr = self.ast.exprs.get(concrete);
        if expr.kind() != ExprKind::ConceptSpecializationExpr {
            return None;
        }
        let target = self.ast.first(DeclId::from_raw(expr.a())?);
        if self.kind_of(target) != DeclKind::Concept
            || DeclId::from_raw(self.ast.exprs.get(source).a()).map(|d| self.ast.first(d))
                != Some(target)
        {
            return None;
        }
        let source_args = self.ast.exprs.concept_spec_args(source)?;
        let args = self.ast.exprs.concept_spec_args(concrete)?;
        let params = self.ast.templates.param_list(self.ast.template_info(target)?.params).params;
        let types = &self.ast.types;
        if types.args(args).len() != self.ast.lists.len(params)
            || types.arg_list_flags(args).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            || !self.initializer_has_plain_type_args(params, source_args)
        {
            return None;
        }
        Some(SubstDelegation {
            kind: SubstKind::Satisfaction,
            template: target,
            args: types.canonical_args(args),
            extra: 0,
        })
    }

    fn initializer_has_plain_type_args(&self, params: ListId, args: ArgListId) -> bool {
        let types = &self.ast.types;
        types.args(args).len() == self.ast.lists.len(params)
            && self.ast.lists.iter::<DeclId>(params).zip(types.args(args)).all(|(p, a)| {
                self.kind_of(p) == DeclKind::TemplateTypeParm
                    && !self.is_pack_decl(p)
                    && matches!(a.view(), ArgView::Type(t) if
                        !self.is_instantiation_dependent_type(t)
                            || matches!(types.view(t.ty()),
                                TypeView::TemplateTypeParm(_) | TypeView::CanonTemplateTypeParm { pack: false, .. }))
            })
    }

    fn has_dependent_constexpr_definition(&self, function: DeclId) -> bool {
        let Some(f) = self.ast.decls.function(function) else { return false };
        if f.spec.constexpr_kind() == ConstexprKind::None {
            return false;
        }
        let mut pattern = self.ast.function_pattern(function);
        // A lambda's rebuilt call operator uses the written pattern link.
        while let Some(&outer) = self.written_tl_patterns.get(&pattern) {
            pattern = outer;
        }
        let definition = self.ast.definition(function).unwrap_or(function);
        if self.kind_of(function) == DeclKind::CXXConstructor
            && self.ctor_init_may_need_dependent_lookup(definition)
        {
            return true;
        }
        if self.ast.first(pattern) == self.ast.first(function) {
            return false;
        }
        let pattern = self.ast.definition(pattern).unwrap_or(pattern);
        self.ctor_pattern_has_dependent_init(pattern)
            || self.ast.decls.function(pattern).and_then(|f| f.body).map_or_else(
                || self.ast.decls.function(definition).is_some_and(|f| f.body.is_some()),
                |body| self.body_may_need_dependent_lookup(body),
            )
    }

    /// Follows initializer expressions through constexpr constructions.
    /// The selected constructor can contribute lookup from its written
    /// pattern or reach another dependent default member initializer.
    fn ctor_init_may_need_dependent_lookup(&self, definition: DeclId) -> bool {
        let ast = &self.ast;
        let mut pending = vec![definition];
        let mut seen = FxHashSet::default();
        let mut exprs = Vec::new();
        while let Some(ctor) = pending.pop() {
            if !seen.insert(ctor) {
                continue;
            }
            if ctor != definition && self.ctor_pattern_may_need_dependent_lookup(ctor) {
                return true;
            }
            for init in ast.ctor_inits(ctor) {
                exprs.push(init.init);
                while let Some(e) = exprs.pop() {
                    match ast.exprs.get(e).kind() {
                        ExprKind::CXXDefaultInitExpr => {
                            if self.has_dependent_default_member_init(e) {
                                return true;
                            }
                            continue;
                        }
                        ExprKind::RequiresExpr
                        | ExprKind::CXXNoexceptExpr
                        | ExprKind::UnaryExprOrTypeTraitExpr
                        | ExprKind::ExpressionTraitExpr => continue,
                        ExprKind::CXXConstructExpr
                        | ExprKind::CXXTemporaryObjectExpr
                        | ExprKind::CXXInheritedCtorInitExpr => {
                            let child = ast.exprs.constructor(e);
                            if ast
                                .decls
                                .function(child)
                                .is_some_and(|f| f.spec.constexpr_kind() != ConstexprKind::None)
                            {
                                pending.push(ast.definition(child).unwrap_or(child));
                            }
                        }
                        _ => {}
                    }
                    ast.exprs.children_into(e, &ast.lists, &mut exprs);
                }
            }
        }
        false
    }

    fn ctor_pattern_may_need_dependent_lookup(&self, ctor: DeclId) -> bool {
        let pattern = self.ast.function_pattern(ctor);
        if self.ast.first(pattern) == self.ast.first(ctor) {
            return false;
        }
        let pattern = self.ast.definition(pattern).unwrap_or(pattern);
        self.ctor_pattern_has_dependent_init(pattern)
            || self
                .ast
                .decls
                .function(pattern)
                .and_then(|f| f.body)
                .is_some_and(|body| self.body_may_need_dependent_lookup(body))
    }

    fn ctor_pattern_has_dependent_init(&self, pattern: DeclId) -> bool {
        let Some(inits) = self.ast.pattern_mem_inits(pattern) else { return false };
        inits.failed
            || inits.inits.iter().any(|init| {
                let dependent_target = match init.id {
                    PatternMemInitId::Type { ty, .. } => self.ast.types.is_dependent(ty),
                    _ => false,
                };
                let args = match &init.init {
                    PatternMemInitArgs::Paren { args, .. } => args,
                    PatternMemInitArgs::List(e) => std::slice::from_ref(e),
                };
                init.pack_expansion
                    || dependent_target
                    || args.iter().any(|&e| self.initializer_may_need_dependent_lookup(e))
            })
    }

    fn has_dependent_default_member_init(&self, e: ExprId) -> bool {
        let mut field = self.ast.exprs.default_init_field(e);
        while let Some(pattern) = self.ast.instantiated_from(field).filter(|&p| p != field) {
            if self
                .ast
                .decls
                .field(pattern)
                .and_then(|f| f.init)
                .is_some_and(|init| self.initializer_may_need_dependent_lookup(init))
            {
                return true;
            }
            field = pattern;
        }
        false
    }

    /// Whether a dependent variable initializer `init` (substituted to
    /// `concrete`) is provably pure and therefore needs no `VarInit` key
    /// (WP-4996).
    pub(crate) fn is_pure_var_init(&self, init: ExprId, concrete: Option<ExprId>) -> bool {
        self.is_pure_dependent_value_expr(init, concrete, None, 0, None)
    }

    /// Canonical `(template, args)` identity for a `SubstKind::VarInit` key of
    /// concrete variable template specialization or static data member `var`
    /// (WP-4996). `pattern` supplies the pattern declaration when called before
    /// the caller records `instantiated_from(var)` (e.g. inside `var_decl`).
    pub(crate) fn var_init_key_identity_with_pattern(
        &self,
        var: DeclId,
        pattern: Option<DeclId>,
    ) -> Option<(DeclId, ArgListId)> {
        let ast = &self.ast;
        if ast.decls.get(var).has(DeclFlags::DEPENDENT_CTX) {
            return None;
        }
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        if let Some((_, info)) = ast.spec_info(var) {
            if info.kind == SpecKind::ExplicitSpecialization
                || info.from_args.is_some()
                || ast
                    .instantiated_from(info.template)
                    .is_some_and(|p| ast.first(p) != ast.first(info.template))
                || !ast.templates.partials_of(ast.first(info.template)).is_empty()
            {
                return None;
            }
            let args = ast.types.canonical_args(info.args);
            if ast.types.arg_list_flags(args).intersects(dep) {
                return None;
            }
            return Some((ast.first(info.template), args));
        }
        let pat = pattern.or_else(|| ast.instantiated_from(var)).filter(|&p| p != var)?;
        let parent = ast.decls.get(var).ctx()?;
        if self.kind_of(parent) != DeclKind::CXXRecord
            || self.partial_selection_missed(parent)
            || ast
                .spec_info(parent)
                .is_some_and(|(_, pinfo)| ast.instantiated_from(pinfo.template).is_some())
        {
            return None;
        }
        let (_, args) = self.base_clause_key_identity(parent)?;
        Some((ast.first(pat), args))
    }

    pub(crate) fn var_init_key_identity(&self, var: DeclId) -> Option<(DeclId, ArgListId)> {
        self.var_init_key_identity_with_pattern(var, None)
    }

    /// Canonical `(template, args)` identity for a `SubstKind::ConstexprBody`
    /// key of concrete `constexpr`/`consteval` non-constructor function `f`
    /// (WP-4996).
    pub(crate) fn constexpr_body_key_identity(&self, f: DeclId) -> Option<(DeclId, ArgListId)> {
        let ast = &self.ast;
        if ast.decls.get(f).has(DeclFlags::DEPENDENT_CTX)
            || self.kind_of(f) == DeclKind::CXXConstructor
            || !ast
                .decls
                .function(f)
                .is_some_and(|fd| fd.spec.constexpr_kind() != ConstexprKind::None)
        {
            return None;
        }
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        if let Some((_, info)) = ast.spec_info(f) {
            if info.kind == SpecKind::ExplicitSpecialization
                || ast
                    .instantiated_from(info.template)
                    .is_some_and(|p| ast.first(p) != ast.first(info.template))
            {
                return None;
            }
            let args = ast.types.canonical_args(info.args);
            if ast.types.arg_list_flags(args).intersects(dep) {
                return None;
            }
            return Some((ast.first(info.template), args));
        }
        let pat = ast.instantiated_from(f).filter(|&p| p != f)?;
        let parent = ast.decls.get(f).ctx()?;
        if self.kind_of(parent) != DeclKind::CXXRecord
            || self.partial_selection_missed(parent)
            || ast
                .spec_info(parent)
                .is_some_and(|(_, pinfo)| ast.instantiated_from(pinfo.template).is_some())
        {
            return None;
        }
        let (_, args) = self.base_clause_key_identity(parent)?;
        Some((ast.first(pat), args))
    }

    /// Delegation to a committed `SubstKind::VarInit` key for `entity`, when
    /// one exists with a numeric account (WP-4996).
    fn collect_var_init_delegation(&self, entity: DeclId) -> Option<SubstDelegation> {
        let (template, args) = self.var_init_key_identity(entity)?;
        let key_id = self.ast.written_refs.subst_key_of(SubstKind::VarInit, template, args, 0)?;
        self.ast.written_refs.subst_key(key_id).unaccounted().is_some().then_some(SubstDelegation {
            kind: SubstKind::VarInit,
            template,
            args,
            extra: 0,
        })
    }

    /// Delegation to a committed `SubstKind::ConstexprBody` key for `f`, when
    /// one exists with a numeric account (WP-4996).
    fn collect_constexpr_body_delegation(&self, f: DeclId) -> Option<SubstDelegation> {
        let (template, args) = self.constexpr_body_key_identity(f)?;
        let key_id =
            self.ast.written_refs.subst_key_of(SubstKind::ConstexprBody, template, args, 0)?;
        self.ast.written_refs.subst_key(key_id).unaccounted().is_some().then_some(SubstDelegation {
            kind: SubstKind::ConstexprBody,
            template,
            args,
            extra: 0,
        })
    }

    /// Closes a `SubstKind::VarInit` key scope using default-deny proof rules
    /// (docs/design/wp-4996-keys-default-deny.md, spec/ast.md §18.14.11):
    /// unless the paired pattern/concrete initializer is provably built from
    /// pure forms plus closed rule R1, charges one miss so the key withholds.
    pub(crate) fn close_var_init_scope(
        &mut self,
        scope: KeyScopeId,
        var: DeclId,
        init: ExprId,
        concrete: ExprId,
    ) {
        if !self.key_scope_records(scope) {
            return;
        }
        let ks = scope.0 as usize;
        if let Some(ctx) = self.ast.decls.get(var).ctx() {
            self.key_scopes.scopes[ks].home_ctx = ctx;
        }
        if !self.is_pure_dependent_value_expr(init, Some(concrete), None, 0, Some(ks)) {
            self.key_scopes.scopes[ks].misses = self.key_scopes.scopes[ks].misses.saturating_add(1);
        }
    }

    /// Closes a `SubstKind::ConstexprBody` key scope using default-deny proof
    /// rules (docs/design/wp-4996-keys-default-deny.md, spec/ast.md §18.14.11):
    /// both pattern and concrete bodies must be a single `return <expr>;`
    /// statement whose operand passes the closed walk (pure forms + R2);
    /// otherwise charges one miss so the key withholds. The pattern
    /// definition `pdef`'s body extent missing (what its body reads
    /// non-dependently, spec/ast.md §18.14.11) charges too.
    pub(crate) fn close_constexpr_body_scope(
        &mut self,
        scope: KeyScopeId,
        pdef: DeclId,
        pat_body: kiln_ast::StmtId,
        conc_body: kiln_ast::StmtId,
    ) {
        if !self.key_scope_records(scope) {
            return;
        }
        let ks = scope.0 as usize;
        let ok = !self.templ.body_miss.contains(&self.ast.first(pdef))
            && self
                .single_return_operand(pat_body)
                .zip(self.single_return_operand(conc_body))
                .is_some_and(|(pat_ret, conc_ret)| {
                    self.is_pure_dependent_value_expr(pat_ret, Some(conc_ret), None, 0, Some(ks))
                });
        if !ok {
            self.key_scopes.scopes[ks].misses = self.key_scopes.scopes[ks].misses.saturating_add(1);
        }
    }

    fn single_return_operand(&self, body: kiln_ast::StmtId) -> Option<ExprId> {
        use kiln_ast::stmt::StmtKind;
        let st = &self.ast.stmts;
        if st.get(body).kind() != StmtKind::CompoundStmt {
            return None;
        }
        let mut it = self.ast.lists.iter::<kiln_ast::StmtId>(st.compound_body(body));
        let only = it.next()?;
        if it.next().is_some() || st.get(only).kind() != StmtKind::ReturnStmt {
            return None;
        }
        st.return_value(only)
    }

    fn strip_parens_only(&self, mut e: ExprId) -> ExprId {
        let ex = &self.ast.exprs;
        for _ in 0..64 {
            if ex.get(e).kind() == ExprKind::ParenExpr {
                e = ex.operand(e);
            } else {
                break;
            }
        }
        e
    }

    fn scope_has_row_entity(&self, ks: usize, entity: DeclId) -> bool {
        let want = self.ast.first(entity);
        self.key_scopes.scopes[ks]
            .rows
            .iter()
            .any(|r| r.entity.is_some_and(|e| self.ast.first(e) == want))
    }

    /// Walks `instantiated_from` from `d` to its written declaration
    /// (WP-4996 design §5), returning `(written, steps)` or `None` if the
    /// chain exceeds 8 steps.
    fn follow_written_chain(&self, mut d: DeclId) -> Option<(DeclId, usize)> {
        let mut steps = 0usize;
        loop {
            let Some(next) = self.ast.instantiated_from(d).filter(|&p| p != d) else {
                return Some((d, steps));
            };
            steps += 1;
            if steps > 8 {
                return None;
            }
            d = next;
        }
    }

    /// The written declaration `(Option<written_tmpl>, written_fn)` of a
    /// candidate member `cand` in an instantiated class specialization
    /// (WP-4996 design §2, §3, §5). Returns `None` if `cand` is neither a
    /// `FunctionTemplate` nor a `CXXMethod` or its `instantiated_from` chain
    /// cannot be followed within 8 steps.
    fn written_candidate_decl(&self, cand: DeclId) -> Option<(Option<DeclId>, DeclId)> {
        let ast = &self.ast;
        match self.kind_of(cand) {
            DeclKind::FunctionTemplate => {
                let (wt, wt_steps) = self.follow_written_chain(cand)?;
                if wt_steps == 0 || self.kind_of(wt) != DeclKind::FunctionTemplate {
                    return None;
                }
                let wt_pat = ast.template_info(wt)?.pattern?;
                let (wp, _) = self.follow_written_chain(wt_pat)?;
                if self.kind_of(wp) != DeclKind::CXXMethod {
                    return None;
                }
                Some((Some(wt), wp))
            }
            DeclKind::CXXMethod => {
                let (wp, wp_steps) = self.follow_written_chain(cand)?;
                if wp_steps == 0 || self.kind_of(wp) != DeclKind::CXXMethod {
                    return None;
                }
                Some((None, wp))
            }
            _ => None,
        }
    }

    /// True if `ty` contains any placeholder type (`auto`, `decltype(auto)`,
    /// deduced class template specialization, or `TypeFlags::UNDEDUCED`).
    fn type_has_placeholder(&self, ty: QualType, depth: u32) -> bool {
        if depth > 32 {
            return true;
        }
        let types = &self.ast.types;
        if types.flags(ty.ty()).intersects(TypeFlags::UNDEDUCED) {
            return true;
        }
        match types.view(ty.ty()) {
            TypeView::Auto { .. } | TypeView::DeducedTemplateSpecialization { .. } => true,
            TypeView::Pointer(inner)
            | TypeView::LValueRef(inner)
            | TypeView::RValueRef(inner)
            | TypeView::Paren(inner)
            | TypeView::PackExpansion { pattern: inner, .. }
            | TypeView::ExtQual { base: inner, .. }
            | TypeView::Typedef { underlying: inner, .. }
            | TypeView::Using { underlying: inner, .. }
            | TypeView::Elaborated { named: inner, .. }
            | TypeView::SubstTemplateTypeParm { replacement: inner, .. } => {
                self.type_has_placeholder(inner, depth + 1)
            }
            TypeView::Function(proto) => {
                self.type_has_placeholder(proto.ret(), depth + 1)
                    || types.params(&proto).iter().any(|&p| self.type_has_placeholder(p, depth + 1))
            }
            TypeView::TemplateSpecialization { underlying: Some(u), .. } => {
                self.type_has_placeholder(u, depth + 1)
            }
            _ => false,
        }
    }

    /// Closed grammar: whether `nns` contains only `Global`, `Namespace`, and
    /// `NamespaceAlias` components.
    fn is_namespace_only_nns(&self, nns: NnsId, depth: u32) -> bool {
        use kiln_ast::types::Nns;
        if depth > 32 {
            return false;
        }
        match self.ast.types.nns_view(nns) {
            Nns::Global => true,
            Nns::Namespace { prefix, .. } | Nns::NamespaceAlias { prefix, .. } => {
                prefix.is_none_or(|p| self.is_namespace_only_nns(p, depth + 1))
            }
            _ => false,
        }
    }

    /// Whether `ty`, after stripping sugar, `Paren`, and alias template-ids,
    /// is a `Pointer` to a `Function` type.
    fn is_pointer_to_function_through_sugar(&self, mut ty: QualType) -> bool {
        let types = &self.ast.types;
        for _ in 0..32 {
            match types.view(ty.ty()) {
                TypeView::Paren(inner)
                | TypeView::ExtQual { base: inner, .. }
                | TypeView::Typedef { underlying: inner, .. }
                | TypeView::Using { underlying: inner, .. }
                | TypeView::Elaborated { named: inner, .. }
                | TypeView::SubstTemplateTypeParm { replacement: inner, .. } => ty = inner,
                TypeView::TemplateSpecialization { alias: true, underlying: Some(u), .. } => {
                    ty = u;
                }
                TypeView::Pointer(mut pointee) => {
                    for _ in 0..32 {
                        match types.view(pointee.ty()) {
                            TypeView::Paren(inner)
                            | TypeView::ExtQual { base: inner, .. }
                            | TypeView::Typedef { underlying: inner, .. }
                            | TypeView::Using { underlying: inner, .. }
                            | TypeView::Elaborated { named: inner, .. }
                            | TypeView::SubstTemplateTypeParm { replacement: inner, .. } => {
                                pointee = inner;
                            }
                            TypeView::TemplateSpecialization {
                                alias: true,
                                underlying: Some(u),
                                ..
                            } => pointee = u,
                            TypeView::Function(_) => return true,
                            _ => return false,
                        }
                    }
                    return false;
                }
                _ => return false,
            }
        }
        false
    }

    /// Closed check that default template argument `def` is not
    /// instantiation-dependent (WP-4996 design §5).
    fn default_arg_is_non_dependent(&self, def: TemplateArg, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        match def.view() {
            ArgView::Type(t) => {
                !self.is_instantiation_dependent_type(t)
                    && !self.is_dependent_type(t)
                    && !self.type_has_placeholder(t, 0)
            }
            ArgView::Value { ty, .. } => {
                !self.is_instantiation_dependent_type(ty) && !self.is_dependent_type(ty)
            }
            ArgView::Expr { expr, profile } => {
                profile.is_none_or(|p| !self.ast.types.profile_flags(p).intersects(dep))
                    && self.ast.exprs.get(expr).deps() == kiln_ast::expr::ExprDeps::NONE
            }
            ArgView::Pack(l) => self
                .ast
                .types
                .args(l)
                .iter()
                .all(|&a| self.default_arg_is_non_dependent(a, depth + 1)),
            _ => false,
        }
    }

    /// True if `p` is a `NonTypeTemplateParm` whose declared type is neither
    /// dependent nor a class type.
    fn nttp_has_non_dependent_non_class_type(&self, p: DeclId) -> bool {
        if self.kind_of(p) != DeclKind::NonTypeTemplateParm {
            return false;
        }
        let Some(pty) = self.ast.decls.get(p).ty() else { return false };
        !self.is_dependent_type(pty)
            && !self.is_instantiation_dependent_type(pty)
            && !self.type_has_placeholder(pty, 0)
            && self.ast.types.as_record(self.ast.types.canonical(pty)).is_none()
    }

    /// Closed grammar `inert_type` (WP-4996 design §5): whether written type
    /// `ty` cannot hide constant evaluation or dependent lookup outside the
    /// key's extent. `own` is the candidate's own template parameter set (empty
    /// outside a candidate signature) and `in_qual` is set once inside an NNS.
    fn inert_type(
        &self,
        ty: QualType,
        own: (&[DeclId], Option<u16>),
        in_qual: bool,
        depth: u32,
    ) -> bool {
        use kiln_ast::types::ExcSpec;
        let ast = &self.ast;
        if depth > 32
            || matches!(ast.types.view(ty.ty()), TypeView::Invalid)
            || ast.types.flags(ty.ty()).contains(TypeFlags::CONTAINS_ERROR)
        {
            return false;
        }
        match ast.types.view(ty.ty()) {
            TypeView::Builtin(_) | TypeView::BitInt { .. } => true,
            TypeView::Record(_) | TypeView::Enum(_) => !self.is_instantiation_dependent_type(ty),
            TypeView::TemplateTypeParm(d) => {
                if in_qual
                    && (own.0.iter().any(|&p| ast.first(p) == ast.first(d))
                        || ast.template_parm(d).is_some_and(|tp| own.1 == Some(tp.depth)))
                {
                    return false;
                }
                true
            }
            TypeView::CanonTemplateTypeParm { depth: d, .. } => {
                !(in_qual && own.1.map(u32::from) == Some(d))
            }
            TypeView::Pointer(inner)
            | TypeView::LValueRef(inner)
            | TypeView::RValueRef(inner)
            | TypeView::Paren(inner)
            | TypeView::PackExpansion { pattern: inner, .. } => {
                self.inert_type(inner, own, in_qual, depth + 1)
            }
            TypeView::ExtQual { base, .. } => self.inert_type(base, own, in_qual, depth + 1),
            TypeView::Typedef { underlying, .. } | TypeView::Using { underlying, .. } => {
                self.inert_type(underlying, own, in_qual, depth + 1)
            }
            TypeView::Elaborated { nns, named, .. } => {
                nns.is_none_or(|n| self.inert_nns(n, own, depth + 1))
                    && self.inert_type(named, own, in_qual, depth + 1)
            }
            TypeView::SubstTemplateTypeParm { replacement, .. } => {
                self.inert_type(replacement, own, in_qual, depth + 1)
            }
            TypeView::TemplateSpecialization { name, args, underlying, alias } => {
                self.inert_template_id(name, args, own, in_qual, depth + 1)
                    && (!alias
                        || underlying.is_some_and(|u| self.inert_type(u, own, in_qual, depth + 1)))
            }
            TypeView::DependentName { nns, .. } => self.inert_nns(nns, own, depth + 1),
            TypeView::Function(proto) => {
                matches!(
                    ast.types.exc_spec(&proto),
                    ExcSpec::None
                        | ExcSpec::BasicNoexcept
                        | ExcSpec::Nothrow
                        | ExcSpec::DynamicNone
                        | ExcSpec::NothrowAttr
                ) && self.inert_type(proto.ret(), own, in_qual, depth + 1)
                    && ast
                        .types
                        .params(&proto)
                        .iter()
                        .all(|&p| self.inert_type(p, own, in_qual, depth + 1))
            }
            TypeView::ConstantArray(a) => {
                !self.is_instantiation_dependent_type(ty)
                    && self.inert_type(a.elem, own, in_qual, depth + 1)
            }
            TypeView::IncompleteArray(inner)
            | TypeView::Complex(inner)
            | TypeView::Atomic(inner)
            | TypeView::Vector { elem: inner, .. } => {
                !self.is_instantiation_dependent_type(ty)
                    && self.inert_type(inner, own, in_qual, depth + 1)
            }
            TypeView::MemberPointer { pointee, class } => {
                !self.is_instantiation_dependent_type(ty)
                    && self.inert_type(pointee, own, in_qual, depth + 1)
                    && self.inert_type(QualType::unqual(class), own, in_qual, depth + 1)
            }
            _ => false,
        }
    }

    /// Resolves `name` under the closed grammar of `inert_template_id` and
    /// validates the referenced template's head, defaults, and alias pattern.
    fn inert_template_name_decl(
        &self,
        name: kiln_ast::TemplateNameId,
        own: (&[DeclId], Option<u16>),
        depth: u32,
    ) -> Option<DeclId> {
        use kiln_ast::types::TemplateName;
        if depth > 32 {
            return None;
        }
        match self.ast.types.template_name_view(name) {
            TemplateName::Template(d) => {
                let kind = self.kind_of(d);
                if !matches!(kind, DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate)
                    || !self.pure_template_head(d)
                {
                    return None;
                }
                let info = self.ast.template_info(d)?;
                let pl = self.ast.templates.param_list(info.params);
                for p in self.ast.lists.iter::<DeclId>(pl.params) {
                    if let Some(def) = self.template_default(p)
                        && !self.default_arg_is_non_dependent(def, depth + 1)
                    {
                        return None;
                    }
                }
                if kind == DeclKind::TypeAliasTemplate
                    && !info
                        .pattern
                        .and_then(|pat| self.ast.decls.get(pat).ty())
                        .is_some_and(|u| self.inert_type(u, (&[], None), false, depth + 1))
                {
                    return None;
                }
                Some(d)
            }
            TemplateName::Qualified { nns, underlying, .. } => {
                if !self.inert_nns(nns, own, depth + 1) {
                    return None;
                }
                self.inert_template_name_decl(underlying, own, depth + 1)
            }
            _ => None,
        }
    }

    /// Closed grammar `inert_template_id` (WP-4996 design §5): checks the
    /// template name and matches each argument to its parameter by position.
    fn inert_template_id(
        &self,
        name: kiln_ast::TemplateNameId,
        args: ArgListId,
        own: (&[DeclId], Option<u16>),
        in_qual: bool,
        depth: u32,
    ) -> bool {
        if depth > 32 {
            return false;
        }
        let Some(d) = self.inert_template_name_decl(name, own, depth) else { return false };
        let Some(info) = self.ast.template_info(d) else { return false };
        let pl = self.ast.templates.param_list(info.params);
        let params: Vec<DeclId> = self.ast.lists.iter::<DeclId>(pl.params).collect();
        let arg_slice = self.ast.types.args(args);
        for (idx, &arg) in arg_slice.iter().enumerate() {
            let param = if idx < params.len() {
                params[idx]
            } else if let Some(&last) = params.last()
                && self.is_pack_decl(last)
            {
                last
            } else {
                return false;
            };
            if !self.inert_template_arg_for_param(arg, param, own, in_qual, depth + 1) {
                return false;
            }
        }
        true
    }

    fn inert_template_arg_for_param(
        &self,
        arg: TemplateArg,
        param: DeclId,
        own: (&[DeclId], Option<u16>),
        in_qual: bool,
        depth: u32,
    ) -> bool {
        if depth > 32 {
            return false;
        }
        match arg.view() {
            ArgView::Type(t) => {
                self.kind_of(param) == DeclKind::TemplateTypeParm
                    && self.inert_type(t, own, in_qual, depth + 1)
            }
            ArgView::Pack(list) => {
                self.is_pack_decl(param)
                    && self.ast.types.args(list).iter().all(|&a| {
                        self.inert_template_arg_for_param(a, param, own, in_qual, depth + 1)
                    })
            }
            ArgView::Expr { expr, .. } => {
                self.nttp_has_non_dependent_non_class_type(param) && self.inert_value_expr(expr)
            }
            ArgView::Profile(pr) => {
                self.nttp_has_non_dependent_non_class_type(param)
                    && self
                        .ast
                        .types
                        .profile_expr(pr)
                        .is_some_and(|expr| self.inert_value_expr(expr))
            }
            ArgView::Value { ty, .. } => {
                self.kind_of(param) == DeclKind::NonTypeTemplateParm
                    && !self.is_dependent_type(ty)
                    && !self.is_instantiation_dependent_type(ty)
            }
            _ => false,
        }
    }

    /// Closed grammar `inert_nns` (WP-4996 design §5): sets `in_qual = true`
    /// for every `Type` component.
    fn inert_nns(&self, nns: NnsId, own: (&[DeclId], Option<u16>), depth: u32) -> bool {
        use kiln_ast::types::Nns;
        if depth > 32 {
            return false;
        }
        match self.ast.types.nns_view(nns) {
            Nns::Global => true,
            Nns::Namespace { prefix, .. } | Nns::NamespaceAlias { prefix, .. } => {
                prefix.is_none_or(|p| self.inert_nns(p, own, depth + 1))
            }
            Nns::Type { prefix, ty, .. } => {
                prefix.is_none_or(|p| self.inert_nns(p, own, depth + 1))
                    && self.inert_type(ty, own, true, depth + 1)
            }
            Nns::Identifier { prefix, .. } => {
                prefix.is_some_and(|p| self.inert_nns(p, own, depth + 1))
            }
            Nns::Splice(_) => false,
        }
    }

    /// Closed grammar `inert_value_expr` (WP-4996 design §5): literals and
    /// non-pack non-type template parameters of non-dependent non-class type
    /// only. No value reads, no address-of, no casts or operators.
    fn inert_value_expr(&self, expr: ExprId) -> bool {
        let ex = &self.ast.exprs;
        let e = self.strip_parens_only(expr);
        match ex.get(e).kind() {
            ExprKind::IntegerLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CharacterLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CXXNullPtrLiteralExpr => true,
            ExprKind::DeclRefExpr => {
                let d = ex.decl(e);
                !self.is_pack_decl(d) && self.nttp_has_non_dependent_non_class_type(d)
            }
            _ => false,
        }
    }

    /// Matches `&P::id` where `P` is a non-pack type parameter in `own` (at
    /// parameter index `own_p_idx`) and `P::id` has no template arguments,
    /// returning `(own_p_idx, id)`.
    fn match_own_addr_arg(
        &self,
        expr: ExprId,
        own: (&[DeclId], Option<u16>),
    ) -> Option<(usize, DeclName)> {
        use kiln_ast::types::Nns;
        let ast = &self.ast;
        let ex = &ast.exprs;
        let e = self.strip_parens_only(expr);
        if ex.get(e).kind() != ExprKind::UnaryOperator || ex.unary_op(e) != UnaryOp::AddrOf {
            return None;
        }
        let inner = self.strip_parens_only(ex.operand(e));
        if ex.get(inner).kind() != ExprKind::DependentScopeDeclRefExpr
            || ast.templates.expr_targs.get(inner).is_some()
        {
            return None;
        }
        let q = NnsId::from_raw(ex.get(inner).a())?;
        let Nns::Type { prefix: None, ty, .. } = ast.types.nns_view(q) else { return None };
        let own_p_idx = match ast.types.view(ty.ty()) {
            TypeView::TemplateTypeParm(p_decl) => {
                if self.is_pack_decl(p_decl) {
                    return None;
                }
                own.0.iter().position(|&p| ast.first(p) == ast.first(p_decl))?
            }
            TypeView::CanonTemplateTypeParm { depth, index, pack: false } => {
                if own.1.map(u32::from) != Some(depth) {
                    return None;
                }
                let idx = index as usize;
                let &p = own.0.get(idx)?;
                if self.is_pack_decl(p) {
                    return None;
                }
                idx
            }
            _ => return None,
        };
        Some((own_p_idx, ast.dependent_scope_ref_name(inner)))
    }

    /// Written recognizer `address_probe_param(W, i)` (WP-4996 design §5):
    /// returns `(S_first, sites)` where each site is `(arg_j, own_p_idx,
    /// member_name)` when parameter `i`'s written type `pty` matches the
    /// closed address-probe grammar.
    #[allow(
        clippy::too_many_lines,
        reason = "recognizes the closed written address-probe parameter grammar and its parameter-type rules"
    )]
    fn address_probe_param(
        &self,
        mut pty: QualType,
        own: (&[DeclId], Option<u16>),
    ) -> Option<AddrProbeSpec> {
        let ast = &self.ast;
        // Strip Paren and ExtQual only (no refs, no typedef/using sugar).
        for _ in 0..32 {
            match ast.types.view(pty.ty()) {
                TypeView::Paren(inner) | TypeView::ExtQual { base: inner, .. } => pty = inner,
                _ => break,
            }
        }
        let TypeView::Pointer(mut pointee) = ast.types.view(pty.ty()) else { return None };
        for _ in 0..32 {
            match ast.types.view(pointee.ty()) {
                TypeView::Paren(inner) | TypeView::ExtQual { base: inner, .. } => pointee = inner,
                _ => break,
            }
        }
        if let TypeView::Elaborated { nns, named, .. } = ast.types.view(pointee.ty()) {
            if let Some(n) = nns
                && !self.is_namespace_only_nns(n, 0)
            {
                return None;
            }
            pointee = named;
            for _ in 0..32 {
                match ast.types.view(pointee.ty()) {
                    TypeView::Paren(inner) | TypeView::ExtQual { base: inner, .. } => {
                        pointee = inner;
                    }
                    _ => break,
                }
            }
        }
        let TypeView::TemplateSpecialization { name, args, alias: false, .. } =
            ast.types.view(pointee.ty())
        else {
            return None;
        };
        let s_tmpl = self.inert_template_name_decl(name, own, 0)?;
        if self.kind_of(s_tmpl) != DeclKind::ClassTemplate {
            return None;
        }
        let s_info = ast.template_info(s_tmpl)?;
        let s_pl = ast.templates.param_list(s_info.params);
        let s_params: Vec<DeclId> = ast.lists.iter::<DeclId>(s_pl.params).collect();
        let s_depth = s_params.first().and_then(|&p| ast.template_parm(p)).map(|tp| tp.depth);
        let arg_slice = ast.types.args(args);
        let mut sites = Vec::new();
        for (j, &arg) in arg_slice.iter().enumerate() {
            let sp = if j < s_params.len() {
                s_params[j]
            } else if let Some(&last) = s_params.last()
                && self.is_pack_decl(last)
            {
                last
            } else {
                return None;
            };
            let maybe_expr = match arg.view() {
                ArgView::Expr { expr, .. } => Some(expr),
                ArgView::Profile(pr) => ast.types.profile_expr(pr),
                _ => None,
            };
            if j < s_params.len()
                && self.kind_of(sp) == DeclKind::NonTypeTemplateParm
                && !self.is_pack_decl(sp)
                && let Some(expr) = maybe_expr
                && let Some((own_p_idx, target_name)) = self.match_own_addr_arg(expr, own)
            {
                let mut sp_ty = ast.decls.get(sp).ty()?;
                for _ in 0..32 {
                    match ast.types.view(sp_ty.ty()) {
                        TypeView::Paren(inner) | TypeView::ExtQual { base: inner, .. } => {
                            sp_ty = inner;
                        }
                        _ => break,
                    }
                }
                let ok_param_ty = if !self.is_dependent_type(sp_ty)
                    && !self.is_instantiation_dependent_type(sp_ty)
                {
                    self.is_pointer_to_function_through_sugar(sp_ty)
                } else {
                    let type_param_idx = match ast.types.view(sp_ty.ty()) {
                        TypeView::TemplateTypeParm(tp) => {
                            s_params[..j].iter().position(|&p| ast.first(p) == ast.first(tp))
                        }
                        TypeView::CanonTemplateTypeParm { depth, index, pack: false } => {
                            (s_depth.map(u32::from) == Some(depth) && (index as usize) < j)
                                .then_some(index as usize)
                        }
                        _ => None,
                    };
                    type_param_idx.is_some_and(|k| {
                        matches!(
                            arg_slice.get(k).map(TemplateArg::view),
                            Some(ArgView::Type(ak_ty))
                                if self.inert_type(ak_ty, own, false, 1)
                                    && self.is_pointer_to_function_through_sugar(ak_ty)
                        )
                    })
                };
                if !ok_param_ty {
                    return None;
                }
                sites.push((j, own_p_idx, target_name));
            } else if !self.inert_template_arg_for_param(arg, sp, own, false, 1) {
                return None;
            }
        }
        if sites.is_empty() {
            return None;
        }
        Some((ast.first(s_tmpl), sites))
    }

    /// Closed grammar `signature_is_inert(W)` (WP-4996 design §5): inspects
    /// the written declaration of candidate `cand` and returns its recorded
    /// address-probe parameters `(param_idx, s_template, Vec<(arg_j, own_p_idx, member_name)>)`
    /// on success.
    fn signature_is_inert(&self, cand: DeclId) -> Option<Vec<(usize, AddrProbeSpec)>> {
        use kiln_ast::types::ExcSpec;
        let ast = &self.ast;
        let (written_tmpl, pat) = self.written_candidate_decl(cand)?;
        let mut own_decls = Vec::new();
        let mut own_depth = None;
        if let Some(wt) = written_tmpl {
            let tinfo = ast.template_info(wt)?;
            let plist = ast.templates.param_list(tinfo.params);
            if plist.requires.is_some() || ast.templates.trailing_requires.contains(pat) {
                return None;
            }
            for p in ast.lists.iter::<DeclId>(plist.params) {
                if self.kind_of(p) != DeclKind::TemplateTypeParm
                    || self.template_default(p).is_some()
                    || ast.template_parm(p).is_some_and(|tp| tp.constraint.is_some())
                {
                    return None;
                }
                if own_depth.is_none() {
                    own_depth = ast.template_parm(p).map(|tp| tp.depth);
                }
                own_decls.push(p);
            }
        } else if ast.templates.trailing_requires.contains(pat) {
            return None;
        }
        if self.kind_of(pat) != DeclKind::CXXMethod || !self.is_static_method(pat) {
            return None;
        }
        let fdecl = ast.decls.function(pat)?;
        let param_decls: Vec<DeclId> = ast.lists.iter::<DeclId>(fdecl.params).collect();
        let fty = ast.decls.get(pat).ty()?;
        let proto = ast.types.proto(fty)?;
        if param_decls.len() != ast.types.params(proto).len() {
            return None;
        }
        if !matches!(
            ast.types.exc_spec(proto),
            ExcSpec::None
                | ExcSpec::BasicNoexcept
                | ExcSpec::Nothrow
                | ExcSpec::DynamicNone
                | ExcSpec::NothrowAttr
        ) {
            return None;
        }
        let own = (own_decls.as_slice(), own_depth);
        if self.type_has_placeholder(proto.ret(), 0) || !self.inert_type(proto.ret(), own, false, 0)
        {
            return None;
        }
        let mut addr_probes = Vec::new();
        for (i, &p_decl) in param_decls.iter().enumerate() {
            if self.is_pack_decl(p_decl)
                || ast.decls.param(p_decl).is_some_and(|pd| pd.default_arg.is_some())
            {
                return None;
            }
            let pty = ast
                .decls
                .param(p_decl)
                .and_then(|pd| pd.original_ty)
                .or_else(|| ast.decls.get(p_decl).ty())?;
            if matches!(ast.types.view(pty.ty()), TypeView::PackExpansion { .. }) {
                return None;
            }
            // Shapes (i) and (ii) both require `inert_type` on the whole
            // written parameter type before stripping sugar (catches alias
            // template-ids whose canonical underlying type is non-dependent).
            if self.inert_type(pty, own, false, 0) {
                let stripped = self.strip_ref_and_sugar_for_inert(pty);
                if !self.is_instantiation_dependent_type(pty) && !self.type_has_placeholder(pty, 0)
                {
                    if ast.types.as_record(ast.types.canonical(stripped)).is_some() {
                        return None;
                    }
                    continue;
                }
                if matches!(ast.types.view(stripped.ty()), TypeView::Pointer(_)) {
                    continue;
                }
                return None;
            }
            // Shape (iii): address-probe parameter.
            let spec = self.address_probe_param(pty, own)?;
            addr_probes.push((i, spec));
        }
        Some(addr_probes)
    }

    fn strip_ref_and_sugar_for_inert(&self, mut ty: QualType) -> QualType {
        let types = &self.ast.types;
        for _ in 0..32 {
            match types.view(ty.ty()) {
                TypeView::LValueRef(inner)
                | TypeView::RValueRef(inner)
                | TypeView::Paren(inner)
                | TypeView::ExtQual { base: inner, .. }
                | TypeView::Elaborated { named: inner, .. }
                | TypeView::Typedef { underlying: inner, .. }
                | TypeView::Using { underlying: inner, .. }
                | TypeView::SubstTemplateTypeParm { replacement: inner, .. } => ty = inner,
                TypeView::TemplateSpecialization { alias: true, underlying: Some(u), .. } => {
                    ty = u;
                }
                _ => break,
            }
        }
        ty
    }

    /// Closed predicate `addr_target_is_fixed(f, K)` (WP-4996 design §5):
    /// `f` is a direct member of `K`, and every member of `K` with `f`'s name
    /// is a plain non-template member function with no trailing requires-clause
    /// (on itself or its pattern chain), no placeholder in its written return
    /// type, and `exc_spec_is_fixed`.
    fn addr_target_is_fixed(&self, f: DeclId, k: DeclId) -> bool {
        let ast = &self.ast;
        let Some(k_def) = ast.definition(k) else { return false };
        if ast.decls.get(f).ctx().is_none_or(|c| ast.first(c) != ast.first(k_def)) {
            return false;
        }
        let target_name = ast.decls.get(f).name();
        let mut saw_f = false;
        for mem in ast.members(k_def) {
            if ast.decls.get(mem).name() != target_name {
                continue;
            }
            if ast.first(mem) == ast.first(f) {
                saw_f = true;
            }
            if self.kind_of(mem) != DeclKind::CXXMethod
                || ast.spec_info(mem).is_some()
                || ast.described_template(mem).is_some()
            {
                return false;
            }
            let check_fn_decl = |d: DeclId| -> bool {
                for r in ast.redecls_of(d) {
                    if ast.templates.trailing_requires.contains(r) {
                        return false;
                    }
                    let Some(ty) = ast.decls.get(r).ty() else { return false };
                    let Some(proto) = ast.types.proto(ty) else { return false };
                    if self.type_has_placeholder(proto.ret(), 0) {
                        return false;
                    }
                }
                true
            };
            if !check_fn_decl(mem) {
                return false;
            }
            let mut cur = mem;
            for step in 0..=32 {
                let Some(next) = ast.instantiated_from(cur).filter(|&p| p != cur) else { break };
                if step == 32 || !check_fn_decl(next) {
                    return false;
                }
                cur = next;
            }
            if !self.exc_spec_is_fixed(mem) {
                return false;
            }
        }
        saw_f
    }

    /// Positional read `addr_sites_proved(F)` (WP-4996 design §5): reads each
    /// address argument directly from the canonical concrete type of `F`'s
    /// address-probe parameter and checks `addr_target_is_fixed(f, K)`.
    fn addr_sites_proved(&self, f: DeclId, probes: &[(usize, AddrProbeSpec)]) -> bool {
        use kiln_ast::consts::{ConstValue, PtrBase, Scalar};
        let ast = &self.ast;
        let Some((_, f_spec)) = ast.spec_info(f) else { return false };
        let f_args = ast.types.args(ast.types.canonical_args(f_spec.args));
        let Some(fty) = ast.decls.get(f).ty() else { return false };
        let Some(fproto) = ast.types.proto(fty) else { return false };
        let fparams = ast.types.params(fproto);
        for (param_idx, (s_tmpl, sites)) in probes {
            let Some(&pty) = fparams.get(*param_idx) else { return false };
            let canon_pty = ast.types.canonical(pty);
            let TypeView::Pointer(pointee) = ast.types.view(canon_pty.ty()) else { return false };
            let TypeView::Record(d) = ast.types.view(ast.types.canonical(pointee).ty()) else {
                return false;
            };
            let Some((_, d_spec)) = ast.spec_info(d) else { return false };
            if ast.first(d_spec.template) != *s_tmpl {
                return false;
            }
            let d_args = ast.types.args(ast.types.canonical_args(d_spec.args));
            for &(arg_j, own_p_idx, _) in sites {
                let Some(a_j) = d_args.get(arg_j) else { return false };
                let ArgView::Value { value, .. } = a_j.view() else { return false };
                let ConstValue::Scalar(Scalar::Pointer {
                    base: PtrBase::Function(target_fn),
                    offset: 0,
                    ..
                }) = ast.consts.get(value)
                else {
                    return false;
                };
                let Some(k_arg) = f_args.get(own_p_idx) else { return false };
                let ArgView::Type(k_ty) = k_arg.view() else { return false };
                let Some(k_rec) = ast.types.as_record(ast.types.canonical(k_ty)) else {
                    return false;
                };
                if !self.addr_target_is_fixed(target_fn, k_rec) {
                    return false;
                }
            }
        }
        true
    }

    /// Closed predicate `failed_candidate_proved(ks, cand)` (WP-4996 design §5)
    /// for a non-selected candidate carrying an address-probe parameter.
    fn failed_candidate_proved(
        &self,
        ks: usize,
        cand_first: DeclId,
        probes: &[(usize, AddrProbeSpec)],
    ) -> bool {
        let ast = &self.ast;
        let is_type_like = |d: DeclId| {
            matches!(
                self.kind_of(d),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplate
                    | DeclKind::ClassTemplatePartialSpecialization
                    | DeclKind::Enum
                    | DeclKind::Typedef
                    | DeclKind::TypeAlias
                    | DeclKind::TypeAliasTemplate
            )
        };
        let mut found_deleg = false;
        for d in &self.key_scopes.scopes[ks].delegations {
            if d.kind != SubstKind::Deduction || ast.first(d.template) != cand_first {
                continue;
            }
            let Some(kid) = ast.written_refs.subst_key_of(d.kind, d.template, d.args, d.extra)
            else {
                return false;
            };
            let key = ast.written_refs.subst_key(kid);
            if key.unaccounted() != Some(0)
                || !matches!(key.outcome, SubstOutcome::Failed | SubstOutcome::Rejected)
            {
                return false;
            }
            let key_args = ast.types.args(ast.types.canonical_args(d.args));
            let mut k_recs = Vec::new();
            for (_, (_, sites)) in probes {
                for &(_, own_p_idx, target_name) in sites {
                    let Some(k_arg) = key_args.get(own_p_idx) else { return false };
                    let ArgView::Type(k_ty) = k_arg.view() else { return false };
                    let Some(k_rec) = ast.types.as_record(ast.types.canonical(k_ty)) else {
                        return false;
                    };
                    if let Some(k_def) = ast.definition(k_rec) {
                        for mem in ast.members(k_def) {
                            if ast.decls.get(mem).name() == target_name
                                && !self.addr_target_is_fixed(mem, k_rec)
                            {
                                return false;
                            }
                        }
                    }
                    if !k_recs.contains(&k_rec) {
                        k_recs.push(k_rec);
                    }
                }
            }
            if k_recs.is_empty() {
                return false;
            }
            let check_decl = |decl: DeclId| -> bool {
                if is_type_like(decl) {
                    return true;
                }
                self.kind_of(decl) == DeclKind::CXXMethod
                    && k_recs.iter().any(|&k| self.addr_target_is_fixed(decl, k))
            };
            for row in ast.written_refs.subst_rows(kid) {
                if let Some(ent) = row.entity
                    && !check_decl(ent)
                {
                    return false;
                }
                if let Some(fnd) = row.found
                    && !check_decl(fnd)
                {
                    return false;
                }
                if let Some(rs) = row.routes {
                    for r in ast.written_refs.routes_of(rs) {
                        if !check_decl(r.found) {
                            return false;
                        }
                    }
                }
            }
            found_deleg = true;
        }
        found_deleg
    }

    /// Default-deny predicate `exc_spec_is_fixed` (WP-4996 design §5).
    fn exc_spec_is_fixed(&self, f: DeclId) -> bool {
        use kiln_ast::decl::Defaulted;
        use kiln_ast::types::{ExcSpec, NoexceptValue};
        let ast = &self.ast;
        let kind = self.kind_of(f);
        if !kind.is_function()
            || matches!(kind, DeclKind::CXXConstructor | DeclKind::CXXDestructor)
            || ast.decls.get(f).has(DeclFlags::IMPLICIT)
            || !ast.decls.function(f).is_some_and(|fd| fd.spec.defaulted() == Defaulted::No)
        {
            return false;
        }
        let Some(fty) = ast.decls.get(f).ty() else { return false };
        let Some(fproto) = ast.types.proto(fty) else { return false };
        if matches!(
            ast.types.exc_spec(fproto),
            ExcSpec::Deferred(_) | ExcSpec::DependentNoexcept(_)
        ) {
            return false;
        }
        let check_decl = |d: DeclId, templated: bool| -> bool {
            for r in ast.redecls_of(d) {
                if ast.decls.get(r).has(DeclFlags::IMPLICIT)
                    || ast.decls.function(r).is_some_and(|fd| fd.spec.defaulted() != Defaulted::No)
                {
                    return false;
                }
                let Some(ty) = ast.decls.get(r).ty() else { return false };
                let Some(proto) = ast.types.proto(ty) else { return false };
                let is_t = templated
                    || ast.decls.get(r).has(DeclFlags::DEPENDENT_CTX)
                    || ast.described_template(r).is_some();
                let ok = match ast.types.exc_spec(proto) {
                    ExcSpec::None
                    | ExcSpec::Nothrow
                    | ExcSpec::DynamicNone
                    | ExcSpec::NothrowAttr
                    | ExcSpec::BasicNoexcept => true,
                    ExcSpec::NoexceptExpr { value, .. } if !is_t => {
                        !matches!(value, NoexceptValue::Dependent(_))
                    }
                    _ => false,
                };
                if !ok {
                    return false;
                }
            }
            true
        };
        if !check_decl(f, false) {
            return false;
        }
        let mut chain_start = Vec::new();
        if let Some((_, info)) = ast.spec_info(f)
            && let Some(pat) = ast.template_info(info.template).and_then(|t| t.pattern)
        {
            chain_start.push(pat);
        }
        if let Some(pat) = ast.instantiated_from(f).filter(|&p| p != f) {
            chain_start.push(pat);
        }
        for start in chain_start {
            let mut cur = start;
            for step in 0..=32 {
                if step == 32 {
                    return false;
                }
                if !check_decl(cur, true) {
                    return false;
                }
                match ast.instantiated_from(cur).filter(|&p| p != cur) {
                    Some(next) => cur = next,
                    None => break,
                }
            }
        }
        true
    }

    /// Default-deny predicate for non-templated records (WP-4996 design §5).
    fn non_templated_record(&self, rec: DeclId) -> bool {
        let ast = &self.ast;
        let Some(def) = ast.definition(rec) else { return false };
        let mut cur = Some(def);
        for step in 0..=32 {
            let Some(c) = cur else { return false };
            if step == 32 {
                return false;
            }
            let node = ast.decls.get(c);
            let kind = node.kind();
            if kind == DeclKind::TranslationUnit {
                return true;
            }
            if node.has(DeclFlags::DEPENDENT_CTX)
                || ast.instantiated_from(c).is_some_and(|p| ast.first(p) != ast.first(c))
                || kind.is_function()
                || ast.decls.record(c).is_some_and(|r| r.defn.contains(DefinitionBits::LAMBDA))
                || ast
                    .spec_info(c)
                    .is_some_and(|(_, info)| info.kind != SpecKind::ExplicitSpecialization)
            {
                return false;
            }
            cur = node.ctx();
        }
        false
    }

    /// Rule R1 (`sizeof(test<...>(literal))`) for `VarInit` keys (WP-4996 design §3).
    #[allow(
        clippy::too_many_lines,
        reason = "checks all six R1 default-deny proof conditions sequentially"
    )]
    fn is_closed_r1_sizeof_probe(&self, source: ExprId, concrete: ExprId, ks: usize) -> bool {
        let ast = &self.ast;
        let ex = &ast.exprs;
        if ex.trait_kind(source) != TraitKind::SizeOf
            || ex.get(concrete).kind() != ExprKind::UnaryExprOrTypeTraitExpr
            || ex.trait_kind(concrete) != TraitKind::SizeOf
            || ex.trait_type_arg(source).is_some()
            || ex.trait_type_arg(concrete).is_some()
        {
            return false;
        }
        let Some(&pat_child) = ex.children(source, &ast.lists).first() else { return false };
        let Some(&conc_child) = ex.children(concrete, &ast.lists).first() else { return false };
        let pat_call = self.strip_parens_only(pat_child);
        let conc_call = self.strip_parens_only(conc_child);
        if ex.get(pat_call).kind() != ExprKind::CallExpr
            || ex.get(conc_call).kind() != ExprKind::CallExpr
        {
            return false;
        }
        let scope = &self.key_scopes.scopes[ks];
        if scope.kind != SubstKind::VarInit {
            return false;
        }
        let owner_class = scope.home_ctx;
        if self.kind_of(owner_class) != DeclKind::CXXRecord {
            return false;
        }
        let Some(owner_def) = ast.definition(owner_class) else { return false };

        // R1.1: direct DeclRefExpr callee to static non-template member function M
        // or implicit instantiation (not explicit specialization) of static member
        // function template M of owner_class, recorded in a row of this scope,
        // with pattern callee unqualified or naming owner_class.
        let conc_callee = self.strip_fn_ptr_decay(ex.callee(conc_call));
        if ex.get(conc_callee).kind() != ExprKind::DeclRefExpr {
            return false;
        }
        let f = ex.decl(conc_callee);
        if self.kind_of(f) != DeclKind::CXXMethod || !self.is_static_method(f) {
            return false;
        }
        let m_decl = match ast.spec_info(f) {
            Some((_, info)) => {
                if info.kind != SpecKind::ImplicitInstantiation
                    || self.kind_of(info.template) != DeclKind::FunctionTemplate
                {
                    return false;
                }
                info.template
            }
            None => f,
        };
        if ast.decls.get(m_decl).ctx().is_none_or(|c| ast.first(c) != ast.first(owner_class)) {
            return false;
        }
        let want_f = ast.first(f);
        let Some(call_row) = self.key_scopes.scopes[ks]
            .rows
            .iter()
            .find(|r| r.entity.is_some_and(|e| ast.first(e) == want_f))
            .copied()
        else {
            return false;
        };
        if call_row.adl.is_some() || call_row.udir.is_some() {
            return false;
        }
        let pat_callee = self.strip_parens_only(ex.callee(pat_call));
        let (pat_nns, pat_targs) = match ex.get(pat_callee).kind() {
            ExprKind::UnresolvedLookupExpr => (
                ast.templates.expr_nns.get(pat_callee).copied(),
                ast.templates.expr_targs.get(pat_callee).copied(),
            ),
            ExprKind::DependentScopeDeclRefExpr => (
                NnsId::from_raw(ex.get(pat_callee).a()),
                ast.templates.expr_targs.get(pat_callee).copied(),
            ),
            ExprKind::DeclRefExpr => {
                let extra = ex.decl_ref_extra(pat_callee);
                (extra.and_then(|x| x.qualifier), extra.and_then(|x| x.template_args))
            }
            _ => return false,
        };
        if let Some(nns) = pat_nns
            && !self.nns_names_class_or_pattern(nns, owner_class)
        {
            return false;
        }

        // R1.2: candidate set = every member of owner_class with M's name; each
        // written declaration passes signature_is_inert.
        let target_name = ast.decls.get(m_decl).name();
        let mut seen_cands = FxHashSet::default();
        let mut cand_probes = Vec::new();
        for mem in ast.members(owner_def) {
            if ast.decls.get(mem).name() != target_name {
                continue;
            }
            let first = ast.first(mem);
            if !seen_cands.insert(first) {
                continue;
            }
            let Some(probes) = self.signature_is_inert(mem) else { return false };
            cand_probes.push((first, first == ast.first(m_decl), probes));
        }
        if cand_probes.is_empty() {
            return false;
        }
        if let Some(rs) = call_row.routes {
            let routes = ast.written_refs.routes_of(rs);
            if !routes.is_empty() {
                let mut route_cands = FxHashSet::default();
                for r in routes {
                    let rf = ast.first(r.found);
                    if !seen_cands.contains(&rf) {
                        return false;
                    }
                    route_cands.insert(rf);
                }
                if route_cands.len() != seen_cands.len() {
                    return false;
                }
            }
        }
        if ex.get(pat_callee).kind() == ExprKind::UnresolvedLookupExpr {
            let pat_owner = ast
                .spec_info(owner_class)
                .and_then(|(_, i)| ast.template_info(i.template).and_then(|t| t.pattern))
                .or_else(|| ast.instantiated_from(owner_class));
            for d in ast.unresolved_decls(pat_callee) {
                if ast.decls.get(d).name() != target_name {
                    return false;
                }
                if !matches!(self.kind_of(d), DeclKind::FunctionTemplate | DeclKind::CXXMethod) {
                    return false;
                }
                if let Some(po) = pat_owner
                    && ast.decls.get(d).ctx().is_none_or(|c| ast.first(c) != ast.first(po))
                {
                    return false;
                }
            }
        }

        // R1.3: every explicit template argument written on pattern callee is an inert type.
        if let Some(targs) = pat_targs {
            for a in ast.types.args(targs) {
                match a.view() {
                    ArgView::Type(t) if self.inert_type(t, (&[], None), false, 0) => {}
                    _ => return false,
                }
            }
        }

        // R1.4: concrete arguments are scalar literals under parens/safe casts
        // and at most one static_cast to an inert scalar type; no CXXDefaultArgExpr.
        let Some(fty) = ast.decls.get(f).ty() else { return false };
        let Some(fproto) = ast.types.proto(fty) else { return false };
        let conc_args: Vec<ExprId> = ast.lists.iter::<ExprId>(ex.call_args(conc_call)).collect();
        let pat_args: Vec<ExprId> = ast.lists.iter::<ExprId>(ex.call_args(pat_call)).collect();
        if conc_args.len() != pat_args.len() {
            return false;
        }
        let nparams = fproto.num_params() as usize;
        if fproto.variadic() {
            if conc_args.len() < nparams {
                return false;
            }
        } else if conc_args.len() != nparams {
            return false;
        }
        for (&pa, &ca) in pat_args.iter().zip(&conc_args) {
            if !self.is_r1_literal_arg(pa, ca, false, 0) {
                return false;
            }
        }

        // R1.5: concrete parameter types (reference-stripped) are not records;
        // call canonical type is not a reference and has fixed layout.
        for &pty in ast.types.params(fproto) {
            let non_ref = ast.types.canonical(self.strip_ref_and_sugar_for_inert(pty));
            if ast.types.as_record(non_ref).is_some() {
                return false;
            }
        }
        let call_canon = ast.types.canonical(ex.get(conc_call).ty());
        if matches!(
            ast.types.view(call_canon.ty()),
            TypeView::LValueRef(_) | TypeView::RValueRef(_)
        ) || !self.type_has_fixed_layout(call_canon, &mut FxHashSet::default(), 0)
        {
            return false;
        }

        // R1.6: positional proof for every address-probe parameter on selected
        // and non-selected candidates.
        for (cand_first, is_selected, probes) in &cand_probes {
            if probes.is_empty() {
                continue;
            }
            let ok = if *is_selected {
                self.addr_sites_proved(f, probes)
            } else {
                self.failed_candidate_proved(ks, *cand_first, probes)
            };
            if !ok {
                return false;
            }
        }
        true
    }

    fn strip_fn_ptr_decay(&self, mut e: ExprId) -> ExprId {
        let ex = &self.ast.exprs;
        for _ in 0..32 {
            match ex.get(e).kind() {
                ExprKind::ParenExpr => e = ex.operand(e),
                ExprKind::ImplicitCastExpr
                    if ex.cast_kind(e) == CastKind::FunctionToPointerDecay =>
                {
                    e = ex.operand(e);
                }
                _ => break,
            }
        }
        e
    }

    fn nns_names_class_or_pattern(&self, nns: NnsId, owner_class: DeclId) -> bool {
        use kiln_ast::types::Nns;
        let ast = &self.ast;
        let Nns::Type { prefix, ty, .. } = ast.types.nns_view(nns) else { return false };
        if let Some(p) = prefix
            && !self.inert_nns(p, (&[], None), 0)
        {
            return false;
        }
        let owner_first = ast.first(owner_class);
        let owner_pat = ast
            .spec_info(owner_class)
            .and_then(|(_, i)| ast.template_info(i.template).and_then(|t| t.pattern))
            .or_else(|| ast.instantiated_from(owner_class))
            .map(|p| ast.first(p));
        let matches_rec = |d: DeclId| {
            let f = ast.first(d);
            f == owner_first || owner_pat == Some(f)
        };
        match ast.types.view(ast.types.canonical(ty).ty()) {
            TypeView::Record(d) => matches_rec(d),
            TypeView::InjectedClassName { pattern, .. } => matches_rec(pattern),
            _ => match ast.types.view(ty.ty()) {
                TypeView::InjectedClassName { pattern, .. } => matches_rec(pattern),
                TypeView::TemplateSpecialization { name, .. } => {
                    ast.types.template_decl(name).is_some_and(|td| {
                        ast.spec_info(owner_class)
                            .is_some_and(|(_, i)| ast.first(i.template) == ast.first(td))
                    })
                }
                _ => false,
            },
        }
    }

    fn is_r1_literal_arg(
        &self,
        pat: ExprId,
        conc: ExprId,
        used_static_cast: bool,
        depth: u32,
    ) -> bool {
        if depth > 32 {
            return false;
        }
        let ex = &self.ast.exprs;
        let pat = self.strip_parens_only(pat);
        let conc = self.strip_parens_only(conc);
        if ex.get(pat).kind() == ExprKind::ImplicitCastExpr {
            return is_safe_builtin_cast(ex.cast_kind(pat), true)
                && self.is_r1_literal_arg(ex.operand(pat), conc, used_static_cast, depth + 1);
        }
        match ex.get(conc).kind() {
            ExprKind::IntegerLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CharacterLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CXXNullPtrLiteralExpr => {
                matches!(
                    ex.get(pat).kind(),
                    ExprKind::IntegerLiteral
                        | ExprKind::CXXBoolLiteralExpr
                        | ExprKind::CharacterLiteral
                        | ExprKind::FloatingLiteral
                        | ExprKind::CXXNullPtrLiteralExpr
                ) && self.is_r2_scalar_arg_type(ex.get(conc).ty())
            }
            ExprKind::ImplicitCastExpr => {
                is_safe_builtin_cast(ex.cast_kind(conc), false)
                    && self.is_r1_literal_arg(pat, ex.operand(conc), used_static_cast, depth + 1)
            }
            ExprKind::CXXStaticCastExpr => {
                if used_static_cast
                    || ex.get(pat).kind() != ExprKind::CXXStaticCastExpr
                    || !is_safe_builtin_cast(ex.cast_kind(conc), false)
                    || !self.is_r2_scalar_arg_type(ex.get(conc).ty())
                {
                    return false;
                }
                let pat_ty = ex.cast_written_type(pat).unwrap_or_else(|| ex.get(pat).ty());
                self.inert_type(pat_ty, (&[], None), false, 0)
                    && self.is_r1_literal_arg(ex.operand(pat), ex.operand(conc), true, depth + 1)
            }
            _ => false,
        }
    }

    /// Rule R2 (`noexcept(declval<Fn>()(declval<Args>()...))`) for
    /// `ConstexprBody` keys (WP-4996 design §4).
    #[allow(
        clippy::too_many_lines,
        reason = "checks all five R2 default-deny proof conditions sequentially"
    )]
    fn is_closed_r2_noexcept_functor_call(
        &self,
        source: ExprId,
        concrete: ExprId,
        ks: usize,
    ) -> bool {
        use kiln_ast::names::{DeclNameView, OverloadedOperator};
        let ast = &self.ast;
        let ex = &ast.exprs;
        if ex.get(concrete).kind() != ExprKind::CXXNoexceptExpr {
            return false;
        }
        let pat_call = self.strip_parens_only(ex.noexcept_operand(source));
        let conc_call = self.strip_parens_only(ex.noexcept_operand(concrete));

        // R2.1: concrete CXXOperatorCallExpr for operator(), pattern CallExpr
        // whose callee is the object expression; selected function f is a
        // non-template, non-static member function in a row of ks.
        if ex.get(conc_call).kind() != ExprKind::CXXOperatorCallExpr
            || ex.operator_call_op(conc_call) != OverloadedOperator::Call
        {
            return false;
        }
        let mut all_conc = ast.lists.iter::<ExprId>(ex.call_args(conc_call));
        let Some(conc_obj) = all_conc.next() else { return false };
        let conc_args: Vec<ExprId> = all_conc.collect();
        let Some(f) = self.callee_decl(conc_call) else { return false };
        if self.kind_of(f) != DeclKind::CXXMethod
            || self.is_static_method(f)
            || ast.spec_info(f).is_some()
            || ast.described_template(f).is_some()
            || ast.names.view(ast.decls.get(f).name())
                != DeclNameView::Operator(OverloadedOperator::Call)
            || !self.scope_has_row_entity(ks, f)
        {
            return false;
        }
        if ex.get(pat_call).kind() != ExprKind::CallExpr {
            return false;
        }
        let pat_obj = ex.callee(pat_call);
        let pat_args: Vec<ExprId> = ast.lists.iter::<ExprId>(ex.call_args(pat_call)).collect();

        // R2.2: object expression is declval-shaped (under parens / NoOp qual cast only);
        // its cv/ref-stripped type is non-templated record R declaring >=1 operator(), all plain.
        let mut inner_obj = conc_obj;
        for _ in 0..32 {
            match ex.get(inner_obj).kind() {
                ExprKind::ParenExpr => inner_obj = ex.operand(inner_obj),
                ExprKind::ImplicitCastExpr if ex.cast_kind(inner_obj) == CastKind::NoOp => {
                    inner_obj = ex.operand(inner_obj);
                }
                _ => break,
            }
        }
        if !self.is_declval_shaped(pat_obj, inner_obj) {
            return false;
        }
        let obj_ty =
            ast.types.canonical(self.strip_ref_and_sugar_for_inert(ex.get(inner_obj).ty()));
        let Some(rec) = ast.types.as_record(obj_ty) else { return false };
        if !self.non_templated_record(rec) {
            return false;
        }
        let Some(rec_def) = ast.definition(rec) else { return false };
        if ast.decls.get(f).ctx().is_none_or(|c| ast.first(c) != ast.first(rec_def)) {
            return false;
        }
        let mut saw_call_op = false;
        for mem in ast.members(rec_def) {
            if ast.names.view(ast.decls.get(mem).name())
                != DeclNameView::Operator(OverloadedOperator::Call)
            {
                continue;
            }
            if self.kind_of(mem) != DeclKind::CXXMethod
                || self.is_static_method(mem)
                || ast.spec_info(mem).is_some()
                || ast.described_template(mem).is_some()
            {
                return false;
            }
            saw_call_op = true;
        }
        if !saw_call_op {
            return false;
        }

        // R2.3: every other argument is declval-shaped or literal under safe builtin implicit
        // casts only, with arithmetic / nullptr_t / pointer-to-arithmetic-or-void type.
        let Some(fty) = ast.decls.get(f).ty() else { return false };
        let Some(fproto) = ast.types.proto(fty) else { return false };
        if fproto.variadic() || conc_args.len() != fproto.num_params() as usize {
            return false;
        }
        let Some(paired) = self.pair_r2_pattern_args(&pat_args, &conc_args) else {
            return false;
        };
        for (pa, ca) in paired {
            if !self.is_r2_argument(pa, ca) {
                return false;
            }
        }

        // R2.4: call's own type is a non-class type or a reference (no temporary destructor).
        let call_ty = ast.types.canonical(ex.get(conc_call).ty());
        if !matches!(ast.types.view(call_ty.ty()), TypeView::LValueRef(_) | TypeView::RValueRef(_))
        {
            let mut t = call_ty;
            while let TypeView::ConstantArray(a) = ast.types.view(ast.types.canonical(t).ty()) {
                t = a.elem;
            }
            if ast.types.as_record(t).is_some() {
                return false;
            }
        }

        // R2.5: exc_spec_is_fixed holds for f (declval callees checked inside is_declval_shaped).
        self.exc_spec_is_fixed(f)
    }

    fn pair_r2_pattern_args(
        &self,
        pat_args: &[ExprId],
        conc_args: &[ExprId],
    ) -> Option<Vec<(ExprId, ExprId)>> {
        let ex = &self.ast.exprs;
        let pack_pos: Vec<usize> = pat_args
            .iter()
            .enumerate()
            .filter_map(|(i, &p)| {
                (ex.get(self.strip_parens_only(p)).kind() == ExprKind::PackExpansionExpr)
                    .then_some(i)
            })
            .collect();
        match pack_pos.as_slice() {
            [] => {
                if pat_args.len() != conc_args.len() {
                    return None;
                }
                Some(pat_args.iter().copied().zip(conc_args.iter().copied()).collect())
            }
            &[idx] => {
                let prefix = idx;
                let suffix = pat_args.len() - idx - 1;
                if conc_args.len() < prefix + suffix {
                    return None;
                }
                let pack_pat = ex.operand(self.strip_parens_only(pat_args[idx]));
                let mut out = Vec::with_capacity(conc_args.len());
                for i in 0..prefix {
                    out.push((pat_args[i], conc_args[i]));
                }
                for &ca in &conc_args[prefix..conc_args.len() - suffix] {
                    out.push((pack_pat, ca));
                }
                for i in 0..suffix {
                    out.push((pat_args[idx + 1 + i], conc_args[conc_args.len() - suffix + i]));
                }
                Some(out)
            }
            _ => None,
        }
    }

    fn is_r2_scalar_arg_type(&self, ty: QualType) -> bool {
        use kiln_ast::types::BuiltinType;
        let types = &self.ast.types;
        let stripped = types.canonical(self.strip_ref_and_sugar_for_inert(ty));
        if types.is_arithmetic(stripped) {
            return true;
        }
        match types.view(stripped.ty()) {
            TypeView::Builtin(BuiltinType::NullPtr) => true,
            TypeView::Pointer(pt) => {
                let pc = types.canonical(pt);
                types.is_arithmetic(pc)
                    || matches!(types.view(pc.ty()), TypeView::Builtin(BuiltinType::Void))
            }
            _ => false,
        }
    }

    fn is_r2_argument(&self, pat: ExprId, conc: ExprId) -> bool {
        let ex = &self.ast.exprs;
        let mut cur = conc;
        for step in 0..=32 {
            if step == 32 || !self.is_r2_scalar_arg_type(ex.get(cur).ty()) {
                return false;
            }
            match ex.get(cur).kind() {
                ExprKind::ParenExpr => cur = ex.operand(cur),
                ExprKind::ImplicitCastExpr => {
                    if !is_safe_builtin_cast(ex.cast_kind(cur), false) {
                        return false;
                    }
                    cur = ex.operand(cur);
                }
                ExprKind::IntegerLiteral
                | ExprKind::CXXBoolLiteralExpr
                | ExprKind::CharacterLiteral
                | ExprKind::FloatingLiteral
                | ExprKind::CXXNullPtrLiteralExpr => {
                    return matches!(
                        ex.get(self.strip_parens_only(pat)).kind(),
                        ExprKind::IntegerLiteral
                            | ExprKind::CXXBoolLiteralExpr
                            | ExprKind::CharacterLiteral
                            | ExprKind::FloatingLiteral
                            | ExprKind::CXXNullPtrLiteralExpr
                    );
                }
                ExprKind::CallExpr => return self.is_declval_shaped(pat, cur),
                _ => return false,
            }
        }
        false
    }

    /// Declval-shaped call predicate (WP-4996 design §4): zero-arg direct call
    /// to an implicit instantiation `g` of a single namespace-scope function
    /// template `G` (verified across every lookup result in the pattern's
    /// `UnresolvedLookupExpr`), zero parameters and no ellipsis, one inert
    /// type argument `X` whose call type and value category equal `X&&` after
    /// reference collapsing, with `exc_spec_is_fixed(g)`.
    fn is_declval_shaped(&self, pat: ExprId, conc: ExprId) -> bool {
        use kiln_ast::expr::ValueCategory;
        let ast = &self.ast;
        let ex = &ast.exprs;
        let pat = self.strip_parens_only(pat);
        let conc = self.strip_parens_only(conc);
        if ex.get(pat).kind() != ExprKind::CallExpr
            || ex.get(conc).kind() != ExprKind::CallExpr
            || ast.lists.iter::<ExprId>(ex.call_args(pat)).next().is_some()
            || ast.lists.iter::<ExprId>(ex.call_args(conc)).next().is_some()
        {
            return false;
        }
        let conc_callee = self.strip_fn_ptr_decay(ex.callee(conc));
        if ex.get(conc_callee).kind() != ExprKind::DeclRefExpr {
            return false;
        }
        let g = ex.decl(conc_callee);
        let Some((_, info)) = ast.spec_info(g) else { return false };
        if info.kind != SpecKind::ImplicitInstantiation
            || self.kind_of(info.template) != DeclKind::FunctionTemplate
        {
            return false;
        }
        let g_tmpl = ast.first(info.template);
        let Some(tmpl_ctx) = ast.decls.get(info.template).ctx() else { return false };
        if !matches!(
            self.kind_of(tmpl_ctx),
            DeclKind::TranslationUnit
                | DeclKind::Namespace
                | DeclKind::LinkageSpec
                | DeclKind::Export
        ) {
            return false;
        }
        let Some(g_ty) = ast.decls.get(g).ty() else { return false };
        let Some(g_proto) = ast.types.proto(g_ty) else { return false };
        if g_proto.num_params() != 0 || g_proto.variadic() {
            return false;
        }
        let conc_targs = ast.types.args(info.args);
        if conc_targs.len() != 1 {
            return false;
        }
        let ArgView::Type(x_ty) = conc_targs[0].view() else { return false };
        let pat_callee = self.strip_parens_only(ex.callee(pat));
        let pat_targs = match ex.get(pat_callee).kind() {
            ExprKind::UnresolvedLookupExpr => {
                if let Some(q) = ast.templates.expr_nns.get(pat_callee).copied()
                    && !self.is_namespace_only_nns(q, 0)
                {
                    return false;
                }
                let mut saw_any = false;
                for d in ast.unresolved_decls(pat_callee) {
                    if self.kind_of(d) != DeclKind::FunctionTemplate || ast.first(d) != g_tmpl {
                        return false;
                    }
                    saw_any = true;
                }
                if !saw_any {
                    return false;
                }
                ast.templates.expr_targs.get(pat_callee).copied()
            }
            ExprKind::DeclRefExpr => {
                let d = ex.decl(pat_callee);
                let matches_g = ast.first(d) == ast.first(g)
                    || ast.spec_info(d).is_some_and(|(_, i)| ast.first(i.template) == g_tmpl);
                if !matches_g {
                    return false;
                }
                let extra = ex.decl_ref_extra(pat_callee);
                if let Some(q) = extra.and_then(|x| x.qualifier)
                    && !self.is_namespace_only_nns(q, 0)
                {
                    return false;
                }
                extra.and_then(|x| x.template_args)
            }
            _ => return false,
        };
        let Some(pat_targs) = pat_targs else { return false };
        let pat_targs = ast.types.args(pat_targs);
        if pat_targs.len() != 1 {
            return false;
        }
        let ArgView::Type(pat_x) = pat_targs[0].view() else { return false };
        if !self.inert_type(pat_x, (&[], None), false, 0) {
            return false;
        }
        let x_canon = ast.types.canonical(x_ty);
        let (want_ty, want_vc) = match ast.types.view(x_canon.ty()) {
            TypeView::LValueRef(inner) => (ast.types.canonical(inner), ValueCategory::LValue),
            TypeView::RValueRef(inner) => (ast.types.canonical(inner), ValueCategory::XValue),
            _ => (x_canon, ValueCategory::XValue),
        };
        let node = ex.get(conc);
        ast.types.canonical(node.ty()) == want_ty
            && node.value_category() == want_vc
            && self.exc_spec_is_fixed(g)
    }

    /// Canonical `(template, args)` identity for a `SubstKind::BaseClause` key
    /// of concrete class instantiation `spec` (primary/partial class template
    /// specialization, member class template specialization, or depth-0 member
    /// class of a class template specialization; WP-4986).
    pub(crate) fn base_clause_key_identity(&self, spec: DeclId) -> Option<(DeclId, ArgListId)> {
        let ast = &self.ast;
        if ast.decls.get(spec).has(DeclFlags::DEPENDENT_CTX) {
            return None;
        }
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        if let Some((_, info)) = ast.spec_info(spec) {
            if info.kind == SpecKind::ExplicitSpecialization {
                return None;
            }
            let args = ast.types.canonical_args(info.args);
            if ast.types.arg_list_flags(args).intersects(dep) {
                return None;
            }
            return Some((ast.first(info.template), args));
        }
        let pat = ast.instantiated_from(spec).filter(|&p| p != spec)?;
        let parent = ast.decls.get(spec).ctx()?;
        if self.kind_of(parent) != DeclKind::CXXRecord {
            return None;
        }
        let (_, pinfo) = ast.spec_info(parent)?;
        if pinfo.kind == SpecKind::ExplicitSpecialization
            || ast.instantiated_from(pinfo.template).is_some()
        {
            return None;
        }
        let args = ast.types.canonical_args(pinfo.args);
        if ast.types.arg_list_flags(args).intersects(dep) {
            return None;
        }
        Some((ast.first(pat), args))
    }

    /// Whether pattern class definition `def` has at least one base-specifier
    /// that is not provably pure (and therefore warrants a `BaseClause` key
    /// when instantiated; WP-4986).
    pub(crate) fn def_has_non_pure_dependent_base(&mut self, def: DeclId) -> bool {
        if !self.ast.decls.get(def).has(DeclFlags::DEPENDENT_CTX) {
            return false;
        }
        let mut cache = std::mem::take(&mut self.key_scopes.purity_cache);
        cache.sync(self.ast.templates.partial_count());
        let mut walk = PurityWalk::default();
        let impure = self.pattern_has_non_pure_base(def, &mut cache, &mut walk) || walk.tainted;
        self.key_scopes.purity_cache = cache;
        impure
    }

    fn pattern_has_non_pure_base(
        &self,
        pat_def: DeclId,
        cache: &mut PurityCache,
        walk: &mut PurityWalk,
    ) -> bool {
        if let Some(&cached) = cache.pattern_base_impure.get(&pat_def) {
            return cached;
        }
        let ast = &self.ast;
        if !ast.decls.get(pat_def).has(DeclFlags::DEPENDENT_CTX) {
            return false;
        }
        let saved_tainted = walk.tainted;
        walk.tainted = false;
        if !ast.decls.record(pat_def).is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE)) {
            walk.tainted = true;
        }
        let impure = ast.decls.bases(pat_def, &ast.lists).any(|base| {
            base.pack_expansion
                || (self.is_dependent_type(base.ty)
                    && !self.dependent_base_type_is_pure(base.ty, 0, cache, walk))
        });
        let sub_tainted = walk.tainted;
        walk.tainted |= saved_tainted;
        if !sub_tainted {
            cache.pattern_base_impure.insert(pat_def, impure);
        }
        impure
    }

    /// The inherited declaration is known now, but its selection can
    /// depend on a base-specifier substituted outside the key. Pure base
    /// chains need no delegation; non-pure dependent bases delegate to their
    /// committed `BaseClause` keys in `out`, or return `Err(())` to fail closed.
    fn collect_base_clause_delegations(
        &self,
        class: DeclId,
        entity: DeclId,
        cache: &mut PurityCache,
        out: &mut Vec<SubstDelegation>,
    ) -> Result<(), ()> {
        let Some(owner) = self.decl_class_owner(entity) else { return Ok(()) };
        if self.ast.first(class) == self.ast.first(owner) {
            return Ok(());
        }
        let mut walk = PurityWalk::default();
        let mut visited = FxHashSet::default();
        self.walk_base_clause_delegations(class, 0, cache, &mut walk, &mut visited, out)
    }

    fn walk_base_clause_delegations(
        &self,
        class: DeclId,
        depth: u32,
        cache: &mut PurityCache,
        walk: &mut PurityWalk,
        visited: &mut FxHashSet<DeclId>,
        out: &mut Vec<SubstDelegation>,
    ) -> Result<(), ()> {
        let ast = &self.ast;
        if !visited.insert(ast.first(class)) {
            return Ok(());
        }
        if depth > 32 || !walk.tick() {
            return Err(());
        }
        let Some(def) = ast.definition(class) else {
            return Ok(());
        };
        if !ast.decls.record(def).is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE)) {
            return Err(());
        }
        if depth > 0 {
            self.collect_accepted_partial_delegation(class, out)?;
        }
        let mut needs_key = false;
        let mut cur = class;
        loop {
            if let Some(pat_def) = ast.definition(cur)
                && ast.decls.get(pat_def).has(DeclFlags::DEPENDENT_CTX)
            {
                let saved_tainted = walk.tainted;
                walk.tainted = false;
                let impure = self.pattern_has_non_pure_base(pat_def, cache, walk);
                let tainted = walk.tainted;
                walk.tainted |= saved_tainted;
                if impure || tainted {
                    needs_key = true;
                    break;
                }
            }
            let Some(pattern) = ast.instantiated_from(cur).filter(|&p| p != cur) else {
                break;
            };
            cur = pattern;
        }
        if needs_key {
            let Some((template, args)) = self.base_clause_key_identity(class) else {
                return Err(());
            };
            let Some(key_id) =
                ast.written_refs.subst_key_of(SubstKind::BaseClause, template, args, 0)
            else {
                return Err(());
            };
            if ast.written_refs.subst_key(key_id).unaccounted().is_none() {
                return Err(());
            }
            out.push(SubstDelegation { kind: SubstKind::BaseClause, template, args, extra: 0 });
        }
        for base in ast.decls.bases(def, &ast.lists) {
            if let Some(base_rec) = ast.types.as_record(base.ty) {
                self.walk_base_clause_delegations(base_rec, depth + 1, cache, walk, visited, out)?;
            }
        }
        Ok(())
    }

    /// Whether substituting a dependent base-specifier type cannot depend on
    /// lookup, constraints, non-structural partial selection, or impure value
    /// evaluation outside the key.
    fn dependent_base_type_is_pure(
        &self,
        ty: QualType,
        depth: u32,
        cache: &mut PurityCache,
        walk: &mut PurityWalk,
    ) -> bool {
        if !self.is_instantiation_dependent_type(ty) {
            return true;
        }
        if let Some(&cached) = cache.dep_type.get(&ty) {
            return cached;
        }
        if depth > 16 || !walk.tick() {
            walk.tainted = true;
            return false;
        }
        if !walk.active_dep_types.insert(ty) {
            walk.tainted = true;
            return false;
        }
        let saved_tainted = walk.tainted;
        walk.tainted = false;
        let ast = &self.ast;
        let pure =
            match ast.types.view(ty.ty()) {
                TypeView::Paren(inner)
                | TypeView::Typedef { underlying: inner, .. }
                | TypeView::Using { underlying: inner, .. }
                | TypeView::SubstTemplateTypeParm { replacement: inner, .. }
                | TypeView::Attributed { equivalent: inner, .. }
                | TypeView::InjectedClassName { injected: inner, .. }
                | TypeView::Pointer(inner)
                | TypeView::LValueRef(inner)
                | TypeView::RValueRef(inner)
                | TypeView::UnaryTransform { base: inner, .. } => {
                    self.dependent_base_type_is_pure(inner, depth + 1, cache, walk)
                }
                TypeView::Elaborated { nns, named, .. } => {
                    nns.is_none_or(|q| {
                        !ast.types.nns_flags(q).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                    }) && self.dependent_base_type_is_pure(named, depth + 1, cache, walk)
                }
                TypeView::TemplateTypeParm(d) => !self.is_pack_decl(d),
                TypeView::CanonTemplateTypeParm { pack: false, .. } => true,
                TypeView::TemplateSpecialization { name, args, underlying, alias } => {
                    ast.types.template_decl(name).map(|d| ast.first(d)).is_some_and(|tmpl| {
                        self.pure_template_head(tmpl)
                            && ast.types.args(args).iter().all(|&a| {
                                self.pure_template_arg_for_base(a, depth + 1, cache, walk)
                            })
                            && if alias {
                                self.kind_of(tmpl) == DeclKind::TypeAliasTemplate
                                    && underlying.is_some_and(|u| {
                                        self.dependent_base_type_is_pure(u, depth + 1, cache, walk)
                                    })
                            } else {
                                self.kind_of(tmpl) == DeclKind::ClassTemplate
                                    && self.class_template_selection_is_pure(
                                        tmpl,
                                        depth + 1,
                                        cache,
                                        walk,
                                    )
                            }
                    })
                }
                TypeView::DependentName { nns, name, .. } => {
                    if let Nns::Type { ty: qual_ty, prefix, .. } = ast.types.nns_view(nns) {
                        prefix.is_none_or(|q| {
                            !ast.types.nns_flags(q).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                        }) && self.dependent_base_type_is_pure(qual_ty, depth + 1, cache, walk)
                            && self.direct_class_template_of_type(qual_ty).is_some_and(|tmpl| {
                                self.class_template_member_type_is_pure(
                                    tmpl,
                                    name,
                                    depth + 1,
                                    cache,
                                    walk,
                                )
                            })
                    } else {
                        false
                    }
                }
                _ => false,
            };
        walk.active_dep_types.remove(&ty);
        let sub_tainted = walk.tainted;
        walk.tainted |= saved_tainted;
        if !sub_tainted {
            cache.dep_type.insert(ty, pure);
        }
        pure
    }

    fn direct_class_template_of_type(&self, mut ty: QualType) -> Option<DeclId> {
        let ast = &self.ast;
        for _ in 0..16 {
            match ast.types.view(ty.ty()) {
                TypeView::Paren(inner)
                | TypeView::Typedef { underlying: inner, .. }
                | TypeView::Using { underlying: inner, .. }
                | TypeView::Attributed { equivalent: inner, .. } => ty = inner,
                TypeView::Elaborated { nns, named, .. }
                    if nns.is_none_or(|q| {
                        !ast.types.nns_flags(q).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                    }) =>
                {
                    ty = named;
                }
                TypeView::TemplateSpecialization { name, alias: false, .. } => {
                    let tmpl = ast.first(ast.types.template_decl(name)?);
                    return (self.kind_of(tmpl) == DeclKind::ClassTemplate).then_some(tmpl);
                }
                _ => return None,
            }
        }
        None
    }

    fn pure_template_head(&self, tmpl: DeclId) -> bool {
        let ast = &self.ast;
        let Some(info) = ast.template_info(tmpl) else { return false };
        let pl = ast.templates.param_list(info.params);
        info.constraint.is_none()
            && pl.requires.is_none()
            && ast
                .lists
                .iter::<DeclId>(pl.params)
                .all(|p| ast.template_parm(p).is_some_and(|tp| tp.constraint.is_none()))
    }

    fn pure_template_arg_for_base(
        &self,
        arg: TemplateArg,
        depth: u32,
        cache: &mut PurityCache,
        walk: &mut PurityWalk,
    ) -> bool {
        if depth > 16 || !walk.tick() {
            walk.tainted = true;
            return false;
        }
        match arg.view() {
            ArgView::Type(t) => self.dependent_base_type_is_pure(t, depth + 1, cache, walk),
            ArgView::Value { .. } => true,
            ArgView::Expr { expr, .. } => {
                !self.expr_is_value_dependent(expr)
                    || self.is_pure_dependent_value_expr(expr, None, None, depth + 1, None)
            }
            ArgView::Pack(inner) => self
                .ast
                .types
                .args(inner)
                .iter()
                .all(|&a| self.pure_template_arg_for_base(a, depth + 1, cache, walk)),
            _ => false,
        }
    }

    /// A class template's selection is pure when it has no constraints and every
    /// partial specialization matches purely on type/value structure.
    fn class_template_selection_is_pure(
        &self,
        tmpl: DeclId,
        depth: u32,
        cache: &mut PurityCache,
        walk: &mut PurityWalk,
    ) -> bool {
        if let Some(&cached) = cache.class_template.get(&tmpl) {
            return cached;
        }
        if depth > 16 || !walk.tick() {
            walk.tainted = true;
            return false;
        }
        if !walk.active_class_templates.insert(tmpl) {
            walk.tainted = true;
            return false;
        }
        let saved_tainted = walk.tainted;
        walk.tainted = false;
        let ast = &self.ast;
        let pure = ast.templates.partials_of(tmpl).iter().all(|&idx| {
            if !walk.tick() {
                return false;
            }
            let Some(p) = ast.templates.partial(idx) else { return false };
            let pl = ast.templates.param_list(p.params);
            pl.requires.is_none()
                && ast
                    .lists
                    .iter::<DeclId>(pl.params)
                    .all(|param| ast.template_parm(param).is_some_and(|tp| tp.constraint.is_none()))
                && ast
                    .types
                    .args(p.args)
                    .iter()
                    .all(|&a| self.pure_structural_partial_arg(a, depth + 1, walk))
        });
        walk.active_class_templates.remove(&tmpl);
        let sub_tainted = walk.tainted;
        walk.tainted |= saved_tainted;
        if !sub_tainted {
            cache.class_template.insert(tmpl, pure);
        }
        pure
    }

    fn pure_structural_partial_arg(
        &self,
        arg: TemplateArg,
        depth: u32,
        walk: &mut PurityWalk,
    ) -> bool {
        if depth > 16 || !walk.tick() {
            walk.tainted = true;
            return false;
        }
        match arg.view() {
            ArgView::Type(t) => self.pure_structural_partial_type(t, depth + 1, walk),
            ArgView::Value { .. } => true,
            ArgView::Expr { expr, .. } => {
                let expr = self.strip_pure_value_wrappers(expr, true);
                !self.expr_is_value_dependent(expr)
                    || (self.ast.exprs.get(expr).kind() == ExprKind::DeclRefExpr
                        && self.kind_of(self.ast.exprs.decl(expr)) == DeclKind::NonTypeTemplateParm)
            }
            ArgView::Pack(inner) => self
                .ast
                .types
                .args(inner)
                .iter()
                .all(|&a| self.pure_structural_partial_arg(a, depth + 1, walk)),
            _ => false,
        }
    }

    fn pure_structural_partial_type(
        &self,
        ty: QualType,
        depth: u32,
        walk: &mut PurityWalk,
    ) -> bool {
        if !self.is_instantiation_dependent_type(ty) {
            return true;
        }
        if depth > 16 || !walk.tick() {
            walk.tainted = true;
            return false;
        }
        let ast = &self.ast;
        match ast.types.view(ty.ty()) {
            TypeView::TemplateTypeParm(_) | TypeView::CanonTemplateTypeParm { .. } => true,
            TypeView::Paren(inner)
            | TypeView::Typedef { underlying: inner, .. }
            | TypeView::Using { underlying: inner, .. }
            | TypeView::Attributed { equivalent: inner, .. }
            | TypeView::Pointer(inner)
            | TypeView::LValueRef(inner)
            | TypeView::RValueRef(inner)
            | TypeView::IncompleteArray(inner) => {
                self.pure_structural_partial_type(inner, depth + 1, walk)
            }
            TypeView::ConstantArray(a) => {
                self.pure_structural_partial_type(a.elem, depth + 1, walk)
            }
            TypeView::MemberPointer { pointee, class } => {
                self.pure_structural_partial_type(pointee, depth + 1, walk)
                    && self.pure_structural_partial_type(QualType::unqual(class), depth + 1, walk)
            }
            TypeView::Elaborated { nns, named, .. } => {
                nns.is_none_or(|q| {
                    !ast.types.nns_flags(q).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                }) && self.pure_structural_partial_type(named, depth + 1, walk)
            }
            TypeView::TemplateSpecialization { name, args, alias: false, .. } => {
                ast.types.template_decl(name).map(|d| ast.first(d)).is_some_and(|tmpl| {
                    self.kind_of(tmpl) == DeclKind::ClassTemplate
                        && self.pure_template_head(tmpl)
                        && ast
                            .types
                            .args(args)
                            .iter()
                            .all(|&a| self.pure_structural_partial_arg(a, depth + 1, walk))
                })
            }
            _ => false,
        }
    }

    fn class_template_member_type_is_pure(
        &self,
        tmpl: DeclId,
        name: Symbol,
        depth: u32,
        cache: &mut PurityCache,
        walk: &mut PurityWalk,
    ) -> bool {
        if let Some(&cached) = cache.template_member.get(&(tmpl, name)) {
            return cached;
        }
        if depth > 16 || !walk.tick() {
            walk.tainted = true;
            return false;
        }
        if !walk.active_template_members.insert((tmpl, name)) {
            walk.tainted = true;
            return false;
        }
        let saved_tainted = walk.tainted;
        walk.tainted = false;
        let ast = &self.ast;
        let pure = (|| {
            let Some(pat) = ast.template_info(tmpl).and_then(|i| i.pattern) else {
                walk.tainted = true;
                return false;
            };
            if !self.record_member_type_is_pure(pat, name, depth + 1, cache, walk) {
                return false;
            }
            ast.templates.partials_of(tmpl).iter().all(|&idx| {
                ast.templates.partial(idx).is_some_and(|p| {
                    self.record_member_type_is_pure(p.partial, name, depth + 1, cache, walk)
                })
            })
        })();
        walk.active_template_members.remove(&(tmpl, name));
        let sub_tainted = walk.tainted;
        walk.tainted |= saved_tainted;
        if !sub_tainted {
            cache.template_member.insert((tmpl, name), pure);
        }
        pure
    }

    fn record_member_type_is_pure(
        &self,
        class: DeclId,
        name: Symbol,
        depth: u32,
        cache: &mut PurityCache,
        walk: &mut PurityWalk,
    ) -> bool {
        if depth > 16 || !walk.tick() {
            walk.tainted = true;
            return false;
        }
        let ast = &self.ast;
        let def = ast
            .definition(class)
            .or_else(|| ast.spec_info(class).and_then(|(_, info)| ast.definition(info.from)));
        let Some(def) = def else {
            walk.tainted = true;
            return false;
        };
        if !ast.decls.record(def).is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE)) {
            walk.tainted = true;
            return false;
        }
        if !walk.active_records.insert((def, name)) {
            walk.tainted = true;
            return false;
        }
        let saved_tainted = walk.tainted;
        walk.tainted = false;
        let pure =
            (|| {
                let mut found_local = false;
                for d in ast.lookup_local(def, DeclName::ident(name)).iter() {
                    found_local = true;
                    if !matches!(self.kind_of(d), DeclKind::Typedef | DeclKind::TypeAlias) {
                        return false;
                    }
                    if !ast.decls.get(d).ty().is_some_and(|ty| {
                        self.dependent_base_type_is_pure(ty, depth + 1, cache, walk)
                    }) {
                        return false;
                    }
                }
                if found_local {
                    return !walk.tainted;
                }
                let mut any_base_has = false;
                for base in ast.decls.bases(def, &ast.lists) {
                    if base.pack_expansion {
                        return false;
                    }
                    if self.is_dependent_type(base.ty) {
                        if !self.dependent_base_type_is_pure(base.ty, depth + 1, cache, walk) {
                            return false;
                        }
                        if let Some(btmpl) = self.direct_class_template_of_type(base.ty)
                            && self.class_template_member_type_is_pure(
                                btmpl,
                                name,
                                depth + 1,
                                cache,
                                walk,
                            )
                        {
                            any_base_has = true;
                        }
                    } else if let Some(base_rec) = ast.types.as_record(base.ty)
                        && self.record_member_type_is_pure(base_rec, name, depth + 1, cache, walk)
                    {
                        any_base_has = true;
                    }
                    if walk.tainted {
                        return false;
                    }
                }
                any_base_has && !walk.tainted
            })();
        walk.active_records.remove(&(def, name));
        walk.tainted |= saved_tainted;
        pure
    }

    /// A resolved variable or enumerator can supply a value from another
    /// substitution. Inspect the source initializer because its dependence
    /// may be gone from the instantiated expression.
    fn has_dependent_initializer(&self, entity: DeclId) -> bool {
        let decls = &self.ast.decls;
        if decls.var(entity).is_none() && decls.enumerator(entity).is_none() {
            return false;
        }
        if self.dependent_object_init_unproved(entity, 0) {
            return true;
        }
        let concrete = self.ast.redecls_of(entity).find_map(|d| decls.var(d)?.init);
        let mut cur = entity;
        while let Some(pattern) = self.ast.instantiated_from(cur).filter(|&p| p != cur) {
            if self.ast.redecls_of(pattern).any(|d| {
                decls.var(d).and_then(|v| v.init).is_some_and(|init| {
                    self.expr_is_value_dependent(init)
                        && !self.is_pure_dependent_value_expr(init, concrete, None, 0, None)
                }) || (self.has_dependent_enumerator_value(d)
                    && !self.enumerator_value_is_proved(d, entity))
            }) {
                return true;
            }
            cur = pattern;
        }
        false
    }

    /// Whether variable `entity` (a variable template specialization or a
    /// static data member of a class specialization) initializes an object
    /// whose type is dependent in its pattern without a proof that the
    /// object's value is independent of template arguments (amended H4/X2,
    /// spec/ast.md §18.14.11, WP-5026). A written initializer that is not
    /// value-dependent proves only itself: the value of an object of a
    /// dependent class type also comes from that class's default member
    /// initializers, the selected constructor and (for a polymorphic class)
    /// its overriders, and a conversion to a dependent type can select a
    /// conversion function. Proved when the concrete initializer passes
    /// [`Self::concrete_init_is_proved`] and the concrete class (if any)
    /// passes [`Self::class_value_init_proved`]; there is no key kind for
    /// those parts, so anything else is unproved and charges its reader.
    /// Whatever its type, a variable whose initialization read a missed
    /// class ([`Self::end_var_init_reads`], WP-5058) is unproved: the
    /// expression a static proof walks records the overload resolution's
    /// choice, not the class definitions that made it.
    fn dependent_object_init_unproved(&self, entity: DeclId, depth: u32) -> bool {
        let ast = &self.ast;
        if ast.decls.var(entity).is_none() {
            return false;
        }
        if self.var_init_read_missed(entity) {
            return true;
        }
        if !self.var_pattern_type_dependent(entity) {
            return false;
        }
        if depth > 8 {
            return true;
        }
        let Some(ty) = ast.decls.get(entity).ty() else { return true };
        if let Some(record) = ast.types.as_record(self.base_element(ty))
            && !self.class_value_init_proved(record, &mut FxHashSet::default())
        {
            return true;
        }
        ast.redecls_of(entity)
            .find_map(|d| ast.decls.var(d)?.init)
            .is_some_and(|init| !self.concrete_init_is_proved(init, depth))
    }

    /// Whether variable `entity` is instantiated from a pattern whose
    /// declared type is instantiation-dependent (a variable template of
    /// type `T`, a class template's static data member of type `T`): its
    /// value is then proved by [`Self::concrete_init_is_proved`] rather
    /// than by its keys.
    fn var_pattern_type_dependent(&self, entity: DeclId) -> bool {
        let ast = &self.ast;
        let spec_pattern = ast.spec_info(entity).map(|(_, info)| {
            if info.kind == SpecKind::ExplicitSpecialization {
                entity
            } else {
                self.var_pattern_def(entity).unwrap_or(info.from)
            }
        });
        let dependent_type = |d: DeclId| {
            d != entity
                && ast.decls.get(d).ty().is_some_and(|t| self.is_instantiation_dependent_type(t))
        };
        let mut dependent = spec_pattern.is_some_and(dependent_type);
        let mut cur = entity;
        while !dependent && let Some(pattern) = ast.instantiated_from(cur).filter(|&p| p != cur) {
            dependent = dependent_type(pattern);
            cur = pattern;
        }
        dependent
    }

    /// Whether the initialization of variable `entity`, or the written
    /// initializer of a pattern it is instantiated from, read a missed
    /// class (its bit in `extent_miss`, WP-5058).
    fn var_init_read_missed(&self, entity: DeclId) -> bool {
        let ast = &self.ast;
        if self.templ.extent_miss.is_empty() {
            return false;
        }
        let missed = |d: DeclId| self.templ.extent_miss.contains(&ast.first(d));
        if missed(entity) {
            return true;
        }
        if let Some((_, info)) = ast.spec_info(entity)
            && info.kind != SpecKind::ExplicitSpecialization
            && (missed(info.from) || self.var_pattern_def(entity).is_some_and(missed))
        {
            return true;
        }
        let mut cur = entity;
        for _ in 0..16 {
            let Some(pattern) = ast.instantiated_from(cur).filter(|&p| p != cur) else { break };
            if missed(pattern) {
                return true;
            }
            cur = pattern;
        }
        false
    }

    /// Whether every default member initializer an initialization of class
    /// `record` can use (its own fields, its bases' and its class-typed
    /// fields', transitively) is proved, the class is not a polymorphic
    /// template specialization (a virtual call reaches an overrider no key
    /// records) and its completion has no extent summary bit (X3). Amended
    /// H4 (WP-5026).
    fn class_value_init_proved(&self, record: DeclId, seen: &mut FxHashSet<DeclId>) -> bool {
        let ast = &self.ast;
        let first = ast.first(record);
        if !seen.insert(first) {
            return true;
        }
        if seen.len() > 64 || self.templ.extent_miss.contains(&first) {
            return false;
        }
        let Some(def) = ast.definition(first) else { return true };
        let templated = ast.spec_info(first).is_some() || ast.instantiated_from(first).is_some();
        if templated
            && ast
                .decls
                .record(def)
                .is_some_and(|rec| rec.defn.contains(DefinitionBits::POLYMORPHIC))
        {
            return false;
        }
        for base in ast.decls.bases(def, &ast.lists) {
            if let Some(b) = ast.types.as_record(base.ty)
                && !self.class_value_init_proved(b, seen)
            {
                return false;
            }
        }
        for member in ast.decls.members(def) {
            if ast.decls.field(member).is_none() {
                continue;
            }
            if !self.field_nsdmi_is_proved(member) {
                return false;
            }
            if let Some(fty) = ast.decls.get(member).ty()
                && let Some(r) = ast.types.as_record(self.base_element(fty))
                && !self.class_value_init_proved(r, seen)
            {
                return false;
            }
        }
        true
    }

    /// Closed walk of the concrete initializer of a variable whose pattern
    /// type is dependent (amended H4, WP-5026): every node is transparent
    /// (the H5 list) or a construction, call, default argument, default
    /// member initializer or variable read whose part is proved. The
    /// written initializer itself was already proved (not value-dependent,
    /// or pure), so unevaluated operands are fixed.
    fn concrete_init_is_proved(&self, init: ExprId, depth: u32) -> bool {
        let ex = &self.ast.exprs;
        let mut pending = vec![init];
        while let Some(e) = pending.pop() {
            let mut descend = true;
            match ex.get(e).kind() {
                ExprKind::RequiresExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::TypeTraitExpr
                | ExprKind::ArrayTypeTraitExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::OffsetOfExpr => descend = false,
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let d = ex.decl(e);
                    if self.ast.decls.var(d).is_some()
                        && self.dependent_object_init_unproved(d, depth + 1)
                    {
                        return false;
                    }
                }
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::UserDefinedLiteral => {
                    if self
                        .callee_decl(e)
                        .is_none_or(|f| self.has_dependent_constexpr_definition(f))
                    {
                        return false;
                    }
                }
                ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXInheritedCtorInitExpr => {
                    if self.has_dependent_constexpr_definition(ex.constructor(e))
                        || self.is_polymorphic_template_spec_type(ex.get(e).ty())
                    {
                        return false;
                    }
                }
                ExprKind::CXXBindTemporaryExpr => {
                    if self.has_dependent_constexpr_definition(ex.bound_destructor(e)) {
                        return false;
                    }
                }
                ExprKind::CXXDefaultArgExpr => {
                    descend = false;
                    if !self.default_arg_is_proved(ex.default_arg_param(e)) {
                        return false;
                    }
                }
                ExprKind::CXXDefaultInitExpr => {
                    descend = false;
                    if self.has_dependent_default_member_init(e) {
                        return false;
                    }
                }
                k if is_transparent_eval_kind(k) => {}
                _ => return false,
            }
            if descend {
                ex.children_into(e, &self.ast.lists, &mut pending);
            }
        }
        true
    }

    /// An implicit enumerator counts up from the last explicit initializer.
    fn has_dependent_enumerator_value(&self, d: DeclId) -> bool {
        let decls = &self.ast.decls;
        let Some(enumerator) = decls.enumerator(d) else { return false };
        let previous = || {
            decls
                .members(decls.get(d).ctx()?)
                .take_while(|&member| member != d)
                .filter_map(|member| decls.enumerator(member)?.init)
                .last()
        };
        enumerator.init.or_else(previous).is_some_and(|e| self.expr_is_value_dependent(e))
    }

    /// The explicit initializer enumerator `d`'s value counts from, with the
    /// enumerator that wrote it: `d`'s own, else the last earlier one.
    fn enumerator_value_init(&self, d: DeclId) -> Option<(DeclId, ExprId)> {
        let decls = &self.ast.decls;
        if let Some(init) = decls.enumerator(d)?.init {
            return Some((d, init));
        }
        decls
            .members(decls.get(d).ctx()?)
            .take_while(|&member| member != d)
            .filter_map(|member| Some((member, decls.enumerator(member)?.init?)))
            .last()
    }

    /// Rule E1 (WP-5061, spec/ast.md §18.14.11): the value-dependent value
    /// of pattern enumerator `d` is proved for concrete enumerator `concrete`
    /// (a member of a class specialization) when the pattern initializer it
    /// counts from, paired with the concrete initializer at the same
    /// position (written by an instantiation of the same enumerator), is
    /// built from pure dependent value forms (`is_pure_dependent_value_expr`
    /// with no own parameters: literals, builtin operators, non-type
    /// template parameters, and `sizeof` / `alignof` of a template parameter
    /// whose concrete type has a fixed layout), and the pattern enumeration
    /// has no dependent fixed underlying type. Everything the value reads is
    /// then fixed by the specialization's arguments; a read of another
    /// enumerator, a variable, a call or any other form stays unproved.
    fn enumerator_value_is_proved(&self, d: DeclId, concrete: DeclId) -> bool {
        let ast = &self.ast;
        let decls = &ast.decls;
        let (Some(pe), Some(ce)) = (decls.get(d).ctx(), decls.get(concrete).ctx()) else {
            return false;
        };
        if decls.enumerator(concrete).is_none()
            || decls.get(concrete).has(DeclFlags::DEPENDENT_CTX)
            || decls.enumeration(pe).is_none_or(|e| {
                e.flags & EnumData::FIXED != 0
                    && e.int_type.is_none_or(|t| self.is_instantiation_dependent_type(t))
            })
        {
            return false;
        }
        // An enumeration without a fixed underlying type takes its
        // underlying and promoted type from every enumerator's value
        // ([dcl.enum]/7, [conv.prom]/3), so every value-dependent sibling,
        // paired by position, must be proved as well.
        let pattern: Vec<DeclId> =
            decls.members(pe).filter(|&m| decls.enumerator(m).is_some()).collect();
        let concrete_members: Vec<DeclId> =
            decls.members(ce).filter(|&m| decls.enumerator(m).is_some()).collect();
        pattern.len() == concrete_members.len()
            && pattern.iter().zip(&concrete_members).any(|(&p, &c)| p == d && c == concrete)
            && pattern.iter().zip(&concrete_members).all(|(&p, &c)| {
                !self.has_dependent_enumerator_value(p) || self.enumerator_init_is_pure(p, c)
            })
    }

    /// E1 for one enumerator: its value's initializer, paired with the
    /// concrete one written by an instantiation of the same enumerator, is
    /// a pure dependent value expression.
    fn enumerator_init_is_pure(&self, d: DeclId, concrete: DeclId) -> bool {
        let ast = &self.ast;
        let (Some((src_owner, source)), Some((conc_owner, conc))) =
            (self.enumerator_value_init(d), self.enumerator_value_init(concrete))
        else {
            return false;
        };
        let mut cur = conc_owner;
        let mut paired = false;
        for _ in 0..8 {
            match ast.instantiated_from(cur).filter(|&p| p != cur) {
                Some(p) if p == src_owner => {
                    paired = true;
                    break;
                }
                Some(p) => cur = p,
                None => break,
            }
        }
        paired && self.is_pure_dependent_value_expr(source, Some(conc), None, 0, None)
    }

    fn repeated_attempt_key(&mut self, s: &KeyScope, close: CloseKind<'_>) -> Option<SubstKeyId> {
        if !matches!(
            s.kind,
            SubstKind::PartialMatch
                | SubstKind::Satisfaction
                | SubstKind::Alias
                | SubstKind::DefaultArg
                | SubstKind::NttpType
        ) || self.key_scopes.image_builds != 0
        {
            return None;
        }
        let key = self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra)?;
        let previous = *self.ast.written_refs.subst_key(key);
        let partial_deduced_differs = s.kind == SubstKind::PartialMatch
            && matches!(
                (s.payload, previous.deduced()),
                (Some(cur), Some(prev))
                    if self.ast.types.canonical_args(cur) != self.ast.types.canonical_args(prev)
            );
        let refs = &mut self.ast.written_refs;
        match close {
            CloseKind::Aborted => None,
            CloseKind::Completed(outcome) => {
                if previous.outcome != outcome || s.skip_binding_diverged || partial_deduced_differs
                {
                    refs.mark_subst_diverged(key);
                }
                None
            }
            CloseKind::Failed { reason, reached, stable } => {
                let effective_reason =
                    if s.skip_failed_child.is_some() { FailReason::CHILD } else { reason };
                let changed = s.skip_binding_diverged
                    || previous.outcome != SubstOutcome::Failed
                    || !stable
                    || refs.subst_fail(key).is_none_or(|f| {
                        f.reason != effective_reason
                            || match s.skip_failed_child {
                                Some(child) => {
                                    f.entry.is_some()
                                        || f.child == SubstFail::NO_CHILD
                                        || refs.subst_delegations(key).get(usize::from(f.child))
                                            != Some(&child)
                                }
                                None => {
                                    f.child != SubstFail::NO_CHILD || f.entry != s.skip_failed_entry
                                }
                            }
                    })
                    || (previous.unaccounted() == Some(0)
                        && reached.iter().any(|&w| !attempt_rows_cover(refs.subst_rows(key), w)));
                if changed {
                    refs.mark_subst_diverged(key);
                }
                (previous.outcome == SubstOutcome::Failed).then_some(key)
            }
        }
    }

    /// Shadow-compares a `Skip` repeat of a committed failed identity under
    /// `KILN_VERIFY_WRITTEN_REFS=1` (WP-4670 PR 5). Records any row or
    /// delegation mismatch that production `Skip` did not already flag as
    /// `diverged`, without mutating `WrittenRefs` or failing valid code.
    ///
    /// A repeat can legitimately omit `SubstKind::Deduction` or
    /// `SubstKind::PartialMatch` delegations that only ran during the first
    /// attempt's uncached class/variable instantiation (the repeat reuses that
    /// cached specialization without re-instantiating its body). Every
    /// delegation the repeat does record must appear in the committed
    /// delegation list in the same relative order, and omitting any
    /// `Alias`/`DefaultArg`/`Satisfaction`/`NttpType` delegation still reports
    /// a mismatch.
    fn compare_shadow_failed_repeat(
        &mut self,
        s: &KeyScope,
        close: CloseKind<'_>,
        existing: SubstKeyId,
    ) {
        if !matches!(close, CloseKind::Failed { .. })
            || self.ast.written_refs.subst_diverged(existing)
        {
            return;
        }
        let refs = &self.ast.written_refs;
        let rows_differ = !self.repeat_rows_equal(refs.subst_rows(existing), &s.rows, &s.call_args);
        let delegations_differ = !shadow_repeat_delegations_consistent(
            refs.subst_delegations(existing),
            s.delegations.as_slice(),
        );
        if rows_differ || delegations_differ {
            self.key_scopes.shadow_failed_repeats.push(ShadowFailedRepeat {
                key: existing,
                kind: s.kind,
                template: s.template,
                rows_differ,
                delegations_differ,
            });
        }
    }

    fn finish_failed_key(
        &mut self,
        s: &mut KeyScope,
        reason: FailReason,
        reached: &[WrittenRefId],
        pending_left: usize,
    ) -> Option<SubstKeyId> {
        enum FirstFailure {
            Lookup(WrittenRefId),
            Child(u32),
        }
        if let Some(existing) =
            self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra)
        {
            let committed = self.ast.written_refs.subst_rows(existing);
            let binding_differs = s.rows.iter().any(|r| {
                let concrete = r.entity.is_some() || r.flags & SPEC_BUILTIN != 0;
                concrete
                    && !rows_cover_written_binding(
                        &self.ast,
                        committed,
                        r.entry,
                        r.entity,
                        r.found,
                        r.flags & SPEC_BUILTIN != 0,
                    )
            });
            let refs = &mut self.ast.written_refs;
            let previous = *refs.subst_key(existing);
            if previous.outcome != SubstOutcome::Failed
                || binding_differs
                || (previous.unaccounted() == Some(0)
                    && reached.iter().any(|&w| !attempt_rows_cover(refs.subst_rows(existing), w)))
            {
                refs.mark_subst_diverged(existing);
            }
            return (previous.outcome == SubstOutcome::Failed).then_some(existing);
        }
        if self.key_scopes.shadow_alias_replays != 0 || s.shadow_dependent {
            return None;
        }
        // Only a nested key queues instantiations lazily (WP-5039), and a
        // nested key closes completed or aborted, never failed.
        debug_assert_eq!(s.inst_materialized, s.inst_given.len(), "a failed key has no queue");
        if s.poisoned
            || self.inst.fatal
            || self.diags.error_count() != s.errors
            || self
                .ast
                .types
                .arg_list_flags(s.args)
                .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK)
            || self.written_key_pattern_region(s.region_decl, s.kind).is_none()
            || (s.rows.is_empty() && s.delegations.is_empty() && s.misses == 0)
        {
            self.ast.written_refs.note_subst_not_completed(s.kind);
            return None;
        }
        let first_failure = s.events.iter().find_map(|event| match *event {
            ScopeEvent::FailedLookup(w) | ScopeEvent::FailedSite(w) => {
                Some(FirstFailure::Lookup(w))
            }
            ScopeEvent::FailedChild(index) => Some(FirstFailure::Child(index)),
            _ => None,
        });
        let (entry, child, reason) = match first_failure {
            Some(FirstFailure::Child(index)) => {
                // `SubstFail::NO_CHILD` (`u16::MAX`) collides with delegation
                // index 65535; withhold the key on overflow.
                let Some(child) = u16::try_from(index).ok().filter(|&c| c != SubstFail::NO_CHILD)
                else {
                    self.ast.written_refs.note_subst_not_completed(s.kind);
                    return None;
                };
                (None, child, FailReason::CHILD)
            }
            Some(FirstFailure::Lookup(w)) => (Some(w), SubstFail::NO_CHILD, reason),
            None => (None, SubstFail::NO_CHILD, reason),
        };
        let uncovered: FxHashSet<_> =
            reached.iter().copied().filter(|&w| !attempt_rows_cover(&s.rows, w)).collect();
        s.misses = s.misses.saturating_add(u16::try_from(uncovered.len()).unwrap_or(u16::MAX));
        if accounts_for_dependent_values(s.kind) {
            self.add_dependent_value_misses(s);
        } else if charges_constant_evaluation(s.kind) {
            self.add_constexpr_lookup_misses(s);
        }
        self.add_default_arg_delegation_miss(s);
        let prefix = if entry.is_some()
            || child != SubstFail::NO_CHILD
            || !matches!(reason, FailReason::MISMATCH | FailReason::CONSTRAINT)
        {
            AccountPrefix::UpToFailure(entry)
        } else {
            AccountPrefix::Full
        };
        let account = self.compute_key_account(s, pending_left, prefix);
        if self.ast.written_refs.subst_attempt_limit_reached() {
            self.ast.written_refs.note_subst_attempt_limit();
            self.ast.written_refs.note_subst_not_completed(s.kind);
            return None;
        }
        let failure = SubstFail { entry, child, reason };
        self.commit_recorded_key(s, SubstOutcome::Failed, &account, Some(failure))
    }

    fn commit_recorded_key(
        &mut self,
        s: &KeyScope,
        outcome: SubstOutcome,
        account: &KeyAccount,
        failure: Option<SubstFail>,
    ) -> Option<SubstKeyId> {
        let extra = if s.kind == SubstKind::PartialMatch {
            s.payload.map_or(0, RawId::raw)
        } else {
            s.extra
        };
        let id = self.ast.written_refs.commit_subst_with_account(
            s.kind,
            outcome,
            s.template,
            s.args,
            extra,
            &s.rows,
            &s.root,
            SubstAccountCommit {
                unaccounted: account.unaccounted,
                foreign: account.foreign,
                misses: s.misses,
                region_decl: (s.region_decl != s.template).then_some(s.region_decl),
                delegations: &s.delegations,
                not_reached: &account.not_reached,
                after_failure: &account.after_failure,
                failure,
                diverged: false,
                reach_short: &account.reach_short,
            },
        );
        if let Some(key_id) = id {
            if account.unaccounted != SUBST_NO_ACCOUNT {
                for &d in &s.delegations {
                    if !self.ast.written_refs.is_delegation_linked(&self.ast, d) {
                        self.ast.written_refs.note_subst_unlinked_delegation(key_id, d);
                    }
                }
            }
            if self.key_scopes.failed_attempts.is_some()
                && !s.shadow_failed
                && !s.dependent_args
                && s.kind != SubstKind::Satisfaction
            {
                let concrete = self
                    .ast
                    .written_refs
                    .subst_rows(key_id)
                    .iter()
                    .filter(|r| r.flags & SUBST_DEPENDENT == 0 && is_qualifying_subst_row(r))
                    .count() as u32;
                self.note_attempt_committed_rows(concrete.saturating_add(s.concrete_dedup_hits));
            }
        }
        id
    }

    fn finish_recorded_key(
        &mut self,
        s: &mut KeyScope,
        ok: bool,
        outcome: SubstOutcome,
        pending_left: usize,
    ) -> (Option<SubstKeyId>, bool) {
        let has_failed_lookup = s.events.iter().any(|e| matches!(e, ScopeEvent::FailedLookup(_)));
        let complete =
            ok && !s.poisoned && !has_failed_lookup && self.diags.error_count() == s.errors;
        if let Some(existing) =
            self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra)
        {
            if ok {
                self.mark_uncovered_repeated_rows(s, existing, outcome, complete);
            }
            return (None, false);
        }
        let shadow_replay = self.key_scopes.shadow_alias_replays != 0 || s.shadow_dependent;
        let mut withheld = false;
        let mut omit_parent_edge = false;
        let mut key = None;
        if complete {
            let pre_withheld = !s.dependent_args
                && matches!(s.kind, SubstKind::VarInit | SubstKind::ConstexprBody)
                && s.has_miss();
            self.charge_key_values(s, !pre_withheld);
            if pre_withheld {
                withheld = true;
            } else {
                let account = self.compute_key_account(s, pending_left, AccountPrefix::Full);
                if s.dependent_args {
                    let unsettled = s.rows.iter().any(|r| r.flags & SUBST_DEPENDENT != 0);
                    withheld = if s.kind == SubstKind::Alias {
                        account.unaccounted != 0
                            || unsettled
                            || !(s
                                .rows
                                .iter()
                                .any(|r| r.entity.is_some() || r.flags & SPEC_BUILTIN != 0)
                                || s.delegations.iter().any(|&d| {
                                    self.ast.written_refs.subst_delegation_key(d).is_some()
                                }))
                    } else {
                        account.silent || unsettled
                    };
                    // An unrecorded child can be omitted only when every lookup
                    // is accounted for and every concrete bound row has a `SpecRef`
                    // twin in `specs()` (which gets marked `unkeyed.<kind>` below).
                    // A silent child or a bound row without a `specs()` twin must
                    // keep the caller incomplete too.
                    let drops_unmirrored_bound = s.rows.iter().any(|r| {
                        (r.entity.is_some() || r.flags & SPEC_BUILTIN != 0)
                            && !s.events.iter().any(|e| {
                                matches!(
                                    *e,
                                    ScopeEvent::Twin(id, _)
                                        if self.ast.written_refs.spec(id).entry == r.entry
                                )
                            })
                    });
                    omit_parent_edge =
                        withheld && account.unaccounted == 0 && !drops_unmirrored_bound;
                } else if matches!(s.kind, SubstKind::VarInit | SubstKind::ConstexprBody)
                    && account.unaccounted != 0
                {
                    withheld = true;
                }
                if !withheld && !shadow_replay {
                    key = self.commit_recorded_key(s, outcome, &account, None);
                    if s.dependent_args && key.is_some() {
                        if account.unaccounted == SUBST_NO_ACCOUNT {
                            self.ast.written_refs.note_subst_dependent_no_account_commit();
                        }
                        if !s.rows.iter().any(is_qualifying_subst_row)
                            && s.delegations.is_empty()
                            && s.misses == 0
                        {
                            self.ast.written_refs.note_subst_inert_key_commit();
                        }
                    }
                }
            }
        }
        if key.is_none() {
            let refs = &mut self.ast.written_refs;
            if !shadow_replay {
                if withheld {
                    refs.note_subst_withheld_run();
                    if s.kind == SubstKind::DefaultArg {
                        refs.note_subst_withheld_default();
                    }
                } else {
                    refs.note_subst_not_completed(s.kind);
                }
            }
            if ok {
                for &event in &s.events {
                    if let ScopeEvent::Twin(id, kind) = event {
                        refs.update_spec(id, |r| r.unkeyed |= kind.bit());
                    }
                }
            } else if !shadow_replay && s.events.iter().any(|e| matches!(e, ScopeEvent::Twin(..))) {
                refs.note_subst_failed_run_no_remark();
            }
        }
        (key, omit_parent_edge)
    }

    /// Counts one miss per distinct expression the evaluation hook charged for
    /// `Alias` keys, linking any committed `VarInit` / `ConstexprBody` key.
    fn add_constexpr_lookup_misses(&self, s: &mut KeyScope) {
        let evaluated: FxHashSet<_> = s
            .events
            .iter()
            .filter_map(|event| match event {
                ScopeEvent::ConstexprLookup(expr) => Some(*expr),
                _ => None,
            })
            .collect();
        let mut delegs = Vec::new();
        for expr in evaluated {
            let linked = match self.ast.exprs.get(expr).kind() {
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::UserDefinedLiteral => {
                    self.callee_decl(expr).and_then(|f| self.collect_constexpr_body_delegation(f))
                }
                ExprKind::CXXBindTemporaryExpr => {
                    let ty = self.ast.exprs.get(expr).ty();
                    if self.is_polymorphic_template_spec_type(ty) {
                        None
                    } else {
                        self.collect_constexpr_body_delegation(
                            self.ast.exprs.bound_destructor(expr),
                        )
                    }
                }
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let d = self.ast.exprs.decl(expr);
                    if self.kind_of(d).is_function() {
                        self.collect_constexpr_body_delegation(d)
                    } else {
                        self.collect_var_init_delegation(d)
                    }
                }
                _ => None,
            };
            if let Some(d) = linked {
                delegs.push(d);
            } else if s.misses == 0 {
                s.misses = 1;
            }
        }
        for d in delegs {
            if !s.delegations.contains(&d) {
                s.delegations.push(d);
            }
        }
    }

    /// Counts the dependent value lookups a completed run reached
    /// (constant evaluation, initializers, incomplete partials).
    /// Gives a completed recorded scope `s` its queued instantiations (when
    /// `materialize`) and its value accounting's delegations and misses. A
    /// pre-withheld scope is not materialized (its key is withheld either
    /// way), but its value delegations are still forwarded at close (WP-5039).
    fn charge_key_values(&mut self, s: &mut KeyScope, materialize: bool) {
        if materialize {
            self.materialize_scope_inst_events(s);
        }
        if accounts_for_dependent_values(s.kind) {
            self.add_dependent_value_misses(s);
        } else if charges_constant_evaluation(s.kind) {
            self.add_constexpr_lookup_misses(s);
        }
        self.add_default_arg_delegation_miss(s);
    }

    /// A specialization formed with a default template argument has that
    /// default's value in its identity: the key whose substitution filled
    /// the default reads it, so a default whose own key is charged charges
    /// it too (spec/ast.md §18.14.11). One miss, whatever the number of
    /// charged defaults; an uncounted target is already unlinked. Every
    /// close that commits an account calls it: a completed key, a failed
    /// one and a function template deduction, passed or failed.
    fn add_default_arg_delegation_miss(&self, s: &mut KeyScope) {
        if s.has_miss() {
            return;
        }
        let refs = &self.ast.written_refs;
        let charged = s.delegations.iter().any(|&d| {
            d.kind == SubstKind::DefaultArg
                && refs
                    .subst_delegation_key(d)
                    .is_some_and(|k| refs.subst_key(k).unaccounted().is_some_and(|n| n != 0))
        });
        if charged {
            s.misses = 1;
        }
    }

    fn add_dependent_value_misses(&mut self, s: &mut KeyScope) {
        let evaluated: FxHashSet<_> = s
            .events
            .iter()
            .filter_map(|event| match event {
                ScopeEvent::ConstexprLookup(expr) => Some(*expr),
                _ => None,
            })
            .collect();
        let mut delegs = Vec::new();
        for expr in evaluated {
            if matches!(
                self.ast.exprs.get(expr).kind(),
                ExprKind::DeclRefExpr | ExprKind::MemberExpr
            ) {
                let d = self.ast.exprs.decl(expr);
                if (self.ast.decls.var(d).is_some() || self.ast.decls.enumerator(d).is_some())
                    && s.rows.iter().any(|r| r.entity == Some(d))
                {
                    continue;
                }
            }
            let linked = match self.ast.exprs.get(expr).kind() {
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::UserDefinedLiteral => {
                    self.callee_decl(expr).and_then(|f| self.collect_constexpr_body_delegation(f))
                }
                ExprKind::CXXBindTemporaryExpr => {
                    let ty = self.ast.exprs.get(expr).ty();
                    if self.is_polymorphic_template_spec_type(ty) {
                        None
                    } else {
                        self.collect_constexpr_body_delegation(
                            self.ast.exprs.bound_destructor(expr),
                        )
                    }
                }
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let d = self.ast.exprs.decl(expr);
                    if self.kind_of(d).is_function() {
                        self.collect_constexpr_body_delegation(d)
                    } else {
                        self.collect_var_init_delegation(d)
                    }
                }
                _ => None,
            };
            if let Some(d) = linked {
                delegs.push(d);
            } else if !s.has_miss() {
                s.misses = 1;
            }
        }
        if self.collect_row_binding_delegations(s, &mut delegs) && !s.has_miss() {
            s.misses = 1;
        }
        for d in delegs {
            s.push_delegation(d);
        }
    }

    /// The delegations of `s`'s rows' bindings
    /// ([`Self::binding_needs_miss_or_base_delegations`]), appended to
    /// `delegs`; true when a binding fails closed (its delegations are
    /// left out).
    fn collect_row_binding_delegations(
        &mut self,
        s: &KeyScope,
        delegs: &mut Vec<SubstDelegation>,
    ) -> bool {
        let mut cache = std::mem::take(&mut self.key_scopes.purity_cache);
        cache.sync(self.ast.templates.partial_count());
        let mut failed = false;
        for row in &s.rows {
            if let Some(d) = row.entity {
                let before = delegs.len();
                if self.binding_needs_miss_or_base_delegations(
                    d,
                    row.naming_class,
                    &mut cache,
                    delegs,
                ) {
                    delegs.truncate(before);
                    failed = true;
                }
            }
        }
        self.key_scopes.purity_cache = cache;
        failed
    }

    /// Before a completed key that accounts for dependent values drains
    /// its base-choice reads (rule L), records the delegations its rows'
    /// bindings make to `BaseClause` keys (WP-4986): a read is excused
    /// only by an edge the key records, and these edges are otherwise
    /// recorded when the account is computed, after the drain. The account
    /// computation derives the same set again (deduplicated).
    fn record_binding_edges_before_drain(&mut self, close: &CloseKind<'_>) {
        let Some(s) = self.key_scopes.scopes.last() else { return };
        if !matches!(close, CloseKind::Completed(_))
            || s.mode != KeyMode::Record
            || s.shadow_failed
            || !accounts_for_dependent_values(s.kind)
            || self.key_scopes.base_choice_reads.borrow().is_empty()
        {
            return;
        }
        let mut s = self.key_scopes.scopes.pop().expect("checked above");
        let mut delegs = Vec::new();
        let _ = self.collect_row_binding_delegations(&s, &mut delegs);
        for d in delegs {
            s.push_delegation(d);
        }
        self.key_scopes.scopes.push(s);
    }

    fn shadow_root_differs(&mut self, s: &KeyScope, existing: SubstKeyId) -> bool {
        let prev = self.ast.written_refs.subst_root(existing);
        match (s.root.as_slice(), prev) {
            ([cur], [prev]) => match (cur.as_type(), prev.as_type()) {
                (Some(a), Some(b)) => self.ast.types.canonical(a) != self.ast.types.canonical(b),
                _ => match (cur.as_args(), prev.as_args()) {
                    (Some(a), Some(b)) => {
                        self.ast.types.canonical_args(a) != self.ast.types.canonical_args(b)
                    }
                    _ => false,
                },
            },
            _ => false,
        }
    }

    /// Whether a recorded repeat's concrete bindings are not covered by the
    /// committed key's rows (point-of-use ADL can select another binding for
    /// the same canonical arguments).
    fn repeat_binding_differs(&self, s: &KeyScope, existing: SubstKeyId) -> bool {
        let previous = self.ast.written_refs.subst_rows(existing);
        s.rows.iter().any(|r| {
            let concrete = r.entity.is_some() || r.flags & SPEC_BUILTIN != 0;
            concrete
                && !rows_cover_written_binding(
                    &self.ast,
                    previous,
                    r.entry,
                    r.entity,
                    r.found,
                    r.flags & SPEC_BUILTIN != 0,
                )
        })
    }

    /// The `Skip`-mode binding and canonical-root divergence test (WP-4665)
    /// applied to a recorded repeat of a committed key.
    fn repeat_binding_or_root_differs(&mut self, s: &KeyScope, existing: SubstKeyId) -> bool {
        self.shadow_root_differs(s, existing) || self.repeat_binding_differs(s, existing)
    }

    fn mark_uncovered_repeated_rows(
        &mut self,
        s: &KeyScope,
        existing: SubstKeyId,
        outcome: SubstOutcome,
        complete: bool,
    ) {
        let root_differs = self.shadow_root_differs(s, existing);
        let binding_differs = self.repeat_binding_differs(s, existing);
        let refs = &mut self.ast.written_refs;
        let previous_outcome = refs.subst_key(existing).outcome;
        let previous = refs.subst_rows(existing);
        let unresolved_differs = s.rows.iter().any(|r| {
            r.flags & REF_UNRESOLVED != 0
                && !previous.iter().any(|p| p.entry == r.entry && p.flags & REF_UNRESOLVED != 0)
        });
        if previous_outcome != outcome
            || !complete
            || binding_differs
            || unresolved_differs
            || root_differs
        {
            refs.mark_subst_diverged(existing);
        }
        // Point-of-use ADL can select another binding for the same canonical
        // arguments. Match Skip-mode coverage against the first run's key.
        for &event in &s.events {
            if let ScopeEvent::Twin(id, kind) = event {
                let row = *self.ast.written_refs.spec(id);
                if !rows_cover_written_binding(
                    &self.ast,
                    self.ast.written_refs.subst_rows(existing),
                    row.entry,
                    row.entity,
                    row.found,
                    row.flags & SPEC_BUILTIN != 0,
                ) {
                    self.ast.written_refs.update_spec(id, |r| r.unkeyed |= kind.bit());
                }
            }
        }
    }

    /// Computes the close account and whether a region entry is silent
    /// (WP-4245 §5.2, §6.1, D1a, D7, D8, D9).
    #[allow(clippy::too_many_lines, reason = "key close completeness accounting")]
    fn compute_key_account(
        &mut self,
        s: &KeyScope,
        pending_left: usize,
        prefix: AccountPrefix,
    ) -> KeyAccount {
        let Some(region_key) = self.written_key_pattern_region(s.region_decl, s.kind) else {
            return KeyAccount { unaccounted: SUBST_NO_ACCOUNT, ..KeyAccount::default() };
        };
        // Lazily memoize sorted `R` per `(region_key, kind)`.
        let region_entries =
            self.key_scopes.region_cache.entry((region_key, s.kind)).or_insert_with(|| {
                let mut v: Vec<WrittenRefId> = self
                    .ast
                    .written_refs
                    .subst_region_for(region_key, s.kind)
                    .map(|(w, _, _)| w)
                    .collect();
                v.sort_unstable();
                v.dedup();
                v
            });
        let r_len = region_entries.len();
        let mut bound = vec![false; r_len];
        let mut outer = vec![false; r_len];
        let mut not_reached = vec![false; r_len];
        let mut reach_short_flag = vec![false; r_len];
        let mut reaches = vec![0u16; r_len];
        let mut credits = vec![0u16; r_len];
        let mut foreign = 0u16;
        let spans = self.ast.written_refs.subst_region_spans(region_key);
        let in_spans = |w: WrittenRefId| {
            let idx = w.index() as u32;
            spans.iter().any(|sp| sp.part.belongs_to(s.kind) && idx >= sp.lo && idx < sp.hi)
        };
        for row in &s.rows {
            if row.flags & SUBST_EXPANDED != 0 {
                continue;
            }
            if let Ok(i) = region_entries.binary_search(&row.entry) {
                if is_qualifying_subst_row(row) {
                    bound[i] = true;
                }
            } else if !in_spans(row.entry) {
                foreign = foreign.saturating_add(1);
            }
        }
        for &ev in &s.events {
            match ev {
                ScopeEvent::Reach(w) => {
                    if let Ok(i) = region_entries.binary_search(&w) {
                        reaches[i] = reaches[i].saturating_add(1);
                    }
                }
                ScopeEvent::Credit(w) => {
                    if let Ok(i) = region_entries.binary_search(&w) {
                        credits[i] = credits[i].saturating_add(1);
                    }
                }
                ScopeEvent::NotReached(w) => {
                    if let Ok(i) = region_entries.binary_search(&w) {
                        not_reached[i] = true;
                    }
                }
                ScopeEvent::ReachShort(w) => {
                    if let Ok(i) = region_entries.binary_search(&w) {
                        reach_short_flag[i] = true;
                    }
                }
                ScopeEvent::Defer(_)
                | ScopeEvent::ConstexprLookup(_)
                | ScopeEvent::FailedLookup(_)
                | ScopeEvent::FailedSite(_)
                | ScopeEvent::FailedChild(_)
                | ScopeEvent::Twin(_, _)
                | ScopeEvent::TokenLessTwin(_, _) => {}
            }
        }
        let ob = {
            let direct = self.ast.written_refs.subst_outer_bound_of(s.region_decl);
            if direct.is_empty() && s.region_decl != s.template {
                self.ast.written_refs.subst_outer_bound_of(s.template)
            } else {
                direct
            }
        };
        for o in ob {
            if let Ok(i) = region_entries.binary_search(&o.entry) {
                outer[i] = true;
            }
        }
        // A failed substitution accounts the reached prefix of its region;
        // entries after the last reached entry are recorded as after-failure.
        let reached_end = match prefix {
            AccountPrefix::Full => r_len,
            AccountPrefix::UpToFailure(Some(entry)) => region_entries
                .binary_search(&entry)
                .ok()
                .and_then(|failure| (failure..r_len).rfind(|&i| reaches[i] != 0 || bound[i]))
                .map_or(r_len, |i| i + 1),
            AccountPrefix::UpToFailure(None) => {
                (0..r_len).rfind(|&i| reaches[i] != 0 || bound[i]).map_or(0, |i| i + 1)
            }
        };
        let mut unacc_region = 0usize;
        let mut after_failure = Vec::new();
        let mut nr_out = Vec::new();
        let mut rs_out = Vec::new();
        for i in 0..r_len {
            let short = reach_short_flag[i] || (reaches[i] > 1 && credits[i] < reaches[i]);
            if short {
                rs_out.push(region_entries[i]);
                unacc_region += 1;
            } else if bound[i] || outer[i] {
                // Accounted (precedence: bound > outer > not-reached).
            } else if not_reached[i] {
                nr_out.push(region_entries[i]);
            } else if i >= reached_end {
                after_failure.push(region_entries[i]);
            } else {
                unacc_region += 1;
            }
        }
        let unlinked = s
            .delegations
            .iter()
            .filter(|&&d| !self.ast.written_refs.is_delegation_linked(&self.ast, d))
            .count();
        // If any deferred overload set remained pending at close without
        // already showing up as an unaccounted region entry, stay fail-closed.
        let total = unacc_region
            .saturating_add(usize::from(s.misses))
            .saturating_add(unlinked)
            .saturating_add(if unacc_region == 0 { pending_left } else { 0 });
        let unaccounted =
            u16::try_from(total).unwrap_or(SUBST_UNACCOUNTED_MAX).min(SUBST_UNACCOUNTED_MAX);
        let silent = unacc_region > rs_out.len();
        KeyAccount {
            unaccounted,
            foreign,
            not_reached: nr_out,
            reach_short: rs_out,
            silent,
            after_failure,
        }
    }

    /// Copies the dependent lookups already performed when the
    /// enclosing class instantiated a member alias template's type-id
    /// (WP-4657).
    pub(crate) fn replay_member_alias_type_rows(
        &mut self,
        id: KeyScopeId,
        context_pairs: &[(DeclId, DeclId)],
        failed: bool,
    ) {
        self.replay_member_enclosing_rows(
            id,
            SubstKind::Alias,
            RegionPart::AliasType,
            context_pairs,
            failed,
        );
    }

    /// Copies the dependent lookups already performed when the
    /// enclosing class instantiated a member template's default template
    /// argument (WP-4659).
    pub(crate) fn replay_member_default_arg_rows(
        &mut self,
        id: KeyScopeId,
        context_pairs: &[(DeclId, DeclId)],
        failed: bool,
    ) {
        self.replay_member_enclosing_rows(
            id,
            SubstKind::DefaultArg,
            RegionPart::DefaultArg,
            context_pairs,
            failed,
        );
    }

    /// Shared implementation for [`Self::replay_member_alias_type_rows`] and
    /// [`Self::replay_member_default_arg_rows`]: copies uncovered region rows
    /// from the exact enclosing class specialization(s) and computes member
    /// routes for class-member bindings, charging key-scoped misses whenever a
    /// required route is missing (fail-closed).
    fn replay_member_enclosing_rows(
        &mut self,
        id: KeyScopeId,
        kind: SubstKind,
        part: RegionPart,
        context_pairs: &[(DeclId, DeclId)],
        failed: bool,
    ) {
        if context_pairs.is_empty() || !self.key_scope_records(id) {
            return;
        }
        let scope = &self.key_scopes.scopes[id.0 as usize];
        let Some(region) = self.written_key_pattern_region(scope.region_decl, kind) else {
            return;
        };
        let refs = &self.ast.written_refs;
        let covered: FxHashSet<_> = scope
            .rows
            .iter()
            .filter(|row| row.flags & SUBST_EXPANDED == 0 && is_qualifying_subst_row(row))
            .map(|row| row.entry)
            .chain(scope.events.iter().filter_map(|event| match *event {
                ScopeEvent::NotReached(entry) => Some(entry),
                _ => None,
            }))
            .collect();
        let mut entries: Vec<_> = refs
            .subst_region_for(region, kind)
            .filter_map(|(entry, p, _)| (p == part && !covered.contains(&entry)).then_some(entry))
            .collect();
        if entries.is_empty() {
            return;
        }
        entries.sort_unstable();
        entries.dedup();
        // An uncovered dependent type-member lookup needs a binding or a
        // miss on a completed key. On a failed key, later unreached entries
        // are accounted as after-failure, so only entries replayed from the
        // enclosing class require complete routes.
        let mut needs_route: FxHashSet<_> = if failed {
            FxHashSet::default()
        } else {
            entries
                .iter()
                .copied()
                .filter(|&entry| {
                    refs.get(entry).dependent_lookup_kind() == Some(DependentLookupKind::TypeMember)
                })
                .collect()
        };
        let enclosing: Vec<_> =
            context_pairs.iter().flat_map(|&(_, class)| self.ast.redecls_of(class)).collect();
        let mut outer = Vec::new();
        for &entry in &entries {
            for &class in &enclosing {
                outer.extend(
                    self.ast
                        .written_refs
                        .specs_at(entry, class)
                        .filter(|(_, row)| row.entity.is_some() || row.flags & SPEC_BUILTIN != 0)
                        .map(|(id, row)| (id, SubstRef::of_spec(row))),
                );
            }
        }
        outer.sort_unstable_by_key(|&(id, _)| id);
        let mut routed = FxHashSet::default();
        for (_, mut row) in outer {
            let is_direct_enum_const = row.how == kiln_ast::written_refs::RefLookup::Qualified
                && self.ast.written_refs.get(row.entry).qualifier.link() != QualLink::None
                && row.entity.is_some_and(|d| self.kind_of(d) == DeclKind::EnumConstant)
                && row.naming_class.is_none()
                && row.found.is_none();
            let requires_route = !is_direct_enum_const && row.flags & SPEC_BUILTIN == 0;
            if requires_route {
                needs_route.insert(row.entry);
            }
            let using_owner = row.found.and_then(|found| {
                (self.kind_of(found) == DeclKind::UsingShadow)
                    .then(|| self.ast.decls.get(found).ctx())
                    .flatten()
                    .filter(|&ctx| {
                        kiln_ast::assoc::is_class_kind(self.kind_of(ctx))
                            && context_pairs
                                .iter()
                                .any(|&(_, c)| self.ast.first(c) == self.ast.first(ctx))
                    })
            });
            let needs_member_routes = row.routes.is_none()
                || (using_owner.is_some() && self.ast.written_refs.subst_routes(&row).is_empty());
            if needs_member_routes && let Some(class) = row.naming_class.or(using_owner) {
                let role = self.ast.written_refs.get(row.entry).role;
                row.routes = self.specifier_member_routes(class, role, row.entity, row.found, None);
            }
            let scope = self.key_scope_ref(id, row.entry, None);
            if self.key_scope_push(scope, row).is_some()
                && (!requires_route || self.ast.written_refs.subst_routes_complete(&row))
            {
                routed.insert(row.entry);
            }
        }
        let scope = &mut self.key_scopes.scopes[id.0 as usize];
        let misses = u16::try_from(needs_route.difference(&routed).count()).unwrap_or(u16::MAX);
        scope.misses = scope.misses.saturating_add(misses);
    }

    /// Captures explicit `(entry, enclosing_spec)` outer-bound records for
    /// instantiated member partial `p` (created from pattern `m`, with
    /// `specs()` length `before` prior to substituting `m`'s head/arguments;
    /// WP-4245 §2.3, D7).
    pub(crate) fn capture_member_partial_outer_bound(
        &mut self,
        p: DeclId,
        m: DeclId,
        before: usize,
    ) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let written = WrittenRefs::subst_written_decl(&self.ast, m);
        let region_key = if self.ast.written_refs.has_subst_region(written) {
            written
        } else {
            let first = self.ast.first(written);
            if self.ast.written_refs.has_subst_region(first) { first } else { return }
        };
        let mut entries: Vec<OuterBoundEntry> = {
            let inherited = self.ast.written_refs.subst_outer_bound_of(m);
            if inherited.is_empty() {
                self.ast.written_refs.subst_outer_bound_of(self.ast.first(m)).to_vec()
            } else {
                inherited.to_vec()
            }
        };
        let spans = self.ast.written_refs.subst_region_spans(region_key);
        let in_partial_region = |w: WrittenRefId| {
            let idx = w.index() as u32;
            self.ast.written_refs.get(w).flags & REF_DEPENDENT != 0
                && spans.iter().any(|sp| {
                    sp.part.belongs_to(SubstKind::PartialMatch) && idx >= sp.lo && idx < sp.hi
                })
        };
        for r in self.ast.written_refs.specs_raw_since(before) {
            if r.flags & SPEC_DEAD != 0 {
                continue;
            }
            if (r.entity.is_some() || r.flags & SPEC_BUILTIN != 0) && in_partial_region(r.entry) {
                entries.push(OuterBoundEntry { entry: r.entry, spec: r.spec });
            }
        }
        entries.sort_unstable();
        entries.dedup();
        if !entries.is_empty() {
            self.ast.written_refs.set_outer_bound(p, &entries);
        }
    }

    /// Adds `row` to the buffer of scope `scope` (kept once: an equal row
    /// already there gives its index). Nothing for a scope that does not
    /// record or while scopes are suspended.
    pub(crate) fn key_scope_push(&mut self, scope: ScopeRef, row: SubstRef) -> Option<u32> {
        self.key_scope_push_credit(scope, row, true)
    }

    /// [`Self::key_scope_push`] with explicit reach-credit control (a single
    /// operator reach that pushes multiple rows, e.g. chained `operator->`,
    /// passes `credit = true` only once).
    pub(crate) fn key_scope_push_credit(
        &mut self,
        scope: ScopeRef,
        row: SubstRef,
        credit: bool,
    ) -> Option<u32> {
        self.key_scopes.recording(scope)?;
        let s = &mut self.key_scopes.scopes[scope.index as usize];
        let row = SubstRef { flags: row.flags | scope.flags, ..row };
        let counts_recorded = !s.shadow_failed
            && !s.dependent_args
            && row.flags & SUBST_DEPENDENT == 0
            && is_qualifying_subst_row(&row);
        if credit && row.flags & SUBST_EXPANDED == 0 && is_qualifying_subst_row(&row) {
            s.events.push(ScopeEvent::Credit(row.entry));
        }
        let idx = if let Some(i) = s.rows.iter().position(|r| *r == row) {
            if counts_recorded {
                s.concrete_dedup_hits = s.concrete_dedup_hits.saturating_add(1);
            }
            u32::try_from(i).ok()
        } else {
            s.rows.push(row);
            u32::try_from(s.rows.len() - 1).ok()
        };
        if counts_recorded {
            self.note_attempt_recorded_lookup();
        }
        idx
    }

    pub(crate) fn note_key_scope_twin(
        &mut self,
        key: Option<ScopeRef>,
        id: SpecRefId,
        kind: SpecUnkeyedKind,
    ) {
        // A deferred overload can resolve while another scope is active.
        // A scope that does not record (a `Skip` repeat) still links the
        // row to the key it repeats (§18.14.12).
        let owner = key
            .map(|k| KeyScopeId(k.index))
            .or_else(|| self.written_key_scope())
            .or_else(|| self.written_key_owner());
        if let Some(owner) = owner {
            self.key_scopes.scopes[owner.0 as usize].events.push(ScopeEvent::Twin(id, kind));
        } else if self.ast.written_refs.subst_keys_on() {
            // No key scope makes the row: it fails closed (§18.14.12).
            let _ = self.ast.written_refs.update_spec(id, |r| r.unkeyed |= kind.bit());
        }
    }

    /// Template-held token-less row `id` was recorded under a template-keyed
    /// substitution of `kind`: linked to the key the innermost scope
    /// commits or repeats, else marked (§18.14.12).
    pub(crate) fn note_key_scope_token_less(&mut self, id: TokenLessId, kind: SpecUnkeyedKind) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        self.ast.written_refs.note_template_keyed_token_less(id, kind);
        match self.written_key_scope().or_else(|| self.written_key_owner()) {
            Some(owner) => {
                self.key_scopes.scopes[owner.0 as usize]
                    .events
                    .push(ScopeEvent::TokenLessTwin(id, kind));
            }
            None => self.ast.written_refs.mark_token_less_unkeyed(id, kind),
        }
    }

    /// An overload's ordinary twin can merge into an existing row.
    pub(crate) fn rekey_scope_twin(&mut self, old: SpecRefId, new: SpecRefId) {
        if old == new {
            return;
        }
        for scope in &mut self.key_scopes.scopes {
            for event in &mut scope.events {
                if let ScopeEvent::Twin(id, _) = event
                    && *id == old
                {
                    *id = new;
                }
            }
        }
    }

    /// A key scope closed with `maker`, the key its run committed or
    /// repeated: the template-keyed rows it recorded (its `Twin` events)
    /// are linked to it. With no key, they get their `unkeyed` mark
    /// instead, so no template-keyed row is left with neither (§18.14.12,
    /// WP-5087). A shadow run leaves the marks alone.
    pub(crate) fn settle_made_by(
        &mut self,
        events: &[ScopeEvent],
        maker: Option<SubstKeyId>,
        shadow: bool,
    ) {
        let refs = &mut self.ast.written_refs;
        if !refs.subst_keys_on() {
            return;
        }
        for &event in events {
            match (event, maker) {
                (ScopeEvent::Twin(row, _), Some(key)) => refs.link_spec_made_by(row, key),
                (ScopeEvent::TokenLessTwin(id, _), Some(key)) => {
                    refs.link_token_less_made_by(id, key);
                }
                (ScopeEvent::Twin(row, kind), None) if !shadow => {
                    let _ = refs.update_spec(row, |r| r.unkeyed |= kind.bit());
                }
                (ScopeEvent::TokenLessTwin(id, kind), None) if !shadow => {
                    refs.mark_token_less_unkeyed(id, kind);
                }
                _ => {}
            }
        }
    }

    /// The unqualified call of the overload set `x`, whose keyed row is
    /// pending in a recording scope, has `nargs` arguments (WP-4997).
    pub(crate) fn key_scope_note_call_args(&mut self, x: ExprId, nargs: usize) {
        let Some((w, scope)) = self.ast.written_refs.subst_pending_of(x) else { return };
        if self.key_scopes.recording(scope).is_some() {
            let call = (w, u32::try_from(nargs).unwrap_or(u32::MAX));
            let s = &mut self.key_scopes.scopes[scope.index as usize];
            if !s.call_args.contains(&call) {
                s.call_args.push(call);
            }
        }
    }

    /// Whether a call with `nargs` arguments discards the candidate `found`
    /// (a using-shadow's target) by arity alone, before deduction or any
    /// conversion (WP-4997, spec/ast.md §18.14.12): a non-member function
    /// or function template every redeclaration of which, as known now,
    /// either requires more than `nargs` arguments ([dcl.fct.default]; a
    /// function parameter pack requires none) or, with no function
    /// parameter pack and no ellipsis, has fewer than `nargs` parameters
    /// ([over.match.viable]/2, [temp.deduct.call]/1). Reading every
    /// redeclaration counts a default argument any of them adds, including
    /// one a redeclaration after a using-declaration makes visible through
    /// it ([dcl.fct.default]/9). Anything else is never discarded.
    fn arity_discards_candidate(&self, found: DeclId, nargs: u32) -> bool {
        let target = self.ast.strip_shadow(found);
        let template = match self.kind_of(target) {
            DeclKind::FunctionTemplate => true,
            k if k.is_function() => false,
            _ => return false,
        };
        let function = |d: DeclId| if template { self.templated_function(d) } else { Some(d) };
        if function(target).is_none_or(|f| self.is_member_or_builtin_fn(f)) {
            return false;
        }
        let n = nargs as usize;
        let mut types = Vec::new();
        self.ast.redecls_of(target).all(|d| {
            let Some(f) = function(d) else { return false };
            let Some(fd) = self.ast.decls.function(f) else { return false };
            let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
            if self.ast.types.proto(ty).is_none() {
                return false;
            }
            let variadic = self.fn_param_types(f, &mut types);
            let params = self.ast.lists.len(fd.params);
            let pack = types.iter().any(|&t| crate::templ::pack::type_pattern(self, t).is_some())
                || self.ast.lists.iter::<DeclId>(fd.params).any(|p| {
                    self.ast
                        .decls
                        .param(p)
                        .is_none_or(|x| x.flags & kiln_ast::decl::ParamData::PACK != 0)
                });
            self.fn_min_args(f) > n || (!variadic && !pack && params.max(types.len()) < n)
        })
    }

    /// Whether a repeat's row `r` is the committed row `c` (WP-4985), or
    /// differs from it only in routes that add candidates the row's call
    /// discards by arity ([`Self::arity_discards_candidate`]), with the
    /// call's argument count from `call_args` (WP-4997).
    fn repeat_row_equal(
        &self,
        c: &SubstRef,
        r: &SubstRef,
        call_args: &[(WrittenRefId, u32)],
    ) -> bool {
        subst_row_equal_modulo_fn_redecl(&self.ast, c, r)
            || (subst_row_equal_but_routes(&self.ast, c, r)
                && call_arg_count(call_args, r.entry).is_some_and(|n| {
                    routes_extend_by_discarded(&self.ast, c.routes, r.routes, |d| {
                        self.arity_discards_candidate(d, n)
                    })
                }))
    }

    /// [`Self::repeat_row_equal`] over two row runs, in order.
    fn repeat_rows_equal(
        &self,
        committed: &[SubstRef],
        repeat: &[SubstRef],
        call_args: &[(WrittenRefId, u32)],
    ) -> bool {
        committed.len() == repeat.len()
            && committed.iter().zip(repeat).all(|(c, r)| self.repeat_row_equal(c, r, call_args))
    }

    /// Records that overload set `x` for entry `w` was deferred under `scope`.
    pub(crate) fn key_scope_note_deferred(&mut self, scope: ScopeRef, w: WrittenRefId, x: ExprId) {
        if self.key_scopes.recording(scope).is_some() {
            let s = &mut self.key_scopes.scopes[scope.index as usize];
            s.events.push(ScopeEvent::Defer(w));
            s.pending_exprs.push(x);
        }
    }

    /// Accounts for a concrete resolution miss and returns the owning key kind.
    /// A recording scope stages the miss for commit. An already committed key
    /// keeps the account from its first completed run (§18.14.3).
    pub(crate) fn note_key_scope_miss(&mut self) -> Option<SubstKind> {
        let id = self.written_key_owner()?;
        if id.0 < self.key_scopes.silenced() {
            return None;
        }
        let scope = &mut self.key_scopes.scopes[id.0 as usize];
        if scope.mode == KeyMode::Record {
            scope.misses = scope.misses.saturating_add(1);
            return Some(scope.kind);
        }
        self.ast
            .written_refs
            .subst_key_of(scope.kind, scope.template, scope.args, scope.extra)
            .map(|_| scope.kind)
    }

    /// Records an explicit delegation `(kind, template, args, extra)` on the
    /// active recording key scope, if any (WP-4245 §4, D1a).
    /// Whether a holder that takes substitution edges is open: a key scope,
    /// or an extent (rule K, [`Self::key_scope_delegate`]).
    pub(crate) fn key_edges_open(&self) -> bool {
        !self.key_scopes.scopes.is_empty() || !self.key_scopes.extents.is_empty()
    }

    pub(crate) fn key_scope_delegate(
        &mut self,
        kind: SubstKind,
        template: DeclId,
        args: ArgListId,
        extra: u32,
    ) {
        if !self.key_scopes.extents.is_empty() && self.extent_holder() == ExtentHolder::Extent {
            // Rule K: the extent relies on the substitution; it publishes no
            // edges, so the key's verdict goes into its bit.
            let extra = if matches!(
                kind,
                SubstKind::DefaultArg | SubstKind::Deduction | SubstKind::NttpType
            ) {
                extra
            } else {
                0
            };
            let identity = SubstDelegation { kind, template, args, extra };
            let key = self.ast.written_refs.subst_key_of(kind, template, args, extra);
            self.conserve_child_key(key, identity);
        }
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        self.key_scope_delegate_to(id, kind, template, args, extra);
    }

    /// Records an explicit delegation on scope `id` when it is recording
    /// (used by `partial_constraints_ok` after the deduction frame popped).
    pub(crate) fn key_scope_delegate_to(
        &mut self,
        id: KeyScopeId,
        kind: SubstKind,
        template: DeclId,
        args: ArgListId,
        extra: u32,
    ) {
        if !self.key_scope_records(id) {
            return;
        }
        let extra =
            if matches!(kind, SubstKind::DefaultArg | SubstKind::Deduction | SubstKind::NttpType) {
                extra
            } else {
                0
            };
        let deleg = SubstDelegation { kind, template, args, extra };
        self.key_scopes.scopes[id.0 as usize].push_delegation(deleg);
    }

    /// Snapshots the active recording key scope before a pack probe (§3.1).
    pub(crate) fn key_scope_mark(&self) -> Option<KeyScopeMark> {
        if self.key_scopes.scopes.is_empty() {
            return None;
        }
        let id = self.written_key_scope()?;
        Some(self.key_scope_mark_for(id))
    }

    fn key_scope_mark_for(&self, id: KeyScopeId) -> KeyScopeMark {
        let s = &self.key_scopes.scopes[id.0 as usize];
        KeyScopeMark {
            index: id.0,
            serial: s.serial,
            rows_len: s.rows.len(),
            concrete_dedup_hits: s.concrete_dedup_hits,
            events_len: s.events.len(),
            delegations_len: s.delegations.len(),
            pending_len: s.pending_exprs.len(),
            call_args_len: s.call_args.len(),
            misses: s.misses,
            undelivered_misses: s.undelivered_misses,
            given_len: s.inst_given.len(),
        }
    }

    /// The enclosing key owner for an NTTP type substitution of `param`,
    /// walking past a scope-less default checking frame for `param`.
    pub(crate) fn written_key_owner_for_nttp(&self, param: DeclId) -> Option<KeyScopeId> {
        self.written_key_owner_for(Some(param))
    }

    /// The active recording key scope for an NTTP type substitution of `param`.
    pub(crate) fn written_key_scope_for_nttp(&self, param: DeclId) -> Option<KeyScopeId> {
        let id = self.written_key_owner_for(Some(param))?;
        self.key_scope_records(id).then_some(id)
    }

    /// Overload deduction has its own SFINAE frames and caches. Account
    /// for a candidate's dependent parameter type on the calling key
    /// until deduction can replay those type rows under its caller.
    pub(crate) fn note_nttp_deduction_gap(&mut self, params: &[DeclId]) {
        let Some(owner) = self.written_key_scope() else { return };
        let ast = &self.ast;
        let uncovered = params.iter().any(|&param| {
            let decl = ast.decls.get(param);
            decl.kind() == DeclKind::NonTypeTemplateParm
                && decl.ty().is_some_and(|ty| self.is_instantiation_dependent_type(ty))
                && ast
                    .written_refs
                    .nttp_type_region(WrittenRefs::subst_written_decl(ast, param))
                    .is_none_or(|mut region| region.next().is_some())
        });
        if uncovered {
            let scope = &mut self.key_scopes.scopes[owner.0 as usize];
            scope.misses = scope.misses.saturating_add(1);
        }
    }

    /// The key whose answer can depend on an attempted deduction. A class
    /// instantiation can hide the caller from the ordinary row recorder,
    /// but the caller's result still depends on which partial was selected.
    pub(crate) fn deduction_caller_mark(&self) -> Option<KeyScopeMark> {
        let (index, _) = self.key_scopes.scopes.iter().enumerate().rev().find(|&(i, s)| {
            self.inst
                .stack
                .frames
                .get(s.frame as usize)
                .is_some_and(|f| f.key_scope as usize == i + 1)
        })?;
        let id = KeyScopeId(u32::try_from(index).ok()?);
        self.key_scope_records(id).then(|| self.key_scope_mark_for(id))
    }

    /// A failed `kind` attempt (`Deduction` or `PartialMatch`) of
    /// `template` at `loc` buffered evidence but lost its key to a recording
    /// gap (§18.14.12): its caller's answer depends on a run nobody can read, so
    /// the caller is charged a miss. With no recording caller the attempt is
    /// lost, a verifier fault (WP-4979).
    pub(crate) fn note_dropped_attempt(
        &mut self,
        kind: SubstKind,
        template: DeclId,
        caller: Option<KeyScopeMark>,
        loc: Loc,
    ) {
        let charged = caller.is_some_and(|m| {
            self.key_scopes.scopes.get(m.index as usize).is_some_and(|s| s.serial == m.serial)
                && self.key_scope_records(KeyScopeId(m.index))
        });
        self.note_rejected_deduction_miss(caller);
        if !charged && let Some(v) = &mut self.key_scopes.dropped_attempts {
            v.push(DroppedAttempt { kind, template, loc });
        }
    }

    /// True when `id` is a nested key scope (`BaseClause`, `VarInit`, or
    /// `ConstexprBody`) attached to an instantiation frame whose attempt events
    /// also belong to that instantiation and its outer caller (§18.9.3).
    fn is_nested_key_scope(&self, id: KeyScopeId) -> bool {
        self.key_scopes.scopes.get(id.0 as usize).is_some_and(|s| {
            matches!(s.kind, SubstKind::BaseClause | SubstKind::VarInit | SubstKind::ConstexprBody)
        })
    }

    /// The lowest instantiation-stack index whose frames can serve as an
    /// instantiation event home, considering only key scopes in
    /// `scopes[..limit]` (spec/ast.md §18.9.3, WP-4999).
    ///
    /// Never falls below the innermost `key_scope_suspend` depth; returns
    /// `None` when keys are off, while building a BMI image, or while
    /// replaying an alias root or shadow alias.
    fn inst_caller_floor_below(&self, limit: usize) -> Option<usize> {
        if !self.ast.written_refs.subst_keys_on()
            || self.key_scopes.image_builds != 0
            || self.key_scopes.replaying_alias_root
            || self.key_scopes.shadow_alias_replays != 0
        {
            return None;
        }
        let scope_floor = self.key_scopes.scopes[..limit]
            .iter()
            .enumerate()
            .rev()
            .find(|&(i, s)| {
                self.inst
                    .stack
                    .frames
                    .get(s.frame as usize)
                    .is_some_and(|f| f.key_scope as usize == i + 1)
            })
            .map_or(0, |(_, s)| s.frame as usize + 1);
        let suspend_floor = self.key_scopes.suspend.last().map_or(0, |&(_, depth, _)| depth);
        Some(scope_floor.max(suspend_floor))
    }

    /// The lowest instantiation-stack index whose frames can serve as an
    /// instantiation event home for `caller` (or with no recording caller when
    /// `None`, §18.9.3, WP-4999).
    fn inst_caller_floor(&self, caller: Option<KeyScopeId>) -> Option<usize> {
        let Some(id) = caller else {
            return self.inst_caller_floor_below(self.key_scopes.scopes.len());
        };
        if !self.ast.written_refs.subst_keys_on()
            || self.key_scopes.image_builds != 0
            || self.key_scopes.replaying_alias_root
            || self.key_scopes.shadow_alias_replays != 0
        {
            return None;
        }
        let s = self.key_scopes.scopes.get(id.0 as usize)?;
        let scope_floor = if s.frame == u32::MAX { 0 } else { s.frame as usize + 1 };
        let suspend_floor = self.key_scopes.suspend.last().map_or(0, |&(_, depth, _)| depth);
        Some(scope_floor.max(suspend_floor))
    }

    /// The innermost open instantiation frame with a reach at stack index
    /// `>= floor` (§18.9.3, WP-4999).
    fn inst_event_home_with_floor(&self, floor: usize) -> Option<(DeclId, InstReach)> {
        self.inst
            .stack
            .frames
            .get(floor..)?
            .iter()
            .rev()
            .find_map(|f| inst_reach_of(f.kind).map(|r| (self.ast.first(f.entity), r)))
    }

    /// The home instantiation of an attempt event, completing instantiation,
    /// or reuse for `caller` (or keyless when `None`; §18.9.3, WP-4999).
    fn inst_event_home(&self, caller: Option<KeyScopeId>) -> Option<(DeclId, InstReach)> {
        let floor = self.inst_caller_floor(caller)?;
        self.inst_event_home_with_floor(floor)
    }

    /// The home instantiation below key scope index `limit` (used when passing
    /// through a `BaseClause`, `VarInit`, or `ConstexprBody` scope that has no
    /// outer recording caller).
    fn inst_event_home_below(&self, limit: usize) -> Option<(DeclId, InstReach)> {
        let floor = self.inst_caller_floor_below(limit)?;
        self.inst_event_home_with_floor(floor)
    }

    /// The home instantiation of a nested key scope's own attached frame (if it
    /// is an active reach frame above the innermost suspension floor, and keys
    /// are recording without image/alias replay; §18.9.3, WP-5039).
    ///
    /// When `Some(frame_home)`, any event recorded into `frame_home` (or an
    /// inner reach frame above it) is guaranteed to reach enclosing scopes in
    /// O(1) when that frame pops (`complete_inst_frame`), so nested-scope
    /// callers do not need to walk O(depth) enclosing scopes per event.
    fn nested_scope_frame_home(&self, caller: KeyScopeId) -> Option<(DeclId, InstReach)> {
        if !self.is_nested_key_scope(caller)
            || !self.ast.written_refs.subst_keys_on()
            || self.key_scopes.image_builds != 0
            || self.key_scopes.replaying_alias_root
            || self.key_scopes.shadow_alias_replays != 0
        {
            return None;
        }
        let s = self.key_scopes.scopes.get(caller.0 as usize)?;
        if s.frame == u32::MAX {
            return None;
        }
        let f_idx = s.frame as usize;
        let suspend_floor = self.key_scopes.suspend.last().map_or(0, |&(_, depth, _)| depth);
        if f_idx < suspend_floor {
            return None;
        }
        let f = self.inst.stack.frames.get(f_idx)?;
        if f.key_scope as usize != caller.0 as usize + 1 {
            return None;
        }
        inst_reach_of(f.kind).map(|r| (self.ast.first(f.entity), r))
    }

    /// Whether there is an open instantiation frame above the keyless caller
    /// floor that can receive caller events (§18.9.3, WP-4999).
    pub(crate) fn has_inst_caller_target(&self) -> bool {
        self.inst_event_home(None).is_some()
    }

    /// The rejected deduction's evidence cannot commit with its own key.
    /// When the attempt has an instantiation home, record `Miss` at that home
    /// (the caller counts it on visit); otherwise apply the root rule on the
    /// caller key (§18.9.3, WP-4999).
    pub(crate) fn note_rejected_deduction_miss(&mut self, mark: Option<KeyScopeMark>) {
        let Some(mark) = mark else {
            if let Some((entity, reach)) = self.inst_event_home(None) {
                bump_inst_event_work();
                let _ =
                    self.ast.written_refs.note_inst_caller_event(entity, reach, CallerEvent::Miss);
            }
            return;
        };
        let id = KeyScopeId(mark.index);
        if !(self
            .key_scopes
            .scopes
            .get(mark.index as usize)
            .is_some_and(|s| s.serial == mark.serial)
            && self.key_scope_records(id))
        {
            return;
        }
        bump_inst_event_work();
        if let Some((entity, reach)) = self.inst_event_home(Some(id)) {
            let _ = self.ast.written_refs.note_inst_caller_event(entity, reach, CallerEvent::Miss);
            if self.nested_scope_frame_home(id).is_some() {
                return;
            }
        } else {
            // No miss since the mark: none counted, and none the instantiations
            // queued since then add (main counted those at the reach, but only
            // the ones its visited set had not given the scope yet, WP-5039).
            let index = mark.index as usize;
            let scope = &self.key_scopes.scopes[index];
            let unchanged = scope.misses == mark.misses
                && (scope.undelivered_misses == mark.undelivered_misses
                    || self.queued_misses_since(index, mark.given_len) == 0);
            if unchanged {
                let scope = &mut self.key_scopes.scopes[index];
                scope.misses = scope.misses.saturating_add(1);
            }
            if let Some((entity, reach)) = self.nested_scope_frame_home(id) {
                let _ =
                    self.ast.written_refs.note_inst_caller_event(entity, reach, CallerEvent::Miss);
                return;
            }
        }
        if self.is_nested_key_scope(id) {
            if let Some(outer) = self.nested_key_caller_mark(id) {
                self.note_rejected_deduction_miss(Some(outer));
            } else if let Some((entity, reach)) = self.inst_event_home_below(id.0 as usize) {
                let _ =
                    self.ast.written_refs.note_inst_caller_event(entity, reach, CallerEvent::Miss);
            }
        }
    }

    /// For a `BaseClause`, `VarInit` or `ConstexprBody` scope `id`, the key
    /// that receives the attempt events of its substitution as well (§18.9.3,
    /// WP-4987): the caller [`Self::deduction_caller_mark`] finds when `id` is
    /// not open, the key whose substitution required the class, variable
    /// initializer or constexpr body. The inner key records the events too,
    /// but the caller's answer depends on them all the same, so it receives
    /// them as it did before those keys existed (WP-4986, WP-4996); a reuse of
    /// the entity then gives its caller the same events. `None` for other kinds.
    fn nested_key_caller_mark(&self, id: KeyScopeId) -> Option<KeyScopeMark> {
        if !self.is_nested_key_scope(id) {
            return None;
        }
        let (index, _) =
            self.key_scopes.scopes[..id.0 as usize].iter().enumerate().rev().find(|&(i, s)| {
                self.inst
                    .stack
                    .frames
                    .get(s.frame as usize)
                    .is_some_and(|f| f.key_scope as usize == i + 1)
            })?;
        let outer = KeyScopeId(u32::try_from(index).ok()?);
        self.key_scope_records(outer).then(|| self.key_scope_mark_for(outer))
    }

    pub(crate) fn note_partial_attempt_edge(
        &mut self,
        mark: Option<KeyScopeMark>,
        template: DeclId,
        args: ArgListId,
    ) {
        self.note_attempt_edge(mark, SubstKind::PartialMatch, template, args, 0);
    }

    pub(crate) fn note_attempt_edge(
        &mut self,
        mark: Option<KeyScopeMark>,
        kind: SubstKind,
        template: DeclId,
        args: ArgListId,
        extra: u32,
    ) {
        let extra =
            if matches!(kind, SubstKind::DefaultArg | SubstKind::Deduction | SubstKind::NttpType) {
                extra
            } else {
                0
            };
        let edge = SubstDelegation { kind, template, args, extra };
        let Some(mark) = mark else {
            if let Some((entity, reach)) = self.inst_event_home(None) {
                bump_inst_event_work();
                let _ = self.ast.written_refs.note_inst_caller_event(
                    entity,
                    reach,
                    CallerEvent::Edge(edge),
                );
            }
            return;
        };
        let id = KeyScopeId(mark.index);
        if !(self
            .key_scopes
            .scopes
            .get(mark.index as usize)
            .is_some_and(|s| s.serial == mark.serial)
            && self.key_scope_records(id))
        {
            return;
        }
        bump_inst_event_work();
        self.key_scope_delegate_to(id, kind, template, args, extra);
        if let Some((entity, reach)) = self.inst_event_home(Some(id)) {
            let _ = self.ast.written_refs.note_inst_caller_event(
                entity,
                reach,
                CallerEvent::Edge(edge),
            );
            if self.nested_scope_frame_home(id).is_some() {
                return;
            }
        } else if let Some((entity, reach)) = self.nested_scope_frame_home(id) {
            let _ = self.ast.written_refs.note_inst_caller_event(
                entity,
                reach,
                CallerEvent::Edge(edge),
            );
            return;
        }
        if self.is_nested_key_scope(id) {
            if let Some(outer) = self.nested_key_caller_mark(id) {
                self.note_attempt_edge(Some(outer), kind, template, args, extra);
            } else if let Some((entity, reach)) = self.inst_event_home_below(id.0 as usize) {
                let _ = self.ast.written_refs.note_inst_caller_event(
                    entity,
                    reach,
                    CallerEvent::Edge(edge),
                );
            }
        }
    }

    /// Reaches completed instantiation `key` (whose caller-event set is
    /// non-empty) from a completion or reuse (§18.9.3, WP-4999, WP-5039): links
    /// `Inst(key)` into the home instantiation (if any, and even when the
    /// caller already visited `key`), and either queues `key` lazily on a
    /// nested scope (whose own reach frame will deliver its link to enclosing
    /// scopes on completion in O(1)) or visits `key` eagerly on a non-nested
    /// recording caller.
    fn reach_inst(&mut self, key: (DeclId, InstReach)) {
        let link = CallerEvent::Inst(key.0, key.1);
        let Some(mut mark) = self.deduction_caller_mark() else {
            if let Some(home) = self.inst_event_home(None)
                && home != key
            {
                bump_inst_event_work();
                let _ = self.ast.written_refs.note_inst_caller_event(home.0, home.1, link);
            }
            return;
        };
        loop {
            bump_inst_event_work();
            let caller = KeyScopeId(mark.index);
            if let Some(home) = self.inst_event_home(Some(caller)) {
                if home != key {
                    let _ = self.ast.written_refs.note_inst_caller_event(home.0, home.1, link);
                }
                if self.nested_scope_frame_home(caller).is_some() {
                    self.queue_inst_root(caller, key);
                    break;
                }
            } else if let Some(frame_home) = self.nested_scope_frame_home(caller) {
                if frame_home != key {
                    let _ = self.ast.written_refs.note_inst_caller_event(
                        frame_home.0,
                        frame_home.1,
                        link,
                    );
                }
                self.queue_inst_root(caller, key);
                break;
            }
            if !self.is_nested_key_scope(caller) {
                self.visit_inst(caller, key);
                break;
            }
            self.queue_inst_root(caller, key);
            if let Some(outer) = self.nested_key_caller_mark(caller) {
                mark = outer;
            } else {
                if let Some(home) = self.inst_event_home_below(caller.0 as usize)
                    && home != key
                {
                    let _ = self.ast.written_refs.note_inst_caller_event(home.0, home.1, link);
                }
                break;
            }
        }
    }

    /// Queues `root` on nested key scope `scope` in O(1) without eagerly
    /// expanding its transitive `inst_caller_events` DAG (WP-5039). Expanded
    /// lazily at close only if the nested scope can commit.
    ///
    /// Main's eager visit counted the root's misses at the reach: a root whose
    /// expansion reaches a `Miss` bumps `undelivered_misses`, so the scope's
    /// `has_miss` answers as the eager count did until it is materialized.
    fn queue_inst_root(&mut self, scope: KeyScopeId, root: (DeclId, InstReach)) {
        if !self.key_scope_records(scope)
            || self.key_scopes.scopes[scope.0 as usize].inst_given_set.contains(&root)
        {
            return;
        }
        let missed = self.inst_reaches_miss(root);
        let s = &mut self.key_scopes.scopes[scope.0 as usize];
        let _ = s.inst_given_set.insert(root);
        s.inst_given.push(root);
        s.inst_given_pos.push(u32::try_from(s.delegations.len()).unwrap_or(u32::MAX));
        s.inst_given_range.push(None);
        if missed {
            s.undelivered_misses = s.undelivered_misses.saturating_add(1);
        }
    }

    /// Whether the caller events of completed instantiation `root` reach a
    /// `Miss`, directly or through `Inst` links (WP-5039). Memoized per
    /// instantiation: a reached instantiation is complete, and so is every
    /// instantiation it links, so their caller events no longer change.
    /// Iterative, and linear over all calls for an acyclic graph (each list
    /// is scanned once).
    fn inst_reaches_miss(&mut self, root: (DeclId, InstReach)) -> bool {
        if let Some(&missed) = self.key_scopes.inst_miss_memo.get(&root) {
            return missed;
        }
        let refs = &self.ast.written_refs;
        let memo = &mut self.key_scopes.inst_miss_memo;
        let mut on_path: FxHashSet<(DeclId, InstReach)> = FxHashSet::default();
        let _ = on_path.insert(root);
        // (instantiation, cursor, reaches a miss, reached a link back onto the
        // path). A link back (a cycle from merged module images) leaves the
        // answer open until the instantiation it links returns, so a node
        // that took one and found no miss itself is not memoized.
        let mut stack: Vec<((DeclId, InstReach), usize, bool, bool)> =
            vec![(root, 0, false, false)];
        let mut result = false;
        while let Some(top) = stack.last_mut() {
            let (key, cursor, missed, cyclic) = *top;
            let events = refs.inst_caller_events(key.0, key.1);
            let Some(&ev) = events.get(cursor).filter(|_| !missed) else {
                let _ = stack.pop();
                let _ = on_path.remove(&key);
                if missed || !cyclic || stack.is_empty() {
                    let _ = memo.insert(key, missed);
                }
                result = missed;
                if let Some(parent) = stack.last_mut() {
                    parent.2 |= missed;
                    parent.3 |= cyclic && !missed;
                }
                continue;
            };
            top.1 += 1;
            bump_inst_event_work();
            match ev {
                CallerEvent::Miss => top.2 = true,
                CallerEvent::Edge(_) => {}
                CallerEvent::Inst(entity, reach) => {
                    let child = (entity, reach);
                    if let Some(&child_missed) = memo.get(&child) {
                        top.2 |= child_missed;
                    } else if on_path.insert(child) {
                        stack.push((child, 0, false, false));
                    } else {
                        top.3 = true;
                    }
                }
            }
        }
        result
    }

    /// The misses the entries queued on nested scope `index` from entry
    /// `from` on add when the scope is materialized (WP-5039): what main's
    /// eager visit counted at their reaches. `undelivered_misses` tells only
    /// whether a queued entry reaches a miss; an entry whose misses all lie in
    /// instantiations an earlier entry reached adds none, as main's visited
    /// set gave it none.
    ///
    /// Extends the scope's `miss_walk` over the entries queued since the last
    /// call, in queue order with one visited set, so each instantiation is
    /// walked once per scope over all calls (linear). Called only when an
    /// entry reaching a miss was queued since the mark.
    fn queued_misses_since(&mut self, index: usize, from: usize) -> u32 {
        let refs = &self.ast.written_refs;
        let s = &mut self.key_scopes.scopes[index];
        let mut stack: Vec<(DeclId, InstReach)> = Vec::new();
        while s.miss_walk.len() < s.inst_given.len() {
            let i = s.miss_walk.len();
            let entry = u32::try_from(i).unwrap_or(u32::MAX);
            let key = s.inst_given[i];
            match s.inst_given_range[i] {
                // A root: its whole expansion.
                None => {
                    if s.miss_walk_seen.insert(key, entry).is_none() {
                        stack.push(key);
                    }
                }
                // A frame range: the links in the range, not the frame's own
                // misses (as `expand_inst_entry`).
                Some((start, end)) => {
                    let events = refs.inst_caller_events(key.0, key.1);
                    let end = (end as usize).min(events.len());
                    for &ev in events.get(start as usize..end).unwrap_or(&[]) {
                        bump_inst_event_work();
                        if let CallerEvent::Inst(entity, reach) = ev
                            && s.miss_walk_seen.insert((entity, reach), entry).is_none()
                        {
                            stack.push((entity, reach));
                        }
                    }
                }
            }
            let mut misses = 0u32;
            while let Some(node) = stack.pop() {
                for &ev in refs.inst_caller_events(node.0, node.1) {
                    bump_inst_event_work();
                    match ev {
                        CallerEvent::Miss => misses = misses.saturating_add(1),
                        CallerEvent::Edge(_) => {}
                        CallerEvent::Inst(entity, reach) => {
                            if s.miss_walk_seen.insert((entity, reach), entry).is_none() {
                                stack.push((entity, reach));
                            }
                        }
                    }
                }
            }
            s.miss_walk.push(misses);
        }
        s.miss_walk.get(from..).unwrap_or(&[]).iter().copied().fold(0, u32::saturating_add)
    }

    /// The length of the caller-event list of instantiation frame `frame`
    /// (its index), or 0 when it has no reach (WP-5039).
    fn frame_events_len(&self, frame: u32) -> u32 {
        self.inst
            .stack
            .frames
            .get(frame as usize)
            .and_then(|f| inst_reach_of(f.kind).map(|r| (self.ast.first(f.entity), r)))
            .map_or(0, |(entity, reach)| {
                let len = self.ast.written_refs.inst_caller_events(entity, reach).len();
                u32::try_from(len).unwrap_or(u32::MAX)
            })
    }

    /// Flushes closing nested scope `s`'s share of its attached reach frame
    /// `frame_home` (the frame's caller events from `s`'s open to now) to the
    /// enclosing caller (WP-5039).
    ///
    /// While `s` was open, its attempt edges and the instantiations it reached
    /// went to `frame_home` instead of up the caller chain, and the frame
    /// gives them to its caller only when it completes. Main's eager
    /// propagation gave them earlier, at each event, and what the caller
    /// receives between `s`'s close and the frame's completion (the withheld
    /// delegations forwarded below, a reach charge or delegation when the
    /// frame pops, the next member of a class frame) is ordered and counted
    /// after them. The flush gives them now, in O(share), as main had:
    /// - a non-nested caller gets each edge and visits each linked
    ///   instantiation, as main's eager walk did;
    /// - a nested caller queues the share lazily at the slot it takes now
    ///   (a range entry), with `undelivered_misses` bumped when a linked
    ///   instantiation reaches a miss;
    /// - the frame's own `Miss` events are skipped: main counted them in the
    ///   caller only when the frame completed (its home), as the frame's
    ///   own reach still does.
    ///
    /// The frame's completion later reaches the frame itself as before: its
    /// edges and links are then repeats (dropped), and its misses and any
    /// later events are new.
    fn flush_nested_frame_share(&mut self, s: &KeyScope, frame_home: (DeclId, InstReach)) {
        let Some(mark) = self.deduction_caller_mark() else { return };
        let outer = KeyScopeId(mark.index);
        let start = s.frame_events_start;
        let end = u32::try_from(
            self.ast.written_refs.inst_caller_events(frame_home.0, frame_home.1).len(),
        )
        .unwrap_or(u32::MAX);
        if start >= end {
            return;
        }
        let event_at = |this: &Self, i: u32| {
            this.ast.written_refs.inst_caller_events(frame_home.0, frame_home.1)[i as usize]
        };
        if self.is_nested_key_scope(outer) {
            let mut missed = false;
            for i in start..end {
                bump_inst_event_work();
                if let CallerEvent::Inst(entity, reach) = event_at(self, i)
                    && self.inst_reaches_miss((entity, reach))
                {
                    missed = true;
                    break;
                }
            }
            let o = &mut self.key_scopes.scopes[outer.0 as usize];
            o.inst_given.push(frame_home);
            o.inst_given_pos.push(u32::try_from(o.delegations.len()).unwrap_or(u32::MAX));
            o.inst_given_range.push(Some((start, end)));
            if missed {
                o.undelivered_misses = o.undelivered_misses.saturating_add(1);
            }
        } else {
            for i in start..end {
                bump_inst_event_work();
                match event_at(self, i) {
                    CallerEvent::Edge(d) => {
                        self.key_scope_delegate_to(outer, d.kind, d.template, d.args, d.extra);
                    }
                    CallerEvent::Inst(entity, reach) => self.visit_inst(outer, (entity, reach)),
                    CallerEvent::Miss => {}
                }
            }
        }
    }

    /// Expands any lazily queued `inst_given` roots on `s` into `s.delegations`
    /// and `s.misses` (WP-5039), each root's delegations at the slot it took
    /// when queued (`inst_given_pos`), not after the scope's direct ones.
    ///
    /// The result equals the eager order main's `visit_inst` produced at
    /// each reach (§18.9.3: a key's delegations and miss count are the same
    /// in every instantiation order):
    /// - the eager list was the first-occurrence dedup of one time-ordered
    ///   stream: the direct delegations, and at each reach the pre-order
    ///   expansion of the reached instantiation. `delegations` holds the
    ///   first-occurrence dedup of the direct part alone, and a root queued
    ///   after `k` of them took slot `k`; merging the two streams by slot
    ///   (roots before the direct delegation at their slot, several roots
    ///   at one slot in queue order) and deduplicating the merge again
    ///   rebuilds the eager stream's first-occurrence order. A direct
    ///   delegation the direct-only dedup dropped repeats an earlier direct
    ///   one, so the merge drops it too;
    /// - one visited set across the roots in queue order is the eager
    ///   per-scope `inst_given_set`: a root reached twice expands at its
    ///   first slot (`queue_inst_root` keeps only the first), and a root
    ///   already expanded as an earlier root's descendant adds nothing,
    ///   whichever was instantiated first;
    /// - a reached instantiation is complete (popped, or a reuse that is not
    ///   on the stack), so its caller events no longer change between the
    ///   reach and this expansion;
    /// - a miss is a count, so adding the expanded misses here instead of at
    ///   the reach leaves the scope's total unchanged.
    ///
    /// Linear: each root and linked instantiation is expanded once per scope
    /// (as eagerly), and the merge touches each direct delegation once.
    /// `FailedChild` indices into the direct list are remapped to the merged
    /// one.
    fn materialize_scope_inst_events(&self, s: &mut KeyScope) {
        let start = s.inst_materialized;
        let end = s.inst_given.len();
        if start >= end {
            return;
        }
        s.inst_materialized = end;
        debug_assert_eq!(s.inst_given_pos.len(), end, "inst_given_pos parallels inst_given");
        // Entries given before `start` were expanded eagerly (`visit_inst`
        // records descendants too), exactly the eager visited set.
        let mut visited: FxHashSet<(DeclId, InstReach)> = s.inst_given[..start]
            .iter()
            .zip(&s.inst_given_range)
            .filter(|(_, range)| range.is_none())
            .map(|(&k, _)| k)
            .collect();
        // Slots are non-decreasing in queue order: when the first queued root
        // follows every direct delegation, appending is already the merge.
        if s.inst_given_pos[start] as usize >= s.delegations.len() {
            for next in start..end {
                self.expand_inst_entry(s, next, &mut visited);
            }
            s.undelivered_misses = 0;
            return;
        }
        let direct = std::mem::take(&mut s.delegations);
        s.delegation_set.clear();
        let remap_failed_child = s.events.iter().any(|e| matches!(e, ScopeEvent::FailedChild(_)));
        let mut remap: Vec<u32> = Vec::new();
        let mut next = start;
        for (i, &d) in direct.iter().enumerate() {
            while next < end && s.inst_given_pos[next] as usize <= i {
                self.expand_inst_entry(s, next, &mut visited);
                next += 1;
            }
            bump_inst_event_work();
            let before = s.delegations.len();
            s.push_delegation(d);
            if remap_failed_child {
                let at = if s.delegations.len() > before {
                    before
                } else {
                    s.delegations.iter().position(|&x| x == d).unwrap_or(before)
                };
                remap.push(u32::try_from(at).unwrap_or(u32::MAX));
            }
        }
        while next < end {
            self.expand_inst_entry(s, next, &mut visited);
            next += 1;
        }
        s.undelivered_misses = 0;
        if remap_failed_child {
            for e in &mut s.events {
                if let ScopeEvent::FailedChild(i) = e
                    && let Some(&at) = remap.get(*i as usize)
                {
                    *i = at;
                }
            }
        }
    }

    /// Expands queued entry `inst_given[i]` of `s`: a root (its whole
    /// pre-order expansion) or a frame range (only the events in its range,
    /// each linked instantiation expanded whole; the frame's own `Miss`
    /// events are left to the frame's own entry, as in
    /// [`Self::flush_nested_frame_share`]).
    fn expand_inst_entry(
        &self,
        s: &mut KeyScope,
        i: usize,
        visited: &mut FxHashSet<(DeclId, InstReach)>,
    ) {
        let key = s.inst_given[i];
        let Some((start, end)) = s.inst_given_range[i] else {
            self.expand_inst_root(s, key, visited);
            return;
        };
        let events = self.ast.written_refs.inst_caller_events(key.0, key.1);
        let end = (end as usize).min(events.len());
        for &ev in events.get(start as usize..end).unwrap_or(&[]) {
            bump_inst_event_work();
            match ev {
                CallerEvent::Edge(d) => s.push_delegation(d),
                CallerEvent::Inst(entity, reach) => {
                    self.expand_inst_root(s, (entity, reach), visited);
                }
                CallerEvent::Miss => {}
            }
        }
    }

    /// Appends the pre-order expansion of `root`'s caller events to `s`
    /// (delegations and misses), skipping instantiations in `visited`
    /// (WP-5039).
    fn expand_inst_root(
        &self,
        s: &mut KeyScope,
        root: (DeclId, InstReach),
        visited: &mut FxHashSet<(DeclId, InstReach)>,
    ) {
        if !visited.insert(root) {
            return;
        }
        let mut stack: Vec<((DeclId, InstReach), usize)> = vec![(root, 0)];
        while let Some((key, cursor)) = stack.last_mut() {
            let key = *key;
            let events = self.ast.written_refs.inst_caller_events(key.0, key.1);
            let Some(&ev) = events.get(*cursor) else {
                let _ = stack.pop();
                continue;
            };
            *cursor += 1;
            bump_inst_event_work();
            match ev {
                CallerEvent::Edge(d) => s.push_delegation(d),
                CallerEvent::Miss => s.misses = s.misses.saturating_add(1),
                CallerEvent::Inst(entity, reach) => {
                    let child = (entity, reach);
                    if visited.insert(child) {
                        stack.push((child, 0));
                    }
                }
            }
        }
    }

    /// Visits `root` and every instantiation transitively linked from it in
    /// pre-order, once per key scope (§18.9.3, WP-4999). Iterative so deep
    /// chains do not recurse natively, and marks before descending so cycles
    /// (e.g. from merged module images) terminate safely.
    fn visit_inst(&mut self, scope: KeyScopeId, root: (DeclId, InstReach)) {
        if !self.key_scope_records(scope) {
            return;
        }
        let s = &mut self.key_scopes.scopes[scope.0 as usize];
        if !s.inst_given_set.insert(root) {
            return;
        }
        s.inst_given.push(root);
        s.inst_given_pos.push(u32::try_from(s.delegations.len()).unwrap_or(u32::MAX));
        s.inst_given_range.push(None);
        let mut stack: Vec<((DeclId, InstReach), usize)> = vec![(root, 0)];
        while let Some((key, cursor)) = stack.last_mut() {
            let key = *key;
            let events = self.ast.written_refs.inst_caller_events(key.0, key.1);
            let Some(&ev) = events.get(*cursor) else {
                let _ = stack.pop();
                continue;
            };
            *cursor += 1;
            bump_inst_event_work();
            match ev {
                CallerEvent::Edge(d) => {
                    self.key_scope_delegate_to(scope, d.kind, d.template, d.args, d.extra);
                }
                CallerEvent::Miss => {
                    let s = &mut self.key_scopes.scopes[scope.0 as usize];
                    s.misses = s.misses.saturating_add(1);
                }
                CallerEvent::Inst(entity, reach) => {
                    let child = (entity, reach);
                    let s = &mut self.key_scopes.scopes[scope.0 as usize];
                    if s.inst_given_set.insert(child) {
                        s.inst_given.push(child);
                        s.inst_given_pos
                            .push(u32::try_from(s.delegations.len()).unwrap_or(u32::MAX));
                        s.inst_given_range.push(None);
                        stack.push((child, 0));
                    }
                }
            }
        }
        let s = &mut self.key_scopes.scopes[scope.0 as usize];
        s.inst_materialized = s.inst_given.len();
    }

    /// A reuse of `entity`, already instantiated, at `reach`: links `entity`
    /// into the home instantiation (if any) and visits it from the current
    /// recording caller (§18.9.3, §18.14.12, WP-4987, WP-4999).
    pub(crate) fn replay_inst_caller_events(&mut self, entity: DeclId, reach: InstReach) {
        if !self.ast.written_refs.has_inst_caller_events() {
            return;
        }
        let key = (self.ast.first(entity), reach);
        if self.ast.written_refs.inst_caller_events(key.0, key.1).is_empty()
            || self
                .inst
                .stack
                .frames
                .iter()
                .any(|f| inst_reach_of(f.kind) == Some(reach) && self.ast.first(f.entity) == key.0)
        {
            return;
        }
        self.reach_inst(key);
    }

    /// Completion hook called immediately after popping an instantiation frame
    /// (§18.9.3, WP-4999): if the frame's reach has recorded caller events,
    /// links it into the enclosing home instantiation and visits it from any
    /// recording caller.
    pub(crate) fn complete_inst_frame(&mut self, entity: DeclId, kind: FrameKind) {
        if !self.ast.written_refs.has_inst_caller_events() {
            return;
        }
        let Some(reach) = inst_reach_of(kind) else { return };
        let key = (self.ast.first(entity), reach);
        if self.ast.written_refs.inst_caller_events(key.0, key.1).is_empty() {
            return;
        }
        self.reach_inst(key);
    }

    /// Several reads of the same cached answer can reach a key. At an
    /// instantiation home, record `Miss` on the home; at root, charge only
    /// when `mark.misses == 0` (§18.9.3, WP-4999).
    pub(crate) fn note_cached_deduction_miss(&mut self, mark: Option<KeyScopeMark>) {
        let Some(mark) = mark else {
            if let Some((entity, reach)) = self.inst_event_home(None) {
                bump_inst_event_work();
                let _ =
                    self.ast.written_refs.note_inst_caller_event(entity, reach, CallerEvent::Miss);
            }
            return;
        };
        let id = KeyScopeId(mark.index);
        if !(self
            .key_scopes
            .scopes
            .get(mark.index as usize)
            .is_some_and(|s| s.serial == mark.serial)
            && self.key_scope_records(id))
        {
            return;
        }
        bump_inst_event_work();
        if let Some((entity, reach)) = self.inst_event_home(Some(id)) {
            let _ = self.ast.written_refs.note_inst_caller_event(entity, reach, CallerEvent::Miss);
            if self.nested_scope_frame_home(id).is_some() {
                return;
            }
        } else {
            if mark.misses == 0 && mark.undelivered_misses == 0 {
                let scope = &mut self.key_scopes.scopes[mark.index as usize];
                if !scope.has_miss() {
                    scope.misses = 1;
                }
            }
            if let Some((entity, reach)) = self.nested_scope_frame_home(id) {
                let _ =
                    self.ast.written_refs.note_inst_caller_event(entity, reach, CallerEvent::Miss);
                return;
            }
        }
        if self.is_nested_key_scope(id) {
            if let Some(outer) = self.nested_key_caller_mark(id) {
                self.note_cached_deduction_miss(Some(outer));
            } else if let Some((entity, reach)) = self.inst_event_home_below(id.0 as usize) {
                let _ =
                    self.ast.written_refs.note_inst_caller_event(entity, reach, CallerEvent::Miss);
            }
        }
    }

    /// Save the atom's contributions only when it completed all deferred
    /// lookups and its facts are independent of earlier atoms in the key.
    pub(crate) fn keyed_atom_since(&self, mark: KeyScopeMark, root: RootSlot) -> Option<KeyedAtom> {
        let scope = ScopeRef { index: mark.index, serial: mark.serial, flags: 0 };
        let s = self.key_scopes.recording(scope)?;
        let events = s.events.get(mark.events_len..)?;
        let rows = s.rows.get(mark.rows_len..)?;
        if mark.delegations_len != 0
            || self
                .ast
                .written_refs
                .has_pending_subst_for(&s.pending_exprs[mark.pending_len..], scope)
            || events.iter().any(|event| {
                matches!(event, ScopeEvent::Credit(w)
                if s.rows[..mark.rows_len].iter().any(|row| row.entry == *w))
            })
        {
            return None;
        }
        Some(KeyedAtom {
            root,
            rows: rows.to_vec(),
            events: events.to_vec(),
            delegations: s.delegations[mark.delegations_len..].to_vec(),
            misses: s.misses.saturating_sub(mark.misses),
        })
    }

    /// Replays the keyed half of a cached atom without changing `specs()`.
    pub(crate) fn replay_keyed_atom(&mut self, atom: &KeyedAtom) {
        let Some(id) = self.written_key_scope() else { return };
        let s = &mut self.key_scopes.scopes[id.0 as usize];
        for &row in &atom.rows {
            if !s.rows.contains(&row) {
                s.rows.push(row);
            }
        }
        s.events.extend_from_slice(&atom.events);
        for &delegation in &atom.delegations {
            s.push_delegation(delegation);
        }
        s.misses = s.misses.saturating_add(atom.misses);
    }

    /// Truncates the scope captured by `mark` back to its pre-probe state when
    /// a pack probe found a pack and is being discarded (§3.1).
    pub(crate) fn key_scope_truncate(&mut self, mark: Option<KeyScopeMark>) {
        let Some(m) = mark else { return };
        let Some(s) = self.key_scopes.scopes.get_mut(m.index as usize) else { return };
        if s.serial != m.serial {
            return;
        }
        s.rows.truncate(m.rows_len);
        s.concrete_dedup_hits = m.concrete_dedup_hits;
        s.events.truncate(m.events_len);
        if s.delegations.len() > m.delegations_len {
            if s.delegation_set.is_empty() {
                s.delegations.truncate(m.delegations_len);
            } else {
                for d in s.delegations.drain(m.delegations_len..) {
                    s.delegation_set.remove(&d);
                }
            }
        }
        s.call_args.truncate(m.call_args_len);
        s.misses = m.misses;
        s.undelivered_misses = m.undelivered_misses;
        if s.inst_given.len() > m.given_len {
            for (k, range) in
                s.inst_given.drain(m.given_len..).zip(&s.inst_given_range[m.given_len..])
            {
                if range.is_none() {
                    s.inst_given_set.remove(&k);
                }
            }
            s.inst_given_pos.truncate(m.given_len);
            s.inst_given_range.truncate(m.given_len);
        }
        if s.miss_walk.len() > m.given_len {
            s.miss_walk.truncate(m.given_len);
            s.miss_walk_seen.retain(|_, first| (*first as usize) < m.given_len);
        }
        s.inst_materialized = s.inst_materialized.min(s.inst_given.len());
        if s.pending_exprs.len() > m.pending_len {
            let scope = ScopeRef { index: m.index, serial: m.serial, flags: 0 };
            self.ast.written_refs.prune_subst_pending(&s.pending_exprs[m.pending_len..], scope);
            s.pending_exprs.truncate(m.pending_len);
        }
    }

    /// Current event-log length of `mark`'s scope (for per-pack-element D8 check).
    pub(crate) fn key_scope_events_len(&self, mark: Option<KeyScopeMark>) -> usize {
        let Some(m) = mark else { return 0 };
        self.key_scopes
            .scopes
            .get(m.index as usize)
            .filter(|s| s.serial == m.serial)
            .map_or(0, |s| s.events.len())
    }

    /// Checks multi-element pack expansion consistency (WP-4245 D8): any entry
    /// that received a qualifying push, deferral, or not-reached mark in some
    /// element `k in 0..n` must receive one in EVERY element `k in 0..n`;
    /// otherwise it is flagged `ReachShort` so a silent second element cannot
    /// read as `bound`.
    pub(crate) fn key_scope_pack_check(
        &mut self,
        mark: Option<KeyScopeMark>,
        elem_starts: &[usize],
    ) {
        let Some(m) = mark else { return };
        if elem_starts.len() < 3 {
            return;
        }
        let Some(s) = self.key_scopes.scopes.get_mut(m.index as usize) else { return };
        if s.serial != m.serial {
            return;
        }
        let first = elem_starts[0];
        let last = *elem_starts.last().unwrap_or(&first);
        if last <= first || last > s.events.len() {
            return;
        }
        let touched_entry = |ev: ScopeEvent| match ev {
            ScopeEvent::Credit(w) | ScopeEvent::NotReached(w) | ScopeEvent::Defer(w) => Some(w),
            ScopeEvent::Reach(_)
            | ScopeEvent::ReachShort(_)
            | ScopeEvent::ConstexprLookup(_)
            | ScopeEvent::FailedLookup(_)
            | ScopeEvent::FailedSite(_)
            | ScopeEvent::FailedChild(_)
            | ScopeEvent::Twin(_, _)
            | ScopeEvent::TokenLessTwin(_, _) => None,
        };
        let mut all_entries: Vec<WrittenRefId> =
            s.events[first..last].iter().copied().filter_map(touched_entry).collect();
        if all_entries.is_empty() {
            return;
        }
        all_entries.sort_unstable();
        all_entries.dedup();
        let mut short = Vec::new();
        for w in all_entries {
            let ok_all = elem_starts.windows(2).all(|win| {
                s.events[win[0]..win[1]].iter().copied().any(|ev| touched_entry(ev) == Some(w))
            });
            if !ok_all {
                short.push(w);
            }
        }
        for w in short {
            s.events.push(ScopeEvent::ReachShort(w));
        }
    }

    /// Marks `w` (and its dependent qualifier chain) as not-reached on the
    /// active `EmptySweep`-silenced scope, if any (WP-4245 §3.1).
    pub(crate) fn key_scope_mark_empty_sweep(&mut self, w: WrittenRefId) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(owner) = self.written_key_owner() else { return };
        if !self.key_scopes.is_empty_sweep_silenced(owner) {
            return;
        }
        let events = &mut self.key_scopes.scopes[owner.0 as usize].events;
        events.push(ScopeEvent::NotReached(w));
        let mut link = self.ast.written_refs.get(w).qualifier;
        for _ in 0..64 {
            let QualLink::Entry(qid) = link.link() else { break };
            let q = *self.ast.written_refs.get(qid);
            if q.flags & REF_DEPENDENT != 0 {
                events.push(ScopeEvent::NotReached(qid));
            }
            link = q.qualifier;
        }
    }

    /// Records a `Reach(w)` on `scope` (used for secondary operator entries
    /// such as a binary fold's second operator token).
    pub(crate) fn key_scope_note_reach(&mut self, scope: ScopeRef, w: WrittenRefId) {
        if self.key_scopes.recording(scope).is_some() {
            self.key_scopes.scopes[scope.index as usize].events.push(ScopeEvent::Reach(w));
        }
    }

    /// Changes row `index` of scope `scope` by `f` (an overload
    /// resolution's facts); when another row of the buffer then equals
    /// it, it is dropped and that one's index returned.
    pub(crate) fn key_scope_update(
        &mut self,
        scope: ScopeRef,
        index: u32,
        f: impl FnOnce(&mut SubstRef),
    ) -> Option<u32> {
        self.key_scopes.recording(scope)?;
        let rows = &mut self.key_scopes.scopes[scope.index as usize].rows;
        let i = index as usize;
        let mut new = *rows.get(i)?;
        f(&mut new);
        if let Some(j) = rows.iter().enumerate().position(|(j, r)| j != i && *r == new) {
            rows.remove(i);
            return u32::try_from(if j > i { j - 1 } else { j }).ok();
        }
        rows[i] = new;
        Some(index)
    }

    /// A name of scope `scope`'s pattern failed to resolve: its
    /// substitution fails, and the key is not committed.
    pub(crate) fn key_scope_poison(&mut self, scope: ScopeRef) {
        if self.key_scopes.recording(scope).is_some() {
            let s = &mut self.key_scopes.scopes[scope.index as usize];
            if s.kind == SubstKind::Satisfaction {
                // A constraint can finish with an answer after a failed
                // lookup. Keep the key incomplete if the site lost its row.
                s.misses = s.misses.saturating_add(1);
            } else {
                let partial = s.kind == SubstKind::PartialMatch;
                s.poisoned = true;
                if partial {
                    // A poisoned partial commits no key; mark the attempt so
                    // a failed match still charges its caller fail-closed.
                    self.note_attempted_written_miss(Loc::INVALID);
                }
            }
        }
    }

    /// Whether the innermost non-transparent instantiation frame is a
    /// `PartialSpecDeduction` (matching [`Self::written_key_owner`]'s
    /// transparent frames: lambdas, binding initializers, requirements, and
    /// `RequiresExprBody` constraint substitutions; WP-4254).
    pub(crate) fn in_partial_spec_deduction(&self) -> bool {
        for f in self.inst.stack.frames.iter().rev() {
            if f.kind == FrameKind::PartialSpecDeduction {
                return true;
            }
            match f.kind {
                FrameKind::LambdaSubstitution
                | FrameKind::BindingInit
                | FrameKind::RequirementInstantiation
                | FrameKind::PartialOrderingTtp => {}
                k if k.is_constraint_substitution()
                    && self.kind_of(f.entity) == DeclKind::RequiresExprBody => {}
                _ => return false,
            }
        }
        false
    }

    /// Whether the current substitution is inside a requirement (or parameter
    /// list) of a `requires`-expression owned by `scope` (WP-4254, spec/ast.md
    /// §18.14.2): a substitution failure there settles the requirement to
    /// `false` without failing the enclosing substitution, so `scope` records
    /// an `(unresolved)` keyed row instead of poisoning.
    pub(crate) fn in_requirement_for_scope(&self, scope: ScopeRef) -> bool {
        for f in self.inst.stack.frames.iter().rev() {
            if f.key_scope == scope.index + 1 {
                return false;
            }
            if f.kind == FrameKind::RequirementInstantiation
                || (f.kind.is_constraint_substitution()
                    && self.kind_of(f.entity) == DeclKind::RequiresExprBody)
            {
                return true;
            }
            match f.kind {
                FrameKind::LambdaSubstitution | FrameKind::BindingInit => {}
                _ => return false,
            }
        }
        false
    }

    /// Whether a failed lookup can record its bound qualifier prefix.
    pub(crate) fn records_unresolved_prefix(&self, scope: ScopeRef) -> bool {
        self.in_requirement_for_scope(scope) || self.records_failed_attempt_lookup(scope)
    }

    pub(crate) fn records_failed_attempt_lookup(&self, scope: ScopeRef) -> bool {
        self.key_scopes.recording(scope).is_some_and(|s| {
            matches!(
                s.kind,
                SubstKind::PartialMatch
                    | SubstKind::Alias
                    | SubstKind::DefaultArg
                    | SubstKind::Deduction
                    | SubstKind::NttpType
            )
        }) && !self.in_requirement_for_scope(scope)
    }

    /// Whether the active recording key scope can commit a failed attempt key
    /// (used by recovery sites to pass the search naming class to the row).
    pub(crate) fn in_failed_attempt_scope(&self) -> bool {
        self.written_key_scope().is_some_and(|id| {
            let s = &self.key_scopes.scopes[id.0 as usize];
            matches!(
                s.kind,
                SubstKind::PartialMatch
                    | SubstKind::Alias
                    | SubstKind::DefaultArg
                    | SubstKind::Deduction
                    | SubstKind::NttpType
            ) && !self.in_requirement_for_scope(ScopeRef {
                index: id.0,
                serial: s.serial,
                flags: 0,
            })
        })
    }

    /// Records that child substitution `child` failed (with a committed or
    /// matched `Failed` key) directly under `parent`. Skipped inside a
    /// `requires`-expression requirement, where child failure settles the
    /// requirement without failing the enclosing key.
    pub(crate) fn note_failed_child_delegation(
        &mut self,
        parent: Option<KeyScopeId>,
        child: SubstDelegation,
    ) {
        let Some(id) = parent else { return };
        if id.0 < self.key_scopes.silenced() || self.in_written_resolution_trial() {
            return;
        }
        let Some(s) = self.key_scopes.scopes.get(id.0 as usize) else { return };
        if !matches!(
            s.kind,
            SubstKind::PartialMatch
                | SubstKind::Alias
                | SubstKind::DefaultArg
                | SubstKind::Deduction
                | SubstKind::NttpType
        ) {
            return;
        }
        let scope_ref = ScopeRef { index: id.0, serial: s.serial, flags: 0 };
        if self.in_requirement_for_scope(scope_ref) {
            return;
        }
        let s = &mut self.key_scopes.scopes[id.0 as usize];
        if s.mode == KeyMode::Record {
            if let Some(idx) = s.delegations.iter().position(|&d| d == child) {
                let idx = u32::try_from(idx).unwrap_or(u32::MAX);
                s.events.push(ScopeEvent::FailedChild(idx));
            }
            if s.shadow_failed {
                s.skip_failed_child.get_or_insert(child);
            }
        } else {
            s.skip_failed_child.get_or_insert(child);
        }
    }

    /// Temporarily removes the innermost SFINAE state's `first` diagnostic when
    /// an error was already trapped before a nested alias or default-argument
    /// substitution began, so the nested substitution observes its own first
    /// trapped diagnostic without clobbering the caller's.
    pub(crate) fn save_outer_sfinae_first(&self, trapped: u32) -> Option<kiln_diag::Diag> {
        if trapped == 0 {
            return None;
        }
        self.inst.sfinae.borrow_mut().last_mut().and_then(|st| st.first.take())
    }

    /// Reads the innermost SFINAE state's `first` diagnostic identifier as a
    /// `FailReason` and restores `saved` if an outer diagnostic was saved.
    pub(crate) fn finish_nested_sfinae_reason(&self, saved: Option<kiln_diag::Diag>) -> FailReason {
        let mut sf = self.inst.sfinae.borrow_mut();
        let reason = sf
            .last()
            .and_then(|st| st.first.as_ref())
            .and_then(kiln_diag::Diag::id)
            .map_or(FailReason::MISMATCH, FailReason::diagnostic);
        if let Some(outer) = saved
            && let Some(st) = sf.last_mut()
        {
            st.first = Some(outer);
        }
        reason
    }

    /// Whether an open diagnostic capture is currently holding diagnostics
    /// instead of routing them to the active SFINAE trap.
    pub(crate) fn is_diag_capture_holding(&self) -> bool {
        self.diag_capture.borrow().as_ref().is_some_and(|c| self.capture_holds(c))
    }

    /// Records the failing dependent entry `w` on the active failed-attempt
    /// key scope when a SFINAE error occurred at `w` after lookup succeeded
    /// (access failure, call-arity failure, or single-candidate overload
    /// failure). Leaves the scope's rows unchanged.
    pub(crate) fn note_written_attempt_failure(&mut self, w: WrittenRefId) {
        if !self.ast.written_refs.subst_keys_on()
            || !self.inst.stack.is_sfinae()
            || self.in_written_resolution_trial()
            || self.is_diag_capture_holding()
        {
            return;
        }
        if self.ast.written_refs.get(w).flags & REF_DEPENDENT == 0 {
            return;
        }
        let Some(id) = self.written_key_owner() else { return };
        if id.0 < self.key_scopes.silenced() {
            return;
        }
        let s = &self.key_scopes.scopes[id.0 as usize];
        if s.mode == KeyMode::Skip {
            self.note_skip_failed_lookup(w);
            return;
        }
        let scope = ScopeRef { index: id.0, serial: s.serial, flags: 0 };
        if !self.records_failed_attempt_lookup(scope) {
            return;
        }
        let s = &mut self.key_scopes.scopes[scope.index as usize];
        s.events.push(ScopeEvent::FailedSite(w));
        if s.shadow_failed {
            s.skip_failed_entry.get_or_insert(w);
        }
    }

    /// Records the failing dependent entry at `loc` in the active
    /// failed-attempt key scope's region (e.g. a nested-name-specifier
    /// component whose access check failed after lookup succeeded).
    pub(crate) fn note_written_attempt_failure_at_loc(&mut self, loc: Loc) {
        if !loc.is_valid()
            || !self.ast.written_refs.subst_keys_on()
            || !self.inst.stack.is_sfinae()
            || self.in_written_resolution_trial()
            || self.is_diag_capture_holding()
        {
            return;
        }
        let Some(id) = self.written_key_owner() else { return };
        if id.0 < self.key_scopes.silenced() {
            return;
        }
        let (mode, serial, region_decl, kind) = {
            let s = &self.key_scopes.scopes[id.0 as usize];
            (s.mode, s.serial, s.region_decl, s.kind)
        };
        let scope = ScopeRef { index: id.0, serial, flags: 0 };
        if mode == KeyMode::Record && !self.records_failed_attempt_lookup(scope) {
            return;
        }
        if mode == KeyMode::Skip
            && (!matches!(
                kind,
                SubstKind::PartialMatch
                    | SubstKind::Alias
                    | SubstKind::DefaultArg
                    | SubstKind::NttpType
            ) || self.in_requirement_for_scope(scope))
        {
            return;
        }
        let entry = if kind == SubstKind::Deduction {
            self.dependent_entry_at_loc(loc, region_decl)
        } else if let Some(region_key) = self.written_key_pattern_region(region_decl, kind) {
            self.ast.written_refs.subst_region_for(region_key, kind).map(|(w, _, _)| w).find(|&w| {
                let r = self.ast.written_refs.get(w);
                r.flags & REF_DEPENDENT != 0 && r.range.lo == loc
            })
        } else {
            None
        };
        if let Some(w) = entry {
            if mode == KeyMode::Skip {
                self.note_skip_failed_lookup(w);
            } else {
                let s = &mut self.key_scopes.scopes[scope.index as usize];
                s.events.push(ScopeEvent::FailedSite(w));
                if s.shadow_failed {
                    s.skip_failed_entry.get_or_insert(w);
                }
            }
        }
    }

    /// Looks up a dependent `WrittenRefs` entry whose `range.lo == loc` using
    /// an incremental per-`KeyScopes` cursor index so repeated `Deduction`
    /// failure-site lookups run in amortized O(1) without scanning the table.
    fn dependent_entry_at_loc(&mut self, loc: Loc, region_decl: DeclId) -> Option<WrittenRefId> {
        let len = self.ast.written_refs.len();
        let tgen = self.ast.written_refs.entries_truncation_gen();
        if len < self.key_scopes.dep_loc_indexed || tgen != self.key_scopes.dep_loc_truncation_gen {
            self.key_scopes.dep_loc_indexed = 0;
            self.key_scopes.dep_loc_truncation_gen = tgen;
            self.key_scopes.dep_entry_by_loc.clear();
            self.key_scopes.dep_entry_by_loc_extra.clear();
        }
        let start = self.key_scopes.dep_loc_indexed;
        if start < len {
            for (w, r) in self.ast.written_refs.iter_from(start) {
                #[cfg(test)]
                {
                    self.key_scopes.dep_loc_scan_steps += 1;
                }
                if r.flags & REF_DEPENDENT != 0 {
                    match self.key_scopes.dep_entry_by_loc.entry(r.range.lo) {
                        std::collections::hash_map::Entry::Vacant(v) => {
                            v.insert(w);
                        }
                        std::collections::hash_map::Entry::Occupied(_) => {
                            self.key_scopes
                                .dep_entry_by_loc_extra
                                .entry(r.range.lo)
                                .or_default()
                                .push(w);
                        }
                    }
                }
            }
            self.key_scopes.dep_loc_indexed = len;
        }
        let &first = self.key_scopes.dep_entry_by_loc.get(&loc)?;
        let extra = self.key_scopes.dep_entry_by_loc_extra.get(&loc);
        let is_dep = |w: WrittenRefId| {
            let r = self.ast.written_refs.get(w);
            r.flags & REF_DEPENDENT != 0 && r.range.lo == loc
        };
        if extra.is_none() {
            return is_dep(first).then_some(first);
        }
        let written_ft = WrittenRefs::subst_written_decl(&self.ast, region_decl);
        let written_pat = self.ast.template_info(written_ft).and_then(|i| i.pattern);
        let first_ft = self.ast.first(written_ft);
        let first_pat = written_pat.map(|p| self.ast.first(p));
        let matches_owner = |w: WrittenRefId| {
            let Some(enc) = self.ast.written_refs.get(w).enclosing else { return false };
            let enc_first = self.ast.first(enc);
            if enc_first == first_ft || first_pat == Some(enc_first) {
                return true;
            }
            self.ast.decls.get(enc).ctx().is_some_and(|c| {
                let c_first = self.ast.first(c);
                c_first == first_ft || first_pat == Some(c_first)
            })
        };
        std::iter::once(first)
            .chain(extra.into_iter().flatten().copied())
            .find(|&w| is_dep(w) && matches_owner(w))
    }

    /// Records the first failing entry observed during a `Skip` repeat
    /// so `repeated_attempt_key` can detect failure-point divergence (L1).
    pub(crate) fn note_skip_failed_lookup(&mut self, w: WrittenRefId) {
        if self.key_scopes.scopes.is_empty()
            || self.key_scopes.image_builds != 0
            || self.in_written_resolution_trial()
        {
            return;
        }
        let Some(id) = self.written_key_owner() else { return };
        if id.0 < self.key_scopes.silenced() {
            return;
        }
        let s = &self.key_scopes.scopes[id.0 as usize];
        if s.mode != KeyMode::Skip
            || !matches!(
                s.kind,
                SubstKind::PartialMatch
                    | SubstKind::Satisfaction
                    | SubstKind::Alias
                    | SubstKind::DefaultArg
                    | SubstKind::NttpType
            )
        {
            return;
        }
        let scope_ref = ScopeRef { index: id.0, serial: s.serial, flags: 0 };
        if self.in_requirement_for_scope(scope_ref) {
            if let Some(existing) =
                self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra)
                && !self
                    .ast
                    .written_refs
                    .subst_rows(existing)
                    .iter()
                    .any(|r| r.entry == w && r.flags & REF_UNRESOLVED != 0)
            {
                self.key_scopes.scopes[id.0 as usize].skip_binding_diverged = true;
            }
            return;
        }
        if s.kind != SubstKind::Satisfaction {
            self.key_scopes.scopes[id.0 as usize].skip_failed_entry.get_or_insert(w);
        }
    }

    /// Whether the innermost owning key scope is a `Skip` repeat of an
    /// already-committed substitution key (WP-4665, WP-4788).
    pub(crate) fn is_active_committed_repeat_key(&self) -> bool {
        let Some(owner) = self.written_key_owner() else { return false };
        if owner.0 < self.key_scopes.silenced() {
            return false;
        }
        let s = &self.key_scopes.scopes[owner.0 as usize];
        s.mode == KeyMode::Skip
            && self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra).is_some()
    }

    /// Flags a `Skip` repeat of an already-committed key when a concrete lookup
    /// binding is not covered by the committed key's rows (WP-4665).
    pub(crate) fn note_skip_uncovered_binding(
        &mut self,
        entry: WrittenRefId,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        builtin: bool,
    ) {
        if self.key_scopes.scopes.is_empty()
            || self.key_scopes.image_builds != 0
            || self.in_written_resolution_trial()
        {
            return;
        }
        let Some(owner) = self.written_key_owner() else { return };
        if owner.0 < self.key_scopes.silenced() {
            return;
        }
        let s = &self.key_scopes.scopes[owner.0 as usize];
        if s.mode != KeyMode::Skip || s.skip_binding_diverged {
            return;
        }
        let Some(existing) =
            self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra)
        else {
            return;
        };
        if !rows_cover_written_binding(
            &self.ast,
            self.ast.written_refs.subst_rows(existing),
            entry,
            entity,
            found,
            builtin,
        ) {
            self.key_scopes.scopes[owner.0 as usize].skip_binding_diverged = true;
        }
    }

    /// Flags a `Skip` repeat of an already-committed key when its substituted
    /// canonical type root disagrees with the committed key's root (WP-4665).
    pub(crate) fn check_skip_root_type(&mut self, id: KeyScopeId, ty: QualType) {
        if self.key_scopes.image_builds != 0 {
            return;
        }
        let Some(s) = self.key_scopes.scopes.get(id.0 as usize) else { return };
        if s.mode != KeyMode::Skip || s.skip_binding_diverged {
            return;
        }
        let Some(existing) =
            self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra)
        else {
            return;
        };
        if let [slot] = self.ast.written_refs.subst_root(existing)
            && let Some(prev) = slot.as_type()
            && self.ast.types.canonical(prev) != self.ast.types.canonical(ty)
        {
            self.key_scopes.scopes[id.0 as usize].skip_binding_diverged = true;
        }
    }

    /// Flags a `Skip` repeat of an already-committed key when its substituted
    /// canonical argument-list root disagrees with the committed key's root
    /// (WP-4665).
    pub(crate) fn check_skip_root_args(&mut self, id: KeyScopeId, args: ArgListId) {
        if self.key_scopes.image_builds != 0 {
            return;
        }
        let Some(s) = self.key_scopes.scopes.get(id.0 as usize) else { return };
        if s.mode != KeyMode::Skip || s.skip_binding_diverged {
            return;
        }
        let Some(existing) =
            self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra)
        else {
            return;
        };
        if let [slot] = self.ast.written_refs.subst_root(existing)
            && let Some(prev) = slot.as_args()
            && self.ast.types.canonical_args(prev) != self.ast.types.canonical_args(args)
        {
            self.key_scopes.scopes[id.0 as usize].skip_binding_diverged = true;
        }
    }

    #[cfg(test)]
    pub(crate) fn key_scope_unresolved_or_poison(&mut self, w: WrittenRefId, scope: ScopeRef) {
        let _ = self.key_scope_unresolved_lookup(w, scope, None, None);
    }

    /// Records a negative lookup for a completed requirement or a failed
    /// attempt. Leaves the ordinary specialization table alone.
    pub(crate) fn key_scope_unresolved_lookup(
        &mut self,
        w: WrittenRefId,
        scope: ScopeRef,
        naming: Option<DeclId>,
        found: Option<DeclId>,
    ) -> Option<u32> {
        if self.in_written_resolution_trial() {
            return None;
        }
        let attempt = self.records_failed_attempt_lookup(scope);
        if !attempt && !self.key_scope_accepts_unresolved(scope) {
            self.key_scope_poison(scope);
            return None;
        }
        let naming_class = naming.filter(|&d| {
            matches!(
                self.kind_of(d),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            )
        });
        let routes =
            if naming_class.is_none() { self.qualified_pattern_routes(w, None) } else { None };
        let row = SubstRef {
            entry: w,
            entity: None,
            found: found.filter(|_| attempt).map(|d| self.ast.first(d)),
            adl: None,
            routes,
            udir: None,
            naming_class: naming_class.filter(|_| attempt).map(|d| self.ast.first(d)),
            flags: REF_UNRESOLVED,
            how: kiln_ast::written_refs::RefLookup::None,
        };
        let index = self.key_scope_push(scope, row)?;
        if attempt {
            let s = &mut self.key_scopes.scopes[scope.index as usize];
            s.events.push(ScopeEvent::FailedLookup(w));
            if s.shadow_failed {
                s.skip_failed_entry.get_or_insert(w);
            }
        }
        Some(index)
    }

    /// Unsatisfied requirements and atomic constraints are completed answers.
    pub(crate) fn key_scope_accepts_unresolved(&self, scope: ScopeRef) -> bool {
        self.in_requirement_for_scope(scope)
            || self.key_scopes.recording(scope).is_some_and(|s| s.kind == SubstKind::Satisfaction)
    }

    /// Poisons the active recording key scope when a failing site cannot record
    /// its name or qualifier prefix (WP-4254 / WP-4670 fail-closed backstop).
    pub(crate) fn poison_requirement_key_scope(&mut self) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        let serial = self.key_scopes.scopes[id.0 as usize].serial;
        let k = ScopeRef { index: id.0, serial, flags: 0 };
        if self.records_unresolved_prefix(k) {
            self.key_scope_poison(k);
        }
    }

    /// Poisons the active recording key scope only when inside a requirement
    /// of a `requires`-expression (WP-4254), for sites whose failed attempt
    /// lookups and qualifier prefixes are already recorded outside requirements
    /// (WP-4704).
    pub(crate) fn poison_requirement_only_key_scope(&mut self) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        let serial = self.key_scopes.scopes[id.0 as usize].serial;
        let k = ScopeRef { index: id.0, serial, flags: 0 };
        if self.in_requirement_for_scope(k) {
            self.key_scope_poison(k);
        }
    }

    /// Snapshots failure evidence on the active failed-attempt key scope so a
    /// failing expression site can verify whether its sub-substitution already
    /// recorded a failed lookup, failed child, miss, or poison (WP-4704).
    pub(crate) fn active_attempt_evidence_mark(
        &self,
    ) -> Option<(KeyScopeId, u32, usize, u16, bool)> {
        let id = self.written_key_scope()?;
        let s = &self.key_scopes.scopes[id.0 as usize];
        let scope = ScopeRef { index: id.0, serial: s.serial, flags: 0 };
        if !self.records_failed_attempt_lookup(scope) {
            return None;
        }
        Some((id, s.serial, s.events.len(), s.misses, s.poisoned))
    }

    /// True if the active failed-attempt key scope recorded at least one new
    /// failure event, miss, or poison since `mark` (WP-4704).
    pub(crate) fn active_attempt_has_new_evidence(
        &self,
        mark: Option<(KeyScopeId, u32, usize, u16, bool)>,
    ) -> bool {
        let Some((id, serial, events, misses, poisoned)) = mark else {
            return false;
        };
        let Some(s) = self.key_scopes.scopes.get(id.0 as usize) else {
            return false;
        };
        if s.serial != serial {
            return false;
        }
        s.poisoned != poisoned
            || s.misses > misses
            || s.events[events.min(s.events.len())..]
                .iter()
                .any(|ev| matches!(ev, ScopeEvent::FailedLookup(_) | ScopeEvent::FailedChild(_)))
    }

    /// A failed qualifier path cannot be attributed to a written entry.
    pub(crate) fn poison_failed_lookup_prefix(&mut self) {
        let Some(id) = self.written_key_scope() else { return };
        let serial = self.key_scopes.scopes[id.0 as usize].serial;
        let scope = ScopeRef { index: id.0, serial, flags: 0 };
        if self.records_unresolved_prefix(scope) {
            self.key_scope_poison(scope);
        }
    }

    /// Stops the scopes open now from recording until
    /// [`Self::key_scope_resume`] (§18.14.3: a suspension is a depth). A
    /// scope opened meanwhile records as usual.
    pub(crate) fn key_scope_suspend(&mut self) {
        self.key_scope_suspend_kind(SuspendKind::Trial);
    }

    /// [`Self::key_scope_suspend`] for an empty pack expansion sweep
    /// (`Substituter::sweep_empty`; WP-4245 §3.1): visited recording sites
    /// positively mark their entries as not-reached instead of pushing rows.
    pub(crate) fn key_scope_suspend_empty_sweep(&mut self) {
        self.key_scope_suspend_kind(SuspendKind::EmptySweep);
    }

    fn key_scope_suspend_kind(&mut self, kind: SuspendKind) {
        if self.records_written_refs() {
            let depth = u32::try_from(self.key_scopes.scopes.len()).unwrap_or(u32::MAX);
            let below = depth.max(self.key_scopes.silenced());
            self.key_scopes.suspend.push((below, self.inst.stack.len(), kind));
        }
    }

    /// Undoes one [`Self::key_scope_suspend`].
    pub(crate) fn key_scope_resume(&mut self) {
        if self.records_written_refs() {
            let _ = self.key_scopes.suspend.pop();
        }
    }

    /// A pack sweep, an ordering trial, or a non-recording tooling replay
    /// (such as [`Sema::replay_alias_key_root`] or any scope with
    /// `written_refs` temporarily turned off) discards its own substitutions,
    /// including transparent requirement/lambda/binding frames pushed while
    /// sweeping its pattern (WP-4254 H8, WP-4757). An independent nested
    /// instantiation, satisfaction check, or nested partial-specialization
    /// deduction outside a non-recording replay still does real work.
    pub(crate) fn in_written_resolution_trial(&self) -> bool {
        self.key_scopes.replaying_alias_root
            || !self.records_written_refs()
            || self.key_scopes.suspend.last().is_some_and(|&(below, depth, _)| {
                self.inst.stack.frames.get(depth..).is_some_and(|fs| {
                    fs.iter().all(|f| {
                        if f.key_scope > below {
                            return false;
                        }
                        match f.kind {
                            FrameKind::LambdaSubstitution
                            | FrameKind::BindingInit
                            | FrameKind::RequirementInstantiation
                            | FrameKind::DefaultArgChecking
                            | FrameKind::PriorArgSubstitution
                            | FrameKind::BuildingDeductionGuides
                            | FrameKind::PartialOrderingTtp => true,
                            FrameKind::ConstraintSubstitution => {
                                self.kind_of(f.entity) == DeclKind::RequiresExprBody
                            }
                            _ => false,
                        }
                    })
                })
            })
    }

    /// The scope of `id` as the recording sites hold it, with the flags
    /// of a row made from pattern node `node` (§18.14.2: `SUBST_EXPANDED`
    /// for a node reached through an alias expansion, unless the scope
    /// is the alias template's own and holds the entry `w`).
    pub(crate) fn key_scope_ref(
        &self,
        id: KeyScopeId,
        w: WrittenRefId,
        node: Option<PatternNode>,
    ) -> ScopeRef {
        let s = &self.key_scopes.scopes[id.0 as usize];
        let expanded = node.is_some_and(|n| self.ast.written_refs.is_expanded_node(n))
            && !(s.kind == SubstKind::Alias
                && self.ast.written_refs.get(w).enclosing.is_some_and(|e| {
                    let t = self.ast.described_template(e).unwrap_or(e);
                    let written = WrittenRefs::subst_written_decl(&self.ast, s.template);
                    self.ast.first(t) == self.ast.first(written)
                }));
        let flags = if expanded { SUBST_EXPANDED } else { 0 };
        ScopeRef { index: id.0, serial: s.serial, flags }
    }

    /// The key scope the rows of names resolved now go to (§18.14.3).
    pub(crate) fn written_key_scope(&self) -> Option<KeyScopeId> {
        let id = self.written_key_owner()?;
        self.key_scope_records(id).then_some(id)
    }

    /// True when the innermost non-`PartialOrderingTtp` instantiation frame is
    /// a `PartialSpecDeduction` for `decl` (WP-4255).
    pub(crate) fn is_active_partial_deduction(&self, decl: DeclId) -> bool {
        self.inst
            .stack
            .frames
            .iter()
            .rev()
            .find(|f| f.kind != FrameKind::PartialOrderingTtp)
            .is_some_and(|f| f.kind == FrameKind::PartialSpecDeduction && f.entity == decl)
    }

    /// The scope owning the substitution, including a skipped scope: its
    /// first run may already have committed the concrete result.
    ///
    /// Walk from the innermost frame. Lambda substitutions, binding
    /// initializers, requirement instantiations, and template-template
    /// parameter ordering frames (when not overridden by `set_spec_key` for a
    /// foreign template) are transparent; a frame that owns a scope gives it;
    /// a constraint substitution continues outward only to the satisfaction
    /// check of the same entity. Any other frame gives none. `None` after one
    /// bool test when keys are off or no scope is open.
    pub(crate) fn written_key_owner(&self) -> Option<KeyScopeId> {
        self.written_key_owner_for(None)
    }

    fn written_key_owner_for(&self, nttp_param: Option<DeclId>) -> Option<KeyScopeId> {
        if self.key_scopes.scopes.is_empty() || self.in_written_current_instantiation_rebuild() {
            return None;
        }
        let over = self.ast.written_refs.spec_key();
        let mut sat_of: Option<DeclId> = None;
        let mut fn_default_of: Option<DeclId> = None;
        for (i, f) in self.inst.stack.frames.iter().enumerate().rev() {
            if let Some((d, spec)) = over
                && i < d as usize
            {
                // `get_function_spec_signature` / `finish_function_spec_explicit`
                // sets `spec_key` at `stack.len()` directly inside its own
                // `DeducedArgSubstitution` frame so formed-specialization rows go
                // to `spec`; let that frame's own `Deduction` key scope still
                // record the signature's rows.
                let own_deduction = i + 1 == d as usize
                    && f.kind == FrameKind::DeducedArgSubstitution
                    && f.key_scope != 0
                    && sat_of.is_none()
                    && fn_default_of.is_none()
                    && self.key_scopes.scopes.get((f.key_scope - 1) as usize).is_some_and(|s| {
                        s.kind == SubstKind::Deduction
                            && self.ast.spec_info(spec).is_some_and(|(_, info)| {
                                self.ast.first(info.template) == s.template
                            })
                    });
                if !own_deduction {
                    return None;
                }
            }
            if f.key_scope != 0 {
                if sat_of.is_some_and(|e| !(f.kind.is_satisfaction_check() && f.entity == e)) {
                    return None;
                }
                let id = KeyScopeId(f.key_scope - 1);
                if fn_default_of.is_some_and(|ft| {
                    self.key_scopes
                        .scopes
                        .get(id.0 as usize)
                        .is_none_or(|s| !(s.kind == SubstKind::Deduction && s.template == ft))
                }) {
                    return None;
                }
                return Some(id);
            }
            match f.kind {
                FrameKind::LambdaSubstitution
                | FrameKind::BindingInit
                | FrameKind::RequirementInstantiation
                | FrameKind::PartialOrderingTtp => {}
                // The SFINAE checking frame used by arg_equals_default
                // only compares an already converted argument for printing.
                FrameKind::DefaultTemplateArg | FrameKind::DefaultArgChecking
                    if Some(f.entity) == nttp_param && f.sfinae != Some(true) => {}
                // A function template's own default template argument and
                // prior-arg substitution frames are transparent to its
                // enclosing `Deduction` key scope.
                FrameKind::DefaultTemplateArg
                | FrameKind::DefaultArgChecking
                | FrameKind::PriorArgSubstitution
                    if self.kind_of(f.template) == DeclKind::FunctionTemplate
                        && f.sfinae != Some(true)
                        && sat_of.is_none()
                        && fn_default_of.is_none_or(|cur| cur == self.ast.first(f.template)) =>
                {
                    fn_default_of = Some(self.ast.first(f.template));
                }
                k if k.is_constraint_substitution()
                    && self.kind_of(f.entity) == DeclKind::RequiresExprBody => {}
                k if k.is_constraint_substitution() && sat_of.is_none() => sat_of = Some(f.entity),
                _ => return None,
            }
        }
        None
    }

    pub(crate) fn has_covered_written_row(
        &self,
        entry: WrittenRefId,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        builtin: bool,
    ) -> bool {
        let Some(owner) = self.written_key_owner() else { return false };
        let s = &self.key_scopes.scopes[owner.0 as usize];
        // A one-candidate call can finish its keyed row before its
        // ordinary row is restored from the conversion check.
        if self.key_scope_records(owner)
            && !s.shadow_failed
            && rows_cover_written_binding(&self.ast, &s.rows, entry, entity, found, builtin)
        {
            return true;
        }
        let t = &self.ast.written_refs;
        let Some(key) = t.subst_key_of(s.kind, s.template, s.args, s.extra) else {
            return false;
        };
        rows_cover_written_binding(&self.ast, t.subst_rows(key), entry, entity, found, builtin)
    }

    /// The row targets of a name resolved now: [`Self::written_spec_key`]
    /// and [`Self::written_key_scope`]. Both may be empty. The concrete
    /// resolution site then accounts for the uncovered lookup.
    ///
    /// When the owning key scope is recording, records a `Reach(w)` event
    /// (WP-4245 D8). When silenced by an `EmptySweep` suspension (and no
    /// outer `Trial`), marks `w` (and its dependent qualifier chain) as
    /// not-reached (WP-4245 §3.1).
    pub(crate) fn suspend_attempt_lookup_count(&self, on: bool) {
        let n = self.key_scopes.lookup_count_suspended.get();
        self.key_scopes.lookup_count_suspended.set(if on {
            n.saturating_add(1)
        } else {
            n.saturating_sub(1)
        });
    }

    pub(crate) fn written_row_keys(
        &mut self,
        w: WrittenRefId,
        node: Option<PatternNode>,
    ) -> RowKeys {
        self.note_attempted_written_lookup(w);
        self.written_row_keys_inner(w, node)
    }

    /// Like [`Self::written_row_keys`], for an occurrence carried forward as
    /// still dependent (`SUBST_DEPENDENT`) without performing a lookup, so it
    /// is not recorded as a reached lookup on an enclosing deduction attempt.
    pub(crate) fn written_row_keys_still_dependent(
        &mut self,
        w: WrittenRefId,
        node: Option<PatternNode>,
    ) -> RowKeys {
        self.written_row_keys_inner(w, node)
    }

    fn written_row_keys_inner(&mut self, w: WrittenRefId, node: Option<PatternNode>) -> RowKeys {
        let owner = self.written_key_owner();
        let (spec, template_kind) = self.written_spec_row().map_or((None, None), |(spec, kind)| {
            (Some(spec), kind.filter(|_| self.ast.written_refs.subst_keys_on()))
        });
        let key = if let Some(owner) = owner {
            if self.key_scope_records(owner) {
                self.key_scopes.scopes[owner.0 as usize].events.push(ScopeEvent::Reach(w));
                Some(self.key_scope_ref(owner, w, node))
            } else {
                if self.key_scopes.is_empty_sweep_silenced(owner) {
                    self.key_scope_mark_empty_sweep(w);
                }
                None
            }
        } else {
            None
        };
        RowKeys { spec, key, miss: None, template_kind }
    }

    /// `keys` for a row of entry `w` made from pattern node `node` (the
    /// scope's flags recomputed).
    pub(crate) fn rekey(&self, keys: RowKeys, w: WrittenRefId, node: PatternNode) -> RowKeys {
        RowKeys {
            spec: keys.spec,
            key: keys.key.map(|k| self.key_scope_ref(KeyScopeId(k.index), w, Some(node))),
            miss: keys.miss,
            template_kind: keys.template_kind,
        }
    }

    /// The keyed row of an entry substituted and still dependent
    /// (§18.14.2), and the expanded mark of the node it now stands for:
    /// `old` stood for entry `w`, `new` does now.
    pub(crate) fn note_keyed_still_dependent(
        &mut self,
        w: WrittenRefId,
        key: Option<ScopeRef>,
        old: PatternNode,
        new: PatternNode,
    ) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let in_alias =
            self.inst.stack.frames.last().is_some_and(|f| f.kind == FrameKind::AliasTemplate);
        if in_alias || self.ast.written_refs.is_expanded_node(old) {
            self.ast.written_refs.note_expanded_node(new);
        }
        if let Some(k) = key {
            self.push_keyed_still_dependent(w, k);
        } else {
            self.key_scope_mark_empty_sweep(w);
        }
    }

    /// The keyed row of a dependent field designator whose designated
    /// initializer remains dependent after substitution (WP-4256).
    pub(crate) fn note_keyed_designator_still_dependent(
        &mut self,
        w: WrittenRefId,
        key: Option<ScopeRef>,
    ) {
        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        if let Some(k) = key {
            self.push_keyed_still_dependent(w, k);
        } else {
            self.key_scope_mark_empty_sweep(w);
        }
    }

    /// Pushes a `SUBST_DEPENDENT` keyed row for entry `w` on recording scope `k`.
    pub(crate) fn push_keyed_still_dependent(&mut self, w: WrittenRefId, k: ScopeRef) {
        let row = SubstRef {
            entry: w,
            entity: None,
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: SUBST_DEPENDENT,
            how: kiln_ast::written_refs::RefLookup::None,
        };
        let _ = self.key_scope_push(k, row);
    }
}

/// Namespace-scope declaration extents (spec/ast.md §18.14.11, WP-5062): a
/// declaration at namespace scope is accounted like a specialization with
/// no arguments, as a non-template class is (WP-5055). Its extent opens at
/// the declaration's head (before a template head and the
/// decl-specifiers), is kept through its declarators and initializers, and
/// is suspended for a function body unless the function's return type is a
/// placeholder (the body's deduction decides the declared type). A miss
/// puts the entities the declaration declares (variables, functions,
/// typedefs and aliases, enumerations, and function, variable and alias
/// templates and concepts, an out-of-line member definition's member
/// included) in `extent_miss`; a declarator's own part charges that
/// declarator alone. A reader charges where it names such an entity
/// ([`Sema::probe_named_extent`]), where a substitution key of such a
/// template opens, and where a specialization of it is declared.
impl Sema<'_, '_> {
    /// Opens the extent of a declaration at namespace scope (spec/ast.md
    /// §18.14.11, WP-5062), paired with
    /// [`Self::act_on_finish_namespace_decl`].
    pub fn act_on_start_namespace_decl(&mut self) {
        if !self.extent_events_possible() {
            return;
        }
        let ctx = self.ctx;
        let last = self.ast.decls.member_list(ctx).and_then(|m| m.last);
        let me = self.begin_member_extent(ctx, true);
        if !me.is_active() {
            return;
        }
        let depth = self.key_scopes.extents.len() as u32;
        self.key_scopes.ns_decls.push(NsDecl {
            me,
            depth,
            ctx,
            last,
            head_missed: None,
            at_init: None,
            declarator_missed: false,
            declarators: Vec::new(),
            suspended: None,
            lambda_bodies: Vec::new(),
        });
    }

    /// The innermost namespace-scope declaration extent, when it is the
    /// innermost open extent.
    fn ns_decl_innermost(&self) -> Option<usize> {
        let i = self.key_scopes.ns_decls.len().checked_sub(1)?;
        let n = &self.key_scopes.ns_decls[i];
        (n.suspended.is_none() && self.key_scopes.extents.len() == n.depth as usize).then_some(i)
    }

    /// The end of a namespace-scope simple-declaration's decl-specifiers:
    /// every declarator reads them, each its own part besides.
    pub fn act_on_namespace_decl_specifiers(&mut self) {
        if let Some(i) = self.ns_decl_innermost() {
            // The decl-specifiers' base-choice reads are every declarator's.
            self.drain_base_choice_reads();
            let missed = self.key_scopes.extents.last().is_some_and(|e| e.missed);
            self.key_scopes.ns_decls[i].head_missed = Some(missed);
        }
    }

    /// The start of the initializer of namespace-scope declarator `v`: a
    /// miss in the initializer alone is not read by a use of a variable
    /// whose value no constant expression reads
    /// ([`Self::initializer_read_by_uses`]).
    pub fn act_on_namespace_declarator_init(&mut self, v: Option<DeclId>) {
        let Some(i) = self.ns_decl_innermost() else { return };
        // The declarator's base-choice reads are not the initializer's.
        self.drain_base_choice_reads();
        let missed = self.key_scopes.extents.last().is_some_and(|e| e.missed);
        let read = v.is_none_or(|v| self.initializer_read_by_uses(v));
        self.key_scopes.ns_decls[i].at_init = Some((missed, read));
    }

    /// Whether a use of `v` can read its initializer: not a variable of a
    /// written, complete, non-`const`, non-reference type that is not
    /// `constexpr` (no constant expression reads its value, [expr.const]/4,
    /// and its type does not come from the initializer).
    fn initializer_read_by_uses(&self, v: DeclId) -> bool {
        let n = self.ast.decls.get(v);
        if n.kind() != DeclKind::Var {
            return true;
        }
        let Some(ty) = n.ty() else { return true };
        self.contains_placeholder(ty)
            || matches!(self.ast.types.canonical_view(ty), TypeView::IncompleteArray(_))
            || self.ast.types.is_reference(ty)
            || self.ast.types.effective_quals(ty).is_const()
            || self.ast.decls.var(v).is_none_or(|x| x.spec.is_constexpr())
    }

    /// The end of a namespace-scope declarator and its initializer, which
    /// declared `v`: a miss since the decl-specifiers puts `v` in
    /// `extent_miss`; the next declarator starts from the decl-specifiers'
    /// state.
    pub fn act_on_namespace_declarator(&mut self, v: Option<DeclId>) {
        let Some(i) = self.ns_decl_innermost() else { return };
        // The base-choice reads the declarator made are applied before its
        // part is accounted.
        self.drain_base_choice_reads();
        let Some(head) = self.key_scopes.ns_decls[i].head_missed else { return };
        let at_init = self.key_scopes.ns_decls[i].at_init.take();
        let bodies = std::mem::take(&mut self.key_scopes.ns_decls[i].lambda_bodies);
        let whole = v.and_then(|v| self.whole_lambda_initializer(v));
        let bodies_missed = bodies.iter().any(|&l| Some(l) != whole);
        let Some(e) = self.key_scopes.extents.last_mut() else { return };
        let mut missed = std::mem::replace(&mut e.missed, head) || bodies_missed;
        if let Some((before, false)) = at_init {
            missed = before;
        }
        if let Some(v) = v {
            if missed && self.is_ns_decl_target(v) {
                let _ = self.insert_extent_miss(self.ast.first(v));
            }
            self.key_scopes.ns_decls[i].declarators.push(v);
        }
        self.key_scopes.ns_decls[i].declarator_missed |= missed;
    }

    /// Ends the extent [`Self::act_on_start_namespace_decl`] opened: a miss
    /// puts every entity the declaration added to its context (other than
    /// the declarators already accounted) in `extent_miss`.
    pub fn act_on_finish_namespace_decl(&mut self) {
        let Some(mut n) = self.key_scopes.ns_decls.pop() else { return };
        if let Some(e) = n.suspended.take() {
            self.key_scopes.extents.push(e);
        }
        let depth = n.depth as usize;
        debug_assert_eq!(
            self.key_scopes.extents.len(),
            depth,
            "a namespace-scope declaration's extent ends as the innermost open extent"
        );
        self.key_scopes.unobservable_exc_depth = n.me.saved_unobservable;
        if depth > 0 && depth == self.key_scopes.extents.len() {
            self.drain_base_choice_reads();
        }
        let missed = if depth > 0 && depth <= self.key_scopes.extents.len() {
            self.key_scopes.extents.remove(depth - 1).missed
        } else {
            false
        } || !n.lambda_bodies.is_empty();
        if missed || n.declarator_missed {
            let targets: Vec<DeclId> = self
                .ast
                .decls
                .members_after(n.ctx, n.last)
                .filter(|d| !n.declarators.contains(d))
                .collect();
            for d in targets {
                if self.is_ns_decl_target(d) {
                    let _ = self.insert_extent_miss(self.ast.first(d));
                }
            }
        }
        if missed && n.me.observed {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
        self.maybe_clear_trait_holders();
        #[cfg(debug_assertions)]
        self.sync_read_audit();
    }

    /// The start of function `f`'s body: a body is not a declaration, so
    /// the namespace-scope declaration's extent is suspended for it unless
    /// `f`'s return type is a placeholder, which the body's deduction
    /// decides. (A `constexpr` body read by a constant evaluation is not a
    /// declaration either: a use naming `f` without evaluating a call, an
    /// overload candidate, does not read it.) Returns whether it was
    /// suspended ([`Self::act_on_finish_definition_body`]).
    pub fn act_on_start_definition_body(&mut self, f: DeclId) -> bool {
        let Some(i) = self.ns_decl_innermost() else { return false };
        if self.declared_with_placeholder_return(f) {
            return false;
        }
        self.drain_base_choice_reads();
        let e = self.key_scopes.extents.pop();
        self.key_scopes.ns_decls[i].suspended = e;
        #[cfg(debug_assertions)]
        self.sync_read_audit();
        true
    }

    /// The start of the body of a lambda whose call operator's return type
    /// is written: the body is not the closure's declaration, so it is
    /// held out of the innermost namespace-scope declaration's extent, as
    /// a function body is. Returns whether that extent had missed, for
    /// [`Self::ns_decl_release_lambda_body`]; `None` when no such extent is
    /// the innermost open one.
    pub(crate) fn ns_decl_hold_lambda_body(&self) -> Option<bool> {
        let i = self.ns_decl_innermost()?;
        debug_assert_eq!(self.key_scopes.extents.len(), self.key_scopes.ns_decls[i].depth as usize);
        self.key_scopes.extents.last().map(|e| e.missed)
    }

    /// The end of the lambda-expression `lambda` (`None` when its body
    /// failed) whose body [`Self::ns_decl_hold_lambda_body`] held, the
    /// extent having missed (`before`) at its start. A miss of the body
    /// alone is kept aside: the declarator whose whole initializer the
    /// lambda-expression is (a variable holding the closure) does not read
    /// it, since its type is the closure's and its value the closure
    /// object; any other declarator reads it (the body may be called in a
    /// constant evaluation inside the declaration, an immediately invoked
    /// lambda), and so does the declaration when the lambda is not in a
    /// declarator's initializer. The body's miss itself goes to the
    /// closure's call operator, static invoker and conversion function
    /// ([`Self::insert_held_body_callers`]), so a call that names one of
    /// them charges wherever the closure came from.
    pub(crate) fn ns_decl_release_lambda_body(&mut self, before: bool, lambda: Option<ExprId>) {
        let Some(i) = self.ns_decl_innermost() else { return };
        let in_init = self.key_scopes.ns_decls[i].at_init.is_some();
        let Some(lambda) = lambda.filter(|_| in_init && !before) else { return };
        let Some(e) = self.key_scopes.extents.last_mut() else { return };
        if e.missed {
            e.missed = false;
            self.key_scopes.ns_decls[i].lambda_bodies.push(lambda);
            self.insert_held_body_callers(lambda);
        }
    }

    /// A held lambda body (under a written return type) missed: puts the
    /// members that call it, the call operator, the static invoker and the
    /// conversion to a function pointer (and their templates, for a generic
    /// lambda), in `extent_miss`. A use naming one (a call, an overload
    /// candidate, the conversion) charges; the closure type alone does not
    /// (spec/ast.md §18.14.11).
    fn insert_held_body_callers(&mut self, lambda: ExprId) {
        let data = self.ast.exprs.lambda(lambda);
        let (closure, call_op) = (data.closure, data.call_op);
        let invoke = self.ast.symbols().intern("__invoke");
        let targets: Vec<DeclId> = self
            .ast
            .decls
            .members_after(closure, None)
            .filter(|&m| {
                let name = self.ast.decls.get(m).name();
                Some(m) == call_op
                    || call_op.is_some_and(|c| self.ast.described_template(c) == Some(m))
                    || name.kind() == kiln_ast::names::DeclNameKind::Conversion
                    || name.as_operator() == Some(kiln_ast::names::OverloadedOperator::Call)
                    || name.as_ident() == Some(invoke)
            })
            .chain(call_op)
            .collect();
        for t in targets {
            let _ = self.insert_extent_miss(self.ast.first(t));
        }
    }

    /// The lambda-expression that is variable `v`'s whole initializer,
    /// through parentheses, implicit conversions and the closure's own
    /// copy or move (not another class's constructor, which may call it).
    fn whole_lambda_initializer(&self, v: DeclId) -> Option<ExprId> {
        let mut e = self.ast.decls.var(v)?.init?;
        let mut closure = None;
        for _ in 0..16 {
            e = self.ignore_implicit(self.ignore_parens(e));
            let ty = self.ast.types.canonical(self.ast.exprs.get(e).ty()).ty();
            match self.ast.exprs.get(e).kind() {
                ExprKind::LambdaExpr => return closure.is_none_or(|c| c == ty).then_some(e),
                ExprKind::CXXConstructExpr if closure.is_none_or(|c| c == ty) => {
                    let mut args = self.ast.lists.iter::<ExprId>(self.ast.exprs.construct_args(e));
                    let (Some(a), None) = (args.next(), args.next()) else { return None };
                    closure = Some(ty);
                    e = a;
                }
                _ => return None,
            }
        }
        None
    }

    /// Resumes the extent [`Self::act_on_start_definition_body`]
    /// suspended.
    pub fn act_on_finish_definition_body(&mut self, suspended: bool) {
        if suspended
            && let Some(n) = self.key_scopes.ns_decls.last_mut()
            && let Some(e) = n.suspended.take()
        {
            debug_assert_eq!(self.key_scopes.extents.len() + 1, n.depth as usize);
            self.key_scopes.extents.push(e);
            #[cfg(debug_assertions)]
            self.sync_read_audit();
        }
    }

    /// Whether `d`, declared by a namespace-scope declaration, carries its
    /// extent's bit: a variable, function (an out-of-line member's
    /// definition included), typedef or alias, enumeration, function,
    /// variable or alias template, concept, or an explicit specialization;
    /// not a class (its own declaration extent accounts for it), a class
    /// template, an implicit declaration or an instantiation.
    fn is_ns_decl_target(&self, d: DeclId) -> bool {
        let n = self.ast.decls.get(d);
        if n.has(DeclFlags::IMPLICIT) {
            return false;
        }
        let k = n.kind();
        (k.is_function()
            || matches!(
                k,
                DeclKind::Var
                    | DeclKind::VarTemplateSpecialization
                    | DeclKind::Typedef
                    | DeclKind::TypeAlias
                    | DeclKind::Enum
                    | DeclKind::FunctionTemplate
                    | DeclKind::VarTemplate
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::Concept
            ))
            && self.ast.spec_info(d).is_none_or(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
    }

    /// Whether the extent bit of `d` (a first declaration) is set, or `d`
    /// is under its own open extent that has already missed.
    fn named_extent_missed(&self, d: DeclId) -> bool {
        match self.key_scopes.extents.iter().find(|e| e.entity == d) {
            Some(e) => e.missed,
            None => self.templ.extent_miss.contains(&d),
        }
    }

    /// A use names `d` (spec/ast.md §18.14.11, WP-5062): a variable,
    /// function, enumerator, typedef or alias, alias template, concept, or
    /// a specialization of a template, whose declaration's extent missed,
    /// charges the reader. A class is read through its completion (X3) and
    /// its walk instead.
    pub(crate) fn probe_named_extent(&mut self, d: DeclId) {
        if self.templ.extent_miss.is_empty() || !self.extent_events_recorded() {
            return;
        }
        let k = self.kind_of(d);
        if matches!(
            k,
            DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
                | DeclKind::ClassTemplate
                | DeclKind::Namespace
        ) {
            return;
        }
        let first = self.ast.first(d);
        let mut missed = self.named_extent_missed(first);
        if !missed && k == DeclKind::EnumConstant {
            missed = self.ast.decls.get(d).ctx().is_some_and(|e| {
                let e = self.ast.first(e);
                self.named_extent_missed(e)
            });
        }
        if !missed && let Some((_, i)) = self.ast.spec_info(d) {
            missed = i.kind != SpecKind::ExplicitSpecialization
                && self.named_extent_missed(self.ast.first(i.template));
        }
        // A structured binding reads its decomposition's declaration: the
        // binding's type and referent come from the decomposition
        // variable's initializer (and, tuple-like, the `tuple_element` and
        // `get` it names), whose bit carries the miss.
        if !missed
            && k == DeclKind::Binding
            && let Some(v) = self.ast.decls.binding_decomp(d)
        {
            missed = self.named_extent_missed(self.ast.first(v));
        }
        if missed {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
    }

    /// The template `tmpl`'s declaration extent missed (a non-dependent
    /// read of its pattern or head at namespace scope, spec/ast.md
    /// §18.14.11, WP-5062): the holder declaring a specialization of it
    /// (an entity extent) is charged.
    pub(crate) fn link_template_extent(&mut self, tmpl: DeclId) {
        if self.templ.extent_miss.is_empty() || !self.extent_events_recorded() {
            return;
        }
        if self.named_extent_missed(self.ast.first(tmpl)) {
            self.note_extent_miss(None, ExtentChargeEvent::ExtentSummary);
        }
    }

    /// A recording key scope `id` substitutes template `template`, whose
    /// declaration extent missed: the key reads the pattern's
    /// definition-time reads (spec/ast.md §18.14.11, WP-5062).
    fn charge_key_for_template_extent(&mut self, id: KeyScopeId, template: DeclId) {
        if self.templ.extent_miss.is_empty() || !self.named_extent_missed(self.ast.first(template))
        {
            return;
        }
        let Some(s) = self.key_scopes.scopes.get_mut(id.0 as usize) else { return };
        if s.mode != KeyMode::Record {
            return;
        }
        let newly = s.misses == 0
            && !s.events.iter().any(|ev| matches!(ev, ScopeEvent::ConstexprLookup(_)));
        s.misses = s.misses.max(1);
        if newly
            && !s.shadow_failed
            && !s.shadow_dependent
            && self.key_scopes.shadow_alias_replays == 0
            && self.key_scopes.image_builds == 0
        {
            self.ast.written_refs.note_extent_charge(ExtentChargeEvent::ExtentSummary);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Sema;
    use crate::templ::stack::FrameKind;
    use crate::written_keys::KeyMode;
    use kiln_ast::written_refs::{
        REF_DEPENDENT, RefLookup, RefQualifier, RefRole, ScopeRef, SpecMiss, SpecMissFrame,
        SubstKind, SubstRef, WrittenRef, WrittenRefId,
    };
    use kiln_ast::{ArgListId, DeclId, RawId};
    use kiln_source::{Loc, Span};

    fn with_sema(f: impl FnOnce(&mut Sema<'_, '_>)) {
        with_diagnostics(|s, _| f(s));
    }

    fn with_diagnostics(f: impl FnOnce(&mut Sema<'_, '_>, &kiln_diag::MemorySink)) {
        use kiln_ast::Ast;
        use kiln_ast::types::TypeContext;
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::symbol::Interner;
        use std::sync::Arc;

        use crate::target::{Arch, Target};
        let sm = kiln_source::SourceManager::new();
        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
        let mut sema = Sema::for_target(ast, &diags, target);
        sema.ast.written_refs.set_on(true);
        sema.ast.written_refs.set_keys_on(true);
        f(&mut sema, &sink);
    }

    /// WP-5058 r3: in a variable's initialization only the pure list reads
    /// complete; the operand readers are explicit and every other trait
    /// (`__is_complete_type`, one added later) charges.
    #[test]
    fn var_init_trait_read_defaults_to_charge() {
        use super::{
            VarInitTraitRead, is_pure_type_trait, trait_reads_extents, var_init_trait_read,
        };
        use kiln_ast::expr::TypeTrait as T;
        for &t in T::all() {
            let want = if is_pure_type_trait(t) {
                VarInitTraitRead::Pure
            } else if trait_reads_extents(t)
                || matches!(
                    t,
                    T::IsPointerInterconvertibleBaseOf
                        | T::IsLayoutCompatible
                        | T::IsStructural
                        | T::StructuredBindingSize
                )
            {
                VarInitTraitRead::Operands
            } else {
                VarInitTraitRead::Charge
            };
            assert_eq!(var_init_trait_read(t), want, "{t:?}");
        }
        assert_eq!(var_init_trait_read(T::IsClass), VarInitTraitRead::Pure);
        assert_eq!(var_init_trait_read(T::IsCompleteType), VarInitTraitRead::Charge);
    }

    /// WP-4509: semantic completion without a key, or with an invalid root,
    /// must trigger the independent Satisfaction verification diagnostics.
    #[test]
    fn verifies_missing_satisfaction_keys_and_atomic_roots() {
        use kiln_ast::written_refs::{RootSlot, SubstAccountCommit, SubstDelegation, SubstOutcome};
        use kiln_diag::DiagId;

        with_diagnostics(|s, sink| {
            let unit = s.ast.tu;
            let args = ArgListId::EMPTY;
            let kind = SubstKind::Satisfaction;
            s.set_verify_written_substitutions(true);
            s.note_completed_written_substitution(Some(SubstDelegation {
                kind,
                template: unit,
                args,
                extra: 0,
            }));
            s.report_written_ref_faults();
            let diagnostics = sink.take();
            assert_eq!(diagnostics.len(), 1);
            assert_eq!(diagnostics[0].id, Some(DiagId::drv_verify_written_refs));
            assert!(diagnostics[0].message.contains("has no Satisfaction key"));

            let key = s.ast.written_refs.commit_subst_with_account(
                kind,
                SubstOutcome::Substituted,
                unit,
                args,
                0,
                &[],
                &[RootSlot::ty(kiln_ast::QualType::BOOL)],
                SubstAccountCommit::default(),
            );
            assert!(key.is_some());
            s.report_written_ref_faults();
            let diagnostics = sink.take();
            // WP-4981: a Satisfaction key committed with no selection place
            // and no `PLACE_INCOMPLETE` reason is reported as well.
            assert_eq!(diagnostics.len(), 2);
            assert!(diagnostics.iter().all(|d| d.id == Some(DiagId::drv_verify_written_refs)));
            assert!(
                diagnostics.iter().any(|d| d.message.contains("lacks atomic constraint roots"))
            );
            assert!(
                diagnostics.iter().any(|d| d.message.contains("has no linked selection place"))
            );
        });
    }

    /// WP-4812: error-recovered substitutions do not register missing keys,
    /// while clean `DefaultArg`, `NttpType`, and `Alias` completions still
    /// trigger `drv_verify_written_refs` when their key is absent (even when
    /// an unrelated diagnostic error was emitted earlier in the TU).
    #[test]
    fn verifies_missing_default_arg_nttp_and_alias_keys_on_clean_completions() {
        use kiln_ast::written_refs::SubstDelegation;
        use kiln_diag::DiagId;

        with_diagnostics(|s, sink| {
            let unit = s.ast.tu;
            let args = ArgListId::EMPTY;
            s.set_verify_written_substitutions(true);

            // Emit an unrelated error first: clean completions must still be checked.
            s.diag(DiagId::sema_undeclared_use, Loc::INVALID).arg("x").emit(s.diags);
            let _ = sink.take();
            assert_eq!(s.diags.error_count(), 1);

            for (kind, extra, expected_msg) in [
                (SubstKind::DefaultArg, unit.raw(), "has no DefaultArg key"),
                (SubstKind::NttpType, unit.raw(), "has no NttpType key"),
                (SubstKind::Alias, 0, "has no Alias key"),
            ] {
                let d = SubstDelegation { kind, template: unit, args, extra };
                s.note_completed_written_substitution(Some(d));
                s.report_written_ref_faults();
                let diagnostics = sink.take();
                assert_eq!(
                    diagnostics.len(),
                    1,
                    "expected missing-key fault for {kind:?}, got {diagnostics:?}"
                );
                assert_eq!(diagnostics[0].id, Some(DiagId::drv_verify_written_refs));
                assert!(
                    diagnostics[0].message.contains(expected_msg),
                    "unexpected message for {kind:?}: {}",
                    diagnostics[0].message
                );
                // Clear between iterations so each kind is checked independently.
                s.key_scopes.completed_substitutions.as_mut().unwrap().clear();
            }

            // `errored_substitutions` tracks only the errored identity.
            let errored =
                SubstDelegation { kind: SubstKind::Alias, template: unit, args, extra: 0 };
            assert!(!s.is_errored_written_substitution(Some(errored)));
            s.note_errored_written_substitution(Some(errored));
            assert!(s.is_errored_written_substitution(Some(errored)));
            let other = SubstDelegation {
                kind: SubstKind::DefaultArg,
                template: unit,
                args,
                extra: unit.raw(),
            };
            assert!(!s.is_errored_written_substitution(Some(other)));
        });
    }

    /// WP-4979: a failed deduction or partial match that reached written
    /// names but committed no key must be charged to a recording enclosing
    /// key. With no caller (the old behaviour for a failure inside a qualified
    /// dependent template-id) the verifier fails; a recording caller is
    /// charged one miss instead and the verifier stays quiet.
    #[test]
    fn verifies_dropped_attempts_are_charged() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_diag::DiagId;

        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("d.cpp", "f(1);".to_owned()).unwrap();
            let loc = s.diags.sm().loc(f, 0);
            let loc2 = s.diags.sm().loc(f, 2);
            let ft = dummy_fn_template(s, 1);
            s.set_verify_written_substitutions(true);

            // Neither committed nor charged: both kinds fault.
            s.note_dropped_attempt(SubstKind::Deduction, ft, None, loc);
            s.note_dropped_attempt(SubstKind::PartialMatch, ft, None, loc2);
            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 2, "expected two dropped-attempt faults: {diags:?}");
            assert!(diags.iter().all(|d| d.id == Some(DiagId::drv_verify_written_refs)));
            assert!(diags[0].message.contains("failed deduction attempt"), "{diags:?}");
            assert!(diags[1].message.contains("failed partial specialization match"));
            assert!(diags.iter().all(|d| d.message.contains("charged no enclosing key")));

            // A recording enclosing key is charged exactly one miss per mark.
            s.key_scopes.dropped_attempts = Some(Vec::new());
            let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            assert!(s.push_inst_frame(FrameKind::PartialSpecDeduction, ft, ft, Loc::INVALID));
            let outer = s.key_scope_open(SubstKind::PartialMatch, ft, args, 0, Some(args)).unwrap();
            let mark = s.key_scope_mark();
            assert!(mark.is_some());
            s.note_dropped_attempt(SubstKind::Deduction, ft, mark, loc);
            s.note_dropped_attempt(SubstKind::Deduction, ft, mark, loc);
            assert_eq!(s.key_scopes.scopes[outer.0 as usize].misses, 1);
            let _ = s.key_scope_close(outer, false);
            s.pop_inst_frame();
            s.report_written_ref_faults();
            assert!(sink.take().is_empty(), "a charged caller accounts the attempt");

            // A stale mark (its scope closed) charges nothing, so it faults.
            assert!(s.key_scopes.scopes.get(outer.0 as usize).is_none());
            s.note_dropped_attempt(SubstKind::Deduction, ft, mark, s.diags.sm().loc(f, 4));
            assert_eq!(s.key_scopes.dropped_attempts.as_ref().map(Vec::len), Some(1));
            s.report_written_ref_faults();
            assert_eq!(sink.take().len(), 1, "a stale caller mark must not hide a drop");
        });

        // Outside verifier mode nothing is collected.
        with_diagnostics(|s, sink| {
            let ft = dummy_fn_template(s, 1);
            s.note_dropped_attempt(SubstKind::Deduction, ft, None, Loc::INVALID);
            assert!(s.key_scopes.dropped_attempts.is_none());
            s.report_written_ref_faults();
            assert!(sink.take().is_empty());
        });
    }

    fn entry(sema: &mut Sema<'_, '_>) -> WrittenRefId {
        sema.ast
            .written_refs
            .push(WrittenRef {
                range: Span::new(Loc::from_raw(5), Loc::from_raw(6)),
                entity: None,
                found: None,
                enclosing: None,
                qualifier: RefQualifier::NONE,
                role: RefRole::Expr,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .expect("on")
    }

    fn row(w: WrittenRefId, d: DeclId) -> SubstRef {
        SubstRef {
            entry: w,
            entity: Some(d),
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::Unqualified,
        }
    }

    #[test]
    fn a_concrete_resolution_without_a_written_owner_marks_the_unit() {
        for keys in [false, true] {
            with_sema(|s| {
                s.ast.written_refs.set_keys_on(keys);
                let tu = s.ast.tu;
                let at = Loc::from_raw(5);
                let poi = Loc::from_raw(9);
                assert!(s.push_inst_frame(FrameKind::DefaultArgChecking, tu, tu, poi));
                s.note_written_spec_miss(at, false);
                assert!(s.ast.written_refs.spec_misses().is_empty());
                s.note_written_spec_miss(at, true);
                s.note_written_spec_miss(Loc::INVALID, true);
                s.pop_inst_frame();
                assert_eq!(
                    s.ast.written_refs.spec_misses(),
                    &[
                        SpecMiss { spec: tu, at, frame: SpecMissFrame::KeylessFrame },
                        SpecMiss { spec: tu, at: poi, frame: SpecMissFrame::KeylessFrame },
                    ]
                );
            });
        }
    }

    fn sref(sema: &Sema<'_, '_>, i: u32) -> ScopeRef {
        ScopeRef { index: i, serial: sema.key_scopes.scopes[i as usize].serial, flags: 0 }
    }

    /// spec/ast.md §18.14.3: a completed close commits the buffer (rows
    /// kept once), a scope with no rows commits a key without rows, and a
    /// default argument's key is told apart by its parameter.
    #[test]
    fn a_completed_close_commits() {
        with_sema(|s| {
            let t = s.ast.tu;
            let w = entry(s);
            let args = s.ast.types.arg_list(&[]);
            let id = s.key_scope_open(SubstKind::Alias, t, args, 0, None).expect("on");
            let r = sref(s, id.0);
            assert_eq!(s.key_scope_push(r, row(w, t)), Some(0));
            assert_eq!(s.key_scope_push(r, row(w, t)), Some(0), "kept once");
            let k = s.key_scope_close(id, true).expect("committed");
            assert_eq!(s.ast.written_refs.subst_rows(k), &[row(w, t)]);
            // No rows: a key all the same.
            let id = s.key_scope_open(SubstKind::Satisfaction, t, args, 0, None).unwrap();
            let k = s.key_scope_close(id, true).expect("a key without rows");
            assert!(s.ast.written_refs.subst_rows(k).is_empty());
            // The same template and arguments, a default argument: its own key.
            let id = s.key_scope_open(SubstKind::DefaultArg, t, args, t.index(), None).unwrap();
            let k = s.key_scope_close(id, true).expect("a default argument's key");
            assert_eq!(s.ast.written_refs.subst_key(k).parameter(), Some(t));
            assert!(s.key_scopes.at_rest());
        });
    }

    /// §18.14.3: nothing is committed on failure, on poison, or when an
    /// error was diagnosed inside the scope; the buffer goes back to the
    /// pool.
    #[test]
    fn a_failed_close_drops_the_rows() {
        with_sema(|s| {
            let t = s.ast.tu;
            let w = entry(s);
            let args = s.ast.types.arg_list(&[]);
            let id = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            let _ = s.key_scope_push(sref(s, id.0), row(w, t));
            assert_eq!(s.key_scope_close(id, false), None, "failed");
            let id = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            s.key_scope_poison(sref(s, id.0));
            assert_eq!(s.key_scope_close(id, true), None, "poisoned");
            let id = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            let before = s.diags.error_count();
            s.error(kiln_diag::DiagId::sema_cleanup_arg_not_function, Loc::INVALID);
            assert!(s.diags.error_count() > before);
            assert_eq!(s.key_scope_close(id, true), None, "an error diagnosed inside");
            assert_eq!(s.ast.written_refs.subst_key_len(), 0);
            assert_eq!(s.key_scopes.pool.len(), 1);
        });
    }

    /// §18.14.3: a committed identity and one open further out open
    /// `Skip` and record nothing; suspended scopes record nothing; a
    /// stale scope reference is ignored.
    #[test]
    fn skip_and_suspend_record_nothing() {
        with_sema(|s| {
            let t = s.ast.tu;
            let w = entry(s);
            let args = s.ast.types.arg_list(&[]);
            let outer = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            let inner = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            assert_eq!(s.key_scopes.scopes[inner.0 as usize].mode, KeyMode::Skip, "re-entrant");
            assert_eq!(s.key_scope_push(sref(s, inner.0), row(w, t)), None);
            assert_eq!(s.key_scope_close(inner, true), None);
            s.key_scope_suspend();
            assert_eq!(s.key_scope_push(sref(s, outer.0), row(w, t)), None, "suspended");
            s.key_scope_resume();
            let stale = sref(s, outer.0);
            let k = s.key_scope_close(outer, true).expect("committed");
            assert!(s.ast.written_refs.subst_rows(k).is_empty());
            let again = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            assert_eq!(s.key_scopes.scopes[again.0 as usize].mode, KeyMode::Skip, "committed");
            assert_eq!(s.key_scope_push(stale, row(w, t)), None, "a closed scope's reference");
            assert_eq!(s.key_scope_close(again, true), None);
        });
    }

    /// §18.14.3: a suspension is a depth: it silences the scopes open
    /// when it starts, not one opened meanwhile, which records and commits
    /// its rows while a push to the outer scope records nothing; nested
    /// suspensions silence the deepest depth until the last resume.
    #[test]
    fn suspension_is_a_depth() {
        with_sema(|s| {
            let t = s.ast.tu;
            let w = entry(s);
            let args = s.ast.types.arg_list(&[]);
            let outer = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            s.key_scope_suspend();
            assert!(!s.key_scope_records(outer));
            let inner = s.key_scope_open(SubstKind::PartialMatch, t, args, 0, Some(args)).unwrap();
            assert!(s.key_scope_records(inner));
            assert_eq!(s.key_scope_push(sref(s, inner.0), row(w, t)), Some(0));
            assert_eq!(s.key_scope_push(sref(s, outer.0), row(w, t)), None, "silenced");
            // A suspension inside the inner scope silences both; its
            // resume gives the inner scope back, not the outer.
            s.key_scope_suspend();
            assert!(!s.key_scope_records(inner));
            s.key_scope_resume();
            assert!(s.key_scope_records(inner) && !s.key_scope_records(outer));
            let k = s.key_scope_close(inner, true).expect("the inner scope commits");
            assert_eq!(s.ast.written_refs.subst_rows(k), &[row(w, t)]);
            assert!(!s.key_scopes.at_rest(), "still suspended");
            s.key_scope_resume();
            assert_eq!(s.key_scope_push(sref(s, outer.0), row(w, t)), Some(0), "resumed");
            let k = s.key_scope_close(outer, true).expect("committed");
            assert_eq!(s.ast.written_refs.subst_rows(k), &[row(w, t)]);
            assert!(s.key_scopes.at_rest());
        });
    }

    /// §18.14.3: a successful concrete substitution can poison its
    /// recording scope. The ordinary row still needs its coverage mark.
    #[test]
    fn completed_poisoned_key_marks_its_ordinary_twin() {
        use kiln_ast::written_refs::{SpecRef, SpecUnkeyedKind};

        with_sema(|s| {
            let t = s.ast.tu;
            let w = entry(s);
            let id = s
                .key_scope_open(SubstKind::DefaultArg, t, ArgListId::EMPTY, t.raw(), None)
                .unwrap();
            let scope = sref(s, id.0);
            let ordinary = s.ast.written_refs.push_spec(SpecRef {
                entry: w,
                spec: t,
                entity: Some(t),
                found: None,
                adl: None,
                routes: None,
                udir: None,
                naming_class: None,
                flags: 0,
                how: RefLookup::Unqualified,
                unkeyed: 0,
            });
            s.key_scope_push(scope, row(w, t)).unwrap();
            s.key_scopes.scopes[id.0 as usize]
                .events
                .push(super::ScopeEvent::Twin(ordinary, SpecUnkeyedKind::DefaultArg));
            assert!(!s.ast.written_refs.spec(ordinary).was_unkeyed(SpecUnkeyedKind::DefaultArg));
            s.key_scope_poison(scope);
            assert_eq!(s.key_scope_close(id, true), None);
            assert!(s.ast.written_refs.spec(ordinary).was_unkeyed(SpecUnkeyedKind::DefaultArg));
        });
    }

    #[test]
    fn a_failed_or_poisoned_dependent_child_keeps_its_parent_edge() {
        use kiln_ast::types::TemplateArg;

        for complete in [false, true] {
            with_sema(|s| {
                let t = s.ast.tu;
                let parameter = s.ast.types.canon_template_type_parm(0, 0, false);
                let args =
                    s.ast.types.arg_list(&[TemplateArg::ty(kiln_ast::QualType::unqual(parameter))]);
                let w = entry(s).index() as u32;
                s.ast.written_refs.set_subst_region(
                    t,
                    &[
                        kiln_ast::written_refs::RegionSpan {
                            lo: 0,
                            hi: 0,
                            part: kiln_ast::written_refs::RegionPart::AliasType,
                            index: 0,
                        },
                        kiln_ast::written_refs::RegionSpan {
                            lo: w,
                            hi: w + 1,
                            part: kiln_ast::written_refs::RegionPart::DefaultArg,
                            index: 0,
                        },
                    ],
                );
                let parent =
                    s.key_scope_open(SubstKind::Alias, t, ArgListId::EMPTY, 0, None).unwrap();
                let child =
                    s.key_scope_open(SubstKind::DefaultArg, t, args, t.raw(), None).unwrap();
                s.key_scope_defer_parent(child, Some(parent));
                if complete {
                    s.key_scope_poison(sref(s, child.0));
                }
                assert_eq!(s.key_scope_close(child, complete), None);
                let key = s.key_scope_close(parent, true).unwrap();
                let refs = &s.ast.written_refs;
                let [edge] = refs.subst_delegations(key) else {
                    panic!("missing dependent child edge")
                };
                assert_eq!(edge.args, args);
                assert!(refs.subst_delegation_key(*edge).is_none());
                assert_eq!(refs.subst_key(key).unaccounted(), Some(1));
            });
        }
    }

    #[test]
    fn verified_dependent_alias_rechecks_and_marks_a_new_binding() {
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{RegionPart, RegionSpan, SpecRef, SpecUnkeyedKind};

        with_sema(|s| {
            s.set_verify_written_substitutions(true);
            let t = s.ast.tu;
            let w = entry(s);
            let lo = w.index() as u32;
            s.ast.written_refs.set_subst_region(
                t,
                &[RegionSpan { lo, hi: lo + 1, part: RegionPart::AliasType, index: 0 }],
            );
            let parameter = s.ast.types.canon_template_type_parm(0, 0, false);
            let args =
                s.ast.types.arg_list(&[TemplateArg::ty(kiln_ast::QualType::unqual(parameter))]);
            let first = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            s.key_scope_push(sref(s, first.0), row(w, t)).unwrap();
            let key = s.key_scope_close(first, true).expect("first substitution commits");
            assert_eq!(s.ast.written_refs.subst_key(key).unaccounted(), Some(0));

            let repeat = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            assert!(s.key_scope_records(repeat));
            let binding = SubstRef { found: Some(t), ..row(w, t) };
            s.key_scope_push(sref(s, repeat.0), binding).unwrap();
            let ordinary = s.ast.written_refs.push_spec(SpecRef {
                entry: w,
                spec: t,
                entity: binding.entity,
                found: binding.found,
                adl: binding.adl,
                routes: binding.routes,
                udir: binding.udir,
                naming_class: binding.naming_class,
                flags: binding.flags,
                how: binding.how,
                unkeyed: 0,
            });
            s.key_scopes.scopes[repeat.0 as usize]
                .events
                .push(super::ScopeEvent::Twin(ordinary, SpecUnkeyedKind::Alias));
            assert_eq!(s.key_scope_close(repeat, true), None);
            assert!(s.ast.written_refs.spec(ordinary).was_unkeyed(SpecUnkeyedKind::Alias));
            assert_eq!(s.ast.written_refs.subst_rows(key), &[row(w, t)]);
        });
    }

    #[test]
    fn all_unkeyed_kinds_stay_within_spec_unkeyed_mask_on_close_and_repeat() {
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            RegionPart, RegionSpan, SPEC_UNKEYED_MASK, SpecRef, SpecUnkeyedKind,
        };

        // 1. Poisoned/non-committed scope close marks every SpecUnkeyedKind
        //    within SPEC_UNKEYED_MASK and unions all kinds to SPEC_UNKEYED_MASK.
        with_sema(|s| {
            let t = s.ast.tu;
            let w = entry(s);
            let id = s
                .key_scope_open(SubstKind::DefaultArg, t, ArgListId::EMPTY, t.raw(), None)
                .unwrap();
            let scope = sref(s, id.0);
            let ordinary = s.ast.written_refs.push_spec(SpecRef {
                entry: w,
                spec: t,
                entity: Some(t),
                found: None,
                adl: None,
                routes: None,
                udir: None,
                naming_class: None,
                flags: 0,
                how: RefLookup::Unqualified,
                unkeyed: 0,
            });
            s.key_scope_push(scope, row(w, t)).unwrap();
            for kind in SpecUnkeyedKind::ALL {
                s.key_scopes.scopes[id.0 as usize]
                    .events
                    .push(super::ScopeEvent::Twin(ordinary, kind));
            }
            s.key_scope_poison(scope);
            assert_eq!(s.key_scope_close(id, true), None);
            let spec = s.ast.written_refs.spec(ordinary);
            assert_eq!(spec.unkeyed & !SPEC_UNKEYED_MASK, 0);
            assert_eq!(spec.unkeyed, SPEC_UNKEYED_MASK);
            for kind in SpecUnkeyedKind::ALL {
                assert!(spec.was_unkeyed(kind));
            }
        });

        // 2. Repeated-run uncovered-twin marking stays within SPEC_UNKEYED_MASK
        //    for every SpecUnkeyedKind.
        with_sema(|s| {
            s.set_verify_written_substitutions(true);
            let t = s.ast.tu;
            let w = entry(s);
            let lo = w.index() as u32;
            s.ast.written_refs.set_subst_region(
                t,
                &[RegionSpan { lo, hi: lo + 1, part: RegionPart::AliasType, index: 0 }],
            );
            let parameter = s.ast.types.canon_template_type_parm(0, 0, false);
            let args =
                s.ast.types.arg_list(&[TemplateArg::ty(kiln_ast::QualType::unqual(parameter))]);
            let first = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            s.key_scope_push(sref(s, first.0), row(w, t)).unwrap();
            let _ = s.key_scope_close(first, true).expect("first substitution commits");

            let repeat = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            let binding = SubstRef { found: Some(t), ..row(w, t) };
            s.key_scope_push(sref(s, repeat.0), binding).unwrap();
            let ordinary = s.ast.written_refs.push_spec(SpecRef {
                entry: w,
                spec: t,
                entity: binding.entity,
                found: binding.found,
                adl: binding.adl,
                routes: binding.routes,
                udir: binding.udir,
                naming_class: binding.naming_class,
                flags: binding.flags,
                how: binding.how,
                unkeyed: 0,
            });
            for kind in SpecUnkeyedKind::ALL {
                s.key_scopes.scopes[repeat.0 as usize]
                    .events
                    .push(super::ScopeEvent::Twin(ordinary, kind));
            }
            assert_eq!(s.key_scope_close(repeat, true), None);
            let spec = s.ast.written_refs.spec(ordinary);
            assert_eq!(spec.unkeyed & !SPEC_UNKEYED_MASK, 0);
            assert_eq!(spec.unkeyed, SPEC_UNKEYED_MASK);
            for kind in SpecUnkeyedKind::ALL {
                assert!(spec.was_unkeyed(kind));
            }
        });
    }

    /// §18.14.10: the root the opening site sets is committed with the
    /// key; a scope that does not record takes none; a recording run that
    /// commits nothing is counted, a skipped one is not.
    #[test]
    fn a_root_is_committed_with_its_key() {
        use kiln_ast::written_refs::RootSlot;
        with_sema(|s| {
            let t = s.ast.tu;
            let args = s.ast.types.arg_list(&[]);
            let pm = SubstKind::PartialMatch;
            let root = [RootSlot::args(args), RootSlot::args(args)];
            let id = s.key_scope_open(pm, t, args, 0, Some(args)).unwrap();
            s.key_scope_set_root(id, &[RootSlot::args(args)]);
            s.key_scope_set_root(id, &root);
            let k = s.key_scope_close(id, true).expect("committed");
            assert_eq!(s.ast.written_refs.subst_root(k), &root);
            assert_eq!(s.ast.written_refs.subst_key(k).deduced(), Some(args));
            // The same identity again: skipped, no root, not counted.
            let id = s.key_scope_open(pm, t, args, 0, Some(args)).unwrap();
            assert!(!s.key_scope_records(id));
            s.key_scope_set_root(id, &root);
            assert!(s.key_scopes.scopes[id.0 as usize].root.is_empty());
            assert_eq!(s.key_scope_close(id, true), None);
            assert_eq!(s.ast.written_refs.subst_not_completed(pm), 0);
            // A run that did not complete: counted, its root dropped.
            let id = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            s.key_scope_set_root(id, &root);
            assert_eq!(s.key_scope_close(id, false), None);
            assert_eq!(s.ast.written_refs.subst_not_completed(SubstKind::Alias), 1);
            assert!(!s.key_scopes.root_pool.is_empty());
            assert!(s.key_scopes.root_pool.iter().all(Vec::is_empty));
        });
    }

    /// §18.14.3: the owning frame routes rows to its scope; a real
    /// instantiation frame inside it does not; closing unlinks the frame.
    /// Keys off, nothing opens.
    #[test]
    fn the_innermost_frame_decides() {
        with_sema(|s| {
            let t = s.ast.tu;
            let args = s.ast.types.arg_list(&[]);
            assert!(s.push_inst_frame(FrameKind::AliasTemplate, t, t, Loc::INVALID));
            let id = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            assert_eq!(s.written_key_scope(), Some(id));
            assert!(s.push_inst_frame(FrameKind::LambdaSubstitution, t, t, Loc::INVALID));
            assert_eq!(s.written_key_scope(), Some(id), "transparent");
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, t, t, Loc::INVALID));
            assert_eq!(s.written_key_scope(), None, "a real instantiation");
            s.pop_inst_frame();
            s.pop_inst_frame();
            let _ = s.key_scope_close(id, true);
            assert_eq!(s.inst.stack.frames.last().map(|f| f.key_scope), Some(0));
            assert_eq!(s.written_key_scope(), None);
            s.pop_inst_frame();
            s.ast.written_refs.set_keys_on(false);
            assert!(s.key_scope_open(SubstKind::Alias, t, args, 0, None).is_none());
            let _ = ArgListId::new(1);
        });
    }

    /// WP-4254 (§18.14.2): a lookup failure inside `RequirementInstantiation`
    /// records an `(unresolved)` keyed row instead of poisoning the enclosing
    /// scope. An alias failure outside a requirement still poisons.
    #[test]
    fn requirement_failure_records_unresolved_instead_of_poisoning() {
        with_sema(|s| {
            let t = s.ast.tu;
            let w1 = entry(s);
            let w2 = entry(s);
            let args = s.ast.types.arg_list(&[]);
            assert!(s.push_inst_frame(FrameKind::DeducedArgSubstitution, t, t, Loc::INVALID));
            let id = s.key_scope_open(SubstKind::PartialMatch, t, args, 0, Some(args)).unwrap();
            let k = sref(s, id.0);
            assert!(!s.in_requirement_for_scope(k));
            assert!(s.push_inst_frame(FrameKind::RequirementInstantiation, t, t, Loc::INVALID));
            assert!(s.in_requirement_for_scope(k));
            s.key_scope_unresolved_or_poison(w1, k);
            s.pop_inst_frame();
            let committed = s.key_scope_close(id, true).expect("requirement failure commits");
            let rows = s.ast.written_refs.subst_rows(committed);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].entry, w1);
            assert_eq!(rows[0].entity, None);
            assert_eq!(rows[0].flags, super::REF_UNRESOLVED);
            let id2 = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            let k2 = sref(s, id2.0);
            s.key_scope_unresolved_or_poison(w2, k2);
            assert_eq!(s.key_scope_close(id2, true), None, "outside requirement poisons");
            s.pop_inst_frame();
        });
    }

    #[test]
    fn a_later_success_marks_a_failed_partial_as_diverged() {
        use kiln_ast::written_refs::{FailReason, RegionPart, RegionSpan, SubstOutcome};

        with_sema(|s| {
            let t = s.ast.tu;
            let w = entry(s);
            let args = s.ast.types.arg_list(&[]);
            s.ast.written_refs.set_subst_region(
                t,
                &[RegionSpan { lo: 0, hi: 1, part: RegionPart::Args, index: 0 }],
            );
            let id = s.key_scope_open(SubstKind::PartialMatch, t, args, 0, Some(args)).unwrap();
            s.key_scope_unresolved_or_poison(w, sref(s, id.0));
            let failed = s
                .close_partial_match_key(id, Some((FailReason::MISMATCH, &[w])), true)
                .expect("failed partial commits its negative lookup");
            assert_eq!(s.ast.written_refs.subst_key(failed).unaccounted(), Some(0));
            let id = s.key_scope_open(SubstKind::PartialMatch, t, args, 0, Some(args)).unwrap();
            assert!(s.close_partial_match_key(id, None, true).is_none());
            let refs = &s.ast.written_refs;
            assert!(refs.subst_diverged(failed));
            assert_eq!(refs.subst_key(failed).outcome, SubstOutcome::Failed);
            assert_eq!(refs.subst_key(failed).unaccounted(), Some(1));
        });
    }

    /// WP-4245: close accounting covers bound / outer / `EmptySweep` vs
    /// `Trial` suspension, non-owner frame mark ignored, and probe truncation.
    #[test]
    fn close_account_empty_sweep_and_probe_truncation() {
        use kiln_ast::written_refs::{OuterBoundEntry, RegionPart, RegionSpan};
        with_sema(|s| {
            let t = s.ast.tu;
            let [e0, e1, e2, e3] = [entry(s), entry(s), entry(s), entry(s)];
            let a0 = s.ast.types.arg_list(&[]);
            let a1 = s.ast.types.arg_list(&[kiln_ast::types::TemplateArg::ty(
                kiln_ast::QualType::unqual(kiln_ast::TypeId::INT),
            )]);

            // Register a 4-entry PartialMatch region on `t` with outer-bound `e1`.
            s.ast.written_refs.set_subst_region(
                t,
                &[RegionSpan { lo: 0, hi: 4, part: RegionPart::Args, index: 0 }],
            );
            s.ast.written_refs.set_outer_bound(t, &[OuterBoundEntry { entry: e1, spec: t }]);

            // Case 1: e0 bound, e1 outer, e2 EmptySweep not-reached, e3 silent -> unaccounted=1.
            // Also test that a Trial suspension and a non-owner frame do NOT mark e3.
            assert!(s.push_inst_frame(FrameKind::PartialSpecDeduction, t, t, Loc::INVALID));
            let id = s.key_scope_open(SubstKind::PartialMatch, t, a0, 0, Some(a0)).unwrap();
            let k0 = s.written_row_keys(e0, None).key.unwrap();
            let _ = s.key_scope_push(k0, row(e0, t));
            // EmptySweep marks e2.
            s.key_scope_suspend_empty_sweep();
            assert!(s.written_row_keys(e2, None).key.is_none());
            // Outer Trial + inner EmptySweep must NOT mark e3!
            s.key_scope_suspend();
            s.key_scope_suspend_empty_sweep();
            assert!(s.written_row_keys(e3, None).key.is_none());
            s.key_scope_resume();
            s.key_scope_resume();
            // Non-owner frame (ClassInstantiation) inside EmptySweep must NOT mark e3!
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, t, t, Loc::INVALID));
            assert!(s.written_row_keys(e3, None).key.is_none());
            s.pop_inst_frame();
            s.key_scope_resume();
            let k = s.key_scope_close(id, true).unwrap();
            s.pop_inst_frame();
            assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(1), "e3 silent");
            assert_eq!(s.ast.written_refs.subst_not_reached(k), &[e2]);

            // Case 2: Probe truncation drops probe rows, reaches, delegations, misses.
            assert!(s.push_inst_frame(FrameKind::PartialSpecDeduction, t, t, Loc::INVALID));
            let id = s.key_scope_open(SubstKind::PartialMatch, t, a1, 0, Some(a1)).unwrap();
            let mark = s.key_scope_mark();
            let k0 = s.written_row_keys(e0, None).key.unwrap();
            let _ = s.key_scope_push(k0, row(e0, t));
            assert_eq!(s.note_key_scope_miss(), Some(SubstKind::PartialMatch));
            s.key_scope_delegate(SubstKind::Alias, t, a0, 0);
            s.key_scope_truncate(mark);
            // After truncation, sweep_empty marks e0, e2, e3; e1 is outer -> unaccounted=0, rows=0!
            s.key_scope_suspend_empty_sweep();
            let _ = s.written_row_keys(e0, None);
            let _ = s.written_row_keys(e2, None);
            let _ = s.written_row_keys(e3, None);
            s.key_scope_resume();
            let k = s.key_scope_close(id, true).unwrap();
            s.pop_inst_frame();
            assert!(s.ast.written_refs.subst_rows(k).is_empty(), "probe row truncated");
            assert!(s.ast.written_refs.subst_delegations(k).is_empty(), "probe deleg truncated");
            assert_eq!(s.ast.written_refs.subst_misses(k), 0, "probe miss truncated");
            assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(0));
        });
    }

    /// WP-4245: D8 multi-reach silent second element (both direct reaches and
    /// pack-element check) plus D1a persisted delegations and key-scoped misses.
    #[test]
    fn close_account_d8_multi_reach_and_delegations() {
        use kiln_ast::written_refs::{OuterBoundEntry, RegionPart, RegionSpan, SubstDelegation};
        with_sema(|s| {
            let t = s.ast.tu;
            let [e0, e1, e2, e3] = [entry(s), entry(s), entry(s), entry(s)];
            let a0 = s.ast.types.arg_list(&[]);
            let a1 = s.ast.types.arg_list(&[kiln_ast::types::TemplateArg::ty(
                kiln_ast::QualType::unqual(kiln_ast::TypeId::INT),
            )]);
            let a2 = s.ast.types.arg_list(&[kiln_ast::types::TemplateArg::ty(
                kiln_ast::QualType::unqual(kiln_ast::TypeId::CHAR),
            )]);
            let a3 = s.ast.types.arg_list(&[kiln_ast::types::TemplateArg::ty(
                kiln_ast::QualType::unqual(kiln_ast::TypeId::BOOL),
            )]);

            s.ast.written_refs.set_subst_region(
                t,
                &[
                    RegionSpan { lo: 0, hi: 4, part: RegionPart::Args, index: 0 },
                    RegionSpan { lo: 0, hi: 1, part: RegionPart::AliasType, index: 0 },
                ],
            );
            s.ast.written_refs.set_outer_bound(t, &[OuterBoundEntry { entry: e1, spec: t }]);

            // Case 1 (D8): Multi-reach where second reach is silent MUST NOT read as bound!
            assert!(s.push_inst_frame(FrameKind::PartialSpecDeduction, t, t, Loc::INVALID));
            let id = s.key_scope_open(SubstKind::PartialMatch, t, a2, 0, Some(a2)).unwrap();
            let k0 = s.written_row_keys(e0, None).key.unwrap();
            let _ = s.key_scope_push(k0, row(e0, t));
            let _ = s.written_row_keys(e0, None);
            // e2 expanded over 2 pack elements: elem 0 pushes e2, elem 1 is completely silent!
            let pmark = s.key_scope_mark();
            let mut starts = vec![s.key_scope_events_len(pmark)];
            let k2 = s.written_row_keys(e2, None).key.unwrap();
            let _ = s.key_scope_push(k2, row(e2, t));
            starts.push(s.key_scope_events_len(pmark));
            starts.push(s.key_scope_events_len(pmark));
            s.key_scope_pack_check(pmark, &starts);
            // e3 reached twice, pushed identical row twice (deduplicated) -> MUST be bound!
            let pmark3 = s.key_scope_mark();
            let mut starts3 = vec![s.key_scope_events_len(pmark3)];
            let k3a = s.written_row_keys(e3, None).key.unwrap();
            let _ = s.key_scope_push(k3a, row(e3, t));
            starts3.push(s.key_scope_events_len(pmark3));
            let k3b = s.written_row_keys(e3, None).key.unwrap();
            let _ = s.key_scope_push(k3b, row(e3, t));
            starts3.push(s.key_scope_events_len(pmark3));
            s.key_scope_pack_check(pmark3, &starts3);
            let k = s.key_scope_close(id, true).unwrap();
            s.pop_inst_frame();
            assert_eq!(s.ast.written_refs.subst_reach_short(k), &[e0, e2]);
            assert_eq!(
                s.ast.written_refs.subst_key(k).unaccounted(),
                Some(2),
                "e0 and e2 reach-short"
            );

            // Case 2 (D1a): Delegations persisted on key: unlinked counts +1, linked counts 0.
            let aid = s.key_scope_open(SubstKind::Alias, t, a0, 0, None).unwrap();
            let _ = s.key_scope_close(aid, true).unwrap();
            assert!(s.push_inst_frame(FrameKind::PartialSpecDeduction, t, t, Loc::INVALID));
            let id = s.key_scope_open(SubstKind::PartialMatch, t, a3, 0, Some(a3)).unwrap();
            for &e in &[e0, e2, e3] {
                let kr = s.written_row_keys(e, None).key.unwrap();
                let _ = s.key_scope_push(kr, row(e, t));
            }
            s.key_scope_delegate(SubstKind::Alias, t, a0, 0); // linked!
            s.key_scope_delegate(SubstKind::Alias, t, a1, 0); // unlinked!
            s.key_scope_delegate(SubstKind::Alias, t, a0, 0); // repeated!
            s.key_scope_delegate(SubstKind::Alias, t, a1, 0);
            assert_eq!(s.note_key_scope_miss(), Some(SubstKind::PartialMatch)); // +1 miss
            let k = s.key_scope_close(id, true).unwrap();
            s.pop_inst_frame();
            assert_eq!(
                s.ast.written_refs.subst_delegations(k),
                &[
                    SubstDelegation { kind: SubstKind::Alias, template: t, args: a0, extra: 0 },
                    SubstDelegation { kind: SubstKind::Alias, template: t, args: a1, extra: 0 },
                ]
            );
            assert_eq!(s.ast.written_refs.subst_misses(k), 1);
            assert_eq!(
                s.ast.written_refs.subst_key(k).unaccounted(),
                Some(2),
                "1 unlinked delegation + 1 miss"
            );
        });
    }

    /// WP-4254 H8: an `EmptySweep` suspension stays inside
    /// `in_written_resolution_trial()` across transparent requirement / lambda
    /// frames (even when those frames set `sfinae = Some(...)`), so concrete
    /// lookups reached during the sweep are marked `NotReached` without
    /// emitting a `SpecMiss`; independent `ConstraintsCheck` / instantiation
    /// frames still exit the trial.
    #[test]
    fn empty_sweep_stays_in_trial_across_requirement_frames() {
        use kiln_ast::written_refs::{RegionPart, RegionSpan};
        with_sema(|s| {
            let t = s.ast.tu;
            let [e0, e1] = [entry(s), entry(s)];
            let args = s.ast.types.arg_list(&[]);
            s.ast.written_refs.set_subst_region(
                t,
                &[RegionSpan { lo: 0, hi: 2, part: RegionPart::Args, index: 0 }],
            );
            assert!(s.push_inst_frame(FrameKind::PartialSpecDeduction, t, t, Loc::INVALID));
            let id = s.key_scope_open(SubstKind::PartialMatch, t, args, 0, Some(args)).unwrap();
            s.key_scope_suspend_empty_sweep();
            assert!(s.in_written_resolution_trial());
            assert!(s.push_inst_frame(FrameKind::RequirementInstantiation, t, t, Loc::INVALID));
            if let Some(f) = s.inst.stack.frames.last_mut() {
                f.sfinae = Some(true);
            }
            assert!(s.in_written_resolution_trial(), "requirement frame stays in trial");
            let keys0 = s.written_row_keys(e0, None);
            assert!(keys0.spec.is_none() && keys0.key.is_none());
            // Concrete resolution during EmptySweep inside RequirementInstantiation
            // must NOT emit a SpecMiss.
            s.push_written_spec_with(e0, keys0, Some(t), None, 0, None, None, None, None);
            assert!(s.ast.written_refs.spec_misses().is_empty());
            // Same for LambdaSubstitution (sets sfinae = Some(false)).
            assert!(s.push_inst_frame(FrameKind::LambdaSubstitution, t, t, Loc::INVALID));
            assert!(s.in_written_resolution_trial(), "lambda frame stays in trial");
            let keys1 = s.written_row_keys(e1, None);
            s.push_written_spec_with(e1, keys1, Some(t), None, 0, None, None, None, None);
            assert!(s.ast.written_refs.spec_misses().is_empty());
            s.pop_inst_frame();
            // An independent ConstraintsCheck or ClassInstantiation exits the trial.
            assert!(s.push_inst_frame(FrameKind::ConstraintsCheck, t, t, Loc::INVALID));
            assert!(!s.in_written_resolution_trial(), "satisfaction check exits trial");
            s.pop_inst_frame();
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, t, t, Loc::INVALID));
            assert!(!s.in_written_resolution_trial(), "real instantiation exits trial");
            s.pop_inst_frame();
            s.pop_inst_frame();
            s.key_scope_resume();
            let k = s.key_scope_close(id, true).unwrap();
            s.pop_inst_frame();
            assert!(s.ast.written_refs.subst_rows(k).is_empty());
            assert_eq!(s.ast.written_refs.subst_not_reached(k), &[e0, e1]);
            assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(0));
            assert!(s.ast.written_refs.spec_misses().is_empty());
        });
    }

    /// WP-4757: canonical-root replay (`replaying_alias_root`) and any scope
    /// with `written_refs` temporarily turned off stay inside
    /// `in_written_resolution_trial()` even across nested `AliasTemplate`
    /// frames, so enclosing `WrittenLookupAttempt`s receive neither phantom
    /// occurrences nor inflated `bound_lookups` nor spurious `SpecMiss`es.
    #[test]
    fn non_recording_alias_root_replay_stays_in_trial() {
        with_sema(|s| {
            let t = s.ast.tu;
            let e = entry(s);
            assert!(s.push_inst_frame(FrameKind::DeducedArgSubstitution, t, t, Loc::INVALID));
            s.push_test_written_attempt(t);
            assert!(!s.in_written_resolution_trial());

            // Simulate `replay_alias_key_root` pushing a nested AliasTemplate frame.
            let outer_mark = s.attempt_carry_mark();
            s.key_scope_suspend();
            let pattern_nodes = s.ast.written_refs.set_pattern_nodes(false);
            let was_on = s.ast.written_refs.is_on();
            s.ast.written_refs.set_on(false);
            s.key_scopes.replaying_alias_root = true;
            assert!(s.push_inst_frame(FrameKind::AliasTemplate, t, t, Loc::INVALID));

            assert!(s.in_written_resolution_trial());
            let replay_mark = s.attempt_carry_mark();
            s.note_attempt_bound_lookup();
            s.note_attempted_written_lookup(e);
            s.note_written_spec_miss(Loc::from_raw(12), true);
            assert!(!s.finish_still_dependent_carry(e, replay_mark));

            s.pop_inst_frame();
            s.key_scopes.replaying_alias_root = false;
            s.ast.written_refs.set_on(was_on);
            s.ast.written_refs.set_pattern_nodes(pattern_nodes);
            s.key_scope_resume();

            // Also verify `written_refs.set_on(false)` alone (e.g. redecl /
            // friend-form probes without `replaying_alias_root`).
            s.ast.written_refs.set_on(false);
            assert!(s.in_written_resolution_trial());
            let off_mark = s.attempt_carry_mark();
            s.note_attempt_bound_lookup();
            s.note_attempted_written_lookup(e);
            assert!(!s.finish_still_dependent_carry(e, off_mark));
            s.ast.written_refs.set_on(true);

            // Outer carry mark observes zero bound lookups from the non-recording scopes.
            assert!(!s.finish_still_dependent_carry(e, outer_mark));

            let att = s.end_written_substitution_attempt(true).expect("attempt");
            assert!(att.occurrences.is_empty());
            assert!(att.missed_locs.is_empty());
            assert!(s.ast.written_refs.spec_misses().is_empty());
            s.pop_inst_frame();
        });
    }

    /// PR1 carry-forward: `SubstFail::NO_CHILD` (`u16::MAX` = 65535) collides
    /// with a delegation index at the u16 boundary. Index 65534 commits with
    /// `child == 65534`; index 65535 withholds the key.
    #[test]
    fn failed_child_overflow_withholds_key() {
        use kiln_ast::written_refs::{
            FailReason, RegionPart, RegionSpan, SubstDelegation, SubstFail, SubstOutcome,
        };

        let run = |prefix_count: usize| {
            let mut committed = None;
            let mut not_completed = 0;
            with_sema(|s| {
                let t = s.ast.tu;
                let args = s.ast.types.arg_list(&[]);
                s.ast.written_refs.set_subst_region(
                    t,
                    &[RegionSpan { lo: 0, hi: 0, part: RegionPart::AliasType, index: 0 }],
                );
                let id = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
                {
                    let scope = &mut s.key_scopes.scopes[id.0 as usize];
                    scope.delegations.reserve(prefix_count + 1);
                    for i in 0..=prefix_count {
                        scope.delegations.push(SubstDelegation {
                            kind: SubstKind::Alias,
                            template: t,
                            args,
                            extra: i as u32,
                        });
                    }
                    scope.events.push(super::ScopeEvent::FailedChild(prefix_count as u32));
                }
                let k = s.close_attempt_key(
                    id,
                    super::CloseKind::Failed {
                        reason: FailReason::MISMATCH,
                        reached: &[],
                        stable: true,
                    },
                );
                if let Some(kid) = k {
                    assert_eq!(s.ast.written_refs.subst_key(kid).outcome, SubstOutcome::Failed);
                    committed = s.ast.written_refs.subst_fail(kid);
                }
                not_completed = s.ast.written_refs.subst_not_completed(SubstKind::Alias);
            });
            (committed, not_completed)
        };

        let max_valid = usize::from(SubstFail::NO_CHILD) - 1;
        let (ok_fail, ok_nc) = run(max_valid);
        assert_eq!(
            ok_fail,
            Some(SubstFail { entry: None, child: max_valid as u16, reason: FailReason::CHILD })
        );
        assert_eq!(ok_nc, 0);

        let (ovf_fail, ovf_nc) = run(usize::from(SubstFail::NO_CHILD));
        assert_eq!(ovf_fail, None, "delegation index == NO_CHILD must withhold the key");
        assert_eq!(ovf_nc, 1);
    }

    /// WP-4670 PR3: `Skip` repeat outcome checks on `Alias` and `DefaultArg`
    /// mark the committed key `diverged` when outcomes or failure reasons
    /// disagree, and leave matching repeats or aborted closes intact.
    #[test]
    #[allow(clippy::too_many_lines, reason = "covers Skip repeat outcome and failure-point matrix")]
    fn skip_outcome_mismatch_marks_alias_and_default_diverged() {
        use kiln_ast::written_refs::{FailReason, RegionPart, RegionSpan, SubstOutcome};
        use kiln_diag::DiagId;

        let r1 = FailReason::diagnostic(DiagId::sema_no_member);
        let r2 = FailReason::diagnostic(DiagId::sema_typename_nested_not_found);
        for (kind, part) in [
            (SubstKind::Alias, RegionPart::AliasType),
            (SubstKind::DefaultArg, RegionPart::DefaultArg),
            (SubstKind::NttpType, RegionPart::NttpType),
        ] {
            // 1. Committed Failed -> matching Failed repeat stays non-diverged;
            //    Aborted repeat stays non-diverged; differing reason diverges.
            with_sema(|s| {
                let t = s.ast.tu;
                let w = entry(s);
                let args = s.ast.types.arg_list(&[]);
                let extra = if matches!(kind, SubstKind::DefaultArg | SubstKind::NttpType) {
                    t.raw()
                } else {
                    0
                };
                s.ast
                    .written_refs
                    .set_subst_region(t, &[RegionSpan { lo: 0, hi: 1, part, index: 0 }]);
                let id = s.key_scope_open(kind, t, args, extra, None).unwrap();
                s.key_scope_unresolved_or_poison(w, sref(s, id.0));
                let k = s
                    .close_attempt_key(
                        id,
                        super::CloseKind::Failed { reason: r1, reached: &[], stable: true },
                    )
                    .expect("failed key commits");
                assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(0));

                let repeat = s.key_scope_open(kind, t, args, extra, None).unwrap();
                assert_eq!(s.key_scopes.scopes[repeat.0 as usize].mode, KeyMode::Skip);
                s.key_scopes.scopes[repeat.0 as usize].skip_failed_entry = Some(w);
                assert_eq!(
                    s.close_attempt_key(
                        repeat,
                        super::CloseKind::Failed { reason: r1, reached: &[], stable: true },
                    ),
                    Some(k)
                );
                assert!(!s.ast.written_refs.subst_diverged(k));

                let aborted = s.key_scope_open(kind, t, args, extra, None).unwrap();
                assert_eq!(s.close_attempt_key(aborted, super::CloseKind::Aborted), None);
                assert!(!s.ast.written_refs.subst_diverged(k));

                let diff_reason = s.key_scope_open(kind, t, args, extra, None).unwrap();
                s.key_scopes.scopes[diff_reason.0 as usize].skip_failed_entry = Some(w);
                assert_eq!(
                    s.close_attempt_key(
                        diff_reason,
                        super::CloseKind::Failed { reason: r2, reached: &[], stable: true },
                    ),
                    Some(k)
                );
                assert!(s.ast.written_refs.subst_diverged(k));
                assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(1));
            });

            // 1b. Committed Failed -> same reason but different failing entry
            //     marks diverged (L1).
            with_sema(|s| {
                let t = s.ast.tu;
                let w1 = entry(s);
                let w2 = entry(s);
                let args = s.ast.types.arg_list(&[]);
                let extra = if matches!(kind, SubstKind::DefaultArg | SubstKind::NttpType) {
                    t.raw()
                } else {
                    0
                };
                s.ast
                    .written_refs
                    .set_subst_region(t, &[RegionSpan { lo: 0, hi: 2, part, index: 0 }]);
                let id = s.key_scope_open(kind, t, args, extra, None).unwrap();
                s.key_scope_unresolved_or_poison(w1, sref(s, id.0));
                let k = s
                    .close_attempt_key(
                        id,
                        super::CloseKind::Failed { reason: r1, reached: &[], stable: true },
                    )
                    .expect("failed key commits");
                assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(0));

                let diff_entry = s.key_scope_open(kind, t, args, extra, None).unwrap();
                s.key_scopes.scopes[diff_entry.0 as usize].skip_failed_entry = Some(w2);
                assert_eq!(
                    s.close_attempt_key(
                        diff_entry,
                        super::CloseKind::Failed { reason: r1, reached: &[], stable: true },
                    ),
                    Some(k)
                );
                assert!(s.ast.written_refs.subst_diverged(k));
                assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(1));
            });

            // 2. Committed Failed -> later Substituted repeat marks diverged.
            with_sema(|s| {
                let t = s.ast.tu;
                let w = entry(s);
                let args = s.ast.types.arg_list(&[]);
                let extra = if matches!(kind, SubstKind::DefaultArg | SubstKind::NttpType) {
                    t.raw()
                } else {
                    0
                };
                s.ast
                    .written_refs
                    .set_subst_region(t, &[RegionSpan { lo: 0, hi: 1, part, index: 0 }]);
                let id = s.key_scope_open(kind, t, args, extra, None).unwrap();
                s.key_scope_unresolved_or_poison(w, sref(s, id.0));
                let k = s
                    .close_attempt_key(
                        id,
                        super::CloseKind::Failed { reason: r1, reached: &[], stable: true },
                    )
                    .unwrap();
                let later = s.key_scope_open(kind, t, args, extra, None).unwrap();
                assert_eq!(
                    s.close_attempt_key(
                        later,
                        super::CloseKind::Completed(SubstOutcome::Substituted),
                    ),
                    None
                );
                assert!(s.ast.written_refs.subst_diverged(k));
                assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(1));
            });

            // 3. Committed Substituted -> later Failed repeat marks diverged.
            with_sema(|s| {
                let t = s.ast.tu;
                let w = entry(s);
                let args = s.ast.types.arg_list(&[]);
                let extra = if matches!(kind, SubstKind::DefaultArg | SubstKind::NttpType) {
                    t.raw()
                } else {
                    0
                };
                s.ast
                    .written_refs
                    .set_subst_region(t, &[RegionSpan { lo: 0, hi: 1, part, index: 0 }]);
                let id = s.key_scope_open(kind, t, args, extra, None).unwrap();
                s.key_scope_push(sref(s, id.0), row(w, t)).unwrap();
                let k = s.key_scope_close(id, true).unwrap();
                assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(0));
                let later = s.key_scope_open(kind, t, args, extra, None).unwrap();
                assert_eq!(
                    s.close_attempt_key(
                        later,
                        super::CloseKind::Failed { reason: r1, reached: &[], stable: true },
                    ),
                    None
                );
                assert!(s.ast.written_refs.subst_diverged(k));
                assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(1));
            });
        }
    }

    /// WP-4670 PR3/PR4 (MED-1 + L5): a replayed `Lookup::Miss` memo fact becomes
    /// a delegation to the committed failed key ONLY when the exact `(template,
    /// canonical args)` identity exists and covers `at`. A same-location failed
    /// key with different arguments (or an absent args hint) keeps the ordinary
    /// `SpecMiss` instead of substituting the wrong identity.
    #[test]
    fn replayed_memo_miss_delegates_to_committed_failed_key() {
        use crate::written_memos::WrittenMemoFact;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{FailReason, RegionPart, RegionSpan, SubstDelegation};
        use kiln_ast::{QualType, TypeId};
        use kiln_diag::DiagId;

        let arg = |s: &mut Sema<'_, '_>, ty: TypeId| {
            s.ast.types.arg_list(&[TemplateArg::ty(QualType::unqual(ty))])
        };
        let fail_close = super::CloseKind::Failed {
            reason: FailReason::diagnostic(DiagId::sema_no_member),
            reached: &[],
            stable: true,
        };

        with_sema(|s| {
            let t = s.ast.tu;
            let w = entry(s);
            let at = s.ast.written_refs.get(w).range.lo;
            let (a0, a1, a2) =
                (s.ast.types.arg_list(&[]), arg(s, TypeId::INT), arg(s, TypeId::CHAR));
            s.ast.written_refs.set_subst_region(
                t,
                &[RegionSpan { lo: 0, hi: 1, part: RegionPart::AliasType, index: 0 }],
            );
            let fact = [WrittenMemoFact::miss(None, at)];

            // Absent failed key: keeps ordinary SpecMiss.
            s.replay_alias_written_memo_with_args(&fact, t, Some(a0));
            assert_eq!(
                s.ast.written_refs.spec_misses(),
                &[SpecMiss { spec: t, at, frame: SpecMissFrame::Instantiation }]
            );

            // Commit one failed Alias key for `(t, a0)` covering `w` at `at`.
            let fid = s.key_scope_open(SubstKind::Alias, t, a0, 0, None).unwrap();
            s.key_scope_unresolved_or_poison(w, sref(s, fid.0));
            let _ = s.close_attempt_key(fid, fail_close).unwrap();

            // Exact identity match (`a0`): delegates to `(t, a0)` without adding a miss.
            assert!(s.push_inst_frame(FrameKind::AliasTemplate, t, t, Loc::INVALID));
            let caller = s.key_scope_open(SubstKind::Alias, t, a1, 0, None).unwrap();
            s.replay_alias_written_memo_with_args(&fact, t, Some(a0));
            let caller_key = s.key_scope_close(caller, true).unwrap();
            s.pop_inst_frame();
            assert_eq!(
                s.ast.written_refs.subst_delegations(caller_key),
                &[SubstDelegation { kind: SubstKind::Alias, template: t, args: a0, extra: 0 }]
            );
            assert_eq!(s.ast.written_refs.spec_misses().len(), 1);

            // Different args (`a2`) or missing args (`None`) at the SAME location
            // must NOT delegate to `(t, a0)` and must keep the ordinary SpecMiss!
            let a3 = arg(s, TypeId::BOOL);
            let other_owner = dummy_fn_template(s, 1);
            let other_fact = [WrittenMemoFact::miss(Some(other_owner), at)];
            assert!(s.push_inst_frame(FrameKind::AliasTemplate, t, t, Loc::INVALID));
            let second_scope = s.key_scope_open(SubstKind::Alias, t, a3, 0, None).unwrap();
            s.replay_alias_written_memo(&other_fact, t);
            assert!(s.key_scopes.scopes[second_scope.0 as usize].delegations.is_empty());
            let expected = SpecMiss { spec: other_owner, at, frame: SpecMissFrame::Instantiation };
            assert!(s.ast.written_refs.spec_misses().contains(&expected));
            s.replay_alias_written_memo_with_args(&fact, t, Some(a2));
            assert!(s.key_scopes.scopes[second_scope.0 as usize].delegations.is_empty());
            let _ = s.key_scope_close(second_scope, true).unwrap();
            s.pop_inst_frame();
        });

        // Fresh table: a failed key exists for `(t, a0)` at `at`, and replaying
        // a memo miss for DIFFERENT args `(t, a2)` must record a fresh SpecMiss
        // (and zero delegations) instead of delegating to `(t, a0)`.
        with_sema(|s| {
            let t = s.ast.tu;
            let w = entry(s);
            let at = s.ast.written_refs.get(w).range.lo;
            let (a0, a2, a3) =
                (s.ast.types.arg_list(&[]), arg(s, TypeId::CHAR), arg(s, TypeId::BOOL));
            s.ast.written_refs.set_subst_region(
                t,
                &[RegionSpan { lo: 0, hi: 1, part: RegionPart::AliasType, index: 0 }],
            );
            let fid = s.key_scope_open(SubstKind::Alias, t, a0, 0, None).unwrap();
            s.key_scope_unresolved_or_poison(w, sref(s, fid.0));
            let _ = s.close_attempt_key(fid, fail_close).unwrap();
            assert!(s.ast.written_refs.spec_misses().is_empty());
            let fact = [WrittenMemoFact::miss(None, at)];
            assert!(s.push_inst_frame(FrameKind::AliasTemplate, t, t, Loc::INVALID));
            let caller = s.key_scope_open(SubstKind::Alias, t, a3, 0, None).unwrap();
            s.replay_alias_written_memo_with_args(&fact, t, Some(a2));
            let caller_key = s.key_scope_close(caller, true).unwrap();
            s.pop_inst_frame();
            assert!(s.ast.written_refs.subst_delegations(caller_key).is_empty());
            assert_eq!(
                s.ast.written_refs.spec_misses(),
                &[SpecMiss { spec: t, at, frame: SpecMissFrame::Instantiation }]
            );
        });
    }

    /// Helper creating a dummy `FunctionTemplate` with `param_count` template
    /// parameters for `Deduction` key unit tests.
    fn dummy_fn_template(s: &mut Sema<'_, '_>, param_count: usize) -> DeclId {
        use kiln_ast::DeclHead;
        use kiln_ast::decl::{DeclKind, FnSpec};
        use kiln_ast::names::DeclName;
        let head = DeclHead::new(s.ast.tu, DeclName::EMPTY, Loc::INVALID);
        let params: Vec<DeclId> = (0..param_count)
            .map(|i| s.ast.builder().template_type_parm(head, 0, i as u16, false, false))
            .collect();
        let pattern = s.ast.builder().function(
            head,
            DeclKind::Function,
            kiln_ast::QualType::ERROR,
            FnSpec::new(),
            None,
        );
        let plist = s.ast.builder().template_param_list(
            Loc::INVALID,
            Loc::INVALID,
            Loc::INVALID,
            0,
            &params,
            None,
        );
        s.ast.builder().template_decl(DeclKind::FunctionTemplate, pattern, plist, None)
    }

    /// PR1 carry-forward: `Deduction` key index overflow (`> u16::MAX` or
    /// `>= param_count`) withholds the key and counts `not_completed`.
    #[test]
    fn deduction_index_overflow_withholds_key() {
        use kiln_ast::written_refs::{DeductionStep, FailReason};

        with_sema(|s| {
            let ft = dummy_fn_template(s, 1);
            let w = entry(s);
            let args = s.ast.types.arg_list(&[]);
            for bad_index in [1usize, usize::from(u16::MAX) + 1] {
                let id = s.key_scope_open_deduction(ft).unwrap();
                let _ = s.key_scope_push(sref(s, id.0), row(w, ft));
                let k = s.close_deduction_key(
                    id,
                    super::DeductionClose::Failed {
                        args,
                        step: DeductionStep::Default,
                        explicit_count: 0,
                        index: bad_index,
                        reason: FailReason::MISMATCH,
                        reached: &[w],
                        stable: true,
                        memo_spec: None,
                    },
                );
                assert_eq!(k, None, "index {bad_index} must withhold Deduction key");
            }
            assert_eq!(s.ast.written_refs.subst_key_len(), 0);
            assert_eq!(s.ast.written_refs.subst_not_completed(SubstKind::Deduction), 2);
        });
    }

    /// WP-4670 PR4: `Deduction` keys enforce the attempt-key table limit,
    /// repeat comparisons mark `diverged` on any difference, and withholding
    /// conditions (poison, error, closure, dependent args, depth/abort)
    /// commit nothing.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "covers Deduction withholding, limit, and repeat cases"
    )]
    fn deduction_limit_repeat_and_withholding() {
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{DeductionStep, FailReason, SubstOutcome};
        use kiln_diag::DiagId;

        with_sema(|s| {
            let ft = dummy_fn_template(s, 1);
            let w1 = entry(s);
            let w2 = entry(s);
            let a_int = s.ast.types.arg_list(&[TemplateArg::ty(kiln_ast::QualType::INT)]);
            let a_char = s.ast.types.arg_list(&[TemplateArg::ty(kiln_ast::QualType::CHAR)]);
            let dep_ty = s.ast.types.canon_template_type_parm(0, 0, false);
            let a_dep =
                s.ast.types.arg_list(&[TemplateArg::ty(kiln_ast::QualType::unqual(dep_ty))]);
            let r1 = FailReason::diagnostic(DiagId::sema_no_member);

            // 1. Withholding cases: dependent args, unstable (!stable closure),
            //    poisoned scope, diagnosed error, and Aborted (depth limit).
            let id = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_unresolved_or_poison(w1, sref(s, id.0));
            assert_eq!(
                s.close_deduction_key(
                    id,
                    super::DeductionClose::Failed {
                        args: a_dep,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: r1,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                ),
                None,
                "dependent args withheld"
            );

            let id = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_unresolved_or_poison(w1, sref(s, id.0));
            assert_eq!(
                s.close_deduction_key(
                    id,
                    super::DeductionClose::Failed {
                        args: a_int,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: r1,
                        reached: &[w1],
                        stable: false,
                        memo_spec: None,
                    },
                ),
                None,
                "closure created inside attempt withheld"
            );

            let id = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id.0), row(w1, ft));
            s.key_scope_poison(sref(s, id.0));
            assert_eq!(
                s.close_deduction_key(
                    id,
                    super::DeductionClose::Failed {
                        args: a_int,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: r1,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                ),
                None,
                "poisoned scope withheld"
            );

            let id = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_unresolved_or_poison(w1, sref(s, id.0));
            s.error(DiagId::sema_cleanup_arg_not_function, Loc::INVALID);
            assert_eq!(
                s.close_deduction_key(
                    id,
                    super::DeductionClose::Failed {
                        args: a_int,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: r1,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                ),
                None,
                "diagnosed error withheld"
            );

            let id = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id.0), row(w1, ft));
            assert_eq!(s.close_deduction_key(id, super::DeductionClose::Aborted), None);
            assert_eq!(s.ast.written_refs.subst_key_len(), 0);

            // 2. Commit first Deduction key with limit = 1; second distinct key
            //    hits attempt-key limit and withholds!
            s.ast.written_refs.set_attempt_key_limit(1);
            let id = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_note_reach(sref(s, id.0), w1);
            s.key_scope_unresolved_or_poison(w1, sref(s, id.0));
            let k = s
                .close_deduction_key(
                    id,
                    super::DeductionClose::Failed {
                        args: a_int,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: r1,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("first Deduction key commits");
            assert_eq!(s.ast.written_refs.subst_key(k).outcome, SubstOutcome::Failed);
            assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(0));

            let over = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_note_reach(sref(s, over.0), w1);
            s.key_scope_unresolved_or_poison(w1, sref(s, over.0));
            assert_eq!(
                s.close_deduction_key(
                    over,
                    super::DeductionClose::Failed {
                        args: a_char,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: r1,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                ),
                None,
                "past attempt-key limit withheld"
            );
            assert_eq!(s.ast.written_refs.subst_attempt_limit_hits(), 1);

            // 3. Matching repeat drops buffer without diverging; differing
            //    repeat marks `k` diverged (+1 unaccounted).
            let same = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_note_reach(sref(s, same.0), w1);
            s.key_scope_unresolved_or_poison(w1, sref(s, same.0));
            assert_eq!(
                s.close_deduction_key(
                    same,
                    super::DeductionClose::Failed {
                        args: a_int,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: r1,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                ),
                Some(k)
            );
            assert!(!s.ast.written_refs.subst_diverged(k));

            let diff = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_note_reach(sref(s, diff.0), w1);
            let _ = s.key_scope_push(sref(s, diff.0), row(w1, ft));
            s.key_scope_note_reach(sref(s, diff.0), w2);
            s.key_scope_unresolved_or_poison(w2, sref(s, diff.0));
            assert_eq!(
                s.close_deduction_key(
                    diff,
                    super::DeductionClose::Failed {
                        args: a_int,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: r1,
                        reached: &[w1, w2],
                        stable: true,
                        memo_spec: None,
                    },
                ),
                Some(k)
            );
            assert!(s.ast.written_refs.subst_diverged(k));
            assert_eq!(s.ast.written_refs.subst_key(k).unaccounted(), Some(1));
        });
    }

    /// WP-4742 ([temp.deduct]/7-8, [except.spec]/13): a `Deduction` key
    /// resolves its pattern region through `subst_region(&ast, id)` across
    /// `ReturnType`, `ParamType`, `DefaultArg`, `Noexcept`, `Explicit`, and
    /// `Constraint` without giving an unconstrained function template a
    /// spurious `Satisfaction` region.
    #[test]
    fn deduction_key_subst_region_exposes_pattern_coordinates() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionStep, FailReason, RegionPart, RegionSpan, SubstKind,
        };

        with_sema(|s| {
            let ft = dummy_fn_template(s, 1);
            let w1 = entry(s);
            let w2 = entry(s);
            let w3 = entry(s);
            let a_int = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            let spans = [
                RegionSpan {
                    lo: w1.index() as u32,
                    hi: w1.index() as u32 + 1,
                    part: RegionPart::ReturnType,
                    index: 0,
                },
                RegionSpan {
                    lo: w2.index() as u32,
                    hi: w2.index() as u32 + 1,
                    part: RegionPart::ParamType,
                    index: 1,
                },
                RegionSpan {
                    lo: w3.index() as u32,
                    hi: w3.index() as u32 + 1,
                    part: RegionPart::Noexcept,
                    index: 0,
                },
            ];
            s.ast.written_refs.set_subst_region(ft, &spans);
            assert!(s.ast.written_refs.has_subst_region_for(ft, SubstKind::Deduction));
            assert!(!s.ast.written_refs.has_subst_region_for(ft, SubstKind::Satisfaction));

            let id = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_note_reach(sref(s, id.0), w1);
            s.key_scope_unresolved_or_poison(w1, sref(s, id.0));
            let k = s
                .close_deduction_key(
                    id,
                    super::DeductionClose::Failed {
                        args: a_int,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: FailReason::MISMATCH,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("deduction key committed");
            let region: Vec<_> = s.ast.written_refs.subst_region(&s.ast, k).collect();
            assert_eq!(
                region,
                vec![
                    (w1, RegionPart::ReturnType, 0),
                    (w2, RegionPart::ParamType, 1),
                    (w3, RegionPart::Noexcept, 0),
                ]
            );
            assert_eq!(s.ast.written_refs.subst_fail(k).and_then(|f| f.entry), Some(w1));
        });
    }

    /// WP-4705: `note_written_attempt_failure_at_loc` resolves `Deduction`
    /// failure sites via the incremental `KeyScopes` index without scanning
    /// the whole table, handles newly appended entries and truncation resets,
    /// and prefers an entry enclosed in the deduced template when multiple
    /// dependent entries share a location.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn deduction_failure_at_loc_uses_incremental_index() {
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{DeductionStep, FailReason, RefMark};
        use kiln_diag::DiagId;

        with_sema(|s| {
            let ft1 = dummy_fn_template(s, 1);
            let ft2 = dummy_fn_template(s, 1);
            let a_int = s.ast.types.arg_list(&[TemplateArg::ty(kiln_ast::QualType::INT)]);
            let reason = FailReason::diagnostic(DiagId::sema_access_member);

            let push_dep = |s: &mut Sema<'_, '_>, raw_lo: u32, enclosing: Option<DeclId>| {
                s.ast
                    .written_refs
                    .push(WrittenRef {
                        range: Span::new(Loc::from_raw(raw_lo), Loc::from_raw(raw_lo + 1)),
                        entity: None,
                        found: None,
                        enclosing,
                        qualifier: RefQualifier::NONE,
                        role: RefRole::Nns,
                        flags: REF_DEPENDENT,
                        extra_flags: 0,
                        how: RefLookup::None,
                    })
                    .expect("on")
            };

            let w1 = push_dep(s, 100, Some(ft1));
            assert!(s.push_inst_frame(FrameKind::DeducedArgSubstitution, ft1, ft1, Loc::INVALID));
            let id1 = s.key_scope_open_deduction(ft1).unwrap();
            s.key_scope_note_reach(sref(s, id1.0), w1);
            let _ = s.key_scope_push(sref(s, id1.0), row(w1, ft1));
            s.note_written_attempt_failure_at_loc(Loc::from_raw(100));
            let k1 = s
                .close_deduction_key(
                    id1,
                    super::DeductionClose::Failed {
                        args: a_int,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("first deduction key commits");
            s.pop_inst_frame();
            assert_eq!(s.ast.written_refs.subst_fail(k1).and_then(|f| f.entry), Some(w1));
            assert_eq!(s.key_scopes.dep_loc_indexed, s.ast.written_refs.len());

            // Append a second entry at a new location and a shared-location entry
            // owned by `ft2`; the incremental index advances without losing `w1`
            // and picks `ft2`'s entry at the shared location.
            let w2 = push_dep(s, 200, Some(ft2));
            let w2_shared = push_dep(s, 100, Some(ft2));
            assert!(s.push_inst_frame(FrameKind::DeducedArgSubstitution, ft2, ft2, Loc::INVALID));
            let id2 = s.key_scope_open_deduction(ft2).unwrap();
            s.key_scope_note_reach(sref(s, id2.0), w2);
            let _ = s.key_scope_push(sref(s, id2.0), row(w2, ft2));
            s.key_scope_note_reach(sref(s, id2.0), w2_shared);
            let _ = s.key_scope_push(sref(s, id2.0), row(w2_shared, ft2));
            s.note_written_attempt_failure_at_loc(Loc::from_raw(100));
            let k2 = s
                .close_deduction_key(
                    id2,
                    super::DeductionClose::Failed {
                        args: a_int,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason,
                        reached: &[w2, w2_shared],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("second deduction key commits");
            s.pop_inst_frame();
            assert_eq!(s.ast.written_refs.subst_fail(k2).and_then(|f| f.entry), Some(w2_shared));
            assert_eq!(s.key_scopes.dep_loc_indexed, s.ast.written_refs.len());

            // Shared-location fallback: when multiple dependent entries share a
            // location and none is owned by the queried template, return `None`
            // rather than an unrelated template's entry (WP-4705 F1).
            let ft3 = dummy_fn_template(s, 1);
            assert_eq!(s.dependent_entry_at_loc(Loc::from_raw(100), ft3), None);

            // Truncating `written_refs` and growing back PAST the old cursor
            // (len 4 > old cursor 3) must still invalidate via `entries_truncation_gen`
            // and index the newly pushed entries at indices 1 and 2 (WP-4705 F3).
            let old_cursor = s.key_scopes.dep_loc_indexed;
            assert_eq!(old_cursor, 3);
            let decls = s.ast.decls.len() as u32;
            s.ast.written_refs.truncate(RefMark { entries: 1, decls, token_less: 0 });
            let w3 = push_dep(s, 300, Some(ft2));
            let w4 = push_dep(s, 400, Some(ft2));
            let w5 = push_dep(s, 500, Some(ft2));
            assert!(s.ast.written_refs.len() > old_cursor);
            assert_eq!(s.dependent_entry_at_loc(Loc::from_raw(300), ft2), Some(w3));
            assert_eq!(s.dependent_entry_at_loc(Loc::from_raw(400), ft2), Some(w4));
            assert_eq!(s.dependent_entry_at_loc(Loc::from_raw(500), ft2), Some(w5));
            assert_eq!(s.dependent_entry_at_loc(Loc::from_raw(200), ft2), None);

            // Step-budget linearity guard (WP-4705 F1): 1,000 interleaved appends
            // and lookups must visit only the 1,000 new tail entries (O(N), never
            // O(N^2) via `Iterator::skip` on a `Map` adapter).
            let steps_before = s.key_scopes.dep_loc_scan_steps;
            for i in 0..1000u32 {
                let raw = 10_000 + i;
                let wi = push_dep(s, raw, Some(ft1));
                assert_eq!(s.dependent_entry_at_loc(Loc::from_raw(raw), ft1), Some(wi));
            }
            assert_eq!(
                s.key_scopes.dep_loc_scan_steps - steps_before,
                1000,
                "catch-up loop must visit strictly the new tail (O(1) per append)"
            );
        });
    }

    /// WP-4732: cached/memoised `Deduction` replays only run the row/delegation
    /// containment divergence check against a committed key with the SAME
    /// `explicit_count`; replays with a different `explicit_count` (`0 -> 1`,
    /// `1 -> 0`, `1 -> 2`, and parameter packs) commit their own key delegating
    /// to the earlier key without falsely marking it `diverged`. Same-count
    /// replays (`ek.extra == s.extra` and `Post -> Signature` `FailedChild`
    /// fall-through) still mark `diverged` on differing rows, delegations,
    /// misses, or invalid scope state, and exact-identity outcome mismatches
    /// never fall back to another `explicit_count`.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "covers same-count vs cross-count memo replay divergence and pack counts"
    )]
    fn deduction_memo_replay_containment_is_scoped_to_same_explicit_count() {
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, FailReason, SubstDelegation, SubstOutcome,
        };
        use kiln_diag::DiagId;

        with_sema(|s| {
            let ft = dummy_fn_template(s, 2);
            let ft_pack = dummy_fn_template(s, 1);
            let w1 = entry(s);
            let w2 = entry(s);
            let w3 = entry(s);
            let a_two = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::INT),
                TemplateArg::ty(kiln_ast::QualType::CHAR),
            ]);
            let a_two_b = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::CHAR),
                TemplateArg::ty(kiln_ast::QualType::INT),
            ]);
            let a_two_c = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::INT),
                TemplateArg::ty(kiln_ast::QualType::INT),
            ]);
            let pack_elems = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::INT),
                TemplateArg::ty(kiln_ast::QualType::CHAR),
            ]);
            let a_pack = s.ast.types.arg_list(&[TemplateArg::pack(pack_elems)]);
            let r1 = FailReason::diagnostic(DiagId::sema_no_member);

            // 1. Post-rejected 0 -> 1 -> 2 with distinct explicit-step rows:
            //    none diverge; e1 and e2 commit their own keys delegating to e0.
            let id0 = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id0.0), row(w1, ft));
            let k0 = s
                .close_deduction_key(
                    id0,
                    super::DeductionClose::Rejected {
                        args: a_two,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("Post/e0 commits");

            let id1 = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id1.0), row(w2, ft));
            let k1 = s
                .close_deduction_key(
                    id1,
                    super::DeductionClose::Rejected {
                        args: a_two,
                        step: DeductionStep::Post,
                        explicit_count: 1,
                        index: 0,
                        reached: &[w2],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                )
                .expect("Post/e1 commits its own key");
            assert_ne!(k1, k0);
            assert!(!s.ast.written_refs.subst_diverged(k0), "e1 must not diverge e0");
            assert!(!s.ast.written_refs.subst_diverged(k1));
            assert_eq!(s.ast.written_refs.subst_key(k0).unaccounted(), Some(0));
            assert_eq!(s.ast.written_refs.subst_key(k1).unaccounted(), Some(0));
            assert!(s.ast.written_refs.subst_delegations(k1).contains(&SubstDelegation {
                kind: SubstKind::Deduction,
                template: ft,
                args: a_two,
                extra: DeductionExtra::new(DeductionStep::Post, 0, 0).encode(),
            }));

            let id2 = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id2.0), row(w3, ft));
            let k2 = s
                .close_deduction_key(
                    id2,
                    super::DeductionClose::Rejected {
                        args: a_two,
                        step: DeductionStep::Post,
                        explicit_count: 2,
                        index: 0,
                        reached: &[w3],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                )
                .expect("Post/e2 commits its own key");
            assert_ne!(k2, k0);
            assert_ne!(k2, k1);
            assert!(!s.ast.written_refs.subst_diverged(k0));
            assert!(!s.ast.written_refs.subst_diverged(k1));
            assert!(!s.ast.written_refs.subst_diverged(k2));

            // 2. Same-count repeat of e1 (matching row -> ok; differing row -> diverges k1, not k0).
            let id1_ok = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id1_ok.0), row(w2, ft));
            assert_eq!(
                s.close_deduction_key(
                    id1_ok,
                    super::DeductionClose::Rejected {
                        args: a_two,
                        step: DeductionStep::Post,
                        explicit_count: 1,
                        index: 0,
                        reached: &[w2],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                ),
                Some(k1)
            );
            assert!(!s.ast.written_refs.subst_diverged(k1));

            let id1_div = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id1_div.0), row(w3, ft));
            assert_eq!(
                s.close_deduction_key(
                    id1_div,
                    super::DeductionClose::Rejected {
                        args: a_two,
                        step: DeductionStep::Post,
                        explicit_count: 1,
                        index: 0,
                        reached: &[w3],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                ),
                Some(k1)
            );
            assert!(s.ast.written_refs.subst_diverged(k1), "same-count e1 diff must diverge k1");
            assert!(!s.ast.written_refs.subst_diverged(k0), "e0 must remain unaffected");

            // 3. Same-count Post(Failed) -> Signature(Failed) `FailedChild` fall-through:
            //    differing buffered row MUST mark Post(Failed) diverged!
            let idp = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_note_reach(sref(s, idp.0), w1);
            s.key_scope_unresolved_or_poison(w1, sref(s, idp.0));
            let kp = s
                .close_deduction_key(
                    idp,
                    super::DeductionClose::Failed {
                        args: a_two_b,
                        step: DeductionStep::Post,
                        explicit_count: 1,
                        index: 0,
                        reason: r1,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("Post/e1 Failed commits");
            assert!(!s.ast.written_refs.subst_diverged(kp));

            let ids = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, ids.0), row(w2, ft));
            let ks = s
                .close_deduction_key(
                    ids,
                    super::DeductionClose::Failed {
                        args: a_two_b,
                        step: DeductionStep::Signature,
                        explicit_count: 1,
                        index: 0,
                        reason: r1,
                        reached: &[w2],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                )
                .expect("Signature/e1 commits delegating to Post/e1");
            assert_ne!(ks, kp);
            assert!(
                s.ast.written_refs.subst_diverged(kp),
                "same-count Post -> Signature FailedChild replay with differing row must diverge Post"
            );
            assert_eq!(s.ast.written_refs.subst_fail(ks).unwrap().reason, FailReason::CHILD);

            // 4. Memoised Signature-failed 1 -> 0 (no evidence) and 1 -> 2 (with evidence):
            //    `1 -> 0` finds and returns `Signature/e1`; `1 -> 2` commits `Signature/e2`
            //    delegating to `Signature/e1` without diverging `Signature/e1`.
            let sig_e1 = s.key_scope_open_deduction(ft).unwrap();
            s.key_scope_note_reach(sref(s, sig_e1.0), w1);
            s.key_scope_unresolved_or_poison(w1, sref(s, sig_e1.0));
            let kf1 = s
                .close_deduction_key(
                    sig_e1,
                    super::DeductionClose::Failed {
                        args: a_two_c,
                        step: DeductionStep::Signature,
                        explicit_count: 1,
                        index: 0,
                        reason: r1,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("Signature/e1 commits");

            let sig_e0 = s.key_scope_open_deduction(ft).unwrap();
            assert_eq!(
                s.close_deduction_key(
                    sig_e0,
                    super::DeductionClose::Failed {
                        args: a_two_c,
                        step: DeductionStep::Signature,
                        explicit_count: 0,
                        index: 0,
                        reason: r1,
                        reached: &[],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                ),
                Some(kf1),
                "1 -> 0 with no evidence must return Signature/e1"
            );
            assert!(!s.ast.written_refs.subst_diverged(kf1));

            let sig_e2 = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, sig_e2.0), row(w2, ft));
            let kf2 = s
                .close_deduction_key(
                    sig_e2,
                    super::DeductionClose::Failed {
                        args: a_two_c,
                        step: DeductionStep::Signature,
                        explicit_count: 2,
                        index: 0,
                        reason: r1,
                        reached: &[w2],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                )
                .expect("1 -> 2 commits Signature/e2");
            assert_ne!(kf2, kf1);
            assert!(!s.ast.written_refs.subst_diverged(kf1), "1 -> 2 must not diverge e1");
            assert_eq!(s.ast.written_refs.subst_key(kf2).outcome, SubstOutcome::Failed);
            assert_eq!(s.ast.written_refs.subst_fail(kf2).unwrap().reason, FailReason::CHILD);

            // 5. Pack arguments (`<Pack(int, char)>`): `1 -> 0` and `1 -> 2` both locate
            //    the committed `e1` key using flattened pack arity (2), without diverging it.
            let idpk1 = s.key_scope_open_deduction(ft_pack).unwrap();
            let _ = s.key_scope_push(sref(s, idpk1.0), row(w1, ft_pack));
            let kpk1 = s
                .close_deduction_key(
                    idpk1,
                    super::DeductionClose::Rejected {
                        args: a_pack,
                        step: DeductionStep::Post,
                        explicit_count: 1,
                        index: 0,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("pack Post/e1 commits");

            let idpk0 = s.key_scope_open_deduction(ft_pack).unwrap();
            assert_eq!(
                s.close_deduction_key(
                    idpk0,
                    super::DeductionClose::Rejected {
                        args: a_pack,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[],
                        stable: true,
                        memo_spec: Some(ft_pack),
                    },
                ),
                Some(kpk1),
                "pack 1 -> 0 must find e1"
            );

            let idpk2 = s.key_scope_open_deduction(ft_pack).unwrap();
            let _ = s.key_scope_push(sref(s, idpk2.0), row(w2, ft_pack));
            let kpk2 = s
                .close_deduction_key(
                    idpk2,
                    super::DeductionClose::Rejected {
                        args: a_pack,
                        step: DeductionStep::Post,
                        explicit_count: 2,
                        index: 0,
                        reached: &[w2],
                        stable: true,
                        memo_spec: Some(ft_pack),
                    },
                )
                .expect("pack 1 -> 2 commits e2");
            assert_ne!(kpk2, kpk1);
            assert!(!s.ast.written_refs.subst_diverged(kpk1));
            assert!(!s.ast.written_refs.subst_diverged(kpk2));
            assert!(s.ast.written_refs.subst_delegations(kpk2).contains(&SubstDelegation {
                kind: SubstKind::Deduction,
                template: ft_pack,
                args: a_pack,
                extra: DeductionExtra::new(DeductionStep::Post, 1, 0).encode(),
            }));

            // 6. Exact-identity outcome mismatch on memo replay must not fall back
            //    to another explicit_count key; it must mark the exact identity diverged.
            let id_mis = s.key_scope_open_deduction(ft).unwrap();
            assert_eq!(
                s.close_deduction_key(
                    id_mis,
                    super::DeductionClose::Failed {
                        args: a_two,
                        step: DeductionStep::Post,
                        explicit_count: 2,
                        index: 0,
                        reason: r1,
                        reached: &[],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                ),
                Some(k2)
            );
            assert!(
                s.ast.written_refs.subst_diverged(k2),
                "exact-identity outcome mismatch must mark k2 diverged"
            );
        });
    }

    /// WP-4732: `deduction_key_covers_occurrence` only lets a
    /// `SUBST_DEPENDENT` row lose its miss when a delegated `Failed`/`Rejected`
    /// `Deduction` key with the exact same `(template, canonical args)` — within
    /// depth 4 — binds the occurrence concretely. Pin negatives: wrong canonical
    /// args, wrong template, non-`Failed`/`Rejected` target (`Substituted`),
    /// past depth 4 (5 hops), no delegation, non-`Deduction` delegation, and
    /// missing `SUBST_DEPENDENT` row — each keeping its key miss AND its
    /// discarded-attempt `SpecMiss`.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "pins all four negative delegation-coverage cases plus depth-4 boundary"
    )]
    fn deduction_delegation_coverage_negatives_and_depth_limit() {
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, FailReason, SUBST_DEPENDENT, SubstAccountCommit,
            SubstDelegation, SubstFail, SubstKeyId, SubstOutcome,
        };

        let dep_row = |w: WrittenRefId| SubstRef {
            entry: w,
            entity: None,
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: SUBST_DEPENDENT,
            how: RefLookup::Unqualified,
        };

        let entry_at = |s: &mut Sema<'_, '_>, lo: u32| {
            s.ast
                .written_refs
                .push(WrittenRef {
                    range: Span::new(Loc::from_raw(lo), Loc::from_raw(lo + 1)),
                    entity: None,
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Expr,
                    flags: REF_DEPENDENT,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("on")
        };

        let check_discarded = |s: &mut Sema<'_, '_>,
                               ft: DeclId,
                               k: SubstKeyId,
                               w: WrittenRefId,
                               expect_miss: bool| {
            let before = s.ast.written_refs.spec_misses().len();
            let active = s.begin_written_substitution_attempt(ft, None);
            assert!(active, "attempt should activate");
            s.key_scopes.substitution_attempts.last_mut().unwrap().occurrences.push(w);
            let attempt = s.end_written_substitution_attempt(active);
            s.record_discarded_attempt(attempt, Some(k), None, false, false);
            let added = s.ast.written_refs.spec_misses().len() - before;
            assert_eq!(added, usize::from(expect_miss), "unexpected spec_miss delta for {k:?}");
        };

        with_sema(|s| {
            let ft = dummy_fn_template(s, 2);
            let ft_other = dummy_fn_template(s, 2);
            let w_args = entry_at(s, 10);
            let w_tmpl = entry_at(s, 20);
            let w_succ = entry_at(s, 30);
            let w_kind = entry_at(s, 40);
            let w_chain = entry_at(s, 50);
            let a_main = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::INT),
                TemplateArg::ty(kiln_ast::QualType::CHAR),
            ]);
            let a_other = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::CHAR),
                TemplateArg::ty(kiln_ast::QualType::INT),
            ]);
            let a_succ = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::INT),
                TemplateArg::ty(kiln_ast::QualType::INT),
            ]);
            let a_chain = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::LONG),
                TemplateArg::ty(kiln_ast::QualType::INT),
            ]);

            // Commit a concrete Rejected Deduction key on `(ft, a_other)` (wrong args).
            let id_other_args = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id_other_args.0), row(w_args, ft));
            let _k_other_args = s
                .close_deduction_key(
                    id_other_args,
                    super::DeductionClose::Rejected {
                        args: a_other,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[w_args],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("wrong-args target commits");

            // Commit a concrete Rejected Deduction key on `(ft_other, a_main)` (wrong template).
            let id_other_tmpl = s.key_scope_open_deduction(ft_other).unwrap();
            let _ = s.key_scope_push(sref(s, id_other_tmpl.0), row(w_tmpl, ft_other));
            let _k_other_tmpl = s
                .close_deduction_key(
                    id_other_tmpl,
                    super::DeductionClose::Rejected {
                        args: a_main,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[w_tmpl],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("wrong-template target commits");

            // Commit a concrete Substituted Deduction key on `(ft, a_succ)` (non-Failed/Rejected).
            let succ_extra = DeductionExtra::new(DeductionStep::Post, 0, 0).encode();
            let _k_succ = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Deduction,
                    SubstOutcome::Substituted,
                    ft,
                    a_succ,
                    succ_extra,
                    &[row(w_succ, ft)],
                    &[],
                    SubstAccountCommit {
                        unaccounted: 0,
                        foreign: 0,
                        misses: 0,
                        region_decl: None,
                        delegations: &[],
                        not_reached: &[],
                        after_failure: &[],
                        failure: None,
                        diverged: false,
                        reach_short: &[],
                    },
                )
                .expect("Substituted target commits");

            // Commit a concrete Failed Alias key on `(ft, a_main)` (wrong SubstKind).
            let _k_alias = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Alias,
                    SubstOutcome::Failed,
                    ft,
                    a_main,
                    0,
                    &[row(w_kind, ft)],
                    &[],
                    SubstAccountCommit {
                        unaccounted: 0,
                        foreign: 0,
                        misses: 0,
                        region_decl: None,
                        delegations: &[],
                        not_reached: &[],
                        after_failure: &[],
                        failure: Some(SubstFail {
                            entry: Some(w_kind),
                            child: SubstFail::NO_CHILD,
                            reason: FailReason::MISMATCH,
                        }),
                        diverged: false,
                        reach_short: &[],
                    },
                )
                .expect("Alias target commits");

            // Negative 1: wrong canonical args on delegated Deduction key keeps its miss.
            let id_neg_args = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id_neg_args.0), dep_row(w_args));
            s.key_scope_delegate_to(
                id_neg_args,
                SubstKind::Deduction,
                ft,
                a_other,
                DeductionExtra::new(DeductionStep::Post, 0, 0).encode(),
            );
            let k_neg_args = s
                .close_deduction_key(
                    id_neg_args,
                    super::DeductionClose::Rejected {
                        args: a_main,
                        step: DeductionStep::Post,
                        explicit_count: 1,
                        index: 0,
                        reached: &[w_args],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("neg-args commits");
            assert!(!super::deduction_key_covers_occurrence(
                &s.ast.written_refs,
                ft,
                a_main,
                s.ast.written_refs.subst_rows(k_neg_args),
                s.ast.written_refs.subst_delegations(k_neg_args),
                w_args,
            ));
            assert_eq!(s.ast.written_refs.subst_misses(k_neg_args), 1, "wrong args keeps miss");
            assert_eq!(s.ast.written_refs.subst_key(k_neg_args).unaccounted(), Some(1));
            check_discarded(s, ft, k_neg_args, w_args, true);

            // Negative 2: wrong template on delegated Deduction key keeps its miss.
            let id_neg_tmpl = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id_neg_tmpl.0), dep_row(w_tmpl));
            s.key_scope_delegate_to(
                id_neg_tmpl,
                SubstKind::Deduction,
                ft_other,
                a_main,
                DeductionExtra::new(DeductionStep::Post, 0, 0).encode(),
            );
            let k_neg_tmpl = s
                .close_deduction_key(
                    id_neg_tmpl,
                    super::DeductionClose::Rejected {
                        args: a_main,
                        step: DeductionStep::Post,
                        explicit_count: 2,
                        index: 0,
                        reached: &[w_tmpl],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("neg-template commits");
            assert!(!super::deduction_key_covers_occurrence(
                &s.ast.written_refs,
                ft,
                a_main,
                s.ast.written_refs.subst_rows(k_neg_tmpl),
                s.ast.written_refs.subst_delegations(k_neg_tmpl),
                w_tmpl,
            ));
            assert_eq!(s.ast.written_refs.subst_misses(k_neg_tmpl), 1, "wrong template keeps miss");
            assert_eq!(s.ast.written_refs.subst_key(k_neg_tmpl).unaccounted(), Some(1));
            check_discarded(s, ft, k_neg_tmpl, w_tmpl, true);

            // Negative 3: non-Failed/Rejected target (Substituted) with same (template, args) keeps its miss.
            let id_neg_succ = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id_neg_succ.0), dep_row(w_succ));
            s.key_scope_delegate_to(id_neg_succ, SubstKind::Deduction, ft, a_succ, succ_extra);
            let k_neg_succ = s
                .close_deduction_key(
                    id_neg_succ,
                    super::DeductionClose::Rejected {
                        args: a_succ,
                        step: DeductionStep::Post,
                        explicit_count: 1,
                        index: 0,
                        reached: &[w_succ],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("neg-substituted commits");
            assert!(!super::deduction_key_covers_occurrence(
                &s.ast.written_refs,
                ft,
                a_succ,
                s.ast.written_refs.subst_rows(k_neg_succ),
                s.ast.written_refs.subst_delegations(k_neg_succ),
                w_succ,
            ));
            assert_eq!(
                s.ast.written_refs.subst_misses(k_neg_succ),
                1,
                "Substituted target keeps miss"
            );
            assert_eq!(s.ast.written_refs.subst_key(k_neg_succ).unaccounted(), Some(1));
            check_discarded(s, ft, k_neg_succ, w_succ, true);

            // Negative 4: non-Deduction delegation (Alias) on same (template, args) keeps its miss.
            let id_neg_kind = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id_neg_kind.0), dep_row(w_kind));
            s.key_scope_delegate_to(id_neg_kind, SubstKind::Alias, ft, a_main, 0);
            let k_neg_kind = s
                .close_deduction_key(
                    id_neg_kind,
                    super::DeductionClose::Rejected {
                        args: a_main,
                        step: DeductionStep::Post,
                        explicit_count: 3,
                        index: 0,
                        reached: &[w_kind],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("neg-kind commits");
            assert!(!super::deduction_key_covers_occurrence(
                &s.ast.written_refs,
                ft,
                a_main,
                s.ast.written_refs.subst_rows(k_neg_kind),
                s.ast.written_refs.subst_delegations(k_neg_kind),
                w_kind,
            ));
            assert_eq!(s.ast.written_refs.subst_misses(k_neg_kind), 1, "Alias target keeps miss");
            assert_eq!(s.ast.written_refs.subst_key(k_neg_kind).unaccounted(), Some(1));
            check_discarded(s, ft, k_neg_kind, w_kind, true);

            // Depth boundary: build a chain d0 <- d1 <- d2 <- d3 <- d4 <- d5 on `(ft, a_chain)`.
            // Hops 1..=4 cover `w_chain` (0 misses, no SpecMiss); hop 5 (past depth 4) keeps its miss.
            let id_d0 = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id_d0.0), row(w_chain, ft));
            let _k_d0 = s
                .close_deduction_key(
                    id_d0,
                    super::DeductionClose::Rejected {
                        args: a_chain,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[w_chain],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("d0 commits");

            for hop in 1usize..=5 {
                let prev_extra = DeductionExtra::new(DeductionStep::Post, hop - 1, 0).encode();
                let id_hop = s.key_scope_open_deduction(ft).unwrap();
                let _ = s.key_scope_push(sref(s, id_hop.0), dep_row(w_chain));
                s.key_scope_delegate_to(id_hop, SubstKind::Deduction, ft, a_chain, prev_extra);
                let k_hop = s
                    .close_deduction_key(
                        id_hop,
                        super::DeductionClose::Rejected {
                            args: a_chain,
                            step: DeductionStep::Post,
                            explicit_count: hop,
                            index: 0,
                            reached: &[w_chain],
                            stable: true,
                            memo_spec: None,
                        },
                    )
                    .expect("chain hop commits");
                let should_cover = hop <= 4;
                assert_eq!(
                    super::deduction_key_covers_occurrence(
                        &s.ast.written_refs,
                        ft,
                        a_chain,
                        s.ast.written_refs.subst_rows(k_hop),
                        s.ast.written_refs.subst_delegations(k_hop),
                        w_chain,
                    ),
                    should_cover,
                    "hop={hop} coverage mismatch"
                );
                let expected_misses = u16::from(!should_cover);
                assert_eq!(
                    s.ast.written_refs.subst_misses(k_hop),
                    expected_misses,
                    "hop={hop} misses mismatch"
                );
                assert_eq!(
                    s.ast.written_refs.subst_key(k_hop).unaccounted(),
                    Some(expected_misses),
                    "hop={hop} unaccounted mismatch"
                );
                check_discarded(s, ft, k_hop, w_chain, !should_cover);
            }

            // Negative 5: a key without a `SUBST_DEPENDENT` row for `w_chain` is NOT covered
            // even when delegating to a same-`(template, args)` key that binds `w_chain`.
            let d0_deleg = [SubstDelegation {
                kind: SubstKind::Deduction,
                template: ft,
                args: a_chain,
                extra: DeductionExtra::new(DeductionStep::Post, 0, 0).encode(),
            }];
            assert!(!super::deduction_key_covers_occurrence(
                &s.ast.written_refs,
                ft,
                a_chain,
                &[],
                &d0_deleg,
                w_chain,
            ));
        });
    }

    /// WP-4732: same-`explicit_count` memo replay flags any added miss
    /// (`s.misses > existing_misses`, including `0 -> 1` and `1 -> 2` while
    /// preserving `1 -> 1`), and a different-`explicit_count` replay with no
    /// evidence and invalid scope yields `None` without diverging the earlier key.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "covers miss-increase (0->1, 1->1, 1->2) and invalid-scope no-key cases"
    )]
    fn deduction_memo_replay_miss_increase_and_invalid_scope_no_key() {
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::DeductionStep;

        with_sema(|s| {
            let ft = dummy_fn_template(s, 2);
            let w1 = entry(s);
            let a_zero = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::INT),
                TemplateArg::ty(kiln_ast::QualType::CHAR),
            ]);
            let a_one = s.ast.types.arg_list(&[
                TemplateArg::ty(kiln_ast::QualType::CHAR),
                TemplateArg::ty(kiln_ast::QualType::INT),
            ]);

            // Commit Post/e0 with 0 misses on `a_zero`.
            let id0 = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id0.0), row(w1, ft));
            let k0 = s
                .close_deduction_key(
                    id0,
                    super::DeductionClose::Rejected {
                        args: a_zero,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("k0 commits");
            assert_eq!(s.ast.written_refs.subst_misses(k0), 0);

            // Different-count replay with no evidence and invalid scope (`stable: false`)
            // yields `None` and does NOT mark `k0` diverged.
            let id_inv = s.key_scope_open_deduction(ft).unwrap();
            assert_eq!(
                s.close_deduction_key(
                    id_inv,
                    super::DeductionClose::Rejected {
                        args: a_zero,
                        step: DeductionStep::Post,
                        explicit_count: 1,
                        index: 0,
                        reached: &[],
                        stable: false,
                        memo_spec: Some(ft),
                    },
                ),
                None,
                "different-count no-evidence invalid-scope replay must yield None"
            );
            assert!(!s.ast.written_refs.subst_diverged(k0));

            // Same-count replay adding a miss (0 -> 1) marks `k0` diverged.
            let id0_miss = s.key_scope_open_deduction(ft).unwrap();
            s.key_scopes.scopes[id0_miss.0 as usize].misses = 1;
            assert_eq!(
                s.close_deduction_key(
                    id0_miss,
                    super::DeductionClose::Rejected {
                        args: a_zero,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                ),
                Some(k0)
            );
            assert!(s.ast.written_refs.subst_diverged(k0), "0 -> 1 miss must mark diverged");

            // Commit Post/e0 with 1 miss on `a_one`: replay with 1 miss stays clean,
            // replay with 2 misses (1 -> 2) marks diverged.
            let id1 = s.key_scope_open_deduction(ft).unwrap();
            let _ = s.key_scope_push(sref(s, id1.0), row(w1, ft));
            s.key_scopes.scopes[id1.0 as usize].misses = 1;
            let k1 = s
                .close_deduction_key(
                    id1,
                    super::DeductionClose::Rejected {
                        args: a_one,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[w1],
                        stable: true,
                        memo_spec: None,
                    },
                )
                .expect("k1 commits");
            assert_eq!(s.ast.written_refs.subst_misses(k1), 1);
            assert!(!s.ast.written_refs.subst_diverged(k1));

            let id1_same = s.key_scope_open_deduction(ft).unwrap();
            s.key_scopes.scopes[id1_same.0 as usize].misses = 1;
            assert_eq!(
                s.close_deduction_key(
                    id1_same,
                    super::DeductionClose::Rejected {
                        args: a_one,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                ),
                Some(k1)
            );
            assert!(!s.ast.written_refs.subst_diverged(k1), "1 -> 1 miss must not diverge");

            let id1_more = s.key_scope_open_deduction(ft).unwrap();
            s.key_scopes.scopes[id1_more.0 as usize].misses = 2;
            assert_eq!(
                s.close_deduction_key(
                    id1_more,
                    super::DeductionClose::Rejected {
                        args: a_one,
                        step: DeductionStep::Post,
                        explicit_count: 0,
                        index: 0,
                        reached: &[],
                        stable: true,
                        memo_spec: Some(ft),
                    },
                ),
                Some(k1)
            );
            assert!(s.ast.written_refs.subst_diverged(k1), "1 -> 2 miss must mark diverged");
        });
    }

    /// WP-4665: `Skip` repeats across all non-deduction key kinds mark the
    /// committed key `diverged` on uncovered bindings, canonical root changes,
    /// `Satisfaction` outcome flips, or `PartialMatch` deduced-arg changes,
    /// while matching repeats stay clean; shadow repeats in verify mode never
    /// increment `not_completed` even if poisoned and mark both `diverged` and
    /// uncovered `Twin` rows.
    #[test]
    #[allow(clippy::too_many_lines, reason = "covers all 5 concrete key kinds and shadow repeat")]
    fn skip_binding_and_root_divergence_across_concrete_kinds() {
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            RegionPart, RegionSpan, RootSlot, SpecRef, SpecUnkeyedKind, SubstOutcome,
        };

        // 1. Concrete `Skip` repeat binding divergence for all 5 non-deduction kinds.
        for (kind, part) in [
            (SubstKind::Alias, RegionPart::AliasType),
            (SubstKind::DefaultArg, RegionPart::DefaultArg),
            (SubstKind::NttpType, RegionPart::NttpType),
            (SubstKind::Satisfaction, RegionPart::Constraint),
            (SubstKind::PartialMatch, RegionPart::Args),
        ] {
            with_sema(|s| {
                let t = s.ast.tu;
                let w = entry(s);
                let lo = w.index() as u32;
                s.ast
                    .written_refs
                    .set_subst_region(t, &[RegionSpan { lo, hi: lo + 1, part, index: 0 }]);
                let args = s.ast.types.arg_list(&[]);
                let extra = if matches!(kind, SubstKind::DefaultArg | SubstKind::NttpType) {
                    t.raw()
                } else {
                    0
                };
                let payload = (kind == SubstKind::PartialMatch).then_some(args);
                let first = s.key_scope_open(kind, t, args, extra, payload).unwrap();
                s.key_scope_push(sref(s, first.0), row(w, t)).unwrap();
                let key = s.key_scope_close(first, true).expect("first commits");
                assert!(!s.ast.written_refs.subst_diverged(key));
                assert_eq!(s.ast.written_refs.subst_key(key).unaccounted(), Some(0));

                // Matching binding on Skip repeat does NOT diverge.
                assert!(s.push_inst_frame(FrameKind::AliasTemplate, t, t, Loc::INVALID));
                let same = s.key_scope_open(kind, t, args, extra, payload).unwrap();
                assert_eq!(s.key_scopes.scopes[same.0 as usize].mode, KeyMode::Skip);
                s.note_skip_uncovered_binding(w, Some(t), None, false);
                assert_eq!(s.key_scope_close(same, true), None);
                s.pop_inst_frame();
                assert!(!s.ast.written_refs.subst_diverged(key), "{kind:?} matching repeat");

                // Uncovered binding on Skip repeat marks diverged.
                assert!(s.push_inst_frame(FrameKind::AliasTemplate, t, t, Loc::INVALID));
                let diff = s.key_scope_open(kind, t, args, extra, payload).unwrap();
                s.note_skip_uncovered_binding(w, Some(t), Some(t), false);
                assert_eq!(s.key_scope_close(diff, true), None);
                s.pop_inst_frame();
                assert!(s.ast.written_refs.subst_diverged(key), "{kind:?} differing repeat");
                assert_eq!(s.ast.written_refs.subst_key(key).unaccounted(), Some(1));
            });
        }

        // 2. Satisfaction outcome flip (Unsatisfied -> Substituted) marks diverged.
        with_sema(|s| {
            let t = s.ast.tu;
            let args = s.ast.types.arg_list(&[]);
            let first = s.key_scope_open(SubstKind::Satisfaction, t, args, 0, None).unwrap();
            let key = s
                .key_scope_close_as(first, true, SubstOutcome::Unsatisfied)
                .expect("unsatisfied commits");
            assert!(!s.ast.written_refs.subst_diverged(key));

            let repeat = s.key_scope_open(SubstKind::Satisfaction, t, args, 0, None).unwrap();
            assert_eq!(s.key_scope_close_as(repeat, true, SubstOutcome::Substituted), None);
            assert!(s.ast.written_refs.subst_diverged(key));
        });

        // 3. PartialMatch deduced-arg divergence & Alias/DefaultArg canonical root divergence.
        with_sema(|s| {
            let t = s.ast.tu;
            let int_ty = kiln_ast::QualType::unqual(kiln_ast::TypeId::INT);
            let char_ty = kiln_ast::QualType::unqual(kiln_ast::TypeId::CHAR);
            let a_int = s.ast.types.arg_list(&[TemplateArg::ty(int_ty)]);
            let a_char = s.ast.types.arg_list(&[TemplateArg::ty(char_ty)]);

            // PartialMatch deduced payload change.
            let p1 = s.key_scope_open(SubstKind::PartialMatch, t, a_int, 0, Some(a_int)).unwrap();
            let pk = s.key_scope_close(p1, true).unwrap();
            let p2 = s.key_scope_open(SubstKind::PartialMatch, t, a_int, 0, Some(a_char)).unwrap();
            assert_eq!(s.key_scope_close(p2, true), None);
            assert!(s.ast.written_refs.subst_diverged(pk));

            // Alias canonical type root change.
            let al1 = s.key_scope_open(SubstKind::Alias, t, a_int, 0, None).unwrap();
            s.key_scope_set_root(al1, &[RootSlot::ty(int_ty)]);
            let alk = s.key_scope_close(al1, true).unwrap();
            let al2 = s.key_scope_open(SubstKind::Alias, t, a_int, 0, None).unwrap();
            s.check_skip_root_type(al2, int_ty);
            assert_eq!(s.key_scope_close(al2, true), None);
            assert!(!s.ast.written_refs.subst_diverged(alk));
            let al3 = s.key_scope_open(SubstKind::Alias, t, a_int, 0, None).unwrap();
            s.check_skip_root_type(al3, char_ty);
            assert_eq!(s.key_scope_close(al3, true), None);
            assert!(s.ast.written_refs.subst_diverged(alk));

            // DefaultArg canonical args root change.
            let d1 = s.key_scope_open(SubstKind::DefaultArg, t, a_int, t.raw(), None).unwrap();
            s.key_scope_set_root(d1, &[RootSlot::args(a_int)]);
            let dk = s.key_scope_close(d1, true).unwrap();
            let d2 = s.key_scope_open(SubstKind::DefaultArg, t, a_int, t.raw(), None).unwrap();
            s.check_skip_root_args(d2, a_char);
            assert_eq!(s.key_scope_close(d2, true), None);
            assert!(s.ast.written_refs.subst_diverged(dk));
        });

        // 4. Shadow repeat in verify mode: marks both `diverged` and uncovered
        //    ordinary `Twin`, and when poisoned does not increment `not_completed`.
        with_sema(|s| {
            s.set_verify_written_substitutions(true);
            let t = s.ast.tu;
            let w = entry(s);
            let lo = w.index() as u32;
            s.ast.written_refs.set_subst_region(
                t,
                &[RegionSpan { lo, hi: lo + 1, part: RegionPart::DefaultArg, index: 0 }],
            );
            let param = s.ast.types.canon_template_type_parm(0, 0, false);
            let args = s.ast.types.arg_list(&[TemplateArg::ty(kiln_ast::QualType::unqual(param))]);
            let first = s.key_scope_open(SubstKind::DefaultArg, t, args, t.raw(), None).unwrap();
            s.key_scope_push(sref(s, first.0), row(w, t)).unwrap();
            let key = s.key_scope_close(first, true).expect("first commits");
            let nc_before = s.ast.written_refs.subst_not_completed(SubstKind::DefaultArg);

            let repeat = s.key_scope_open(SubstKind::DefaultArg, t, args, t.raw(), None).unwrap();
            assert!(s.key_scope_records(repeat));
            let binding = SubstRef { found: Some(t), ..row(w, t) };
            s.key_scope_push(sref(s, repeat.0), binding).unwrap();
            let covered_spec = s.ast.written_refs.push_spec(SpecRef {
                entry: w,
                spec: t,
                entity: Some(t),
                found: None,
                adl: None,
                routes: None,
                udir: None,
                naming_class: None,
                flags: 0,
                how: RefLookup::Unqualified,
                unkeyed: 0,
            });
            let uncovered_spec = s.ast.written_refs.push_spec(SpecRef {
                entry: w,
                spec: t,
                entity: Some(t),
                found: Some(t),
                adl: None,
                routes: None,
                udir: None,
                naming_class: None,
                flags: 0,
                how: RefLookup::Adl,
                unkeyed: 0,
            });
            s.key_scopes.scopes[repeat.0 as usize].events.extend([
                super::ScopeEvent::Twin(covered_spec, SpecUnkeyedKind::DefaultArg),
                super::ScopeEvent::Twin(uncovered_spec, SpecUnkeyedKind::DefaultArg),
            ]);
            s.key_scope_poison(sref(s, repeat.0));
            assert_eq!(s.key_scope_close(repeat, true), None);
            assert!(s.ast.written_refs.subst_diverged(key));
            assert_eq!(s.ast.written_refs.subst_not_completed(SubstKind::DefaultArg), nc_before);
            assert!(
                !s.ast.written_refs.spec(covered_spec).was_unkeyed(SpecUnkeyedKind::DefaultArg)
            );
            assert!(
                s.ast.written_refs.spec(uncovered_spec).was_unkeyed(SpecUnkeyedKind::DefaultArg)
            );
        });
    }

    /// WP-4670 PR 5: verifier checks failure-point presence/bounds,
    /// `after_failure` ordering, reached-occurrence coverage (keyed row or
    /// `SpecMiss`), and absence of spurious `SpecMiss` rows on covered
    /// occurrences while allowing justified misses from withheld/non-attempt
    /// paths.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "covers PR5 failure-point, after-failure, and attempt-evidence checks"
    )]
    fn verifier_checks_failed_key_invariants_and_attempt_evidence() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, FailReason, REF_UNRESOLVED, RegionPart, RegionSpan,
            SubstAccountCommit, SubstFail, SubstOutcome,
        };
        use kiln_diag::DiagId;

        let add_dep = |s: &mut Sema<'_, '_>, range: Span| {
            s.ast
                .written_refs
                .push(WrittenRef {
                    range,
                    entity: None,
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Type,
                    flags: REF_DEPENDENT,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("on")
        };

        // 1. Non-Deduction Failed key without SubstFail, invalid CHILD child
        //    index, and invalid after_failure entry (<= fail.entry) all report
        //    drv_verify_written_refs.
        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("t.cpp", "a b c d".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let span = |a, b| Span::new(lo(a), lo(b));
            let tu = s.ast.tu;
            let w0 = add_dep(s, span(0, 1));
            let w1 = add_dep(s, span(2, 3));
            let w2 = add_dep(s, span(4, 5));
            s.ast.written_refs.set_subst_region(
                tu,
                &[RegionSpan {
                    lo: w0.index() as u32,
                    hi: w2.index() as u32 + 1,
                    part: RegionPart::AliasType,
                    index: 0,
                }],
            );
            let a_long = s.ast.types.arg_list(&[TemplateArg::ty(QualType::LONG)]);
            let a_char = s.ast.types.arg_list(&[TemplateArg::ty(QualType::CHAR)]);

            // Invalid CHILD failure point (child out of bounds).
            let _ = s.ast.written_refs.commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Failed,
                tu,
                a_long,
                0,
                &[],
                &[],
                SubstAccountCommit {
                    unaccounted: 3,
                    failure: Some(SubstFail { entry: None, child: 0, reason: FailReason::CHILD }),
                    ..SubstAccountCommit::default()
                },
            );
            // Invalid after_failure entry (`w0` precedes `fail.entry = w1`).
            let _ = s.ast.written_refs.commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Failed,
                tu,
                a_char,
                0,
                &[SubstRef {
                    entry: w1,
                    entity: None,
                    found: None,
                    adl: None,
                    routes: None,
                    udir: None,
                    naming_class: None,
                    flags: REF_UNRESOLVED,
                    how: RefLookup::None,
                }],
                &[],
                SubstAccountCommit {
                    unaccounted: 1,
                    after_failure: &[w0],
                    failure: Some(SubstFail {
                        entry: Some(w1),
                        child: SubstFail::NO_CHILD,
                        reason: FailReason::MISMATCH,
                    }),
                    ..SubstAccountCommit::default()
                },
            );

            s.report_written_ref_faults();
            let diags = sink.take();
            assert!(diags.iter().all(|d| d.id == Some(DiagId::drv_verify_written_refs)));
            assert!(
                diags.iter().any(|d| d.message.contains("invalid CHILD failure point")),
                "expected invalid CHILD fault: {diags:?}"
            );
            assert!(
                diags.iter().any(|d| d.message.contains("invalid after-failure entry")),
                "expected invalid after-failure fault: {diags:?}"
            );
        });

        // 2. Check 2 (uncovered occurrence without SpecMiss) and Check 3
        //    (spurious SpecMiss at covered occurrence, vs allowed when also
        //    reached by an uncovered attempt or non-attempt miss).
        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("u.cpp", "x y z".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let span = |a, b| Span::new(lo(a), lo(b));
            let tu = s.ast.tu;
            let w0 = add_dep(s, span(0, 1));
            let w1 = add_dep(s, span(2, 3));
            let a_int = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            s.set_verify_written_substitutions(true);

            let k = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Deduction,
                    SubstOutcome::Failed,
                    tu,
                    a_int,
                    DeductionExtra::new(DeductionStep::Signature, 0, 0).encode(),
                    &[SubstRef {
                        entry: w0,
                        entity: None,
                        found: None,
                        adl: None,
                        routes: None,
                        udir: None,
                        naming_class: None,
                        flags: REF_UNRESOLVED,
                        how: RefLookup::None,
                    }],
                    &[],
                    SubstAccountCommit {
                        unaccounted: 0,
                        failure: Some(SubstFail {
                            entry: Some(w0),
                            child: SubstFail::NO_CHILD,
                            reason: FailReason::MISMATCH,
                        }),
                        ..SubstAccountCommit::default()
                    },
                )
                .unwrap();
            s.ast.link_attempt(
                kiln_ast::written_refs::SelectionPlace::Written(w0),
                k,
                kiln_ast::written_refs::AttemptOwner::Unit,
            );

            // Uncovered w1 without SpecMiss -> Check 2 fault.
            s.key_scopes.failed_attempts.as_mut().unwrap().push(super::FailedAttemptCheck {
                owner: tu,
                key: Some(k),
                occurrences: vec![w0, w1],
                covered: Vec::new(),
                missed_locs: Vec::new(),
                carried_bound_quals: Vec::new(),
                carried_lookups: Vec::new(),
            });
            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 1, "expected Check 2 fault: {diags:?}");
            assert!(diags[0].message.contains("neither a covering keyed row nor a SpecMiss"));

            // Add SpecMiss for w1 (needed) AND spurious SpecMiss for w0 (covered) -> Check 3 fault.
            s.ast.written_refs.note_spec_miss(SpecMiss {
                spec: tu,
                at: lo(2),
                frame: SpecMissFrame::DiscardedNoKey,
            });
            s.ast.written_refs.note_spec_miss(SpecMiss {
                spec: tu,
                at: lo(0),
                frame: SpecMissFrame::DiscardedNoKey,
            });
            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 1, "expected Check 3 fault: {diags:?}");
            assert!(diags[0].message.contains("spurious SpecMiss"));

            // Once a second withheld attempt also hits w0, the SpecMiss at w0 is justified.
            s.key_scopes.failed_attempts.as_mut().unwrap().push(super::FailedAttemptCheck {
                owner: tu,
                key: None,
                occurrences: vec![w0],
                covered: Vec::new(),
                missed_locs: Vec::new(),
                carried_bound_quals: Vec::new(),
                carried_lookups: Vec::new(),
            });
            s.report_written_ref_faults();
            assert!(sink.take().is_empty(), "justified SpecMiss must pass");
        });

        // Check 4 (F6): a bound qualifier carried during a still-dependent step
        // must be covered by a concrete row if the key claims unaccounted=0.
        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("f6.cpp", "a b c".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let span = |a, b| Span::new(lo(a), lo(b));
            let tu = s.ast.tu;
            let w0 = add_dep(s, span(0, 1));
            let w1 = add_dep(s, span(2, 3));
            let a_int = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            s.set_verify_written_substitutions(true);

            let k_dep = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Deduction,
                    SubstOutcome::Rejected,
                    tu,
                    a_int,
                    DeductionExtra::try_new(DeductionStep::Deduce, 1, 0).unwrap().encode(),
                    &[SubstRef {
                        entry: w1,
                        entity: None,
                        found: None,
                        adl: None,
                        routes: None,
                        udir: None,
                        naming_class: None,
                        flags: kiln_ast::written_refs::SUBST_DEPENDENT,
                        how: RefLookup::None,
                    }],
                    &[],
                    SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                )
                .unwrap();
            s.ast.link_attempt(
                kiln_ast::written_refs::SelectionPlace::Written(w0),
                k_dep,
                kiln_ast::written_refs::AttemptOwner::Unit,
            );
            s.key_scopes.failed_attempts.as_mut().unwrap().push(super::FailedAttemptCheck {
                owner: tu,
                key: Some(k_dep),
                occurrences: Vec::new(),
                covered: Vec::new(),
                missed_locs: Vec::new(),
                carried_bound_quals: vec![w0],
                carried_lookups: Vec::new(),
            });
            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 1, "expected F6 bound-qualifier fault: {diags:?}");
            assert!(diags[0].message.contains("has no covering row under complete key"));
        });

        // Check 5 (F7): dropping a still-dependent carry when bound > recorded,
        // or keeping it under a complete key without a covering row, must fault.
        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("f7.cpp", "a b c".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let span = |a, b| Span::new(lo(a), lo(b));
            let tu = s.ast.tu;
            let w0 = add_dep(s, span(0, 1));
            let w1 = add_dep(s, span(2, 3));
            let a_int = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            s.set_verify_written_substitutions(true);

            let k_dep = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Deduction,
                    SubstOutcome::Rejected,
                    tu,
                    a_int,
                    DeductionExtra::try_new(DeductionStep::Deduce, 1, 0).unwrap().encode(),
                    &[SubstRef {
                        entry: w0,
                        entity: None,
                        found: None,
                        adl: None,
                        routes: None,
                        udir: None,
                        naming_class: None,
                        flags: kiln_ast::written_refs::SUBST_DEPENDENT,
                        how: RefLookup::None,
                    }],
                    &[],
                    SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                )
                .unwrap();
            s.ast.link_attempt(
                kiln_ast::written_refs::SelectionPlace::Written(w0),
                k_dep,
                kiln_ast::written_refs::AttemptOwner::Unit,
            );
            s.key_scopes.failed_attempts.as_mut().unwrap().push(super::FailedAttemptCheck {
                owner: tu,
                key: Some(k_dep),
                occurrences: Vec::new(),
                covered: Vec::new(),
                missed_locs: Vec::new(),
                carried_bound_quals: Vec::new(),
                carried_lookups: vec![
                    super::CarriedLookupCheck { entry: w0, node_id: 1, bound: 2, recorded: 1 },
                    super::CarriedLookupCheck { entry: w1, node_id: 2, bound: 2, recorded: 1 },
                ],
            });
            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 2, "expected 2 F7 carry-count faults: {diags:?}");
            assert!(
                diags.iter().all(|d| d
                    .message
                    .contains("had 1 own unrecorded bound lookup(s) (2 bound, 1 recorded, 0 child-verified) under complete key")),
                "{diags:?}"
            );
        });
    }

    /// WP-4761 (F8, `[over.ref]/1`, `[temp.deduct.general]/8`): two sibling
    /// still-dependent carries sharing one AST node (e.g. a member template
    /// name and its overloaded `->`) both stay reached independently;
    /// `recorded_lookups` is never inflated by a deficit, and `charged_lookups`
    /// settles only in `finish_carry_node`.
    #[test]
    fn sibling_carries_keep_charged_separate_from_recorded() {
        use kiln_ast::written_refs::{REF_DEPENDENT, RefLookup, RefQualifier, RefRole, WrittenRef};
        use kiln_source::Span;

        with_diagnostics(|s, _| {
            let f = s.diags.sm().add_virtual("f8.cpp", "p->tm".to_owned()).unwrap();
            let span = |a, b| Span::new(s.diags.sm().loc(f, a), s.diags.sm().loc(f, b));
            let mut add = |range| {
                s.ast
                    .written_refs
                    .push(WrittenRef {
                        range,
                        entity: None,
                        found: None,
                        enclosing: None,
                        qualifier: RefQualifier::NONE,
                        role: RefRole::Expr,
                        flags: REF_DEPENDENT,
                        extra_flags: 0,
                        how: RefLookup::None,
                    })
                    .expect("on")
            };
            let (w_tm, w_arrow) = (add(span(3, 5)), add(span(1, 3)));
            s.push_test_written_attempt(s.ast.tu);
            let mark = s.attempt_carry_mark();
            s.note_attempt_bound_lookup();
            s.note_attempt_bound_lookup();
            let k_tm = s.finish_still_dependent_carry(w_tm, mark);
            let k_arrow = s.finish_still_dependent_carry(w_arrow, mark);
            assert!(k_tm && k_arrow, "both siblings must stay reached independently");
            s.finish_carry_node(mark, k_tm || k_arrow);
            assert!(
                !s.finish_still_dependent_carry(w_tm, mark),
                "child deficit settled on charged"
            );
            let attempt = s.key_scopes.substitution_attempts.pop().unwrap();
            assert_eq!((attempt.recorded_lookups, attempt.charged_lookups), (0, 2));
        });
    }

    /// WP-4761 (F1): `CarriedLookupCheck::recorded` is computed strictly from
    /// the row store (`KeyScope::rows` + committed `WrittenRefs` rows), so even
    /// if `recorded_lookups` or `charged_lookups` is inflated to match `bound`,
    /// Check 5 still observes the true unrecorded row-store count and faults.
    #[test]
    fn carry_check_reads_row_store_ignoring_inflated_recorded_lookups() {
        use kiln_ast::written_refs::{REF_DEPENDENT, RefLookup, RefQualifier, RefRole, WrittenRef};
        use kiln_source::Span;

        with_diagnostics(|s, _| {
            let f = s.diags.sm().add_virtual("f1store.cpp", "p->tm".to_owned()).unwrap();
            let span = |a, b| Span::new(s.diags.sm().loc(f, a), s.diags.sm().loc(f, b));
            let ft = dummy_fn_template(s, 1);
            let w_arrow = s
                .ast
                .written_refs
                .push(WrittenRef {
                    range: span(1, 3),
                    entity: None,
                    found: None,
                    enclosing: Some(ft),
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Expr,
                    flags: REF_DEPENDENT,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("on");
            s.set_verify_written_substitutions(true);
            s.push_test_written_attempt(ft);
            let mark = s.attempt_carry_mark();
            s.note_attempt_bound_lookup();
            s.note_attempt_bound_lookup();
            // Simulate Mutation A + Mutation B inflating both drop-decision
            // counters without pushing any concrete row into the row store.
            let attempt = s.key_scopes.substitution_attempts.last_mut().unwrap();
            attempt.recorded_lookups = 2;
            attempt.charged_lookups = 2;
            let _ = s.finish_still_dependent_carry(w_arrow, mark);
            let attempt = s.key_scopes.substitution_attempts.pop().unwrap();
            assert_eq!(attempt.carried_lookups.len(), 1);
            assert_eq!(attempt.carried_lookups[0].bound, 2);
            assert_eq!(
                attempt.carried_lookups[0].recorded, 0,
                "Check 5 must ignore inflated recorded_lookups/charged_lookups"
            );
        });
    }

    /// WP-4761 (F1/F8, `[over.ref]/1`, `[temp.deduct.general]/8`): Check 5
    /// validates carried lookups solely from per-node `(bound, recorded)` and
    /// actual `WrittenRefs` (`subst_rows` / `spec_misses`), never consulting
    /// `charged_lookups` or `kept_reached`: a dropped sibling carry (`w_arrow`,
    /// sharing `node_id = 2` with `w_tm`) faults when it has no `SpecMiss`,
    /// whereas an enclosing parent carry (`w_comma`, `node_id = 1`) passes once
    /// its strictly nested child (`node_id = 2`) has verified misses.
    #[test]
    #[allow(clippy::too_many_lines, reason = "unit test for verifier sibling-carry check")]
    fn verifier_catches_dropped_sibling_carry() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, REF_DEPENDENT, RefLookup, RefQualifier, RefRole,
            SUBST_DEPENDENT, SelectionPlace, SpecMiss, SubstAccountCommit, SubstOutcome, SubstRef,
            WrittenRef,
        };
        use kiln_source::Span;

        let dep_row = |entry| SubstRef {
            entry,
            entity: None,
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: SUBST_DEPENDENT,
            how: RefLookup::None,
        };
        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("f8v.cpp", "p->tm,u".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let mut add = |a, b| {
                s.ast
                    .written_refs
                    .push(WrittenRef {
                        range: Span::new(lo(a), lo(b)),
                        entity: None,
                        found: None,
                        enclosing: None,
                        qualifier: RefQualifier::NONE,
                        role: RefRole::Expr,
                        flags: REF_DEPENDENT,
                        extra_flags: 0,
                        how: RefLookup::None,
                    })
                    .expect("on")
            };
            let tu = s.ast.tu;
            let (w_tm, w_arrow, w_comma) = (add(3, 5), add(1, 3), add(5, 6));
            let a_int = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            s.set_verify_written_substitutions(true);
            let extra = DeductionExtra::try_new(DeductionStep::Deduce, 1, 0).unwrap().encode();
            let k_dep = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Deduction,
                    SubstOutcome::Rejected,
                    tu,
                    a_int,
                    extra,
                    &[dep_row(w_tm), dep_row(w_arrow), dep_row(w_comma)],
                    &[],
                    SubstAccountCommit {
                        unaccounted: 1,
                        misses: 1,
                        ..SubstAccountCommit::default()
                    },
                )
                .unwrap();
            s.ast.link_attempt(
                SelectionPlace::Written(w_tm),
                k_dep,
                kiln_ast::written_refs::AttemptOwner::Unit,
            );
            s.ast.written_refs.note_spec_miss(SpecMiss {
                spec: tu,
                at: lo(3),
                frame: SpecMissFrame::DiscardedNoKey,
            });
            let checks = vec![
                super::CarriedLookupCheck { entry: w_tm, node_id: 2, bound: 3, recorded: 1 },
                super::CarriedLookupCheck { entry: w_arrow, node_id: 2, bound: 3, recorded: 1 },
                super::CarriedLookupCheck { entry: w_comma, node_id: 1, bound: 3, recorded: 1 },
            ];
            s.key_scopes.failed_attempts.as_mut().unwrap().push(super::FailedAttemptCheck {
                owner: tu,
                key: Some(k_dep),
                occurrences: vec![w_tm],
                covered: Vec::new(),
                missed_locs: Vec::new(),
                carried_bound_quals: Vec::new(),
                carried_lookups: checks.clone(),
            });
            s.report_written_ref_faults();
            let diags = sink.take();
            assert!(
                diags.iter().any(|d| d
                    .message
                    .contains(&format!("still-dependent carry occurrence {} of", w_arrow.index()))
                    && d.message.contains("with no covering row or SpecMiss")),
                "expected fault for dropped sibling w_arrow: {diags:?}"
            );
            // Once w_arrow also has a SpecMiss, node 2 verifies and excuses parent w_comma.
            s.ast.written_refs.note_spec_miss(SpecMiss {
                spec: tu,
                at: lo(1),
                frame: SpecMissFrame::DiscardedNoKey,
            });
            s.report_written_ref_faults();
            let diags = sink.take();
            assert!(diags.is_empty(), "verified child node must excuse parent: {diags:?}");
        });
    }

    /// WP-4790: every committed `Deduction` or `PartialMatch` key must be linked
    /// to at least one live selection place; an unlinked key faults under
    /// `KILN_VERIFY_WRITTEN_REFS=1`, and linking it clears the fault.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "unit test covering verifier attempt-link completeness and owner mismatch"
    )]
    fn verifier_checks_selection_place_attempt_completeness() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, RefLookup, RefQualifier, RefRole, SelectionPlace,
            SubstAccountCommit, SubstOutcome, WrittenRef,
        };
        use kiln_source::Span;

        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("place.cpp", "f(x)".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let tu = s.ast.tu;
            let w0 = s
                .ast
                .written_refs
                .push(WrittenRef {
                    range: Span::new(lo(0), lo(1)),
                    entity: Some(tu),
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Expr,
                    flags: 0,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("on");
            let a_int = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            let extra = DeductionExtra::new(DeductionStep::Signature, 0, 0).encode();
            let k_ded = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Deduction,
                    SubstOutcome::Rejected,
                    tu,
                    a_int,
                    extra,
                    &[],
                    &[],
                    SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                )
                .unwrap();
            let k_pm = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::PartialMatch,
                    SubstOutcome::Substituted,
                    tu,
                    a_int,
                    0,
                    &[],
                    &[],
                    SubstAccountCommit::default(),
                )
                .unwrap();

            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 2, "expected 2 unlinked-key faults: {diags:?}");
            assert!(
                diags.iter().all(|d| d.message.contains("has no linked selection place")),
                "{diags:?}"
            );

            assert!(s.ast.link_attempt(
                SelectionPlace::Written(w0),
                k_ded,
                kiln_ast::written_refs::AttemptOwner::Unit,
            ));
            assert!(s.ast.link_attempt(
                SelectionPlace::Written(w0),
                k_pm,
                kiln_ast::written_refs::AttemptOwner::Unit,
            ));
            s.report_written_ref_faults();
            let diags = sink.take();
            assert!(diags.is_empty(), "linked keys must pass verifier: {diags:?}");

            // §5 Case 19: linking a Unit place (`Written`) to a key owned by
            // `Entity(E)` must be rejected by the sink, mark `PLACE_INCOMPLETE`,
            // and make the verifier fail.
            let k_ent = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Deduction,
                    SubstOutcome::Rejected,
                    tu,
                    a_int,
                    DeductionExtra::new(DeductionStep::Deduce, 0, 0).encode(),
                    &[],
                    &[],
                    SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                )
                .unwrap();
            assert!(!s.ast.link_attempt(
                SelectionPlace::Written(w0),
                k_ent,
                kiln_ast::written_refs::AttemptOwner::Entity { entity: tu, synth_class: None },
            ));
            assert_eq!(
                s.ast.written_refs.subst_place_incomplete(k_ent),
                Some(kiln_ast::written_refs::PlaceIncomplete::Unplaced)
            );
            s.report_written_ref_faults();
            let diags = sink.take();
            assert!(
                diags.iter().any(|d| d.message.contains("rejected by sink"))
                    && diags.iter().any(|d| d.message.contains("PLACE_INCOMPLETE")),
                "expected verifier to fail on rejected owner-mismatch link: {diags:?}"
            );
        });
    }

    /// WP-4790 D6 (test 33): an attempt carries its note-time home across
    /// attach, propagate, and stash/take; only a keyless key-scope close may
    /// restamp it to the enclosing home.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "unit test covering note-time home stamps across attach, propagate, stash/take, and keyless close"
    )]
    fn noted_attempt_carries_home_and_rehome_only_on_keyless_close() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, PlaceIncomplete, RefLookup, RefQualifier, RefRole,
            SelectionPlace, SubstAccountCommit, SubstKeyId, SubstOutcome, WrittenRef,
        };
        use kiln_source::Span;

        use crate::templ::stack::FrameKind;

        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("d6.cpp", "f(x)".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let tu = s.ast.tu;
            let w0 = s
                .ast
                .written_refs
                .push(WrittenRef {
                    range: Span::new(lo(0), lo(1)),
                    entity: Some(tu),
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Expr,
                    flags: 0,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("on");
            let unit_place = SelectionPlace::Written(w0);
            let unit_perf = crate::performer::Performer::written_expr(w0, lo(0));
            let commit_ded = |s: &mut Sema<'_, '_>, ty: QualType| {
                let args = s.ast.types.arg_list(&[TemplateArg::ty(ty)]);
                s.ast
                    .written_refs
                    .commit_subst_with_account(
                        SubstKind::Deduction,
                        SubstOutcome::Rejected,
                        tu,
                        args,
                        DeductionExtra::new(DeductionStep::Deduce, 0, 0).encode(),
                        &[],
                        &[],
                        SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                    )
                    .unwrap()
            };
            let k_attach = commit_ded(s, QualType::INT);
            let k_prop = commit_ded(s, QualType::LONG);
            let k_stash = commit_ded(s, QualType::FLOAT);
            let k_rehome = commit_ded(s, QualType::DOUBLE);

            let stamp_in_entity = |s: &mut Sema<'_, '_>, k: SubstKeyId| {
                assert!(s.push_inst_frame(FrameKind::FunctionSpec, tu, tu, lo(0)));
                assert!(s.push_attempt_collector());
                s.note_selection_attempt_key(k);
                let buf = s.pop_attempt_collector();
                s.pop_inst_frame();
                buf
            };

            // (a) Stamp under an entity frame, pop frame, attach to Unit Written place -> rejected.
            let buf_a = stamp_in_entity(s, k_attach);
            s.attach_selection_attempts(unit_perf, buf_a);
            assert_eq!(s.ast.written_refs.rejected_attempt_links().len(), 1);
            assert_eq!(
                s.ast.written_refs.subst_place_incomplete(k_attach),
                Some(PlaceIncomplete::Unplaced)
            );
            assert!(s.ast.written_refs.subst_attempt_places(k_attach).is_empty());

            // (b) Stamp under an entity frame, pop frame, propagate into Unit collector, attach -> rejected.
            let buf_b = stamp_in_entity(s, k_prop);
            assert!(s.push_attempt_collector());
            s.propagate_selection_attempts(buf_b);
            let unit_buf_b = s.pop_attempt_collector();
            s.attach_selection_attempts(unit_perf, unit_buf_b);
            assert_eq!(s.ast.written_refs.rejected_attempt_links().len(), 2);
            assert_eq!(
                s.ast.written_refs.subst_place_incomplete(k_prop),
                Some(PlaceIncomplete::Unplaced)
            );
            assert!(s.ast.written_refs.subst_attempt_places(k_prop).is_empty());

            // (c) Stamp under an entity frame, pop frame, stash on expr, take, attach -> rejected.
            let buf_c = stamp_in_entity(s, k_stash);
            let dummy_expr = s.builder().bool_literal(QualType::BOOL, true, lo(0));
            s.stash_expr_attempts(dummy_expr, buf_c);
            let taken = s.take_expr_attempts(dummy_expr);
            s.attach_selection_attempts(unit_perf, taken);
            assert_eq!(s.ast.written_refs.rejected_attempt_links().len(), 3);
            assert_eq!(
                s.ast.written_refs.subst_place_incomplete(k_stash),
                Some(PlaceIncomplete::Unplaced)
            );
            assert!(s.ast.written_refs.subst_attempt_places(k_stash).is_empty());

            // (d) Keyless key-scope close restamps to enclosing Unit home and is accepted.
            assert!(s.push_attempt_collector());
            assert!(s.push_inst_frame(FrameKind::DeducedArgSubstitution, tu, tu, lo(0)));
            let scope = s.key_scope_open_deduction(tu).expect("key scope");
            s.note_selection_attempt_key(k_rehome);
            let closed = s.close_deduction_key(scope, super::DeductionClose::Aborted);
            assert!(closed.is_none(), "aborted deduction closes without a key");
            s.pop_inst_frame();
            let unit_buf_d = s.pop_attempt_collector();
            s.attach_selection_attempts(unit_perf, unit_buf_d);
            assert_eq!(s.ast.written_refs.rejected_attempt_links().len(), 3);
            assert_eq!(s.ast.written_refs.subst_place_incomplete(k_rehome), None);
            assert_eq!(s.ast.written_refs.subst_attempt_places(k_rehome), &[unit_place]);
            assert!(s.ast.written_refs.subst_attempts_at(unit_place).contains(&k_rehome));

            // Verifier reports the 3 rejected links and does not fault on k_rehome.
            s.report_written_ref_faults();
            let diags = sink.take();
            let rejected_count =
                diags.iter().filter(|d| d.message.contains("rejected by sink")).count();
            assert_eq!(rejected_count, 3, "expected 3 sink rejections: {diags:?}");
        });
    }

    /// Negative test: sinking an attempt through a `Performer` whose row
    /// location disagrees with `performer.head` records a misheaded link,
    /// fails closed to `PlaceIncomplete::Unplaced`, and fails
    /// `KILN_VERIFY_WRITTEN_REFS=1` with `"misheaded link"`.
    #[test]
    fn misheaded_link_fails_closed_and_fails_verifier() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, PlaceIncomplete, RefLookup, RefQualifier, RefRole,
            SubstAccountCommit, SubstOutcome, WrittenRef,
        };
        use kiln_source::Span;

        with_diagnostics(|s, sink| {
            s.set_verify_written_refs(true);
            let f = s.diags.sm().add_virtual("mishead.cpp", "a b c".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let tu = s.ast.tu;

            let row_loc = lo(0);
            let wrong_head = lo(2);
            let w0 = s
                .ast
                .written_refs
                .push(WrittenRef {
                    range: Span::new(lo(0), lo(1)),
                    entity: Some(tu),
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Expr,
                    flags: 0,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("written_refs on");
            let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            let k_mis = s
                .ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Deduction,
                    SubstOutcome::Rejected,
                    tu,
                    args,
                    DeductionExtra::new(DeductionStep::Deduce, 0, 0).encode(),
                    &[],
                    &[],
                    SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                )
                .expect("commit");

            // Link `w0` (at offset 0) with a performer whose head is offset 2.
            let misheaded = crate::performer::Performer::written_expr(w0, wrong_head);
            assert!(s.push_attempt_collector());
            s.note_selection_attempt_key(k_mis);
            let buf = s.pop_attempt_collector();
            s.attach_selection_attempts(misheaded, buf);

            assert_eq!(
                s.ast.written_refs.misheaded_attempt_links().len(),
                1,
                "expected 1 misheaded link recorded"
            );
            assert!(
                s.ast.written_refs.subst_attempt_places(k_mis).is_empty(),
                "misheaded link must not be attached"
            );
            assert_eq!(
                s.ast.written_refs.subst_place_incomplete(k_mis),
                Some(PlaceIncomplete::Unplaced),
                "misheaded link must fail closed to Unplaced"
            );

            s.report_written_ref_faults();
            let diags = sink.take();
            assert!(
                diags.iter().any(|d| d.message.contains("misheaded link")),
                "verifier must report 'misheaded link', got: {diags:?}"
            );
            assert_eq!(s.ast.written_refs.misheaded_attempt_links()[0].2, wrong_head);
            assert_eq!(s.ast.written_refs.misheaded_attempt_links()[0].3, row_loc);
        });
    }

    /// Mutation test for the head-sourcing invariant: sourcing `Performer.head`
    /// from the construct token catches linking a wrong (decoy) row with
    /// `"misheaded link"`, whereas mutating `Performer.head` to copy from the
    /// wrong row's own `.range.lo` would defeat the check — proving why
    /// `performer.rs` must never derive `head` from a row.
    #[test]
    fn misheaded_link_head_from_construct_token_vs_row_mutation() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, PlaceIncomplete, RefLookup, RefQualifier, RefRole,
            SelectionPlace, SubstAccountCommit, SubstOutcome, WrittenRef,
        };
        use kiln_source::Span;

        with_diagnostics(|s, sink| {
            s.set_verify_written_refs(true);
            let f = s.diags.sm().add_virtual("head_inv.cpp", "T decoy".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let tu = s.ast.tu;

            let construct_token_loc = lo(0);
            let _w_head = s
                .ast
                .written_refs
                .push(WrittenRef {
                    range: Span::new(lo(0), lo(1)),
                    entity: Some(tu),
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Type,
                    flags: 0,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("written_refs on");
            let w_decoy = s
                .ast
                .written_refs
                .push(WrittenRef {
                    range: Span::new(lo(2), lo(7)),
                    entity: Some(tu),
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Type,
                    flags: 0,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("written_refs on");

            let commit = |s: &mut Sema<'_, '_>, ty: QualType| {
                let args = s.ast.types.arg_list(&[TemplateArg::ty(ty)]);
                s.ast
                    .written_refs
                    .commit_subst_with_account(
                        SubstKind::Deduction,
                        SubstOutcome::Rejected,
                        tu,
                        args,
                        DeductionExtra::new(DeductionStep::Deduce, 0, 0).encode(),
                        &[],
                        &[],
                        SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                    )
                    .expect("commit")
            };
            let k_token = commit(s, QualType::INT);
            let k_mutated = commit(s, QualType::LONG);

            // 1. Proper head from construct token catches linking the decoy row.
            let proper_head =
                crate::performer::Performer::written_type(w_decoy, construct_token_loc);
            assert!(s.push_attempt_collector());
            s.note_selection_attempt_key(k_token);
            let buf_token = s.pop_attempt_collector();
            s.attach_selection_attempts(proper_head, buf_token);
            assert_eq!(s.ast.written_refs.misheaded_attempt_links().len(), 1);
            assert!(s.ast.written_refs.subst_attempt_places(k_token).is_empty());
            assert_eq!(
                s.ast.written_refs.subst_place_incomplete(k_token),
                Some(PlaceIncomplete::Unplaced)
            );

            // 2. Mutated performer copying `head` from the wrong row bypasses
            //    the head comparison (demonstrating why `performer.rs` is
            //    audited to forbid row-derived heads).
            let row_derived_head = s.ast.written_refs.get(w_decoy).range.lo;
            let mutated = crate::performer::Performer::written_type(w_decoy, row_derived_head);
            assert!(s.push_attempt_collector());
            s.note_selection_attempt_key(k_mutated);
            let buf_mut = s.pop_attempt_collector();
            s.attach_selection_attempts(mutated, buf_mut);
            assert_eq!(
                s.ast.written_refs.misheaded_attempt_links().len(),
                1,
                "row-derived head hides the wrong-row link from the head check"
            );
            assert_eq!(
                s.ast.written_refs.subst_attempt_places(k_mutated),
                &[SelectionPlace::Written(w_decoy)]
            );

            s.report_written_ref_faults();
            let diags = sink.take();
            let misheaded_diags =
                diags.iter().filter(|d| d.message.contains("misheaded link")).count();
            assert_eq!(misheaded_diags, 1, "construct-token head must fail verifier: {diags:?}");
        });
    }

    /// WP-4670 PR 5: shadow-comparing a `Skip` repeat of a committed failed
    /// identity reports row/delegation mismatches without mutating `WrittenRefs`
    /// or emitting a verifier error on valid code. A changed concrete binding is
    /// already production `Skip` divergence (WP-4665), so the shadow repeat marks
    /// the key `diverged` exactly as `Skip` does and reports nothing extra.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "covers verifier-off vs verifier-on shadow repeat matrix"
    )]
    fn shadow_compare_reports_diverging_skip_repeat_without_failing() {
        use kiln_ast::names::DeclName;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{FailReason, RegionPart, RegionSpan, SubstOutcome};
        use kiln_ast::{DeclHead, QualType};

        let add_dep = |s: &mut Sema<'_, '_>, range: Span| {
            s.ast
                .written_refs
                .push(WrittenRef {
                    range,
                    entity: None,
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Type,
                    flags: REF_DEPENDENT,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("on")
        };

        let run = |verify: bool| -> (bool, bool, usize, Vec<super::ShadowFailedRepeat>) {
            let mut diverged = false;
            let mut binding_diverged = false;
            let mut errs = 0;
            let mut mismatches = Vec::new();
            with_diagnostics(|s, sink| {
                let f = s.diags.sm().add_virtual("s.cpp", "a b c".to_owned()).unwrap();
                let lo = |off| s.diags.sm().loc(f, off);
                let span = |a, b| Span::new(lo(a), lo(b));
                let tu = s.ast.tu;
                let d1 = s.ast.tu;
                let sym = s.ast.symbols().intern("other");
                let head = DeclHead::new(tu, DeclName::ident(sym), lo(0));
                let d2 = s.ast.builder().namespace(head, false, None);
                let w1 = add_dep(s, span(0, 1));
                let w2 = add_dep(s, span(2, 3));
                s.ast.written_refs.set_subst_region(
                    tu,
                    &[RegionSpan {
                        lo: w1.index() as u32,
                        hi: w2.index() as u32 + 1,
                        part: RegionPart::AliasType,
                        index: 0,
                    }],
                );
                let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
                s.set_verify_written_substitutions(verify);

                // First run commits Failed Alias key: w1 -> d1, w2 -> unresolved.
                let first = s.key_scope_open(SubstKind::Alias, tu, args, 0, None).unwrap();
                let _ = s.key_scope_push(sref(s, first.0), row(w1, d1));
                s.key_scope_unresolved_or_poison(w2, sref(s, first.0));
                let k = s
                    .close_attempt_key(
                        first,
                        super::CloseKind::Failed {
                            reason: FailReason::MISMATCH,
                            reached: &[],
                            stable: true,
                        },
                    )
                    .expect("failed alias commits");

                // Repeat 1: identical rows -> 0 mismatches, not diverged.
                assert!(s.push_inst_frame(FrameKind::AliasTemplate, tu, tu, lo(0)));
                let same = s.key_scope_open(SubstKind::Alias, tu, args, 0, None).unwrap();
                if s.key_scope_records(same) {
                    let _ = s.key_scope_push(sref(s, same.0), row(w1, d1));
                    s.key_scope_unresolved_or_poison(w2, sref(s, same.0));
                } else {
                    s.note_skip_failed_lookup(w2);
                }
                assert_eq!(
                    s.close_attempt_key(
                        same,
                        super::CloseKind::Failed {
                            reason: FailReason::MISMATCH,
                            reached: &[],
                            stable: true,
                        },
                    ),
                    Some(k)
                );
                s.pop_inst_frame();
                assert!(s.shadow_failed_repeat_mismatches().is_empty());

                // Repeat 2: the earlier row is omitted (only the shadow rows
                // can show it), same failure point w2.
                assert!(s.push_inst_frame(FrameKind::AliasTemplate, tu, tu, lo(0)));
                let diff = s.key_scope_open(SubstKind::Alias, tu, args, 0, None).unwrap();
                if s.key_scope_records(diff) {
                    s.key_scope_unresolved_or_poison(w2, sref(s, diff.0));
                } else {
                    s.note_skip_failed_lookup(w2);
                }
                assert_eq!(
                    s.close_attempt_key(
                        diff,
                        super::CloseKind::Failed {
                            reason: FailReason::MISMATCH,
                            reached: &[],
                            stable: true,
                        },
                    ),
                    Some(k)
                );
                s.pop_inst_frame();

                s.report_written_ref_faults();
                diverged = s.ast.written_refs.subst_diverged(k);
                assert_eq!(s.ast.written_refs.subst_key(k).outcome, SubstOutcome::Failed);
                errs = sink.take().len();
                mismatches = s.shadow_failed_repeat_mismatches().to_vec();

                // Repeat 3: earlier row changes (w1 -> d2), same failure point w2.
                assert!(s.push_inst_frame(FrameKind::AliasTemplate, tu, tu, lo(0)));
                let bind = s.key_scope_open(SubstKind::Alias, tu, args, 0, None).unwrap();
                if s.key_scope_records(bind) {
                    let _ = s.key_scope_push(sref(s, bind.0), row(w1, d2));
                    s.key_scope_unresolved_or_poison(w2, sref(s, bind.0));
                } else {
                    s.note_skip_uncovered_binding(w1, Some(d2), None, false);
                    s.note_skip_failed_lookup(w2);
                }
                assert_eq!(
                    s.close_attempt_key(
                        bind,
                        super::CloseKind::Failed {
                            reason: FailReason::MISMATCH,
                            reached: &[],
                            stable: true,
                        },
                    ),
                    Some(k)
                );
                s.pop_inst_frame();
                binding_diverged = s.ast.written_refs.subst_diverged(k);
                assert_eq!(s.shadow_failed_repeat_mismatches().len(), mismatches.len());
            });
            (diverged, binding_diverged, errs, mismatches)
        };

        let (div_off, bind_off, errs_off, mm_off) = run(false);
        let (div_on, bind_on, errs_on, mm_on) = run(true);
        assert!(!div_off && !div_on, "verifier must not alter WrittenRefs divergence state");
        assert!(bind_off && bind_on, "a changed binding diverges with and without the verifier");
        assert_eq!(errs_off, 0);
        assert_eq!(errs_on, 0, "shadow repeat mismatch must never fail valid code");
        assert!(mm_off.is_empty());
        assert_eq!(mm_on.len(), 1);
        assert!(mm_on[0].rows_differ);
        assert!(!mm_on[0].delegations_differ);
        assert_eq!(mm_on[0].kind, SubstKind::Alias);
    }

    /// WP-4670 PR 5 (F1): shadow repeat delegation comparison treats
    /// committed-superset `Deduction`/`PartialMatch` omissions (cached class
    /// instantiation reuse) as consistent while catching repeat-only,
    /// reordered, and non-attempt omitted delegations.
    #[test]
    fn shadow_repeat_delegations_consistency() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::SubstDelegation;

        with_diagnostics(|s, _| {
            let tu = s.ast.tu;
            let a1 = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            let a2 = s.ast.types.arg_list(&[TemplateArg::ty(QualType::LONG)]);
            let ded1 =
                SubstDelegation { kind: SubstKind::Deduction, template: tu, args: a1, extra: 1 };
            let ded2 =
                SubstDelegation { kind: SubstKind::Deduction, template: tu, args: a2, extra: 1 };
            let alias1 =
                SubstDelegation { kind: SubstKind::Alias, template: tu, args: a1, extra: 0 };
            let partial1 =
                SubstDelegation { kind: SubstKind::PartialMatch, template: tu, args: a1, extra: 0 };

            assert!(super::shadow_repeat_delegations_consistent(&[alias1, ded1], &[alias1, ded1]));
            assert!(
                super::shadow_repeat_delegations_consistent(
                    &[alias1, partial1, ded1, ded2],
                    &[alias1],
                ),
                "omitted Deduction/PartialMatch delegations from cached class reuse are consistent"
            );
            assert!(
                !super::shadow_repeat_delegations_consistent(&[alias1], &[alias1, ded1]),
                "repeat-only Deduction delegation must report mismatch"
            );
            assert!(
                !super::shadow_repeat_delegations_consistent(&[alias1], &[alias1, partial1]),
                "repeat-only PartialMatch delegation must report mismatch"
            );
            assert!(
                !super::shadow_repeat_delegations_consistent(&[alias1, ded1], &[ded1]),
                "omitted non-attempt (Alias) delegation must report mismatch"
            );
            assert!(
                !super::shadow_repeat_delegations_consistent(&[ded1, ded2], &[ded2, ded1]),
                "reordered Deduction delegations must report mismatch"
            );
        });
    }

    /// WP-4670 PR 5 (F3): `SubstKind::NttpType` failed `Skip` repeats
    /// participate in shadow comparison under `KILN_VERIFY_WRITTEN_REFS=1`.
    #[test]
    fn shadow_compare_nttp_type_repeat_reports_mismatch() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{FailReason, RegionPart, RegionSpan, SubstOutcome};

        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("nttp.cpp", "a b c".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let span = |a, b| Span::new(lo(a), lo(b));
            let tu = s.ast.tu;
            let a1 = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);

            let w1 = s
                .ast
                .written_refs
                .push(WrittenRef {
                    range: span(0, 1),
                    entity: None,
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Type,
                    flags: REF_DEPENDENT,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("on");
            let w2 = s
                .ast
                .written_refs
                .push(WrittenRef {
                    range: span(2, 3),
                    entity: None,
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::Type,
                    flags: REF_DEPENDENT,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("on");
            s.ast.written_refs.set_subst_region(
                tu,
                &[RegionSpan {
                    lo: w1.index() as u32,
                    hi: w2.index() as u32 + 1,
                    part: RegionPart::NttpType,
                    index: 0,
                }],
            );
            s.set_verify_written_substitutions(true);

            let first = s
                .key_scope_open_with_region(SubstKind::NttpType, tu, tu, a1, tu.raw(), None)
                .unwrap();
            let _ = s.key_scope_push(sref(s, first.0), row(w1, tu));
            s.key_scope_unresolved_or_poison(w2, sref(s, first.0));
            let k = s
                .close_attempt_key(
                    first,
                    super::CloseKind::Failed {
                        reason: FailReason::MISMATCH,
                        reached: &[],
                        stable: true,
                    },
                )
                .expect("failed nttp-type commits");
            assert_eq!(s.ast.written_refs.subst_key(k).outcome, SubstOutcome::Failed);

            assert!(s.push_inst_frame(FrameKind::PriorArgSubstitution, tu, tu, lo(0)));
            let rep = s
                .key_scope_open_with_region(SubstKind::NttpType, tu, tu, a1, tu.raw(), None)
                .unwrap();
            assert!(s.key_scope_records(rep), "NttpType failed repeat must shadow-record");
            // The repeat omits the earlier w1 row, same failure point w2.
            s.key_scope_unresolved_or_poison(w2, sref(s, rep.0));
            assert_eq!(
                s.close_attempt_key(
                    rep,
                    super::CloseKind::Failed {
                        reason: FailReason::MISMATCH,
                        reached: &[],
                        stable: true,
                    },
                ),
                Some(k)
            );
            s.pop_inst_frame();

            s.report_written_ref_faults();
            assert!(sink.take().is_empty());
            assert!(!s.ast.written_refs.subst_diverged(k));
            let mm = s.shadow_failed_repeat_mismatches();
            assert_eq!(mm.len(), 1);
            assert_eq!(mm[0].kind, SubstKind::NttpType);
            assert!(mm[0].rows_differ);
            assert!(!mm[0].delegations_differ);
        });
    }

    /// WP-4765 / WP-4767: a replayed enclosing enumerator row with
    /// `naming_class == None` and `found == Some(UsingShadow)` whose shadow
    /// does not belong to an enclosing class in `context_pairs` must NOT be
    /// exempted as a direct enumerator and must fail closed with a key-scoped
    /// miss (`unaccounted=1`, `subst_misses=1`).
    #[test]
    fn replay_member_enclosing_rows_fails_closed_when_using_shadow_unroutable() {
        use kiln_ast::DeclHead;
        use kiln_ast::decl::TagKind;
        use kiln_ast::names::DeclName;
        use kiln_ast::written_refs::{RefLookup, RegionPart, RegionSpan, SpecRef};

        with_sema(|s| {
            let tu = s.ast.tu;
            let e_name = DeclName::ident(s.ast.symbols().intern("E"));
            let v_name = DeclName::ident(s.ast.symbols().intern("V"));
            let c_name = DeclName::ident(s.ast.symbols().intern("Enclosing"));
            let enum_d =
                s.builder().enumeration(DeclHead::new(tu, e_name, Loc::INVALID), 0, None, None);
            let enum_const =
                s.builder().enumerator(DeclHead::new(enum_d, v_name, Loc::INVALID), None);
            // Shadow lives in `tu` (a namespace, NOT an enclosing class in `context_pairs`).
            let shadow =
                s.builder().using_shadow(DeclHead::new(tu, v_name, Loc::INVALID), enum_const, None);
            let enclosing =
                s.builder().record(DeclHead::new(tu, c_name, Loc::INVALID), TagKind::Struct, None);
            let w = entry(s);
            s.ast.written_refs.set_subst_region(
                tu,
                &[RegionSpan {
                    lo: w.index() as u32,
                    hi: (w.index() + 1) as u32,
                    part: RegionPart::AliasType,
                    index: 0,
                }],
            );
            s.ast.written_refs.push_spec(SpecRef {
                entry: w,
                spec: enclosing,
                entity: Some(enum_const),
                found: Some(shadow),
                adl: None,
                routes: None,
                udir: None,
                naming_class: None,
                flags: 0,
                how: RefLookup::Unqualified,
                unkeyed: 0,
            });
            let args = s.ast.types.arg_list(&[]);
            let scope = s.key_scope_open(SubstKind::Alias, tu, args, 0, None).unwrap();
            s.replay_member_alias_type_rows(scope, &[(enclosing, enclosing)], false);
            let key = s.key_scope_close(scope, true).expect("alias key commits");
            assert_eq!(s.ast.written_refs.subst_misses(key), 1);
            assert_eq!(s.ast.written_refs.subst_key(key).unaccounted(), Some(1));
        });
    }

    /// WP-4837 (`[basic.lookup.unqual]`, `[namespace.udecl]`, `spec/ast.md` §18.9.4):
    /// `Sema::nns_using_shadow_for` must be tri-state (`Found` / `BlockedByLocalDecl` /
    /// `NotDeclared`) so encountering a class that locally declares the name as a
    /// non-shadow (or as a shadow targeting a different entity) stops immediately
    /// instead of falling through to outer instantiation frames.
    ///
    /// No valid C++ source reaches the `BlockedByLocalDecl` outer-frame fallthrough
    /// today because an unqualified `REF_DEPENDENT`, non-member `RefRole::Nns` entry
    /// is only produced from `TypeView::UnresolvedUsing` when the innermost declaring
    /// class itself declares a dependent `using typename`; this unit test pins all
    /// three outcomes directly on `Sema`.
    #[test]
    fn wp4837_nns_using_shadow_for_stops_at_local_non_shadow_decl() {
        use kiln_ast::DeclHead;
        use kiln_ast::decl::TagKind;
        use kiln_ast::names::DeclName;

        with_sema(|s| {
            let tu = s.ast.tu;
            let in_name = DeclName::ident(s.ast.symbols().intern("In"));
            let base_name = DeclName::ident(s.ast.symbols().intern("Base"));
            let other_name = DeclName::ident(s.ast.symbols().intern("Other"));
            let outer_name = DeclName::ident(s.ast.symbols().intern("Outer"));
            let inner_name = DeclName::ident(s.ast.symbols().intern("Inner"));
            let shadow_other_name = DeclName::ident(s.ast.symbols().intern("ShadowOther"));
            let empty_name = DeclName::ident(s.ast.symbols().intern("Empty"));

            let base = s.builder().record(
                DeclHead::new(tu, base_name, Loc::INVALID),
                TagKind::Struct,
                None,
            );
            let base_in = s.builder().record(
                DeclHead::new(base, in_name, Loc::INVALID),
                TagKind::Struct,
                None,
            );
            let other = s.builder().record(
                DeclHead::new(tu, other_name, Loc::INVALID),
                TagKind::Struct,
                None,
            );
            let other_in = s.builder().record(
                DeclHead::new(other, in_name, Loc::INVALID),
                TagKind::Struct,
                None,
            );

            // Outer class specialization holding `UsingShadow Outer::In -> Base::In`.
            let outer = s.builder().record(
                DeclHead::new(tu, outer_name, Loc::INVALID),
                TagKind::Struct,
                None,
            );
            let outer_shadow = s.builder().using_shadow(
                DeclHead::new(outer, in_name, Loc::INVALID),
                base_in,
                None,
            );

            // Inner class declaring its own local non-shadow `struct In {};`.
            let inner = s.builder().record(
                DeclHead::new(tu, inner_name, Loc::INVALID),
                TagKind::Struct,
                None,
            );
            let _inner_in = s.builder().record(
                DeclHead::new(inner, in_name, Loc::INVALID),
                TagKind::Struct,
                None,
            );

            // Class declaring a local `UsingShadow` targeting a *different* `Other::In`.
            let shadow_other = s.builder().record(
                DeclHead::new(tu, shadow_other_name, Loc::INVALID),
                TagKind::Struct,
                None,
            );
            let _wrong_shadow = s.builder().using_shadow(
                DeclHead::new(shadow_other, in_name, Loc::INVALID),
                other_in,
                None,
            );

            // Class with no local `In` declaration at all (`NotDeclared`).
            let empty = s.builder().record(
                DeclHead::new(tu, empty_name, Loc::INVALID),
                TagKind::Struct,
                None,
            );

            let q = WrittenRef {
                range: Span::new(Loc::INVALID, Loc::INVALID),
                entity: None,
                found: None,
                qualifier: RefQualifier::NONE,
                enclosing: None,
                role: RefRole::Nns,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::Unqualified,
            };

            // Push `Outer` as an active outer instantiation frame.
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, outer, outer, Loc::INVALID));

            // 1. Direct match on `spec = Some(outer)` -> `Found(outer_shadow)`.
            assert_eq!(s.nns_using_shadow_for(&q, base_in, None, Some(outer)), Some(outer_shadow));

            // 2. `spec = Some(inner)` hits local non-shadow `Inner::In` -> `BlockedByLocalDecl`,
            //    must stop immediately and NOT fall through to outer `Outer` frame.
            assert_eq!(s.nns_using_shadow_for(&q, base_in, None, Some(inner)), None);

            // 3. `spec = Some(shadow_other)` hits local shadow targeting `Other::In` ->
            //    `BlockedByLocalDecl`, must stop immediately and NOT fall through to `Outer`.
            assert_eq!(s.nns_using_shadow_for(&q, base_in, None, Some(shadow_other)), None);

            // 4. `spec = Some(empty)` finds `NotDeclared`, so fallback reaches outer `Outer`.
            assert_eq!(s.nns_using_shadow_for(&q, base_in, None, Some(empty)), Some(outer_shadow));

            // 5. `spec = None` fallback with `inner` pushed on top of `outer` -> inner frame
            //    hits `BlockedByLocalDecl` and stops before reaching `outer`.
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, inner, inner, Loc::INVALID));
            assert_eq!(s.nns_using_shadow_for(&q, base_in, None, None), None);
            s.pop_inst_frame();

            // 6. `spec = None` fallback with `empty` pushed on top of `outer` -> `NotDeclared`
            //    on `empty` continues to outer `outer` frame and returns `Some(outer_shadow)`.
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, empty, empty, Loc::INVALID));
            assert_eq!(s.nns_using_shadow_for(&q, base_in, None, None), Some(outer_shadow));
            s.pop_inst_frame();
            s.pop_inst_frame();
        });
    }

    /// WP-4829 (`[temp.alias]`, `spec/ast.md` §18.14.11): verifier-only
    /// `shadow_dependent` replays closing via `CloseKind::Failed` (both unstable
    /// `stable: false` and stable non-committing `stable: true` with a recorded
    /// `Twin` event) must leave `subst_not_completed` and
    /// `subst_failed_run_no_remark` equal to plain mode (`verify = false`).
    #[test]
    fn shadow_dependent_failed_and_unstable_close_skip_counters() {
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            FailReason, RegionPart, RegionSpan, SpecRef, SpecUnkeyedKind,
        };

        let run = |verify: bool| -> (u32, u32) {
            let mut out = (0, 0);
            with_sema(|s| {
                s.set_verify_written_substitutions(verify);
                let t = s.ast.tu;
                let w = entry(s);
                let lo = w.index() as u32;
                s.ast.written_refs.set_subst_region(
                    t,
                    &[RegionSpan { lo, hi: lo + 1, part: RegionPart::AliasType, index: 0 }],
                );
                let parameter = s.ast.types.canon_template_type_parm(0, 0, false);
                let args =
                    s.ast.types.arg_list(&[TemplateArg::ty(kiln_ast::QualType::unqual(parameter))]);
                let first = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
                s.key_scope_push(sref(s, first.0), row(w, t)).unwrap();
                let key = s.key_scope_close(first, true).expect("first substitution commits");
                assert_eq!(s.ast.written_refs.subst_key(key).unaccounted(), Some(0));

                let twin_spec = s.ast.written_refs.push_spec(SpecRef {
                    entry: w,
                    spec: t,
                    entity: Some(t),
                    found: Some(t),
                    adl: None,
                    routes: None,
                    udir: None,
                    naming_class: None,
                    flags: 0,
                    how: RefLookup::Unqualified,
                    unkeyed: 0,
                });

                for stable in [false, true] {
                    let repeat = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
                    assert_eq!(s.key_scope_records(repeat), verify);
                    s.key_scopes.scopes[repeat.0 as usize]
                        .events
                        .push(super::ScopeEvent::Twin(twin_spec, SpecUnkeyedKind::Alias));
                    let closed = s.close_attempt_key(
                        repeat,
                        super::CloseKind::Failed {
                            reason: FailReason::MISMATCH,
                            reached: &[],
                            stable,
                        },
                    );
                    assert_eq!(closed, None);
                }

                out = (
                    s.ast.written_refs.subst_not_completed(SubstKind::Alias),
                    s.ast.written_refs.subst_failed_run_no_remark(),
                );
            });
            out
        };

        let plain = run(false);
        let verified = run(true);
        assert_eq!(plain, (0, 0));
        assert_eq!(
            plain, verified,
            "shadow_dependent Failed/unstable close must not bump not_completed or failed_run_no_remark"
        );
    }

    /// WP-4790 r15 fail-closed backstop (spec/ast.md §18.14.12): an attempt
    /// noted with no collector and no declared performer is refused as
    /// `unswept:spec-replay` while a template substitution frame is open
    /// (a synthetic unwrapped subst path), and stays `Unplaced` — a
    /// verifier error — outside one (no frame, or only a `BindingInit`
    /// frame, which is not an instantiation).
    #[test]
    fn backstop_unwrapped_subst_attempt_is_unswept_spec_replay() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, PlaceIncomplete, SubstAccountCommit, SubstKeyId,
            SubstOutcome,
        };

        use crate::templ::stack::FrameKind;

        let commit = |s: &mut Sema<'_, '_>, ty: QualType| -> SubstKeyId {
            let tu = s.ast.tu;
            let args = s.ast.types.arg_list(&[TemplateArg::ty(ty)]);
            s.ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::Deduction,
                    SubstOutcome::Rejected,
                    tu,
                    args,
                    DeductionExtra::new(DeductionStep::Deduce, 0, 0).encode(),
                    &[],
                    &[],
                    SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                )
                .expect("commit")
        };

        // Inside a substitution frame: the backstop's reason, and the
        // verifier accepts it.
        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("bs.cpp", "f(x)".to_owned()).unwrap();
            let lo = s.diags.sm().loc(f, 0);
            let tu = s.ast.tu;
            let k = commit(s, QualType::INT);
            assert!(s.push_inst_frame(FrameKind::FunctionSpec, tu, tu, lo));
            assert!(s.in_template_substitution());
            s.note_selection_attempt_key(k);
            s.pop_inst_frame();
            assert_eq!(
                s.ast.written_refs.subst_place_incomplete(k),
                Some(PlaceIncomplete::UnsweptSpecReplay),
                "an unwrapped subst-path attempt must be refused as unswept:spec-replay"
            );
            s.report_written_ref_faults();
            let diags = sink.take();
            assert!(diags.is_empty(), "the backstop's refusal must pass the verifier: {diags:?}");
        });

        // Outside a substitution (no frame at all): still `Unplaced`, and
        // the verifier fails.
        with_diagnostics(|s, sink| {
            let k = commit(s, QualType::LONG);
            assert!(!s.in_template_substitution());
            s.note_selection_attempt_key(k);
            assert_eq!(
                s.ast.written_refs.subst_place_incomplete(k),
                Some(PlaceIncomplete::Unplaced),
                "outside a substitution the backstop must not apply"
            );
            s.report_written_ref_faults();
            let diags = sink.take();
            assert!(
                diags.iter().any(|d| d.message.contains("PLACE_INCOMPLETE")),
                "an Unplaced key outside a substitution must fail the verifier: {diags:?}"
            );
        });

        // A `BindingInit` frame alone is not a substitution: `Unplaced`.
        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("bi.cpp", "f(x)".to_owned()).unwrap();
            let lo = s.diags.sm().loc(f, 0);
            let tu = s.ast.tu;
            let k = commit(s, QualType::FLOAT);
            assert!(s.push_inst_frame(FrameKind::BindingInit, tu, tu, lo));
            assert!(!s.in_template_substitution());
            s.note_selection_attempt_key(k);
            s.pop_inst_frame();
            assert_eq!(
                s.ast.written_refs.subst_place_incomplete(k),
                Some(PlaceIncomplete::Unplaced),
                "a BindingInit frame must not enable the backstop"
            );
            s.report_written_ref_faults();
            assert!(
                sink.take().iter().any(|d| d.message.contains("PLACE_INCOMPLETE")),
                "the BindingInit Unplaced key must fail the verifier"
            );
        });
    }

    /// WP-4790 r19 ("head or refuse", spec/ast.md §18.14.12): a performer
    /// built with an invalid head refuses as unswept by its kind and never
    /// links, even though it was handed a live row; the same row with a
    /// valid head links.
    #[test]
    fn performer_with_invalid_head_refuses_unswept() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, PlaceIncomplete, SelectionPlace, SubstAccountCommit,
            SubstOutcome,
        };

        use crate::performer::{Performer, SiteKind, TypeHead};

        with_sema(|s| {
            let f = s.diags.sm().add_virtual("r19.cpp", "operator+<char>".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let tu = s.ast.tu;
            let w0 = s
                .ast
                .written_refs
                .push(WrittenRef {
                    range: Span::new(lo(0), lo(9)),
                    entity: Some(tu),
                    found: None,
                    enclosing: None,
                    qualifier: RefQualifier::NONE,
                    role: RefRole::SpecTarget,
                    flags: 0,
                    extra_flags: 0,
                    how: RefLookup::None,
                })
                .expect("on");
            let cases = [
                (Performer::written_type(w0, Loc::INVALID), PlaceIncomplete::UnsweptTypeHead),
                (
                    Performer::from_type_head(TypeHead::written(w0, Loc::INVALID)),
                    PlaceIncomplete::UnsweptTypeHead,
                ),
                (Performer::written_expr(w0, Loc::INVALID), PlaceIncomplete::UnsweptHook),
                (Performer::written_type(w0, lo(0)), PlaceIncomplete::Unplaced),
            ];
            for (i, (perf, want)) in cases.into_iter().enumerate() {
                let ty = [QualType::INT, QualType::LONG, QualType::FLOAT, QualType::DOUBLE][i];
                let args = s.ast.types.arg_list(&[TemplateArg::ty(ty)]);
                let k = s
                    .ast
                    .written_refs
                    .commit_subst_with_account(
                        SubstKind::Deduction,
                        SubstOutcome::Rejected,
                        tu,
                        args,
                        DeductionExtra::new(DeductionStep::Deduce, 0, 0).encode(),
                        &[],
                        &[],
                        SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                    )
                    .unwrap();
                assert!(s.push_attempt_collector());
                s.note_selection_attempt_key(k);
                let buf = s.pop_attempt_collector();
                s.attach_selection_attempts(perf, buf);
                if want == PlaceIncomplete::Unplaced {
                    assert!(perf.is_placed() && perf.kind() == SiteKind::TypeHead);
                    assert_ne!(
                        s.ast.written_refs.subst_place_incomplete(k),
                        Some(PlaceIncomplete::UnsweptTypeHead),
                        "case {i}"
                    );
                    assert_eq!(
                        s.ast.written_refs.subst_attempt_places(k),
                        &[SelectionPlace::Written(w0)],
                        "case {i}"
                    );
                } else {
                    assert!(!perf.is_placed(), "case {i}: an invalid head must not carry a place");
                    assert_eq!(
                        s.ast.written_refs.subst_place_incomplete(k),
                        Some(want),
                        "case {i}"
                    );
                    assert!(s.ast.written_refs.subst_attempt_places(k).is_empty(), "case {i}");
                }
            }
            assert!(s.ast.written_refs.misheaded_attempt_links().is_empty());
        });
    }

    /// WP-4998: a key scope committed through Sema (`commit_recorded_key`) with
    /// an unlinked delegation registers an unlinked-delegation waiter so that
    /// committing the target key later in the same TU reverses the `+1`
    /// unaccounted charge and keeps `report_written_ref_faults` clean.
    #[test]
    fn sema_commit_registers_unlinked_delegation_waiter() {
        use kiln_ast::written_refs::{RegionPart, RegionSpan};

        with_diagnostics(|s, sink| {
            let f = s.diags.sm().add_virtual("waiter.cpp", "a b".to_owned()).unwrap();
            let lo = |off| s.diags.sm().loc(f, off);
            let t = s.ast.tu;
            let push_dep = |s: &mut Sema<'_, '_>, off: u32| {
                s.ast
                    .written_refs
                    .push(WrittenRef {
                        range: Span::new(lo(off), lo(off + 1)),
                        entity: None,
                        found: None,
                        enclosing: Some(t),
                        qualifier: RefQualifier::NONE,
                        role: RefRole::Type,
                        flags: REF_DEPENDENT,
                        extra_flags: 0,
                        how: RefLookup::None,
                    })
                    .expect("on")
            };
            let e0 = push_dep(s, 0);
            let e1 = push_dep(s, 2);
            let args =
                s.ast.types.arg_list(&[kiln_ast::types::TemplateArg::ty(kiln_ast::QualType::INT)]);
            // Caller (`DefaultArg`) owns `e0`; target (`Alias`) owns `e1`
            // (non-trivial because `e1` is `REF_DEPENDENT`).
            s.ast.written_refs.set_subst_region(
                t,
                &[
                    RegionSpan { lo: 0, hi: 1, part: RegionPart::DefaultArg, index: 0 },
                    RegionSpan { lo: 1, hi: 2, part: RegionPart::AliasType, index: 0 },
                ],
            );

            // Commit the caller while its `Alias` delegation target has not
            // been committed yet.
            let caller_scope =
                s.key_scope_open(SubstKind::DefaultArg, t, args, t.raw(), None).unwrap();
            let caller_ref = sref(s, caller_scope.0);
            s.key_scope_note_reach(caller_ref, e0);
            let _ = s.key_scope_push(
                caller_ref,
                SubstRef {
                    entry: e0,
                    entity: Some(t),
                    found: None,
                    adl: None,
                    routes: None,
                    udir: None,
                    naming_class: None,
                    flags: 0,
                    how: RefLookup::Unqualified,
                },
            );
            s.key_scope_delegate_to(caller_scope, SubstKind::Alias, t, args, 0);
            let caller_key = s.key_scope_close(caller_scope, true).unwrap();
            assert_eq!(s.ast.written_refs.subst_key(caller_key).unaccounted(), Some(1));
            s.report_written_ref_faults();
            let before = sink.take();
            assert!(
                before.is_empty(),
                "expected clean verification before target commit: {before:?}"
            );

            // Now commit the delegated `Alias` target through Sema with a
            // numeric account: the caller's `+1` charge must reverse to `0`.
            let target_scope = s.key_scope_open(SubstKind::Alias, t, args, 0, None).unwrap();
            let target_ref = sref(s, target_scope.0);
            s.key_scope_note_reach(target_ref, e1);
            let _ = s.key_scope_push(
                target_ref,
                SubstRef {
                    entry: e1,
                    entity: Some(t),
                    found: None,
                    adl: None,
                    routes: None,
                    udir: None,
                    naming_class: None,
                    flags: 0,
                    how: RefLookup::Unqualified,
                },
            );
            let target_key = s.key_scope_close(target_scope, true).unwrap();
            assert_eq!(s.ast.written_refs.subst_key(target_key).unaccounted(), Some(0));
            assert_eq!(s.ast.written_refs.subst_key(caller_key).unaccounted(), Some(0));
            s.report_written_ref_faults();
            let after = sink.take();
            assert!(
                after.is_empty(),
                "expected clean verification after target commit reverses caller waiter: {after:?}"
            );
        });
    }

    /// WP-4981 (spec/ast.md §18.14.12 "Places of the other key kinds"): a
    /// site's attempts that are only `Alias`, `DefaultArg` or `Satisfaction`
    /// keys are shed before the site makes an on-demand token-less row: each
    /// is marked `unswept:hook`, linked nowhere, and the buffer is emptied so
    /// no row is made. One `Deduction` key keeps the whole buffer for the row.
    #[test]
    fn shed_non_attempt_keys_marks_unswept_hook() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{
            DeductionExtra, DeductionStep, PlaceIncomplete, SubstAccountCommit, SubstOutcome,
        };

        with_sema(|s| {
            let tu = s.ast.tu;
            let commit = |s: &mut Sema<'_, '_>, kind: SubstKind, ty: QualType| {
                let args = s.ast.types.arg_list(&[TemplateArg::ty(ty)]);
                let extra = if kind == SubstKind::Deduction {
                    DeductionExtra::new(DeductionStep::Deduce, 0, 0).encode()
                } else {
                    0
                };
                s.ast
                    .written_refs
                    .commit_subst_with_account(
                        kind,
                        SubstOutcome::Substituted,
                        tu,
                        args,
                        extra,
                        &[],
                        &[],
                        SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() },
                    )
                    .unwrap()
            };
            let keys = [
                commit(s, SubstKind::Alias, QualType::INT),
                commit(s, SubstKind::DefaultArg, QualType::LONG),
                commit(s, SubstKind::Satisfaction, QualType::FLOAT),
            ];
            assert!(s.push_attempt_collector());
            for &k in &keys {
                s.note_selection_attempt_key(k);
            }
            let mut buf = s.pop_attempt_collector();
            assert_eq!(buf.len(), keys.len());
            assert!(s.shed_non_attempt_keys(&mut buf), "only keys of other kinds: shed");
            assert!(buf.is_empty(), "a shed buffer makes no on-demand row");
            for k in keys {
                assert_eq!(
                    s.ast.written_refs.subst_place_incomplete(k),
                    Some(PlaceIncomplete::UnsweptHook)
                );
                assert!(s.ast.written_refs.subst_attempt_places(k).is_empty());
            }

            // A buffer holding an attempt is kept whole for the site's row.
            let alias = commit(s, SubstKind::Alias, QualType::DOUBLE);
            let deduce = commit(s, SubstKind::Deduction, QualType::DOUBLE);
            assert!(s.push_attempt_collector());
            s.note_selection_attempt_key(alias);
            s.note_selection_attempt_key(deduce);
            let mut mixed = s.pop_attempt_collector();
            assert!(!s.shed_non_attempt_keys(&mut mixed));
            assert_eq!(mixed.len(), 2);
            assert_eq!(s.ast.written_refs.subst_place_incomplete(alias), None);
        });
    }

    /// A complete `struct` with the given subobjects (bases, then fields)
    /// at namespace scope (WP-5033 r3 helper).
    fn test_class(s: &mut Sema<'_, '_>, bases: &[DeclId], fields: &[DeclId]) -> DeclId {
        use kiln_ast::DeclHead;
        use kiln_ast::decl::{DefinitionBits, TagKind};
        use kiln_ast::names::DeclName;
        let tu = s.ast.tu;
        let r = s.ast.builder().record(
            DeclHead::new(tu, DeclName::EMPTY, Loc::INVALID),
            TagKind::Struct,
            None,
        );
        s.ast.builder().begin_record_definition(r).expect("new class");
        let specs: Vec<kiln_ast::decl::BaseSpec> = bases
            .iter()
            .map(|&b| kiln_ast::decl::BaseSpec {
                ty: s.ast.decls.get(b).ty().expect("class type"),
                loc: Loc::INVALID,
                is_virtual: false,
                access: kiln_ast::decl::Access::Public,
                pack_expansion: false,
            })
            .collect();
        let ast = &mut s.ast;
        ast.decls.set_bases(r, &specs, &mut ast.lists).expect("bases once");
        for &f in fields {
            let ty = s.ast.decls.get(f).ty().expect("class type");
            let _ =
                s.ast.builder().field(DeclHead::new(r, DeclName::EMPTY, Loc::INVALID), ty, None, 0);
        }
        s.ast.builder().complete_record_definition(r, DefinitionBits::empty());
        r
    }

    /// WP-5033 r3 (spec/ast.md §18.14.11): the memoized M2 operand walk
    /// answers as a fresh walk would. A clean answer memoized for `Outer`
    /// (and its subobject `Inner`) is dropped when `Inner` enters
    /// `extent_miss` after it, so `Outer` then charges (no fail-open); a
    /// missed answer survives an unrelated insertion; `Inner` leaving the set
    /// clears the memo; a chain of clean classes is clean up to height 16 and
    /// missed past it, whichever class of it was walked first.
    #[test]
    fn operand_walk_memo_follows_extent_miss() {
        with_sema(|s| {
            let inner = test_class(s, &[], &[]);
            let outer = test_class(s, &[], &[inner]);
            let derived = test_class(s, &[outer], &[]);
            let other = test_class(s, &[], &[]);
            let active = s.begin_extent(s.ast.tu);
            assert!(active);
            assert!(!s.operand_walk(derived, 0).missed);
            assert!(!s.operand_walk(outer, 0).missed);
            assert_eq!(s.operand_walk(derived, 0).height, 2);
            // `Inner` enters `extent_miss` after `Outer` was memoized clean.
            assert!(s.insert_extent_miss(inner));
            assert!(s.operand_walk(outer, 0).missed);
            assert!(s.operand_walk(derived, 0).missed);
            // A missed answer is kept across an unrelated insertion.
            assert!(s.insert_extent_miss(other));
            assert!(s.operand_walk(derived, 0).missed);
            // Leaving the set clears the memo: clean again.
            s.remove_extent_miss(inner);
            assert!(!s.operand_walk(derived, 0).missed);
            // A chain: `chain[i]` has height `i`.
            let mut chain = vec![test_class(s, &[], &[])];
            for i in 1..=20 {
                let prev = chain[i - 1];
                chain.push(test_class(s, &[], &[prev]));
            }
            // Walked top-down (deepest first) and bottom-up: the same answers.
            let top_down: Vec<bool> =
                (0..=20).rev().map(|i| s.operand_walk(chain[i], 0).missed).collect();
            s.key_scopes.operand_walks.clear();
            let bottom_up: Vec<bool> =
                (0..=20).map(|i| s.operand_walk(chain[i], 0).missed).collect();
            let want: Vec<bool> = (0..=20).map(|i| i > 16).collect();
            assert_eq!(bottom_up, want);
            assert_eq!(top_down.into_iter().rev().collect::<Vec<_>>(), want);
            s.end_extent(active, None);
        });
    }

    /// WP-4999 (`spec/ast.md` §18.9.3): order-independence probe across all
    /// four visitation orders (A: keyed reuses K then M; B: keyless consumer
    /// reuses K and M then keyed reuses consumer; C: keyed instantiates
    /// consumer/K2/M2 and reuses M2; D: keyed reuses M then K).
    #[test]
    #[allow(clippy::too_many_lines, reason = "four-way order-independence matrix")]
    fn wp4999_inst_link_order_independence_probe() {
        use super::KeyScopeId;
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{CallerEvent as E, InstReach as R, SubstDelegation};

        with_sema(|s| {
            let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            let e_tmpl = dummy_fn_template(s, 1);
            let edge =
                SubstDelegation { kind: SubstKind::PartialMatch, template: e_tmpl, args, extra: 0 };

            // Keyless build of K enclosing M, where M holds an edge and a miss.
            let k = dummy_fn_template(s, 1);
            let m = dummy_fn_template(s, 1);
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, k, k, Loc::INVALID));
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, m, m, Loc::INVALID));
            s.note_attempt_edge(None, edge.kind, edge.template, edge.args, edge.extra);
            s.note_rejected_deduction_miss(None);
            s.pop_inst_frame();
            s.pop_inst_frame();
            assert_eq!(
                s.ast.written_refs.inst_caller_events(m, R::Definition),
                &[E::Edge(edge), E::Miss]
            );
            assert_eq!(
                s.ast.written_refs.inst_caller_events(k, R::Definition),
                &[E::Inst(m, R::Definition)]
            );

            let open_key = |s: &mut Sema<'_, '_>| -> KeyScopeId {
                let tmpl = dummy_fn_template(s, 1);
                assert!(s.push_inst_frame(FrameKind::AliasTemplate, tmpl, tmpl, Loc::INVALID));
                s.key_scope_open(SubstKind::Alias, tmpl, args, 0, None).unwrap()
            };
            let take_result =
                |s: &mut Sema<'_, '_>, id: KeyScopeId| -> (u16, Vec<SubstDelegation>) {
                    let sc = &s.key_scopes.scopes[id.0 as usize];
                    let out = (sc.misses, sc.delegations.clone());
                    let _ = s.key_scope_close(id, true);
                    s.pop_inst_frame();
                    out
                };

            // (A) Key scope over consumer_a reuses K then M.
            let consumer_a = dummy_fn_template(s, 1);
            let id_a = open_key(s);
            assert!(s.push_inst_frame(
                FrameKind::ClassInstantiation,
                consumer_a,
                consumer_a,
                Loc::INVALID
            ));
            s.replay_inst_caller_events(k, R::Definition);
            s.replay_inst_caller_events(m, R::Definition);
            s.pop_inst_frame();
            let res_a = take_result(s, id_a);

            // (B) consumer_b keyless reuses K then M, then key reuses consumer_b.
            let consumer_b = dummy_fn_template(s, 1);
            assert!(s.push_inst_frame(
                FrameKind::ClassInstantiation,
                consumer_b,
                consumer_b,
                Loc::INVALID
            ));
            s.replay_inst_caller_events(k, R::Definition);
            s.replay_inst_caller_events(m, R::Definition);
            s.pop_inst_frame();
            assert_eq!(
                s.ast.written_refs.inst_caller_events(consumer_b, R::Definition),
                &[E::Inst(k, R::Definition), E::Inst(m, R::Definition)]
            );
            let id_b = open_key(s);
            s.replay_inst_caller_events(consumer_b, R::Definition);
            let res_b = take_result(s, id_b);

            // (C) Key instantiates consumer_c, K2, M2 itself and then reuses M2.
            let consumer_c = dummy_fn_template(s, 1);
            let k2 = dummy_fn_template(s, 1);
            let m2 = dummy_fn_template(s, 1);
            let id_c = open_key(s);
            assert!(s.push_inst_frame(
                FrameKind::ClassInstantiation,
                consumer_c,
                consumer_c,
                Loc::INVALID
            ));
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, k2, k2, Loc::INVALID));
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, m2, m2, Loc::INVALID));
            let mark_c = s.deduction_caller_mark();
            assert!(mark_c.is_some());
            s.note_attempt_edge(mark_c, edge.kind, edge.template, edge.args, edge.extra);
            s.note_rejected_deduction_miss(mark_c);
            s.pop_inst_frame();
            s.pop_inst_frame();
            s.replay_inst_caller_events(m2, R::Definition);
            s.pop_inst_frame();
            let res_c = take_result(s, id_c);

            // (D) Key scope over consumer_d reuses M then K.
            let consumer_d = dummy_fn_template(s, 1);
            let id_d = open_key(s);
            assert!(s.push_inst_frame(
                FrameKind::ClassInstantiation,
                consumer_d,
                consumer_d,
                Loc::INVALID
            ));
            s.replay_inst_caller_events(m, R::Definition);
            s.replay_inst_caller_events(k, R::Definition);
            s.pop_inst_frame();
            let res_d = take_result(s, id_d);

            let want = (1, vec![edge]);
            assert_eq!(res_a, want, "case A");
            assert_eq!(res_b, want, "case B");
            assert_eq!(res_c, want, "case C");
            assert_eq!(res_d, want, "case D");
        });
    }

    /// WP-4999 (`spec/ast.md` §18.9.3): key S reuses M, then instantiates K
    /// which reuses M; K still records `Inst(M)` even though S already visited
    /// M, so a second key reusing K receives M's edge and miss.
    #[test]
    fn wp4999_reuse_under_prior_caller_links_into_enclosing_instantiation() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{CallerEvent as E, InstReach as R, SubstDelegation};

        with_sema(|s| {
            let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            let e_tmpl = dummy_fn_template(s, 1);
            let edge =
                SubstDelegation { kind: SubstKind::PartialMatch, template: e_tmpl, args, extra: 0 };

            // Instantiate M with edge + miss.
            let m = dummy_fn_template(s, 1);
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, m, m, Loc::INVALID));
            s.note_attempt_edge(None, edge.kind, edge.template, edge.args, edge.extra);
            s.note_rejected_deduction_miss(None);
            s.pop_inst_frame();

            // Key S reuses M, then instantiates K which reuses M.
            let s1_tmpl = dummy_fn_template(s, 1);
            let k = dummy_fn_template(s, 1);
            assert!(s.push_inst_frame(FrameKind::AliasTemplate, s1_tmpl, s1_tmpl, Loc::INVALID));
            let s1 = s.key_scope_open(SubstKind::Alias, s1_tmpl, args, 0, None).unwrap();
            s.replay_inst_caller_events(m, R::Definition);
            assert!(s.push_inst_frame(FrameKind::ClassInstantiation, k, k, Loc::INVALID));
            s.replay_inst_caller_events(m, R::Definition);
            s.pop_inst_frame();
            assert_eq!(s.key_scopes.scopes[s1.0 as usize].misses, 1);
            assert_eq!(s.key_scopes.scopes[s1.0 as usize].delegations, vec![edge]);
            let _ = s.key_scope_close(s1, true);
            s.pop_inst_frame();

            assert_eq!(
                s.ast.written_refs.inst_caller_events(k, R::Definition),
                &[E::Inst(m, R::Definition)]
            );

            // Second key S2 reuses K and receives M's edge and miss.
            let s2_tmpl = dummy_fn_template(s, 1);
            assert!(s.push_inst_frame(FrameKind::AliasTemplate, s2_tmpl, s2_tmpl, Loc::INVALID));
            let s2 = s.key_scope_open(SubstKind::Alias, s2_tmpl, args, 0, None).unwrap();
            s.replay_inst_caller_events(k, R::Definition);
            assert_eq!(s.key_scopes.scopes[s2.0 as usize].misses, 1);
            assert_eq!(s.key_scopes.scopes[s2.0 as usize].delegations, vec![edge]);
            let _ = s.key_scope_close(s2, true);
            s.pop_inst_frame();
        });
    }

    /// WP-4999 (`spec/ast.md` §18.9.3): a `Skip` key scope or an active
    /// `key_scope_suspend` shields outer instantiations from links and events
    /// recorded inside the shielded region, while `BaseClause` scopes record
    /// into their own instantiation identically with or without an outer key.
    #[test]
    #[allow(clippy::too_many_lines, reason = "Skip, suspend, and BaseClause shielding checks")]
    fn wp4999_shielding_controls_and_nested_base_clause_parity() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{CallerEvent as E, InstReach as R, SubstDelegation};

        with_sema(|s| {
            let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            let e_tmpl = dummy_fn_template(s, 1);
            let edge =
                SubstDelegation { kind: SubstKind::PartialMatch, template: e_tmpl, args, extra: 0 };

            // (1) `key_scope_suspend` shield: outer must receive no event or link.
            let outer_susp = dummy_fn_template(s, 1);
            let inner_susp = dummy_fn_template(s, 1);
            assert!(s.push_inst_frame(
                FrameKind::ClassInstantiation,
                outer_susp,
                outer_susp,
                Loc::INVALID
            ));
            s.key_scope_suspend();
            assert!(s.push_inst_frame(
                FrameKind::ClassInstantiation,
                inner_susp,
                inner_susp,
                Loc::INVALID
            ));
            s.note_attempt_edge(None, edge.kind, edge.template, edge.args, edge.extra);
            s.note_rejected_deduction_miss(None);
            s.pop_inst_frame();
            s.key_scope_resume();
            s.pop_inst_frame();
            assert!(s.ast.written_refs.inst_caller_events(outer_susp, R::Definition).is_empty());
            assert_eq!(
                s.ast.written_refs.inst_caller_events(inner_susp, R::Definition),
                &[E::Edge(edge), E::Miss]
            );

            // (2) `Skip` key scope shield: outer must receive no event or link.
            let outer_skip = dummy_fn_template(s, 1);
            let skip_tmpl = dummy_fn_template(s, 1);
            let inner_skip = dummy_fn_template(s, 1);
            // Open an outer alias scope with the same identity so the nested one opens in Skip mode.
            assert!(s.push_inst_frame(
                FrameKind::AliasTemplate,
                skip_tmpl,
                skip_tmpl,
                Loc::INVALID
            ));
            let committed_alias =
                s.key_scope_open(SubstKind::Alias, skip_tmpl, args, 0, None).unwrap();
            assert!(s.push_inst_frame(
                FrameKind::ClassInstantiation,
                outer_skip,
                outer_skip,
                Loc::INVALID
            ));
            assert!(s.push_inst_frame(
                FrameKind::AliasTemplate,
                skip_tmpl,
                skip_tmpl,
                Loc::INVALID
            ));
            let skip_scope = s.key_scope_open(SubstKind::Alias, skip_tmpl, args, 0, None).unwrap();
            assert_eq!(s.key_scopes.scopes[skip_scope.0 as usize].mode, KeyMode::Skip);
            assert!(s.push_inst_frame(
                FrameKind::ClassInstantiation,
                inner_skip,
                inner_skip,
                Loc::INVALID
            ));
            s.note_attempt_edge(None, edge.kind, edge.template, edge.args, edge.extra);
            s.note_rejected_deduction_miss(None);
            s.pop_inst_frame();
            let _ = s.key_scope_close(skip_scope, true);
            s.pop_inst_frame();
            s.pop_inst_frame();
            let _ = s.key_scope_close(committed_alias, true);
            s.pop_inst_frame();
            assert!(s.ast.written_refs.inst_caller_events(outer_skip, R::Definition).is_empty());
            assert_eq!(
                s.ast.written_refs.inst_caller_events(inner_skip, R::Definition),
                &[E::Edge(edge), E::Miss]
            );

            // (3) `BaseClause` nested scope parity: keyless-first vs keyed-first
            // produce identical caller-event sets on `C`.
            let run_base_clause = |s: &mut Sema<'_, '_>, with_outer_key: bool| -> Vec<E> {
                let outer_key = if with_outer_key {
                    let ot = dummy_fn_template(s, 1);
                    assert!(s.push_inst_frame(FrameKind::AliasTemplate, ot, ot, Loc::INVALID));
                    Some(s.key_scope_open(SubstKind::Alias, ot, args, 0, None).unwrap())
                } else {
                    None
                };
                let c = dummy_fn_template(s, 1);
                let bc_tmpl = dummy_fn_template(s, 1);
                let m = dummy_fn_template(s, 1);
                assert!(s.push_inst_frame(FrameKind::ClassInstantiation, c, c, Loc::INVALID));
                let bc = s.key_scope_open(SubstKind::BaseClause, bc_tmpl, args, 0, None).unwrap();
                let bc_mark = s.deduction_caller_mark();
                assert!(bc_mark.is_some());
                // Direct attempt in C's base clause.
                s.note_attempt_edge(bc_mark, edge.kind, edge.template, edge.args, edge.extra);
                s.note_rejected_deduction_miss(bc_mark);
                // Nested instantiation M completing inside C's base clause.
                assert!(s.push_inst_frame(FrameKind::ClassInstantiation, m, m, Loc::INVALID));
                s.note_rejected_deduction_miss(bc_mark);
                s.pop_inst_frame();
                let _ = s.key_scope_close(bc, true);
                s.pop_inst_frame();
                if let Some(ok) = outer_key {
                    assert_eq!(s.key_scopes.scopes[ok.0 as usize].misses, 2);
                    assert_eq!(s.key_scopes.scopes[ok.0 as usize].delegations, vec![edge]);
                    let _ = s.key_scope_close(ok, true);
                    s.pop_inst_frame();
                }
                s.ast.written_refs.inst_caller_events(c, R::Definition).to_vec()
            };
            let keyless_ev = run_base_clause(s, false);
            let keyed_ev = run_base_clause(s, true);
            assert_eq!(keyless_ev.len(), 3);
            assert_eq!(keyless_ev[0], E::Edge(edge));
            assert_eq!(keyless_ev[1], E::Miss);
            assert!(matches!(keyless_ev[2], E::Inst(_, R::Definition)));
            assert_eq!(keyed_ev.len(), 3);
            assert_eq!(keyed_ev[0], E::Edge(edge));
            assert_eq!(keyed_ev[1], E::Miss);
            assert!(matches!(keyed_ev[2], E::Inst(_, R::Definition)));
        });
    }

    /// WP-4999 (`spec/ast.md` §18.9.3): every `FrameKind` mapped by
    /// `inst_reach_of` hands its events off on `pop_inst_frame` to both an
    /// enclosing keyless parent (as an `Inst` link) and a recording caller key.
    #[test]
    fn wp4999_every_reach_frame_kind_completes_to_parent_and_key() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{CallerEvent as E, InstReach as R, SubstDelegation};

        let cases = [
            (FrameKind::ClassInstantiation, R::Definition),
            (FrameKind::MemberClass, R::Definition),
            (FrameKind::VarTemplateInstantiation, R::Definition),
            (FrameKind::VarTemplateInit, R::Initializer),
            (FrameKind::StaticDataMember, R::Initializer),
            (FrameKind::FunctionSpec, R::Body),
            (FrameKind::MemberFunction, R::Body),
        ];

        with_sema(|s| {
            let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            for (kind, reach) in cases {
                let e_tmpl = dummy_fn_template(s, 1);
                let edge = SubstDelegation {
                    kind: SubstKind::PartialMatch,
                    template: e_tmpl,
                    args,
                    extra: 0,
                };

                // (1) Keyless parent receives `Inst(child, reach)`.
                let parent = dummy_fn_template(s, 1);
                let child = dummy_fn_template(s, 1);
                assert!(s.push_inst_frame(
                    FrameKind::ClassInstantiation,
                    parent,
                    parent,
                    Loc::INVALID
                ));
                assert!(s.push_inst_frame(kind, child, child, Loc::INVALID));
                s.note_attempt_edge(None, edge.kind, edge.template, edge.args, edge.extra);
                s.note_rejected_deduction_miss(None);
                s.pop_inst_frame();
                s.pop_inst_frame();
                assert_eq!(
                    s.ast.written_refs.inst_caller_events(parent, R::Definition),
                    &[E::Inst(child, reach)],
                    "parent link missing for {kind:?}"
                );

                // (2) Recording key receives edge and miss on `pop_inst_frame`.
                let key_tmpl = dummy_fn_template(s, 1);
                let child2 = dummy_fn_template(s, 1);
                assert!(s.push_inst_frame(
                    FrameKind::AliasTemplate,
                    key_tmpl,
                    key_tmpl,
                    Loc::INVALID
                ));
                let ks = s.key_scope_open(SubstKind::Alias, key_tmpl, args, 0, None).unwrap();
                let mark = s.deduction_caller_mark();
                assert!(mark.is_some());
                assert!(s.push_inst_frame(kind, child2, child2, Loc::INVALID));
                s.note_attempt_edge(mark, edge.kind, edge.template, edge.args, edge.extra);
                s.note_rejected_deduction_miss(mark);
                assert_eq!(
                    s.key_scopes.scopes[ks.0 as usize].misses, 0,
                    "miss counted only on frame completion for {kind:?}"
                );
                s.pop_inst_frame();
                assert_eq!(
                    s.key_scopes.scopes[ks.0 as usize].misses, 1,
                    "miss must arrive on frame completion for {kind:?}"
                );
                assert_eq!(
                    s.key_scopes.scopes[ks.0 as usize].delegations,
                    vec![edge],
                    "edge must arrive for {kind:?}"
                );
                let _ = s.key_scope_close(ks, true);
                s.pop_inst_frame();
            }
        });
    }

    /// WP-5039 (`spec/ast.md` §18.9.3): a deep nested chain of withheld
    /// `VarInit` / `ConstexprBody` scopes that each reuse an earlier
    /// instantiation chain and complete into their parent scales linearly in
    /// `inst_event_work()` (4x depth -> ~4x work) while still delivering every
    /// delegation and miss to an enclosing non-nested key scope.
    #[test]
    fn wp5039_nested_scope_chain_scales_linearly() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{CallerEvent as E, InstReach as R, SubstDelegation};

        let run_chain = |n: usize, kind: SubstKind, frame_kind: FrameKind| -> u64 {
            let mut measured = 0u64;
            with_sema(|s| {
                let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
                let mut r_decls = Vec::with_capacity(n);
                let mut edges = Vec::with_capacity(n);
                // Build R<0>..R<n-1> chain where R<k> links Inst(R<k-1>) + Edge(D_k).
                for k in 0..n {
                    let r = dummy_fn_template(s, 1);
                    let e_tmpl = dummy_fn_template(s, 1);
                    let edge = SubstDelegation {
                        kind: SubstKind::PartialMatch,
                        template: e_tmpl,
                        args,
                        extra: 0,
                    };
                    if k > 0 {
                        let _ = s.ast.written_refs.note_inst_caller_event(
                            r,
                            R::Definition,
                            E::Inst(r_decls[k - 1], R::Definition),
                        );
                    }
                    let _ =
                        s.ast.written_refs.note_inst_caller_event(r, R::Definition, E::Edge(edge));
                    r_decls.push(r);
                    edges.push(edge);
                }

                // Enclosing non-nested key scope (e.g. Deduction / Alias) that
                // must receive all `n` delegations once the nested chain unwinds.
                let outer_tmpl = dummy_fn_template(s, 1);
                assert!(s.push_inst_frame(
                    FrameKind::AliasTemplate,
                    outer_tmpl,
                    outer_tmpl,
                    Loc::INVALID
                ));
                let outer_ks =
                    s.key_scope_open(SubstKind::Alias, outer_tmpl, args, 0, None).unwrap();

                super::reset_inst_event_work();
                let mut nested_scopes = Vec::with_capacity(n);
                for k in (0..n).rev() {
                    let node = dummy_fn_template(s, 1);
                    assert!(s.push_inst_frame(frame_kind, node, node, Loc::INVALID));
                    let ks = s.key_scope_open(kind, node, args, 0, None).unwrap();
                    // Each level reuses `R<k>` (already instantiated).
                    s.replay_inst_caller_events(r_decls[k], R::Definition);
                    nested_scopes.push(ks);
                }
                // Unwind: each nested scope is withheld (`misses = 1`), then its
                // frame completes and delivers one O(1) link to the parent.
                while let Some(ks) = nested_scopes.pop() {
                    s.key_scopes.scopes[ks.0 as usize].misses = 1;
                    let _ = s.key_scope_close(ks, true);
                    s.pop_inst_frame();
                }
                measured = super::inst_event_work();
                assert_eq!(
                    s.key_scopes.scopes[outer_ks.0 as usize].delegations, edges,
                    "enclosing non-nested scope must receive all {n} delegations in exact order"
                );
                let _ = s.key_scope_close(outer_ks, true);
                s.pop_inst_frame();
            });
            measured
        };

        for (kind, frame_kind) in [
            (SubstKind::VarInit, FrameKind::StaticDataMember),
            (SubstKind::ConstexprBody, FrameKind::FunctionSpec),
        ] {
            let small = run_chain(50, kind, frame_kind);
            let big = run_chain(200, kind, frame_kind);
            assert!(small > 0);
            assert!(
                big <= small * 5,
                "{kind:?} chain work must scale linearly: 50 -> {small}, 200 -> {big}"
            );
        }
    }

    /// WP-5039 (`spec/ast.md` §18.9.3, §18.9.4): a rejected attempt's root
    /// rule charges its nested caller only when no miss reached the caller
    /// since the mark, counted as main's eager visit counted it. `X` holds a
    /// miss; `Y` links `X` (and, in the variants, `Z` holding its own miss).
    /// Main 436457b7 gives 2 in every case: `X` given before the mark, then
    /// `Y` adds no miss (`X` was visited), so the attempt charges; `Y` linking
    /// a new `Z` adds one and the attempt does not charge; a discarded probe
    /// that gave `Z` leaves `Z` to `Y` again. Case 4 pins the probe's
    /// truncation of the miss walk: the probe gave `Z` and is discarded, then
    /// `Y` links only `X`, so the attempt charges (a stale walk entry for `Z`
    /// would decline it).
    #[test]
    fn wp5039_rejected_root_rule_counts_queued_misses_like_main() {
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{CallerEvent as E, InstReach as R, SubstDelegation};

        with_sema(|s| {
            let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            let edge = |s: &mut Sema<'_, '_>| SubstDelegation {
                kind: SubstKind::PartialMatch,
                template: dummy_fn_template(s, 1),
                args,
                extra: 0,
            };
            // An instantiation `of` whose caller events are a keyless edge,
            // then `links` reused in order, then a miss when `miss`.
            let build = |s: &mut Sema<'_, '_>, links: &[DeclId], miss: bool| {
                let of = dummy_fn_template(s, 1);
                let e = edge(s);
                assert!(s.push_inst_frame(FrameKind::ClassInstantiation, of, of, Loc::INVALID));
                s.note_attempt_edge(None, e.kind, e.template, e.args, e.extra);
                for &l in links {
                    s.replay_inst_caller_events(l, R::Definition);
                }
                if miss {
                    s.note_rejected_deduction_miss(None);
                }
                s.pop_inst_frame();
                of
            };
            for (kind, frame_kind) in [
                (SubstKind::BaseClause, FrameKind::ClassInstantiation),
                (SubstKind::VarInit, FrameKind::StaticDataMember),
                (SubstKind::ConstexprBody, FrameKind::FunctionSpec),
            ] {
                // (Y links X, Y links Z, probe gives Z first, Y links nothing,
                // probe gives Z first and Y links X only)
                for case in 0..5 {
                    let x = build(s, &[], true);
                    let z = build(s, &[], true);
                    let y = match case {
                        0 | 4 => build(s, &[x], false),
                        1 | 2 => build(s, &[x, z], false),
                        _ => build(s, &[], false),
                    };
                    if case != 3 {
                        let ev = s.ast.written_refs.inst_caller_events(y, R::Definition);
                        assert_eq!(ev[1], E::Inst(x, R::Definition));
                    }
                    let node = dummy_fn_template(s, 1);
                    assert!(s.push_inst_frame(frame_kind, node, node, Loc::INVALID));
                    let ks = s.key_scope_open(kind, node, args, 0, None).unwrap();
                    s.replay_inst_caller_events(x, R::Definition);
                    let mark = s.deduction_caller_mark();
                    assert_eq!(mark.map(|m| m.index), Some(ks.0));
                    if case == 2 || case == 4 {
                        // A probe gives `Z`, a rejected attempt inside it does
                        // not charge (`Z` is new), and the probe is discarded.
                        let probe = s.key_scope_mark();
                        s.replay_inst_caller_events(z, R::Definition);
                        s.note_rejected_deduction_miss(mark);
                        s.key_scope_truncate(probe);
                    }
                    s.replay_inst_caller_events(y, R::Definition);
                    s.note_rejected_deduction_miss(mark);
                    let mut sc = s.key_scopes.scopes.pop().unwrap();
                    s.materialize_scope_inst_events(&mut sc);
                    let misses = sc.misses;
                    s.key_scopes.scopes.push(sc);
                    let _ = s.key_scope_close(ks, true);
                    s.pop_inst_frame();
                    assert_eq!(misses, 2, "{kind:?} case {case}");
                }
            }
        });
    }

    /// WP-5039 r2 (`spec/ast.md` §18.9.3): a nested key's delegations stay in
    /// source order whether the instantiation it reaches between two direct
    /// attempts was instantiated under it (completion) or earlier (reuse,
    /// queued lazily): the queued root takes its slot when queued. Covers the
    /// three nested kinds, a root reached twice (the first slot wins), a root
    /// already reached as an earlier root's descendant, a direct delegation
    /// the expansion already gave, misses, and a discarded probe dropping a
    /// root queued after its mark.
    #[test]
    #[allow(clippy::too_many_lines, reason = "three kinds x two instantiation orders")]
    fn wp5039_nested_key_delegations_keep_source_order() {
        use super::KeyScopeMark;
        use kiln_ast::QualType;
        use kiln_ast::types::TemplateArg;
        use kiln_ast::written_refs::{CallerEvent as E, InstReach as R, SubstDelegation};

        with_sema(|s| {
            let args = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
            let edge = |s: &mut Sema<'_, '_>| SubstDelegation {
                kind: SubstKind::PartialMatch,
                template: dummy_fn_template(s, 1),
                args,
                extra: 0,
            };
            let (f, g, h, h2, p) = (edge(s), edge(s), edge(s), edge(s), edge(s));
            let attempt = |s: &mut Sema<'_, '_>, mark: Option<KeyScopeMark>, e: SubstDelegation| {
                s.note_attempt_edge(mark, e.kind, e.template, e.args, e.extra);
            };
            for (kind, frame_kind) in [
                (SubstKind::BaseClause, FrameKind::ClassInstantiation),
                (SubstKind::VarInit, FrameKind::StaticDataMember),
                (SubstKind::ConstexprBody, FrameKind::FunctionSpec),
            ] {
                let mut results = Vec::new();
                for reuse in [false, true] {
                    // X: an edge `h` and a miss. Y: an edge `h2`, then X.
                    let x = dummy_fn_template(s, 1);
                    let y = dummy_fn_template(s, 1);
                    let build_x = |s: &mut Sema<'_, '_>, mark: Option<KeyScopeMark>| {
                        assert!(s.push_inst_frame(
                            FrameKind::ClassInstantiation,
                            x,
                            x,
                            Loc::INVALID
                        ));
                        attempt(s, mark, h);
                        s.note_rejected_deduction_miss(mark);
                        s.pop_inst_frame();
                    };
                    if reuse {
                        build_x(s, None);
                    }
                    assert!(s.push_inst_frame(FrameKind::ClassInstantiation, y, y, Loc::INVALID));
                    attempt(s, None, h2);
                    s.replay_inst_caller_events(x, R::Definition);
                    s.pop_inst_frame();
                    if reuse {
                        assert_eq!(
                            s.ast.written_refs.inst_caller_events(y, R::Definition),
                            &[E::Edge(h2), E::Inst(x, R::Definition)]
                        );
                    }

                    let node = dummy_fn_template(s, 1);
                    assert!(s.push_inst_frame(frame_kind, node, node, Loc::INVALID));
                    let ks = s.key_scope_open(kind, node, args, 0, None).unwrap();
                    let mark = s.deduction_caller_mark();
                    assert_eq!(mark.map(|m| m.index), Some(ks.0));
                    attempt(s, mark, f);
                    if reuse {
                        s.replay_inst_caller_events(x, R::Definition);
                    } else {
                        build_x(s, mark);
                    }
                    attempt(s, mark, g);
                    // A probe that queues a root and is discarded leaves no trace.
                    let probe = s.key_scope_mark();
                    s.replay_inst_caller_events(y, R::Definition);
                    attempt(s, mark, p);
                    s.key_scope_truncate(probe);
                    s.replay_inst_caller_events(x, R::Definition);
                    attempt(s, mark, h);
                    s.replay_inst_caller_events(y, R::Definition);

                    let mut sc = s.key_scopes.scopes.pop().unwrap();
                    s.materialize_scope_inst_events(&mut sc);
                    results.push((sc.misses, sc.delegations.clone()));
                    s.key_scopes.scopes.push(sc);
                    let _ = s.key_scope_close(ks, true);
                    s.pop_inst_frame();
                }
                let want = (1, vec![f, h, g, h2]);
                assert_eq!(results[0], want, "{kind:?}: X completed under the key");
                assert_eq!(results[1], want, "{kind:?}: X reused");
            }
        });
    }
}
