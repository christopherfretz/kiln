//! Eligible special members ([special]/6) and the class properties the
//! standard defines by them: trivially copyable ([class.prop]/1) and
//! trivial ([class.prop]/2) classes (spec/sema-class.md §4.7.3).
//!
//! Trivially copyable follows clang where a member of the class decides: a
//! deleted copy or move member or destructor counts by its triviality,
//! although it is not eligible. The answer decides layouts (libstdc++'s
//! `std::function` stores a trivially copyable callable in place), so it is
//! part of the ABI that object files of kiln, clang and g++ share. Where
//! clang and g++ differ, the wording decides, whichever of them says no:
//! [`Sema::finished_copyable`].
//! One class bit (`TRIVIALLY_COPYABLE`) holds the answer, and what a program
//! can ask takes it from there: the traits, the checks of `std::bit_cast` and
//! the atomic builtins, and the constant evaluator (WP-6272). Code generation,
//! some warnings and the "is a POD" checks copy a query of clang and read
//! `Ast::copies_like_clang`; debug info reads clang's own answer
//! (`DefinitionBits::copies_trivially_in_clang`). Passing in registers is
//! another question (`kiln_abi::call::can_pass_in_registers`).

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclKind, Defaulted, DefinitionBits};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::types::Quals;

use super::SpecialKind;
use super::deletion::Selected;
use crate::Sema;

/// The eligible special members of one kind of a class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Eligible {
    /// The class has at least one.
    pub(crate) any: bool,
    /// Every one is trivial (true when there is none).
    pub(crate) all_trivial: bool,
    /// Some one is trivial.
    pub(crate) any_trivial: bool,
}

impl Eligible {
    const NONE: Eligible = Eligible { any: false, all_trivial: true, any_trivial: false };

    fn add(&mut self, trivial: bool) {
        self.any = true;
        self.all_trivial &= trivial;
        self.any_trivial |= trivial;
    }
}

/// The copy and move members.
const COPY_KINDS: [SpecialKind; 4] = [
    SpecialKind::CopyCtor,
    SpecialKind::MoveCtor,
    SpecialKind::CopyAssign,
    SpecialKind::MoveAssign,
];

impl Sema<'_, '_> {
    /// [special]/6: whether the declared special member `f` is eligible:
    /// not deleted, and not marked ineligible by
    /// `select_eligible_special_members` at the class's `}` (its
    /// constraints unsatisfied, or another member of the kind more
    /// constrained), nor an unselected prospective destructor. The one
    /// test every trait reading eligibility uses.
    pub(crate) fn is_eligible_special(&self, f: DeclId) -> bool {
        !self.is_deleted_fn(f) && !self.fn_spec(f).not_selected()
    }

    /// The eligible special members of kind `k` (not the destructor) of
    /// complete class `r`: its declared ones (user-declared or implicit),
    /// else the implicit one it would declare, which is deleted only when
    /// the class bits already say so (an implicit copy or move member
    /// whose deletion needs overload resolution is declared at `}`).
    /// A constructor template whose parameters all have default
    /// arguments counts as a non-trivial default constructor, as for the
    /// class bits (spec/sema-class.md §4.3).
    pub(crate) fn eligible_specials(&self, r: DeclId, k: SpecialKind) -> Eligible {
        let d = self.class_def(r);
        let mut out = Eligible::NONE;
        let mut declared = false;
        let cands: Vec<DeclId> = match k {
            SpecialKind::DefaultCtor | SpecialKind::CopyCtor | SpecialKind::MoveCtor => {
                self.ast.constructors(d).iter().collect()
            }
            SpecialKind::CopyAssign | SpecialKind::MoveAssign => self
                .ast
                .lookup_local(d, DeclName::operator(OverloadedOperator::Equal))
                .iter()
                .collect(),
            SpecialKind::Dtor => self.ast.destructor(d).into_iter().collect(),
        };
        for m in cands {
            if self.kind_of(m) == DeclKind::FunctionTemplate {
                if k == SpecialKind::DefaultCtor
                    && let Some(p) = self.pattern_of(m)
                    && self.kind_of(p) == DeclKind::CXXConstructor
                    && self.special_params(p).iter().all(|&x| self.param_has_default(x))
                    && !self.is_deleted_fn(p)
                {
                    out.add(false);
                }
                continue;
            }
            if self.special_kind_of(m) != Some(k) {
                continue;
            }
            declared = true;
            if self.is_eligible_special(m) {
                out.add(self.fn_spec(m).is_trivial());
            }
        }
        if !declared && self.needs_implicit(d, k) && !self.known_deleted(d, k) {
            out.add(self.has_trivial(d, k));
        }
        out
    }

