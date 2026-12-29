//! What runs at the start of the program for the variables of one unit
//! (spec/ast.md §25.7, WP-5687): the static-initialization facts as one
//! owned answer, with the order in which Kiln starts the variables that
//! need code.
//!
//! The facts are sema's ([`Ast::static_init_fact`]). The order is code
//! generation's, derived from the finished tree alone: the walk below
//! hands variables over in the order `kiln_codegen`'s `run_tu` does
//! (spec/codegen.md §2a, §7f). Code generation checks its own order
//! against it (spec/ast.md §25.6).

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{
    DeclFlags, DeclKind, FriendKind, TemplLinkKind, TlsKind, VarEvalState, VarStorage,
};
use kiln_ast::expr::{ExprKind, UnaryOp};
use kiln_ast::static_init::{StaticDestruction, StaticInit, StaticInitFact};
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::emission::Emit;
use crate::mangle;

/// The version of [`StaticInitFacts`]. It steps when a list, a field or a
/// variant is added, or when one changes its meaning.
pub const STATIC_INIT_FACTS_VERSION: u32 = 1;

/// How the variables of one unit are initialized and destroyed, and in
/// which order those that need code start (spec/ast.md §25.7). Each list
/// is complete for the unit.
///
/// The answer is owned and [`Send`]: it can leave the front end's thread
/// and outlive the unit.
///
/// Every [`DeclId`] in it existed before the call and is a variable, or a
/// redeclaration of one, that the tree already showed. The call may define
/// an implicit destructor; it creates no variable declaration.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticInitFacts {
    /// [`STATIC_INIT_FACTS_VERSION`] of the compiler that answered.
    pub version: u32,
    /// One row per variable of static or thread storage duration that has
    /// a definition, by ascending `decl`. `static` and `thread_local`
    /// locals of functions have rows too.
    pub variables: Vec<VariableStartup>,
    /// The variables that need code at start-up, in the order Kiln starts
    /// them. No variable whose initializer the unit's code runs at start-up
    /// is absent, and one that only may be emitted is marked in its own
    /// entry ([`StartEntry::emission`]). A local of a function is never
    /// here: it starts when control first passes its declaration.
    ///
    /// The limits of this list:
    ///
    /// 1. Where the standard leaves the order open, this is Kiln's choice,
    ///    not a property of the program.
    /// 2. The list is about ONE unit.
    /// 3. An [`StartPhase::Unordered`] entry is usually in a comdat, so in
    ///    a program of several units the linker may keep another unit's
    ///    copy, which then starts with that unit.
    /// 4. [`StartEmission::IfUsed`]: whether a variable that may be
    ///    discarded is emitted at all is decided in code generation, by
    ///    use. The entry carries that mark and never guesses: the variable
    ///    starts in this group, or not at all. With `template <class T>
    ///    struct A { static inline const int m = f(); int g() { return m; }
    ///    }; int v = A<int>().g();` the variable `A<int>::m` is emitted, and
    ///    its entry says `IfUsed`.
    ///
    /// And what follows from how code is generated:
    ///
    /// 5. The place of an [`StartEmission::IfUsed`] entry within its group
    ///    is unknown, and nothing follows from where it stands here. The
    ///    order is that of the entries marked [`StartEmission::Always`].
    /// 6. The initializers of an imported module run first and are not in
    ///    the list. Neither are functions with a `constructor` attribute.
    ///
    /// How to read it:
    ///
    /// - The list is only an order, no place: it names no use that caused
    ///   an instantiation, and a moved instantiation shows only if it
    ///   passes another entry.
    /// - `Unordered` is the standard's word: no order is promised between
    ///   those entries. The list says what is emitted for this one unit,
    ///   and in a program of several units the final order depends on the
    ///   other units too. Exact: the group also holds inline variables that
    ///   are no instantiations, which the standard calls partially ordered.
    ///   Of two of them, the one that is defined before the other in every
    ///   unit starts first ([basic.start.dynamic]/3). An instantiation is
    ///   unordered against everything.
    /// - A variable initialized by a constant is not in the start order at
    ///   all, only in `variables`, which is sorted by declaration. Exact:
    ///   this holds for one without a destructor to register. With one, the
    ///   row says [`Constant`](StaticInit::Constant) and
    ///   [`Registered`](StaticDestruction::Registered), and the variable
    ///   has an entry, because the registration is code at start-up.
    pub start_order: Vec<StartEntry>,
}

/// How one variable is initialized and destroyed.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VariableStartup {
    /// The declaration that holds the initializer, else the definition.
    pub decl: DeclId,
    /// How it is initialized.
    pub init: StaticInit,
    /// A mark beside [`Constant`](StaticInit::Constant), false with every
    /// other word: Kiln gives the variable its value before the program
    /// starts, but decided so at the end of the unit, where definitions
    /// count that its first point of instantiation did not see. **Another
    /// compiler may run code for it at start-up**, and a reader that asks
    /// what holds for every compiler takes the variable as undecided.
    ///
    /// After a parse without the option the call marks every *constant*
    /// that was decided at the end of the unit; with the option on only
    /// those whose initializer can reach something that came later. So the
    /// call's marks are a superset of the option's, and every other field
    /// is equal.
    pub late: bool,
    /// How it is destroyed; `None` when that was not decided.
    pub destruction: Option<StaticDestruction>,
}

/// One variable that needs code at start-up.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartEntry {
    /// The variable, as [`VariableStartup::decl`].
    pub decl: DeclId,
    /// The group it starts with.
    pub phase: StartPhase,
    /// Whether the unit's object code holds it.
    pub emission: StartEmission,
}

