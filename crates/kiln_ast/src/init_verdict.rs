//! What sema decided about a variable's initializer where it is declared
//! (spec/ast.md §29.8; WP-5606): whether it is a constant initializer
//! with only what is defined and complete there. The verdict is the one
//! recorded in [`crate::decl::VarData::eval`]; nothing is evaluated here.

use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, VarEvalState};
use crate::ids::DeclId;

/// The verdict on a variable's initializer ([`Ast::init_verdict`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InitVerdict {
    /// The variable is (part of) a template's pattern, which has no
    /// verdict: each instantiation has its own, and they can differ.
    Pattern,
    /// Nothing is recorded: the variable has no initializer, is of a kind
    /// no verdict is taken for (an automatic `const double`, a static one
    /// with a scalar literal), or its evaluation gave none.
    None,
    /// The initializer was not constant at the declaration, whatever is
    /// defined later in the unit.
    NotConstant,
    /// The initializer was constant at the declaration.
    Constant,
}

impl InitVerdict {
    /// The word the dump prints (`-fdump-ast=verdicts`).
    pub const fn name(self) -> &'static str {
        match self {
            InitVerdict::Pattern => "pattern",
            InitVerdict::None => "none",
            InitVerdict::NotConstant => "not-constant",
            InitVerdict::Constant => "constant",
        }
    }
}

impl Ast {
    /// The verdict on the initializer of variable `d` (any of its
    /// declarations): decided where the initializing declaration is, for
    /// an instantiation when its initializer is instantiated, and never
    /// revised by a later definition. `None` when `d` is not a variable
    /// (a parameter, a structured binding: ask its holding variable or
    /// its decomposition). An instantiation never answers from its
    /// pattern, and a pattern never from its own `eval`.
    pub fn init_verdict(&self, d: DeclId) -> Option<InitVerdict> {
        self.decls.var(d)?;
        if self.is_in_template_pattern(d) {
            return Some(InitVerdict::Pattern);
        }
        let holder = self
            .redecls_of(d)
            .filter_map(|r| self.decls.var(r))
            .find(|v| v.init.is_some())
            .map(|v| v.eval.state());
        Some(match holder {
            Some(VarEvalState::Value(_)) => InitVerdict::Constant,
            Some(VarEvalState::NotConstant) => InitVerdict::NotConstant,
            Some(VarEvalState::NotEvaluated | VarEvalState::Evaluating) | None => InitVerdict::None,
        })
    }

    /// Whether `d` is a template's pattern (a partial specialization's
    /// included) or is declared inside one, at any depth.
    pub fn is_in_template_pattern(&self, d: DeclId) -> bool {
        let mut c = Some(d);
        while let Some(x) = c {
            let n = self.decls.get(x);
            if n.has(DeclFlags::DEPENDENT_CTX)
                || self.described_template(x).is_some()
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
}