    /// Whether complete class `r` has a trivial, non-deleted destructor
    /// ([class.prop]/1, [class.dtor]/8; access does not matter).
    fn has_trivial_nondeleted_dtor(&self, r: DeclId) -> bool {
        let d = self.class_def(r);
        if !self.defn_bits(d).contains(DefinitionBits::TRIVIAL_DTOR) {
            return false;
        }
        match self.ast.destructor(d) {
            Some(dt) => !self.is_deleted_fn(dt),
            None => !self.known_deleted(d, SpecialKind::Dtor),
        }
    }

    /// Whether finishing class `d` is trivially copyable, from its special
    /// members and the `TRIVIALLY_COPYABLE` bit as clang decides it. Where
    /// clang and g++ agree, also against the wording (a `const std::pair`
    /// member), that is the answer. Where they differ the wording decides
    /// ([class.prop]/1):
    ///
    /// - clang says no for `struct { const E e; }` with a trivially copyable
    ///   `E`: its move assignment operator finds nothing to call and is
    ///   deleted. By [special]/6 it is not eligible, so it does not count.
    /// - g++ says no for a class that holds a class with a user-provided
    ///   copy or move member at any depth. clang says yes if that member is
    ///   never called. With deleted copy members around a move-only class
    ///   no member is eligible, and the wording says no.
    ///
    /// This is the only place of that choice; without its one call in
    /// [`Sema::finish_special_members`] the answer is clang's. Tests:
    /// class.prop/trivially-copyable-const-member-cxx20.cpp, -controls.cpp
    /// and trivially-copyable-user-move-member.cpp (WP-6272,
    /// docs/status/deviations.md).
    pub(super) fn finished_copyable(&mut self, d: DeclId) -> bool {
        use SpecialKind as K;
        let bits = self.defn_bits(d);
        let clang = bits.contains(DefinitionBits::TRIVIALLY_COPYABLE);
        // Not in question for any of the three: no trivial destructor, a
        // virtual function or base; or an implicit copy or move member that
        // is trivial and not deleted.
        if !clang
            && (!bits.contains(DefinitionBits::TRIVIAL_DTOR)
                || bits.contains(DefinitionBits::POLYMORPHIC)
                || bits.contains(DefinitionBits::HAS_VIRTUAL_BASES))
        {
            return false;
        }
        let undeclared = |k| self.needs_implicit(d, k) && !self.known_deleted(d, k);
        if clang && undeclared(K::Dtor) && COPY_KINDS.into_iter().any(undeclared) {
            return true;
        }
        // g++ says yes if there is no user-provided member. If that is
        // clang's answer too, it stands.
        let mut unsure = Vec::new();
        let user = self.holds_user_copy(d, &mut unsure)
            || unsure.into_iter().any(|m| {
                let loc = self.ast.decls.get(m).loc();
                self.check_function_constraints(m, loc).is_none_or(|s| self.sat_ok(s))
            });
        if user != clang && !(clang && self.anonymous_misses_call(d, true, true)) {
            return clang;
        }
        self.copyable_by_wording(d)
    }