/// The group a variable starts with. Groups start in the order of the
/// list, not of these variants: priorities below 65535, then the
/// unordered ones, priority 65535, the ordered ones, and last those that
/// start with a thread. In an importable module unit, whose own
/// initializer holds every priority, the unordered ones come first.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartPhase {
    /// `__attribute__((init_priority(n)))`: by ascending `n`.
    Prioritized(u32),
    /// Partially ordered or unordered by the standard
    /// ([basic.start.dynamic]/1): an inline variable, a template's
    /// instantiation, a `selectany` one. Each has an entry of its own in
    /// `llvm.global_ctors`.
    Unordered,
    /// Ordered by the standard: in the unit's one start-up function, in
    /// order of definition.
    Ordered,
    /// `thread_local`: at the first use in each thread, not at the start
    /// of the program.
    PerThread,
}

impl StartPhase {
    /// The place of the group in the list, `module_unit` for a unit that
    /// has an initializer of its own
    /// ([`Emit::own_module_init_name`]).
    #[must_use]
    pub fn rank(self, module_unit: bool) -> (u8, u32) {
        match self {
            StartPhase::Prioritized(p) if !module_unit && p < DEFAULT_PRIORITY => (0, p),
            StartPhase::Unordered => (1, 0),
            StartPhase::Prioritized(p) => (2, p),
            StartPhase::Ordered => (3, 0),
            StartPhase::PerThread => (4, 0),
        }
    }

    /// Whether code generation places the discardable entries of the group
    /// where it meets their first use, not where they were handed over.
    fn follows_uses(self) -> bool {
        matches!(self, StartPhase::Prioritized(_) | StartPhase::PerThread)
    }
}

/// Whether the unit's object code holds an entry.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartEmission {
    /// In every compile of this unit.
    Always,
    /// Only if the unit's code uses the variable, which code generation
    /// decides: in this group, at an unknown place, or not at all.
    IfUsed,
    /// Not decided: the variable's row says
    /// [`StaticInit::NotEvaluated`], so whether it needs code at all is
    /// left to code generation.
    Undecided,
}

/// Why a unit has no [`StaticInitFacts`]. A refusal is never an empty
/// list, and an empty list never stands for a refusal.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupRefusal {
    /// A C unit: C has no dynamic initialization (C23 6.7.11p4).
    NotCxx,
    /// A prefix (a precompiled header): the unit that includes it is the
    /// one that can answer.
    Prefix,
    /// The unit was not read to its end.
    CutShort,
    /// The unit has errors (a warning made an error is one), or deciding
    /// the facts reported one (too little native stack).
    Errors,
    /// The state the initializers are evaluated with was not kept.
    StateGone,
    /// The unit continues a restored precompiled header, whose state is
    /// not kept.
    Restored,
}

impl std::fmt::Display for StartupRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            StartupRefusal::NotCxx => "the unit is C, which has no dynamic initialization",
            StartupRefusal::Prefix => "the unit is a prefix, which another unit completes",
            StartupRefusal::CutShort => "the unit was not read to its end",
            StartupRefusal::Errors => "the unit has errors",
            StartupRefusal::StateGone => "the unit's semantic state was not kept",
            StartupRefusal::Restored => "the unit continues a restored precompiled header",
        })
    }
}

impl std::error::Error for StartupRefusal {}

/// Which variables with static or thread storage duration register
/// their destructors (`-fc++-static-destructors=`; clang
/// `LangOptions::RegisterStaticDestructorsKind`, `VarDecl::isNoDestroy`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StaticDestructors {
    /// All of them (the default).
    #[default]
    All,
    /// Only `thread_local` ones (`=thread-local`, clang 22).
    ThreadLocal,
    /// None of them (`-fno-c++-static-destructors`, `=none`), except
    /// `[[clang::always_destroy]]` ones.
    None,
}

/// The answer for the unit `em` looks at, whose facts sema has recorded.
#[must_use]
pub fn static_init_facts(em: Emit<'_>, dtors: StaticDestructors) -> StaticInitFacts {
    let variables = rows(em.ast());
    let start_order = starts(em, dtors, &variables).into_iter().map(|s| s.entry).collect();
    StaticInitFacts { version: STATIC_INIT_FACTS_VERSION, variables, start_order }
}

/// [`StaticInitFacts::variables`].
fn rows(ast: &Ast) -> Vec<VariableStartup> {
    let ids = ast.decls.ids();
    ids.filter_map(|decl| {
        let StaticInitFact { init, late, destruction, .. } = ast.static_init_fact_on(decl)?;
        Some(VariableStartup { decl, init, late, destruction })
    })
    .collect()
}

/// One variable that needs code: its place in the list is decided by its
/// group.
struct Start {
    entry: StartEntry,
    /// Discardable: code generation emits it at its first use, if at all.
    late: bool,
    /// Never handed over: only its first use makes code generation look at
    /// it, so it has no place in its group.
    first_use: bool,
}

impl Start {
    /// Whether its place among the others of its group is the list's.
    fn is_placed(&self) -> bool {
        let StartEntry { phase, emission, .. } = self.entry;
        let unknown = phase.follows_uses() && emission != StartEmission::Always;
        !(self.first_use || unknown)
    }
}

