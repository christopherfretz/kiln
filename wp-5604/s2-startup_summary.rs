//! The start-up summary of a translation unit (spec/ast.md §30), computed
//! at the end of every C++ parse: two conservative bits
//! ([`StartupSummary`]), an instantiated variable whose start-up is not
//! certainly empty, and two or more start-up actions.
//!
//! The verdict of one variable is the static-initialization fact's
//! (spec/ast.md §25), computed so that nothing outside this module can see
//! it: on an Oven of its own (dropped at the end), over a bridge that never
//! instantiates, completes, defines or looks up anything (an evaluation
//! that needs it leaves the variable undecided), with the layouts and
//! subobject graphs that are not cached yet kept in the bridge, and with
//! the constants and temporary values it freezes taken back.
//! `VarData.eval` and the fact bits are not written.
//!
//! Its work is capped (§30.4), per variable and per unit; what exceeds a
//! cap is undecided.

use kiln_ast::consts::{ConstMark, ConstStore, ConstValue, Scalar};
use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, Defaulted, TlsKind, VarEvalState};
use kiln_ast::expr::{CastKind, ExprKind, UnaryOp};
use kiln_ast::static_init::{StartupCaps, StartupSummary, StaticDestruction, StaticInit};
use kiln_ast::types::RecordLayout;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_diag::Diag;
use kiln_oven::{
    FailKind, MetaCtx, MetaError, MetaOp, MetaOut, Oven, SemaBridge, StaticInitEval, Subobject,
    SubobjectId,
};
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;

/// What the start-up of one variable is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Startup {
    Empty,
    /// A dynamic initialization or a registered destruction.
    Action,
    /// Not decided; `Some` names the cap that left it so.
    Undecided(Option<Cap>),
}

/// A cap on the summary's work (spec/ast.md §30.4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cap {
    /// [`VAR_STEPS`].
    Steps,
    /// [`VAR_BYTES`].
    Memory,
    /// [`LIST_ELEMENTS`].
    List,
    /// [`UNIT_WORK`].
    Work,
}

/// Steps of one variable's evaluations, the initializers they read
/// included.
const VAR_STEPS: u64 = 100_000;
/// Bytes of one variable, and of the abstract memory of its evaluation.
const VAR_BYTES: u64 = 256 << 10;
/// Elements of an initializer list, in all its levels, that is evaluated.
const LIST_ELEMENTS: u64 = 4096;
/// Work of all evaluations of the unit ([`Evaluator::work`]).
const UNIT_WORK: u64 = 1_000_000;
/// The work an evaluation costs before its first step.
const EVALUATION_WORK: u64 = 64;

/// Evaluations after which the Oven and its constants are dropped.
const RESET_AFTER: u32 = 512;
/// Bytes of constants after which they are dropped.
const RESET_BYTES: u64 = 256 << 10;

/// The bridge of the summary's evaluations: reads sema, changes nothing
/// but the constants and temporary values [`Evaluator`] takes back.
struct Quiet<'s, 'a, 'sm> {
    sema: &'s mut Sema<'a, 'sm>,
    side: &'s mut Side,
}

/// What the evaluations keep outside the AST, and what they must undo.
#[derive(Default)]
struct Side {
    layouts: FxHashMap<DeclId, RecordLayout>,
    virtuals: FxHashMap<DeclId, kiln_ast::class::ClassVirtuals>,
    /// The temporaries given a value.
    temporaries: Vec<DeclId>,
    /// An evaluation of this variable needed something the bridge refuses.
    refused: bool,
}

/// The summary's evaluator: its Oven, what the evaluations leave behind
/// and what they cost.
struct Evaluator {
    oven: Option<Box<Oven>>,
    side: Side,
    /// The constants before the first evaluation.
    mark: ConstMark,
    /// Their content bytes.
    base: u64,
    /// Variables evaluated since the Oven was made.
    since: u32,
    /// The unit's work so far, in steps.
    work: u64,
    /// The cap an evaluation of this variable ran into.
    cap: Option<Cap>,
    /// This variable was evaluated.
    ran: bool,
}

