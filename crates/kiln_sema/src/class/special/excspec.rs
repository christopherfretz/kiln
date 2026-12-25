//! The implicit exception specifications of special members
//! ([except.spec]/7-8, spec/sema-class.md §4.5): an implicitly declared
//! or defaulted-on-first-declaration special member, and a destructor
//! declared without a *noexcept-specifier*, carry `ExcSpec::Deferred`
//! until first used; clang's `ResolveExceptionSpec` /
//! `ComputeDefaultedSpecialMemberExceptionSpec` then compute it from the
//! subobject members it calls.
//!
//! The result is printed the way clang 19 builds it: `noexcept` when no
//! call may throw, `noexcept(false)` otherwise.

use kiln_ast::decl::{BaseSpec, DeclFlags, DefinitionBits};
use kiln_ast::types::{ExcSpec, NoexceptValue, Quals};
use kiln_ast::{DeclId, QualType};
use kiln_source::Loc;

use super::define::{SynthContext, SynthKind};
use super::{Selected, SpecialKind};
use crate::Sema;

/// The recursion bound of nested subobject resolution.
const MAX_DEPTH: usize = 256;

impl Sema<'_, '_> {
    /// Resolves the deferred exception specification of special member
    /// `f` (and its redeclarations); a no-op for any other function.
    /// A specification still to be instantiated from a class template
    /// member's pattern is instantiated, with `at` as its point of
    /// instantiation.
    pub(crate) fn resolve_exception_spec(&mut self, f: DeclId, at: Loc) {
        let _ = self.resolve_exc_inner(f, 0, at, false);
    }

    /// Whether `f` is non-throwing when that is known without resolving
    /// or instantiating its exception specification (the Oven's P3068
    /// check, `kiln_oven::SemaBridge::is_nothrow`).
    pub(crate) fn known_nothrow(&self, f: DeclId) -> Option<bool> {
        let first = self.ast.first(f);
        if self.uninstantiated_exc.contains_key(&first) {
            return None;
        }
        let exc = self.exc_of(first);
        (!matches!(exc, ExcSpec::Deferred(_))).then(|| exc.is_nothrow())
    }

    /// Whether `f` is non-throwing, resolving its exception specification
    /// first (at `at`) if needed.
    pub(crate) fn resolve_nothrow(&mut self, f: DeclId, at: Loc) -> bool {
        self.resolve_exc_inner(f, 0, at, true)
    }

    /// Whether `f` is non-throwing, resolving it first if deferred.
    fn resolve_exc(&mut self, f: DeclId, depth: usize, at: Loc) -> bool {
        self.resolve_exc_inner(f, depth, at, true)
    }

