//! Statements: the 16-byte [`StmtNode`] header and side records
//! (spec/ast.md §6).
#![warn(missing_docs)]

use kiln_source::Loc;

use kiln_source::symbol::Symbol;

use crate::ids::{DeclId, ExprId, ListId, RawId, StmtId, StringLitId};
use crate::mem::{HeapSize, MemReport, VecDims};

/// Statement kinds (spec/ast.md §6; clang's class names). The numbering is
/// stable.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
#[repr(u8)]
#[allow(missing_docs, reason = "named after clang's Stmt classes; see spec/ast.md §6")]
pub enum StmtKind {
    CompoundStmt,
    DeclStmt,
    ExprStmt,
    NullStmt,
    IfStmt,
    SwitchStmt,
    CaseStmt,
    DefaultStmt,
    BreakStmt,
    ContinueStmt,
    WhileStmt,
    DoStmt,
    ForStmt,
    ReturnStmt,
    LabelStmt,
    GotoStmt,
    IndirectGotoStmt,
    AttributedStmt,
    CXXForRangeStmt,
    CXXExpansionStmt,
    CXXTryStmt,
    CXXCatchStmt,
    CoroutineBodyStmt,
    CoreturnStmt,
    GCCAsmStmt,
    ContractAssertStmt,
}

/// The kind of a contract assertion ([basic.contract.general], P2900;
/// spec/contracts.md §4): `ContractAssertStmt.aux & ContractKind::MASK`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
#[repr(u16)]
pub enum ContractKind {
    /// An assertion-statement, `contract_assert(p);` ([stmt.contract.assert]).
    Assert = 0,
    /// A precondition specifier, `pre(p)` ([dcl.contract.func]).
    Pre = 1,
    /// A postcondition specifier, `post(r: p)` ([dcl.contract.func]).
    Post = 2,
}

impl ContractKind {
    /// The bits of `aux` holding the kind.
    pub const MASK: u16 = 3;
    /// The first `aux` bit of the evaluation-semantic slot (two bits, 0 =
    /// the translation unit's `-fcontract-evaluation-semantic=`; resolved
    /// at evaluation, WP-707).
    pub const SEMANTIC_SHIFT: u16 = 2;

    /// The kind held in `aux`.
    pub const fn from_aux(aux: u16) -> Self {
        match aux & Self::MASK {
            1 => ContractKind::Pre,
            2 => ContractKind::Post,
            _ => ContractKind::Assert,
        }
    }

    /// The keyword spelling (`contract_assert`, `pre`, `post`).
    pub const fn keyword(self) -> &'static str {
        match self {
            ContractKind::Assert => "contract_assert",
            ContractKind::Pre => "pre",
            ContractKind::Post => "post",
        }
    }

    /// The ast-dump word (spec/contracts.md §7).
    pub const fn name(self) -> &'static str {
        match self {
            ContractKind::Assert => "assert",
            ContractKind::Pre => "pre",
            ContractKind::Post => "post",
        }
    }
}

/// A contract evaluation semantic ([basic.contract.eval]/1, P2900;
/// spec/contracts.md §6): `-fcontract-evaluation-semantic=`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, kiln_snap::Snap)]
pub enum ContractSemantic {
    /// The predicate is not evaluated.
    Ignore,
    /// A violation calls the handler, then execution continues.
    Observe,
    /// A violation calls the handler, then the program terminates (the
    /// default, as GCC's).
    #[default]
    Enforce,
    /// A violation terminates at once, with no handler.
    QuickEnforce,
}

impl ContractSemantic {
    /// The semantic the driver flag value `s` names.
    pub fn from_flag(s: &str) -> Option<Self> {
        Some(match s {
            "ignore" => ContractSemantic::Ignore,
            "observe" => ContractSemantic::Observe,
            "enforce" => ContractSemantic::Enforce,
            "quick_enforce" | "quick-enforce" => ContractSemantic::QuickEnforce,
            _ => return None,
        })
    }

    /// Whether the semantic checks the predicate at all.
    pub const fn checks(self) -> bool {
        !matches!(self, ContractSemantic::Ignore)
    }
}

/// Where function contract assertions are checked (GCC 16.1's
/// `-fcontracts-client-check=none|pre|all` and
/// `-fcontracts-definition-check=on|off`; spec/contracts.md §6.1,
/// WP-1485): `client` at each direct call of a function other than a
/// constructor or destructor, in the caller (`Pre`: the preconditions;
/// `All`: the postconditions too), `definition` in the called function.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ContractChecks {
    /// The kinds checked by the caller.
    pub client: ClientCheck,
    /// Whether the called function checks its own pre- and postconditions.
    pub definition: bool,
}

impl Default for ContractChecks {
    fn default() -> Self {
        ContractChecks { client: ClientCheck::None, definition: true }
    }
}

impl ContractChecks {
    /// Whether a caller checks the assertions of kind `k` (`Pre` or
    /// `Post`) of a function it calls directly.
    pub fn client_checks(self, k: ContractKind) -> bool {
        match self.client {
            ClientCheck::None => false,
            ClientCheck::Pre => k == ContractKind::Pre,
            ClientCheck::All => true,
        }
    }

    /// Whether a constant evaluation checks the assertions of kind `k` of
    /// a function it calls (`structor`: a constructor or destructor, never
    /// checked by the caller): where either side checks them at run time
    /// (spec/contracts.md §6.4).
    pub fn evaluation_checks(self, k: ContractKind, structor: bool) -> bool {
        self.definition || (!structor && self.client_checks(k))
    }
}

