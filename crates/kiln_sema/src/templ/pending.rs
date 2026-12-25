//! Lazy member instantiation (spec/sema-templates.md §4.4): member
//! function bodies of class template specializations are instantiated
//! when odr-used; the definitions that cannot be instantiated at the
//! point of use are queued here and drained at the end of the
//! translation unit ([temp.point]/7).

use kiln_ast::DeclId;
use kiln_source::Loc;

use crate::Sema;

/// A definition whose instantiation is required (§4.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct PendingInst {
    /// The member declaration of the specialization.
    pub decl: DeclId,
    /// Its point of instantiation.
    pub poi: Loc,
    /// The chain of frames that requested it (an origin link,
    /// `templ::stack::ORIGIN_UNKNOWN` when not recorded; WP-5447). Not in
    /// a snapshot: an entry restored from one has none.
    #[snap(skip)]
    pub origin: u32,
    /// The unit of its point of instantiation (`Sema::module_poi_tag`).
    pub unit: u16,
}

impl Sema<'_, '_> {
    /// Queues `decl`'s definition for instantiation at end of TU.
    pub(crate) fn queue_instantiation(&mut self, decl: DeclId, poi: Loc) {
        if self.inst.queued.insert(decl) {
            let first = self.ast.first(decl);
            if let Some((i, _)) = self.ast.member_spec_info(first) {
                self.ast.templates.update_member_spec(i, |m| {
                    if m.point_of_instantiation == Loc::INVALID {
                        m.point_of_instantiation = poi;
                    }
                });
            }
            let origin = self.inst.stack.origin_here();
            let unit = self.module_poi_tag();
            self.inst.pending.push_back(PendingInst { decl, poi, origin, unit });
        }
    }

    /// Records function `f`, named as a non-type template argument in
    /// the definition of a templated function (`A<f>` in a function
    /// template's body, or in a lambda's body there), for
    /// [`Sema::mark_template_arg_uses`]: the
    /// argument is converted once, in the definition, and an
    /// instantiation does not convert it again. Only a non-dependent
    /// specialization of a function template is recorded.
    pub(crate) fn note_template_arg_use(&mut self, f: DeclId, loc: Loc) {
        if self.ast.spec_info(f).is_none() {
            return;
        }
        let Some(mut cur) = self.func.as_ref().map(|s| s.decl) else { return };
        if self.ast.decls.get(f).ctx().is_some_and(|c| self.is_dependent_decl_context(c)) {
            return;
        }
        // The body of a non-generic lambda is instantiated with the
        // enclosing definition's (WP-1591): record the use under that.
        for _ in 0..64 {
            if !self.is_lambda_call_op(cur) || self.ast.described_template(cur).is_some() {
                break;
            }
            let outer = self.ast.decls.get(cur).ctx().and_then(|c| self.ast.decls.get(c).ctx());
            match outer.and_then(|c| self.enclosing_function(c)) {
                Some(o) => cur = o,
                None => break,
            }
        }
        let key = self.ast.first(cur);
        let uses = self.inst.template_arg_uses.entry(key).or_default();
        if !uses.iter().any(|&(g, _)| g == f) {
            uses.push((f, loc));
        }
    }

    /// Gives a generic lambda's call operator `new_op`, rebuilt as a
    /// pattern in an instantiation of the enclosing function, the uses
    /// recorded under its pattern `call_op` (`[](auto) { A<&f<int>> a; }`
    /// in a function template, also in a lambda nested in it): the rebuilt
    /// body's arguments are not converted again (WP-1533 (a)).
    pub(crate) fn copy_template_arg_uses(&mut self, call_op: DeclId, new_op: DeclId) {
        let (from, to) = (self.ast.first(call_op), self.ast.first(new_op));
        if from == to {
            return;
        }
        let Some(uses) = self.inst.template_arg_uses.get(&from).cloned() else { return };
        let dst = self.inst.template_arg_uses.entry(to).or_default();
        for u in uses {
            if !dst.iter().any(|&(g, _)| g == u.0) {
                dst.push(u);
            }
        }
    }

    /// Marks referenced, for an instantiation of the definition of
    /// `pdef`, the functions it names as non-type template arguments
    /// ([`Sema::note_template_arg_use`]), which instantiates them; not
    /// the ones named in a `discarded` branch of a constexpr `if`
    /// ([stmt.if]/2).
    pub(crate) fn mark_template_arg_uses(&mut self, pdef: DeclId, discarded: &[(Loc, Loc)]) {
        let key = self.ast.first(pdef);
        let Some(uses) = self.inst.template_arg_uses.get(&key) else { return };
        let uses: Vec<(DeclId, Loc)> = uses
            .iter()
            .copied()
            .filter(|&(_, l)| !discarded.iter().any(|&(b, e)| b <= l && l <= e))
            .collect();
        for (f, loc) in uses {
            self.mark_function_referenced(f, loc);
        }
    }

