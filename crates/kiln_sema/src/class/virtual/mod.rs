//! Virtual functions (WP-078a; [class.virtual], [class.abstract],
//! [expr.dynamic.cast], spec/sema-class.md §3.5 and §8): what a member
//! function overrides and the checks on it at its declaration
//! (this file), the subobject graph and final overriders (`graph`), the
//! checks at a class's `}` and after its complete-class contexts
//! (`complete`), abstract-class use sites (`abstract_`) and
//! `dynamic_cast` (`cast`).
//!
//! Virtual-ness and the virt-specifier bits are fixed when the function
//! is created (`FnSpec` is set once), so [`Sema::virtual_decl`] runs
//! before `DeclBuilder::function` and [`Sema::finish_virtual_decl`]
//! right after it.

mod abstract_;
mod cast;
mod complete;
mod graph;
mod used;

use kiln_ast::decl::{DeclFlags, FnSpec, FnStorage};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::types::{ExcSpec, FuncProto, NoexceptValue, Quals, TypeFlags, TypeView};
use kiln_ast::{DeclId, ListId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use crate::Sema;
use crate::class::special::ImplicitThrows;
use crate::conv::bases::{self, BaseSearch};
use crate::declspec::{DeclSpec, Declarator};
use crate::type_diff::DiffArgs as _;

pub(crate) use abstract_::AbstractUse;
pub(crate) use graph::ensure_virtuals;
pub(crate) use graph::{is_method_kind, is_pure, is_virtual, overridden};

/// Where a member function is declared, for [`Sema::virtual_decl`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct VirtualSite {
    /// The class (its definition) for a member function.
    pub class: DeclId,
    /// A member function (declared in, or defined outside, its class).
    pub method: bool,
    /// Declared inside its class definition (not a friend).
    pub in_class: bool,
    /// A friend declaration.
    pub friend: bool,
    /// The previous declaration it redeclares, if any.
    pub prev: Option<DeclId>,
    /// The declared name.
    pub name: DeclName,
}

/// What [`Sema::virtual_decl`] decided, applied by
/// [`Sema::finish_virtual_decl`] once the function exists.
#[derive(Clone, Debug, Default)]
pub(crate) struct VirtualDecl {
    /// The virtual functions it overrides (first declarations).
    overridden: Vec<DeclId>,
    /// The overridden list of the previous declaration, shared by a
    /// redeclaration.
    inherited: Option<ListId>,
    /// The declaration is invalid (`override`/`final` on a function that
    /// hides a virtual function).
    invalid: bool,
    /// Where `override` and `final` were written on a member whose
    /// override control is checked at instantiation (a dependent class
    /// or type): recorded on the pattern so the instantiation's
    /// diagnostics point at the specifier, as clang's `OverrideAttr` /
    /// `FinalAttr` locations do.
    deferred_locs: Option<(Option<Loc>, Option<Loc>)>,
}