/// The `-fcontracts-client-check=` value ([`ContractChecks::client`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClientCheck {
    /// No caller-side checks (GCC's default).
    None,
    /// The preconditions.
    Pre,
    /// The preconditions and the postconditions.
    All,
}

/// Where a contract assertion is and what it says, for the
/// `contract_violation` object codegen builds (spec/contracts.md §6.3):
/// the `const char *` values point to frozen string literal objects.
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub struct ContractSite {
    /// The presumed file name of the assertion's keyword.
    pub file: crate::ConstValueId,
    /// `__PRETTY_FUNCTION__` of the function the assertion belongs to.
    pub function: crate::ConstValueId,
    /// The predicate's source text.
    pub comment: crate::ConstValueId,
    /// The presumed line of the keyword.
    pub line: u32,
    /// The column of the keyword.
    pub column: u32,
}

/// `IfStmt.aux`: the form of the `if` ([stmt.if]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, kiln_snap::Snap)]
#[repr(u16)]
pub enum IfKind {
    /// `if (c)`.
    #[default]
    Ordinary = 0,
    /// `if constexpr (c)`.
    Constexpr = 1,
    /// `if consteval`.
    Consteval = 2,
    /// `if !consteval`.
    NotConsteval = 3,
}

/// The 16-byte statement header (spec/ast.md §6; one byte of padding
/// after `kind`: the per-kind flags byte was always zero and is gone,
/// WP-2026, per-kind bits live in `aux`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct StmtNode {
    kind: StmtKind,
    aux: u16,
    loc: Loc,
    a: u32,
    b: u32,
}

impl StmtNode {
    /// A header (the builder; the module image's loader).
    pub const fn new(kind: StmtKind, aux: u16, loc: Loc, a: u32, b: u32) -> Self {
        StmtNode { kind, aux, loc, a, b }
    }
    /// The kind.
    pub const fn kind(&self) -> StmtKind {
        self.kind
    }
    /// Per-kind auxiliary value (`IfKind` for `IfStmt`).
    pub const fn aux(&self) -> u16 {
        self.aux
    }
    /// The keyword / start location.
    pub const fn loc(&self) -> Loc {
        self.loc
    }
    /// Operand word `a`.
    pub const fn a(&self) -> u32 {
        self.a
    }
    /// Operand word `b`.
    pub const fn b(&self) -> u32 {
        self.b
    }
}

/// Side record of an `IfStmt` (the dump's `has_init`, `has_var`,
/// `has_else` come from the optional slots).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, kiln_snap::Snap)]
pub struct IfData {
    /// The init-statement.
    pub init: Option<StmtId>,
    /// The condition variable (`if (T x = e)`).
    pub cond_var: Option<DeclId>,
    /// The condition (`None` for `if consteval`).
    pub cond: Option<ExprId>,
    /// The then-branch (`None` when discarded in an instantiation).
    pub then: Option<StmtId>,
    /// The else-branch.
    pub els: Option<StmtId>,
}

/// Side record of a `SwitchStmt`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct SwitchData {
    /// The init-statement.
    pub init: Option<StmtId>,
    /// The condition variable.
    pub cond_var: Option<DeclId>,
    /// The condition.
    pub cond: ExprId,
    /// The body.
    pub body: StmtId,
    /// The `CaseStmt`/`DefaultStmt`s of this switch, in source order.
    pub cases: ListId,
}

/// Side record of a `CaseStmt`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct CaseData {
    /// The label value (a `ConstantExpr` unless value-dependent).
    pub lhs: ExprId,
    /// GNU range end.
    pub rhs: Option<ExprId>,
    /// The labelled statement.
    pub sub: StmtId,
}

/// Side record of `WhileStmt`, `DoStmt` and `ForStmt`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, kiln_snap::Snap)]
pub struct LoopData {
    /// `for` init-statement.
    pub init: Option<StmtId>,
    /// Condition variable (`while (T x = e)`, `for (; T x = e;)`).
    pub cond_var: Option<DeclId>,
    /// The condition (`None` for `for (;;)`).
    pub cond: Option<ExprId>,
    /// `for` increment.
    pub inc: Option<ExprId>,
    /// The body.
    pub body: Option<StmtId>,
}

/// Side record of a `CXXForRangeStmt`: clang's desugaring of
/// [stmt.ranged]/1, every slot kept. `begin`, `end`, `cond` and `inc`
/// are `None` while the range is type-dependent (a template pattern).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct RangeForData {
    /// The C++20 init-statement.
    pub init: Option<StmtId>,
    /// `auto&& __range = for-range-initializer;`
    pub range: DeclId,
    /// `auto __begin = begin-expr;`
    pub begin: Option<DeclId>,
    /// `auto __end = end-expr;`
    pub end: Option<DeclId>,
    /// `__begin != __end`
    pub cond: Option<ExprId>,
    /// `++__begin`
    pub inc: Option<ExprId>,
    /// The for-range-declaration, initialized from `*__begin`.
    pub loop_var: DeclId,
    /// The body.
    pub body: StmtId,
    /// The `:` (where the implicit `__begin`/`__end` variables and
    /// expressions are located; diagnostics at instantiation).
    pub colon: Loc,
}