impl Quiet<'_, '_, '_> {
    /// The evaluation needs what only the parse may do: the variable is
    /// undecided.
    fn refuse(&mut self) {
        self.side.refused = true;
    }

    fn virtuals_of(&mut self, record: DeclId) -> Option<&kiln_ast::class::ClassVirtuals> {
        let first = self.sema.ast.first(record);
        if self.sema.ast.virtuals.get(first).is_none() {
            if !self.side.virtuals.contains_key(&first) {
                let v = crate::class::compute_virtuals(&self.sema.ast, first)?;
                self.side.virtuals.insert(first, v);
            }
            return self.side.virtuals.get(&first);
        }
        self.sema.ast.virtuals.get(first)
    }
}

impl SemaBridge for Quiet<'_, '_, '_> {
    fn ast(&self) -> &Ast {
        &self.sema.ast
    }
    fn is_c(&self) -> bool {
        self.sema.is_c()
    }
    fn cxx_year(&self) -> u32 {
        use kiln_lex::Std;
        match self.sema.std {
            Std::Cxx98 => 1998,
            Std::Cxx03 => 2003,
            Std::Cxx11 => 2011,
            Std::Cxx14 => 2014,
            Std::Cxx17 => 2017,
            Std::Cxx20 => 2020,
            Std::Cxx23 => 2023,
            Std::Cxx26 => 2026,
        }
    }
    fn expansion_var(&self, d: DeclId) -> bool {
        self.sema.expansion_vars.contains(&d)
    }
    fn consteval_only_values(&self) -> bool {
        self.sema.reflection
    }
    fn contract_checks(&self) -> kiln_ast::stmt::ContractChecks {
        self.sema.contract_checks
    }
    fn ensure_body(&mut self, f: DeclId, _oven: &mut Oven) -> Option<StmtId> {
        if let Some(b) = self.sema.defined_body(f) {
            return Some(b);
        }
        // What sema's bridge would define or instantiate here.
        let first = self.sema.ast.first(f);
        if self.sema.meta_intrinsic_of(f).is_some() {
            self.refuse();
        } else if self.sema.is_defaulted_cmp(f) {
            self.refuse();
        } else if self
            .sema
            .ast
            .decls
            .function(first)
            .is_some_and(|x| x.spec.defaulted() != Defaulted::No && !x.spec.is_deleted())
        {
            self.refuse();
        } else if self
            .sema
            .ast
            .instantiated_from(f)
            .is_some_and(|p| self.sema.defined_body(p).is_some())
        {
            self.refuse();
        }
        None
    }
    fn is_nothrow(&mut self, f: DeclId, _oven: &mut Oven) -> bool {
        if let Some(n) = self.sema.known_nothrow(f) {
            return n;
        }
        self.refuse();
        false
    }
    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        let first = self.sema.ast.first(record);
        if self.sema.ast.layouts.get(first).is_some() {
            return self.sema.ast.layouts.get(first);
        }
        if !self.side.layouts.contains_key(&first) {
            let ast = &self.sema.ast;
            let complete = ast.definition(first).is_some_and(|d| {
                ast.decls
                    .record(d)
                    .is_some_and(|r| r.defn.contains(kiln_ast::decl::DefinitionBits::COMPLETE))
            });
            if !complete {
                return None;
            }
            let mut l = kiln_abi::layout::Layouter::new(ast, &self.sema.abi);
            l.record(first);
            for (d, layout) in l.into_layouts() {
                self.side.layouts.entry(d).or_insert(layout);
            }
        }
        self.side.layouts.get(&first)
    }
    fn member_layout(
        &mut self,
        _s1: QualType,
        _s2: QualType,
        _m1: DeclId,
        _m2: Option<DeclId>,
    ) -> bool {
        self.refuse();
        false
    }
    fn opaque_size_align(&mut self, ty: QualType) -> (u64, u32) {
        let l = kiln_abi::type_size_align(&self.sema.ast, ty, &self.sema.abi);
        (l.size, u32::try_from(l.align).unwrap_or(1))
    }
    fn decl_align(&mut self, d: DeclId) -> u64 {
        kiln_abi::layout::decl_align(&self.sema.ast, d, &self.sema.abi, false)
    }
    fn alignof_decl(&mut self, d: DeclId) -> u64 {
        kiln_abi::layout::decl_align(&self.sema.ast, d, &self.sema.abi, true)
    }
    fn final_overrider(
        &mut self,
        most_derived: DeclId,
        at: SubobjectId,
        method: DeclId,
    ) -> Option<(DeclId, SubobjectId)> {
        let method = self.sema.ast.first(method);
        self.virtuals_of(most_derived)?.final_overrider(at, method)
    }
    fn subobjects(&mut self, record: DeclId) -> &[Subobject] {
        self.virtuals_of(record).map_or(&[], |v| &v.subobjects)
    }
    fn consts(&mut self) -> &mut ConstStore {
        &mut self.sema.ast.consts
    }
    fn diag(&mut self, _d: Diag) {}
    fn set_temporary_value(&mut self, t: DeclId, v: ConstValueId) {
        if self.sema.ast.decls.set_lifetime_extended_value(t, v).is_ok() {
            self.side.temporaries.push(t);
        }
    }
    fn srcloc_object_at(&mut self, _own: ExprId, _at: ExprId) -> Option<ConstValueId> {
        self.refuse();
        None
    }
    fn lvalue_ref_to(&mut self, _t: QualType) -> Option<QualType> {
        self.refuse();
        None
    }
    fn meta_intrinsic(&self, f: DeclId) -> Option<MetaOp> {
        self.sema.meta_intrinsic_of(f)
    }
    fn meta(
        &mut self,
        _op: MetaOp,
        _args: &[u128],
        _out: &mut MetaOut,
        _ctx: &MetaCtx,
        _oven: &mut Oven,
    ) -> Result<(), MetaError> {
        self.refuse();
        Err(MetaError::silent())
    }
    fn meta_shape(
        &mut self,
        _op: MetaOp,
        _param: Option<usize>,
        _q: QualType,
    ) -> Result<Option<kiln_oven::Shape>, String> {
        self.refuse();
        Ok(None)
    }
}

