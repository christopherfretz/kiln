//! The static-initialization facts (spec/ast.md §25, WP-3650): with
//! `-fkiln-static-init-facts`, at the end of the translation unit, every
//! non-dependent variable of static or thread storage duration with a
//! definition gets the initialization and destruction kinds code
//! generation gives it, recorded in a side table of the AST
//! ([`kiln_ast::Ast::set_static_init_record`]). Code generation then reads
//! them instead of deciding again (`kiln_codegen` `fold::prepass`).
//!
//! Each variable is evaluated at most once here: one whose evaluated value
//! sema's checks wrote (a `constexpr` variable, a `const` integral one)
//! reuses it; any other's constant-initialization result goes to the side
//! table with the fact, and so do the values of the temporaries it extends.
//! An evaluation that reads a variable evaluated here takes the recorded
//! result ([`kiln_ast::Ast::var_eval_state`]). No declaration changes: a
//! `VarData` and a `LetData` are what they are without the option.

use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, TlsKind, VarEvalState};
use kiln_ast::expr::{ExprKind, StorageDuration};
use kiln_ast::modules::UnitKind;
use kiln_ast::static_init::{
    NotEvaluatedWhy, NotPlain, StaticDestruction, StaticInit, StaticInitFact, StaticInitRecord,
    StaticPlain,
};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::TypeView;
use kiln_ast::{ConstValueId, DeclId, ExprId, QualType};
use kiln_oven::{FailKind, StaticInitEval};
use kiln_source::fx::FxHashSet;

use crate::Sema;
use crate::modules::ModulePhase;
use crate::static_init_mark::spec_kind;
use crate::static_init_plain::PlainMemo;

/// Where clang emits a variable ([`Sema::emission`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Emission {
    /// Its declaration.
    Declaration,
    /// The end of the outermost namespace, linkage specification or export
    /// block around it, else its declaration.
    BlockEnd,
    /// The end of the translation unit.
    UnitEnd,
}

/// The open namespaces ([`Sema::vis_namespaces`]).
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct OpenNamespaces {
    /// The definitions that pushed a `None` entry on `vis_stack`.
    pub(crate) vis: Vec<DeclId>,
    /// The number of open namespaces, linkage specifications and export
    /// blocks.
    blocks: u32,
    /// The variables declared in them whose initialization is settled at
    /// the end of the outermost one (spec/ast.md §25.1, WP-5584).
    unemitted: Vec<DeclId>,
    /// Where the instantiated definitions are first needed.
    pub(crate) needs: crate::static_init_mark::Needs,
}

impl OpenNamespaces {
    /// Whether nothing is open. The record of needs is not written to a
    /// snapshot, and does not keep one from being taken: a unit that goes
    /// on from it takes what is left to instantiate as needed before
    /// everything it declares ([`Sema::take_prefix_needs`]).
    pub(crate) fn is_at_rest(&self) -> bool {
        self.vis.is_empty()
            && self.blocks == 0
            && self.unemitted.is_empty()
            && self.needs.is_at_rest()
    }
}

/// The record of a variable whose initialization is not decided.
fn not_evaluated(why: NotEvaluatedWhy) -> StaticInitRecord {
    StaticInitRecord {
        fact: StaticInitFact {
            init: StaticInit::NotEvaluated(why),
            late: false,
            plain: StaticPlain::No(NotPlain::Other),
            destruction: None,
        },
        value: None,
        rejected: 0,
    }
}

impl Sema<'_, '_> {
    /// Records the static-initialization fact of every eligible variable
    /// that has none yet (spec/ast.md §25.2): the end of the translation
    /// unit, after its pending instantiations. A no-op unless the unit
    /// records them, in C (no dynamic initialization, C23 6.7.11p4) and in
    /// a prefix (a precompiled header: the unit that includes it records
    /// its variables' facts).
    pub fn record_static_init_facts(&mut self) {
        if !self.ast.static_init_facts || self.ast.lang_c || self.tu_prefix {
            return;
        }
        // A static local whose initializer is not constant may be folded
        // or not by code generation depending on the FP environment of
        // its enclosing blocks (`kiln_codegen` `fold::Collect`): any
        // environment-dependent FP state in the unit leaves those
        // undecided.
        let fp_env = self.ast.stmts.any_env_dependent_fp(self.fp);
        let candidates: Vec<DeclId> = self
            .ast
            .decls
            .ids()
            .filter(|&d| {
                let n = self.ast.decls.get(d);
                matches!(n.kind(), DeclKind::Var | DeclKind::VarTemplateSpecialization)
                    && !n.has(DeclFlags::DEPENDENT_CTX)
            })
            .collect();
        let mut done = FxHashSet::default();
        let mut plain = PlainMemo::default();
        self.ast.set_recording_static_init(true);
        for d in candidates {
            if !self.static_init_eligible(d) || !done.insert(self.ast.first(d)) {
                continue;
            }
            self.push_explicit_reader(d);
            self.record_static_init_fact(d, fp_env, &mut plain);
            self.pop_explicit_reader();
        }
        self.ast.set_recording_static_init(false);
    }