    /// Whether an anonymous struct in class `d`, at any depth, or an anonymous
    /// union in one, holds an object for which some copy or move member finds
    /// no function to call. clang counts such a member as not trivial; the
    /// bits of an anonymous struct count it as trivial (WP-6566), so they do
    /// not say what clang answers. `inside`: `d` is, or may be, a member of an
    /// anonymous struct. `moves`: also move members; those of the class of a
    /// base or named member are deleted then, and its copy members are called.
    fn anonymous_misses_call(&mut self, d: DeclId, inside: bool, moves: bool) -> bool {
        let checked =
            self.defn_bits(d).contains(DefinitionBits::ANONYMOUS) && (inside || !self.is_union(d));
        let bases: Vec<DeclId> = self
            .ast
            .decls
            .bases(d, &self.ast.lists)
            .filter_map(|b| self.base_class(b))
            .map(|c| self.class_def(c))
            .collect();
        if bases.into_iter().any(|c| self.anonymous_misses_call(c, false, false)) {
            return true;
        }
        self.special_fields(d).into_iter().any(|f| {
            let Some(t) = self.ast.decls.get(f).ty() else { return false };
            if self.ast.types.is_reference(t) {
                return false;
            }
            let elem = self.base_element(t);
            let Some(c) = self.element_class(elem) else { return false };
            let member = self.is_anonymous_member(f);
            if checked && !member {
                let q = self.ast.types.effective_quals(elem) & Quals::CV;
                let mutable = self.field_is_mutable(f);
                let missing = COPY_KINDS.into_iter().any(|k| {
                    let copy = matches!(k, SpecialKind::CopyCtor | SpecialKind::CopyAssign);
                    // As `subobject_call_trivial`, no overload resolution.
                    if !copy && !moves || copy && q == Quals::CONST && self.has_trivial(c, k) {
                        return false;
                    }
                    let rhs = if copy && !mutable { q | Quals::CONST } else { q };
                    let lhs = if k.is_assign() { q } else { Quals::NONE };
                    let sel =
                        self.with_field_selection_place(f, |s| s.select_special(c, k, rhs, lhs));
                    matches!(sel, Selected::Missing)
                });
                if missing {
                    return true;
                }
            }
            let c = self.class_def(c);
            self.anonymous_misses_call(c, checked, moves && member)
        })
    }

    /// Whether class `d`, or the class of a base or member at any depth, has
    /// a user-provided copy or move member that is not deleted and that the
    /// constraints do not rule out, a virtual function or a virtual base.
    /// For g++ a deleted member that is more constrained does not rule it
    /// out. `unsure` gets those of them for which the answer depends on
    /// their own constraints.
    fn holds_user_copy(&self, d: DeclId, unsure: &mut Vec<DeclId>) -> bool {
        let bits = self.defn_bits(d);
        if bits.contains(DefinitionBits::POLYMORPHIC)
            || bits.contains(DefinitionBits::HAS_VIRTUAL_BASES)
        {
            return true;
        }
        for m in self.ast.own_members(d) {
            let Some(k) = self.special_kind_of(m).filter(|k| COPY_KINDS.contains(k)) else {
                continue;
            };
            let spec = self.fn_spec(m);
            if spec.defaulted() != Defaulted::No || self.is_deleted_fn(m) {
                continue;
            }
            if !spec.not_selected() {
                return true;
            }
            let (mut deleted, mut eligible) = (false, false);
            for o in self.ast.own_members(d) {
                if o != m && self.special_kind_of(o) == Some(k) && self.same_special_kind(m, o, k) {
                    eligible |= self.is_eligible_special(o);
                    deleted |= self.is_deleted_fn(o) && !self.fn_spec(o).not_selected();
                }
            }
            if deleted && !eligible {
                if self.ast.templates.trailing_requires.get(m).is_none() {
                    return true;
                }
                unsure.push(m);
            }
        }
        let bases = self.ast.decls.bases(d, &self.ast.lists).filter_map(|b| self.base_class(b));
        let fields = self
            .special_fields_iter(d)
            .filter_map(|f| self.ast.decls.get(f).ty())
            .filter(|&t| !self.ast.types.is_reference(t))
            .filter_map(|t| self.element_class(t));
        bases.chain(fields).any(|c| self.holds_user_copy(self.class_def(c), unsure))
    }