impl Evaluator {
    fn new(consts: &ConstStore) -> Self {
        Evaluator {
            oven: None,
            side: Side::default(),
            mark: consts.mark(),
            base: consts.content_bytes(),
            since: 0,
            work: 0,
            cap: None,
            ran: false,
        }
    }

    /// Drops the Oven and takes back what its evaluations froze.
    fn reset(&mut self, ast: &mut Ast) {
        self.since = 0;
        self.oven = None;
        for t in self.side.temporaries.drain(..) {
            ast.decls.clear_lifetime_extended_value(t);
        }
        ast.consts.truncate(self.mark);
    }

    /// Runs `f`, an evaluation for a variable of `size` bytes, on the
    /// summary's Oven; `None` when nothing can be concluded.
    fn run<R>(
        &mut self,
        sema: &mut Sema<'_, '_>,
        size: u64,
        f: impl FnOnce(&mut Oven, &mut dyn SemaBridge) -> R,
    ) -> Option<R> {
        if size > VAR_BYTES {
            self.cap = Some(Cap::Memory);
            return None;
        }
        if self.work >= UNIT_WORK {
            self.cap = Some(Cap::Work);
            return None;
        }
        self.ran = true;
        let budget = sema.oven().budget();
        let level = sema.clang_compat;
        let o = self.oven.get_or_insert_with(|| Box::new(Oven::new(budget)));
        o.set_caps(VAR_STEPS.min(budget.steps), VAR_BYTES.min(budget.bytes));
        o.set_clang_compat(level);
        let mut b = Quiet { sema, side: &mut self.side };
        o.set_cxx_year(b.cxx_year());
        let r = f(o, &mut b);
        let w = o.take_work();
        self.work += EVALUATION_WORK + w.steps + (w.bytes + w.made + size) / 8;
        #[allow(clippy::disallowed_methods, clippy::print_stderr)] // TEMP5604
        if std::env::var_os("TEMP5604").is_some() {
            eprintln!("T5604 steps={} bytes={} made={} size={size} limited={} work={}", w.steps, w.bytes, w.made, w.limited, self.work);
        }
        if w.limited {
            // A limit the option does not have may have changed the answer
            // (`__builtin_constant_p` of a failed read), and what the Oven
            // remembers.
            self.cap = Some(if w.steps >= VAR_STEPS { Cap::Steps } else { Cap::Memory });
            self.reset(&mut sema.ast);
            return None;
        }
        (!self.side.refused).then_some(r)
    }
}