    #[allow(clippy::too_many_lines, reason = "one computation, with what each early end puts back")]
    fn resolve_exc_inner(&mut self, f: DeclId, depth: usize, at: Loc, observed: bool) -> bool {
        let first = self.ast.first(f);
        self.mark_copied_exc_spec(first);
        // Keys off, nothing observes the reach: skip the pattern walk of
        // `ctor_dtor_has_written_exc_spec` (keys-off hygiene, WP-5026).
        let unobservable_implicit_ctor_dtor = self.ast.written_refs.subst_keys_on()
            && !observed
            && matches!(
                self.kind_of(first),
                kiln_ast::decl::DeclKind::CXXConstructor | kiln_ast::decl::DeclKind::CXXDestructor
            )
            && !self.uninstantiated_exc.contains_key(&first)
            && !self.ctor_dtor_has_written_exc_spec(first);
        // A deferred specification computed here is read through its lazy
        // member extent (spec/ast.md §18.14.11, WP-5033 M3); any other is
        // reached as an on-demand part.
        let computes_here = !self.uninstantiated_exc.contains_key(&first)
            && matches!(self.exc_of(first), ExcSpec::Deferred(_))
            && depth <= MAX_DEPTH
            && !self.unparsed_exc.contains(&first);
        // A computed specification is accounted also when this request does not
        // look at its value: the computation instantiated the specifications of
        // the members it calls, and no other record of the reader says what
        // that read, completed or defined (WP-5829).
        if (!unobservable_implicit_ctor_dtor
            || self.ast.decls.function(first).is_some_and(|fd| fd.spec.exc_spec_computed()))
            && !computes_here
        {
            self.reach_part(crate::written_keys::OnDemandPart::ExceptionSpec, first);
        }
        if self.uninstantiated_exc.contains_key(&first) {
            self.instantiate_exception_spec(first, at);
            if self.trait_computation_void() && self.uninstantiated_exc.contains_key(&first) {
                // Put back, or not computed ([`crate::trait_hold`]); the
                // reach is recorded above, and `bail` would do it again.
                return false;
            }
        } else if self.eval_replay.is_some() {
            // Instantiated or computed by an earlier unit of an evaluation
            // session's run: this request reaches it (spec/eval-session.md
            // §5.1 `Exc`).
            self.sess_reach_at(&crate::session::Key::Exc(first), at);
        }
        let exc = self.exc_of(first);
        if !matches!(exc, ExcSpec::Deferred(_)) {
            return exc.is_nothrow();
        }
        if depth > MAX_DEPTH || self.unparsed_exc.contains(&first) {
            return false;
        }
        if self.cmp_kind(first).is_some() {
            // In an evaluation session's run: a unit of its own (its
            // comparison's definition is located where it is defaulted, so
            // a reach replays it in the reach's context).
            let unit = self.sess_unit_begin_frameless();
            let nothrow = self.resolve_cmp_exc(first, !unobservable_implicit_ctor_dtor);
            self.sess_window_end(crate::session::Key::Exc(first), unit);
            return nothrow;
        }
        // An inheriting constructor: its inherited constructors, then
        // as a default constructor (clang
        // `ComputeInheritingCtorExceptionSpec`).
        let inherited = if self.inherited_ctor_base(first).is_some() {
            self.inherited_bases(first)
        } else {
            Vec::new()
        };
        let bail = |s: &mut Self| {
            if !unobservable_implicit_ctor_dtor {
                s.reach_part(crate::written_keys::OnDemandPart::ExceptionSpec, first);
            }
            false
        };
        let k = if inherited.is_empty() {
            let Some(k) = self.special_kind_of(first) else { return bail(self) };
            k
        } else {
            SpecialKind::DefaultCtor
        };
        let Some(ctx) = self.ast.decls.get(first).ctx() else { return bail(self) };
        let class = self.class_def(ctx);
        let cflags = self.ast.decls.get(class).flags();
        if cflags.contains(DeclFlags::INVALID) || cflags.contains(DeclFlags::DEPENDENT_CTX) {
            return bail(self);
        }
        // clang `EvaluateImplicitExceptionSpec`: under an
        // exception-specification context at the use (a nested one at the
        // subobject that calls it).
        let inst_depth = self.inst.stack.len();
        self.synth.push(SynthContext {
            member: first,
            kind: SynthKind::ExceptionSpec,
            loc: at,
            inst_depth,
        });
        if self.trait_computation_void() {
            // Computed at the next use ([`crate::trait_hold`]); the reach
            // is recorded as by every return that reads no value.
            self.synth.pop();
            return bail(self);
        }
        let step = self.begin_trait_step();
        // In an evaluation session's run: a unit of its own, under its
        // exception-specification context (spec/eval-session.md §5.1).
        let unit = self.sess_unit_begin_synth();
        // The computation is a lazy member extent (WP-5033 M3): it records
        // a miss of every part it reads, and charges the holder below, also
        // when this request does not look at the value (WP-5829).
        let me = self.begin_member_extent(first, true);
        let nothrow = self.implicit_nothrow(first, class, k, &inherited, depth);
        self.end_member_extent(me, None, crate::written_keys::MemberFact::ExceptionSpec);
        self.sess_window_end(crate::session::Key::Exc(first), unit);
        if self.synth_noted.get() == self.synth.len() {
            self.synth_noted.set(0);
        }
        self.synth.pop();
        if self.end_trait_step(step, None) {
            return false;
        }
        let spec = if nothrow {
            ExcSpec::BasicNoexcept
        } else {
            ExcSpec::NoexceptExpr { expr: self.noexcept_false(), value: NoexceptValue::False }
        };
        let redecls: Vec<DeclId> = self.ast.redecls_of(first).collect();
        for d in redecls {
            let Some(ty) = self.ast.decls.get(d).ty() else { continue };
            let t = self.with_exc_spec(ty, spec);
            self.ast.decls.set_ty(d, t);
            // Computed, not written (spec/ast.md §4.2; WP-2505).
            if self.ast.decls.function(d).is_some() {
                self.ast
                    .decls
                    .mark_function(d, kiln_ast::decl::FnSpec::new().with_exc_spec_computed(true));
            }
        }
        nothrow
    }

