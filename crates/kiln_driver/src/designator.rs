//! End-of-unit qualified declarator queries.

use kiln_ast::ids::DeclId;

use crate::front_end::FrontEnd;

pub use kiln_parse::{DesignatorError, DesignatorOptions};

/// Returns the first declaration of each entity designated by `text`,
/// in declaration order. `text` is a C++ qualified declarator-id, with
/// an optional parameter clause and member cv/ref qualifiers.
///
/// Query parsing uses a private copy of the finished front end's AST and
/// source manager. The cost of creating that copy is incurred per query.
///
/// # Errors
///
/// See [`DesignatorError`].
pub fn designator_lookup(
    frontend: &FrontEnd<'_, '_>,
    text: &str,
    options: DesignatorOptions,
) -> Result<Vec<DeclId>, DesignatorError> {
    kiln_parse::designator_lookup(
        frontend.ast,
        frontend.sm,
        frontend.target,
        frontend.parse_options,
        text,
        options,
    )
}
