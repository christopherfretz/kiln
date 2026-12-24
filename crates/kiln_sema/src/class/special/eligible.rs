//! Eligible special members ([special]/6) and the class properties the
//! standard defines by them: trivially copyable ([class.prop]/1) and
//! trivial ([class.prop]/2) classes (spec/sema-class.md §4.7.3).
//!
//! Trivially copyable follows clang, not the wording: a deleted copy or move
//! member or destructor counts by its triviality, although it is not eligible.
//! The answer decides layouts (libstdc++'s `std::function` stores a trivially
//! copyable callable in place), so it is part of the ABI that object files of
//! kiln and clang share. The class bits hold it
//! (`TRIVIAL_*`, `NONTRIVIAL_*`, `TRIVIALLY_COPYABLE`), and every reader
//! takes it from there: the traits, the checks of `std::bit_cast` and the
//! atomic builtins, the constant evaluator, code generation and debug info
//! (WP-6272). Passing in registers is another question
//! (`kiln_abi::call::can_pass_in_registers`).

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclKind, DefinitionBits};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::types::Quals;

use super::SpecialKind;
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

    /// Whether a copy/move call for a subobject of class `c` that finds no
    /// viable member of kind `k` leaves the containing class's member
    /// trivial (that member is deleted then). An example is the move
    /// assignment operator of `struct { const E e; }`, for any class `E`.
    ///
    /// clang says no (`findTrivialSpecialMember`), so such a class is not
    /// trivially copyable. By the wording it is one: [class.prop]/1 counts
    /// eligible members only, and [special]/6 makes a deleted one
    /// ineligible. This function is the only place of that choice; the
    /// other answer is `q == Quals::CONST && self.all_trivial(c, k)`, with
    /// the qualifiers `q` of the subobject. Tests:
    /// class.prop/trivially-copyable-const-member.cpp (WP-6272,
    /// docs/status/deviations.md).
    #[allow(clippy::unused_self, reason = "the other answer reads the class")]
    pub(super) fn missing_member_counts_trivial(
        &self,
        _c: DeclId,
        _k: SpecialKind,
        _q: Quals,
    ) -> bool {
        false
    }

    /// Whether complete class `r` is trivially copyable as clang decides it
    /// ([class.prop]/1, but a deleted member counts by its triviality): no
    /// non-trivial copy or move constructor or assignment operator, and a
    /// trivial destructor.
    pub(crate) fn is_trivially_copyable_class(&self, r: DeclId) -> bool {
        self.defn_bits(r).contains(DefinitionBits::TRIVIALLY_COPYABLE)
    }

    /// [class.prop]/2: complete class `r` is trivial: trivially copyable (as
    /// clang decides it), with one or more eligible default constructors, all
    /// trivial. The
    /// implicit default constructor is declared first when it decides the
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