    /// The specification of `f` as written on its type: from C++17 the
    /// canonical type keeps only whether it is non-throwing, so a callee's
    /// `throw(E1)` (accepted under `-Wno-dynamic-exception-spec`) is read
    /// from the sugar, as clang's `ImplicitExceptionSpecification` reads
    /// the callee's `FunctionProtoType` (WP-1137).
    fn exc_of(&self, f: DeclId) -> ExcSpec {
        let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        self.written_exc_spec(ty)
    }

    /// The shared `false` of `noexcept(false)`.
    pub(crate) fn noexcept_false(&mut self) -> kiln_ast::ExprId {
        if let Some(e) = self.special.noexcept_false {
            return e;
        }
        let e = self.builder().bool_literal(QualType::BOOL, false, Loc::INVALID);
        self.special.noexcept_false = Some(e);
        e
    }

    /// [except.spec]/7-8 for member `f` of kind `k` of class `class`:
    /// whether every function it calls on a subobject is non-throwing
    /// (see [`Self::visit_implicit_callees`]).
    fn implicit_nothrow(
        &mut self,
        f: DeclId,
        class: DeclId,
        k: SpecialKind,
        inherited: &[crate::class::inhctor::InheritedBase],
        depth: usize,
    ) -> bool {
        // Every callee is visited, also after one that may throw: clang and
        // g++ instantiate the specification of each, so what a later
        // subobject reads, completes or defines is part of the computation
        // (WP-5829).
        let mut nothrow = true;
        let _ = self.visit_implicit_callees(f, class, k, inherited, &mut |s, c| {
            nothrow &= match c {
                Callee::Member(m, at) => s.resolve_exc(m, depth + 1, at),
                Callee::ThrowingInit => false,
            };
            true
        });
        nothrow
    }

    /// The exceptions the implicit (or defaulted-on-first-declaration)
    /// destructor or assignment operator `f` allows, as clang's
    /// `ImplicitExceptionSpecification` accumulates them before C++17:
    /// the union of the dynamic lists of the subobject members it calls,
    /// [`ImplicitThrows::Any`] once one of them may throw anything, and
    /// [`ImplicitThrows::Unknown`] when a callee's specification is
    /// dependent or not yet computed. Used by the overrider check
    /// ([except.spec]/5 in C++14), which kiln's `noexcept`/`noexcept(false)`
    /// resolution cannot answer for a base with a type list.
    pub(crate) fn implicit_thrown_types(&mut self, f: DeclId) -> ImplicitThrows {
        let first = self.ast.first(f);
        let Some(k) = self.special_kind_of(first) else { return ImplicitThrows::Unknown };
        if !matches!(k, SpecialKind::Dtor | SpecialKind::CopyAssign | SpecialKind::MoveAssign) {
            return ImplicitThrows::Unknown;
        }
        let Some(ctx) = self.ast.decls.get(first).ctx() else { return ImplicitThrows::Unknown };
        let class = self.class_def(ctx);
        let cflags = self.ast.decls.get(class).flags();
        if cflags.contains(DeclFlags::INVALID) || cflags.contains(DeclFlags::DEPENDENT_CTX) {
            return ImplicitThrows::Unknown;
        }
        let mut out = ImplicitThrows::List(Vec::new());
        self.visit_implicit_callees(first, class, k, &[], &mut |s, c| {
            let Callee::Member(m, at) = c else {
                out = ImplicitThrows::Any;
                return false;
            };
            s.resolve_exc(m, 1, at);
            match s.exc_of(s.ast.first(m)) {
                ExcSpec::Dynamic(l) => {
                    if let ImplicitThrows::List(v) = &mut out {
                        for &t in s.ast.types.type_list_types(l) {
                            if !v.iter().any(|&x| s.ast.types.same_type(x, t)) {
                                v.push(t);
                            }
                        }
                    }
                    true
                }
                ExcSpec::Deferred(_)
                | ExcSpec::DependentNoexcept(_)
                | ExcSpec::NoexceptExpr { value: NoexceptValue::Dependent(_), .. } => {
                    out = ImplicitThrows::Unknown;
                    false
                }
                e if e.is_nothrow() => true,
                _ => {
                    out = ImplicitThrows::Any;
                    false
                }
            }
        });
        out
    }

