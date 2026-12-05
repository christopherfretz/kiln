//! End-of-unit qualified declarator queries.

use kiln_ast::ids::DeclId;

use crate::front_end::FrontEnd;

pub use kiln_parse::{DesignatorError, DesignatorOptions, DesignatorSession};

/// Returns the first declaration of each entity designated by `text`,
/// in creation order. `text` is a C++ qualified declarator-id, with
/// an optional parameter clause and member cv/ref qualifiers.
///
/// For several lookups against one translation unit, use
/// [`with_designator_session`] to reuse one private copy.
///
/// # Errors
///
/// See [`DesignatorError`].
pub fn designator_lookup(
    frontend: &FrontEnd<'_, '_>,
    text: &str,
    options: DesignatorOptions,
) -> Result<Vec<DeclId>, DesignatorError> {
    with_designator_session(frontend, |session| session.lookup(text, options))?
}

/// Copies the finished front end once and runs `f` with a reusable query
/// session. All query allocations stay in the private copy.
///
/// # Errors
/// See [`DesignatorError`].
pub fn with_designator_session<R>(
    frontend: &FrontEnd<'_, '_>,
    f: impl FnOnce(&mut DesignatorSession<'_, '_>) -> R,
) -> Result<R, DesignatorError> {
    let sema = frontend.sema.ok_or(DesignatorError::ScratchSetup)?;
    kiln_parse::with_designator_session(
        frontend.ast,
        frontend.oven,
        sema,
        frontend.sm,
        frontend.target,
        frontend.parse_options,
        f,
    )
}