    /// Whether the value an evaluation gives lifetime-extended temporary
    /// `t` belongs in the side table: the facts are being recorded, and no
    /// check evaluates the variable that extends `t` (a check writes the
    /// variable's value and the temporary's together, as it does without
    /// the facts).
    pub(crate) fn is_static_init_temporary(&self, t: DeclId) -> bool {
        self.ast.recording_static_init()
            && self.ast.decls.lifetime_extended(t).is_some_and(|l| {
                !self.ast.redecls_of(l.extending).any(|r| {
                    self.ast.decls.var(r).is_some_and(|v| {
                        matches!(v.eval.state(), VarEvalState::Evaluating | VarEvalState::Value(_))
                    })
                })
            })
    }

    /// Whether `d` is a definition of a variable of static or thread
    /// storage duration outside any dependent context, with a
    /// non-dependent type, that has no fact yet. A retired variable
    /// (spec/ast.md §5.1) is none, whatever its context.
    fn static_init_eligible(&self, d: DeclId) -> bool {
        let Some(v) = self.ast.decls.var(d) else { return false };
        if !(self.has_static_storage(d) || v.spec.tls() != TlsKind::None)
            || !self.ast.is_var_definition(d)
            || self.ast.static_init_fact(d).is_some()
            || self.ast.described_template(d).is_some()
            || self.ast.decls.get(d).ty().is_none_or(|t| self.is_dependent_type(t))
            || self.ast.decls.var_is_retired(d)
        {
            return false;
        }
        !self.in_template_pattern(d)
    }

    /// Whether variable `d` is declared inside a template pattern (a
    /// static data member of a class template, a static local of a
    /// function template).
    fn in_template_pattern(&self, d: DeclId) -> bool {
        let mut c = self.ast.decls.get(d).ctx();
        while let Some(x) = c {
            let n = self.ast.decls.get(x);
            if n.has(DeclFlags::DEPENDENT_CTX)
                || self.ast.described_template(x).is_some()
                || matches!(
                    n.kind(),
                    DeclKind::ClassTemplatePartialSpecialization
                        | DeclKind::VarTemplatePartialSpecialization
                )
            {
                return true;
            }
            c = n.ctx();
        }
        false
    }