/// The form of an expansion statement ([stmt.expand]/3, P1306R5):
/// `CXXExpansionStmt.aux & ExpansionForm::MASK`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, kiln_snap::Snap)]
#[repr(u16)]
pub enum ExpansionForm {
    /// Not known yet: the expansion-initializer is type-dependent.
    #[default]
    Dependent = 0,
    /// Over an expansion-init-list `{ a, b }`.
    Enumerating = 1,
    /// Over an expansion-iterable expression (`begin`/`end`).
    Iterating = 2,
    /// Over the elements of a structured binding declaration.
    Destructuring = 3,
}

impl ExpansionForm {
    /// The bits of `aux` holding the form.
    pub const MASK: u16 = 3;
    /// `aux` bit: the statement was expanded (its `prelude` and
    /// `expansions` are set; its pattern parts are not to be walked).
    pub const EXPANDED: u16 = 4;

    /// The form held in `aux`.
    pub const fn from_aux(aux: u16) -> Self {
        match aux & Self::MASK {
            1 => ExpansionForm::Enumerating,
            2 => ExpansionForm::Iterating,
            3 => ExpansionForm::Destructuring,
            _ => ExpansionForm::Dependent,
        }
    }

    /// The name the dump uses.
    pub const fn name(self) -> &'static str {
        match self {
            ExpansionForm::Dependent => "dependent",
            ExpansionForm::Enumerating => "enumerating",
            ExpansionForm::Iterating => "iterating",
            ExpansionForm::Destructuring => "destructuring",
        }
    }
}

/// How the elements of an iterating expansion statement were counted
/// ([stmt.expand]/5.2): what [`ExpansionData::count`] holds, whose first
/// three entries are the same in every counted form (spec/ast.md §5.1
/// "Counting probes").
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
#[repr(u8)]
pub enum ExpansionCount {
    /// Not counted: a pattern, or an enumerating or destructuring
    /// statement. The list is empty.
    None = 0,
    /// By one difference. `[end-expr, begin - begin, ++b, end - begin]`.
    Difference = 1,
    /// By tests. `[end-expr, begin - begin, ++b, begin != end]`, then
    /// `begin + i != end` for `i == 1` exactly when the statement has an
    /// element.
    Compared = 2,
    /// By tests on the elements' own `__iter`, at least one element.
    /// `[end-expr, begin - begin, ++b, begin != end, __iter != end,
    /// begin + N]`: the test is that of `i == 1`, and the last entry
    /// initialized the `__iter` that is no element's (`i == N`).
    ComparedIter = 3,
}

/// Side record of a `CXXExpansionStmt` ([stmt.expand], P1306R5). The
/// pattern parts (`decl`, `body`, and the initializer) are a template
/// pattern at the depth in the node's `b`; once expanded, `prelude` and
/// `expansions` are the statement's code ([stmt.expand]/5) and the
/// pattern parts are kept only for the dump.
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct ExpansionData {
    /// The init-statement.
    pub init: Option<StmtId>,
    /// The for-range-declaration, initialized from a
    /// `CXXExpansionSelectExpr` (the pattern of each element's variable).
    pub decl: DeclId,
    /// The expressions of an expansion-init-list (a list of `ExprId`;
    /// enumerating form).
    pub exprs: ListId,
    /// The expansion-initializer expression (`None` for an
    /// expansion-init-list).
    pub range_init: Option<ExprId>,
    /// The compound-statement (a pattern).
    pub body: StmtId,
    /// Expanded: the declaration statements before the first element
    /// (`range` and `begin`, or the structured binding declaration; a
    /// list of `StmtId`).
    pub prelude: ListId,
    /// Expanded: one `CompoundStmt` per element, `{ decl = element;
    /// body }` (a list of `StmtId`).
    pub expansions: ListId,
    /// Expanded, iterating: the counting probes (a list of `ExprId`),
    /// in the order [`Self::count_form`] gives. They say what `end` and
    /// the count's operators selected, for this instantiation. They are
    /// done with when the statement is built: nothing evaluates or emits
    /// them again. An entry may name `__range`, `__begin` and, in entry 4
    /// of [`ExpansionCount::ComparedIter`] when the statement has two or
    /// more elements, the `__iter` of element 1, which statements declare;
    /// every other variable an entry names has no initializer
    /// ([`crate::decl::DeclArena::retire_init`]), and the list is the only
    /// place that names it.
    pub count: ListId,
    /// Which entries [`Self::count`] has.
    pub count_form: ExpansionCount,
    /// The `:`.
    pub colon: Loc,
}

/// Side record of a `CoroutineBodyStmt` ([dcl.fct.def.coroutine]/5;
/// clang's `CoroutineBodyStmt` slots): the function body as written and
/// the statements and expressions Sema builds around it. Built only for
/// a coroutine that is not a template pattern.
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct CoroutineBodyData {
    /// The function body as written.
    pub body: StmtId,
    /// The promise object `__promise`.
    pub promise: DeclId,
    /// The `DeclStmt` declaring [`Self::promise`].
    pub promise_stmt: StmtId,
    /// `co_await __promise.initial_suspend()` (an implicit `CoawaitExpr`,
    /// a full-expression).
    pub init_suspend: ExprId,
    /// `co_await __promise.final_suspend()`.
    pub final_suspend: ExprId,
    /// `__promise.unhandled_exception();` (an `ExprStmt`), run by the
    /// implicit `catch (...)` around the body; `None` without exceptions.
    pub on_exception: Option<StmtId>,
    /// The implicit `co_return;` when the promise has `return_void`.
    pub on_fallthrough: Option<StmtId>,
    /// The allocation call `operator new(__builtin_coro_size(), ...)`.
    pub allocate: ExprId,
    /// The deallocation call `operator delete(__builtin_coro_free(
    /// __builtin_coro_frame()), ...)`.
    pub deallocate: ExprId,
    /// `__promise.get_return_object()`: the initializer of the returned
    /// object (converted to the return type when it is initialized
    /// directly, [`Self::result_decl`] `None`).
    pub return_value: ExprId,
    /// The `__coro_gro` variable holding the result of
    /// `get_return_object()` when its type is not the return type.
    pub result_decl: Option<DeclId>,
    /// The return to the caller at the first suspension: `return
    /// __coro_gro;` (converted to the return type) with a
    /// [`Self::result_decl`], `return get_return_object();` when its type
    /// is the return type, `None` when the function returns `void`.
    pub return_stmt: Option<StmtId>,
    /// `return P::get_return_object_on_allocation_failure();`.
    pub return_on_alloc_failure: Option<StmtId>,
    /// The parameter copies ([dcl.fct.def.coroutine]/13): a `ListId` of
    /// `DeclStmt`s, one per parameter, in parameter order.
    pub param_moves: ListId,
}