/// [`StaticInitFacts::start_order`] from the rows of the unit: what the
/// walk hands over, then every other variable that needs code.
fn starts(em: Emit<'_>, dtors: StaticDestructors, variables: &[VariableStartup]) -> Vec<Start> {
    let ast = em.ast();
    let rows: FxHashMap<DeclId, VariableStartup> = variables
        .iter()
        .filter(|v| {
            (v.init == StaticInit::Dynamic
                || matches!(v.init, StaticInit::NotEvaluated(_))
                || registers_destructor(em, dtors, **v))
                && !ast.is_function_local(v.decl)
                && !ast.is_immediate_var(v.decl)
        })
        .map(|&v| (ast.first(v.decl), v))
        .collect();
    if rows.is_empty() {
        return Vec::new();
    }
    let handed_over_vars = ast.handed_over_vars();
    let row = |d: DeclId| rows.get(&ast.first(d));
    let runs_init = |d: DeclId| row(d).is_some_and(|v| v.init == StaticInit::Dynamic);
    let runs_dtor = |d: DeclId| row(d).is_some_and(|&v| registers_destructor(em, dtors, v));
    let headers = ast.modules.main_header_units();
    let mut starts = Vec::with_capacity(rows.len());
    let emission = |row: &VariableStartup, late| {
        if matches!(row.init, StaticInit::NotEvaluated(_)) {
            StartEmission::Undecided
        } else if late {
            StartEmission::IfUsed
        } else {
            StartEmission::Always
        }
    };
    let mut met = FxHashSet::default();
    for d in Walk::run(em) {
        let Some(row) = row(d) else { continue };
        met.insert(ast.first(d));
        let discardable = em.discardable_var(d);
        let eager = !discardable || em.var_must_emit(d, &handed_over_vars, &runs_init, &runs_dtor);
        let late = if em.owned_by_imported_unit(d) {
            // Defined by the imported unit's object file.
            if !discardable {
                continue;
            }
            !eager || mangle::is_internal_symbol(ast, d) && !ast.modules.is_merged_into_main(d)
        } else {
            !eager || em.transitive_header_internal_var(d, &headers)
        };
        let emission = emission(row, late);
        let entry = StartEntry { decl: row.decl, phase: em.start_phase(d), emission };
        starts.push(Start { entry, late, first_use: false });
    }
    // A definition instantiated inside another instantiation is handed over
    // nowhere: code generation meets it at its first use
    // (`Cg::instantiated_var_def`), which only it knows.
    for v in variables {
        let first = ast.first(v.decl);
        if rows.contains_key(&first) && !met.contains(&first) && em.starts_here(v.decl) {
            let emission = emission(v, true);
            let entry = StartEntry { decl: v.decl, phase: em.start_phase(v.decl), emission };
            starts.push(Start { entry, late: true, first_use: true });
        }
    }
    // Stable: within a group the hand-over order stays.
    let module_unit = em.own_module_init_name().is_some();
    starts.sort_by_key(|s| {
        let phase = s.entry.phase;
        (phase.rank(module_unit), s.first_use || s.late && phase.follows_uses())
    });
    starts
}

/// What of a variable can run code at the start of the program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartCode {
    /// Its initializer.
    pub init: bool,
    /// The registration of its destructor.
    pub dtor: bool,
}

/// What of variable `d` can run code at the start of the program, from the
/// finished tree alone and without sema's facts ([`static_init_facts`]).
///
/// It errs on the side of code: an initializer that nothing evaluated
/// counts unless it is a literal or a trivial default construction, and a
/// non-trivial destructor counts although the destruction may be constant.
#[must_use]
pub fn runs_code_at_start(em: Emit<'_>, d: DeclId, dtors: StaticDestructors) -> StartCode {
    let ast = em.ast();
    let mut code = StartCode::default();
    for r in ast.redecls_of(d) {
        let Some(v) = ast.decls.var(r) else { continue };
        let Some(init) = v.init else { continue };
        code.init |= match v.eval.state() {
            VarEvalState::Value(_) => false,
            VarEvalState::NotConstant => true,
            VarEvalState::NotEvaluated | VarEvalState::Evaluating => {
                !ast.is_trivial_default_construction(init) && !is_literal(ast, init)
            }
        };
    }
    code.dtor = ast
        .decls
        .get(d)
        .ty()
        .is_some_and(|t| !ast.types.is_reference(t) && ast.needs_destruction(t))
        && !em.is_no_destroy(d, dtors);
    code
}

/// Whether `e` is a number, character or null pointer literal, through
/// signs, parentheses and conversions between arithmetic types.
fn is_literal(ast: &Ast, mut e: ExprId) -> bool {
    let exprs = &ast.exprs;
    loop {
        match exprs.get(e).kind() {
            ExprKind::IntegerLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr => return true,
            ExprKind::ParenExpr | ExprKind::ConstantExpr => {
                match exprs.first_child(e, &ast.lists) {
                    Some(inner) => e = inner,
                    None => return false,
                }
            }
            ExprKind::ImplicitCastExpr
                if ast.types.is_arithmetic(exprs.get(e).ty())
                    || ast.types.is_pointer(exprs.get(e).ty()) =>
            {
                e = exprs.operand(e);
            }
            ExprKind::UnaryOperator
                if matches!(exprs.unary_op(e), UnaryOp::Plus | UnaryOp::Minus) =>
            {
                e = exprs.operand(e);
            }
            _ => return false,
        }
    }
}