    /// Queues explicitly instantiated `decl` at `poi` even when an
    /// implicit use queued it already: clang reports an undefined static
    /// data member at each (§4.5).
    pub(crate) fn queue_explicit_instantiation(&mut self, decl: DeclId, poi: Loc) {
        if !self.inst.queued.insert(decl)
            && self.inst.pending.iter().any(|p| p.decl == decl && p.poi == poi)
        {
            return;
        }
        let origin = self.inst.stack.origin_here();
        let unit = self.module_poi_tag();
        self.inst.pending.push_back(PendingInst { decl, poi, origin, unit });
    }

    /// Instantiates every queued definition, including the ones queued
    /// while draining ([temp.point]/7: the end of the TU is a point of
    /// instantiation of every specialization).
    pub fn end_of_tu_instantiations(&mut self) {
        self.with_tu_diagnostic_frame(|s| {
            s.inst.at_end_of_tu = true;
            debug_assert!(s.inst.stack.is_empty(), "the drain starts on an empty stack");
            s.inst.stack.drain_phase = true;
            if !s.special.pending_tid_uses.is_empty() {
                #[cfg(debug_assertions)]
                if std::env::var_os("KILN_TRACE_TID_USES").is_some() {
                    eprintln!(
                        "end_of_tu_instantiations: committing {} leftover pending_tid_uses",
                        s.special.pending_tid_uses.len()
                    );
                }
                s.commit_pending_template_id_uses();
            }
            s.drain_vtables_and_instantiations();
        });
    }

    /// clang `ActOnEndOfTranslationUnit`: the used vtables' virtual
    /// members, then the pending instantiations, until neither adds more
    /// (class/virtual/used.rs).
    fn drain_vtables_and_instantiations(&mut self) {
        loop {
            self.define_used_vtables();
            if self.instantiation_stopped() {
                break;
            }
            if self.inst.pending.is_empty() {
                if self.vtable_uses.is_empty() {
                    break;
                }
                continue;
            }
            self.drain_pending_instantiations();
        }
    }

