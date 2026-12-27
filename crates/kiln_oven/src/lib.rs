//! The Oven: constant evaluator (bytecode compiler, VM, abstract memory model, `std::meta` runtime).
//!
//! See `docs/ARCHITECTURE.md` and `spec/oven.md` for the contract
//! this crate implements. M2 covers the C-like subset: integers of every
//! width, floating types, enums, pointers, arrays, structs and unions
//! (with bit-fields), all C control flow, calls and recursion.
//!
//! The pipeline: [`Oven::evaluate`] compiles the expression to a KBC thunk
//! (`compile`), the functions it calls are compiled lazily on first call,
//! the VM (`vm`) runs it against the abstract memory (`mem`), and the
//! result is frozen into the AST's `ConstStore` (`value`). Everything the
//! Oven builds (types, code, thawed constants, the memo cache) is kept for
//! the translation unit; the frame memory is reset after each evaluation.
#![forbid(unsafe_code)]
#![allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::struct_excessive_bools,
    clippy::too_many_arguments,
    clippy::unreadable_literal,
    clippy::match_same_arms,
    clippy::cast_precision_loss,
    clippy::cast_lossless,
    clippy::needless_pass_by_value,
    clippy::items_after_statements,
    clippy::wildcard_imports,
    clippy::enum_glob_use,
    clippy::float_cmp,
    clippy::single_match_else,
    clippy::unused_self,
    reason = "an interpreter: wide matches over opcodes and kinds, bit-level arithmetic"
)]

pub mod apfloat;
mod arith;
mod bigint;
mod compile;
mod complex;
mod failure;
mod frame;
mod hooks;
mod host;
mod kbc;
mod leaf;
mod mem;
mod memo;
mod memptr;
mod meta;
mod notes;
pub mod profile;
mod reclaim;
pub mod report;
mod session;
mod snap;
mod softfloat;
mod split;
mod stats;
#[cfg(feature = "op-stats")]
pub mod trial_stats;
mod ty;
mod value;
mod vm;

use std::time::Instant;

pub use kiln_ast::class::{Subobject, SubobjectId};
use kiln_ast::consts::ConstStore;
use kiln_ast::expr::{ExprKind, StorageDuration};
use kiln_ast::types::RecordLayout;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_diag::Diag;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

pub use failure::{EvalFailure, FailKind, Note, Overflow};

/// The verdict on an automatic variable's initializer at its declaration
/// ([`Oven::automatic_init_folds`], spec/ast.md §25.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomaticInit {
    /// A constant initializer, with its value.
    Constant(ConstValueId),
    /// Not constant; it folds to this value outside a constant expression.
    Folds(FoldValue),
    /// A reference that is not constant and folds outside a constant
    /// expression.
    FoldsReference,
    /// Neither: no later read evaluates it.
    NotConstant,
}

/// Behaviour a checked non-silent manifest evaluation at `-fclang-compat=22`
/// rejects that a silent fold relied on to produce its value (spec/oven.md
/// "Checked silent folds", WP-3772).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FoldFlags(u8);

impl FoldFlags {
    /// No rejected behaviour was relied on.
    pub const NONE: Self = Self(0);
    /// An out-of-range conversion to an unscoped enumeration without a fixed
    /// underlying type ([expr.static.cast]/10, WP-394), or a read of a
    /// pre-evaluated out-of-range enum constant.
    pub const ENUM_RANGE: Self = Self(1 << 0);
    /// An operation disallowed in a core constant expression (`Op::Cce`) that
    /// a non-manifest fold continued past (such as `reinterpret_cast` or an
    /// equivalent pointer/integer cast, non-constexpr C library functions in
    /// C++, pre-C++20 non-constexpr trivial default constructors or
    /// `new`/`delete`, or C flexible array member decay).
    pub const NON_CONSTANT_OP: Self = Self(1 << 1);
    /// A lax read of a `const` variable not usable in constant expressions or
    /// of a refolded non-constant initializer (`fold_rvalue`), or a fold-mode
    /// redirect of a lambda capture or P2686-unrepresentable variable.
    pub const LAX_READ: Self = Self(1 << 2);
    /// An explicit codegen/C-static fold extension (`set_fold_float_ub`,
    /// `set_fold_leaks`, `set_fold_c_static`) was relied on.
    pub const FOLD_EXTENSION: Self = Self(1 << 3);

    /// Raw 4-bit mask (`0..=0xF`).
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[inline]
    pub(crate) const fn from_bits(bits: u8) -> Self {
        Self(bits & 0x0F)
    }

    /// True when no rejected behaviour was relied on.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// True when any rejected behaviour was relied on.
    #[inline]
    pub const fn any(self) -> bool {
        self.0 != 0
    }

    /// True when every bit in `other` is set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// True when any bit in `other` is set in `self`.
    #[inline]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Bitwise union of two flag sets.
    #[inline]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl std::ops::BitOr for FoldFlags {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for FoldFlags {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl std::ops::BitAnd for FoldFlags {
    type Output = Self;
    #[inline]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

/// How a checked silent fold handles reliance on behaviour a checked
/// evaluation rejects (spec/oven.md "Checked silent folds", WP-3772).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoldPolicy {
    /// Return the value together with [`FoldFlags`] recording any rejected
    /// behaviour relied on.
    Report,
    /// Decline with `None` if the evaluation relied on any rejected behaviour.
    Strict,
}

/// The value produced by a checked silent fold, together with [`FoldFlags`]
/// recording whether the evaluation relied on behaviour a checked evaluation
/// rejects (spec/oven.md "Checked silent folds", WP-3772).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldValue {
    /// The folded constant value.
    pub value: ConstValueId,
    /// Rejected behaviours relied on during the evaluation ([`FoldFlags::NONE`]
    /// when none).
    pub flags: FoldFlags,
}

impl FoldValue {
    /// True when the evaluation relied on any behaviour a checked evaluation
    /// rejects.
    #[inline]
    pub const fn relied_on_rejected(self) -> bool {
        self.flags.any()
    }

    /// Returns `Some(self.value)` iff no rejected behaviour was relied on,
    /// otherwise `None`.
    #[inline]
    pub const fn strict_value(self) -> Option<ConstValueId> {
        if self.flags.is_empty() { Some(self.value) } else { None }
    }
}

/// One node of a tree of extended temporaries. Keep a node even when
/// only the start can initialize it, so its whole tree stays together.
struct TemporaryInit {
    decl: DeclId,
    init: Option<ExprId>,
    parent: Option<DeclId>,
}

/// The extended temporaries of `var`, inner ones first.
fn unvalued_temporaries(ast: &Ast, init: ExprId, var: DeclId) -> Vec<TemporaryInit> {
    let mut out = Vec::new();
    let mut work = vec![(init, None)];
    let mut children = Vec::new();
    while let Some((e, mut parent)) = work.pop() {
        match ast.exprs.get(e).kind() {
            ExprKind::LambdaExpr | ExprKind::StmtExpr | ExprKind::RequiresExpr => continue,
            // An argument rebuilt for this use has temporaries of its own.
            ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => {
                work.extend(ast.exprs.default_arg_rewritten(e).map(|x| (x, parent)));
                continue;
            }
            ExprKind::MaterializeTemporaryExpr => {
                let x = ast.exprs.operand(e);
                if let Some(t) = ast.exprs.lifetime_extended_temporary(e)
                    && let Some(l) = ast.decls.lifetime_extended(t)
                    && l.value.is_none()
                    && ast.first(l.extending) == ast.first(var)
                    && matches!(
                        ast.exprs.temporary_storage(e),
                        StorageDuration::Static | StorageDuration::Thread
                    )
                {
                    let dynamic = ast.needs_destruction(ast.exprs.get(x).ty())
                        || value::holding_object(ast, t).is_some();
                    out.push(TemporaryInit { decl: t, init: (!dynamic).then_some(x), parent });
                    parent = Some(t);
                }
            }
            _ => {}
        }
        ast.exprs.children_into(e, &ast.lists, &mut children);
        work.extend(children.drain(..).map(|x| (x, parent)));
    }
    out.reverse();
    out
}

/// Applies `policy` to a completed silent fold result and its reliance flags.
#[inline]
fn apply_fold_policy(
    value: Option<ConstValueId>,
    flags: FoldFlags,
    policy: FoldPolicy,
) -> Option<FoldValue> {
    let value = value?;
    if policy == FoldPolicy::Strict && flags.any() {
        None
    } else {
        Some(FoldValue { value, flags })
    }
}

/// The result of [`Oven::static_init`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StaticInitEval {
    /// A constant initializer ([basic.start.static]/2), with its value.
    Constant(ConstValueId),
    /// Not a constant initializer; the fallback fold's value
    /// ([basic.start.static]/3).
    Folded(ConstValueId),
    /// Not a constant initializer only because the evaluation, which has a
    /// value, relied on a behaviour clang notes ([`Oven::static_init`]); the
    /// fallback fold, whatever the type, was not asked for.
    Noted,
    /// Neither: why the constant initialization failed.
    NotConstant(FailKind),
}
pub use frame::{FrameEval, FrameObject};
use host::HostMode;
pub use host::{HostCalls, HostError, HostOut};
pub use meta::materialize::{ExcCtor, MetaThrow, Shape};
pub use meta::member_cache::{
    CachedList, MemberCache, MemberEntry, MemberList, filter_members, member_kind,
};
pub use meta::{
    AccessOp, AnnotOp, DefineOp, Dms, ExtOp, MAX_META_ARGS, MemberOp, MetaCtx, MetaError,
    MetaErrorKind, MetaOp, MetaOut, OptionsPlan, OvenFault, Purity, QueryOp, RawOptions, TemplOp,
    TraitOp, ValueOp, info_arg, info_value_arg,
};
pub use notes::FrameMark;
pub use session::{
    CANCEL_INTERVAL, CancelToken, NestedCost, RELEASE_FLOOR, ResultReadError, RunBudget, RunFault,
    RunOutcome, RunRaw, SessUnit, UNCAUGHT_SCALARS,
};
pub use stats::{EvalRecord, EvalStats, EvalTotals, JobTotals};

/// Whether this build checks every trial-fold walk against the full path
/// (the `leaf-check` feature; then the walk saves no thunk compile).
#[doc(hidden)]
pub const LEAF_CHECK: bool = cfg!(feature = "leaf-check");
pub use value::automatic_referent;

use compile::{Func, Global, Site, TrapInfo};
use mem::Memory;
use memo::Memo;
use ty::Types;
use vm::Frame;

/// Resource limits of one top-level evaluation (spec/oven.md "Limits").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Statements executed (clang's `-fconstexpr-steps`, default 1048576).
    pub steps: u64,
    /// Nested calls (clang's `-fconstexpr-depth`, default 512).
    pub depth: u32,
    /// Live abstract-memory bytes (`-fconstexpr-memory`, a kiln extension).
    pub bytes: u64,
    /// Entries of the memoization cache (0 disables it).
    pub memo_entries: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Budget { steps: 1_048_576, depth: 512, bytes: 256 << 20, memo_entries: 4096 }
    }
}

/// Why an expression is being evaluated (the `kind` of a report line).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EvalKind {
    /// The condition of a `static_assert`.
    StaticAssert,
    /// The initializer of a `constexpr`/`constinit` variable or a constant
    /// initialization.
    Init,
    /// A template argument.
    TemplateArg,
    /// An immediate invocation.
    Consteval,
    /// The condition of an `if constexpr`.
    IfConstexpr,
    /// An atomic constraint of a concept or `requires` clause
    /// ([temp.constr.atomic]/3).
    Constraint,
    /// Array bounds, enumerator values, `case` labels, bit-field widths, ...
    Other,
    /// The evaluation of a consteval block ([dcl.pre], P3289R1): the one
    /// plainly constant-evaluated context (spec/consteval-blocks.md §3).
    ConstevalBlock,
}

impl EvalKind {
    /// The report spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            EvalKind::StaticAssert => "static_assert",
            EvalKind::Init => "init",
            EvalKind::TemplateArg => "template_arg",
            EvalKind::Consteval => "consteval",
            EvalKind::IfConstexpr => "if_constexpr",
            EvalKind::Constraint => "constraint",
            EvalKind::Other => "other",
            EvalKind::ConstevalBlock => "consteval_block",
        }
    }
}

/// The context of an evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalContext {
    /// What is evaluated (for the report).
    pub kind: EvalKind,
    /// The construct's location (for the report).
    pub loc: Loc,
    /// The variable whose initializer this is, if any: names the result
    /// object in notes and guards against self-reference.
    pub object: Option<DeclId>,
    /// Whether a cast of an out-of-range value to an unscoped enumeration
    /// without a fixed underlying type is reported (as the
    /// `-Wenum-constexpr-conversion` error, through
    /// [`SemaBridge::diag`]; the evaluation goes on with the value).
    /// clang 19 checks only where it evaluates a constant expression
    /// proper: a `constexpr` variable's initializer, a converted constant
    /// expression (`case` labels, enumerators of a fixed-type enumeration,
    /// template arguments), immediate invocations and `if constexpr`
    /// conditions — not integral constant expressions (`static_assert`,
    /// array bounds, bit-field widths) or other initializers.
    pub enum_range_check: bool,
    /// Whether the evaluation is plainly constant-evaluated: the
    /// corresponding expression of a consteval-block-declaration
    /// ([expr.const.core]/2.32, P3289R1), the only context in which an
    /// injected declaration may be produced (spec/consteval-blocks.md §3).
    /// Not inherited by nested evaluations ([`Oven::plain`]).
    pub plain: bool,
}

impl EvalContext {
    /// A context of `kind` at `loc` (enumeration ranges are checked for
    /// template arguments, immediate invocations, `if constexpr` and
    /// atomic constraints).
    pub fn new(kind: EvalKind, loc: Loc) -> Self {
        let enum_range_check = matches!(
            kind,
            EvalKind::TemplateArg
                | EvalKind::Consteval
                | EvalKind::IfConstexpr
                | EvalKind::Constraint
        );
        EvalContext { kind, loc, object: None, enum_range_check, plain: false }
    }

    /// The initializer of the `constexpr` variable `var` (enumeration
    /// ranges are checked; clear [`EvalContext::enum_range_check`] for a
    /// `constinit` variable that is not `constexpr`).
    pub fn init(var: DeclId, loc: Loc) -> Self {
        EvalContext {
            kind: EvalKind::Init,
            loc,
            object: Some(var),
            enum_range_check: true,
            plain: false,
        }
    }

    /// A converted constant expression ([expr.const]/12) that is not a
    /// template argument (a `case` label, an enumerator of an enumeration
    /// with a fixed underlying type): reported as [`EvalKind::Other`],
    /// with enumeration ranges checked.
    pub fn converted(loc: Loc) -> Self {
        EvalContext {
            kind: EvalKind::Other,
            loc,
            object: None,
            enum_range_check: true,
            plain: false,
        }
    }

    /// The evaluation of the consteval block at `loc`: plainly
    /// constant-evaluated ([`EvalContext::plain`]).
    pub fn consteval_block(loc: Loc) -> Self {
        EvalContext {
            kind: EvalKind::ConstevalBlock,
            loc,
            object: None,
            enum_range_check: true,
            plain: true,
        }
    }

    /// `self` with [`EvalContext::enum_range_check`] set to `on`.
    #[must_use]
    pub fn with_enum_range_check(mut self, on: bool) -> Self {
        self.enum_range_check = on;
        self
    }
}