/// The namespace-scope variables and static data members that can need code
/// at the start of the program ([`runs_code_at_start`]), in the order Kiln
/// starts them, each with its group. The order is that of
/// [`StaticInitFacts::start_order`]; a variable that is only defined where
/// it is first used is in neither place and comes last, by definition.
#[must_use]
pub fn start_sequence(em: Emit<'_>, dtors: StaticDestructors) -> Vec<(DeclId, StartPhase)> {
    let ast = em.ast();
    let runs = |d: DeclId| {
        let StartCode { init, dtor } = runs_code_at_start(em, d, dtors);
        (init || dtor) && !ast.is_function_local(d) && !ast.is_immediate_var(d)
    };
    let mut order: Vec<DeclId> = Walk::run(em).into_iter().filter(|&d| runs(d)).collect();
    let met: FxHashSet<DeclId> = order.iter().map(|&d| ast.first(d)).collect();
    order.extend(ast.decls.ids().filter(|&d| {
        is_var(ast.decls.get(d).kind())
            && !met.contains(&ast.first(d))
            && !ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
            && !crate::odr::is_templated(ast, d)
            && ast.is_var_definition(d)
            && em.starts_here(d)
            && runs(d)
    }));
    let module_unit = em.own_module_init_name().is_some();
    let mut order: Vec<_> = order.into_iter().map(|d| (d, em.start_phase(d))).collect();
    order.sort_by_key(|&(_, phase)| phase.rank(module_unit));
    order
}

/// The priority of GNU attribute `k` (`CONSTRUCTOR` / `DESTRUCTOR`) on
/// function `d`: `d`'s own first, then another declaration's (clang
/// `getAttr` on the merged declaration).
#[must_use]
pub fn ctor_dtor_priority(ast: &Ast, d: DeclId, k: AttrKind) -> Option<u32> {
    let of = |r: DeclId| {
        ast.lists
            .iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r))
            .map(|a| ast.attrs.get(a))
            .find(|a| a.kind == k && a.flags & AttrNode::PRIORITY_DEPENDENT == 0)
            .map(|a| a.a)
    };
    of(d).or_else(|| ast.redecls_of(d).find_map(of))
}

/// A function that runs at the start or the end of the program by its GNU
/// `constructor` or `destructor` attribute ([`ctor_dtor_functions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtorDtorFunction {
    /// The definition.
    pub decl: DeclId,
    /// The priority in `llvm.global_ctors`.
    pub constructor: Option<u32>,
    /// The priority in `llvm.global_dtors`.
    pub destructor: Option<u32>,
    /// Whether the definition was made by an instantiation. Code generation
    /// emits it where it is first used, so its place among the others is
    /// not the one it has here.
    pub instantiated: bool,
}

/// The functions with a body here that a GNU `constructor` or `destructor`
/// attribute lists, in order of their definitions. Code generation lists
/// the written ones in this order, after the unordered variables and before
/// the unit's start-up function.
#[must_use]
pub fn ctor_dtor_functions(em: Emit<'_>) -> Vec<CtorDtorFunction> {
    let ast = em.ast();
    let priority = |d: DeclId, k: AttrKind| ctor_dtor_priority(ast, d, k);
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.function(d).is_some_and(|f| f.body.is_some())
                && !ast.decls.get(d).has(DeclFlags::INVALID)
                && !ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
                && !crate::odr::is_templated(ast, d)
                && !em.owned_by_imported_unit(d)
        })
        .map(|d| CtorDtorFunction {
            decl: d,
            constructor: priority(d, AttrKind::CONSTRUCTOR),
            destructor: priority(d, AttrKind::DESTRUCTOR),
            instantiated: crate::odr_verify::made_by_instantiation(ast, d),
        })
        .filter(|f| f.constructor.is_some() || f.destructor.is_some())
        .collect()
}

/// The priority of an `llvm.global_ctors` entry without one.
const DEFAULT_PRIORITY: u32 = 65535;

/// Whether the variable of row `v` registers a destructor of its own.
fn registers_destructor(em: Emit<'_>, dtors: StaticDestructors, v: VariableStartup) -> bool {
    let ast = em.ast();
    v.destruction == Some(StaticDestruction::Registered)
        && !ast.decls.get(v.decl).ty().is_some_and(|t| ast.types.is_reference(t))
        && !em.is_no_destroy(v.decl, dtors)
}

/// A difference between [`StaticInitFacts::start_order`] and what code
/// generation emitted ([`check_start_order`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartOrderFault {
    /// The variable.
    pub decl: DeclId,
    /// What is wrong with it.
    pub what: &'static str,
}

impl std::fmt::Display for StartOrderFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "variable {:?} {}", self.decl, self.what)
    }
}

/// A variable code generation gave an initialization function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Started {
    /// The variable.
    pub decl: DeclId,
    /// The group its function starts with.
    pub phase: StartPhase,
    /// Whether its definition was handed over at a place in the unit, and
    /// not only found at a use.
    pub handed_over: bool,
}

/// Checks [`StaticInitFacts::start_order`] of the unit `em` looks at
/// against the variables code generation gave an initialization function,
/// `emitted`, in the order they start with their groups (spec/ast.md
/// §25.6). An entry whose place depends on uses is compared by presence and
/// group.
///
/// # Errors
/// The first variable that is in one and not in the other (one that only
/// may be emitted can be missing), in another group, or in another place.
pub fn check_start_order(
    em: Emit<'_>,
    dtors: StaticDestructors,
    emitted: &[Started],
) -> Result<(), StartOrderFault> {
    let ast = em.ast();
    let derived = starts(em, dtors, &rows(ast));
    let fault = |decl, what| Err(StartOrderFault { decl, what });
    let by_first: FxHashMap<DeclId, &Start> =
        derived.iter().map(|s| (ast.first(s.entry.decl), s)).collect();
    let mut out: FxHashSet<DeclId> = FxHashSet::default();
    let mut order = Vec::with_capacity(emitted.len());
    for e in emitted {
        let Some(s) = by_first.get(&ast.first(e.decl)) else {
            return fault(e.decl, "is emitted and not in the list");
        };
        if s.entry.phase != e.phase {
            return fault(e.decl, "is emitted in another group than the list's");
        }
        if s.first_use == e.handed_over {
            return fault(e.decl, "is handed over, or not, against the list");
        }
        out.insert(ast.first(e.decl));
        if s.is_placed() {
            order.push(s.entry.decl);
        }
    }
    let mut order = order.into_iter();
    for s in &derived {
        let decl = s.entry.decl;
        if !out.contains(&ast.first(decl)) {
            if s.entry.emission == StartEmission::Always {
                return fault(decl, "is in the list and not emitted");
            }
        } else if s.is_placed() && order.next() != Some(decl) {
            return fault(decl, "is emitted in another place than the list's");
        }
    }
    Ok(())
}