    /// The end of an imported module unit whose private module fragment
    /// declares a friend, still the current unit: makes the instantiations
    /// the unit requires, before the importer's text ([temp.point]/7: the
    /// end of that translation unit is a point of instantiation of each;
    /// clang's module file has them). Only the unit's own instantiations
    /// find such a friend ([`Self::friend_reachable`]), so an importer that
    /// requires one of the same specializations must find it made
    /// (WP-6408): the unit can require it through another one only, which
    /// the queue does not show. Any other unit's instantiations mean the
    /// same at the end of the importer, where they stay. A definition whose
    /// template is not defined yet stays queued too.
    pub fn end_of_imported_unit_instantiations(&mut self) {
        let unit = self.ambient().module_ambient.cur();
        let private = self.ast.modules.units.get(usize::from(unit)).and_then(|u| u.private_from);
        let next = self.ast.decls.next_id().index();
        let is_friend = |i| self.kind_of(DeclId::new(i)) == kiln_ast::decl::DeclKind::Friend;
        if !private.is_some_and(|from| (from..next).any(is_friend))
            || self.inst.stack.drain_phase
            || !self.inst.stack.is_empty()
            || self.instantiation_stopped()
        {
            return;
        }
        if !self.special.pending_tid_uses.is_empty() {
            self.commit_pending_template_id_uses();
        }
        let (own, others): (std::collections::VecDeque<_>, std::collections::VecDeque<_>) =
            std::mem::take(&mut self.inst.pending).into_iter().partition(|p| p.unit == unit);
        let (own_vt, others_vt): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.vtable_uses).into_iter().partition(|v| v.unit == unit);
        self.inst.pending = own;
        self.vtable_uses = own_vt;
        if !self.inst.pending.is_empty() || !self.vtable_uses.is_empty() {
            self.with_tu_diagnostic_frame(|s| {
                let state = s.inst.stack.drain_state();
                s.inst.at_end_of_tu = true;
                s.inst.stack.drain_phase = true;
                s.inst.unit_rest = Some(Vec::new());
                s.drain_vtables_and_instantiations();
                s.inst.at_end_of_tu = false;
                s.inst.stack.drain_phase = false;
                s.inst.stack.leave_drained(state);
            });
        }
        let rest = self.inst.unit_rest.take().unwrap_or_default();
        self.inst.pending = others;
        self.inst.pending.extend(rest);
        self.vtable_uses = others_vt;
    }

    /// Whether the definition `p` asks for cannot be instantiated yet: its
    /// template has none so far, or codegen makes it.
    fn pending_definition_missing(&self, p: &PendingInst) -> bool {
        if self.ast.templates.is_late_explicit_inst(self.ast.first(p.decl)) {
            return true;
        }
        if self.is_var_spec(p.decl) {
            return self.var_pattern_def(p.decl).is_none();
        }
        let Some(pattern) = self.ast.instantiated_from(p.decl) else { return false };
        if self.kind_of(p.decl) == kiln_ast::decl::DeclKind::Var {
            !self.ast.redecls_of(pattern).any(|r| self.ast.is_var_definition(r))
        } else {
            self.ast.definition(p.decl).is_none() && self.ast.definition(pattern).is_none()
        }
    }

    /// clang `PerformPendingInstantiations` at the end of the TU, where
    /// every instantiation is recursive (`GlobalEagerInstantiationScope`):
    /// the definitions and vtables a body requires are instantiated right
    /// after it, before the rest of the enclosing queue (a depth-first,
    /// pre-order walk). The walk keeps its own stack of saved queues, so
    /// a long chain of instantiations does not recurse natively. As in
    /// clang, whose nested `perform` runs inside the requesting
    /// `InstantiateFunctionDefinition`, the requesting definition's frame
    /// stays on the instantiation stack while its scope drains, so the
    /// nested instantiations carry its "in instantiation of … requested
    /// here" note (and count toward the depth limit). A function
    /// definition is handed to codegen before what it requires (pre-order,
    /// `InstantiateFunctionDefinition`'s `HandleTopLevelDecl`), a variable
    /// definition after it (post-order, `InstantiateVariableDefinition`'s
    /// `PassToConsumerRAII` runs once its nested `perform` is done).
    fn drain_pending_instantiations(&mut self) {
        type Saved = (
            std::collections::VecDeque<PendingInst>,
            Vec<crate::class::VtableUse>,
            bool,
            Option<DeclId>,
            super::stack::DrainState,
        );
        let mut saved: Vec<Saved> = Vec::new();
        loop {
            if self.instantiation_stopped() {
                self.inst.pending.clear();
                for (q, _, resumed, _, _) in &mut saved {
                    q.clear();
                    if *resumed && let Some(f) = self.inst.stack.pop() {
                        self.complete_inst_frame(f.entity, f.kind);
                    }
                }
                return;
            }
            if let Some(p) = self.inst.pending.pop_front() {
                // Enter the instantiation's own scope.
                let outer = std::mem::take(&mut self.inst.pending);
                let outer_vt = std::mem::take(&mut self.vtable_uses);
                let prev = self.inst.drain_capture.replace((self.inst.stack.len(), None));
                let origin = self.inst.stack.drain_state();
                let var_def = self.instantiate_pending(p);
                let frame = std::mem::replace(&mut self.inst.drain_capture, prev).and_then(|c| c.1);
                // Keep the definition's frame for what it required (not
                // timed or charged again: the report saw it once).
                let resumed = frame.is_some_and(|mut f| {
                    if self.inst.pending.is_empty() && self.vtable_uses.is_empty() {
                        return false;
                    }
                    f.start = None;
                    f.child_ns = 0;
                    f.trace = None;
                    self.inst.stack.push(f);
                    true
                });
                saved.push((outer, outer_vt, resumed, var_def, origin));
                // `GlobalEagerInstantiationScope::perform`.
                self.define_used_vtables();
                continue;
            }
            if !self.vtable_uses.is_empty() {
                self.define_used_vtables();
                continue;
            }
            // Leave the scope: its queue and vtable uses are exhausted.
            let Some((outer, outer_vt, resumed, var_def, origin)) = saved.pop() else { return };
            if resumed && let Some(f) = self.inst.stack.pop() {
                self.complete_inst_frame(f.entity, f.kind);
            }
            // What follows was not requested by it: back to the state of
            // the enclosing scope (its kept definition's item).
            self.inst.stack.leave_drained(origin);
            if let Some(d) = var_def {
                self.ast.templates.add_end_of_tu_def(d);
            }
            self.inst.pending = outer;
            self.vtable_uses = outer_vt;
        }
    }

    /// Instantiates one queued definition and records it for codegen: a
    /// function at once, a variable returned to be recorded once what it
    /// requires is instantiated.
    fn instantiate_pending(&mut self, p: PendingInst) -> Option<DeclId> {
        if self.inst.unit_rest.is_some() && self.pending_definition_missing(&p) {
            if let Some(rest) = &mut self.inst.unit_rest {
                rest.push(p);
            }
            return None;
        }
        let saved_target =
            self.inst.anon_window.pending_drain_target.replace(self.ast.first(p.decl));
        // Its frames continue through its requesting chain, also under
        // the frames kept for the definitions that required it
        // (spec/diag.md §10.6); so does the definition's frame kept for
        // what it requires, after this returns, until its scope is left.
        let _ = self.inst.stack.enter_drained(p.origin, p.unit);
        self.module_note_late_definition(p.decl);
        let res = self.instantiate_pending_inner(p);
        self.inst.anon_window.pending_drain_target = saved_target;
        res
    }

    fn instantiate_pending_inner(&mut self, p: PendingInst) -> Option<DeclId> {
        if self.ast.templates.is_late_explicit_inst(self.ast.first(p.decl)) {
            // Explicitly instantiated before its template was defined:
            // codegen defines these itself (`emit_late_explicit_insts`).
            if self.is_var_spec(p.decl) {
                self.instantiate_late_var_spec(p.decl, p.poi);
                if self.var_pattern_def(p.decl).is_none() {
                    self.undefined_explicit_inst(p.decl, p.poi);
                }
            } else if self.kind_of(p.decl) == kiln_ast::decl::DeclKind::Var {
                self.instantiate_static_member_def(p.decl, p.poi);
            } else {
                self.instantiate_function_definition(p.decl, p.poi);
                if self.ast.definition(p.decl).is_none() {
                    self.undefined_explicit_inst(p.decl, p.poi);
                }
            }
            return None;
        }
        let is_var = self.kind_of(p.decl) == kiln_ast::decl::DeclKind::Var;
        if is_var
            && self.is_implicit_var_spec(p.decl)
            && !self.inst.member_defs.contains(&p.decl)
            && self.ast.decls.var(p.decl).is_some_and(|v| v.init.is_none())
        {
            // An implicit variable template specialization used before its
            // template's definition: instantiated from the definition seen
            // since (clang `InstantiateVariableDefinition` finds the
            // pattern's definition at the end of the TU), and emitted as
            // its own definition (spec/codegen.md §2a).
            self.instantiate_late_var_spec(p.decl, p.poi);
            if self.ast.decls.var(p.decl).is_some_and(|v| v.init.is_some()) {
                return Some(p.decl);
            }
        }
        if is_var && self.inst.deferred_inits.contains(&p.decl) {
            // A deferred inline static data member (WP-186).
            self.instantiate_static_member_init(p.decl, p.poi);
            return (!self.inst.deferred_inits.contains(&p.decl)).then_some(p.decl);
        }
        let had = self.ast.definition(p.decl).is_some();
        let redecls = self.ast.redecls_of(p.decl).count();
        // A variable template specialization's definition is the
        // specialization itself, its initializer instantiated in place.
        let spec_def =
            is_var && self.is_var_spec(p.decl) && self.inst.member_defs.contains(&p.decl);
        if is_var {
            self.instantiate_static_member_def(p.decl, p.poi);
        } else {
            self.instantiate_function_definition(p.decl, p.poi);
        }
        // clang's `InstantiateFunctionDefinition` hands the new definition
        // to the consumer (`HandleTopLevelDecl`) here, before the
        // instantiations it requires; `InstantiateVariableDefinition`
        // after them (the drain records it). Codegen replays the order
        // (spec/codegen.md §2a), so a variable's dynamic initialization
        // follows the TU's own.
        let defined = if is_var {
            self.ast.redecls_of(p.decl).count() > redecls
                || (spec_def && !self.inst.member_defs.contains(&p.decl))
        } else {
            !had && self.ast.definition(p.decl).is_some()
        };
        if defined {
            if is_var {
                return Some(p.decl);
            }
            self.ast.templates.add_end_of_tu_def(p.decl);
        } else if self.inst.quiet_pending.contains(&p.decl) {
            // A variable that may be usable in constant expressions,
            // queued only for the end-of-TU point of instantiation
            // (`note_var_referenced`): clang never queues it, so never
            // reports it undefined.
        } else if is_var && self.inst.member_defs.contains(&p.decl) {
            self.undefined_explicit_inst(p.decl, p.poi);
            self.undefined_var_template(p.decl, p.poi);
        } else if self.is_var_spec(p.decl) && self.var_pattern_def(p.decl).is_none() {
            self.undefined_var_template(p.decl, p.poi);
        }
        None
    }

    /// Whether a class enclosing member `d` is explicitly instantiated
    /// by a declaration (`extern template struct S<int>;`): clang
    /// `InstantiateClassMembers` gives its static data members that kind
    /// ([temp.explicit]/10), so their definitions are not required here.
    fn in_explicit_inst_declaration(&self, d: DeclId) -> bool {
        use kiln_ast::templates::SpecKind;
        let mut c = self.ast.decls.get(d).ctx();
        while let Some(x) =
            c.filter(|&x| self.kind_of(x).payload() == kiln_ast::decl::PayloadClass::Record)
        {
            let first = self.ast.first(x);
            let kind = self
                .ast
                .spec_info(first)
                .map(|(_, s)| s.kind)
                .or_else(|| self.ast.member_spec_info(first).map(|(_, m)| m.kind));
            if kind == Some(SpecKind::ExplicitInstantiationDeclaration) {
                return true;
            }
            c = self.ast.decls.get(x).ctx();
        }
        false
    }

    /// clang `InstantiateVariableDefinition` at the end of the TU: an
    /// implicitly instantiated variable template specialization or static
    /// data member odr-used without a definition anywhere in the TU is
    /// `-Wundefined-var-template` at its point of instantiation, unless
    /// an error was reported before or the pattern is in a system header
    /// (§4.5).
    fn undefined_var_template(&mut self, d: DeclId, poi: Loc) {
        use kiln_ast::templates::SpecKind;
        let (kind, pattern, name) = if let Some((_, s)) = self.ast.spec_info(d) {
            let (kind, from, template, args) = (s.kind, s.from, s.template, s.args);
            (kind, from, self.spec_decl_name(template, args))
        } else if let Some((_, m)) = self.ast.member_spec_info(d) {
            let (kind, from) = (m.kind, m.instantiated_from);
            (kind, from, self.qualified_decl_name(d))
        } else {
            return;
        };
        let pattern_loc = self.ast.decls.get(self.ast.latest(pattern)).loc();
        if kind != SpecKind::ImplicitInstantiation
            || self.in_explicit_inst_declaration(d)
            || self.inst.fatal
            || self.has_errors()
            || self.diags.sm().is_in_system_header(pattern_loc)
        {
            return;
        }
        let e = self.diag(kiln_diag::DiagId::sema_undefined_var_template, poi).arg(name.clone());
        let fwd = self.diag(kiln_diag::DiagId::note_forward_template_decl, pattern_loc);
        let hint = self.diag(kiln_diag::DiagId::note_inst_declaration_hint, poi).arg(name);
        // Repeated per queued use, as clang (no deduplication).
        self.emit(e.with_note(fwd).with_note(hint).allow_duplicate());
    }

    /// clang `InstantiateFunctionDefinition`/`InstantiateVariableDefinition`
    /// with `DefinitionRequired` ([temp.explicit]/5): an explicit
    /// instantiation definition whose pattern is still undefined at the
    /// end of the TU is an error at its point of instantiation.
    fn undefined_explicit_inst(&mut self, d: DeclId, poi: Loc) {
        use kiln_ast::templates::SpecKind;
        let (kind, pattern, template) = if let Some((_, s)) = self.ast.spec_info(d) {
            (s.kind, self.ast.instantiated_from(d).unwrap_or(s.from), Some(s.template))
        } else if let Some((_, m)) = self.ast.member_spec_info(d) {
            (m.kind, m.instantiated_from, None)
        } else {
            return;
        };
        if kind != SpecKind::ExplicitInstantiationDefinition || self.inst.fatal {
            return;
        }
        let e = if let Some(t) = template
            && self.is_var_spec(d)
        {
            let args = self.ast.spec_info(d).map(|(_, s)| s.args);
            let name = args.map_or_else(|| self.decl_name(t), |a| self.spec_decl_name(t, a));
            self.diag(kiln_diag::DiagId::sema_explicit_inst_undefined_var_template, poi).arg(name)
        } else if let Some(t) = template {
            self.diag(kiln_diag::DiagId::sema_explicit_inst_undefined_func_template, poi)
                .arg(self.decl_name(t))
        } else {
            let Some(class) = self.ast.decls.get(d).ctx() else { return };
            let var = self.kind_of(d) == kiln_ast::decl::DeclKind::Var;
            self.diag(kiln_diag::DiagId::sema_explicit_inst_undefined_member, poi)
                .arg(if var { 2u8 } else { 1u8 })
                .arg(self.decl_name(d))
                .arg(self.decl_ty_str(self.tag_type(class)))
        };
        let note = self.diag(
            kiln_diag::DiagId::note_explicit_instantiation_here,
            self.ast.decls.get(pattern).loc(),
        );
        self.emit(e.with_note(note));
    }
}
