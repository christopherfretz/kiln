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
//! - nothing is printed, and what the failed computation changed is undone
//!   ([`HeldStep`]), so the next use computes and diagnoses it again;
//! - the trait is left value-dependent, without a value, and the
//!   instantiation evaluates it again outside a template definition, where
//!   the error prints.
//!
//! Only errors of that computation are held. An error of the operation
//! itself (an incomplete operand, or the *noexcept-specifier* of a
//! function the operation names) prints at once, and so does one inside a
//! further instantiation (a class or function template the specifier
//! names), which could not be undone.

use kiln_ast::decl::SubstFailedKind;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, Severity};

use crate::Sema;
use crate::class::SynthKind;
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
    /// What was computed since the first held error, in order.
    steps: Vec<HeldStep>,
    /// The declarations made invalid under it ([`crate::subst_failed`]).
    pub(crate) pending: Vec<Pending>,
}

/// A step of a computation that failed, to be undone.
#[derive(Clone, Copy, Debug)]
pub(crate) enum HeldStep {
    /// The *noexcept-specifier* of `f` was instantiated from `pattern`'s.
    Uninstantiated { f: DeclId, pattern: DeclId },
    /// The exception specification of `decl`, of type `ty`, was resolved.
    Type { decl: DeclId, ty: QualType },
    /// The default member initializer of `field` of specialization `spec`
    /// was instantiated from `init` and failed.
    Nsdmi { field: DeclId, spec: DeclId, init: ExprId },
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
            steps: Vec::new(),
            pending: Vec::new(),
        });
        let r = f(self);
        let Some(hold) = self.subst_ledger.get_mut().trait_hold.take() else { return (r, false) };
        if !hold.held {
            self.file_pending(hold.pending);
            return (r, false);
        }
        for step in hold.steps.into_iter().rev() {
            self.undo_held_step(step);
        }
        // What stays invalid failed silently.
        let silent = hold.pending.into_iter().filter(|p| self.is_invalid_decl(p.decl));
        self.subst_ledger.borrow_mut().confirmed.extend(silent);
        (r, true)
    }

    fn undo_held_step(&mut self, step: HeldStep) {
        match step {
            HeldStep::Uninstantiated { f, pattern } => {
                let _ = self.uninstantiated_exc.insert(f, pattern);
            }
            HeldStep::Type { decl, ty } => {
                self.ast.decls.set_ty(decl, ty);
                if let Some(spec) = self.ast.decls.function(decl).map(|x| x.spec)
                    && spec.exc_spec_computed()
                {
                    self.ast.decls.respecify_function(decl, spec.with_exc_spec_computed(false));
                }
            }
            HeldStep::Nsdmi { field, spec, init } => {
                let _ = self.inst.deferred_nsdmis.insert(field, (spec, Some(init)));
                self.clear_silent_failure(field, SubstFailedKind::OtherTrapped);
            }
        }
    }

    /// Notes `step` when an error is held: it may rest on what failed.
    pub(crate) fn note_held_step(&self, step: HeldStep) {
        if let Some(h) = self.subst_ledger.borrow_mut().trait_hold.as_mut()
            && h.held
        {
            h.steps.push(step);
        }
    }

    /// Whether the open trait hold covers an error raised now: it belongs
    /// to the computation of an implicit exception specification, and all
    /// that is being instantiated for it can be undone.
    pub(crate) fn trait_hold_covers(&self) -> bool {
        let l = self.subst_ledger.borrow();
        let Some(h) = &l.trait_hold else { return false };
        let captured = self
            .diag_capture
            .borrow()
            .as_ref()
            .is_some_and(|c| Some(c.serial) != h.capture && self.capture_holds(c));
        !captured
            && !self.sfinae_traps()
            && self.synth.iter().skip(h.synth).any(|c| c.kind == SynthKind::ExceptionSpec)
            && self.inst.stack.frames.iter().skip(h.frames).all(|f| {
                f.sfinae == Some(true)
                    || matches!(f.kind, FrameKind::ExceptionSpec | FrameKind::Nsdmi)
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