/// The walk over the finished tree that hands the unit's variables over in
/// the order `kiln_codegen`'s `run_tu` does, functions left out. Each
/// method names the method there that it follows.
struct Walk<'a> {
    ast: &'a Ast,
    em: Emit<'a>,
    /// Handed over where they were instantiated, not where they are listed
    /// (`Cg::held`).
    held: FxHashSet<DeclId>,
    /// `Cg::ref_vars`.
    ref_vars: FxHashMap<(DeclId, bool), Vec<DeclId>>,
    /// `Cg::explicit_insts_done`.
    explicit_done: FxHashSet<DeclId>,
    /// `Cg::keyed_explicit_members`.
    keyed: FxHashSet<DeclId>,
    /// `Cg::parse_time_handed`, classes only.
    parse_time: FxHashSet<DeclId>,
    seen: FxHashSet<DeclId>,
    out: Vec<DeclId>,
}

fn is_block(k: DeclKind) -> bool {
    matches!(k, DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export)
}

fn is_class(k: DeclKind) -> bool {
    matches!(k, DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization)
}

fn is_var(k: DeclKind) -> bool {
    matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization)
}

impl<'a> Walk<'a> {
    /// `run_tu`: each variable's definition, once, in hand-over order.
    fn run(em: Emit<'a>) -> Vec<DeclId> {
        let ast = em.ast();
        let t = &ast.templates;
        let mut ref_vars: FxHashMap<(DeclId, bool), Vec<DeclId>> = FxHashMap::default();
        for &(anchor, after, v) in t.ref_var_insts() {
            ref_vars.entry((anchor, after)).or_default().push(ast.first(v));
        }
        let refs = t.ref_var_insts().iter().map(|&(_, _, v)| v);
        let mut w = Walk {
            ast,
            em,
            held: t.end_of_tu_defs().iter().copied().chain(refs).map(|d| ast.first(d)).collect(),
            ref_vars,
            explicit_done: FxHashSet::default(),
            keyed: t.explicit_member_insts_all().map(|m| ast.first(m)).collect(),
            parse_time: FxHashSet::default(),
            seen: FxHashSet::default(),
            out: Vec::new(),
        };
        w.members(ast.tu);
        for &(_, _, v) in t.ref_var_insts() {
            w.instantiated(ast.first(v));
        }
        for &m in t.late_explicit_insts() {
            w.var(m);
        }
        for &d in t.end_of_tu_defs() {
            w.instantiated(ast.first(d));
        }
        w.out
    }

    /// `emit_global_var`, `emit_global_var_def`.
    fn var(&mut self, d: DeclId) {
        let ast = self.ast;
        let Some(v) = ast.decls.var(d) else { return };
        if ast.decls.get(d).misc().expl_inst_directive() || ast.weakref_target(d).is_some() {
            return;
        }
        let declares = (v.spec.storage() == VarStorage::Extern
            || ast.decls.is_single_line_linkage(d))
            && !ast.has_own_selectany(d);
        if declares && v.init.is_none()
            || ast.is_member_spec_declaration(d)
            || matches!(v.templ.get(), Some((TemplLinkKind::Pattern, _)))
        {
            return;
        }
        let first = ast.first(d);
        if self.held.contains(&first)
            || self.em.elsewhere_reason(first).is_some()
            || self.em.explicit_def_imported(first) == Some(true)
        {
            return;
        }
        if self.seen.insert(first) {
            self.out.push(d);
        }
    }

    /// `emit_instantiated_var`.
    fn instantiated(&mut self, first: DeclId) {
        let ast = self.ast;
        if !self.held.remove(&first) || ast.decls.var(first).is_none() {
            return;
        }
        let usable = |r: &DeclId| {
            let n = ast.decls.get(*r);
            !n.has(DeclFlags::INVALID)
                && !n.has(DeclFlags::DEPENDENT_CTX)
                && ast
                    .decls
                    .var(*r)
                    .is_some_and(|v| !matches!(v.templ.get(), Some((TemplLinkKind::Pattern, _))))
        };
        let def = ast
            .redecls_of(first)
            .find(|r| usable(r) && ast.is_var_definition(*r))
            .or_else(|| ast.redecls_of(first).find(|r| *r != first && usable(r)))
            .unwrap_or(first);
        self.var(def);
    }

    /// `emit_ref_vars`.
    fn refs(&mut self, anchor: DeclId, after: bool) {
        if self.ref_vars.is_empty() {
            return;
        }
        for v in self.ref_vars.remove(&(anchor, after)).unwrap_or_default() {
            self.instantiated(v);
        }
    }