impl Sema<'_, '_> {
    /// The virtual-function processing of a function declaration
    /// ([class.virtual], [class.abstract]/2, [dcl.fct.spec]): sets the
    /// `virtual`/`pure`/`override`/`final` bits of `spec`, finds the
    /// functions it overrides and runs the checks clang runs at the
    /// declaration (`AddOverriddenMethods`, `CheckOverrideControl`, the
    /// covariant return and `final` checks).
    pub(crate) fn virtual_decl(
        &mut self,
        ds: &DeclSpec,
        d: &Declarator,
        ty: QualType,
        site: VirtualSite,
        spec: &mut FnSpec,
    ) -> VirtualDecl {
        let mut out = VirtualDecl::default();
        let is_static = spec.storage() == FnStorage::Static;
        // `virtual` ([dcl.fct.spec]/2, [class.virtual]).
        if let Some(vloc) = ds.virtual_ {
            if site.friend {
                let msg = self.diag(DiagId::parse_friend_decl_spec, vloc).arg("virtual");
                self.emit(msg);
            } else if !site.method || is_static {
                self.error(DiagId::sema_virtual_not_member_fn, vloc);
            } else if !site.in_class {
                self.error(DiagId::sema_virtual_out_of_class, vloc);
            } else if self.is_union(site.class) {
                // [class.union.general]/2: a union has no virtual
                // functions (clang `err_virtual_in_union`, which wins
                // over the template rule below); the function is
                // declared non-virtual and invalid.
                self.error(DiagId::sema_union_virtual, vloc);
                out.invalid = true;
            } else if self.templ.cur.is_some() {
                // [temp.mem]/3: a member function template is not virtual
                // (clang `err_virtual_member_function_template`; the
                // function is then declared non-virtual).
                let span = kiln_source::Span::new(vloc, vloc.with_offset(7));
                let d = self
                    .diag(DiagId::sema_virtual_member_function_template, vloc)
                    .range(span)
                    .fixit(kiln_diag::FixIt::remove(span));
                self.emit(d);
            } else {
                *spec = spec.with_virtual(true).with_virtual_written(true);
            }
        }
        // A redeclaration (out-of-class definition) of a virtual function.
        if let Some(p) = site.prev
            && site.method
            && is_virtual(&self.ast, p)
        {
            *spec = spec.with_virtual(true);
            if is_pure(&self.ast, p) {
                *spec = spec.with_pure(true);
            }
            out.inherited = self.ast.decls.cold.overrides.get(self.ast.first(p)).copied();
        }
        // [class.virtual]/2: a function with the same name,
        // parameter-type-list, cv- and ref-qualifiers as a virtual
        // function of a base overrides it.
        // A static member function also "overrides" (diagnosed at `}`).
        // A member function template overrides nothing ([temp.mem]/4;
        // clang skips `AddOverriddenMethods` for a described template).
        if site.method
            && site.in_class
            && !site.friend
            && d.explicit_object.is_none()
            && site.prev.is_none()
            && self.templ.cur.is_none()
        {
            out.overridden = if matches!(
                self.ast.names.view(site.name),
                kiln_ast::names::DeclNameView::Destructor(_)
            ) {
                // [class.virtual]/7: a destructor overrides the base
                // classes' virtual destructors, whatever their names.
                self.overridden_destructors(site.class)
            } else {
                self.overridden_methods(site.class, site.name, ty)
            };
            if !is_static && (self.std < kiln_lex::Std::Cxx23 || self.clang_compat >= 22) {
                self.check_override_ref_mix(site.class, site.name, ty, d.name_loc());
            }
            if !out.overridden.is_empty() && !is_static {
                *spec = spec.with_virtual(true);
            }
            for &o in &out.overridden.clone() {
                // clang 19 runs both checks for every overridden function.
                if !is_static {
                    self.check_override_cc(site.name, d.name_loc(), ty, o);
                }
                self.check_override_return(site.name, d.name_loc(), ty, o);
                self.check_overrides_final(site.name, d.name_loc(), o);
            }
        }
        // CWG2553 ([class.virtual]/2, [dcl.fct]/6): an explicit object
        // member function whose other parameters match a base's virtual
        // function would override it, and a virtual function cannot have
        // an explicit object parameter (clang `CheckExplicitObjectOverride`,
        // at the object parameter, noting each overridden function; the
        // declaration is invalid, so -Woverloaded-virtual skips it).
        if let Some(this_loc) =
            d.function_params().and_then(|ps| ps.first()).and_then(|p| p.explicit_object)
            && site.method
            && site.in_class
            && !site.friend
            && site.prev.is_none()
            && self.templ.cur.is_none()
            && !is_static
            && ds.virtual_.is_none()
        {
            for o in self.explicit_object_overridden(site.class, site.name, ty) {
                let msg = self
                    .diag(DiagId::sema_explicit_object_param_nonmember, this_loc)
                    .arg(1u8)
                    .arg(0u8)
                    .with_note(self.overridden_note(o));
                self.emit(msg);
                out.invalid = true;
            }
        }
        self.check_override_control(d, ty, site, spec, &mut out);
        // [class.abstract]/2: a pure-specifier on a virtual function.
        if let Some(_zero) = d.pure {
            if site.friend {
                // [class.mem.general]/1: a pure-specifier appears only in
                // a member-declarator, and a friend declaration declares
                // no member (clang `err_pure_friend`; the friend is
                // still declared).
                self.error(DiagId::sema_pure_friend, d.name_loc());
            } else if spec.is_virtual() || (site.method && self.in_dependent_class(site.class)) {
                // clang `CheckPureMethod`: in a dependent class the
                // function may override one of a dependent base, so it is
                // checked when the class is instantiated (the
                // instantiation is declared pure again).
                *spec = spec.with_pure(true);
            } else if !out.invalid {
                let msg = self
                    .diag(DiagId::sema_pure_not_virtual, d.name_loc())
                    .arg(self.decl_name_str(site.name));
                self.emit(msg);
            }
        }
        out
    }

    /// The function specifiers on a declarator that declares no function
    /// (clang `DiagnoseFunctionSpecifiers`, spec/sema.md "Function
    /// specifiers on an object"): `virtual` ([dcl.fct.spec]/2), then
    /// `explicit` ([dcl.fct.spec]/3) when `explicit` is set, then C11
    /// `_Noreturn`, each at its location; and `override` and `final`
    /// ([class.mem.general]/7). The one check of a variable, a typedef,
    /// a for-range-declaration and a structured binding declaration
    /// (which may also be a for-range-declaration or the declaration of
    /// an expansion statement); a condition's are the parser's
    /// (`reject_type_name_specifiers`).
    pub(crate) fn function_specifiers_on_object(
        &mut self,
        ds: &DeclSpec,
        d: &Declarator,
        explicit: bool,
    ) {
        if let Some(l) = ds.virtual_ {
            self.error(DiagId::sema_virtual_not_member_fn, l);
        }
        if explicit && let Some(l) = ds.explicit {
            self.error(DiagId::sema_explicit_non_function, l);
        }
        if let Some(l) = ds.noreturn {
            self.error(DiagId::sema_noreturn_non_function, l);
        }
        for (at, kw) in [(d.virt_override, "override"), (d.virt_final, "final")] {
            if let Some(l) = at {
                let msg = self.diag(DiagId::sema_virt_spec_not_virtual, l).arg(kw);
                self.emit(msg);
            }
        }
    }

