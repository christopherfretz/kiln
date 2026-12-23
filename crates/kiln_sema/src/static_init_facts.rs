//! The static-initialization facts (spec/ast.md §25, WP-3650): with
//! `-fkiln-static-init-facts`, at the end of the translation unit, every
//! non-dependent variable of static or thread storage duration with a
//! definition gets the initialization and destruction kinds code
//! generation gives it, recorded on its `VarData`
//! ([`kiln_ast::decl::DeclArena::set_static_init_fact`]). Code generation
//! then reads them instead of deciding again (`kiln_codegen`
//! `fold::prepass`).
//!
//! Each variable is evaluated at most once: one whose evaluated value is
//! already recorded (a `constexpr` variable, a `const` integral one)
//! keeps it; any other's constant-initialization result is recorded as
//! its evaluated value (spec/ast.md §9.2), as clang's
//! `CheckCompleteVariableDeclaration` caches it.

use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{DeclFlags, DeclKind, TlsKind, VarEvalState};
use kiln_ast::expr::{ExprKind, StorageDuration};
use kiln_ast::modules::UnitKind;
use kiln_ast::static_init::{NotEvaluatedWhy, StaticDestruction, StaticInit, StaticInitFact};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::TypeView;
use kiln_ast::{ConstValueId, DeclId, ExprId, QualType};
use kiln_oven::{FailKind, StaticInitEval};
use kiln_source::fx::FxHashSet;

use crate::Sema;
use crate::modules::ModulePhase;

/// PROTOTYPE (WP-5804): the verdict at the declaration is final.
pub(crate) fn proto_g() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("KILN_WP5804_OFF").is_none());
    *ON
}