    /// [class.prop]/1 for finishing class `d` without virtual functions and
    /// bases: every eligible copy or move member is trivial, there is one,
    /// and the destructor is trivial and not deleted.
    fn copyable_by_wording(&mut self, d: DeclId) -> bool {
        use SpecialKind as K;
        if !self.has_trivial_nondeleted_dtor(d) {
            return false;
        }
        // An explicitly defaulted member is checked for deletion only after
        // the class is complete (`check_pending_defaulted`), so ask here.
        if let Some(dt) = self.ast.destructor(d)
            && self.fn_spec(dt).defaulted() == Defaulted::Explicit
            && self.should_delete(dt, K::Dtor)
        {
            return false;
        }
        let own: Vec<(DeclId, K)> = self
            .ast
            .own_members(d)
            .filter_map(|m| Some((m, self.special_kind_of(m)?)))
            .filter(|&(m, k)| COPY_KINDS.contains(&k) && self.is_eligible_special(m))
            .collect();
        // An implicit copy or move member of a union is trivial or deleted
        // ([class.union.general]/4). Those of an anonymous union are never
        // deleted (WP-6566) and count as they are.
        let union = self.is_union(d) && !self.defn_bits(d).contains(DefinitionBits::ANONYMOUS);
        let mut any = false;
        for (m, k) in own {
            let spec = self.fn_spec(m);
            if spec.defaulted() == Defaulted::Explicit && self.should_delete(m, k)
                || union && !spec.is_trivial() && !self.is_user_declared(m)
            {
                continue;
            }
            if !self.fn_spec(m).is_trivial() {
                return false;
            }
            any = true;
        }
        // The implicit members not declared yet.
        for k in COPY_KINDS {
            if self.needs_implicit(d, k) && !self.known_deleted(d, k) {
                if self.has_trivial(d, k) {
                    any = true;
                } else if !union {
                    return false;
                }
            }
        }
        any
    }

    /// Whether complete class `r` is trivially copyable ([class.prop]/1): the
    /// class bit ([`Sema::finished_copyable`]).
    pub(crate) fn is_trivially_copyable_class(&self, r: DeclId) -> bool {
        self.defn_bits(r).contains(DefinitionBits::TRIVIALLY_COPYABLE)
    }

    /// [class.prop]/2: complete class `r` is trivial: trivially copyable
    /// (as above), with one or more eligible default constructors, all
    /// trivial.
    ///
    /// The implicit default constructor is declared first when it decides the
    /// answer (whether it is deleted, [class.default.ctor]/2, needs
    /// overload resolution on the subobjects). Its declaration is read
    /// exactly then, whoever declared it (spec/ast.md §18.14.11, WP-5033
    /// M3): declared now, its lazy member extent charges; declared before,
    /// the M3 probe charges as that declaration did. Otherwise the answer
    /// does not depend on its deletedness (a non-trivial one leaves it
    /// false either way).
    pub(crate) fn is_trivial_class(&mut self, r: DeclId) -> bool {
        if !self.is_trivially_copyable_class(r) {
            return false;
        }
        let d = self.class_def(r);
        if self.has_trivial(d, SpecialKind::DefaultCtor) {
            if self.needs_implicit(d, SpecialKind::DefaultCtor) {
                self.ensure_implicit(d, SpecialKind::DefaultCtor);
            } else {
                self.probe_implicit_special(d, SpecialKind::DefaultCtor);
            }
        }
        let e = self.eligible_specials(d, SpecialKind::DefaultCtor);
        e.any && e.all_trivial
    }
}