    /// Records what `f` overrides (spec/sema-class.md `overrides`) and
    /// marks it invalid if [`Sema::virtual_decl`] said so.
    pub(crate) fn finish_virtual_decl(&mut self, f: DeclId, v: &VirtualDecl) {
        if !v.overridden.is_empty() {
            let _ = self.builder().set_overrides(f, &v.overridden);
        } else if let Some(l) = v.inherited
            && !self.ast.decls.cold.overrides.contains(f)
        {
            let _ = self.ast.decls.cold.overrides.insert(f, l);
        }
        if v.invalid {
            self.invalidate(f);
        }
        if let Some(locs) = v.deferred_locs {
            self.virt_spec_locs.insert(f, locs);
        }
    }

    /// clang `CheckOverrideControl`: `override`/`final` on a function that
    /// is not virtual.
    fn check_override_control(
        &mut self,
        d: &Declarator,
        ty: QualType,
        site: VirtualSite,
        spec: &mut FnSpec,
        out: &mut VirtualDecl,
    ) {
        let (ov, fin) = (d.virt_override, d.virt_final);
        if ov.is_none() && fin.is_none() {
            return;
        }
        // clang `CheckOverrideControl`: an instance member function of a
        // class with a dependent base, or of a dependent type, is checked
        // at instantiation ([temp.res.general]/6).
        if site.method
            && spec.storage() != FnStorage::Static
            && (self.is_dependent_type(ty) || self.has_dependent_bases(site.class))
        {
            *spec = spec.with_override(ov.is_some()).with_final(fin.is_some());
            out.deferred_locs = Some((ov, fin));
            return;
        }
        // clang `CXXMethodDecl::isVirtual`: a function that overrides one
        // is virtual for these checks even when it is static (that
        // mismatch is diagnosed at `}`, `report_override_mismatch`), so
        // `static void f() override;` keeps its specifier.
        let virt = spec.is_virtual() || (site.method && !out.overridden.is_empty());
        if site.method && !virt {
            let hidden = self.hidden_virtuals(site.class, site.name, ty, &[]);
            if !hidden.is_empty() {
                let (loc, kw) = match ov {
                    Some(l) => (l, "override"),
                    None => (fin.unwrap_or_else(|| d.name_loc()), "final"),
                };
                let msg = self
                    .diag(DiagId::sema_virt_spec_hides_virtual, loc)
                    .arg(kw)
                    .arg(u8::from(hidden.len() > 1));
                let msg = self.hidden_virtual_notes(msg, ty, &hidden);
                self.emit(msg);
                *spec = spec.with_override(ov.is_some()).with_final(fin.is_some());
                out.invalid = true;
                return;
            }
        }
        if !site.method || !virt {
            for (at, kw) in [(ov, "override"), (fin, "final")] {
                if let Some(l) = at {
                    let msg = self.diag(DiagId::sema_virt_spec_not_virtual, l).arg(kw);
                    self.emit(msg);
                }
            }
            return;
        }
        *spec = spec.with_override(ov.is_some()).with_final(fin.is_some());
        if ov.is_some() && out.overridden.is_empty() && out.inherited.is_none() && site.in_class {
            let msg = self
                .diag(DiagId::sema_override_not_overriding, d.name_loc())
                .arg(self.decl_name_str(site.name));
            self.emit(msg);
        }
    }

    /// Whether class `c` is a dependent context ([temp.dep.type]; clang
    /// `isDependentContext`): it, or a class or function enclosing it,
    /// is a template pattern.
    pub(crate) fn in_dependent_class(&self, c: DeclId) -> bool {
        let mut cur = Some(c);
        while let Some(d) = cur {
            let first = self.ast.first(d);
            if self.ast.described_template(first).is_some()
                || self.ast.partial_spec_info(first).is_some()
            {
                return true;
            }
            cur = self.ast.decls.get(d).ctx();
        }
        false
    }

    /// Whether class `c` (or transitively any base of it) has a dependent base
    /// ([temp.dep.type]; clang `CXXRecordDecl::hasAnyDependentBases`).
    pub(crate) fn has_dependent_bases(&self, c: DeclId) -> bool {
        self.has_dependent_bases_in(c, 0)
    }

    /// The virtual functions a member function named `name` of type `ty`
    /// declared in `class` overrides ([class.virtual]/2; clang
    /// `AddOverriddenMethods`): for each base, the first virtual function
    /// with that name that it does not overload; the search does not go
    /// below a base where one is found. First declarations.
    pub(crate) fn overridden_methods(
        &self,
        class: DeclId,
        name: DeclName,
        ty: QualType,
    ) -> Vec<DeclId> {
        let mut out = Vec::new();
        let mut seen_v = FxHashSet::default();
        self.overridden_walk(class, &mut seen_v, 0, &mut |s, b| {
            for x in s.ast.lookup_local(b, name).iter() {
                if !is_method_kind(s.kind_of(x)) {
                    continue;
                }
                let m = s.ast.first(x);
                if !is_virtual(&s.ast, m) {
                    continue;
                }
                let mty = s.ast.decls.get(m).ty().unwrap_or(QualType::ERROR);
                if s.is_method_overload(ty, mty) {
                    continue;
                }
                if !out.contains(&m) {
                    out.push(m);
                }
                return true;
            }
            false
        });
        out
    }