/// One operand of a `GCCAsmStmt` ([dcl.asm], GNU extended asm): an
/// output or input `[name] "constraint" (expr)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct AsmOperand {
    /// The symbolic name (`[name]`), if any.
    pub name: Option<Symbol>,
    /// The constraint string (an ordinary literal).
    pub constraint: StringLitId,
    /// The constraint literal's location.
    pub constraint_loc: Loc,
    /// The operand expression (an lvalue for outputs).
    pub expr: ExprId,
}

/// Side record of a `GCCAsmStmt` (GNU extended asm; `aux` bit 0 =
/// `volatile`, bit 1 = `goto`, bit 2 = `inline`, bit 3 = basic asm
/// without any `:`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct AsmData {
    /// The assembler template (an ordinary literal).
    pub string: StringLitId,
    /// The template literal's first token location.
    pub string_loc: Loc,
    /// Index of the first operand in the operand table (outputs first,
    /// then inputs).
    pub operands: u32,
    /// The number of outputs.
    pub num_outputs: u32,
    /// The number of inputs.
    pub num_inputs: u32,
    /// The clobber strings (a `ListId` of `StringLitId`s).
    pub clobbers: ListId,
    /// The `asm goto` labels (a `ListId` of `Label` `DeclId`s).
    pub labels: ListId,
    /// The closing `)`.
    pub rparen: Loc,
    /// clang's `!srcloc` values (a raw `u32` list): the template's begin
    /// location then each later line's first byte, as clang's raw
    /// `SourceLocation` encoding of a main-file location (offset + 2).
    pub srclocs: ListId,
}

impl AsmData {
    /// Whether the back end needs a diagnostic location for this statement.
    /// An empty barrier has neither instructions nor operands to diagnose.
    /// Code generation alone asks: the outcome digest writes no location of an
    /// `asm` statement.
    #[must_use]
    pub fn needs_srcloc(&self, ast: &crate::Ast) -> bool {
        !ast.strings.bytes(self.string).is_empty()
            || self.num_outputs != 0
            || self.num_inputs != 0
            || !ast.lists.get(self.labels).is_empty()
            || ast
                .lists
                .iter::<StringLitId>(self.clobbers)
                .any(|id| ast.strings.bytes(id) != b"memory")
    }
}

/// `GCCAsmStmt` `aux` bits.
pub mod asm_bits {
    /// `asm volatile`.
    pub const VOLATILE: u16 = 1;
    /// `asm goto`.
    pub const GOTO: u16 = 2;
    /// `asm inline`.
    pub const INLINE: u16 = 4;
    /// Basic asm (no `:` at all).
    pub const BASIC: u16 = 8;
}

/// Statement headers and side records. Index 0 of every vector is a dummy.
#[derive(Debug, kiln_snap::Snap)]
pub struct StmtArena {
    nodes: Vec<StmtNode>,
    ifs: Vec<IfData>,
    switches: Vec<SwitchData>,
    cases: Vec<CaseData>,
    loops: Vec<LoopData>,
    range_fors: Vec<RangeForData>,
    expansions: Vec<ExpansionData>,
    asms: Vec<AsmData>,
    asm_operands: Vec<AsmOperand>,
    coros: Vec<CoroutineBodyData>,
    /// The FP pragma overrides compound statements record (index 0: none;
    /// WP-806, spec/codegen.md "Floating-point semantics").
    fp_overrides: Vec<crate::fp::FpOverride>,
    /// Written last-token locations (`;`, `}` for a `consteval` block, `:` for
    /// a C++23 trailing label at `}`) for statements whose end cannot be
    /// derived from `rbrace` or sub-statements (spec/ast.md §26, WP-3702).
    /// Sorted by strictly ascending `StmtId`.
    end_locs: Vec<(StmtId, Loc)>,
}

