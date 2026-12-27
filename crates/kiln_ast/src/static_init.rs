//! The static-initialization fact of a variable (spec/ast.md §25,
//! WP-3650): opt-in (`-fkiln-static-init-facts`), off by default.
//!
//! For every non-dependent variable of static or thread storage duration
//! with a definition, sema records at the end of the translation unit
//! how the variable is initialized ([basic.start.static],
//! [basic.start.dynamic]) and whether its destruction needs a registered
//! destructor ([basic.start.term], constant destruction [expr.const]/7),
//! as code generation decides both: codegen reads the recorded fact
//! instead of deciding again (`kiln_codegen` `fold::prepass`), so the two
//! agree by construction. The fact, and the value its evaluation gave, live
//! in a side table of the [`crate::Ast`], keyed by the declaration that
//! holds the initializer (else the definition): no declaration changes,
//! and nothing stored has them. Read them with
//! [`crate::Ast::static_init_fact`] and [`crate::Ast::static_init_value`].
//! The value of a temporary whose lifetime such a variable extends is
//! there too ([`crate::Ast::temporary_value`]).

use kiln_source::fx::FxHashMap;

use crate::decl::VarEvalState;
use crate::ids::{ConstValueId, DeclId};
use crate::mem::MemRow;

/// How a variable of static or thread storage duration is initialized.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StaticInit {
    /// Constant-initialized ([basic.start.static]/2): no initializer that
    /// does anything at run time (none at all, a trivial default
    /// constructor, or zero-initialization only), or a constant
    /// initializer ([expr.const]/2). Its value is recorded beside the
    /// fact ([`crate::Ast::static_init_value`]) when it has an
    /// initializer to evaluate.
    ///
    /// `Constant` for a variable defined after a const variable that was
    /// not constant at its own definition is unproven: it depends on
    /// which analyses happen to read the variable first (warning options,
    /// system headers, order, the form of the read); known difference,
    /// WP-5804 (spec/ast.md §25.1).
    Constant,
    /// Not constant-initialized, but initialized statically all the same
    /// ([basic.start.static]/3): a scalar or initializer-list initializer
    /// that folds outside a constant context (clang's
    /// `ConstantEmitter::tryEmitPrivateForVarInit`). Kiln emits no
    /// dynamic initializer; clang does for some of these variables, with
    /// the same final value (spec/ast.md §25.1, known difference 1,
    /// WP-5804), so this is no promise about another compiler.
    EarlyStatic,
    /// Dynamic initialization ([basic.start.dynamic]): an initializer
    /// runs at program start (or on first use, for a static local, or
    /// per thread, for a `thread_local`).
    Dynamic,
    /// Not decided: the initializer was not evaluated, or its evaluation
    /// gave no verdict, for the reason given. Code generation decides on
    /// its own for such a variable.
    NotEvaluated(NotEvaluatedWhy),
}

/// Why a variable's initialization kind was not decided.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum NotEvaluatedWhy {
    /// The declaration is invalid.
    Invalid = 0,
    /// The initializer contains errors.
    InitErrors = 1,
    /// The evaluation exhausted the step budget (`-fconstexpr-steps=`).
    StepLimit = 2,
    /// The evaluation exhausted the call-depth budget
    /// (`-fconstexpr-depth=`).
    DepthLimit = 3,
    /// The evaluation exhausted the abstract-memory budget
    /// (`-fconstexpr-memory=`).
    MemoryLimit = 4,
    /// The native stack was too low to evaluate the initializer.
    Stack = 5,
    /// No longer given: a GNU flexible array member's elements are judged
    /// with the object. The value stays for stored facts.
    FlexibleArrayMember = 6,
    /// A static local whose initializer is not a constant initializer, in
    /// a function with a floating-point environment that a fold must not
    /// assume (`#pragma STDC FENV_ACCESS`, a dynamic rounding mode, or
    /// trapping exceptions, from a pragma or the command line).
    FpEnvironment = 7,
}

/// Whether the end of a variable's lifetime runs code.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StaticDestruction {
    /// No destructor runs: the type is trivially destructible (or a
    /// reference whose initialization extends no temporary that needs
    /// one).
    Trivial,
    /// The type has a non-trivial destructor, but the variable has
    /// constant destruction ([expr.const]/7): no destructor is
    /// registered.
    Constant,
    /// A destructor is registered (`__cxa_atexit`, `__cxa_thread_atexit`
    /// for a `thread_local`): the variable's own, or for a reference that
    /// of a temporary its dynamic initialization extends
    /// ([class.temporary]/6). `[[clang::no_destroy]]` and
    /// `-fno-c++-static-destructors` still suppress the registration in
    /// code generation.
    Registered,
}

