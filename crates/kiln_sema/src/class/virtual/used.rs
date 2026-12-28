//! Vtable uses ([basic.def.odr]/8, WP-137): a constructor or destructor
//! definition, or the definition of a class's key function, uses the
//! class's vtable, which odr-uses every non-pure final overrider in it
//! (clang `MarkVTableUsed`, `DefineUsedVTables` and
//! `MarkVirtualMembersReferenced`). The overriders are marked at the end
//! of the translation unit, interleaved with the pending instantiations
//! (an instantiated definition can use further vtables); a local class's
//! at once.

use std::sync::Arc;

use kiln_ast::DeclId;
use kiln_ast::decl::{ConstexprKind, DeclFlags, DefinitionBits};
use kiln_ast::modules::UnitKind;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::graph::{self, is_pure};
use crate::Sema;
use crate::implicit_fallthrough::before_in_tu;

/// A use of a class's vtable, queued for the end of the unit
/// ([`Sema::define_used_vtables`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) struct VtableUse {
    /// The class (its definition).
    pub(crate) class: DeclId,
    /// Where it is used.
    pub(crate) loc: Loc,
    /// The point of the unit that uses it: `loc`, or the point of the
    /// outermost instantiation around it (WP-5584).
    pub(crate) at: Loc,
    /// The chain of frames that used it (an origin link, as
    /// `PendingInst::origin`; spec/diag.md §10.6, WP-5447). Not in a
    /// snapshot: a use restored from one has none.
    #[snap(skip)]
    pub(crate) origin: u32,
}

impl Sema<'_, '_> {
    /// clang `MarkVTableUsed`: the vtable of `class` is used at `loc`.
    pub(crate) fn mark_vtable_used(&mut self, class: DeclId, loc: Loc) {
        if self.in_unevaluated() || self.in_template() {
            return;
        }
        let Some(def) = self.ast.definition(class) else { return };
        let dynamic = self.ast.decls.record(def).is_some_and(|r| {
            r.defn.contains(DefinitionBits::POLYMORPHIC)
                || r.defn.contains(DefinitionBits::HAS_VIRTUAL_BASES)
        });
        if !dynamic || self.ast.decls.get(def).flags().contains(DeclFlags::DEPENDENT_CTX) {
            return;
        }
        self.note_need(def, loc);
        let first = self.ast.first(def);
        if !self.vtables_used.insert(first) {
            // Order-independence (WP-4263 hook 4): even if another unit
            // already marked `def`'s vtable used earlier in the TU, record
            // the current unit's request edge to its virtual members.
            if self.inst.anon_window.tracking
                && let Some(unit) = self.anon_current_unit()
            {
                let pins = self.anon_pins_for_unit(unit);
                if self.vtable_uses.iter().any(|u| self.ast.first(u.class) == first) {
                    let entry = self.inst.anon_window.vtable_requesters.entry(first).or_default();
                    if !entry.iter().any(|(u, p)| *u == unit && *p == pins) {
                        entry.push((unit, pins));
                    }
                } else if !self.vtable_emitted_elsewhere(def) {
                    self.record_vtable_anon_requests(def, &[(unit, pins)]);
                }
            }
            return;
        }
        if self.is_local_class(def) {
            self.mark_virtual_members_referenced(loc, def, &[]);
        } else {
            if self.inst.anon_window.tracking
                && let Some(unit) = self.anon_current_unit()
            {
                let pins = self.anon_pins_for_unit(unit);
                let entry = self.inst.anon_window.vtable_requesters.entry(first).or_default();
                if !entry.iter().any(|(u, p)| *u == unit && *p == pins) {
                    entry.push((unit, pins));
                }
            }
            let origin = self.inst.stack.origin_here();
            let at = self.inst.stack.outermost_poi().unwrap_or(loc);
            self.vtable_uses.push(VtableUse { class: def, loc, at, origin });
        }
    }

    /// The key function of a just-defined method `f` makes its class's
    /// vtable used (Itanium C++ ABI §5.2.3: the vtable is emitted with
    /// it).
    pub(crate) fn mark_key_function_vtable_used(&mut self, f: DeclId) {
        let Some(class) = self.ast.decls.get(f).ctx() else { return };
        let Some(def) = self.ast.definition(class) else { return };
        let Some(&k) = self.ast.decls.cold.key_function.get(def) else { return };
        if self.ast.first(k) == self.ast.first(f) {
            let loc = self.ast.decls.get(f).loc();
            self.mark_vtable_used(def, loc);
        }
    }