    /// [`Sema::overridden_methods`] for an explicit object member
    /// function of type `ty` (CWG2553; clang `IsOverride`'s override
    /// rules): its parameters after the object parameter and its
    /// variadic-ness match, whatever the object parameter's type and the
    /// base function's cv- and ref-qualifiers.
    fn explicit_object_overridden(
        &self,
        class: DeclId,
        name: DeclName,
        ty: QualType,
    ) -> Vec<DeclId> {
        let t = &self.ast.types;
        let Some(pa) = t.proto(ty) else { return Vec::new() };
        let Some((_, xa)) = t.params(pa).split_first() else { return Vec::new() };
        let va = pa.info().variadic();
        let mut out = Vec::new();
        let mut seen_v = FxHashSet::default();
        self.overridden_walk(class, &mut seen_v, 0, &mut |s, b| {
            for x in s.ast.lookup_local(b, name).iter() {
                if !is_method_kind(s.kind_of(x)) {
                    continue;
                }
                let m = s.ast.first(x);
                if !is_virtual(&s.ast, m) {
                    continue;
                }
                let mty = s.ast.decls.get(m).ty().unwrap_or(QualType::ERROR);
                let t = &s.ast.types;
                let Some(pb) = t.proto(mty) else { continue };
                let xb = t.params(pb);
                if xa.len() != xb.len()
                    || !xa.iter().zip(xb).all(|(x, y)| t.same_type(*x, *y))
                    || va != pb.info().variadic()
                {
                    continue;
                }
                if !out.contains(&m) {
                    out.push(m);
                }
                return true;
            }
            false
        });
        out
    }

    /// The virtual destructors a destructor of `class` overrides
    /// ([class.virtual]/7; for WP-067a's destructor declarations): each
    /// base's destructor, if virtual.
    pub(crate) fn overridden_destructors(&self, class: DeclId) -> Vec<DeclId> {
        let mut out = Vec::new();
        let mut seen_v = FxHashSet::default();
        self.overridden_walk(class, &mut seen_v, 0, &mut |s, b| match s
            .ast
            .destructor(b)
            .map(|x| s.ast.first(x))
        {
            Some(m) if is_virtual(&s.ast, m) => {
                if !out.contains(&m) {
                    out.push(m);
                }
                true
            }
            _ => false,
        });
        out
    }

    /// Visits the bases of `class` depth-first, left to right (a virtual
    /// base once), not descending below a base where `visit` returns
    /// true.
    pub(crate) fn overridden_walk(
        &self,
        class: DeclId,
        seen_v: &mut FxHashSet<DeclId>,
        depth: usize,
        visit: &mut dyn FnMut(&Self, DeclId) -> bool,
    ) {
        if depth > 1024 {
            return;
        }
        // This walk builds override metadata or diagnoses an invalid
        // override. Readers of the completed virtual properties account
        // for the base closure through B.
        let direct_bases = {
            let _quiet = kiln_ast::ast::base_read_audit_quiet();
            graph::direct_bases(&self.ast, class)
        };
        for b in direct_bases {
            if b.is_virtual && !seen_v.insert(b.class) {
                continue;
            }
            let Some(def) = self.ast.definition(b.class) else { continue };
            if !visit(self, def) {
                self.overridden_walk(def, seen_v, depth + 1, visit);
            }
        }
    }

    /// clang `IsOverload` for two member functions with the same name:
    /// true if their parameter-type-lists, variadic-ness, cv- or
    /// ref-qualifiers differ (the return type does not matter).
    pub(crate) fn is_method_overload(&self, a: QualType, b: QualType) -> bool {
        let t = &self.ast.types;
        let (Some(pa), Some(pb)) = (t.proto(a), t.proto(b)) else { return true };
        let (ia, ib) = (pa.info(), pb.info());
        let (xa, xb) = (t.params(pa), t.params(pb));
        xa.len() != xb.len()
            || !xa.iter().zip(xb).all(|(x, y)| t.same_type(*x, *y))
            || ia.variadic() != ib.variadic()
            || ia.this_quals() != ib.this_quals()
            || ia.ref_qual() != ib.ref_qual()
    }

    /// `declaration of 'f' overrides a 'final' function`
    /// ([class.virtual]/4).
    fn check_overrides_final(&mut self, name: DeclName, at: Loc, o: DeclId) {
        let fin = self.ast.decls.function(o).is_some_and(|f| f.spec.is_final());
        if fin {
            let msg = self
                .diag(DiagId::sema_overrides_final, at)
                .arg(self.decl_name_str(name))
                .with_note(self.overridden_note(o))
                // One error per overridden function, as clang
                // (spec/diag.md §7.4 opt-out).
                .allow_duplicate();
            self.emit(msg);
        }
    }

