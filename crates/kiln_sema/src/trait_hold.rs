//! Errors a type trait meets while a template is being defined (WP-5832).
//!
//! A trait over types that do not depend on a template parameter is
//! evaluated where the template is defined, and `__is_nothrow_*` needs the
//! exception specification of each implicit member its operation calls
//! ([except.spec]/13). Computing one can instantiate a
//! *noexcept-specifier* or a default member initializer
//! ([temp.inst]/16, [except.spec]/7.3) that is ill-formed. That is no part
//! of the trait's immediate context, so the program is ill-formed; but
//! while the template has no instantiation no diagnostic is required
//! ([temp.res.general]/6), and g++ gives none. Such an error is *held*:
//!
//! - it does not print here, and each step of the computation it was met in
//!   (an instantiated *noexcept-specifier* or default member initializer,
//!   an implicit exception specification, the definition of an implicit
//!   member that an initializer needs) is put back as that step ends
//!   ([`Sema::end_trait_step`]), so nothing formed later reads its result
//!   (a function or vtable the step used stays used, WP-6458)
//!   and the next use computes and diagnoses it again;
//! - the rest of the computation is not run
//!   ([`Sema::trait_computation_void`]);
//! - the trait is left value-dependent, without a value, and the
//!   instantiation evaluates it again outside a template definition, where
//!   the error prints.
//!
//! Only errors of that computation are held. An error of the operation
//! itself (an incomplete operand, or the *noexcept-specifier* of a
//! function the operation names) prints at once, and so does one under
//! anything else that is substituted or instantiated on the way (a class or
//! variable template, a function template's signature, a concept, a
//! *lambda-expression*): those outlive the trait and would keep what they
//! read.

use kiln_ast::DeclId;
use kiln_diag::{Diag, Severity};

use crate::Sema;
use crate::class::SynthKind;
use crate::lambda::ProbeEntry;
use crate::subst_failed::Pending;
use crate::templ::stack::FrameKind;

/// A trait evaluation whose errors are held (module doc).
#[derive(Debug)]
pub(crate) struct TraitHold {
    /// The instantiation frames open when it began.
    frames: usize,
    /// The synthesis contexts open when it began.
    synth: usize,
    /// The diagnostic capture open when it began; a later one goes first.
    capture: Option<u32>,
    /// Whether an error was held.
    held: bool,
    /// The declarations made invalid under it ([`crate::subst_failed`]).
    pub(crate) pending: Vec<Pending>,
}

/// A step of a computation, begun by [`Sema::begin_trait_step`].
#[derive(Debug)]
#[must_use = "a step ends with `end_trait_step`"]
pub(crate) struct TraitStep {
    /// Whether an error was held before it.
    held: bool,
    /// Whether a trait hold was open.
    open: bool,
    /// The enclosing journal of closure numbers, when `open`.
    numbers: Option<Vec<ProbeEntry>>,
}

impl Sema<'_, '_> {
    /// Runs `f`, the evaluation of a trait, holding its errors when a
    /// template is being defined; true when one was held and `f`'s answer
    /// is void.
    pub(crate) fn holding_trait_errors<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> (R, bool) {
        if !self.in_template() || self.subst_ledger.borrow().trait_hold.is_some() {
            return (f(self), false);
        }
        self.subst_ledger.get_mut().trait_hold = Some(TraitHold {
            frames: self.inst.stack.len(),
            synth: self.synth.len(),
            capture: self.diag_capture.get_mut().as_ref().map(|c| c.serial),
            held: false,
            pending: Vec::new(),
        });
        let r = f(self);
        let Some(hold) = self.subst_ledger.get_mut().trait_hold.take() else { return (r, false) };
        if !hold.held {
            self.file_pending(hold.pending);
            return (r, false);
        }
        // What stays invalid failed silently, which `subst_failed` wants
        // to know. That is a declaration local to what was thrown away (a
        // parameter of a discarded closure); whatever a later use can name
        // is valid again since its step ended.
        let silent = hold.pending.into_iter().filter(|p| self.is_invalid_decl(p.decl));
        self.subst_ledger.borrow_mut().confirmed.extend(silent);
        (r, true)
    }