/// What the Oven needs from sema. The Oven never holds a borrow of the
/// AST across calls: sema may mutate it (instantiation on demand,
/// interning constants) between and during evaluations.
pub trait SemaBridge {
    /// The AST (re-borrowed per use, never held).
    fn ast(&self) -> &Ast;
    /// The translation unit's sources, for the `F:L:C` of an unnamed
    /// class a note names (`(anonymous union at F:L:C)`, WP-773). The
    /// default has none, and the location is left out.
    fn sources(&self) -> Option<&kiln_source::SourceManager> {
        None
    }
    /// The body of function `f`'s definition, instantiating it if needed;
    /// for an implicit or defaulted special member this defines it on
    /// demand (sema's `define_implicit_*`, spec/sema-class.md §4.5).
    /// Called while an evaluation runs (the first call of `f`); sema may
    /// evaluate nested constant expressions with `oven` meanwhile
    /// (R-OVEN-1: spec/oven.md "Nested evaluation").
    fn ensure_body(&mut self, f: DeclId, oven: &mut Oven) -> Option<StmtId>;
    /// A function-pointer call resolved to `f` in a run that records
    /// indirect body reads.
    fn observe_indirect_call(&mut self, _f: DeclId) {}
    /// The translation unit's language standard as its year (1998, 2003,
    /// 2011, ..., 2026): the rules that depend on the language mode
    /// (P2747 placement new outside namespace std in C++26). The default
    /// is C++26.
    fn cxx_year(&self) -> u32 {
        2026
    }
    /// Whether function `f` is non-throwing ([except.spec]/2), resolving
    /// its exception specification if needed (which may evaluate nested
    /// constant expressions with `oven`). An exception leaving it ends a
    /// constant evaluation (P3068). The default is potentially-throwing.
    fn is_nothrow(&mut self, f: DeclId, oven: &mut Oven) -> bool {
        let _ = (f, oven);
        false
    }
    /// Whether the translation unit is C (WP-1311: a C library builtin's
    /// call is then evaluated without the C++11 "non-constexpr function"
    /// note, clang `VisitBuiltinCallExpr`'s `CPlusPlus11` test).
    fn is_c(&self) -> bool {
        false
    }
    /// Whether the translation unit is C++26 or later.
    fn cxx26(&self) -> bool {
        self.cxx_year() >= 2026
    }
    /// Whether the translation unit is C++23 or later.
    fn cxx23(&self) -> bool {
        self.cxx_year() >= 2023
    }
    /// Whether variable `d` is an implicit variable of an expansion
    /// statement being expanded (its `__range`, `__begin`, `__end` and
    /// `__iter`; [stmt.expand]/5.2): a C++26 construct (an extension
    /// before C++26), so their constant evaluation follows C++26 in
    /// every language mode: the automatic objects of the function are
    /// constexpr-referenceable from their initializing declarations
    /// (P2686R5). Consulted only where a reference variable is first
    /// resolved or a pointer frozen, and only below the mode that has
    /// the rule. The default is none.
    fn expansion_var(&self, d: DeclId) -> bool {
        let _ = d;
        false
    }
    /// [`SemaBridge::expansion_var`], or an expansion statement's
    /// for-range-declaration being initialized from its element
    /// (`for-range-declaration = *iter;`, [stmt.expand]/5): automatic
    /// objects are constexpr-referenceable from its initializing
    /// declaration in every mode (P2686R5). The default is none.
    fn expansion_referenceable(&self, d: DeclId) -> bool {
        self.expansion_var(d)
    }
    /// Whether the P4101R1 consteval-only value model is in force (C++26
    /// with reflection; spec/reflection-repr.md §6): a constant
    /// expression's value may then point to, refer to or name an
    /// immediate function ([expr.const.const]/4 no longer restricts it;
    /// the object holding it is an immediate object, which sema checks).
    /// Without it, the pre-P4101R1 permitted-result rule applies (clang's
    /// `note_consteval_address_accessible`).
    fn consteval_only_values(&self) -> bool {
        false
    }
    /// Where function contract assertions are checked (spec/contracts.md
    /// §6.4, WP-1485): a constant evaluation checks a kind wherever run
    /// time would. The default checks every kind in the called function.
    fn contract_checks(&self) -> kiln_ast::stmt::ContractChecks {
        kiln_ast::stmt::ContractChecks::default()
    }
    /// The layout of a complete record (via `kiln_abi`); `None` while the
    /// class is incomplete (no definition, or still being defined).
    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout>;
    /// `__builtin_is_corresponding_member` (`m2` is `Some`: whether the
    /// data members `m1` of class `s1` and `m2` of class `s2` correspond,
    /// [meta.member]/4) or `__builtin_is_pointer_interconvertible_with_class`
    /// (`m2` is `None`: whether an `s1` object is pointer-interconvertible
    /// with its member `m1`, [meta.member]/2); `kiln_abi::layout::compat`
    /// (WP-1472). The default is false.
    fn member_layout(
        &mut self,
        s1: QualType,
        s2: QualType,
        m1: DeclId,
        m2: Option<DeclId>,
    ) -> bool {
        let _ = (s1, s2, m1, m2);
        false
    }
    /// `(size, align)` in bytes of a type the Oven has no value model
    /// for (a vector type or an attributed typedef: spec/oven.md "Interface"),
    /// via `kiln_abi`, so `sizeof`/`alignof` agree with layout. `_BitInt(N)`
    /// derives its target size and alignment from `Ast::types().target()` when
    /// this returns `(0, _)`, so bridges do not need to override it for
    /// `_BitInt` scalars. The default is unknown (`(0, 1)`).
    fn opaque_size_align(&mut self, ty: QualType) -> (u64, u32) {
        let _ = ty;
        (0, 1)
    }
    /// The alignment in bytes of variable `d`'s object (clang
    /// `ASTContext::getDeclAlign`: its `alignas`/`aligned`, else its
    /// type's, raised by the target's large-array rule), for the
    /// `__builtin_assume_aligned` check. The default 0 means the type's
    /// alignment.
    fn decl_align(&mut self, d: DeclId) -> u64 {
        let _ = d;
        0
    }
    /// `alignof` of an expression naming declaration `d` (a variable or
    /// data member: [expr.alignof] as clang's `GetAlignOfExpr`, which is
    /// `ASTContext::getDeclAlign(d, /*ForAlignof=*/true)`, so `alignas`
    /// on the declaration counts). The default 0 means the type's
    /// alignment.
    fn alignof_decl(&mut self, d: DeclId) -> u64 {
        let _ = d;
        0
    }
    /// The final overrider of virtual function `method` called on the
    /// subobject `at` of an object whose most-derived class is
    /// `most_derived`, with the subobject the overrider is a member of
    /// ([class.virtual]/2; spec/sema-class.md §3.5). `None` when there is
    /// no unique final overrider (diagnosed by sema at the class's `}`).
    fn final_overrider(
        &mut self,
        most_derived: DeclId,
        at: SubobjectId,
        method: DeclId,
    ) -> Option<(DeclId, SubobjectId)>;
    /// The base-class subobject graph of complete class `record`, indexed
    /// by [`SubobjectId`] (spec/sema-class.md §3.5): the currency of the
    /// Oven's base-class pointer paths.
    fn subobjects(&mut self, record: DeclId) -> &[Subobject];
    /// The constant store results are frozen into.
    fn consts(&mut self) -> &mut ConstStore;
    /// Emits a diagnostic (unused by M2 evaluation, which returns notes).
    fn diag(&mut self, d: Diag);
    /// Records the constant value of lifetime-extended temporary `t` (a
    /// `LifetimeExtendedTemporary` with static storage duration, frozen
    /// with its extending variable's initializer: `LetData.value`,
    /// write-once — a second write of the same temporary is ignored). A
    /// bridge without a mutable AST (tests) may ignore it: reads of the
    /// temporary from later evaluations then see an external object.
    fn set_temporary_value(&mut self, t: DeclId, v: ConstValueId) {
        let _ = (t, v);
    }
    /// The type `t&` (interned in the bridge's AST): the type of the
    /// address a glvalue immediate invocation's value is frozen as
    /// ([`Oven::evaluate`], WP-640). A bridge without a mutable AST
    /// (tests) may return `None`: such an invocation is then frozen as
    /// the value it designates.
    /// The `const std::source_location::__impl *` value of
    /// `__builtin_source_location()` `own`, written directly in an
    /// immediate invocation of the default argument (or default member
    /// initializer) used by `at`, evaluated for that use: `own`'s file,
    /// line and column with `at`'s function (clang's rebuilt
    /// `SourceLocExpr`; spec/oven.md, Builtins). `None` (the default):
    /// the use's values.
    fn srcloc_object_at(&mut self, own: ExprId, at: ExprId) -> Option<ConstValueId> {
        let _ = (own, at);
        None
    }

    fn lvalue_ref_to(&mut self, t: QualType) -> Option<QualType> {
        let _ = t;
        None
    }

    // Reflection (`-freflection`; spec/reflection.md §3). The defaults (a
    // bridge without reflection) recognize nothing.

    /// The reflection intrinsic `f` is, if any (consulted when a direct
    /// call of `f` is compiled).
    fn meta_intrinsic(&self, f: DeclId) -> Option<MetaOp> {
        let _ = f;
        None
    }

    /// Runs intrinsic `op` on `args` (one value per declared parameter:
    /// an `info`'s [`kiln_ast::ReflectionId`] bits, a scalar's value, the address
    /// of anything else) and writes the result to `out`. `oven` is the
    /// running evaluator: it reads operands from its memory
    /// ([`Oven::meta_c_bytes`]) and is lent back to sema for anything
    /// that evaluates. A `Mutating` op is never called in a trial.
    ///
    /// # Errors
    /// The notes of a failure that makes the evaluation not a constant
    /// expression (none: a silent failure), an unimplemented op, or an
    /// evaluator fault.
    fn meta(
        &mut self,
        op: MetaOp,
        args: &[u128],
        out: &mut MetaOut,
        ctx: &MetaCtx,
        oven: &mut Oven,
    ) -> Result<(), MetaError> {
        let _ = (op, args, out, ctx, oven);
        Err(MetaError::silent())
    }

    /// The [`Shape`] the class-typed result (`param: None`) or parameter
    /// `param` (of class type `q`) of intrinsic `op` is materialized by
    /// (spec/reflection.md §3.5), consulted once when a call of `op` is
    /// compiled; `Ok(None)` passes a parameter by address.
    ///
    /// # Errors
    /// Why `q` cannot be the op's result or parameter (a note at the
    /// call site).
    fn meta_shape(
        &mut self,
        op: MetaOp,
        param: Option<usize>,
        q: QualType,
    ) -> Result<Option<Shape>, String> {
        let _ = (op, param, q);
        Ok(None)
    }

    /// The element type `V` that range argument `arg` of a value op holds
    /// packed as scalars (the buffer an iterated range of `bool`s or of
    /// arrays is collected in; spec/reflection.md §3.5): the op reads its
    /// elements as `V`s. `None` for any other argument.
    fn meta_packed_elem(&mut self, arg: ExprId) -> Option<QualType> {
        let _ = arg;
        None
    }

    /// The `std::meta::exception` constructor a failing intrinsic throws
    /// with (spec/reflection.md §8.2), when the class is declared;
    /// consulted when a call of an intrinsic is compiled.
    fn meta_exception(&mut self) -> Option<ExcCtor> {
        None
    }

    /// The exception intrinsic `callee` (op `op`), failing at `loc` with
    /// reason `what`, throws; `None` fails the evaluation instead (the
    /// reason as its note).
    fn meta_throw(
        &mut self,
        op: MetaOp,
        callee: DeclId,
        what: &str,
        loc: Loc,
    ) -> Option<MetaThrow> {
        let _ = (op, callee, what, loc);
        None
    }

    /// The host-call handler of the running evaluation when the Oven has
    /// none registered: an evaluation session's run's
    /// (spec/eval-session.md §6).
    fn host_calls(&mut self) -> Option<&mut dyn HostCalls> {
        None
    }

    /// A session's run starts a unit of nested work (spec/eval-session.md
    /// §5.1, §7): a mark for [`SemaBridge::session_window_end`].
    fn session_window_begin(&mut self) -> usize {
        0
    }

    /// The unit `unit` that [`SemaBridge::session_window_begin`]
    /// (returning `mark`) began has ended: whether it was recorded (it
    /// reported diagnostics or did nested work), and what the run is to be
    /// charged now (nothing while an enclosing unit is open).
    fn session_window_end(&mut self, unit: SessUnit, mark: usize) -> (bool, NestedCost) {
        let _ = (unit, mark);
        (false, NestedCost::ZERO)
    }

    /// A session's run reaches unit `unit`, recorded in an earlier run:
    /// its diagnostics are reported again (once per run), and what the run
    /// is to be charged now is returned (its recorded cost, once per run;
    /// nothing while an enclosing unit is open, which records the reach).
    fn session_reach(&mut self, unit: SessUnit) -> NestedCost {
        let _ = unit;
        NestedCost::ZERO
    }

    /// A nested evaluation in a session's run cost `c`: it is the open
    /// unit's own cost (`None`), or, with no unit open, charged to the run
    /// now (`Some`).
    fn session_nested_cost(&mut self, c: NestedCost) -> Option<NestedCost> {
        Some(c)
    }

    /// The charges semantic work recorded where the Oven could not take
    /// them, to charge the run now.
    fn session_settle(&mut self) -> NestedCost {
        NestedCost::ZERO
    }

    /// A session's run froze its result as `v`, above `mark` of the
    /// constant store (spec/eval-session.md §4.1): the session reads it
    /// now and truncates the store back to `mark`, whatever the outcome.
    ///
    /// # Errors
    /// Why the value cannot cross to the client.
    fn session_result(
        &mut self,
        v: ConstValueId,
        mark: kiln_ast::consts::ConstMark,
    ) -> Result<(), ResultReadError> {
        self.consts().truncate(mark);
        let _ = v;
        Ok(())
    }

    /// An exception left a session's run's entry (spec/eval-session.md
    /// §8, WP-2502): `v` is its object's value frozen above `mark` of the
    /// constant store, or why it has none. The session reads it now and
    /// truncates the store back to `mark`, whatever the outcome.
    fn session_thrown(
        &mut self,
        v: Result<ConstValueId, String>,
        mark: kiln_ast::consts::ConstMark,
    ) {
        let _ = v;
        self.consts().truncate(mark);
    }

    /// Whether a session's run of entry `f` destroys its class result
    /// (a `constexpr` entry's notional variable has constant destruction;
    /// an immediate invocation's result is not destroyed in it,
    /// spec/eval-session.md §4).
    fn session_destroys_result(&mut self, f: DeclId) -> bool {
        let _ = f;
        false
    }
}

/// What one evaluation context runs.
#[derive(Clone, Copy, Debug)]
enum Job {
    /// The value of an expression.
    Expr(ExprId),
    /// The characters of a `static_assert` message ([`Oven::evaluate_chars`]).
    Chars { size: ExprId, data: ExprId },
    /// A condition with arguments substituted for parameters
    /// ([`Oven::evaluate_with_params`]; the bindings in `subst_binds`):
    /// `at` locates it.
    Subst { cond: Option<ExprId>, at: ExprId },
    /// A prepared stub evaluated with one scalar integer binding
    /// ([`Oven::evaluate_prepared_int`]).
    WithInt { func: u32, cond: ExprId, val: u128 },
    /// A call of function `f` without arguments at `at`
    /// ([`Oven::evaluate_call`]).
    Call { f: DeclId, at: Loc },
    /// The object size of pointer `p` for type `ty`
    /// ([`Oven::fold_object_size`]).
    ObjectSize { p: ExprId, ty: u32 },
    /// A full-expression of a `constexpr` function body in a
    /// potential-constant frame ([`Oven::frame_local`],
    /// [`Oven::evaluate_in_frame`]; the frame in `frame`).
    Frame(ExprId),
}

impl Job {
    /// The location of a depth-limit failure.
    fn loc(self, ast: &Ast) -> Loc {
        match self {
            Job::Expr(e)
            | Job::Chars { size: e, .. }
            | Job::Subst { at: e, .. }
            | Job::WithInt { cond: e, .. }
            | Job::ObjectSize { p: e, .. }
            | Job::Frame(e) => ast.exprs.get(e).loc(),
            Job::Call { at, .. } => at,
        }
    }
}

/// The [`Oven::ctor_steps`] tag of a virtual-base stage (WP-465).
pub(crate) const CTOR_STEP_VBASE: u32 = 1 << 31;
/// The [`Oven::ctor_steps`] tag of an element of the member being
/// list-initialized: the low bits are the member's entry, [`CtorStep::off`]
/// and [`CtorStep::len`] the element's bytes (WP-465).
pub(crate) const CTOR_STEP_ELEM: u32 = 1 << 30;
/// With [`CTOR_STEP_ELEM`]: the element is of class type, its subobjects
/// are left to the frames above.
pub(crate) const CTOR_STEP_RECORD: u32 = 1 << 29;

/// One construction step of a constructor ([`Oven::ctor_steps`]).
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub(crate) struct CtorStep {
    /// The first instruction of the step.
    pub(crate) pc: u32,
    /// The entry being initialized, with its `CTOR_STEP_*` tags.
    pub(crate) cur: u32,
    /// An element step's offset from `this`.
    pub(crate) off: u32,
    /// An element step's size.
    pub(crate) len: u32,
}

/// The values are write-once in the AST. Keep even those frozen by a
/// nested evaluation here until we know which trees are complete.
#[derive(Debug)]
struct TemporaryFold {
    var: DeclId,
    values: FxHashMap<DeclId, ConstValueId>,
}

impl TemporaryFold {
    /// A failed fold rules out exactly the connected tree. Containment
    /// supplies edges even for a failed initializer. A successfully folded
    /// pointer can also link siblings, or name a shared referent.
    fn keep_complete_trees(&mut self, ast: &Ast, temps: &[TemporaryInit]) {
        use kiln_ast::consts::{PtrBase, Scalar};
        let mut missing = Vec::new();
        for t in temps {
            if t.init.is_none() || !self.values.contains_key(&t.decl) {
                missing.push(t.decl);
            }
        }
        if missing.is_empty() {
            return;
        }
        let mut links = FxHashMap::<DeclId, Vec<DeclId>>::default();
        let mut connect = |a, b| {
            links.entry(a).or_default().push(b);
            links.entry(b).or_default().push(a);
        };
        let mut pending = Vec::new();
        let mut seen = FxHashSet::default();
        for t in temps {
            if let Some(parent) = t.parent {
                connect(t.decl, parent);
            }
            seen.clear();
            pending.extend(self.values.get(&t.decl).copied());
            while let Some(v) = pending.pop() {
                if !seen.insert(v) {
                    continue;
                }
                match ast.consts.scalar(v) {
                    Some(Scalar::Pointer { base: PtrBase::Temporary(d), .. }) => {
                        if ast
                            .decls
                            .lifetime_extended(d)
                            .is_some_and(|l| ast.first(l.extending) == ast.first(self.var))
                        {
                            connect(t.decl, d);
                        }
                    }
                    Some(Scalar::Pointer { base: PtrBase::Const(c), .. }) => pending.push(c),
                    Some(_) => {}
                    None => pending.extend(ast.consts.relocs(v).iter().map(|r| r.value)),
                }
            }
        }
        while let Some(t) = missing.pop() {
            self.values.remove(&t);
            if let Some(neighbours) = links.remove(&t) {
                missing.extend(neighbours);
            }
        }
    }
}