    /// A dynamic class defined in the purview of a module interface or
    /// partition unit has its vtable emitted there even if unused (clang
    /// `ActOnTagFinishDefinition`; spec/modules.md §7): its importers
    /// declare it external, so the owning unit must define it and its
    /// virtual members.
    pub(crate) fn mark_module_vtable_used(&mut self, r: DeclId) {
        let o = self.ast.modules.owner(r);
        let interface = self.ast.modules.units.get(usize::from(o.unit)).is_some_and(|u| {
            matches!(
                u.kind,
                UnitKind::Interface
                    | UnitKind::PartitionInterface
                    | UnitKind::PartitionImplementation
            )
        });
        if o.unit != 0
            || !interface
            || self.ast.module_attachment(r).is_none()
            || self.ast.class_scope_specialization_pattern(r).is_some()
        {
            return;
        }
        let loc = self.ast.decls.get(r).loc();
        self.mark_vtable_used(r, loc);
        self.module_vtables.insert(self.ast.first(r));
    }

    /// True if `class`'s vtable is emitted in another TU (it has a declared
    /// key function that is not defined here and is not a module-interface
    /// vtable).
    fn vtable_emitted_elsewhere(&self, class: DeclId) -> bool {
        let Some(&k) = self.ast.decls.cold.key_function.get(class) else {
            return false;
        };
        self.ast.definition(k).is_none() && !self.module_vtables.contains(&self.ast.first(class))
    }

    /// clang `DefineUsedVTables`: marks the virtual members of every used
    /// vtable whose class's key function is not declared-but-undefined
    /// here (that vtable is emitted with the key function elsewhere).
    /// Returns whether anything was marked.
    pub(crate) fn define_used_vtables(&mut self) -> bool {
        let mut any = false;
        let uses = std::mem::take(&mut self.vtable_uses);
        // In the drain, what a use instantiates continues through the
        // chain that used the vtable (spec/diag.md §10.6).
        let outer = (self.inst.stack.drain_origin, self.inst.stack.drain_base);
        for VtableUse { class, loc, origin, .. } in uses {
            let _ = self.inst.stack.enter_drained(origin);
            let reqs = self.inst.anon_window.vtable_requesters.remove(&self.ast.first(class));
            if self.vtable_emitted_elsewhere(class) {
                continue;
            }
            any = true;
            let need = self.enter_need(class);
            self.mark_virtual_members_referenced(loc, class, reqs.as_deref().unwrap_or(&[]));
            self.leave_need(need);
        }
        self.inst.stack.leave_drained(outer);
        any
    }

    /// Where a vtable that holds the `constexpr` virtual function `f` is
    /// used, if `f`'s pattern is defined before that use: there clang
    /// instantiates it (`MarkVirtualMembersReferenced` with
    /// `ConstexprOnly`). `None` for any other function.
    pub(crate) fn vtable_use_after(&mut self, pattern: DeclId, f: DeclId) -> Option<Loc> {
        let first = self.ast.first(f);
        let constexpr = self
            .ast
            .decls
            .function(f)
            .is_some_and(|x| x.spec.constexpr_kind() != ConstexprKind::None);
        if !constexpr || !crate::class::is_virtual(&self.ast, first) {
            return None;
        }
        let defined = self.ast.definition(pattern)?;
        self.defined_body(defined)?;
        let defined = self.ast.decls.get(defined).loc();
        for i in 0..self.vtable_uses.len() {
            let VtableUse { class, loc, at, .. } = self.vtable_uses[i];
            if before_in_tu(self.diags.sm(), defined, at)
                && self.vtable_finals(class).iter().any(|&o| self.ast.first(o) == first)
            {
                return Some(loc);
            }
        }
        None
    }