    /// Decides the initialization of static or thread storage variable `v`,
    /// whose initializer is complete, at its declaration (spec/ast.md
    /// §25.1): whether it is a constant initializer is evaluated here, once,
    /// and recorded as the variable's evaluated value, so a definition seen
    /// later does not make it constant (clang: `VarDecl::evaluateValue` is
    /// cached by `CheckCompleteVariableDeclaration`). One that is not
    /// constant, is emitted here, and for which code generation's fallback
    /// fold fails here is settled as dynamic
    /// ([`kiln_ast::decl::VarSpec::is_init_final`]): `EmitGlobal` emits the
    /// initializer at once.
    ///
    /// A trivial default constructor is left to the end of the unit, as a
    /// scalar literal is: nothing declared later changes its answer, and an
    /// evaluation would keep the layout and the evaluator's description of
    /// every class in the object until then.
    pub(crate) fn settle_static_init(&mut self, v: DeclId) {
        // C has no dynamic initialization (C23 6.7.11p4).
        if self.ast.lang_c {
            return;
        }
        self.note_settled(v);
        let Some(d) = self.ast.decls.var(v) else { return };
        let Some(e) = d.init else { return };
        let state = d.eval.state();
        if !matches!(state, VarEvalState::NotEvaluated | VarEvalState::NotConstant)
            || !(self.has_static_storage(v) || d.spec.tls() != TlsKind::None)
        {
            return;
        }
        let n = self.ast.decls.get(v);
        let Some(ty) = n.ty() else { return };
        if n.has(DeclFlags::INVALID)
            || n.has(DeclFlags::DEPENDENT_CTX)
            || self.is_dependent_type(ty)
            || self.expr_is_value_dependent(e)
            || self.has_errors_in(e)
            || self.ast.described_template(v).is_some()
            || self.in_template_pattern(v)
        {
            return;
        }
        if state == VarEvalState::NotEvaluated {
            if self.is_literal_initializer(e)
                || self.ast.is_trivial_default_construction(e) && !self.ast.needs_destruction(ty)
                || !self.static_init_stack_ok(e)
            {
                return;
            }
            let eval = self.static_init_eval(e, v, self.folds_again(ty, e), false);
            self.keep_static_init_eval(v, eval);
        }
        self.settle_static_destruction(v, e, ty);
        if !self.ast.decls.var(v).is_some_and(|x| x.eval.state() == VarEvalState::NotConstant) {
            return;
        }
        let emission = self.emission(v, e, ty);
        if emission == Emission::Declaration
            || emission == Emission::BlockEnd && self.vis_namespaces.blocks == 0
        {
            self.settle_dynamic_init(v, e, ty);
            return;
        }
        // clang folds any initializer again where it emits the variable; at
        // the declaration kiln does so only for some (WP-5683). A scalar's
        // and a list are folded there without the mark.
        if !self.folds_again(ty, e) {
            self.ast.decls.set_init_noted(v);
        }
        if emission == Emission::BlockEnd {
            self.vis_namespaces.unemitted.push(v);
        }
    }

    /// Whether `e` is a scalar literal, signed or converted: nothing
    /// declared later changes its answer, so it is left to the end of the
    /// unit. The other initializer left to it is a trivial default
    /// constructor of an object that needs no destruction
    /// ([`Self::settle_static_init`]).
    fn is_literal_initializer(&self, mut e: ExprId) -> bool {
        loop {
            match self.ast.exprs.get(e).kind() {
                ExprKind::IntegerLiteral
                | ExprKind::FloatingLiteral
                | ExprKind::CharacterLiteral
                | ExprKind::CXXBoolLiteralExpr
                | ExprKind::CXXNullPtrLiteralExpr => return true,
                ExprKind::ParenExpr | ExprKind::ImplicitCastExpr | ExprKind::UnaryOperator => {
                    e = self.ast.exprs.operand(e);
                }
                _ => return false,
            }
        }
    }

    /// `{` of a namespace, a linkage specification or an export block.
    pub(crate) fn open_emission_block(&mut self) {
        self.vis_namespaces.blocks += 1;
    }

    /// The end of such a block: at the outermost one's clang emits what it
    /// declares (`HandleTopLevelDecl`), so the initializers that wait for
    /// it are settled.
    pub(crate) fn close_emission_block(&mut self) {
        self.vis_namespaces.blocks = self.vis_namespaces.blocks.saturating_sub(1);
        if self.vis_namespaces.blocks != 0 || self.vis_namespaces.unemitted.is_empty() {
            return;
        }
        for v in std::mem::take(&mut self.vis_namespaces.unemitted) {
            let Some(e) = self.ast.decls.var(v).and_then(|d| d.init) else { continue };
            let Some(ty) = self.ast.decls.get(v).ty() else { continue };
            self.settle_dynamic_init(v, e, ty);
        }
    }

    /// Settles variable `v`, not constant-initialized and emitted here, as
    /// dynamic when code generation's fallback fold fails here.
    fn settle_dynamic_init(&mut self, v: DeclId, e: ExprId, ty: QualType) {
        let folds = self.folds_again(ty, e) || self.folds_noted(v);
        // A `const` object of any type is read by later folds
        // (spec/oven.md "Lax folds"), so it is final only without a value.
        let value = if folds || self.ast.types.effective_quals(ty).is_const() {
            self.fold_static_fallback(e, v)
        } else {
            None
        };
        match value {
            None => self.ast.decls.set_init_final(v),
            // Emitted here with this value. One of a type a constant
            // expression can read (a reference, `const int`) keeps its
            // verdict only: code generation folds it again (WP-5804).
            Some(c)
                if folds
                    && !self.ast.types.is_reference(ty)
                    && !(self.ast.types.effective_quals(ty).is_const()
                        && self.is_integral_or_enum(ty)) =>
            {
                self.ast.decls.set_static_fold(v, c);
            }
            Some(_) => {}
        }
    }