/// The constant evaluator of one translation unit.
#[derive(Debug)]
pub struct Oven {
    pub(crate) budget: Budget,
    /// Call frames shown in a failure's backtrace (0: all).
    pub(crate) backtrace_limit: usize,
    /// Whether calls of small leaf callees are inlined at their call
    /// sites (spec/oven.md "Inlining"; [`Oven::set_inlining`]).
    pub(crate) inlining: bool,
    /// The clang release whose note wording failures follow
    /// (`-fclang-compat=`; [`Oven::set_clang_compat`]).
    pub(crate) clang_compat: u32,
    /// The host-call handler and the running evaluation's host mode
    /// (spec/host-calls.md; [`Oven::set_host_calls`]).
    pub(crate) host: host::Host,
    /// The translation unit's language standard as its year
    /// ([`Oven::set_cxx_year`]).
    cxx_year: u32,
    /// The next outermost or nested evaluation is a checked silent fold
    /// (`Oven::try_fold_checked`, `fold_rvalue_checked`,
    /// `fold_manifest_checked`; WP-3772).
    checking_next: bool,
    /// That evaluation reports to a caller of a checked silent fold, not to
    /// the compiler: [`vm::RunState::keep_notes`] (WP-5584).
    keep_notes_next: bool,
    /// Whether any static global allocation carries [`mem::flags::UNVERIFIED_INIT`]
    /// from an unchecked `eval_var_init` and must be verified before a checked
    /// silent fold runs (transient; zero heap/push cost in normal compiles,
    /// WP-3772).
    pub(crate) has_unverified_vars: bool,
    /// Reliance flags recorded by the last [`Oven::evaluate`],
    /// [`Oven::fold_constant_init`], or [`Oven::static_init`] call (transient;
    /// read by sema to enforce WP-3787 at compat 22 and to tag pre-evaluated
    /// constants in `Ast::eval_rejected` at compat < 22, WP-3772).
    last_rejected: FoldFlags,
    /// Per-`TypeId` cache for `Ast::*_eval_rejected_cached` keyed by
    /// `Ast::eval_rejected_cache_key()` (`(ast_instance_id, expr_gen)`;
    /// transient, empty in compat-22 and clean compat-19 TUs, WP-3772).
    type_rej_cache: ((u64, u64), FxHashMap<kiln_ast::ids::TypeId, u8>),
    /// The next outermost or nested evaluation reports
    /// `-Wconstant-evaluated` though silent ([`Oven::warn_constant_evaluated`]).
    cev_warn_next: bool,
    /// The next outermost evaluation checks for undefined behaviour
    /// ([`Oven::fold_for_overflow`]).
    ub_check_next: bool,
    /// The depth of the open trial whose nested evaluations may run
    /// `Mutating` reflection ops ([`Oven::trial_begin_injecting`]; 0:
    /// none), and whether one ran under it.
    pub(crate) inject_depth: usize,
    pub(crate) injected: bool,
    /// The next outermost evaluation ignores every contract assertion
    /// (`vm::RunState::contracts_off`).
    contracts_off_next: bool,
    /// The outermost evaluation met a contract violation
    /// ([basic.contract.eval]/7; [`Oven::check_contract_init`]).
    pub(crate) contract_violated: bool,
    /// The next outermost evaluation is [`Oven::evaluate_call`]'s or
    /// [`Oven::evaluate_potential`]'s, with the number of calls it may
    /// make (`vm::RunState::potential`).
    potential_next: Option<u32>,
    /// The next outermost or nested evaluation is plainly
    /// constant-evaluated ([`EvalContext::plain`], [`Oven::plain`]).
    plain_next: bool,
    /// The next evaluation is an immediate invocation
    /// ([`EvalKind::Consteval`]): a `void` result is a value
    /// (`value::eval_at`).
    pub(crate) void_next: bool,
    /// The next evaluation is a glvalue immediate invocation: its value
    /// is the address of the object or function it designates, as a
    /// reference's initializer (`value::eval_at`; WP-640).
    pub(crate) addr_next: bool,
    /// The next evaluation is [`Oven::evaluate_potential`]'s: its result
    /// is not checked (clang's `Expr::isPotentialConstantExpr` evaluates
    /// the body, never `CheckConstantExpression`), so a result that
    /// fails the check is quietly unknown (`value::eval_at`; WP-1163).
    pub(crate) unchecked_next: bool,
    pub(crate) types: Types,
    pub(crate) code: Vec<u32>,
    /// `code.len()` just after its trailing fetch-window padding, while
    /// that padding is the last thing in `code` (`kbc::pad`/`unpad`).
    pub(crate) padded: usize,
    pub(crate) sites: Vec<Site>,
    pub(crate) step_locs: Vec<Loc>,
    pub(crate) origins: Vec<mem::Origin>,
    pub(crate) traps: Vec<TrapInfo>,
    /// The inlined call sites, by the pc of their copies (spec/oven.md
    /// "Inlining", `vm/inline.rs`).
    pub(crate) inl: Vec<vm::InlSite>,
    pub(crate) funcs: Vec<Func>,
    pub(crate) func_map: FxHashMap<DeclId, u32>,
    /// The base-object variants of constructors and destructors of
    /// classes with virtual bases ([`Oven::func_index_base`]).
    pub(crate) base_funcs: FxHashMap<DeclId, u32>,
    /// The construction progress of each compiled constructor (by
    /// function index) that initializes subobjects: `(pc, i)` pairs in
    /// code order, from `pc` on entries `..i` of the class's
    /// `fields` have begun their lifetime, entry `i` is being
    /// initialized (`u32::MAX`: all have begun). In a complete-object
    /// constructor, `CTOR_STEP_VBASE | j` first: virtual base `j` (entry
    /// `vbase_start + j`) is being initialized, the earlier ones have
    /// begun, no non-virtual entry has. Read only by
    /// `__builtin_is_within_lifetime` (spec/oven.md "Builtins"). While a
    /// member is list-initialized, `CTOR_STEP_ELEM` steps name the element
    /// being initialized: the bytes before it have begun, it and those
    /// after it have not, an aggregate holding it has.
    pub(crate) ctor_steps: FxHashMap<u32, Box<[CtorStep]>>,
    /// The variables and expressions (temporaries, `new` expressions)
    /// whose objects are volatile as a whole: the origins of the frame
    /// and heap allocations [`mem::flags::VOLATILE`] marks without a volatile
    /// member on the path (`Oven::volatile_path`, WP-1019).
    pub(crate) volatile_decls: FxHashSet<DeclId>,
    pub(crate) volatile_exprs: FxHashSet<ExprId>,
    /// Compiled top-level thunks, by expression, the object it
    /// initializes and whether it yields a glvalue's address
    /// ([`Oven::compile_thunk`]).
    pub(crate) thunks: FxHashMap<(ExprId, Option<DeclId>, bool), u32>,
    /// Thunks compiled inside a default argument use (the key's second
    /// half, [`Oven::fold_immediate_in`]): their source-location builtins
    /// take that use's values.
    pub(crate) thunks_at: FxHashMap<(ExprId, ExprId, bool), u32>,
    /// The default argument use the next thunk is compiled in.
    pub(crate) srcloc_root: Option<ExprId>,
    /// The thunk compiled last, for a failed trial fold to reclaim
    /// (`reclaim.rs`).
    pub(crate) last_thunk: Option<reclaim::LastThunk>,
    pub(crate) globals: Vec<Global>,
    /// The global bound to the running initializer's object under
    /// construction, with its state before (`Oven::bind_object`, WP-1100).
    pub(crate) bound_obj: Option<(u32, compile::GState)>,
    pub(crate) global_map: FxHashMap<DeclId, u32>,
    /// Globals resolved to an unknown value because they had no
    /// initializer yet: re-resolved by the next evaluation.
    pub(crate) provisional: Vec<u32>,
    /// The object each provisional global was last resolved to, with its
    /// type: reused while the variable still has no initializer, so a
    /// provisional global costs one static slot per translation unit, not
    /// one per evaluation (spec/oven.md "Unknown references").
    pub(crate) provisional_objs: FxHashMap<u32, (ty::OTy, u64)>,
    /// Floating arithmetic that yields a NaN or divides by zero goes on
    /// with the `APFloat` result ([`Oven::set_fold_float_ub`]).
    pub(crate) fold_float_ub: bool,
    /// A fold's pointer-to-integer cast of an initializer's whole value
    /// keeps the address ([`Oven::set_fold_addr_int`]).
    pub(crate) addr_int: bool,
    /// A fold may leave allocations undeallocated
    /// ([`Oven::set_fold_leaks`]).
    pub(crate) fold_leaks: bool,
    /// An array whose elements a constructor initializes has no value once
    /// the fold relied on a rejected behaviour ([`Oven::fold_static_fallback`],
    /// [`Oven::ctor_array_noted`]).
    pub(crate) fold_notes: bool,
    /// The fold is that of an initializer list, whose elements clang folds one
    /// by one ([`Oven::fold_static_fallback`]).
    pub(crate) fold_elements: bool,
    /// The variable whose temporaries are folded one by one
    /// ([`Oven::fold_temporaries`]): the value of one can name another.
    fold_extends: Option<TemporaryFold>,
    /// The fold is a C static initializer's, which clang evaluates in a
    /// constant context ([`Oven::set_fold_c_static`]).
    pub(crate) fold_c_static: bool,
    /// The displacement (`Op::AddrInt`) of each address an integer object
    /// holds by space and absolute byte, when not 0
    /// ([`crate::kbc::addr_int_disp`]; read by the freeze). Cleared by
    /// [`Oven::set_fold_c_static`].
    pub(crate) addr_int_disps: FxHashMap<(mem::Sp, u64), i64>,
    /// The addresses C static initializers compute that a pointer's
    /// encoding cannot hold, as a base pointer (0: an integer) and a
    /// byte displacement: `(void *)-1`, `(char *)f + 1`, `a + 128` past
    /// `a`'s end (C23 6.6p9, clang's `inttoptr` and `gep i8`). A pointer
    /// to one is [`mem::synth_ptr`]; only [`Oven::set_fold_c_static`]
    /// makes them.
    pub(crate) synth: std::cell::RefCell<Vec<(u64, i64)>>,
    /// The label address differences C static initializers compute
    /// (`&&a - &&b`), as the two `AddrLabelExpr`s; an integer holds one as
    /// the address [`mem::label_diff_ptr`] (`addr_int::LABEL_DIFF`).
    pub(crate) label_diffs: Vec<(ExprId, ExprId)>,
    /// The integer objects of the current C static initializer's fold
    /// that hold such a difference, by space and absolute byte, with
    /// its displacement: their bytes stay uninitialized (so the fold
    /// cannot read them) and the freeze relocates them. Cleared by
    /// [`Oven::set_fold_c_static`].
    pub(crate) label_diff_cells: FxHashMap<(mem::Sp, u64), (u32, i64)>,
    /// String literal objects of evaluated `StringLiteral` exprs, one per
    /// expression ([lex.string]/9: distinct evaluations need not share).
    pub(crate) lit_exprs: FxHashMap<ExprId, u32>,
    pub(crate) thawed: FxHashMap<ConstValueId, u64>,
    /// The static objects of thawed lifetime-extended temporaries.
    pub(crate) lets: FxHashMap<DeclId, u64>,
    /// The objects of unknown value that reference variables not usable
    /// in constant expressions bind to (P2280, C++23 [expr.const]/10:
    /// "an unspecified object of the referenced type").
    pub(crate) unknowns: FxHashMap<DeclId, u64>,
    /// The static temporaries a frozen result points to, with their
    /// objects: frozen into `LetData.value` once the result is.
    pub(crate) let_pending: Vec<(DeclId, u64)>,
    /// The characters [`Oven::evaluate_chars`] read (`bi::MSG_CHARS`).
    pub(crate) msg_chars: Vec<u8>,
    /// The parameter bindings of a [`Job::Subst`].
    pub(crate) subst_binds: Vec<(DeclId, ExprId)>,
    /// The potential-constant frame jobs (`frame.rs`, WP-1150).
    pub(crate) frame: frame::FrameState,
    pub(crate) mem: Memory,
    /// Remembered `union_path` answers (WP-760, `vm/umemo.rs`).
    pub(crate) umemo: vm::umemo::UnionMemo,
    /// Interned union member designators (WP-1494, `vm/udesig.rs`).
    pub(crate) udesig: vm::udesig::UnionDesigs,
    /// The constructor and destructor activations on the stack, (depth,
    /// frame serial), outermost first; entries of returned frames are a
    /// suffix, dropped lazily (WP-1494, [class.cdtor]/4-6,
    /// `Oven::cdtor_check`). Empty outside constructors and destructors,
    /// which is all a virtual call tests.
    pub(crate) cdtors: Vec<(u32, u32)>,
    pub(crate) regs: Vec<u128>,
    pub(crate) stack: Vec<Frame>,
    /// Registered destructions, innermost last (`Op::PushCleanup`).
    pub(crate) cleanups: Vec<vm::Cleanup>,
    /// In-flight and handled exceptions (P3068, `vm/exc.rs`).
    pub(crate) exc: vm::exc::Excs,
    pub(crate) memo: Memo,
    /// This evaluation accounts for actual function-pointer targets.
    pub(crate) observe_indirect_calls: bool,
    pub(crate) stats: EvalStats,
    pub(crate) run: vm::RunState,
    pub(crate) scratch: value::Scratch,
    /// The interned pointer-to-member values.
    pub(crate) mp: memptr::MemPtrs,
    /// Class subobject graphs and resolved virtual calls (WP-077).
    pub(crate) virt: vm::Virt,
    /// Evaluation contexts in progress (R-OVEN-1: 0 between evaluations,
    /// above 1 while a bridge callback evaluates a nested one).
    pub(crate) ctx_depth: u32,
    /// What the nested contexts of the running one cost, inclusively.
    inner: Inner,
    /// Reflection call sites and materialization state (spec/reflection.md §3.5).
    pub(crate) meta: meta::materialize::MetaState,
    /// Interned growth already attributed to an intrinsic call
    /// (`refl_bytes`, `meta/intern.rs`).
    pub(crate) refl_seen: meta::intern::ReflSeen,
    /// The data member descriptions of the translation unit (§6.1).
    pub(crate) dms: meta::define::DmsTable,
    /// The instrumentation hooks' switches (`hooks.rs`, spec/oven.md
    /// "Trace hook").
    pub(crate) hooks: hooks::Hooks,
    /// The step count the dispatch's step check compares against: the
    /// step budget, but in a session's run the next cancellation check
    /// (spec/eval-session.md §8, `Oven::step_over`).
    pub(crate) step_stop: u64,
    /// The open evaluation session, if any (spec/eval-session.md).
    pub(crate) sess: Option<Box<session::SessionState>>,
}

/// The inclusive cost of the nested evaluations run so far by the running
/// context (subtracted from its own record).
#[derive(Clone, Copy, Debug, Default)]
struct Inner {
    steps: u64,
    frozen: u64,
    memo_hits: u64,
    wall_us: u64,
}

impl Oven {
    /// A new evaluator with the given limits.
    pub fn new(budget: Budget) -> Self {
        Oven {
            budget,
            backtrace_limit: notes::BACKTRACE_LIMIT,
            inlining: true,
            clang_compat: 22,
            host: host::Host::default(),
            cxx_year: 2026,
            checking_next: false,
            keep_notes_next: false,
            has_unverified_vars: false,
            last_rejected: FoldFlags::NONE,
            type_rej_cache: ((0, 0), FxHashMap::default()),
            cev_warn_next: false,
            ub_check_next: false,
            inject_depth: 0,
            injected: false,
            contracts_off_next: false,
            contract_violated: false,
            potential_next: None,
            plain_next: false,
            void_next: false,
            addr_next: false,
            unchecked_next: false,
            types: Types::default(),
            code: Vec::new(),
            padded: 0,
            sites: Vec::new(),
            step_locs: Vec::new(),
            origins: Vec::new(),
            traps: Vec::new(),
            inl: Vec::new(),
            funcs: Vec::new(),
            func_map: FxHashMap::default(),
            base_funcs: FxHashMap::default(),
            ctor_steps: FxHashMap::default(),
            volatile_decls: FxHashSet::default(),
            volatile_exprs: FxHashSet::default(),
            thunks: FxHashMap::default(),
            thunks_at: FxHashMap::default(),
            srcloc_root: None,
            last_thunk: None,
            globals: Vec::new(),
            bound_obj: None,
            global_map: FxHashMap::default(),
            provisional: Vec::new(),
            provisional_objs: FxHashMap::default(),
            fold_float_ub: false,
            addr_int: false,
            fold_leaks: false,
            fold_notes: false,
            fold_elements: false,
            fold_extends: None,
            fold_c_static: false,
            addr_int_disps: FxHashMap::default(),
            synth: std::cell::RefCell::default(),
            label_diffs: Vec::new(),
            label_diff_cells: FxHashMap::default(),
            lit_exprs: FxHashMap::default(),
            thawed: FxHashMap::default(),
            lets: FxHashMap::default(),
            unknowns: FxHashMap::default(),
            let_pending: Vec::new(),
            msg_chars: Vec::new(),
            subst_binds: Vec::new(),
            frame: frame::FrameState::default(),
            mem: Memory::new(budget.bytes),
            umemo: vm::umemo::UnionMemo::default(),
            udesig: vm::udesig::UnionDesigs::default(),
            cdtors: Vec::new(),
            regs: vec![0; 256],
            stack: Vec::with_capacity(64),
            cleanups: Vec::new(),
            exc: vm::exc::Excs::default(),
            memo: Memo::new(budget.memo_entries),
            observe_indirect_calls: false,
            stats: EvalStats::default(),
            run: vm::RunState::default(),
            scratch: value::Scratch::default(),
            mp: memptr::MemPtrs::default(),
            virt: vm::Virt::default(),
            ctx_depth: 0,
            inner: Inner::default(),
            meta: meta::materialize::MetaState::default(),
            refl_seen: meta::intern::ReflSeen::default(),
            dms: meta::define::DmsTable::default(),
            hooks: hooks::Hooks::default(),
            step_stop: budget.steps,
            sess: None,
        }
    }