    /// Records WP-4263 request edges from `reqs` to every non-pure final
    /// overrider of `class` (and its virtual-base subobjects) when `class`'s
    /// vtable was already processed earlier in the TU.
    fn record_vtable_anon_requests(&mut self, class: DeclId, reqs: &[(DeclId, Vec<DeclId>)]) {
        if reqs.is_empty() {
            return;
        }
        let has_vbases = |s: &Self, c: DeclId| {
            s.ast
                .definition(c)
                .and_then(|d| s.ast.decls.record(d))
                .is_some_and(|r| r.defn.contains(DefinitionBits::HAS_VIRTUAL_BASES))
        };
        let mut visited: FxHashSet<DeclId> = FxHashSet::default();
        let mut stack = vec![class];
        while let Some(c) = stack.pop() {
            if !visited.insert(self.ast.first(c)) {
                continue;
            }
            for &o in self.vtable_finals(c).iter() {
                if !is_pure(&self.ast, o) && self.ast.instantiated_from(o).is_some() {
                    for (u, pins) in reqs {
                        self.note_anon_request_from(*u, pins, o);
                    }
                }
            }
            if !has_vbases(self, c) {
                continue;
            }
            let at = stack.len();
            for b in graph::direct_bases(&self.ast, c) {
                if has_vbases(self, b.class) {
                    stack.push(b.class);
                }
            }
            stack[at..].reverse();
        }
    }

    /// clang `MarkVirtualMembersReferenced`: odr-uses each non-pure final
    /// overrider in `class`'s vtable at `loc`, then (for the VTT) the
    /// virtual members of each direct base that has virtual bases. clang
    /// recurses into every such base, which is exponential in the depth
    /// of a virtual lattice; kiln walks the same preorder once, visiting
    /// each class once (a second visit only re-marks referenced
    /// functions at the same `loc`, a no-op; WP-400).
    fn mark_virtual_members_referenced(
        &mut self,
        loc: Loc,
        class: DeclId,
        reqs: &[(DeclId, Vec<DeclId>)],
    ) {
        let has_vbases = |s: &Self, c: DeclId| {
            s.ast
                .definition(c)
                .and_then(|d| s.ast.decls.record(d))
                .is_some_and(|r| r.defn.contains(DefinitionBits::HAS_VIRTUAL_BASES))
        };
        let mut visited: FxHashSet<DeclId> = FxHashSet::default();
        let mut stack = vec![class];
        while let Some(c) = stack.pop() {
            if !visited.insert(self.ast.first(c)) {
                continue;
            }
            for &o in self.vtable_finals(c).iter() {
                if !is_pure(&self.ast, o) {
                    if !reqs.is_empty() && self.ast.instantiated_from(o).is_some() {
                        for (u, pins) in reqs {
                            self.note_anon_request_from(*u, pins, o);
                        }
                    }
                    self.mark_function_referenced(o, loc);
                }
            }
            if !has_vbases(self, c) {
                continue;
            }
            let at = stack.len();
            for b in graph::direct_bases(&self.ast, c) {
                if has_vbases(self, b.class) {
                    stack.push(b.class);
                }
            }
            stack[at..].reverse();
        }
    }

    /// The final overriders in `class`'s vtable in clang's
    /// `CXXFinalOverriderMap` order (by method), each once (cached per
    /// class once it is complete).
    fn vtable_finals(&mut self, class: DeclId) -> Arc<[DeclId]> {
        let first = self.ast.first(class);
        if let Some(f) = self.vtable_finals.get(&first) {
            return f.clone();
        }
        if graph::ensure_virtuals(&mut self.ast, class).is_none() {
            return Arc::from([]);
        }
        let Some(v) = self.ast.virtuals.get(self.ast.first(class)) else { return Arc::from([]) };
        let mut by_method: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
        for e in &v.overriders {
            by_method.entry(self.ast.first(e.1)).or_default().push(e.2);
        }
        let mut seen: FxHashSet<DeclId> = FxHashSet::default();
        let mut finals: Vec<DeclId> = Vec::new();
        for m in graph::method_order(&self.ast, class) {
            for &o in by_method.get(&m).into_iter().flatten() {
                if seen.insert(o) {
                    finals.push(o);
                }
            }
        }
        let finals: Arc<[DeclId]> = finals.into();
        self.vtable_finals.insert(first, finals.clone());
        finals
    }
}