    /// The exception specification the destructor `f` of a non-dependent
    /// class gets when it is declared without one ([except.spec]/8; clang
    /// `ImplicitExceptionSpecification`, `AdjustDestructorExceptionSpec`):
    /// non-throwing, the union of its callees' dynamic lists, or
    /// potentially-throwing (`None` here, clang's `noexcept(false)`).
    /// `None` (the Option) when a callee's specification is not known.
    pub(crate) fn implicit_dtor_exc(&mut self, f: DeclId) -> Option<ExcSpec> {
        match self.implicit_thrown_types(f) {
            ImplicitThrows::Unknown => None,
            ImplicitThrows::Any => Some(ExcSpec::None),
            ImplicitThrows::List(v) if v.is_empty() => Some(ExcSpec::BasicNoexcept),
            ImplicitThrows::List(v) => Some(ExcSpec::Dynamic(self.ast.types.type_list(&v))),
        }
    }

    /// The functions special member `f` of kind `k` of class `class`
    /// calls on its subobjects, in order, each passed to `visit` with
    /// the subobject's location until `visit` returns false (the result
    /// is then false): clang's `SpecialMemberExceptionSpecInfo` visits
    /// the potentially constructed bases for a constructor (all bases
    /// otherwise) and every field; a default constructor looks at
    /// default member initializers instead of the members' default
    /// constructors (a potentially-throwing one is
    /// [`Callee::ThrowingInit`]). Destructors of subobjects do not
    /// affect a constructor (clang 19). A subobject with no selected
    /// member is skipped (the enclosing member is then deleted).
    fn visit_implicit_callees(
        &mut self,
        f: DeclId,
        class: DeclId,
        k: SpecialKind,
        inherited: &[crate::class::inhctor::InheritedBase],
        visit: &mut dyn FnMut(&mut Self, Callee) -> bool,
    ) -> bool {
        use SpecialKind as K;
        if k == K::DefaultCtor {
            self.exc_spec_needs_unparsed_inits(f, class);
        }
        let const_arg = matches!(k, K::CopyCtor | K::CopyAssign) && self.copy_param_is_const_ref(f);
        let bases: Vec<BaseSpec> = self.ast.decls.bases(class, &self.ast.lists).copied().collect();
        let mut subs: Vec<BaseSpec> = bases.iter().filter(|b| !b.is_virtual).copied().collect();
        if !k.is_ctor() || !self.defn_bits(class).contains(DefinitionBits::ABSTRACT) {
            subs.extend(self.virtual_bases(class).into_iter().map(|x| x.1));
        }
        for b in subs {
            let Some(bc) = self.base_class(&b) else { continue };
            let first = self.ast.first(bc);
            // clang `getSubobjectLoc`.
            let at = b.loc;
            if let Some(ib) = inherited.iter().find(|ib| ib.base == first) {
                if !visit(self, Callee::Member(ib.ctor, at)) {
                    return false;
                }
                continue;
            }
            let rhs = if const_arg { Quals::CONST } else { Quals::NONE };
            let bplace = self.base_type_performer(class, bc);
            if !self.with_selection_place(bplace, |s| {
                s.visit_exc_subobject(bc, k, rhs, Quals::NONE, at, visit)
            }) {
                return false;
            }
        }
        for fld in self.special_fields(class) {
            // In a session's run, a use of one already instantiated
            // reaches it (spec/eval-session.md §5.1 `Nsdmi`).
            if k == K::DefaultCtor
                && (self.inst.deferred_nsdmis.contains_key(&fld) || self.eval_replay.is_some())
            {
                // clang `BuildCXXDefaultInitExpr` instantiates it, from
                // the constructor, under the exception-specification
                // context.
                let poi = self.ast.decls.get(f).loc();
                self.instantiate_nsdmi(fld, poi);
            }
            let at = self.ast.decls.get(fld).loc();
            if self.ast.decls.get(fld).has(DeclFlags::INVALID) {
                continue;
            }
            if k == K::DefaultCtor && self.field_has_nsdmi(fld) {
                let init = self.ast.decls.field(fld).and_then(|x| x.init);
                let Some(init_e) = init else { continue };
                // The initializer and the specifications `can_throw` reads
                // are parts of this computation (WP-5033 M3).
                self.reach_part(crate::written_keys::OnDemandPart::DefaultMemberInit, fld);
                self.trait_operation_walk(init_e, true);
                if init.is_some_and(|e| self.can_throw(e)) && !visit(self, Callee::ThrowingInit) {
                    return false;
                }
                continue;
            }
            let fty = self.ast.decls.get(fld).ty().unwrap_or(QualType::ERROR);
            let elem = self.base_element(fty);
            if self.ast.types.is_reference(elem) {
                continue;
            }
            let Some(rec) = self.element_class(elem) else { continue };
            let quals = self.ast.types.effective_quals(elem) & Quals::CV;
            let rhs = match k {
                K::DefaultCtor | K::Dtor => Quals::NONE,
                _ if const_arg && !self.field_is_mutable(fld) => quals | Quals::CONST,
                _ => quals,
            };
            let lhs = if k.is_assign() { quals } else { Quals::NONE };
            if !self.with_field_selection_place(fld, |s| {
                s.visit_exc_subobject(rec, k, rhs, lhs, at, visit)
            }) {
                return false;
            }
        }
        true
    }