impl Default for StmtArena {
    fn default() -> Self {
        let de = ExprId::new(ExprId::MAX_INDEX);
        let ds = StmtId::new(StmtId::MAX_INDEX);
        Self {
            nodes: vec![StmtNode::new(StmtKind::NullStmt, 0, Loc::INVALID, 0, 0)],
            ifs: vec![IfData::default()],
            switches: vec![SwitchData {
                init: None,
                cond_var: None,
                cond: de,
                body: ds,
                cases: ListId::EMPTY,
            }],
            cases: vec![CaseData { lhs: de, rhs: None, sub: ds }],
            loops: vec![LoopData::default()],
            range_fors: vec![RangeForData {
                init: None,
                range: DeclId::new(DeclId::MAX_INDEX),
                begin: None,
                end: None,
                cond: None,
                inc: None,
                loop_var: DeclId::new(DeclId::MAX_INDEX),
                body: ds,
                colon: Loc::INVALID,
            }],
            expansions: vec![ExpansionData {
                init: None,
                decl: DeclId::new(DeclId::MAX_INDEX),
                exprs: ListId::EMPTY,
                range_init: None,
                body: ds,
                prelude: ListId::EMPTY,
                expansions: ListId::EMPTY,
                count: ListId::EMPTY,
                count_form: ExpansionCount::None,
                colon: Loc::INVALID,
            }],
            asms: vec![AsmData {
                string: StringLitId::new(StringLitId::MAX_INDEX),
                string_loc: Loc::INVALID,
                operands: 0,
                num_outputs: 0,
                num_inputs: 0,
                clobbers: ListId::EMPTY,
                labels: ListId::EMPTY,
                rparen: Loc::INVALID,
                srclocs: ListId::EMPTY,
            }],
            asm_operands: Vec::new(),
            coros: vec![CoroutineBodyData {
                body: ds,
                promise: DeclId::new(DeclId::MAX_INDEX),
                promise_stmt: ds,
                init_suspend: de,
                final_suspend: de,
                on_exception: None,
                on_fallthrough: None,
                allocate: de,
                deallocate: de,
                return_value: de,
                result_decl: None,
                return_stmt: None,
                return_on_alloc_failure: None,
                param_moves: ListId::EMPTY,
            }],
            fp_overrides: vec![crate::fp::FpOverride::NONE],
            end_locs: Vec::new(),
        }
    }
}

fn push_side<T>(v: &mut Vec<T>, x: T) -> u32 {
    let i = v.len();
    assert!(i < u32::MAX as usize, "statement side-record space exhausted");
    v.push(x);
    i as u32
}

impl StmtArena {
    /// An arena holding only the dummies.
    pub fn new() -> Self {
        Self::default()
    }

    /// The number of statements.
    pub fn len(&self) -> usize {
        self.nodes.len() - 1
    }

    /// True if there are no statements.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The header of `s`.
    pub fn get(&self, s: StmtId) -> &StmtNode {
        &self.nodes[s.index() as usize]
    }

    /// Appends a record (the builder; the module image's loader).
    pub fn push(&mut self, n: StmtNode) -> StmtId {
        let id = StmtId::new(self.nodes.len() as u32);
        self.nodes.push(n);
        id
    }
    /// Marks function body `s` `strictfp` ([`crate::fp::FpOverride::strict_fn`]
    /// on its `CompoundStmt`, or a function-try-block's; WP-1744).
    pub fn mark_strict_fn(&mut self, s: StmtId) {
        let s = if self.get(s).kind == StmtKind::CXXTryStmt { self.try_block(s) } else { s };
        if self.get(s).kind != StmtKind::CompoundStmt {
            return;
        }
        let mut fp = self.compound_fp(s);
        fp.strict_fn = true;
        let aux = self.intern_fp(fp);
        self.nodes[s.index() as usize].aux = aux;
    }

    /// Whether function body `s` is `strictfp` ([`Self::mark_strict_fn`]).
    pub fn is_strict_fn(&self, s: StmtId) -> bool {
        self.fn_body_fp(s).is_some_and(|fp| fp.strict_fn)
    }

    /// The FP state of function body `s` (its compound statement, or a
    /// function-try-block's): the state at the definition.
    pub fn fn_body_fp(&self, s: StmtId) -> Option<crate::fp::FpOverride> {
        let s = if self.get(s).kind == StmtKind::CXXTryStmt { self.try_block(s) } else { s };
        (self.get(s).kind == StmtKind::CompoundStmt).then(|| self.compound_fp(s))
    }

    pub(crate) fn clear_return_nrvo(&mut self, s: StmtId) {
        assert_eq!(self.get(s).kind, StmtKind::ReturnStmt, "not a ReturnStmt");
        self.nodes[s.index() as usize].b = 0;
    }
    /// Appends a record (the builder; the module image's loader).
    pub fn push_if(&mut self, x: IfData) -> u32 {
        push_side(&mut self.ifs, x)
    }
    /// Appends a record (the builder; the module image's loader).
    pub fn push_switch(&mut self, x: SwitchData) -> u32 {
        push_side(&mut self.switches, x)
    }
    /// Appends a record (the builder; the module image's loader).
    pub fn push_case(&mut self, x: CaseData) -> u32 {
        push_side(&mut self.cases, x)
    }
    /// Appends a record (the builder; the module image's loader).
    pub fn push_loop(&mut self, x: LoopData) -> u32 {
        push_side(&mut self.loops, x)
    }
    /// Appends a record (the builder; the module image's loader).
    pub fn push_range_for(&mut self, x: RangeForData) -> u32 {
        push_side(&mut self.range_fors, x)
    }
    pub(crate) fn push_expansion(&mut self, x: ExpansionData) -> u32 {
        push_side(&mut self.expansions, x)
    }
    pub(crate) fn push_coro(&mut self, x: CoroutineBodyData) -> u32 {
        push_side(&mut self.coros, x)
    }
    /// The index of FP override `o` in the table (0 for none; equal
    /// overrides share an index): a `CompoundStmt`'s `aux` (the builder;
    /// the module image's loader).
    pub fn intern_fp(&mut self, o: crate::fp::FpOverride) -> u16 {
        if o.is_empty() {
            return 0;
        }
        if let Some(i) = self.fp_overrides.iter().position(|x| *x == o) {
            return i as u16;
        }
        // A source has a handful of distinct pragma states.
        assert!(self.fp_overrides.len() < u16::MAX as usize, "FP override space exhausted");
        self.fp_overrides.push(o);
        (self.fp_overrides.len() - 1) as u16
    }
    pub(crate) fn push_asm(&mut self, mut x: AsmData, ops: &[AsmOperand]) -> u32 {
        x.operands = self.asm_operands.len() as u32;
        assert!(
            self.asm_operands.len() + ops.len() < u32::MAX as usize,
            "asm operand space exhausted"
        );
        self.asm_operands.extend_from_slice(ops);
        push_side(&mut self.asms, x)
    }