    /// Sets whether the bridge observes function-pointer calls during
    /// this evaluation, returning the enclosing evaluation's setting.
    pub fn set_indirect_call_observation(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.observe_indirect_calls, enabled)
    }

    /// Interns an allocation origin for `Alloc` instructions.
    pub(crate) fn push_origin(&mut self, o: mem::Origin) -> u32 {
        let i = self.origins.len() as u32;
        self.origins.push(o);
        i
    }

    /// Lets floating arithmetic that yields a NaN or divides by zero
    /// ([expr.pre]/4, [expr.mul]/4: not a constant expression) go on with
    /// the IEEE result, as clang's codegen folds an initializer or operand
    /// (`ConstantEmitter`: such a result is undefined behaviour the
    /// folding evaluation modes keep evaluating past). A call that did is
    /// never memoized. Codegen sets it; sema sets it only for the C check
    /// that a static initializer is constant (which reads success alone).
    pub fn set_fold_float_ub(&mut self, on: bool) {
        self.fold_float_ub = on;
    }

    /// Lets a fold outside a constant context ([`Oven::fold_rvalue`])
    /// of a variable's initializer keep the address a pointer-to-integer
    /// cast of the whole value (or of a scalar member's) converts, as
    /// clang's `ConstantEmitter` does (`static intptr_t i = (intptr_t)&g;`,
    /// C23 6.6p9): the integer freezes as a [`kiln_ast::consts::Scalar::Pointer`]
    /// of integer type, which codegen emits as `ptrtoint`. Codegen sets it
    /// around its initializer folds; sema sets it only for the C check that
    /// a static initializer is constant, which reads success and never the
    /// value, so no integer constant expression sema reads holds an address
    /// (spec/oven.md "Address constants").
    pub fn set_fold_addr_int(&mut self, on: bool) {
        self.addr_int = on;
    }

    /// Lets a fold outside a constant context ([`Oven::fold_rvalue`])
    /// succeed with allocations still live at its end, as long as its
    /// value does not point at one: clang's `CheckMemoryLeaks` is only a
    /// core-constant-expression note there (`CCEDiag`), so its codegen
    /// folds `(bool)new int(4)` to `true` (`ConstantFoldsToSimpleInteger`,
    /// coverage `ConditionFoldsToBool`; WP-1108). The allocations are
    /// reclaimed with the context, as any other. A constant expression
    /// ([expr.const]/5.20) and every evaluation sema runs keep the leak
    /// check. Codegen sets it; sema sets it only for the C check that a
    /// static initializer is constant (which reads success alone).
    pub fn set_fold_leaks(&mut self, on: bool) {
        self.fold_leaks = on;
    }

    /// Marks the folds that follow as a C static initializer's. Every C
    /// file-scope or `static` variable's initializer must be a constant
    /// expression (C23 6.7.11p4), and clang evaluates it in a constant
    /// context (`VarDecl::hasConstantInitialization` is always true in C),
    /// so `__builtin_constant_p` of a non-constant argument there folds
    /// to 0 instead of failing the lax fold (GCC agrees). Codegen sets it
    /// around a C translation unit's initializer folds and sema around
    /// its C static-initializer check; C++ never sets it.
    pub fn set_fold_c_static(&mut self, on: bool) {
        self.fold_c_static = on;
        // Per-object state of the previous fold's addresses an integer
        // holds; a later fold must not read it back.
        if !self.label_diff_cells.is_empty() {
            self.label_diff_cells.clear();
        }
        if !self.addr_int_disps.is_empty() {
            self.addr_int_disps.clear();
        }
        self.label_diffs.clear();
    }

    /// Sets how many call frames a failure's backtrace shows
    /// (`-fconstexpr-backtrace-limit=`; clang's default is 10, 0 shows
    /// all). Elided frames are summarized in one "skipping" note.
    pub fn set_backtrace_limit(&mut self, n: usize) {
        self.backtrace_limit = n;
    }

    /// Sets the clang release (major version, 19 or 22) whose note wording
    /// a failure's notes follow (`-fclang-compat=`, spec/oven.md
    /// "Diagnostics"). Default 22, as the driver.
    pub fn set_clang_compat(&mut self, level: u32) {
        self.clang_compat = level;
    }

    /// The compatibility level ([`Oven::set_clang_compat`]).
    pub fn clang_compat(&self) -> u32 {
        self.clang_compat
    }

    /// Records the translation unit's language standard as its year
    /// (sema's [`SemaBridge::cxx_year`]), for a bridge that does not know
    /// it: codegen's folds share the TU's bytecode, which bakes in the
    /// mode-dependent rules (the pre-C++26 `void *` cast), so they must
    /// see the same year (spec/oven.md "Casts from void *"). Default 2026.
    pub fn set_cxx_year(&mut self, year: u32) {
        self.cxx_year = year;
    }

    /// The year [`Oven::set_cxx_year`] recorded.
    pub fn cxx_year(&self) -> u32 {
        self.cxx_year
    }

    /// The backtrace limit ([`Oven::set_backtrace_limit`]).
    pub fn backtrace_limit(&self) -> usize {
        self.backtrace_limit
    }

    /// Sets whether the VM inlines calls of small leaf callees at their
    /// call sites (spec/oven.md "Inlining"; default on). Nothing an
    /// evaluation computes or reports depends on it (the differential
    /// tests compare both); turning it off keeps the sites already
    /// inlined.
    pub fn set_inlining(&mut self, on: bool) {
        self.inlining = on;
    }

    /// The call sites inlined so far (spec/oven.md "Inlining").
    pub fn inlined_sites(&self) -> usize {
        self.inl.len()
    }

    /// Whether the running evaluation evaluates FP operations in a constant
    /// context (manifestly constant-evaluated, or a C static initializer:
    /// clang `Info.InConstantContext`, WP-3742). When accepted only via
    /// `fold_c_static` outside a constant context, records
    /// [`FoldFlags::FOLD_EXTENSION`] and marks the run impure (WP-3772).
    #[inline]
    pub(crate) fn fp_in_const_ctx(&mut self) -> bool {
        if self.run.const_context {
            return true;
        }
        if self.fold_c_static {
            self.run.impure += 1;
            self.run.rejected |= FoldFlags::FOLD_EXTENSION;
            return true;
        }
        false
    }

    /// Whether the running evaluation is plainly constant-evaluated
    /// (spec/consteval-blocks.md §3): its context asked for it
    /// ([`EvalContext::plain`]) and it is not a fold or a speculative
    /// trial (`__builtin_constant_p`'s operand, [`Oven::try_fold`],
    /// codegen's folds). The gate of every injecting operation.
    pub fn plain(&self) -> bool {
        self.run.plain && !self.run.is_fold() && !self.trial_forbids_effects()
    }

    /// Whether an open trial forbids the running evaluation effects no
    /// rollback undoes (injecting a declaration): any trial but the one
    /// [`Oven::trial_begin_injecting`] opened innermost. O(1).
    pub(crate) fn trial_forbids_effects(&self) -> bool {
        self.mem.in_trial()
            && (self.inject_depth == 0 || self.inject_depth != self.mem.trial_depth())
    }

    /// The limits.
    pub fn budget(&self) -> Budget {
        self.budget
    }

    /// Marks the running evaluation impure (not memoized) from the
    /// bridge: a `Stable` reflection op whose answer for these operands
    /// can still change later in the TU, as a `PointDependent` op's can
    /// (spec/reflection.md §3.3; `type_of` of a variable whose type is
    /// still an array of unknown bound). O(1).
    pub fn mark_impure(&mut self) {
        self.run.impure += 1;
    }

    /// Records that `define_aggregate` completed the class whose first
    /// declaration is `record` during the running evaluation (the
    /// completion log, spec/reflection.md §6.2). O(1).
    pub fn note_injected_completion(&mut self, record: DeclId) {
        let n = u32::try_from(self.run.injected.len()).unwrap_or(u32::MAX);
        self.run.injected.entry(record).or_insert(n);
    }

    /// Whether `define_aggregate` completed a class during the running
    /// evaluation: when not, no class is hidden from any nested
    /// evaluation and [`Oven::injected_completion_hidden`] need not be
    /// asked. O(1).
    pub fn has_injected_completions(&self) -> bool {
        !self.run.injected.is_empty()
    }

    /// Whether the class whose first declaration is `record`, completed
    /// by `define_aggregate` during the running evaluation, is incomplete
    /// in the evaluation context of the running nested evaluation
    /// ([expr.const.reflect], CWG3162: a constexpr local's initializer
    /// does not see what its enclosing evaluation injected). `None`: the
    /// class was not completed so during the running evaluation. An
    /// answer about such a class depends on where it is asked, so the
    /// evaluation is marked impure (never memoized: the memo must not
    /// hand the nested answer to an outer use or the reverse). O(1).
    pub fn injected_completion_hidden(&mut self, record: DeclId) -> Option<bool> {
        let &i = self.run.injected.get(&record)?;
        self.run.impure += 1;
        Some(self.run.inj_lo <= i && i < self.run.inj_hi)
    }

    /// How many times an evaluation was marked impure so far (monotonic):
    /// a caller compares it around an evaluation to learn whether the
    /// value depends on where it ran. O(1).
    pub fn impure_count(&self) -> u64 {
        self.run.impure
    }

    /// Total number of function-call memoization hits across all evaluations
    /// on this Oven so far (monotonic). O(1).
    pub fn memo_hits(&self) -> u64 {
        self.memo.hits
    }

    /// Opens a transactional trial (spec/oven.md "Trial evaluation",
    /// `TrialMode::Transactional`) around bridge work that may evaluate
    /// nested constants (`std::meta::can_substitute`): every effect is
    /// allowed; [`Oven::trial_end`] keeps or undoes them. O(1).
    pub fn trial_begin(&mut self) {
        self.mem.checkpoint(mem::TrialMode::Transactional);
    }

    /// [`Oven::trial_begin`] for `std::meta::substitute`: a class
    /// template specialization it instantiates is instantiated outside
    /// the substitution's immediate context, so the evaluations that
    /// instantiation runs (a `consteval` block) are no part of the trial
    /// and may inject declarations (`define_aggregate`;
    /// [meta.reflection.substitute], WP-1614). Returns the previous
    /// state, for [`Oven::trial_end_injecting`]. O(1).
    pub fn trial_begin_injecting(&mut self) -> (usize, bool) {
        self.mem.checkpoint(mem::TrialMode::Transactional);
        let saved = (self.inject_depth, self.injected);
        self.inject_depth = self.mem.trial_depth();
        self.injected = false;
        saved
    }

    /// Closes the trial [`Oven::trial_begin_injecting`] opened, as
    /// [`Oven::trial_end`]; true if a declaration was injected under it
    /// (which no rollback undoes). O(log entries since the trial).
    pub fn trial_end_injecting(&mut self, keep: bool, saved: (usize, bool)) -> bool {
        self.trial_end(keep);
        let injected = self.injected;
        (self.inject_depth, self.injected) = saved;
        self.injected |= injected;
        injected
    }

    /// Closes the innermost trial [`Oven::trial_begin`] opened: `keep`
    /// commits its effects, else they are rolled back (statics and
    /// interned values made since are kept).
    pub fn trial_end(&mut self, keep: bool) {
        if keep {
            self.mem.commit();
        } else {
            self.mem.rollback(&self.types);
        }
    }

    /// Reliance flags recorded by the most recent [`Oven::evaluate`],
    /// [`Oven::fold_constant_init`], or [`Oven::static_init`] call (WP-3772).
    /// On a compat-22 AST, non-silent [`Oven::evaluate`] rejects flagged
    /// operations directly so `Ok` results leave this [`FoldFlags::NONE`];
    /// silent [`Oven::fold_constant_init`] and [`Oven::static_init`] can
    /// record non-empty flags at compat 22 (e.g. `ENUM_RANGE` or
    /// `FOLD_EXTENSION`). Sema only stamps `Ast::eval_rejected` when
    /// `clang_compat < 22`.
    #[inline]
    pub fn last_rejected(&self) -> FoldFlags {
        self.last_rejected
    }

    /// Clears [`Oven::last_rejected`] before early-return paths in sema
    /// (e.g. `carried_lookup` hits) so a previous evaluation's flags never
    /// leak onto an unrelated declaration or expression (WP-3772).
    #[inline]
    pub fn clear_last_rejected(&mut self) {
        self.last_rejected = FoldFlags::NONE;
    }

    /// Sets [`Oven::last_rejected`] explicitly from a 4-bit reliance mask
    /// (e.g. when a carried result already carries reliance flags in
    /// `Ast::eval_rejected`; WP-3772).
    #[inline]
    pub fn set_last_rejected_bits(&mut self, bits: u8) {
        self.last_rejected = FoldFlags::from_bits(bits);
    }

    /// First register slot above every live frame on the stack (`0` when
    /// idle, `self.ctx_depth == 0`). Used by `eval_nested` and nested
    /// `verify_unchecked_vars` calls so they never overwrite a suspended
    /// outer evaluation's live registers (WP-3772).
    #[inline]
    pub(crate) fn nested_frame_base(&self) -> u32 {
        if self.ctx_depth == 0 {
            return 0;
        }
        self.stack.iter().map(|f| f.fb + self.funcs[f.func as usize].nregs + 1).max().unwrap_or(0)
    }

    #[inline]
    fn type_rej_cache_mut(&mut self, ast: &Ast) -> &mut FxHashMap<kiln_ast::ids::TypeId, u8> {
        let key = ast.eval_rejected_cache_key();
        if self.type_rej_cache.0 != key {
            self.type_rej_cache.1.clear();
            self.type_rej_cache.0 = key;
        }
        &mut self.type_rej_cache.1
    }

    /// Cached `Ast::decl_ref_eval_rejected_cached` (O(1) null check when
    /// `!ast.has_eval_rejected()`; WP-3772).
    #[inline]
    pub(crate) fn eval_rejected_decl_ref(&mut self, ast: &Ast, e: ExprId) -> u8 {
        if !ast.has_eval_rejected() {
            return 0;
        }
        ast.decl_ref_eval_rejected_cached(e, self.type_rej_cache_mut(ast))
    }

    /// Cached `Ast::member_eval_rejected_cached` (O(1) null check when
    /// `!ast.has_eval_rejected()`; WP-3772).
    #[inline]
    pub(crate) fn eval_rejected_member(&mut self, ast: &Ast, e: ExprId) -> u8 {
        if !ast.has_eval_rejected() {
            return 0;
        }
        ast.member_eval_rejected_cached(e, self.type_rej_cache_mut(ast))
    }

    /// Cached `Ast::type_eval_rejected_cached` (O(1) null check when
    /// `!ast.has_eval_rejected()`; WP-3772).
    #[inline]
    pub(crate) fn eval_rejected_type(&mut self, ast: &Ast, ty: QualType) -> u8 {
        if !ast.has_eval_rejected() {
            return 0;
        }
        ast.type_eval_rejected_cached(ty, self.type_rej_cache_mut(ast))
    }

    /// Cached written-type check across a call argument expression and up to
    /// 8 implicit wrapper layers (`ImplicitCastExpr`, `ParenExpr`,
    /// `MaterializeTemporaryExpr`, `ExprWithCleanups`, `CXXBindTemporaryExpr`,
    /// single-arg `CXXConstructExpr` / `CXXTemporaryObjectExpr`; WP-3772).
    #[inline]
    pub(crate) fn eval_rejected_expr_arg(&mut self, ast: &Ast, mut cur: ExprId) -> u8 {
        if !ast.has_eval_rejected() {
            return 0;
        }
        let cache = self.type_rej_cache_mut(ast);
        let mut rej = 0u8;
        for _ in 0..8 {
            rej |= ast.type_eval_rejected_cached(ast.exprs.get(cur).ty(), cache);
            cur = match ast.exprs.get(cur).kind() {
                ExprKind::ImplicitCastExpr
                | ExprKind::ParenExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::CXXBindTemporaryExpr => ast.exprs.operand(cur),
                ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                    let kids = ast.exprs.children(cur, &ast.lists);
                    if kids.len() == 1 { kids[0] } else { break }
                }
                _ => break,
            };
        }
        rej
    }

    /// Evaluates the constant expression `e` (a manifestly
    /// constant-evaluated context; recorded in [`Oven::stats`]).
    pub fn evaluate(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        ctx: EvalContext,
    ) -> Result<ConstValueId, EvalFailure> {
        let hook = self.hook_eval_begin(&ctx);
        self.plain_next = ctx.plain;
        self.void_next = ctx.kind == EvalKind::Consteval;
        // A glvalue immediate invocation ([expr.const]/16) is a constant
        // expression whose result is the entity it designates
        // ([expr.const]/22): its value is that address, not the
        // designated object's value (which need not be readable: a
        // non-const variable's; WP-640).
        self.addr_next = self.void_next && is_glvalue(bridge.ast(), e);
        // At compat < 22, once the AST holds a pre-evaluated constant with
        // reliance flags, check reads/memos transitively so dependent
        // constexpr values inherit those flags (zero cost at compat 22 or on
        // clean compat-19 TUs; WP-3772).
        let track_c19 = self.clang_compat < 22 && bridge.ast().has_eval_rejected();
        let saved_checking = if track_c19 {
            if self.has_unverified_vars {
                let base = self.nested_frame_base();
                self.verify_unchecked_vars(bridge, base);
            }
            Some(std::mem::replace(&mut self.checking_next, true))
        } else {
            None
        };
        let host = self.host_enter(HostMode::Allowed);
        let (r, c) = self.eval_ctx(bridge, e, ctx.object, false, ctx.enum_range_check, true);
        self.host_leave(host);
        if let Some(prev) = saved_checking {
            self.checking_next = prev;
        }
        self.last_rejected = c.rejected;
        self.plain_next = false;
        self.void_next = false;
        self.addr_next = false;
        if let Some(m) = hook {
            self.hook_eval_end(bridge, m, Some(e), &ctx, &c, r.is_ok());
        }
        self.stats.push(EvalRecord {
            loc: ctx.loc,
            kind: ctx.kind,
            steps: c.steps,
            bytes: c.bytes,
            peak_bytes: c.peak,
            calls: c.calls,
            allocs: c.allocs,
            peak_arena: c.arena,
            frozen_bytes: c.frozen,
            static_bytes: self.mem.static_top(),
            memo_hits: c.memo_hits,
            refl_bytes: c.refl,
            reclaimed_bytes: c.reclaimed,
            wall_us: c.wall_us,
            ok: r.is_ok(),
        });
        r
    }

    /// Evaluates the character range of a `static_assert` message
    /// ([dcl.pre]/11, P2741; clang `Expr::EvaluateCharRangeAsString`):
    /// `size` (of type `std::size_t`) and `data` (of type `const char *`),
    /// then the `size` characters `data` points to, in one manifestly
    /// constant-evaluated context whose temporaries live until the last
    /// character is read. Recorded in [`Oven::stats`] as `ctx.kind`.
    ///
    /// Returns the characters read (those before a failing read: clang
    /// prints them) and the failure, with its notes, if any of these is
    /// not a constant expression (a read outside the object `data`
    /// points into).
    pub fn evaluate_chars(
        &mut self,
        bridge: &mut dyn SemaBridge,
        size: ExprId,
        data: ExprId,
        ctx: EvalContext,
    ) -> (Vec<u8>, Result<(), EvalFailure>) {
        let hook = self.hook_eval_begin(&ctx);
        let job = Job::Chars { size, data };
        let host = self.host_enter(HostMode::Allowed);
        let (r, c) = self.eval_job(bridge, job, None, false, false, true);
        self.host_leave(host);
        if let Some(m) = hook {
            self.hook_eval_end(bridge, m, None, &ctx, &c, r.is_ok());
        }
        self.stats.push(EvalRecord {
            loc: ctx.loc,
            kind: ctx.kind,
            steps: c.steps,
            bytes: c.bytes,
            peak_bytes: c.peak,
            calls: c.calls,
            allocs: c.allocs,
            peak_arena: c.arena,
            frozen_bytes: c.frozen,
            static_bytes: self.mem.static_top(),
            memo_hits: c.memo_hits,
            refl_bytes: c.refl,
            reclaimed_bytes: c.reclaimed,
            wall_us: c.wall_us,
            ok: r.is_ok(),
        });
        let chars = std::mem::take(&mut self.msg_chars);
        (chars, r.map(|_| ()))
    }

    /// Evaluates `cond` (`None`: `true`) as a constant expression with
    /// each parameter `p` of `binds` initialized from its argument `a`
    /// first, in one scope whose objects are destroyed after the
    /// condition (clang `Expr::EvaluateWithSubstitution`, for the
    /// condition of an `enable_if` attribute; spec/oven.md "Evaluation entry
    /// points"). A
    /// parameter not in `binds` has no value: reading it is not a
    /// constant expression. Silent, manifestly constant-evaluated, not
    /// recorded in the statistics; `at` locates the evaluation.
    pub fn evaluate_with_params(
        &mut self,
        bridge: &mut dyn SemaBridge,
        cond: Option<ExprId>,
        binds: &[(DeclId, ExprId)],
        at: ExprId,
    ) -> Option<ConstValueId> {
        let saved = std::mem::replace(&mut self.subst_binds, binds.to_vec());
        let job = Job::Subst { cond, at };
        let host = self.host_enter(HostMode::Speculative);
        let r = self.eval_job(bridge, job, None, true, false, true).0.ok();
        self.host_leave(host);
        self.subst_binds = saved;
        r
    }

    /// Compiles `cond` once with scalar variable `var` as parameter 0, for
    /// repeated evaluation via [`Oven::evaluate_prepared_int`] without
    /// allocating an AST literal per step (WP-3771).
    pub fn prepare_int_eval(
        &mut self,
        bridge: &mut dyn SemaBridge,
        cond: ExprId,
        var: DeclId,
    ) -> u32 {
        self.types.refresh(bridge);
        self.mp_refresh(bridge);
        self.compile_with_int(bridge, cond, var)
    }

    /// Evaluates a stub prepared by [`Oven::prepare_int_eval`] with its
    /// integer parameter bound to `val`, manifestly constant-evaluated and
    /// recorded in [`Oven::stats`] and eval hooks like [`Oven::evaluate`].
    ///
    /// Preconditions: `cond` is non-dependent (neither type- nor
    /// value-dependent), `ctx.plain` is `false`, and `ctx.kind` is not
    /// [`EvalKind::Consteval`].
    pub fn evaluate_prepared_int(
        &mut self,
        bridge: &mut dyn SemaBridge,
        func: u32,
        cond: ExprId,
        val: u128,
        ctx: EvalContext,
    ) -> Result<ConstValueId, EvalFailure> {
        let deps = bridge.ast().exprs.get(cond).deps();
        debug_assert!(!ctx.plain, "evaluate_prepared_int does not support plain evaluation");
        debug_assert!(
            ctx.kind != EvalKind::Consteval,
            "evaluate_prepared_int does not support EvalKind::Consteval"
        );
        debug_assert!(
            !deps.intersects(kiln_ast::expr::ExprDeps::TYPE.with(kiln_ast::expr::ExprDeps::VALUE)),
            "evaluate_prepared_int requires a non-dependent expression"
        );
        let hook = self.hook_eval_begin(&ctx);
        let host = self.host_enter(HostMode::Allowed);
        let (r, c) = self.eval_job(
            bridge,
            Job::WithInt { func, cond, val },
            ctx.object,
            false,
            ctx.enum_range_check,
            true,
        );
        self.host_leave(host);
        if let Some(m) = hook {
            self.hook_eval_end(bridge, m, Some(cond), &ctx, &c, r.is_ok());
        }
        self.stats.push(EvalRecord {
            loc: ctx.loc,
            kind: ctx.kind,
            steps: c.steps,
            bytes: c.bytes,
            peak_bytes: c.peak,
            calls: c.calls,
            allocs: c.allocs,
            peak_arena: c.arena,
            frozen_bytes: c.frozen,
            static_bytes: self.mem.static_top(),
            memo_hits: c.memo_hits,
            refl_bytes: c.refl,
            reclaimed_bytes: c.reclaimed,
            wall_us: c.wall_us,
            ok: r.is_ok(),
        });
        r
    }

    /// Evaluates a call of function `f` without arguments at `at`, with
    /// its notes, manifestly constant-evaluated (as clang's
    /// `Expr::isPotentialConstantExpr` runs the body of a `constexpr`
    /// function without parameters; spec/oven.md "Evaluation entry
    /// points"): the failure if it is not a constant expression, its last
    /// note the call's "in call to". A function with parameters, or
    /// returning a reference or an aggregate, is not evaluated (`Ok`).
    /// Not recorded in the statistics; outside an outermost evaluation,
    /// `Ok`.
    pub fn evaluate_call(
        &mut self,
        bridge: &mut dyn SemaBridge,
        f: DeclId,
        at: Loc,
    ) -> Result<(), EvalFailure> {
        if self.ctx_depth != 0 {
            return Ok(());
        }
        self.potential_next = Some(1);
        let host = self.host_enter(HostMode::Silent);
        let r = self.eval_job(bridge, Job::Call { f, at }, None, false, false, true).0;
        self.host_leave(host);
        self.potential_next = None;
        match r {
            Err(e) if e.notes.is_empty() => Ok(()),
            r => r.map(|_| ()),
        }
    }

    /// `e`, a subexpression of a `constexpr` function's body that names
    /// none of its parameters or local variables, evaluated as clang's
    /// `Expr::isPotentialConstantExpr` evaluates it
    /// (`checkingPotentialConstantExpression`: no "always true"
    /// `is_constant_evaluated` warning; a call of a `constexpr` function
    /// fails without a note, as clang's `CheckCallLimit` makes none; a
    /// `void` expression has a value). WP-873.
    pub fn evaluate_potential(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
    ) -> Result<ConstValueId, EvalFailure> {
        if self.ctx_depth != 0 {
            return Err(EvalFailure::silent(FailKind::NotConstant));
        }
        self.potential_next = Some(0);
        self.void_next = true;
        self.unchecked_next = true;
        let host = self.host_enter(HostMode::Silent);
        let r = self.eval_ctx(bridge, e, None, false, false, true).0;
        self.host_leave(host);
        self.potential_next = None;
        self.void_next = false;
        self.unchecked_next = false;
        r
    }

    /// Folds `e` if it is a constant expression; never reports anything
    /// and is not recorded in the statistics. The evaluation is a trial,
    /// not manifestly constant-evaluated: `__builtin_is_constant_evaluated()`
    /// yields false.
    pub fn try_fold(&mut self, bridge: &mut dyn SemaBridge, e: ExprId) -> Option<ConstValueId> {
        self.try_fold_flags(bridge, e).map(|v| v.value)
    }

    /// [`Oven::try_fold`], with the rejected behaviours the evaluation
    /// recorded: all of them only in a checked one (`checking_next`).
    fn try_fold_flags(&mut self, bridge: &mut dyn SemaBridge, e: ExprId) -> Option<FoldValue> {
        #[cfg(feature = "op-stats")]
        let trial = trial_stats::begin(bridge.ast(), Some(e), self.memo.hits);
        let host = self.host_enter(HostMode::Silent);
        let r = match self.leaf_first(bridge, e) {
            Some(r) => r.map(|value| FoldValue { value, flags: FoldFlags::NONE }),
            None => self.trial_eval(bridge, e),
        };
        self.host_leave(host);
        #[cfg(feature = "op-stats")]
        trial_stats::end(trial, "try_fold", r.is_some(), self.memo.hits);
        r
    }

    /// As [`Oven::try_fold`], reporting whether the whole evaluation relied on
    /// behaviour a non-silent manifest evaluation at `-fclang-compat=22`
    /// rejects (spec/oven.md "Checked silent folds", WP-3772).
    ///
    /// With [`FoldPolicy::Report`], returns `Some(FoldValue { value, flags })`;
    /// with [`FoldPolicy::Strict`], returns `None` when `flags.any()`.
    pub fn try_fold_checked(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        policy: FoldPolicy,
    ) -> Option<FoldValue> {
        #[cfg(feature = "op-stats")]
        let trial = trial_stats::begin(bridge.ast(), Some(e), self.memo.hits);
        if self.has_unverified_vars {
            let base = self.nested_frame_base();
            self.verify_unchecked_vars(bridge, base);
        }
        let saved = std::mem::replace(&mut self.checking_next, true);
        let saved_mask = self.mem.check_mask;
        self.mem.set_checking(true);
        let host = self.host_enter(HostMode::Silent);
        let r = match self.leaf_first(bridge, e) {
            Some(v) => v.map(|value| FoldValue { value, flags: FoldFlags::NONE }),
            None => self.trial_eval_checked(bridge, e, policy),
        };
        self.host_leave(host);
        self.mem.check_mask = saved_mask;
        self.checking_next = saved;
        #[cfg(feature = "op-stats")]
        trial_stats::end(trial, "try_fold_checked", r.is_some(), self.memo.hits);
        r
    }

    /// As [`Oven::try_fold`], manifestly constant-evaluated
    /// ([expr.const]/22: `__builtin_is_constant_evaluated()` yields true,
    /// `if consteval` takes its compound statement): clang's
    /// `EvaluateAsRValue(InConstantContext=true)`, which the "expression
    /// evaluates to" note of a failed `static_assert` uses for each
    /// operand of the failed comparison, as the condition itself was
    /// evaluated (WP-1943). Silent and not recorded in the statistics.
    pub fn fold_manifest(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
    ) -> Option<ConstValueId> {
        let mark = self.trial_mark();
        let host = self.host_enter(HostMode::Silent);
        let r = self.eval_ctx(bridge, e, None, true, false, true).0.ok();
        self.host_leave(host);
        if r.is_none() {
            self.reclaim_failed(mark);
        }
        r
    }

    /// As [`Oven::fold_manifest`], with [`FoldPolicy`] reliance
    /// reporting/rejection (spec/oven.md "Checked silent folds", WP-3772).
    pub fn fold_manifest_checked(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        policy: FoldPolicy,
    ) -> Option<FoldValue> {
        if self.has_unverified_vars {
            let base = self.nested_frame_base();
            self.verify_unchecked_vars(bridge, base);
        }
        let mark = self.trial_mark();
        let saved = std::mem::replace(&mut self.checking_next, true);
        self.keep_notes_next = true;
        let host = self.host_enter(HostMode::Silent);
        let (r, c) = self.eval_ctx(bridge, e, None, true, false, true);
        self.host_leave(host);
        self.checking_next = saved;
        self.keep_notes_next = false;
        let v = r.ok();
        if v.is_none() {
            self.reclaim_failed(mark);
        }
        apply_fold_policy(v, c.rejected, policy)
    }

    /// As [`Oven::try_fold`], laxly (clang `Expr::EvaluateAsRValue`, as
    /// codegen's `tryEmitAsConstant` and a folded array bound use it): a
    /// `const` non-volatile variable with an initializer is read even if
    /// it is not usable in constant expressions (a `const double`, a
    /// `const _Atomic(int)`; [expr.const]/4 rejects such a read, clang
    /// only notes it). Strict outside an outermost evaluation.
    pub fn fold_rvalue(&mut self, bridge: &mut dyn SemaBridge, e: ExprId) -> Option<ConstValueId> {
        self.fold_rvalue_flags(bridge, e).map(|v| v.value)
    }

    /// [`Oven::fold_rvalue`], with the rejected behaviours the evaluation
    /// recorded: all of them only in a checked one (`checking_next`).
    fn fold_rvalue_flags(&mut self, bridge: &mut dyn SemaBridge, e: ExprId) -> Option<FoldValue> {
        if self.ctx_depth != 0 {
            return self.try_fold_flags(bridge, e);
        }
        self.run.lax = true;
        self.mem.lax = true;
        #[cfg(feature = "op-stats")]
        let trial = trial_stats::begin(bridge.ast(), Some(e), self.memo.hits);
        let host = self.host_enter(HostMode::Silent);
        let r = match self.leaf_first(bridge, e) {
            Some(r) => r.map(|value| FoldValue { value, flags: FoldFlags::NONE }),
            None => self.trial_eval(bridge, e),
        };
        self.host_leave(host);
        #[cfg(feature = "op-stats")]
        trial_stats::end(trial, "fold_rvalue", r.is_some(), self.memo.hits);
        self.run.lax = false;
        self.mem.lax = false;
        r
    }

    /// As [`Oven::fold_rvalue`], with [`FoldPolicy`] reliance
    /// reporting/rejection (spec/oven.md "Checked silent folds", WP-3772).
    pub fn fold_rvalue_checked(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        policy: FoldPolicy,
    ) -> Option<FoldValue> {
        if self.ctx_depth != 0 {
            return self.try_fold_checked(bridge, e, policy);
        }
        if self.has_unverified_vars {
            let base = self.nested_frame_base();
            self.verify_unchecked_vars(bridge, base);
        }
        self.run.lax = true;
        self.mem.lax = true;
        #[cfg(feature = "op-stats")]
        let trial = trial_stats::begin(bridge.ast(), Some(e), self.memo.hits);
        let saved = std::mem::replace(&mut self.checking_next, true);
        let saved_mask = self.mem.check_mask;
        self.mem.set_checking(true);
        let host = self.host_enter(HostMode::Silent);
        let r = match self.leaf_first(bridge, e) {
            Some(v) => v.map(|value| FoldValue { value, flags: FoldFlags::NONE }),
            None => self.trial_eval_checked(bridge, e, policy),
        };
        self.host_leave(host);
        self.mem.check_mask = saved_mask;
        self.checking_next = saved;
        #[cfg(feature = "op-stats")]
        trial_stats::end(trial, "fold_rvalue_checked", r.is_some(), self.memo.hits);
        self.run.lax = false;
        self.mem.lax = false;
        r
    }

    /// clang `Expr::tryEvaluateObjectSize` (WP-808): the object size of
    /// pointer expression `p` for type `ty` (0-3) as
    /// `__builtin_object_size(p, ty)` folds it (codegen's
    /// `evaluateOrEmitBuiltinObjectSize` of a `pass_object_size`
    /// argument), without the builtin's side-effect default: `None` when
    /// the pointer does not fold to a known object. A silent trial, lax as
    /// [`Oven::fold_rvalue`].
    pub fn fold_object_size(
        &mut self,
        bridge: &mut dyn SemaBridge,
        p: ExprId,
        ty: u32,
    ) -> Option<u64> {
        let outer = self.ctx_depth == 0;
        if outer {
            self.run.lax = true;
            self.mem.lax = true;
        }
        let mark = self.trial_mark();
        let job = Job::ObjectSize { p, ty };
        let host = self.host_enter(HostMode::Silent);
        let r = self.eval_job(bridge, job, None, true, false, false).0.ok();
        self.host_leave(host);
        if outer {
            self.run.lax = false;
            self.mem.lax = false;
        }
        let n = r.and_then(|v| match bridge.ast().consts.scalar(v) {
            Some(kiln_ast::consts::Scalar::Int { bits, .. }) => bits.to_u128(),
            _ => None,
        });
        if n.is_none() {
            self.reclaim_failed(mark);
        }
        n.and_then(|n| u64::try_from(n).ok())
    }

    /// clang's `Expr::EvaluateForOverflow` of `e` (`EM_IgnoreSideEffects`
    /// with `CheckingForUndefinedBehavior`), as [`Oven::fold_rvalue`]:
    /// a signed integer `+`, `-`, `*` (compound assignments included),
    /// unary `-`, `++` or `--` whose result is outside its type does not
    /// fail the evaluation, which goes on with the value wrapped to the
    /// type; each one is returned, in evaluation order, with the value.
    /// Calls are entered, so an overflow in a `constexpr` function's body
    /// is found. Nested evaluations, global initializations and
    /// `__builtin_constant_p` check nothing. Silent and not recorded.
    /// Outside an outermost evaluation, a plain [`Oven::try_fold`].
    pub fn fold_for_overflow(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
    ) -> (Option<ConstValueId>, Vec<Overflow>) {
        if self.ctx_depth != 0 {
            return (self.try_fold(bridge, e), Vec::new());
        }
        self.run.lax = true;
        self.mem.lax = true;
        self.ub_check_next = true;
        #[cfg(feature = "op-stats")]
        let trial = trial_stats::begin(bridge.ast(), Some(e), self.memo.hits);
        let mark = self.trial_mark();
        let host = self.host_enter(HostMode::Silent);
        let r = self.eval_ctx(bridge, e, None, true, false, false).0.ok();
        self.host_leave(host);
        #[cfg(feature = "op-stats")]
        trial_stats::end(trial, "fold_for_overflow", r.is_some(), self.memo.hits);
        self.ub_check_next = false;
        self.run.lax = false;
        self.mem.lax = false;
        self.run.ub_check = false;
        let found = std::mem::take(&mut self.run.overflows)
            .into_iter()
            .map(|(pc, value)| {
                let site = self.site(pc as usize);
                Overflow { loc: site.loc, e: site.e, value }
            })
            .collect();
        if r.is_none() {
            self.reclaim_failed(mark);
        }
        (r, found)
    }

    /// Evaluates immediate invocation `e` ([expr.const]/16; manifestly
    /// constant-evaluated, silent, not recorded) as it appears inside the
    /// default argument used by `CXXDefaultArgExpr` `at`: its
    /// source-location builtins take the values of that use
    /// ([support.srcloc.cons]/2; clang rebuilds such a default argument at
    /// each use and evaluates its invocations there).
    pub fn fold_immediate_in(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        at: Option<ExprId>,
    ) -> Option<ConstValueId> {
        let saved = std::mem::replace(&mut self.srcloc_root, at);
        self.addr_next = is_glvalue(bridge.ast(), e);
        let host = self.host_enter(HostMode::Allowed);
        let r = self.eval_ctx(bridge, e, None, true, false, true).0.ok();
        self.host_leave(host);
        self.addr_next = false;
        self.srcloc_root = saved;
        r
    }

    /// [`Oven::evaluate`] of immediate invocation operand `e` of the
    /// default argument (or default member initializer) used by `at` (a
    /// `CXXDefaultArgExpr` / `CXXDefaultInitExpr` with source-location
    /// values), in the context of that use (CWG 2631, [expr.const]/16):
    /// its source-location builtins take the use's values as
    /// [`Oven::fold_immediate_in`]'s do. `None` is [`Oven::evaluate`].
    pub fn evaluate_in(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        ctx: EvalContext,
        at: Option<ExprId>,
    ) -> Result<ConstValueId, EvalFailure> {
        let saved = std::mem::replace(&mut self.srcloc_root, at);
        let r = self.evaluate(bridge, e, ctx);
        self.srcloc_root = saved;
        r
    }

    /// Folds the initializer `e` of variable `var` as a constant
    /// initializer ([basic.start.static]/2, manifestly constant-evaluated:
    /// `__builtin_is_constant_evaluated()` yields true); `None` if it is
    /// not a constant expression. Silent and not recorded in the
    /// statistics, like [`Oven::try_fold`]. Records any reliance flags in
    /// [`Oven::last_rejected`] without turning checked mode on in normal
    /// compat-22 or clean compat-19 compiles.
    pub fn fold_constant_init(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        var: DeclId,
    ) -> Option<ConstValueId> {
        #[cfg(feature = "op-stats")]
        let trial = trial_stats::begin(bridge.ast(), Some(e), self.memo.hits);
        // At compat < 22, once the AST already holds a pre-evaluated constant
        // with reliance flags, check reads transitively so dependent `const`
        // integral/enum variables inherit those flags (zero cost at compat 22
        // or on clean compat-19 TUs; WP-3772).
        let track_c19 = self.clang_compat < 22 && bridge.ast().has_eval_rejected();
        let saved_checking = if track_c19 {
            if self.has_unverified_vars {
                let base = self.nested_frame_base();
                self.verify_unchecked_vars(bridge, base);
            }
            Some(std::mem::replace(&mut self.checking_next, true))
        } else {
            None
        };
        let host = self.host_enter(HostMode::Speculative);
        let (r, c) = self.eval_ctx(bridge, e, Some(var), true, false, true);
        self.host_leave(host);
        if let Some(prev) = saved_checking {
            self.checking_next = prev;
        }
        self.last_rejected = c.rejected;
        let r = r.ok();
        #[cfg(feature = "op-stats")]
        trial_stats::end(trial, "fold_constant_init", r.is_some(), self.memo.hits);
        r
    }

    /// How the initializer `e` of variable `var`, of static or thread
    /// storage duration, initializes it, as code generation decides
    /// (spec/ast.md §25, `kiln_codegen` `fold::prepass`):
    /// [`Oven::fold_constant_init`]; a value that holds the address of an
    /// automatic variable is no constant form. Outside C, one clang notes
    /// something about is not constant (`VarDecl::evaluateValueImpl`): a
    /// floating operation that divides by zero or gives a NaN and, at
    /// compat >= 22, an out-of-range unscoped enumeration value. With
    /// `fallback`, [`Oven::fold_static_fallback`] then folds the initializer
    /// again; one that failed for another reason only when `refolds` (a
    /// scalar or initializer-list initializer: spec/ast.md §25.1 "Known
    /// differences"). Silent; not recorded.
    pub fn static_init(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        var: DeclId,
        refolds: bool,
        fallback: bool,
    ) -> StaticInitEval {
        let ast = bridge.ast();
        let Some(x) = ast.flexible_elements_init(e) else {
            return self.static_init_of(bridge, e, Some(var), refolds, fallback);
        };
        // GNU: the elements of a flexible array member are not in the
        // object's value; without a value of theirs it is not initialized.
        // A structure given elements has no value in clang's evaluator
        // ("flexible array initialization is not yet supported"): the list
        // is only folded, element by element, outside a constant context.
        let is_union = ast.types.as_record(ast.exprs.get(e).ty()).is_some_and(|r| {
            ast.decls.record(r).is_some_and(|d| d.tag == kiln_ast::decl::TagKind::Union)
        });
        if !is_union {
            return match fallback.then(|| self.fold_static_fallback(bridge, e, var)).flatten() {
                Some(v) => StaticInitEval::Folded(v.value),
                None => StaticInitEval::NotConstant(FailKind::NotConstant),
            };
        }
        let r = self.static_init_of(bridge, e, Some(var), refolds, fallback);
        let (StaticInitEval::Constant(v) | StaticInitEval::Folded(v)) = r else { return r };
        match self.static_init_of(bridge, x, None, true, fallback) {
            StaticInitEval::Constant(_) => r,
            StaticInitEval::Folded(_) => StaticInitEval::Folded(v),
            elements => elements,
        }
    }

    /// GNU: the value of `x`, the elements that a static variable's
    /// initializer list gives a flexible array member
    /// ([`kiln_ast::Ast::flexible_elements_init`]), which the object's value
    /// lacks: evaluated as the object was, in a constant context or, for one
    /// whose value is the fallback fold's (`again`), outside one.
    pub fn static_elements(
        &mut self,
        bridge: &mut dyn SemaBridge,
        x: ExprId,
        again: bool,
    ) -> Option<ConstValueId> {
        if again {
            return self.fold_static(bridge, x, None).map(|v| v.value);
        }
        match self.static_init_of(bridge, x, None, true, true) {
            StaticInitEval::Constant(v) | StaticInitEval::Folded(v) => Some(v),
            StaticInitEval::Noted | StaticInitEval::NotConstant(_) => None,
        }
    }

    /// [`Oven::static_init`] of one expression, the whole initializer of
    /// `var` if given.
    fn static_init_of(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        var: Option<DeclId>,
        refolds: bool,
        fallback: bool,
    ) -> StaticInitEval {
        let modes = (self.fold_float_ub, self.fold_leaks);
        (self.fold_float_ub, self.fold_leaks) = (!refolds, true);
        let track_c19 = self.clang_compat < 22 && bridge.ast().has_eval_rejected();
        let saved_checking = if track_c19 {
            if self.has_unverified_vars {
                let base = self.nested_frame_base();
                self.verify_unchecked_vars(bridge, base);
            }
            Some(std::mem::replace(&mut self.checking_next, true))
        } else {
            None
        };
        let host = self.host_enter(HostMode::Speculative);
        self.run.noted_ref = false;
        let (mut r, mut c) = self.eval_ctx(bridge, e, var, true, false, true);
        // A reference that clang only notes: the initializer has a value if
        // it has one with a lax read of the reference.
        let mut noted = false;
        if r.is_err() && !refolds && self.run.noted_ref {
            (self.run.lax, self.mem.lax) = (true, true);
            r = self.eval_ctx(bridge, e, var, true, false, true).0;
            (self.run.lax, self.mem.lax) = (false, false);
            noted = r.is_ok();
            c.rejected |= FoldFlags::FOLD_EXTENSION;
        }
        self.host_leave(host);
        if let Some(prev) = saved_checking {
            self.checking_next = prev;
        }
        self.last_rejected = c.rejected;
        noted |= r.is_ok() && self.is_noted(c.rejected);
        let r = if noted { Err(EvalFailure::silent(FailKind::NotConstant)) } else { r };
        let folds = fallback && (refolds || noted);
        let r = match r {
            Ok(v) if automatic_referent(bridge.ast(), v).is_none() => StaticInitEval::Constant(v),
            // Constant, but with no constant form: dynamic, as codegen
            // (no fallback fold).
            Ok(_) => StaticInitEval::NotConstant(FailKind::NotConstant),
            Err(_) if noted && !fallback => StaticInitEval::Noted,
            Err(f) => match folds.then(|| self.fold_static(bridge, e, var)).flatten() {
                Some(v) => StaticInitEval::Folded(v.value),
                None => StaticInitEval::NotConstant(f.kind),
            },
        };
        (self.fold_float_ub, self.fold_leaks) = modes;
        r
    }

    /// The fold codegen gives the scalar or initializer-list initializer
    /// `e` of static variable `var` that is not a constant initializer
    /// (clang `ConstantEmitter::tryEmitPrivateForVarInit` folding it again
    /// outside a constant context, `__builtin_is_constant_evaluated()`
    /// false): [`Oven::fold_rvalue`] with an address cast to an integer
    /// kept as one, floating results that are NaN or infinite kept and
    /// leaks allowed; a value that holds the address of an automatic
    /// variable is no constant form. An array whose elements a constructor
    /// initializes fails once the fold relied on a rejected behaviour
    /// (clang `ArrayExprEvaluator::VisitCXXConstructExpr`: "any diagnostic
    /// is considered an error"), except in an initializer list, whose
    /// elements clang's `ConstExprEmitter` folds one by one without
    /// recording diagnostics. The value comes with the rejected behaviours
    /// that the fold relied on. Silent; not recorded.
    pub fn fold_static_fallback(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        var: DeclId,
    ) -> Option<FoldValue> {
        let v = self.fold_static(bridge, e, Some(var))?;
        match bridge.ast().flexible_elements_init(e) {
            Some(x) => {
                let flags = self.fold_static(bridge, x, None)?.flags;
                Some(FoldValue { value: v.value, flags: v.flags | flags })
            }
            None => Some(v),
        }
    }

    /// [`Oven::fold_static_fallback`] of one expression, the whole
    /// initializer of `var` if given.
    fn fold_static(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        var: Option<DeclId>,
    ) -> Option<FoldValue> {
        if self.has_unverified_vars && self.ctx_depth == 0 {
            let base = self.nested_frame_base();
            self.verify_unchecked_vars(bridge, base);
        }
        let modes = (self.fold_float_ub, self.fold_leaks, self.addr_int);
        let kinds = (self.fold_notes, self.fold_elements);
        (self.fold_float_ub, self.fold_leaks, self.addr_int) = (true, true, true);
        self.fold_elements = bridge.ast().is_emitted_by_element(e);
        self.fold_notes = !self.fold_elements;
        // What the values read relied on counts too, which only a checked run
        // records.
        let checking = std::mem::replace(&mut self.checking_next, true);
        // A reference holds the address, not the value of the object there.
        let ast = bridge.ast();
        let ty = var.and_then(|d| ast.decls.get(d).ty());
        self.addr_next = ty.is_some_and(|t| ast.types.is_reference(t));
        let v = self.fold_rvalue_flags(bridge, e);
        self.addr_next = false;
        self.checking_next = checking;
        (self.fold_float_ub, self.fold_leaks, self.addr_int) = modes;
        (self.fold_notes, self.fold_elements) = kinds;
        v.filter(|v| automatic_referent(bridge.ast(), v.value).is_none())
    }

    /// Fold each tree of static or thread storage temporaries extended
    /// by `var`. An outer object can be just a pair of addresses: giving it
    /// data while a referent still needs its initializer would skip that
    /// initializer at run time (WP-5804).
    pub fn fold_temporaries(&mut self, bridge: &mut dyn SemaBridge, e: ExprId, var: DeclId) {
        let temps = unvalued_temporaries(bridge.ast(), e, var);
        if temps.is_empty() {
            return;
        }
        // All at once first: a temporary's value can name another's.
        if self.has_unverified_vars && self.ctx_depth == 0 {
            let base = self.nested_frame_base();
            self.verify_unchecked_vars(bridge, base);
        }
        let outer = self.fold_extends.replace(TemporaryFold { var, values: FxHashMap::default() });
        let modes = (self.fold_float_ub, self.fold_leaks, self.addr_int);
        (self.fold_float_ub, self.fold_leaks, self.addr_int) = (true, true, true);
        let checking = std::mem::replace(&mut self.checking_next, true);
        let lax = (self.run.lax, self.mem.lax);
        (self.run.lax, self.mem.lax) = (true, true);
        let host = self.host_enter(HostMode::Silent);
        let mark = self.trial_mark();
        if self.eval_ctx(bridge, e, Some(var), true, false, false).0.is_err() {
            self.reclaim_failed(mark);
        }
        self.host_leave(host);
        (self.run.lax, self.mem.lax) = lax;
        self.checking_next = checking;
        (self.fold_float_ub, self.fold_leaks, self.addr_int) = modes;
        // A call elsewhere in the initializer can prevent the whole
        // evaluation from succeeding. Try the missing values individually.
        for t in &temps {
            if let Some(x) = t.init
                && !self.fold_extends.as_ref().unwrap().values.contains_key(&t.decl)
                && let Some(v) = self.fold_static(bridge, x, None)
            {
                self.fold_extends.as_mut().unwrap().values.entry(t.decl).or_insert(v.value);
            }
        }
        let mut group = std::mem::replace(&mut self.fold_extends, outer).unwrap();
        group.keep_complete_trees(bridge.ast(), &temps);
        for (t, v) in group.values {
            bridge.set_temporary_value(t, v);
        }
    }

    /// The verdict on automatic variable `var` at its declaration, whose
    /// initializer is `e`: what a later read finds. `None` without one: a
    /// refused host call stopped the evaluation (a definition never calls the
    /// handler, spec/host-calls.md §4) or the evaluations were nested too deeply for
    /// the native stack, so a read evaluates `e`. A step, depth or memory
    /// limit is a verdict: not constant. Records the reliance flags of a
    /// constant in [`Oven::last_rejected`]. Silent; not recorded.
    pub fn automatic_init_folds(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        var: DeclId,
        reference: bool,
    ) -> Option<AutomaticInit> {
        let stopped = std::mem::replace(&mut self.host.stopped, false);
        let hits0 = if self.ctx_depth == 0 { 0 } else { self.run.nesting_hits };
        // Only a variable usable in constant expressions is constant-
        // initialized (clang evaluates another automatic one outside a
        // constant context, WP-3742): its value is that of the fold.
        let usable = reference || value::var_info(bridge.ast(), var).usable;
        // The flags of variables read are inherited (compat < 22), as in
        // `fold_constant_init`.
        let track_c19 = self.clang_compat < 22 && bridge.ast().has_eval_rejected();
        if track_c19 && self.has_unverified_vars {
            let base = self.nested_frame_base();
            self.verify_unchecked_vars(bridge, base);
        }
        let checking = self.checking_next;
        self.checking_next |= track_c19;
        let host = self.host_enter(HostMode::Silent);
        self.last_rejected = FoldFlags::NONE;
        let value = usable.then(|| {
            let (r, c) = self.eval_ctx(bridge, e, Some(var), true, false, true);
            self.last_rejected = c.rejected;
            // One that relied on a rejected behaviour is not a constant
            // initializer at compat >= 22 (WP-3787).
            r.ok().filter(|_| self.clang_compat < 22 || c.rejected.is_empty())
        });
        self.host_leave(host);
        self.checking_next = checking;
        let verdict = match value.flatten() {
            Some(c) => Some(AutomaticInit::Constant(c)),
            None if self.host.stopped || self.run.nesting_hits != hits0 => None,
            None => {
                let folds = if reference {
                    self.folds_reference(bridge, e, var).then_some(AutomaticInit::FoldsReference)
                } else {
                    self.fold_static_fallback(bridge, e, var).map(AutomaticInit::Folds)
                };
                folds.or_else(|| (!self.host.stopped).then_some(AutomaticInit::NotConstant))
            }
        };
        self.host.stopped |= stopped;
        verdict
    }

    /// Whether the initializer `e` of reference `var`, not a constant
    /// initializer, folds outside a constant context, in the modes in which
    /// a later read evaluates it again (`refold_var_init`).
    pub fn folds_reference(&mut self, bridge: &mut dyn SemaBridge, e: ExprId, var: DeclId) -> bool {
        let lax = (self.run.lax, self.mem.lax);
        (self.run.lax, self.mem.lax) = (true, true);
        let modes = (self.fold_float_ub, self.fold_notes);
        (self.fold_float_ub, self.fold_notes) = (modes.0 | !bridge.ast().lang_c, true);
        let host = self.host_enter(HostMode::Silent);
        let (r, _) = self.eval_ctx(bridge, e, Some(var), true, false, false);
        self.host_leave(host);
        (self.fold_float_ub, self.fold_notes) = modes;
        (self.run.lax, self.mem.lax) = lax;
        r.is_ok()
    }

    /// clang's `-Wconstant-evaluated` of a variable's initializer `e`
    /// that is not checked as `constexpr` or `constinit`: clang's
    /// `CheckCompleteVariableDeclaration` evaluates the initializer of
    /// every variable with static storage, or that might be usable in
    /// constant expressions, as a constant initializer, and
    /// `__builtin_is_constant_evaluated()` (or `std::is_constant_evaluated()`)
    /// called directly by it warns that it is always true there, even when
    /// the initialization then fails. Otherwise silent; not recorded.
    pub fn warn_constant_evaluated(&mut self, bridge: &mut dyn SemaBridge, e: ExprId, var: DeclId) {
        self.cev_warn_next = true;
        let host = self.host_enter(HostMode::Silent);
        let _ = self.eval_ctx(bridge, e, Some(var), true, false, true);
        self.host_leave(host);
        self.cev_warn_next = false;
    }

    /// The contract assertions of the initialization `e` of variable
    /// `var` that is not checked as `constexpr` or `constinit`
    /// ([expr.const.init]/4.1, spec/contracts.md §6.4): whether it is
    /// constant-initialized is decided with every contract assertion
    /// ignored; if it is, the initialization is manifestly
    /// constant-evaluated with the translation unit's semantic, so a
    /// violation under a terminating semantic is an error (GCC's wording,
    /// at the assertion, with the call stack) and one under observe a
    /// warning. Sema calls it only when the translation unit has contract
    /// assertions; an initialization that violates none costs one silent
    /// evaluation. Not recorded.
    pub fn check_contract_init(&mut self, bridge: &mut dyn SemaBridge, e: ExprId, var: DeclId) {
        if self.ctx_depth != 0 {
            return;
        }
        let host = self.host_enter(HostMode::Silent);
        self.check_contract_init_in(bridge, e, var);
        self.host_leave(host);
    }

    /// [`Oven::check_contract_init`] in its host mode.
    fn check_contract_init_in(&mut self, bridge: &mut dyn SemaBridge, e: ExprId, var: DeclId) {
        let _ = self.eval_ctx(bridge, e, Some(var), true, false, true);
        if !std::mem::take(&mut self.contract_violated) {
            return;
        }
        self.contracts_off_next = true;
        let constant = self.eval_ctx(bridge, e, Some(var), true, false, true).0.is_ok();
        self.contracts_off_next = false;
        if !constant {
            // Dynamic initialization: the assertions are checked at run
            // time.
            return;
        }
        let (r, _) = self.eval_ctx(bridge, e, Some(var), false, false, true);
        let violated = std::mem::take(&mut self.contract_violated);
        let Err(f) = r else { return };
        if f.notes.is_empty() {
            return;
        }
        let mut notes = f.notes.into_iter();
        // A violation's note is GCC's message; otherwise a predicate
        // failed to be a constant (the rest of the evaluation is one,
        // as the decision above found), noted by its own reason.
        let (id, loc, first) = if violated {
            let n = notes.next().map(|n| n.loc).unwrap_or_default();
            (kiln_diag::DiagId::oven_contract_predicate_false, n, None)
        } else {
            let n = notes.next();
            let loc = n.as_ref().map(|n| n.loc).unwrap_or_default();
            (kiln_diag::DiagId::oven_contract_condition_not_constant, loc, n)
        };
        let mut d = Diag::new(id, kiln_source::Span::empty(loc)).allow_duplicate();
        for n in first.into_iter().chain(notes) {
            d = d.note(n.msg, kiln_source::Span::empty(n.loc));
        }
        bridge.diag(d);
    }

    /// Whether `var`'s initializer is a constant initializer
    /// ([basic.start.static]/2): it evaluates successfully as a constant
    /// expression. Not recorded in the statistics. An initializer in the
    /// trial-fold walk's domain is answered by the walk (WP-663,
    /// [`Oven::leaf_init`]).
    pub fn is_constant_initialized(&mut self, bridge: &mut dyn SemaBridge, var: DeclId) -> bool {
        self.constant_initialized(bridge, var, true)
    }

    /// [`Oven::is_constant_initialized`] by the full path only (test-only).
    #[doc(hidden)]
    pub fn is_constant_initialized_full(
        &mut self,
        bridge: &mut dyn SemaBridge,
        var: DeclId,
    ) -> bool {
        self.constant_initialized(bridge, var, false)
    }

    /// [`Oven::is_constant_initialized`], with or without its fast path.
    fn constant_initialized(
        &mut self,
        bridge: &mut dyn SemaBridge,
        var: DeclId,
        fast: bool,
    ) -> bool {
        use kiln_ast::decl::VarEvalState;
        let ast = bridge.ast();
        let Some(data) = ast.decls.var(var) else { return false };
        match data.eval.state() {
            VarEvalState::Value(_) | VarEvalState::NotConstant => {
                #[cfg(feature = "op-stats")]
                trial_stats::no_eval();
                return matches!(data.eval.state(), VarEvalState::Value(_));
            }
            _ => {}
        }
        let Some(init) = data.init else { return false };
        #[cfg(feature = "op-stats")]
        let trial = trial_stats::begin(ast, Some(init), self.memo.hits);
        // A block-scope variable's question is asked when a use of it is
        // classified, at parse time: refused silently, so the variable is
        // read from its frame when the function runs (§4); a read that
        // needs its value as a constant then evaluates it speculatively.
        let local = self.host.handler.is_some() && compile::is_local_var(ast, var);
        let host = self.host_enter(if local { HostMode::Silent } else { HostMode::Speculative });
        let r = match fast.then(|| self.leaf_init(bridge, var, init)).flatten() {
            Some(r) => r,
            None => self.eval_ctx(bridge, init, Some(var), true, false, true).0.is_ok(),
        };
        self.host_leave(host);
        #[cfg(feature = "op-stats")]
        trial_stats::end(trial, "is_constant_initialized", r, self.memo.hits);
        r
    }

    /// Whether variable `var` has constant destruction ([expr.const]/7):
    /// destroying it at the end of its lifetime is a constant expression
    /// (clang `VarDecl::evaluateDestruction`, which
    /// `Sema::FinalizeVarWithDestructor` runs for every variable whose
    /// destructor is non-trivial and `constexpr`; such a variable needs no
    /// destructor call, spec/codegen.md). `value` is its initializer's
    /// value, if that is constant; `const_context` whether it is
    /// constant-initialized (the destruction is then manifestly
    /// constant-evaluated). Only the object of a `const` variable is
    /// readable and writable, holding `value` or indeterminate; its
    /// `mutable` members, and every subobject of any other variable, are
    /// outside their lifetime ([expr.const]/5.9, /5.16). Silent and not
    /// recorded in the statistics; `false` inside a running evaluation.
    pub fn has_constant_destruction(
        &mut self,
        bridge: &mut dyn SemaBridge,
        var: DeclId,
        value: Option<ConstValueId>,
        const_context: bool,
    ) -> bool {
        if self.ctx_depth != 0 {
            return false;
        }
        self.types.refresh(bridge);
        self.mp_refresh(bridge);
        let host = self.host_enter(HostMode::Silent);
        self.begin_outermost(true, false, const_context);
        // clang requires no notes at all (`VarDecl::evaluateDestruction`).
        self.run.fold = 0;
        self.run.fold_outer = false;
        let r = self.destroy_var(bridge, var, value);
        self.end_outermost();
        self.host_leave(host);
        r
    }

    /// The global entries (kind and resolution), the provisional ones and
    /// their reusable objects, and the static allocations, as text: the
    /// fast path's equivalence tests compare it (test-only).
    #[doc(hidden)]
    pub fn globals_digest(&self) -> String {
        let mut objs: Vec<_> = self.provisional_objs.iter().collect();
        objs.sort_unstable_by_key(|x| *x.0);
        let statics: Vec<_> =
            self.mem.statics.iter().map(|a| (a.base, a.size, a.flags, a.origin)).collect();
        format!(
            "{:?} {:?} {objs:?} {statics:?}",
            self.globals.iter().map(|g| (g.kind, g.state)).collect::<Vec<_>>(),
            self.provisional
        )
    }

    /// Per-evaluation records and totals.
    pub fn stats(&self) -> &EvalStats {
        &self.stats
    }

    /// Records `n` splices whose operand sema read as a frozen reflection
    /// without an evaluation (the report's `splice_fast` total;
    /// spec/oven.md "Reporting protocol").
    pub fn note_splice_fast(&mut self, n: u64) {
        self.stats.note_splice_fast(n);
    }

    /// Bytes of heap the evaluator holds (capacities of its code, abstract
    /// memory, registers, stacks, caches, scratch buffers and type table). Compiling
    /// new code grows it; re-evaluating compiled code must not
    /// (spec/oven.md "Memory": the frame arena is reset, not freed).
    pub fn footprint(&self) -> usize {
        fn cap<T>(v: &Vec<T>) -> usize {
            v.capacity() * size_of::<T>()
        }
        fn map<K, V>(m: &FxHashMap<K, V>) -> usize {
            m.capacity() * (size_of::<(K, V)>() + 1)
        }
        cap(&self.code)
            + cap(&self.sites)
            + cap(&self.step_locs)
            + cap(&self.origins)
            + cap(&self.traps)
            + cap(&self.inl)
            + cap(&self.funcs)
            + map(&self.func_map)
            + map(&self.base_funcs)
            + map(&self.ctor_steps)
            + self.ctor_steps.values().map(|s| size_of_val(&**s)).sum::<usize>()
            + map(&self.thunks)
            + map(&self.thunks_at)
            + cap(&self.globals)
            + map(&self.global_map)
            + cap(&self.provisional)
            + map(&self.provisional_objs)
            + map(&self.lit_exprs)
            + map(&self.thawed)
            + map(&self.lets)
            + map(&self.unknowns)
            + cap(&self.let_pending)
            + cap(&self.msg_chars)
            + self.mem.footprint()
            + self.udesig.footprint()
            + self.cdtors.capacity() * size_of::<(u32, u32)>()
            + cap(&self.regs)
            + cap(&self.stack)
            + cap(&self.cleanups)
            + self.exc.footprint()
            + self.memo.footprint()
            + self.run.footprint()
            + self.scratch.footprint()
            + self.dms.footprint()
            + self.mp.footprint()
            + self.virt.footprint()
            + self.types.footprint()
    }

    /// [`Oven::footprint`] as accounting rows (`-fkiln-memory-report`,
    /// spec/oven.md "Memory report"): `oven.code` (bytecode words),
    /// `oven.sites` (sites, step locations, origins, traps; count =
    /// sites), `oven.funcs` (compiled functions and thunks, with their
    /// maps and construction steps; count = functions), `oven.thunks`
    /// (the thunk caches; count = cached thunks), `oven.globals` (globals
    /// and the per-variable and per-literal maps; count = globals),
    /// `oven.heap-peak` (the translation unit's evaluation-memory
    /// high-water mark, `Memory::heap_peak`; count = bytes),
    /// `oven.static-peak` (the static space's; count = bytes),
    /// `oven.mem.capacity` (abstract memory's buffers and tables as held;
    /// count = static space bytes; a `.capacity` row, outside the total),
    /// `oven.memo` and `oven.other` (registers, stacks, scratch, type
    /// table). The reserved bytes of every row but the two peaks sum to
    /// [`Oven::footprint`].
    pub fn memory(&self) -> kiln_ast::mem::MemReport {
        use kiln_ast::mem::{MemReport, MemRow};
        fn cap<T>(v: &Vec<T>) -> u64 {
            (v.capacity() * size_of::<T>()) as u64
        }
        fn len<T>(v: &[T]) -> u64 {
            size_of_val(v) as u64
        }
        fn map<K, V>(m: &FxHashMap<K, V>) -> u64 {
            (m.capacity() * (size_of::<(K, V)>() + 1)) as u64
        }
        fn mlen<K, V>(m: &FxHashMap<K, V>) -> u64 {
            (m.len() * (size_of::<(K, V)>() + 1)) as u64
        }
        let steps: u64 = self.ctor_steps.values().map(|s| size_of_val(&**s) as u64).sum();
        let mut r = MemReport::new();
        r.push(MemRow::of_vec("oven.code", &self.code));
        r.push(MemRow::new(
            "oven.sites",
            self.sites.len() as u64,
            len(&self.sites)
                + len(&self.step_locs)
                + len(&self.origins)
                + len(&self.traps)
                + len(&self.inl),
            cap(&self.sites)
                + cap(&self.step_locs)
                + cap(&self.origins)
                + cap(&self.traps)
                + cap(&self.inl),
        ));
        r.push(MemRow::new(
            "oven.funcs",
            self.funcs.len() as u64,
            len(&self.funcs)
                + mlen(&self.func_map)
                + mlen(&self.base_funcs)
                + mlen(&self.ctor_steps)
                + steps,
            cap(&self.funcs)
                + map(&self.func_map)
                + map(&self.base_funcs)
                + map(&self.ctor_steps)
                + steps,
        ));
        r.push(MemRow::new(
            "oven.thunks",
            (self.thunks.len() + self.thunks_at.len()) as u64,
            mlen(&self.thunks) + mlen(&self.thunks_at),
            map(&self.thunks) + map(&self.thunks_at),
        ));
        let globals_live = len(&self.globals)
            + mlen(&self.global_map)
            + len(&self.provisional)
            + mlen(&self.provisional_objs)
            + mlen(&self.lit_exprs)
            + mlen(&self.thawed)
            + mlen(&self.lets)
            + mlen(&self.unknowns)
            + len(&self.let_pending);
        let globals_cap = cap(&self.globals)
            + map(&self.global_map)
            + cap(&self.provisional)
            + map(&self.provisional_objs)
            + map(&self.lit_exprs)
            + map(&self.thawed)
            + map(&self.lets)
            + map(&self.unknowns)
            + cap(&self.let_pending);
        r.push(MemRow::new("oven.globals", self.globals.len() as u64, globals_live, globals_cap));
        // Abstract memory enters the total by its exact high-water marks,
        // not by its buffers' capacity, which doubles as it grows and so
        // moves in steps unrelated to the peak (WP-1315).
        let hp = self.mem.heap_peak();
        r.push(MemRow::new("oven.heap-peak", hp, hp, hp));
        let sp = self.mem.static_peak().max(self.mem.static_top());
        r.push(MemRow::new("oven.static-peak", sp, sp, sp));
        let m = self.mem.footprint() as u64;
        r.push(MemRow::new("oven.mem.capacity", self.mem.static_top(), m, m));
        let m = self.memo.footprint() as u64;
        r.push(MemRow::new("oven.memo", 0, m, m));
        let other =
            (cap(&self.msg_chars) + cap(&self.regs) + cap(&self.stack) + cap(&self.cleanups))
                as usize
                + self.exc.footprint()
                + self.run.footprint()
                + self.scratch.footprint()
                + self.dms.footprint()
                + self.mp.footprint()
                + self.virt.footprint()
                + self.types.footprint();
        r.push(MemRow::new("oven.other", 0, other as u64, other as u64));
        r
    }

    /// The disassembly of everything compiled so far (debugging aid).
    pub fn disassemble(&self) -> String {
        kbc::disassemble(&self.code, 0, self.code.len())
    }

    /// The silent evaluation of a trial fold of `e` (after the leaf fast
    /// path declined): a failed outermost one gives its fresh thunk's code
    /// back (`reclaim.rs`). With the rejected behaviours it recorded.
    fn trial_eval(&mut self, bridge: &mut dyn SemaBridge, e: ExprId) -> Option<FoldValue> {
        let mark = self.trial_mark();
        let (r, c) = self.eval_ctx(bridge, e, None, true, false, false);
        if r.is_err() {
            self.reclaim_failed(mark);
        }
        r.ok().map(|value| FoldValue { value, flags: c.rejected })
    }

    /// Checked variant of [`Oven::trial_eval`], applying `policy` to the
    /// evaluation's [`FoldFlags`].
    fn trial_eval_checked(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        policy: FoldPolicy,
    ) -> Option<FoldValue> {
        let mark = self.trial_mark();
        self.keep_notes_next = true;
        let (r, c) = self.eval_ctx(bridge, e, None, true, false, false);
        self.keep_notes_next = false;
        let v = r.ok();
        if v.is_none() {
            self.reclaim_failed(mark);
        }
        apply_fold_policy(v, c.rejected, policy)
    }

    /// Combines the current evaluation's VM-side and memory-side reliance flags.
    #[inline]
    pub(crate) fn current_rejected(&self) -> FoldFlags {
        self.run.rejected | FoldFlags::from_bits(self.mem.rejected_hit.get())
    }

    /// Whether clang notes one of the behaviours `rejected`, so that a
    /// static variable whose initializer relied on it is not
    /// constant-initialized ([`Oven::static_init`]).
    pub(crate) fn is_noted(&self, rejected: FoldFlags) -> bool {
        rejected.contains(FoldFlags::FOLD_EXTENSION)
            || self.clang_compat >= 22 && rejected.contains(FoldFlags::ENUM_RANGE)
    }

    /// The rejected behaviours that clang notes at this level in a fold:
    /// below 22 an enumeration value out of range is a warning.
    fn noted_kinds(&self) -> FoldFlags {
        let all = FoldFlags::from_bits(u8::MAX);
        if self.clang_compat < 22 { FoldFlags(all.0 & !FoldFlags::ENUM_RANGE.0) } else { all }
    }

    /// Whether a rejected behaviour that clang notes was relied on since the
    /// evaluation began, the calls around the running one included.
    pub(crate) fn noted_so_far(&self) -> bool {
        let outer = self.run.pending_rej.iter().fold(0, |r, &outer| r | outer);
        (self.current_rejected() | FoldFlags::from_bits(outer)).intersects(self.noted_kinds())
    }

    /// Whether an array whose elements a constructor initialized fails the
    /// fold: a rejected behaviour was relied on before its end.
    /// Such a fold is lax, so the calls around it are not memoized.
    pub(crate) fn ctor_array_noted(&self) -> bool {
        self.fold_notes && self.noted_so_far()
    }

    /// Leaves the fold of a `__builtin_constant_p` conditional that began
    /// when nothing clang notes was relied on: clang's `FoldConstant` drops
    /// the notes made in it, so what it relied on does not count. A checked
    /// silent fold reports it all the same ([`vm::RunState::keep_notes`]).
    pub(crate) fn drop_fold_notes(&mut self) {
        if self.run.keep_notes {
            return;
        }
        let keep = !self.noted_kinds().0;
        self.run.rejected = FoldFlags(self.run.rejected.0 & keep);
        self.mem.restore_rejected(self.mem.save_rejected() & keep);
    }

    /// Runs one evaluation context: the outermost one, or one nested in a
    /// bridge callback of the running one (R-OVEN-1). The cost is the
    /// context's own: what its nested contexts cost is excluded (they have
    /// records of their own), though the step budget is shared.
    fn eval_ctx(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: ExprId,
        object: Option<DeclId>,
        silent: bool,
        enum_check: bool,
        const_context: bool,
    ) -> (Result<ConstValueId, EvalFailure>, Cost) {
        self.eval_job(bridge, Job::Expr(e), object, silent, enum_check, const_context)
    }

    /// [`Oven::eval_ctx`] of any job.
    fn eval_job(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: Job,
        object: Option<DeclId>,
        silent: bool,
        enum_check: bool,
        const_context: bool,
    ) -> (Result<ConstValueId, EvalFailure>, Cost) {
        // The ICE breadcrumb (spec/driver.md "Internal compiler errors").
        let _phase =
            kiln_source::activity::enter(kiln_source::activity::Phase::Oven, e.loc(bridge.ast()));
        let start = Instant::now();
        self.types.refresh(bridge);
        self.mp_refresh(bridge);
        let frozen0 = bridge.consts().content_bytes();
        let hits0 = self.memo.hits;
        let inner0 = std::mem::take(&mut self.inner);
        let (r, c, rejected) = if self.ctx_depth == 0 {
            self.eval_outermost(bridge, e, object, silent, enum_check, const_context)
        } else {
            self.eval_nested(bridge, e, object, silent, enum_check, const_context)
        };
        let wall_us = start.elapsed().as_micros() as u64;
        let frozen = bridge.consts().content_bytes().saturating_sub(frozen0);
        let memo_hits = self.memo.hits.saturating_sub(hits0);
        let inner = std::mem::replace(&mut self.inner, inner0);
        if self.ctx_depth > 0 {
            self.inner.steps += c.steps;
            self.inner.frozen += frozen;
            self.inner.memo_hits += memo_hits;
            self.inner.wall_us += wall_us;
        }
        let cost = Cost {
            steps: c.steps.saturating_sub(inner.steps),
            bytes: c.bytes,
            peak: c.peak,
            arena: c.arena,
            calls: c.calls,
            allocs: c.allocs,
            refl: c.refl,
            reclaimed: c.reclaimed,
            frozen: frozen.saturating_sub(inner.frozen),
            memo_hits: memo_hits.saturating_sub(inner.memo_hits),
            wall_us: wall_us.saturating_sub(inner.wall_us),
            rejected,
        };
        // Every context, recorded or not (`-fconstexpr-stats`' trials).
        self.stats.note_job(cost.steps, cost.wall_us, r.is_ok());
        (r, cost)
    }

    /// Runs `job` with registers from `fb`.
    fn run_job(
        &mut self,
        b: &mut dyn SemaBridge,
        job: Job,
        object: Option<DeclId>,
        fb: u32,
    ) -> Result<ConstValueId, EvalFailure> {
        self.unbound(|o| match job {
            Job::Expr(e) => o.eval_inner(b, e, object, fb),
            Job::Chars { size, data } => o.eval_chars(b, size, data, fb),
            Job::Subst { cond, at } => o.eval_subst(b, cond, at, fb),
            Job::WithInt { func, cond, val } => o.eval_with_int(b, func, cond, val, fb),
            Job::Call { f, at } => o.eval_call(b, f, at, fb),
            Job::ObjectSize { p, ty } => o.eval_object_size(b, p, ty, fb),
            Job::Frame(e) => o.eval_frame(b, e, fb),
        })
    }

    /// The outermost context: owns the frame and heap spaces, reset at its
    /// end.
    fn eval_outermost(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: Job,
        object: Option<DeclId>,
        silent: bool,
        enum_check: bool,
        const_context: bool,
    ) -> (Result<ConstValueId, EvalFailure>, vm::Counters, FoldFlags) {
        self.begin_outermost(silent, enum_check, const_context);
        let r = self.run_job(bridge, e, object, 0);
        let rejected = self.current_rejected();
        let c = self.end_outermost();
        (r, c, rejected)
    }

    /// Starts the outermost context: globals resolved provisionally are
    /// forgotten, the counters reset.
    fn begin_outermost(&mut self, silent: bool, enum_check: bool, const_context: bool) {
        self.clear_provisional_caches();
        self.clear_provisional_globals();
        self.run.silent = silent;
        self.run.enum_check = enum_check;
        self.run.const_context = const_context;
        self.run.fold = u8::from(silent && !const_context);
        self.run.fold_outer = self.run.is_fold();
        self.run.cev_warn = std::mem::take(&mut self.cev_warn_next);
        self.run.ub_check = std::mem::take(&mut self.ub_check_next);
        self.run.potential = std::mem::take(&mut self.potential_next);
        self.run.contracts_off = std::mem::take(&mut self.contracts_off_next);
        self.run.checking = std::mem::take(&mut self.checking_next);
        self.run.keep_notes = std::mem::take(&mut self.keep_notes_next);
        self.mem.set_checking(self.run.checking);
        self.run.rejected = FoldFlags::NONE;
        self.mem.clear_rejected();
        self.contract_violated = false;
        self.run.overflows.clear();
        self.run.plain = std::mem::take(&mut self.plain_next);
        self.run.counters = vm::Counters::default();
        self.step_stop = self.budget.steps;
        self.run.nesting = 0;
        self.run.nesting_hits = 0;
        if !self.run.nesting_provisional.is_empty() {
            for (g, _) in self.run.nesting_provisional.drain() {
                self.globals[g as usize].state = compile::GState::Unresolved;
            }
        }
        self.run.charge_var_init = false;
        self.run.var_limit = None;
        self.run.depth_base = 0;
        if !self.run.injected.is_empty() {
            self.run.injected.clear();
        }
        (self.run.inj_lo, self.run.inj_hi, self.run.inj_anchor) = (0, 0, 0);
        self.mem.allocated = 0;
        self.mem.peak = 0;
        self.mem.fold_peak();
        self.mem.arena_peak = 0;
        self.mem.heap_allocs = 0;
        self.mem.ctx = 0;
        self.ctx_depth = 1;
    }

    /// Ends the outermost context: its cost; the frame and heap spaces
    /// are reset.
    fn end_outermost(&mut self) -> vm::Counters {
        self.clear_provisional_caches();
        if !self.run.nesting_provisional.is_empty() {
            for (g, _) in self.run.nesting_provisional.drain() {
                self.globals[g as usize].state = compile::GState::Unresolved;
            }
        }
        self.ctx_depth = 0;
        self.run.plain = false;
        self.run.fold_outer = false;
        self.run.checking = false;
        self.run.keep_notes = false;
        self.mem.set_checking(false);
        self.run.rejected = FoldFlags::NONE;
        self.mem.clear_rejected();
        let mut c = self.run.counters;
        c.bytes = self.mem.allocated;
        c.peak = self.mem.peak;
        c.arena = self.mem.arena_peak;
        c.allocs = self.mem.heap_allocs;
        c.reclaimed = self.mem.allocated.saturating_sub(self.mem.held());
        self.stats.note_static_peak(self.mem.static_peak());
        self.mem.reset();
        self.stack.clear();
        self.cdtors.clear();
        self.cleanups.clear();
        // The next evaluation's objects reuse this one's encodings.
        self.run.end_param = 0;
        self.exc.clear();
        c
    }

    /// A context nested in a bridge callback of the running one: runs on
    /// the same spaces above everything live, and frees what it allocated
    /// (frame objects by mark, heap allocations by context) at its end.
    /// Its counters are its own; the step budget continues the enclosing
    /// one's, and its calls count from the depth that started it.
    fn eval_nested(
        &mut self,
        bridge: &mut dyn SemaBridge,
        e: Job,
        object: Option<DeclId>,
        silent: bool,
        enum_check: bool,
        const_context: bool,
    ) -> (Result<ConstValueId, EvalFailure>, vm::Counters, FoldFlags) {
        // The enclosing calls ran an evaluation a cached result would skip.
        self.run.impure += 1;
        // Inside a session's run: the translation unit's limits, from
        // zero (spec/eval-session.md §5).
        let sess = if self.sess.is_some() { self.session_nested_begin() } else { None };
        let depth_base = if sess.is_some() { 0 } else { self.active_calls() + 1 };
        if depth_base >= self.budget.depth {
            let notes = if silent {
                Vec::new()
            } else {
                let loc = e.loc(bridge.ast());
                vec![Note::new(
                    loc,
                    format!(
                        "constexpr evaluation exceeded maximum depth of {} calls",
                        self.budget.depth
                    ),
                )]
            };
            let f = EvalFailure { kind: FailKind::DepthLimit, notes };
            if let Some(s) = sess {
                self.session_nested_end(s);
            }
            return (Err(f), vm::Counters::default(), FoldFlags::NONE);
        }
        let run = (
            self.run.silent,
            self.run.enum_check,
            self.run.const_context,
            self.run.fold,
            self.run.cev_warn,
            self.run.plain,
            self.run.counters,
            self.run.object,
            self.run.maxd,
            self.run.depth_base,
            self.run.ub_check,
            self.run.inj_anchor,
            self.run.charge_var_init,
            self.run.var_limit,
            self.run.checking,
            self.run.keep_notes,
            self.mem.check_mask,
            self.run.rejected,
        );
        let saved_mem_rej = self.mem.save_rejected();
        let mem = (
            self.mem.allocated,
            self.mem.peak,
            self.mem.arena_peak,
            self.mem.heap_allocs,
            self.mem.ctx,
            self.mem.cur_frame,
        );
        let sp = self.stack.len();
        let mark = self.mem.mark();
        let (live0, arena0, steps0, held0) =
            (self.mem.live_bytes(), self.mem.arena(), self.run.counters.steps, self.mem.held());
        // Registers above every live frame's.
        let fb = self.nested_frame_base();
        let ctx = self.ctx_depth;
        self.ctx_depth += 1;
        self.run.silent = silent;
        self.run.enum_check = enum_check;
        self.run.const_context = const_context;
        self.run.fold = u8::from(silent && !const_context);
        self.run.cev_warn = std::mem::take(&mut self.cev_warn_next);
        self.run.plain = std::mem::take(&mut self.plain_next);
        self.run.ub_check = false;
        self.run.charge_var_init = false;
        self.run.var_limit = None;
        self.run.checking = std::mem::take(&mut self.checking_next);
        self.run.keep_notes = std::mem::take(&mut self.keep_notes_next);
        self.mem.set_checking(self.run.checking);
        self.run.rejected = FoldFlags::NONE;
        self.mem.clear_rejected();
        let start = if sess.is_some() { 0 } else { steps0 };
        self.run.counters = vm::Counters { steps: start, ..vm::Counters::default() };
        self.run.maxd = 0;
        self.run.depth_base = depth_base;
        // An instantiation the enclosing evaluation needs sees what that
        // evaluation sees (its context's hidden completions stay hidden);
        // a constexpr local's initializer in it hides only the
        // completions from here on (spec/reflection.md §6.2).
        self.run.inj_anchor = self.run.injected.len() as u32;
        self.mem.allocated = 0;
        self.mem.peak = live0;
        self.mem.arena_peak = arena0;
        self.mem.heap_allocs = 0;
        self.mem.ctx = ctx;
        let r = self.run_job(bridge, e, object, fb);
        let rejected = self.current_rejected();
        let maxd = self.run.maxd;
        let steps1 = self.run.counters.steps;
        let c = vm::Counters {
            steps: steps1 - start,
            bytes: self.mem.allocated,
            peak: self.mem.peak.saturating_sub(live0),
            calls: self.run.counters.calls,
            arena: self.mem.arena_peak.saturating_sub(arena0),
            allocs: self.mem.heap_allocs,
            refl: self.run.counters.refl,
            reclaimed: self.mem.allocated.saturating_sub(self.mem.held().saturating_sub(held0)),
        };
        // The nested context's peak is its own (exclusive) and is restored
        // away below; the translation unit's high-water mark keeps it.
        self.mem.fold_peak();
        self.mem.free_heap_of(ctx, &self.types);
        self.mem.release(mark, &self.types);
        self.stack.truncate(sp);
        self.ctx_depth -= 1;
        let counters;
        (
            self.run.silent,
            self.run.enum_check,
            self.run.const_context,
            self.run.fold,
            self.run.cev_warn,
            self.run.plain,
            counters,
            self.run.object,
            self.run.maxd,
            self.run.depth_base,
            self.run.ub_check,
            self.run.inj_anchor,
            self.run.charge_var_init,
            self.run.var_limit,
            self.run.checking,
            self.run.keep_notes,
            self.mem.check_mask,
            self.run.rejected,
        ) = run;
        self.mem.restore_rejected(saved_mem_rej);
        // A run is not charged for the nested evaluation (§5).
        let steps = if sess.is_some() { steps0 } else { steps1 };
        self.run.counters = vm::Counters { steps, ..counters };
        (
            self.mem.allocated,
            self.mem.peak,
            self.mem.arena_peak,
            self.mem.heap_allocs,
            self.mem.ctx,
            self.mem.cur_frame,
        ) = mem;
        if let Some(s) = sess {
            self.session_nested_end(s);
            // Its cost is the open unit's, or the run's now (§5.1).
            let cost = NestedCost {
                steps: c.steps,
                calls: c.calls,
                peak: c.peak,
                arena: c.arena,
                depth: maxd,
            };
            if let Some(now) = bridge.session_nested_cost(cost) {
                self.session_charge(now);
            }
        }
        (r, c, rejected)
    }
}