    /// The checks on an implicitly declared destructor or copy or move
    /// assignment operator `f` (of kind `kind`, type `ty`, declared at
    /// its class's location `at`) that overrides `overridden`
    /// ([class.virtual]/4, /8): the calling convention and return type
    /// of each overridden function and its `final`, as for a declared
    /// overrider, under
    /// clang's `while declaring the implicit ... for 'C'` context note
    /// (clang `DeclareImplicitCopyAssignment` → `CheckFunctionDeclaration`
    /// → `AddOverriddenMethods`, under `DeclaringSpecialMember`).
    pub(crate) fn check_implicit_overrider(
        &mut self,
        f: DeclId,
        kind: crate::class::special::SpecialKind,
        ty: QualType,
        at: Loc,
        overridden: &[DeclId],
    ) {
        use crate::class::special::{SynthContext, SynthKind};
        if overridden.is_empty() {
            return;
        }
        let name = self.ast.decls.get(f).name();
        let already = self.synth.last().is_some_and(|c| {
            c.member == f
                && c.kind == SynthKind::Declaring(kind)
                && c.inst_depth == self.inst.stack.len()
        });
        if !already {
            let inst_depth = self.inst.stack.len();
            self.synth.push(SynthContext {
                member: f,
                kind: SynthKind::Declaring(kind),
                loc: at,
                inst_depth,
            });
        }
        for &o in overridden {
            // As for a declared overrider: calling convention, return
            // type, `final`, each for every overridden function.
            self.check_override_cc(name, at, ty, o);
            self.check_override_return(name, at, ty, o);
            self.check_overrides_final(name, at, o);
        }
        if !already {
            if self.synth_noted.get() == self.synth.len() {
                self.synth_noted.set(0);
            }
            self.synth.pop();
        }
    }

    /// clang `CheckOverridingFunctionAttributes`: an overrider has the
    /// SME attributes (checked first, WP-1426) and the calling convention
    /// of the function it overrides (WP-808).
    fn check_override_cc(&mut self, name: DeclName, at: Loc, ty: QualType, o: DeclId) {
        let shown = self.decl_name_str(name);
        if self.check_override_sme(shown, at, ty, o) {
            return;
        }
        let oty = self.ast.decls.get(o).ty().unwrap_or(QualType::ERROR);
        let cc = |s: &Self, t: QualType| s.ast.types.proto(t).map(|p| p.info().cc());
        if cc(self, ty) == cc(self, oty) {
            return;
        }
        let msg = self
            .diag(DiagId::sema_conflicting_overriding_cc, at)
            .arg(self.decl_name_str(name))
            .arg(format!("'{}'", self.ty_str(ty)))
            .arg(format!("'{}'", self.ty_str(oty)))
            .with_note(self.overridden_note(o));
        self.emit(msg);
    }

    /// `overridden virtual function is here`.
    pub(crate) fn overridden_note(&self, o: DeclId) -> Diag {
        self.diag(DiagId::note_overridden_virtual, self.ast.decls.get(o).loc())
    }

    /// The written (sugared) return type of function type `q`.
    pub(crate) fn written_ret(&self, q: QualType) -> Option<QualType> {
        let t = &self.ast.types;
        t.proto_of(q.ty()).or_else(|| t.proto(q)).map(FuncProto::ret)
    }