    /// Decides the destruction of static or thread storage variable `v` of
    /// type `ty`, whose initialization is decided, at its declaration
    /// (clang `Sema::FinalizeVarWithDestructor`): a destructor defined
    /// later does not make it constant destruction. An object whose
    /// initializer is folded again is destroyed with the value of that fold,
    /// which only a `const` object's destructor can read.
    fn settle_static_destruction(&mut self, v: DeclId, e: ExprId, ty: QualType) {
        if self.ast.types.is_reference(ty) || !self.ast.needs_destruction(ty) {
            return;
        }
        let (value, constant) = match self.ast.decls.var(v).map(|x| x.eval.state()) {
            Some(VarEvalState::Value(c)) => (Some(c), true),
            Some(VarEvalState::NotConstant) => {
                let folds = self.folds_again(ty, e) || self.folds_noted(v);
                let read = folds && self.ast.types.effective_quals(ty).is_const();
                (read.then(|| self.fold_static_fallback(e, v)).flatten(), false)
            }
            _ => return,
        };
        if !self.has_constant_destruction(v, value, constant) {
            self.ast.decls.set_dtor_final(v);
        }
    }

    /// Records `eval`, the constant-initialization result of variable `v`,
    /// as its evaluated value; a resource limit gives no verdict. One that
    /// is not constant only because of what clang notes is marked
    /// ([`kiln_ast::decl::VarSpec::is_init_noted`]).
    fn keep_static_init_eval(&mut self, v: DeclId, eval: StaticInitEval) {
        let rej = self.last_eval_rejected();
        if self.ast.decls.begin_eval(v).is_err() {
            return;
        }
        match eval {
            StaticInitEval::Constant(c) => {
                self.ast.decls.finish_eval(v, Some(c));
                self.note_var_eval_rejected(v, rej);
            }
            StaticInitEval::NotConstant(
                FailKind::StepLimit | FailKind::DepthLimit | FailKind::MemoryLimit,
            ) => self.ast.decls.abort_eval(v),
            _ => {
                self.ast.decls.finish_eval(v, None);
                if eval == StaticInitEval::Noted {
                    self.ast.decls.set_init_noted(v);
                }
            }
        }
    }

    /// Whether code generation folds the initializer of variable `v` again
    /// although it is not a scalar's or an initializer list: its evaluation
    /// had a value and is not constant only because of what clang notes, or
    /// it waits for the place where clang emits it.
    fn folds_noted(&self, v: DeclId) -> bool {
        self.ast.decls.var(v).is_some_and(|x| x.spec.is_init_noted())
    }