    /// `emit_explicit_member_insts`.
    fn explicit(&mut self, after: DeclId) {
        let ast = self.ast;
        let insts = ast.templates.explicit_member_insts_after(after);
        if insts.is_empty() || !self.explicit_done.insert(after) {
            return;
        }
        for &m in insts {
            if ast.templates.is_late_explicit_inst(ast.first(m)) {
                continue;
            }
            if is_var(ast.decls.get(m).kind()) {
                if ast.spec_info(ast.first(m)).is_some() {
                    self.var(ast.definition(m).unwrap_or(m));
                } else if let Some(def) = ast.redecls_of(m).find(|&r| ast.is_var_definition(r)) {
                    self.var(def);
                }
                continue;
            }
            if let Some(def) = ast.definition(m)
                && is_class(ast.decls.get(def).kind())
            {
                self.class(def, true);
            }
        }
    }

    /// `emit_class_members`; `rooted`: reached from a keyed explicit
    /// instantiation.
    fn class(&mut self, d: DeclId, rooted: bool) {
        let ast = self.ast;
        if ast.decls.get(d).has(DeclFlags::INVALID) {
            return;
        }
        let explicit = self.em.class_explicit_inst_kind(ast.first(d))
            == Some(SpecKind::ExplicitInstantiationDefinition);
        for m in ast.decls.members(d) {
            let n = ast.decls.get(m);
            if !(is_var(n.kind()) || is_class(n.kind()))
                || n.has(DeclFlags::INVALID)
                || n.has(DeclFlags::DEPENDENT_CTX)
            {
                continue;
            }
            let explicit_member =
                explicit || rooted && self.em.is_explicit_inst_definition(ast.first(m));
            if explicit_member
                && (self.em.is_member_explicit_spec(m)
                    || n.misc().friend() != FriendKind::None
                    || self.keyed.contains(&ast.first(m)))
            {
                continue;
            }
            if is_class(n.kind()) {
                self.class(m, rooted);
            } else if ast.is_var_definition(m) {
                self.var(m);
            } else if explicit_member
                && let Some(def) =
                    ast.redecls_of(m).find(|&r| r != ast.first(m) && ast.is_var_definition(r))
            {
                self.var(def);
            }
        }
    }

    /// `listed_explicit_class`.
    fn listed_explicit_class(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let n = ast.decls.get(d);
        is_class(n.kind())
            && !n.has(DeclFlags::INVALID)
            && !n.has(DeclFlags::DEPENDENT_CTX)
            && !ast.templates.is_moved_class_inst(ast.first(d))
            && ast
                .spec_info(ast.first(d))
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitInstantiationDefinition)
    }

    /// `explicit_inst_member_def`.
    fn explicit_inst_member_def(&self, d: DeclId) -> bool {
        let ast = self.ast;
        if self.keyed.contains(&ast.first(d)) {
            return true;
        }
        let Some(sem) = ast.decls.get(d).ctx() else { return false };
        is_class(ast.decls.get(sem).kind())
            && ast.decls.lexical_ctx(d) != Some(sem)
            && ast.instantiated_from(ast.first(d)).is_some()
            && !self.em.is_member_explicit_spec(d)
            && self.em.class_explicit_inst_kind(ast.first(sem))
                == Some(SpecKind::ExplicitInstantiationDefinition)
    }

    /// `emit_parse_time_defs`.
    fn parse_time_defs(&mut self, ctx: DeclId, depth: usize) {
        let ast = self.ast;
        if depth > 256 {
            return;
        }
        self.refs(ctx, true);
        for d in ast.decls.members(ctx) {
            self.refs(d, false);
            let n = ast.decls.get(d);
            if is_block(n.kind()) && !n.has(DeclFlags::INVALID) {
                self.parse_time_defs(d, depth + 1);
            } else if !self.parse_time.contains(&d) && self.listed_explicit_class(d) {
                self.parse_time.insert(d);
                self.class(d, false);
            }
            self.explicit(d);
            self.refs(d, true);
        }
    }

    /// `emit_members`.
    fn members(&mut self, ctx: DeclId) {
        let ast = self.ast;
        if ctx == ast.tu {
            self.explicit(ctx);
        }
        self.refs(ctx, true);
        for d in ast.decls.members(ctx) {
            self.refs(d, false);
            if !ast.templates.is_late_explicit_inst(ast.first(d)) {
                self.member(d);
            }
            self.explicit(d);
            self.refs(d, true);
        }
    }

    /// `emit_member`.
    fn member(&mut self, d: DeclId) {
        let ast = self.ast;
        let n = ast.decls.get(d);
        let k = n.kind();
        if !(is_block(k) || is_class(k) || is_var(k))
            || n.has(DeclFlags::INVALID)
            || n.has(DeclFlags::DEPENDENT_CTX)
            || self.em.is_templated(d)
        {
            return;
        }
        if is_block(k) {
            if n.ctx() == Some(ast.tu) || ast.decls.lexical_ctx(d) == Some(ast.tu) {
                self.parse_time_defs(d, 0);
            }
            self.members(d);
        } else if is_class(k) {
            if !ast.templates.is_moved_class_inst(ast.first(d)) && !self.parse_time.contains(&d) {
                self.class(d, false);
            }
        } else if !self.explicit_inst_member_def(d) {
            self.var(d);
        }
    }
}