/// PROTOTYPE (WP-5804): one line per settled variable.
fn proto_trace() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("KILN_WP5804_TRACE").is_some());
    *ON
}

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
        for d in candidates {
            if !self.static_init_eligible(d) || !done.insert(self.ast.first(d)) {
                continue;
            }
            self.push_explicit_reader(d);
            self.record_static_init_fact(d, fp_env);
            self.pop_explicit_reader();
        }
    }

    /// Whether `d` is a definition of a variable of static or thread
    /// storage duration outside any dependent context, with a
    /// non-dependent type, that has no fact yet.
    fn static_init_eligible(&self, d: DeclId) -> bool {
        let Some(v) = self.ast.decls.var(d) else { return false };
        if !(self.has_static_storage(d) || v.spec.tls() != TlsKind::None)
            || !self.ast.is_var_definition(d)
            || self.ast.static_init_fact(d).is_some()
            || self.ast.described_template(d).is_some()
            || self.ast.decls.get(d).ty().is_none_or(|t| self.is_dependent_type(t))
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
    pub(crate) fn settle_static_init(&mut self, v: DeclId) {
        // C has no dynamic initialization (C23 6.7.11p4).
        if self.ast.lang_c {
            return;
        }
        let Some(d) = self.ast.decls.var(v) else { return };
        let Some(e) = d.init else { return };
        let state = d.eval.state();
        if proto_g()
            && state == VarEvalState::NotEvaluated
            && !self.has_static_storage(v)
            && d.spec.tls() == TlsKind::None
        {
            self.settle_automatic(v, e);
            return;
        }
        if !matches!(state, VarEvalState::NotEvaluated | VarEvalState::NotConstant)
            || !(self.has_static_storage(v) || d.spec.tls() != TlsKind::None)
        {
            self.proto_none(v, "already evaluated");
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
            self.proto_none(v, self.proto_why(v, e));
            return;
        }
        let mut unrecorded = None;
        if state == VarEvalState::NotEvaluated {
            if self.is_literal_initializer(e)
                || self.has_flexible_array_elements(ty, e)
                || !self.static_init_stack_ok(e)
            {
                self.proto_none(v, self.proto_why(v, e));
                return;
            }
            let eval = self.static_init_eval(e, v, self.folds_again(ty, e), false);
            // A value that relied on a rejected behaviour, constant only
            // because code generation does not fold the initializer again:
            // at compat >= 22 nothing holds the flags of a stored value, so
            // it is left to the end of the unit, and a checked fold that
            // reads the variable before reports them.
            match eval {
                // An out-of-range enumeration value: not constant-
                // initialized (WP-3787), folded below.
                StaticInitEval::Constant(_)
                    if proto_g()
                        && self.clang_compat >= 22
                        && self.last_eval_rejected() & kiln_oven::FoldFlags::ENUM_RANGE.bits()
                            != 0 =>
                {
                    self.keep_static_init_eval(
                        v,
                        StaticInitEval::NotConstant(FailKind::NotConstant),
                    );
                }
                StaticInitEval::Constant(c)
                    if self.clang_compat >= 22 && self.last_eval_rejected() != 0 =>
                {
                    unrecorded = Some(c);
                }
                _ => self.keep_static_init_eval(v, eval),
            }
        }
        self.settle_static_destruction(v, ty, unrecorded);
        if !self.ast.decls.var(v).is_some_and(|x| x.eval.state() == VarEvalState::NotConstant) {
            if self.ast.decls.var(v).is_some_and(|x| x.eval.state() == VarEvalState::NotEvaluated) {
                self.proto_none(v, "static rejected value or limit");
            }
            return;
        }
        if proto_g() {
            self.settle_dynamic_init(v, e, ty);
            return;
        }
        match self.emission(v, e, ty) {
            Emission::Declaration => {}
            Emission::BlockEnd if self.vis_namespaces.blocks == 0 => {}
            Emission::BlockEnd => {
                self.vis_namespaces.unemitted.push(v);
                return;
            }
            Emission::UnitEnd => return,
        }
        self.settle_dynamic_init(v, e, ty);
    }

    fn proto_none(&self, v: DeclId, why: &str) {
        if proto_trace() {
            eprintln!("WP5804 noverdict d{} {why}", self.ast.first(v).index());
        }
    }

    fn proto_why(&self, v: DeclId, e: ExprId) -> &'static str {
        let n = self.ast.decls.get(v);
        let ty = n.ty().unwrap_or(QualType::INT);
        let q = self.ast.types.effective_quals(ty);
        if n.has(DeclFlags::INVALID) || self.has_errors_in(e) {
            "invalid"
        } else if n.has(DeclFlags::DEPENDENT_CTX)
            || self.is_dependent_type(ty)
            || self.expr_is_value_dependent(e)
            || self.ast.described_template(v).is_some()
            || self.in_template_pattern(v)
        {
            "template pattern"
        } else if self.is_literal_initializer(e) {
            "literal"
        } else if !self.ast.types.is_reference(ty) && (!q.is_const() || q.is_volatile()) {
            "automatic non-const"
        } else {
            "flexible array or stack"
        }
    }

    fn proto_name(&self, v: DeclId) -> String {
        format!("{} at {:?}", self.name_for_diagnostic(v), self.ast.decls.get(v).loc())
    }

    /// [`Self::settle_static_init`] of an automatic variable that a fold
    /// reads through its initializer: one that does not fold here is never
    /// read so later.
    fn settle_automatic(&mut self, v: DeclId, e: ExprId) {
        let n = self.ast.decls.get(v);
        let Some(ty) = n.ty() else { return };
        let q = self.ast.types.effective_quals(ty);
        let reference = self.ast.types.is_reference(ty);
        if n.has(DeclFlags::INVALID)
            || n.has(DeclFlags::DEPENDENT_CTX)
            || !(reference || q.is_const() && !q.is_volatile())
            || self.is_dependent_type(ty)
            || self.expr_is_value_dependent(e)
            || self.has_errors_in(e)
            || self.is_literal_initializer(e)
            || !self.static_init_stack_ok(e)
            || self.in_template_pattern(v)
        {
            self.proto_none(v, self.proto_why(v, e));
            return;
        }
        // Refused or cut off, it has no verdict: a read evaluates it.
        let folds = match self.automatic_init_folds(e, v, reference) {
            Some(Ok(c)) => {
                // Its value too is that of the declaration.
                let rej = self.last_eval_rejected();
                if (self.clang_compat < 22 || rej == 0) && self.ast.decls.begin_eval(v).is_ok() {
                    self.ast.decls.finish_eval(v, Some(c));
                    self.note_var_eval_rejected(v, rej);
                } else {
                    self.proto_none(v, "automatic rejected value");
                }
                return;
            }
            Some(Err(folds)) => Some(folds),
            None => None,
        };
        match folds {
            None => self.proto_none(v, "automatic refused or limit"),
            Some(true) => self.proto_none(v, "automatic folds"),
            Some(false) => {}
        }
        if folds == Some(false) {
            if proto_trace() {
                eprintln!("WP5804 final {} Automatic", self.proto_name(v));
            }
            self.ast.decls.set_init_final(v);
        }
    }

    /// Whether `e` is a scalar literal, signed or converted: nothing
    /// declared later changes its answer, so it is left to the end of the
    /// unit.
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
        let var = v;
        // A `const` object of any type is read by later folds
        // (spec/oven.md "Lax folds"), so it is final only without a value.
        let folds = if self.ast.types.is_reference(ty) {
            proto_g() && self.folds_reference(e, v)
        } else {
            let v = (self.folds_again(ty, e) || self.ast.types.effective_quals(ty).is_const())
                .then(|| self.fold_static_fallback(e))
                .flatten();
            if proto_g()
                && let Some(v) = v
            {
                kiln_ast::decl::proto_folded::set(self.ast.first(var), v);
            }
            v.is_some()
        };
        if folds {
            self.proto_none(v, "early static");
        } else if self.awaits_array_bound(e) {
            self.proto_none(v, "unknown bound");
        } else {
            if proto_trace() {
                let at = self.emission(v, e, ty);
                eprintln!("WP5804 final {} {at:?}", self.proto_name(v));
            }
            self.ast.decls.set_init_final(v);
        }
    }

    /// Decides the destruction of static or thread storage variable `v` of
    /// type `ty`, whose initialization is decided, at its declaration
    /// (clang `Sema::FinalizeVarWithDestructor`): a destructor defined
    /// later does not make it constant destruction.
    fn settle_static_destruction(
        &mut self,
        v: DeclId,
        ty: QualType,
        unrecorded: Option<ConstValueId>,
    ) {
        if self.ast.types.is_reference(ty) || !self.ast.needs_destruction(ty) {
            return;
        }
        let value = match self.ast.decls.var(v).map(|x| x.eval.state()) {
            Some(VarEvalState::Value(c)) => Some(c),
            Some(VarEvalState::NotConstant) => None,
            _ if unrecorded.is_some() => unrecorded,
            _ => return,
        };
        if !self.has_constant_destruction(v, value, value.is_some()) {
            self.ast.decls.set_dtor_final(v);
        }
    }

    /// Whether initializer `e`, which makes no call, names an array still of
    /// unknown bound. clang folds arithmetic on such an array; kiln only
    /// where its definition is seen (WP-4443), so the fold at the end of
    /// the unit decides.
    fn awaits_array_bound(&self, e: ExprId) -> bool {
        let ast = &self.ast;
        let (mut stack, mut found) = (vec![e], false);
        while let Some(x) = stack.pop() {
            let n = ast.exprs.get(x);
            match n.kind() {
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::LambdaExpr => return false,
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    found |=
                        matches!(ast.types.canonical_view(n.ty()), TypeView::IncompleteArray(_));
                }
                _ => {}
            }
            ast.exprs.children_into(x, &ast.lists, &mut stack);
        }
        found
    }

    /// Records `eval`, the constant-initialization result of variable `v`,
    /// as its evaluated value; a resource limit gives no verdict.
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
            ) if !proto_g() || std::env::var_os("KILN_WP5804_LIMIT_OPEN").is_some() => {
                self.ast.decls.abort_eval(v);
            }
            _ => self.ast.decls.finish_eval(v, None),
        }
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
        if self.is_local_var(v) {
            let mut c = self.ast.decls.get(v).ctx();
            while let Some(x) = c {
                let n = self.ast.decls.get(x);
                if n.kind().is_function()
                    && em.discardable_fn(x)
                    && (em.is_implicit_instantiation(x) || !em.retained(x))
                {
                    return Emission::UnitEnd;
                }
                c = n.ctx();
            }
            return Emission::BlockEnd;
        }
        let required = !em.discardable_var(v)
            || self.ast.inherited_attr(v, AttrKind::USED).is_some()
            || (!self.ast.types.is_reference(ty)
                && self.ast.needs_destruction(ty)
                && !self.has_constant_destruction(v, None, false));
        // The failed evaluation is kept, but an aggregate's initializer list
        // is folded element by element without it (`ConstExprEmitter`).
        let by_element = self.ast.exprs.get(e).kind() == ExprKind::InitListExpr
            && (self.ast.types.as_record(ty).is_some() || self.ast.types.is_array(ty));
        if !required {
            let em = Emit::new(&self.ast, EmissionOpts { clang_compat, ..EmissionOpts::default() });
            if !em.may_have_side_effects(e) {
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

    /// Whether variable `v` is an instantiation, not written in the source:
    /// a variable template specialization or a static data member of a class
    /// template specialization that is not an explicit specialization.
    fn is_instantiated_var(&self, v: DeclId) -> bool {
        let kind = match self.ast.spec_info(v) {
            Some((_, i)) => Some(i.kind),
            None => self.ast.member_spec_info(self.ast.first(v)).map(|(_, i)| i.kind),
        };
        kind.is_some_and(|k| k != SpecKind::ExplicitSpecialization)
    }

    /// Records the fact of definition `d` on the declaration holding its
    /// initializer (else on `d`).
    fn record_static_init_fact(&mut self, d: DeclId, fp_env: bool) {
        let holder = std::iter::once(d)
            .chain(self.ast.redecls_of(d))
            .find(|&r| self.ast.decls.var(r).is_some_and(|v| v.init.is_some()))
            .unwrap_or(d);
        let init = self.ast.decls.var(holder).and_then(|v| v.init);
        let ty = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
        let invalid = [d, holder].iter().any(|&x| self.ast.decls.get(x).has(DeclFlags::INVALID));
        let fact = if invalid {
            StaticInitFact {
                init: StaticInit::NotEvaluated(NotEvaluatedWhy::Invalid),
                destruction: None,
            }
        } else {
            match init {
                Some(e) if self.expr_is_value_dependent(e) => return,
                Some(e) => self.static_init_fact_of(d, holder, e, ty, fp_env),
                // Zero-initialization only ([basic.start.static]/2).
                None => StaticInitFact {
                    init: StaticInit::Constant,
                    destruction: Some(self.static_destruction(holder, ty, None, true)),
                },
            }
        };
        self.ast.decls.set_static_init_fact(holder, fact);
    }

    /// The fact of variable `d` (definition) whose initializer `e` is held
    /// by `holder`.
    fn static_init_fact_of(
        &mut self,
        d: DeclId,
        holder: DeclId,
        e: ExprId,
        ty: QualType,
        fp_env: bool,
    ) -> StaticInitFact {
        let not_evaluated =
            |why| StaticInitFact { init: StaticInit::NotEvaluated(why), destruction: None };
        if self.has_errors_in(e) {
            return not_evaluated(NotEvaluatedWhy::InitErrors);
        }
        if self.has_flexible_array_elements(ty, e) {
            return not_evaluated(NotEvaluatedWhy::FlexibleArrayMember);
        }
        // Code generation's fallback fold (spec/ast.md §25.1): a scalar
        // or initializer-list initializer, not in a static local under a
        // dynamic FP environment.
        let static_local = self.is_local_var(d);
        let refolds = self.folds_again(ty, e);
        let eval = match self.ast.decls.var(holder).map(|v| v.eval.state()) {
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
                let fallback =
                    refolds && !(static_local && fp_env) && !self.ast.is_init_final(holder);
                match fallback.then(|| self.fold_static_fallback(e)).flatten() {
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
                let fallback = refolds && !(static_local && fp_env);
                let eval = self.static_init_eval(e, holder, refolds, fallback);
                self.keep_static_init_eval(holder, eval);
                eval
            }
        };
        let trivial = self.ast.is_trivial_default_construction(e);
        let (init, value) = match eval {
            StaticInitEval::Constant(v) => (StaticInit::Constant, Some(v)),
            // A trivial default constructor does nothing: the object is
            // zero-initialized ([basic.start.static]/2).
            _ if trivial => (StaticInit::Constant, None),
            StaticInitEval::Folded(_) => (StaticInit::EarlyStatic, None),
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
            self.static_destruction(holder, ty, value, value.is_some())
        };
        StaticInitFact { init, destruction: Some(destruction) }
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

    /// GNU: whether initializer list `e` of a variable of class type `ty`
    /// may give its flexible array member elements (code generation folds
    /// those apart from the object).
    fn has_flexible_array_elements(&self, ty: QualType, e: ExprId) -> bool {
        if self.ast.exprs.get(e).kind() != ExprKind::InitListExpr {
            return false;
        }
        let Some(def) = self.ast.types.as_record(ty).and_then(|r| self.ast.definition(r)) else {
            return false;
        };
        self.ast
            .decls
            .members(def)
            .filter(|&m| self.ast.decls.get(m).kind() == DeclKind::Field)
            .any(|m| {
                self.ast.decls.get(m).ty().is_some_and(|t| {
                    matches!(self.ast.types.canonical_view(t), TypeView::IncompleteArray(_))
                })
            })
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
                        .and_then(|t| ast.decls.lifetime_extended(t))
                        .is_some_and(|l| l.value.is_some());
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