    fn expect(&self, s: StmtId, kinds: &[StmtKind]) -> &StmtNode {
        // Invariant (WP-145): accessors are called on the kind they read;
        // a mismatch is a Sema/AST bug, never input (spec/ast.md).
        let n = self.get(s);
        assert!(kinds.contains(&n.kind), "expected one of {kinds:?}, found {:?}", n.kind);
        n
    }

    /// The side record of an `IfStmt`.
    pub fn if_data(&self, s: StmtId) -> &IfData {
        &self.ifs[self.expect(s, &[StmtKind::IfStmt]).a as usize]
    }

    /// The form of an `IfStmt`.
    pub fn if_kind(&self, s: StmtId) -> IfKind {
        match self.expect(s, &[StmtKind::IfStmt]).aux {
            1 => IfKind::Constexpr,
            2 => IfKind::Consteval,
            3 => IfKind::NotConsteval,
            _ => IfKind::Ordinary,
        }
    }

    /// The side record of a `SwitchStmt`.
    pub fn switch_data(&self, s: StmtId) -> &SwitchData {
        &self.switches[self.expect(s, &[StmtKind::SwitchStmt]).a as usize]
    }

    /// The side record of a `CaseStmt`.
    pub fn case_data(&self, s: StmtId) -> &CaseData {
        &self.cases[self.expect(s, &[StmtKind::CaseStmt]).a as usize]
    }

    /// The side record of a `WhileStmt`, `DoStmt` or `ForStmt`.
    pub fn loop_data(&self, s: StmtId) -> &LoopData {
        let n = self.expect(s, &[StmtKind::WhileStmt, StmtKind::DoStmt, StmtKind::ForStmt]);
        &self.loops[n.a as usize]
    }

    /// The side record of a `CXXForRangeStmt`.
    pub fn range_for_data(&self, s: StmtId) -> &RangeForData {
        &self.range_fors[self.expect(s, &[StmtKind::CXXForRangeStmt]).a as usize]
    }

    /// The side record of a `CXXExpansionStmt`.
    pub fn expansion_data(&self, s: StmtId) -> &ExpansionData {
        &self.expansions[self.expect(s, &[StmtKind::CXXExpansionStmt]).a as usize]
    }

    /// The form of a `CXXExpansionStmt`.
    pub fn expansion_form(&self, s: StmtId) -> ExpansionForm {
        ExpansionForm::from_aux(self.expect(s, &[StmtKind::CXXExpansionStmt]).aux)
    }

    /// Whether a `CXXExpansionStmt` was expanded (not a pattern).
    pub fn expansion_expanded(&self, s: StmtId) -> bool {
        self.expect(s, &[StmtKind::CXXExpansionStmt]).aux & ExpansionForm::EXPANDED != 0
    }

    /// The depth of a `CXXExpansionStmt`'s synthetic template level.
    pub fn expansion_depth(&self, s: StmtId) -> u16 {
        self.expect(s, &[StmtKind::CXXExpansionStmt]).b as u16
    }

    /// The side record of a `CoroutineBodyStmt`.
    pub fn coroutine_body(&self, s: StmtId) -> &CoroutineBodyData {
        &self.coros[self.expect(s, &[StmtKind::CoroutineBodyStmt]).a as usize]
    }

    /// The operand of a `CoreturnStmt` as written (`None` for
    /// `co_return;`).
    pub fn coreturn_operand(&self, s: StmtId) -> Option<ExprId> {
        ExprId::from_raw(self.expect(s, &[StmtKind::CoreturnStmt]).a)
    }

    /// The promise call of a `CoreturnStmt` (`__promise.return_value(e)`
    /// or `__promise.return_void()`); `None` in a template pattern or
    /// after an error.
    pub fn coreturn_promise_call(&self, s: StmtId) -> Option<ExprId> {
        ExprId::from_raw(self.expect(s, &[StmtKind::CoreturnStmt]).b)
    }

    /// Whether a `CoreturnStmt` is the implicit `co_return;` at the end
    /// of a coroutine body.
    pub fn coreturn_is_implicit(&self, s: StmtId) -> bool {
        self.expect(s, &[StmtKind::CoreturnStmt]).aux & 1 != 0
    }

    /// The kind of a `ContractAssertStmt` (P2900).
    pub fn contract_kind(&self, s: StmtId) -> ContractKind {
        ContractKind::from_aux(self.expect(s, &[StmtKind::ContractAssertStmt]).aux)
    }