    /// Begins a step of an exception specification's computation.
    pub(crate) fn begin_trait_step(&mut self) -> TraitStep {
        let open = self.subst_ledger.get_mut().trait_hold.as_ref().map(|h| h.held);
        TraitStep {
            held: open == Some(true),
            open: open.is_some(),
            numbers: if open.is_some() { self.lambda_mangle.begin_probe() } else { None },
        }
    }

    /// Ends `step`, whose closures are numbered in `ctx`: true when an
    /// error was held during it, so that the caller puts back what it
    /// computed. Its closures' numbers are given again then. A step begun
    /// after the held error stands: the hold does not reach it (in a
    /// function's body, say), or its caller would not have begun it.
    pub(crate) fn end_trait_step(&mut self, step: TraitStep, ctx: Option<DeclId>) -> bool {
        if !step.open {
            return false;
        }
        let void = !step.held && self.trait_error_held();
        self.lambda_mangle.end_probe_in(step.numbers, ctx.filter(|_| void));
        void
    }

    /// Whether the open trait hold has held an error.
    pub(crate) fn trait_error_held(&self) -> bool {
        self.subst_ledger.borrow().trait_hold.as_ref().is_some_and(|h| h.held)
    }

    /// Whether what would be computed now belongs to a computation that
    /// has failed: no one reads it. Asked before a step begins, where the
    /// trait's own SFINAE context can still be the innermost one.
    pub(crate) fn trait_computation_void(&self) -> bool {
        self.trait_error_held() && self.trait_hold_reaches()
    }

    /// Whether the open trait hold covers an error raised now. One in the
    /// trait's own SFINAE context answers the trait, as in clang, also
    /// within an exception specification's computation: a default member
    /// initializer that is not parsed yet
    /// (`temp.res.general/nothrow-trait-own-context.cpp`).
    pub(crate) fn trait_hold_covers(&self) -> bool {
        !self.sfinae_traps() && self.trait_hold_reaches()
    }

    /// Whether the open trait hold is in the computation of an implicit
    /// exception specification of which each open step can be put back.
    fn trait_hold_reaches(&self) -> bool {
        let l = self.subst_ledger.borrow();
        let Some(h) = &l.trait_hold else { return false };
        // A capture opened since keeps its errors: whoever opened it
        // decides about them. No program is known to raise one there with
        // no frame of another kind open, which the test below refuses.
        let captured = self
            .diag_capture
            .borrow()
            .as_ref()
            .is_some_and(|c| Some(c.serial) != h.capture && self.capture_holds(c));
        // Only a computation begun by the trait counts, not one that needed
        // the template which holds the trait (a generic lambda in a default
        // member initializer): that one's result is not the trait's.
        let Some(first) =
            self.synth.iter().skip(h.synth).find(|c| c.kind == SynthKind::ExceptionSpec)
        else {
            return false;
        };
        // The frames of the hold's own surroundings stay, whatever they are.
        !captured
            && self.inst.stack.frames.iter().enumerate().skip(h.frames).all(|(i, f)| {
                matches!(f.kind, FrameKind::ExceptionSpec | FrameKind::Nsdmi)
                    || (i < first.inst_depth && f.sfinae == Some(true))
            })
    }

    /// Holds `d` when it is an error the open trait hold covers, or a
    /// warning after one.
    pub(crate) fn hold_trait_error(&self, d: &Diag) -> bool {
        if !self.trait_hold_covers() {
            return false;
        }
        let error = d.id().is_some_and(|id| self.diags.severity_at(id, d.loc()) >= Severity::Error);
        match self.subst_ledger.borrow_mut().trait_hold.as_mut() {
            Some(h) => {
                h.held |= error;
                h.held
            }
            None => false,
        }
    }
}