impl Sema<'_, '_> {
    /// The start-up summary of the finished unit (spec/ast.md §30); `None`
    /// in C and in a prefix. The last thing before the parts of `self` are
    /// taken.
    pub fn startup_summary(&mut self) -> Option<StartupSummary> {
        if self.ast.lang_c || self.tu_prefix {
            return None;
        }
        let mut out = StartupSummary::default();
        let n = &mut out.counts;
        let mut ev = Evaluator::new(&self.ast.consts);
        let candidates: Vec<DeclId> = self
            .ast
            .decls
            .ids()
            .filter(|&d| {
                let x = self.ast.decls.get(d);
                matches!(x.kind(), DeclKind::Var | DeclKind::VarTemplateSpecialization)
                    && !x.has(DeclFlags::DEPENDENT_CTX)
            })
            .collect();
        let mut done = FxHashSet::default();
        for d in candidates {
            if !self.static_init_variable(d)
                || self.is_local_var(d)
                || !done.insert(self.ast.first(d))
            {
                continue;
            }
            let inst = u32::from(self.is_instantiated_variable(d));
            (ev.cap, ev.ran, ev.side.refused) = (None, false, false);
            let v = self.startup_of(d, &mut ev, &mut n.unevaluated);
            n.variables += 1;
            n.instantiated += inst;
            n.evaluated += u32::from(ev.ran);
            match v {
                Startup::Empty => {}
                Startup::Action => {
                    n.actions += 1;
                    n.actions_instantiated += inst;
                }
                Startup::Undecided(cap) => {
                    n.undecided += 1;
                    n.undecided_instantiated += inst;
                    let StartupCaps { steps, memory, list, work } = &mut n.caps;
                    match cap {
                        Some(Cap::Steps) => *steps += 1,
                        Some(Cap::Memory) => *memory += 1,
                        Some(Cap::List) => *list += 1,
                        Some(Cap::Work) => *work += 1,
                        None => {}
                    }
                }
            }
            // The constants and the code of finished evaluations are not
            // needed: keep neither for the unit's length.
            ev.since += u32::from(ev.ran);
            if ev.since >= RESET_AFTER
                || ev.since > 0 && self.ast.consts.content_bytes() - ev.base > RESET_BYTES
            {
                ev.reset(&mut self.ast);
            }
        }
        ev.reset(&mut self.ast);
        out.forced_by_import = self.ast.modules.units.len() > 1;
        out.instantiated_startup =
            out.forced_by_import || n.actions_instantiated + n.undecided_instantiated > 0;
        out.two_startup_actions = out.forced_by_import || n.actions + n.undecided > 1;
        Some(out)
    }

    /// The sizes of the AST's tables and a hash of every variable's and
    /// temporary's record (evaluation state included).
    fn startup_fingerprint(&self) -> [u64; 9] {
        use std::hash::Hasher;
        let a = &self.ast;
        let mut h = kiln_source::fx::FxHasher::default();
        for d in a.decls.ids() {
            if let Some(v) = a.decls.var(d) {
                h.write(format!("{v:?}").as_bytes());
            } else if let Some(t) = a.decls.lifetime_extended(d) {
                h.write(format!("{t:?}").as_bytes());
            }
        }
        [
            h.finish(),
            a.decls.len() as u64,
            a.exprs.len() as u64,
            a.stmts.len() as u64,
            a.types.len() as u64,
            a.consts.len() as u64,
            a.consts.content_bytes(),
            a.layouts.len() as u64,
            a.virtuals.len() as u64,
        ]
    }

    /// Whether `d` is instantiated from a template (implicitly or
    /// explicitly): a variable template specialization or a static data
    /// member that is not an explicit specialization.
    fn is_instantiated_variable(&self, d: DeclId) -> bool {
        use kiln_ast::templates::SpecKind::ExplicitSpecialization;
        let first = self.ast.first(d);
        if self.ast.spec_info(d).is_some_and(|(_, i)| i.kind == ExplicitSpecialization)
            || self
                .ast
                .member_spec_info(first)
                .is_some_and(|(_, i)| i.kind == ExplicitSpecialization)
        {
            return self.ast.class_scope_specialization_pattern(d).is_some();
        }
        self.ast.decls.get(d).kind() == DeclKind::VarTemplateSpecialization
            || self.ast.instantiated_from(d).is_some()
            || self.ast.instantiated_from(first).is_some()
    }

