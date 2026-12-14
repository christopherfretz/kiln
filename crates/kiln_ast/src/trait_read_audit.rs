//! Debug-only audits of builtin type-trait and base-list reads
//! (spec/ast.md §18.14.11, WP-5055 and WP-5104).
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

use std::cell::{Cell, RefCell};
use std::panic::Location;

use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::decl::DeclArena;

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
    base_quiet: u32,
    log: Vec<DeclId>,
    base_tees: Vec<BaseReadHolder>,
    base_reads: FxHashMap<(usize, BaseReadHolder), BaseReads>,
}

thread_local! {
    static AUDIT: RefCell<Audit> = RefCell::new(Audit::default());
    static BASE_HOLDER: Cell<Option<BaseReadTargets>> = const { Cell::new(None) };
}

/// Logs record declaration `d` (its definition was looked up).
pub(crate) fn note(d: DeclId) {
    AUDIT.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut()
            && !a.marks.is_empty()
            && !a.suppressed
            && a.quiet == 0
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

/// Opens (`true`) or closes a quiet section (nests).
pub(crate) fn quiet(on: bool) {
    AUDIT.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut() {
            a.quiet = if on { a.quiet + 1 } else { a.quiet.saturating_sub(1) };
        }
    });
}

/// Opens or closes a section quiet only for base-list reads.
pub(crate) fn base_quiet(on: bool) {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        a.base_quiet = if on { a.base_quiet + 1 } else { a.base_quiet - 1 };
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

/// The holder of a base-list read under rule A (spec/ast.md §18.14.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BaseReadHolder {
    Key(u32),
    Extent(u32),
    Attempt(u32, bool),
}

#[derive(Clone, Copy)]
struct BaseReadTargets {
    arena: usize,
    primary: Option<BaseReadHolder>,
    class_extent: Option<DeclId>,
}

/// One raw base-list read and the location of its Rust caller.
#[derive(Clone, Copy, Debug)]
pub struct BaseRead {
    /// The class declaration passed to the base-list reader.
    pub class: DeclId,
    /// Location of the base-list reader in the compiler.
    pub caller: &'static Location<'static>,
    /// The extent the deduction scope read alongside, for the D2 exemption.
    pub class_extent: Option<DeclId>,
}

/// The raw reads of one holder, and the classes for which it queued a
/// base-choice read through rule B or L.
#[derive(Debug, Default)]
pub struct BaseReads {
    pub raw: Vec<BaseRead>,
    pub accounted: FxHashSet<DeclId>,
}

fn arena_id(arena: &DeclArena) -> usize {
    std::ptr::from_ref(arena).addr()
}

/// Selects the current holders after a holder or boundary changes. The
/// arena identity keeps incidental reads of another AST out of its log.
pub fn set_base_read_holders(
    arena: &DeclArena,
    primary: Option<BaseReadHolder>,
    class_extent: Option<DeclId>,
    tees: Vec<BaseReadHolder>,
) {
    BASE_HOLDER.set((primary.is_some() || !tees.is_empty()).then(|| BaseReadTargets {
        arena: arena_id(arena),
        primary,
        class_extent,
    }));
    AUDIT.with(|a| a.borrow_mut().base_tees = tees);
}

/// Records the raw base-specifier-list read (including an empty result).
#[track_caller]
pub(crate) fn note_base_list(arena: &DeclArena, class: DeclId) {
    let Some(targets) = BASE_HOLDER.get() else { return };
    if targets.arena != arena_id(arena) {
        return;
    }
    let read = BaseRead { class, caller: Location::caller(), class_extent: targets.class_extent };
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        if a.quiet == 0 && a.base_quiet == 0 {
            let Audit { base_reads, base_tees, .. } = &mut *a;
            for holder in targets.primary.iter().chain(base_tees.iter()) {
                base_reads.entry((targets.arena, *holder)).or_default().raw.push(read);
            }
        }
    });
}

/// Records the accounting path targeted to this holder. A rule B closure
/// walk is quiet as a raw reader, but its queued reads still count here.
pub fn account_base_read(arena: &DeclArena, holder: BaseReadHolder, class: DeclId) {
    AUDIT.with(|a| {
        let _ = a
            .borrow_mut()
            .base_reads
            .entry((arena_id(arena), holder))
            .or_default()
            .accounted
            .insert(class);
    });
}

/// Removes this holder's evidence at close, before its serial can be reused.
pub fn take_base_reads(arena: &DeclArena, holder: BaseReadHolder) -> Option<BaseReads> {
    AUDIT.with(|a| a.borrow_mut().base_reads.remove(&(arena_id(arena), holder)))
}

/// Clears this translation unit's transient evidence when verification starts
/// or the parser changes verification modes.
pub fn reset_base_reads(arena: &DeclArena) {
    let id = arena_id(arena);
    let active = BASE_HOLDER.get().is_some_and(|targets| targets.arena == id);
    if active {
        BASE_HOLDER.set(None);
    }
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        a.base_reads.retain(|&(owner, _), _| owner != id);
        if active {
            a.base_tees.clear();
        }
    });
}