    /// Where clang emits static or thread storage variable `v`, whose
    /// initializer `e` is not constant: that is where its fallback fold
    /// runs (`CodeGenModule::EmitGlobal`: `MustBeEmitted`,
    /// `MayBeEmittedEagerly`), but the failed evaluation is kept from the
    /// declaration for a variable that must be emitted only because its
    /// initializer has side effects (`ASTContext::DeclMustBeEmitted`
    /// evaluates it to decide). An aggregate's initializer list is folded
    /// element by element where the variable is emitted all the same.
    fn emission(&mut self, v: DeclId, e: ExprId, ty: QualType) -> Emission {
        let clang_compat = self.clang_compat;
        let em = Emit::new(&self.ast, EmissionOpts { clang_compat, ..EmissionOpts::default() });
        let ambient = &self.ambient().module_ambient;
        // A variable read back from an imported unit has no verdict there
        // either, whether its declarations come from the module's image
        // (which masks the mark) or its text.
        if ambient.cur() != 0 {
            return Emission::UnitEnd;
        }
        // In a global module fragment the kind of the unit is not known
        // yet. An interface unit of clang 19 reads its declarations back
        // from the module image, which has no failed evaluation.
        let named = ambient.phase() != ModulePhase::Start;
        if named && clang_compat < 22 {
            let unit = self.ast.modules.units.first().map(|u| u.kind);
            if unit != Some(UnitKind::Implementation) {
                return Emission::UnitEnd;
            }
        }
        // An aggregate's initializer list is folded element by element where
        // the variable is emitted (`ConstExprEmitter`), without the value or
        // the failure that an evaluation at the declaration keeps.
        let by_element = self.is_aggregate_list(e, ty);
        // A `constexpr` destructor has the initializer evaluated at the
        // declaration (`Sema::FinalizeVarWithDestructor`).
        if !by_element && self.has_constexpr_destructor(ty) {
            return Emission::Declaration;
        }
        if self.is_local_var(v) {
            let mut place = Emission::BlockEnd;
            let mut c = self.ast.decls.get(v).ctx();
            while let Some(x) = c {
                let n = self.ast.decls.get(x);
                if n.kind().is_function() {
                    if em.discardable_fn(x) && (em.is_implicit_instantiation(x) || !em.retained(x))
                    {
                        return Emission::UnitEnd;
                    }
                    // clang emits an explicit instantiation where it
                    // instantiates it, also inside a namespace.
                    if spec_kind(&self.ast, self.ast.first(x))
                        == Some(SpecKind::ExplicitInstantiationDefinition)
                    {
                        place = Emission::Declaration;
                    }
                }
                c = n.ctx();
            }
            return place;
        }
        let required = !em.discardable_var(v)
            || self.ast.inherited_attr(v, AttrKind::USED).is_some()
            || self.ast.is_dtor_final(v);
        if !required {
            let em = Emit::new(&self.ast, EmissionOpts { clang_compat, ..EmissionOpts::default() });
            // With a value it has no side effects and waits for its use
            // (`VarDecl::hasInitWithSideEffects`).
            if !em.may_have_side_effects_in_clang(e)
                || by_element && self.fold_static_fallback(e, v).is_some()
            {
                return Emission::UnitEnd;
            }
        }
        if !required && !by_element {
            Emission::Declaration
        } else if named {
            // The variables of a named module unit wait for its end.
            Emission::UnitEnd
        } else if self.is_instantiated_var(v) {
            // clang `HandleCXXStaticMemberVarInstantiation`.
            Emission::Declaration
        } else {
            Emission::BlockEnd
        }
    }

    /// Whether `e` is the initializer list of an array or a class object of
    /// type `ty`, written with the class name or without.
    fn is_aggregate_list(&self, e: ExprId, ty: QualType) -> bool {
        self.ast.is_emitted_by_element(e)
            && (self.ast.types.as_record(ty).is_some() || self.ast.types.is_array(ty))
    }

    /// Whether destroying an object of type `ty` calls a `constexpr`
    /// destructor that is not trivial.
    fn has_constexpr_destructor(&self, ty: QualType) -> bool {
        if self.ast.types.is_reference(ty) || !self.ast.needs_destruction(ty) {
            return false;
        }
        self.ast
            .types
            .as_record(self.base_element(ty))
            .and_then(|r| self.ast.definition(r))
            .and_then(|r| self.ast.destructor(r))
            .and_then(|d| self.ast.decls.function(d))
            .is_some_and(|f| f.spec.constexpr_kind() != ConstexprKind::None)
    }

    /// Whether variable `v` is an instantiation, not written in the source:
    /// a variable template specialization or a static data member of a class
    /// template specialization that is not an explicit specialization.
    fn is_instantiated_var(&self, v: DeclId) -> bool {
        spec_kind(&self.ast, self.ast.first(v))
            .is_some_and(|k| k != SpecKind::ExplicitSpecialization)
    }

