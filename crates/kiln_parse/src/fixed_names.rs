//! Spellings the front end supplies or interprets specially (spec/ast.md §18.15.2).
//! The tables describe possible lookups, independent of any recorded unit.

mod lookups;
mod meanings;

pub use lookups::{FixedLookup, lookups};
pub use meanings::meanings;

use std::collections::BTreeSet;

use kiln_ast::names::OverloadedOperator as Op;
use kiln_ast::written_refs::TokenLessRole as Role;

use crate::ParseOptions;

/// The direct target of a token-less selection. A built-in fallback need
/// not select a declaration even when a name is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleName {
    /// An identifier supplied by the language.
    Identifier(&'static str),
    /// An operator, including possible rewritten candidates.
    Operator(Op),
    /// A constructor, named by its class.
    Constructor,
    /// A destructor, named by its class.
    Destructor,
    /// A conversion function, named by its target type.
    Conversion,
    /// A built-in conversion or a holder for attempts, with no target name.
    NoName,
}

/// All possible direct names for one role, across language modes.
pub fn role_names(role: Role) -> &'static [RoleName] {
    use RoleName::{Constructor, Conversion, Destructor, Identifier, NoName, Operator};
    match role {
        Role::RangeBegin => &[Identifier("begin")],
        Role::RangeEnd => &[Identifier("end")],
        Role::RangeNe => &[Operator(Op::ExclaimEqual), Operator(Op::EqualEqual)],
        Role::RangeInc => &[Operator(Op::PlusPlus)],
        Role::RangeDeref => &[Operator(Op::Star)],
        Role::TupleSize => &[Identifier("tuple_size")],
        Role::TupleElement => &[Identifier("tuple_element")],
        Role::Get => &[Identifier("get")],
        Role::ConversionFunction => &[Conversion],
        Role::ConvertingCtor | Role::SelectedCtor | Role::ConditionalArm => &[Constructor],
        Role::OperatorNew => &[Operator(Op::New), Operator(Op::ArrayNew)],
        Role::OperatorDelete => &[Operator(Op::Delete), Operator(Op::ArrayDelete)],
        Role::Destructor => &[Destructor],
        Role::AwaitTransform => &[Identifier("await_transform")],
        Role::OperatorCoAwait => &[Operator(Op::Coawait)],
        Role::AwaitReady => &[Identifier("await_ready")],
        Role::AwaitSuspend => &[Identifier("await_suspend")],
        Role::AwaitResume => &[Identifier("await_resume")],
        Role::PromiseGetReturnObject => &[Identifier("get_return_object")],
        Role::PromiseInitialSuspend => &[Identifier("initial_suspend")],
        Role::PromiseFinalSuspend => &[Identifier("final_suspend")],
        Role::PromiseYieldValue => &[Identifier("yield_value")],
        Role::PromiseReturnValue => &[Identifier("return_value")],
        Role::PromiseReturnVoid => &[Identifier("return_void")],
        Role::PromiseUnhandledException => &[Identifier("unhandled_exception")],
        Role::PromiseGetReturnObjectOnAllocFailure => {
            &[Identifier("get_return_object_on_allocation_failure")]
        }
        Role::DefaultedCmpMember => &[
            Operator(Op::EqualEqual),
            Operator(Op::ExclaimEqual),
            Operator(Op::Spaceship),
            Operator(Op::Less),
            Operator(Op::LessEqual),
            Operator(Op::Greater),
            Operator(Op::GreaterEqual),
        ],
        // Trait probes in templ/builtins/traits/{invocable,special,cxx26}.
        Role::TypeQuery => &[
            Operator(Op::Star),
            Operator(Op::EqualEqual),
            Operator(Op::Less),
            Operator(Op::LessEqual),
            Operator(Op::Greater),
            Operator(Op::GreaterEqual),
            Operator(Op::Spaceship),
        ],
        Role::BuiltinConversion
        | Role::DeclInit
        | Role::LambdaCapture
        | Role::DecltypeScope
        | Role::ReturnInit
        | Role::ThrowInit
        | Role::NewInit => &[NoName],
    }
}

/// The role table in discriminant order.
pub fn roles() -> impl Iterator<Item = (Role, &'static [RoleName])> {
    Role::ALL.into_iter().map(|role| (role, role_names(role)))
}

/// Where the front end searches for a fixed spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lookup {
    /// In the global namespace.
    Global,
    /// Within namespace `std`.
    Std,
    /// Within `std::meta`.
    StdMeta,
    /// Within `std::ranges`.
    StdRanges,
    /// Within a class.
    Member,
    /// Within the namespace of a candidate (e.g. corresponding `operator!=`).
    Namespace,
    /// By unqualified lookup, including argument-dependent lookup.
    Unqualified,
}

/// A spelling may have multiple independent meanings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum NameClass {
    /// A language or extension keyword, including builtin trait keywords.
    Keyword,
    /// Another spelling of a punctuator.
    AlternativeToken,
    /// An identifier with special grammar in certain positions.
    ContextualKeyword,
    /// A predefined identifier such as `__func__`.
    PredefinedIdentifier,
    /// A builtin or a recognized library function.
    Builtin,
    /// A macro supplied by the front end.
    PredefinedMacro,
    /// A possible token-less lookup.
    TokenLess(Role),
    /// A lookup by scope, which may also have a token-less role.
    LookedUp(Lookup),
    /// A declaration recognized by its name.
    SpecialDeclaration,
}

/// Classify one exact, case-sensitive spelling. For operators use the part
/// after `operator`, e.g. `new[]`. Pass the unit's parser options.
/// A [prefix entry](FixedLookup::is_prefix) covers the whole family.
pub fn classify(spelling: &str, options: &ParseOptions) -> BTreeSet<NameClass> {
    let mut classes = meanings::classes(spelling, options);
    for (role, names) in roles() {
        if names.iter().any(|name| match name {
            RoleName::Identifier(id) => *id == spelling,
            RoleName::Operator(op) => op.spelling() == spelling,
            _ => false,
        }) {
            classes.insert(NameClass::TokenLess(role));
        }
    }
    classes
}
