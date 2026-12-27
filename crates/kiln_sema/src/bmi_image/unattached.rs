//! The guard for an attribute argument that sema does not keep
//! (`preferred_type`, spec/ast.md §18.8, WP-6602).
//!
//! No type or expression of the unit holds what such an argument names, so
//! nothing leads the image writer to what the argument alone made: a
//! specialization, a member of one, a closure. An importer would then make
//! it itself, with friends and symbol names of its own. The image carries
//! none of it. A unit with an argument that made anything has no image, and
//! its importers replay it.

use crate::Sema;

/// Why such a unit has no declaration image.
pub(super) const ARGUMENT_MADE: &str =
    "a preferred_type argument that creates or completes a declaration";

/// Everything sema had made and scheduled when an argument began
/// ([`Sema::watch_image_argument`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[must_use]
pub struct ArgumentWatch {
    /// Declarations: a specialization that is only named, a closure, an
    /// implicit member.
    decls: usize,
    /// Definitions: of a class, an enumeration or a function, also of one
    /// declared before (a defaulted constructor that a constant needs).
    defined: u32,
    /// Instantiations, substitutions and computed exception
    /// specifications: also those that leave no declaration and no
    /// definition (an alias, an initializer).
    started: u32,
    /// Definitions put off to the end of the unit. (A vtable is put off
    /// only by the definition of a constructor or a destructor.)
    scheduled: usize,
}

impl Sema<'_, '_> {
    fn argument_watch(&self) -> ArgumentWatch {
        ArgumentWatch {
            decls: self.ast.decls.len(),
            defined: self.ast.redecls.defined(),
            started: self.inst.stack.started,
            scheduled: self.inst.pending.len(),
        }
    }

    /// Before the argument of an attribute that sema does not keep is
    /// parsed: what [`Sema::end_image_argument`] compares with. Written
    /// references play no part, so the answer is the same with and without
    /// them.
    pub fn watch_image_argument(&self) -> ArgumentWatch {
        self.argument_watch()
    }

    /// After the argument: when it made or scheduled anything, the main
    /// unit gets no declaration image. The argument of a unit that is
    /// replayed for an import says nothing about the main unit's image.
    pub fn end_image_argument(&mut self, before: ArgumentWatch) {
        if self.argument_watch() != before && !self.replaying_import() {
            self.bmi.argument_made = true;
        }
    }
}