/// What one evaluation context cost on its own.
#[derive(Clone, Copy, Debug, Default)]
struct Cost {
    steps: u64,
    bytes: u64,
    peak: u64,
    arena: u64,
    calls: u64,
    allocs: u64,
    refl: u64,
    reclaimed: u64,
    frozen: u64,
    memo_hits: u64,
    wall_us: u64,
    rejected: FoldFlags,
}

/// Whether `e` is a glvalue ([basic.lval]/1).
fn is_glvalue(ast: &Ast, e: ExprId) -> bool {
    ast.exprs.get(e).value_category().is_glvalue()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_flags_and_policy_helpers() {
        let mut f = FoldFlags::NONE;
        assert!(f.is_empty());
        assert!(!f.any());
        f |= FoldFlags::ENUM_RANGE;
        assert!(f.any());
        assert!(f.contains(FoldFlags::ENUM_RANGE));
        assert!(!f.contains(FoldFlags::LAX_READ));
        let both = f | FoldFlags::NON_CONSTANT_OP;
        assert!(both.contains(FoldFlags::ENUM_RANGE));
        assert!(both.contains(FoldFlags::NON_CONSTANT_OP));
        assert!(both.intersects(FoldFlags::NON_CONSTANT_OP | FoldFlags::FOLD_EXTENSION));
        assert_eq!(both & FoldFlags::ENUM_RANGE, FoldFlags::ENUM_RANGE);

        let all = FoldFlags::ENUM_RANGE
            | FoldFlags::NON_CONSTANT_OP
            | FoldFlags::LAX_READ
            | FoldFlags::FOLD_EXTENSION;
        assert_eq!(all.bits(), 0x0F);
        assert_eq!(u16::from(all.bits()) << mem::flags::REJECTED_SHIFT, mem::flags::REJECTED_MASK);

        let cv = ConstValueId::new(1);
        let clean = FoldValue { value: cv, flags: FoldFlags::NONE };
        assert!(!clean.relied_on_rejected());
        assert_eq!(clean.strict_value(), Some(cv));
        assert_eq!(apply_fold_policy(Some(cv), FoldFlags::NONE, FoldPolicy::Report), Some(clean));
        assert_eq!(apply_fold_policy(Some(cv), FoldFlags::NONE, FoldPolicy::Strict), Some(clean));

        let tainted = FoldValue { value: cv, flags: FoldFlags::ENUM_RANGE };
        assert!(tainted.relied_on_rejected());
        assert_eq!(tainted.strict_value(), None);
        assert_eq!(
            apply_fold_policy(Some(cv), FoldFlags::ENUM_RANGE, FoldPolicy::Report),
            Some(tainted)
        );
        assert_eq!(apply_fold_policy(Some(cv), FoldFlags::ENUM_RANGE, FoldPolicy::Strict), None);
        assert_eq!(apply_fold_policy(None, FoldFlags::NONE, FoldPolicy::Report), None);
    }

    #[test]
    fn memory_rejected_bits_propagate_on_reads_only() {
        let mut m = Memory::new(1 << 20);
        let d = DeclId::new(1);
        let fl = mem::flags::CONST
            | (u16::from(FoldFlags::ENUM_RANGE.bits()) << mem::flags::REJECTED_SHIFT);
        let p = m.alloc_static(ty::OTy(0), 4, fl, mem::Origin::Global(d));
        assert_eq!(m.rejected_hit.get(), 0);

        // Unchecked mode ignores REJECTED_MASK on the fast path.
        assert!(m.check(p, 4, false).is_ok());
        assert_eq!(m.rejected_hit.get(), 0);

        // Checked mode propagates REJECTED_MASK on reads only.
        m.set_checking(true);
        assert!(m.check(p, 4, true).is_ok());
        assert_eq!(m.rejected_hit.get(), 0);

        assert!(m.check(p, 4, false).is_ok());
        assert_eq!(FoldFlags::from_bits(m.rejected_hit.get()), FoldFlags::ENUM_RANGE);

        // Lax read on an EXTERNAL + LAX_READ static allocation records LAX_READ.
        m.clear_rejected();
        m.lax = true;
        let q = m.alloc_static_in(
            ty::OTy(0),
            4,
            mem::flags::EXTERNAL | mem::flags::CONST,
            mem::Origin::External(d),
            mem::LAX_READ,
        );
        assert!(m.check(q, 4, false).is_ok());
        assert_eq!(FoldFlags::from_bits(m.rejected_hit.get()), FoldFlags::LAX_READ);
    }
}
