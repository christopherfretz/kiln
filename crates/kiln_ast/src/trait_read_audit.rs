//! The debug-only audit of builtin type-trait read sets (spec/ast.md
//! §18.14.11, WP-5055 §3.5).
//!
//! While a trait evaluation runs under written-reference verification,
//! [`crate::Ast::definition`] logs every class (record) declaration whose
//! definition is looked up, except under an entity extent opened inside
//! the evaluation (that extent accounts for what it reads). At the end of
//! the evaluation sema checks each logged class against the read set the
//! evaluation recorded. The log is thread-local, transient, and compiled
//! only into builds with debug assertions: release builds have no hook.

use std::cell::RefCell;

use crate::ids::DeclId;

#[derive(Default)]
struct Audit {
    /// Open audited evaluations: the log length and the suppression at
    /// their start.
    marks: Vec<(usize, bool)>,
    /// Whether an extent opened inside the innermost audited evaluation
    /// is open.
    suppressed: bool,
    log: Vec<DeclId>,
}

thread_local! {
    static AUDIT: RefCell<Audit> = RefCell::new(Audit::default());
}

/// Logs record declaration `d` (its definition was looked up).
pub(crate) fn note(d: DeclId) {
    AUDIT.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut()
            && !a.marks.is_empty()
            && !a.suppressed
        {
            a.log.push(d);
        }
    });
}

/// Opens an audited evaluation (nested ones see only their own reads).
pub fn arm() {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        let m = (a.log.len(), a.suppressed);
        a.marks.push(m);
        a.suppressed = false;
    });
}

/// Sets whether an extent opened inside the innermost audited
/// evaluation is open (no-op when none is).
pub fn set_suppressed(on: bool) {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        if !a.marks.is_empty() {
            a.suppressed = on;
        }
    });
}

/// Closes the innermost audited evaluation and returns the classes it
/// logged (an inner evaluation's log is checked by that evaluation).
pub fn disarm() -> Vec<DeclId> {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        let Some((len, suppressed)) = a.marks.pop() else { return Vec::new() };
        a.suppressed = suppressed;
        let len = len.min(a.log.len());
        a.log.split_off(len)
    })
}
