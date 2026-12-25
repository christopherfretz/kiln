//! The debug-only audit of builtin type-trait read sets (spec/ast.md
//! §18.14.11, WP-5055 §3.5).
//!
//! While a trait evaluation runs under written-reference verification,
//! [`crate::Ast::definition`] logs every class (record) declaration whose
//! definition is looked up, except under an entity extent opened inside
//! the evaluation (that extent accounts for what it reads). At the end of
//! the evaluation sema checks each logged class against the read set the
//! evaluation recorded. Lookups that do not read a class's contents
//! (forming a template-id, attribution hints, the written-reference route
//! and decl-extent digest bookkeeping) run under
//! [`crate::ast::audit_quiet`] and are not logged. The log is thread-local,
//! transient, and compiled only into builds with debug assertions: release
//! builds have no hook.
//!
//! A second log is kept for each open key scope and extent (WP-5834): every
//! class whose definition a certified key looked up has to pass the one gate
//! that adds the key's edge to it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::Location;

use crate::ids::DeclId;

#[derive(Default)]
struct Audit {
    /// Open audited evaluations: the log length and the suppression at
    /// their start.
    marks: Vec<(usize, bool)>,
    /// Whether an extent opened inside the innermost audited evaluation
    /// is open.
    suppressed: bool,
    /// Open [`crate::ast::AuditQuiet`] guards.
    quiet: u32,
    log: Vec<DeclId>,
    /// The open holders of written-reference reads, innermost last, each with
    /// its lookups.
    holders: Vec<HolderReads>,
}

impl Audit {
    /// The holder that what is read now belongs to.
    fn holder(&mut self) -> Option<&mut HolderReads> {
        self.holders.iter_mut().rfind(|h| !h.suspended)
    }
}

thread_local! {
    static AUDIT: RefCell<Audit> = RefCell::new(Audit::default());
}

/// Logs record declaration `d`, whose definition was looked up at `at` in
/// kiln's source.
pub(crate) fn note(d: DeclId, at: &'static Location<'static>) {
    AUDIT.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return };
        if a.quiet != 0 {
            return;
        }
        if !a.marks.is_empty() && !a.suppressed {
            a.log.push(d);
        }
        if let Some(h) = a.holder() {
            let _ = h.lookups.entry(d).or_insert(at);
        }
    });
}

/// Each class whose definition a holder looked up, and where in kiln's source
/// it did so first (spec/ast.md §18.14.11, WP-5834).
pub type Lookups = BTreeMap<DeclId, &'static Location<'static>>;

/// What names a holder of written-reference reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// A key's scope, by its serial number.
    Key(u32),
    /// The extent of a declaration, by its serial number.
    Extent(u32),
    /// The definition of a function or a variable made on demand, by the depth
    /// of its frame. Until an extent or a scope of its own opens it keeps no
    /// record, and what it reads is not the holder's around it (rule X2).
    OnDemand(usize),
}

/// What a holder did while it was the innermost one.
#[derive(Debug, Default)]
pub struct HolderReads {
    /// The definitions looked up.
    pub lookups: Lookups,
    /// The classes that passed the gate, as first declarations.
    pub gated: BTreeSet<DeclId>,
    /// The entity an extent belongs to (a first declaration).
    pub entity: Option<DeclId>,
    holder: Option<Holder>,
    /// The scope is not on the instantiation stack now ([`suspend_holder`]).
    suspended: bool,
}

/// Holder `holder` opens: the lookups from here on are its own.
pub fn open_holder(holder: Holder, entity: Option<DeclId>) {
    let opened = HolderReads { entity, holder: Some(holder), ..HolderReads::default() };
    AUDIT.with(|a| a.borrow_mut().holders.push(opened));
}

/// An on-demand definition starts in the frame at `depth`; nothing to keep
/// when no holder is open around it.
pub fn open_on_demand(depth: usize) {
    if AUDIT.with(|a| !a.borrow().holders.is_empty()) {
        open_holder(Holder::OnDemand(depth), None);
    }
}

/// Takes holder `holder` off the instantiation stack (`true`) or puts it back.
/// A deduction's scope is on it for each step that substitutes; what the steps
/// between read (the conversion of a call's argument) is no part of its key,
/// which does not name the arguments, and belongs to the holder around it.
pub fn suspend_holder(holder: Holder, off: bool) {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        if let Some(h) = a.holders.iter_mut().rfind(|h| h.holder == Some(holder)) {
            h.suspended = off;
        }
    });
}

/// A read of class `first` (a first declaration) passed the gate, and its edge
/// goes to holder `to`; `None`: to the innermost one.
pub fn note_gate(first: DeclId, to: Option<Holder>) {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        let holder = match to {
            Some(to) => a.holders.iter_mut().rfind(|h| h.holder == Some(to)),
            None => a.holder(),
        };
        if let Some(h) = holder {
            let _ = h.gated.insert(first);
        }
    });
}

/// Holder `holder` closes: what it read. Empty when it was not opened.
pub fn close_holder(holder: Holder) -> HolderReads {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        let at = a.holders.iter().rposition(|x| x.holder == Some(holder));
        at.map(|i| a.holders.remove(i)).unwrap_or_default()
    })
}

/// Hands `reads` to the innermost open holder.
pub fn pass_to_holder(reads: HolderReads) {
    AUDIT.with(|a| {
        if let Some(to) = a.borrow_mut().holder() {
            to.gated.extend(reads.gated);
            for (d, at) in reads.lookups {
                let _ = to.lookups.entry(d).or_insert(at);
            }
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

/// Opens (`true`) or closes a quiet section (nests).
pub fn quiet(on: bool) {
    AUDIT.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut() {
            a.quiet = if on { a.quiet + 1 } else { a.quiet.saturating_sub(1) };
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