    /// The predicate of a `ContractAssertStmt`, contextually converted to
    /// `bool` (a full-expression).
    pub fn contract_cond(&self, s: StmtId) -> ExprId {
        ExprId::new(self.expect(s, &[StmtKind::ContractAssertStmt]).a)
    }

    /// The `ContractResultName` of a postcondition that introduces one.
    pub fn contract_result_name(&self, s: StmtId) -> Option<DeclId> {
        DeclId::from_raw(self.expect(s, &[StmtKind::ContractAssertStmt]).b)
    }

    /// The evaluation-semantic slot of a `ContractAssertStmt` (0: the
    /// translation unit's default; spec/contracts.md §6).
    pub fn contract_semantic_slot(&self, s: StmtId) -> u16 {
        (self.expect(s, &[StmtKind::ContractAssertStmt]).aux >> ContractKind::SEMANTIC_SHIFT) & 3
    }

    /// The side record of a `GCCAsmStmt`.
    pub fn asm_data(&self, s: StmtId) -> &AsmData {
        &self.asms[self.expect(s, &[StmtKind::GCCAsmStmt]).a as usize]
    }

    /// The `aux` bits of a `GCCAsmStmt` (see [`asm_bits`]).
    pub fn asm_bits(&self, s: StmtId) -> u16 {
        self.expect(s, &[StmtKind::GCCAsmStmt]).aux
    }

    /// The operands of a `GCCAsmStmt`: outputs, then inputs.
    pub fn asm_operands(&self, s: StmtId) -> &[AsmOperand] {
        let d = self.asm_data(s);
        let lo = d.operands as usize;
        &self.asm_operands[lo..lo + (d.num_outputs + d.num_inputs) as usize]
    }

    /// The statements of a `CompoundStmt` (a `ListId` of `StmtId`s).
    pub fn compound_body(&self, s: StmtId) -> ListId {
        ListId::new(self.expect(s, &[StmtKind::CompoundStmt]).a)
    }

    /// The FP pragma override in effect in a `CompoundStmt`, relative to
    /// the command line (WP-806; [`crate::fp::FpOverride::NONE`] when no
    /// pragma applies).
    pub fn compound_fp(&self, s: StmtId) -> crate::fp::FpOverride {
        self.fp_overrides[self.expect(s, &[StmtKind::CompoundStmt]).aux as usize]
    }

    /// Whether some compound statement's FP pragma override, applied to
    /// `base` (the command line's options), makes folds depend on the
    /// dynamic floating-point environment ([`crate::fp::FpOptions::env_dependent`]).
    pub fn any_env_dependent_fp(&self, base: crate::fp::FpOptions) -> bool {
        self.fp_overrides.iter().any(|o| o.apply(base).env_dependent())
    }

    /// The `)` closing a `DoStmt`'s condition.
    pub fn do_rparen(&self, s: StmtId) -> Loc {
        Loc::from_raw(self.expect(s, &[StmtKind::DoStmt]).b)
    }

    /// The `}` of a `CompoundStmt`.
    pub fn rbrace(&self, s: StmtId) -> Loc {
        Loc::from_raw(self.expect(s, &[StmtKind::CompoundStmt]).b)
    }

    /// The declarations of a `DeclStmt` (a `ListId` of `DeclId`s).
    pub fn decl_stmt_decls(&self, s: StmtId) -> ListId {
        ListId::new(self.expect(s, &[StmtKind::DeclStmt]).a)
    }

    /// The expression of an `ExprStmt`.
    pub fn expr_stmt_expr(&self, s: StmtId) -> ExprId {
        ExprId::new(self.expect(s, &[StmtKind::ExprStmt]).a)
    }

    /// The labelled statement of a `DefaultStmt`.
    pub fn default_sub(&self, s: StmtId) -> StmtId {
        StmtId::new(self.expect(s, &[StmtKind::DefaultStmt]).a)
    }

    /// The `Label` declaration of a `LabelStmt` or `GotoStmt`.
    pub fn label_decl(&self, s: StmtId) -> DeclId {
        DeclId::new(self.expect(s, &[StmtKind::LabelStmt, StmtKind::GotoStmt]).a)
    }

    /// The target of a GNU `IndirectGotoStmt` (`goto *e;`), converted to
    /// `const void*`.
    pub fn indirect_goto_target(&self, s: StmtId) -> ExprId {
        ExprId::new(self.expect(s, &[StmtKind::IndirectGotoStmt]).a)
    }

    /// The location of the `*` of an `IndirectGotoStmt`.
    pub fn indirect_goto_star(&self, s: StmtId) -> Loc {
        Loc::from_raw(self.expect(s, &[StmtKind::IndirectGotoStmt]).b)
    }

    /// The labelled statement of a `LabelStmt`, or the statement an
    /// `AttributedStmt`'s attributes appertain to.
    pub fn sub_stmt(&self, s: StmtId) -> StmtId {
        StmtId::new(self.expect(s, &[StmtKind::LabelStmt, StmtKind::AttributedStmt]).b)
    }

    /// The attributes (`AttrId`s) of an `AttributedStmt`.
    pub fn stmt_attrs(&self, s: StmtId) -> ListId {
        ListId::new(self.expect(s, &[StmtKind::AttributedStmt]).a)
    }

    /// The operand of a `ReturnStmt`.
    pub fn return_value(&self, s: StmtId) -> Option<ExprId> {
        ExprId::from_raw(self.expect(s, &[StmtKind::ReturnStmt]).a)
    }