    /// Records the fact of definition `d` on the declaration holding its
    /// initializer (else on `d`).
    fn record_static_init_fact(&mut self, d: DeclId, fp_env: bool, plain: &mut PlainMemo) {
        let holder = std::iter::once(d)
            .chain(self.ast.redecls_of(d))
            .find(|&r| self.ast.decls.var(r).is_some_and(|v| v.init.is_some()))
            .unwrap_or(d);
        let init = self.ast.decls.var(holder).and_then(|v| v.init);
        let ty = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
        let invalid = [d, holder].iter().any(|&x| self.ast.decls.get(x).has(DeclFlags::INVALID));
        let mut record = if invalid {
            not_evaluated(NotEvaluatedWhy::Invalid)
        } else {
            match init {
                Some(e) if self.expr_is_value_dependent(e) => return,
                Some(e) => self.static_init_record_of(d, holder, e, ty, fp_env, plain),
                // Zero-initialization only ([basic.start.static]/2).
                None => StaticInitRecord {
                    fact: StaticInitFact {
                        init: StaticInit::Constant,
                        late: false,
                        plain: self.static_plain(holder, StaticInit::Constant, None, plain),
                        destruction: Some(self.static_destruction(holder, ty, None, true)),
                    },
                    value: None,
                    rejected: 0,
                },
            }
        };
        record.fact.late = record.fact.init == StaticInit::Constant
            && init.is_some_and(|e| plain.decided_late(self, holder, e));
        if record.fact.late {
            record.fact.plain = StaticPlain::No(NotPlain::Other);
        }
        self.ast.set_static_init_record(holder, record);
    }

    /// The record of variable `d` (definition) whose initializer `e` is
    /// held by `holder`.
    fn static_init_record_of(
        &mut self,
        d: DeclId,
        holder: DeclId,
        e: ExprId,
        ty: QualType,
        fp_env: bool,
        plain: &mut PlainMemo,
    ) -> StaticInitRecord {
        if self.has_errors_in(e) {
            return not_evaluated(NotEvaluatedWhy::InitErrors);
        }
        // Code generation's fallback fold (spec/ast.md §25.1): a scalar
        // or initializer-list initializer, or one that had a value clang
        // notes, not in a static local under a dynamic FP environment.
        let static_local = self.is_local_var(d);
        let refolds = self.folds_again(ty, e);
        let mut rejected = 0;
        let eval = match self.ast.decls.var(holder).map(|v| v.eval.state()) {
            // Folded where it is emitted.
            Some(VarEvalState::Value(c))
                if self.ast.decls.var(holder).is_some_and(|v| v.spec.is_init_noted()) =>
            {
                StaticInitEval::Folded(c)
            }
            // Evaluated already: its state is reused.
            Some(VarEvalState::Value(c))
                if kiln_oven::automatic_referent(&self.ast, c).is_none() =>
            {
                StaticInitEval::Constant(c)
            }
            // Constant, but with no constant form: dynamic, as codegen
            // (no fallback fold).
            Some(VarEvalState::Value(_)) => StaticInitEval::NotConstant(FailKind::NotConstant),
            // A variable settled as dynamic at its declaration has no
            // fallback fold here ([`Self::settle_static_init`]).
            Some(VarEvalState::NotConstant) => {
                let fallback = (refolds || self.folds_noted(holder))
                    && !(static_local && fp_env)
                    && !self.ast.is_init_final(holder);
                match fallback.then(|| self.fold_static_fallback(e, holder)).flatten() {
                    Some(v) => StaticInitEval::Folded(v),
                    None => StaticInitEval::NotConstant(FailKind::NotConstant),
                }
            }
            Some(VarEvalState::Evaluating) | None => {
                return not_evaluated(NotEvaluatedWhy::Stack);
            }
            Some(VarEvalState::NotEvaluated) => {
                if !self.static_init_stack_ok(e) {
                    return not_evaluated(NotEvaluatedWhy::Stack);
                }
                let fallback = !(static_local && fp_env);
                let eval = self.static_init_eval(e, holder, refolds, fallback);
                if matches!(eval, StaticInitEval::Constant(_)) && self.clang_compat < 22 {
                    rejected = self.last_eval_rejected();
                }
                eval
            }
        };
        let trivial = self.ast.is_trivial_default_construction(e);
        let (init, value) = match eval {
            StaticInitEval::Constant(v) => (StaticInit::Constant, Some(v)),
            // A trivial default constructor does nothing: the object is
            // zero-initialized ([basic.start.static]/2).
            _ if trivial => (StaticInit::Constant, None),
            StaticInitEval::Folded(v) => (StaticInit::EarlyStatic, Some(v)),
            StaticInitEval::Noted => (StaticInit::Dynamic, None),
            StaticInitEval::NotConstant(k) => match k {
                FailKind::StepLimit => return not_evaluated(NotEvaluatedWhy::StepLimit),
                FailKind::DepthLimit => return not_evaluated(NotEvaluatedWhy::DepthLimit),
                FailKind::MemoryLimit => return not_evaluated(NotEvaluatedWhy::MemoryLimit),
                FailKind::NotConstant | FailKind::Destruction if static_local && fp_env => {
                    return not_evaluated(NotEvaluatedWhy::FpEnvironment);
                }
                FailKind::NotConstant | FailKind::Destruction => (StaticInit::Dynamic, None),
            },
        };
        let destruction = if self.ast.types.is_reference(ty) {
            if init == StaticInit::Dynamic && self.extends_destroyed_temporary(e) {
                StaticDestruction::Registered
            } else {
                StaticDestruction::Trivial
            }
        } else {
            // As codegen: the destruction is manifestly constant-evaluated
            // when the variable is constant-initialized.
            let constant = init == StaticInit::Constant && value.is_some();
            self.static_destruction(holder, ty, value, constant)
        };
        StaticInitRecord {
            fact: StaticInitFact {
                init,
                late: false,
                destruction: Some(destruction),
                plain: self.static_plain(holder, init, value, plain),
            },
            value: if init == StaticInit::Constant { value } else { None },
            rejected,
        }
    }