    /// The start-up of definition `d`; counts it in `unevaluated` when the
    /// parse has not evaluated its initializer.
    fn startup_of(&mut self, d: DeclId, ev: &mut Evaluator, unevaluated: &mut u32) -> Startup {
        const UNDECIDED: Startup = Startup::Undecided(None);
        if let Some(f) = self.ast.static_init_fact(d) {
            return match (f.init, f.destruction) {
                (StaticInit::NotEvaluated(_), _) => UNDECIDED,
                (StaticInit::Dynamic, _) | (_, Some(StaticDestruction::Registered)) => {
                    Startup::Action
                }
                (_, None) => UNDECIDED,
                _ => Startup::Empty,
            };
        }
        let holder = std::iter::once(d)
            .chain(self.ast.redecls_of(d))
            .find(|&r| self.ast.decls.var(r).is_some_and(|v| v.init.is_some()))
            .unwrap_or(d);
        let init = self.ast.decls.var(holder).and_then(|v| v.init);
        let ty = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
        if [d, holder].iter().any(|&x| self.ast.decls.get(x).has(DeclFlags::INVALID)) {
            return UNDECIDED;
        }
        let destroyed = !self.ast.types.is_reference(ty) && self.ast.needs_destruction(ty);
        if destroyed && self.destructor_never_constant(ty) {
            return Startup::Action;
        }
        let Some(e) = init else {
            return if destroyed {
                self.destruction_of(holder, ty, None, true, ev)
            } else {
                Startup::Empty
            };
        };
        if self.expr_is_value_dependent(e)
            || self.has_errors_in(e)
            || self.has_flexible_array_elements(ty, e)
        {
            return UNDECIDED;
        }
        let trivial = self.ast.is_trivial_default_construction(e);
        let fallback =
            self.is_fold_scalar(ty) || self.ast.exprs.get(e).kind() == ExprKind::InitListExpr;
        let eval = match self.ast.decls.var(holder).map(|v| v.eval.state()) {
            Some(VarEvalState::Value(c))
                if kiln_oven::automatic_referent(&self.ast, c).is_none() =>
            {
                StaticInitEval::Constant(c)
            }
            Some(VarEvalState::Value(_)) => StaticInitEval::NotConstant(FailKind::NotConstant),
            Some(VarEvalState::Evaluating) | None => return UNDECIDED,
            Some(s @ (VarEvalState::NotConstant | VarEvalState::NotEvaluated)) => {
                let fresh = s == VarEvalState::NotEvaluated;
                *unevaluated += u32::from(fresh);
                if !destroyed && (trivial || fresh && self.plainly_constant(e)) {
                    return Startup::Empty;
                }
                if self.stack_exhausted() || self.stack_low() {
                    return UNDECIDED;
                }
                if self.large_list(e) {
                    return Startup::Undecided(Some(Cap::List));
                }
                let size = self.object_size(ty);
                let r = if fresh {
                    ev.run(self, size, |o, b| o.static_init(b, e, holder, fallback))
                } else if fallback {
                    ev.run(self, size, |o, b| match o.fold_static_fallback(b, e) {
                        Some(v) => StaticInitEval::Folded(v),
                        None => StaticInitEval::NotConstant(FailKind::NotConstant),
                    })
                } else {
                    Some(StaticInitEval::NotConstant(FailKind::NotConstant))
                };
                let Some(r) = r else { return Startup::Undecided(ev.cap) };
                r
            }
        };
        let value = match eval {
            StaticInitEval::Constant(v) => Some(v),
            StaticInitEval::Folded(_) => None,
            _ if trivial => None,
            StaticInitEval::NotConstant(FailKind::NotConstant) => return Startup::Action,
            StaticInitEval::NotConstant(_) => return UNDECIDED,
        };
        if destroyed {
            self.destruction_of(holder, ty, value, value.is_some(), ev)
        } else {
            Startup::Empty
        }
    }