    /// The NRVO candidate of a `ReturnStmt`.
    pub fn return_nrvo(&self, s: StmtId) -> Option<DeclId> {
        DeclId::from_raw(self.expect(s, &[StmtKind::ReturnStmt]).b)
    }

    /// The try-block of a `CXXTryStmt` ([except.pre]/1).
    pub fn try_block(&self, s: StmtId) -> StmtId {
        StmtId::new(self.expect(s, &[StmtKind::CXXTryStmt]).a)
    }

    /// The handlers of a `CXXTryStmt` (a `ListId` of `CXXCatchStmt`s).
    pub fn try_handlers(&self, s: StmtId) -> ListId {
        ListId::new(self.expect(s, &[StmtKind::CXXTryStmt]).b)
    }

    /// The exception variable of a `CXXCatchStmt`; `None` for `catch (...)`.
    pub fn catch_var(&self, s: StmtId) -> Option<DeclId> {
        DeclId::from_raw(self.expect(s, &[StmtKind::CXXCatchStmt]).a)
    }

    /// The compound statement of a `CXXCatchStmt`.
    pub fn catch_block(&self, s: StmtId) -> StmtId {
        StmtId::new(self.expect(s, &[StmtKind::CXXCatchStmt]).b)
    }

    /// The recorded written end token of `s` (`;`, `}` for a `consteval` block,
    /// `:` for a trailing label at `}`), if any (spec/ast.md §26, WP-3702).
    pub fn end_loc(&self, s: StmtId) -> Option<Loc> {
        self.end_locs.binary_search_by_key(&s, |&(id, _)| id).ok().map(|i| self.end_locs[i].1)
    }

    /// Records the written end token `end` of statement `s` (spec/ast.md §26,
    /// WP-3702). Ignores invalid locations.
    pub fn set_end_loc(&mut self, s: StmtId, end: Loc) {
        if !end.is_valid() {
            return;
        }
        if self.end_locs.last().is_none_or(|&(id, _)| id < s) {
            self.end_locs.push((s, end));
            return;
        }
        match self.end_locs.binary_search_by_key(&s, |&(id, _)| id) {
            Ok(i) => self.end_locs[i].1 = end,
            Err(i) => self.end_locs.insert(i, (s, end)),
        }
    }

    pub(crate) fn live_bytes(&self) -> u64 {
        self.rows().iter().map(|r| r.live_bytes()).sum()
    }

    fn rows(&self) -> [VecDims; 11] {
        [
            VecDims::of("nodes", &self.nodes),
            VecDims::of("ifs", &self.ifs),
            VecDims::of("switches", &self.switches),
            VecDims::of("cases", &self.cases),
            VecDims::of("loops", &self.loops),
            VecDims::of("range_fors", &self.range_fors),
            VecDims::of("expansions", &self.expansions),
            VecDims::of("asms", &self.asms),
            VecDims::of("asm_operands", &self.asm_operands),
            VecDims::of("coros", &self.coros),
            VecDims::of("end_locs", &self.end_locs),
        ]
    }
}

impl HeapSize for StmtArena {
    fn heap_bytes(&self) -> MemReport {
        let mut r = MemReport::new();
        for row in self.rows() {
            r.push(row.row());
        }
        r
    }
}

impl StmtArena {
    /// The checks of a decoded arena (spec/ast.md "Snapshots"): every side
    /// array keeps its dummy, and every header's side index (and every asm
    /// statement's operand range) is inside its side array.
    pub(crate) fn check_restored(&self) -> Result<(), &'static str> {
        let StmtArena {
            nodes,
            ifs,
            switches,
            cases,
            loops,
            range_fors,
            expansions,
            asms,
            asm_operands,
            coros,
            fp_overrides,
            end_locs,
        } = self;
        let side = [ifs.len(), switches.len(), cases.len(), loops.len(), range_fors.len()];
        if nodes.is_empty()
            || nodes.len() > StmtId::MAX_INDEX as usize + 1
            || side.contains(&0)
            || expansions.is_empty()
            || asms.is_empty()
            || coros.is_empty()
            || fp_overrides.is_empty()
        {
            return Err("statement arena without its dummies");
        }
        let mut prev_end_id: Option<StmtId> = None;
        for &(id, _) in end_locs {
            let idx = id.index() as usize;
            if idx == 0 || idx >= nodes.len() || prev_end_id.is_some_and(|p| p >= id) {
                return Err("statement end_locs unsorted or out of range");
            }
            prev_end_id = Some(id);
        }
        if asms.iter().any(|d| {
            u64::from(d.operands) + u64::from(d.num_outputs) + u64::from(d.num_inputs)
                > asm_operands.len() as u64
        }) {
            return Err("asm operands out of range");
        }
        for n in &nodes[1..] {
            let (i, len) = match n.kind {
                StmtKind::IfStmt => (n.a, ifs.len()),
                StmtKind::SwitchStmt => (n.a, switches.len()),
                StmtKind::CaseStmt => (n.a, cases.len()),
                StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => (n.a, loops.len()),
                StmtKind::CXXForRangeStmt => (n.a, range_fors.len()),
                StmtKind::CXXExpansionStmt => (n.a, expansions.len()),
                StmtKind::CoroutineBodyStmt => (n.a, coros.len()),
                StmtKind::GCCAsmStmt => (n.a, asms.len()),
                StmtKind::CompoundStmt => (u32::from(n.aux), fp_overrides.len()),
                _ => continue,
            };
            if i as usize >= len {
                return Err("statement side index out of range");
            }
        }
        Ok(())
    }
}