impl Emit<'_> {
    /// Whether this unit's object code can hold the definition `d` of a
    /// variable. Not one under an explicit instantiation declaration, one
    /// whose definition belongs to an imported module unit's object file,
    /// and a weak reference, which names another symbol.
    fn starts_here(&self, d: DeclId) -> bool {
        let ast = self.ast();
        let first = ast.first(d);
        self.elsewhere_reason(first).is_none()
            && (self.discardable_var(d) || !self.owned_by_imported_unit(d))
            && ast.weakref_target(d).is_none()
    }

    /// The group variable `d` (a definition) starts with, when it needs
    /// code at start-up (clang `EmitCXXGlobalVarDeclInitFunc`).
    #[must_use]
    pub fn start_phase(&self, d: DeclId) -> StartPhase {
        let ast = self.ast();
        if ast.decls.var(d).is_some_and(|v| v.spec.tls() != TlsKind::None) {
            return StartPhase::PerThread;
        }
        // [basic.start.dynamic]/1 orders initialization within this
        // translation unit only; across units, `init_priority` orders it
        // through its own `llvm.global_ctors` priority.
        if let Some(p) = self.init_priority(d) {
            return StartPhase::Prioritized(p);
        }
        let internal = mangle::is_internal_symbol(ast, d);
        // clang: a `selectany` variable's initializer is unordered too, in
        // the variable's comdat.
        let unordered = self.var_instantiation_linkage(ast.first(d)).is_some()
            || !internal && (self.var_is_inline(d) || ast.is_selectany(d));
        if unordered { StartPhase::Unordered } else { StartPhase::Ordered }
    }

    /// clang `DeclMustBeEmitted` for a discardable variable: it is `used`,
    /// its destructor is registered (`runs_dtor`), its initializer runs
    /// (`runs_init`) and may have side effects, or it is a decomposition
    /// one of whose tuple-like holding variables must be emitted
    /// ([dcl.struct.bind]/4: an internal `constexpr auto [x, y] = v;` whose
    /// `get` returns by value is emitted for its external `x`, `y`, which
    /// do not refer to it).
    pub fn var_must_emit(
        &self,
        d: DeclId,
        handed_over_vars: &FxHashSet<DeclId>,
        runs_init: &dyn Fn(DeclId) -> bool,
        runs_dtor: &dyn Fn(DeclId) -> bool,
    ) -> bool {
        let ast = self.ast();
        if ast.is_uninstantiated_var_spec(d, handed_over_vars) {
            return false;
        }
        // An instantiation has its pattern's attributes.
        if ast.emission_attr(d, AttrKind::USED).is_some() {
            return true;
        }
        if ast.decls.get(d).ty().is_none() {
            return false;
        }
        if runs_dtor(d) {
            return true;
        }
        if let Some(init) = ast.decls.var(d).and_then(|v| v.init)
            && runs_init(d)
            && self.may_have_side_effects(init)
        {
            return true;
        }
        ast.decls.decomp_bindings(d).is_some_and(|l| {
            ast.lists.iter::<DeclId>(l).filter_map(|b| ast.decls.binding_var(b)).any(|h| {
                !self.discardable_var(h)
                    || self.var_must_emit(h, handed_over_vars, runs_init, runs_dtor)
            })
        })
    }

    /// clang `VarDecl::isNoDestroy`: variable `d` has static or thread
    /// storage duration and its destructor is never registered
    /// (`[[clang::no_destroy]]`, or `-fc++-static-destructors=` excludes
    /// it and it is not `[[clang::always_destroy]]`; WP-805).
    #[must_use]
    pub fn is_no_destroy(&self, d: DeclId, dtors: StaticDestructors) -> bool {
        let ast = self.ast();
        let Some(v) = ast.decls.var(d) else { return false };
        if ast.is_function_local(d)
            && !ast.is_static_local(d)
            && v.spec.storage() != VarStorage::Extern
        {
            return false;
        }
        if self.has_fn_attr(d, AttrKind::NO_DESTROY) {
            return true;
        }
        if self.has_fn_attr(d, AttrKind::ALWAYS_DESTROY) {
            return false;
        }
        match dtors {
            StaticDestructors::All => false,
            StaticDestructors::None => true,
            StaticDestructors::ThreadLocal => v.spec.tls() == TlsKind::None,
        }
    }

    /// Whether `d` is an internal-linkage variable of a header unit that
    /// this compilation reached only through an imported named-module unit
    /// (not directly imported by unit 0 or by another header unit unit 0
    /// imports, and not merged into unit 0's own text). `main_header_units`
    /// is [`kiln_ast::modules::ModuleTable::main_header_units`].
    #[must_use]
    pub fn transitive_header_internal_var(&self, d: DeclId, main_header_units: &[bool]) -> bool {
        let ast = self.ast();
        let mt = &ast.modules;
        if !mt.active || !mangle::is_internal_symbol(ast, d) || mt.is_merged_into_main(d) {
            return false;
        }
        let unit = usize::from(mt.owner(d).unit);
        unit != 0
            && mt.units.get(unit).is_some_and(|u| u.kind == kiln_ast::modules::UnitKind::Header)
            && !main_header_units.get(unit).copied().unwrap_or(false)
    }

    /// Whether member `m` of a class template specialization is an
    /// explicit specialization (`template<> void X<int>::f() {}`) or a
    /// user-written out-of-class definition of a member of an instantiated
    /// class-scope explicit specialization ([temp.expl.spec]/5).
    #[must_use]
    pub fn is_member_explicit_spec(&self, m: DeclId) -> bool {
        let ast = self.ast();
        let first = ast.first(m);
        ast.member_spec_info(first).is_some_and(|(_, x)| x.kind == SpecKind::ExplicitSpecialization)
            || ast.has_written_out_of_class_member_def(first)
    }

    /// The `init_priority` of variable `d` (clang
    /// `getAttr<InitPriorityAttr>`):
    /// - Non-template variables and explicit specializations inherit from the
    ///   latest preceding redeclaration up to `d` (`self_and_prev`).
    /// - Non-member variable template instantiations take the attribute solely
    ///   from the pattern's first declaration (`first(pat)`), matching clang's
    ///   `BuildVariableInstantiation` + `InstantiateAttrs`.
    /// - Member variable template instantiations and instantiated static data
    ///   members of class templates walk the pattern redeclaration chain
    ///   latest-first before any copied in-class attribute on the
    ///   instantiation, matching clang's out-of-line definition instantiation
    ///   and `mergeDeclAttributes`.
    #[must_use]
    pub fn init_priority(&self, d: DeclId) -> Option<u32> {
        let ast = self.ast();
        let of = |r: DeclId| {
            ast.lists
                .iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r))
                .map(|a| ast.attrs.get(a))
                .find(|a| a.kind == AttrKind::INIT_PRIORITY)
                .map(|a| a.a)
        };
        let first = ast.first(d);

        // Variable template specializations (including partial specializations
        // and member variable templates).
        if let Some((_, info)) = ast.spec_info(first) {
            if info.kind == SpecKind::ExplicitSpecialization {
                if let Some(pat) = ast.class_scope_specialization_pattern(first)
                    && let Some(p) = ast.redecls_of(pat).find_map(of)
                {
                    return Some(p);
                }
                return ast.self_and_prev(d).find_map(of);
            }
            if let Some(pat) = ast.instantiated_from(first).filter(|&p| p != first) {
                if ast.is_in_class_static(ast.first(pat)) {
                    return ast.redecls_of(pat).find_map(of);
                }
                return of(ast.first(pat));
            }
            return ast.self_and_prev(d).find_map(of);
        }

        // Static data members of class templates.
        if let Some((_, info)) = ast.member_spec_info(first) {
            if info.kind == SpecKind::ExplicitSpecialization
                || ast.has_written_out_of_class_member_def(first)
            {
                return ast.self_and_prev(d).find_map(of);
            }
            let mut cur = d;
            for _ in 0..64 {
                let Some(pat) =
                    ast.instantiated_from(cur).or_else(|| ast.instantiated_from(ast.first(cur)))
                else {
                    break;
                };
                if pat == cur {
                    break;
                }
                if let Some(p) = ast.redecls_of(pat).find_map(of) {
                    return Some(p);
                }
                cur = pat;
            }
            return ast.self_and_prev(d).find_map(of);
        }

        ast.self_and_prev(d).find_map(of)
    }
}