    /// Whether the destruction of `v`, of type `ty`, is registered.
    fn destruction_of(
        &mut self,
        v: DeclId,
        ty: QualType,
        value: Option<ConstValueId>,
        const_context: bool,
        ev: &mut Evaluator,
    ) -> Startup {
        let size = self.object_size(ty);
        match ev.run(self, size, |o, b| o.has_constant_destruction(b, v, value, const_context)) {
            Some(true) => Startup::Empty,
            Some(false) => Startup::Action,
            None => Startup::Undecided(ev.cap),
        }
    }

    /// The size of a variable of type `ty` (a reference's referent does not
    /// count), without caching a layout.
    fn object_size(&self, ty: QualType) -> u64 {
        if self.ast.types.is_reference(ty) {
            return 8;
        }
        kiln_abi::type_size_align(&self.ast, ty, &self.abi).size
    }

    /// Whether destroying a `ty` calls a user-provided destructor that is
    /// not `constexpr`: no evaluation can succeed.
    fn destructor_never_constant(&self, ty: QualType) -> bool {
        let mut t = ty;
        while self.ast.types.is_array(t) {
            let Some(e) = self.ast.types.element(t) else { return false };
            t = e;
        }
        let Some(def) = self.ast.types.as_record(t).and_then(|r| self.ast.definition(r)) else {
            return false;
        };
        self.ast.destructor(def).and_then(|d| self.ast.decls.function(d)).is_some_and(|f| {
            f.spec.defaulted() == Defaulted::No && f.spec.constexpr_kind() == ConstexprKind::None
        })
    }

