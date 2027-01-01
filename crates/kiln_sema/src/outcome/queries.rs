//! The queries whose answer depends on the command line, under the options
//! that code generation gets for it. They are made here and nowhere else in
//! the walker (`xtask/src/outcome_lint.rs`): a site that asked under a
//! default of its own would call two units equal that code generation
//! tells apart.

use kiln_abi::Target;
use kiln_abi::emission::Emit;
use kiln_abi::startup::StaticDestructors;
use kiln_ast::visibility::{Lv, Visibility, VisibilityQuery};
use kiln_ast::{Ast, DeclId};

use super::OutcomeConfig;
use super::stream::{Stream, Written, fact};
use crate::target::target_of;

/// The queries of one unit.
#[derive(Debug)]
pub(super) struct Queries<'a> {
    pub(super) visibility: VisibilityQuery<'a>,
    pub(super) emit: Emit<'a>,
    pub(super) dtors: StaticDestructors,
    pub(super) target: Target,
    /// The clang release followed. `Target` does not hold it.
    pub(super) clang_compat: u32,
}

impl<'a> Queries<'a> {
    pub(super) fn new(ast: &'a Ast, cfg: OutcomeConfig) -> Self {
        let OutcomeConfig {
            literal_table: _,
            reflection_mangling: _,
            node_places: _,
            ordered_pragmas: _,
            visibility,
            emission,
            static_destructors,
        } = cfg;
        Self {
            visibility: VisibilityQuery::new(ast, visibility),
            emit: Emit::new(ast, emission),
            dtors: static_destructors,
            target: target_of(ast),
            clang_compat: emission.clang_compat,
        }
    }

    pub(super) fn ast(&self) -> &'a Ast {
        self.emit.ast()
    }

    /// The value visibility of the declarations `chain` of an entity, in
    /// their order: which of them a symbol takes it from depends on the use,
    /// and a declaration without a definition takes only an explicit one.
    pub(super) fn value_visibility(&self, chain: &[DeclId], out: &mut Stream) {
        write(chain.iter().map(|&d| self.visibility.value_lv(d)), out);
    }

    /// The type visibility of the class or enumeration whose declarations
    /// are `chain`: that of its vtable and its `type_info`.
    pub(super) fn type_visibility(&self, chain: &[DeclId], out: &mut Stream) {
        write(chain.iter().map(|&d| self.visibility.class_lv(d)), out);
    }

    /// An undefined symbol takes its visibility from the declaration that a
    /// use names, and the last use that code generation meets decides. A row
    /// does not say which that is, so it is unknown when the declarations
    /// `chain` give different ones.
    pub(super) fn undefined_visibility(&self, chain: &[DeclId]) -> Written {
        let mut answers = chain.iter().map(|&d| {
            let Lv { vis, explicit } = self.visibility.value_lv(d);
            if explicit { vis } else { Visibility::Default }
        });
        let first = answers.next();
        if answers.all(|v| Some(v) == first) { Ok(()) } else { Err(fact("visibility")) }
    }

    /// The visibility of the symbol of the definition `d`: default for
    /// internal linkage.
    pub(super) fn definition_visibility(&self, d: DeclId, out: &mut Stream) {
        write(std::iter::once(self.visibility.lv(d)), out);
    }
}

/// Writes `answers`, never a visibility without whether it is explicit. A
/// declaration that answers as the one before it adds nothing: a repeated
/// declaration changes no code.
fn write(answers: impl Iterator<Item = Lv>, out: &mut Stream) {
    let mut answers: Vec<Lv> = answers.collect();
    answers.dedup();
    out.u64(answers.len() as u64);
    for Lv { vis, explicit } in answers {
        out.bytes(&[vis as u8, u8::from(explicit)]);
    }
}