/// Why no promise is made that every modelled compiler initializes a
/// variable statically ([`StaticPlain::No`]; spec/ast.md §25.7, WP-5787).
/// When several causes meet, the first in the order of the initializer
/// is named. The closed set of words is [`NotPlain::WORDS`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum NotPlain {
    /// Any cause without a word of its own: the answer in doubt.
    Other = 0,
    /// Integer arithmetic that is not a constant expression
    /// ([expr.pre]/4, [expr.shift]/1): a signed result that does not fit
    /// its type, or a bad shift. A conversion that changes the value, and
    /// unsigned arithmetic that wraps, are [`NotPlain::Other`].
    Overflow = 1,
    /// A floating operation or conversion whose value, the variable's own,
    /// is an infinity or a NaN.
    NonFinite = 2,
    /// Reserved: another compiler's evaluation budget. Never recorded.
    LoopBudget = 3,
    /// Reserved: the initializer asks whether it is constant-evaluated.
    /// Never recorded.
    AsksConstantEvaluated = 4,
    /// The initializer reads a constant whose first declaration has no
    /// initializer and whose definition comes after the variable or its
    /// point of instantiation, or a constant first declared after that
    /// point.
    DependsOnLaterConstant = 5,
    /// A call of a compiler builtin.
    BuiltinCall = 6,
}

/// Whether every modelled compiler initializes a variable statically
/// (spec/ast.md §25.7, WP-5787).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StaticPlain {
    /// The initializer is made only of the forms of the closed list: no
    /// modelled compiler runs code for it at program start or on first
    /// use. Only with [`StaticInit::Constant`]. It speaks for the
    /// initializer alone: [`StaticInitFact::destruction`] says whether a
    /// destructor is registered.
    Yes,
    /// No promise, for the reason given.
    No(NotPlain),
}

/// A variable's recorded static-initialization fact.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StaticInitFact {
    /// How it is initialized.
    pub init: StaticInit,
    /// A mark beside [`StaticInit::Constant`] (false with every other
    /// word): the variable is an instantiation decided at the end of the
    /// unit, and its initializer can reach something declared or defined
    /// after its first point of instantiation ([temp.point]/7), where
    /// another compiler may decide it otherwise. **A reader that asks what
    /// every compiler does takes the variable as undecided**, whatever the
    /// word says; Kiln and clang emit it as the word says. In doubt it is
    /// set (spec/ast.md §25.1, "The limit").
    pub late: bool,
    /// How it is destroyed; `None` when that needs the initializer's value
    /// and its initialization was not decided.
    pub destruction: Option<StaticDestruction>,
    /// Whether every modelled compiler initializes it statically.
    pub plain: StaticPlain,
}

impl NotPlain {
    /// Every reason with its word, in the order of its number.
    pub const WORDS: [(NotPlain, &'static str); 7] = [
        (NotPlain::Other, "other"),
        (NotPlain::Overflow, "overflow"),
        (NotPlain::NonFinite, "non_finite"),
        (NotPlain::LoopBudget, "loop_budget"),
        (NotPlain::AsksConstantEvaluated, "asks_constant_evaluated"),
        (NotPlain::DependsOnLaterConstant, "depends_on_later_constant"),
        (NotPlain::BuiltinCall, "builtin_call"),
    ];

    /// The dump's word.
    pub const fn name(self) -> &'static str {
        Self::WORDS[self as usize].1
    }
}

impl StaticPlain {
    /// The dump's word (`static-plain=<word>`).
    pub const fn name(self) -> &'static str {
        match self {
            StaticPlain::Yes => "yes",
            StaticPlain::No(why) => why.name(),
        }
    }
}

/// What sema recorded of one variable's static initialization, on the
/// declaration that holds the initializer (else the definition).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StaticInitRecord {
    /// How the variable is initialized and destroyed.
    pub fact: StaticInitFact,
    /// The value of a constant initializer. `None` for every other
    /// initialization, and for a constant one with nothing to evaluate (no
    /// initializer, a trivial default construction): zero-initialized.
    pub value: Option<ConstValueId>,
    /// The reliance flags of the evaluation that gave `value`
    /// (`kiln_oven::FoldFlags` bits, below `-fclang-compat=22`; WP-3772),
    /// `0` when clean. Those of a value reused from
    /// [`crate::decl::VarData::eval`] are
    /// [`crate::Ast::var_eval_rejected`]'s.
    pub rejected: u8,
}

impl StaticInitRecord {
    /// What the evaluation behind the record found, as the state a check
    /// would have written into [`crate::decl::VarData::eval`]: the value,
    /// not constant, or not evaluated where there was no verdict.
    pub fn eval_state(&self) -> VarEvalState {
        match (self.value, self.fact.init) {
            (Some(v), _) => VarEvalState::Value(v),
            // Evaluated, and not constant: only the fallback fold is
            // undecided.
            (None, StaticInit::NotEvaluated(NotEvaluatedWhy::FpEnvironment)) => {
                VarEvalState::NotConstant
            }
            (None, StaticInit::NotEvaluated(_)) => VarEvalState::NotEvaluated,
            (None, _) => VarEvalState::NotConstant,
        }
    }
}