    /// Whether `e` is a constant initializer by its form alone: literals,
    /// integral conversions of them, addresses of variables with static
    /// storage and of functions, and lists of those. `false` says nothing.
    fn plainly_constant(&self, e: ExprId) -> bool {
        let x = &self.ast.exprs;
        let mut stack = vec![e];
        while let Some(e) = stack.pop() {
            let ok = match x.get(e).kind() {
                ExprKind::IntegerLiteral
                | ExprKind::FloatingLiteral
                | ExprKind::CharacterLiteral
                | ExprKind::StringLiteral
                | ExprKind::CXXBoolLiteralExpr
                | ExprKind::CXXNullPtrLiteralExpr
                | ExprKind::ImplicitValueInitExpr => true,
                ExprKind::ParenExpr => {
                    stack.push(x.operand(e));
                    true
                }
                ExprKind::UnaryOperator => match x.unary_op(e) {
                    UnaryOp::Minus => matches!(
                        x.get(x.operand(e)).kind(),
                        ExprKind::IntegerLiteral | ExprKind::FloatingLiteral
                    ),
                    UnaryOp::AddrOf => self.names_static_entity(x.operand(e)),
                    _ => self.small_int(e, 0).is_some(),
                },
                k if k.is_cast() && k != ExprKind::CXXReinterpretCastExpr => match x.cast_kind(e) {
                    CastKind::NoOp
                    | CastKind::NullToPointer
                    | CastKind::IntegralCast
                    | CastKind::IntegralToBoolean
                    | CastKind::IntegralToFloating
                    | CastKind::FloatingCast => {
                        stack.push(x.operand(e));
                        true
                    }
                    CastKind::ArrayToPointerDecay => {
                        x.get(x.operand(e)).kind() == ExprKind::StringLiteral
                            || self.names_static_entity(x.operand(e))
                    }
                    CastKind::FunctionToPointerDecay => self.names_static_entity(x.operand(e)),
                    _ => false,
                },
                ExprKind::DeclRefExpr
                | ExprKind::SubstNonTypeTemplateParmExpr
                | ExprKind::BinaryOperator => self.small_int(e, 0).is_some(),
                ExprKind::InitListExpr
                    if !matches!(
                        self.ast.types.canonical_view(x.get(e).ty()),
                        kiln_ast::types::TypeView::Vector { .. }
                    ) =>
                {
                    x.children_into(e, &self.ast.lists, &mut stack);
                    true
                }
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        true
    }

    /// Whether the initializer list `e` has more than [`LIST_ELEMENTS`]
    /// elements, in all its levels: evaluating it would hold them all.
    fn large_list(&self, e: ExprId) -> bool {
        let x = &self.ast.exprs;
        let (mut stack, mut n) = (vec![e], 0u64);
        while let Some(e) = stack.pop() {
            if x.get(e).kind() == ExprKind::InitListExpr {
                let at = stack.len();
                x.children_into(e, &self.ast.lists, &mut stack);
                n += (stack.len() - at) as u64;
                if n > LIST_ELEMENTS {
                    return true;
                }
            }
        }
        false
    }

    /// The value of integer constant expression `e` made of literals,
    /// enumerators, template arguments, integral conversions and
    /// arithmetic that stays in range; `None` says nothing.
    fn small_int(&self, e: ExprId, depth: u32) -> Option<i128> {
        use crate::constfold::{fits, int_info, wrap};
        use kiln_ast::expr::BinaryOp;
        if depth > 16 {
            return None;
        }
        let x = &self.ast.exprs;
        let n = x.get(e);
        let sub = |s: &Self, e| s.small_int(e, depth + 1);
        let v = match n.kind() {
            ExprKind::IntegerLiteral => i128::from(x.int_value(e)?),
            ExprKind::CXXBoolLiteralExpr => i128::from(x.bool_value(e)),
            ExprKind::ParenExpr => return sub(self, x.operand(e)),
            ExprKind::SubstNonTypeTemplateParmExpr => return sub(self, x.subst_replacement(e)),
            ExprKind::DeclRefExpr => {
                let d = x.decl(e);
                if self.ast.decls.get(d).kind() != DeclKind::EnumConstant {
                    return None;
                }
                let c = self.ast.decls.enumerator(d)?.value?;
                match self.ast.consts.get(c) {
                    ConstValue::Scalar(Scalar::Int { bits, signed: true, .. }) => bits.to_i128()?,
                    ConstValue::Scalar(Scalar::Int { bits, .. }) => {
                        i128::try_from(bits.to_u128()?).ok()?
                    }
                    _ => return None,
                }
            }
            k if k.is_cast() => match x.cast_kind(e) {
                CastKind::NoOp => return sub(self, x.operand(e)),
                CastKind::IntegralCast if self.ast.types.as_enum(n.ty()).is_none() => {
                    let (w, s) = int_info(&self.ast, n.ty())?;
                    return Some(wrap(sub(self, x.operand(e))?, w, s));
                }
                _ => return None,
            },
            ExprKind::UnaryOperator => match x.unary_op(e) {
                UnaryOp::Minus => sub(self, x.operand(e))?.checked_neg()?,
                UnaryOp::Plus => sub(self, x.operand(e))?,
                _ => return None,
            },
            ExprKind::BinaryOperator => {
                let [l, r] = x.operands(e);
                let (a, b) = (sub(self, l)?, sub(self, r)?);
                match x.binary_op(e) {
                    BinaryOp::Add => a.checked_add(b)?,
                    BinaryOp::Sub => a.checked_sub(b)?,
                    BinaryOp::Mul => a.checked_mul(b)?,
                    BinaryOp::And => a & b,
                    BinaryOp::Or => a | b,
                    BinaryOp::Xor => a ^ b,
                    _ => return None,
                }
            }
            _ => return None,
        };
        let (w, s) = int_info(&self.ast, n.ty())?;
        fits(v, w, s).then_some(v)
    }

    /// Whether `e` directly names a function or a variable of static
    /// storage duration that is no reference and not thread-local.
    fn names_static_entity(&self, e: ExprId) -> bool {
        if self.ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
            return false;
        }
        let d = self.ast.exprs.decl(e);
        let n = self.ast.decls.get(d);
        match n.kind() {
            // An immediate function's address is no constant value.
            DeclKind::Function => !self.is_immediate_fn(d),
            DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                self.has_static_storage(d)
                    && n.ty().is_some_and(|t| !self.ast.types.is_reference(t))
                    && self.ast.redecls_of(d).chain(std::iter::once(d)).all(|r| {
                        self.ast.decls.var(r).is_some_and(|v| v.spec.tls() == TlsKind::None)
                    })
            }
            _ => false,
        }
    }
}
