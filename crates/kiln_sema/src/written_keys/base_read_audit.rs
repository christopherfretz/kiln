//! Rule A (spec/ast.md §18.14.11): a raw read of a missed base choice
//! must leave evidence at the holder that consumed it.

use kiln_ast::DeclId;
use kiln_ast::trait_read_audit::{
    BaseReadHolder, account_base_read, set_base_read_holders, take_base_reads,
};
use kiln_ast::written_refs::{SubstDelegation, SubstKeyId, SubstKind};
use kiln_source::fx::FxHashSet;

use super::{ChargeTarget, DeducedDefaultAttempt, Extent, ExtentHolder, KeyScope};
use crate::Sema;

#[derive(Debug)]
pub(super) struct Fault {
    class: DeclId,
    owner: DeclId,
    holder: BaseReadHolder,
    caller: &'static std::panic::Location<'static>,
}

impl Sema<'_, '_> {
    fn audits_base_reads(&self) -> bool {
        self.key_scopes.verified_inst_patterns.is_some() && self.ast.written_refs.subst_keys_on()
    }

    /// Mirror H1 at changes to its holders and boundaries. The audit
    /// takes the innermost recording holder and any deduction scopes that
    /// receive copies of its charges. A non-value static assertion has
    /// no edge to its class's extent.
    pub(crate) fn sync_base_read_holder(&self) {
        if !self.audits_base_reads() {
            return;
        }
        let (holder, tees) = self.extent_holder_tees();
        let class_extent = (holder == ExtentHolder::Extent)
            .then(|| self.key_scopes.extents.last().map(|extent| extent.entity))
            .flatten();
        let primary = base_read_target(self.charge_target_for(holder));
        let tees = tees
            .into_iter()
            .filter_map(|id| base_read_target(self.charge_target_for(ExtentHolder::Key(id))))
            .collect();
        set_base_read_holders(&self.ast.decls, primary, class_extent, tees);
    }

    pub(super) fn audit_queued_base_choice(&self, class: DeclId, target: ChargeTarget) {
        if !self.audits_base_reads() {
            return;
        }
        if let Some(holder) = base_read_target(target) {
            account_base_read(&self.ast.decls, holder, self.ast.first(class));
        }
    }

    pub(super) fn audit_closed_key(&mut self, scope: &KeyScope, key: Option<SubstKeyId>) {
        if !self.audits_base_reads() {
            return;
        }
        let key_charged = key.is_some_and(|key| {
            self.ast.written_refs.subst_key(key).unaccounted().is_none_or(|n| n != 0)
        });
        self.audit_base_reads(
            BaseReadHolder::Key(scope.serial),
            scope.template,
            scope.has_miss() || key_charged,
            &scope.delegations,
        );
    }

    pub(super) fn audit_closed_extent(&mut self, extent: &Extent, charged: bool) {
        self.audit_base_reads(BaseReadHolder::Extent(extent.serial), extent.entity, charged, &[]);
    }

    /// A namespace declaration keeps one extent across multiple result
    /// parts. Settle each part before the shared extent resets its bit.
    pub(super) fn audit_extent_part(&mut self, owner: Option<DeclId>, exempt: bool) {
        if let Some(extent) = self.key_scopes.extents.last() {
            self.audit_base_reads(
                BaseReadHolder::Extent(extent.serial),
                owner.unwrap_or(extent.entity),
                extent.missed || exempt,
                &[],
            );
        }
    }

    pub(super) fn audit_closed_attempt(
        &mut self,
        attempt: &DeducedDefaultAttempt,
        signature_missed: bool,
    ) {
        if !self.audits_base_reads() {
            return;
        }
        let owner = self
            .key_scopes
            .scopes
            .get(attempt.caller.index as usize)
            .filter(|scope| scope.serial == attempt.caller.serial)
            .map_or(self.ast.tu, |scope| scope.template);
        self.audit_base_reads(
            BaseReadHolder::Attempt(attempt.serial, false),
            owner,
            attempt.signature_missed || signature_missed,
            &[],
        );
        self.audit_base_reads(
            BaseReadHolder::Attempt(attempt.serial, true),
            owner,
            attempt.missed,
            &attempt.delegations,
        );
    }

    fn audit_base_reads(
        &mut self,
        holder: BaseReadHolder,
        owner: DeclId,
        charged: bool,
        edges: &[SubstDelegation],
    ) {
        if !self.audits_base_reads() {
            return;
        }
        let Some(reads) = take_base_reads(&self.ast.decls, holder) else { return };
        if charged {
            return;
        }
        let _quiet = kiln_ast::ast::audit_quiet();
        let owner = self.ast.first(owner);
        let mut seen = FxHashSet::default();
        for read in reads.raw {
            let class = self.ast.first(read.class);
            if read.class_extent.is_some_and(|extent| self.ast.first(extent) == class)
                || !seen.insert(class)
                || reads.accounted.contains(&class)
                || (matches!(holder, BaseReadHolder::Extent(_)) && owner == class)
                || !self.base_choice_candidate(class)
                || self.base_clause_key_identity(class).is_some_and(|(template, args)| {
                    edges.contains(&SubstDelegation {
                        kind: SubstKind::BaseClause,
                        template,
                        args,
                        extra: 0,
                    })
                })
                || !self.base_choice_missed(class)
            {
                continue;
            }
            self.key_scopes.unaccounted_base_reads.push(Fault {
                class,
                owner,
                holder,
                caller: read.caller,
            });
            self.ast.written_refs.note_unaccounted_base_read();
        }
    }

    pub(crate) fn report_unaccounted_base_reads(&self) {
        for fault in &self.key_scopes.unaccounted_base_reads {
            let at = self.ast.decls.get(fault.owner).loc();
            let at = if at.is_valid() { at } else { self.ast.decls.get(fault.class).loc() };
            let holder = match fault.holder {
                BaseReadHolder::Key(_) => "a key",
                BaseReadHolder::Extent(_) => "an extent",
                BaseReadHolder::Attempt(_, false) => "a deduced signature",
                BaseReadHolder::Attempt(_, true) => "a deduced default",
            };
            let msg = format!(
                "unaccounted base read of '{}' under {holder} '{}' at {}:{}",
                self.decl_name(fault.class),
                self.decl_name(fault.owner),
                fault.caller.file(),
                fault.caller.line()
            );
            self.diag(kiln_diag::DiagId::drv_verify_written_refs, self.diags.sm().spelling_loc(at))
                .arg(msg)
                .emit(self.diags);
        }
    }
}

fn base_read_target(target: ChargeTarget) -> Option<BaseReadHolder> {
    if target.suppressed {
        return None;
    }
    match target.holder {
        ExtentHolder::Key(_) => Some(BaseReadHolder::Key(target.serial)),
        ExtentHolder::Extent => Some(BaseReadHolder::Extent(target.serial)),
        ExtentHolder::Attempt => Some(BaseReadHolder::Attempt(target.serial, target.in_default)),
        _ => None,
    }
}
