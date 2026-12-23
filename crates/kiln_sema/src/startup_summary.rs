//! The start-up summary of a translation unit (spec/ast.md §25.7,
//! WP-5604), computed at the end of every C++ parse: two conservative bits
//! ([`StartupSummary`]), an instantiated variable whose start-up is not
//! certainly empty, and two or more start-up actions.
//!
//! It reads the verdicts sema took at each variable's declaration
//! ([`Sema::settle_static_init`]) and evaluates nothing: `&self` is the
//! proof that no table, value or diagnostic of the unit depends on it. A
//! variable without a verdict is *undecided*, which counts for both bits.

use kiln_ast::decl::{DeclFlags, DeclKind, VarEvalState};
use kiln_ast::expr::{CastKind, ExprKind, UnaryOp};
use kiln_ast::static_init::StartupSummary;
use kiln_ast::templates::SpecKind;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::fx::FxHashSet;

use crate::Sema;

/// What the start-up of one variable is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Startup {
    /// Constant-initialized, with nothing to destroy at exit.
    Empty,
    /// A dynamic or early static initialization, or a registered
    /// destruction.
    Action,
    /// No verdict.
    Undecided,
}

impl Sema<'_, '_> {
    /// The start-up summary of the finished unit; `None` in C and in a
    /// prefix (a precompiled header: the unit that includes it counts its
    /// variables).
    pub fn startup_summary(&self) -> Option<StartupSummary> {
        if self.ast.lang_c || self.tu_prefix {
            return None;
        }
        let mut out = StartupSummary::default();
        let n = &mut out.counts;
        let mut done = FxHashSet::default();
        for d in self.ast.decls.ids() {
            let x = self.ast.decls.get(d);
            if !matches!(x.kind(), DeclKind::Var | DeclKind::VarTemplateSpecialization)
                || x.has(DeclFlags::DEPENDENT_CTX)
                || !self.static_init_variable(d)
                || self.is_local_var(d)
                || !done.insert(self.ast.first(d))
            {
                continue;
            }
            let instantiated = u32::from(self.is_instantiated_variable(d));
            n.variables += 1;
            n.instantiated += instantiated;
            match self.startup_of(d) {
                Startup::Empty => {}
                Startup::Action => {
                    n.actions += 1;
                    n.actions_instantiated += instantiated;
                }
                Startup::Undecided => {
                    n.undecided += 1;
                    n.undecided_instantiated += instantiated;
                }
            }
        }
        out.forced_by_import = self.ast.modules.units.len() > 1;
        out.instantiated_startup =
            out.forced_by_import || n.actions_instantiated + n.undecided_instantiated > 0;
        out.two_startup_actions = out.forced_by_import || n.actions + n.undecided > 1;
        Some(out)
    }

    /// Whether `d` is instantiated from a template (implicitly or
    /// explicitly): a variable template specialization or a static data
    /// member of a class template specialization that is not an explicit
    /// specialization. An explicit specialization written in a class
    /// template and made again by the instantiation of that class counts.
    fn is_instantiated_variable(&self, d: DeclId) -> bool {
        let first = self.ast.first(d);
        let explicit = |s: Option<SpecKind>| s == Some(SpecKind::ExplicitSpecialization);
        if explicit(self.ast.spec_info(d).map(|(_, i)| i.kind))
            || explicit(self.ast.member_spec_info(first).map(|(_, i)| i.kind))
        {
            return self.ast.class_scope_specialization_pattern(d).is_some();
        }
        self.ast.decls.get(d).kind() == DeclKind::VarTemplateSpecialization
            || self.ast.instantiated_from(d).is_some()
            || self.ast.instantiated_from(first).is_some()
    }

    /// The start-up of definition `d`.
    fn startup_of(&self, d: DeclId) -> Startup {
        let holder = std::iter::once(d)
            .chain(self.ast.redecls_of(d))
            .find(|&r| self.ast.decls.var(r).is_some_and(|v| v.init.is_some()))
            .unwrap_or(d);
        let ty = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
        if [d, holder].iter().any(|&x| self.ast.decls.get(x).has(DeclFlags::INVALID)) {
            return Startup::Undecided;
        }
        let destroyed = !self.ast.types.is_reference(ty) && self.ast.needs_destruction(ty);
        // Without an initializer: zero-initialization only
        // ([basic.start.static]/2), and no verdict on a destruction.
        let Some(e) = self.ast.decls.var(holder).and_then(|v| v.init) else {
            return if destroyed { Startup::Undecided } else { Startup::Empty };
        };
        if self.expr_is_value_dependent(e)
            || self.has_errors_in(e)
            || self.has_flexible_array_elements(ty, e)
        {
            return Startup::Undecided;
        }
        // The destruction is settled with the initialization
        // ([`Sema::settle_static_init`]): not marked, it is constant.
        if self.ast.is_dtor_final(d) {
            return Startup::Action;
        }
        match self.ast.decls.var(holder).map(|v| v.eval.state()) {
            Some(VarEvalState::Value(c))
                if kiln_oven::automatic_referent(&self.ast, c).is_none() =>
            {
                Startup::Empty
            }
            // A trivial default constructor does nothing.
            Some(VarEvalState::NotConstant) if self.ast.is_trivial_default_construction(e) => {
                Startup::Empty
            }
            // Dynamic, or early static: a value folded outside a constant
            // context, which an implementation may as well compute when the
            // program starts ([basic.start.static]/3). Which one does not
            // matter here, so the fold is not run.
            Some(VarEvalState::Value(_) | VarEvalState::NotConstant) => Startup::Action,
            // Sema leaves a scalar literal unevaluated, and what reached a
            // limit of the evaluator.
            Some(VarEvalState::NotEvaluated) if !destroyed && self.is_constant_literal(e) => {
                Startup::Empty
            }
            Some(VarEvalState::NotEvaluated | VarEvalState::Evaluating) | None => {
                Startup::Undecided
            }
        }
    }

    /// Whether `e` is a scalar literal, signed or converted, whose value
    /// certainly is a constant of the type it is converted to. A floating
    /// value converted to an integer type that cannot hold it is none
    /// ([conv.fpint]/1).
    fn is_constant_literal(&self, mut e: ExprId) -> bool {
        let x = &self.ast.exprs;
        loop {
            let operand = match x.get(e).kind() {
                ExprKind::IntegerLiteral
                | ExprKind::FloatingLiteral
                | ExprKind::CharacterLiteral
                | ExprKind::CXXBoolLiteralExpr
                | ExprKind::CXXNullPtrLiteralExpr => return true,
                ExprKind::ParenExpr => true,
                ExprKind::UnaryOperator => matches!(
                    x.unary_op(e),
                    UnaryOp::Plus | UnaryOp::Minus | UnaryOp::Not | UnaryOp::LNot
                ),
                ExprKind::ImplicitCastExpr => match x.cast_kind(e) {
                    CastKind::NoOp
                    | CastKind::NullToPointer
                    | CastKind::NullToMemberPointer
                    | CastKind::PointerToBoolean
                    | CastKind::IntegralCast
                    | CastKind::IntegralToBoolean
                    | CastKind::IntegralToFloating
                    | CastKind::FloatingToBoolean
                    | CastKind::FloatingCast
                    | CastKind::NonAtomicToAtomic => true,
                    CastKind::FloatingToIntegral => {
                        self.float_literal_fits(x.operand(e), x.get(e).ty())
                    }
                    _ => false,
                },
                _ => false,
            };
            if !operand {
                return false;
            }
            e = x.operand(e);
        }
    }
}