/// The side table of the static-initialization facts (spec/ast.md §25.3).
/// Empty unless the unit records them, and in no snapshot and no module
/// image: nothing sema records here changes a declaration.
#[derive(Clone, Default, Debug)]
pub(crate) struct StaticInitRecords {
    /// By the declaration that holds the initializer.
    vars: FxHashMap<DeclId, StaticInitRecord>,
    /// The values the evaluations gave the lifetime-extended temporaries
    /// ([class.temporary]/6), by the temporary's declaration.
    temporaries: FxHashMap<DeclId, ConstValueId>,
    /// Whether a record has reliance flags.
    any_rejected: bool,
    /// The records are being made (`Sema::record_static_init_facts`). Here
    /// and not in sema's state, whose fields' names are part of the
    /// snapshot format.
    pub(crate) recording: bool,
}

impl StaticInitRecords {
    /// The record made on declaration `d` itself.
    pub(crate) fn get(&self, d: DeclId) -> Option<&StaticInitRecord> {
        self.vars.get(&d)
    }

    /// Records `r` on declaration `d`, replacing any recorded before.
    pub(crate) fn set(&mut self, d: DeclId, r: StaticInitRecord) {
        self.any_rejected |= r.rejected != 0;
        self.vars.insert(d, r);
    }

    /// The value recorded for lifetime-extended temporary `t`.
    pub(crate) fn temporary(&self, t: DeclId) -> Option<ConstValueId> {
        self.temporaries.get(&t).copied()
    }

    /// Records the value of lifetime-extended temporary `t` (write-once).
    pub(crate) fn set_temporary(&mut self, t: DeclId, v: ConstValueId) {
        self.temporaries.entry(t).or_insert(v);
    }

    /// Whether a record has reliance flags.
    pub(crate) fn any_rejected(&self) -> bool {
        self.any_rejected
    }

    /// The memory rows, when anything is recorded.
    pub(crate) fn mem_rows(&self) -> impl Iterator<Item = MemRow> {
        let vars =
            (!self.vars.is_empty()).then(|| MemRow::of_map("static_init_records", &self.vars));
        let temporaries = (!self.temporaries.is_empty())
            .then(|| MemRow::of_map("static_init_records.temporaries", &self.temporaries));
        vars.into_iter().chain(temporaries)
    }
}

impl NotEvaluatedWhy {
    /// The dump's word.
    pub const fn name(self) -> &'static str {
        match self {
            NotEvaluatedWhy::Invalid => "invalid",
            NotEvaluatedWhy::InitErrors => "init-errors",
            NotEvaluatedWhy::StepLimit => "step-limit",
            NotEvaluatedWhy::DepthLimit => "depth-limit",
            NotEvaluatedWhy::MemoryLimit => "memory-limit",
            NotEvaluatedWhy::Stack => "stack",
            NotEvaluatedWhy::FlexibleArrayMember => "flexible-array-member",
            NotEvaluatedWhy::FpEnvironment => "fp-environment",
        }
    }
}

impl StaticInit {
    /// The dump's word (`static-init=<word>`).
    pub const fn name(self) -> &'static str {
        match self {
            StaticInit::Constant => "constant",
            StaticInit::EarlyStatic => "early-static",
            StaticInit::Dynamic => "dynamic",
            StaticInit::NotEvaluated(_) => "not-evaluated",
        }
    }
}

impl StaticDestruction {
    /// The dump's word (`static-destroy=<word>`).
    pub const fn name(self) -> &'static str {
        match self {
            StaticDestruction::Trivial => "trivial",
            StaticDestruction::Constant => "constant",
            StaticDestruction::Registered => "registered",
        }
    }
}

impl StaticInitFact {
    /// Whether every modelled compiler initializes the variable
    /// statically: [`StaticInit::Constant`] and [`StaticPlain::Yes`].
    pub fn is_plain(self) -> bool {
        self.init == StaticInit::Constant && self.plain == StaticPlain::Yes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each reason has its own word. Only a constant can be plain.
    #[test]
    fn plain_words() {
        for (i, (w, name)) in NotPlain::WORDS.into_iter().enumerate() {
            assert_eq!(w as usize, i);
            assert_eq!(w.name(), name);
        }
        let f = StaticInitFact {
            init: StaticInit::Constant,
            destruction: None,
            late: false,
            plain: StaticPlain::No(NotPlain::Other),
        };
        assert_eq!(f.plain, StaticPlain::No(NotPlain::Other));
        assert!(!f.is_plain());
        assert!(StaticInitFact { plain: StaticPlain::Yes, ..f }.is_plain());
        let dynamic = StaticInitFact { init: StaticInit::Dynamic, plain: StaticPlain::Yes, ..f };
        assert!(!dynamic.is_plain());
    }
}
