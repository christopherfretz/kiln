//! WP-5604 PROTOTYPE (not for landing): the start-up summary of a
//! translation unit, computed at the end of every ordinary parse. Two
//! conservative bits ([`StartupSummary`]): an instantiated variable whose
//! start-up is not certainly empty; two or more start-up actions.
//!
//! The verdict of one variable is [`Sema::static_init_fact_of`]'s
//! (spec/ast.md section 25), computed so that nothing outside this
//! function can see it: on an Oven of its own (dropped at the end), over
//! a bridge that never instantiates, completes, defines or looks up
//! anything (where the evaluation needs that, the variable is UNDECIDED),
//! with layouts and subobject graphs that are not cached yet kept in the
//! bridge, and the constants and temporary values it freezes taken back.
//! `VarData.eval` and the fact bits are not written.
//!
//! Environment (prototype only): `KILN_STARTUP_SUMMARY=0` switches the
//! computation off; `KILN_STARTUP_CHEAP=0` evaluates initializers the
//! syntactic check would accept; `KILN_STARTUP_TRACE=1` prints one line
//! per variable to standard error; `KILN_STARTUP_RESET=0` keeps one Oven
//! for the whole unit; `KILN_STARTUP_CHECK=1` compares a fingerprint of
//! the AST before and after; `KILN_STARTUP_LARGE=<n>`,
//! `KILN_STARTUP_STEPS=<n>` and `KILN_STARTUP_BYTES=<n>` set the size of a
//! list and the steps and memory of an evaluation above which a variable is undecided.

use kiln_ast::consts::{ConstStore, ConstValue, Scalar};
use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, Defaulted, TlsKind, VarEvalState};
use kiln_ast::expr::{CastKind, ExprKind, UnaryOp};
use kiln_ast::static_init::{StartupSummary, StaticDestruction, StaticInit};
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
    Action(&'static str),
    Undecided(&'static str),
}

/// How the verdict was reached (the trace).
#[derive(Default)]
struct Work {
    unevaluated: bool,
    evaluated: bool,
    destruction: bool,
}

/// The bridge of the summary's evaluations: reads sema, changes nothing
/// but what [`Undo`] takes back.
struct Quiet<'s, 'a, 'sm> {
    sema: &'s mut Sema<'a, 'sm>,
    side: &'s mut Side,
}

/// What the evaluations keep outside the AST, and what they must undo.
#[derive(Default)]
struct Side {
    layouts: FxHashMap<DeclId, RecordLayout>,
    virtuals: FxHashMap<DeclId, kiln_ast::class::ClassVirtuals>,
    temporaries: Vec<DeclId>,
    refused: Option<&'static str>,
}

impl Quiet<'_, '_, '_> {
    fn refuse(&mut self, why: &'static str) {
        self.side.refused.get_or_insert(why);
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
            self.refuse("reflection");
        } else if self.sema.is_defaulted_cmp(f) {
            self.refuse("define-comparison");
        } else if self
            .sema
            .ast
            .decls
            .function(first)
            .is_some_and(|x| x.spec.defaulted() != Defaulted::No && !x.spec.is_deleted())
        {
            self.refuse("define-special-member");
        } else if self
            .sema
            .ast
            .instantiated_from(f)
            .is_some_and(|p| self.sema.defined_body(p).is_some())
        {
            self.refuse("instantiate-function");
        }
        None
    }
    fn is_nothrow(&mut self, f: DeclId, _oven: &mut Oven) -> bool {
        if let Some(n) = self.sema.known_nothrow(f) {
            return n;
        }
        self.refuse("resolve-noexcept");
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
        self.refuse("member-layout");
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
        self.refuse("source-location");
        None
    }
    fn lvalue_ref_to(&mut self, _t: QualType) -> Option<QualType> {
        self.refuse("reference-type");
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
        self.refuse("reflection");
        Err(MetaError::silent())
    }
    fn meta_shape(
        &mut self,
        _op: MetaOp,
        _param: Option<usize>,
        _q: QualType,
    ) -> Result<Option<kiln_oven::Shape>, String> {
        self.refuse("reflection");
        Ok(None)
    }
}

/// Evaluations after which the Oven and its constants are dropped.
const RESET_AFTER: u32 = 512;
/// Bytes of constants after which they are dropped.
const RESET_BYTES: u64 = 256 << 10;

/// Elements of an initializer list that is not evaluated.
const LARGE_LIST: u64 = 4096;