#[cfg(test)]
mod tests {
    use super::STATIC_INIT_FACTS_VERSION;

    /// What each version of the answer looks like, version 1 first. A line
    /// that has been released is never edited: a new list, field or variant
    /// steps [`STATIC_INIT_FACTS_VERSION`] and adds a line.
    const SHAPES: &[&str] = &[
        "pubstructStaticInitFacts{pubversion:u32,pubvariables:Vec<VariableStartup>,pubstart_order:Vec<StartEntry>,}\
        pubstructVariableStartup{pubdecl:DeclId,pubinit:StaticInit,publate:bool,pubdestruction:Option<StaticDestruction>,}\
        pubstructStartEntry{pubdecl:DeclId,pubphase:StartPhase,pubemission:StartEmission,}\
        pubenumStartPhase{Prioritized(u32),Unordered,Ordered,PerThread,}\
        pubenumStartEmission{Always,IfUsed,Undecided,}\
        pubenumStartupRefusal{NotCxx,Prefix,CutShort,Errors,StateGone,Restored,}\
        pubenumStaticInit{Constant,EarlyStatic,Dynamic,NotEvaluated(NotEvaluatedWhy),}\
        pubenumStaticDestruction{Trivial,Constant,Registered,}\
        pubenumNotEvaluatedWhy{Invalid=0,InitErrors=1,StepLimit=2,DepthLimit=3,MemoryLimit=4,Stack=5,FlexibleArrayMember=6,FpEnvironment=7,}",
    ];

    /// The declaration of type `name` in `source`, without comments,
    /// attributes and spaces.
    fn shape(source: &str, name: &str) -> String {
        let at = [format!("pub struct {name} {{"), format!("pub enum {name} {{")]
            .iter()
            .find_map(|head| source.find(head.as_str()))
            .unwrap_or_else(|| panic!("no declaration of {name}"));
        let body = &source[at..];
        body[..body.find("\n}").unwrap()]
            .lines()
            .map(str::trim)
            .filter(|l| !l.starts_with("//") && !l.starts_with("#["))
            .flat_map(str::chars)
            .filter(|c| !c.is_whitespace())
            .chain(['}'])
            .collect()
    }

    #[test]
    fn a_change_of_the_answer_steps_the_version() {
        let here = include_str!("startup.rs");
        let facts = include_str!("../../kiln_ast/src/static_init.rs");
        let shapes: Vec<String> =
            ["StaticInitFacts", "VariableStartup", "StartEntry", "StartPhase", "StartEmission"]
                .iter()
                .chain(&["StartupRefusal"])
                .map(|n| shape(here, n))
                .chain(
                    ["StaticInit", "StaticDestruction", "NotEvaluatedWhy"]
                        .iter()
                        .map(|n| shape(facts, n)),
                )
                .collect();
        assert_eq!(STATIC_INIT_FACTS_VERSION as usize, SHAPES.len());
        assert_eq!(
            SHAPES.last().copied(),
            Some(shapes.concat().as_str()),
            "the answer's types changed: step the version and add a line"
        );
    }
}