    /// clang `CheckOverridingFunctionReturnType` ([class.virtual]/8):
    /// false (and diagnosed) if the return type of the overrider (`ty`)
    /// is neither the same as nor covariant with that of `o`.
    fn check_override_return(&mut self, name: DeclName, at: Loc, ty: QualType, o: DeclId) -> bool {
        let oty = self.ast.decls.get(o).ty().unwrap_or(QualType::ERROR);
        let (Some(nr), Some(or)) = (self.written_ret(ty), self.written_ret(oty)) else {
            return true;
        };
        // clang `CheckOverridingFunctionReturnType`: a dependent return
        // type is checked at instantiation.
        let skip = |s: &Self, t| s.is_error_type(t) || s.is_dependent_type(t);
        if self.ast.types.same_type(nr, or) || skip(self, nr) || skip(self, or) {
            return true;
        }
        let nm = self.decl_name_str(name);
        let classes = match (self.ast.types.canonical_view(nr), self.ast.types.canonical_view(or)) {
            (TypeView::Pointer(a), TypeView::Pointer(b))
            | (TypeView::LValueRef(a), TypeView::LValueRef(b))
            | (TypeView::RValueRef(a), TypeView::RValueRef(b)) => Some((a, b)),
            _ => None,
        };
        // clang 22: only a pointer or reference to a class (not a union
        // or a non-class type) can be covariant; anything else simply
        // differs.
        let classes = classes.filter(|&(nc, _)| {
            self.clang_compat < 22
                || self.ast.types.as_record(nc).is_some_and(|r| !self.is_union(r))
        });
        let Some((nc, oc)) = classes else {
            let msg = self
                .diag(DiagId::sema_override_return_differs, at)
                .arg(nm)
                .diff_args(self, nr, or)
                .with_note(self.overridden_note(o))
                .allow_duplicate();
            self.emit(msg);
            return false;
        };
        if !self.ast.types.same_unqualified(nc, oc) {
            // [class.virtual]/8: a differing class type must be complete
            // (or the class being defined).
            if let Some(nrec) = self.ast.types.as_record(nc) {
                let being_defined =
                    self.defining.iter().any(|&x| self.ast.first(x) == self.ast.first(nrec));
                if !being_defined && !self.require_complete(nc, at) {
                    let msg = self
                        .diag(DiagId::sema_covariant_return_incomplete, at)
                        .arg(nm)
                        .arg(self.ty_arg(nc));
                    let msg = self.incomplete_note(msg, nc);
                    self.emit(msg);
                    return false;
                }
            }
            let recs = self.ast.types.as_record(nc).zip(self.ast.types.as_record(oc));
            let search = recs
                .map_or(BaseSearch::NotDerived, |(nrec, orec)| bases::find_base(self, nrec, orec));
            match search {
                BaseSearch::NotDerived => {
                    let msg = self
                        .diag(DiagId::sema_covariant_return_not_derived, at)
                        .arg(nm)
                        .diff_args(self, nr, or)
                        .with_note(self.overridden_note(o));
                    self.emit(msg);
                    return false;
                }
                BaseSearch::Ambiguous(paths) => {
                    let ncu = self.ast.types.canonical(nc).without_quals();
                    let ocu = self.ast.types.canonical(oc).without_quals();
                    let msg = self
                        .diag(DiagId::sema_covariant_return_ambiguous, at)
                        .arg(nm)
                        .arg(self.ty_arg(ncu))
                        .arg(self.ty_arg(ocu))
                        .arg(bases::ambiguous_paths_string(self, nc, &paths))
                        .with_note(self.overridden_note(o));
                    self.emit(msg);
                    return false;
                }
                BaseSearch::Unique(path) => {
                    let ncu = self.ast.types.canonical(nc).without_quals();
                    let ocu = self.ast.types.canonical(oc).without_quals();
                    if !self.check_covariant_base_access(ncu, ocu, &path, at) {
                        return false;
                    }
                }
            }
        }
        let t = &self.ast.types;
        if t.canonical(nr).quals() != t.canonical(or).quals() {
            let msg = self
                .diag(DiagId::sema_covariant_return_quals, at)
                .arg(nm)
                .diff_args(self, nr, or)
                .with_note(self.overridden_note(o));
            self.emit(msg);
            return false;
        }
        let (nq, oq) = (t.effective_quals(nc), t.effective_quals(oc));
        if nq != oq && nq.contains(oq) {
            let msg = self
                .diag(DiagId::sema_covariant_return_more_qualified, at)
                .arg(nm)
                .diff_args(self, nr, or)
                .with_note(self.overridden_note(o));
            self.emit(msg);
            return false;
        }
        true
    }

    /// The virtual functions of the bases of `class` that a member
    /// function named `name` of type `ty` hides without overriding them
    /// (clang `FindHiddenVirtualMethods`; identifier names only).
    /// `own` are the class's own declarations of the name to consider
    /// (empty: look them up).
    pub(crate) fn hidden_virtuals(
        &self,
        class: DeclId,
        name: DeclName,
        ty: QualType,
        own: &[DeclId],
    ) -> Vec<DeclId> {
        if name.as_ident().is_none() {
            return Vec::new();
        }
        // The roots of what the class's own declarations override, and
        // the targets of its using-declarations: not hidden.
        let mut keep: Vec<DeclId> = Vec::new();
        let own: Vec<DeclId> = if own.is_empty() {
            self.ast.lookup_local(class, name).iter().collect()
        } else {
            own.to_vec()
        };
        for x in own {
            let x = self.ast.strip_shadow(x);
            if is_method_kind(self.kind_of(x)) {
                self.most_overridden(self.ast.first(x), &mut keep, 0);
            }
        }
        let mut out: Vec<DeclId> = Vec::new();
        self.hidden_walk(class, name, ty, &keep, &mut out, 0);
        out
    }