#[allow(clippy::disallowed_methods)]
fn env_number(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

#[allow(clippy::disallowed_methods)]
fn env_is(name: &str, v: &str) -> bool {
    std::env::var_os(name).is_some_and(|x| x == v)
}

impl Sema<'_, '_> {
    /// The start-up summary of the finished unit; `None` in C, in a
    /// prefix, or switched off. The last thing before the parts of `self`
    /// are taken.
    pub fn startup_summary(&mut self) -> Option<StartupSummary> {
        if self.ast.lang_c || self.tu_prefix || env_is("KILN_STARTUP_SUMMARY", "0") {
            return None;
        }
        let trace = env_is("KILN_STARTUP_TRACE", "1");
        let check = env_is("KILN_STARTUP_CHECK", "1").then(|| self.startup_fingerprint());
        let cheap = !env_is("KILN_STARTUP_CHEAP", "0");
        let mut out = StartupSummary::default();
        let n = &mut out.counts;
        n.opaque = self.ast.modules.units.len() > 1;
        let mark = self.ast.consts.mark();
        let base = self.ast.consts.content_bytes();
        let reset = !env_is("KILN_STARTUP_RESET", "0");
        let mut since = 0u32;
        let mut side = Side::default();
        let mut oven: Option<Box<Oven>> = None;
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
            if !self.static_init_variable(d) || self.is_local_var(d) {
                continue;
            }
            if !done.insert(self.ast.first(d)) {
                continue;
            }
            let inst = self.is_instantiated_variable(d);
            let mut w = Work::default();
            side.refused = None;
            let v = self.startup_of(d, &mut oven, &mut side, &mut w, cheap);
            n.vars += 1;
            n.inst += u32::from(inst);
            n.unevaluated += u32::from(w.unevaluated);
            n.evaluated += u32::from(w.evaluated);
            n.destructions += u32::from(w.destruction);
            match v {
                Startup::Empty => {}
                Startup::Action(_) => {
                    n.actions += 1;
                    n.inst_actions += u32::from(inst);
                }
                Startup::Undecided(_) => {
                    n.undecided += 1;
                    n.inst_undecided += u32::from(inst);
                }
            }
            if trace {
                self.trace_startup(d, inst, v, &w);
            }
            // The constants and the code of finished evaluations are not
            // needed: keep neither for the unit's length.
            since += u32::from(w.evaluated || w.destruction);
            if reset
                && since > 0
                && (since >= RESET_AFTER || self.ast.consts.content_bytes() - base > RESET_BYTES)
            {
                since = 0;
                oven = None;
                for t in side.temporaries.drain(..) {
                    self.ast.decls.clear_lifetime_extended_value(t);
                }
                self.ast.consts.truncate(mark);
            }
        }
        drop(oven);
        for t in side.temporaries.drain(..) {
            self.ast.decls.clear_lifetime_extended_value(t);
        }
        self.ast.consts.truncate(mark);
        if let Some(before) = check {
            let after = self.startup_fingerprint();
            #[allow(clippy::print_stderr)]
            {
                eprintln!("startup-check {} {before:?} {after:?}", before == after);
            }
        }
        out.instantiated_startup =
            out.counts.opaque || out.counts.inst_actions + out.counts.inst_undecided > 0;
        out.two_startup_actions =
            out.counts.opaque || out.counts.actions + out.counts.undecided > 1;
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

    fn trace_startup(&self, d: DeclId, inst: bool, v: Startup, w: &Work) {
        let mut name = String::new();
        kiln_ast::dump::AstNames::new(&self.ast).write_qualified_spec_name(d, &mut name);
        #[allow(clippy::print_stderr)]
        {
            eprintln!(
                "startup {} {} {v:?} uneval={} eval={} dtor={} {name}",
                d.index(),
                if inst { "inst" } else { "ord" },
                u8::from(w.unevaluated),
                u8::from(w.evaluated),
                u8::from(w.destruction),
            );
        }
    }

    /// The start-up of definition `d`.
    fn startup_of(
        &mut self,
        d: DeclId,
        oven: &mut Option<Box<Oven>>,
        side: &mut Side,
        w: &mut Work,
        cheap: bool,
    ) -> Startup {
        if let Some(f) = self.ast.static_init_fact(d) {
            return match (f.init, f.destruction) {
                (StaticInit::NotEvaluated(y), _) => Startup::Undecided(y.name()),
                (StaticInit::Dynamic, _) => Startup::Action("dynamic"),
                (_, Some(StaticDestruction::Registered)) => Startup::Action("registered"),
                (_, None) => Startup::Undecided("destruction"),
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
            return Startup::Undecided("invalid");
        }
        let reference = self.ast.types.is_reference(ty);
        let destroyed = !reference && self.ast.needs_destruction(ty);
        if destroyed && self.destructor_never_constant(ty) {
            return Startup::Action("registered");
        }
        let Some(e) = init else {
            return if destroyed {
                self.destruction_of(holder, None, true, oven, side, w)
            } else {
                Startup::Empty
            };
        };
        if self.expr_is_value_dependent(e) {
            return Startup::Undecided("value-dependent");
        }
        if self.has_errors_in(e) {
            return Startup::Undecided("init-errors");
        }
        if self.has_flexible_array_elements(ty, e) {
            return Startup::Undecided("flexible-array-member");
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
            Some(VarEvalState::Evaluating) | None => return Startup::Undecided("evaluating"),
            Some(s @ (VarEvalState::NotConstant | VarEvalState::NotEvaluated)) => {
                w.unevaluated = s == VarEvalState::NotEvaluated;
                if !destroyed && (trivial || cheap && w.unevaluated && self.plainly_constant(e)) {
                    return Startup::Empty;
                }
                if self.stack_exhausted() || self.stack_low() {
                    return Startup::Undecided("stack");
                }
                if self.large_list(e) {
                    return Startup::Undecided("large-list");
                }
                if s == VarEvalState::NotConstant {
                    let v = fallback
                        .then(|| {
                            w.evaluated = true;
                            self.on_quiet_oven(oven, side, |o, b| o.fold_static_fallback(b, e))
                        })
                        .flatten();
                    match v {
                        Some(v) => StaticInitEval::Folded(v),
                        None => StaticInitEval::NotConstant(FailKind::NotConstant),
                    }
                } else {
                    w.evaluated = true;
                    self.on_quiet_oven(oven, side, |o, b| o.static_init(b, e, holder, fallback))
                }
            }
        };
        if let Some(why) = side.refused {
            return Startup::Undecided(why);
        }
        let value = match eval {
            StaticInitEval::Constant(v) => Some(v),
            StaticInitEval::Folded(_) => None,
            _ if trivial => None,
            StaticInitEval::NotConstant(FailKind::StepLimit) => {
                return Startup::Undecided("step-limit");
            }
            StaticInitEval::NotConstant(FailKind::DepthLimit) => {
                return Startup::Undecided("depth-limit");
            }
            StaticInitEval::NotConstant(FailKind::MemoryLimit) => {
                return Startup::Undecided("memory-limit");
            }
            StaticInitEval::NotConstant(_) => return Startup::Action("dynamic"),
        };
        if destroyed {
            self.destruction_of(holder, value, value.is_some(), oven, side, w)
        } else {
            Startup::Empty
        }
    }

    fn destruction_of(
        &mut self,
        v: DeclId,
        value: Option<ConstValueId>,
        const_context: bool,
        oven: &mut Option<Box<Oven>>,
        side: &mut Side,
        w: &mut Work,
    ) -> Startup {
        w.destruction = true;
        let constant = self.on_quiet_oven(oven, side, |o, b| {
            o.has_constant_destruction(b, v, value, const_context)
        });
        match side.refused {
            Some(why) => Startup::Undecided(why),
            None if constant => Startup::Empty,
            None => Startup::Action("registered"),
        }
    }

    fn on_quiet_oven<R>(
        &mut self,
        oven: &mut Option<Box<Oven>>,
        side: &mut Side,
        f: impl FnOnce(&mut Oven, &mut dyn SemaBridge) -> R,
    ) -> R {
        let mut budget = self.oven().budget();
        let o = oven.get_or_insert_with(|| {
            budget.steps = env_number("KILN_STARTUP_STEPS", budget.steps).min(budget.steps);
            budget.bytes = env_number("KILN_STARTUP_BYTES", budget.bytes).min(budget.bytes);
            Box::new(Oven::new(budget))
        });
        o.set_clang_compat(self.clang_compat);
        let mut b = Quiet { sema: self, side };
        o.set_cxx_year(b.cxx_year());
        f(o, &mut b)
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

    /// Whether the initializer list `e` has more than [`LARGE_LIST`]
    /// elements, in all its levels: evaluating it would hold them all.
    fn large_list(&self, e: ExprId) -> bool {
        let limit = env_number("KILN_STARTUP_LARGE", LARGE_LIST);
        let x = &self.ast.exprs;
        let (mut stack, mut n) = (vec![e], 0u64);
        while let Some(e) = stack.pop() {
            if x.get(e).kind() == ExprKind::InitListExpr {
                let at = stack.len();
                x.children_into(e, &self.ast.lists, &mut stack);
                n += (stack.len() - at) as u64;
                if n > limit {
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