    /// The destruction kind of variable `v` of type `ty` whose initializer
    /// value is `value` (a constant initializer's).
    fn static_destruction(
        &mut self,
        v: DeclId,
        ty: QualType,
        value: Option<ConstValueId>,
        const_context: bool,
    ) -> StaticDestruction {
        if self.ast.types.is_reference(ty) || !self.ast.needs_destruction(ty) {
            StaticDestruction::Trivial
        } else if !self.ast.is_dtor_final(v)
            && self.has_constant_destruction(v, value, const_context)
        {
            StaticDestruction::Constant
        } else {
            StaticDestruction::Registered
        }
    }

    /// Whether `d` is declared in a function body (a static local).
    fn is_local_var(&self, d: DeclId) -> bool {
        let mut c = self.ast.decls.get(d).ctx();
        while let Some(x) = c {
            match self.ast.decls.get(x).kind() {
                k if k.is_function() => return true,
                DeclKind::TranslationUnit | DeclKind::Namespace => return false,
                _ => c = self.ast.decls.get(x).ctx(),
            }
        }
        false
    }

    /// Whether code generation folds initializer `e` of a variable of type
    /// `ty` again when it is not constant: a scalar or an initializer list
    /// (spec/ast.md §25.1).
    fn folds_again(&self, ty: QualType, e: ExprId) -> bool {
        self.is_fold_scalar(ty) || self.ast.exprs.get(e).kind() == ExprKind::InitListExpr
    }

    /// Whether code generation folds an initializer of type `ty` again
    /// when it is not constant (`kiln_codegen` `fold::is_scalar`):
    /// arithmetic, enumeration, pointer, pointer to member or vector.
    fn is_fold_scalar(&self, ty: QualType) -> bool {
        matches!(
            self.ast.types.canonical_view(ty),
            TypeView::Builtin(_)
                | TypeView::BitInt { .. }
                | TypeView::Pointer(_)
                | TypeView::MemberPointer { .. }
                | TypeView::Enum(_)
                | TypeView::Vector { .. }
        )
    }

    /// Whether initializer `e` of a reference binds a static or thread
    /// temporary ([class.temporary]/6) that has a non-trivial destructor
    /// and no constant value: its dynamic initialization registers that
    /// destructor (`kiln_codegen` `register_temporary_dtor`).
    fn extends_destroyed_temporary(&self, e: ExprId) -> bool {
        let ast = &self.ast;
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            match ast.exprs.get(x).kind() {
                ExprKind::LambdaExpr | ExprKind::RequiresExpr => continue,
                ExprKind::MaterializeTemporaryExpr
                    if matches!(
                        ast.exprs.temporary_storage(x),
                        StorageDuration::Static | StorageDuration::Thread
                    ) =>
                {
                    let has_value = ast
                        .exprs
                        .lifetime_extended_temporary(x)
                        .is_some_and(|t| ast.temporary_value(t).is_some());
                    let sub = ExprId::new(ast.exprs.get(x).a());
                    if !has_value && ast.needs_destruction(ast.exprs.get(sub).ty()) {
                        return true;
                    }
                }
                _ => {}
            }
            ast.exprs.children_into(x, &ast.lists, &mut stack);
        }
        false
    }
}