    fn hidden_walk(
        &self,
        class: DeclId,
        name: DeclName,
        ty: QualType,
        keep: &[DeclId],
        out: &mut Vec<DeclId>,
        depth: usize,
    ) {
        if depth > 1024 {
            return;
        }
        'bases: for b in graph::direct_bases(&self.ast, class) {
            let Some(def) = self.ast.definition(b.class) else { continue };
            let mut found = false;
            let mut here: Vec<DeclId> = Vec::new();
            for x in self.ast.lookup_local(def, name).iter() {
                if !is_method_kind(self.kind_of(x)) {
                    continue;
                }
                let m = self.ast.first(x);
                found = true;
                if !is_virtual(&self.ast, m) {
                    continue;
                }
                let mty = self.ast.decls.get(m).ty().unwrap_or(QualType::ERROR);
                if !self.is_method_overload(ty, mty) {
                    continue 'bases;
                }
                if !self.reaches(m, keep, 0) {
                    here.push(m);
                }
            }
            if found {
                for m in here {
                    if !out.contains(&m) {
                        out.push(m);
                    }
                }
            } else {
                self.hidden_walk(def, name, ty, keep, out, depth + 1);
            }
        }
    }

    /// clang `AddMostOverridenMethods`: the methods `m` overrides that
    /// override nothing themselves (or `m`).
    fn most_overridden(&self, m: DeclId, out: &mut Vec<DeclId>, depth: usize) {
        let os: Vec<DeclId> = overridden(&self.ast, m).collect();
        if os.is_empty() || depth > 1024 {
            if !out.contains(&m) {
                out.push(m);
            }
            return;
        }
        for o in os {
            self.most_overridden(self.ast.first(o), out, depth + 1);
        }
    }

    /// clang `CheckMostOverridenMethods`: whether `m` or a method it
    /// overrides is in `set`.
    fn reaches(&self, m: DeclId, set: &[DeclId], depth: usize) -> bool {
        if set.contains(&m) {
            return true;
        }
        depth < 1024
            && overridden(&self.ast, m).any(|o| self.reaches(self.ast.first(o), set, depth + 1))
    }

    /// clang `NoteHiddenVirtualMethods`: a note per hidden function,
    /// saying how its type differs from `ty` (clang
    /// `HandleFunctionTypeMismatch`, the base's first).
    pub(crate) fn hidden_virtual_notes(
        &self,
        mut msg: Diag,
        ty: QualType,
        hidden: &[DeclId],
    ) -> Diag {
        for &h in hidden {
            let hty = self.ast.decls.get(h).ty().unwrap_or(QualType::ERROR);
            let suffix = self.fn_type_mismatch(hty, ty);
            msg = msg.with_note(
                self.diag(DiagId::note_hidden_overloaded_virtual, self.ast.decls.get(h).loc())
                    .arg(self.qualified_decl_name(h))
                    .arg(suffix),
            );
        }
        msg
    }

    /// Why `from` does not convert to `to` when both are (pointers or
    /// references to, or member pointers to) function types, as clang's
    /// `HandleFunctionTypeMismatch` suffixes; member pointers into
    /// different classes say so whatever their pointee. Empty otherwise.
    pub(crate) fn fn_mismatch_suffix(&self, from: QualType, to: QualType) -> String {
        let t = &self.ast.types;
        let (mut from, mut to) = (t.desugar_top(from), t.desugar_top(to));
        if let (
            TypeView::MemberPointer { pointee: pf, class: cf },
            TypeView::MemberPointer { pointee: pt, class: ct },
        ) = (t.view(from.ty()), t.view(to.ty()))
        {
            if !t.same_type(QualType::unqual(cf), QualType::unqual(ct)) {
                return format!(
                    ": different classes ({} vs {})",
                    self.ty_arg(QualType::unqual(ct)),
                    self.ty_arg(QualType::unqual(cf))
                );
            }
            (from, to) = (pf, pt);
        }
        let strip = |q: QualType| {
            let d = t.desugar_top(q);
            match t.view(d.ty()) {
                TypeView::Pointer(p) | TypeView::LValueRef(p) | TypeView::RValueRef(p) => p,
                _ => q,
            }
        };
        let (from, to) = (strip(from), strip(to));
        if t.flags(from.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            || t.same_type(from, to)
        {
            return String::new();
        }
        self.fn_type_mismatch(to, from)
    }

    /// How function type `to` (the hidden base function) differs from
    /// `from`, as clang's `ft_*` note suffixes.
    fn fn_type_mismatch(&self, to: QualType, from: QualType) -> String {
        let t = &self.ast.types;
        let (Some(pt), Some(pf)) = (t.proto(to), t.proto(from)) else { return String::new() };
        let (xt, xf) = (t.params(pt), t.params(pf));
        if xt.len() != xf.len() {
            return format!(": different number of parameters ({} vs {})", xt.len(), xf.len());
        }
        // The written parameter types print with their sugar.
        let wt = t.proto_of(to.ty()).map_or(xt, |p| t.params(p));
        let wf = t.proto_of(from.ty()).map_or(xf, |p| t.params(p));
        for (i, (a, b)) in xt.iter().zip(xf).enumerate() {
            if !t.same_type(*a, *b) {
                let (sa, sb) = (wt.get(i).copied().unwrap_or(*a), wf.get(i).copied().unwrap_or(*b));
                return format!(
                    ": type mismatch at {} parameter ({} vs {})",
                    crate::expr::ordinal(i + 1),
                    self.ty_arg(sa),
                    self.ty_arg(sb)
                );
            }
        }
        if !t.same_type(pt.ret(), pf.ret()) {
            let rt = self.written_ret(to).unwrap_or(pt.ret());
            let rf = self.written_ret(from).unwrap_or(pf.ret());
            return format!(": different return type ({} vs {})", self.ty_arg(rt), self.ty_arg(rf));
        }
        let (qt, qf) = (pt.info().this_quals(), pf.info().this_quals());
        if qt != qf {
            let q = |x: Quals| {
                if x.is_empty() {
                    "unqualified".to_owned()
                } else {
                    let mut s = String::new();
                    x.write(&mut s);
                    format!("'{}'", s.trim())
                }
            };
            return format!(": different qualifiers ({} vs {})", q(qt), q(qf));
        }
        let nothrow = |p: &FuncProto| t.exc_spec(p).is_nothrow();
        if nothrow(pt) != nothrow(pf) {
            return ": different exception specifications".to_owned();
        }
        String::new()
    }

    /// `exception specification of overriding function is more lax than
    /// base version` ([except.spec]/8): a potentially-throwing overrider
    /// of a non-throwing virtual function. Checked once the class's
    /// complete-class contexts (and so `noexcept(expr)`) are parsed,
    /// which is where clang's delayed checks run
    /// (`CheckOverridingFunctionExceptionSpec`,
    /// `CheckExceptionSpecSubset`): a destructor of a dependent class is
    /// not checked (its implicit specification exists only in the
    /// instantiations); otherwise both specifications are resolved (the
    /// base's first: implicit, defaulted and uninstantiated ones are
    /// computed now), and a value-dependent one passes (the
    /// instantiation checks it). No check without exceptions.
    pub(crate) fn check_override_exc_spec(&mut self, m: DeclId) {
        if !self.exceptions || self.unparsed_exc.contains(&m) {
            return;
        }
        let md = self.ast.decls.get(m);
        let mloc = md.loc();
        if md.name().kind() == DeclNameKind::Destructor
            && (md.has(DeclFlags::DEPENDENT_CTX)
                || md.ctx().is_some_and(|c| self.ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX)))
        {
            return;
        }
        // An implicit or defaulted one; not an instantiation's written
        // one, substituted only now ([temp.inst]/14).
        let computed = matches!(
            self.ast.decls.get(m).ty().map(|t| self.written_exc_spec(t)),
            Some(ExcSpec::Deferred(_))
        ) && !self.uninstantiated_exc.contains_key(&self.ast.first(m));
        let os: Vec<DeclId> = overridden(&self.ast, m).collect();
        for o in os {
            let oloc = self.ast.decls.get(o).loc();
            self.resolve_exception_spec(o, oloc);
            self.resolve_exception_spec(m, mloc);
            let (Some(oexc), Some(mexc)) = (self.resolved_exc(o), self.resolved_exc(m)) else {
                continue;
            };
            // clang `CheckExceptionSpecSubset`: a non-throwing overrider
            // passes the subset check, and only the nested rule is left.
            let lax = !mexc.is_nothrow()
                && match oexc {
                    // An implicit or defaulted overrider allows the union of
                    // its callees' lists (C++14 [except.spec]/15).
                    ExcSpec::Dynamic(list) if computed => match self.implicit_thrown_types(m) {
                        ImplicitThrows::Unknown => false,
                        ImplicitThrows::Any => true,
                        ImplicitThrows::List(v) => self.list_allows_more(list, &v),
                    },
                    _ => self.override_exc_spec_lax(oexc, mexc, computed),
                };
            if lax {
                // clang: overriding a GNU `nothrow` one is the
                // `-Wmicrosoft-exception-spec` extension (WP-186).
                let gnu = self.ast.decls.get(o).ty().map(|t| self.written_exc_spec(t))
                    == Some(ExcSpec::NothrowAttr);
                let id = if gnu {
                    DiagId::sema_override_exception_spec_ext
                } else {
                    DiagId::sema_override_exception_spec
                };
                // clang checks each overridden function: one error per
                // base, all at the overrider (spec/diag.md §7.4 opt-out).
                let msg = self.diag(id, mloc).with_note(self.overridden_note(o)).allow_duplicate();
                self.emit(msg);
            } else if let Some(e) = self.override_nested_exc_spec_error(o, m) {
                // clang `CheckParamExceptionSpec`: once the subset check
                // passes, function types among the return and parameter
                // types have equivalent specifications (no note).
                let mut msg = self.diag(e.id, mloc).allow_duplicate();
                for a in e.args {
                    msg = msg.arg(a);
                }
                self.emit(msg);
            }
        }
    }

    /// The exception specification of function `f` when it is known and
    /// not value-dependent (clang `EST_DependentNoexcept`), as written: from
    /// C++17 the canonical type keeps only whether it is non-throwing, and
    /// a dynamic list (an error there, `-Wdynamic-exception-spec`, but
    /// kept) is compared type by type as before (WP-1137).
    fn resolved_exc(&self, f: DeclId) -> Option<ExcSpec> {
        let ty = self.ast.decls.get(f).ty()?;
        self.ast.types.proto(ty)?;
        match self.written_exc_spec(ty) {
            ExcSpec::Deferred(_)
            | ExcSpec::DependentNoexcept(_)
            | ExcSpec::NoexceptExpr { value: NoexceptValue::Dependent(_), .. } => None,
            e => Some(e),
        }
    }
}

impl Sema<'_, '_> {
    /// [class.mi]/3 (clang `warn_inaccessible_base_class`): a direct base
    /// that is also an indirect base in a distinct subobject cannot be
    /// named unambiguously.
    pub(crate) fn check_inaccessible_bases(
        &mut self,
        r: DeclId,
        bases: &[kiln_ast::decl::BaseSpec],
    ) {
        let rty = self.tag_type(r);
        for b in bases {
            let Some(bd) = self.ast.types.as_record(b.ty) else { continue };
            if let BaseSearch::Ambiguous(paths) =
                self.with_reads_muted(|| bases::find_base(self, r, bd))
            {
                let shown = bases::ambiguous_paths_string(self, rty, &paths);
                let msg = self
                    .diag(DiagId::sema_inaccessible_base, b.loc)
                    .arg(self.ty_arg(b.ty))
                    .arg(shown);
                self.emit(msg);
            }
        }
    }
}