    /// Default member initializers of `class` needed by the implicit
    /// exception specification of default constructor `f` before they
    /// are parsed ([class.mem.general]/8; clang's `BuildCXXDefaultInitExpr`
    /// from `SpecialMemberExceptionSpecInfo`): each diagnosed at `f`, under
    /// one exception-specification context note at the use. The
    /// fields become invalid, so the constructor's definition skips them
    /// quietly (no cascade from the definition or its constant
    /// evaluation). Reported before the bases are visited, under the
    /// context [`Sema::resolve_exception_spec`] pushed. A specialization's
    /// initializer awaiting lazy instantiation was parsed in its pattern.
    fn exc_spec_needs_unparsed_inits(&mut self, f: DeclId, class: DeclId) {
        let unparsed: Vec<DeclId> = self
            .special_fields_iter(class)
            .filter(|&fld| {
                !self.ast.decls.get(fld).has(DeclFlags::INVALID)
                    && self.field_has_nsdmi(fld)
                    && self.ast.decls.field(fld).and_then(|x| x.init).is_none()
                    && !self.inst.deferred_nsdmis.contains_key(&fld)
            })
            .collect();
        if unparsed.is_empty() {
            return;
        }
        let loc = self.ast.decls.get(f).loc();
        for fld in unparsed {
            self.default_member_init_not_yet_parsed(fld, loc);
        }
    }

    /// `visit` on the member of kind `k` selected for a subobject of
    /// class `rec` (true, not visited, when none is selected).
    fn visit_exc_subobject(
        &mut self,
        rec: DeclId,
        k: SpecialKind,
        rhs: Quals,
        lhs: Quals,
        at: Loc,
        visit: &mut dyn FnMut(&mut Self, Callee) -> bool,
    ) -> bool {
        match self.select_special(rec, k, rhs, lhs) {
            Selected::Found(m) | Selected::Deleted(m) => visit(self, Callee::Member(m, at)),
            _ => true,
        }
    }
}

/// A function an implicit special member calls on a subobject
/// ([`Sema::visit_implicit_callees`]).
#[derive(Clone, Copy)]
enum Callee {
    /// The selected special member of a base or member subobject (or an
    /// inherited constructor), with the subobject's location.
    Member(DeclId, Loc),
    /// A potentially-throwing default member initializer.
    ThrowingInit,
}

/// What an implicit special member may throw before C++17
/// ([`Sema::implicit_thrown_types`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum ImplicitThrows {
    /// A callee's specification is dependent or not computed.
    Unknown,
    /// Any exception.
    Any,
    /// The listed types (none: non-throwing).
    List(Vec<QualType>),
}
