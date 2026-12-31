//! A default argument or member initializer can cause eager instantiation
//! without marking the outer function used. Keep the link to completeness
//! checks made necessary by that work until the pending queue is drained.

use kiln_ast::DeclId;
use kiln_source::{Loc, fx::FxHashMap};

use super::pending::PendingInst;
use crate::Sema;

#[derive(Debug, Default)]
struct Window {
    definitions: Vec<DeclId>,
    checks: Vec<DeclId>,
}

#[derive(Debug, kiln_snap::Snap)]
struct Check {
    /// The point that required the outer definition in the default.
    request: Loc,
    required: bool,
    /// A later item in the drain may still use one of our definitions.
    skipped: Option<PendingInst>,
}

impl Check {
    fn require(&mut self, pending: &mut std::collections::VecDeque<PendingInst>) {
        self.required = true;
        if let Some(p) = self.skipped.take() {
            pending.push_back(p);
        }
    }
}

#[derive(Debug, Default, kiln_snap::Snap)]
pub(super) struct DefaultChecks {
    /// Only open while substituting a body, never at a snapshot boundary.
    #[snap(skip)]
    open: Option<Window>,
    /// Only checks first queued during a window can be omitted.
    rooted: FxHashMap<DeclId, Check>,
    /// Store each group once, even for a deep chain of definitions.
    groups: Vec<Vec<DeclId>>,
    carriers: FxHashMap<DeclId, Vec<usize>>,
}

impl Sema<'_, '_> {
    pub(super) fn instantiate_for_use(&mut self, f: DeclId, loc: Loc) {
        let start = self.inst.default_checks.open.is_none() && self.in_default_arg_uses();
        if start {
            self.inst.default_checks.open = Some(Window::default());
        }
        self.instantiate_function_definition(f, loc);
        if start {
            let state = &mut self.inst.default_checks;
            let Some(mut window) = state.open.take() else { return };
            if window.checks.is_empty() {
                return;
            }
            window.definitions.push(self.ast.first(f));
            window.definitions.sort_unstable();
            window.definitions.dedup();
            window.checks.sort_unstable();
            window.checks.dedup();
            let group = state.groups.len();
            for &d in &window.checks {
                state.rooted.entry(d).or_insert(Check {
                    request: loc,
                    required: false,
                    skipped: None,
                });
            }
            for d in window.definitions {
                state.carriers.entry(d).or_default().push(group);
            }
            state.groups.push(window.checks);
        }
    }

    pub(super) fn note_default_definition(&mut self, f: DeclId) {
        if let Some(w) = &mut self.inst.default_checks.open {
            w.definitions.push(self.ast.first(f));
        }
    }

    pub(super) fn note_check_use(&mut self, f: DeclId, first: bool) {
        let state = &mut self.inst.default_checks;
        if let Some(w) = &mut state.open {
            if first || state.rooted.get(&f).is_some_and(|c| !c.required) {
                w.checks.push(f);
            }
        } else if let Some(check) = state.rooted.get_mut(&f) {
            check.require(&mut self.inst.pending);
        }
    }

    /// The ordinary use of *any* definition made for the default requires
    /// the group. Inside a second default, carry the dependency over instead.
    pub(crate) fn use_default_carrier(&mut self, target: DeclId) {
        let state = &mut self.inst.default_checks;
        if state.carriers.is_empty() {
            return;
        }
        let Some(groups) = state.carriers.get(&self.ast.first(target)) else { return };
        for &i in groups {
            for &d in &state.groups[i] {
                let Some(c) = state.rooted.get_mut(&d) else { continue };
                if let Some(w) = &mut state.open {
                    if !c.required {
                        w.checks.push(d);
                    }
                } else {
                    c.require(&mut self.inst.pending);
                }
            }
        }
    }

    pub(super) fn skip_default_check(&mut self, p: PendingInst) -> bool {
        if !self.inst.default_checks.rooted.get(&p.decl).is_some_and(|c| !c.required)
            || self.ast.definition(p.decl).is_some()
            || !self.constexpr_can_wait(p.decl)
        {
            return false;
        }
        if let Some(c) = self.inst.default_checks.rooted.get_mut(&p.decl) {
            c.skipped = Some(p);
        }
        true
    }

    /// A use from a pending definition can put a skipped check back
    /// on the queue. Publish only those left after the last such use.
    pub(super) fn finish_default_checks(&mut self) {
        let skipped = self
            .inst
            .default_checks
            .rooted
            .iter()
            .filter(|(_, c)| c.skipped.is_some())
            .map(|(&d, _)| self.ast.first(d))
            .collect();
        self.ast.templates.set_skipped_default_checks(skipped);
    }

    pub(super) fn default_check_request(&self, f: DeclId) -> Option<Loc> {
        self.inst.default_checks.rooted.get(&f).map(|c| c.request)
    }
}
